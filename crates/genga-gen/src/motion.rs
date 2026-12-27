//! Drawn movement: colours that stay, and whether anything moves.
//!
//! The video model washes the colours out between its keys, stands still for the first drawings, and
//! turns two keys that are nearly the same into a cross-fade. The first is repaired here, the others
//! are measured, so that a caller sees them without looking at every drawing.

use image::{RgbImage, imageops::FilterType};
use rayon::prelude::*;

/// The colours of a picture: for each channel the values below which 5, 10 .. 95 % of the pixels lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone(pub [[f32; 19]; 3]);
impl Tone {
    pub fn of(i: &RgbImage) -> Tone {
        let mut count = [[0u32; 256]; 3];
        i.pixels().for_each(|p| (0..3).for_each(|c| count[c][p[c] as usize] += 1));
        let all = (i.width() * i.height()).max(1) as f32;
        Tone(count.map(|h| {
            let (mut v, mut sum) = (0, h[0] as f32);
            std::array::from_fn(|k| {
                let want = all * (k + 1) as f32 / 20.0;
                while sum < want && v < 255 {
                    v += 1;
                    sum += h[v] as f32;
                }
                // between two whole values
                v as f32 + 0.5 - ((sum - want) / h[v].max(1) as f32).clamp(0.0, 1.0)
            })
        }))
    }
    pub fn mean(&self) -> [f32; 3] {
        self.0.map(|q| q.iter().sum::<f32>() / 19.0)
    }
    pub fn spread(&self) -> [f32; 3] {
        let m = self.mean();
        std::array::from_fn(|c| (self.0[c].iter().map(|v| (v - m[c]) * (v - m[c])).sum::<f32>() / 19.0).sqrt())
    }
    fn mix(&self, to: &Tone, t: f32) -> Tone {
        Tone(std::array::from_fn(|c| std::array::from_fn(|k| self.0[c][k] + (to.0[c][k] - self.0[c][k]) * t)))
    }
    /// A small difference is washing out, a large one is what the scene does (the camera turns to the
    /// sky): the first goes, the second stays.
    fn drift_only(&self, seen: &Tone) -> Tone {
        let far = (0..3).flat_map(|c| (0..19).map(move |k| (seen.0[c][k] - self.0[c][k]).abs())).sum::<f32>() / 57.0;
        let t = ((far - 5.0) / 9.0).clamp(0.0, 1.0);
        self.mix(seen, t * t * (3.0 - 2.0 * t))
    }
}
/// `have * gain + offset` comes nearest to `want`. The middle one of many estimates: when a part of the
/// picture changes, a head that turns or hair that lights up, the rest must not pay for it.
fn fit(have: &[f32; 19], want: &[f32; 19]) -> (f32, f32) {
    let middle = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); v.get(v.len() / 2).copied() };
    let gains = (0..19).flat_map(|i| (i + 5..19).map(move |j| (i, j))).filter(|(i, j)| have[*j] - have[*i] > 6.0).map(|(i, j)| (want[j] - want[i]) / (have[j] - have[i])).collect();
    let gain = middle(gains).unwrap_or(1.0).clamp(0.85, 1.2);
    (gain, middle((0..19).map(|k| want[k] - have[k] * gain).collect()).unwrap_or(0.0))
}
/// Bring every drawing to colours that run evenly from the first key to the last one. Without a last
/// key the movement may end in other colours, but not in slightly paler ones.
pub fn even_colors(drawings: &mut [RgbImage], first: Tone, last: Option<Tone>) {
    let Some(end) = drawings.last().map(Tone::of) else { return };
    let end = last.unwrap_or_else(|| first.drift_only(&end));
    let n = (drawings.len() - 1).max(1) as f32;
    drawings.par_iter_mut().enumerate().for_each(|(i, d)| {
        let (have, want) = (Tone::of(d), first.mix(&end, i as f32 / n));
        let table: [[u8; 256]; 3] = std::array::from_fn(|c| {
            let (gain, offset) = fit(&have.0[c], &want.0[c]);
            std::array::from_fn(|v| (v as f32 * gain + offset).round().clamp(0.0, 255.0) as u8)
        });
        for p in d.pixels_mut() {
            p.0 = std::array::from_fn(|c| table[c][p[c] as usize]);
        }
    });
}

/// What happens in a row of drawings.
#[derive(Clone, Debug)]
pub struct Facts {
    /// difference of each drawing to the one before, 0..255
    pub steps: Vec<f32>,
    /// so many drawings at the start hardly move
    pub still_start: usize,
    /// the largest step against the usual one
    pub jump: f32,
    /// from the first to the last drawing, 0..255
    pub change: f32,
}
/// Small enough to forget noise and thin lines that shimmer.
fn small(i: &RgbImage) -> RgbImage {
    let k = 208.0 / i.width().max(1) as f32;
    image::imageops::resize(i, 208, ((i.height() as f32 * k).round() as u32).max(1), FilterType::Triangle)
}
/// Mean difference of two pictures, 0..255, when both are looked at from afar.
pub fn difference(a: &RgbImage, b: &RgbImage) -> f32 {
    let (a, mut b) = (small(a), small(b));
    if a.dimensions() != b.dimensions() {
        b = image::imageops::resize(&b, a.width(), a.height(), FilterType::Triangle);
    }
    apart(&a, &b)
}
fn apart(a: &RgbImage, b: &RgbImage) -> f32 {
    a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>() as f32 / a.as_raw().len().max(1) as f32
}
pub fn facts(drawings: &[RgbImage]) -> Facts {
    let s: Vec<RgbImage> = drawings.par_iter().map(small).collect();
    let steps: Vec<f32> = s.windows(2).map(|w| apart(&w[0], &w[1])).collect();
    let mut sorted = steps.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |k: f32| sorted.get(((sorted.len().max(1) - 1) as f32 * k) as usize).copied().unwrap_or(0.0);
    // the quietest steps show how much the drawings shimmer without moving
    let noise = at(0.2).min(1.2);
    // the first drawing is made in another way than the others, so the step from it is always larger
    let still = steps.iter().skip(1).position(|d| *d > (noise * 1.5).max(noise + 0.4)).map_or(steps.len(), |i| if steps[0] > 2.5 { 0 } else { i + 1 });
    // a slow drift is a movement too, although no single step shows it
    let drift = s.iter().position(|d| apart(d, &s[0]) > (noise * 2.0).max(1.2) + 0.8).unwrap_or(s.len()).saturating_sub(1);
    Facts { still_start: still.min(drift), jump: sorted.last().copied().unwrap_or(0.0) / at(0.5).max(0.1), change: s.last().map_or(0.0, |l| apart(&s[0], l)), steps }
}

/// Larger, with the edges a little crisper: the model draws small, films are large.
pub fn enlarge(i: &RgbImage, w: u32, h: u32) -> RgbImage {
    let big = image::imageops::resize(i, w, h, FilterType::Lanczos3);
    let soft = image::imageops::fast_blur(&big, 1.2);
    let mut out = big;
    for (p, s) in out.pixels_mut().zip(soft.pixels()) {
        p.0 = std::array::from_fn(|c| (p[c] as f32 + (p[c] as f32 - s[c] as f32) * 0.35).round().clamp(0.0, 255.0) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball on a sky, so far to the right.
    fn ball(x: f32, pale: f32) -> RgbImage {
        RgbImage::from_fn(416, 232, |u, v| {
            let c = if (u as f32 - x).hypot(v as f32 - 120.0) < 40.0 { [210.0, 60.0, 40.0] } else { [120.0 + v as f32 * 0.4, 150.0, 200.0 - v as f32 * 0.5] };
            image::Rgb(c.map(|c: f32| (128.0 + (c - 128.0) * (1.0 - pale) + pale * 12.0) as u8))
        })
    }

    #[test]
    fn colors_stay() {
        // washed out in the middle, as the model does it
        let mut d: Vec<RgbImage> = (0..17).map(|i| ball(80.0 + i as f32 * 12.0, 0.15 * (i as f32 / 16.0 * 3.1416).sin())).collect();
        let (a, b) = (Tone::of(&d[0]), Tone::of(&d[16]));
        let before = Tone::of(&d[8]);
        assert!(before.spread()[0] < a.spread()[0] * 0.9, "{before:?} {a:?}");
        even_colors(&mut d, a, Some(b));
        let after = Tone::of(&d[8]);
        for c in 0..3 {
            assert!((after.mean()[c] - a.mean()[c]).abs() < 3.0 && (after.spread()[c] / a.spread()[c] - 1.0).abs() < 0.06, "{after:?} {a:?}");
        }
        // without a last key: a little paler goes, another scene stays
        let mut pale: Vec<RgbImage> = (0..9).map(|i| ball(200.0, 0.02 * i as f32)).collect();
        even_colors(&mut pale, a, None);
        assert!((Tone::of(&pale[8]).spread()[0] / a.spread()[0] - 1.0).abs() < 0.05);
        let mut dark: Vec<RgbImage> = (0..9).map(|i| { let mut d = ball(200.0, 0.0); d.pixels_mut().for_each(|p| p.0 = p.0.map(|v| (v as f32 * (1.0 - i as f32 * 0.07)) as u8)); d }).collect();
        even_colors(&mut dark, a, None);
        assert!(Tone::of(&dark[8]).mean()[1] < a.mean()[1] * 0.6);
    }

    #[test]
    fn standing_still_is_seen() {
        // 12 drawings stand, then the ball runs
        let run: Vec<RgbImage> = (0..33).map(|i| ball(80.0 + 14.0 * (i as f32 - 11.0).max(0.0), 0.0)).collect();
        let f = facts(&run);
        assert!((11..=13).contains(&f.still_start) && f.jump < 3.0 && f.change > 5.0, "{f:?}");
        // moves from the start
        assert!(facts(&run[12..]).still_start <= 1);
        // stands, and is another picture at the end
        let cut: Vec<RgbImage> = (0..17).map(|i| ball(if i < 15 { 80.0 } else { 300.0 }, 0.0)).collect();
        let f = facts(&cut);
        assert!(f.still_start == 14 && f.jump > 10.0, "{f:?}");
        assert_eq!(facts(&vec![ball(80.0, 0.0); 9]).still_start, 8);
        assert!(difference(&run[0], &run[0]) == 0.0 && difference(&run[0], &run[32]) > 5.0);
        assert!(facts(&[]).steps.is_empty());
    }

    #[test]
    fn sizes() {
        assert_eq!(enlarge(&ball(80.0, 0.0), 832, 464).dimensions(), (832, 464));
        use crate::engine::{drawings, motion_size};
        assert_eq!((motion_size(1664, 928), motion_size(1080, 1920), motion_size(1000, 1000), motion_size(832, 464)), ((832, 464), (464, 832), (624, 608), (832, 464)));
        for (w, h) in [(4000, 100), (1, 5000), (0, 0), (1920, 800), (1023, 767)] {
            let (a, b) = motion_size(w, h);
            assert!(a % 16 == 0 && b % 16 == 0 && a * b <= 832 * 464 && a * b > 300_000, "{w}x{h}: {a}x{b}");
        }
        assert_eq!((drawings(2.0).unwrap(), drawings(1.0).unwrap(), drawings(0.1).unwrap(), drawings(1.5).unwrap()), (33, 17, 5, 25));
        assert!(drawings(3.0).unwrap_err().to_string().contains("33 drawings") && drawings(f32::NAN).is_err() && drawings(0.0).is_err());
    }
}
