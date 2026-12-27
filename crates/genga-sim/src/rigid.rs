//! Rigid bodies, simulated by `rapier3d`.

use crate::{fields::Fields, timeline::*, *};
use rapier3d::prelude as rp;
use std::collections::HashMap;

/// Rapier uses another version of the same vector library.
fn rv(v: Vec3) -> rp::Vector {
    rp::Vector::from_array(v.to_array())
}
fn vr(v: rp::Vector) -> Vec3 {
    Vec3::from_array(v.to_array())
}
fn pose(p: &Place) -> rp::Pose {
    rp::Pose::from_parts(rv(p.at), rp::Rotation::from_array(p.turn.to_array()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: Vec3,
    turn: Quat,
    scale: Vec3,
}
impl Place {
    fn of(m: &Affine3A) -> Option<Place> {
        if !m.is_finite() {
            return None;
        }
        // a scale of zero has no rotation; something tiny does
        let mut m = *m;
        for (k, c) in [&mut m.matrix3.x_axis, &mut m.matrix3.y_axis, &mut m.matrix3.z_axis].into_iter().enumerate() {
            if c.length_squared() < 1e-18 {
                *c = Vec3A::AXES[k] * 1e-9;
            }
        }
        let (scale, turn, at) = m.to_scale_rotation_translation();
        turn.is_finite().then(|| Place { at, turn: turn.normalize(), scale })
    }
    fn matrix(&self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.scale, self.turn, self.at)
    }
    fn lerp(&self, o: &Place, t: f32) -> Place {
        Place { at: self.at.lerp(o.at, t), turn: turn_between(self.turn, o.turn, t), scale: self.scale.lerp(o.scale, t) }
    }
}
fn turn_between(a: Quat, b: Quat, t: f32) -> Quat {
    (a * scaled(a.conjugate() * b, t)).normalize()
}
/// Part `t` of a rotation. Not `Quat::slerp`: that uses the system's sine, which differs between machines.
fn scaled(q: Quat, t: f32) -> Quat {
    let v = rotation_vector(q) * t;
    let a = v.length();
    if a < 1e-6 { Quat::from_vec4((v * 0.5).extend(1.0)).normalize() } else { Quat::from_vec4((v / a * libm::sinf(a * 0.5)).extend(libm::cosf(a * 0.5))) }
}
/// Axis times angle, the short way around.
fn rotation_vector(q: Quat) -> Vec3 {
    let q = if q.w < 0.0 { -q } else { q };
    let v = q.xyz();
    let s = v.length();
    if s < 1e-6 { v * 2.0 } else { v / s * 2.0 * libm::atan2f(s, q.w) }
}

/// Who moves a body during a frame.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Drive {
    Physics,
    Animation,
    Off,
}
fn drive(s: &RigidBody) -> Drive {
    if !s.enabled { Drive::Off } else if s.kind == RigidBodyKind::Active && !s.kinematic { Drive::Physics } else { Drive::Animation }
}

type ShapeKey = (u64, usize, [i32; 3], u8, bool);
struct Body {
    handle: rp::RigidBodyHandle,
    collider: Option<rp::ColliderHandle>,
    shape: Option<ShapeKey>,
    /// size of the box around it, in its own axes, and that box's centre
    size: Vec3,
    settings: RigidBody,
    drive: Drive,
    launched: bool,
    /// where the animation has it at the last computed frame
    place: Place,
    prev: Place,
    good: Place,
    frozen: bool,
}
struct World {
    w: rp::PhysicsWorld,
    bodies: Vec<Option<Body>>,
    names: Vec<Arc<str>>,
    shapes: HashMap<ShapeKey, Option<(rp::SharedShape, rp::Pose)>>,
    steps: u32,
}
/// Where every body is: simulated or animated.
struct Frame(Vec<Option<(Place, Drive, bool)>>);

#[derive(Default)]
pub struct RigidCache {
    key: Option<(u64, SimTime)>,
    frames: Timeline<Frame>,
    world: Option<(i32, World)>,
    names: Vec<Arc<str>>,
    out: Option<(f32, Arc<IndexMap<Arc<str>, Affine3A>>)>,
    warnings: Warnings,
}
impl RigidCache {
    /// World transforms (with the body's scale) of all ACTIVE bodies at `frame`.
    pub fn transforms(&mut self, key: u64, t: SimTime, frame: f32, bodies: &mut dyn FnMut(f32) -> Vec<BodyInput>, fields: &mut dyn FnMut(f32) -> Vec<FieldInput>) -> Arc<IndexMap<Arc<str>, Affine3A>> {
        if self.key != Some((key, t)) {
            *self = RigidCache { key: Some((key, t)), ..Default::default() };
        }
        if let Some((_, o)) = self.out.as_ref().filter(|o| o.0 == frame) {
            return o.clone();
        }
        let active = |b: &BodyInput| b.settings.kind == RigidBodyKind::Active;
        let (k, u) = split(frame, t.frame_start);
        let out: IndexMap<Arc<str>, Affine3A> = if k < 0 || !frame.is_finite() || !(t.fps > 0.0) {
            bodies(frame).iter().filter(|b| active(b)).map(|b| (b.object.clone(), b.transform)).collect()
        } else {
            let a = self.frame(k, t, bodies, fields);
            let b = if u > 0.0 { self.frame(k + 1, t, bodies, fields) } else { a.clone() };
            // between frames, what the animation moves is where the animation has it
            let mut now: Option<Vec<BodyInput>> = None;
            let mut out = IndexMap::new();
            for (i, name) in self.names.iter().enumerate() {
                let (Some(p), Some(q)) = (&a.0[i], &b.0[i]) else { continue };
                if !p.2 {
                    continue;
                }
                let m = if u == 0.0 {
                    p.0.matrix()
                } else if p.1 != Drive::Physics {
                    let now = now.get_or_insert_with(|| bodies(frame));
                    now.get(i).filter(|b| b.object == *name).or_else(|| now.iter().find(|b| b.object == *name)).map_or(p.0.matrix(), |b| b.transform)
                } else {
                    p.0.lerp(&q.0, u).matrix()
                };
                out.insert(name.clone(), m);
            }
            out
        };
        let out = Arc::new(out);
        self.out = Some((frame, out.clone()));
        out
    }
    /// Last whole frame computed so far.
    pub fn computed(&self) -> Option<f32> {
        Some(self.frames.reached()? as f32 + self.key?.1.frame_start)
    }
    /// What went wrong or deserves attention, each thing once.
    pub fn warnings(&self) -> &[String] {
        self.warnings.list()
    }

    fn frame(&mut self, k: i32, t: SimTime, bodies: &mut dyn FnMut(f32) -> Vec<BodyInput>, fields: &mut dyn FnMut(f32) -> Vec<FieldInput>) -> Arc<Frame> {
        if let Some(f) = self.frames.get(k) {
            return f;
        }
        let at = |k: i32| t.frame_start + k as f32;
        // rapier's inner state is not kept per frame: a frame that was dropped means going through it again
        let (mut j, mut w) = match self.world.take().filter(|w| w.0 < k) {
            Some(w) => w,
            None => {
                let start = bodies(at(0));
                self.names = start.iter().map(|b| b.object.clone()).collect();
                let w = World::new(&start, t, &mut self.warnings);
                let f = w.frame();
                self.frames.put(0, f, w.bodies.len() * 48);
                (0, w)
            }
        };
        while j < k {
            j += 1;
            let f = Fields::new(&fields(at(j)));
            w.step(&bodies(at(j)), &f, t, at(j) / t.fps, &mut self.warnings);
            if self.frames.put(j, w.frame(), w.bodies.len() * 48) {
                self.warnings.add("the rigid body simulation needs a lot of memory; some frames are not kept and jumping back in time is slow");
            }
        }
        self.world = Some((j, w));
        self.frames.get(k).expect("just computed")
    }
}

/// Things about a set of bodies that will go wrong or surprise, before anything is simulated.
pub fn check_bodies(list: &[BodyInput]) -> Vec<String> {
    let mut warn = Warnings::default();
    let mut w = World::new(list, SimTime { frame_start: 1.0, fps: 24.0, gravity: Vec3::ZERO }, &mut warn);
    w.w.detect_collisions(&(), &());
    let of = |c: rp::ColliderHandle| w.bodies.iter().position(|b| b.as_ref().is_some_and(|b| b.collider == Some(c)));
    let mut deep: Vec<(f32, usize, usize)> = vec![];
    for p in w.w.narrow_phase.contact_pairs() {
        let (Some(a), Some(b)) = (of(p.collider1), of(p.collider2)) else { continue };
        let d = p.manifolds().iter().flat_map(|m| &m.points).map(|p| -p.dist).fold(0.0, f32::max);
        let size = |i: usize| w.bodies[i].as_ref().unwrap().size.min_element();
        let active = |i: usize| w.bodies[i].as_ref().unwrap().drive == Drive::Physics;
        if (active(a) || active(b)) && d > 0.05 * size(a).min(size(b)).max(1e-3) {
            deep.push((d, a.min(b), a.max(b)));
        }
    }
    deep.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (d, a, b) in deep.iter().take(10) {
        warn.add(format!("\"{}\" and \"{}\" start {:.3} m inside each other and will be pushed apart; move them (place.drop, place.on) or use another shape", w.names[*a], w.names[*b], d));
    }
    if deep.len() > 10 {
        warn.add(format!("{} more pairs start inside each other", deep.len() - 10));
    }
    warn.list().to_vec()
}

impl World {
    fn new(list: &[BodyInput], t: SimTime, warn: &mut Warnings) -> World {
        let mut w = rp::PhysicsWorld::new();
        w.gravity = rv(if t.gravity.is_finite() { t.gravity } else { Vec3::ZERO });
        let mut me = World { w, bodies: vec![], names: vec![], shapes: HashMap::new(), steps: 1 };
        let mut sizes = vec![];
        for b in list {
            me.names.push(b.object.clone());
            let body = me.add(b, warn);
            if let Some(b) = body.as_ref().filter(|b| b.settings.kind == RigidBodyKind::Active) {
                sizes.push(b.size.max_element());
            }
            me.bodies.push(body);
        }
        // rapier's tolerances are made for things of about a metre; dice need finer ones
        sizes.sort_by(f32::total_cmp);
        let unit = sizes.get(sizes.len() / 4).copied().unwrap_or(1.0).clamp(0.02, 1.0);
        let p = &mut me.w.integration_parameters;
        p.length_unit = unit;
        p.normalized_max_linear_velocity = 400.0 / unit;
        p.normalized_max_corrective_velocity = 3.0;
        // stiffer contacts than rapier's game defaults, or stacks look squashed; the smaller the things,
        // the faster everything happens
        let faster = 1.0 / unit.sqrt();
        p.contact_softness.natural_frequency = 120.0 * faster;
        p.static_contact_softness.natural_frequency = 240.0 * faster;
        // reusing contacts of bodies that moved further than this makes tall stacks lean
        p.normalized_contact_recycle_distance = 0.002;
        p.num_solver_iterations = if unit < 0.1 { 8 } else { 4 };
        let rate = (120.0 * faster).min(480.0);
        me.steps = ((rate / t.fps) - 1e-3).ceil().clamp(1.0, 480.0) as u32;
        p.dt = 1.0 / t.fps / me.steps as f32;
        me
    }

    fn add(&mut self, b: &BodyInput, warn: &mut Warnings) -> Option<Body> {
        let Some(place) = Place::of(&b.transform) else {
            warn.add(format!("\"{}\" has a broken transform and is left out of the physics", b.object));
            return None;
        };
        let s = clean(&b.settings);
        let d = drive(&s);
        let kind = match d {
            Drive::Physics => rp::RigidBodyType::Dynamic,
            _ => rp::RigidBodyType::Fixed,
        };
        let mut rb = rp::RigidBodyBuilder::new(kind).pose(pose(&place)).linear_damping(damping(s.linear_damping)).angular_damping(damping(s.angular_damping)).ccd_enabled(fast(s.initial_velocity.length(), b.mesh.bounds.size() * place.scale)).enabled(d != Drive::Off);
        if d == Drive::Physics {
            rb = rb.linvel(rv(s.initial_velocity)).angvel(rv(s.initial_angular_velocity));
        }
        let handle = self.w.insert_body(rb.build());
        let mut body = Body { handle, collider: None, shape: None, size: Vec3::ZERO, settings: s, drive: d, launched: d == Drive::Physics, place, prev: place, good: place, frozen: false };
        self.fit(&mut body, b, warn);
        Some(body)
    }

    /// Give the body the collision shape that its mesh, settings and scale ask for.
    fn fit(&mut self, body: &mut Body, b: &BodyInput, warn: &mut Warnings) {
        let s = &body.settings;
        let q = body.place.scale.to_array().map(|v| (v * 4096.0).round().clamp(-2e9, 2e9) as i32);
        let active = s.kind == RigidBodyKind::Active;
        let key = (b.mesh.topology, b.mesh.positions.id(), q, s.collision_shape as u8, active);
        if body.shape == Some(key) {
            return;
        }
        // an animated mesh that only bends would need a new hull every frame: keep the first one
        if body.shape.is_some_and(|k| (k.0, k.2, k.3, k.4) == (key.0, key.2, key.3, key.4)) {
            return;
        }
        body.shape = Some(key);
        body.size = b.mesh.bounds.size().abs() * body.place.scale.abs();
        let made = self.shapes.entry(key).or_insert_with(|| shape(&b.mesh, body.place.scale, s.collision_shape, active).map_err(|e| warn.add(format!("\"{}\": {e}", b.object))).ok()).clone();
        if let Some(c) = body.collider.take() {
            self.w.remove_collider(c);
        }
        let Some((shape, at)) = made else { return };
        let c = rp::ColliderBuilder::new(shape)
            .position(at)
            .mass(s.mass)
            .friction(s.friction)
            .friction_combine_rule(rp::CoefficientCombineRule::GeometricMean)
            .restitution(s.restitution)
            .restitution_combine_rule(rp::CoefficientCombineRule::Max);
        body.collider = Some(self.w.insert_collider(c, Some(body.handle)));
    }

    /// Compute the way to the next frame, where the animation has the bodies at `next`.
    fn step(&mut self, next: &[BodyInput], fields: &Fields, t: SimTime, time: f32, warn: &mut Warnings) {
        let mut bodies = std::mem::take(&mut self.bodies);
        let mut target: Vec<Option<Place>> = vec![None; bodies.len()];
        let find = |i: usize, n: &str| next.get(i).filter(|b| &*b.object == n).or_else(|| next.iter().find(|b| &*b.object == n));
        for (i, b) in bodies.iter_mut().enumerate() {
            let Some(b) = b else { continue };
            let input = find(i, &self.names[i]);
            let to = input.and_then(|n| Place::of(&n.transform)).unwrap_or(b.place);
            target[i] = Some(to);
            let rb = &mut self.w.bodies[b.handle];
            match b.drive {
                Drive::Physics if !b.frozen => {
                    if rb.body_type() != rp::RigidBodyType::Dynamic {
                        // let go: keep the speed it was carried with
                        rb.set_body_type(rp::RigidBodyType::Dynamic, true);
                        let (mut v, mut w) = ((b.place.at - b.prev.at) * t.fps, rotation_vector(b.place.turn * b.prev.turn.conjugate()) * t.fps);
                        if !b.launched {
                            v += b.settings.initial_velocity;
                            w += b.settings.initial_angular_velocity;
                        }
                        rb.set_position(pose(&b.place), true);
                        rb.set_linvel(rv(v), true);
                        rb.set_angvel(rv(w), true);
                        b.launched = true;
                    }
                }
                Drive::Animation => {
                    let from = *rb.position();
                    let still = from.translation == rv(to.at) && (Quat::from_array(from.rotation.to_array()).dot(to.turn).abs() - 1.0).abs() < 1e-7;
                    let want = if still { rp::RigidBodyType::Fixed } else { rp::RigidBodyType::KinematicPositionBased };
                    if rb.body_type() != want {
                        rb.set_body_type(want, true);
                    }
                }
                _ => {}
            }
        }
        // where each driven body starts this frame: caught bodies glide into their animation
        let from: Vec<Option<Place>> = bodies.iter().map(|b| b.as_ref().filter(|b| b.drive == Drive::Animation).map(|b| place_of(&self.w.bodies[b.handle], b.place.scale))).collect();
        for n in 1..=self.steps {
            let part = n as f32 / self.steps as f32;
            for (i, b) in bodies.iter_mut().enumerate() {
                let Some(b) = b else { continue };
                let rb = &mut self.w.bodies[b.handle];
                if b.drive == Drive::Animation && rb.is_kinematic() {
                    rb.set_next_kinematic_position(pose(&from[i].unwrap().lerp(&target[i].unwrap(), part)));
                } else if b.drive == Drive::Physics && !b.frozen && !fields.is_empty() {
                    let f = push(fields, vr(rb.center_of_mass()), vr(rb.linvel()), rb.mass(), b.size, Quat::from_array(rb.rotation().to_array()), time - (1.0 - part) / t.fps);
                    let old = vr(rb.user_force());
                    // a sleeping body only wakes when the push changes
                    let wake = f.distance(old) > 1e-2 * rb.mass().max(1e-6);
                    if wake || f != old {
                        rb.reset_forces(wake);
                        rb.add_force(rv(f), wake);
                    }
                }
            }
            self.w.step();
        }
        for (i, b) in bodies.iter_mut().enumerate() {
            let Some(b) = b else { continue };
            let input = find(i, &self.names[i]);
            let rb = &mut self.w.bodies[b.handle];
            let now = place_of(rb, b.place.scale);
            if !(now.at.is_finite() && now.turn.is_finite() && now.at.abs().max_element() < 1e7) {
                warn.add(format!("\"{}\" flew off and was stopped; are bodies squeezed into each other or moved very fast?", self.names[i]));
                rb.set_body_type(rp::RigidBodyType::Fixed, false);
                rb.set_linvel(rp::Vector::ZERO, false);
                rb.set_angvel(rp::Vector::ZERO, false);
                rb.set_position(pose(&b.good), false);
                b.frozen = true;
            } else {
                b.good = now;
                rb.enable_ccd(b.drive == Drive::Physics && fast(vr(rb.linvel()).length(), b.size));
            }
            b.prev = b.place;
            b.place = target[i].unwrap();
            // the settings at the end of this frame drive the next one
            let Some(input) = input else { continue };
            let s = clean(&input.settings);
            if s != b.settings {
                rb.set_linear_damping(damping(s.linear_damping));
                rb.set_angular_damping(damping(s.angular_damping));
                if let Some(c) = b.collider.and_then(|c| self.w.colliders.get_mut(c)) {
                    c.set_friction(s.friction);
                    c.set_restitution(s.restitution);
                    if s.mass != b.settings.mass {
                        c.set_mass(s.mass);
                    }
                }
                let d = drive(&s);
                if d != b.drive {
                    rb.set_enabled(d != Drive::Off);
                    if b.drive == Drive::Off || d == Drive::Off {
                        rb.set_position(pose(&b.place), true);
                        rb.set_body_type(rp::RigidBodyType::Fixed, true);
                    }
                    b.drive = d;
                }
                b.settings = s;
            }
            self.fit(b, input, warn);
        }
        self.bodies = bodies;
    }

    fn frame(&self) -> Frame {
        Frame(
            self.bodies
                .iter()
                .map(|b| {
                    let b = b.as_ref()?;
                    let p = if b.frozen { Place { scale: b.place.scale, ..b.good } } else if b.drive == Drive::Physics && b.launched { place_of(&self.w.bodies[b.handle], b.place.scale) } else { b.place };
                    Some((p, b.drive, b.settings.kind == RigidBodyKind::Active))
                })
                .collect(),
        )
    }
}
/// Could it pass through something of its own size in one step?
fn fast(speed: f32, size: Vec3) -> bool {
    speed / 120.0 > 0.2 * size.abs().min_element()
}
fn place_of(b: &rp::RigidBody, scale: Vec3) -> Place {
    Place { at: vr(b.translation()), turn: Quat::from_array(b.rotation().to_array()).normalize(), scale }
}

/// Settings without impossible numbers.
fn clean(s: &RigidBody) -> RigidBody {
    let f = |v: f32, or: f32| if v.is_finite() { v } else { or };
    let v = |v: Vec3| if v.is_finite() { v.clamp_length_max(1000.0) } else { Vec3::ZERO };
    RigidBody { mass: f(s.mass, 1.0).clamp(1e-6, 1e9), friction: f(s.friction, 0.5).clamp(0.0, 100.0), restitution: f(s.restitution, 0.0).clamp(0.0, 1.0), initial_velocity: v(s.initial_velocity), initial_angular_velocity: v(s.initial_angular_velocity), ..s.clone() }
}
/// Blender's damping is the part of the speed lost per second, rapier's a rate.
fn damping(d: f32) -> f32 {
    if d.is_finite() { -libm::logf(1.0 - d.clamp(0.0, 0.9999)) } else { 0.0 }
}
/// Force on a body in newtons: fields push with `strength` newtons, moving air with its real drag.
fn push(fields: &Fields, x: Vec3, v: Vec3, mass: f32, size: Vec3, turn: Quat, time: f32) -> Vec3 {
    let p = fields.at(x, v, time);
    let mut f = p.accel - v * (p.drag.min(200.0 * mass));
    if p.air != Vec3::ZERO {
        let r = p.air - v;
        let speed = r.length();
        if speed > 1e-6 {
            let d = (turn.conjugate() * (r / speed)).abs();
            let area = d.x * size.y * size.z + d.y * size.z * size.x + d.z * size.x * size.y;
            // air 1.2 kg/m^3, drag coefficient 1; never more than what brings it to the air's speed in one step
            f += r / speed * (0.6 * area * speed * speed).min(mass * speed * 60.0);
        }
    }
    if f.is_finite() { f.clamp_length_max(1e4 * mass) } else { Vec3::ZERO }
}

/// Is the surface closed, so that it has an inside? (Its faces then look in all directions alike.)
pub fn is_closed(m: &RenderMesh) -> bool {
    let (mut sum, mut all) = (glam::DVec3::ZERO, 0.0);
    for t in m.indices.iter() {
        let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3());
        let n = (b - a).cross(c - a);
        sum += n;
        all += n.length();
    }
    all > 0.0 && sum.length() < 1e-4 * all && signed_volume(m).abs() > 1e-7 * all.powf(1.5)
}
fn signed_volume(m: &RenderMesh) -> f64 {
    let c = m.bounds.center().as_dvec3();
    m.indices.iter().map(|t| { let [a, b, c] = t.map(|i| m.positions[i as usize].as_dvec3() - c); a.dot(b.cross(c)) }).sum::<f64>() / 6.0
}
/// Cubic metres of material: the inside of a closed surface; of an open one a wall of 1 cm.
pub fn solid_volume(m: &RenderMesh, transform: &Affine3A) -> f32 {
    let v = if is_closed(m) {
        signed_volume(m).abs() as f32 * transform.matrix3.determinant().abs()
    } else {
        let at = |i: u32| transform.transform_point3(m.positions[i as usize]);
        m.indices.iter().map(|t| { let [a, b, c] = t.map(at); (b - a).cross(c - a).length() * 0.5 }).sum::<f32>() * 0.01
    };
    if v.is_finite() { v } else { 0.0 }
}
/// The simplest shape that describes the mesh well; moving things avoid exact meshes.
pub fn best_shape(m: &RenderMesh, transform: &Affine3A, active: bool) -> CollisionShape {
    let scale = transform.to_scale_rotation_translation().0.abs();
    let pts: Vec<Vec3> = m.positions.iter().map(|p| *p * scale).filter(|p| p.is_finite()).collect();
    if pts.is_empty() {
        return CollisionShape::ConvexHull;
    }
    let b = Aabb::from_points(&pts);
    let (h, c) = (b.size() * 0.5, b.center());
    let close = |a: f32, b: f32| (a - b).abs() <= 0.02 * a.max(b);
    let volume = if is_closed(m) { signed_volume(m).abs() as f32 * scale.x * scale.y * scale.z } else { 0.0 };
    let full = 8.0 * h.x * h.y * h.z;
    if volume > 0.995 * full {
        return CollisionShape::Box;
    }
    if !active && volume == 0.0 {
        return CollisionShape::Mesh;
    }
    let r = h.x;
    if volume > 0.0 && close(h.x, h.y) {
        let round = std::f32::consts::PI * r * r;
        // how far the outline is from the shape, as share of the radius
        let off = |d: &dyn Fn(Vec3) -> f32| pts.iter().map(|p| d(*p - c).abs()).fold(0.0, f32::max) < 0.03 * r;
        if pts.len() > 60 && close(h.x, h.z) && off(&|p| p.length() - r) {
            return CollisionShape::Sphere;
        }
        let flat = |p: Vec3| vec2(p.x, p.y).length();
        if pts.len() > 30 && volume > 0.93 * round * 2.0 * h.z && off(&|p| (flat(p) - r).max(0.0)) {
            return CollisionShape::Cylinder;
        }
        if pts.len() > 60 && h.z > r * 1.02 && off(&|p| vec3(p.x, p.y, (p.z.abs() - (h.z - r)).max(0.0)).length() - r) {
            return CollisionShape::Capsule;
        }
        if pts.len() > 12 && (volume / (round * 2.0 * h.z / 3.0) - 1.0).abs() < 0.1 && off(&|p| flat(p) - r * (h.z - p.z) / (2.0 * h.z)) {
            return CollisionShape::Cone;
        }
    }
    let Ok((hull, _)) = shape(m, scale, CollisionShape::ConvexHull, true) else { return CollisionShape::ConvexHull };
    let filled = volume / hull.mass_properties(1.0).mass().max(1e-20);
    match filled {
        f if f > 0.97 => CollisionShape::ConvexHull,
        // an open or slightly hollow thing falls well enough in its wrapping
        f if active && (f > 0.8 || volume == 0.0) => CollisionShape::ConvexHull,
        _ => CollisionShape::Mesh,
    }
}

/// Collision shape and its place in the body's own unscaled axes.
fn shape(m: &RenderMesh, scale: Vec3, kind: CollisionShape, active: bool) -> std::result::Result<(rp::SharedShape, rp::Pose), String> {
    let pts: Vec<Vec3> = m.positions.iter().map(|p| *p * scale).filter(|p| p.is_finite()).collect();
    if pts.is_empty() {
        return Err("has no geometry to collide with; it falls but touches nothing".into());
    }
    let b = Aabb::from_points(&pts);
    // a millimetre is the thinnest thing that collides
    let h = (b.size() * 0.5).max(Vec3::splat((b.size().max_element() * 0.005).clamp(1e-5, 5e-4)));
    let c = b.center();
    let straight = |s: rp::SharedShape| Ok((s, rp::Pose::from_translation(rv(c))));
    let upright = |s: rp::SharedShape| Ok((s, rp::Pose::from_parts(rv(c), rp::Rotation::from_xyzw(std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2))));
    let hull = || {
        let mut p = pts.clone();
        thicken(&mut p, active, m, scale);
        let p = outermost(p);
        let p: Vec<_> = p.into_iter().map(rv).collect();
        match std::panic::catch_unwind(|| rp::SharedShape::convex_hull(&p)) {
            Ok(Some(s)) => Ok((s, rp::Pose::IDENTITY)),
            _ => straight(rp::SharedShape::cuboid(h.x, h.y, h.z)),
        }
    };
    match kind {
        CollisionShape::Box => straight(rp::SharedShape::cuboid(h.x, h.y, h.z)),
        CollisionShape::Sphere => straight(rp::SharedShape::ball(h.max_element())),
        CollisionShape::Capsule => {
            let r = h.x.max(h.y);
            straight(if h.z - r > 1e-5 { rp::SharedShape::capsule_z(h.z - r, r) } else { rp::SharedShape::ball(r) })
        }
        CollisionShape::Cylinder => upright(rp::SharedShape::cylinder(h.z, h.x.max(h.y))),
        CollisionShape::Cone => upright(rp::SharedShape::cone(h.z, h.x.max(h.y))),
        CollisionShape::ConvexHull => hull(),
        CollisionShape::Mesh => {
            let flip = scale.x * scale.y * scale.z < 0.0;
            // weld: hard edges have several vertices in one place
            let weld = m.vert_source.len() == m.positions.len();
            let n = if weld { m.vert_source.iter().max().map_or(0, |v| *v as usize + 1) } else { m.positions.len() };
            let mut p = vec![Vec3::ZERO; n];
            let src = |i: u32| if weld { m.vert_source[i as usize] } else { i };
            m.positions.iter().enumerate().for_each(|(i, q)| p[src(i as u32) as usize] = *q * scale);
            let t: Vec<[u32; 3]> = m.indices.iter().map(|t| t.map(src)).map(|t| if flip { [t[0], t[2], t[1]] } else { t }).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
            if t.is_empty() || p.iter().any(|p| !p.is_finite()) {
                return hull();
            }
            let p: Vec<_> = p.into_iter().map(rv).collect();
            if active {
                let made = std::panic::catch_unwind(|| {
                    let s = rp::SharedShape::convex_decomposition_with_params(&p, &t, &VHACDParameters { max_convex_hulls: 32, resolution: 48, ..Default::default() });
                    s.as_compound().is_some_and(|c| !c.shapes().is_empty()).then_some(s)
                });
                return match made {
                    Ok(Some(s)) => Ok((s, rp::Pose::IDENTITY)),
                    _ => hull(),
                };
            }
            match rp::SharedShape::trimesh_with_flags(p, t, rp::TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED | rp::TriMeshFlags::DELETE_DEGENERATE_TRIANGLES) {
                Ok(s) => Ok((s, rp::Pose::IDENTITY)),
                Err(_) => hull(),
            }
        }
    }
}
use rapier3d::parry::transformation::vhacd::VHACDParameters;

/// Give a flat set of points a body: a floor grows downwards, a sheet to both sides.
fn thicken(p: &mut Vec<Vec3>, active: bool, m: &RenderMesh, scale: Vec3) {
    let far = |from: Vec3, d: &dyn Fn(Vec3) -> f32| p.iter().copied().max_by(|a, b| d(*a - from).total_cmp(&d(*b - from))).unwrap();
    let a = far(p[0], &|v| v.length_squared());
    let b = far(a, &|v| v.length_squared());
    let size = a.distance(b);
    if size < 1e-6 {
        let c = p[0];
        *p = Aabb::new(c - Vec3::splat(5e-4), c + Vec3::splat(5e-4)).corners().to_vec();
        return;
    }
    let u = (b - a) / size;
    let c = far(a, &|v| (v - u * v.dot(u)).length_squared());
    let w = (c - a) - u * (c - a).dot(u);
    let thin = (size * 0.01).clamp(1e-3, 0.05);
    let n = if w.length() < size * 1e-3 {
        // a line: make it a thin bar
        let s = u.any_orthonormal_vector() * thin * 0.5;
        let q = p.clone();
        *p = q.iter().map(|x| *x + s).chain(q.iter().map(|x| *x - s)).collect();
        u.cross(s).normalize()
    } else {
        u.cross(w.normalize())
    };
    if p.iter().map(|x| (*x - a).dot(n).abs()).fold(0.0, f32::max) > size * 1e-3 && w.length() >= size * 1e-3 {
        return;
    }
    let up = m.normals.first().map_or(n, |k| *k / scale.map(|s| if s == 0.0 { 1.0 } else { s }));
    let n = if n.dot(up) < 0.0 { -n } else { n };
    let (above, below) = if active { (thin * 0.25, thin * 0.25) } else { (0.0, thin) };
    let q = p.clone();
    *p = q.iter().map(|x| *x + n * above).chain(q.iter().map(|x| *x - n * below)).collect();
}
/// At most a few hundred points decide a hull; a finer one only costs time.
fn outermost(p: Vec<Vec3>) -> Vec<Vec3> {
    const N: usize = 160;
    if p.len() <= N {
        return p;
    }
    let mut keep: Vec<usize> = (0..N)
        .map(|i| {
            let z = 1.0 - (2 * i + 1) as f32 / N as f32;
            let (r, a) = ((1.0 - z * z).sqrt(), i as f32 * 2.399_963_2);
            let d = vec3(r * libm::cosf(a), r * libm::sinf(a), z);
            (0..p.len()).max_by(|a, b| p[*a].dot(d).total_cmp(&p[*b].dot(d)).then(b.cmp(a))).unwrap()
        })
        .collect();
    keep.extend((0..3).flat_map(|k| [(0..p.len()).max_by(|a, b| p[*a][k].total_cmp(&p[*b][k])).unwrap(), (0..p.len()).min_by(|a, b| p[*a][k].total_cmp(&p[*b][k])).unwrap()]));
    keep.sort_unstable();
    keep.dedup();
    keep.into_iter().map(|i| p[i]).collect()
}
