//! What belongs to a hand or the head although another bone is nearer: a hammer that reaches past the
//! shoulder, long ears, hair in front of the arm. In scans and generated models all of that is one
//! surface, often grown together where things only touch. The surface is cut where it is narrowest
//! between the parts of the body that are certain (a minimum cut).

use genga_core::*;
use std::collections::{HashMap, VecDeque};

/// What is known about a vertex.
#[derive(Clone, Copy)]
pub(super) struct Guess {
    /// part of the body, see [`HANDS`] and [`HEAD`]; others only have to differ
    pub part: u8,
    /// certainly right
    pub sure: bool,
    /// the way to its bone leads through the air
    pub loose: bool,
}
pub(super) const HANDS: [u8; 2] = [0, 1];
pub(super) const HEAD: u8 = 2;
pub(super) const NONE: u8 = 255;

struct Net {
    /// to, capacity left; the way back is the edge with the last bit changed
    edges: Vec<(u32, f32)>,
    of: Vec<Vec<u32>>,
}
impl Net {
    fn new(n: usize) -> Net {
        Net { edges: vec![], of: vec![vec![]; n] }
    }
    fn link(&mut self, a: usize, b: usize, ab: f32, ba: f32) {
        self.of[a].push(self.edges.len() as u32);
        self.edges.push((b as u32, ab));
        self.of[b].push(self.edges.len() as u32);
        self.edges.push((a as u32, ba));
    }
    /// Push as much as possible from `s` to `t` (Dinic) and return who cannot reach `t` any more:
    /// the largest side of `s`.
    fn cut(mut self, s: usize, t: usize) -> Vec<bool> {
        let n = self.of.len();
        let least = 1e-6 * self.edges.iter().map(|e| e.1).filter(|c| c.is_finite()).fold(0.0, f32::max);
        for _ in 0..2000 {
            let mut level = vec![u32::MAX; n];
            level[s] = 0;
            let mut q = VecDeque::from([s]);
            while let Some(v) = q.pop_front() {
                for &e in &self.of[v] {
                    let (w, c) = self.edges[e as usize];
                    if c > least && level[w as usize] == u32::MAX {
                        level[w as usize] = level[v] + 1;
                        q.push_back(w as usize);
                    }
                }
            }
            if level[t] == u32::MAX {
                break;
            }
            let mut at = vec![0usize; n];
            // depth first without recursion: `path` holds edges
            let mut path: Vec<u32> = vec![];
            let mut v = s;
            loop {
                if v == t {
                    let c = path.iter().map(|e| self.edges[*e as usize].1).fold(f32::INFINITY, f32::min);
                    let mut back = path.len();
                    for (i, &e) in path.iter().enumerate() {
                        self.edges[e as usize].1 -= c;
                        self.edges[e as usize ^ 1].1 += c;
                        if self.edges[e as usize].1 <= least && i < back {
                            back = i;
                        }
                    }
                    v = if back == 0 { s } else { self.edges[path[back - 1] as usize].0 as usize };
                    path.truncate(back);
                    continue;
                }
                let next = loop {
                    let Some(&e) = self.of[v].get(at[v]) else { break None };
                    let (w, c) = self.edges[e as usize];
                    if c > least && level[w as usize] == level[v] + 1 {
                        break Some((e, w as usize));
                    }
                    at[v] += 1;
                };
                match (next, path.pop()) {
                    (Some((e, w)), last) => {
                        path.extend(last);
                        path.push(e);
                        v = w;
                    }
                    (None, Some(e)) => {
                        v = self.edges[e as usize ^ 1].0 as usize;
                        at[v] += 1;
                    }
                    (None, None) => break,
                }
            }
        }
        // who still reaches the sink?
        let mut open = vec![false; n];
        open[t] = true;
        let mut q = VecDeque::from([t]);
        while let Some(v) = q.pop_front() {
            for &e in &self.of[v] {
                let w = self.edges[e as usize].0 as usize;
                if !open[w] && self.edges[e as usize ^ 1].1 > least {
                    open[w] = true;
                    q.push_back(w);
                }
            }
        }
        open.into_iter().map(|o| !o).collect()
    }
}

/// Pairs of patches that look away from each other with thin solid matter between them.
fn through(points: &[Vec3], tris: &[[u32; 3]], patch: &[u32], thin: f32) -> Vec<(u32, u32)> {
    let mut normal = vec![Vec3::ZERO; points.len()];
    for t in tris {
        let p = t.map(|i| points[i as usize]);
        t.iter().for_each(|i| normal[*i as usize] += (p[1] - p[0]).cross(p[2] - p[0]));
    }
    normal.iter_mut().for_each(|n| *n = n.normalize_or_zero());
    let cell = |p: Vec3| (p / thin).floor().as_ivec3();
    let mut grid: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
    let mut taken: HashMap<u32, u8> = HashMap::new();
    // a few places of each patch are enough
    let some: Vec<u32> = (0..points.len() as u32).filter(|v| { let c = taken.entry(patch[*v as usize]).or_default(); *c = c.saturating_add(1); *c <= 5 }).collect();
    some.iter().for_each(|v| grid.entry(cell(points[*v as usize])).or_default().push(*v));
    let mut out: Vec<(u32, u32)> = some.iter().filter_map(|&v| {
        let (p, n) = (points[v as usize], normal[v as usize]);
        let c = cell(p);
        let mut best = (thin, None);
        for i in 0..27 {
            for &w in grid.get(&(c + glam::ivec3(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1))).into_iter().flatten() {
                let d = points[w as usize] - p;
                let far = d.length();
                if far < best.0 && patch[v as usize] != patch[w as usize] && d.dot(n) < -0.6 * far && d.dot(normal[w as usize]) > 0.6 * far { best = (far, Some(patch[w as usize])) }
            }
        }
        best.1.map(|w| (patch[v as usize].min(w), patch[v as usize].max(w)))
    }).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// For each vertex the part it belongs to after all ([`NONE`] = as guessed).
pub(super) fn find(points: &[Vec3], tris: &[[u32; 3]], guess: &[Guess], size: f32) -> Vec<u8> {
    let mut out = vec![NONE; points.len()];
    if guess.iter().all(|g| !g.loose) {
        return out;
    }
    // small patches of the surface instead of vertices: connected and in the same cell of a grid
    let cell = |v: u32| (points[v as usize] / (0.012 * size)).floor().as_ivec3();
    let ways = || tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]);
    let patch = super::weights::pieces(points.len(), ways().filter(|(a, b)| cell(*a) == cell(*b)));
    let mut index: HashMap<u32, u32> = HashMap::new();
    let patch: Vec<u32> = patch.iter().map(|p| { let n = index.len() as u32; *index.entry(*p).or_insert(n) }).collect();
    let n = index.len();
    // how long the border between two patches is: across each triangle half the way from edge to edge
    let mut border: HashMap<(u32, u32), f32> = HashMap::new();
    for t in tris {
        let p = t.map(|i| points[i as usize]);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() / 2.0;
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (i, j) = (patch[t[a] as usize], patch[t[b] as usize]);
            if i != j {
                *border.entry((i.min(j), i.max(j))).or_default() += (area * 2.0 / 3.0 / p[a].distance(p[b]).max(1e-9)).min(0.1 * size);
            }
        }
    }
    // a patch is certain when most of it is; thin bridges to something else are not
    let mut votes: Vec<HashMap<u8, i32>> = vec![HashMap::new(); n];
    for (v, g) in guess.iter().enumerate() {
        *votes[patch[v] as usize].entry(if g.sure { g.part } else { NONE }).or_default() += 1;
    }
    let mut sure: Vec<u8> = votes.iter().map(|v| v.iter().max_by_key(|x| (*x.1, *x.0)).map_or(NONE, |x| *x.0)).collect();
    // the two sides of a blade, or the skin and the hollow under it, go together
    for (a, b) in through(points, tris, &patch, 0.025 * size) {
        for (a, b) in [(a, b), (b, a)] {
            if sure[a as usize] != sure[b as usize] && votes[b as usize].len() == 1 { sure[a as usize] = NONE }
        }
        *border.entry((a.min(b), a.max(b))).or_default() += 0.02 * size;
    }
    let mut near: Vec<Vec<u32>> = vec![vec![]; n];
    border.keys().for_each(|(a, b)| { near[*a as usize].push(*b); near[*b as usize].push(*a) });
    // wear the edges of each certain area down by a few patches: what hung on it by a thin bridge gets loose
    for _ in 0..2 {
        let old = sure.clone();
        for i in 0..n {
            if old[i] != NONE && near[i].iter().any(|j| old[*j as usize] == NONE) { sure[i] = NONE }
        }
    }
    let group = super::weights::pieces(n, border.keys().filter(|(a, b)| sure[*a as usize] != NONE && sure[*a as usize] == sure[*b as usize]).copied());
    let mut count: HashMap<u32, usize> = HashMap::new();
    group.iter().for_each(|g| *count.entry(*g).or_default() += 1);
    let mut most: HashMap<u8, usize> = HashMap::new();
    (0..n).filter(|i| sure[*i] != NONE).for_each(|i| { let m = most.entry(sure[i]).or_default(); *m = (*m).max(count[&group[i]]) });
    (0..n).for_each(|i| if sure[i] != NONE && count[&group[i]] * 3 < most[&sure[i]] { sure[i] = NONE });

    let mut found = vec![NONE; n];
    for part in [HANDS[0], HANDS[1], HEAD] {
        if !sure.contains(&part) || sure.iter().all(|s| *s == part || *s == NONE) {
            continue;
        }
        let mut net = Net::new(n + 2);
        let (s, t) = (n, n + 1);
        let mut edges: Vec<_> = border.iter().collect();
        edges.sort_unstable_by_key(|e| e.0);
        edges.iter().for_each(|((a, b), w)| net.link(*a as usize, *b as usize, **w, **w));
        for i in 0..n {
            if sure[i] == part { net.link(s, i, f32::INFINITY, 0.0) } else if sure[i] != NONE { net.link(i, t, f32::INFINITY, 0.0) }
        }
        let side = net.cut(s, t);
        // pieces without a way to anything stay as they are
        let reach = super::weights::pieces(n, border.keys().copied());
        let known: std::collections::HashSet<u32> = (0..n).filter(|i| sure[*i] != NONE).map(|i| reach[i]).collect();
        for i in 0..n {
            if side[i] && sure[i] == NONE && found[i] == NONE && known.contains(&reach[i]) {
                found[i] = part;
            }
        }
    }
    for (v, g) in guess.iter().enumerate() {
        let f = found[patch[v] as usize];
        if f != g.part && (HANDS.contains(&f) || f == HEAD && g.loose) {
            out[v] = f;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A tall box (the body), a bar beside it, joined at the lower end by a thick arm and grown together
    /// at the top by a thin bridge.
    #[test]
    fn a_bar_is_cut_at_the_thin_bridge() {
        // a grid of cubes: the surface of a set of cells
        let cells: std::collections::HashSet<[i32; 3]> = {
            let mut c = std::collections::HashSet::new();
            let mut fill = |x: std::ops::Range<i32>, y: std::ops::Range<i32>, z: std::ops::Range<i32>| for i in x { for j in y.clone() { for k in z.clone() { c.insert([i, j, k]); } } };
            fill(0..12, 0..12, 0..40);
            fill(12..24, 2..10, 4..12);
            fill(20..26, 3..9, 4..40);
            fill(12..20, 6..7, 34..35);
            c
        };
        let (mut points, mut index, mut tris) = (vec![], HashMap::new(), vec![]);
        for c in &cells {
            for axis in 0..3 {
                for dir in [0, 1] {
                    let mut o = *c;
                    o[axis] += dir * 2 - 1;
                    if cells.contains(&o) { continue }
                    let corner = |a: i32, b: i32| { let mut p = *c; p[axis] += dir; p[(axis + 1) % 3] += a; p[(axis + 2) % 3] += b; p };
                    let q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)].map(|p| *index.entry(p).or_insert_with(|| { points.push(glam::IVec3::from(p).as_vec3() * 0.025); points.len() as u32 - 1 }));
                    tris.push([q[0], q[1], q[2]]);
                    tris.push([q[0], q[2], q[3]]);
                }
            }
        }
        let guess: Vec<Guess> = points.iter().map(|p: &Vec3| {
            let x = p.x / 0.025;
            let hand = x > 13.0 && p.z < 0.3;
            // the upper half of the bar is nearer to the body
            Guess { part: if hand { HANDS[0] } else { 9 }, sure: x < 12.5 || hand, loose: x > 12.5 && !hand }
        }).collect();
        let r = find(&points, &tris, &guess, 1.0);
        for (p, r) in points.iter().zip(&r) {
            if p.x > 0.51 && p.z > 0.4 {
                assert_eq!(*r, HANDS[0], "the bar at {p} goes with the hand");
            }
            if p.x < 0.29 {
                assert_eq!(*r, NONE, "the body at {p} stays");
            }
        }
    }
}
