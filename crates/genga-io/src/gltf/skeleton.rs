//! Skins and node trees as armatures.
//!
//! A joint is a matrix; a bone has a direction, a length and no scale. For each bone we keep the
//! joint's matrix at rest (`rest`, in the armature node's space of the file) and `turn`, which takes
//! the bone's own axes to the joint's: posed bone = file-to-Genga * posed joint * turn.

use super::{mesh::Bake, *};

pub struct Skeleton {
    /// the armature object and its data
    pub object: String,
    pub data: String,
    /// the node that became the armature object, if one did
    pub node: Option<usize>,
    /// where a made-up armature object hangs
    under: Option<usize>,
    /// armature object at rest, file space
    world: Mat4,
    /// node -> bone, parents first
    pub bones: IndexMap<usize, BoneInfo>,
    pub skins: Vec<usize>,
}
pub struct BoneInfo {
    pub name: String,
    pub length: f32,
    pub turn: Mat4,
    /// the joint at rest, relative to the armature
    pub rest: Mat4,
    /// file transform of the node -> bone's own location, rotation, scale
    pub map: ChannelMap,
}

/// How a node's translation, rotation and scale become those of a Genga object or bone.
#[derive(Clone, Copy)]
pub struct ChannelMap {
    pub linear: Mat3,
    pub offset: Vec3,
    pub left: Quat,
    pub right: Quat,
    pub scale: Mat3,
}
impl ChannelMap {
    pub fn location(&self, t: Vec3) -> Vec3 {
        self.linear * t + self.offset
    }
    pub fn rotation(&self, r: Quat) -> Quat {
        self.left * r * self.right
    }
    pub fn scaling(&self, s: Vec3) -> Vec3 {
        self.scale * s
    }
}

/// The closest matrix with one scale for all axes and no mirroring.
fn similar(m: Mat4) -> Option<Mat4> {
    let a = Mat3::from_mat4(m);
    let s = a.determinant().abs().cbrt();
    if !(s.is_finite() && s > 1e-9 && m.w_axis.is_finite()) {
        return None;
    }
    let cols = Mat3::from_cols(a.x_axis.try_normalize()?, a.y_axis.try_normalize()?, a.z_axis.try_normalize()?);
    let cols = if cols.determinant() < 0.0 { Mat3::from_cols(-cols.x_axis, cols.y_axis, cols.z_axis) } else { cols };
    // straighten what is sheared
    let y = cols.y_axis;
    let x = (cols.x_axis - y * cols.x_axis.dot(y)).try_normalize()?;
    let q = Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize();
    Some(Mat4::from_scale_rotation_translation(Vec3::splat(s), q, m.w_axis.truncate()))
}
fn scale_of(m: &Mat4) -> f32 {
    Mat3::from_mat4(*m).determinant().abs().cbrt()
}
pub fn turn_of(m: &Mat4) -> Quat {
    Quat::from_mat3(&(Mat3::from_mat4(*m) * (1.0 / scale_of(m).max(1e-20)))).normalize()
}

impl Import<'_> {
    pub fn bone(&self, n: usize) -> Option<(usize, &BoneInfo)> {
        let k = self.nodes.get(n)?.skeleton?;
        Some((k, self.skeletons.get(k)?.bones.get(&n)?))
    }
    fn up(&self, n: Option<usize>) -> Option<usize> {
        self.nodes[n?].parent
    }
    fn path_up(&self, n: usize) -> Vec<usize> {
        std::iter::successors(Some(n), |n| self.nodes[*n].parent).collect()
    }

    pub fn build_skeletons(&mut self) {
        let j = &self.f.json;
        let skins = list(&j["skins"]);
        let joints_of = |s: usize| list(&skins[s]["joints"]).iter().map(|v| index(v).filter(|n| self.nodes.get(*n).is_some_and(|n| n.used))).collect::<Vec<_>>();
        let mut used: IndexSet<usize> = self.order.iter().filter_map(|n| self.nodes[*n].skin).collect();
        if used.is_empty() || self.vrm.is_some() {
            used.extend(0..skins.len());
        }
        // ---- which joints belong together
        let mut sets: Vec<(Vec<usize>, Vec<usize>)> = used.iter().map(|s| (joints_of(*s).into_iter().flatten().collect::<Vec<_>>(), vec![*s])).filter(|s| !s.0.is_empty()).collect();
        if let Some(v) = self.vrm {
            // everything the character needs is one skeleton
            let mut all: Vec<usize> = vrm::named_nodes(j, v).into_iter().filter(|n| self.nodes.get(*n).is_some_and(|n| n.used)).collect();
            all.extend(sets.iter().flat_map(|s| &s.0));
            sets = vec![(all, sets.iter().flat_map(|s| s.1.clone()).collect())];
        } else if sets.is_empty() {
            // motion files: a skeleton without a body
            let found = human::guess(&self.order.iter().map(|n| self.nodes[*n].name()).collect::<Vec<_>>(), |i| self.order.iter().position(|o| Some(*o) == self.nodes[self.order[i]].parent));
            if human::is_complete(&found) && found.values().all(|i| self.nodes[self.order[*i]].is_plain()) {
                sets = vec![(found.values().map(|i| self.order[*i]).collect(), vec![])];
            }
        }
        if sets.iter().all(|s| s.0.is_empty()) {
            return;
        }
        let mut group_of: HashMap<usize, usize> = HashMap::new();
        let mut parent: Vec<usize> = (0..sets.len()).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        for (k, (joints, _)) in sets.iter().enumerate() {
            for n in joints {
                if let Some(o) = group_of.insert(*n, k) {
                    let (a, b) = (root(&mut parent, o), root(&mut parent, k));
                    parent[a.max(b)] = a.min(b);
                }
            }
        }
        for n in group_of.keys().copied().collect::<Vec<_>>() {
            let mut up = self.nodes[n].parent;
            while let Some(u) = up {
                if let Some(o) = group_of.get(&u) {
                    let (a, b) = (root(&mut parent, *o), root(&mut parent, group_of[&n]));
                    parent[a.max(b)] = a.min(b);
                    break;
                }
                up = self.nodes[u].parent;
            }
        }
        let mut groups: IndexMap<usize, (Vec<usize>, Vec<usize>)> = IndexMap::new();
        for (k, (joints, skins)) in sets.into_iter().enumerate() {
            let g = groups.entry(root(&mut parent, k)).or_default();
            g.0.extend(joints);
            g.1.extend(skins);
        }

        // ---- where each skeleton starts
        let mut claimed: HashSet<usize> = HashSet::new();
        let mut plans = vec![];
        for (members, skins) in groups.into_values() {
            let members: IndexSet<usize> = members.into_iter().collect();
            let mut common = self.path_up(members[0]);
            for m in &members[1..] {
                let path: HashSet<usize> = self.path_up(*m).into_iter().collect();
                common.retain(|n| path.contains(n));
            }
            let top = common.first().copied();
            let candidate = match top {
                _ if self.vrm.is_some() => None,
                Some(t) if members.contains(&t) => self.nodes[t].parent,
                t => t,
            };
            let node = candidate.filter(|n| self.nodes[*n].is_plain() && !group_of.contains_key(n) && claimed.insert(*n));
            let under = if self.vrm.is_some() { None } else { node.or(match top {
                Some(t) if members.contains(&t) => self.nodes[t].parent,
                t => t,
            }) };
            plans.push((members, skins, node, under));
        }
        for (members, skins, node, under) in plans {
            let k = self.skeletons.len();
            let stop = under;
            // the members, everything between them and the armature, and plain nodes that hang on them
            let mut bones: HashSet<usize> = HashSet::new();
            for m in &members {
                for n in self.path_up(*m).into_iter().take_while(|n| Some(*n) != stop) {
                    // a character's own root nodes stay out of the skeleton
                    if self.vrm.is_some() && !members.contains(&n) && !members.iter().any(|m| self.path_up(n)[1..].contains(m)) {
                        break;
                    }
                    if !bones.insert(n) {
                        break;
                    }
                }
            }
            for i in 0..self.order.len() {
                let n = self.order[i];
                if self.nodes[n].is_plain() && !group_of.contains_key(&n) && !claimed.contains(&n) && self.nodes[n].parent.is_some_and(|p| bones.contains(&p)) {
                    bones.insert(n);
                }
            }
            let order: Vec<usize> = self.order.iter().copied().filter(|n| bones.contains(n)).collect();
            for n in &order {
                self.nodes[*n].skeleton = Some(k);
            }
            let world = under.map_or(Mat4::IDENTITY, |n| self.nodes[n].world);
            let label = if self.vrm.is_some() { vrm::title(j).unwrap_or_else(|| stem(&self.f.path)) } else { [node.map_or("", |n| self.nodes[n].name()), skins.first().map_or("", |s| str_of(&j["skins"][*s]["name"]))].into_iter().find(|n| !n.is_empty()).map_or("Armature".into(), clean_name) };
            let mut s = Skeleton { object: label, data: String::new(), node, under, world, bones: IndexMap::new(), skins };
            let rest = self.rest_pose(&s, &order, &bones);
            self.shape_bones(&mut s, &order, rest, &members);
            if node.is_none() {
                // the object has to exist before its children do
                let mut o = Object::new(ObjectData::Armature(s.data.clone()));
                o.empty_display_size = 0.2 * self.scale;
                s.object = self.out.doc.add_object(&s.object, o);
            }
            self.skeletons.push(s);
        }
    }

    fn inverse_binds(&mut self, skin: usize) -> Vec<Option<Mat4>> {
        let j = &self.f.json["skins"][skin];
        let n = list(&j["joints"]).len();
        let read = index(&j["inverseBindMatrices"]).map(|i| self.f.floats::<16>(i, Mat4::IDENTITY.to_cols_array()));
        match read {
            Some(Ok(v)) => {
                let mut v: Vec<Option<Mat4>> = v.iter().map(|m| Some(Mat4::from_cols_array(m)).filter(|m| m.is_finite() && Mat3::from_mat4(*m).determinant().abs() > 1e-20)).collect();
                v.resize(n, None);
                v
            }
            Some(Err(e)) => {
                self.warn(format!("the rest pose of a skin cannot be read: {e}"));
                vec![None; n]
            }
            None => vec![None; n],
        }
    }

    /// Joint matrices at rest, relative to the armature.
    fn rest_pose(&mut self, s: &Skeleton, order: &[usize], inside: &HashSet<usize>) -> HashMap<usize, Mat4> {
        let home = s.world.inverse();
        let mut rest: HashMap<usize, Mat4> = HashMap::new();
        if self.vrm.is_none() {
            for &skin in &s.skins {
                let joints: Vec<Option<usize>> = list(&self.f.json["skins"][skin]["joints"]).iter().map(|v| index(v).filter(|n| inside.contains(n))).collect();
                let binds: Vec<(usize, Mat4)> = joints.iter().zip(self.inverse_binds(skin)).filter_map(|(n, m)| Some(((*n)?, m?.inverse()))).filter(|(_, m)| m.is_finite()).collect();
                if binds.is_empty() {
                    continue;
                }
                // The binds say how the joints lie to each other, not where the whole is. Take the
                // place that fits the nodes, or the skins already done, best.
                let target: Vec<Mat4> = binds.iter().map(|(n, _)| rest.get(n).copied().unwrap_or(home * self.nodes[*n].world)).collect();
                let known = binds.iter().position(|(n, _)| rest.contains_key(n));
                let mut candidates: Vec<(Mat4, f32)> = vec![];
                if let Some(k) = known {
                    candidates.push((target[k] * binds[k].1.inverse(), 1.0));
                } else {
                    let mesh = self.order.iter().find(|n| self.nodes[**n].skin == Some(skin)).map(|n| home * self.nodes[*n].world);
                    candidates.extend(mesh.into_iter().chain([Mat4::IDENTITY, home]).map(|m| (m, 0.7)));
                    let step = binds.len().div_ceil(64);
                    candidates.extend((0..binds.len()).step_by(step).map(|k| (target[k] * binds[k].1.inverse(), 1.0)));
                }
                let size = {
                    let b = Aabb::from_points(&target.iter().map(|m| m.w_axis.truncate()).collect::<Vec<_>>());
                    b.size().length().max(1e-6)
                };
                let score = |c: &Mat4| -> f32 {
                    binds.iter().zip(&target).map(|((_, b), t)| {
                        let m = *c * *b;
                        let (sm, st) = (scale_of(&m), scale_of(t));
                        let ratio = if sm > 0.0 && st > 0.0 { (sm / st).ln().abs() } else { 10.0 };
                        (m.w_axis - t.w_axis).length() / size + 0.2 * turn_of(&m).angle_between(turn_of(t)) + ratio
                    }).sum::<f32>()
                };
                let best = candidates.iter().filter_map(|(c, bias)| Some((similar(*c)?, *bias))).map(|(c, bias)| (score(&c) * bias, c)).filter(|(s, _)| s.is_finite()).min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, place)) = best else { continue };
                for (n, b) in binds {
                    if let (false, Some(m)) = (rest.contains_key(&n), similar(place * b)) {
                        rest.insert(n, m);
                    }
                }
            }
        }
        // the rest from the nodes: first downwards, then up for nodes above all joints
        for &n in order {
            if !rest.contains_key(&n) {
                if let Some(up) = self.nodes[n].parent.and_then(|p| rest.get(&p)).copied() {
                    if let Some(m) = similar(up * self.nodes[n].local()) {
                        rest.insert(n, m);
                    }
                }
            }
        }
        for &n in order.iter().rev() {
            if !rest.contains_key(&n) {
                let below = self.nodes[n].children.iter().find_map(|c| Some(*rest.get(c)? * self.nodes[*c].local().inverse()));
                let m = below.filter(|m| m.is_finite()).and_then(similar).or_else(|| similar(home * self.nodes[n].world)).unwrap_or(Mat4::IDENTITY);
                rest.insert(n, m);
            }
        }
        rest
    }

    /// Give every joint a direction, a length and a roll, and make the armature.
    fn shape_bones(&mut self, s: &mut Skeleton, order: &[usize], rest: HashMap<usize, Mat4>, members: &IndexSet<usize>) {
        let to_genga = self.axes.matrix();
        let head = |n: usize| to_genga.transform_point3(rest[&n].w_axis.truncate());
        let turned = |n: usize| self.axes.q * turn_of(&rest[&n]);
        let inside: HashSet<usize> = order.iter().copied().collect();
        let children = |n: usize| self.nodes[n].children.iter().copied().filter(|c| inside.contains(c)).collect::<Vec<_>>();
        let size = Aabb::from_points(&order.iter().map(|n| head(*n)).collect::<Vec<_>>()).size().length().max(1e-4);
        let near = size * 1e-4;
        let mut below: HashMap<usize, usize> = HashMap::new();
        for &n in order.iter().rev() {
            let c = children(n).iter().map(|c| below[c]).sum::<usize>() + members.contains(&n) as usize;
            below.insert(n, c);
        }
        // the standard human bones, to know where a bone with several children goes
        let human: HashMap<usize, String> = match self.vrm {
            Some(v) => vrm::human_nodes(&self.f.json, v).into_iter().map(|(b, n)| (n, b)).collect(),
            None => human::guess(&order.iter().map(|n| self.nodes[*n].name()).collect::<Vec<_>>(), |i| self.nodes[order[i]].parent.and_then(|p| order.iter().position(|o| *o == p))).into_iter().map(|(b, i)| (order[i], b)).collect(),
        };

        // ---- do the joints already point along their bones?
        let maker = str_of(&self.f.json["asset"]["generator"]);
        let (mut along, mut total) = (0, 0);
        for &n in order {
            for c in children(n) {
                let d = head(c) - head(n);
                if d.length() > near && members.contains(&c) {
                    total += 1;
                    along += (d.normalize().dot(turned(n) * Vec3::Y) > 0.98) as usize;
                }
            }
        }
        let keep = maker.contains("Khronos glTF Blender") || (maker.contains("Genga") && self.vrm.is_none()) || (total > 0 && along * 10 >= total * 7);

        // VRM constraints speak about the axes of nodes
        let constraint = |n: usize| self.nodes[n].j["extensions"]["VRMC_node_constraint"]["constraint"].as_object().and_then(|c| c.iter().next());
        let special = |n: usize| {
            let (what, c) = constraint(n)?;
            vrm::constraint_axis(what, c)
        };

        let mut names: IndexSet<String> = IndexSet::new();
        let mut a = Armature::default();
        for &n in order {
            let at = head(n);
            let parent = self.nodes[n].parent.filter(|p| inside.contains(p));
            let up = parent.map(|p| &s.bones[&p]);
            let kids: Vec<usize> = children(n).into_iter().filter(|c| (head(*c) - at).length() > near).collect();
            let real: Vec<usize> = kids.iter().copied().filter(|c| members.contains(c)).collect();
            let kids = if real.is_empty() { kids } else { real };
            let next = human.get(&n).and_then(|h| human::next_bone(h)).and_then(|want| kids.iter().copied().find(|k| {
                // the wanted bone itself, or the way to it
                want.iter().any(|w| human.iter().any(|(node, h)| h == w && self.path_up(*node).contains(k)))
            }));
            let most: usize = kids.iter().map(|k| below[k]).sum();
            let main = next.or(match kids.len() {
                0 => None,
                1 => Some(kids[0]),
                _ => kids.iter().copied().find(|k| below[k] * 2 > most),
            });
            let toward = match main {
                Some(m) => Some(head(m) - at),
                None if !kids.is_empty() => Some(kids.iter().map(|k| head(*k) - at).sum::<Vec3>() / kids.len() as f32).filter(|v| v.length() > near),
                None => None,
            };
            let parent_way = up.map(|_| head(n) - head(parent.unwrap())).filter(|v| v.length() > near);
            let parent_dir = parent.map(|p| {
                let b: &Bone = &a.bones[&s.bones[&p].name];
                (b.tail - b.head).normalize()
            });
            let parent_length = up.map_or(size * 0.1, |b| b.length);
            let mut b = Bone { head: at, parent: up.map(|b| b.name.clone()), use_deform: members.contains(&n), ..Default::default() };
            // the same bone of every character bends the same way, so that poses fit all of them
            let standard = self.vrm.is_some() && human.contains_key(&n);
            if keep && !standard {
                let y = turned(n) * Vec3::Y;
                let length = toward.map(|t| if t.normalize().dot(y) > 0.9 { t.dot(y) } else { t.length() * 0.8 }).unwrap_or(parent_length * 0.7);
                b.tail = at + y * length.clamp(near.max(1e-4), size.max(1e-3));
                b.roll = b.roll_for_z(turned(n) * Vec3::Z);
            } else {
                let what = human.get(&n).map_or("", |s| s);
                let (dir, length) = match (what, toward) {
                    ("head", _) => (Vec3::Z, toward.map_or(size * 0.1, |t| t.length()).clamp(size * 0.06, size * 0.15)),
                    (w, _) if w.ends_with("Eye") => (Vec3::NEG_Y, size * 0.02),
                    (w, None) if w.ends_with("Toes") => (Vec3::NEG_Y, size * 0.03),
                    (w, None) if w.ends_with("Foot") => (vec3(0.0, -0.8, -0.6), size * 0.06),
                    (_, Some(t)) => (t.normalize(), t.length()),
                    (_, None) => (parent_dir.or(parent_way.map(|w| w.normalize())).unwrap_or(turned(n) * Vec3::Y), parent_length * if what.contains("Distal") { 0.8 } else { 0.7 }),
                };
                let dir = dir.normalize();
                b.tail = at + dir * length.max(near.max(1e-4));
                // X stays the axis that things bend around: forward for legs and spine, and up is
                // up for arms
                let z = if dir.x.abs() < 0.7 { (Vec3::X - dir * dir.x).normalize().cross(dir) } else { Vec3::Z };
                b.roll = b.roll_for_z(z);
            }
            // an axis that a constraint uses has to be one of the bone's: take the axes of the node
            if let Some(v) = special(n) {
                let node = turned(n);
                if (b.rest_rotation().inverse() * node * v).abs().max_element() < 0.99996 {
                    let way = node.inverse() * (b.tail - b.head).normalize();
                    let k = (0..3).max_by(|x, y| way[*x].abs().total_cmp(&way[*y].abs())).unwrap();
                    b.tail = at + node * (Vec3::AXES[k] * way[k].signum()) * (b.tail - b.head).length();
                    b.roll = b.roll_for_z(node * if k == 2 { Vec3::Y } else { Vec3::Z });
                }
            }
            let name = unique_name(&if self.nodes[n].name().is_empty() { format!("Bone_{n}") } else { clean_name(self.nodes[n].name()) }, |x| names.contains(x));
            names.insert(name.clone());

            let info = self.info(s, &rest, n, parent, &name, &b);
            s.bones.insert(n, info);
            a.bones.insert(name, b);
        }
        // a copied turn is one in the axes of the nodes: where these differ in the rest pose, the bones
        // have to differ in the same way
        for &n in order {
            let Some(from) = constraint(n).filter(|(what, _)| *what == "rotation").and_then(|(_, c)| index(&c["source"])).filter(|f| s.bones.contains_key(f)) else { continue };
            let (me, source) = (&s.bones[&n], &s.bones[&from]);
            if turn_of(&me.rest).angle_between(turn_of(&source.rest)) < 1e-3 || turn_of(&me.turn).angle_between(turn_of(&source.turn)) < 1e-3 {
                continue;
            }
            let q = turned(n) * turn_of(&source.turn);
            let b = &mut a.bones[&me.name];
            b.tail = b.head + q * Vec3::Y * me.length;
            b.roll = b.roll_for_z(q * Vec3::Z);
            let info = self.info(s, &rest, n, self.nodes[n].parent.filter(|p| inside.contains(p)), &me.name.clone(), b);
            s.bones.insert(n, info);
        }
        s.data = self.out.doc.add_armature(&s.object, a);
    }

    /// How the channels of the node `n` move its bone.
    fn info(&self, s: &Skeleton, rest: &HashMap<usize, Mat4>, n: usize, parent: Option<usize>, name: &str, b: &Bone) -> BoneInfo {
        let turn = rest[&n].inverse() * self.axes.matrix().inverse() * b.rest_matrix();
        let above = match parent {
            Some(p) => rest[&p].inverse() * rest[&n],
            None => rest[&n],
        };
        // nodes between the armature and a first bone never move
        let still = match parent {
            Some(_) => Mat4::IDENTITY,
            None => s.world.inverse() * self.up(Some(n)).map_or(Mat4::IDENTITY, |p| self.nodes[p].world),
        };
        let x = turn.inverse() * above.inverse() * still;
        let (left, right) = (turn_of(&x), turn_of(&turn));
        let axes = Mat3::from_quat(right);
        let squared = Mat3::from_cols_array(&axes.to_cols_array().map(|v| v * v)).transpose();
        let map = ChannelMap { linear: Mat3::from_mat4(x), offset: x.w_axis.truncate(), left, right, scale: squared * (scale_of(&x) * scale_of(&turn)) };
        BoneInfo { name: name.into(), length: b.length(), turn, rest: rest[&n], map }
    }

    /// From the mesh's space in the file to the armature at rest, per joint of a skin.
    pub fn skin_bake(&mut self, skin: usize) -> Bake {
        let binds = self.inverse_binds(skin);
        let s = self.skeletons.iter().find(|k| k.skins.contains(&skin)).expect("asked only for skins in use");
        let c = self.axes.matrix();
        let mut fixed: Option<Affine3A> = None;
        let mut joints = vec![];
        let mut bones = vec![];
        for (j, bind) in list(&self.f.json["skins"][skin]["joints"]).iter().zip(&binds) {
            let bone = index(j).and_then(|n| s.bones.get(&n));
            let m = Affine3A::from_mat4(c * bone.map_or(Mat4::IDENTITY, |b| b.rest) * bind.unwrap_or(Mat4::IDENTITY));
            fixed = fixed.or(bone.map(|_| m));
            joints.push(bone.map(|_| m));
            let none = || if index(j).and_then(|n| self.nodes.get(n)).is_some_and(|n| n.is_still()) { "" } else { "missing bone" };
            bones.push(bone.map_or_else(|| none().into(), |b| b.name.clone()));
        }
        let fallback = fixed.unwrap_or(Affine3A::from_mat4(c));
        Bake::Skin { joints: joints.into_iter().map(|j| j.unwrap_or(fallback)).collect(), bones }
    }

    /// Parent of a made-up armature object, and the pose the file shows.
    pub fn finish_skeleton(&mut self, k: usize) {
        let s = &self.skeletons[k];
        let name = s.object.clone();
        if s.node.is_none() && s.under.is_some() {
            let mut o = (**self.out.doc.object(&name).expect("made before")).clone();
            let under = s.under.unwrap();
            if let Some((k, b)) = self.bone(under) {
                o.parent = Some(self.skeletons[k].object.clone());
                o.parent_bone = Some(b.name.clone());
                o.matrix_parent_inverse = Mat4::from_translation(Vec3::NEG_Y * b.length) * b.turn.inverse() * self.axes.matrix().inverse();
            } else if let Some(p) = &self.nodes[under].object {
                o.parent = Some(p.clone());
                o.matrix_parent_inverse = Mat4::from_quat(self.nodes[under].post.inverse());
            }
            *self.out.doc.object_mut(&name).unwrap() = o;
        }
        let mut pose = Pose::default();
        for (n, b) in &self.skeletons[k].bones {
            let node = &self.nodes[*n];
            let p = PoseBone { location: b.map.location(node.t), rotation_quaternion: b.map.rotation(node.r), scale: b.map.scaling(node.s), ..Default::default() };
            let q = if p.rotation_quaternion.w < 0.0 { -p.rotation_quaternion } else { p.rotation_quaternion };
            let still = p.location.abs().max_element() < 1e-4 * b.length.max(self.scale * 0.01) && q.angle_between(Quat::IDENTITY) < 2e-3 && p.scale.abs_diff_eq(Vec3::ONE, 1e-3);
            if !still && p.location.is_finite() && q.is_finite() && p.scale.is_finite() {
                pose.bones.insert(b.name.clone(), PoseBone { rotation_quaternion: q.normalize(), ..p });
            }
        }
        if let Ok(o) = self.out.doc.object_mut(&name) {
            o.pose = pose;
        }
    }

    /// Characters from other places (Mixamo, game rips, Blender rigs) get their human bones by name.
    pub fn guess_humanoids(&mut self) {
        for s in &self.skeletons {
            if let Ok(a) = self.out.doc.armature_mut(&s.data) {
                human::name_bones(a);
            }
        }
    }
}
