//! Movement of one figure put on another: the same directions of the limbs, steps in proportion to the legs.

use super::*;
use genga_core::*;

/// Where a bone points at rest: to the next joint of its chain.
fn ahead(f: &Figure, role: &str) -> Option<Vec3> {
    let side = if role.starts_with("left") { LEFT } else { RIGHT };
    let b = &f.bones;
    let (a, c) = match role.trim_start_matches("left").trim_start_matches("right") {
        "UpperArm" => (b.arm[side][0], b.arm[side][1]),
        "LowerArm" => (b.arm[side][1], b.arm[side][2]),
        "Hand" => return Some(f.hand_axes[side][0]),
        "UpperLeg" => (b.leg[side][0], b.leg[side][1]),
        "LowerLeg" => (b.leg[side][1], b.leg[side][2]),
        // spine, head, feet: both stand upright on flat soles
        _ => return None,
    };
    (f.rest[c].at - f.rest[a].at).try_normalize()
}

/// `run` as acted by `src`, for `dst`, which starts where `from` stands and faces. Feet that stand still do so here too.
pub fn retarget(src: &Figure, run: &[Stance], dst: &Figure, from: &Stance) -> Vec<Stance> {
    if run.is_empty() { return vec![] }
    let joints: Vec<Vec<Joint>> = run.iter().map(|s| src.joints(s)).collect();
    // the ground of the recording: the lowest place that a foot is often at
    let mut low: Vec<f32> = joints.iter().map(|j| src.sole_low(j, LEFT).min(src.sole_low(j, RIGHT))).collect();
    low.sort_by(f32::total_cmp);
    let floor = low[low.len() / 20];
    let ratio = dst.size.leg / src.size.leg.max(1e-6);
    // parents before children, whatever order the roles come in
    let mut roles: Vec<(usize, usize, Quat)> = dst.body.roles.iter().filter_map(|(r, d)| {
        let s = src.role(r)?;
        if dst.bones.eyes.contains(&Some(*d)) { return None }
        let turn = match (ahead(dst, r), ahead(src, r)) { (Some(a), Some(b)) => Quat::from_rotation_arc(a, b), _ => Quat::IDENTITY };
        Some((s, *d, turn))
    }).collect();
    let depth = |mut b: usize| { let mut n = 0; while let Some(p) = dst.parent(b) { b = p; n += 1 } n };
    roles.sort_by_key(|r| depth(r.1));

    // the hips lead: where they go over the ground and which way they face
    let place = |i: usize| -> (Vec3, f32) {
        let (s, j) = (&run[i], &joints[i]);
        let h = src.bones.hips;
        let front = src.turned(j, h) * Vec3::NEG_Y;
        let flat = Affine3A::from_rotation_translation(Quat::from_rotation_z(s.yaw), s.at / src.scale);
        (flat.transform_point3(j[h].at), s.yaw + if front.truncate().length() > 0.3 { yaw_of(front) } else { 0.0 })
    };
    let (home, face) = place(0);
    let mut yaw = 0.0;
    run.iter().enumerate().map(|(i, s)| {
        let j = &joints[i];
        let (p, turn) = place(i);
        yaw = near_angle(turn - face, yaw);
        // from the recording's axes into the character's own, which turn with its hips
        let own = Quat::from_rotation_z(s.yaw - turn);
        let mut out = from.clone();
        out.at = from.at + Quat::from_rotation_z(from.yaw - face) * ((p - home) * ratio * dst.scale).with_z(0.0);
        out.yaw = from.yaw + yaw;
        out.hips = vec3(0.0, 0.0, (j[src.bones.hips].at.z - floor) * ratio - dst.rest[dst.bones.hips].at.z);
        let mut k = dst.joints(&out);
        for (a, b, c) in &roles {
            dst.aim(&mut out, &mut k, *b, own * src.turned(j, *a) * *c * dst.rest[*b].turn);
        }
        let hips = j[src.bones.hips].at;
        let feet: Vec<(Foot, Vec3)> = (0..2).map(|side| {
            let f = src.foot_of(j, side);
            let turn = own * f.turn;
            let sole = &dst.sole[side];
            let under = [sole.heel, sole.ball, sole.toe].iter().map(|p| (turn * *p).z).fold(f32::MAX, f32::min);
            let at = own * (f.ankle - hips) * ratio;
            let up = ((src.sole_low(j, side) - floor) * ratio).max(0.0);
            (Foot { ankle: (at + k[dst.bones.hips].at.with_z(0.0)).with_z(up - under), turn, toes: f.toes }, own * src.knee_of(j, side))
        }).collect();
        // no leg is pulled longer than it is
        let high = (0..2).map(|side| dst.reach_height(&k, side, feet[side].0.ankle, 0.998)).fold(f32::MAX, f32::min);
        if high < k[dst.bones.hips].at.z {
            out.hips.z += high - k[dst.bones.hips].at.z;
            k = dst.joints(&out);
        }
        for (side, (foot, knee)) in feet.iter().enumerate() { dst.leg(&mut out, &mut k, side, foot, *knee); }
        out
    }).collect()
}
