//! Finding seams: where to tear a surface so that it lies flat without much distortion.

use super::*;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// How [`find_seams`] decides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoSeams {
    /// tear edges bent by more than this (radians)
    pub angle: f32,
    /// go on cutting while lengths are off by more than this on average (1.25 = a quarter)
    pub stretch: f32,
    /// at most this many extra cuts per part
    pub cuts: u32,
}
impl Default for AutoSeams {
    fn default() -> Self {
        AutoSeams { angle: 66f32.to_radians(), stretch: 1.25, cuts: 12 }
    }
}
/// Seams for the chosen faces: the marked ones, sharp edges, and as many cuts as it takes to open
/// closed shapes and flatten the rest. One flag per edge.
pub fn find_seams(t: &Topo, chosen: Option<&[bool]>, o: &AutoSeams, size: Vec3) -> Vec<bool> {
    let m = t.m;
    let bend = crate::select::bend_angles(t);
    let mut cut: Vec<bool> = (0..m.edge_count()).map(|e| m.edge_seam.get(e).is_some_and(|s| *s != 0) || bend[e] > o.angle).collect();
    // cuts like to follow edges that are bent anyway
    let cost = |e: u32| {
        let [a, b] = m.edges[e as usize].map(|v| m.positions[v as usize] * size);
        a.distance(b) / (1.0 + 3.0 * bend[e as usize]) + 1e-12
    };
    let mut open: Option<Vec<bool>> = chosen.map(|c| c.to_vec());
    for round in 0..64 {
        let c = Charts::new(t, open.as_deref(), |e, _, _| cut[e as usize]);
        if c.faces.is_empty() {
            break;
        }
        let local = local_points(t, &c);
        let more: Vec<Vec<u32>> = (0..c.faces.len()).into_par_iter().map(|i| improve(t, &c, i, &local, o, size, round, &cost)).collect();
        // charts that are good now need not be looked at again
        let mut next = vec![false; m.face_count()];
        for (faces, more) in c.faces.iter().zip(&more) {
            if !more.is_empty() {
                faces.iter().for_each(|f| next[*f as usize] = true);
                more.iter().for_each(|e| cut[*e as usize] = true);
            }
        }
        if !next.contains(&true) {
            break;
        }
        open = Some(next);
    }
    cut
}
/// Edges to cut next in a chart; none when it is good.
fn improve(t: &Topo, c: &Charts, chart: usize, local: &[u32], o: &AutoSeams, size: Vec3, round: u32, cost: &(dyn Fn(u32) -> f32 + Sync)) -> Vec<u32> {
    let m = t.m;
    let faces = &c.faces[chart];
    if faces.len() == 1 {
        return vec![];
    }
    let inner = |e: u32| match t.edge_corners()[e as usize] {
        [a, b] => c.of[t.face_of(a) as usize] == chart as u32 && c.of[t.face_of(b) as usize] == chart as u32 && c.point[a as usize] == c.point[t.next(b) as usize] && c.point[b as usize] == c.point[t.next(a) as usize],
        _ => false,
    };
    let sheet = Sheet::new(t, c, chart, local, size);
    let border = sheet.loops.iter().map(|l| l.len()).sum::<usize>();
    let corners: usize = faces.iter().map(|f| m.face_range(*f as usize).len()).sum();
    let euler = sheet.n as i64 - ((corners + border) / 2) as i64 + faces.len() as i64;
    // vertex behind each point of the chart
    let vert: HashMap<u32, u32> = c.corners_of(t, faces).map(|x| (local[c.point[x as usize] as usize], m.corner_verts[x as usize])).collect();
    let walk = Walk { t, inner: &inner, cost };
    if euler + (sheet.loops.len() as i64) < 2 {
        let root = sheet.loops.first().map_or(m.face_verts(faces[0] as usize)[0], |l| vert[&l[0]]);
        return walk.handles(faces, root);
    }
    if let [first, rest @ ..] = &sheet.loops[..] {
        if !rest.is_empty() {
            let from: Vec<u32> = first.iter().map(|p| vert[p]).collect();
            let to: HashSet<u32> = rest.iter().flatten().map(|p| vert[p]).filter(|v| !from.contains(v)).collect();
            // loops can touch in one vertex; then there is nothing to cut
            return walk.path(&from, |v| to.contains(&v));
        }
    } else {
        let a = walk.farthest(&[m.face_verts(faces[0] as usize)[0]]);
        let a = a.unwrap_or(m.face_verts(faces[0] as usize)[0]);
        let Some(b) = walk.farthest(&[a]) else { return vec![] };
        return walk.path(&[a], |v| v == b);
    }
    if round >= o.cuts {
        return vec![];
    }
    let Some(tip) = sheet.tightest(o.stretch as f64) else { return vec![] };
    let rim: HashSet<u32> = sheet.loops.iter().flatten().map(|p| vert[p]).collect();
    walk.path(&[vert[&tip]], |v| rim.contains(&v))
}
/// Walks along the inner edges of a chart.
struct Walk<'a, 'm> {
    t: &'a Topo<'m>,
    inner: &'a dyn Fn(u32) -> bool,
    cost: &'a (dyn Fn(u32) -> f32 + Sync),
}
impl Walk<'_, '_> {
    /// Cheapest ways from any of `from` until `stop` says so: distance and arriving edge per vertex, and
    /// the last vertex.
    fn reach(&self, from: &[u32], stop: impl Fn(u32) -> bool) -> (HashMap<u32, (f32, u32)>, Option<u32>) {
        let mut best: HashMap<u32, (f32, u32)> = from.iter().map(|v| (*v, (0.0, NONE))).collect();
        let mut heap: BinaryHeap<(Nearest, u32)> = from.iter().map(|v| (Nearest(0.0), *v)).collect();
        let mut last = None;
        while let Some((Nearest(d), v)) = heap.pop() {
            if d > best[&v].0 {
                continue;
            }
            last = Some(v);
            if stop(v) {
                break;
            }
            for e in &self.t.vert_edges()[v as usize] {
                if (self.inner)(*e) {
                    let (w, x) = (self.t.across(*e, v), d + (self.cost)(*e));
                    if best.get(&w).is_none_or(|b| x < b.0) {
                        best.insert(w, (x, *e));
                        heap.push((Nearest(x), w));
                    }
                }
            }
        }
        (best, last)
    }
    fn back(&self, tree: &HashMap<u32, (f32, u32)>, mut v: u32, out: &mut Vec<u32>) {
        while let Some((_, e)) = tree.get(&v).filter(|x| x.1 != NONE) {
            out.push(*e);
            v = self.t.across(*e, v);
        }
    }
    fn path(&self, from: &[u32], to: impl Fn(u32) -> bool) -> Vec<u32> {
        let (tree, last) = self.reach(from, &to);
        let mut out = vec![];
        if let Some(v) = last.filter(|v| to(*v)) {
            self.back(&tree, v, &mut out);
        }
        out
    }
    fn farthest(&self, from: &[u32]) -> Option<u32> {
        let (tree, _) = self.reach(from, |_| false);
        tree.into_iter().filter(|x| x.1.0 > 0.0).max_by(|a, b| a.1.0.total_cmp(&b.1.0).then(b.0.cmp(&a.0))).map(|x| x.0)
    }
    /// Loops through `root` that open every handle (torus holes).
    fn handles(&self, faces: &[u32], root: u32) -> Vec<u32> {
        let (tree, _) = self.reach(&[root], |_| false);
        let used: HashSet<u32> = tree.values().map(|x| x.1).collect();
        let mut rest: Vec<(f32, u32)> = vec![];
        let index: HashMap<u32, u32> = faces.iter().copied().zip(0..).collect();
        for f in faces {
            for c in self.t.m.face_range(*f as usize) {
                let e = self.t.m.corner_edges[c];
                if self.t.edge_corners()[e as usize][0] == c as u32 && !used.contains(&e) && (self.inner)(e) {
                    let [a, b] = self.t.m.edges[e as usize];
                    let d = |v| tree.get(&v).map_or(0.0, |x| x.0);
                    rest.push((d(a) + d(b) + (self.cost)(e), e));
                }
            }
        }
        // faces are joined across the longest loops first; what is left over are the shortest that matter
        rest.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut u = Union::new(faces.len());
        let mut out = vec![];
        for (_, e) in rest {
            let mut f = self.t.edge_faces(e);
            let (a, b) = (f.next().unwrap(), f.next().unwrap());
            if !u.join(index[&a], index[&b]) {
                out.push(e);
                self.t.m.edges[e as usize].iter().for_each(|v| self.back(&tree, *v, &mut out));
            }
        }
        out
    }
}
