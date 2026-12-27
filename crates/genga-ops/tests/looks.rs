//! Materials and node trees.

use genga_core::*;
use genga_ops::Session;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn shader(s: &Session, m: &str) -> Node {
    let t = &s.doc.material(m).unwrap().node_tree;
    t.nodes[&t.main_shader().unwrap()].clone()
}

#[test]
fn every_preset_builds_and_survives_a_file() {
    let mut s = Session::new();
    let all = call(&mut s, "material.presets", json!({}));
    let all: Vec<&String> = all.as_object().unwrap().keys().collect();
    assert!(all.len() >= 50, "{}", all.len());
    for p in &all {
        let r = s.call("material.add", json!({ "preset": p, "name": p, "scale": 2 })).unwrap_or_else(|e| panic!("{p}: {e}"));
        assert!(r.warnings.is_empty(), "{p}: {:?}", r.warnings);
        let t = &s.doc.material(p).unwrap().node_tree;
        // no loose ends
        let mut u = t.clone();
        u.prune();
        assert_eq!(u.nodes.len(), t.nodes.len(), "{p} has unused nodes");
        // other colours reach the picture
        let tinted = format!("{p} green");
        s.call("material.add", json!({ "preset": p, "name": tinted, "color": "#00ff00" })).unwrap();
        assert_ne!(s.doc.material(p).unwrap().node_tree, s.doc.material(&tinted).unwrap().node_tree, "{p} ignores color");
    }
    let back = file::from_str(&file::to_string(&s.doc).unwrap()).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(back.doc.materials, s.doc.materials);
}

#[test]
fn friendly_input_names() {
    let mut s = Session::new();
    call(&mut s, "material.add", json!({ "name": "M", "color": "#ff0000", "roughness": 0.1, "transmission": 1, "emission": "white", "inputs": { "clearcoat": 0.5, "Coat Roughness": 0.2, "ior": 1.33 }, "objects": "Cube" }));
    let n = shader(&s, "M");
    for (k, v) in [("Roughness", 0.1), ("Transmission Weight", 1.0), ("Emission Strength", 1.0), ("Coat Weight", 0.5), ("Coat Roughness", 0.2), ("IOR", 1.33)] {
        assert!((n.inputs[k].as_f32() - v).abs() < 1e-6, "{k}: {:?}", n.inputs[k]);
    }
    assert_eq!(n.inputs["Base Color"].as_rgba(), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(s.doc.mesh_of("Cube").unwrap().materials, vec![Some("M".to_string())]);
    let e = err(&mut s, "material.set", json!({ "material": "M", "inputs": { "shininess": 1 } }));
    assert!(e.contains("Roughness"), "{e}");
    let i = call(&mut s, "material.info", json!({ "material": "M" }));
    assert_eq!((&i["used_by"][0], &i["inputs"]["Base Color"]), (&json!("Cube"), &json!("#ff0000")));
}

#[test]
fn setting_a_linked_input_unplugs_it() {
    let mut s = Session::new();
    call(&mut s, "material.add", json!({ "name": "W", "preset": "wood" }));
    let r = s.call("material.set", json!({ "material": "W", "color": "#336699" })).unwrap();
    assert!(r.warnings[0].contains("Base Color"), "{:?}", r.warnings);
    let t = &s.doc.material("W").unwrap().node_tree;
    assert!(t.input_link(&t.main_shader().unwrap(), "Base Color").is_none());
}

#[test]
fn toon_keeps_colour_texture_and_glow() {
    let mut s = Session::new();
    call(&mut s, "material.add", json!({ "name": "A", "color": "#e08060", "emission": "#00ff00", "emission_strength": 2, "objects": "Cube" }));
    call(&mut s, "node.add", json!({ "owner": "A", "type": "Checker Texture", "to": ["Color", "Principled BSDF", "Base Color"] }));
    call(&mut s, "material.toon", json!({ "objects": "Cube", "rim": "white" }));
    let t = &s.doc.material("A").unwrap().node_tree;
    let k = t.main_shader().unwrap();
    assert_eq!(t.nodes[&k].kind, "GengaToon");
    assert_eq!(t.input_link(&k, "Color").unwrap().from_node, "Checker Texture");
    assert!(t.input_link(&k, "Shade Color").is_some(), "shadows show the texture too");
    assert_eq!(t.nodes[&k].inputs["Emission Strength"].as_f32(), 2.0);
    assert!(t.find("ShaderNodeBsdfPrincipled").is_none(), "the old shader is gone");
    // again: only changes settings
    call(&mut s, "material.toon", json!({ "material": "A", "softness": 0.3 }));
    let t = &s.doc.material("A").unwrap().node_tree;
    assert_eq!(t.nodes.values().filter(|n| n.kind == "GengaToon").count(), 1);
}

#[test]
fn node_trees_by_hand() {
    let mut s = Session::new();
    let r = call(&mut s, "node.tree", json!({ "owner": "Stripes", "nodes": {
        "W": { "type": "Wave Texture", "inputs": { "Scale": 3 } },
        "S": { "type": "ShaderNodeBsdfPrincipled", "inputs": { "Roughness": 0.2 } },
        "O": { "type": "ShaderNodeOutputMaterial" } },
        "links": [["W", "Color", "S", "Base Color"], ["S", "BSDF", "O", "Surface"]] }));
    assert_eq!(r["nodes"], json!(3));
    let e = err(&mut s, "node.link", json!({ "owner": "Stripes", "from": ["W", "Farbe"], "to": ["S", "Roughness"] }));
    assert!(e.contains("Color"), "{e}");
    call(&mut s, "node.add", json!({ "owner": "Stripes", "type": "Math", "name": "M", "props": { "operation": "multiply" }, "inputs": { "Value_001": 3 }, "to": ["Value", "S", "Roughness"] }));
    call(&mut s, "node.link", json!({ "owner": "Stripes", "from": ["W", "Fac"], "to": ["M", "Value"] }));
    call(&mut s, "node.set", json!({ "owner": "Stripes", "node": "W", "name": "Waves", "props": { "wave_type": "RINGS" } }));
    let t = call(&mut s, "node.tree", json!({ "owner": "Stripes" }));
    assert!(t["links"].as_array().unwrap().contains(&json!(["Waves", "Fac", "M", "Value"])), "{t}");
    call(&mut s, "node.add", json!({ "owner": "Stripes", "type": "Mix", "name": "X" }));
    call(&mut s, "node.link", json!({ "owner": "Stripes", "from": ["X", "Result"], "to": ["Waves", "Vector"] }));
    let e = err(&mut s, "node.link", json!({ "owner": "Stripes", "from": ["Waves", "Color"], "to": ["X", "A"] }));
    assert!(e.contains("circle"), "{e}");
    call(&mut s, "node.remove", json!({ "owner": "Stripes", "nodes": ["M", "X"] }));
    call(&mut s, "node.set", json!({ "owner": "world", "node": "Background", "inputs": { "Strength": 3 } }));
    let e = err(&mut s, "node.add", json!({ "owner": "Stripes", "type": "ShaderNodeTexImage", "props": { "image": "nope" } }));
    assert!(e.contains("image.add"), "{e}");
    assert!(call(&mut s, "node.types", json!({ "search": "noise" })).as_object().unwrap().len() >= 2);
    assert!(call(&mut s, "node.types", json!({ "search": "Math" }))["props"][0]["choices"].as_array().unwrap().len() > 30);
}

#[test]
fn textures_get_wired() {
    let dir = std::env::temp_dir().join(format!("genga-looks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["wall.png", "wall_normal.png", "wall_rough.png"] {
        std::fs::write(dir.join(f), b"not read here").unwrap();
    }
    let p = |f: &str| json!(dir.join(f));
    let mut s = Session::new();
    call(&mut s, "material.add", json!({ "name": "Wall" }));
    call(&mut s, "material.texture", json!({ "material": "Wall", "image": p("wall.png"), "maps": { "normal": p("wall_normal.png"), "roughness": p("wall_rough.png") }, "scale": 3, "projection": "box" }));
    let t = &s.doc.material("Wall").unwrap().node_tree;
    let k = t.main_shader().unwrap();
    for i in ["Base Color", "Roughness", "Normal"] {
        assert!(t.input_link(&k, i).is_some(), "{i}");
    }
    assert_eq!(s.doc.image("wall").unwrap().colorspace, ColorSpace::Srgb);
    assert_eq!(s.doc.image("wall_normal").unwrap().colorspace, ColorSpace::NonColor);
    let e = err(&mut s, "material.texture", json!({ "material": "Wall", "image": "missing.png" }));
    assert!(e.contains("missing.png"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn wood_grain_runs_along_the_longest_side() {
    let mut s = Session::new();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Leg", "size": [0.05, 0.05, 0.7] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Top", "size": [1.2, 0.6, 0.04] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Rail", "size": [0.05, 0.5, 0.05] }));
    let turn = |s: &mut Session, p: Value| {
        let r = call(s, "material.add", p);
        let m = s.doc.material(r["name"].as_str().unwrap()).unwrap().clone();
        let v = m.node_tree.nodes["Along"].inputs["Rotation"].clone();
        let v: Vec<f32> = serde_json::from_value(serde_json::to_value(v).unwrap()).unwrap();
        Mat3::from_euler(glam::EulerRot::ZYX, v[2], v[1], v[0])
    };
    for (o, axis) in [("Leg", Vec3::Z), ("Top", Vec3::X), ("Rail", Vec3::Y)] {
        let r = turn(&mut s, json!({ "preset": "wood", "objects": o }));
        assert!((r * axis).abs().distance(Vec3::X) < 1e-5, "{o}: {}", r * axis);
    }
    let r = turn(&mut s, json!({ "preset": "brushed_metal", "objects": "Top", "grain": "z" }));
    assert!((r * Vec3::Z).abs().distance(Vec3::X) < 1e-5);
}
