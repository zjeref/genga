//! Looking at the scene, scene settings, properties, datablocks, undo.

use crate::{domains::{degrees, hex, num, xyz}, *};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// What is in the scene: objects with place, size and material, camera, frames, render settings, and hints about likely mistakes. Start here.
///
/// The size of an object is measured along its own axes, before it is turned, as object.add and object.transform take it. `object.info` gives the box it fills in the world.
#[derive(Deserialize, JsonSchema)]
struct Info {
    /// only these objects, e.g. "Tree*"
    objects: Option<Names>,
    /// also modifiers, constraints, animation, vertex counts
    #[serde(default)]
    detail: bool,
    /// at most this many objects (default 200)
    limit: Option<usize>,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let e = s.eval();
    let names: Vec<String> = match &p.objects {
        Some(n) => s.targets(Some(n))?,
        None => s.doc.objects.keys().cloned().collect(),
    };
    let limit = p.limit.unwrap_or(200);
    let mut objects = vec![];
    for n in names.iter().take(limit) {
        objects.push(describe(s, &e, n, p.detail)?);
    }
    let sc = s.doc.scene.clone();
    let d = &s.doc;
    let b = e.instances.iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0).fold(Aabb::EMPTY, |b, i| b.union(&session::box_at(&i.mesh, &i.transform)));
    let r = &sc.render;
    let mut out = json!({
        "file": d.path,
        "objects": objects,
        "frames": { "current": num(sc.frame_current), "start": sc.frame_start, "end": sc.frame_end, "fps": num(sc.fps), "figures_every": sc.figures_every, "seconds": num((sc.frame_end - sc.frame_start + 1) as f32 / sc.fps) },
        "camera": sc.camera,
        "render": { "engine": r.engine, "size": r.size(), "samples": r.samples, "view_transform": sc.view.view_transform },
        "selected": d.selection.objects,
        "mode": d.selection.mode,
    });
    if names.len() > limit {
        out["more_objects"] = json!(names.len() - limit);
    }
    if !b.is_empty() {
        out["bounds"] = json!({ "min": xyz(b.min), "max": xyz(b.max) });
    }
    if !d.collections.is_empty() {
        out["collections"] = json!(d.collections.iter().map(|(n, c)| (n.clone(), json!({ "objects": c.objects.len(), "children": c.children, "hidden": c.hide_viewport || c.hide_render }))).collect::<serde_json::Map<_, _>>());
    }
    if !sc.markers.is_empty() {
        out["markers"] = json!(sc.markers.iter().map(|m| json!({ "name": m.name, "frame": num(m.frame), "camera": m.camera })).collect::<Vec<_>>());
    }
    if !sc.strips.is_empty() {
        out["strips"] = json!(sc.strips.len());
    }
    let h = hints(s, &e);
    if !h.is_empty() {
        out["hints"] = json!(h);
    }
    Ok(out)
}

fn describe(s: &mut Session, e: &EvalScene, n: &str, detail: bool) -> Result<Value> {
    let o = s.doc.object(n)?.clone();
    let m = e.objects.get(n).map(|x| x.matrix_world).unwrap_or(Affine3A::IDENTITY);
    let mut v = json!({ "name": n, "type": o.data.type_name(), "location": xyz(m.translation) });
    let r = quat_to_euler(m.to_scale_rotation_translation().1, RotationMode::Xyz);
    if r.abs().max_element() > 1e-5 {
        v["rotation"] = degrees(r);
    }
    if let Some(rm) = e.objects.get(n).and_then(|x| x.render_mesh.as_ref()).filter(|r| !r.bounds.is_empty()) {
        v["size"] = xyz(session::own_size(rm, &m));
    }
    match &o.data {
        ObjectData::Light(l) => {
            let l = s.doc.light(l)?;
            v["light"] = json!({ "type": l.kind, "energy": num(l.energy), "color": hex(l.color) });
        }
        ObjectData::Camera(c) => v["lens"] = num(s.doc.camera(c)?.lens),
        ObjectData::Font(t) => v["text"] = json!(s.doc.text(t)?.body),
        ObjectData::Armature(a) => v["bones"] = json!(s.doc.armature(a)?.bones.len()),
        _ => {}
    }
    if o.data.is_geometry() {
        let own = own_materials(&s.doc, &o);
        let slots = own.len().max(o.materials.len());
        let mats: Vec<_> = (0..slots).filter_map(|i| o.material_slot(own, i)).collect();
        match &mats[..] {
            [] => {}
            [m] => v["material"] = json!(m),
            m => v["materials"] = json!(m),
        }
    }
    if let Some(p) = &o.parent {
        v["parent"] = json!(p);
        if let Some(b) = &o.parent_bone {
            v["parent_bone"] = json!(b);
        }
    }
    if e.objects.get(n).is_some_and(|x| !x.visible) || o.hide_render {
        v["hidden"] = json!(if o.hide_render && !o.hide_viewport { "in renders" } else if o.hide_render { "everywhere" } else { "in the viewport" });
    }
    if let Some(c) = &o.instance_collection {
        v["instance_of"] = json!(c);
    }
    if !o.animation.is_empty() {
        v["animated"] = json!(o.animation.action.as_ref().and_then(|a| s.doc.actions.get(a)).and_then(|a| a.range()).map_or(json!(true), |(a, b)| json!([num(a), num(b)])));
    }
    if detail {
        if !o.modifiers.is_empty() {
            v["modifiers"] = json!(o.modifiers.iter().map(|m| if m.name == m.kind.label() { m.kind.type_name().to_string() } else { format!("{} ({})", m.name, m.kind.type_name()) }).collect::<Vec<_>>());
        }
        if !o.constraints.is_empty() {
            v["constraints"] = json!(o.constraints.iter().map(|c| c.kind.label()).collect::<Vec<_>>());
        }
        if let Some(m) = e.objects.get(n).and_then(|x| x.mesh.as_ref()) {
            v["mesh"] = json!({ "vertices": m.vert_count(), "faces": m.face_count() });
        }
        if !o.shape_keys.is_empty() {
            v["shape_keys"] = json!(o.shape_keys);
        }
        for (k, on) in [("rigid_body", o.rigid_body.is_some()), ("particles", !o.particle_systems.is_empty()), ("force_field", o.force_field.is_some())] {
            if on {
                v[k] = json!(true);
            }
        }
        let c: Vec<_> = s.doc.collections_of(n).collect();
        if !c.is_empty() {
            v["collections"] = json!(c);
        }
    }
    Ok(v)
}
/// Material slots of an object's own data.
pub(crate) fn own_materials<'a>(d: &'a Doc, o: &Object) -> &'a [Option<String>] {
    match &o.data {
        ObjectData::Mesh(m) => d.meshes.get(m).map(|m| &m.materials[..]),
        ObjectData::Curve(m) => d.curves.get(m).map(|m| &m.materials[..]),
        ObjectData::Font(m) => d.texts.get(m).map(|m| &m.materials[..]),
        _ => None,
    }
    .unwrap_or(&[])
}

/// Is there no light worth the name: no lamp, nothing that glows, and a world as dark as the grey of a new scene?
pub fn unlit(e: &EvalScene) -> bool {
    let dark_world = e.world.as_ref().is_none_or(|w| w.node_tree.surface().is_some_and(|(_, n)| n.kind == "ShaderNodeBackground" && w.node_tree.links.len() == 1 && n.inputs.get("Color").map_or(0.0, |c| c.as_f32()) * n.inputs.get("Strength").map_or(1.0, |c| c.as_f32()) < 0.06));
    let glows = e.materials.values().any(|m| m.node_tree.nodes.values().any(|n| n.kind == "ShaderNodeEmission" || n.inputs.get("Emission Strength").is_some_and(|v| v.as_f32() > 0.0)));
    e.lights.is_empty() && dark_world && !glows
}
/// Things that usually mean a disappointing render.
fn hints(s: &Session, e: &EvalScene) -> Vec<String> {
    let mut out = vec![];
    let d = &s.doc;
    let drawable: Vec<&EvalInstance> = e.instances.iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0 && !i.mesh.positions.is_empty()).collect();
    if drawable.is_empty() {
        return out;
    }
    match &e.camera {
        None => out.push("there is no active camera: camera.add makes one, camera.frame points it at the objects".into()),
        Some(c) => {
            let (w, h) = d.scene.render.size();
            let sees = |i: &&&EvalInstance| {
                let b = i.mesh.bounds.transformed(&i.transform);
                b.contains(c.position()) || b.corners().iter().chain([&b.center()]).any(|p| { let q = c.project(*p, w, h); q.z > 0.0 && (-0.05..1.05).contains(&q.x) && (-0.05..1.05).contains(&q.y) })
            };
            let seen = drawable.iter().filter(sees).count();
            if seen == 0 {
                out.push(format!("the camera \"{}\" sees none of the objects: use camera.frame", c.object));
            }
            let inside: Vec<&str> = drawable.iter().filter(|i| i.mesh.bounds.transformed(&i.transform).contains(c.position()) && i.mesh.bounds.transformed(&i.transform).radius() < 50.0).map(|i| &*i.object).take(3).collect();
            if !inside.is_empty() {
                out.push(format!("the camera is inside the box of {}", inside.join(", ")));
            }
        }
    }
    if unlit(e) {
        out.push("nothing gives light: use light.rig, light.add or world.set".into());
    }
    let (f, sc) = (d.scene.frame_current, &d.scene);
    if f < sc.frame_start as f32 || f > sc.frame_end as f32 {
        out.push(format!("the current frame {f} is outside the frame range {}-{}", sc.frame_start, sc.frame_end));
    }
    if let Some((_, last)) = d.actions.values().filter_map(|a| a.range()).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
        if last > sc.frame_end as f32 + 0.5 {
            out.push(format!("animation goes on until frame {last}, but the scene ends at {}", sc.frame_end));
        }
    }
    for (k, n) in d.broken_refs().into_iter().take(5) {
        out.push(format!("something refers to {} \"{n}\", which does not exist", k.label()));
    }
    out
}

/// Scene settings: frame range, frame rate, current frame, camera, gravity.
#[derive(Deserialize, JsonSchema)]
struct Set {
    /// go to this frame
    frame: Option<f32>,
    frame_start: Option<i32>,
    frame_end: Option<i32>,
    fps: Option<f32>,
    /// how anime moves: the film draws figures anew only at every so many frames and holds them in between, while the camera moves in every one. 2 = "on twos" at 24 a second, 3 = calmer, 1 = off
    figures_every: Option<u32>,
    /// picture size in pixels: 1920 x 1080, or 1080 x 1920 for phones
    width: Option<u32>,
    height: Option<u32>,
    /// object that renders
    camera: Option<String>,
    /// metres per second squared, [0, 0, -9.81] on earth
    gravity: Option<Xyz>,
    name: Option<String>,
    /// position of the 3D cursor, where new objects appear
    cursor: Option<Xyz>,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    if let Some(c) = &p.camera {
        if !matches!(s.doc.object(c)?.data, ObjectData::Camera(_)) {
            return Err(Error::invalid(format!("\"{c}\" is not a camera")));
        }
    }
    if p.fps.is_some_and(|f| !(f > 0.0 && f <= 1000.0)) {
        return Err(Error::invalid("fps must be between 0 and 1000"));
    }
    if p.figures_every.is_some_and(|n| !(1..=12).contains(&n)) {
        return Err(Error::invalid("figures_every must be 1 (off) to 12; anime at 24 frames a second has 2, slow scenes 3"));
    }
    let sc = s.doc.scene_mut();
    sc.figures_every = p.figures_every.unwrap_or(sc.figures_every);
    (sc.frame_start, sc.frame_end) = (p.frame_start.unwrap_or(sc.frame_start), p.frame_end.unwrap_or(sc.frame_end));
    if sc.frame_end < sc.frame_start {
        return Err(Error::invalid(format!("frame_end {} is before frame_start {}", sc.frame_end, sc.frame_start)));
    }
    sc.fps = p.fps.unwrap_or(sc.fps);
    if p.width.is_some() || p.height.is_some() {
        let r = &mut sc.render;
        (r.resolution_x, r.resolution_y) = (p.width.unwrap_or(r.resolution_x), p.height.unwrap_or(r.resolution_y));
        r.resolution_percentage = 100;
        if !(1..=16384).contains(&r.resolution_x) || !(1..=16384).contains(&r.resolution_y) {
            return Err(Error::invalid("width and height must be 1 to 16384"));
        }
    }
    sc.frame_current = p.frame.unwrap_or(sc.frame_current);
    sc.gravity = p.gravity.map_or(sc.gravity, |g| g.0);
    sc.cursor_location = p.cursor.map_or(sc.cursor_location, |g| g.0);
    sc.camera = p.camera.or(sc.camera.take());
    sc.name = p.name.unwrap_or(std::mem::take(&mut sc.name));
    Ok(json!({ "frame": num(sc.frame_current), "frame_start": sc.frame_start, "frame_end": sc.frame_end, "fps": num(sc.fps), "figures_every": sc.figures_every, "camera": sc.camera, "seconds": num((sc.frame_end - sc.frame_start + 1) as f32 / sc.fps) }))
}

/// Delete all objects, timeline strips and markers. Render settings and the world stay.
#[derive(Deserialize, JsonSchema)]
struct Clear {}
fn clear(s: &mut Session, _: Clear) -> Result<Value> {
    let n = s.doc.objects.len();
    let keep = Doc { scene: s.doc.scene.clone(), worlds: s.doc.worlds.clone(), images: s.doc.images.clone(), node_groups: s.doc.node_groups.clone(), actions: s.doc.actions.clone(), path: s.doc.path.clone(), ..Default::default() };
    s.doc = keep;
    let sc = s.doc.scene_mut();
    sc.camera = None;
    sc.markers.clear();
    sc.strips.clear();
    s.doc.purge();
    Ok(json!({ "deleted": n }))
}

// ---------------------------------------------------------------- properties

/// Read any property. Paths are Blender's: `location`, `modifiers["Subdivision"].levels`, `data.energy`, `node_tree.nodes["Principled BSDF"].inputs["Roughness"]`, `render.samples` (kind "scene"). Without a path: everything that differs from the defaults.
#[derive(Deserialize, JsonSchema)]
struct Get {
    /// objects (default), materials, lights, cameras, worlds, scene, meshes, armatures, images...
    kind: Option<String>,
    /// datablock name; default: the active object
    name: Option<String>,
    path: Option<String>,
}
fn block(s: &Session, kind: &Option<String>, name: &Option<String>) -> Result<(Kind, String)> {
    let kind = kind.as_deref().map(Kind::parse).transpose()?.unwrap_or(Kind::Object);
    let name = match (kind, name) {
        (Kind::Scene, _) => s.doc.scene.name.clone(),
        (Kind::Object, n) => s.target(n.as_deref())?,
        (Kind::World, None) => s.doc.scene.world.clone().ok_or_else(|| Error::invalid("the scene has no world"))?,
        (_, Some(n)) => n.clone(),
        (k, None) => return Err(Error::invalid(format!("pass the name of the {}", k.label()))),
    };
    Ok((kind, name))
}
fn get(s: &mut Session, p: Get) -> Result<Value> {
    let (kind, name) = block(s, &p.kind, &p.name)?;
    let Some(path) = &p.path else { return genga_core::file::block(&s.doc, kind, &name) };
    let (kind, name, path) = props::resolve(&s.doc, kind, &name, path)?;
    Ok(json!({ "value": props::get(&s.doc, kind, &name, &path)? }))
}

/// Set any property; see prop.get for paths. Colours may be "#rrggbb" or names, one number fills a vector. Angles here are in RADIANS, as in the data model.
#[derive(Deserialize, JsonSchema, Clone)]
struct SetProp {
    /// objects (default), materials, lights, cameras, worlds, scene...
    kind: Option<String>,
    /// name, list or pattern; default: the active object
    name: Option<Names>,
    path: String,
    value: Value,
}
fn set_prop(s: &mut Session, p: SetProp) -> Result<Value> {
    let kind = p.kind.as_deref().map(Kind::parse).transpose()?.unwrap_or(Kind::Object);
    let names = match (&p.name, kind) {
        (Some(Names::Many(_)), Kind::Object) => s.targets(p.name.as_ref())?,
        (Some(Names::One(n)), Kind::Object) if n.contains('*') => s.targets(p.name.as_ref())?,
        (Some(n), _) if n.list().len() != 1 || n.list()[0].contains('*') => {
            let all = s.doc.names(kind);
            let hits: Vec<String> = n.list().iter().flat_map(|n| all.iter().filter(|x| matches(n, x)).map(|x| x.to_string()).collect::<Vec<_>>()).collect();
            if hits.is_empty() {
                return Err(Error::invalid(format!("no {} matches", kind.label())));
            }
            hits
        }
        (n, _) => vec![block(s, &p.kind, &n.as_ref().map(|n| n.list()[0].clone()))?.1],
    };
    let mut last = Value::Null;
    for n in &names {
        let (k, n, path) = props::resolve(&s.doc, kind, n, &p.path)?;
        props::set(&mut s.doc, k, &n, &path, p.value.clone())?;
        last = props::get(&s.doc, k, &n, &path)?;
    }
    Ok(if names.len() == 1 { json!({ "value": last }) } else { json!({ "changed": names.len(), "value": last }) })
}

/// Set many properties in one go: a list of {kind?, name?, path, value}. All or nothing.
#[derive(Deserialize, JsonSchema)]
struct SetMany {
    items: Vec<SetProp>,
}
fn set_many(s: &mut Session, p: SetMany) -> Result<Value> {
    for (i, it) in p.items.iter().enumerate() {
        set_prop(s, it.clone()).map_err(|e| Error::invalid(format!("item {}: {e}", i + 1)))?;
    }
    Ok(json!({ "changed": p.items.len() }))
}

// ---------------------------------------------------------------- datablocks

/// Names of all datablocks of a kind, or how many there are of each kind.
#[derive(Deserialize, JsonSchema)]
struct List {
    /// materials, images, meshes, actions, node_groups, worlds, sounds, armatures...
    kind: Option<String>,
}
fn list(s: &mut Session, p: List) -> Result<Value> {
    Ok(match p.kind {
        Some(k) => {
            let k = Kind::parse(&k)?;
            let unused: Vec<String> = s.doc.orphans().into_iter().filter(|o| o.0 == k).map(|o| o.1).collect();
            json!({ "names": s.doc.names(k), "unused": unused })
        }
        None => Value::Object(Kind::ALL.iter().map(|k| (k.plural().to_string(), json!(s.doc.names(*k).len()))).filter(|(_, n)| *n != 0).collect()),
    })
}

/// Rename a material, image, action or other datablock; everything that uses it follows.
#[derive(Deserialize, JsonSchema)]
struct Rename {
    kind: String,
    name: String,
    new_name: String,
}
fn rename(s: &mut Session, p: Rename) -> Result<Value> {
    let k = Kind::parse(&p.kind)?;
    Ok(json!({ "name": s.doc.rename(k, &p.name, &p.new_name)? }))
}

/// Delete a material, image, action or other datablock and all references to it.
#[derive(Deserialize, JsonSchema)]
struct Remove {
    kind: String,
    name: String,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let k = Kind::parse(&p.kind)?;
    let before = s.doc.objects.len();
    s.doc.remove(k, &p.name)?;
    let gone = before - s.doc.objects.len();
    if gone > 0 && k != Kind::Object {
        s.note(format!("{gone} object(s) that used it were deleted too"));
    }
    Ok(json!({ "removed": p.name }))
}

// ---------------------------------------------------------------- history

/// Undo the last changes.
#[derive(Deserialize, JsonSchema)]
struct Undo {
    /// how many (default 1)
    steps: Option<usize>,
}
fn undo(s: &mut Session, p: Undo) -> Result<Value> {
    let done: Vec<String> = (0..p.steps.unwrap_or(1)).map_while(|_| s.undo()).collect();
    if done.is_empty() { Err(Error::invalid("nothing to undo")) } else { Ok(json!({ "undone": done })) }
}
/// Redo what was undone.
#[derive(Deserialize, JsonSchema)]
struct Redo {
    /// how many (default 1)
    steps: Option<usize>,
}
fn redo(s: &mut Session, p: Redo) -> Result<Value> {
    let done: Vec<String> = (0..p.steps.unwrap_or(1)).map_while(|_| s.redo()).collect();
    if done.is_empty() { Err(Error::invalid("nothing to redo")) } else { Ok(json!({ "redone": done })) }
}
/// The steps that can be undone, latest first.
#[derive(Deserialize, JsonSchema)]
struct History {}
fn history(s: &mut Session, _: History) -> Result<Value> {
    let (all, undone) = s.history();
    let n = all.len() - undone;
    Ok(json!({ "undo": all[..n].iter().rev().take(50).collect::<Vec<_>>(), "redo": all[n..].iter().collect::<Vec<_>>() }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("scene.info", info).read_only();
    r.op("scene.set", set);
    r.op("scene.clear", clear);
    r.op("prop.get", get).read_only();
    r.op("prop.set", set_prop);
    r.op("prop.set_many", set_many);
    r.op("data.list", list).read_only();
    r.op("data.rename", rename);
    r.op("data.remove", remove);
    // these change the document through the history itself, so they are no steps of their own
    r.op("edit.undo", undo).read_only();
    r.op("edit.redo", redo).read_only();
    r.op("edit.history", history).read_only();
}
