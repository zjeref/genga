//! Contact sheets of all solvers, to look at: `cargo run -p genga-sim --example sheets -- <folder> [name]`
use genga_core::{preview::*, *};
use genga_sim::*;
use std::{f32::consts::TAU, sync::Arc, time::Instant};

const T: SimTime = SimTime { frame_start: 1.0, fps: 24.0, gravity: Vec3::new(0.0, 0.0, -9.81) };

fn prim(name: &str) -> Mesh {
    Primitive::from_name(name).unwrap().build()
}
fn render(m: &Mesh) -> Arc<RenderMesh> {
    RenderMesh::from_mesh(m).shared()
}
fn trs(t: Vec3, q: Quat, s: Vec3) -> Affine3A {
    Affine3A::from_scale_rotation_translation(s, q, t)
}
/// `dir`: where the camera looks; `wide`: metres across.
struct Shot { dir: Vec3, center: Vec3, wide: f32 }
fn sheet(path: &str, cols: usize, size: [usize; 2], frames: &[f32], shot: Shot, mut at: impl FnMut(f32) -> Vec<(Mesh, Affine3A, [f32; 3], bool)>) {
    let rows = frames.len().div_ceil(cols);
    let mut p = Picture::new(cols * size[0], rows * size[1]);
    let d = shot.dir.normalize();
    for (i, f) in frames.iter().enumerate() {
        let list = at(*f);
        let items: Vec<Item> = list.iter().map(|(mesh, transform, color, edges)| Item { mesh, transform: *transform, color: *color, edges: *edges }).collect();
        let cam = EvalCamera {
            object: "".into(),
            camera: Arc::new(Camera { kind: CameraKind::Ortho, ortho_scale: shot.wide, clip_start: 0.0, clip_end: 200.0, sensor_fit: SensorFit::Horizontal, ..Default::default() }),
            transform: Affine3A::from_rotation_translation(look_rotation(d), shot.center - d * 100.0),
            prev_transform: Affine3A::IDENTITY,
            focus_distance: 1.0,
        };
        let vp = cam.projection(size[0] as u32, size[1] as u32) * cam.view();
        p.draw(&items, &vp, d, [i % cols * size[0], i / cols * size[1], size[0], size[1]]);
    }
    p.save(path).unwrap();
    println!("{path}");
}
/// Both sides visible.
fn double(m: &Mesh, p: &[Vec3]) -> Mesh {
    let mut a = m.clone();
    a.positions = p.to_vec().into();
    let n = a.vert_normals();
    let k = p.len() as u32;
    let q: Vec<Vec3> = p.iter().zip(&n).map(|(p, n)| *p + *n * 1e-3).chain(p.iter().zip(&n).map(|(p, n)| *p - *n * 1e-3)).collect();
    let f: Vec<Vec<u32>> = m.faces().map(|f| f.to_vec()).chain(m.faces().map(|f| f.iter().rev().map(|v| v + k).collect())).collect();
    let mut out = Mesh::from_polygons(q, &f, &[]).unwrap();
    out.set_smooth(true);
    out
}
/// Grid of nu x nv quads placed by `f(u, v)`; closed in u when `ring`. Pinned by `pin(u, v)`.
fn surface(nu: u32, nv: u32, ring: bool, f: impl Fn(f32, f32) -> Vec3, pin: impl Fn(f32, f32) -> f32) -> Mesh {
    let w = if ring { nu } else { nu + 1 };
    let (mut p, mut rows, mut faces) = (vec![], vec![], vec![]);
    for j in 0..=nv {
        for i in 0..w {
            let (u, v) = (i as f32 / nu as f32, j as f32 / nv as f32);
            p.push(f(u, v));
            let k = pin(u, v);
            rows.push(if k > 0.0 { vec![VertWeight { group: 0, weight: k }] } else { vec![] });
        }
    }
    for j in 0..nv {
        for i in 0..nu {
            let (a, b) = (j * w + i, j * w + (i + 1) % w);
            faces.push([a, a + w, b + w, b]);
        }
    }
    let mut m = Mesh::from_polygons(p, &faces, &[]).unwrap();
    m.vertex_groups = vec!["pin".into()];
    m.deform = Deform::from_rows(&rows);
    m
}
fn cloth(m: &Mesh, s: &ClothSettings, name: &str) -> impl FnMut(f32, &mut dyn FnMut(f32) -> ClothInput) -> Arc<Vec<Vec3>> + use<> {
    let (mut c, s, n, name) = (ClothCache::default(), s.clone(), m.vert_count(), name.to_string());
    move |f, i| {
        let was = c.computed().unwrap_or(1.0);
        let t = Instant::now();
        let p = c.positions(1, T, &s, f, i);
        if f > was {
            println!("  {name}: {n} vertices, {:.1} ms per frame up to {f} {:?}", t.elapsed().as_secs_f32() * 1e3 / (f - was), c.warnings());
        }
        p
    }
}
fn pinned() -> ClothSettings {
    ClothSettings { pin_group: "pin".into(), ..Default::default() }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = a.get(1).expect("folder").clone();
    let want = |n: &str| a.len() < 3 || a[2..].iter().any(|w| n.contains(w.as_str()));
    let out = |n: &str| format!("{dir}/{n}.png");
    let blue = [0.15, 0.3, 0.75];
    let grey = [0.45, 0.45, 0.48];
    let skin = [0.8, 0.5, 0.35];
    let frames: Vec<f32> = [1, 9, 17, 25, 33, 49, 73, 121].map(|f| f as f32).to_vec();

    if want("flag") {
        let m = surface(90, 60, false, |u, v| vec3(u * 1.5, 0.0, -v), |u, _| (u == 0.0) as u8 as f32);
        let mut c = cloth(&m, &ClothSettings { mass: 0.15, bending_stiffness: 0.1, ..pinned() }, "flag");
        let wind = FieldInput { field: ForceField { kind: ForceKind::Wind, strength: 8.0, ..Default::default() }, transform: Affine3A::from_quat(Quat::from_rotation_arc(Vec3::Z, vec3(1.0, 0.15, 0.0).normalize())) };
        let mut i = |_: f32| ClothInput { mesh: m.clone().into(), transform: Affine3A::IDENTITY, colliders: vec![], fields: vec![wind.clone()] };
        let pole = prim("cylinder");
        sheet(&out("flag"), 4, [380, 300], &[1.0, 13.0, 25.0, 37.0, 49.0, 61.0, 73.0, 100.0], Shot { dir: vec3(-0.25, 1.0, -0.2), center: vec3(0.7, 0.0, -0.6), wide: 2.1 }, |f| {
            vec![(double(&m, &c(f, &mut i)), Affine3A::IDENTITY, [0.8, 0.15, 0.12], false), (pole.clone(), trs(vec3(-0.02, 0.0, -0.7), Quat::IDENTITY, vec3(0.015, 0.015, 0.8)), grey, false)]
        });
    }
    if want("table") {
        let m = surface(100, 100, false, |u, v| vec3(u * 1.8 - 0.9, 0.9 - v * 1.8, 0.0), |_, _| 0.0);
        let top = trs(vec3(0.0, 0.0, 0.73), Quat::IDENTITY, vec3(0.55, 0.55, 0.02));
        let round = Primitive::Cylinder { vertices: 64, radius: 1.0, depth: 2.0, caps: true }.build();
        let table = render(&round);
        for (name, s) in [("table_cotton", ClothSettings::default()), ("table_silk", ClothSettings { mass: 0.15, tension_stiffness: 5.0, bending_stiffness: 0.05, ..Default::default() }), ("table_denim", ClothSettings { mass: 1.0, tension_stiffness: 40.0, bending_stiffness: 10.0, ..Default::default() })] {
            let mut c = cloth(&m, &s, name);
            let mut i = |_: f32| ClothInput { mesh: m.clone().into(), transform: Affine3A::from_translation(vec3(0.0, 0.0, 0.8)), colliders: vec![ColliderInput { mesh: table.clone(), transform: top, thickness: 0.005, friction: 0.5 }], fields: vec![] };
            sheet(&out(name), 3, [500, 360], &[9.0, 17.0, 25.0, 37.0, 73.0, 145.0], Shot { dir: vec3(-0.5, 1.0, -0.6), center: vec3(0.0, 0.0, 0.42), wide: 1.9 }, |f| {
                vec![(double(&m, &c(f, &mut i)), Affine3A::from_translation(vec3(0.0, 0.0, 0.8)), [0.75, 0.72, 0.65], false), (round.clone(), top, [0.35, 0.18, 0.08], false), (round.clone(), trs(vec3(0.0, 0.0, 0.36), Quat::IDENTITY, vec3(0.05, 0.05, 0.36)), [0.35, 0.18, 0.08], false)]
            });
        }
    }
    if want("skirt") {
        // a pleated skirt on hips that sway and turn, over two walking legs
        let m = surface(144, 44, true, |u, v| { let a = u * TAU; let r = 0.155 + 0.17 * v + 0.012 * (a * 18.0).cos() * v.min(0.3) / 0.3; vec3(r * a.cos(), -r * a.sin() * 0.85, 1.02 - 0.42 * v) }, |_, v| if v < 0.03 { 1.0 } else { 0.0 });
        let (ball, tube) = (prim("sphere"), prim("capsule"));
        let hips = |f: f32| { let t = (f - 1.0) / 24.0; Affine3A::from_translation(vec3((t * TAU).sin() * 0.06, 0.0, 0.0)) * Affine3A::from_rotation_z((t * TAU * 0.5).sin() * 0.9) };
        let parts = move |f: f32| {
            let t = (f - 1.0) / 24.0;
            let h = hips(f);
            let leg = |x: f32, s: f32| h * trs(vec3(x, 0.0, 0.92), Quat::from_rotation_x((t * TAU).sin() * 0.45 * s), Vec3::ONE) * trs(vec3(0.0, 0.0, -0.4), Quat::IDENTITY, vec3(0.15, 0.15, 0.42));
            vec![h * trs(vec3(0.0, 0.0, 0.97), Quat::IDENTITY, vec3(0.15, 0.12, 0.12)), leg(0.075, 1.0), leg(-0.075, -1.0)]
        };
        let (rb, rt) = (render(&ball), render(&tube));
        let s = ClothSettings { mass: 0.2, bending_stiffness: 0.3, collision_distance: 0.004, ..pinned() };
        let mut c = cloth(&m, &s, "skirt");
        let mut i = |f: f32| ClothInput { mesh: m.clone().into(), transform: hips(f), colliders: parts(f).into_iter().enumerate().map(|(k, transform)| ColliderInput { mesh: if k == 0 { rb.clone() } else { rt.clone() }, transform, thickness: 0.004, friction: 0.2 }).collect(), fields: vec![] };
        sheet(&out("skirt"), 5, [320, 360], &[1.0, 7.0, 13.0, 19.0, 25.0, 31.0, 37.0, 43.0, 49.0, 61.0], Shot { dir: vec3(-0.2, 1.0, -0.12), center: vec3(0.0, 0.0, 0.68), wide: 0.95 }, |f| {
            let mut v = vec![(double(&m, &c(f, &mut i)), hips(f), [0.12, 0.16, 0.4], false)];
            v.extend(parts(f).into_iter().enumerate().map(|(k, t)| (if k == 0 { ball.clone() } else { tube.clone() }, t, skin, false)));
            v
        });
    }
    if want("cape") {
        // a runner in a cape who stops at frame 60
        let m = surface(50, 70, false, |u, v| { let a = (u - 0.5) * 2.2; let r = 0.17 + 0.12 * v; vec3(r * a.sin() * (1.0 + 0.3 * v), r * a.cos(), 1.45 - 1.15 * v) }, |_, v| if v == 0.0 { 1.0 } else { 0.0 });
        let body = prim("capsule");
        let go = |f: f32| { let t = (f.min(60.0) - 1.0) / 24.0; let ease = (t * 1.5).min(1.0); vec3(0.0, -3.0 * t * ease, 0.04 * (t * 16.0).sin()) };
        let place = |f: f32| Affine3A::from_translation(go(f)) * trs(vec3(0.0, 0.0, 0.85), Quat::IDENTITY, vec3(0.3, 0.26, 0.5));
        let rb = render(&body);
        let mut c = cloth(&m, &ClothSettings { mass: 0.3, bending_stiffness: 1.0, ..pinned() }, "cape");
        let mut i = |f: f32| ClothInput { mesh: m.clone().into(), transform: Affine3A::from_translation(go(f)), colliders: vec![ColliderInput { mesh: rb.clone(), transform: place(f), thickness: 0.01, friction: 0.3 }], fields: vec![] };
        for (n, look) in [("cape_side", vec3(1.0, 0.25, -0.1)), ("cape_back", vec3(0.3, -1.0, -0.15))] {
            sheet(&out(n), 5, [300, 360], &[1.0, 13.0, 25.0, 37.0, 49.0, 60.0, 66.0, 72.0, 84.0, 110.0], Shot { dir: look, center: vec3(0.0, 0.2, 0.8), wide: 1.7 }, |f| {
                let back = Affine3A::from_translation(-go(f));
                vec![(double(&m, &c(f, &mut i)), Affine3A::IDENTITY, [0.6, 0.05, 0.08], false), (body.clone(), back * place(f), grey, false)]
            });
        }
    }
    if want("fold") {
        // a towel dropped on the floor, edge first: folds must lie on each other
        let m = surface(70, 70, false, |u, v| vec3(u * 0.8 - 0.4, 0.12 * (v - 0.5), 1.0 - v * 0.8), |_, _| 0.0);
        let floor = prim("cube");
        let at = trs(vec3(0.0, 0.0, -0.5), Quat::IDENTITY, vec3(2.0, 2.0, 0.5));
        let rf = render(&floor);
        let mut c = cloth(&m, &ClothSettings { use_self_collision: true, collision_distance: 0.008, ..Default::default() }, "fold");
        let mut i = |_: f32| ClothInput { mesh: m.clone().into(), transform: Affine3A::IDENTITY, colliders: vec![ColliderInput { mesh: rf.clone(), transform: at, thickness: 0.002, friction: 0.5 }], fields: vec![] };
        sheet(&out("fold"), 4, [400, 300], &[1.0, 9.0, 13.0, 17.0, 21.0, 25.0, 37.0, 97.0], Shot { dir: vec3(-0.5, 1.0, -0.5), center: vec3(0.0, 0.0, 0.35), wide: 1.6 }, |f| {
            vec![(double(&m, &c(f, &mut i)), Affine3A::IDENTITY, blue, false), (floor.clone(), at, grey, false)]
        });
    }
    if want("balloon") {
        let m = Primitive::UvSphere { segments: 48, rings: 32, radius: 0.5 }.build();
        let mut m2 = m.clone();
        m2.primitive = None;
        let floor = prim("cube");
        let at = trs(vec3(0.0, 0.0, -0.5), Quat::IDENTITY, vec3(4.0, 4.0, 0.5));
        let rf = render(&floor);
        let mut all: Vec<_> = [0.0, 1.0, 10.0].iter().map(|p| cloth(&m, &ClothSettings { pressure: *p, use_self_collision: *p == 0.0, ..Default::default() }, &format!("balloon {p}"))).collect();
        let mut i = |_: f32| ClothInput { mesh: m2.clone().into(), transform: Affine3A::from_translation(vec3(0.0, 0.0, 1.0)), colliders: vec![ColliderInput { mesh: rf.clone(), transform: at, thickness: 0.005, friction: 0.5 }], fields: vec![] };
        sheet(&out("balloon"), 4, [480, 260], &[1.0, 9.0, 13.0, 17.0, 25.0, 33.0, 49.0, 97.0], Shot { dir: vec3(-0.3, 1.0, -0.3), center: vec3(0.0, 0.0, 0.7), wide: 4.0 }, |f| {
            let mut v = vec![(floor.clone(), at, grey, false)];
            v.extend(all.iter_mut().enumerate().map(|(k, c)| (double(&m, &c(f, &mut i)), Affine3A::from_translation(vec3(k as f32 * 1.25 - 1.25, 0.0, 1.0)), [0.8, 0.3, 0.1], false)));
            v
        });
    }
    if want("rigid") {
        let (cube, ball) = (prim("cube"), prim("sphere"));
        let (rc, rs) = (render(&cube), render(&ball));
        let body = |n: String, mesh: &Arc<RenderMesh>, transform, f: &dyn Fn(&mut RigidBody)| { let mut settings = RigidBody::default(); f(&mut settings); BodyInput { object: n.into(), settings, mesh: mesh.clone(), transform } };
        let floor = trs(vec3(0.0, 0.0, -0.5), Quat::IDENTITY, vec3(20.0, 20.0, 0.5));
        let mut list = vec![body("floor".into(), &rc, floor, &|s| s.kind = RigidBodyKind::Passive)];
        for z in 0..10 {
            for x in 0..6 {
                let off = if z % 2 == 0 { 0.0 } else { 0.25 };
                list.push(body(format!("w{z}_{x}"), &rc, trs(vec3(x as f32 * 0.5 - 1.25 + off, 0.0, 0.125 + z as f32 * 0.25), Quat::IDENTITY, vec3(0.247, 0.12, 0.125)), &|_| {}));
            }
        }
        list.push(body("ball".into(), &rs, trs(vec3(0.0, -6.0, 1.0), Quat::IDENTITY, Vec3::splat(0.35)), &|s| { s.collision_shape = CollisionShape::Sphere; s.mass = 12.0; s.initial_velocity = vec3(0.3, 14.0, 2.0); }));
        let mut c = RigidCache::default();
        let l2 = list.clone();
        sheet(&out("rigid_wall"), 4, [400, 300], &[1.0, 9.0, 12.0, 15.0, 19.0, 25.0, 37.0, 97.0], Shot { dir: vec3(-0.6, 1.0, -0.4), center: vec3(0.0, 0.0, 1.0), wide: 5.5 }, |f| {
            let m = c.transforms(1, T, f, &mut |_| l2.clone(), &mut |_| vec![]);
            let mut v = vec![(cube.clone(), floor, grey, false)];
            v.extend(m.iter().map(|(n, m)| (if &**n == "ball" { ball.clone() } else { cube.clone() }, *m, if &**n == "ball" { [0.1, 0.1, 0.12] } else { [0.7, 0.25, 0.12] }, true)));
            v
        });
        // dominoes and odd shapes
        let mut list = vec![list[0].clone()];
        let kinds = ["monkey", "torus", "cone", "cylinder", "capsule", "ico_sphere"].map(|n| (n, prim(n), render(&prim(n))));
        for i in 0..14 {
            let a = i as f32 / 14.0 * 3.0;
            let mut t = trs(vec3(a.cos() * 1.5, a.sin() * 1.5, 0.3), Quat::from_rotation_z(a), vec3(0.15, 0.03, 0.3));
            if i == 0 { t = t * Affine3A::from_rotation_x(-0.25); t.translation.z += 0.03; }
            list.push(body(format!("cube {i}"), &rc, t, &|_| {}));
        }
        for i in 0..18 {
            let k = &kinds[i % 6];
            list.push(body(format!("{} {i}", k.0), &k.2, trs(vec3((i % 3) as f32 * 0.5 - 0.5, (i / 3 % 2) as f32 * 0.5 - 0.6, 1.0 + (i / 6) as f32 * 0.8), Quat::from_rotation_x(i as f32), Vec3::splat(0.22)), &|s| s.collision_shape = if k.0 == "torus" { CollisionShape::Mesh } else { CollisionShape::ConvexHull }));
        }
        let mut c = RigidCache::default();
        sheet(&out("rigid_shapes"), 4, [400, 300], &frames, Shot { dir: vec3(-0.3, 1.0, -0.6), center: vec3(0.0, 0.2, 0.7), wide: 5.0 }, |f| {
            let m = c.transforms(1, T, f, &mut |_| list.clone(), &mut |_| vec![]);
            let mut v = vec![(cube.clone(), floor, grey, false)];
            v.extend(m.iter().enumerate().map(|(i, (n, m))| { let k = n.split(' ').next().unwrap(); (kinds.iter().find(|x| x.0 == k).map_or(&cube, |x| &x.1).clone(), *m, color::hsv_to_rgb([i as f32 * 0.17 % 1.0, 0.6, 0.7]), false) }));
            v
        });
    }
    if want("hair") {
        // head shaking and nodding; strands around the back of the head
        let mut a = Armature::default();
        a.bones.insert("head".into(), Bone { head: Vec3::ZERO, tail: vec3(0.0, 0.0, 0.2), ..Default::default() });
        let (strands, n) = (15, 7);
        for s in 0..strands {
            let ang = 0.35 + s as f32 / (strands - 1) as f32 * (TAU / 2.0 - 0.7);
            let out = vec3(ang.cos(), ang.sin(), 0.0);
            let p = |k: usize| out * (0.1 + 0.012 * (k as f32).min(3.0)) + vec3(0.0, 0.0, 0.05 - 0.06 * k as f32);
            for k in 0..n {
                a.bones.insert(format!("s{s}_{k}"), Bone { parent: Some(if k == 0 { "head".into() } else { format!("s{s}_{}", k - 1) }), head: p(k), tail: p(k + 1), use_connect: k > 0, ..Default::default() });
            }
            let mut c = SpringChain { name: format!("s{s}"), bones: (0..n).map(|k| format!("s{s}_{k}")).collect(), stiffness: 0.35, drag: 0.35, gravity: 0.25, radius: 0.012, ..Default::default() };
            c.colliders = vec![SpringCollider { bone: "head".into(), offset: Vec3::ZERO, tail: Vec3::ZERO, radius: 0.1 }, SpringCollider { bone: "head".into(), offset: vec3(0.0, -0.1, 0.0), tail: vec3(0.0, -0.35, 0.0), radius: 0.07 }];
            a.springs.push(c);
        }
        let rest: Vec<Affine3A> = a.bones.values().map(|b| Affine3A::from_mat4(b.rest_matrix())).collect();
        let head = |f: f32| { let t = (f - 1.0) / 24.0; Affine3A::from_rotation_z((t * 5.0).sin() * 1.1 * (t < 2.4) as u8 as f32) };
        let (ball, bone) = (prim("sphere"), prim("cone"));
        let mut c = SpringCache::default();
        sheet(&out("hair"), 6, [260, 300], &[1.0, 5.0, 9.0, 13.0, 17.0, 21.0, 25.0, 33.0, 41.0, 59.0, 63.0, 90.0], Shot { dir: vec3(0.25, -1.0, -0.15), center: vec3(0.0, 0.0, -0.12), wide: 0.75 }, |f| {
            let m = c.bones(1, T, &a, f, &mut |k| SpringInput { pose: rest.clone().into(), object_to_world: head(k), fields: vec![] });
            let mut v = vec![(ball.clone(), head(f) * trs(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(0.1)), skin, false), (ball.clone(), head(f) * trs(vec3(0.0, -0.09, 0.0), Quat::IDENTITY, vec3(0.02, 0.03, 0.02)), skin, false), (prim("capsule"), head(f) * trs(vec3(0.0, 0.0, -0.22), Quat::IDENTITY, vec3(0.14, 0.12, 0.18)), blue, false)];
            v.extend(m.iter().map(|(_, m)| (bone.clone(), head(f) * *m * trs(vec3(0.0, 0.03, 0.0), Quat::from_rotation_x(-TAU / 4.0), vec3(0.011, 0.011, 0.035)), [0.25, 0.12, 0.05], false)));
            v
        });
    }
    if want("particles") {
        let (plane, cube, ball) = (prim("plane"), prim("cube"), prim("sphere"));
        let small = Primitive::IcoSphere { subdivisions: 1, radius: 0.5 }.build();
        let leaf = Primitive::Circle { vertices: 6, radius: 0.5, fill: true }.build();
        let floor = trs(vec3(0.0, 0.0, -0.05), Quat::IDENTITY, vec3(4.0, 4.0, 0.05));
        let globe = trs(vec3(0.0, 0.0, 0.8), Quat::IDENTITY, Vec3::splat(0.6));
        let col: Vec<ColliderInput> = [(render(&cube), floor), (render(&ball), globe)].into_iter().map(|(mesh, transform)| ColliderInput { mesh, transform, thickness: 0.0, friction: 0.4 }).collect();
        let base = ParticleSystem { frame_start: 1.0, frame_end: 200.0, collide: true, ..Default::default() };
        let sets = [
            ("petals", trs(vec3(0.0, 0.0, 3.5), Quat::IDENTITY, vec3(2.0, 2.0, 1.0)), ParticleSystem { count: 900, lifetime: 240.0, normal_velocity: 0.0, drag: 6.0, gravity: 0.5, turbulence: 5.0, turbulence_scale: 0.8, angular_velocity: 3.0, size: 0.09, size_random: 0.4, bounce: 0.0, shape: ParticleShape::Petal, frame_start: -100.0, ..base.clone() }),
            ("sparks", trs(vec3(-1.5, -0.6, 0.6), Quat::from_rotation_y(0.9), Vec3::splat(0.03)), ParticleSystem { count: 1500, lifetime: 40.0, lifetime_random: 0.6, normal_velocity: 5.0, random_velocity: 2.0, drag: 0.4, size: 0.03, bounce: 0.45, ..base.clone() }),
        ];
        for (name, at, s) in sets {
            let mesh = Arc::new(plane.clone());
            let mut c = ParticleCache::default();
            sheet(&out(&format!("particles_{name}")), 4, [400, 340], &[5.0, 17.0, 33.0, 49.0, 73.0, 97.0, 121.0, 181.0], Shot { dir: vec3(-0.3, 1.0, -0.35), center: vec3(0.0, 0.0, 1.3), wide: 5.0 }, |f| {
                let p = c.particles(1, T, &s, f, &mut |_| EmitterInput { mesh: mesh.clone(), transform: at, colliders: col.clone(), fields: vec![] });
                let one = if s.shape == ParticleShape::Petal { double(&leaf, &leaf.positions) } else { small.clone() };
                let mut v = vec![(cube.clone(), floor, grey, false), (ball.clone(), globe, [0.3, 0.32, 0.36], false)];
                // all in one mesh
                let (mut pos, mut faces) = (vec![], vec![]);
                for q in p.iter() {
                    let b = pos.len() as u32;
                    let m = trs(q.position, q.rotation, Vec3::splat(q.size));
                    pos.extend(one.positions.iter().map(|p| m.transform_point3(*p)));
                    faces.extend(one.faces().map(|f| f.iter().map(|v| v + b).collect::<Vec<u32>>()));
                }
                v.push((Mesh::from_polygons(pos, &faces, &[]).unwrap(), Affine3A::IDENTITY, if name == "petals" { [0.9, 0.45, 0.6] } else { [1.0, 0.6, 0.15] }, false));
                v
            });
        }
    }
}
