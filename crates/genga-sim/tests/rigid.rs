mod common;
use common::*;
use genga_core::*;
use genga_sim::*;

#[test]
fn free_fall_follows_the_formula() {
    let mut r = Rig::new(vec![body("ball", &mesh("sphere"), at(0.0, 0.0, 100.0), |_| {})]);
    for f in [1.0, 13.0, 25.0, 49.0] {
        let s = (f - 1.0) / 24.0;
        let want = 100.0 - 0.5 * 9.81 * s * s;
        let z = r.pos(f, "ball").z;
        assert!((z - want).abs() < 0.1 * s + 1e-4, "frame {f}: {z} instead of {want}");
    }
    // half a frame lies in the middle
    let (a, b, m) = (r.pos(20.0, "ball").z, r.pos(21.0, "ball").z, r.pos(20.5, "ball").z);
    assert!((m - (a + b) * 0.5).abs() < 1e-4);
}

#[test]
fn a_ball_bounces_as_high_as_its_restitution_says() {
    for e in [0.8f32, 0.5] {
        let mut r = Rig::new(vec![floor(|_| {}), body("ball", &mesh("sphere"), scaled(0.0, 0.0, 2.25, Vec3::splat(0.25)), |s| { s.collision_shape = CollisionShape::Sphere; s.restitution = e; })]);
        let z: Vec<f32> = (1..100).map(|f| r.pos(f as f32, "ball").z - 0.25).collect();
        let peaks: Vec<f32> = (1..98).filter(|i| z[*i] > z[i - 1] && z[*i] >= z[i + 1]).map(|i| z[i]).collect();
        let want = 2.0 * e * e;
        assert!((peaks[0] - want).abs() < 0.12 * want, "restitution {e}: {peaks:?}, wanted {want}");
        assert!(peaks.windows(2).all(|p| p[1] < p[0] + 1e-3), "gains height: {peaks:?}");
        assert!(z.iter().all(|z| *z > -0.02), "sinks into the floor: {:?}", z.iter().copied().fold(1.0, f32::min));
    }
}

#[test]
fn friction_decides_whether_a_box_slides() {
    // friction 0.5 holds up to atan(0.5) = 26.6 degrees
    let run = |deg: f32| {
        let q = Quat::from_rotation_y(deg.to_radians());
        let n = q * Vec3::Z;
        let slope = body("slope", &mesh("cube"), Affine3A::from_scale_rotation_translation(vec3(20.0, 20.0, 0.5), q, n * -0.5), |s| { s.kind = RigidBodyKind::Passive; s.collision_shape = CollisionShape::Box; });
        let b = body("box", &mesh("cube"), Affine3A::from_scale_rotation_translation(Vec3::splat(0.25), q, n * 0.25), |s| s.collision_shape = CollisionShape::Box);
        let mut r = Rig::new(vec![slope, b]);
        (r.pos(49.0, "box") - n * 0.25).length()
    };
    assert!(run(10.0) < 0.01 && run(24.0) < 0.02, "{} {}", run(10.0), run(24.0));
    // sliding: a = g (sin - mu cos), 2 seconds
    for deg in [32.0f32, 40.0] {
        let a = 9.81 * (deg.to_radians().sin() - 0.5 * deg.to_radians().cos());
        let (got, want) = (run(deg), 0.5 * a * 4.0);
        assert!((got - want).abs() < 0.06 * want + 0.02, "{deg} degrees: slid {got}, wanted {want}");
    }
}

#[test]
fn twenty_boxes_stand_still_and_small_ones_stay_on_the_floor() {
    for size in [1.0f32, 0.1] {
        let c = mesh("cube");
        let mut b = vec![floor(|_| {})];
        b.extend((0..20).map(|i| body(&format!("b{i}"), &c, scaled(0.0, 0.0, size * (0.5 + i as f32), Vec3::splat(size * 0.5)), |_| {})));
        let mut r = Rig::new(b);
        let end = r.at(241.0);
        for i in 0..20 {
            let p: Vec3 = end[&*format!("b{i}")].translation.into();
            let want = vec3(0.0, 0.0, size * (0.5 + i as f32));
            assert!(p.distance(want) < size * 0.06, "size {size}, box {i}: {p} instead of {want}");
        }
        let (a, b) = (r.at(200.0), r.at(241.0));
        assert!(a.values().zip(b.values()).all(|(a, b)| a.translation.distance(b.translation) < size * 1e-3), "still creeping");
    }
}

#[test]
fn momentum_is_kept_and_energy_never_grows() {
    let s = mesh("sphere");
    let ball = |n: &str, x: f32, v: f32, m: f32| body(n, &s, scaled(x, 0.0, 0.0, Vec3::splat(0.5)), |s| { s.collision_shape = CollisionShape::Sphere; s.initial_velocity = vec3(v, 0.0, 0.0); s.mass = m; s.restitution = 1.0; });
    let mut r = Rig { t: SimTime { gravity: Vec3::ZERO, ..T }, ..Rig::new(vec![ball("a", -3.0, 4.0, 2.0), ball("b", 0.0, 0.0, 1.0)]) };
    let v = |r: &mut Rig, n: &str, f: f32| (r.pos(f + 1.0, n).x - r.pos(f, n).x) * 24.0;
    let (a, b) = (v(&mut r, "a", 40.0), v(&mut r, "b", 40.0));
    assert!((2.0 * a + b - 8.0).abs() < 0.02, "momentum {}", 2.0 * a + b);
    // elastic: 4/3 and 16/3
    assert!((a - 4.0 / 3.0).abs() < 0.1 && (b - 16.0 / 3.0).abs() < 0.15, "{a} {b}");
    assert!(a * a + 0.5 * b * b <= 16.0 * 1.001);
}

#[test]
fn asking_in_any_order_gives_the_same() {
    let make = || {
        let c = mesh("cube");
        let mut b = vec![floor(|_| {})];
        let mut r = Rng::new(4);
        b.extend((0..40).map(|i| body(&format!("b{i}"), &c, Affine3A::from_scale_rotation_translation(Vec3::splat(0.2), Quat::from_axis_angle(r.unit_vec3(), r.range(0.0, 3.0)), vec3(r.range(-0.6, 0.6), r.range(-0.6, 0.6), 0.5 + i as f32 * 0.45)), |s| s.restitution = 0.3)));
        Rig::new(b)
    };
    let (mut a, mut b) = (make(), make());
    for f in 1..=80 {
        a.at(f as f32);
    }
    for f in [50.0, 10.0, 80.0, 30.0, 30.5] {
        assert_eq!(*b.at(f), *a.at(f), "frame {f}");
    }
    let one = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap().install(|| (*make().at(80.0)).clone());
    assert_eq!(one, *a.at(80.0));
}

#[test]
fn a_carried_body_is_let_go_with_its_speed() {
    let c = mesh("cube");
    let mut r = Rig::new(vec![]);
    // carried along X at 3 m/s until frame 25, then thrown
    r.bodies = Box::new(move |f| vec![body("box", &c, at((f.min(60.0) - 1.0) / 24.0 * 3.0, 0.0, 50.0), |s| s.kinematic = f < 25.0)]);
    assert!((r.pos(25.0, "box") - vec3(3.0, 0.0, 50.0)).length() < 1e-5);
    assert!((r.pos(12.5, "box").x - 11.5 / 24.0 * 3.0).abs() < 1e-5, "exact between frames too");
    let p = r.pos(49.0, "box");
    assert!((p.x - 6.0).abs() < 0.02 && (p.z - (50.0 - 4.905)).abs() < 0.12, "{p}");
}

#[test]
fn a_moving_platform_carries_and_a_paddle_pushes() {
    let c = mesh("cube");
    let mut r = Rig::new(vec![]);
    r.bodies = Box::new(move |f| {
        let s = (f - 1.0) / 24.0;
        let platform = body("platform", &c, scaled(0.0, 0.0, s - 0.1, vec3(2.0, 2.0, 0.1)), |s| { s.kind = RigidBodyKind::Passive; s.collision_shape = CollisionShape::Box; });
        let paddle = body("paddle", &c, scaled(20.0 + 2.0 * s, 0.0, 0.5, vec3(0.1, 1.0, 0.5)), |s| s.kind = RigidBodyKind::Passive);
        vec![floor(|s| s.friction = 0.0), platform, paddle, body("lift", &c, scaled(0.0, 0.0, 0.5, Vec3::splat(0.5)), |_| {}), body("puck", &c, scaled(21.0, 0.0, 0.5, Vec3::splat(0.5)), |s| s.friction = 0.0)]
    });
    // the platform passes through the floor's top at the start; what stands on it goes up with it
    let z = r.pos(73.0, "lift").z;
    assert!((z - 3.5).abs() < 0.05, "{z}");
    let x = r.pos(73.0, "puck").x;
    assert!((26.55..27.2).contains(&x), "{x}");
}

#[test]
fn fast_and_tiny_bodies_do_not_pass_through() {
    let c = mesh("cube");
    let wall = body("wall", &mesh("plane"), Affine3A::from_scale_rotation_translation(Vec3::splat(5.0), Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), vec3(5.0, 0.0, 2.0)), |s| { s.kind = RigidBodyKind::Passive; s.collision_shape = CollisionShape::Mesh; });
    let shot = body("shot", &c, scaled(0.0, 0.0, 2.0, Vec3::splat(0.05)), |s| s.initial_velocity = vec3(200.0, 0.0, 0.0));
    let die = body("die", &c, scaled(0.0, 1.0, 3.0, Vec3::splat(0.008)), |_| {});
    let sheet = body("ground", &mesh("plane"), scaled(0.0, 0.0, 0.0, Vec3::splat(10.0)), |s| { s.kind = RigidBodyKind::Passive; s.collision_shape = CollisionShape::ConvexHull; });
    let mut r = Rig::new(vec![wall, shot, die, sheet]);
    for f in 1..100 {
        let (p, d) = (r.pos(f as f32, "shot"), r.pos(f as f32, "die"));
        assert!(p.x < 5.0 && p.z > 0.0 && d.z > 0.0, "frame {f}: {p} {d}");
    }
    assert!((r.pos(99.0, "die").z - 0.008).abs() < 2e-3, "{}", r.pos(99.0, "die").z);
}

#[test]
fn odd_input_does_no_harm() {
    let c = mesh("cube");
    let empty = std::sync::Arc::new(RenderMesh::default());
    let list = vec![
        floor(|_| {}),
        body("empty", &empty, at(5.0, 0.0, 1.0), |_| {}),
        body("flat", &c, scaled(2.0, 0.0, 1.0, vec3(1.0, 1.0, 0.0)), |_| {}),
        body("nothing", &c, scaled(4.0, 0.0, 1.0, Vec3::ZERO), |_| {}),
        body("nan", &c, at(f32::NAN, 0.0, 1.0), |_| {}),
        body("mirrored", &c, scaled(8.0, 0.0, 1.0, vec3(-0.5, 0.5, 0.5)), |s| s.collision_shape = CollisionShape::Mesh),
        body("silly", &c, scaled(-4.0, 0.0, 1.0, Vec3::splat(0.5)), |s| { s.mass = f32::INFINITY; s.initial_velocity = vec3(f32::NAN, 0.0, 0.0); s.friction = -3.0; }),
        body("off", &c, at(-9.0, 0.0, 6.0), |s| s.enabled = false),
        body("inside a", &c, at(20.0, 0.0, 1.0), |_| {}),
        body("inside b", &c, at(20.1, 0.0, 1.2), |_| {}),
    ];
    let w = check_bodies(&list);
    assert!(w.iter().any(|w| w.contains("inside a") && w.contains("inside b")), "{w:?}");
    assert!(w.iter().any(|w| w.contains("\"empty\"")) && w.iter().any(|w| w.contains("\"nan\"")), "{w:?}");
    let mut r = Rig::new(list);
    for f in 1..60 {
        assert!(r.at(f as f32).values().all(|m| m.is_finite()));
    }
    assert!(!r.at(59.0).contains_key("nan") && !r.at(59.0).contains_key("floor"));
    assert_eq!(r.pos(59.0, "off"), vec3(-9.0, 0.0, 6.0));
    assert!((r.pos(59.0, "mirrored").z - 0.5).abs() < 0.02 && r.at(59.0)["mirrored"].matrix3.determinant() < 0.0);
    assert!(r.pos(59.0, "flat").z.abs() < 0.03);
    let (a, b) = (r.pos(59.0, "inside a"), r.pos(59.0, "inside b"));
    assert!(a.distance(b) > 1.9 && a.distance(b) < 5.0, "{a} {b}");
}

#[test]
fn a_concave_body_hangs_on_a_peg() {
    // a ring dropped over a thin post: a hull would have no hole
    let ring = body("ring", &mesh("torus"), at(0.0, 0.0, 3.0), |s| s.collision_shape = CollisionShape::Mesh);
    let post = body("post", &mesh("cylinder"), scaled(0.0, 0.0, 1.0, vec3(0.3, 0.3, 1.0)), |s| { s.kind = RigidBodyKind::Passive; s.collision_shape = CollisionShape::Cylinder; });
    let mut r = Rig::new(vec![floor(|_| {}), ring, post]);
    let p = r.pos(97.0, "ring");
    assert!((p.z - 0.25).abs() < 0.05 && p.truncate().length() < 0.6, "{p}");
}

#[test]
fn fields_push_bodies() {
    let field = |kind, strength, transform| FieldInput { field: ForceField { kind, strength, ..Default::default() }, transform };
    let still = SimTime { gravity: Vec3::ZERO, ..T };
    let c = mesh("cube");
    let one = |m: f32| vec![body("b", &c, scaled(2.0, 0.0, 0.0, Vec3::splat(0.5)), |s| s.mass = m)];
    // 10 N on 2 kg for a second
    let mut r = Rig { t: still, fields: vec![field(ForceKind::Force, 10.0, Affine3A::IDENTITY)], ..Rig::new(one(2.0)) };
    assert!((r.pos(25.0, "b").x - 4.5).abs() < 0.05, "{}", r.pos(25.0, "b"));
    // wind never makes anything faster than itself, and heavy things hardly move
    let wind = field(ForceKind::Wind, 8.0, Affine3A::IDENTITY);
    let speed = |m: f32| {
        let mut r = Rig { t: still, fields: vec![wind.clone()], ..Rig::new(one(m)) };
        (r.pos(241.0, "b").z - r.pos(240.0, "b").z) * 24.0
    };
    assert!((7.0..8.01).contains(&speed(0.5)), "{}", speed(0.5));
    assert!(speed(5000.0) < 0.2);
}

#[test]
fn shapes_and_volumes_are_recognised() {
    use CollisionShape::*;
    let m = |s: Vec3| Affine3A::from_scale(s);
    let tall = vec3(1.0, 1.0, 2.0);
    for (name, scale, want) in [("cube", tall, Box), ("sphere", Vec3::splat(3.0), Sphere), ("sphere", tall, ConvexHull), ("ico_sphere", Vec3::ONE, Sphere), ("cylinder", tall, Cylinder), ("cone", tall, Cone), ("capsule", Vec3::ONE, Capsule), ("torus", Vec3::ONE, Mesh), ("plane", Vec3::ONE, ConvexHull)] {
        assert_eq!(best_shape(&mesh(name), &m(scale), true), want, "{name}");
    }
    assert_eq!(best_shape(&mesh("plane"), &m(Vec3::ONE), false), Mesh);
    assert_eq!(best_shape(&mesh("torus"), &m(Vec3::ONE), false), Mesh);
    let v = |n: &str, s| solid_volume(&mesh(n), &m(s));
    assert!((v("cube", tall) - 16.0).abs() < 1e-3, "{}", v("cube", tall));
    assert!((v("plane", Vec3::ONE) - 0.04).abs() < 1e-5);
    assert!((v("sphere", Vec3::ONE) - 4.19).abs() < 0.1);
    assert!(is_closed(&mesh("torus")) && !is_closed(&mesh("plane")));
}
