//! Parents, constraints, bones and drivers against matrices the real Blender 5.3.1 computed.
//! `GENGA_CASES=folder` runs other cases than the stored ones.
use genga_core::*;
use genga_eval::{Evaluator, Quality};

fn cases(name: &str) -> Vec<Value> {
    let dir = std::env::var("GENGA_CASES").unwrap_or(format!("{}/tests/blender", env!("CARGO_MANIFEST_DIR")));
    serde_json::from_str(&std::fs::read_to_string(format!("{dir}/{name}.json")).unwrap()).unwrap()
}
fn matrix(v: &Value) -> Affine3A {
    let f: Vec<f32> = v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
    Affine3A::from_mat4(Mat4::from_cols_slice(&f))
}
fn far(a: &Affine3A, b: &Affine3A) -> f32 {
    a.to_cols_array().iter().zip(b.to_cols_array()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}
fn compare(name: &str, tolerance: f32) {
    let all = cases(name);
    let (mut bad, mut worst) = (vec![], 0f32);
    let short = std::env::var("GENGA_SHORT").is_ok();
    for c in &all {
        let l = file::from_value(c["doc"].clone()).unwrap();
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        let mut e = Evaluator::new();
        let s = e.eval(&l.doc, 1.0, Quality::Viewport);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        let mut off: Vec<String> = vec![];
        let mut check = |what: String, have: &Affine3A, want: &Value| {
            let d = far(have, &matrix(want));
            worst = worst.max(d);
            if d.is_nan() || d > tolerance {
                off.push(format!("{what} {d:.5}\n      have {have:?}\n      want {:?}", matrix(want)));
            }
        };
        for (o, m) in c["want"]["objects"].as_object().unwrap() {
            check(format!("object {o}"), &s.objects[o].matrix_world, m);
        }
        for (o, bones) in c["want"]["bones"].as_object().unwrap() {
            let ObjectData::Armature(a) = &l.doc.object(o).unwrap().data else { panic!() };
            for (b, m) in bones.as_object().unwrap() {
                check(format!("bone {o}.{b}"), &s.objects[o].bones[l.doc.armatures[a].bones.get_index_of(b).unwrap()], m);
            }
        }
        if !off.is_empty() {
            let show = if short { off[0].split('\n').next().unwrap().into() } else { off.iter().take(3).cloned().collect::<Vec<_>>().join("\n    ") };
            bad.push(format!("{} {}{show}", c["name"], if short { "" } else { "\n    " }));
        }
    }
    assert!(bad.is_empty(), "{name}: {} of {} differ, worst {worst}\n{}", bad.len(), all.len(), bad.iter().take(if short { 200 } else { 12 }).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn parents() {
    compare("parents", 1e-4);
}
#[test]
fn object_constraints() {
    compare("constraints", 1e-4);
}
#[test]
fn bones() {
    compare("bones", 1e-4);
}
#[test]
fn bone_constraints() {
    compare("boneconstraints", 1e-4);
}
#[test]
fn drivers() {
    compare("drivers", 5e-4);
}
#[test]
fn shrinkwrap() {
    compare("shrinkwrap", 1e-4);
}
#[test]
fn follow_path() {
    // wakes up when genga_geo::curve is more than a stub
    let line = Curve { splines: vec![Spline { kind: SplineKind::Poly, points: [0.0, 1.0].map(|x| CurvePoint { co: Vec3::X * x, ..Default::default() }).into(), ..Default::default() }], ..Default::default() };
    if genga_geo::curve::Path::of(&line, 0).points.is_empty() {
        return;
    }
    compare("followpath", 2e-3);
}
