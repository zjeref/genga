use super::*;
use std::f32::consts::PI;

fn one(solid: Solid) -> ClayShape {
    ClayShape { solid, ..Default::default() }
}
fn clay(shapes: Vec<ClayShape>) -> ClaySettings {
    ClaySettings { shapes, ..Default::default() }
}
fn ball(at: Vec3, d: f32) -> ClayShape {
    ClayShape { location: at, ..one(Solid::Sphere { size: Vec3::splat(d) }) }
}
fn cube(at: Vec3, size: Vec3) -> ClayShape {
    ClayShape { location: at, ..one(Solid::Box { size, round: 0.0 }) }
}
/// Closed, every edge between exactly two faces that run along it in opposite directions, no face
/// using a vertex twice. Returns the enclosed volume.
fn check(m: &Mesh) -> f32 {
    m.validate().unwrap();
    let mut uses = vec![(0u8, 0u8); m.edge_count()];
    for f in 0..m.face_count() {
        let r = m.face_range(f);
        let v = m.face_verts(f);
        for (i, c) in r.clone().enumerate() {
            let e = m.corner_edges[c] as usize;
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            assert_ne!(a, b);
            if m.edges[e] == [a, b] {
                uses[e].0 += 1;
            } else {
                assert_eq!(m.edges[e], [b, a]);
                uses[e].1 += 1;
            }
        }
        let mut s = v.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), v.len(), "a face uses a vertex twice");
    }
    assert!(uses.iter().all(|u| *u == (1, 1)), "{} open or crowded edges of {}", uses.iter().filter(|u| **u != (1, 1)).count(), uses.len());
    let mut e: Vec<[u32; 2]> = m.edges.iter().map(|e| [e[0].min(e[1]), e[0].max(e[1])]).collect();
    e.sort();
    let n = e.len();
    e.dedup();
    assert_eq!(e.len(), n, "two edges between the same vertices");
    let (tris, _) = m.triangulate();
    tris.iter().map(|t| m.positions[m.corner_verts[t[0] as usize] as usize].dot(m.positions[m.corner_verts[t[1] as usize] as usize].cross(m.positions[m.corner_verts[t[2] as usize] as usize])) / 6.0).sum()
}
fn build(c: &ClaySettings) -> (Mesh, f32) {
    let m = mesh(c, false, &[]);
    let v = check(&m);
    (m, v)
}
#[allow(dead_code)]
fn pieces(m: &Mesh) -> Vec<(usize, Vec3)> {
    let mut root: Vec<usize> = (0..m.vert_count()).collect();
    fn up(r: &mut [usize], mut i: usize) -> usize {
        while r[i] != i {
            r[i] = r[r[i]];
            i = r[i];
        }
        i
    }
    for e in &m.edges {
        let (a, b) = (up(&mut root, e[0] as usize), up(&mut root, e[1] as usize));
        root[a] = b;
    }
    let mut out: std::collections::BTreeMap<usize, (usize, Vec3)> = Default::default();
    for i in 0..m.vert_count() {
        out.entry(up(&mut root, i)).or_insert((0, m.positions[i])).0 += 1;
    }
    out.into_values().collect()
}
fn near(a: f32, b: f32, rel: f32) {
    assert!((a - b).abs() <= rel * b.abs(), "{a} is not {b}");
}

#[test]
fn volumes_of_plain_solids() {
    let s = |s: Solid| build(&clay(vec![one(s)])).1;
    near(s(Solid::Sphere { size: Vec3::ONE }), PI / 6.0, 0.015);
    near(s(Solid::Sphere { size: vec3(1.0, 0.5, 2.0) }), PI / 6.0, 0.015);
    near(s(Solid::Box { size: vec3(1.0, 2.0, 0.3), round: 0.0 }), 0.6, 0.0005);
    near(s(Solid::Cylinder { radius: 0.5, height: 1.0, top: None, round: 0.0 }), PI * 0.25, 0.015);
    near(s(Solid::Cylinder { radius: 0.5, height: 1.5, top: Some(0.0), round: 0.0 }), PI * 0.125, 0.015);
    near(s(Solid::Capsule { from: Vec3::ZERO, to: Vec3::X, radius: 0.2, end: None }), PI * 0.04 + PI * 0.008 * 4.0 / 3.0, 0.015);
    near(s(Solid::Torus { radius: 1.0, thick: 0.25, arc: PI * 2.0 }), 2.0 * PI * PI * 0.0625, 0.015);
    near(s(Solid::Extrude { outline: vec![vec2(0.0, 0.0), vec2(2.0, 0.0), vec2(0.0, 1.0)], height: 0.5, smooth: false, round: 0.0 }), 0.5, 0.002);
    near(s(Solid::Revolve { outline: vec![vec2(1.0, 0.0), vec2(1.0, 2.0)], smooth: false, round: 0.0 }), 2.0 * PI, 0.015);
    near(s(Solid::Tube { points: vec![[0.0, 0.0, 0.0, 0.2], [1.0, 0.0, 0.0, 0.2]], closed: false, smooth: false }), PI * 0.04 + PI * 0.008 * 4.0 / 3.0, 0.015);
}

#[test]
fn sharp_corners_stay_sharp() {
    let (m, _) = build(&clay(vec![cube(Vec3::ZERO, vec3(1.0, 2.0, 0.5))]));
    // all eight corners are vertices
    for c in Aabb::new(vec3(-0.5, -1.0, -0.25), vec3(0.5, 1.0, 0.25)).corners() {
        assert!(m.positions.iter().any(|p| p.distance(c) < 1e-3), "no vertex at {c}");
    }
    // flat sides need few faces
    assert!(m.face_count() < 2500, "{}", m.face_count());
    assert!(m.positions.iter().all(|p| (p.abs() - vec3(0.5, 1.0, 0.25)).max_element().abs() < 1e-3));
}

#[test]
fn cuts_unions_and_handles() {
    // a hole through a box: volume and one handle
    let hole = ClayShape { op: ClayOp::Cut, ..one(Solid::Cylinder { radius: 0.3, height: 3.0, top: None, round: 0.0 }) };
    let (m, v) = build(&clay(vec![cube(Vec3::ZERO, Vec3::ONE), hole.clone()]));
    near(v, 1.0 - PI * 0.09, 0.005);
    assert_eq!(euler(&m), 0);
    // touching, overlapping, apart
    println!("{:?}", pieces(&build(&clay(vec![ball(Vec3::ZERO, 1.0), ball(Vec3::X * 0.7, 1.0)])).0));
    assert_eq!(euler(&build(&clay(vec![ball(Vec3::ZERO, 1.0), ball(Vec3::X * 0.7, 1.0)])).0), 2);
    assert_eq!(euler(&build(&clay(vec![ball(Vec3::ZERO, 1.0), ball(Vec3::X * 1.7, 1.0)])).0), 4);
    // coplanar faces: where mesh booleans break
    let (m, v) = build(&clay(vec![cube(Vec3::ZERO, Vec3::ONE), cube(Vec3::X, Vec3::ONE), ClayShape { op: ClayOp::Cut, ..cube(vec3(0.5, 0.0, 0.25), vec3(1.0, 1.0, 0.5)) }]));
    near(v, 1.5, 0.002);
    assert_eq!(euler(&m), 2);
    // intersect
    let (_, v) = build(&clay(vec![cube(Vec3::ZERO, Vec3::ONE), ClayShape { op: ClayOp::Intersect, ..cube(Vec3::splat(0.5), Vec3::ONE) }]));
    near(v, 0.125, 0.002);
    // a hollow ball has an inner surface too
    let (m, v) = build(&clay(vec![ClayShape { hollow: 0.1, ..ball(Vec3::ZERO, 1.0) }]));
    near(v, PI / 6.0 * (1.0 - 0.8f32.powi(3)), 0.02);
    assert_eq!(euler(&m), 4);
    // cutting everything away leaves nothing, and that is fine
    assert_eq!(mesh(&clay(vec![ball(Vec3::ZERO, 1.0), ClayShape { op: ClayOp::Cut, ..ball(Vec3::ZERO, 2.0) }]), false, &[]).face_count(), 0);
}

#[test]
fn blending_adds_a_fillet_and_mixes_colour() {
    let two = |k: f32| {
        let mut b = ball(Vec3::X * 0.8, 1.0);
        (b.blend, b.color) = (k, Some([0.0, 0.0, 1.0]));
        let mut a = ball(Vec3::ZERO, 1.0);
        a.color = Some([1.0, 0.0, 0.0]);
        build(&clay(vec![a, b]))
    };
    let (hard, v0) = two(0.0);
    let (soft, v1) = two(0.3);
    assert!(v1 > v0 * 1.02 && v1 < v0 * 1.2, "{v0} {v1}");
    let purple = |m: &Mesh| m.colors[0].data.iter().filter(|c| c[0] > 0.2 && c[2] > 0.2).count();
    assert!(purple(&soft) > 100);
    assert!(purple(&hard) < 40, "{}", purple(&hard));
    let red = soft.colors[0].data.iter().filter(|c| c[0] > 0.99).count();
    assert!(red > 100);
}

#[test]
fn small_details_on_a_big_shape_are_kept() {
    let mut shapes = vec![ball(Vec3::ZERO, 2.0)];
    shapes.push(ClayShape { mirror: [true, false, false], ..ball(vec3(0.3, -0.98, 0.2), 0.06) });
    let (m, _) = build(&clay(shapes));
    // the pupil is a proper little ball
    let small = m.positions.iter().filter(|p| p.distance(vec3(0.3, -0.98, 0.2)) < 0.032).count();
    assert!(small > 60, "{small}");
    assert!(m.positions.iter().filter(|p| p.distance(vec3(-0.3, -0.98, 0.2)) < 0.032).count() > 60);
}

#[test]
fn copies_mirrors_and_warps() {
    let legs = ClayShape { count: 3, step: Vec3::X * 2.0, mirror: [false, true, false], ..ball(vec3(0.0, 1.0, 0.0), 1.0) };
    let (m, v) = build(&clay(vec![legs]));
    assert_eq!(euler(&m), 12);
    near(v, PI, 0.02);
    // six around a ring
    let ring = ClayShape { count: 6, turn: PI / 3.0, ..ball(Vec3::X * 2.0, 1.0) };
    assert_eq!(euler(&build(&clay(vec![ring])).0), 12);
    // a mirror image of something in the middle is not there twice: no swelling
    let mid = ClayShape { mirror: [true; 3], blend: 0.3, ..ball(Vec3::ZERO, 1.0) };
    near(build(&clay(vec![mid])).1, PI / 6.0, 0.01);
    // twisting and bending keep the volume
    let bar = |twist: f32, bend: f32| build(&clay(vec![ClayShape { twist, bend, ..one(Solid::Box { size: vec3(0.4, 0.2, 2.0), round: 0.0 }) }])).1;
    near(bar(1.5, 0.0), 0.16, 0.02);
    near(bar(0.0, 1.0), 0.16, 0.02);
    let taper = build(&clay(vec![ClayShape { taper: -0.5, ..one(Solid::Box { size: Vec3::ONE, round: 0.0 }) }])).1;
    // widths run from 1.5 at the bottom to 0.5 at the top
    near(taper, (1.5f32.powi(2) + 1.5 * 0.5 + 0.25) / 3.0, 0.02);
}

#[test]
fn awkward_input_is_no_problem() {
    let bad = [
        one(Solid::Sphere { size: Vec3::ZERO }), one(Solid::Sphere { size: Vec3::splat(f32::NAN) }), one(Solid::Box { size: vec3(1.0, -1.0, 1.0), round: 5.0 }), one(Solid::Plane {}),
        one(Solid::Tube { points: vec![], closed: true, smooth: true }), one(Solid::Extrude { outline: vec![Vec2::ZERO; 5], height: 1.0, smooth: true, round: 0.0 }), one(Solid::Group { shapes: vec![] }),
        ClayShape { location: Vec3::splat(f32::INFINITY), ..Default::default() }, ClayShape { scale: Vec3::ZERO, ..Default::default() }, ClayShape { op: ClayOp::Cut, ..Default::default() }, ClayShape { op: ClayOp::Intersect, ..Default::default() },
    ];
    for b in &bad {
        assert_eq!(mesh(&clay(vec![b.clone()]), false, &[]).face_count(), 0, "{b:?}");
        // and they do not spoil the others
        if b.op == ClayOp::Add {
            near(build(&clay(vec![ball(Vec3::ZERO, 1.0), b.clone()])).1, PI / 6.0, 0.01);
        }
    }
    assert_eq!(mesh(&clay(vec![]), true, &[]).face_count(), 0);
}

/// Random piles of everything: the promise is a closed surface, always.
#[test]
fn always_closed() {
    let mut r = Rng::new(11);
    for round in 0..60 {
        let mut shapes = vec![];
        for i in 0..2 + r.index(9) {
            let v = |r: &mut Rng, a: f32| vec3(r.range(-a, a), r.range(-a, a), r.range(-a, a));
            let solid = match r.index(9) {
                0 => Solid::Sphere { size: v(&mut r, 1.0).abs() + 0.05 },
                1 => Solid::Box { size: v(&mut r, 1.0).abs() + 0.05, round: if r.f32() < 0.5 { 0.0 } else { 0.1 } },
                2 => Solid::Cylinder { radius: r.range(0.05, 0.6), height: r.range(0.05, 1.5), top: (r.f32() < 0.5).then(|| r.range(0.0, 0.5)), round: 0.0 },
                3 => Solid::Capsule { from: v(&mut r, 0.6), to: v(&mut r, 0.6), radius: r.range(0.02, 0.4), end: Some(r.range(0.0, 0.4)) },
                4 => Solid::Torus { radius: r.range(0.2, 0.8), thick: r.range(0.02, 0.2), arc: r.range(1.0, 6.283) },
                5 => Solid::Tube { points: (0..4).map(|_| { let p = v(&mut r, 0.8); [p.x, p.y, p.z, r.range(0.02, 0.2)] }).collect(), closed: r.f32() < 0.5, smooth: true },
                6 => Solid::Extrude { outline: (0..6).map(|i| Vec2::from_angle(i as f32) * r.range(0.2, 0.8)).collect(), height: r.range(0.05, 1.0), smooth: r.f32() < 0.5, round: 0.0 },
                7 => Solid::Revolve { outline: (0..5).map(|i| vec2(r.range(0.1, 0.6), i as f32 * 0.2 - 0.4)).collect(), smooth: r.f32() < 0.5, round: 0.0 },
                _ => Solid::Group { shapes: vec![ball(Vec3::ZERO, 0.8), ClayShape { op: ClayOp::Cut, ..cube(Vec3::X * 0.3, Vec3::splat(0.5)) }] },
            };
            shapes.push(ClayShape {
                op: if i == 0 { ClayOp::Add } else { [ClayOp::Add, ClayOp::Add, ClayOp::Cut, ClayOp::Paint, ClayOp::Add, ClayOp::Cut, ClayOp::Add][r.index(7)] }, blend: if r.f32() < 0.4 { 0.0 } else { r.range(0.01, 0.4) },
                location: v(&mut r, 0.6), rotation: v(&mut r, 3.0), scale: if r.f32() < 0.7 { Vec3::ONE } else { v(&mut r, 1.0).abs() + 0.3 }, mirror: [r.f32() < 0.3, r.f32() < 0.1, false],
                twist: if r.f32() < 0.2 { r.range(-3.0, 3.0) } else { 0.0 }, bend: if r.f32() < 0.2 { r.range(-1.5, 1.5) } else { 0.0 }, hollow: if r.f32() < 0.15 { 0.05 } else { 0.0 }, solid, ..Default::default()
            });
        }
        let mut c = clay(shapes);
        c.adaptive = round % 4 != 0;
        c.detail = [0.4, 1.0, 0.7][round % 3];
        let m = mesh(&c, false, &[]);
        let v = check(&m);
        assert!(v >= -1e-4, "inside out: {v}");
        assert_eq!(euler(&m) % 2, 0);
    }
}

#[test]
fn even_quads_are_even() {
    let mut b = ball(Vec3::X * 0.6, 0.8);
    b.blend = 0.2;
    let c = clay(vec![ball(Vec3::ZERO, 1.0), b]);
    let m = even_quads(&c, 2000, &[]);
    check(&m);
    near(m.face_count() as f32, 2000.0, 0.1);
    assert!((0..m.face_count()).all(|f| m.face_range(f).len() == 4));
    let len: Vec<f32> = m.edges.iter().map(|e| m.positions[e[0] as usize].distance(m.positions[e[1] as usize])).collect();
    let mean = len.iter().sum::<f32>() / len.len() as f32;
    let spread = (len.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / len.len() as f32).sqrt() / mean;
    assert!(spread < 0.3, "{spread}");
}
