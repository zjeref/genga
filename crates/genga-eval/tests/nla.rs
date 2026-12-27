//! Stacks of NLA strips against values the real Blender 5.3.1 computed.
use genga_core::*;
use genga_eval::{Evaluator, Quality};

#[test]
fn strips_match_blender() {
    let dir = std::env::var("GENGA_CASES").unwrap_or(format!("{}/tests/blender", env!("CARGO_MANIFEST_DIR")));
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/nla.json")).unwrap()).unwrap();
    let (mut bad, mut worst, mut n) = (vec![], 0f32, 0);
    for c in &cases {
        let l = file::from_value(c["doc"].clone()).unwrap();
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        let quat = l.doc.objects["O"].rotation_mode == RotationMode::Quaternion;
        let mut e = Evaluator::new();
        for w in c["want"].as_array().unwrap() {
            let w: Vec<f32> = w.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
            let f = w[0];
            let s = e.range(&l.doc, &["O"], &[f]).unwrap();
            assert_eq!(e.eval(&l.doc, f, Quality::Viewport).objects["O"].matrix_world, s[0][0].matrix_world, "{} at {f} {} {:?}", c["name"], c["doc"], s[0][0].object);
            let o = &s[0][0].object;
            // Blender leaves the last value where nothing plays, we go back to the stored one
            let strips: Vec<&NlaStrip> = l.doc.objects["O"].animation.nla_tracks.iter().filter_map(|t| t.strips.iter().rev().find(|s| s.frame_start <= f).filter(|s| s.hold || f <= s.frame_end)).collect();
            let plays = |p: &str| strips.iter().any(|s| l.doc.actions[&s.action].fcurves.iter().any(|c| c.data_path == p));
            let r = if quat { 4 } else { 3 };
            let mut check = |path: &str, have: &[f32], want: &[f32]| {
                if !plays(path) {
                    return;
                }
                n += 1;
                let d = have.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                worst = worst.max(d);
                if d.is_nan() || d > 2e-4 {
                    bad.push(format!("case {} at {f}, {path}: {have:?} Blender {want:?}", c["name"]));
                }
            };
            check("location", &o.location.to_array(), &w[1..4]);
            let q = o.rotation_quaternion;
            if quat { check("rotation_quaternion", &[q.w, q.x, q.y, q.z], &w[4..8]) } else { check("rotation_euler", &o.rotation_euler.to_array(), &w[4..7]) }
            check("scale", &o.scale.to_array(), &w[4 + r..7 + r]);
        }
    }
    assert!(bad.is_empty(), "{} of {n} differ, worst {worst}\n{}", bad.len(), bad.iter().step_by((bad.len() / 30).max(1)).cloned().collect::<Vec<_>>().join("\n"));
}
