//! Screen effects as anime draws them. Every drawing is held for `step` frames, and the same seed
//! gives the same drawings.

use super::draw::{fill, over, remap};
use image::RgbaImage;
use genga_core::{Rng, ScreenEffect};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub struct Effect {
    pub kind: ScreenEffect,
    /// strength times fades, 0..
    pub strength: f32,
    /// sRGB
    pub color: [u8; 3],
    /// pixels from the top left
    pub center: [f32; 2],
    pub seed: u32,
    /// number of the drawing
    pub drawing: i64,
    /// 0..1 through the strip
    pub progress: f32,
}

/// `spare` is memory to work in, kept between calls.
pub fn draw(p: &mut RgbaImage, spare: &mut RgbaImage, e: &Effect) {
    let s = e.strength;
    if !(s > 0.0) || p.width() == 0 || p.height() == 0 || !e.center.iter().all(|c| c.is_finite()) {
        return;
    }
    match e.kind {
        ScreenEffect::FocusLines => focus_lines(p, e, e.color, s),
        ScreenEffect::SpeedLines => speed_lines(p, e),
        ScreenEffect::ImpactFrame => impact(p, e),
        ScreenEffect::Flash => fill(p, e.color, (s * (1.0 - e.progress).powi(2)).min(1.0)),
        ScreenEffect::Shake => shake(p, spare, e),
        ScreenEffect::ZoomBlur => zoom_blur(p, spare, e),
        ScreenEffect::OldFilm => old_film(p, spare, e),
        ScreenEffect::Glitch => glitch(p, spare, e),
        ScreenEffect::Letterbox => letterbox(p, e),
    }
}
impl Effect {
    fn rng(&self, salt: u64, drawing: i64) -> Rng {
        Rng::new((self.seed as u64) << 40 ^ salt << 32 ^ (drawing as u64 & 0xffff_ffff))
    }
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn light(p: &[u8]) -> f32 {
    (p[0] as f32 * 0.299 + p[1] as f32 * 0.587 + p[2] as f32 * 0.114) / 255.0
}

/// Height of a cinema bar: 2.39 times as wide as high remains. Upright films get narrow ones.
pub fn bar(w: f32, h: f32, strength: f32) -> f32 {
    (if w / h > 1.2 { (h - w / 2.39).max(0.0) / 2.0 } else { h * 0.08 } * strength).min(h / 2.0)
}
fn letterbox(p: &mut RgbaImage, e: &Effect) {
    let (bar, row, n) = (bar(p.width() as f32, p.height() as f32, e.strength), p.width() as usize * 4, p.height() as usize);
    for (y, r) in p.chunks_exact_mut(row).enumerate() {
        let a = (bar - y.min(n - 1 - y) as f32).clamp(0.0, 1.0);
        if a > 0.0 {
            r.chunks_exact_mut(4).for_each(|q| over(q, e.color, a));
        }
    }
}

/// Wedges that run from the edge towards the centre and leave an oval free.
fn focus_lines(p: &mut RgbaImage, e: &Effect, color: [u8; 3], strength: f32) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let [cx, cy] = e.center;
    struct Line {
        /// direction
        c: f32,
        s: f32,
        /// how fast it gets wider
        slope: f32,
        /// distance from the centre where it begins
        start: f32,
    }
    let mut r = e.rng(1, e.drawing);
    // bundles: lines crowd together here and there, as when drawn by hand
    let bundles: Vec<f32> = (0..9).map(|_| r.f32() * TAU).collect();
    let count = (110.0 + 130.0 * strength.min(2.0)) as usize;
    let lines: Vec<Line> = (0..count)
        .map(|k| {
            let even = (k as f32 + r.f32()) / count as f32 * TAU;
            let b = bundles[r.index(bundles.len())];
            let angle = if r.f32() < 0.35 { b + (r.f32() - r.f32()) * 0.16 } else { even };
            let (s, c) = angle.sin_cos();
            let bold = r.f32().powi(3);
            // the oval touches the sides of the picture
            let oval = 1.0 / ((c * 2.0 / w).powi(2) + (s * 2.0 / h).powi(2)).sqrt();
            Line { c, s, slope: 0.0025 + 0.02 * bold, start: oval * ((0.62 - 0.14 * strength.min(2.0)) + 0.5 * r.f32() * (1.0 - 0.5 * bold)) }
        })
        .collect();
    let alpha = (strength * 1.6).min(1.0);
    p.par_chunks_exact_mut(w as usize * 4).enumerate().with_min_len(8).for_each_init(Vec::new, |cover, (j, row)| {
        cover.clear();
        cover.resize(w as usize, 0f32);
        let dy = j as f32 + 0.5 - cy;
        for l in &lines {
            // along the line: x c + dy s; off it: dy c - x s. Inside where the second is less than half
            // the width. Each condition a x + b <= 0 cuts the row.
            let (mut from, mut to) = (-cx, w - cx);
            let mut cut = |a: f32, b: f32| {
                if a.abs() < 1e-6 {
                    if b > 0.0 { to = from }
                } else if a > 0.0 {
                    to = to.min(-b / a)
                } else {
                    from = from.max(-b / a)
                }
            };
            let half = (dy * l.s - l.start) * l.slope + 0.5;
            cut(-l.c, l.start - dy * l.s);
            cut(-l.s - l.c * l.slope, dy * l.c - half);
            cut(l.s - l.c * l.slope, -dy * l.c - half);
            if to <= from {
                continue;
            }
            let i0 = (from + cx).max(0.0) as usize;
            for (i, v) in cover.iter_mut().enumerate().take((to + cx + 1.0) as usize).skip(i0) {
                let x = i as f32 + 0.5 - cx;
                let half = (x * l.c + dy * l.s - l.start) * l.slope;
                let c = (half + 0.5 - (dy * l.c - x * l.s).abs()).min(1.0) * (half * 2.0).min(1.0);
                *v = v.max(c);
            }
        }
        for (d, c) in row.chunks_exact_mut(4).zip(&*cover) {
            if *c > 0.0 {
                over(d, color, c * alpha);
            }
        }
    });
}

/// Horizontal streaks with thin ends; the middle, where somebody runs, stays clearer.
fn speed_lines(p: &mut RgbaImage, e: &Effect) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let s = e.strength.min(2.0);
    let mut r = e.rng(2, e.drawing);
    struct Line {
        y: f32,
        half: f32,
        x0: f32,
        x1: f32,
        alpha: f32,
    }
    let clear = e.center[1];
    let lines: Vec<Line> = (0..(70.0 + 130.0 * s) as usize)
        .filter_map(|_| {
            let y = r.f32() * h;
            let away = ((y - clear).abs() / (h * 0.5)).min(1.0);
            let bold = r.f32().powi(4);
            let (len, x) = (w * (0.25 + 1.1 * r.f32()), w * (1.7 * r.f32() - 0.6));
            let (keep, alpha) = (r.f32() < 0.12 + away.powf(1.2) * 1.1, 0.45 + 0.55 * r.f32());
            keep.then_some(Line { y, half: h * (0.0006 + 0.009 * bold * (0.4 + 0.6 * away)), x0: x, x1: x + len, alpha: alpha * s.min(1.0) })
        })
        .collect();
    p.par_chunks_exact_mut(w as usize * 4).enumerate().with_min_len(8).for_each(|(j, row)| {
        let y = j as f32 + 0.5;
        for l in lines.iter().filter(|l| (y - l.y).abs() < l.half + 1.0) {
            let (a, b) = (l.x0.max(0.0) as usize, (l.x1.min(w).max(0.0)) as usize);
            if a >= b {
                continue;
            }
            for (i, d) in (a..b).zip(row[a * 4..].chunks_exact_mut(4)) {
                let t = (i as f32 + 0.5 - l.x0) / (l.x1 - l.x0);
                // quick swelling at the front, long tail
                let half = l.half * (t.min(1.0 - t) * 5.0).clamp(0.0, 1.0).sqrt() * (0.35 + 0.65 * t);
                let c = (half + 0.5 - (y - l.y).abs()).clamp(0.0, 1.0) * (half * 2.0).min(1.0);
                over(d, e.color, c * l.alpha);
            }
        }
    });
}

/// Two tones, outlines, lines towards the hit; light and dark change places with every drawing.
fn impact(p: &mut RgbaImage, e: &Effect) {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let lum: Vec<f32> = p.par_chunks_exact(4).map(light).collect();
    // the split goes through the middle of what is there
    let mut some: Vec<f32> = lum.iter().step_by((lum.len() / 4096).max(1)).copied().collect();
    some.sort_by(f32::total_cmp);
    let (low, mid, high) = (some[some.len() / 10], some[some.len() / 2], some[some.len() * 9 / 10]);
    let split = if high - low < 0.04 { mid - 0.5 } else { (mid * 0.5 + (low + high) * 0.25).clamp(low + 0.02, high - 0.02) };
    let inverted = e.drawing.rem_euclid(2) == 0;
    let ink = [8u8, 6, 14];
    let reach = (h / 540).max(1);
    let mix = e.strength.min(1.0);
    p.par_chunks_exact_mut(w * 4).enumerate().with_min_len(8).for_each(|(j, row)| {
        let at = |x: usize, y: usize| lum[y.min(h - 1) * w + x.min(w - 1)];
        for (i, d) in row.chunks_exact_mut(4).enumerate() {
            let (gx, gy) = (at(i + reach, j) - at(i.saturating_sub(reach), j), at(i, j + reach) - at(i, j.saturating_sub(reach)));
            let edge = smooth(0.05, 0.16, (gx * gx + gy * gy).sqrt());
            let bright = smooth(split - 0.008, split + 0.008, at(i, j));
            let mut v = if inverted { 1.0 - bright } else { bright };
            // outlines in the other tone, so that shapes stay readable
            v += (if v > 0.5 { 0.0 } else { 1.0 } - v) * edge;
            for k in 0..3 {
                let c = ink[k] as f32 + (e.color[k] as f32 - ink[k] as f32) * v;
                d[k] = (d[k] as f32 + (c - d[k] as f32) * mix + 0.5) as u8;
            }
        }
    });
    focus_lines(p, e, if inverted { e.color } else { ink }, 0.75 * mix);
}

/// The camera jumps about, a little bigger than the picture so that no edge shows.
fn shake(p: &mut RgbaImage, spare: &mut RgbaImage, e: &Effect) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let s = e.strength.min(4.0);
    let mut r = e.rng(3, e.drawing);
    // roughly the opposite side every time: that is what makes it violent
    let side = r.range(-0.9, 0.9) + e.rng(3, -1).f32() * TAU + if e.drawing % 2 == 0 { 0.0 } else { PI };
    let far = h * 0.022 * s * r.range(0.55, 1.0);
    let (dx, dy) = (side.cos() * far, side.sin() * far);
    let turn = r.range(-1.0, 1.0) * 0.007 * s;
    let zoom = 1.0 / (1.0 + 2.0 * h * 0.022 * s / w.min(h) + 0.007 * s * (w / h).max(h / w) * 1.05);
    let (sn, cs) = turn.sin_cos();
    remap(p, spare, |q, x, y| {
        let (x, y) = ((x - w / 2.0) * zoom, (y - h / 2.0) * zoom);
        q.at(w / 2.0 + x * cs - y * sn + dx, h / 2.0 + x * sn + y * cs + dy)
    });
}

/// The picture smeared towards the centre.
fn zoom_blur(p: &mut RgbaImage, spare: &mut RgbaImage, e: &Effect) {
    let [cx, cy] = e.center;
    let amount = 0.22 * e.strength.min(3.0);
    // five passes that double the number of copies: 32 in the end
    for k in 0..5u16 {
        let shrink = 1.0 - (amount * (1u16 << k) as f32 / 32.0).min(0.9);
        remap(p, spare, |q, x, y| {
            let (c, d) = (q.pixel(x, y), q.at(cx + (x - cx) * shrink, cy + (y - cy) * shrink));
            if c[3] == d[3] {
                // rounds up and down in turn, so that five passes do not get darker
                return std::array::from_fn(|i| ((c[i] as u16 + d[i] as u16 + (k & 1)) >> 1) as u8);
            }
            let (a, b) = (c[3] as u32, d[3] as u32);
            let mut o = [0, 0, 0, ((a + b) / 2) as u8];
            (0..3).for_each(|i| o[i] = ((c[i] as u32 * a + d[i] as u32 * b) / (a + b)) as u8);
            o
        });
    }
}
/// 0..1, different for every pixel
#[inline(always)]
fn hash(x: u32, y: u32, z: u32) -> f32 {
    let mut n = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ z.wrapping_mul(0xC2B2_AE3D);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Worn cinema film: weave, flicker, grain, dust, hairs, scratches, faded colours.
fn old_film(p: &mut RgbaImage, spare: &mut RgbaImage, e: &Effect) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let s = e.strength.min(1.5);
    let mut r = e.rng(4, e.drawing);
    let jump = if r.f32() < 0.06 { 0.012 } else { 0.0012 };
    let (dx, dy) = ((r.f32() - 0.5) * w * 0.0015 * s, (r.f32() - 0.5) * 2.0 * h * jump * s);
    let gain = 1.0 + (r.f32() - 0.5) * 0.17 * s;
    let warm = if e.color == [255; 3] { [255.0, 236.0, 200.0] } else { e.color.map(|c| c as f32) };
    let z = e.seed.wrapping_mul(7919) ^ e.drawing as u32;
    let grain = 26.0 * s;
    // coarse enough to survive the video encoder
    let g = 1080.0 / h.max(1.0) * 0.62;
    remap(p, spare, |q, x, y| {
        let c = q.at(x + dx, y + dy);
        let l = light(&c) * 255.0;
        let fade = 0.82 * s.min(1.0);
        let (u, v) = (x / w * 2.0 - 1.0, y / h * 2.0 - 1.0);
        let far = u * u + v * v;
        let shade = gain * (1.0 - 0.15 * s * far * far.sqrt());
        let n = (hash((x * g) as u32, (y * g) as u32, z) - 0.5) * grain;
        let mut o = [0, 0, 0, c[3]];
        for k in 0..3 {
            // blacks are never quite black
            let old = 14.0 + (l * 0.93) * warm[k] / 255.0;
            o[k] = ((c[k] as f32 + (old - c[k] as f32) * fade) * shade + n) as u8;
        }
        o
    });
    let spot = |p: &mut RgbaImage, x: f32, y: f32, radius: f32, bright: bool, a: f32| {
        let c = if bright { [246, 240, 224] } else { [22, 17, 12] };
        let (x0, x1) = ((x - radius - 1.0).max(0.0) as u32, ((x + radius + 2.0).max(0.0) as u32).min(p.width()));
        let (y0, y1) = ((y - radius - 1.0).max(0.0) as u32, ((y + radius + 2.0).max(0.0) as u32).min(p.height()));
        for j in y0..y1 {
            for i in x0..x1 {
                let d = ((i as f32 + 0.5 - x).powi(2) + (j as f32 + 0.5 - y).powi(2)).sqrt();
                over(&mut p.get_pixel_mut(i, j).0, c, (radius + 0.5 - d).clamp(0.0, 1.0) * a);
            }
        }
    };
    // dust: a few flakes, each a cluster of dots
    for _ in 0..(r.f32() * 9.0 * s) as usize {
        let (x, y, size, bright) = (r.f32() * w, r.f32() * h, h * 0.0045 * r.f32().powi(2) + h * 0.0008, r.f32() < 0.6);
        for _ in 0..4 {
            spot(p, x + r.range(-1.3, 1.3) * size, y + r.range(-1.3, 1.3) * size, size * r.range(0.4, 1.0), bright, 0.85);
        }
    }
    // a hair now and then
    if r.f32() < 0.16 * s {
        let (mut x, mut y, mut a, bend) = (r.f32() * w, r.f32() * h, r.f32() * TAU, r.range(-0.03, 0.03));
        for _ in 0..(h * r.range(0.04, 0.12)) as usize {
            spot(p, x, y, h * 0.0007, false, 0.5);
            x += a.cos();
            y += a.sin();
            a += bend + r.range(-0.03, 0.03);
        }
    }
    // scratches stay for a while and wander
    let mut slow = e.rng(5, e.drawing.div_euclid(11));
    for _ in 0..3 {
        let (x, on, bright, drift) = (slow.f32() * w, slow.f32() < 0.42 * s, slow.f32() < 0.7, slow.range(-0.0012, 0.0012) * w);
        if on {
            let x = x + drift * e.drawing.rem_euclid(11) as f32 + r.range(-0.5, 0.5);
            let (from, to) = (r.f32() * h * 0.3, h * r.range(0.6, 1.0));
            let c = if bright { [240, 234, 215] } else { [25, 20, 15] };
            for j in from as u32..(to as u32).min(p.height()) {
                let sway = x + (j as f32 / h * 5.0).sin() * w * 0.0006;
                for i in 0..2 {
                    let i = sway.floor() + i as f32;
                    let half = h * 0.0006;
                    if i >= 0.0 && i < w {
                        over(&mut p.get_pixel_mut(i as u32, j).0, c, (half + 0.5 - (i + 0.5 - sway).abs()).clamp(0.0, 1.0) * (0.3 + 0.3 * hash(j / 9, 0, z)));
                    }
                }
            }
        }
    }
}

/// A broken video signal: torn rows, colours apart, stray blocks. It comes in bursts.
fn glitch(p: &mut RgbaImage, spare: &mut RgbaImage, e: &Effect) {
    let (w, h) = (p.width() as f32, p.height() as f32);
    let s = e.strength.min(2.0);
    let mut r = e.rng(6, e.drawing);
    let burst = [0.4, 1.0, 0.6, 1.0][(e.drawing.rem_euclid(4)) as usize] * r.range(0.6, 1.0) * s;
    let mut rows = vec![0f32; h as usize];
    for _ in 0..(3.0 + 11.0 * burst) as usize {
        let (y, tall) = ((r.f32() * h) as usize, (h * (0.004 + 0.09 * r.f32().powi(3))) as usize + 1);
        let by = r.range(-1.0, 1.0) * w * 0.09 * burst;
        rows.iter_mut().skip(y).take(tall).for_each(|v| *v = by);
    }
    let split = w * 0.006 * burst * r.range(0.5, 1.2);
    // blocks copied from somewhere else, some in the wrong colour
    struct Block {
        at: [f32; 4],
        from: [f32; 2],
        swap: bool,
    }
    let blocks: Vec<Block> = (0..(7.0 * burst) as usize).map(|_| Block { at: [r.f32() * w, (r.f32() * 40.0).floor() / 40.0 * h, w * r.range(0.03, 0.22), h * r.range(0.01, 0.055)], from: [r.f32() * w, r.f32() * h], swap: r.f32() < 0.5 }).collect();
    remap(p, spare, |q, x, y| {
        let sx = x + rows[y as usize];
        let b = blocks.iter().find(|b| x >= b.at[0] && x < b.at[0] + b.at[2] && y >= b.at[1] && y < b.at[1] + b.at[3]);
        let (sx, sy) = b.map_or((sx, y), |b| (b.from[0] + x - b.at[0], b.from[1] + y - b.at[1]));
        let get = |x: f32| q.at(x.rem_euclid(w), sy.rem_euclid(h));
        let (l, m, n) = (get(sx - split), get(sx), get(sx + split));
        let mut c = [l[0], m[1], n[2], m[3].max(l[3]).max(n[3])];
        if b.is_some_and(|b| b.swap) {
            c = [c[2], c[0], c[1], c[3]];
        }
        // rows of an old screen, three pixels at 1080p
        let line = if (y * 1080.0 / h / 3.0).fract() < 0.34 { 1.0 - 0.13 * s.min(1.0) } else { 1.0 };
        [(c[0] as f32 * line) as u8, (c[1] as f32 * line) as u8, (c[2] as f32 * line) as u8, c[3]]
    });
}
