//! Effects on the finished display colours: grain, paper, posterize, halftone, letterbox.

use genga_core::*;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

const TILE: usize = 512;

/// One value per pixel that repeats every `TILE` pixels.
pub struct Tile(pub Vec<f32>);
impl Tile {
    /// White noise, blurred to grains of about `size` pixels, scaled to standard deviation 1.
    fn grain(seed: u64, size: f32) -> Tile {
        let mut r = Rng::new(seed);
        let v: Vec<f32> = (0..TILE * TILE).map(|_| r.f32() + r.f32() + r.f32() + r.f32() - 2.0).collect();
        Tile(normalized(blur(&v, size * 0.42, size * 0.42)))
    }
    fn row(&self, y: usize) -> &[f32] {
        &self.0[(y % TILE) * TILE..][..TILE]
    }
    /// Drawing paper: tooth at several sizes, and fibres.
    fn paper(scale: f32) -> Tile {
        let mut sum = vec![0f32; TILE * TILE];
        // width and height of the specks, strength
        for (i, (sx, sy, k)) in [(0.7, 0.7, 0.5), (1.6, 1.6, 0.9), (4.0, 4.0, 0.6), (9.0, 9.0, 0.35), (4.0, 1.0, 0.25), (1.0, 4.0, 0.25)].into_iter().enumerate() {
            let mut r = Rng::new(900 + i as u64);
            let v: Vec<f32> = (0..TILE * TILE).map(|_| r.f32() - 0.5).collect();
            for (s, v) in sum.iter_mut().zip(normalized(blur(&v, sx * scale, sy * scale))) {
                *s += v * k;
            }
        }
        Tile(normalized(sum))
    }
}
fn normalized(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.len() as f32;
    let mean = v.iter().sum::<f32>() / n;
    let dev = (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n).sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x = (*x - mean) / dev);
    v
}
/// Gaussian blur that wraps around.
fn blur(v: &[f32], sx: f32, sy: f32) -> Vec<f32> {
    let pass = |v: &[f32], s: f32| -> Vec<f32> {
        if s < 0.2 {
            return v.to_vec();
        }
        let r = ((s * 2.7).ceil() as usize).min(TILE / 2 - 1);
        let k: Vec<f32> = (0..=2 * r).map(|i| (-0.5 * ((i as f32 - r as f32) / s).powi(2)).exp()).collect();
        let mut out = vec![0f32; v.len()];
        out.par_chunks_mut(TILE).zip(v.par_chunks(TILE)).for_each(|(o, v)| {
            for (x, o) in o.iter_mut().enumerate() {
                *o = k.iter().enumerate().map(|(i, k)| v[(x + TILE + i - r) % TILE] * k).sum();
            }
        });
        out
    };
    let turn = |v: Vec<f32>| -> Vec<f32> { (0..TILE * TILE).map(|i| v[(i % TILE) * TILE + i / TILE]).collect() };
    turn(pass(&turn(pass(v, sx)), sy))
}
/// Tiles are made once per size.
fn tile(paper: bool, size: f32) -> Arc<Tile> {
    static KEPT: Mutex<Vec<((bool, u32), Arc<Tile>)>> = Mutex::new(vec![]);
    let key = (paper, (size * 16.0).round() as u32);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, t)) = kept.iter().find(|(k, _)| *k == key) {
        return t.clone();
    }
    let size = key.1.max(1) as f32 / 16.0;
    let t = Arc::new(if paper { Tile::paper(size) } else { Tile::grain(77, size) });
    if kept.len() > 8 {
        kept.remove(0);
    }
    kept.push((key, t.clone()));
    t
}

pub struct Grain {
    pub amount: f32,
    pub tile: Arc<Tile>,
    /// where the tile lies for luminance (twice) and for the three colours
    pub shift: [(usize, usize); 5],
}
pub struct Halftone {
    pub amount: f32,
    /// picture to dot grid, turned by 45 degrees
    pub step: Vec2,
}
/// What happens after the view transform.
pub struct Finish {
    w: usize,
    h: usize,
    pub grain: Option<Grain>,
    pub paper: Option<(f32, Arc<Tile>)>,
    pub halftone: Option<Halftone>,
    /// posterize: number of levels - 1
    pub levels: Option<f32>,
    /// columns and rows covered by cinema bars on each side
    pub bars: Vec2,
}
impl Finish {
    pub fn new(p: &PostSettings, w: usize, h: usize, frame: f32) -> Finish {
        let scale = h as f32 / 1080.0;
        let grain = (p.film_grain > 0.0).then(|| {
            let mut r = Rng::new(frame.to_bits() as u64 ^ 0x6A09_E667);
            Grain { amount: p.film_grain, tile: tile(false, (1.7 * scale).clamp(0.5, 12.0)), shift: std::array::from_fn(|_| (r.index(TILE), r.index(TILE))) }
        });
        let halftone = (p.halftone > 0.0).then(|| {
            let cell = (p.halftone_scale * scale).max(2.5);
            Halftone { amount: p.halftone.min(1.0), step: Vec2::splat(std::f32::consts::FRAC_1_SQRT_2 / cell) }
        });
        let bars = if p.letterbox > 0.0 && w * h > 0 {
            let (wf, hf) = (w as f32, h as f32);
            vec2((wf - hf * p.letterbox).max(0.0), (hf - wf / p.letterbox).max(0.0)) * 0.5
        } else {
            Vec2::ZERO
        };
        Finish { w, h, grain, paper: (p.paper > 0.0).then(|| (p.paper, tile(true, scale.clamp(0.25, 4.0)))), halftone, levels: (p.posterize > 0).then(|| p.posterize.max(2) as f32 - 1.0), bars }
    }
    /// Does a row need its neighbours ([`Finish::posterize`])?
    pub fn wants_neighbours(&self) -> bool {
        self.levels.is_some()
    }
    pub fn changes_colors(&self) -> bool {
        self.grain.is_some() || self.paper.is_some() || self.halftone.is_some() || self.levels.is_some()
    }

    /// Do equal colours look different from place to place?
    pub fn varies(&self) -> bool {
        self.grain.is_some() || self.paper.is_some() || self.halftone.is_some()
    }

    /// `row`: display colours 0..1, straight alpha. `around`: the rows above and below, before any effect.
    pub fn apply(&self, y: usize, row: &mut [Vec4], around: Option<[&[Vec4]; 2]>) {
        if let Some(g) = &self.grain {
            let tiles = g.shift.map(|(sx, sy)| (sx, g.tile.row(y + sy)));
            let read = |k: usize, x: usize| tiles[k].1[(x + tiles[k].0) % TILE];
            for (x, c) in row.iter_mut().enumerate() {
                let l = luma(*c);
                // film: most visible in the middle tones, none in pure white
                let k = g.amount * 0.075 * (0.3 + 3.2 * l * (1.0 - l)).min(1.0) * (1.0 - l * l * l);
                // two shifts of the tile together do not repeat visibly
                let all = (read(0, x) + read(1, x)) * 0.6;
                *c += Vec4::new(all + read(2, x) * 0.35, all + read(3, x) * 0.35, all + read(4, x) * 0.45, 0.0) * k;
            }
        }
        if let Some((amount, t)) = &self.paper {
            let t = t.row(y);
            for (x, c) in row.iter_mut().enumerate() {
                // pigment gathers in the grooves: darker tones show more of them
                let l = luma(*c);
                let k = 1.0 + t[x % TILE] * amount * (0.075 - 0.045 * l);
                *c = (*c * (k * (1.0 - amount * 0.03)) + Vec4::new(0.018, 0.012, 0.0, 0.0) * *amount).with_w(c.w);
            }
        }
        if let (Some(n), Some([above, below])) = (self.levels, around) {
            self.posterize(n, row, above, below);
        }
        if let Some(t) = &self.halftone {
            for (x, c) in row.iter_mut().enumerate() {
                let shade = 1.0 - smoothstep(0.06, 0.62, luma(*c));
                if shade <= 0.0 {
                    continue;
                }
                let (u, v) = ((x as f32 + y as f32) * t.step.x, (x as f32 - y as f32) * t.step.y);
                // hills with round tops: a dot is what sticks out above the water level
                let (su, cu) = (u * std::f32::consts::TAU).sin_cos();
                let (sv, cv) = (v * std::f32::consts::TAU).sin_cos();
                let hill = 0.5 + 0.25 * (cu + cv);
                let slope = 0.25 * std::f32::consts::TAU * std::f32::consts::SQRT_2 * t.step.x * (su * su + sv * sv).sqrt();
                let level = 1.0 - shade * 0.86;
                let dot = ((hill - level) / slope.max(0.01) + 0.5).clamp(0.0, 1.0);
                *c = (*c * (1.0 - 0.62 * dot * t.amount)).with_w(c.w);
            }
        }
        if self.bars != Vec2::ZERO {
            let cover = |i: usize, n: usize, bar: f32| (bar - i as f32).max(i as f32 + 1.0 - (n as f32 - bar)).clamp(0.0, 1.0);
            let k = cover(y, self.h, self.bars.y);
            for (x, c) in row.iter_mut().enumerate() {
                let k = k.max(cover(x, self.w, self.bars.x));
                if k > 0.0 {
                    let a = k + c.w * (1.0 - k);
                    *c = (*c * (c.w * (1.0 - k) / a.max(1e-6))).with_w(a);
                }
            }
        }
    }

    /// Few levels per channel, with smooth borders where the picture is smooth.
    fn posterize(&self, n: f32, row: &mut [Vec4], above: &[Vec4], below: &[Vec4]) {
        let w = row.len();
        let mut left = row[0];
        for x in 0..w {
            let here = row[x];
            let right = row[(x + 1).min(w - 1)];
            let across = (here - left).abs().min((right - here).abs()).max(Vec4::ZERO);
            let down = (here - above[x]).abs().min((below[x] - here).abs());
            let width = (across.max(down) * n).max(Vec4::splat(1e-3));
            let t = here.clamp(Vec4::ZERO, Vec4::ONE) * n;
            let k = t.floor();
            row[x] = ((k + ((t - k - 0.5) / width + 0.5).clamp(Vec4::ZERO, Vec4::ONE)) / n).with_w(here.w);
            left = here;
        }
    }
}
#[inline(always)]
fn luma(c: Vec4) -> f32 {
    c.truncate().dot(Vec3::new(0.2126, 0.7152, 0.0722)).clamp(0.0, 1.0)
}
