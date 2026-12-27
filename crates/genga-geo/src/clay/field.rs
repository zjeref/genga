//! The signed distance field of a clay model: negative inside, zero on the surface.

use genga_core::*;
use std::f32::consts::TAU;

/// Shapes ready to be measured. Copies and mirror images are parts of their own.
pub struct Field {
    parts: Vec<Part>,
    pub bounds: Aabb,
}
struct Part {
    /// index of the shape in the model (top level)
    shape: u32,
    op: ClayOp,
    /// reach of the transition
    k: f32,
    to_local: Affine3A,
    /// local distances times this are never more than real ones
    scale: f32,
    /// how much faster than 1 per metre the distance may change
    steep: f32,
    kind: Kind,
    twist: f32,
    bend: f32,
    /// taper per metre
    taper: f32,
    taper_limit: f32,
    hollow: f32,
    grow: f32,
    /// cells must not be bigger than this where the surface of the part is
    fine: f32,
    color: Option<Vec3>,
    /// 0 = the object's own material
    material: u16,
}
enum Kind {
    Ellipsoid(Vec3),
    Sphere(f32),
    Box { half: Vec3, round: f32 },
    Cone { r1: f32, r2: f32, half: f32, round: f32 },
    Capsule(Seg),
    Torus { radius: f32, thick: f32, /** sin, cos of half the arc */ cap: Option<Vec2>, turn: Vec2 },
    Tube { segs: Vec<Seg>, chunks: Vec<(Vec3, f32)> },
    Extrude { outline: Vec<Edge>, half: f32, round: f32 },
    Revolve { outline: Vec<Edge>, round: f32 },
    Plane,
    Group(Box<Field>),
}
/// A cone with round ends.
#[derive(Clone, Copy)]
struct Seg {
    a: Vec3,
    ba: Vec3,
    r1: f32,
    r2: f32,
    l2: f32,
    il2: f32,
    rr: f32,
    a2: f32,
}
#[derive(Clone, Copy)]
struct Edge {
    a: Vec2,
    e: Vec2,
    inv: f32,
    /// lies on the axis of a revolved outline: bounds the inside but is no surface
    ghost: bool,
}

/// What a look at a ball of space tells.
pub(super) struct Near {
    /// distance in its middle
    pub d: f32,
    /// the smallest cell that the shapes with a surface here ask for
    pub fine: f32,
    /// how soft the edge of a paint is that runs through; infinite = none
    pub paint: f32,
}

/// `blend` is about the radius of the fillet between two walls.
const REACH: f32 = 1.6;
const CHUNK: usize = 8;

impl Seg {
    fn new(a: Vec3, b: Vec3, r1: f32, r2: f32) -> Seg {
        let ba = b - a;
        let (l2, rr) = (ba.length_squared(), r1 - r2);
        // one end swallows the other: a ball
        if l2 <= rr * rr * 1.0001 + 1e-12 {
            let (c, r) = if r1 >= r2 { (a, r1) } else { (b, r2) };
            return Seg { a: c, ba: Vec3::ZERO, r1: r, r2: r, l2: 0.0, il2: 0.0, rr: 0.0, a2: 0.0 };
        }
        Seg { a, ba, r1, r2, l2, il2: 1.0 / l2, rr, a2: l2 - rr * rr }
    }
    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        let pa = p - self.a;
        if self.l2 == 0.0 {
            return pa.length() - self.r1;
        }
        let y = pa.dot(self.ba);
        let z = y - self.l2;
        let x2 = (pa * self.l2 - self.ba * y).length_squared();
        let (y2, z2) = (y * y * self.l2, z * z * self.l2);
        let k = self.rr.signum() * self.rr * self.rr * x2;
        if z.signum() * self.a2 * z2 > k {
            return (x2 + z2).sqrt() * self.il2 - self.r2;
        }
        if y.signum() * self.a2 * y2 < k {
            return (x2 + y2).sqrt() * self.il2 - self.r1;
        }
        ((x2 * self.a2 * self.il2).sqrt() + y * self.rr) * self.il2 - self.r1
    }
}

fn outline_edges(points: &[Vec2], axis: bool) -> Vec<Edge> {
    let mut p: Vec<Vec2> = points.iter().copied().filter(|p| p.is_finite()).collect();
    if axis {
        p.iter_mut().for_each(|q| q.x = q.x.max(0.0));
        // an open profile is closed over the axis
        if let (Some(a), Some(b)) = (p.first().copied(), p.last().copied()) {
            if a.x > 0.0 && b.x > 0.0 && a.distance(b) > 1e-6 {
                p.push(vec2(0.0, b.y));
                p.push(vec2(0.0, a.y));
            }
        }
    }
    p.dedup_by(|a, b| a.distance_squared(*b) < 1e-12);
    if p.len() > 1 && p[0].distance_squared(p[p.len() - 1]) < 1e-12 {
        p.pop();
    }
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let e = b - a;
            Edge { a, e, inv: 1.0 / e.length_squared().max(1e-20), ghost: axis && a.x < 1e-6 && b.x < 1e-6 }
        })
        .collect()
}
/// Signed distance to a closed outline.
#[inline]
fn outline_distance(edges: &[Edge], p: Vec2) -> f32 {
    let (mut d2, mut inside) = (f32::INFINITY, false);
    for s in edges {
        let w = p - s.a;
        if !s.ghost {
            d2 = d2.min((w - s.e * (w.dot(s.e) * s.inv).clamp(0.0, 1.0)).length_squared());
        }
        let (above, below) = (p.y >= s.a.y, p.y >= s.a.y + s.e.y);
        if above != below && (s.e.perp_dot(w) > 0.0) == above {
            inside = !inside;
        }
    }
    if inside { -d2.sqrt() } else { d2.sqrt() }
}
/// Points on a smooth curve through the given ones.
pub(crate) fn smooth_curve(points: &[Vec4], closed: bool, steps: usize) -> Vec<Vec4> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let at = |i: isize| -> Vec4 {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            points[0] * 2.0 - points[1]
        } else if i as usize >= n {
            points[n - 1] * 2.0 - points[n - 2]
        } else {
            points[i as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * steps + 1);
    for i in 0..spans as isize {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        // centripetal: no loops where points are unevenly spaced
        let t = |a: Vec4, b: Vec4| (a.truncate() - b.truncate()).length().sqrt().max(1e-4);
        let (d1, d2, d3) = (t(p0, p1), t(p1, p2), t(p2, p3));
        let m1 = ((p1 - p0) / d1 - (p2 - p0) / (d1 + d2) + (p2 - p1) / d2) * d2;
        let m2 = ((p2 - p1) / d2 - (p3 - p1) / (d2 + d3) + (p3 - p2) / d3) * d2;
        for s in 0..steps {
            let x = s as f32 / steps as f32;
            let (x2, x3) = (x * x, x * x * x);
            let mut q = p1 * (2.0 * x3 - 3.0 * x2 + 1.0) + m1 * (x3 - 2.0 * x2 + x) + p2 * (-2.0 * x3 + 3.0 * x2) + m2 * (x3 - x2);
            q.w = q.w.max(p1.w.min(p2.w) * 0.5);
            out.push(q);
        }
    }
    if !closed {
        out.push(points[n - 1]);
    }
    out
}
fn smooth_outline(o: &[Vec2], closed: bool) -> Vec<Vec2> {
    let steps = (96 / o.len().max(1)).clamp(3, 10);
    smooth_curve(&o.iter().map(|p| vec4(p.x, p.y, 0.0, 0.0)).collect::<Vec<_>>(), closed, steps).into_iter().map(|p| vec2(p.x, p.y)).collect()
}

impl Kind {
    /// The measurable form of a solid, and its box before any warping.
    fn new(s: &Solid, materials: &[String]) -> Option<(Kind, Aabb)> {
        let sym = |h: Vec3| Aabb::new(-h, h);
        let ok = |v: f32| v.is_finite() && v > 0.0;
        Some(match s {
            Solid::Sphere { size } => {
                let r = *size * 0.5;
                if !(ok(r.x) && ok(r.y) && ok(r.z)) {
                    return None;
                }
                (if r.max_element() - r.min_element() < 1e-5 * r.x { Kind::Sphere(r.x) } else { Kind::Ellipsoid(r) }, sym(r))
            }
            Solid::Box { size, round } => {
                let h = *size * 0.5;
                if !(ok(h.x) && ok(h.y) && ok(h.z)) {
                    return None;
                }
                let round = round.clamp(0.0, h.min_element());
                (Kind::Box { half: h - round, round }, sym(h))
            }
            Solid::Cylinder { radius, height, top, round } => {
                let (r1, r2) = (radius.max(0.0), top.unwrap_or(*radius).max(0.0));
                if !(ok(r1.max(r2)) && ok(*height)) {
                    return None;
                }
                let r = r1.max(r2);
                let round = round.clamp(0.0, (height * 0.5).min(r));
                (Kind::Cone { r1: (r1 - round).max(0.0), r2: (r2 - round).max(0.0), half: height * 0.5 - round, round }, sym(vec3(r, r, height * 0.5)))
            }
            Solid::Capsule { from, to, radius, end } => {
                let r2 = end.unwrap_or(*radius).max(0.0);
                if !ok(radius.max(r2)) || !from.is_finite() || !to.is_finite() {
                    return None;
                }
                let r1 = radius.max(0.0);
                (Kind::Capsule(Seg::new(*from, *to, r1, r2)), Aabb::new((*from - r1).min(*to - r2), (*from + r1).max(*to + r2)))
            }
            Solid::Torus { radius, thick, arc } => {
                if !(ok(*radius) && ok(*thick) && ok(arc.abs())) {
                    return None;
                }
                let half = arc.abs().min(TAU) * 0.5;
                let cap = (half < TAU * 0.4999).then(|| Vec2::from_angle(half)).map(|v| vec2(v.y, v.x));
                (Kind::Torus { radius: *radius, thick: *thick, cap, turn: Vec2::from_angle(arc.clamp(-TAU, TAU) * 0.5) }, sym(vec3(radius + thick, radius + thick, *thick)))
            }
            Solid::Tube { points, closed, smooth } => {
                let p: Vec<Vec4> = points.iter().map(|p| Vec4::from_array(*p)).filter(|p| p.is_finite()).map(|p| p.with_w(p.w.max(1e-4))).collect();
                if p.is_empty() {
                    return None;
                }
                let steps = (192 / p.len()).clamp(3, 10);
                let mut q = if *smooth { smooth_curve(&p, *closed, steps) } else { p };
                if *closed || q.len() == 1 {
                    q.push(q[0]);
                }
                let segs: Vec<Seg> = q.windows(2).map(|w| Seg::new(w[0].truncate(), w[1].truncate(), w[0].w, w[1].w)).collect();
                let ball = |c: &[Vec4]| {
                    let b = Aabb::from_points(&c.iter().map(|p| p.truncate()).collect::<Vec<_>>());
                    let m = b.center();
                    (m, c.iter().map(|p| p.truncate().distance(m) + p.w).fold(0.0, f32::max))
                };
                let chunks = (0..segs.len()).step_by(CHUNK).map(|i| ball(&q[i..(i + CHUNK + 1).min(q.len())])).collect();
                let b = q.iter().fold(Aabb::EMPTY, |b, p| b.union(&Aabb::new(p.truncate() - p.w, p.truncate() + p.w)));
                (Kind::Tube { segs, chunks }, b)
            }
            Solid::Extrude { outline, height, smooth, round } => {
                let o = if *smooth { smooth_outline(outline, true) } else { outline.clone() };
                let e = outline_edges(&o, false);
                if e.len() < 3 || !ok(*height) {
                    return None;
                }
                let b = Aabb::from_points(&e.iter().map(|e| e.a.extend(0.0)).collect::<Vec<_>>());
                let z = Vec3::Z * (height * 0.5);
                (Kind::Extrude { outline: e, half: height * 0.5, round: round.clamp(0.0, height * 0.5) }, Aabb::new(b.min - z, b.max + z))
            }
            Solid::Revolve { outline, smooth, round } => {
                let closed = outline.len() > 2 && outline[0].distance(outline[outline.len() - 1]) < 1e-6;
                let o = if *smooth { smooth_outline(if closed { &outline[1..] } else { outline }, closed) } else { outline.clone() };
                let e = outline_edges(&o, true);
                let r = e.iter().map(|e| e.a.x).fold(0.0, f32::max);
                if e.len() < 3 || !ok(r) {
                    return None;
                }
                let (lo, hi) = e.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), e| (l.min(e.a.y), h.max(e.a.y)));
                (Kind::Revolve { outline: e, round: round.max(0.0) }, Aabb::new(vec3(-r, -r, lo), vec3(r, r, hi)))
            }
            Solid::Plane {} => (Kind::Plane, sym(Vec3::ZERO)),
            Solid::Group { shapes } => {
                let f = Field::compile(shapes, materials);
                if f.bounds.is_empty() {
                    return None;
                }
                let b = f.bounds;
                (Kind::Group(Box::new(f)), b)
            }
        })
    }
    /// Size of cell that surely sees the shape. Thin walls find that out by themselves.
    fn fine(&self) -> f32 {
        let plate = |mut h: Vec3| {
            if h.x > h.y { (h.x, h.y) = (h.y, h.x) }
            if h.y > h.z { (h.y, h.z) = (h.z, h.y) }
            if h.x > h.y { (h.x, h.y) = (h.y, h.x) }
            h.x.max(h.y * 0.25)
        };
        let seg = |s: &Seg| if s.l2 == 0.0 { s.r1 } else { s.r1.min(s.r2).max(s.r1.max(s.r2) * 0.3) } * 0.7;
        match self {
            Kind::Sphere(r) => r * 0.7,
            Kind::Ellipsoid(r) => plate(*r) * 0.7,
            Kind::Box { half, round } => plate(*half + *round),
            Kind::Cone { r1, r2, half, round } => plate(vec3(r1.max(*r2) + round, r1.max(*r2) + round, half + round)) * 0.7,
            Kind::Capsule(s) => seg(s),
            Kind::Torus { thick, .. } => thick * 0.7,
            Kind::Tube { segs, .. } => segs.iter().map(seg).fold(f32::INFINITY, f32::min),
            Kind::Extrude { outline, half, .. } => {
                let b = Aabb::from_points(&outline.iter().map(|e| e.a.extend(0.0)).collect::<Vec<_>>()).size() * 0.5;
                plate(vec3(b.x, b.y, *half))
            }
            Kind::Revolve { outline, .. } => outline.iter().map(|e| e.a.x).fold(0.0, f32::max) * 0.3,
            Kind::Plane => f32::INFINITY,
            Kind::Group(f) => f.parts.iter().map(|p| p.fine).fold(f32::INFINITY, f32::min),
        }
    }
    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        match self {
            Kind::Sphere(r) => p.length() - r,
            Kind::Ellipsoid(r) => {
                let k0 = (p / *r).length();
                let k1 = (p / (*r * *r)).length();
                if k1 < 1e-9 { -r.min_element() } else { k0 * (k0 - 1.0) / k1 }
            }
            Kind::Box { half, round } => {
                let q = p.abs() - *half;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round
            }
            Kind::Cone { r1, r2, half, round } => {
                let q = vec2(p.truncate().length(), p.z);
                let k1 = vec2(*r2, *half);
                let k2 = vec2(r2 - r1, 2.0 * half);
                let ca = vec2(q.x - q.x.min(if q.y < 0.0 { *r1 } else { *r2 }), q.y.abs() - half);
                let cb = q - k1 + k2 * ((k1 - q).dot(k2) / k2.length_squared().max(1e-20)).clamp(0.0, 1.0);
                let s = if cb.x < 0.0 && ca.y < 0.0 { -1.0 } else { 1.0 };
                s * ca.length_squared().min(cb.length_squared()).sqrt() - round
            }
            Kind::Capsule(s) => s.distance(p),
            Kind::Torus { radius, thick, cap, turn } => match cap {
                None => vec2(p.truncate().length() - radius, p.z).length() - thick,
                Some(sc) => {
                    let along = p.x * turn.x + p.y * turn.y;
                    let across = (p.y * turn.x - p.x * turn.y).abs();
                    let k = if sc.y * across > sc.x * along { across * sc.x + along * sc.y } else { (across * across + along * along).sqrt() };
                    (p.length_squared() + radius * radius - 2.0 * radius * k).max(0.0).sqrt() - thick
                }
            },
            Kind::Tube { segs, chunks } => {
                let mut d = f32::INFINITY;
                // nearest chunk first, so that most others can be skipped
                let first = if chunks.len() > 1 { (0..chunks.len()).min_by(|a, b| (chunks[*a].0.distance_squared(p)).total_cmp(&chunks[*b].0.distance_squared(p))).unwrap() } else { 0 };
                for i in std::iter::once(first).chain((0..chunks.len()).filter(|i| *i != first)) {
                    if chunks[i].0.distance(p) - chunks[i].1 < d {
                        for s in &segs[i * CHUNK..((i + 1) * CHUNK).min(segs.len())] {
                            d = d.min(s.distance(p));
                        }
                    }
                }
                d
            }
            Kind::Extrude { outline, half, round } => {
                let w = vec2(outline_distance(outline, p.truncate()) + round, p.z.abs() - half + round);
                w.x.max(w.y).min(0.0) + w.max(Vec2::ZERO).length() - round
            }
            Kind::Revolve { outline, round } => outline_distance(outline, vec2(p.truncate().length(), p.z)) - round,
            Kind::Plane => p.z,
            Kind::Group(f) => f.distance(p),
        }
    }
}

impl Part {
    #[inline]
    fn local(&self, p: Vec3) -> Vec3 {
        let mut q = self.to_local.transform_point3(p);
        if self.bend != 0.0 {
            // straighten the arc: it curves around x = 1 / bend
            let r = 1.0 / self.bend;
            let v = vec2(r - q.x, q.z) * r.signum();
            let a = v.y.atan2(v.x);
            q.x = r - r.signum() * v.length();
            q.z = a * r.abs();
        }
        if self.twist != 0.0 {
            let (s, c) = (-self.twist * q.z).sin_cos();
            q = vec3(q.x * c - q.y * s, q.x * s + q.y * c, q.z);
        }
        if self.taper != 0.0 {
            let f = 1.0 / (1.0 + self.taper * q.z.clamp(-self.taper_limit, self.taper_limit)).max(0.05);
            q.x *= f;
            q.y *= f;
        }
        q
    }
    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        let mut d = self.kind.distance(self.local(p)) * self.scale - self.grow;
        if self.hollow > 0.0 {
            d = d.max(-(d + self.hollow));
        }
        d
    }
}

/// Smooth minimum; also how much of `b` is in it (0..1).
#[inline]
fn melt(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * h * k * (1.0 / 6.0)
}
fn share(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 { if b < a { 1.0 } else { 0.0 } } else { smoothstep(-1.0, 1.0, (a - b) / k) }
}

/// Colour and material at a point of the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: Vec3,
    pub material: u16,
    /// which shape of the model (top level) the point belongs to
    pub shape: u32,
}

impl Field {
    pub fn new(c: &ClaySettings) -> Field {
        Field::compile(&c.shapes, &c.materials())
    }
    fn compile(shapes: &[ClayShape], materials: &[String]) -> Field {
        let mut parts: Vec<Part> = vec![];
        let (mut bounds, mut limit) = (Aabb::EMPTY, None::<Aabb>);
        for (index, s) in shapes.iter().enumerate().filter(|(_, s)| !s.hide) {
            let Some((kind, local)) = Kind::new(&s.solid, materials) else { continue };
            // spheres and boxes stretch exactly
            let (local, scale) = match kind {
                Kind::Sphere(_) | Kind::Ellipsoid(_) => {
                    let Solid::Sphere { size } = &s.solid else { unreachable!() };
                    (Aabb::new(*size * s.scale.abs() * -0.5, *size * s.scale.abs() * 0.5), Vec3::ONE)
                }
                Kind::Box { .. } => {
                    let Solid::Box { size, .. } = &s.solid else { unreachable!() };
                    (Aabb::new(*size * s.scale.abs() * -0.5, *size * s.scale.abs() * 0.5), Vec3::ONE)
                }
                _ => (local, s.scale),
            };
            if scale.abs().min_element() < 1e-6 || !s.location.is_finite() || !s.rotation.is_finite() {
                continue;
            }
            let own = Affine3A::from_scale_rotation_translation(scale, euler_to_quat(s.rotation, RotationMode::Xyz), s.location);
            let half = local.size().z.max(1e-6) * 0.5;
            let warped = s.twist != 0.0 || s.bend != 0.0 || s.taper != 0.0;
            // farthest a point of the shape can be, whatever the warping does
            let box_ = if warped {
                let reach = local.corners().iter().map(|c| c.length()).fold(0.0, f32::max) * (1.0 + s.taper.abs());
                Aabb::new(Vec3::splat(-reach), Vec3::splat(reach))
            } else {
                local
            };
            let make = |to_world: Affine3A, kind: Kind| -> Part {
                let mut p = Part {
                    shape: index as u32, op: s.op, k: s.blend.max(0.0) * if s.op == ClayOp::Paint { 1.0 } else { REACH }, to_local: to_world.inverse(), scale: scale.abs().min_element(), steep: 1.0, kind,
                    twist: s.twist, bend: s.bend, taper: s.taper / half, taper_limit: half, hollow: s.hollow.max(0.0), grow: s.grow, fine: 0.0,
                    color: s.color.map(Vec3::from), material: s.material.as_ref().and_then(|m| materials.iter().position(|x| x == m)).map_or(0, |i| i as u16 + 1),
                };
                p.fine = p.kind.fine() * p.scale + s.grow.max(0.0);
                if warped || matches!(p.kind, Kind::Ellipsoid(_)) || scale.abs().max_element() > scale.abs().min_element() * 1.0001 {
                    p.steep = steepness(&p, &box_.transformed(&to_world));
                }
                if let Kind::Group(f) = &p.kind {
                    p.steep = p.steep.max(f.parts.iter().map(|p| p.steep).fold(1.0, f32::max));
                }
                p
            };
            let turn_axis = s.axis.vec();
            let mut mine: Vec<Affine3A> = vec![];
            for i in 0..s.count.clamp(1, 4096) {
                let m = Affine3A::from_translation(s.step * i as f32) * Affine3A::from_axis_angle(turn_axis, s.turn * i as f32) * own;
                for mirror in 0..8u32 {
                    let flip = Vec3::from_array(std::array::from_fn(|a| if mirror >> a & 1 == 1 { -1.0 } else { 1.0 }));
                    if (0..3).all(|a| flip[a] > 0.0 || s.mirror[a]) {
                        mine.push(Affine3A::from_scale(flip) * m);
                    }
                }
            }
            let same_from = parts.len();
            for m in mine {
                if parts.len() >= u16::MAX as usize {
                    break;
                }
                let Some((k, _)) = (match &s.solid {
                    Solid::Sphere { size } => Kind::new(&Solid::Sphere { size: *size * s.scale.abs() }, materials),
                    Solid::Box { size, round } => Kind::new(&Solid::Box { size: *size * s.scale.abs(), round: *round * s.scale.abs().min_element() }, materials),
                    o => Kind::new(o, materials),
                }) else { continue };
                let p = make(m, k);
                // a mirror image of something symmetric is the thing itself; twice would swell the blend
                let b = box_.transformed(&m);
                if (s.mirror != [false; 3] || s.turn != 0.0) && parts[same_from..].iter().any(|q| coincide(&p, q, &b)) {
                    continue;
                }
                let b = Aabb::new(b.min - s.grow.max(0.0), b.max + s.grow.max(0.0));
                match s.op {
                    ClayOp::Add if !matches!(p.kind, Kind::Plane) => bounds = bounds.union(&Aabb::new(b.min - p.k / 6.0, b.max + p.k / 6.0)),
                    ClayOp::Add => continue,
                    ClayOp::Intersect if !matches!(p.kind, Kind::Plane) => {
                        let l = limit.get_or_insert(Aabb::new(Vec3::splat(-1e9), Vec3::splat(1e9)));
                        *l = Aabb::new(l.min.max(b.min), l.max.min(b.max));
                    }
                    _ => {}
                }
                parts.push(p);
            }
        }
        if let (Some(l), true) = (limit, shapes.iter().rev().find(|s| s.op == ClayOp::Add || s.op == ClayOp::Intersect).is_some_and(|s| s.op == ClayOp::Intersect)) {
            bounds = Aabb::new(bounds.min.max(l.min), bounds.max.min(l.max));
            if bounds.min.cmpgt(bounds.max).any() {
                bounds = Aabb::EMPTY;
            }
        }
        Field { parts, bounds }
    }
    pub fn len(&self) -> usize {
        self.parts.len()
    }
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
    pub(super) fn all(&self) -> Vec<u16> {
        (0..self.parts.len() as u16).collect()
    }
    /// Metres to the surface, negative inside. Close to the surface it is exact, far away it may be
    /// less than the true distance.
    pub fn distance(&self, p: Vec3) -> f32 {
        self.fold(0..self.parts.len(), p)
    }
    #[inline]
    fn fold(&self, list: impl Iterator<Item = usize>, p: Vec3) -> f32 {
        let mut d = f32::INFINITY;
        for i in list {
            let q = &self.parts[i];
            match q.op {
                ClayOp::Add => d = melt(d, q.distance(p), q.k),
                ClayOp::Cut => d = -melt(-d, q.distance(p), q.k),
                ClayOp::Intersect => d = -melt(-d, -q.distance(p), q.k),
                ClayOp::Paint => {}
            }
        }
        d
    }
    #[inline]
    pub(super) fn at(&self, list: &[u16], p: Vec3) -> f32 {
        self.fold(list.iter().map(|i| *i as usize), p)
    }
    /// Direction of growing distance: the surface normal.
    pub fn normal(&self, p: Vec3, e: f32) -> Vec3 {
        self.normal_of(&self.all(), p, e)
    }
    #[inline]
    pub(super) fn normal_of(&self, list: &[u16], p: Vec3, e: f32) -> Vec3 {
        const T: [Vec3; 4] = [vec3(1.0, -1.0, -1.0), vec3(-1.0, -1.0, 1.0), vec3(-1.0, 1.0, -1.0), vec3(1.0, 1.0, 1.0)];
        T.iter().map(|t| *t * self.at(list, p + *t * e)).sum::<Vec3>().normalize_or_zero()
    }
    pub fn look(&self, p: Vec3) -> Look {
        self.look_of(&self.all(), p)
    }
    pub(super) fn look_of(&self, list: &[u16], p: Vec3) -> Look {
        let mut l = Look { color: Vec3::splat(0.6), material: 0, shape: 0 };
        let mut d = f32::INFINITY;
        for i in list {
            let q = &self.parts[*i as usize];
            let s = q.distance(p);
            let mut other = Look { color: q.color.unwrap_or(l.color), material: q.material, shape: q.shape };
            if let Kind::Group(f) = &q.kind {
                let g = f.look(q.local(p));
                if q.color.is_none() {
                    other.color = g.color;
                }
                if q.material == 0 {
                    other.material = g.material;
                }
            }
            let t = match q.op {
                ClayOp::Add => {
                    let t = share(d, s, q.k);
                    d = melt(d, s, q.k);
                    if q.color.is_none() && !matches!(q.kind, Kind::Group(_)) && t >= 1.0 {
                        other.color = Vec3::splat(0.6);
                    }
                    t
                }
                ClayOp::Cut => {
                    let t = share(-d, s, q.k);
                    d = -melt(-d, s, q.k);
                    if q.color.is_none() {
                        other = Look { material: if q.material == 0 { l.material } else { q.material }, ..other };
                    }
                    t
                }
                ClayOp::Intersect => {
                    let t = share(-d, -s, q.k);
                    d = -melt(-d, -s, q.k);
                    if q.color.is_none() {
                        other = Look { material: if q.material == 0 { l.material } else { q.material }, ..other };
                    }
                    t
                }
                ClayOp::Paint => {
                    if q.material == 0 {
                        other.material = l.material;
                    }
                    other.shape = l.shape;
                    if q.k > 0.0 { smoothstep(0.5, -0.5, s / q.k) } else { (s < 0.0) as u32 as f32 }
                }
            };
            l.color = l.color.lerp(other.color, t);
            if t > 0.5 {
                (l.material, l.shape) = (other.material, other.shape);
            }
        }
        l
    }
    /// The parts of `list` that can matter within `r` of `c`; `None` when the surface is not there.
    pub(super) fn near(&self, list: &[u16], c: Vec3, r: f32, out: &mut Vec<u16>) -> Option<Near> {
        out.clear();
        let mut found = Near { d: 0.0, fine: f32::INFINITY, paint: f32::INFINITY };
        let (mut lo, mut hi) = (f32::INFINITY, f32::INFINITY);
        let (mut d, mut steep) = (f32::INFINITY, 1f32);
        for &i in list {
            let q = &self.parts[i as usize];
            let s = q.distance(c);
            let reach = r * q.steep;
            let (a, b) = (s - reach, s + reach);
            let here = s.abs() < reach + q.k * 0.5;
            match q.op {
                ClayOp::Add => {
                    if a >= hi + q.k {
                        continue;
                    }
                    if b + q.k <= lo {
                        out.clear();
                        (lo, hi, d, steep) = (a, b, s, q.steep);
                    } else {
                        d = melt(d, s, q.k);
                        (lo, hi) = (lo.min(a) - q.k / 6.0, hi.min(b));
                    }
                }
                ClayOp::Cut | ClayOp::Intersect => {
                    let (s, a, b) = if q.op == ClayOp::Cut { (-s, -b, -a) } else { (s, a, b) };
                    if b + q.k <= lo || lo == f32::INFINITY {
                        continue;
                    }
                    d = -melt(-d, -s, q.k);
                    (lo, hi) = (lo.max(a), hi.max(b) + q.k / 6.0);
                }
                ClayOp::Paint => {
                    if a > q.k * 0.5 || out.is_empty() {
                        continue;
                    }
                    if here {
                        found.paint = found.paint.min(q.k);
                    }
                }
            }
            if here && q.op != ClayOp::Paint {
                found.fine = found.fine.min(q.fine);
            }
            steep = steep.max(q.steep);
            out.push(i);
        }
        (d.abs() <= r * steep).then_some(Near { d, ..found })
    }
}

/// Largest slope found by sampling, with a margin.
fn steepness(p: &Part, b: &Aabb) -> f32 {
    let mut rng = Rng::new(7);
    let (c, h) = (b.center(), b.size() * 0.7 + 1e-4);
    let e = h.max_element() * 1e-3;
    let mut top = 1f32;
    for _ in 0..192 {
        let q = c + vec3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * h;
        let g = vec3(p.distance(q + Vec3::X * e) - p.distance(q - Vec3::X * e), p.distance(q + Vec3::Y * e) - p.distance(q - Vec3::Y * e), p.distance(q + Vec3::Z * e) - p.distance(q - Vec3::Z * e)).length() / (2.0 * e);
        if g.is_finite() {
            top = top.max(g);
        }
    }
    (top * 1.15).min(8.0)
}
fn coincide(a: &Part, b: &Part, box_: &Aabb) -> bool {
    let mut rng = Rng::new(3);
    let (c, h) = (box_.center(), box_.size() * 0.6 + 1e-6);
    let eps = h.max_element() * 1e-3;
    (0..24).all(|_| {
        let q = c + vec3(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * h;
        (a.distance(q) - b.distance(q)).abs() < eps
    })
}
