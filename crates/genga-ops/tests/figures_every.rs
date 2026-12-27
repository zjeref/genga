//! Figures on twos, camera on ones: what the film shows between two drawings.
use genga_core::*;
use genga_eval::drawing;
use genga_ops::Session;
use std::sync::Arc;

/// Mira goes to the right with a cup in the hand, a ball rolls, the camera looks from the front.
fn session(camera: Value) -> Session {
    let mut s = Session::new();
    for (op, p) in [
        ("file.new", json!({ "empty": true })),
        ("scene.set", json!({ "fps": 24, "frame_start": 1, "frame_end": 48, "figures_every": 2 })),
        ("render.settings", json!({ "engine": "TOON", "device": "CPU", "samples": 1 })),
        ("object.add", json!({ "type": "plane", "name": "Floor", "size": 30 })),
        ("object.add", json!({ "type": "uv_sphere", "name": "Ball", "size": 0.6, "location": [1.5, 2, 0.3] })),
        ("anim.keys", json!({ "object": "Ball", "path": "location.x", "keys": [[1, 1.0], [48, 3.0]], "interpolation": "linear" })),
        ("character.create", json!({ "name": "Mira", "preset": "girl", "location": [0, 0, 0] })),
        ("anim.keys", json!({ "object": "Mira", "path": "location.x", "keys": [[1, 0.0], [48, 5.0]], "interpolation": "linear" })),
        ("object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.08, 0.08, 0.1], "location": [-0.3, -0.2, 0.9] })),
        ("camera.add", json!({ "name": "Cam", "location": [0, -5, 1.2], "rotation": [90, 0, 0], "lens": 35 })),
        ("anim.keys", camera),
    ] {
        s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    }
    let hand = s.doc.armatures["Mira"].bones.keys().cloned().find(|n| n.to_lowercase().contains("hand")).unwrap();
    s.call("constraint.add", json!({ "object": "Cup", "type": "CHILD_OF", "target": "Mira", "target_bone": hand })).unwrap();
    s
}
fn standing() -> Value { json!({ "object": "Cam", "path": "location.z", "keys": [[1, 1.2], [48, 1.6]], "interpolation": "linear" }) }
fn along() -> Value { json!({ "object": "Cam", "path": "location.x", "keys": [[1, 0.0], [48, 5.0]], "interpolation": "linear" }) }

/// All corners of a thing in the world.
fn corners(e: &EvalScene, whose: impl Fn(&str) -> bool) -> Vec<Vec3> {
    e.instances.iter().filter(|i| whose(&i.object)).flat_map(|i| i.mesh.positions.iter().map(|p| i.transform.transform_point3(*p)).collect::<Vec<_>>()).collect()
}
fn far(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert!(!a.is_empty() && a.len() == b.len(), "{} and {} corners", a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max)
}

#[test]
fn a_figure_holds_its_drawing_and_everything_else_goes_on() {
    let mut s = session(standing());
    let doc = s.doc.clone();
    let hers = |n: &str| !["Floor", "Ball"].contains(&n);
    assert!(corners(&s.picture_render(&doc, 1.0, 1.0), |n| n == "Cup").len() > 10);
    for f in [1.0, 2.0, 3.0, 4.0, 11.0, 12.0] {
        let shown = s.picture_render(&doc, f, f);
        let (at, now) = (s.eval_render(&doc, drawing(&doc.scene, f)), s.eval_render(&doc, f));
        // body, hair, clothes and the cup are of one drawing
        assert_eq!(far(&corners(&shown, hers), &corners(&at, hers)), 0.0, "frame {f}");
        assert_eq!(far(&corners(&shown, |n| n == "Ball"), &corners(&now, |n| n == "Ball")), 0.0, "frame {f}");
        assert_eq!(shown.camera.as_ref().unwrap().transform, now.camera.as_ref().unwrap().transform);
        assert_eq!(shown.objects["Mira"].matrix_world, at.objects["Mira"].matrix_world);
        assert_eq!(shown.instances.len(), now.instances.len());
    }
    let (two, three) = (s.picture_render(&doc, 2.0, 2.0), s.picture_render(&doc, 3.0, 3.0));
    assert!(far(&corners(&two, hers), &corners(&three, hers)) > 0.15);
}

#[test]
fn motion_blur_is_for_the_camera_and_the_place_only() {
    let mut s = session(standing());
    let doc = s.doc.clone();
    let (a, b) = (s.picture_render(&doc, 5.0, 5.0), s.picture_render(&doc, 5.0, 5.4));
    assert_eq!(far(&corners(&a, |n| n != "Ball"), &corners(&b, |n| n != "Ball")), 0.0);
    assert!(far(&corners(&a, |n| n == "Ball"), &corners(&b, |n| n == "Ball")) > 0.01);
    assert!(a.camera.as_ref().unwrap().transform != b.camera.as_ref().unwrap().transform);
}

#[test]
fn where_the_camera_runs_along_the_held_figure_does_too() {
    let mut s = session(along());
    let doc = s.doc.clone();
    let place = |e: &EvalScene| { let v = corners(e, |n| n == "Cup"); let m = v.iter().sum::<Vec3>() / v.len() as f32; e.camera.as_ref().unwrap().project(m, 1600, 900) };
    let (three, four) = (s.picture_render(&doc, 3.0, 3.0), s.picture_render(&doc, 4.0, 4.0));
    let (a, b) = (place(&three), place(&four));
    // the place slides 3 % of the width; she only shakes a little
    assert!((a - b).truncate().length() < 0.0125, "{a} {b}");
    let floor = |e: &EvalScene| e.camera.as_ref().unwrap().project(vec3(0.0, 0.0, 1.0), 1600, 900).x;
    assert!((floor(&three) - floor(&four)).abs() > 0.015);
    // the drawing itself is the same
    let shape = |e: &EvalScene| -> Vec<Vec3> { let v = corners(e, |n| n == "Cup"); v.iter().map(|p| *p - v[0]).collect() };
    assert!(far(&shape(&three), &shape(&four)) < 1e-4);
}

#[test]
fn a_cut_has_a_new_drawing_and_one_means_off() {
    let mut s = session(standing());
    s.call("marker.add", json!({ "name": "Cut", "frame": 10, "camera": "Cam" })).unwrap();
    let sc = &s.doc.scene;
    assert_eq!([1.0, 2.0, 3.0, 8.0, 9.0, 10.0, 11.0, 12.0].map(|f| drawing(sc, f)), [1.0, 1.0, 3.0, 7.0, 9.0, 10.0, 10.0, 12.0]);
    s.call("scene.set", json!({ "figures_every": 1 })).unwrap();
    let doc = s.doc.clone();
    assert!(Arc::ptr_eq(&s.picture_render(&doc, 4.0, 4.0), &s.eval_render(&doc, 4.0)));
    let e = s.call("scene.set", json!({ "figures_every": 0 })).unwrap_err().to_string();
    assert!(e.contains("1 (off)"), "{e}");
}
