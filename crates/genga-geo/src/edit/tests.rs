//! Element counts and measures are what Blender 5.3.1 gives for the same operation, unless a comment
//! says otherwise.

use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub(crate) fn prim(v: Value) -> Mesh {
    serde_json::from_value::<Primitive>(v).unwrap().build()
}
fn cube() -> Mesh {
    prim(json!({"shape": "cube"}))
}
fn grid(n: u32) -> Mesh {
    prim(json!({"shape": "grid", "x_subdivisions": n, "y_subdivisions": n}))
}
fn cylinder(n: u32) -> Mesh {
    prim(json!({"shape": "cylinder", "vertices": n}))
}
fn monkey() -> Mesh {
    prim(json!({"shape": "monkey"}))
}
/// The mesh with every kind of data on it, derived from position so mixing can be checked.
pub(crate) fn rich(m: &Mesh) -> Mesh {
    let mut m = m.clone();
    let (nv, ne, nf, nc) = (m.vert_count(), m.edge_count(), m.face_count(), m.corner_count());
    let at = |c: usize| m.positions[m.corner_verts[c] as usize];
    let c4 = |p: Vec3| [p.x, p.y, p.z, 1.0];
    m.uv_maps = vec![UvMap { name: "A".into(), data: (0..nc).map(|c| at(c).truncate()).collect() }, UvMap { name: "B".into(), data: (0..nc).map(|c| vec2(at(c).y, at(c).z)).collect() }];
    m.colors = vec![
        ColorAttribute { name: "P".into(), domain: Domain::Point, data: m.positions.iter().map(|p| c4(*p)).collect() },
        ColorAttribute { name: "C".into(), domain: Domain::Corner, data: (0..nc).map(|c| c4(at(c))).collect() },
    ];
    m.vertex_groups = vec!["Arm.L".into(), "Arm.R".into()];
    m.deform = Deform::from_rows(&(0..nv).map(|v| if v % 3 == 0 { vec![VertWeight { group: 0, weight: 0.5 }, VertWeight { group: 1, weight: 0.25 }] } else if v % 3 == 1 { vec![VertWeight { group: 1, weight: 1.0 }] } else { vec![] }).collect::<Vec<_>>());
    m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "Big".into(), positions: m.positions.iter().map(|p| *p * 2.0).collect() }];
    m.edge_sharp = (0..ne).map(|e| (e % 5 == 0) as u8).collect();
    m.edge_seam = (0..ne).map(|e| (e % 7 == 0) as u8).collect();
    m.edge_crease = (0..ne).map(|e| (e % 4) as f32 / 4.0).collect();
    m.edge_bevel_weight = (0..ne).map(|e| (e % 2) as f32).collect();
    m.face_smooth = (0..nf).map(|f| (f % 2) as u8).collect();
    m.face_material = (0..nf).map(|f| (f % 2) as u32).collect();
    m.materials = vec![None, None];
    m.corner_normals = corner_normals(&m).into();
    let a = |name: &str, domain, data| Attribute { name: name.into(), domain, data };
    m.attributes = vec![
        a("pf", Domain::Point, AttributeData::Vector(m.positions.clone())),
        a("ei", Domain::Edge, AttributeData::Int((0..ne as i32).collect())),
        a("fi", Domain::Face, AttributeData::Int((0..nf as i32).collect())),
        a("cf", Domain::Corner, AttributeData::Float((0..nc).map(|c| at(c).x).collect())),
    ];
    m
}
/// Valid, and nothing double, nothing repeated in a face, neighbours agree.
pub(crate) fn sound(what: &str, m: &Mesh) {
    m.validate().unwrap_or_else(|e| panic!("{what}: {e}"));
    let mut edges = HashSet::new();
    for [a, b] in m.edges.iter() {
        assert!(edges.insert((a.min(b), a.max(b))), "{what}: double edge {a} {b}");
    }
    let mut faces = HashSet::new();
    for f in m.faces() {
        let mut v = f.to_vec();
        v.sort_unstable();
        assert!(v.windows(2).all(|w| w[0] != w[1]), "{what}: face {f:?} visits a vertex twice");
        assert!(faces.insert(v), "{what}: double face {f:?}");
    }
    let t = Topo::new(m);
    let bad = (0..m.edge_count() as u32).filter(|e| t.edge_valence(*e) == 2 && !crate::select::is_manifold(&t, *e)).count();
    assert_eq!(bad, 0, "{what}: {bad} edges between faces wound against each other");
}
/// The parts of [`rich`] that follow from the position still do.
fn carried(what: &str, m: &Mesh) {
    assert!(m.uv_maps.len() == 2 && m.colors.len() == 2 && m.shape_keys.len() == 2 && m.attributes.len() == 4, "{what}: lost layers");
    for (v, p) in m.positions.iter().enumerate() {
        let c = m.colors[0].data[v];
        assert!((vec3(c[0], c[1], c[2]) - *p).abs().max_element() < 1e-4, "{what}: point colour of {v} is {c:?} at {p}");
        assert!((m.shape_keys[0].positions[v] - *p).length() < 1e-5, "{what}: basis of {v}");
        assert!((m.shape_keys[1].positions[v] - *p * 2.0).length() < 1e-3, "{what}: shape key of {v}: {} at {p}", m.shape_keys[1].positions[v]);
    }
    for c in 0..m.corner_count() {
        let p = m.positions[m.corner_verts[c] as usize];
        let q = m.colors[1].data[c];
        assert!((vec3(q[0], q[1], q[2]) - p).abs().max_element() < 1e-4, "{what}: corner colour {q:?} at {p}");
        assert!((m.uv_maps[0].data[c] - p.truncate()).length() < 1e-4, "{what}: uv {} at {p}", m.uv_maps[0].data[c]);
        assert!((m.corner_normals[c].length() - 1.0).abs() < 1e-3, "{what}: normal {}", m.corner_normals[c]);
    }
}
pub(crate) fn volume(m: &Mesh) -> f32 {
    let (t, _) = m.triangulate();
    t.iter().map(|t| { let [a, b, c] = t.map(|c| m.positions[m.corner_verts[c as usize] as usize].as_dvec3()); a.dot(b.cross(c)) }).sum::<f64>() as f32 / 6.0
}
fn area(m: &Mesh) -> f32 {
    (0..m.face_count()).map(|f| m.face_normal_raw(f).length() * 0.5).sum()
}
fn sides(m: &Mesh) -> BTreeMap<usize, usize> {
    m.faces().fold(BTreeMap::new(), |mut s, f| { *s.entry(f.len()).or_default() += 1; s })
}
fn counts(m: &Mesh) -> [usize; 3] {
    [m.vert_count(), m.edge_count(), m.face_count()]
}
#[track_caller]
fn expect(what: &str, m: &Mesh, v: usize, e: usize, f: usize) {
    sound(what, m);
    assert_eq!(counts(m), [v, e, f], "{what}: vertices, edges, faces; sides {:?}", sides(m));
}
#[track_caller]
fn close(what: &str, a: f32, b: f32) {
    assert!((a - b).abs() < 2e-3 * b.abs().max(1.0), "{what}: {a}, wanted {b}");
}
fn placed(mut m: Mesh, f: impl Fn(Vec3) -> Vec3) -> Mesh {
    let p = m.positions.iter().map(|p| f(*p)).collect();
    set_positions(&mut m, p);
    m
}
fn all(m: &Mesh) -> Vec<u32> {
    (0..m.face_count() as u32).collect()
}
fn edge(m: &Mesh, a: u32, b: u32) -> u32 {
    Topo::new(m).find_edge(a, b).unwrap_or_else(|| panic!("no edge {a} {b}"))
}
/// Vertex number by position.
fn at(m: &Mesh, x: f32, y: f32, z: f32) -> u32 {
    (0..m.vert_count()).min_by(|a, b| m.positions[*a].distance(vec3(x, y, z)).total_cmp(&m.positions[*b].distance(vec3(x, y, z)))).unwrap() as u32
}
const UP: Vec3 = Vec3::Z;

#[test]
fn extrude_like_blender() {
    let (c, g, p) = (cube(), grid(4), prim(json!({"shape": "plane"})));
    let up = Extrude::new(Pull::Offset(UP));
    let faces = |m: &Mesh, f: &[u32], o: &Extrude| extrude_region(&rich(m), f, &[], &[], o).unwrap().mesh;
    for (what, m, f, n, vol) in [
        ("top", &c, vec![5], [12, 20, 10], 12.0),
        ("top and front", &c, vec![5, 2], [14, 24, 12], 12.0),
        ("plane", &p, vec![0], [8, 12, 6], 4.0),
        ("inner face", &g, vec![5], [29, 48, 20], 0.25),
        ("corner face", &g, vec![0], [29, 48, 20], 0.25),
        ("row", &g, vec![0, 1, 2, 3], [35, 60, 26], 1.0),
        ("whole grid", &g, all(&g), [50, 96, 48], 4.0),
        ("whole cube", &c, all(&c), [16, 24, 12], 0.0),
        ("all but the bottom", &c, vec![0, 1, 2, 3, 5], [12, 20, 10], 12.0),
        ("sides", &c, vec![0, 1, 2, 3], [16, 28, 14], 0.0),
    ] {
        let r = faces(m, &f, &up);
        r.validate().unwrap();
        if what != "whole cube" && what != "sides" {
            sound(what, &r);
        }
        assert_eq!(counts(&r), n, "{what}");
        if vol > 0.0 && m.face_count() == 6 || what == "plane" || what == "whole grid" {
            close(what, volume(&r), vol);
        }
    }
    let r = extrude_faces(&rich(&c), &[5, 3], &Extrude::new(Pull::Normal(1.0)));
    expect("single faces", &r.mesh, 16, 28, 14);
    close("single faces", volume(&r.mesh), 16.0);
    let r = extrude_region(&rich(&c), &[5, 3], &[], &[], &Extrude::new(Pull::Even(1.0))).unwrap();
    close("even", volume(&r.mesh), 18.0);
    let top = r.mesh.positions[at(&r.mesh, 1.0, 2.0, 2.0) as usize];
    assert!((top - vec3(1.0, 2.0, 2.0)).length() < 1e-5, "{top}");
    let v = extrude_region(&c, &[], &[], &[0], &up).unwrap();
    expect("one vertex", &v.mesh, 9, 13, 6);
    assert_eq!(v.verts, [8]);
    let e = extrude_region(&c, &[], &[edge(&c, 6, 7)], &[], &up).unwrap();
    expect("one edge", &e.mesh, 10, 15, 7);
    assert_eq!(e.edges.len(), 1);
    // steps and taper
    let r = extrude_region(&rich(&c), &[5], &[], &[], &Extrude { pull: Pull::Offset(UP * 3.0), steps: 3, scale: 0.5 }).unwrap();
    expect("three steps", &r.mesh, 20, 36, 18);
    let b = Aabb::from_points(r.mesh.face_verts(r.faces[0] as usize).iter().map(|v| &r.mesh.positions[*v as usize]));
    assert!((b.size() - vec3(0.25, 0.25, 0.0)).length() < 1e-5 && (b.max.z - 4.0).abs() < 1e-5, "{b:?}");
    // walls continue the texture, the moved face keeps its own
    let r = extrude_region(&rich(&c), &[5], &[], &[], &up).unwrap();
    let f = r.faces[0] as usize;
    assert!(r.mesh.face_range(f).all(|k| (r.mesh.uv_maps[0].data[k] - r.mesh.positions[r.mesh.corner_verts[k] as usize].truncate()).length() < 1e-6));
}
#[test]
fn inset_like_blender() {
    let (c, g) = (cube(), grid(4));
    let o = |thickness, depth| Inset { thickness, depth, boundary: true, even: true };
    let r = inset_region(&rich(&c), &[5], &o(0.2, 0.0));
    carried("inset", &r.mesh);
    for (what, m, f, t, d, n, vol, ar) in [
        ("top", &c, vec![5], 0.2, 0.3, [12, 20, 10], 8.976, 25.156),
        ("top and front", &c, vec![5, 2], 0.2, 0.1, [14, 24, 12], 8.7027, 24.6291),
        ("three", &c, vec![5, 2, 1], 0.1, 0.0, [14, 24, 12], 8.0, 24.0),
        ("four of a grid", &g, vec![5, 6, 9, 10], 0.1, 0.0, [33, 56, 24], 0.0, 4.0),
        ("corner of a grid", &g, vec![0], 0.1, 0.0, [29, 48, 20], 0.0, 4.0),
    ] {
        let r = inset_region(&rich(m), &f, &o(t, d)).mesh;
        expect(what, &r, n[0], n[1], n[2]);
        close(what, area(&r), ar);
        if m.face_count() == 6 {
            close(what, volume(&r), vol);
        }
    }
    expect("without the border", &inset_region(&rich(&g), &[0], &Inset { boundary: false, ..o(0.1, 0.0) }).mesh, 28, 45, 18);
    let r = inset_faces(&rich(&c), &[5, 2], &o(0.2, 0.3)).mesh;
    expect("single", &r, 16, 28, 14);
    close("single", volume(&r), 9.952);
    assert_eq!(counts(&inset_region(&c, &all(&c), &o(0.2, 0.0)).mesh), [8, 12, 6]);
    // too thick is held back and says so
    let r = inset_region(&rich(&c), &[5], &o(5.0, 0.0));
    sound("thick", &r.mesh);
    assert!(r.note.is_some());
    expect("poke", &poke(&rich(&c), &[5], 0.0).mesh, 9, 16, 9);
}
#[test]
fn subdivide_like_blender() {
    let (c, ico, cyl) = (cube(), prim(json!({"shape": "ico_sphere"})), cylinder(8));
    let every = |m: &Mesh| (0..m.edge_count() as u32).collect::<Vec<_>>();
    let o = |cuts, smooth| Subdivide { cuts, smooth, ..Subdivide::default() };
    let r = subdivide(&rich(&c), &every(&c), &o(1, 0.0)).mesh;
    expect("once", &r, 26, 48, 24);
    carried("subdivide", &r);
    for (cuts, smooth, n, vol) in [(1, 1.0, [26, 48, 24], 16.6814), (1, 0.5, [26, 48, 24], 11.7723), (2, 1.0, [56, 108, 54], 19.2342), (3, 0.0, [98, 192, 96], 8.0)] {
        let r = subdivide(&rich(&c), &every(&c), &o(cuts, smooth)).mesh;
        expect(&format!("{cuts} cuts, smooth {smooth}"), &r, n[0], n[1], n[2]);
        // the quads are not flat, so the volume depends on how they are cut in two
        assert!((volume(&r) / vol - 1.0).abs() < 0.03, "{cuts} cuts, smooth {smooth}: {} for {vol}", volume(&r));
    }
    let r = subdivide(&c, &every(&c), &o(1, 1.0)).mesh;
    close("edge middle", r.positions[at(&r, 1.2, 1.2, 0.0) as usize].x, 1.2247);
    close("face middle", r.positions[at(&r, 1.8, 0.0, 0.0) as usize].x, 1.7321);
    let top: Vec<u32> = c.corner_edges[c.face_range(5)].to_vec();
    let e = |a, b| edge(&c, a, b);
    for (what, edges, cuts, n, s) in [
        ("top", top.clone(), 1, [13, 20, 9], vec![(4, 5), (5, 4)]),
        ("one edge", vec![e(4, 5)], 1, [9, 13, 6], vec![(4, 4), (5, 2)]),
        ("two opposite", vec![e(4, 5), e(6, 7)], 1, [10, 15, 7], vec![(4, 5), (5, 2)]),
        ("two adjacent", vec![e(4, 5), e(5, 7)], 1, [10, 15, 7], vec![(3, 1), (4, 3), (5, 3)]),
        ("three", vec![e(4, 5), e(5, 7), e(6, 7)], 1, [11, 18, 9], vec![(3, 3), (4, 3), (5, 3)]),
    ] {
        let r = subdivide(&rich(&c), &edges, &o(cuts, 0.0)).mesh;
        expect(what, &r, n[0], n[1], n[2]);
        assert_eq!(sides(&r).into_iter().collect::<Vec<_>>(), s, "{what}");
        carried(what, &r);
        close(what, volume(&r), 8.0);
    }
    expect("ico", &subdivide(&rich(&ico), &every(&ico), &o(1, 0.0)).mesh, 162, 480, 320);
    expect("ico 3", &subdivide(&rich(&ico), &every(&ico), &o(3, 0.0)).mesh, 642, 1920, 1280);
    // Blender has 4.047
    close("smooth ico", volume(&subdivide(&ico, &every(&ico), &o(1, 1.0)).mesh), 4.047);
    // Blender leaves the caps as 16-gons
    expect("cylinder, n-gons kept", &subdivide(&rich(&cyl), &every(&cyl), &Subdivide { ngons: false, ..o(1, 0.0) }).mesh, 48, 80, 34);
    let r = subdivide(&rich(&cyl), &every(&cyl), &o(1, 0.0)).mesh;
    sound("cylinder", &r);
    assert!(sides(&r).keys().all(|k| *k == 4), "{:?}", sides(&r));
}
#[test]
fn loop_cuts() {
    let c = rich(&cube());
    let r = loop_cut(&c, edge(&c, 0, 4), 1, 0.5, 0.0).unwrap();
    expect("one", &r.mesh, 12, 20, 10);
    carried("loop cut", &r.mesh);
    assert_eq!(r.edges.len(), 4);
    let r = loop_cut(&c, edge(&c, 0, 4), 3, 0.5, 0.0).unwrap();
    expect("three", &r.mesh, 20, 36, 18);
    let r = loop_cut(&c, edge(&c, 0, 4), 1, 0.9, 0.0).unwrap().mesh;
    let z: Vec<f32> = r.positions.iter().map(|p| p.z).filter(|z| z.abs() < 0.99).collect();
    assert!(z.len() == 4 && z.iter().all(|x| (x - z[0]).abs() < 1e-5), "{z:?}");
    let g = rich(&grid(4));
    expect("grid", &loop_cut(&g, edge(&g, 6, 7), 1, 0.5, 0.0).unwrap().mesh, 30, 49, 20);
    let t = rich(&prim(json!({"shape": "torus", "major_segments": 12, "minor_segments": 8})));
    expect("torus", &loop_cut(&t, edge(&t, 0, 8), 2, 0.5, 0.0).unwrap().mesh, 96 + 16, 192 + 32, 96 + 16);
    let i = prim(json!({"shape": "ico_sphere"}));
    assert!(loop_cut(&i, 0, 1, 0.5, 0.0).is_err());
}
#[test]
fn sliding() {
    // a 4 x 4 sheet from -1 to 1: the middle line, half a cell to the right; textures stay in place
    let g = rich(&grid(4));
    let line = Topo::new(&g).edge_loop(edge(&g, at(&g, 0.0, 0.0, 0.0), at(&g, 0.0, 0.5, 0.0))).0;
    let stays = |what: &str, m: &Mesh| {
        sound(what, m);
        for c in 0..m.corner_count() {
            let p = m.positions[m.corner_verts[c] as usize];
            assert!(m.uv_maps[0].data[c].distance(p.truncate()) < 1e-5 && (m.colors[1].data[c][0] - p.x).abs() < 1e-5, "{what}: {} at {p}", m.uv_maps[0].data[c]);
        }
    };
    for (way, towards, x) in [(Way::Part(0.5), Vec3::X, 0.25), (Way::Part(-0.5), Vec3::X, -0.25), (Way::Part(0.5), -Vec3::X, -0.25), (Way::Distance(0.1), Vec3::X, 0.1), (Way::Distance(9.0), Vec3::X, 0.5)] {
        let (e, moved) = slide_edges(&g, &line, way, Some(towards)).unwrap();
        stays("slide line", &e.mesh);
        assert!(moved.distance(vec3(x, 0.0, 0.0)) < 1e-6 && e.note.is_some() == (x == 0.5), "{way:?} {moved}");
        assert_eq!(e.mesh.positions.iter().filter(|p| (p.x - x).abs() < 1e-6).count(), if x == 0.5 { 10 } else { 5 });
    }
    // a bend inside one face goes across that face, the ends along its sides
    let v = [at(&g, -0.5, -0.5, 0.0), at(&g, 0.0, -0.5, 0.0), at(&g, 0.0, 0.0, 0.0)];
    let bend = [edge(&g, v[0], v[1]), edge(&g, v[1], v[2])];
    let (e, _) = slide_edges(&g, &bend, Way::Part(0.5), Some(vec3(-1.0, 1.0, 0.0))).unwrap();
    stays("slide bend", &e.mesh);
    assert_eq!(v.map(|v| e.mesh.positions[v as usize]), [vec3(-0.5, -0.25, 0.0), vec3(-0.25, -0.25, 0.0), vec3(-0.25, 0.0, 0.0)]);
    // the other side of the bend has two edges at the corner
    let (e, _) = slide_edges(&g, &bend, Way::Part(0.5), Some(vec3(1.0, -1.0, 0.0))).unwrap();
    stays("slide bend out", &e.mesh);
    assert_eq!(e.mesh.positions[v[1] as usize], vec3(0.125, -0.625, 0.0));
    // a border has one side
    let border = Topo::new(&g).edge_loop(edge(&g, at(&g, 1.0, 0.0, 0.0), at(&g, 1.0, 0.5, 0.0))).0;
    assert!(slide_edges(&g, &border, Way::Part(0.5), Some(Vec3::X)).is_err());
    stays("slide border", &slide_edges(&g, &border, Way::Part(0.5), Some(-Vec3::X)).unwrap().0.mesh);
    // around a cylinder, two loops at once, both upwards
    let c = cylinder(16);
    let c = loop_cut(&c, edge(&c, at(&c, 0.0, 1.0, -1.0), at(&c, 0.0, 1.0, 1.0)), 2, 0.0, 0.0).unwrap();
    for way in [0.5, -0.5] {
        let (e, moved) = slide_edges(&c.mesh, &c.edges, Way::Part(way), Some(UP)).unwrap();
        sound("slide loops", &e.mesh);
        close("volume", volume(&e.mesh), volume(&c.mesh));
        assert!((moved.z - way / 1.5).abs() < 1e-5, "{moved}");
    }
    // one end of the next loop further away. Blender keeps 0.35 to it, measured at another vertex
    let far = placed(grid(4), |p| if p.x == 0.5 && p.y == -1.0 { vec3(0.9, -1.0, 0.0) } else { p });
    let (plain, _) = slide_edges(&far, &line, Way::Part(0.5), Some(Vec3::X)).unwrap();
    let (even, _) = slide_edges(&far, &line, Way::Even(0.5), Some(Vec3::X)).unwrap();
    let gap = |m: &Mesh| -> Vec<f32> { (0..5).map(|i| m.positions[i * 5 + 3].x - m.positions[i * 5 + 2].x).collect() };
    assert_eq!(gap(&plain.mesh), [0.45, 0.25, 0.25, 0.25, 0.25]);
    assert!(gap(&even.mesh).iter().all(|g| (g - 0.25).abs() < 1e-6), "{:?}", gap(&even.mesh));
    // crossing lines are unclear
    assert!(slide_edges(&g, &(0..g.edge_count() as u32).collect::<Vec<_>>(), Way::Part(0.5), None).unwrap_err().to_string().contains("loop"));
    let (e, _) = slide_verts(&g, &v[1..2], Way::Part(0.5), vec3(1.0, 0.1, 0.0)).unwrap();
    stays("slide vertex", &e.mesh);
    assert_eq!(e.mesh.positions[v[1] as usize], vec3(0.25, -0.5, 0.0));
}

#[test]
fn fattening_like_blender() {
    let run = |m: &Mesh, on: &dyn Fn(usize) -> bool, d: f32, even: bool| {
        let w: Vec<f32> = (0..m.vert_count()).map(|v| on(v) as u8 as f32).collect();
        let p = shrink_fatten(m, &m.positions, &w, d, even);
        let mut o = m.clone();
        set_positions(&mut o, p);
        o
    };
    // the last one is exact: all ten faces out by 0.1. Blender overshoots a little, 7.6824
    for (even, cube_v, monkey_v, monkey_a, cyl) in [(false, 17.1207, 3.6941, 19.7797, 6.9834), (true, 27.0, 3.7181, 19.9615, 7.6424)] {
        close("cube", volume(&run(&cube(), &|_| true, 0.5, even)), cube_v);
        close("cube top", volume(&run(&cube(), &|v| v > 3, 0.5, even)), 10.0);
        let m = run(&monkey(), &|_| true, 0.1, even);
        assert!((volume(&m) - monkey_v).abs() < 0.03 && (area(&m) - monkey_a).abs() < 0.15, "monkey, even {even}: {} {}", volume(&m), area(&m));
        close("cylinder", volume(&run(&cylinder(8), &|_| true, 0.1, even)), cyl);
    }
}

#[test]
fn ripping() {
    let g = rich(&grid(4));
    let v = |x: f32, y: f32| at(&g, x, y, 0.0);
    // a line inside the sheet: its three vertices double, the hole reaches to the next ones
    let line = [edge(&g, v(0.0, -0.5), v(0.0, 0.0)), edge(&g, v(0.0, 0.0), v(0.0, 0.5))];
    for side in [1.0, -1.0] {
        let e = rip(&g, &line, &[], Vec3::X * side).unwrap();
        expect("rip line", &e.mesh, 28, 44, 16);
        carried("rip line", &e.mesh);
        assert_eq!((e.verts.len(), e.edges.len()), (3, 2));
        // only faces on that side hold the moved vertices
        for f in 0..e.mesh.face_count() {
            if e.mesh.face_verts(f).iter().any(|v| e.verts.contains(v)) {
                assert!(e.mesh.face_center(f).x * side > 0.0);
            }
        }
        assert_eq!(boundary_loops(&Topo::new(&e.mesh)).len(), 2);
        let mut p = e.mesh.positions.to_vec();
        e.verts.iter().for_each(|v| p[*v as usize].x += side * 0.2);
        let mut m = e.mesh.clone();
        set_positions(&mut m, p);
        close("hole", area(&g) - area(&m), 0.3);
    }
    // from border to border the sheet is in two pieces
    let whole = Topo::new(&g).edge_loop(line[0]).0;
    let e = rip(&g, &whole, &[], Vec3::X).unwrap();
    expect("rip across", &e.mesh, 30, 44, 16);
    assert_eq!(loose_parts(&e.mesh).len(), 2);
    // a closed loop around a ball
    let ball = prim(json!({"shape": "uv_sphere", "segments": 16, "rings": 8}));
    let belt = Topo::new(&ball).edge_loop(edge(&ball, at(&ball, 1.0, 0.0, 0.0), at(&ball, 0.92, 0.38, 0.0))).0;
    let e = rip(&ball, &belt, &[], UP).unwrap();
    assert_eq!((belt.len(), e.verts.len(), loose_parts(&e.mesh).len()), (16, 16, 2));
    // one vertex: inside, on the border, on a corner of a cube
    let e = rip(&g, &[], &[v(0.0, 0.0)], Vec3::X).unwrap();
    expect("rip vertex", &e.mesh, 26, 42, 16);
    assert!(e.verts.len() == 1 && (0..16).filter(|f| e.mesh.face_verts(*f).contains(&e.verts[0])).all(|f| e.mesh.face_center(f).x > 0.0));
    let e = rip(&g, &[], &[v(0.0, 1.0)], Vec3::X).unwrap();
    expect("rip border vertex", &e.mesh, 26, 41, 16);
    expect("rip corner", &rip(&cube(), &[], &[0], Vec3::X).unwrap().mesh, 9, 14, 6);
    // nothing to rip
    for (e, v) in [(vec![edge(&g, 0, 1)], vec![]), (vec![], vec![0]), ((0..40).collect(), vec![]), (vec![], vec![])] {
        assert!(rip(&g, &e, &v, Vec3::X).is_err(), "{e:?} {v:?}");
    }
}

#[test]
fn delete_like_blender() {
    let (c, g) = (rich(&cube()), rich(&grid(4)));
    let d = |m: &Mesh, what, items: &[u32]| delete(m, what, items).mesh;
    let t = Topo::new(&c);
    let parts = |f: &[u32], k: Domain| indices(&crate::select::convert(&t, &mask(6, f), Domain::Face, k));
    let e = edge(&c, 0, 1);
    expect("vertex", &d(&c, Delete::Verts, &[0]), 7, 9, 3);
    expect("edge as vertices", &d(&c, Delete::Verts, &[0, 1]), 6, 7, 2);
    expect("edge", &d(&c, Delete::Edges, &[e]), 8, 11, 4);
    expect("faces as vertices", &d(&c, Delete::Verts, &parts(&[5, 2], Domain::Point)), 2, 1, 0);
    expect("faces as edges", &d(&c, Delete::Edges, &parts(&[5, 2], Domain::Edge)), 6, 5, 0);
    expect("faces", &d(&c, Delete::Faces, &[5, 2]), 8, 11, 4);
    expect("only faces", &d(&c, Delete::OnlyFaces, &[5, 2]), 8, 12, 4);
    let tg = Topo::new(&g);
    let inner = indices(&crate::select::convert(&tg, &mask(16, &[5, 6]), Domain::Face, Domain::Edge));
    expect("grid edges", &d(&g, Delete::Edges, &inner), 25, 33, 8);
    expect("grid faces", &d(&g, Delete::Faces, &[5, 6]), 25, 39, 14);
    expect("grid only faces", &d(&g, Delete::OnlyFaces, &[5, 6]), 25, 40, 14);
    carried("delete", &d(&g, Delete::Faces, &[5, 6]));
    assert_eq!(counts(&d(&c, Delete::Faces, &all(&c))), [0, 0, 0]);
}
#[test]
fn dissolve_like_blender() {
    let (c, g, cyl) = (rich(&cube()), rich(&grid(4)), rich(&cylinder(8)));
    let r = dissolve_faces(&g, &[5, 6, 9, 10], false).mesh;
    expect("four", &r, 24, 36, 13);
    assert_eq!(sides(&r)[&8], 1);
    expect("all", &dissolve_faces(&g, &all(&g), false).mesh, 16, 16, 1);
    expect("all with vertices", &dissolve_faces(&g, &all(&g), true).mesh, 4, 4, 1);
    let e = |a, b| edge(&g, a, b);
    expect("two edges", &dissolve_edges(&g, &[e(6, 7), e(7, 8)], true).mesh, 24, 37, 14);
    let row = Topo::new(&g).edge_loop(e(6, 7)).0;
    expect("loop", &dissolve_edges(&g, &row, true).mesh, 20, 31, 12);
    expect("cube edge", &dissolve_edges(&c, &[edge(&c, 0, 1)], true).mesh, 6, 9, 5);
    expect("inner vertex", &dissolve_verts(&g, &[6]).mesh, 24, 36, 13);
    expect("border vertex", &dissolve_verts(&g, &[1]).mesh, 24, 38, 15);
    expect("cube corner", &dissolve_verts(&c, &[0]).mesh, 7, 9, 4);
    // a ring of faces would need a hole in a polygon: Blender refuses, this makes two pieces
    let border: Vec<u32> = (0..16).filter(|f| ![5, 6, 9, 10].contains(f)).collect();
    sound("ring", &dissolve_faces(&g, &border, false).mesh);
    // plain meshes: marks and materials would hold edges back
    let deg = f32::to_radians;
    let plain = |m: &Mesh| Mesh { uv_maps: vec![], ..m.clone() };
    expect("limited grid", &dissolve_limited(&grid(4), &all(&g), deg(5.0)).mesh, 4, 4, 1);
    // the eight sides pair up; Blender gets three pairs and leaves two alone: 10/15/7
    expect("limited cylinder", &dissolve_limited(&plain(&cylinder(8)), &all(&cyl), deg(50.0)).mesh, 8, 12, 6);
    let s = prim(json!({"shape": "uv_sphere", "segments": 16, "rings": 8}));
    let r = dissolve_limited(&s, &all(&s), deg(30.0)).mesh;
    sound("limited sphere", &r);
    assert!((40..=56).contains(&r.vert_count()), "{:?}, Blender has 47/72/27", counts(&r));
    let m = monkey();
    let r = dissolve_limited(&m, &all(&m), deg(5.0)).mesh;
    sound("limited monkey", &r);
    assert!((2900..=3350).contains(&r.face_count()), "{:?}, Blender has 3305/6410/3125", counts(&r));
}
#[test]
fn merge_like_blender() {
    let (c, g) = (rich(&cube()), rich(&grid(4)));
    let r = merge_to(&c, &[0, 1], None).mesh;
    expect("two", &r, 7, 11, 6);
    assert!((r.positions[0] - vec3(0.0, -1.0, -1.0)).length() < 1e-6);
    let near = placed(cube(), |p| vec3(p.x, p.y, p.z * 0.01));
    let r = merge_by_distance(&near, &[true; 8], 0.1, false).mesh;
    expect("flat box", &r, 4, 4, 1);
    let r = merge_by_distance(&g, &[true; 25], 0.51, false).mesh;
    r.validate().unwrap();
    // chains of close vertices are cut up differently: Blender ends with 8
    assert!((8..=13).contains(&r.vert_count()), "{}", r.vert_count());
    expect("top to a point", &merge_to(&c, &[4, 5, 6, 7], None).mesh, 5, 8, 5);
    expect("two edges", &collapse(&c, &[edge(&c, 4, 5), edge(&c, 6, 7)]).mesh, 6, 9, 5);
    expect("a face", &collapse(&g, &g.corner_edges[g.face_range(5)].to_vec()).mesh, 22, 36, 15);
    // a whole closed mesh leaves one vertex, not nothing
    let every: Vec<u32> = (0..8).collect();
    let yes = [true; 8];
    for (r, at) in [(merge_to(&c, &every, None), Vec3::ZERO), (merge_to(&c, &every, Some(UP)), UP), (collapse(&c, &(0..12).collect::<Vec<_>>()), Vec3::ZERO), (merge_by_distance(&c, &yes, 9.0, true), Vec3::ZERO)] {
        assert_eq!((counts(&r.mesh), r.mesh.positions[0], &r.verts[..]), ([1, 0, 0], at, &[0][..]));
        r.mesh.validate().unwrap();
        assert!(r.mesh.shape_keys.len() == 2 && r.mesh.colors.len() == 2);
    }
    let r = merge_to(&c, &[4, 7], None).mesh;
    expect("diagonal", &r, 7, 10, 5);
}
#[test]
fn triangles_and_quads() {
    let c = rich(&cube());
    expect("cube", &triangulate(&c, &all(&c), QuadCut::Best).mesh, 8, 18, 12);
    carried("triangulate", &triangulate(&c, &all(&c), QuadCut::Best).mesh);
    let cyl = rich(&cylinder(8));
    let r = triangulate(&cyl, &all(&cyl), QuadCut::Best).mesh;
    expect("cylinder", &r, 16, 42, 28);
    close("cylinder", volume(&r), volume(&cyl));
    let back = tris_to_quads(&triangulate(&cube(), &all(&c), QuadCut::Best).mesh, &(0..12).collect::<Vec<_>>(), 0.7, 0.7).mesh;
    expect("back", &back, 8, 12, 6);
    let i = prim(json!({"shape": "ico_sphere"}));
    let r = tris_to_quads(&i, &all(&i), 0.7, 0.7).mesh;
    sound("ico quads", &r);
    // Blender: 60 faces; a perfect matching has 40
    assert!(r.face_count() <= 60, "{:?}", counts(&r));
    // a star with dents, and one with a slit
    for (n, inner) in [(5, 0.3), (40, 0.5)] {
        let p: Vec<Vec3> = (0..n * 2).map(|i| { let a = i as f32 * std::f32::consts::PI / n as f32; vec3(a.cos(), a.sin(), 0.0) * if i % 2 == 0 { 1.0 } else { inner } }).collect();
        let m = Mesh::from_polygons(p, &[(0..n * 2).collect::<Vec<u32>>()], &[]).unwrap();
        let r = triangulate(&m, &[0], QuadCut::Best).mesh;
        sound("star", &r);
        close("star", area(&r), area(&m));
        assert!((0..r.face_count()).all(|f| r.face_normal_raw(f).z > 0.0));
    }
}
#[test]
fn bisect_like_blender() {
    let (c, m) = (rich(&cube()), monkey());
    let t = rich(&prim(json!({"shape": "torus", "major_segments": 12, "minor_segments": 8})));
    let cut = |m: &Mesh, p: Vec3, n: Vec3, clear, fill| bisect(m, &vec![true; m.face_count()], p, n, clear, fill).unwrap();
    let r = cut(&c, Vec3::ZERO, Vec3::Z, Clear::Nothing, false);
    expect("middle", &r.mesh, 12, 20, 10);
    carried("bisect", &r.mesh);
    assert_eq!(r.edges.len(), 4);
    let half = vec3(0.0, 0.0, 0.5);
    let r = cut(&c, half, Vec3::Z, Clear::Above, true);
    expect("lid", &r.mesh, 8, 12, 6);
    close("lid", volume(&r.mesh), 6.0);
    expect("below gone", &cut(&c, half, Vec3::Z, Clear::Below, false).mesh, 8, 12, 5);
    let r = cut(&c, Vec3::ZERO, Vec3::ONE, Clear::Nothing, false).mesh;
    expect("diagonal", &r, 14, 24, 12);
    assert_eq!(sides(&r).into_iter().collect::<Vec<_>>(), [(3, 6), (5, 6)]);
    let r = cut(&t, vec3(0.0, 0.01, 0.0), Vec3::Y, Clear::Above, true).mesh;
    expect("torus", &r, 72, 136, 66);
    close("torus", volume(&r), 0.5339);
    expect("monkey", &cut(&m, vec3(0.0, 0.011, 0.013), vec3(0.3, 1.0, 0.2), Clear::Nothing, false).mesh, 4322, 8885, 4583);
    let r = cut(&c, half, Vec3::Z, Clear::Nothing, true);
    expect("two halves", &r.mesh, 16, 24, 12);
    close("two halves", volume(&r.mesh), 8.0);
    // a pipe: the cut is a ring
    let pipe = prim(json!({"shape": "torus", "major_segments": 24, "minor_segments": 12}));
    let r = cut(&pipe, vec3(0.0, 0.0, 0.01), Vec3::Z, Clear::Above, true).mesh;
    sound("ring", &r);
    assert!(info(&r, &Affine3A::IDENTITY).closed);
    // through existing vertices
    let r = cut(&c, Vec3::ZERO, vec3(1.0, 1.0, 0.0), Clear::Above, true).mesh;
    expect("wedge", &r, 6, 9, 5);
    close("wedge", volume(&r), 4.0);
    assert!(bisect(&c, &[true; 6], Vec3::ZERO, Vec3::ZERO, Clear::Nothing, false).is_err());
}
#[test]
fn symmetrize_like_blender() {
    let c = rich(&cube());
    let r = symmetrize(&c, 0, false, 1e-4).unwrap().mesh;
    expect("cube", &r, 12, 20, 10);
    assert_eq!(r.vertex_groups, ["Arm.L", "Arm.R"]);
    // the right half has the left half's weights with sides swapped
    let (l, o) = (at(&r, -1.0, -1.0, -1.0), at(&r, 1.0, -1.0, -1.0));
    assert_eq!((r.deform.weight(l as usize, 0), r.deform.weight(l as usize, 1)), (r.deform.weight(o as usize, 1), r.deform.weight(o as usize, 0)));
    let m = monkey();
    let r = symmetrize(&m, 0, false, 1e-4).unwrap().mesh;
    expect("monkey", &r, 4188, 8616, 4448);
    expect("grid", &symmetrize(&grid(4), 0, true, 1e-4).unwrap().mesh, 25, 40, 16);
}
#[test]
fn spin_like_blender() {
    let g = grid(4);
    let row: Vec<u32> = (0..4).map(|i| edge(&g, i, i + 1)).collect();
    use std::f32::consts::PI;
    let p = prim(json!({"shape": "plane"}));
    let line = Mesh::from_polygons::<[u32; 3]>(vec![vec3(1.0, 0.0, 0.0), vec3(1.0, 0.0, 1.0), vec3(0.0, 0.0, 1.5)], &[], &[[0, 1], [1, 2]]).unwrap();
    let r = spin(&rich(&g), &[], &row[..1], &[], vec3(0.0, -2.0, 0.0), Vec3::X, PI, 6).unwrap().mesh;
    expect("edge", &r, 37, 58, 22);
    let r = spin(&p, &[0], &[], &[], vec3(3.0, 0.0, 0.0), Vec3::Y, PI / 2.0, 8).unwrap().mesh;
    expect("plane", &r, 36, 68, 34);
    assert!(volume(&r) > 0.0 && info(&r, &Affine3A::IDENTITY).closed);
    let r = spin(&p, &[0], &[], &[], vec3(3.0, 0.0, 0.0), Vec3::Y, 2.0 * PI, 8).unwrap().mesh;
    expect("full turn", &r, 32, 64, 32);
    assert!(volume(&r) > 0.0);
    let r = spin_copies(&p, &[0], &[], &[], vec3(3.0, 0.0, 0.0), Vec3::Y, PI / 2.0, 8).unwrap().mesh;
    expect("copies", &r, 36, 36, 9);
    // a profile that ends on the axis closes there
    let r = spin(&line, &[], &[0, 1], &[], Vec3::ZERO, Vec3::Z, 2.0 * PI, 16).unwrap().mesh;
    expect("lathe", &r, 33, 64, 32);
    assert!((0..32).all(|f| r.face_normal_raw(f).dot(r.face_center(f)) > 0.0));
    assert!(spin(&p, &[0], &[], &[], Vec3::ZERO, Vec3::ZERO, 1.0, 4).is_err());
}
fn rings(a: u32, b: u32) -> (Mesh, Vec<u32>) {
    let ring = |n: u32, z: f32| (0..n).map(move |i| { let t = i as f32 / n as f32 * std::f32::consts::TAU; vec3(t.cos(), t.sin(), z) });
    let edges: Vec<[u32; 2]> = (0..a).map(|i| [i, (i + 1) % a]).chain((0..b).map(|i| [a + i, a + (i + 1) % b])).collect();
    (Mesh::from_polygons::<[u32; 3]>(ring(a, 0.0).chain(ring(b, 2.0)).collect(), &[], &edges).unwrap(), (0..a + b).collect())
}
#[test]
fn bridges() {
    let two = delete(&concat(&cube(), &placed(cube(), |p| p + UP * 4.0)), Delete::Faces, &[5, 10]).mesh;
    let border: Vec<u32> = { let t = Topo::new(&two); (0..two.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).collect() };
    let r = bridge(&rich(&two), &[], &border, &Bridge { smooth: 0.0, ..Bridge::default() }).unwrap();
    expect("boxes", &r.mesh, 16, 28, 14);
    close("boxes", volume(&r.mesh), 24.0);
    // straight from faces, which are replaced
    let two = concat(&cube(), &placed(cube(), |p| p + UP * 4.0));
    let r = bridge(&rich(&two), &[5, 10], &[], &Bridge { segments: 4, ..Bridge::default() }).unwrap();
    expect("from faces", &r.mesh, 28, 52, 26);
    close("from faces", volume(&r.mesh), 24.0);
    assert!(info(&r.mesh, &Affine3A::IDENTITY).closed);
    for (a, b) in [(8, 8), (8, 12), (8, 16), (3, 50), (31, 7)] {
        let (m, e) = rings(a, b);
        let r = bridge(&m, &[], &e, &Bridge::default()).unwrap().mesh;
        sound("rings", &r);
        assert!(volume(&r) > 0.0 && r.vert_count() == (a + b) as usize, "{a} {b}");
        let t = Topo::new(&r);
        assert_eq!((0..r.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).count(), (a + b) as usize, "{a} {b}");
        // no long slivers across: every face spans little of the circle
        let wide = r.faces().map(|f| { let p: Vec<Vec3> = f.iter().map(|v| r.positions[*v as usize]).collect(); p.iter().flat_map(|a| p.iter().map(move |b| a.truncate().distance(b.truncate()))).fold(0.0, f32::max) }).fold(0.0, f32::max);
        let step = 2.0 * (std::f32::consts::PI / a.min(b) as f32).sin();
        assert!(wide < step * 1.6 + 0.01, "{a} {b}: {wide} for {step}");
    }
    let (m, e) = rings(8, 8);
    let r = bridge(&m, &[], &e, &Bridge { segments: 5, twist: 1, smooth: 1.0 }).unwrap().mesh;
    expect("twisted", &r, 48, 88, 40);
    assert!(bridge(&m, &[], &e[..8], &Bridge::default()).is_err());
    // open lines
    let r = bridge(&grid(4), &[], &{ let g = grid(4); (0..4).flat_map(|i| [edge(&g, i, i + 1), edge(&g, 20 + i, 21 + i)]).collect::<Vec<_>>() }, &Bridge::default()).unwrap().mesh;
    assert_eq!(counts(&r), [25, 40 + 3 + 2, 20]);
}
#[test]
fn fills() {
    let ring = |n| { let (m, _) = rings(n, 3); (delete(&m, Delete::Verts, &[n, n + 1, n + 2]).mesh, (0..n).collect::<Vec<u32>>()) };
    let (m, e) = ring(8);
    let o = |method| Fill { method, ..Fill::default() };
    expect("triangles", &fill(&m, &e, &[], &o(FillMethod::Triangles)).unwrap().mesh, 8, 13, 6);
    expect("n-gon", &fill(&m, &e, &[], &o(FillMethod::Ngon)).unwrap().mesh, 8, 8, 1);
    expect("grid", &fill(&m, &e, &[], &o(FillMethod::Grid)).unwrap().mesh, 9, 12, 4);
    let (m, e) = ring(12);
    expect("grid 12", &fill(&m, &e, &[], &o(FillMethod::Auto)).unwrap().mesh, 16, 24, 9);
    assert!(fill(&m, &e, &[], &Fill { span: Some(9), ..o(FillMethod::Grid) }).is_err());
    let (m, e) = ring(7);
    assert!(fill(&m, &e, &[], &o(FillMethod::Grid)).is_err());
    // a hole in a cube gets its lid back, facing out
    let open = delete(&rich(&cube()), Delete::Faces, &[5]).mesh;
    let t = Topo::new(&open);
    let border: Vec<u32> = (0..open.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).collect();
    let r = fill(&open, &border, &[], &Fill::default()).unwrap().mesh;
    expect("lid", &r, 8, 12, 6);
    close("lid", volume(&r), 8.0);
    let (r, n) = fill_holes(&open, None, 0);
    assert_eq!((n, counts(&r.mesh)), (1, [8, 12, 6]));
    // corners sit on the corners of a square hole
    let g = grid(6);
    let hole = dissolve_faces(&g, &[7, 8, 9, 10, 13, 14, 15, 16, 19, 20, 21, 22, 25, 26, 27, 28], false);
    let hole = delete(&hole.mesh, Delete::Faces, &hole.faces).mesh;
    let t = Topo::new(&hole);
    let rim: Vec<u32> = (0..hole.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1 && hole.edges[*e as usize].iter().all(|v| hole.positions[*v as usize].abs().max_element() < 0.99)).collect();
    let r = fill(&hole, &rim, &[], &Fill::default()).unwrap().mesh;
    expect("square hole", &r, 49, 84, 36);
    assert!((0..36).all(|f| (r.face_normal_raw(f).length() * 0.5 - 4.0 / 36.0).abs() < 1e-3), "even squares");
    // two loops in a plane: a ring; verts only: a face
    let (m, e) = rings(16, 9);
    let m = placed(m, |p| if p.z > 1.0 { vec3(p.x * 0.5 + 0.2, p.y * 0.5, 0.0) } else { p });
    let r = fill(&m, &e, &[], &Fill::default()).unwrap().mesh;
    sound("ring", &r);
    close("ring", area(&r), 0.5 * 16.0 * (std::f32::consts::TAU / 16.0).sin() - 0.25 * 0.5 * 9.0 * (std::f32::consts::TAU / 9.0).sin());
    let cloud = Mesh { positions: vec![vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)].into(), ..Mesh::default() };
    let r = fill(&cloud, &[], &[0, 1, 2, 3], &Fill::default()).unwrap().mesh;
    expect("points", &r, 4, 4, 1);
    close("points", area(&r), 1.0);
    assert!(r.face_normal_raw(0).z > 0.0);
}
#[test]
fn copies() {
    let c = rich(&cube());
    let r = split_faces(&c, &[5]).mesh;
    expect("split", &r, 12, 16, 6);
    carried("split", &r);
    expect("edges", &split_edges(&c, &c.corner_edges[c.face_range(5)].to_vec()).mesh, 12, 16, 6);
    let r = duplicate(&c, &[5], &[], &[], &[Affine3A::from_translation(UP)]);
    expect("duplicate", &r.mesh, 12, 16, 7);
    assert!(r.faces == [6] && r.mesh.positions[r.mesh.face_verts(6)[0] as usize].z == 2.0);
    let two = duplicate(&c, &all(&c), &[], &[], &[Affine3A::from_translation(UP * 5.0)]).mesh;
    let parts = loose_parts(&two);
    assert_eq!(parts.iter().map(counts).collect::<Vec<_>>(), [[8, 12, 6]; 2]);
    parts.iter().for_each(|p| sound("part", p));
    expect("extract", &extract(&two, &[5, 2], &[], &[]), 6, 7, 2);
    assert_eq!((mirror_name("Arm.L"), mirror_name("hand_r.002"), mirror_name("Leftover"), mirror_name("Head")), ("Arm.R".into(), "hand_l.002".into(), "Rightover".into(), "Head".into()));
}
#[test]
fn normals_and_shading() {
    let c = rich(&cube());
    let r = flip(&c, &[5, 2]);
    r.validate().unwrap();
    carried("flip", &r);
    assert!(r.face_normal_raw(5).z < 0.0 && r.face_normal_raw(4).z < 0.0);
    let (back, n) = point_outside(&r, None, false);
    sound("outside", &back);
    assert!(n == 2 && volume(&back) > 0.0);
    let (inside, n) = point_outside(&c, None, true);
    assert!(n == 6 && volume(&inside) < 0.0 && inside_out(&inside).len() == 6 && inside_out(&c).is_empty());
    let m = monkey();
    let (r, _) = point_outside(&m, None, false);
    let wrong = (0..m.face_count()).filter(|f| r.face_normal_raw(*f).dot(m.face_normal_raw(*f)) < 0.0).count();
    assert_eq!(wrong, 0, "a good mesh stays");
    // a sheet keeps its side
    let g = flip(&grid(4), &[3, 7]);
    let (r, n) = point_outside(&g, None, false);
    assert!(n == 2 && r.faces().len() == 16 && (0..16).all(|f| r.face_normal_raw(f).z > 0.0));
    let s = shade(&cylinder(16), &[true; 18], true, Some(0.6));
    assert_eq!(s.edge_sharp.iter().filter(|e| **e == 1).count(), 32);
    let w = weighted_normals(&Mesh { face_smooth: vec![1; 6].into(), ..cube() });
    assert!((w.corner_normals[0].length() - 1.0).abs() < 1e-5);
}
#[test]
fn groups_marks_and_keys() {
    let mut m = cube();
    let g = vertex_group(&mut m, "Top");
    set_weights(&mut m, g, [(4, Some(1.0)), (5, Some(0.5))], WeightMode::Replace);
    let h = vertex_group(&mut m, "All");
    set_weights(&mut m, h, (0..8).map(|v| (v, Some(0.5))), WeightMode::Replace);
    set_weights(&mut m, h, [(0, Some(0.25)), (1, None)], WeightMode::Add);
    assert_eq!(group_weights(&m, h), [0.75, 0.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
    normalize_weights(&mut m, &[true; 8], 0);
    assert!((m.deform.weight(4, g) - 2.0 / 3.0).abs() < 1e-6);
    remove_group(&mut m, g);
    assert_eq!((m.vertex_groups.len(), m.deform.weight(0, 0)), (1, 1.0));
    mark(&mut m, &[1, 2], Mark::Crease, 0.5);
    mark(&mut m, &[1, 2], Mark::Seam, 1.0);
    mark(&mut m, &[1], Mark::Seam, 0.0);
    assert_eq!((m.edge_crease[2], m.edge_seam[1], m.edge_seam[2]), (0.5, 0, 1));
    paint(&mut m, "Paint", Domain::Point, &[3], [1.0, 0.0, 0.0, 1.0]);
    set_material(&mut m, &[2], 3);
    assert_eq!((m.colors[0].data[3][1], m.colors[0].data[2][1], m.material_of(2), m.material_of(1)), (0.0, 1.0, 3, 0));
    let k = add_shape_key(&mut m, "Up", None);
    let up: Vec<Vec3> = m.positions.iter().map(|p| *p + UP).collect();
    set_shape(&mut m, Some(k), up);
    assert_eq!(mix_shape_keys(&m, |n| if n == "Up" { 0.5 } else { 0.0 })[0].z, -0.5);
    // moving the basis takes the keys along
    let moved = m.positions.iter().map(|p| *p + Vec3::X).collect();
    set_shape(&mut m, None, moved);
    assert_eq!((m.positions[0], m.shape_keys[1].positions[0]), (vec3(0.0, -1.0, -1.0), vec3(0.0, -1.0, 0.0)));
    m.validate().unwrap();
}
#[test]
fn shaping() {
    let c = cube();
    let r = smooth_positions(&c, &c.positions, &[1.0; 8], 0.5, 1, false, false);
    close("smooth", r[7].x, 0.6667);
    let i = prim(json!({"shape": "ico_sphere", "subdivisions": 4}));
    let lumpy = deform(&i, &i.positions, &vec![1.0; i.vert_count()], &Bend { kind: Deform2::Randomize, amount: 0.05, axis: Vec3::Z, towards: Vec3::X, center: None, seed: 1, size: 1.0 });
    let v = |p: Vec<Vec3>| volume(&Mesh { positions: p.into(), ..i.clone() });
    let one = vec![1.0; i.vert_count()];
    let (plain, kept) = (v(smooth_positions(&i, &lumpy, &one, 0.5, 20, false, false)), v(smooth_positions(&i, &lumpy, &one, 0.5, 20, true, false)));
    let before = v(lumpy);
    assert!((kept / before - 1.0).abs() < 0.02 && plain < kept * 0.97, "{before} {plain} {kept}");
    for (f, w) in [("smooth", [0.8438, 0.5, 0.1562]), ("sphere", [0.9682, 0.866, 0.6614]), ("root", [0.866, 0.7071, 0.5]), ("inverse square", [0.9375, 0.75, 0.4375]), ("sharp", [0.5625, 0.25, 0.0625]), ("linear", [0.75, 0.5, 0.25]), ("constant", [1.0; 3])] {
        let k = falloff(f).unwrap();
        [0.25, 0.5, 0.75].iter().zip(w).for_each(|(t, w)| assert!((k.at(*t) - w).abs() < 1e-4, "{f} at {t}: {}", k.at(*t)));
    }
    let g = grid(40);
    let mid = at(&g, 0.0, 0.0, 0.0);
    let sel = mask(g.vert_count(), &[mid]);
    for connected in [false, true] {
        let w = influence(&g, &sel, &Proportional { radius: 0.5, falloff: Falloff::Linear, connected });
        for (v, w) in w.iter().enumerate() {
            let want = (1.0 - g.positions[v].length() / 0.5).max(0.0);
            assert!((w - want).abs() < if connected { 0.03 } else { 1e-5 }, "connected {connected}: {w} for {want} at {}", g.positions[v]);
        }
    }
    let turn = Move { rotation: Quat::from_rotation_z(1.0), scale: vec3(2.0, 1.0, 1.0), translation: UP, pivot: Vec3::X, axes: Quat::IDENTITY };
    assert_eq!(turn.apply(vec3(2.0, 0.0, 0.0), 0.0), vec3(2.0, 0.0, 0.0));
    assert!((turn.apply(vec3(2.0, 0.0, 0.0), 1.0) - vec3(1.0 + 2.0 * 1f32.cos(), 2.0 * 1f32.sin(), 1.0)).length() < 1e-5);
    // a bar bent by 90 degrees keeps its length along the middle
    let bar = placed(subdivide(&cube(), &(0..12).collect::<Vec<_>>(), &Subdivide { cuts: 15, ..Subdivide::default() }).mesh, |p| vec3(p.x * 0.1, p.y * 0.1, p.z));
    let p = deform(&bar, &bar.positions, &vec![1.0; bar.vert_count()], &Bend { kind: Deform2::Bend, amount: std::f32::consts::FRAC_PI_2, axis: Vec3::Z, towards: Vec3::X, center: None, seed: 0, size: 1.0 });
    close("bend", volume(&Mesh { positions: p.clone().into(), ..bar.clone() }), volume(&bar));
    assert!((Aabb::from_points(&p).size().z - (2.0 * 1.2732 * 0.7071 + 0.2 * 0.7071)).abs() < 0.08, "{:?}", Aabb::from_points(&p).size());
}
#[test]
fn knife_cuts() {
    let c = rich(&cube());
    let front = Vec3::Y;
    let r = knife(&c, None, &[vec3(-2.0, -1.0, 0.0), vec3(2.0, -1.0, 0.0)], front, false, false).unwrap();
    // front face cut in two, its neighbours get a vertex
    expect("line", &r.mesh, 10, 15, 7);
    carried("knife", &r.mesh);
    let r = knife(&c, None, &[vec3(-2.0, -1.0, 0.0), vec3(2.0, -1.0, 0.0)], vec3(0.02, 1.0, 0.03), false, true).unwrap();
    close("through", volume(&r.mesh), 8.0);
    assert!(r.mesh.face_count() >= 8);
    let r = knife(&c, None, &[vec3(-2.0, 0.0, 0.5), vec3(0.0, 0.0, -0.5), vec3(2.0, 0.0, 0.5)], front, false, false).unwrap();
    expect("bent", &r.mesh, 11, 16, 7);
    carried("bent", &r.mesh);
    let square = [vec3(-0.5, 0.0, -0.5), vec3(0.5, 0.0, -0.5), vec3(0.5, 0.0, 0.5), vec3(-0.5, 0.0, 0.5)];
    let r = knife(&c, None, &square, front, true, false).unwrap();
    expect("window", &r.mesh, 12, 18, 8);
    carried("window", &r.mesh);
    close("window", area(&r.mesh), 24.0);
    // corner to corner uses the corners
    let r = knife(&c, None, &[vec3(-1.0, -1.0, -1.0), vec3(1.0, -1.0, 1.0)], front, false, false).unwrap();
    expect("diagonal", &r.mesh, 8, 13, 7);
    let m = rich(&monkey());
    let b = m.bounds();
    let circle: Vec<Vec3> = (0..24).map(|i| { let a = i as f32 / 24.0 * std::f32::consts::TAU; b.center() + vec3(a.cos(), 0.0, a.sin()) * 0.35 * b.size().z }).collect();
    let r = knife(&m, None, &circle, front, true, false).unwrap();
    sound("monkey", &r.mesh);
    assert!(r.edges.len() > 60);
    assert!(knife(&c, None, &[vec3(5.0, 0.0, 5.0), vec3(6.0, 0.0, 5.0)], front, false, false).is_err());
    assert!(knife(&c, None, &[square[0], square[2], square[1], square[3]], front, false, false).is_err());
}
#[test]
fn cleaning_and_info() {
    let i = info(&cube(), &Affine3A::from_scale(Vec3::splat(2.0)));
    assert!(i.closed && i.manifold && i.quads == 6 && i.problems.is_empty() && (i.volume - 64.0).abs() < 1e-3 && (i.area - 96.0).abs() < 1e-3, "{i:?}");
    // cube torn into single faces, plus a loose vertex and wire
    let torn = split_edges(&cube(), &(0..12).collect::<Vec<_>>()).mesh;
    assert_eq!(torn.vert_count(), 24);
    let mut p = torn.positions.to_vec();
    p.extend([vec3(5.0, 0.0, 0.0), vec3(6.0, 0.0, 0.0), vec3(7.0, 0.0, 0.0)]);
    let faces: Vec<Vec<u32>> = torn.faces().take(5).map(|f| f.to_vec()).collect();
    let bad = Mesh::from_polygons(p, &faces, &[[24, 25]]).unwrap();
    assert!(info(&bad, &Affine3A::IDENTITY).problems.len() >= 3);
    let (r, n) = cleanup(&bad, &Cleanup { doubles: Some(1e-4), loose: true, degenerate: true, holes: Some(0), normals: true });
    expect("clean", &r, 8, 12, 6);
    assert!(n.merged_verts == 12 + 4 || n.merged_verts == 16, "{n:?}");
    assert!(n.loose_edges == 1 && n.filled_holes == 1, "{n:?}");
    assert!(info(&r, &Affine3A::IDENTITY).problems.is_empty());
}
/// Nothing may crash on an empty mesh, a lone vertex, or a wire.
#[test]
fn odd_meshes() {
    let wire = Mesh::from_polygons::<[u32; 3]>(vec![Vec3::ZERO, Vec3::X, Vec3::X], &[], &[[0, 1]]).unwrap();
    let flat = Mesh::from_polygons(vec![Vec3::ZERO; 4], &[[0u32, 1, 2, 3]], &[]).unwrap();
    for m in [Mesh::default(), wire, flat] {
        let (f, e, v) = (all(&m), (0..m.edge_count() as u32).collect::<Vec<_>>(), (0..m.vert_count() as u32).collect::<Vec<_>>());
        let ok = |m: &Mesh| m.validate().unwrap();
        for o in [Pull::Offset(UP), Pull::Normal(1.0), Pull::Even(1.0)] {
            extrude_region(&m, &f, &e, &v, &Extrude::new(o)).map(|r| ok(&r.mesh)).ok();
            ok(&extrude_faces(&m, &f, &Extrude::new(o)).mesh);
        }
        let i = Inset { thickness: 0.1, depth: 0.1, boundary: true, even: true };
        ok(&inset_region(&m, &f, &i).mesh);
        ok(&inset_faces(&m, &f, &i).mesh);
        ok(&poke(&m, &f, 0.1).mesh);
        ok(&subdivide(&m, &e, &Subdivide { cuts: 2, smooth: 1.0, ..Subdivide::default() }).mesh);
        for x in &e {
            loop_cut(&m, *x, 1, 0.5, 0.0).map(|r| ok(&r.mesh)).ok();
        }
        ok(&triangulate(&m, &f, QuadCut::Best).mesh);
        ok(&tris_to_quads(&m, &f, 1.0, 1.0).mesh);
        ok(&bisect(&m, &vec![true; f.len()], Vec3::ZERO, Vec3::X, Clear::Above, true).unwrap().mesh);
        ok(&dissolve_faces(&m, &f, true).mesh);
        ok(&dissolve_edges(&m, &e, true).mesh);
        ok(&dissolve_verts(&m, &v).mesh);
        ok(&dissolve_limited(&m, &f, 0.1).mesh);
        ok(&merge_by_distance(&m, &vec![true; v.len()], 0.1, true).mesh);
        ok(&merge_to(&m, &v, None).mesh);
        ok(&collapse(&m, &e).mesh);
        ok(&split_faces(&m, &f).mesh);
        ok(&split_edges(&m, &e).mesh);
        ok(&symmetrize(&m, 0, true, 1e-4).unwrap().mesh);
        ok(&weighted_normals(&m));
        ok(&point_outside(&m, None, false).0);
        ok(&cleanup(&m, &Cleanup { doubles: Some(1e-4), loose: true, degenerate: true, holes: Some(0), normals: true }).0);
        spin(&m, &f, &e, &v, Vec3::ZERO, Vec3::Z, 6.4, 8).map(|r| ok(&r.mesh)).ok();
        fill(&m, &e, &v, &Fill::default()).map(|r| ok(&r.mesh)).ok();
        bridge(&m, &f, &e, &Bridge::default()).map(|r| ok(&r.mesh)).ok();
        knife(&m, None, &[Vec3::NEG_X, Vec3::X], Vec3::Y, false, false).map(|r| ok(&r.mesh)).ok();
        ok(&fill_holes(&m, None, 0).0.mesh);
        loose_parts(&m).iter().for_each(ok);
        info(&m, &Affine3A::IDENTITY);
        let w = influence(&m, &vec![true; v.len()], &Proportional { radius: 0.0, falloff: Falloff::Smooth, connected: true });
        smooth_positions(&m, &m.positions, &w, 0.5, 2, true, true);
        for kind in [Deform2::Twist, Deform2::Bend, Deform2::Taper, Deform2::Stretch, Deform2::Shear, Deform2::ToSphere, Deform2::PushPull, Deform2::Inflate, Deform2::Randomize, Deform2::Noise] {
            let p = deform(&m, &m.positions, &w, &Bend { kind, amount: 1.0, axis: Vec3::Z, towards: Vec3::Z, center: None, seed: 0, size: 0.0 });
            assert!(p.iter().all(|p| p.is_finite()), "{kind:?}");
        }
    }
}
