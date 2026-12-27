//! `asset.check`: is it finished? What a game needs, measured on the model, on its weights and in every frame
//! of its moves; each finding says what is wrong and which call repairs it.

use super::*;
use crate::domains::{num, xyz};
use genga_core::glam::vec2;
use genga_eval::Evaluator;
use genga_geo::{bvh::MeshBvh, repair};
use genga_gen::likeness;
use rayon::prelude::*;

/// Measure whether a model is ready for a game: faces, holes, parts that float, hidden pieces, one material, textures,
/// size, ground and pivot, weights, stiff armour, and in every frame of every move: loops that close, feet that
/// do not slide, limbs that do not go through the body.
///
/// `finished` is true when nothing is wrong. Everything under `wrong` has the number that was measured and a
/// `fix`: the call that repairs it, or null when no call does (a move that asset.move made comes out the same).
/// asset.repair does these calls and keeps only what helps. What could not be measured is listed under
/// `not_measured`.
#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// the model (its mesh, not its skeleton); default: the active object
    pub object: Option<String>,
    /// default: what asset.create or asset.rig noted
    pub kind: Option<Kind>,
    /// triangles at most, together with the parts that move (default 12000)
    pub faces: Option<usize>,
    /// pixels per side of the textures at most (default 2048)
    pub texture: Option<u32>,
    /// metres from the ground to the top, when it matters
    pub height: Option<f32>,
    /// for all but "godot" lighter copies are wanted, because Godot makes them itself
    pub engine: Option<Engine>,
}
pub struct Finding {
    pub(super) check: &'static str,
    /// the object or the kind of fault it is about, and how bad it is: to compare it with a later measurement
    pub(super) of: String,
    pub(super) much: f32,
    pub(super) text: String,
    pub(super) fix: Value,
}
fn call(op: &str, params: Value) -> Value {
    json!({ "op": op, "params": params })
}
/// "12,3 %" without the noise
fn percent(x: f32) -> String {
    format!("{:.1} %", x * 100.0)
}

pub fn check(s: &mut Session, p: Check) -> Result<Value> {
    Ok(measure(s, p)?.0)
}
pub(super) fn measure(s: &mut Session, p: Check) -> Result<(Value, Vec<Finding>)> {
    let name = match &p.object {
        Some(n) => { s.doc.mesh_of(n)?; n.clone() }
        None => s.doc.selection.active.clone().filter(|n| s.doc.mesh_of(n).is_ok()).ok_or_else(|| Error::invalid("which one? Pass \"object\": the mesh of the asset"))?,
    };
    let own = s.doc.objects[&name].props.get("asset").cloned().unwrap_or_default();
    let noted = |k: &str| own.get(k).cloned().filter(|v| !v.is_null());
    let skeleton = skeleton_of(&s.doc, &name);
    let owner = skeleton.clone().unwrap_or(name.clone());
    let kind = p.kind
        .or_else(|| noted("kind").and_then(|k| serde_json::from_value(k).ok()))
        .or_else(|| s.doc.objects[&owner].props.get("asset_kind").and_then(|k| serde_json::from_value(k.clone()).ok()))
        .unwrap_or(if skeleton.is_some() { Kind::Human } else { Kind::Object });
    let faces = p.faces.or_else(|| noted("faces").and_then(|v| v.as_u64()).map(|v| v as usize)).unwrap_or(12_000);
    let texture = p.texture.or_else(|| noted("texture").and_then(|v| v.as_u64()).map(|v| v as u32)).unwrap_or(2048);
    let height = p.height.or_else(|| noted("height").and_then(|v| v.as_f64()).map(|v| v as f32));
    let engine = p.engine.or_else(|| noted("engine").and_then(|v| serde_json::from_value(v).ok())).unwrap_or_default();

    // what grew here (nature.tree, nature.plant) is cards and open pieces on purpose, reaches into the ground, and its
    // export brings the lighter steps, the wind and what one bumps into; a rock lies in the ground, pebbles are several
    let of = |k: &str| s.doc.objects[&name].props.contains_key(k);
    let (cards, rock) = (of(crate::domains::nature::WISH), of(crate::domains::nature::ROCK));
    let mut wrong: Vec<Finding> = vec![];
    let mut r = json!({ "object": name, "kind": kind });
    let mut missing: Vec<String> = vec![];
    // the parts that move belong to it; collision shapes and lighter copies do not
    let parts: Vec<String> = s.doc.with_descendants(&name).into_iter().filter(|n| *n != name && s.doc.mesh_of(n).is_ok() && !n.contains("_collision") && !n.contains("_LOD") && s.doc.objects[n].parent.as_deref() == Some(&name)).collect();
    s.progress(0.02, "Measuring the model")?;
    r["model"] = model(s, &name, &parts, faces, texture, &mut wrong)?;
    // a hammer whose head floats above its handle: more parts that touch nothing than the picture shows
    let held = noted("held").and_then(|h| h.as_str().map(String::from)).filter(|h| s.doc.mesh_of(h).is_ok());
    let mut pieces = serde_json::Map::new();
    for n in std::iter::once(&name).chain(&parts).chain(&held) {
        let m = repair::drop_crumbs(s.doc.mesh_of(n)?, 0.02).0;
        let have = made::parts_of(&m);
        let want = if *n == name { noted("pieces").and_then(|v| v.as_u64()).unwrap_or(1) as usize } else { 1 };
        pieces.insert(n.clone(), json!(have));
        if have > want && !cards && !rock {
            let gaps = genga_geo::loose::join_parts(&m, m.bounds().size().length() * crate::domains::mesh::remake::FLOATS, want).1;
            let far = gaps.iter().map(|g| format!("{:.1} cm", g * 100.0)).collect::<Vec<_>>().join(", ");
            wrong.push(Finding { check: "floating", of: n.clone(), much: (have - want) as f32, text: format!("\"{n}\" is in {have} parts that do not touch, {want} {} wanted; the gaps are {far} wide", if want == 1 { "was" } else { "were" }), fix: call("mesh.repair", json!({ "object": n, "join": true })) });
        }
    }
    r["model"]["parts"] = json!(pieces);
    r["place"] = place(s, &name, &parts, kind, height, &mut wrong)?;
    if engine != Engine::Godot {
        r["lighter_copies"] = lighter(&s.doc, &name, &mut wrong);
    }
    s.progress(0.3, "Measuring the weights")?;
    let has_bones = matches!(kind, Kind::Human | Kind::Beast | Kind::Bird | Kind::Other);
    if let Some(sk) = &skeleton {
        r["skeleton"] = weights(s, &name, sk, kind, &mut wrong)?;
    } else if has_bones {
        wrong.push(Finding { check: "skeleton", of: String::new(), much: 1.0, text: "it has no skeleton, so it cannot move".into(), fix: call("asset.rig", json!({ "object": name, "kind": kind })) });
    }
    if let Some(h) = noted("held").and_then(|h| h.as_str().map(String::from)) {
        match s.doc.objects.get(&h) {
            None => missing.push(format!("\"{h}\", which it should hold, is not in the document")),
            Some(o) if skeleton.is_some() && o.parent_bone.is_none() => wrong.push(Finding { check: "held", of: h.clone(), much: 1.0, text: format!("\"{h}\" does not hang on a hand bone, so it stays behind when the hand moves"), fix: call("asset.rig", json!({ "object": name, "kind": kind, "held": h })) }),
            _ => {}
        }
        if s.doc.objects.contains_key(&h) {
            r["model"]["held"] = json!(format!("\"{h}\" is a mesh with a material and textures of its own, so that a game can take it out of the hand or give another one"));
        }
    }
    if has_bones {
        too_stiff(s, &name, &mut wrong)?;
    }
    let list = moves_of(&s.doc, &owner);
    // asset.move made them: with the same settings they come out the same
    let made = s.doc.objects[&owner].props.get("moves").is_some_and(|m| m.is_object());
    if list.is_empty() {
        missing.push("moves: there are none yet; asset.move makes them".into());
    }
    let (mut all, mut faults) = (vec![], vec![]);
    for (i, m) in list.iter().enumerate() {
        s.progress(0.35 + 0.6 * i as f32 / list.len() as f32, "Measuring the movements")?;
        all.push(movement(s, &name, skeleton.as_deref(), &parts, m, kind, &mut faults)?);
    }
    wrong.extend(together(faults, &name, kind, made));
    if !all.is_empty() {
        r["moves"] = json!(all);
    }
    missing.push("how other programs show the exported files: look at them there".into());
    if cards {
        wrong.retain(|w| !matches!(w.check, "holes" | "floating" | "crumbs" | "hidden" | "faces" | "material" | "size" | "ground" | "pivot" | "lighter_copies"));
    }
    if rock {
        wrong.retain(|w| !matches!(w.check, "floating" | "ground" | "pivot"));
    }
    r["finished"] = json!(wrong.is_empty());
    r["wrong"] = json!(wrong.iter().map(|w| json!({ "check": w.check, "text": w.text, "fix": w.fix })).collect::<Vec<_>>());
    r["not_measured"] = json!(missing);
    Ok((r, wrong))
}

// ---------------------------------------------------------------- the model

/// Pieces that nobody can see are worth a word from this part of the triangles on.
const HIDDEN: f32 = 0.01;
/// The part of its pictures from all sides in which a mesh shows its inside.
pub(crate) fn inside_shows(m: &Mesh) -> f32 {
    inside_shows_past(m, &[])
}
/// The same with `lids` before openings that are meant to be there: nobody looks through them.
fn inside_shows_past(m: &Mesh, lids: &[[Vec3; 3]]) -> f32 {
    const N: usize = 256;
    let mut r = RenderMesh::from_mesh(m);
    let own = r.indices.len() as u32;
    for l in lids {
        let k = r.positions.len() as u32;
        r.positions.make_mut().extend(l);
        r.indices.make_mut().push([k, k + 1, k + 2]);
    }
    let (c, size) = (r.bounds.center(), r.bounds.size().length().max(1e-9));
    let mut dirs = vec![];
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                // nobody looks from below
                if (x, y) != (0, 0) && z >= 0 || (x, y, z) == (0, 0, 1) {
                    dirs.push(vec3(x as f32, y as f32, z as f32 * 0.7).normalize());
                }
            }
        }
    }
    let (inner, all) = dirs
        .par_iter()
        .map(|d| {
            let right = if d.z > 0.99 { Vec3::X } else { Vec3::Z.cross(*d).normalize() };
            let up = d.cross(right);
            let pts: Vec<Vec3> = r.positions.iter().map(|p| { let q = (*p - c) / size; vec3(q.dot(right) + 0.5, 0.5 - q.dot(up), 1.0 - q.dot(*d)) }).collect();
            let (id, _) = likeness::draw(&pts, &r.indices, N);
            id.iter().filter(|t| **t < own).fold((0usize, 0usize), |s, t| {
                let [a, b, c] = r.indices[*t as usize].map(|v| r.positions[v as usize]);
                let n = (b - a).cross(c - a).normalize_or_zero();
                (s.0 + (n.dot(*d) < -0.1) as usize, s.1 + 1)
            })
        })
        .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    inner as f32 / all.max(1) as f32
}
/// A piece of a kit is open where the next one goes on: how many of its open edges lie in a side of the box that it
/// was cut to, and lids over what they enclose there.
fn cut_ends(o: &Object, m: &Mesh) -> (usize, Vec<[Vec3; 3]>) {
    let Some([min, max]) = o.props.get(crate::domains::asset_finish::CUT_TO).and_then(|c| serde_json::from_value::<[[f32; 3]; 2]>(c.clone()).ok()) else { return (0, vec![]) };
    let t = genga_geo::topo::Topo::new(m);
    let open: Vec<[Vec3; 2]> = m.edges.iter().enumerate().filter(|(e, _)| t.edge_valence(*e as u32) == 1).map(|(_, e)| e.map(|v| m.positions[v as usize])).collect();
    let within = |e: &[Vec3; 2], i: usize, at: f32| e.iter().all(|p| (p[i] - at).abs() < 1e-4);
    let meant = open.iter().filter(|e| (0..3).any(|i| within(e, i, min[i]) || within(e, i, max[i]))).count();
    let mut lids = vec![];
    for i in 0..3 {
        for at in [min[i], max[i]] {
            let (u, v) = ((i + 1) % 3, (i + 2) % 3);
            let mut ends: Vec<Vec3> = open.iter().filter(|e| within(e, i, at)).flatten().copied().collect();
            ends.sort_by(|a, b| a[u].total_cmp(&b[u]).then(a[v].total_cmp(&b[v])));
            // around them, first below and then above
            let half = |points: &mut dyn Iterator<Item = &Vec3>| {
                let mut h: Vec<Vec3> = vec![];
                for p in points {
                    while let [.., a, b] = h[..] { if (b[u] - a[u]) * (p[v] - a[v]) - (b[v] - a[v]) * (p[u] - a[u]) > 0.0 { break } h.pop(); }
                    h.push(*p);
                }
                h.pop();
                h
            };
            let mut around = half(&mut ends.iter());
            around.extend(half(&mut ends.iter().rev()));
            lids.extend((1..around.len().saturating_sub(1)).map(|k| [around[0], around[k], around[k + 1]]));
        }
    }
    (meant, lids)
}
fn model(s: &Session, name: &str, parts: &[String], budget: usize, texture: u32, wrong: &mut Vec<Finding>) -> Result<Value> {
    let all: Vec<&str> = std::iter::once(name).chain(parts.iter().map(|p| &**p)).collect();
    let meshes: Vec<(&str, Arc<Mesh>)> = all.iter().map(|n| Ok((*n, s.doc.mesh_of(n)?.clone()))).collect::<Result<_>>()?;
    let triangles: usize = meshes.iter().map(|m| m.1.tri_count()).sum();
    // a few over the limit cost nothing, taking them away costs the shape
    if triangles > budget + budget / 50 {
        wrong.push(Finding { check: "faces", of: String::new(), much: triangles as f32, text: format!("{triangles} triangles, {budget} were wanted at most"), fix: call("mesh.retopo", json!({ "object": name, "faces": budget / 2 })) });
    }
    let (mut inside, mut loose, mut hidden) = (0f32, 0, 0);
    for (n, m) in &meshes {
        let (meant, lids) = cut_ends(s.doc.object(n)?, m);
        let x = inside_shows_past(m, &lids);
        let open = repair::flaws(m).0 - meant;
        if x > 0.002 {
            let (text, fix) = match open {
                0 => (format!("\"{n}\" shows its inside in {} of its pictures, but has no holes: some faces look the wrong way", percent(x)), call("mesh.normals", json!({ "object": n }))),
                _ => (format!("the inside of \"{n}\" shows through holes in {} of its pictures ({open} open edges)", percent(x)), call("mesh.repair", json!({ "object": n, "holes": true }))),
            };
            wrong.push(Finding { check: "holes", of: n.to_string(), much: x, text, fix });
        }
        let l = repair::drop_crumbs(m, 0.02).1;
        if l > 0 {
            wrong.push(Finding { check: "crumbs", of: n.to_string(), much: l as f32, text: format!("\"{n}\" has {l} tiny loose pieces"), fix: call("mesh.repair", json!({ "object": n })) });
        }
        let clear = crate::domains::mesh::remake::clear_faces(&s.doc, m, &s.doc.object(n)?.materials);
        let (less, h) = repair::drop_hidden_but_glass(m, &clear);
        // three splinters that the skeleton step left are no fault
        let costs = 1.0 - less.tri_count() as f32 / m.tri_count().max(1) as f32;
        if h > 0 && costs >= HIDDEN {
            wrong.push(Finding { check: "hidden", of: n.to_string(), much: costs, text: format!("\"{n}\" has {h} pieces inside that nobody can see; they only cost faces"), fix: call("mesh.repair", json!({ "object": n, "hidden": true })) });
        }
        (inside, loose, hidden) = (inside.max(x), loose + l, hidden + h);
    }
    // materials and their pictures
    let mut used: Vec<Option<String>> = vec![];
    for (n, m) in &meshes {
        let o = &s.doc.objects[*n];
        let slots: std::collections::BTreeSet<u32> = (0..m.face_count()).map(|f| m.material_of(f)).collect();
        for i in slots {
            let x = o.materials.get(i as usize).cloned().flatten().or_else(|| m.materials.get(i as usize).cloned().flatten());
            if !used.contains(&x) {
                used.push(x);
            }
        }
    }
    let bake = |size: u32| call("mesh.bake", json!({ "from": all, "to": name, "size": size }));
    let glass: Vec<String> = used.iter().flatten().filter(|m| crate::domains::mesh::remake::clear(&s.doc, m).is_some()).cloned().collect();
    if glass.len().max(used.len() - glass.len()) > 1 {
        wrong.push(Finding { check: "material", of: String::new(), much: used.len() as f32, text: format!("{} materials; a game draws one faster", used.len()), fix: bake(texture) });
    }
    let mut sizes: BTreeMap<String, u32> = BTreeMap::new();
    for x in used.iter().flatten() {
        let tree = json!(s.doc.material(x)?.node_tree).to_string();
        for (n, i) in &s.doc.images {
            if tree.contains(&json!(n).to_string()) {
                let bytes = if i.packed.is_empty() { std::fs::read(s.doc.resolve_path(&i.filepath)).unwrap_or_default() } else { i.packed.to_vec() };
                let size = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
                match size {
                    Some((w, h)) => _ = sizes.insert(n.clone(), w.max(h)),
                    None if i.generated.is_none() => wrong.push(Finding { check: "textures", of: format!("unreadable {n}"), much: 1.0, text: format!("the texture \"{n}\" cannot be read"), fix: bake(texture) }),
                    None => {}
                }
            }
        }
    }
    let large = sizes.values().copied().max().unwrap_or(0);
    if large > texture {
        wrong.push(Finding { check: "textures", of: "large".into(), much: large as f32, text: format!("a texture has {large} pixels per side, {texture} were wanted at most"), fix: bake(texture) });
    } else if large == 0 && glass.len() < used.len() {
        wrong.push(Finding { check: "textures", of: "none".into(), much: 1.0, text: "it has no texture".into(), fix: bake(texture) });
    }
    if let Some((n, _)) = meshes.iter().find(|m| m.1.uv_maps.is_empty()) {
        wrong.push(Finding { check: "textures", of: "unwrapped".into(), much: 1.0, text: format!("\"{n}\" has no UV map, so textures have no place on it"), fix: call("mesh.uv_unwrap", json!({ "object": n })) });
    }
    let mut r = json!({ "triangles": triangles, "inside_shows": num(inside), "loose_pieces": loose, "hidden_pieces": hidden, "materials": used.len(), "texture": large });
    if let [one] = &glass[..] { r["glass"] = json!(format!("\"{one}\" is glass, so it is a material of its own")) }
    Ok(r)
}
fn place(s: &mut Session, name: &str, parts: &[String], kind: Kind, height: Option<f32>, wrong: &mut Vec<Finding>) -> Result<Value> {
    let o = s.doc.object(name)?.clone();
    let m = s.doc.mesh_of(name)?.clone();
    let world = s.matrix_world(name)?;
    let own: Vec<Vec3> = m.positions.iter().map(|p| world.transform_point3(*p)).collect();
    // a chest is as high as its closed lid, and a car stands on its wheels
    let mut pts = own.clone();
    for n in parts {
        let w = s.matrix_world(n)?;
        pts.extend(s.doc.mesh_of(n)?.positions.iter().map(|p| w.transform_point3(*p)));
    }
    let b = Aabb::from_points(&pts);
    let size = b.size();
    let tall = size.z.max(1e-9);
    let known = kinds::known(name);
    if (o.scale - Vec3::ONE).abs().max_element() > 1e-3 {
        wrong.push(Finding { check: "size", of: "scale".into(), much: 1.0, text: format!("the object is scaled by {}, which upsets skeletons and physics", xyz(o.scale)), fix: call("object.apply", json!({ "objects": name, "scale": true })) });
    }
    let resize = |h: f32| call("object.transform", json!({ "objects": name, "size": xyz(size * h / tall) }));
    match (height, known) {
        (Some(h), _) if (tall / h - 1.0).abs() > 0.02 => wrong.push(Finding { check: "size", of: "height".into(), much: (tall / h).max(h / tall), text: format!("it is {tall:.2} m high, {h:.2} m were wanted"), fix: resize(h) }),
        // a thing may lie, stand or hang, so one of its sides has to fit; a creature stands
        (None, Some(k)) if !(if k.kind == Kind::Object { size.to_array().to_vec() } else { vec![tall] }).iter().any(|l| (0.25..=4.0).contains(&(l / k.height))) => wrong.push(Finding { check: "size", of: "height".into(), much: (tall / k.height).max(k.height / tall), text: format!("it is {tall:.2} m high; {} usually has about {} m", k.word, k.height), fix: resize(k.height) }),
        _ => {}
    }
    // things that hang or fly are asked for by their kind only when they stand
    let on = if b.min.z.abs() > (tall * 0.005).max(0.001) { stands_on(s, name, parts, &b)? } else { None };
    let fix = || call("place.drop", json!({ "objects": name }));
    match &on {
        Some((_, d)) if d.abs() < NEAR => {}
        Some((n, d)) => wrong.push(Finding { check: "ground", of: String::new(), much: d.abs(), text: format!("it {} {:.1} mm {} {n:?}", if *d > 0.0 { "hangs" } else { "is" }, d.abs() * 1000.0, if *d > 0.0 { "above" } else { "inside" }), fix: fix() }),
        None if b.min.z.abs() > (tall * 0.005).max(0.001) => wrong.push(Finding { check: "ground", of: String::new(), much: b.min.z.abs(), text: format!("its lowest point is {:.1} cm {} the ground", b.min.z.abs() * 100.0, if b.min.z > 0.0 { "above" } else { "under" }), fix: fix() }),
        None => {}
    }
    // people and animals turn around the middle between their feet, things around the middle of what they stand on
    let low: Vec<Vec3> = pts.iter().copied().filter(|p| p.z < b.min.z + tall * 0.05).collect();
    let foot = Aabb::from_points(&low).center();
    let origin = world.transform_point3(Vec3::ZERO);
    let off = vec2(origin.x - foot.x, origin.y - foot.y).length();
    let far = size.x.max(size.y) * if kind == Kind::Human { 0.12 } else { 0.2 };
    if off > far || (origin.z - b.min.z).abs() > tall * 0.02 {
        wrong.push(Finding { check: "pivot", of: String::new(), much: off.max((origin.z - b.min.z).abs()), text: format!("the point it turns around is {:.1} cm away from the middle of what it stands on", origin.distance(foot.with_z(b.min.z)) * 100.0), fix: call("object.origin", json!({ "objects": name, "to": "bottom" })) });
    }
    // what is the same left and right looks along the mirror
    if matches!(kind, Kind::Human | Kind::Beast | Kind::Bird | Kind::Vehicle) {
        let flat = Mesh { positions: own.into(), ..(*m).clone() };
        if let (Some(x), Some(y)) = (repair::symmetry(&flat, 0), repair::symmetry(&flat, 1)) {
            if y.error * 1.6 < x.error && y.error < 0.02 {
                wrong.push(Finding { check: "forward", of: String::new(), much: 1.0, text: "it looks to the side; the front belongs to -Y".into(), fix: call("object.transform", json!({ "objects": name, "rotate": [0, 0, 90] })) });
            }
        }
    }
    let mut r = json!({ "size": xyz(size), "lowest": num(b.min.z), "pivot_off": num(off) });
    if let Some((n, _)) = on { r["stands_on"] = json!(n) }
    Ok(r)
}
/// So close is touching.
const NEAR: f32 = 0.0021;
/// The object under its foot, at most 5 cm away, and how far: a mug on a table is not in the air.
fn stands_on(s: &mut Session, name: &str, parts: &[String], b: &Aabb) -> Result<Option<(String, f32)>> {
    let mut own = s.doc.with_descendants(name);
    if let Some(k) = skeleton_of(&s.doc, name) { own.extend(s.doc.with_descendants(&k)) }
    let near: Vec<String> = s.eval().objects.iter().filter(|(n, o)| o.visible && !own.contains(*n)).filter_map(|(n, o)| Some((n, o.render_mesh.as_ref()?, o.matrix_world))).filter(|(_, m, at)| {
        let c = m.positions.iter().fold(Aabb::EMPTY, |b, p| b.union(&Aabb::from_points(&[at.transform_point3(*p)])));
        c.min.x < b.max.x && c.max.x > b.min.x && c.min.y < b.max.y && c.max.y > b.min.y && c.min.z < b.min.z + NEAR && c.max.z > b.min.z - 0.05
    }).map(|(n, ..)| n.to_string()).collect();
    let it: Vec<String> = std::iter::once(name.to_string()).chain(parts.iter().cloned()).collect();
    let mut best: Option<(String, f32)> = None;
    for n in near {
        let d = crate::domains::place::contact(s, &it, std::slice::from_ref(&n), Vec3::NEG_Z)?.filter(|d| *d < 0.05);
        if let Some(d) = d.filter(|d| best.as_ref().is_none_or(|b| *d < b.1)) { best = Some((n, d)) }
    }
    Ok(best)
}
fn lighter(d: &Doc, name: &str, wrong: &mut Vec<Finding>) -> Value {
    let whole = d.mesh_of(name).map_or(0, |m| m.tri_count()).max(1) as f32;
    let list: Vec<usize> = (1..=8).map_while(|i| d.mesh_of(&format!("{name}_LOD{i}")).ok().map(|m| m.tri_count())).collect();
    let good = list.len() >= 3 && list.iter().zip([0.5, 0.25, 0.1]).all(|(n, k)| (*n as f32 / whole / k - 1.0).abs() < 0.3);
    if !good {
        wrong.push(Finding { check: "lighter_copies", of: String::new(), much: 1.0, text: match list.len() { 0 => "there are no lighter copies for the distance".into(), _ => format!("the lighter copies have {list:?} triangles; half, a quarter and a tenth of {whole} were wanted") }, fix: call("mesh.lod", json!({ "object": name, "ratios": [0.5, 0.25, 0.1] })) });
    }
    json!(list)
}

// ---------------------------------------------------------------- skeleton and movements

/// The armature that moves a mesh.
pub fn skeleton_of(d: &Doc, name: &str) -> Option<String> {
    let o = d.objects.get(name)?;
    let is = |n: &String| d.objects.get(n).is_some_and(|o| matches!(o.data, ObjectData::Armature(_)));
    let by = o.modifiers.iter().find_map(|m| match &m.kind { ModifierKind::Armature { object, .. } => object.clone(), _ => None });
    by.or_else(|| o.parent.clone()).filter(is)
}
fn bones_of<'a>(d: &'a Doc, skeleton: &str) -> Result<&'a Arc<Armature>> {
    match &d.object(skeleton)?.data {
        ObjectData::Armature(a) => d.armature(a),
        _ => Err(Error::invalid(format!("\"{skeleton}\" is no skeleton"))),
    }
}
/// The weights of every point on bones: (bone, weight).
fn on_bones(m: &Mesh, a: &Armature) -> Vec<Vec<(usize, f32)>> {
    let of: Vec<Option<usize>> = m.vertex_groups.iter().map(|g| a.bones.get_index_of(g).filter(|i| a.bones[*i].use_deform)).collect();
    (0..m.vert_count()).map(|v| m.deform.of(v).iter().filter(|w| w.weight > 0.0).filter_map(|w| Some((of[w.group as usize]?, w.weight))).collect()).collect()
}
/// The stiff part of every point.
fn stiff_of(m: &Mesh) -> Vec<Option<u32>> {
    (0..m.vert_count()).map(|v| m.deform.of(v).iter().find(|w| w.weight > 0.5 && m.vertex_groups[w.group as usize].starts_with("stiff.")).map(|w| w.group)).collect()
}
/// Armour that takes most of a living body was found in the wrong place: nothing under it can bend.
fn too_stiff(s: &Session, name: &str, wrong: &mut Vec<Finding>) -> Result<()> {
    let m = s.doc.mesh_of(name)?;
    let stiff = stiff_of(m);
    let mut areas = vec![0f32; m.vertex_groups.len()];
    let mut all = 0.0;
    for f in m.faces() {
        let a = (1..f.len() - 1).map(|k| { let [a, b, c] = [f[0], f[k], f[k + 1]].map(|v| m.positions[v as usize]); (b - a).cross(c - a).length() * 0.5 }).sum::<f32>();
        all += a;
        if let Some(g) = stiff[f[0] as usize].filter(|g| f.iter().all(|v| stiff[*v as usize] == Some(*g))) {
            areas[g as usize] += a;
        }
    }
    for (g, a) in areas.iter().enumerate().filter(|(_, a)| **a > 0.5 * all) {
        let fix = match s.doc.objects[name].props.get("asset").and_then(|a| a["folder"].as_str()) {
            Some(d) => call("asset.create", json!({ "path": d, "redo": ["model"] })),
            None => call("mesh.group", json!({ "object": name, "name": m.vertex_groups[g], "action": "delete" })),
        };
        wrong.push(Finding { check: "stiff", of: m.vertex_groups[g].clone(), much: a / all, text: format!("\"{}\" covers {} of the body, so nothing there can bend", m.vertex_groups[g], percent(a / all)), fix });
    }
    Ok(())
}

fn weights(s: &Session, name: &str, skeleton: &str, kind: Kind, wrong: &mut Vec<Finding>) -> Result<Value> {
    let m = s.doc.mesh_of(name)?;
    let a = bones_of(&s.doc, skeleton)?;
    let w = on_bones(m, a);
    let most = w.iter().map(|w| w.len()).max().unwrap_or(0);
    let many = w.iter().filter(|w| w.len() > 4).count();
    let none = w.iter().filter(|w| w.is_empty()).count();
    let off = w.iter().filter(|w| !w.is_empty() && (w.iter().map(|x| x.1).sum::<f32>() - 1.0).abs() > 0.01).count();
    let again = call("asset.rig", json!({ "object": name, "kind": kind }));
    if many > 0 {
        wrong.push(Finding { check: "weights", of: "many".into(), much: many as f32, text: format!("{many} points follow more than 4 bones ({most} at most); engines drop the rest"), fix: again.clone() });
    }
    if none > 0 {
        wrong.push(Finding { check: "weights", of: "none".into(), much: none as f32, text: format!("{none} points follow no bone and stay behind"), fix: again.clone() });
    }
    if off > 0 {
        wrong.push(Finding { check: "weights", of: "sum".into(), much: off as f32, text: format!("the weights of {off} points do not add up to 1"), fix: again.clone() });
    }
    Ok(json!({ "object": skeleton, "bones": a.bones.len(), "bones_per_point": most, "points_without_bone": none, "weights_off": off }))
}

#[derive(Clone, Debug, Deserialize)]
pub struct Move {
    pub name: String,
    pub action: String,
    pub frames: [f32; 2],
    /// it closes and goes round
    #[serde(default, rename = "loop")]
    pub cyclic: bool,
    /// it travels
    #[serde(default)]
    pub root: bool,
    /// how far it goes in one round, metres
    #[serde(default)]
    pub way: Option<[f32; 3]>,
    /// how far it turns to its left, degrees
    #[serde(default)]
    pub turn: f32,
}
/// What asset.move noted on the owner, or else every action of its tracks.
pub(super) fn moves_of(d: &Doc, owner: &str) -> Vec<Move> {
    let o = &d.objects[owner];
    // by name, as asset.move keeps them, or as a list
    let noted: Vec<Move> = match o.props.get("moves") {
        Some(Value::Object(m)) => m.values().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect(),
        Some(Value::Array(l)) => l.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect(),
        _ => vec![],
    };
    let noted: Vec<Move> = noted.into_iter().filter(|m| d.actions.contains_key(&m.action)).collect();
    if !noted.is_empty() {
        return noted;
    }
    let named = |n: &str| ["idle", "walk", "run", "trot", "gallop", "fly", "swim", "turn", "spin", "sway"].iter().any(|k| n.to_lowercase().contains(k));
    let strips = o.animation.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| (t.name.clone(), s.action.clone())));
    let own = o.animation.action.iter().map(|a| (a.clone(), a.clone()));
    let mut out: Vec<Move> = vec![];
    for (name, action) in strips.chain(own) {
        let Ok(a) = d.action(&action) else { continue };
        let f = a.fcurves.iter().flat_map(|c| &c.keyframes).map(|k| k.frame);
        let (lo, hi) = f.fold((f32::MAX, f32::MIN), |r, f| (r.0.min(f), r.1.max(f)));
        if hi > lo && !out.iter().any(|m| m.action == action) {
            out.push(Move { cyclic: named(&name), root: name.contains("root"), name, action, frames: [lo, hi], way: None, turn: 0.0 });
        }
    }
    out
}
/// A document in which only this move plays.
pub fn playing(d: &Doc, objects: &[&str], m: &Move) -> Result<Doc> {
    let mut d = d.clone();
    // the lid of a chest has a move of its own; the chest itself then stands still
    let of_a_part = objects.iter().skip(1).any(|n| d.objects.get(*n).is_some_and(|o| o.animation.action.as_deref() == Some(&*m.action) || o.animation.nla_tracks.iter().any(|t| t.strips.iter().any(|s| s.action == m.action))));
    for n in objects {
        let o = d.object(n)?;
        let own = o.animation.nla_tracks.iter().find(|t| t.name == m.name || t.strips.iter().any(|s| s.action == m.action)).and_then(|t| t.strips.first()).map(|s| s.action.clone());
        let action = own.or_else(|| (o.animation.action.as_deref() == Some(&*m.action) || (*n == objects[0] && !of_a_part)).then(|| m.action.clone())).filter(|a| d.actions.contains_key(a));
        let o = d.object_mut(n)?;
        o.animation.nla_tracks.clear();
        o.animation.action = action;
    }
    Ok(d)
}
/// The angle between two placements, degrees.
fn turned(a: &Affine3A, b: &Affine3A) -> f32 {
    let q = |m: &Affine3A| m.to_scale_rotation_translation().1;
    // more exact than the arc cosine when it is small
    let d = q(a).inverse() * q(b);
    (2.0 * vec3(d.x, d.y, d.z).length().atan2(d.w.abs())).to_degrees()
}
/// Something wrong in one move: which fault, how large it is, and what to say about it.
struct Fault {
    check: &'static str,
    what: &'static str,
    much: f32,
    mv: String,
    text: String,
    op: &'static str,
}
/// One finding for each kind of fault, with the move where it is worst: thirty lines about one torn leg help nobody.
fn together(faults: Vec<Fault>, name: &str, kind: Kind, made: bool) -> Vec<Finding> {
    let mut all: Vec<Vec<Fault>> = vec![];
    for f in faults {
        match all.iter_mut().find(|g| (g[0].check, g[0].what) == (f.check, f.what)) {
            Some(g) => g.push(f),
            None => all.push(vec![f]),
        }
    }
    all.into_iter()
        .map(|mut g| {
            // the first of equals stays first
            g.sort_by(|a, b| b.much.total_cmp(&a.much));
            let moves: Vec<&str> = g.iter().map(|f| &*f.mv).collect();
            let also = if g.len() > 1 { format!("; less so in {}", moves[1..].join(", ")) } else { String::new() };
            let mut to = json!({ "object": name, "kind": kind });
            // a skeleton is made for all moves
            if g[0].op != "asset.rig" {
                to["moves"] = json!(moves.iter().map(|m| m.trim_end_matches("_root")).collect::<std::collections::BTreeSet<_>>());
            }
            let fix = if made && g[0].op == "asset.move" { Value::Null } else { call(g[0].op, to) };
            Finding { check: g[0].check, of: g[0].what.into(), much: g[0].much, text: format!("{}: {}{also}", g[0].mv, g[0].text), fix }
        })
        .collect()
}
fn movement(s: &mut Session, name: &str, skeleton: Option<&str>, parts: &[String], mv: &Move, kind: Kind, faults: &mut Vec<Fault>) -> Result<Value> {
    // the last one exactly where the move ends, which may be between two frames of the scene
    let [from, to] = mv.frames;
    let n = (to - from).round().clamp(0.0, 1e6) as usize;
    let frames: Vec<f32> = (0..=n).map(|i| from + (to - from) * i as f32 / n.max(1) as f32).collect();
    let mut say = |check: &'static str, what: &'static str, much: f32, text: String| {
        let op = if check == "stiff" { "asset.rig" } else { "asset.move" };
        faults.push(Fault { check, what, much, mv: mv.name.clone(), text, op });
    };
    if frames.len() < 2 || frames.len() > 5000 {
        say("moves", "frames", 0.0, format!("it has {} frames", frames.len()));
        return Ok(json!({ "name": mv.name, "frames": frames.len() }));
    }
    let owner = skeleton.unwrap_or(name);
    let mut objects = vec![owner];
    objects.extend((owner != name).then_some(name).into_iter().chain(parts.iter().map(|p| &**p)));
    let d = playing(&s.doc, &objects, mv)?;
    let rows = Evaluator::new().range(&d, &objects, &frames)?;
    let mut r = json!({ "name": mv.name, "frames": frames.len(), "loop": mv.cyclic });

    // does anything happen, and does it end where it began
    let (first, last) = (0, frames.len() - 1);
    let mut most = 0f32;
    let mut gap = (0f32, String::new());
    let (mut shifted, mut size) = (0f32, 1.0);
    if let Some(sk) = skeleton {
        let a = bones_of(&d, sk)?;
        let local = |f: usize, b: usize| {
            let m = &rows[0][f].bones;
            a.bones[b].parent.as_ref().and_then(|p| a.bones.get_index_of(p)).map_or(m[b], |p| m[p].inverse() * m[b])
        };
        for b in 0..a.bones.len().min(rows[0][0].bones.len()) {
            let start = local(first, b);
            most = (0..frames.len()).map(|f| { let x = local(f, b); turned(&start, &x).max(start.translation.distance(x.translation) * 100.0) }).fold(most, f32::max);
            let g = turned(&start, &local(last, b));
            if g > gap.0 {
                gap = (g, a.bones.get_index(b).unwrap().0.clone());
            }
            if !mv.root || a.bones[b].parent.is_some() {
                shifted = shifted.max(start.translation.distance(local(last, b).translation).into());
            }
        }
        size = s.doc.mesh_of(name)?.bounds().size().z.max(1e-6);
    } else {
        for (n, row) in objects.iter().zip(&rows) {
            let start = row[0].matrix_world;
            most = row.iter().map(|x| turned(&start, &x.matrix_world).max(start.translation.distance(x.matrix_world.translation) * 100.0)).fold(most, f32::max);
            let g = turned(&start, &row[last].matrix_world);
            if g > gap.0 {
                gap = (g, n.to_string());
            }
        }
    }
    if most < 0.5 {
        say("moves", "still", 0.0, "nothing moves".into());
    }
    r["turns"] = num(most);
    if mv.cyclic {
        r["loop_gap"] = num(gap.0);
        if gap.0 > 0.1 {
            say("loop", "turned", gap.0, format!("it jumps when it starts again: {} is turned by {:.1} degrees at the end (0.1 at most)", gap.1, gap.0));
        } else if shifted > size * 0.002 {
            say("loop", "shifted", shifted, format!("it jumps when it starts again: a bone is {:.1} cm away from where it began", shifted * 100.0));
        }
    }
    let Some(sk) = skeleton else { return Ok(r) };

    // the skin, moved as an engine does it
    let m = s.doc.mesh_of(name)?.clone();
    let a = bones_of(&d, sk)?.clone();
    let on = on_bones(&m, &a);
    let rest_inverse: Vec<Affine3A> = a.bones.values().map(|b| Affine3A::from_mat4(b.rest_matrix()).inverse()).collect();
    // at rest, the mesh in the space of the armature
    let to_arm = s.matrix_world(sk)?.inverse() * s.matrix_world(name)?;
    let base: Vec<Vec3> = m.positions.iter().map(|p| to_arm.transform_point3(*p)).collect();
    let posed = |f: usize, base: &[Vec3], on: &[Vec<(usize, f32)>]| -> Vec<Vec3> {
        let x = &rows[0][f];
        let by: Vec<Affine3A> = x.bones.iter().zip(&rest_inverse).map(|(m, r)| x.matrix_world * *m * *r).collect();
        base.iter().zip(on).map(|(p, w)| if w.is_empty() { x.matrix_world.transform_point3(*p) } else { w.iter().map(|(b, w)| by[*b].transform_point3(*p) * *w).sum() }).collect()
    };
    let skin: Vec<Vec<Vec3>> = (0..rows[0].len()).into_par_iter().map(|f| posed(f, &base, &on)).collect();
    let b = Aabb::from_points(&base);
    let tall = b.size().z.max(1e-6);

    let stiff = stiff_of(&m);
    let mut worst: BTreeMap<u32, f32> = BTreeMap::new();
    for e in m.edges.iter() {
        let [i, j] = [e[0] as usize, e[1] as usize];
        let (Some(g), true) = (stiff[i], stiff[i] == stiff[j]) else { continue };
        let long = base[i].distance(base[j]);
        if long < tall * 1e-3 {
            continue;
        }
        let x = skin.iter().map(|p| (p[i].distance(p[j]) / long - 1.0).abs()).fold(0.0, f32::max);
        let w = worst.entry(g).or_default();
        *w = w.max(x);
    }
    if let Some((g, x)) = worst.iter().max_by(|a, b| a.1.total_cmp(b.1)) {
        r["stiff_bends"] = num(*x);
        if *x > 0.01 {
            say("stiff", "bends", *x, format!("{} bends: an edge changes its length by {} (1 % at most)", m.vertex_groups[*g as usize].trim_start_matches("stiff."), percent(*x)));
        }
    }
    if matches!(kind, Kind::Human | Kind::Beast | Kind::Bird) {
        let main: Vec<Option<usize>> = on.iter().map(|w| w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)).collect();
        let named = |b: usize| a.bones.get_index(b).unwrap().0.clone();
        let depth = depths(&a);
        let side: Vec<Option<bool>> = (0..a.bones.len()).map(|b| leg_side(&named(b))).collect();
        // what stands are the limbs that reach the ground at rest, of people only their feet; a body that lies must not slide.
        // Skin that hangs on something else too is a seam or a hem
        let person = kind == Kind::Human && side.iter().flatten().count() >= 4;
        let firm = |v: usize, limb: usize| on[v].iter().filter(|w| depth[w.0].1 == limb).map(|w| w.1).sum::<f32>() > 0.75;
        let mut limb: Vec<Option<usize>> = main.iter().enumerate().map(|(v, b)| b.map(|b| (b, depth[b])).filter(|(b, d)| d.0 == 0 || firm(v, d.1) && (!person || d.0 >= 3 && side[*b].is_some())).map(|(_, d)| d.1)).collect();
        let mut low: BTreeMap<usize, f32> = BTreeMap::new();
        for (l, p) in limb.iter().zip(&base) { if let Some(l) = l { let z = low.entry(*l).or_insert(f32::MAX); *z = z.min(p.z) } }
        limb.iter_mut().for_each(|l| if l.is_some_and(|l| l != usize::MAX && low[&l] > b.min.z + 0.03 * tall) { *l = None });
        let whose = |v: usize| main[v].map_or("a point".into(), &named);
        let (slide, under) = feet(&skin, tall, mv, &limb);
        r["under_ground"] = num(under.0);
        // whoever ends lying lies on the trunk, with a skirt below it or not: not on an ear, a hat or the heels
        let one_of = |b: usize, words: &[&str]| { let n = named(b).to_lowercase(); words.iter().any(|w| n.contains(w)) };
        let seat = |b: usize| one_of(b, &["hip", "pelvis", "thigh", "upperleg", "upper_leg", "upleg", "skirt", "coat", "robe"]);
        let hips = (0..a.bones.len()).find(|b| depth[*b].0 == 0 && one_of(*b, &["hip", "pelvis"]));
        if let (Some(h), Some(x), Some(last), false) = (hips, rows[0].last(), skin.last(), mv.cyclic) {
            let up = (x.matrix_world * x.bones[h] * rest_inverse[h]).transform_vector3(Vec3::Z).normalize_or(Vec3::Z);
            let mut under: Vec<Vec3> = last.iter().zip(&main).filter(|(_, b)| b.is_some_and(seat)).map(|(p, _)| *p).collect();
            // clothes may be a mesh of their own on the same skeleton
            for n in s.doc.with_descendants(sk).into_iter().filter(|n| n != name && !n.contains("_collision") && !n.contains("_LOD")) {
                let Ok(m) = s.doc.mesh_of(&n) else { continue };
                let on = on_bones(m, &a);
                let to_arm = s.matrix_world(sk)?.inverse() * s.matrix_world(&n)?;
                let base: Vec<Vec3> = s.doc.mesh_of(&n)?.positions.iter().map(|p| to_arm.transform_point3(*p)).collect();
                let held = |w: &Vec<(usize, f32)>| w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).is_some_and(|w| seat(w.0));
                under.extend(posed(rows[0].len() - 1, &base, &on).into_iter().zip(&on).filter(|(_, w)| held(w)).map(|(p, _)| p));
            }
            let gap = carries(under, tall * 0.03);
            let dead = ["die", "death", "dead"].iter().any(|n| mv.name.to_lowercase().contains(n));
            if (dead || up.z < 0.77) && gap < f32::MAX {
                r["lies_above_ground"] = num(gap / tall);
                if gap > tall * 0.02 {
                    let v = (0..last.len()).min_by(|a, b| last[*a].z.total_cmp(&last[*b].z)).unwrap_or(0);
                    say("feet", "hovers", gap, format!("it ends lying, but its seat is {:.1} cm above the ground ({} of the height, 2 % at most); {} holds it up", gap * 100.0, percent(gap / tall), whose(v)));
                }
            }
        }
        // a game moves the thing itself, and nobody knows how fast it goes at each moment of a leap or a turn
        if mv.root || mv.turn == 0.0 && (mv.cyclic || mv.way.is_none()) {
            r["feet_slide"] = num(slide.0);
            if slide.0 > 0.01 {
                say("feet", "slides", slide.0, format!("{} slides {:.1} cm on the ground until frame {} (1 cm at most)", whose(slide.2), slide.0 * 100.0, frames[slide.1]));
            }
        }
        if under.0 > tall * 0.015 {
            say("feet", "under", under.0, format!("{} goes {:.1} cm into the ground at frame {}", whose(under.2), under.0 * 100.0, frames[under.1]));
        }
        // upper arms and thighs always touch the trunk, and the elbows of a beast fold into its chest
        let folds = |b: usize, v: usize| { let x = &a.bones[b]; let d = x.tail - x.head; kind != Kind::Human && (base[v] - x.head).dot(d) < 0.6 * d.length_squared() };
        let (deep, f, v) = through(&m, &main, &base, &skin, |b| depth[b].0 == 0, |b, v| depth[b].0 > 3 || depth[b].0 == 3 && !folds(b, v));
        r["through_the_body"] = num(deep / tall);
        if deep > tall * 0.02 {
            say("through", "body", deep, format!("{} goes {:.1} cm into the body at frame {} ({} of the height, 2 % at most)", whose(v), deep * 100.0, frames[f], percent(deep / tall)));
        }
        if kind == Kind::Human {
            let one = through(&m, &main, &base, &skin, |b| side[b] == Some(true), |b, _| side[b] == Some(false) && depth[b].0 >= 2);
            let other = through(&m, &main, &base, &skin, |b| side[b] == Some(false), |b, _| side[b] == Some(true) && depth[b].0 >= 2);
            let (deep, f, v) = if one.0 > other.0 { one } else { other };
            r["through_the_leg"] = num(deep / tall);
            if deep > tall * 0.02 {
                say("through", "leg", deep, format!("{} goes {:.1} cm into the other leg at frame {} ({} of the height, 2 % at most)", whose(v), deep * 100.0, frames[f], percent(deep / tall)));
            }
        }
    }
    Ok(r)
}
/// How high the lowest part is that is as wide as this in every direction: a sheath or a tail that sticks out carries nobody.
fn carries(mut p: Vec<Vec3>, wide: f32) -> f32 {
    p.sort_by(|a, b| a.z.total_cmp(&b.z));
    let mut out = [[f32::MAX, f32::MIN]; 4];
    for p in p {
        for (o, d) in out.iter_mut().zip([[1.0, 0.0], [0.0, 1.0], [0.7071, 0.7071], [0.7071, -0.7071]]) {
            let x = p.x * d[0] + p.y * d[1];
            *o = [o[0].min(x), o[1].max(x)];
        }
        if out.iter().all(|o| o[1] - o[0] >= wide) { return p.z }
    }
    f32::MAX
}
/// How far something is off, metres, in which frame, and at which vertex.
type Off = (f32, usize, usize);
/// How far a foot slides while it stands, and how far anything goes under the ground. `limb` says for each vertex to which
/// foot it belongs: each is measured on its own, `None` is not a foot.
fn feet(skin: &[Vec<Vec3>], tall: f32, mv: &Move, limb: &[Option<usize>]) -> (Off, Off) {
    type Way = genga_core::glam::Vec2;
    let floor = tall * 0.006;
    let mut under: Off = (0.0, 0, 0);
    for (f, s) in skin.iter().enumerate() {
        for (i, p) in s.iter().enumerate() { if -p.z > under.0 { under = (-p.z, f, i) } }
    }
    // points that are down in two frames after each other, and how they went over the ground
    let steps: Vec<Vec<(usize, Way)>> = skin
        .windows(2)
        .map(|w| (0..w[0].len()).filter(|i| limb[*i].is_some() && w[0][*i].z < floor && w[1][*i].z < floor).map(|i| (i, vec2(w[1][i].x - w[0][i].x, w[1][i].y - w[0][i].y))).collect())
        .collect();
    // a sash that touches the ground is no body that lies on it
    let trunk = limb.iter().filter(|l| **l == Some(usize::MAX)).count();
    let steps: Vec<Vec<(usize, Way)>> = steps.into_iter().map(|mut s| {
        if s.iter().filter(|x| limb[x.0] == Some(usize::MAX)).count() * 30 < trunk { s.retain(|x| limb[x.0] != Some(usize::MAX)) }
        s
    }).collect();
    let mean = |s: &[(usize, Way)]| s.iter().map(|x| x.1).sum::<Way>() / s.len().max(1) as f32;
    // in place the ground runs backwards, always equally fast: as fast as the move says it goes
    let down: Vec<Way> = steps.iter().filter(|s| !s.is_empty()).map(|s| mean(s)).collect();
    let ground = if mv.cyclic && !mv.root && !down.is_empty() { down.iter().sum::<Way>() / down.len() as f32 } else { Way::ZERO };
    let ground = match mv.way.map(|w| vec2(w[0], w[1]).length() / steps.len().max(1) as f32) {
        Some(fast) if ground != Way::ZERO => ground.normalize_or_zero() * fast,
        _ if ground.length() > tall * 0.004 => ground,
        _ => Way::ZERO,
    };
    let mut gone: BTreeMap<usize, Way> = BTreeMap::new();
    let mut slide: Off = (0.0, 0, 0);
    for (f, s) in steps.iter().enumerate() {
        gone = s.iter().map(|(i, d)| (*i, gone.get(i).copied().unwrap_or_default() + *d - ground)).collect();
        // a sole rolls: what counts is the point that stays best
        let mut least: BTreeMap<usize, (f32, usize)> = BTreeMap::new();
        for (i, d) in &gone {
            let x = least.entry(limb[*i].unwrap()).or_insert((f32::MAX, *i));
            if d.length() < x.0 { *x = (d.length(), *i) }
        }
        for (d, i) in least.into_values() { if d > slide.0 { slide = (d, f + 1, i) } }
    }
    (slide, under)
}
/// How many joints each bone is away from the trunk, and with which bone its limb begins.
fn depths(a: &Armature) -> Vec<(usize, usize)> {
    let trunk = |n: &str| { let n = n.to_lowercase(); ["hip", "pelvis", "spine", "chest", "neck", "head", "body", "trunk", "root"].iter().any(|k| n.contains(k)) };
    (0..a.bones.len())
        .map(|b| {
            let (mut k, mut limb, mut n) = (0, usize::MAX, Some(a.bones.get_index(b).unwrap().0.clone()));
            while let Some(x) = n.filter(|x| !trunk(x) && k < 64) {
                k += 1;
                limb = a.bones.get_index_of(&x).unwrap();
                n = a.bones[&x].parent.clone();
            }
            (k, limb)
        })
        .collect()
}
/// Which leg a bone belongs to: left = true.
fn leg_side(name: &str) -> Option<bool> {
    let n = name.to_lowercase();
    if !["leg", "thigh", "shin", "calf", "foot", "toe"].iter().any(|k| n.contains(k)) { return None }
    let end = |c: char| [format!(".{c}"), format!("_{c}"), format!("-{c}")].iter().any(|e| n.ends_with(e) || n.contains(&format!("{e}.")));
    if n.contains("left") || end('l') { Some(true) } else if n.contains("right") || end('r') { Some(false) } else { None }
}
/// How deep points of some bones (`limb`) go into the skin of others (`body`), deeper than at rest.
fn through(m: &Mesh, main: &[Option<usize>], base: &[Vec3], skin: &[Vec<Vec3>], body: impl Fn(usize) -> bool, limb: impl Fn(usize, usize) -> bool) -> Off {
    let is_trunk = |v: u32| main[v as usize].is_some_and(&body);
    let faces: Vec<&[u32]> = m.faces().filter(|f| f.iter().all(|v| is_trunk(*v))).collect();
    let limb: Vec<usize> = (0..main.len()).filter(|v| main[*v].is_some_and(|b| limb(b, *v))).collect();
    if faces.len() < 50 || limb.is_empty() {
        return (0.0, 0, 0);
    }
    let few: Vec<usize> = limb.iter().copied().step_by((limb.len() / 1500).max(1)).collect();
    let near = 0.01 * Aabb::from_points(base).size().z;
    let inside = |p: &[Vec3]| -> Vec<f32> {
        let Ok(body) = Mesh::from_polygons(p.to_vec(), &faces, &[]) else { return vec![0.0; few.len()] };
        let tree = MeshBvh::new(&body);
        // the trunk is open where the limbs were: what lies under such a hole is not inside. How often the skin goes around a point
        let around = |q: Vec3| body.faces().flat_map(|f| (2..f.len()).map(|k| {
            let [a, b, c] = [f[0], f[k - 1], f[k]].map(|v| (body.positions[v as usize] - q).normalize_or_zero());
            a.dot(b.cross(c)).atan2(1.0 + a.dot(b) + b.dot(c) + c.dot(a))
        }).collect::<Vec<_>>()).sum::<f32>() / std::f32::consts::TAU;
        few.iter()
            .map(|v| {
                let q = p[*v];
                match tree.nearest(q, f32::MAX) {
                    Some(h) if (q - h.position).dot(h.normal) < 0.0 && tree.contains(q) && (h.distance < near || around(q) > 0.6) => h.distance,
                    _ => 0.0,
                }
            })
            .collect()
    };
    let rest = inside(base);
    let step = (skin.len() / 40).max(1);
    let worse = |a: Off, b: Off| if b.0 > a.0 { b } else { a };
    let each = |(f, p): (usize, &Vec<Vec3>)| inside(p).iter().zip(&rest).zip(&few).map(|((d, r), v)| (d - r, f, *v)).fold((0.0, 0, 0), worse);
    skin.par_iter().enumerate().step_by(step).map(each).reduce(|| (0.0, 0, 0), worse)
}
