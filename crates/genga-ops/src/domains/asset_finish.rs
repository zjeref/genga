//! `asset.finish`: what was modelled out of many objects becomes one light thing with one material and
//! one set of textures, ready for a game. The objects it is made of stay and can be changed.

use super::{mesh::remake::{self, BakeOptions, Extra, Look, Map}, num, xyz};
use crate::*;
use genga_core::*;
use genga_geo::{bvh::MeshBvh, decimate, edit::{Clear, Delete, bisect, delete}, finish, join, topo::Topo, uv};
use genga_render::shaders::painter::Body;
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.finish", run);
    r.op("asset.part", part);
}

/// Turn modelled objects into one finished game asset: `{"objects": "Chest", "name": "chest"}`.
///
/// Glass and water stay see-through: they become a second material, `<name> glass`. Lamps that hang on it come along. Called again with the same `name` it takes the place of the older version, also in its linked copies.
///
/// Modifiers are applied, pieces joined, faces that nobody can see removed, normals and UVs made, and all materials (also procedural ones) and wear baked into one material with one set of textures. Objects with a `joint` (see asset.joint) and what hangs on them become moving parts: lid, door, wheel. The objects it was made of are hidden, not changed: show, change and call this again for a new version. Afterwards: asset.move, asset.export.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Finish {
    /// what it is made of, with everything parented to them. Default: what the asset `name` was made of, or else all visible models
    objects: Option<Names>,
    /// name of the asset; default: name of the first object, in small letters
    name: Option<String>,
    /// most triangles, all parts together. Default by the largest side: 1200 up to 0.3 m, 2500 up to 1 m, 5000 above, and more when a thing of many pieces would lose its shape with so few. More are only reduced when needed, details then go into the normal map
    faces: Option<usize>,
    /// pixels per side: 256 to 4096 (default 1024)
    texture: Option<u32>,
    /// pixels per metre instead of `texture`: the same number for all assets of a game makes them equally sharp. The texture gets the next size that holds it
    texel_density: Option<f32>,
    /// 0 new .. 1 ruined: ages all its materials first, like material.wear, which can also steer it
    wear: Option<f32>,
    /// objects that are only painted on, as bumps in the normal map: rivets, screws, seams, letters
    detail: Option<Names>,
    /// hard edges look round over this many metres, without more triangles; 0 = razor-sharp. Default: 0.6% of the size
    round: Option<f32>,
    /// the point that is 0, 0, 0 in the game: "ground" (default: below the middle), "center", "origin" (where the scene has 0, 0, 0) or [x, y, z]
    pivot: Option<Pivot>,
    /// objects (hidden or not) whose shapes things bump into, each as one convex solid; default: one is found, or up to 4 for a large thing with openings
    collision: Option<Names>,
    /// every one of `objects` becomes an asset of its own, named after it, with its own origin as pivot; all share one material and one texture. For kits and sets; `name` is the name of the set
    #[serde(default)]
    each: bool,
    /// pieces of the same shape and material use the same place in the texture: much sharper, but they show the same marks. Default: as `each`
    share: Option<bool>,
    /// materials that get a second set of textures of the same size, for example wood and metal of a stone kit. The asset then has two materials
    apart: Option<Names>,
    /// keep the objects it is made of visible
    #[serde(default)]
    keep: bool,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Pivot {
    Named(PivotName),
    At([f32; 3]),
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum PivotName {
    Ground,
    Center,
    Origin,
}

/// Say what a piece is for in a game, before asset.finish: a lid that turns (`{"objects": "Lid", "joint": "hinge", "axis": "-x", "max": 110}`), rivets that are only painted on (`{"objects": "Rivet*", "painted": true}`), a shape to bump into (`{"objects": "Hull", "collision": true}`).
///
/// A part moves with everything parented to it, around its own origin: put an empty on the hinge and parent the lid to it. The pose without turn about the axis is "closed".
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PartP {
    objects: Names,
    /// hinge (lid, door, lever), slide (drawer, sliding door), wheel, rotor (propeller, mill), or none to take it back
    joint: Option<Joint>,
    /// what it turns about or slides along, of the object itself. Default: "-x" for a hinge, "-y" for a slide, "x" for a wheel, "z" for a rotor
    axis: Option<Value>,
    /// how far: degrees for a hinge (default 100), metres for a slide (default 0.5)
    max: Option<f32>,
    /// wheels: radius in metres; default: measured
    radius: Option<f32>,
    /// wheels: does it steer? default false
    steer: Option<bool>,
    /// name of the part in the game; default: name of the object in small letters
    name: Option<String>,
    /// only painted on the surface below it: colour, bumps and shadow without a triangle
    painted: Option<bool>,
    /// not shown, but things bump into it: one convex solid
    collision: Option<bool>,
    /// pixels per metre compared with the other pieces: 0.5 = half as sharp, for what nobody looks at closely; 1 = usual
    sharp: Option<f32>,
    /// not shown: the box that a kit piece fills. What goes beyond it is cut off and left open, so that neighbours fit without a seam
    cell: Option<bool>,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Joint {
    Hinge,
    Slide,
    Wheel,
    Rotor,
    None,
}
fn part(s: &mut Session, p: PartP) -> Result<Value> {
    let names = s.targets(Some(&p.objects))?;
    if let Some(x) = p.sharp.filter(|x| !(0.1..=4.0).contains(x)) { return Err(Error::invalid(format!("\"sharp\" is {x}; it goes from 0.1 (blurred) over 1 (usual) to 4"))) }
    let axis = match &p.axis {
        Some(a) => Some(genga_geo::select::direction(a)?),
        None => None,
    };
    for n in &names {
        let radius = match (p.joint, p.radius) {
            (Some(Joint::Wheel), None) => Some(s.bounds(n)?.size().z * 0.5),
            (_, r) => r,
        };
        let o = s.doc.object_mut(n)?;
        if let Some(j) = p.joint {
            JOINT.iter().for_each(|k| { o.props.shift_remove(*k); });
            let (name, usual, max) = match j {
                Joint::None => continue,
                Joint::Hinge => ("hinge", Vec3::NEG_X, Some(100.0)),
                Joint::Slide => ("slide", Vec3::NEG_Y, Some(0.5)),
                Joint::Wheel => ("wheel", Vec3::X, None),
                Joint::Rotor => ("rotor", Vec3::Z, None),
            };
            o.props.insert("joint".into(), json!(name));
            o.props.insert("axis".into(), xyz(axis.unwrap_or(usual)));
            if let Some(m) = p.max.or(max) { o.props.insert("max".into(), num(m)); }
            if j == Joint::Wheel { o.props.insert("steer".into(), json!(p.steer.unwrap_or(false))); }
        } else if (p.axis.is_some() || p.max.is_some() || p.steer.is_some()) && !o.props.contains_key("joint") {
            return Err(Error::invalid(format!("\"{n}\" has no joint yet: pass \"joint\": \"hinge\", \"slide\", \"wheel\" or \"rotor\"")));
        } else {
            if let Some(a) = axis { o.props.insert("axis".into(), xyz(a)); }
            if let Some(m) = p.max { o.props.insert("max".into(), num(m)); }
            if let Some(m) = p.steer { o.props.insert("steer".into(), json!(m)); }
        }
        if let Some(r) = radius { o.props.insert("radius".into(), num(r)); }
        if let Some(v) = &p.name { o.props.insert("part".into(), json!(v)); }
        if let Some(v) = p.sharp { o.props.insert(SHARP.into(), num(v)); }
        for (k, v) in [(PAINTED, p.painted), (COLLISION, p.collision), (CELL, p.cell)] {
            match v {
                Some(true) => { o.props.insert(k.into(), json!(true)); }
                Some(false) => { o.props.shift_remove(k); }
                None => {}
            }
        }
        if p.collision == Some(true) || p.cell == Some(true) { (o.hide_viewport, o.hide_render) = (true, true) }
    }
    Ok(json!({ "objects": names }))
}

/// One object that goes into it.
struct Piece {
    name: String,
    /// object space
    mesh: Arc<Mesh>,
    body: Body,
    materials: Vec<Option<String>>,
    /// which part it moves with
    part: usize,
    detail: bool,
    /// pixels per metre compared with the others
    sharp: f32,
}
/// The body (with `each`: all bodies come first) and what moves on it.
struct Part {
    name: String,
    /// the object with the joint; none for a body
    joint: Option<String>,
    /// in the scene
    pivot: Vec3,
    /// a body is its own parent
    parent: usize,
    /// where it stands while it is painted, far from the others
    stand: Vec3,
    cell: Option<Aabb>,
}
const JOINT: [&str; 5] = ["joint", "axis", "max", "radius", "steer"];
const MADE_OF: &str = "asset_made_of";
const SET: &str = "asset_set";
const MADE: &str = "finished_as";
/// What hangs on a finished asset and belongs to it: its moving parts, shapes to bump into, lights.
const PART: &str = "asset_part";
pub(super) const SHARP: &str = "sharp";
pub(super) const PAINTED: &str = "painted_on";
pub(super) const COLLISION: &str = "collision";
/// On a shape to bump into that nobody gave: the export may take a better one.
pub(super) const FOUND: &str = "collision_found";
pub(super) const CELL: &str = "cell";
/// On a finished piece of a kit: the box it was cut to, as two corners. It is open there on purpose.
pub(super) const CUT_TO: &str = "asset_cell";
/// The set of faces that light goes through, beside 0 and what is `apart`.
const GLASS: u8 = 2;
/// Bent by more than this, an edge is a hard edge.
const HARD: f32 = 0.88;

/// The turn about an axis taken out of a rotation: a lid modelled open is closed again.
fn without_twist(q: Quat, axis: Vec3) -> Quat {
    let along = axis * vec3(q.x, q.y, q.z).dot(axis);
    let twist = Quat::from_xyzw(along.x, along.y, along.z, q.w);
    if twist.length_squared() < 1e-9 { q } else { q * twist.normalize().inverse() }
}
fn axis_of(o: &Object) -> Vec3 {
    o.props.get("axis").and_then(|a| serde_json::from_value::<[f32; 3]>(a.clone()).ok()).map_or(Vec3::Z, Vec3::from).normalize_or(Vec3::Z)
}
fn is_solid(o: &Object) -> bool {
    matches!(o.data, ObjectData::Mesh(_) | ObjectData::Curve(_) | ObjectData::Font(_))
}

fn run(s: &mut Session, p: Finish) -> Result<Value> {
    // what it is made of
    let old: Vec<String> = match &p.name {
        Some(n) => s.doc.objects.iter().filter(|(k, o)| o.props.contains_key(MADE_OF) && (*k == n || o.props.get(SET).is_some_and(|x| x == n))).map(|(k, _)| k.clone()).collect(),
        None => vec![],
    };
    // a copy of a piece of a set says the same about itself; the first one is the piece
    let mut known: Vec<&Value> = vec![];
    let old: Vec<String> = old.iter().filter(|n| { let v = &s.doc.objects[*n].props[MADE_OF]; let new = !known.contains(&v); known.push(v); new }).cloned().collect();
    let roots: Vec<String> = match &p.objects {
        Some(o) => s.targets(Some(o))?,
        None if !old.is_empty() => old.iter().flat_map(|n| serde_json::from_value::<Vec<String>>(s.doc.objects[n].props[MADE_OF].clone()).unwrap_or_default()).collect(),
        _ => s.doc.objects.iter().filter(|(_, o)| o.parent.is_none() && !o.hide_viewport && !o.props.contains_key(MADE_OF)).map(|(n, _)| n.clone()).filter(|n| s.doc.with_descendants(n).iter().any(|n| is_solid(&s.doc.objects[n]))).collect(),
    };
    if let Some(n) = roots.iter().find(|n| s.doc.objects.get(*n).is_none_or(|o| o.props.contains_key(MADE_OF))) {
        return Err(Error::invalid(format!("\"{n}\" is a finished asset already; pass the objects it is made of, or its name as \"name\" to make it again")));
    }
    let details: Vec<String> = match &p.detail {
        Some(d) => s.targets(Some(d))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect(),
        None => vec![],
    };
    let mut names: IndexSet<String> = roots.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    names.extend(details.iter().cloned());
    let mut solids: Vec<String> = match &p.collision {
        Some(c) => s.targets(Some(c))?,
        None => vec![],
    };
    solids.extend(names.iter().filter(|n| s.doc.objects[*n].props.contains_key(COLLISION)).cloned());
    let cells: Vec<String> = names.iter().filter(|n| s.doc.objects[*n].props.contains_key(CELL)).cloned().collect();
    names.retain(|n| !s.doc.objects[n].props.contains_key(COLLISION) && !cells.contains(n));
    // hidden things are helpers, unless this operator hid them
    let hidden = |d: &Doc, n: &str| { let o = &d.objects[n]; (o.hide_viewport || o.hide_render) && !o.props.contains_key(MADE) };
    names.retain(|n| !hidden(&s.doc, n) && !n.contains("_collision"));
    if !names.iter().any(|n| is_solid(&s.doc.objects[n])) {
        return Err(Error::invalid("there is nothing to finish: pass \"objects\", the visible models it is made of"));
    }
    let name = p.name.clone().unwrap_or_else(|| roots[0].to_lowercase().replace(' ', "_"));
    if !p.each && (roots.contains(&name) || (!old.contains(&name) && s.doc.objects.contains_key(&name))) {
        return Err(Error::invalid(format!("there is an object \"{name}\" already; pass another \"name\" for the finished asset")));
    }

    if let Some(amount) = p.wear {
        let solid: Vec<&String> = names.iter().filter(|n| is_solid(&s.doc.objects[*n])).collect();
        let worn = json!({ "objects": solid, "amount": amount });
        s.sub("material.wear", worn)?;
    }

    // a copy in which everything stands closed and can be seen
    s.progress(0.02, "Collecting the pieces")?;
    let mut doc = s.doc.clone();
    for n in &names {
        let o = doc.object_mut(n)?;
        (o.hide_viewport, o.hide_render) = (false, false);
        if o.props.contains_key("joint") {
            let axis = axis_of(o);
            let q = without_twist(o.rotation(), axis);
            o.set_rotation(q);
        }
    }
    for n in cells.iter().chain(&solids) {
        let o = doc.object_mut(n)?;
        (o.hide_viewport, o.hide_render) = (false, false);
    }
    let frame = doc.scene.frame_current as f32;
    let e = s.eval_render(&doc, frame);
    // "Treasure Chest Lid" of "Treasure Chest" is a lid
    let own_name = |n: &str| match doc.objects[n].props.get("part").and_then(|v| v.as_str()) {
        Some(p) => p.to_string(),
        None => {
            let short = roots.iter().filter_map(|r| n.strip_prefix(r.as_str())).map(str::trim).find(|x| !x.is_empty() && !x.starts_with('.')).unwrap_or(n);
            short.split('.').next().unwrap_or(short).replace(' ', "_").to_lowercase()
        }
    };
    let body = |name: String, k: usize| Part { name, joint: None, pivot: Vec3::ZERO, parent: k, stand: Vec3::ZERO, cell: None };
    let mut parts: Vec<Part> = if p.each { roots.iter().enumerate().map(|(k, n)| body(own_name(n), k)).collect() } else { vec![body(name.clone(), 0)] };
    let bodies = parts.len();
    for n in names.iter().filter(|n| doc.objects[*n].props.contains_key("joint")) {
        parts.push(Part { joint: Some(n.clone()), pivot: e.objects[n].matrix_world.translation.into(), ..body(own_name(n), 0) });
    }
    let part_of = |n: &str, parts: &[Part]| {
        let mut at = Some(n.to_string());
        while let Some(n) = at {
            if let Some(i) = parts.iter().position(|p| p.joint.as_deref() == Some(&*n)) { return i }
            if p.each && let Some(k) = roots.iter().position(|r| *r == n) { return k }
            at = doc.objects[&n].parent.clone();
        }
        0
    };
    for i in bodies..parts.len() {
        let up = doc.objects[parts[i].joint.as_ref().unwrap()].parent.clone();
        parts[i].parent = up.map_or(0, |u| part_of(&u, &parts));
    }
    let mut pieces: Vec<Piece> = vec![];
    for i in e.instances.iter().filter(|i| names.contains(&*i.object)) {
        let Some(mesh) = e.objects[&*i.object].mesh.clone().filter(|m| m.face_count() > 0) else { continue };
        if pieces.last().is_some_and(|p| p.name == *i.object) { continue }
        pieces.push(Piece { name: i.object.to_string(), mesh, body: Body::of(i), materials: i.materials.to_vec(), part: part_of(&i.object, &parts), detail: details.iter().any(|d| **d == *i.object) || doc.objects[&*i.object].props.contains_key(PAINTED), sharp: doc.objects[&*i.object].props.get(SHARP).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32 });
    }
    if let Some(k) = (0..bodies).find(|k| !pieces.iter().any(|p| p.part == *k && !p.detail)) {
        return Err(Error::invalid(format!("\"{}\" has no model of its own that stands still: at least one visible model must have no joint", parts[k].name)));
    }
    // glass gets a material of its own, and hides nothing
    let glass: IndexMap<String, remake::Clear> = pieces.iter().filter(|p| !p.detail).flat_map(|p| p.materials.iter().flatten()).collect::<IndexSet<_>>().into_iter().filter_map(|m| Some((m.clone(), remake::clear(&doc, m)?))).collect();
    let is_clear = |m: Option<&Option<String>>| m.and_then(|m| m.as_ref()).is_some_and(|m| glass.contains_key(m));
    let modelled: usize = pieces.iter().map(|p| p.mesh.tri_count()).sum();
    let box_of = |f: &dyn Fn(&Piece) -> bool| pieces.iter().filter(|p| f(p)).fold(Aabb::EMPTY, |b, p| p.mesh.positions.iter().fold(b, |b, q| b.union(&Aabb::from_points(&[p.body.to_world.transform_point3(*q)]))));
    // the parts of one asset lie together; the biggest asset gives the measure
    let owner: Vec<usize> = (0..parts.len()).map(|mut k| { while parts[k].parent != k { k = parts[k].parent } k }).collect();
    let body_of = |k: usize| owner[k];
    let boxes: Vec<Aabb> = (0..bodies).map(|k| box_of(&|p| !p.detail && body_of(p.part) == k)).collect();
    let span = boxes.iter().map(|b| b.size().length()).fold(1e-4, f32::max);
    let pivots: Vec<Vec3> = (0..bodies).map(|k| match &p.pivot {
        None if p.each => e.objects[&roots[k]].matrix_world.translation.into(),
        None | Some(Pivot::Named(PivotName::Ground)) => { let b = box_of(&|p| p.part == k && !p.detail); b.center().with_z(b.min.z) }
        Some(Pivot::Named(PivotName::Center)) => boxes[k].center(),
        Some(Pivot::Named(PivotName::Origin)) => if p.each { e.objects[&roots[k]].matrix_world.translation.into() } else { Vec3::ZERO },
        Some(Pivot::At(p)) => Vec3::from(*p),
    }).collect();
    // every part by itself, so that an open lid does not lie in the dark
    // heights stay, because mud and rain ask for them
    let row = (parts.len() as f32).sqrt().ceil() as usize;
    for k in 0..parts.len() {
        if k < bodies { parts[k].pivot = pivots[k] }
        parts[k].stand = vec3((k % row) as f32 * span * 1.6, (k / row) as f32 * span * 1.6, parts[k].pivot.z);
    }
    for n in &cells {
        let k = part_of(n, &parts);
        let at = Affine3A::from_translation(-parts[k].pivot) * e.objects[n].matrix_world;
        let b = e.objects[n].mesh.as_ref().map_or(Aabb::EMPTY, |m| m.positions.iter().fold(Aabb::EMPTY, |b, p| b.union(&Aabb::from_points(&[at.transform_point3(*p)]))));
        parts[k].cell = Some(b);
    }

    for k in 0..bodies { floating(s, &pieces, &|p| !p.detail && body_of(p.part) == k, boxes[k].size().length()) }

    let limits: Vec<usize> = boxes.iter().map(|b| p.faces.unwrap_or_else(|| usual_faces(b.size().max_element())).max(12)).collect();
    s.progress(0.08, "Joining")?;
    let mut share = p.share.unwrap_or(p.each);
    let mut lows: Vec<Low> = vec![];
    let mut covered = 0;
    // what goes through the side of a cell keeps the same faces in every piece of the kit
    let mut ends = Ends::default();
    let mut raw = vec![];
    for (k, part) in parts.iter().enumerate() {
        let own: Vec<usize> = (0..pieces.len()).filter(|i| pieces[*i].part == k && !pieces[*i].detail).collect();
        let bare: Vec<Mesh> = own.iter().map(|i| { let p = &pieces[*i]; let mut m = (*p.mesh).clone(); m.uv_maps.clear(); m.colors.clear(); m.vertex_groups.clear(); m.deform = Default::default(); m.shape_keys.clear(); m.attributes.clear(); m.materials = p.materials.clone(); m }).collect();
        let list: Vec<join::Part> = own.iter().zip(&bare).map(|(i, m)| join::Part { mesh: m, transform: Affine3A::from_translation(-part.pivot) * pieces[*i].body.to_world, materials: None }).collect();
        let m = join::join(&list);
        let from: Vec<(u32, u32)> = own.iter().zip(&bare).flat_map(|(i, m)| (0..m.face_count() as u32).map(|f| (*i as u32, f))).collect();
        let clear = remake::clear_faces(&doc, &m, &[]);
        let (mut seen, open): (Vec<f32>, Vec<u64>) = finish::seen_where(&m, &clear).into_iter().unzip();
        // what it stands on needs few pixels
        let low = m.bounds().min.z;
        for (f, s) in seen.iter_mut().enumerate() {
            if m.face_verts(f).iter().all(|v| m.positions[*v as usize].z < low + 1e-3) { *s = s.min(0.05) }
        }
        let mut gone = finish::unneeded(&m, &seen);
        covered += gone.iter().filter(|g| **g).count();
        let through = part.cell.as_ref().map(|c| ends.collect(&m, c, &from, &pieces, &mut gone)).unwrap_or_default();
        raw.push((m, from, seen, open, gone, through));
    }
    for ((m, mut from, mut seen, mut open, mut gone, through), part) in raw.into_iter().zip(&parts) {
        if let Some(c) = &part.cell { ends.apply(&m, c, &from, &through, &mut gone) }
        let list: Vec<u32> = (0..m.face_count() as u32).filter(|f| gone[*f as usize]).collect();
        let m = if list.is_empty() { m } else { delete(&m, Delete::Faces, &list).mesh };
        let mut stays = gone.iter().map(|g| !g);
        from.retain(|_| stays.next().unwrap());
        let mut stays = gone.iter().map(|g| !g);
        seen.retain(|_| stays.next().unwrap());
        let mut stays = gone.iter().map(|g| !g);
        open.retain(|_| stays.next().unwrap());
        lows.push(Low { mesh: m, from, seen, open });
    }
    let count: usize = lows.iter().map(|m| m.mesh.tri_count()).sum();
    // a kit counts piece by piece
    let usual: usize = limits.iter().sum();
    let mut limit = usual;
    let reduced = count > limit;
    if reduced {
        s.progress(0.12, "Making it lighter")?;
        share = false;
        let keep = light(&lows, pieces.len(), limit);
        let split: Vec<(Mesh, Option<Mesh>)> = lows.iter().map(|l| {
            let (small, dense): (Vec<u32>, Vec<u32>) = (0..l.mesh.face_count() as u32).partition(|f| keep[l.from[*f as usize].0 as usize]);
            if small.is_empty() || dense.is_empty() { (l.mesh.clone(), None) } else { (delete(&l.mesh, Delete::Faces, &small).mesh, Some(delete(&l.mesh, Delete::Faces, &dense).mesh)) }
        }).collect();
        let kept: usize = split.iter().filter_map(|s| s.1.as_ref()).map(|m| m.tri_count()).sum();
        let lighter = |limit: usize| -> Vec<Mesh> {
            let by = (limit - kept) as f32 / (count - kept) as f32;
            split.iter().map(|(dense, small)| {
                let m = if dense.tri_count() > 24 { decimate::collapse(dense, by) } else { dense.clone() };
                match small { Some(s) => join::join(&[&m, s].map(|m| join::Part { mesh: m, transform: Affine3A::IDENTITY, materials: None })), None => m }
            }).collect()
        };
        let bent = |new: &[Mesh]| lows.iter().zip(new).map(|(l, n)| off(&l.mesh, n)).fold(0.0, f32::max);
        let mut to = limit;
        let mut new = lighter(to);
        // many small pieces take the triangles that the large ones need, and the thing is crushed
        while bent(&new) > BENT && to < limit * 4 && to < count {
            if p.faces.is_some() {
                s.note(format!("with {limit} triangles it loses its shape; try \"faces\": {}, or leave small pieces out", limit * 2));
                break;
            }
            to = to * 8 / 5;
            new = lighter(to);
        }
        if to > limit { s.note(format!("it has {to} triangles instead of the usual {limit} for its size, because it lost its shape with fewer")) }
        limit = to;
        for ((l, m), part) in lows.iter_mut().zip(new).zip(&parts) {
            // what just looked out before can lie inside now; a piece of a kit keeps its ends as they are
            l.mesh = if part.cell.is_some() { m } else { genga_geo::repair::drop_hidden_but_glass(&m, &remake::clear_faces(&doc, &m, &[])).0 };
            l.from.clear();
        }
    }
    lows.iter_mut().for_each(|l| finish::weigh_normals(&mut l.mesh, HARD));

    s.progress(0.18, "Unwrapping")?;
    let whole = join::join(&lows.iter().zip(&parts).map(|(l, p)| join::Part { mesh: &l.mesh, transform: Affine3A::from_translation(p.stand), materials: None }).collect::<Vec<_>>());
    let from: Vec<(u32, u32)> = lows.iter().flat_map(|l| l.from.iter().copied()).collect();
    // of pieces with the same shape only one is unwrapped and painted: the one that is covered least. What lies
    // under a post there is dark, so whoever shows this place gets a picture of its own
    let mut first: Vec<u32> = (0..whole.face_count() as u32).collect();
    if share {
        let shape: Vec<u64> = pieces.iter().map(|p| p.shape()).collect();
        let open: Vec<u64> = lows.iter().flat_map(|l| l.open.iter().copied()).collect();
        let mut alike: IndexMap<(u64, u32), Vec<u32>> = IndexMap::new();
        for (f, (piece, face)) in from.iter().enumerate() { alike.entry((shape[*piece as usize], *face)).or_default().push(f as u32) }
        for mut faces in alike.into_values() {
            faces.sort_by_key(|f| std::cmp::Reverse(open[*f as usize].count_ones()));
            let mut painted: Vec<u32> = vec![];
            for f in faces {
                let fits = |g: &&u32| (open[f as usize] & !open[**g as usize]).count_ones() <= 3;
                match painted.iter().find(fits) { Some(g) => first[f as usize] = *g, None => painted.push(f) }
            }
        }
    }
    let twins: Vec<u32> = (0..first.len() as u32).filter(|f| first[*f as usize] != *f).collect();
    let master = if twins.is_empty() { whole.clone() } else { delete(&whole, Delete::Faces, &twins).mesh };
    let t = Topo::new(&master);
    let mut layout = vec![Vec2::ZERO; master.corner_count()];
    if from.is_empty() {
        uv::project_smart(&t, &mut layout, None, 60f32.to_radians(), Vec3::ONE);
    } else {
        // piece by piece, so that a slanting board is unwrapped along its own sides
        let own: Vec<u32> = (0..first.len()).filter(|f| first[*f] == *f as u32).map(|f| from[f].0).collect();
        let mut chosen = vec![false; own.len()];
        let mut a = 0;
        while a < own.len() {
            let b = (a..own.len()).find(|b| own[*b] != own[a]).unwrap_or(own.len());
            chosen[a..b].fill(true);
            uv::project_smart(&t, &mut layout, Some(&chosen), 60f32.to_radians(), Vec3::ONE);
            chosen[a..b].fill(false);
            a = b;
        }
    }
    let area: f64 = (0..master.face_count()).map(|f| master.face_normal_raw(f).length() as f64 * 0.5).sum();
    if !from.is_empty() {
        let mut most = vec![0f32; first.len()];
        for (f, s) in lows.iter().flat_map(|l| &l.seen).enumerate() { let m = &mut most[first[f] as usize]; *m = m.max(*s) }
        let of = |v: &dyn Fn(usize) -> f32| -> Vec<f32> { (0..first.len()).filter(|f| first[*f] == *f as u32).map(v).collect() };
        finish::shrink_hidden(&t, &mut layout, &of(&|f| most[f]), &of(&|f| pieces[from[f].0 as usize].sharp));
    }
    finish::split_long(&t, &mut layout, (area / 0.7).sqrt() as f32 * 0.8);
    // which set of textures a face is painted in
    let apart = match &p.apart { Some(a) => super::material::materials(&s.doc, a)?, None => vec![] };
    let second: Vec<u8> = (0..whole.face_count()).map(|f| match whole.materials.get(whole.material_of(f) as usize) {
        m if is_clear(m) => GLASS,
        Some(Some(m)) if apart.contains(m) => 1,
        _ => 0,
    }).collect();
    let own: Vec<u8> = (0..first.len()).filter(|f| first[*f] == *f as u32).map(|f| second[f]).collect();
    let sets: Vec<u8> = [0, 1, GLASS].into_iter().filter(|x| own.contains(x)).collect();
    let solid = sets.iter().filter(|x| **x != GLASS).count().max(1);
    let area = sets[..solid].iter().map(|x| {
        (0..master.face_count()).filter(|f| own[*f] == *x).map(|f| { let r = master.face_range(f); let n = r.len(); (0..n).map(|i| layout[r.start + i].perp_dot(layout[r.start + (i + 1) % n]) as f64).sum::<f64>().abs() * 0.5 }).sum::<f64>()
    }).fold(0.0, f64::max);
    let size = match (p.texture, p.texel_density) {
        (Some(n), _) if !(16..=8192).contains(&n) => return Err(Error::invalid(format!("\"texture\" is {n}; a texture has 256 to 4096 pixels per side, for example 1024"))),
        (Some(n), _) => n,
        (None, Some(d)) if d > 0.0 => (((area / 0.68).sqrt() * d as f64) as u32).next_power_of_two().clamp(64, 4096),
        _ if p.each => 2048,
        _ => 1024,
    };
    // eight pixels between islands: a neighbour's colour comes in only where the picture is an eighth of its size
    // and there is little to see on a pane
    let pixels: Vec<u32> = (0..sets.len()).map(|i| if i < solid { size } else { (size / 4).max(64) }).collect();
    let mut density = sets.iter().zip(&pixels).map(|(x, size)| {
        let gap = if *size >= 1024 { 8.0 } else { 4.0 };
        let chosen: Vec<bool> = own.iter().map(|o| o == x).collect();
        uv::pack(&t, &mut layout, Some(&chosen), &uv::Pack { margin: gap / *size as f32, rotate: true, scale: true }).scale * *size as f32
    }).collect::<Vec<f32>>();
    density.truncate(solid);
    // and the others point to the same place
    let mut all_uv: Vec<Vec2> = Vec::with_capacity(whole.corner_count());
    let mut at = vec![0u32; first.len()];
    let mut k = 0;
    for f in 0..first.len() { if first[f] == f as u32 { at[f] = k; k += 1 } }
    for f in &first { all_uv.extend_from_slice(&layout[master.face_range(at[*f as usize] as usize)]) }
    let mut target = master.clone();
    uv::set_uv(&mut target, Some("UVMap"), layout);

    // the pieces as they were modelled, to read from
    let radius = p.round.unwrap_or(span * 0.006).max(0.0);
    let read = |glazed: bool| -> Result<(Look, Extra, Vec<Map>)> {
        let mut look = Look::default();
        let mut rims = finish::Rims::new(radius.max(span * 1e-3));
        let mut painted = vec![];
        for x in &pieces {
            // glass and what is behind it are read one by one, and glass makes no dark corners
            let other: Vec<u32> = if glass.is_empty() || x.detail { vec![] } else { (0..x.mesh.face_count() as u32).filter(|f| is_clear(x.materials.get(x.mesh.material_of(*f as usize) as usize)) != glazed).collect() };
            if !other.is_empty() && other.len() == x.mesh.face_count() { continue }
            let mut m = if other.is_empty() { (*x.mesh).clone() } else { delete(&x.mesh, Delete::Faces, &other).mesh };
            painted.push(x.detail);
            finish::weigh_normals(&mut m, HARD);
            let place = Affine3A::from_translation(parts[x.part].stand - parts[x.part].pivot) * x.body.to_world;
            if radius > 0.0 {
                let thin = (m.bounds().size() * vec3(place.matrix3.x_axis.length(), place.matrix3.y_axis.length(), place.matrix3.z_axis.length())).min_element();
                rims.add(&m, place, look.bodies.len() as u32, HARD, radius.min(thin * 0.25).max(radius * 0.1))
            }
            look.add_body(&RenderMesh::from_mesh(&m), Body { to_world: place, to_object: place.inverse(), ..x.body }, x.materials.iter().cloned());
        }
        let shines = look.materials.iter().flatten().any(|m| doc.materials.get(m).is_some_and(|m| shines(m)));
        let mut maps = Map::LOOK.to_vec();
        if !glazed { maps.push(Map::Ao) }
        if shines { maps.push(Map::Emission) }
        let above = painted.contains(&true).then_some((span * 0.03, painted));
        Ok((look, Extra { round: (radius > 0.0).then_some(rims), above }, maps))
    };
    let mut o = BakeOptions { maps: vec![], size, reach: if reduced { span * 0.02 } else { span * 1e-4 }, far: span * 0.15, rays: 32, during: (0.2, 0.95) };
    let source = s.doc.clone();
    let mut baked = vec![];
    let mut from: Option<(bool, (Look, Extra, Vec<Map>))> = None;
    for (i, x) in sets.iter().enumerate() {
        if from.as_ref().is_none_or(|f| f.0 != (*x == GLASS)) { from = Some((*x == GLASS, read(*x == GLASS)?)) }
        let (_, (look, extra, maps)) = from.as_ref().unwrap();
        (o.maps, o.size) = (maps.clone(), pixels[i]);
        let others: Vec<u32> = (0..own.len() as u32).filter(|f| own[*f as usize] != *x).collect();
        let part = if others.is_empty() { RenderMesh::from_mesh(&target) } else { RenderMesh::from_mesh(&delete(&target, Delete::Faces, &others).mesh) };
        let step = 0.75 / sets.len() as f32;
        o.during = (0.2 + step * i as f32, 0.2 + step * (i + 1) as f32);
        baked.push(remake::bake_with(s, &source, look, &part, &o, extra)?);
    }
    let used = baked[..solid].iter().map(|b| b.used).sum::<f32>() / solid as f32;

    // put it into the document in place of an older version
    s.progress(0.96, "Putting it together")?;
    let before = old.iter().map(|n| forget(s, n)).collect::<Result<Vec<_>>>()?;
    let mut dresses = vec![];
    // closed glass, of which a game draws the outer side only
    let mut closed = false;
    for (i, b) in baked.into_iter().enumerate() {
        if sets[i] != GLASS {
            dresses.push(remake::dress(s, &if i == 0 { name.clone() } else { format!("{name}_{}", i + 1) }, b)?);
            continue;
        }
        // one material is as clear as its panes are together
        let (mut area, mut alpha, mut through) = (1e-12, 0.0, 0f32);
        for f in (0..whole.face_count()).filter(|f| second[*f] == GLASS) {
            let (a, c) = (whole.face_normal_raw(f).length(), glass[whole.materials[whole.material_of(f) as usize].as_ref().unwrap()]);
            (area, alpha, through) = (area + a, alpha + a * c.alpha, through.max(c.transmission));
        }
        let d = remake::dress_as(s, &format!("{name} glass"), b, Some(remake::Clear { transmission: through, alpha: (alpha / area).min(1.0) }))?;
        // a pane or a bottle has an outside and an inside; a single sheet is seen from both sides
        closed = pieces.iter().filter(|p| !p.detail).all(|p| {
            let (sum, all) = (0..p.mesh.face_count()).filter(|f| is_clear(p.materials.get(p.mesh.material_of(*f) as usize))).map(|f| p.mesh.face_normal_raw(f)).fold((Vec3::ZERO, 0.0), |s, n| (s.0 + n, s.1 + n.length()));
            sum.length() <= all * 0.25
        });
        dresses.push(d);
    }
    let mut second = second.into_iter();
    let mut made: Vec<String> = vec![];
    let mut corner = 0;
    let mut triangles = vec![0; bodies];
    for (k, (part, Low { mesh: mut m, .. })) in parts.iter().zip(lows).enumerate() {
        let n = m.corner_count();
        let uvs = all_uv[corner..corner + n].to_vec();
        corner += n;
        let set: Vec<u32> = second.by_ref().take(m.face_count()).map(|x| sets.iter().position(|s| *s == x).unwrap_or(0) as u32).collect();
        if let Some(one) = set.first().filter(|a| set.iter().all(|b| b == *a)) {
            m.face_material = Buf::new();
            m.materials = vec![Some(dresses[*one as usize].0.clone())];
        } else {
            m.materials = dresses.iter().map(|d| Some(d.0.clone())).collect();
            m.face_material = set.into();
        }
        uv::set_uv(&mut m, Some("UVMap"), uvs);
        if let Some(c) = &part.cell { m = cut_to(m, c)? }
        m.validate()?;
        triangles[body_of(k)] += m.tri_count();
        let mesh = s.doc.add_mesh(&part.name, m);
        let own = s.doc.add_object(&part.name, Object { data: ObjectData::Mesh(mesh), ..Default::default() });
        let o = s.doc.object_mut(&own)?;
        o.location = part.pivot;
        if let Some(j) = &part.joint {
            o.location -= parts[part.parent].pivot;
            o.parent = Some(made[part.parent].clone());
            o.props.insert(PART.into(), json!(true));
            for key in JOINT { if let Some(v) = doc.objects[j].props.get(key) { o.props.insert(key.into(), v.clone()); } }
        }
        if let Some(c) = &part.cell { o.props.insert(CUT_TO.into(), json!([xyz(c.min), xyz(c.max)])); }
        made.push(own);
    }
    let kind_of = |k: usize| {
        let joint = |j: &str| parts.iter().enumerate().any(|(i, p)| body_of(i) == k && p.joint.as_ref().is_some_and(|n| doc.objects[n].props["joint"] == j));
        if joint("wheel") { "vehicle" } else if joint("rotor") { "machine" } else if joint("hinge") || joint("slide") { "openable" } else { "object" }
    };
    let names_of_parts = made.clone();
    // things to bump into: what somebody gave, or a few simple ones
    let mut bumps: Vec<(usize, Vec<Vec3>)> = solids.iter().filter_map(|n| {
        let k = part_of(n, &parts);
        let to = Affine3A::from_translation(-parts[k].pivot) * e.objects.get(n)?.matrix_world;
        Some((k, e.objects[n].mesh.as_ref()?.positions.iter().map(|p| to.transform_point3(*p)).collect()))
    }).collect();
    let given: Vec<usize> = bumps.iter().map(|(k, _)| body_of(*k)).collect();
    for k in (0..parts.len()).filter(|k| !given.contains(&body_of(*k))) {
        // one is enough for small things and for what moves, up to four for the rest
        let moving = owner.iter().filter(|b| **b == body_of(k)).count() - 1;
        let most = if k >= bodies || boxes[k].size().max_element() < 0.6 { 1 } else { 4usize.saturating_sub(moving).max(1) };
        let own: Vec<Vec<Vec3>> = pieces.iter().filter(|p| p.part == k && !p.detail).map(|p| { let to = Affine3A::from_translation(-parts[k].pivot) * p.body.to_world; p.mesh.positions.iter().map(|q| { let q = to.transform_point3(*q); parts[k].cell.map_or(q, |c| q.clamp(c.min, c.max)) }).collect() }).collect();
        let (shapes, plain) = finish::solids(&own, most);
        if plain { s.note(format!("the collision shape of \"{}\" is only the box around it: it is flat or too uneven for a closer one; give your own with \"collision\"", names_of_parts[k])) }
        bumps.extend(shapes.into_iter().map(|s| (k, s)));
    }
    let mut numbers = vec![0; bodies];
    for (k, points) in bumps {
        let b = body_of(k);
        numbers[b] += 1;
        let Some(m) = finish::hull(&points).or_else(|| {
            s.note(format!("a collision shape of \"{}\" is flat: it got a hundredth of its size as thickness", names_of_parts[b]));
            finish::hull(&finish::boxed(&points))
        }) else { continue };
        let own = format!("{}_collision", names_of_parts[b]);
        let mesh = s.doc.add_mesh(&own, m);
        let own = if numbers[b] == 1 { own } else { format!("{own}_{}", numbers[b]) };
        let own = s.doc.add_object(&own, Object { data: ObjectData::Mesh(mesh), parent: Some(names_of_parts[k].clone()), hide_viewport: true, hide_render: true, ..Default::default() });
        let o = s.doc.object_mut(&own)?;
        o.props.insert(PART.into(), json!(true));
        if !given.contains(&b) { o.props.insert(FOUND.into(), json!(true)); }
        made.push(own);
    }
    // its lamps shine on in the game
    let mut lamps = 0;
    for n in &names {
        let ObjectData::Light(l) = &doc.objects[n].data else { continue };
        let l = (**doc.light(l)?).clone();
        if l.kind == LightKind::Sun { s.note(format!("\"{n}\" is a sun: it was left out, a level has its own")); continue }
        let k = part_of(n, &parts);
        let (_, turn, at) = e.objects.get(n).map_or(Affine3A::IDENTITY, |o| o.matrix_world).to_scale_rotation_translation();
        let own = format!("{}_light", names_of_parts[body_of(k)]);
        let light = s.doc.add_light(&own, l);
        let own = s.doc.add_object(&own, Object { data: ObjectData::Light(light), parent: Some(names_of_parts[k].clone()), location: at - parts[k].pivot, ..Default::default() });
        let o = s.doc.object_mut(&own)?;
        o.set_rotation(turn);
        o.props.insert(PART.into(), json!(true));
        made.push(own);
        lamps += 1;
    }
    for (n, o) in doc.objects.iter().filter(|(n, o)| matches!(o.data, ObjectData::Light(_)) && !names.contains(*n) && !o.hide_viewport && o.parent.is_none()) {
        if boxes.iter().any(|b| b.contains(o.location)) { s.note(format!("the light \"{n}\" is inside but does not hang on it, so it is no part of the asset: object.parent, then asset.finish again")) }
    }
    let shown = |d: &(String, serde_json::Map<String, Value>)| json!({ "material": d.0, "images": d.1.values().collect::<Vec<_>>() });
    let mut pictures = shown(&dresses[0]);
    if dresses.len() > 1 { pictures["more"] = dresses[1..].iter().map(shown).collect() }
    if closed {
        let look = match dresses.len() { 1 => &mut pictures, n => &mut pictures["more"][n - 2] };
        look["closed"] = json!(true);
    }
    for k in 0..bodies {
        let o = s.doc.object_mut(&made[k])?;
        o.props.insert("asset_kind".into(), json!(kind_of(k)));
        o.props.insert(MADE_OF.into(), json!(if p.each { std::slice::from_ref(&roots[k]) } else { &roots[..] }));
        o.props.insert("asset_look".into(), pictures.clone());
        if p.each { o.props.insert(SET.into(), json!(name)); }
    }
    if !p.keep {
        for n in &names {
            let k = body_of(part_of(n, &parts));
            let o = s.doc.object_mut(n)?;
            (o.hide_viewport, o.hide_render) = (true, true);
            o.props.insert(MADE.into(), json!(made[k]));
        }
    }
    let sizes = made[..bodies].iter().map(|n| Ok(s.bounds(n)?.size())).collect::<Result<Vec<Vec3>>>()?;
    for b in before { b.back(s)? }
    s.sub("object.select", json!({ "objects": made[..bodies] }))?;
    for (k, n) in triangles.iter().enumerate().filter(|(k, n)| **n > limits[*k] * limit / usual) {
        s.note(format!("\"{}\" has {n} triangles, more than asked for: the pieces are too many or too small to become lighter; leave some out or paint them on with \"detail\"", made[k]));
    }
    if used < 0.4 { s.note(format!("only {:.0}% of the texture is used: many small pieces need many gaps; join pieces or paint small ones on with \"detail\"", used * 100.0)) }
    let mut out = json!({ "triangles": triangles.iter().sum::<usize>(), "modelled_triangles": modelled, "hidden_faces_removed": covered, "texture": size, "pixels_per_metre": if let [d] = density[..] { json!(d.round()) } else { json!(density.iter().map(|d| d.round()).collect::<Vec<_>>()) }, "texture_used": num(used), "material": if solid == 1 { json!(dresses[0].0) } else { json!(dresses[..solid].iter().map(|d| &d.0).collect::<Vec<_>>()) } });
    if sets.last() == Some(&GLASS) { out["glass"] = json!(dresses[sets.len() - 1].0) }
    if lamps > 0 { out["lights"] = json!(lamps) }
    if p.each {
        let mut list = serde_json::Map::new();
        for k in 0..bodies { list.insert(made[k].clone(), json!({ "triangles": triangles[k], "solids": numbers[k], "size": xyz(sizes[k]), "kind": kind_of(k) })); }
        out["set"] = json!(name);
        out["assets"] = json!(list);
    } else {
        out["object"] = json!(made[0]);
        out["parts"] = json!(names_of_parts[1..]);
        out["kind"] = json!(kind_of(0));
        out["solids"] = json!(numbers[0]);
        out["size"] = xyz(sizes[0]);
        out["made_of"] = json!(roots);
    }
    Ok(out)
}

/// One part, light, around its own pivot; which piece and which of its faces every face comes from.
struct Low {
    mesh: Mesh,
    from: Vec<(u32, u32)>,
    /// how much of each face can be seen, and in which places
    seen: Vec<f32>,
    open: Vec<u64>,
}
impl Piece {
    /// The same number for pieces that look the same wherever they stand.
    fn shape(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        let m = &self.mesh;
        let t = &self.body.to_world.matrix3;
        let big = vec3(t.x_axis.length(), t.y_axis.length(), t.z_axis.length());
        // half a tenth of a millimetre
        for p in m.positions.iter() { (*p * big * 2e4).round().as_ivec3().to_array().hash(&mut h) }
        (&m.corner_verts[..], &m.face_offsets[..], &m.face_material[..], &self.materials, t.determinant() < 0.0).hash(&mut h);
        h.finish()
    }
}
/// Beside dense pieces the ones that are light already keep their shape: links of a chain, marks on a dial. They get
/// at most two thirds of the triangles.
fn light(lows: &[Low], pieces: usize, limit: usize) -> Vec<bool> {
    let mut count = vec![0; pieces];
    for l in lows { for (f, (p, _)) in l.from.iter().enumerate() { count[*p as usize] += l.mesh.face_verts(f).len() - 2 } }
    let mut small: Vec<usize> = (0..pieces).filter(|p| (1..=120).contains(&count[*p])).collect();
    small.sort_by_key(|p| count[*p]);
    let mut keep = vec![false; pieces];
    // without dense pieces all of them have to give
    if small.iter().map(|p| count[*p]).sum::<usize>() * 2 > count.iter().sum::<usize>() { return keep }
    let mut sum = 0;
    for p in small {
        sum += count[p];
        if sum * 3 > limit * 2 { break }
        keep[p] = true;
    }
    keep
}
/// Say which pieces hang in the air.
fn floating(s: &mut Session, pieces: &[Piece], mine: &dyn Fn(&Piece) -> bool, span: f32) {
    let list: Vec<&Piece> = pieces.iter().filter(|p| mine(p)).collect();
    if list.len() > 600 { return }
    let placed: Vec<Mesh> = list.iter().map(|p| { let mut m = (*p.mesh).clone(); m.positions.make_mut().iter_mut().for_each(|q| *q = p.body.to_world.transform_point3(*q)); m.touch(); m }).collect();
    let of = finish::touching(&placed, span * 0.003);
    let loose: Vec<usize> = (0..of.len()).filter(|i| of[*i] != 0).collect();
    let Some(one) = loose.first() else { return };
    let near = |i: usize| {
        let tree = MeshBvh::new(&placed[i]);
        (0..of.len()).filter(|j| of[*j] != of[i]).flat_map(|j| placed[j].positions.iter()).filter_map(|p| tree.nearest(*p, f32::INFINITY)).map(|h| h.distance).fold(f32::MAX, f32::min)
    };
    let more = if loose.len() > 1 { format!(" and {} more", loose.len() - 1) } else { String::new() };
    s.note(format!("\"{}\"{more} touches nothing: {:.1} mm from the next piece. Things look real when they go a few millimetres into each other", list[*one].name, near(*one) * 1000.0));
}
/// Pieces that go through the sides of a cell: which of their faces show in any of them. Were it decided one by
/// one, neighbours would not fit.
#[derive(Default)]
struct Ends(std::collections::HashMap<(u64, u32), bool>);
impl Ends {
    /// Pieces beyond the box go; returns those that go through it.
    fn collect(&mut self, m: &Mesh, cell: &Aabb, from: &[(u32, u32)], pieces: &[Piece], gone: &mut [bool]) -> Vec<(usize, usize, u64)> {
        let near = 1e-4;
        let mut through = vec![];
        let mut a = 0;
        while a < from.len() {
            let b = (a..from.len()).find(|b| from[*b].0 != from[a].0).unwrap_or(from.len());
            let all = Aabb::from_points(&(a..b).flat_map(|f| m.face_verts(f).iter().map(|v| m.positions[*v as usize])).collect::<Vec<_>>());
            if all.max.cmplt(cell.min + near).any() || all.min.cmpgt(cell.max - near).any() {
                gone[a..b].fill(true)
            } else if all.min.cmplt(cell.min - near).any() || all.max.cmpgt(cell.max + near).any() {
                let shape = pieces[from[a].0 as usize].shape();
                for f in a..b { *self.0.entry((shape, from[f].1)).or_default() |= !gone[f] }
                through.push((a, b, shape));
            }
            a = b;
        }
        through
    }
    fn apply(&self, m: &Mesh, cell: &Aabb, from: &[(u32, u32)], through: &[(usize, usize, u64)], gone: &mut [bool]) {
        let near = 1e-4;
        for (a, b, shape) in through { for f in *a..*b { gone[f] = !self.0[&(*shape, from[f].1)] } }
        for (f, gone) in gone.iter_mut().enumerate() {
            let b = Aabb::from_points(&m.face_verts(f).iter().map(|v| m.positions[*v as usize]).collect::<Vec<_>>());
            *gone |= b.max.cmplt(cell.min + near).any() || b.min.cmpgt(cell.max - near).any();
        }
    }
}
/// Cut along the sides of the box. Points on a side lie on it exactly.
fn cut_to(mut m: Mesh, cell: &Aabb) -> Result<Mesh> {
    for i in 0..3 {
        for (at, clear) in [(cell.min[i], Clear::Below), (cell.max[i], Clear::Above)] {
            let mut n = Vec3::ZERO;
            n[i] = 1.0;
            m = bisect(&m, &vec![true; m.face_count()], n * at, n, clear, false)?.mesh;
            m.positions.make_mut().iter_mut().filter(|p| (p[i] - at).abs() < 1e-4).for_each(|p| p[i] = at);
        }
    }
    m.touch();
    Ok(m)
}
/// Does it give light by itself?
fn shines(m: &Material) -> bool {
    m.node_tree.nodes.values().any(|n| {
        let on = |s: &str| m.node_tree.links.iter().any(|l| m.node_tree.nodes.get(&l.to_node).is_some_and(|t| std::ptr::eq(t, n)) && l.to_socket == s);
        n.kind == "ShaderNodeEmission" || n.kind == "ShaderNodeBsdfPrincipled" && (on("Emission Strength") || on("Emission Color") || n.inputs.get("Emission Strength").is_some_and(|v| v.as_f32() > 0.0))
    })
}
/// More than this share of its size away from where it was: the shape is lost.
const BENT: f32 = 0.012;
/// How far the surface of `new` is from the points of `old`, as a share of the size; one point in fifty may be farther.
fn off(old: &Mesh, new: &Mesh) -> f32 {
    let size = old.bounds().size().length();
    if new.tri_count() == 0 || size <= 0.0 { return 0.0 }
    let near = MeshBvh::new(new);
    let step = (old.positions.len() / 4000).max(1);
    let points: Vec<Vec3> = old.positions.iter().step_by(step).copied().collect();
    let mut far: Vec<f32> = points.par_iter().map(|p| near.nearest(*p, size * 0.1).map_or(0.1, |h| h.distance / size)).collect();
    let k = far.len() * 49 / 50;
    *far.select_nth_unstable_by(k, f32::total_cmp).1
}
/// Enough for a thing of this size (its largest side), when nobody said a number.
fn usual_faces(largest: f32) -> usize {
    if largest < 0.305 { 1200 } else if largest < 1.005 { 2500 } else { 5000 }
}
/// Goes when the asset it hangs on is deleted: nobody sees a shape to bump into, and a light alone was not asked for.
pub(super) fn goes_along(d: &Doc, n: &str) -> bool {
    let o = &d.objects[n];
    o.hide_viewport && n.contains("_collision") || o.props.contains_key(PART) && matches!(o.data, ObjectData::Light(_))
}
/// An older version of an asset: where it stood, what others hung on it, and who shares its shape.
struct Before {
    name: String,
    stood: Object,
    collections: Vec<String>,
    others: Vec<(String, Object)>,
    /// linked copy; does it get parts, shapes and lights like the asset itself?
    copies: Vec<(String, bool)>,
}
/// Take an older version of the asset away, with its material and pictures.
fn forget(s: &mut Session, name: &str) -> Result<Before> {
    let d = &s.doc;
    let stood = (*d.objects[name]).clone();
    let look = stood.props.get("asset_look").cloned().unwrap_or_default();
    let shape = match &stood.data { ObjectData::Mesh(m) => m.clone(), _ => String::new() };
    let wears = |m: &Mesh, look: &Value| m.materials.iter().flatten().any(|x| look["material"] == **x);
    // in files from before the mark, a part is known by its material
    let belongs = |n: &str| { let o = &d.objects[n]; !o.props.contains_key(MADE_OF) && (goes_along(d, n) || o.props.contains_key(PART) || matches!(&o.data, ObjectData::Mesh(m) if d.meshes.get(m).is_some_and(|m| wears(m, &look)))) };
    let below = |top: &str| {
        let (mut own, mut others, mut i) = (vec![top.to_string()], vec![], 0);
        while i < own.len() {
            let (mine, not): (Vec<String>, Vec<String>) = d.children_of(&own[i]).map(String::from).partition(|c| belongs(c));
            own.extend(mine);
            others.extend(not);
            i += 1;
        }
        (own, others)
    };
    let (mut gone, mut others) = below(name);
    let whole = gone.len() > 1;
    let mut copies = vec![];
    for (n, _) in d.objects.iter().filter(|(n, o)| *n != name && matches!(&o.data, ObjectData::Mesh(m) if *m == shape)) {
        let (mine, more) = below(n);
        copies.push((n.clone(), !whole || mine.len() > 1));
        others.extend(more.into_iter().filter(|c| d.objects[c].parent.as_ref() != Some(n)));
        gone.extend(mine.into_iter().skip(1));
    }
    let b = Before { name: name.into(), collections: d.collections_of(name).map(String::from).collect(), others: others.into_iter().map(|n| { let o = (*d.objects[&n]).clone(); (n, o) }).collect(), stood, copies };
    s.sub("object.delete", json!({ "objects": gone }))?;
    for look in std::iter::once(&look).chain(look["more"].as_array().into_iter().flatten()) {
        // a copy with a shape of its own still wears it
        if s.doc.meshes.iter().any(|(n, m)| *n != shape && wears(m, look)) { continue }
        if let Some(m) = look["material"].as_str() { let _ = s.doc.remove(Kind::Material, m); }
        for i in look["images"].as_array().into_iter().flatten().filter_map(|i| i.as_str()) { let _ = s.doc.remove(Kind::Image, i); }
    }
    Ok(b)
}
impl Before {
    /// The new version, which has the same name, takes its place.
    fn back(self, s: &mut Session) -> Result<()> {
        if !s.doc.objects.contains_key(&self.name) { return Ok(()) }
        let old = self.stood;
        let o = s.doc.object_mut(&self.name)?;
        (o.location, o.scale, o.rotation_mode, o.rotation_euler, o.rotation_quaternion, o.rotation_axis_angle) = (old.location, old.scale, old.rotation_mode, old.rotation_euler, old.rotation_quaternion, old.rotation_axis_angle);
        (o.parent, o.parent_bone, o.matrix_parent_inverse) = (old.parent, old.parent_bone, old.matrix_parent_inverse);
        (o.hide_viewport, o.hide_render) = (old.hide_viewport, old.hide_render);
        let new = (**s.doc.object(&self.name)?).clone();
        let parts: Vec<String> = s.doc.with_descendants(&self.name).into_iter().skip(1).filter(|n| s.doc.objects[n].props.contains_key(PART)).collect();
        for (i, c) in self.collections.iter().enumerate() { s.sub("collection.link", json!({ "collection": c, "objects": std::iter::once(&self.name).chain(&parts).collect::<Vec<_>>(), "also": i > 0 }))?; }
        for (c, whole) in self.copies {
            let o = s.doc.object_mut(&c)?;
            o.data = new.data.clone();
            o.materials.clear();
            for (k, v) in &new.props { if o.props.contains_key(k) { o.props.insert(k.clone(), v.clone()); } }
            if !whole { continue }
            let mut names: IndexMap<String, String> = [(self.name.clone(), c)].into();
            for n in &parts {
                let mut o = (*s.doc.objects[n]).clone();
                o.parent = o.parent.and_then(|q| names.get(&q).cloned());
                let copy = s.doc.add_object(n, o);
                names.insert(n.clone(), copy);
            }
        }
        // what others hung on it hangs there again, if its place is still there
        for (n, o) in self.others {
            if o.parent.as_ref().is_some_and(|q| s.doc.objects.contains_key(q)) && s.doc.objects.contains_key(&n) { *s.doc.object_mut(&n)? = o }
        }
        Ok(())
    }
}
