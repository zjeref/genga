//! Files, properties, history.

use genga_core::*;
use genga_ops::Session;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
struct Dir(std::path::PathBuf);
impl Dir {
    fn new(n: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("genga-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn at(&self, f: &str) -> String {
        self.0.join(f).to_string_lossy().into()
    }
}
impl std::ops::Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn save_open_append() {
    let d = Dir::new("files");
    let mut s = Session::new();
    call(&mut s, "material.add", json!({ "name": "Red", "color": "red", "objects": "Cube" }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Moon", "location": [0, 0, 4], "parent": "Cube" }));
    assert!(s.is_dirty());
    call(&mut s, "file.save", json!({ "path": d.at("a") }));
    assert!(!s.is_dirty() && std::path::Path::new(&d.at("a.genga")).is_file(), "the extension is added");
    let text = std::fs::read_to_string(d.at("a.genga")).unwrap();
    assert!(text.len() < 5000, "a small scene is a small readable file: {} bytes", text.len());

    call(&mut s, "file.new", json!({ "empty": true }));
    assert_eq!(s.doc.objects.len(), 0);
    call(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.objects.len(), 4, "even New can be undone");
    call(&mut s, "file.open", json!({ "path": d.at("a.genga") }));
    assert_eq!(s.doc.object("Moon").unwrap().parent.as_deref(), Some("Cube"));

    // the same names again: they get numbers, and references follow
    let r = call(&mut s, "file.append", json!({ "path": d.at("a.genga"), "objects": "Moon" }));
    assert!(r.to_string().contains("Moon.001"), "{r}");
    let e = err(&mut s, "file.open", json!({ "path": d.at("missing.genga") }));
    assert!(e.contains("missing.genga"), "{e}");
    assert!(s.doc.objects.contains_key("Moon.001"), "a failed open changes nothing");
}

#[test]
fn files_of_other_programs() {
    let d = Dir::new("others");
    let mut s = Session::new();
    let blend = concat!(env!("CARGO_MANIFEST_DIR"), "/../genga-io/src/blend/sample.blend");
    let r = call(&mut s, "file.open", json!({ "path": blend }));
    assert!(r["about"]["generator"].as_str().unwrap().starts_with("Blender 5"), "{r}");
    assert!(s.doc.scene.camera.is_some() && !s.doc.objects.contains_key("Cube.001"), "a new document with the camera of the file");
    let n = s.doc.objects.len();
    call(&mut s, "file.import", json!({ "path": blend, "collection": "Second", "location": [9, 0, 0] }));
    assert_eq!(s.doc.objects.len(), 2 * n);
    let e = err(&mut s, "file.export", json!({ "path": d.at("a.max") }));
    assert!(e.contains("glb") && e.contains("blend,"), "{e}");
    // and back: what is written is read again, object by object
    let mut names: Vec<String> = s.doc.objects.keys().cloned().collect();
    call(&mut s, "file.export", json!({ "path": d.at("a.blend") }));
    call(&mut s, "file.open", json!({ "path": d.at("a.blend") }));
    let mut again: Vec<String> = s.doc.objects.keys().cloned().collect();
    (names.sort(), again.sort());
    assert_eq!(names, again);

    std::fs::write(d.at("a.svg"), "<svg viewBox='0 0 20 10'><rect width='20' height='10' fill='red'/><circle cx='5' cy='5' r='2'/></svg>").unwrap();
    call(&mut s, "file.open", json!({ "path": d.at("a.svg") }));
    let size: Vec<f32> = s.doc.curves.values().map(|c| c.splines[0].points.iter().map(|p| p.co.x).fold(f32::MIN, f32::max)).collect();
    assert!(s.doc.curves.len() == 2 && size.iter().any(|x| (x - 1.0).abs() < 1e-3), "{size:?}");
}

#[test]
fn properties_by_path() {
    let mut s = Session::new();
    call(&mut s, "prop.set", json!({ "name": "Cube", "path": "location", "value": [1, 2, 3] }));
    call(&mut s, "prop.set", json!({ "name": "Cube", "path": "location.z", "value": 9 }));
    assert_eq!(s.doc.object("Cube").unwrap().location, vec3(1.0, 2.0, 9.0));
    call(&mut s, "prop.set", json!({ "name": "Light", "path": "data.energy", "value": 77 }));
    assert_eq!(call(&mut s, "prop.get", json!({ "name": "Light", "path": "data.energy" }))["value"].as_f64(), Some(77.0), "{:?}", s.doc.lights);
    call(&mut s, "material.add", json!({ "name": "M" }));
    call(&mut s, "prop.set", json!({ "kind": "materials", "name": "M", "path": "node_tree.nodes[\"Principled BSDF\"].inputs[\"Roughness\"]", "value": 0.9 }));
    call(&mut s, "prop.set_many", json!({ "items": [{ "kind": "scene", "path": "render.samples", "value": 7 }, { "name": "Camera", "path": "data.lens", "value": 85 }] }));
    assert_eq!(s.doc.scene.render.samples, 7);
    let before = s.doc.scene.clone();
    let e = err(&mut s, "prop.set_many", json!({ "items": [{ "kind": "scene", "path": "render.samples", "value": 9 }, { "name": "Camera", "path": "data.lenz", "value": 85 }] }));
    assert!(e.contains("item 2") && e.contains("lens"), "{e}");
    assert_eq!(*s.doc.scene, *before, "all or nothing");
}

#[test]
fn info_and_history() {
    let mut s = Session::new();
    let i = call(&mut s, "scene.info", json!({}));
    assert!(i.to_string().contains("Camera") && i.to_string().contains("Cube"), "{i}");
    for x in 1..4 {
        call(&mut s, "object.transform", json!({ "objects": "Cube", "location": [x, 0, 0] }));
    }
    let h = call(&mut s, "edit.history", json!({}));
    assert_eq!(h["undo"].as_array().unwrap().len(), 3);
    call(&mut s, "edit.undo", json!({ "steps": 2 }));
    assert_eq!(s.doc.object("Cube").unwrap().location.x, 1.0);
    call(&mut s, "scene.clear", json!({}));
    assert_eq!((s.doc.objects.len(), s.doc.meshes.len()), (0, 0));
    let w = json!(s.doc.scene.world);
    call(&mut s, "data.rename", json!({ "kind": "worlds", "name": w, "new_name": "Sky" }));
    assert_eq!(s.doc.scene.world.as_deref(), Some("Sky"));
}

/// The size of a turned thing is that of the thing, not of the box around the box around it.
#[test]
fn a_turned_thing_keeps_its_size() {
    let mut s = Session::with(Doc::empty());
    let size = |v: &Value| -> Vec<f64> { v["size"].as_array().unwrap().iter().map(|v| (v.as_f64().unwrap() * 1000.0).round() / 1000.0).collect() };
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Rod", "size": [0.4, 0.4, 3], "location": [0, 0, 2] }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 1, "location": [0, 0, 2] }));
    for turn in [json!([0, 45, 0]), json!([0, 90, 0]), json!([30, 45, 60])] {
        let r = call(&mut s, "object.transform", json!({ "objects": ["Rod", "Ball"], "rotation": turn }));
        let i = call(&mut s, "scene.info", json!({}));
        for r in [&r, &i] { assert_eq!((size(&r["objects"][0]), size(&r["objects"][1])), (vec![0.4, 0.4, 3.0], vec![1.0; 3]), "{turn}: {r}"); }
    }
    // the room it takes is exact: a ball is as high as it was
    call(&mut s, "object.delete", json!({ "objects": "Rod" }));
    let b = call(&mut s, "scene.info", json!({}))["bounds"].clone();
    let high = b["max"][2].as_f64().unwrap() - b["min"][2].as_f64().unwrap();
    assert!((0.97..1.001).contains(&high), "{b}");
}
