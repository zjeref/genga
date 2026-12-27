mod common;
use common::*;
use genga_core::*;
use genga_sim::*;

/// A head at z = 2 with a strand of `n` bones of 10 cm hanging down behind it.
fn hair(n: usize, f: impl FnOnce(&mut SpringChain)) -> Armature {
    let mut a = Armature::default();
    a.bones.insert("head".into(), Bone { head: vec3(0.0, 0.0, 2.0), tail: vec3(0.0, 0.0, 2.2), ..Default::default() });
    for i in 0..n {
        let z = 2.0 - 0.1 * i as f32;
        let parent = if i == 0 { "head".into() } else { format!("h{}", i - 1) };
        a.bones.insert(format!("h{i}"), Bone { parent: Some(parent), head: vec3(0.0, 0.1, z), tail: vec3(0.0, 0.1, z - 0.1), use_connect: i > 0, ..Default::default() });
    }
    let mut c = SpringChain { name: "hair".into(), bones: (0..n).map(|i| format!("h{i}")).collect(), ..Default::default() };
    f(&mut c);
    a.springs.push(c);
    a
}
fn rest(a: &Armature) -> Vec<Affine3A> {
    a.bones.values().map(|b| Affine3A::from_mat4(b.rest_matrix())).collect()
}
fn tips(a: &Armature, m: &[(usize, Affine3A)]) -> Vec<Vec3> {
    m.iter().map(|(b, m)| m.transform_point3(Vec3::Y * a.bones[*b].length())).collect()
}

#[test]
fn hanging_hair_stays_where_it_is() {
    let a = hair(5, |c| c.gravity = 0.3);
    let r = rest(&a);
    let mut c = SpringCache::default();
    let mut i = |_: f32| SpringInput { pose: r.clone().into(), object_to_world: Affine3A::IDENTITY, fields: vec![] };
    for f in [1.0, 2.0, 60.0, -10.0, 60.5] {
        let m = c.bones(1, T, &a, f, &mut i);
        assert_eq!(m.len(), 5);
        for (b, m) in &*m {
            assert!(m.abs_diff_eq(r[*b], 1e-4), "frame {f}");
        }
    }
}

#[test]
fn starts_settled_and_does_not_jitter() {
    // sideways bones under strong gravity: at the first frame they already hang
    let mut a = hair(4, |c| { c.gravity = 2.0; c.stiffness = 0.5; });
    for i in 0..4 {
        let b = &mut a.bones[&*format!("h{i}")];
        (b.head, b.tail) = (vec3(0.0, 0.1 + 0.1 * i as f32, 2.0), vec3(0.0, 0.2 + 0.1 * i as f32, 2.0));
    }
    let r = rest(&a);
    let mut c = SpringCache::default();
    let mut i = |_: f32| SpringInput { pose: r.clone().into(), object_to_world: Affine3A::IDENTITY, fields: vec![] };
    let first = tips(&a, &c.bones(1, T, &a, 1.0, &mut i));
    assert!(first[3].z < 1.75, "{first:?}");
    let mut last = first.clone();
    for f in 2..80 {
        let now = tips(&a, &c.bones(1, T, &a, f as f32, &mut i));
        assert!(now.iter().zip(&last).all(|(a, b)| a.distance(*b) < 1e-4), "frame {f} moves");
        last = now;
    }
}

#[test]
fn swing_is_the_same_at_any_frame_rate_and_order() {
    let a = hair(5, |c| { c.stiffness = 0.6; c.drag = 0.2; c.gravity = 0.5; });
    let r = rest(&a);
    // the head goes sideways and back within a second
    let walk = |s: f32| at((s.clamp(0.0, 1.0) * std::f32::consts::TAU).sin() * 0.3, 0.0, 0.0);
    let run = |fps: f32, s: f32| {
        let mut i = |f: f32| SpringInput { pose: r.clone().into(), object_to_world: walk((f - 1.0) / fps), fields: vec![] };
        tips(&a, &SpringCache::default().bones(1, SimTime { fps, ..T }, &a, 1.0 + s * fps, &mut i))[4]
    };
    for s in [0.5, 1.0, 1.5] {
        let (x, y) = (run(24.0, s), run(120.0, s));
        assert!(x.distance(y) < 0.03, "{s} s: {x} {y}");
    }
    let mut i = |f: f32| SpringInput { pose: r.clone().into(), object_to_world: walk((f - 1.0) / 24.0), fields: vec![] };
    let (mut p, mut q) = (SpringCache::default(), SpringCache::default());
    (1..60).for_each(|f| { p.bones(1, T, &a, f as f32, &mut i); });
    let mut swung = 0.0f32;
    for f in [50.0, 10.0, 59.0, 30.0] {
        assert_eq!(*q.bones(1, T, &a, f, &mut i), *p.bones(1, T, &a, f, &mut i));
        swung = swung.max((tips(&a, &p.bones(1, T, &a, f, &mut i))[4] - vec3(0.0, 0.1, 1.5)).length());
    }
    assert!(swung > 0.05, "hardly swings: {swung}");
}

#[test]
fn stays_out_of_the_body_and_bones_keep_their_length() {
    let a = hair(6, |c| {
        c.stiffness = 0.2;
        c.gravity = 1.0;
        c.colliders = vec![SpringCollider { bone: "head".into(), offset: vec3(0.0, -0.6, 0.0), tail: vec3(0.0, 0.0, 0.0), radius: 0.08 }];
    });
    let r = rest(&a);
    let mut c = SpringCache::default();
    // running forwards and backwards presses the hair against the neck
    let mut i = |f: f32| SpringInput { pose: r.clone().into(), object_to_world: Affine3A::from_scale_rotation_translation(Vec3::splat(1.5), Quat::IDENTITY, vec3(0.0, ((f - 1.0) * 0.3).sin(), 0.0)), fields: vec![] };
    for f in 1..100 {
        let m = c.bones(1, T, &a, f as f32, &mut i);
        let t = tips(&a, &m);
        for (k, p) in t.iter().enumerate() {
            let z = p.z.clamp(1.4, 2.0);
            assert!(p.distance(vec3(0.0, 0.0, z)) > 0.1 - 2e-3, "frame {f} bone {k}: {p}");
            let head = Vec3::from(m[k].1.translation);
            assert!((p.distance(head) - 0.1).abs() < 1e-4);
            if k > 0 {
                assert!(head.distance(t[k - 1]) < 1e-4, "torn apart");
            }
        }
    }
}

#[test]
fn a_cut_to_another_place_takes_the_hair_along() {
    let a = hair(5, |_| {});
    let r = rest(&a);
    let mut c = SpringCache::default();
    let mut i = |f: f32| SpringInput { pose: r.clone().into(), object_to_world: if f < 20.0 { Affine3A::IDENTITY } else { Affine3A::from_rotation_translation(Quat::from_rotation_z(2.5), vec3(30.0, 5.0, 0.0)) }, fields: vec![] };
    for f in 18..24 {
        for (b, m) in &*c.bones(1, T, &a, f as f32, &mut i) {
            assert!(m.abs_diff_eq(r[*b], 2e-3), "frame {f}");
        }
    }
}

#[test]
fn unknown_bones_are_reported() {
    let mut a = hair(2, |_| {});
    a.springs[0].bones.push("nose".into());
    let r = rest(&a);
    let mut c = SpringCache::default();
    assert_eq!(c.bones(1, T, &a, 5.0, &mut |_| SpringInput { pose: r.clone().into(), object_to_world: Affine3A::IDENTITY, fields: vec![] }).len(), 2);
    assert!(c.warnings()[0].contains("nose"));
    assert!(SpringCache::default().bones(1, T, &Armature::default(), 5.0, &mut |_| unreachable!()).is_empty());
}

#[test]
fn a_skirt_with_a_limit_stays_closed_at_any_speed() {
    let mut a = Armature::default();
    a.bones.insert("hips".into(), Bone { head: vec3(0.0, 0.0, 1.0), tail: vec3(0.0, 0.0, 1.1), ..Default::default() });
    for i in 0..8 {
        let (y, x) = (i as f32 * std::f32::consts::TAU / 8.0).sin_cos();
        let p = |r: f32, z: f32| vec3(x * r, y * r, z);
        for (k, (from, to)) in [(p(0.12, 1.0), p(0.16, 0.8)), (p(0.16, 0.8), p(0.2, 0.6))].into_iter().enumerate() {
            let parent = if k == 0 { "hips".into() } else { format!("s{i}_0") };
            a.bones.insert(format!("s{i}_{k}"), Bone { parent: Some(parent), head: from, tail: to, use_connect: k > 0, ..Default::default() });
        }
        a.springs.push(SpringChain { name: format!("s{i}"), bones: vec![format!("s{i}_0"), format!("s{i}_1")], stiffness: 2.0, drag: 0.5, gravity: 0.1, limit: 35.0, ..Default::default() });
    }
    let r = rest(&a);
    let mut c = SpringCache::default();
    // stands for ten frames, then goes off at 8 m/s
    let mut i = |f: f32| SpringInput { pose: r.clone().into(), object_to_world: Affine3A::from_translation(vec3(0.0, (f - 10.0).max(0.0) * -8.0 / T.fps, 0.0)), fields: vec![] };
    let mut most = 0.0f32;
    for f in 1..60 {
        for (b, m) in &*c.bones(1, T, &a, f as f32, &mut i) {
            let own = r[*b].inverse() * *m;
            if a.bones.get_index(*b).unwrap().0.ends_with("_0") {
                let (axis, was) = (Vec3::from(m.y_axis), Vec3::from(r[*b].y_axis));
                let out = Vec3::from(r[*b].translation).truncate().extend(0.0);
                let angle = axis.angle_between(was).to_degrees();
                if axis.dot(out) > was.dot(out) { most = most.max(angle) }
                assert!(axis.cross(was).normalize_or_zero().dot(out).abs() < 1e-3, "it leaves its plane");
            }
            assert!(own.is_finite());
        }
    }
    assert!(most > 20.0 && most < 35.1, "{most}");
}
