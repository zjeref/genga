//! Bones for tools: posing by hand, reaching, baking, mirroring. Between channel values (what is
//! stored and keyed) and places in the armature's space.

use crate::{
    constraints::{Fk, split},
    pose::bend_chain,
    rig::Rig,
};
use genga_core::*;
use std::sync::Arc;

/// A skeleton without the constraints of any object: channel values <-> posed bones.
///
/// Bones are numbered as in [`Armature::bones`]; matrices map bone space to armature space, as in
/// [`EvalObject::bones`].
pub struct Skeleton {
    rig: Rig,
    /// parents first
    order: Vec<usize>,
    /// how far expressions move bones and by what they enlarge them
    cheats: Vec<Option<(Vec3A, f32)>>,
}
impl Skeleton {
    pub fn new(armature: &Arc<Armature>) -> Skeleton {
        let rig = Rig::new("", armature, &Object::default(), &[], &mut vec![]);
        let order = rig.units.iter().flat_map(|u| &u.bones).map(|b| *b as usize).collect();
        let cheats = vec![None; rig.bones.len()];
        Skeleton { rig, order, cheats }
    }
    /// Take the expressions into account that move bones ([`Expression::bones`]): places are as
    /// shown, channels stay free of them. `values` as in [`Object::expressions`].
    pub fn express(&mut self, values: &IndexMap<String, f32>) {
        self.cheats = self.rig.bones.iter().map(|b| b.cheat(values)).collect();
    }
    /// Bone numbers, parents before their children.
    pub fn order(&self) -> &[usize] {
        &self.order
    }
    pub fn parent(&self, bone: usize) -> Option<usize> {
        self.rig.bones[bone].parent.map(|p| p as usize)
    }
    pub fn rest(&self, bone: usize) -> Affine3A {
        self.rig.bones[bone].rest
    }
    pub fn length(&self, bone: usize) -> f32 {
        self.rig.bones[bone].length
    }
    pub fn name(&self, bone: usize) -> &str {
        &self.rig.bones[bone].name
    }
    pub fn find(&self, name: &str) -> Option<usize> {
        self.rig.bone(name)
    }
    fn fk(&self, bone: usize, posed: &[Affine3A]) -> Fk {
        let b = &self.rig.bones[bone];
        Fk::new(b, b.parent.map(|p| &posed[p as usize]))
    }

    fn shown(&self, bone: usize, posed: &[Affine3A], basis: &Affine3A) -> Affine3A {
        let fk = self.fk(bone, posed);
        let m = fk.pose_of(basis);
        self.cheats[bone].map_or(m, |c| fk.cheated(m, c))
    }

    /// Where the channel values put the bones, before any constraint.
    pub fn posed(&self, pose: &Pose) -> Vec<Affine3A> {
        let mut out: Vec<Affine3A> = self.rig.bones.iter().map(|b| b.rest).collect();
        for &i in &self.order {
            let basis = pose.bones.get(self.name(i)).map_or(Affine3A::IDENTITY, |p| Affine3A::from_mat4(p.matrix_basis()));
            out[i] = self.shown(i, &out, &basis);
        }
        out
    }
    /// The location, rotation and scale channels that bring a bone to `m` while its parent stands
    /// as in `posed`. A connected bone cannot leave its parent: its location comes back as zero.
    pub fn channels(&self, bone: usize, m: &Affine3A, posed: &[Affine3A]) -> (Vec3, Quat, Vec3) {
        let fk = self.fk(bone, posed);
        let m = self.cheats[bone].map_or(*m, |c| fk.uncheated(*m, c));
        let (at, turn, scale) = split(&fk.basis_of(&m));
        (if self.rig.bones[bone].connected { Vec3::ZERO } else { at }, turn, scale)
    }
    /// Where a bone comes when its parent stands as in `posed` and it does nothing itself.
    pub fn carried(&self, bone: usize, posed: &[Affine3A]) -> Affine3A {
        self.shown(bone, posed, &Affine3A::IDENTITY)
    }
    /// Give one bone another place and take everything below it along.
    pub fn place(&self, bone: usize, m: Affine3A, posed: &mut [Affine3A]) {
        self.place_all(&[(bone, m)], posed);
    }
    fn place_all(&self, set: &[(usize, Affine3A)], posed: &mut [Affine3A]) {
        let before = posed.to_vec();
        let mut moved = vec![false; posed.len()];
        for &i in &self.order {
            if let Some((_, m)) = set.iter().find(|(b, _)| *b == i) {
                posed[i] = *m;
                moved[i] = true;
            } else if let Some(p) = self.parent(i).filter(|p| moved[*p]) {
                posed[i] = posed[p] * before[p].inverse() * before[i];
                moved[i] = true;
            }
        }
    }
    /// The bones of an IK chain of `count` bones ending at `tip`, root first. 0 = up to the root,
    /// or for a human arm or leg its two long bones.
    pub fn chain(&self, tip: usize, count: usize) -> Vec<usize> {
        let mut out = vec![tip];
        let count = match count {
            0 if self.rig.bones[tip].bend.is_some() => 2,
            n => n,
        };
        while let Some(p) = self.parent(out[out.len() - 1]).filter(|_| count == 0 || out.len() < count) {
            out.push(p);
        }
        out.reverse();
        out
    }
    /// Bend a chain (root first) so that the tail of its last bone comes to `goal`; what hangs on
    /// it goes along. The middle turns towards `pole` when there is one. Returns how far it misses.
    pub fn reach(&self, chain: &[usize], goal: Vec3, pole: Option<Vec3>, posed: &mut [Affine3A]) -> f32 {
        let Some(&tip) = chain.last() else { return 0.0 };
        let bones: Vec<u32> = chain.iter().map(|b| *b as u32).collect();
        let tail = |posed: &[Affine3A]| posed[tip].transform_point3(Vec3::Y * self.length(tip));
        let mut joints: Vec<Vec3> = chain.iter().map(|b| posed[*b].translation.into()).collect();
        joints.push(tail(posed));
        let mut new = posed.to_vec();
        bend_chain(&self.rig, &bones, &joints, goal, None, &vec![0.0; chain.len()], &mut new);
        if let Some(pole) = pole.filter(|_| chain.len() > 1) {
            let root = joints[0];
            let axis = (tail(&new) - root).normalize_or(Vec3::Y);
            let side = |p: Vec3| ((p - root) - axis * (p - root).dot(axis)).try_normalize();
            // the joint that sticks out most is the elbow
            let elbow = chain[1..].iter().map(|b| Vec3::from(new[*b].translation)).max_by(|a, b| (*a - root).cross(axis).length().total_cmp(&(*b - root).cross(axis).length()));
            if let (Some(a), Some(b)) = (elbow.and_then(side), side(pole)) {
                let turn = Quat::from_axis_angle(axis, axis.dot(a.cross(b)).atan2(a.dot(b)));
                let about = Affine3A::from_translation(root) * Affine3A::from_quat(turn) * Affine3A::from_translation(-root);
                chain.iter().for_each(|b| new[*b] = about * new[*b]);
            }
        }
        let set: Vec<(usize, Affine3A)> = chain.iter().map(|b| (*b, new[*b])).collect();
        self.place_all(&set, posed);
        tail(posed).distance(goal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn arm() -> Arc<Armature> {
        let mut a = Armature::default();
        let mut add = |n: &str, p: Option<&str>, h: Vec3, t: Vec3, connect| a.bones.insert(n.into(), Bone { parent: p.map(String::from), head: h, tail: t, roll: h.x * 3.0, use_connect: connect, ..Default::default() });
        add("Hand", Some("Lower"), vec3(2.0, 0.1, 0.0), vec3(2.3, 0.1, 0.0), true);
        add("Upper", None, Vec3::ZERO, Vec3::X, false);
        add("Lower", Some("Upper"), Vec3::X, vec3(2.0, 0.1, 0.0), true);
        Arc::new(a)
    }
    #[test]
    fn channels_and_places_are_two_sides_of_one_thing() {
        let s = Skeleton::new(&arm());
        let mut pose = Pose::default();
        for (n, e) in [("Upper", vec3(0.3, 1.0, -0.4)), ("Lower", vec3(-1.2, 0.2, 0.1)), ("Hand", vec3(0.0, 2.0, 0.5))] {
            pose.bones.insert(n.into(), PoseBone { rotation_quaternion: euler_to_quat(e, RotationMode::Xyz), scale: vec3(1.0, 1.2, 1.0), location: if n == "Upper" { Vec3::ONE } else { Vec3::ZERO }, ..Default::default() });
        }
        let posed = s.posed(&pose);
        for i in 0..3 {
            let (l, r, c) = s.channels(i, &posed[i], &posed);
            let p = &pose.bones[s.name(i)];
            assert!(l.abs_diff_eq(p.location, 1e-4) && r.dot(p.rotation()).abs() > 0.99999 && c.abs_diff_eq(p.scale, 1e-3), "{}: {l} {r} {c}", s.name(i));
        }
        assert_eq!(s.order()[0], 1, "parents first");
    }
    #[test]
    fn expressions_that_move_bones_stay_out_of_the_channels() {
        let mut a = (*arm()).clone();
        a.expressions.insert("longArm".into(), Expression { bones: vec![BoneBind { bone: "Lower".into(), location: vec3(0.4, 0.0, 0.0), scale: 1.0 }, BoneBind { bone: "Hand".into(), scale: 2.0, ..Default::default() }], ..Default::default() });
        let mut s = Skeleton::new(&Arc::new(a));
        let mut pose = Pose::default();
        pose.bones.insert("Upper".into(), PoseBone { rotation_quaternion: Quat::from_rotation_z(1.0), location: Vec3::Y, ..Default::default() });
        let plain = s.posed(&pose);
        s.express(&[("longArm".to_string(), 0.5)].into_iter().collect());
        let long = s.posed(&pose);
        let gap = |p: &[Affine3A]| (p[2].translation - p[1].translation).length();
        assert!((gap(&long) - gap(&plain) - 0.2).abs() < 1e-3 && (long[0].matrix3.y_axis.length() - 1.5).abs() < 1e-4);
        for i in 0..3 {
            let (l, r, c) = s.channels(i, &long[i], &long);
            let p = pose.bones.get(s.name(i)).cloned().unwrap_or_default();
            assert!(l.abs_diff_eq(p.location, 1e-4) && r.dot(p.rotation()).abs() > 0.99999 && c.abs_diff_eq(Vec3::ONE, 1e-3), "{l} {r} {c}");
        }
    }
    #[test]
    fn reaching_takes_the_hand_along() {
        let s = Skeleton::new(&arm());
        let rest = s.posed(&Pose::default());
        for pole in [vec3(0.0, 0.0, 5.0), vec3(0.0, 0.0, -5.0), vec3(0.0, 4.0, 0.0)] {
            let mut p = rest.clone();
            let chain = s.chain(2, 2);
            assert_eq!(chain, [1, 2]);
            let goal = vec3(1.0, 0.3, 0.2);
            let miss = s.reach(&chain, goal, Some(pole), &mut p);
            assert!(miss < 1e-4, "{miss}");
            assert!((p[0].translation - Vec3A::from(goal)).length() < 1e-4, "the hand is where the arm ends");
            assert!(Vec3::from(p[2].translation).dot(pole) > 0.0, "the elbow points to the pole");
        }
        let mut p = rest.clone();
        assert!((s.reach(&s.chain(2, 2), vec3(9.0, 0.0, 0.0), None, &mut p) - 7.0).abs() < 0.01);
    }
}
