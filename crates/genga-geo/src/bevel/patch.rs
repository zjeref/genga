//! The rounded patch that closes a corner where three or more rounded strips meet.
//!
//! Its boundary has `k` sides of `n` pieces each. Vertices are numbered: side 0 without its last
//! point, side 1, ..., then the inner ones. Sector `i` is the part around the start of side `i`; its
//! vertices have grid coordinates (a, b), `a` along side `i`, `b` backwards along side `i - 1`.

use genga_core::Vec3;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) struct Patch {
    /// (sector, a, b) of every vertex; the boundary comes first
    pub grid: Vec<[u32; 3]>,
    /// vertices of each face as (sector, a, b, index), counter-clockwise like the boundary
    pub faces: Vec<Vec<[u32; 4]>>,
    /// The centre and the inner vertices come from the points and ghosts of a finer patch: per vertex
    /// the row of weights to use and the sector it starts at.
    rows: Vec<Vec<f32>>,
    from: Vec<(u32, u32)>,
    k: usize,
    n: usize,
    /// how many times finer that patch is: coarse ones would come out too flat
    pub finer: usize,
}

impl Patch {
    /// Patches depend only on the two numbers, so they are kept.
    pub fn get(k: usize, n: usize) -> Arc<Patch> {
        static KNOWN: Mutex<Option<HashMap<(usize, usize), Arc<Patch>>>> = Mutex::new(None);
        if let Some(p) = KNOWN.lock().unwrap().get_or_insert_default().get(&(k, n)) {
            return p.clone();
        }
        let p = Arc::new(Patch::new(k, n).solved());
        KNOWN.lock().unwrap().get_or_insert_default().insert((k, n), p.clone());
        p
    }
    fn new(k: usize, n: usize) -> Patch {
        let half = n / 2;
        let even = n % 2 == 0;
        let mut grid = vec![];
        let mut at: HashMap<[u32; 3], u32> = HashMap::new();
        for i in 0..k {
            for j in 0..n {
                let g = if j <= half { [i, j, 0] } else { [(i + 1) % k, 0, n - j] }.map(|x| x as u32);
                at.insert(g, grid.len() as u32);
                grid.push(g);
            }
        }
        // middles of the sides belong to two sectors
        let id = |g: [usize; 3]| -> [usize; 3] {
            let [i, a, b] = g;
            if even && a == half && b == half && half > 0 {
                [0, a, b]
            } else if even && b == half && half > 0 {
                // the same point seen from the sector before
                [(i + k - 1) % k, b, a]
            } else {
                g
            }
        };
        for i in 0..k {
            for a in 1..=half {
                for b in 1..=half {
                    let g = id([i, a, b]).map(|x| x as u32);
                    at.entry(g).or_insert_with(|| {
                        grid.push(g);
                        grid.len() as u32 - 1
                    });
                }
            }
        }
        let vert = |i: usize, a: usize, b: usize| -> [u32; 4] {
            let i = i % k;
            let x = at[&id([i, a, b]).map(|x| x as u32)];
            [i as u32, a as u32, b as u32, x]
        };
        let mut faces = vec![];
        for i in 0..k {
            for a in 0..half {
                for b in 0..half {
                    faces.push(vec![vert(i, a, b), vert(i, a + 1, b), vert(i, a + 1, b + 1), vert(i, a, b + 1)]);
                }
            }
            if !even {
                // between this sector and the next
                for b in 0..half {
                    faces.push(vec![vert(i, half, b), vert(i + 1, b, half), vert(i + 1, b + 1, half), vert(i, half, b + 1)]);
                }
            }
        }
        if !even {
            faces.push((0..k).map(|i| vert(i, half, half)).collect());
        }
        Patch { grid, faces, rows: vec![], from: vec![], k, n, finer: finer(n) }
    }
    /// Work out the matrix behind `fill`.
    fn solved(mut self) -> Patch {
        if n_inner(&self) == 0 {
            return self;
        }
        let m = self.finer as u32;
        let fine = Patch::new(self.k, self.n * self.finer);
        let half = (fine.n / 2) as u32;
        let mut used: Vec<u32> = vec![fine.place(half, half)];
        self.from.push((0, 0));
        for g in &self.grid[self.boundary()..] {
            let (i, a, b) = (g[0], g[1] * m, g[2] * m);
            let (i, a, b) = if b == half && a < half { ((i + self.k as u32 - 1) % self.k as u32, b, a) } else { (i, a, b) };
            let p = fine.place(a, b);
            let row = used.iter().position(|u| *u == p).unwrap_or_else(|| {
                used.push(p);
                used.len() - 1
            });
            self.from.push((row as u32, i));
        }
        self.rows = fine.solve(&used);
        self
    }
    /// Number of an inner vertex in its sector (`n` is even); the last one is the centre.
    fn place(&self, a: u32, b: u32) -> u32 {
        let half = self.n as u32 / 2;
        if a == half && b == half { half * (half - 1) } else { (a - 1) * (half - 1) + b - 1 }
    }
    pub fn boundary(&self) -> usize {
        self.k * self.n
    }

    /// Smooth surface = small second differences everywhere, also across the boundary, where ghost
    /// points stand for the surface next to the patch. Least squares, solved once per topology.
    ///
    /// All sectors are alike, so a Fourier transform over them leaves one small system per frequency.
    /// Returns weights for the given places in sector 0: per side, `n` points and `n + 1` ghosts.
    fn solve(&self, places: &[u32]) -> Vec<Vec<f32>> {
        let (k, n, nb) = (self.k, self.n, self.boundary());
        let size = n / 2 * (n / 2 - 1);
        let cols = 2 * n + 1;
        let mut near: Vec<Vec<u32>> = vec![vec![]; self.grid.len()];
        for f in &self.faces {
            for i in 0..f.len() {
                let (a, b) = (f[i][3], f[(i + 1) % f.len()][3]);
                if !near[a as usize].contains(&b) {
                    near[a as usize].push(b);
                    near[b as usize].push(a);
                }
            }
        }
        // (sector, number) of an unknown or of a known value
        let unknown = |v: u32| { let g = self.grid[v as usize]; (g[0], self.place(g[1], g[2]) as usize) };
        // coefficients in the rows of sector 0 and of the centre
        let mut left: Vec<(usize, u32, usize, f64)> = vec![];
        let mut right: Vec<(usize, u32, usize, f64)> = vec![];
        let mut row: Vec<(bool, u32, usize, f64)> = vec![];
        for v in 0..self.grid.len() as u32 {
            row.clear();
            let entry = |v: u32, x: f64| if (v as usize) < nb { (true, v / n as u32, v as usize % n, x) } else { let (s, p) = unknown(v); (false, s, p, x) };
            row.extend(near[v as usize].iter().map(|u| entry(*u, 1.0)));
            let mut total = near[v as usize].len() as f64;
            row.push(entry(v, -total));
            if (v as usize) < nb {
                // a ghost is this point plus an offset, which is what the caller gives
                let (i, j) = (v as usize / n, v as usize % n);
                row.push((true, i as u32, n + j, 1.0));
                total += 1.0;
                if j == 0 {
                    row.push((true, ((i + k - 1) % k) as u32, 2 * n, 1.0));
                    total += 1.0;
                }
            }
            for r in row.iter().filter(|r| !r.0 && (r.1 == 0 || r.2 == size)) {
                for c in &row {
                    let x = r.3 * c.3 / (total * total);
                    if c.0 { right.push((r.2, c.1, c.2, -x)) } else { left.push((r.2, c.1, c.2, x)) }
                }
            }
        }
        let mut out = vec![vec![0.0f64; k * cols]; places.len()];
        for f in 0..=k / 2 {
            let turn = |s: u32| { let a = std::f64::consts::TAU * ((f * s as usize) % k) as f64 / k as f64; C(a.cos(), a.sin()) };
            // the centre is the same seen from every sector: it takes part in frequency 0 only
            let m = size + (f == 0) as usize;
            let w = m + cols;
            let mut a = vec![C(0.0, 0.0); m * w];
            for (r, s, c, x) in &left {
                if *r < m && *c < m {
                    // rows of a sector see the centre once, the sum over all sectors k times
                    let x = if *c == size && *r != size { x * k as f64 } else { *x };
                    // the centre's row lists every sector, all alike: take the first
                    if *r == size && *c != size && *s != 0 { continue }
                    a[r * w + c] = a[r * w + c] + turn(if *c == size { 0 } else { *s }) * x;
                }
            }
            for (r, s, c, x) in &right {
                if *r < m && !(*r == size && *s != 0) {
                    a[r * w + m + c] = a[r * w + m + c] + turn(*s) * *x;
                }
            }
            eliminate(&mut a, m, w);
            let twice = if f == 0 || 2 * f == k { 1.0 } else { 2.0 };
            for (o, p) in out.iter_mut().zip(places) {
                let p = *p as usize;
                if p >= m {
                    continue;
                }
                for s in 0..k {
                    let t = turn(s as u32);
                    // the centre belongs to all sectors: its row is not a mean over them
                    let scale = if p == size { 1.0 } else { twice / k as f64 };
                    for c in 0..cols {
                        let x = a[p * w + m + c];
                        o[s * cols + c] += (x.0 * t.0 + x.1 * t.1) * scale;
                    }
                }
            }
        }
        out.into_iter().map(|r| r.into_iter().map(|x| x as f32).collect()).collect()
    }

    /// The centre and the inner points of a smooth surface through `boundary`, which has `finer`
    /// times as many points as this patch. `ghost(i, j)`: offset from its point `j` of side `i` to
    /// where the surface goes on outside.
    pub fn fill(&self, boundary: &[Vec3], ghost: impl Fn(usize, usize) -> Vec3) -> Vec<Vec3> {
        let n = self.n * self.finer;
        let mut known = Vec::with_capacity(self.k * (2 * n + 1));
        for i in 0..self.k {
            known.extend_from_slice(&boundary[i * n..(i + 1) * n]);
            known.extend((0..=n).map(|j| ghost(i, j)));
        }
        self.from
            .iter()
            .map(|(row, sector)| {
                let (a, b) = known.split_at(*sector as usize * (2 * n + 1));
                self.rows[*row as usize].iter().zip(b.iter().chain(a)).fold(Vec3::ZERO, |a, (w, p)| a + *p * *w)
            })
            .collect()
    }
}
/// Complex number.
#[derive(Clone, Copy)]
struct C(f64, f64);
impl std::ops::Add for C {
    type Output = C;
    fn add(self, o: C) -> C { C(self.0 + o.0, self.1 + o.1) }
}
impl std::ops::Mul<f64> for C {
    type Output = C;
    fn mul(self, f: f64) -> C { C(self.0 * f, self.1 * f) }
}
impl std::ops::Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C { C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0) }
}
/// Solve `m` equations; every row has `w` numbers, those after `m` are the right sides.
fn eliminate(a: &mut [C], m: usize, w: usize) {
    for i in 0..m {
        let best = (i..m).max_by(|x, y| { let q = |r: usize| { let c = a[r * w + i]; c.0 * c.0 + c.1 * c.1 }; q(*x).total_cmp(&q(*y)) }).unwrap();
        if best != i {
            for c in i..w {
                a.swap(i * w + c, best * w + c);
            }
        }
        let d = a[i * w + i];
        let q = (d.0 * d.0 + d.1 * d.1).max(1e-300);
        let inv = C(d.0 / q, -d.1 / q);
        for c in i..w {
            a[i * w + c] = a[i * w + c] * inv;
        }
        let row = a[i * w..(i + 1) * w].to_vec();
        for r in 0..m {
            let x = a[r * w + i];
            if r != i && (x.0 != 0.0 || x.1 != 0.0) {
                let x = x * -1.0;
                for c in i..w {
                    a[r * w + c] = a[r * w + c] + row[c] * x;
                }
            }
        }
    }
}
pub(super) fn finer(n: usize) -> usize {
    (1..).find(|m| n * m >= 8 && n * m % 2 == 0).unwrap_or(1)
}
fn n_inner(p: &Patch) -> usize {
    p.grid.len() - p.boundary()
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_core::vec3;

    #[test]
    fn counts_and_flatness() {
        for k in [3, 4, 5, 6, 40] {
            for n in 1..9 {
                let p = Patch::get(k, n);
                let h = n / 2;
                let inner = if n % 2 == 1 { k * h * h } else { k * h * (h - 1) + 1 };
                assert_eq!(p.grid.len(), k * n + inner, "{k} {n}");
                assert_eq!(p.faces.len(), if n % 2 == 1 { k * h * (h + 1) + 1 } else { k * h * h }, "{k} {n}");
                // a flat boundary gives a flat, unfolded patch
                let fine = n * p.finer;
                let b: Vec<Vec3> = (0..k * fine).map(|i| { let (s, c) = (std::f32::consts::TAU * i as f32 / (k * fine) as f32).sin_cos(); vec3(c, s, 2.0) }).collect();
                let q = p.fill(&b, |i, j| b[(i * fine + j) % (k * fine)].truncate().extend(0.0) * (2.0 / fine as f32));
                let all: Vec<Vec3> = b.iter().copied().step_by(p.finer).chain(q.into_iter().skip(1)).collect();
                for f in &p.faces {
                    let v: Vec<Vec3> = f.iter().map(|x| all[x[3] as usize]).collect();
                    let normal: Vec3 = (0..v.len()).map(|i| v[i].cross(v[(i + 1) % v.len()])).sum();
                    assert!(v.iter().all(|p| (p.z - 2.0).abs() < 1e-4) && normal.z > 0.0, "{k} {n}");
                }
            }
        }
    }
}
