//! From traced light to the finished picture without leaving the device. The same steps as `post` in
//! genga-render, which explains them and is the reference: a test there compares both.
//!
//! One launch per step: the lens bends the picture, half-size copies of the light are blurred for bloom,
//! streaks and diffusion, and [`picture`] does everything that concerns a single pixel. Ink lines are found
//! here too ([`net`]); the processor joins them to strokes.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use crate::{ink::*, math::*, types::*};

/// A picture of any size on the device.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Layer {
    pub at: *mut V4,
    pub w: u32,
    pub h: u32,
}
impl Layer {
    pub const NONE: Layer = Layer { at: core::ptr::null_mut(), w: 0, h: 0 };
    #[inline(always)]
    unsafe fn get(&self, x: u32, y: u32) -> V4 {
        unsafe { *aligned(self.at.add((y * self.w + x) as usize)) }
    }
    /// This picture at twice its size, with linear filtering.
    #[inline(always)]
    unsafe fn twice(&self, x: u32, y: u32) -> V4 {
        unsafe {
            let near = |i: u32, n: u32| if i / 2 < n { i / 2 } else { n - 1 };
            let far = |i: u32, n: u32| if i & 1 == 0 { (i / 2).saturating_sub(1) } else if i / 2 + 1 < n { i / 2 + 1 } else { n - 1 };
            let (x0, x1, y0, y1) = (near(x, self.w), far(x, self.w), near(y, self.h), far(y, self.h));
            (self.get(x0, y0) * 0.75 + self.get(x0, y1) * 0.25) * 0.75 + (self.get(x1, y0) * 0.75 + self.get(x1, y1) * 0.25) * 0.25
        }
    }
}

/// What to do with a picture; effects that are off are zero or null.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Develop {
    /// scene-linear light, premultiplied alpha
    pub color: Layer,
    /// packed ink lines
    pub ink: *mut u32,
    /// finished: 4 bytes per pixel, straight alpha
    pub out: *mut u32,
    /// view transform and grading: a curve for all channels, or with `cube` a table of colours
    pub table: *const f32,
    pub cube: u32,
    /// no effect makes equal colours look different: cel shading keeps its flat areas, without dither
    pub flat: u32,
    /// exposure
    pub gain: f32,
    pub sharpen: f32,
    pub vignette: f32,

    // light that spreads, at half size
    pub bloom: Layer,
    pub streaks: Layer,
    pub soft: Layer,
    pub bloom_tint: V4,
    /// how much of the bright light leaves its place, and what counts as bright
    pub moved: f32,
    pub threshold: f32,
    pub diffusion: f32,

    // display colours
    pub grain: f32,
    pub paper: f32,
    /// `TILE` x `TILE` values that repeat
    pub grain_tile: *const f32,
    pub paper_tile: *const f32,
    pub grain_shift: [[u32; 2]; 5],
    pub halftone: f32,
    pub halftone_step: f32,
    /// number of levels - 1
    pub posterize: f32,
    /// columns and rows covered by cinema bars on each side
    pub bars: V2,

    pub lens: Lens,
    pub net: Net,

    // MODE_SHRINK, MODE_ENLARGE, MODE_STREAK, MODE_LENS
    pub from: Layer,
    pub to: Layer,
    pub to_ink: *mut u32,
    /// MODE_SHRINK: `LIGHT_*`
    pub light: u32,
    /// MODE_ENLARGE: weight of what is there; MODE_STREAK: strength
    pub keep: f32,
}
impl Develop {
    // null pointers and zeros
    pub const NONE: Develop = unsafe { core::mem::zeroed() };
}
pub const TILE: u32 = 512;
/// take the light as it is, only what is bright, or everything but the brightest
pub const LIGHT_ALL: u32 = 0;
pub const LIGHT_BRIGHT: u32 = 1;
pub const LIGHT_SOFT: u32 = 2;
/// Table positions: see `post::view` in genga-render.
const EPS: f32 = 1.0 / 1024.0;
const MAX: f32 = 512.0;
const OCTAVES: u32 = 19;
const SIDE: u32 = OCTAVES * 4 + 1;
const FINE: f32 = 256.0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lens {
    /// 1 / distance from the centre to a corner; 0 = no lens
    pub unit: f32,
    pub bend: f32,
    pub zoom: f32,
    pub split: f32,
}

/// Ink lines, as far as the device finds them; everything counts samples of the line buffers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Net {
    pub rules: Rules,
    /// strength of the crack to the right of a sample (low four bits) and below it (high four bits)
    pub at: *mut u8,
    /// the samples beside cracks, in any order
    pub found: *mut Found,
    pub count: *mut u32,
    /// room in `found`; `count` may get larger
    pub most: u32,
}
impl Net {
    pub const NONE: Net = Develop::NONE.net;
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Found {
    pub line: [f32; 4],
    pub index: u32,
    pub depth: f32,
    pub ids: [u32; 2],
}

#[inline(always)]
unsafe fn net(p: &Params, x: u32, y: u32) {
    unsafe {
        let f = &p.film;
        let n = &p.develop.net;
        let (w, h) = (p.width * f.guide_scale, p.height * f.guide_scale);
        let index = |x: u32, y: u32| (y * w + x) as usize;
        if p.mode == MODE_NET {
            let at = |x: u32, y: u32| {
                let (v, ids) = (*aligned(f.guide_normal.add(index(x, y))), *f.guide_ids.add(index(x, y)));
                Sample { normal: v.xyz(), depth: v.w, object: ids[0], part: ids[1] }
            };
            let a = at(x, y);
            let right = if x + 1 < w { line_between(&n.rules, if x > 0 { Some(at(x - 1, y)) } else { None }, &a, &at(x + 1, y), if x + 2 < w { Some(at(x + 2, y)) } else { None }) } else { 0 };
            let down = if y + 1 < h { line_between(&n.rules, if y > 0 { Some(at(x, y - 1)) } else { None }, &a, &at(x, y + 1), if y + 2 < h { Some(at(x, y + 2)) } else { None }) } else { 0 };
            *n.at.add(index(x, y)) = right | down << 4;
            return;
        }
        let beside = *n.at.add(index(x, y)) != 0 || (x > 0 && *n.at.add(index(x - 1, y)) & 15 != 0) || (y > 0 && *n.at.add(index(x, y - 1)) >> 4 != 0);
        if beside {
            let k = AtomicU32::from_ptr(n.count).fetch_add(1, Relaxed);
            if k < n.most {
                let (i, line) = (index(x, y), *aligned(f.guide_line.add(index(x, y))));
                *n.found.add(k as usize) = Found { line: [line.x, line.y, line.z, line.w], index: i as u32, depth: (*aligned(f.guide_normal.add(i))).w, ids: *f.guide_ids.add(i) };
            }
        }
    }
}

#[inline(always)]
pub unsafe fn pixel(p: &Params, x: u32, y: u32) {
    unsafe {
        let d = &p.develop;
        let to = &d.to;
        match p.mode {
            MODE_SHRINK => {
                let mut sum = V4::splat(0.0);
                let mut k = 0;
                while k < 16 {
                    let (i, j) = (k & 3, k >> 2);
                    let weight = |i: u32| if i == 0 || i == 3 { 0.125 } else { 0.375 };
                    let at = |c: u32, i: u32, n: u32| { let c = (2 * c + i).saturating_sub(1); if c < n { c } else { n - 1 } };
                    let c = d.from.get(at(x, i, d.from.w), at(y, j, d.from.h));
                    let clean = |c: V4| c.max(V4::splat(0.0)).min(V4::splat(200.0));
                    let c = match d.light {
                        LIGHT_BRIGHT => bright(d, clean(c)),
                        LIGHT_SOFT => clean(c).min(V4::splat(4.0 / d.gain)),
                        _ => c,
                    };
                    sum += c * (weight(i) * weight(j));
                    k += 1;
                }
                *to.at.add((y * to.w + x) as usize) = sum;
            }
            MODE_ENLARGE => {
                let o = to.at.add((y * to.w + x) as usize);
                *o = *o * d.keep + if d.from.at.is_null() { V4::splat(0.0) } else { d.from.twice(x, y) };
            }
            MODE_STREAK => {
                streak(d, x, y == 1, 0.03, 0.7, v4(1.0, 0.97, 0.93, 0.0));
                streak(d, x, y == 1, 0.16, 0.5, v4(0.65, 0.85, 1.3, 0.0));
            }
            MODE_LENS => bend(p, x, y),
            MODE_NET | MODE_FOUND => net(p, x, y),
            _ => picture(p, x, y),
        }
    }
}

/// The part of a colour that is brighter than the threshold, with a soft start.
#[inline(always)]
fn bright(d: &Develop, c: V4) -> V4 {
    let l = c.xyz().max_component() * d.gain;
    let t = d.threshold;
    let over = if l >= t * 1.5 { l - t } else if l <= t * 0.5 { 0.0 } else { sqr(l - t * 0.5) / (2.0 * t) };
    c * (over / max(l, 1e-6))
}

/// Tails of light along one row (or, half as strong, one column), first one way, then back.
#[inline(always)]
unsafe fn streak(d: &Develop, line: u32, down: bool, length: f32, k: f32, tint: V4) {
    unsafe {
        let (n, step, first) = if down { (d.from.h, d.from.w, line) } else { (d.from.w, 1, line * d.from.w) };
        let tau = max(length * d.color.h as f32 * 0.5, 1.0);
        let keep = exp(-1.0 / tau);
        let gain = k * (1.0 - keep) * sqrt(tau) * 0.5;
        let most = tint * (k * 0.6);
        let tint = tint * (d.keep * if down { 0.5 } else { 1.0 });
        let mut i = 0;
        let (mut sum, mut peak) = (V4::splat(0.0), V4::splat(0.0));
        while i < 2 * n {
            if i == n {
                (sum, peak) = (V4::splat(0.0), V4::splat(0.0));
            }
            let at = (first + step * if i < n { i } else { 2 * n - 1 - i }) as usize;
            let c = *aligned(d.from.at.add(at));
            sum = sum * keep + c;
            peak = (peak * keep).max(c / (1.0 + max(c.xyz().max_component(), c.w)));
            let (x, l) = (sum * gain, peak * most);
            *d.to.at.add(at) += x * l / (x + l + V4::splat(1e-6)) * tint;
            i += 1;
        }
    }
}

/// Where the lens takes the light of a pixel from, relative to the centre.
#[inline(always)]
fn through(l: &Lens, size: V2, x: u32, y: u32) -> V2 {
    let d = v2(x as f32 + 0.5, y as f32 + 0.5) - size * 0.5;
    let r = d.length() * l.unit;
    d * ((1.0 + l.bend * r * r) * l.zoom)
}
#[inline(always)]
unsafe fn bend(p: &Params, x: u32, y: u32) {
    unsafe {
        let d = &p.develop;
        let (w, h) = (d.from.w, d.from.h);
        let (size, last) = (v2(w as f32, h as f32), v2(w as f32 - 1.0, h as f32 - 1.0));
        let next = |i: u32, n: u32| if i + 1 < n { i + 1 } else { n - 1 };
        let at = |q: V2| {
            let q = (q + size * 0.5 - V2::splat(0.5)).max(v2(0.0, 0.0)).min(last);
            let (x, y) = (q.x as u32, q.y as u32);
            (x, y, next(x, w), next(y, h), v2(q.x - x as f32, q.y - y as f32))
        };
        let q = through(&d.lens, size, x, y);
        let to = (y * w + x) as usize;
        if !d.ink.is_null() {
            let (x0, y0, x1, y1, f) = at(q);
            let one = |x: u32, y: u32, k: f32| {
                let c = unpack(*d.ink.add((y * w + x) as usize));
                (c.xyz() * (c.w * k)).extend(c.w * k)
            };
            let s = one(x0, y0, (1.0 - f.x) * (1.0 - f.y)) + one(x1, y0, f.x * (1.0 - f.y)) + one(x0, y1, (1.0 - f.x) * f.y) + one(x1, y1, f.x * f.y);
            let c = if s.w > 0.0 { (s.xyz() * (1.0 / s.w)).extend(s.w) } else { V4::splat(0.0) };
            *d.to_ink.add(to) = pack(c, 0.5);
        }
        let shift = q.length() * abs(d.lens.split);
        *d.to.at.add(to) = if shift < 0.2 {
            // Catmull-Rom, without rings around bright things
            let (x0, y0, x1, y1, f) = at(q);
            let weight = |t: f32, i: u32| match i {
                0 => ((2.0 - t) * t - 1.0) * t * 0.5,
                1 => ((3.0 * t - 5.0) * t * t + 2.0) * 0.5,
                2 => ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5,
                _ => (t - 1.0) * t * t * 0.5,
            };
            let place = |a: u32, b: u32, n: u32, i: u32| match i { 0 => a.saturating_sub(1), 1 => a, 2 => b, _ => next(b, n) };
            let (mut sum, mut lo, mut hi) = (V4::splat(0.0), V4::splat(f32::INFINITY), V4::splat(f32::NEG_INFINITY));
            let mut k = 0;
            while k < 16 {
                let (i, j) = (k & 3, k >> 2);
                let c = d.from.get(place(x0, x1, w, i), place(y0, y1, h, j));
                sum += c * (weight(f.x, i) * weight(f.y, j));
                if (i == 1 || i == 2) && (j == 1 || j == 2) {
                    (lo, hi) = (lo.min(c), hi.max(c));
                }
                k += 1;
            }
            sum.max(lo).min(hi)
        } else {
            // a small spectrum along the line to the centre, red at one end and blue at the other
            let n = (shift as u32 * 2 + 2).clamp(3, 24);
            let (mut sum, mut all) = (V4::splat(0.0), V4::splat(0.0));
            let mut i = 0;
            while i < n {
                let t = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
                let k = v4(max(t + 0.25, 0.0), max(0.75 - abs(t), 0.0), max(0.25 - t, 0.0), 1.0);
                let (x0, y0, x1, y1, f) = at(q * (1.0 + d.lens.split * t));
                let c = |x: u32, y: u32| d.from.get(x, y);
                sum += c(x0, y0).lerp(c(x1, y0), f.x).lerp(c(x0, y1).lerp(c(x1, y1), f.x), f.y) * k;
                all += k;
                i += 1;
            }
            sum / all
        };
    }
}

#[inline(always)]
fn unpack(c: u32) -> V4 {
    v4((c & 255) as f32, (c >> 8 & 255) as f32, (c >> 16 & 255) as f32, (c >> 24) as f32)
}
/// Bytes from 0..255, colours rounded up from `1 - threshold`.
#[inline(always)]
fn pack(c: V4, threshold: f32) -> u32 {
    let b = |v: f32, t: f32| (clamp(v, 0.0, 255.0) + t) as u32;
    let b = |v: f32, t: f32| { let v = b(v, t); if v < 255 { v } else { 255 } };
    b(c.x, threshold) | b(c.y, threshold) << 8 | b(c.z, threshold) << 16 | b(c.w, 0.5) << 24
}

/// Display values, 0..1.
#[inline(always)]
unsafe fn look_up(d: &Develop, c: V3) -> V3 {
    unsafe {
        let place = |v: f32, per_octave: f32| {
            let v = clamp(v, 0.0, MAX - 2.0 * EPS) + EPS;
            (v.to_bits() as i32 - EPS.to_bits() as i32) as f32 * (per_octave / (1 << 23) as f32)
        };
        if d.cube == 0 {
            return c.map(|v| {
                let q = place(v, FINE);
                let t = d.table.add(q as usize);
                saturate(mix(*t, *t.add(1), q - floor(q)))
            });
        }
        // tetrahedral: walk from the lower corner to the upper one, largest fraction first
        let q = c.map(|v| place(v, 4.0));
        let whole = q.map(floor);
        let f = q - whole;
        let at = whole.x as u32 + SIDE * (whole.y as u32 + SIDE * whole.z as u32);
        let t = |i: u32| (*aligned(d.table.cast::<V4>().add((at + i) as usize))).xyz();
        const I: u32 = 1;
        const J: u32 = SIDE;
        const K: u32 = SIDE * SIDE;
        let (one, two, hi, mid, lo) = if f.x >= f.y {
            if f.y >= f.z { (I, I + J, f.x, f.y, f.z) } else if f.x >= f.z { (I, I + K, f.x, f.z, f.y) } else { (K, I + K, f.z, f.x, f.y) }
        } else if f.y >= f.z {
            if f.x >= f.z { (J, I + J, f.y, f.x, f.z) } else { (J, J + K, f.y, f.z, f.x) }
        } else {
            (K, J + K, f.z, f.y, f.x)
        };
        (t(0) * (1.0 - hi) + t(one) * (hi - mid) + t(two) * (mid - lo) + t(I + J + K) * lo).map(saturate)
    }
}
#[inline(always)]
fn opacity(a: f32) -> f32 {
    // NaN counts as solid
    if a >= 0.0 && a < 0.9999 { a } else if a < 0.0 { 0.0 } else { 1.0 }
}

/// Display colours 0..1 with straight alpha: sharpening, lines, light that spreads, view transform.
#[inline(never)]
unsafe fn display(p: &Params, x: u32, y: u32) -> V4 {
    unsafe {
        let d = &p.develop;
        let mut c = d.color.get(x, y).max(V4::splat(0.0)).min(V4::splat(1e6));
        if d.sharpen > 0.0 {
            c = sharpen(d, x, y, c);
        }
        let packed = if d.ink.is_null() { 0 } else { *d.ink.add((y * p.width + x) as usize) };
        let ink = unpack(packed) / 255.0;
        let (cover, mut ink) = (ink.w, ink * ink);
        if !d.bloom.at.is_null() || !d.streaks.at.is_null() {
            let mut g = V4::splat(0.0);
            if !d.bloom.at.is_null() {
                g += d.bloom.twice(x, y) * d.bloom_tint;
            }
            if !d.streaks.at.is_null() {
                g += d.streaks.twice(x, y);
            }
            let a = c.w;
            c = c - bright(d, c) * d.moved + g;
            // light over a transparent background needs some opacity to be seen
            c.w = a + (1.0 - a) * min(g.xyz().max_component() * d.gain, 1.0);
            ink += g;
        }
        if !d.soft.at.is_null() {
            let g = d.soft.twice(x, y);
            // a little more colour in the haze
            let l = V3::splat(g.xyz().luminance());
            let g = (l + (g.xyz() - l) * 1.25).max(V3::ZERO).extend(g.w);
            // mostly "lighten": bright parts bleed into dark ones; and a thin veil of light
            let k = d.diffusion;
            let mixed = |c: V4| (c.xyz() + (g.xyz() - c.xyz()).max(V3::ZERO) * (0.7 * k) + g.xyz() * (0.12 * k)).extend(c.w + max(g.w - c.w, 0.0) * 0.7 * k);
            c = mixed(c);
            ink = mixed(ink);
        }
        let mut gain = d.gain;
        if d.vignette > 0.0 {
            let half = v2(p.width as f32, p.height as f32) * 0.5;
            let q = v2(x as f32 + 0.5, y as f32 + 0.5) - half;
            gain /= sqr(1.0 + q.dot(q) / half.dot(half) * d.vignette * 0.9);
        }
        let a = opacity(c.w);
        let v = if a < 1.0 { c.xyz() * (1.0 / max(a, 1e-5)) } else { c.xyz() };
        let shown = look_up(d, v * gain);
        if packed >> 24 == 0 {
            return shown.extend(a);
        }
        let all = cover + a * (1.0 - cover);
        ((look_up(d, ink.xyz() * gain) * cover + shown * (a * (1.0 - cover))) * (1.0 / all)).extend(all)
    }
}

/// Unsharp mask on brightness (as the eye sees it), without rings around strong edges.
#[inline(always)]
unsafe fn sharpen(d: &Develop, x: u32, y: u32, c: V4) -> V4 {
    unsafe {
        let near = |i: u32, k: u32, n: u32| { let i = (i + k).saturating_sub(1); if i < n { i } else { n - 1 } };
        let (mut blur, mut here, mut lo, mut hi) = (0.0, 0.0, f32::INFINITY, 0.0);
        let mut k = 0;
        while k < 9 {
            let (i, j) = (k % 3, k / 3);
            let c = d.color.get(near(x, i, d.color.w), near(y, j, d.color.h));
            // what is brighter than white counts as white, or its neighbours would turn black
            let b = sqrt(min(c.max(V4::splat(0.0)).xyz().luminance() * d.gain, 1.0));
            blur += b * (if i == 1 { 0.5 } else { 0.25 }) * (if j == 1 { 0.5 } else { 0.25 });
            (lo, hi) = (min(lo, b), max(hi, b));
            if k == 4 {
                here = b;
            }
            k += 1;
        }
        let room = (hi - lo) * 0.12;
        let v = max(clamp(here + (here - blur) * 1.6 * d.sharpen, lo - room, hi + room), 0.0);
        let k = if here >= 1.0 { 1.0 } else { v / max(here, 1e-4) };
        (c.xyz() * (k * k)).extend(c.w)
    }
}

#[inline(always)]
fn luma(c: V4) -> f32 {
    saturate(c.xyz().luminance())
}
/// Grain and paper.
#[inline(always)]
unsafe fn texture(d: &Develop, x: u32, y: u32, mut c: V4) -> V4 {
    unsafe {
        let tile = |t: *const f32, x: u32, y: u32| *t.add(((y & (TILE - 1)) * TILE + (x & (TILE - 1))) as usize);
        if d.grain > 0.0 {
            let read = |s: [u32; 2]| tile(d.grain_tile, x + s[0], y + s[1]);
            let l = luma(c);
            let k = d.grain * 0.075 * min(0.3 + 3.2 * l * (1.0 - l), 1.0) * (1.0 - l * l * l);
            let s = &d.grain_shift;
            let all = (read(s[0]) + read(s[1])) * 0.6;
            c += v4(all + read(s[2]) * 0.35, all + read(s[3]) * 0.35, all + read(s[4]) * 0.45, 0.0) * k;
        }
        if d.paper > 0.0 {
            let k = 1.0 + tile(d.paper_tile, x, y) * d.paper * (0.075 - 0.045 * luma(c));
            c = (c.xyz() * (k * (1.0 - d.paper * 0.03)) + v3(0.018, 0.012, 0.0) * d.paper).extend(c.w);
        }
        c
    }
}

unsafe fn picture(p: &Params, x: u32, y: u32) {
    unsafe {
        let d = &p.develop;
        let (w, h) = (p.width, p.height);
        let mut c = texture(d, x, y, display(p, x, y));
        if d.posterize > 0.0 {
            // few levels per channel, with smooth borders where the picture is smooth
            let (x0, x1) = (x.saturating_sub(1), if x + 1 < w { x + 1 } else { x });
            let (y0, y1) = (y.saturating_sub(1), if y + 1 < h { y + 1 } else { y });
            let (left, right) = (texture(d, x0, y, display(p, x0, y)), texture(d, x1, y, display(p, x1, y)));
            let (above, below) = (display(p, x, y0), display(p, x, y1));
            let one = |c: f32, l: f32, r: f32, a: f32, b: f32| {
                let width = max(max(min(abs(c - l), abs(r - c)), min(abs(c - a), abs(b - c))) * d.posterize, 1e-3);
                let t = saturate(c) * d.posterize;
                let k = floor(t);
                (k + saturate((t - k - 0.5) / width + 0.5)) / d.posterize
            };
            c = v4(one(c.x, left.x, right.x, above.x, below.x), one(c.y, left.y, right.y, above.y, below.y), one(c.z, left.z, right.z, above.z, below.z), c.w);
        }
        if d.halftone > 0.0 {
            let shade = 1.0 - smoothstep(0.06, 0.62, luma(c));
            if shade > 0.0 {
                const TAU: f32 = core::f32::consts::TAU;
                let step = d.halftone_step;
                let (u, v) = (fract((x as f32 + y as f32) * step) * TAU, fract((x as f32 - y as f32) * step) * TAU);
                // hills with round tops: a dot is what sticks out above the water level
                let hill = 0.5 + 0.25 * (cos(u) + cos(v));
                let slope = 0.25 * TAU * core::f32::consts::SQRT_2 * step * sqrt(sqr(sin(u)) + sqr(sin(v)));
                let dot = saturate((hill - (1.0 - shade * 0.86)) / max(slope, 0.01) + 0.5);
                c = (c.xyz() * (1.0 - 0.62 * dot * d.halftone)).extend(c.w);
            }
        }
        if d.bars.x > 0.0 || d.bars.y > 0.0 {
            let cover = |i: u32, n: u32, bar: f32| saturate(max(bar - i as f32, i as f32 + 1.0 - (n as f32 - bar)));
            let k = max(cover(y, h, d.bars.y), cover(x, w, d.bars.x));
            let a = k + c.w * (1.0 - k);
            c = (c.xyz() * (c.w * (1.0 - k) / max(a, 1e-6))).extend(a);
        }
        // areas of one colour stay flat; soft gradients get a fixed pattern of thresholds against bands
        let even = d.flat != 0 && x > 0 && y > 0 && {
            let me = d.color.get(x, y);
            me == d.color.get(x - 1, y) && me == d.color.get(x, y - 1)
        };
        let t = 0.06711056 * x as f32 + 0.00583715 * y as f32;
        let t = if even { 0.5 } else { 0.03 + 0.94 * fract(52.982918 * fract(t)) };
        *d.out.add((y * w + x) as usize) = pack(c * 255.0, t);
    }
}
