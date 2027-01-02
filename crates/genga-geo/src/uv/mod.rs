//! UV layouts: unwrapping, projections, packing, relaxing. Everything works on an array with one UV
//! per corner of the mesh, so a window can keep the original and recompute while dragging.

mod cuts;
mod even;
mod flatten;
mod pack;
mod picture;
mod project;
mod solve;

pub use cuts::*;
pub use even::*;
pub use flatten::*;
use flatten::{Rest, Sheet, local_points, singular};
pub use pack::*;
pub use picture::*;
pub use project::*;

use crate::topo::*;
use genga_core::*;
use rayon::prelude::*;

/// UVs of the active map, zeros when there is none.
pub fn active_uv(m: &Mesh) -> Vec<Vec2> {
    m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count()).map_or_else(|| vec![Vec2::ZERO; m.corner_count()], |u| u.data.to_vec())
}
/// Store UVs in the map of that name (the active one without a name); made when missing, and active
/// afterwards. Returns the name.
pub fn set_uv(m: &mut Mesh, name: Option<&str>, uv: Vec<Vec2>) -> String {
    let at = match name {
        Some(n) => m.uv_maps.iter().position(|u| u.name == n),
        None => Some(m.active_uv).filter(|i| *i < m.uv_maps.len()),
    };
    let at = at.unwrap_or_else(|| {
        m.uv_maps.push(UvMap { name: name.unwrap_or("UVMap").into(), data: Buf::new() });
        m.uv_maps.len() - 1
    });
    m.active_uv = at;
    m.uv_maps[at].data = uv.into();
    m.uv_maps[at].name.clone()
}

/// Chosen faces divided into charts. Corners of neighbouring faces that are not cut apart share a point
/// of the layout.
pub struct Charts {
    /// per corner: its point, or [`NONE`] outside the chosen faces
    pub point: Vec<u32>,
    pub points: usize,
    /// per face: its chart, or [`NONE`]
    pub of: Vec<u32>,
    /// faces of every chart
    pub faces: Vec<Vec<u32>>,
}
impl Charts {
    /// `cut(edge, corner, corner)`: is the layout torn at this edge? Corners are the ones that start the
    /// edge in its two faces. Edges with one or more than two faces, or between faces that are wound
    /// against each other, are always torn.
    pub fn new(t: &Topo, chosen: Option<&[bool]>, cut: impl Fn(u32, u32, u32) -> bool + Sync) -> Charts {
        let m = t.m;
        let on = |f: u32| chosen.is_none_or(|c| c[f as usize]);
        let ec = t.edge_corners();
        t.corner_face();
        let joined: Vec<(u32, u32)> = (0..m.edge_count() as u32)
            .into_par_iter()
            .with_min_len(4096)
            .filter_map(|e| match ec[e as usize] {
                [a, b] if on(t.face_of(a)) && on(t.face_of(b)) && m.corner_verts[a as usize] != m.corner_verts[b as usize] && !cut(e, a, b) => Some((a, b)),
                _ => None,
            })
            .collect();
        let (mut p, mut f) = (Union::new(m.corner_count()), Union::new(m.face_count()));
        for (a, b) in joined {
            p.join(a, t.next(b));
            p.join(t.next(a), b);
            f.join(t.face_of(a), t.face_of(b));
        }
        let number = |u: Union, keep: &dyn Fn(u32) -> bool| {
            let (g, n) = u.groups();
            if chosen.is_none() {
                return (g, n);
            }
            let (mut new, mut k) = (vec![NONE; n], 0);
            let g = g.into_iter().zip(0..).map(|(g, i)| {
                if !keep(i) {
                    return NONE;
                }
                if new[g as usize] == NONE {
                    new[g as usize] = k;
                    k += 1;
                }
                new[g as usize]
            }).collect();
            (g, k as usize)
        };
        let (point, points) = number(p, &|c| on(t.face_of(c)));
        let (of, n) = number(f, &on);
        let mut faces = vec![vec![]; n];
        of.iter().zip(0..).filter(|(c, _)| **c != NONE).for_each(|(c, i)| faces[*c as usize].push(i));
        Charts { point, points, of, faces }
    }
    /// Charts of an existing layout: torn where the UVs on both sides of an edge differ.
    pub fn of_layout(t: &Topo, uv: &[Vec2], chosen: Option<&[bool]>) -> Charts {
        let same = |a: u32, b: u32| (uv[a as usize] - uv[b as usize]).abs().max_element() <= 1e-6 * (1.0 + uv[a as usize].abs().max_element());
        Charts::new(t, chosen, |_, a, b| !(same(a, t.next(b)) && same(t.next(a), b)))
    }
    /// Charts bounded by seams.
    pub fn of_seams(t: &Topo, chosen: Option<&[bool]>) -> Charts {
        Charts::new(t, chosen, |e, _, _| t.m.edge_seam.get(e as usize).is_some_and(|s| *s != 0))
    }
    fn corners_of<'a>(&'a self, t: &'a Topo, faces: &'a [u32]) -> impl Iterator<Item = u32> + 'a {
        faces.iter().flat_map(move |f| t.m.face_range(*f as usize)).map(|c| c as u32)
    }
    /// Corners whose edge is a border of its chart.
    pub fn border<'a>(&'a self, t: &'a Topo, chart: usize) -> impl Iterator<Item = u32> + 'a {
        self.corners_of(t, &self.faces[chart]).filter(move |c| {
            let (p, q) = (self.point[*c as usize], self.point[t.next(*c) as usize]);
            !t.edge_corners()[t.m.corner_edges[*c as usize] as usize].iter().any(|d| d != c && self.point[t.next(*d) as usize] == p && self.point[*d as usize] == q)
        })
    }
}

/// One connected piece of a layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub faces: Vec<u32>,
    pub min: Vec2,
    pub max: Vec2,
    /// size in the layout
    pub area: f64,
    /// size on the mesh
    pub surface: f64,
    /// how far lengths are off, averaged over the surface: 1 = none, 2 = twice too long or short
    pub stretch: f64,
    /// faces that are mirrored
    pub flipped: usize,
}
/// The pieces of a layout, in face order. Sizes on the mesh are measured with `size` per axis (the
/// scale of the object).
pub fn islands(t: &Topo, uv: &[Vec2], chosen: Option<&[bool]>, size: Vec3) -> Vec<Island> {
    let m = t.m;
    let c = Charts::of_layout(t, uv, chosen);
    c.faces
        .into_par_iter()
        .map(|faces| {
            let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
            let (mut area, mut surface, mut flipped) = (0f64, 0f64, 0);
            let mut tris = vec![];
            for f in &faces {
                let r = m.face_range(*f as usize);
                r.clone().for_each(|c| (min, max) = (min.min(uv[c]), max.max(uv[c])));
                let a = face_uv_area(m, uv, *f);
                area += a.abs();
                flipped += (a < 0.0) as usize;
                for k in 1..r.len() - 1 {
                    let c = [r.start, r.start + k, r.start + k + 1];
                    let p = c.map(|c| m.positions[m.corner_verts[c] as usize] * size);
                    surface += ((p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5) as f64;
                    tris.push((p, c.map(|c| uv[c].as_dvec2())));
                }
            }
            let stretch = stretch(&tris, (surface / area.max(1e-30)).sqrt());
            Island { faces, min, max, area, surface, stretch, flipped }
        })
        .collect()
}
/// Signed area of a face in the layout.
fn face_uv_area(m: &Mesh, uv: &[Vec2], f: u32) -> f64 {
    let r = m.face_range(f as usize);
    let o = uv[r.start].as_dvec2();
    (r.start + 1..r.end - 1).map(|c| (uv[c].as_dvec2() - o).perp_dot(uv[c + 1].as_dvec2() - o) * 0.5).sum()
}
/// Mean of max(longest, 1 / shortest) stretch over the surface, after sizing the layout by `scale`.
fn stretch(tris: &[([Vec3; 3], [glam::DVec2; 3])], scale: f64) -> f64 {
    let (mut sum, mut total) = (0.0, 0.0);
    for (p, u) in tris {
        let Some(r) = Rest::new(*p) else { continue };
        let j = r.jacobian(u.map(|u| u * scale));
        let (big, small) = singular(j);
        sum += r.area * big.max(1.0 / small.max(1e-3)).min(1e3);
        total += r.area;
    }
    if total > 0.0 { sum / total } else { 1.0 }
}

/// Move, turn and size the UVs of faces about a point.
pub fn transform(m: &Mesh, uv: &mut [Vec2], faces: &[u32], translation: Vec2, angle: f32, scale: Vec2, pivot: Vec2) {
    let turn = Vec2::from_angle(angle);
    for f in faces {
        for u in &mut uv[m.face_range(*f as usize)] {
            *u = turn.rotate((*u - pivot) * scale) + pivot + translation;
        }
    }
}
/// Bounds of the UVs of faces.
pub fn bounds(m: &Mesh, uv: &[Vec2], faces: &[u32]) -> (Vec2, Vec2) {
    faces.iter().flat_map(|f| &uv[m.face_range(*f as usize)]).fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, u| (b.0.min(*u), b.1.max(*u)))
}
/// Give all islands the same texture density: size in the layout in proportion to size on the mesh.
/// The total area stays.
pub fn average_scale(t: &Topo, uv: &mut [Vec2], chosen: Option<&[bool]>, size: Vec3) -> usize {
    let list = islands(t, uv, chosen, size);
    let (a, s) = list.iter().fold((0.0, 0.0), |x, i| (x.0 + i.area, x.1 + i.surface));
    if a <= 0.0 || s <= 0.0 {
        return 0;
    }
    for i in &list {
        if i.area > 0.0 && i.surface > 0.0 {
            let k = ((i.surface / s) / (i.area / a)).sqrt() as f32;
            transform(t.m, uv, &i.faces, Vec2::ZERO, 0.0, Vec2::splat(k), (i.min + i.max) * 0.5);
        }
    }
    list.len()
}

#[cfg(test)]
mod tests;
