//! View transforms: from scene-linear light to display values.
//!
//! The formulas were tuned against pictures of colour charts saved by Blender 5.3 (see the test at the
//! end): a log encoding, a sigmoid, and small matrices that mix the channels so that bright saturated
//! light fades to white. Each combination of transform, look, gamma and grading is baked into a table once.

use genga_core::*;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

const GREY: f32 = 0.18;
const LUMA: Vec3 = vec3(0.2126, 0.7152, 0.0722);
/// darkest and brightest light that the film-like transforms tell apart, in stops from middle grey
const LOW: f32 = -10.0;
const HIGH: f32 = 6.5;
/// where middle grey sits in that range
const PIVOT: f32 = -LOW / (HIGH - LOW);

/// Colour changes that belong to a single pixel. They are baked into the table with the view transform,
/// so they cost nothing per picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub lift: [f32; 3],
    pub gain: [f32; 3],
}
impl Grade {
    pub const NONE: Grade = Grade { contrast: 0.0, saturation: 0.0, temperature: 0.0, tint: 0.0, lift: [0.0; 3], gain: [1.0; 3] };
    pub fn of(p: &PostSettings) -> Grade {
        Grade { contrast: p.contrast, saturation: p.saturation, temperature: p.temperature, tint: p.tint, lift: p.lift, gain: p.gain }
    }
    fn apply(&self, mut c: Vec3) -> Vec3 {
        if self.contrast != 0.0 {
            c = (c.max(Vec3::ZERO) / GREY).powf(self.contrast.clamp(-2.0, 2.0).exp2()) * GREY;
        }
        if self.saturation != 0.0 {
            let l = Vec3::splat(c.dot(LUMA));
            c = (l + (c - l) * (1.0 + self.saturation).max(0.0)).max(Vec3::ZERO);
        }
        if self.temperature != 0.0 || self.tint != 0.0 {
            let (t, m) = (self.temperature * 0.5, self.tint * 0.3);
            let w = vec3((t + m).exp2(), (-m).exp2(), (m - t * 1.4).exp2());
            c *= w / w.dot(LUMA);
        }
        let shadow = Vec3::ONE - c.clamp(Vec3::ZERO, Vec3::ONE).map(f32::sqrt);
        (c * Vec3::from(self.gain) + Vec3::from(self.lift) * shadow).max(Vec3::ZERO)
    }
}

/// The view transform without exposure. Scene-linear in, display values out, not yet clipped to 0..1.
pub fn transform(v: &ViewSettings, c: Vec3) -> Vec3 {
    let c = c.max(Vec3::ZERO);
    let d = match v.view_transform {
        ViewTransform::AgX => encode(agx(c, v.look)),
        ViewTransform::Filmic => filmic(film_look(c, v.look)),
        ViewTransform::Standard => encode(film_look(c, v.look)),
        ViewTransform::Raw => film_look(c, v.look),
    };
    if v.gamma == 1.0 { d } else { d.max(Vec3::ZERO).powf(1.0 / v.gamma.max(0.01)) }
}

/// sRGB, continued as a line below zero.
fn encode(c: Vec3) -> Vec3 {
    c.map(color::linear_to_srgb)
}
fn stops(c: Vec3) -> Vec3 {
    c.map(|v| (v.max(1e-12) / GREY).log2())
}
fn from_stops(e: Vec3) -> Vec3 {
    e.map(f32::exp2) * GREY
}
fn saturate(c: Vec3, amount: f32) -> Vec3 {
    let l = Vec3::splat(c.dot(LUMA));
    l + (c - l) * amount
}
const fn rows(r: [[f32; 3]; 3]) -> Mat3 {
    Mat3::from_cols_array(&[r[0][0], r[1][0], r[2][0], r[0][1], r[1][1], r[2][1], r[0][2], r[1][2], r[2][2]])
}

/// S-curve through (0, 0), (px, py) with the given slope, and (1, 1). Higher powers bend later and harder.
#[derive(Clone, Copy)]
struct Sigmoid {
    px: f32,
    py: f32,
    slope: f32,
    toe: f32,
    shoulder: f32,
}
impl Sigmoid {
    fn at(&self, x: f32) -> f32 {
        let below = x < self.px;
        let (w, h, p) = if below { (self.px, self.py, self.toe) } else { (1.0 - self.px, 1.0 - self.py, self.shoulder) };
        let t = ((x.clamp(0.0, 1.0) - self.px) / w).abs();
        // h * t * k / (1 + ((k^p - 1) t^p))^(1/p) reaches h at t = 1
        let k = self.slope * w / h;
        let d = h * k * t / (1.0 + (k.powf(p) - 1.0) * t.powf(p)).powf(1.0 / p);
        if below { self.py - d } else { self.py + d }
    }
}

/// AgX: channels mixed towards each other, log, sigmoid, then unmixed; hues keep about half of the shift
/// that the curve gives them.
fn agx(c: Vec3, look: Look) -> Vec3 {
    const MIX: Mat3 = rows([[0.63503, 0.31498, 0.04999], [0.08596, 0.84622, 0.06782], [0.04431, 0.15699, 0.79870]]);
    const INSET: Mat3 = rows([[0.89783, 0.04791, 0.05426], [0.07597, 0.86435, 0.05968], [0.07588, 0.00396, 0.92016]]);
    const OUTSET: Mat3 = rows([[1.80269, -0.66370, -0.13899], [-0.22745, 1.25710, -0.02965], [-0.16039, -0.23645, 1.39684]]);
    const CURVE: Sigmoid = Sigmoid { px: PIVOT, py: 0.48943, slope: 2.4, toe: 1.5, shoulder: 1.5 };
    let curve = |c: Vec3| stops(c).map(|e| CURVE.at((e - LOW) / (HIGH - LOW)).powf(2.4));

    if look == Look::Greyscale {
        return curve(Vec3::splat(c.dot(vec3(0.2379, 0.5793, 0.1828))));
    }
    let e = stops(MIX * c).clamp(Vec3::splat(LOW), Vec3::splat(20.0));
    let e = match look {
        Look::Punchy => e.map(|e| {
            let soft = |x: f32| if x > 30.0 { x } else { x.exp().ln_1p() };
            let g = -1.1307 + 1.0719 * e - 2.1157 * 0.7746 * soft((-2.3681 - e) / 0.7746);
            -8.1203 + 3.3508 * soft((g + 8.1203) / 3.3508)
        }),
        Look::None | Look::Greyscale => e,
        _ => {
            let (contrast, sat) = match look {
                Look::VeryHighContrast => (1.57, 0.9012),
                Look::HighContrast => (1.4, 0.9494),
                Look::MediumHighContrast => (1.2, 0.9968),
                Look::MediumLowContrast => (0.9, 1.0380),
                _ => (0.8, 1.0874),
            };
            saturate(e * contrast, sat)
        }
    };
    let light = INSET * from_stops(e);
    OUTSET * turn_hue(curve(light), light, 0.52966)
}
/// Turn the hue of `c` towards the hue of `to`. Largest and smallest channel stay.
fn turn_hue(c: Vec3, to: Vec3, amount: f32) -> Vec3 {
    let hue = |c: Vec3| color::rgb_to_hsv(c.to_array())[0] * 6.0;
    let (max, min) = (c.max_element(), c.min_element());
    if max - min < 1e-7 {
        return c;
    }
    let h = hue(c);
    let h = h + ((hue(to) - h + 3.0).rem_euclid(6.0) - 3.0) * amount;
    let f = |n: f32| {
        let k = (n + h).rem_euclid(6.0);
        max - (max - min) * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    vec3(f(5.0), f(3.0), f(1.0))
}

/// Very bright light spills into the other channels, so that it ends in white.
fn spill(c: Vec3) -> Vec3 {
    let below = (10.926 - stops(c).max_element()).max(0.0);
    let floor = GREY * (HIGH - 2.2409 * below - 9.589e-5 * below.powf(6.5)).exp2();
    (c + floor).clamp(Vec3::splat(GREY * LOW.exp2()), Vec3::splat(GREY * HIGH.exp2()))
}
fn filmic(c: Vec3) -> Vec3 {
    const CURVE: Sigmoid = Sigmoid { px: (PIVOT - FROM) / (TO - FROM), py: 0.50129, slope: 2.06264, toe: 2.27862, shoulder: 2.96627 };
    const FROM: f32 = 0.04527;
    const TO: f32 = 0.98751;
    stops(spill(c)).map(|e| CURVE.at(((e - LOW) / (HIGH - LOW) - FROM) / (TO - FROM)))
}
/// Looks of the transforms other than AgX: contrast around middle grey in log space.
fn film_look(c: Vec3, look: Look) -> Vec3 {
    let (slope, toe, shoulder) = match look {
        Look::None => return c,
        Look::Greyscale => return Vec3::splat(c.dot(LUMA)),
        Look::VeryHighContrast => (1.5741, 6.0452, 1.5488),
        Look::HighContrast => (1.3273, 5.639, 1.78),
        Look::MediumHighContrast => (1.1597, 5.5513, 1.382),
        Look::MediumLowContrast => (0.8884, 3.8912, 2.8437),
        Look::LowContrast => (0.7808, 4.0129, 2.226),
        // Blender has no such look here: a little deeper and more colourful
        Look::Punchy => return from_stops(saturate(stops(film_look(c * 0.85, Look::MediumHighContrast)), 1.12)),
    };
    let e = stops(spill(c)).map(|e| (e - LOW) / (HIGH - LOW));
    let e = if slope > 1.0 {
        let s = Sigmoid { px: PIVOT, py: PIVOT, slope, toe, shoulder };
        e.map(|x| s.at(x))
    } else {
        // the mirror image of a steeper curve, solved by bisection
        let s = Sigmoid { px: PIVOT, py: PIVOT, slope: 1.0 / slope, toe, shoulder };
        e.map(|y| {
            let (mut a, mut b) = (0.0, 1.0);
            for _ in 0..16 {
                let m = 0.5 * (a + b);
                if s.at(m) < y { a = m } else { b = m }
            }
            0.5 * (a + b)
        })
    };
    from_stops(e * (HIGH - LOW) + LOW)
}

// Table positions: the bits of a positive float are a piecewise linear logarithm, so
// `bits(v + EPS) - bits(EPS)` spaces the entries evenly in stops, and evenly in light close to black.
const EPS: f32 = 1.0 / 1024.0;
/// brightest value the tables know; everything above looks the same
const MAX: f32 = 512.0;
const OCTAVES: usize = 19;
/// entries per side of the cube: four per stop
const SIDE: usize = OCTAVES * 4 + 1;
const FINE: usize = 256;

fn entry(i: usize, per_octave: usize) -> f32 {
    f32::from_bits(EPS.to_bits() + i as u32 * ((1 << 23) / per_octave as u32)) - EPS
}
#[inline(always)]
fn position(c: Vec4, per_octave: usize) -> Vec4 {
    // `max` first: it turns NaN into 0
    let v = c.max(Vec4::ZERO).min(Vec4::splat(MAX - 2.0 * EPS)) + EPS;
    let b = v.to_array().map(|v| (v.to_bits() as i32 - EPS.to_bits() as i32) as f32);
    Vec4::from_array(b) * (per_octave as f32 / (1 << 23) as f32)
}

/// A baked transform.
pub enum Lut {
    /// one curve for every channel
    Curve(Vec<f32>),
    Cube(Vec<Vec4>),
}
impl Lut {
    /// The table for these settings (exposure is not in it: multiply first). Recent ones are kept.
    pub fn of(v: &ViewSettings, g: Grade) -> Arc<Lut> {
        type Key = (ViewTransform, Look, u32, Grade);
        static RECENT: Mutex<Vec<(Key, Arc<Lut>)>> = Mutex::new(vec![]);
        let key = (v.view_transform, v.look, v.gamma.to_bits(), g);
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = recent.iter().position(|(k, _)| *k == key) {
            recent[..=i].rotate_right(1);
        } else {
            recent.insert(0, (key, Arc::new(Lut::bake(v, g))));
            recent.truncate(6);
        }
        recent[0].1.clone()
    }
    fn bake(v: &ViewSettings, g: Grade) -> Lut {
        if g == Grade::NONE && v.look == Look::None && matches!(v.view_transform, ViewTransform::Standard | ViewTransform::Raw) {
            return Lut::Curve((0..=OCTAVES * FINE + 1).map(|i| transform(v, Vec3::splat(entry(i, FINE))).x).collect());
        }
        let mut t = vec![Vec4::ZERO; SIDE * SIDE * SIDE];
        t.par_chunks_mut(SIDE).enumerate().for_each(|(k, row)| {
            let (b, gr) = (entry(k / SIDE, 4), entry(k % SIDE, 4));
            for (i, o) in row.iter_mut().enumerate() {
                let c = vec3(entry(i, 4), gr, b);
                *o = transform(v, if g == Grade::NONE { c } else { g.apply(c) }).extend(1.0);
            }
        });
        Lut::Cube(t)
    }

    /// Display RGB, 0..1. The fourth channel is meaningless.
    #[inline(always)]
    pub fn get(&self, c: Vec4) -> Vec4 {
        match self {
            Lut::Curve(t) => {
                let p = position(c, FINE).to_array();
                Vec4::from_array(std::array::from_fn(|k| {
                    let i = p[k] as usize;
                    let (a, b) = (t[i], t[i + 1]);
                    a + (b - a) * (p[k] - i as f32)
                }))
                .clamp(Vec4::ZERO, Vec4::ONE)
            }
            Lut::Cube(t) => {
                // tetrahedral: walk from the lower corner to the upper one, largest fraction first
                let p = position(c, 4);
                let [r, g, b, _] = p.to_array().map(|x| x as i32 as usize);
                let [x, y, z, _] = (p - Vec4::new(r as f32, g as f32, b as f32, 0.0)).to_array();
                let at = r + SIDE * (g + SIDE * b);
                let t = &t[at..at + 1 + SIDE + SIDE * SIDE + 1];
                // which way, by the order of the fractions: a table, as nobody can predict a branch here
                const I: usize = 1;
                const J: usize = SIDE;
                const K: usize = SIDE * SIDE;
                const WAYS: [(usize, usize); 8] = [(K, J + K), (K, I + K), (J, J + K), (I, I + J), (K, J + K), (I, I + K), (J, I + J), (I, I + J)];
                let (one, two) = WAYS[(x >= y) as usize | ((y >= z) as usize) << 1 | ((x >= z) as usize) << 2];
                let (small, big) = (if x < y { x } else { y }, if x < y { y } else { x });
                let (hi, lo) = (if big > z { big } else { z }, if small < z { small } else { z });
                let mid = if big > z { if small > z { small } else { z } } else { big };
                let v = t[0] * (1.0 - hi) + t[one] * (hi - mid) + t[two] * (mid - lo) + t[I + J + K] * lo;
                v.clamp(Vec4::ZERO, Vec4::ONE)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(t: ViewTransform, look: Look) -> ViewSettings {
        ViewSettings { view_transform: t, look, ..Default::default() }
    }
    const TRANSFORMS: [ViewTransform; 4] = [ViewTransform::AgX, ViewTransform::Filmic, ViewTransform::Standard, ViewTransform::Raw];
    const LOOKS: [Look; 8] = [Look::None, Look::VeryHighContrast, Look::HighContrast, Look::MediumHighContrast, Look::MediumLowContrast, Look::LowContrast, Look::Punchy, Look::Greyscale];

    /// `view_ref.txt`: a colour chart that Blender 5.3 saved with every transform and look. Ten greys two
    /// stops apart, then six hues at two saturations and three brightnesses.
    #[test]
    fn agrees_with_blender() {
        let mut chart: Vec<Vec3> = (0..10).map(|i| Vec3::splat(GREY * (2.0 * i as f32 - 10.0).exp2())).collect();
        for i in 0..6 {
            for sat in [1.0, 0.5] {
                for stop in [-4.0f32, 0.0, 4.0] {
                    chart.push(color::hsv_to_rgb([(i as f32 + 0.25) / 6.0, sat, GREY * stop.exp2()]).into());
                }
            }
        }
        let (mut total, mut count, mut report) = (0.0, 0, String::new());
        for line in include_str!("view_ref.txt").lines() {
            let mut f = line.split('|');
            let (t, l, hex) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            let v = view(*TRANSFORMS.iter().find(|x| format!("{x:?}") == t).unwrap(), *LOOKS.iter().find(|x| format!("{x:?}") == l.replace(' ', "")).unwrap());
            let lut = Lut::of(&v, Grade::NONE);
            let (mut sum, mut worst) = (0.0, 0f32);
            for (i, c) in chart.iter().enumerate() {
                let want = Vec3::from_array(std::array::from_fn(|k| u8::from_str_radix(&hex[i * 6 + k * 2..i * 6 + k * 2 + 2], 16).unwrap() as f32));
                let d = (lut.get(c.extend(1.0)).truncate() * 255.0 - want).abs();
                sum += d.element_sum() / 3.0;
                worst = worst.max(d.max_element());
            }
            let mean = sum / chart.len() as f32;
            report += &format!("{t:9} {l:22} mean {mean:.2} worst {worst:.1}\n");
            assert!(mean < 1.0, "{report}");
            (total, count) = (total + mean, count + 1);
        }
        println!("{report}average {:.3} of 255 levels", total / count as f32);
        assert!(count == 26 && total / (count as f32) < 0.6);
    }
    #[test]
    fn middle_grey_is_where_blender_puts_it() {
        for (t, want) in [(ViewTransform::AgX, 117.6), (ViewTransform::Filmic, 127.6), (ViewTransform::Standard, 117.6), (ViewTransform::Raw, 45.9)] {
            let got = Lut::of(&view(t, Look::None), Grade::NONE).get(Vec4::splat(GREY)).x * 255.0;
            assert!((got - want).abs() < 0.5, "{t:?}: {got}");
        }
    }
    #[test]
    fn greys_stay_grey_and_rise() {
        for t in TRANSFORMS {
            for look in LOOKS {
                for gamma in [1.0, 1.8] {
                    let lut = Lut::of(&ViewSettings { gamma, ..view(t, look) }, Grade::NONE);
                    let mut last = -1.0;
                    for i in 0..4000 {
                        let c = lut.get(Vec4::splat((i as f32 * 0.006 - 13.0).exp2()));
                        assert!((c.x - c.y).abs().max((c.x - c.z).abs()) < 0.6 / 255.0, "{t:?} {look:?}: {c}");
                        assert!(c.y >= last - 1e-5, "{t:?} {look:?} falls at step {i}: {last} -> {}", c.y);
                        last = c.y;
                    }
                    assert!(last > 0.98, "{t:?} {look:?} ends at {last}");
                }
            }
        }
    }
    #[test]
    fn tables_match_the_formulas() {
        let mut r = Rng::new(3);
        for t in TRANSFORMS {
            for look in LOOKS {
                let v = view(t, look);
                let lut = Lut::of(&v, Grade::NONE);
                let (mut sum, mut worst, n) = (0.0, 0f32, 20000);
                for _ in 0..n {
                    let c = Vec3::from(color::hsv_to_rgb([r.f32(), r.f32(), GREY * r.range(-10.0, 8.0).exp2()]));
                    let d = (transform(&v, c).clamp(Vec3::ZERO, Vec3::ONE) - lut.get(c.extend(0.0)).truncate()).abs() * 255.0;
                    sum += d.element_sum() / 3.0;
                    worst = worst.max(d.max_element());
                }
                println!("{t:?} {look:?}: mean {:.3} worst {worst:.2}", sum / n as f32);
                assert!(sum / (n as f32) < 0.25 && worst < 7.0, "{t:?} {look:?} {} {worst}", sum / n as f32);
            }
        }
    }
    #[test]
    fn white_is_white() {
        for t in [ViewTransform::Standard, ViewTransform::Raw] {
            for g in [Grade::NONE, Grade { saturation: 0.3, ..Grade::NONE }] {
                let got = Lut::of(&view(t, Look::None), g).get(Vec4::splat(1.0 - 1e-6)) * 255.0;
                assert!(got.min_element() > 254.98, "{t:?}: {got}");
            }
        }
    }
    #[test]
    fn strange_numbers_are_harmless() {
        for t in TRANSFORMS {
            let lut = Lut::of(&view(t, Look::None), Grade::NONE);
            for (v, want) in [(f32::NAN, 0.0), (-3.0, 0.0), (f32::INFINITY, 1.0), (1e30, 1.0), (f32::NEG_INFINITY, 0.0)] {
                assert!((lut.get(Vec4::splat(v)).x - want).abs() < 0.002, "{t:?} {v}");
            }
        }
    }
    #[test]
    fn grading_moves_the_right_way() {
        let g = |g: Grade, c: Vec3| g.apply(c);
        let c = vec3(0.4, 0.3, 0.2);
        assert_eq!(g(Grade::NONE, c), c);
        assert!((g(Grade { saturation: -1.0, ..Grade::NONE }, c) - c.dot(LUMA)).abs().max_element() < 1e-6);
        let more = Grade { contrast: 0.5, ..Grade::NONE };
        assert!(g(more, Vec3::splat(0.05)).x < 0.05 && g(more, Vec3::splat(0.6)).x > 0.6 && (g(more, Vec3::splat(GREY)).x - GREY).abs() < 1e-5);
        let warm = g(Grade { temperature: 0.5, ..Grade::NONE }, Vec3::ONE);
        assert!(warm.x > 1.1 && warm.z < 0.9 && (warm.dot(LUMA) - 1.0).abs() < 0.02, "{warm}");
        let lift = g(Grade { lift: [0.05; 3], ..Grade::NONE }, Vec3::ZERO);
        assert_eq!(lift, Vec3::splat(0.05));
        assert_eq!(g(Grade { lift: [0.05; 3], ..Grade::NONE }, Vec3::ONE), Vec3::ONE);
    }
}
