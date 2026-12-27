//! Movement for games: finished clips for whatever skeleton is there.
//!
//! [`people`] walk on two legs, [`beasts`] on four, [`things`] have lids, wheels, rotors and leaves.
//! All of them end as a [`Take`]: one [`Frame`] per picture, which [`write()`] turns into a named clip.

mod arms;
pub mod beasts;
pub mod faces;
mod falls;
pub mod others;
pub mod people;
mod room;
pub mod things;
mod tree;

pub use arms::Held;
pub(crate) use arms::hand_bones;
pub use tree::*;

use crate::motion::{Joint, static_world, thin};
use genga_core::*;

/// One picture of a clip: rotation of every bone, and how far some bones have moved, own axes.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// where the whole thing is and how it is turned, against the start; own axes
    pub at: Vec3,
    pub yaw: f32,
    /// rotation channels
    pub turn: Vec<Quat>,
    pub moved: Vec<(usize, Vec3)>,
}
/// Something that a game wants to know about: a foot comes down, a blow lands.
#[derive(Clone, Debug, PartialEq)]
pub struct Beat {
    /// pictures from the start
    pub at: f32,
    pub what: String,
}
#[derive(Clone, Debug)]
pub struct Take {
    pub name: String,
    pub frames: Vec<Frame>,
    /// the last picture is the first one again
    pub loops: bool,
    pub marks: Vec<Beat>,
    pub notes: Vec<String>,
}
impl Take {
    /// How far the whole thing goes from the first to the last picture, own axes.
    pub fn way(&self) -> Vec3 {
        self.frames.last().map_or(Vec3::ZERO, |l| l.at - self.frames[0].at)
    }
    /// The same movement in so many pictures.
    pub fn in_frames(&mut self, n: usize) {
        let (old, n) = (self.frames.len() - 1, n.max(1));
        if n == old || old == 0 { return }
        let k = old as f32 / n as f32;
        self.frames = (0..=n).map(|i| {
            let x = i as f32 * k;
            let a = (x as usize).min(old - 1);
            let (p, q, w) = (&self.frames[a], &self.frames[a + 1], x - a as f32);
            Frame {
                at: p.at.lerp(q.at, w), yaw: p.yaw + (q.yaw - p.yaw) * w,
                turn: p.turn.iter().zip(&q.turn).map(|(a, b)| a.slerp(*b, w)).collect(),
                moved: p.moved.iter().zip(&q.moved).map(|(a, b)| (a.0, a.1.lerp(b.1, w))).collect(),
            }
        }).collect();
        self.marks.iter_mut().for_each(|m| m.at = (m.at / k).round());
    }
    /// Close a loop exactly. Returns how far it was open, degrees.
    pub(crate) fn close(&mut self) -> f32 {
        let n = self.frames.len() - 1;
        let first = self.frames[0].clone();
        let last = &mut self.frames[n];
        let open = first.turn.iter().zip(&last.turn).map(|(a, b)| a.angle_between(*b)).fold(0.0, f32::max).to_degrees();
        // what is left is spread over the last pictures
        let gap: Vec<Quat> = last.turn.iter().zip(&first.turn).map(|(l, f)| if l.dot(*f) < 0.0 { -*f } else { *f }).zip(&last.turn).map(|(f, l)| l.inverse() * f).collect();
        let slip: Vec<Vec3> = first.moved.iter().zip(&last.moved).map(|(f, l)| f.1 - l.1).collect();
        let soft = (n / 4).max(1);
        for (i, f) in self.frames.iter_mut().enumerate().skip(n - soft) {
            let w = (i + soft - n) as f32 / soft as f32;
            for (q, g) in f.turn.iter_mut().zip(&gap) { *q = (*q * Quat::IDENTITY.slerp(*g, w)).normalize() }
            for (m, d) in f.moved.iter_mut().zip(&slip) { m.1 += *d * w }
        }
        let l = &mut self.frames[n];
        (l.turn, l.moved) = (first.turn, first.moved);
        self.loops = true;
        open
    }
}

/// Write a take as an action, from `start` on. In place: the thing stays where it is; otherwise it goes along its way on its
/// bone "root", or as an object if it has none.
pub fn write(doc: &mut Doc, t: &Tree, take: &Take, start: f32, in_place: bool) -> Result<Action> {
    let mut a = Action::default();
    let mut put = |path: String, rows: Vec<Vec<f32>>, tolerance: f32| {
        // what never changes needs one key, so that clips do not leak into each other
        let still = rows.iter().all(|r| r.iter().zip(&rows[0]).all(|(x, y)| (x - y).abs() < 1e-6));
        let keep = if still { vec![0] } else { thin(&rows, tolerance) };
        for i in 0..rows[0].len() {
            let mut c = FCurve::new(path.clone(), i as u32);
            c.keyframes = keep.iter().map(|k| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + *k as f32, rows[*k][i]) }).collect();
            if still { c.keyframes.push(Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + (rows.len() - 1) as f32, rows[0][i]) }) }
            c.update_handles();
            a.fcurves.push(c);
        }
    };
    let quats = |v: Vec<Quat>| {
        let mut last = Quat::IDENTITY;
        v.into_iter().map(|q| { last = if q.dot(last) < 0.0 { -q } else { q }; vec![last.w, last.x, last.y, last.z] }).collect::<Vec<_>>()
    };
    let own = |f: &Frame| Affine3A::from_rotation_translation(Quat::from_rotation_z(f.yaw), f.at);
    let size = t.size.max(1e-6);
    let o = doc.object_mut(&t.name)?;
    let mut paths: IndexMap<String, (Vec<Vec3>, f32)> = IndexMap::new();
    for (b, name) in t.armature.bones.keys().enumerate() {
        let root = !in_place && t.root == Some(b);
        let p = o.pose.bones.entry(name.clone()).or_default();
        if p.rotation_mode != RotationMode::Quaternion {
            let q = p.rotation();
            (p.rotation_mode, p.rotation_quaternion) = (RotationMode::Quaternion, q);
        }
        let path = |c: &str| format!("pose.bones[{}].{c}", props::quote(name));
        let rest = t.rest[b];
        if root {
            let m = Affine3A::from_rotation_translation(rest.turn, rest.at);
            let v: Vec<(Vec3, Quat)> = take.frames.iter().map(|f| { let (_, q, p) = (m.inverse() * own(f) * m).to_scale_rotation_translation(); (p, q) }).collect();
            put(path("location"), v.iter().map(|x| x.0.to_array().to_vec()).collect(), 0.0002 * size);
            put(path("rotation_quaternion"), quats(v.iter().map(|x| x.1).collect()), 0.0002);
            continue;
        }
        if take.frames.iter().any(|f| f.moved.iter().any(|m| m.0 == b)) {
            let v = take.frames.iter().map(|f| rest.turn.inverse() * f.moved.iter().find(|m| m.0 == b).map_or(Vec3::ZERO, |m| m.1)).collect();
            paths.insert(path("location"), (v, 0.0001 * size));
        }
        // bones that no clip ever moves stay out of it, except where the pose of the scene says something else
        let moves = take.frames.iter().any(|f| f.turn[b].angle_between(Quat::IDENTITY) > 1e-4) || o.pose.bones[name].rotation().angle_between(Quat::IDENTITY) > 1e-4;
        if moves { put(path("rotation_quaternion"), quats(take.frames.iter().map(|f| f.turn[b]).collect()), if t.leg_bones.contains(&b) { 0.0001 } else { 0.0006 }) }
    }
    for (p, (v, tolerance)) in paths { put(p, v.iter().map(|x| x.to_array().to_vec()).collect(), tolerance) }
    if !in_place && t.root.is_none() && take.frames.iter().any(|f| f.at != Vec3::ZERO || f.yaw != 0.0) {
        let basis = o.matrix_basis();
        let (mode, mut last) = (o.rotation_mode, o.rotation_euler);
        let v: Vec<(Vec3, Quat)> = take.frames.iter().map(|f| { let (p, q, _) = genga_core::decompose(&(basis * Mat4::from(t.axes * own(f) * t.axes.inverse()))); (p, q) }).collect();
        put("location".into(), v.iter().map(|x| x.0.to_array().to_vec()).collect(), 0.0002);
        if take.frames.iter().any(|f| f.yaw != 0.0) {
            match mode {
                RotationMode::Quaternion | RotationMode::AxisAngle => { o.rotation_mode = RotationMode::Quaternion; put("rotation_quaternion".into(), quats(v.iter().map(|x| x.1).collect()), 0.0002) }
                m => put("rotation_euler".into(), v.iter().map(|x| { last = quat_to_euler_near(x.1, m, last); last.to_array().to_vec() }).collect(), 0.0004),
            }
        }
    }
    Ok(a)
}

/// Where a foot is on the ground: runs of pictures, `true` = it stands. `p` = the places of its lowest points in the
/// world, picture by picture; own lengths.
pub fn standing(low: &[f32], size: f32) -> Vec<bool> {
    let mut v: Vec<bool> = low.iter().map(|z| *z < 0.012 * size).collect();
    // a single picture in between is a rounding error
    for i in 1..v.len().saturating_sub(1) { if v[i - 1] == v[i + 1] { v[i] = v[i - 1] } }
    v
}
/// Pictures at which something begins to stand.
pub fn landings(stands: &[bool], loops: bool) -> Vec<usize> {
    let n = stands.len();
    let last = if loops { n - 1 } else { n };
    (0..last).filter(|i| stands[*i] && if *i > 0 { !stands[i - 1] } else { loops && !stands[n - 2] }).collect()
}
/// How far a point moves while it stands, at most, over one stand.
pub fn slide(points: &[Vec3], stands: &[bool]) -> f32 {
    let mut most = 0.0f32;
    let mut from: Option<Vec3> = None;
    for (p, s) in points.iter().zip(stands) {
        match (from, s) { (Some(f), true) => most = most.max(p.truncate().distance(f.truncate())), (None, true) => from = Some(*p), _ => from = None }
    }
    most
}

/// The joints of a frame in the world of the clip: own axes of the start.
pub fn placed(j: &[Joint], f: &Frame) -> Vec<Joint> {
    let q = Quat::from_rotation_z(f.yaw);
    j.iter().map(|x| Joint { at: f.at + q * x.at, turn: q * x.turn }).collect()
}
