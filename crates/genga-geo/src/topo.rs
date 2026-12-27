//! Who touches whom in a mesh, as compact arrays, and walks over it: loops, rings, paths, islands.

use genga_core::*;
use rayon::prelude::*;
use std::{ops::Index, sync::OnceLock};

/// "No element."
pub const NONE: u32 = u32::MAX;

/// Rows of indices: row `i` is `items[offsets[i]..offsets[i + 1]]`.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    offsets: Vec<u32>,
    items: Vec<u32>,
}
impl Rows {
    /// From `(row, item)` pairs; items keep their order within a row.
    pub fn build(rows: usize, pairs: impl Iterator<Item = (u32, u32)> + Clone) -> Rows {
        let mut offsets = vec![0u32; rows + 1];
        for (r, _) in pairs.clone() {
            offsets[r as usize + 1] += 1;
        }
        for i in 0..rows {
            offsets[i + 1] += offsets[i];
        }
        let mut items = vec![0u32; offsets[rows] as usize];
        let mut at = offsets.clone();
        for (r, x) in pairs {
            let a = &mut at[r as usize];
            items[*a as usize] = x;
            *a += 1;
        }
        Rows { offsets, items }
    }
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = &[u32]> {
        (0..self.len()).map(|i| &self[i])
    }
}
impl Index<usize> for Rows {
    type Output = [u32];
    fn index(&self, i: usize) -> &[u32] {
        &self.items[self.offsets[i] as usize..self.offsets[i + 1] as usize]
    }
}

/// Adjacency of one mesh. Each table is made on first use.
pub struct Topo<'a> {
    pub m: &'a Mesh,
    corner_face: OnceLock<Vec<u32>>,
    edge_corners: OnceLock<Rows>,
    vert_corners: OnceLock<Rows>,
    vert_edges: OnceLock<Rows>,
}
impl<'a> Topo<'a> {
    pub fn new(m: &'a Mesh) -> Topo<'a> {
        Topo { m, corner_face: OnceLock::new(), edge_corners: OnceLock::new(), vert_corners: OnceLock::new(), vert_edges: OnceLock::new() }
    }
    /// Face of every corner.
    pub fn corner_face(&self) -> &[u32] {
        self.corner_face.get_or_init(|| {
            let mut v = Vec::with_capacity(self.m.corner_count());
            for f in 0..self.m.face_count() {
                v.resize(self.m.face_offsets[f + 1] as usize, f as u32);
            }
            v
        })
    }
    /// Corners that start each edge: one per face using it.
    pub fn edge_corners(&self) -> &Rows {
        self.edge_corners.get_or_init(|| Rows::build(self.m.edge_count(), self.m.corner_edges.iter().zip(0..).map(|(e, c)| (*e, c))))
    }
    pub fn vert_corners(&self) -> &Rows {
        self.vert_corners.get_or_init(|| Rows::build(self.m.vert_count(), self.m.corner_verts.iter().zip(0..).map(|(v, c)| (*v, c))))
    }
    pub fn vert_edges(&self) -> &Rows {
        self.vert_edges.get_or_init(|| Rows::build(self.m.vert_count(), self.m.edges.iter().zip(0..).flat_map(|(e, i)| [(e[0], i), (e[1], i)])))
    }
    pub fn face_of(&self, corner: u32) -> u32 {
        self.corner_face()[corner as usize]
    }
    /// Next corner around the same face.
    pub fn next(&self, c: u32) -> u32 {
        let f = self.face_of(c) as usize;
        if c + 1 == self.m.face_offsets[f + 1] { self.m.face_offsets[f] } else { c + 1 }
    }
    pub fn prev(&self, c: u32) -> u32 {
        let f = self.face_of(c) as usize;
        if c == self.m.face_offsets[f] { self.m.face_offsets[f + 1] - 1 } else { c - 1 }
    }
    pub fn edge_faces(&self, e: u32) -> impl ExactSizeIterator<Item = u32> + '_ {
        self.edge_corners()[e as usize].iter().map(|c| self.face_of(*c))
    }
    /// Number of faces at an edge.
    pub fn edge_valence(&self, e: u32) -> usize {
        self.edge_corners()[e as usize].len()
    }
    /// The other end of an edge.
    pub fn across(&self, e: u32, v: u32) -> u32 {
        let [a, b] = self.m.edges[e as usize];
        if a == v { b } else { a }
    }
    pub fn find_edge(&self, a: u32, b: u32) -> Option<u32> {
        self.vert_edges()[a as usize].iter().copied().find(|e| self.across(*e, a) == b)
    }
    /// The corner of face `f` at vertex `v`.
    pub fn corner_at(&self, f: u32, v: u32) -> Option<u32> {
        self.m.face_range(f as usize).find(|c| self.m.corner_verts[*c] == v).map(|c| c as u32)
    }
    /// In face `f`, the edge at vertex `v` that is not `e`.
    pub(crate) fn turn(&self, f: u32, v: u32, e: u32) -> Option<u32> {
        let c = self.corner_at(f, v)?;
        let (a, b) = (self.m.corner_edges[c as usize], self.m.corner_edges[self.prev(c) as usize]);
        if a == e { Some(b) } else if b == e { Some(a) } else { None }
    }

    /// The edge that continues `e` beyond its end `v`, or `None` where the loop stops.
    fn loop_step(&self, e: u32, v: u32) -> Option<u32> {
        let at = &self.vert_edges()[v as usize];
        let faces = self.edge_valence(e);
        if faces == 0 {
            // wire: go on while there is only one way
            return (at.len() == 2).then(|| if at[0] == e { at[1] } else { at[0] }).filter(|n| self.edge_valence(*n) == 0);
        }
        if faces > 2 {
            return None;
        }
        // around a face with many sides, like the cap of a cylinder
        if at.len() == 3 && faces == 2 {
            let mut big = self.edge_faces(e).filter(|f| self.m.face_range(*f as usize).len() > 4);
            return match (big.next(), big.next()) {
                (Some(f), None) => self.turn(f, v, e),
                _ => None,
            };
        }
        if at.len() != 4 && !(at.len() == 3 && faces == 1) {
            return None;
        }
        // straight on: two faces further around the vertex
        let step = |f: u32| -> Option<u32> {
            let side = self.turn(f, v, e)?;
            let mut other = self.edge_faces(side).filter(|g| *g != f);
            let g = other.next()?;
            if other.next().is_some() { None } else { self.turn(g, v, side) }
        };
        self.edge_faces(e).find_map(step).filter(|n| *n != e)
    }
    /// The edge loop through `e`, in order. The second value tells whether it closes.
    pub fn edge_loop(&self, e: u32) -> (Vec<u32>, bool) {
        let mut out = vec![e];
        let mut seen = std::collections::HashSet::from([e]);
        for side in 0..2 {
            let (mut cur, mut v) = (e, self.m.edges[e as usize][1 - side]);
            while let Some(n) = self.loop_step(cur, v) {
                if n == e {
                    return (out, true);
                }
                if !seen.insert(n) {
                    break;
                }
                out.push(n);
                v = self.across(n, v);
                cur = n;
            }
            if side == 0 {
                out.reverse();
            }
        }
        (out, false)
    }
    /// The edge ring through `e`: opposite sides of quads. Returns the ring edges in order, the quads
    /// between them, and whether it closes.
    pub fn edge_ring(&self, e: u32) -> (Vec<u32>, Vec<u32>, bool) {
        let (mut edges, mut quads) = (vec![e], vec![]);
        let mut seen = std::collections::HashSet::from([e]);
        let first: Vec<u32> = self.edge_corners()[e as usize].to_vec();
        if first.len() > 2 {
            return (edges, quads, false);
        }
        for (side, c0) in first.into_iter().enumerate() {
            let mut c = c0;
            loop {
                let f = self.face_of(c);
                let r = self.m.face_range(f as usize);
                if r.len() != 4 {
                    break;
                }
                let o = r.start as u32 + (c - r.start as u32 + 2) % 4;
                let n = self.m.corner_edges[o as usize];
                quads.push(f);
                if n == e {
                    return (edges, quads, true);
                }
                if !seen.insert(n) {
                    quads.pop();
                    break;
                }
                edges.push(n);
                let twins = &self.edge_corners()[n as usize];
                if twins.len() != 2 {
                    break;
                }
                c = if twins[0] == o { twins[1] } else { twins[0] };
            }
            if side == 0 {
                edges.reverse();
                quads.reverse();
            }
        }
        (edges, quads, false)
    }
}

/// Chains of edges end to end, as vertex lists. A closed chain does not repeat its first vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub verts: Vec<u32>,
    /// `edges[i]` joins `verts[i]` and the next vertex
    pub edges: Vec<u32>,
    pub closed: bool,
}
/// Sort a set of edges into chains; they are cut where more than two of the edges meet.
pub fn chains(m: &Mesh, edges: &[u32]) -> Vec<Chain> {
    let mut at: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    for (i, e) in edges.iter().enumerate() {
        for v in m.edges[*e as usize] {
            at.entry(v).or_default().push(i as u32);
        }
    }
    let mut used = vec![false; edges.len()];
    let walk = |start: u32, first: u32, used: &mut Vec<bool>| {
        let (mut verts, mut list, mut v, mut i) = (vec![start], vec![], start, first);
        loop {
            used[i as usize] = true;
            let e = edges[i as usize];
            list.push(e);
            let [a, b] = m.edges[e as usize];
            v = if a == v { b } else { a };
            if v == start {
                return Chain { verts, edges: list, closed: true };
            }
            verts.push(v);
            match at[&v].iter().find(|j| !used[**j as usize]) {
                Some(j) if at[&v].len() == 2 => i = *j,
                _ => return Chain { verts, edges: list, closed: false },
            }
        }
    };
    let mut out = vec![];
    // open ends first, so that chains are not started in the middle
    for ends in [true, false] {
        for (i, e) in edges.iter().enumerate() {
            for v in m.edges[*e as usize] {
                if !used[i] && (!ends || at[&v].len() != 2) {
                    out.push(walk(v, i as u32, &mut used));
                }
            }
        }
    }
    out
}
/// Open borders as loops of corners' vertices, running opposite to the faces beside them: a face made
/// from such a loop fits the mesh. Loops that pass a vertex twice are cut there.
pub fn boundary_loops(t: &Topo) -> Vec<Vec<u32>> {
    let m = t.m;
    let ec = t.edge_corners();
    let mut next: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    let mut starts = vec![];
    for e in 0..m.edge_count() {
        if let [c] = ec[e] {
            let (a, b) = (m.corner_verts[c as usize], m.corner_verts[t.next(c) as usize]);
            next.entry(b).or_default().push(a);
            starts.push(b);
        }
    }
    let mut out = vec![];
    for s in starts {
        let (mut path, mut at) = (vec![s], std::collections::HashMap::from([(s, 0usize)]));
        while let Some(n) = path.last().and_then(|v| next.get_mut(v)).and_then(|n| n.pop()) {
            if let Some(i) = at.get(&n).copied() {
                let ring = path.split_off(i);
                ring.iter().for_each(|v| {
                    at.remove(v);
                });
                if ring.len() > 2 {
                    out.push(ring);
                }
            }
            at.insert(n, path.len());
            path.push(n);
        }
    }
    out
}

/// Union-find with path halving.
pub struct Union(Vec<u32>);
impl Union {
    pub fn new(n: usize) -> Self {
        Union((0..n as u32).collect())
    }
    pub fn find(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }
    /// The smaller root wins, so numbering is stable. Returns whether they were apart.
    pub fn join(&mut self, a: u32, b: u32) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b) as usize] = a.min(b);
        a != b
    }
    /// Group number of every element, counting from 0 in order of appearance, and how many there are.
    pub fn groups(mut self) -> (Vec<u32>, usize) {
        let mut id = vec![NONE; self.0.len()];
        let mut n = 0;
        let g = (0..self.0.len() as u32)
            .map(|i| {
                let r = self.find(i) as usize;
                if id[r] == NONE {
                    id[r] = n;
                    n += 1;
                }
                id[r]
            })
            .collect();
        (g, n as usize)
    }
}
/// Connected pieces: group of every vertex, and the number of groups (loose vertices count).
pub fn vert_islands(m: &Mesh) -> (Vec<u32>, usize) {
    let mut u = Union::new(m.vert_count());
    for e in &m.edges {
        u.join(e[0], e[1]);
    }
    u.groups()
}
/// Faces connected across edges for which `joined(edge)` holds.
pub fn face_islands(t: &Topo, joined: impl Fn(u32) -> bool) -> (Vec<u32>, usize) {
    let mut u = Union::new(t.m.face_count());
    for (e, corners) in t.edge_corners().iter().enumerate() {
        if corners.len() > 1 && joined(e as u32) {
            for w in corners.windows(2) {
                u.join(t.face_of(w[0]), t.face_of(w[1]));
            }
        }
    }
    u.groups()
}

/// What a shortest path runs over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// vertices along edges
    Verts,
    /// faces across edges
    Faces,
}
/// Shortest path between two vertices or two faces, both ends included.
pub fn shortest_path(t: &Topo, over: Over, from: u32, to: u32) -> Option<Vec<u32>> {
    let m = t.m;
    let n = if over == Over::Verts { m.vert_count() } else { m.face_count() };
    if from as usize >= n || to as usize >= n {
        return None;
    }
    let place = |i: u32| if over == Over::Verts { m.positions[i as usize] } else { m.face_center(i as usize) };
    let goal = place(to);
    let mut came = std::collections::HashMap::from([(from, (NONE, 0f32))]);
    let mut done = std::collections::HashSet::new();
    let mut heap = std::collections::BinaryHeap::from([(Nearest(place(from).distance(goal)), from)]);
    while let Some((_, i)) = heap.pop() {
        if i == to {
            let mut path = vec![to];
            while came[path.last().unwrap()].0 != NONE {
                path.push(came[path.last().unwrap()].0);
            }
            path.reverse();
            return Some(path);
        }
        if !done.insert(i) {
            continue;
        }
        let (p, d) = (place(i), came[&i].1);
        let mut visit = |j: u32| {
            let q = place(j);
            let len = d + p.distance(q);
            if came.get(&j).is_none_or(|c| len < c.1) {
                came.insert(j, (i, len));
                heap.push((Nearest(len + q.distance(goal)), j));
            }
        };
        match over {
            Over::Verts => t.vert_edges()[i as usize].iter().for_each(|e| visit(t.across(*e, i))),
            Over::Faces => m.corner_edges[m.face_range(i as usize)].iter().for_each(|e| t.edge_faces(*e).filter(|f| *f != i).for_each(&mut visit)),
        }
    }
    None
}
/// Orders a max-heap by smallest number first.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Nearest(pub f32);
impl Eq for Nearest {}
impl PartialOrd for Nearest {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Nearest {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0)
    }
}

/// Pairs of vertices grouped by their lower vertex, so that equal pairs (in either direction) are
/// found without a hash table: neighbours in the mesh stay neighbours in memory.
pub(crate) struct Pairs {
    /// per vertex where its group starts
    start: Vec<u32>,
    /// upper vertex and number of the pair, sorted within a group
    items: Vec<(u32, u32)>,
}
impl Pairs {
    pub fn new(verts: usize, pairs: &[[u32; 2]]) -> Pairs {
        let mut start = vec![0u32; verts + 2];
        pairs.iter().for_each(|[a, b]| start[*a.min(b) as usize + 2] += 1);
        for i in 2..start.len() {
            start[i] += start[i - 1];
        }
        let mut items = vec![(0, 0); pairs.len()];
        for ([a, b], i) in pairs.iter().zip(0..) {
            let at = &mut start[*a.min(b) as usize + 1];
            items[*at as usize] = (*a.max(b), i);
            *at += 1;
        }
        // sort the groups, many at a time
        let (mut parts, mut rest, mut done, mut from) = (vec![], &mut items[..], 0, 0);
        for v in 1..=verts {
            let end = start[v] as usize;
            if end - done >= 1 << 16 || v == verts {
                let (part, more) = rest.split_at_mut(end - done);
                parts.push((from..v, done, part));
                (rest, done, from) = (more, end, v);
            }
        }
        parts.into_par_iter().for_each(|(verts, at, part)| {
            for v in verts {
                part[start[v] as usize - at..start[v + 1] as usize - at].sort_unstable();
            }
        });
        Pairs { start, items }
    }
    fn group(&self, v: u32) -> &[(u32, u32)] {
        &self.items[self.start[v as usize] as usize..self.start[v as usize + 1] as usize]
    }
    /// For every pair the first one that is equal to it.
    pub fn firsts(&self) -> Vec<u32> {
        let mut out = vec![0; self.items.len()];
        for w in self.start[..self.start.len() - 1].windows(2) {
            self.items[w[0] as usize..w[1] as usize].chunk_by(|a, b| a.0 == b.0).for_each(|same| same.iter().for_each(|i| out[i.1 as usize] = same[0].1));
        }
        out
    }
    /// The first pair that joins `a` and `b`.
    pub fn find(&self, a: u32, b: u32) -> Option<u32> {
        let (g, hi) = (self.group(a.min(b)), a.max(b));
        g.get(g.partition_point(|i| i.0 < hi)).filter(|i| i.0 == hi).map(|i| i.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prim(v: Value) -> Mesh {
        serde_json::from_value::<Primitive>(v).unwrap().build()
    }
    fn edge(m: &Mesh, a: u32, b: u32) -> u32 {
        Topo::new(m).find_edge(a, b).unwrap()
    }
    /// numbers from Blender 5.3.1's edge loop and edge ring selection
    #[test]
    fn loops_and_rings_like_blender() {
        let cube = prim(json!({"shape": "cube"}));
        let grid = prim(json!({"shape": "grid", "x_subdivisions": 4, "y_subdivisions": 4}));
        let cyl = prim(json!({"shape": "cylinder", "vertices": 8}));
        let torus = prim(json!({"shape": "torus", "major_segments": 12, "minor_segments": 8}));
        let ball = prim(json!({"shape": "uv_sphere", "segments": 16, "rings": 8}));
        let ico = prim(json!({"shape": "ico_sphere"}));
        for (what, m, a, b, len, ring) in [
            ("cube", &cube, 0, 1, 1, 4),
            ("inner", &grid, 6, 7, 4, 5),
            ("border", &grid, 0, 1, 4, 5),
            ("into the border", &grid, 1, 6, 4, 5),
            ("rim", &cyl, 0, 1, 8, 2),
            ("side", &cyl, 0, 8, 1, 8),
            ("minor", &torus, 0, 1, 8, 12),
            ("major", &torus, 0, 8, 12, 8),
            ("parallel", &ball, 1, 2, 16, 7),
            ("meridian", &ball, 2, 18, 8, 16),
            ("pole", &ball, 0, 2, 8, 1),
            ("ico", &ico, 0, 12, 1, 1),
        ] {
            let t = Topo::new(m);
            let e = edge(m, a, b);
            assert_eq!(t.edge_loop(e).0.len(), len, "loop: {what}");
            assert_eq!(t.edge_ring(e).0.len(), ring, "ring: {what}");
        }
        let t = Topo::new(&torus);
        assert!(t.edge_loop(edge(&torus, 0, 1)).1 && t.edge_ring(edge(&torus, 0, 1)).2);
        let (_, quads, closed) = Topo::new(&grid).edge_ring(edge(&grid, 6, 7));
        assert!(quads.len() == 4 && !closed);
    }
    #[test]
    fn chains_borders_and_paths() {
        let grid = prim(json!({"shape": "grid", "x_subdivisions": 4, "y_subdivisions": 4}));
        let t = Topo::new(&grid);
        let b = boundary_loops(&t);
        assert_eq!((b.len(), b[0].len()), (1, 16));
        // runs the other way round than the faces: clockwise from above
        let area: f32 = (0..16).map(|i| grid.positions[b[0][i] as usize].truncate().perp_dot(grid.positions[b[0][(i + 1) % 16] as usize].truncate())).sum();
        assert!(area < 0.0);
        let border: Vec<u32> = (0..40).filter(|e| t.edge_valence(*e) == 1).collect();
        let c = chains(&grid, &border);
        assert!(c.len() == 1 && c[0].closed && c[0].verts.len() == 16);
        assert_eq!(shortest_path(&t, Over::Verts, 0, 24).unwrap().len(), 9);
        assert_eq!(shortest_path(&t, Over::Faces, 0, 3).unwrap(), [0, 1, 2, 3]);
        assert_eq!(vert_islands(&prim(json!({"shape": "monkey"}))).1, 10);
    }
}
