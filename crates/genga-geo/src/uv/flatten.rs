//! Laying charts flat: conformal maps for a start, then relaxing until lengths fit.

use super::{solve::*, *};
use genga_core::glam::{DMat2, DVec2, dvec2};
use std::collections::HashMap;

/// A triangle laid flat at its true size: what the layout is compared with.
#[derive(Clone, Copy)]
pub(super) struct Rest {
    /// inverse of the matrix of its two edges
    inv: DMat2,
    pub area: f64,
}
impl Rest {
    pub fn new(p: [Vec3; 3]) -> Option<Rest> {
        let (a, b) = ((p[1] - p[0]).as_dvec3(), (p[2] - p[0]).as_dvec3());
        let len = a.length();
        if !(len > 0.0) || !b.is_finite() {
            return None;
        }
        let x = b.dot(a) / len;
        // slivers get a little height, or they could not be measured against
        let y = (b.length_squared() - x * x).max(0.0).sqrt().max(1e-3 * len.max(b.length()));
        Some(Rest { inv: DMat2::from_cols(dvec2(len, 0.0), dvec2(x, y)).inverse(), area: len * y * 0.5 })
    }
    pub fn jacobian(&self, u: [DVec2; 3]) -> DMat2 {
        DMat2::from_cols(u[1] - u[0], u[2] - u[0]) * self.inv
    }
}
/// Largest and smallest stretch of a linear map.
pub(super) fn singular(j: DMat2) -> (f64, f64) {
    let (a, b) = (dvec2(j.x_axis.x + j.y_axis.y, j.x_axis.y - j.y_axis.x).length() * 0.5, dvec2(j.x_axis.x - j.y_axis.y, j.x_axis.y + j.y_axis.x).length() * 0.5);
    (a + b, (a - b).abs())
}

struct Tri {
    v: [u32; 3],
    rest: Rest,
    /// share of the chart's surface
    w: f64,
}
/// One chart with its own numbering.
pub(super) struct Sheet {
    pub n: usize,
    place: Vec<Vec3>,
    tris: Vec<Tri>,
    /// borders, the longest first, in face direction
    pub loops: Vec<Vec<u32>>,
    area: f64,
}
impl Sheet {
    pub fn new(t: &Topo, c: &Charts, chart: usize, local: &[u32], size: Vec3) -> Sheet {
        let m = t.m;
        let faces = &c.faces[chart];
        let n = c.corners_of(t, faces).map(|x| local[c.point[x as usize] as usize] + 1).max().unwrap_or(0) as usize;
        let mut place = vec![Vec3::ZERO; n];
        let mut raw: Vec<([u32; 3], f64)> = Vec::with_capacity(faces.len() * 4);
        let id = |x: usize| local[c.point[x] as usize];
        for f in faces {
            let r = m.face_range(*f as usize);
            r.clone().for_each(|x| place[id(x) as usize] = m.positions[m.corner_verts[x] as usize] * size);
            let s = r.start;
            let p = |i: usize| m.positions[m.corner_verts[s + i] as usize] * size;
            let good = |a, b, d, e| (p(b) - p(a)).cross(p(d) - p(a)).dot((p(d) - p(a)).cross(p(e) - p(a))) > 0.0;
            let mut add = |a: usize, b: usize, d: usize, w: f64| raw.push(([id(s + a), id(s + b), id(s + d)], w));
            match r.len() {
                3 => add(0, 1, 2, 1.0),
                // both ways to cut a quad count half, so the layout does not lean to one side
                4 => match (good(0, 1, 2, 3), good(1, 2, 3, 0)) {
                    (true, true) => [(0, 1, 2), (0, 2, 3), (0, 1, 3), (1, 2, 3)].into_iter().for_each(|(a, b, d)| add(a, b, d, 0.5)),
                    (_, true) => { add(0, 1, 3, 1.0); add(1, 2, 3, 1.0) }
                    _ => { add(0, 1, 2, 1.0); add(0, 2, 3, 1.0) }
                },
                _ => {
                    let one = Mesh { positions: r.clone().map(|x| m.positions[m.corner_verts[x] as usize] * size).collect(), face_offsets: vec![0, r.len() as u32].into(), corner_verts: (0..r.len() as u32).collect(), ..Default::default() };
                    one.triangulate().0.iter().for_each(|t| add(t[0] as usize, t[1] as usize, t[2] as usize, 1.0));
                }
            }
        }
        let mut tris: Vec<Tri> = raw.into_iter().filter_map(|(v, w)| { let rest = Rest::new(v.map(|i| place[i as usize]))?; Some(Tri { v, rest, w: rest.area * w }) }).collect();
        let area: f64 = tris.iter().map(|t| t.w).sum();
        tris.iter_mut().for_each(|t| t.w /= area.max(1e-300));

        let mut next: HashMap<u32, u32> = c.border(t, chart).map(|x| (id(x as usize), id(t.next(x) as usize))).collect();
        let mut starts: Vec<u32> = next.keys().copied().collect();
        starts.sort_unstable();
        let mut loops = vec![];
        for s in starts {
            let mut l = vec![];
            let mut v = s;
            while let Some(x) = next.remove(&v) {
                l.push(v);
                v = x;
            }
            if l.len() > 1 {
                loops.push(l);
            }
        }
        let length = |l: &Vec<u32>| (0..l.len()).map(|i| place[l[i] as usize].distance(place[l[(i + 1) % l.len()] as usize])).sum::<f32>();
        loops.sort_by(|a, b| length(b).total_cmp(&length(a)));
        Sheet { n, place, tris, loops, area }
    }
    /// Cotangents at the three corners of the triangle at rest.
    fn cot(r: &Rest) -> [f64; 3] {
        // edges at rest are the columns of the inverse of `inv`
        let e = r.inv.inverse();
        let (a, b) = (e.x_axis, e.y_axis);
        let c = |u: DVec2, v: DVec2| u.dot(v) / u.perp_dot(v).abs().max(1e-300);
        [c(a, b), c(b - a, -a), c(-b, a - b)]
    }
    /// The map that keeps angles best, with no vertex held (spectral conformal parameterisation).
    fn conformal(&self) -> Vec<DVec2> {
        let mut a = System::<2>::new(self.n);
        for t in &self.tris {
            // weights: of the triangle's two copies in a quad each counts half
            let k = t.w / t.rest.area;
            let cot = Self::cot(&t.rest);
            for c in 0..3 {
                let (i, j, w) = (t.v[(c + 1) % 3], t.v[(c + 2) % 3], cot[c] * 0.25 * k);
                let q = 0.25 * k;
                a.add(i, i, [[w, 0.0], [0.0, w]]);
                a.add(j, j, [[w, 0.0], [0.0, w]]);
                a.add(i, j, [[-w, -q], [q, -w]]);
                a.add(j, i, [[-w, q], [-q, -w]]);
            }
        }
        let eps = a.scale() * 1e-10;
        (0..self.n as u32).for_each(|i| a.stiffen(i, eps));
        let s = Solver::new(&a, &self.place);
        let mut rim = vec![self.loops.is_empty(); self.n];
        self.loops.iter().flatten().for_each(|v| rim[*v as usize] = true);
        let count = rim.iter().filter(|r| **r).count().max(1) as f64;
        // start from the shadow on the plane the chart leans to
        let n = self.tris.iter().map(|t| { let p = t.v.map(|v| self.place[v as usize]); (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * t.w as f32 }).sum::<Vec3>().normalize_or(Vec3::Z);
        let (x, y) = crate::edit::plane(n);
        let mut u: Vec<[f64; 2]> = self.place.iter().map(|p| [p.dot(x) as f64, p.dot(y) as f64]).collect();
        for _ in 0..12 {
            let mean = u.iter().zip(&rim).filter(|r| *r.1).fold([0.0; 2], |m, (u, _)| [m[0] + u[0] / count, m[1] + u[1] / count]);
            let mut b: Vec<[f64; 2]> = u.iter().zip(&rim).map(|(u, r)| if *r { [u[0] - mean[0], u[1] - mean[1]] } else { [0.0; 2] }).collect();
            let norm = b.iter().map(|b| b[0] * b[0] + b[1] * b[1]).sum::<f64>().sqrt();
            if !(norm > 0.0) {
                break;
            }
            b.iter_mut().for_each(|b| *b = b.map(|x| x / norm));
            let new = s.solve(&b);
            // settled: the same shape up to its size
            let (p, q, r) = new.iter().zip(&u).fold((0.0, 0.0, 0.0), |a, (x, y)| (a.0 + x[0] * y[0] + x[1] * y[1], a.1 + x[0] * x[0] + x[1] * x[1], a.2 + y[0] * y[0] + y[1] * y[1]));
            u = new;
            if p * p > (1.0 - 1e-7) * q * r {
                break;
            }
        }
        self.sized(u.into_iter().map(DVec2::from).collect())
    }
    /// Size a layout so that areas fit as well as they can.
    fn sized(&self, mut u: Vec<DVec2>) -> Vec<DVec2> {
        let c = u.iter().copied().sum::<DVec2>() / self.n.max(1) as f64;
        let area: f64 = self.tris.iter().map(|t| t.rest.jacobian(t.v.map(|v| u[v as usize])).determinant().abs() * t.w).sum();
        let k = if area > 0.0 { area.sqrt().recip() } else { 1.0 };
        u.iter_mut().for_each(|p| *p = (*p - c) * k);
        u
    }
    /// Where the surface is squeezed most when laid flat, if lengths are off by more than `limit` on
    /// average. Never a border point.
    pub fn tightest(&self, limit: f64) -> Option<u32> {
        let u = self.conformal();
        let mut size = vec![(0.0, 0.0); self.n];
        let mut off = 0.0;
        for t in &self.tris {
            let (big, small) = singular(t.rest.jacobian(t.v.map(|v| u[v as usize])));
            let (big, small) = (big.clamp(1e-6, 1e6), small.clamp(1e-6, 1e6));
            off += t.w * big.max(1.0 / small);
            // squeezed, or pulled in one direction
            t.v.iter().for_each(|v| { let s = &mut size[*v as usize]; *s = (s.0 + t.w * 2.0 * small.ln(), s.1 + t.w) });
        }
        if off <= limit {
            return None;
        }
        let mut rim = vec![false; self.n];
        self.loops.iter().flatten().for_each(|v| rim[*v as usize] = true);
        (0..self.n).filter(|v| !rim[*v] && size[*v].1 > 0.0).min_by(|a, b| (size[*a].0 / size[*a].1).total_cmp(&(size[*b].0 / size[*b].1))).map(|v| v as u32)
    }
    fn flips(&self, u: &[DVec2]) -> usize {
        self.tris.iter().filter(|t| !(t.rest.jacobian(t.v.map(|v| u[v as usize])).determinant() > 1e-9)).count()
    }
    /// The border on a circle, every other point between its neighbours: never folds.
    fn tutte(&self) -> Option<Vec<DVec2>> {
        let outer = self.loops.first()?;
        // holes are closed with a point in their middle
        let n = self.n + self.loops.len() - 1;
        let mut w: HashMap<(u32, u32), f64> = HashMap::new();
        for t in &self.tris {
            let cot = Self::cot(&t.rest);
            for c in 0..3 {
                let (i, j) = (t.v[(c + 1) % 3], t.v[(c + 2) % 3]);
                *w.entry((i.min(j), i.max(j))).or_default() += cot[c];
            }
        }
        for (k, l) in self.loops[1..].iter().enumerate() {
            l.iter().for_each(|v| { w.insert((*v, (self.n + k) as u32), 1.0); });
        }
        let mut u = vec![DVec2::ZERO; n];
        let mut held = vec![false; n];
        let at = |i: usize| self.place[outer[i % outer.len()] as usize];
        let total: f64 = (0..outer.len()).map(|i| at(i).distance(at(i + 1)) as f64).sum::<f64>().max(1e-30);
        let mut s = 0.0;
        for i in 0..outer.len() {
            // points in the same place still need their own spot
            let step = 0.9 * at(i).distance(at(i + 1)) as f64 / total + 0.1 / outer.len() as f64;
            u[outer[i] as usize] = DVec2::from_angle(s * std::f64::consts::TAU);
            held[outer[i] as usize] = true;
            s += step;
        }
        let mut a = System::<1>::new(n);
        let mut b = [vec![[0f64]; n], vec![[0f64]; n]];
        let mut list: Vec<_> = w.into_iter().collect();
        list.sort_unstable_by_key(|x| x.0);
        for ((i, j), w) in list {
            let w = w.clamp(0.05, 20.0);
            for (i, j) in [(i, j), (j, i)] {
                if held[i as usize] {
                    continue;
                }
                a.add(i, i, [[w]]);
                if held[j as usize] {
                    b[0][i as usize][0] += w * u[j as usize].x;
                    b[1][i as usize][0] += w * u[j as usize].y;
                } else {
                    a.add(i, j, [[-w]]);
                }
            }
        }
        for i in 0..n {
            if held[i] {
                a.add(i as u32, i as u32, [[1.0]]);
                b[0][i][0] = u[i].x;
                b[1][i][0] = u[i].y;
            }
        }
        let place: Vec<Vec3> = u.iter().enumerate().map(|(i, _)| self.place.get(i).copied().unwrap_or_else(|| self.place[self.loops[i - self.n + 1][0] as usize])).collect();
        let s = Solver::new(&a, &place);
        let (x, y) = rayon::join(|| s.solve(&b[0]), || s.solve(&b[1]));
        let u = (0..self.n).map(|i| dvec2(x[i][0], y[i][0])).collect();
        Some(self.sized(u))
    }

    /// Symmetric Dirichlet energy (4 = everything keeps its size) and, if asked, its gradient. Infinite
    /// where something is folded.
    fn energy(&self, u: &[DVec2], grad: Option<&mut Vec<DVec2>>) -> f64 {
        let one = |t: &Tri| {
            let j = t.rest.jacobian(t.v.map(|v| u[v as usize]));
            let d = j.determinant();
            (j, d, j.x_axis.length_squared() + j.y_axis.length_squared())
        };
        let Some(g) = grad else {
            return self.tris.par_iter().with_min_len(4096).map(|t| { let (_, d, s) = one(t); if d > 1e-9 { t.w * (s + s / (d * d)) } else { f64::INFINITY } }).sum();
        };
        let parts: Vec<(f64, [DVec2; 2])> = self
            .tris
            .par_iter()
            .with_min_len(4096)
            .map(|t| {
                let (j, d, s) = one(t);
                if !(d > 1e-9) {
                    return (f64::INFINITY, [DVec2::ZERO; 2]);
                }
                let cof = DMat2::from_cols(dvec2(j.y_axis.y, -j.y_axis.x), dvec2(-j.x_axis.y, j.x_axis.x));
                let p = (j * (2.0 + 2.0 / (d * d)) - cof * (2.0 * s / (d * d * d))) * t.w * t.rest.inv.transpose();
                (t.w * (s + s / (d * d)), [p.x_axis, p.y_axis])
            })
            .collect();
        g.clear();
        g.resize(self.n, DVec2::ZERO);
        let mut e = 0.0;
        for (t, (x, [a, b])) in self.tris.iter().zip(&parts) {
            e += x;
            g[t.v[0] as usize] -= *a + *b;
            g[t.v[1] as usize] += *a;
            g[t.v[2] as usize] += *b;
        }
        e
    }
    /// Move points until lengths fit as well as they can; the layout must not be folded. Quasi-Newton
    /// steps that use the plain Laplacian as a first guess, so few steps are needed on fine meshes too.
    /// Points in `held` (all false or empty: none) stay where they are.
    fn relax(&self, u: &mut Vec<DVec2>, steps: usize, held: &[bool]) -> f64 {
        const KEEP: usize = 6;
        let mut a = System::<1>::new(self.n);
        for t in &self.tris {
            let k = t.w / t.rest.area;
            let cot = Self::cot(&t.rest);
            for c in 0..3 {
                let (i, j, w) = (t.v[(c + 1) % 3], t.v[(c + 2) % 3], cot[c].max(0.02) * k * 4.0);
                a.add(i, i, [[w]]);
                a.add(j, j, [[w]]);
                a.add(i, j, [[-w]]);
                a.add(j, i, [[-w]]);
            }
        }
        let eps = a.scale() * 1e-8;
        (0..self.n as u32).for_each(|i| a.stiffen(i, if held.get(i as usize) == Some(&true) { eps * 1e16 } else { eps }));
        let solver = Solver::new(&a, &self.place);
        let still = |g: &mut Vec<DVec2>| g.iter_mut().zip(held).filter(|x| *x.1).for_each(|x| *x.0 = DVec2::ZERO);
        let precondition = |g: &[DVec2]| -> Vec<DVec2> {
            let part = |k: usize| solver.solve(&g.iter().map(|g| [g[k]]).collect::<Vec<_>>());
            let (x, y) = rayon::join(|| part(0), || part(1));
            x.iter().zip(&y).map(|(x, y)| dvec2(x[0], y[0])).collect()
        };
        let dot = |a: &[DVec2], b: &[DVec2]| a.iter().zip(b).map(|(a, b)| a.dot(*b)).sum::<f64>();
        let mut g = vec![];
        let mut e = self.energy(u, Some(&mut g));
        still(&mut g);
        let mut past: std::collections::VecDeque<(Vec<DVec2>, Vec<DVec2>, f64)> = Default::default();
        for _ in 0..steps {
            if !e.is_finite() {
                break;
            }
            let mut d = g.clone();
            let mut alpha = vec![];
            for (s, y, r) in past.iter().rev() {
                let a = dot(s, &d) * r;
                d.iter_mut().zip(y).for_each(|(d, y)| *d -= *y * a);
                alpha.push(a);
            }
            d = precondition(&d);
            for ((s, y, r), a) in past.iter().zip(alpha.iter().rev()) {
                let b = dot(y, &d) * r;
                d.iter_mut().zip(s).for_each(|(d, s)| *d += *s * (a - b));
            }
            still(&mut d);
            let slope = -dot(&g, &d);
            if !(slope < 0.0) {
                if past.is_empty() {
                    break;
                }
                past.clear();
                continue;
            }
            // the longest step before a triangle folds
            let mut step = 1f64.min(self.fold(u, |v| -d[v]) * 0.8);
            let mut next: Vec<DVec2> = vec![];
            let mut ok = false;
            for _ in 0..25 {
                next = u.iter().zip(&d).map(|(u, d)| *u - *d * step).collect();
                let e2 = self.energy(&next, None);
                if e2 <= e + 1e-4 * step * slope {
                    ok = true;
                    break;
                }
                step *= 0.5;
            }
            if !ok {
                if past.is_empty() {
                    break;
                }
                past.clear();
                continue;
            }
            let mut g2 = vec![];
            let e2 = self.energy(&next, Some(&mut g2));
            still(&mut g2);
            let s: Vec<DVec2> = next.iter().zip(u.iter()).map(|(a, b)| *a - *b).collect();
            let y: Vec<DVec2> = g2.iter().zip(&g).map(|(a, b)| *a - *b).collect();
            let sy = dot(&s, &y);
            if sy > 1e-14 * dot(&y, &y).sqrt() * dot(&s, &s).sqrt() {
                if past.len() == KEEP {
                    past.pop_front();
                }
                past.push_back((s, y, 1.0 / sy));
            }
            let gain = e - e2;
            (*u, g, e) = (next, g2, e2);
            if gain < 2e-4 * (e - 4.0) + 1e-9 {
                break;
            }
        }
        e
    }
    /// How far the points can go along `d` before the first triangle folds.
    fn fold(&self, u: &[DVec2], d: impl Fn(usize) -> DVec2 + Sync) -> f64 {
        self.tris.par_iter().with_min_len(4096).map(|t| {
            let (p, q) = (t.v.map(|v| u[v as usize]), t.v.map(|v| d(v as usize)));
            let (a, b, c, e) = (p[1] - p[0], p[2] - p[0], q[1] - q[0], q[2] - q[0]);
            first_root(c.perp_dot(e), a.perp_dot(e) + c.perp_dot(b), a.perp_dot(b))
        }).reduce(|| f64::INFINITY, f64::min)
    }
    /// Bring points of an unfolded layout to `pins` (point, place) and let the others follow. Returns
    /// false when that folds the layout: the pins are kept, not the triangles.
    fn pull(&self, u: &mut Vec<DVec2>, pins: &[(u32, DVec2)], before: &[DVec2], steps: usize) -> bool {
        // turn, move and size it as the pins want it; from there on work at that size
        let (from, to): (Vec<DVec2>, Vec<DVec2>) = pins.iter().map(|(v, p)| (u[*v as usize], *p)).unzip();
        let n = pins.len() as f64;
        let (a, b) = (from.iter().copied().sum::<DVec2>() / n, to.iter().copied().sum::<DVec2>() / n);
        let (mut turn, mut size) = (DVec2::ZERO, 0.0);
        for (x, y) in from.iter().zip(&to) {
            turn += dvec2((*x - a).dot(*y - b), (*x - a).perp_dot(*y - b));
            size += (*x - a).length_squared();
        }
        // one pin says nothing about the size: take the one the chart had
        let area = |u: &[DVec2]| self.tris.iter().map(|t| t.rest.jacobian(t.v.map(|v| u[v as usize])).determinant() * t.w).sum::<f64>().abs().sqrt();
        let turn = if size > 1e-20 && turn.length() > 1e-9 * size { turn / size } else { DVec2::X * Some(area(before) / area(u)).filter(|k| *k > 1e-9 && k.is_finite()).unwrap_or(1.0) };
        let k = turn.length();
        let turn = turn / k;
        u.iter_mut().for_each(|p| *p = turn.rotate(*p - a) + b / k);
        let mut held = vec![false; self.n];
        pins.iter().for_each(|p| held[p.0 as usize] = true);
        let mut done = pins.iter().all(|(v, p)| u[*v as usize].distance(*p / k) < 1e-9);
        for round in 0..24 {
            if done {
                break;
            }
            let d = self.follow(&held, pins.iter().map(|(v, p)| (*v, *p / k - u[*v as usize])));
            // the last round goes all the way, folded or not
            let step = if round == 23 { 1.0 } else { 1f64.min(self.fold(u, |v| d[v]) * 0.8) };
            u.iter_mut().zip(&d).for_each(|(u, d)| *u += *d * step);
            done = step == 1.0;
            if !done {
                self.relax(u, 5, &held);
            }
        }
        let flat = self.flips(u) == 0;
        if flat {
            self.relax(u, steps, &held);
        }
        u.iter_mut().for_each(|p| *p *= k);
        pins.iter().for_each(|(v, p)| u[*v as usize] = *p);
        flat
    }
    /// How all points move when some are moved: every other one like the mean of its neighbours.
    fn follow(&self, held: &[bool], moved: impl Iterator<Item = (u32, DVec2)>) -> Vec<DVec2> {
        let mut b = [vec![[0f64]; self.n], vec![[0f64]; self.n]];
        let mut at = vec![DVec2::ZERO; self.n];
        moved.for_each(|(v, d)| at[v as usize] = d);
        let mut a = System::<1>::new(self.n);
        for t in &self.tris {
            let cot = Self::cot(&t.rest);
            for c in 0..3 {
                let (i, j, w) = (t.v[(c + 1) % 3], t.v[(c + 2) % 3], cot[c].clamp(0.05, 20.0));
                for (i, j) in [(i, j), (j, i)] {
                    if held[i as usize] {
                        continue;
                    }
                    a.add(i, i, [[w]]);
                    if held[j as usize] {
                        b[0][i as usize][0] += w * at[j as usize].x;
                        b[1][i as usize][0] += w * at[j as usize].y;
                    } else {
                        a.add(i, j, [[-w]]);
                    }
                }
            }
        }
        let eps = a.scale().max(1.0) * 1e-12;
        for i in 0..self.n {
            a.stiffen(i as u32, if held[i] { 1.0 } else { eps });
            if held[i] {
                (b[0][i][0], b[1][i][0]) = (at[i].x, at[i].y);
            }
        }
        let s = Solver::new(&a, &self.place);
        let (x, y) = rayon::join(|| s.solve(&b[0]), || s.solve(&b[1]));
        x.iter().zip(&y).map(|(x, y)| dvec2(x[0], y[0])).collect()
    }
}
/// Smallest positive root of `a t^2 + b t + c`, infinite if there is none.
fn first_root(a: f64, b: f64, c: f64) -> f64 {
    if a.abs() < 1e-30 {
        let t = -c / b;
        return if t > 0.0 { t } else { f64::INFINITY };
    }
    let d = b * b - 4.0 * a * c;
    if d < 0.0 {
        return f64::INFINITY;
    }
    let q = -0.5 * (b + b.signum() * d.sqrt());
    let (x, y) = (q / a, if q != 0.0 { c / q } else { f64::INFINITY });
    [x, y].into_iter().filter(|t| *t > 0.0).fold(f64::INFINITY, f64::min)
}

/// What an unwrap should keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keep {
    /// lengths as well as possible: a texture has the same size everywhere
    #[default]
    Lengths,
    /// angles exactly, sizes may vary
    Angles,
}
/// Lay every chart flat at its true size, each around its own origin (pack them afterwards). `size`
/// scales the mesh first (the scale of the object). Returns the mean energy: 4 = no distortion.
pub fn flatten(t: &Topo, uv: &mut [Vec2], c: &Charts, keep: Keep, size: Vec3) -> f64 {
    flatten_pinned(t, uv, c, keep, size, &[]).0
}
/// The same, but corners flagged in `pins` keep the UV they have and the rest of their chart settles
/// around them. Returns also how many charts folded because their pins do not fit together.
pub fn flatten_pinned(t: &Topo, uv: &mut [Vec2], c: &Charts, keep: Keep, size: Vec3, pins: &[bool]) -> (f64, usize) {
    let local = local_points(t, c);
    let old: &[Vec2] = uv;
    t.edge_corners();
    let done: Vec<(Vec<DVec2>, f64, f64, bool)> = (0..c.faces.len())
        .into_par_iter()
        .map(|i| {
            let s = Sheet::new(t, c, i, &local, size);
            let (mut u, mut e) = lay(&s, keep, 60);
            let held = pins_of(t, c, i, &local, old, pins);
            if !held.is_empty() && !s.pull(&mut u, &held, &points(t, c, i, &local, old, s.n), 60) {
                e = f64::INFINITY;
            }
            (u, e, s.area, !held.is_empty() && !e.is_finite())
        })
        .collect();
    write(t, uv, c, &local, |chart, p| done[chart].0[p as usize]);
    let area: f64 = done.iter().map(|d| d.2).sum();
    let e = done.iter().map(|d| if d.1.is_finite() { d.1 } else { 100.0 } * d.2).sum::<f64>() / area.max(1e-300);
    (e, done.iter().filter(|d| d.3).count())
}
/// The pinned points of a chart (their number in it) and where they are.
fn pins_of(t: &Topo, c: &Charts, chart: usize, local: &[u32], uv: &[Vec2], pins: &[bool]) -> Vec<(u32, DVec2)> {
    if pins.is_empty() {
        return vec![];
    }
    let mut l: Vec<(u32, DVec2)> = c.corners_of(t, &c.faces[chart]).filter(|x| pins[*x as usize]).map(|x| (local[c.point[x as usize] as usize], uv[x as usize].as_dvec2())).collect();
    l.sort_by_key(|p| p.0);
    l.dedup_by_key(|p| p.0);
    l
}
/// Where the points of a chart lie in a layout.
fn points(t: &Topo, c: &Charts, chart: usize, local: &[u32], uv: &[Vec2], n: usize) -> Vec<DVec2> {
    let mut u = vec![DVec2::ZERO; n];
    c.corners_of(t, &c.faces[chart]).for_each(|x| u[local[c.point[x as usize] as usize] as usize] = uv[x as usize].as_dvec2());
    u
}
/// The faces to arrange: those of `chosen` whose island has no pinned corner. Also the number of
/// islands left out.
pub fn free_islands(t: &Topo, uv: &[Vec2], chosen: Option<&[bool]>, pins: &[bool]) -> (Vec<bool>, usize) {
    let c = Charts::of_layout(t, uv, chosen);
    let mut held = vec![false; c.faces.len()];
    for f in (0..t.m.face_count()).filter(|f| c.of[*f] != NONE) {
        held[c.of[f] as usize] |= t.m.face_range(f).any(|x| pins.get(x) == Some(&true));
    }
    (c.of.iter().map(|i| *i != NONE && !held[*i as usize]).collect(), held.iter().filter(|h| **h).count())
}
/// Which corners are pinned on a UV map (the UV editor and mesh.uv_pin store that as an attribute).
pub fn pins(m: &Mesh, map: &str) -> Vec<bool> {
    let name = pin_name(map);
    match m.attributes.iter().find(|a| a.name == name && a.domain == Domain::Corner).map(|a| &a.data) {
        Some(AttributeData::Int(b)) if b.len() == m.corner_count() && b.iter().any(|p| *p != 0) => b.iter().map(|p| *p != 0).collect(),
        _ => vec![],
    }
}
pub fn pin_name(map: &str) -> String {
    format!(".pin.{map}")
}
fn lay(s: &Sheet, keep: Keep, steps: usize) -> (Vec<DVec2>, f64) {
    if s.tris.is_empty() {
        return (vec![DVec2::ZERO; s.n], 4.0);
    }
    let mut u = s.conformal();
    let mut e = s.energy(&u, None);
    if s.flips(&u) > 0 || !e.is_finite() {
        match s.tutte() {
            Some(x) if s.flips(&x) == 0 => {
                u = x;
                e = s.relax(&mut u, steps, &[]);
            }
            _ => return (u, f64::INFINITY),
        }
    } else if keep == Keep::Lengths && e > 4.0 + 1e-6 {
        e = s.relax(&mut u, steps, &[]);
    }
    (u, e)
}
/// Per point: its number within its chart.
pub(super) fn local_points(t: &Topo, c: &Charts) -> Vec<u32> {
    let mut local = vec![NONE; c.points];
    let mut next = vec![0u32; c.faces.len()];
    for f in 0..t.m.face_count() {
        let k = c.of[f];
        if k != NONE {
            for x in t.m.face_range(f) {
                let l = &mut local[c.point[x] as usize];
                if *l == NONE {
                    *l = next[k as usize];
                    next[k as usize] += 1;
                }
            }
        }
    }
    local
}
fn write(t: &Topo, uv: &mut [Vec2], c: &Charts, local: &[u32], at: impl Fn(usize, u32) -> DVec2) {
    for f in 0..t.m.face_count() {
        if c.of[f] != NONE {
            for x in t.m.face_range(f) {
                uv[x] = at(c.of[f] as usize, local[c.point[x] as usize]).as_vec2();
            }
        }
    }
}
/// Even out an existing layout: islands keep their place, direction and size, lengths inside them get
/// closer to the mesh. Folded islands are laid out anew. Corners flagged in `pins` do not move.
pub fn minimize_stretch(t: &Topo, uv: &mut [Vec2], chosen: Option<&[bool]>, steps: usize, size: Vec3, pins: &[bool]) -> usize {
    let c = Charts::of_layout(t, uv, chosen);
    let local = local_points(t, &c);
    let old: &[Vec2] = uv;
    let done: Vec<Vec<DVec2>> = (0..c.faces.len())
        .into_par_iter()
        .map(|i| {
            let s = Sheet::new(t, &c, i, &local, size);
            let mut u = points(t, &c, i, &local, old, s.n);
            let before = u.clone();
            let area: f64 = s.tris.iter().map(|t| t.rest.jacobian(t.v.map(|v| u[v as usize])).determinant() * t.w).sum();
            if s.tris.is_empty() {
                return before;
            }
            // mirrored islands stay mirrored
            let mirror = area < 0.0;
            if mirror {
                u.iter_mut().for_each(|u| u.x = -u.x);
            }
            u = s.sized(u);
            let mut held = pins_of(t, &c, i, &local, old, pins);
            if s.flips(&u) > 0 { u = lay(&s, Keep::Lengths, steps).0 } else if held.is_empty() { s.relax(&mut u, steps, &[]); }
            if !held.is_empty() {
                held.iter_mut().filter(|_| mirror).for_each(|p| p.1.x = -p.1.x);
                s.pull(&mut u, &held, &before, steps);
            }
            if mirror {
                u.iter_mut().for_each(|u| u.x = -u.x);
            }
            if !held.is_empty() {
                return u;
            }
            fit(&u, &before, area.abs().sqrt())
        })
        .collect();
    write(t, uv, &c, &local, |chart, p| done[chart][p as usize]);
    done.len()
}
/// Turn and place `u`, sized by `k`, on top of `onto`.
fn fit(u: &[DVec2], onto: &[DVec2], k: f64) -> Vec<DVec2> {
    let n = u.len().max(1) as f64;
    let (a, b) = (u.iter().copied().sum::<DVec2>() / n, onto.iter().copied().sum::<DVec2>() / n);
    let (mut c, mut s) = (0.0, 0.0);
    for (x, y) in u.iter().zip(onto) {
        c += (*x - a).dot(*y - b);
        s += (*x - a).perp_dot(*y - b);
    }
    let r = dvec2(c, s).normalize_or(DVec2::X) * k;
    u.iter().map(|x| r.rotate(*x - a) + b).collect()
}
