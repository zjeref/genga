//! A mesh filled with small cells: what is inside, how deep, and which way leads through the body. Works for models of
//! many loose shells with inner walls.

use genga_core::*;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Stands for "not solid" in [`Solid::index`].
pub const NONE: u32 = u32::MAX;

/// The solid cells of a grid around a mesh.
pub struct Solid {
    pub min: Vec3,
    /// length of a cell
    pub step: f32,
    pub n: [usize; 3],
    /// for each place of the grid its number among the solid cells, or [`NONE`]
    pub index: Vec<u32>,
    /// the solid cells: their place in the grid
    pub cells: Vec<u32>,
    /// longest side of the mesh
    pub size: f32,
}
/// For a [`BinaryHeap`] that gives the shortest way first: how far, and which cell.
#[derive(PartialEq)]
pub struct Next(pub f32, pub u32);
impl Eq for Next {}
impl Ord for Next { fn cmp(&self, o: &Self) -> Ordering { o.0.total_cmp(&self.0).then(o.1.cmp(&self.1)) } }
impl PartialOrd for Next { fn partial_cmp(&self, o: &Self) -> Option<Ordering> { Some(self.cmp(o)) } }

impl Solid {
    /// `shapes`: points and triangles. `cells`: how many along the longest side. Gaps of up to two cells are closed;
    /// loose parts get a thin connection to what is nearest.
    pub fn new(shapes: &[(&[Vec3], &[[u32; 3]])], cells: f32) -> Solid { Solid::build(shapes, cells, false) }
    /// The same, and the air inside a sleeve, a robe or a hood is solid too, though they are open at one end: the arm
    /// that nobody modelled is in there.
    pub fn clothed(shapes: &[(&[Vec3], &[[u32; 3]])], cells: f32) -> Solid { Solid::build(shapes, cells, true) }
    fn build(shapes: &[(&[Vec3], &[[u32; 3]])], cells: f32, clothed: bool) -> Solid {
        let mut b = Aabb::EMPTY;
        shapes.iter().flat_map(|s| s.0).for_each(|p| b.add(*p));
        let empty = b.is_empty();
        let size = if empty { 1.0 } else { b.size().max_element().max(1e-6) };
        let step = size / cells;
        let (low, span) = if empty { (Vec3::ZERO, Vec3::ZERO) } else { (b.min, b.size()) };
        let min = low - Vec3::splat(4.0 * step);
        let n = ((span / step).ceil() + 8.0).to_array().map(|x| x as usize);
        let mut v = Solid { min, step, n, index: vec![], cells: vec![], size };
        let total = n[0] * n[1] * n[2];
        let mut wall = vec![false; total];
        for (at, tris) in shapes {
            for t in *tris { v.over(t.map(|i| at[i as usize]), |c| wall[c] = true); }
        }
        // everything that the air does not reach is solid
        let closed = v.grow(&wall);
        let mut air = vec![false; total];
        let mut open = vec![v.at([1, 1, 1])];
        air[open[0]] = true;
        while let Some(c) = open.pop() {
            for o in v.sides(c) { if !air[o] && !closed[o] && v.inside(o) { air[o] = true; open.push(o); } }
        }
        (0..total).filter(|c| !v.inside(*c)).for_each(|c| air[c] = true);
        let near = v.grow(&air);
        let mut solid: Vec<bool> = (0..total).map(|c| wall[c] || !near[c]).collect();
        if clothed { v.around_all(&solid).into_iter().zip(&mut solid).for_each(|(a, s)| *s |= a); }
        v.bridge(&mut solid);
        v.index = vec![NONE; total];
        for c in (0..total).filter(|c| solid[*c]) {
            v.index[c] = v.cells.len() as u32;
            v.cells.push(c as u32);
        }
        v
    }
    /// All places of the grid that a triangle runs through, some more than once.
    pub fn over(&self, p: [Vec3; 3], mut f: impl FnMut(usize)) {
        let long = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
        let parts = (long / (0.45 * self.step)).ceil().clamp(1.0, 2000.0) as usize;
        for i in 0..=parts {
            for j in 0..=parts - i {
                f(self.place(p[0] + (p[1] - p[0]) * (i as f32 / parts as f32) + (p[2] - p[0]) * (j as f32 / parts as f32)));
            }
        }
    }
    /// From column, row and layer to the place in the grid.
    pub fn at(&self, c: [usize; 3]) -> usize { c[0] + self.n[0] * (c[1] + self.n[1] * c[2]) }
    fn split(&self, c: usize) -> [usize; 3] { [c % self.n[0], c / self.n[0] % self.n[1], c / self.n[0] / self.n[1]] }
    /// The place in the grid where a point lies.
    pub fn place(&self, p: Vec3) -> usize {
        let q = ((p - self.min) / self.step).to_array();
        self.at(std::array::from_fn(|i| (q[i].max(0.0) as usize).min(self.n[i] - 1)))
    }
    /// The middle of a place in the grid.
    pub fn middle(&self, c: usize) -> Vec3 {
        let q = self.split(c);
        self.min + (vec3(q[0] as f32, q[1] as f32, q[2] as f32) + 0.5) * self.step
    }
    /// Not in the outermost layer: all neighbours exist. True for every solid cell.
    fn inside(&self, c: usize) -> bool { let q = self.split(c); (0..3).all(|i| q[i] > 0 && q[i] + 1 < self.n[i]) }
    /// The six places beside one that is not in the outermost layer.
    pub fn sides(&self, c: usize) -> [usize; 6] { [c - 1, c + 1, c - self.n[0], c + self.n[0], c - self.n[0] * self.n[1], c + self.n[0] * self.n[1]] }
    /// The 26 places around a place: what to add to it, and how far it is.
    pub fn around(&self) -> Vec<(isize, f32)> {
        let (x, y) = (self.n[0] as isize, (self.n[0] * self.n[1]) as isize);
        (0..27).filter(|i| *i != 13).map(|i| { let d = [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1]; (d[0] + d[1] * x + d[2] * y, ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f32).sqrt() * self.step) }).collect()
    }
    /// Which places have something solid on all sides, seen in a level slice or in one from front to back. The gap
    /// between two legs or beside an arm is open to the front and the back.
    fn around_all(&self, solid: &[bool]) -> Vec<bool> {
        let (x, y) = (self.n[0] as isize, (self.n[0] * self.n[1]) as isize);
        let count = |ways: [isize; 4]| {
            let mut n = vec![0u8; solid.len()];
            for d in ways.into_iter().flat_map(|d| [d, -d]) {
                let mut hit = vec![false; solid.len()];
                let mut look = |c: usize| if self.inside(c) { let o = (c as isize + d) as usize; hit[c] = solid[o] || hit[o]; n[c] += hit[c] as u8; };
                if d > 0 { (0..solid.len()).rev().for_each(&mut look) } else { (0..solid.len()).for_each(&mut look) }
            }
            n
        };
        count([1, x, x + 1, x - 1]).into_iter().zip(count([x, y, y + x, y - x])).map(|(a, b)| a.max(b) == 8).collect()
    }
    /// For each solid cell a bit for each of its [`Solid::sides`]: does the surface run between the two middles? Two
    /// things that only touch each other have it between them, flesh has not.
    pub fn skins(&self, shapes: &[(&[Vec3], &[[u32; 3]])]) -> Vec<u8> {
        let mut out = vec![0u8; self.cells.len()];
        for (at, tris) in shapes {
            for t in *tris {
                let p = t.map(|i| ((at[i as usize] - self.min) / self.step - 0.5).to_array());
                for k in 0..3 {
                    // lines through the middles along this axis
                    let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                    let side = |a: [f32; 3], b: [f32; 3], q: [f32; 2]| (b[u] - a[u]) * (q[1] - a[v]) - (b[v] - a[v]) * (q[0] - a[u]);
                    let all = side(p[0], p[1], [p[2][u], p[2][v]]);
                    if all.abs() < 1e-9 { continue; }
                    let span = |i: usize| (p.iter().map(|p| p[i]).fold(f32::MAX, f32::min).ceil().max(0.0) as usize, p.iter().map(|p| p[i]).fold(f32::MIN, f32::max).floor().min(self.n[i] as f32 - 1.0));
                    let ((u0, u1), (v0, v1)) = (span(u), span(v));
                    let mut i = u0;
                    while i as f32 <= u1 {
                        let mut j = v0;
                        while j as f32 <= v1 {
                            let q = [i as f32, j as f32];
                            let w = [side(p[1], p[2], q) / all, side(p[2], p[0], q) / all, side(p[0], p[1], q) / all];
                            if w.iter().all(|w| *w >= 0.0) {
                                let h = w[0] * p[0][k] + w[1] * p[1][k] + w[2] * p[2][k];
                                if h >= 0.0 && h < self.n[k] as f32 - 1.0 {
                                    let mut c = [0; 3];
                                    (c[u], c[v], c[k]) = (i, j, h as usize);
                                    let a = self.index[self.at(c)];
                                    c[k] += 1;
                                    let b = self.index[self.at(c)];
                                    if a != NONE { out[a as usize] |= 2 << (2 * k); }
                                    if b != NONE { out[b as usize] |= 1 << (2 * k); }
                                }
                            }
                            j += 1;
                        }
                        i += 1;
                    }
                }
            }
        }
        out
    }
    fn grow(&self, on: &[bool]) -> Vec<bool> {
        let near = self.around();
        (0..on.len()).into_par_iter().map(|c| on[c] || self.inside(c) && near.iter().any(|d| on[(c as isize + d.0) as usize])).collect()
    }
    /// Loose parts, a hat for example, get a thin connection to what is nearest.
    fn bridge(&self, solid: &mut [bool]) {
        let near = self.around();
        let mut part = vec![NONE; solid.len()];
        let mut size = vec![];
        for c in 0..solid.len() {
            if !solid[c] || part[c] != NONE { continue; }
            let (id, mut open, mut count) = (size.len() as u32, vec![c], 0);
            part[c] = id;
            while let Some(c) = open.pop() {
                count += 1;
                for d in &near { let o = (c as isize + d.0) as usize; if solid[o] && part[o] == NONE { part[o] = id; open.push(o); } }
            }
            size.push(count);
        }
        if size.len() < 2 { return; }
        let main = (0..size.len()).max_by_key(|i| size[*i]).unwrap() as u32;
        let mut done = vec![false; size.len()];
        done[main as usize] = true;
        // out from the largest part through the air; whatever it meets joins it
        let mut cost = vec![f32::MAX; solid.len()];
        let mut from = vec![NONE; solid.len()];
        let mut heap = BinaryHeap::new();
        let start = |id: u32, cost: &mut Vec<f32>, from: &mut Vec<u32>, heap: &mut BinaryHeap<Next>| {
            for c in (0..part.len()).filter(|c| part[*c] == id) { cost[c] = 0.0; from[c] = c as u32; heap.push(Next(0.0, c as u32)); }
        };
        start(main, &mut cost, &mut from, &mut heap);
        let mut left = size.len() - 1;
        while let Some(Next(k, c)) = heap.pop() {
            let c = c as usize;
            if k > cost[c] { continue; }
            if part[c] != NONE && !done[part[c] as usize] {
                done[part[c] as usize] = true;
                left -= 1;
                let (a, b) = (self.middle(from[c] as usize), self.middle(c));
                let parts = (a.distance(b) / (0.4 * self.step)).ceil().max(1.0) as usize;
                (0..=parts).for_each(|i| solid[self.place(a.lerp(b, i as f32 / parts as f32))] = true);
                start(part[c], &mut cost, &mut from, &mut heap);
                if left == 0 { return; }
                continue;
            }
            if !self.inside(c) { continue; }
            for d in &near {
                let o = (c as isize + d.0) as usize;
                if k + d.1 < cost[o] { cost[o] = k + d.1; from[o] = from[c]; heap.push(Next(k + d.1, o as u32)); }
            }
        }
    }
    /// For each solid cell how far it is from the air.
    pub fn depth(&self) -> Vec<f32> {
        let near = self.around();
        let mut d = vec![f32::MAX; self.cells.len()];
        let mut heap = BinaryHeap::new();
        for (i, c) in self.cells.iter().enumerate() {
            if let Some(k) = near.iter().filter(|o| self.index[(*c as isize + o.0) as usize] == NONE).map(|o| o.1).min_by(f32::total_cmp) { d[i] = 0.5 * k; heap.push(Next(d[i], i as u32)); }
        }
        while let Some(Next(k, i)) = heap.pop() {
            if k > d[i as usize] { continue; }
            for o in &near {
                let c = self.index[(self.cells[i as usize] as isize + o.0) as usize];
                if c != NONE && k + o.1 < d[c as usize] { d[c as usize] = k + o.1; heap.push(Next(k + o.1, c)); }
            }
        }
        d
    }
    /// The middle of an arm or a leg and its radius, in the slice across `along` through `p`. `depth`: from
    /// [`Solid::depth`]. `line`: a point near the middle that the limb is known to pass. `reach`: how far to look.
    /// `own`: does a place belong to this limb?
    pub fn limb(&self, depth: &[f32], p: Vec3, along: Vec3, line: Vec3, reach: f32, own: impl Fn(Vec3) -> bool) -> Option<(Vec3, f32)> {
        let along = along.try_normalize()?;
        let list: Vec<(Vec3, f32)> = self.cells.iter().zip(depth).map(|(c, d)| (self.middle(*c as usize), *d))
            .filter(|(q, _)| { let o = *q - p; o.dot(along).abs() < 0.9 * self.step && o.length_squared() < reach * reach && own(*q) }).collect();
        // the thickest place, rather near the line
        let best = list.iter().max_by(|a, b| (a.1 - 0.35 * a.0.distance(line)).total_cmp(&(b.1 - 0.35 * b.0.distance(line))))?;
        let r = best.1;
        let near: Vec<Vec3> = list.iter().filter(|q| q.0.distance(best.0) < 1.7 * r + self.step).map(|q| q.0).collect();
        let c = near.iter().sum::<Vec3>() / near.len() as f32;
        Some((c - along * (c - p).dot(along), r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(m: &Mesh) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        (m.positions.to_vec(), m.triangulate().0.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect())
    }
    #[test]
    fn a_ball_with_a_loose_hat_is_solid_and_one() {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let (at, tris) = shape(&ball);
        let r = ball.bounds().size().z / 2.0;
        let hat: Vec<Vec3> = at.iter().map(|p| *p * 0.3 + Vec3::Z * r * 1.6).collect();
        let s = Solid::new(&[(&at, &tris), (&hat, &tris)], 64.0);
        let d = s.depth();
        let volume = s.cells.len() as f32 * s.step.powi(3);
        let ideal = 4.19 * r.powi(3) * (1.0 + 0.027);
        assert!((0.95..1.35).contains(&(volume / ideal)), "{}", volume / ideal);
        let (i, deep) = d.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        assert!(s.middle(s.cells[i] as usize).length() < 0.15 * r && (0.85..1.15).contains(&(deep / r)), "{deep}");
        // one piece: every cell is reached from the first
        let mut seen = vec![false; s.cells.len()];
        let (mut open, near) = (vec![0u32], s.around());
        seen[0] = true;
        while let Some(i) = open.pop() {
            for o in &near { let c = s.index[(s.cells[i as usize] as isize + o.0) as usize]; if c != NONE && !seen[c as usize] { seen[c as usize] = true; open.push(c); } }
        }
        assert!(seen.iter().all(|s| *s));
    }
    #[test]
    fn a_sleeve_is_filled_and_what_touches_it_is_told_apart() {
        // a tube that is open at the bottom, and a box beside it
        let ring = |z: f32| (0..24).map(move |i| { let a = i as f32 / 24.0 * std::f32::consts::TAU; vec3(0.2 * a.cos(), 0.2 * a.sin(), z) });
        let at: Vec<Vec3> = ring(0.0).chain(ring(1.0)).chain([Vec3::Z]).collect();
        let tris: Vec<[u32; 3]> = (0..24u32).flat_map(|i| { let j = (i + 1) % 24; [[i, j, 24 + j], [i, 24 + j, 24 + i], [24 + i, 24 + j, 48]] }).collect();
        let cube = Primitive::from_name("cube").unwrap().build();
        let (b, bt) = shape(&cube);
        let k = 0.2 / cube.bounds().size().x;
        let b: Vec<Vec3> = b.iter().map(|p| *p * k + vec3(0.312, 0.0, 0.5)).collect();
        let shapes = [(&at[..], &tris[..]), (&b[..], &bt[..])];
        let has = |s: &Solid, p: Vec3| s.index[s.place(p)] != NONE;
        let (thin, s) = (Solid::new(&shapes, 100.0), Solid::clothed(&shapes, 100.0));
        assert!(!has(&thin, vec3(0.0, 0.0, 0.5)) && has(&s, vec3(0.0, 0.0, 0.5)) && has(&s, vec3(0.1, 0.0, 0.05)));
        assert!(!has(&s, vec3(0.3, 0.2, 0.5)) && !has(&s, vec3(-0.3, 0.0, 0.5)));
        // from the sleeve into the box: once out and once in; inside the box nothing
        let skins = s.skins(&shapes);
        let cross = |x0: f32, x1: f32| { let mut n = 0; let mut c = s.place(vec3(x0, 0.0, 0.5)); while c < s.place(vec3(x1, 0.0, 0.5)) { let i = s.index[c]; if i != NONE && skins[i as usize] & 2 != 0 { n += 1 } c += 1; } n };
        assert_eq!((cross(0.0, 0.3), cross(0.25, 0.38), cross(-0.1, 0.1)), (2, 0, 0));
    }
    #[test]
    fn the_middle_of_a_leg_is_found_from_its_back() {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let (at, tris) = shape(&ball);
        let k = 0.1 / ball.bounds().size().x * 2.0;
        // two legs that touch
        let legs: Vec<Vec<Vec3>> = [0.1f32, -0.1].iter().map(|x| at.iter().map(|p| *p * vec3(k, k, 8.0 * k) + vec3(*x, 0.02, 0.8)).collect()).collect();
        let s = Solid::new(&[(&legs[0], &tris), (&legs[1], &tris)], 128.0);
        let (c, r) = s.limb(&s.depth(), vec3(0.12, 0.1, 0.8), Vec3::Z, vec3(0.1, 0.05, 0.8), 0.3, |p| p.x > 0.0).unwrap();
        assert!(c.distance(vec3(0.1, 0.02, 0.8)) < 0.015 && (r - 0.1).abs() < 0.02, "{c} {r}");
    }
}
