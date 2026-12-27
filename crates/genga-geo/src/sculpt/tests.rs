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
    let (d, most) = stroke_with_detail(&m, None, b, &line, 0.05).unwrap();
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
    let (h, _) = stroke_with_detail(&m, None, hook, &[(vec3(0.0, 0.0, 1.0), 1.0), (vec3(0.0, 0.3, 2.5), 1.0)], 0.06).unwrap();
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
    let (k, _) = stroke_with_detail(&s, Some(1), Brush { radius: 0.3, ..b }, &[(vec3(0.0, 0.0, 1.0), 1.0)], 0.01).unwrap();
    k.validate().unwrap();
    assert!(k.vert_count() > s.vert_count());
    assert!(k.positions.iter().all(|p| p.z == 0.0) && k.shape_keys[1].positions.iter().any(|p| p.z > 1.1));
    assert!(stroke_with_detail(&m, None, b, &line, 0.0).is_err() && stroke_with_detail(&m, None, b, &line, 1e-5).is_err());
}
