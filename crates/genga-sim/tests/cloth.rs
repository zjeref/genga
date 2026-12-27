mod common;
use common::*;
use genga_core::*;
use genga_sim::*;
use std::sync::Arc;

/// `n` x `n` quads, 1 x 1 m, hanging down from z = 0 in the XZ plane (or lying flat); the group "pin" holds
/// the vertices for which `pin` is true.
fn sheet(n: u32, flat: bool, pin: impl Fn(f32, f32) -> f32) -> Mesh {
    let mut p = vec![];
    let mut rows = vec![];
    for j in 0..=n {
        for i in 0..=n {
            let (u, v) = (i as f32 / n as f32, j as f32 / n as f32);
            p.push(if flat { vec3(u - 0.5, v - 0.5, 0.0) } else { vec3(u - 0.5, 0.0, -v) });
            let w = pin(u, v);
            rows.push(if w > 0.0 { vec![VertWeight { group: 0, weight: w }] } else { vec![] });
        }
    }
    let f: Vec<[u32; 4]> = (0..n * n).map(|k| { let a = k / n * (n + 1) + k % n; [a, a + 1, a + n + 2, a + n + 1] }).collect();
    let mut m = Mesh::from_polygons(p, &f, &[]).unwrap();
    m.vertex_groups = vec!["pin".into()];
    m.deform = Deform::from_rows(&rows);
    m
}
fn run<'a>(m: &Mesh, transform: Affine3A, colliders: Vec<ColliderInput>, fields: Vec<FieldInput>) -> impl FnMut(f32) -> ClothInput + use<'a> {
    let m = Arc::new(m.clone());
    move |_| ClothInput { mesh: m.clone(), transform, colliders: colliders.clone(), fields: fields.clone() }
}
fn settings(f: impl FnOnce(&mut ClothSettings)) -> ClothSettings {
    let mut s = ClothSettings { pin_group: "pin".into(), ..Default::default() };
    f(&mut s);
    s
}
fn collider(mesh: &Arc<RenderMesh>, transform: Affine3A) -> ColliderInput {
    ColliderInput { mesh: mesh.clone(), transform, thickness: 0.005, friction: 0.5 }
}

#[test]
fn cotton_hangs_without_stretching_on_any_mesh() {
    for n in [8, 25, 80] {
        let m = sheet(n, false, |_, v| (v == 0.0) as u8 as f32);
        let mut c = ClothCache::default();
        let p = c.positions(1, T, &settings(|_| {}), 73.0, &mut run(&m, at(0.0, 0.0, 3.0), vec![], vec![]));
        let low = p.iter().map(|p| p.z).fold(0.0, f32::min);
        assert!((-1.03..-0.98).contains(&low), "{n}: hangs down to {low}");
        assert!(m.edges.iter().map(|e| p[e[0] as usize].distance(p[e[1] as usize]) * n as f32).fold(0.0, f32::max) < 1.08);
        assert_eq!(p[0], m.positions[0], "pinned vertices stay exactly");
    }
}

#[test]
fn a_cord_with_a_weight_swings_like_a_pendulum() {
    // one edge: a mass on a rod. T = 2 pi sqrt(L/g) (1 + a^2/16)
    let mut m = Mesh::from_polygons::<[u32; 3]>(vec![Vec3::ZERO, vec3(0.3, 0.0, -0.9539392)], &[], &[[0, 1]]).unwrap();
    m.vertex_groups = vec!["pin".into()];
    m.deform = Deform::from_rows(&[vec![VertWeight { group: 0, weight: 1.0 }], vec![]]);
    let s = settings(|s| { s.air_damping = 0.0; s.damping = 0.0; });
    let mut c = ClothCache::default();
    let mut i = run(&m, Affine3A::IDENTITY, vec![], vec![]);
    let x: Vec<f32> = (0..240).map(|f| c.positions(1, T, &s, 1.0 + f as f32, &mut i)[1].x).collect();
    let cross: Vec<f32> = (1..240).filter(|k| x[k - 1] > 0.0 && x[*k] <= 0.0).map(|k| (k as f32 - 1.0 + x[k - 1] / (x[k - 1] - x[k])) / 24.0).collect();
    let got = (cross.last().unwrap() - cross[0]) / (cross.len() - 1) as f32;
    let a = (0.3f32).asin();
    let want = std::f32::consts::TAU * (1.0f32 / 9.81).sqrt() * (1.0 + a * a / 16.0);
    assert!((got - want).abs() < 0.01 * want, "{got} s instead of {want}");
    assert!(x.iter().copied().fold(0.0, f32::max) < 0.301, "swings higher than it started");
}

#[test]
fn drape_does_not_depend_on_mesh_or_frame_rate() {
    // a square cloth over a small ball: how far the corners hang
    let ball = mesh("sphere");
    let hang = |n: u32, fps: f32| {
        let m = sheet(n, true, |_, _| 0.0);
        let mut c = ClothCache::default();
        let t = SimTime { fps, ..T };
        let s = settings(|s| s.pin_group.clear());
        let p = c.positions(1, t, &s, 1.0 + 2.5 * fps, &mut run(&m, at(0.0, 0.0, 1.02), vec![collider(&ball, scaled(0.0, 0.0, 0.7, Vec3::splat(0.3)))], vec![]));
        assert!(c.warnings().is_empty(), "{:?}", c.warnings());
        let inside = p.iter().filter(|p| (**p + vec3(0.0, 0.0, 1.02 - 0.7)).length() < 0.3 - 2e-3).count();
        assert_eq!(inside, 0, "vertices inside the ball");
        p.iter().map(|p| p.z).sum::<f32>() / p.len() as f32
    };
    let (a, b, c) = (hang(24, 24.0), hang(48, 24.0), hang(24, 60.0));
    println!("mean height {a} {b} {c}");
    assert!((a - b).abs() < 0.04 && (a - c).abs() < 0.03, "{a} {b} {c}");
}

#[test]
fn any_order_and_any_threads_give_the_same() {
    let m = sheet(45, false, |u, v| (v == 0.0 && u < 0.3) as u8 as f32);
    let wind = FieldInput { field: ForceField { kind: ForceKind::Wind, strength: 6.0, ..Default::default() }, transform: Affine3A::from_rotation_x(1.5) };
    let s = settings(|s| { s.use_self_collision = true; s.quality = 2; });
    let (mut a, mut b) = (ClothCache::default(), ClothCache::default());
    let (mut i, mut j) = (run(&m, at(0.0, 0.0, 2.0), vec![], vec![wind.clone()]), run(&m, at(0.0, 0.0, 2.0), vec![], vec![wind.clone()]));
    for f in 1..=30 {
        a.positions(1, T, &s, f as f32, &mut i);
    }
    for f in [25.0, 10.0, 30.0, 20.0, 20.5] {
        assert_eq!(*b.positions(1, T, &s, f, &mut j), *a.positions(1, T, &s, f, &mut i), "frame {f}");
    }
    let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(|| (*ClothCache::default().positions(1, T, &s, 30.0, &mut run(&m, at(0.0, 0.0, 2.0), vec![], vec![wind.clone()]))).clone());
    assert_eq!(one, *a.positions(1, T, &s, 30.0, &mut i));
}

#[test]
fn a_balloon_keeps_its_volume_and_an_empty_bag_does_not() {
    let m = Primitive::IcoSphere { subdivisions: 4, radius: 1.0 }.build();
    let mut fine = m.clone();
    fine.primitive = None;
    let vol = |p: &[Vec3]| { let (t, _) = m.triangulate(); t.iter().map(|t| { let c = t.map(|c| p[m.corner_verts[c as usize] as usize]); c[0].dot(c[1].cross(c[2])) }).sum::<f32>() / 6.0 };
    let floor = collider(&mesh("cube"), scaled(0.0, 0.0, -2.0, vec3(5.0, 5.0, 1.0)));
    let end = |pressure: f32| {
        let s = settings(|s| { s.pin_group.clear(); s.pressure = pressure; });
        let p = ClothCache::default().positions(1, T, &s, 97.0, &mut run(&fine, Affine3A::IDENTITY, vec![floor.clone()], vec![]));
        assert!(p.iter().all(|p| p.is_finite() && p.z > -1.0 - 1e-3));
        vol(&p) / vol(&m.positions)
    };
    let (full, empty) = (end(5.0), end(0.0));
    assert!((0.9..1.15).contains(&full) && empty < 0.7, "{full} {empty}");
}

#[test]
fn odd_input_does_no_harm() {
    let s = settings(|_| {});
    let one = |m: Mesh, t: Affine3A, s: &ClothSettings| { let n = m.vert_count(); let p = ClothCache::default().positions(1, T, s, 20.0, &mut run(&m, t, vec![], vec![])); assert_eq!(p.len(), n); p };
    one(Mesh::default(), Affine3A::IDENTITY, &s);
    assert!(one(sheet(3, true, |_, _| 0.0), Affine3A::from_scale(Vec3::ZERO), &s).iter().all(|p| p.is_finite()));
    assert!(one(sheet(3, true, |_, _| 1.0), Affine3A::IDENTITY, &settings(|s| { s.mass = f32::NAN; s.tension_stiffness = 0.0; s.bending_stiffness = f32::INFINITY; s.quality = 0; })).iter().all(|p| p.is_finite()));
    let mut nan = sheet(3, true, |_, _| 0.0);
    nan.positions.make_mut()[4] = Vec3::splat(f32::NAN);
    assert!(one(nan, Affine3A::IDENTITY, &s).iter().all(|p| p.is_finite()));
    let mut c = ClothCache::default();
    let m = sheet(3, true, |_, _| 0.0);
    c.positions(1, T, &settings(|s| s.pin_group = "nope".into()), 3.0, &mut run(&m, Affine3A::IDENTITY, vec![], vec![]));
    assert!(c.warnings()[0].contains("nope"));
}
