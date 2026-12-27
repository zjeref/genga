//! Light that spreads over the picture: bloom, streaks, diffusion. Everything works on a half-size
//! copy and a pyramid of smaller ones, so wide glows cost no more than narrow ones.

use genga_core::*;
use rayon::prelude::*;

/// Brightest light that takes part; keeps one stray pixel from flooding the picture.
const CAP: f32 = 200.0;

#[derive(Clone)]
struct Layer {
    w: usize,
    h: usize,
    px: Vec<Vec4>,
}
impl Layer {
    fn new(w: usize, h: usize) -> Layer {
        Layer { w, h, px: vec![Vec4::ZERO; w * h] }
    }
    fn row(&self, y: usize) -> &[Vec4] {
        &self.px[y * self.w..][..self.w]
    }
    /// Half the size, blurred by [1 3 3 1] / 8 in both directions.
    fn smaller(&self) -> Layer {
        shrink(self.w, self.h, |y| self.row(y), |c| c)
    }
}

/// Shrink a picture by two with a tent filter; `f` is applied to every pixel first.
fn shrink<'a, P: Copy + Sync + 'a>(w: usize, h: usize, row: impl Fn(usize) -> &'a [P] + Sync, f: impl Fn(P) -> Vec4 + Sync) -> Layer {
    let mut out = Layer::new(w.div_ceil(2), h.div_ceil(2));
    let ow = out.w;
    let batch = 8;
    out.px.par_chunks_mut(ow * batch).enumerate().for_each(|(b, rows)| {
        // the last four source rows, already filtered sideways
        let mut ring: [(usize, Vec<Vec4>); 4] = std::array::from_fn(|_| (usize::MAX, vec![Vec4::ZERO; ow]));
        let mut wide = vec![Vec4::ZERO; w + 3];
        for (k, o) in rows.chunks_mut(ow).enumerate() {
            let y = ((b * batch + k) * 2) as isize;
            let ys: [usize; 4] = std::array::from_fn(|i| (y - 1 + i as isize).clamp(0, h as isize - 1) as usize);
            for s in ys {
                let slot = &mut ring[s % 4];
                if slot.0 != s {
                    slot.0 = s;
                    for (d, p) in wide[1..].iter_mut().zip(row(s)) {
                        *d = f(*p);
                    }
                    wide[0] = wide[1];
                    (wide[w + 1], wide[w + 2]) = (wide[w], wide[w]);
                    for (o, p) in slot.1.iter_mut().zip(wide.windows(4).step_by(2)) {
                        *o = (p[0] + p[3] + (p[1] + p[2]) * 3.0) * 0.125;
                    }
                }
            }
            let [a, b, c, d] = ys.map(|s| &ring[s % 4].1[..ow]);
            for x in 0..ow {
                o[x] = (a[x] + d[x] + (b[x] + c[x]) * 3.0) * 0.125;
            }
        }
    });
    out
}

/// Add `scale * small`, enlarged by two with linear filtering, to one row of the bigger picture.
fn enlarge_row(small: &Layer, y: usize, out: &mut [Vec4], mut f: impl FnMut(&mut Vec4, Vec4)) {
    let near = (y / 2).min(small.h - 1);
    let far = if y % 2 == 0 { near.saturating_sub(1) } else { (near + 1).min(small.h - 1) };
    let (a, b) = (small.row(near), small.row(far));
    let at = |x: usize| a[x] * 0.75 + b[x] * 0.25;
    let mut here = at(0);
    let mut left = here;
    for (x, o) in out.chunks_mut(2).enumerate() {
        let right = if x + 1 < small.w { at(x + 1) } else { here };
        f(&mut o[0], here * 0.75 + left * 0.25);
        if let Some(o) = o.get_mut(1) {
            f(o, here * 0.75 + right * 0.25);
        }
        (left, here) = (here, right);
    }
}

/// Sum of blurs: level `i` spreads over about `2^i` pixels of `base` and gets `weights[i]`.
fn spread(base: Layer, weights: &[f32]) -> Layer {
    let mut levels = vec![base];
    while levels.len() < weights.len() && levels.last().is_some_and(|l| l.w.max(l.h) > 2) {
        levels.push(levels.last().unwrap().smaller());
    }
    // what cannot be made smaller goes to the last level
    let last = levels.len() - 1;
    let rest: f32 = weights[last..].iter().sum();
    let mut out = levels.pop().unwrap();
    out.px.iter_mut().for_each(|p| *p *= rest);
    while let Some(mut l) = levels.pop() {
        let (w, k) = (l.w, weights[levels.len()]);
        l.px.par_chunks_mut(w).with_min_len(16).enumerate().for_each(|(y, row)| enlarge_row(&out, y, row, |o, g| *o = *o * k + g));
        out = l;
    }
    out
}

/// Weights for [`spread`]: every octave from the finest up to `sigma` (in pixels of the base layer).
pub fn octaves(from: f32, sigma: f32) -> Vec<f32> {
    let (a, b) = (from.max(0.5).log2(), sigma.max(0.5).log2());
    let mut w: Vec<f32> = (0..=b.ceil().max(0.0) as i32).map(|i| (b - i as f32 + 1.0).clamp(0.0, 1.0) * (i as f32 - a + 1.0).clamp(0.0, 1.0)).collect();
    let sum: f32 = w.iter().sum::<f32>().max(1e-6);
    w.iter_mut().for_each(|w| *w /= sum);
    w
}

/// Part of a colour that is brighter than the threshold, with a soft start.
#[derive(Clone, Copy)]
struct Bright {
    threshold: f32,
    gain: f32,
}
impl Bright {
    #[inline(always)]
    fn of(&self, c: Vec4) -> Vec4 {
        let l = c.x.max(c.y).max(c.z) * self.gain;
        let t = self.threshold;
        let over = if l >= t * 1.5 { l - t } else if l <= t * 0.5 { return Vec4::ZERO } else { (l - t * 0.5) * (l - t * 0.5) / (2.0 * t) };
        c * (over / l.max(1e-6))
    }
}
#[inline(always)]
fn clean(c: Vec4) -> Vec4 {
    c.max(Vec4::ZERO).min(Vec4::splat(CAP))
}

/// The light to add to a picture.
pub struct Glow {
    bright: Bright,
    /// how much of the bright light leaves its place
    moved: f32,
    add: Option<Layer>,
    diffusion: f32,
    soft: Option<Layer>,
}

impl Glow {
    /// `gain` = exposure. `None` when nothing glows.
    pub fn new(color: &[[f32; 4]], w: usize, h: usize, p: &PostSettings, gain: f32) -> Option<Glow> {
        let (bloom, streaks, diffusion) = (p.bloom.max(0.0), p.streaks.max(0.0), p.diffusion.max(0.0));
        if bloom + streaks + diffusion <= 0.0 || w * h == 0 {
            return None;
        }
        let bright = Bright { threshold: p.bloom_threshold.max(1e-3), gain };
        let row = |y: usize| &color[y * w..][..w];
        let half = h as f32 * 0.5;
        let mut add = None;
        if bloom + streaks > 0.0 {
            let base = shrink(w, h, row, |c| bright.of(clean(Vec4::from(c))));
            if base.px.par_iter().any(|c| c.max_element() > 0.0) {
                let lines = (streaks > 0.0).then(|| star(&base, half, streaks));
                let tint = Vec4::from((Vec3::from(p.bloom_color), 1.0)) * bloom;
                let mut l = if bloom > 0.0 { spread(base, &octaves(1.0, p.bloom_radius.clamp(0.0, 1.0) * half * 0.5)) } else { Layer { px: vec![Vec4::ZERO; base.px.len()], ..base } };
                l.px.par_iter_mut().with_min_len(4096).enumerate().for_each(|(i, c)| *c = *c * tint + lines.as_ref().map_or(Vec4::ZERO, |s| s.px[i]));
                add = Some(l);
            }
        }
        let soft = (diffusion > 0.0).then(|| {
            let mut l = spread(shrink(w, h, row, |c| clean(Vec4::from(c)).min(Vec4::splat(4.0 / gain))), &octaves(half * 0.008, half * 0.035));
            // a little more colour in the haze
            l.px.par_iter_mut().with_min_len(4096).for_each(|c| {
                let a = c.w;
                let g = Vec4::splat(c.dot(vec4(0.2126, 0.7152, 0.0722, 0.0)));
                *c = (g + (*c - g) * 1.25).max(Vec4::ZERO);
                c.w = a;
            });
            l
        });
        (add.is_some() || soft.is_some()).then_some(Glow { bright, moved: bloom.min(1.0), add, diffusion: diffusion.min(1.0), soft })
    }

    /// Change one row of linear colours; `ink` is a second colour per pixel that lies on top.
    pub fn apply(&self, y: usize, row: &mut [Vec4], ink: Option<&mut [Vec4]>, scratch: &mut Vec<Vec4>) {
        scratch.resize(row.len(), Vec4::ZERO);
        let mut ink = ink;
        if let Some(l) = &self.add {
            enlarge_row(l, y, scratch, |o, g| *o = g);
            for (c, g) in row.iter_mut().zip(&*scratch) {
                let a = c.w;
                *c = *c - self.bright.of(*c) * self.moved + *g;
                // light over a transparent background needs some opacity to be seen
                c.w = a + (1.0 - a) * (g.truncate().max_element() * self.bright.gain).min(1.0);
            }
            if let Some(ink) = &mut ink {
                ink.iter_mut().zip(&*scratch).for_each(|(c, g)| *c += *g);
            }
        }
        if let Some(l) = &self.soft {
            enlarge_row(l, y, scratch, |o, g| *o = g);
            let k = self.diffusion;
            // mostly "lighten": bright parts bleed into dark ones; and a thin veil of light
            let mix = |c: &mut Vec4, g: &Vec4| {
                let a = c.w;
                *c += (*g - *c).max(Vec4::ZERO) * (0.7 * k) + *g * (0.12 * k);
                c.w = a + (g.w - a).max(0.0) * 0.7 * k;
            };
            row.iter_mut().zip(&*scratch).for_each(|(c, g)| mix(c, g));
            if let Some(ink) = &mut ink {
                ink.iter_mut().zip(&*scratch).for_each(|(c, g)| mix(c, g));
            }
        }
    }
}

/// Light streaks through bright spots, sideways and (weaker) up and down. `half` = height in pixels of
/// the layer.
fn star(src: &Layer, half: f32, amount: f32) -> Layer {
    let (w, h) = (src.w, src.h);
    let mut out = Layer::new(w, h);
    // a short bright core and a long faint blue tail
    for (length, k, tint) in [(0.03, 0.7, vec4(1.0, 0.97, 0.93, 0.0)), (0.16, 0.5, vec4(0.65, 0.85, 1.3, 0.0))] {
        let tau = (length * half).max(1.0);
        let s = Streak { keep: (-1.0 / tau).exp(), gain: k * (1.0 - (-1.0 / tau).exp()) * tau.sqrt() * 0.5, most: tint * k };
        let tint = tint * amount;
        out.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let src = src.row(y);
            let mut t = Tail::default();
            for (o, c) in row.iter_mut().zip(src) {
                *o += s.next(&mut t, *c) * tint;
            }
            t = Tail::default();
            for (o, c) in row.iter_mut().zip(src).rev() {
                *o += s.next(&mut t, *c) * tint;
            }
        });
        let mut tails = vec![Tail::default(); w];
        let mut down = |y: usize| {
            for ((t, c), o) in tails.iter_mut().zip(src.row(y)).zip(&mut out.px[y * w..]) {
                *o += s.next(t, *c) * tint * 0.5;
            }
        };
        (0..h).for_each(&mut down);
        tails.fill(Tail::default());
        let mut up = |y: usize| {
            for ((t, c), o) in tails.iter_mut().zip(src.row(y)).zip(&mut out.px[y * w..]) {
                *o += s.next(t, *c) * tint * 0.5;
            }
        };
        (0..h).rev().for_each(&mut up);
    }
    out
}
struct Streak {
    /// what is left after one pixel
    keep: f32,
    gain: f32,
    most: Vec4,
}
#[derive(Clone, Copy, Default)]
struct Tail {
    sum: Vec4,
    /// colour of the brightest light passed, at most 1
    peak: Vec4,
}
impl Streak {
    /// A spark leaves a tail as strong as its light. A big bright area would add up to a solid bar, so
    /// the tail bends towards a limit.
    #[inline(always)]
    fn next(&self, t: &mut Tail, c: Vec4) -> Vec4 {
        t.sum = t.sum * self.keep + c;
        t.peak = (t.peak * self.keep).max(c / (1.0 + c.max_element()));
        let (x, l) = (t.sum * self.gain, t.peak * self.most * 0.6);
        x * l / (x + l + 1e-6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Light on `n` x `n` black pixels, and the sum of it after the effect.
    fn total(p: &PostSettings, n: usize, spots: &[(usize, usize)]) -> (f32, f32, Vec<Vec4>) {
        let mut color = vec![[0.0, 0.0, 0.0, 1.0f32]; n * n];
        spots.iter().for_each(|(x, y)| color[y * n + x] = [50.0, 25.0, 10.0, 1.0]);
        let g = Glow::new(&color, n, n, p, 1.0).unwrap();
        let (mut out, mut scratch) = (vec![], vec![]);
        for y in 0..n {
            let mut row: Vec<Vec4> = color[y * n..][..n].iter().map(|c| Vec4::from(*c)).collect();
            g.apply(y, &mut row, None, &mut scratch);
            out.extend(row);
        }
        (color.iter().map(|c| c[0]).sum(), out.iter().map(|c| c.x).sum(), out)
    }
    #[test]
    fn bloom_moves_light_and_adds_none() {
        for (radius, amount) in [(0.02, 1.0), (0.1, 1.0), (0.1, 0.3)] {
            let (before, after, out) = total(&PostSettings { bloom: amount, bloom_radius: radius, bloom_threshold: 0.2, ..Default::default() }, 256, &[(128, 128), (100, 140), (131, 90)]);
            assert!((after / before - 1.0).abs() < 0.02, "radius {radius}: {before} became {after}");
            // round and falling: no boxes, no holes
            let at = |x: usize, y: usize| out[y * 256 + x].x;
            let (_, _, one) = total(&PostSettings { bloom: 1.0, bloom_radius: 0.2, ..Default::default() }, 256, &[(128, 128)]);
            for r in [6usize, 12, 24] {
                let ring: Vec<f32> = (0..16).map(|i| { let a = i as f32 * std::f32::consts::TAU / 16.0; one[(128.0 + r as f32 * a.sin()).round() as usize * 256 + (128.0 + r as f32 * a.cos()).round() as usize].x }).collect();
                let (lo, hi) = ring.iter().fold((f32::INFINITY, 0f32), |m, v| (m.0.min(*v), m.1.max(*v)));
                assert!(lo > 0.0 && hi / lo < 1.7, "ring of {r}: {lo}..{hi}");
            }
            assert!(at(128, 128) < 50.0);
        }
    }
    #[test]
    fn bloom_is_steady_when_things_move() {
        let p = PostSettings { bloom: 1.0, bloom_radius: 0.1, ..Default::default() };
        // brightness beside a spark that moves by one pixel per frame
        let v: Vec<f32> = (0..8).map(|i| total(&p, 256, &[(120 + i, 128)]).2[128 * 256 + 120 + i + 10].x).collect();
        let (lo, hi) = v.iter().fold((f32::INFINITY, 0f32), |m, v| (m.0.min(*v), m.1.max(*v)));
        assert!(hi / lo < 1.35, "{v:?}");
    }
    #[test]
    fn streaks_run_along_the_axes_and_stay_bounded() {
        let p = PostSettings { streaks: 1.0, ..Default::default() };
        let (_, _, one) = total(&p, 256, &[(128, 128)]);
        let at = |x: usize, y: usize| one[y * 256 + x].x;
        assert!(at(150, 128) > 0.05 && at(150, 128) > at(170, 128) && at(128, 150) > 0.02 && at(150, 150) < 0.01);
        let area: Vec<(usize, usize)> = (0..1600).map(|i| (108 + i % 40, 108 + i / 40)).collect();
        let (_, _, big) = total(&p, 256, &area);
        assert!(big[128 * 256 + 180].x < 1.0, "{}", big[128 * 256 + 180]);
    }
}
