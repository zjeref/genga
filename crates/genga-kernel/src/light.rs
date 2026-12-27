//! Lights: lamps, glowing triangles and the sky; choosing one of thousands, and points on them.
//!
//! Lamps and triangles sit in a tree whose nodes know power, place and direction of what is below.
//! Walking down it picks a light with a probability close to what it contributes (Conty Estevez &
//! Kulla 2018), and the same probability can be asked for again when a ray hits the light by chance.

use crate::{math::*, sampling, types::*};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lights {
    /// first lamps that every point looks at, then the lights in the tree (lamps, triangles), then suns
    pub list: *const Light,
    pub nodes: *const LightNode,
    /// the way down the tree to each light in it, one bit per level
    pub trails: *const u32,
    /// share of the power of all lights in the tree that comes before each; one more entry than lights
    pub sums: *const f32,
    /// `guide[k]`: the light at `k` / count of the power, where to start looking in `sums`
    pub guide: *const u32,
    /// light index per triangle of the instances that glow, or !0
    pub of_triangle: *const u32,
    /// all but the suns
    pub local_count: u32,
    pub sun_count: u32,
    /// instances from here on stand for lamps (so that rays can see them) ...
    pub first_instance: u32,
    /// how many at the start of the list are not in the tree
    pub alone: u32,
    /// ... these ones
    pub of_instance: *const u32,
    /// what a drawing is lit by: all lamps, all suns, then one [`LIGHT_THING`] for every thing that glows
    pub drawn: *const Light,
    pub drawn_count: u32,
    pub pad: u32,
}
// addresses on the device, not used on this side
unsafe impl Send for Lights {}
unsafe impl Sync for Lights {}

/// 128 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// centre; for triangles the first corner; for suns the direction towards it
    pub position: V3,
    pub kind: u32,
    /// half axes of an area light, edges of a triangle; unit axes for spots
    pub x: V3,
    /// of spheres
    pub radius: f32,
    pub y: V3,
    pub area: f32,
    /// where it shines, unit
    pub dir: V3,
    pub flags: u32,
    pub radiance: V3,
    pub diffuse: f32,
    pub specular: f32,
    /// cosine of the half cone angle of a spot, and the width of its soft edge
    pub spot_cos: f32,
    pub spot_smooth: f32,
    /// suns: 1 - cosine of the half angle
    pub sun_size: f32,
    /// triangles: which one
    pub instance: u32,
    pub prim: u32,
    pub pad: [u32; 6],
}
pub const LIGHT_SPHERE: u32 = 0;
pub const LIGHT_SPOT: u32 = 1;
pub const LIGHT_RECT: u32 = 2;
pub const LIGHT_DISK: u32 = 3;
pub const LIGHT_TRIANGLE: u32 = 4;
pub const LIGHT_SUN: u32 = 5;
/// a whole glowing mesh as one light, only in [`Lights::drawn`]: `x` is half its box, `radiance` as if the
/// box were as bright everywhere
pub const LIGHT_THING: u32 = 6;

pub const LIGHT_SHADOW: u32 = 1;
/// rays can run into it, so both ways of finding it share the work
pub const LIGHT_HITTABLE: u32 = 2;
/// colour comes from the material's program, `radiance` is only the average
pub const LIGHT_TEXTURED: u32 = 4;
pub const LIGHT_TWO_SIDED: u32 = 8;
/// the sun disc of a sky: its shader draws it where the view is sharp
pub const LIGHT_IN_SKY: u32 = 16;

/// Two children side by side.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LightNode {
    pub child: [LightBounds; 2],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LightBounds {
    pub lo: V3,
    pub power: f32,
    pub hi: V3,
    /// the node below, if `count` > 1
    pub next: u32,
    /// middle of the directions it shines to
    pub axis: V3,
    /// all surface normals are within this cone ...
    pub cos_normals: f32,
    /// ... and each shines this far around its normal
    pub cos_spread: f32,
    /// the lights in here follow each other in the list; counted from the first one in the tree
    pub first: u32,
    pub count: u32,
    pub pad: u32,
}

/// Where light is gathered.
#[derive(Clone, Copy)]
pub struct Receiver {
    pub p: V3,
    pub n: V3,
    /// light only counts from the side of `n`
    pub one_sided: bool,
    /// not a point but a piece of a ray, from `p` in direction `n`, this long; 0 = a point
    pub len: f32,
}

/// Radius of a group of lights as part of its distance, below which [`Lights::pick`] looks no closer.
const SMALL: f32 = 0.2;

impl LightBounds {
    /// Upper-bound-like guess of what comes from here, and whether the lights in here are so close
    /// together that their power alone tells them apart.
    #[inline(always)]
    pub fn importance(&self, r: &Receiver) -> (f32, bool) {
        if self.power <= 0.0 {
            return (0.0, false);
        }
        let c = (self.lo + self.hi) * 0.5;
        let r2 = (self.hi - c).length_sq();
        let to = c - r.p;
        let d2 = to.length_sq();
        if r.len > 0.0 {
            // what falls on the ray grows with the angle that it fills, seen from the light
            let t = to.dot(r.n);
            let d = sqrt(max(d2 - t * t, r2 * 0.25 + 1e-12));
            return (self.power * (atan2(r.len - t, d) + atan2(t, d)) / d, r2 < SMALL * SMALL * d * d);
        }
        let to = to * rsqrt(max(d2, 1e-20));
        // cone that holds the whole box, seen from the receiver
        let (sin_b, cos_b) = if d2 <= r2 { (0.0, -1.0) } else { let s2 = r2 / d2; (sqrt(s2), sqrt(1.0 - s2)) };
        // cos(max(0, a - b)) for angles below pi
        let less = |ca: f32, sa: f32, cb: f32, sb: f32| if ca >= cb { 1.0 } else { ca * cb + sa * sb };
        let less_sin = |ca: f32, sa: f32, cb: f32, sb: f32| if ca >= cb { 0.0 } else { sa * cb - ca * sb };
        let cw = -self.axis.dot(to);
        let sw = safe_sqrt(1.0 - cw * cw);
        let so = safe_sqrt(1.0 - self.cos_normals * self.cos_normals);
        let (cx, sx) = (less(cw, sw, self.cos_normals, so), less_sin(cw, sw, self.cos_normals, so));
        let cp = if cos_b < 0.0 { 1.0 } else { less(cx, sx, cos_b, sin_b) };
        if cp <= self.cos_spread {
            return (0.0, false);
        }
        let mut i = self.power * max(cp, 0.0) / max(d2, r2 * 0.25 + 1e-12);
        if self.cos_spread <= -0.999 {
            i = self.power / max(d2, r2 * 0.25 + 1e-12);
        }
        let mut ci = r.n.dot(to);
        if !r.one_sided {
            ci = abs(ci);
        }
        let ci = if cos_b < 0.0 { 1.0 } else { less(ci, safe_sqrt(1.0 - ci * ci), cos_b, sin_b) };
        i *= max(ci, 0.0);
        // all shine alike: everywhere, or the same way
        let alike = self.cos_spread <= -0.999 || self.cos_normals > 0.95;
        (i, alike && r2 < SMALL * SMALL * d2)
    }
}

/// A point on a light as seen from somewhere.
#[derive(Clone, Copy)]
pub struct Towards {
    pub dir: V3,
    pub dist: f32,
    pub radiance: V3,
    /// per solid angle; infinite for points
    pub pdf: f32,
}
impl Towards {
    const DARK: Towards = Towards { dir: V3::ZERO, dist: 0.0, radiance: V3::ZERO, pdf: 0.0 };
}

impl Lights {
    /// How many lights of the tree a point looks at, to keep one of them. More only help where all lamps are
    /// in the tree: then the odds of the tree and what a lamp really brings are further apart.
    #[inline(always)]
    pub fn draws(&self) -> u32 {
        if self.local_count == self.alone { 0 } else if self.alone > 0 { 1 } else { 2 }
    }
    /// Pick a lamp or triangle from the tree: index and probability (0 = none can reach the receiver).
    #[inline(always)]
    pub unsafe fn pick(&self, r: &Receiver, mut u: f32) -> (u32, f32) {
        unsafe {
            let (mut node, mut p) = (0u32, 1.0f32);
            let (first, count) = loop {
                let n = &*aligned(self.nodes.add(node as usize));
                let (a, b) = (n.child[0].importance(r), n.child[1].importance(r));
                let sum = a.0 + b.0;
                if !(sum > 0.0) {
                    return (0, 0.0);
                }
                let pa = a.0 / sum;
                let (c, small) = if u < pa {
                    u = min(u / pa, 0.999_999_94);
                    p *= pa;
                    (&n.child[0], a.1)
                } else {
                    u = clamp((u - pa) / (1.0 - pa), 0.0, 0.999_999_94);
                    p *= 1.0 - pa;
                    (&n.child[1], b.1)
                };
                if small || c.count == 1 {
                    break (c.first, c.count);
                }
                node = c.next;
            };
            if count == 1 {
                return (self.alone + first, p);
            }
            let (lo, hi) = (*self.sums.add(first as usize), *self.sums.add((first + count) as usize));
            let x = lo + u * (hi - lo);
            let all = self.local_count - self.alone;
            let g = *self.guide.add(min(x * all as f32, (all - 1) as f32) as usize);
            let mut i = if g < first { first } else { g };
            let mut below = *self.sums.add(i as usize);
            loop {
                let next = *self.sums.add(i as usize + 1);
                if next > x || i + 1 >= first + count {
                    return (self.alone + i, p * (next - below) / (hi - lo));
                }
                below = next;
                i += 1;
            }
        }
    }
    /// The probability with which [`Lights::pick`] returns `light`, one from the tree.
    #[inline(always)]
    pub unsafe fn pick_pdf(&self, r: &Receiver, light: u32) -> f32 {
        unsafe {
            let light = (light - self.alone) as usize;
            let mut trail = *self.trails.add(light);
            let (mut node, mut p) = (0u32, 1.0f32);
            loop {
                let n = &*aligned(self.nodes.add(node as usize));
                let (a, b) = (n.child[0].importance(r), n.child[1].importance(r));
                let sum = a.0 + b.0;
                if !(sum > 0.0) {
                    return 0.0;
                }
                let (c, (i, small)) = if trail & 1 == 0 { (&n.child[0], a) } else { (&n.child[1], b) };
                p *= i / sum;
                if c.count == 1 {
                    return p;
                }
                if small {
                    let (lo, hi) = (*self.sums.add(c.first as usize), *self.sums.add((c.first + c.count) as usize));
                    return p * (*self.sums.add(light + 1) - *self.sums.add(light)) / max(hi - lo, 1e-30);
                }
                trail >>= 1;
                node = c.next;
            }
        }
    }
}

/// Area lights and triangles that fill less than this solid angle are sampled by area.
const FAR: f32 = 0.05;

impl Light {
    #[inline(always)]
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
    /// Brightness of a spot in direction `d` (away from it).
    #[inline(always)]
    pub fn spot(&self, d: V3) -> f32 {
        // measured in the lamp's own, possibly stretched, space
        let z = d.dot(self.dir);
        if z <= 0.0 {
            return 0.0;
        }
        let (x, y) = (d.dot(self.x), d.dot(self.y));
        let c = z * rsqrt(max(x * x + y * y + z * z, 1e-20));
        smooth01((c - self.spot_cos) / max(self.spot_smooth, 1e-6))
    }
    /// The piece of a ray, from where to where, that the light can shine on; empty if the end comes first.
    #[inline(always)]
    pub fn along(&self, o: V3, d: V3, len: f32) -> (f32, f32) {
        if self.kind != LIGHT_SPOT {
            return (0.0, len);
        }
        // cut the ray with the cone, in the lamp's own, possibly stretched, space. The lamp has a size:
        // a cone with its tip further back holds the light from all its points.
        let c2 = self.spot_cos * self.spot_cos;
        let back = self.radius * sqrt(max(max(self.x.length_sq(), self.y.length_sq()), 1.0)) / sqrt(max(1.0 - c2, 1e-4));
        let own = |v: V3| v3(v.dot(self.x), v.dot(self.y), v.dot(self.dir));
        let (q, d) = (own(o - self.position) + v3(0.0, 0.0, back), own(d));
        let a = d.z * d.z - c2 * d.length_sq();
        let a = if abs(a) < 1e-7 { -1e-7 } else { a };
        let b = q.z * d.z - c2 * q.dot(d);
        let c = q.z * q.z - c2 * q.length_sq();
        let root = b * b - a * c;
        if root <= 0.0 {
            return (1.0, 0.0);
        }
        let h = -(b + if b < 0.0 { -sqrt(root) } else { sqrt(root) });
        let (s, t) = (h / a, if h == 0.0 { 0.0 } else { c / h });
        let (s, t) = (min(s, t), max(s, t));
        // there is a second cone on the other side of the lamp
        if a > 0.0 {
            if d.z > 0.0 { (max(t, 0.0), len) } else { (0.0, min(s, len)) }
        } else if q.z + d.z * (s + t) * 0.5 > 0.0 {
            (max(s, 0.0), min(t, len))
        } else {
            (1.0, 0.0)
        }
    }
    /// Pick a point on the light. `u` uniform.
    #[inline(always)]
    pub fn sample(&self, p: V3, u: V2) -> Towards {
        match self.kind {
            LIGHT_SUN => {
                let (t, b) = self.position.frame();
                let c = if self.sun_size > 0.0 { sampling::cone(u, self.sun_size) } else { v3(0.0, 0.0, 1.0) };
                Towards { dir: (t * c.x + b * c.y + self.position * c.z).normalize(), dist: f32::INFINITY, radiance: self.radiance, pdf: if self.sun_size > 0.0 { 1.0 / (TAU * self.sun_size) } else { f32::INFINITY } }
            }
            LIGHT_SPHERE | LIGHT_SPOT => {
                let to = self.position - p;
                let d2 = to.length_sq();
                let r2 = self.radius * self.radius;
                if d2 <= 1e-20 {
                    return Towards::DARK;
                }
                let d = sqrt(d2);
                let axis = to * (1.0 / d);
                let mut s = if r2 <= 0.0 {
                    // `radiance` is intensity here
                    Towards { dir: axis, dist: d, radiance: self.radiance * (1.0 / d2), pdf: f32::INFINITY }
                } else {
                    let size = disc_size(d2, r2);
                    let c = sampling::cone(u, size);
                    let (t, b) = axis.frame();
                    Towards { dir: (t * c.x + b * c.y + axis * c.z).normalize(), dist: d / max(c.z, 1e-6), radiance: self.radiance, pdf: 1.0 / (TAU * size) }
                };
                if self.kind == LIGHT_SPOT {
                    s.radiance *= self.spot(-s.dir);
                }
                s
            }
            LIGHT_RECT => {
                let side = (p - self.position).dot(self.dir);
                if side <= 0.0 {
                    return Towards::DARK;
                }
                if self.solid_angle_guess(p, side) > FAR {
                    let (dir, dist, pdf) = SphericalRect::new(self, p).sample(self, p, u);
                    return Towards { dir, dist, radiance: self.radiance, pdf };
                }
                self.towards(p, self.position + self.x * (2.0 * u.x - 1.0) + self.y * (2.0 * u.y - 1.0))
            }
            LIGHT_DISK => {
                let d = sampling::disk(u);
                self.towards(p, self.position + self.x * d.x + self.y * d.y)
            }
            _ => {
                let b = sampling::triangle(u);
                self.towards(p, self.position + self.x * b.x + self.y * b.y)
            }
        }
    }
    #[inline(always)]
    fn solid_angle_guess(&self, p: V3, side: f32) -> f32 {
        let d2 = (p - self.position).length_sq();
        self.area * side / max(d2 * sqrt(d2), 1e-20)
    }
    #[inline(always)]
    fn towards(&self, p: V3, q: V3) -> Towards {
        let to = q - p;
        let d2 = to.length_sq();
        let dist = sqrt(d2);
        let dir = to * (1.0 / max(dist, 1e-20));
        let mut c = -dir.dot(self.dir);
        if self.has(LIGHT_TWO_SIDED) {
            c = abs(c);
        }
        if c <= 1e-6 || d2 <= 0.0 {
            return Towards::DARK;
        }
        Towards { dir, dist, radiance: self.radiance, pdf: d2 / (c * self.area) }
    }
    /// Density of [`Light::sample`] for a ray from `p` that hit the light `dist` away.
    #[inline(always)]
    pub fn pdf(&self, p: V3, dir: V3, dist: f32) -> f32 {
        match self.kind {
            LIGHT_SUN => 1.0 / (TAU * self.sun_size),
            LIGHT_SPHERE | LIGHT_SPOT => {
                1.0 / (TAU * disc_size((self.position - p).length_sq(), self.radius * self.radius))
            }
            _ => {
                if self.kind == LIGHT_RECT {
                    let side = (p - self.position).dot(self.dir);
                    if self.solid_angle_guess(p, side) > FAR {
                        return SphericalRect::new(self, p).pdf();
                    }
                }
                dist * dist / max(abs(dir.dot(self.dir)) * self.area, 1e-20)
            }
        }
    }
    /// Exact test for lamps, whose stand-in geometry is only a box or a square: distance or nothing.
    #[inline(always)]
    pub fn intersect(&self, o: V3, d: V3, tmin: f32) -> Option<f32> {
        if self.kind == LIGHT_SPHERE || self.kind == LIGHT_SPOT {
            let to = self.position - o;
            let b = to.dot(d);
            if b <= 0.0 {
                return None;
            }
            let t = to.length_sq() / b;
            return if (d * t - to).length_sq() <= self.radius * self.radius && t > tmin { Some(t) } else { None };
        }
        let c = d.dot(self.dir);
        if c >= 0.0 {
            return None;
        }
        let t = (self.position - o).dot(self.dir) / c;
        if t <= tmin {
            return None;
        }
        let q = o + d * t - self.position;
        let (a, b) = (q.dot(self.x) / self.x.length_sq(), q.dot(self.y) / self.y.length_sq());
        let inside = if self.kind == LIGHT_DISK { a * a + b * b <= 1.0 } else { abs(a) <= 1.0 && abs(b) <= 1.0 };
        if inside { Some(t) } else { None }
    }
    /// What a ray in direction `d` sees when it runs into the lamp.
    #[inline(always)]
    pub fn seen(&self, d: V3) -> V3 {
        if self.kind == LIGHT_SPOT { self.radiance * self.spot(-d) } else { self.radiance }
    }
}
/// Point and spot lamps are round discs that face whoever looks at them: seen from any distance, even
/// from inside, the light stays finite. 1 - cosine of the disc's angle.
#[inline(always)]
fn disc_size(d2: f32, r2: f32) -> f32 {
    let k = r2 / d2;
    if k < 1e-3 { k * (0.5 - 0.375 * k) } else { 1.0 - rsqrt(1.0 + k) }
}
#[inline(always)]
fn smooth01(x: f32) -> f32 {
    let t = saturate(x);
    t * t * (3.0 - 2.0 * t)
}

/// Uniform sampling of the solid angle of a rectangle (Urena, Fajardo, King 2013).
struct SphericalRect {
    x: V3,
    y: V3,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    z0: f32,
    b0: f32,
    b1: f32,
    k: f32,
    s: f32,
}
impl SphericalRect {
    #[inline(always)]
    fn new(l: &Light, p: V3) -> SphericalRect {
        let (lx, ly) = (l.x.length(), l.y.length());
        let (x, y) = (l.x * (1.0 / lx), l.y * (1.0 / ly));
        let d = l.position - p;
        let (cx, cy) = (d.dot(x), d.dot(y));
        let z0 = -abs(d.dot(l.dir));
        let (x0, x1, y0, y1) = (cx - lx, cx + lx, cy - ly, cy + ly);
        let nz = |a: f32, b: f32, c: f32, e: f32| {
            let n = v3(a, b, c);
            let _ = e;
            n.z * rsqrt(max(n.length_sq(), 1e-30))
        };
        // z components of the normals of the four planes through p and the edges
        let n0 = nz(0.0, z0, -y0, 0.0);
        let n1 = nz(-z0, 0.0, x1, 0.0);
        let n2 = nz(0.0, -z0, y1, 0.0);
        let n3 = nz(z0, 0.0, -x0, 0.0);
        let g0 = acos(-n0 * n1);
        let g1 = acos(-n1 * n2);
        let g2 = acos(-n2 * n3);
        let g3 = acos(-n3 * n0);
        let k = TAU - g2 - g3;
        SphericalRect { x, y, x0, x1, y0, y1, z0, b0: n0, b1: n2, k, s: max(g0 + g1 - k, 1e-6) }
    }
    #[inline(always)]
    fn pdf(&self) -> f32 {
        1.0 / self.s
    }
    #[inline(always)]
    fn sample(&self, l: &Light, p: V3, u: V2) -> (V3, f32, f32) {
        let au = u.x * self.s + self.k;
        let sn = sin(au);
        let fu = (cos(au) * self.b0 - self.b1) / if abs(sn) < 1e-9 { 1e-9 } else { sn };
        let cu = clamp(copysign(1.0, fu) * rsqrt(fu * fu + self.b0 * self.b0), -1.0, 1.0);
        let xu = clamp(-cu * self.z0 * rsqrt(max(1.0 - cu * cu, 1e-12)), self.x0, self.x1);
        let d = sqrt(xu * xu + self.z0 * self.z0);
        let (h0, h1) = (self.y0 * rsqrt(d * d + self.y0 * self.y0), self.y1 * rsqrt(d * d + self.y1 * self.y1));
        let hv = h0 + u.y * (h1 - h0);
        let yv = if hv * hv < 1.0 - 1e-6 { clamp(hv * d * rsqrt(1.0 - hv * hv), self.y0, self.y1) } else { self.y1 };
        let q = self.x * xu + self.y * yv;
        // back to world space through the light's plane
        let c = l.position - p;
        let z = l.dir * c.dot(l.dir);
        let v = q + z;
        let dist = v.length();
        (v * (1.0 / dist), dist, 1.0 / self.s)
    }
}

// ---------------------------------------------------------------- the sky
impl World {
    /// Column and row, 0..1, of a direction in the picture: see `genga_render::shaders::WorldInfo`.
    #[inline(always)]
    pub fn uv(d: V3) -> V2 {
        let u = 0.5 - atan2(d.y, d.x) * (INV_PI * 0.5);
        v2(u - floor(u), acos(d.z) * INV_PI)
    }
    #[inline(always)]
    pub fn direction(uv: V2) -> V3 {
        let (phi, th) = ((0.5 - uv.x) * TAU, uv.y * PI);
        let s = sin(th);
        v3(cos(phi) * s, sin(phi) * s, cos(th))
    }
    #[inline(always)]
    pub fn is_constant(&self) -> bool {
        self.map.is_null()
    }
    /// Radiance from direction `d`, from the picture.
    #[inline(always)]
    pub unsafe fn radiance(&self, d: V3) -> V3 {
        unsafe {
            if self.map.is_null() {
                return self.constant;
            }
            let uv = Self::uv(d);
            let (w, h) = (self.map_width as f32, self.map_height as f32);
            let (x, y) = (uv.x * w - 0.5, clamp(uv.y * h - 0.5, 0.0, h - 1.0));
            let (fx, fy) = (floor(x), min(floor(y), max(h - 2.0, 0.0)));
            let (tx, ty) = (x - fx, y - fy);
            let x0 = if fx < 0.0 { self.map_width - 1 } else { fx as u32 };
            let x1 = if x0 + 1 >= self.map_width { 0 } else { x0 + 1 };
            let y0 = fy as u32;
            let y1 = if y0 + 1 < self.map_height { y0 + 1 } else { y0 };
            let at = |x: u32, y: u32| (*self.map.add((y * self.map_width + x) as usize)).xyz();
            at(x0, y0).lerp(at(x1, y0), tx).lerp(at(x0, y1).lerp(at(x1, y1), tx), ty)
        }
    }
    #[inline(always)]
    pub unsafe fn sample(&self, u: V2) -> Towards {
        unsafe {
            let (row, fy) = sampling::pick(self.cdf, self.cdf_height, u.y);
            let r = self.cdf.add((self.cdf_height + 1 + row * (self.cdf_width + 1)) as usize);
            let (col, fx) = sampling::pick(r, self.cdf_width, u.x);
            let dir = Self::direction(v2((col as f32 + fx) / self.cdf_width as f32, (row as f32 + fy) / self.cdf_height as f32));
            Towards { dir, dist: f32::INFINITY, radiance: self.radiance(dir), pdf: self.cell_pdf(row, col, dir) }
        }
    }
    #[inline(always)]
    unsafe fn cell_pdf(&self, row: u32, col: u32, d: V3) -> f32 {
        unsafe {
            let pr = *self.cdf.add(row as usize + 1) - *self.cdf.add(row as usize);
            let r = self.cdf.add((self.cdf_height + 1 + row * (self.cdf_width + 1) + col) as usize);
            let pc = *r.add(1) - *r;
            let s = max(safe_sqrt(1.0 - d.z * d.z), 1e-6);
            pr * pc * (self.cdf_width * self.cdf_height) as f32 / (TAU * PI * s)
        }
    }
    #[inline(always)]
    pub unsafe fn pdf(&self, d: V3) -> f32 {
        unsafe {
            let uv = Self::uv(d);
            let row = min(uv.y * self.cdf_height as f32, self.cdf_height as f32 - 1.0) as u32;
            let col = min(uv.x * self.cdf_width as f32, self.cdf_width as f32 - 1.0) as u32;
            self.cell_pdf(row, col, d)
        }
    }
}
