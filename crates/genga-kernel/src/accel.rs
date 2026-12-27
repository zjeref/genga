//! Software ray tracing: 8-wide trees over triangles and over instances.
//!
//! Two layouts of the same tree. [`WideTracer`] is for the CPU: plain boxes, eight at a time with
//! AVX2. [`CompactTracer`] is for CUDA: 80-byte nodes with 8-bit boxes, after "Efficient Incoherent
//! Ray Traversal on GPUs Through Compressed Wide BVHs" (Ylitie, Karras, Laine 2017). Both use the
//! watertight triangle test of Woop, Benthin and Wald (2013), so rays do not slip through edges.
//! The host builds the trees in `genga_render::device::bvh`.

use crate::{math::*, trace::*, types::Params};
use core::mem::MaybeUninit;

/// The scene as rays see it: made by `Backend::scene`, read by the tracers. Addresses are device
/// addresses.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Accel {
    /// tree over the instances (`WideNode` or `CompactNode`), root first
    pub nodes: u64,
    /// in the order of the tree's leaves
    pub instances: *const AccelInstance,
    /// OptiX: the scene for the ray-tracing cores (the software tracers ignore it)
    pub handle: u64,
    /// 0 = nothing to hit
    pub instance_count: u32,
    pub pad: u32,
}
// addresses on the device, not used on this side
unsafe impl Send for Accel {}
unsafe impl Sync for Accel {}
impl Accel {
    pub const EMPTY: Accel = Accel { nodes: 0, instances: core::ptr::null(), handle: 0, instance_count: 0, pad: 0 };
}
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct AccelInstance {
    pub world_to_object: M34,
    /// tree of the mesh, root first
    pub nodes: u64,
    /// `Tri4` or `Tri`
    pub tris: u64,
    pub mask: u32,
    /// place in the list given to `Backend::scene`
    pub index: u32,
    pub pad: [u32; 2],
}

/// What the GPU entry points get: the pixels `x0..x1` by `y0..y1` of a picture.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Launch {
    pub params: Params,
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}
/// A list of rays to trace, for tests and measurements. `hits` gets what `closest` finds; with `any`,
/// `instance` says what `blocked` finds: 0 = yes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RayList {
    pub accel: Accel,
    pub rays: *const Ray,
    pub hits: *mut Hit,
    pub count: u32,
    pub any: u32,
}
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub o: V3,
    pub tmin: f32,
    pub d: V3,
    pub tmax: f32,
    pub mask: u32,
    pub pad: [u32; 3],
}
impl RayList {
    #[inline(always)]
    pub unsafe fn run<T: Tracer>(&self, tracer: &T, i: u32) {
        unsafe {
            if i < self.count {
                let r = *self.rays.add(i as usize);
                let hit = if self.any != 0 {
                    Hit { instance: if tracer.blocked(r.o, r.d, r.tmin, r.tmax, r.mask) { 0 } else { !0 }, ..Hit::MISS }
                } else {
                    tracer.closest(r.o, r.d, r.tmin, r.tmax, r.mask)
                };
                *self.hits.add(i as usize) = hit;
            }
        }
    }
}

/// The host never builds deeper trees than this.
pub const MAX_DEPTH: usize = 32;
/// Boxes are tested up to this much further, so that rounding never loses a hit.
const SLACK: f32 = 1.0 + 6e-7;

/// 1 / x without infinity
#[inline(always)]
fn inverse(x: f32) -> f32 {
    1.0 / if abs(x) < 1e-20 { copysign(1e-20, x) } else { x }
}

/// Numbers only? Others would "hit" every box, even the unused ones.
#[inline(always)]
fn finite(o: V3, d: V3) -> bool {
    abs(o.x + o.y + o.z + d.x + d.y + d.z) < f32::INFINITY
}

/// A direction prepared for the triangle test: axes permuted so that the last one is the main
/// direction, and the shear that makes the ray run along it.
#[derive(Clone, Copy)]
struct Shear {
    main: u32,
    sx: f32,
    sy: f32,
    sz: f32,
}
impl Shear {
    #[inline(always)]
    fn new(d: V3) -> Shear {
        let a = d.map(abs);
        let main = if a.z >= a.x && a.z >= a.y { 2 } else { (a.y > a.x) as u32 };
        let p = permute(d, main);
        let sz = 1.0 / p.z;
        Shear { main, sx: p.x * sz, sy: p.y * sz, sz }
    }
}
/// (main + 1, main + 2, main)
#[inline(always)]
fn permute(v: V3, main: u32) -> V3 {
    if main == 2 {
        v
    } else if main == 0 {
        v3(v.y, v.z, v.x)
    } else {
        v3(v.z, v.x, v.y)
    }
}

// ---------------------------------------------------------------- CPU

/// Children: `LEAF` + index of a leaf, or index of a node. Unused ones have boxes that nothing hits.
#[repr(C, align(32))]
#[derive(Clone, Copy)]
pub struct WideNode {
    /// min x, y, z, max x, y, z of the eight children
    pub planes: [[f32; 8]; 6],
    pub child: [u32; 8],
}
pub const LEAF: u32 = 1 << 31;
/// A leaf of a mesh: up to four triangles, `v[corner][axis]`. Unused ones have no area.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Tri4 {
    pub v: [[[f32; 4]; 3]; 3],
    pub prim: [u32; 4],
}

#[cfg(not(target_arch = "nvptx64"))]
pub use wide::WideTracer;

#[cfg(not(target_arch = "nvptx64"))]
mod wide {
    use super::*;

    #[derive(Clone, Copy)]
    pub struct WideTracer(pub Accel);

    struct RaySetup {
        o: [f32; 3],
        inv: [f32; 3],
        /// which plane the ray meets first, per axis
        near: [usize; 3],
        /// the axes in the order of `Shear`
        axes: [usize; 3],
        shear: Shear,
    }
    impl RaySetup {
        #[inline(always)]
        fn new(o: V3, d: V3) -> RaySetup {
            let inv = [inverse(d.x), inverse(d.y), inverse(d.z)];
            let shear = Shear::new(d);
            let k = shear.main as usize;
            RaySetup { o: [o.x, o.y, o.z], inv, near: core::array::from_fn(|k| if inv[k] < 0.0 { k + 3 } else { k }), axes: [(k + 1) % 3, (k + 2) % 3, k], shear }
        }
    }

    /// The two loops that are worth vector instructions.
    trait Simd {
        /// bit mask of the children whose box the ray meets in `tmin..tmax`, and where
        unsafe fn boxes(n: &WideNode, r: &RaySetup, tmin: f32, tmax: f32, t: &mut [f32; 8]) -> u32;
        /// keeps the nearest hit of up to four triangles
        unsafe fn triangles(p: &Tri4, r: &RaySetup, tmin: f32, instance: u32, hit: &mut Hit) -> bool;
    }

    /// Any processor; the compiler turns the loops into what it has.
    struct Plain;
    impl Simd for Plain {
        #[inline(always)]
        unsafe fn boxes(n: &WideNode, r: &RaySetup, tmin: f32, tmax: f32, t: &mut [f32; 8]) -> u32 {
            let (mut a, mut b) = ([tmin; 8], [tmax; 8]);
            for k in 0..3 {
                let (near, far) = (&n.planes[r.near[k]], &n.planes[(r.near[k] + 3) % 6]);
                for i in 0..8 {
                    a[i] = max((near[i] - r.o[k]) * r.inv[k], a[i]);
                    b[i] = min((far[i] - r.o[k]) * r.inv[k] * SLACK, b[i]);
                }
            }
            *t = a;
            (0..8).fold(0, |m, i| m | ((a[i] <= b[i]) as u32) << i)
        }
        #[inline(always)]
        unsafe fn triangles(p: &Tri4, r: &RaySetup, tmin: f32, instance: u32, hit: &mut Hit) -> bool {
            let s = &r.shear;
            let corner = |c: usize| {
                let at = |k: usize| -> [f32; 4] { core::array::from_fn(|i| p.v[c][k][i] - r.o[k]) };
                let (x, y, z) = (at(r.axes[0]), at(r.axes[1]), at(r.axes[2]));
                let (x, y): ([f32; 4], [f32; 4]) = (core::array::from_fn(|i| x[i] - s.sx * z[i]), core::array::from_fn(|i| y[i] - s.sy * z[i]));
                (x, y, z)
            };
            let (a, b, c) = (corner(0), corner(1), corner(2));
            let mut found = false;
            for i in 0..4 {
                let u = c.0[i] * b.1[i] - c.1[i] * b.0[i];
                let v = a.0[i] * c.1[i] - a.1[i] * c.0[i];
                let w = b.0[i] * a.1[i] - b.1[i] * a.0[i];
                let det = u + v + w;
                if (min(u, min(v, w)) < 0.0 && max(u, max(v, w)) > 0.0) || det == 0.0 {
                    continue;
                }
                let id = 1.0 / det;
                let t = (u * a.2[i] + v * b.2[i] + w * c.2[i]) * s.sz * id;
                if t > tmin && t < hit.t {
                    *hit = Hit { t, u: v * id, v: w * id, prim: p.prim[i], instance };
                    found = true;
                }
            }
            found
        }
    }

    #[cfg(target_arch = "x86_64")]
    struct Avx2;
    #[cfg(target_arch = "x86_64")]
    impl Simd for Avx2 {
        #[inline(always)]
        unsafe fn boxes(n: &WideNode, r: &RaySetup, tmin: f32, tmax: f32, t: &mut [f32; 8]) -> u32 {
            use core::arch::x86_64::*;
            unsafe {
                let (mut a, mut b) = (_mm256_set1_ps(tmin), _mm256_set1_ps(tmax));
                let planes = n.planes.as_ptr();
                for k in 0..3 {
                    let (o, inv, first) = (_mm256_set1_ps(r.o[k]), _mm256_set1_ps(r.inv[k]), r.near[k]);
                    let near = _mm256_load_ps(planes.add(first).cast());
                    let far = _mm256_load_ps(planes.add(2 * k + 3 - first).cast());
                    a = _mm256_max_ps(_mm256_mul_ps(_mm256_sub_ps(near, o), inv), a);
                    b = _mm256_min_ps(_mm256_mul_ps(_mm256_sub_ps(far, o), _mm256_mul_ps(inv, _mm256_set1_ps(SLACK))), b);
                }
                _mm256_storeu_ps(t.as_mut_ptr(), a);
                _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LE_OQ>(a, b)) as u32
            }
        }
        #[inline(always)]
        unsafe fn triangles(p: &Tri4, r: &RaySetup, tmin: f32, instance: u32, hit: &mut Hit) -> bool {
            use core::arch::x86_64::*;
            unsafe {
                let s = &r.shear;
                let all = |x: f32| _mm_set1_ps(x);
                let (kx, ky, kz) = (r.axes[0], r.axes[1], r.axes[2]);
                let corner = |c: usize| {
                    let v: *const [f32; 4] = p.v.as_ptr().add(c).cast();
                    let at = |k: usize| _mm_sub_ps(_mm_load_ps(v.add(k).cast()), all(*r.o.as_ptr().add(k)));
                    let z = at(kz);
                    (_mm_fnmadd_ps(all(s.sx), z, at(kx)), _mm_fnmadd_ps(all(s.sy), z, at(ky)), z)
                };
                let (a, b, c) = (corner(0), corner(1), corner(2));
                // not fused: the two triangles at an edge must get exactly opposite numbers
                let edge = |px: __m128, py: __m128, qx: __m128, qy: __m128| _mm_sub_ps(_mm_mul_ps(px, qy), _mm_mul_ps(py, qx));
                let (u, v, w) = (edge(c.0, c.1, b.0, b.1), edge(a.0, a.1, c.0, c.1), edge(b.0, b.1, a.0, a.1));
                let zero = _mm_setzero_ps();
                let (lowest, highest) = (_mm_min_ps(u, _mm_min_ps(v, w)), _mm_max_ps(u, _mm_max_ps(v, w)));
                let det = _mm_add_ps(_mm_add_ps(u, v), w);
                let inside = _mm_and_ps(_mm_or_ps(_mm_cmpge_ps(lowest, zero), _mm_cmple_ps(highest, zero)), _mm_cmpneq_ps(det, zero));
                if _mm_movemask_ps(inside) == 0 {
                    return false;
                }
                let id = _mm_div_ps(all(1.0), det);
                let t = _mm_mul_ps(_mm_mul_ps(_mm_fmadd_ps(u, a.2, _mm_fmadd_ps(v, b.2, _mm_mul_ps(w, c.2))), all(s.sz)), id);
                let ok = _mm_and_ps(inside, _mm_and_ps(_mm_cmpgt_ps(t, all(tmin)), _mm_cmplt_ps(t, all(hit.t))));
                let mut m = _mm_movemask_ps(ok) as u32;
                if m == 0 {
                    return false;
                }
                let get = |x: __m128| core::mem::transmute::<__m128, [f32; 4]>(x);
                let (t, v, w, id) = (get(t), get(v), get(w), get(id));
                while m != 0 {
                    let i = (m.trailing_zeros() & 3) as usize;
                    m &= m - 1;
                    if t[i] < hit.t {
                        *hit = Hit { t: t[i], u: v[i] * id[i], v: w[i] * id[i], prim: p.prim[i], instance };
                    }
                }
                true
            }
        }
    }

    /// Visit the leaves the ray may touch, near ones first. `leaf` gets the leaf's index, updates the
    /// hit and says whether that was enough.
    #[inline(always)]
    unsafe fn walk<S: Simd>(nodes: *const WideNode, r: &RaySetup, tmin: f32, hit: &mut Hit, mut leaf: impl FnMut(u32, &mut Hit) -> bool) -> bool {
        unsafe {
            // every level leaves at most seven children behind, and the last one eight for a moment
            let mut stack = MaybeUninit::<[(u32, f32); MAX_DEPTH * 7 + 1]>::uninit();
            let stack: *mut (u32, f32) = stack.as_mut_ptr().cast();
            let mut sp = 0usize;
            let mut cur = 0u32;
            loop {
                if cur & LEAF == 0 {
                    let n = &*nodes.add(cur as usize);
                    let mut t = [0f32; 8];
                    let mut m = S::boxes(n, r, tmin, hit.t, &mut t);
                    if m != 0 {
                        let a = (m.trailing_zeros() & 7) as usize;
                        m &= m - 1;
                        if m == 0 {
                            cur = n.child[a];
                            continue;
                        }
                        let b = (m.trailing_zeros() & 7) as usize;
                        m &= m - 1;
                        let (near, far) = if t[a] <= t[b] { (a, b) } else { (b, a) };
                        *stack.add(sp) = (n.child[far], t[far]);
                        sp += 1;
                        if m == 0 {
                            cur = n.child[near];
                            continue;
                        }
                        // three or more: keep the new ones sorted, nearest on top
                        let base = sp - 1;
                        *stack.add(sp) = (n.child[near], t[near]);
                        sp += 1;
                        while m != 0 {
                            let i = (m.trailing_zeros() & 7) as usize;
                            m &= m - 1;
                            let mut at = sp;
                            while at > base && (*stack.add(at - 1)).1 < t[i] {
                                *stack.add(at) = *stack.add(at - 1);
                                at -= 1;
                            }
                            *stack.add(at) = (n.child[i], t[i]);
                            sp += 1;
                        }
                        sp -= 1;
                        cur = (*stack.add(sp)).0;
                        continue;
                    }
                } else if leaf(cur & !LEAF, hit) {
                    return true;
                }
                loop {
                    if sp == 0 {
                        return false;
                    }
                    sp -= 1;
                    let (c, t) = *stack.add(sp);
                    if t < hit.t {
                        cur = c;
                        break;
                    }
                }
            }
        }
    }

    #[inline(always)]
    unsafe fn trace<S: Simd>(a: &Accel, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32, any: bool) -> Hit {
        unsafe {
            if a.instance_count == 0 || !finite(o, d) {
                return Hit::MISS;
            }
            let mut hit = Hit { t: tmax, ..Hit::MISS };
            walk::<S>(a.nodes as _, &RaySetup::new(o, d), tmin, &mut hit, |k, hit| {
                let i = &*a.instances.add(k as usize);
                if i.mask & mask == 0 {
                    return false;
                }
                let (o, d) = (i.world_to_object.point(o), i.world_to_object.vector(d));
                if !finite(o, d) {
                    return false;
                }
                let r = RaySetup::new(o, d);
                walk::<S>(i.nodes as _, &r, tmin, hit, |k, hit| S::triangles(&*(i.tris as *const Tri4).add(k as usize), &r, tmin, i.index, hit) && any)
            });
            if hit.is_miss() { Hit::MISS } else { hit }
        }
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma,bmi1,bmi2")]
    unsafe fn trace_avx2(a: &Accel, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32, any: bool) -> Hit {
        unsafe { trace::<Avx2>(a, o, d, tmin, tmax, mask, any) }
    }
    unsafe fn trace_plain(a: &Accel, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32, any: bool) -> Hit {
        unsafe { trace::<Plain>(a, o, d, tmin, tmax, mask, any) }
    }

    /// Can this processor run the AVX2 version?
    #[inline(always)]
    pub fn fast_cpu() -> bool {
        #[cfg(target_arch = "x86_64")]
        return std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") && std::arch::is_x86_feature_detected!("bmi2");
        #[cfg(not(target_arch = "x86_64"))]
        return false;
    }
    impl WideTracer {
        /// `plain`: without AVX2, for tests and old processors
        #[inline(always)]
        pub unsafe fn trace(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32, any: bool, plain: bool) -> Hit {
            unsafe {
                #[cfg(target_arch = "x86_64")]
                if !plain && fast_cpu() {
                    return trace_avx2(&self.0, o, d, tmin, tmax, mask, any);
                }
                let _ = plain;
                trace_plain(&self.0, o, d, tmin, tmax, mask, any)
            }
        }
    }
    impl Tracer for WideTracer {
        #[inline(always)]
        unsafe fn closest(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> Hit {
            unsafe { self.trace(o, d, tmin, tmax, mask, false, false) }
        }
        #[inline(always)]
        unsafe fn blocked(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> bool {
            unsafe { !self.trace(o, d, tmin, tmax, mask, true, false).is_miss() }
        }
    }
}
#[cfg(not(target_arch = "nvptx64"))]
pub use wide::fast_cpu;

// ---------------------------------------------------------------- CUDA

/// Eight children in 80 bytes. Boxes are counted in cells of `2^k` from `origin`. A child sits in the
/// slot that fits its direction from the middle, so that `slot ^ octant` is the visiting order.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct CompactNode {
    pub origin: V3,
    /// exponent bits of the cell size per axis, as in an `f32`
    pub cell: [u8; 3],
    /// one bit per slot that holds a node
    pub inner: u8,
    /// nodes below lie together, in slot order
    pub child_base: u32,
    /// the same for triangles (or instances)
    pub leaf_base: u32,
    /// node: `0b001_11000 + slot`. Leaf: how many triangles in unary (001, 011, 111), then the first
    /// one, counted from `leaf_base`. 0: empty.
    pub meta: [u8; 8],
    pub lo: [[u8; 8]; 3],
    pub hi: [[u8; 8]; 3],
}
/// Corners; `prim` is the triangle's index in the mesh.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Tri {
    pub a: V3,
    pub prim: u32,
    pub b: V3,
    pub pad0: u32,
    pub c: V3,
    pub pad1: u32,
}

/// Difference of two products, not fused: the two triangles at an edge must get exactly opposite
/// numbers.
#[cfg(target_arch = "nvptx64")]
#[inline(always)]
fn edge(px: f32, py: f32, qx: f32, qy: f32) -> f32 {
    let (r, a, b): (f32, f32, f32);
    unsafe {
        core::arch::asm!(
            "mul.rn.f32 {a}, {px}, {qy};", "mul.rn.f32 {b}, {py}, {qx};", "sub.rn.f32 {r}, {a}, {b};",
            a = out(reg32) a, b = out(reg32) b, r = out(reg32) r, px = in(reg32) px, py = in(reg32) py, qx = in(reg32) qx, qy = in(reg32) qy,
            options(pure, nomem, nostack)
        );
    }
    let _ = (a, b);
    r
}
#[cfg(not(target_arch = "nvptx64"))]
#[inline(always)]
fn edge(px: f32, py: f32, qx: f32, qy: f32) -> f32 {
    px * qy - py * qx
}

#[derive(Clone, Copy)]
pub struct CompactTracer(pub Accel);

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Word4([u32; 4]);

/// The ray in the space of the tree being walked.
#[derive(Clone, Copy)]
struct Local {
    o: V3,
    inv: V3,
    shear: Shear,
    /// flips slots into visiting order, for four slots at once
    order: u32,
}
impl Local {
    #[inline(always)]
    fn new(o: V3, d: V3) -> Local {
        let inv = d.map(inverse);
        let bit = |x: f32, b: u32| if x < 0.0 { 0 } else { b };
        Local { o, inv, shear: Shear::new(d), order: (bit(inv.x, 1) | bit(inv.y, 2) | bit(inv.z, 4)) * 0x0101_0101 }
    }
}

const TOP: u32 = !0;
/// A group of nodes has bits above these, one of triangles only these.
const TRIANGLES: u32 = 0x00ff_ffff;

impl CompactTracer {
    /// The children that the ray meets: (nodes: base, order bits and `inner`), (triangles: base, bits).
    #[inline(always)]
    unsafe fn children(n: *const CompactNode, r: &Local, tmin: f32, tmax: f32) -> ((u32, u32), (u32, u32)) {
        unsafe {
            let w = n as *const Word4;
            let ([ox, oy, oz, head], [child_base, leaf_base, meta0, meta1], w2, w3, w4) = ((*w).0, (*w.add(1)).0, (*w.add(2)).0, (*w.add(3)).0, (*w.add(4)).0);
            let origin = v3(f32::from_bits(ox), f32::from_bits(oy), f32::from_bits(oz));
            let cell = v3(f32::from_bits((head & 0xff) << 23), f32::from_bits((head >> 8 & 0xff) << 23), f32::from_bits((head >> 16 & 0xff) << 23));
            let (step, start) = (cell * r.inv, (origin - r.o) * r.inv);
            // lo: x x y y z z, hi: x x y y z z
            let planes = [w2[0], w2[1], w2[2], w2[3], w3[0], w3[1], w3[2], w3[3], w4[0], w4[1], w4[2], w4[3]];
            let mut hits = 0u32;
            let mut half = 0usize;
            while half < 2 {
                let meta = if half == 0 { meta0 } else { meta1 };
                let inner = (meta & (meta << 1)) & 0x1010_1010;
                let bits = (meta ^ (r.order & (inner >> 4) * 0xff)) & 0x1f1f_1f1f;
                let kinds = (meta >> 5) & 0x0707_0707;
                let pick = |k: usize, inv: f32| {
                    let (lo, hi) = (planes[k * 2 + half], planes[k * 2 + half + 6]);
                    if inv < 0.0 { (hi, lo) } else { (lo, hi) }
                };
                let ((nx, fx), (ny, fy), (nz, fz)) = (pick(0, r.inv.x), pick(1, r.inv.y), pick(2, r.inv.z));
                let mut s = 0u32;
                while s < 32 {
                    let at = |w: u32, step: f32, start: f32| (w >> s & 0xff) as f32 * step + start;
                    let near = f32::max(f32::max(at(nx, step.x, start.x), at(ny, step.y, start.y)), f32::max(at(nz, step.z, start.z), tmin));
                    let far = f32::min(f32::min(at(fx, step.x, start.x), at(fy, step.y, start.y)), at(fz, step.z, start.z));
                    if near <= f32::min(far * SLACK, tmax) {
                        hits |= (kinds >> s & 0xff) << (bits >> s & 0x1f);
                    }
                    s += 8;
                }
                half += 1;
            }
            ((child_base, hits & !TRIANGLES | head >> 24), (leaf_base, hits & TRIANGLES))
        }
    }

    #[inline(always)]
    unsafe fn triangle(t: *const Tri, r: &Local, tmin: f32, instance: u32, hit: &mut Hit) -> bool {
        unsafe {
            let w = t as *const Word4;
            let (wa, wb, wc) = ((*w).0, (*w.add(1)).0, (*w.add(2)).0);
            let corner = |w: [u32; 4]| {
                let p = permute(v3(f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2])) - r.o, r.shear.main);
                v3(p.x - r.shear.sx * p.z, p.y - r.shear.sy * p.z, p.z)
            };
            let (a, b, c) = (corner(wa), corner(wb), corner(wc));
            let (u, v, w) = (edge(c.x, c.y, b.x, b.y), edge(a.x, a.y, c.x, c.y), edge(b.x, b.y, a.x, a.y));
            let det = u + v + w;
            if (f32::min(u, f32::min(v, w)) < 0.0 && f32::max(u, f32::max(v, w)) > 0.0) || det == 0.0 {
                return false;
            }
            let id = 1.0 / det;
            let t = (u * a.z + v * b.z + w * c.z) * r.shear.sz * id;
            if t > tmin && t < hit.t {
                *hit = Hit { t, u: v * id, v: w * id, prim: wa[3], instance };
                return true;
            }
            false
        }
    }

    // inlined although the kernel traces in many places: a call costs up to 40 %
    #[inline(always)]
    unsafe fn walk(&self, wo: V3, wd: V3, tmin: f32, tmax: f32, mask: u32, any: bool) -> Hit {
        unsafe {
            let accel = &self.0;
            if accel.instance_count == 0 || !finite(wo, wd) {
                return Hit::MISS;
            }
            let mut hit = Hit { t: tmax, ..Hit::MISS };
            // per level at most one group of nodes and one of leaves stays behind, in each of two trees
            let mut stack = MaybeUninit::<[(u32, u32); MAX_DEPTH * 2 + 4]>::uninit();
            let stack: *mut (u32, u32) = stack.as_mut_ptr().cast();
            let (mut sp, mut floor) = (0usize, 0usize);
            let mut ray = Local::new(wo, wd);
            let mut nodes = accel.nodes as *const CompactNode;
            let mut tris = core::ptr::null::<Tri>();
            let mut inside = TOP;
            let mut group = (0u32, 0x8000_0000u32);
            loop {
                let mut leaves = if group.1 > TRIANGLES {
                    let bit = 31 - group.1.leading_zeros();
                    group.1 ^= 1 << bit;
                    let slot = (bit - 24) ^ (ray.order & 7);
                    let n = nodes.add((group.0 + (group.1 & 0xff & !(!0 << slot)).count_ones()) as usize);
                    if group.1 > TRIANGLES {
                        *stack.add(sp) = group;
                        sp += 1;
                    }
                    let (g, l) = Self::children(n, &ray, tmin, hit.t);
                    group = g;
                    l
                } else {
                    core::mem::replace(&mut group, (0, 0))
                };
                while leaves.1 != 0 {
                    let bit = 31 - leaves.1.leading_zeros();
                    leaves.1 ^= 1 << bit;
                    let k = (leaves.0 + bit) as usize;
                    if inside != TOP {
                        if Self::triangle(tris.add(k), &ray, tmin, inside, &mut hit) && any {
                            return hit;
                        }
                        continue;
                    }
                    let i = &*accel.instances.add(k);
                    if i.mask & mask == 0 {
                        continue;
                    }
                    if group.1 > TRIANGLES {
                        *stack.add(sp) = group;
                        sp += 1;
                    }
                    if leaves.1 != 0 {
                        *stack.add(sp) = leaves;
                        sp += 1;
                    }
                    floor = sp;
                    inside = i.index;
                    (nodes, tris) = (i.nodes as _, i.tris as _);
                    ray = Local::new(i.world_to_object.point(wo), i.world_to_object.vector(wd));
                    group = (0, 0x8000_0000);
                    break;
                }
                if group.1 <= TRIANGLES {
                    if sp == floor && inside != TOP {
                        inside = TOP;
                        floor = 0;
                        nodes = accel.nodes as _;
                        ray = Local::new(wo, wd);
                    }
                    if sp == 0 {
                        return if hit.is_miss() { Hit::MISS } else { hit };
                    }
                    sp -= 1;
                    group = *stack.add(sp);
                }
            }
        }
    }
}
impl Tracer for CompactTracer {
    #[inline(always)]
    unsafe fn closest(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> Hit {
        unsafe { self.walk(o, d, tmin, tmax, mask, false) }
    }
    #[inline(always)]
    unsafe fn blocked(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> bool {
        unsafe { !self.walk(o, d, tmin, tmax, mask, true).is_miss() }
    }
}
