//! What a mesh is like: counts, sizes, and what is wrong with it.

use super::*;
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Info {
    pub verts: usize,
    pub edges: usize,
    pub faces: usize,
    /// faces after cutting everything into triangles
    pub triangles: usize,
    pub tris: usize,
    pub quads: usize,
    pub ngons: usize,
    pub size: Vec3,
    pub min: Vec3,
    pub max: Vec3,
    pub area: f64,
    /// of the closed surface; 0 when it is open
    pub volume: f64,
    /// every edge has two faces with matching direction
    pub closed: bool,
    /// no edge has more than two faces and there is nothing loose
    pub manifold: bool,
    pub parts: usize,
    pub smooth_faces: usize,
    pub problems: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Part {
    pub verts: usize,
    pub faces: usize,
    pub center: Vec3,
    pub size: Vec3,
    /// a face of it, for `{"linked": [face]}`
    pub face: Option<u32>,
}

/// Measure a mesh; sizes are after `to_world`.
pub fn info(m: &Mesh, to_world: &Affine3A) -> Info {
    let t = Topo::new(m);
    let p: Vec<Vec3> = m.positions.iter().map(|p| to_world.transform_point3(*p)).collect();
    let b = Aabb::from_points(&p);
    let mut i = Info { verts: m.vert_count(), edges: m.edge_count(), faces: m.face_count(), triangles: m.tri_count(), parts: vert_islands(m).1, ..Info::default() };
    if !p.is_empty() {
        (i.size, i.min, i.max) = (b.size(), b.min, b.max);
    }
    i.smooth_faces = m.face_smooth.iter().filter(|s| **s != 0).count();
    let c = b.center();
    let mut volume = 0.0f64;
    let mut empty = 0;
    let scale = b.size().max_element();
    for f in m.faces() {
        match f.len() {
            3 => i.tris += 1,
            4 => i.quads += 1,
            _ => i.ngons += 1,
        }
        let at = |k: usize| p[f[k] as usize] - c;
        let n: Vec3 = (1..f.len() - 1).map(|k| (at(k) - at(0)).cross(at(k + 1) - at(0))).sum();
        let area = n.length() as f64 * 0.5;
        i.area += area;
        volume += (1..f.len() - 1).map(|k| at(0).dot(at(k).cross(at(k + 1))) as f64).sum::<f64>() / 6.0;
        empty += (area <= (scale as f64 * 1e-6).powi(2)) as usize;
    }
    let (mut open, mut many, mut against, mut wire) = (0, 0, 0, 0);
    for (e, c) in t.edge_corners().iter().enumerate() {
        match c.len() {
            0 => wire += 1,
            1 => open += 1,
            2 => against += !crate::select::is_manifold(&t, e as u32) as usize,
            _ => many += 1,
        }
    }
    let lonely = (0..m.vert_count()).filter(|v| t.vert_edges()[*v].is_empty()).count();
    i.closed = open + many + against == 0 && i.faces > 0;
    i.manifold = many + wire + lonely == 0 && i.faces > 0;
    let mirrored = to_world.matrix3.determinant() < 0.0;
    let volume = if mirrored { -volume } else { volume };
    let mut say = |n: usize, one: &str, more: &str| {
        if n > 0 {
            i.problems.push(if n == 1 { format!("1 {one}") } else { format!("{n} {more}") });
        }
    };
    let holes = if open > 0 { boundary_loops(&t).len() } else { 0 };
    if holes > 0 {
        say(holes, &format!("open border ({open} edges)"), &format!("open borders ({open} edges)"));
    }
    say(many, "edge with more than two faces", "edges with more than two faces");
    say(against, "edge between faces that look opposite ways (mesh.normals)", "edges between faces that look opposite ways (mesh.normals)");
    say(wire, "loose edge", "loose edges");
    say(lonely, "loose vertex", "loose vertices");
    say(empty, "face without area", "faces without area");
    let target = close_verts(m, &vec![true; m.vert_count()], (m.bounds().size().max_element() * 1e-5).max(1e-9));
    say(target.iter().enumerate().filter(|(v, t)| **t != *v as u32).count(), "double vertex (mesh.cleanup)", "double vertices (mesh.cleanup)");
    say(m.positions.iter().filter(|p| !p.is_finite()).count(), "vertex without a valid position", "vertices without a valid position");
    if against == 0 {
        say(inside_out(m).len(), "face of a part that is inside out (mesh.normals)", "faces of parts that are inside out (mesh.normals)");
    }
    if i.closed {
        i.volume = volume.abs();
    }
    i
}
/// Connected parts, biggest first.
pub fn parts(m: &Mesh, to_world: &Affine3A) -> Vec<Part> {
    let (island, n) = vert_islands(m);
    let mut out = vec![Part::default(); n];
    let mut boxes = vec![Aabb::EMPTY; n];
    for (v, i) in island.iter().enumerate() {
        out[*i as usize].verts += 1;
        boxes[*i as usize].add(to_world.transform_point3(m.positions[v]));
    }
    for f in 0..m.face_count() {
        let p = &mut out[island[m.face_verts(f)[0] as usize] as usize];
        p.faces += 1;
        p.face.get_or_insert(f as u32);
    }
    out.iter_mut().zip(boxes).for_each(|(p, b)| (p.center, p.size) = (b.center(), b.size()));
    out.sort_by_key(|p| std::cmp::Reverse(p.faces.max(p.verts)));
    out
}
