//! Meshes, their layers of data, vertex groups and shape keys.

use super::*;
use bytemuck::cast_slice;

/// Numbers of the kinds of layers.
mod kind {
    pub const WEIGHTS: i32 = 2;
    pub const FLOAT: i32 = 10;
    pub const INT: i32 = 11;
    pub const INT2: i32 = 46;
    pub const COLOR: i32 = 47;
    pub const FLOAT3: i32 = 48;
    pub const FLOAT2: i32 = 49;
    pub const BOOL: i32 = 50;
}

/// The layers of the points, edges, faces or corners of a mesh.
#[derive(Default)]
struct Layers(Vec<(i32, String, To, bool)>);
impl Layers {
    fn add(&mut self, w: &mut Write, kind: i32, name: &str, bytes: &[u8]) {
        if !self.0.iter().any(|l| l.1 == name) && !bytes.is_empty() {
            let to = w.o.raw(bytes);
            self.0.push((kind, name.into(), to, false));
        }
    }
    fn write(self, w: &mut Write, r: &mut Rec, field: &str) {
        let size = |k: i32| match k { kind::WEIGHTS | kind::COLOR => 16, kind::FLOAT3 => 12, kind::INT2 | kind::FLOAT2 => 8, kind::BOOL => 1, _ => 4 };
        // layers of one kind stand together, as Blender keeps them
        let mut all = self.0;
        all.sort_by_key(|l| l.0);
        let mut at = 0;
        let recs: Vec<Rec> = all.iter().map(|l| {
            let mut c = w.o.rec("CustomDataLayer");
            let active = all.iter().filter(|o| o.0 == l.0).position(|o| o.3).unwrap_or(0);
            c.set("type", l.0).set("name", l.1.as_str()).set("data", l.2).set("offset", at);
            for f in ["active", "active_rnd", "active_clone", "active_mask"] {
                c.set(f, active);
            }
            at += size(l.0);
            c
        }).collect();
        let to = w.o.array(&recs);
        r.set(&format!("{field}.layers"), to).set(&format!("{field}.totlayer"), recs.len()).set(&format!("{field}.maxlayer"), recs.len()).set(&format!("{field}.totsize"), at);
        for i in 0..53 {
            r.set(&format!("{field}.typemap[{i}]"), all.iter().position(|l| l.0 == i).map_or(-1, |p| p as i32));
        }
    }
}

impl Write {
    pub fn mesh(&mut self, name: &str) {
        let m = self.doc.meshes[name].clone();
        let mut r = self.start(Kind::Mesh, name, "Mesh", "ME");
        r.set("totvert", m.vert_count()).set("totedge", m.edges.len()).set("totpoly", m.face_count()).set("totloop", m.corner_verts.len());
        let [mut v, mut e, mut f, mut c] = [(); 4].map(|_| Layers::default());
        v.add(self, kind::FLOAT3, "position", cast_slice(&m.positions));
        e.add(self, kind::INT2, ".edge_verts", cast_slice(&m.edges));
        c.add(self, kind::INT, ".corner_vert", cast_slice(&m.corner_verts));
        c.add(self, kind::INT, ".corner_edge", cast_slice(&m.corner_edges));
        if m.face_count() > 0 {
            let to = self.o.raw(cast_slice(&m.face_offsets));
            r.set("poly_offset_indices", to);
        }
        f.add(self, kind::INT, "material_index", cast_slice(&m.face_material));
        // what is not smooth is sharp
        let flat: Vec<u8> = (0..m.face_count()).map(|i| (m.face_smooth.get(i).copied().unwrap_or(0) == 0) as u8).collect();
        if flat.contains(&1) {
            f.add(self, kind::BOOL, "sharp_face", &flat);
        }
        e.add(self, kind::BOOL, "sharp_edge", &m.edge_sharp);
        e.add(self, kind::BOOL, ".uv_seam", &m.edge_seam);
        e.add(self, kind::FLOAT, "crease_edge", cast_slice(&m.edge_crease));
        e.add(self, kind::FLOAT, "bevel_weight_edge", cast_slice(&m.edge_bevel_weight));
        c.add(self, kind::FLOAT3, "custom_normal", cast_slice(&m.corner_normals));
        for (i, u) in m.uv_maps.iter().enumerate() {
            c.add(self, kind::FLOAT2, cut(&u.name, 63), cast_slice(&u.data));
            if let Some(l) = c.0.last_mut().filter(|l| l.0 == kind::FLOAT2) {
                l.3 = i == m.active_uv;
            }
        }
        for a in &m.colors {
            let to = if a.domain == Domain::Corner { &mut c } else { &mut v };
            to.add(self, kind::COLOR, cut(&a.name, 63), cast_slice(&a.data));
        }
        if let Some(a) = m.colors.get(m.active_color).or(m.colors.first()) {
            let to = self.o.text(cut(&a.name, 63));
            r.set("active_color_attribute", to);
            let to = self.o.text(cut(&a.name, 63));
            r.set("default_color_attribute", to);
        }
        for a in &m.attributes {
            let to = match a.domain {
                Domain::Point => &mut v,
                Domain::Edge => &mut e,
                Domain::Face => &mut f,
                Domain::Corner => &mut c,
            };
            let name = cut(&a.name, 63);
            match &a.data {
                AttributeData::Float(d) => to.add(self, kind::FLOAT, name, cast_slice(d)),
                AttributeData::Int(d) => to.add(self, kind::INT, name, cast_slice(d)),
                AttributeData::Vector(d) => to.add(self, kind::FLOAT3, name, cast_slice(d)),
                AttributeData::Color(d) => to.add(self, kind::COLOR, name, cast_slice(d)),
            }
        }
        if !m.deform.is_empty() {
            let mut rows: Vec<u8> = Vec::with_capacity(m.vert_count() * 16);
            for i in 0..m.vert_count() {
                let w = m.deform.of(i);
                // group and weight stand next to each other here as there
                let to = if w.is_empty() { To(0) } else { self.o.rows("MDeformWeight", w.len(), cast_slice(w)) };
                rows.extend(to.0.to_le_bytes());
                rows.extend((w.len() as i32).to_le_bytes());
                rows.extend([0; 4]);
            }
            let to = self.o.rows("MDeformVert", m.vert_count(), &rows);
            v.0.push((kind::WEIGHTS, String::new(), to, false));
        }
        v.write(self, &mut r, "vdata");
        e.write(self, &mut r, "edata");
        f.write(self, &mut r, "pdata");
        c.write(self, &mut r, "ldata");

        let groups = m.vertex_groups.iter().map(|n| { let mut g = self.o.rec("bDeformGroup"); g.set("name", n.as_str()); g }).collect();
        self.o.list(&mut r, "vertex_group_names", groups);
        r.set("vertex_group_active_index", !m.vertex_groups.is_empty());
        let slots = self.slots(&m.materials);
        r.set("mat", slots).set("totcol", m.materials.len());
        let key = self.o.rec("Key");
        if !m.shape_keys.is_empty() {
            r.set("key", key.address);
        }
        self.o.id(b"ME", &r);
        if !m.shape_keys.is_empty() {
            self.shape_keys(key, r.address, name, &m);
        }
    }

    /// The values of shape keys belong to the mesh in Blender and to the object in Genga.
    fn shape_keys(&mut self, mut r: Rec, from: To, mesh: &str, m: &Mesh) {
        let users: Vec<String> = self.doc.objects.iter().filter(|(_, o)| matches!(&o.data, ObjectData::Mesh(n) if n == mesh)).map(|o| o.0.clone()).collect();
        let values = users.first().map(|u| self.doc.objects[u].shape_keys.clone()).unwrap_or_default();
        if users.iter().skip(1).any(|u| self.doc.objects[u].shape_keys != values) {
            self.lacks("shape keys with other values than another object with the same mesh, which Blender cannot; use object.single_user first", &users[1]);
        }
        let first = m.shape_keys[0].positions == m.positions;
        let mut all = vec![];
        let base = ShapeKey { name: "Basis".into(), positions: m.positions.clone() };
        for (i, k) in (!first).then_some(&base).into_iter().chain(&m.shape_keys).enumerate() {
            let data = self.o.raw(cast_slice(&k.positions));
            let mut b = self.o.rec("KeyBlock");
            b.set("name", k.name.as_str()).set("totelem", k.positions.len()).set("uid", i + 1).set("data", data).set("curval", if i == 0 { 0.0 } else { values.get(&k.name).copied().unwrap_or(0.0) });
            b.set("pos", i as f32 * 0.1).set("slidermin", -10.0).set("slidermax", 10.0);
            all.push(b);
        }
        let n = self.ids[&(Kind::Mesh, mesh.to_string())].1.clone();
        r.set("id.name", &format!("KE{n}")).set("refkey", all[0].address).set("from", from).set("totkey", all.len()).set("uidgen", all.len() + 1).set("elemstr", "\u{3}\u{4}");
        if let Some(u) = users.first() {
            let a = self.anim(Kind::Object, u, anim::Side::Keys);
            r.set("adt", a);
        }
        self.o.list(&mut r, "block", all);
        self.o.id(b"KE", &r);
    }
}
