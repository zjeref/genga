//! `scene.check` finds planted mistakes, its repairs work, and it leaves good scenes alone.

use genga_core::*;
use genga_ops::Session;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
/// A table on the ground with a few things on it, lit and in view.
fn good() -> Session {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "material.add", json!({ "name": "Grey", "color": "#777a80" }));
    call(&mut s, "material.add", json!({ "name": "Wood", "color": "#9a6238" }));
    call(&mut s, "material.add", json!({ "name": "Red", "color": "#c2452f" }));
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Floor", "size": [8, 8, 0], "material": "Grey" }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Table", "size": [1.6, 0.9, 0.75], "location": [0, 0, 0.375], "material": "Wood" }));
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.09, 0.09, 0.1], "location": [0.3, -0.2, 0.8], "material": "Red" }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Apple", "size": 0.08, "location": [-0.3, -0.2, 0.79], "material": "Red" }));
    call(&mut s, "light.rig", json!({ "preset": "three_point" }));
    call(&mut s, "camera.frame", json!({ "objects": ["Table", "Cup", "Apple"], "direction": [-0.5, -1, 0.5] }));
    s
}
fn found(s: &mut Session, kind: &str) -> Vec<Value> {
    call(s, "scene.check", json!({ "only": [kind] }))["findings"].as_array().unwrap().clone()
}
/// The mistake is seen, about the right object, and gone after the repair.
fn repaired(s: &mut Session, kind: &str, object: &str) {
    let f = found(s, kind);
    let f = f.iter().find(|f| object.is_empty() || f["objects"].to_string().contains(object)).unwrap_or_else(|| panic!("no {kind} for {object}: {f:?}")).clone();
    let fix = &f["fix"];
    call(s, fix["op"].as_str().unwrap_or_else(|| panic!("no fix: {f}")), fix["params"].clone());
    let left = found(s, kind);
    assert!(!left.iter().any(|x| x["text"] == f["text"]), "still there after {fix}: {left:?}");
}

#[test]
fn a_good_scene_is_left_alone() {
    let mut s = good();
    let n = s.doc.history.steps.len();
    let r = call(&mut s, "scene.check", json!({}));
    let l = r["findings"].as_array().unwrap();
    assert!(l.iter().all(|f| f["severity"] == "hint"), "{l:?}");
    assert_eq!(s.doc.history.steps.len(), n, "looking is no step");
}

#[test]
fn things_stand_where_they_should() {
    let mut s = good();
    call(&mut s, "object.transform", json!({ "objects": "Cup", "move": [0, 0, 0.3] }));
    call(&mut s, "object.transform", json!({ "objects": "Apple", "move": [0, 0, -0.03] }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Melon", "size": 0.24, "location": [1.4, 0.3, 0.05], "material": "Red" }));
    repaired(&mut s, "floating", "Cup");
    repaired(&mut s, "overlap", "Apple");
    repaired(&mut s, "sunken", "Melon");
    let b = s.bounds("Cup").unwrap();
    assert!((b.min.z - 0.75).abs() < 0.005, "{b:?}");
    let b = s.bounds("Apple").unwrap();
    assert!((b.min.z - 0.75).abs() < 0.005, "{b:?}");
    let b = s.bounds("Melon").unwrap();
    assert!(b.min.z.abs() < 0.005, "{b:?}");
}

#[test]
fn things_do_not_run_through_each_other() {
    let mut s = good();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Block", "size": 0.5, "location": [0.9, 0, 0.25], "material": "Red" }));
    repaired(&mut s, "overlap", "Block");
}

#[test]
fn a_chair_is_not_twelve_metres_high() {
    let mut s = good();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Chair", "size": [6, 6, 12], "location": [20, 0, 6], "material": "Red" }));
    repaired(&mut s, "scale", "Chair");
    let h = s.bounds("Chair").unwrap().size().z;
    assert!((0.5..1.6).contains(&h), "{h}");
    // names that say nothing about size are left alone
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Thing", "size": 40, "location": [80, 0, 20], "material": "Red" }));
    assert!(found(&mut s, "scale").is_empty());
}

#[test]
fn the_camera_shows_the_subject() {
    let mut s = good();
    let cam = s.doc.scene.camera.clone().unwrap().to_string();
    // looking past it
    call(&mut s, "object.transform", json!({ "objects": cam, "rotation": [90, 0, 90] }));
    repaired(&mut s, "camera", "");
    let mut s = good();
    call(&mut s, "object.transform", json!({ "objects": "Table", "move": [1.6, 0, 0] }));
    repaired(&mut s, "camera", "Table");
}

#[test]
fn light_and_contrast() {
    let mut s = good();
    let lamps: Vec<String> = s.doc.lights.keys().cloned().collect();
    for l in &lamps {
        let e = s.doc.lights[l].energy;
        call(&mut s, "prop.set", json!({ "kind": "lights", "name": l, "path": "energy", "value": e * 0.001 }));
    }
    s.doc.scene_mut().world = None;
    repaired(&mut s, "light", "");
    let mut s = good();
    for l in &lamps {
        let e = s.doc.lights[l].energy;
        call(&mut s, "prop.set", json!({ "kind": "lights", "name": l, "path": "energy", "value": e * 80.0 }));
    }
    repaired(&mut s, "light", "");
}

#[test]
fn faces_in_the_same_place() {
    let mut s = good();
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Cloth", "size": [1, 0.6, 0], "location": [0, 0, 0.75], "material": "Red" }));
    repaired(&mut s, "z_fighting", "Cloth");
}

#[test]
fn materials_and_pictures() {
    let mut s = good();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Bare", "size": 0.2, "location": [2, 0, 0.1] }));
    repaired(&mut s, "material", "Bare");
}

#[test]
fn all_at_once() {
    let mut s = good();
    call(&mut s, "object.transform", json!({ "objects": "Cup", "move": [0, 0, 0.4] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Chair", "size": [3, 3, 9], "location": [6, 0, 4.5], "material": "Red" }));
    let depth = s.undo_depth();
    let r = call(&mut s, "scene.check", json!({ "fix": true }));
    assert!(r["fixed"].as_array().unwrap().len() >= 2, "{r}");
    assert_eq!(s.undo_depth(), depth + 1);
    let r = call(&mut s, "scene.check", json!({}));
    assert!(r["findings"].as_array().unwrap().iter().all(|f| f["severity"] != "high"), "{r}");
    assert!(s.call("scene.check", json!({ "only": ["beauty"] })).err().unwrap().to_string().contains("contrast"));
}

/// Mistakes that are made in the data itself.
#[test]
fn normals_pictures_and_faces() {
    let mut s = good();
    let reversed = |m: &Mesh| {
        let faces: Vec<Vec<u32>> = (0..m.face_count()).map(|f| m.face_verts(f).iter().rev().copied().collect()).collect();
        Mesh::from_polygons(m.positions.to_vec(), &faces, &[]).unwrap()
    };
    let ObjectData::Mesh(name) = s.doc.objects["Table"].data.clone() else { panic!() };
    let m = reversed(&s.doc.meshes[&name]);
    s.doc.meshes.insert(name.clone(), std::sync::Arc::new(m));
    let f = found(&mut s, "normals");
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0]["text"].as_str().unwrap().contains("\"Table\" is inside out"), "{f:?}");
    assert_eq!(f[0]["fix"]["op"], "mesh.normals");

    let mut s = good();
    s.doc.images.insert("Label".into(), std::sync::Arc::new(Image { filepath: "/nowhere/label.png".into(), ..Default::default() }));
    call(&mut s, "node.add", json!({ "owner": "Red", "type": "ShaderNodeTexImage", "name": "Picture" }));
    let t = std::sync::Arc::make_mut(s.doc.materials.get_mut("Red").unwrap());
    t.node_tree.nodes.get_mut("Picture").unwrap().props.insert("image".into(), json!("Label"));
    let f = found(&mut s, "texture");
    assert!(f[0]["text"].as_str().unwrap().contains("label.png"), "{f:?}");
    repaired(&mut s, "texture", "Red");

    let mut s = good();
    let m = std::sync::Arc::make_mut(s.doc.meshes.get_mut(&name).unwrap());
    let at = m.positions.clone();
    m.shape_keys.push(ShapeKey { name: "Smile".into(), positions: at });
    let f = found(&mut s, "expression");
    assert_eq!(f.len(), 1, "{f:?}");
    repaired(&mut s, "expression", "Table");
}

#[test]
fn parts_of_one_thing_and_wide_grounds_are_left_alone() {
    let mut s = good();
    for (n, z) in [("Window Frame", 1.5), ("Window Sill", 1.02)] {
        s.call("object.add", json!({ "type": "cube", "name": n, "size": [1, 0.1, if n.ends_with("Sill") { 0.08 } else { 1.0 }], "location": [6, 4, z] })).unwrap();
    }
    assert!(found(&mut s, "overlap").is_empty());
    // two chairs in one place are a mistake, whatever they are called
    for n in ["Bench Left", "Bench Right"] {
        s.call("object.add", json!({ "type": "cube", "name": n, "size": [1, 0.4, 0.45], "location": [-6, if n.ends_with("Left") { 4.0 } else { 4.2 }, 0.225] })).unwrap();
    }
    assert_eq!(found(&mut s, "overlap").len(), 1);
}
