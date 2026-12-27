//! What there is to hear in a sound: beats to cut on, silence, speech, loudness frame by frame.

use crate::{Audio, dsp::Biquad, loudness, true_peak};
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub seconds: f32,
    /// LUFS; `None` = silent
    pub loudness: Option<f32>,
    /// 1 = full scale, measured between the samples
    pub peak: f32,
    /// beats per minute; `None` when there is no steady beat
    pub tempo: Option<f32>,
    /// seconds
    pub beats: Vec<f32>,
    /// the first beat of every bar of four; a guess
    pub bars: Vec<f32>,
    /// sudden starts of a sound: seconds, strength 0..1
    pub hits: Vec<(f32, f32)>,
    pub silence: Vec<(f32, f32)>,
    pub speech: Vec<(f32, f32)>,
}

/// Analysis steps per second.
const FPS: f32 = 100.0;
/// A hit is seen this early, as the window reaches it before its middle does.
const EARLY: f32 = 0.0095;

struct Step {
    /// power of about 26 bands, 3 per octave
    bands: Vec<f32>,
    /// how periodic, 0..1, and the pitch in Hz
    voice: (f32, f32),
    /// part of the power between 200 and 4000 Hz
    middle: f32,
    /// dB
    level: f32,
}

pub fn analyze(a: &Audio) -> Analysis {
    let mut out = Analysis { seconds: a.seconds(), loudness: loudness(a), peak: true_peak(a), ..Default::default() };
    if out.loudness.is_none() {
        out.silence = if out.seconds > 0.0 { vec![(0.0, out.seconds)] } else { vec![] };
        return out;
    }
    let steps = steps(a);
    let loud = percentile(steps.iter().map(|s| s.level).collect(), 0.95);
    // a recording's own noise counts as silence too, when it is far below the rest
    let floor = percentile(steps.iter().map(|s| s.level).collect(), 0.03);
    let quiet = (loud - 45.0).max(-65.0).max((floor + 6.0).min(loud - 28.0));
    let end = out.seconds;
    let time = |i: usize| (i as f32 / FPS).min(end);
    out.silence = runs(&steps.iter().map(|s| s.level < quiet).collect::<Vec<_>>(), 0, 30).into_iter().map(|(a, b)| (time(a), if b == steps.len() { end } else { time(b) })).collect();
    out.speech = speech(&steps, quiet.max(loud - 35.0)).into_iter().map(|(a, b)| (time(a), time(b))).collect();

    let flux = flux(&steps);
    out.hits = hits(&flux).into_iter().map(|(t, s)| ((t / FPS + EARLY).min(end), s)).collect();
    let talk = out.speech.iter().map(|(a, b)| b - a).sum::<f32>() > 0.6 * end;
    if let Some((tempo, beats)) = beats(&flux, if talk { 0.35 } else { 0.08 }) {
        let first = bar(&steps, &beats);
        out.beats = beats.iter().map(|b| b / FPS + EARLY).filter(|t| *t < end).collect();
        out.bars = out.beats.iter().skip(first).step_by(4).copied().collect();
        out.tempo = Some(tempo);
        // a few bars of a tune often look like a voice
        out.speech.retain(|(a, b)| b - a > 4.0);
    }
    out
}

fn steps(a: &Audio) -> Vec<Step> {
    let rate = a.rate.max(1) as f32;
    let n = ((rate * 0.04) as usize).next_power_of_two().max(256);
    let hop = rate / FPS;
    let count = (a.left.len() as f32 / hop).ceil() as usize;
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / n as f32).cos()).collect();
    let fft = FftPlanner::new().plan_fft_forward(n);
    // the correlation of the window itself: makes long periods as strong as short ones
    let own = {
        let mut w: Vec<Complex32> = window.iter().map(|v| Complex32::new(*v, 0.0)).chain(std::iter::repeat_n(Complex32::ZERO, n)).collect();
        let f2 = FftPlanner::new().plan_fft_forward(2 * n);
        f2.process(&mut w);
        w.iter_mut().for_each(|c| *c = Complex32::new(c.norm_sqr(), 0.0));
        f2.process(&mut w);
        w.iter().take(n).map(|c| c.re / w[0].re).collect::<Vec<f32>>()
    };
    let hz = rate / n as f32;
    let edges: Vec<usize> = (0..=27).map(|k| 40.0 * 2f32.powf(k as f32 / 3.0)).map_while(|f| (f < rate * 0.5).then_some((f / hz).round() as usize)).collect();
    let bin = |f: f32| ((f / hz) as usize).min(n / 2);
    let (min, max) = ((rate / 400.0) as usize, ((rate / 75.0) as usize).min(n / 2 - 1));
    (0..count)
        .into_par_iter()
        .with_min_len(32)
        .map_init(
            || (vec![Complex32::ZERO; n], vec![Complex32::ZERO; fft.get_inplace_scratch_len()]),
            |(buf, scratch), i| {
                let start = (i as f32 as f64 * hop as f64) as isize - n as isize / 2;
                for (j, (c, w)) in buf.iter_mut().zip(&window).enumerate() {
                    let k = start + j as isize;
                    let v = if k >= 0 && (k as usize) < a.left.len() { 0.5 * (a.left[k as usize] + a.right[k as usize]) } else { 0.0 };
                    *c = Complex32::new(v * w, 0.0);
                }
                fft.process_with_scratch(buf, scratch);
                let scale = 8.0 / 3.0 / (n * n) as f32;
                buf.iter_mut().for_each(|c| *c = Complex32::new(c.norm_sqr() * scale, 0.0));
                let sum = |a: usize, b: usize| buf[a..b.max(a + 1)].iter().map(|c| c.re).sum::<f32>();
                let bands = edges.windows(2).map(|e| sum(e[0], e[1]) + 1e-12).collect();
                let all = 2.0 * sum(1, n / 2) + 1e-12;
                let middle = 2.0 * sum(bin(200.0), bin(4000.0)) / all;
                // the correlation is the transform of the power; without the hum and hiss around a voice
                let (lo, hi) = (bin(60.0), bin(2500.0));
                buf.iter_mut().enumerate().for_each(|(k, c)| {
                    let k = k.min(n - k);
                    if k < lo || k > hi {
                        *c = Complex32::ZERO;
                    }
                });
                fft.process_with_scratch(buf, scratch);
                let r0 = buf[0].re.max(1e-20);
                let r = |k: usize| buf[k].re / r0 / own[k].max(0.05);
                let best = (min..=max).map(|k| (k, r(k))).fold((0, 0.0f32), |b, k| if k.1 > b.1 { k } else { b });
                // the shortest period that is nearly as good: no octave errors
                let k = (min..best.0).find(|k| r(*k) > 0.9 * best.1 && r(*k) >= r(k - 1) && r(*k) >= r(k + 1)).unwrap_or(best.0);
                Step { bands, voice: (best.1.clamp(0.0, 1.0), if k > 0 { rate / k as f32 } else { 0.0 }), middle, level: 10.0 * all.log10() }
            },
        )
        .collect()
}

fn percentile(mut v: Vec<f32>, p: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(((v.len().max(1) - 1) as f32 * p) as usize).copied().unwrap_or(0.0)
}
/// Stretches of `true`; holes up to `gap` are closed, stretches below `min` dropped.
fn runs(v: &[bool], gap: usize, min: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    for (i, _) in v.iter().enumerate().filter(|(_, v)| **v) {
        match out.last_mut() {
            Some(l) if i - l.1 <= gap => l.1 = i + 1,
            _ => out.push((i, i + 1)),
        }
    }
    out.retain(|(a, b)| b - a >= min);
    out
}

/// How much louder the bands get from step to step, above the usual bustle.
fn flux(s: &[Step]) -> Vec<f32> {
    let nb = s[0].bands.len();
    // what lies 70 dB below the loudest does not count
    let floor = s.iter().flat_map(|s| &s.bands).fold(0.0f32, |a, b| a.max(*b)) * 1e-7;
    let db: Vec<Vec<f32>> = s.par_iter().map(|s| s.bands.iter().map(|b| 10.0 * (b + floor).log10()).collect()).collect();
    let quiet = vec![10.0 * floor.log10(); nb];
    let raw: Vec<f32> = (0..s.len())
        .map(|i| {
            let old = if i >= 2 { &db[i - 2] } else { &quiet };
            db[i].iter().zip(old).map(|(a, b)| (a - b).max(0.0)).sum::<f32>() / nb as f32
        })
        .collect();
    let mut sums = vec![0f64; raw.len() + 1];
    raw.iter().enumerate().for_each(|(i, x)| sums[i + 1] = sums[i] + *x as f64);
    let near = |i: usize| (i.saturating_sub(40), (i + 41).min(raw.len()));
    raw.iter().enumerate().map(|(i, x)| (x - ((sums[near(i).1] - sums[near(i).0]) / (near(i).1 - near(i).0) as f64) as f32).max(0.0)).collect()
}
/// Position of the top of a peak between steps.
fn top(v: &[f32], i: usize) -> f32 {
    if i == 0 || i + 1 >= v.len() {
        return i as f32;
    }
    let (a, b, c) = (v[i - 1], v[i], v[i + 1]);
    let d = a - 2.0 * b + c;
    i as f32 + if d < -1e-9 { (0.5 * (a - c) / d).clamp(-0.5, 0.5) } else { 0.0 }
}
fn hits(f: &[f32]) -> Vec<(f32, f32)> {
    let strong = percentile(f.iter().copied().filter(|v| *v > 0.5).collect(), 0.98).max(3.0);
    let mut out: Vec<(f32, f32)> = vec![];
    for i in 0..f.len() {
        let near = &f[i.saturating_sub(4)..(i + 5).min(f.len())];
        if f[i] > (strong * 0.15).max(1.5) && near.iter().all(|v| *v <= f[i]) && out.last().is_none_or(|o| i as f32 - o.0 > 5.0) {
            out.push((top(f, i), (f[i] / strong).min(1.0)));
        }
    }
    out
}

/// Beats per minute and the beats in steps. After D. Ellis, "Beat Tracking by Dynamic Programming".
fn beats(flux: &[f32], least: f32) -> Option<(f32, Vec<f32>)> {
    let n = flux.len();
    let mean = flux.iter().sum::<f32>() / n as f32;
    if n < 300 || mean <= 0.0 {
        return None;
    }
    // very strong hits should not decide alone
    let cap = 6.0 * (flux.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
    let f: Vec<f32> = flux.iter().map(|v| v.min(cap)).collect();
    // a little wider, so that hits which are 10 ms off still count
    let soft: Vec<f32> = (0..n).map(|i| (-3i32..=3).filter_map(|k| Some(f.get(usize::try_from(i as i32 + k).ok()?)? * (-0.5 * (k as f32 / 1.4).powi(2)).exp())).sum()).collect();
    let m = soft.iter().sum::<f32>() / n as f32;
    let z: Vec<f32> = soft.iter().map(|v| v - m).collect();
    let lags = (n / 2).min(2000);
    let corr: Vec<f32> = (0..lags).into_par_iter().map(|l| z[l..].iter().zip(&z).map(|(a, b)| a * b).sum::<f32>() / (n - l) as f32).collect();
    let c = |l: f32| {
        let i = l as usize;
        if i + 1 >= lags { 0.0 } else { (corr[i] + (corr[i + 1] - corr[i]) * l.fract()) / corr[0] }
    };
    // beats, twos, threes and bars all repeat
    let comb = |p: f32, k: usize| (1..=k).map(|j| c(p * j as f32)).sum::<f32>() / k as f32;
    let score = |bpm: f32| comb(60.0 * FPS / bpm, 4) * (-0.5 * ((bpm / 115.0).log2() / 0.7).powi(2)).exp();
    let best = (0..=640).map(|i| 50.0 + i as f32 * 0.25).max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    let p0 = 60.0 * FPS / best;
    let far = ((lags as f32 / p0) as usize).clamp(1, 16);
    let period = (-60..=60).map(|i| p0 * (1.0 + i as f32 * 0.0004)).max_by(|a, b| comb(*a, far).total_cmp(&comb(*b, far)))?;
    let steady = comb(period, 4);
    if steady < least {
        return None;
    }

    // the best chain of beats: on strong places, evenly spaced
    let sd = (z.iter().map(|v| v * v).sum::<f32>() / n as f32).sqrt();
    let tight = 100.0;
    let mut total = vec![0f32; n];
    let mut from = vec![usize::MAX; n];
    let (near, wide) = ((period * 0.5).round() as usize, (period * 2.0).round() as usize);
    let cost: Vec<f32> = (0..=wide).map(|d| tight * (d.max(1) as f32 / period).ln().powi(2)).collect();
    for i in 0..n {
        let mut b = (0.0, usize::MAX);
        for d in near.max(1)..=wide.min(i) {
            let v = total[i - d] - cost[d];
            if v > b.0 {
                b = (v, i - d);
            }
        }
        total[i] = soft[i] / sd + b.0;
        from[i] = b.1;
    }
    let mut i = (n - (period as usize).min(n)..n).max_by(|a, b| total[*a].total_cmp(&total[*b]))?;
    let mut b = vec![];
    while i != usize::MAX {
        b.push(i);
        i = from[i];
    }
    b.reverse();
    // beats over silence before the music starts and after it ends
    let strength = |i: &usize| soft[i.saturating_sub(2)..(i + 3).min(n)].iter().fold(0.0f32, |a, b| a.max(*b));
    let usual = percentile(b.iter().map(strength).collect(), 0.5);
    if usual < 1.2 * m {
        return None;
    }
    let first = b.iter().position(|i| strength(i) > 0.3 * usual)?;
    let last = b.iter().rposition(|i| strength(i) > 0.3 * usual)?;
    let b = &b[first..=last];
    if b.len() < 5 {
        return None;
    }
    let mut t: Vec<f32> = b.iter().map(|i| top(&soft, *i)).collect();
    // played by a machine: a straight line is more exact than each beat by itself
    let (slope, start) = line(&t);
    let off = percentile(t.iter().enumerate().map(|(i, t)| (start + slope * i as f32 - t).abs()).collect(), 0.9);
    let mut tempo = 60.0 * FPS / slope;
    if off < 2.5 {
        t.iter_mut().enumerate().for_each(|(i, t)| *t = (start + slope * i as f32).max(0.0));
    } else {
        tempo = 60.0 * FPS / percentile(t.windows(9.min(t.len())).map(|w| (w[w.len() - 1] - w[0]) / (w.len() - 1) as f32).collect(), 0.5);
    }
    Some((tempo, t))
}
fn line(t: &[f32]) -> (f32, f32) {
    let n = t.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = t.iter().map(|v| *v as f64).sum::<f64>() / n;
    let (mut a, mut b) = (0.0, 0.0);
    for (i, v) in t.iter().enumerate() {
        a += (i as f64 - mx) * (*v as f64 - my);
        b += (i as f64 - mx).powi(2);
    }
    let k = a / b;
    (k as f32, (my - k * mx) as f32)
}
/// Which of the first four beats starts a bar: there the bass drum plays and the harmony changes.
fn bar(s: &[Step], beats: &[f32]) -> usize {
    let colour = |a: f32, b: f32| -> Vec<f32> {
        let (a, b) = ((a as usize).min(s.len() - 1), (b as usize).clamp(a as usize + 1, s.len().max(a as usize + 1)));
        let mut v = vec![0f32; s[0].bands.len()];
        s[a..b.min(s.len()).max(a + 1)].iter().for_each(|s| v.iter_mut().zip(&s.bands).for_each(|(v, b)| *v += b.sqrt()));
        let len = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        v.iter().map(|v| v / len).collect()
    };
    let mut score = [0f32; 4];
    let bass = |t: f32| s[(t as usize).min(s.len() - 1)..].iter().take(12).map(|s| s.bands.iter().take(6).sum::<f32>()).fold(0.0, f32::max).sqrt();
    let usual = beats.iter().map(|b| bass(*b)).sum::<f32>() / beats.len() as f32 + 1e-9;
    for (i, w) in beats.windows(3).enumerate() {
        let change = 1.0 - colour(w[0], w[1]).iter().zip(colour(w[1], w[2])).map(|(a, b)| a * b).sum::<f32>();
        score[(i + 1) % 4] += (bass(w[1]) / usual).min(3.0) + 4.0 * change;
    }
    (0..4).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap()
}

/// Voices rise and fall several times a second, glide in pitch, and pause.
fn speech(s: &[Step], quiet: f32) -> Vec<(usize, usize)> {
    const W: usize = 75;
    let like: Vec<bool> = (0..s.len())
        .into_par_iter()
        .map(|i| {
            let w = &s[i.saturating_sub(W)..(i + W).min(s.len())];
            let on: Vec<&Step> = w.iter().filter(|s| s.level > quiet).collect();
            if on.len() < 30 {
                return false;
            }
            let voiced = on.iter().filter(|s| s.voice.0 > 0.55).count() as f32 / on.len() as f32;
            let middle = on.iter().map(|s| s.middle).sum::<f32>() / on.len() as f32;
            // movement of the level within a syllable's length
            let mean = |f: &dyn Fn(&Step) -> f32, w: &[Step]| w.iter().map(f).sum::<f32>() / w.len() as f32;
            let wave = (mean(&|s| (s.level.max(quiet - 5.0) - mean(&|s| s.level.max(quiet - 5.0), w)).powi(2), w)).sqrt();
            // semitones per step where the voice goes on
            let mut glide: Vec<f32> = w.windows(2).filter(|p| p.iter().all(|s| s.level > quiet && s.voice.0 > 0.55)).map(|p| (12.0 * (p[1].voice.1 / p[0].voice.1).log2()).abs()).filter(|g| *g < 3.0).collect();
            glide.sort_by(f32::total_cmp);
            let slide = glide.get(glide.len() * 6 / 10).copied().unwrap_or(0.0);
            (0.25..0.95).contains(&voiced) && middle > 0.28 && wave > 4.0 && slide * wave > 0.75
        })
        .collect();
    let mut out = runs(&like, 60, 70);
    // up to where the voice is heard
    for (a, b) in &mut out {
        *a = a.saturating_sub(W / 2);
        *b = (*b + W / 2).min(s.len());
        while *a + 1 < *b && s[*a].level < quiet {
            *a += 1;
        }
        while *a + 1 < *b && s[*b - 1].level < quiet {
            *b -= 1;
        }
    }
    out
}

/// Which part of a sound [`levels`] looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Band {
    #[default]
    All,
    /// below 160 Hz: kick drum and bass
    Bass,
    /// 300 to 3000 Hz: voices, most instruments
    Mid,
    /// above 5 kHz: cymbals, hiss
    Treble,
}
/// Loudness (RMS, 1 = full scale) of `count` stretches of `step` seconds, for things that move with the
/// music.
pub fn levels(a: &Audio, band: Band, from: f64, step: f64, count: usize) -> Vec<f32> {
    let rate = a.rate as f32;
    let filters = match band {
        Band::All => vec![],
        Band::Bass => vec![Biquad::low(rate, 160.0, 0.54), Biquad::low(rate, 160.0, 1.31)],
        Band::Mid => vec![Biquad::high(rate, 300.0, 0.71), Biquad::low(rate, 3000.0, 0.71)],
        Band::Treble => vec![Biquad::high(rate, 5000.0, 0.54), Biquad::high(rate, 5000.0, 1.31)],
    };
    let at = |k: usize| ((from + k as f64 * step) * a.rate as f64).max(0.0) as usize;
    let len = a.left.len();
    let mut power = vec![0f32; count];
    for c in [&a.left, &a.right] {
        let mut f = filters.clone();
        // the filters need a moment to settle
        let warm = at(0).saturating_sub(a.rate as usize / 5).min(len);
        c[warm..at(0).min(len)].iter().for_each(|v| {
            f.iter_mut().fold(*v, |v, f| f.run(v));
        });
        for (k, p) in power.iter_mut().enumerate() {
            let (i, j) = (at(k).min(len), at(k + 1).min(len));
            let sum = c[i..j].iter().map(|v| f.iter_mut().fold(*v, |v, f| f.run(v)).powi(2)).sum::<f32>();
            *p += sum / (at(k + 1) - at(k)).max(1) as f32 * 0.5;
        }
    }
    power.into_iter().map(f32::sqrt).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    fn sound(seconds: f32, f: impl Fn(f32) -> f32) -> Audio {
        let v: Vec<f32> = (0..(seconds * 48000.0) as usize).map(|i| f(i as f32 / 48000.0)).collect();
        Audio { rate: 48000, left: v.clone(), right: v }
    }
    #[test]
    fn finds_the_beat() {
        // a kick on every beat, twice as loud on the first of four, a tick between them
        for (bpm, first) in [(128.0f32, 0.3), (87.5, 1.0), (104.2, 0.0)] {
            let gap = 60.0 / bpm;
            let a = sound(24.0, |t| {
                let k = (t - first) / gap;
                if k < 0.0 {
                    return 0.0;
                }
                let (n, x) = (k.floor(), k.fract() * gap);
                let y = (x - gap / 2.0).max(0.0);
                (TAU * 60.0 * x).sin() * (-12.0 * x).exp() * if n % 4.0 == 0.0 { 0.8 } else { 0.3 } + (TAU * 6000.0 * y).sin() * (-80.0 * y).exp() * 0.1
            });
            let r = analyze(&a);
            assert!((r.tempo.unwrap() - bpm).abs() < bpm * 0.002, "{bpm}: {:?}", r.tempo);
            assert!((r.beats.len() as f32 - (24.0 - first) / gap).abs() < 1.5, "{} beats", r.beats.len());
            for b in &r.beats {
                let k = (b - first) / gap;
                assert!((k - k.round()).abs() * gap < 0.012, "beat at {b}");
            }
            assert!(((r.bars[1] - first) / gap / 4.0).fract().min(1.0 - ((r.bars[1] - first) / gap / 4.0).fract()) < 0.02, "bars {:?}", &r.bars[..3]);
        }
    }
    #[test]
    fn silence_hits_and_no_beat_where_there_is_none() {
        let a = sound(6.0, |t| if (2.0..3.5).contains(&t) || t > 5.2 { 0.0 } else { 0.3 * (TAU * 440.0 * t).sin() });
        let r = analyze(&a);
        assert_eq!(r.silence.len(), 2);
        assert!((r.silence[0].0 - 2.0).abs() < 0.03 && (r.silence[0].1 - 3.5).abs() < 0.03 && r.silence[1].1 == 6.0, "{:?}", r.silence);
        assert!(r.hits.iter().any(|h| (h.0 - 3.5).abs() < 0.012), "{:?}", r.hits);
        assert!(r.tempo.is_none() && r.speech.is_empty());
        let mut rng = genga_core::Rng::new(3);
        let v: Vec<f32> = (0..480000).map(|_| rng.range(-0.3, 0.3)).collect();
        let r = analyze(&Audio { rate: 48000, left: v.clone(), right: v });
        assert!(r.tempo.is_none() && r.speech.is_empty() && r.silence.is_empty());
        for n in [0, 1, 100, 5000] {
            let r = analyze(&Audio::silence(44100, n));
            assert!(r.loudness.is_none() && r.beats.is_empty());
            analyze(&sound(n as f32 / 48000.0, |t| (t * 3000.0).sin()));
        }
    }
    #[test]
    fn a_voice_is_told_from_a_tune() {
        // syllables of a gliding buzz with two formants and hiss between, and the same as steady notes
        let voice = |glide: bool| {
            let noise: Vec<f32> = { let mut r = genga_core::Rng::new(1); (0..48000).map(|_| r.range(-0.1, 0.1)).collect() };
            sound(8.0, move |t| {
                let k = (t * 4.0).floor();
                let x = (t * 4.0).fract();
                let pitch = if glide { 120.0 * t + 6.0 * (TAU * 0.7 * t).sin() + 0.6 * (TAU * 3.1 * t).sin() } else { t * [110.0, 146.8, 164.8, 220.0][k as usize % 4] };
                let env = if glide { (std::f32::consts::PI * x).sin().powi(2) } else { (1.0 - x).max(0.6) };
                if glide && x > 0.8 {
                    return noise[(t * 48000.0) as usize % 48000];
                }
                (1..24).map(|h| {
                    let f = 120.0 * h as f32;
                    let g = (-((f - 500.0 - 60.0 * k % 300.0) / 200.0).powi(2)).exp() + 0.5 * (-((f - 1500.0) / 300.0).powi(2)).exp();
                    g * (TAU * pitch * h as f32).sin()
                }).sum::<f32>() * 0.15 * env
            })
        };
        let r = analyze(&voice(true));
        assert!(r.speech.iter().map(|s| s.1 - s.0).sum::<f32>() > 6.0, "{:?}", r.speech);
        assert!(analyze(&voice(false)).speech.is_empty());
    }
    #[test]
    fn levels_per_frame_and_band() {
        let a = sound(4.0, |t| if t < 2.0 { 0.5 * (TAU * 60.0 * t).sin() } else { 0.25 * (TAU * 9000.0 * t).sin() });
        let l = |b| levels(&a, b, 0.0, 1.0 / 24.0, 100);
        let half = 0.5f32.sqrt();
        let v = l(Band::All);
        assert!((v[10] - 0.5 * half).abs() < 0.02 && (v[80] - 0.25 * half).abs() < 0.01 && v[97] == 0.0, "{} {}", v[10], v[80]);
        let (bass, mid, high) = (l(Band::Bass), l(Band::Mid), l(Band::Treble));
        assert!(bass[10] > 0.3 && bass[80] < 0.01 && mid[10] < 0.02 && mid[80] < 0.03 && high[10] < 0.001 && high[80] > 0.16);
    }
}
