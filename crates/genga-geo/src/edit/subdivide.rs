//! Subdivide and loop cut: new vertices on edges, and faces divided to match.

use super::*;

/// New vertices on edges, numbered along each edge from `edges[e][0]`.
pub(super) struct Cuts {
    /// first new vertex per edge, or [`NONE`]
    pub first: Vec<u32>,
    pub n: usize,
    /// position along the edge, by new vertex
    pub t: Vec<f32>,
    base: u32,
}
impl Cuts {
    pub fn new(m: &Mesh, n: usize) -> Cuts {
        Cuts { first: vec![NONE; m.edge_count()], n, t: vec![], base: m.vert_count() as u32 }
    }
    /// Cut an edge at these fractions (ascending). `place` moves the new vertices.
    pub fn add(&mut self, b: &mut Build, e: u32, at: impl Iterator<Item = f32>, place: impl Fn(f32, Vec3) -> Vec3) {
        let [x, y] = b.m.edges[e as usize];
        let (p, q) = (b.m.positions[x as usize], b.m.positions[y as usize]);
        for (i, t) in at.enumerate() {
            let s = b.lerp(Src::copy(x), Src::copy(y), t);
            let v = b.vert(place(t, p.lerp(q, t)), s);
            if i == 0 {
                self.first[e as usize] = v;
            }
            self.t.push(t);
        }
        // attributes of the pieces
        let mut last = x;
        for i in 0..self.n as u32 {
            b.style(last, self.first[e as usize] + i, e);
            last = self.first[e as usize] + i;
        }
        b.style(last, y, e);
    }
    /// New vertices on the edge of corner `c`, in the direction of the face.
    fn on(&self, b: &mut Build, t: &Topo, c: u32) -> Vec<(u32, Src)> {
        let m = t.m;
        let e = m.corner_edges[c as usize] as usize;
        if self.first[e] == NONE {
            return vec![];
        }
        let forward = m.edges[e][0] == m.corner_verts[c as usize];
        let (s, d) = (Src::copy(c), Src::copy(t.next(c)));
        (0..self.n as u32)
            .map(|i| {
                let v = self.first[e] + if forward { i } else { self.n as u32 - 1 - i };
                let x = self.t[(v - self.base) as usize];
                (v, b.lerp(s, d, if forward { x } else { 1.0 - x }))
            })
            .collect()
    }
    /// The face as a polygon that includes the new vertices.
    pub fn ring(&self, b: &mut Build, t: &Topo, f: u32) -> Vec<(u32, Src)> {
        let mut out = vec![];
        for c in t.m.face_range(f as usize) {
            out.push((t.m.corner_verts[c], Src::copy(c as u32)));
            out.extend(self.on(b, t, c as u32));
        }
        out
    }
    /// Cut wires and give untouched faces beside a cut their new corners.
    fn finish_rest(&self, b: &mut Build, t: &Topo, done: &[bool]) {
        let m = t.m;
        for e in 0..m.edge_count() {
            if self.first[e] != NONE && t.edge_corners()[e].is_empty() {
                b.kill_edge(e as u32);
                let mut last = m.edges[e][0];
                for i in 0..self.n as u32 {
                    b.edge(last, self.first[e] + i, e as u32);
                    last = self.first[e] + i;
                }
                b.edge(last, m.edges[e][1], e as u32);
            }
        }
        for f in 0..m.face_count() {
            if !done[f] && m.corner_edges[m.face_range(f)].iter().any(|e| self.first[*e as usize] != NONE) {
                let r = self.ring(b, t, f as u32);
                b.kill_face(f as u32);
                b.face(f as u32, r);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subdivide {
    /// new vertices per edge
    pub cuts: u32,
    /// 0 = flat, 1 = bulge along the curvature the normals describe
    pub smooth: f32,
    /// divide faces with more than four corners into quads instead of only adding corners to them
    pub ngons: bool,
    /// random displacement, relative to edge length
    pub fractal: f32,
    pub seed: u64,
}
impl Default for Subdivide {
    fn default() -> Self {
        Subdivide { cuts: 1, smooth: 0.0, ngons: true, fractal: 0.0, seed: 0 }
    }
}

/// Point at `t` on the arc from `p` to `q` whose ends are at right angles to the normals.
pub(super) fn arc((p, n): (Vec3, Vec3), (q, k): (Vec3, Vec3), t: f32, smooth: f32) -> Vec3 {
    let flat = p.lerp(q, t);
    let l = p.distance(q);
    if smooth == 0.0 || l < 1e-20 {
        return flat;
    }
    let d = (q - p) / l;
    let half = ((-n.dot(d)).clamp(-0.98, 0.98).asin() + k.dot(d).clamp(-0.98, 0.98).asin()) * 0.5;
    let up = (n + k) - d * (n + k).dot(d);
    if half.abs() < 1e-4 || up.length_squared() < 1e-12 {
        return flat;
    }
    let r = l * 0.5 / half.sin();
    let a = half * (2.0 * t - 1.0);
    let round = (p + q) * 0.5 + d * (r * a.sin()) + up.normalize() * (r * (a.cos() - half.cos()));
    flat.lerp(round, smooth)
}

/// Divide edges and the faces between them. Faces that share only one cut edge just get the new
/// corners, so there are never T-junctions.
pub fn subdivide(m: &Mesh, edges: &[u32], o: &Subdivide) -> Edited {
    let n = o.cuts.clamp(1, 1000) as usize;
    let t = Topo::new(m);
    let mut b = Build::new(m);
    let normals = if o.smooth != 0.0 { m.vert_normals() } else { vec![] };
    let normal = |v: u32| normals.get(v as usize).copied().unwrap_or(Vec3::Z);
    let mut cuts = Cuts::new(m, n);
    for e in edges {
        let [x, y] = m.edges[*e as usize];
        let ends = ((m.positions[x as usize], normal(x)), (m.positions[y as usize], normal(y)));
        cuts.add(&mut b, *e, (1..=n).map(|i| i as f32 / (n + 1) as f32), |t, _| arc(ends.0, ends.1, t, o.smooth));
    }
    let mut out = vec![];
    let mut done = vec![false; m.face_count()];
    for f in 0..m.face_count() as u32 {
        let r = m.face_range(f as usize);
        let cut = r.clone().filter(|c| cuts.first[m.corner_edges[*c] as usize] != NONE).count();
        if cut > 1 && divide(&mut b, &t, &cuts, f, o, &normal, &mut out) {
            done[f as usize] = true;
        }
    }
    cuts.finish_rest(&mut b, &t, &done);
    if o.fractal != 0.0 {
        // about as far as the edges the vertex came from are long
        for e in edges {
            let [x, y] = m.edges[*e as usize];
            let l = m.positions[x as usize].distance(m.positions[y as usize]);
            for i in 0..n as u32 {
                let v = cuts.first[*e as usize] + i;
                shake(&mut b, v, l * o.fractal, o.seed);
            }
        }
        let first_inner = m.vert_count() as u32 + cuts.t.len() as u32;
        let l = edges.iter().map(|e| { let [x, y] = m.edges[*e as usize]; m.positions[x as usize].distance(m.positions[y as usize]) }).sum::<f32>() / edges.len().max(1) as f32;
        let total = b.vert_total();
        (first_inner..total).for_each(|v| shake(&mut b, v, l * o.fractal, o.seed));
    }
    let new = b.vert_total();
    let r = b.finish();
    let mut res = Edited::new(r.mesh);
    res.faces = out.iter().filter(|f| **f != NONE).map(|f| r.faces[*f as usize]).filter(|f| *f != NONE).collect();
    if res.faces.is_empty() {
        // single edges: select their pieces
        let v: Vec<bool> = { let mut v = vec![false; res.mesh.vert_count()]; (m.vert_count() as u32..new).for_each(|x| v[r.verts[x as usize] as usize] = true); edges.iter().flat_map(|e| m.edges[*e as usize]).for_each(|x| v[r.verts[x as usize] as usize] = true); v };
        res.edges = (0..res.mesh.edge_count() as u32).filter(|e| res.mesh.edges[*e as usize].iter().all(|x| v[*x as usize]) && res.mesh.edges[*e as usize].iter().any(|x| *x >= r.verts[m.vert_count()])).collect();
    }
    res
}
fn shake(b: &mut Build, v: u32, amount: f32, seed: u64) {
    let mut r = Rng::new(seed.wrapping_mul(0x1_0000_0001).wrapping_add(v as u64));
    let p = b.position(v) + r.unit_vec3() * r.f32() * amount * 0.5;
    b.set_position(v, p);
}

type Corner = (u32, Src);

/// Divide one face according to which of its edges are cut. `false`: no pattern, leave it whole.
fn divide(b: &mut Build, t: &Topo, cuts: &Cuts, f: u32, o: &Subdivide, normal: &dyn Fn(u32) -> Vec3, out: &mut Vec<u32>) -> bool {
    let m = t.m;
    let n = cuts.n;
    let r = m.face_range(f as usize);
    let k = r.len();
    let flags: Vec<bool> = r.clone().map(|c| cuts.first[m.corner_edges[c] as usize] != NONE).collect();
    let count = flags.iter().filter(|x| **x).count();
    // corners and side points starting at corner `s`
    let corner = |i: usize| { let c = r.start + i % k; (m.corner_verts[c], Src::copy(c as u32)) };
    let side = |b: &mut Build, i: usize| cuts.on(b, t, (r.start + i % k) as u32);
    let mut emit = |b: &mut Build, c: &[Corner]| out.push(b.face(f, c.iter().copied()));
    match (k, count) {
        (4, 4) => {
            let s: Vec<Vec<Corner>> = (0..4).map(|i| side(b, i)).collect();
            quad_grid(b, [corner(0), corner(1), corner(2), corner(3)], &s, o.smooth, normal, &mut emit);
        }
        (3, 3) => {
            let s: Vec<Vec<Corner>> = (0..3).map(|i| side(b, i)).collect();
            tri_grid(b, [corner(0), corner(1), corner(2)], &s, o.smooth, normal, &mut emit);
        }
        (4, 2) if flags[0] == flags[2] => {
            // strips between two opposite edges
            let i = if flags[0] { 0 } else { 1 };
            let (lo, hi) = (side(b, i), side(b, i + 2));
            let mut last = [corner(i), corner(i + 3)];
            for j in 0..n {
                let next = [lo[j], hi[n - 1 - j]];
                emit(b, &[last[0], next[0], next[1], last[1]]);
                last = next;
            }
            emit(b, &[last[0], corner(i + 1), corner(i + 2), last[1]]);
        }
        (3 | 4, 2) => {
            // two edges that meet: strips around their common corner
            let i = (0..k).find(|i| flags[*i] && flags[(i + 1) % k]).unwrap();
            let (a, c) = (side(b, i), side(b, i + 1));
            emit(b, &[a[n - 1], corner(i + 1), c[0]]);
            for j in 1..n {
                emit(b, &[a[n - 1 - j], a[n - j], c[j - 1], c[j]]);
            }
            let mut rest = vec![corner(i), a[0], c[n - 1]];
            rest.extend((2..k).map(|j| corner(i + j)));
            emit(b, &rest);
        }
        (4, 3) => {
            // strips, and a fan at the end that has cuts on all three sides
            let i = (0..4).find(|i| !flags[*i]).unwrap() + 1;
            let (a, s, c) = (side(b, i), side(b, i + 1), side(b, i + 2));
            let mut last = [corner(i), corner(i + 3)];
            for j in 0..n {
                let next = [a[j], c[n - 1 - j]];
                emit(b, &[last[0], next[0], next[1], last[1]]);
                last = next;
            }
            let mut far = vec![corner(i + 1)];
            far.extend(s);
            far.push(corner(i + 2));
            let h = far.len() / 2;
            for j in 0..far.len() - 1 {
                emit(b, &[last[if j < h { 0 } else { 1 }], far[j], far[j + 1]]);
            }
            emit(b, &[last[0], far[h], last[1]]);
        }
        _ if k > 4 && count == k && o.ngons => ngon_quads(b, t, cuts, f, o.smooth, normal, &mut emit),
        _ => return false,
    }
    b.kill_face(f);
    true
}

/// Data and place of a point inside a patch.
fn inner(b: &mut Build, corners: &[Corner], w: &[f32], p: Vec3) -> Corner {
    let vs: Vec<(Src, f32)> = corners.iter().zip(w).map(|(c, w)| (Src::copy(c.0), *w)).collect();
    let cs: Vec<(Src, f32)> = corners.iter().zip(w).map(|(c, w)| (c.1, *w)).collect();
    let (s, c) = (b.blend(&vs), b.blend(&cs));
    (b.vert(p, s), c)
}
fn quad_grid(b: &mut Build, c: [Corner; 4], s: &[Vec<Corner>], smooth: f32, normal: &dyn Fn(u32) -> Vec3, emit: &mut dyn FnMut(&mut Build, &[Corner])) {
    let n = s[0].len();
    let w = n + 2;
    let mut g = vec![(NONE, Src::DEFAULT); w * w];
    (g[0], g[w - 1], g[w * w - 1], g[w * (w - 1)]) = (c[0], c[1], c[2], c[3]);
    for i in 0..n {
        g[i + 1] = s[0][i];
        g[(i + 1) * w + w - 1] = s[1][i];
        g[(w - 1) * w + w - 2 - i] = s[2][i];
        g[(w - 2 - i) * w] = s[3][i];
    }
    let nc = c.map(|c| normal(c.0));
    let mix = |a: usize, b: usize, t: f32| nc[a].lerp(nc[b], t).normalize_or(Vec3::Z);
    for j in 1..=n {
        for i in 1..=n {
            let (u, v) = (i as f32 / (n + 1) as f32, j as f32 / (n + 1) as f32);
            let at = |k: usize| b.position(g[k].0);
            let across = arc((at(j * w), mix(0, 3, v)), (at(j * w + w - 1), mix(1, 2, v)), u, smooth);
            let along = arc((at(i), mix(0, 1, u)), (at((w - 1) * w + i), mix(3, 2, u)), v, smooth);
            let p = (across + along) * 0.5;
            g[j * w + i] = inner(b, &c, &[(1.0 - u) * (1.0 - v), u * (1.0 - v), u * v, (1.0 - u) * v], p);
        }
    }
    for j in 0..=n {
        for i in 0..=n {
            emit(b, &[g[j * w + i], g[j * w + i + 1], g[(j + 1) * w + i + 1], g[(j + 1) * w + i]]);
        }
    }
}
fn tri_grid(b: &mut Build, c: [Corner; 3], s: &[Vec<Corner>], smooth: f32, normal: &dyn Fn(u32) -> Vec3, emit: &mut dyn FnMut(&mut Build, &[Corner])) {
    let n = s[0].len();
    // rows run from edge 0-1 up to corner 2; row j has n + 2 - j points
    let nc = c.map(|c| normal(c.0));
    let mix = |a: usize, b: usize, t: f32| nc[a].lerp(nc[b], t).normalize_or(Vec3::Z);
    let l = (n + 1) as f32;
    let mut rows: Vec<Vec<Corner>> = vec![];
    for j in 0..n + 2 {
        let len = n + 2 - j;
        let mut row = vec![];
        for i in 0..len {
            let p = if j == 0 {
                if i == 0 { c[0] } else if i == n + 1 { c[1] } else { s[0][i - 1] }
            } else if j == n + 1 {
                c[2]
            } else if i == 0 {
                s[2][n - j]
            } else if i == len - 1 {
                s[1][j - 1]
            } else {
                let (u, v) = (i as f32 / l, j as f32 / l);
                let w = 1.0 - u - v;
                // along the three grid lines through this point
                let e0 = |b: &Build, t: f32| b.position(s[0][(t * l).round() as usize - 1].0);
                let e1 = |b: &Build, t: f32| b.position(s[1][(t * l).round() as usize - 1].0);
                let e2 = |b: &Build, t: f32| b.position(s[2][(t * l).round() as usize - 1].0);
                let a = arc((e2(b, 1.0 - v), mix(2, 0, 1.0 - v)), (e1(b, v), mix(1, 2, v)), u / (1.0 - v), smooth);
                let d = arc((e0(b, u), mix(0, 1, u)), (e1(b, 1.0 - u), mix(1, 2, 1.0 - u)), v / (1.0 - u), smooth);
                let e = arc((e0(b, 1.0 - w), mix(0, 1, 1.0 - w)), (e2(b, w), mix(2, 0, w)), v / (1.0 - w), smooth);
                inner(b, &c, &[w, u, v], (a + d + e) / 3.0)
            };
            row.push(p);
        }
        rows.push(row);
    }
    for j in 0..=n {
        for i in 0..rows[j].len() - 1 {
            emit(b, &[rows[j][i], rows[j][i + 1], rows[j + 1][i]]);
            if i + 1 < rows[j + 1].len() {
                emit(b, &[rows[j][i + 1], rows[j + 1][i + 1], rows[j + 1][i]]);
            }
        }
    }
}
/// A polygon as quads: a patch at every corner, and for an even number of cuts strips between them
/// and a smaller polygon in the middle.
fn ngon_quads(b: &mut Build, t: &Topo, cuts: &Cuts, f: u32, smooth: f32, normal: &dyn Fn(u32) -> Vec3, emit: &mut dyn FnMut(&mut Build, &[Corner])) {
    let m = t.m;
    let r = m.face_range(f as usize);
    let (n, k) = (cuts.n, r.len());
    let c: Vec<Corner> = r.clone().map(|c| (m.corner_verts[c], Src::copy(c as u32))).collect();
    let s: Vec<Vec<Corner>> = r.clone().map(|x| cuts.on(b, t, x as u32)).collect();
    let mid = m.face_center(f as usize);
    // how a point inside rises when smooth
    let lift = |p: Vec3| {
        if smooth == 0.0 { return p }
        let up: Vec3 = c.iter().map(|c| { let n = normal(c.0); n * (m.positions[c.0 as usize] - p).dot(n) }).sum::<Vec3>() / k as f32;
        p + up * smooth
    };
    let odd = n % 2 == 1;
    let h = n / 2; // points per half edge, without the middle one
    // the middle: one vertex, or a smaller polygon
    let shrink = if odd { 0.0 } else { 1.0 / (n + 1) as f32 };
    let all = vec![1.0 / k as f32; k];
    let core: Vec<Corner> = if odd {
        vec![inner(b, &c, &all, lift(mid)); k]
    } else {
        (0..k).map(|i| { let mut w: Vec<f32> = all.iter().map(|x| x * (1.0 - shrink)).collect(); w[i] += shrink; inner(b, &c, &w, lift(mid.lerp(m.positions[c[i].0 as usize], shrink))) }).collect()
    };
    // spokes: from each edge's middle (or the two points around it) to the middle
    let rows = h + odd as usize; // quads along one side of a corner patch
    let spoke = |b: &mut Build, from: Corner, to: Corner| -> Vec<Corner> {
        let (p, q) = (b.position(from.0), b.position(to.0));
        let mut v = vec![from];
        for j in 1..rows {
            let x = j as f32 / rows as f32;
            let vs = (b.vert_src(from.0), b.vert_src(to.0));
            let (sv, sc) = (b.lerp(vs.0, vs.1, x), b.lerp(from.1, to.1, x));
            v.push((b.vert(p.lerp(q, x), sv), sc));
        }
        v.push(to);
        v
    };
    // spokes[i] = (before the middle of edge i, after it), seen from corner i
    let spokes: Vec<(Vec<Corner>, Vec<Corner>)> = (0..k)
        .map(|i| {
            if odd {
                let x = spoke(b, s[i][h], core[i]);
                (x.clone(), x)
            } else {
                (spoke(b, s[i][h - 1], core[i]), spoke(b, s[i][h], core[(i + 1) % k]))
            }
        })
        .collect();
    for i in 0..k {
        let p = (i + k - 1) % k;
        // patch: corner i, along edge i to its spoke, and back along edge p
        let (right, left) = (&spokes[i].0, &spokes[p].1);
        let bottom: Vec<Corner> = std::iter::once(c[i]).chain(s[i][..rows].iter().copied()).collect();
        let side: Vec<Corner> = std::iter::once(c[i]).chain(s[p].iter().rev().take(rows).copied()).collect();
        let w = rows + 1;
        let mut g = vec![(NONE, Src::DEFAULT); w * w];
        for j in 0..w {
            g[j] = bottom[j];
            g[j * w] = side[j];
            g[j * w + w - 1] = right[j];
            g[(w - 1) * w + j] = left[j];
        }
        for y in 1..rows {
            for x in 1..rows {
                let (u, v) = (x as f32 / rows as f32, y as f32 / rows as f32);
                let corners = [g[0], g[w - 1], g[w * w - 1], g[(w - 1) * w]];
                let wt = [(1.0 - u) * (1.0 - v), u * (1.0 - v), u * v, (1.0 - u) * v];
                let pos: Vec3 = corners.iter().zip(wt).map(|(c, w)| b.position(c.0) * w).sum();
                let vs: Vec<(Src, f32)> = corners.iter().zip(wt).map(|(c, w)| (b.vert_src(c.0), w)).collect();
                let cs: Vec<(Src, f32)> = corners.iter().zip(wt).map(|(c, w)| (c.1, w)).collect();
                let (sv, sc) = (b.blend(&vs), b.blend(&cs));
                g[y * w + x] = (b.vert(pos, sv), sc);
            }
        }
        for y in 0..rows {
            for x in 0..rows {
                emit(b, &[g[y * w + x], g[y * w + x + 1], g[(y + 1) * w + x + 1], g[(y + 1) * w + x]]);
            }
        }
        if !odd {
            let (a, d) = &spokes[i];
            for j in 0..rows {
                emit(b, &[a[j], d[j], d[j + 1], a[j + 1]]);
            }
        }
    }
    if !odd {
        emit(b, &core);
    }
}

/// Cut a loop of quads across the ring of edges through `edge`. `slide` from -1 to 1 moves the cuts
/// towards the edge's first or second vertex.
pub fn loop_cut(m: &Mesh, edge: u32, count: u32, slide: f32, smooth: f32) -> Result<Edited> {
    let n = count.clamp(1, 1000) as usize;
    let t = Topo::new(m);
    let (ring, quads, _) = t.edge_ring(edge);
    if quads.is_empty() {
        return Err(Error::invalid(format!("edge {edge} is not a side of any quad, so no loop can be cut through it")));
    }
    let slide = slide.clamp(-0.999, 0.999);
    // which end of each ring edge is on the low side
    let mut low = vec![NONE; m.edge_count()];
    low[edge as usize] = m.edges[edge as usize][0];
    let start = ring.iter().position(|e| *e == edge).unwrap();
    let pass = |q: u32, from: u32, low: &mut Vec<u32>| {
        let r = m.face_range(q as usize);
        let i = r.clone().position(|c| m.corner_edges[c] == from).unwrap();
        let v = |k: usize| m.corner_verts[r.start + (i + k) % 4];
        let to = m.corner_edges[r.start + (i + 2) % 4] as usize;
        if low[to] == NONE {
            low[to] = if low[from as usize] == v(0) { v(3) } else { v(2) };
        }
    };
    for i in start..quads.len() {
        pass(quads[i], ring[i], &mut low);
    }
    for i in (0..start.min(quads.len())).rev() {
        pass(quads[i], ring[i + 1], &mut low);
    }
    let normals = if smooth != 0.0 { m.vert_normals() } else { vec![] };
    let mut b = Build::new(m);
    let mut cuts = Cuts::new(m, n);
    for e in &ring {
        let [x, y] = m.edges[*e as usize];
        let s = if low[*e as usize] == x { slide } else { -slide };
        let ends = (x, y);
        cuts.add(&mut b, *e, (1..=n).map(|i| (i as f32 + s) / (n + 1) as f32), |t, p| if normals.is_empty() { p } else { arc((m.positions[ends.0 as usize], normals[ends.0 as usize]), (m.positions[ends.1 as usize], normals[ends.1 as usize]), t, smooth) });
    }
    let mut done = vec![false; m.face_count()];
    let mut faces = vec![];
    for q in &quads {
        if !std::mem::replace(&mut done[*q as usize], true) {
            divide(&mut b, &t, &cuts, *q, &Subdivide::default(), &|v| normals.get(v as usize).copied().unwrap_or(Vec3::Z), &mut faces);
        }
    }
    cuts.finish_rest(&mut b, &t, &done);
    let (first, last) = (m.vert_count() as u32, b.vert_total());
    let r = b.finish();
    let mut out = Edited::new(r.mesh);
    // the new loops themselves: edges between new vertices that run across the quads
    let on_edge = |v: u32| (v >= first && v < last).then(|| (v - first) as usize / n);
    let back: std::collections::HashMap<u32, u32> = (first..last).map(|v| (r.verts[v as usize], v)).collect();
    out.edges = (0..out.mesh.edge_count() as u32)
        .filter(|e| {
            let [x, y] = out.mesh.edges[*e as usize].map(|v| back.get(&v).copied().and_then(on_edge));
            matches!((x, y), (Some(a), Some(b)) if a != b)
        })
        .collect();
    Ok(out)
}
