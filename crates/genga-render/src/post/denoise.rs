//! The denoiser for computers without an RTX card.
//!
//! Light is divided by the surface colour, so textures are never touched. Then every pixel becomes a
//! weighted mean of pixels around it: those whose small neighbourhood looks the same apart from noise
//! (non-local means) and that lie on the same surface (normal, depth, colour). The noise level comes
//! from the picture itself. Wide, blotchy noise is removed by doing the same on smaller copies.

use crate::Frame;
use genga_core::*;
use rayon::prelude::*;

/// window and patch radius
const R: usize = 3;
const P: usize = 1;
const PAD: usize = R + P;
const TILE: usize = 64;
/// planes of a level: light (3), noise, normal (3), surface colour (3), depth, 1 / depth tolerance
const PLANES: usize = 12;
const NOISE: usize = 3;
const DEPTH: usize = 10;

/// A copy of the picture at some size: per row, one plane after the other.
struct Level {
    w: usize,
    h: usize,
    data: Vec<f32>,
}
type Light = Vec<[f32; 3]>;

/// Remove noise from `f.color` in place. Uses whatever guides the frame has.
pub fn denoise(f: &mut Frame) {
    let (w, h) = (f.width as usize, f.height as usize);
    if f.color.len() != w * h || w.min(h) < 3 {
        return;
    }
    let known = f.albedo.len() == f.color.len();
    let clean = if known { clean_albedo(f) } else { None };
    let albedo: &[[f32; 3]] = if known { clean.as_ref().unwrap_or(&f.albedo) } else { &[] };
    let mut levels = vec![Level::of(f, albedo)];
    while levels.len() < 5 && levels.last().is_some_and(|l| l.w.min(l.h) >= 24) {
        levels.push(levels.last().unwrap().half());
    }
    // from the smallest copy up: fine detail from this size, everything broader from the smaller one
    let mut light: Option<Light> = None;
    for l in levels.iter().rev() {
        let mut out = l.filter();
        l.settle(&mut out);
        if let Some(small) = light {
            correct(&mut out, &small, l.w, l.h);
        }
        light = Some(out);
    }
    f.color.par_iter_mut().zip(&light.unwrap()).enumerate().with_min_len(8192).for_each(|(i, (c, l))| {
        let s = surface(albedo.get(i).copied().unwrap_or_default());
        (0..3).for_each(|k| c[k] = l[k] * s[k]);
    });
}

/// What the light is divided by. White where nothing is known: sky, black things.
#[inline(always)]
fn surface(a: [f32; 3]) -> [f32; 3] {
    let known = a[0].max(a[1]).max(a[2]) > 0.0;
    a.map(|v| if known && v.is_finite() { v.max(0.0) + 0.02 } else { 1.0 })
}

/// The surface colours of a picture with few samples per pixel are noisy as well where a pixel sees more
/// than one colour: at edges, in fine textures, in glass. The mean of `n` values between `lo` and `hi` is
/// off by `(hi - lo) / (2 sqrt(n))` at most; that tells the filter how much to smooth. `None` = good as it
/// is, or the number of samples is not known.
fn clean_albedo(f: &Frame) -> Option<Light> {
    let (w, h, n) = (f.width as usize, f.height as usize, f.stats.samples);
    if !(n > 0.0 && n < 200.0) {
        return None;
    }
    let guided = f.normal.len() == w * h && f.depth.len() == w * h;
    let mut l = Level::new(w, h);
    l.data.par_chunks_mut(w * PLANES).enumerate().for_each(|(y, out)| {
        let rows = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        let albedo = rows.map(|y| &f.albedo[y * w..][..w]);
        for x in 0..w {
            let columns = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
            let mut spread = 0.0;
            for c in 0..3 {
                let (mut lo, mut hi) = (f32::INFINITY, 0f32);
                for a in albedo {
                    for x in columns {
                        (lo, hi) = (lo.min(a[x][c]), hi.max(a[x][c]));
                    }
                }
                spread += (hi - lo) * (hi - lo) / 3.0;
                let v = albedo[1][x][c];
                out[c * w + x] = if v.is_finite() { v } else { 0.0 };
            }
            if !(spread > 3e-5 && spread.is_finite()) {
                continue;
            }
            let mut much = 0.4;
            if guided {
                // A smooth surface with short mean normals: some samples were reflected and some went
                // through, and what is rare shows less of its range than it has.
                let z = |x: usize, y: usize| f.depth[y * w + x];
                let bend = |a: f32, b: f32| (a + b - 2.0 * z(x, y)).abs();
                if bend(z(columns[0], y), z(columns[2], y)).max(bend(z(x, rows[0]), z(x, rows[2]))) < z(x, y) * 0.004 {
                    let mix: f32 = rows.iter().flat_map(|y| columns.map(|x| 1.0 - Vec3::from(f.normal[y * w + x]).length_squared())).sum();
                    much += 4.0 * smoothstep(0.0, 0.6, mix / 9.0);
                }
            }
            out[NOISE * w + x] = spread * much / (4.0 * n.max(1.0));
        }
    });
    Some(l.filter())
}

/// Give `big` the brightness of the smaller copy: whatever is broader than a pixel of that comes from
/// there. A pixel moves towards its value in the smaller copy but not past it, or the neighbours of a spark
/// would turn black.
fn correct(big: &mut Light, small: &Light, w: usize, h: usize) {
    let (sw, sh) = (w.div_ceil(2), h.div_ceil(2));
    let mut change = small.clone();
    change.par_chunks_mut(sw).enumerate().for_each(|(y, row)| {
        let (a, b) = (&big[y * 2 * w..][..w], &big[(y * 2 + 1).min(h - 1) * w..][..w]);
        for (x, o) in row.iter_mut().enumerate() {
            let (l, r) = (x * 2, (x * 2 + 1).min(w - 1));
            (0..3).for_each(|c| o[c] -= (a[l][c] + a[r][c] + b[l][c] + b[r][c]) * 0.25);
        }
    });
    big.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let near = y / 2;
        let far = if y % 2 == 0 { near.saturating_sub(1) } else { (near + 1).min(sh - 1) };
        let line = |v: &Light, x: usize| -> [f32; 3] { std::array::from_fn(|c| v[near * sw + x][c] * 0.75 + v[far * sw + x][c] * 0.25) };
        let at = |x: usize| [line(&change, x), line(small, x)];
        let mut here = at(0);
        let mut left = here;
        for (x, o) in row.chunks_mut(2).enumerate() {
            let right = if x + 1 < sw { at(x + 1) } else { here };
            for (o, side) in o.iter_mut().zip([left, right]) {
                for c in 0..3 {
                    let [change, goal] = [0, 1].map(|k| here[k][c] * 0.75 + side[k][c] * 0.25);
                    o[c] = (o[c] + change).clamp(o[c].min(goal), o[c].max(goal));
                }
            }
            (left, here) = (here, right);
        }
    });
}

/// Variance of the noise at every pixel, from the three light planes. A small filter that answers neither
/// to slopes nor to straight edges sees the noise. Its answer is averaged over a window around the pixel and
/// over the quietest window near it; the truth lies between the two where a border is close.
fn noise(l: &Level) -> Vec<f32> {
    let (w, h) = (l.w, l.h);
    let mut raw = vec![0f32; w * h];
    raw.par_chunks_mut(w).enumerate().for_each_init(Vec::new, |wide: &mut Vec<f32>, (y, out)| {
        let rows = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        for c in 0..3 {
            let [a, b, d] = rows.map(|y| l.plane(y, c));
            let mut last = a[0] - 2.0 * b[0] + d[0];
            let mut here = last;
            for x in 0..w {
                let n = (x + 1).min(w - 1);
                let next = a[n] - 2.0 * b[n] + d[n];
                let v = last - 2.0 * here + next;
                out[x] += v * v * (1.0 / 108.0);
                (last, here) = (here, next);
            }
        }
        // sum of seven pixels sideways
        wide.clear();
        wide.extend([out[0]; 3].iter().chain(&*out).chain(&[out[w - 1]; 3]));
        for (o, v) in out.iter_mut().zip(wide.windows(7)) {
            *o = v[0] + v[1] + v[2] + v[3] + v[4] + v[5] + v[6];
        }
    });
    let mut mean = vec![0f32; w * h];
    mean.par_chunks_mut(w).enumerate().for_each(|(y, o)| {
        for i in 0..7 {
            let row = &raw[(y + i).saturating_sub(3).min(h - 1) * w..][..w];
            o.iter_mut().zip(row).for_each(|(o, v)| *o += v * (1.25 / 49.0));
        }
    });
    raw.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
        let [a, b, c] = [y.saturating_sub(3), y, (y + 3).min(h - 1)].map(|y| &mean[y * w..][..w]);
        for (x, o) in out.iter_mut().enumerate() {
            let (l, r) = (x.saturating_sub(3), (x + 3).min(w - 1));
            let q = b[x].min(a[l]).min(a[r]).min(c[l]).min(c[r]);
            *o = (q + b[x]) * 0.5;
        }
    });
    raw
}

/// Calls `f` for the pixels of a row with their value and the second and third brightest one around: a line
/// has two bright neighbours, a spark has none, two sparks side by side have one.
#[inline(always)]
fn second_brightest(v: &[f32], w: usize, h: usize, y: usize, mut f: impl FnMut(usize, f32, f32, f32)) {
    // mirrored at the border: a pixel is not its own neighbour
    let near = |i: usize, n: usize| (if i == 0 { 1 } else { i - 1 }, if i + 1 == n { n - 2 } else { i + 1 });
    let (up, down) = near(y, h);
    let [a, b, c] = [up, y, down].map(|y| &v[y * w..][..w]);
    for x in 0..w {
        let (l, r) = near(x, w);
        let (mut first, mut second, mut third) = (0f32, 0f32, 0f32);
        for v in [a[l], a[x], a[r], b[l], b[r], c[l], c[x], c[r]] {
            let down = v.min(first);
            first = first.max(v);
            third = third.max(down.min(second));
            second = second.max(down);
        }
        f(x, b[x], second, third);
    }
}

impl Level {
    fn new(w: usize, h: usize) -> Level {
        Level { w, h, data: vec![0.0; w * h * PLANES] }
    }
    #[inline(always)]
    fn plane(&self, y: usize, c: usize) -> &[f32] {
        &self.data[(y * PLANES + c) * self.w..][..self.w]
    }

    /// The picture itself, single bright pixels calmed down.
    fn of(f: &Frame, clean: &[[f32; 3]]) -> Level {
        let (w, h, s) = (f.width as usize, f.height as usize, f.aux_scale.max(1) as usize);
        let fine = w * h * s * s;
        let (albedo, normal, depth) = (f.albedo.len() == w * h, f.normal.len() == fine, f.depth.len() == fine);
        let mut l = Level::new(w, h);
        l.data.par_chunks_mut(w * PLANES).enumerate().for_each(|(y, out)| {
            let mut planes: Vec<&mut [f32]> = out.chunks_mut(w).collect();
            for (x, c) in f.color[y * w..][..w].iter().enumerate() {
                let a = if albedo { f.albedo[y * w + x] } else { [0.0; 3] };
                let s = surface(a);
                let a = if albedo { clean[y * w + x] } else { a };
                for k in 0..3 {
                    planes[k][x] = if c[k].is_finite() { (c[k] / s[k]).clamp(0.0, 1e5) } else { 0.0 };
                    planes[7 + k][x] = if a[k].is_finite() { a[k].clamp(0.0, 1.0).sqrt() } else { 0.0 };
                }
            }
            // finer guides are averaged; where normals disagree the mean is short and matches nobody well
            let k = 1.0 / (s * s) as f32;
            for j in 0..s {
                let row = (y * s + j) * w * s;
                if normal {
                    for (x, n) in f.normal[row..][..w * s].chunks_exact(s).enumerate() {
                        for n in n {
                            (0..3).for_each(|c| planes[4 + c][x] += if n[c].is_finite() { n[c].clamp(-1.0, 1.0) * k } else { 0.0 });
                        }
                    }
                }
                if depth {
                    for (x, z) in f.depth[row..][..w * s].chunks_exact(s).enumerate() {
                        z.iter().for_each(|z| planes[DEPTH][x] += if z.is_finite() { z.min(1e6) * k } else { 1e6 * k });
                    }
                }
            }
        });
        // one extreme pixel would spoil the noise level around it
        l.calm(None);
        let level = noise(&l);
        l.calm(Some(&level));
        l.data.par_chunks_mut(w * PLANES).zip(level.par_chunks(w)).for_each(|(o, v)| o[NOISE * w..][..w].copy_from_slice(v));
        l.slope();
        l
    }

    /// Darken pixels that stand out from all their neighbours: by much more than the noise, or, while that
    /// is not known, by far.
    fn calm(&mut self, noise: Option<&[f32]>) {
        let (w, h) = (self.w, self.h);
        let bright: Vec<f32> = (0..h).into_par_iter().flat_map_iter(|y| {
            let [r, g, b] = [0, 1, 2].map(|c| self.plane(y, c));
            (0..w).map(|x| r[x] + g[x] + b[x])
        }).collect();
        self.data.par_chunks_mut(w * PLANES).enumerate().for_each(|(y, out)| {
            second_brightest(&bright, w, h, y, |x, here, second, _| {
                let limit = noise.map_or(second * 2.0 + 0.01, |v| second + 3.0 * v[y * w + x].sqrt());
                if here > limit {
                    let k = limit / here;
                    (0..3).for_each(|c| out[c * w + x] *= k);
                }
            });
        });
    }
    /// Sparks that found nobody like them are still there after the filter, while the noise around them is
    /// gone: now they are easy to tell.
    fn settle(&self, light: &mut Light) {
        let (w, h) = (self.w, self.h);
        let bright: Vec<f32> = light.par_iter().map(|c| c[0] + c[1] + c[2]).collect();
        light.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
            let noise = self.plane(y, NOISE);
            second_brightest(&bright, w, h, y, |x, here, second, third| {
                let limit = (second * 2.0).min(third * 4.0) + 0.3 * noise[x].sqrt();
                if here > limit {
                    out[x] = out[x].map(|c| c * (limit / here));
                }
            });
        });
    }

    /// How much depth may differ between neighbours: more on steep surfaces.
    fn slope(&mut self) {
        let (w, h) = (self.w, self.h);
        let mut found = vec![0f32; w * h];
        found.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
            let [a, z, b] = [y.saturating_sub(1), y, (y + 1).min(h - 1)].map(|y| self.plane(y, DEPTH));
            for (x, o) in out.iter_mut().enumerate() {
                // the smaller of the steps on both sides: a gap on one side is not a slope
                let g = |a: f32, b: f32| (z[x] - a).abs().min((b - z[x]).abs());
                let (dx, dy) = (g(z[x.saturating_sub(1)], z[(x + 1).min(w - 1)]), g(a[x], b[x]));
                *o = 1.0 / (0.004 * z[x].abs() + 3.0 * dx.max(dy) + 1e-6);
            }
        });
        self.data.par_chunks_mut(w * PLANES).zip(found.par_chunks(w)).for_each(|(o, f)| o[(DEPTH + 1) * w..].copy_from_slice(f));
    }
    fn half(&self) -> Level {
        let (w, h) = (self.w, self.h);
        let mut l = Level::new(w.div_ceil(2), h.div_ceil(2));
        let sw = l.w;
        l.data.par_chunks_mut(sw * PLANES).enumerate().for_each(|(y, out)| {
            for (c, o) in out.chunks_mut(sw).enumerate().take(DEPTH + 1) {
                let (a, b) = (self.plane(y * 2, c), self.plane((y * 2 + 1).min(h - 1), c));
                // averaging four independent pixels leaves a quarter of the variance
                let k = if c == NOISE { 0.25 * 0.25 } else { 0.25 };
                for (o, (a, b)) in o.iter_mut().zip(a.chunks(2).zip(b.chunks(2))) {
                    *o = (a[0] + a[a.len() - 1] + b[0] + b[b.len() - 1]) * k;
                }
            }
        });
        l.slope();
        l
    }

    /// Nothing to do here: guides without noise.
    fn is_quiet(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        (y..y + h).all(|y| self.plane(y, NOISE)[x..x + w].iter().all(|v| *v == 0.0))
    }
    fn filter(&self) -> Light {
        let (w, h) = (self.w, self.h);
        let mut out = vec![[0f32; 3]; w * h];
        out.par_chunks_mut(w * ROWS).enumerate().for_each_init(Tile::default, |t, (k, band)| {
            let y = k * ROWS;
            for x in (0..w).step_by(TILE) {
                let (tw, th) = (TILE.min(w - x), band.len() / w);
                if self.is_quiet(x, y, tw, th) {
                    for (j, row) in band.chunks_mut(w).enumerate() {
                        let planes = [0, 1, 2].map(|c| self.plane(y + j, c));
                        (x..x + tw).for_each(|i| row[i] = planes.map(|p| p[i]));
                    }
                    continue;
                }
                t.load(self, x, y, th);
                t.run();
                for (j, row) in band.chunks_mut(w).enumerate() {
                    for (i, o) in row[x..x + tw].iter_mut().enumerate() {
                        let k = 1.0 / t.weight[j][i];
                        *o = std::array::from_fn(|c| t.sum[c][j][i] * k);
                    }
                }
            }
        });
        out
    }
}

const ROWS: usize = 16;
const TW: usize = TILE + 2 * PAD + 8;
const TH: usize = ROWS + 2 * PAD;
/// A piece of the picture with a margin, small enough for the cache.
struct Tile {
    planes: Vec<[f32; TW * TH]>,
    sum: [[[f32; TILE]; ROWS]; 3],
    weight: [[f32; TILE]; ROWS],
    rows: usize,
}
impl Default for Tile {
    fn default() -> Self {
        Tile { planes: vec![[0.0; TW * TH]; PLANES], sum: [[[0.0; TILE]; ROWS]; 3], weight: [[0.0; TILE]; ROWS], rows: 0 }
    }
}
impl Tile {
    fn load(&mut self, l: &Level, x: usize, y: usize, h: usize) {
        self.rows = h;
        for (c, t) in self.planes.iter_mut().enumerate() {
            for j in 0..h + 2 * PAD {
                let row = l.plane((y + j).saturating_sub(PAD).min(l.h - 1), c);
                let o = &mut t[j * TW..][..TW];
                if x >= PAD && x - PAD + TW <= l.w {
                    o.copy_from_slice(&row[x - PAD..][..TW]);
                } else {
                    for (i, o) in o.iter_mut().enumerate() {
                        *o = row[(x + i).saturating_sub(PAD).min(l.w - 1)];
                    }
                }
            }
        }
    }
    fn run(&mut self) {
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            // SAFETY: the processor has these instructions
            return unsafe { self.run_avx2() };
        }
        self.work();
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn run_avx2(&mut self) {
        self.work();
    }

    #[inline(always)]
    fn work(&mut self) {
        // a little wider than needed: whole vectors
        const N: usize = TILE + 8;
        for c in 0..3 {
            for j in 0..self.rows {
                self.sum[c][j].copy_from_slice(&self.planes[c][(j + PAD) * TW + PAD..][..TILE]);
            }
        }
        self.weight = [[1.0; TILE]; ROWS];
        // distances, summed over three pixels sideways
        let mut dist = [[0f32; N]; ROWS + 2 * P];
        for dy in -(R as isize)..=R as isize {
            for dx in -(R as isize)..=R as isize {
                if (dx, dy) == (0, 0) {
                    continue;
                }
                // how different two pixels are, compared with what noise alone would do
                for (j, o) in dist[..self.rows + 2 * P].iter_mut().enumerate() {
                    let at = (j + R) * TW + R;
                    let to = (at as isize + dy * TW as isize + dx) as usize;
                    let p = |c: usize| -> &[f32; N] { self.planes[c][at..at + N].try_into().unwrap() };
                    let q = |c: usize| -> &[f32; N] { self.planes[c][to..to + N].try_into().unwrap() };
                    let (r0, g0, b0, v0) = (p(0), p(1), p(2), p(NOISE));
                    let (r1, g1, b1, v1) = (q(0), q(1), q(2), q(NOISE));
                    let mut d = [0f32; N];
                    for i in 0..N {
                        let (r, g, b) = (r0[i] - r1[i], g0[i] - g1[i], b0[i] - b1[i]);
                        let e = (r * r + g * g + b * b) * (1.0 / 3.0);
                        let least = if v1[i] < v0[i] { v1[i] } else { v0[i] };
                        d[i] = (e - (v0[i] + least)) / (1e-7 + v0[i] + v1[i]);
                    }
                    for i in 0..TILE {
                        o[i] = d[i] + d[i + 1] + d[i + 2];
                    }
                }
                let far = 1.0 / (dx.abs().max(dy.abs())) as f32;
                for j in 0..self.rows {
                    let at = (j + PAD) * TW + PAD;
                    let to = (at as isize + dy * TW as isize + dx) as usize;
                    let p = |c: usize| -> &[f32; TILE] { self.planes[c][at..at + TILE].try_into().unwrap() };
                    let q = |c: usize| -> &[f32; TILE] { self.planes[c][to..to + TILE].try_into().unwrap() };
                    let (d0, d1, d2) = (&dist[j], &dist[j + 1], &dist[j + 2]);
                    let (nx0, ny0, nz0, nx1, ny1, nz1) = (p(4), p(5), p(6), q(4), q(5), q(6));
                    let (ar0, ag0, ab0, ar1, ag1, ab1) = (p(7), p(8), p(9), q(7), q(8), q(9));
                    let (z0, z1, s0) = (p(DEPTH), q(DEPTH), p(DEPTH + 1));
                    let mut w = [0f32; TILE];
                    for i in 0..TILE {
                        let (nx, ny, nz) = (nx0[i] - nx1[i], ny0[i] - ny1[i], nz0[i] - nz1[i]);
                        let (r, g, b) = (ar0[i] - ar1[i], ag0[i] - ag1[i], ab0[i] - ab1[i]);
                        let z = (z0[i] - z1[i]) * s0[i] * far;
                        let patch = (d0[i] + d1[i] + d2[i]) * (1.0 / 9.0);
                        let patch = if patch > 0.0 { patch } else { 0.0 };
                        // exp(-x) as (1 - x/8)^8
                        let x = patch + (nx * nx + ny * ny + nz * nz) * NORMAL + (r * r + g * g + b * b) * COLOR + z * z;
                        let k = 1.0 - x * 0.125;
                        let k = if k > 0.0 { k } else { 0.0 };
                        let k = k * k;
                        let k = k * k;
                        w[i] = k * k;
                    }
                    let (r, g, b) = (q(0), q(1), q(2));
                    let [sr, sg, sb] = &mut self.sum;
                    let (sr, sg, sb, sw) = (&mut sr[j], &mut sg[j], &mut sb[j], &mut self.weight[j]);
                    for i in 0..TILE {
                        sr[i] += r[i] * w[i];
                        sg[i] += g[i] * w[i];
                        sb[i] += b[i] * w[i];
                        sw[i] += w[i];
                    }
                }
            }
        }
    }
}
/// How much differences between guides count.
const NORMAL: f32 = 8.0;
const COLOR: f32 = 20.0;

#[cfg(test)]
mod tests {
    use super::{super::{testing::*, view::*}, *};
    use image::RgbaImage;

    /// Noisy pictures of two scenes by Cycles and one by Genga, made by scripts; not in the repository. Tests that need them do nothing without them.
    fn read(name: &str) -> Option<Vec<f32>> {
        let b = std::fs::read(format!("{}/.cache/genga-ref/samples/R3/{name}.f32", std::env::var("HOME").ok()?)).ok()?;
        Some(b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    fn sample(scene: &str, spp: u32) -> Option<Frame> {
        let read = |n: &str| read(&format!("{scene}{n}"));
        let triples = |v: Vec<f32>| -> Vec<[f32; 3]> { v.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect() };
        let guides = if spp > 1000 { 64 } else { spp };
        let (width, height) = if scene == "k_" { (1920, 1080) } else { (1280, 720) };
        Some(Frame {
            width, height, aux_scale: 1,
            color: read(&format!("color{spp}"))?.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect(),
            albedo: triples(read(&format!("albedo{guides}"))?),
            normal: triples(read(&format!("normal{guides}"))?),
            depth: read(&format!("depth{guides}"))?,
            stats: crate::Stats { samples: spp as f32, ..Default::default() },
            ..Default::default()
        })
    }
    fn shown(f: &Frame) -> RgbaImage {
        let lut = Lut::of(&ViewSettings::default(), &Grade::default());
        RgbaImage::from_fn(f.width, f.height, |x, y| {
            let c = lut.get(Vec4::from(f.color[(y * f.width + x) as usize])).to_array();
            image::Rgba([0, 1, 2].map(|i| (c[i] * 255.0 + 0.5) as u8).into_iter().chain([255]).collect::<Vec<_>>().try_into().unwrap())
        })
    }
    /// Peak signal to noise ratio in decibels, of the pictures as people see them.
    fn quality(a: &RgbaImage, b: &RgbaImage) -> f32 {
        let e: f64 = a.pixels().zip(b.pixels()).map(|(a, b)| (0..3).map(|i| (a[i] as f64 - b[i] as f64).powi(2)).sum::<f64>()).sum();
        (10.0 * (255.0f64 * 255.0 / (e / (3 * a.width() * a.height()) as f64)).log10()) as f32
    }

    /// A flat wall with a fine checkered texture; the right half lies in a hard shadow. Every pixel's
    /// light is off by up to `noise` of itself.
    fn wall(w: u32, h: u32, noise: f32) -> (Frame, Vec<[f32; 4]>) {
        let mut seed = 1u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let albedo: Vec<[f32; 3]> = (0..w * h).map(|i| if (i % w + i / w) % 2 == 0 { [0.8, 0.7, 0.2] } else { [0.1, 0.1, 0.3] }).collect();
        let clean: Vec<[f32; 4]> = albedo.iter().enumerate().map(|(i, a)| {
            let light = if i as u32 % w < w / 2 { 1.0 } else { 0.1 };
            [a[0] * light, a[1] * light, a[2] * light, 1.0]
        }).collect();
        let color = clean.iter().map(|c| [0, 1, 2, 3].map(|k| if k == 3 { 1.0 } else { c[k] * (1.0 + noise * random()) })).collect();
        let n = (w * h) as usize;
        (Frame { width: w, height: h, aux_scale: 1, color, albedo, normal: vec![[0.0, 0.0, 1.0]; n], depth: vec![5.0; n], ..Default::default() }, clean)
    }
    /// mean difference in a column range, relative to the right value
    fn off(f: &Frame, clean: &[[f32; 4]], columns: std::ops::Range<u32>) -> f32 {
        let v: Vec<f32> = f.color.iter().zip(clean).enumerate().filter(|(i, _)| columns.contains(&(*i as u32 % f.width))).map(|(_, (a, b))| (a[0] - b[0]).abs() / b[0]).collect();
        v.iter().sum::<f32>() / v.len() as f32
    }

    #[test]
    fn noise_goes_texture_and_shadow_stay() {
        let (mut f, clean) = wall(200, 120, 0.6);
        let before = off(&f, &clean, 0..200);
        denoise(&mut f);
        let (open, shadow, edge) = (off(&f, &clean, 10..90), off(&f, &clean, 110..190), off(&f, &clean, 98..102));
        println!("off by {before:.3} before, {open:.4} in the light, {shadow:.4} in the shadow, {edge:.4} at its edge");
        assert!(before > 0.29 && open < 0.05 && shadow < 0.05 && edge < 0.2);
        assert!(f.color.iter().all(|c| c[3] == 1.0));
    }
    #[test]
    fn a_clean_picture_stays() {
        let (mut f, clean) = wall(200, 120, 0.0);
        denoise(&mut f);
        let worst = f.color.iter().zip(&clean).map(|(a, b)| (a[0] - b[0]).abs() / b[0]).fold(0.0, f32::max);
        assert!(worst < 0.001, "{worst}");
    }
    #[test]
    fn fireflies_go() {
        for noise in [0.0, 0.3] {
            let (mut f, clean) = wall(200, 120, noise);
            let spots = [(40, 30), (41, 80), (150, 60), (0, 0), (199, 119), (99, 50)];
            for (x, y) in spots {
                f.color[y * 200 + x] = [500.0, 300.0, 100.0, 1.0];
            }
            denoise(&mut f);
            for (x, y) in spots {
                for (x, y) in [(x, y), ((x + 1).min(199), y), (x, (y + 1).min(119))] {
                    let (got, want) = (f.color[y * 200 + x][0], clean[y * 200 + x][0]);
                    assert!((got - want).abs() < want, "noise {noise} at {x} {y}: {got} instead of {want}");
                }
            }
        }
    }
    #[test]
    fn odd_pictures_do_no_harm() {
        for (w, h) in [(0, 0), (1, 1), (2, 5), (3, 3), (3, 2000), (2000, 3), (17, 31), (65, 49)] {
            let (f, _) = wall(w, h, 0.4);
            // all guides, none, guides of the wrong length
            for guides in 0..3 {
                let mut f = f.clone();
                if guides > 0 {
                    f.albedo.truncate(if guides == 1 { 0 } else { 5 });
                    f.normal.clear();
                    f.depth.truncate(guides - 1);
                }
                denoise(&mut f);
                assert!(f.color.len() == (w * h) as usize && f.color.iter().flatten().all(|v| v.is_finite()));
            }
        }
        let (mut f, _) = wall(64, 48, 0.4);
        f.color[100] = [f32::NAN, f32::INFINITY, -5.0, 1.0];
        f.albedo[200] = [f32::NAN; 3];
        f.normal[300] = [f32::NAN; 3];
        f.depth[400] = f32::NAN;
        f.depth[500] = f32::INFINITY;
        denoise(&mut f);
        assert!(f.color.iter().flatten().all(|v| v.is_finite() && *v < 3.0));
    }
    #[test]
    fn finer_guides_give_the_same() {
        let (mut f, clean) = wall(100, 60, 0.6);
        f.aux_scale = 2;
        f.normal = vec![[0.0, 0.0, 1.0]; 100 * 60 * 4];
        f.depth = vec![5.0; 100 * 60 * 4];
        denoise(&mut f);
        assert!(off(&f, &clean, 5..45) < 0.05);
    }

    #[test]
    #[ignore = "speed"]
    fn speed() {
        let Some(f) = sample("", 16) else { return };
        println!("whole {}", measure(5, || f.clone(), |mut f| denoise(&mut f)));
        let big = |v: &[[f32; 3]]| -> Vec<[f32; 3]> { (0..1920 * 1080).map(|i| v[i / 1920 % 720 * 1280 + i % 1920 % 1280]).collect() };
        let hd = Frame {
            width: 1920, height: 1080, aux_scale: 1, albedo: big(&f.albedo), normal: big(&f.normal),
            color: (0..1920 * 1080).map(|i| f.color[i / 1920 % 720 * 1280 + i % 1920 % 1280]).collect(),
            depth: (0..1920 * 1080).map(|i| f.depth[i / 1920 % 720 * 1280 + i % 1920 % 1280]).collect(),
            ..Default::default()
        };
        println!("1080p {}", measure(7, || hd.clone(), |mut f| denoise(&mut f)));
        println!("first level {}", measure(5, || (), |_| { std::hint::black_box(Level::of(&f, &f.albedo)); }));
        let l = Level::of(&f, &f.albedo);
        println!("filter {}", measure(5, || (), |_| { std::hint::black_box(l.filter()); }));
        println!("half {}", measure(5, || (), |_| { std::hint::black_box(l.half()); }));
        let mut t = Tile::default();
        t.load(&l, 300, 300, 16);
        println!("tile x 20 {}", measure(300, || (), |_| for _ in 0..20 { t.run() }));
    }
    #[test]
    #[ignore = "needs the Cycles samples"]
    fn against_the_truth() {
        // scene, places worth a look
        for (scene, places) in [("", [(330, 330), (835, 360)]), ("b_", [(150, 330), (800, 330)]), ("k_", [(600, 380), (980, 700)])] {
            let want = if scene == "k_" {
                let Ok(p) = image::open(format!("{}/.cache/genga-ref/samples/R3/k_truth.png", std::env::var("HOME").unwrap())) else { return };
                p.to_rgba8()
            } else {
                let Some(truth) = sample(scene, 4096) else { return };
                shown(&truth)
            };
            let light = |p: &RgbaImage| p.pixels().map(|p| color::srgb_to_linear(p[1] as f32 / 255.0) as f64).sum::<f64>();
            let mut out = vec![];
            for spp in [4, 16, 64, 4096] {
                let Some(mut f) = sample(scene, spp) else { continue };
                let noisy = shown(&f);
                let ms = measure(1, || (), |_| denoise(&mut f));
                let clean = shown(&f);
                let best = read(&format!("{scene}oidn{spp}")).map(|v| shown(&Frame { color: v.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect(), ..f.clone() }));
                println!("{scene}{spp:5} samples: {:.2} dB -> {:.2} dB (Open Image Denoise {:.2} dB), brightness {:.4}, {ms}",
                    quality(&noisy, &want), quality(&clean, &want), best.as_ref().map_or(0.0, |b| quality(b, &want)), light(&clean) / light(&want));
                save(&format!("{scene}denoised{spp}.png"), &clean);
                save(&format!("{scene}error{spp}.png"), &RgbaImage::from_fn(f.width, f.height, |x, y| {
                    let (a, b) = (clean.get_pixel(x, y), want.get_pixel(x, y));
                    image::Rgba([0, 1, 2, 3].map(|i| if i == 3 { 255 } else { (a[i].abs_diff(b[i]) as u32 * 6).min(255) as u8 }))
                }));
                if spp < 20 {
                    for (x, y) in places {
                        out.extend([&noisy, &clean, best.as_ref().unwrap_or(&clean), &want].map(|p| zoom(p, x, y, 240, 220, 2)));
                    }
                }
            }
            save(&format!("{scene}denoise.png"), &sheet(&out, 4));
        }
    }
}
