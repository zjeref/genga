//! Give a new shape of an old surface the data of the old one: every corner looks up the place on
//! the old surface that it lies on.

use crate::bvh::MeshBvh;
use crate::carry::*;
use genga_core::*;
use rayon::prelude::*;

/// The new shape.
pub(crate) struct Shape {
    pub pos: Vec<Vec3>,
    /// old vertex that has stayed as it is, or `NONE`
    pub keep: Vec<u32>,
    pub offsets: Vec<u32>,
    pub corners: Vec<u32>,
    /// old face of each new one; empty = look it up
    pub faces: Vec<u32>,
    /// old edge that each side lies on, or `NONE`; empty = none
    pub edges: Vec<u32>,
    /// loose edges with their old number
    pub loose: Vec<([u32; 2], u32)>,
}

/// Does this mesh have anything that has to be looked up?
fn has_data(m: &Mesh) -> bool {
    !m.uv_maps.is_empty() || !m.colors.is_empty() || !m.deform.is_empty() || !m.shape_keys.is_empty() || !m.attributes.is_empty() || !m.corner_normals.is_empty()
}

pub(crate) fn finish(m: &Mesh, s: Shape) -> Mesh {
    let nf = s.offsets.len().saturating_sub(1);
    let look = m.face_count() > 0 && (has_data(m) || (s.faces.is_empty() && !(m.face_material.is_empty() && m.face_smooth.is_empty())));
    let tree = look.then(|| MeshBvh::new(m));
    type Mix = Vec<(u32, f32)>;
    let rows: Vec<(u32, Vec<Mix>)> = (0..nf)
        .into_par_iter()
        .with_min_len(64)
        .map(|f| {
            let own = s.faces.get(f).copied().unwrap_or(0);
            let v = &s.corners[s.offsets[f] as usize..s.offsets[f + 1] as usize];
            let Some(tree) = &tree else { return (own, vec![vec![]; v.len()]) };
            let mid = v.iter().map(|v| s.pos[*v as usize]).sum::<Vec3>() / v.len() as f32;
            let face = if s.faces.is_empty() { tree.nearest(mid, f32::INFINITY).map_or(0, |h| h.face) } else { own };
            let old = m.face_range(face as usize);
            let mut weights = vec![];
            let mixes = v
                .iter()
                .map(|v| {
                    // a corner that is still where it was
                    let k = s.keep[*v as usize];
                    if k != NONE {
                        if let Some(c) = old.clone().find(|c| m.corner_verts[*c] == k) {
                            return vec![(c as u32, 1.0)];
                        }
                    }
                    // a little inside, so that the right side of a seam is found
                    let p = s.pos[*v as usize];
                    let Some(h) = tree.nearest(p.lerp(mid, 0.02), f32::INFINITY) else { return vec![] };
                    let r = m.face_range(h.face as usize);
                    let poly: Vec<Vec3> = m.face_verts(h.face as usize).iter().map(|v| m.positions[*v as usize]).collect();
                    polygon_weights(&poly, p, &mut weights);
                    if weights.iter().any(|w| !(-0.3..=1.3).contains(w)) {
                        polygon_weights(&poly, h.position, &mut weights);
                    }
                    weights.iter().enumerate().filter(|(_, w)| w.abs() > 1e-5).map(|(i, w)| ((r.start + i) as u32, *w)).collect()
                })
                .collect();
            (face, mixes)
        })
        .collect();
    let mut b = Build::with_capacity(m, s.pos.len(), nf, s.corners.len());
    let mut place: Vec<Option<(u32, u32)>> = vec![None; s.pos.len()];
    for f in 0..nf {
        for (i, c) in (s.offsets[f]..s.offsets[f + 1]).enumerate() {
            place[s.corners[c as usize] as usize].get_or_insert((f as u32, i as u32));
        }
    }
    for (v, p) in s.pos.iter().enumerate() {
        match (s.keep[v], place[v]) {
            (NONE, Some((f, i))) => {
                let mix: Mix = rows[f as usize].1[i as usize].iter().map(|(c, w)| (m.corner_verts[*c as usize], *w)).collect();
                b.vert_mix(*p, &mix);
            }
            (k, _) => {
                b.vert(*p, k);
            }
        }
    }
    b.edges = s.loose;
    for (f, (face, mixes)) in rows.iter().enumerate() {
        for (i, c) in (s.offsets[f] as usize..s.offsets[f + 1] as usize).enumerate() {
            b.corner_mix(s.corners[c], &mixes[i], s.edges.get(c).copied().unwrap_or(NONE));
        }
        b.end_face(*face);
    }
    b.finish()
}
