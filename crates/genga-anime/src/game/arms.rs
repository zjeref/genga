//! What people have in their hands: how it is carried, where it points, the second hand on it. And arms that stay out of
//! big heads and bellies.

use super::{people::Person, *};
use crate::motion::{Figure, LEFT, RIGHT, body::roles_of, sign, static_world};

/// A thing in the hand.
#[derive(Clone, Debug)]
pub struct Held {
    pub object: String,
    pub side: usize,
    /// where it is held, at rest, own axes
    pub grip: Vec3,
    /// from the grip to the far end and to the near end, at rest
    pub tip: Vec3,
    pub butt: Vec3,
    pub both: bool,
    /// where the second hand goes: that far from the grip towards the tip
    second: f32,
    /// its outermost points, at rest
    pub points: Vec<Vec3>,
}

/// Where a weapon points: left, back, up; and how much of that is done.
pub(super) type Wish = (Vec3, f32);

impl Held {
    /// What hangs on one of the hands; the longer thing if there are two.
    pub fn find(doc: &Doc, f: &Figure) -> Option<Held> {
        let home = static_world(doc, &f.name).inverse();
        let mut best: Option<Held> = None;
        for (n, o) in &doc.objects {
            let Some(b) = o.parent_bone.as_ref().filter(|_| o.parent.as_deref() == Some(&f.name)).and_then(|b| f.armature.bones.get_index_of(b)) else { continue };
            let Some(side) = (0..2).find(|s| f.below(b, f.bones.arm[*s][2])) else { continue };
            let Ok(m) = doc.mesh_of(n) else { continue };
            let to = home * static_world(doc, n);
            let p: Vec<Vec3> = m.positions.iter().map(|p| f.own(to.transform_point3(*p))).collect();
            if p.is_empty() { continue }
            // it is held where the palm is; its long axis goes through the middle of it
            let palm = f.marks[["palmL", "palmR"][side]].1;
            let Some(mut tip) = p.iter().copied().max_by(|a, b| a.distance(palm).total_cmp(&b.distance(palm))) else { continue };
            let mut end = p.iter().copied().max_by(|a, b| a.distance(tip).total_cmp(&b.distance(tip)))?;
            // The far end strikes. But who holds an axe below its head has the longer part behind the hand: a thing with
            // its origin in the hand and its long axis along Z (asset.create, asset.rig) says itself where its head is
            let (at, up) = (f.own(to.transform_point3(Vec3::ZERO)), f.own(to.transform_point3(Vec3::Z)));
            let way = (tip - end).normalize_or_zero().dot((up - at).normalize_or_zero());
            if way < -0.8 && at.distance(palm) < f.size.hand { std::mem::swap(&mut tip, &mut end) }
            let mid = |c: Vec3, towards: Vec3| { let l = c.distance(towards); let v: Vec<Vec3> = p.iter().copied().filter(|q| (*q - c).dot(towards - c) < 0.06 * l * l).collect(); v.iter().sum::<Vec3>() / v.len().max(1) as f32 };
            let (a, z) = (mid(end, tip), mid(tip, end));
            let d = (z - a).normalize_or(Vec3::Z);
            let grip = a + d * (palm - a).dot(d);
            let far = |s: f32| p.iter().map(|p| (*p - grip).dot(d) * s).fold(0.0, f32::max);
            let (front, back) = (far(1.0), far(-1.0));
            // a shaft is as thin further on as it is at the hand; a sword is not
            let wide = |from: f32, to: f32| p.iter().filter(|p| (from..to).contains(&(**p - grip).dot(d))).map(|p| (*p - grip).reject_from(d).length()).fold(0.0, f32::max);
            let hand = f.size.hand.max(1e-3);
            let shaft = wide(0.25 * front, 0.45 * front) < 1.6 * wide(-0.6 * hand, 0.6 * hand).max(0.12 * hand);
            let second = if shaft { (0.42 * front).clamp(1.1 * hand, 2.6 * hand) } else if back > 1.2 * hand { -0.95 * hand } else { 0.9 * hand };
            let h = Held { object: n.clone(), side, grip, tip: d * front, butt: d * -back, both: front + back > 0.62 * f.size.height, second, points: outline(&p) };
            if best.as_ref().is_none_or(|b| b.tip.length() < h.tip.length()) { best = Some(h) }
        }
        best
    }
}

/// Bones of the hands: what hangs on them is a weapon and not a part of the body.
pub(crate) fn hand_bones(a: &Armature) -> Vec<String> {
    let roles = roles_of(a);
    let hands: Vec<&String> = ["leftHand", "rightHand"].iter().filter_map(|r| roles.get(*r)).collect();
    a.bones.keys().filter(|n| { let mut b = Some(*n); while let Some(x) = b { if hands.contains(&x) { return true } b = a.bones[x].parent.as_ref() } false }).cloned().collect()
}

fn turn_to(from: Vec3, to: Vec3) -> Quat {
    Quat::from_rotation_arc(from.normalize_or(Vec3::Z), to.normalize_or(Vec3::Z))
}
/// Between two directions of a weapon. From behind the head to the ground in front it is half a turn, and the shortest way
/// is chance: it goes over the top and the front, not behind the back or through the legs.
pub(super) fn between_ways(a: Vec3, b: Vec3, w: f32) -> Vec3 {
    let (a, b) = (a.normalize_or(Vec3::Z), b.normalize_or(Vec3::Z));
    let short = |a: Vec3, b: Vec3, w: f32| (Quat::IDENTITY.slerp(turn_to(a, b), w) * a).normalize_or(Vec3::Z);
    let over = smoothstep(2.45, 2.85, a.angle_between(b));
    if over <= 0.0 { return short(a, b, w) }
    let mid = (a + b + over * vec3(0.0, -0.8, 0.6)).normalize_or(Vec3::Z);
    let (first, then) = (a.angle_between(mid), mid.angle_between(b));
    let at = w * (first + then);
    if at < first { short(a, mid, at / first) } else { short(mid, b, (at - first) / then.max(1e-4)) }
}

impl Person {
    /// How it carries its weapon when it does nothing with it.
    pub(super) fn carry(&self) -> Option<Wish> {
        let h = self.held.as_ref()?;
        let out = sign(h.side);
        let long = h.tip.length() / self.f.size.height;
        Some(if h.both { (vec3(0.32 * out, -0.88, -0.34), 1.0) } else if long < 0.24 { (vec3(0.1 * out, -0.85, 0.5), 0.6) } else { (vec3(0.22 * out, -0.55, 0.8), 0.85) })
    }
    /// Bring a wrist somewhere, the elbow down and out.
    fn reach_hand(&self, f: &mut Frame, j: &mut Vec<Joint>, s: usize, wrist: Vec3, body: Quat) {
        let [u, l, h] = self.f.bones.arm[s];
        let keep = self.tree.turned(j, h);
        // a small way changes little: elbow and forearm stay turned as they are; a large one brings the usual elbow
        let (a, k, e) = (j[u].at, j[l].at, j[h].at);
        let long = a.distance(k) + k.distance(e);
        let along = (e - a).normalize_or(Vec3::NEG_Z);
        let out = (k - a) - along * (k - a).dot(along);
        // down and out for an arm to the front, back for one that hangs, to the front for one that is raised
        let ahead = vec3(0.3 * sign(s), -0.85, -0.3).normalize();
        let usual = |to: Vec3| body * (turn_to(ahead, body.inverse() * to) * vec3(0.6 * sign(s), 0.0, -0.8));
        let bent = smoothstep(0.02, 0.12, out.length() / long);
        let near = 1.0 - smoothstep(0.03, 0.45, wrist.distance(e) / long);
        let here = (usual(along) * (1.0 - bent) + out.normalize_or_zero() * bent).normalize_or(usual(along));
        let rest = self.tree.rest[h].at;
        let now = [u, l].map(|b| self.tree.turned(j, b));
        self.tree.reach(f, j, [u, l], rest, e, Vec3::Y, here);
        let own = [0, 1].map(|i| Quat::IDENTITY.slerp(self.tree.turned(j, [u, l][i]).inverse() * now[i], near));
        let goal = usual(wrist - a);
        self.tree.reach(f, j, [u, l], rest, wrist, Vec3::Y, goal.lerp(here, near).normalize_or(goal));
        let to = [0, 1].map(|i| self.tree.turned(j, [u, l][i]) * own[i]);
        self.tree.aim(f, j, u, to[0]);
        self.tree.aim(f, j, l, to[1]);
        self.tree.aim(f, j, h, keep);
    }
    /// An empty hand that reaches down stays on top of the ground.
    pub(super) fn hands_up(&self, f: &mut Frame) {
        let t = &self.tree;
        let mut j = t.joints(f);
        for s in [LEFT, RIGHT].into_iter().filter(|s| self.held.as_ref().is_none_or(|h| h.side != *s)) {
            let [u, l, h] = self.f.bones.arm[s];
            let hand = t.below(h);
            let deep = -t.lowest(&j, |b| hand.contains(&b));
            if deep <= 0.0 { continue }
            let keep = t.turned(&j, h);
            let back = t.turned(&j, self.f.bones.hips) * Vec3::Y;
            let pole = (j[l].at - j[u].at.lerp(j[h].at, 0.5)).normalize_or_zero() + 0.2 * back;
            let up = j[h].at + Vec3::Z * deep;
            t.reach(f, &mut j, [u, l], t.rest[h].at, up, Vec3::Y, pole);
            t.aim(f, &mut j, h, keep);
        }
    }
    /// Whoever falls does not push an elbow into the ground: the arm is turned up from its shoulder.
    pub(super) fn arms_up(&self, f: &mut Frame) {
        let t = &self.tree;
        for s in [LEFT, RIGHT] {
            let upper = self.f.bones.arm[s][0];
            let arm = t.below(upper);
            for _ in 0..5 {
                let mut j = t.joints(f);
                let Some(p) = arm.iter().flat_map(|b| t.hull[*b].iter().map(|p| t.carry(&j, *b, *p)).collect::<Vec<_>>()).min_by(|a, b| a.z.total_cmp(&b.z)).filter(|p| p.z < -0.002 * t.size) else { break };
                let r = p - j[upper].at;
                let far = r.truncate().length().max(0.06 * t.size);
                let q = Quat::from_axis_angle(r.cross(Vec3::Z).normalize_or(Vec3::X), (-p.z / far).min(0.4));
                let to = q * t.turned(&j, upper);
                t.aim(f, &mut j, upper, to);
            }
        }
    }
    /// The bones of the arms swing less: somebody who carries a weapon does not wave it about. For a loop.
    pub(super) fn steady(&self, frames: &mut [Frame], much: f32) {
        let Some(h) = &self.held else { return };
        let b = &self.f.bones;
        for bone in [b.shoulder[h.side], Some(b.arm[h.side][0]), Some(b.arm[h.side][1]), Some(b.arm[h.side][2])].into_iter().flatten() {
            let first = frames[0].turn[bone];
            let sum = frames.iter().map(|f| f.turn[bone]).fold(Vec4::ZERO, |s, q| s + Vec4::from(if q.dot(first) < 0.0 { -q } else { q }));
            let mean = Quat::from_vec4(sum).normalize();
            for f in frames.iter_mut() { f.turn[bone] = f.turn[bone].slerp(mean, much) }
        }
    }
    /// The hand closes around the weapon.
    pub(super) fn grasp(&self, f: &mut Frame, side: usize) {
        for (b, q) in &self.fist[side] { f.turn[*b] = *q }
    }

    pub(super) fn weapon_way(&self, j: &[Joint]) -> Vec3 {
        self.held.as_ref().map_or(Vec3::Z, |h| self.tree.turned(j, self.f.bones.arm[h.side][2]) * h.tip.normalize_or(Vec3::Z))
    }
    /// Turn the hand so that the weapon points there.
    fn point(&self, f: &mut Frame, j: &mut Vec<Joint>, to: Vec3) {
        self.turn_hand(f, j, turn_to(self.weapon_way(j), to));
    }
    fn turn_hand(&self, f: &mut Frame, j: &mut Vec<Joint>, q: Quat) {
        let Some(h) = &self.held else { return };
        let t = &self.tree;
        let [_, lower, hand] = self.f.bones.arm[h.side];
        // a part of the turn around the forearm belongs to the forearm
        let along = (j[hand].at - j[lower].at).normalize_or(Vec3::Z);
        let v = along * along.dot(q.xyz());
        let twist = Quat::from_xyzw(v.x, v.y, v.z, q.w);
        let twist = if twist.length() > 1e-4 { twist.normalize() } else { Quat::IDENTITY };
        let twist = if twist.w < 0.0 { -twist } else { twist };
        let end = q * t.turned(j, hand);
        let half = Quat::IDENTITY.slerp(twist, 0.5) * t.turned(j, lower);
        t.aim(f, j, lower, half);
        t.aim(f, j, hand, end);
    }
    /// Does the weapon go through the body: the angle that would free it, and which way.
    fn stuck(&self, j: &[Joint]) -> Option<(f32, Vec3)> {
        let h = self.held.as_ref()?;
        let grip = self.tree.carry(j, self.f.bones.arm[h.side][2], h.grip);
        let d = self.weapon_way(j);
        let long = h.tip.length();
        // the end behind the hand too: it goes the other way
        let ends = [0.35, 0.55, 0.75, 1.0].map(|k| (d, long * k, 1.0)).into_iter().chain([0.6, 1.0].map(|k| (-d, h.butt.length() * k, -1.0)));
        ends.filter(|e| e.1 > 0.5 * self.f.size.hand).filter_map(|(d, far, way)| self.inside(j, grip + d * far, 0.012 * self.tree.size).map(|(deep, out)| (deep / far, out * way))).max_by(|a, b| a.0.total_cmp(&b.0))
    }
    /// The blade does not roll about while the arm swings.
    pub(super) fn no_roll(&self, frames: &mut [Frame]) {
        let Some(h) = &self.held else { return };
        let hand = self.f.bones.arm[h.side][2];
        let turns: Vec<Quat> = frames.iter().map(|f| self.tree.turned(&self.tree.joints(f), hand)).collect();
        let sum = turns.iter().fold(Vec4::ZERO, |s, q| s + Vec4::from(if q.dot(turns[0]) < 0.0 { -*q } else { *q }));
        let mean = Quat::from_vec4(sum).normalize();
        for (f, q) in frames.iter_mut().zip(&turns) {
            let rest = mean * q.inverse();
            self.turn_hand(f, &mut self.tree.joints(f), Quat::IDENTITY.slerp(if rest.w < 0.0 { -rest } else { rest }, 0.8));
        }
    }
    /// A hand that rolls around the shaft within one picture, or a forearm around itself, does it over some pictures;
    /// where the weapon points stays.
    pub(super) fn calm(&self, frames: &mut [Frame], loops: bool) {
        let Some(h) = &self.held else { return };
        let t = &self.tree;
        let [_, lower, hand] = self.f.bones.arm[h.side];
        self.soft_roll(frames, loops, hand, |j| self.weapon_way(j), |f, j, q| self.turn_hand(f, j, q));
        self.soft_roll(frames, loops, lower, |j| (j[hand].at - j[lower].at).normalize_or(Vec3::Z), |f, j, q| {
            let keep = t.turned(j, hand);
            let to = q * t.turned(j, lower);
            t.aim(f, j, lower, to);
            t.aim(f, j, hand, keep);
        });
    }
    fn soft_roll(&self, frames: &mut [Frame], loops: bool, bone: usize, way: impl Fn(&[Joint]) -> Vec3, turn: impl Fn(&mut Frame, &mut Vec<Joint>, Quat)) {
        use std::f32::consts::{PI, TAU};
        let joints: Vec<Vec<Joint>> = frames.iter().map(|f| self.tree.joints(f)).collect();
        let roll: Vec<f32> = joints.windows(2).map(|w| {
            let [a, b] = [&w[0], &w[1]].map(|j| (self.tree.turned(j, bone), way(j)));
            let q = turn_to(a.1, b.1).inverse() * b.0 * a.0.inverse();
            (2.0 * q.xyz().dot(a.1).atan2(q.w) + PI).rem_euclid(TAU) - PI
        }).collect();
        let n = roll.len() as i32;
        if n < 6 || roll.iter().all(|r| r.abs() < 0.4) { return }
        // how far it has rolled, and the same drawn softly
        let sum: f32 = roll.iter().sum();
        let mut far = vec![0.0f32];
        for r in &roll { far.push(far.last().unwrap() + r) }
        let at = |i: i32| if loops { far[i.rem_euclid(n) as usize] + i.div_euclid(n) as f32 * sum } else { far[i.clamp(0, n) as usize] };
        let wide = 0.06 * self.fps;
        let r = (3.0 * wide).ceil() as i32;
        let weight = |k: i32| (-0.5 * (k as f32 / wide).powi(2)).exp();
        let all: f32 = (-r..=r).map(weight).sum();
        for (i, f) in frames.iter_mut().enumerate() {
            let i = i as i32;
            let soft = (-r..=r).map(|k| at(i + k) * weight(k)).sum::<f32>() / all;
            // it begins and ends as it did
            let much = if loops { 1.0 } else { (i.min(n - i) as f32 / wide / 1.5).min(1.0) };
            let mut j = joints[i as usize].clone();
            let q = Quat::from_axis_angle(way(&j), (soft - at(i)) * much);
            turn(f, &mut j, q);
        }
    }
    pub(super) fn arm_out(&self, f: &mut Frame, j: &mut Vec<Joint>, side: usize, much: f32) {
        if much <= 0.0 { return }
        let (t, b) = (&self.tree, &self.f.bones);
        let ahead = t.turned(j, *b.spine.last().unwrap_or(&b.hips)) * Vec3::NEG_Y;
        let upper = b.arm[side][0];
        let q = Quat::from_axis_angle(ahead, sign(side) * much) * t.turned(j, upper);
        t.aim(f, j, upper, q);
    }
    /// A long weapon that is only carried keeps its direction through the whole clip, beside the hip: where it would go through
    /// the body it turns a little outwards, and the arm is held as far out as the worst picture needs. Returns both.
    pub(super) fn beside(&self, frames: &[Frame], (to, w): Wish) -> (Wish, f32) {
        let Some(h) = &self.held else { return ((to, w), 0.0) };
        let mut tries: Vec<(f32, f32)> = (0..=3).flat_map(|a| (0..=10).map(move |b| (0.1 * a as f32, 0.07 * b as f32))).collect();
        tries.sort_by(|x, y| (x.0 + x.1).total_cmp(&(y.0 + y.1)));
        let mut best = (f32::MAX, ((to, w), 0.0));
        for (turn, out) in tries {
            let way = Quat::from_rotation_z(sign(h.side) * turn) * to;
            let worst = frames.iter().map(|f| {
                let (mut f, mut j) = (f.clone(), self.tree.joints(f));
                self.arm_out(&mut f, &mut j, h.side, out);
                let now = self.weapon_way(&j);
                self.point(&mut f, &mut j, between_ways(now, way, w));
                self.stuck(&j).map_or(0.0, |s| s.0)
            }).fold(0.0, f32::max);
            if worst < best.0 - 0.01 { best = (worst, ((way, w), out)) }
            if worst <= 0.01 { break }
        }
        best.1
    }

    /// Point the weapon where it should be, out of the ground and out of the body, and put the second hand on it.
    /// `second` = how much the other hand holds it too; `push`: it gives way to the body.
    pub(super) fn wield(&self, f: &mut Frame, wish: Option<Wish>, second: f32, push: bool) {
        let Some(h) = &self.held else { return };
        let t = &self.tree;
        let b = &self.f.bones;
        let hand = b.arm[h.side][2];
        self.grasp(f, h.side);
        let mut j = t.joints(f);
        let dir = |j: &[Joint]| self.weapon_way(j);
        let point = |f: &mut Frame, j: &mut Vec<Joint>, to: Vec3| self.point(f, j, to);
        if let Some((to, w)) = wish { let now = dir(&j); point(f, &mut j, between_ways(now, to, w)); }
        // out of the body
        for _ in 0..if push { 4 } else { 0 } {
            let Some((angle, out)) = self.stuck(&j) else { break };
            let d = dir(&j);
            let away = (out - d * out.dot(d)).normalize_or(Vec3::NEG_Y);
            point(f, &mut j, d * angle.min(0.6).cos() + away * angle.min(0.6).sin());
        }
        // out of the ground
        let low = |j: &[Joint]| h.points.iter().map(|p| t.carry(j, hand, *p).z).fold(f32::MAX, f32::min);
        // who stands lifts the hand, so that the weapon lies where it hits; who lies turns the weapon first
        let chest = t.turned(&j, *b.spine.last().unwrap_or(&b.hips));
        let raise = |f: &mut Frame, j: &mut Vec<Joint>| for _ in 0..3 {
            let d = dir(j);
            let deep = -low(j);
            if deep <= 0.0 { break }
            let up = j[hand].at + Vec3::Z * deep;
            self.reach_hand(f, j, h.side, up, chest);
            point(f, j, d);
        };
        let lift = |f: &mut Frame, j: &mut Vec<Joint>| {
            if low(j) >= 0.0 { return }
            let d = dir(j);
            let flat = d.with_z(0.0).normalize_or(Vec3::NEG_Y);
            let from = d.z.clamp(-1.0, 1.0).asin();
            let (f0, j0) = (f.clone(), j.clone());
            let tilted = |k: f32| { let (mut f, mut j) = (f0.clone(), j0.clone()); let e = from + k; point(&mut f, &mut j, flat * e.cos() + Vec3::Z * e.sin()); (low(&j), f, j) };
            // the first direction that is free, or the one that is least deep; a raised tip lowers the other end
            let mut best = (low(j), f.clone(), j.clone());
            for i in 1..=16 {
                let x = tilted(i as f32 * 0.075);
                if x.0 > best.0 { best = x }
                if best.0 >= 0.0 { break }
            }
            (*f, *j) = (best.1, best.2);
        };
        // from the one to the other little by little, so that nothing jumps
        let up = smoothstep(0.28, 0.5, j[b.hips].at.z / t.rest[b.hips].at.z);
        let (mut lies, mut k) = (f.clone(), j.clone());
        if up > 0.0 { raise(f, &mut j); lift(f, &mut j) }
        if up < 1.0 {
            lift(&mut lies, &mut k);
            raise(&mut lies, &mut k);
            for (q, p) in f.turn.iter_mut().zip(&lies.turn) { *q = p.slerp(*q, up) }
            j = t.joints(f);
            raise(f, &mut j);
        }
        self.both_hands(f, second, false);
    }
    /// Where the weapon points in the hand of somebody who lies: flat on the ground or over the body, and in neither.
    pub(super) fn laid(&self, f: &Frame) -> Option<Vec3> {
        let h = self.held.as_ref()?;
        let (t, b) = (&self.tree, &self.f.bones);
        let hand = b.arm[h.side][2];
        let legs = b.leg.concat();
        let (tall, was) = (t.size, self.weapon_way(&t.joints(f)));
        let cost = |d: Vec3| {
            let (mut f, mut j) = (f.clone(), t.joints(f));
            self.point(&mut f, &mut j, d);
            let shaft = [0.3, 0.5, 0.7, 0.85, 1.0].map(|k| h.grip + h.tip * k).into_iter().chain([h.grip + h.butt * 0.6, h.grip + h.butt]);
            let (mut deep, mut low, mut high) = (0.0f32, 0.0f32, 0.0f32);
            let inside = self.in_skin(&j);
            for p in shaft.chain(h.points.iter().copied()) {
                let p = t.carry(&j, hand, p);
                let body = [self.inside(&j, p, 0.01 * tall), self.inside_of(&legs, &j, p, 0.0)];
                deep = body.into_iter().flatten().map(|x| x.0).fold(deep, f32::max).max(inside(p));
                (low, high) = (low.min(p.z), high.max(p.z));
            }
            12.0 * (deep - 0.005 * tall).max(0.0) / tall + 20.0 * -low / tall + 2.0 * high / tall + 0.12 * was.angle_between(d)
        };
        let ways = (0..24).flat_map(|a| (-3..=8).map(move |e| { let (a, e) = (a as f32 * 15f32.to_radians(), e as f32 * 0.1); vec3(a.cos() * e.cos(), a.sin() * e.cos(), e.sin()) }));
        ways.map(|d| (cost(d), d)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }
    /// The second hand on the shaft, last of all; `second` = how much it holds.
    pub(super) fn both_hands(&self, f: &mut Frame, second: f32, level: bool) {
        let Some(h) = self.held.as_ref().filter(|h| h.both && second > 0.0) else { return };
        let (t, b) = (&self.tree, &self.f.bones);
        let hand = b.arm[h.side][2];
        let dir = |j: &[Joint]| self.weapon_way(j);
        let point = |f: &mut Frame, j: &mut Vec<Joint>, to: Vec3| self.point(f, j, to);
        let o = 1 - h.side;
        self.grasp(f, o);
        let mut j = t.joints(f);
        let body = t.turned(&j, *b.spine.last().unwrap_or(&b.hips));
        let [upper, fore, other] = b.arm[o];
        let palm = self.f.marks[["palmL", "palmR"][o]].1;
        // how the other hand lies around the shaft, and where its wrist is then
        let around = |j: &[Joint], along: f32| {
            let [fingers, inner] = self.f.hand_axes[o];
            let hold = t.turned(j, other) * fingers.cross(inner).normalize_or(Vec3::X);
            let d = dir(j);
            let turned = turn_to(hold, if hold.dot(d) < 0.0 { -d } else { d }) * t.turned(j, other);
            (turned, t.carry(j, hand, h.grip) + d * along - turned * (palm - t.rest[other].at))
        };
        // both hold it only where both arms reach: the strong hand comes nearer, as high as it was
        let long = 0.97 * (t.rest[upper].at.distance(t.rest[fore].at) + t.rest[fore].at.distance(t.rest[other].at));
        for _ in 0..4 {
            let r = around(&j, h.second).1 - j[upper].at;
            let flat = r.truncate().length();
            let miss = (flat - (long * long - r.z * r.z).max(0.1 * long * long).sqrt()).min(0.2 * self.f.size.height);
            if miss <= 0.002 * self.f.size.height { break }
            let d = dir(&j);
            let nearer = j[hand].at - r.with_z(0.0) / flat * miss * second;
            self.reach_hand(f, &mut j, h.side, nearer, body);
            point(f, &mut j, d);
        }
        let least = h.second.signum() * self.f.size.hand.min(h.second.abs());
        // where that is not enough it comes up too, and the far end of the weapon stays where it is (`level`: it stays turned as it is)
        for _ in 0..4 {
            let r = around(&j, least).1 - j[upper].at;
            let miss = (r.length() - long).min(0.1 * self.f.size.height);
            if miss <= 0.002 * self.f.size.height { break }
            let mut d = dir(&j);
            let end = t.carry(&j, hand, h.grip + h.tip);
            let nearer = j[hand].at - r.normalize() * miss * second;
            self.reach_hand(f, &mut j, h.side, nearer, body);
            if !level { d = (end - t.carry(&j, hand, h.grip)).normalize_or(d) }
            point(f, &mut j, d);
        }
        // the other hand slides towards it
        let reaches = |along: f32| (around(&j, along).1 - j[upper].at).length() <= 1.03 * long;
        let (mut near, mut along) = (least, h.second);
        if !reaches(along) {
            for _ in 0..6 { let mid = (near + along) / 2.0; if reaches(mid) { near = mid } else { along = mid } }
            along = near;
        }
        let before = f.clone();
        for _ in 0..3 {
            let (turned, wrist) = around(&j, along);
            t.aim(f, &mut j, other, turned);
            self.reach_hand(f, &mut j, o, wrist, body);
        }
        if second < 1.0 { for (q, p) in f.turn.iter_mut().zip(&before.turn) { *q = p.slerp(*q, second) } }
    }

    /// Does the second hand miss the shaft, or is its forearm pressed into the body, somewhere in this clip: arms too
    /// short to reach around the belly, or as far as the blow goes.
    pub(super) fn squeezed(&self, frames: &[Frame], wishes: &[Option<Wish>]) -> bool {
        let Some(h) = &self.held else { return false };
        let t = &self.tree;
        let deep = |j: &[Joint]| self.sunk(j, 1 - h.side);
        let n = frames.len();
        let worst = frames.iter().enumerate().take(n * 4 / 5).skip(n / 5).step_by(2).map(|(i, f)| {
            let mut f = f.clone();
            self.wield(&mut f, wishes.get(i).copied().unwrap_or(self.carry()), 1.0, true);
            let j = t.joints(&f);
            let hand = |s: usize, p: Vec3| t.carry(&j, self.f.bones.arm[s][2], p);
            let palm = hand(1 - h.side, self.f.marks[["palmL", "palmR"][1 - h.side]].1) - hand(h.side, h.grip);
            let d = self.weapon_way(&j) * h.second.signum();
            let shaft = d * palm.dot(d).clamp(0.0, h.second.abs());
            deep(&j).max(1.3 * palm.distance(shaft))
        }).fold(0.0, f32::max);
        worst - deep(&t.joints(&t.still())) > 0.04 * self.f.size.height
    }
    /// The arm without the weapon helps with the balance: elbow bent, the hand in front of the body and beside it.
    pub(super) fn balance(&self, f: &mut Frame, w: f32) {
        let Some(h) = &self.held else { return };
        let (t, b, o) = (&self.tree, &self.f.bones, 1 - h.side);
        let [u, l, hand] = b.arm[o];
        let before = f.clone();
        let mut j = t.joints(f);
        let body = t.turned(&j, *b.spine.last().unwrap_or(&b.hips));
        let long = t.rest[u].at.distance(t.rest[l].at) + t.rest[l].at.distance(t.rest[hand].at);
        let wrist = j[u].at + body * vec3(0.6 * sign(o), -0.45, -0.35) * long;
        self.reach_hand(f, &mut j, o, wrist, body);
        f.turn[hand] = Quat::IDENTITY;
        if w < 1.0 { for (q, p) in f.turn.iter_mut().zip(&before.turn) { *q = p.slerp(*q, w) } }
    }

    /// Whoever lies has the arms on the ground beside the body, a little towards the feet. `how`: how far out, how high the elbow.
    pub(super) fn lay_arms(&self, f: &mut Frame, w: f32, how: [[f32; 2]; 2]) {
        let before = f.clone();
        for s in [LEFT, RIGHT] { self.lay_arm(f, s, how[s]) }
        if w < 1.0 { for (q, p) in f.turn.iter_mut().zip(&before.turn) { *q = p.slerp(*q, w) } }
    }
    /// The way of lying in which nothing that hangs on the arm goes into the ground: plates, straps.
    pub(super) fn lying(&self, f: &Frame) -> [[f32; 2]; 2] {
        [LEFT, RIGHT].map(|s| {
            let arm = self.tree.below(self.f.bones.arm[s][0]);
            let mut best = (f32::MIN, [1.0, 0.25]);
            for how in [[1.0, 0.25], [1.0, 1.2], [0.5, 0.25], [0.5, 1.2], [0.15, 0.6], [1.0, -1.0], [0.3, -1.0], [2.0, 0.25]] {
                let mut f = f.clone();
                self.lay_arm(&mut f, s, how);
                let low = self.tree.lowest(&self.tree.joints(&f), |b| arm.contains(&b));
                if low > best.0 + 0.004 * self.tree.size { best = (low, how) }
                if low > -0.01 * self.tree.size { break }
            }
            best.1
        })
    }
    fn lay_arm(&self, f: &mut Frame, s: usize, [far, raised]: [f32; 2]) {
        let (t, b) = (&self.tree, &self.f.bones);
        let mut j = t.joints(f);
        let chest = *b.spine.last().unwrap_or(&b.hips);
        let feet = (j[b.hips].at - j[chest].at).with_z(0.0).normalize_or(Vec3::NEG_Y);
        let across = (j[b.arm[LEFT][0]].at - j[b.arm[RIGHT][0]].at).with_z(0.0).normalize_or(Vec3::X);
        let [u, l, h] = b.arm[s];
        let from = j[u].at;
        let long = t.rest[u].at.distance(t.rest[l].at) + t.rest[l].at.distance(t.rest[h].at);
        let thick = t.bulk[h].map_or(0.03 * t.size, |b| b.1.min_element());
        let (flat, high) = (0.88 * long, from.z - thick);
        let flat = (flat * flat - high * high).max(0.1 * long * long).sqrt();
        // one arm further out than the other
        let way = if s == LEFT { vec2(0.62 * far, 0.78) } else { vec2(0.88 * far, 0.47) }.normalize();
        let mut goal = (from + (across * sign(s) * way.x + feet * way.y) * flat).with_z(thick);
        // the hand lies flat, its fingers do not point into the ground
        let keep = t.turned(&j, h);
        let ahead = keep * self.f.hand_axes[s][0];
        let keep = if ahead.z < 0.0 { turn_to(ahead, ahead.with_z(0.0)) * keep } else { keep };
        let hand = t.below(h);
        // plates and spikes on the arm lie on the ground, not in it
        for _ in 0..4 {
            t.reach(f, &mut j, [u, l], t.rest[h].at, goal, Vec3::Y, (across * sign(s) - feet * 0.3 + Vec3::Z * raised).normalize());
            t.aim(f, &mut j, h, keep);
            let low = t.lowest(&j, |b| b == l || hand.contains(&b));
            if low > -0.002 * t.size { break }
            goal.z -= low;
        }
    }

    /// Is a ball inside the head or the trunk: how deep, and which way out.
    fn inside(&self, j: &[Joint], at: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        self.inside_of(&self.solid, j, at, radius)
    }
    fn inside_of(&self, bones: &[usize], j: &[Joint], at: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        let t = &self.tree;
        bones.iter().filter_map(|&b| {
            let (mid, r) = t.bulk[b]?;
            let r = r + Vec3::splat(radius);
            let q = t.turned(j, b);
            let v = q.inverse() * (at - t.carry(j, b, mid));
            let far = (v / r).length();
            if far >= 1.0 { return None }
            let n = (v / (r * r)).normalize_or(Vec3::NEG_Y);
            Some(((1.0 - far) * v.length().max(r.min_element()) / far.max(0.35), q * n))
        }).max_by(|a, b| a.0.total_cmp(&b.0))
    }
    /// How deep the forearms and hands are inside the head or the trunk, own lengths; for the check.
    pub fn pierces(&self, f: &Frame) -> f32 {
        let t = &self.tree;
        let j = t.joints(f);
        (0..2).flat_map(|s| {
            let [_, l, h] = self.f.bones.arm[s];
            let palm = t.carry(&j, h, self.f.marks[["palmL", "palmR"][s]].1);
            [j[l].at.lerp(j[h].at, 0.6), j[h].at, palm]
        }).filter_map(|p| self.inside(&j, p, 0.0)).map(|x| x.0).fold(0.0, f32::max)
    }
    /// Hands and forearms that would go through the head or the belly go around it.
    pub(super) fn clear_arms(&self, f: &mut Frame, sides: &[usize]) -> f32 {
        let t = &self.tree;
        let mut most = 0.0f32;
        for &s in sides {
            let [u, l, h] = self.f.bones.arm[s];
            let (thick, fist) = (t.bulk[l].map_or(0.02 * t.size, |b| b.1.min_element()), t.bulk[h].map_or(0.03 * t.size, |b| b.1.min_element()));
            for step in 0..8 {
                let j = t.joints(f);
                let palm = self.f.marks[["palmL", "palmR"][s]].1;
                let end = t.carry(&j, h, palm);
                let mut worst: Option<(f32, Vec3, Vec3)> = None;
                for (k, r) in [(0.45, thick), (0.75, thick), (1.0, thick)].into_iter().map(|(k, r)| (j[l].at.lerp(j[h].at, k), r)).chain([(end, fist)]) {
                    // cloth and hair may touch
                    if let Some((d, out)) = self.inside(&j, k, 0.75 * r) { if worst.is_none_or(|w| w.0 < d) { worst = Some((d, out, k)) } }
                }
                let Some((deep, out, at)) = worst else { break };
                if step == 0 { most = most.max(deep) }
                let arm = at - j[u].at;
                let axis = arm.cross(out).normalize_or(Vec3::Y);
                let q = Quat::from_axis_angle(axis, (deep / arm.length().max(1e-4)).min(0.5));
                let (up, mut j2) = (q * t.turned(&j, u), j.clone());
                // the hand keeps its direction
                let hand = t.turned(&j, h);
                t.aim(f, &mut j2, u, up);
                let half = hand.slerp(t.turned(&j2, h), 0.5);
                t.aim(f, &mut j2, h, half);
            }
        }
        most
    }
    /// How deep the forearm with everything on it is in the body.
    fn sunk(&self, j: &[Joint], s: usize) -> f32 {
        let l = self.f.bones.arm[s][1];
        self.tree.hull[l].iter().filter_map(|p| self.inside(j, self.tree.carry(j, l, *p), 0.0)).map(|x| x.0).fold(0.0, f32::max)
    }
    /// The hand with the weapon goes further out in front, or to its side.
    pub(super) fn hold_off(&self, f: &mut Frame, [ahead, out]: [f32; 2]) {
        let Some(h) = self.held.as_ref().filter(|_| ahead + out > 0.0) else { return };
        let (t, b) = (&self.tree, &self.f.bones);
        let mut j = t.joints(f);
        let face = (t.turned(&j, b.hips) * Vec3::NEG_Y).with_z(0.0).normalize_or(Vec3::NEG_Y);
        let side = Vec3::Z.cross(face) * sign(h.side);
        let [u, l, hand] = b.arm[h.side];
        let long = t.rest[u].at.distance(t.rest[l].at) + t.rest[l].at.distance(t.rest[hand].at);
        let body = t.turned(&j, *b.spine.last().unwrap_or(&b.hips));
        let wrist = j[hand].at + (face * ahead + side * out) * long;
        let keep = t.turned(&j, hand);
        self.reach_hand(f, &mut j, h.side, wrist, body);
        t.aim(f, &mut j, hand, keep);
    }
    /// One hand swings the heavy weapon: how far from the body it has to stay in this clip, so that the arm does not go through the belly.
    pub(super) fn room(&self, frames: &[Frame], wishes: &[Option<Wish>], w: impl Fn(usize) -> f32) -> [f32; 2] {
        let Some(h) = &self.held else { return [0.0; 2] };
        let (t, [_, l, hand]) = (&self.tree, self.f.bones.arm[h.side]);
        let (near, fist) = (0.02 * t.size, t.bulk[hand].map_or(0.03 * t.size, |b| b.1.min_element()));
        let mut tries: Vec<[f32; 2]> = (0..=8).flat_map(|a| (0..=5).map(move |b| [0.1 * a as f32, 0.12 * b as f32])).collect();
        tries.sort_by(|x, y| (x[0] + x[1]).total_cmp(&(y[0] + y[1])));
        let mut best = (f32::MAX, [0.0; 2]);
        for off in tries {
            let worst = frames.iter().enumerate().step_by(2).filter(|x| w(x.0) > 0.0).map(|(i, f)| {
                let mut f = f.clone();
                self.hold_off(&mut f, off.map(|x| x * w(i)));
                self.clear_arms(&mut f, &[h.side]);
                self.wield(&mut f, wishes.get(i).copied().unwrap_or(self.carry()), 0.0, true);
                let j = t.joints(&f);
                let palm = t.carry(&j, hand, self.f.marks[["palmL", "palmR"][h.side]].1);
                let arm = t.hull[l].iter().filter_map(|p| self.inside(&j, t.carry(&j, l, *p), near)).map(|x| x.0).fold(0.0, f32::max);
                arm.max(self.inside(&j, palm, fist).map_or(0.0, |x| x.0))
            }).fold(0.0, f32::max);
            if worst < best.0 - 0.004 * t.size { best = (worst, off) }
            if worst < 0.004 * t.size { break }
        }
        best.1
    }
}
/// The other hand.
pub(super) fn free_hand(h: Option<&Held>) -> usize {
    h.map_or(RIGHT, |h| if h.side == LEFT { RIGHT } else { LEFT })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dwarf whose axe was behind it in the middle of a blow (26 Dec): half a turn has no shortest way.
    #[test]
    fn a_blow_goes_over_the_top() {
        let from = vec3(0.0, 0.59, 0.8);
        for (x, up) in [(0.0, -0.2), (0.0, 0.0), (0.0, 0.2), (0.15, 0.1), (-0.15, -0.1), (0.3, -0.3)] {
            let to = (Quat::from_rotation_x(up) * -from + x * Vec3::X).normalize();
            let way: Vec<Vec3> = (0..=20).map(|i| between_ways(from, to, i as f32 / 20.0)).collect();
            assert!(way[0].distance(from.normalize()) < 1e-3 && way[20].distance(to) < 1e-3);
            assert!(way[10].y < -0.4 && way[10].z > 0.2, "{x} {up}: half way it points to {}", way[10]);
            let step = way.windows(2).map(|w| w[0].angle_between(w[1])).fold(0.0, f32::max);
            assert!(step < 1.4 * std::f32::consts::PI / 20.0, "{x} {up}: it jumps by {} degrees", step.to_degrees());
        }
        // a small turn takes the shortest way
        assert!(between_ways(Vec3::X, Vec3::Y, 0.5).distance(vec3(1.0, 1.0, 0.0).normalize()) < 1e-3);
    }
}
