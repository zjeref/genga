//! Compares modifiers with results that another program wrote down as JSON: a list of
//! `{name, mesh, matrix, frame, objects: {name: {matrix, mesh, curve, bones}}, modifiers: [...], result}` or
//! `{name, curve, bevel, taper, result}`.
//!
//!     compare cases.json [part of a name] [--obj folder]

use genga_core::*;
use genga_geo::{Resolver, modifiers};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};

struct Scene<'a>(HashMap<String, (Affine3A, Option<Arc<Mesh>>)>, &'a Value);
impl Resolver for Scene<'_> {
    fn matrix_world(&self, o: &str) -> Option<Affine3A> { self.0.get(o).map(|x| x.0) }
    fn mesh(&self, o: &str) -> Option<Arc<Mesh>> { self.0.get(o)?.1.clone() }
    fn curve(&self, o: &str) -> Option<Arc<Curve>> { Curve::deserialize(&self.1[o]["curve"]).ok().map(Arc::new) }
    fn skin_matrices(&self, o: &str) -> Option<Arc<IndexMap<String, Affine3A>>> {
        Some(Arc::new(self.1[o]["bones"].as_object()?.iter().map(|(k, v)| (k.clone(), matrix(v))).collect()))
    }
    fn image(&self, _: &str) -> Option<Arc<Image>> { None }
    fn collection_objects(&self, _: &str) -> Vec<String> { vec![] }
}
fn get<T: for<'a> Deserialize<'a>>(v: &Value) -> Option<T> {
    T::deserialize(v).ok()
}
fn mesh(v: &Value) -> Mesh {
    let pos: Vec<[f32; 3]> = get(&v["verts"]).unwrap();
    let faces: Vec<Vec<u32>> = get(&v["faces"]).unwrap();
    let edges: Vec<[u32; 2]> = get(&v["edges"]).unwrap();
    let mut m = Mesh::from_polygons(pos.into_iter().map(Vec3::from).collect(), &faces, &[]).unwrap();
    // same edge order as the source
    let at: HashMap<[u32; 2], usize> = edges.iter().enumerate().map(|(i, e)| ([e[0].min(e[1]), e[0].max(e[1])], i)).collect();
    let map: Vec<u32> = m.edges.iter().map(|e| at[&[e[0].min(e[1]), e[0].max(e[1])]] as u32).collect();
    m.corner_edges = m.corner_edges.iter().map(|e| map[*e as usize]).collect();
    m.edges = edges.into();
    if let Some(uv) = get::<Vec<[f32; 2]>>(&v["uv"]) {
        m.uv_maps.push(UvMap { name: "UVMap".into(), data: uv.into_iter().map(Vec2::from).collect() });
    }
    m.edge_crease = get::<Vec<f32>>(&v["crease"]).unwrap_or_default().into();
    m.edge_bevel_weight = get::<Vec<f32>>(&v["bevel_weight"]).unwrap_or_default().into();
    m.edge_sharp = get::<Vec<u8>>(&v["sharp"]).unwrap_or_default().into();
    m.vertex_groups = get(&v["groups"]).unwrap_or_default();
    if let Some(w) = get::<Vec<Vec<(u32, f32)>>>(&v["weights"]).filter(|_| !m.vertex_groups.is_empty()) {
        m.deform = Deform::from_rows(&w.into_iter().map(|r| r.into_iter().map(|(group, weight)| VertWeight { group, weight }).collect()).collect::<Vec<_>>());
    }
    m
}
fn matrix(v: &Value) -> Affine3A {
    let r: [[f32; 4]; 4] = get(v).unwrap();
    Affine3A::from_mat4(Mat4::from_cols_array_2d(&r).transpose())
}
/// Every face as a fan around its centre, so that diagonals do not matter.
fn volume(m: &Mesh) -> f64 {
    m.faces()
        .map(|f| {
            let p: Vec<_> = f.iter().map(|v| m.positions[*v as usize].as_dvec3()).collect();
            let c = p.iter().sum::<glam::DVec3>() / p.len() as f64;
            (0..p.len()).map(|i| c.dot(p[i].cross(p[(i + 1) % p.len()])) / 6.0).sum::<f64>()
        })
        .sum()
}
/// Largest distance from a point of `a` to the nearest one of `b`.
fn apart(a: &[Vec3], b: &[Vec3]) -> f32 {
    a.iter().map(|p| b.iter().map(|q| p.distance_squared(*q)).fold(f32::INFINITY, f32::min)).fold(0.0, f32::max).sqrt()
}
/// The same for texture coordinates: corners are points in five dimensions.
fn uv_apart(a: &Mesh, b: &Mesh) -> f32 {
    let list = |m: &Mesh| -> Vec<(Vec3, Vec2)> { m.uv_maps.first().map(|u| u.data.iter().zip(&m.corner_verts).map(|(t, v)| (m.positions[*v as usize], *t)).collect()).unwrap_or_default() };
    let far = |a: &[(Vec3, Vec2)], b: &[(Vec3, Vec2)]| a.iter().map(|p| b.iter().map(|q| p.0.distance_squared(q.0) + p.1.distance_squared(q.1)).fold(f32::INFINITY, f32::min)).fold(0.0, f32::max).sqrt();
    let (a, b) = (list(a), list(b));
    if a.is_empty() || b.is_empty() || a.len() * b.len() > 100_000_000 { 0.0 } else { far(&a, &b).max(far(&b, &a)) }
}
fn obj(m: &Mesh, path: String) {
    let mut s: String = m.positions.iter().map(|p| format!("v {} {} {}\n", p.x, p.y, p.z)).collect();
    m.faces().for_each(|f| s += &format!("f{}\n", f.iter().map(|v| format!(" {}", v + 1)).collect::<String>()));
    std::fs::write(path, s).unwrap();
}
fn modified(c: &Value, name: &str) -> Arc<Mesh> {
    let scene = Scene(c["objects"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), (matrix(&v["matrix"]), v.get("mesh").map(|m| Arc::new(mesh(m)))))).collect(), &c["objects"]);
    let cx = modifiers::ModifierContext { frame: c["frame"].as_f64().unwrap() as f32, fps: 24.0, render: false, matrix_world: matrix(&c["matrix"]), scene: &scene };
    let mut ours = Arc::new(mesh(&c["mesh"]));
    for m in c["modifiers"].as_array().unwrap() {
        let m = Modifier::deserialize(m).unwrap_or_else(|e| panic!("{name}: {e}"));
        ours = modifiers::apply(&ours, &m, &cx).unwrap().mesh;
    }
    ours
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cases: Value = std::fs::read_to_string(&args[0]).unwrap().parse().unwrap();
    let filter = args.get(1).filter(|a| !a.starts_with("--")).cloned().unwrap_or_default();
    let folder = args.iter().position(|a| a == "--obj").and_then(|i| args.get(i + 1));
    let mut bad = 0;
    for c in cases.as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        if !name.contains(&filter) {
            continue;
        }
        let ours = if let Some(curve) = c.get("curve") {
            let of = |v: &Value| Curve::deserialize(v).ok();
            Arc::new(genga_geo::curve::to_mesh(&of(curve).unwrap(), of(&c["bevel"]).as_ref(), of(&c["taper"]).as_ref()))
        } else {
            modified(c, name)
        };
        if let Err(e) = ours.validate() {
            println!("INVALID  {name}: {e}");
            bad += 1;
        }
        let theirs = mesh(&c["result"]);
        let count = |m: &Mesh| format!("{}/{}/{}", m.vert_count(), m.edge_count(), m.face_count());
        let size = theirs.bounds().size().max_element().max(1e-6);
        let ordered = if ours.vert_count() == theirs.vert_count() { ours.positions.iter().zip(&theirs.positions).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max) / size } else { f32::NAN };
        let far = if ordered < 1e-4 || ours.positions.is_empty() || theirs.positions.is_empty() { 0.0 } else { apart(&ours.positions, &theirs.positions).max(apart(&theirs.positions, &ours.positions)) / size };
        let (v0, v1) = (volume(&ours), volume(&theirs));
        let same = count(&ours) == count(&theirs);
        let fine = same && (ordered < 1e-4 || far < 1e-4) && (v0 - v1).abs() < 1e-3 * v1.abs().max(0.1);
        bad += !fine as u32;
        let uv = uv_apart(&ours, &theirs);
        println!("{} {name:<30} {:>16} {:>16}  order {ordered:<9.2e} apart {far:<9.2e} volume {v0:.5} {v1:.5} uv {uv:.1e}", if fine { "ok  " } else { "DIFF" }, count(&ours), if same { "same".into() } else { count(&theirs) });
        if !same && args.iter().any(|a| a == "--surface") {
            // how far the results are from the shape they started with
            let base = mesh(&c["mesh"]);
            let off = |m: &Mesh| {
                let tree = genga_geo::bvh::MeshBvh::new(m);
                let d: Vec<f32> = base.positions.iter().chain(&base.faces().map(|f| f.iter().map(|v| base.positions[*v as usize]).sum::<Vec3>() / f.len() as f32).collect::<Vec<_>>()).map(|p| tree.nearest(*p, f32::INFINITY).map_or(0.0, |h| h.distance)).collect();
                (d.iter().sum::<f32>() / d.len() as f32, d.iter().fold(0.0f32, |a, b| a.max(*b)))
            };
            println!("     distance to the start, mean and largest: ours {:.2?} theirs {:.2?}, triangles {} {}", off(&ours), off(&theirs), ours.tri_count(), theirs.tri_count());
        }
        if let Some(f) = folder {
            obj(&ours, format!("{f}/{}_ours.obj", name.replace(' ', "_")));
            obj(&theirs, format!("{f}/{}_theirs.obj", name.replace(' ', "_")));
        }
    }
    println!("{bad} different");
}
