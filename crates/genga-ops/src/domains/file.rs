//! Opening, saving, importing and exporting.

use crate::{domains::places, *};
use genga_core::*;
use genga_io::{ExportOptions, ImportOptions};
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::Path;

/// Start a new document: the start-up scene (cube, light, camera) or an empty one. Undo brings the old one back.
#[derive(Deserialize, JsonSchema)]
struct New {
    /// no cube, light and camera
    #[serde(default)]
    empty: bool,
}
fn new(s: &mut Session, p: New) -> Result<Value> {
    s.replace(if p.empty { Doc::empty() } else { Doc::startup() });
    Ok(json!({ "objects": s.doc.objects.keys().collect::<Vec<_>>() }))
}

/// Open a .genga file, or a Blender file (.blend) with its scene, cameras, lights, materials, animation and
/// render settings. Any other importable file (glb, vrm, fbx, obj, svg...) becomes a new document too.
#[derive(Deserialize, JsonSchema)]
struct Open {
    path: String,
    /// open a copy without a file of its own: file.save then asks for a new path
    #[serde(default)]
    copy: bool,
}
fn open(s: &mut Session, p: Open) -> Result<Value> {
    let ext = extension(&p.path);
    if ext == "blend" {
        let r = genga_io::import(&p.path, &ImportOptions::default())?;
        r.warnings.into_iter().for_each(|w| s.note(w));
        s.replace(r.doc);
        let d = &s.doc;
        return Ok(json!({ "objects": d.objects.len(), "frames": [d.scene.frame_start, d.scene.frame_end], "camera": d.scene.camera, "about": r.info }));
    }
    if ext != "genga" && genga_io::IMPORT_EXTENSIONS.contains(&&*ext) {
        s.replace(Doc::empty());
        return s.sub("file.import", json!({ "path": p.path }));
    }
    let mut l = file::load(&p.path)?;
    l.warnings.into_iter().for_each(|w| s.note(w));
    if p.copy {
        l.doc.path = None;
    }
    s.replace(l.doc);
    Ok(json!({ "objects": s.doc.objects.len(), "frames": [s.doc.scene.frame_start, s.doc.scene.frame_end], "camera": s.doc.scene.camera }))
}

/// Save the document. Without a path it goes to the file it came from. A path ending in .blend writes a copy
/// for Blender 4.2 or newer.
#[derive(Deserialize, JsonSchema)]
struct Save {
    /// "scene.genga"
    path: Option<String>,
}
fn save(s: &mut Session, p: Save) -> Result<Value> {
    let ext = p.path.as_deref().map(extension).unwrap_or_default();
    if ext == "blend" {
        return export(s, Export { path: p.path.unwrap(), objects: None, apply_modifiers: None, animations: None });
    }
    if let Some(x) = Some(ext).filter(|x| !x.is_empty() && x != "genga") {
        return Err(Error::invalid(format!("file.save writes .genga files; use file.export for .{x}")));
    }
    let path = s.save(p.path.as_ref().map(Path::new))?;
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(json!({ "path": path, "bytes": bytes }))
}

/// Add objects of another .genga file to this document, with their materials, animation and data.
#[derive(Deserialize, JsonSchema)]
struct Append {
    path: String,
    /// names or patterns inside that file; default: everything
    objects: Option<Names>,
}
fn append(s: &mut Session, p: Append) -> Result<Value> {
    let l = file::load(&p.path)?;
    l.warnings.into_iter().for_each(|w| s.note(w));
    let mut other = l.doc;
    let base = other.base_dir();
    if let Some(names) = &p.objects {
        let keep = Session::with(other.clone()).targets(Some(names))?;
        let keep: IndexSet<String> = keep.iter().flat_map(|n| other.with_descendants(n)).collect();
        for n in other.objects.keys().filter(|n| !keep.contains(*n)).cloned().collect::<Vec<_>>() {
            other.remove(Kind::Object, &n)?;
        }
        other.collections.retain(|_, c| !c.objects.is_empty() || !c.children.is_empty());
        other.purge();
    }
    // paths in the other file start from its own folder
    for i in other.images.values_mut().filter(|i| !i.filepath.is_empty()) {
        let i = std::sync::Arc::make_mut(i);
        i.filepath = base.join(&i.filepath).to_string_lossy().into_owned();
    }
    for i in other.sounds.values_mut().filter(|i| !i.filepath.is_empty()) {
        let i = std::sync::Arc::make_mut(i);
        i.filepath = base.join(&i.filepath).to_string_lossy().into_owned();
    }
    let names: Vec<String> = s.doc.append(&other).into_values().collect();
    select(s, &names);
    Ok(places(s, &names))
}

/// Bring in a model, a motion or a drawing: glb/gltf, vrm (anime characters), fbx, bvh, blend, obj, stl, ply, svg.
/// The new objects are selected. World and render settings of a .blend are only taken over by file.open.
#[derive(Deserialize, JsonSchema)]
struct Import {
    path: String,
    /// put the new objects into this collection (made if missing)
    collection: Option<String>,
    /// multiply all sizes; default: from the file's units
    scale: Option<f32>,
    /// turn VRM/MToon and unlit materials into anime toon materials (default true)
    toon: Option<bool>,
    /// where the model should stand
    location: Option<Xyz>,
}
fn import(s: &mut Session, p: Import) -> Result<Value> {
    if extension(&p.path) == "svg" {
        // drawings are what curve.add makes of them: 2 m wide unless scaled
        let mut v = s.sub("curve.add", json!({ "svg": p.path, "size": 2.0 * p.scale.unwrap_or(1.0), "location": p.location.map_or([0.0; 3], |l| l.0.to_array()) }))?;
        if let Some(c) = &p.collection {
            let names: Vec<String> = s.doc.selection.objects.iter().cloned().collect();
            s.sub("collection.link", json!({ "collection": c, "objects": names }))?;
        }
        v["about"] = json!({ "format": "svg" });
        return Ok(v);
    }
    let o = ImportOptions { scale: p.scale.unwrap_or(0.0), toon: p.toon.unwrap_or(true) };
    let r = genga_io::import_at(&p.path, &o, s.doc.scene.fps)?;
    r.warnings.into_iter().for_each(|w| s.note(w));
    if s.doc.actions.is_empty() && !r.doc.actions.is_empty() {
        let scene = s.doc.scene_mut();
        (scene.frame_start, scene.frame_end) = (r.doc.scene.frame_start, r.doc.scene.frame_end);
    }
    let had_camera = s.doc.scene.camera.is_some();
    let names: Vec<String> = s.doc.append(&r.doc).into_values().collect();
    if names.is_empty() {
        s.note("the file contains no objects");
    }
    let roots: Vec<String> = names.iter().filter(|n| s.doc.objects[&**n].parent.is_none()).cloned().collect();
    if let Some(l) = p.location {
        for n in &roots {
            s.doc.object_mut(n)?.location += l.0;
        }
    }
    if !had_camera {
        s.doc.scene_mut().camera = names.iter().find(|n| matches!(s.doc.objects[&**n].data, ObjectData::Camera(_))).cloned();
    }
    if let Some(c) = &p.collection {
        s.sub("collection.link", json!({ "collection": c, "objects": names }))?;
    }
    if o.toon && r.info.get("format").is_some_and(|f| f == "vrm") {
        // shade, hair lines and an even face: what the file cannot say
        super::look::drawn(s, roots.clone());
    }
    select(s, &names);
    let mut v = places(s, &roots);
    v["total_objects"] = json!(names.len());
    // who made it and what one may do with it
    v["about"] = Value::Object(r.info);
    let actions: Vec<_> = r.doc.actions.keys().collect();
    if !actions.is_empty() {
        v["animations"] = json!(actions);
    }
    Ok(v)
}

/// Write a model file (glb, gltf, fbx, blend, obj, stl, ply, bvh...); the format comes from the extension. .html is a page that shows it (file.web_page).
/// A .blend (Blender 4.2 or newer) holds the whole scene: objects, modifiers, node materials, rigs, animation,
/// cameras, lights and render settings, with all pictures inside.
#[derive(Deserialize, JsonSchema)]
struct Export {
    path: String,
    /// only these objects and their children; default: everything visible
    objects: Option<Names>,
    /// write the shape after modifiers (default true; .blend: false, they stay modifiers)
    apply_modifiers: Option<bool>,
    /// include animation where the format has it (default true)
    animations: Option<bool>,
}
fn export(s: &mut Session, p: Export) -> Result<Value> {
    let ext = extension(&p.path);
    if ext == "html" {
        return s.sub("file.web_page", json!({ "path": p.path, "objects": p.objects, "animations": p.animations }));
    }
    if !genga_io::EXPORT_EXTENSIONS.contains(&&*ext) {
        return Err(Error::not_found("export format", &ext, genga_io::EXPORT_EXTENSIONS.iter().copied()));
    }
    let objects = p.objects.as_ref().map(|n| s.targets(Some(n))).transpose()?.unwrap_or_default();
    if let Some(d) = Path::new(&p.path).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
    }
    let o = ExportOptions { objects, apply_modifiers: p.apply_modifiers.unwrap_or(ext != "blend"), animations: p.animations.unwrap_or(true) };
    genga_io::export(&p.path, &s.doc, &o)?.into_iter().for_each(|w| s.note(w));
    let bytes = std::fs::metadata(&p.path).map(|m| m.len()).unwrap_or(0);
    Ok(json!({ "path": p.path, "bytes": bytes }))
}

/// Remove data nothing uses any more (meshes, materials, images, actions...).
#[derive(Deserialize, JsonSchema)]
struct Purge {}
fn purge(s: &mut Session, _: Purge) -> Result<Value> {
    Ok(json!({ "removed": s.doc.purge() }))
}

/// Put all external pictures and sounds into the document, so that one file holds everything.
#[derive(Deserialize, JsonSchema)]
struct Pack {}
fn pack(s: &mut Session, _: Pack) -> Result<Value> {
    let mut n = 0;
    let mut load = |s: &mut Session, path: &str| match std::fs::read(s.doc.resolve_path(path)) {
        Ok(b) => {
            n += 1;
            Some(Buf::from(b))
        }
        Err(e) => {
            s.note(format!("{path}: {e}"));
            None
        }
    };
    for k in s.doc.images.keys().cloned().collect::<Vec<_>>() {
        let i = s.doc.image(&k)?;
        if i.packed.is_empty() && !i.filepath.is_empty() && !i.filepath.contains('#') {
            if let Some(b) = load(s, &i.filepath.clone()) {
                s.doc.image_mut(&k)?.packed = b;
            }
        }
    }
    for k in s.doc.sounds.keys().cloned().collect::<Vec<_>>() {
        let i = s.doc.sound(&k)?;
        if i.packed.is_empty() && !i.filepath.is_empty() {
            if let Some(b) = load(s, &i.filepath.clone()) {
                s.doc.sound_mut(&k)?.packed = b;
            }
        }
    }
    Ok(json!({ "packed": n }))
}

fn extension(p: &str) -> String {
    Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
pub(crate) fn select(s: &mut Session, names: &[String]) {
    let sel = &mut s.doc.selection;
    sel.objects = names.iter().cloned().collect();
    sel.active = names.first().cloned();
    sel.mode = Mode::Object;
    sel.bones.clear();
    sel.active_bone = None;
}

pub(crate) fn register(r: &mut Registry) {
    r.op("file.new", new);
    r.op("file.open", open);
    r.op("file.save", save).read_only();
    r.op("file.append", append);
    r.op("file.import", import);
    r.op("file.export", export).read_only();
    r.op("file.purge", purge);
    r.op("file.pack", pack);
}
