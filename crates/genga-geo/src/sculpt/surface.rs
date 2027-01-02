//! A pattern over a whole part at once: the skin of cast iron, hammered sheet, bark.

use super::*;
use crate::edit::surface_distance;

/// Where and how deep [`emboss`] works.
#[derive(Clone, Copy, Debug)]
pub struct Emboss {
    /// metres for the full height of the pattern
    pub depth: f32,
    /// metres beside sharp edges where the pattern fades out, so that machined edges stay straight
    pub edges: f32,
    /// what counts as sharp, radians
    pub sharp: f32,
}

/// New positions with the pattern pressed into the surface. `weight`: per vertex 0 to 1.
pub fn emboss(m: &Mesh, key: Option<usize>, weight: &[f32], p: &Pressed, o: &Emboss) -> Vec<Vec3> {
    let at = crate::edit::shape(m, key);
    let shaped = Mesh { positions: at.clone().into(), ..m.clone() };
    let normals = shaped.vert_normals();
    let near = (o.edges > 0.0).then(|| {
        let t = Topo::new(&shaped);
        let n = shaped.face_normals();
        let limit = o.sharp.cos();
        let mut from: Vec<u32> = (0..m.edge_count() as u32).filter(|e| { let f: Vec<u32> = t.edge_faces(*e).collect(); f.len() != 2 || n[f[0] as usize].dot(n[f[1] as usize]) < limit }).flat_map(|e| m.edges[e as usize]).collect();
        from.sort_unstable();
        from.dedup();
        surface_distance(&t, &from, o.edges)
    });
    at.par_iter().enumerate().map(|(v, q)| {
        let w = weight.get(v).copied().unwrap_or(1.0) * near.as_ref().map_or(1.0, |d| if d[v].is_finite() { smoothstep(0.0, 1.0, d[v] / o.edges) } else { 1.0 });
        if w <= 0.0 { *q } else { *q + normals[v] * (w * o.depth * p.on_surface(*q, normals[v])) }
    }).collect()
}
