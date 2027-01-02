use super::*;
use crate::edit::{PointTree, tests::prim};

fn ball() -> Mesh {
    prim(json!({"shape": "ico_sphere", "subdivisions": 6}))
}
fn sheet() -> Mesh {
    prim(json!({"shape": "grid", "x_subdivisions": 150, "y_subdivisions": 150}))
}
fn brush(kind: Kind) -> Brush {
    Brush { kind, radius: 0.3, strength: 1.0, ..Default::default() }
}
fn along(a: Vec3, b: Vec3) -> Vec<(Vec3, f32)> {
    (0..=20).map(|i| (a.lerp(b, i as f32 / 20.0), 1.0)).collect()
}
fn across() -> Vec<(Vec3, f32)> {
    along(vec3(-0.6, 0.0, 0.0), vec3(0.6, 0.0, 0.0))
}
/// Height of the vertex closest to a place.
fn height(s: &Sculptor, x: f32, y: f32) -> f32 {
    s.positions().iter().min_by(|a, b| a.truncate().distance(vec2(x, y)).total_cmp(&b.truncate().distance(vec2(x, y)))).unwrap().z
}
/// Everything that follows the shape is as if made anew.
fn consistent(s: &Sculptor, m: &Mesh) {
    let mut m = m.clone();
    s.write(&mut m, None);
    m.validate().unwrap();
    let new = Sculptor::new(&m, None);
    for v in 0..m.vert_count() {
        assert!(s.normals[v].distance(new.normals[v]) < 1e-4, "normal {v}");
    }
    for i in 0..60 {
        let o = vec3((i as f32 * 0.7).sin(), (i as f32 * 1.3).cos(), 3.0);
        let (a, b) = (s.pick(o, Vec3::NEG_Z - o * vec3(0.3, 0.3, 0.0)), new.pick(o, Vec3::NEG_Z - o * vec3(0.3, 0.3, 0.0)));
        assert_eq!(a.is_some(), b.is_some());
        assert!(a.zip(b).is_none_or(|(a, b)| (a.distance - b.distance).abs() < 1e-4));
        let q = o * vec3(0.8, 0.8, 0.1);
        assert!((s.nearest(q).unwrap().distance - new.nearest(q).unwrap().distance).abs() < 1e-5);
    }
}

#[test]
fn a_pass_raises_by_half_the_radius() {
    let m = sheet();
    for spacing in [0.1, 0.2, 0.33] {
        let mut s = Sculptor::new(&m, None);
        let c = s.stroke(Brush { spacing, ..brush(Kind::Draw) }, &across());
        assert!((height(&s, 0.0, 0.0) - 0.15).abs() < 0.012, "spacing {spacing}: {}", height(&s, 0.0, 0.0));
        assert!((height(&s, 0.0, 0.15) - 0.05).abs() < 0.03 && height(&s, 0.0, 0.32) == 0.0 && height(&s, 0.95, 0.0) == 0.0);
        assert!(c.verts.iter().all(|v| m.positions[*v as usize].y.abs() < 0.31) && c.range().end <= m.vert_count());
        consistent(&s, &m);
    }
    let mut s = Sculptor::new(&m, None);
    s.stroke(Brush { invert: true, ..brush(Kind::Draw) }, &[(Vec3::ZERO, 1.0)]);
    assert!((height(&s, 0.0, 0.0) + 0.15).abs() < 0.012, "one point is one full pass: {}", height(&s, 0.0, 0.0));
}
#[test]
fn mirrored_strokes_stay_mirrored() {
    let m = ball();
    for kind in Kind::NAMES.map(|k| k.1) {
        let mut s = Sculptor::new(&m, None);
        // crosses the middle, so the images overlap
        let path: Vec<_> = along(vec3(0.7, -0.6, 0.4), vec3(-0.1, -0.9, 0.5)).into_iter().map(|p| (p.0.normalize(), 1.0)).collect();
        s.stroke(Brush { symmetry: [true, false, false], radius: 0.35, ..brush(kind) }, &path);
        let t = PointTree::new(s.positions().iter().copied().zip(0..));
        let worst = s.positions().iter().map(|p| t.nearest(*p * vec3(-1.0, 1.0, 1.0), 1.0).unwrap().1).fold(0.0, f32::max);
        assert!(worst < 2e-3, "{kind:?}: {worst}");
        if kind == Kind::Mask { assert!(s.mask().contains(&1.0)) } else { assert!(s.positions() != &*m.positions, "{kind:?} did nothing") }
        consistent(&s, &m);
    }
}
#[test]
fn masks_protect() {
    let m = sheet();
    let mut s = Sculptor::new(&m, None);
    s.edit_mask(|v, _| (m.positions[v as usize].x > 0.0) as u8 as f32);
    for kind in Kind::NAMES.map(|k| k.1).into_iter().filter(|k| *k != Kind::Mask) {
        s.stroke(Brush { autosmooth: 0.5, ..brush(kind) }, &across());
    }
    let safe = |s: &Sculptor| (0..m.vert_count()).filter(|v| m.positions[*v].x > 0.0).all(|v| s.positions()[v] == m.positions[v]);
    assert!(safe(&s) && height(&s, -0.4, 0.0) != 0.0);
    // the mask is kept in the mesh and taken up again
    let mut out = m.clone();
    s.write(&mut out, None);
    let mut s = Sculptor::new(&out, None);
    s.stroke(brush(Kind::Draw), &across());
    assert!(safe(&s));
    s.edit_mask(|_, _| 0.0);
    s.write(&mut out, None);
    assert!(out.attributes.is_empty());
}
#[test]
fn grabbing_carries_and_layers_do_not_pile_up() {
    let m = sheet();
    let mut s = Sculptor::new(&m, None);
    s.stroke(brush(Kind::Grab), &[(Vec3::ZERO, 1.0), (vec3(0.1, 0.0, 0.2), 1.0), (vec3(0.2, 0.1, 0.5), 1.0)]);
    let top = s.positions().iter().copied().max_by(|a, b| a.z.total_cmp(&b.z)).unwrap();
    assert!(top.distance(vec3(0.2, 0.1, 0.5)) < 0.01, "{top}");
    consistent(&s, &m);

    let mut s = Sculptor::new(&m, None);
    let there_and_back: Vec<_> = across().into_iter().chain(across().into_iter().rev()).collect();
    s.stroke(brush(Kind::Layer), &there_and_back);
    assert!((height(&s, 0.0, 0.0) - 0.075).abs() < 4e-3 && (height(&s, 0.3, 0.0) - 0.075).abs() < 4e-3);

    // pulled out along the stroke
    let mut s = Sculptor::new(&m, None);
    s.stroke(brush(Kind::SnakeHook), &along(Vec3::ZERO, vec3(0.0, 0.3, 1.0)));
    assert!(s.positions().iter().any(|p| p.z > 0.85), "{:?}", s.positions().iter().map(|p| p.z).fold(0.0, f32::max));
}
#[test]
fn smoothing_and_flattening() {
    let mut m = sheet();
    let rough: Vec<Vec3> = m.positions.iter().map(|p| *p + Vec3::Z * ((p.x * 40.0).sin() * (p.y * 37.0).cos() * 0.02)).collect();
    m.positions = rough.into();
    let spread = |s: &Sculptor| { let z: Vec<f32> = s.positions().iter().filter(|p| p.x.abs() < 0.4 && p.y.abs() < 0.1).map(|p| p.z).collect(); z.iter().map(|z| z * z).sum::<f32>() / z.len() as f32 };
    let before = spread(&Sculptor::new(&m, None));
    for kind in [Kind::Smooth, Kind::Flatten] {
        let mut s = Sculptor::new(&m, None);
        s.stroke(Brush { strength: 0.9, ..brush(kind) }, &across());
        assert!(spread(&s) < before * 0.25, "{kind:?}: {} of {before}", spread(&s));
        consistent(&s, &m);
    }
    let mut s = Sculptor::new(&m, None);
    s.stroke(brush(Kind::Scrape), &across());
    assert!(s.positions().iter().zip(&m.positions).all(|(a, b)| a.z <= b.z + 1e-3));
}
#[test]
fn thin_parts_and_taking_back() {
    // top and bottom of a thin plate
    let m = crate::edit::subdivide(&prim(json!({"shape": "cube"})), &(0..12).collect::<Vec<_>>(), &crate::edit::Subdivide { cuts: 30, ..Default::default() }).mesh;
    let mut m = m;
    m.positions = m.positions.iter().map(|p| *p * vec3(1.0, 1.0, 0.03)).collect();
    let mut s = Sculptor::new(&m, None);
    s.stroke(brush(Kind::Draw), &[(vec3(0.0, 0.0, 0.03), 1.0)]);
    assert!(s.positions().iter().zip(&m.positions).all(|(a, b)| b.z > 0.0 || a == b), "the bottom moved");
    assert!(s.positions().iter().any(|p| p.z > 0.12));
    let shape = s.positions().to_vec();
    s.begin(brush(Kind::Inflate), vec3(0.3, 0.0, 0.03), 1.0);
    s.stroke_to(vec3(-0.3, 0.0, 0.03), 0.7);
    assert!(s.positions() != &shape[..]);
    let c = s.cancel();
    assert!(s.positions() == &shape[..] && !c.verts.is_empty() && !s.end());
    consistent(&s, &m);
}
#[test]
fn odd_input() {
    let mut s = Sculptor::new(&Mesh::default(), None);
    assert!(s.stroke(brush(Kind::Draw), &across()).verts.is_empty() && s.nearest(Vec3::ZERO).is_none() && s.pick(Vec3::Z, Vec3::NEG_Z).is_none());
    let m = prim(json!({"shape": "cube"}));
    let mut s = Sculptor::new(&m, None);
    for r in [0.0, -1.0, f32::NAN, 1e9] {
        for k in Kind::NAMES {
            s.stroke(Brush { radius: r, ..brush(k.1) }, &[(Vec3::ONE, 1.0), (Vec3::NAN, 1.0), (Vec3::ZERO, f32::MAX)]);
            assert!(s.positions().iter().all(|p| p.is_finite()), "{} {r}", k.0);
        }
        s = Sculptor::new(&m, None);
    }
}

#[test]
fn strokes_bring_their_own_detail() {
    // a brush in the middle of one big quad
    let mut m = serde_json::from_value::<Primitive>(json!({"shape": "cube"})).unwrap().build();
    m.primitive = None;
    let volume = |m: &Mesh| crate::edit::info(m, &Affine3A::IDENTITY);
    let b = Brush { radius: 0.4, strength: 1.0, ..Default::default() };
    let line = [(vec3(-0.3, 0.0, 1.0), 1.0), (vec3(0.3, 0.0, 1.0), 1.0)];
    let (d, most) = stroke_with_detail(&m, None, b, None, &line, 0.05).unwrap();
    d.validate().unwrap();
    assert!(most > 0.15 && most < 0.25, "{most}");
    let i = volume(&d);
    assert!(i.closed && i.volume > 8.02 && i.volume < 8.3, "{} {}", i.closed, i.volume);
    let top = d.positions.iter().map(|p| p.z).fold(0.0, f32::max);
    assert!((top - 1.2).abs() < 0.04, "{top}");
    // fine under the brush, coarse elsewhere
    let length = |e: &[u32; 2]| d.positions[e[0] as usize].distance(d.positions[e[1] as usize]);
    let (near, far): (Vec<_>, Vec<_>) = d.edges.iter().partition(|e| e.iter().all(|v| { let p = d.positions[*v as usize]; p.z > 0.99 && p.y.abs() < 0.3 && p.x.abs() < 0.5 }));
    assert!(near.len() > 500 && near.iter().all(|e| length(e) < 0.05 * 1.34), "{}", near.iter().map(|e| length(e)).fold(0.0, f32::max));
    assert!(far.iter().any(|e| length(e) > 0.6));
    // no slivers
    let thin = d.faces().filter(|f| f.len() == 3).map(|f| { let p: Vec<Vec3> = f.iter().map(|v| d.positions[*v as usize]).collect(); let l = (0..3).map(|i| p[i].distance_squared(p[(i + 1) % 3])).fold(0.0, f32::max); (p[1] - p[0]).cross(p[2] - p[0]).length() / l }).fold(1.0, f32::min);
    assert!(thin > 0.1, "{thin}");
    // pulled out: closed, finely divided all along, and coarser again on request
    let hook = Brush { kind: Kind::SnakeHook, radius: 0.4, strength: 1.0, ..Default::default() };
    let (h, _) = stroke_with_detail(&m, None, hook, None, &[(vec3(0.0, 0.0, 1.0), 1.0), (vec3(0.0, 0.3, 2.5), 1.0)], 0.06).unwrap();
    h.validate().unwrap();
    assert!(volume(&h).closed);
    let one = { let f = refine_under(&m, None, &hook, &[vec3(0.0, 0.0, 1.0)], 0.06).unwrap(); let mut s = Sculptor::new(&f, None); s.stroke(hook, &[(vec3(0.0, 0.0, 1.0), 1.0), (vec3(0.0, 0.3, 2.5), 1.0)]); s.positions().iter().map(|p| p.z).fold(0.0, f32::max) };
    let tip = h.positions.iter().map(|p| p.z).fold(0.0, f32::max);
    assert!((tip - one).abs() < 0.05, "{tip} {one}");
    assert!(h.edges.iter().filter(|e| h.positions[e[0] as usize].z > 1.2).all(|e| h.positions[e[0] as usize].distance(h.positions[e[1] as usize]) < 0.09));
    let coarse = refine_under(&d, None, &b, &line.map(|p| p.0), 0.2).unwrap();
    coarse.validate().unwrap();
    assert!(volume(&coarse).closed && coarse.face_count() * 3 < d.face_count(), "{} {}", coarse.face_count(), d.face_count());
    // an open sheet with UVs and a shape key
    let mut s = sheet();
    s.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: s.positions.clone() }, ShapeKey { name: "up".into(), positions: s.positions.iter().map(|p| *p + Vec3::Z).collect() }];
    let (k, _) = stroke_with_detail(&s, Some(1), Brush { radius: 0.3, ..b }, None, &[(vec3(0.0, 0.0, 1.0), 1.0)], 0.01).unwrap();
    k.validate().unwrap();
    assert!(k.vert_count() > s.vert_count());
    assert!(k.positions.iter().all(|p| p.z == 0.0) && k.shape_keys[1].positions.iter().any(|p| p.z > 1.1));
    assert!(stroke_with_detail(&m, None, b, None, &line, 0.0).is_err() && stroke_with_detail(&m, None, b, None, &line, 1e-5).is_err());
}

// ------------------------------------------------------------ patterns, groups, levels

fn pressed(name: &str, size: f32) -> Pressed {
    let (p, lay, _) = Pattern::named(name).unwrap();
    Pressed { pattern: Arc::new(p), lay, size, roll: 0.0 }
}
#[test]
fn every_pattern_has_relief_and_repeats_without_an_edge() {
    for (name, lay, _, _) in PATTERNS {
        let (p, l, _) = Pattern::named(name).unwrap();
        let (lo, hi) = p.range();
        assert!(l == lay && hi - lo > 0.4 && lo >= -1.0 && hi <= 1.0, "{name}: {lo} to {hi}");
        let n = p.side();
        let jump = |a: usize, b: usize| (p.heights()[a] - p.heights()[b]).abs();
        if lay == Lay::Surface {
            let inside = (0..n).map(|j| jump(j * n + n / 2, j * n + n / 2 + 1)).sum::<f32>() / n as f32;
            let upwards = (0..n).map(|i| jump(n / 2 * n + i, (n / 2 + 1) * n + i)).sum::<f32>() / n as f32;
            let edge = (0..n).map(|j| jump(j * n + n - 1, j * n)).sum::<f32>() / n as f32;
            let top = (0..n).map(|i| jump((n - 1) * n + i, i)).sum::<f32>() / n as f32;
            assert!(edge < inside * 3.0 + 0.03 && top < upwards * 3.0 + 0.03, "{name}: {edge} {top} at the edge, {inside} {upwards} inside");
        }
        if lay == Lay::Stamp {
            assert!((0..n).all(|i| p.heights()[i].abs() < 0.05 && p.heights()[i * n].abs() < 0.05), "{name} is cut off at its edge");
        }
    }
    assert!(Pattern::named("hamered").unwrap_err().to_string().contains("hammered"));
}
#[test]
fn a_picture_stands_upright() {
    // white in the upper left corner
    let p = Pattern::picture(4, 2, &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], false).unwrap();
    assert!(p.at(0.1, 0.65) > 0.9 && p.at(0.9, 0.65) == 0.0 && p.at(0.1, 0.35) == 0.0 && p.at(0.1, 0.95) == 0.0, "a wide picture sits in the middle");
}
#[test]
fn a_stamp_prints_once_and_upright() {
    let m = sheet();
    let mut s = Sculptor::new(&m, None);
    s.press(Some(pressed("rivet", 0.0)));
    s.stroke(Brush { falloff: Falloff::Constant, ..brush(Kind::Layer) }, &[(Vec3::ZERO, 1.0)]);
    let top = height(&s, 0.0, 0.0);
    assert!((top - 0.075).abs() < 0.006, "{top}");
    assert!(height(&s, 0.29, 0.0) < 0.01 && height(&s, 0.2, 0.0) > 0.03);
    consistent(&s, &m);
}
#[test]
fn a_picture_on_the_floor_is_read_from_the_front() {
    let m = sheet();
    let mut s = Sculptor::new(&m, None);
    let light: Vec<f32> = (0..64 * 64).map(|i| (i % 64 < 32) as u8 as f32).collect();
    s.press(Some(Pressed { pattern: Arc::new(Pattern::picture(64, 64, &light, false).unwrap()), ..pressed("rivet", 0.0) }));
    s.stroke(Brush { falloff: Falloff::Constant, ..brush(Kind::Layer) }, &[(Vec3::ZERO, 1.0)]);
    let (left, right) = (height(&s, -0.15, 0.0), height(&s, 0.15, 0.0));
    assert!(left > 0.05 && right < 0.01, "left {left}, right {right}");
}
#[test]
fn a_pattern_stays_in_place_under_the_stroke() {
    let m = sheet();
    let run = |pts: &[(Vec3, f32)], spacing: f32| {
        let mut s = Sculptor::new(&m, None);
        s.press(Some(pressed("hammered", 0.4)));
        s.stroke(Brush { spacing, falloff: Falloff::Constant, ..brush(Kind::Layer) }, pts);
        s.positions().to_vec()
    };
    let back: Vec<_> = across().into_iter().rev().collect();
    let (a, b) = (run(&across(), 0.05), run(&back, 0.05));
    let most = a.iter().zip(&b).filter(|(p, _)| p.x.abs() < 0.5 && p.y.abs() < 0.2).map(|(p, q)| p.distance(*q)).fold(0.0, f32::max);
    let depth = a.iter().map(|p| p.z).fold(0.0, f32::min);
    assert!(depth < -0.04 && most < 0.004, "there and back give the same print: {most} of {depth}");
}
#[test]
fn a_weld_runs_along_its_line() {
    let m = sheet();
    let mut s = Sculptor::new(&m, None);
    s.press(Some(pressed("weld", 0.1)));
    let b = Brush { radius: 0.08, falloff: Falloff::Constant, ..brush(Kind::Layer) };
    s.stroke(b, &along(vec3(-0.5, 0.2, 0.0), vec3(0.5, 0.2, 0.0)));
    for x in [-0.4, -0.1, 0.2, 0.4] {
        assert!(height(&s, x, 0.2) > 0.012, "bead at {x}: {}", height(&s, x, 0.2));
    }
    assert!(height(&s, 0.0, 0.32) == 0.0 && height(&s, 0.7, 0.2) == 0.0);
    consistent(&s, &m);
}
#[test]
fn mirrored_prints_are_mirrored() {
    let m = ball();
    for name in ["screw", "stitches", "scales"] {
        let mut s = Sculptor::new(&m, None);
        s.press(Some(Pressed { roll: 0.4, ..pressed(name, 0.25) }));
        s.stroke(Brush { radius: 0.2, falloff: Falloff::Constant, symmetry: [true, false, false], ..brush(Kind::Layer) }, &[(vec3(0.5, -0.8, 0.3).normalize(), 1.0), (vec3(0.7, -0.6, 0.35).normalize(), 1.0)]);
        let tree = PointTree::new(s.positions().iter().enumerate().map(|(i, p)| (*p, i as u32)));
        let most = s.positions().iter().map(|p| tree.nearest(*p * vec3(-1.0, 1.0, 1.0), 1.0).unwrap().1).fold(0.0, f32::max);
        let moved = s.positions().iter().map(|p| (p.length() - 1.0).abs()).fold(0.0, f32::max);
        assert!(moved > 0.01 && most < 0.004, "{name}: {most} beside the mirror, {moved} moved");
    }
}
#[test]
fn strokes_stay_in_their_group() {
    let mut m = sheet();
    let g: Vec<i32> = (0..m.face_count()).map(|f| if m.face_center(f).x < 0.0 { 1 } else { 2 }).collect();
    write_groups(&mut m, &g);
    assert_eq!(face_groups(&m), g);
    for kind in [Kind::Draw, Kind::Grab, Kind::Smooth, Kind::Mask] {
        let mut s = Sculptor::new(&m, None);
        let pts = if kind == Kind::Grab { vec![(vec3(0.1, 0.0, 0.0), 1.0), (vec3(0.1, 0.0, 0.2), 1.0)] } else { across().into_iter().rev().collect() };
        let c = s.stroke(Brush { within: true, ..brush(kind) }, &pts);
        assert!(kind == Kind::Smooth || !c.verts.is_empty());
        assert!(c.verts.iter().all(|v| m.positions[*v as usize].x > 0.0 || s.positions[*v as usize] == m.positions[*v as usize] && s.mask[*v as usize] == 0.0), "{kind:?}");
    }
}
#[test]
fn groups_from_the_shape() {
    let cube = prim(json!({"shape": "cube"}));
    assert_eq!(split_groups(&cube, Split::Sharp(0.5)), [1, 2, 3, 4, 5, 6]);
    assert_eq!(split_groups(&cube, Split::Pieces), [1; 6]);
    let mut m = cube.clone();
    write_groups(&mut m, &[1; 6]);
    assert!(m.attributes.is_empty(), "one group is no group");
}
#[test]
fn levels_carry_details_up_and_down() {
    let base = prim(json!({"shape": "cube"}));
    let top = add_levels(&base, 4, true).unwrap();
    assert_eq!((level_of(&top), top.face_count()), ((4, 5), 6 * 256));
    // a bump on the fine level
    let mut s = Sculptor::new(&top, None);
    s.stroke(Brush { radius: 0.3, ..brush(Kind::Draw) }, &[(s.pick(vec3(0.0, 0.0, 5.0), Vec3::NEG_Z).unwrap().position, 1.0)]);
    let mut fine = top.clone();
    s.write(&mut fine, None);
    let bump = fine.positions.iter().zip(top.positions.iter()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    // down and up again without a change: exactly the same
    let same = go_to_level(&go_to_level(&fine, 1).unwrap(), 4).unwrap();
    let most = same.positions.iter().zip(fine.positions.iter()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!(bump > 0.1 && most < 2e-6, "{most}");
    // the roughest level, moved and turned: the bump goes along
    let mut rough = go_to_level(&fine, 0).unwrap();
    assert_eq!((rough.vert_count(), level_of(&rough)), (8, (0, 5)));
    let by = Affine3A::from_rotation_translation(Quat::from_rotation_x(1.2), vec3(3.0, 1.0, 0.0));
    rough.positions = rough.positions.iter().map(|p| by.transform_point3(*p)).collect::<Vec<_>>().into();
    let moved = go_to_level(&rough, 4).unwrap();
    let most = moved.positions.iter().zip(fine.positions.iter()).map(|(a, b)| a.distance(by.transform_point3(*b))).fold(0.0, f32::max);
    assert!(most < 1e-4, "the detail turned with the shape: {most}");
    moved.validate().unwrap();
    rough.validate().unwrap();
    // and stays when the file is written and read
    let back: Mesh = serde_json::from_value(serde_json::to_value(&rough).unwrap()).unwrap();
    assert_eq!(back, rough);
}
#[test]
fn a_flat_level_keeps_the_shape() {
    let base = prim(json!({"shape": "cube"}));
    let m = add_levels(&base, 2, false).unwrap();
    assert!(m.positions.iter().all(|p| (p.abs().max_element() - 1.0).abs() < 1e-6));
    assert!(add_levels(&m, 9, true).is_err() && go_to_level(&m, 3).is_err() && go_to_level(&base, 1).unwrap_err().to_string().contains("no levels"));
    let cut = Mesh { levels: m.levels.clone(), ..crate::edit::delete(&m, crate::edit::Delete::Faces, &[0]).mesh };
    assert!(cut.face_count() < m.face_count() && go_to_level(&cut, 0).unwrap_err().to_string().contains("flatten"));
}
#[test]
fn layers_masks_and_groups_cross_the_levels() {
    let mut m = add_levels(&prim(json!({"shape": "cube"})), 3, true).unwrap();
    let basis = m.positions.clone();
    m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: basis.clone() }, ShapeKey { name: "Big".into(), positions: basis.iter().map(|p| *p * 1.5).collect::<Vec<_>>().into() }];
    write_mask(&mut m, &vec![1.0; basis.len()]);
    let g: Vec<i32> = (0..m.face_count()).map(|f| (f / 64) as i32).collect();
    write_groups(&mut m, &g);
    let low = go_to_level(&m, 0).unwrap();
    assert_eq!(face_groups(&low), [0, 1, 2, 3, 4, 5]);
    assert!(low.shape_keys[1].positions.iter().zip(low.positions.iter()).all(|(k, p)| k.length() > p.length() * 1.05));
    let up = go_to_level(&low, 3).unwrap();
    assert_eq!(face_groups(&up), g);
    let most = up.shape_keys[1].positions.iter().zip(m.shape_keys[1].positions.iter()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!(most < 1e-5, "{most}");
    up.validate().unwrap();
}
#[test]
fn grain_over_a_part_leaves_its_edges_straight() {
    let m = add_levels(&prim(json!({"shape": "cube"})), 6, false).unwrap();
    let n = m.vert_count();
    let out = emboss(&m, None, &vec![1.0; n], &pressed("cast", 0.5), &Emboss { depth: 0.02, edges: 0.1, sharp: 0.6 });
    let moved = |on: bool| out.iter().zip(m.positions.iter()).filter(|(_, p)| (p.abs().to_array().iter().filter(|x| **x > 0.999).count() > 1) == on).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!(moved(true) == 0.0 && moved(false) > 0.004 && moved(false) < 0.021, "{} {}", moved(true), moved(false));
}
