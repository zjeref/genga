//! `asset.rig`: what makes a model move. People, animals, birds and plants get a skeleton; chests, cars and
//! windmills get parts of their own that turn around their hinge or axle.

mod beast;
mod chains;
mod check;
mod cut;
mod human;
mod kinds;
mod layers;
mod machine;
mod openable;
mod sketch;
mod stiff;
mod vehicle;
mod volume;
#[cfg(test)]
mod tests;

use super::{num, xyz};
use crate::*;
use genga_core::*;
use genga_geo::bvh::MeshBvh;
pub(super) use human::character;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

/// What a model is, for its movements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    /// nothing moves by itself: house, barrel, shoe
    Object,
    /// a lid or door: chest, box, cupboard
    Openable,
    /// wheels: car, cart, bicycle
    Vehicle,
    /// a turning part: windmill, propeller, fan
    Machine,
    /// sways: tree, flower
    Plant,
    /// two legs and two arms: people, goblins, robots
    Human,
    /// four legs: fox, horse, lizard
    Beast,
    /// two legs and two wings
    Bird,
    /// snake, fish, spider, octopus
    Other,
}
impl Kind {
    pub const ALL: [Kind; 9] = [Kind::Object, Kind::Openable, Kind::Vehicle, Kind::Machine, Kind::Plant, Kind::Human, Kind::Beast, Kind::Bird, Kind::Other];
    pub fn name(self) -> &'static str {
        ["object", "openable", "vehicle", "machine", "plant", "human", "beast", "bird", "other"][self as usize]
    }
}
/// How joints are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum LookWith {
    Shape,
    Network,
}
/// Which parts must not bend.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum Stiff {
    /// true: the vertex groups named stiff.*, or armour, helmets and buckles that are found (default); false: everything bends
    Found(bool),
    /// only the parts at these places on the surface, world space
    At(Vec<[f32; 3]>),
    /// only these objects, materials or vertex groups
    Named(Vec<String>),
}
impl Default for Stiff {
    fn default() -> Self {
        Stiff::Found(true)
    }
}

/// Make a model ready to move, whatever it is: builds the skeleton or cuts out the parts that turn, and binds the surface to it.
///
/// Works for models from pictures, scans and files, from their shape alone. The model stands upright (Z up) and looks to -Y; people hold their arms away from the body and their legs apart. The answer has a picture with the skeleton drawn in: look at it. If a joint is wrong, call it again with that joint in `points`: a rig that was made here is replaced.
///
/// human: bones named and turned as in Godot's humanoid profile, so moves of other figures fit. beast: hips, spine, neck, head, tail, ears, legs with .L and .R. openable, vehicle, machine: no bones but mesh objects of their own (lid, door_L, wheel_FL, rotor) with their origin on the hinge or axle. Armour and other hard parts keep their shape: each follows one bone whole.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Rig {
    /// the mesh, or all meshes of the model; default: the selection or the only mesh
    object: Option<Names>,
    /// default: people and animals are told by their shape; for anything else say it
    kind: Option<Kind>,
    /// people: "network" (default) = neural networks look at them, trained on pictures with non-commercial terms, check before you sell (vision.setup); "shape" = from the shape alone, for a figure with its arms away from the body and its legs apart. Without a `kind`, "network" also names the model. Everything else always goes by its shape
    joints: Option<LookWith>,
    /// joints that you know better, in world space: {"leftKnee": [x, y, z]}. The answer lists the names of this model
    points: Option<BTreeMap<String, [f32; 3]>>,
    /// hard parts: true (default) takes the vertex groups named stiff.* or finds them, false = none, or only those at these places [[x, y, z]] or with these names (objects, materials, vertex groups)
    stiff: Option<Stiff>,
    /// things to put into the hands: mesh objects with their origin at the grip and their long axis along Z. The first goes into the right hand, the second into the left
    held: Option<Names>,
    /// name of the new armature
    name: Option<String>,
    /// people: find the fingers (default true); false = hands are one bone
    fingers: Option<bool>,
    /// also throw away a skeleton that was not made here
    #[serde(default)]
    replace: bool,
    /// where to save the picture
    picture: Option<String>,
}

fn rig(s: &mut Session, p: Rig) -> Result<Value> {
    let held = match &p.held {
        None => vec![],
        Some(n) => s.targets(Some(n))?,
    };
    if held.len() > 2 {
        return Err(Error::invalid(format!("`held` has {} things, but there are two hands", held.len())));
    }
    let objects = meshes(s, p.object.as_ref(), &held)?;
    free(s, &objects, p.replace)?;
    s.progress(0.02, "looking at the model")?;
    let (kind, guess) = match p.kind {
        Some(k) => (k, None),
        None if p.joints == Some(LookWith::Network) => { let g = kinds::find(s, &objects)?; (g.kind, Some(g)) }
        None => (kinds::by_shape(s, &objects)?, None),
    };
    if !held.is_empty() && kind != Kind::Human {
        return Err(Error::invalid(format!("only people hold things in their hands; this is \"{}\". Parent \"{}\" with object.parent", kind.name(), held[0])));
    }
    let network = kind == Kind::Human && p.joints.unwrap_or(PEOPLE) == LookWith::Network;
    let points = p.points.unwrap_or_default();
    if let Some((n, _)) = points.iter().find(|(_, v)| !Vec3::from(**v).is_finite()) {
        return Err(Error::invalid(format!("the place of {n} is not a number")));
    }
    let job = Job { objects, points, stiff: p.stiff.unwrap_or_default(), held, name: p.name, fingers: p.fingers.unwrap_or(true), picture: p.picture, network };
    let word = guess.as_ref().map(|g| g.word);
    let triangles = |s: &Session, names: &[String]| names.iter().filter_map(|n| s.doc.mesh_of(n).ok()).map(|m| m.corner_verts.len() - 2 * m.face_count()).sum::<usize>();
    let before = triangles(s, &job.objects);
    let old = if matches!(kind, Kind::Human | Kind::Beast) { Some(Whole::of(s, &job.objects)?) } else { None };
    let mut r = match kind {
        Kind::Human => human::rig(s, &job)?,
        Kind::Beast => beast::rig(s, &job)?,
        Kind::Openable => openable::rig(s, &job, word)?,
        Kind::Vehicle => vehicle::rig(s, &job)?,
        Kind::Machine => machine::rig(s, &job)?,
        Kind::Plant | Kind::Bird | Kind::Other => chains::rig(s, &job, kind)?,
        Kind::Object => {
            s.doc.object_mut(&job.objects[0])?.props.insert(KIND.into(), json!("object"));
            json!({ "armature": null, "parts": [], "next": "nothing on it moves by itself; if that is wrong, pass `kind`" })
        }
    };
    // cutting hands and belt apart must not cost anything either
    if let Some(old) = old {
        let gone = cut::compare(&old, &Whole::of(s, &job.objects)?).0;
        if gone > 0.01 { return Err(Error::other(format!("{:.0} % of the surface would have been lost while parts that only touch were cut; the model was not changed. This is a bug in Genga", gone * 100.0))); }
    }
    // a model that nothing could be cut out of cleanly is a fixed object now
    if r.get("kind").is_none() { r["kind"] = json!(kind.name()); }
    let mut now = job.objects.clone();
    now.extend(r["parts"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).filter(|p| !job.objects.contains(p) && !job.held.contains(p)));
    let after = triangles(s, &now);
    r["triangles"] = json!([before, after]);
    if after as f32 > 1.1 * before as f32 { s.note(format!("{after} triangles instead of {before}: {} % more", (100.0 * (after as f32 / before as f32 - 1.0)).round())); }
    if let Some(g) = guess {
        r["looks_like"] = json!(g.word);
        r["kind_certainty"] = json!((g.sure * 100.0).round() / 100.0);
    }
    Ok(r)
}

/// How people are looked at when nobody says it.
const PEOPLE: LookWith = LookWith::Network;

/// One call, checked.
struct Job {
    objects: Vec<String>,
    points: BTreeMap<String, [f32; 3]>,
    stiff: Stiff,
    held: Vec<String>,
    name: Option<String>,
    fingers: bool,
    picture: Option<String>,
    /// find the joints of people with the networks
    network: bool,
}

/// All meshes of a model as one surface in world space.
struct Whole {
    mesh: Mesh,
    bvh: MeshBvh,
    /// first vertex and first face of each object
    start: Vec<[usize; 2]>,
    /// colour (sRGB) and metal of each face
    color: Vec<Vec3>,
    metal: Vec<f32>,
    /// the material has a map of its metal, and there is none here: grey cloth is no steel
    cloth: Vec<bool>,
}
impl Whole {
    fn of(s: &mut Session, objects: &[String]) -> Result<Whole> {
        let (mut at, mut faces, mut start) = (vec![], vec![], vec![]);
        let (mut color, mut metal, mut cloth) = (vec![], vec![], vec![]);
        for n in objects {
            let t = s.matrix_world(n)?;
            let m = s.doc.mesh_of(n)?;
            let first = at.len() as u32;
            start.push([at.len(), faces.len()]);
            at.extend(m.positions.iter().map(|p| t.transform_point3(*p)));
            let flip = t.matrix3.determinant() < 0.0;
            faces.extend(m.faces().map(|f| { let mut f: Vec<u32> = f.iter().map(|v| v + first).collect(); if flip { f.reverse() } f }));
            let slots = m.face_material.iter().max().map_or(1, |m| *m as usize + 1);
            let o = s.doc.object(n)?;
            let paints: Vec<_> = (0..slots).map(|i| {
                let name = o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten()).unwrap_or_default();
                (genga_io::paint::paint(&s.doc, &name, 1024), genga_io::paint::level(&s.doc, &name, "Metallic", 512))
            }).collect();
            let uv = m.uv_maps.get(m.active_uv).map(|u| &u.data);
            for f in 0..m.face_count() {
                let r = m.face_range(f);
                let n = r.len().max(1) as f32;
                let at = uv.map_or(Vec2::ZERO, |uv| r.map(|c| uv[c]).sum::<Vec2>() / n);
                let (p, l) = &paints[(m.material_of(f) as usize).min(slots - 1)];
                color.push(texel(p, at));
                metal.push(l.at(at));
                cloth.push(l.mapped() && l.at(at) < 0.1);
            }
        }
        let mesh = Mesh::from_polygons(at, &faces, &[])?;
        let bvh = MeshBvh::new(&mesh);
        Ok(Whole { mesh, bvh, start, color, metal, cloth })
    }
    fn bounds(&self) -> Aabb {
        self.mesh.bounds()
    }
}
fn texel(p: &genga_io::paint::Paint, uv: Vec2) -> Vec3 {
    let Some(i) = &p.picture else { return Vec3::from(color::linear_to_srgb8(p.color.truncate().to_array()).map(|c| c as f32 / 255.0)) };
    let f = vec2(uv.x.rem_euclid(1.0), 1.0 - uv.y.rem_euclid(1.0)) * vec2(i.width() as f32, i.height() as f32);
    let q = i.get_pixel((f.x as u32).min(i.width() - 1), (f.y as u32).min(i.height() - 1)).0;
    vec3(q[0] as f32, q[1] as f32, q[2] as f32) / 255.0
}

/// The meshes of the model: the named ones and, for anything else, those below it.
fn meshes(s: &Session, names: Option<&Names>, held: &[String]) -> Result<Vec<String>> {
    let is_mesh = |n: &String| s.doc.object(n).is_ok_and(|o| matches!(o.data, ObjectData::Mesh(_))) && !held.contains(n);
    let all: Vec<String> = s.doc.objects.keys().filter(|n| is_mesh(n)).cloned().collect();
    let roots = match names {
        None if all.len() == 1 => all,
        n => s.targets(n)?,
    };
    let mut out: IndexSet<String> = IndexSet::new();
    for n in roots {
        out.extend(s.doc.with_descendants(&n).into_iter().filter(is_mesh));
    }
    if out.is_empty() {
        return Err(Error::invalid("there is no mesh in this selection; name the mesh of the model in `object`"));
    }
    if let Some(n) = out.iter().find(|n| s.doc.mesh_of(n).is_ok_and(|m| m.face_count() == 0)) {
        return Err(Error::invalid(format!("\"{n}\" has no faces")));
    }
    Ok(out.into_iter().collect())
}

/// Take the old skeleton away from the meshes.
fn free(s: &mut Session, objects: &[String], replace: bool) -> Result<()> {
    for n in objects {
        let old = s.doc.object(n)?.modifiers.iter().find_map(|m| match &m.kind {
            ModifierKind::Armature { object: Some(o), .. } => Some(o.clone()),
            _ => None,
        });
        let Some(old) = old else { continue };
        let ours = s.doc.object(&old).is_ok_and(|o| o.props.contains_key(KIND));
        if !replace && !ours {
            return Err(Error::invalid(format!("\"{n}\" already follows the skeleton \"{old}\": pose that one, or pass \"replace\": true for a new one")));
        }
        forget(s, n, &old)?;
    }
    Ok(())
}
/// The custom property that says what a model is.
pub(super) const KIND: &str = "asset_kind";

/// The custom property of a mesh that says where some of its bones are. The weights that such a mesh has for them stay.
const JOINTS: &str = "joints";

/// Take the old skeleton away from a mesh; it stays where it is at rest.
fn forget(s: &mut Session, n: &str, old: &str) -> Result<()> {
    let bones: IndexSet<String> = match &s.doc.object(old).map(|o| o.data.clone()) {
        Ok(ObjectData::Armature(a)) => s.doc.armature(a)?.bones.keys().cloned().collect(),
        _ => IndexSet::new(),
    };
    let given = s.doc.object(n)?.props.get(JOINTS).cloned().unwrap_or_default();
    let bones: IndexSet<String> = bones.into_iter().filter(|b| given.get(b).is_none()).collect();
    // things in its hands keep their place
    let children: Vec<String> = s.doc.objects.iter().filter(|(k, o)| o.parent.as_deref() == Some(old) && (*k == n || o.parent_bone.is_some())).map(|(k, _)| k.clone()).collect();
    s.doc.object_mut(n)?.modifiers.retain(|m| !matches!(&m.kind, ModifierKind::Armature { .. }));
    for c in children {
        let world = s.matrix_world(&c)?;
        let o = s.doc.object_mut(&c)?;
        (o.parent, o.parent_bone, o.matrix_parent_inverse) = (None, None, Mat4::IDENTITY);
        s.set_matrix_world(&c, world)?;
    }
    let m = s.doc.mesh_of_mut(n)?;
    let keep: Vec<Option<u32>> = { let mut k = 0; m.vertex_groups.iter().map(|g| (!bones.contains(g)).then(|| { k += 1; k - 1 })).collect() };
    let rows: Vec<Vec<VertWeight>> = m.deform.to_rows(m.vert_count()).into_iter().map(|r| r.into_iter().filter_map(|w| Some(VertWeight { group: (*keep.get(w.group as usize)?)?, ..w })).collect()).collect();
    m.vertex_groups.retain(|g| !bones.contains(g));
    m.deform = Deform::from_rows(&rows);
    let user = s.doc.objects.values().any(|o| o.parent.as_deref() == Some(old) || o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object: Some(x), .. } if x == old)));
    if !user {
        s.sub("object.delete", json!({ "objects": old }))?;
    }
    Ok(())
}

/// Put a new armature into the scene and bind the meshes to it, hard parts whole. Its name and the hard parts.
fn install(s: &mut Session, job: &Job, whole: &Whole, armature: Armature, place: Affine3A, kind: Kind) -> Result<(String, Vec<Value>, Value)> {
    let base = job.name.clone().unwrap_or_else(|| format!("{} Rig", job.objects[0]));
    let name = unique_name(&base, |n| s.doc.objects.contains_key(n) || s.doc.armatures.contains_key(n));
    s.doc.armatures.insert(name.clone(), std::sync::Arc::new(armature));
    let mut o = Object::new(ObjectData::Armature(name.clone()));
    o.show_in_front = true;
    o.props.insert(KIND.into(), json!(kind.name()));
    s.doc.add_object(&name, o);
    s.set_matrix_world(&name, place)?;
    let a = s.doc.armature(&name)?.clone();
    let human = kind == Kind::Human;
    let mut soft = super::anim::skin(s, &name, &job.objects, human, None)?;
    let mut again = None;
    let mut volume = None;
    if human || kind == Kind::Beast {
        let body = layers::Anatomy::of(&a, !human);
        let mut shapes = volume::shapes(s, job, place)?;
        let whole_body = volume::Volume::new(&shapes, None, &body);
        // animals stand free on four legs: nothing of them touches
        soft = if human { whole_body.part(&a) } else { whole_body }.skin(&a, &shapes, &soft, None);
        let (z, cuts) = layers::unfuse(s, job, whole, &a, &soft, &shapes, &body)?;
        if cuts > 0 {
            s.note(format!("{cuts} places where parts only touch each other were cut and closed"));
            soft = super::anim::skin(s, &name, &job.objects, human, None)?;
            again = Some(Whole::of(s, &job.objects)?);
            shapes = volume::shapes(s, job, place)?;
        }
        let v = volume::Volume::new(&shapes, Some(&z), &body);
        soft = v.skin(&a, &shapes, &soft, Some(&z));
        volume = Some((v, shapes, z));
    }
    let whole = again.as_ref().unwrap_or(whole);
    let (plates, list, notes) = stiff::plates(s, job, whole, &a, &soft, place.inverse(), human)?;
    notes.into_iter().for_each(|n| s.note(n));
    let fixed = stiff::mark(s, job, &plates)?;
    let mut last = soft;
    if let Some((v, shapes, z)) = &volume {
        v.stiffen(&a, shapes, &fixed, Some(z), &mut last);
        volume::soles(&a, shapes, &fixed, &mut last);
        layers::drop_lids(s, job, z, &mut last)?;
    } else if !plates.is_empty() {
        last = super::anim::skin(s, &name, &job.objects, human, Some(&fixed))?;
    }
    let size = whole.bounds().size().max_element();
    let meshes: Vec<std::sync::Arc<Mesh>> = job.objects.iter().map(|n| s.doc.mesh_of(n).cloned()).collect::<Result<_>>()?;
    let mut pieces = vec![];
    for (k, n) in job.objects.iter().enumerate() {
        let to_rig = place.inverse() * s.matrix_world(n)?;
        if s.doc.object(n)?.props.contains_key(JOINTS) { layers::keep_given(&meshes[k], &a, &mut last[k]); }
        pieces.push(check::Piece { mesh: &meshes[k], at: meshes[k].positions.iter().map(|q| to_rig.transform_point3(*q)).collect() });
    }
    let skin = check::count(&pieces, &last, &a, size);
    if last.iter().any(|w| w.far) {
        s.note("the skeleton is not where the mesh is; look at the picture");
    }
    for (n, w) in job.objects.iter().zip(&last) {
        super::anim::write_groups(s.doc.mesh_of_mut(n)?, &a, &w.rows);
    }
    s.sub("armature.bind", json!({ "armature": name, "objects": job.objects, "method": "keep" }))?;
    Ok((name, list, skin))
}

/// Save the picture of the finished rig and give its path.
fn show(job: &Job, picture: image::RgbImage) -> Result<String> {
    pictures::store(&image::DynamicImage::ImageRgb8(picture).to_rgba8(), job.picture.as_deref(), "rig").map(|p| p.to_string_lossy().into_owned())
}

pub(super) fn register(r: &mut Registry) {
    r.op("asset.rig", rig);
}
