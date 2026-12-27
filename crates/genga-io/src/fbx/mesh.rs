//! Meshes with skins and shape keys.

use super::*;
use crate::build::Polygons;

/// How one layer (normals, UVs, colours...) finds the value of a corner.
struct Layer {
    by: By,
    /// numbers into the values, when they are not in order
    index: Vec<i32>,
}
#[derive(Clone, Copy, PartialEq)]
enum By {
    Corner,
    Vertex,
    Face,
    Edge,
    All,
}
impl Layer {
    fn of(t: &Tree, r: &Record, index: &str) -> Result<Layer> {
        let by = match &*r.child_text("MappingInformationType") {
            "ByVertice" | "ByVertex" => By::Vertex,
            "ByPolygon" => By::Face,
            "ByEdge" => By::Edge,
            "AllSame" => By::All,
            _ => By::Corner,
        };
        let direct = r.child_text("ReferenceInformationType") == "Direct";
        Ok(Layer { by, index: if direct { vec![] } else { t.ints(r.child(index))? } })
    }
    /// Place of the value for a corner of a face, or `None` when the file has none.
    fn at(&self, corner: usize, vertex: usize, face: usize) -> Option<usize> {
        let k = match self.by {
            By::Corner => corner,
            By::Vertex => vertex,
            By::Face => face,
            By::All => 0,
            By::Edge => return None,
        };
        if self.index.is_empty() { Some(k) } else { self.index.get(k).and_then(|i| usize::try_from(*i).ok()) }
    }
}

impl Import<'_, '_> {
    /// The geometry `g` as the node `node` shows it. `None` when it has nothing to show.
    pub fn shape(&mut self, g: i64, node: i64, materials: &[Option<String>]) -> Option<usize> {
        let s = self.s;
        let r = s.items[&node].rec;
        let v = |n: &str, d: f64| s.vector(r, n).unwrap_or(DVec3::splat(d));
        let extra = DMat4::from_scale_rotation_translation(v("GeometricScaling", 1.0), turned(v("GeometricRotation", 0.0), RotationMode::Xyz), v("GeometricTranslation", 0.0)).as_mat4();
        let key = (g, extra.to_cols_array().map(f32::to_bits));
        if let Some(k) = self.shape_of.get(&key) {
            return *k;
        }
        let name = s.items[&g].name.clone();
        let label = if name.is_empty() { s.items[&node].name.clone() } else { name };
        let made = match self.read_mesh(g, &label, materials) {
            Ok(Some((mut mesh, skin, keys))) => {
                let values = keys.iter().filter_map(|(c, t)| Some((t.key.clone(), t.weight(s.items[c].rec.child("DeformPercent").and_then(|p| p.float(0)).or(s.number(s.items[c].rec, "DeformPercent"))? as f32)))).filter(|v| v.1 != 0.0 && v.1.is_finite()).collect();
                move_mesh(&mut mesh, &Affine3A::from_mat4(extra));
                self.shapes.push(Shape { name: label, mesh, skin, values });
                let k = self.shapes.len() - 1;
                for (channel, target) in keys {
                    self.channels.entry(channel).or_default().push(Target { shape: k, ..target });
                }
                Some(k)
            }
            Ok(None) => None,
            Err(e) => {
                self.warn(format!("mesh \"{label}\" was left out: {e}"));
                None
            }
        };
        self.shape_of.insert(key, made);
        made
    }

    #[allow(clippy::type_complexity)]
    fn read_mesh(&mut self, g: i64, label: &str, materials: &[Option<String>]) -> Result<Option<(Mesh, Option<Skin>, Vec<(i64, Target)>)>> {
        let (s, t) = (self.s, self.s.tree);
        let r = s.items[&g].rec;
        let flat = t.floats(r.child("Vertices"))?;
        let positions: Vec<Vec3> = flat.chunks_exact(3).map(|c| Vec3::from_slice(c)).map(|v| if v.is_finite() { v } else { Vec3::ZERO }).collect();
        if positions.is_empty() {
            return Ok(None);
        }
        // the last corner of each polygon is stored as -1 - vertex
        let raw = t.ints(r.child("PolygonVertexIndex"))?;
        let mut faces = Polygons { offsets: vec![0], corners: Vec::with_capacity(raw.len()) };
        for v in &raw {
            faces.corners.push(if *v < 0 { !*v } else { *v } as u32);
            if *v < 0 {
                faces.offsets.push(faces.corners.len() as u32);
            }
        }
        faces.corners.truncate(*faces.offsets.last().unwrap() as usize);
        let n = positions.len();
        // corner of the mesh -> corner and face of the file
        let mut from: Vec<u32> = vec![];
        let mut face_from: Vec<u32> = vec![];
        let mut lines: Vec<[u32; 2]> = vec![];
        let bad = (0..faces.len()).filter(|f| faces.is_bad(*f, n)).count();
        let mut kept = Polygons { offsets: vec![0], corners: vec![] };
        if bad > 0 {
            let mut lost = 0;
            for f in 0..faces.len() {
                let range = faces.offsets[f] as usize..faces.offsets[f + 1] as usize;
                if !faces.is_bad(f, n) {
                    kept.corners.extend_from_slice(&faces.corners[range.clone()]);
                    kept.offsets.push(kept.corners.len() as u32);
                    from.extend(range.map(|c| c as u32));
                    face_from.push(f as u32);
                } else if let [a, b] = faces.corners[range] {
                    // edges without a face are written as polygons with two corners
                    if (a as usize) < n && (b as usize) < n && a != b {
                        lines.push([a, b]);
                    }
                } else {
                    lost += 1;
                }
            }
            if lost > 0 {
                self.warn(format!("mesh \"{label}\": {lost} faces that use a vertex twice or that does not exist were left out"));
            }
        } else {
            kept = faces.clone();
        }
        let corner = |c: usize| if bad > 0 { from[c] as usize } else { c };
        let face = |f: usize| if bad > 0 { face_from[f] as usize } else { f };
        let mut m = build::mesh(positions, kept, &lines);
        m.materials = materials.to_vec();
        let owner: Vec<u32> = (0..m.face_count()).flat_map(|f| std::iter::repeat_n(f as u32, m.face_range(f).len())).collect();
        let read = |l: &Layer, c: usize| l.at(corner(c), m.corner_verts[c] as usize, face(owner[c] as usize));

        // ---- the edges of the file, as corners that start them
        let edges = t.ints(r.child("Edges"))?;
        let mut corner_of: Vec<u32> = vec![];
        if bad > 0 {
            corner_of = vec![u32::MAX; raw.len()];
            from.iter().enumerate().for_each(|(new, old)| corner_of[*old as usize] = new as u32);
        }
        let edge_of = |i: usize| -> Option<usize> {
            let c = usize::try_from(*edges.get(i)?).ok()?;
            let c = if bad > 0 { *corner_of.get(c)? as usize } else { c };
            m.corner_edges.get(c).map(|e| *e as usize)
        };
        let mut edge_sharp: Vec<u8> = vec![];
        let mut face_smooth: Vec<u8> = vec![];
        if let Some(l) = r.child("LayerElementSmoothing") {
            let layer = Layer::of(t, l, "")?;
            let v = t.ints(l.child("Smoothing"))?;
            if layer.by == By::Edge {
                edge_sharp = vec![0; m.edge_count()];
                for (i, _) in v.iter().enumerate().filter(|v| *v.1 == 0) {
                    if let Some(e) = edge_of(i) {
                        edge_sharp[e] = 1;
                    }
                }
                face_smooth = vec![1; m.face_count()];
            } else if layer.by == By::Face {
                // bits: faces that share one are smooth towards each other
                face_smooth = (0..m.face_count()).map(|f| (v.get(face(f)).copied().unwrap_or(0) != 0) as u8).collect();
                let mut first = vec![0i32; m.edge_count()];
                let mut seen = vec![false; m.edge_count()];
                let mut sharp = vec![0u8; m.edge_count()];
                for c in 0..m.corner_count() {
                    let e = m.corner_edges[c] as usize;
                    let bits = v.get(face(owner[c] as usize)).copied().unwrap_or(0);
                    if seen[e] {
                        sharp[e] |= (first[e] & bits == 0) as u8;
                    } else {
                        (seen[e], first[e]) = (true, bits);
                    }
                }
                edge_sharp = sharp;
            }
        }
        let mut crease: Vec<f32> = vec![];
        if let Some(l) = r.child("LayerElementEdgeCrease") {
            for (i, v) in t.floats(l.child("EdgeCrease"))?.iter().enumerate().filter(|v| *v.1 > 0.0) {
                if let Some(e) = edge_of(i) {
                    crease.resize(m.edge_count(), 0.0);
                    crease[e] = v.min(1.0);
                }
            }
        }

        // ---- per corner
        let mut uv_maps: Vec<UvMap> = vec![];
        for l in r.all("LayerElementUV") {
            let layer = Layer::of(t, l, "UVIndex")?;
            let v = t.floats(l.child("UV"))?;
            let name = l.child_text("Name");
            let name = unique_name(if name.is_empty() { "UVMap" } else { &name }, |n| uv_maps.iter().any(|u| u.name == n));
            let data = (0..m.corner_count()).map(|c| read(&layer, c).and_then(|i| Some(vec2(*v.get(i * 2)?, *v.get(i * 2 + 1)?))).filter(|v| v.is_finite()).unwrap_or(Vec2::ZERO)).collect();
            uv_maps.push(UvMap { name, data });
        }
        let mut colors: Vec<ColorAttribute> = vec![];
        for l in r.all("LayerElementColor") {
            let layer = Layer::of(t, l, "ColorIndex")?;
            let v = t.floats(l.child("Colors"))?;
            let name = l.child_text("Name");
            let name = unique_name(if name.is_empty() { "Color" } else { &name }, |n| colors.iter().any(|u| u.name == n));
            let data = (0..m.corner_count()).map(|c| {
                let x = read(&layer, c).and_then(|i| v.get(i * 4..i * 4 + 4)).unwrap_or(&[1.0; 4]);
                let f = |k: usize| if x[k].is_finite() { color::srgb_to_linear(x[k]) } else { 1.0 };
                [f(0), f(1), f(2), if x[3].is_finite() { x[3] } else { 1.0 }]
            }).collect();
            colors.push(ColorAttribute { name, domain: Domain::Corner, data });
        }
        let mut face_material: Vec<u32> = vec![];
        if let Some(l) = r.child("LayerElementMaterial") {
            let layer = Layer::of(t, l, "Materials")?;
            // here the numbers are the values, whatever the file calls them
            let v = t.ints(l.child("Materials"))?;
            if layer.by == By::Face && v.iter().any(|x| *x > 0) {
                face_material = (0..m.face_count()).map(|f| v.get(face(f)).copied().unwrap_or(0).clamp(0, 32767) as u32).collect();
            } else if let Some(x) = v.first().filter(|x| **x > 0) {
                face_material = vec![(*x).min(32767) as u32; m.face_count()];
            }
        }
        let mut normals: Vec<Vec3> = vec![];
        if let Some(l) = r.child("LayerElementNormal") {
            let layer = Layer::of(t, l, "NormalsIndex")?;
            let v = t.floats(l.child("Normals"))?;
            normals = (0..m.corner_count()).map_while(|c| {
                let i = read(&layer, c)?;
                Some(Vec3::from_slice(v.get(i * 3..i * 3 + 3)?))
            }).collect();
        }
        m.uv_maps = uv_maps;
        m.colors = colors;
        if face_material.iter().any(|x| *x > 0) {
            m.face_material = face_material.into();
        }
        if !crease.is_empty() {
            m.edge_crease = crease.into();
        }
        if face_smooth.contains(&1) {
            m.face_smooth = face_smooth.into();
        }
        if edge_sharp.contains(&1) {
            m.edge_sharp = edge_sharp.into();
        }
        if normals.len() == m.corner_count() && !normals.is_empty() {
            let flat = m.face_normals();
            let normals = normals.into_iter().enumerate().map(|(c, n)| n.try_normalize().filter(|n| n.is_finite()).unwrap_or(flat[owner[c] as usize])).collect();
            build::set_normals(&mut m, normals);
        }
        let skin = self.skin(g, label, &mut m)?;
        let keys = self.shape_keys(g, &mut m)?;
        Ok(Some((m, skin, keys)))
    }

    fn skin(&mut self, g: i64, label: &str, m: &mut Mesh) -> Result<Option<Skin>> {
        let (s, t) = (self.s, self.s.tree);
        let n = m.vert_count();
        let mut joints = vec![];
        let mut rows: Vec<Vec<VertWeight>> = vec![vec![]; n];
        for (skin, _) in s.under(g, "Deformer").filter(|d| d.1.sub == "Skin") {
            for (id, c) in s.under(skin, "Deformer").filter(|d| d.1.sub == "Cluster") {
                let Some(node) = s.under(id, "Model").next().and_then(|x| self.node_of.get(&x.0)) else {
                    self.warn(format!("mesh \"{label}\": the bone \"{}\" is missing", c.name));
                    continue;
                };
                let bind = <[f64; 16]>::try_from(t.doubles(c.rec.child("Transform"))?).map(|m| DMat4::from_cols_array(&m).as_mat4());
                let (index, weight) = (t.ints(c.rec.child("Indexes"))?, t.floats(c.rec.child("Weights"))?);
                let group = joints.len() as u32;
                joints.push((*node, bind.ok().filter(|m| m.is_finite()).unwrap_or(Mat4::IDENTITY)));
                m.vertex_groups.push(c.name.clone());
                for (v, w) in index.iter().zip(&weight).filter(|(_, w)| w.is_finite() && **w > 0.0) {
                    if let Some(r) = usize::try_from(*v).ok().and_then(|v| rows.get_mut(v)) {
                        r.push(VertWeight { group, weight: *w });
                    }
                }
            }
        }
        if joints.is_empty() {
            return Ok(None);
        }
        // the weights of a vertex need not add up to 1 in files; Blender's groups hold 0..1
        for r in &mut rows {
            let sum: f32 = r.iter().map(|w| w.weight).sum();
            if sum > 1.0 + 1e-4 {
                r.iter_mut().for_each(|w| w.weight /= sum);
            }
        }
        m.deform = Deform::from_rows(&rows);
        Ok(Some(Skin { joints }))
    }

    /// Returns which channel of the file moves which key.
    fn shape_keys(&mut self, g: i64, m: &mut Mesh) -> Result<Vec<(i64, Target)>> {
        let (s, t) = (self.s, self.s.tree);
        let mut out: Vec<(i64, Target)> = vec![];
        for (blend, _) in s.under(g, "Deformer").filter(|d| d.1.sub == "BlendShape") {
            for (channel, c) in s.under(blend, "Deformer").filter(|d| d.1.sub == "BlendShapeChannel") {
                let mut shapes: Vec<(f32, &Item)> = s.under(channel, "Geometry").map(|g| (100.0, g.1)).collect();
                let full = t.floats(c.rec.child("FullWeights"))?;
                // as many as the shape has vertices: Blender writes how much each vertex takes part
                let each = shapes.len() == 1 && full.len() > 1;
                if !each {
                    shapes.iter_mut().zip(&full).for_each(|(s, f)| s.0 = *f);
                    shapes.retain(|s| s.0.is_finite() && s.0 > 0.0);
                    shapes.sort_by(|a, b| a.0.total_cmp(&b.0));
                    shapes.dedup_by(|a, b| a.0 == b.0);
                }
                let steps: Vec<f32> = shapes.iter().map(|s| s.0).collect();
                // names like "Head.smile" repeat the mesh
                let short = c.name.rsplit('.').next().filter(|n| !n.is_empty()).unwrap_or(&c.name);
                let short = if short.chars().all(|c| c.is_ascii_digit()) { &c.name } else { short };
                for (step, (_, shape)) in shapes.iter().enumerate() {
                    if m.shape_keys.is_empty() {
                        m.shape_keys.push(ShapeKey { name: "Basis".into(), positions: m.positions.clone() });
                    }
                    let mut p = m.positions.to_vec();
                    let (index, moves) = (t.ints(shape.rec.child("Indexes"))?, t.floats(shape.rec.child("Vertices"))?);
                    for (k, (v, d)) in index.iter().zip(moves.chunks_exact(3)).enumerate() {
                        let d = Vec3::from_slice(d) * if each { full.get(k).map_or(1.0, |f| f / 100.0) } else { 1.0 };
                        if let Some(x) = usize::try_from(*v).ok().and_then(|v| p.get_mut(v)).filter(|_| d.is_finite()) {
                            *x += d;
                        }
                    }
                    let name = if step + 1 < shapes.len() || short.is_empty() { &*shape.name } else { short };
                    let name = unique_name(if name.is_empty() { "Key" } else { name }, |n| m.shape_keys.iter().any(|k| k.name == n));
                    m.shape_keys.push(ShapeKey { name: name.clone(), positions: p.into() });
                    out.push((channel, Target { shape: 0, key: name, steps: steps.clone(), step }));
                }
            }
        }
        Ok(out)
    }
}
