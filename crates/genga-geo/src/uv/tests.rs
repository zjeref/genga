use super::{solve::*, *};
use crate::edit::tests::prim;

#[test]
#[ignore]
fn solver_speed() {
    let n = 320usize;
    let time = |what: &str, t: std::time::Instant| println!("{what}: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = std::time::Instant::now();
    let mut a = System::<2>::new(n * n);
    let place: Vec<Vec3> = (0..n * n).map(|i| vec3((i % n) as f32, (i / n) as f32, 0.0)).collect();
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) as u32;
            a.add(i, i, [[8.001, 0.0], [0.0, 8.001]]);
            for (u, v) in [(x + 1, y), (x, y + 1), (x + 1, y + 1), (x.wrapping_sub(1), y + 1)] {
                if u < n && v < n {
                    let j = (v * n + u) as u32;
                    a.add(i, j, [[-1.0, 0.0], [0.0, -1.0]]);
                    a.add(j, i, [[-1.0, 0.0], [0.0, -1.0]]);
                }
            }
        }
    }
    time("build", t);
    let t = std::time::Instant::now();
    let s = Solver::new(&a, &place);
    time("factor", t);
    let t = std::time::Instant::now();
    let x = s.solve(&vec![[1.0, 2.0]; n * n]);
    time("solve", t);
    assert!(x[0][0].is_finite());
}

const ONE: Vec3 = Vec3::ONE;
fn shape(name: &str) -> Mesh {
    prim(json!({ "shape": name }))
}
/// Unwrap with automatic seams and pack.
fn unwrapped(m: &Mesh) -> (Vec<Vec2>, Packed) {
    let t = Topo::new(m);
    let seams = find_seams(&t, None, &AutoSeams::default(), ONE);
    let mut uv = vec![Vec2::ZERO; m.corner_count()];
    flatten(&t, &mut uv, &Charts::new(&t, None, |e, _, _| seams[e as usize]), Keep::Lengths, ONE);
    let p = pack(&t, &mut uv, None, &Pack::default());
    (uv, p)
}
fn all(m: &Mesh) -> Vec<u32> {
    (0..m.face_count() as u32).collect()
}
/// Mean stretch, mirrored faces, overlap.
fn quality(m: &Mesh, uv: &[Vec2]) -> (f64, usize, f64) {
    let l = islands(&Topo::new(m), uv, None, ONE);
    let s: f64 = l.iter().map(|i| i.surface).sum();
    (l.iter().map(|i| i.stretch * i.surface).sum::<f64>() / s, l.iter().map(|i| i.flipped).sum(), overlap(m, uv, &all(m)).0)
}
fn inside(uv: &[Vec2]) {
    assert!(uv.iter().all(|u| u.is_finite() && u.min_element() >= -1e-5 && u.max_element() <= 1.00001), "outside the square");
}

#[test]
fn unwraps_are_flat_and_do_not_overlap() {
    for (name, islands_max, stretch, fill) in [("cube", 1, 1.0001, 0.45), ("uv_sphere", 2, 1.12, 0.4), ("ico_sphere", 2, 1.15, 0.35), ("cylinder", 3, 1.0001, 0.45), ("cone", 2, 1.0001, 0.5), ("torus", 1, 1.17, 0.35), ("capsule", 3, 1.14, 0.5), ("monkey", 12, 1.13, 0.6), ("grid", 1, 1.0001, 0.95), ("circle", 0, 1.0, 0.0)] {
        let m = shape(name);
        let (uv, p) = unwrapped(&m);
        if m.face_count() == 0 {
            assert_eq!(p.islands, 0);
            continue;
        }
        let q = quality(&m, &uv);
        assert!(q.0 < stretch && q.1 == 0 && q.2 < 1e-3, "{name}: {q:?}");
        assert!(p.islands <= islands_max.max(7) && p.fill > fill, "{name}: {p:?}");
        inside(&uv);
    }
}
#[test]
fn marked_seams_are_the_only_cuts() {
    // a tube of 32 quads, cut once: a rectangle of its true proportions
    let mut m = prim(json!({"shape": "cylinder", "caps": false}));
    let e = m.edges.iter().position(|e| m.positions[e[0] as usize].distance(m.positions[e[1] as usize]) > 1.9).unwrap();
    crate::edit::mark(&mut m, &[e as u32], crate::edit::Mark::Seam, 1.0);
    let t = Topo::new(&m);
    let c = Charts::of_seams(&t, None);
    assert_eq!((c.faces.len(), c.points), (1, 66));
    let mut uv = active_uv(&m);
    let e = flatten(&t, &mut uv, &c, Keep::Lengths, ONE);
    assert!((e - 4.0).abs() < 1e-4, "{e}");
    let around = 64.0 * (std::f32::consts::PI / 32.0).sin();
    let diagonal = uv.iter().flat_map(|a| uv.iter().map(|b| a.distance(*b))).fold(0.0, f32::max);
    assert!((diagonal - vec2(around, 2.0).length()).abs() < 1e-3, "{diagonal}");
}
#[test]
fn closed_or_broken_surfaces_do_not_crash() {
    let try_all = |what: &str, m: &Mesh| {
        let t = Topo::new(m);
        for seams in [false, true] {
            let found = if seams { find_seams(&t, None, &AutoSeams::default(), ONE) } else { vec![false; m.edge_count()] };
            for keep in [Keep::Lengths, Keep::Angles] {
                let mut uv = vec![Vec2::ZERO; m.corner_count()];
                flatten(&t, &mut uv, &Charts::new(&t, None, |e, _, _| found[e as usize]), keep, ONE);
                assert!(uv.iter().all(|u| u.is_finite()), "{what} {keep:?} seams {seams}");
                pack(&t, &mut uv, None, &Pack::default());
                inside(&uv);
                minimize_stretch(&t, &mut uv, None, 20, ONE, &[]);
                assert!(uv.iter().all(|u| u.is_finite()), "{what} {keep:?} seams {seams}");
            }
        }
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        project_smart(&t, &mut uv, None, 1.0, ONE);
        project_faces(m, &mut uv, &all(m), ONE);
        project_cube(m, &mut uv, &all(m), Vec3::ZERO, 0.0);
        project_cylinder(m, &mut uv, &all(m), Vec3::ZERO, Vec3::ZERO, true);
        project_sphere(m, &mut uv, &all(m), Vec3::ZERO, Vec3::Z);
        average_scale(&t, &mut uv, None, ONE);
        picture(&t, &uv, None, 64);
        assert!(uv.iter().all(|u| u.is_finite()), "{what}");
    };
    try_all("sphere", &shape("uv_sphere"));
    try_all("torus", &shape("torus"));
    try_all("empty", &Mesh::default());
    let flat = |p: &[[f32; 3]], f: &[&[u32]]| Mesh::from_polygons(p.iter().map(|p| Vec3::from(*p)).collect(), f, &[]).unwrap();
    try_all("face without area", &flat(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [0., 1., 0.]], &[&[0, 1, 2], &[0, 2, 3]]));
    try_all("all in one point", &flat(&[[1., 1., 1.]; 4], &[&[0, 1, 2], &[0, 2, 3]]));
    try_all("three faces at an edge", &flat(&[[0., 0., 0.], [0., 0., 1.], [1., 0., 0.], [-1., 1., 0.], [-1., -1., 0.]], &[&[0, 1, 2], &[0, 1, 3], &[1, 0, 4]]));
    // a Moebius band has only one side
    let n = 24;
    let p: Vec<Vec3> = (0..n).flat_map(|i| { let a = i as f32 / n as f32 * std::f32::consts::TAU; [-0.3f32, 0.3].map(|r| { let (s, c) = a.sin_cos(); let (hs, hc) = (a / 2.0).sin_cos(); vec3((1.0 + r * hc) * c, (1.0 + r * hc) * s, r * hs) }) }).collect();
    let f: Vec<[u32; 4]> = (0..n as u32).map(|i| { let j = i + 1; if j == n as u32 { [2 * i, 1, 0, 2 * i + 1] } else { [2 * i, 2 * j, 2 * j + 1, 2 * i + 1] } }).collect();
    try_all("Moebius band", &Mesh::from_polygons(p, &f, &[]).unwrap());
}
#[test]
fn packing_keeps_distance_and_obeys() {
    let m = shape("monkey");
    let t = Topo::new(&m);
    let mut uv = vec![Vec2::ZERO; m.corner_count()];
    project_smart(&t, &mut uv, None, 66f32.to_radians(), ONE);
    let before = uv.clone();
    let p = pack(&t, &mut uv, None, &Pack { margin: 0.01, ..Default::default() });
    assert!(p.fill > 0.5, "{p:?}");
    inside(&uv);
    // no two islands come closer than the margin (tested at their corners)
    let c = Charts::of_layout(&t, &uv, None);
    let of = |x: u32| c.of[t.face_of(x) as usize];
    let border: Vec<(Vec2, u32)> = (0..c.faces.len()).flat_map(|i| c.border(&t, i).collect::<Vec<_>>()).map(|x| (uv[x as usize], of(x))).collect();
    let close = border.iter().enumerate().flat_map(|(i, a)| border[..i].iter().filter(|b| b.1 != a.1).map(|b| a.0.distance(b.0))).fold(f32::INFINITY, f32::min);
    assert!(close > 0.0085, "{close}");
    assert!(quality(&m, &uv).2 < 1e-3);
    // all islands by the same factor
    let k: Vec<f64> = islands(&t, &before, None, ONE).iter().zip(islands(&t, &uv, None, ONE)).map(|(a, b)| (b.area / a.area).sqrt()).collect();
    assert!(k.iter().all(|x| (x / k[0] - 1.0).abs() < 1e-2), "{k:?}");
    // only moved
    let mut fixed = before.clone();
    transform(&m, &mut fixed, &all(&m), Vec2::ZERO, 0.0, Vec2::splat(0.1), Vec2::ZERO);
    let small = fixed.clone();
    pack(&t, &mut fixed, None, &Pack { rotate: false, scale: false, ..Default::default() });
    for f in c.faces.iter().take(20) {
        let r = m.face_range(f[0] as usize);
        assert!(((fixed[r.start + 1] - fixed[r.start]) - (small[r.start + 1] - small[r.start])).length() < 1e-5);
    }
}
#[test]
fn thousands_of_islands_pack_quickly() {
    let m = prim(json!({"shape": "grid", "x_subdivisions": 100, "y_subdivisions": 100}));
    let t = Topo::new(&m);
    let mut uv = vec![Vec2::ZERO; m.corner_count()];
    project_faces(&m, &mut uv, &all(&m), ONE);
    let p = pack(&t, &mut uv, None, &Pack { margin: 0.001, ..Default::default() });
    assert_eq!(p.islands, 10_000);
    inside(&uv);
    assert!(p.fill > 0.6 && overlap(&m, &uv, &all(&m)).0 < 1e-3, "{p:?}");
}
#[test]
fn projections_are_not_mirrored_and_do_not_tear() {
    let m = shape("uv_sphere");
    let mut uv = active_uv(&m);
    project_sphere(&m, &mut uv, &all(&m), Vec3::ZERO, Vec3::Z);
    let (lo, hi) = bounds(&m, &uv, &all(&m));
    assert!(lo.y.abs() < 1e-5 && (hi.y - 1.0).abs() < 1e-5 && hi.x - lo.x < 1.04, "{lo} {hi}");
    assert_eq!(quality(&m, &uv).1, 0);
    let wide = (0..m.face_count() as u32).map(|f| { let b = bounds(&m, &uv, &[f]); b.1.x - b.0.x }).fold(0.0, f32::max);
    assert!((wide - 1.0 / 32.0).abs() < 1e-4, "no face runs back across the texture: {wide}");
    let m = shape("cylinder");
    let mut uv = active_uv(&m);
    project_cylinder(&m, &mut uv, &all(&m), Vec3::ZERO, Vec3::Z, true);
    assert_eq!(quality(&m, &uv).1, 0);
    let m = shape("cube");
    let mut uv = active_uv(&m);
    project_cube(&m, &mut uv, &all(&m), Vec3::ZERO, 2.0);
    assert_eq!(quality(&m, &uv).1, 0);
    assert!((quality(&m, &uv).0 - 1.0).abs() < 1e-6);
    inside(&uv);
}
#[test]
fn following_quads_gives_a_grid() {
    // a bent strip becomes straight
    let mut m = prim(json!({"shape": "grid", "x_subdivisions": 8, "y_subdivisions": 2}));
    let p: Vec<Vec3> = m.positions.iter().map(|p| { let a = p.x * 1.2; vec3(a.sin() * (2.0 + p.y), a.cos() * (2.0 + p.y), p.y * 0.3) }).collect();
    m.positions = p.into();
    let t = Topo::new(&m);
    for mode in [Follow::Even, Follow::LengthAverage] {
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        assert_eq!(follow_quads(&t, &mut uv, 3, None, mode).unwrap().len(), 16);
        let turn = |u: Vec2| [u.x, u.y].map(|x| (x * 1e4).round() as i64);
        let (x, y): (std::collections::HashSet<i64>, std::collections::HashSet<i64>) = uv.iter().map(|u| { let [x, y] = turn(*u); (x / 10, y / 10) }).unzip();
        assert_eq!(x.len().max(y.len()), 9, "{mode:?} {x:?} {y:?}");
        assert_eq!(x.len().min(y.len()), 3);
        assert_eq!(islands(&t, &uv, None, ONE).len(), 1);
    }
    assert!(follow_quads(&Topo::new(&shape("ico_sphere")), &mut [], 0, None, Follow::Even).is_err());
}
#[test]
fn pinned_points_stay_and_the_rest_follows() {
    let m = prim(json!({ "shape": "grid", "x_segments": 12, "y_segments": 12 }));
    let t = Topo::new(&m);
    let (lo, hi) = m.positions.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |b, p| (b.0.min(*p), b.1.max(*p)));
    let unit = |c: usize| { let p = m.positions[m.corner_verts[c] as usize]; ((p - lo) / (hi - lo)).truncate() };
    let edge = |u: Vec2| u.x.min(1.0 - u.x) < 1e-4 && u.y.min(1.0 - u.y) < 1e-4;
    // the corners of a trapezium that is turned by a quarter
    let place = |u: Vec2| vec2(0.9 - 0.4 * u.y, 0.2 + 0.6 * (0.5 + (u.x - 0.5) * (1.0 - 0.5 * u.y)));
    let pins: Vec<bool> = (0..m.corner_count()).map(|c| edge(unit(c))).collect();
    assert_eq!(pins.iter().filter(|p| **p).count(), 4);
    let start: Vec<Vec2> = (0..m.corner_count()).map(|c| if pins[c] { place(unit(c)) } else { vec2(7.0, -3.0) }).collect();
    let held = |uv: &[Vec2]| (0..uv.len()).filter(|c| pins[*c]).for_each(|c| assert!(uv[c].distance(start[c]) < 1e-6, "{} {}", uv[c], start[c]));
    let mut uv = start.clone();
    let (e, folded) = flatten_pinned(&t, &mut uv, &Charts::of_seams(&t, None), Keep::Lengths, ONE, &pins);
    held(&uv);
    assert_eq!(folded, 0);
    assert!(e.is_finite());
    assert_eq!(quality(&m, &uv).1, 0, "no face may fold");
    let mean = uv.iter().sum::<Vec2>() / uv.len() as f32;
    assert!((mean - vec2(0.7, 0.5)).length() < 0.08, "{mean}");
    minimize_stretch(&t, &mut uv, None, 50, ONE, &pins);
    held(&uv);
    // one pin only moves the island; its size stays
    let one: Vec<bool> = { let mut n = 0; pins.iter().map(|p| { n += *p as i32; *p && n == 1 }).collect() };
    let mut moved = uv.clone();
    minimize_stretch(&t, &mut moved, None, 50, ONE, &one);
    let (a, b) = (islands(&t, &uv, None, ONE), islands(&t, &moved, None, ONE));
    assert!((a[0].area / b[0].area - 1.0).abs() < 0.1, "{} {}", a[0].area, b[0].area);
    // packing leaves the island alone
    let (free, n) = free_islands(&t, &uv, None, &pins);
    assert_eq!((free.iter().filter(|f| **f).count(), n), (0, 1));
    // pins that turn the sheet inside out cannot be met without folding, but they are met
    let mut bad = start.clone();
    let c = pins.iter().position(|p| *p).unwrap();
    bad[c] = vec2(0.55, 0.52);
    let want = bad.clone();
    flatten_pinned(&t, &mut bad, &Charts::of_seams(&t, None), Keep::Lengths, ONE, &pins);
    assert!((0..bad.len()).filter(|c| pins[*c]).all(|c| bad[c].distance(want[c]) < 1e-6) && bad.iter().all(|u| u.is_finite()));
}
#[test]
fn relaxing_and_averaging_keep_their_place() {
    let m = shape("uv_sphere");
    let t = Topo::new(&m);
    let mut uv = active_uv(&m);
    project_sphere(&m, &mut uv, &all(&m), Vec3::ZERO, Vec3::Z);
    let half: Vec<bool> = (0..m.face_count()).map(|f| m.face_center(f).z > 0.3).collect();
    let mut some = uv.clone();
    minimize_stretch(&t, &mut some, Some(&half), 100, ONE, &[]);
    for f in 0..m.face_count() {
        if !half[f] {
            assert_eq!(uv[m.face_range(f)], some[m.face_range(f)]);
        }
    }
    let (a, b) = (islands(&t, &uv, Some(&half), ONE), islands(&t, &some, Some(&half), ONE));
    assert!(b[0].stretch < a[0].stretch * 0.7, "{} {}", a[0].stretch, b[0].stretch);
    assert!((a[0].area / b[0].area - 1.0).abs() < 1e-3);
    assert!(((a[0].min + a[0].max) - (b[0].min + b[0].max)).length() < 0.2);
    // three islands of one size on the mesh, three sizes in the layout
    let m = shape("cube");
    let t = Topo::new(&m);
    let mut uv = active_uv(&m);
    project_faces(&m, &mut uv, &all(&m), ONE);
    transform(&m, &mut uv, &[1], vec2(5.0, 0.0), 0.0, Vec2::splat(0.1), Vec2::ZERO);
    transform(&m, &mut uv, &[2], vec2(9.0, 0.0), 1.0, Vec2::splat(3.0), Vec2::ZERO);
    let area = |l: &[Vec2]| all(&m).iter().map(|f| face_uv_area(&m, l, *f)).sum::<f64>();
    let old = area(&uv);
    average_scale(&t, &mut uv, None, ONE);
    assert!((area(&uv) / old - 1.0).abs() < 1e-5);
    assert!((face_uv_area(&m, &uv, 1) / face_uv_area(&m, &uv, 2) - 1.0).abs() < 1e-5);
}
#[test]
fn overlap_is_measured() {
    let m = prim(json!({"shape": "grid", "x_subdivisions": 2, "y_subdivisions": 1}));
    let mut uv = active_uv(&m);
    project_flat(&m, &mut uv, &all(&m), Vec3::ZERO, Vec3::X * 0.5, Vec3::Y * 0.5);
    assert_eq!(overlap(&m, &uv, &all(&m)), (0.0, 1.0));
    transform(&m, &mut uv, &[1], vec2(-0.25, 0.0), 0.0, Vec2::ONE, Vec2::ZERO);
    let (o, fill) = overlap(&m, &uv, &all(&m));
    assert!((o - 1.0 / 3.0).abs() < 0.01 && (fill - 0.75).abs() < 0.01, "{o} {fill}");
}

/// `cargo test --release -p genga-geo packing_speed -- --ignored --nocapture`
#[test]
#[ignore]
fn packing_speed() {
    for (name, n) in [("cube", 1), ("ico_sphere", 1), ("monkey", 1), ("cylinder", 16), ("ico_sphere", 8), ("ico_sphere", 20), ("ico_sphere", 40)] {
        let mut m = shape(name);
        if n > 1 {
            m = crate::edit::duplicate(&m, &all(&m), &[], &[], &(1..n).map(|i| Affine3A::from_scale(Vec3::splat(1.0 / (1.0 + i as f32 * 0.3)))).collect::<Vec<_>>()).mesh;
        }
        let t = Topo::new(&m);
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        for f in 0..m.face_count() {
            let r = m.face_range(f);
            let (x, y) = crate::edit::plane(m.face_normal_raw(f).normalize_or(Vec3::Z));
            r.for_each(|c| { let p = m.positions[m.corner_verts[c] as usize]; uv[c] = vec2(p.dot(x), p.dot(y)) + vec2(f as f32 * 10.0, 0.0) });
        }
        let start = std::time::Instant::now();
        let p = pack(&t, &mut uv, None, &Pack::default());
        println!("{name} x{n}: {} islands, fill {:.3}, {:.0} ms, overlap {:.4}", p.islands, p.fill, start.elapsed().as_secs_f64() * 1e3, overlap(&m, &uv, &all(&m)).0);
    }
}
/// A ramp that winds up two and a half times looks up everywhere: laid flat in one piece it would cover itself.
#[test]
fn what_winds_over_itself_is_cut() {
    let n = 60u32;
    let p: Vec<Vec3> = (0..=n).flat_map(|i| { let a = i as f32 / 24.0 * std::f32::consts::TAU; [0.5f32, 1.0].map(|r| vec3(a.cos() * r, a.sin() * r, a * 0.04)) }).collect();
    let f: Vec<[u32; 4]> = (0..n).map(|i| [2 * i, 2 * i + 1, 2 * i + 3, 2 * i + 2]).collect();
    let m = Mesh::from_polygons(p, &f, &[]).unwrap();
    let t = Topo::new(&m);
    let mut uv = vec![Vec2::ZERO; m.corner_count()];
    let pieces = project_smart(&t, &mut uv, None, 1.0, ONE);
    assert!((3..6).contains(&pieces), "{pieces}");
    assert_eq!(Charts::of_layout(&t, &uv, None).faces.len(), pieces);
    pack(&t, &mut uv, None, &Pack::default());
    assert!(overlap(&m, &uv, &all(&m)).0 < 0.002, "{}", overlap(&m, &uv, &all(&m)).0);
}
