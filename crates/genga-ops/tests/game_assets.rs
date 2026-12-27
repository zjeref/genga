//! From a model to a game asset: loft, wear, finish, kits.

use genga_core::*;
use genga_ops::Session;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn mesh<'a>(s: &'a Session, object: &str) -> &'a Mesh {
    match &s.doc.objects[object].data { ObjectData::Mesh(m) => &s.doc.meshes[m], _ => panic!("{object} is no mesh") }
}

/// What grew is written with its steps of detail and its wind, whatever it is called; flowers also as a patch.
#[test]
fn what_grew_is_written_with_wind() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "nature.tree", json!({ "kind": "sapling", "name": "Young Tree" }));
    call(&mut s, "nature.plant", json!({ "kind": "daisy", "name": "Daisy", "location": [3, 0, 0] }));
    let to = std::env::temp_dir().join(format!("genga-grew-{}", std::process::id()));
    for (o, n) in [("Young Tree", "young_tree"), ("Daisy", "daisy")] {
        let r = call(&mut s, "asset.export", json!({ "object": o, "name": n, "path": to.join(n), "engine": "godot", "preview": false }));
        let t = std::fs::read_to_string(to.join(n).join(format!("{n}.tscn"))).unwrap();
        assert!(t.contains("tree_leaves.gdshader") && r["triangles"]["far"].is_number(), "{r}");
        assert_eq!(to.join(n).join(format!("{n}_patch.tscn")).is_file(), n == "daisy");
    }
    let _ = std::fs::remove_dir_all(&to);
}

/// What was exported with `keep` stands on the shelf with a picture and comes back as it was, also a second time.
#[test]
fn what_was_exported_comes_back() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "nature.tree", json!({ "kind": "sapling", "name": "Young Tree", "location": [5, 0, 0] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 1, "location": [0, 0, 0.5] }));
    call(&mut s, "object.add", json!({ "type": "cone", "name": "Lid", "size": 0.5, "location": [0, 0, 1.5], "parent": "Box" }));
    call(&mut s, "object.add", json!({ "type": "monkey", "name": "Somebody Else", "location": [-5, 0, 0] }));
    let to = std::env::temp_dir().join(format!("genga-back-{}", std::process::id()));
    for (o, n) in [("Young Tree", "young_tree"), ("Lid", "box"), ("Lid", "box")] {
        call(&mut s, "asset.export", json!({ "object": o, "name": n, "path": to.join(n), "preview": false, "keep": true }));
        assert!(to.join(n).join("steps/.gdignore").is_file());
    }
    let l = call(&mut s, "asset.list", json!({ "path": to }));
    let all = l["assets"].as_array().unwrap();
    assert_eq!(all.len(), 2);
    for a in all {
        assert!(a["finished"] == true && a["triangles"].is_number() && std::path::Path::new(a["picture"].as_str().unwrap()).is_file(), "{a}");
    }
    let mut s = Session::with(Doc::empty());
    let r = call(&mut s, "asset.open", json!({ "path": to.join("young_tree") }));
    assert!(s.doc.objects[r["object"].as_str().unwrap()].props.contains_key("nature"));
    let r = call(&mut s, "asset.open", json!({ "path": to.join("box") }));
    assert_eq!(r["object"], "Box");
    assert_eq!(s.doc.objects["Lid"].parent.as_deref(), Some("Box"));
    assert!(!s.doc.objects.contains_key("Somebody Else"));
    let _ = std::fs::remove_dir_all(&to);
}

/// Grown again in another style and back, a tree has the bark it had first.
#[test]
fn grown_again_it_has_its_own_bark() {
    let mut s = Session::with(Doc::empty());
    let mut bark = vec![];
    for style in ["natural", "low_poly", "natural"] {
        if !bark.is_empty() { call(&mut s, "object.delete", json!({ "objects": "Oak", "children": true })); }
        call(&mut s, "nature.tree", json!({ "kind": "oak", "seed": 2, "name": "Oak", "style": style }));
        let m = mesh(&s, "Oak").materials[0].clone().unwrap();
        let t = &s.doc.materials[&m].node_tree;
        let l = t.input_link(&t.main_shader().unwrap(), "Base Color").unwrap();
        let i = t.nodes[&l.from_node].props["image"].as_str().unwrap().to_string();
        bark.push(s.doc.images[&i].packed.clone());
    }
    assert!(bark[0][..] == bark[2][..] && bark[0][..] != bark[1][..]);
    // and ground of the same kind in another colour leaves the first one alone
    let grass = |s: &mut Session, color: &str| call(s, "nature.ground", json!({ "kind": "grass", "size": 4, "texture": 64, "color": color }))["material"].as_str().unwrap().to_string();
    assert_ne!(grass(&mut s, "#40a030"), grass(&mut s, "#a0a030"));
}

/// A piece of a kit is open where the next one goes on, and that is no fault. Any other opening is one.
#[test]
fn a_kit_piece_may_be_open_at_its_ends_only() {
    let mut s = Session::with(Doc::empty());
    let holes = |s: &mut Session, o: &str| {
        let r = call(s, "asset.check", json!({ "object": o }));
        r["wrong"].as_array().unwrap().iter().filter(|w| w["check"] == "holes").map(|w| w["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    call(&mut s, "material.add", json!({ "name": "Wall", "color": "#9a8a72" }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Long", "size": [3, 0.3, 3], "location": [0, 0, 1.5], "material": "Wall" }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": [2, 3, 12] }));
    call(&mut s, "asset.part", json!({ "objects": "Box", "cell": true }));
    call(&mut s, "asset.finish", json!({ "objects": ["Long", "Box"], "name": "wall", "pivot": "origin", "texture": 64 }));
    let m = mesh(&s, "wall");
    assert!(genga_geo::repair::flaws(m).0 >= 8 && (m.bounds().size().x - 2.0).abs() < 1e-3);
    assert!(holes(&mut s, "wall").is_empty(), "{:?}", holes(&mut s, "wall"));
    let whole = s.doc.clone();
    // a hole in the front
    call(&mut s, "mesh.delete", json!({ "object": "wall", "select": { "facing": "front" }, "what": "faces" }));
    let w = holes(&mut s, "wall");
    assert!(w.len() == 1 && w[0].contains("shows through holes"), "{w:?}");
    // one end is not where the next piece begins
    s.doc = whole;
    let ObjectData::Mesh(n) = s.doc.objects["wall"].data.clone() else { panic!() };
    s.doc.mesh_mut(&n).unwrap().positions.make_mut().iter_mut().filter(|p| p.x > 0.9).for_each(|p| p.x -= 0.05);
    let w = holes(&mut s, "wall");
    assert!(w.len() == 1 && w[0].contains("shows through holes"), "{w:?}");
}

/// A door that was given no movement would be a wall in the game.
#[test]
fn a_door_that_cannot_open_says_so() {
    let to = std::env::temp_dir().join(format!("genga-door-{}", std::process::id()));
    let mut s = Session::with(Doc::empty());
    call(&mut s, "recipe.run", json!({ "name": "Door", "as": "Src" }));
    call(&mut s, "asset.finish", json!({ "objects": "Src", "name": "door", "pivot": "origin", "texture": 64 }));
    let out = json!({ "object": "door", "path": to, "preview": false });
    let told = |r: &Value| r["notes"].to_string().contains("asset.move");
    assert!(told(&call(&mut s, "asset.export", out.clone())));
    call(&mut s, "asset.move", json!({ "object": "door" }));
    assert!(!told(&call(&mut s, "asset.export", out)));
    let _ = std::fs::remove_dir_all(&to);
}

/// Whoever walks in a game climbs a ramp but no steps: everything with steps brings one that begins on the ground.
#[test]
fn steps_have_a_ramp() {
    let to = std::env::temp_dir().join(format!("genga-ramp-{}", std::process::id()));
    for (recipe, inputs, solids) in [("Stairs", json!({ "steps": 4 }), "3 convex solids"), ("Stairs", json!({ "steps": 4, "style": "open", "railing": false }), "1 convex solid"), ("Stairs", json!({ "steps": 4, "style": "spiral" }), "9 convex solids"), ("House", json!({}), "7 convex solids"), ("Village Kit", json!({ "piece": "stairs" }), "1 convex solid"), ("Dungeon Kit", json!({ "piece": "stairs" }), "1 convex solid")] {
        let mut s = Session::with(Doc::empty());
        call(&mut s, "recipe.run", json!({ "name": recipe, "as": "Src", "inputs": inputs }));
        call(&mut s, "asset.finish", json!({ "objects": "Src", "name": "it", "pivot": "origin", "texture": 256 }));
        let r = call(&mut s, "asset.export", json!({ "object": "it", "path": to, "preview": false }));
        assert_eq!(r["collision"], solids, "{recipe} {inputs}");
        // the lowest slope that is no floor
        let ramp = s.doc.objects.keys().filter(|n| n.starts_with("it_collision")).map(|n| mesh(&s, n)).filter(|m| m.bounds().min.z.abs() < 1e-3).any(|m| {
            (0..m.face_count()).any(|f| { let n = m.face_normal_raw(f).normalize_or_zero(); (0.7..0.99).contains(&n.z) && m.face_verts(f).iter().any(|v| m.positions[*v as usize].z.abs() < 1e-3) })
        });
        assert!(ramp, "{recipe} {inputs}: no ramp from the ground");
    }
    let _ = std::fs::remove_dir_all(&to);
}

/// Two kits in one scene: each room is built of its own pieces, and nobody guesses which kit is meant.
#[test]
fn two_kits_stay_apart() {
    let mut s = Session::with(Doc::empty());
    for r in ["Dungeon Kit", "Village Kit"] {
        call(&mut s, "kit.make", json!({ "recipe": r, "pieces": ["wall", "floor", "corner_in"], "texture": 128 }));
    }
    let plan = json!(["####", "#..#", "####"]);
    let to = std::env::temp_dir().join(format!("genga-two-kits-{}", std::process::id()));
    for (op, p) in [("kit.build", json!({ "plan": plan })), ("kit.export", json!({ "path": to }))] {
        let e = err(&mut s, op, p);
        assert!(e.contains("there are 2 kits, dungeon and village: say which with `kit`"), "{op}: {e}");
    }
    let e = err(&mut s, "kit.build", json!({ "plan": plan, "kit": "castle" }));
    assert!(e.contains("dungeon") && e.contains("village"), "{e}");
    for (kit, room) in [("village", "House"), ("dungeon", "Cell")] {
        call(&mut s, "kit.build", json!({ "plan": plan, "kit": kit, "name": room }));
        let own: std::collections::BTreeSet<String> = s.doc.objects.iter().filter(|(_, o)| o.props.get("kit_piece").is_some_and(|p| p[0] == kit)).filter_map(|(_, o)| o.data.name().map(String::from)).collect();
        let used: std::collections::BTreeSet<String> = s.doc.with_descendants(room).iter().filter_map(|n| match &s.doc.objects[n].data { ObjectData::Mesh(m) => Some(m.clone()), _ => None }).collect();
        assert!(!used.is_empty() && used.is_subset(&own), "{room} of {kit} uses {used:?}, its pieces are {own:?}");
    }
    // each is written with its own rooms only
    let r = call(&mut s, "kit.export", json!({ "path": to, "kit": "village" }));
    assert_eq!(r["rooms"], json!(["House"]));
    std::fs::remove_dir_all(to).unwrap();
}

#[test]
fn loft_has_exact_sizes() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "mesh.loft", json!({ "name": "Post", "outline": "square", "sections": [[0, 0.2, 0.1], [1, 0.2, 0.1]] }));
    let m = mesh(&s, "Post");
    m.validate().unwrap();
    assert_eq!((m.face_count(), m.positions.len()), (6, 8));
    assert!((m.bounds().size() - vec3(0.2, 0.1, 1.0)).length() < 1e-6);
    // a ring: x of the outline points away from the middle, y up, wherever it starts
    for start in [0.0f32, 13.0, 200.0] {
        let ring: Vec<Value> = (0..24).map(|i| { let a = (start + i as f32 * 15.0).to_radians(); json!({ "at": [a.cos(), a.sin(), 0] }) }).collect();
        call(&mut s, "mesh.loft", json!({ "name": "Hoop", "closed": true, "sections": ring, "outline": [[0, -0.2], [0.1, -0.2], [0.05, 0.2], [0, 0.2]] }));
        let name = s.doc.objects.keys().next_back().unwrap().clone();
        let m = mesh(&s, &name);
        m.validate().unwrap();
        for p in m.positions.iter() {
            let r = p.truncate().length();
            assert!((p.z.abs() - 0.2).abs() < 1e-5 && (r - 1.0).abs().min((r - if p.z > 0.0 { 1.05 } else { 1.1 }).abs()) < 1e-5, "{p}");
        }
        for f in 0..m.face_count() {
            let (c, n) = (m.face_center(f), m.face_normal_raw(f).normalize());
            if c.truncate().length() < 0.995 { assert!(n.dot(c.with_z(0.0)) < 0.0, "faces look out of the solid") }
        }
    }
    assert!(err(&mut s, "mesh.loft", json!({ "sections": [[0, 1]] })).contains("at least 2"));
}

#[test]
fn wear_can_be_taken_off_again() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box" }));
    call(&mut s, "material.add", json!({ "name": "Paint", "preset": "paint", "objects": "Box" }));
    let new = s.doc.materials["Paint"].node_tree.clone();
    let r = call(&mut s, "material.wear", json!({ "objects": "Box", "amount": 0.7 }));
    assert_eq!(r["materials"]["Paint"]["like"], "paint");
    assert!(s.doc.materials["Paint"].node_tree.nodes.len() > new.nodes.len() + 10);
    // single values are remembered, and wearing twice is not twice the nodes
    let n = s.doc.materials["Paint"].node_tree.nodes.len();
    call(&mut s, "material.wear", json!({ "material": "Paint", "seed": 3 }));
    assert_eq!(s.doc.materials["Paint"].node_tree.nodes.len(), n);
    call(&mut s, "material.wear", json!({ "material": "Paint", "amount": 0 }));
    let old = &s.doc.materials["Paint"].node_tree;
    assert_eq!(old.nodes.keys().collect::<IndexSet<_>>(), new.nodes.keys().collect::<IndexSet<_>>());
    assert_eq!(old.links.len(), new.links.len());
    assert!(err(&mut s, "material.wear", json!({ "material": "Paint", "amount": 3 })).contains("0 to 1"));
}

#[test]
fn a_model_becomes_one_asset() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "recipe.run", json!({ "name": "Treasure Chest", "as": "Model" }));
    let before = s.doc.objects.len();
    let p = json!({ "objects": "Model", "name": "chest", "texture": 256 });
    let r = call(&mut s, "asset.finish", p.clone());
    assert_eq!((&r["object"], &r["parts"][0]), (&json!("chest"), &json!("lid")));
    let all = s.doc.with_descendants("chest");
    let mut materials = IndexSet::new();
    let mut triangles = 0;
    for n in all.iter().filter(|n| !n.contains("_collision")) {
        let m = mesh(&s, n);
        m.validate().unwrap();
        materials.extend(m.materials.iter().flatten().cloned());
        triangles += m.tri_count();
        let uv = m.uv_maps.first().unwrap();
        assert!(uv.data.iter().all(|u| u.min_element() >= 0.0 && u.max_element() <= 1.0), "{n}");
    }
    assert_eq!(materials.len(), 1);
    assert!((300..2000).contains(&triangles), "{triangles}");
    let bumps = all.iter().filter(|n| n.contains("_collision")).count();
    assert!((2..=5).contains(&bumps), "{bumps}");
    // the lid turns about its own hinge, and it says so
    assert_eq!(s.doc.objects["lid"].props["joint"], "hinge");
    let b = s.bounds("chest").unwrap();
    assert!(b.min.z.abs() < 1e-3 && b.center().truncate().length() < 0.05, "{b:?}");
    // once more: the same names, nothing doubled
    let (objects, images) = (s.doc.objects.len(), s.doc.images.len());
    assert!(objects > before);
    let mut p = p;
    p["wear"] = json!(0.8);
    call(&mut s, "asset.finish", p);
    assert_eq!((s.doc.objects.len(), s.doc.images.len()), (objects, images));
}

#[test]
fn a_piece_in_the_air_is_reported() {
    let mut s = Session::with(Doc::empty());
    for (n, z) in [("Foot", 0.5), ("Top", 1.499), ("Lamp", 2.498)] { call(&mut s, "object.add", json!({ "type": "cube", "name": n, "size": 1, "location": [0, 0, z] })); }
    let r = s.call("asset.finish", json!({ "objects": ["Foot", "Top", "Lamp"], "name": "stack", "texture": 64 })).unwrap();
    assert!(!r.warnings.iter().any(|w| w.contains("touches nothing")), "{:?}", r.warnings);
    call(&mut s, "object.transform", json!({ "objects": "Lamp", "location": [0, 0, 2.6] }));
    let r = s.call("asset.finish", json!({ "objects": ["Foot", "Top", "Lamp"], "name": "stack", "texture": 64 })).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("\"Lamp\" touches nothing: 101.0 mm")), "{:?}", r.warnings);
}

/// Makes these pieces of a kit. Where one ends on one side the next one goes on: the same points within a tenth of a millimetre.
fn kit_that_fits(recipe: &str, kit: &str, pieces: &[&str]) -> Session {
    let mut s = Session::with(Doc::empty());
    let r = call(&mut s, "kit.make", json!({ "recipe": recipe, "texture": 256, "pieces": pieces }));
    let end = |s: &Session, piece: &str, axis: usize, side: f32| -> Vec<Vec3> {
        let other = |p: Vec3| { let mut p = p; p[axis] = 0.0; p };
        mesh(s, &format!("{kit}_{piece}")).positions.iter().filter(|p| (p[axis] - side).abs() < 1e-4).map(|p| other(*p)).collect()
    };
    let fits = |a: &[Vec3], b: &[Vec3], what: &str| {
        assert!(a.len() >= 4, "{what} has {} points at its end", a.len());
        for (a, b) in [(a, b), (b, a)] {
            for p in a { assert!(b.iter().any(|q| q.distance(*p) < 1e-4), "{what}: nothing meets {p}") }
        }
    };
    let (walls, others): (Vec<&str>, Vec<&str>) = pieces.iter().partition(|p| p.starts_with("wall"));
    for a in &walls { for b in &walls { fits(&end(&s, a, 0, 1.0), &end(&s, b, 0, -1.0), &format!("{kit} {a} and {b}")) } }
    for piece in others { fits(&end(&s, piece, 0, 1.0), &end(&s, piece, 0, -1.0), &format!("{kit} {piece}")) }
    fits(&end(&s, "floor", 1, 1.0), &end(&s, "floor", 1, -1.0), "floor north and south");
    for (n, a) in r["assets"].as_object().unwrap() {
        let t = a["triangles"].as_u64().unwrap();
        // a door is a frame and a leaf
        let most = if n.ends_with("_door") { 1100 } else { 900 };
        assert!((8..=most).contains(&t), "{n} has {t} triangles");
    }
    s
}

#[test]
fn a_kit_fits_and_becomes_a_room() {
    let mut s = kit_that_fits("Dungeon Kit", "dungeon", &["wall", "wall_window", "wall_door", "wall_arch", "floor", "railing", "beam"]);
    let r = s.call("kit.build", json!({ "plan": ["#####", "#.D.#", "#####"], "name": "Hall" })).unwrap();
    assert!(r.warnings.iter().any(|n| n.contains("corner_in")), "{:?}", r.warnings);
    assert_eq!((&r.result["pieces"]["floor"], &r.result["pieces"]["wall_door"]), (&json!(3), &json!(1)));
    let to = std::env::temp_dir().join(format!("genga-kit-{}", std::process::id()));
    let r = call(&mut s, "kit.export", json!({ "path": to }));
    assert_eq!(r["rooms"], json!(["Hall"]));
    let text = std::fs::read_to_string(to.join("hall.tscn")).unwrap();
    assert!(text.contains("type=\"GridMap\"") && text.contains("Door1"));
    let library = std::fs::read_to_string(to.join("dungeon_library.tres")).unwrap();
    assert_eq!(library.matches("type=\"ArrayMesh\"").count(), 7);
    // two sets of textures; the stone of a wall is in one
    assert_eq!(library.matches("type=\"Material\"").count(), 2);
    assert_eq!(mesh(&s, "dungeon_wall").materials.len(), 1);
    std::fs::remove_dir_all(to).unwrap();
}

#[test]
fn another_kit_fits_too() {
    let mut s = kit_that_fits("Village Kit", "village", &["wall", "wall_window", "wall_door", "wall_arch", "floor", "roof", "ridge", "eave"]);
    let e = err(&mut s, "kit.build", json!({ "plan": ["...", "...", "..."], "roof": true }));
    assert!(e.contains("even number"), "{e}");
    let r = s.call("kit.build", json!({ "plan": ["##W###", "#....#", "#....W", "######"], "name": "House", "roof": true })).unwrap();
    let count = |p: &str| r.result["pieces"][p].as_u64().unwrap_or(0);
    assert_eq!((count("floor"), count("wall") + count("wall_window"), count("roof"), count("ridge"), count("eave")), (8, 12, 8, 4, 8));
    assert_eq!(count("wall_window"), 2);
    // two rows of slopes over 4 m: the ridge is half a storey above the walls
    let top = s.bounds("House").unwrap().max.z;
    assert!((4.5..5.0).contains(&top), "{top}");
}

/// Folder for one test; `GENGA_KEEP=<folder>` keeps the files, to look at them in Godot.
fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::var("GENGA_KEEP").map_or_else(|_| std::env::temp_dir().join(format!("genga-game-{}", std::process::id())), std::path::PathBuf::from).join(name);
    _ = std::fs::remove_dir_all(&d);
    d
}
fn glb(p: std::path::PathBuf) -> Value {
    let b = std::fs::read(p).unwrap();
    let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&b[20..20 + n]).unwrap()
}
fn below(s: &Session, n: &str) -> Vec<String> {
    s.doc.with_descendants(n).into_iter().skip(1).collect()
}

#[test]
fn a_lantern_shines_in_the_game() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "recipe.run", json!({ "name": "Lantern", "as": "Lamp" }));
    let r = call(&mut s, "asset.finish", json!({ "objects": "Lamp", "name": "lantern", "texture": 256 }));
    assert_eq!(r["lights"], 1, "{r}");
    assert!(r["triangles"].as_u64().unwrap() <= 2500, "36 cm: {}", r["triangles"]);
    let tree = &s.doc.materials["lantern"].node_tree;
    let strength = tree.nodes[&tree.main_shader().unwrap()].inputs["Emission Strength"].as_f32();
    let glow = &s.doc.materials["Lantern Glow"].node_tree;
    let wanted = glow.nodes.values().find_map(|n| n.inputs.get("Strength").or(n.inputs.get("Emission Strength")).map(|v| v.as_f32())).unwrap();
    assert!(wanted > 1.0 && (strength / wanted - 1.0).abs() < 0.02, "{strength} of {wanted}");
    let dir = folder("lantern");
    let r = s.call("asset.export", json!({ "object": "lantern", "path": dir, "preview": false })).unwrap();
    assert!(!format!("{:?}{}", r.warnings, r.result).contains("Thickness"), "{:?} {}", r.warnings, r.result);
    let j = glb(dir.join("lantern.glb"));
    assert!((j["materials"][0]["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"].as_f64().unwrap() as f32 / wanted - 1.0).abs() < 0.02);
    // one light, in the scene: a second one in the model would shine twice
    let scene = std::fs::read_to_string(dir.join("lantern.tscn")).unwrap();
    assert!(scene.matches("type=\"OmniLight3D\"").count() == 1 && scene.contains("light_energy = 0.") && scene.contains("omni_range = "), "{scene}");
    assert!(j["extensions"]["KHR_lights_punctual"].is_null());
    assert_eq!(r.result["lights"][0]["node"], "Light");
    // without a scene it is in the model
    let web = folder("lantern_web");
    call(&mut s, "asset.export", json!({ "object": "lantern", "path": web, "engine": "web", "preview": false }));
    let j = glb(web.join("lantern_web.glb"));
    assert_eq!(j["extensions"]["KHR_lights_punctual"]["lights"].as_array().unwrap().len(), 1);
    assert!(j["extensions"]["KHR_lights_punctual"]["lights"][0]["intensity"].as_f64().unwrap() < 5.0);
    // the shade of a street lamp keeps all its lamps, and one can leave them out
    call(&mut s, "recipe.run", json!({ "name": "Torch", "as": "Dark", "light": false }));
    assert!(call(&mut s, "asset.finish", json!({ "objects": "Dark", "name": "torch", "texture": 64 }))["lights"].is_null());
}

#[test]
fn a_new_version_takes_the_old_place() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Table", "size": [2, 1, 0.75], "location": [0, 0, 0.375] }));
    call(&mut s, "recipe.run", json!({ "name": "Lantern", "as": "Model", "location": [5, 5, 0] }));
    let p = json!({ "objects": "Model", "name": "lamp", "texture": 64 });
    call(&mut s, "asset.finish", p.clone());
    call(&mut s, "object.transform", json!({ "objects": "lamp", "location": [0.5, 0.1, 0.75], "rotation": [0, 0, 30] }));
    call(&mut s, "object.parent", json!({ "objects": "lamp", "parent": "Table" }));
    let twin = call(&mut s, "object.duplicate", json!({ "objects": "lamp", "linked": true, "offset": [-0.6, 0, 0] }));
    let twin = twin["objects"][0]["name"].as_str().or(twin["objects"][0].as_str()).map(String::from).unwrap_or_else(|| "lamp.001".into());
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Moth", "size": 0.02, "location": [0.5, 0.3, 1.0] }));
    call(&mut s, "object.parent", json!({ "objects": "Moth", "parent": "lamp" }));
    let places = |s: &mut Session| ["lamp", &*twin, "Moth"].map(|n| s.matrix_world(n).unwrap());
    let (before, count) = (places(&mut s), s.doc.objects.len());
    let mut p = p;
    p["wear"] = json!(0.9);
    call(&mut s, "asset.finish", p.clone());
    let images = s.doc.images.len();
    call(&mut s, "asset.finish", p);
    for (a, b) in before.iter().zip(places(&mut s)) { assert!(a.abs_diff_eq(b, 1e-4), "{a} {b}") }
    assert_eq!((s.doc.objects.len(), s.doc.images.len()), (count, images));
    assert_eq!((s.doc.objects["lamp"].parent.as_deref(), s.doc.objects["Moth"].parent.as_deref()), (Some("Table"), Some("lamp")));
    // the copy has the same new shape, its material is there, and it has a light and a shape of its own
    assert_eq!(s.doc.objects["lamp"].data, s.doc.objects[&*twin].data);
    let m = mesh(&s, &twin).materials[0].clone().unwrap();
    assert!(s.doc.materials.contains_key(&m), "{m}");
    let kinds = |s: &Session, n: &str| { let b = below(s, n); (b.iter().filter(|n| matches!(s.doc.objects[*n].data, ObjectData::Light(_))).count(), b.iter().filter(|n| n.contains("_collision")).count()) };
    assert_eq!(kinds(&s, &twin), kinds(&s, "lamp"));
    assert!(kinds(&s, "lamp").0 == 1 && kinds(&s, "lamp").1 >= 1);
    // deleted, it leaves nothing invisible behind; what somebody else hung on it stays
    let own: Vec<String> = below(&s, "lamp").into_iter().filter(|n| n != "Moth").collect();
    call(&mut s, "object.delete", json!({ "objects": "lamp" }));
    assert!(own.iter().all(|n| !s.doc.objects.contains_key(n)) && s.doc.objects.contains_key("Moth") && s.doc.objects.contains_key(&twin));
}

#[test]
fn things_that_stand_together_are_one_scene() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "recipe.run", json!({ "name": "Table", "as": "Table Model" }));
    call(&mut s, "asset.finish", json!({ "objects": "Table Model", "name": "table", "texture": 256 }));
    let top = s.bounds("table").unwrap().max.z;
    call(&mut s, "recipe.run", json!({ "name": "Mug", "as": "Mug Model" }));
    let r = call(&mut s, "asset.finish", json!({ "objects": "Mug Model", "name": "mug", "texture": 256 }));
    assert!(r["triangles"].as_u64().unwrap() <= 1200, "{}", r["triangles"]);
    call(&mut s, "object.transform", json!({ "objects": "mug", "rotation": [0, 0, 40] }));
    call(&mut s, "place.on", json!({ "objects": "mug", "target": "table", "at": [0.3, 0.05], "surface": true }));
    call(&mut s, "object.parent", json!({ "objects": "mug", "parent": "table" }));
    call(&mut s, "object.duplicate", json!({ "objects": "mug", "linked": true, "offset": [-0.55, -0.1, 0] }));
    call(&mut s, "recipe.run", json!({ "name": "Lantern", "as": "Lamp Model" }));
    call(&mut s, "asset.finish", json!({ "objects": "Lamp Model", "name": "lantern", "texture": 512 }));
    call(&mut s, "place.on", json!({ "objects": "lantern", "target": "table", "at": [0.02, 0.1], "surface": true }));
    // a mug on a table is where it belongs, one above it is not
    let ground = |s: &mut Session, n: &str| { let r = call(s, "asset.check", json!({ "object": n })); r["wrong"].as_array().unwrap().iter().find(|w| w["check"] == "ground").map(|w| w.to_string()) };
    assert_eq!((ground(&mut s, "mug"), ground(&mut s, "lantern")), (None, None));
    call(&mut s, "object.transform", json!({ "objects": "lantern", "move": [0, 0, 0.01] }));
    let w = ground(&mut s, "lantern").unwrap();
    assert!(w.contains("hangs 10.0 mm above") && w.contains("table"), "{w}");
    // a thing that hangs on the table falls on the table, not on itself
    let z = s.bounds("mug").unwrap().min.z;
    call(&mut s, "object.transform", json!({ "objects": "mug", "move": [0, 0, 0.01] }));
    call(&mut s, "place.drop", json!({ "objects": "mug" }));
    assert!((s.bounds("mug").unwrap().min.z - z).abs() < 1e-3);
    call(&mut s, "object.transform", json!({ "objects": "lantern", "move": [0, 0, -0.01] }));
    call(&mut s, "object.transform", json!({ "objects": "lantern", "move": [0, 0, 0.1] }));
    assert!(ground(&mut s, "lantern").unwrap().contains("above the ground"));
    call(&mut s, "object.transform", json!({ "objects": "lantern", "move": [0, 0, -0.1] }));

    let before = s.doc.clone();
    let dir = folder("corner");
    let r = call(&mut s, "asset.export", json!({ "objects": ["table", "mug", "mug.001", "lantern"], "path": dir, "preview": std::env::var("GENGA_KEEP").is_ok() }));
    assert_eq!(s.doc.objects, before.objects, "the open document stays as it was");
    assert_eq!((r["places"].as_u64(), r["things"].as_array().unwrap().len()), (Some(4), 3), "{r}");
    let scene = std::fs::read_to_string(dir.join("corner.tscn")).unwrap();
    assert!(scene.matches("path=\"mug.tscn\"").count() == 1 && scene.matches("ExtResource(\"mug\")").count() == 2, "{scene}");
    let at = s.matrix_world("mug").unwrap().translation;
    let line = scene.lines().skip_while(|l| !l.contains("name=\"mug\"")).nth(1).unwrap();
    let v: Vec<f32> = line.trim_start_matches("transform = Transform3D(").trim_end_matches(')').split(", ").map(|x| x.parse().unwrap()).collect();
    assert!((v[9] - at.x).abs() < 1e-3 && (v[10] - at.z).abs() < 1e-3 && (v[11] + at.y).abs() < 1e-3 && (at.z - top).abs() < 0.02, "{line}");
    // the mugs hang on the table here, and are not in its file twice
    let names = |f: &str| glb(dir.join(f))["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(!names("table.glb").iter().any(|n| n.contains("mug")), "{:?}", names("table.glb"));
    assert!(std::fs::read_to_string(dir.join("lantern.tscn")).unwrap().contains("OmniLight3D"));
    assert!(std::fs::read_to_string(dir.join("README.txt")).unwrap().contains("Drag corner.tscn") && r["next"].as_str().unwrap().contains("corner.tscn"));
    assert!(err(&mut s, "asset.export", json!({ "objects": ["table", "mug"], "path": dir, "engine": "unity" })).contains("once for each thing"));
}

/// A car of many small pieces needs more triangles than a thing of its size usually gets, or it is crushed.
#[test]
fn a_car_keeps_its_shape() {
    let mut s = Session::with(Doc::empty());
    s.call("recipe.run", json!({ "name": "Car" })).unwrap();
    let r = s.call("asset.finish", json!({ "objects": "Car", "name": "car", "texture": 256 })).unwrap();
    let n = r.result["triangles"].as_u64().unwrap();
    assert!((5000..=16_000).contains(&n) && r.warnings.iter().any(|n| n.contains("lost its shape")) && !r.warnings.iter().any(|n| n.contains("more than asked")), "{n} {:?}", r.warnings);
    let b = mesh(&s, "car").bounds();
    assert!((b.size() - vec3(2.01, 4.05, 1.45)).abs().max_element() < 0.03 && b.min.z.abs() < 0.01, "{b:?}");
}

/// Triangles of a finished mesh by material.
fn by_material(m: &Mesh) -> IndexMap<String, usize> {
    let mut r = IndexMap::new();
    for f in 0..m.face_count() { *r.entry(m.materials[m.material_of(f) as usize].clone().unwrap()).or_default() += m.face_verts(f).len() - 2 }
    r
}

#[test]
fn glass_is_a_material_of_its_own() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "recipe.run", json!({ "name": "Window", "as": "Src" }));
    let p = json!({ "objects": "Src", "name": "window", "texture": 256 });
    let r = call(&mut s, "asset.finish", p.clone());
    assert_eq!((r["material"].as_str(), r["glass"].as_str()), (Some("window"), Some("window glass")), "{r}");
    let m = mesh(&s, "window").clone();
    m.validate().unwrap();
    let count = by_material(&m);
    assert_eq!(count.keys().collect::<Vec<_>>(), ["window", "window glass"]);
    // both sides of the pane, and nothing of its rim inside the frame
    assert_eq!(count["window glass"], 4, "{count:?}");
    let glass = |s: &Session, k: &str| { let t = &s.doc.materials["window glass"].node_tree; t.nodes[&t.main_shader().unwrap()].inputs[k].as_f32() };
    assert!(glass(&s, "Transmission Weight") == 1.0 && glass(&s, "Metallic") == 0.0 && glass(&s, "Roughness") < 0.1);
    // light has to leave the pane on the other side again
    assert!(!s.doc.materials["window glass"].use_backface_culling);
    // one colour is a number and no picture
    assert!(!s.doc.images.keys().any(|i| i.starts_with("window glass color")), "{:?}", s.doc.images.keys());
    let r = call(&mut s, "asset.check", json!({ "object": "window" }));
    assert!(!r["wrong"].as_array().unwrap().iter().any(|w| ["material", "hidden", "holes"].contains(&w["check"].as_str().unwrap())), "{}", r["wrong"]);
    assert!(r["model"]["glass"].as_str().unwrap().contains("window glass"));
    // a second time: nothing is left behind
    let (materials, images) = (s.doc.materials.len(), s.doc.images.len());
    call(&mut s, "asset.finish", p);
    assert_eq!((s.doc.materials.len(), s.doc.images.len()), (materials, images));
    let r = call(&mut s, "mesh.lod", json!({ "object": "window", "ratios": [0.5] }));
    assert_eq!(by_material(&mesh(&s, r["levels"][1]["object"].as_str().unwrap()))["window glass"], 4);

    let look = |engine: &str, file: &str, s: &mut Session| {
        let dir = folder(file);
        call(s, "asset.export", json!({ "object": "window", "path": dir, "engine": engine, "preview": false }));
        let j = glb(dir.join(format!("{file}.glb")));
        assert_eq!(j["meshes"][0]["primitives"].as_array().unwrap().len(), 2);
        let scene = std::fs::read_to_string(dir.join(format!("{file}.tscn"))).unwrap_or_default();
        (j["materials"].as_array().unwrap().iter().find(|m| m["name"] == "window glass").unwrap().clone(), scene)
    };
    let (m, scene) = look("godot", "window", &mut s);
    let a = m["pbrMetallicRoughness"]["baseColorFactor"][3].as_f64().unwrap();
    assert!(m["alphaMode"] == "BLEND" && (0.1..0.3).contains(&a) && m["pbrMetallicRoughness"]["metallicFactor"] == 0 && m["doubleSided"] != true && m["extensions"]["KHR_materials_transmission"].is_null(), "{m}");
    // a white film in the sun lies like milk on what is behind it: little colour, and the reflections in full
    assert!(m["pbrMetallicRoughness"]["baseColorFactor"][1].as_f64().unwrap() < 0.35, "{m}");
    let paint: Vec<f64> = scene.split("albedo_color = Color(").nth(1).unwrap().split(')').next().unwrap().split(", ").map(|v| v.parse().unwrap()).collect();
    assert!(scene.contains("blend_mode = 4") && paint[1] < 0.35 && (paint[3] - a).abs() < 1e-3, "{paint:?}");
    // Godot would give the material of the .glb a solid shadow, and no sun came in
    assert!(scene.contains("transparency = 1") && scene.contains("parent=\"Model\"]\nsurface_material_override/1 = SubResource"), "{scene}");
    assert!(look("web", "window_web", &mut s).0["extensions"]["KHR_materials_transmission"]["transmissionFactor"] == 1.0);
    assert_eq!(glass(&s, "Transmission Weight"), 1.0, "the open document stays as it was");
    // used glass has a picture, and that says how clear it is
    call(&mut s, "recipe.run", json!({ "name": "Potion", "as": "Bottle" }));
    call(&mut s, "asset.finish", json!({ "objects": "Bottle", "name": "potion", "texture": 256 }));
    let dir = folder("potion");
    call(&mut s, "asset.export", json!({ "object": "potion", "path": dir, "preview": false }));
    let m = glb(dir.join("potion.glb"))["materials"].as_array().unwrap().iter().find(|m| m["name"] == "potion glass").unwrap().clone();
    assert!(m["alphaMode"] == "BLEND" && m["pbrMetallicRoughness"]["baseColorTexture"].is_object(), "{m}");
    let scene = std::fs::read_to_string(dir.join("potion.tscn")).unwrap();
    let picture = scene.lines().find(|l| l.contains("Texture2D") && l.contains("clear")).and_then(|l| l.split('"').nth(3)).unwrap();
    assert!(scene.contains("transparency = 1") && scene.contains("albedo_texture = ExtResource") && dir.join(picture).is_file(), "{scene}");
    // and in the .fbx for the other engines, as a number and as a picture
    for (thing, clear) in [("window", Some(0.1..0.3)), ("potion", None)] {
        let file = format!("{thing}_unity");
        let dir = folder(&file);
        call(&mut s, "asset.export", json!({ "object": thing, "path": dir, "engine": "unity", "preview": false }));
        let mut back = Session::with(Doc::empty());
        call(&mut back, "file.import", json!({ "path": dir.join(format!("{file}.fbx")) }));
        let t = &back.doc.materials[&format!("{thing} glass")].node_tree;
        let shader = t.main_shader().unwrap();
        match clear {
            Some(c) => assert!(c.contains(&t.nodes[&shader].inputs["Alpha"].as_f32()), "{:?}", t.nodes[&shader].inputs["Alpha"]),
            None => assert!(t.input_link(&shader, "Alpha").is_some()),
        }
    }
}

#[test]
fn one_sees_through_glass() {
    let made = |preset: &str| {
        let mut s = Session::with(Doc::empty());
        call(&mut s, "material.add", json!({ "name": "Case", "preset": preset, "color": "#d0e8f0" }));
        call(&mut s, "object.add", json!({ "type": "cube", "name": "Case", "size": [0.3, 0.3, 0.4], "location": [0, 0, 0.2], "material": "Case" }));
        call(&mut s, "object.add", json!({ "type": "sphere", "name": "Pearl", "size": 0.1, "location": [0, 0, 0.2], "color": "#ff2020" }));
        let r = call(&mut s, "asset.finish", json!({ "objects": ["Case", "Pearl"], "name": "thing", "texture": 256 }));
        (by_material(&mesh(&s, "thing")), r["glass"].is_string(), s)
    };
    let (solid, glass, _) = made("matte");
    assert!(!glass && solid.len() == 1 && solid["thing"] <= 12, "{solid:?}");
    let (clear, glass, s) = made("glass");
    assert!(glass && clear["thing glass"] <= 12 && clear["thing"] > 300, "{clear:?}");
    // the pearl is red, and the glass before it throws no shade on it
    let picture = |n: &str| image::load_from_memory(&s.doc.images[n].packed).unwrap().to_rgb8();
    // without the empty parts
    let mean = |n: &str, k: usize| { let l: Vec<f32> = picture(n).pixels().filter(|p| p.0.iter().any(|v| *v > 8)).map(|p| p[k] as f32).collect(); l.iter().sum::<f32>() / l.len() as f32 };
    assert!(mean("thing color", 0) > 150.0 && mean("thing color", 1) < 60.0 && mean("thing ao", 0) > 200.0, "{} {} {}", mean("thing color", 0), mean("thing color", 1), mean("thing ao", 0));
    // mesh.repair looks through it as well
    for (preset, stays) in [("matte", false), ("glass", true)] {
        let mut s = Session::with(Doc::empty());
        call(&mut s, "material.add", json!({ "name": "Case", "preset": preset }));
        call(&mut s, "object.add", json!({ "type": "cube", "name": "Case", "size": [0.3, 0.3, 0.4], "material": "Case" }));
        call(&mut s, "object.add", json!({ "type": "sphere", "name": "Pearl", "size": 0.1, "color": "#ff2020" }));
        call(&mut s, "object.join", json!({ "objects": ["Case", "Pearl"] }));
        call(&mut s, "mesh.repair", json!({ "object": "Case", "hidden": true, "crumbs": 0 }));
        assert_eq!(mesh(&s, "Case").face_count() > 6, stays, "{preset}");
    }
}
