//! Rigid bodies, cloth, particles, fields and springs through their operators.
//! Pictures: `cargo test --release -p genga-ops --test physics -- --ignored pictures` with a folder in `GENGA_SHEETS`.
mod mini;
use genga_core::{preview::*, *};
use genga_ops::Session;
use genga_sim::*;
use mini::*;
use std::sync::Arc;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn warned(s: &mut Session, op: &str, p: Value) -> Vec<String> {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).warnings
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn empty() -> Session {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Floor", "size": [10, 10, 0] }));
    s
}
fn body<'a>(s: &'a Session, n: &str) -> &'a RigidBody {
    s.doc.object(n).unwrap().rigid_body.as_ref().unwrap()
}
fn cloth<'a>(s: &'a Session, n: &str) -> &'a ClothSettings {
    s.doc.object(n).unwrap().modifiers.iter().find_map(|m| if let ModifierKind::Cloth(c) = &m.kind { Some(c) } else { None }).unwrap()
}

#[test]
fn rigid_bodies_get_shape_and_mass_from_the_object() {
    let mut s = empty();
    for (ty, name, size) in [("cube", "Box", json!(0.5)), ("sphere", "Ball", json!(0.4)), ("torus", "Ring", json!(1)), ("cylinder", "Can", json!([0.2, 0.2, 0.4]))] {
        call(&mut s, "object.add", json!({ "type": ty, "name": name, "size": size, "location": [0, 0, 3] }));
        call(&mut s, "object.transform", json!({ "objects": name, "move": [name.len(), 0, 0] }));
    }
    let w = warned(&mut s, "rigidbody.add", json!({ "objects": ["Box", "Ball", "Ring", "Can"], "material": "steel" }));
    assert!(w.iter().any(|w| w.contains("\"objects\": \"Floor\", \"type\": \"passive\"")), "{w:?}");
    assert!((body(&s, "Box").mass - 0.125 * 7850.0).abs() < 1.0, "{}", body(&s, "Box").mass);
    let shapes: Vec<CollisionShape> = ["Box", "Ball", "Ring", "Can"].iter().map(|n| body(&s, n).collision_shape).collect();
    assert_eq!(shapes, [CollisionShape::Box, CollisionShape::Sphere, CollisionShape::Mesh, CollisionShape::Cylinder]);
    let w = warned(&mut s, "rigidbody.add", json!({ "objects": "Floor", "type": "passive" }));
    assert!(w.is_empty(), "{w:?}");
    assert_eq!((body(&s, "Floor").kind, body(&s, "Floor").collision_shape), (RigidBodyKind::Passive, CollisionShape::Mesh));
    // changing one thing keeps the rest
    let kg = body(&s, "Box").mass;
    call(&mut s, "rigidbody.set", json!({ "objects": "Box", "bounce": 0.5, "velocity": [1, 0, 2], "spin": [0, 0, 180] }));
    let b = body(&s, "Box");
    assert_eq!((b.mass, b.restitution, b.friction, b.initial_velocity), (kg, 0.5, 0.4, vec3(1.0, 0.0, 2.0)));
    assert!((b.initial_angular_velocity.z - std::f32::consts::PI).abs() < 1e-5);
    // they fall and lie on the floor
    let mut m = Mini::default();
    for d in m.frame(&s, 120.0) {
        assert!(d.object == "Floor" || (0.05..0.4).contains(&d.place.translation.z), "{} at {}", d.object, d.place.translation);
    }
    assert!(err(&mut s, "rigidbody.add", json!({ "objects": "Box", "material": "stel" })).contains("steel"));
    assert!(err(&mut s, "rigidbody.add", json!({ "objects": "Box", "mass": -1 })).contains("more than 0"));
    call(&mut s, "object.add", json!({ "type": "empty", "name": "Group" }));
    call(&mut s, "object.parent", json!({ "objects": ["Box"], "parent": "Group" }));
    assert!(err(&mut s, "rigidbody.add", json!({ "objects": "Group" })).contains("\"Box\""));
    call(&mut s, "rigidbody.remove", json!({ "objects": ["Box", "Ball"] }));
    assert!(s.doc.objects["Ball"].rigid_body.is_none());
    assert!(err(&mut s, "rigidbody.set", json!({ "objects": "Ball", "bounce": 1 })).contains("rigidbody.add"));
}

#[test]
fn overlapping_bodies_are_reported() {
    let mut s = empty();
    for x in [0.0, 0.3] {
        call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 1, "location": [x, 0, 2] }));
    }
    call(&mut s, "rigidbody.add", json!({ "objects": "Floor", "type": "passive" }));
    let w = warned(&mut s, "rigidbody.add", json!({ "objects": "Box*" }));
    assert!(w.iter().any(|w| w.contains("inside each other")), "{w:?}");
    let i = call(&mut s, "sim.info", json!({}));
    assert!(i["warnings"].to_string().contains("inside each other"), "{i}");
    assert_eq!(i["rigid_bodies"].as_array().unwrap().len(), 3);
}

#[test]
fn cloth_divides_a_plane_and_pins_its_side() {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Flag", "size": [1.5, 1, 0], "rotation": [90, 0, 0], "location": [0, 0, 2] }));
    let r = call(&mut s, "cloth.add", json!({ "object": "Flag", "preset": "flag" }));
    let m = s.doc.mesh_of("Flag").unwrap().clone();
    m.validate().unwrap();
    assert!((2000..3200).contains(&m.vert_count()), "{r}");
    // square cells although the object is stretched
    let t = Affine3A::from_mat4(s.doc.objects["Flag"].matrix_basis());
    let l: Vec<f32> = m.face_verts(0).iter().map(|v| t.transform_point3(m.positions[*v as usize])).collect::<Vec<_>>().windows(2).map(|w| w[0].distance(w[1])).collect();
    assert!((l[0] / l[1] - 1.0).abs() < 0.05, "{l:?}");
    let held: Vec<f32> = (0..m.vert_count()).filter(|v| m.deform.weight(*v, 0) == 1.0).map(|v| t.transform_point3(m.positions[v]).x).collect();
    assert_eq!(r["pinned"], json!(held.len()));
    assert!(held.len() > 30 && held.iter().all(|x| (*x + 0.75).abs() < 1e-4), "the left side: {} held, {:?}", held.len(), held.iter().take(5).collect::<Vec<_>>());
    // a wind came with it, and the cloth flies in it
    let wind = &s.doc.objects["Wind"];
    assert_eq!((wind.force_field.as_ref().unwrap().kind, r["made"][0].as_str()), (ForceKind::Wind, Some("Wind")));
    let mut mini = Mini::default();
    let d = mini.frame(&s, 60.0);
    let tip = d[0].mesh.positions.iter().map(|p| d[0].place.transform_point3(*p)).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    assert!(tip.x > 0.2 && tip.is_finite(), "hangs limply: {tip}");

    // other pins
    for (pin, n) in [(json!("corners"), 4), (json!("top_corners"), 2), (json!([0, 5]), 2), (json!("none"), 0), (json!(["corners", 5]), 5)] {
        assert_eq!(call(&mut s, "cloth.add", json!({ "object": "Flag", "pin": pin }))["pinned"], json!(n), "{pin}");
    }
    assert_eq!(s.doc.objects["Flag"].modifiers.len(), 1, "one cloth, not five");
    assert!(cloth(&s, "Flag").pin_group == "Pin");
    assert!(err(&mut s, "cloth.add", json!({ "object": "Flag", "pin": "tpo" })).contains("top"));
    assert!(err(&mut s, "cloth.add", json!({ "object": "Flag", "settings": { "stiffness": 3 } })).contains("tension_stiffness"));
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Flat", "size": 1 }));
    assert!(err(&mut s, "cloth.add", json!({ "object": "Flat", "pin": "top" })).contains("left"));
}

#[test]
fn a_tablecloth_lies_on_the_table() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Table", "size": [1.2, 1.2, 0.7], "location": [0, 0, 0.35] }));
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Cloth", "size": 1.8, "location": [0, 0, 0.8] }));
    let w = warned(&mut s, "cloth.add", json!({ "object": "Cloth", "detail": 1500 }));
    assert!(w.iter().any(|w| w.contains("collide")), "{w:?}");
    let w = warned(&mut s, "cloth.add", json!({ "object": "Cloth", "collide": ["Table", "Floor"] }));
    assert!(w.is_empty(), "{w:?}");
    let d = Mini::default().frame(&s, 60.0);
    let c = d.iter().find(|d| d.object == "Cloth").unwrap();
    let z: Vec<f32> = c.mesh.positions.iter().map(|p| c.place.transform_point3(*p).z).collect();
    let (lo, hi) = z.iter().fold((9.0f32, -9.0f32), |a, z| (a.0.min(*z), a.1.max(*z)));
    assert!((0.7..0.74).contains(&hi) && lo < 0.5 && lo > -0.001, "{lo} {hi}");
    call(&mut s, "collision.remove", json!({ "objects": ["Table", "Floor"] }));
    call(&mut s, "cloth.remove", json!({ "objects": "Cloth" }));
    assert!(s.doc.objects.values().all(|o| o.modifiers.is_empty()));
}

const PRESETS: [&str; 10] = ["snow", "rain", "sparks", "smoke", "petals", "confetti", "dust", "bubbles", "fireworks", "magic"];

#[test]
fn every_particle_preset_works_and_cleans_up() {
    for p in PRESETS {
        let mut s = empty();
        call(&mut s, "collision.add", json!({ "objects": "Floor" }));
        let r = s.call("particles.add", json!({ "preset": p })).unwrap();
        assert!(r.warnings.is_empty(), "{p}: {:?}", r.warnings);
        assert!(s.doc.broken_refs().is_empty(), "{p}: {:?}", s.doc.broken_refs());
        let n = r.result["object"].as_str().unwrap().to_string();
        // something to see in the middle of the scene, not too much for a computer
        let mut m = Mini::default();
        let seen = |f: f32, m: &mut Mini| m.frame(&s, f).iter().filter(|d| d.particle).count();
        let (a, b) = (seen(1.0, &mut m), seen(60.0, &mut m));
        assert!((20..20_000).contains(&b), "{p}: {a} at the start, {b} at frame 60");
        if ["snow", "rain", "petals", "dust"].contains(&p) {
            assert!(a as f32 > 0.5 * b as f32, "{p} is already going on at the first frame: {a}, {b}");
        }
        for o in s.doc.objects.values() {
            o.particle_systems.iter().for_each(|p| assert!(p.material.is_some() || p.instance_object.is_some()));
        }
        let text = file::to_string(&s.doc).unwrap();
        let back = file::from_str(&text).unwrap();
        assert!(back.warnings.is_empty(), "{p}: {:?}", back.warnings);
        assert_eq!(back.doc.objects, s.doc.objects, "{p}");
        call(&mut s, "particles.set", json!({ "object": n, "settings": { "size": 0.5, "shape": "cube" } }));
        assert_eq!(s.doc.objects[&n].particle_systems[0].shape, ParticleShape::Cube);
        call(&mut s, "particles.remove", json!({ "object": n }));
        assert_eq!(s.doc.objects.keys().collect::<Vec<_>>(), ["Floor"], "{p} leaves nothing behind");
    }
}

#[test]
fn particles_from_an_object_and_mistakes() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Cup", "size": 0.2, "location": [1, 0, 1] }));
    let r = call(&mut s, "particles.add", json!({ "object": "Cup", "preset": "smoke", "color": "#ffffff" }));
    assert_eq!(r["object"], "Cup");
    let size = s.doc.objects["Cup"].particle_systems[0].size;
    assert!((0.03..0.15).contains(&size), "steam fits the cup: {size}");
    let r = call(&mut s, "particles.add", json!({ "object": "Cup", "settings": { "count": 10, "lifetime": 5 }, "name": "Crumbs" }));
    assert_eq!((r["systems"][0]["system"].as_str(), r["systems"][0]["count"].as_i64()), (Some("Crumbs"), Some(10)));
    assert!(err(&mut s, "particles.add", json!({ "preset": "snwo" })).contains("snow"));
    assert!(err(&mut s, "particles.set", json!({ "object": "Cup", "settings": { "cout": 3 } })).contains("count"));
    assert!(err(&mut s, "particles.set", json!({ "object": "Cup", "settings": { "lifetime": 0 } })).contains("lifetime"));
    assert!(err(&mut s, "particles.set", json!({ "object": "Floor", "settings": {} })).contains("\"Cup\""));
    assert!(err(&mut s, "particles.set", json!({ "object": "Cup", "settings": { "material": "Gold" } })).contains("material"));
    call(&mut s, "particles.remove", json!({ "object": "Cup", "system": "Crumbs" }));
    assert_eq!(s.doc.objects["Cup"].particle_systems.len(), 1);
    call(&mut s, "particles.remove", json!({ "object": "Cup" }));
    assert!(s.doc.objects.contains_key("Cup") && s.doc.objects.len() == 2, "the puff goes, the cup stays");
}

#[test]
fn fields_point_where_they_should() {
    let mut s = Session::with(Doc::empty());
    let w = warned(&mut s, "force.add", json!({ "type": "wind", "direction": [0, 1, 0], "strength": 9 }));
    assert!(w.iter().any(|w| w.contains("nothing in the scene feels it")), "{w:?}");
    let blows = Affine3A::from_mat4(s.doc.objects["Wind"].matrix_basis()).transform_vector3(Vec3::Z);
    assert!(blows.distance(Vec3::Y) < 1e-5, "{blows}");
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 1, "location": [0, 0, 3] }));
    call(&mut s, "rigidbody.add", json!({ "objects": "Box", "material": "wood" }));
    let w = warned(&mut s, "force.add", json!({ "type": "force", "location": [0, 0, 0] }));
    assert!(w.iter().any(|w| w.contains("600 kg")), "{w:?}");
    assert!(err(&mut s, "force.add", json!({ "type": "winf" })).contains("wind"));
    call(&mut s, "force.remove", json!({ "objects": ["Wind", "Force"] }));
    assert_eq!(s.doc.objects.len(), 1);
}

fn character() -> Session {
    let mut a = Armature::default();
    let mut bone = |n: &str, parent: Option<&str>, head: Vec3, tail: Vec3| {
        a.bones.insert(n.into(), Bone { parent: parent.map(String::from), head, tail, ..Default::default() });
    };
    bone("Hips", None, vec3(0.0, 0.0, 1.0), vec3(0.0, 0.0, 1.2));
    bone("Chest", Some("Hips"), vec3(0.0, 0.0, 1.2), vec3(0.0, 0.0, 1.5));
    bone("Head", Some("Chest"), vec3(0.0, 0.0, 1.55), vec3(0.0, 0.0, 1.8));
    for (side, x) in [("L", 0.05), ("R", -0.05)] {
        for i in 0..5 {
            let (n, p) = (format!("Hair_{side}_{i}"), if i == 0 { "Head".to_string() } else { format!("Hair_{side}_{}", i - 1) });
            bone(&n, Some(&p), vec3(x, 0.14, 1.75 - i as f32 * 0.1), vec3(x, 0.14, 1.65 - i as f32 * 0.1));
        }
    }
    bone("cat ear", Some("Head"), vec3(0.08, 0.0, 1.8), vec3(0.09, 0.0, 1.9));
    bone("heart", Some("Chest"), vec3(0.0, -0.05, 1.4), vec3(0.0, -0.1, 1.4));
    a.humanoid = [("hips", "Hips"), ("chest", "Chest"), ("head", "Head")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    let mut d = Doc::empty();
    let n = d.add_armature("Rig", a);
    d.add_object("Rig", Object::new(ObjectData::Armature(n)));
    Session::with(d)
}

#[test]
fn springs_find_hair_and_keep_it_out_of_the_head() {
    let mut s = character();
    let r = call(&mut s, "spring.add", json!({}));
    let chains = r["chains"].as_array().unwrap();
    assert_eq!(chains.iter().map(|c| (c["chain"].as_str().unwrap(), c["bones"].as_i64().unwrap(), c["like"].as_str().unwrap())).collect::<Vec<_>>(), [("Hair_L_0", 5, "hair"), ("Hair_R_0", 5, "hair"), ("cat ear", 1, "ears")]);
    assert!(chains[0]["colliders"].as_i64().unwrap() >= 1, "{r}");
    // in its rest pose nothing pushes the hair
    let a = s.doc.armatures["Rig"].clone();
    let pose: Arc<[Affine3A]> = a.bones.values().map(|b| Affine3A::from_mat4(b.rest_matrix())).collect();
    let mut a0 = (*a).clone();
    a0.springs.iter_mut().for_each(|c| c.gravity = 0.0);
    let mut c = SpringCache::default();
    let t = SimTime { frame_start: 1.0, fps: 24.0, gravity: Vec3::ZERO };
    for (b, m) in c.bones(1, t, &a0, 30.0, &mut |_| SpringInput { pose: pose.clone(), object_to_world: Affine3A::IDENTITY, fields: vec![] }).iter() {
        assert!(m.abs_diff_eq(pose[*b], 1e-4), "{}", a.bones.get_index(*b).unwrap().0);
    }
    // again with other settings: replaced, not doubled
    call(&mut s, "spring.add", json!({ "bones": "Hair*", "stiffness": 2, "collide": false }));
    let a = &s.doc.armatures["Rig"];
    assert_eq!((a.springs.len(), a.springs.iter().filter(|c| c.stiffness == 2.0 && c.colliders.is_empty()).count()), (3, 2));
    assert!(err(&mut s, "spring.add", json!({ "bones": "Hiar_L_0" })).contains("Hair_L_0"));
    assert_eq!(call(&mut s, "spring.remove", json!({ "chains": "Hair*" }))["removed"].as_array().unwrap().len(), 2);
    let i = call(&mut s, "sim.info", json!({}));
    assert_eq!(i["springs"].as_array().unwrap().len(), 1);
}

#[test]
fn baking_writes_keys_and_lets_go() {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 1, "location": [0, 0, 3], "rotation": [0, 30, 0] }));
    assert!(err(&mut s, "sim.bake", json!({})).contains("nothing here moves"));
    call(&mut s, "rigidbody.add", json!({ "objects": "Box" }));
    let before = s.matrix_world("Box").unwrap();
    call(&mut s, "sim.bake", json!({ "frame_start": 1, "frame_end": 40 }));
    let o = s.doc.objects["Box"].clone();
    assert!(o.rigid_body.as_ref().unwrap().kinematic && o.rotation_mode == RotationMode::Quaternion);
    let a = &s.doc.actions[o.animation.action.as_ref().unwrap()];
    assert_eq!((a.fcurves.len(), a.range()), (7, Some((1.0, 40.0))));
    let q = Quat::from_xyzw(a.curve("rotation_quaternion", 1).unwrap().eval(1.0), a.curve("rotation_quaternion", 2).unwrap().eval(1.0), a.curve("rotation_quaternion", 3).unwrap().eval(1.0), a.curve("rotation_quaternion", 0).unwrap().eval(1.0));
    let x = vec3(a.curve("location", 0).unwrap().eval(1.0), a.curve("location", 1).unwrap().eval(1.0), a.curve("location", 2).unwrap().eval(1.0));
    assert!(Affine3A::from_rotation_translation(q, x).abs_diff_eq(before * Affine3A::from_scale(before.to_scale_rotation_translation().0.recip()), 1e-4));
}

// ---------------------------------------------------------------- pictures

fn picture(path: &str, s: &Session, frames: &[f32], cols: usize, size: [usize; 2], from: Vec3, to: Vec3, lens: f32) {
    let mut mini = Mini::default();
    let rows = frames.len().div_ceil(cols);
    let mut p = Picture::new(cols * size[0], rows * size[1]);
    let dir = (to - from).normalize();
    let cam = EvalCamera { object: "".into(), camera: Arc::new(Camera { lens, ..Default::default() }), transform: Affine3A::from_rotation_translation(look_rotation(dir), from), prev_transform: Affine3A::IDENTITY, focus_distance: 1.0 };
    let vp = cam.projection(size[0] as u32, size[1] as u32) * cam.view();
    for (i, f) in frames.iter().enumerate() {
        let list = mini.frame(s, *f);
        let items: Vec<Item> = list.iter().filter(|d| cam.project(d.place.translation.into(), 100, 100).z > 0.2).map(|d| Item { mesh: &d.mesh, transform: d.place, color: d.color.map(|c| c.min(1.0)), edges: false }).collect();
        p.draw(&items, &vp, dir, [i % cols * size[0], i / cols * size[1], size[0], size[1]]);
    }
    p.save(path).unwrap();
    println!("{path}");
}

#[test]
#[ignore = "draws sheets to look at"]
fn pictures() {
    let dir = std::env::var("GENGA_SHEETS").expect("GENGA_SHEETS = folder for the pictures");
    let only = std::env::var("GENGA_ONLY").unwrap_or_default();
    for p in PRESETS.iter().filter(|p| p.contains(&*only)) {
        let mut s = empty();
        call(&mut s, "object.add", json!({ "type": "cube", "name": "House", "size": [1.4, 1.4, 1.2], "location": [-1.2, 1.5, 0.6], "color": "#8a5a3c" }));
        call(&mut s, "object.add", json!({ "type": "capsule", "name": "Figure", "size": [0.5, 0.5, 1.7], "location": [0.8, 0, 0.85], "color": "#4d6fb3" }));
        call(&mut s, "collision.add", json!({ "objects": ["Floor", "House", "Figure"] }));
        let q = match *p {
            "magic" => json!({ "preset": p, "object": "Figure" }),
            "sparks" | "smoke" | "bubbles" => json!({ "preset": p, "location": [-0.2, -0.5, 0.6] }),
            _ => json!({ "preset": p }),
        };
        let r = call(&mut s, "particles.add", q);
        println!("{p}: {r}");
        let (from, to, lens) = if *p == "fireworks" { (vec3(0.0, -14.0, 1.7), vec3(0.0, 9.0, 5.0), 24.0) } else { (vec3(0.6, -7.0, 1.9), vec3(0.0, 0.0, 1.1), 35.0) };
        picture(&format!("{dir}/preset_{p}.png"), &s, &[1.0, 24.0, 48.0, 72.0, 110.0, 160.0], 3, [640, 400], from, to, lens);
    }
    if "tower".contains(&*only) {
        let mut s = empty();
        call(&mut s, "rigidbody.add", json!({ "objects": "Floor", "type": "passive" }));
        for i in 0..8 {
            for k in 0..5 {
                let (a, r) = ((k as f32 + i as f32 * 0.5) * 72f32, 0.7f32);
                call(&mut s, "object.add", json!({ "type": "cube", "name": "Brick", "size": [0.25, 0.7, 0.22], "location": [r * a.to_radians().cos(), r * a.to_radians().sin(), 0.11 + i as f32 * 0.22], "rotation": [0, 0, a], "color": if (i + k) % 2 == 0 { "#b5533c" } else { "#d98a5f" } }));
            }
        }
        call(&mut s, "rigidbody.add", json!({ "objects": "Brick*", "material": "brick" }));
        call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 0.7, "location": [-6, 0, 1.2], "color": "#30343c" }));
        call(&mut s, "rigidbody.add", json!({ "objects": "Ball", "material": "iron", "velocity": [12, 0, 1.5] }));
        picture(&format!("{dir}/tower.png"), &s, &[1.0, 11.0, 14.0, 18.0, 26.0, 60.0], 3, [640, 400], vec3(1.5, -6.0, 2.2), vec3(0.3, 0.0, 0.8), 30.0);
    }
}
