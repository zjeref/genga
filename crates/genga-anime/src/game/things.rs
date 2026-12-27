//! Clips for things without a skeleton: lids, doors, drawers, wheels and rotors that are objects of their own on a body.

use super::*;
use std::f32::consts::{PI, TAU};

/// How a part moves against the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Hinge,
    Slide,
    Wheel,
    Rotor,
}
#[derive(Clone, Debug)]
pub struct Part {
    pub object: String,
    pub joint: Holds,
    /// in the parent's space: a positive turn opens the lid and rolls the car towards -Y
    pub axis: Vec3,
    /// how far it is free: degrees, or metres for a drawer
    pub max: f32,
    /// of a wheel or rotor, metres
    pub radius: f32,
    pub steer: bool,
}
/// A body and the parts that move on it.
pub struct Thing {
    pub body: String,
    pub parts: Vec<Part>,
    /// height and length of the whole, metres
    pub size: Vec3,
    pub fps: f32,
}

/// What everything does in one picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// the body on its springs: up, and forward and sideways tilt in degrees
    pub up: f32,
    pub nod: f32,
    pub lean: f32,
    /// the way of the whole: x = its left, y = its back
    pub at: Vec3,
    pub yaw: f32,
    /// degrees or metres for each part, and how far wheels are steered
    pub parts: Vec<(f32, f32)>,
}
pub struct Clip {
    pub name: String,
    pub shots: Vec<Shot>,
    pub loops: bool,
    pub marks: Vec<Beat>,
}

const MOVES: [(AssetKind, &[(&str, &str)]); 3] = [
    (AssetKind::Openable, &[("open", "opens and stays open"), ("close", "falls shut"), ("locked", "somebody shakes it, it stays shut")]),
    (AssetKind::Vehicle, &[("drive", "wheels turn by the way they roll"), ("drive_left", "in a curve"), ("drive_right", "in a curve"), ("reverse", "backwards"), ("steer_left", "the front wheels turn and stay"), ("steer_right", "the front wheels turn and stay"), ("brake", "dips and stands"), ("idle", "the engine runs")]),
    (AssetKind::Machine, &[("turn", "goes round and round"), ("start", "from standing to its full speed"), ("stop", "runs out")]),
];
/// The moves of a kind of thing.
pub fn names(kind: AssetKind) -> &'static [(&'static str, &'static str)] {
    MOVES.iter().find(|m| m.0 == kind).map_or(&[], |m| m.1)
}

/// Longest ago first: the curve through points (time, value), without overshoot of its own.
fn along(p: &[(f32, f32)], t: f32) -> f32 {
    let i = p.partition_point(|k| k.0 <= t);
    if i == 0 { return p[0].1 }
    let Some(b) = p.get(i) else { return p[p.len() - 1].1 };
    let a = p[i - 1];
    a.1 + (b.1 - a.1) * smoothstep(0.0, 1.0, (t - a.0) / (b.0 - a.0).max(1e-6))
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Thing {
    /// `name`: the body or one of its parts.
    pub fn new(doc: &Doc, name: &str, fps: f32) -> Result<Thing> {
        let part_of = |n: &str| doc.objects.get(n).and_then(|o| part(doc, n, o));
        let body = match (part_of(name), &doc.object(name)?.parent) { (Some(_), Some(p)) => p.clone(), _ => name.to_string() };
        let parts: Vec<Part> = doc.objects.iter().filter(|(_, o)| o.parent.as_deref() == Some(&*body)).filter_map(|(n, o)| part(doc, n, o)).collect();
        if parts.is_empty() {
            return Err(Error::invalid(format!("\"{body}\" has no part that can move: asset.rig {{\"object\": \"{body}\"}} cuts off its lid, wheels or rotor; or make a part yourself: object.parent it to \"{body}\" with its origin on the hinge, and set its custom property `joint` to \"hinge\", \"slide\", \"wheel\" or \"rotor\"")));
        }
        let mut b = Aabb::EMPTY;
        for n in std::iter::once(&body).chain(parts.iter().map(|p| &p.object)) {
            let to = static_world(doc, n);
            if let Ok(m) = doc.mesh_of(n) { for p in m.positions.iter() { b.add(to.transform_point3(*p)) } }
        }
        let size = if b.min.x > b.max.x { Vec3::ONE } else { (b.max - b.min).max(Vec3::splat(1e-3)) };
        Ok(Thing { body, parts, size, fps })
    }
    /// What it is, by its parts.
    pub fn kind(&self) -> AssetKind {
        let has = |j: Holds| self.parts.iter().any(|p| p.joint == j);
        if has(Holds::Wheel) { AssetKind::Vehicle } else if has(Holds::Rotor) { AssetKind::Machine } else { AssetKind::Openable }
    }

    pub fn make(&self, kind: AssetKind, name: &str, seconds: Option<f32>) -> Result<Vec<Clip>> {
        let n = name.trim().to_lowercase().replace([' ', '-'], "_");
        let all: Vec<&str> = match &*n { "steer" => vec!["steer_left", "steer_right"], "spin" | "work" => vec!["turn"], "shut" => vec!["close"], "drive_back" => vec!["reverse"], n => vec![n] };
        all.into_iter().map(|n| self.one(kind, n, seconds)).collect()
    }
    fn one(&self, kind: AssetKind, name: &str, seconds: Option<f32>) -> Result<Clip> {
        let missing = || {
            let single = self.parts.iter().filter(|p| self.parts.len() > 1 && matches!(p.joint, Holds::Hinge | Holds::Slide)).map(|p| format!("open_{}", p.object));
            let all: Vec<String> = names(kind).iter().map(|n| n.0.to_string()).chain(single).collect();
            Error::not_found("move", name, all.iter().map(|n| &**n))
        };
        let frames = |usual: f32| (seconds.unwrap_or(usual) * self.fps).round().max(2.0) as usize;
        let still = Shot { parts: vec![(0.0, 0.0); self.parts.len()], ..Default::default() };
        let long = self.size.max_element();
        let clip = |loops: bool, n: usize, marks: Vec<(f32, &str)>, f: &dyn Fn(f32) -> Shot| Clip {
            name: name.into(), loops, shots: (0..=n).map(|i| f(i as f32 / n as f32)).collect(),
            marks: marks.into_iter().map(|(u, what)| Beat { at: (u * n as f32).round(), what: what.into() }).collect(),
        };
        // open, close: all parts, or one by its name
        let (what, which) = match name.split_once('_') { Some((a @ ("open" | "close" | "locked"), b)) => (a, Some(b)), _ => (name, None) };
        if matches!(what, "open" | "close" | "locked") {
            let mine: Vec<bool> = self.parts.iter().map(|p| matches!(p.joint, Holds::Hinge | Holds::Slide) && which.is_none_or(|w| p.object.eq_ignore_ascii_case(w))).collect();
            if !mine.contains(&true) { return Err(missing()) }
            // big lids are slow
            let time = (long / 0.8).sqrt().clamp(0.6, 1.8);
            let heavy = |p: &Part| p.joint == Holds::Hinge && p.axis.z.abs() < 0.5;
            let of = |f: &dyn Fn(&Part, f32) -> f32, u: f32| {
                let mut s = still.clone();
                let mut k = 0.0;
                for (i, p) in self.parts.iter().enumerate().filter(|(i, _)| mine[*i]) {
                    // several drawers and doors one after the other
                    let t = (u * (1.0 + 0.12 * k)).min(1.0) - 0.0;
                    s.parts[i].0 = f(p, t);
                    k += 1.0;
                }
                s
            };
            return Ok(match what {
                "open" => clip(false, frames(0.85 * time), vec![(1.0, "opened")], &|u| of(&|p, u| p.max * if heavy(p) { along(&[(0.0, 0.0), (0.1, 0.035), (0.2, 0.03), (0.62, 1.0), (0.8, 0.93), (1.0, 0.95)], u) } else { along(&[(0.0, 0.0), (0.08, 0.02), (0.8, 0.95), (1.0, 0.95)], u) }, u)),
                "close" => clip(false, frames(0.7 * time), vec![(0.5, "shut")], &|u| {
                    let mut s = of(&|p, u| p.max * if heavy(p) {
                        // it falls, and jumps twice
                        if u < 0.5 { 0.95 * (1.0 - (u / 0.5).powf(2.4)) } else if u < 0.74 { let w = (u - 0.5) / 0.24; 0.07 * 4.0 * w * (1.0 - w) } else if u < 0.88 { let w = (u - 0.74) / 0.14; 0.018 * 4.0 * w * (1.0 - w) } else { 0.0 }
                    } else if u < 0.5 { 0.95 * (1.0 - smoothstep(0.0, 1.0, u / 0.5 * 0.86) / smoothstep(0.0, 1.0, 0.86)) } else { 0.0 }, u);
                    // the whole thing feels it
                    if u > 0.5 { let w = u - 0.5; s.nod = 0.7 * (-w * 14.0).exp() * (w * 60.0).sin() }
                    s
                }),
                _ => clip(false, frames(0.8), vec![(0.12, "rattle"), (0.45, "rattle")], &|u| {
                    let shake = |a: f32| { let w = (u - a) / 0.26; if (0.0..1.0).contains(&w) { (w * TAU * 3.0).sin().max(0.0) * (1.0 - w) } else { 0.0 } };
                    let k = shake(0.08) + shake(0.42);
                    let mut s = of(&|p, _| p.max * 0.025 * k, u);
                    s.nod = -0.6 * k;
                    s
                }),
            });
        }
        let wheels: Vec<&Part> = self.parts.iter().filter(|p| p.joint == Holds::Wheel).collect();
        let spin: Vec<bool> = self.parts.iter().map(|p| p.joint == Holds::Rotor).collect();
        Ok(match (kind, name) {
            (AssetKind::Vehicle, "drive" | "reverse" | "drive_left" | "drive_right") if !wheels.is_empty() => {
                let (turns, way) = self.whole_turns(&wheels);
                let way = if name == "reverse" { -way } else { way };
                let big = wheels.iter().map(|p| p.radius).fold(0.0, f32::max);
                // not faster than an eye can follow the spokes
                let n = frames((way.abs() / (TAU * big)) * 0.62 * if name == "reverse" { 1.6 } else { 1.0 }).max(4);
                let bend = match name { "drive_left" => STEER, "drive_right" => -STEER, _ => 0.0 };
                let r = if bend == 0.0 { f32::INFINITY } else { self.base() / bend.to_radians().tan() };
                let sign = way.signum();
                clip(true, n, vec![], &|u| {
                    let mut s = still.clone();
                    let mut k = 0;
                    for (i, p) in self.parts.iter().enumerate() {
                        if p.joint == Holds::Wheel { s.parts[i] = (sign * 360.0 * turns[k] * u, if p.steer { bend } else { 0.0 }); k += 1 }
                        if spin[i] { s.parts[i].0 = 720.0 * u }
                    }
                    s.up = 0.0025 * long * ((TAU * 2.0 * u).sin() + 0.5 * (TAU * 3.0 * u + 1.0).sin());
                    s.nod = 0.22 * (TAU * u + 0.6).sin();
                    s.lean = 0.25 * (TAU * 2.0 * u + 2.0).sin() + 1.6 * bend / STEER;
                    if r.is_finite() {
                        // around a point beside it: way and turn belong together
                        s.yaw = way * u / r;
                        s.at = vec3(r * (1.0 - s.yaw.cos()), -r * s.yaw.sin(), 0.0);
                    } else { s.at = vec3(0.0, -way * u, 0.0) }
                    s
                })
            }
            (AssetKind::Vehicle, "steer_left" | "steer_right") if self.parts.iter().any(|p| p.steer) => {
                let k = if name == "steer_left" { 1.0 } else { -1.0 };
                clip(false, frames(0.4), vec![], &|u| { let mut s = still.clone(); for (i, p) in self.parts.iter().enumerate().filter(|p| p.1.steer) { let _ = p; s.parts[i].1 = k * STEER * smoothstep(0.0, 1.0, u) } s })
            }
            (AssetKind::Vehicle, "steer_left" | "steer_right") => return Err(Error::invalid(format!("no wheel of \"{}\" can steer: set the custom property `steer` to true on its front wheels", self.body))),
            (AssetKind::Vehicle, "brake") if !wheels.is_empty() => {
                let (turns, way) = self.whole_turns(&wheels);
                let n = frames((way / (TAU * wheels.iter().map(|p| p.radius).fold(0.0, f32::max))) * 0.62 * 2.0 + 0.5).max(8);
                clip(false, n, vec![(0.7, "stands")], &|u| {
                    // slower and slower, then it swings back
                    let d = (u / 0.7).min(1.0);
                    let gone = 2.0 * d - d * d;
                    let mut s = still.clone();
                    let mut k = 0;
                    for (i, p) in self.parts.iter().enumerate() { if p.joint == Holds::Wheel { s.parts[i].0 = 360.0 * turns[k] * gone; k += 1 } }
                    s.nod = if u < 0.7 { 1.7 * smoothstep(0.0, 0.25, u) } else { let w = (u - 0.7) / 0.3; 1.7 * (1.0 - smoothstep(0.0, 0.35, w)) - 0.6 * (PI * ((w - 0.2) / 0.8).clamp(0.0, 1.0)).sin() };
                    s.at = vec3(0.0, -way * gone, 0.0);
                    s
                })
            }
            (AssetKind::Vehicle, "idle") => clip(true, frames(0.5), vec![], &|u| Shot { up: 0.0008 * long * (TAU * 6.0 * u).sin(), lean: 0.12 * (TAU * 5.0 * u).sin(), nod: 0.05 * (TAU * 3.0 * u).sin(), ..still.clone() }),
            (AssetKind::Machine, "turn" | "start" | "stop") => {
                // small wheels go faster; whole turns, so that it closes
                let big = self.parts.iter().filter(|p| p.joint == Holds::Rotor).map(|p| p.radius).fold(0.0, f32::max).max(1e-3);
                let round = 1.5 * (big / 0.5).sqrt().clamp(0.4, 3.0);
                let turns: Vec<f32> = self.parts.iter().map(|p| if p.joint == Holds::Rotor { (big / p.radius.max(1e-3)).round().clamp(1.0, 8.0) } else { 0.0 }).collect();
                // levers and pistons go to and fro
                let swing = |p: &Part, u: f32| if matches!(p.joint, Holds::Hinge | Holds::Slide) { 0.6 * p.max * (0.5 - 0.5 * (TAU * u).cos()) } else { 0.0 };
                let shot = |u: f32| Shot { parts: self.parts.iter().zip(&turns).map(|(p, t)| (360.0 * t * u + swing(p, u), 0.0)).collect(), ..still.clone() };
                match name {
                    "turn" => clip(true, frames(round).max(4), vec![], &shot),
                    // half as far in the same time, so that it goes on at the speed of "turn"
                    "start" => clip(false, 2 * frames(round), vec![], &|u| shot(u * u)),
                    _ => clip(false, 2 * frames(round), vec![], &|u| shot(2.0 * u - u * u)),
                }
            }
            _ => return Err(missing()),
        })
    }
    /// The shortest way on which every wheel turns a whole number of times, nearly.
    fn whole_turns(&self, wheels: &[&Part]) -> (Vec<f32>, f32) {
        let big = wheels.iter().map(|p| p.radius).fold(0.0, f32::max).max(1e-4);
        let best = (1..=6).map(|k| {
            let turns: Vec<f32> = wheels.iter().map(|w| (k as f32 * big / w.radius.max(1e-4)).round().max(1.0)).collect();
            let off = wheels.iter().zip(&turns).map(|(w, t)| (t * w.radius / (k as f32 * big) - 1.0).abs()).fold(0.0, f32::max);
            (off + 0.004 * k as f32, turns, k)
        }).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        (best.1, TAU * big * best.2 as f32)
    }
    /// From the axle that steers to the other one.
    fn base(&self) -> f32 {
        0.62 * self.size.y.max(self.size.x)
    }

    /// Write a clip: one action for each part and one for the body where it moves.
    pub fn write(&self, doc: &mut Doc, c: &Clip, start: f32, travel: bool) -> Result<Vec<(String, Action)>> {
        let mut out = vec![];
        let n = c.shots.len();
        let sprung = c.shots.iter().any(|s| s.up != 0.0 || s.nod != 0.0 || s.lean != 0.0);
        // the body tips over the middle of its ground
        let tip = |s: &Shot| Affine3A::from_rotation_translation(Quat::from_rotation_x(s.nod.to_radians()) * Quat::from_rotation_y(s.lean.to_radians()), Vec3::Z * s.up);
        let go = |s: &Shot| if travel { Affine3A::from_rotation_translation(Quat::from_rotation_z(s.yaw), s.at) } else { Affine3A::IDENTITY };
        if sprung || travel {
            let o = doc.object(&self.body)?;
            let basis = Affine3A::from_mat4(o.matrix_basis());
            out.push((self.body.clone(), keys(o, start, &(0..n).map(|i| basis * go(&c.shots[i]) * tip(&c.shots[i])).collect::<Vec<_>>())));
        }
        for (i, p) in self.parts.iter().enumerate() {
            let o = doc.object(&p.object)?;
            let basis = Affine3A::from_mat4(o.matrix_basis());
            // the axis is given in the space of the parent
            let into = Affine3A::from_mat4(o.matrix_parent_inverse).inverse();
            let axis = into.transform_vector3(p.axis).normalize_or(Vec3::X);
            let up = into.transform_vector3(Vec3::Z).normalize_or(Vec3::Z);
            let place = basis.translation;
            let about = |q: Quat| Affine3A::from_translation(place.into()) * Affine3A::from_quat(q) * Affine3A::from_translation((-place).into());
            let rows: Vec<Affine3A> = c.shots.iter().map(|s| {
                let (v, steer) = s.parts[i];
                let own = match p.joint {
                    Holds::Slide => Affine3A::from_translation(into.transform_vector3(p.axis.normalize_or(Vec3::NEG_Y)) * v),
                    _ => about(Quat::from_axis_angle(up, steer.to_radians()) * Quat::from_axis_angle(axis, v.to_radians())),
                };
                // wheels stay on the ground when the body moves on its springs
                let hold = if p.joint == Holds::Wheel && sprung { into * tip(s).inverse() * into.inverse() } else { Affine3A::IDENTITY };
                hold * own * basis
            }).collect();
            out.push((p.object.clone(), keys(o, start, &rows)));
        }
        Ok(out)
    }
}
/// How far the wheels are steered in a curve, degrees.
const STEER: f32 = 26.0;

/// Location and rotation of an object, picture by picture, in the rotation mode that it has.
fn keys(o: &Object, start: f32, rows: &[Affine3A]) -> Action {
    let mut a = Action::default();
    let mut put = |path: &str, v: Vec<Vec<f32>>, tolerance: f32| {
        let still = v.iter().all(|r| r.iter().zip(&v[0]).all(|(x, y)| (x - y).abs() < 1e-6));
        let keep = if still { vec![0, v.len() - 1] } else { thin(&v, tolerance) };
        for i in 0..v[0].len() {
            let mut c = FCurve::new(path.to_string(), i as u32);
            c.keyframes = keep.iter().map(|k| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + *k as f32, v[*k][i]) }).collect();
            c.update_handles();
            a.fcurves.push(c);
        }
    };
    let parts: Vec<(Vec3, Quat)> = rows.iter().map(|m| { let (_, q, p) = m.to_scale_rotation_translation(); (p, q) }).collect();
    let moved = parts.iter().any(|p| p.0.distance(parts[0].0) > 1e-6) || parts[0].0.distance(o.location) > 1e-5;
    if moved { put("location", parts.iter().map(|p| p.0.to_array().to_vec()).collect(), 1e-4) }
    match o.rotation_mode {
        RotationMode::Quaternion | RotationMode::AxisAngle => {
            let mut last = Quat::IDENTITY;
            put("rotation_quaternion", parts.iter().map(|p| { last = if p.1.dot(last) < 0.0 { -p.1 } else { p.1 }; vec![last.w, last.x, last.y, last.z] }).collect(), 1e-4)
        }
        m => {
            let mut last = o.rotation_euler;
            put("rotation_euler", parts.iter().map(|p| { last = quat_to_euler_near(p.1, m, last); last.to_array().to_vec() }).collect(), 1e-4)
        }
    }
    a
}

/// What the custom properties of an object say, or its name.
fn part(doc: &Doc, name: &str, o: &Object) -> Option<Part> {
    let word = |k: &str| o.props.get(k).and_then(|v| v.as_str());
    let number = |k: &str| o.props.get(k).and_then(|v| v.as_f64()).map(|x| x as f32);
    let axis = o.props.get("axis").and_then(|v| v.as_array()).filter(|a| a.len() == 3).map(|a| vec3(a[0].as_f64().unwrap_or(0.0) as f32, a[1].as_f64().unwrap_or(0.0) as f32, a[2].as_f64().unwrap_or(0.0) as f32)).filter(|a| a.length() > 1e-6);
    let n = name.to_lowercase();
    let starts = |w: &[&str]| w.iter().any(|w| n.starts_with(w));
    let joint = match word("joint") {
        Some("hinge") => Holds::Hinge,
        Some("slide") => Holds::Slide,
        Some("wheel") => Holds::Wheel,
        Some("rotor") => Holds::Rotor,
        Some(_) => return None,
        None if o.parent.is_none() => return None,
        None if starts(&["lid", "door", "hatch", "flap", "gate"]) => Holds::Hinge,
        None if starts(&["drawer"]) => Holds::Slide,
        None if starts(&["wheel", "tyre", "tire"]) => Holds::Wheel,
        None if starts(&["rotor", "propeller", "fan", "blades", "sail"]) => Holds::Rotor,
        None => return None,
    };
    let mut b = Aabb::EMPTY;
    if let Ok(m) = doc.mesh_of(name) { for p in m.positions.iter() { b.add(*p * o.scale) } }
    let half = if b.min.x > b.max.x { Vec3::splat(0.1) } else { (b.max - b.min) / 2.0 };
    let mid = if b.min.x > b.max.x { Vec3::ZERO } else { (b.max + b.min) / 2.0 };
    let axis = axis.unwrap_or(match joint {
        // a lid is hinged at its back, a door at its side
        Holds::Hinge if n.starts_with("lid") || n.starts_with("hatch") => if mid.y < 0.0 { Vec3::NEG_X } else { Vec3::X },
        Holds::Hinge => if mid.x < 0.0 { Vec3::Z } else { Vec3::NEG_Z },
        Holds::Slide => Vec3::NEG_Y,
        Holds::Wheel => Vec3::X,
        // the thinnest way through it
        Holds::Rotor => if half.x <= half.y && half.x <= half.z { Vec3::X } else if half.y <= half.z { Vec3::NEG_Y } else { Vec3::Z },
    });
    let across = |v: Vec3| { let a = axis.normalize().abs(); let mut s = [(a.x, v.x), (a.y, v.y), (a.z, v.z)]; s.sort_by(|p, q| p.0.total_cmp(&q.0)); s[0].1.max(s[1].1) };
    Some(Part {
        object: name.into(), joint, axis,
        max: number("max").unwrap_or(match joint { Holds::Slide => 1.4 * half.y, Holds::Hinge if axis.z.abs() < 0.5 => 105.0, _ => 95.0 }),
        radius: number("radius").unwrap_or(across(half)).max(1e-3),
        steer: o.props.get("steer").and_then(|v| v.as_bool()).unwrap_or(joint == Holds::Wheel && (n.contains("_f") || n.contains("front"))),
    })
}
