//! Reading meshes, making them from numbers, selecting, taking them apart.

use super::*;
use genga_geo::uv;
use genga_geo::edit::{info, parts};

/// Measure a mesh: number of elements, size, area, volume, whether it is closed, materials, UV maps,
/// vertex groups, shape keys, and problems found (holes, doubles, faces that look inwards...) with the
/// operator that repairs them. Lengths are in world space.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InfoP {
    /// default: the active object
    object: Option<String>,
    /// also list the loose parts, the faces per direction and per material, and the UV islands
    #[serde(default)]
    detail: bool,
}
fn mesh_info(s: &mut Session, p: InfoP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let m = &w.mesh;
    let i = info(m, &w.cx.to_world);
    let mut r = serde_json::to_value(&i)?;
    let o = r.as_object_mut().unwrap();
    o.shift_insert(0, "object".into(), json!(w.object));
    let names = |l: &mut dyn Iterator<Item = &str>| -> Value { l.map(|n| json!(n)).collect() };
    let mut extra = serde_json::Map::new();
    if let Some(p) = &m.primitive {
        extra.insert("primitive".into(), serde_json::to_value(p)?);
    }
    let obj = s.doc.object(&w.object)?;
    if !obj.modifiers.is_empty() {
        extra.insert("modifiers".into(), names(&mut obj.modifiers.iter().map(|m| &*m.name)));
        s.note("these numbers are for the mesh without its modifiers");
    }
    let obj = s.doc.object(&w.object)?;
    extra.insert("materials".into(), w.cx.materials.iter().map(|m| json!(m)).collect());
    extra.insert("uv_maps".into(), names(&mut m.uv_maps.iter().map(|u| &*u.name)));
    if let Some(u) = m.uv_maps.get(m.active_uv).filter(|_| m.uv_maps.len() > 1) {
        extra.insert("active_uv".into(), json!(u.name));
    }
    if !m.colors.is_empty() {
        extra.insert("colors".into(), names(&mut m.colors.iter().map(|c| &*c.name)));
    }
    if !m.vertex_groups.is_empty() {
        let mut n = vec![0usize; m.vertex_groups.len()];
        m.deform.weights.iter().filter(|w| w.weight > 0.0).for_each(|w| n[w.group as usize] += 1);
        extra.insert("groups".into(), m.vertex_groups.iter().zip(n).map(|(g, n)| (g.clone(), json!({ "verts": n }))).collect());
    }
    if !m.shape_keys.is_empty() {
        extra.insert("shape_keys".into(), m.shape_keys[1..].iter().map(|k| (k.name.clone(), json!(obj.shape_keys.get(&k.name).copied().unwrap_or(0.0)))).collect());
    }
    let marked = |n: usize, k: &str, x: &mut serde_json::Map<String, Value>| if n > 0 { x.insert(k.into(), json!(n)); };
    marked(m.edge_seam.iter().filter(|s| **s != 0).count(), "seams", &mut extra);
    marked(m.edge_sharp.iter().filter(|s| **s != 0).count(), "sharp_edges", &mut extra);
    marked(m.edge_crease.iter().filter(|s| **s > 0.0).count(), "creased_edges", &mut extra);
    marked(m.edge_bevel_weight.iter().filter(|s| **s > 0.0).count(), "bevel_weights", &mut extra);
    extra.insert("selected".into(), counts("", m)["selected"].clone());
    if p.detail {
        let t = Topo::new(m);
        let turn = w.cx.to_world.matrix3.inverse().transpose();
        let mut sides = [0usize; 7];
        const NAMES: [(&str, Vec3); 6] = [("top", Vec3::Z), ("bottom", Vec3::NEG_Z), ("front", Vec3::NEG_Y), ("back", Vec3::Y), ("left", Vec3::NEG_X), ("right", Vec3::X)];
        for n in m.face_normals() {
            let n = (turn * n).normalize_or(Vec3::Z);
            sides[NAMES.iter().position(|d| n.dot(d.1) > 0.8659).unwrap_or(6)] += 1;
        }
        extra.insert("facing".into(), NAMES.iter().map(|n| n.0).chain(["slanted"]).zip(sides).filter(|x| x.1 > 0).map(|(k, n)| (k.to_string(), json!(n))).collect());
        if w.cx.materials.len() > 1 {
            let mut n = vec![0usize; w.cx.materials.len()];
            (0..m.face_count()).for_each(|f| if let Some(n) = n.get_mut(m.material_of(f) as usize) { *n += 1 });
            extra.insert("faces_per_material".into(), n.into());
        }
        let list = parts(m, &w.cx.to_world);
        extra.insert("part_list".into(), list.iter().take(50).map(|p| serde_json::to_value(p).unwrap()).collect());
        if list.len() > 50 {
            s.note(format!("\"part_list\" shows the 50 biggest of {} parts", list.len()));
        }
        if !m.uv_maps.is_empty() && m.face_count() > 0 {
            extra.insert("uv".into(), super::uv::layout_info(&t, &uv::active_uv(m), None, w.cx.to_world.to_scale_rotation_translation().0.abs(), 0));
        }
    }
    o.extend(extra);
    if let Some(p) = o.shift_remove("problems") {
        o.insert("problems".into(), p);
    }
    Ok(tidy(r))
}

/// Make a mesh object from points and faces. A face is a list of vertex numbers (from 0), three or
/// more, counter-clockwise seen from outside. The new object becomes the active one.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    #[serde(default = "mesh_name")]
    name: String,
    /// [[x, y, z], ...] around the object's origin
    vertices: Vec<[f32; 3]>,
    /// [[0, 1, 2, 3], ...]
    #[serde(default)]
    faces: Vec<Vec<u32>>,
    /// edges that belong to no face: [[0, 1], ...]
    #[serde(default)]
    edges: Vec<[u32; 2]>,
    /// one [u, v] per face corner, in the order of the faces
    uvs: Option<Vec<[f32; 2]>>,
    /// smooth shading
    #[serde(default)]
    smooth: bool,
    /// name of an existing material
    material: Option<String>,
    /// where the object goes
    location: Option<[f32; 3]>,
    collection: Option<String>,
}
fn mesh_name() -> String {
    "Mesh".into()
}
fn create(s: &mut Session, p: Create) -> Result<Value> {
    if p.vertices.is_empty() {
        return Err(Error::invalid("\"vertices\" is empty; pass at least one [x, y, z]"));
    }
    if let Some(i) = p.vertices.iter().position(|v| v.iter().any(|x| !x.is_finite())) {
        return Err(Error::invalid(format!("vertex {i} is not a valid position")));
    }
    for (i, f) in p.faces.iter().enumerate() {
        if let Some(v) = (1..f.len()).find(|k| f[..*k].contains(&f[*k])) {
            let hint = if v + 1 == f.len() && f[0] == f[v] { "; a face closes by itself, do not repeat the first vertex" } else { "" };
            return Err(Error::invalid(format!("face {i} {f:?} uses vertex {} twice{hint}", f[v])));
        }
    }
    if let Some(e) = p.edges.iter().find(|e| e[0] == e[1]) {
        return Err(Error::invalid(format!("edge {e:?} starts and ends at the same vertex")));
    }
    if let Some(m) = &p.material {
        s.doc.material(m)?;
    }
    if let Some(c) = &p.collection {
        s.doc.collection(c)?;
    }
    let mut m = Mesh::from_polygons(p.vertices.into_iter().map(Vec3::from).collect(), &p.faces, &p.edges)?;
    if let Some(uv) = p.uvs {
        if uv.len() != m.corner_count() {
            return Err(Error::invalid(format!("\"uvs\" has {} entries, but the faces have {} corners together", uv.len(), m.corner_count())));
        }
        uv::set_uv(&mut m, None, uv.into_iter().map(Vec2::from).collect());
    }
    m.set_smooth(p.smooth);
    if let Some(name) = p.material {
        m.materials = vec![Some(name)];
    }
    let i = info(&m, &Affine3A::IDENTITY);
    let name = genga_core::unique_name(&p.name, |n| s.doc.objects.contains_key(n));
    let data = s.doc.add_mesh(&name, m);
    let o = Object { location: p.location.map_or(Vec3::ZERO, Vec3::from), ..Object::new(ObjectData::Mesh(data)) };
    let name = s.doc.add_object(&name, o);
    if let Some(c) = p.collection {
        s.doc.collection_mut(&c)?.objects.push(name.clone());
    }
    s.doc.selection.objects = IndexSet::from([name.clone()]);
    s.doc.selection.active = Some(name.clone());
    Ok(tidy(json!({ "object": name, "verts": i.verts, "edges": i.edges, "faces": i.faces, "size": i.size, "closed": i.closed, "problems": i.problems })))
}

/// Read coordinates: vertices, edges and faces of a selection by number, with positions, face normals
/// and centres. Numbers can be used in selectors such as `{"faces": [3]}`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Data {
    object: Option<String>,
    /// default: what is selected in the mesh, else everything
    select: Option<Select>,
    /// at most this many of each kind (default 100)
    #[serde(default = "hundred")]
    limit: usize,
    /// also UVs and vertex group weights
    #[serde(default)]
    detail: bool,
    #[serde(default)]
    space: Space,
}
fn hundred() -> usize {
    100
}
fn data(s: &mut Session, p: Data) -> Result<Value> {
    let w = Work::new(s, p.object.as_deref(), p.space)?;
    let m = &w.mesh;
    if m.vert_count() == 0 {
        return Ok(json!({ "object": w.object, "verts": {}, "faces": {} }));
    }
    let r = w.region(&p.select, Missing::Any)?;
    let place = |p: Vec3| w.cx.to_world.transform_point3(p);
    let t = Topo::new(m);
    let uv = m.uv_maps.get(m.active_uv).filter(|u| p.detail && u.data.len() == m.corner_count());
    // edges are only worth a line when they are wires or were asked for
    let edges: Vec<u32> = if r.faces.is_empty() { r.edges.clone() } else { r.edges.iter().copied().filter(|e| t.edge_valence(*e) == 0).collect() };
    let mut verts: Vec<u32> = r.verts.clone();
    verts.extend(r.faces.iter().take(p.limit).flat_map(|f| m.face_verts(*f as usize)));
    verts.extend(edges.iter().take(p.limit).flat_map(|e| m.edges[*e as usize]));
    verts.sort_unstable();
    verts.dedup();
    for (what, n) in [("vertices", verts.len()), ("edges", edges.len()), ("faces", r.faces.len())] {
        if n > p.limit {
            s.note(format!("only {} of {n} {what} are listed; raise \"limit\" or narrow \"select\"", p.limit));
        }
    }
    let list = |l: &[u32], f: &dyn Fn(u32) -> Value| -> Value { l.iter().take(p.limit).map(|i| (i.to_string(), f(*i))).collect::<serde_json::Map<_, _>>().into() };
    let normals = m.vert_normals();
    let mut out = json!({ "object": w.object, "space": if p.space == Space::World { "world" } else { "local" } });
    out["verts"] = list(&verts, &|v| {
        let at = json!(place(m.positions[v as usize]));
        if !p.detail {
            return at;
        }
        let mut o = json!({ "position": at, "normal": normals[v as usize] });
        if !m.deform.of(v as usize).is_empty() {
            o["groups"] = m.deform.of(v as usize).iter().map(|w| (m.vertex_groups[w.group as usize].clone(), json!(w.weight))).collect();
        }
        o
    });
    if !edges.is_empty() {
        out["edges"] = list(&edges, &|e| json!(m.edges[e as usize]));
    }
    if !r.faces.is_empty() {
        out["faces"] = list(&r.faces, &|f| {
            let f = f as usize;
            let mut o = json!({ "verts": m.face_verts(f), "normal": m.face_normal_raw(f).normalize_or(Vec3::Z), "center": place(m.face_center(f)) });
            if w.cx.materials.len() > 1 {
                o["material"] = json!(w.cx.materials.get(m.material_of(f) as usize).cloned().flatten());
            }
            if let Some(u) = uv {
                o["uv"] = json!(u.data[m.face_range(f)].to_vec());
            }
            o
        });
    }
    Ok(tidy(out))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kinds {
    #[serde(alias = "vert", alias = "vertices", alias = "points")]
    Verts,
    #[serde(alias = "edge")]
    Edges,
    #[default]
    #[serde(alias = "face")]
    Faces,
}
impl Kinds {
    fn domain(self) -> Domain {
        match self {
            Kinds::Verts => Domain::Point,
            Kinds::Edges => Domain::Edge,
            Kinds::Faces => Domain::Face,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum How {
    #[default]
    Set,
    Add,
    #[serde(alias = "subtract")]
    Remove,
    /// keep only what is in both
    Intersect,
    Toggle,
}
/// Select vertices, edges or faces of a mesh; other mesh operators work on this selection. Returns how
/// many, their numbers when there are few, and their middle.
#[doc = ""]
/// Selectors: "all", "none", "selected", "boundary" (open borders), "nonmanifold", "loose", "seam",
/// "sharp" (marked edges), or one of: {"faces": [0, 4]}, {"edges": [..]}, {"verts": [..]};
/// {"facing": "top"|"bottom"|"front"|"back"|"left"|"right"|[x,y,z], "angle": 30} faces that point
/// there; {"side": "top", "tolerance": 0.01} what lies furthest there; {"box": {"min": [..], "max":
/// [..]}}; {"sphere": {"center": [..], "radius": 1}}; {"material": "Red"}; {"group": "Arm", "min": 0.5};
/// {"sharp": 30} edges bent by that many degrees or more; {"loop": edge}, {"ring": edge}; {"linked":
/// face} everything connected; {"nearest": [x,y,z], "count": 1}; {"largest": 2}, {"smallest": 2};
/// {"sides": 4} faces with that many corners; {"random": 0.3, "seed": 1}; {"path": [vert, vert]},
/// {"face_path": [face, face]} shortest way; {"similar": "normal"|"coplanar"|"area"|"sides"|"material"
/// |"length"|"direction"|"angle", "to": select, "tolerance": 5}; {"touching": select} what shares a
/// vertex with it. Combine: {"and": [..]}, {"or": [..]}, {"not": select}, {"grow": 2, "of": select},
/// {"shrink": 1, "of": select}. A list means "or". Points and directions are in world space; front is
/// -Y, right is +X.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SelectP {
    object: Option<String>,
    select: Select,
    /// verts, edges or faces; default: what the selector is about, else faces
    domain: Option<Kinds>,
    #[serde(default)]
    mode: How,
    #[serde(default)]
    space: Space,
}
fn select_op(s: &mut Session, p: SelectP) -> Result<Value> {
    let mut w = Work::plain(s, p.object.as_deref())?;
    if p.space == Space::Local {
        w.cx.to_world = Affine3A::IDENTITY;
    }
    let m = &w.mesh;
    let d = p.domain.map(Kinds::domain).or(p.select.domain()).unwrap_or(if m.face_count() > 0 { Domain::Face } else if m.edge_count() > 0 { Domain::Edge } else { Domain::Point });
    let t = Topo::new(m);
    let mut now = p.select.mask(&t, d, &w.cx)?;
    if !now.contains(&true) && p.select != Select::None && p.mode == How::Set {
        p.select.indices(&t, d, &w.cx)?;
    }
    let old = Select::Selected.mask(&t, d, &w.cx)?;
    for (n, o) in now.iter_mut().zip(old) {
        *n = match p.mode {
            How::Set => *n,
            How::Add => o || *n,
            How::Remove => o && !*n,
            How::Intersect => o && *n,
            How::Toggle => o != *n,
        };
    }
    let hit: Vec<u32> = now.iter().zip(0..).filter(|(b, _)| **b).map(|(_, i)| i).collect();
    let mut b = Aabb::EMPTY;
    hit.iter().for_each(|i| b.add(w.cx.to_world.transform_point3(select::center(m, d, *i))));
    let mut out = w.mesh.clone();
    select::set_selection(&mut out, &now, d);
    let mut r = counts(&w.object, &out);
    let kind = match d { Domain::Face => "faces", Domain::Edge => "edges", _ => "verts" };
    r["domain"] = json!(kind);
    if !hit.is_empty() {
        if hit.len() <= 64 {
            r[format!("{kind}_selected")] = json!(hit);
        }
        r["center"] = json!(hit.iter().map(|i| w.cx.to_world.transform_point3(select::center(m, d, *i))).sum::<Vec3>() / hit.len() as f32);
        r["size"] = json!(b.size());
    }
    // the shape stays what it is, so the mesh stays a primitive
    let ObjectData::Mesh(name) = s.doc.object(&w.object)?.data.clone() else { unreachable!() };
    let m = s.doc.mesh_mut(&name)?;
    (m.vert_select, m.edge_select, m.face_select) = (out.vert_select, out.edge_select, out.face_select);
    Ok(tidy(r))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum By {
    /// what is selected goes into one new object
    #[default]
    Selected,
    /// every connected part becomes an object
    Loose,
    /// one object per material
    Material,
}
/// Move parts of a mesh into objects of their own. They keep place, modifiers, materials and all other
/// settings of the old object, which keeps the rest.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Separate {
    object: Option<String>,
    #[serde(default)]
    by: By,
    /// for `by: selected`; default: what is selected in the mesh
    select: Option<Select>,
    /// name of the new objects; default: like the old one, numbered
    name: Option<String>,
}
fn separate(s: &mut Session, p: Separate) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let m = &w.mesh;
    let by = if p.select.is_some() { By::Selected } else { p.by };
    let (mut rest, new): (Mesh, Vec<Mesh>) = match by {
        By::Selected => {
            let r = w.region(&p.select, NONE)?;
            let new = extract(m, &r.faces, &r.edges, &r.verts);
            let rest = if r.faces.is_empty() {
                let e = if r.edges.is_empty() { delete(m, Delete::Verts, &r.verts) } else { delete(m, Delete::Edges, &r.edges) };
                e.mesh
            } else {
                delete(m, Delete::Faces, &r.faces).mesh
            };
            if rest.vert_count() == 0 {
                return Err(Error::invalid(format!("this would take everything out of \"{}\"; select a part of it", w.object)));
            }
            (rest, vec![new])
        }
        By::Loose => {
            let mut l = loose_parts(m);
            if l.len() < 2 {
                return Err(Error::invalid(format!("\"{}\" is one connected part, there is nothing to separate", w.object)));
            }
            if l.len() > 2000 {
                return Err(Error::invalid(format!("\"{}\" has {} loose parts; more than 2000 new objects are too many. Merge doubles first (mesh.cleanup) or separate by selection", w.object, l.len())));
            }
            (l.remove(0), l)
        }
        By::Material => {
            let mut slots: Vec<u32> = (0..m.face_count()).map(|f| m.material_of(f)).collect();
            slots.sort_unstable();
            slots.dedup();
            if slots.len() < 2 {
                return Err(Error::invalid(format!("all faces of \"{}\" have the same material", w.object)));
            }
            let mut l: Vec<Mesh> = slots
                .iter()
                .map(|slot| {
                    let faces: Vec<u32> = (0..m.face_count() as u32).filter(|f| m.material_of(*f as usize) == *slot).collect();
                    let mut x = extract(m, &faces, &[], &[]);
                    x.face_material = Buf::new();
                    x.materials = vec![w.cx.materials.get(*slot as usize).cloned().flatten()];
                    x
                })
                .collect();
            (l.remove(0), l)
        }
    };
    let old = s.doc.object(&w.object)?.clone();
    let home: Vec<String> = s.doc.collections_of(&w.object).map(String::from).collect();
    let mut names = vec![];
    for mut x in new {
        (x.vert_select, x.edge_select, x.face_select) = Default::default();
        x.primitive = None;
        let n = genga_core::unique_name(p.name.as_deref().unwrap_or(&w.object), |n| s.doc.objects.contains_key(n));
        let data = s.doc.add_mesh(&n, x);
        let mut o = Object { data: ObjectData::Mesh(data), ..(*old).clone() };
        if by == By::Material {
            o.materials.clear();
        }
        let n = s.doc.add_object(&n, o);
        for c in &home {
            s.doc.collection_mut(c)?.objects.push(n.clone());
        }
        names.push(n);
    }
    if by == By::Material {
        s.doc.object_mut(&w.object)?.materials.clear();
    }
    s.doc.selection.objects.extend(names.iter().cloned());
    (rest.vert_select, rest.edge_select, rest.face_select) = Default::default();
    let mut r = w.store(s, rest)?;
    r["new_objects"] = json!(names);
    Ok(r)
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.info", mesh_info).read_only();
    r.op("mesh.create", create);
    r.op("mesh.data", data).read_only();
    r.op("mesh.select", select_op);
    r.op("mesh.separate", separate);
}
