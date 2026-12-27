//! Any skeleton as plain joints: what all kinds have in common.

use super::Frame;
use crate::motion::{Joint, Skin, body::roles_of, static_world};
use genga_core::*;
use genga_eval::Skeleton;
use std::sync::Arc;

/// A skeleton whatever it belongs to. Own axes: x = its left, y = its back, z = up, the ground at 0; lengths as in the armature.
pub struct Tree {
    pub name: String,
    pub armature: Arc<Armature>,
    pub rest: Vec<Joint>,
    pub tail: Vec<Vec3>,
    pub parent: Vec<Option<usize>>,
    /// parents first
    pub order: Vec<usize>,
    /// own axes -> armature space
    pub axes: Affine3A,
    /// metres in the world per unit of length here
    pub scale: f32,
    /// some points of the skin that each bone holds, at rest: the outermost ones in many directions
    pub hull: Vec<Vec<Vec3>>,
    /// the same for the skin it shares with a neighbour that holds more of it
    pub edge: Vec<Vec<Vec3>>,
    /// the middle of what each bone holds and how far it goes to the sides, without horns and ears
    pub bulk: Vec<Option<(Vec3, Vec3)>>,
    /// height
    pub size: f32,
    /// the bone that carries the whole thing through the world
    pub root: Option<usize>,
    /// bones whose errors show as sliding feet
    pub leg_bones: Vec<usize>,
}

/// Directions around a point: the corners, edges and faces of a cube.
pub(crate) fn around() -> Vec<Vec3> {
    let mut v = vec![];
    for x in -1..=1 { for y in -1..=1 { for z in -1..=1 { if (x, y, z) != (0, 0, 0) { v.push(vec3(x as f32, y as f32, z as f32).normalize()) } } } }
    v
}
/// The outermost points of a cloud.
pub(crate) fn outline(p: &[Vec3]) -> Vec<Vec3> {
    let mut v: Vec<Vec3> = around().iter().filter_map(|d| p.iter().copied().max_by(|a, b| a.dot(*d).total_cmp(&b.dot(*d)))).collect();
    v.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)).then(a.z.total_cmp(&b.z)));
    v.dedup();
    v
}

/// A cloud as an egg: the middle and the half axes. What only a few points say (ears, horns, spikes) does not count.
fn bulk(p: &[Vec3]) -> Option<(Vec3, Vec3)> {
    if p.len() < 12 { return None }
    let mut v = [[0.0f32; 2]; 3];
    for (k, out) in v.iter_mut().enumerate() {
        let mut x: Vec<f32> = p.iter().map(|p| p[k]).collect();
        x.sort_by(f32::total_cmp);
        let at = |u: f32| x[((x.len() - 1) as f32 * u).round() as usize];
        let (a, b) = (at(0.08), at(0.92));
        let more = 0.09 * (b - a);
        *out = [(a - more).max(x[0]), (b + more).min(x[x.len() - 1])];
    }
    let [a, b] = [0, 1].map(|i| vec3(v[0][i], v[1][i], v[2][i]));
    Some(((a + b) / 2.0, ((b - a) / 2.0).max(Vec3::splat(1e-4))))
}

impl Tree {
    /// `front`: which way it looks, in the armature's space; `None` = from the bones, else -Y.
    pub fn new(doc: &Doc, name: &str, front: Option<Vec3>) -> Result<Tree> {
        let ObjectData::Armature(data) = &doc.object(name)?.data else { return Err(Error::invalid(format!("\"{name}\" has no skeleton: asset.rig makes one"))) };
        let armature = doc.armature(data)?.clone();
        if armature.bones.is_empty() { return Err(Error::invalid(format!("the skeleton \"{name}\" has no bones"))) }
        let sk = Skeleton::new(&armature);
        let up = Vec3::Z;
        let front = front.map(|f| f.with_z(0.0)).and_then(Vec3::try_normalize).unwrap_or(Vec3::NEG_Y);
        let turn = Quat::from_mat3(&Mat3::from_cols(up.cross(front).normalize(), -front, up));
        let own = |p: Vec3| turn.inverse() * p;
        let skin = Skin::new(doc, name, &armature, own);
        let n = armature.bones.len();
        let hull: Vec<Vec<Vec3>> = (0..n).map(|b| outline(&skin.of(&[Some(b)]))).collect();
        let edge: Vec<Vec<Vec3>> = (0..n).map(|b| outline(skin.shared(b))).collect();
        let bulk: Vec<Option<(Vec3, Vec3)>> = (0..n).map(|b| bulk(&skin.of(&[Some(b)]))).collect();
        let bones: Vec<&Bone> = armature.bones.values().collect();
        let ends = || bones.iter().flat_map(|b| [own(b.head), own(b.tail)]);
        let low = hull.iter().flatten().map(|p| p.z).reduce(f32::min).unwrap_or_else(|| ends().map(|p| p.z).fold(f32::MAX, f32::min));
        let high = hull.iter().flatten().map(|p| p.z).reduce(f32::max).unwrap_or_else(|| ends().map(|p| p.z).fold(f32::MIN, f32::max));
        let base = Vec3::Z * low;
        let hull = hull.into_iter().map(|v| v.into_iter().map(|p| p - base).collect()).collect();
        // the bone without a parent that carries the rest and no skin; a skeleton may also begin at the hips
        // a skeleton without a bone for the way begins with a part of the body
        let hips = |n: &str| { let n = n.to_lowercase(); ["hip", "pelvis", "spine", "body", "head", "stem", "trunk"].iter().any(|w| n.contains(w)) };
        let root = (0..n).find(|b| sk.parent(*b).is_none() && !hips(armature.bones.get_index(*b).unwrap().0) && (0..n).any(|c| sk.parent(c) == Some(*b)));
        Ok(Tree {
            name: name.into(),
            rest: bones.iter().enumerate().map(|(b, x)| Joint { at: own(x.head) - base, turn: (turn.inverse() * Quat::from_mat3a(&sk.rest(b).matrix3)).normalize() }).collect(),
            tail: bones.iter().map(|x| own(x.tail) - base).collect(),
            parent: (0..n).map(|b| sk.parent(b)).collect(),
            order: sk.order().to_vec(),
            axes: Affine3A::from_rotation_translation(turn, turn * base),
            scale: static_world(doc, name).matrix3.determinant().abs().cbrt().max(1e-6),
            bulk: bulk.into_iter().map(|b| b.map(|(m, r)| (m - base, r))).collect(),
            edge: edge.into_iter().map(|v| v.into_iter().map(|p| p - base).collect()).collect(),
            hull, size: (high - low).max(1e-3), root,
            leg_bones: vec![],
            armature: armature.clone(),
        })
    }
    pub fn still(&self) -> Frame {
        Frame { at: Vec3::ZERO, yaw: 0.0, turn: vec![Quat::IDENTITY; self.rest.len()], moved: vec![] }
    }
    pub fn bone_name(&self, b: usize) -> &str {
        self.armature.bones.get_index(b).unwrap().0
    }
    /// Where a bone is when it does nothing itself.
    fn carried(&self, b: usize, j: &[Joint]) -> Joint {
        match self.parent[b] {
            Some(p) => {
                let d = j[p].turn * self.rest[p].turn.inverse();
                Joint { at: j[p].at + d * (self.rest[b].at - self.rest[p].at), turn: (d * self.rest[b].turn).normalize() }
            }
            None => self.rest[b],
        }
    }
    /// How the parent of a bone is turned from rest.
    fn frame(&self, b: usize, j: &[Joint]) -> Quat {
        self.parent[b].map_or(Quat::IDENTITY, |p| self.turned(j, p))
    }
    pub fn joints(&self, f: &Frame) -> Vec<Joint> {
        let mut j = self.rest.clone();
        for &b in &self.order {
            let c = self.carried(b, &j);
            let m = f.moved.iter().find(|m| m.0 == b).map_or(Vec3::ZERO, |m| m.1);
            j[b] = Joint { at: c.at + self.frame(b, &j) * m, turn: (c.turn * f.turn[b]).normalize() };
        }
        j
    }
    /// How far a bone is turned from rest, own axes.
    pub fn turned(&self, j: &[Joint], b: usize) -> Quat {
        j[b].turn * self.rest[b].turn.inverse()
    }
    /// Turn a bone by a rotation given in own axes, on top of what its parents do.
    pub fn turn(&self, f: &mut Frame, b: usize, own: Quat) {
        let r = self.rest[b].turn;
        f.turn[b] = (r.inverse() * own * r).normalize();
    }
    /// Turn a bone so that it stands turned by `own` from rest, whatever its parents do.
    pub fn aim(&self, f: &mut Frame, j: &mut Vec<Joint>, b: usize, own: Quat) {
        f.turn[b] = (self.carried(b, j).turn.inverse() * own * self.rest[b].turn).normalize();
        *j = self.joints(f);
    }
    /// A point that a bone carries, given where it is at rest.
    pub fn carry(&self, j: &[Joint], b: usize, rest: Vec3) -> Vec3 {
        j[b].at + self.turned(j, b) * (rest - self.rest[b].at)
    }
    /// The lowest point of the skin of some bones.
    pub fn lowest(&self, j: &[Joint], bones: impl Fn(usize) -> bool) -> f32 {
        (0..self.rest.len()).filter(|b| bones(*b)).flat_map(|b| self.hull[b].iter().map(move |p| (b, p))).map(|(b, p)| self.carry(j, b, *p).z).fold(f32::MAX, f32::min)
    }
    /// The bone and all below it.
    pub fn below(&self, top: usize) -> Vec<usize> {
        self.order.iter().copied().filter(|b| { let mut b = *b; loop { if b == top { return true } match self.parent[b] { Some(p) => b = p, None => return false } } }).collect()
    }
    /// The next bone of a chain: the child that goes on where this one ends.
    pub fn next(&self, b: usize) -> Option<usize> {
        (0..self.rest.len()).filter(|c| self.parent[*c] == Some(b)).min_by(|a, c| self.rest[*a].at.distance(self.tail[b]).total_cmp(&self.rest[*c].at.distance(self.tail[b])))
    }

    /// Bend the chain a > b so that the point `end` (at rest, carried by b) comes to `goal`; the middle joint goes towards `pole`
    /// (at rest: `rest_pole`). Returns how far the goal is out of reach.
    pub fn reach(&self, f: &mut Frame, j: &mut Vec<Joint>, [a, b]: [usize; 2], end: Vec3, goal: Vec3, rest_pole: Vec3, pole: Vec3) -> f32 {
        let (ra, rb) = (self.rest[b].at - self.rest[a].at, end - self.rest[b].at);
        let (la, lb) = (ra.length().max(1e-6), rb.length().max(1e-6));
        let from = j[a].at;
        let to = goal - from;
        let far = to.length();
        let dir = to.normalize_or(Vec3::NEG_Z);
        let d = far.clamp((la - lb).abs() * 1.02 + 1e-5, (la + lb) * 0.9995);
        let hinge = dir.cross(pole).normalize_or(dir.any_orthonormal_vector());
        let out = hinge.cross(dir);
        let along = (la * la - lb * lb + d * d) / (2.0 * d);
        let up = (la * la - along * along).max(0.0).sqrt();
        let mid = from + dir * along + out * up;
        // the hinge at rest: as the joint is bent there, unless it is bent the wrong way or not at all
        let (bend, plain) = (rb.cross(ra), ra.cross(rest_pole).normalize_or(ra.any_orthonormal_vector()));
        let rest_hinge = if bend.length() > 0.03 * la * lb && bend.dot(plain) > 0.0 { bend.normalize() } else { plain };
        let q = |r: Vec3, now: Vec3| basis(now, hinge) * basis(r, rest_hinge).inverse();
        self.aim(f, j, a, q(ra, mid - from));
        self.aim(f, j, b, q(rb, from + dir * d - mid));
        (far - (la + lb)).max(0.0)
    }
}
/// Axes of a limb: along it, and the hinge it bends around.
pub(super) fn basis(along: Vec3, hinge: Vec3) -> Quat {
    let d = along.normalize_or(Vec3::NEG_Z);
    let h = (hinge - d * hinge.dot(d)).normalize_or(d.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(d, h, d.cross(h)))
}

/// What a skeleton belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Human,
    Beast,
    Bird,
    Openable,
    Vehicle,
    Machine,
    Plant,
    Other,
}
pub const KINDS: [(&str, AssetKind); 8] = [("human", AssetKind::Human), ("beast", AssetKind::Beast), ("bird", AssetKind::Bird), ("openable", AssetKind::Openable), ("vehicle", AssetKind::Vehicle), ("machine", AssetKind::Machine), ("plant", AssetKind::Plant), ("other", AssetKind::Other)];
impl AssetKind {
    pub fn named(n: &str) -> Result<AssetKind> {
        KINDS.iter().find(|k| k.0 == n).map(|k| k.1).ok_or_else(|| Error::not_found("kind", n, KINDS.iter().map(|k| k.0)))
    }
    pub fn name(self) -> &'static str {
        KINDS.iter().find(|k| k.1 == self).unwrap().0
    }
    /// What it says on the object (`asset_kind`), or what the names of the bones tell.
    pub fn of(doc: &Doc, name: &str, a: &Armature) -> Result<AssetKind> {
        if let Some(k) = doc.object(name)?.props.get("asset_kind").and_then(|v| v.as_str()) { return AssetKind::named(k) }
        let has = |w: &[&str]| a.bones.keys().any(|b| { let b = b.to_lowercase(); w.iter().any(|w| b.starts_with(w)) });
        let all = |w: &[&str]| w.iter().all(|w| has(&[*w]));
        Ok(if has(&["wing"]) && !has(&["forearm", "hand"]) { AssetKind::Bird }
        else if super::beasts::four_legs(a) { AssetKind::Beast }
        else if !roles_of(a).is_empty() { AssetKind::Human }
        else if has(&["wheel"]) { AssetKind::Vehicle }
        else if has(&["lid", "door", "drawer", "hinge"]) { AssetKind::Openable }
        else if has(&["rotor", "propeller", "blade", "fan"]) { AssetKind::Machine }
        else if has(&["stem", "branch", "leaf", "trunk"]) && !all(&["head"]) { AssetKind::Plant }
        else { AssetKind::Other })
    }
}
