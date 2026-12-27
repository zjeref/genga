//! Constraints that mix the target's transform with the own one, against the real Blender 5.3.1.

use genga_core::*;
use genga_eval::{Evaluator, Quality};

#[test]
fn copies_mixed_with_the_own_transform() {
    #[rustfmt::skip]
    let cases: [(Value, [f32; 12]); 12] = [
        (json!({"type": "COPY_TRANSFORMS", "mix_mode": "BEFORE_FULL"}), [0.9731, -1.3131, -0.2525, 1.241, 1.6091, 0.9993, -0.3019, 1.123, 0.0353, -2.012, 1.2261, 5.0958]),
        (json!({"type": "COPY_TRANSFORMS", "mix_mode": "BEFORE"}), [0.8103, -1.0867, -0.7062, 1.241, 1.5833, 0.6588, 0.1112, 1.123, 0.2768, -0.5873, 1.4314, 5.0958]),
        (json!({"type": "COPY_TRANSFORMS", "mix_mode": "AFTER"}), [0.7385, -1.2168, 0.4419, 0.4521, 1.6011, 0.6274, 0.1423, 4.5618, -0.3619, 0.2928, 1.5312, 0.3769]),
        (json!({"type": "COPY_TRANSFORMS", "mix_mode": "AFTER_SPLIT"}), [0.7385, -1.2168, 0.4419, 1.4, 1.6011, 0.6274, 0.1423, 1.8, -0.3619, 0.2928, 1.5312, 4.1]),
        (json!({"type": "COPY_ROTATION", "mix_mode": "BEFORE"}), [0.5402, -1.5525, -0.3531, 0.4, 1.0555, 0.9412, 0.0556, -0.2, 0.1845, -0.839, 0.7157, 1.1]),
        (json!({"type": "COPY_ROTATION", "mix_mode": "AFTER", "invert_x": true, "invert_z": true}), [1.0657, 0.8823, -0.1036, 0.4, -0.0887, 0.8299, 0.7255, -0.2, 0.5445, -1.5915, 0.3209, 1.1]),
        (json!({"type": "COPY_ROTATION", "mix_mode": "ADD", "use_y": false}), [0.5972, -1.7321, -0.0381, 0.4, 0.9301, 0.8387, 0.3782, -0.2, -0.4673, -0.5444, 0.7039, 1.1]),
        (json!({"type": "COPY_SCALE", "use_offset": true, "use_x": false, "use_z": false}), [1.0832, -0.5313, 0.1623, 0.4, 0.2196, 1.0713, 0.4938, -0.2, -0.4673, -0.7281, 0.6081, 1.1]),
        (json!({"type": "COPY_LOCATION", "use_offset": true, "invert_x": true}), [1.0832, -0.7589, 0.1623, -0.6, 0.2196, 1.5304, 0.4938, 1.8, -0.4673, -1.0401, 0.6081, 4.1]),
        (json!({"type": "STRETCH_TO", "rest_length": 2.0, "keep_axis": "PLANE_X"}), [0.6876, 0.35, 0.2036, 0.3, 0.0724, 1.2, -0.5566, -0.4, -0.2339, 1.4, 0.4262, 0.2]),
        (json!({"type": "STRETCH_TO", "rest_length": 2.0, "keep_axis": "PLANE_Z"}), [0.6491, 0.35, 0.3049, 0.3, 0.1554, 1.2, -0.5393, -0.4, -0.2955, 1.4, 0.386, 0.2]),
        (json!({"type": "STRETCH_TO", "rest_length": 2.0, "keep_axis": "SWING_Y"}), [0.6693, 0.35, 0.2575, 0.3, 0.1163, 1.2, -0.5491, -0.4, -0.267, 1.4, 0.4062, 0.2]),
    ];
    for (mut c, want) in cases {
        let stretch = c["type"] == "STRETCH_TO";
        let mut d = Doc::empty();
        let target = Object { location: vec3(1.0, 2.0, 3.0), rotation_euler: vec3(0.3, -0.5, 0.8), scale: vec3(1.5, 0.7, 2.0), ..Default::default() };
        d.add_object("T", target);
        let mut own = if stretch {
            Object { location: vec3(0.3, -0.4, 0.2), rotation_euler: vec3(0.4, 0.7, -0.3), ..Default::default() }
        } else {
            Object { location: vec3(0.4, -0.2, 1.1), rotation_euler: vec3(-0.6, 0.4, 0.2), scale: vec3(1.2, 2.0, 0.8), ..Default::default() }
        };
        c["target"] = json!("T");
        own.constraints.push(Constraint::new(serde_json::from_value(c.clone()).unwrap()));
        d.add_object("O", own);
        let m = Evaluator::new().eval(&d, 1.0, Quality::Viewport).objects["O"].matrix_world;
        for (i, want) in want.into_iter().enumerate() {
            let (row, column) = (i / 4, i % 4);
            let have = if column == 3 { m.translation[row] } else { m.matrix3.col(column)[row] };
            assert!((have - want).abs() < 3e-4, "{c}: row {row} column {column} is {have}, Blender {want}");
        }
    }
}

#[test]
fn armature_constraint_blends_like_skin() {
    let mut d = Doc::empty();
    let mut targets = vec![];
    for (n, x, weight) in [("A", 1.0, 1.0), ("B", -1.0, 3.0)] {
        let at = vec3(x, 0.0, 0.0);
        d.add_object(n, Object { location: at, ..Default::default() });
        targets.push(WeightedTarget { target: Some(n.into()), weight, inverse_matrix: Mat4::from_translation(-at), ..Default::default() });
    }
    let mut o = Object { location: vec3(0.0, 0.0, 2.0), ..Default::default() };
    o.constraints.push(Constraint::new(ConstraintKind::Armature { targets }));
    d.add_object("O", o);
    let at = |d: &Doc| Vec3::from(Evaluator::new().eval(d, 1.0, Quality::Viewport).objects["O"].matrix_world.translation);
    assert!((at(&d) - vec3(0.0, 0.0, 2.0)).length() < 1e-5);
    d.object_mut("B").unwrap().location.y += 4.0;
    assert!((at(&d) - vec3(0.0, 3.0, 2.0)).length() < 1e-5, "three of four shares: {}", at(&d));
    d.rename(Kind::Object, "B", "Boat").unwrap();
    assert!(d.broken_refs().is_empty() && (at(&d).y - 3.0).abs() < 1e-5, "references follow a new name");
}
