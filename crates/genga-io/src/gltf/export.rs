//! Writing glTF: the scene as nodes. Meshes, materials and motion are in the `export_*` modules.
//!
//! World place of a node in the file = `TO_FILE` * place in Genga * `post`, where `post` says how the
//! node's own axes differ: things with a surface turn with their vertices, while cameras, lights and
//! bones keep the axes they have in Genga, which are the ones glTF wants.

use super::{export_material::Materials, write::*, *};
use genga_eval::Sample;

/// Z up, -Y front -> Y up, +Z front
pub const TO_FILE: Mat3 = Mat3::from_cols(Vec3::X, Vec3::NEG_Z, Vec3::Y);

/// Name of the joint for vertices without a bone, and the mark on it.
pub const STILL: &str = "neutral_bone";

/// Where the place of a node comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Object(String),
    /// armature object, number of the bone
    Bone(String, usize),
    /// does not move on its own
    Fixed,
}
pub struct Out {
    pub name: String,
    pub parent: Option<usize>,
    pub source: Source,
    pub post: Mat3,
    /// place in the file's world at the moment of the export
    pub world: Affine3A,
    pub trs: (Vec3, Quat, Vec3),
    pub more: serde_json::Map<String, Value>,
}

pub struct Export<'a> {
    pub doc: &'a Doc,
    pub o: &'a ExportOptions,
    /// `doc` as it stands when nothing plays, for the places of the nodes
    pub still: Doc,
    pub scene: Arc<EvalScene>,
    pub samples: HashMap<String, Sample>,
    pub names: IndexSet<String>,
    pub bin: Bin,
    pub nodes: Vec<Out>,
    pub meshes: Vec<Value>,
    pub materials: Materials,
    lights: Vec<Value>,
    cameras: Vec<Value>,
    pub animations: Vec<Value>,
    pub extensions: std::collections::BTreeSet<&'static str>,
    pub warnings: Vec<String>,
    /// object -> the node that has its place
    pub node_of: HashMap<String, usize>,
    /// armature -> node of its first bone, bones in order
    pub bones_of: HashMap<String, usize>,
    /// armature -> skin
    pub skin_of: HashMap<String, usize>,
    /// object with shape keys -> (node with the mesh, names of the keys)
    pub morphs: IndexMap<String, (usize, Vec<String>)>,
    pub mesh_of: HashMap<export_mesh::Key, Option<usize>>,
    pub skin_list: Vec<export_mesh::Skin>,
    pub modified: export_mesh::Modified,
    pub verts: HashMap<(usize, usize), Vec<u32>>,
    /// object -> what it draws in `scene.instances` and `scene.lights`
    pub draws: HashMap<String, (Vec<usize>, Vec<usize>)>,
    /// joints have no rotation of their own in the rest pose, as characters want it, except for these
    upright: Option<HashSet<String>>,
}

/// A finished file that is still in memory.
pub struct Made {
    pub json: Value,
    pub bin: Vec<u8>,
    pub warnings: Vec<String>,
    /// (mesh, part of it) -> the vertex of the Genga mesh behind each vertex, which glTF had to split
    pub verts: HashMap<(usize, usize), Vec<u32>>,
}

pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let made = if extension(path) == "vrm" {
        let (d, p) = export_vrm::prepare(doc, o)?;
        build(&stem(path), &d, &ExportOptions { animations: false, ..o.clone() }, Some((doc, p)))?
    } else {
        make(&stem(path), doc, o)?
    };
    if extension(path) == "gltf" {
        separate(path, made.json, made.bin)?;
    } else {
        write_file(path, &glb(made.json, made.bin)?)?;
    }
    Ok(made.warnings)
}
/// Objects as glTF, not written yet.
pub fn make(name: &str, doc: &Doc, o: &ExportOptions) -> Result<Made> {
    build(name, doc, o, None)
}
/// `person`: the document as it was, and the character to write as VRM.
fn build(name: &str, doc: &Doc, o: &ExportOptions, person: Option<(&Doc, export_vrm::Person)>) -> Result<Made> {
    let clips = if o.animations { export_anim::clips(doc) } else { vec![] };
    // a file with ready-made clips shows the plain pose, any other the current frame
    let library = !clips.is_empty() && clips.iter().all(|c| !c.own);
    let still = if library { export_anim::quiet(doc) } else { doc.clone() };
    let mut ev = Evaluator::new();
    let scene = ev.eval(&still, still.scene.frame_current, Quality::Viewport);
    let mut names = chosen(doc, o, &scene);
    // characters bring their skeletons
    for n in names.clone() {
        if let Some(a) = export_mesh::skeleton_of(doc, &n) {
            names.insert(a);
        }
    }
    if let Some((_, p)) = &person {
        names.retain(|n| export_vrm::belongs(doc, &p.object, n) && !matches!(doc.objects[n].data, ObjectData::Camera(_) | ObjectData::Light(_)));
        names.insert(p.object.clone());
    }
    if names.is_empty() {
        return Err(Error::invalid("nothing to export: no visible object. Pass \"objects\" or make something visible"));
    }
    let all: Vec<&str> = doc.objects.keys().map(|k| &**k).collect();
    let samples = ev.range(&still, &all, &[still.scene.frame_current])?;
    let samples = all.iter().map(|n| n.to_string()).zip(samples.into_iter().map(|mut s| s.remove(0))).collect();
    let mut e = Export {
        doc, o, still, scene, samples, names, bin: Bin::default(), nodes: vec![], meshes: vec![], materials: Materials::prepare(doc), lights: vec![], cameras: vec![], animations: vec![],
        extensions: Default::default(), warnings: vec![], node_of: HashMap::new(), bones_of: HashMap::new(), skin_of: HashMap::new(), morphs: IndexMap::new(), mesh_of: HashMap::new(), skin_list: vec![], modified: Default::default(), verts: HashMap::new(), draws: HashMap::new(), upright: person.as_ref().map(|p| p.1.turned.clone()),
    };
    for (i, x) in e.scene.instances.iter().enumerate() {
        e.draws.entry(x.object.to_string()).or_default().0.push(i);
    }
    for (i, x) in e.scene.lights.iter().enumerate() {
        e.draws.entry(x.object.to_string()).or_default().1.push(i);
    }
    for n in e.names.clone() {
        e.place(&n, 0);
    }
    for n in e.names.clone() {
        e.fill(&n, &mut ev)?;
    }
    e.animate(&clips, &mut ev)?;
    let extra = person.map(|(original, p)| {
        p.warnings.iter().for_each(|w| e.warn(w.clone()));
        e.character(original, &p)
    });
    let mut json = e.finish(name)?;
    if let Some(Value::Object(x)) = extra {
        if json.get("extensions").is_none() {
            json["extensions"] = json!({});
        }
        json["extensions"].as_object_mut().unwrap().extend(x);
    }
    Ok(Made { json, bin: e.bin.data, warnings: e.warnings, verts: e.verts })
}

/// Data and pictures as files next to the .gltf.
fn separate(path: &Path, mut json: Value, bin: Vec<u8>) -> Result<()> {
    let base: String = stem(path).chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    let mut taken: IndexSet<String> = IndexSet::new();
    let views = json["bufferViews"].clone();
    // pictures were added last, so that they can be cut off without renumbering
    let mut keep = list(&views).len();
    let mut end = bin.len();
    for i in json.get_mut("images").and_then(|i| i.as_array_mut()).into_iter().flatten() {
        let k = index(&i["bufferView"]).expect("written by us");
        let (from, len) = (index(&views[k]["byteOffset"]).unwrap_or(0), index(&views[k]["byteLength"]).unwrap_or(0));
        let ext = if i["mimeType"] == "image/jpeg" { "jpg" } else { "png" };
        let clean: String = str_of(&i["name"]).chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).take(60).collect();
        let known = [".png", ".jpg", ".jpeg", ".webp", ".ktx2", ".tga", ".bmp", ".hdr", ".exr", ".tif", ".tiff"];
        let clean = known.iter().find_map(|e| clean.strip_suffix(e)).unwrap_or(&clean).to_string();
        let name = unique_name(&format!("{base}_{clean}"), |n| taken.contains(&n.to_lowercase()));
        taken.insert(name.to_lowercase());
        let file = format!("{name}.{ext}");
        write_file(&path.with_file_name(&file), &bin[from..from + len])?;
        let (n, m) = (i["name"].clone(), i["mimeType"].clone());
        *i = json!({"name": n, "mimeType": m, "uri": file});
        keep = keep.min(k);
        end = end.min(from);
    }
    if keep == 0 {
        json.as_object_mut().unwrap().shift_remove("bufferViews");
    } else {
        json["bufferViews"].as_array_mut().unwrap().truncate(keep);
        json["buffers"] = json!([{"uri": format!("{base}.bin"), "byteLength": end}]);
        write_file(&path.with_file_name(format!("{base}.bin")), &bin[..end])?;
    }
    write_file(path, &serde_json::to_vec_pretty(&json)?)
}

/// Rotation, scale and rotation whose product is any matrix: A = U * S * V.
fn three_steps(a: Mat3) -> (Quat, Vec3, Quat) {
    // eigenvectors of A^T A, by Jacobi rotations
    let mut m = a.transpose() * a;
    let mut v = Mat3::IDENTITY;
    for _ in 0..24 {
        let off = [(0, 1), (0, 2), (1, 2)].into_iter().max_by(|x, y| m.col(x.0)[x.1].abs().total_cmp(&m.col(y.0)[y.1].abs())).unwrap();
        let (p, q) = off;
        let x = m.col(p)[q];
        if x.abs() < 1e-12 {
            break;
        }
        let t = 0.5 * (2.0 * x).atan2(m.col(q)[q] - m.col(p)[p]);
        let (s, c) = t.sin_cos();
        let mut r = Mat3::IDENTITY;
        r.col_mut(p)[p] = c;
        r.col_mut(q)[q] = c;
        r.col_mut(p)[q] = -s;
        r.col_mut(q)[p] = s;
        m = r.transpose() * m * r;
        v *= r;
    }
    if v.determinant() < 0.0 {
        v = -v;
    }
    let av = a * v;
    let mut s = vec3(av.x_axis.length(), av.y_axis.length(), av.z_axis.length());
    let x = av.x_axis.normalize_or(Vec3::X);
    let y = (av.y_axis - x * av.y_axis.dot(x)).normalize_or(x.any_orthonormal_vector());
    let z = x.cross(y);
    if av.z_axis.dot(z) < 0.0 {
        s.z = -s.z;
    }
    (Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize(), s, Quat::from_mat3(&v.transpose()).normalize())
}
/// Location, rotation and scale, and whether they are all there is to the matrix.
pub fn split(m: &Affine3A) -> ((Vec3, Quat, Vec3), bool) {
    let (t, r, s) = decompose(&Mat4::from(*m));
    if !(t.is_finite() && r.is_finite() && s.is_finite()) {
        let cols = [m.matrix3.x_axis, m.matrix3.y_axis, m.matrix3.z_axis].map(|c| c.length());
        return ((if t.is_finite() { t } else { Vec3::ZERO }, Quat::IDENTITY, Vec3::from(cols.map(|c| if c.is_finite() { c } else { 1.0 }))), false);
    }
    let back = Mat3::from_mat4(Mat4::from_scale_rotation_translation(s, r, t));
    let size = m.matrix3.x_axis.length().max(m.matrix3.y_axis.length()).max(m.matrix3.z_axis.length());
    let clean = |v: Vec3| v.map(|x| if x.abs() < 1e-7 { 0.0 } else { x });
    let one = |v: Vec3| v.map(|x| if (x - 1.0).abs() < 2e-6 { 1.0 } else { x });
    let q = Vec4::from(r).map(|x| if x.abs() < 1e-7 { 0.0 } else { x });
    ((clean(t), Quat::from_vec4(q).normalize(), one(s)), back.abs_diff_eq(Mat3::from(m.matrix3), size * 1e-4 + 1e-9))
}

impl Export<'_> {
    pub fn warn(&mut self, w: String) {
        warn(&mut self.warnings, w);
    }
    pub fn post_of(data: &ObjectData) -> Mat3 {
        if matches!(data, ObjectData::Camera(_) | ObjectData::Light(_)) { Mat3::IDENTITY } else { TO_FILE.transpose() }
    }
    fn world_of(&self, object: &str) -> Affine3A {
        self.samples[object].matrix_world
    }

    /// Add a node at `world` (file space).
    pub fn node(&mut self, name: &str, parent: Option<usize>, source: Source, post: Mat3, world: Affine3A) -> usize {
        let up = parent.map_or(Affine3A::IDENTITY, |p| self.nodes[p].world);
        let mut local = up.inverse() * world;
        if !local.is_finite() {
            local = Affine3A::from_translation(world.translation.into());
        }
        let (mut trs, clean) = split(&local);
        let mut parent = parent;
        if !clean {
            // a slanted shape needs two steps
            let (u, s, v) = three_steps(local.matrix3.into());
            if s.is_finite() && u.is_finite() && v.is_finite() {
                let t = local.translation.into();
                self.nodes.push(Out { name: format!("{name}_base"), parent, source: Source::Fixed, post, world: up * Affine3A::from_scale_rotation_translation(s, u, t), trs: (t, u, s), more: Default::default() });
                parent = Some(self.nodes.len() - 1);
                trs = (Vec3::ZERO, v, Vec3::ONE);
            }
        }
        self.nodes.push(Out { name: name.into(), parent, source, post, world, trs, more: Default::default() });
        self.nodes.len() - 1
    }

    /// Make the node that has the place of an object, after its parent's.
    fn place(&mut self, name: &str, depth: usize) -> usize {
        if let Some(n) = self.node_of.get(name) {
            return *n;
        }
        let o = self.doc.objects[name].clone();
        let parent = match (&o.parent, &o.parent_bone) {
            (Some(p), b) if self.names.contains(p) && depth < 500 => {
                let n = self.place(p, depth + 1);
                let bone = b.as_ref().and_then(|b| match &self.doc.objects[p].data {
                    ObjectData::Armature(a) => self.doc.armatures.get(a)?.bones.get_index_of(b),
                    _ => None,
                });
                match bone {
                    Some(b) => self.bones_of.get(p).map(|first| first + b).or(Some(n)),
                    None => Some(n),
                }
            }
            _ => None,
        };
        let post = Self::post_of(&o.data);
        let world = Affine3A::from_mat3(TO_FILE) * self.world_of(name) * Affine3A::from_mat3(post);
        let n = self.node(name, parent, Source::Object(name.into()), post, world);
        self.node_of.insert(name.into(), n);
        if !o.props.is_empty() {
            self.nodes[n].more.insert("extras".into(), Value::Object(o.props.clone()));
        }
        if let ObjectData::Armature(a) = &o.data {
            if let Some(a) = self.doc.armatures.get(a).cloned() {
                self.bones(name, n, &a);
            }
        }
        n
    }
    fn bones(&mut self, object: &str, node: usize, a: &Armature) {
        let first = self.nodes.len();
        self.bones_of.insert(object.into(), first);
        let posed = self.samples[object].bones.clone();
        let home = Affine3A::from_mat3(TO_FILE) * self.world_of(object);
        let mut slanted = false;
        for (i, (name, b)) in a.bones.iter().enumerate() {
            let parent = b.parent.as_ref().and_then(|p| a.bones.get_index_of(p)).filter(|p| *p < i).map_or(node, |p| first + p);
            let world = home * posed.get(i).copied().unwrap_or_else(|| Affine3A::from_mat4(b.rest_matrix()));
            let post = if self.upright.as_ref().is_some_and(|u| !u.contains(name)) { Mat3::from_quat((Quat::from_mat3(&TO_FILE) * b.rest_rotation()).inverse()) } else { Mat3::IDENTITY };
            let world = world * Affine3A::from_mat3(post);
            let up = self.nodes[parent].world;
            let (trs, clean) = split(&(up.inverse() * world));
            slanted |= !clean;
            self.nodes.push(Out { name: name.clone(), parent: Some(parent), source: Source::Bone(object.into(), i), post, world, trs, more: Default::default() });
        }
        if slanted {
            self.warn(format!("bones of \"{object}\" are slanted by uneven scaling; glTF cannot say that exactly"));
        }
        if a.bones.iter().enumerate().any(|(i, (_, b))| b.parent.as_ref().and_then(|p| a.bones.get_index_of(p)).is_some_and(|p| p >= i)) {
            self.warn(format!("some bones of \"{object}\" come before their parents; they were written without them"));
        }
    }

    /// What an object shows.
    fn fill(&mut self, name: &str, ev: &mut Evaluator) -> Result<()> {
        let o = self.doc.objects[name].clone();
        let n = self.node_of[name];
        match &o.data {
            ObjectData::Camera(c) => {
                let Ok(c) = self.doc.camera(c).cloned() else { return Ok(()) };
                let i = self.camera(o.data.name().unwrap_or(""), &c);
                self.nodes[n].more.insert("camera".into(), json!(i));
            }
            ObjectData::Light(l) => {
                let Ok(l) = self.doc.light(l).cloned() else { return Ok(()) };
                let i = self.light(o.data.name().unwrap_or(""), &l);
                self.nodes[n].more.insert("extensions".into(), json!({"KHR_lights_punctual": {"light": i}}));
            }
            _ => {}
        }
        self.shapes(name, n, ev)
    }

    fn camera(&mut self, name: &str, c: &Camera) -> usize {
        let r = &self.doc.scene.render;
        let (w, h) = (r.resolution_x.max(1), r.resolution_y.max(1));
        let half = c.half_extent(w, h);
        let (near, far) = (c.clip_start.max(1e-4), c.clip_end.max(c.clip_start.max(1e-4) * 1.001));
        let j = match c.kind {
            CameraKind::Ortho => json!({"type": "orthographic", "orthographic": {"xmag": short(half.x.max(1e-6)), "ymag": short(half.y.max(1e-6)), "znear": short(near), "zfar": short(far)}}),
            k => {
                if k == CameraKind::Pano {
                    self.warn(format!("camera \"{name}\" sees all around, which glTF cannot do; an ordinary one was written"));
                }
                json!({"type": "perspective", "perspective": {"yfov": short(half.y.atan() * 2.0), "aspectRatio": short(w as f32 / h as f32), "znear": short(near), "zfar": short(far)}})
            }
        };
        if c.shift_x != 0.0 || c.shift_y != 0.0 {
            self.warn(format!("camera \"{name}\": the lens shift was left out"));
        }
        let mut j = j;
        j["name"] = json!(name);
        self.cameras.push(j);
        self.cameras.len() - 1
    }
    pub fn light(&mut self, name: &str, l: &Light) -> usize {
        self.extensions.insert("KHR_lights_punctual");
        let color = l.effective_color().map(|c| c.max(0.0));
        let top = color.iter().fold(0.0f32, |a, b| a.max(*b));
        let factor = if top > 1.0 { top } else { 1.0 };
        let kind = if l.kind == LightKind::Area { LightKind::Spot } else { l.kind };
        let unit = scene::light_energy(kind, 1.0, true, 1.0);
        let mut power = l.energy.max(0.0) * factor / unit;
        let mut j = json!({"name": name, "color": shorts(&color.map(|c| c / factor))});
        match l.kind {
            LightKind::Sun => j["type"] = json!("directional"),
            LightKind::Point => j["type"] = json!("point"),
            LightKind::Spot => {
                let outer = (l.spot_size * 0.5).clamp(0.001, std::f32::consts::FRAC_PI_2);
                j["type"] = json!("spot");
                j["spot"] = json!({"innerConeAngle": short((outer * (1.0 - l.spot_blend.clamp(0.0, 1.0))).min(outer * 0.9999)), "outerConeAngle": short(outer)});
            }
            LightKind::Area => {
                // straight ahead a flat light is four times as bright as a bulb of the same power
                power *= 4.0;
                j["type"] = json!("spot");
                j["spot"] = json!({"innerConeAngle": 0, "outerConeAngle": short(std::f32::consts::FRAC_PI_2)});
                self.warn(format!("glTF has no area lights; \"{name}\" became a wide spot light"));
            }
        }
        j["intensity"] = short(power);
        self.lights.push(j);
        self.lights.len() - 1
    }

    fn finish(&mut self, name: &str) -> Result<Value> {
        let mut children: Vec<Vec<usize>> = vec![vec![]; self.nodes.len()];
        let mut roots = vec![];
        for (i, n) in self.nodes.iter().enumerate() {
            match n.parent {
                Some(p) => children[p].push(i),
                None => roots.push(i),
            }
        }
        let nodes: Vec<Value> = self.nodes.iter().zip(children).map(|(n, c)| {
            let mut j = serde_json::Map::new();
            j.insert("name".into(), json!(n.name));
            let (t, r, s) = n.trs;
            if t != Vec3::ZERO {
                j.insert("translation".into(), shorts(&t.to_array()));
            }
            if r != Quat::IDENTITY {
                j.insert("rotation".into(), shorts(&r.to_array()));
            }
            if s != Vec3::ONE {
                j.insert("scale".into(), shorts(&s.to_array()));
            }
            if !c.is_empty() {
                j.insert("children".into(), json!(c));
            }
            j.extend(n.more.clone());
            Value::Object(j)
        }).collect();
        let skins = self.write_skins();
        let pictures = self.materials.pictures(&mut self.bin);
        let mut j = serde_json::Map::new();
        j.insert("asset".into(), json!({"version": "2.0", "generator": concat!("Genga ", env!("CARGO_PKG_VERSION"))}));
        let scene_name = if self.doc.scene.name.is_empty() { name.to_string() } else { self.doc.scene.name.clone() };
        j.insert("scene".into(), json!(0));
        j.insert("scenes".into(), json!([{"name": scene_name, "nodes": roots}]));
        let m = &mut self.materials;
        let parts = [
            ("nodes", nodes), ("meshes", std::mem::take(&mut self.meshes)), ("skins", skins), ("cameras", std::mem::take(&mut self.cameras)), ("animations", std::mem::take(&mut self.animations)),
            ("materials", std::mem::take(&mut m.list)), ("textures", std::mem::take(&mut m.textures)), ("samplers", std::mem::take(&mut m.samplers)), ("images", pictures),
            ("accessors", std::mem::take(&mut self.bin.accessors)), ("bufferViews", std::mem::take(&mut self.bin.views)),
        ];
        j.extend(parts.into_iter().filter(|p| !p.1.is_empty()).map(|(k, v)| (k.to_string(), Value::Array(v))));
        if !self.bin.data.is_empty() {
            j.insert("buffers".into(), json!([{"byteLength": self.bin.data.len()}]));
        }
        if !self.lights.is_empty() {
            j.insert("extensions".into(), json!({"KHR_lights_punctual": {"lights": self.lights}}));
        }
        self.extensions.append(&mut m.extensions);
        if !self.extensions.is_empty() {
            j.insert("extensionsUsed".into(), json!(self.extensions));
        }
        Ok(Value::Object(j))
    }
}
