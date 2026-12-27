//! From traced light to the finished picture: ink lines, lens effects, grading, view transform.
//!
//! Order of work in [`finish`]: lines are found and drawn ([`ink`]), the lens bends picture and lines
//! ([`lens`]), light spreads ([`glow`]), then every row goes through vignette, sharpening, the baked
//! table with grading and view transform ([`view`]) and the effects on display colours ([`finish`]).
//! Lines are mixed in after the view transform, so they stay smooth and equally wide in front of
//! very bright things.
//!
//! [`crate::Renderer::develop`] does all of this on the graphics card ([`device`]); the code here is the
//! reference for it, and works on any [`Frame`].

mod denoise;
mod device;
mod finish;
mod glow;
mod ink;
mod lens;
mod passes;
#[cfg(test)]
mod testing;
pub mod view;

use crate::Frame;
use image::RgbaImage;
use genga_core::*;
use rayon::prelude::*;
use view::{Grade, Lut};

pub use denoise::denoise;
pub(crate) use device::{Room, develop as on_device, net};
pub(crate) use ink::{color as ink_color, draw as ink};
pub use passes::{PASSES, depth_range, pass};

/// Ink lines, lens and grading effects, view transform, 8-bit sRGB. `frame` seeds grain and wobble.
/// Effects that are off cost nothing. The result has straight (not premultiplied) alpha.
pub fn finish(mut f: Frame, scene: &Scene, frame: f32) -> RgbaImage {
    let out = develop(&mut f, scene, frame);
    // giving back the memory of a big frame takes longer than all the rest: nobody waits for that
    rayon::spawn(move || drop(f));
    out
}
/// Only the ink lines, as wide as [`finish`] draws them: 0 = no line, 255 = full ink, whatever colour it has.
/// For engines without lines of their own the scene needs `LineMode::On` when it is synced and here.
/// `most`: lines per pixels; where more run side by side, inner ones are left out.
pub fn lines(f: &Frame, scene: &Scene, frame: f32, most: Option<(usize, f32)>) -> Vec<u8> {
    let mut scene = scene.clone();
    scene.line.color[3] = 1.0;
    let ink = ink::draw_some(f, &scene, frame, most);
    if ink.is_empty() { vec![0; (f.width * f.height) as usize] } else { ink.iter().map(|c| (c >> 24) as u8).collect() }
}
fn develop(f: &mut Frame, scene: &Scene, frame: f32) -> RgbaImage {
    let (w, h) = (f.width as usize, f.height as usize);
    f.color.resize(w * h, [0.0; 4]);
    let mut out = vec![0u8; w * h * 4];
    if w * h == 0 {
        return RgbaImage::from_raw(f.width, f.height, out).unwrap();
    }
    let p = &scene.post;
    let gain = scene.view.exposure.exp2();
    let mut ink = ink::draw(f, scene, frame);
    if let Some(lens) = lens::Lens::new(w, h, p.lens_distortion, p.chromatic_aberration) {
        f.color = lens.color(&f.color, w, h);
        if !ink.is_empty() {
            ink = lens.ink(&ink, w, h);
        }
    }
    let rows = Rows {
        w, h, gain, ink: &ink, color: &f.color, sharpen: p.sharpen.max(0.0),
        glow: glow::Glow::new(&f.color, w, h, p, gain),
        lut: &Lut::of(&scene.view, Grade::of(p)),
        vignette: p.vignette.max(0.0),
    };
    let fx = finish::Finish::new(p, w, h, frame);
    if rows.plain() && !fx.changes_colors() {
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, o)| rows.quick(y, o));
        if p.letterbox <= 0.0 {
            return RgbaImage::from_raw(f.width, f.height, out).unwrap();
        }
    }
    // cel shading: areas of one colour stay flat, without a dither pattern
    let flat = rows.glow.is_none() && rows.vignette == 0.0 && !fx.varies();
    out.par_chunks_mut(w * 4).enumerate().for_each_init(|| (Scratch::default(), [vec![], vec![], vec![]]), |(s, [row, above, below]), (y, o)| {
        rows.display(y, row, s);
        let around = fx.wants_neighbours().then(|| {
            rows.display(y.saturating_sub(1), above, s);
            rows.display((y + 1).min(h - 1), below, s);
            [&above[..], &below[..]]
        });
        fx.apply(y, row, around);
        let (source, up) = (rows.source(y), rows.source(y.saturating_sub(1)));
        for (x, (o, c)) in o.as_chunks_mut::<4>().0.iter_mut().zip(&*row).enumerate() {
            let d = if flat && x > 0 && y > 0 && source[x] == source[x - 1] && source[x] == up[x] { 0.5 } else { dither(x, y) };
            *o = bytes(*c, d);
        }
    });
    RgbaImage::from_raw(f.width, f.height, out).unwrap()
}

/// Colours 0..1 as bytes, rounded up from `1 - threshold`; opacity is rounded as usual.
#[inline(always)]
fn bytes(c: Vec4, threshold: f32) -> [u8; 4] {
    let v = c.max(Vec4::ZERO).min(Vec4::ONE) * 255.0 + Vec4::new(threshold, threshold, threshold, 0.5);
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        // SAFETY: every x86-64 processor has SSE2
        let v = unsafe {
            let i = _mm_cvttps_epi32(v.into());
            let i = _mm_packs_epi32(i, i);
            _mm_cvtsi128_si32(_mm_packus_epi16(i, i))
        };
        v.to_le_bytes()
    }
    #[cfg(not(target_arch = "x86_64"))]
    v.to_array().map(|v| v as u8)
}

/// Fixed pattern of thresholds (interleaved gradient noise) instead of plain rounding: soft gradients
/// show no bands. Values that 8 bits can hold exactly are not changed.
#[inline(always)]
fn dither(x: usize, y: usize) -> f32 {
    let v = 0.06711056 * x as f32 + 0.00583715 * y as f32;
    let v = 52.982918 * (v - (v as i32) as f32);
    0.03 + 0.94 * (v - (v as i32) as f32)
}

#[derive(Default)]
struct Scratch {
    ink: Vec<Vec4>,
    glow: Vec<Vec4>,
}

/// Everything up to display colours, row by row.
struct Rows<'a> {
    w: usize,
    h: usize,
    gain: f32,
    color: &'a [[f32; 4]],
    /// packed lines, or empty
    ink: &'a [u32],
    glow: Option<glow::Glow>,
    sharpen: f32,
    vignette: f32,
    lut: &'a Lut,
}
impl Rows<'_> {
    fn plain(&self) -> bool {
        self.ink.is_empty() && self.glow.is_none() && self.sharpen == 0.0 && self.vignette == 0.0
    }
    fn source(&self, y: usize) -> &[[f32; 4]] {
        &self.color[y * self.w..][..self.w]
    }

    /// Only the view transform.
    fn quick(&self, y: usize, out: &mut [u8]) {
        let (row, above) = (self.source(y), self.source(y.saturating_sub(1)));
        let (mut left, mut shown) = ([f32::NAN; 4], Vec4::ZERO);
        for (x, (o, c)) in out.as_chunks_mut::<4>().0.iter_mut().zip(row).enumerate() {
            let same = *c == left;
            if !same {
                let v = Vec4::from(*c);
                let a = opacity(v.w);
                let v = if a < 1.0 { v / a.max(1e-5) } else { v };
                shown = self.lut.get(v * self.gain).with_w(a);
                left = *c;
            }
            // flat areas (cel shading) stay flat
            *o = bytes(shown, if same && y > 0 && *c == above[x] { 0.5 } else { dither(x, y) });
        }
    }

    /// Display colours 0..1 with straight alpha.
    fn display(&self, y: usize, out: &mut Vec<Vec4>, s: &mut Scratch) {
        out.clear();
        out.extend(self.source(y).iter().map(|c| Vec4::from(*c).max(Vec4::ZERO).min(Vec4::splat(1e6))));
        if self.sharpen > 0.0 {
            self.sharpen(y, out);
        }
        let ink = if self.ink.is_empty() { &[][..] } else { &self.ink[y * self.w..][..self.w] };
        let inked = ink.iter().any(|i| *i != 0);
        if inked {
            s.ink.clear();
            s.ink.extend(ink.iter().map(|i| {
                let c = Vec4::from_array(i.to_le_bytes().map(|b| b as f32 / 255.0));
                (c * c).with_w(c.w)
            }));
        }
        if let Some(g) = &self.glow {
            g.apply(y, out, inked.then_some(&mut s.ink[..]), &mut s.glow);
        }
        let (centre, dy) = (self.w as f32 * 0.5, y as f32 + 0.5 - self.h as f32 * 0.5);
        let unit = 1.0 / (centre * centre + self.h as f32 * self.h as f32 * 0.25);
        let (mut last, mut shown) = (Vec4::NAN, Vec4::ZERO);
        for (x, c) in out.iter_mut().enumerate() {
            let mut gain = self.gain;
            if self.vignette > 0.0 {
                let dx = x as f32 + 0.5 - centre;
                let k = 1.0 + (dx * dx + dy * dy) * unit * self.vignette * 0.9;
                gain /= k * k;
            }
            let a = opacity(c.w);
            let v = if a < 1.0 { *c / a.max(1e-5) } else { *c };
            let v = v * gain;
            if v != last {
                (last, shown) = (v, self.lut.get(v));
            }
            let d = shown;
            *c = d.with_w(a);
            let k = ink.get(x).map_or(0, |i| i >> 24);
            if k != 0 {
                let k = k as f32 / 255.0;
                let i = self.lut.get(s.ink[x] * gain);
                let all = k + a * (1.0 - k);
                *c = ((i * k + d * (a * (1.0 - k))) / all).with_w(all);
            }
        }
    }

    /// Unsharp mask on brightness (as the eye sees it), without rings around strong edges.
    fn sharpen(&self, y: usize, out: &mut [Vec4]) {
        // what is brighter than white counts as white, or its neighbours would turn black
        let bright = |c: &[f32; 4]| ((c[0].max(0.0) * 0.2126 + c[1].max(0.0) * 0.7152 + c[2].max(0.0) * 0.0722) * self.gain).min(1.0).sqrt();
        let [a, b, c] = [y.saturating_sub(1), y, (y + 1).min(self.h - 1)].map(|y| self.source(y));
        let column = |x: usize| [bright(&a[x]), bright(&b[x]), bright(&c[x])];
        let (mut l, mut m) = (column(0), column(0));
        for (x, o) in out.iter_mut().enumerate() {
            let r = if x + 1 < self.w { column(x + 1) } else { m };
            let blur = (4.0 * m[1] + 2.0 * (l[1] + r[1] + m[0] + m[2]) + l[0] + l[2] + r[0] + r[2]) / 16.0;
            let (lo, hi) = [l[0], l[1], l[2], m[0], m[2], r[0], r[1], r[2]].iter().fold((m[1], m[1]), |(a, b), v| (a.min(*v), b.max(*v)));
            let room = (hi - lo) * 0.12;
            let v = (m[1] + (m[1] - blur) * 1.6 * self.sharpen).clamp(lo - room, hi + room).max(0.0);
            let k = if m[1] >= 1.0 { 1.0 } else { v / m[1].max(1e-4) };
            *o = (*o * (k * k)).with_w(o.w);
            (l, m) = (m, r);
        }
    }
}
#[inline(always)]
fn opacity(a: f32) -> f32 {
    // NaN counts as solid
    if a >= 0.0 && a < 0.9999 { a } else if a < 0.0 { 0.0 } else { 1.0 }
}


#[cfg(test)]
mod tests {
    use super::{testing::*, *};

    fn scene(post: PostSettings) -> Scene {
        let mut s = Scene { post, ..Default::default() };
        s.line.mode = LineMode::Off;
        s.view.view_transform = ViewTransform::Standard;
        s
    }
    fn time(f: &Frame, s: &Scene) -> String {
        let mut i = 0.0;
        measure(8, || f.clone(), |f| {
            i += 1.0;
            std::hint::black_box(finish(f, s, i));
        })
    }

    /// Ink at three sizes and with every setting that changes how it looks.
    #[test]
    #[ignore = "pictures: GENGA_PICTURES=folder"]
    fn ink_sheet() {
        let mut s = scene(Default::default());
        s.line.mode = LineMode::On;
        let mut all = vec![];
        for (w, h, samples) in [(1280, 720, 1), (1280, 720, 2), (3840, 2160, 2)] {
            let p = finish(shoot(&cast(0.0), &cast_camera(), w, h, samples, Some(SKY)), &s, 1.0);
            let k = w / 640;
            all.push(zoom(&p, 215 * k, 10 * k, 150 * k, 130 * k, 12 / k));
        }
        save("ink_sizes.png", &sheet(&all, 3));
        let f = shoot(&cast(0.0), &cast_camera(), 1280, 720, 2, Some(SKY));
        let l = s.line.clone();
        let looks = [
            ("thick", LineSettings { thickness: 6.0, ..l.clone() }), ("wobble", LineSettings { thickness: 3.0, wobble: 3.0, ..l.clone() }), ("surface", LineSettings { thickness: 4.0, color_from_surface: 1.0, ..l.clone() }),
            ("fade", LineSettings { thickness: 5.0, distance_fade: 3.0, ..l.clone() }), ("outer only", LineSettings { depth: false, crease: false, material: false, ..l.clone() }), ("no outer", LineSettings { silhouette: false, ..l.clone() }),
        ];
        let all: Vec<RgbaImage> = looks.into_iter().map(|(_, l)| finish(f.clone(), &Scene { line: l, ..s.clone() }, 1.0)).map(|p| image::imageops::crop_imm(&p, 0, 0, 900, 720).to_image()).collect();
        save("ink_looks.png", &sheet(&all, 3));
    }

    fn differs(a: &RgbaImage, b: &RgbaImage) -> f32 {
        a.iter().zip(b.iter()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.len() as f32
    }

    #[test]
    fn effects_at_zero_change_nothing() {
        let f = night(320, 180, Some([0.05, 0.08, 0.2]));
        let plain = finish(f.clone(), &scene(Default::default()), 1.0);
        // the settings of an effect that is off do not matter
        let off = PostSettings { bloom_threshold: 0.1, bloom_radius: 0.9, bloom_color: [1.0, 0.0, 0.0], halftone_scale: 40.0, ..Default::default() };
        assert_eq!(plain, finish(f.clone(), &scene(off), 7.0));
        // the plain picture is the view transform and nothing else
        for (c, o) in f.color.iter().zip(plain.pixels()) {
            for k in 0..3 {
                assert!((color::linear_to_srgb(c[k]).clamp(0.0, 1.0) * 255.0 - o[k] as f32).abs() < 1.1, "{c:?} became {o:?}");
            }
        }
        // a very small amount does very little: effects fade in without a jump
        for (n, p) in effects() {
            let q = PostSettings::default();
            let t = 0.02;
            let m = |a: f32, b: f32| b + (a - b) * t;
            let little = PostSettings {
                bloom: m(p.bloom, 0.0), streaks: m(p.streaks, 0.0), diffusion: m(p.diffusion, 0.0), lens_distortion: m(p.lens_distortion, 0.0), chromatic_aberration: m(p.chromatic_aberration, 0.0),
                vignette: m(p.vignette, 0.0), sharpen: m(p.sharpen, 0.0), contrast: m(p.contrast, 0.0), saturation: m(p.saturation, 0.0), temperature: m(p.temperature, 0.0), tint: m(p.tint, 0.0),
                lift: std::array::from_fn(|i| m(p.lift[i], q.lift[i])), gain: std::array::from_fn(|i| m(p.gain[i], q.gain[i])), film_grain: m(p.film_grain, 0.0), paper: m(p.paper, 0.0), halftone: m(p.halftone, 0.0), ..q
            };
            let (small, full) = (differs(&plain, &finish(f.clone(), &scene(little), 1.0)), differs(&plain, &finish(f.clone(), &scene(p), 1.0)));
            println!("{n:14} {full:6.2} of 255 levels, a fiftieth of it {small:.2}");
            assert!(full > 0.2 && small < 0.6, "{n}: {full} {small}");
        }
    }
    /// `on_device` against `finish`, for every effect, with and without lines.
    fn compare(d: Device) {
        let mut d = crate::device::open(d).unwrap();
        for (w, h) in [(640, 360), (37, 23), (1, 1)] {
            let f = if w > 100 { night(w, h, Some([0.05, 0.08, 0.2])) } else { cast_frame(w, h) };
            let mut p: genga_kernel::types::Params = unsafe { std::mem::zeroed() };
            (p.width, p.height, p.samples) = (w, h, 1);
            let color = d.upload(100, bytemuck::cast_slice(&f.color)).unwrap();
            let mut room = Room::default();
            let all = PostSettings { bloom: 0.4, vignette: 0.3, film_grain: 0.3, sharpen: 0.4, chromatic_aberration: 0.3, contrast: 0.2, ..Default::default() };
            for (n, post) in effects().into_iter().chain([("plain", PostSettings::default()), ("all", all)]) {
                for lines in [LineMode::Off, LineMode::On] {
                    let mut s = scene(post.clone());
                    s.line.mode = lines;
                    s.view.exposure = 0.3;
                    let ink = ink(&f, &s, 3.0);
                    let got = on_device(&mut *d, &mut room, &p, color, &ink, &s, 3.0).unwrap();
                    let want = finish(f.clone(), &s, 3.0);
                    let far = got.iter().zip(want.iter()).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 1).count();
                    let most = got.iter().zip(want.iter()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                    println!("{n:14} {w}x{h} {lines:?}: average {:.4}, most {most}, {far} further than 1 level", differs(&got, &want));
                    // steep places (borders of posterized areas, table corners) may round the other way
                    assert!(far * 2000 <= got.len(), "{n} {w}x{h} {lines:?}: {far} of {} values are more than 1 level off, the worst {most}", got.len());
                }
            }
        }
    }
    #[test]
    fn device_and_reference_agree() {
        compare(Device::Cpu);
    }
    #[test]
    #[ignore = "needs the graphics card"]
    fn graphics_card_and_reference_agree() {
        compare(Device::Optix);
        compare(Device::Cuda);
    }
    #[test]
    fn same_input_same_picture() {
        let f = night(320, 180, None);
        for (n, p) in effects() {
            let mut s = scene(p);
            s.line = LineSettings { mode: LineMode::On, wobble: 1.0, wobble_step: 3, ..Default::default() };
            let [a, b, c] = [4.0, 4.0, 5.0].map(|t| finish(f.clone(), &s, t));
            assert_eq!(a, b, "{n}");
            // only grain changes with every frame; wobble waits for its step
            assert_eq!(a != c, n == "grain", "{n}");
            assert_ne!(a, finish(f.clone(), &s, 6.0), "{n}: lines are redrawn");
        }
    }
    #[test]
    fn odd_sizes() {
        for (w, h) in [(0, 0), (1, 1), (2, 1), (3, 2000), (2000, 3), (37, 23)] {
            let mut f = cast_frame(w, h);
            for (_, p) in effects() {
                let mut s = scene(p);
                s.line = LineSettings { mode: LineMode::On, wobble: 2.0, ..Default::default() };
                assert_eq!(finish(f.clone(), &s, 1.0).dimensions(), (w, h));
            }
            // buffers that are too short, and numbers that are none
            f.color.iter_mut().step_by(3).for_each(|c| *c = [f32::NAN, f32::INFINITY, -1.0, f32::NAN]);
            f.depth.pop();
            for (_, p) in effects() {
                finish(f.clone(), &scene(p), 1.0);
            }
            f.color.truncate(1);
            finish(f, &scene(Default::default()), f32::NAN);
        }
        let mad = PostSettings {
            bloom: 1e9, bloom_threshold: -1.0, bloom_radius: 1e9, streaks: 1e9, chromatic_aberration: 1e9, lens_distortion: -1e9, vignette: 1e9, sharpen: 1e9, contrast: 1e9, saturation: -1e9, temperature: 1e9, tint: 1e9,
            lift: [-1e9; 3], gain: [1e9; 3], diffusion: 1e9, film_grain: 1e9, paper: 1e9, posterize: u32::MAX, halftone: 1e9, halftone_scale: 1e9, letterbox: 1e9, ..Default::default()
        };
        finish(cast_frame(64, 36), &scene(mad), 1e30);
        let none = PostSettings { bloom: f32::NAN, lens_distortion: f32::NAN, contrast: f32::NAN, halftone_scale: f32::NAN, letterbox: f32::NAN, bloom_radius: f32::NAN, film_grain: f32::NAN, ..Default::default() };
        finish(cast_frame(64, 36), &scene(none), f32::NAN);
    }
    fn cast_frame(w: u32, h: u32) -> Frame {
        if w * h == 0 { Frame::default() } else { shoot(&cast(0.0), &cast_camera(), w, h, 2, None) }
    }
    #[test]
    fn transparency_stays_right() {
        // a white disc on nothing
        let n = 100;
        let cover = |x: u32, y: u32| (30.5 - (x as f32 + 0.5 - 50.0).hypot(y as f32 + 0.5 - 50.0)).clamp(0.0, 1.0);
        let f = Frame { width: n, height: n, color: (0..n * n).map(|i| [cover(i % n, i / n); 4]).collect(), ..Default::default() };
        let plain = finish(f.clone(), &scene(Default::default()), 1.0);
        for (x, y, p) in plain.enumerate_pixels() {
            assert!((p[3] as f32 - cover(x, y) * 255.0).abs() < 0.6);
            // straight alpha: the rim is as white as the middle
            assert!(p[3] == 0 || p[0] == 255, "{p:?}");
        }
        for (name, p) in effects() {
            let o = finish(f.clone(), &scene(p.clone()), 1.0);
            let (corner, middle) = (o.get_pixel(0, 50)[3], o.get_pixel(50, 50)[3]);
            assert_eq!(middle, 255, "{name}");
            let glows = p.bloom + p.streaks + p.diffusion > 0.0;
            assert!(corner == 0 || glows, "{name}: {corner}");
            // light over nothing must be seen when the picture is laid over another one
            assert!(!glows || o.get_pixel(18, 50)[3] > 5, "{name} is lost: {:?}", o.get_pixel(18, 50));
        }
        // ink around it is solid even where nothing is behind
        let id: Vec<u32> = (0..n * n).map(|i| (cover(i % n, i / n) > 0.5) as u32).collect();
        let mut s = scene(Default::default());
        s.line = LineSettings { mode: LineMode::On, thickness: 40.0, ..Default::default() };
        let o = finish(Frame { depth: id.iter().map(|i| if *i > 0 { 3.0 } else { f32::INFINITY }).collect(), instance_id: id, ..f }, &s, 1.0);
        let rim = o.get_pixel(19, 50);
        assert!(rim[3] == 255 && rim[0] < 50, "{rim:?}");
    }
    #[test]
    fn lens_and_bars_leave_no_gaps() {
        let f = Frame { width: 160, height: 90, color: vec![[1.0; 4]; 160 * 90], ..Default::default() };
        for v in [-1.0, -0.4, 0.2, 1.0] {
            let p = PostSettings { lens_distortion: v, chromatic_aberration: v, ..Default::default() };
            assert!(finish(f.clone(), &scene(p), 1.0).pixels().all(|p| p.0 == [255; 4]), "{v}");
        }
        for (ratio, w, h) in [(2.0, 160, 80), (1.0, 90, 90), (2.39, 160, 67)] {
            let o = finish(f.clone(), &scene(PostSettings { letterbox: ratio, ..Default::default() }), 1.0);
            let sum: f32 = o.pixels().map(|p| p[0] as f32 / 255.0).sum();
            assert!((sum - w as f32 * h as f32).abs() < 160.0, "{ratio}: {sum}");
            assert!(o.pixels().all(|p| p[3] == 255) && o.get_pixel(80, 45)[0] == 255);
        }
    }
    #[test]
    #[ignore = "pictures: GENGA_PICTURES=folder"]
    fn pictures() {
        let f = shoot(&cast(0.0), &cast_camera(), 960, 540, 2, Some(SKY));
        save("plain.png", &finish(f.clone(), &scene(Default::default()), 1.0));
        let mut s = scene(Default::default());
        s.line.mode = LineMode::On;
        let f = shoot(&cast(0.0), &cast_camera(), 1920, 1080, 2, Some(SKY));
        let p = finish(f, &s, 1.0);
        save("ink.png", &p);
        save("ink_zoom2.png", &sheet(&[zoom(&p, 70, 690, 50, 50, 14), zoom(&p, 815, 20, 50, 50, 14)], 2));
        save("ink_zoom.png", &sheet(&[zoom(&p, 740, 10, 260, 250, 3), zoom(&p, 900, 370, 260, 250, 3), zoom(&p, 0, 640, 260, 250, 3), zoom(&p, 260, 660, 260, 250, 3)], 2));
    }
    /// Every effect alone, at a strength that a film would use for a strong look.
    fn effects() -> Vec<(&'static str, PostSettings)> {
        let base = PostSettings::default;
        vec![
            ("bloom", PostSettings { bloom: 0.6, bloom_threshold: 0.8, bloom_radius: 0.3, ..base() }), ("streaks", PostSettings { streaks: 0.6, bloom_threshold: 0.8, ..base() }), ("diffusion", PostSettings { diffusion: 0.6, ..base() }),
            ("barrel", PostSettings { lens_distortion: 0.3, ..base() }), ("pincushion", PostSettings { lens_distortion: -0.3, ..base() }), ("aberration", PostSettings { chromatic_aberration: 0.6, ..base() }),
            ("vignette", PostSettings { vignette: 0.6, ..base() }), ("sharpen", PostSettings { sharpen: 0.7, ..base() }), ("contrast", PostSettings { contrast: 0.35, ..base() }),
            ("saturation", PostSettings { saturation: -0.6, ..base() }), ("temperature", PostSettings { temperature: 0.4, ..base() }), ("tint", PostSettings { tint: 0.5, ..base() }),
            ("lift and gain", PostSettings { lift: [0.0, 0.01, 0.04], gain: [1.15, 1.02, 0.85], ..base() }), ("grain", PostSettings { film_grain: 0.7, ..base() }), ("paper", PostSettings { paper: 0.8, ..base() }),
            ("posterize", PostSettings { posterize: 5, ..base() }), ("halftone", PostSettings { halftone: 0.8, ..base() }), ("letterbox", PostSettings { letterbox: 2.39, ..base() }),
        ]
    }
    /// The cast at night: a glowing eye, sparks, one very bright ball.
    fn night(w: u32, h: u32, sky: Option<[f32; 3]>) -> Frame {
        let mut items = cast(0.4);
        items.last_mut().unwrap().color = [6.0, 4.5, 1.5];
        for i in &mut items[1..] {
            if i.instance == 3 {
                i.color = [0.3, 2.5, 6.0];
            }
        }
        let mut f = shoot(&items, &cast_camera(), w, h, 2, sky);
        let mut r = Rng::new(5);
        for _ in 0..40 {
            let (x, y) = (r.index(w as usize), r.index((h / 3) as usize));
            f.color[y * w as usize + x] = [40.0, 30.0, 12.0, 1.0];
        }
        f
    }
    #[test]
    #[ignore = "pictures: GENGA_PICTURES=folder"]
    fn contact_sheet() {
        let f = night(1280, 720, Some([0.05, 0.08, 0.2]));
        let mut all = vec![finish(f.clone(), &scene(Default::default()), 1.0)];
        for (_, p) in effects() {
            let mut s = scene(p);
            s.line.mode = LineMode::On;
            all.push(finish(f.clone(), &s, 1.0));
        }
        let small: Vec<RgbaImage> = all.iter().map(|p| image::imageops::resize(p, 480, 270, image::imageops::FilterType::Triangle)).collect();
        save("effects.png", &sheet(&small, 4));
        // the ones that matter pixel by pixel
        let at = |n: &str| 1 + effects().iter().position(|e| e.0 == n).unwrap();
        let near: Vec<RgbaImage> = ["bloom", "streaks", "diffusion", "aberration", "sharpen", "grain", "paper", "posterize", "halftone"].map(|n| zoom(&all[at(n)], 520, 40, 200, 180, 3)).to_vec();
        save("effects_near.png", &sheet(&near, 3));
    }

    #[test]
    #[ignore = "speed, run with --release"]
    fn speed() {
        let f = shoot(&cast(0.0), &cast_camera(), 1920, 1080, 2, Some(SKY));
        let base = PostSettings::default();
        let mut agx = scene(base.clone());
        agx.view.view_transform = ViewTransform::AgX;
        println!("standard {}\nAgX {}", time(&f, &scene(base.clone())), time(&f, &agx));
        let mut busy = f.clone();
        let mut r = Rng::new(3);
        busy.color.iter_mut().for_each(|c| (0..3).for_each(|k| c[k] *= 0.8 + 0.4 * r.f32()));
        println!("standard, no two pixels alike {}\nAgX, no two pixels alike {}", time(&busy, &scene(base.clone())), time(&busy, &agx));
        for (n, p) in [
            ("bloom", PostSettings { bloom: 0.5, ..base.clone() }), ("streaks", PostSettings { streaks: 0.5, ..base.clone() }), ("diffusion", PostSettings { diffusion: 0.5, ..base.clone() }),
            ("lens", PostSettings { lens_distortion: 0.2, ..base.clone() }), ("aberration", PostSettings { chromatic_aberration: 0.5, ..base.clone() }), ("vignette", PostSettings { vignette: 0.5, ..base.clone() }),
            ("sharpen", PostSettings { sharpen: 0.5, ..base.clone() }), ("grain", PostSettings { film_grain: 0.5, ..base.clone() }), ("paper", PostSettings { paper: 0.5, ..base.clone() }),
            ("posterize", PostSettings { posterize: 5, ..base.clone() }), ("halftone", PostSettings { halftone: 0.8, ..base.clone() }), ("letterbox", PostSettings { letterbox: 2.39, ..base.clone() }),
            ("contrast animated", PostSettings { contrast: 0.2, ..base.clone() }),
        ] {
            println!("{n:12} {}", time(&f, &scene(p)));
        }
        let mut anime = scene(PostSettings { bloom: 0.4, vignette: 0.2, film_grain: 0.1, ..base.clone() });
        for (n, (w, h)) in [("720p", (1280, 720)), ("1080p", (1920, 1080)), ("4K", (3840, 2160))] {
            let f = shoot(&cast(0.0), &cast_camera(), w, h, 2, Some(SKY));
            anime.line.mode = LineMode::On;
            println!("ink {n:6} {}", measure(12, || (), |_| { std::hint::black_box(ink::draw(&f, &anime, 1.0)); }));
            println!("lines, bloom, vignette, grain {n:6} {}", time(&f, &anime));
        }
        let mut i = 0.0;
        println!("new table {}", measure(5, || (), |_| {
            i += 1.0;
            std::hint::black_box(Lut::of(&agx.view, Grade { contrast: 0.01 * i, ..Grade::NONE }));
        }));
    }
}
