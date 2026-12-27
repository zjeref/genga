//! `cargo test --release -p genga-eval --test speed -- --ignored --nocapture`
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use std::time::Instant;

/// Milliseconds of processor time used by all threads: tells something on a busy machine, too.
fn cpu() -> f64 {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return 0.0 };
    tasks.flatten().filter_map(|t| std::fs::read_to_string(t.path().join("schedstat")).ok()?.split(' ').next()?.parse::<f64>().ok()).sum::<f64>() / 1e6
}

fn time(name: &str, goal: f64, frames: std::ops::Range<usize>, mut f: impl FnMut(usize)) {
    let (n, start) = (frames.len(), cpu());
    let mut ms: Vec<f64> = frames
        .map(|i| {
            let t = Instant::now();
            f(i);
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let used = (cpu() - start) / n as f64;
    ms.sort_by(f64::total_cmp);
    println!("{name}: best {:.2} ms, median {:.2} ms, slowest {:.2} ms (goal {goal} ms); {used:.2} ms of processor time", ms[0], ms[ms.len() / 2], ms[ms.len() - 1]);
}

fn crowd(shared: bool) -> Doc {
    let mut d = Doc::empty();
    d.add_material("M", Material::default());
    let mesh = Primitive::UvSphere { segments: 16, rings: 8, radius: 0.4 }.build();
    d.add_mesh("Ball", mesh.clone());
    for i in 0..10_000 {
        let data = if shared { "Ball".into() } else { d.add_mesh("Own", mesh.clone()) };
        d.add_object("Ball", Object { location: vec3((i % 100) as f32, (i / 100) as f32, 0.0), materials: vec![Some("M".into())], ..Object::new(ObjectData::Mesh(data)) });
    }
    d
}

#[test]
#[ignore = "measures speed, needs --release"]
fn ten_thousand_objects() {
    for shared in [true, false] {
        let mut d = crowd(shared);
        let mut e = Evaluator::new();
        let t = Instant::now();
        e.eval(&d, 1.0, Quality::Viewport);
        println!("shared mesh {shared}: first frame {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        time("  nothing changed", 0.2, 0..50, |_| {
            e.eval(&d, 1.0, Quality::Viewport);
        });
        time("  dragging one", 2.0, 0..50, |i| {
            d.object_mut("Ball.5000").unwrap().location.z = i as f32 * 0.01;
            e.eval(&d, 1.0, Quality::Viewport);
        });
        d.key(Kind::Object, "Ball.0077", "location", 1.0, &[0.0; 3], Interpolation::Linear).or_else(|_| d.key(Kind::Object, "Ball.077", "location", 1.0, &[0.0; 3], Interpolation::Linear)).unwrap();
        let name = if d.objects.contains_key("Ball.0077") { "Ball.0077" } else { "Ball.077" };
        d.key(Kind::Object, name, "location", 100.0, &[9.0; 3], Interpolation::Linear).unwrap();
        e.eval(&d, 1.0, Quality::Viewport);
        time("  playing, one moves", 2.0, 0..60, |i| {
            e.eval(&d, 2.0 + i as f32, Quality::Viewport);
        });
    }
}

#[test]
#[ignore = "measures speed, needs --release"]
fn everything_moves() {
    let mut d = crowd(true);
    let names: Vec<String> = d.objects.keys().cloned().collect();
    for (i, n) in names.iter().enumerate() {
        let p = d.objects[n].location;
        d.key(Kind::Object, n, "location", 1.0, &p.to_array(), Interpolation::Bezier).unwrap();
        d.key(Kind::Object, n, "location", 100.0, &[i as f32 * 0.01, 5.0, 3.0], Interpolation::Bezier).unwrap();
    }
    let mut e = Evaluator::new();
    e.eval(&d, 1.0, Quality::Viewport);
    time("10,000 animated objects", 10.0, 0..60, |i| {
        e.eval(&d, 2.0 + i as f32, Quality::Viewport);
    });
}

/// 100 bones, 40 shape keys, 50,000 vertices with 4 weights each, all of it animated.
fn character(n: usize) -> Doc {
    let mut d = Doc::empty();
    let mut a = Armature::default();
    for i in 0..100 {
        let (limb, k) = (i / 10, i % 10);
        let x = limb as f32 * 0.1 - 0.5;
        a.bones.insert(format!("B{i}"), Bone { parent: if k > 0 { Some(format!("B{}", i - 1)) } else if i > 0 { Some("B0".into()) } else { None }, head: vec3(x, 0.0, k as f32 * 0.2), tail: vec3(x, 0.0, (k + 1) as f32 * 0.2), ..Default::default() });
    }
    d.add_armature("Rig", a);
    d.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
    let mut m = Primitive::Grid { x_subdivisions: 223, y_subdivisions: 223, size: 1.0 }.build();
    for p in m.positions.make_mut() {
        *p = vec3(p.x, (p.x * 9.0).sin() * 0.05, p.y * 2.0 + 1.0);
    }
    m.set_smooth(true);
    m.vertex_groups = (0..100).map(|i| format!("B{i}")).collect();
    m.deform = Deform::from_rows(&m.positions.iter().map(|p| {
        let (l, k) = (((p.x + 0.5) * 9.9) as u32, ((p.z * 4.99) as u32).min(9));
        let b = l * 10 + k;
        vec![VertWeight { group: b, weight: 0.4 }, VertWeight { group: l * 10 + (k + 1).min(9), weight: 0.3 }, VertWeight { group: ((l + 1).min(9)) * 10 + k, weight: 0.2 }, VertWeight { group: l * 10 + k.saturating_sub(1), weight: 0.1 }]
    }).collect::<Vec<_>>());
    // faces move a part of the mesh each, as real ones do; some move everything
    for s in 0..40 {
        let at = vec3(((s % 7) as f32 - 3.0) * 0.12, 0.0, (s % 9) as f32 * 0.2);
        let r = if s % 8 == 0 { 9.0 } else { 0.5 };
        let positions: Vec<Vec3> = m.positions.iter().map(|p| *p + Vec3::Y * 0.1 * (1.0 - p.distance(at) / r).max(0.0)).collect();
        m.shape_keys.push(ShapeKey { name: format!("S{s}"), positions: positions.into(), ..Default::default() });
    }
    d.add_mesh("Body", m);
    d.add_object("Body", Object { modifiers: vec![Modifier::new(ModifierKind::Armature { object: Some("Rig".into()), use_vertex_groups: true, use_deform_preserve_volume: false })], ..Object::new(ObjectData::Mesh("Body".into())) });
    for i in 0..100 {
        for (f, v) in [(1.0, [1.0, 0.0, 0.0, 0.0]), (20.0, [0.98, 0.1, (i % 5) as f32 * 0.02, 0.0]), (60.0, [0.98, -0.1, 0.0, 0.05])] {
            d.key(Kind::Object, "Rig", &format!("pose.bones[\"B{i}\"].rotation_quaternion"), f, &v, Interpolation::Bezier).unwrap();
        }
    }
    for s in 0..40 {
        for f in [1.0f32, 30.0, 60.0] {
            d.key(Kind::Object, "Body", &format!("shape_keys[\"S{s}\"]"), f, &[((f + s as f32) * 0.7).sin().abs()], Interpolation::Bezier).unwrap();
        }
    }
    for k in 1..n {
        let (r, b) = (format!("Rig{k}"), format!("Body{k}"));
        let rig = d.objects["Rig"].clone();
        let mut body = d.objects["Body"].as_ref().clone();
        if let ModifierKind::Armature { object, .. } = &mut body.modifiers[0].kind {
            *object = Some(r.clone());
        }
        d.objects.insert(r, rig);
        d.objects.insert(b, body.into());
    }
    d
}

#[test]
#[ignore = "measures speed, needs --release"]
fn characters() {
    for n in [1, 8] {
        let d = character(n);
        println!("{} vertices", d.meshes["Body"].vert_count());
        let mut e = Evaluator::new();
        let t = Instant::now();
        e.eval(&d, 1.0, Quality::Viewport);
        println!("first frame {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        time(&format!("{n} character(s), every frame new"), 4.0 * n as f64, 0..58, |i| {
            e.eval(&d, 2.0 + i as f32, Quality::Viewport);
        });
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        let mut d = d;
        time("  dragging a slider", 4.0, 0..40, |i| {
            d.object_mut("Rig").unwrap().pose.bones.entry("B5".into()).or_default().location.x = i as f32 * 0.001;
            e.eval(&d, 30.0, Quality::Viewport);
        });
    }
}
