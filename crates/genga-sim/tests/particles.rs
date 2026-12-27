mod common;
use common::*;
use genga_core::*;
use genga_sim::*;
use std::sync::Arc;

fn plane() -> Arc<Mesh> {
    Arc::new(Primitive::from_name("plane").unwrap().build())
}
fn run(mesh: &Arc<Mesh>, transform: Affine3A, colliders: Vec<ColliderInput>, fields: Vec<FieldInput>) -> impl FnMut(f32) -> EmitterInput + use<> {
    let mesh = mesh.clone();
    move |_| EmitterInput { mesh: mesh.clone(), transform, colliders: colliders.clone(), fields: fields.clone() }
}
fn system(f: impl FnOnce(&mut ParticleSystem)) -> ParticleSystem {
    let mut s = ParticleSystem { count: 1000, frame_start: 1.0, frame_end: 101.0, normal_velocity: 0.0, ..Default::default() };
    f(&mut s);
    s
}

#[test]
fn born_evenly_and_dying_on_time() {
    let s = system(|_| {});
    let mut c = ParticleCache::default();
    let mut i = run(&plane(), Affine3A::IDENTITY, vec![], vec![]);
    // 10 per frame, each lives 50 frames
    for (f, want) in [(1.0, 1), (11.0, 101), (51.0, 500), (81.0, 500), (126.0, 250), (152.0, 0)] {
        let n = c.particles(1, T, &s, f, &mut i).len();
        assert!((n as i32 - want).abs() <= 10, "frame {f}: {n} instead of {want}");
    }
    assert!(c.particles(1, T, &s, 0.0, &mut i).is_empty());
    // evenly over the surface: each quarter gets its share
    let p = c.particles(1, T, &s, 51.0, &mut i);
    let q = p.iter().filter(|p| p.position.x > 0.0 && p.position.y > 0.0).count();
    assert!((q as i32 - 125).abs() < 20, "{q} of 500 in a quarter");
}

#[test]
fn fall_and_terminal_speed_follow_the_formulas_at_any_frame_rate() {
    for fps in [12.0, 24.0, 60.0] {
        let t = SimTime { fps, ..T };
        let one = |f: &dyn Fn(&mut ParticleSystem)| {
            let s = system(|s| { s.count = 1; s.frame_end = 1.0; s.lifetime = 1e4; f(s); });
            ParticleCache::default().particles(1, t, &s, 1.0 + 2.0 * fps, &mut run(&plane(), Affine3A::IDENTITY, vec![], vec![]))[0]
        };
        assert!((one(&|_| {}).position.z + 0.5 * 9.81 * 4.0).abs() < 2e-3);
        // drag 2/s: v = g/2 (1 - e^-2t), z its integral
        let p = one(&|s| s.drag = 2.0);
        let e = (-4.0f32).exp();
        assert!((p.velocity.z + 4.905 * (1.0 - e)).abs() < 1e-3, "{}", p.velocity);
        assert!((p.position.z + 4.905 * (2.0 - (1.0 - e) / 2.0)).abs() < 3e-3, "{}", p.position);
    }
}

#[test]
fn bouncing_never_goes_through_and_comes_to_rest() {
    let floor = ColliderInput { mesh: mesh("plane"), transform: scaled(0.0, 0.0, 0.0, Vec3::splat(20.0)), thickness: 0.02, friction: 0.5 };
    let s = system(|s| { s.count = 2000; s.frame_end = 1.0; s.lifetime = 1000.0; s.collide = true; s.size = 0.02; s.random_velocity = 3.0; s.object_velocity = vec3(1.0, 0.0, -5.0); s.shape = ParticleShape::Petal; s.angular_velocity = 6.0; });
    let mut c = ParticleCache::default();
    let mut i = run(&plane(), at(0.0, 0.0, 2.0), vec![floor], vec![]);
    let mut high = 0.0f32;
    for f in 1..120 {
        let p = c.particles(1, T, &s, f as f32, &mut i);
        assert_eq!(p.len(), 2000);
        assert!(p.iter().all(|p| p.position.z > 0.0), "frame {f}");
        if f > 24 { high = high.max(p.iter().map(|p| p.position.z).fold(0.0, f32::max)); }
    }
    let p = c.particles(1, T, &s, 120.0, &mut i);
    assert!(p.iter().all(|p| p.velocity.length() < 0.02 && (p.position.z - 0.012).abs() < 1e-3), "still moving");
    assert!(p.iter().filter(|p| (p.rotation * Vec3::Z).z.abs() > 0.99).count() > 1900, "petals lie flat");
    let q = c.particles(1, T, &s, 119.0, &mut i);
    assert!(p.iter().zip(&*q).all(|(a, b)| a.rotation.dot(b.rotation).abs() > 0.99999), "nothing turns on the ground");
}

#[test]
fn a_moving_body_sweeps_particles_along() {
    // a wall moves through floating dust; nothing may end up behind it
    let c = mesh("cube");
    let s = system(|s| { s.count = 500; s.frame_end = 1.0; s.lifetime = 1000.0; s.gravity = 0.0; s.collide = true; s.size = 0.01; s.bounce = 0.0; });
    let m = plane();
    let mut i = |f: f32| EmitterInput { mesh: m.clone(), transform: Affine3A::IDENTITY, fields: vec![], colliders: vec![ColliderInput { mesh: c.clone(), transform: scaled(-1.6 + (f - 1.0) / 24.0 * 2.0, 0.0, 0.0, vec3(0.5, 3.0, 3.0)), thickness: 0.0, friction: 0.0 }] };
    let mut cache = ParticleCache::default();
    for f in [13.0, 25.0, 37.0, 49.0] {
        let front = -1.1 + (f - 1.0) / 24.0 * 2.0;
        let p = cache.particles(1, T, &s, f, &mut i);
        let worst = p.iter().map(|p| p.position.x - front).fold(f32::INFINITY, f32::min);
        assert!(worst > -1e-3, "frame {f}: {worst}");
    }
}

#[test]
fn volume_wind_and_vortex() {
    let ball = Arc::new(Primitive::from_name("sphere").unwrap().build());
    let s = system(|s| { s.count = 3000; s.frame_end = 1.0; s.emit_from = EmitFrom::Volume; s.gravity = 0.0; s.drag = 3.0; s.lifetime = 500.0; });
    let field = |kind, strength, transform| FieldInput { field: ForceField { kind, strength, ..Default::default() }, transform };
    let p = ParticleCache::default().particles(1, T, &s, 1.0, &mut run(&ball, Affine3A::IDENTITY, vec![], vec![]));
    assert!(p.iter().all(|p| p.position.length() < 1.0));
    // uniform in a ball: half of it lies within 0.794 of the radius
    let half = p.iter().filter(|p| p.position.length() < 0.7937).count();
    assert!((half as i32 - 1500).abs() < 120, "{half}");
    let p = ParticleCache::default().particles(1, T, &s, 73.0, &mut run(&ball, Affine3A::IDENTITY, vec![], vec![field(ForceKind::Wind, 4.0, Affine3A::IDENTITY)]));
    assert!(p.iter().all(|p| p.velocity.distance(vec3(0.0, 0.0, 4.0)) < 0.01), "drifts with the wind");
    // around the axis, staying at about the same distance
    let from = ParticleCache::default().particles(1, T, &s, 1.0, &mut run(&ball, Affine3A::IDENTITY, vec![], vec![]));
    let p = ParticleCache::default().particles(1, T, &s, 97.0, &mut run(&ball, Affine3A::IDENTITY, vec![], vec![field(ForceKind::Vortex, 2.0, Affine3A::IDENTITY)]));
    let wide = |p: &[Particle]| p.iter().map(|p| p.position.truncate().length()).sum::<f32>() / p.len() as f32;
    assert!((wide(&p) - wide(&from)).abs() < 0.12, "{} {}", wide(&from), wide(&p));
    assert!(p.iter().filter(|p| p.position.truncate().perp_dot(p.velocity.truncate()) > 0.0).count() > 2950);
}

#[test]
fn any_order_any_threads_and_short_memory_give_the_same() {
    let floor = ColliderInput { mesh: mesh("sphere"), transform: at(0.0, 0.0, -2.0), thickness: 0.0, friction: 0.2 };
    let s = system(|s| { s.count = 5000; s.collide = true; s.turbulence = 3.0; s.angular_velocity = 4.0; s.lifetime_random = 0.5; s.size_random = 0.5; s.random_velocity = 1.0; });
    let (mut a, mut b) = (ParticleCache::default(), ParticleCache::default());
    let (mut i, mut j) = (run(&plane(), Affine3A::IDENTITY, vec![floor.clone()], vec![]), run(&plane(), Affine3A::IDENTITY, vec![floor.clone()], vec![]));
    for f in 1..=80 {
        a.particles(1, T, &s, f as f32, &mut i);
    }
    for f in [50.0, 10.0, 80.0, 30.0, 30.5] {
        assert_eq!(*b.particles(1, T, &s, f, &mut j), *a.particles(1, T, &s, f, &mut i), "frame {f}");
    }
    let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(|| (*ParticleCache::default().particles(1, T, &s, 80.0, &mut run(&plane(), Affine3A::IDENTITY, vec![floor], vec![]))).clone());
    assert_eq!(one, *a.particles(1, T, &s, 80.0, &mut i));
    // half frames lie between whole ones
    let (p, q, m) = (a.particles(1, T, &s, 40.0, &mut i), a.particles(1, T, &s, 41.0, &mut i), a.particles(1, T, &s, 40.5, &mut i));
    let near = |x: &Particle| p.iter().find(|p| p.random == x.random).zip(q.iter().find(|q| q.random == x.random));
    assert!(m.iter().filter_map(|x| near(x).map(|(p, q)| x.position.distance((p.position + q.position) * 0.5))).fold(0.0, f32::max) < 1e-5);
}

#[test]
fn odd_input_does_no_harm() {
    let go = |m: &Arc<Mesh>, t: Affine3A, f: &dyn Fn(&mut ParticleSystem)| {
        let s = system(|s| { s.count = 50; f(s); });
        let mut c = ParticleCache::default();
        for f in [1.0, 5.5, 30.0, 300.0] {
            assert!(c.particles(1, T, &s, f, &mut run(m, t, vec![], vec![])).iter().all(|p| p.position.is_finite() && p.size.is_finite() && p.rotation.is_finite()));
        }
    };
    let empty = Arc::new(Mesh::default());
    let point = Arc::new(Mesh::from_polygons::<[u32; 3]>(vec![Vec3::ZERO], &[], &[]).unwrap());
    for m in [&empty, &point, &plane()] {
        for from in [EmitFrom::Vert, EmitFrom::Face, EmitFrom::Volume] {
            go(m, Affine3A::IDENTITY, &|s| s.emit_from = from);
        }
    }
    go(&plane(), Affine3A::from_scale(Vec3::ZERO), &|_| {});
    go(&plane(), at(f32::NAN, 0.0, 0.0), &|_| {});
    go(&plane(), Affine3A::IDENTITY, &|s| { s.frame_end = -50.0; s.lifetime_random = 7.0; s.size = f32::INFINITY; });
    go(&plane(), Affine3A::IDENTITY, &|s| { s.normal_velocity = f32::NAN; });
    go(&plane(), Affine3A::IDENTITY, &|s| { s.lifetime = 0.0; });
}
