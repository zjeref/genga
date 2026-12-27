//! What is under the mouse, inside a box or a drawn shape. Works on the data that is shown, with
//! rays and projected points; no detour over the graphics card.

use super::{draw::Prepared, nav::Eye, overlay::*};
use egui::{Pos2, Rect};
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub instance: u32,
    pub depth: f32,
    pub point: Vec3,
    /// towards the viewer
    pub normal: Vec3,
    pub triangle: u32,
}

/// Nearest triangle along a ray in the mesh's own space; depth in units of `d`.
pub fn ray_mesh(r: &RenderMesh, o: Vec3, d: Vec3) -> Option<(f32, u32)> {
    if !ray_box(&r.bounds, o, d) {
        return None;
    }
    r.indices
        .par_iter()
        .enumerate()
        .with_min_len(8192)
        .filter_map(|(i, t)| hit(o, d, &t.map(|v| r.positions[v as usize])).map(|z| (z, i as u32)))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
}
fn ray_box(b: &Aabb, o: Vec3, d: Vec3) -> bool {
    let pad = Vec3::splat(b.size().max_element() * 1e-4 + 1e-6);
    let inv = d.map(|x| if x.abs() < 1e-20 { 1e20f32.copysign(x) } else { 1.0 / x });
    let (p, q) = ((b.min - pad - o) * inv, (b.max + pad - o) * inv);
    p.max(q).min_element() >= p.min(q).max_element().max(0.0)
}
fn local(t: &Affine3A, o: Vec3, d: Vec3) -> (Vec3, Vec3) {
    let i = t.inverse();
    (i.transform_point3(o), i.transform_vector3(d))
}

/// Every surface along the ray, one hit per instance, nearest first.
pub fn surfaces(p: &Prepared, o: Vec3, d: Vec3, wanted: &(dyn Fn(&EvalInstance) -> bool + Sync)) -> Vec<Surface> {
    let mut v: Vec<Surface> = p
        .scene
        .instances
        .par_iter()
        .enumerate()
        .with_min_len(64)
        .filter_map(|(i, x)| {
            let (c, r) = p.ball(i);
            let away = c - o;
            if away.cross(d).length() > r * 1.001 + 1e-6 || away.dot(d) < -r || !wanted(x) {
                return None;
            }
            let (lo, ld) = local(&x.transform, o, d);
            let (depth, triangle) = ray_mesh(&x.mesh, lo, ld)?;
            let t = x.mesh.indices[triangle as usize].map(|v| x.transform.transform_point3(x.mesh.positions[v as usize]));
            let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(-d);
            Some(Surface { instance: i as u32, depth, point: o + d * depth, normal: if n.dot(d) > 0.0 { -n } else { n }, triangle })
        })
        .collect();
    v.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    v
}

// ---------------------------------------------------------------- shapes on the screen

#[derive(Clone, Debug)]
pub enum Shape2 {
    Box(Rect),
    Circle(Pos2, f32),
    Lasso(Vec<Pos2>),
}
impl Shape2 {
    pub fn bounds(&self) -> Rect {
        match self {
            Shape2::Box(r) => *r,
            Shape2::Circle(c, r) => Rect::from_center_size(*c, egui::vec2(r * 2.0, r * 2.0)),
            Shape2::Lasso(p) => Rect::from_points(p),
        }
    }
    pub fn contains(&self, p: Pos2) -> bool {
        match self {
            Shape2::Box(r) => r.contains(p),
            Shape2::Circle(c, r) => (p - *c).length_sq() <= r * r,
            Shape2::Lasso(v) => {
                let mut inside = false;
                for i in 0..v.len() {
                    let (a, b) = (v[i], v[(i + 1) % v.len()]);
                    if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                        inside = !inside;
                    }
                }
                inside
            }
        }
    }
    /// Does a line touch the shape?
    pub fn touches(&self, a: Pos2, b: Pos2) -> bool {
        if !self.bounds().intersects(Rect::from_two_pos(a, b)) {
            return false;
        }
        if self.contains(a) || self.contains(b) {
            return true;
        }
        match self {
            Shape2::Box(r) => {
                let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
                (0..4).any(|i| crosses(a, b, c[i], c[(i + 1) % 4]))
            }
            Shape2::Circle(c, r) => segment_2d(a, b, *c).0 <= *r,
            Shape2::Lasso(v) => (0..v.len()).any(|i| crosses(a, b, v[i], v[(i + 1) % v.len()])),
        }
    }
    fn some_point(&self) -> Pos2 {
        match self {
            Shape2::Lasso(v) => v.first().copied().unwrap_or_default(),
            s => s.bounds().center(),
        }
    }
    fn touches_triangle(&self, t: [Pos2; 3]) -> bool {
        (0..3).any(|i| self.touches(t[i], t[(i + 1) % 3])) || Shape2::Lasso(t.to_vec()).contains(self.some_point())
    }
}
fn crosses(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> bool {
    let s = |p: Pos2, q: Pos2, r: Pos2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    (s(a, b, c) > 0.0) != (s(a, b, d) > 0.0) && (s(c, d, a) > 0.0) != (s(c, d, b) > 0.0)
}

/// Objects with any part inside the shape.
pub fn objects_in(p: &Prepared, o: &Overlay, eye: &Eye, shape: &Shape2, wanted: &(dyn Fn(&EvalInstance) -> bool + Sync)) -> IndexSet<String> {
    let around = shape.bounds();
    let mut names: IndexSet<String> = p
        .scene
        .instances
        .par_iter()
        .enumerate()
        .with_min_len(64)
        .filter(|(i, x)| {
            let (c, r) = p.ball(*i);
            // quick answers by the box on the screen
            if !wanted(x) {
                return false;
            }
            if let Some((s, _)) = eye.project_depth(c) {
                let k = r / eye.point_size(c).max(1e-9) * 1.3;
                if (eye.pos - c).length() > r * 2.0 && !around.expand(k).contains(s) {
                    return false;
                }
            }
            let to = |v: &Vec3| eye.project(x.transform.transform_point3(*v));
            if x.mesh.positions.par_iter().with_min_len(4096).any(|v| to(v).is_some_and(|q| shape.contains(q))) {
                return true;
            }
            x.mesh.indices.par_iter().with_min_len(4096).any(|t| {
                let [Some(a), Some(b), Some(c)] = t.map(|v| to(&x.mesh.positions[v as usize])) else { return false };
                shape.touches_triangle([a, b, c])
            })
        })
        .map(|(_, x)| x.object.to_string())
        .collect::<Vec<_>>()
        .into_iter()
        .collect();
    for (a, b, w) in &o.picks {
        if let Who::Object(n) = &o.who[*w as usize] {
            if names.contains(n) {
                continue;
            }
            if let (Some(a), Some(b)) = (eye.project(*a), eye.project(*b)) {
                if shape.touches(a, b) {
                    names.insert(n.clone());
                }
            }
        }
    }
    names
}

// ---------------------------------------------------------------- parts of a mesh

/// A mesh seen from a view, ready for questions about its vertices, edges and faces.
pub struct MeshView<'a> {
    pub mesh: &'a Mesh,
    pub to_world: Affine3A,
    pub eye: &'a Eye,
    /// hides what is behind its faces; `None` = X-ray
    pub bvh: Option<Arc<MeshBvh>>,
    pub hidden: Hidden<'a>,
}
pub use genga_geo::edit::Hidden;

impl MeshView<'_> {
    fn world(&self, p: Vec3) -> Vec3 {
        self.to_world.transform_point3(p)
    }
    /// Nothing in front of this point of the mesh (world space)?
    fn in_sight(&self, p: Vec3) -> bool {
        let Some(b) = &self.bvh else { return true };
        let v = self.eye.to_viewer(p);
        let far = if self.eye.ortho { 1e6 } else { (self.eye.pos - p).length() };
        // start a little in front of the surface, by how large a pixel is there
        let skip = (self.eye.point_size(p) * 0.7).max(if self.eye.ortho { p.length() } else { far } * 1e-5).min(far * 0.5);
        let (o, d) = local(&self.to_world, p + v * skip, v);
        b.ray(o, d, far - skip).is_none()
    }
    pub fn vert(&self, m: Pos2, reach: f32) -> Option<(u32, f32)> {
        let mut near: Vec<(f32, u32, Vec3)> = self
            .mesh
            .positions
            .par_iter()
            .enumerate()
            .with_min_len(4096)
            .filter_map(|(i, p)| {
                let w = self.world(*p);
                let d = (self.eye.project(w)? - m).length();
                (d <= reach && !self.hidden.vert(i)).then_some((d, i as u32, w))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().take(400).find(|x| self.in_sight(x.2)).map(|x| (x.1, x.0))
    }
    pub fn edge(&self, m: Pos2, reach: f32) -> Option<(u32, f32)> {
        let at = self.screen();
        let mut near: Vec<(f32, u32, f32)> = self
            .mesh
            .edges
            .par_iter()
            .enumerate()
            .with_min_len(4096)
            .filter_map(|(i, e)| {
                let (a, b) = (at[e[0] as usize]?, at[e[1] as usize]?);
                let (d, t) = segment_2d(a, b, m);
                (d <= reach && !self.hidden.edge(i)).then_some((d, i as u32, t))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter()
            .take(400)
            .find(|x| {
                let e = self.mesh.edges[x.1 as usize];
                let (a, b) = (self.world(self.mesh.positions[e[0] as usize]), self.world(self.mesh.positions[e[1] as usize]));
                self.in_sight(a.lerp(b, x.2.clamp(0.02, 0.98)))
            })
            .map(|x| (x.1, x.0))
    }
    /// The face under the mouse with the place hit; in X-ray the one whose middle is nearest.
    pub fn face(&self, m: Pos2) -> Option<(u32, Vec3)> {
        if self.bvh.is_none() {
            return (0..self.mesh.face_count())
                .into_par_iter()
                .with_min_len(4096)
                .filter(|f| !self.hidden.face(*f))
                .filter_map(|f| {
                    let c = self.world(self.mesh.face_center(f));
                    Some(((self.eye.project(c)? - m).length(), f as u32, c))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|x| x.0 < 75.0)
                .map(|x| (x.1, x.2));
        }
        self.surface(m).map(|h| (h.0, h.1))
    }
    /// Face, point and normal under the mouse, all in the world.
    pub fn surface(&self, m: Pos2) -> Option<(u32, Vec3, Vec3)> {
        let (o, d) = self.eye.ray(m);
        let (lo, ld) = local(&self.to_world, o, d);
        let b = self.bvh.as_ref()?;
        let (mut o2, mut n) = (lo, 0);
        loop {
            let h = b.ray(o2, ld, f32::INFINITY)?;
            if !self.hidden.face(h.face as usize) || n > 1000 {
                let nrm = self.to_world.matrix3.inverse().transpose() * glam::Vec3A::from(h.normal);
                let nrm = Vec3::from(nrm).normalize_or(-d);
                return Some((h.face, self.world(h.position), if nrm.dot(d) > 0.0 { -nrm } else { nrm }));
            }
            n += 1;
            o2 = h.position + ld * (1e-5 * (h.position.length() + 1.0) / ld.length().max(1e-9));
        }
    }
    pub fn screen(&self) -> Vec<Option<Pos2>> {
        self.mesh.positions.par_iter().with_min_len(4096).map(|p| self.eye.project(self.world(*p))).collect()
    }
    pub fn verts_in(&self, s: &Shape2) -> Vec<bool> {
        self.mesh.positions.par_iter().enumerate().with_min_len(1024).map(|(i, p)| {
            let w = self.world(*p);
            !self.hidden.vert(i) && self.eye.project(w).is_some_and(|q| s.contains(q)) && self.in_sight(w)
        }).collect()
    }
    /// Edges completely inside; when there are none, those that touch the shape.
    pub fn edges_in(&self, s: &Shape2, touching: bool) -> Vec<bool> {
        let at = self.screen();
        let sight = |e: &[u32; 2]| {
            let [a, b] = e.map(|v| self.world(self.mesh.positions[v as usize]));
            self.in_sight(a.lerp(b, 0.5)) || self.in_sight(a.lerp(b, 0.05)) || self.in_sight(a.lerp(b, 0.95))
        };
        let run = |all: bool| -> Vec<bool> {
            self.mesh.edges.par_iter().enumerate().with_min_len(1024).map(|(i, e)| {
                let (Some(a), Some(b)) = (at[e[0] as usize], at[e[1] as usize]) else { return false };
                !self.hidden.edge(i) && (if all { s.contains(a) && s.contains(b) } else { s.touches(a, b) }) && sight(e)
            }).collect()
        };
        if touching {
            return run(false);
        }
        let v = run(true);
        if v.contains(&true) { v } else { run(false) }
    }
    pub fn faces_in(&self, s: &Shape2) -> Vec<bool> {
        let at = self.screen();
        let m = self.mesh;
        (0..m.face_count())
            .into_par_iter()
            .with_min_len(512)
            .map(|f| {
                if self.hidden.face(f) {
                    return false;
                }
                let c = self.world(m.face_center(f));
                if self.bvh.is_none() {
                    return self.eye.project(c).is_some_and(|q| s.contains(q));
                }
                let v = m.face_verts(f);
                let n = v.len();
                let on = (0..n).any(|i| matches!((at[v[i] as usize], at[v[(i + 1) % n] as usize]), (Some(a), Some(b)) if s.touches(a, b)))
                    || Shape2::Lasso(v.iter().filter_map(|i| at[*i as usize]).collect()).contains(s.some_point());
                on && (self.in_sight(c) || v.iter().any(|i| self.in_sight(self.world(m.positions[*i as usize]).lerp(c, 0.1))))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2 as v2};
    #[test]
    fn shapes_know_what_touches_them() {
        let b = Shape2::Box(Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0)));
        assert!(b.touches(pos2(0.0, 15.0), pos2(30.0, 15.0)) && !b.touches(pos2(0.0, 0.0), pos2(30.0, 5.0)));
        assert!(b.touches_triangle([pos2(-100.0, -100.0), pos2(200.0, -100.0), pos2(0.0, 300.0)]), "the shape lies inside the triangle");
        let c = Shape2::Circle(pos2(0.0, 0.0), 5.0);
        assert!(c.touches(pos2(-10.0, 4.0), pos2(10.0, 4.0)) && !c.touches(pos2(-10.0, 6.0), pos2(10.0, 6.0)));
        let l = Shape2::Lasso(vec![pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(5.0, 2.0), pos2(0.0, 10.0)]);
        assert!(l.contains(pos2(1.0, 5.0)) && !l.contains(pos2(5.0, 6.0)));
    }
    #[test]
    fn only_the_near_side_of_a_cube_is_in_sight() {
        let m = Primitive::Cube { size: 2.0 }.build();
        let area = Rect::from_min_size(pos2(0.0, 0.0), v2(800.0, 600.0));
        let bvh = Arc::new(MeshBvh::new(&m));
        for ortho in [true, false] {
            let eye = Eye::of(&super::super::nav::Nav { ortho, ..Default::default() }, area, None, (1, 1), 5.0);
            let view = |x: bool| MeshView { mesh: &m, to_world: Affine3A::IDENTITY, eye: &eye, bvh: (!x).then(|| bvh.clone()), hidden: Hidden::default() };
            let all = Shape2::Box(area);
            let n = |v: Vec<bool>| v.iter().filter(|x| **x).count();
            assert_eq!((n(view(false).verts_in(&all)), n(view(true).verts_in(&all))), (7, 8));
            assert_eq!((n(view(false).edges_in(&all, false)), n(view(true).edges_in(&all, false))), (9, 12));
            assert_eq!((n(view(false).faces_in(&all)), n(view(true).faces_in(&all))), (3, 6));
            let top = eye.project(vec3(0.0, 0.0, 1.0)).unwrap();
            let (f, p) = view(false).face(top).unwrap();
            assert!(m.face_verts(f as usize).iter().all(|v| m.positions[*v as usize].z == 1.0) && p.abs_diff_eq(Vec3::Z, 0.01));
        }
    }
}
