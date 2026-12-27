use super::{body::*, figure::*, moves::skeleton};
use crate::*;
use genga_core::{preview::Picture, *};

fn ok(s: &mut Session, op: &str, p: Value) -> Value {
    let r = s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    assert!(r.warnings.is_empty(), "{op} {p}: {:?}", r.warnings);
    r.result
}
fn bone_dir(s: &mut Session, bone: &str) -> Vec3 {
    let i = find_bone(&skeleton(&s.doc, "Rig").unwrap().0, bone).unwrap();
    let e = s.eval();
    Vec3::from(e.objects["Rig"].bones[i].matrix3.y_axis)
}

#[test]
fn words_and_turns_are_two_ways_to_say_it() {
    for slope in [0.0, 40.0] {
        let mut s = Session::with(Doc::empty());
        ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig", "arms_down": slope }));
        let (a, sk) = skeleton(&s.doc, "Rig").unwrap();
        let b = Body::new(&a, &sk);
        let mut rng = Rng::new(5);
        for i in 0..a.bones.len() {
            for _ in 0..20 {
                let want = [rng.range(-85.0, 85.0), rng.range(-70.0, 70.0), rng.range(-90.0, 90.0)];
                let q = b.turn(i, want);
                let got = b.angles(i, q);
                assert!(want.iter().zip(got).all(|(a, b)| (a - b).abs() < 0.05), "{} {want:?} {got:?}", sk.name(i));
            }
            assert!(b.turn(i, b.angles(i, Quat::IDENTITY)).angle_between(Quat::IDENTITY) < 1e-3, "{}", sk.name(i));
        }
    }
}

#[test]
fn angles_mean_the_same_on_every_rig() {
    for slope in [0.0, 45.0] {
        let mut s = Session::with(Doc::empty());
        ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig", "arms_down": slope }));
        let near = |a: Vec3, b: Vec3| assert!(a.dot(b.normalize()) > 0.9995, "slope {slope}: {a} is not {b}");
        for (side, x) in [("left", 1.0), ("right", -1.0)] {
            let up = format!("{side}UpperArm");
            for (angles, d) in [
                (json!({ "raise": 0 }), vec3(0.0, 0.0, -1.0)),
                (json!({ "raise": 90 }), vec3(x, 0.0, 0.0)),
                (json!({ "raise": 180 }), vec3(0.0, 0.0, 1.0)),
                (json!({ "raise": 0, "forward": 90 }), vec3(0.0, -1.0, 0.0)),
                (json!({ "raise": 90, "forward": 45 }), vec3(x, -1.0, 0.0)),
                (json!({ "raise": 0, "forward": 30 }), vec3(0.0, -0.5, -0.866)),
                (json!({ "raise": 0, "forward": -30 }), vec3(0.0, 0.5, -0.866)),
            ] {
                ok(&mut s, "pose.set", json!({ "bones": { &up: angles } }));
                near(bone_dir(&mut s, &up), d);
            }
            // a level arm to the front, elbow bent by 90: the forearm of a hanging arm comes up, that of a spread arm goes forward
            ok(&mut s, "pose.set", json!({ "bones": { &up: { "raise": 0, "forward": 0, "twist": 0 }, format!("{side}LowerArm"): { "bend": 90, "side": 0 } } }));
            let d = bone_dir(&mut s, &format!("{side}LowerArm"));
            assert!(d.y < -0.99, "{d}");
            ok(&mut s, "pose.set", json!({ "bones": { format!("{side}UpperLeg"): { "forward": 90, "out": 0 }, format!("{side}LowerLeg"): { "bend": 90, "side": 0 } } }));
            near(bone_dir(&mut s, &format!("{side}UpperLeg")), vec3(0.0, -1.0, 0.0));
            near(bone_dir(&mut s, &format!("{side}LowerLeg")), vec3(0.0, 0.0, -1.0));
        }
        ok(&mut s, "pose.set", json!({ "bones": { "head": { "turn": 90 }, "spine": { "bend": 0 } } }));
        let e = s.eval();
        let (a, _) = skeleton(&s.doc, "Rig").unwrap();
        let eye = e.objects["Rig"].bones[a.bones.get_index_of("LeftEye").unwrap()];
        near(Vec3::from(eye.matrix3.y_axis), Vec3::X);
    }
}

#[test]
fn weights_do_not_bleed() {
    let mut s = person(0.0085, json!({}));
    let t = std::time::Instant::now();
    let r = ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
    eprintln!("bind {:?}: {r}", t.elapsed());
    let m = s.doc.mesh("Body").unwrap().clone();
    let (a, _) = skeleton(&s.doc, "Rig").unwrap();
    let group = |n: &str| m.vertex_groups.iter().position(|g| g == n).map(|g| g as u32);
    for v in 0..m.vert_count() {
        let w = m.deform.of(v);
        assert!((1..=4).contains(&w.len()) && (w.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-4);
        let p = m.positions[v];
        let of = |pre: &str| w.iter().filter(|w| m.vertex_groups[w.group as usize].starts_with(pre)).map(|w| w.weight).sum::<f32>();
        // one leg never moves the other, arms never move the belly
        if p.z < 0.65 {
            if p.x > 0.02 { assert!(["RightUpperLeg", "RightLowerLeg", "RightFoot"].iter().all(|b| of(b) < 0.02), "{p}: {w:?}") }
            assert!(of("LeftUpperArm") + of("RightUpperArm") + of("LeftHand") == 0.0, "{p}");
        }
        if p.x.abs() < 0.1 && p.z < 1.25 { assert!(of("LeftUpperArm") < 0.1, "{p} {}", of("LeftUpperArm")) }
    }
    // far from the joints one bone decides alone
    for (b, n) in a.bones.iter().map(|(n, b)| (b, n)).filter(|(b, _)| b.length() > 0.2) {
        let c = b.head.lerp(b.tail, 0.5);
        let g = group(n).unwrap();
        let near: Vec<f32> = (0..m.vert_count()).filter(|v| (m.positions[*v] - c).dot((b.tail - b.head).normalize()).abs() < 0.01 && m.positions[*v].distance(c) < 0.1).map(|v| m.deform.weight(v, g)).collect();
        assert!(near.len() > 10 && near.iter().all(|w| *w > 0.8), "{n}: {:?}", near.iter().cloned().fold(1.0, f32::min));
    }
}

#[test]
fn every_finger_for_itself() {
    let mut s = person(0.03, json!({}));
    let ObjectData::Armature(rig) = s.doc.object("Rig").unwrap().data.clone() else { unreachable!() };
    let mut hand = (**s.doc.armature(&rig).unwrap()).clone();
    hand.humanoid.retain(|r, _| r == "leftHand" || r == "leftLowerArm" || r.starts_with("left") && super::armature::is_finger(r));
    let m = figure(&hand, 0.0025);
    *s.doc.mesh_mut("Body").unwrap() = m;
    ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
    let m = s.doc.mesh("Body").unwrap().clone();
    for v in 0..m.vert_count() {
        let p = m.positions[v];
        if p.x > 0.85 {
            let names = ["LeftIndex", "LeftMiddle", "LeftRing", "LeftLittle"].map(|f| m.deform.of(v).iter().filter(|w| m.vertex_groups[w.group as usize].starts_with(f)).map(|w| w.weight).sum::<f32>());
            assert!(names.iter().cloned().fold(0.0, f32::max) > 0.95, "{p}: {names:?}");
        }
    }
    let mut p = Picture::new(1500, 500);
    for (i, b) in [json!({}), json!({ "leftFingers": { "curl": 45 } }), json!({ "leftFingers": { "curl": 85 }, "leftHand": { "bend": 30 } })].iter().enumerate() {
        ok(&mut s, "pose.set", json!({ "armature": "Rig", "bones": b, "reset": true }));
        draw(&mut s, &mut p, [i * 500, 0, 498, 498], vec3(-0.4, 0.8, -0.5), vec3(0.78, 0.0, 1.37), 0.13, false);
    }
    save(&p, "hand.png");
}

#[test]
#[ignore = "pictures: GENGA_PICTURES=folder"]
fn pictures() {
    let mut s = person(0.0085, json!({}));
    let t = std::time::Instant::now();
    ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
    eprintln!("bind {} verts: {:?}", s.doc.mesh("Body").unwrap().vert_count(), t.elapsed());
    paint_weights(&mut s.doc, "Body");
    let front = vec3(0.0, 1.0, 0.0);
    let mut p = Picture::new(1600, 1200);
    draw(&mut s, &mut p, [0, 0, 800, 800], front, vec3(0.0, 0.0, 0.87), 0.93, false);
    draw(&mut s, &mut p, [800, 0, 800, 800], vec3(-0.6, -1.0, -0.3), vec3(0.0, 0.0, 0.87), 0.93, false);
    draw(&mut s, &mut p, [0, 800, 400, 400], Vec3::Z * -1.0, vec3(0.78, 0.0, 1.38), 0.12, false);
    draw(&mut s, &mut p, [400, 800, 400, 400], front, vec3(0.12, 0.0, 1.33), 0.2, false);
    draw(&mut s, &mut p, [800, 800, 400, 400], front, vec3(0.0, 0.0, 0.85), 0.2, false);
    draw(&mut s, &mut p, [1200, 800, 400, 400], Vec3::X, vec3(0.0, 0.0, 0.05), 0.2, false);
    save(&p, "weights.png");

    let m = s.doc.mesh_mut("Body").unwrap();
    m.face_material = Default::default();
    let poses = [
        json!({}),
        json!({ "leftUpperArm": { "raise": 0 }, "rightUpperArm": { "raise": 10 } }),
        json!({ "leftUpperArm": { "raise": 80, "forward": 10 }, "rightUpperArm": { "raise": 0, "forward": 60 } }),
        json!({ "leftUpperArm": { "raise": 170 }, "rightUpperArm": { "raise": 0, "forward": 150 } }),
        json!({ "leftUpperArm": { "raise": 10 }, "leftLowerArm": { "bend": 90 }, "rightUpperArm": { "raise": 90 }, "rightLowerArm": { "bend": 120 } }),
        json!({ "leftUpperArm": { "raise": 10, "twist": 60 }, "leftLowerArm": { "bend": 90 }, "rightUpperArm": { "raise": 10, "twist": -60 }, "rightLowerArm": { "bend": 90 } }),
        json!({ "leftUpperLeg": { "forward": 90 }, "leftLowerLeg": { "bend": 90 }, "rightUpperLeg": { "out": 30 }, "leftUpperArm": { "raise": 5 }, "rightUpperArm": { "raise": 5 } }),
        json!({ "spine": { "bend": 25 }, "chest": { "bend": 25 }, "head": { "bend": 20 }, "leftUpperArm": { "raise": 5 }, "rightUpperArm": { "raise": 5 } }),
        json!({ "spine": { "lean": 15 }, "chest": { "lean": 15 }, "head": { "turn": 60 }, "leftUpperArm": { "raise": 40 }, "rightUpperArm": { "raise": 40 } }),
        json!({ "leftFingers": { "curl": 70 }, "leftUpperArm": { "raise": 90, "forward": 60 }, "leftLowerArm": { "bend": 60, "twist": 0 }, "leftHand": { "bend": 40 }, "rightHand": { "side": 30 } }),
        json!({ "leftFoot": { "bend": 30 }, "rightFoot": { "bend": -30 }, "leftUpperLeg": { "twist": 40 }, "leftShoulder": { "raise": 25 }, "rightShoulder": { "forward": 25 } }),
        json!({ "hips": { "move": [0, 0, -0.35], "turn": 30 }, "leftUpperLeg": { "forward": 80 }, "leftLowerLeg": { "bend": 110 }, "rightUpperLeg": { "forward": 10 }, "rightLowerLeg": { "bend": 100 } }),
    ];
    let mut p = Picture::new(4 * 420, 3 * 420);
    for (i, b) in poses.iter().enumerate() {
        let r = s.call("pose.set", json!({ "armature": "Rig", "bones": b, "reset": true })).unwrap();
        if i == 0 { eprintln!("{}", r.result) }
        draw(&mut s, &mut p, [i % 4 * 420, i / 4 * 420, 418, 418], vec3(-0.45, 1.0, -0.25), vec3(0.0, 0.0, 0.95), 1.05, false);
    }
    save(&p, "poses.png");
    // the hard places
    let mut p = Picture::new(1500, 1000);
    for (i, (b, dir, at, r)) in [
        (1, vec3(-0.3, 1.0, -0.2), vec3(0.0, 0.0, 1.3), 0.3),
        (3, vec3(-0.3, 1.0, 0.0), vec3(0.0, 0.0, 1.35), 0.3),
        (6, vec3(-0.8, 1.0, -0.3), vec3(0.0, -0.1, 0.95), 0.35),
        (9, vec3(-0.2, 1.0, 0.2), vec3(0.1, -0.3, 1.38), 0.25),
        (4, vec3(-0.3, 1.0, -0.6), vec3(0.2, -0.1, 1.15), 0.3),
        (7, vec3(-1.0, 0.3, -0.1), vec3(0.0, 0.0, 1.1), 0.4),
    ].into_iter().enumerate() {
        s.call("pose.set", json!({ "armature": "Rig", "bones": poses[b], "reset": true })).unwrap();
        draw(&mut s, &mut p, [i % 3 * 500, i / 3 * 500, 498, 498], dir, at, r, false);
    }
    save(&p, "joints.png");
}

#[test]
fn keys_play_and_come_back() {
    let mut s = Session::with(Doc::startup());
    let at = |s: &mut Session, f: f32| {
        s.doc.scene_mut().frame_current = f;
        s.matrix_world("Cube").unwrap()
    };
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "location", "frame": 1, "value": [0, 0, 0], "interpolation": "linear" }));
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "location", "frame": 11, "value": [10, 0, 0] }));
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "rotation", "frame": 1, "value": [0, 0, 0] }));
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "rotation.z", "frame": 21, "value": 180 }));
    assert!((at(&mut s, 6.0).translation.x - 5.0).abs() < 1e-4);
    let turn = Vec3::from(at(&mut s, 21.0).matrix3.x_axis);
    assert!(turn.abs_diff_eq(Vec3::NEG_X, 1e-4), "degrees: {turn}");
    let info = ok(&mut s, "anim.info", json!({ "objects": "Cube" }));
    assert!(info.to_string().contains("[21"), "{info}");

    // a whole list, with words and replacing
    ok(&mut s, "anim.keys", json!({ "object": "Cube", "path": "location", "keys": [[1, 0, 0, 5], [12, [0, 0, 0], "bounce"], [30, 4, 0, 0]], "replace": true }));
    assert!((at(&mut s, 12.0).translation.z).abs() < 1e-5 && (at(&mut s, 30.0).translation.x - 4.0).abs() < 1e-5);
    // twice as slow, from the first key on
    ok(&mut s, "anim.retime", json!({ "objects": "Cube", "scale": 2.0 }));
    assert!((at(&mut s, 23.0).translation.z).abs() < 1e-4, "{info}");
    ok(&mut s, "anim.retime", json!({ "objects": "Cube", "scale": 0.5, "offset": 10 }));
    assert!((at(&mut s, 22.0).translation.z).abs() < 1e-4);
    ok(&mut s, "anim.unkey", json!({ "objects": "Cube", "path": "rotation", "frame_start": 0 }));
    assert_eq!(at(&mut s, 5.0).matrix3, at(&mut s, 15.0).matrix3);
    ok(&mut s, "anim.clear", json!({ "objects": "Cube" }));
    assert!(s.doc.object("Cube").unwrap().animation.is_empty() && s.doc.actions.is_empty(), "nothing stays behind");

    // things that are not transforms
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "material.Roughness", "frame": 1, "value": 0.1 }));
    ok(&mut s, "anim.key", json!({ "objects": "Camera", "path": ["lens", "focus_distance"], "frame": 10, "value": [85, 3.5] }));
    ok(&mut s, "anim.key", json!({ "objects": "Light", "path": "color", "frame": 10, "value": "#ff0000" }));
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "visible", "frame": 20, "value": false }));
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "visible", "frame": 1, "value": true }));
    s.doc.scene_mut().frame_current = 19.0;
    assert!(s.eval().objects["Cube"].visible);
    s.doc.scene_mut().frame_current = 20.0;
    let e = s.eval();
    assert!(!e.objects["Cube"].visible && (e.camera.as_ref().unwrap().camera.lens - 85.0).abs() < 1e-4);
}

#[test]
fn a_bad_call_says_how_to_fix_it() {
    let mut s = Session::with(Doc::startup());
    s.call("armature.add", json!({ "preset": "human", "name": "Rig" })).unwrap();
    for (op, p, hint) in [
        ("anim.key", json!({ "objects": "Cube", "path": "locaton" }), "location"),
        ("anim.key", json!({ "objects": "Cube", "path": "rotation_euler", "value": [0, 0, 90] }), "degrees"),
        ("anim.key", json!({ "objects": "Cube", "path": "location", "value": [1, 2] }), "3"),
        ("anim.key", json!({ "objects": "Cube", "path": "material.Rougness", "value": 1 }), "Roughness"),
        ("anim.key", json!({ "objects": "Cube", "path": "location", "value": [0, 0, 0], "interpolation": "bouncy" }), "bounce"),
        ("nla.add", json!({ "object": "Cube", "action": "Walk" }), "Walk"),
        ("constraint.add", json!({ "object": "Cube", "type": "TRACK" }), "TRACK_TO"),
        ("constraint.add", json!({ "object": "Camera", "type": "TRACK_TO" }), "target"),
        ("constraint.add", json!({ "object": "Camera", "type": "TRACK_TO", "target": "Cube", "settings": { "track_axes": "X" } }), "track_axis"),
        ("driver.add", json!({ "objects": "Cube", "path": "location.x", "expression": "foo * 2" }), "foo"),
        ("pose.set", json!({ "armature": "Rig", "bones": { "leftUperArm": { "raise": 1 } } }), "leftUpperArm"),
        ("pose.set", json!({ "armature": "Rig", "bones": { "leftUpperArm": { "rase": 1 } } }), "raise"),
        ("armature.add", json!({}), "preset"),
        ("armature.bind", json!({ "armature": "Rig", "objects": "Light" }), "mesh"),
        ("anim.path", json!({ "objects": "Cube", "curve": "Camera" }), "curve"),
    ] {
        let before = s.doc.clone();
        let e = s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} worked")).to_string();
        assert!(e.to_lowercase().contains(&hint.to_lowercase()), "{op} {p}: {e}");
        assert_eq!(before.objects, s.doc.objects);
    }
}

#[test]
fn clips_on_layers() {
    let mut s = Session::with(Doc::startup());
    ok(&mut s, "anim.keys", json!({ "object": "Cube", "path": "location.x", "keys": [[1, 0], [11, 10]], "interpolation": "linear" }));
    let r = ok(&mut s, "nla.add", json!({ "object": "Cube", "frame_start": 21, "repeat": 2 }));
    let clip = r["strip"].as_str().unwrap().to_string();
    assert!(s.doc.object("Cube").unwrap().animation.action.is_none(), "pushed down");
    let x = |s: &mut Session, f: f32| { s.doc.scene_mut().frame_current = f; s.matrix_world("Cube").unwrap().translation.x };
    assert!((x(&mut s, 26.0) - 5.0).abs() < 1e-3 && (x(&mut s, 36.0) - 5.0).abs() < 1e-3, "{r}");
    ok(&mut s, "nla.set", json!({ "object": "Cube", "strip": clip, "reverse": true, "scale": 2.0 }));
    assert!((x(&mut s, 26.0) - 7.5).abs() < 1e-3);
    let action = s.doc.actions.keys().next().unwrap().clone();
    let r = ok(&mut s, "nla.add", json!({ "object": "Cube", "action": action, "frame_start": 21, "blend": "add", "influence": 0.5 }));
    assert_eq!(s.doc.object("Cube").unwrap().animation.nla_tracks.len(), 2, "{r}");
    assert!((x(&mut s, 26.0) - 10.0).abs() < 1e-3);
    ok(&mut s, "nla.remove", json!({ "object": "Cube", "strip": r["strip"] }));
    assert!((x(&mut s, 26.0) - 7.5).abs() < 1e-3);

    ok(&mut s, "marker.add", json!({ "frame": 1, "name": "Start", "camera": "Camera" }));
    ok(&mut s, "marker.add", json!({ "frame": 50 }));
    assert_eq!(ok(&mut s, "marker.remove", json!({ "name": "F_50" }))["removed"], json!(["F_50"]));
}

#[test]
fn drivers_follow() {
    let mut s = Session::with(Doc::startup());
    ok(&mut s, "driver.add", json!({ "objects": "Cube", "path": "rotation.y", "expression": "x * 90", "variables": { "x": "Light.location.x" } }));
    s.doc.object_mut("Light").unwrap().location = vec3(1.0, 0.0, 0.0);
    let m = s.matrix_world("Cube").unwrap();
    assert!(Vec3::from(m.matrix3.x_axis).abs_diff_eq(Vec3::NEG_Z, 1e-4), "one metre is a quarter turn: {:?}", m.matrix3);
    let r = ok(&mut s, "driver.add", json!({ "objects": "Light", "path": "energy", "expression": "100 / max(d, 0.1)", "variables": { "d": { "distance": ["Cube", "Light"] } } }));
    assert!((r["driven"][0]["value"].as_f64().map_or(100.0, |v| v) - 100.0).abs() < 0.1, "{r}");
    // angles are degrees on both sides
    ok(&mut s, "driver.add", json!({ "objects": "Camera", "path": "location.z", "expression": "a / 90", "variables": { "a": "Cube.rotation.y" } }));
    let z = s.matrix_world("Camera").unwrap().translation.z;
    assert!((z - 1.0).abs() < 1e-3, "{z}");
    ok(&mut s, "driver.remove", json!({ "objects": "Camera", "path": "location.z" }));
    assert!((s.matrix_world("Camera").unwrap().translation.z - 1.0).abs() < 1e-3, "stays where it was");
}

#[test]
fn constraints_hold() {
    let mut s = Session::with(Doc::startup());
    for (i, ty) in ConstraintKind::TYPES.iter().enumerate() {
        let t = ok(&mut s, "constraint.types", json!({ "type": ty }));
        assert!(t["what"].as_str().is_some_and(|w| w.len() > 10), "{t}");
        let listed = ok(&mut s, "constraint.types", json!({}));
        assert_eq!(listed.as_object().unwrap().keys().nth(i).unwrap(), ty);
    }
    let r = ok(&mut s, "constraint.add", json!({ "object": "Camera", "type": "TRACK_TO", "target": "Cube" }));
    let m = s.matrix_world("Camera").unwrap();
    let look = -Vec3::from(m.matrix3.z_axis);
    assert!(look.dot(-Vec3::from(m.translation).normalize()) > 0.9999, "{r}");
    ok(&mut s, "constraint.remove", json!({ "object": "Camera", "keep": true }));
    assert!(s.matrix_world("Camera").unwrap().abs_diff_eq(m, 1e-4), "keeps looking there");

    // picking something up does not move it
    let before = s.matrix_world("Cube").unwrap();
    let r = ok(&mut s, "constraint.add", json!({ "object": "Cube", "type": "CHILD_OF", "target": "Light" }));
    assert!(s.matrix_world("Cube").unwrap().abs_diff_eq(before, 1e-4), "{r}");
    s.doc.object_mut("Light").unwrap().location.z += 2.0;
    assert!((s.matrix_world("Cube").unwrap().translation.z - 2.0).abs() < 1e-4);
    ok(&mut s, "anim.key", json!({ "objects": "Cube", "path": "constraints[\"Child Of\"].influence", "frame": 1, "value": 1 }));
    ok(&mut s, "constraint.set", json!({ "object": "Cube", "constraint": "Child Of", "name": "Hold" }));
    assert!(s.doc.actions[0].fcurves[0].data_path.contains("Hold"));

    ok(&mut s, "constraint.add", json!({ "object": "Light", "type": "LIMIT_ROTATION", "settings": { "max_x": 30, "min_x": -10 } }));
    ok(&mut s, "anim.clear", json!({ "objects": "Light" }));
    s.doc.object_mut("Light").unwrap().set_rotation(Quat::from_rotation_x(1.2));
    let a = s.matrix_world("Light").unwrap().matrix3.y_axis;
    assert!((a.z.atan2(a.y).to_degrees() - 30.0).abs() < 1e-3);
}

fn rig_bones(s: &mut Session, rig: &str, frame: f32) -> Vec<Affine3A> {
    let r = s.range(&[rig], &[frame]).unwrap();
    r[0][0].bones.iter().map(|b| r[0][0].matrix_world * *b).collect()
}
fn bone_at(s: &mut Session, rig: &str, bone: &str, frame: f32) -> Affine3A {
    let (a, _) = skeleton(&s.doc, rig).unwrap();
    rig_bones(s, rig, frame)[find_bone(&a, bone).unwrap()]
}

#[test]
fn hands_reach_and_feet_stay_flat() {
    let mut s = Session::with(Doc::empty());
    ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig", "location": [1, 2, 0] }));
    for frame in [None, Some(10.0)] {
        for (bone, p) in [("leftHand", vec3(1.3, 1.6, 1.3)), ("rightHand", vec3(0.7, 1.7, 1.0)), ("leftFoot", vec3(1.15, 1.7, 0.3)), ("rightFoot", vec3(0.9, 2.2, 0.12))] {
            let mut call = json!({ "bone": bone, "target": p.to_array() });
            if let Some(f) = frame { call["frame"] = json!(f) }
            let was = bone_at(&mut s, "Rig", bone, frame.unwrap_or(1.0));
            let r = ok(&mut s, "pose.reach", call);
            assert!(r["misses"].as_f64().unwrap() < 1e-3, "{r}");
            let m = bone_at(&mut s, "Rig", bone, frame.unwrap_or(1.0));
            assert!(Vec3::from(m.translation).distance(p) < 1e-3, "{bone}: {} {p}", m.translation);
            if bone.ends_with("Foot") {
                assert!(m.matrix3.abs_diff_eq(was.matrix3, 1e-3), "the foot keeps its direction");
            }
        }
    }
    // knees to the front, elbows back
    let knee = bone_at(&mut s, "Rig", "leftLowerLeg", 10.0).translation;
    let (hip, ankle) = (bone_at(&mut s, "Rig", "leftUpperLeg", 10.0).translation, bone_at(&mut s, "Rig", "leftFoot", 10.0).translation);
    let mid = (hip + ankle) / 2.0;
    assert!((knee - mid).dot(Vec3A::NEG_Y) > 0.0, "{knee} {mid}");
    // the palm itself on a point, elbow to the side
    ok(&mut s, "pose.reach", json!({ "bone": "leftHand", "target": [1.3, 1.7, 1.2], "touch": true, "pole": [3, 2, 1.2] }));
    let m = bone_at(&mut s, "Rig", "leftHand", 1.0);
    let palm = m.transform_point3(Vec3::Y * 0.056 * 1.7 * 0.8);
    assert!(palm.distance(vec3(1.3, 1.7, 1.2)) < 2e-3, "{palm}");
    // too far away: a warning, no failure
    let r = s.call("pose.reach", json!({ "bone": "leftHand", "target": [5, 2, 1] })).unwrap();
    assert!(r.warnings[0].contains("out of reach"), "{:?}", r.warnings);
    // head and eyes look at things
    ok(&mut s, "pose.reset", json!({}));
    ok(&mut s, "pose.set", json!({ "bones": { "head": { "look_at": [3, 0, 1.6] } } }));
    let e = bone_at(&mut s, "Rig", "leftEye", 1.0);
    let want = (vec3(3.0, 0.0, 1.6) - Vec3::from(e.translation)).normalize();
    assert!(Vec3::from(e.matrix3.y_axis).dot(want) > 0.999, "{} {want}", e.matrix3.y_axis);
}

#[test]
fn poses_copy_mirror_and_reset() {
    let mut s = Session::with(Doc::empty());
    ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig" }));
    ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Other", "height": 1.2, "heads": 5, "arms_down": 45, "location": [2, 0, 0] }));
    let pose = json!({ "leftUpperArm": { "raise": 30, "forward": 60, "twist": 20 }, "leftLowerArm": { "bend": 80 }, "leftHand": { "bend": 20 }, "head": { "turn": 40, "bend": 10 },
        "rightUpperLeg": { "forward": 50 }, "rightLowerLeg": { "bend": 70 }, "hips": { "move": [0.1, 0, -0.1], "turn": 15 }, "leftFingers": { "curl": 50 } });
    ok(&mut s, "pose.set", json!({ "armature": "Rig", "bones": pose, "frame": 5 }));
    ok(&mut s, "pose.copy", json!({ "from": "Rig", "frame": 5, "to": "Other" }));
    let (a, sk) = skeleton(&s.doc, "Rig").unwrap();
    let (p, q) = (rig_bones(&mut s, "Rig", 5.0), rig_bones(&mut s, "Other", 5.0));
    for i in 0..a.bones.len() {
        let (u, v) = (Vec3::from(p[i].matrix3.y_axis).normalize(), Vec3::from(q[i].matrix3.y_axis).normalize());
        let n = sk.name(i);
        if n.contains("Arm") || n.contains("Leg") || n.contains("Hand") {
            assert!(u.dot(v) > 0.998, "{n} {u} {v}");
        }
    }
    // the whole animation as well
    ok(&mut s, "pose.set", json!({ "armature": "Rig", "bones": { "leftUpperArm": { "raise": 120, "forward": 0 } }, "frame": 25 }));
    ok(&mut s, "pose.reset", json!({ "armature": "Other" }));
    ok(&mut s, "anim.copy", json!({ "from": "Rig", "to": "Other", "offset": 3 }));
    for f in [5.0, 14.0, 25.0] {
        let (u, v) = (bone_at(&mut s, "Rig", "leftLowerArm", f), bone_at(&mut s, "Other", "leftLowerArm", f + 3.0));
        assert!(Vec3::from(u.matrix3.y_axis).normalize().dot(Vec3::from(v.matrix3.y_axis).normalize()) > 0.998, "{f}");
    }

    let left = bone_at(&mut s, "Rig", "leftHand", 5.0);
    let right = bone_at(&mut s, "Rig", "rightFoot", 5.0);
    ok(&mut s, "pose.mirror", json!({ "armature": "Rig", "frame": 5 }));
    let flip = |v: Vec3A| Vec3A::new(-v.x, v.y, v.z);
    assert!(bone_at(&mut s, "Rig", "rightHand", 5.0).translation.abs_diff_eq(flip(left.translation), 1e-4));
    assert!(bone_at(&mut s, "Rig", "leftFoot", 5.0).translation.abs_diff_eq(flip(right.translation), 1e-4));
    ok(&mut s, "anim.mirror", json!({ "objects": "Rig" }));
    assert!(bone_at(&mut s, "Rig", "leftHand", 5.0).translation.abs_diff_eq(left.translation, 1e-4));

    // the same angles come back
    let i = ok(&mut s, "pose.info", json!({ "armature": "Rig", "frame": 5, "bones": ["leftUpperArm", "leftLowerArm"] }));
    let v = &i["bones"]["LeftUpperArm"];
    for (k, x) in [("raise", 30.0), ("forward", 60.0), ("twist", 20.0)] {
        assert!((v[k].as_f64().unwrap() - x).abs() < 0.11, "{i}");
    }
    s.doc.scene_mut().frame_current = 5.0;
    ok(&mut s, "anim.clear", json!({ "objects": "Rig" }));
    ok(&mut s, "pose.reset", json!({ "armature": "Rig" }));
    let rest = rig_bones(&mut s, "Rig", 1.0);
    assert!((0..a.bones.len()).all(|i| rest[i].abs_diff_eq(sk.rest(i), 1e-4)));
}

#[test]
fn baking_keeps_the_movement() {
    let mut s = Session::with(Doc::startup());
    ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig" }));
    ok(&mut s, "anim.keys", json!({ "object": "Light", "path": "location", "keys": [[1, 0.4, -0.3, 1.2], [20, 0.2, -0.5, 1.5]] }));
    ok(&mut s, "constraint.add", json!({ "object": "Rig", "bone": "LeftLowerArm", "type": "IK", "target": "Light" }));
    ok(&mut s, "constraint.add", json!({ "object": "Camera", "type": "TRACK_TO", "target": "Light" }));
    ok(&mut s, "driver.add", json!({ "objects": "Cube", "path": "location.z", "expression": "sin(frame / 5)" }));
    s.doc.object_mut("Cube").unwrap().parent = Some("Light".into());
    let names = ["Rig", "Camera", "Cube"];
    let frames: Vec<f32> = (1..=20).map(|f| f as f32).collect();
    let before = s.range(&names, &frames).unwrap();
    assert!(before[0][0].bones[0] != Affine3A::IDENTITY);
    let r = ok(&mut s, "anim.bake", json!({ "objects": names, "frame_start": 1, "frame_end": 20 }));
    let after = s.range(&names, &frames).unwrap();
    for (n, (a, b)) in names.iter().zip(before.iter().zip(&after)) {
        for (a, b) in a.iter().zip(b) {
            assert!(a.matrix_world.abs_diff_eq(b.matrix_world, 2e-4), "{n} at {}: {r}", a.frame);
            assert!(a.bones.iter().zip(b.bones.iter()).all(|(a, b)| a.abs_diff_eq(*b, 2e-4)), "{n} at {}", a.frame);
        }
    }
    s.doc.object_mut("Light").unwrap().animation = AnimData::default();
    let free = s.range(&names, &[20.0]).unwrap();
    assert!(free[0][0].bones.iter().zip(after[0][19].bones.iter()).all(|(a, b)| a.abs_diff_eq(*b, 1e-4)), "nothing hangs on the target any more");
}

#[test]
fn skeletons_can_be_edited() {
    let mut s = Session::with(Doc::empty());
    for (p, n) in [("human", 54), ("chain", 4), ("quadruped", 30), ("bird", 19)] {
        let r = ok(&mut s, "armature.add", json!({ "preset": p, "name": p }));
        assert_eq!(r["bones"], n, "{r}");
        let (a, sk) = skeleton(&s.doc, p).unwrap();
        // a positive turn around X takes every knee, elbow and finger its natural way
        assert!(sk.order().len() == n && a.bones.values().all(|b| b.length() > 0.004));
    }
    ok(&mut s, "armature.add", json!({ "name": "Own", "bones": [
        { "name": "Hand.L", "parent": "Arm.L", "length": 0.2 },
        { "name": "Root", "tail": [0, 0, 1] },
        { "name": "Arm.L", "parent": "Root", "head": [0.2, 0, 1], "tail": [0.7, 0, 1], "roll": 90 } ] }));
    let (a, _) = skeleton(&s.doc, "Own").unwrap();
    assert!(a.bones["Hand.L"].use_connect && a.bones["Hand.L"].tail.abs_diff_eq(vec3(0.9, 0.0, 1.0), 1e-6));
    ok(&mut s, "anim.key", json!({ "objects": "Own", "path": "bone.Arm.L.rotation", "frame": 1, "value": [0, 0, 30] }));
    let r = ok(&mut s, "armature.edit", json!({ "object": "Own", "mirror": true }));
    assert_eq!(r["bones"], 5, "{r}");
    ok(&mut s, "armature.edit", json!({ "object": "Own", "move": { "Arm.L": { "tail": [0.7, 0, 1.2] } }, "rename": { "Arm.L": "Upper.L" } }));
    let (a, _) = skeleton(&s.doc, "Own").unwrap();
    assert_eq!(a.bones["Hand.L"].head, vec3(0.7, 0.0, 1.2));
    assert_eq!(a.bones["Hand.L"].parent.as_deref(), Some("Upper.L"));
    assert!(s.doc.actions[0].fcurves.iter().all(|f| f.data_path.contains("Upper.L")));
    ok(&mut s, "armature.edit", json!({ "object": "Own", "remove": ["Upper.L"] }));
    assert_eq!(skeleton(&s.doc, "Own").unwrap().0.bones["Hand.L"].parent.as_deref(), Some("Root"));
}

#[test]
fn other_rigs_are_recognised() {
    let guess = |names: &[(&str, &str)]| {
        let bones = names.iter().map(|(n, p)| (n.to_string(), Bone { parent: (!p.is_empty()).then(|| p.to_string()), ..Default::default() })).collect();
        guess_roles(&Armature { bones, ..Default::default() })
    };
    let m = guess(&[("mixamorig:Hips", ""), ("mixamorig:Spine", "mixamorig:Hips"), ("mixamorig:Spine1", "mixamorig:Spine"), ("mixamorig:Spine2", "mixamorig:Spine1"), ("mixamorig:Neck", "mixamorig:Spine2"), ("mixamorig:Head", "mixamorig:Neck"),
        ("mixamorig:LeftShoulder", "mixamorig:Spine2"), ("mixamorig:LeftArm", "mixamorig:LeftShoulder"), ("mixamorig:LeftForeArm", "mixamorig:LeftArm"), ("mixamorig:LeftHand", "mixamorig:LeftForeArm"), ("mixamorig:LeftHandIndex1", "mixamorig:LeftHand"),
        ("mixamorig:LeftHandIndex2", "mixamorig:LeftHandIndex1"), ("mixamorig:LeftUpLeg", "mixamorig:Hips"), ("mixamorig:LeftLeg", "mixamorig:LeftUpLeg"), ("mixamorig:LeftFoot", "mixamorig:LeftLeg"), ("mixamorig:LeftToeBase", "mixamorig:LeftFoot")]);
    for (r, b) in [("chest", "Spine1"), ("upperChest", "Spine2"), ("leftUpperArm", "LeftArm"), ("leftLowerArm", "LeftForeArm"), ("leftLowerLeg", "LeftLeg"), ("leftToes", "LeftToeBase"), ("leftIndexIntermediate", "LeftHandIndex2")] {
        assert_eq!(m[r], format!("mixamorig:{b}"));
    }
    let u = guess(&[("pelvis", ""), ("spine_01", "pelvis"), ("spine_02", "spine_01"), ("neck_01", "spine_02"), ("head", "neck_01"), ("clavicle_r", "spine_02"), ("upperarm_r", "clavicle_r"), ("lowerarm_r", "upperarm_r"), ("hand_r", "lowerarm_r"), ("upperarm_l", "spine_02"), ("thigh_l", "pelvis"), ("calf_l", "thigh_l"), ("foot_l", "calf_l"), ("ball_l", "foot_l")]);
    assert_eq!((&*u["rightLowerArm"], &*u["leftLowerLeg"], &*u["chest"], &*u["leftToes"]), ("lowerarm_r", "calf_l", "spine_02", "ball_l"));
    assert!(guess(&[("Bone", ""), ("Tail", "Bone")]).is_empty());
}

#[test]
fn an_elbow_points_to_its_pole() {
    for (bone, wrist, goal, side) in [("LeftLowerArm", "leftHand", vec3(0.35, -0.25, 1.25), 1.0), ("RightLowerLeg", "rightFoot", vec3(-0.1, -0.1, 0.35), -1.0)] {
        for pole in [vec3(side, 1.0, 0.6), vec3(side * 0.6, -1.5, 1.0), vec3(side * 0.4, 0.3, 3.0)] {
            let mut s = Session::with(Doc::empty());
            ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig" }));
            for (n, at) in [("Goal", goal), ("Pole", pole)] {
                s.doc.add_object(n, Object { location: at, ..Object::new(ObjectData::Empty) });
            }
            let r = ok(&mut s, "constraint.add", json!({ "object": "Rig", "bone": bone, "type": "IK", "target": "Goal", "settings": { "pole_target": "Pole" } }));
            assert_eq!(r["constraint"]["chain_count"], 2);
            let (a, b, c) = (bone_at(&mut s, "Rig", &bone.replace("Lower", "Upper"), 1.0).translation, bone_at(&mut s, "Rig", bone, 1.0).translation, bone_at(&mut s, "Rig", wrist, 1.0).translation);
            assert!(Vec3::from(c).distance(goal) < 2e-3, "{c} {goal}");
            let axis = (c - a).normalize();
            let off = |p: Vec3A| ((p - a) - axis * (p - a).dot(axis)).normalize();
            assert!(off(b).dot(off(pole.into())) > 0.999, "{bone} {pole}: {} {}", off(b), off(pole.into()));
        }
    }
}

#[test]
fn copies_of_a_dance_are_shifted_and_noise_is_the_same_every_time() {
    let mut s = Session::with(Doc::startup());
    let cube = s.doc.object("Cube").unwrap().clone();
    for i in 1..4 {
        s.doc.add_object(&format!("Cube.{i:03}"), Object { animation: AnimData::default(), ..(*cube).clone() });
    }
    ok(&mut s, "anim.keys", json!({ "object": "Cube", "path": "location.z", "keys": [[1, 0], [11, 1], [21, 0]] }));
    ok(&mut s, "anim.cycle", json!({ "objects": "Cube" }));
    ok(&mut s, "anim.copy", json!({ "from": "Cube", "to": "Cube.0*", "offset": 4 }));
    let z = |s: &mut Session, n: &str, f: f32| s.range(&[n], &[f]).unwrap()[0][0].matrix_world.translation.z;
    for f in [30.0, 47.0, 71.5] {
        let first = z(&mut s, "Cube", f);
        assert!((first - z(&mut s, "Cube", f + 20.0)).abs() < 1e-4, "goes round");
        assert!((first - z(&mut s, "Cube.003", f + 12.0)).abs() < 1e-4);
    }
    ok(&mut s, "anim.noise", json!({ "objects": "Camera", "seed": 3 }));
    let a = s.range(&["Camera"], &[10.0, 20.0]).unwrap();
    s.undo();
    ok(&mut s, "anim.noise", json!({ "objects": "Camera", "seed": 3 }));
    let b = s.range(&["Camera"], &[10.0, 20.0]).unwrap();
    assert_eq!(a[0][0].matrix_world, b[0][0].matrix_world);
    assert!(a[0][0].matrix_world != a[0][1].matrix_world);
    // on twos: the pose changes every second frame only
    ok(&mut s, "anim.hold", json!({ "objects": "Cube", "step": 2 }));
    assert_eq!(z(&mut s, "Cube", 5.0), z(&mut s, "Cube", 6.0));
    assert!(z(&mut s, "Cube", 6.0) != z(&mut s, "Cube", 7.0));
}

#[test]
fn a_turntable_goes_round_once_without_a_hitch() {
    let mut s = Session::with(Doc::startup());
    let r = ok(&mut s, "anim.turntable", json!({ "objects": "Cube", "frame_start": 1, "frame_end": 100 }));
    let frames: Vec<f32> = (1..=101).step_by(10).map(|f| f as f32).collect();
    let v = s.range(&["Cube"], &frames).unwrap().remove(0);
    let turned: Vec<f32> = v.windows(2).map(|w| Vec3::from(w[0].matrix_world.matrix3.x_axis).angle_between(w[1].matrix_world.matrix3.x_axis.into()).to_degrees()).collect();
    assert!(turned.iter().all(|a| (a - 36.0).abs() < 0.7), "{r}: {turned:?}");
}

/// Bind real characters (JSON from vrm2json.py) to their human bones only and compare with the weights their makers painted.
#[test]
#[ignore = "needs GENGA_FIGURES=folder with vrm2json.py output"]
fn real_characters() {
    let Ok(dir) = std::env::var("GENGA_FIGURES") else { return };
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    for f in files {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let v: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        let v3 = |v: &Value| -> Vec3 { serde_json::from_value::<[f32; 3]>(v.clone()).unwrap().into() };
        let mut a = Armature { humanoid: serde_json::from_value(v["humanoid"].clone()).unwrap(), ..Default::default() };
        let all: IndexMap<String, Value> = v["bones"].as_array().unwrap().iter().map(|b| (b["name"].as_str().unwrap().to_string(), b.clone())).collect();
        for (n, b) in &all {
            if !a.humanoid.values().any(|h| h == n) { continue }
            let mut p = b["parent"].as_str();
            while let Some(q) = p.filter(|q| !a.humanoid.values().any(|h| h == q)) { p = all[q]["parent"].as_str() }
            a.bones.insert(n.clone(), Bone { parent: p.map(String::from), head: v3(&b["head"]), tail: v3(&b["tail"]), ..Default::default() });
        }
        let mut s = Session::with(Doc::empty());
        s.doc.add_armature("Rig", a.clone());
        s.doc.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
        let mut names = vec![];
        for m in v["meshes"].as_array().unwrap() {
            let points: Vec<Vec3> = m["points"].as_array().unwrap().iter().map(v3).collect();
            let tris: Vec<[u32; 3]> = serde_json::from_value(m["tris"].clone()).unwrap();
            let mut mesh = Mesh::from_polygons(points, &tris, &[]).unwrap();
            mesh.set_smooth(true);
            let n = s.doc.add_mesh(m["name"].as_str().unwrap(), mesh);
            names.push(s.doc.add_object(&n, Object::new(ObjectData::Mesh(n.clone()))));
        }
        let t = std::time::Instant::now();
        let r = s.call("armature.bind", json!({ "armature": "Rig", "objects": names })).unwrap();
        let took = t.elapsed();
        // half the sum of differences, over vertices that only human bones move
        let (mut diff, mut count, mut worst) = (0.0, 0, IndexMap::<String, (f32, u32)>::new());
        for (n, m) in names.iter().zip(v["meshes"].as_array().unwrap()) {
            let mesh = s.doc.mesh_of(n).unwrap();
            let (js, ws): (Vec<[String; 4]>, Vec<[f32; 4]>) = (serde_json::from_value(m["joints"].clone()).unwrap(), serde_json::from_value(m["weights"].clone()).unwrap());
            for (i, (j, w)) in js.iter().zip(&ws).enumerate() {
                if j.iter().zip(w).any(|(j, w)| *w > 0.0 && !a.bones.contains_key(j)) { continue }
                let mut d: IndexMap<&str, f32> = IndexMap::new();
                j.iter().zip(w).for_each(|(j, w)| *d.entry(j).or_default() += w);
                mesh.deform.of(i).iter().for_each(|w| *d.entry(&mesh.vertex_groups[w.group as usize]).or_default() -= w.weight);
                let e = d.values().map(|x| x.abs()).sum::<f32>() / 2.0;
                (diff, count) = (diff + e, count + 1);
                let main = j.iter().zip(w).max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
                let x = worst.entry(a.humanoid.iter().find(|(_, b)| *b == main).unwrap().0.clone()).or_default();
                *x = (x.0 + e, x.1 + 1);
            }
        }
        let mut worst: Vec<_> = worst.into_iter().map(|(k, (e, n))| (e / n as f32, k, n)).collect();
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        eprintln!("{name}: {took:?}, {:?}, off by {:.1}% on {count} verts; worst {:?}", r.warnings, 100.0 * diff / count.max(1) as f32, worst.iter().take(7).map(|(e, k, n)| format!("{k} {:.0}% ({n})", e * 100.0)).collect::<Vec<_>>());
        let b = s.eval().bounds();
        let (tall, at) = (b.size().z, b.center());
        let mut p = Picture::new(6 * 420, 840);
        let poses = [
            json!({}),
            json!({ "leftUpperArm": { "raise": 8 }, "rightUpperArm": { "raise": 8 }, "leftLowerArm": { "bend": 15 }, "rightLowerArm": { "bend": 15 }, "head": { "turn": 35, "lean": 10 } }),
            json!({ "leftUpperArm": { "raise": 100 }, "leftLowerArm": { "bend": 100, "twist": 0 }, "rightUpperArm": { "raise": 20, "twist": -50 }, "rightLowerArm": { "bend": 100 }, "hips": { "lean": 6 } }),
            json!({ "leftUpperLeg": { "forward": 85 }, "leftLowerLeg": { "bend": 85 }, "rightUpperLeg": { "forward": 85, "out": 12 }, "rightLowerLeg": { "bend": 85 }, "leftUpperArm": { "raise": 5, "forward": 35 }, "rightUpperArm": { "raise": 5, "forward": 35 }, "leftLowerArm": { "bend": 40 }, "rightLowerArm": { "bend": 40 } }),
            json!({ "leftUpperLeg": { "forward": 40 }, "leftLowerLeg": { "bend": 15 }, "rightUpperLeg": { "forward": -25 }, "rightLowerLeg": { "bend": 45 }, "rightFoot": { "bend": -25 }, "leftUpperArm": { "raise": 10, "forward": -35 }, "rightUpperArm": { "raise": 10, "forward": 45 }, "rightLowerArm": { "bend": 60 }, "leftLowerArm": { "bend": 20 }, "spine": { "turn": 10, "bend": 5 } }),
            json!({ "leftUpperArm": { "raise": 172 }, "rightUpperArm": { "raise": 90, "forward": 80 }, "leftFingers": { "curl": 70 }, "rightFingers": { "curl": 10 }, "chest": { "bend": -10 } }),
        ];
        for (i, b) in poses.iter().enumerate() {
            s.call("pose.set", json!({ "armature": "Rig", "bones": b, "reset": true })).unwrap();
            draw(&mut s, &mut p, [i * 420, 0, 418, 418], vec3(-0.4, 1.0, -0.2), at, tall * 0.56, false);
            draw(&mut s, &mut p, [i * 420, 420, 418, 418], vec3(0.6, -1.0, -0.1), at + Vec3::Z * tall * 0.12, tall * 0.33, false);
        }
        save(&p, &format!("real_{name}.png"));
    }
}

#[test]
#[ignore = "speed"]
fn binding_is_fast() {
    for _ in 0..3 {
        let mut s = person(0.0071, json!({}));
        let t = std::time::Instant::now();
        ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
        eprintln!("bind {} verts: {:?}", s.doc.mesh("Body").unwrap().vert_count(), t.elapsed());
    }
}

#[test]
fn rigid_and_envelope_weights() {
    let mut s = person(0.03, json!({}));
    let r = ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body", "method": "envelope", "max_influences": 3 }));
    assert_eq!(r["bound"][0]["object"], "Body");
    let m = s.doc.mesh("Body").unwrap().clone();
    for v in 0..m.vert_count() {
        let w = m.deform.of(v);
        assert!((1..=3).contains(&w.len()) && (w.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-4);
    }
    ok(&mut s, "armature.bind", json!({ "objects": "Body", "method": "empty" }));
    let m = s.doc.mesh("Body").unwrap();
    assert!(m.deform.weights.is_empty() && m.vertex_groups.iter().any(|g| g == "Hips"));
    // a robot: every block of one mesh goes with one bone
    ok(&mut s, "armature.add", json!({ "preset": "chain", "name": "Arm", "count": 3, "length": 3, "location": [5, 0, 0] }));
    let (mut points, mut faces) = (vec![], vec![]);
    for i in 0..3 {
        points.extend((0..8).map(|k| (vec3((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2 & 1) as f32) - 0.5) * 0.8 + Vec3::Z * (i as f32 + 0.5)));
        faces.extend([[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].map(|f| f.map(|v: u32| v + i * 8)));
    }
    s.doc.add_mesh("Blocks", Mesh::from_polygons(points, &faces, &[]).unwrap());
    let mut o = Object::new(ObjectData::Mesh("Blocks".into()));
    o.location.x = 5.0;
    s.doc.add_object("Blocks", o);
    ok(&mut s, "armature.bind", json!({ "armature": "Arm", "objects": "Blocks", "method": "rigid" }));
    let m = s.doc.mesh("Blocks").unwrap().clone();
    for v in 0..24 {
        let w = m.deform.of(v);
        assert_eq!((w.len(), w[0].group, w[0].weight), (1, m.deform.of(v / 8 * 8)[0].group, 1.0));
    }
    let used: IndexSet<u32> = (0..24).map(|v| m.deform.of(v)[0].group).collect();
    assert_eq!(used.len(), 3);
}

/// Steps with planted feet, swinging arms and a loop, as an agent would key it.
#[test]
fn a_walk() {
    let mut s = person(0.0125, json!({}));
    ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
    let (step, stride) = (12.0, 0.62);
    let steps = 6;
    let rest = bone_at(&mut s, "Rig", "leftFoot", 1.0).translation;
    for k in 0..=steps {
        let f = 1.0 + k as f32 * step;
        let left_ahead = k % 2 == 0;
        let y = -(k as f32) * stride;
        let swing = if left_ahead { 1.0 } else { -1.0 };
        ok(&mut s, "anim.key", json!({ "objects": "Rig", "path": "location", "frame": f, "value": [0, y, 0], "interpolation": "linear" }));
        for (g, drop) in [(f, -0.07), (f + step / 2.0, -0.02)] {
            if g > 1.0 + steps as f32 * step { continue }
            let t = if g == f { swing } else { 0.0 };
            ok(&mut s, "pose.set", json!({ "frame": g, "bones": {
                "hips": { "move": [0, 0, drop], "turn": -8.0 * t }, "chest": { "turn": 12.0 * t }, "head": { "turn": -4.0 * t },
                "leftUpperArm": { "raise": 8, "forward": -28.0 * t }, "rightUpperArm": { "raise": 8, "forward": 28.0 * t },
                "leftLowerArm": { "bend": 20.0 - 10.0 * t }, "rightLowerArm": { "bend": 20.0 + 10.0 * t }, "fingers": { "curl": 25 },
            } }));
        }
    }
    // the feet when the body moves: the one that stands stays where it is until it is lifted
    for k in 0..=steps {
        let f = 1.0 + k as f32 * step;
        let left_ahead = k % 2 == 0;
        let y = -(k as f32) * stride;
        for (side, x, ahead) in [("left", rest.x, left_ahead), ("right", -rest.x, !left_ahead)] {
            let foot = format!("{side}Foot");
            let at = |y: f32, z: f32| json!([x, y, rest.z + z]);
            ok(&mut s, "pose.reach", json!({ "bone": foot, "frame": f, "target": at(y + if ahead { -stride / 2.0 } else { stride / 2.0 }, 0.0) }));
            if k < steps {
                for q in [0.25, 0.5, 0.75] {
                    let g = f + q * step;
                    let (gy, lift) = if ahead { (y - stride / 2.0, 0.0) } else { (y + stride / 2.0 - 2.0 * stride * q, 0.12 * (std::f32::consts::PI * q).sin()) };
                    ok(&mut s, "pose.reach", json!({ "bone": foot, "frame": g, "target": at(gy, lift) }));
                }
            }
        }
    }
    // feet do not slide while they stand, between the keys either
    let frames: Vec<f32> = (0..=(steps as usize * 24)).map(|i| 1.0 + i as f32 / 2.0).collect();
    let r = s.range(&["Rig"], &frames).unwrap().remove(0);
    let a = skeleton(&s.doc, "Rig").unwrap().0;
    let foot = ["leftFoot", "rightFoot"].map(|b| find_bone(&a, b).unwrap());
    let mut slip: f32 = 0.0;
    for (i, x) in r.iter().enumerate() {
        let k = ((frames[i] - 1.0) / step).floor().min(steps as f32 - 1.0) as usize;
        let stands = foot[k % 2];
        let p = (x.matrix_world * x.bones[stands]).translation;
        let want = -(k as f32) * stride - stride / 2.0;
        slip = slip.max((p.y - want).abs()).max((p.z - rest.z).abs());
        assert_eq!(a.bones.len(), x.bones.len());
    }
    assert!(slip < 0.03, "slips by {slip}");
    let mut p = Picture::new(8 * 250, 2 * 500);
    for i in 0..16 {
        s.doc.scene_mut().frame_current = 1.0 + i as f32 * 3.0;
        let y = -(i as f32 * 3.0) / step * stride;
        draw(&mut s, &mut p, [i % 8 * 250, i / 8 * 500, 248, 498], vec3(-1.0, 0.35, -0.12), vec3(0.0, y, 0.88), 0.55, false);
    }
    save(&p, "walk.png");
}

#[test]
fn keys_move_copy_and_bend_exactly() {
    let mut s = Session::with(Doc::startup());
    ok(&mut s, "anim.keys", json!({ "object": "Cube", "path": "rotation.z", "keys": [[1, 0], [10, 90], [20, 0]] }));
    let frames = |s: &Session| s.doc.actions[0].fcurves[0].keyframes.iter().map(|k| (k.frame, k.value.to_degrees().round())).collect::<Vec<_>>();
    // the gesture again, 30 frames later
    ok(&mut s, "anim.retime", json!({ "objects": "Cube", "offset": 30, "copy": true }));
    assert_eq!(frames(&s), [(1.0, 0.0), (10.0, 90.0), (20.0, 0.0), (31.0, 0.0), (40.0, 90.0), (50.0, 0.0)]);
    // one key slides onto another one and replaces it
    ok(&mut s, "anim.retime", json!({ "objects": "Cube", "offset": 10, "frame_start": 40, "frame_end": 40 }));
    assert_eq!(frames(&s), [(1.0, 0.0), (10.0, 90.0), (20.0, 0.0), (31.0, 0.0), (50.0, 90.0)]);
    let e = s.call("anim.retime", json!({ "objects": "Cube", "offset": 10, "frame_start": 60 })).unwrap_err().to_string();
    assert!(e.contains("no keys between"), "{e}");
    // a handle that overshoots to 120 degrees
    ok(&mut s, "anim.interpolation", json!({ "objects": "Cube", "path": "rotation.z", "frame_start": 1, "frame_end": 1, "handle_right": [3, 120] }));
    ok(&mut s, "anim.interpolation", json!({ "objects": "Cube", "path": "rotation.z", "frame_start": 10, "frame_end": 10, "handle_left": [3, 30] }));
    let c = &s.doc.actions[0].fcurves[0];
    let (a, b) = (&c.keyframes[0], &c.keyframes[1]);
    assert_eq!((a.handle_right[0], b.handle_left[0]), (4.0, 7.0));
    assert!((a.handle_right[1].to_degrees() - 120.0).abs() < 1e-3 && (b.handle_left[1].to_degrees() - 120.0).abs() < 1e-3);
    // cubic in time: 0, 120, 120, 90 at the middle
    assert!((c.eval(5.5).to_degrees() - (3.0 * 120.0 + 3.0 * 120.0 + 90.0) / 8.0).abs() < 1e-3, "{}", c.eval(5.5).to_degrees());
    ok(&mut s, "anim.interpolation", json!({ "objects": "Cube", "path": "rotation.z", "mute": true }));
    assert!(s.matrix_world("Cube").unwrap().matrix3.abs_diff_eq(Mat3A::IDENTITY, 1e-5));
}

/// Whatever an agent sends: an answer or an error, never a crash, and a scene that still evaluates.
#[test]
fn nonsense_is_refused_politely() {
    let mut rng = Rng::new(7);
    let base = {
        let mut s = person(0.06, json!({}));
        ok(&mut s, "armature.bind", json!({ "armature": "Rig", "objects": "Body" }));
        ok(&mut s, "armature.add", json!({ "preset": "chain", "name": "Tail", "count": 4 }));
        s.doc.add_camera("Cam", Camera::default());
        s.doc.add_object("Cam", Object::new(ObjectData::Camera("Cam".into())));
        ok(&mut s, "anim.key", json!({ "objects": "Rig", "path": "location", "frame": 5, "value": [0, 1, 0] }));
        ok(&mut s, "anim.key", json!({ "objects": "Rig", "path": "location", "frame": 25, "value": [0, 0, 0] }));
        ok(&mut s, "pose.set", json!({ "armature": "Rig", "bones": { "leftUpperArm": { "raise": 40 } }, "frame": 3 }));
        s.doc
    };
    let words = ["Rig", "Body", "Tail", "Cam", "LeftHand", "leftHand", "Bone.001", "Head", "location", "rotation.z", "location.x", "scale", "", "*", "Nobody", "pose.bones[\"Head\"].rotation_quaternion", "expression.x",
        "human", "chain", "bird", "quadruped", "IK", "CHILD_OF", "TRACK_TO", "LIMIT_DISTANCE", "DAMPED_TRACK", "ARMATURE", "FOLLOW_PATH", "SHRINKWRAP", "smooth", "BOUNCE", "hold", "x * 2", "1/0", "x +", "ADD", "MULTIPLY", "auto", "rigid", "heat", "envelope", "Action", "RigAction", "\u{1F600}", "raise", "WORLD", "LOCAL"];
    fn value(rng: &mut Rng, words: &[&str], depth: usize) -> Value {
        let n = |rng: &mut Rng| [json!(0), json!(1), json!(-1), json!(3.5), json!(1e9), json!(-1e30), json!(1e-20), json!(24), json!(100)][rng.index(9)].clone();
        match rng.index(if depth > 2 { 6 } else { 10 }) {
            0..=2 => json!(words[rng.index(words.len())]),
            3 | 4 => n(rng),
            5 => [json!(true), json!(false), Value::Null][rng.index(3)].clone(),
            6 => json!((0..3).map(|_| n(rng)).collect::<Vec<_>>()),
            7 => json!((0..rng.index(4)).map(|_| value(rng, words, depth + 1)).collect::<Vec<_>>()),
            _ => Value::Object((0..rng.index(4)).map(|_| (words[rng.index(words.len())].to_string(), value(rng, words, depth + 1))).collect()),
        }
    }
    // a value that fits what the schema asks for, most of the time
    fn fitting(rng: &mut Rng, words: &[&str], schema: &Value) -> Value {
        if rng.index(8) == 0 { return value(rng, words, 0) }
        if let Some(e) = schema["enum"].as_array() { return e[rng.index(e.len())].clone() }
        if let Some(l) = schema["anyOf"].as_array() { let k = rng.index(l.len()); return fitting(rng, words, &l[k]) }
        let ty = match &schema["type"] { Value::Array(l) => l[rng.index(l.len())].clone(), t => t.clone() };
        match ty.as_str() {
            Some("string") => json!(words[rng.index(words.len())]),
            Some("number") => [json!(0), json!(1), json!(-7.5), json!(12), json!(1e7)][rng.index(5)].clone(),
            Some("integer") => json!(rng.index(6)),
            Some("boolean") => json!(rng.index(2) == 0),
            Some("array") => json!((0..rng.index(5)).map(|_| fitting(rng, words, &schema["items"])).collect::<Vec<_>>()),
            Some("object") => match schema["properties"].as_object() {
                Some(p) => Value::Object(p.iter().filter_map(|(k, v)| (rng.index(3) > 0).then(|| (k.clone(), fitting(rng, words, v)))).collect()),
                None => value(rng, words, 1),
            },
            _ => value(rng, words, 0),
        }
    }
    let names: Vec<&str> = registry().iter().map(|o| o.name).filter(|n| ["anim.", "marker.", "nla.", "driver.", "constraint.", "armature.", "pose."].iter().any(|p| n.starts_with(p))).collect();
    let rounds: usize = std::env::var("GENGA_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(4);
    let mut worked = 0;
    for round in 0..rounds {
        let mut s = Session::with(base.clone());
        for _ in 0..150 {
            let name = names[rng.index(names.len())];
            let def = registry().get(name).unwrap();
            let mut p = serde_json::Map::new();
            for (k, v, required) in def.params() {
                if required || rng.index(3) == 0 { p.insert(k.into(), fitting(&mut rng, &words, v)); }
            }
            let p = Value::Object(p);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let r = s.call(name, p.clone());
                s.doc.scene_mut().frame_current = rng.index(40) as f32;
                s.eval();
                r.map_err(|e| e.to_string())
            }));
            match r {
                Ok(Ok(_)) => worked += 1,
                Ok(Err(e)) => assert!(e.len() > 8, "{name} {p}: {e}"),
                Err(_) => panic!("round {round}: {name} {p}"),
            }
        }
    }
    eprintln!("{worked} of {} random calls did something", rounds * 150);
    assert!(worked > rounds * 15, "{worked}");
}

#[test]
fn things_drive_along_a_curve() {
    let mut s = Session::with(Doc::empty());
    let points = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0]].map(|p| CurvePoint { co: vec3(p[0], p[1], 0.0), ..Default::default() });
    let c = Curve { splines: vec![Spline { kind: SplineKind::Poly, points: points.into(), ..Default::default() }], ..Default::default() };
    // wakes up when genga_geo::curve is more than a stub
    if genga_geo::curve::Path::of(&c, 0).points.is_empty() {
        return;
    }
    s.doc.add_curve("Road", c);
    s.doc.add_object("Road", Object { location: vec3(0.0, 0.0, 1.0), ..Object::new(ObjectData::Curve("Road".into())) });
    for n in ["Car", "Bus"] {
        s.doc.add_object(n, Object { location: vec3(9.0, 9.0, 9.0), ..Default::default() });
    }
    ok(&mut s, "anim.path", json!({ "objects": ["Car", "Bus"], "curve": "Road", "frame_start": 1, "frame_end": 9, "gap": 0.25, "interpolation": "linear" }));
    let mut at = |n: &str, f: f32| s.range(&[n], &[f]).unwrap()[0][0].matrix_world;
    assert!(Vec3::from(at("Car", 1.0).translation).abs_diff_eq(Vec3::Z, 1e-5));
    assert!(Vec3::from(at("Car", 4.0).translation).abs_diff_eq(vec3(3.0, 0.0, 1.0), 1e-5));
    assert!(Vec3::from(at("Car", 9.0).translation).abs_diff_eq(vec3(4.0, 4.0, 1.0), 1e-5));
    assert!(Vec3::from(at("Bus", 4.0).translation).abs_diff_eq(vec3(1.0, 0.0, 1.0), 1e-5));
    // the front (-Y) goes first, the roof stays up
    for (f, d) in [(1.0, Vec3::X), (9.0, Vec3::Y)] {
        let m = at("Car", f).matrix3;
        assert!(Vec3::from(-m.y_axis).abs_diff_eq(d, 1e-4) && Vec3::from(m.z_axis).abs_diff_eq(Vec3::Z, 1e-4), "{f}: {m:?}");
    }
    let r = s.call("anim.path", json!({ "objects": "Car", "curve": "Bus" })).unwrap_err().to_string();
    assert!(r.contains("Road"), "{r}");
}

/// Characters from other programs have their own bone names; the standard human names work everywhere.
#[test]
fn standard_bone_names_work_everywhere() {
    let mut s = Session::with(Doc::empty());
    ok(&mut s, "armature.add", json!({ "preset": "human", "name": "Rig" }));
    ok(&mut s, "armature.edit", json!({ "object": "Rig", "rename": { "LeftHand": "J_Hand_L", "LeftLowerArm": "J_Arm2_L", "Head": "J_Head" }, "add": [{ "name": "hat", "parent": "head", "length": 0.2 }] }));
    assert_eq!(s.doc.armature("Rig").unwrap().bones["hat"].parent.as_deref(), Some("J_Head"));
    ok(&mut s, "object.add", json!({ "type": "empty", "name": "Goal", "location": [0.4, -0.4, 1.2] }));
    let r = ok(&mut s, "constraint.add", json!({ "object": "Rig", "bone": "leftLowerArm", "type": "IK", "target": "Goal" }));
    assert_eq!(r["bone"], "J_Arm2_L");
    ok(&mut s, "constraint.add", json!({ "object": "Goal", "type": "COPY_ROTATION", "target": "Rig", "target_bone": "head", "name": "Turn" }));
    ok(&mut s, "constraint.set", json!({ "object": "Goal", "constraint": "Turn", "target_bone": "leftHand" }));
    assert_eq!(s.doc.object("Goal").unwrap().constraints[0].kind.targets(), [("Rig", "J_Hand_L")]);
    ok(&mut s, "constraint.set", json!({ "object": "Rig", "bone": "leftLowerArm", "constraint": "IK", "influence": 0.5 }));
    ok(&mut s, "driver.add", json!({ "objects": "Goal", "path": "scale.x", "expression": "1 + h", "variables": { "h": { "object": "Rig", "bone": "head", "world": "location.z" } } }));
    ok(&mut s, "anim.bake", json!({ "objects": "Rig", "bones": ["leftLowerArm"], "frame_start": 1, "frame_end": 3 }));
    let e = s.call("constraint.add", json!({ "object": "Rig", "bone": "leftElbow", "type": "IK", "target": "Goal" })).unwrap_err().to_string();
    assert!(e.contains("did you mean"), "{e}");
}
