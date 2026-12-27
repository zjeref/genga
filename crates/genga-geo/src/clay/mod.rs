//! Clay: solids that melt into each other, as a clean closed mesh. The model is
//! [`genga_core::ClaySettings`]; it stays editable, the mesh is made again after every change.
//!
//! ```
//! use genga_core::*;
//! let c = ClaySettings { shapes: vec![ClayShape::default()], ..Default::default() };
//! let m = genga_geo::clay::mesh(&c, false, &[]);
//! assert!(m.face_count() > 100);
//! ```

mod field;
mod mesh;

pub use field::{Field, Look};
pub use mesh::Fineness;

use genga_core::*;
use rayon::prelude::*;

/// The surface of a clay model. `slots` are the materials of the object's own mesh; slot 0 is the
/// clay, further ones belong to shapes with a material of their own.
pub fn mesh(c: &ClaySettings, render: bool, slots: &[Option<String>]) -> Mesh {
    let f = Field::new(c);
    let detail = c.detail * if render { c.render_detail.max(0.1) } else { 1.0 };
    let mut m = mesh::build(&f, Fineness::of(&f.bounds, detail, c.adaptive), true);
    m.materials = std::iter::once(slots.first().cloned().flatten()).chain(c.materials().into_iter().map(Some)).collect();
    m
}
/// The surface at a chosen fineness, without materials.
pub fn mesh_at(f: &Field, fine: Fineness) -> Mesh {
    mesh::build(f, fine, true)
}
/// A mesh of evenly sized quads for further modelling: about `faces` of them.
pub fn even_quads(c: &ClaySettings, faces: usize, slots: &[Option<String>]) -> Mesh {
    let f = Field::new(c);
    let extent = f.bounds.size().max_element().max(1e-5);
    let faces = faces.clamp(20, 4_000_000) as f32;
    let mut cell = extent / 40.0;
    // the number of faces goes with 1 / cell²
    for _ in 0..3 {
        let n = mesh::build(&f, Fineness::even(cell), false).face_count().max(1) as f32;
        if (n / faces - 1.0).abs() < 0.04 {
            break;
        }
        cell = (cell * (n / faces).sqrt()).clamp(extent / 3000.0, extent / 3.0);
    }
    let mut m = mesh::build(&f, Fineness::even(cell), true);
    relax(&f, &mut m, cell, 12);
    m.materials = std::iter::once(slots.first().cloned().flatten()).chain(c.materials().into_iter().map(Some)).collect();
    m
}

/// Slide vertices along the surface until the faces are even. Those on sharp edges stay.
fn relax(f: &Field, m: &mut Mesh, cell: f32, times: usize) {
    let n = m.vert_count();
    let mut around = vec![0u32; n + 1];
    m.edges.iter().flatten().for_each(|v| around[*v as usize + 1] += 1);
    for i in 0..n {
        around[i + 1] += around[i];
    }
    let mut at = around.clone();
    let mut next = vec![0u32; m.edge_count() * 2];
    for e in &m.edges {
        for (a, b) in [(e[0], e[1]), (e[1], e[0])] {
            next[at[a as usize] as usize] = b;
            at[a as usize] += 1;
        }
    }
    // a vertex whose corners have different normals is on an edge
    let mut normal = vec![Vec3::ZERO; n];
    let mut fixed = vec![false; n];
    for (c, v) in m.corner_verts.iter().enumerate() {
        let (v, k) = (*v as usize, m.corner_normals[c]);
        if normal[v] == Vec3::ZERO {
            normal[v] = k;
        } else if normal[v].dot(k) < 0.999 {
            fixed[v] = true;
        }
    }
    let mut p = m.positions.to_vec();
    for _ in 0..times {
        p = (0..n)
            .into_par_iter()
            .with_min_len(512)
            .map(|v| {
                let near = &next[around[v] as usize..around[v + 1] as usize];
                if fixed[v] || near.is_empty() {
                    return p[v];
                }
                let mut q = p[v].lerp(near.iter().map(|i| p[*i as usize]).sum::<Vec3>() / near.len() as f32, 0.6);
                for _ in 0..2 {
                    q -= f.normal(q, cell * 0.05) * f.distance(q).clamp(-cell * 0.5, cell * 0.5);
                }
                if q.is_finite() { q } else { p[v] }
            })
            .collect();
    }
    let smooth: Vec<Vec3> = p.par_iter().zip(&fixed).map(|(q, x)| if *x { Vec3::ZERO } else { f.normal(*q, cell * 0.05) }).collect();
    for (c, v) in m.corner_verts.iter().enumerate() {
        if smooth[*v as usize] != Vec3::ZERO {
            m.corner_normals.make_mut()[c] = smooth[*v as usize];
        }
    }
    m.positions = p.into();
}

/// Number of handles and pieces: vertices - edges + faces.
pub fn euler(m: &Mesh) -> i64 {
    m.vert_count() as i64 - m.edge_count() as i64 + m.face_count() as i64
}

#[cfg(test)]
mod tests;
