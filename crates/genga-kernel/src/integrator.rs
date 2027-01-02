//! [`pixel_of`] is called for every pixel of a launch, on every device. This file has what the path
//! tracer ([`path`]) and anime ([`toon`]) share. The code is compiled into several kernels
//! ([`KERNELS`]); scenes without media, skin or see-through shadows run one that knows nothing of them.
//!
//! Direct light: candidates from the light tree, the suns and the sky are weighed by what they would
//! contribute without shadows, one survives and gets the shadow ray (resampled importance sampling).
//! Rays that run into a light by chance share the work by multiple importance sampling.
//!
//! What GPUs like, measured: function calls in the loop cost far more than the arithmetic in them, so
//! everything hot is inlined and appears once per kernel; whatever lives across a ray is expensive.

use crate::{bsdf, develop, film, math::*, path::{self, *}, sampling::*, shade::*, svm, toon, trace::*, types::*, volume};

/// Names of the kernels; [`kernel_of`] says which one a launch needs.
pub const KERNELS: [&str; 8] = ["path", "skin", "nearby", "fog", "full", "toon", "solid", "film"];
/// path tracing of plain surfaces
pub const PATH: usize = 0;
/// ... and light under the skin, shadows of leaves and coloured glass, glowing textures
pub const SKIN: usize = 1;
/// ... and materials that ask what is near them (the Ambient Occlusion node: worn edges, dirt in corners)
pub const NEARBY: usize = 2;
/// light under the skin, clear shadows and media
pub const FOG: usize = 3;
/// all of it, and shadow catchers, toon materials and questions that are only known while a material runs
pub const FULL: usize = 4;
/// anime, buffers for ink lines
pub const TOON: usize = 5;
pub const SOLID: usize = 6;
/// averages, clean pixels, counting, the finished picture: no rays
pub const FILM: usize = 7;

#[inline(always)]
pub fn kernel_of(p: &Params) -> usize {
    match p.mode {
        MODE_PATH if p.settings.flags & SET_RARE != 0 => FULL,
        MODE_PATH if p.settings.flags & (SET_VOLUMES | SET_NEARBY) == SET_VOLUMES | SET_NEARBY => FULL,
        MODE_PATH if p.settings.flags & SET_VOLUMES != 0 => FOG,
        MODE_PATH if p.settings.flags & SET_NEARBY != 0 => NEARBY,
        MODE_PATH if p.settings.flags & SET_RICH != 0 => SKIN,
        MODE_PATH => PATH,
        MODE_CELLS => FOG,
        MODE_TOON | MODE_TOON_FINE | MODE_GUIDES => TOON,
        MODE_SOLID => SOLID,
        _ => FILM,
    }
}

/// Compute one pixel, whatever the launch is for.
#[inline(always)]
pub unsafe fn pixel<T: Tracer>(p: &Params, tracer: &T, x: u32, y: u32) {
    unsafe {
        match kernel_of(p) {
            PATH => pixel_of::<T, PATH>(p, tracer, x, y),
            SKIN => pixel_of::<T, SKIN>(p, tracer, x, y),
            NEARBY => pixel_of::<T, NEARBY>(p, tracer, x, y),
            FOG => pixel_of::<T, FOG>(p, tracer, x, y),
            FULL => pixel_of::<T, FULL>(p, tracer, x, y),
            TOON => pixel_of::<T, TOON>(p, tracer, x, y),
            SOLID => pixel_of::<T, SOLID>(p, tracer, x, y),
            _ => pixel_of::<T, FILM>(p, tracer, x, y),
        }
    }
}
/// The part of [`pixel`] that belongs in one kernel: `KERNEL` = [`kernel_of`] the launch.
#[inline(always)]
pub unsafe fn pixel_of<T: Tracer, const KERNEL: usize>(p: &Params, tracer: &T, x: u32, y: u32) {
    unsafe {
        let (x, y) = (x + p.x0, y + p.y0);
        match KERNEL {
            PATH => path::pixel::<T, 0>(p, tracer, x, y),
            SKIN => path::pixel::<T, { WITH_SKIN | WITH_CLEAR }>(p, tracer, x, y),
            NEARBY => path::pixel::<T, { WITH_SKIN | WITH_CLEAR | WITH_NEARBY }>(p, tracer, x, y),
            FOG if p.mode == MODE_CELLS => volume::measure::<T>(p, x, y),
            FOG => path::pixel::<T, { WITH_SKIN | WITH_CLEAR | WITH_MEDIA }>(p, tracer, x, y),
            FULL => path::pixel::<T, { WITH_SKIN | WITH_CLEAR | WITH_MEDIA | WITH_RARE | WITH_NEARBY }>(p, tracer, x, y),
            TOON => toon::pixel(p, tracer, x, y),
            SOLID => toon::solid(p, tracer, x, y),
            _ => match p.mode {
                MODE_RESOLVE => film::resolve(p, x, y),
                MODE_CONVERGE => film::converge(p, x, y),
                MODE_COUNT => film::count(p, x),
                MODE_OVER => film::over(p, x, y),
                _ => develop::pixel(p, x, y),
            },
        }
    }
}

/// What one launch adds to a pixel.
pub(crate) struct Sums {
    pub color: V4,
    pub half: V3,
    pub albedo: V3,
    pub normal: V4,
    pub motion: V2,
    pub behind: V4,
    /// shadowed light, unshadowed light, coverage
    pub caught: V3,
    pub rays: u32,
}
impl Sums {
    /// Run `one(sample, sums)` for every sample of this launch and add the results to the film.
    #[inline(always)]
    pub unsafe fn collect(p: &Params, x: u32, y: u32, one: impl Fn(u32, &mut Sums)) {
        unsafe {
            let f = &p.film;
            // ink lines have buffers of their own
            let guides = p.mode == MODE_GUIDES;
            let i = if guides { 0 } else { (y * p.width + x) as usize };
            let before = if guides { V4::splat(0.0) } else { *f.half.add(i) };
            // finished already
            if before.w < 0.0 {
                return;
            }
            let mut s = Sums { color: V4::splat(0.0), half: V3::ZERO, albedo: V3::ZERO, normal: V4::splat(0.0), motion: v2(0.0, 0.0), behind: V4::splat(0.0), caught: V3::ZERO, rays: 0 };
            let first = before.w as u32;
            let mut k = 0;
            while k < p.samples {
                let c = s.color;
                one(first + k, &mut s);
                if (first + k) & 1 == 1 {
                    s.half += s.color.xyz() - c.xyz();
                }
                k += 1;
            }
            if guides {
                return;
            }
            let add = |b: *mut V4, v: V4| *b.add(i) = *b.add(i) + v;
            add(f.color, s.color);
            *f.half.add(i) = (before.xyz() + s.half).extend((first + p.samples) as f32);
            add(f.albedo, s.albedo.extend(s.rays as f32));
            add(f.normal, s.normal);
            add(f.motion, v4(s.motion.x, s.motion.y, 0.0, 0.0));
            if p.settings.flags & SET_CATCHERS != 0 {
                add(f.behind, s.behind);
                add(f.caught, s.caught.extend(0.0));
            }
        }
    }
}

/// Where a ray met a triangle.
pub(crate) struct Spot {
    pub input: ShadeInput,
    /// point to leave from on the viewer's side, lifted to the smooth surface that the normals suggest
    lifted: V3,
    /// safe distance to step off the surface
    pub off: f32,
    pub material: u32,
}
impl Spot {
    /// Rays start here: on the viewer's side ...
    #[inline(always)]
    pub fn front(&self) -> V3 {
        self.lifted + self.input.geo_normal * self.off
    }
    /// ... and on the other one.
    #[inline(always)]
    pub fn back(&self) -> V3 {
        self.input.position - self.input.geo_normal * self.off
    }
}

// random number patterns: two for the camera, then a block per bounce
pub(crate) const DIM_FILTER: u32 = 0;
pub(crate) const DIM_LENS: u32 = 1;
pub(crate) const DIM_BOUNCE: u32 = 2;
pub(crate) const DIMS: u32 = 8;
pub(crate) const D_SHADER: u32 = 0;
pub(crate) const D_LIGHT: u32 = 1;
pub(crate) const D_LIGHT_UV: u32 = 2;
pub(crate) const D_LOBE: u32 = 3;
pub(crate) const D_DIR: u32 = 4;
pub(crate) const D_FOG: u32 = 5;
pub(crate) const D_FOG_UV: u32 = 6;
pub(crate) const D_FOG_PICK: u32 = 7;

/// Up to this many lamps every point looks at each; the same for suns.
pub const LOOK_AT_ALL: u32 = 4;

/// What the material at `s` does; `start`: its surface program, or with `through` the one that tells
/// how much light gets through (the answer is in `color`).
#[inline(always)]
pub(crate) unsafe fn closure<T: Tracer>(p: &Params, tracer: &T, m: &MaterialData, s: &Spot, start: u32, through: bool) -> Closure {
    unsafe {
        if m.flags & (MAT_CONSTANT | MAT_VOLUME_ONLY) != 0 {
            return constant(p, s, through);
        }
        tracer.reorder(s.material, 6);
        let given = ahead(p, tracer, m.asks, s, s.input.rnd, Question::MANY);
        answered(tracer, s.off, s.input.rnd, |answers, known| input_program::<T>(p, s.input, start, through, given, answers, known))
    }
}
/// Run a program until all its questions are answered.
#[inline(always)]
pub(crate) unsafe fn answered<T: Tracer>(tracer: &T, off: f32, rnd: V2, run: impl Fn(V4, u32) -> (Closure, Question)) -> Closure {
    let (mut answers, mut known) = (V4::splat(1.0), 0);
    loop {
        let (c, q) = run(answers, known);
        if q.samples == 0 {
            return c;
        }
        let open = unsafe { openness(tracer, &q, off, rnd) };
        match known {
            0 => answers.x = open,
            1 => answers.y = open,
            2 => answers.z = open,
            _ => answers.w = open,
        }
        known += 1;
    }
}
/// The answers to what a material always asks, before its program runs. `asks`: see `MaterialData::asks`.
#[inline(always)]
pub(crate) unsafe fn ahead<T: Tracer>(p: &Params, tracer: &T, asks: u32, s: &Spot, rnd: V2, most: u32) -> V4 {
    unsafe {
        let mut given = V4::splat(1.0);
        if asks == !0 {
            return given;
        }
        let list = p.programs.code.add(asks as usize);
        let count = *list;
        let mut k = 0;
        while k < count {
            let (what, distance) = (*list.add(1 + 2 * k as usize), f32::from_bits(*list.add(2 + 2 * k as usize)));
            let n = if what & 0x8000 != 0 { -s.input.normal } else { s.input.normal };
            let open = openness(tracer, &Question { p: s.input.position, n, distance, samples: what & 0xff }.at_most(most), s.off, rnd);
            match k {
                0 => given.x = open,
                1 => given.y = open,
                2 => given.z = open,
                _ => given.w = open,
            }
            k += 1;
        }
        given
    }
}
/// Share of rays over the hemisphere around `q.n` that meet nothing within `q.distance`.
#[inline(always)]
unsafe fn openness<T: Tracer>(tracer: &T, q: &Question, off: f32, rnd: V2) -> f32 {
    unsafe {
        let (t, b) = q.n.frame();
        let mut open = 0;
        let mut k = 0;
        while k < q.samples {
            let u = v2(fract(rnd.x + k as f32 * 0.754_877_7), fract(rnd.y + k as f32 * 0.569_840_3));
            let c = cosine_hemisphere(u);
            if !tracer.blocked(q.p + q.n * off, t * c.x + b * c.y + q.n * c.z, 0.0, if q.distance > 0.0 { q.distance } else { f32::INFINITY }, SEE_SHADOW | SEE_SHADOW_CLEAR) {
                open += 1;
            }
            k += 1;
        }
        open as f32 / q.samples as f32
    }
}
/// The same for a material that is alike everywhere (and not brushed: then its tangent matters).
#[inline(always)]
pub(crate) unsafe fn constant(p: &Params, s: &Spot, through: bool) -> Closure {
    unsafe {
        let mut c = *aligned(p.closures.add(s.material as usize));
        (c.normal, c.coat_normal, c.tangent) = (s.input.normal, s.input.normal, s.input.tangent);
        if through {
            c.color = bsdf::transmittance(&c);
        }
        c
    }
}
/// A surface that rays do not notice.
#[inline(always)]
pub(crate) fn absent(m: &MaterialData, i: &ShadeInput) -> bool {
    m.flags & MAT_VOLUME_ONLY != 0 || (m.flags & MAT_CULL != 0 && i.backfacing > 0.0)
}

/// Light reaching the camera, fireflies cut off. Broken numbers never get into the picture.
#[inline(always)]
pub(crate) fn add(p: &Params, out: &mut Sums, caught: bool, c: V3, indirect: bool) {
    let limit = if indirect { p.settings.clamp_indirect } else { p.settings.clamp_direct };
    let sum = c.x + c.y + c.z;
    if !(sum > 0.0) || !sum.is_finite() {
        return;
    }
    let c = if limit > 0.0 && sum > 3.0 * limit { c * (3.0 * limit / sum) } else { c };
    if caught {
        out.behind += c.extend(0.0);
    } else {
        out.color += c.extend(0.0);
    }
}
#[inline(always)]
pub(crate) fn cover(out: &mut Sums, caught: bool, a: f32) {
    if caught { out.behind.w += a } else { out.color.w += a }
}
/// 0..1: how much of a point this far away has faded.
#[inline(always)]
pub(crate) fn mist(p: &Params, depth: f32) -> f32 {
    let x = saturate((depth - p.world.mist_start) / p.world.mist_depth);
    x * (2.0 - x)
}

/// The world as sharp rays see it, without suns.
#[inline(always)]
pub(crate) unsafe fn backdrop<T: Tracer>(p: &Params, d: V3, ray: u32, bounce: u32, spread: f32) -> V3 {
    unsafe {
        let w = &p.world;
        let c = if w.start == !0 {
            w.constant
        } else {
            world_program::<T>(p, d.x, d.y, d.z, ray, bounce, spread)
        };
        if bounce > 0 || w.mist_depth <= 0.0 {
            return c;
        }
        // the horizon sinks into the haze, the zenith stays clear
        let m = 1.0 - smoothstep(-0.02, 0.22, d.z);
        c.lerp(w.mist_color, m * m)
    }
}

// The interpreter of the node programs is called, not built in: the stack frame of a function that traces
// rays moves with the thread whenever the threads are sorted, and the interpreter needs a big one. Measured:
// 900 instead of 60 bytes there make a whole picture 2.5 times slower. Everything goes in and out by value,
// a pointer would point into that frame again.
/// What the program of a material says about a hit; `through`: the program for shadow rays.
#[inline(never)]
#[allow(improper_ctypes_definitions)]
pub(crate) unsafe extern "C" fn surface_program<T: Tracer>(p: &Params, hit: Hit, d: V3, travelled: f32, width: f32, ray: u32, depth: u32, rnd: V2, start: u32, through: bool) -> Closure {
    unsafe {
        let p = T::launched(p);
        let inst = &*aligned(p.instances.add(hit.instance as usize));
        let (mut s, corners) = locate(p, inst, &hit, d, travelled, width, ray, depth, rnd, false);
        detail(p, inst, &hit, &mut s, &corners, v2(p.width as f32, p.height as f32));
        svm::material_apart(&p.programs, start, through, &s.input, &Questions::new(V4::splat(1.0), V4::splat(1.0), Questions::MOST))
    }
}
/// The same for materials that ask about their surroundings, with the answers that were known in advance.
#[inline(never)]
#[allow(improper_ctypes_definitions)]
pub(crate) unsafe extern "C" fn given_program<T: Tracer>(p: &Params, hit: Hit, d: V3, travelled: f32, width: f32, ray: u32, depth: u32, rnd: V2, start: u32, through: bool, given: V4) -> Closure {
    unsafe {
        let p = T::launched(p);
        let inst = &*aligned(p.instances.add(hit.instance as usize));
        let (mut s, corners) = locate(p, inst, &hit, d, travelled, width, ray, depth, rnd, false);
        detail(p, inst, &hit, &mut s, &corners, v2(p.width as f32, p.height as f32));
        svm::material_apart(&p.programs, start, through, &s.input, &Questions::new(given, V4::splat(1.0), Questions::MOST))
    }
}
/// The same for a hit that is worked out already (see [`answered`]).
#[inline(never)]
#[allow(improper_ctypes_definitions)]
pub(crate) unsafe extern "C" fn input_program<T: Tracer>(p: &Params, input: ShadeInput, start: u32, through: bool, given: V4, answers: V4, known: u32) -> (Closure, Question) {
    unsafe {
        let q = Questions::new(given, answers, known);
        let c = svm::material_apart(&T::launched(p).programs, start, through, &input, &q);
        (c, q.next.get())
    }
}
#[inline(never)]
#[allow(improper_ctypes_definitions)]
unsafe extern "C" fn world_program<T: Tracer>(p: &Params, x: f32, y: f32, z: f32, ray: u32, bounce: u32, spread: f32) -> V3 {
    unsafe {
        let p = T::launched(p);
        let input = ShadeInput { ray, ray_depth: bounce as f32, time: p.settings.time, frame: p.settings.frame, footprint: spread, footprint_uv: spread * (0.5 * INV_PI), ..ShadeInput::NEUTRAL };
        svm::world(&p.programs, p.world.start, v3(x, y, z), &input)
    }
}
/// The medium of an object (or the world: `instance` = !0) at `x`, seen along `d` after `t` metres.
#[inline(never)]
#[allow(improper_ctypes_definitions)]
pub(crate) unsafe extern "C" fn medium_program<T: Tracer>(p: &Params, start: u32, instance: u32, x: V3, d: V3, t: f32) -> Medium {
    unsafe {
        let p = T::launched(p);
        let mut s = ShadeInput { position: x, incoming: -d, normal: -d, geo_normal: -d, object_position: x, generated: x, ray_length: t, time: p.settings.time, frame: p.settings.frame, ..ShadeInput::NEUTRAL };
        if instance != !0 {
            let inst = &*aligned(p.instances.add(instance as usize));
            let mesh = &*aligned(p.meshes.add(inst.mesh as usize));
            s.object_to_world = inst.object_to_world;
            s.world_to_object = inst.world_to_object;
            s.object_position = inst.world_to_object.point(x);
            s.generated = (s.object_position - mesh.lo) * mesh.size.map(|v| if v > 0.0 { 1.0 / v } else { 0.0 });
            s.object_color = inst.color;
            s.object_random = inst.random;
        }
        svm::medium(&p.programs, start, &s)
    }
}
/// What [`detail`] wants to know from [`locate`].
pub(crate) struct Corners {
    index: [u32; 3],
    /// where, on the object, and the edges from the first corner
    q: V3,
    e1: V3,
    e2: V3,
    /// the interpolated normal, before anything is done to it
    n: V3,
    /// -1: seen from behind; winding against the normals
    side: f32,
    front: f32,
}
/// Look up everything about a hit. `from_inside`: normals point away from where the ray came from.
#[inline(always)]
pub(crate) unsafe fn spot(p: &Params, inst: &InstanceData, hit: &Hit, d: V3, travelled: f32, width: f32, ray: u32, depth: u32, rnd: V2, size: V2, from_inside: bool) -> Spot {
    unsafe {
        let (mut s, c) = locate(p, inst, hit, d, travelled, width, ray, depth, rnd, from_inside);
        detail(p, inst, hit, &mut s, &c, size);
        s
    }
}
/// Position, normals and material of a hit: all that surfaces need that are alike everywhere.
#[inline(always)]
pub(crate) unsafe fn locate(p: &Params, inst: &InstanceData, hit: &Hit, d: V3, travelled: f32, width: f32, ray: u32, depth: u32, rnd: V2, from_inside: bool) -> (Spot, Corners) {
    unsafe {
        let m = &*aligned(p.meshes.add(inst.mesh as usize));
        let t = *m.indices.add(hit.prim as usize);
        let v = |k: usize| *m.positions.add(t[k] as usize);
        let nn = |k: usize| *m.normals.add(t[k] as usize);
        let (v0, v1, v2_) = (v(0), v(1), v(2));
        let (w0, w1, w2) = (1.0 - hit.u - hit.v, hit.u, hit.v);
        let (e1, e2) = (v1 - v0, v2_ - v0);
        let q = v0 + e1 * w1 + e2 * w2;
        let pos = inst.object_to_world.point(q);
        let cross = e1.cross(e2);
        let geo = inst.world_to_object.transpose_vector(cross * (1.0 / max(max(abs(cross.x), abs(cross.y)), max(abs(cross.z), 1e-30)))).normalize();
        let (n0, n1, n2) = (nn(0), nn(1), nn(2));
        let sn = n0 * w0 + n1 * w1 + n2 * w2;
        let mut n = inst.world_to_object.transpose_vector(sn);
        n = if n.length_sq() > 1e-24 { n.normalize() } else { geo };
        // normals and winding may disagree (mirrored parts, imported files): normals win
        let front = if n.dot(geo) < 0.0 { -1.0 } else { 1.0 };
        let geo = geo * front;
        let back = geo.dot(d) > 0.0;
        let side = if back != from_inside { -1.0 } else { 1.0 };
        let (geo, n) = (geo * side, n * side);

        // Smooth normals on flat triangles promise a rounder surface. Shadow rays start from there,
        // otherwise the borders of the triangles show in the shade (Hanika 2021).
        let bulge = |a: V3, na: V3| {
            let r = q - a;
            let k = r.dot(na) * side;
            if k < 0.0 { na * (k * side) } else { V3::ZERO }
        };
        let lift = bulge(v0, n0) * w0 + bulge(v1, n1) * w1 + bulge(v2_, n2) * w2;
        let lifted = pos - inst.object_to_world.vector(lift);

        let largest = max(max(abs(pos.x), abs(pos.y)), abs(pos.z));
        let slot = min(*m.tri_material.add(hit.prim as usize) as f32, (inst.slot_count - 1) as f32) as u32;
        let s = Spot {
            input: ShadeInput {
                position: pos, normal: n, geo_normal: geo, incoming: -d, backfacing: if back { 1.0 } else { 0.0 }, ray, ray_length: travelled, ray_depth: depth as f32, time: p.settings.time, frame: p.settings.frame, rnd,
                footprint: width / max(abs(d.dot(geo)), 0.15), tangent: V3::ZERO, ..ShadeInput::NEUTRAL
            },
            lifted,
            off: inst.offset.x + inst.offset.y * largest,
            material: *p.slots.add((inst.slots + slot) as usize),
        };
        (s, Corners { index: t, q, e1, e2, n: sn, side, front })
    }
}
/// The rest, for surfaces that change from place to place.
#[inline(always)]
pub(crate) unsafe fn detail(p: &Params, inst: &InstanceData, hit: &Hit, s: &mut Spot, c: &Corners, size: V2) {
    unsafe {
        let m = &*aligned(p.meshes.add(inst.mesh as usize));
        let (t, e1, e2) = (c.index, c.e1, c.e2);
        let (w0, w1, w2) = (1.0 - hit.u - hit.v, hit.u, hit.v);
        let size_inv = m.size.map(|v| if v > 0.0 { 1.0 / v } else { 0.0 });
        let i = &mut s.input;
        let (pos, n) = (i.position, i.normal);
        (i.object_position, i.object_normal, i.generated, i.generated_scale) = (c.q, (c.n * c.side).normalize(), (c.q - m.lo) * size_inv, size_inv);
        i.barycentric = v2(w1, w2);
        (i.object_to_world, i.world_to_object, i.object_color, i.object_random) = (inst.object_to_world, inst.world_to_object, inst.color, inst.random);
        (i.object_index, i.particle_age) = (inst.pass_index, inst.particle_age);
        i.material_index = (*p.materials.add(s.material as usize)).index;
        // edges in the world, and how the second and third corner's weights grow along the surface
        let (l1, l2) = (inst.object_to_world.vector(e1), inst.object_to_world.vector(e2));
        let x = l1.cross(l2);
        let big = max(x.length_sq(), 1e-38);
        let (g1, g2) = (l2.cross(x) * (1.0 / big), x.cross(l1) * (1.0 / big));
        let high = |w: f32, e2: f32| w * w * big / max(e2, 1e-38);
        i.edge_distance = sqrt(min(high(w0, (l2 - l1).length_sq()), min(high(w1, l2.length_sq()), high(w2, l1.length_sq()))));
        (i.grad_u, i.grad_v) = (V3::ZERO, V3::ZERO);
        if !m.uvs.is_null() {
            let uv = |k: usize| *m.uvs.add(t[k] as usize);
            let (t0, t1, t2) = (uv(0), uv(1), uv(2));
            i.uv = t0 * w0 + t1 * w1 + t2 * w2;
            let (a, b) = (t1 - t0, t2 - t0);
            let det = a.x * b.y - a.y * b.x;
            if abs(det) > 1e-20 {
                let du = inst.object_to_world.vector((e1 * b.y - e2 * a.y) * copysign(1.0, det));
                let flat = du - n * du.dot(n);
                if flat.length_sq() > 1e-24 {
                    i.tangent = flat.normalize();
                }
                i.tangent_sign = copysign(1.0, det) * c.side * c.front;
                i.footprint_uv = i.footprint * sqrt(abs(det) / max(sqrt(big), 1e-20));
                (i.grad_u, i.grad_v) = (g1 * a.x + g2 * b.x, g1 * a.y + g2 * b.y);
            }
        }
        if !m.colors.is_null() {
            let c = |k: usize| *m.colors.add(t[k] as usize);
            i.color = c(0) * w0 + c(1) * w1 + c(2) * w2;
        }
        if !m.islands.is_null() {
            i.random_per_island = unit(hash(*m.islands.add(hit.prim as usize) + 1));
        }
        let c = p.camera.to_camera.point(pos);
        i.camera_position = v3(c.x, c.y, -c.z);
        (i.camera_right, i.camera_up) = (p.camera.to_camera.r[0].xyz(), p.camera.to_camera.r[1].xyz());
        let w = p.camera.project(pos, false, false, size);
        i.window = v2(w.x / size.x, 1.0 - w.y / size.y);
    }
}
/// The same spot of the same triangle one frame ago, in the world.
#[inline(always)]
pub(crate) unsafe fn before(p: &Params, inst: &InstanceData, hit: &Hit) -> V3 {
    unsafe {
        let m = &*p.meshes.add(inst.mesh as usize);
        let t = *m.indices.add(hit.prim as usize);
        let from = if inst.previous.is_null() { m.positions } else { inst.previous };
        let v = |k: usize| *from.add(t[k] as usize);
        (*p.previous.add(hit.instance as usize)).point(v(0) * (1.0 - hit.u - hit.v) + v(1) * hit.u + v(2) * hit.v)
    }
}
