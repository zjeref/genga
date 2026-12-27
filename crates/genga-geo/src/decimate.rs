//! Fewer faces: collapsing edges, taking back a subdivision, joining flat areas.

use crate::carry::*;
use crate::{fill, sample};
use genga_core::glam::{DMat3, DVec3};
use genga_core::*;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Sum of squared distances to planes: `p A p + 2 b p + c`.
#[derive(Clone, Copy, Default)]
struct Quadric {
    a: [f64; 6],
    b: DVec3,
    c: f64,
}
impl Quadric {
    fn plane(n: DVec3, p: DVec3, w: f64) -> Quadric {
        let d = -n.dot(p);
        Quadric { a: [n.x * n.x * w, n.x * n.y * w, n.x * n.z * w, n.y * n.y * w, n.y * n.z * w, n.z * n.z * w], b: n * d * w, c: d * d * w }
    }
    fn add(&mut self, o: &Quadric) {
        (0..6).for_each(|i| self.a[i] += o.a[i]);
        self.b += o.b;
        self.c += o.c;
    }
    fn at(&self, p: DVec3) -> f64 {
        let a = &self.a;
        let q = DVec3::new(a[0] * p.x + a[1] * p.y + a[2] * p.z, a[1] * p.x + a[3] * p.y + a[4] * p.z, a[2] * p.x + a[4] * p.y + a[5] * p.z);
        (p.dot(q) + 2.0 * self.b.dot(p) + self.c).max(0.0)
    }
    /// The best point, if there is a clear one.
    fn best(&self) -> Option<DVec3> {
        let a = &self.a;
        let m = DMat3::from_cols_array(&[a[0], a[1], a[2], a[1], a[3], a[4], a[2], a[4], a[5]]);
        let size = a[0] + a[3] + a[5];
        let det = m.determinant();
        (det.abs() > 1e-4 * size * size * size).then(|| m.inverse() * -self.b).filter(|p| p.is_finite())
    }
}

/// Order for the heap: small costs first.
#[derive(Clone, Copy, PartialEq)]
struct Cost(f64);
impl Eq for Cost {}
impl PartialOrd for Cost {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cost {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

struct Net {
    pos: Vec<DVec3>,
    quad: Vec<Quadric>,
    /// changes with every move of a vertex; old entries in the heap are recognised by it
    version: Vec<u32>,
    tris: Vec<[u32; 3]>,
    /// the old edge that every side lies on
    side: Vec<[u32; 3]>,
    /// triangles at each vertex: a piece of `pool`
    at: Vec<(u32, u32)>,
    pool: Vec<u32>,
    /// on a border, a seam...: only moves along it
    border: Vec<bool>,
    fixed: Vec<bool>,
}
const DEAD: u32 = NONE;
impl Net {
    fn around(&self, v: u32) -> impl Iterator<Item = u32> + '_ {
        let (s, n) = self.at[v as usize];
        self.pool[s as usize..(s + n) as usize].iter().copied().filter(move |t| { let t = self.tris[*t as usize]; t[0] != DEAD && t.contains(&v) })
    }
    fn price(&self, u: u32, v: u32) -> (f64, DVec3) {
        let (a, b) = (self.pos[u as usize], self.pos[v as usize]);
        let mut q = self.quad[u as usize];
        q.add(&self.quad[v as usize]);
        let len = a.distance_squared(b);
        let near = |p: &DVec3| p.distance_squared((a + b) * 0.5) < len * 4.0;
        let p = if self.fixed[u as usize] {
            a
        } else if self.fixed[v as usize] {
            b
        } else if self.border[u as usize] != self.border[v as usize] {
            // stay on the line
            if self.border[u as usize] { a } else { b }
        } else {
            q.best().filter(near).unwrap_or_else(|| [(a + b) * 0.5, a, b].into_iter().min_by(|x, y| q.at(*x).total_cmp(&q.at(*y))).unwrap())
        };
        // where everything is flat, short edges go first
        (q.at(p) + len * len * 1e-7, p)
    }
    /// May `u` and `v` become one vertex at `p`?
    fn allowed(&self, u: u32, v: u32, p: DVec3) -> bool {
        if self.fixed[u as usize] && self.fixed[v as usize] {
            return false;
        }
        let mut near: [Vec<u32>; 2] = [vec![], vec![]];
        let mut shared = 0;
        for (k, (x, y)) in [(u, v), (v, u)].into_iter().enumerate() {
            for t in self.around(x) {
                let c = self.tris[t as usize];
                near[k].extend(c.iter().filter(|w| **w != x));
                if c.contains(&y) {
                    shared += (k == 0) as usize;
                    continue;
                }
                // no triangle may turn over or become a needle
                let i = c.iter().position(|w| *w == x).unwrap();
                let (a, b) = (self.pos[c[(i + 1) % 3] as usize], self.pos[c[(i + 2) % 3] as usize]);
                let (old, new) = ((a - self.pos[x as usize]).cross(b - self.pos[x as usize]), (a - p).cross(b - p));
                let (lo, ln) = (old.length(), new.length());
                if old.dot(new) < 0.2 * lo * ln {
                    return false;
                }
                let long = |p: DVec3| (a - p).length_squared().max((b - p).length_squared()).max((a - b).length_squared());
                if ln < 0.02 * long(p) && ln * long(self.pos[x as usize]) < lo * long(p) {
                    return false;
                }
            }
            near[k].sort_unstable();
            near[k].dedup();
        }
        // the triangles on the edge are all that connects the two
        let common = near[0].iter().filter(|w| near[1].binary_search(w).is_ok()).count();
        if common != shared || !(1..=2).contains(&shared) {
            return false;
        }
        // a single triangle or a tetrahedron is the least that is left of a piece
        if near[0].len().max(near[1].len()) == shared + 1 {
            return false;
        }
        // two borders that meet only through an inner edge must not grow together
        !(shared == 2 && self.is_open(u) && self.is_open(v))
    }
    fn is_open(&self, v: u32) -> bool {
        // around an inner vertex every neighbour appears twice
        let mut near: Vec<u32> = self.around(v).flat_map(|t| self.tris[t as usize]).filter(|w| *w != v).collect();
        near.sort_unstable();
        near.chunk_by(|a, b| a == b).any(|c| c.len() == 1)
    }
    /// Move `v` into `u`. Returns how many triangles are gone.
    fn join(&mut self, u: u32, v: u32, p: DVec3, important: &impl Fn(u32) -> bool) -> usize {
        let mut gone = 0;
        let all: Vec<u32> = self.around(u).chain(self.around(v).filter(|t| !self.tris[*t as usize].contains(&u))).collect();
        let mut keep = Vec::with_capacity(all.len());
        let mut sides: Vec<(u32, u32)> = vec![];
        for t in all {
            let c = self.tris[t as usize];
            if c.contains(&u) && c.contains(&v) {
                // its other two sides fall together
                let w = c.iter().position(|w| *w != u && *w != v).unwrap();
                let (a, b) = (self.side[t as usize][w], self.side[t as usize][(w + 2) % 3]);
                sides.push((c[w], if important(b) && !important(a) { b } else if a == NONE { b } else { a }));
                self.tris[t as usize] = [DEAD; 3];
                gone += 1;
            } else {
                keep.push(t);
            }
        }
        for t in &keep {
            for w in &mut self.tris[*t as usize] {
                if *w == v {
                    *w = u;
                }
            }
        }
        for (w, e) in sides {
            for t in &keep {
                let c = self.tris[*t as usize];
                for k in 0..3 {
                    let (a, b) = (c[k], c[(k + 1) % 3]);
                    if (a == u && b == w) || (a == w && b == u) {
                        self.side[*t as usize][k] = e;
                    }
                }
            }
        }
        self.at[u as usize] = (self.pool.len() as u32, keep.len() as u32);
        self.pool.extend(keep);
        self.at[v as usize].1 = 0;
        self.pos[u as usize] = p;
        let q = self.quad[v as usize];
        self.quad[u as usize].add(&q);
        self.border[u as usize] |= self.border[v as usize];
        self.fixed[u as usize] |= self.fixed[v as usize];
        self.version[u as usize] += 1;
        self.version[v as usize] = u32::MAX;
        gone
    }
}

/// Collapse edges until only `ratio` of the triangles are left. Borders, seams, sharp edges and the
/// lines between materials keep their shape as long as possible.
pub fn collapse(m: &Mesh, ratio: f32) -> Mesh {
    collapse_by(m, ratio, &[])
}
/// Like [`collapse`], with a number per vertex that says how much its surroundings matter: 4 = keeps
/// about twice as many faces as 1. Empty = all the same.
pub fn collapse_by(m: &Mesh, ratio: f32, matters: &[f32]) -> Mesh {
    let (corners, face) = fill::triangles(m);
    let goal = (corners.len() as f64 * ratio.clamp(0.0, 1.0) as f64).round() as usize;
    if ratio >= 1.0 || corners.is_empty() || !m.positions.iter().all(|p| p.is_finite()) {
        return m.clone();
    }
    let nv = m.vert_count();
    let tris: Vec<[u32; 3]> = corners.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect();
    let pos: Vec<DVec3> = m.positions.iter().map(|p| p.as_dvec3()).collect();
    let side: Vec<[u32; 3]> = corners
        .iter()
        .zip(&face)
        .map(|(t, f)| std::array::from_fn(|k| if next_corner(m, *f, t[k]) == t[(k + 1) % 3] { m.corner_edges[t[k] as usize] } else { NONE }))
        .collect();
    let at = Rows::new(nv, || tris.iter().enumerate().flat_map(|(i, t)| t.map(|v| (v, i as u32))));
    // lines that should stay where they are
    let users = edge_corners(m);
    let of = corner_faces(m);
    let seam = |c: u32, d: u32| {
        // Do the two faces disagree about the UVs all along this edge? At one end only it is a pole.
        let (c1, d1) = (next_corner(m, of[c as usize], c), next_corner(m, of[d as usize], d));
        let same = |a: u32, b: u32| m.uv_maps.iter().all(|u| (u.data[a as usize] - u.data[b as usize]).abs().max_element() < 1e-4);
        if m.corner_verts[c as usize] == m.corner_verts[d as usize] { !(same(c, d) || same(c1, d1)) } else { !(same(c, d1) || same(c1, d)) }
    };
    let flag = |d: &Buf<u8>, e: u32| d.get(e as usize).is_some_and(|x| *x != 0);
    let marked = |e: u32| e != NONE && (flag(&m.edge_sharp, e) || flag(&m.edge_seam, e) || m.edge_crease.get(e as usize).is_some_and(|c| *c > 0.0));
    let line: Vec<bool> = (0..m.edge_count() as u32)
        .into_par_iter()
        .with_min_len(1024)
        .map(|e| match users.of(e as usize) {
            [] => false,
            [a, b] => marked(e) || m.material_of(of[*a as usize] as usize) != m.material_of(of[*b as usize] as usize) || seam(*a, *b),
            _ => true,
        })
        .collect();
    let mut net = Net { quad: vec![Quadric::default(); nv], version: vec![0; nv], side, at: (0..nv).map(|v| (at.offsets[v], at.offsets[v + 1] - at.offsets[v])).collect(), pool: at.items, border: vec![false; nv], fixed: vec![false; nv], tris, pos };
    for t in &net.tris {
        let [a, b, c] = t.map(|v| net.pos[v as usize]);
        let n = (b - a).cross(c - a);
        let area = n.length();
        if area > 0.0 {
            let by = matters.get(t[0] as usize).map_or(1.0, |_| t.iter().map(|v| matters[*v as usize] as f64).sum::<f64>() / 3.0);
            let q = Quadric::plane(n / area, a, area * by);
            t.iter().for_each(|v| net.quad[*v as usize].add(&q));
        }
    }
    for (t, s) in net.tris.iter().zip(&net.side) {
        let p = t.map(|v| net.pos[v as usize]);
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        for k in 0..3 {
            if s[k] != NONE && line[s[k] as usize] {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                let q = Quadric::plane((b - a).cross(n).normalize_or_zero(), a, (b - a).length_squared() * 20.0);
                for v in [t[k], t[(k + 1) % 3]] {
                    net.quad[v as usize].add(&q);
                    net.border[v as usize] = true;
                }
            }
        }
    }
    // Where lines meet or end, where more than two faces share an edge, at loose edges: hold on.
    let mut lines = vec![0u32; nv];
    for (e, v) in m.edges.iter().enumerate() {
        let n = users.of(e).len();
        for v in v {
            lines[*v as usize] += line[e] as u32;
            net.fixed[*v as usize] |= n == 0 || n > 2;
        }
    }
    for v in 0..nv {
        net.fixed[v] |= lines[v] == 1 || lines[v] > 2;
    }
    let mut heap: BinaryHeap<Reverse<(Cost, u32, u32, u32, u32)>> = {
        let mut pairs: Vec<(u32, u32)> = net.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
        pairs.par_sort_unstable();
        pairs.dedup();
        pairs.par_iter().map(|(u, v)| Reverse((Cost(net.price(*u, *v).0), *u, *v, 0, 0))).collect::<Vec<_>>().into()
    };
    let mut left = net.tris.len();
    let mut near = vec![];
    while left > goal {
        let Some(Reverse((_, u, v, a, b))) = heap.pop() else { break };
        if net.version[u as usize] != a || net.version[v as usize] != b {
            continue;
        }
        let (_, p) = net.price(u, v);
        // the edge between two points of a line may cross it
        if !net.allowed(u, v, p) {
            continue;
        }
        left -= net.join(u, v, p, &marked);
        near.clear();
        near.extend(net.around(u).flat_map(|t| net.tris[t as usize]).filter(|w| *w != u));
        near.sort_unstable();
        near.dedup();
        for w in &near {
            let (x, y) = (u.min(*w), u.max(*w));
            heap.push(Reverse((Cost(net.price(x, y).0), x, y, net.version[x as usize], net.version[y as usize])));
        }
    }
    rebuild(m, &net, &face, nv)
}

/// Triangles become polygons again where they were one and still are flat.
fn rebuild(m: &Mesh, net: &Net, face: &[u32], nv: usize) -> Mesh {
    let mut s = sample::Shape { pos: vec![], keep: vec![], offsets: vec![0], corners: vec![], faces: vec![], edges: vec![], loose: vec![] };
    let users = edge_corners(m);
    let loose: Vec<usize> = (0..m.edge_count()).filter(|e| users.of(*e).is_empty()).collect();
    // vertices of faces that are left, and all those that never had a face
    let mut wanted = vec![true; nv];
    m.corner_verts.iter().for_each(|v| wanted[*v as usize] = false);
    net.tris.iter().filter(|t| t[0] != DEAD).flatten().for_each(|v| wanted[*v as usize] = true);
    loose.iter().flat_map(|e| m.edges[*e]).for_each(|v| wanted[v as usize] = true);
    let mut new = vec![NONE; nv];
    for v in (0..nv).filter(|v| wanted[*v]) {
        new[v] = s.pos.len() as u32;
        let p = net.pos[v].as_vec3();
        s.pos.push(p);
        s.keep.push(if p == m.positions[v] { v as u32 } else { NONE });
    }
    let mut t = 0;
    while t < face.len() {
        let f = face[t];
        let n = face[t..].iter().take_while(|x| **x == f).count();
        let list: Vec<usize> = (t..t + n).filter(|i| net.tris[*i][0] != DEAD).collect();
        t += n;
        let r = m.face_range(f as usize);
        let rings = if list.len() == n && m.corner_verts[r.clone()].iter().all(|v| net.version[*v as usize] == 0) {
            vec![r.map(|c| (m.corner_verts[c], m.corner_edges[c])).collect()]
        } else {
            join_flat(net, &list)
        };
        for ring in rings {
            for (v, e) in ring {
                s.corners.push(new[v as usize]);
                s.edges.push(e);
            }
            s.offsets.push(s.corners.len() as u32);
            s.faces.push(f);
        }
    }
    s.loose = loose.iter().map(|e| (m.edges[*e].map(|v| new[v as usize]), *e as u32)).collect();
    sample::finish(m, s)
}
/// (vertex, old edge of the side that starts here)
type Ring = Vec<(u32, u32)>;
/// Outlines of what is left of one face: one polygon if it is still flat, else triangles.
fn join_flat(net: &Net, list: &[usize]) -> Vec<Ring> {
    let corner = |(t, k): (usize, usize)| (net.tris[t][k], net.side[t][k]);
    let apart = || list.iter().map(|t| (0..3).map(|k| corner((*t, k))).collect()).collect();
    if list.len() < 2 {
        return apart();
    }
    let normal = |t: usize| { let [a, b, c] = net.tris[t].map(|v| net.pos[v as usize]); (b - a).cross(c - a) };
    let all = list.iter().map(|t| normal(*t)).sum::<DVec3>().normalize_or_zero();
    if list.iter().any(|t| { let n = normal(*t); n.dot(all) <= 0.996 * n.length() }) {
        return apart();
    }
    let sides: HashMap<(u32, u32), (usize, usize)> = list.iter().flat_map(|t| (0..3).map(move |k| (*t, k))).map(|(t, k)| ((net.tris[t][k], net.tris[t][(k + 1) % 3]), (t, k))).collect();
    let twin = |(t, k): (usize, usize)| sides.get(&(net.tris[t][(k + 1) % 3], net.tris[t][k])).copied();
    let border = sides.values().filter(|s| twin(**s).is_none()).count();
    let first = list.iter().flat_map(|t| (0..3).map(move |k| (*t, k))).find(|s| twin(*s).is_none());
    let Some(first) = first else { return apart() };
    let (mut ring, mut at) = (vec![], first);
    loop {
        ring.push(corner(at));
        at.1 = (at.1 + 1) % 3;
        while let Some(o) = twin(at) {
            at = (o.0, (o.1 + 1) % 3);
        }
        if at == first || ring.len() > border {
            break;
        }
    }
    let mut verts: Vec<u32> = ring.iter().map(|r| r.0).collect();
    verts.sort_unstable();
    verts.dedup();
    if ring.len() != border || verts.len() != border {
        return apart();
    }
    // a quad that has become an arrowhead is better off as triangles
    let bent = (0..border).any(|k| { let [p, q, r] = [k, k + 1, k + 2].map(|k| net.pos[ring[k % border].0 as usize]); (q - p).cross(r - q).dot(all) < 0.0 });
    if border == 4 && bent { apart() } else { vec![ring] }
}

/// Take back a subdivision: leave out every other vertex. Two steps undo one subdivision.
pub fn unsubdivide(m: &Mesh, iterations: u32) -> Mesh {
    let mut now = m.clone();
    for _ in 0..iterations.min(100) {
        match thin_out(&now) {
            Some(n) => now = n,
            None => break,
        }
    }
    now
}
fn thin_out(m: &Mesh) -> Option<Mesh> {
    let nv = m.vert_count();
    let users = edge_corners(m);
    let faces = corner_faces(m);
    let edges = vert_edges(m);
    let corners = vert_corners(m);
    // Neighbours along faces with an even number of sides get different colours; what only
    // triangles know about does not matter.
    let sides = |c: &u32| m.face_range(faces[*c as usize] as usize);
    // the first step leaves half quads along a border; their inner sides count as well
    let half = |c: &u32| sides(c).len() == 3 && sides(c).filter(|c| users.of(m.corner_edges[*c] as usize).len() == 1).count() == 1;
    let halves = (0..m.face_count()).all(|f| m.face_range(f).len() != 3 || half(&m.face_offsets[f]));
    let even = |e: u32| users.of(e as usize).iter().any(|c| sides(c).len() % 2 == 0 || (halves && users.of(e as usize).len() == 2 && half(c)));
    let border = |v: u32| edges.of(v as usize).iter().any(|e| users.of(*e as usize).len() != 2);
    let mut color = vec![0u8; nv];
    let mut gone = vec![false; nv];
    for s in 0..nv as u32 {
        if color[s as usize] != 0 {
            continue;
        }
        color[s as usize] = 1;
        let mut group = vec![s];
        let mut i = 0;
        while i < group.len() {
            let v = group[i];
            i += 1;
            for e in edges.of(v as usize).iter().filter(|e| even(**e)) {
                let [a, b] = m.edges[*e as usize];
                let o = a + b - v;
                if color[o as usize] == 0 {
                    color[o as usize] = 3 - color[v as usize];
                    group.push(o);
                }
            }
        }
        if group.len() < 2 {
            continue;
        }
        // keep the half with more of the vertices that give the shape its frame
        let mut score = [0i64; 2];
        for v in &group {
            let n = edges.of(*v as usize).len();
            let special = if border(*v) { if n == 2 { 4 } else { 0 } } else { (n != 4) as i64 };
            score[color[*v as usize] as usize - 1] += special;
        }
        let drop = if score[1] > score[0] { 1 } else { 2 };
        // vertices that cannot be left out cleanly stay, and those next to one that is gone
        for v in &group {
            let (e, c) = (edges.of(*v as usize), corners.of(*v as usize));
            let open = e.iter().filter(|e| users.of(**e as usize).len() == 1).count();
            let odd = e.iter().any(|e| !(1..=2).contains(&users.of(*e as usize).len())) || open > 2 || c.len() + open / 2 != e.len();
            gone[*v as usize] = color[*v as usize] == drop && !odd && e.iter().all(|e| { let [a, b] = m.edges[*e as usize]; !gone[(a + b - v) as usize] });
        }
    }
    if !gone.contains(&true) {
        return None;
    }
    let mut b = Build::with_capacity(m, nv, m.face_count(), m.corner_count());
    let new: Vec<u32> = (0..nv).map(|v| if gone[v] { NONE } else { b.vert(m.positions[v], v as u32) }).collect();
    for e in (0..m.edge_count()).filter(|e| users.of(*e).is_empty()) {
        b.edges.push((m.edges[e].map(|v| new[v as usize]), e as u32));
    }
    for f in 0..m.face_count() {
        let r = m.face_range(f);
        let left: Vec<usize> = r.clone().filter(|c| !gone[m.corner_verts[*c] as usize]).collect();
        // small faces around a missing vertex are replaced, large ones only lose the corner
        if left.len() == r.len() || (r.len() > 4 && left.len() > 2) {
            for (i, c) in left.iter().enumerate() {
                let next = left[(i + 1) % left.len()] as u32;
                let edge = if next_corner(m, f as u32, *c as u32) == next { m.corner_edges[*c] } else { NONE };
                b.corner(new[m.corner_verts[*c] as usize], *c as u32, edge);
            }
            b.end_face(f as u32);
        }
    }
    for v in (0..nv).filter(|v| gone[*v]) {
        // the faces round the vertex, counter-clockwise; across a border or a large face it stops
        let list = corners.of(v);
        let small = |c: u32| sides(&c).len() <= 4;
        let after = |c: u32| {
            let last = prev_corner(m, faces[c as usize], c);
            users.of(m.corner_edges[last as usize] as usize).iter().copied().find(|o| *o != last && m.corner_verts[*o as usize] == v as u32)
        };
        let before = |c: u32| users.of(m.corner_edges[c as usize] as usize).iter().copied().find(|o| *o != c).map(|o| next_corner(m, faces[o as usize], o)).filter(|o| m.corner_verts[*o as usize] == v as u32);
        let starts: Vec<u32> = list.iter().copied().filter(|c| small(*c) && before(*c).is_none_or(|b| !small(b))).collect();
        let whole = starts.is_empty();
        for start in if whole { list[..1].to_vec() } else { starts } {
            if !small(start) {
                continue;
            }
            // from each face the corners between the two sides at the vertex
            let mut ring: Vec<u32> = vec![];
            let mut c = start;
            for _ in 0..list.len() {
                let f = faces[c as usize];
                let last = prev_corner(m, f, c);
                let mut k = next_corner(m, f, c);
                while k != last {
                    if !gone[m.corner_verts[k as usize] as usize] {
                        ring.push(k);
                    }
                    k = next_corner(m, f, k);
                }
                match after(c) {
                    Some(o) if o == start => break,
                    Some(o) if small(o) => c = o,
                    _ => {
                        ring.push(last);
                        break;
                    }
                }
            }
            for k in ring {
                b.corner(new[m.corner_verts[k as usize] as usize], k, NONE);
            }
            b.end_face(faces[start as usize]);
        }
    }
    Some(b.finish())
}

/// Join faces whose directions differ by less than `angle` (radians), and take out vertices on
/// sides that are straight to the same degree. Materials, seams and sharp edges stay apart.
pub fn dissolve(m: &Mesh, angle: f32) -> Mesh {
    let nc = m.corner_count();
    if nc == 0 || angle <= 0.0 {
        return m.clone();
    }
    let users = edge_corners(m);
    let faces = corner_faces(m);
    let flag = |d: &Buf<u8>, e: usize| d.get(e).is_some_and(|x| *x != 0);
    let limit = angle.min(std::f32::consts::PI) as f64;
    // polygons as chains of corners
    let mut next: Vec<u32> = (0..nc as u32).map(|c| next_corner(m, faces[c as usize], c)).collect();
    let mut prev: Vec<u32> = (0..nc as u32).map(|c| prev_corner(m, faces[c as usize], c)).collect();
    let mut normal: Vec<DVec3> = (0..m.face_count()).map(|f| m.face_normal_raw(f).as_dvec3()).collect();
    let mut sets = Sets::new(m.face_count());
    // number of the polygon that a set of faces has become
    let mut name: Vec<u32> = (0..m.face_count() as u32).collect();
    let mut size: Vec<u32> = (0..m.face_count()).map(|f| m.face_range(f).len() as u32).collect();
    let mut version = vec![0u32; m.face_count()];
    let mut any: Vec<u32> = (0..m.face_count()).map(|f| m.face_offsets[f]).collect();
    // polygons at each vertex, by their number
    let around = vert_corners(m);
    let mut at: Vec<Vec<u32>> = (0..m.vert_count()).map(|v| around.of(v).iter().map(|c| faces[*c as usize]).collect()).collect();
    let mut dead = vec![false; nc];
    let turn = |a: DVec3, b: DVec3| if a == DVec3::ZERO || b == DVec3::ZERO { 0.0 } else { a.angle_between(b) };
    let mut heap: BinaryHeap<Reverse<(Cost, u32, u32, u32)>> = BinaryHeap::new();
    for e in 0..m.edge_count() {
        if let [a, b] = users.of(e) {
            let (f, g) = (faces[*a as usize], faces[*b as usize]);
            let apart = f == g || flag(&m.edge_sharp, e) || flag(&m.edge_seam, e) || m.material_of(f as usize) != m.material_of(g as usize) || m.corner_verts[*a as usize] == m.corner_verts[*b as usize];
            let t = turn(normal[f as usize], normal[g as usize]);
            if !apart && t <= limit {
                heap.push(Reverse((Cost(t), e as u32, 0, 0)));
            }
        }
    }
    let mut stamp = vec![NONE; m.vert_count()];
    let mut round = 0;
    while let Some(Reverse((_, e, va, vb))) = heap.pop() {
        let [c, d] = users.of(e as usize) else { continue };
        let (c, d) = (*c, *d);
        if dead[c as usize] || dead[d as usize] {
            continue;
        }
        let (f, g) = (name[sets.find(faces[c as usize]) as usize], name[sets.find(faces[d as usize]) as usize]);
        if f == g {
            continue;
        }
        if version[f as usize] != va || version[g as usize] != vb {
            // look again with the present directions
            let t = turn(normal[f as usize], normal[g as usize]);
            if t > limit {
                continue;
            }
            if heap.peek().is_some_and(|Reverse((next, ..))| t > next.0) {
                heap.push(Reverse((Cost(t), e, version[f as usize], version[g as usize])));
                continue;
            }
        }
        // the whole chain of sides that both have
        let (mut c0, mut d0) = (c, d);
        let twin = |a: u32, b: u32| m.corner_edges[a as usize] == m.corner_edges[b as usize];
        let (mut c1, mut d1) = (c, d);
        let mut shared = 1;
        while twin(prev[c0 as usize], next[d0 as usize]) && shared < size[f as usize].min(size[g as usize]) {
            c0 = prev[c0 as usize];
            d0 = next[d0 as usize];
            shared += 1;
        }
        while twin(next[c1 as usize], prev[d1 as usize]) && shared < size[f as usize].min(size[g as usize]) {
            c1 = next[c1 as usize];
            d1 = prev[d1 as usize];
            shared += 1;
        }
        // apart from it they must not touch
        let small = if size[f as usize] < size[g as usize] { f } else { g };
        let big = f + g - small;
        round += 1;
        let mut common = 0;
        let mut x = any[small as usize];
        loop {
            let v = m.corner_verts[x as usize] as usize;
            if stamp[v] != round && at[v].contains(&big) {
                common += 1;
            }
            stamp[v] = round;
            x = next[x as usize];
            if x == any[small as usize] {
                break;
            }
        }
        if common != shared + 1 || size[f as usize] + size[g as usize] < 2 * shared + 3 {
            continue;
        }
        // vertices of the smaller polygon now belong to the larger one
        let mut x = any[small as usize];
        loop {
            let list = &mut at[m.corner_verts[x as usize] as usize];
            list.retain(|p| *p != small && *p != big);
            list.push(big);
            x = next[x as usize];
            if x == any[small as usize] {
                break;
            }
        }
        let (cp, cn, dp, dn) = (prev[c0 as usize], next[c1 as usize], prev[d1 as usize], next[d0 as usize]);
        let mut x = c0;
        loop {
            dead[x as usize] = true;
            if x == c1 { break }
            x = next[x as usize];
            // inside the chain nothing is left
            at[m.corner_verts[x as usize] as usize].retain(|p| *p != big);
        }
        let mut x = d1;
        loop {
            dead[x as usize] = true;
            if x == d0 { break }
            x = next[x as usize];
        }
        next[cp as usize] = dn;
        prev[dn as usize] = cp;
        next[dp as usize] = cn;
        prev[cn as usize] = dp;
        sets.join(small, big);
        name[sets.find(big) as usize] = big;
        let n = normal[f as usize] + normal[g as usize];
        normal[big as usize] = n;
        size[big as usize] = size[f as usize] + size[g as usize] - 2 * shared;
        any[big as usize] = cn;
        version[big as usize] = version[f as usize].max(version[g as usize]) + 1;
    }
    // vertices in the middle of straight sides
    let mut degree: Vec<Vec<u32>> = vec![vec![]; m.vert_count()];
    let mut link = |a: u32, b: u32| if !degree[a as usize].contains(&b) { degree[a as usize].push(b) };
    for c in (0..nc).filter(|c| !dead[*c]) {
        let (a, b) = (m.corner_verts[c], m.corner_verts[next[c] as usize]);
        link(a, b);
        link(b, a);
    }
    for (e, v) in m.edges.iter().enumerate() {
        if users.of(e).is_empty() {
            // a third neighbour keeps the vertex
            v.iter().for_each(|v| degree[*v as usize].extend([NONE, NONE, NONE]));
        }
    }
    let mut gone = vec![false; m.vert_count()];
    for v in 0..m.vert_count() {
        let [a, b] = degree[v][..] else { continue };
        let [p, a3, b3] = [v as u32, a, b].map(|v| m.positions[v as usize].as_dvec3());
        if turn(p - a3, b3 - p) > limit || at[v].iter().any(|f| size[*f as usize] <= 3) || degree[a as usize].contains(&b) {
            continue;
        }
        gone[v] = true;
        at[v].iter().for_each(|f| size[*f as usize] -= 1);
        for (x, y) in [(a, b), (b, a)] {
            degree[x as usize].iter_mut().filter(|o| **o == v as u32).for_each(|o| *o = y);
        }
    }
    let mut b = Build::with_capacity(m, m.vert_count(), m.face_count() / 2, nc / 2);
    let mut used = vec![true; m.vert_count()];
    m.corner_verts.iter().for_each(|v| used[*v as usize] = false);
    (0..nc).filter(|c| !dead[*c]).for_each(|c| used[m.corner_verts[c] as usize] = true);
    m.edges.iter().enumerate().filter(|(e, _)| users.of(*e).is_empty()).flat_map(|(_, v)| v).for_each(|v| used[*v as usize] = true);
    let new: Vec<u32> = (0..m.vert_count()).map(|v| if used[v] && !gone[v] { b.vert(m.positions[v], v as u32) } else { NONE }).collect();
    for e in (0..m.edge_count()).filter(|e| users.of(*e).is_empty()) {
        b.edges.push((m.edges[e].map(|v| new[v as usize]), e as u32));
    }
    for f in 0..m.face_count() as u32 {
        if sets.find(f) != f {
            continue;
        }
        // begin where the face began, if that corner is still there
        let first = m.face_range(f as usize).map(|c| c as u32).find(|c| !dead[*c as usize]).unwrap_or(any[name[f as usize] as usize]);
        let mut c = first;
        loop {
            let v = m.corner_verts[c as usize] as usize;
            if !gone[v] {
                b.corner(new[v], c, m.corner_edges[c as usize]);
            }
            c = next[c as usize];
            if c == first {
                break;
            }
        }
        b.end_face(f);
    }
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    #[test]
    fn collapse_keeps_shape_and_data() {
        let mut m = Primitive::UvSphere { segments: 64, rings: 32, radius: 1.0 }.build();
        m.face_material = (0..m.face_count()).map(|f| (m.face_center(f).z > 0.3) as u32).collect();
        m.vertex_groups = vec!["Z".into()];
        m.deform = Deform::from_rows(&m.positions.iter().map(|p| vec![VertWeight { group: 0, weight: p.z * 0.5 + 0.5 }]).collect::<Vec<_>>());
        for ratio in [0.5, 0.2, 0.05] {
            let r = collapse(&m, ratio);
            r.validate().unwrap();
            assert_eq!(open_edges(&r), 0);
            let want = (m.tri_count() as f64 * ratio as f64) as usize;
            assert!(r.tri_count().abs_diff(want) <= 2, "{} {want}", r.tri_count());
            assert_close(volume(&r), volume(&m), 0.02 / ratio as f64, "volume");
            for v in 0..r.vert_count() {
                let p = r.positions[v];
                assert!((p.length() - 1.0).abs() < 0.03, "{ratio} {p:?}");
                assert!((r.deform.weight(v, 0) - (p.z * 0.5 + 0.5)).abs() < 0.03);
            }
            // the line between the materials stays where it was
            let of = corner_faces(&r);
            for (e, c) in (0..r.edge_count()).map(|e| (e, edge_corners(&r).of(e).to_vec())).take(if ratio < 0.1 { usize::MAX } else { 0 }) {
                if r.material_of(of[c[0] as usize] as usize) != r.material_of(of[c[1] as usize] as usize) {
                    assert!(r.edges[e].iter().all(|v| (r.positions[*v as usize].z - 0.29).abs() < 0.06));
                }
            }
        }
        // a flat grid collapses to almost nothing and keeps its outline and UVs
        let g = Primitive::Grid { x_subdivisions: 40, y_subdivisions: 40, size: 2.0 }.build();
        let r = collapse(&g, 0.01);
        r.validate().unwrap();
        assert_close(area(&r), 4.0, 1e-4, "area");
        for (c, v) in r.corner_verts.iter().enumerate() {
            let p = r.positions[*v as usize];
            assert!((r.uv_maps[0].data[c] - (p.truncate() * 0.5 + 0.5)).length() < 1e-3);
        }
        assert_eq!(collapse(&g, 1.0), g);
        // untouched quads stay quads
        let r = collapse(&m, 0.9);
        assert!(r.faces().filter(|f| f.len() == 4).count() > m.face_count() / 2);
        // open, loose, flat, tangled: no crash
        for name in ["monkey", "torus", "cube", "circle"] {
            for ratio in [0.0, 0.3] {
                collapse(&prim(name), ratio).validate().unwrap();
            }
        }
        let three = Mesh::from_polygons(vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, vec3(-1.0, 0.0, 0.0), vec3(5.0, 0.0, 0.0)], &[vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]], &[[1, 5]]).unwrap();
        let r = collapse(&three, 0.4);
        r.validate().unwrap();
        assert!(r.positions.contains(&vec3(5.0, 0.0, 0.0)), "the loose edge stays");
        assert_eq!(counts(&collapse(&prim("ico_sphere"), 0.0)), (4, 6, 4));
    }
    #[test]
    fn subdivision_taken_back() {
        let c = prim("cube");
        let s = crate::subdiv::subdivide(&std::sync::Arc::new(c), 2, SubdivisionType::Simple, false);
        // numbers of Blender
        for (n, want) in [(1, (50, 96, 48)), (2, (26, 48, 24)), (3, (14, 24, 12)), (4, (8, 12, 6))] {
            let r = unsubdivide(&s, n);
            r.validate().unwrap();
            assert_eq!(counts(&r), want, "{n}");
        }
        let g = Primitive::Grid { x_subdivisions: 8, y_subdivisions: 8, size: 2.0 }.build();
        for (n, want) in [(1, (41, 80, 40)), (2, (25, 40, 16)), (4, (9, 12, 4)), (6, (4, 4, 1))] {
            let r = unsubdivide(&g, n);
            r.validate().unwrap();
            assert_eq!(counts(&r), want, "grid {n}");
            assert_close(area(&r), 4.0, 1e-5, "grid");
            for (c, v) in r.corner_verts.iter().enumerate() {
                assert!((r.uv_maps[0].data[c] - (r.positions[*v as usize].truncate() * 0.5 + 0.5)).length() < 1e-5);
            }
        }
        let t = prim("torus");
        assert_eq!(counts(&unsubdivide(&t, 2)), (144, 288, 144));
        for name in ["uv_sphere", "ico_sphere", "monkey", "cylinder", "cone"] {
            for n in [1, 2, 3, 9] {
                let r = unsubdivide(&prim(name), n);
                r.validate().unwrap();
                if name != "monkey" && n < 9 { assert_eq!(open_edges(&r), 0, "{name} {n}") }
            }
        }
    }
    #[test]
    fn flat_areas_joined() {
        let c = prim("cube");
        let s = crate::subdiv::subdivide(&std::sync::Arc::new(c.clone()), 3, SubdivisionType::Simple, false);
        let r = dissolve(&s, 0.1);
        r.validate().unwrap();
        assert_eq!(counts(&r), (8, 12, 6));
        assert_close(volume(&r), 8.0, 1e-5, "cube");
        // different materials stay apart
        let mut two = s.as_ref().clone();
        two.face_material = (0..two.face_count()).map(|f| (two.face_center(f).x > 0.0) as u32).collect();
        let r = dissolve(&two, 0.1);
        assert_eq!(counts(&r), (12, 20, 10));
        let mut last = usize::MAX;
        for angle in [0.02, 0.2, 0.5, 1.0, 3.2] {
            let r = dissolve(&prim("monkey"), angle);
            r.validate().unwrap();
            assert!(r.face_count() <= last);
            last = r.face_count();
        }
        let r = dissolve(&prim("uv_sphere"), 0.3);
        assert_eq!(open_edges(&r), 0);
    }
}
