//! Meshes in all their layouts: arrays of `MVert`/`MEdge`/`MPoly`/`MLoop` (up to 3.x), named layers
//! (3.x and 4.x) and the attribute storage of 5.x.

use super::{file::*, *};
use rayon::prelude::*;

/// Named data on points, edges, faces or corners.
struct Layer<'a> {
    name: String,
    domain: Domain,
    what: What,
    bytes: &'a [u8],
    /// one value for all
    single: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Bool,
    Int8,
    Int,
    Short2,
    Int2,
    Float,
    Float2,
    Float3,
    /// sRGB bytes
    ByteColor,
    Color,
    Quaternion,
    Weights,
    /// 2.80 to 3.4: `MLoopUV`
    OldUv,
    Skin,
    Other,
}
impl What {
    /// Numbers of the attribute storage (5.x).
    fn new(n: i64) -> What {
        [What::Bool, What::Int8, What::Short2, What::Int, What::Int2, What::Float, What::Float2, What::Float3, What::Other, What::ByteColor, What::Color, What::Quaternion].get(n as usize).copied().unwrap_or(What::Other)
    }
    /// Numbers of custom data layers; the ones above 9 are also `Attribute.data_type` in Python.
    fn layer(n: i64) -> What {
        match n {
            2 => What::Weights,
            10 | 29 | 30 => What::Float,
            11 => What::Int,
            16 => What::OldUv,
            17 => What::ByteColor,
            36 => What::Skin,
            41 => What::Short2,
            45 => What::Int8,
            46 => What::Int2,
            47 => What::Color,
            48 => What::Float3,
            49 => What::Float2,
            50 => What::Bool,
            52 => What::Quaternion,
            _ => What::Other,
        }
    }
}
fn cast<T: bytemuck::Pod>(b: &[u8]) -> Vec<T> {
    let n = b.len() / size_of::<T>();
    bytemuck::pod_collect_to_vec(&b[..n * size_of::<T>()])
}
impl Layer<'_> {
    fn read<T: bytemuck::Pod>(&self, n: usize) -> Option<Vec<T>> {
        let mut v: Vec<T> = cast(self.bytes);
        if self.single {
            v = vec![*v.first()?; n];
        }
        v.truncate(n);
        (v.len() == n).then_some(v)
    }
    fn floats(&self, n: usize) -> Option<Vec<f32>> {
        (self.what == What::Float).then(|| self.read(n))?
    }
    fn flags(&self, n: usize) -> Option<Vec<u8>> {
        (self.what == What::Bool).then(|| self.read::<u8>(n))?.map(|v| v.into_iter().map(|b| (b != 0) as u8).collect())
    }
    fn vec3(&self, n: usize) -> Option<Vec<Vec3>> {
        (self.what == What::Float3).then(|| self.read::<[f32; 3]>(n))?.map(points)
    }
    fn colors(&self, n: usize) -> Option<Vec<[f32; 4]>> {
        match self.what {
            What::Color => self.read(n),
            What::ByteColor => {
                let f: Vec<f32> = (0..256).map(|i| color::srgb_to_linear(i as f32 / 255.0)).collect();
                self.read::<[u8; 4]>(n).map(|v| v.into_iter().map(|c| [f[c[0] as usize], f[c[1] as usize], f[c[2] as usize], c[3] as f32 / 255.0]).collect())
            }
            _ => None,
        }
    }
}
fn points(v: Vec<[f32; 3]>) -> Vec<Vec3> {
    v.into_iter().map(|p| if p.iter().all(|x| x.is_finite()) { Vec3::from(p) } else { Vec3::ZERO }).collect()
}

fn layers<'a>(m: &At<'a>) -> Vec<Layer<'a>> {
    let mut out = vec![];
    for a in m.sub("attribute_storage").all("dna_attributes").into_iter().take(m.sub("attribute_storage").int("dna_attributes_num").max(0) as usize) {
        let domain = match a.int("domain") {
            0 => Domain::Point,
            1 => Domain::Edge,
            2 => Domain::Face,
            3 => Domain::Corner,
            _ => continue,
        };
        let Some(d) = a.to("data") else { continue };
        let Some(bytes) = d.bytes_at("data") else { continue };
        out.push(Layer { name: a.text_at("name"), domain, what: What::new(a.int("data_type")), bytes, single: a.int("storage_type") == 1 || d.on("is_single", 1) });
    }
    for (field, domain) in [("vdata", Domain::Point), ("edata", Domain::Edge), ("pdata", Domain::Face), ("ldata", Domain::Corner)] {
        let data = m.sub(field);
        for l in data.all("layers").into_iter().take(data.int("totlayer").max(0) as usize) {
            if let Some(bytes) = l.bytes_at("data") {
                let kind = l.int("type");
                let name = match kind {
                    29 => if domain == Domain::Edge { "bevel_weight_edge".into() } else { "bevel_weight_vert".into() },
                    30 => if domain == Domain::Edge { "crease_edge".into() } else { "crease_vert".into() },
                    41 => "custom_normal".into(),
                    _ => l.text("name"),
                };
                out.push(Layer { name, domain, what: What::layer(kind), bytes, single: false });
            }
        }
    }
    out
}

impl Import<'_> {
    /// The mesh at an address as the object `ob` uses it: up to 2.93 the names of vertex groups are
    /// kept on the object.
    pub fn mesh(&mut self, address: u64, ob: &At) -> Option<String> {
        if let Some(n) = self.names.get(&address) {
            return Some(n.clone());
        }
        let (code, m) = self.f.datablock(address)?;
        if &code != b"ME" {
            return None;
        }
        let name = id_name(&m);
        let mut mesh = self.read_mesh(&m, &name, ob);
        mesh.materials = self.slots(&m);
        let n = self.doc.add_mesh(&name, mesh);
        self.names.insert(address, n.clone());
        Some(n)
    }

    fn read_mesh(&mut self, m: &At, name: &str, ob: &At) -> Mesh {
        let n = |k: &str| m.int(k).clamp(0, 1 << 31) as usize;
        let (nv, ne, nf, nc) = (n("totvert"), n("totedge"), n("totpoly"), n("totloop"));
        let layers = layers(m);
        // every point, edge, face and corner takes some bytes of the file; one value for all takes none
        let count = |d: Domain| match d {
            Domain::Point => nv,
            Domain::Edge => ne,
            Domain::Face => nf,
            Domain::Corner => nc,
        };
        let most = [nv, ne, nf, nc].into_iter().max().unwrap_or(0);
        let repeated: usize = layers.iter().filter(|l| l.single).map(|l| count(l.domain).saturating_mul(l.bytes.len().min(64))).fold(0, usize::saturating_add);
        if most > self.f.size() || !self.spend(repeated.saturating_add(most.saturating_mul(48))) {
            self.warn(format!("mesh \"{name}\" is damaged: it claims to have {most} points or faces, more than the file can hold"));
            return Mesh::default();
        }
        let find = |domain: Domain, name: &str| layers.iter().find(|l| l.domain == domain && l.name == name);
        let old_verts = m.rows("mvert", "MVert").filter(|r| r.len() >= nv);
        let old_edges = m.rows("medge", "MEdge").filter(|r| r.len() >= ne);
        let old_faces = m.rows("mpoly", "MPoly").filter(|r| r.len() >= nf);
        let old_corners = m.rows("mloop", "MLoop").filter(|r| r.len() >= nc);
        let unsigned = |v: Vec<i32>| v.into_iter().map(|v| v as u32).collect::<Vec<_>>();

        let positions = find(Domain::Point, "position").and_then(|l| l.vec3(nv)).or_else(|| old_verts.as_ref().map(|r| points(r.floats("co"))));
        let Some(mut positions) = positions else {
            if nv > 0 {
                self.warn(format!("mesh \"{name}\" is damaged: its points are missing"));
            }
            return Mesh::default();
        };
        positions.truncate(nv);
        let ints2 = |l: &Layer| l.read::<[u32; 2]>(ne).filter(|_| l.what == What::Int2);
        let edges = find(Domain::Edge, ".edge_verts").and_then(ints2).or_else(|| old_edges.as_ref().map(|r| unsigned(r.ints("v1")).into_iter().zip(unsigned(r.ints("v2"))).map(|(a, b)| [a, b]).collect()));
        let ints = |l: &Layer, n: usize| l.read::<u32>(n).filter(|_| l.what == What::Int);
        let corner_verts = find(Domain::Corner, ".corner_vert").and_then(|l| ints(l, nc)).or_else(|| old_corners.as_ref().map(|r| unsigned(r.ints("v"))));
        let corner_edges = find(Domain::Corner, ".corner_edge").and_then(|l| ints(l, nc)).or_else(|| old_corners.as_ref().map(|r| unsigned(r.ints("e"))));
        let offsets = match (m.bytes_at("poly_offset_indices"), &old_faces) {
            (Some(b), _) => Some(cast::<u32>(b)).filter(|o| o.len() == nf + 1),
            // faces follow each other without gaps
            (None, Some(r)) => {
                let (start, count) = (r.ints("loopstart"), r.ints("totloop"));
                let mut o: Vec<u32> = start.iter().take(nf).map(|s| *s as u32).collect();
                o.push(start.last().zip(count.last()).map_or(0, |(s, c)| s.wrapping_add(*c) as u32));
                Some(o)
            }
            _ => None,
        };
        let mut out = Mesh { positions: positions.into(), ..Default::default() };
        out.edges = edges.unwrap_or_default().into();
        if nf > 0 {
            match (offsets, corner_verts, corner_edges) {
                (Some(o), Some(v), Some(e)) => {
                    out.face_offsets = o.into();
                    out.corner_verts = v.into();
                    out.corner_edges = e.into();
                }
                _ => self.warn(format!("mesh \"{name}\" is damaged: its faces are missing")),
            }
        }
        if out.validate().is_err() {
            self.warn(format!("mesh \"{name}\" is damaged; its faces were put together again, creases and seams may be lost"));
            out = repaired(&out);
        }
        let (ne, nf, nc) = (out.edges.len(), out.face_count(), out.corner_verts.len());

        // ---- faces
        let slot = find(Domain::Face, "material_index").and_then(|l| l.read::<i32>(nf)).or_else(|| old_faces.as_ref().map(|r| r.ints("mat_nr"))).filter(|v| v.len() == nf);
        if let Some(s) = slot.filter(|s| s.iter().any(|v| *v != 0)) {
            out.face_material = s.into_iter().map(|v| v.clamp(0, 32767) as u32).collect::<Vec<_>>().into();
        }
        let smooth: Vec<u8> = match (&old_faces, find(Domain::Face, "sharp_face").and_then(|l| l.flags(nf))) {
            (Some(r), _) if r.len() == nf => r.ints("flag").into_iter().map(|f| (f & 1) as u8).collect(),
            (_, Some(sharp)) => sharp.into_iter().map(|s| 1 - s).collect(),
            _ => vec![1; nf],
        };
        out.face_smooth = smooth.into();

        // ---- edges
        let edge_flags = old_edges.as_ref().map(|r| r.ints("flag")).filter(|f| f.len() == ne);
        let marked = |names: [&str; 2], bit: i32| -> Buf<u8> {
            let v = names.iter().find_map(|n| find(Domain::Edge, n)).and_then(|l| l.flags(ne)).or_else(|| edge_flags.as_ref().map(|f| f.iter().map(|f| (f & bit != 0) as u8).collect()));
            v.filter(|v| v.contains(&1)).unwrap_or_default().into()
        };
        out.edge_seam = marked(["uv_seam", ".uv_seam"], 4);
        out.edge_sharp = marked(["sharp_edge", ".sharp_edge"], 512);
        let amounts = |name: &str, field: &str| -> Buf<f32> {
            let old = || old_edges.as_ref().map(|r| r.ints(field)).map(|v| v.into_iter().map(|c| (c as u8) as f32 / 255.0).collect::<Vec<_>>());
            find(Domain::Edge, name).and_then(|l| l.floats(ne)).or_else(old).filter(|v| v.len() == ne && v.iter().any(|v| *v != 0.0)).unwrap_or_default().into()
        };
        out.edge_crease = amounts("crease_edge", "crease");
        out.edge_bevel_weight = amounts("bevel_weight_edge", "bweight");

        // ---- up to 4.0 a switch on the mesh told edges by their angle; without it no edge is sharp
        if self.f.version < 401 {
            if m.on("flag", 32) {
                // on top of modifiers that add faces it is the last modifier's work
                if !rig::grows(ob) {
                    sharpen(&mut out, m.f("smoothresh"));
                }
            } else {
                out.edge_sharp = Buf::new();
            }
        }

        // ---- UV maps and colours
        for l in layers.iter().filter(|l| l.domain == Domain::Corner && !l.name.starts_with('.')) {
            let uv = match l.what {
                What::Float2 => l.read::<[f32; 2]>(nc),
                What::OldUv => Some(cast::<[f32; 3]>(l.bytes).into_iter().map(|u| [u[0], u[1]]).collect::<Vec<_>>()).filter(|v| v.len() == nc),
                _ => None,
            };
            if let Some(uv) = uv {
                out.uv_maps.push(UvMap { name: l.name.clone(), data: uv.into_iter().map(|u| if u[0].is_finite() && u[1].is_finite() { Vec2::from(u) } else { Vec2::ZERO }).collect::<Vec<_>>().into() });
            }
        }
        for l in layers.iter().filter(|l| matches!(l.domain, Domain::Corner | Domain::Point) && !l.name.starts_with('.')) {
            if let Some(c) = l.colors(if l.domain == Domain::Corner { nc } else { nv }) {
                out.colors.push(ColorAttribute { name: l.name.clone(), domain: l.domain, data: c.into() });
            }
        }
        let active = |names: Vec<String>, field: &str, kind: What| {
            let want = m.text_at(field);
            names.iter().position(|n| *n == want && !want.is_empty()).or_else(|| {
                // older files: the layer says itself which one is for rendering
                let l = m.sub("ldata").all("layers");
                let l = l.iter().find(|l| What::layer(l.int("type")) == kind)?;
                Some(l.int("active_rnd").max(0) as usize).filter(|i| *i < names.len())
            }).unwrap_or(0)
        };
        let old_uv = if layers.iter().any(|l| l.what == What::OldUv) { What::OldUv } else { What::Float2 };
        out.active_uv = active(out.uv_maps.iter().map(|u| u.name.clone()).collect(), "default_uv_map_attribute", old_uv);
        out.active_color = active(out.colors.iter().map(|u| u.name.clone()).collect(), "default_color_attribute", What::ByteColor);

        // ---- everything else that has a name
        for l in &layers {
            let known = ["position", "material_index", "sharp_face", "sharp_edge", "uv_seam", "crease_edge", "bevel_weight_edge", "custom_normal"];
            if l.name.is_empty() || l.name.starts_with('.') || known.contains(&&*l.name) {
                continue;
            }
            let n = count(l.domain);
            let data = match l.what {
                What::Float => l.floats(n).map(|v| AttributeData::Float(v.into())),
                What::Int => l.read::<i32>(n).map(|v| AttributeData::Int(v.into())),
                What::Int8 => l.read::<i8>(n).map(|v| AttributeData::Int(v.into_iter().map(i32::from).collect::<Vec<_>>().into())),
                What::Bool => l.flags(n).map(|v| AttributeData::Int(v.into_iter().map(i32::from).collect::<Vec<_>>().into())),
                What::Float3 => l.vec3(n).map(|v| AttributeData::Vector(v.into())),
                _ => None,
            };
            if let Some(data) = data {
                out.attributes.push(Attribute { name: l.name.clone(), domain: l.domain, data });
            }
        }
        if let Some(l) = layers.iter().find(|l| l.what == What::Skin) {
            // radius x, radius y, flag
            let r: Vec<f32> = cast::<[f32; 3]>(l.bytes).iter().map(|r| (r[0] + r[1]) * 0.5).collect();
            if r.len() == nv {
                out.attributes.push(Attribute { name: "skin_radius".into(), domain: Domain::Point, data: AttributeData::Float(r.into()) });
            }
        }

        self.weights(m, ob, &mut out, nv);
        self.shape_keys(m, name, &mut out);
        normals::custom(&layers.iter().find(|l| l.name == "custom_normal" && l.domain == Domain::Corner).and_then(|l| match l.what {
            What::Short2 => l.read::<[i16; 2]>(nc).map(normals::Custom::Packed),
            What::Float3 => l.vec3(nc).map(normals::Custom::Free),
            _ => None,
        }).filter(|_| self.f.version >= 401 || m.on("flag", 32)), &mut out);
        out
    }

    fn weights(&mut self, m: &At, ob: &At, out: &mut Mesh, nv: usize) {
        let names = m.list("vertex_group_names");
        let names = if names.is_empty() { ob.list("defbase") } else { names };
        if names.is_empty() {
            return;
        }
        for n in names {
            let n = unique_name(&n.text("name"), |n| out.vertex_groups.iter().any(|g| g == n));
            out.vertex_groups.push(n);
        }
        let count = out.vertex_groups.len() as i32;
        let layer = m.sub("vdata").all("layers").into_iter().find(|l| l.int("type") == 2);
        let Some(rows) = layer.and_then(|l| l.rows("data", "MDeformVert")).or_else(|| m.rows("dvert", "MDeformVert")).filter(|r| r.len() == nv) else { return };
        let all: Vec<Vec<VertWeight>> = (0..nv).into_par_iter().map(|i| {
            // a point is in every group once at most
            let Some(row) = rows.row(i).filter(|r| r.int("totweight") > 0) else { return vec![] };
            let Some(w) = row.rows("dw", "MDeformWeight").map(|w| w.first(row.int("totweight").min(count as i64) as usize)) else { return vec![] };
            w.ints("def_nr").into_iter().zip(w.floats::<1>("weight")).filter(|(g, w)| (0..count).contains(g) && w[0].is_finite()).map(|(g, w)| VertWeight { group: g as u32, weight: w[0].clamp(0.0, 1.0) }).collect()
        }).collect();
        out.deform = Deform::from_rows(&all);
    }

    fn shape_keys(&mut self, m: &At, name: &str, out: &mut Mesh) {
        let Some(key) = m.to("key") else { return };
        let blocks = key.list("block");
        let nv = out.positions.len();
        if !self.spend(blocks.len().saturating_mul(nv * 12)) {
            return;
        }
        let read = |b: &At| b.bytes_at("data").map(|d| points(cast::<[f32; 3]>(d))).filter(|p| p.len() == nv);
        let all: Vec<Option<Vec<Vec3>>> = blocks.iter().map(read).collect();
        let Some(Some(basis)) = all.first().cloned() else { return };
        if key.int("type") == 0 && blocks.len() > 1 {
            self.warn(format!("the shape keys of \"{name}\" are played one after the other in time (\"relative\" is off), which Genga cannot; they are normal shape keys now"));
        }
        for (b, p) in blocks.iter().zip(&all) {
            let Some(p) = p else {
                self.warn(format!("shape key \"{}\" of \"{name}\" is damaged", b.text("name")));
                continue;
            };
            let mut p = p.clone();
            // measured from another key than the first one
            let from = b.int("relative").max(0) as usize;
            if let Some(Some(from)) = all.get(from).filter(|_| from != 0) {
                p.par_iter_mut().zip(from).zip(&basis).for_each(|((p, f), b)| *p += *b - *f);
            }
            let group = b.text("vgroup");
            if let Some(g) = out.vertex_groups.iter().position(|n| *n == group && !group.is_empty()) {
                for (v, p) in p.iter_mut().enumerate() {
                    let w = out.deform.of(v).iter().find(|w| w.group as usize == g).map_or(0.0, |w| w.weight);
                    *p = basis[v] + (*p - basis[v]) * w;
                }
            }
            let n = unique_name(&b.text("name"), |n| out.shape_keys.iter().any(|k| k.name == n));
            out.shape_keys.push(ShapeKey { name: n, positions: p.into() });
        }
        out.positions = basis.into();
    }
}

/// Edges between smooth faces that meet at more than `angle` become sharp.
pub fn sharpen(m: &mut Mesh, angle: f32) {
    let mut sides: Vec<[u32; 2]> = vec![[u32::MAX; 2]; m.edges.len()];
    for f in 0..m.face_count() {
        for c in m.face_offsets[f]..m.face_offsets[f + 1] {
            let s = &mut sides[m.corner_edges[c as usize] as usize];
            if s[0] == u32::MAX { s[0] = f as u32 } else { s[1] = f as u32 }
        }
    }
    let normals: Vec<Vec3> = m.face_normals();
    let limit = angle.cos();
    let mut sharp = if m.edge_sharp.is_empty() { vec![0; m.edges.len()] } else { m.edge_sharp.to_vec() };
    sharp.par_iter_mut().zip(&sides).for_each(|(s, [a, b])| {
        if *b != u32::MAX && normals[*a as usize].dot(normals[*b as usize]) < limit {
            *s = 1;
        }
    });
    m.edge_sharp = if sharp.contains(&1) { sharp.into() } else { Buf::new() };
}

fn repaired(m: &Mesh) -> Mesh {
    let mut p = crate::build::Polygons { offsets: vec![0], corners: vec![] };
    let nv = m.positions.len();
    for w in m.face_offsets.windows(2) {
        let Some(c) = m.corner_verts.get(w[0] as usize..w[1].max(w[0]) as usize) else { continue };
        if c.len() >= 3 && c.iter().all(|v| (*v as usize) < nv) && !(0..c.len()).any(|i| c[i] == c[(i + 1) % c.len()]) {
            p.corners.extend_from_slice(c);
            p.offsets.push(p.corners.len() as u32);
        }
    }
    let loose: Vec<[u32; 2]> = m.edges.iter().filter(|e| e[0] != e[1] && e.iter().all(|v| (*v as usize) < nv)).copied().collect();
    crate::build::mesh(m.positions.to_vec(), p, &loose)
}
