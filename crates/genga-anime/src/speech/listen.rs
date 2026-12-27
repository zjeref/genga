//! Finding sounds in a recording: loudness, hiss and where the resonances of the voice lie, every 10 ms.

use super::*;
use rustfft::{FftPlanner, num_complex::Complex32};

/// Seconds between two measurements.
const HOP: f32 = 0.01;

/// What a voice does, every 10 ms.
pub struct Heard {
    /// dB against its loud vowels, hiss 0..1, openness and frontness around 0
    pub at: Vec<[f32; 4]>,
    pub length: f32,
}
impl Heard {
    /// Is somebody speaking?
    pub fn voice(&self, i: usize) -> bool {
        self.at.get(i).is_some_and(|x| x[0] > -30.0)
    }
}

/// Measure a mono recording.
pub fn hear(samples: &[f32], rate: u32) -> Heard {
    let hop = (rate as f32 * HOP) as usize;
    let size = (rate as f32 * 0.025) as usize;
    let n = size.next_power_of_two();
    let fft = FftPlanner::new().plan_fft_forward(n);
    let window: Vec<f32> = (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (size - 1).max(1) as f32).cos()).collect();
    let bin = |hz: f32| ((hz * n as f32 / rate as f32) as usize).min(n / 2);
    let mut raw = vec![];
    let mut buf = vec![Complex32::ZERO; n];
    let count = samples.len().div_ceil(hop.max(1));
    for i in 0..count {
        let from = (i * hop) as isize - size as isize / 2;
        for (k, b) in buf.iter_mut().enumerate() {
            let s = if k < size { samples.get((from + k as isize) as usize).copied().unwrap_or(0.0) * window[k] } else { 0.0 };
            *b = Complex32::new(s, 0.0);
        }
        fft.process(&mut buf);
        let band = |a: f32, b: f32| buf[bin(a)..bin(b).max(bin(a) + 1)].iter().map(|c| c.norm_sqr()).sum::<f32>() + 1e-12;
        let voice = band(80.0, 4000.0);
        let hiss = band(3800.0, 8000.0_f32.min(rate as f32 / 2.0));
        let (low, mid, back, front) = (band(150.0, 480.0), band(520.0, 1050.0), band(750.0, 1500.0), band(1650.0, 3200.0));
        raw.push([10.0 * (voice + hiss).log10(), hiss / (voice + hiss), (mid / low).ln(), (front / back).ln()]);
    }
    // against this speaker in this room
    let mut loud: Vec<f32> = raw.iter().map(|r| r[0]).collect();
    loud.sort_by(f32::total_cmp);
    let pick = |p: f32| loud.get(((loud.len().max(1) - 1) as f32 * p) as usize).copied().unwrap_or(0.0);
    let top = pick(0.93);
    let voiced: Vec<&[f32; 4]> = raw.iter().filter(|r| r[0] > top - 14.0 && r[1] < 0.3).collect();
    let stats = |k: usize| {
        let n = voiced.len().max(1) as f32;
        let m = voiced.iter().map(|v| v[k]).sum::<f32>() / n;
        (m, (voiced.iter().map(|v| (v[k] - m).powi(2)).sum::<f32>() / n).sqrt().max(0.3))
    };
    let (o, f) = (stats(2), stats(3));
    // silence with nobody in it
    let silent = top < -55.0;
    let at = raw.iter().map(|r| [if silent { -60.0 } else { r[0] - top }, r[1], ((r[2] - o.0) / o.1).clamp(-2.5, 2.5), ((r[3] - f.0) / f.1).clamp(-2.5, 2.5)]).collect();
    Heard { at, length: samples.len() as f32 / rate as f32 }
}

/// How badly a sound fits what is heard.
fn misfit(s: &Sound, x: &[f32; 4]) -> f32 {
    let h = s.heard;
    let quiet = h[0] < -40.0;
    // louder than silence costs a lot, a quiet vowel a little
    let e = (x[0].max(-45.0) - h[0]) / if quiet { 9.0 } else if s.vowel { 9.0 } else { 11.0 };
    let hiss = (x[1] - h[1]) / 0.25;
    let shape = if h[0] > -12.5 && h[1] < 0.2 { 0.5 * (x[2] - h[2]).powi(2) + 0.5 * (x[3] - h[3]).powi(2) } else { 0.7 };
    (e * e).min(9.0) + if quiet { 0.0 } else { (hiss * hiss).min(6.0) } + shape
}

/// Put the sounds of a text where they are in a recording.
pub fn align(words: Vec<Word>, heard: &Heard) -> Line {
    // a silence may stand between any two words, before the first and after the last
    let mut states: Vec<Phone> = vec![];
    let gap = |word: usize, long: f32| Phone { sound: &SOUNDS[0], start: 0.0, end: long, word, weight: 1.0 };
    states.push(gap(0, 0.15));
    let plain = lengths(&words);
    for (i, p) in plain.iter().enumerate() {
        states.push(*p);
        if p.sound.name != "SIL" && plain.get(i + 1).is_none_or(|n| n.word != p.word) { states.push(gap(p.word, 0.0)) }
    }
    let t = heard.at.len();
    if t < 4 || plain.is_empty() { return finish(vec![], words, heard.length) }
    // the speed of this speaker: spoken time against natural time
    let spoken = (0..t).filter(|i| heard.voice(*i)).count() as f32 * HOP;
    let natural: f32 = plain.iter().filter(|p| p.sound.name != "SIL").map(|p| p.end).sum();
    let pace = (spoken / natural).clamp(0.3, 3.5);
    let longest = 60usize;
    let mut best = vec![f32::MAX; t + 1];
    best[0] = 0.0;
    let mut from: Vec<Vec<u16>> = vec![];
    let mut sum = vec![0.0f32; t + 1];
    for p in &states {
        for i in 0..t { sum[i + 1] = sum[i] + misfit(p.sound, &heard.at[i]) }
        let silence = p.sound.name == "SIL";
        let want = (p.end * pace / HOP).max(1.5);
        let price: Vec<f32> = (0..=longest).map(|d| {
            if silence { return if d == 0 { 0.0 } else { 1.5 } }
            let r = (d as f32 / want).ln();
            if d == 0 { 14.0 } else { 3.2 * r * r }
        }).collect();
        let mut next = vec![f32::MAX; t + 1];
        let mut back = vec![0u16; t + 1];
        // a long silence: carried on from the frame before
        let mut held = (f32::MAX, 0usize);
        for e in 0..=t {
            for d in 0..=longest.min(e) {
                let b = best[e - d];
                if b == f32::MAX { continue }
                let c = b + sum[e] - sum[e - d] + price[d];
                if c < next[e] { (next[e], back[e]) = (c, d as u16) }
            }
            if silence {
                if e > longest && best[e - longest] < f32::MAX {
                    let c = best[e - longest] - sum[e - longest] + 1.5;
                    if c < held.0 { held = (c, e - longest) }
                }
                if held.0 < f32::MAX && held.0 + sum[e] < next[e] { (next[e], back[e]) = (held.0 + sum[e], (e - held.1).min(u16::MAX as usize) as u16) }
            }
        }
        best = next;
        from.push(back);
    }
    let mut e = t;
    for (p, back) in states.iter_mut().zip(&from).rev() {
        let d = back[e] as usize;
        (p.start, p.end) = ((e - d) as f32 * HOP, e as f32 * HOP);
        e -= d;
    }
    states.retain(|p| p.end > p.start);
    finish(states, words, heard.length)
}

/// A mouth without a text: opens with the loudness, its shape follows the resonances.
pub fn guess(heard: &Heard) -> Line {
    let mut phones: Vec<Phone> = vec![];
    let near: Vec<&Sound> = ["SIL", "AA", "AH", "EH", "IH", "IY", "OW", "UW", "S", "M"].iter().map(|n| Sound::of(n)).collect();
    // the best row of sounds, with a price for every change
    let mut cost = vec![0.0f32; near.len()];
    let mut back: Vec<Vec<u8>> = vec![];
    for x in &heard.at {
        let (b, low) = cost.iter().enumerate().fold((0, f32::MAX), |a, (i, c)| if *c < a.1 { (i, *c) } else { a });
        let mut row = vec![0u8; near.len()];
        let next = near.iter().enumerate().map(|(i, s)| {
            let (c, from) = if low + 7.0 < cost[i] { (low + 7.0, b) } else { (cost[i], i) };
            row[i] = from as u8;
            c + misfit(s, x)
        }).collect();
        cost = next;
        back.push(row);
    }
    let mut now = cost.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |x| x.0);
    let mut way = vec![0; heard.at.len()];
    for i in (0..way.len()).rev() {
        way[i] = now;
        now = back[i][now] as usize;
    }
    for (i, w) in way.iter().enumerate() {
        let t = i as f32 * HOP;
        match phones.last_mut() {
            Some(p) if p.sound.name == near[*w].name => p.end = t + HOP,
            _ => phones.push(Phone { sound: near[*w], start: t, end: t + HOP, word: 0, weight: (1.0 + heard.at[i][0] / 40.0).clamp(0.6, 1.0) }),
        }
    }
    // long vowels move
    let mut out: Vec<Phone> = vec![];
    for p in phones {
        let n = if p.sound.vowel { ((p.end - p.start) / 0.16).floor().max(1.0) as usize } else { 1 };
        for k in 0..n {
            let l = (p.end - p.start) / n as f32;
            out.push(Phone { start: p.start + l * k as f32, end: p.start + l * (k + 1) as f32, weight: p.weight * if k % 2 == 1 { 0.7 } else { 1.0 }, ..p });
        }
    }
    Line { phones: out, words: vec![], length: heard.length }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A voice made of a buzz and two resonances.
    fn voice(plan: &[(&str, f32)], rate: u32) -> Vec<f32> {
        let mut out = vec![];
        let mut rng = Rng::new(5);
        for (n, t) in plan {
            let (f1, f2, amp, hiss) = match *n { "AA" => (780.0, 1150.0, 1.0, 0.0), "IY" => (290.0, 2400.0, 0.8, 0.0), "UW" => (310.0, 800.0, 0.8, 0.0), "S" => (0.0, 0.0, 0.0, 0.25), "M" => (240.0, 900.0, 0.35, 0.0), _ => (0.0, 0.0, 0.0, 0.0) };
            let mut last = 0.0;
            for i in 0..(t * rate as f32) as usize {
                let x = i as f32 / rate as f32;
                let mut s = 0.0;
                for h in 1..28 {
                    let f = 120.0 * h as f32;
                    let g = 1.0 / (1.0 + ((f - f1) / 90.0).powi(2)) + 0.5 / (1.0 + ((f - f2) / 120.0).powi(2));
                    s += g * (std::f32::consts::TAU * f * x).sin();
                }
                let w = rng.range(-1.0, 1.0);
                out.push(0.2 * s * amp + hiss * (w - last) * 0.5);
                last = w;
            }
        }
        out
    }
    #[test]
    fn sounds_are_found_in_a_recording() {
        let plan = [("SIL", 0.3), ("M", 0.1), ("AA", 0.24), ("SIL", 0.35), ("S", 0.14), ("IY", 0.22), ("SIL", 0.2), ("UW", 0.3), ("SIL", 0.3)];
        let h = hear(&voice(&plan, 16000), 16000);
        let words = ["M AA", "S IY", "UW"].iter().map(|s| Word { text: s.to_string(), start: 0.0, end: 0.0, stress: 0.5, after: ' ', from: 0, to: 0, sounds: s.split(' ').map(Sound::of).collect() }).collect();
        let l = align(words, &h);
        let truth = [(0, 0.3, 0.64), (1, 0.99, 1.35), (2, 1.55, 1.85)];
        for (i, a, b) in truth {
            assert!((l.words[i].start - a).abs() < 0.05 && (l.words[i].end - b).abs() < 0.06, "word {i}: {} {} instead of {a} {b}", l.words[i].start, l.words[i].end);
        }
        let g = guess(&h);
        let at = |t: f32| g.phones.iter().find(|p| p.start <= t && t < p.end).unwrap().sound.name;
        assert_eq!((at(0.1), at(0.52), at(1.25), at(1.45)), ("SIL", "AA", "IY", "SIL"));
        assert!(["UW", "OW"].contains(&at(1.7)), "{}", at(1.7));
        // nothing to hear
        assert!(guess(&hear(&vec![0.0; 8000], 16000)).phones.iter().all(|p| p.sound.name == "SIL"));
        align(read("hello", Language::English), &hear(&[], 16000));
    }
}
