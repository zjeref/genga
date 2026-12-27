//! Particles: born evenly over time and surface, moved by gravity, air, fields and collisions.
//!
//! A particle's life is decided by the settings, `seed` and its number alone. Drag is integrated
//! exactly, so that terminal speeds do not depend on the frame rate.

use crate::{collide::*, fields::*, noise, timeline::*, *};
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;

#[derive(Default)]
pub struct ParticleCache {
    key: Option<(u64, SimTime, ParticleSystem)>,
    frames: Timeline<Vec<P>>,
    colliders: Colliders,
    source: Option<(i32, Source)>,
    out: Option<(f32, Arc<Vec<Particle>>)>,
    warnings: Warnings,
}
#[derive(Clone, Copy, Debug)]
struct P {
    id: u32,
    x: Vec3,
    v: Vec3,
    turn: Quat,
    /// 1 = turns at full speed, 0 = lies still
    spin: f32,
}
/// What is fixed for a particle from birth to death.
struct Fate {
    /// frames since the system's start
    birth: f64,
    /// frames
    life: f32,
    size: f32,
    random: f32,
    axis: Vec3,
    rate: f32,
    rng: Rng,
}
fn fate(s: &ParticleSystem, id: u32) -> Fate {
    let mut rng = Rng::new((s.seed as u64) << 32 | id as u64);
    let part = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let life = s.lifetime.max(0.0) * (1.0 - part(s.lifetime_random) * rng.f32());
    let size = if s.size.is_finite() { s.size.max(0.0) } else { 0.0 } * (1.0 - part(s.size_random) * rng.f32());
    let (random, axis) = (rng.f32(), unit(&mut rng));
    let rate = s.angular_velocity * rng.range(0.6, 1.4);
    let span = (s.frame_end as f64 - s.frame_start as f64).max(0.0);
    Fate { birth: span * id as f64 / s.count.max(1) as f64, life, size, random, axis, rate, rng }
}
/// Like `Rng::unit_vec3`, with sines that are the same on every machine.
fn unit(r: &mut Rng) -> Vec3 {
    let z = r.range(-1.0, 1.0);
    let a = r.range(0.0, std::f32::consts::TAU);
    let k = (1.0 - z * z).max(0.0).sqrt();
    vec3(k * libm::cosf(a), k * libm::sinf(a), z)
}
fn turned(q: Quat, axis: Vec3, angle: f32) -> Quat {
    if angle == 0.0 { q } else { (Quat::from_vec4((axis * libm::sinf(angle * 0.5)).extend(libm::cosf(angle * 0.5))) * q).normalize() }
}

/// The emitter at one frame.
#[derive(Clone)]
struct Source {
    mesh: Arc<Mesh>,
    transform: Affine3A,
    tris: Arc<Vec<[u32; 3]>>,
    /// running sum of triangle areas, 0..1
    share: Arc<Vec<f32>>,
    normals: Arc<Vec<Vec3>>,
    inside: Option<Arc<MeshBvh>>,
    bounds: Aabb,
}
impl Source {
    fn new(i: &EmitterInput, from: EmitFrom, old: Option<&Source>) -> Source {
        let same = old.filter(|o| o.mesh.positions.ptr_eq(&i.mesh.positions) && o.mesh.corner_verts.ptr_eq(&i.mesh.corner_verts));
        if let Some(o) = same.filter(|o| o.transform.matrix3 == i.transform.matrix3) {
            return Source { transform: i.transform, ..o.clone() };
        }
        let tris = same.map_or_else(|| Arc::new(i.mesh.triangulate().0.iter().map(|t| t.map(|c| i.mesh.corner_verts[c as usize])).collect::<Vec<_>>()), |o| o.tris.clone());
        let mut sum = 0.0f64;
        let mut share: Vec<f64> = tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|v| i.transform.transform_vector3(i.mesh.positions[v as usize]));
                let area = (b - a).cross(c - a).length() as f64;
                sum += if area.is_finite() { area } else { 0.0 };
                sum
            })
            .collect();
        share.iter_mut().for_each(|s| *s /= sum.max(1e-300));
        let smooth = i.mesh.face_smooth.iter().any(|s| *s != 0) || from == EmitFrom::Vert;
        Source {
            mesh: i.mesh.clone(),
            transform: i.transform,
            share: Arc::new(if sum > 0.0 { share.into_iter().map(|s| s as f32).collect() } else { vec![] }),
            normals: same.map_or_else(|| Arc::new(if smooth { i.mesh.vert_normals() } else { vec![] }), |o| o.normals.clone()),
            inside: if from == EmitFrom::Volume { same.map_or_else(|| Some(Arc::new(MeshBvh::new(&i.mesh))), |o| o.inside.clone()) } else { None },
            bounds: i.mesh.bounds(),
            tris,
        }
    }
    /// A place and the direction out of the surface, in object space; as weights of vertices, so that it
    /// can be looked up again in a mesh that moved.
    fn pick(&self, from: EmitFrom, id: u32, seed: u32, r: &mut Rng) -> Option<(Spot, Vec3)> {
        // each run of 64 particles covers the whole surface once
        let mix = Rng::new((seed as u64) << 32 | (id / 64) as u64 | 1 << 63).next_u32();
        let slot = ((id % 64).wrapping_mul(mix | 1).wrapping_add(mix >> 8)) & 63;
        let u = (slot as f32 + r.f32()) / 64.0;
        let n = self.mesh.positions.len();
        if n == 0 {
            return None;
        }
        if from == EmitFrom::Volume {
            if let Some(b) = &self.inside {
                let size = self.bounds.size();
                let inside = |r: &mut Rng| self.bounds.min + size * vec3(r.f32(), r.f32(), r.f32());
                // nothing closed in it: the box itself, handy for snow and dust around a scene
                if self.share.is_empty() || size.min_element() <= 0.0 {
                    return Some((Spot::At(inside(r)), Vec3::Z));
                }
                for _ in 0..200 {
                    let p = inside(r);
                    if b.contains(p) {
                        return Some((Spot::At(p), (p - self.bounds.center()).normalize_or(Vec3::Z)));
                    }
                }
            }
        }
        if from == EmitFrom::Vert || self.share.is_empty() {
            let v = ((u * n as f32) as usize).min(n - 1);
            // loose points have no normal: away from the middle of them all
            let n = self.normals.get(v).copied().unwrap_or_default().normalize_or((self.mesh.positions[v] - self.bounds.center()).normalize_or(Vec3::Z));
            return Some((Spot::Tri([v as u32; 3], Vec3::X), n));
        }
        let k = self.share.partition_point(|s| *s < u).min(self.tris.len() - 1);
        let (mut a, mut b) = (r.f32(), r.f32());
        if a + b > 1.0 {
            (a, b) = (1.0 - a, 1.0 - b);
        }
        let (t, w) = (self.tris[k], vec3(1.0 - a - b, a, b));
        let c = t.map(|v| self.mesh.positions[v as usize]);
        let flat = (c[1] - c[0]).cross(c[2] - c[0]);
        let round = if self.normals.is_empty() { Vec3::ZERO } else { (0..3).map(|i| self.normals[t[i] as usize] * w[i]).sum() };
        // creased faces keep their own normal
        let n = if round.length_squared() > 0.0 && round.dot(flat) > 0.5 * flat.length() * round.length() { round } else { flat };
        Some((Spot::Tri(t, w), n.normalize_or(Vec3::Z)))
    }
    fn at(&self, s: &Spot) -> Vec3 {
        let p = match s {
            Spot::At(p) => *p,
            Spot::Tri(t, w) => (0..3).map(|i| self.mesh.positions.get(t[i] as usize).copied().unwrap_or(Vec3::ZERO) * w[i]).sum(),
        };
        self.transform.transform_point3(p)
    }
}
enum Spot {
    At(Vec3),
    Tri([u32; 3], Vec3),
}

impl ParticleCache {
    /// Living particles at `frame`, world space.
    pub fn particles(&mut self, key: u64, t: SimTime, s: &ParticleSystem, frame: f32, input: &mut dyn FnMut(f32) -> EmitterInput) -> Arc<Vec<Particle>> {
        if self.key.as_ref().is_none_or(|k| k.0 != key || k.1 != t || k.2 != *s) {
            *self = ParticleCache { key: Some((key, t, s.clone())), ..Default::default() };
        }
        if let Some((_, o)) = self.out.as_ref().filter(|o| o.0 == frame) {
            return o.clone();
        }
        let (k, u) = split(frame, s.frame_start);
        if k < 0 || !frame.is_finite() || !(t.fps > 0.0) || s.count == 0 || !(s.lifetime > 0.0) || !s.frame_start.is_finite() {
            return Default::default();
        }
        // long after the last one has died there is nothing to compute
        if k as f32 > (s.frame_end - s.frame_start).max(0.0) + s.lifetime + 1.0 {
            return Default::default();
        }
        let a = self.frame(k, t, s, input);
        let now = k as f64 + u as f64;
        let show = |p: &P, x: Vec3, v: Vec3, turn: Quat| {
            let f = fate(s, p.id);
            let age = ((now - f.birth) / f.life.max(1e-6) as f64) as f32;
            if !(0.0..1.0).contains(&age) {
                return None;
            }
            let part = |v: f32| v.clamp(0.0, 1.0);
            let mut size = f.size;
            if s.grow > 0.0 {
                size *= part(age / s.grow);
            }
            if s.shrink > 0.0 {
                size *= part((1.0 - age) / s.shrink);
            }
            Some(Particle { position: x, velocity: v, rotation: turn, size, age, random: f.random })
        };
        let out: Vec<Particle> = if u == 0.0 {
            a.par_iter().with_min_len(2048).filter_map(|p| show(p, p.x, p.v, p.turn)).collect()
        } else {
            let b = self.frame(k + 1, t, s, input);
            let dt = 1.0 / t.fps;
            // both lists are sorted by number
            let mut pairs: Vec<(Option<&P>, Option<&P>)> = Vec::with_capacity(a.len().max(b.len()));
            let (mut i, mut j) = (0, 0);
            while i < a.len() || j < b.len() {
                let (p, q) = (a.get(i), b.get(j));
                let (x, y) = (p.map_or(u32::MAX, |p| p.id), q.map_or(u32::MAX, |q| q.id));
                pairs.push((p.filter(|_| x <= y), q.filter(|_| y <= x)));
                i += (x <= y) as usize;
                j += (y <= x) as usize;
            }
            pairs
                .par_iter()
                .with_min_len(2048)
                .filter_map(|pair| match *pair {
                    (Some(p), Some(q)) => {
                        let near = if p.turn.dot(q.turn) < 0.0 { -q.turn } else { q.turn };
                        show(p, p.x.lerp(q.x, u), p.v.lerp(q.v, u), Quat::from_vec4(Vec4::from(p.turn).lerp(Vec4::from(near), u)).normalize())
                    }
                    (Some(p), None) => show(p, p.x + p.v * (u * dt), p.v, p.turn),
                    (None, Some(q)) => show(q, q.x - q.v * ((1.0 - u) * dt), q.v, q.turn),
                    _ => None,
                })
                .collect()
        };
        let out = Arc::new(out);
        self.out = Some((frame, out.clone()));
        out
    }
    /// Last whole frame computed so far.
    pub fn computed(&self) -> Option<f32> {
        Some(self.frames.reached()? as f32 + self.key.as_ref()?.2.frame_start)
    }
    /// What went wrong or deserves attention, each thing once.
    pub fn warnings(&self) -> &[String] {
        self.warnings.list()
    }

    fn frame(&mut self, k: i32, t: SimTime, s: &ParticleSystem, input: &mut dyn FnMut(f32) -> EmitterInput) -> Arc<Vec<P>> {
        if let Some(f) = self.frames.get(k) {
            return f;
        }
        let at = |k: i32| s.frame_start + k as f32;
        let size = std::mem::size_of::<P>();
        if self.frames.reached().is_none() {
            let i = input(at(0));
            let src = Source::new(&i, s.emit_from, None);
            if i.mesh.positions.is_empty() {
                self.warnings.add("the emitter has no vertices: no particles");
            }
            self.colliders.set(0, &i.colliders, Vec3::ZERO);
            let step = Step { s, t, a: &src, b: &src, shells: &self.colliders.shells, fields: Fields::new(&i.fields), k: 0 };
            let first = (0..step.born(0)).filter_map(|id| step.birth(id).map(|p| p.0)).collect::<Vec<_>>();
            let bytes = first.len() * size;
            self.frames.put(0, first, bytes);
            self.source = Some((0, src));
        }
        let (mut j, mut now) = self.frames.before(k).expect("frame 0 is always there");
        while j < k {
            if self.colliders.frame() != Some(j) || self.source.as_ref().is_none_or(|s| s.0 != j) {
                let before = input(at(j));
                self.colliders.set(j, &before.colliders, Vec3::ZERO);
                self.source = Some((j, Source::new(&before, s.emit_from, None)));
            }
            j += 1;
            let i = input(at(j));
            self.colliders.advance(j, &i.colliders, Vec3::ZERO);
            let was = self.source.take().unwrap().1;
            let src = Source::new(&i, s.emit_from, Some(&was));
            let step = Step { s, t, a: &was, b: &src, shells: &self.colliders.shells, fields: Fields::new(&i.fields), k: j };
            let next = step.run(&now);
            self.source = Some((j, src));
            let bytes = next.len() * size;
            if self.frames.put(j, next, bytes) {
                self.warnings.add("the particles need a lot of memory; some frames are not kept and are computed again when needed");
            }
            now = self.frames.get(j).unwrap();
        }
        now
    }
}

/// The way from frame `k - 1` to `k`.
struct Step<'a> {
    s: &'a ParticleSystem,
    t: SimTime,
    a: &'a Source,
    b: &'a Source,
    shells: &'a [Shell],
    fields: Fields,
    k: i32,
}
impl Step<'_> {
    /// How many are born up to frame `k`, that one included.
    fn born(&self, k: i32) -> u32 {
        let span = (self.s.frame_end as f64 - self.s.frame_start as f64).max(0.0);
        if k as f64 >= span { self.s.count } else { ((k as f64 / span * self.s.count as f64 + 1e-6).floor() as u32 + 1).min(self.s.count) }
    }
    fn run(&self, now: &[P]) -> Vec<P> {
        let (first, last) = (self.born(self.k - 1), self.born(self.k));
        let mut next: Vec<P> = now.par_iter().with_min_len(256).filter_map(|p| {
            let f = fate(self.s, p.id);
            ((self.k as f64) - f.birth < f.life as f64).then(|| self.go(*p, &f, 0.0))
        }).collect();
        next.par_extend((first..last).into_par_iter().with_min_len(256).filter_map(|id| {
            let (p, f) = self.birth(id)?;
            ((self.k as f64) - f.birth < f.life as f64).then(|| self.go(p, &f, (f.birth - (self.k - 1) as f64).clamp(0.0, 1.0) as f32))
        }));
        next
    }
    fn birth(&self, id: u32) -> Option<(P, Fate)> {
        let s = self.s;
        let mut f = fate(s, id);
        let part = (f.birth - (self.k - 1) as f64).clamp(0.0, 1.0) as f32;
        let (spot, n) = self.b.pick(s.emit_from, id, s.seed, &mut f.rng)?;
        let to = self.b.at(&spot);
        let from = if self.a.mesh.positions.len() == self.b.mesh.positions.len() { self.a.at(&spot) } else { to };
        let m = self.b.transform.matrix3;
        // normals turn with the inverse transpose
        let n = Vec3::from(m.inverse().transpose() * Vec3A::from(n)).normalize_or(Vec3::Z);
        let turn = glam::Mat3A::from_cols(m.x_axis.normalize_or(Vec3A::X), m.y_axis.normalize_or(Vec3A::Y), m.z_axis.normalize_or(Vec3A::Z));
        let v = n * s.normal_velocity + Vec3::from(turn * Vec3A::from(s.object_velocity)) + unit(&mut f.rng) * (s.random_velocity * libm::cbrtf(f.rng.f32()));
        let q = if s.angular_velocity != 0.0 || s.shape == ParticleShape::Petal { let a = unit(&mut f.rng); turned(Quat::IDENTITY, a, f.rng.range(0.0, std::f32::consts::TAU)) } else { Quat::IDENTITY };
        let p = P { id, x: from.lerp(to, part), v, turn: q, spin: 1.0 };
        (p.x.is_finite() && v.is_finite()).then_some((p, f))
    }
    /// From the part `at` of the frame to its end.
    fn go(&self, mut p: P, f: &Fate, at: f32) -> P {
        let s = self.s;
        let n = ((1.0 - at) * 60.0 / self.t.fps).ceil().clamp(1.0, 16.0);
        let part = (1.0 - at) / n;
        let dt = part / self.t.fps;
        let gravity = if self.t.gravity.is_finite() { self.t.gravity * s.gravity } else { Vec3::ZERO };
        let start = p;
        let mut swirl = (Vec3::splat(f32::MAX), Vec3::ZERO);
        for i in 0..n as u32 {
            let s0 = at + i as f32 * part;
            let time = (s.frame_start + (self.k - 1) as f32 + s0) / self.t.fps;
            let mut push = Push::default();
            if !self.fields.is_empty() {
                // as they are half way: orbits stay closed
                let now = self.fields.at(p.x, p.v, time);
                let (x, v) = drift(p.x, p.v, gravity + now.accel, now.air, (s.drag.max(0.0) + now.drag).max(now.air.length().min(1.0)), dt * 0.5);
                push = self.fields.at(x, v, time + dt * 0.5);
            }
            let mut a = gravity + push.accel;
            if s.turbulence != 0.0 {
                // it changes slowly from place to place
                let q = p.x / s.turbulence_scale.max(1e-3);
                if q.distance_squared(swirl.0) > 0.01 {
                    swirl = (q, noise::swirl(q, time * 0.7, s.seed));
                }
                a += swirl.1 * s.turbulence;
            }
            // moving air takes along what would not feel still air
            let wind = push.air.length();
            let rate = (s.drag.max(0.0) + push.drag).max(wind.min(1.0));
            let (x, v) = drift(p.x, p.v, a, push.air, rate, dt);
            (p.x, p.v) = if s.collide && !self.shells.is_empty() { self.bounce(&mut p, x, v, f.size * 0.5, s0, part, dt) } else { (x, v) };
            if p.spin > 0.0 {
                p.turn = turned(p.turn, f.axis, f.rate * p.spin * dt);
            }
        }
        if p.x.is_finite() && p.v.is_finite() && p.turn.is_finite() { p } else { P { v: Vec3::ZERO, ..start } }
    }
    /// Move `p` towards `x`, bouncing off what is in the way.
    fn bounce(&self, p: &mut P, x: Vec3, v: Vec3, radius: f32, s0: f32, part: f32, dt: f32) -> (Vec3, Vec3) {
        let s = self.s;
        let (mut x, mut v) = (x, v);
        let mut touched = None;
        for shell in self.shells {
            let r = radius + shell.thickness.min(0.002);
            let reach = r + p.x.distance(x) + shell.travel * part + 1e-4;
            let Some(near) = shell.nearest(p.x, s0, reach) else { continue };
            let carried = shell.moved(&near, part);
            let side = if shell.closed() { 1.0 } else { near.side };
            // against the surface where it ends up, coming from where it would have been then
            let hit = if near.side == side { shell.crossing(p.x + carried, x, s0 + part).map(|h| h.1) } else { None };
            let (n, on, id) = match hit {
                Some(h) => {
                    let c = shell.tri(h.tri, s0 + part);
                    (h.normal, c[0] * h.at.x + c[1] * h.at.y + c[2] * h.at.z, h)
                }
                None => {
                    let Some(m) = shell.nearest(x, s0 + part, r) .or_else(|| (shell.closed() && near.side < 0.0).then(|| shell.nearest(x, s0 + part, reach * 4.0)).flatten()) else { continue };
                    let out = if shell.closed() { m.side } else { 1.0 };
                    (m.normal * out, x - m.normal * m.distance, m)
                }
            };
            let ground = shell.moved(&id, 1.0) * self.t.fps;
            let rel = v - ground;
            let down = rel.dot(n);
            let depth = r - (x - on).dot(n);
            if depth <= 0.0 {
                continue;
            }
            x += n * depth;
            if down < 0.0 {
                let bounce = if -down > 0.25 + 2.0 * self.t.gravity.length() * dt { s.bounce.clamp(0.0, 1.0) } else { 0.0 };
                let slide = rel - n * down;
                let l = slide.length();
                let keep = if l > 1e-6 { (1.0 - shell.friction * (1.0 + bounce) * -down / l).max(0.0) } else { 0.0 };
                v = ground + slide * keep - n * (down * bounce);
                touched = Some((n, (slide * keep).length() < 0.1 && bounce == 0.0));
            }
        }
        match touched {
            Some((n, true)) => {
                // at rest: stop turning, flat things lie down
                p.spin = (p.spin - 6.0 * dt).max(0.0);
                if s.shape == ParticleShape::Petal {
                    let up = p.turn * Vec3::Z;
                    let to = if up.dot(n) < 0.0 { -n } else { n };
                    let axis = up.cross(to);
                    let l = axis.length();
                    if l > 1e-4 {
                        p.turn = turned(p.turn, axis / l, l.min(1.0) * (10.0 * dt).min(1.0));
                    }
                }
            }
            Some(_) => {}
            None => p.spin = (p.spin + 2.0 * dt).min(1.0),
        }
        (x, v)
    }
}
/// Exact motion with acceleration `a` in air of velocity `air` with drag `rate` per second.
fn drift(x: Vec3, v: Vec3, a: Vec3, air: Vec3, rate: f32, dt: f32) -> (Vec3, Vec3) {
    if rate * dt < 1e-4 {
        return (x + v * dt + a * (0.5 * dt * dt), v + a * dt - (v - air) * (rate * dt));
    }
    let end = air + a / rate;
    let e = libm::expf(-rate * dt);
    (x + end * dt + (v - end) * ((1.0 - e) / rate), end + (v - end) * e)
}
