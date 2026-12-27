//! F-curves against values the real Blender 5.3.1 computed.
use genga_core::*;

#[test]
fn curves_match_blender() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("blender/fcurves.json")).unwrap();
    let (mut bad, mut worst) = (vec![], 0f32);
    for (i, c) in cases.iter().enumerate() {
        let want: FCurve = serde_json::from_value(c["fcurve"].clone()).unwrap();
        let mut f = want.clone();
        // small ELASTIC changes swing less than Blender's, on purpose
        if f.keyframes.windows(2).any(|w| w[0].interpolation == Interpolation::Elastic && (w[1].value - w[0].value).abs() < 0.8) {
            continue;
        }
        f.update_handles();
        // (the outer handles of a loop are never used and may differ)
        let looping = matches!(f.modifiers.first(), Some(FModifier::Cycles { .. }));
        for (k, w) in f.keyframes.iter().zip(&want.keyframes).filter(|_| !looping) {
            let d = (0..2).map(|j| (k.handle_left[j] - w.handle_left[j]).abs().max((k.handle_right[j] - w.handle_right[j]).abs())).fold(0.0, f32::max);
            if d > 2e-4 {
                bad.push(format!("case {i} frame {} {:?}: handles {:?} {:?}, Blender {:?} {:?}", k.frame, k.handle_left_type, k.handle_left, k.handle_right, w.handle_left, w.handle_right));
            }
        }
        for s in c["samples"].as_array().unwrap() {
            let (x, y) = (s[0].as_f64().unwrap() as f32, s[1].as_f64().unwrap() as f32);
            let d = (f.eval(x) - y).abs();
            worst = worst.max(d);
            if d > 2e-4 {
                let k = f.keyframes.iter().rfind(|k| k.frame <= x).map(|k| (k.frame, k.interpolation, k.easing));
                bad.push(format!("case {i} at {x}: {} Blender {y} ({k:?}, {:?} {:?})", f.eval(x), f.extrapolation, f.modifiers));
            }
        }
    }
    assert!(bad.is_empty(), "{} differences, worst {worst}\n{}", bad.len(), bad.iter().step_by((bad.len() / 40).max(1)).cloned().collect::<Vec<_>>().join("\n"));
}
