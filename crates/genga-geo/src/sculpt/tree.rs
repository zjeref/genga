//! A tree of boxes over the faces of a mesh whose shape changes all the time: boxes are refitted, the
//! grouping stays.

use crate::topo::NONE;
use genga_core::*;
use rayon::prelude::*;

/// Where a ray or a search met the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub position: Vec3,
    pub normal: Vec3,
    pub face: u32,
    pub distance: f32,
}
const LEAF: usize = 64;

struct Node {
    bounds: Aabb,
    parent: u32,
    /// children, or `NONE` for leaves
    left: u32,
    right: u32,
    faces: (u32, u32),
    /// vertices that belong to this leaf (each to one leaf only)
    owned: (u32, u32),
}
pub struct Tree {
    nodes: Vec<Node>,
    faces: Vec<u32>,
    verts: Vec<u32>,
    leaf_of: Vec<u32>,
}
fn face_box(f: u32, p: &[Vec3], offsets: &[u32], corners: &[u32]) -> Aabb {
    Aabb::from_points(corners[offsets[f as usize] as usize..offsets[f as usize + 1] as usize].iter().map(|v| &p[*v as usize]))
}
impl Tree {
    pub fn new(p: &[Vec3], offsets: &[u32], corners: &[u32]) -> Tree {
        let n = offsets.len().saturating_sub(1);
        let mut items: Vec<(Vec3, u32)> = (0..n as u32).into_par_iter().map(|f| (face_box(f, p, offsets, corners).center(), f)).collect();
        // split in halves; ranges first, boxes afterwards
        fn split(items: &mut [(Vec3, u32)]) {
            if items.len() <= LEAF {
                return;
            }
            let s = Aabb::from_points(items.iter().map(|x| &x.0)).size();
            let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
            let mid = items.len() / 2;
            items.select_nth_unstable_by(mid, |a, b| a.0[axis].total_cmp(&b.0[axis]).then(a.1.cmp(&b.1)));
            let (l, r) = items.split_at_mut(mid);
            if l.len() > 4096 { rayon::join(|| split(l), || split(r)); } else { split(l); split(r); }
        }
        split(&mut items);
        let faces: Vec<u32> = items.iter().map(|x| x.1).collect();
        let mut t = Tree { nodes: vec![], faces, verts: vec![], leaf_of: vec![NONE; n] };
        let mut taken = vec![false; p.len()];
        if n > 0 {
            t.build(0, n, NONE, &mut taken, p, offsets, corners);
        }
        t
    }
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, a: usize, b: usize, parent: u32, taken: &mut [bool], p: &[Vec3], offsets: &[u32], corners: &[u32]) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(Node { bounds: Aabb::EMPTY, parent, left: NONE, right: NONE, faces: (a as u32, b as u32), owned: (0, 0) });
        if b - a <= LEAF {
            let from = self.verts.len() as u32;
            let mut bounds = Aabb::EMPTY;
            for i in a..b {
                let f = self.faces[i];
                self.leaf_of[f as usize] = id;
                bounds = bounds.union(&face_box(f, p, offsets, corners));
                for v in &corners[offsets[f as usize] as usize..offsets[f as usize + 1] as usize] {
                    if !std::mem::replace(&mut taken[*v as usize], true) {
                        self.verts.push(*v);
                    }
                }
            }
            let to = self.verts.len() as u32;
            let n = &mut self.nodes[id as usize];
            (n.bounds, n.owned) = (bounds, (from, to));
        } else {
            let mid = a + (b - a) / 2;
            let l = self.build(a, mid, id, taken, p, offsets, corners);
            let r = self.build(mid, b, id, taken, p, offsets, corners);
            let bounds = self.nodes[l as usize].bounds.union(&self.nodes[r as usize].bounds);
            let n = &mut self.nodes[id as usize];
            (n.left, n.right, n.bounds) = (l, r, bounds);
        }
        id
    }
    pub fn owned(&self, leaf: u32) -> &[u32] {
        let (a, b) = self.nodes[leaf as usize].owned;
        &self.verts[a as usize..b as usize]
    }
    /// Leaves whose box comes within `r` of `p`.
    pub fn within(&self, p: Vec3, r: f32) -> Vec<u32> {
        let mut out = vec![];
        let mut todo = if self.nodes.is_empty() { vec![] } else { vec![0u32] };
        while let Some(i) = todo.pop() {
            let n = &self.nodes[i as usize];
            if p.distance_squared(p.clamp(n.bounds.min, n.bounds.max)) > r * r {
                continue;
            }
            if n.left == NONE {
                out.push(i);
            } else {
                todo.extend([n.right, n.left]);
            }
        }
        out
    }
    /// These faces moved.
    pub fn follow(&mut self, faces: &[u32], p: &[Vec3], offsets: &[u32], corners: &[u32]) {
        let mut leaves: Vec<u32> = faces.iter().map(|f| self.leaf_of[*f as usize]).collect();
        leaves.sort_unstable();
        leaves.dedup();
        let boxes: Vec<Aabb> = super::map(&leaves, 256, |l| { let (a, b) = self.nodes[*l as usize].faces; self.faces[a as usize..b as usize].iter().fold(Aabb::EMPTY, |x, f| x.union(&face_box(*f, p, offsets, corners))) });
        leaves.iter().zip(boxes).for_each(|(l, b)| self.nodes[*l as usize].bounds = b);
        // parents have smaller numbers than their children: go down through them
        let mut up: std::collections::BinaryHeap<u32> = leaves.iter().map(|l| self.nodes[*l as usize].parent).filter(|x| *x != NONE).collect();
        let mut last = NONE;
        while let Some(i) = up.pop() {
            if i == last {
                continue;
            }
            last = i;
            let (l, r, parent) = { let n = &self.nodes[i as usize]; (n.left, n.right, n.parent) };
            self.nodes[i as usize].bounds = self.nodes[l as usize].bounds.union(&self.nodes[r as usize].bounds);
            if parent != NONE {
                up.push(parent);
            }
        }
    }
    pub fn ray(&self, o: Vec3, dir: Vec3, p: &[Vec3], offsets: &[u32], corners: &[u32]) -> Option<Hit> {
        let d = dir.try_normalize()?;
        let inv = d.recip();
        let enter = |b: &Aabb, limit: f32| {
            let (x, y) = ((b.min - o) * inv, (b.max - o) * inv);
            let (near, far) = (x.min(y).max_element().max(0.0), x.max(y).min_element());
            // axis-parallel rays give NaN on box faces: go in and look
            (!(near > far * 1.00001 + 1e-9) && !(near > limit)).then_some(near)
        };
        let mut best: Option<Hit> = None;
        let mut todo = vec![];
        if let Some(n) = self.nodes.first() {
            todo.extend(enter(&n.bounds, f32::INFINITY).map(|t| (t, 0u32)));
        }
        while let Some((t, i)) = todo.pop() {
            let limit = best.map_or(f32::INFINITY, |b| b.distance);
            if t > limit {
                continue;
            }
            let n = &self.nodes[i as usize];
            if n.left != NONE {
                let mut kids: Vec<(f32, u32)> = [n.left, n.right].into_iter().filter_map(|k| enter(&self.nodes[k as usize].bounds, limit).map(|t| (t, k))).collect();
                kids.sort_by(|a, b| b.0.total_cmp(&a.0));
                todo.extend(kids);
                continue;
            }
            for f in &self.faces[n.faces.0 as usize..n.faces.1 as usize] {
                let v = &corners[offsets[*f as usize] as usize..offsets[*f as usize + 1] as usize];
                let a = p[v[0] as usize];
                for w in v[1..].windows(2) {
                    let (e, g) = (p[w[0] as usize] - a, p[w[1] as usize] - a);
                    let h = d.cross(g);
                    let det = e.dot(h);
                    if det == 0.0 {
                        continue;
                    }
                    let s = o - a;
                    let u = s.dot(h) / det;
                    let q = s.cross(e);
                    let (x, t) = (d.dot(q) / det, g.dot(q) / det);
                    if u >= -1e-6 && x >= -1e-6 && u + x <= 1.0 + 1e-6 && t > 0.0 && best.is_none_or(|b| t < b.distance) {
                        best = Some(Hit { position: o + d * t, normal: e.cross(g).normalize_or(Vec3::Z), face: *f, distance: t });
                    }
                }
            }
        }
        best
    }
    pub fn nearest(&self, q: Vec3, p: &[Vec3], offsets: &[u32], corners: &[u32]) -> Option<Hit> {
        let far = |i: u32| { let b = &self.nodes[i as usize].bounds; q.distance_squared(q.clamp(b.min, b.max)) };
        let mut best: Option<Hit> = None;
        let mut todo = if self.nodes.is_empty() || !q.is_finite() { vec![] } else { vec![(far(0), 0u32)] };
        while let Some((d, i)) = todo.pop() {
            if best.is_some_and(|b| d > b.distance * b.distance) {
                continue;
            }
            let n = &self.nodes[i as usize];
            if n.left != NONE {
                let (l, r) = ((far(n.left), n.left), (far(n.right), n.right));
                todo.extend(if l.0 < r.0 { [r, l] } else { [l, r] });
                continue;
            }
            for f in &self.faces[n.faces.0 as usize..n.faces.1 as usize] {
                let v = &corners[offsets[*f as usize] as usize..offsets[*f as usize + 1] as usize];
                let a = p[v[0] as usize];
                for w in v[1..].windows(2) {
                    let (b, c) = (p[w[0] as usize], p[w[1] as usize]);
                    let x = crate::bvh::closest_on_triangle(q, [a, b, c]);
                    let d = x.distance(q);
                    if best.is_none_or(|b| d < b.distance) {
                        best = Some(Hit { position: x, normal: (b - a).cross(c - a).normalize_or(Vec3::Z), face: *f, distance: d });
                    }
                }
            }
        }
        best
    }
}
