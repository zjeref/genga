//! Not run by default: `cargo test --release -p genga-sim --test speed -- --ignored --nocapture`
mod common;
use common::*;
use genga_core::*;
use genga_sim::*;
use std::{sync::Arc, time::Instant};

/// Time this thread really computed, in ms: on a busy machine the clock on the wall says little.
fn busy() -> f32 {
    let t = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    t.split(' ').next().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0) as f32 * 1e-6
}

#[test]
#[ignore = "speed table"]
fn rigid_2000() {
    for (name, shape) in [("cube", CollisionShape::Box), ("ico_sphere", CollisionShape::ConvexHull)] {
        let c = mesh(name);
        let mut b = vec![floor(|_| {})];
        let mut r = Rng::new(4);
        b.extend((0..2000).map(|i| body(&format!("b{i}"), &c, Affine3A::from_scale_rotation_translation(Vec3::splat(0.2), Quat::from_axis_angle(r.unit_vec3(), r.range(0.0, 3.0)), vec3((i % 10) as f32 * 0.5 - 2.5 + r.range(-0.1, 0.1), (i / 10 % 10) as f32 * 0.5 - 2.5, 0.5 + (i / 100) as f32 * 0.5)), |s| s.collision_shape = shape)));
        let mut r = Rig::new(b);
        let t = Instant::now();
        r.at(1.0);
        println!("{name}: start {:?}", t.elapsed());
        let mut worst = 0.0f32;
        for f in 2..=61 {
            let t = Instant::now();
            r.at(f as f32);
            let ms = t.elapsed().as_secs_f32() * 1e3;
            worst = worst.max(ms);
            if f % 20 == 1 {
                println!("  frame {f}: {ms:.1} ms");
            }
        }
        println!("  {:.1} ms per frame on average, {worst:.1} at worst", t.elapsed().as_secs_f32() * 1e3 / 60.0);
    }
}

fn grid(nx: u32, ny: u32, upright: bool) -> Arc<Mesh> {
    let mut m = Primitive::Grid { x_subdivisions: nx, y_subdivisions: ny, size: 1.0 }.build();
    let top: Vec<Vec<VertWeight>> = m.positions.iter().map(|p| if p.y > 0.499 { vec![VertWeight { group: 0, weight: 1.0 }] } else { vec![] }).collect();
    if upright {
        m.positions.make_mut().iter_mut().for_each(|p| *p = vec3(p.x, 0.0, p.y));
    }
    m.vertex_groups = vec!["top".into()];
    m.deform = Deform::from_rows(&top);
    Arc::new(m)
}
fn threads(n: usize, f: impl FnOnce() + Send) {
    rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap().install(f)
}

/// 10,000 vertices
#[test]
#[ignore = "speed table"]
fn cloth_10000() {
    let ball = ColliderInput { mesh: mesh("sphere"), transform: scaled(0.0, 0.0, 0.0, Vec3::splat(0.3)), thickness: 0.005, friction: 0.5 };
    let wind = FieldInput { field: ForceField { kind: ForceKind::Wind, strength: 6.0, ..Default::default() }, transform: Affine3A::from_rotation_x(1.5) };
    for n in [1, 4, 8, 16] {
        threads(n, || {
            for (name, up, colliders, fields, own) in [("curtain in wind", true, vec![], vec![wind.clone()], false), ("sheet on a ball", false, vec![ball.clone()], vec![], false), ("sheet on a ball, self collision", false, vec![ball.clone()], vec![], true)] {
                let m = grid(99, 99, up);
                let s = ClothSettings { pin_group: if up { "top".into() } else { String::new() }, use_self_collision: own, collision_distance: 0.008, ..Default::default() };
                let mut c = ClothCache::default();
                let mut i = |_: f32| ClothInput { mesh: m.clone(), transform: at(0.0, 0.0, 0.35), colliders: colliders.clone(), fields: fields.clone() };
                c.positions(1, T, &s, 11.0, &mut i);
                let (t, b) = (Instant::now(), busy());
                c.positions(1, T, &s, 61.0, &mut i);
                println!("cloth, {n} threads, {name}: {:.1} ms per frame, this thread {:.1}", t.elapsed().as_secs_f32() * 20.0, (busy() - b) * 0.02);
            }
        });
    }
}

/// 100,000 living
#[test]
#[ignore = "speed table"]
fn particles_100000() {
    let m = grid(1, 1, false);
    let floor = ColliderInput { mesh: mesh("sphere"), transform: at(0.0, 0.0, -3.0), thickness: 0.0, friction: 0.2 };
    for n in [1, 4, 16] {
        threads(n, || {
            for collide in [false, true] {
                let s = ParticleSystem { count: 200_000, frame_start: 1.0, frame_end: 101.0, lifetime: 50.0, turbulence: 2.0, angular_velocity: 2.0, random_velocity: 1.0, drag: 0.5, collide, ..Default::default() };
                let mut c = ParticleCache::default();
                let mut i = |_: f32| EmitterInput { mesh: m.clone(), transform: Affine3A::from_scale(Vec3::splat(4.0)), colliders: vec![floor.clone()], fields: vec![] };
                c.particles(1, T, &s, 60.0, &mut i);
                let (t, b) = (Instant::now(), busy());
                (61..=90).for_each(|f| drop(c.particles(1, T, &s, f as f32, &mut i)));
                println!("particles, {n} threads, collide {collide}: {} alive, {:.1} ms per frame, this thread {:.1}", c.particles(1, T, &s, 90.0, &mut i).len(), t.elapsed().as_secs_f32() * 1000.0 / 30.0, (busy() - b) / 30.0);
            }
        });
    }
}
