//! Filling flat outlines with triangles.

use genga_core::glam::{DVec2, DVec3, dvec2};
use genga_core::*;
use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2, Triangulation};
use std::collections::HashMap;

struct Site(Point2<f64>, u32);
impl HasPosition for Site {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.0
    }
}

pub(crate) struct Triangles {
    pub tris: Vec<[u32; 3]>,
    /// per triangle: inside the area enclosed by the edges (even-odd rule)
    pub inside: Vec<bool>,
}

/// Constrained Delaunay triangulation: all points, with every given edge kept. `None` when edges
/// cross each other. Triangles are counter-clockwise.
pub(crate) fn delaunay(points: &[DVec2], edges: &[[u32; 2]]) -> Option<Triangles> {
    if points.len() < 3 {
        return None;
    }
    // positions are unique inside spade: remember which point stands for its duplicates
    let mut first: HashMap<[u64; 2], u32> = HashMap::with_capacity(points.len());
    let mut slot = vec![0u32; points.len()];
    let mut sites: Vec<Site> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        // tiny values would be rejected
        let q = dvec2(if p.x.abs() < 1e-30 { 0.0 } else { p.x }, if p.y.abs() < 1e-30 { 0.0 } else { p.y });
        if !q.is_finite() {
            return None;
        }
        slot[i] = *first.entry([q.x.to_bits(), q.y.to_bits()]).or_insert_with(|| {
            sites.push(Site(Point2::new(q.x, q.y), i as u32));
            sites.len() as u32 - 1
        });
    }
    let mut times: HashMap<[u32; 2], u32> = HashMap::with_capacity(edges.len());
    let mut list = Vec::with_capacity(edges.len());
    for e in edges {
        let [a, b] = e.map(|v| slot[v as usize]);
        if a != b {
            let n = times.entry([a.min(b), a.max(b)]).or_insert(0);
            if *n == 0 {
                list.push([a as usize, b as usize]);
            }
            *n += 1;
        }
    }
    let mut crossed = false;
    let t: ConstrainedDelaunayTriangulation<Site> = ConstrainedDelaunayTriangulation::try_bulk_load_cdt(sites, list, |_| crossed = true).ok()?;
    if crossed {
        return None;
    }
    let n = t.num_all_faces();
    // faces have index 0 = outside; walk inwards, switching sides at every kept edge
    let mut side = vec![u8::MAX; n];
    side[0] = 0;
    let mut todo: Vec<u32> = vec![];
    for e in t.convex_hull() {
        // the hull runs with the outside on its left or right depending on the version: take both
        for d in [e, e.rev()] {
            if d.face().is_outer() {
                if let Some(f) = d.rev().face().as_inner() {
                    let i = f.fix().index();
                    if side[i] == u8::MAX {
                        side[i] = d.is_constraint_edge() as u8 & odd(&times, d.from().fix().index(), d.to().fix().index());
                        todo.push(i as u32);
                    }
                }
            }
        }
    }
    let faces: Vec<_> = t.inner_faces().collect();
    let mut at = vec![usize::MAX; n];
    faces.iter().enumerate().for_each(|(i, f)| at[f.fix().index()] = i);
    while let Some(i) = todo.pop() {
        let f = &faces[at[i as usize]];
        for e in f.adjacent_edges() {
            if let Some(o) = e.rev().face().as_inner() {
                let j = o.fix().index();
                if side[j] == u8::MAX {
                    side[j] = side[i as usize] ^ (e.is_constraint_edge() as u8 & odd(&times, e.from().fix().index(), e.to().fix().index()));
                    todo.push(j as u32);
                }
            }
        }
    }
    let tris = faces.iter().map(|f| f.vertices().map(|v| v.data().1)).collect();
    let inside = faces.iter().map(|f| side[f.fix().index()] == 1).collect();
    Some(Triangles { tris, inside })
}
fn odd(times: &HashMap<[u32; 2], u32>, a: usize, b: usize) -> u8 {
    (times.get(&[a.min(b) as u32, a.max(b) as u32]).copied().unwrap_or(1) & 1) as u8
}

/// Triangles inside closed outlines (outer ones and holes in any direction, not crossing), as
/// indices into the points of all outlines one after the other.
pub(crate) fn outlines(contours: &[&[DVec2]]) -> Option<Vec<[u32; 3]>> {
    let points: Vec<DVec2> = contours.iter().flat_map(|c| c.iter().copied()).collect();
    let mut edges = Vec::with_capacity(points.len());
    let mut s = 0;
    for c in contours {
        let n = c.len() as u32;
        edges.extend((0..n).map(|i| [s + i, s + (i + 1) % n]));
        s += n;
    }
    let t = delaunay(&points, &edges)?;
    Some(t.tris.iter().zip(&t.inside).filter(|(_, i)| **i).map(|(t, _)| *t).collect())
}

/// Like `Mesh::triangulate`, with well-shaped triangles in n-gons of any size.
pub fn triangles(m: &Mesh) -> (Vec<[u32; 3]>, Vec<u32>) {
    use rayon::prelude::*;
    if (0..m.face_count()).all(|f| m.face_range(f).len() <= 4) {
        return m.triangulate();
    }
    let parts: Vec<Vec<[u32; 3]>> = (0..m.face_count())
        .into_par_iter()
        .with_min_len(256)
        .map(|f| {
            let r = m.face_range(f);
            if r.len() > 4 {
                if let Some(t) = ngon(m, f) {
                    return t;
                }
            }
            // a mesh of this one face gives the same triangles as the whole mesh would
            let verts: Vec<Vec3> = m.face_verts(f).iter().map(|v| m.positions[*v as usize]).collect();
            let n = verts.len() as u32;
            let one = Mesh { positions: verts.into(), face_offsets: vec![0, n].into(), corner_verts: (0..n).collect(), ..Default::default() };
            one.triangulate().0.into_iter().map(|t| t.map(|c| c + r.start as u32)).collect()
        })
        .collect();
    let mut tris = Vec::with_capacity(m.tri_count());
    let mut face = Vec::with_capacity(m.tri_count());
    for (f, p) in parts.into_iter().enumerate() {
        tris.extend(p);
        face.resize(tris.len(), f as u32);
    }
    (tris, face)
}
fn ngon(m: &Mesh, f: usize) -> Option<Vec<[u32; 3]>> {
    let r = m.face_range(f);
    let axes = Plane::new(m.face_normal_raw(f).as_dvec3());
    let pts: Vec<DVec2> = m.corner_verts[r.clone()].iter().map(|v| axes.flat(m.positions[*v as usize].as_dvec3())).collect();
    let t = outlines(&[&pts])?;
    (t.len() + 2 == r.len()).then(|| t.into_iter().map(|t| t.map(|i| i + r.start as u32)).collect())
}

/// Two axes in a plane, so that `x cross y` is its normal.
#[derive(Clone, Copy)]
pub(crate) struct Plane {
    pub x: DVec3,
    pub y: DVec3,
}
impl Plane {
    pub fn new(normal: DVec3) -> Plane {
        let n = normal.normalize_or(DVec3::Z);
        let x = n.any_orthonormal_vector();
        Plane { x, y: n.cross(x) }
    }
    pub fn flat(&self, p: DVec3) -> DVec2 {
        dvec2(p.dot(self.x), p.dot(self.y))
    }
}

pub(crate) fn signed_area(c: &[DVec2]) -> f64 {
    (0..c.len()).map(|i| c[i].perp_dot(c[(i + 1) % c.len()])).sum::<f64>() * 0.5
}
pub(crate) fn contains(c: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for i in 0..c.len() {
        let (a, b) = (c[i], c[(i + 1) % c.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// Clean up arbitrary closed outlines: overlaps are united (`nonzero`) or cancel (even-odd),
/// crossings become points. Outer outlines come out counter-clockwise, holes clockwise; each shape
/// is one outer outline followed by its holes.
pub(crate) fn unite(contours: &[Vec<DVec2>], nonzero: bool) -> Vec<Vec<Vec<DVec2>>> {
    use i_overlay::{core::fill_rule::FillRule, float::simplify::SimplifyShape};
    let input: Vec<Vec<[f64; 2]>> = contours.iter().filter(|c| c.len() >= 3 && c.iter().all(|p| p.is_finite())).map(|c| c.iter().map(|p| p.to_array()).collect()).collect();
    if input.is_empty() {
        return vec![];
    }
    let out = input.simplify_shape(if nonzero { FillRule::NonZero } else { FillRule::EvenOdd });
    out.into_iter()
        .map(|s| {
            s.into_iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut c: Vec<DVec2> = c.into_iter().map(DVec2::from).collect();
                    if (signed_area(&c) > 0.0) != (i == 0) {
                        c.reverse();
                    }
                    c
                })
                .collect()
        })
        .collect()
}
/// Do any two outlines, or two sides of one outline, cross or touch?
pub(crate) fn is_clean(contours: &[Vec<DVec2>]) -> bool {
    // sweep over x: compare every side with those that overlap it
    let mut sides: Vec<(DVec2, DVec2, usize, usize, usize)> = vec![];
    for (k, c) in contours.iter().enumerate() {
        for i in 0..c.len() {
            sides.push((c[i], c[(i + 1) % c.len()], k, i, c.len()));
        }
    }
    sides.sort_by(|a, b| a.0.x.min(a.1.x).total_cmp(&b.0.x.min(b.1.x)));
    let mut open: Vec<usize> = vec![];
    for i in 0..sides.len() {
        let (a, b, k, n, len) = sides[i];
        let left = a.x.min(b.x);
        open.retain(|j| sides[*j].0.x.max(sides[*j].1.x) >= left);
        for &j in &open {
            let (c, d, l, m, _) = sides[j];
            if k == l && ((n + 1) % len == m || (m + 1) % len == n) {
                continue;
            }
            if a.y.max(b.y) < c.y.min(d.y) || c.y.max(d.y) < a.y.min(b.y) {
                continue;
            }
            let o = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
            if o(a, b, c) * o(a, b, d) <= 0.0 && o(c, d, a) * o(c, d, b) <= 0.0 {
                return false;
            }
        }
        open.push(i);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn area(p: &[DVec2], t: &[[u32; 3]]) -> f64 {
        t.iter().map(|t| { let q = t.map(|i| p[i as usize]); (q[1] - q[0]).perp_dot(q[2] - q[0]) * 0.5 }).sum()
    }
    fn square(c: f64, r: f64) -> Vec<DVec2> {
        vec![dvec2(c - r, c - r), dvec2(c + r, c - r), dvec2(c + r, c + r), dvec2(c - r, c + r)]
    }
    #[test]
    fn holes_islands_and_points_on_sides() {
        let mut outer = square(0.0, 3.0);
        outer.insert(1, dvec2(0.0, -3.0));
        let (hole, island) = (square(0.0, 2.0), square(0.0, 1.0));
        let t = outlines(&[&outer, &hole, &island]).unwrap();
        let all: Vec<DVec2> = [outer, hole, island].concat();
        assert!((area(&all, &t) - (36.0 - 16.0 + 4.0)).abs() < 1e-9);
        assert!(t.iter().any(|t| t.contains(&1)), "the extra point must be used");
        // crossing outlines are refused, `unite` repairs them
        let (a, b) = (square(0.0, 1.0), square(1.0, 1.0));
        assert!(outlines(&[&a, &b]).is_none() && !is_clean(&[a.clone(), b.clone()]) && is_clean(&[a.clone()]));
        let u = unite(&[a, b], true);
        assert_eq!((u.len(), u[0].len(), u[0][0].len()), (1, 1, 8));
        assert!((signed_area(&u[0][0]) - 7.0).abs() < 1e-6);
    }
    #[test]
    fn big_ngon() {
        let m = Primitive::Circle { vertices: 5000, radius: 1.0, fill: true }.build();
        let (t, f) = triangles(&m);
        assert_eq!((t.len(), f.len()), (4998, 4998));
        let a: f32 = t.iter().map(|t| { let q = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]); (q[1] - q[0]).cross(q[2] - q[0]).z * 0.5 }).sum();
        assert!((a - std::f32::consts::PI).abs() < 1e-3, "{a}");
    }
}
