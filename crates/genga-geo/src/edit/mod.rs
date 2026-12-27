//! Mesh editing. Every operation is a pure function: mesh and parameters in, [`Edited`] out, so a
//! window can drag a value and recompute from the original each frame. Attributes (UVs, colours,
//! weights, shape keys, creases...) are carried along by [`build::Build`].

pub mod build;
mod copy;
mod cut;
mod delete;
mod extrude;
mod fill;
mod hide;
mod inset;
mod knife;
mod layer;
mod marks;
mod refine;
mod report;
mod rip;
mod shape;
mod slide;
mod subdivide;
mod tris;
mod weld;

pub use copy::*;
pub use cut::*;
pub use delete::*;
pub use extrude::*;
pub use fill::*;
pub use hide::*;
pub use inset::*;
pub use knife::*;
pub use layer::*;
pub use marks::*;
pub use refine::*;
pub use report::*;
pub use rip::*;
pub use shape::*;
pub use slide::*;
pub use subdivide::*;
pub use tris::*;
pub use weld::*;

pub use build::set_positions;
use crate::topo::*;
use build::*;
use genga_core::*;
use rayon::prelude::*;

/// A changed mesh and the elements that are new or changed in it.
#[derive(Clone, Debug, Default)]
pub struct Edited {
    pub mesh: Mesh,
    pub verts: Vec<u32>,
    pub edges: Vec<u32>,
    pub faces: Vec<u32>,
    /// something the caller should be told, such as a clamped width
    pub note: Option<String>,
}
impl Edited {
    fn new(mesh: Mesh) -> Edited {
        Edited { mesh, ..Default::default() }
    }
    fn faces(b: Built, faces: impl IntoIterator<Item = u32>) -> Edited {
        // a face over a pinched corner may have come to nothing
        let faces = faces.into_iter().filter(|f| *f != NONE).map(|f| b.faces[f as usize]).filter(|f| *f != NONE).collect();
        Edited { faces, ..Edited::new(b.mesh) }
    }
    /// Mark the result as the selection of the mesh.
    pub fn selected(mut self) -> Mesh {
        crate::select::set_elements(&mut self.mesh, &self.verts, &self.edges, &self.faces);
        self.mesh
    }
}

fn mask(n: usize, items: &[u32]) -> Vec<bool> {
    let mut m = vec![false; n];
    items.iter().filter(|i| (**i as usize) < n).for_each(|i| m[*i as usize] = true);
    m
}
fn indices(mask: &[bool]) -> Vec<u32> {
    mask.iter().zip(0..).filter(|(b, _)| **b).map(|(_, i)| i).collect()
}
/// Unit normal of a loop of points (Newell), with its length = twice the area.
pub(crate) fn loop_normal(p: &[Vec3]) -> Vec3 {
    let o = p.first().copied().unwrap_or(Vec3::ZERO);
    (0..p.len()).map(|i| (p[i] - o).cross(p[(i + 1) % p.len()] - o)).sum()
}

#[cfg(test)]
pub(crate) mod tests;
