//! Shapes: triangles with everything on them, split where normals, UVs or colours differ; shape
//! keys; skins.

use super::{export::*, write::*, *};
use rayon::prelude::*;

/// What makes two objects show the same mesh of the file: the shape, the materials, and for skinned
/// ones the skeleton with the place in it.
pub type Key = (String, Vec<Option<String>>, Option<(String, [u32; 12])>);

/// A shape before it is written.
pub struct Shape {
    pub mesh: Arc<Mesh>,
    /// name of the datablock, for people
    pub name: String,
    /// what it is, for sharing
    pub id: String,
    /// name, positions relative to the mesh
    pub keys: Vec<(String, Vec<Vec3>)>,
}
/// Results of modifiers, for all objects at once.
#[derive(Default)]
pub struct Modified {
    ready: bool,
    shapes: HashMap<String, (Arc<Mesh>, Vec<(String, Vec<Vec3>)>)>,
}

fn on(m: &Modifier) -> bool {
    m.show_viewport
}
/// The armature that moves an object's vertices by their weights.
pub fn skeleton_of(doc: &Doc, object: &str) -> Option<String> {
    let o = doc.objects.get(object)?;
    let m = doc.mesh_of(object).ok()?;
    o.modifiers.iter().filter(|m| on(m)).find_map(|x| {
        let ModifierKind::Armature { object: Some(a), use_vertex_groups: true, .. } = &x.kind else { return None };
        let ObjectData::Armature(data) = &doc.objects.get(a)?.data else { return None };
        let bones = &doc.armatures.get(data)?.bones;
        m.vertex_groups.iter().any(|g| bones.contains_key(g)).then(|| a.clone())
    })
}
/// Modifiers whose result has to be written: not the skeleton, and nothing that leaves the shape alone.
fn shaping(o: &Object) -> impl Iterator<Item = &Modifier> {
    o.modifiers.iter().filter(|m| on(m) && !matches!(m.kind, ModifierKind::Armature { object: Some(_), use_vertex_groups: true, .. } | ModifierKind::Collision { .. } | ModifierKind::Scatter { .. }))
}

pub struct Skin {
    joints: Vec<usize>,
    binds: Vec<Mat4>,
    /// for vertices that no bone moves
    rest: Option<usize>,
}

impl Export<'_> {
    /// Run the modifiers of everything that is written, without skeletons and with one shape key at a
    /// time, so that both survive.
    fn modify(&mut self, ev: &mut Evaluator) {
        if self.modified.ready {
            return;
        }
        self.modified.ready = true;
        let wanted: Vec<String> = self.names.iter().filter(|n| self.doc.mesh_of(n).is_ok() && shaping(&self.doc.objects[*n]).next().is_some()).cloned().collect();
        if wanted.is_empty() || !self.o.apply_modifiers {
            return;
        }
        let mut d = self.still.clone();
        for (n, o) in &mut d.objects {
            // values as they are now, not as they are played
            let mut x = (*self.samples[n].object).clone();
            x.animation = AnimData::default();
            x.modifiers.retain(|m| !matches!(m.kind, ModifierKind::Armature { object: Some(_), use_vertex_groups: true, .. }));
            x.shape_keys.values_mut().for_each(|v| *v = 0.0);
            *o = Arc::new(x);
        }
        for a in d.armatures.values_mut().filter(|a| !a.expressions.is_empty()) {
            Arc::make_mut(a).expressions.clear();
        }
        let frame = d.scene.frame_current;
        let base = ev.eval(&d, frame, Quality::Viewport);
        for n in &wanted {
            if let Some(m) = base.objects.get(n).and_then(|e| e.mesh.clone()) {
                self.modified.shapes.insert(n.clone(), (m, vec![]));
            }
        }
        let keys = |n: &String| self.doc.mesh_of(n).map_or(0, |m| m.shape_keys.len());
        let most = wanted.iter().map(keys).max().unwrap_or(0);
        let mut lost: IndexSet<String> = IndexSet::new();
        for k in 1..most {
            let mut d = d.clone();
            for n in wanted.iter().filter(|n| k < keys(n)) {
                let name = self.doc.mesh_of(n).unwrap().shape_keys[k].name.clone();
                d.object_mut(n).unwrap().shape_keys.insert(name, 1.0);
            }
            let s = ev.eval(&d, frame, Quality::Viewport);
            for n in wanted.iter().filter(|n| k < keys(n)) {
                let name = self.doc.mesh_of(n).unwrap().shape_keys[k].name.clone();
                if let (Some((base, all)), Some(m)) = (self.modified.shapes.get_mut(n), s.objects.get(n).and_then(|e| e.mesh.as_ref())) {
                    if m.vert_count() == base.vert_count() {
                        all.push((name, m.positions.iter().zip(base.positions.iter()).map(|(a, b)| *a - *b).collect()));
                    } else {
                        lost.insert(format!("\"{name}\" of \"{n}\""));
                    }
                }
            }
        }
        if !lost.is_empty() {
            let some: Vec<&str> = lost.iter().take(5).map(|s| &**s).collect();
            self.warn(format!("these shape keys change how many vertices the modifiers make and were left out: {}", some.join(", ")));
        }
    }

    fn shape(&mut self, name: &str, ev: &mut Evaluator) -> Option<Shape> {
        let o = &self.doc.objects[name];
        let data = o.data.name().unwrap_or("").to_string();
        if !o.data.is_geometry() || o.modifiers.iter().any(|m| on(m) && matches!(m.kind, ModifierKind::Scatter { show_surface: false, .. })) {
            return None;
        }
        if self.o.apply_modifiers {
            self.modify(ev);
        }
        if let Some((m, keys)) = self.modified.shapes.get(name) {
            return Some(Shape { mesh: m.clone(), name: data, id: format!("modified {name}"), keys: keys.clone() });
        }
        match &self.doc.objects[name].data {
            ObjectData::Mesh(n) => {
                let m = self.doc.meshes.get(n)?.clone();
                if !self.o.apply_modifiers && shaping(&self.doc.objects[name]).next().is_some() {
                    self.warn(format!("the modifiers of \"{name}\" were not applied; pass \"apply_modifiers\" to write their result"));
                }
                let basis = m.shape_keys.first().filter(|k| k.positions.len() == m.vert_count()).map_or(&m.positions, |k| &k.positions);
                let keys = m.shape_keys.iter().skip(1).map(|k| {
                    let d = if k.positions.len() == m.vert_count() { k.positions.iter().zip(basis.iter()).map(|(a, b)| *a - *b).collect() } else { vec![Vec3::ZERO; m.vert_count()] };
                    (k.name.clone(), d)
                }).collect();
                Some(Shape { mesh: m, name: data.clone(), id: format!("mesh {data}"), keys })
            }
            // curves and texts exist only as results
            _ => Some(Shape { mesh: self.scene.objects.get(name)?.mesh.clone()?, name: data, id: format!("made {name}"), keys: vec![] }),
        }
    }

    /// Hang an object's shape, and the copies it draws, on its node.
    pub fn shapes(&mut self, name: &str, node: usize, ev: &mut Evaluator) -> Result<()> {
        let visible = self.scene.objects.get(name).is_some_and(|e| e.visible);
        if let Some(s) = self.shape(name, ev) {
            let o = self.samples[name].object.clone();
            let n = o.materials.len().max(s.mesh.materials.len());
            let slots: Vec<Option<String>> = (0..n).map(|i| o.material_slot(&s.mesh.materials, i).map(String::from)).collect();
            let arm = skeleton_of(self.doc, name).filter(|a| self.bones_of.contains_key(a));
            let faces = s.mesh.face_count() > 0;
            if !faces && (arm.is_some() || !s.keys.is_empty()) {
                self.warn(format!("\"{name}\" has no faces; it was written without its bones and shape keys"));
            }
            let arm = arm.filter(|_| faces);
            let turn = Affine3A::from_mat3(TO_FILE);
            let (place, skin) = match &arm {
                Some(a) => {
                    let m = self.samples[a].matrix_world.inverse() * self.samples[name].matrix_world;
                    // the same mesh on the same skeleton is shared even when rounding differs
                    let m = if m.abs_diff_eq(Affine3A::IDENTITY, 1e-6) { Affine3A::IDENTITY } else { m };
                    (turn * m, Some((a.clone(), m.to_cols_array().map(f32::to_bits))))
                }
                None => (turn, None),
            };
            let shape_names: Vec<String> = s.keys.iter().filter(|_| faces).map(|k| k.0.clone()).collect();
            if let Some(m) = self.mesh((s.id.clone(), slots.clone(), skin), &s, &slots, &place, arm.as_deref()) {
                let target = match &arm {
                    Some(a) => {
                        let skin = self.skin(a);
                        // glTF places skinned vertices by their bones only: the node stays at the origin
                        let has_children = self.nodes.iter().any(|n| n.parent == Some(node));
                        let n = if has_children { self.node(name, None, Source::Fixed, Mat3::IDENTITY, Affine3A::IDENTITY) } else { node };
                        let x = &mut self.nodes[n];
                        (x.parent, x.source, x.world, x.trs) = (None, Source::Fixed, Affine3A::IDENTITY, (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE));
                        x.more.insert("skin".into(), json!(skin));
                        n
                    }
                    None => node,
                };
                self.nodes[target].more.insert("mesh".into(), json!(m));
                if !shape_names.is_empty() {
                    let w = self.weights_now(name, &shape_names);
                    if w.iter().any(|w| *w != 0.0) {
                        self.nodes[target].more.insert("weights".into(), shorts(&w));
                    }
                    self.morphs.insert(name.into(), (target, shape_names));
                }
            }
        }
        if visible {
            self.copies(name, node, ev);
        }
        Ok(())
    }
    /// Collection instances, scattered things and particles: a node each, meshes shared.
    fn copies(&mut self, name: &str, node: usize, ev: &mut Evaluator) {
        const MOST: usize = 50_000;
        let scene = self.scene.clone();
        let Some((shapes, lights)) = self.draws.remove(name) else { return };
        let own = scene.objects.get(name).and_then(|e| e.render_mesh.clone()).filter(|_| self.doc.objects[name].data.is_geometry());
        let home = self.samples[name].matrix_world;
        let list: Vec<&EvalInstance> = shapes.iter().map(|i| &scene.instances[*i]).filter(|i| !(own.as_ref().is_some_and(|m| Arc::ptr_eq(m, &i.mesh)) && i.transform == home)).collect();
        if list.len() > MOST {
            self.warn(format!("\"{name}\" draws {} copies; only the first {MOST} were written", list.len()));
        }
        let lights: Vec<&EvalLight> = lights.iter().map(|i| &scene.lights[*i]).filter(|_| !matches!(self.doc.objects[name].data, ObjectData::Light(_))).collect();
        let turn = Affine3A::from_mat3(TO_FILE);
        let mut shapes: HashMap<*const RenderMesh, Option<(Shape, String)>> = HashMap::new();
        for i in list.into_iter().take(MOST) {
            let s = shapes.entry(Arc::as_ptr(&i.mesh)).or_insert_with(|| {
                let from = scene.objects.iter().find(|(_, e)| e.render_mesh.as_ref().is_some_and(|m| Arc::ptr_eq(m, &i.mesh)));
                match from {
                    Some((n, e)) => {
                        // a posed or bent original: the copies show it as it is now
                        let plain = skeleton_of(self.doc, n).is_none() && (self.o.apply_modifiers || shaping(&self.doc.objects[n]).next().is_none());
                        let s = if plain { self.shape(n, ev).map(|s| Shape { keys: vec![], ..s }) } else { None };
                        let s = s.or_else(|| Some(Shape { mesh: e.mesh.clone()?, name: n.clone(), id: format!("copy {n}"), keys: vec![] }));
                        s.map(|s| (s, n.clone()))
                    }
                    None => Some((Shape { mesh: Arc::new(from_render_mesh(&i.mesh)), name: "Particle".into(), id: format!("particle {:p}", Arc::as_ptr(&i.mesh)), keys: vec![] }, "Particle".into())),
                }
            });
            let Some((s, label)) = s else { continue };
            let slots = i.materials.to_vec();
            if let Some(m) = self.mesh((s.id.clone(), slots.clone(), None), s, &slots, &turn, None) {
                let n = self.node(label, Some(node), Source::Fixed, TO_FILE.transpose(), turn * i.transform * turn.inverse());
                self.nodes[n].more.insert("mesh".into(), json!(m));
            }
        }
        for l in lights {
            let k = self.light("Light", &l.light);
            let n = self.node("Light", Some(node), Source::Fixed, Mat3::IDENTITY, turn * l.transform);
            self.nodes[n].more.insert("extensions".into(), json!({"KHR_lights_punctual": {"light": k}}));
        }
    }

    /// The skin of an armature. All bones are joints, in their order.
    fn skin(&mut self, arm: &str) -> usize {
        if let Some(s) = self.skin_of.get(arm) {
            return *s;
        }
        let first = self.bones_of[arm];
        let ObjectData::Armature(data) = &self.doc.objects[arm].data else { unreachable!("checked by skeleton_of") };
        let bones = &self.doc.armatures[data].bones;
        let back = Mat4::from_mat3(TO_FILE).inverse();
        let binds: Vec<Mat4> = bones.values().enumerate().map(|(i, b)| Mat4::from_mat3(self.nodes[first + i].post.transpose()) * b.rest_matrix().inverse() * back).collect();
        self.skin_list.push(Skin { joints: (first..first + bones.len()).collect(), binds, rest: None });
        self.skin_of.insert(arm.into(), self.skin_list.len() - 1);
        self.skin_list.len() - 1
    }
    /// The joint for vertices that no bone moves: they stay with the armature.
    fn rest_joint(&mut self, arm: &str) -> usize {
        let s = self.skin(arm);
        if let Some(j) = self.skin_list[s].rest {
            return j;
        }
        let up = self.node_of[arm];
        let world = self.nodes[up].world;
        let n = self.node(STILL, Some(up), Source::Fixed, TO_FILE.transpose(), world);
        self.nodes[n].more.insert("extras".into(), json!({ STILL: true }));
        let s = &mut self.skin_list[s];
        s.joints.push(n);
        s.binds.push(Mat4::IDENTITY);
        s.rest = Some(s.joints.len() - 1);
        s.joints.len() - 1
    }
    pub fn write_skins(&mut self) -> Vec<Value> {
        let names: HashMap<usize, String> = self.skin_of.iter().map(|(a, s)| (*s, a.clone())).collect();
        std::mem::take(&mut self.skin_list).into_iter().enumerate().map(|(i, s)| {
            let m: Vec<[f32; 16]> = s.binds.iter().map(|m| {
                let mut c = m.to_cols_array();
                // the last row has to be exact
                (c[3], c[7], c[11], c[15]) = (0.0, 0.0, 0.0, 1.0);
                c
            }).collect();
            json!({"name": names[&i], "joints": s.joints, "inverseBindMatrices": self.bin.floats(&m, None, false)})
        }).collect()
    }

    /// Write a mesh, once per key. `None`: it has nothing to show.
    fn mesh(&mut self, key: Key, s: &Shape, slots: &[Option<String>], place: &Affine3A, arm: Option<&str>) -> Option<usize> {
        if let Some(m) = self.mesh_of.get(&key) {
            return *m;
        }
        let made = self.write_mesh(s, slots, place, arm);
        self.mesh_of.insert(key, made);
        made
    }
    fn write_mesh(&mut self, s: &Shape, slots: &[Option<String>], place: &Affine3A, arm: Option<&str>) -> Option<usize> {
        let m = &*s.mesh;
        if m.vert_count() == 0 {
            return None;
        }
        let bad = m.positions.iter().filter(|p| !p.is_finite()).count();
        if bad > 0 {
            self.warn(format!("\"{}\" has {bad} vertices with impossible positions (not a number); they were put at the origin", s.name));
        }
        let point = |v: Vec3| { let p = place.transform_point3(v); if p.is_finite() { p } else { Vec3::ZERO } };
        let mut primitives = vec![];
        if m.face_count() == 0 {
            // a wire or a cloud of points
            let v: Vec<[f32; 3]> = m.positions.iter().map(|p| point(*p).to_array()).collect();
            let mut p = json!({"attributes": {"POSITION": self.bin.floats(&v, VERTICES, true)}});
            if m.edges.is_empty() {
                p["mode"] = json!(0);
            } else {
                p["mode"] = json!(1);
                p["indices"] = json!(self.bin.indices(m.edges.as_flattened(), v.len()));
            }
            if let Some(name) = slots.first().and_then(|s| s.as_ref()) {
                if let Some(u) = self.material(name, m) {
                    if u.uvs == 0 {
                        p["material"] = json!(u.index);
                    }
                }
            }
            self.meshes.push(json!({"name": s.name, "primitives": [p]}));
            return Some(self.meshes.len() - 1);
        }
        let mut used = vec![false; m.edge_count()];
        m.corner_edges.iter().for_each(|e| used[*e as usize] = true);
        let loose = used.iter().filter(|u| !**u).count();
        if loose > 0 {
            self.warn(format!("\"{}\": {loose} edges without a face were left out", s.name));
        }

        // ---- normals of the shape and of each key
        let turn = place.matrix3.inverse().transpose();
        let turned = |n: Vec<Vec3>| -> Vec<Vec3> { n.into_par_iter().with_min_len(4096).map(|n| { let n = Vec3::from(turn * Vec3A::from(n)).normalize_or_zero(); if n.is_finite() && n != Vec3::ZERO { n } else { Vec3::Y } }).collect() };
        let normals = turned(corner_normals(m));
        let custom = !m.corner_normals.is_empty();
        let key_normals: Vec<Option<Vec<Vec3>>> = s.keys.par_iter().map(|(_, d)| {
            if custom || d.iter().all(|d| *d == Vec3::ZERO) {
                return None;
            }
            let mut x = Mesh { shape_keys: vec![], deform: Deform::default(), uv_maps: vec![], colors: vec![], ..m.clone() };
            x.positions = m.positions.iter().zip(d).map(|(a, b)| *a + *b).collect();
            Some(turned(corner_normals(&x)))
        }).collect();

        // ---- weights
        let bones: Vec<Option<u32>> = match arm {
            Some(a) => {
                let ObjectData::Armature(data) = &self.doc.objects[a].data else { unreachable!("checked by skeleton_of") };
                let all = &self.doc.armatures[data].bones;
                m.vertex_groups.iter().map(|g| all.get_full(g).filter(|b| b.2.use_deform).map(|b| b.0 as u32)).collect()
            }
            None => vec![],
        };
        let rows: Vec<Vec<(u32, f32)>> = if arm.is_none() { vec![] } else {
            (0..m.vert_count()).into_par_iter().with_min_len(4096).map(|v| {
                let mut r: Vec<(u32, f32)> = m.deform.of(v).iter().filter_map(|w| Some((bones[w.group as usize]?, w.weight))).filter(|w| w.1 > 1e-6 && w.1.is_finite()).collect();
                r.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                r.dedup_by_key(|w| w.0);
                r.truncate(8);
                let sum: f32 = r.iter().map(|w| w.1).sum();
                r.iter_mut().for_each(|w| w.1 /= sum);
                // rounding: the sum has to be 1
                for _ in 0..4 {
                    let off = 1.0 - r.iter().map(|w| w.1).sum::<f32>();
                    if off == 0.0 || r.is_empty() {
                        break;
                    }
                    r[0].1 += off;
                }
                r
            }).collect()
        };
        let still = match arm {
            Some(a) if rows.iter().any(|r| r.is_empty()) => self.rest_joint(a) as u32,
            _ => 0,
        };

        // ---- one part per material
        let (tris, tri_face) = m.triangulate();
        let mut parts: IndexMap<u32, Vec<std::ops::Range<usize>>> = IndexMap::new();
        let mut at = 0;
        for faces in tri_face.chunk_by(|a, b| m.material_of(*a as usize) == m.material_of(*b as usize)) {
            parts.entry(m.material_of(faces[0] as usize)).or_default().push(at..at + faces.len());
            at += faces.len();
        }
        parts.sort_unstable_keys();
        let mirrored = place.matrix3.determinant() < 0.0;
        let uvs: Vec<&UvMap> = m.uv_maps.iter().filter(|u| u.data.len() == m.corner_count()).take(8).collect();
        let color_of = |name: &str| if name.is_empty() { m.colors.get(m.active_color) } else { m.colors.iter().find(|c| c.name == name) }.filter(|c| !c.data.is_empty());
        for (slot, ranges) in parts {
            let u = slots.get(slot as usize).and_then(|n| n.as_ref()).and_then(|n| self.material(n, m));
            let tint = u.as_ref().and_then(|u| u.colors.as_ref()).and_then(|(n, alpha)| Some((color_of(n)?, *alpha)));
            // colours that the material does not use travel under their own name
            let spare: Vec<&ColorAttribute> = m.colors.iter().filter(|c| !c.data.is_empty() && tint.is_none_or(|t| !std::ptr::eq(t.0, *c))).collect();
            let color = |a: &ColorAttribute, c: usize| a.data[if a.domain == Domain::Corner { c } else { m.corner_verts[c] as usize }];
            let split_colors: Vec<&ColorAttribute> = tint.iter().map(|t| t.0).chain(spare.iter().copied()).filter(|c| c.domain == Domain::Corner).collect();
            let same = |a: usize, b: usize| normals[a] == normals[b] && uvs.iter().all(|u| u.data[a] == u.data[b]) && split_colors.iter().all(|x| x.data[a] == x.data[b]);

            // vertex -> first corner that stands for it, and further ones for other normals or UVs
            let mut head = vec![u32::MAX; m.vert_count()];
            let (mut corner, mut next): (Vec<u32>, Vec<u32>) = Default::default();
            let mut number = |c: u32| -> u32 {
                let v = m.corner_verts[c as usize] as usize;
                let mut i = head[v];
                while i != u32::MAX {
                    if same(corner[i as usize] as usize, c as usize) {
                        return i;
                    }
                    i = next[i as usize];
                }
                corner.push(c);
                next.push(head[v]);
                head[v] = corner.len() as u32 - 1;
                head[v]
            };
            let mut indices: Vec<u32> = Vec::with_capacity(ranges.iter().map(|r| r.len() * 3).sum());
            let mut polygons = false;
            for r in ranges {
                let mut k = r.start;
                while k < r.end {
                    let f = tri_face[k] as usize;
                    let end = k + m.face_range(f).len() - 2;
                    let from = indices.len();
                    let last = from.checked_sub(3).map(|i| indices[i]);
                    fan(m, f, &tris[k..end], &mut |c| number(c), last, &mut indices);
                    polygons |= end - k > 1;
                    k = end;
                }
            }
            if mirrored {
                indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
            }
            let vert = |i: &u32| m.corner_verts[*i as usize] as usize;

            // ---- attributes
            let mut a = serde_json::Map::new();
            let v: Vec<[f32; 3]> = corner.iter().map(|i| point(m.positions[vert(i)]).to_array()).collect();
            a.insert("POSITION".into(), json!(self.bin.floats(&v, VERTICES, true)));
            let v: Vec<[f32; 3]> = corner.iter().map(|i| normals[*i as usize].to_array()).collect();
            a.insert("NORMAL".into(), json!(self.bin.floats(&v, VERTICES, false)));
            let finite = |v: Vec2| if v.is_finite() { [v.x, 1.0 - v.y] } else { [0.0, 1.0] };
            for (k, u) in uvs.iter().enumerate() {
                let v: Vec<[f32; 2]> = corner.iter().map(|i| finite(u.data[*i as usize])).collect();
                a.insert(format!("TEXCOORD_{k}"), json!(self.bin.floats(&v, VERTICES, false)));
            }
            for k in uvs.len()..u.as_ref().map_or(0, |u| u.uvs) {
                a.insert(format!("TEXCOORD_{k}"), json!(self.bin.floats(&vec![[0.0f32, 1.0]; corner.len()], VERTICES, false)));
            }
            if let Some((c, alpha)) = tint {
                let mut v: Vec<[f32; 4]> = corner.iter().map(|i| color(c, *i as usize).map(|x| if x.is_finite() { x.max(0.0) } else { 0.0 })).collect();
                if !alpha {
                    v.iter_mut().for_each(|c| c[3] = 1.0);
                }
                let i = if v.iter().flatten().all(|x| *x <= 1.0) {
                    let w: Vec<[u16; 4]> = v.iter().map(|c| c.map(|x| (x * 65535.0 + 0.5) as u16)).collect();
                    self.bin.words(&w, true)
                } else {
                    self.bin.floats(&v, VERTICES, false)
                };
                a.insert("COLOR_0".into(), json!(i));
            }
            if arm.is_some() {
                let most = corner.iter().map(|i| rows[vert(i)].len()).max().unwrap_or(0).max(1);
                for set in 0..most.div_ceil(4) {
                    let get = |i: &u32, k: usize| {
                        let r = &rows[vert(i)];
                        if r.is_empty() && set == 0 && k == 0 { (still, 1.0) } else { r.get(set * 4 + k).copied().unwrap_or((0, 0.0)) }
                    };
                    let j: Vec<[u32; 4]> = corner.iter().map(|i| [0, 1, 2, 3].map(|k| get(i, k).0)).collect();
                    let w: Vec<[f32; 4]> = corner.iter().map(|i| [0, 1, 2, 3].map(|k| get(i, k).1)).collect();
                    let j = if j.iter().flatten().all(|j| *j < 256) { self.bin.bytes(&j.iter().map(|j| j.map(|x| x as u8)).collect::<Vec<_>>(), false) } else { self.bin.words(&j.iter().map(|j| j.map(|x| x as u16)).collect::<Vec<_>>(), false) };
                    a.insert(format!("JOINTS_{set}"), json!(j));
                    a.insert(format!("WEIGHTS_{set}"), json!(self.bin.floats(&w, VERTICES, false)));
                }
            }
            for c in spare {
                let v: Vec<[f32; 4]> = corner.iter().map(|i| color(c, *i as usize)).collect();
                a.insert(own_name(&c.name), json!(self.bin.floats(&v, VERTICES, false)));
            }
            for x in m.attributes.iter().filter(|x| x.domain == Domain::Point) {
                let n = m.vert_count();
                let i = match &x.data {
                    AttributeData::Float(d) if d.len() == n => self.bin.floats(&corner.iter().map(|i| [d[vert(i)]]).collect::<Vec<_>>(), VERTICES, false),
                    AttributeData::Int(d) if d.len() == n => self.bin.floats(&corner.iter().map(|i| [d[vert(i)] as f32]).collect::<Vec<_>>(), VERTICES, false),
                    AttributeData::Vector(d) if d.len() == n => self.bin.floats(&corner.iter().map(|i| d[vert(i)].to_array()).collect::<Vec<_>>(), VERTICES, false),
                    AttributeData::Color(d) if d.len() == n => self.bin.floats(&corner.iter().map(|i| d[vert(i)]).collect::<Vec<_>>(), VERTICES, false),
                    _ => continue,
                };
                a.insert(own_name(&x.name), json!(i));
            }
            let mut p = json!({"attributes": a, "indices": self.bin.indices(&indices, corner.len())});
            if let Some(u) = &u {
                p["material"] = json!(u.index);
            }
            if polygons {
                self.extensions.insert("FB_ngon_encoding");
                p["extensions"] = json!({"FB_ngon_encoding": {}});
            }
            // ---- shape keys
            if !s.keys.is_empty() {
                let targets: Vec<Value> = s.keys.iter().zip(&key_normals).map(|((_, d), n)| {
                    let v: Vec<[f32; 3]> = corner.iter().map(|i| { let x = place.transform_vector3(d[vert(i)]); (if x.is_finite() { x } else { Vec3::ZERO } + Vec3::ZERO).to_array() }).collect();
                    let mut t = json!({"POSITION": self.bin.deltas(&v, true)});
                    if let Some(n) = n {
                        let v: Vec<[f32; 3]> = corner.iter().map(|i| { let x = n[*i as usize] - normals[*i as usize]; if x.length_squared() < 1e-8 { [0.0; 3] } else { x.to_array() } }).collect();
                        t["NORMAL"] = json!(self.bin.deltas(&v, false));
                    }
                    t
                }).collect();
                // every target needs the same attributes
                let with_normals = targets.iter().any(|t| t.get("NORMAL").is_some());
                let mut targets = targets;
                if with_normals {
                    for t in targets.iter_mut().filter(|t| t.get("NORMAL").is_none()) {
                        t["NORMAL"] = json!(self.bin.deltas(&vec![[0.0; 3]; corner.len()], false));
                    }
                }
                p["targets"] = json!(targets);
            }
            self.verts.insert((self.meshes.len(), primitives.len()), corner.iter().map(|i| m.corner_verts[*i as usize]).collect());
            primitives.push(p);
        }
        let mut j = json!({"name": s.name, "primitives": primitives});
        if !s.keys.is_empty() {
            j["weights"] = json!(vec![0; s.keys.len()]);
            j["extras"] = json!({"targetNames": s.keys.iter().map(|k| &k.0).collect::<Vec<_>>()});
        }
        self.meshes.push(j);
        Some(self.meshes.len() - 1)
    }
}
fn own_name(n: &str) -> String {
    format!("_{}", n.chars().map(|c| if c.is_control() || c == '"' { '_' } else { c }).collect::<String>())
}

/// Write a polygon as triangles that all start at the same vertex where its form allows it, so that
/// readers who know FB_ngon_encoding get the polygon back. `last`: the first vertex of the triangle
/// before, which must be another one.
fn fan(m: &Mesh, f: usize, tris: &[[u32; 3]], number: &mut dyn FnMut(u32) -> u32, last: Option<u32>, out: &mut Vec<u32>) {
    let r = m.face_range(f);
    let n = r.len();
    let corner = |i: usize| (r.start + i % n) as u32;
    let pos = |i: usize| m.positions[m.corner_verts[corner(i) as usize] as usize];
    let starts: Vec<usize> = match n {
        3 => vec![0, 1, 2],
        // keep the diagonal that was chosen
        4 => if tris[0] == [corner(0), corner(1), corner(2)] { vec![0, 2] } else { vec![1, 3] },
        _ => {
            let normal = m.face_normal_raw(f);
            (0..n.min(64)).filter(|s| (1..n - 1).all(|k| (pos(s + k) - pos(*s)).cross(pos(s + k + 1) - pos(*s)).dot(normal) > 0.0)).take(2).collect()
        }
    };
    for s in starts {
        let first = number(corner(s));
        if Some(first) != last {
            for k in 1..n - 1 {
                let (a, b) = (number(corner(s + k)), number(corner(s + k + 1)));
                out.extend([first, a, b]);
            }
            return;
        }
    }
    let mut last = last;
    for t in tris {
        let v = t.map(&mut *number);
        let k = (0..3).find(|k| Some(v[*k]) != last).unwrap_or(0);
        out.extend([v[k], v[(k + 1) % 3], v[(k + 2) % 3]]);
        last = Some(v[k]);
    }
}
