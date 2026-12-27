//! Bones: from channel values to posed matrices.

use crate::{
    constraints::{self, Fk, Frame, Targets, split},
    ik,
    rig::{IkChain, Rig},
};
use genga_core::*;

/// World matrix and spaces of a posed bone.
pub(crate) fn bone_target(rig: &Rig, pose: &[Affine3A], armature: Affine3A, b: usize, head_tail: f32) -> (Affine3A, Frame) {
    let bone = &rig.bones[b];
    let fk = Fk::new(bone, bone.parent.map(|p| &pose[p as usize]));
    let mut m = pose[b];
    if head_tail != 0.0 {
        m.translation += m.matrix3.y_axis * (bone.length * head_tail);
    }
    (armature * m, Frame::Bone { armature, rest: bone.rest, fk })
}

/// The scene as seen from a bone: other bones of the same armature come from the pose being made.
struct Inside<'a> {
    rig: &'a Rig,
    object: &'a str,
    unit: usize,
    /// bones of the own unit that are ready
    done: &'a [u32],
    pose: &'a [Affine3A],
    armature: Affine3A,
    cx: &'a dyn Targets,
}
impl Targets for Inside<'_> {
    fn target(&self, object: &str, bone: &str, head_tail: f32) -> Option<(Affine3A, Frame)> {
        if object != self.object {
            return self.cx.target(object, bone, head_tail);
        }
        if bone.is_empty() {
            return Some((self.armature, Frame::Object { parent: Affine3A::IDENTITY, own_rotation: Quat::IDENTITY }));
        }
        let b = self.rig.bone(bone)?;
        let unit = self.rig.unit_of[b];
        if self.rig.units[self.unit].deps.contains(&unit) || self.done.contains(&(b as u32)) {
            return Some(bone_target(self.rig, self.pose, self.armature, b, head_tail));
        }
        // part of a circle: at rest
        let r = &self.rig.bones[b];
        let mut m = r.rest;
        m.translation += m.matrix3.y_axis * (r.length * head_tail);
        Some((self.armature * m, Frame::Bone { armature: self.armature, rest: r.rest, fk: Fk { place: r.rest, axes: r.rest.matrix3, aligned: None, connected: r.connected } }))
    }
    fn path(&self, object: &str) -> Option<std::sync::Arc<genga_geo::curve::Path>> {
        self.cx.path(object)
    }
    fn nearest(&self, object: &str, local: Vec3) -> Option<(Vec3, Vec3)> {
        self.cx.nearest(object, local)
    }
}

/// Evaluate one unit of a rig. `pose` has all bones; those the unit reads must be done, and it
/// writes its own.
pub(crate) fn solve_unit(rig: &Rig, unit: usize, object: &str, o: &Object, armature_world: Affine3A, pose: &mut [Affine3A], cx: &dyn Targets) {
    let u = &rig.units[unit];
    for (i, &b) in u.bones.iter().enumerate() {
        let bone = &rig.bones[b as usize];
        let fk = Fk::new(bone, bone.parent.map(|p| &pose[p as usize]));
        let pb = o.pose.bones.get(&bone.name);
        let mut m = match pb {
            Some(p) => fk.pose_of(&Affine3A::from_mat4(p.matrix_basis())),
            None => fk.pose_of(&Affine3A::IDENTITY),
        };
        if let Some(p) = pb.filter(|p| p.constraints.iter().any(|c| !matches!(c.kind, ConstraintKind::Ik { .. }))) {
            let frame = Frame::Bone { armature: armature_world, rest: bone.rest, fk };
            let inside = Inside { rig, object, unit, done: &u.bones[..i], pose, armature: armature_world, cx };
            let w = constraints::run(&p.constraints, armature_world * m, &frame, p.rotation_mode, bone.length, &inside);
            let at = m.translation;
            m = armature_world.inverse() * w;
            if bone.connected {
                // the chain does not break
                m.translation = at;
            }
        }
        if let Some(c) = bone.cheat(&o.expressions) {
            m = Fk::new(bone, bone.parent.map(|p| &pose[p as usize])).cheated(m, c);
        }
        pose[b as usize] = if m.is_finite() { m } else { bone.rest };
    }
    for chain in &u.iks {
        let before: Vec<Affine3A> = u.bones.iter().map(|b| pose[*b as usize]).collect();
        if !reach(rig, chain, unit, object, o, armature_world, pose, cx) {
            continue;
        }
        // bones of this unit that hang on the chain without being part of it go along
        for (i, b) in u.bones.iter().enumerate() {
            let Some(p) = rig.bones[*b as usize].parent.filter(|_| !chain.bones.contains(b)) else { continue };
            if let Some(k) = u.bones.iter().position(|x| *x == p) {
                pose[*b as usize] = pose[p as usize] * before[k].inverse() * before[i];
            }
        }
    }
}

/// Solve one IK constraint. Returns false when it does nothing.
#[allow(clippy::too_many_arguments)]
fn reach(rig: &Rig, chain: &IkChain, unit: usize, object: &str, o: &Object, armature_world: Affine3A, pose: &mut [Affine3A], cx: &dyn Targets) -> bool {
    let tip = *chain.bones.last().unwrap() as usize;
    let Some(c) = o.pose.bones.get(&rig.bones[tip].name).and_then(|p| p.constraints.get(chain.constraint)) else { return false };
    let ConstraintKind::Ik { target, subtarget, pole_target, pole_subtarget, pole_angle, use_rotation, use_stretch, .. } = &c.kind else { return false };
    if c.mute || c.influence <= 0.0 {
        return false;
    }
    let to_pose = armature_world.inverse();
    let inside = Inside { rig, object, unit, done: &[], pose, armature: armature_world, cx };
    let place = |t: &Option<String>, bone: &str, along: f32| inside.target(t.as_deref()?, bone, along).map(|(w, _)| to_pose * w);
    let Some(goal) = place(target, subtarget, c.head_tail) else { return false };
    let pole_at = place(pole_target, pole_subtarget, 0.0);

    let turned = *use_rotation && chain.bones.len() > 1;
    let mut joints: Vec<Vec3> = chain.bones.iter().map(|b| pose[*b as usize].translation.into()).collect();
    let end = pose[tip].transform_point3(Vec3::Y * rig.bones[tip].length);
    joints.push(end);
    let mut at: Vec3 = end.lerp(goal.translation.into(), c.influence);
    let mut bones: &[u32] = &chain.bones;
    let tip_turn = turned.then(|| {
        // the last bone takes the target's rotation; the others bring its head to the right place
        let (_, now, _) = split(&pose[tip]);
        let want = now.slerp(split(&goal).1, c.influence);
        let turn = want * now.inverse();
        at -= turn * (end - joints[joints.len() - 2]);
        joints.pop();
        bones = &chain.bones[..chain.bones.len() - 1];
        turn
    });
    let front = |m: &Mat3A| Vec3::from(m.x_axis * pole_angle.cos() + m.z_axis * pole_angle.sin());
    let pole = pole_at.map(|p| ik::Pole { at: p.translation.into(), front: front(&pose[bones[0] as usize].matrix3), influence: c.influence });
    let stretch: Vec<f32> = bones.iter().map(|b| if *use_stretch { o.pose.bones.get(&rig.bones[*b as usize].name).map_or(0.0, |p| p.ik_stretch.clamp(0.0, 1.0)) } else { 0.0 }).collect();
    let end = bend_chain(rig, bones, &joints, at, pole, &stretch, pose);
    if let Some(turn) = tip_turn {
        let m = &mut pose[tip];
        m.matrix3 = Mat3A::from_quat(turn) * m.matrix3;
        m.translation = end.into();
    }
    true
}

/// Bend a chain so that the last of its `joints` (heads of the bones, then the end) comes to `goal`.
/// Returns where it came.
pub(crate) fn bend_chain(rig: &Rig, bones: &[u32], joints: &[Vec3], goal: Vec3, pole: Option<ik::Pole>, stretch: &[f32], pose: &mut [Affine3A]) -> Vec3 {
    let root = &rig.bones[bones[0] as usize];
    // how far the character has turned since the rest pose, for "knees bend forward"
    let carried = root.parent.map_or(Quat::IDENTITY, |p| split(&(pose[p as usize] * rig.bones[p as usize].rest_inv)).1);
    let bend = bones[1..].iter().find_map(|b| rig.bones[*b as usize].bend).map_or(Vec3::from(-pose[bones[0] as usize].matrix3.z_axis), |b| carried * b);
    let s = ik::solve(&ik::Chain { joints, stretch, bend, goal, pole });
    for (i, b) in bones.iter().enumerate() {
        let m = &mut pose[*b as usize];
        m.matrix3 = Mat3A::from_quat(s.turn[i]) * m.matrix3;
        m.matrix3.y_axis *= s.longer[i];
        m.translation = s.joints[i].into();
    }
    s.joints[bones.len()]
}
