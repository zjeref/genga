//! Which parts of a cloth are close to other parts of it.
//!
//! A tree over the triangles, made once at rest. Two ideas keep the search short: boxes that are apart
//! have nothing to do with each other, and a piece whose faces all look roughly the same way cannot
//! touch itself (Volino & Magnenat-Thalmann).

use crate::collide::nearest_on_triangle;
use genga_core::*;
use rayon::prelude::*;
use std::ops::Range;

const LEAF: usize = 4;
/// Half the angle, in radians, below which a piece counts as smooth.
const SMOOTH: f32 = 1.2;

/// A vertex close to a triangle of the same cloth.
#[derive(Clone, Copy)]
pub(crate) struct Fold {
    pub vert: u32,
    pub tri: u32,
    pub side: f32,
}
#[derive(Clone)]
struct Node {
    /// second child; 0 = leaf. The first one is the next node
    right: u32,
    tris: Range<u32>,
    /// leaf: vertices it looks after, each vertex belongs to one leaf
    verts: Range<u32>,
    rest: Aabb,
}
/// A node at this moment.
#[derive(Clone, Copy)]
struct Now {
    b: Aabb,
    /// mean direction of the faces, and how far they deviate from it
    axis: Vec3,
    spread: f32,
    speed: f32,
}
pub(crate) struct Tree {
    nodes: Vec<Node>,
    /// triangle numbers and vertices in tree order
    tris: Vec<u32>,
    verts: Vec<u32>,
}
pub(crate) struct Search<'a> {
    pub tris: &'a [[u32; 3]],
    pub rest: &'a [Vec3],
    pub x: &'a [Vec3],
    pub v: &'a [Vec3],
    pub thick: f32,
    /// closer than this at rest: neighbours, which are always close
    pub family: f32,
    /// seconds until the next look
    pub span: f32,
}

impl Tree {
    pub fn new(tris: &[[u32; 3]], x: &[Vec3]) -> Tree {
        let mut t = Tree { nodes: vec![], tris: (0..tris.len() as u32).collect(), verts: vec![] };
        let mid: Vec<Vec3> = tris.iter().map(|t| (x[t[0] as usize] + x[t[1] as usize] + x[t[2] as usize]) / 3.0).collect();
        let mut taken = vec![false; x.len()];
        if !tris.is_empty() {
            let mut order = std::mem::take(&mut t.tris);
            t.build(&mut order, 0, tris, x, &mid, &mut taken);
            t.tris = order;
        }
        t
    }
    fn build(&mut self, order: &mut [u32], base: u32, tris: &[[u32; 3]], x: &[Vec3], mid: &[Vec3], taken: &mut [bool]) {
        let me = self.nodes.len();
        let rest = order.iter().flat_map(|t| tris[*t as usize]).fold(Aabb::EMPTY, |mut b, v| { b.add(x[v as usize]); b });
        let first = self.verts.len() as u32;
        self.nodes.push(Node { right: 0, tris: base..base + order.len() as u32, verts: first..first, rest });
        if order.len() <= LEAF {
            for v in order.iter().flat_map(|t| tris[*t as usize]) {
                if !std::mem::replace(&mut taken[v as usize], true) {
                    self.verts.push(v);
                }
            }
        } else {
            let s = rest.size();
            let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
            let m = order.len() / 2;
            order.select_nth_unstable_by(m, |a, b| mid[*a as usize][axis].total_cmp(&mid[*b as usize][axis]).then(a.cmp(b)));
            let (l, r) = order.split_at_mut(m);
            self.build(l, base, tris, x, mid, taken);
            self.nodes[me].right = self.nodes.len() as u32;
            self.build(r, base + m as u32, tris, x, mid, taken);
        }
        self.nodes[me].verts.end = self.verts.len() as u32;
    }
    fn refit(&self, s: &Search) -> Vec<Now> {
        let mean = s.v.iter().sum::<Vec3>() / s.v.len().max(1) as f32;
        let mut now = vec![Now { b: Aabb::EMPTY, axis: Vec3::Z, spread: 0.0, speed: 0.0 }; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate().rev() {
            now[i] = if n.right == 0 {
                let mut out = Now { b: Aabb::EMPTY, axis: Vec3::ZERO, spread: 0.0, speed: 0.0 };
                let mut face = [Vec3::ZERO; LEAF];
                for (k, t) in self.tris[n.tris.start as usize..n.tris.end as usize].iter().enumerate() {
                    let t = s.tris[*t as usize];
                    let [a, b, c] = t.map(|v| s.x[v as usize]);
                    out.b.add(a);
                    out.b.add(b);
                    out.b.add(c);
                    out.speed = t.iter().map(|v| s.v[*v as usize].distance_squared(mean)).fold(out.speed, f32::max);
                    face[k] = (b - a).cross(c - a).normalize_or_zero();
                    out.axis += face[k];
                }
                out.speed = out.speed.sqrt();
                out.axis = out.axis.normalize_or_zero();
                let least = face[..n.tris.len()].iter().map(|f| f.dot(out.axis)).fold(1.0, f32::min);
                out.spread = libm::acosf(least.clamp(-1.0, 1.0));
                out
            } else {
                let (a, b) = (now[i + 1], now[n.right as usize]);
                let (axis, spread) = around(&a, &b);
                Now { b: a.b.union(&b.b), axis, spread, speed: a.speed.max(b.speed) }
            };
        }
        now
    }
    /// All pairs that can meet before the next look, in an order that depends on the mesh only.
    pub fn find(&self, s: &Search, wide: bool) -> Vec<Fold> {
        if self.nodes.is_empty() {
            return vec![];
        }
        let now = self.refit(s);
        // break the work into pieces, always the same way
        let mut todo = vec![(0u32, 0u32)];
        while todo.len() < 64 {
            let before = todo.len();
            let mut next = vec![];
            for (a, b) in &todo {
                if !self.open(s, &now, *a, *b, &mut |p| next.push(p)) {
                    next.push((*a, *b));
                }
            }
            let stuck = next == todo || next.is_empty();
            todo = next;
            if stuck || todo.len() < before {
                break;
            }
        }
        let go = |(a, b): &(u32, u32)| {
            let mut out = vec![];
            let mut stack = vec![(*a, *b)];
            while let Some((a, b)) = stack.pop() {
                if !self.open(s, &now, a, b, &mut |p| stack.push(p)) {
                    self.compare(s, a, b, &mut out);
                    self.compare(s, b, a, &mut out);
                }
            }
            out
        };
        if wide { todo.par_iter().flat_map_iter(go).collect() } else { todo.iter().flat_map(go).collect() }
    }
    /// Hands on what is left to compare; `false` if these are two leaves that must be looked at.
    fn open(&self, s: &Search, now: &[Now], a: u32, b: u32, next: &mut dyn FnMut((u32, u32))) -> bool {
        let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        let (ca, cb) = (&now[a as usize], &now[b as usize]);
        if a == b {
            if ca.spread > SMOOTH && na.right != 0 {
                next((a + 1, a + 1));
                next((na.right, na.right));
                next((a + 1, na.right));
            }
            return true;
        }
        let reach = s.thick + ((ca.speed + cb.speed) * s.span * 1.2).clamp(s.thick * 0.1, s.thick * 2.0);
        let apart = |p: &Aabb, q: &Aabb, r: f32| (0..3).any(|i| p.min[i] - r > q.max[i] || q.min[i] - r > p.max[i]);
        if apart(&ca.b, &cb.b, reach) || (!apart(&na.rest, &nb.rest, s.family) && around(ca, cb).1 < SMOOTH) {
            return true;
        }
        if na.right == 0 && nb.right == 0 {
            return false;
        }
        if nb.right == 0 || (na.right != 0 && na.tris.len() >= nb.tris.len()) {
            next((a + 1, b));
            next((na.right, b));
        } else {
            next((a, b + 1));
            next((a, nb.right));
        }
        true
    }
    /// Vertices of leaf `a` against triangles of leaf `b`.
    fn compare(&self, s: &Search, a: u32, b: u32, out: &mut Vec<Fold>) {
        let (a, b) = (&self.nodes[a as usize].verts, &self.nodes[b as usize].tris);
        for k in &self.tris[b.start as usize..b.end as usize] {
            let t = s.tris[*k as usize];
            let c = t.map(|v| s.x[v as usize]);
            let rest = t.map(|v| s.rest[v as usize]);
            let mid = (rest[0] + rest[1] + rest[2]) / 3.0;
            let n = (c[1] - c[0]).cross(c[2] - c[0]);
            let far = 9.0 * s.thick * s.thick * n.length_squared();
            for i in &self.verts[a.start as usize..a.end as usize] {
                let p = s.x[*i as usize];
                // off its plane, farther than any reach; or a neighbour in the mesh
                let up = (p - c[0]).dot(n);
                if up * up > far || s.rest[*i as usize].distance_squared(mid) < s.family * s.family {
                    continue;
                }
                let w = nearest_on_triangle(p, c);
                let d = p - (c[0] * w.x + c[1] * w.y + c[2] * w.z);
                let rel = s.v[*i as usize] - s.v[t[0] as usize] * w.x - s.v[t[1] as usize] * w.y - s.v[t[2] as usize] * w.z;
                let reach = s.thick + (rel.length() * s.span * 1.2).clamp(s.thick * 0.1, s.thick * 2.0);
                if d.length_squared() > reach * reach {
                    continue;
                }
                out.push(Fold { vert: *i, tri: *k, side: if d.dot(n) >= 0.0 { 1.0 } else { -1.0 } });
            }
        }
    }
}
/// The narrowest cone around the directions of two nodes, nearly.
fn around(a: &Now, b: &Now) -> (Vec3, f32) {
    let (axis, l) = { let s = a.axis + b.axis; let l = s.length(); (if l > 1e-6 { s / l } else { a.axis }, l) };
    if l <= 1e-6 {
        return (axis, std::f32::consts::PI);
    }
    let half = libm::acosf(a.axis.dot(b.axis).clamp(-1.0, 1.0)) * 0.5;
    (axis, (half + a.spread.max(b.spread)).min(std::f32::consts::PI))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A sheet rolled up, compared with looking at every pair.
    #[test]
    fn finds_what_a_plain_search_finds() {
        let (nu, nv) = (90u32, 12u32);
        let rest: Vec<Vec3> = (0..=nv).flat_map(|v| (0..=nu).map(move |u| vec3(u as f32 * 0.01, v as f32 * 0.01, 0.0))).collect();
        let x: Vec<Vec3> = rest.iter().map(|p| { let a = ((0.0004 + 0.0032 * p.x).sqrt() - 0.02) / 0.0016; let r = 0.02 + a * 0.0016; vec3(r * a.cos(), p.y, r * a.sin()) }).collect();
        let at = |u: u32, v: u32| v * (nu + 1) + u;
        let tris: Vec<[u32; 3]> = (0..nv).flat_map(|v| (0..nu).flat_map(move |u| [[at(u, v), at(u + 1, v), at(u + 1, v + 1)], [at(u, v), at(u + 1, v + 1), at(u, v + 1)]])).collect();
        let mut r = Rng::new(3);
        let v: Vec<Vec3> = x.iter().map(|_| r.unit_vec3() * 0.3).collect();
        let s = Search { tris: &tris, rest: &rest, x: &x, v: &v, thick: 0.01, family: 0.025, span: 1.0 / 120.0 };
        let mut got: Vec<(u32, u32)> = Tree::new(&tris, &rest).find(&s, true).iter().map(|f| (f.vert, f.tri)).collect();
        let mut want = vec![];
        for (k, t) in tris.iter().enumerate() {
            let c = t.map(|v| x[v as usize]);
            let mid = t.iter().map(|v| rest[*v as usize]).sum::<Vec3>() / 3.0;
            for i in 0..x.len() {
                let w = nearest_on_triangle(x[i], c);
                let rel = (v[i] - v[t[0] as usize] * w.x - v[t[1] as usize] * w.y - v[t[2] as usize] * w.z).length();
                if rest[i].distance(mid) >= 0.025 && x[i].distance(c[0] * w.x + c[1] * w.y + c[2] * w.z) <= 0.01 + (rel / 100.0).clamp(0.001, 0.02) {
                    want.push((i as u32, k as u32));
                }
            }
        }
        got.sort_unstable();
        want.sort_unstable();
        assert!(want.len() > 1000, "{}", want.len());
        let lost: Vec<_> = want.iter().filter(|w| got.binary_search(w).is_err()).collect();
        let more: Vec<_> = got.iter().filter(|w| want.binary_search(w).is_err()).collect();
        assert!(lost.is_empty() && more.is_empty(), "{} found, {} lost {:?}, {} too many {:?}", got.len(), lost.len(), &lost[..lost.len().min(8)], more.len(), &more[..more.len().min(8)]);
    }
}
