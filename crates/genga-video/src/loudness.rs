//! How loud sound is (ITU-R BS.1770 / EBU R 128) and the limiter that keeps a mix from clipping.

use crate::Audio;
use rayon::prelude::*;

/// Integrated loudness in LUFS; -14 is what YouTube and Instagram play at. `None` for silence.
pub fn loudness(a: &Audio) -> Option<f32> {
    let blocks = block_power(a);
    let level = |p: f64| -0.691 + 10.0 * p.log10();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let loud: Vec<f64> = blocks.into_iter().filter(|p| *p > 0.0 && level(*p) > -70.0).collect();
    if loud.is_empty() {
        return None;
    }
    let gate = level(mean(&loud)) - 10.0;
    let loud: Vec<f64> = loud.into_iter().filter(|p| level(*p) > gate).collect();
    Some(level(mean(&loud)) as f32)
}
/// Mean K-weighted power of 400 ms blocks, one every 100 ms.
fn block_power(a: &Audio) -> Vec<f64> {
    let rate = a.rate.max(1) as f64;
    let step = (rate / 10.0).round().max(1.0) as usize;
    let tenths: Vec<Vec<f64>> = [&a.left, &a.right].par_iter().map(|c| weighted(c, rate).chunks(step).map(|b| b.iter().map(|v| (*v as f64).powi(2)).sum::<f64>()).collect()).collect();
    let sum: Vec<f64> = tenths[0].iter().zip(&tenths[1]).map(|(l, r)| l + r).collect();
    if sum.len() < 4 {
        // shorter than a block: all of it
        return vec![sum.iter().sum::<f64>() / a.left.len().max(1) as f64];
    }
    // an incomplete last tenth would look too quiet
    let whole = a.left.len() / step;
    sum[..whole.max(4).min(sum.len())].windows(4).map(|w| w.iter().sum::<f64>() / (4 * step) as f64).collect()
}
/// The K filter: a shelf (+4 dB above 1.5 kHz, the head) and a high pass at 38 Hz.
fn weighted(x: &[f32], rate: f64) -> Vec<f32> {
    let shelf = {
        let (f, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (std::f64::consts::PI * f / rate).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        ([(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    let high = {
        let (f, q) = (38.13547087602444, 0.5003270373238773);
        let k = (std::f64::consts::PI * f / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        ([1.0, -2.0, 1.0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    let mut s = [[0f64; 2]; 2];
    x.iter()
        .map(|v| {
            let mut v = *v as f64;
            for ((b, a), s) in [shelf, high].iter().zip(&mut s) {
                let y = b[0] * v + s[0];
                s[0] = b[1] * v - a[0] * y + s[1];
                s[1] = b[2] * v - a[1] * y;
                v = y;
            }
            v as f32
        })
        .collect()
}

/// Highest level between the samples too (4 times oversampled), as players will rebuild it.
pub fn true_peak(a: &Audio) -> f32 {
    peaks(a).into_iter().fold(0.0, f32::max)
}
/// The same per sample.
fn peaks(a: &Audio) -> Vec<f32> {
    // three in-between points from 12 neighbours
    let taps: Vec<[f32; 12]> = (1..4)
        .map(|p| {
            let row: [f64; 12] = std::array::from_fn(|i| {
                let x = i as f64 - 5.0 - p as f64 / 4.0;
                let u = x / 6.5;
                let w = std::f64::consts::PI * x;
                w.sin() / w * (0.5 + 0.5 * (std::f64::consts::PI * u).cos())
            });
            let sum: f64 = row.iter().sum();
            row.map(|v| (v / sum) as f32)
        })
        .collect();
    let n = a.left.len();
    let mut out = vec![0f32; n];
    out.par_chunks_mut(8192).enumerate().for_each(|(k, out)| {
        for (i, o) in out.iter_mut().enumerate() {
            let i = k * 8192 + i;
            for c in [&a.left, &a.right] {
                let mut p = c[i].abs();
                // quiet places cannot hide a peak that matters
                if p > 0.25 && i >= 5 && i + 7 <= n {
                    let s = &c[i - 5..i + 7];
                    for t in &taps {
                        p = p.max(s.iter().zip(t).map(|(a, b)| a * b).sum::<f32>().abs());
                    }
                }
                *o = o.max(p);
            }
        }
    });
    out
}

/// Look-ahead limiter: turns the volume down smoothly around peaks above `ceiling` (0..1), leaves
/// everything else as it is.
pub fn limit(a: &mut Audio, ceiling: f32) {
    let p = peaks(a);
    if p.iter().all(|v| *v <= ceiling) {
        return;
    }
    let ahead = (a.rate as usize / 200).max(8); // 5 ms
    let release = 1.0 / (a.rate as f32 * 0.12);
    // lowest gain needed within the next `ahead` samples
    let need = |i: usize| p.get(i).map_or(1.0, |v| if *v > ceiling { ceiling / v } else { 1.0 });
    let mut queue: std::collections::VecDeque<(usize, f32)> = Default::default();
    let mut gain = 1f32;
    // held[k] = lowest need of the `ahead` samples up to k, recovering slowly afterwards
    let held: Vec<f32> = (0..p.len() + ahead)
        .map(|k| {
            let g = need(k);
            while queue.back().is_some_and(|q| q.1 >= g) {
                queue.pop_back();
            }
            queue.push_back((k, g));
            if queue[0].0 + ahead <= k {
                queue.pop_front();
            }
            gain = queue[0].1.min(gain + release * (1.0 - gain).max(0.02));
            gain
        })
        .collect();
    // sample i gets the average of held[i..i + ahead]: every step becomes a ramp that ends in time
    let mut sum: f64 = held[..ahead].iter().map(|v| *v as f64).sum();
    for i in 0..p.len() {
        let g = ((sum / ahead as f64) as f32).min(need(i));
        sum += (held[i + ahead] - held[i]) as f64;
        a.left[i] = (a.left[i] * g).clamp(-ceiling, ceiling);
        a.right[i] = (a.right[i] * g).clamp(-ceiling, ceiling);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sine(f: f32, level: f32, seconds: f32) -> Audio {
        let v: Vec<f32> = (0..(48000.0 * seconds) as usize).map(|i| (i as f64 * f as f64 / 48000.0 * std::f64::consts::TAU).sin() as f32 * level).collect();
        Audio { rate: 48000, left: v.clone(), right: v }
    }
    #[test]
    fn loudness_of_the_reference_tone() {
        // EBU Tech 3341, test 1: 1 kHz stereo at -23 dBFS reads -23 LUFS
        for db in [-23.0f32, -33.0] {
            let l = loudness(&sine(1000.0, 10f32.powf(db / 20.0), 20.0)).unwrap();
            assert!((l - db).abs() < 0.1, "{l}");
        }
        // test 3: quiet parts do not count
        let (mut a, b) = (sine(1000.0, 10f32.powf(-36.0 / 20.0), 10.0), sine(1000.0, 10f32.powf(-23.0 / 20.0), 60.0));
        a.left.extend(&b.left);
        a.right.extend(&b.right);
        let l = loudness(&a).unwrap();
        assert!((l + 23.0).abs() < 0.15, "{l}");
        assert_eq!(loudness(&Audio::silence(48000, 48000)), None);
        assert!(loudness(&sine(440.0, 0.5, 0.05)).is_some());
    }
    #[test]
    fn peaks_between_samples() {
        // a quarter of the sample rate, 45 degrees off: samples stop at 0.707
        let v: Vec<f32> = (0..4800).map(|i| ((i as f32 + 0.5) * std::f32::consts::FRAC_PI_2).sin()).collect();
        let p = true_peak(&Audio { rate: 48000, left: v.clone(), right: v });
        assert!((p - 1.0).abs() < 0.02, "{p}");
    }
    #[test]
    fn limiter_is_exact_smooth_and_leaves_quiet_parts() {
        let mut a = sine(220.0, 0.5, 3.0);
        // a loud burst in the middle
        for i in 60000..66000 {
            a.left[i] *= 3.4;
            a.right[i] *= 3.4;
        }
        let before = a.clone();
        limit(&mut a, 0.891);
        assert!(true_peak(&a) <= 0.9, "{}", true_peak(&a));
        assert_eq!(a.left[..59000], before.left[..59000]);
        assert!((90000..140000).all(|i| (a.left[i] - before.left[i]).abs() < 2e-3));
        // the gain never jumps
        let gain: Vec<f32> = (0..a.left.len()).filter(|i| before.left[*i].abs() > 0.05).map(|i| a.left[i] / before.left[i]).collect();
        let step = gain.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.05, "{step}");
        let inside = gain.iter().fold(1.0, |m: f32, g| m.min(*g));
        assert!((inside - 0.891 / 1.7).abs() < 0.02, "no more than needed: {inside}");
    }
}
