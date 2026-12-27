//! What FBX, USD and BVH have in common: a tree of nodes with matrices, meshes that hang on them,
//! joints that bend the meshes, and motion as matrices over time. [`Stage::build`] makes Genga
//! objects, armatures and actions of it.
//!
//! Every node `n` gets a constant matrix `own[n]` that takes Genga's axes for that object to the
//! node's axes in the file: object in Genga = `to_genga * node in the file * own`. That is how axes and
//! units change without leaving a rotation of 90 degrees or a scale of 0.01 on every object.

use crate::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

pub enum What {
    Group,
    Joint,
    /// index into [`Stage::shapes`]
    Mesh(usize),
    Camera(Camera),
    Light(Light),
}
pub struct Part {
    pub name: String,
    /// always an earlier node
    pub parent: Option<usize>,
    pub what: What,
    /// relative to the parent, as the file shows it
    pub local: Mat4,
    /// joints: place in the world at rest; `None` = where `local` puts it
    pub rest: Option<Mat4>,
    /// joints at the end of a chain: where the bone ends, in the joint's own space
    pub tip: Option<Vec3>,
    /// cameras and lights: the node looks along this rotation's -Z, with +Y up
    pub turn: Quat,
    pub hidden: bool,
    /// materials of this object where it differs from its mesh
    pub materials: Vec<Option<String>>,
    pub modifiers: Vec<Modifier>,
    pub props: serde_json::Map<String, Value>,
}
impl Part {
    pub fn new(name: impl Into<String>, parent: Option<usize>, what: What, local: Mat4) -> Part {
        Part { name: name.into(), parent, what, local, rest: None, tip: None, turn: Quat::IDENTITY, hidden: false, materials: vec![], modifiers: vec![], props: Default::default() }
    }
}
pub struct Shape {
    pub name: String,
    /// vertices in the space of the node; vertex group `i` belongs to joint `i` of the skin
    pub mesh: Mesh,
    pub skin: Option<Skin>,
    /// strength of shape keys as the file shows them
    pub values: IndexMap<String, f32>,
}
pub struct Skin {
    /// node of each joint, and what takes the mesh to the joint's space at bind time
    pub joints: Vec<(usize, Mat4)>,
}
pub struct Clip<'a> {
    pub name: String,
    /// seconds
    pub start: f32,
    pub end: f32,
    /// nodes that move
    pub nodes: Vec<usize>,
    /// local matrix of the n-th moving node at a time
    pub at: Box<dyn Fn(usize, f32) -> Mat4 + Sync + 'a>,
    /// shape, shape key, (seconds, 0..1)
    pub weights: Vec<(usize, String, Vec<(f32, f32)>)>,
}
pub struct Stage<'a> {
    pub nodes: Vec<Part>,
    pub shapes: Vec<Shape>,
    pub clips: Vec<Clip<'a>>,
    /// axes and units
    pub to_genga: Mat4,
    pub fps: f32,
    /// name for a skeleton that has none
    pub label: String,
    /// materials and pictures are in here already
    pub out: Imported,
}

struct Rig {
    object: String,
    /// the node that became the armature object
    node: Option<usize>,
    /// armature object at rest, in the world
    place: Mat4,
    joints: Vec<usize>,
}

/// Uniform scale of a matrix.
pub fn scale_of(m: &Mat4) -> f32 {
    Mat3::from_mat4(*m).determinant().abs().cbrt()
}
pub fn turn_of(m: &Mat4) -> Quat {
    let a = Mat3::from_mat4(*m);
    let y = a.y_axis.normalize_or(Vec3::Y);
    let x = (a.x_axis - y * a.x_axis.dot(y)).normalize_or(y.any_orthonormal_vector());
    let z = if a.determinant() < 0.0 { -x.cross(y) } else { x.cross(y) };
    // a mirrored matrix has no rotation; the closest one keeps x and y
    Quat::from_mat3(&Mat3::from_cols(x, y, if a.determinant() < 0.0 { -z } else { z })).normalize()
}
/// The same place and direction with one scale for all axes and no mirroring.
fn similar(m: Mat4) -> Mat4 {
    let s = scale_of(&m);
    if !(s.is_finite() && s > 1e-12 && m.is_finite()) {
        return Mat4::from_translation(m.w_axis.truncate().is_finite().then(|| m.w_axis.truncate()).unwrap_or(Vec3::ZERO));
    }
    Mat4::from_scale_rotation_translation(Vec3::splat(s), turn_of(&m), m.w_axis.truncate())
}
/// `m * v` for matrices that may be singular in damaged files.
fn inverse(m: &Mat4) -> Mat4 {
    let i = m.inverse();
    if i.is_finite() { i } else { Mat4::IDENTITY }
}

impl Stage<'_> {
    pub fn build(mut self) -> Imported {
        for n in &mut self.nodes {
            if !n.local.is_finite() {
                n.local = Mat4::IDENTITY;
            }
            n.rest = n.rest.filter(|m| m.is_finite() && scale_of(m) > 1e-12);
        }
        let world = self.worlds(&|n| self.nodes[n].local);
        let (groups, rig_of) = self.skeletons();
        let rest = self.rests(&world);
        let own_axes = self.keeps_own_axes(&world);

        // ---- the matrices between the file's axes and ours
        let n = self.nodes.len();
        let c = self.to_genga;
        let mut own = vec![Mat4::IDENTITY; n];
        for i in 0..n {
            own[i] = match self.nodes[i].what {
                What::Camera(_) | What::Light(_) => Mat4::from_quat(self.nodes[i].turn) * Mat4::from_scale(Vec3::splat(1.0 / scale_of(&(c * world[i])).max(1e-12))),
                _ if own_axes => Mat4::IDENTITY,
                _ => inverse(&c),
            };
        }
        let mut rigs: Vec<Rig> = vec![];
        for (joints, node) in groups {
            // the armature stands upright, unscaled, turned only around the vertical axis
            let place = node.map_or(Mat4::IDENTITY, |p| {
                let m = c * world[p];
                let q = turn_of(&m);
                let x = q * Vec3::X;
                let flat = vec2(x.x, x.y).length() > 0.9 && (q * Vec3::Y).z.abs() < 0.1;
                let yaw = if flat { x.y.atan2(x.x) } else { 0.0 };
                Mat4::from_rotation_translation(Quat::from_rotation_z(yaw), m.w_axis.truncate())
            });
            if let Some(p) = node {
                own[p] = inverse(&(c * world[p])) * place;
            }
            rigs.push(Rig { object: String::new(), node, place, joints });
        }
        // skinned meshes sit on their armature
        let mut carried: HashMap<usize, usize> = HashMap::new();
        for i in 0..n {
            if let What::Mesh(s) = self.nodes[i].what {
                let rig = self.shapes[s].skin.as_ref().and_then(|s| s.joints.iter().find_map(|j| rig_of[j.0]));
                if let Some(r) = rig {
                    own[i] = inverse(&(c * world[i])) * rigs[r].place;
                    carried.insert(i, r);
                }
            }
        }

        // ---- armatures
        let mut turn = vec![Mat4::IDENTITY; n];
        // the constant left side of every node's own matrix: `before * local * after`
        let mut before = vec![Mat4::IDENTITY; n];
        let mut bones: Vec<String> = vec![String::new(); n];
        let mut length = vec![0.0f32; n];
        for (k, r) in rigs.iter_mut().enumerate() {
            let place = inverse(&r.place) * c;
            let a = self.shape_bones(r, &place, &rest, &mut bones);
            let m: HashMap<usize, Mat4> = r.joints.iter().map(|j| (*j, a.bones[&bones[*j]].rest_matrix())).collect();
            for &j in &r.joints {
                turn[j] = inverse(&(place * rest[j])) * m[&j];
                length[j] = a.bones[&bones[j]].length();
                before[j] = match self.nodes[j].parent {
                    Some(p) if rig_of[p] == Some(k) => inverse(&(m[&p].inverse() * m[&j])) * inverse(&turn[p]),
                    Some(p) if r.node == Some(p) => inverse(&m[&j]) * inverse(&own[p]),
                    // nodes between a made-up armature and its first bone stand still
                    p => inverse(&m[&j]) * place * p.map_or(Mat4::IDENTITY, |p| world[p]),
                };
                own[j] = turn[j];
            }
            let label = r.node.map(|p| self.nodes[p].name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| if self.label.is_empty() { "Armature".into() } else { self.label.clone() });
            let data = self.out.doc.add_armature(&label, a);
            let mut o = Object::new(ObjectData::Armature(data));
            o.set_matrix_basis(&r.place);
            r.object = self.out.doc.add_object(&label, o);
        }

        // ---- objects
        let mut objects: Vec<Option<String>> = vec![None; n];
        for r in &rigs {
            if let Some(p) = r.node {
                objects[p] = Some(r.object.clone());
            }
        }
        let mut meshes: HashMap<(usize, bool), String> = HashMap::new();
        for i in 0..n {
            if rig_of[i].is_some() {
                continue;
            }
            let parent = self.nodes[i].parent;
            let mut o = match &objects[i] {
                Some(a) => (**self.out.doc.object(a).expect("just made")).clone(),
                None => Object::default(),
            };
            before[i] = match parent {
                None => c,
                Some(p) if rig_of[p].is_some() => Mat4::from_translation(Vec3::NEG_Y * length[p]) * inverse(&turn[p]),
                Some(p) => inverse(&own[p]),
            };
            if let Some(r) = carried.get(&i) {
                o.parent = Some(rigs[*r].object.clone());
            } else {
                if let Some(p) = parent {
                    o.parent = rig_of[p].map(|r| rigs[r].object.clone()).or(objects[p].clone());
                    o.parent_bone = rig_of[p].map(|_| bones[p].clone());
                }
                let m = before[i] * self.nodes[i].local * own[i];
                if m.is_finite() {
                    o.set_matrix_basis(&tidy(&m));
                }
            }
            let node = &mut self.nodes[i];
            (o.hide_viewport, o.hide_render) = (node.hidden, node.hidden);
            o.props = std::mem::take(&mut node.props);
            o.materials = std::mem::take(&mut node.materials);
            let more = std::mem::take(&mut node.modifiers);
            let name = if node.name.is_empty() { "Object".to_string() } else { node.name.clone() };
            match std::mem::replace(&mut node.what, What::Group) {
                What::Group | What::Joint => {
                    if objects[i].is_none() {
                        o.empty_display_size = 0.1;
                    }
                }
                What::Camera(c) => o.data = ObjectData::Camera(self.out.doc.add_camera(&name, c)),
                What::Light(l) => o.data = ObjectData::Light(self.out.doc.add_light(&name, l)),
                What::Mesh(s) => {
                    let rig = carried.get(&i).map(|r| &rigs[*r]);
                    let data = match meshes.get(&(s, own_axes)).filter(|_| rig.is_none()) {
                        Some(m) => m.clone(),
                        None => {
                            let shape = &self.shapes[s];
                            let mut mesh = shape.mesh.clone();
                            match (&shape.skin, rig) {
                                (Some(skin), Some(r)) => bake_skin(&mut mesh, skin, &(inverse(&r.place) * c), &rest, &|j| rig_of[j].map(|_| bones[j].clone())),
                                _ => move_mesh(&mut mesh, &Affine3A::from_mat4(inverse(&own[i]))),
                            }
                            let label = if shape.name.is_empty() { &name } else { &shape.name };
                            let m = self.out.doc.add_mesh(label, mesh);
                            if rig.is_none() {
                                meshes.insert((s, own_axes), m.clone());
                            }
                            m
                        }
                    };
                    o.data = ObjectData::Mesh(data);
                    o.shape_keys = self.shapes[s].values.clone();
                    if let Some(r) = rig {
                        o.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some(r.object.clone()), use_vertex_groups: true, use_deform_preserve_volume: false }));
                    }
                    self.nodes[i].what = What::Mesh(s);
                }
            }
            o.modifiers.extend(more);
            match &objects[i] {
                Some(a) => *self.out.doc.object_mut(a).expect("just made") = o,
                None => objects[i] = Some(self.out.doc.add_object(&name, o)),
            }
        }

        // ---- the pose that the file shows
        for (k, r) in rigs.iter().enumerate() {
            let mut pose = Pose::default();
            for &j in r.joints.iter().filter(|j| rig_of[**j] == Some(k)) {
                let (t, q, s) = channels(&(before[j] * self.nodes[j].local * own[j]));
                let q = if q.w < 0.0 { -q } else { q };
                if t.length() > 2e-4 * length[j].max(0.01) || q.angle_between(Quat::IDENTITY) > 1e-3 || !s.abs_diff_eq(Vec3::ONE, 1e-3) {
                    pose.bones.insert(bones[j].clone(), PoseBone { location: t, rotation_quaternion: q, scale: s, ..Default::default() });
                }
            }
            self.out.doc.object_mut(&r.object).expect("just made").pose = pose;
        }

        let carrier = |i: usize| match rig_of[i] {
            Some(r) => Some((rigs[r].object.clone(), format!("pose.bones[\"{}\"].", bones[i]))),
            None if carried.contains_key(&i) => None,
            None => Some((objects[i].clone()?, String::new())),
        };
        self.motion(&before, &own, &objects, &carrier);
        self.out
    }

    fn worlds(&self, local: &dyn Fn(usize) -> Mat4) -> Vec<Mat4> {
        let mut w: Vec<Mat4> = Vec::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            w.push(n.parent.map_or(Mat4::IDENTITY, |p| w[p]) * local(i));
        }
        w
    }

    /// Joints that belong together, with the node that becomes their armature; and the armature of
    /// each joint.
    fn skeletons(&mut self) -> (Vec<(Vec<usize>, Option<usize>)>, Vec<Option<usize>>) {
        let n = self.nodes.len();
        let mut joint: Vec<bool> = self.nodes.iter().map(|n| matches!(n.what, What::Joint)).collect();
        for s in self.shapes.iter().filter_map(|s| s.skin.as_ref()) {
            s.joints.iter().for_each(|j| joint[j.0] = joint[j.0] || matches!(self.nodes[j.0].what, What::Group));
        }
        // groups between two joints
        for i in 0..n {
            if joint[i] {
                let up: Vec<usize> = std::iter::successors(self.nodes[i].parent, |p| self.nodes[*p].parent).collect();
                if let Some(k) = up.iter().position(|p| joint[*p]) {
                    if up[..k].iter().all(|p| matches!(self.nodes[*p].what, What::Group)) {
                        up[..k].iter().for_each(|p| joint[*p] = true);
                    }
                }
            }
        }
        let mut top = vec![usize::MAX; n];
        for i in 0..n {
            if joint[i] {
                top[i] = self.nodes[i].parent.filter(|p| joint[*p]).map_or(i, |p| top[p]);
            }
        }
        let tops: IndexSet<usize> = top.iter().copied().filter(|t| *t != usize::MAX).collect();
        // join what one mesh or one group holds together
        let mut home: HashMap<usize, usize> = tops.iter().map(|t| (*t, *t)).collect();
        fn root(h: &HashMap<usize, usize>, mut t: usize) -> usize {
            while h[&t] != t {
                t = h[&t];
            }
            t
        }
        let mut join = |a: usize, b: usize| {
            let (a, b) = (root(&home, a), root(&home, b));
            home.insert(a.max(b), a.min(b));
        };
        for s in self.shapes.iter().filter_map(|s| s.skin.as_ref()) {
            let t: Vec<usize> = s.joints.iter().map(|j| top[j.0]).filter(|t| *t != usize::MAX).collect();
            t.iter().skip(1).for_each(|x| join(t[0], *x));
        }
        let mut under: HashMap<usize, usize> = HashMap::new();
        for t in &tops {
            if let Some(p) = self.nodes[*t].parent {
                join(*under.entry(p).or_insert(*t), *t);
            }
        }
        // single loose joints go with the first skeleton
        let size = |t: usize| top.iter().filter(|x| **x == t).count();
        let small: Vec<usize> = tops.iter().copied().filter(|t| self.nodes[*t].parent.is_none() && size(*t) < 3).collect();
        if let Some(big) = tops.iter().copied().find(|t| !small.contains(t)).or(small.first().copied()) {
            small.into_iter().for_each(|t| join(big, t));
        }
        let mut groups: IndexMap<usize, Vec<usize>> = IndexMap::new();
        for i in 0..n {
            if top[i] != usize::MAX {
                groups.entry(root(&home, top[i])).or_default().push(i);
            }
        }
        let mut rig_of = vec![None; n];
        let mut out = vec![];
        for (k, joints) in groups.into_values().enumerate() {
            let mut parents = joints.iter().filter(|j| top[**j] == **j).map(|j| self.nodes[*j].parent);
            let first = parents.next().flatten();
            let node = first.filter(|p| matches!(self.nodes[*p].what, What::Group) && parents.all(|q| q == Some(*p)));
            joints.iter().for_each(|j| {
                rig_of[*j] = Some(k);
                self.nodes[*j].what = What::Joint;
            });
            out.push((joints, node));
        }
        (out, rig_of)
    }

    /// Joints at rest in the file's world.
    fn rests(&self, world: &[Mat4]) -> Vec<Mat4> {
        let mut rest = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut known = vec![false; rest.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            let above = n.parent.filter(|p| known[*p]).map(|p| rest[p] * n.local);
            known[i] = n.rest.is_some() || above.is_some();
            rest[i] = n.rest.or(above).unwrap_or(world[i]);
        }
        // joints above the first one with a known rest pose
        for i in (0..rest.len()).rev() {
            if let (true, Some(p)) = (known[i], self.nodes[i].parent) {
                if !known[p] && matches!(self.nodes[p].what, What::Joint) {
                    rest[p] = rest[i] * inverse(&self.nodes[i].local);
                    known[p] = true;
                }
            }
        }
        rest.into_iter().map(similar).collect()
    }

    /// Files from Z-up programs turn and scale each object to make up for the file's axes and
    /// units. Then the objects are clean in their own axes, not in the file's.
    fn keeps_own_axes(&self, world: &[Mat4]) -> bool {
        let odd = |m: &Mat4| {
            let quarter = |d: f32| (d.abs() - 1.0).abs() < 1e-3;
            let q = turn_of(m);
            (scale_of(m).ln().abs() > 0.05) as i32 + (quarter((q * Vec3::Y).z) || quarter((q * Vec3::Z).y)) as i32
        };
        let back = inverse(&self.to_genga);
        let (mut with, mut without) = (0, 0);
        for (i, n) in self.nodes.iter().enumerate().filter(|(_, n)| matches!(n.what, What::Mesh(_) | What::Group)) {
            if n.parent.is_none() {
                with += odd(&(self.to_genga * world[i] * back));
                without += odd(&(self.to_genga * world[i]));
            }
        }
        without < with
    }

    /// Give every joint a direction, a length and a roll.
    fn shape_bones(&self, r: &Rig, place: &Mat4, rest: &[Mat4], names: &mut [String]) -> Armature {
        let inside: HashSet<usize> = r.joints.iter().copied().collect();
        let head = |j: usize| place.transform_point3(rest[j].w_axis.truncate());
        let turned = |j: usize| turn_of(&(*place * rest[j]));
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        for &j in &r.joints {
            if let Some(p) = self.nodes[j].parent.filter(|p| inside.contains(p)) {
                children.entry(p).or_default().push(j);
            }
        }
        let kids_of = |j: usize| children.get(&j).map_or(&[][..], |c| c);
        let size = Aabb::from_points(&r.joints.iter().map(|j| head(*j)).collect::<Vec<_>>()).size().length().max(1e-4);
        let near = size * 1e-4;
        let mut below: HashMap<usize, usize> = HashMap::new();
        for j in r.joints.iter().rev() {
            below.insert(*j, 1 + kids_of(*j).iter().map(|k| below[k]).sum::<usize>());
        }
        let labels: Vec<&str> = r.joints.iter().map(|j| &*self.nodes[*j].name).collect();
        let index: HashMap<usize, usize> = r.joints.iter().enumerate().map(|(i, j)| (*j, i)).collect();
        let human = human::guess(&labels, |i| self.nodes[r.joints[i]].parent.and_then(|p| index.get(&p).copied()));
        let part: HashMap<usize, &str> = human.iter().map(|(b, i)| (r.joints[*i], &**b)).collect();
        // do the joints already point along their bones?
        let (mut along, mut total) = (0, 0);
        for &j in &r.joints {
            for k in kids_of(j) {
                let d = head(*k) - head(j);
                if d.length() > near {
                    total += 1;
                    along += (d.normalize().dot(turned(j) * Vec3::Y) > 0.98) as usize;
                }
            }
        }
        let keep = total > 0 && along * 10 >= total * 7;

        let mut a = Armature::default();
        for &j in &r.joints {
            let at = head(j);
            let parent = self.nodes[j].parent.filter(|p| inside.contains(p));
            let far: Vec<usize> = kids_of(j).iter().copied().filter(|k| (head(*k) - at).length() > near).collect();
            let next = part.get(&j).and_then(|p| human::next_bone(p)).and_then(|want| {
                let goal = want.iter().find_map(|w| human.get(w)).map(|i| r.joints[*i])?;
                std::iter::successors(Some(goal), |g| self.nodes[*g].parent).find(|g| far.contains(g))
            });
            let most: usize = far.iter().map(|k| below[k]).sum();
            let main = next.or(match far.len() {
                0 => None,
                1 => Some(far[0]),
                _ => far.iter().copied().find(|k| below[k] * 2 > most),
            });
            let toward = match (main, self.nodes[j].tip) {
                (Some(m), _) => Some(head(m) - at),
                (None, _) if !far.is_empty() => Some(far.iter().map(|k| head(*k) - at).sum::<Vec3>() / far.len() as f32),
                (None, Some(t)) => Some((*place * rest[j]).transform_vector3(t)),
                _ => None,
            }.filter(|v| v.length() > near);
            let up = parent.map(|p| &a.bones[&names[p]]);
            let (parent_length, parent_way) = up.map_or((size * 0.1, None), |b| (b.length(), Some((b.tail - b.head).normalize_or(Vec3::Z))));
            let mut b = Bone { head: at, parent: parent.map(|p| names[p].clone()), ..Default::default() };
            if keep {
                let y = turned(j) * Vec3::Y;
                let long = toward.map(|t| if t.normalize().dot(y) > 0.9 { t.dot(y) } else { t.length() * 0.8 }).unwrap_or(parent_length * 0.7);
                b.tail = at + y * long.clamp(near.max(1e-4), size.max(1e-3));
                b.roll = b.roll_for_z(turned(j) * Vec3::Z);
            } else {
                let what = part.get(&j).copied().unwrap_or("");
                let (dir, long) = match (what, toward) {
                    ("head", t) => (t.map_or(Vec3::Z, |t| t.normalize()), t.map_or(size * 0.1, |t| t.length()).clamp(size * 0.06, size * 0.15)),
                    (w, None) if w.ends_with("Toes") => (Vec3::NEG_Y, size * 0.03),
                    (w, None) if w.ends_with("Foot") => (vec3(0.0, -0.8, -0.6), size * 0.06),
                    (_, Some(t)) => (t.normalize(), t.length()),
                    _ => (parent_way.unwrap_or(turned(j) * Vec3::Y), parent_length * 0.7),
                };
                let dir = dir.normalize_or(Vec3::Z);
                b.tail = at + dir * long.max(near.max(1e-4));
                // X stays the axis that things bend around: forward for legs and spine, up is up for arms
                let z = if dir.x.abs() < 0.7 { (Vec3::X - dir * dir.x).normalize().cross(dir) } else { Vec3::Z };
                b.roll = b.roll_for_z(z);
            }
            let plain = if self.nodes[j].name.is_empty() { "Bone" } else { &self.nodes[j].name };
            names[j] = unique_name(plain, |x| a.bones.contains_key(x));
            a.bones.insert(names[j].clone(), b);
        }
        // bones that carry no mesh, when there is a mesh, are only helpers
        let used: HashSet<usize> = self.shapes.iter().filter_map(|s| s.skin.as_ref()).flat_map(|s| s.joints.iter().map(|j| j.0)).collect();
        if r.joints.iter().any(|j| used.contains(j)) {
            r.joints.iter().for_each(|j| a.bones[&names[*j]].use_deform = used.contains(j));
        }
        human::name_bones(&mut a);
        a
    }

    /// Every clip becomes a muted NLA track with the clip's name on each object it moves; the first
    /// one that moves an object also plays there.
    fn motion(&mut self, before: &[Mat4], own: &[Mat4], objects: &[Option<String>], carrier: &dyn Fn(usize) -> Option<(String, String)>) {
        let fps = self.fps;
        let mut names: IndexSet<String> = IndexSet::new();
        let mut busy: HashSet<String> = HashSet::new();
        let mut last = 1.0f32;
        let mut long = false;
        for clip in std::mem::take(&mut self.clips) {
            let seconds = clip.end - clip.start;
            if !(seconds.is_finite() && seconds >= 0.0) {
                continue;
            }
            const MOST: f32 = 200_000.0;
            long |= seconds * fps > MOST;
            let end = 1.0 + (seconds * fps - 1e-2).ceil().clamp(0.0, MOST);
            let frames: Vec<f32> = (1..=end as usize).map(|f| f as f32).collect();
            let time = |f: f32| (clip.start + (f - 1.0) / fps).min(clip.end);
            let moves: Vec<(usize, String, String)> = clip.nodes.iter().enumerate().filter_map(|(k, n)| carrier(*n).map(|(o, p)| (k, o, p))).collect();
            let curves: Vec<Vec<FCurve>> = moves.par_iter().map(|(k, _, prefix)| {
                let n = clip.nodes[*k];
                let still = channels(&(before[n] * self.nodes[n].local * own[n]));
                let samples: Vec<_> = frames.iter().map(|f| channels(&(before[n] * (clip.at)(*k, time(*f)) * own[n]))).collect();
                transform_curves(prefix, &frames, &samples, &still)
            }).collect();
            let mut tracks: IndexMap<String, Vec<FCurve>> = IndexMap::new();
            for ((_, object, _), c) in moves.into_iter().zip(curves) {
                if !c.is_empty() {
                    tracks.entry(object).or_default().extend(c);
                }
            }
            for (n, key, values) in &clip.weights {
                let shown: Vec<&String> = self.nodes.iter().zip(objects).filter(|(p, _)| matches!(p.what, What::Mesh(s) if s == *n)).filter_map(|(_, o)| o.as_ref()).collect();
                let mut c = FCurve::new(format!("shape_keys[\"{key}\"]"), 0);
                for (t, v) in values.iter().filter(|(t, v)| t.is_finite() && v.is_finite()) {
                    c.insert(1.0 + (t - clip.start) * fps, *v, Interpolation::Linear);
                }
                if c.keyframes.windows(2).all(|w| w[0].value == w[1].value) {
                    c.keyframes.truncate(1);
                }
                c.update_handles();
                if !c.keyframes.is_empty() {
                    for object in shown {
                        tracks.entry(object.clone()).or_default().push(c.clone());
                    }
                }
            }
            if tracks.is_empty() {
                continue;
            }
            let name = unique_name(if clip.name.is_empty() { "Animation" } else { &clip.name }, |n| names.contains(n));
            names.insert(name.clone());
            let first = tracks.keys().position(|o| matches!(self.out.doc.objects[o].data, ObjectData::Armature(_))).unwrap_or(0);
            let plays = tracks.keys().all(|t| !busy.contains(t));
            for (k, (object, fcurves)) in tracks.into_iter().enumerate() {
                let label = if k == first { name.clone() } else { format!("{name}.{object}") };
                let action = self.out.doc.add_action(&label, Action { fcurves });
                let turns = self.out.doc.actions[&action].fcurves.iter().any(|c| c.data_path == "rotation_quaternion");
                let o = self.out.doc.object_mut(&object).expect("just made");
                if turns && o.rotation_mode != RotationMode::Quaternion {
                    o.rotation_mode = RotationMode::Quaternion;
                    o.rotation_quaternion = euler_to_quat(o.rotation_euler, RotationMode::Xyz);
                }
                if plays {
                    o.animation.action = Some(action.clone());
                    busy.insert(object.clone());
                }
                let end = end.max(2.0);
                o.animation.nla_tracks.push(NlaTrack {
                    name: name.clone(),
                    mute: true,
                    strips: vec![NlaStrip { name: name.clone(), action, frame_start: 1.0, frame_end: end, action_frame_start: 1.0, action_frame_end: end, ..Default::default() }],
                });
                last = last.max(end);
            }
        }
        if long {
            self.out.warnings.push("the motion is very long; only the first 200000 frames were read".into());
        }
        if !names.is_empty() {
            self.out.info.insert("animations".into(), json!(names));
        }
        let s = self.out.doc.scene_mut();
        s.fps = fps;
        if last > 1.0 {
            (s.frame_start, s.frame_end) = (1, last as i32);
        }
    }
}

/// Matrices of files are full of 0.9999999 and -4e-8.
fn tidy(m: &Mat4) -> Mat4 {
    let size = m.w_axis.truncate().abs().max_element().max(1.0);
    let near = |v: f32, step: f32| if (v - (v / step).round() * step).abs() < step * 0.02 { (v / step).round() * step } else { v };
    let mut a = m.to_cols_array();
    for (i, v) in a.iter_mut().enumerate() {
        let eps = if i < 12 { 1e-6 } else { 1e-6 * size };
        if v.abs() < eps {
            *v = 0.0;
        } else if i < 12 && (v.abs() - 1.0).abs() < 2e-6 {
            *v = v.signum();
        } else if i >= 12 {
            *v = near(*v, 1e-5 * size);
        }
    }
    Mat4::from_cols_array(&a)
}

type Trs = (Vec3, Quat, Vec3);
fn channels(m: &Mat4) -> Trs {
    if !m.is_finite() || Mat3::from_mat4(*m).determinant().abs() < 1e-30 {
        return (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    }
    decompose(m)
}
/// Curves for location, rotation and scale; what never changes from `still` gets none.
pub fn transform_curves(prefix: &str, frames: &[f32], samples: &[Trs], still: &Trs) -> Vec<FCurve> {
    let mut out = vec![];
    let size = samples.iter().map(|s| s.0.abs().max_element()).fold(0.0, f32::max);
    let place: Vec<[f32; 3]> = samples.iter().map(|s| s.0.to_array()).collect();
    out.extend(curves(&format!("{prefix}location"), frames, &place, &still.0.to_array(), (size * 1e-5).max(2e-6)));
    let mut last = still.1;
    let turn: Vec<[f32; 4]> = samples.iter().map(|s| {
        let q = if last.dot(s.1) < 0.0 { -s.1 } else { s.1 };
        last = q;
        [q.w, q.x, q.y, q.z]
    }).collect();
    let q = still.1;
    out.extend(curves(&format!("{prefix}rotation_quaternion"), frames, &turn, &[q.w, q.x, q.y, q.z], 1e-5));
    let size: Vec<[f32; 3]> = samples.iter().map(|s| s.2.to_array()).collect();
    out.extend(curves(&format!("{prefix}scale"), frames, &size, &still.2.to_array(), 1e-4));
    out
}
/// Linear keys at the frames that are needed to stay within `tolerance`.
fn curves<const N: usize>(path: &str, frames: &[f32], v: &[[f32; N]], still: &[f32; N], tolerance: f32) -> Vec<FCurve> {
    let same = |a: &[f32; N], b: &[f32; N]| (0..N).all(|k| (a[k] - b[k]).abs() <= tolerance);
    if v.iter().all(|x| same(x, still)) {
        return vec![];
    }
    let mut keep = vec![0usize];
    if !v.iter().all(|x| same(x, &v[0])) {
        // the longest straight stretch from each key; limited so that long clips stay fast
        let mut from = 0;
        while from + 1 < v.len() {
            let mut to = from + 1;
            while to + 1 < v.len() && to + 1 - from <= 64 {
                let far = to + 1;
                let straight = (from + 1..far).all(|i| {
                    let u = (frames[i] - frames[from]) / (frames[far] - frames[from]);
                    (0..N).all(|k| (v[from][k] + (v[far][k] - v[from][k]) * u - v[i][k]).abs() <= tolerance)
                });
                if !straight {
                    break;
                }
                to = far;
            }
            keep.push(to);
            from = to;
        }
    }
    (0..N).map(|k| {
        let mut c = FCurve::new(path, k as u32);
        c.keyframes = keep.iter().map(|i| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(frames[*i], v[*i][k]) }).collect();
        c.update_handles();
        c
    }).collect()
}

/// Move everything that has a place or a direction.
pub fn move_mesh(m: &mut Mesh, t: &Affine3A) {
    if *t == Affine3A::IDENTITY {
        return;
    }
    for k in &mut m.shape_keys {
        k.positions.make_mut().par_iter_mut().with_min_len(4096).for_each(|p| *p = t.transform_point3(*p));
    }
    transform_mesh(m, t);
}
/// Put a mesh into the space of its armature, as it is when all bones are at rest.
fn bake_skin(m: &mut Mesh, skin: &Skin, place: &Mat4, rest: &[Mat4], bone: &dyn Fn(usize) -> Option<String>) {
    let own: Vec<Mat4> = skin.joints.iter().map(|(j, bind)| *place * rest[*j] * *bind).collect();
    let same = own.windows(2).all(|w| {
        let d = w[0] - w[1];
        let size = w[0].to_cols_array().iter().fold(1e-6f32, |a, v| a.max(v.abs()));
        d.to_cols_array().iter().all(|v| v.abs() < size * 1e-4)
    });
    if same || m.deform.is_empty() {
        move_mesh(m, &Affine3A::from_mat4(own.first().copied().unwrap_or(*place)));
    } else {
        // the skins of one skeleton were bound in different poses: every vertex goes its own way
        let main = Affine3A::from_mat4(own[0]);
        let ways: Vec<Affine3A> = (0..m.vert_count()).into_par_iter().with_min_len(1024).map(|v| {
            let mut sum = Mat4::ZERO;
            let mut total = 0.0;
            for w in m.deform.of(v).iter().filter(|w| (w.group as usize) < own.len()) {
                sum += own[w.group as usize] * w.weight;
                total += w.weight;
            }
            if total > 1e-6 { Affine3A::from_mat4(sum * (1.0 / total)) } else { main }
        }).collect();
        m.touch();
        m.positions.make_mut().iter_mut().zip(&ways).for_each(|(p, t)| *p = t.transform_point3(*p));
        for k in &mut m.shape_keys {
            k.positions.make_mut().iter_mut().zip(&ways).for_each(|(p, t)| *p = t.transform_point3(*p));
        }
        if !m.corner_normals.is_empty() {
            let verts = m.corner_verts.clone();
            m.corner_normals.make_mut().iter_mut().zip(verts.iter()).for_each(|(n, v)| *n = Vec3::from(ways[*v as usize].matrix3.inverse().transpose() * Vec3A::from(*n)).normalize_or(Vec3::Z));
        }
        if main.matrix3.determinant() < 0.0 {
            flip_faces(m);
        }
    }
    for (g, (j, _)) in m.vertex_groups.iter_mut().zip(&skin.joints) {
        if let Some(b) = bone(*j) {
            *g = b;
        }
    }
}
