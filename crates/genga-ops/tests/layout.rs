//! Objects, placing, collections, cameras: what the operators promise in their help texts.

use genga_core::*;
use genga_ops::{Session, registry};

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn empty() -> Session {
    Session::with(Doc::empty())
}
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-3, "{a} is not {b}");
}

#[test]
fn every_operator_documents_itself() {
    let all: Vec<_> = registry().iter().collect();
    assert!(all.len() > 60, "{}", all.len());
    for d in &all {
        assert!(d.summary().len() > 10, "{}: {:?}", d.name, d.summary());
        assert!(d.schema["type"] == "object", "{}: {}", d.name, d.schema);
    }
    assert_eq!(registry().search("camera cut")[0].name, "camera.active");
}

#[test]
fn unknown_names_get_suggestions() {
    let mut s = Session::new();
    let e = err(&mut s, "object.add", json!({ "type": "sphere", "locaton": [0, 0, 1] }));
    assert!(e.contains("locaton") && e.contains("location"), "{e}");
    let e = err(&mut s, "object.transform", json!({ "objects": "Cub", "location": [0, 0, 1] }));
    assert!(e.contains("Cube"), "{e}");
    let e = err(&mut s, "object.ad", json!({}));
    assert!(e.contains("object.add"), "{e}");
}

#[test]
fn add_shapes_with_real_sizes() {
    let mut s = empty();
    for (ty, size) in [("cube", json!([4, 0.2, 3])), ("sphere", json!(2.5)), ("cylinder", json!([1, 1, 4])), ("cone", json!(1)), ("torus", json!(2)), ("plane", json!([10, 6, 1])), ("capsule", json!([0.5, 0.5, 2])), ("monkey", json!(2)), ("rounded_box", json!([1, 2, 0.5]))] {
        let r = call(&mut s, "object.add", json!({ "type": ty, "size": size, "location": [1, 2, 3] }));
        let n = r["objects"][0]["name"].as_str().unwrap().to_string();
        let b = s.bounds(&n).unwrap().size();
        let want: Vec3 = serde_json::from_value(if size.is_array() { size.clone() } else { json!([size, size, size]) }).unwrap();
        if size.is_array() {
            for i in 0..3 {
                assert!(b[i] < 1e-6 || (b[i] - want[i]).abs() < 0.02, "{ty}: {b} is not {want}");
            }
        } else {
            assert!((b.max_element() - want.x).abs() < 0.02, "{ty}: {b} is not {want}");
        }
    }
    let e = err(&mut s, "object.add", json!({ "type": "cube", "size": [1, 0, 1] }));
    assert!(e.contains("positive"), "{e}");
    let e = err(&mut s, "object.add", json!({ "type": "sfere" }));
    assert!(e.contains("sphere"), "{e}");
}

#[test]
fn transform_absolute_relative_and_parented() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "empty", "name": "Car", "location": [10, 0, 0], "rotation": [0, 0, 90] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Wheel", "location": [11, 0, 0], "parent": "Car" }));
    let at = |s: &mut Session, n: &str| -> Vec3 { s.matrix_world(n).unwrap().translation.into() };
    assert!(at(&mut s, "Wheel").abs_diff_eq(vec3(11.0, 0.0, 0.0), 1e-4), "stays where it was put");
    call(&mut s, "object.transform", json!({ "objects": "Car", "move": [0, 5, 0] }));
    assert!(at(&mut s, "Wheel").abs_diff_eq(vec3(11.0, 5.0, 0.0), 1e-4), "follows its parent: {}", at(&mut s, "Wheel"));
    call(&mut s, "object.transform", json!({ "objects": "Wheel", "location": [null, null, 2] }));
    assert!(at(&mut s, "Wheel").abs_diff_eq(vec3(11.0, 5.0, 2.0), 1e-4), "world place although parented: {}", at(&mut s, "Wheel"));
    call(&mut s, "object.unparent", json!({ "objects": "Wheel" }));
    assert!(at(&mut s, "Wheel").abs_diff_eq(vec3(11.0, 5.0, 2.0), 1e-4), "keeps its place: {}", at(&mut s, "Wheel"));
    let e = err(&mut s, "object.parent", json!({ "objects": "Car", "parent": "Car" }));
    assert!(!e.is_empty());
}

#[test]
fn apply_origin_join_and_undo() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "A", "size": 2, "scale": [2, 1, 1], "location": [0, 0, 1] }));
    call(&mut s, "object.apply", json!({ "objects": "A", "scale": true }));
    assert_eq!(s.doc.object("A").unwrap().scale, Vec3::ONE);
    near(s.bounds("A").unwrap().size().x, 4.0);
    call(&mut s, "object.origin", json!({ "objects": "A", "to": "bottom" }));
    let z = s.doc.object("A").unwrap().location.z;
    near(z, 0.0);
    near(s.bounds("A").unwrap().min.z, 0.0);
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "B", "location": [5, 0, 0], "color": "red" }));
    call(&mut s, "object.join", json!({ "objects": ["A", "B"] }));
    assert_eq!(s.doc.objects.len(), 1);
    near(s.bounds("A").unwrap().max.x, 6.0);
    call(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.objects.len(), 2, "undo brings both back");
    call(&mut s, "edit.redo", json!({}));
    assert_eq!(s.doc.objects.len(), 1);
}

#[test]
fn duplicate_and_mirror() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Lamp.L", "location": [2, 0, 0] }));
    let r = call(&mut s, "object.mirror", json!({ "objects": "Lamp.L", "axis": "x" }));
    assert!(r.to_string().contains("Lamp.R"), "{r}");
    near(s.matrix_world("Lamp.R").unwrap().translation.x, -2.0);
    let r = call(&mut s, "object.duplicate", json!({ "objects": "Lamp.L", "offset": [0, 3, 0], "count": 3 }));
    assert_eq!(r["objects"].as_array().unwrap().len(), 3, "{r}");
    let y: Vec<f32> = s.doc.objects.values().map(|o| o.location.y).collect();
    assert!(y.contains(&3.0) && y.contains(&6.0) && y.contains(&9.0), "{y:?}");
}

#[test]
fn put_things_on_things() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Table", "size": [2, 1, 0.1], "location": [3, 1, 0.75] }));
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.1, 0.1, 0.12] }));
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table", "at": [0.5, -0.2] }));
    let b = s.bounds("Cup").unwrap();
    near(b.min.z, 0.8);
    near(b.center().x, 3.5);
    near(b.center().y, 0.8);
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table", "side": "left", "gap": 0.1 }));
    near(s.bounds("Cup").unwrap().max.x, 1.9);
    // pegs that stand out of the table top do not lift the cup; the box is there when it is asked for
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Peg", "size": [0.05, 0.05, 0.05], "location": [2.1, 0.6, 0.785] }));
    call(&mut s, "object.join", json!({ "objects": ["Table", "Peg"], "into": "Table" }));
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table" }));
    near(s.bounds("Cup").unwrap().min.z, 0.8);
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table", "surface": false }));
    near(s.bounds("Cup").unwrap().min.z, 0.81);
    // a ball rests on a bowl-shaped surface, not on its box
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Hill", "size": 4, "location": [10, 0, 0], "params": { "segments": 64, "rings": 32 } }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 0.2 }));
    call(&mut s, "place.on", json!({ "objects": "Box", "target": "Hill", "at": [1.2, 0], "surface": true }));
    let b = s.bounds("Box").unwrap();
    near(b.center().x, 11.2);
    let top_corner = (4.0f32 - 1.1 * 1.1).sqrt();
    assert!((b.min.z - top_corner).abs() < 0.03, "{} should be about {top_corner}", b.min.z);
}

#[test]
fn drop_and_overlaps() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Ground", "size": 20 }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Crate", "size": 1, "location": [0, 0, 0.2] }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 0.5, "location": [0, 0, 5] }));
    let r = call(&mut s, "place.overlaps", json!({}));
    assert_eq!(r["overlaps"].as_array().unwrap().len(), 1, "crate sticks in the ground: {r}");
    call(&mut s, "place.drop", json!({ "objects": ["Crate", "Ball"] }));
    near(s.bounds("Crate").unwrap().min.z, 0.0);
    near(s.bounds("Ball").unwrap().min.z, 1.0);
    let r = call(&mut s, "place.overlaps", json!({}));
    assert_eq!(r["overlaps"], json!([]), "touching is not overlapping");
    call(&mut s, "object.transform", json!({ "objects": "Ball", "location": [0, 0, 0.5] }));
    let r = call(&mut s, "place.overlaps", json!({}));
    assert!(r["overlaps"][0]["how"].as_str().unwrap().contains("inside"), "{r}");
    // nothing below: lands on z = 0 and says so
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Far", "size": 1, "location": [50, 0, 9] }));
    let r = s.call("place.drop", json!({ "objects": "Far" })).unwrap();
    assert!(!r.warnings.is_empty());
    near(s.bounds("Far").unwrap().min.z, 0.0);
}

#[test]
fn rows_rings_and_measures() {
    let mut s = empty();
    for (i, w) in [1.0, 2.0, 0.5].iter().enumerate() {
        call(&mut s, "object.add", json!({ "type": "cube", "name": format!("C{i}"), "size": [w, 1, 1], "location": [i as f32 * 7.0, 0, i] }));
    }
    call(&mut s, "place.distribute", json!({ "objects": "C*", "axis": "x", "gap": 0.25 }));
    call(&mut s, "place.align", json!({ "objects": "C*", "axis": "z", "edge": "min", "to": [0, 0, 0] }));
    let (a, b, c) = (s.bounds("C0").unwrap(), s.bounds("C1").unwrap(), s.bounds("C2").unwrap());
    near(b.min.x - a.max.x, 0.25);
    near(c.min.x - b.max.x, 0.25);
    assert!([a, b, c].iter().all(|b| b.min.z.abs() < 1e-4));
    let m = call(&mut s, "place.measure", json!({ "a": "C0", "b": "C1" }));
    near(m["gap"][0].as_f64().unwrap() as f32, 0.25);
    near(m["surface_distance"].as_f64().unwrap() as f32, 0.25);

    call(&mut s, "object.add", json!({ "type": "cone", "name": "Chair", "location": [0, 0, 0.5] }));
    let r = call(&mut s, "place.ring", json!({ "objects": "Chair", "radius": 3, "count": 6, "face": "in" }));
    assert_eq!(r["objects"].as_array().unwrap().len(), 6);
    let names: Vec<String> = s.doc.objects.keys().filter(|n| n.starts_with("Chair")).cloned().collect();
    assert_eq!(names.len(), 6);
    for n in &names {
        let m = s.matrix_world(n).unwrap();
        let p: Vec3 = m.translation.into();
        near(p.truncate().length(), 3.0);
        let front = Vec3::from(m.transform_vector3a(Vec3A::NEG_Y));
        assert!(front.dot(-p.with_z(0.0).normalize()) > 0.999, "{n} faces the middle");
    }
    assert_eq!(s.doc.meshes.len(), 4, "copies share one mesh");
    let r = call(&mut s, "place.grid", json!({ "objects": "C0", "count": [4, 3], "spacing": 2, "center": [100, 0, 0] }));
    assert_eq!(r["objects"].as_array().unwrap().len(), 12);
    let hit = call(&mut s, "place.raycast", json!({ "from": [99, 2, 10] }));
    assert_eq!(hit["hit"], json!(true), "{hit}");
}

#[test]
fn look_at_turns_the_right_side() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "monkey", "name": "Head", "location": [1, 1, 0] }));
    call(&mut s, "camera.add", json!({ "location": [0, -8, 3], "target": "Head" }));
    call(&mut s, "place.look_at", json!({ "objects": "Head", "target": "Camera" }));
    let m = s.matrix_world("Head").unwrap();
    let front = Vec3::from(m.transform_vector3a(Vec3A::NEG_Y)).normalize();
    let want = (vec3(0.0, -8.0, 0.0) - vec3(1.0, 1.0, 0.0)).normalize();
    assert!(front.dot(want) > 0.999, "{front} {want}");
    let c = s.matrix_world("Camera").unwrap();
    let f = Vec3::from(c.transform_vector3a(Vec3A::NEG_Z));
    let head = s.bounds("Head").unwrap().center();
    assert!(f.dot((head - Vec3::from(c.translation)).normalize()) > 0.99);
}

#[test]
fn collections_hold_hide_and_repeat() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cone", "name": "Top", "location": [0, 0, 2], "collection": "Tree" }));
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Trunk", "collection": "Tree" }));
    assert_eq!(s.doc.collection("Tree").unwrap().objects.len(), 2);
    let before = s.eval().instances.len();
    call(&mut s, "collection.instance", json!({ "source": "Tree", "location": [5, 0, 0], "collection": "Forest" }));
    assert_eq!(s.eval().instances.len(), before + 2, "one copy of both objects");
    call(&mut s, "collection.hide", json!({ "collection": "Tree" }));
    assert_eq!(s.eval().instances.len(), 2, "copies stay when the original is hidden");
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Rock" }));
    call(&mut s, "collection.link", json!({ "objects": "Rock", "collection": "Forest" }));
    call(&mut s, "collection.remove", json!({ "collection": "Forest", "objects": true }));
    assert!(!s.doc.objects.contains_key("Rock") && s.doc.objects.contains_key("Top"));
}

/// Project the vertices like the renderer does: -1..1 is the picture.
fn seen(s: &mut Session, objects: &[&str]) -> (Vec2, Vec2) {
    let e = s.eval();
    let c = e.camera.as_ref().unwrap();
    let (w, h) = s.doc.scene.render.size();
    let half = c.camera.half_extent(w, h);
    let inv = c.transform.inverse();
    let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for n in objects {
        let o = &e.objects[*n];
        for p in o.render_mesh.as_ref().unwrap().positions.iter() {
            let q = inv.transform_point3(o.matrix_world.transform_point3(*p));
            assert!(q.z < -c.camera.clip_start, "in front of the camera");
            let k = if c.camera.kind == CameraKind::Ortho { q.truncate() / half } else { q.truncate() / -q.z / half };
            (lo, hi) = (lo.min(k), hi.max(k));
        }
    }
    (lo, hi)
}

#[test]
fn camera_frame_fits_exactly() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Tower", "size": [1, 1, 6], "location": [3, 2, 3], "rotation": [20, 10, 0] }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 1.5, "location": [5, -1, 0.75] }));
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Ground", "size": 200 }));
    for ty in ["PERSP", "ORTHO"] {
        call(&mut s, "camera.add", json!({ "type": ty }));
        for d in [json!("front"), json!("top"), json!("three_quarter"), json!("low"), json!([1, 0.3, 0.2])] {
            for size in [[1920, 1080], [1080, 1920]] {
                call(&mut s, "scene.set", json!({ "width": size[0], "height": size[1] }));
                let r = s.call("camera.frame", json!({ "direction": d, "margin": 0.1 })).unwrap();
                assert!(r.warnings.iter().any(|w| w.contains("Ground")), "{:?}", r.warnings);
                let (lo, hi) = seen(&mut s, &["Tower", "Ball"]);
                let most = hi.max(-lo).max_element();
                assert!((most - 0.9).abs() < 0.01, "{ty} {d} {size:?}: fills to {most}, {lo} {hi}");
                assert!((lo + hi).abs().max_element() < 0.02, "{ty} {d} {size:?}: centred, {lo} {hi}");
            }
        }
    }
    call(&mut s, "camera.frame", json!({ "objects": "Ball", "direction": "front", "offset": [-0.4, 0] }));
    let (lo, hi) = seen(&mut s, &["Ball"]);
    near((lo.x + hi.x) * 0.5, -0.4);
}

#[test]
fn camera_cuts() {
    let mut s = Session::new();
    call(&mut s, "camera.add", json!({ "name": "Close", "location": [0, -3, 1], "target": "Cube", "active": false }));
    assert_eq!(s.doc.scene.camera.as_deref(), Some("Camera"));
    call(&mut s, "camera.active", json!({ "camera": "Close", "frame": 48 }));
    assert_eq!((s.doc.scene.camera_at(47.0), s.doc.scene.camera_at(48.0)), (Some("Camera"), Some("Close")));
    let e = err(&mut s, "camera.active", json!({ "camera": "Cube" }));
    assert!(e.contains("Close"), "{e}");
    call(&mut s, "camera.focus", json!({ "camera": "Close", "target": "Cube", "fstop": 1.4 }));
    let ObjectData::Camera(c) = &s.doc.object("Close").unwrap().data else { panic!() };
    assert_eq!(s.doc.camera(c).unwrap().dof.focus_object.as_deref(), Some("Cube"));
}

#[test]
fn lights_know_how_bright_to_be() {
    let mut s = Session::new();
    let near_light = call(&mut s, "light.add", json!({ "type": "area", "location": [0, -2, 2], "target": "Cube", "size": 1 }));
    let far_light = call(&mut s, "light.add", json!({ "type": "area", "location": [0, -20, 20], "target": "Cube", "size": 1 }));
    let (a, b) = (near_light["energy"].as_f64().unwrap(), far_light["energy"].as_f64().unwrap());
    assert!((b / a - 100.0).abs() < 8.0, "ten times farther needs 100 times the power: {a} {b}");
    for r in ["three_point", "studio", "product", "portrait", "dramatic", "rim", "day", "sunset", "night", "overcast", "anime_day", "anime_sunset", "anime_night"] {
        call(&mut s, "light.rig", json!({ "preset": r }));
        assert!(s.doc.objects.values().filter(|o| matches!(o.data, ObjectData::Light(_))).count() <= 3, "{r} replaces the lights before it");
        assert!(s.doc.broken_refs().is_empty());
    }
    call(&mut s, "world.set", json!({ "gradient": ["#ffd0a0", "#204080"], "fog": { "start": 2, "depth": 30 } }));
    let w = s.doc.world(s.doc.scene.world.as_ref().unwrap()).unwrap();
    assert!(w.use_mist && w.node_tree.find("ShaderNodeValToRGB").is_some());
    let e = err(&mut s, "world.set", json!({ "color": "red", "sky": true }));
    assert!(e.contains("one of"), "{e}");
}

#[test]
fn smooth_cylinder_keeps_flat_ends() {
    let mut s = empty();
    for (name, smooth) in [("A", json!(null)), ("B", json!(true)), ("C", json!(false))] {
        call(&mut s, "object.add", json!({"type": "cylinder", "name": name, "size": [1.5, 1.5, 0.05], "smooth": smooth}));
        let m = s.doc.mesh(name).unwrap();
        let round = (0..m.face_count()).filter(|f| m.is_smooth(*f)).count();
        assert_eq!((name, m.face_count(), round), (name, 66, if name == "C" { 0 } else { 64 }));
    }
    call(&mut s, "object.add", json!({"type": "cylinder", "name": "Hex", "params": {"vertices": 6}}));
    assert_eq!(s.doc.mesh("Hex").unwrap().face_count(), 8);
    call(&mut s, "object.add", json!({"type": "cube", "name": "Box", "smooth": true}));
    assert!(s.doc.mesh("Box").unwrap().edge_sharp.iter().all(|e| *e != 0), "a box keeps its corners");
}
#[test]
fn collection_copies_have_a_size() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Body", "size": [2, 2, 3], "location": [0, 0, 1.5], "collection": "House" }));
    call(&mut s, "collection.instance", json!({ "source": "House", "name": "A", "location": [10, 0, 0], "hide_source": true }));
    let b = s.bounds("A").unwrap();
    near(b.min.x, 9.0);
    near(b.max.z, 3.0);
    let (b, names, _) = s.subject(None).unwrap();
    assert_eq!(names, ["A"]);
    near(b.max.x, 11.0);
    // a ball lands on the roof
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 1 }));
    call(&mut s, "place.on", json!({ "objects": "Ball", "target": "A" }));
    near(s.bounds("Ball").unwrap().min.z, 3.0);
}
#[test]
fn children_do_not_count_as_the_place() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Table", "size": [2, 1, 0.7], "location": [5, 0, 0.35] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Lamp", "size": [0.2, 0.2, 2], "location": [5, 0, 1.7], "parent": "Table" }));
    // made at the origin, but hanging on the table already
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Cup", "size": 0.1, "location": [0, 0, 0], "parent": "Table" }));
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table" }));
    let b = s.bounds("Cup").unwrap();
    near(b.min.z, 0.7);
    near(b.center().x, 5.0);
}
#[test]
fn a_ring_keeps_the_lean() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Leaf", "size": [0.1, 1, 0.02], "rotation": [-60, 0, 0] }));
    call(&mut s, "place.ring", json!({ "objects": "Leaf", "count": 4, "radius": 1, "face": "out" }));
    for n in ["Leaf", "Leaf.001", "Leaf.002", "Leaf.003"] {
        assert!(s.bounds(n).unwrap().size().z > 0.8, "{n}");
    }
}
#[test]
fn the_camera_stays_above_the_ground() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Sea", "size": 400 }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Rock", "size": [40, 26, 14] }));
    let r = s.call("camera.frame", json!({ "objects": "Rock", "direction": "low" })).unwrap();
    assert!(r.result["location"][2].as_f64().unwrap() > 0.0 && r.warnings.iter().any(|w| w.contains("Sea")), "{r:?}");
    // somebody who wants to look from below may
    let r = s.call("camera.frame", json!({ "objects": "Rock", "direction": "bottom" })).unwrap();
    assert!(r.result["location"][2].as_f64().unwrap() < 0.0);
}
#[test]
fn pyramids_and_roofs_stand_straight() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "pyramid", "name": "P", "size": [6, 5, 2] }));
    let m = s.doc.mesh_of("P").unwrap();
    assert_eq!(m.positions.iter().filter(|p| (p.x.abs() - 3.0).abs() < 1e-3 && (p.y.abs() - 2.5).abs() < 1e-3 && (p.z + 1.0).abs() < 1e-3).count(), 4);
    call(&mut s, "object.add", json!({ "type": "prism", "name": "Roof", "size": [5, 8, 2] }));
    let m = s.doc.mesh_of("Roof").unwrap();
    // two ridge ends in the middle, at the top
    assert_eq!(m.positions.iter().filter(|p| p.x.abs() < 1e-3 && (p.y.abs() - 4.0).abs() < 1e-3 && (p.z - 1.0).abs() < 1e-3).count(), 2);
    assert!(err(&mut s, "object.add", json!({ "type": "cubus" })).contains("prism"));
}

/// What has keys of its own stays where it is when it gets a parent, now and at every other frame, and then goes along with the parent.
#[test]
fn an_animated_object_keeps_its_place_and_its_keys_under_a_parent() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Cart", "location": [2, 1, 0], "rotation": [0, 0, 30], "scale": 2 }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box" }));
    call(&mut s, "anim.keys", json!({ "object": "Box", "path": "location.x", "keys": [[1, 0], [21, 4]], "interpolation": "linear" }));
    call(&mut s, "anim.keys", json!({ "object": "Box", "path": "rotation", "keys": [[1, 0, 0, 0], [21, 0, 0, 90]], "interpolation": "linear" }));
    call(&mut s, "character.create", json!({ "name": "Mira", "location": [0, -2, 0] }));
    call(&mut s, "act.walk", json!({ "character": "Mira", "to": [2, -2], "frame_start": 1 }));
    let at = |s: &mut Session, f: f32| { call(s, "scene.set", json!({ "frame": f })); ["Box", "Mira"].map(|n| s.matrix_world(n).unwrap()) };
    let before = [1.0, 11.0, 21.0].map(|f| at(&mut s, f));
    at(&mut s, 11.0);
    call(&mut s, "object.parent", json!({ "objects": ["Box", "Mira"], "parent": "Cart" }));
    for (f, was) in [1.0, 11.0, 21.0].into_iter().zip(before) {
        for (a, b) in at(&mut s, f).iter().zip(&was) { assert!(a.abs_diff_eq(*b, 1e-3), "frame {f}: {a} was {b}") }
    }
    call(&mut s, "object.transform", json!({ "objects": "Cart", "move": [0, 0, 1] }));
    for (a, b) in at(&mut s, 21.0).iter().zip(&before[2]) { assert!((a.translation - b.translation - Vec3A::Z).length() < 1e-3, "{a} was {b}") }
}
