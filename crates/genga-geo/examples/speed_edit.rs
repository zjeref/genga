//! How long the mesh tools take on a million faces: `cargo run --release -p genga-geo --example speed_edit`

use genga_core::*;
use genga_geo::edit::*;
use genga_geo::select::{Select, SelectCx};
use genga_geo::topo::Topo;
use serde_json::json;
use std::time::Instant;

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    let m = serde_json::from_value::<Primitive>(json!({"shape": "torus", "major_segments": 2000, "minor_segments": 500})).unwrap().build();
    let mut m = m;
    m.primitive = None;
    m.edge_crease = vec![0.5; m.edge_count()].into();
    m.colors = vec![ColorAttribute { name: "c".into(), domain: Domain::Point, data: vec![[0.5; 4]; m.vert_count()].into() }];
    println!("{} faces, {} vertices", m.face_count(), m.vert_count());
    let all: Vec<u32> = (0..m.face_count() as u32).collect();
    let half: Vec<u32> = all.iter().copied().filter(|f| m.face_center(*f as usize).z > 0.0).collect();
    let checker: Vec<u32> = all.iter().copied().filter(|f| (f / 500 + f % 500) % 2 == 0).collect();
    let yes = vec![true; m.face_count()];
    let time = |name: &str, f: &mut dyn FnMut() -> Mesh| {
        if !name.contains(&only) {
            return;
        }
        let t = Instant::now();
        let r = f();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        r.validate().unwrap();
        println!("{name:<34} {ms:8.0} ms   {} faces", r.face_count());
    };
    let cx = SelectCx::of(&m);
    let o = |thickness| Inset { thickness, depth: 0.0, boundary: true, even: true };
    for s in ["\"all\"", r#"{"facing": "top"}"#, r#"{"loop": 5}"#, r#"{"linked": [0]}"#, r#"{"sharp": 5}"#, r#"{"grow": 3, "of": {"faces": [5]}}"#] {
        time(&format!("select {s}"), &mut || { let t = Topo::new(&m); Select::parse(&serde_json::from_str(s).unwrap()).unwrap().indices(&t, Domain::Face, &cx).ok(); m.clone() });
    }
    time("extrude half", &mut || extrude_region(&m, &half, &[], &[], &Extrude::new(Pull::Normal(0.1))).unwrap().selected());
    time("extrude every second alone", &mut || extrude_faces(&m, &checker, &Extrude::new(Pull::Normal(0.01))).selected());
    time("extrude one face", &mut || extrude_region(&m, &[7], &[], &[], &Extrude::new(Pull::Normal(0.1))).unwrap().selected());
    time("inset half", &mut || inset_region(&m, &half, &o(0.0005)).selected());
    time("inset each", &mut || inset_faces(&m, &all, &o(0.0005)).selected());
    time("subdivide all", &mut || subdivide(&m, &(0..m.edge_count() as u32).collect::<Vec<_>>(), &Subdivide::default()).selected());
    time("loop cut", &mut || loop_cut(&m, 0, 1, 0.5, 0.0).unwrap().selected());
    let line = Topo::new(&m).edge_loop(0).0;
    time("slide a loop", &mut || slide_edges(&m, &line, Way::Part(0.5), None).unwrap().0.selected());
    time("rip a loop", &mut || rip(&m, &line, &[], Vec3::X).unwrap().selected());
    time("shrink/fatten", &mut || { let p = shrink_fatten(&m, &m.positions, &vec![1.0; m.vert_count()], 0.01, true); let mut n = m.clone(); set_positions(&mut n, p); n });
    time("bisect, clear, fill", &mut || bisect(&m, &yes, Vec3::ZERO, vec3(0.1, 1.0, 0.2), Clear::Above, true).unwrap().selected());
    time("delete half", &mut || delete(&m, Delete::Faces, &half).selected());
    time("dissolve edges loop", &mut || dissolve_edges(&m, &Topo::new(&m).edge_loop(0).0, true).selected());
    time("dissolve limited", &mut || dissolve_limited(&m, &all, 0.02).selected());
    time("merge by distance (none)", &mut || merge_by_distance(&m, &vec![true; m.vert_count()], 1e-5, false).selected());
    time("merge by distance (many)", &mut || merge_by_distance(&m, &vec![true; m.vert_count()], 0.002, false).selected());
    time("triangulate", &mut || triangulate(&m, &all, QuadCut::Best).selected());
    let tri = triangulate(&m, &all, QuadCut::Best).mesh;
    time("tris to quads", &mut || tris_to_quads(&tri, &(0..tri.face_count() as u32).collect::<Vec<_>>(), 0.7, 0.7).selected());
    time("split half", &mut || split_faces(&m, &half).selected());
    time("duplicate all", &mut || duplicate(&m, &all, &[], &[], &[Affine3A::from_translation(Vec3::X)]).selected());
    time("symmetrize", &mut || symmetrize(&m, 0, true, 1e-4).unwrap().selected());
    time("knife", &mut || knife(&m, None, &[vec3(-3.0, -3.0, 0.1), vec3(0.0, -3.0, 0.0), vec3(3.0, -3.0, 0.1)], Vec3::Y, false, false).unwrap().selected());
    time("normals", &mut || point_outside(&m, None, false).0);
    time("weighted normals", &mut || weighted_normals(&m));
    time("cleanup", &mut || cleanup(&m, &Cleanup { doubles: Some(1e-5), loose: true, degenerate: true, holes: Some(0), normals: true }).0);
    time("info", &mut || { info(&m, &Affine3A::IDENTITY); m.clone() });
    if "sculpt".contains(&only) || only == "sculpt" {
        use genga_geo::sculpt::*;
        let half = serde_json::from_value::<Primitive>(json!({"shape": "torus", "major_segments": 1000, "minor_segments": 500})).unwrap().build();
        let t = Instant::now();
        drop(Sculptor::new(&half, None));
        println!("sculpt: ready in {:.0} ms, {} vertices", t.elapsed().as_secs_f64() * 1e3, half.vert_count());
        for kind in Kind::NAMES {
            for radius in [0.05, 0.2] {
                // the last brush may have carried the surface away
                let mut s = Sculptor::new(&half, None);
                s.begin(Brush { kind: kind.1, radius, ..Default::default() }, vec3(1.0, 0.0, 0.25), 1.0);
                let (mut worst, mut sum, mut n) = (0f64, 0.0, 0);
                for i in 1..=60 {
                    let a = i as f32 * 0.02;
                    let t = Instant::now();
                    n += s.stroke_to(vec3(a.cos(), a.sin(), 0.25), 1.0).verts.len();
                    let ms = t.elapsed().as_secs_f64() * 1e3;
                    worst = worst.max(ms);
                    sum += ms;
                }
                s.end();
                println!("  {:<12} radius {radius}: {:.1} ms per point (worst {worst:.1}), {} vertices", kind.0, sum / 60.0, n / 60);
            }
        }
    }
    let one: Vec<bool> = (0..m.vert_count()).map(|v| v == 0).collect();
    for connected in [false, true] {
        time(&format!("proportional, connected {connected}"), &mut || { influence(&m, &one, &Proportional { radius: 0.8, falloff: Falloff::Smooth, connected }); m.clone() });
    }
    time("smooth x10", &mut || { let p = smooth_positions(&m, &m.positions, &vec![1.0; m.vert_count()], 0.5, 10, false, false); let mut n = m.clone(); set_shape(&mut n, None, p); n });
    time("bridge", &mut || { let d = delete(&m, Delete::Faces, &all[..500 * 4]).mesh; let e = { let t = Topo::new(&d); (0..d.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).collect::<Vec<_>>() }; bridge(&d, &[], &e, &Bridge { segments: 8, ..Default::default() }).unwrap().selected() });
}
