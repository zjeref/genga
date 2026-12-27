//! Nodes, meshes, cameras and lights as objects.

use super::{mesh::Bake, *};
use rayon::prelude::*;

pub struct Node<'a> {
    pub j: &'a Value,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    /// part of the scene that is shown
    pub used: bool,
    /// this node or one above it is switched off
    pub hidden: bool,
    /// file space, at rest as the file has it
    pub world: Mat4,
    /// the object that carries this node's transform (not for bones)
    pub object: Option<String>,
    /// extra turn of that object: cameras and lights look along another axis
    pub post: Quat,
    /// the objects that show this node's mesh
    pub shows: Vec<String>,
    /// the skeleton in which this node is a bone
    pub skeleton: Option<usize>,
}
impl Node<'_> {
    pub fn name(&self) -> &str {
        str_of(&self.j["name"])
    }
    pub fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.s, self.r, self.t)
    }
    fn light(&self) -> Option<usize> {
        index(&self.j["extensions"]["KHR_lights_punctual"]["light"])
    }
    fn camera(&self) -> Option<usize> {
        index(&self.j["camera"])
    }
    /// Only a place, nothing to see.
    pub fn is_plain(&self) -> bool {
        self.mesh.is_none() && self.light().is_none() && self.camera().is_none()
    }
    /// The joint that exporters add for vertices which no bone moves.
    pub fn is_still(&self) -> bool {
        self.name() == export::STILL && self.children.is_empty() && self.is_plain()
    }
}

impl<'a> Import<'a> {
    pub fn read_nodes(&mut self) {
        let j = &self.f.json;
        let all = list(&j["nodes"]);
        let (meshes, skins) = (list(&j["meshes"]).len(), list(&j["skins"]).len());
        let mut odd = false;
        self.nodes = all.iter().map(|n| {
            let (t, r, s) = match nums::<16>(&n["matrix"]) {
                Some(m) => {
                    let (s, r, t) = Mat4::from_cols_array(&m).to_scale_rotation_translation();
                    if r.is_finite() && s.is_finite() { (t, r, s) } else { (t, Quat::IDENTITY, Vec3::ONE) }
                }
                None => (nums(&n["translation"]).unwrap_or([0.0; 3]).into(), Quat::from_array(nums(&n["rotation"]).unwrap_or([0.0, 0.0, 0.0, 1.0])), nums(&n["scale"]).unwrap_or([1.0; 3]).into()),
            };
            // farther than light travels in hours: a damaged number
            let near = |v: Vec3| v.is_finite() && v.abs().max_element() < 1e12;
            odd |= !near(t) || !near(s);
            let (t, s) = (if near(t) { t } else { Vec3::ZERO }, if near(s) { s } else { Vec3::ONE });
            let mesh = index(&n["mesh"]).filter(|m| *m < meshes);
            Node {
                j: n, parent: None, children: vec![], t, r: if r.length_squared() > 1e-12 { r.normalize() } else { Quat::IDENTITY }, s, mesh, skin: index(&n["skin"]).filter(|s| *s < skins && mesh.is_some()), used: false, hidden: false,
                world: Mat4::IDENTITY, object: None, post: Quat::IDENTITY, shows: vec![], skeleton: None,
            }
        }).collect();
        if odd {
            self.warn("some objects have impossible positions or sizes; these were reset".into());
        }
        // a tree: every node has one parent, nobody is their own ancestor
        for (i, n) in all.iter().enumerate() {
            for c in list(&n["children"]).iter().filter_map(index) {
                // only a node that has children can be above another one
                let mut up = Some(i).filter(|_| c == i || self.nodes.get(c).is_some_and(|n| !n.children.is_empty()));
                let mut steps = 0;
                while let Some(u) = up.filter(|u| *u != c && steps < 100_000) {
                    up = self.nodes[u].parent;
                    steps += 1;
                }
                if c >= all.len() || self.nodes[c].parent.is_some() || up.is_some() {
                    self.warn("the scene tree is damaged (a node with two parents, inside itself or missing); parts of it were left out".into());
                } else {
                    self.nodes[c].parent = Some(i);
                    self.nodes[i].children.push(c);
                }
            }
        }
        let scenes = list(&j["scenes"]);
        let scene = index(&j["scene"]).filter(|s| *s < scenes.len()).unwrap_or(0);
        if scenes.len() > 1 {
            self.warn(format!("the file has {} scenes; only the main one was imported", scenes.len()));
        }
        let mut roots: Vec<usize> = match scenes.get(scene) {
            Some(s) => list(&s["nodes"]).iter().filter_map(index).filter(|n| *n < all.len()).map(|n| self.top(n)).collect(),
            None => (0..all.len()).filter(|n| self.nodes[*n].parent.is_none()).collect(),
        };
        if let Some(e) = &self.vrm {
            // some exporters forget nodes that the character needs
            roots.extend(vrm::named_nodes(j, *e).into_iter().filter(|n| *n < all.len()).map(|n| self.top(n)));
        }
        self.walk(roots);
        // joints may live outside of the scene
        let joints: Vec<usize> = self.order.iter().filter_map(|n| self.nodes[*n].skin).flat_map(|s| list(&j["skins"][s]["joints"])).filter_map(index).filter(|n| *n < all.len() && !self.nodes[*n].used).collect();
        let tops: Vec<usize> = joints.into_iter().map(|n| self.top(n)).collect();
        self.walk(tops);
        for n in self.nodes.iter_mut().filter(|n| n.is_still()) {
            n.used = false;
        }
        let nodes = &self.nodes;
        self.order.retain(|n| nodes[*n].used);
    }
    fn top(&self, mut n: usize) -> usize {
        while let Some(p) = self.nodes[n].parent {
            n = p;
        }
        n
    }
    fn walk(&mut self, roots: Vec<usize>) {
        let mut stack: Vec<usize> = roots.into_iter().rev().collect();
        while let Some(n) = stack.pop() {
            if std::mem::replace(&mut self.nodes[n].used, true) {
                continue;
            }
            let up = self.nodes[n].parent.map_or(Mat4::IDENTITY, |p| self.nodes[p].world);
            self.nodes[n].world = up * self.nodes[n].local();
            self.nodes[n].hidden = self.nodes[n].j["extensions"]["KHR_node_visibility"]["visible"] == false || self.nodes[n].parent.is_some_and(|p| self.nodes[p].hidden);
            self.order.push(n);
            stack.extend(self.nodes[n].children.iter().rev());
        }
    }

    pub fn build_objects(&mut self) {
        // ---- meshes, once per mesh and skin
        let mut wanted: IndexMap<(usize, Option<usize>), Bake> = IndexMap::new();
        for n in self.order.clone() {
            if let Some(m) = self.nodes[n].mesh {
                let skin = self.nodes[n].skin.filter(|s| self.skeletons.iter().any(|k| k.skins.contains(s)));
                self.nodes[n].skin = skin;
                if !wanted.contains_key(&(m, skin)) {
                    let bake = match skin {
                        Some(s) => self.skin_bake(s),
                        None => Bake::Rigid(Affine3A::from_mat4(self.axes.matrix())),
                    };
                    wanted.insert((m, skin), bake);
                }
            }
        }
        let f = self.f;
        let meshes = list(&f.json["meshes"]);
        let built: Vec<_> = wanted.par_iter().map(|((m, _), bake)| mesh::build(f, &meshes[*m], bake)).collect();
        let mut names: HashMap<(usize, Option<usize>), String> = HashMap::new();
        for ((key, _), r) in wanted.iter().zip(built) {
            let j = &meshes[key.0];
            let called = if str_of(&j["name"]).is_empty() { format!("Mesh_{}", key.0) } else { clean_name(str_of(&j["name"])) };
            match r {
                Ok(b) => {
                    b.warnings.into_iter().for_each(|w| self.warn(format!("mesh \"{called}\": {w}")));
                    let mut m = b.mesh;
                    m.materials = b.slots.iter().map(|(i, c)| self.material(*i, *c)).collect();
                    names.insert(*key, self.out.doc.add_mesh(&called, m));
                }
                Err(e) => self.warn(format!("mesh \"{called}\" was left out: {e}")),
            }
        }

        // ---- objects, parents first
        let clean = self.lights_are_physical();
        for k in 0..self.order.len() {
            let n = self.order[k];
            let bone = self.bone(n).is_some();
            let armature = self.skeletons.iter().position(|s| s.node == Some(n));
            let node = &self.nodes[n];
            let (skinned, mesh) = (node.skin, node.mesh.and_then(|m| names.get(&(m, node.skin))).cloned());
            let plain = node.is_plain();
            if (bone && plain) || (self.vrm.is_some() && plain && armature.is_none() && !self.leads_somewhere(n)) {
                continue;
            }
            let called = self.object_name(n);
            // a skinned mesh follows its skeleton, not its node
            if let Some(s) = skinned {
                let arm = self.skeletons.iter().find(|k| k.skins.contains(&s)).unwrap().object.clone();
                if let Some(m) = mesh {
                    let mut o = Object::new(ObjectData::Mesh(m));
                    o.parent = Some(arm.clone());
                    o.modifiers.push(Modifier { name: "Armature".into(), show_viewport: true, show_render: true, kind: ModifierKind::Armature { object: Some(arm), use_vertex_groups: true, use_deform_preserve_volume: false } });
                    self.finish_object(n, o, &called, true);
                }
                if self.nodes[n].children.iter().all(|c| self.bone(*c).is_some()) {
                    continue;
                }
                let o = Object::default();
                self.place(n, o, &called);
                continue;
            }
            let instances = self.instances(n);
            let node = &self.nodes[n];
            let (camera, light) = (node.camera(), node.light());
            let mut o = match (&mesh, armature) {
                (_, Some(k)) => Object::new(ObjectData::Armature(self.skeletons[k].data.clone())),
                (Some(m), _) if instances.is_empty() => Object::new(ObjectData::Mesh(m.clone())),
                _ => Object::default(),
            };
            let mut rest: Vec<ObjectData> = vec![];
            rest.extend(camera.and_then(|c| self.camera_data(c)));
            rest.extend(light.and_then(|l| self.light_data(l, clean)));
            // cameras and lights look along -Z, which in Genga is down instead of forward
            if !rest.is_empty() && o.data == ObjectData::Empty && instances.is_empty() {
                o.data = rest.remove(0);
                self.nodes[n].post = self.axes.q;
            }
            let has_mesh = matches!(o.data, ObjectData::Mesh(_));
            o.empty_display_size = 0.2 * self.scale;
            if has_mesh {
                self.nodes[n].shows.clear();
            }
            self.place(n, o, &called);
            let me = self.nodes[n].object.clone().unwrap();
            if has_mesh {
                self.finish_shape(n, &me);
            }
            for data in rest {
                let mut c = Object::new(data);
                c.parent = Some(me.clone());
                c.set_rotation(self.axes.q);
                let label = c.data.name().unwrap_or("Extra").to_string();
                self.out.doc.add_object(&label, c);
            }
            for t in instances {
                let mut c = Object::new(ObjectData::Mesh(mesh.clone().unwrap()));
                c.parent = Some(me.clone());
                (c.location, c.scale) = (self.axes.point(t.0), self.axes.scaling(t.2));
                c.set_rotation(self.axes.rotation(t.1));
                let made = self.out.doc.add_object(&called, c);
                self.finish_shape(n, &made);
            }
        }
        for k in 0..self.skeletons.len() {
            self.finish_skeleton(k);
        }
        // moving a character takes everything along
        if let Some(s) = self.skeletons.first().filter(|_| self.vrm.is_some()) {
            for (_, o) in self.out.doc.objects.iter_mut().filter(|(n, o)| **n != s.object && o.parent.is_none()) {
                Arc::make_mut(o).parent = Some(s.object.clone());
            }
        }
        if let Some(c) = self.out.doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Camera(_))).map(|c| c.0.clone()) {
            self.out.doc.scene_mut().camera = Some(c);
        }
    }
    /// Does something visible hang below this node?
    fn leads_somewhere(&self, n: usize) -> bool {
        let mut stack = self.nodes[n].children.clone();
        while let Some(c) = stack.pop() {
            if self.bone(c).is_some() {
                continue;
            }
            let node = &self.nodes[c];
            if !node.is_plain() && node.skin.is_none() {
                return true;
            }
            stack.extend(&node.children);
        }
        false
    }
    fn object_name(&self, n: usize) -> String {
        let j = &self.f.json;
        let node = &self.nodes[n];
        let from = |k: &str, i: Option<usize>| i.map_or("", |i| str_of(&j[k][i]["name"]));
        let name = [node.name(), from("meshes", node.mesh), from("cameras", node.camera())].into_iter().find(|s| !s.is_empty()).unwrap_or("");
        if name.is_empty() { format!("Node_{n}") } else { clean_name(name) }
    }
    /// Add the object that carries a node's transform.
    fn place(&mut self, n: usize, mut o: Object, name: &str) {
        let node = &self.nodes[n];
        if self.animated_nodes.contains(&n) {
            o.rotation_mode = RotationMode::Quaternion;
        }
        (o.location, o.scale) = (self.axes.point(node.t), self.axes.scaling(node.s));
        // the extra turn also swaps which axis is scaled
        if node.post != Quat::IDENTITY {
            o.scale = node.s;
        }
        o.set_rotation(self.axes.rotation(node.r) * node.post);
        if self.bone(n).is_some() {
            // the bone already moves like the node; what is shown sits on it without an own offset
            (o.location, o.scale) = (Vec3::ZERO, Vec3::ONE);
            o.set_rotation(node.post);
        }
        self.attach(n, &mut o);
        if let Some(e) = node.j["extras"].as_object() {
            o.props = e.iter().filter(|(k, v)| *k != "targetNames" && v.to_string().len() < 4096).map(|(k, v)| (k.clone(), v.clone())).collect();
        }
        let name = self.finish_object(n, o, name, false);
        self.nodes[n].object = Some(name.clone());
        if let Some(k) = self.skeletons.iter().position(|s| s.node == Some(n)) {
            self.skeletons[k].object = name;
        }
    }
    /// Set the parent of a node's object.
    pub fn attach(&self, n: usize, o: &mut Object) {
        let me = self.bone(n).is_some();
        let Some(p) = (if me { Some(n) } else { self.nodes[n].parent }) else { return };
        if let Some((k, b)) = self.bone(p) {
            let s = &self.skeletons[k];
            o.parent = Some(s.object.clone());
            o.parent_bone = Some(s.bones[&p].name.clone());
            o.matrix_parent_inverse = Mat4::from_translation(Vec3::NEG_Y * b.length) * b.turn.inverse() * self.axes.matrix().inverse();
        } else if let Some(parent) = &self.nodes[p].object {
            o.parent = Some(parent.clone());
            o.matrix_parent_inverse = Mat4::from_quat(self.nodes[p].post.inverse());
        }
    }
    fn finish_object(&mut self, n: usize, mut o: Object, name: &str, shape: bool) -> String {
        (o.hide_viewport, o.hide_render) = (self.nodes[n].hidden, self.nodes[n].hidden);
        let made = self.out.doc.add_object(name, o);
        if shape {
            self.finish_shape(n, &made);
        }
        made
    }
    /// Shape key values, and the note that this object shows the node's mesh.
    fn finish_shape(&mut self, n: usize, object: &str) {
        let node = &mut self.nodes[n];
        node.shows.push(object.into());
        let own = list(&node.j["weights"]);
        let weights = if own.is_empty() { list(&self.f.json["meshes"][node.mesh.unwrap_or(usize::MAX)]["weights"]) } else { own };
        let keys: Vec<String> = self.out.doc.mesh_of(object).map(|m| m.shape_keys.iter().skip(1).map(|k| k.name.clone()).collect()).unwrap_or_default();
        let o = self.out.doc.object_mut(object).expect("just made");
        o.shape_keys = keys.into_iter().enumerate().map(|(i, k)| (k, weights.get(i).map_or(0.0, |w| num(w, 0.0)))).collect();
    }

    /// Copies from EXT_mesh_gpu_instancing.
    fn instances(&mut self, n: usize) -> Vec<(Vec3, Quat, Vec3)> {
        const MOST: usize = 20_000;
        let a = &self.nodes[n].j["extensions"]["EXT_mesh_gpu_instancing"]["attributes"];
        if !a.is_object() || self.nodes[n].mesh.is_none() {
            return vec![];
        }
        let f = self.f;
        let read = |k: &str| index(&a[k]).map(|i| f.accessor(i).and_then(|a| if a.count > MOST * 10 { Err(Error::invalid("too many copies")) } else { a.floats(f, [0.0f32; 4]) }));
        let mut parts: [Vec<[f32; 4]>; 3] = Default::default();
        for (p, k) in parts.iter_mut().zip(["TRANSLATION", "ROTATION", "SCALE"]) {
            match read(k) {
                Some(Ok(v)) => *p = v,
                Some(Err(e)) => self.warn(format!("copies of a mesh cannot be read: {e}")),
                None => {}
            }
        }
        let count = parts.iter().map(|p| p.len()).max().unwrap_or(0);
        if count > MOST {
            self.warn(format!("a mesh is copied {count} times; only the first {MOST} copies were made"));
        }
        (0..count.min(MOST)).map(|i| {
            let get = |k: usize, d: [f32; 4]| parts[k].get(i).copied().filter(|v| v.iter().all(|x| x.is_finite())).unwrap_or(d);
            let q = Quat::from_array(get(1, [0.0, 0.0, 0.0, 1.0]));
            (Vec3::from_slice(&get(0, [0.0; 4])), if q.length_squared() > 1e-12 { q.normalize() } else { Quat::IDENTITY }, Vec3::from_slice(&get(2, [1.0; 4])))
        }).collect()
    }

    fn camera_data(&mut self, i: usize) -> Option<ObjectData> {
        let j = &self.f.json["cameras"][i];
        let mut c = Camera::default();
        let name = if str_of(&j["name"]).is_empty() { "Camera".into() } else { clean_name(str_of(&j["name"])) };
        let lens = if str_of(&j["type"]) == "orthographic" {
            let o = &j["orthographic"];
            c.kind = CameraKind::Ortho;
            c.ortho_scale = 2.0 * num(&o["xmag"], 1.0).abs().max(num(&o["ymag"], 1.0).abs()).max(1e-4) * self.scale;
            o
        } else {
            let p = &j["perspective"];
            let half = (num(&p["yfov"], 0.8).clamp(0.001, 3.1) * 0.5).tan();
            match num(&p["aspectRatio"], 0.0) {
                // the picture's own shape decides, as in Blender
                a if a >= 1.0 => c.lens = c.sensor_width * 0.5 / (half * a),
                a if a > 0.0 => c.lens = c.sensor_width * 0.5 / half,
                _ => {
                    c.sensor_fit = SensorFit::Vertical;
                    c.lens = c.sensor_height * 0.5 / half;
                }
            }
            p
        };
        c.clip_start = (num(&lens["znear"], 0.1) * self.scale).max(1e-4);
        c.clip_end = (num(&lens["zfar"], 10_000.0) * self.scale).max(c.clip_start * 1.01);
        Some(ObjectData::Camera(self.out.doc.add_camera(&name, c)))
    }

    /// The standard counts in candela and lux, but many web scenes use small made-up numbers.
    fn lights_are_physical(&mut self) -> bool {
        let j = &self.f.json;
        let lights = list(&j["extensions"]["KHR_lights_punctual"]["lights"]);
        let maker = str_of(&j["asset"]["generator"]);
        let physical = maker.contains("Blender") || maker.contains("Genga") || lights.iter().any(|l| num(&l["intensity"], 1.0) >= 100.0);
        if !physical && !lights.is_empty() {
            self.warn("the lights have no real-world brightness; they were made as bright as web viewers show them. Change \"energy\" if they are off".into());
        }
        physical
    }
    fn light_data(&mut self, i: usize, physical: bool) -> Option<ObjectData> {
        let j = &self.f.json["extensions"]["KHR_lights_punctual"]["lights"][i];
        let kind = match str_of(&j["type"]) {
            "directional" => LightKind::Sun,
            "spot" => LightKind::Spot,
            "point" => LightKind::Point,
            _ => return None,
        };
        let mut l = Light { kind, color: nums(&j["color"]).unwrap_or([1.0; 3]).map(|c| c.clamp(0.0, 1e6)), shadow_soft_size: 0.0, angle: 0.0, ..Default::default() };
        l.energy = light_energy(kind, num(&j["intensity"], 1.0).clamp(0.0, 1e12), physical, self.scale);
        if kind == LightKind::Spot {
            let outer = num(&j["spot"]["outerConeAngle"], std::f32::consts::FRAC_PI_4).clamp(0.001, 1.57);
            let inner = num(&j["spot"]["innerConeAngle"], 0.0).clamp(0.0, outer);
            l.spot_size = outer * 2.0;
            l.spot_blend = 1.0 - inner / outer;
        }
        let name = if str_of(&j["name"]).is_empty() { "Light".into() } else { clean_name(str_of(&j["name"])) };
        Some(ObjectData::Light(self.out.doc.add_light(&name, l)))
    }
}

/// Candela or lux to watts. 683 lumens are one watt of green light, the definition Blender uses.
pub fn light_energy(kind: LightKind, intensity: f32, physical: bool, scale: f32) -> f32 {
    let watts = if physical { intensity / 683.0 } else { intensity };
    if kind == LightKind::Sun { watts } else { watts * 4.0 * std::f32::consts::PI * scale * scale }
}
