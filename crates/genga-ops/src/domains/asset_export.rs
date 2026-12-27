//! `asset.export`: one thing with everything that belongs to it as files a game engine opens without a setting.

use super::num;
use crate::{pictures::{Shot, sheet, shot, store}, *};
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_io::{ExportOptions, fbx, gltf::{self, Made}};
use genga_sim::Hull;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

mod group;
mod scene;
pub(super) use scene::laid;
pub(crate) use group::together;
#[cfg(test)]
mod tests;

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.export", export);
}

/// Write a finished asset for a game engine: `{"object": "goblin", "path": "out/goblin"}` gives a folder with goblin.glb and goblin.tscn for Godot 4, a picture and a report; for Unity and Unreal an .fbx with its textures.
///
/// Several things that stand together: `{"objects": ["table", "mug", "lantern"], "path": "game/corner"}` writes each kind of thing once and corner.tscn, which places all of them as they stand here.
///
/// Takes the object with its skeleton, its lights, its parts and what it holds. It stands at the origin and looks the way the engine expects, movements that go round are marked as loops, bones keep Godot's names, collision comes along. In Godot copy the folder into the project and drag the .tscn into a level.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExportAsset {
    /// the thing: any of its objects; can be left out when there is only one
    object: Option<String>,
    /// several things, lights too: a scene for each kind of thing and one with all of them in their places (Godot). Copies share a file
    objects: Option<Names>,
    /// the same with everything in this collection
    collection: Option<String>,
    /// folder to write into, it is made when missing
    path: String,
    /// default: the name of the folder
    name: Option<String>,
    /// what it is; default: what asset.create or asset.rig noted, else found out by its bones and parts
    kind: Option<Kind>,
    /// default godot
    engine: Option<Engine>,
    /// default: glb and tscn for Godot, glb for the web, fbx and glb for Unity and Unreal
    formats: Option<Vec<Format>>,
    /// only these movements, by name; default: all it has
    moves: Option<Vec<Pick>>,
    /// the shape that things bump into. Default: a capsule for whoever walks; every triangle for what stands still and is over 3 m (no pole), so that one can walk through a door or under an arch; simple convex solids for everything else. The answer says which it was
    collision: Option<Collision>,
    /// true: can be pushed and falls over, the scene is a RigidBody3D; a car with wheels drives. Default: true for cars, false for everything else
    loose: Option<bool>,
    /// default lit: takes every light of the level. toon: two steps of light and a line around it, by a small shader of its own in the Godot scene
    shading: Option<Shading>,
    /// draw preview.png; default true
    preview: Option<bool>,
    /// true: also keep the model as it is now, in the folder steps/, so that asset.open can bring it back; Godot ignores that folder. asset.create always does
    keep: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Kind { Object, Openable, Vehicle, Machine, Plant, Human, Beast, Bird, Other }
impl Kind {
    fn walks(self) -> bool {
        matches!(self, Kind::Human | Kind::Beast | Kind::Bird)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Engine { Godot, Unity, Unreal, Web }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Format { Glb, Fbx, /** ready scene for Godot */ Tscn }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Shading { Lit, Toon }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Collision {
    /// one convex solid, or a few when it is hollow or branches out
    Auto,
    /// one convex solid for each part
    Hull,
    /// every triangle; only for things that never move
    Exact,
    None,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Pick {
    Name(String),
    /// what asset.move answers
    Clip { name: String, action: Option<String>, r#loop: Option<bool> },
}

/// A movement as it goes into the files.
#[derive(Clone, Debug, Serialize)]
struct Move {
    name: String,
    r#loop: bool,
    seconds: f32,
    /// metres a second at which the game has to move it
    #[serde(skip_serializing_if = "Option::is_none")]
    speed: Option<Value>,
    /// when a foot comes down, a blow lands
    #[serde(skip_serializing_if = "Value::is_null")]
    marks: Value,
}
/// The thing on its own: at the origin, everything named as the files need it.
struct Asset {
    name: String,
    kind: Kind,
    doc: Doc,
    top: String,
    /// box around it as it stands, Genga's axes
    size: Aabb,
    /// the same without what is only held, like a weapon
    body: Aabb,
    moves: Vec<Move>,
    /// (part it moves with, solid in the space of that part)
    solids: Vec<(String, Hull)>,
    /// parts that things bump into with every triangle
    exact: Vec<String>,
    /// lighter copies for the distance: level, object
    lods: Vec<(u32, Object)>,
    loose: bool,
    /// metres it was moved up to stand on the ground
    lift: f32,
    /// drawn by the toon shader, with vertex colours that are no colours
    toon: bool,
    /// of a car that drives
    wheels: Vec<Wheel>,
    /// lights that the scene for Godot brings itself
    lamps: Vec<Lamp>,
    /// as it was before anything was done for the export
    own: Option<Doc>,
}
/// A light on the thing.
struct Lamp {
    light: Light,
    /// from the scene down to the part it moves with; empty: it stands still
    way: Vec<String>,
    /// in the space of that part, Genga's axes
    at: Affine3A,
    /// metres from what it shines on
    reach: f32,
}
impl Asset {
    /// Does the game move it about like a figure? A snake is no beast with legs and still crawls.
    fn walks(&self) -> bool {
        self.kind.walks() || self.kind == Kind::Other && self.moves.iter().any(|m| ["walk", "run", "crawl", "swim", "fly", "slither", "hop"].contains(&m.name.split(['_', ' ', '-']).next().unwrap_or("").to_lowercase().as_str()))
    }
}
/// Does everything go back by itself in Godot when the next clip leaves it out? Bones and faces do;
/// other nodes jump to the origin of their parent, so they have to rest there.
fn settles(json: &Value) -> bool {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let bones: Vec<Value> = list(&json["skins"]).iter().flat_map(|s| list(&s["joints"])).collect();
    let near = |v: &Value, to: &[f64]| v.is_null() || list(v).iter().zip(to).all(|(x, t)| (x.as_f64().unwrap_or(0.0) - t).abs() < 0.01);
    let fine = |t: &Value| {
        let n = &json["nodes"][t["node"].as_u64().unwrap_or(0) as usize];
        t["path"] == "weights" || bones.contains(&t["node"]) || near(&n["translation"], &[0.0; 3]) && near(&n["rotation"], &[0.0, 0.0, 0.0, 1.0]) && near(&n["scale"], &[1.0; 3])
    };
    !bones.is_empty() && list(&json["animations"]).iter().flat_map(|a| list(&a["channels"])).all(|c| fine(&c["target"]))
}
/// What the bones are called in the file, and how their axes were turned.
struct Bones {
    names: HashMap<String, &'static str>,
    turns: HashMap<String, Quat>,
}
struct Wheel {
    name: String,
    at: Vec3,
    radius: f32,
    steers: bool,
}

fn export(s: &mut Session, p: ExportAsset) -> Result<Value> {
    let dir = PathBuf::from(&p.path);
    if dir.extension().is_some_and(|e| ["glb", "gltf", "fbx", "tscn"].contains(&&*e.to_string_lossy().to_lowercase())) {
        return Err(Error::invalid(format!("`path` is the folder for all files, not one file: \"path\": \"{}\"", dir.with_extension("").display())));
    }
    if let Some(r) = group::several(s, &p)? { return Ok(r) }
    let engine = p.engine.unwrap_or(Engine::Godot);
    let formats = p.formats.clone().unwrap_or_else(|| match engine { Engine::Godot => vec![Format::Glb, Format::Tscn], Engine::Web => vec![Format::Glb], _ => vec![Format::Fbx, Format::Glb] });
    if formats.contains(&Format::Tscn) && (engine != Engine::Godot || !formats.contains(&Format::Glb)) {
        return Err(Error::invalid("the scene (tscn) is for Godot and stands on the .glb: \"formats\": [\"glb\", \"tscn\"]"));
    }
    let toon = p.shading == Some(Shading::Toon);
    if toon && !formats.contains(&Format::Tscn) {
        return Err(Error::invalid("\"shading\": \"toon\" is a shader in the scene for Godot, so it needs \"engine\": \"godot\" and \"formats\": [\"glb\", \"tscn\"]; other engines have toon shaders of their own"));
    }
    s.progress(0.05, "Collecting its parts")?;
    let mut a = collect(s, &p)?;
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    if let Some(d) = a.own.take() {
        let top = d.objects.iter().find(|(_, o)| o.parent.is_none()).map(|(n, _)| n.clone()).unwrap_or_default();
        super::asset::keep(s, &dir, d, &top)?;
    }
    // what grew from numbers grows once more, with its steps of detail and its wind
    if engine == Engine::Godot && p.formats.is_none() && let Some(o) = a.doc.objects.get(&a.top).cloned() && let Some((files, facts)) = super::nature::write(&o, &dir, &a.name)? {
        let size = a.size.size();
        let r = json!({ "name": a.name, "kind": "plant", "engine": engine, "files": files.iter().map(|f| dir.join(f).display().to_string()).collect::<Vec<_>>(), "size": [num(size.x), num(size.y), num(size.z)], "triangles": facts["triangles"], "collision": facts["collision"] });
        let (report, mut told) = (dir.join("report.json"), r.clone());
        (told["triangles"], told["detail"]) = (r["triangles"]["near"].clone(), r["triangles"].clone());
        std::fs::write(&report, serde_json::to_vec_pretty(&told)?).map_err(|e| Error::io(&report, e))?;
        return Ok(r);
    }
    let base = a.name.clone();
    let file = |ext: &str| dir.join(format!("{base}.{ext}"));
    let put = |path: &Path, data: &[u8]| std::fs::write(path, data).map_err(|e| Error::io(path, e));
    let mut files: Vec<String> = vec![];
    let mut notes: Vec<String> = vec![];

    s.progress(0.2, "Writing the model")?;
    let plain = a.doc.clone();
    if formats.contains(&Format::Tscn) { a.lamps = lamps(&mut a)? }
    if engine == Engine::Godot {
        if a.loose { one_body(&mut a) } else { add_solids(&mut a)? }
    }
    if engine == Engine::Godot { mark_loops(&mut a) }
    let mut doc = a.doc.clone();
    let clear = glaze(&mut doc, engine)?;
    // the scene swings hair and skirts itself, so the clips leave them alone
    if formats.contains(&Format::Tscn) { doc.armatures.values_mut().filter(|r| !r.springs.is_empty()).for_each(|r| Arc::make_mut(r).springs.clear()) }
    let mut made = gltf::make(&a.name, &doc, &ExportOptions { objects: vec![], apply_modifiers: true, animations: true })?;
    notes.extend(made.warnings.drain(..).filter(|w| !(a.toon && (w.contains("vertex colours") || w.contains("MToon"))) && !(w.contains("no object plays") && !a.moves.is_empty())));
    // what the scene itself plays is a movement too
    for (name, seconds) in clips(&made) {
        if !a.moves.iter().any(|m| m.name == name) {
            a.moves.push(Move { name, r#loop: false, seconds, speed: None, marks: Value::Null });
        }
    }
    if a.kind == Kind::Openable && a.moves.is_empty() {
        notes.push(format!("nothing opens it, so it stays shut in the game: call asset.move {{\"object\": \"{}\"}} and export it again", a.top));
    }
    let round: HashSet<String> = a.moves.iter().filter(|m| m.r#loop).flat_map(|m| [m.name.clone(), format!("{}-loop", m.name)]).collect();
    let swings: HashSet<String> = doc.armatures.values().flat_map(|r| &r.springs).flat_map(|s| s.bones.iter().cloned()).collect();
    gltf::close(&mut made, &round, &swings);
    let mut bones = Bones { names: roles(&a.doc), turns: HashMap::new() };
    if engine == Engine::Godot && a.kind == Kind::Human {
        match gltf::rest_like_godot(&mut made, &bones.names) {
            Ok(t) => bones.turns = t,
            Err(why) => notes.push(format!("the skeleton rests in its own pose, not in Godot's T-pose, because {why}; its own moves are right, moves of other figures need Godot's retargeting")),
        }
    } else {
        bones.names.clear();
    }
    let mut look = scene::Look::default();
    if formats.contains(&Format::Tscn) {
        look = scene::look(&a, &made, toon, &clear);
        if toon && gltf::toons(&made).is_empty() { notes.push("nothing here has a toon material (material.toon), so it takes the usual light".into()) }
        for (n, bytes) in &look.files {
            let to = dir.join(n);
            std::fs::create_dir_all(to.parent().unwrap()).map_err(|e| Error::io(&to, e))?;
            put(&to, bytes)?;
            files.push(to.display().to_string());
        }
    }
    gltf::lit(&mut made);
    let inside = shine(&mut made, engine);
    let facts = facts(&made);
    if formats.contains(&Format::Fbx) {
        s.progress(0.3, "Writing the FBX")?;
        let mut m = Made { json: made.json.clone(), bin: made.bin.clone(), warnings: vec![], verts: std::mem::take(&mut made.verts) };
        if engine != Engine::Godot && (engine == Engine::Unreal && !a.solids.is_empty() || !a.lods.is_empty()) {
            m = gltf::make(&a.name, &with_extras(&a, &doc, engine)?, &ExportOptions { objects: vec![], apply_modifiers: true, animations: true })?;
            gltf::close(&mut m, &round, &swings);
            gltf::lit(&mut m);
        }
        let who = match engine { Engine::Unity => fbx::For::Unity, Engine::Unreal => fbx::For::Unreal, _ => fbx::For::Plain };
        let pictures = fbx::pictures(&mut m, &a.name, who)?;
        let names: Vec<String> = pictures.iter().map(|p| format!("textures/{}", p.file)).collect();
        if !names.is_empty() { std::fs::create_dir_all(dir.join("textures")).map_err(|e| Error::io(&dir, e))? }
        for (p, n) in pictures.iter().zip(&names) {
            put(&dir.join(n), &p.bytes)?;
            files.push(dir.join(n).display().to_string());
        }
        // FBX has no place in a material for these
        for (what, says) in [("_ORM.", "occlusion, roughness and metal of the material (red, green, blue; without sRGB)"), ("_MetallicSmoothness.", "the metallic map of the material, smoothness from its alpha"), ("_Occlusion.", "the occlusion map of the material")] {
            for n in names.iter().filter(|n| n.contains(what)) { notes.push(format!("{n}: put it into the material by hand, FBX cannot say it: {says}")) }
        }
        let quarter = std::f64::consts::FRAC_PI_2;
        // Unreal looks from above: people and animals look to -Y as its own do, vehicles drive to +X
        let axes = match engine {
            Engine::Unreal if a.kind == Kind::Vehicle => glam::DQuat::from_rotation_z(quarter) * glam::DQuat::from_rotation_x(quarter),
            Engine::Unreal => glam::DQuat::from_rotation_x(quarter),
            _ => glam::DQuat::IDENTITY,
        };
        let (bytes, more) = fbx::write(&m, &fbx::Look { axes, z_up: engine == Engine::Unreal, pictures: Some(names), fps: a.doc.scene.fps })?;
        notes.extend(more);
        put(&file("fbx"), &bytes)?;
        files.push(file("fbx").display().to_string());
    }
    look.settles = settles(&made.json);
    if formats.contains(&Format::Glb) {
        put(&file("glb"), &gltf::glb(made.json, made.bin)?)?;
        files.insert(0, file("glb").display().to_string());
    }
    if formats.contains(&Format::Tscn) {
        let (text, script) = scene::write(&a, &format!("{}.glb", a.name), &bones, &look);
        put(&file("tscn"), text.as_bytes())?;
        files.push(file("tscn").display().to_string());
        put(&dir.join("README.txt"), scene::readme(&a).as_bytes())?;
        files.push(dir.join("README.txt").display().to_string());
        if let Some(t) = script {
            put(&file("gd"), t.as_bytes())?;
            files.push(file("gd").display().to_string());
        }
    }
    if p.preview.unwrap_or(true) {
        s.progress(0.4, "Taking pictures")?;
        a.doc = plain;
        files.push(preview(s, &a, &dir.join("preview.png"))?.display().to_string());
    }
    let size = a.size.size();
    let mut r = json!({
        "name": a.name, "kind": a.kind, "engine": engine, "files": files, "size": [num(size.x), num(size.y), num(size.z)],
        "triangles": facts["triangles"], "materials": facts["materials"], "pictures": facts["pictures"], "bones": facts["bones"],
        "moves": a.moves, "collision": bumps(&a, p.collision),
    });
    match engine {
        Engine::Unreal if !a.exact.is_empty() => notes.push("collision with every triangle: in Unreal set Collision Complexity of the static mesh to \"Use Complex Collision As Simple\"".into()),
        Engine::Unity if !a.exact.is_empty() => notes.push("collision with every triangle: tick Generate Colliders in the import settings of the .fbx in Unity".into()),
        _ => {}
    }
    if facts["triangles"].as_u64() > Some(if a.walks() { 16_000 } else { 12_500 }) { notes.push(format!("{} triangles are many for a game; mesh.retopo or mesh.lod makes it lighter", facts["triangles"])) }
    if a.lift != 0.0 { r["lifted"] = num(a.lift) }
    let lights: Vec<Value> = a.lamps.iter().enumerate().map(|(i, l)| { let g = scene::godot_light(&l.light, l.reach); json!({ "node": scene::lamp_name(i), "type": g.kind, "energy": num(g.energy), "range": num(g.range), "in": format!("{}.tscn", a.name) }) }).chain(inside.into_iter().map(|n| json!({ "node": n, "in": format!("{}.glb", a.name) }))).collect();
    if !lights.is_empty() { r["lights"] = json!(lights) }
    if !notes.is_empty() { r["notes"] = json!(notes) }
    put(&dir.join("report.json"), &serde_json::to_vec_pretty(&r)?)?;
    r["files"].as_array_mut().unwrap().push(json!(dir.join("report.json").display().to_string()));
    Ok(r)
}

/// Is the object something that is seen?
fn solid(d: &Doc, n: &str) -> bool {
    d.objects.get(n).is_some_and(|o| matches!(o.data, ObjectData::Mesh(_) | ObjectData::Curve(_) | ObjectData::Font(_)))
}
fn is_extra(n: &str) -> bool {
    n.contains("_collision") || n.rsplit_once("_LOD").is_some_and(|(_, k)| k.chars().all(|c| c.is_ascii_digit()))
}
fn top_of(d: &Doc, n: &str) -> String {
    let mut n = n.to_string();
    for _ in 0..1000 {
        match d.objects.get(&n).and_then(|o| o.parent.clone()) { Some(p) => n = p, None => break }
    }
    n
}
/// The skeleton that bends an object, when it is not its parent.
fn bends(o: &Object) -> Option<&String> {
    o.modifiers.iter().find_map(|m| match &m.kind { ModifierKind::Armature { object: Some(a), .. } => Some(a), _ => None })
}

fn collect(s: &mut Session, p: &ExportAsset) -> Result<Asset> {
    let d = &s.doc;
    // everything that hangs together, by its topmost object
    let tops: Vec<String> = d.objects.iter().filter(|(n, o)| o.parent.is_none() && bends(o).is_none() && d.with_descendants(n).iter().any(|n| solid(d, n) || matches!(d.objects[n].data, ObjectData::Armature(_)))).map(|(n, _)| n.clone()).collect();
    let top = match &p.object {
        Some(n) => {
            let o = d.object(n)?;
            top_of(d, bends(o).unwrap_or(n))
        }
        None if tops.len() == 1 => tops[0].clone(),
        None if tops.is_empty() => return Err(Error::invalid("nothing to export: the scene has no model")),
        None => return Err(Error::invalid(format!("which thing? Pass `object`: {}", tops.iter().take(12).map(|n| &**n).collect::<Vec<_>>().join(", ")))),
    };
    let mut names: IndexSet<String> = d.with_descendants(&top).into_iter().collect();
    let more: Vec<String> = d.objects.iter().filter(|(_, o)| bends(o).is_some_and(|a| names.contains(a))).map(|(n, _)| n.clone()).collect();
    names.extend(more.iter().flat_map(|n| d.with_descendants(&top_of(d, n))));
    let sun = |n: &String| matches!(&d.objects[n].data, ObjectData::Light(l) if d.light(l).is_ok_and(|l| l.kind == LightKind::Sun));
    let suns: Vec<String> = names.iter().filter(|n| sun(n)).cloned().collect();
    names.retain(|n| !matches!(d.objects[n].data, ObjectData::Camera(_)) && !suns.contains(n) && (!d.objects[n].hide_viewport || is_extra(n)));
    if !names.iter().any(|n| solid(d, n) && !is_extra(n)) {
        return Err(Error::invalid(format!("\"{top}\" has no visible model")));
    }
    let stem = Path::new(&p.path).file_name().map(|n| n.to_string_lossy().into_owned());
    let name: String = p.name.clone().or(stem).unwrap_or_else(|| top.clone()).trim().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let name = if name.trim_matches('_').is_empty() { "asset".to_string() } else { name };

    let mut doc = d.bare();
    if let Some(n) = suns.first() { s.note(format!("\"{n}\" is a sun: it was left out, a level has its own")) }
    for n in doc.objects.keys().cloned().collect::<Vec<_>>() {
        if !names.contains(&n) { doc.remove(genga_core::Kind::Object, &n)? }
    }
    let kind = p.kind.unwrap_or_else(|| guess(&doc, &names));
    let book = names.iter().find_map(|n| doc.objects[n].props.get("moves")?.as_object().cloned()).unwrap_or_default();
    let own = p.keep.unwrap_or(false).then(|| doc.clone());
    let mut a = Asset { name, kind, doc, top, size: Aabb::EMPTY, body: Aabb::EMPTY, moves: vec![], solids: vec![], exact: vec![], lods: vec![], loose: p.loose.unwrap_or(kind == Kind::Vehicle), wheels: vec![], toon: false, lamps: vec![], lift: 0.0, own };
    choose(&mut a, p.moves.as_deref(), &book)?;
    // work on the copy with the usual operators
    let own = std::mem::take(&mut s.doc);
    s.doc = std::mem::take(&mut a.doc);
    let r = upright(s, &a.top);
    a.doc = std::mem::replace(&mut s.doc, own);
    r?;
    four_bones(&mut a.doc)?;
    hinges(&mut a.doc);
    // engines bend the plain way, so the pictures show that
    for m in a.doc.objects.values_mut().filter(|o| bends(o).is_some()).flat_map(|o| &mut Arc::make_mut(o).modifiers) {
        if let ModifierKind::Armature { use_deform_preserve_volume, .. } = &mut m.kind { *use_deform_preserve_volume = false }
    }
    // it steers lines and shadows of the toon shader and is no colour
    for m in a.doc.meshes.values_mut().filter(|m| m.colors.iter().any(|c| c.name == "Look")) {
        let m = Arc::make_mut(m);
        m.colors.retain(|c| c.name != "Look");
        m.active_color = 0;
        a.toon = true;
    }
    rename(&mut a)?;
    collisions(&mut a, p.collision)?;
    if a.loose && a.kind == Kind::Vehicle { wheels(&mut a) }
    // what stands or walks has its feet on the ground
    let low = a.size.min.z;
    if !matches!(a.kind, Kind::Object | Kind::Other) && low.abs() > 0.002 && low.abs() < a.size.size().z * 0.15 && !super::nature::grew(&a.doc.objects[&a.top]) {
        a.doc.object_mut(&a.top.clone())?.location.z -= low;
        (a.size.min.z, a.size.max.z) = (0.0, a.size.max.z - low);
        a.body.max.z -= low;
        a.wheels.iter_mut().for_each(|w| w.at.z -= low);
        a.lift = -low;
        s.note(format!("it was moved by {:.1} cm, so that it stands on the ground", -low * 100.0));
    }
    Ok(a)
}

/// Bone -> Godot's name for what it is in a person.
fn roles(d: &Doc) -> HashMap<String, &'static str> {
    d.armatures.values().flat_map(|a| {
        let mut a = (**a).clone();
        if a.humanoid.is_empty() { genga_io::human::name_bones(&mut a) }
        a.humanoid.into_iter().filter_map(|(role, bone)| Some((bone, godot_human(&role)?.godot)))
    }).collect()
}
fn guess(d: &Doc, names: &IndexSet<String>) -> Kind {
    let told = names.iter().find_map(|n| d.objects[n].props.get("asset_kind"));
    if let Some(k) = told.and_then(|k| serde_json::from_value(k.clone()).ok()) { return k }
    let human = roles(d);
    if ["Hips", "LeftUpperLeg", "RightUpperArm"].iter().all(|b| human.values().any(|r| r == b)) { return Kind::Human }
    if names.iter().any(|n| matches!(d.objects[n].data, ObjectData::Armature(_))) { return Kind::Beast }
    let joint = |j: &str| names.iter().any(|n| d.objects[n].props.get("joint").is_some_and(|v| v == j));
    if joint("wheel") { Kind::Vehicle } else if joint("rotor") { Kind::Machine } else if joint("hinge") || joint("slide") { Kind::Openable } else { Kind::Object }
}

/// Keep the clips that are wanted and find out about each.
fn choose(a: &mut Asset, wanted: Option<&[Pick]>, book: &serde_json::Map<String, Value>) -> Result<()> {
    let fps = a.doc.scene.fps;
    let mut all: IndexMap<String, f32> = IndexMap::new();
    for t in a.doc.objects.values().flat_map(|o| &o.animation.nla_tracks).filter(|t| t.mute && !t.strips.is_empty()) {
        let (from, to) = t.strips.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |s, x| (s.0.min(x.frame_start), s.1.max(x.frame_end)));
        let l = all.entry(t.name.clone()).or_default();
        *l = l.max((to - from) / fps);
    }
    let mut asked: HashMap<String, Option<bool>> = HashMap::new();
    if let Some(w) = wanted {
        for m in w {
            let (name, l) = match m {
                Pick::Name(n) => (n, None),
                Pick::Clip { name, action, r#loop, .. } => (if all.contains_key(name) { name } else { action.as_ref().unwrap_or(name) }, *r#loop),
            };
            if !all.contains_key(name) { return Err(Error::not_found("move", name, all.keys().map(|k| &**k))) }
            asked.insert(name.clone(), l);
        }
        all.retain(|n, _| asked.contains_key(n));
    }
    for o in a.doc.objects.values_mut().filter(|o| !o.animation.nla_tracks.is_empty() || o.animation.action.is_some()) {
        let x = &mut Arc::make_mut(o).animation;
        x.nla_tracks.retain(|t| !t.mute || all.contains_key(&t.name));
        // with ready-made clips the one that is open for editing is not a clip of its own
        if !all.is_empty() { x.action = None; x.nla_tracks.retain(|t| t.mute) }
    }
    let round = ["idle", "walk", "run", "trot", "gallop", "crawl", "swim", "fly", "glide", "hover", "sneak", "spin", "drive", "sway", "dance"];
    for (n, seconds) in all {
        let b = book.get(&n);
        let known = asked.get(&n).copied().flatten().or_else(|| b?.get("loop")?.as_bool());
        let stem = n.split(['_', ' ', '-']).next().unwrap_or(&n).to_lowercase();
        a.moves.push(Move {
            r#loop: known.unwrap_or_else(|| round.contains(&&*stem)), seconds: (seconds * 1000.0).round() / 1000.0,
            speed: b.and_then(|b| b.get("speed").cloned()), marks: b.and_then(|b| b.get("marks").cloned()).unwrap_or_default(), name: n,
        });
    }
    Ok(())
}

/// Stand at the origin, turned to the front, in real size.
fn upright(s: &mut Session, top: &str) -> Result<()> {
    let o = s.doc.object(top)?;
    let moved = |what: &str| o.animation.nla_tracks.iter().flat_map(|t| &t.strips).map(|s| &s.action).chain(&o.animation.action).filter_map(|a| s.doc.actions.get(a)).any(|a| a.fcurves.iter().any(|c| c.data_path.starts_with(what)));
    let (place, turn) = (moved("location"), moved("rotation"));
    let q = o.rotation();
    let scale = o.scale;
    let level = (q * Vec3::Z).abs_diff_eq(Vec3::Z, 1e-3);
    let o = s.doc.object_mut(top)?;
    if !place { o.location = Vec3::ZERO }
    if !turn && level { o.set_rotation(Quat::IDENTITY) }
    if !scale.abs_diff_eq(Vec3::ONE, 1e-5) || (!level && !turn) {
        s.sub("object.apply", json!({ "objects": top, "location": false, "rotation": !level && !turn, "scale": true }))?;
    }
    if place { s.note(format!("\"{top}\" itself is moved by its clips, so it was not put on the origin; movements of asset.move stay on their place")) }
    Ok(())
}

/// Game engines take four bones for each vertex.
fn four_bones(d: &mut Doc) -> Result<()> {
    let bent: Vec<(String, IndexSet<String>)> = d.objects.iter().filter_map(|(n, o)| {
        let a = bends(o).or(o.parent.as_ref())?;
        let ObjectData::Armature(a) = &d.objects.get(a)?.data else { return None };
        matches!(o.data, ObjectData::Mesh(_)).then(|| (n.clone(), d.armatures[a].bones.iter().filter(|b| b.1.use_deform).map(|b| b.0.clone()).collect()))
    }).collect();
    for (n, bones) in bent {
        let m = d.mesh_of(&n)?;
        if m.deform.is_empty() { continue }
        let is_bone: Vec<bool> = m.vertex_groups.iter().map(|g| bones.contains(&**g)).collect();
        let is_bone = |w: &VertWeight| is_bone.get(w.group as usize).copied().unwrap_or(false);
        let mut rows = m.deform.to_rows(m.vert_count());
        let mut changed = false;
        for r in &mut rows {
            let count = r.iter().filter(|w| w.weight > 1e-6 && is_bone(w)).count();
            if count > 4 {
                changed = true;
                let mut b: Vec<VertWeight> = r.iter().copied().filter(is_bone).collect();
                b.sort_by(|a, b| b.weight.total_cmp(&a.weight));
                b.truncate(4);
                r.retain(|w| !is_bone(w));
                r.extend(b);
            }
        }
        if changed { d.mesh_of_mut(&n)?.deform = Deform::from_rows(&rows) }
    }
    Ok(())
}

/// The bones of a skirt turn their Z outward, so that opening is a turn around their X and nothing else.
fn hinges(d: &mut Doc) {
    let moved = |b: &str| d.actions.values().any(|a| a.fcurves.iter().any(|c| c.data_path.contains(&format!("\"{b}\""))));
    let mut new = vec![];
    for (n, a) in &d.armatures {
        let held: Vec<&SpringChain> = a.springs.iter().filter(|s| s.limit > 0.0 && s.bones.iter().all(|b| a.bones.contains_key(b) && !moved(b))).collect();
        let heads: Vec<Vec3> = held.iter().filter_map(|s| Some(a.bones[s.bones.first()?].head)).collect();
        let body = heads.iter().sum::<Vec3>() / heads.len().max(1) as f32;
        for (s, h) in held.iter().zip(&heads) {
            let Some(out) = (*h - body).truncate().try_normalize() else { continue };
            new.extend(s.bones.iter().map(|b| (n.clone(), b.clone(), a.bones[b].roll_for_z(out.extend(0.0)))));
        }
    }
    for (n, b, roll) in new { Arc::make_mut(&mut d.armatures[&n]).bones[&b].roll = roll }
}

/// From this size on, metres, a thing that stands still is something to walk through or under, unless it is a pole:
/// narrower than a player both ways.
const BIG: f32 = 3.0;
/// Find the size, and the solids for things that do not walk.
fn collisions(a: &mut Asset, how: Option<Collision>) -> Result<()> {
    let e = Evaluator::new().eval(&a.doc, a.doc.scene.frame_current, Quality::Viewport);
    // parts that move on their own keep their own solids
    let part = |n: &str| {
        let mut n = n.to_string();
        while let Some(p) = a.doc.objects[&n].parent.clone() {
            if a.doc.objects[&n].props.contains_key("joint") || !a.doc.objects[&n].animation.nla_tracks.is_empty() { break }
            n = p;
        }
        n
    };
    let mut parts: IndexMap<String, (Vec<Vec3>, Vec<[u32; 3]>)> = IndexMap::new();
    let mut given: Vec<(String, Hull)> = vec![];
    let mut by_hand = false;
    for (n, x) in &e.objects {
        let Some(m) = &x.mesh else { continue };
        let ready = n.contains("_collision");
        if is_extra(n) && !ready { continue }
        if !ready {
            let own = m.positions.iter().fold(Aabb::EMPTY, |b, p| b.union(&Aabb::from_points(&[x.matrix_world.transform_point3(*p)])));
            a.size = a.size.union(&own);
            if bends(&a.doc.objects[n]).is_some() { a.body = a.body.union(&own) }
        }
        let to = part(n);
        let m4 = e.objects[&to].matrix_world.inverse() * x.matrix_world;
        let points: Vec<Vec3> = m.positions.iter().map(|p| m4.transform_point3(*p)).collect();
        if ready {
            by_hand |= !a.doc.objects[n].props.contains_key(super::asset_finish::FOUND);
            given.extend(genga_sim::hull_whole(&points).map(|h| (to, h)));
            continue;
        }
        let Some(r) = &x.render_mesh else { continue };
        let at = parts.entry(to).or_default();
        let k = at.0.len() as u32;
        at.0.extend(r.positions.iter().map(|p| m4.transform_point3(*p)));
        at.1.extend(r.indices.iter().map(|t| t.map(|i| i + k)));
    }
    let big = how.is_none() && !by_hand && !a.loose && !matches!(a.kind, Kind::Vehicle | Kind::Plant) && a.size.size().max_element() > BIG && a.size.size().truncate().max_element() > 1.0;
    let still = |n: &str| { let o = &a.doc.objects[n]; !o.props.contains_key("joint") && o.animation.is_empty() && bends(o).is_none() };
    let exact: Vec<String> = a.doc.objects.keys().filter(|n| solid(&a.doc, n) && !is_extra(n) && !a.walks() && (how == Some(Collision::Exact) || big && still(n) && still(&part(n)))).cloned().collect();
    for n in a.doc.objects.keys().filter(|n| is_extra(n)).cloned().collect::<Vec<_>>() {
        if let Some(k) = n.rsplit_once("_LOD").and_then(|k| k.1.parse().ok()).filter(|_| !n.contains("_collision")) { a.lods.push((k, (*a.doc.objects[&n]).clone())) }
        a.doc.remove(genga_core::Kind::Object, &n)?;
    }
    if how == Some(Collision::None) || a.walks() { return Ok(()) }
    // what moves keeps its simple solids
    given.retain(|g| !exact.contains(&g.0));
    parts.retain(|n, _| !exact.contains(n));
    a.exact = exact;
    if how == Some(Collision::Exact) { return Ok(()) }
    if !given.is_empty() {
        a.solids = given;
        return Ok(());
    }
    for (n, (mut p, t)) in parts {
        if a.kind == Kind::Plant && a.doc.objects[&n].parent.is_none() {
            // the pot or the trunk, not the leaves
            let b = Aabb::from_points(&p);
            let low: Vec<Vec3> = p.iter().copied().filter(|p| p.z < b.min.z + b.size().z * 0.3).collect();
            if low.len() > 3 { p = low }
        }
        let Some(one) = genga_sim::hull(&p) else { continue };
        let filled: f32 = t.iter().filter(|t| t.iter().all(|i| (*i as usize) < p.len())).map(|t| { let [a, b, c] = t.map(|i| p[i as usize] - p[0]); a.dot(b.cross(c)) }).sum::<f32>().abs() / 6.0;
        if how != Some(Collision::Hull) && a.kind != Kind::Plant && one.volume() > filled * 1.5 {
            a.solids.extend(genga_sim::hulls(&p, &t, 8).into_iter().map(|h| (n.clone(), h)));
        } else {
            a.solids.push((n, one));
        }
    }
    Ok(())
}

/// What there is to bump into, and why.
fn bumps(a: &Asset, how: Option<Collision>) -> Value {
    let solids = match a.solids.len() { 0 => None, 1 => Some("1 convex solid".to_string()), n => Some(format!("{n} convex solids")) };
    json!(match (a.exact.is_empty(), solids) {
        (true, None) if a.walks() => "a capsule in the scene".to_string(),
        (true, None) => "none".into(),
        (true, Some(s)) => s,
        (false, s) => {
            let why = if how.is_none() { format!("exact, every triangle: it stands still and is over {BIG} m, so one can walk through and under it (\"collision\": \"auto\" gives simple solids)") } else { "exact, every triangle".into() };
            s.map_or(why.clone(), |s| format!("{why}; {s} for the parts that move"))
        }
    })
}

/// A body that falls carries all solids itself, so those of its parts go to where the parts are.
fn one_body(a: &mut Asset) {
    let e = Evaluator::new().eval(&a.doc, a.doc.scene.frame_current, Quality::Viewport);
    for (part, h) in &mut a.solids {
        let Some(o) = e.objects.get(&**part) else { continue };
        let points: Vec<Vec3> = h.points.iter().map(|p| o.matrix_world.transform_point3(*p)).collect();
        if let Some(new) = genga_sim::hull_whole(&points) { *h = new }
    }
}

/// The wheels of a car, which roll on their own and are not part of its solid.
fn wheels(a: &mut Asset) {
    for (n, o) in a.doc.objects.iter().filter(|(_, o)| o.props.get("joint").is_some_and(|j| j == "wheel") && o.parent.as_ref() == Some(&a.top)) {
        let at = o.matrix_parent_inverse.transform_point3(o.location);
        let radius = o.props.get("radius").and_then(|r| r.as_f64()).map_or(at.z, |r| r as f32);
        let steers = o.props.get("steer").and_then(|s| s.as_bool()).unwrap_or(false);
        a.wheels.push(Wheel { name: n.clone(), at, radius, steers });
    }
    if a.wheels.len() < 3 { a.wheels.clear() }
    a.solids.retain(|s| !a.wheels.iter().any(|w| w.name == s.0));
}

/// Lights that stand still or move with a part become nodes of the scene, where a script can switch them. Those on a
/// skeleton stay in the model, which knows its bones.
fn lamps(a: &mut Asset) -> Result<Vec<Lamp>> {
    let e = Evaluator::new().eval(&a.doc, a.doc.scene.frame_current, Quality::Viewport);
    let mut out = vec![];
    for n in a.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Light(_))).map(|(n, _)| n.clone()).collect::<Vec<_>>() {
        let mut way = vec![];
        let (mut at, mut part, mut bones) = (a.doc.objects[&n].parent.clone(), None, a.doc.objects[&n].parent_bone.is_some());
        while let Some(q) = at {
            let o = &a.doc.objects[&q];
            bones |= o.parent_bone.is_some() || matches!(o.data, ObjectData::Armature(_));
            if part.is_none() && (o.props.contains_key("joint") || !o.animation.nla_tracks.is_empty()) { part = Some(q.clone()) }
            if part.is_some() { way.insert(0, q.clone()) }
            at = o.parent.clone();
        }
        if bones { continue }
        let ObjectData::Light(l) = &a.doc.objects[&n].data else { continue };
        let light = (**a.doc.light(l)?).clone();
        let world = e.objects.get(&*n).map_or(Affine3A::IDENTITY, |o| o.matrix_world);
        let to = part.map_or(Affine3A::IDENTITY, |q| e.objects[&*q].matrix_world.inverse());
        out.push(Lamp { light, way, at: to * world, reach: world.translation.z - a.size.min.z });
        a.doc.remove(genga_core::Kind::Object, &n)?;
    }
    Ok(out)
}
/// Game engines draw glass as a thin coloured film. They do not know the light that breaks in it, which web viewers do.
/// Gives the names of those that are more clear than not, with how much they cover.
fn glaze(d: &mut Doc, engine: Engine) -> Result<Vec<(String, f32)>> {
    // only the outer side of a bottle: with both, each wall would be drawn twice
    let looks = d.objects.values().filter_map(|o| o.props.get("asset_look")).flat_map(|l| std::iter::once(l).chain(l["more"].as_array().into_iter().flatten()));
    let closed: Vec<String> = looks.filter(|l| l["closed"] == true).filter_map(|l| l["material"].as_str().map(String::from)).collect();
    for n in closed.iter().filter(|n| d.materials.contains_key(*n)).cloned().collect::<Vec<_>>() { d.material_mut(&n)?.use_backface_culling = true }
    let mut names = vec![];
    if engine == Engine::Web { return Ok(names) }
    let worn: HashSet<String> = d.meshes.values().flat_map(|m| m.materials.iter().flatten()).chain(d.objects.values().flat_map(|o| o.materials.iter().flatten())).cloned().collect();
    for n in worn {
        let Some(film) = film(d, &n) else { continue };
        let m = d.material_mut(&n)?;
        let Some(shader) = m.node_tree.main_shader() else { continue };
        m.node_tree.nodes[&shader].set_input("Transmission Weight", &json!(0.0))?;
        let picture = match film.picture {
            Some(i) => {
                let mut data = std::io::Cursor::new(vec![]);
                i.write_to(&mut data, image::ImageFormat::Png).map_err(|e| Error::other(e.to_string()))?;
                Some(d.add_image(&format!("{n} clear"), Image { packed: data.into_inner().into(), ..Default::default() }))
            }
            None => None,
        };
        if film.color[3] < 0.5 { names.push((n.clone(), film.color[3])) }
        let t = &mut d.material_mut(&n)?.node_tree;
        t.nodes[&shader].set_input("Alpha", &json!(film.color[3]))?;
        if picture.is_none() { t.nodes[&shader].set_input("Base Color", &json!([film.color[0], film.color[1], film.color[2], 1.0]))? }
        if let (Some(i), Some(l)) = (picture, t.input_link(&shader, "Base Color").cloned()) {
            t.nodes[&l.from_node].set_prop("image", &json!(i))?;
            t.link(&l.from_node, "Alpha", &shader, "Alpha")?;
        }
    }
    Ok(names)
}
/// How much of its colour clear glass shows as a surface. Real glass shows none, only what it lets through and
/// reflects: a white film in the sun lay like milk on the wine behind it. Tinted glass shows a little, as its tint.
fn surface(v: [f32; 3]) -> f32 {
    let (low, high) = (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]));
    0.1 + 0.2 * (1.0 - low / high.max(1e-4))
}
/// Glass as a film: its colour with how much it covers, and the same as a picture when it has one.
pub(super) struct Film {
    pub color: [f32; 4],
    pub rough: f32,
    picture: Option<image::RgbaImage>,
}
pub(super) fn film(d: &Doc, material: &str) -> Option<Film> {
    let c = super::mesh::remake::clear(d, material)?;
    let t = &d.materials[material].node_tree;
    let shader = t.main_shader().filter(|n| t.nodes[n].kind == "ShaderNodeBsdfPrincipled")?;
    let given = |n: &str| t.nodes[&shader].inputs.get(n).map(|v| v.as_rgba());
    // the darker the glass, the less one sees through it
    let covers = |v: [f32; 3]| c.alpha * (1.0 - c.transmission * (0.88 - 0.45 * (1.0 - v[0] * 0.21 - v[1] * 0.72 - v[2] * 0.07)));
    let mut picture = t.input_link(&shader, "Base Color").and_then(|l| {
        let n = &t.nodes[&l.from_node];
        let i = d.images.get(n.prop_str("image")).filter(|_| n.kind == "ShaderNodeTexImage")?;
        Some(image::load_from_memory(&i.packed).ok()?.to_rgba8())
    });
    let mut color = given("Base Color").unwrap_or([0.8, 0.8, 0.8, 1.0]);
    let shown = |v: [f32; 3]| { let s = 1.0 - c.transmission * (1.0 - surface(v)); v.map(|v| v * s) };
    if let Some(p) = &mut picture {
        let (mut sum, mut count) = ([0.0; 3], 0);
        for x in p.pixels_mut() {
            // what no face uses is black
            let used = x.0[..3].iter().any(|v| *v > 3);
            let v = color::srgb8_to_linear([x[0], x[1], x[2]]);
            let own = color::linear_to_srgb8(shown(v));
            *x = image::Rgba([own[0], own[1], own[2], (covers(v) * 255.0).round() as u8]);
            if used { (0..3).for_each(|k| sum[k] += v[k]); count += 1 }
        }
        let n = count.max(1) as f32;
        color = [sum[0] / n, sum[1] / n, sum[2] / n, 1.0];
    }
    color[3] = covers([color[0], color[1], color[2]]);
    let own = shown([color[0], color[1], color[2]]);
    color[..3].copy_from_slice(&own);
    Some(Film { color, rough: t.nodes[&shader].inputs.get("Roughness").map_or(0.05, |v| v.as_f32()), picture })
}
/// Lights inside the .glb: Godot takes the number as its own energy and web viewers have no exposure for real candela.
fn shine(m: &mut Made, engine: Engine) -> Vec<String> {
    let mut names = vec![];
    for l in m.json.pointer_mut("/extensions/KHR_lights_punctual/lights").and_then(|l| l.as_array_mut()).into_iter().flatten() {
        let candela = l["intensity"].as_f64().unwrap_or(0.0) as f32;
        let watts = candela / 683.0 * 4.0 * std::f32::consts::PI;
        match engine {
            Engine::Godot => {
                l["intensity"] = num(scene::energy(watts, 1.0));
                l["range"] = num(scene::range(watts));
            }
            Engine::Web => l["intensity"] = num(candela / 683.0),
            _ => {}
        }
        names.push(l["name"].as_str().unwrap_or("Light").to_string());
    }
    names
}

/// Names as they should show up in the engine. Godot reads some endings as orders ("-col", "_wheel"), so those are avoided.
fn rename(a: &mut Asset) -> Result<()> {
    let orders = ["noimp", "col", "convcol", "colonly", "convcolonly", "occ", "occonly", "navmesh", "vehicle", "wheel", "rigid", "loop", "cycle", "alpha", "vcol"];
    let safe = |n: &str| match n.rfind(['-', '_', '$']) { Some(i) if orders.contains(&&*n[i + 1..].to_lowercase()) => format!("{} {}", &n[..i], &n[i + 1..]), _ => n.to_string() };
    for n in a.doc.objects.keys().cloned().collect::<Vec<_>>() {
        let to = safe(&n);
        if to != n { a.doc.rename(genga_core::Kind::Object, &n, &to)?; if a.top == n { a.top = to } }
    }
    for n in a.doc.materials.keys().cloned().collect::<Vec<_>>() {
        let to = safe(&n);
        if to != n { a.doc.rename(genga_core::Kind::Material, &n, &to)?; }
    }
    if matches!(a.doc.object(&a.top)?.data, ObjectData::Armature(_)) {
        let models: Vec<String> = a.doc.children_of(&a.top).filter(|n| solid(&a.doc, n) && a.doc.objects[*n].parent_bone.is_none()).map(String::from).collect();
        if a.top != "Armature" {
            a.top = a.doc.rename(genga_core::Kind::Object, &a.top.clone(), "Armature")?;
        }
        if let [one] = &models[..] && *one != a.name { a.doc.rename(genga_core::Kind::Object, one, &a.name)?; }
    } else if a.top != a.name {
        a.top = a.doc.rename(genga_core::Kind::Object, &a.top.clone(), &a.name)?;
    }
    Ok(())
}

/// The solids as meshes with the endings by which Godot makes collision of them.
fn add_solids(a: &mut Asset) -> Result<()> {
    for n in a.exact.clone() {
        let new = a.doc.rename(genga_core::Kind::Object, &n, &format!("{n}-col"))?;
        if a.top == n { a.top = new }
    }
    for (i, (part, h)) in a.solids.iter().enumerate() {
        let name = format!("solid{}-convcolonly", if i == 0 { String::new() } else { format!("_{}", i + 1) });
        let m = a.doc.add_mesh(&name, Mesh::from_polygons(h.points.clone(), &h.faces, &[])?);
        let mut o = Object::new(ObjectData::Mesh(m));
        o.parent = Some(part.clone());
        a.doc.add_object(&name, o);
    }
    Ok(())
}
/// Lighter copies by the names that make levels of detail, and for Unreal the solids by the name that makes them collision.
fn with_extras(a: &Asset, d: &Doc, engine: Engine) -> Result<Doc> {
    let mut d = d.clone();
    let model = if a.top == "Armature" { a.name.clone() } else { a.top.clone() };
    if engine == Engine::Unreal {
        let mut count: HashMap<&str, usize> = HashMap::new();
        for (part, h) in &a.solids {
            let n = count.entry(part).or_default();
            *n += 1;
            let name = format!("UCX_{part}_{n:02}");
            let m = d.add_mesh(&name, Mesh::from_polygons(h.points.clone(), &h.faces, &[])?);
            let mut o = Object::new(ObjectData::Mesh(m));
            o.parent = Some(part.clone());
            d.add_object(&name, o);
        }
    }
    if !a.lods.is_empty() && d.objects.contains_key(&model) {
        for (k, o) in &a.lods {
            let mut o = o.clone();
            (o.hide_viewport, o.hide_render) = (false, false);
            d.add_object(&format!("{}_LOD{k}", a.name), o);
        }
        if engine == Engine::Unity { d.rename(genga_core::Kind::Object, &model, &format!("{}_LOD0", a.name))?; }
    }
    Ok(d)
}
/// Godot switches the loop on by the ending of the name, and takes the ending away.
fn mark_loops(a: &mut Asset) {
    let round: HashSet<&str> = a.moves.iter().filter(|m| m.r#loop).map(|m| &*m.name).collect();
    for o in a.doc.objects.values_mut().filter(|o| !o.animation.nla_tracks.is_empty()) {
        for t in Arc::make_mut(o).animation.nla_tracks.iter_mut().filter(|t| t.mute && round.contains(&*t.name)) {
            t.name += "-loop";
        }
    }
}

/// Names and lengths of the clips in the file.
fn clips(m: &Made) -> Vec<(String, f32)> {
    m.json["animations"].as_array().into_iter().flatten().map(|a| {
        let name = a["name"].as_str().unwrap_or("");
        let ends = a["samplers"].as_array().into_iter().flatten().filter_map(|s| m.json["accessors"][s["input"].as_u64()? as usize]["max"][0].as_f64());
        (name.strip_suffix("-loop").unwrap_or(name).to_string(), (ends.fold(0.0, f64::max) * 1000.0).round() as f32 / 1000.0)
    }).collect()
}
fn facts(m: &Made) -> Value {
    let j = &m.json;
    let n = |k: &str| j[k].as_array().map_or(0, |a| a.len());
    let count = |i: &Value| i.as_u64().and_then(|i| j["accessors"][i as usize]["count"].as_u64()).unwrap_or(0);
    let used = |k: usize| j["nodes"].as_array().is_some_and(|a| a.iter().any(|n| n["mesh"] == json!(k) && !n["name"].as_str().unwrap_or("").ends_with("colonly")));
    let tris: u64 = j["meshes"].as_array().into_iter().flatten().enumerate().filter(|(k, _)| used(*k)).flat_map(|(_, m)| m["primitives"].as_array().into_iter().flatten()).map(|p| if p["indices"].is_null() { count(&p["attributes"]["POSITION"]) } else { count(&p["indices"]) } / 3).sum();
    json!({ "triangles": tris, "materials": n("materials"), "pictures": n("images"), "bones": j["skins"].as_array().into_iter().flatten().map(|s| s["joints"].as_array().map_or(0, |a| a.len())).max().unwrap_or(0) })
}

/// From four sides, then three moments of every movement.
fn preview(s: &mut Session, a: &Asset, to: &Path) -> Result<PathBuf> {
    let seen: Vec<String> = a.doc.objects.keys().filter(|n| solid(&a.doc, n)).cloned().collect();
    let one = |s: &mut Session, d: &Doc, from: Vec3| shot(s, d, &Shot { width: 260, height: 300, samples: 16, focus: seen.clone(), from });
    let mut out = vec![];
    for (what, from) in [("front", vec3(0.0, -1.0, 0.1)), ("its left", vec3(1.0, 0.0, 0.1)), ("back", vec3(0.0, 1.0, 0.1)), ("its right", vec3(-1.0, 0.0, 0.1))] {
        out.push((what.to_string(), one(s, &a.doc, from)));
    }
    let takes = gltf::takes(&a.doc);
    let n = takes.len();
    for (i, (name, mut d, frames)) in takes.into_iter().enumerate() {
        s.progress(0.4 + 0.55 * i as f32 / n as f32, "Taking pictures")?;
        let (from, to) = (frames[0], frames[frames.len() - 1]);
        for u in [0.15, 0.4, 0.65, 0.9] {
            d.scene_mut().frame_current = from + (to - from) * u;
            out.push((format!("{name} {:.2} s", (to - from) * u / d.scene.fps), one(s, &d, vec3(0.8, -1.0, 0.3))));
        }
    }
    store(&sheet(&out, 8), Some(&to.to_string_lossy()), "asset")
}
