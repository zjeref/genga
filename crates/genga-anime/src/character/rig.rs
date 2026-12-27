//! The skeleton with everything that hangs on it: hair, skirts, ribbons.

use super::{body::*, geo::*};
use genga_core::*;

pub struct Rig {
    pub arm: Armature,
    pub names: Vec<String>,
    /// bones that copy a share of another bone's turn: bone, from, share, only around its length
    pub follow: Vec<(String, String, f32, bool)>,
    /// for games: no chain has more than three bones
    pub light: bool,
}
/// How something swings.
#[derive(Clone, Copy)]
pub struct Swing {
    pub stiffness: f32,
    pub drag: f32,
    pub gravity: f32,
    pub radius: f32,
    /// outward from rest, degrees, 0 = any
    pub limit: f32,
}
impl Rig {
    pub fn new(body: &Body, light: bool) -> Rig {
        let mut arm = body.skeleton();
        if light {
            super::game::godot(&mut arm, body);
        }
        let mut follow = vec![];
        for s in ["Left", "Right"] {
            follow.push((format!("{s}UpperArmTwist"), format!("{s}UpperArm"), 0.6, false));
            follow.push((format!("{s}LowerArmTwist"), format!("{s}Hand"), 0.5, true));
        }
        Rig { names: arm.bones.keys().cloned().collect(), arm, follow, light }
    }
    /// A bone that sits where `like` does and makes `share` of its turns.
    pub fn helper(&mut self, name: &str, like: &str, share: f32) -> u16 {
        if let Some(i) = self.names.iter().position(|n| n == name) {
            return i as u16;
        }
        let b = self.arm.bones[like].clone();
        self.arm.bones.insert(name.into(), Bone { use_connect: false, ..b });
        self.names.push(name.into());
        self.follow.push((name.into(), like.into(), share, false));
        self.names.len() as u16 - 1
    }
    /// ... and then goes by `share` towards what another bone does.
    pub fn towards(&mut self, name: &str, other: &str, share: f32) {
        self.follow.push((name.into(), other.into(), share, false));
    }
    /// A chain of bones along points, root first.
    pub fn chain(&mut self, name: &str, parent: u16, points: &[Vec3], swing: Option<Swing>) -> Vec<u16> {
        let short: Vec<Vec3>;
        let points = if self.light && points.len() > 4 {
            let way = Path::line(points.to_vec());
            short = (0..=3).map(|i| way.at(i as f32 / 3.0)).collect();
            &short
        } else {
            points
        };
        let mut last = self.names[parent as usize].clone();
        let mut out = vec![];
        for (i, w) in points.windows(2).enumerate() {
            let n = unique_name(&if points.len() > 2 { format!("{name}{}", i + 1) } else { name.to_string() }, |n| self.arm.bones.contains_key(n));
            let mut b = Bone { parent: Some(last.clone()), head: w[0], tail: w[1], use_connect: i > 0, ..Default::default() };
            if (w[1] - w[0]).length() < 1e-4 {
                b.tail = w[0] - Vec3::Z * 0.01;
            }
            b.roll = b.roll_for_z(Vec3::NEG_Y);
            self.arm.bones.insert(n.clone(), b);
            self.names.push(n.clone());
            out.push(self.names.len() as u16 - 1);
            last = n;
        }
        if let Some(s) = swing {
            self.arm.springs.push(SpringChain {
                name: name.into(), bones: out.iter().map(|b| self.names[*b as usize].clone()).collect(), stiffness: s.stiffness, drag: s.drag, gravity: s.gravity, radius: s.radius, colliders: vec![], air: 0.45, limit: s.limit, ..Default::default()
            });
        }
        out
    }
    /// A ball or capsule (in the space of the character) that the named springs stay out of.
    pub fn collider(&mut self, bone: &str, a: Vec3, b: Vec3, radius: f32, springs: impl Fn(&str) -> bool) {
        let Some(rest) = self.arm.bones.get(bone).map(|b| b.rest_matrix().inverse()) else { return };
        let c = SpringCollider { bone: bone.into(), offset: rest.transform_point3(a), tail: rest.transform_point3(b), radius };
        for s in self.arm.springs.iter_mut().filter(|s| springs(&s.name)) {
            s.colliders.push(c.clone());
        }
    }
    /// A collider that never touches a chain at rest: smaller where a lock lies close, and none where it would be useless.
    pub fn room(&mut self, bone: &str, a: Vec3, b: Vec3, radius: f32, springs: impl Fn(&str) -> bool) {
        let bones = &self.arm.bones;
        let Some(rest) = bones.get(bone).map(|b| b.rest_matrix().inverse()) else { return };
        let near = |p: Vec3| p.distance(a + (b - a) * ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0));
        for s in self.arm.springs.iter_mut().filter(|s| springs(&s.name)) {
            let free = s.bones.iter().map(|n| near(bones[n].tail)).fold(f32::INFINITY, f32::min) - s.radius;
            if free > 0.3 * radius { s.colliders.push(SpringCollider { bone: bone.into(), offset: rest.transform_point3(a), tail: rest.transform_point3(b), radius: free.min(radius) }) }
        }
    }
}
/// Weights along a chain that hangs from `root`: `t` 0 = where it starts, 1 = its tip.
pub fn hang(root: Skin, bones: &[u16], t: f32) -> Skin {
    if bones.is_empty() || t <= 0.0 {
        return root;
    }
    root.mix(Skin::along(bones, t.min(0.999) * bones.len() as f32, 0.42), smoothstep(0.0, 0.7 / bones.len() as f32, t))
}
