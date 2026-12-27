//! Inverse kinematics: against the real Blender 5.3.1 where the answer is unique (does it reach the
//! target, does the pole decide the same bend), and on its own for everything else.
use genga_core::*;
use genga_eval::{Evaluator, Quality};

fn turn(m: &Affine3A) -> Quat {
    Quat::from_mat3a(&Mat3A::from_cols(m.x_axis.normalize(), m.y_axis.normalize(), m.z_axis.normalize()))
}

#[test]
fn reaches_and_bends_like_blender() {
    let dir = std::env::var("GENGA_CASES").unwrap_or(format!("{}/tests/blender", env!("CARGO_MANIFEST_DIR")));
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/ik.json")).unwrap()).unwrap();
    let (mut bad, mut compared) = (vec![], 0);
    let v3 = |m: &Value, col: usize| vec3(m[col * 4].as_f64().unwrap() as f32, m[col * 4 + 1].as_f64().unwrap() as f32, m[col * 4 + 2].as_f64().unwrap() as f32);
    for c in &cases {
        let l = file::from_value(c["doc"].clone()).unwrap();
        let mut e = Evaluator::new();
        let s = e.eval(&l.doc, 1.0, Quality::Viewport);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        let ObjectData::Armature(a) = &l.doc.objects["Rig"].data else { panic!() };
        let a = &l.doc.armatures[a];
        let rig = &s.objects["Rig"];
        let n = a.bones.len() - 1;
        let (name, tip) = a.bones.get_index(n).unwrap();
        let k = l.doc.objects["Rig"].pose.bones[name].constraints[0].kind.clone();
        let ConstraintKind::Ik { pole_target, use_rotation, .. } = k else { panic!() };
        let end = |m: &Affine3A| rig.matrix_world.transform_point3(m.transform_point3(Vec3::Y * tip.length()));
        let goal = Vec3::from(s.objects["Target"].matrix_world.translation);
        let scale = rig.matrix_world.matrix3.x_axis.length();
        let root = rig.matrix_world.transform_point3(rig.bones[1].translation.into());
        let total: f32 = a.bones.values().skip(1).map(|b| b.length()).sum::<f32>() * scale;
        let want = &c["want"]["bones"]["Rig"];
        let blender_end = rig.matrix_world.transform_point3(v3(&want[name], 3) + v3(&want[name], 1) * tip.length());
        let (have, theirs) = (end(&rig.bones[n]).distance(goal), blender_end.distance(goal));
        let far = goal.distance(root) > total;
        // With "rotation" Genga gives the last bone exactly the target's rotation and brings it as near as
        // the other bones allow; Blender mixes both goals when they cannot be met together.
        if use_rotation {
            let off = turn(&(rig.matrix_world * rig.bones[n])).angle_between(turn(&s.objects["Target"].matrix_world));
            if off > 3e-3 {
                bad.push(format!("{}: {off} rad from the target's rotation", c["name"]));
            }
        } else if have > if far { theirs + 1e-3 } else { 1e-3 } {
            bad.push(format!("{}: {have} from the target, Blender {theirs}", c["name"]));
        }
        // Two bones and a pole: only one answer. A chain that is nearly straight bends towards the pole
        // in Genga; Blender keeps whatever small bend it has.
        if pole_target.is_some() && n == 2 && !use_rotation && !far {
            let mut free = l.doc.clone();
            free.object_mut("Rig").unwrap().pose.bones.get_mut(name).unwrap().constraints[0].mute = true;
            let f = Evaluator::new().eval(&free, 1.0, Quality::Viewport);
            let f = &f.objects["Rig"].bones;
            if f[1].matrix3.y_axis.angle_between(f[2].matrix3.y_axis) < 0.15 {
                continue;
            }
            compared += 1;
            let d = Vec3::from(rig.bones[2].translation).distance(v3(&want[name], 3));
            if d > 2e-3 {
                bad.push(format!("{}: elbow {} Blender {}", c["name"], Vec3::from(rig.bones[2].translation), v3(&want[name], 3)));
            }
            // and the bones are rolled the same way
            for (i, b) in [(1, "B0"), (2, "B1")] {
                let x = Vec3::from(rig.bones[i].matrix3.x_axis);
                if x.distance(v3(&want[b], 0)) > 5e-3 {
                    bad.push(format!("{}: {b} side {x} Blender {}", c["name"], v3(&want[b], 0)));
                }
            }
        }
    }
    assert!(compared > cases.len() / 6, "{compared}");
    assert!(bad.is_empty(), "{} problems in {} cases\n{}", bad.len(), cases.len(), bad.iter().step_by((bad.len() / 40).max(1)).cloned().collect::<Vec<_>>().join("\n"));
}
