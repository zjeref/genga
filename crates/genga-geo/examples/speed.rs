//! How long the things take that must be fast: cargo run --release -p genga-geo --example speed
use genga_core::*;
use genga_geo::*;
use std::{sync::Arc, time::Instant};

/// `speed -- word`: only what has this word in its name.
fn time<T>(what: &str, runs: usize, mut f: impl FnMut(usize) -> T) -> T {
    let runs = if std::env::args().skip(1).len() == 0 || std::env::args().skip(1).any(|w| what.contains(&w)) { runs } else { 1 };
    let mut best = f64::INFINITY;
    let mut first = 0.0;
    let mut out = None;
    for i in 0..runs {
        let t = Instant::now();
        out = Some(f(i));
        let ms = t.elapsed().as_secs_f64() * 1e3;
        if i == 0 { first = ms } else { best = best.min(ms) }
    }
    println!("{what:<44} first {first:>8.2} ms   then {:>8.2} ms", if runs > 1 { best } else { first });
    out.unwrap()
}
fn grid(n: u32) -> Mesh {
    Primitive::Grid { x_subdivisions: n, y_subdivisions: n, size: 2.0 }.build()
}
fn moving(m: &Mesh, i: usize) -> Arc<Mesh> {
    Arc::new(Mesh { positions: m.positions.iter().map(|p| *p + vec3(0.0, 0.0, (p.x * 3.0 + i as f32).sin() * 0.1)).collect(), ..m.clone() })
}
struct Rig(Arc<IndexMap<String, Affine3A>>);
impl Resolver for Rig {
    fn matrix_world(&self, _: &str) -> Option<Affine3A> { Some(Affine3A::IDENTITY) }
    fn mesh(&self, _: &str) -> Option<Arc<Mesh>> { None }
    fn curve(&self, _: &str) -> Option<Arc<Curve>> { None }
    fn skin_matrices(&self, _: &str) -> Option<Arc<IndexMap<String, Affine3A>>> { Some(self.0.clone()) }
    fn image(&self, _: &str) -> Option<Arc<Image>> { None }
    fn collection_objects(&self, _: &str) -> Vec<String> { vec![] }
}
fn main() {
    let run = |m: &Arc<Mesh>, kind: &Value, scene: &dyn Resolver| {
        let cx = modifiers::ModifierContext { frame: 1.0, fps: 24.0, render: false, matrix_world: Affine3A::IDENTITY, scene };
        let m = modifiers::apply(m, &serde::Deserialize::deserialize(kind).unwrap(), &cx).unwrap();
        m.mesh
    };
    let base = grid(80);
    let frames: Vec<Arc<Mesh>> = (0..8).map(|i| moving(&base, i)).collect();
    let out = time("subdivision, 6400 -> 102400 quads", 8, |i| run(&frames[i], &json!({"type": "SUBSURF", "levels": 2}), &NoScene));
    assert_eq!(out.face_count(), 102_400);
    let sphere = Primitive::UvSphere { segments: 64, rings: 32, radius: 1.0 }.build();
    let frames: Vec<Arc<Mesh>> = (0..8).map(|i| moving(&sphere, i)).collect();
    time("subdivision, sphere -> 31744*4 quads", 8, |i| run(&frames[i], &json!({"type": "SUBSURF", "levels": 3}), &NoScene));

    let mut body = grid(223);
    body.vertex_groups = (0..64).map(|i| format!("bone{i}")).collect();
    body.deform = Deform::from_rows(&(0..body.vert_count() as u32).map(|v| (0..4).map(|k| VertWeight { group: (v / 800 + k * 7) % 64, weight: 0.4 - k as f32 * 0.1 }).collect()).collect::<Vec<_>>());
    let body = Arc::new(body);
    let bones = |i: usize| Rig(Arc::new((0..64).map(|k| (format!("bone{k}"), Affine3A::from_rotation_x((i + k) as f32 * 0.01))).collect()));
    time("armature, 50176 vertices, 4 bones each", 8, |i| run(&body, &json!({"type": "ARMATURE", "object": "a"}), &bones(i)));
    time("armature, dual quaternions", 8, |i| run(&body, &json!({"type": "ARMATURE", "object": "a", "use_deform_preserve_volume": true}), &bones(i)));

    let body = "The quick brown fox jumps over the lazy dog, 0123456789 times! ".repeat(4)[..200].to_string();
    time("text, 200 letters, bevelled", 5, |i| text::to_mesh(&TextData { body: body.clone(), extrude: 0.05, bevel_depth: 0.01 + i as f32 * 1e-4, bevel_resolution: 2, width: 12.0, ..Default::default() }).unwrap());
    time("the same text, letters known", 5, |_| text::to_mesh(&TextData { body: body.clone(), extrude: 0.05, bevel_depth: 0.01, bevel_resolution: 2, width: 12.0, ..Default::default() }).unwrap());

    let big = Arc::new(grid(500));
    for (what, kind) in [
        ("displace 250k clouds", json!({"type": "DISPLACE"})),
        ("smooth 250k x10", json!({"type": "SMOOTH", "iterations": 10})),
        ("mirror 250k", json!({"type": "MIRROR"})),
        ("array 250k x4 merged", json!({"type": "ARRAY", "count": 4, "use_merge_vertices": true})),
        ("solidify 250k even", json!({"type": "SOLIDIFY", "use_even_offset": true})),
        ("wireframe 250k", json!({"type": "WIREFRAME"})),
        ("weld 250k", json!({"type": "WELD"})),
        ("triangulate 250k", json!({"type": "TRIANGULATE"})),
    ] {
        time(what, 2, |_| run(&big, &kind, &NoScene));
    }

    for r in [10, 16, 32] {
        time(&format!("ocean, {} faces", r * r * r * r), 6, |i| run(&big, &json!({"type": "OCEAN", "resolution": r, "time": i as f32 * 0.04}), &NoScene));
    }
    let run_all = |m: &Arc<Mesh>, kind: Value| modifiers::apply(m, &serde::Deserialize::deserialize(&kind).unwrap(), &modifiers::ModifierContext { frame: 1.0, fps: 24.0, render: false, matrix_world: Affine3A::IDENTITY, scene: &NoScene }).unwrap().instances.len();
    time("scatter 100k on 250k faces", 3, |_| run_all(&big, json!({"type": "SCATTER", "object": "a", "count": 100_000})));
    time("scatter 100k with distance", 3, |_| run_all(&big, json!({"type": "SCATTER", "object": "a", "density": 40_000.0, "distance_min": 0.004})));
    let wires = Arc::new(grid(60));
    time("skin, 7320 edges", 2, |_| run(&wires, &json!({"type": "SKIN", "radius": 0.005}), &NoScene));

    let ball = |n: u32| Primitive::UvSphere { segments: n, rings: n / 2, radius: 1.0 }.build();
    for n in [64, 256, 512] {
        let (a, at) = (ball(n), Affine3A::from_rotation_translation(Quat::from_rotation_x(0.3), vec3(0.5, 0.1, 0.2)));
        let r = time(&format!("boolean, {0}+{0} faces", a.face_count()), 2, |_| boolean::boolean(&a, &[(&a, at)], BooleanOp::Difference).unwrap());
        r.validate().unwrap();
    }
    for n in [256, 1024] {
        let a = Arc::new(ball(n));
        for ratio in [0.5, 0.05] {
            time(&format!("decimate {} faces to {ratio}", a.face_count()), 2, |_| run(&a, &json!({"type": "DECIMATE", "ratio": ratio}), &NoScene));
        }
        time(&format!("decimate {} faces, flat areas", a.face_count()), 2, |_| run(&a, &json!({"type": "DECIMATE", "decimate_type": "DISSOLVE", "angle_limit": 0.1}), &NoScene));
        time(&format!("decimate {} faces, unsubdivide", a.face_count()), 2, |_| run(&a, &json!({"type": "DECIMATE", "decimate_type": "UNSUBDIV", "iterations": 2}), &NoScene));
    }
    for size in [0.05, 0.01, 0.004] {
        let a = Arc::new(ball(256));
        let n = run(&a, &json!({"type": "REMESH", "voxel_size": size}), &NoScene).face_count();
        time(&format!("remesh to {n} faces"), 2, |_| run(&a, &json!({"type": "REMESH", "voxel_size": size}), &NoScene));
    }
    let cube = Primitive::Cube { size: 0.5 }.build();
    let big = ball(512);
    time("boolean, small cube out of 131k faces", 2, |_| boolean::boolean(&big, &[(&cube, Affine3A::from_translation(Vec3::X))], BooleanOp::Difference).unwrap());
    let plate = transformed(&Primitive::Cube { size: 2.0 }.build(), &Affine3A::from_scale(vec3(20.0, 20.0, 0.5)));
    let drill = Primitive::Cylinder { vertices: 32, radius: 0.4, depth: 4.0, caps: true }.build();
    let list: Vec<(&Mesh, Affine3A)> = (0..400).map(|i| (&drill, Affine3A::from_translation(vec3((i % 20) as f32 * 2.0 - 19.0, (i / 20) as f32 * 2.0 - 19.0, 0.0)))).collect();
    time("boolean, 400 holes in a plate", 2, |_| boolean::boolean(&plate, &list, BooleanOp::Difference).unwrap());
    for n in [64, 256] {
        let a = ball(n);
        let edges: Vec<u32> = (0..a.edge_count() as u32).collect();
        for segments in [1, 4] {
            time(&format!("bevel, {} edges, {segments} segments", edges.len()), 2, |_| bevel::bevel_edges(&a, &edges, &[], &bevel::BevelOptions { width: 0.002, segments, ..Default::default() }).unwrap());
        }
    }
}
