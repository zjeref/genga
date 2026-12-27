//! Modifiers, booleans, curves and text through the operators, with the real evaluator.
use genga_core::*;
use genga_ops::{Session, json};
use std::sync::Arc;

fn empty() -> Session {
    Session::with(Doc::empty())
}
fn ok(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn warned(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).warnings.join("; ")
}
fn fails(s: &mut Session, op: &str, p: Value) -> String {
    let before = s.doc.clone();
    let e = s.call(op, p).unwrap_err().to_string();
    assert_eq!(before.objects, s.doc.objects);
    e
}
fn shape(s: &mut Session, n: &str) -> Arc<Mesh> {
    s.eval().objects[n].mesh.clone().unwrap()
}
fn volume(m: &Mesh) -> f32 {
    let (t, _) = m.triangulate();
    t.iter().map(|t| { let q = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]); q[0].dot(q[1].cross(q[2])) / 6.0 }).sum()
}
fn size(s: &mut Session, n: &str) -> Vec3 {
    s.bounds(n).unwrap().size()
}
fn near(a: f32, b: f32, tol: f32) {
    assert!((a - b).abs() <= tol, "{a}, expected {b}");
}

#[test]
fn settings_are_checked_and_angles_are_degrees() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    let r = ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "bevel", "settings": {"width": 0.1, "segments": 3.0, "limit_method": "angle", "angle_limit": 45}}));
    assert_eq!(r["added"][0]["modifier"], "Bevel");
    assert_eq!(r["settings"], json!({"segments": 3, "angle_limit": 45.0}));
    let ModifierKind::Bevel { angle_limit, segments, .. } = s.doc.object("Box").unwrap().modifiers[0].kind.clone() else { panic!() };
    near(angle_limit, 45f32.to_radians(), 1e-6);
    assert_eq!(segments, 3);
    assert_eq!(ok(&mut s, "modifier.info", json!({"object": "Box"}))["modifiers"][0]["settings"]["angle_limit"], 45.0);

    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "BEVEL", "settings": {"witdh": 1}}));
    assert!(e.contains("width"), "{e}");
    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "BEVL"}));
    assert!(e.contains("BEVEL"), "{e}");
    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "BOOLEAN", "settings": {"operation": "weld"}}));
    assert!(e.contains("operation") && e.contains("UNION"), "{e}");
    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "BOOLEAN", "settings": {"object": "Bx"}}));
    assert!(e.contains("Bx"), "{e}");
    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "MASK", "settings": {"vertex_group": "Arm"}}));
    assert!(e.contains("Arm"), "{e}");
    assert!(warned(&mut s, "modifier.add", json!({"objects": "Box", "type": "SHRINKWRAP"})).contains("target"));
    ok(&mut s, "object.add", json!({"type": "empty", "name": "Spot"}));
    let e = fails(&mut s, "modifier.add", json!({"objects": "Spot", "type": "BEVEL"}));
    assert!(e.contains("geometry"), "{e}");
    let e = fails(&mut s, "modifier.add", json!({"objects": "Box", "type": "CURVE", "settings": {"object": "Spot"}}));
    assert!(e.contains("a curve"), "{e}");
}

#[test]
fn friendly_values() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "mirror", "settings": {"use_axis": "XZ"}}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "twist", "settings": {"angle": 90, "deform_axis": "z"}}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "displace", "settings": {"texture": {"noise_scale": 0.5}, "strength": 0.1}}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "displace", "settings": {"texture": "voronoi"}}));
    let m = &s.doc.object("Box").unwrap().modifiers;
    assert!(matches!(m[0].kind, ModifierKind::Mirror { use_axis: [true, false, true], .. }));
    assert!(matches!(m[1].kind, ModifierKind::SimpleDeform { deform_method: DeformMethod::Twist, deform_axis: Axis::Z, .. }));
    assert!(matches!(&m[2].kind, ModifierKind::Displace { texture, .. } if texture.noise_scale == 0.5 && texture.kind == TextureKind::Clouds));
    assert!(matches!(&m[3].kind, ModifierKind::Displace { texture, .. } if texture.kind == TextureKind::Voronoi));
    assert_eq!(m[3].name, "Displace.001");
    // every type says what it does, what it can be set to, and accepts its own settings back
    let all = ok(&mut s, "modifier.types", json!({}));
    ok(&mut s, "object.add", json!({"type": "plane", "name": "Sheet"}));
    for (t, _) in ModifierKind::types() {
        assert!(all[t].as_str().unwrap().len() > 10, "{t}");
        let one = ok(&mut s, "modifier.types", json!({"type": t}));
        let r = ok(&mut s, "modifier.add", json!({"objects": "Sheet", "type": t, "settings": one["settings"]}));
        assert!(r["settings"].is_null(), "{t}: {r}");
    }
    let one = ok(&mut s, "modifier.types", json!({"type": "displace"}));
    assert_eq!(one["choices"]["direction"][0], "NORMAL");
    assert_eq!(one["choices"]["texture.type"].as_array().unwrap().len(), 8);
}

#[test]
fn order_and_apply() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "SUBSURF", "settings": {"levels": 2}}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "ARRAY", "settings": {"count": 3}}));
    let r = ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "TRIANGULATE", "index": 0}));
    assert_eq!(r["added"][0]["faces"], 3 * 12 * 3 * 4);
    assert_eq!(ok(&mut s, "modifier.move", json!({"object": "Box", "modifier": "Triangulate", "to": "last"}))["modifiers"], json!(["Subdivision", "Array", "Triangulate"]));
    assert_eq!(shape(&mut s, "Box").face_count(), 3 * 96 * 2);
    // applying the second takes the first along and leaves the look as it is
    let before = shape(&mut s, "Box");
    let w = warned(&mut s, "modifier.apply", json!({"objects": "Box", "modifier": "ARRAY"}));
    assert!(w.contains("Subdivision"), "{w}");
    assert_eq!(s.doc.mesh_of("Box").unwrap().face_count(), 3 * 96);
    assert_eq!(s.doc.object("Box").unwrap().modifiers.len(), 1);
    assert_eq!(shape(&mut s, "Box").positions, before.positions);
    ok(&mut s, "modifier.set", json!({"object": "Box", "modifier": 0, "show_viewport": false}));
    assert_eq!(shape(&mut s, "Box").face_count(), 3 * 96);
    assert!(fails(&mut s, "modifier.remove", json!({"objects": "Box", "modifier": "Array"})).contains("Triangulate"));
    ok(&mut s, "modifier.remove", json!({"objects": "Box"}));
    assert!(fails(&mut s, "modifier.apply", json!({"objects": "Box"})).contains("no modifiers"));
    s.undo();
    assert_eq!(s.doc.object("Box").unwrap().modifiers.len(), 1);
}

#[test]
fn other_objects_take_part() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Knife", "location": [1, 1, 1], "scale": 1.0}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "BOOLEAN", "settings": {"object": "Knife"}}));
    near(volume(&shape(&mut s, "Box")), 7.0, 1e-4);
    ok(&mut s, "object.transform", json!({"objects": "Knife", "location": [1, 1, 0]}));
    near(volume(&shape(&mut s, "Box")), 6.0, 1e-4);
    ok(&mut s, "modifier.apply", json!({"objects": "Box"}));
    ok(&mut s, "object.delete", json!({"objects": "Knife"}));
    near(volume(s.doc.mesh_of("Box").unwrap()), 6.0, 1e-4);
    // bending along a curve that is made from an operator
    ok(&mut s, "curve.add", json!({"name": "Way", "shape": "arc", "params": {"radius": 2, "angle": 180}}));
    ok(&mut s, "object.add", json!({"type": "grid", "name": "Road", "params": {"x_subdivisions": 40, "y_subdivisions": 2, "size": 1}}));
    ok(&mut s, "modifier.add", json!({"objects": "Road", "type": "ARRAY", "settings": {"fit_type": "FIT_CURVE", "curve": "Way", "use_merge_vertices": true}}));
    ok(&mut s, "modifier.add", json!({"objects": "Road", "type": "CURVE", "settings": {"object": "Way"}}));
    let b = size(&mut s, "Road");
    assert!(b.x > 4.0 && b.y > 2.0, "{b}");
}

#[test]
fn shape_keys_are_baked_one_by_one() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    let m = s.doc.mesh_of_mut("Box").unwrap();
    m.primitive = None;
    let up: Vec<Vec3> = m.positions.iter().map(|p| if p.z > 0.0 { *p + Vec3::Z } else { *p }).collect();
    m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "Tall".into(), positions: up.into() }];
    let o = s.doc.object_mut("Box").unwrap();
    o.shape_keys.insert("Tall".into(), 0.5);
    near(size(&mut s, "Box").z, 2.5, 1e-5);
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "SUBSURF", "settings": {"levels": 1, "subdivision_type": "SIMPLE"}}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "SOLIDIFY", "settings": {"thickness": 0.1, "offset": 1, "use_even_offset": true}}));
    let want = shape(&mut s, "Box");
    ok(&mut s, "modifier.apply", json!({"objects": "Box"}));
    let m = s.doc.mesh_of("Box").unwrap().clone();
    m.validate().unwrap();
    assert_eq!((m.shape_keys.len(), m.vert_count()), (2, want.vert_count()));
    let now = shape(&mut s, "Box");
    for (a, b) in now.positions.iter().zip(want.positions.iter()) {
        assert!(a.distance(*b) < 0.02, "{a} {b}");
    }
    // a cut that depends on the height gives other vertices for each key
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Knife", "location": [1, 1, 2.6]}));
    ok(&mut s, "modifier.add", json!({"objects": "Box", "type": "BOOLEAN", "settings": {"object": "Knife"}}));
    let e = fails(&mut s, "modifier.apply", json!({"objects": "Box"}));
    assert!(e.contains("drop_shape_keys"), "{e}");
    assert_eq!(s.doc.mesh_of("Box").unwrap().shape_keys.len(), 2);
    ok(&mut s, "modifier.apply", json!({"objects": "Box", "drop_shape_keys": true}));
    assert!(s.doc.mesh_of("Box").unwrap().shape_keys.is_empty() && s.doc.object("Box").unwrap().shape_keys.is_empty());
    assert!(fails(&mut s, "modifier.apply", json!({"objects": "Knife"})).contains("no modifiers"));
}

#[test]
fn scattered_copies_become_objects() {
    let mut s = empty();
    ok(&mut s, "object.add", json!({"type": "plane", "name": "Ground", "size": 10, "location": [0, 0, 1]}));
    ok(&mut s, "object.add", json!({"type": "cone", "name": "Tree", "size": 0.5}));
    ok(&mut s, "modifier.add", json!({"objects": "Ground", "type": "SCATTER", "settings": {"object": "Tree", "count": 30, "distance_min": 0.5, "align_to_normal": 0}}));
    let places: Vec<Vec3> = s.eval().instances.iter().filter(|i| &*i.object == "Ground").map(|i| i.transform.translation.into()).collect();
    assert_eq!(places.len(), 31, "30 trees and the ground");
    let r = ok(&mut s, "modifier.apply", json!({"objects": "Ground"}));
    assert_eq!(r["applied"][0]["copies"], 30);
    let trees: Vec<String> = s.doc.objects.keys().filter(|n| n.starts_with("Tree.")).cloned().collect();
    assert_eq!(trees.len(), 30);
    for t in &trees {
        let at: Vec3 = s.matrix_world(t).unwrap().translation.into();
        assert!(places.iter().any(|p| p.distance(at) < 1e-4), "{at}");
        assert!(at.z > 0.99);
    }
    let e = fails(&mut s, "modifier.add", json!({"objects": "Ground", "type": "SCATTER", "settings": {"collection": "Wood"}}));
    assert!(e.contains("Wood"), "{e}");
}

#[test]
fn booleans() {
    let mut s = empty();
    ok(&mut s, "material.add", json!({"name": "Brick"}));
    ok(&mut s, "material.add", json!({"name": "Frame"}));
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Wall", "size": [4, 0.2, 3], "material": "Brick"}));
    for i in 0..3 {
        ok(&mut s, "object.add", json!({"type": "cube", "name": format!("Window {i}"), "size": [0.8, 1, 1], "location": [i as f32 * 1.2 - 1.2, 0, 0], "material": "Frame"}));
    }
    let r = ok(&mut s, "mesh.boolean", json!({"object": "Wall", "with": "Window*"}));
    assert_eq!(r["removed"].as_array().unwrap().len(), 3);
    assert_eq!(s.doc.objects.len(), 1);
    let m = s.doc.mesh_of("Wall").unwrap();
    near(volume(m), 4.0 * 0.2 * 3.0 - 3.0 * 0.8 * 0.2, 1e-4);
    assert_eq!(m.materials, vec![Some("Brick".to_string()), Some("Frame".into())]);
    ok(&mut s, "object.add", json!({"type": "sphere", "name": "Ball", "location": [9, 0, 0]}));
    let w = warned(&mut s, "mesh.boolean", json!({"object": "Wall", "with": "Ball", "keep": true}));
    assert!(w.contains("does not touch"), "{w}");
    assert!(s.doc.objects.contains_key("Ball"));
    assert!(fails(&mut s, "mesh.boolean", json!({"object": "Wall", "with": "Ball", "operation": "intersect"})).contains("do not overlap"));
    assert!(fails(&mut s, "mesh.boolean", json!({"object": "Wall", "with": "Wall"})).contains("another object"));
    // letters cut out of a turned plate
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Plate", "size": [2, 1, 0.2], "rotation": [90, 0, 30], "location": [0, 5, 1]}));
    ok(&mut s, "text.add", json!({"name": "Sign", "text": "OK", "size": 0.8, "extrude": 0.2, "align": "center", "vertical": "middle", "rotation": [90, 0, 30], "location": [0, 5, 1]}));
    let before = volume(s.doc.mesh_of("Plate").unwrap());
    ok(&mut s, "mesh.boolean", json!({"object": "Plate", "with": "Sign"}));
    let after = volume(s.doc.mesh_of("Plate").unwrap());
    assert!(after < before * 0.95 && after > before * 0.6, "{before} {after}");
    // text itself can be cut
    ok(&mut s, "text.add", json!({"name": "Sign", "text": "OK", "extrude": 0.1}));
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Knife", "size": [5, 0.3, 5], "location": [0, 0.35, 0]}));
    ok(&mut s, "mesh.boolean", json!({"object": "Sign", "with": "Knife"}));
    assert!(s.doc.mesh_of("Sign").is_ok());
}

#[test]
fn curves() {
    let mut s = empty();
    let r = ok(&mut s, "curve.add", json!({"name": "Cable", "points": [[0, 0, 0], [1, 0, 0], [2, 0, 0]], "radius": 0.1, "kind": "poly"}));
    assert_eq!(r["length"], 2.0);
    let m = shape(&mut s, "Cable");
    near(volume(&m), 0.0314 * 2.0, 4e-3);
    assert!(warned(&mut s, "curve.add", json!({"points": [[0, 0], [1, 0]]})).contains("radius"));
    // an upright outline becomes an upright plate
    ok(&mut s, "curve.add", json!({"name": "Gable", "points": [[0, 2, 0], [4, 2, 0], [4, 2, 2], [2, 2, 4], [0, 2, 2]], "closed": true, "kind": "poly", "extrude": 0.1}));
    let b = s.bounds("Gable").unwrap();
    assert!(b.min.distance(vec3(0.0, 1.9, 0.0)) < 1e-4 && b.max.distance(vec3(4.0, 2.1, 4.0)) < 1e-4, "{b:?}");
    near(volume(&shape(&mut s, "Gable")), 12.0 * 0.2, 1e-3);
    ok(&mut s, "curve.add", json!({"name": "Heart", "shape": "heart", "size": 0.5, "extrude": 0.05, "bevel": 0.02, "color": "red", "location": [0, 0, 3]}));
    let b = size(&mut s, "Heart");
    near(b.x, 0.5 + 0.04, 2e-3);
    near(b.z, 0.14, 1e-3);
    assert_eq!(s.doc.materials.len(), 1);
    // points at objects, point settings, several lines
    ok(&mut s, "curve.add", json!({"name": "Rope", "points": ["Heart", {"co": [0, 0, 0], "radius": 0.5, "tilt": 90}], "radius": 0.01}));
    let i = ok(&mut s, "curve.info", json!({"object": "Rope", "samples": 3}));
    near(i["lines"][0]["length"].as_f64().unwrap() as f32, s.bounds("Heart").unwrap().center().length(), 1e-3);
    assert_eq!(i["lines"][0]["points"][1], json!({"co": [0.0, 0.0, 0.0], "radius": 0.5, "tilt": 90.0}));
    assert_eq!(i["lines"][0]["samples"].as_array().unwrap().len(), 3);
    ok(&mut s, "curve.add", json!({"name": "Rails", "points": [[[0, 0], [0, 9]], [[1, 0], [1, 9]]], "radius": 0.05}));
    let i = ok(&mut s, "curve.edit", json!({"object": "Rails", "spline": 1, "add": [[1, 10]], "remove": [0], "radius": 0.1}));
    assert_eq!((i["lines"][1]["points"].clone(), i["radius"].clone()), (json!([[1.0, 9.0, 0.0], [1.0, 10.0, 0.0]]), json!(0.1)));
    // mistakes
    assert!(fails(&mut s, "curve.add", json!({})).contains("svg"));
    assert!(fails(&mut s, "curve.add", json!({"shape": "hart"})).contains("heart"));
    assert!(fails(&mut s, "curve.add", json!({"shape": "star", "params": {"spikes": 3}})).contains("points"));
    assert!(fails(&mut s, "curve.add", json!({"points": [[0, 0, 0], [1]]})).contains("not a point"));
    assert!(fails(&mut s, "curve.add", json!({"points": [[0, 0, 0], [1, 0, 0]], "kind": "spline"})).contains("nurbs"));
    assert!(fails(&mut s, "curve.edit", json!({"object": "Rails", "remove": [7]})).contains("numbered"));
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    assert!(fails(&mut s, "curve.info", json!({"object": "Box"})).contains("Cable"));
}

#[test]
fn drawings() {
    let mut s = empty();
    ok(&mut s, "curve.add", json!({"name": "Mark", "svg": "M0 0H10V20H0Z M2 2V6H6V2Z", "extrude": 0.1, "size": 4}));
    near(size(&mut s, "Mark").y, 4.0, 1e-4);
    near(volume(&shape(&mut s, "Mark")), (10.0 * 20.0 - 16.0) * 0.04 * 0.2, 1e-3);
    let art = r##"<svg xmlns="http://www.w3.org/2000/svg"><rect width="100" height="50" fill="#ff0000"/><circle cx="30" cy="25" r="10" fill="#ffffff"/><circle cx="70" cy="25" r="10" fill="#ffffff"/><path d="M0 0L100 50" stroke="#0000ff" stroke-width="4" fill="none"/></svg>"##;
    ok(&mut s, "curve.add", json!({"name": "Flag", "svg": art, "size": 1}));
    let kids: Vec<String> = s.doc.children_of("Flag").map(String::from).collect();
    assert_eq!(kids.len(), 3, "red, white, blue: {kids:?}");
    assert_eq!(s.doc.materials.len(), 3);
    let blue = shape(&mut s, &kids[2]).bounds().size();
    near(blue.z, 0.04, 1e-3);
    ok(&mut s, "curve.add", json!({"name": "Plain", "svg": art, "color": "gold"}));
    assert_eq!(s.doc.materials.len(), 4);
    assert!(fails(&mut s, "curve.add", json!({"svg": "none.svg"})).contains("none.svg"));
    assert!(fails(&mut s, "curve.add", json!({"svg": "M0 0 K"})).contains("character 5"));
}

#[test]
fn texts() {
    let mut s = empty();
    ok(&mut s, "text.add", json!({"text": "Hello\nWorld", "size": 0.5, "extrude": 0.05, "align": "center", "upright": true, "location": [0, 0, 1], "color": "#ffcc00"}));
    let n = "Hello World";
    let b = s.bounds(n).unwrap();
    near(b.center().x, 0.0, 0.03);
    near(b.size().y, 0.1, 1e-3);
    assert!(b.max.z > 1.3 && b.min.z < 0.6, "{b:?}");
    let before = b.size().x;
    ok(&mut s, "text.set", json!({"objects": n, "text": "Hello", "size": 1, "bevel": 0.02}));
    assert!(size(&mut s, n).x > before * 1.5);
    let ObjectData::Font(d) = s.doc.object(n).unwrap().data.clone() else { panic!() };
    assert_eq!(s.doc.text(&d).unwrap().bevel_resolution, 3);
    assert!(warned(&mut s, "text.add", json!({"text": "x", "font": "No Such Font"})).contains("No Such Font"));
    assert!(fails(&mut s, "text.add", json!({"text": "x", "align": "justified"})).contains("center"));
    assert!(fails(&mut s, "text.add", json!({"text": "x", "size": 0})).contains("size"));
    ok(&mut s, "object.add", json!({"type": "cube", "name": "Box"}));
    assert!(fails(&mut s, "text.set", json!({"objects": "Box", "text": "x"})).contains("not a text"));
    assert!(ok(&mut s, "text.fonts", json!({"search": "inter"}))["fonts"].as_array().unwrap().iter().any(|f| f == "Inter"));
    assert!(fails(&mut s, "text.fonts", json!({"search": "zzzz"})).contains("zzzz"));
    // a modifier on text: applying it makes a mesh
    ok(&mut s, "modifier.add", json!({"objects": n, "type": "WELD"}));
    assert!(warned(&mut s, "modifier.apply", json!({"objects": n})).contains("mesh now"));
    s.doc.mesh_of(n).unwrap().validate().unwrap();
}
