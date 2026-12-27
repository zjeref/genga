//! Distortion and chromatic aberration: the picture as a real lens would bend it.

use genga_core::*;
use rayon::prelude::*;

/// Whole and broken part of a position that is not negative. (`floor` would be a function call.)
#[inline(always)]
fn split(q: Vec2) -> (usize, usize, Vec2) {
    let (x, y) = (q.x as i32, q.y as i32);
    (x as usize, y as usize, q - vec2(x as f32, y as f32))
}

/// Where a pixel of the finished picture comes from.
pub struct Lens {
    centre: Vec2,
    /// 1 / distance from the centre to a corner
    pub unit: f32,
    pub bend: f32,
    pub zoom: f32,
    /// relative size difference between the red and the blue picture
    pub split: f32,
}
impl Lens {
    pub fn new(w: usize, h: usize, distortion: f32, aberration: f32) -> Option<Lens> {
        if distortion == 0.0 && aberration == 0.0 || w * h == 0 {
            return None;
        }
        let centre = vec2(w as f32, h as f32) * 0.5;
        let unit = 1.0 / centre.length();
        let bend = distortion.clamp(-1.0, 1.0) * if distortion > 0.0 { 0.5 } else { 0.25 };
        // enlarge just enough that no pixel looks outside: the corners decide for a barrel, the middle
        // of the longer edges for a pincushion
        let near = centre.min_element() * unit;
        let zoom = 1.0 / (1.0 + bend * if bend > 0.0 { 1.0 } else { near * near });
        let split = aberration.clamp(-2.0, 2.0) * 0.012;
        Some(Lens { centre, unit, bend, zoom: zoom / (1.0 + split.abs()), split })
    }
    fn source(&self, x: usize, y: usize) -> Vec2 {
        let d = vec2(x as f32 + 0.5, y as f32 + 0.5) - self.centre;
        let r = d.length() * self.unit;
        d * ((1.0 + self.bend * r * r) * self.zoom)
    }

    pub fn color(&self, src: &[[f32; 4]], w: usize, h: usize) -> Vec<[f32; 4]> {
        let mut out = vec![[0f32; 4]; src.len()];
        let at = |p: Vec2| {
            let q = (p + self.centre - 0.5).clamp(Vec2::ZERO, vec2(w as f32 - 1.0, h as f32 - 1.0));
            let (x, y, f) = split(q);
            (x, y, (x + 1).min(w - 1), (y + 1).min(h - 1), f)
        };
        let linear = |p: Vec2| {
            let (x, y, x1, y1, f) = at(p);
            let g = |x: usize, y: usize| Vec4::from(src[y * w + x]);
            g(x, y).lerp(g(x1, y), f.x).lerp(g(x, y1).lerp(g(x1, y1), f.x), f.y)
        };
        // Catmull-Rom in five linear lookups would blur less than one, but still needs clamping against
        // rings around highlights; sixteen direct reads are as fast here
        let sharp = |p: Vec2| {
            let (x, y, x1, y1, f) = at(p);
            let weights = |t: f32| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
            let (wx, wy) = (weights(f.x), weights(f.y));
            let xs = [x.saturating_sub(1), x, x1, (x1 + 1).min(w - 1)];
            let ys = [y.saturating_sub(1), y, y1, (y1 + 1).min(h - 1)];
            let mut sum = Vec4::ZERO;
            for (j, wy) in ys.iter().zip(wy) {
                let row = &src[j * w..][..w];
                sum += (Vec4::from(row[xs[0]]) * wx[0] + Vec4::from(row[xs[1]]) * wx[1] + Vec4::from(row[xs[2]]) * wx[2] + Vec4::from(row[xs[3]]) * wx[3]) * wy;
            }
            let near = [(x, y), (x1, y), (x, y1), (x1, y1)].map(|(x, y)| Vec4::from(src[y * w + x]));
            let (lo, hi) = near[1..].iter().fold((near[0], near[0]), |(a, b), c| (a.min(*c), b.max(*c)));
            sum.clamp(lo, hi)
        };
        // a small spectrum along the line to the centre, red at one end and blue at the other: for every
        // number of steps their places (-1..1) and colours
        let spectra: Vec<Vec<(f32, Vec4)>> = (0..=24).map(|n| {
            let mut s: Vec<_> = (0..n).map(|i| {
                let t = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
                (t, Vec4::new((t + 0.25).max(0.0), (0.75 - t.abs()).max(0.0), (0.25 - t).max(0.0), 1.0))
            }).collect();
            let all: Vec4 = s.iter().map(|s| s.1).sum();
            s.iter_mut().for_each(|s| s.1 /= all);
            s
        }).collect();
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                let p = self.source(x, y);
                let shift = p.length() * self.split.abs();
                *o = if shift < 0.2 {
                    sharp(p)
                } else {
                    let n = (shift as usize * 2 + 2).clamp(3, 24);
                    spectra[n].iter().map(|(t, k)| linear(p * (1.0 + self.split * t)) * *k).sum()
                }
                .to_array();
            }
        });
        out
    }

    /// The same for packed ink (straight colour, coverage in the highest byte).
    pub fn ink(&self, src: &[u32], w: usize, h: usize) -> Vec<u32> {
        let mut out = vec![0u32; src.len()];
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                let q = (self.source(x, y) + self.centre - 0.5).clamp(Vec2::ZERO, vec2(w as f32 - 1.0, h as f32 - 1.0));
                let (x0, y0, f) = split(q);
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                let (mut sum, mut cover, mut any) = ([0f32; 3], 0.0, 0);
                for (p, k) in [(y0 * w + x0, (1.0 - f.x) * (1.0 - f.y)), (y0 * w + x1, f.x * (1.0 - f.y)), (y1 * w + x0, (1.0 - f.x) * f.y), (y1 * w + x1, f.x * f.y)] {
                    let c = src[p].to_le_bytes();
                    any |= src[p];
                    let a = c[3] as f32 * k;
                    cover += a;
                    (0..3).for_each(|i| sum[i] += c[i] as f32 * a);
                }
                if any != 0 && cover > 0.0 {
                    let c = sum.map(|s| (s / cover + 0.5) as u8);
                    *o = u32::from_le_bytes([c[0], c[1], c[2], (cover + 0.5) as u8]);
                }
            }
        });
        out
    }
}
