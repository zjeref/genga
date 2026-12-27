//! Arms and legs that reach a place, solved exactly.

use super::figure::*;
use genga_core::*;

/// Axes of a limb segment: along it, and the hinge it bends around.
fn frame(along: Vec3, hinge: Vec3) -> Quat {
    let d = along.normalize_or(Vec3::NEG_Z);
    let h = (hinge - d * hinge.dot(d)).normalize_or(d.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(d, h, d.cross(h)))
}
/// The part of a turn that goes around `axis`.
fn twist_of(q: Quat, axis: Vec3) -> Quat {
    let v = Vec3::from(q.xyz()).dot(axis);
    let t = Quat::from_xyzw(axis.x * v, axis.y * v, axis.z * v, q.w);
    let t = if t.length_squared() < 1e-9 { Quat::IDENTITY } else { t.normalize() };
    if t.w < 0.0 { -t } else { t }
}

/// Where a foot stands: own axes.
#[derive(Clone, Copy, Debug)]
pub struct Foot {
    pub ankle: Vec3,
    /// from rest: 0 = flat on the ground, looking ahead
    pub turn: Quat,
    /// toes bent up against the foot, radians
    pub toes: f32,
}
/// What a hand does when it has a goal: own axes.
#[derive(Clone, Copy, Debug)]
pub struct Grip {
    pub wrist: Vec3,
    /// where the elbow points
    pub elbow: Vec3,
    /// direction of the fingers and of the palm; `None` leaves the wrist as it is
    pub hand: Option<[Vec3; 2]>,
}

impl Figure {
    /// Bend two bones so that the joint after them comes to `goal`. `rest_pole` is where the middle joint
    /// points at rest. Returns how far the goal is out of reach.
    fn two_bones(&self, s: &mut Stance, j: &mut Vec<Joint>, [u, l, e]: [usize; 3], goal: Vec3, rest_pole: Vec3, pole: Vec3) -> f32 {
        let r = |b: usize| self.rest[b].at;
        let (ru, rl) = (r(l) - r(u), r(e) - r(l));
        let (a, b) = (ru.length().max(1e-6), rl.length().max(1e-6));
        let from = j[u].at;
        let to = goal - from;
        let far = to.length();
        let dir = to.normalize_or(Vec3::NEG_Z);
        let d = far.clamp((a - b).abs() * 1.02 + 1e-5, (a + b) * 0.9998);
        let hinge = dir.cross(pole).normalize_or(dir.any_orthonormal_vector());
        let out = hinge.cross(dir);
        let along = (a * a - b * b + d * d) / (2.0 * d);
        let up = (a * a - along * along).max(0.0).sqrt();
        let mid = from + dir * along + out * up;
        let end = from + dir * d;
        let rest_hinge = ru.cross(rest_pole).normalize_or(ru.any_orthonormal_vector());
        let turn_u = frame(mid - from, hinge) * frame(ru, rest_hinge).inverse();
        let turn_l = frame(end - mid, hinge) * frame(rl, rest_hinge).inverse();
        self.aim(s, j, u, turn_u * self.rest[u].turn);
        self.aim(s, j, l, turn_l * self.rest[l].turn);
        (far - (a + b)).max(0.0)
    }

    /// Put a foot where it should stand. `knee` is where the knee points.
    pub fn leg(&self, s: &mut Stance, j: &mut Vec<Joint>, side: usize, foot: &Foot, knee: Vec3) -> f32 {
        let bones = self.bones.leg[side];
        let miss = self.two_bones(s, j, bones, foot.ankle, Vec3::NEG_Y, knee);
        self.aim(s, j, bones[2], foot.turn * self.rest[bones[2]].turn);
        if let Some(t) = self.bones.toes[side] {
            self.aim(s, j, t, foot.turn * Quat::from_rotation_x(-foot.toes) * self.rest[t].turn);
        }
        miss
    }

    /// Put a hand where it should be. Part of the hand's twist goes into the forearm, as in life.
    pub fn arm(&self, s: &mut Stance, j: &mut Vec<Joint>, side: usize, g: &Grip) -> f32 {
        let [u, l, h] = self.bones.arm[side];
        let keep = self.turned(j, h);
        self.collar(s, j, side, g.wrist - j[u].at);
        let miss = self.two_bones(s, j, [u, l, h], g.wrist, Vec3::Y, g.elbow);
        let turn = match g.hand {
            Some([fingers, palm]) => frame(fingers, palm) * frame(self.hand_axes[side][0], self.hand_axes[side][1]).inverse(),
            None => keep,
        };
        let want = turn * self.rest[h].turn;
        let axis = (j[h].at - j[l].at).normalize_or(Vec3::NEG_Z);
        // the hand as the forearm would carry it, against the hand as it should be
        let carried = j[l].turn * self.rest[l].turn.inverse() * self.rest[h].turn;
        let twist = twist_of(want * carried.inverse(), axis);
        let part = Quat::IDENTITY.slerp(twist, 0.6);
        let fore = part * j[l].turn;
        self.aim(s, j, l, fore);
        self.aim(s, j, h, want);
        miss
    }

    /// The collar bone goes along when an arm is raised or reaches across; the arm keeps its direction.
    /// `to`: where the arm points, own axes.
    pub fn collar(&self, s: &mut Stance, j: &mut Vec<Joint>, side: usize, to: Vec3) {
        let Some(sh) = self.bones.shoulder[side] else { return };
        let chest = self.parent(sh).map_or(Quat::IDENTITY, |p| self.turned(j, p));
        let d = chest.inverse() * to.normalize_or(Vec3::NEG_Z);
        let part = |x: f32, a: f32, b: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
        // from the hanging arm: 0 = down, 180 = up
        let raised = d.z.clamp(-1.0, 1.0).acos().to_degrees();
        let lift = 26.0 * part(180.0 - raised, 60.0, 175.0);
        let ahead = 12.0 * part(-d.y, 0.55, 1.0) * part(-d.x * sign(side), -0.35, 0.5);
        let old = s.turn[sh];
        // a shrug of the pose stays
        let [a, b, c] = self.body.angles(sh, old);
        let want = self.body.turn(sh, [a.max(lift), if ahead > 0.5 { b.max(ahead) } else { b }, c]);
        if want.angle_between(old) < 0.004 { return }
        let upper = j[self.bones.arm[side][0]].turn;
        s.turn[sh] = want;
        *j = self.joints(s);
        self.aim(s, j, self.bones.arm[side][0], upper);
    }

    /// The sole's place for an ankle, or the other way round: where the ankle is when `point` of the foot
    /// (from the ankle, at rest) is at `at`.
    pub fn ankle_for(&self, at: Vec3, point: Vec3, turn: Quat) -> Vec3 {
        at - turn * point
    }
    /// How a foot stands in a stance.
    pub fn foot_of(&self, j: &[Joint], side: usize) -> Foot {
        let f = self.bones.leg[side][2];
        let toes = self.bones.toes[side].map_or(0.0, |t| {
            let q = self.turned(j, f).inverse() * self.turned(j, t);
            -2.0 * q.x.atan2(q.w)
        });
        Foot { ankle: j[f].at, turn: self.turned(j, f), toes: if toes.abs() > 3.0 { 0.0 } else { toes } }
    }
    /// Where a knee points in a stance: straight ahead if the leg is straight.
    pub fn knee_of(&self, j: &[Joint], side: usize) -> Vec3 {
        let [u, l, f] = self.bones.leg[side];
        let axis = (j[f].at - j[u].at).normalize_or(Vec3::NEG_Z);
        let out = (j[l].at - j[u].at) - axis * (j[l].at - j[u].at).dot(axis);
        let thigh = self.turned(j, u) * Vec3::NEG_Y;
        let flat = (thigh - axis * thigh.dot(axis)).normalize_or(Vec3::NEG_Y);
        // a nearly straight leg says little: lean on the thigh's own front
        let w = (out.length() / (0.06 * self.size.leg)).min(1.0);
        (out.normalize_or(flat) * w + flat * (1.0 - w)).normalize_or(Vec3::NEG_Y)
    }
    pub fn elbow_of(&self, j: &[Joint], side: usize) -> Vec3 {
        let [u, l, h] = self.bones.arm[side];
        let axis = (j[h].at - j[u].at).normalize_or(Vec3::NEG_Z);
        let out = (j[l].at - j[u].at) - axis * (j[l].at - j[u].at).dot(axis);
        out.try_normalize().unwrap_or(self.turned(j, u) * Vec3::Y)
    }
    /// How high the hips may be so that a foot is still in reach.
    pub fn reach_height(&self, j: &[Joint], side: usize, ankle: Vec3, stretch: f32) -> f32 {
        let hip = j[self.bones.leg[side][0]].at;
        let long = self.size.leg * stretch;
        let flat = (ankle.truncate() - hip.truncate()).length().min(long);
        ankle.z + (long * long - flat * flat).sqrt() - (hip.z - j[self.bones.hips].at.z)
    }
}
