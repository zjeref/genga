//! From distance field to mesh: an octree that is fine where the surface bends, one vertex per piece
//! of surface in a cell, placed so that sharp edges stay sharp (dual contouring).
//!
//! The result is always closed and without edges that more than two faces share. Every edge of the
//! octree that crosses the surface becomes one polygon; its sides lie in the faces between cells.
//! Pairing the sides inside each cell face glues the polygons to a closed surface, and going around
//! each corner through the glued sides finds the vertices.

use super::field::{Field, Look, Near};
use genga_core::*;
use rayon::prelude::*;
use std::sync::Arc;

/// How fine to mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fineness {
    /// size of a normal cell in metres
    pub cell: f32,
    /// halvings below that where the surface bends strongly
    pub finer: u32,
    /// doublings above that where it is flat; 0 with `finer` 0 = the same size everywhere
    pub coarser: u32,
    /// how much the surface may bend inside a cell, as a part of its size
    pub bend: f32,
    /// smaller deviations than this do not matter, metres
    pub error: f32,
}
impl Fineness {
    /// For a model of this size.
    pub fn of(bounds: &Aabb, detail: f32, adaptive: bool) -> Fineness {
        let size = bounds.size().max_element().max(1e-4);
        let d = if detail.is_finite() { detail.clamp(0.05, 16.0) } else { 1.0 };
        if adaptive { Fineness { cell: size / (32.0 * d), finer: 3, coarser: 2, bend: 0.045 / d.sqrt(), error: size / (1500.0 * d * d) } } else { Fineness::even(size / (64.0 * d)) }
    }
    /// All cells of the same size.
    pub fn even(cell: f32) -> Fineness {
        Fineness { cell, finer: 0, coarser: 0, bend: 1.0, error: 0.0 }
    }
}

const MAX_LEAVES: usize = 4_000_000;

const INNER: u32 = u32::MAX;
const NONE: u32 = u32::MAX - 1;

/// level in the top 5 bits, then z, y, x with 19 bits each
fn key(level: u32, c: [u32; 3]) -> u64 {
    (level as u64) << 57 | (c[2] as u64) << 38 | (c[1] as u64) << 19 | c[0] as u64
}
fn level_of(k: u64) -> u32 {
    (k >> 57) as u32
}
fn cell_of(k: u64) -> [u32; 3] {
    const M: u64 = (1 << 19) - 1;
    [(k & M) as u32, (k >> 19 & M) as u32, (k >> 38 & M) as u32]
}

/// u64 -> u32, open addressing: several times faster than a general map.
struct Table {
    slots: Vec<(u64, u32)>,
    shift: u32,
}
impl Table {
    fn new(n: usize) -> Table {
        let bits = (n.max(8) * 2).next_power_of_two().trailing_zeros();
        Table { slots: vec![(u64::MAX, NONE); 1 << bits], shift: 64 - bits }
    }
    fn start(&self, k: u64) -> usize {
        (k.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> self.shift) as usize
    }
    fn insert(&mut self, k: u64, v: u32) {
        let mask = self.slots.len() - 1;
        let mut i = self.start(k);
        while self.slots[i].0 != u64::MAX && self.slots[i].0 != k {
            i = (i + 1) & mask;
        }
        self.slots[i] = (k, v);
    }
    fn bigger(&self) -> Table {
        let mut t = Table::new(self.slots.len());
        self.slots.iter().filter(|s| s.0 != u64::MAX).for_each(|s| t.insert(s.0, s.1));
        t
    }
    #[inline]
    fn get(&self, k: u64) -> u32 {
        let mask = self.slots.len() - 1;
        let mut i = self.start(k);
        loop {
            let s = self.slots[i];
            if s.0 == k {
                return s.1;
            }
            if s.0 == u64::MAX {
                return NONE;
            }
            i = (i + 1) & mask;
        }
    }
}

struct Node {
    key: u64,
    /// distance at the corners, x fastest
    at: [f32; 8],
    list: Arc<[u16]>,
    /// split it whatever it looks like
    force: bool,
}
struct Leaf {
    key: u64,
    at: [f32; 8],
    list: Arc<[u16]>,
}
enum Done {
    Leaf(Leaf),
    Split(u64, Vec<Node>),
}

struct Grid<'a> {
    f: &'a Field,
    origin: Vec3,
    /// size of a cell at level 0
    size: f32,
    start: u32,
    base: u32,
    top: u32,
    adaptive: bool,
    bend: f32,
    error: f32,
    /// leave no shape out: slower, for fields that change faster than their shapes promise
    exact: bool,
}
impl Grid<'_> {
    fn cell(&self, level: u32) -> f32 {
        self.size / (1u32 << level) as f32
    }
    fn corner(&self, k: u64) -> Vec3 {
        self.point(level_of(k), cell_of(k))
    }
    /// The same bits for the same place, whichever level asks.
    fn point(&self, level: u32, c: [u32; 3]) -> Vec3 {
        let k = 1u32 << (self.top + 1 - level);
        self.origin + vec3((c[0] * k) as f32, (c[1] * k) as f32, (c[2] * k) as f32) * (self.size / (1u32 << (self.top + 1)) as f32)
    }
    /// Distance at a corner of the lattice. The outermost layer counts as outside, so that the
    /// surface is closed whatever the shapes do.
    fn value(&self, list: &[u16], p: Vec3) -> f32 {
        let q = p - self.origin;
        let v = self.f.at(list, p);
        let e = self.size * 1e-5;
        let v = if q.min_element() <= e || q.max_element() >= self.size - e { v.max(self.size * 1e-4) } else { v };
        // exactly zero would be neither in nor out
        if v == 0.0 || v.is_nan() { 1e-9 } else { v }
    }
    fn process(&self, n: Node, scratch: &mut Vec<u16>) -> Option<Done> {
        let level = level_of(n.key);
        let h = self.cell(level);
        let [x, y, z] = cell_of(n.key);
        let c = self.point(level + 1, [2 * x + 1, 2 * y + 1, 2 * z + 1]);
        let r = h * 0.8661;
        let crossing = n.at.iter().any(|v| *v < 0.0) && n.at.iter().any(|v| *v >= 0.0);
        let Near { d: mid, fine, paint } = match self.f.near(&n.list, c, r, scratch) {
            Some(d) => d,
            None if crossing || n.force => Near { d: self.f.at(&n.list, c), fine: f32::INFINITY, paint: f32::INFINITY },
            None => return None,
        };
        let list = if self.exact || scratch.len() == n.list.len() || scratch.is_empty() { n.list } else { Arc::from(&scratch[..]) };
        let leaf = |list, at| Some(Done::Leaf(Leaf { key: n.key, at, list }));
        if level >= self.top {
            return leaf(list, n.at);
        }
        // 27 samples: the corners of the children
        let mut s = [f32::NAN; 27];
        for i in 0..8 {
            s[(i & 1) * 2 + (i >> 1 & 1) * 6 + (i >> 2) * 18] = n.at[i];
        }
        s[13] = mid;
        let off = (mid - n.at.iter().sum::<f32>() / 8.0).abs();
        let mut bend = if mid.abs() < h * 0.3 || mid.abs() < off * 1.5 { off / h } else { 0.0 };
        let fill = |s: &mut [f32; 27]| {
            for i in 0..27 {
                if s[i].is_nan() {
                    s[i] = self.value(&list, self.point(level + 1, [2 * x + i as u32 % 3, 2 * y + i as u32 / 3 % 3, 2 * z + i as u32 / 9]));
                }
            }
        };
        let limit = self.bend.max(self.error / h);
        let mut split = level < self.base || n.force;
        // a flat piece shows in the corners already, and most cells are that
        let flat = self.adaptive && !n.force && level >= self.start && straight(&n.at, mid, h, limit) && fine >= h;
        if self.adaptive && !n.force {
            if !flat && (if level < self.base { bend < limit } else { crossing || bend >= limit }) {
                fill(&mut s);
                let mix = |a: usize, b: usize| (n.at[a] + n.at[b]) * 0.5;
                for (i, v) in s.iter().enumerate() {
                    let (x, y, z) = (i % 3, i / 3 % 3, i / 9);
                    let odd = (x == 1) as u32 + (y == 1) as u32 + (z == 1) as u32;
                    let q = |x: usize, y: usize, z: usize| x / 2 + y / 2 * 2 + z / 2 * 4;
                    let want = match odd {
                        1 => mix(q(if x == 1 { 0 } else { x }, if y == 1 { 0 } else { y }, if z == 1 { 0 } else { z }), q(if x == 1 { 2 } else { x }, if y == 1 { 2 } else { y }, if z == 1 { 2 } else { z })),
                        2 => {
                            let mut sum = 0.0;
                            for a in [0, 2] {
                                for b in [0, 2] {
                                    sum += n.at[if x != 1 { q(x, a, b) } else if y != 1 { q(a, y, b) } else { q(a, b, z) }];
                                }
                            }
                            sum * 0.25
                        }
                        _ => continue,
                    };
                    // only what happens close to the surface counts
                    let off = (v - want).abs();
                    if v.abs() < h * 0.3 || v.abs() < off * 1.5 {
                        bend = bend.max(off / h);
                    }
                }
            }
            let hidden = !s[0].is_nan() && !s[1].is_nan() && hidden(&s);
            let bent = bend >= limit;
            let hidden = hidden || !s[0].is_nan() && !s[1].is_nan() && self.twice(&list, level, [x, y, z], &s);
            split = hidden || if level < self.base { bent || level < self.start || fine < h } else { bent && (!crossing || fine < h || self.rough(&list, level, [x, y, z], &s)) };
            if !split && paint.is_finite() {
                split = level < self.base + 1 || h > paint.max(self.cell(self.base) * 0.25);
            }
        }
        if !split {
            return leaf(list, n.at);
        }
        fill(&mut s);
        let kids = (0..8u32)
            .map(|i| {
                let o = [i & 1, i >> 1 & 1, i >> 2];
                let at = std::array::from_fn(|c| s[(o[0] as usize + (c & 1)) + (o[1] as usize + (c >> 1 & 1)) * 3 + (o[2] as usize + (c >> 2)) * 9]);
                Node { key: key(level + 1, [x * 2 + o[0], y * 2 + o[1], z * 2 + o[2]]), at, list: list.clone(), force: false }
            })
            .collect();
        Some(Done::Split(n.key, kids))
    }
    /// Step for measuring directions: small, so that it stays on one side of an edge, but well above
    /// the rounding of the coordinates.
    fn step(&self, h: f32) -> f32 {
        (h * 0.004).max(self.size * 3e-5)
    }
    /// The surface close to `p` as a plane.
    fn plane(&self, list: &[u16], p: Vec3, e: f32) -> Plane {
        const T: [Vec3; 4] = [vec3(1.0, -1.0, -1.0), vec3(-1.0, -1.0, 1.0), vec3(-1.0, 1.0, -1.0), vec3(1.0, 1.0, 1.0)];
        let (mut g, mut d) = (Vec3::ZERO, 0.0);
        for t in T {
            let v = self.f.at(list, p + t * e);
            g += t * v;
            d += v;
        }
        let len = g.length() / (4.0 * e);
        let n = g.normalize_or_zero();
        // on an edge the directions of both sides cancel in part: such a plane says little
        Plane { p: p - n * (d * 0.25 / len.max(0.3)), n, w: len }
    }
    /// Does something thin cross an edge of the cell twice between two samples?
    fn twice(&self, list: &[u16], level: u32, c: [u32; 3], s: &[f32; 27]) -> bool {
        let l = self.cell(level) * 0.5;
        for (a, b, d) in [(1usize, 3, 9), (3, 9, 1), (9, 1, 3)] {
            for i in [0, 2 * b, 2 * d, 2 * b + 2 * d] {
                for j in [i, i + a] {
                    let (x, y) = (s[j], s[j + a]);
                    if (x < 0.0) == (y < 0.0) && x.abs() + y.abs() < l * 0.7 {
                        let at = |k: usize| self.point(level + 1, [2 * c[0] + (k % 3) as u32, 2 * c[1] + (k / 3 % 3) as u32, 2 * c[2] + (k / 9) as u32]);
                        // where the two distances would meet
                        let v = self.f.at(list, at(j).lerp(at(j + a), ((l + x.abs() - y.abs()) / (2.0 * l)).clamp(0.05, 0.95)));
                        if (v < 0.0) != (x < 0.0) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
    /// Would one vertex in this cell miss the surface by more than is allowed?
    fn rough(&self, list: &[u16], level: u32, c: [u32; 3], s: &[f32; 27]) -> bool {
        let h = self.cell(level);
        let tol = (self.bend * 0.5 * h).max(self.error);
        let mut planes = [Plane::default(); 12];
        let mut n = 0;
        let e = self.step(h);
        for (a, b, d) in [(1usize, 3, 9), (3, 9, 1), (9, 1, 3)] {
            for i in [0, 2 * b, 2 * d, 2 * b + 2 * d] {
                let v = [s[i], s[i + a], s[i + 2 * a]];
                if (v[0] < 0.0) == (v[2] < 0.0) {
                    continue;
                }
                let first = (v[0] < 0.0) != (v[1] < 0.0);
                let (p, q, x, y) = if first { (0, 1, v[0], v[1]) } else { (1, 2, v[1], v[2]) };
                let at = |k: usize| self.point(level + 1, [2 * c[0] + (k % 3) as u32, 2 * c[1] + (k / 3 % 3) as u32, 2 * c[2] + (k / 9) as u32]);
                planes[n] = self.plane(list, at(i + a * p).lerp(at(i + a * q), x / (x - y)), e);
                n += 1;
            }
        }
        let planes = &mut planes[..n];
        level_weights(planes);
        let lo = self.point(level, c);
        let (mid, x, _) = meet(planes);
        let x = (mid + x).clamp(lo, lo + h);
        if planes.iter().any(|q| q.w > 0.3 && q.above(x).abs() > tol) || self.f.at(list, x).abs() > tol {
            return true;
        }
        // between two crossings the surface is flat, or it bends once: anything else needs more cells
        let reach = |p: Vec3| planes.iter().map(|q| q.above(p)).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), d| (a.min(d), b.max(d)));
        for i in 0..planes.len() {
            for j in 0..i {
                if planes[i].n.dot(planes[j].n) < 0.96 {
                    let p = (planes[i].p + planes[j].p) * 0.5;
                    let (v, (least, most)) = (self.f.at(list, p), reach(p));
                    if (v - least).abs() > tol && (v - most).abs() > tol {
                        return true;
                    }
                }
            }
        }
        // something else between the crossings
        (0..27).any(|i| {
            let p = self.point(level + 1, [2 * c[0] + (i % 3) as u32, 2 * c[1] + (i / 3 % 3) as u32, 2 * c[2] + (i / 9) as u32]);
            let (least, most) = reach(p);
            [most, least].iter().all(|d| d * s[i] < 0.0 && (d - s[i]).abs() > tol * 1.5)
        })
    }
    fn leaf_at(&self, k: u64) -> Leaf {
        let list: Arc<[u16]> = self.f.all().into();
        let [x, y, z] = cell_of(k);
        let at = std::array::from_fn(|i| self.value(&list, self.point(level_of(k), [x + (i as u32 & 1), y + (i as u32 >> 1 & 1), z + (i as u32 >> 2)])));
        Leaf { key: k, at, list }
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct Plane {
    p: Vec3,
    n: Vec3,
    /// how sure it is
    w: f32,
}
impl Plane {
    fn above(&self, p: Vec3) -> f32 {
        self.n.dot(p - self.p)
    }
}
/// From slopes to weights: the steepest one counts fully.
fn level_weights(planes: &mut [Plane]) {
    let top = planes.iter().map(|p| p.w).fold(1e-9, f32::max);
    planes.iter_mut().for_each(|p| p.w = (p.w / top).powi(12).max(1e-3));
}

/// Does the distance grow evenly through the cell, as over a flat or slightly bent surface?
fn straight(at: &[f32; 8], mid: f32, h: f32, limit: f32) -> bool {
    let sum = |bit: usize| (0..8).map(|i| if i >> bit & 1 == 1 { at[i] } else { -at[i] }).sum::<f32>() / 8.0;
    // slopes times half the size of the cell
    let (g, mean) = (vec3(sum(0), sum(1), sum(2)), at.iter().sum::<f32>() / 8.0);
    let slope = g.length() * 2.0 / h;
    (0.95..1.05).contains(&slope) && (mid - mean).abs() < limit * h && (0..8).all(|i| {
        let side = |bit: usize, g: f32| if i >> bit & 1 == 1 { g } else { -g };
        (at[i] - mean - side(0, g.x) - side(1, g.y) - side(2, g.z)).abs() < limit * h
    })
}
/// Is there surface that the eight corners alone would not show?
fn hidden(s: &[f32; 27]) -> bool {
    let neg = |i: usize| s[i] < 0.0;
    // an edge crossed twice, or something inside a cell whose corners are all on one side
    for a in [1usize, 3, 9] {
        for i in 0..27 {
            if i / a % 3 == 1 && [1usize, 3, 9].iter().all(|b| *b == a || i / b % 3 != 1) && neg(i) != neg(i - a) && neg(i) != neg(i + a) {
                return true;
            }
        }
    }
    // the middle of a side on its own: a finer neighbour would see it, this cell would not
    for (a, b, c) in [(1usize, 3, 9), (3, 9, 1), (9, 1, 3)] {
        for side in [0, 2 * c] {
            let m = neg(side + a + b);
            if [0, 2 * a, 2 * b, 2 * a + 2 * b].iter().all(|i| neg(side + i) != m) {
                return true;
            }
        }
    }
    let first = neg(0);
    [2, 6, 8, 18, 20, 24, 26].iter().all(|i| neg(*i) == first) && (0..27).any(|i| neg(i) != first)
}

/// A crossing edge of the octree: the polygon around it.
struct Poly {
    cells: [u32; 4],
    n: u8,
    /// where the surface crosses the edge
    p: Vec3,
    normal: Vec3,
    sure: f32,
    look: Look,
    /// per side: which cell face it lies in, and where on its rim
    sides: [(u64, u32); 4],
}

fn find(t: &Table, k: u64) -> (u32, u64) {
    let v = t.get(k);
    if v != NONE {
        return (v, k);
    }
    let (mut l, mut c) = (level_of(k), cell_of(k));
    while l > 0 {
        l -= 1;
        let up = [c[0] >> 1, c[1] >> 1, c[2] >> 1];
        match t.get(key(l, up)) {
            NONE => c = up,
            INNER => return (NONE, key(l + 1, c)),
            v => return (v, key(l, up)),
        }
    }
    (NONE, k)
}

pub(super) fn build(f: &Field, fine: Fineness, look: bool) -> Mesh {
    if f.is_empty() || f.bounds.is_empty() || !f.bounds.size().is_finite() {
        return Mesh::default();
    }
    // warped shapes can break the rule that distance changes by at most 1 per metre; then no shortcuts
    let same = Fineness::even(fine.cell);
    attempt(f, fine, look, false).or_else(|| attempt(f, fine, look, true)).or_else(|| attempt(f, same, look, true)).unwrap_or_default()
}
/// `None` when the surface could not be closed.
fn attempt(f: &Field, fine: Fineness, look: bool, exact: bool) -> Option<Mesh> {
    let extent = f.bounds.size().max_element().max(1e-5);
    // no more than the coordinates can hold
    let cell = fine.cell.max(extent / 2048.0);
    let mut base = 1u32;
    while cell * ((1u32 << base) as f32) < extent + cell * 3.0 {
        base += 1;
    }
    let size = cell * (1u32 << base) as f32;
    let adaptive = fine.finer > 0 || fine.coarser > 0;
    let (start, top) = if adaptive { (base.saturating_sub(fine.coarser).max(1), (base + fine.finer).min(15)) } else { (base, base) };
    // a little off the middle, so that symmetric models do not have their surface exactly on the lattice
    let origin = f.bounds.center() - size * 0.5 + cell * vec3(0.137, 0.211, 0.173) * 0.5;
    let g = Grid { f, origin, size, start, base, top, adaptive, bend: fine.bend, error: fine.error, exact };
    let (mut leaves, mut table) = octree(&g);
    let mut polys: Vec<Poly>;
    let mut tries = 0;
    loop {
        let missing;
        (polys, missing) = polygons(&g, &leaves, &table, look);
        if missing.is_empty() {
            break;
        }
        // the bounds were too optimistic somewhere: add the cells the surface runs into
        tries += 1;
        if tries > 40 {
            return None;
        }
        for k in missing {
            if table.get(k) == NONE {
                leaves.push(g.leaf_at(k));
                if (leaves.len() + 1) * 2 > table.slots.len() {
                    table = table.bigger();
                }
                table.insert(k, leaves.len() as u32 - 1);
            }
        }
    }
    drop(table);
    assemble(&g, &leaves, polys, look)
}

fn octree(g: &Grid) -> (Vec<Leaf>, Table) {
    let all: Arc<[u16]> = g.f.all().into();
    let (mut leaves, mut inner) = (vec![], vec![]);
    grow(g, vec![Node { key: key(0, [0; 3]), at: [1.0; 8], list: all, force: false }], &mut leaves, &mut inner);
    let mut t = Table::new((leaves.len() + inner.len()) * 5 / 4);
    inner.drain(..).for_each(|k| t.insert(k, INNER));
    leaves.iter().enumerate().for_each(|(i, l)| t.insert(l.key, i as u32));
    if g.adaptive {
        // no big step in size between neighbours: a big cell would not see what the small ones do
        while leaves.len() < MAX_LEAVES {
            let mut big: Vec<u32> = leaves
                .par_iter()
                .with_min_len(512)
                .filter(|l| l.at.iter().any(|v| *v < 0.0) && l.at.iter().any(|v| *v >= 0.0))
                .flat_map_iter(|l| {
                    let (level, c) = (level_of(l.key), cell_of(l.key));
                    let t = &t;
                    (0..6).filter_map(move |i| {
                        let mut n = c;
                        n[i / 2] = if i % 2 == 0 { n[i / 2].wrapping_sub(1) } else { n[i / 2] + 1 };
                        (n[i / 2] < 1 << level).then(|| find(t, key(level, n))).filter(|(v, at)| *v < NONE && level_of(*at) + 1 < level).map(|f| f.0)
                    })
                })
                .collect();
            if big.is_empty() {
                break;
            }
            big.sort_unstable();
            big.dedup();
            let nodes = big.iter().map(|i| {
                let l = &mut leaves[*i as usize];
                let n = Node { key: l.key, at: l.at, list: l.list.clone(), force: true };
                // stays behind without surface
                l.at = [1.0; 8];
                n
            }).collect();
            let from = leaves.len();
            grow(g, nodes, &mut leaves, &mut inner);
            if (leaves.len() + inner.len()) * 2 > t.slots.len() {
                t = t.bigger();
            }
            inner.drain(..).for_each(|k| t.insert(k, INNER));
            leaves.iter().enumerate().skip(from).for_each(|(i, l)| t.insert(l.key, i as u32));
        }
    }
    (leaves, t)
}
fn grow(g: &Grid, mut nodes: Vec<Node>, leaves: &mut Vec<Leaf>, inner: &mut Vec<u64>) {
    while !nodes.is_empty() {
        let done: Vec<Done> = if nodes.len() < 64 {
            let mut scratch = vec![];
            nodes.into_iter().filter_map(|n| g.process(n, &mut scratch)).collect()
        } else {
            nodes.into_par_iter().with_min_len(32).map_init(Vec::new, |scratch, n| g.process(n, scratch)).flatten_iter().collect()
        };
        nodes = Vec::with_capacity(done.len());
        for d in done {
            match d {
                Done::Leaf(l) => leaves.push(l),
                Done::Split(k, kids) => {
                    inner.push(k);
                    nodes.extend(kids);
                }
            }
        }
        if nodes.len() + leaves.len() > MAX_LEAVES {
            // too fine for memory: stop here
            leaves.extend(nodes.drain(..).map(|n| Leaf { key: n.key, at: n.at, list: n.list }));
        }
    }
}

/// One polygon per crossing edge, and the keys of cells that should exist but do not.
fn polygons(g: &Grid, leaves: &[Leaf], t: &Table, look: bool) -> (Vec<Poly>, Vec<u64>) {
    let parts: Vec<(Vec<Poly>, Vec<u64>)> = leaves
        .par_chunks(256)
        .enumerate()
        .map(|(chunk, cells)| {
            let (mut out, mut missing) = (Vec::with_capacity(cells.len()), vec![]);
            for (i, l) in cells.iter().enumerate() {
                let inside = l.at.iter().filter(|v| **v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                for axis in 0..3 {
                    for uv in 0..4 {
                        edge(g, t, (chunk * 256 + i) as u32, l, axis, uv, look, &mut out, &mut missing);
                    }
                }
            }
            (out, missing)
        })
        .collect();
    let mut polys = Vec::with_capacity(parts.iter().map(|p| p.0.len()).sum());
    let mut missing = vec![];
    for (p, m) in parts {
        polys.extend(p);
        missing.extend(m);
    }
    (polys, missing)
}

#[allow(clippy::too_many_arguments)]
fn edge(g: &Grid, t: &Table, me: u32, l: &Leaf, axis: usize, uv: usize, look: bool, out: &mut Vec<Poly>, missing: &mut Vec<u64>) {
    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
    let (u, v) = (uv & 1, uv >> 1);
    let low = u << b | v << c;
    let (d0, d1) = (l.at[low], l.at[low | 1 << axis]);
    if (d0 < 0.0) == (d1 < 0.0) {
        return;
    }
    let level = level_of(l.key);
    let cell = cell_of(l.key);
    // the four cells around the edge, counter-clockwise seen from the end of the axis
    let mut ring = [(0u32, 0u64); 4];
    let mine = (1 - u) | (1 - v) << 1;
    let mut whole = true;
    let mut owner = true;
    for (slot, q) in [0usize, 1, 3, 2].into_iter().enumerate() {
        if q == mine {
            ring[slot] = (me, l.key);
            continue;
        }
        let mut n = cell;
        // this cell is on side (1 - u) of the edge
        let (qu, qv) = (q & 1, q >> 1);
        let shift = |c: u32, from: usize, to: usize| if to > from { c.wrapping_add(1) } else if to < from { c.wrapping_sub(1) } else { c };
        n[b] = shift(n[b], 1 - u, qu);
        n[c] = shift(n[c], 1 - v, qv);
        if n[b] >= 1 << level || n[c] >= 1 << level {
            return; // outside of everything: cannot happen, the outer layer is empty
        }
        let k = key(level, n);
        let (found, at) = find(t, k);
        if found == INNER {
            // finer cells there: they own the pieces of this edge. Make sure they exist.
            whole = false;
            let mut half = [n[0] * 2, n[1] * 2, n[2] * 2];
            half[b] += 1 - qu as u32;
            half[c] += 1 - qv as u32;
            for e in 0..2 {
                let mut h = half;
                h[axis] += e;
                let k = key(level + 1, h);
                if t.get(k) == NONE && crosses(g, k, axis, qu, qv) {
                    missing.push(k);
                }
            }
        } else if found == NONE {
            missing.push(at);
            whole = false;
        } else {
            ring[slot] = (found, at);
            if at == k && q < mine {
                owner = false;
            }
        }
    }
    if !whole || !owner {
        return;
    }
    // where exactly the surface is
    let h = g.cell(level);
    let mut p0 = g.corner(l.key);
    p0[b] += u as f32 * h;
    p0[c] += v as f32 * h;
    let mut dir = Vec3::ZERO;
    dir[axis] = h;
    let (mut a, mut z, mut fa, mut fz) = (0.0f32, 1.0f32, d0, d1);
    let mut x = 0.5;
    for i in 0..6 {
        // false position with a push towards the middle, so that it cannot get stuck
        x = (a + (z - a) * (fa / (fa - fz)).clamp(0.02, 0.98)).clamp(0.0, 1.0);
        let fx = g.f.at(&l.list, p0 + dir * x);
        if fx.abs() < h * 2e-3 {
            break;
        }
        if (fx < 0.0) == (fa < 0.0) {
            (a, fa) = (x, fx);
            if i > 1 {
                fz *= 0.5;
            }
        } else {
            (z, fz) = (x, fx);
            if i > 1 {
                fa *= 0.5;
            }
        }
    }
    let q = g.plane(&l.list, p0 + dir * x, g.step(h));
    let (p, mut normal) = (q.p, q.n);
    let outward = if d0 < 0.0 { dir / h } else { -dir / h };
    if normal == Vec3::ZERO {
        normal = outward;
    }
    if d0 >= 0.0 {
        ring.reverse();
    }
    let mut poly = Poly { cells: [0; 4], n: 0, p, normal, sure: q.w, look: if look { g.f.look_of(&l.list, p - normal * (h * 0.01)) } else { Look { color: Vec3::ONE, material: 0, shape: 0 } }, sides: [(0, 0); 4] };
    let mut keys = [0u64; 4];
    for r in ring {
        let n = poly.n as usize;
        if n > 0 && keys[n - 1] == r.1 {
            continue;
        }
        (poly.cells[n], keys[n]) = (r.0, r.1);
        poly.n += 1;
    }
    // a big cell can be first and last
    if poly.n > 1 && keys[0] == keys[poly.n as usize - 1] {
        poly.n -= 1;
    }
    // edge midpoint in units of half the finest cell
    let unit = |lv: u32| 2u32 << (g.top + 4 - lv);
    let mut m = cell.map(|c| c * unit(level));
    m[axis] += unit(level) / 2;
    m[b] += u as u32 * unit(level);
    m[c] += v as u32 * unit(level);
    let n = poly.n as usize;
    for i in 0..n {
        poly.sides[i] = side(keys[i], keys[(i + 1) % n], m, unit);
    }
    out.push(poly);
}
/// Does the shared edge of a missing cell cross the surface?
fn crosses(g: &Grid, k: u64, axis: usize, qu: usize, qv: usize) -> bool {
    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
    let (level, mut p) = (level_of(k), cell_of(k));
    p[b] += (1 - qu) as u32;
    p[c] += (1 - qv) as u32;
    let mut q = p;
    q[axis] += 1;
    let (p, q) = (g.point(level, p), g.point(level, q));
    let all = g.f.all();
    (g.value(&all, p) < 0.0) != (g.value(&all, q) < 0.0)
}
/// The face between two neighbouring cells as a number, and the place of `m` on its rim.
fn side(x: u64, y: u64, m: [u32; 3], unit: impl Fn(u32) -> u32) -> (u64, u32) {
    let (lx, ly) = (level_of(x), level_of(y));
    // the smaller cell owns the face; of two equal ones the lower
    let (small, big) = if lx > ly || lx == ly && x < y { (x, y) } else { (y, x) };
    let (ls, lb) = (level_of(small), level_of(big));
    let (s, o) = (cell_of(small), cell_of(big).map(|c| c << (ls - lb)));
    let w = 1u32 << (ls - lb);
    let axis = (0..3).find(|&a| (s[a] + 1 == o[a] || s[a] == o[a] + w) && (0..3).all(|b| b == a || s[b] >= o[b] && s[b] < o[b] + w)).unwrap_or(0);
    let up = s[axis] + 1 == o[axis];
    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
    let e = unit(ls);
    let (i, j) = (m[b].wrapping_sub(s[b] * e), m[c].wrapping_sub(s[c] * e));
    let rim = if j == 0 { i } else if i == e { e + j } else if j == e { (3 * e).wrapping_sub(i) } else { (4 * e).wrapping_sub(j) };
    // levels stay below 16, so the top two bits are free
    ((axis as u64) << 62 | small << 1 | up as u64, rim)
}

fn assemble(g: &Grid, leaves: &[Leaf], polys: Vec<Poly>, look: bool) -> Option<Mesh> {
    let mut offsets = Vec::with_capacity(polys.len() + 1);
    let mut n = 0u32;
    offsets.push(0u32);
    for p in &polys {
        n += p.n as u32;
        offsets.push(n);
    }
    let owner: Vec<u32> = polys.iter().enumerate().flat_map(|(i, p)| std::iter::repeat_n(i as u32, p.n as usize)).collect();
    let mut sides: Vec<(u64, u32, u32)> = polys.par_iter().enumerate().with_min_len(1024).flat_map_iter(|(i, p)| (0..p.n as usize).map(move |s| (i, p, s))).map(|(i, p, s)| (p.sides[s].0, p.sides[s].1, offsets[i] + s as u32)).collect();
    sides.par_sort_unstable();
    let next = |c: u32| {
        let f = owner[c as usize] as usize;
        if c + 1 == offsets[f + 1] { offsets[f] } else { c + 1 }
    };
    let cell = |c: u32| {
        let f = owner[c as usize] as usize;
        polys[f].cells[(c - offsets[f]) as usize]
    };
    // glue the sides that lie in the same cell face
    let mut glue = vec![u32::MAX; n as usize];
    let mut pairs: Vec<[u32; 2]> = Vec::with_capacity(sides.len() / 2);
    let mut i = 0;
    while i < sides.len() {
        let mut j = i + 1;
        while j < sides.len() && sides[j].0 == sides[i].0 {
            j += 1;
        }
        // two pieces of surface through one face: which corners belong together shows in its middle
        if j - i > 2 {
            let (k, leaf) = (sides[i].0, &leaves[cell(sides[i].2) as usize]);
            let (axis, up, small) = ((k >> 62) as usize, k & 1 == 1, (k & !(3 << 62)) >> 1);
            let level = level_of(small);
            let mut c = cell_of(small).map(|c| 2 * c + 1);
            c[axis] = if up { c[axis] + 1 } else { c[axis] - 1 };
            // the rim goes counter-clockwise, the polygons too seen from outside
            let after = (leaf.key == small) == up;
            if (g.f.at(&leaf.list, g.point(level + 1, c)) >= 0.0) == after {
                sides[i..j].rotate_left(1);
            }
        }
        let group = &sides[i..j];
        // sides run either way through the face; one that runs from x to y belongs to one from y to x
        let first = cell(group[0].2);
        let mut used = [false; 16];
        for a in 0..group.len().min(16) {
            // next one along the rim that runs the other way; start from those going one way so that
            // both cells see the same pairs
            if used[a] || cell(group[a].2) != first {
                continue;
            }
            for s in 1..group.len() {
                let b = (a + s) % group.len();
                if b < 16 && !used[b] && cell(group[b].2) != first {
                    (used[a], used[b]) = (true, true);
                    let (x, y) = (group[a].2, group[b].2);
                    (glue[x as usize], glue[y as usize]) = (y, x);
                    pairs.push([x, y]);
                    break;
                }
            }
        }
        i = j;
    }
    if glue.contains(&u32::MAX) {
        return None;
    }
    // around each vertex
    let mut vert = vec![u32::MAX; n as usize];
    let (mut fans, mut fan_at) = (Vec::with_capacity(n as usize), vec![0u32]);
    for s in 0..n {
        if vert[s as usize] != u32::MAX {
            continue;
        }
        let id = fan_at.len() as u32 - 1;
        let mut c = s;
        loop {
            vert[c as usize] = id;
            fans.push(c);
            // over the side that starts here, into the neighbour, and its corner in the same cell
            let o = glue[c as usize];
            if o == u32::MAX {
                break;
            }
            c = next(o);
            if vert[c as usize] != u32::MAX {
                break;
            }
        }
        fan_at.push(fans.len() as u32);
    }
    // crumbs: bubbles around a single lattice point, where a coarse and a fine cell meet
    let mut root: Vec<u32> = (0..fan_at.len() as u32 - 1).collect();
    fn top(r: &mut [u32], mut i: u32) -> u32 {
        while r[i as usize] != i {
            r[i as usize] = r[r[i as usize] as usize];
            i = r[i as usize];
        }
        i
    }
    for p in &pairs {
        let (a, b) = (top(&mut root, vert[p[0] as usize]), top(&mut root, vert[p[1] as usize]));
        root[a as usize] = b;
    }
    let mut count = vec![0u32; root.len()];
    let piece: Vec<u32> = (0..polys.len()).map(|f| top(&mut root, vert[offsets[f] as usize])).collect();
    piece.iter().for_each(|p| count[*p as usize] += 1);
    let small = |n: u32| n > 0 && n <= 14;
    if count.iter().any(|n| small(*n)) && count.iter().any(|n| *n > 14) {
        let keep = polys.into_iter().zip(&piece).filter(|(_, p)| !small(count[**p as usize])).map(|(p, _)| p).collect();
        return assemble(g, leaves, keep, look);
    }
    let solved: Vec<(Vec3, bool)> = (0..fan_at.len() - 1)
        .into_par_iter()
        .with_min_len(256)
        .map(|v| {
            let fan = &fans[fan_at[v] as usize..fan_at[v + 1] as usize];
            let leaf = &leaves[cell(fan[0]) as usize];
            place(g, leaf, fan.iter().map(|c| &polys[owner[*c as usize] as usize]))
        })
        .collect();
    let mut positions: Vec<Vec3> = solved.iter().map(|s| s.0).collect();
    // where big cells meet small ones a thin triangle can fold over: pull its points to the middle of
    // their neighbours
    let around = |v: u32| fans[fan_at[v as usize] as usize..fan_at[v as usize + 1] as usize].iter().map(|c| owner[*c as usize]);
    let ring = |f: u32| (offsets[f as usize]..offsets[f as usize + 1]).map(|c| vert[c as usize]);
    // how much of a face looks the wrong way
    let turned = |at: &[Vec3], f: u32, moved: Option<(u32, Vec3)>| {
        let get = |v: u32| moved.filter(|m| m.0 == v).map_or(at[v as usize], |m| m.1);
        let mut n = Vec3::ZERO;
        let first = get(vert[offsets[f as usize] as usize]);
        let mut last = Vec3::ZERO;
        for v in ring(f).skip(1) {
            let p = get(v) - first;
            n += last.cross(p);
            last = p;
        }
        (n.length() * 0.2 - n.dot(polys[f as usize].normal)).max(0.0)
    };
    let mut bad: Vec<u32> = (0..polys.len() as u32).into_par_iter().with_min_len(2048).filter(|f| turned(&positions, *f, None) > 0.0).collect();
    for _ in 0..4 {
        for f in &bad {
            for v in ring(*f) {
                if solved[v as usize].1 {
                    continue;
                }
                let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                for o in around(v).flat_map(ring).filter(|o| *o != v) {
                    sum += positions[o as usize];
                    count += 1.0;
                }
                let leaf = &leaves[cell(fans[fan_at[v as usize] as usize]) as usize];
                let e = g.cell(level_of(leaf.key)) * 0.05;
                let mut p = positions[v as usize].lerp(sum / count, 0.7);
                for _ in 0..2 {
                    p -= g.f.normal_of(&leaf.list, p, e) * g.f.at(&leaf.list, p);
                }
                let cost = |m| around(v).map(|f| turned(&positions, f, m)).sum::<f32>();
                if cost(Some((v, p))) < cost(None) * 0.999 {
                    positions[v as usize] = p;
                }
            }
        }
        bad.retain(|f| turned(&positions, *f, None) > 0.0);
        if bad.is_empty() {
            break;
        }
    }

    // an edge used twice between the same two vertices gets a point in the middle of one of them
    let mut ends: Vec<([u32; 2], u32)> = pairs.par_iter().enumerate().map(|(i, p)| { let (a, b) = (vert[p[0] as usize], vert[p[1] as usize]); ([a.min(b), a.max(b)], i as u32) }).collect();
    ends.par_sort_unstable();
    let doubled: Vec<u32> = ends.windows(2).filter(|w| w[0].0 == w[1].0).map(|w| w[1].1).collect();
    let mut extra: std::collections::HashMap<u32, u32> = Default::default();
    for d in &doubled {
        let [x, y] = pairs[*d as usize];
        let m = (polys[owner[x as usize] as usize].p + polys[owner[y as usize] as usize].p) * 0.5;
        positions.push(m);
        extra.insert(x, positions.len() as u32 - 1);
        extra.insert(y, positions.len() as u32 - 1);
    }

    // corners, edges, normals and colours
    let mut edges = Vec::with_capacity(pairs.len() + extra.len());
    let mut edge_of = vec![0u32; n as usize];
    for p in &pairs {
        edge_of[p[0] as usize] = edges.len() as u32;
        edge_of[p[1] as usize] = edges.len() as u32;
        edges.push([vert[p[0] as usize], vert[p[1] as usize]]);
    }
    let mut second: std::collections::HashMap<u32, u32> = Default::default();
    for d in &doubled {
        let x = pairs[*d as usize][0];
        let mid = extra[&x];
        let e = edge_of[x as usize];
        let old = edges[e as usize];
        edges[e as usize] = [old[0], mid];
        second.insert(e, edges.len() as u32);
        edges.push([mid, old[1]]);
    }
    let smooth: Vec<(Vec3, Vec3)> = (0..solved.len())
        .into_par_iter()
        .with_min_len(256)
        .map(|v| {
            let (p, sharp) = (positions[v], solved[v].1);
            let fan = &fans[fan_at[v] as usize..fan_at[v + 1] as usize];
            let leaf = &leaves[cell(fan[0]) as usize];
            let n = if sharp { Vec3::ZERO } else { g.f.normal_of(&leaf.list, p, g.cell(level_of(leaf.key)) * 0.05) };
            (n, if look { g.f.look_of(&leaf.list, p - n * (g.size * 1e-6)).color } else { Vec3::ONE })
        })
        .collect();
    // on an edge every face has the direction of its own side
    let own: Vec<Vec3> = (0..n)
        .into_par_iter()
        .with_min_len(1024)
        .map(|c| {
            let v = vert[c as usize];
            if smooth[v as usize].0 != Vec3::ZERO {
                return smooth[v as usize].0;
            }
            let (q, leaf, p) = (&polys[owner[c as usize] as usize], &leaves[cell(c) as usize], positions[v as usize]);
            let n = g.f.normal_of(&leaf.list, p + (q.p - p) * 0.1, g.step(g.cell(level_of(leaf.key))));
            if n.dot(q.normal) > 0.5 { n } else { q.normal }
        })
        .collect();
    let total = n as usize + extra.len();
    let (mut corner_verts, mut corner_edges, mut normals, mut colors, mut face_offsets) = (Vec::with_capacity(total), Vec::with_capacity(total), Vec::with_capacity(total), Vec::with_capacity(if look { total } else { 0 }), Vec::with_capacity(polys.len() + 1));
    face_offsets.push(0u32);
    for (f, p) in polys.iter().enumerate() {
        for c in offsets[f]..offsets[f + 1] {
            let v = vert[c as usize];
            let (sn, sc) = smooth[v as usize];
            corner_verts.push(v);
            normals.push(own[c as usize]);
            if look {
                let col = if sn == Vec3::ZERO { p.look.color } else { sc };
                colors.push([col.x, col.y, col.z, 1.0]);
            }
            let e = edge_of[c as usize];
            match extra.get(&c) {
                None => corner_edges.push(e),
                Some(mid) => {
                    // this side has a point in its middle
                    let e2 = second[&e];
                    let forward = edges[e as usize][0] == v;
                    corner_edges.push(if forward { e } else { e2 });
                    corner_verts.push(*mid);
                    normals.push(p.normal);
                    if look {
                        colors.push([p.look.color.x, p.look.color.y, p.look.color.z, 1.0]);
                    }
                    corner_edges.push(if forward { e2 } else { e });
                }
            }
        }
        face_offsets.push(corner_verts.len() as u32);
    }
    let mut m = Mesh { positions: positions.into(), edges: edges.into(), face_offsets: face_offsets.into(), corner_verts: corner_verts.into(), corner_edges: corner_edges.into(), corner_normals: normals.into(), ..Default::default() };
    m.face_smooth = vec![1u8; polys.len()].into();
    if look {
        m.colors = vec![ColorAttribute { name: "Color".into(), domain: Domain::Corner, data: colors.into() }];
        if polys.iter().any(|p| p.look.material > 0) {
            m.face_material = polys.iter().map(|p| p.look.material as u32).collect();
        }
    }
    Some(m)
}

/// The vertex of a cell: on a sharp edge where the tangent planes at the crossings meet, else on the
/// surface. Says which it is.
fn place<'a>(g: &Grid, leaf: &Leaf, around: impl Iterator<Item = &'a Poly>) -> (Vec3, bool) {
    let mut planes = [Plane::default(); 16];
    let mut n = 0;
    for q in around.take(16) {
        planes[n] = Plane { p: q.p, n: q.normal, w: q.sure };
        n += 1;
    }
    let planes = &mut planes[..n];
    level_weights(planes);
    let h = g.cell(level_of(leaf.key));
    let lo = g.corner(leaf.key);
    let f = |p: Vec3| g.f.at(&leaf.list, p);
    let bounded = |p: Vec3, mid: Vec3| {
        let slack = h * 0.02;
        if (p - lo).cmpge(Vec3::splat(-slack)).all() && (p - lo).cmple(Vec3::splat(h + slack)).all() {
            return p;
        }
        // the planes meet outside: stay in the cell
        let p = p.clamp(lo, lo + h);
        if p.is_finite() && f(p).abs() <= f(mid).abs() { p } else { mid }
    };
    let spread = |planes: &[Plane]| {
        let m = planes.iter().map(|q| q.n * q.w).sum::<Vec3>().normalize_or_zero();
        planes.iter().filter(|q| q.w > 0.3).map(|q| 1.0 - q.n.dot(m)).fold(0.0, f32::max)
    };
    let (mid, x, along) = meet(planes);
    let mut p = mid;
    if along != Some(Vec3::ZERO) {
        p = bounded(mid + x, mid);
        // an edge keeps its angle however close one looks, a curve does not
        let wide = spread(planes);
        for q in planes.iter_mut() {
            let mut to = q.p - p;
            if let Some(edge) = along {
                to -= edge * edge.dot(to);
            }
            let far = to.length();
            if far > h * 1e-3 {
                let d = (far * 0.12).max(h * 0.04);
                *q = g.plane(&leaf.list, p + to * (d / far), g.step(h).min(d * 0.2));
            }
        }
        level_weights(planes);
        if spread(planes) > wide * 0.3 {
            let (mid, x, _) = meet(planes);
            let q = bounded(mid + x, mid);
            return (if f(q).abs() < f(p).abs() { q } else { p }, true);
        }
    }
    let flat = planes.iter().map(|q| q.n).sum::<Vec3>().normalize_or_zero();
    for _ in 0..2 {
        let n = if along == Some(Vec3::ZERO) { flat } else { g.f.normal_of(&leaf.list, p, h * 0.05) };
        p -= n * f(p).clamp(-h * 0.5, h * 0.5);
    }
    (p, false)
}
/// Middle of the planes' points, from there to where the planes meet, and the direction in which
/// that is open: none at a corner, zero when the planes are all alike.
fn meet(planes: &[Plane]) -> (Vec3, Vec3, Option<Vec3>) {
    let mid = planes.iter().map(|q| q.p).sum::<Vec3>() / planes.len().max(1) as f32;
    let mut a = Mat3::ZERO;
    let mut r = Vec3::ZERO;
    for q in planes {
        a += Mat3::from_cols(q.n * q.n.x, q.n * q.n.y, q.n * q.n.z) * q.w;
        r += q.n * (q.n.dot(q.p - mid) * q.w);
    }
    let (vecs, vals) = eigen(a);
    let big = vals.max_element();
    let (mut x, mut open, mut rank) = (Vec3::ZERO, Vec3::ZERO, 0);
    for i in 0..3 {
        let v = vecs.col(i);
        if vals[i] > big * 0.015 {
            x += v * (v.dot(r) / vals[i]);
            rank += 1;
        } else {
            open = v;
        }
    }
    (mid, x, match rank { 0 | 1 => Some(Vec3::ZERO), 2 => Some(open), _ => None })
}
/// Eigenvectors (columns) and eigenvalues of a symmetric matrix.
fn eigen(m: Mat3) -> (Mat3, Vec3) {
    let mut a = m.to_cols_array_2d();
    let mut v = Mat3::IDENTITY.to_cols_array_2d();
    for _ in 0..8 {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off < 1e-9 {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-12 {
                continue;
            }
            let t = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
            let t = if t == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (x, y) = (a[k][p], a[k][q]);
                (a[k][p], a[k][q]) = (c * x - s * y, s * x + c * y);
            }
            for k in 0..3 {
                let (x, y) = (a[p][k], a[q][k]);
                (a[p][k], a[q][k]) = (c * x - s * y, s * x + c * y);
            }
            for c3 in 0..3 {
                let (x, y) = (v[p][c3], v[q][c3]);
                (v[p][c3], v[q][c3]) = (c * x - s * y, s * x + c * y);
            }
        }
    }
    (Mat3::from_cols_array_2d(&v), vec3(a[0][0], a[1][1], a[2][2]))
}
