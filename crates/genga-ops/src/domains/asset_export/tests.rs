use super::*;

/// Folder for one test; `GENGA_KEEP=<folder>` keeps the files, to look at them in Godot.
fn folder(name: &str) -> PathBuf {
    let d = std::env::var("GENGA_KEEP").map_or_else(|_| std::env::temp_dir().join(format!("genga-asset-{}", std::process::id())), PathBuf::from).join(name);
    _ = std::fs::remove_dir_all(&d);
    d
}
fn track(d: &mut Doc, object: &str, name: &str) {
    let o = d.object_mut(object).unwrap();
    let action = o.animation.action.take().unwrap();
    let (from, to) = (1.0, 25.0);
    o.animation.nla_tracks.push(NlaTrack { name: name.into(), mute: true, strips: vec![NlaStrip { name: name.into(), action, frame_start: from, frame_end: to, action_frame_start: from, action_frame_end: to, ..Default::default() }] });
}
fn chest() -> Session {
    let mut s = Session::with(Doc::empty());
    // it stands somewhere, turned, beside other things
    s.call("object.add", json!({ "type": "cube", "name": "Chest", "size": [0.8, 0.5, 0.4], "location": [2, 3, 0.2], "color": "#8a5a30" })).unwrap();
    s.call("object.origin", json!({ "objects": "Chest", "to": "bottom" })).unwrap();
    s.call("object.add", json!({ "type": "cube", "name": "old_wheel", "size": [0.8, 0.5, 0.15], "location": [2, 3, 0.475], "color": "#aa7a40" })).unwrap();
    s.call("object.origin", json!({ "objects": "old_wheel", "to": [2, 3.25, 0.4] })).unwrap();
    s.call("object.parent", json!({ "objects": "old_wheel", "parent": "Chest" })).unwrap();
    for (f, v) in [(1, 0), (25, -100)] {
        s.call("anim.key", json!({ "objects": "old_wheel", "path": "rotation", "frame": f, "value": [v, 0, 0] })).unwrap();
    }
    track(&mut s.doc, "old_wheel", "open");
    s.doc.object_mut("old_wheel").unwrap().props.insert("joint".into(), json!("hinge"));
    s.call("object.add", json!({ "type": "cube", "name": "Wall", "location": [9, 9, 1] })).unwrap();
    s.call("object.transform", json!({ "objects": "Chest", "rotation": [0, 0, 90] })).unwrap();
    s
}

#[test]
fn a_chest_that_opens() {
    let mut s = chest();
    let dir = folder("chest");
    let before = s.doc.clone();
    let why = s.call("asset.export", json!({ "path": dir })).unwrap_err().to_string();
    assert!(why.contains("Chest, Wall"), "{why}");
    let r = s.call("asset.export", json!({ "object": "old_wheel", "path": dir, "preview": false })).unwrap().result;
    assert_eq!((&r["kind"], &r["size"], &r["triangles"]), (&json!("openable"), &json!([0.8, 0.5, 0.55]), &json!(24)));
    assert_eq!(s.doc.objects, before.objects, "the open document stays as it was");
    let glb = gltf_json(&dir.join("chest.glb"));
    let names: Vec<&str> = glb["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"chest") && names.contains(&"old wheel") && names.contains(&"solid-convcolonly") && names.contains(&"solid_2-convcolonly"), "{names:?}");
    let of = |n: &str| names.iter().position(|x| *x == n).unwrap();
    assert!(glb["nodes"][of("old wheel")]["children"].as_array().unwrap().contains(&json!(of("solid_2-convcolonly"))), "the solid of the lid moves with it");
    assert_eq!(glb["animations"][0]["name"], "open");
    let scene = std::fs::read_to_string(dir.join("chest.tscn")).unwrap();
    assert!(scene.contains("path=\"chest.glb\"") && scene.contains("script = ExtResource(\"2\")") && dir.join("chest.gd").exists(), "{scene}");
    let readme = std::fs::read_to_string(dir.join("README.txt")).unwrap();
    assert!(readme.lines().count() == 5 && readme.contains("Drag chest.tscn") && readme.contains("Moves: open") && readme.contains("toggle()"), "{readme}");
    assert!(!scene.contains("deterministic"), "a lid without a track would jump to the origin");
}
#[test]
fn bones_and_faces_settle_a_lid_does_not() {
    let of = |node: u32, path: &str| settles(&json!({ "skins": [{ "joints": [1, 2] }], "nodes": [{ "translation": [0, 0.006, 0] }, {}, {}, { "translation": [0, 0.4, 0] }], "animations": [{ "channels": [{ "target": { "node": 2, "path": "rotation" } }, { "target": { "node": node, "path": path } }] }] }));
    assert!(of(0, "translation") && of(1, "translation") && of(3, "weights") && !of(3, "rotation"));
    assert!(!settles(&json!({ "animations": [] })));
}
#[test]
fn a_loose_box_and_wrong_calls() {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Crate", "size": 0.5, "location": [0, 0, 0.25] })).unwrap();
    s.call("object.origin", json!({ "objects": "Crate", "to": "bottom" })).unwrap();
    let dir = folder("crate");
    let r = s.call("asset.export", json!({ "path": dir, "loose": true, "preview": false })).unwrap().result;
    assert_eq!(r["name"], "crate");
    let scene = std::fs::read_to_string(dir.join("crate.tscn")).unwrap();
    assert!(scene.contains("RigidBody3D") && scene.contains("mass = 50\n") && scene.contains("ConvexPolygonShape3D"), "{scene}");
    assert!(!gltf_json(&dir.join("crate.glb")).to_string().contains("colonly"));
    for (p, says) in [(json!({ "path": "a/b.glb" }), "folder"), (json!({ "path": dir, "moves": ["walk"] }), "walk"), (json!({ "path": dir, "object": "Crat" }), "Crate")] {
        let e = s.call("asset.export", p).unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
    }
}
/// One walks through an arch of 4 m, but not through a model of it on the table. Its gate moves and keeps a simple solid.
#[test]
fn one_walks_through_what_is_big() {
    let made = |size: f32, finish: bool, by_hand: bool, more: Value| {
        let mut s = Session::with(Doc::empty());
        for (n, x, z, wide, high) in [("Arch", -0.4, 0.4, 0.2, 0.8), ("Post", 0.4, 0.4, 0.2, 0.8), ("Top", 0.0, 0.875, 1.0, 0.15), ("Gate", 0.0, 0.4, 0.58, 0.78), ("Arch_collision", 0.0, 0.5, 1.0, 1.0)] {
            if n == "Arch_collision" && !by_hand { continue }
            s.call("object.add", json!({ "type": "cube", "name": n, "size": [wide * size, 0.1 * size, high * size], "location": [x * size, 0.0, z * size] })).unwrap();
        }
        if by_hand { s.call("object.hide", json!({ "objects": "Arch_collision" })).unwrap(); }
        s.call("object.join", json!({ "objects": ["Arch", "Post", "Top"] })).unwrap();
        for n in ["Gate", "Arch_collision"].iter().take(1 + by_hand as usize) { s.call("object.parent", json!({ "objects": n, "parent": "Arch" })).unwrap(); }
        s.doc.object_mut("Gate").unwrap().props.insert("joint".into(), json!("hinge"));
        if finish { s.call("asset.finish", json!({ "objects": "Arch", "name": "arch", "texture": 128 })).unwrap(); }
        let dir = folder("arch");
        let mut p = json!({ "object": if finish { "arch" } else { "Arch" }, "path": dir, "preview": false });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r = s.call("asset.export", p).unwrap().result;
        let names: Vec<String> = gltf_json(&dir.join("arch.glb"))["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap().to_string()).collect();
        let count = |end: &str| names.iter().filter(|n| n.ends_with(end)).count();
        (r["collision"].as_str().unwrap().to_string(), count("-col"), count("-convcolonly"), std::fs::read_to_string(dir.join("README.txt")).unwrap_or_default(), r)
    };
    for finish in [false, true] {
        let (says, exact, solids, readme, _) = made(4.0, finish, false, json!({}));
        assert!(says.starts_with("exact") && says.contains("over 3 m") && says.contains("1 convex solid for") && (exact, solids) == (1, 1) && readme.contains("every triangle"), "{finish}: {says} {exact} {solids} {readme}");
        let (says, exact, solids, ..) = made(1.0, finish, false, json!({}));
        assert!(says.ends_with("convex solids") && exact == 0 && solids > 1, "{finish}: {says} {exact} {solids}");
        let (says, exact, solids, ..) = made(4.0, finish, false, json!({ "collision": "auto" }));
        assert!(says.ends_with("convex solids") && exact == 0 && solids > 1, "{finish}: {says} {exact} {solids}");
    }
    assert_eq!(made(1.0, false, false, json!({ "collision": "exact" })).1, 2, "all of it when asked for");
    assert_eq!(made(4.0, false, true, json!({})).1, 0, "a shape given by hand is the one that counts");
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Pole", "size": [0.2, 0.2, 4], "location": [0, 0, 2] })).unwrap();
    assert_eq!(s.call("asset.export", json!({ "path": folder("pole"), "preview": false })).unwrap().result["collision"], "1 convex solid");
    assert_eq!(made(4.0, false, false, json!({ "loose": true })).1, 0, "what falls needs convex solids");
    let r = made(4.0, false, false, json!({ "engine": "unreal", "formats": ["glb", "fbx"] })).4;
    assert!(r["notes"].to_string().contains("Use Complex Collision As Simple"), "{r}");
}
/// The wheels of a cart turn on their own, but it falls as one body: their solids belong where the wheels are.
#[test]
fn the_wheels_of_a_cart_carry_it() {
    let mut s = Session::with(Doc::empty());
    s.call("recipe.run", json!({ "name": "Cart" })).unwrap();
    s.call("asset.finish", json!({ "objects": "Cart", "name": "cart", "texture": 256 })).unwrap();
    let dir = folder("cart");
    s.call("asset.export", json!({ "path": dir, "object": "cart", "preview": false })).unwrap();
    let scene = std::fs::read_to_string(dir.join("cart.tscn")).unwrap();
    assert!(scene.contains("RigidBody3D"), "{scene}");
    let solids: Vec<Vec<f32>> = scene.lines().filter_map(|l| l.strip_prefix("points = PackedVector3Array(")).map(|l| l.trim_end_matches(')').split(", ").map(|n| n.parse().unwrap()).collect()).collect();
    let across = |p: &Vec<f32>, k: usize| p.iter().skip(k).step_by(3).fold((f32::INFINITY, f32::NEG_INFINITY), |b, x| (b.0.min(*x), b.1.max(*x)));
    let lowest = solids.iter().map(|p| across(p, 1).0).fold(f32::INFINITY, f32::min);
    assert!(lowest.abs() < 0.01, "stands on the ground, not in it: {lowest}");
    // one on each side, beside the bed of 0.95 m, and as high as a wheel
    for side in [-1.0, 1.0] {
        assert!(solids.iter().any(|p| { let (x, y) = (across(p, 0), across(p, 1)); (x.0 + x.1) * side / 2.0 > 0.45 && y.0.abs() < 0.02 && y.1 > 0.8 }), "no wheel on side {side}: {scene}");
    }
}
fn gltf_json(p: &Path) -> Value {
    let b = std::fs::read(p).unwrap();
    let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&b[20..20 + n]).unwrap()
}
#[test]
fn a_skirt_opens_so_far_and_no_further_and_takes_the_light() {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Body", "size": [0.4, 0.4, 1.0], "location": [0, 0, 0.5] })).unwrap();
    s.call("material.toon", json!({ "objects": "Body", "color": "#4060c0" })).unwrap();
    let mut a = Armature::default();
    a.bones.insert("Hips".into(), Bone { head: vec3(0.0, 0.0, 0.9), tail: vec3(0.0, 0.0, 1.0), ..Default::default() });
    for (i, out) in [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y].into_iter().enumerate() {
        let name = format!("Skirt{i}");
        a.bones.insert(name.clone(), Bone { parent: Some("Hips".into()), head: vec3(0.0, 0.0, 0.9) + out * 0.2, tail: vec3(0.0, 0.0, 0.6) + out * 0.3, ..Default::default() });
        a.springs.push(SpringChain { name: name.clone(), bones: vec![name], limit: 35.0, ..Default::default() });
    }
    let data = s.doc.add_armature("Rig", a);
    s.doc.add_object("Rig", Object::new(ObjectData::Armature(data)));
    s.call("object.parent", json!({ "objects": "Body", "parent": "Rig" })).unwrap();
    // a weapon that is only held does not make the collision wider
    s.doc.object_mut("Body").unwrap().modifiers.push(Modifier::new(ModifierKind::Armature { object: Some("Rig".into()), use_vertex_groups: true, use_deform_preserve_volume: false }));
    s.call("object.add", json!({ "type": "cube", "name": "Sword", "size": [0.05, 2.0, 0.05], "location": [0.3, -1, 1.5] })).unwrap();
    s.call("object.parent", json!({ "objects": "Sword", "parent": "Rig" })).unwrap();
    let dir = folder("skirt");
    s.call("asset.export", json!({ "object": "Rig", "kind": "beast", "path": dir, "preview": false })).unwrap();
    let glb = gltf_json(&dir.join("skirt.glb"));
    let m = &glb["materials"][0];
    assert!(m["extensions"].is_null() && m["pbrMetallicRoughness"]["roughnessFactor"] == 1 && m["pbrMetallicRoughness"]["metallicFactor"] == 0, "{m}");
    assert!(!glb.to_string().contains("mtoon") && !glb.to_string().contains("unlit"));
    // the bones hang down and out, and their Z looks away from the body: Genga's +X is +X in the file, its -Y is +Z
    for (i, out) in [Vec3::X, Vec3::NEG_Z, Vec3::NEG_X, Vec3::Z].into_iter().enumerate() {
        let of = |n: &str| glb["nodes"].as_array().unwrap().iter().find(|x| x["name"] == n).unwrap();
        let turn = |n: &str| serde_json::from_value::<[f32; 4]>(of(n)["rotation"].clone()).map_or(Quat::IDENTITY, Quat::from_array);
        let z = turn("Armature") * turn("Hips") * turn(&format!("Skirt{i}")) * Vec3::Z;
        assert!(z.dot(out) > 0.9, "Skirt{i}: {z}");
    }
    let scene = std::fs::read_to_string(dir.join("skirt.tscn")).unwrap();
    assert!(scene.contains("type=\"SpringBoneSimulator3D\"") && scene.contains("type=\"ConvertTransformModifier3D\"") && scene.contains("settings/3/apply/range_max = 0.61087"), "{scene}");
    assert!(scene.contains("radius = 0.2\nheight = 1\n"), "{scene}");
}
#[test]
fn fbx_for_unity_and_unreal() {
    let bounds = |d: &Doc, n: &str, frame: f32| {
        let e = Evaluator::new().eval(d, frame, Quality::Viewport);
        let x = &e.objects[n];
        Aabb::from_points(&x.mesh.as_ref().unwrap().positions.iter().map(|p| x.matrix_world.transform_point3(*p)).collect::<Vec<_>>())
    };
    for engine in ["unity", "unreal"] {
        let mut s = chest();
        let dir = folder(engine);
        let r = s.call("asset.export", json!({ "object": "Chest", "path": dir, "name": "box", "engine": engine, "preview": false })).unwrap().result;
        assert!(r["files"].to_string().contains("box.fbx") && r["files"].to_string().contains("box.glb"), "{r}");
        let bytes = std::fs::read(dir.join("box.fbx")).unwrap();
        let has = |t: &str| bytes.windows(t.len()).any(|w| w == t.as_bytes());
        assert_eq!((has("UCX_box_01"), has("UCX_old wheel_01"), has("colonly")), (engine == "unreal", engine == "unreal", false));
        // through our own reader it is the chest again: in metres, upright, its back at +Y, with the lid that opens
        let mut t = Session::with(Doc::empty());
        t.call("file.import", json!({ "path": dir.join("box.fbx") })).unwrap();
        let near = |b: Aabb, min: Vec3, max: Vec3| assert!(b.min.abs_diff_eq(min, 1e-3) && b.max.abs_diff_eq(max, 1e-3), "{engine}: {b:?}");
        near(bounds(&t.doc, "box", 1.0), vec3(-0.4, -0.25, 0.0), vec3(0.4, 0.25, 0.4));
        near(bounds(&t.doc, "old wheel", 1.0), vec3(-0.4, -0.25, 0.4), vec3(0.4, 0.25, 0.55));
        let clips: Vec<String> = t.doc.actions.keys().cloned().collect();
        assert!(clips.iter().any(|c| c.contains("open")), "{clips:?}");
    }
}
#[test]
fn a_baked_loop_closes() {
    let mut m = Made { json: json!({ "nodes": [{ "name": "Hair" }], "bufferViews": [], "accessors": [], "animations": [{ "name": "walk", "channels": [{ "sampler": 0, "target": { "node": 0, "path": "rotation" } }], "samplers": [{ "input": 0, "output": 1 }] }] }), bin: vec![], warnings: vec![], verts: HashMap::new() };
    let turns: Vec<Quat> = [0.0f32, 0.2, 0.3].into_iter().map(Quat::from_rotation_x).collect();
    for (k, v, n) in [("SCALAR", vec![0.0f32, 0.5, 1.0], 3), ("VEC4", turns.iter().flat_map(|q| q.to_array()).collect(), 3)] {
        let at = m.bin.len();
        m.bin.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        let i = m.json["bufferViews"].as_array().unwrap().len();
        m.json["bufferViews"].as_array_mut().unwrap().push(json!({ "byteOffset": at, "byteLength": m.bin.len() - at }));
        m.json["accessors"].as_array_mut().unwrap().push(json!({ "bufferView": i, "componentType": 5126, "count": n, "type": k }));
    }
    let set = |n: &str| HashSet::from([n.to_string()]);
    gltf::close(&mut m, &set("run"), &set("Hair"));
    assert_eq!(m.json["accessors"].as_array().unwrap().len(), 2, "another clip stays as it is");
    gltf::close(&mut m, &set("walk"), &set("Hair"));
    let out = &m.json["accessors"][m.json["animations"][0]["samplers"][0]["output"].as_u64().unwrap() as usize];
    let at = m.json["bufferViews"][out["bufferView"].as_u64().unwrap() as usize]["byteOffset"].as_u64().unwrap() as usize;
    let q: Vec<Quat> = m.bin[at..at + 48].chunks_exact(16).map(|c| Quat::from_array(std::array::from_fn(|k| f32::from_le_bytes(c[k * 4..k * 4 + 4].try_into().unwrap())))).collect();
    assert!(q[0].angle_between(turns[0]) < 1e-3 && q[2].angle_between(turns[0]) < 1e-3 && (q[1].angle_between(turns[0]) - 0.05).abs() < 1e-3, "{q:?}");
}
#[test]
fn toon_is_a_choice_for_the_godot_scene() {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Box", "location": [0, 0, 1] })).unwrap();
    s.call("material.toon", json!({ "objects": "Box", "color": "#4060c0" })).unwrap();
    let dir = folder("toon");
    let why = s.call("asset.export", json!({ "path": dir, "engine": "unity", "shading": "toon", "preview": false })).unwrap_err().to_string();
    assert!(why.contains("\"engine\": \"godot\""), "{why}");
    s.call("asset.export", json!({ "path": dir, "shading": "toon", "preview": false })).unwrap();
    let scene = std::fs::read_to_string(dir.join("toon.tscn")).unwrap();
    assert!(scene.contains("path=\"toon_toon.gdshader\"") && scene.contains("[node name=\"toon\" parent=\"Model\"]\nsurface_material_override/0 = SubResource(\"look0\")") && scene.contains("[editable path=\"Model\"]"), "{scene}");
    assert!(dir.join("toon_toon.gdshader").exists() && !gltf_json(&dir.join("toon.glb")).to_string().contains("mtoon"));
}
