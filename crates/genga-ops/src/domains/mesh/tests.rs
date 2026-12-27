use super::*;

/// A session with one object of this shape, called "A", selected.
fn with(shape: Value) -> Session {
    let mut s = Session::with(Doc::empty());
    let p: Primitive = serde_json::from_value(shape).unwrap();
    let m = s.doc.add_mesh("A", p.build());
    s.doc.add_object("A", Object::new(ObjectData::Mesh(m)));
    s.doc.selection.active = Some("A".into());
    s
}
fn cube() -> Session {
    with(json!({"shape": "cube"}))
}
/// Call, check the mesh, give the result.
fn go(s: &mut Session, op: &str, p: Value) -> Value {
    let r = s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    for (n, m) in &s.doc.meshes {
        m.validate().unwrap_or_else(|e| panic!("{op} {p} broke {n}: {e}"));
    }
    r.result
}
fn fails(s: &mut Session, op: &str, p: Value) -> String {
    let before = s.doc.clone();
    let e = s.call(op, p.clone()).map(|r| panic!("{op} {p} worked: {}", r.result)).unwrap_err().to_string();
    assert_eq!(before.meshes, s.doc.meshes, "{op} failed but changed something");
    e
}
fn numbers(r: &Value) -> [u64; 3] {
    ["verts", "edges", "faces"].map(|k| r[k].as_u64().unwrap())
}
fn picked(r: &Value) -> [u64; 3] {
    numbers(&r["selected"])
}
fn mesh(s: &Session) -> Arc<Mesh> {
    s.doc.mesh_of("A").unwrap().clone()
}
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3 * (1.0 + b.abs())
}
fn volume(s: &mut Session) -> f64 {
    let r = go(s, "mesh.info", json!({"object": "A"}));
    assert_eq!(r["closed"], true, "{r}");
    r["volume"].as_f64().unwrap()
}

#[test]
fn a_table_from_a_cube() {
    // what an agent does: point, pull, go on with what is selected
    let mut s = cube();
    let r = go(&mut s, "mesh.extrude", json!({"select": {"facing": "top"}, "distance": 1}));
    assert_eq!((numbers(&r), picked(&r)), ([12, 20, 10], [4, 4, 1]));
    assert!(near(volume(&mut s), 12.0));
    let r = go(&mut s, "mesh.inset", json!({"thickness": 0.5}));
    assert_eq!((numbers(&r), picked(&r)), ([16, 28, 14], [4, 4, 1]));
    go(&mut s, "mesh.extrude", json!({"distance": -0.5}));
    assert!(near(volume(&mut s), 11.5));
    let r = go(&mut s, "mesh.delete", json!({}));
    assert_eq!(r["deleted"], json!({"verts": 0, "edges": 0, "faces": 1}));
    let r = go(&mut s, "mesh.fill", json!({"select": "boundary"}));
    assert_eq!(picked(&r)[2], 1);
    assert!(near(volume(&mut s), 11.5));
    while s.undo().is_some() {}
    assert_eq!(mesh(&s).face_count(), 6);
    assert!(mesh(&s).primitive.is_some(), "undo brings the recipe back");
}
#[test]
fn lengths_are_metres_in_the_scene() {
    let mut s = cube();
    {
        let o = s.doc.object_mut("A").unwrap();
        (o.scale, o.location, o.rotation_euler) = (vec3(2.0, 0.5, 3.0), vec3(10.0, 0.0, 0.0), vec3(0.0, 0.0, std::f32::consts::FRAC_PI_2));
    }
    // 1 x 4 x 6 metres now, long side along y
    assert!(near(volume(&mut s), 24.0));
    let old = mesh(&s);
    let r = go(&mut s, "mesh.inset", json!({"select": {"facing": "top"}, "thickness": 0.25}));
    assert_eq!(picked(&r)[2], 1);
    go(&mut s, "mesh.extrude", json!({"distance": 1}));
    assert!(near(volume(&mut s), 24.0 + 0.5 * 3.5));
    let new = mesh(&s);
    for p in old.positions.iter() {
        assert!(new.positions.contains(p), "{p} was not touched and must stay exactly the same");
    }
    let r = go(&mut s, "mesh.data", json!({}));
    let top = r["verts"].as_object().unwrap().values().map(|v| v[2].as_f64().unwrap()).fold(0.0, f64::max);
    assert!(near(top, 4.0), "{r}");
    // the same in the object's own axes
    let r = go(&mut s, "mesh.select", json!({"select": {"side": "back"}, "space": "local", "domain": "verts"}));
    assert_eq!(r["domain"], "verts");
    assert!(near(r["center"][1].as_f64().unwrap(), 1.0));
}
#[test]
fn mirrored_objects_are_not_inside_out() {
    let mut s = cube();
    s.doc.object_mut("A").unwrap().scale = vec3(-1.0, 1.0, 1.0);
    go(&mut s, "mesh.extrude", json!({"select": {"facing": "right"}, "distance": 1}));
    assert!(near(volume(&mut s), 12.0));
    let m = mesh(&s);
    assert!(near(m.bounds().min.x as f64, -2.0));
    assert!(inside_out(&m).is_empty());
}
#[test]
fn every_operator_explains_itself() {
    let r = registry();
    let mut n = 0;
    for d in r.iter().filter(|d| d.name.starts_with("mesh.")) {
        n += 1;
        assert!(d.doc.len() > 30, "{}", d.name);
        assert!(d.schema["properties"].is_object(), "{}", d.name);
        for (p, v, _) in d.params() {
            assert!(v.is_object() || v == &Value::Bool(true), "{} {p}: {v}", d.name);
        }
    }
    assert!(n >= 43, "{n}");
    let mut s = cube();
    let e = fails(&mut s, "mesh.extrude", json!({"dist": 1}));
    assert!(e.contains("did you mean \"distance\""), "{e}");
}
#[test]
fn mistakes_get_answers() {
    let mut s = cube();
    s.doc.add_object("Sun", Object::new(ObjectData::Empty));
    let c = s.doc.add_curve("Path", Curve::default());
    s.doc.add_object("Path", Object::new(ObjectData::Curve(c)));
    for (op, p, want) in [
        ("mesh.extrude", json!({"distance": 1}), "nothing is selected"),
        ("mesh.extrude", json!({"select": {"facing": "top"}}), "how far?"),
        ("mesh.extrude", json!({"select": "all", "distance": 1, "offset": [0, 0, 1]}), "not both"),
        ("mesh.extrude", json!({"object": "Path", "select": "all", "distance": 1}), "object.convert"),
        ("mesh.extrude", json!({"object": "Sun", "select": "all", "distance": 1}), "\"A\""),
        ("mesh.extrude", json!({"object": "B", "select": "all", "distance": 1}), "\"A\""),
        ("mesh.inset", json!({"select": {"facing": "tpo"}, "thickness": 1}), "did you mean \"top\""),
        ("mesh.transform", json!({"select": "all"}), "\"move\""),
        ("mesh.transform", json!({"select": "all", "scale": 2, "pivot": "middle"}), "median"),
        ("mesh.transform", json!({"select": "all", "scale": 2, "shape_key": "Smile"}), "mesh.shape_key"),
        ("mesh.bisect", json!({"normal": [0, 0, 0]}), "no length"),
        ("mesh.material", json!({"material": "Red"}), "Red"),
        ("mesh.merge", json!({"distance": 1, "to": "center"}), "either"),
        ("mesh.separate", json!({"by": "loose"}), "one connected part"),
        ("mesh.separate", json!({"select": "all"}), "everything"),
        ("mesh.group", json!({"action": "delete", "name": "Arm"}), "vertex group"),
        ("mesh.shape_key", json!({"action": "value", "name": "Smile", "value": 1}), "shape key"),
        ("mesh.uv_unwrap", json!({"method": "camera"}), "camera"),
        ("mesh.uv_unwrap", json!({"method": "cyl"}), "cylinder"),
        ("mesh.sculpt", json!({"brush": "drow", "points": [[0, 0, 1]], "radius": 1}), "did you mean \"draw\""),
        ("mesh.sculpt", json!({"brush": "grab", "points": [[0, 0, 1]], "radius": 1}), "at least two"),
        ("mesh.create", json!({"vertices": [[0, 0, 0], [1, 0, 0], [0, 1, 0]], "faces": [[0, 1, 5]]}), "vertex 5"),
        ("mesh.create", json!({"vertices": [[0, 0, 0], [1, 0, 0], [0, 1, 0]], "faces": [[0, 1, 2, 0]]}), "closes by itself"),
        ("mesh.data", json!({"select": {"faces": [99]}}), "0 to 5"),
        ("mesh.subdivide", json!({"cuts": 100000}), "most is 1000"),
        ("mesh.loop_cut", json!({"edge": 40}), "0 to 11"),
    ] {
        let e = fails(&mut s, op, p.clone());
        assert!(e.contains(want), "{op} {p}: {e}");
    }
}
#[test]
fn info_says_what_is_there() {
    let mut s = cube();
    let r = go(&mut s, "mesh.info", json!({"detail": true}));
    assert_eq!((numbers(&r), r["quads"].as_u64(), r["closed"].as_bool(), r["parts"].as_u64()), ([8, 12, 6], Some(6), Some(true), Some(1)));
    assert_eq!((r["volume"].as_f64(), r["area"].as_f64(), &r["size"]), (Some(8.0), Some(24.0), &json!([2.0, 2.0, 2.0])));
    assert_eq!(r["facing"], json!({"top": 1, "bottom": 1, "front": 1, "back": 1, "left": 1, "right": 1}));
    assert_eq!(r["primitive"]["shape"], "cube");
    assert_eq!(r["uv"]["islands"], 1);
    assert_eq!(r["problems"], json!([]));
    go(&mut s, "mesh.delete", json!({"select": {"facing": "top"}}));
    let r = go(&mut s, "mesh.info", json!({}));
    assert_eq!((r["closed"].as_bool(), r["volume"].as_f64()), (Some(false), Some(0.0)));
    assert!(r["problems"][0].as_str().unwrap().contains("open border"), "{r}");
    assert_eq!(s.history().0.len(), 1, "looking is no undo step");
}
#[test]
fn selecting() {
    let mut s = cube();
    let r = go(&mut s, "mesh.select", json!({"select": {"facing": "top"}}));
    assert_eq!((picked(&r), &r["center"]), ([4, 4, 1], &json!([0.0, 0.0, 1.0])));
    assert!(mesh(&s).primitive.is_some(), "selecting does not change the shape");
    let r = go(&mut s, "mesh.select", json!({"select": {"facing": "front"}, "mode": "add"}));
    assert_eq!(picked(&r), [6, 7, 2]);
    let r = go(&mut s, "mesh.select", json!({"select": {"facing": "top"}, "mode": "toggle"}));
    assert_eq!(picked(&r)[2], 1);
    let r = go(&mut s, "mesh.select", json!({"select": "all", "mode": "intersect"}));
    assert_eq!(picked(&r)[2], 1);
    let r = go(&mut s, "mesh.select", json!({"select": {"sharp": 80}}));
    assert_eq!((r["domain"].as_str(), picked(&r)[1]), (Some("edges"), 12));
    let r = go(&mut s, "mesh.select", json!({"select": "none"}));
    assert_eq!(picked(&r), [0, 0, 0]);
}
#[test]
fn making_and_reading() {
    let mut s = Session::with(Doc::empty());
    s.doc.add_material("Red", Material::default());
    let r = go(&mut s, "mesh.create", json!({"name": "Roof", "vertices": [[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0.5,0.5,1]], "faces": [[3,2,1,0],[0,1,4],[1,2,4],[2,3,4],[3,0,4]], "material": "Red", "location": [0, 0, 2]}));
    assert_eq!((numbers(&r), &r["closed"], &r["problems"]), ([5, 8, 5], &json!(true), &json!([])));
    let r = go(&mut s, "mesh.data", json!({"select": {"side": "top"}}));
    assert_eq!(r["verts"], json!({"4": [0.5, 0.5, 3.0]}));
    let r = go(&mut s, "mesh.data", json!({"limit": 2, "detail": true}));
    assert_eq!((r["verts"].as_object().unwrap().len(), r["faces"].as_object().unwrap().len()), (2, 2));
    let r = go(&mut s, "mesh.create", json!({"name": "Roof", "vertices": [[0,0,0],[1,0,0]], "edges": [[0,1]]}));
    assert_eq!((r["object"].as_str(), r["edges"].as_u64()), (Some("Roof.001"), Some(1)));
}
#[test]
fn cutting() {
    let mut s = cube();
    let r = go(&mut s, "mesh.loop_cut", json!({"select": {"nearest": [1, 1, 0]}, "cuts": 3}));
    let up = go(&mut s, "mesh.slide", json!({"distance": 0.1, "towards": "top"}));
    assert!(near(up["average_move"][2].as_f64().unwrap(), 0.1) && picked(&up) == picked(&r), "{up}");
    go(&mut s, "mesh.slide", json!({"distance": -0.1, "towards": "top"}));
    assert_eq!((numbers(&r), picked(&r)), ([20, 36, 18], [12, 12, 0]));
    let r = go(&mut s, "mesh.dissolve", json!({"angle": 1}));
    assert_eq!(numbers(&r), [8, 12, 6]);
    let r = go(&mut s, "mesh.subdivide", json!({"cuts": 2}));
    assert_eq!(numbers(&r), [56, 108, 54]);
    let r = go(&mut s, "mesh.bisect", json!({"point": [0, 0, 0.2], "normal": "top", "clear": "above", "fill": true}));
    assert_eq!(picked(&r)[2], 1);
    assert!(near(volume(&mut s), 4.8));
    let r = s.call("mesh.bisect", json!({"point": [0, 0, 5], "normal": "z"})).unwrap();
    assert!(r.warnings[0].contains("does not cut"), "{r:?}");
    let mut s = cube();
    let r = go(&mut s, "mesh.knife", json!({"points": [[-2, 0, 3], [2, 0.5, 3]], "direction": "down"}));
    assert_eq!((numbers(&r), picked(&r)[1]), ([10, 15, 7], 1));
    let r = go(&mut s, "mesh.triangulate", json!({"select": "all"}));
    assert_eq!(numbers(&r)[2], 16);
    let r = go(&mut s, "mesh.quads", json!({"select": "all"}));
    assert_eq!((numbers(&r)[2], r["triangles_left"].as_u64()), (9, Some(2)), "five corners leave a triangle over");
    let r = go(&mut s, "mesh.poke", json!({"select": {"facing": "bottom"}, "offset": 0.5}));
    assert_eq!(picked(&r)[2] % 4, 0);
}
#[test]
fn tunnels_lathes_and_copies() {
    let mut s = cube();
    for side in ["left", "right"] {
        go(&mut s, "mesh.inset", json!({"select": {"facing": side}, "thickness": 0.5}));
        go(&mut s, "mesh.group", json!({"name": "ends", "select": "selected"}));
    }
    go(&mut s, "mesh.bridge", json!({"select": {"and": [{"group": "ends"}, {"or": [{"facing": "left"}, {"facing": "right"}]}]}, "segments": 2}));
    assert!(near(volume(&mut s), 6.0));
    // a vase from a line
    let mut s = Session::with(Doc::empty());
    go(&mut s, "mesh.create", json!({"name": "A", "vertices": [[0,0,0],[1,0,0],[1,0,1]], "edges": [[0,1],[1,2]]}));
    let r = go(&mut s, "mesh.spin", json!({"select": "all"}));
    assert_eq!((numbers(&r), picked(&r)[2]), ([65, 128, 64], 64));
    let r = go(&mut s, "mesh.fill", json!({"select": "boundary", "method": "polygon"}));
    assert_eq!(numbers(&r)[2], 65);
    assert!((volume(&mut s) - std::f64::consts::PI).abs() < 0.03);
    let mut s = cube();
    let r = go(&mut s, "mesh.duplicate", json!({"select": "all", "move": [3, 0, 0], "count": 4}));
    assert_eq!((numbers(&r), picked(&r)[2]), ([40, 60, 30], 24));
    assert!(near(mesh(&s).bounds().max.x as f64, 13.0));
    let r = go(&mut s, "mesh.separate", json!({"by": "loose"}));
    assert_eq!(r["new_objects"], json!(["A.001", "A.002", "A.003", "A.004"]));
    assert_eq!(s.doc.objects.len(), 5);
    let r = go(&mut s, "mesh.spin", json!({"object": "A", "select": {"facing": "top"}, "copies": true, "steps": 3, "angle": 270, "center": [5, 0, 0]}));
    assert_eq!(numbers(&r)[2], 9);
    // a ring from one face of a box
    let mut s = cube();
    let r = go(&mut s, "mesh.spin", json!({"select": {"facing": "top"}, "axis": "x", "center": [0, 3, 1], "steps": 16}));
    assert_eq!((numbers(&r), picked(&r)[2]), ([4 + 64, 8 + 128, 5 + 64], 64));
}
#[test]
fn halves_and_doubles() {
    let mut s = with(json!({"shape": "monkey"}));
    let old = volume(&mut s);
    go(&mut s, "mesh.transform", json!({"select": {"side": "right"}, "move": [0.3, 0, 0], "proportional": {"radius": 0.5}}));
    assert!(volume(&mut s) > old);
    go(&mut s, "mesh.symmetrize", json!({"axis": "x"}));
    assert!((volume(&mut s) - old).abs() < 0.01 * old);
    let b = mesh(&s).bounds();
    assert!((b.min.x + b.max.x).abs() < 1e-5);
    let mut s = cube();
    let r = go(&mut s, "mesh.split", json!({"select": {"facing": "top"}}));
    assert_eq!((numbers(&r), r["new_verts"].as_u64()), ([12, 16, 6], Some(4)));
    let r = go(&mut s, "mesh.merge", json!({}));
    assert_eq!((numbers(&r), r["merged"].as_u64()), ([8, 12, 6], Some(4)));
    let r = go(&mut s, "mesh.merge", json!({"select": {"verts": [3, 1]}, "to": "first"}));
    assert_eq!(numbers(&r)[0], 7);
    let r = go(&mut s, "mesh.merge", json!({"select": {"facing": "top"}, "to": [0, 0, 4]}));
    assert!(numbers(&r)[0] < 7 && near(mesh(&s).bounds().max.z as f64, 4.0));
    let mut s = cube();
    let mut m = (*mesh(&s)).clone();
    m = flip(&m, &[2]);
    m = concat_loose(m);
    *s.doc.mesh_of_mut("A").unwrap() = m;
    go(&mut s, "mesh.split", json!({"select": {"facing": "right"}}));
    let r = go(&mut s, "mesh.cleanup", json!({}));
    assert_eq!((numbers(&r), &r["problems_left"]), ([8, 12, 6], &json!([])));
    assert_eq!((r["fixed"]["merged_verts"].as_u64(), r["fixed"]["loose_verts"].as_u64(), r["fixed"]["flipped_faces"].as_u64()), (Some(4), Some(1), Some(1)));
}
fn concat_loose(m: Mesh) -> Mesh {
    let mut p = m.positions.to_vec();
    p.push(Vec3::splat(9.0));
    Mesh::from_polygons(p, &m.faces().map(|f| f.to_vec()).collect::<Vec<_>>(), &[]).unwrap()
}
#[test]
fn separated_parts_keep_everything() {
    let mut s = cube();
    s.doc.add_material("Red", Material::default());
    s.doc.add_material("Blue", Material::default());
    s.doc.add_collection("Kit", Collection { objects: vec!["A".into()], ..Default::default() });
    go(&mut s, "mesh.material", json!({"material": "Blue"}));
    let r = go(&mut s, "mesh.material", json!({"material": "Red", "select": {"facing": "top"}}));
    assert_eq!((r["slot"].as_u64(), r["changed"].as_u64()), (Some(1), Some(1)));
    s.doc.object_mut("A").unwrap().color = [0.0, 1.0, 0.0, 1.0];
    let r = go(&mut s, "mesh.separate", json!({"by": "material"}));
    assert_eq!(r["new_objects"], json!(["A.001"]));
    let new = s.doc.object("A.001").unwrap().clone();
    assert_eq!(new.color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(s.doc.mesh_of("A.001").unwrap().materials, vec![Some("Red".to_string())]);
    assert_eq!((mesh(&s).face_count(), mesh(&s).materials.clone()), (5, vec![Some("Blue".to_string())]));
    assert_eq!(s.doc.collection("Kit").unwrap().objects, ["A", "A.001"]);
}
#[test]
fn moving_with_axes_and_pivots() {
    let mut s = cube();
    go(&mut s, "mesh.transform", json!({"select": {"facing": "right"}, "move": [0, 0, 1], "space": "normal"}));
    assert!(near(mesh(&s).bounds().max.x as f64, 2.0), "z of the normal space points outwards");
    go(&mut s, "mesh.transform", json!({"scale": 0, "pivot": "median"}));
    assert!(near(volume(&mut s), 4.0));
    let mut s = cube();
    go(&mut s, "mesh.duplicate", json!({"select": "all", "move": [5, 0, 0]}));
    let r = go(&mut s, "mesh.transform", json!({"select": {"facing": "top"}, "scale": 0.5, "pivot": "individual"}));
    assert_eq!(r["moved"], 8);
    let r = go(&mut s, "mesh.data", json!({}));
    let mut x: Vec<f64> = r["verts"].as_object().unwrap().values().map(|v| v[0].as_f64().unwrap()).collect();
    x.sort_by(f64::total_cmp);
    assert_eq!(x, [-0.5, -0.5, 0.5, 0.5, 4.5, 4.5, 5.5, 5.5]);
    let mut s = cube();
    go(&mut s, "mesh.transform", json!({"select": "all", "scale": [-1, 1, 1]}));
    assert!(inside_out(&mesh(&s)).is_empty(), "mirrored parts look outwards");
    go(&mut s, "mesh.transform", json!({"select": "all", "rotate": [0, 0, 90], "pivot": [1, 1, 0]}));
    let b = mesh(&s).bounds();
    assert!(b.min.distance(vec3(1.0, -1.0, -1.0)) < 1e-5 && b.max.distance(vec3(3.0, 1.0, 1.0)) < 1e-5, "{b:?}");
}
#[test]
fn bending_and_smoothing() {
    let mut s = cube();
    go(&mut s, "mesh.transform", json!({"select": "all", "scale": [0.2, 0.2, 2]}));
    let r = s.call("mesh.deform", json!({"kind": "twist", "amount": 90, "select": "all"})).unwrap();
    assert!(r.warnings[0].contains("loop_cut"), "{r:?}");
    s.undo();
    let e = mesh(&s).edges.iter().position(|e| (mesh(&s).positions[e[0] as usize] - mesh(&s).positions[e[1] as usize]).z.abs() > 1.0).unwrap();
    go(&mut s, "mesh.loop_cut", json!({"edge": e, "cuts": 30}));
    let r = go(&mut s, "mesh.deform", json!({"kind": "bend", "amount": 180, "select": "all"}));
    assert!(r["furthest"].as_f64().unwrap() > 1.0);
    // half a ring: 4 metres long becomes a radius of 4 / pi
    let size = mesh(&s).bounds().size();
    assert!((size.z as f64 - (2.0 * (4.0 / std::f64::consts::PI) + 0.4)).abs() < 0.02, "{size}");
    let v = volume(&mut s);
    go(&mut s, "mesh.smooth", json!({"iterations": 5, "keep_volume": true, "select": "all"}));
    assert!(volume(&mut s) < v);
    let mut s = with(json!({"shape": "grid"}));
    go(&mut s, "mesh.deform", json!({"kind": "noise", "amount": 0.3, "size": 0.5, "select": {"not": "boundary"}}));
    assert_eq!(mesh(&s).bounds().size().truncate(), Vec2::splat(2.0));
    assert!(mesh(&s).bounds().size().z > 0.05);
}
#[test]
fn marks_colours_groups() {
    let mut s = cube();
    go(&mut s, "mesh.mark", json!({"what": "seam", "select": {"facing": "top"}}));
    let r = go(&mut s, "mesh.mark", json!({"what": "crease", "value": 0.5, "select": {"sharp": 30}}));
    assert_eq!(r["marked_in_mesh"], 12);
    let r = go(&mut s, "mesh.info", json!({}));
    assert_eq!((r["seams"].as_u64(), r["creased_edges"].as_u64()), (Some(4), Some(12)));
    let r = go(&mut s, "mesh.color", json!({"color": "#ff0000", "select": {"facing": "top"}}));
    assert_eq!((r["on"].as_str(), r["changed"].as_u64()), (Some("corners"), Some(4)));
    assert_eq!(mesh(&s).colors[0].data.iter().filter(|c| **c == [1.0, 0.0, 0.0, 1.0]).count(), 4);
    go(&mut s, "mesh.color", json!({"color": [0, 0, 1], "factor": 0.5, "select": {"facing": "top"}}));
    assert_eq!(mesh(&s).colors[0].data.iter().filter(|c| **c == [0.5, 0.0, 0.5, 1.0]).count(), 4);
    let r = go(&mut s, "mesh.group", json!({"name": "Arm.L", "gradient": {"from": [0, 0, -1], "to": [0, 0, 1]}, "select": {"side": "right"}, "weight": 0.5}));
    assert_eq!((r["group"]["verts"].as_u64(), r["group"]["mean_weight"].as_f64()), (Some(2), Some(0.5)));
    let r = go(&mut s, "mesh.group", json!({"name": "Arm.L", "action": "mirror"}));
    assert_eq!((r["group"]["name"].as_str(), r["group"]["verts"].as_u64()), (Some("Arm.R"), Some(2)));
    let m = mesh(&s);
    for v in 0..8 {
        assert_eq!(m.deform.weight(v, 1) > 0.0, m.positions[v].x < 0.0 && m.positions[v].z > 0.0);
    }
    go(&mut s, "mesh.group", json!({"name": "Arm.R", "action": "rename", "to": "Leg"}));
    go(&mut s, "mesh.group", json!({"name": "Body", "select": "all"}));
    go(&mut s, "mesh.group", json!({"action": "normalize", "select": "all"}));
    let m = mesh(&s);
    assert!((0..8).all(|v| (m.deform.of(v).iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-6));
    let r = go(&mut s, "mesh.group", json!({"name": "Leg", "action": "delete"}));
    assert_eq!(r["groups"], json!(["Arm.L", "Body"]));
    let r = go(&mut s, "mesh.shade", json!({"angle": 30}));
    assert_eq!((r["smooth_faces"].as_u64(), r["sharp_edges"].as_u64()), (Some(6), Some(12)));
    let r = go(&mut s, "mesh.normals", json!({"action": "flip"}));
    assert_eq!(r["changed"], 6);
    let r = go(&mut s, "mesh.normals", json!({}));
    assert_eq!(r["changed"], 6);
}
#[test]
fn shape_keys_live_on_the_object() {
    let mut s = cube();
    let r = go(&mut s, "mesh.shape_key", json!({"name": "Tall"}));
    assert_eq!(r["shape_keys"], json!({"Tall": 0.0}));
    go(&mut s, "mesh.transform", json!({"select": {"side": "top"}, "move": [0, 0, 1], "shape_key": "Tall"}));
    assert!(near(mesh(&s).bounds().max.z as f64, 1.0), "the mesh itself stays");
    let r = go(&mut s, "mesh.shape_key", json!({"name": "Tall", "value": 0.5}));
    assert_eq!(r["shape_keys"], json!({"Tall": 0.5}));
    go(&mut s, "mesh.shape_key", json!({"name": "Half", "action": "from_mix"}));
    // editing the mesh carries the keys along
    go(&mut s, "mesh.subdivide", json!({"select": "all"}));
    go(&mut s, "mesh.shape_key", json!({"name": "Tall", "action": "rename", "to": "High"}));
    assert_eq!(s.doc.object("A").unwrap().shape_keys["High"], 0.5);
    let m = mesh(&s);
    assert!(near(Aabb::from_points(&*m.shape_keys[2].positions).max.z as f64, 1.5));
    go(&mut s, "mesh.shape_key", json!({"name": "Half", "action": "remove"}));
    go(&mut s, "mesh.shape_key", json!({"action": "apply"}));
    assert!(mesh(&s).shape_keys.is_empty() && s.doc.object("A").unwrap().shape_keys.is_empty());
    assert!(near(volume(&mut s), 10.0));
}
#[test]
fn sculpting_by_numbers() {
    let mut s = with(json!({"shape": "ico_sphere", "subdivisions": 5}));
    s.doc.object_mut("A").unwrap().scale = Vec3::splat(2.0);
    let r = go(&mut s, "mesh.sculpt", json!({"brush": "draw", "points": [[1.4, 0, 1.4], [1.4, 0.5, 1.4]], "radius": 0.5, "strength": 1, "symmetry": "x"}));
    assert!(r["changed"].as_u64().unwrap() > 100 && r["furthest"].as_f64().unwrap() > 0.1, "{r}");
    let b = mesh(&s).bounds();
    assert!((b.min.x + b.max.x).abs() < 1e-3);
    let r = go(&mut s, "mesh.mask", json!({"select": {"side": "top"}}));
    assert_eq!(r["masked"], 1);
    let r = go(&mut s, "mesh.mask", json!({"action": "invert"}));
    assert!(r["masked"].as_u64().unwrap() > 1000);
    let at = mesh(&s).positions.clone();
    go(&mut s, "mesh.sculpt", json!({"brush": "grab", "points": [[0, 0, 2], [0, 0, 3]], "radius": 0.5}));
    assert_eq!(at.iter().zip(mesh(&s).positions.iter()).filter(|(a, b)| a != b).count(), 1, "the mask holds the rest");
    let e = s.call("mesh.sculpt", json!({"points": [[0, 0, 9]], "radius": 0.01})).unwrap();
    assert_eq!(e.warnings.len(), 2, "{e:?}");
}
#[test]
fn sculpting_a_plain_cube() {
    let mut s = cube();
    let r = go(&mut s, "mesh.sculpt", json!({"points": [[-0.4, 0, 1], [0.4, 0, 1]], "radius": 0.5, "strength": 1, "detail": 0.08}));
    assert_eq!(r["faces_before"], 6);
    assert!(r["faces"].as_u64().unwrap() > 300 && near(r["furthest"].as_f64().unwrap(), 0.25) || r["furthest"].as_f64().unwrap() > 0.2, "{r}");
    assert!(volume(&mut s) > 8.05);
    // mirrored horns, on a mesh that is stretched by its object
    s.doc.object_mut("A").unwrap().scale = vec3(2.0, 1.0, 1.0);
    let r = go(&mut s, "mesh.sculpt", json!({"brush": "snake_hook", "points": [[1, 0, -1], [1, 0, -2.5]], "radius": 0.4, "detail": 0.08, "symmetry": "x"}));
    let low: Vec<Vec3> = mesh(&s).positions.iter().copied().filter(|p| p.z < -2.2).collect();
    assert!(low.iter().any(|p| (p.x - 0.5).abs() < 0.2) && low.iter().any(|p| (p.x + 0.5).abs() < 0.2), "{r}");
    volume(&mut s);
    assert!(fails(&mut s, "mesh.sculpt", json!({"points": [[0, 0, 1]], "radius": 0.5, "detail": 0.00001})).contains("bigger"));
}
/// The tools of the 3D view as operators.
#[test]
fn tools_of_the_view() {
    // people look for these words
    for (op, word) in [("mesh.knife", "knife"), ("mesh.slide", "slide"), ("mesh.shrink_fatten", "fatten"), ("mesh.crease", "crease"), ("mesh.rip", "rip")] {
        let help = registry().get(op).unwrap().doc.to_lowercase();
        assert!(help.contains(word), "{op}: {help}");
    }
    // a cube three times as long as it is wide: lengths are metres of the scene
    let mut s = cube();
    s.doc.object_mut("A").unwrap().scale = vec3(3.0, 1.0, 1.0);
    let r = go(&mut s, "mesh.shrink_fatten", json!({"distance": 0.5, "even": true}));
    assert_eq!(r["moved"], 8);
    let i = go(&mut s, "mesh.info", json!({}));
    assert!(near(i["size"][0].as_f64().unwrap(), 7.0) && near(i["size"][2].as_f64().unwrap(), 3.0), "{i}");
    // the knife goes through what it sees: the front, and with `through` the back
    for (through, n) in [(false, 1), (true, 2)] {
        let cut = go(&mut cube(), "mesh.knife", json!({"points": [[-3, -3, 0], [3, -3, 0]], "direction": "back", "through": through}));
        assert_eq!((picked(&cut)[1], numbers(&cut)[2]), (n, 6 + n));
    }
    // a loop, further up, the top half off
    let mut s = cube();
    go(&mut s, "mesh.loop_cut", json!({"select": {"nearest": [1, 1, 0]}}));
    let r = go(&mut s, "mesh.slide", json!({"factor": 0.5, "even": true, "towards": "top"}));
    assert!(near(r["average_move"][2].as_f64().unwrap(), 0.5), "{r}");
    let r = go(&mut s, "mesh.crease", json!({"value": 0.75}));
    assert_eq!((r["marked"].as_u64(), r["marked_in_mesh"].as_u64()), (Some(4), Some(4)));
    go(&mut s, "mesh.crease", json!({"value": -0.5, "add": true}));
    assert_eq!(mesh(&s).edge_crease.iter().filter(|c| **c == 0.25).count(), 4);
    let r = go(&mut s, "mesh.rip", json!({"offset": [0, 0, 1]}));
    assert_eq!((r["new_verts"].as_u64(), picked(&r)), (Some(4), [4, 4, 0]));
    assert!(mesh(&s).positions.iter().any(|p| near(p.z as f64, 1.5)) && mesh(&s).edge_crease.iter().filter(|c| **c > 0.0).count() == 8);
    assert!(fails(&mut s, "mesh.rip", json!({"select": {"facing": "top"}})).contains("mesh.split"));
    // the whole cube into its middle leaves a point
    let mut s = cube();
    let r = go(&mut s, "mesh.merge", json!({"select": "all", "to": "center"}));
    assert_eq!((numbers(&r), picked(&r)), ([1, 0, 0], [1, 0, 0]));
}
#[test]
fn textures_find_their_place() {
    let mut s = with(json!({"shape": "uv_sphere"}));
    let old = mesh(&s).positions.clone();
    s.doc.object_mut("A").unwrap().scale = vec3(1.0, 1.0, 2.0);
    for method in ["auto", "seams", "smart", "cube", "cylinder", "sphere", "flat", "faces"] {
        let r = go(&mut s, "mesh.uv_unwrap", json!({"method": method, "name": method}));
        assert_eq!(r["uv_map"], method);
        assert_eq!(r["mirrored_faces"].as_u64().unwrap() > 0, method == "flat", "{method}: {r}");
        if ["auto", "smart", "faces"].contains(&method) {
            assert!(r["overlap"].as_f64().unwrap() < 0.001 && r["fill"].as_f64().unwrap() > 0.35 && r["stretch"].as_f64().unwrap() < 1.3, "{method}: {r}");
        }
        assert!(mesh(&s).positions.ptr_eq(&old), "{method} must not touch the shape");
    }
    let r = go(&mut s, "mesh.uv_map", json!({"name": "flat", "action": "remove"}));
    assert_eq!(r["uv_maps"].as_array().unwrap().len(), 8);
    go(&mut s, "mesh.uv_map", json!({"name": "auto", "action": "active"}));
    let r = go(&mut s, "mesh.uv_transform", json!({"scale": 4}));
    assert!(near(r["max"][0].as_f64().unwrap() - r["min"][0].as_f64().unwrap(), 4.0) || r["max"][0].as_f64().unwrap() > 2.0);
    let r = go(&mut s, "mesh.uv_pack", json!({"margin": 0.02}));
    assert!(r["max"][0].as_f64().unwrap() <= 1.0 && r["min"][0].as_f64().unwrap() >= 0.0);
    let r = go(&mut s, "mesh.uv_relax", json!({}));
    assert!(r["stretch"].as_f64().unwrap() < 1.3);
    let r = go(&mut s, "mesh.uv_info", json!({"name": "smart"}));
    assert!(r["islands"].as_u64().unwrap() > 3);
    // pinned points survive unwrapping, relaxing and packing
    let map = |s: &Session| { let m = mesh(s); (m.uv_maps[m.active_uv].data.clone(), m.corner_verts.clone()) };
    let r = go(&mut s, "mesh.uv_pin", json!({"select": {"verts": [0, 1, 2]}}));
    let pinned = r["pinned_corners"].as_u64().unwrap();
    assert!(pinned >= 3);
    let (old, verts) = map(&s);
    for op in ["mesh.uv_unwrap", "mesh.uv_relax", "mesh.uv_pack"] {
        go(&mut s, op, json!({}));
        let (new, _) = map(&s);
        assert!((0..old.len()).filter(|c| verts[*c] < 3).all(|c| old[c].distance(new[c]) < 1e-5), "{op} moved a pinned point");
    }
    assert_eq!(go(&mut s, "mesh.uv_pin", json!({"clear": true}))["pinned_corners"], 0);
    let path = std::env::temp_dir().join("genga-uv-layout-test.png");
    go(&mut s, "mesh.uv_layout", json!({"path": path, "size": 256}));
    assert!(std::fs::metadata(&path).unwrap().len() > 1000);
    std::fs::remove_file(path).unwrap();
}
#[test]
fn camera_projection_matches_the_picture() {
    let mut s = Session::new();
    // a wall across the view of a camera that looks along +y from 10 m away
    {
        let o = s.doc.object_mut("Camera").unwrap();
        (o.location, o.rotation_euler) = (vec3(0.0, -10.0, 0.0), vec3(std::f32::consts::FRAC_PI_2, 0.0, 0.0));
        s.doc.camera_mut("Camera").unwrap().lens = 36.0;
    }
    go(&mut s, "mesh.create", json!({"name": "A", "vertices": [[-5, 0, -2.8125], [5, 0, -2.8125], [5, 0, 2.8125], [-5, 0, 2.8125]], "faces": [[0, 1, 2, 3]]}));
    go(&mut s, "mesh.uv_unwrap", json!({"method": "camera"}));
    let uv = mesh(&s).uv_maps[0].data.clone();
    for (a, b) in uv.iter().zip([vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)]) {
        assert!(a.distance(b) < 1e-4, "{uv:?}");
    }
    s.doc.camera_mut("Camera").unwrap().shift_x = 0.25;
    go(&mut s, "mesh.uv_unwrap", json!({"method": "camera"}));
    assert!((mesh(&s).uv_maps[0].data[0].x + 0.25).abs() < 1e-4);
}
#[test]
fn shared_meshes_are_mentioned() {
    let mut s = cube();
    let o = (**s.doc.object("A").unwrap()).clone();
    s.doc.add_object("Twin", o);
    let r = s.call("mesh.subdivide", json!({"object": "A", "select": "all"})).unwrap();
    assert!(r.warnings[0].contains("\"Twin\""), "{r:?}");
}
#[test]
fn edit_mode_works_on_the_selection() {
    let mut s = cube();
    go(&mut s, "mesh.select", json!({"select": {"facing": "top"}}));
    let r = go(&mut s, "mesh.normals", json!({"action": "flip"}));
    assert_eq!(r["changed"], 6);
    s.doc.selection.mode = Mode::Edit;
    let r = go(&mut s, "mesh.normals", json!({"action": "flip"}));
    assert_eq!(r["changed"], 1);
    go(&mut s, "mesh.select", json!({"select": "none"}));
    assert!(fails(&mut s, "mesh.subdivide", json!({})).contains("nothing is selected"));
}

/// Prints how it came to a crash.
struct Story(Vec<String>);
impl Drop for Story {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the calls before this:\n{}", self.0.join("\n"));
        }
    }
}
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
    fn of<T: Clone>(&mut self, list: &[T]) -> T {
        list[self.below(list.len())].clone()
    }
    /// sometimes a special value, mostly something harmless between -2 and 2
    fn number(&mut self) -> f64 {
        match self.below(12) {
            0 => 0.0,
            1 => 1.0,
            2 => -1.0,
            _ => (self.below(4001) as f64 - 2000.0) / 1000.0,
        }
    }
    fn point(&mut self) -> Value {
        json!([self.number(), self.number(), self.number()])
    }
    fn select(&mut self, m: &Mesh, deep: usize) -> Value {
        let (v, e, f) = (m.vert_count(), m.edge_count(), m.face_count());
        let some = |d: &mut Dice, n: usize| -> Value { (0..=d.below(5)).filter(|_| n > 0).map(|_| json!(d.below(n))).collect() };
        match self.below(if deep > 2 { 15 } else { 21 }) {
            0 | 1 => json!("all"),
            2 | 3 => json!("selected"),
            4 => self.of(&[json!("boundary"), json!("loose"), json!("nonmanifold"), json!("sharp"), json!("seam")]),
            5 | 6 => json!({"faces": some(self, f)}),
            7 | 8 => json!({"edges": some(self, e)}),
            9 => json!({"verts": some(self, v)}),
            10 => json!({"facing": self.of(&["top", "bottom", "front", "left"])}),
            11 => json!({"random": 0.4, "seed": self.below(100)}),
            12 => json!({"sphere": {"center": self.point(), "radius": self.number().abs() + 0.1}}),
            13 => json!({"nearest": self.point(), "count": 1 + self.below(3)}),
            14 => json!({"sharp": 30}),
            15 => json!({"not": self.select(m, deep + 1)}),
            16 => json!({"grow": 1, "of": self.select(m, deep + 1)}),
            17 => json!({"shrink": 1, "of": self.select(m, deep + 1)}),
            18 => json!({"or": [self.select(m, deep + 1), self.select(m, deep + 1)]}),
            19 if e > 0 => json!({"loop": self.below(e)}),
            _ => json!({"touching": self.select(m, deep + 1)}),
        }
    }
    fn call(&mut self, m: &Mesh) -> (&'static str, Value) {
        let a = self.number();
        let small = a.abs() * 0.2;
        let n = self.below(4);
        let yes = self.chance(2);
        let small_mesh = m.face_count() < 600;
        let (op, mut p) = match self.below(46) {
            0..=2 => ("mesh.extrude", json!({"mode": self.of(&["region", "individual", "edges", "verts"]), "distance": a, "even": yes, "steps": 1 + n, "scale": self.of(&[1.0, 0.5, 0.0])})),
            3 | 4 => ("mesh.inset", json!({"thickness": small, "depth": a * 0.3, "individual": yes, "boundary": self.chance(2), "even": self.chance(2)})),
            40 if yes => ("mesh.slide", if self.chance(2) { json!({"factor": a / 2.0, "even": self.chance(2), "towards": self.of(&["x", "top"])}) } else { json!({"distance": small}) }),
            5 => ("mesh.loop_cut", json!({"cuts": 1 + n, "slide": a / 2.0, "smooth": small})),
            6 if small_mesh => ("mesh.subdivide", json!({"cuts": 1 + n % 2, "smooth": small, "fractal": small, "ngons": yes})),
            7 | 8 => ("mesh.bisect", json!({"point": self.point(), "normal": self.of(&["x", "y", "z", "-z"]), "clear": self.of(&["none", "above", "below"]), "fill": yes})),
            9 => ("mesh.knife", json!({"points": [self.point(), self.point(), self.point()], "direction": self.of(&["top", "front", "right"]), "through": yes, "closed": self.chance(2)})),
            10 | 11 => ("mesh.bridge", json!({"segments": 1 + n, "twist": n, "smooth": small})),
            12 | 13 => ("mesh.fill", json!({"method": self.of(&["auto", "grid", "polygon", "triangles"]), "offset": n})),
            14 if small_mesh => ("mesh.spin", json!({"angle": self.of(&[90.0, 360.0, -200.0]), "steps": 1 + n * 3, "axis": self.of(&["x", "z"]), "center": self.point(), "copies": self.chance(4)})),
            15 if small_mesh => ("mesh.duplicate", json!({"move": self.point(), "count": 1 + n % 2, "scale": a})),
            16 => ("mesh.symmetrize", json!({"axis": self.of(&["x", "y", "z"]), "direction": self.of(&["negative_to_positive", "positive_to_negative"])})),
            17 | 18 => ("mesh.delete", json!({"what": self.of(&["verts", "edges", "faces", "only_faces", "edges_and_faces"])})),
            19 | 20 => ("mesh.dissolve", json!({"what": self.of(&["verts", "edges", "faces", "limited"]), "angle": 5 + n * 20, "verts": yes})),
            21 | 22 => ("mesh.merge", if yes { json!({"distance": small}) } else { json!({"to": self.of(&["center", "collapse", "cursor"])}) }),
            23 => ("mesh.split", json!({})),
            24 => ("mesh.cleanup", json!({"distance": small * 0.1, "loose": yes, "degenerate": self.chance(2), "holes": n * 3, "normals": self.chance(2)})),
            25 => ("mesh.triangulate", json!({})),
            26 => ("mesh.quads", json!({"angle": n * 30, "shape_angle": n * 30})),
            27 => ("mesh.poke", json!({"offset": small})),
            28 | 29 => ("mesh.transform", json!({"move": self.point(), "rotate": [n * 30, 0, n * 10], "scale": a, "pivot": self.of(&["median", "bounds", "origin", "individual"]), "space": self.of(&["world", "local", "normal"]), "proportional": if yes { json!({"radius": small + 0.1, "connected": self.chance(2)}) } else { json!(null) }})),
            30 => ("mesh.smooth", json!({"iterations": n, "keep_volume": yes})),
            31 => ("mesh.deform", json!({"kind": self.of(&["twist", "bend", "taper", "stretch", "shear", "to_sphere", "push_pull", "inflate", "randomize", "noise"]), "amount": a, "axis": self.of(&["x", "z"])})),
            32 => ("mesh.sculpt", json!({"brush": self.of(&["draw", "clay", "clay_strips", "inflate", "smooth", "grab", "pinch", "flatten", "crease", "snake_hook"]), "points": [self.point(), self.point()], "radius": small + 0.1, "detail": if yes { json!(0.1) } else { json!(null) }})),
            33 => ("mesh.normals", json!({"action": self.of(&["outward", "inward", "flip", "weighted", "reset"])})),
            34 => ("mesh.mark", json!({"what": self.of(&["seam", "sharp", "crease", "bevel"]), "value": small})),
            35 | 36 if small_mesh => ("mesh.uv_unwrap", json!({"method": self.of(&["auto", "seams", "smart", "cube", "cylinder", "sphere", "follow", "faces"])})),
            37 => ("mesh.uv_pack", json!({})),
            38 => ("mesh.group", json!({"name": self.of(&["a", "b"]), "action": self.of(&["assign", "add", "smooth", "normalize", "mirror"]), "weight": small})),
            39 => ("mesh.shape_key", json!({"name": format!("k{n}"), "action": "add"})),
            40 | 41 => ("mesh.shrink_fatten", json!({"distance": a * 0.3, "even": yes, "proportional": if self.chance(3) { json!({"radius": small + 0.1}) } else { json!(null) }})),
            42 | 43 => ("mesh.rip", json!({"offset": self.point()})),
            44 => ("mesh.crease", json!({"value": a, "add": yes})),
            _ => ("mesh.shade", json!({"angle": 30})),
        };
        if !self.chance(5) && !matches!(op, "mesh.sculpt" | "mesh.shape_key" | "mesh.shade" | "mesh.symmetrize") {
            p["select"] = self.select(m, 0);
        }
        (op, p)
    }
}

/// Long random chains of operators. Errors are fine, broken meshes and crashes are not. More with
/// `GENGA_CHAOS=5000`, one of them again with `GENGA_CHAOS_SEED`.
#[test]
fn chaos() {
    let many: u64 = std::env::var("GENGA_CHAOS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    let only: Option<u64> = std::env::var("GENGA_CHAOS_SEED").ok().and_then(|s| s.parse().ok());
    let (mut fine, mut refused, mut slow) = (0, std::collections::BTreeMap::<String, usize>::new(), vec![]);
    for seed in only.map_or(0..many, |s| s..s + 1) {
        let mut d = Dice(seed * 7919);
        let shape = d.of(&[json!({"shape": "cube"}), json!({"shape": "grid", "x_segments": 5, "y_segments": 5}), json!({"shape": "cylinder", "vertices": 9}), json!({"shape": "uv_sphere", "segments": 8, "rings": 6}), json!({"shape": "torus", "major_segments": 8, "minor_segments": 6}), json!({"shape": "ico_sphere", "subdivisions": 2})]);
        let mut s = with(shape.clone());
        if d.chance(2) {
            let o = s.doc.object_mut("A").unwrap();
            o.scale = vec3(1.5, 0.5, if d.chance(2) { -1.0 } else { 1.0 });
            o.location = vec3(0.3, 0.0, 0.0);
        }
        let mut story = Story(vec![format!("seed {seed}: {shape}")]);
        for _ in 0..12 {
            let m = mesh(&s);
            let (op, p) = d.call(&m);
            story.0.push(format!("{op} {p}"));
            let t = std::time::Instant::now();
            match s.call(op, p) {
                Ok(_) => fine += 1,
                Err(e) if e.to_string().contains("crashed") => panic!("{e}"),
                Err(e) => { *refused.entry(format!("{op}: {}", e.to_string().split(|c: char| c.is_ascii_digit() || c == '-').map(|w| w.trim_matches('.')).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("N"))).or_default() += 1; }
            }
            slow.push((t.elapsed().as_millis(), m.face_count(), seed, story.0.last().unwrap().clone()));
            let m = mesh(&s);
            m.validate().unwrap_or_else(|e| panic!("broken mesh: {e}"));
            assert!(m.positions.iter().all(|p| p.is_finite()));
            assert!(m.uv_maps.iter().all(|u| u.data.iter().all(|p| p.is_finite())), "UVs");
            assert!(t.elapsed().as_secs() < 60, "slow: {} faces", m.face_count());
            if m.face_count() > 20_000 {
                break;
            }
        }
    }
    if many > 60 {
        println!("{fine} calls went well; refused:");
        refused.iter().for_each(|(e, n)| println!("{n:6} {e}"));
        slow.sort_by(|a, b| b.cmp(a));
        slow.iter().take(25).for_each(|(ms, faces, seed, call)| println!("{ms:6} ms  {faces} faces, seed {seed}: {call}"));
    }
}

#[test]
fn hiding_and_showing() {
    let mut s = Session::new();
    let r = s.call("mesh.hide", json!({ "object": "Cube", "select": { "side": "top" } })).unwrap().result;
    assert_eq!(r["faces_in_view"], 5);
    let m = s.doc.mesh_of("Cube").unwrap().clone();
    // the walls still use the edges and corners of the lid
    let h = genga_geo::edit::Hidden::of(&m);
    assert!(h.edges.is_none() && h.verts.is_none() && !m.vert_select.contains(&1));
    assert_eq!(s.call("mesh.hide", json!({ "object": "Cube", "select": { "side": "top" }, "others": true })).unwrap().result["faces_in_view"], 0);
    s.call("mesh.hide", json!({ "object": "Cube", "show": true })).unwrap();
    assert_eq!(genga_geo::select::selection(&s.doc.mesh_of("Cube").unwrap().clone(), Domain::Face).len(), 6);
    assert!(s.call("mesh.hide", json!({ "object": "Cube", "show": true })).unwrap_err().to_string().contains("nothing is hidden"));
}
