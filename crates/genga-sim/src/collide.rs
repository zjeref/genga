//! Moving triangle meshes that cloth and particles touch.

use crate::ColliderInput;
use genga_core::*;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// leaf: first triangle; inner: index of the right child (the left one follows directly)
    at: u32,
    /// 0 = inner node
    count: u32,
}
const LEAF: usize = 4;

/// Triangles over welded vertices, in the order of the tree built over them.
struct Topology {
    tris: Vec<[u32; 3]>,
    nodes: Vec<Node>,
    verts: usize,
    closed: bool,
}
/// One collider during one frame.
pub(crate) struct Shell {
    topo: Arc<Topology>,
    /// world positions at the beginning and the end of the frame
    a: Arc<Vec<Vec3>>,
    b: Arc<Vec<Vec3>>,
    /// boxes around the whole movement
    nodes: Arc<Vec<Node>>,
    /// longest way a vertex goes in this frame
    pub travel: f32,
    pub thickness: f32,
    pub friction: f32,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Near {
    pub tri: u32,
    /// weights of the triangle's corners at the nearest point
    pub at: Vec3,
    pub distance: f32,
    /// +1 in front of the triangle, -1 behind it
    pub side: f32,
    /// from the surface to the point
    pub normal: Vec3,
}

/// Keeps trees and unmoved colliders from frame to frame.
#[derive(Default)]
pub(crate) struct Colliders {
    topologies: HashMap<(u64, usize), Arc<Topology>>,
    pub shells: Vec<Shell>,
    /// frame at the end of which `shells` stand, and what they were made from
    now: Option<(i32, Vec<(ColliderInput, Arc<Vec<Vec3>>)>)>,
}
impl Colliders {
    /// Frame at whose end the colliders stand.
    pub fn frame(&self) -> Option<i32> {
        self.now.as_ref().map(|n| n.0)
    }
    /// Forget the movement: the colliders stand still at frame `k`.
    pub fn set(&mut self, k: i32, list: &[ColliderInput], origin: Vec3) {
        self.now = None;
        self.advance(k, list, origin);
    }
    /// Move on to frame `k`; `shells` then describe the way from the frame before.
    pub fn advance(&mut self, k: i32, list: &[ColliderInput], origin: Vec3) {
        let before = self.now.take().map(|n| n.1).unwrap_or_default();
        let old = std::mem::take(&mut self.shells);
        let mut now = vec![];
        let list: Vec<&ColliderInput> = list.iter().filter(|c| c.transform.is_finite() && !c.mesh.indices.is_empty()).collect();
        // a collider that appears or disappears makes all of them start again without movement
        let same = before.len() == list.len();
        for (i, c) in list.into_iter().enumerate() {
            let topo = self.topologies.entry((c.mesh.topology, c.mesh.indices.id())).or_insert_with(|| Arc::new(Topology::new(&c.mesh))).clone();
            let was = before.get(i).filter(|_| same);
            let still = was.is_some_and(|w| w.0.transform == c.transform && w.0.mesh.positions.ptr_eq(&c.mesh.positions));
            let b = if still { was.unwrap().1.clone() } else { Arc::new(topo.world(c, origin)) };
            let a = was.map_or(&b, |w| &w.1);
            let a = if a.len() == b.len() { a.clone() } else { b.clone() };
            // standing for a second frame: the tree of the last one still fits
            let keep = old.get(i).filter(|o| still && o.travel == 0.0 && Arc::ptr_eq(&o.b, &b));
            let (nodes, travel) = match keep {
                Some(o) => (o.nodes.clone(), 0.0),
                None => (Arc::new(topo.refit(&a, &b)), if still { 0.0 } else { a.iter().zip(&*b).map(|(a, b)| a.distance_squared(*b)).fold(0.0, f32::max).sqrt() }),
            };
            now.push((c.clone(), b.clone()));
            self.shells.push(Shell { topo, a, b, nodes, travel, thickness: c.thickness.max(0.0), friction: c.friction.max(0.0) });
        }
        self.now = Some((k, now));
    }
}

impl Topology {
    fn new(m: &RenderMesh) -> Topology {
        let weld = m.vert_source.len() == m.positions.len();
        let verts = if weld { m.vert_source.iter().max().map_or(0, |v| *v as usize + 1) } else { m.positions.len() };
        let mut tris: Vec<[u32; 3]> = m.indices.iter().map(|t| t.map(|i| if weld { m.vert_source[i as usize] } else { i })).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
        // closed: every edge is used once in each direction
        let mut e: Vec<u64> = tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b) as u64) << 33 | (a.max(b) as u64) << 1 | (a > b) as u64).collect();
        e.par_sort_unstable();
        let closed = !e.is_empty() && e.len() % 2 == 0 && e.chunks_exact(2).all(|c| c[0] ^ 1 == c[1]) && e.windows(3).all(|w| w[0] >> 1 != w[2] >> 1);
        let mut p = vec![Vec3::ZERO; verts];
        for (i, q) in m.positions.iter().enumerate() {
            p[if weld { m.vert_source[i] as usize } else { i }] = *q;
        }
        fn count(n: usize) -> usize {
            if n <= LEAF { 1 } else { 1 + count(n / 2) + count(n - n / 2) }
        }
        let mut nodes = vec![Node { min: Vec3::ZERO, max: Vec3::ZERO, at: 0, count: 0 }; if tris.is_empty() { 0 } else { count(tris.len()) }];
        fn build(nodes: &mut [Node], tris: &mut [[u32; 3]], p: &[Vec3], base: u32, me: u32) {
            if tris.len() <= LEAF {
                (nodes[0].at, nodes[0].count) = (base, tris.len() as u32);
                return;
            }
            let c = |t: &[u32; 3]| p[t[0] as usize] + p[t[1] as usize] + p[t[2] as usize];
            let mut b = Aabb::EMPTY;
            tris.iter().for_each(|t| b.add(c(t)));
            let s = b.size();
            let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
            let m = tris.len() / 2;
            tris.select_nth_unstable_by(m, |a, b| c(a)[axis].total_cmp(&c(b)[axis]).then_with(|| a.cmp(b)));
            let (tl, tr) = tris.split_at_mut(m);
            let nl = count(m);
            (nodes[0].at, nodes[0].count) = (me + 1 + nl as u32, 0);
            let (l, r) = nodes[1..].split_at_mut(nl);
            let mut go = || build(l, tl, p, base, me + 1);
            if tr.len() > 8192 {
                rayon::join(go, || build(r, tr, p, base + m as u32, me + 1 + nl as u32));
            } else {
                go();
                build(r, tr, p, base + m as u32, me + 1 + nl as u32);
            }
        }
        if !tris.is_empty() {
            build(&mut nodes, &mut tris, &p, 0, 0);
        }
        Topology { tris, nodes, verts, closed }
    }
    fn world(&self, c: &ColliderInput, origin: Vec3) -> Vec<Vec3> {
        let mut t = c.transform;
        t.translation -= Vec3A::from(origin);
        let m = &c.mesh;
        let mut p = vec![Vec3::ZERO; self.verts];
        if m.vert_source.len() == m.positions.len() {
            for (s, q) in m.vert_source.iter().zip(&m.positions) {
                p[*s as usize] = t.transform_point3(*q);
            }
        } else {
            p.iter_mut().zip(&m.positions).for_each(|(p, q)| *p = t.transform_point3(*q));
        }
        p.iter_mut().filter(|p| !p.is_finite()).for_each(|p| *p = Vec3::splat(1e9));
        p
    }
    fn refit(&self, a: &[Vec3], b: &[Vec3]) -> Vec<Node> {
        let mut n = self.nodes.clone();
        for i in (0..n.len()).rev() {
            let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            if n[i].count > 0 {
                for v in self.tris[n[i].at as usize..(n[i].at + n[i].count) as usize].iter().flatten() {
                    let (p, q) = (a[*v as usize], b[*v as usize]);
                    lo = lo.min(p).min(q);
                    hi = hi.max(p).max(q);
                }
            } else {
                for c in [i + 1, n[i].at as usize] {
                    lo = lo.min(n[c].min);
                    hi = hi.max(n[c].max);
                }
            }
            (n[i].min, n[i].max) = (lo, hi);
        }
        n
    }
}

impl Shell {
    pub fn closed(&self) -> bool {
        self.topo.closed
    }
    /// Can anything in the box be nearer than `r` during this frame?
    pub fn reaches(&self, b: &Aabb, r: f32) -> bool {
        self.nodes.first().is_some_and(|n| (0..3).all(|a| b.min[a] - r <= n.max[a] && b.max[a] + r >= n.min[a]))
    }
    /// Is the point in the box around the shell?
    pub fn around(&self, p: Vec3) -> bool {
        self.nodes.first().is_some_and(|n| p.cmpge(n.min).all() && p.cmple(n.max).all())
    }
    /// Distance to one triangle at time `s`.
    pub fn distance(&self, tri: u32, p: Vec3, s: f32) -> f32 {
        let c = self.tri(tri, s);
        let w = nearest_on_triangle(p, c);
        p.distance(c[0] * w.x + c[1] * w.y + c[2] * w.z)
    }
    /// Corners of a triangle at time `s` (0..1 within the frame).
    pub fn tri(&self, t: u32, s: f32) -> [Vec3; 3] {
        let t = self.topo.tris[t as usize];
        if self.travel == 0.0 { t.map(|v| self.a[v as usize]) } else { t.map(|v| self.a[v as usize].lerp(self.b[v as usize], s)) }
    }
    /// Where the surface point goes during the part `ds` of the frame.
    pub fn moved(&self, n: &Near, ds: f32) -> Vec3 {
        if self.travel == 0.0 {
            return Vec3::ZERO;
        }
        let t = self.topo.tris[n.tri as usize];
        (0..3).map(|k| (self.b[t[k] as usize] - self.a[t[k] as usize]) * n.at[k]).sum::<Vec3>() * ds
    }
    fn walk(&self, limit: f32, cost: impl Fn(&Node) -> f32, mut leaf: impl FnMut(u32) -> f32) {
        let nodes = &self.nodes;
        if nodes.is_empty() {
            return;
        }
        let mut limit = limit;
        let mut stack = [(0.0f32, 0u32); 64];
        let mut top = 1;
        stack[0] = (cost(&nodes[0]), 0);
        while top > 0 {
            top -= 1;
            let (c, i) = stack[top];
            if !(c <= limit) {
                continue;
            }
            let n = &nodes[i as usize];
            if n.count > 0 {
                for t in n.at..n.at + n.count {
                    limit = leaf(t);
                }
                continue;
            }
            let (l, r) = ((cost(&nodes[i as usize + 1]), i + 1), (cost(&nodes[n.at as usize]), n.at));
            let (first, second) = if l.0 <= r.0 { (l, r) } else { (r, l) };
            (stack[top], stack[top + 1]) = (second, first);
            top += 2;
        }
    }
    /// Nearest point of the surface at time `s`, not farther than `max`.
    pub fn nearest(&self, p: Vec3, s: f32, max: f32) -> Option<Near> {
        let mut best: Option<(f32, f32, u32, Vec3)> = None; // distance^2, how squarely it is faced, triangle, weights
        self.walk(max * max, |n| (p - p.clamp(n.min, n.max)).length_squared(), |t| {
            let c = self.tri(t, s);
            let w = nearest_on_triangle(p, c);
            let d = p - (c[0] * w.x + c[1] * w.y + c[2] * w.z);
            let d2 = d.length_squared();
            let limit = best.map_or(max * max, |b| b.0);
            if d2 <= limit * 1.0002 {
                // at an edge or corner several triangles are equally near; the one that is seen most
                // squarely knows which side is outside
                let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
                let facing = d.dot(n).abs();
                let tie = best.is_some_and(|b| d2 >= b.0 * 0.9998);
                if !tie || facing > best.unwrap().1 {
                    best = Some((if tie { d2.min(limit) } else { d2 }, facing, t, w));
                }
            }
            best.map_or(max * max, |b| b.0 * 1.0002)
        });
        best.filter(|b| b.0 <= max * max).map(|(_, _, tri, at)| Self::near(p, self.tri(tri, s), tri, at))
    }
    /// Is the point farther than `apart` from the plane of a triangle, on that side of it? Quick to tell.
    pub fn clear(&self, tri: u32, p: Vec3, s: f32, side: f32, apart: f32) -> bool {
        let c = self.tri(tri, s);
        let n = (c[1] - c[0]).cross(c[2] - c[0]);
        let d = (p - c[0]).dot(n) * side;
        d > 0.0 && d * d > apart * apart * n.length_squared()
    }
    /// The same triangle again after things moved.
    pub fn again(&self, n: &Near, p: Vec3, s: f32) -> Near {
        let c = self.tri(n.tri, s);
        Self::near(p, c, n.tri, nearest_on_triangle(p, c))
    }
    fn near(p: Vec3, c: [Vec3; 3], tri: u32, at: Vec3) -> Near {
        let d = p - (c[0] * at.x + c[1] * at.y + c[2] * at.z);
        let face = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or(Vec3::Z);
        let side = if d.dot(face) >= 0.0 { 1.0 } else { -1.0 };
        let distance = d.length();
        // touching: the difference has no direction worth trusting
        let normal = if distance > 1e-5 { d / distance } else { face * side };
        Near { tri, at, distance, side, normal }
    }
    /// First triangle a point crosses on its way from `p` to `q`, with the triangles where they are at
    /// time `s`; returns how far it gets (0..1).
    pub fn crossing(&self, p: Vec3, q: Vec3, s: f32) -> Option<(f32, Near)> {
        let d = q - p;
        let inv = d.map(|d| if d.abs() < 1e-20 { 1e20f32.copysign(d) } else { 1.0 / d });
        let mut best: Option<(f32, u32, Vec3)> = None;
        self.walk(1.0, |n| {
            let (a, c) = ((n.min - p) * inv, (n.max - p) * inv);
            let (near, far) = (a.min(c).max_element().max(0.0), a.max(c).min_element());
            if near <= far + 1e-6 { near } else { f32::INFINITY }
        }, |t| {
            let c = self.tri(t, s);
            let (e1, e2) = (c[1] - c[0], c[2] - c[0]);
            let pv = d.cross(e2);
            let det = e1.dot(pv);
            if det != 0.0 {
                let (id, tv) = (1.0 / det, p - c[0]);
                let u = tv.dot(pv) * id;
                let qv = tv.cross(e1);
                let (v, k) = (d.dot(qv) * id, e2.dot(qv) * id);
                if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 && k >= 0.0 && k <= best.map_or(1.0, |b| b.0) {
                    best = Some((k, t, vec3(1.0 - u - v, u, v)));
                }
            }
            best.map_or(1.0, |b| b.0)
        });
        best.map(|(k, tri, at)| {
            let c = self.tri(tri, s);
            let face = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or(Vec3::Z);
            let side = if d.dot(face) <= 0.0 { 1.0 } else { -1.0 };
            (k, Near { tri, at, distance: 0.0, side, normal: face * side })
        })
    }
    #[cfg(test)]
    pub fn contains(&self, p: Vec3, s: f32) -> bool {
        self.closed() && self.nearest(p, s, f32::MAX.sqrt()).is_some_and(|n| n.side < 0.0)
    }
}

/// Weights of the corners at the point of a triangle nearest to `p` (Ericson, Real-Time Collision
/// Detection).
pub(crate) fn nearest_on_triangle(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return Vec3::X;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return Vec3::Y;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return vec3(1.0 - v, v, 0.0);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return Vec3::Z;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return vec3(1.0 - w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return vec3(0.0, 1.0 - w, w);
    }
    let sum = va + vb + vc;
    if sum == 0.0 { Vec3::X } else { vec3(va, vb, vc) / sum }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shell(name: &str, from: Affine3A, to: Affine3A) -> Colliders {
        let mesh = RenderMesh::from_mesh(&Primitive::from_name(name).unwrap().build()).shared();
        let at = |transform| [ColliderInput { mesh: mesh.clone(), transform, thickness: 0.0, friction: 0.5 }];
        let mut c = Colliders::default();
        c.set(0, &at(from), Vec3::ZERO);
        c.advance(1, &at(to), Vec3::ZERO);
        c
    }
    #[test]
    fn nearest_and_inside_match_a_cube() {
        let c = shell("cube", Affine3A::IDENTITY, Affine3A::IDENTITY);
        let s = &c.shells[0];
        assert!(s.closed() && s.travel == 0.0);
        let mut r = Rng::new(5);
        for _ in 0..3000 {
            let p = vec3(r.range(-2.0, 2.0), r.range(-2.0, 2.0), r.range(-2.0, 2.0));
            let q = p.abs() - Vec3::ONE;
            let signed = q.max(Vec3::ZERO).length() + q.max_element().min(0.0);
            let n = s.nearest(p, 0.5, 10.0).unwrap();
            assert!((n.distance * n.side - signed).abs() < 1e-4, "{p}: {} {} {signed}", n.distance, n.side);
            assert_eq!(s.contains(p, 0.0), signed < 0.0, "{p}");
            assert_eq!(s.nearest(p, 0.0, signed.abs() * 0.99).is_none(), true);
        }
    }
    #[test]
    fn moving_plane_is_met_where_it_is() {
        let c = shell("plane", Affine3A::IDENTITY, Affine3A::from_translation(vec3(0.0, 0.0, 1.0)));
        let s = &c.shells[0];
        assert!(!s.closed() && (s.travel - 1.0).abs() < 1e-6);
        let n = s.nearest(vec3(0.2, 0.1, 1.0), 0.25, 5.0).unwrap();
        assert!((n.distance - 0.75).abs() < 1e-6 && n.side == 1.0);
        assert!(s.moved(&n, 0.5).abs_diff_eq(vec3(0.0, 0.0, 0.5), 1e-6));
        let (k, hit) = s.crossing(vec3(0.0, 0.3, 2.0), vec3(0.0, 0.3, 0.0), 0.5).unwrap();
        assert!((k - 0.75).abs() < 1e-5 && hit.normal.z > 0.99);
        assert!(s.crossing(vec3(3.0, 0.3, 2.0), vec3(3.0, 0.3, 0.0), 0.5).is_none());
    }
    #[test]
    fn a_big_sphere_finds_the_same_as_a_plain_search() {
        let c = shell("torus", Affine3A::IDENTITY, Affine3A::IDENTITY);
        let s = &c.shells[0];
        let mut r = Rng::new(9);
        for _ in 0..300 {
            let p = r.unit_vec3() * r.range(0.0, 2.0);
            let plain = (0..s.topo.tris.len() as u32).map(|t| s.again(&Near { tri: t, at: Vec3::X, distance: 0.0, side: 1.0, normal: Vec3::Z }, p, 0.0).distance).fold(f32::INFINITY, f32::min);
            assert!((s.nearest(p, 0.0, 10.0).unwrap().distance - plain).abs() < 1e-5 + plain * 2e-4);
        }
    }
}
