//! Small sound effects made from nothing: noise, sines, filters and a room.

use crate::{Audio, dsp::Biquad, limit, loudness};
use genga_core::{Error, Result, Rng};
use std::f32::consts::{PI, TAU};

pub const RATE: u32 = 48000;
const R: f32 = RATE as f32;

/// One kind of sound that [`make`] knows.
pub struct SoundKind {
    pub name: &'static str,
    pub help: &'static str,
    /// usual length
    pub seconds: f32,
    /// a background that can be repeated without a seam
    pub loops: bool,
    make: fn(&mut Synth),
}
macro_rules! kinds {
    ($($name:ident $seconds:literal $loops:literal $help:literal),* $(,)?) => {
        /// Everything [`make`] can do.
        pub const SOUNDS: &[SoundKind] = &[$(SoundKind { name: stringify!($name), help: $help, seconds: $seconds, loops: $loops, make: $name }),*];
    };
}
kinds! {
    whoosh 0.9 false "something big flies past, left to right",
    swish 0.3 false "a quick cut through the air: sword, page, swipe",
    hit 2.2 false "deep cinematic impact with a tail, for titles and cuts",
    punch 0.4 false "short dry blow",
    explosion 3.5 false "blast, rumble and debris",
    thunder 6.0 false "crack and rolling rumble",
    riser 3.0 false "tension that climbs to a cut",
    drop 1.8 false "falling sub bass, the opposite of a riser",
    pop 0.15 false "bubble, for things that appear",
    boing 0.9 false "cartoon spring",
    click 0.12 false "button",
    tick 0.08 false "clock",
    keys 2.0 false "typing on a keyboard",
    beep 0.3 false "plain 1 kHz tone",
    ding 2.0 false "small bell",
    sparkle 1.8 false "magic glitter",
    success 1.0 false "three friendly notes upwards",
    error 0.6 false "two low buzzes",
    coin 0.7 false "old video game coin",
    laser 0.4 false "science fiction shot",
    shutter 0.35 false "camera",
    footstep 0.4 false "one step on hard ground; longer = walking",
    heartbeat 3.2 true "about 75 per minute; pitch changes the speed",
    rain 10.0 true "steady rain with single drops",
    wind 12.0 true "gusts",
    waves 14.0 true "sea on a beach",
    stream 10.0 true "small brook",
    fire 10.0 true "camp fire",
    engine 4.0 true "idling car; pitch 2 to 4 = driving",
    birds 12.0 true "morning in a park",
    crickets 8.0 true "summer night",
    ambience 12.0 true "quiet room tone, so that silence does not sound broken",
    drone 12.0 true "dark humming bed for tension",
}

/// Other words people use for them.
const ALSO: &[(&str, &str)] = &[
    ("whoosh", "swoosh woosh flyby transition"), ("swish", "sword slash swipe page"), ("hit", "impact thud slam bang crash braam"), ("punch", "slap kick smack"), ("explosion", "boom blast"),
    ("riser", "rise buildup build_up tension"), ("drop", "fall sub_drop"), ("pop", "bubble plop"), ("boing", "spring jump bounce"), ("click", "button mouse"), ("tick", "clock"), ("keys", "typing keyboard type"),
    ("ding", "bell chime notification"), ("sparkle", "magic twinkle glitter"), ("success", "win correct tada level_up"), ("error", "fail wrong buzzer"), ("coin", "pickup cash"), ("laser", "zap shot"),
    ("shutter", "camera photo"), ("footstep", "footsteps step steps walk"), ("heartbeat", "heart"), ("waves", "ocean sea surf beach"), ("stream", "river water brook"), ("fire", "campfire fireplace"),
    ("engine", "car motor"), ("birds", "forest bird"), ("crickets", "night"), ("ambience", "room room_tone silence air"), ("thunder", "storm lightning"), ("beep", "bleep tone"), ("wind", "breeze"), ("rain", "raindrops"),
];
/// Finds one of [`SOUNDS`] by its name or a common other word.
pub fn sound_kind(name: &str) -> Result<&'static SoundKind> {
    let n = name.trim().to_lowercase().replace([' ', '-'], "_");
    let n = ALSO.iter().find(|a| a.1.split(' ').any(|w| w == n)).map_or(&*n, |a| a.0);
    SOUNDS.iter().find(|k| k.name == n).ok_or_else(|| Error::not_found("sound", name, SOUNDS.iter().map(|k| k.name)))
}

/// One of [`SOUNDS`]. `pitch` 1 is normal, 2 an octave higher (and faster, where that belongs
/// together). The same seed gives the same sound.
pub fn make(kind: &str, seconds: Option<f32>, pitch: f32, seed: u64) -> Result<Audio> {
    let k = sound_kind(kind)?;
    let seconds = seconds.unwrap_or(k.seconds);
    if !(0.02..=600.0).contains(&seconds) {
        return Err(Error::invalid(format!("seconds must be 0.02 to 600, not {seconds}")));
    }
    if !(0.1..=10.0).contains(&pitch) {
        return Err(Error::invalid(format!("pitch must be 0.1 to 10, not {pitch}")));
    }
    let n = (seconds * R).round() as usize;
    // loops are made longer, and the rest is mixed into the start
    let seam = if k.loops { (n / 4).min(RATE as usize) } else { 0 };
    let mut s = Synth { n: n + seam, seconds: (n + seam) as f32 / R, whole: seconds, pitch, rng: Rng::new(seed.wrapping_mul(977) + 13), out: Audio::silence(RATE, n + seam) };
    (k.make)(&mut s);
    let mut a = s.out;
    for c in [&mut a.left, &mut a.right] {
        // nobody hears below 20 Hz, but it takes room
        let mut f = Biquad::high(R, 20.0, 0.71);
        c.iter_mut().for_each(|v| *v = f.run(*v));
        for i in 0..seam {
            let x = (i as f32 + 0.5) / seam as f32 * PI / 2.0;
            c[i] = c[i] * x.sin() + c[n + i] * x.cos();
        }
        c.truncate(n);
        if !k.loops {
            let (a, b) = ((n / 8).min(48), (n / 4).min((0.03 * R) as usize));
            (0..a).for_each(|i| c[i] *= i as f32 / a as f32);
            (0..b).for_each(|i| c[n - 1 - i] *= i as f32 / b as f32);
        }
    }
    let peak = a.left.iter().chain(&a.right).fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    // beds lie below everything else; pure tones seem much louder than noise with the same peak
    let target = if k.name == "ambience" { -38.0 } else if k.loops { -24.0 } else { -14.0 };
    let gain = (0.75 / peak).min(10f32.powf((target - loudness(&a).unwrap_or(target)) / 20.0));
    a.left.iter_mut().chain(&mut a.right).for_each(|v| *v *= gain);
    limit(&mut a, 0.75);
    Ok(a)
}

pub(crate) struct Synth {
    /// samples to fill
    n: usize,
    seconds: f32,
    /// asked for, without the seam of a loop
    whole: f32,
    pitch: f32,
    rng: Rng,
    out: Audio,
}
impl Synth {
    fn noise(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.rng.range(-1.0, 1.0)).collect()
    }
    /// -6 dB per octave below what `noise` has
    fn brown(&mut self, n: usize) -> Vec<f32> {
        let mut v = 0.0;
        (0..n).map(|_| { v = v * 0.995 + self.rng.range(-0.1, 0.1); v }).collect()
    }
    /// Slowly changing values 0..1, `speed` turns per second.
    fn wander(&mut self, speed: f32) -> impl Fn(f32) -> f32 + use<> {
        let count = (self.seconds * speed) as usize + 3;
        let v: Vec<f32> = (0..count).map(|_| self.rng.f32()).collect();
        move |t| {
            let x = (t * speed).clamp(0.0, count as f32 - 1.01);
            let (i, f) = (x as usize, x.fract());
            v[i] + (v[i + 1] - v[i]) * f * f * (3.0 - 2.0 * f)
        }
    }
    fn add(&mut self, at: f32, gain: f32, pan: f32, v: &[f32]) {
        mix_in(&mut self.out, (at.max(0.0) * R) as usize, gain, pan, v);
    }
    /// The same on both sides, over the whole sound.
    fn tone(&mut self, gain: f32, f: impl FnMut(f32) -> f32) {
        let v = tone(self.seconds, f);
        self.add(0.0, gain, 0.0, &v);
    }
    /// Noise through a filter that moves, different on both sides.
    fn hiss(&mut self, gain: f32, filter: impl Fn(f32) -> Biquad, level: impl Fn(f32) -> f32) {
        let n = self.n;
        let middle = self.noise(n);
        for side in [-1.0, 1.0] {
            let own = self.noise(n);
            let mut v: Vec<f32> = middle.iter().zip(own).map(|(a, b)| 0.6 * a + 0.8 * b).collect();
            sweep(&mut v, &filter, &level);
            self.add(0.0, gain, side, &v);
        }
    }
    fn room(&mut self, seconds: f32, wet: f32) {
        room(&mut self.out, seconds, wet);
    }
    /// Many small sounds at random moments, `rate` per second.
    fn scatter(&mut self, rate: f32, mut one: impl FnMut(&mut Rng) -> (f32, Vec<f32>)) {
        let mut t = 0.0;
        loop {
            t += -(1.0 - self.rng.f32()).ln() / rate;
            if t >= self.seconds {
                return;
            }
            let (gain, v) = one(&mut self.rng);
            let pan = self.rng.range(-0.9, 0.9);
            self.add(t, gain, pan, &v);
        }
    }
}

pub(crate) fn mix_in(out: &mut Audio, at: usize, gain: f32, pan: f32, v: &[f32]) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
    let (l, r) = (gain * a.cos() * std::f32::consts::SQRT_2, gain * a.sin() * std::f32::consts::SQRT_2);
    if at < out.left.len() {
        out.left[at..].iter_mut().zip(v).for_each(|(o, v)| *o += v * l);
        out.right[at..].iter_mut().zip(v).for_each(|(o, v)| *o += v * r);
    }
}
fn tone(seconds: f32, mut f: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..(seconds * R) as usize).map(|i| f(i as f32 / R)).collect()
}
fn sweep(v: &mut [f32], filter: impl Fn(f32) -> Biquad, level: impl Fn(f32) -> f32) {
    let mut f = filter(0.0);
    let mut g = level(0.0);
    for (k, c) in v.chunks_mut(32).enumerate() {
        let t = (k * 32) as f32 / R;
        f.tune(filter(t));
        let next = level(t + 32.0 / R);
        let step = (next - g) / 32.0;
        for v in c {
            *v = f.run(*v) * g;
            g += step;
        }
        g = next;
    }
}
/// A sine whose pitch moves: the phase is summed up.
pub(crate) fn glide(seconds: f32, freq: impl Fn(f32) -> f32, level: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut p = 0.0f32;
    tone(seconds, |t| {
        p = (p + freq(t) / R).fract();
        (TAU * p).sin() * level(t)
    })
}
/// Struck: quick start, then dying away. `decay` = time to a third.
pub(crate) fn struck(t: f32, attack: f32, decay: f32) -> f32 {
    if t < 0.0 { 0.0 } else { (1.0 - (-t / attack.max(1e-5)).exp()) * (-t / decay).exp() }
}
/// Up and down between 0 and 1, highest at `top`.
fn hill(t: f32, top: f32, end: f32) -> f32 {
    let x = if t < top { t / top } else { (end - t) / (end - top) };
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
/// Partials of a bell, ratio, strength, decay relative to the first.
pub(crate) fn bell(freq: f32, decay: f32, seconds: f32) -> Vec<f32> {
    const PARTS: [(f32, f32, f32); 6] = [(1.0, 1.0, 1.0), (2.0, 0.55, 0.7), (3.01, 0.3, 0.45), (4.2, 0.22, 0.3), (5.43, 0.13, 0.2), (6.8, 0.08, 0.12)];
    tone(seconds, |t| PARTS.iter().filter(|p| freq * p.0 < 18000.0).map(|(k, g, d)| g * (TAU * freq * k * t).sin() * (-t / (decay * d)).exp()).sum::<f32>() * (t * 700.0).min(1.0) * 0.5)
}

/// Reverberation: eight delay lines feeding each other (Jot), duller with every round.
/// `wet` 0..1 is added to the dry sound.
pub(crate) fn room(a: &mut Audio, seconds: f32, wet: f32) {
    const LENGTHS: [usize; 8] = [1433, 1601, 1867, 2053, 2251, 2399, 2617, 2797];
    let mut lines: Vec<Vec<f32>> = LENGTHS.iter().map(|n| vec![0.0; *n]).collect();
    let gains: Vec<f32> = LENGTHS.iter().map(|n| 10f32.powf(-3.0 * *n as f32 / (seconds.max(0.05) * R))).collect();
    let mut dull = [0f32; 8];
    let mut at = [0usize; 8];
    // the first echo comes a little later than the sound
    let wait = (0.012 * R) as usize;
    let input: Vec<(f32, f32)> = a.left.iter().copied().zip(a.right.iter().copied()).collect();
    for i in 0..input.len() {
        let (l, r) = if i >= wait { input[i - wait] } else { (0.0, 0.0) };
        let mut x = [0f32; 8];
        for k in 0..8 {
            dull[k] += 0.55 * (lines[k][at[k]] - dull[k]);
            x[k] = dull[k] * gains[k];
        }
        let sum = x.iter().sum::<f32>() * 0.25;
        for k in 0..8 {
            lines[k][at[k]] = x[k] - sum + if k % 2 == 0 { l } else { r };
            at[k] = if at[k] + 1 == LENGTHS[k] { 0 } else { at[k] + 1 };
        }
        a.left[i] += wet * 0.5 * (x[0] - x[2] + x[4] - x[6]);
        a.right[i] += wet * 0.5 * (x[1] - x[3] + x[5] - x[7]);
    }
}
fn drive(a: &mut Audio, k: f32) {
    a.left.iter_mut().chain(&mut a.right).for_each(|v| *v = (*v * k).tanh());
}
/// 0..1, faster towards the end
fn grow(t: f32, seconds: f32, k: f32) -> f32 {
    ((t / seconds * k).exp() - 1.0) / (k.exp() - 1.0)
}

// ------------------------------------------------------------------------------ moving air
fn whoosh(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let top = d * 0.5;
    for (f, q, g) in [(500.0, 0.9, 1.0), (1700.0, 1.6, 0.5)] {
        s.hiss(g, |t| Biquad::band(R, p * f * (0.35 + 1.4 * hill(t, top, d)), q), |t| hill(t, top, d).powf(1.6));
    }
    s.hiss(1.4, |_| Biquad::low(R, 160.0 * p, 0.7), |t| hill(t, top, d).powi(2));
    let n = s.n;
    for i in 0..n {
        let a = (i as f32 / n as f32) * PI / 2.0;
        let m = 0.5 * (s.out.left[i] + s.out.right[i]);
        s.out.left[i] = 0.35 * s.out.left[i] + m * a.cos();
        s.out.right[i] = 0.35 * s.out.right[i] + m * a.sin();
    }
}
fn swish(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let level = |t: f32| hill(t, d * 0.4, d).powf(2.2);
    s.hiss(1.0, |t| Biquad::band(R, p * (1300.0 + 4200.0 * hill(t, d * 0.45, d)), 1.8), level);
    s.hiss(0.3, |t| Biquad::band(R, p * (600.0 + 1500.0 * hill(t, d * 0.45, d)), 1.2), level);
}
fn riser(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    // all of it stops at once a moment before the end: the cut sits in the silence
    let stop = d - 0.04f32.min(d * 0.1);
    let off = move |t: f32| ((stop - t) * 60.0).clamp(0.0, 1.0);
    s.hiss(0.9, |t| Biquad::band(R, p * 300.0 * 24f32.powf((t / d).powf(1.3)), 1.1), |t| grow(t, d, 2.5) * off(t));
    for (k, pan) in [(1.0, -0.5), (1.007, 0.5), (1.5, 0.0), (0.5, 0.0)] {
        let mut x = 0.0f32;
        let mut f = Biquad::low(R, 300.0, 0.8);
        let mut i = 0u32;
        let v = tone(d, |t| {
            x = (x + p * k * 110.0 * 4f32.powf((t / d).powf(1.5)) / R).fract();
            if i % 32 == 0 {
                f.tune(Biquad::low(R, 250.0 + 5000.0 * (t / d).powi(2), 1.2));
            }
            i += 1;
            // the trembling gets faster
            let shake = 0.75 + 0.25 * (TAU * (4.0 * t + 8.0 * t * t / d)).sin();
            f.run(2.0 * x - 1.0) * grow(t, d, 2.2) * shake * off(t)
        });
        s.add(0.0, 0.3, pan, &v);
    }
    s.room(1.2, 0.25);
}
fn drop(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let v = glide(d, |t| p * (32.0 + 170.0 * (-3.2 * t / d).exp()), |t| struck(t, 0.004, d * 0.45));
    s.add(0.0, 1.0, 0.0, &v);
    s.hiss(0.35, |t| Biquad::low(R, p * (120.0 + 4000.0 * (-5.0 * t / d).exp()), 0.8), |t| struck(t, 0.003, d * 0.2));
    drive(&mut s.out, 1.4);
    s.room(1.0, 0.15);
}

// ------------------------------------------------------------------------------ blows
fn hit(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let long = d.min(3.0) / 2.2;
    let v = glide(d, |t| p * (41.0 + 95.0 * (-22.0 * t).exp()), |t| struck(t, 0.001, 0.42 * long));
    s.add(0.0, 1.1, 0.0, &v);
    let v = glide(d, |t| p * (92.0 + 160.0 * (-35.0 * t).exp()), |t| struck(t, 0.001, 0.13 * long));
    s.add(0.0, 0.6, 0.0, &v);
    s.hiss(0.9, |t| Biquad::low(R, p * (180.0 + 5200.0 * (-28.0 * t).exp()), 0.7), |t| struck(t, 0.0008, 0.09 * long));
    drive(&mut s.out, 1.6);
    s.room(2.2 * long, 0.4);
}
fn punch(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let v = glide(d, |t| p * (62.0 + 190.0 * (-45.0 * t).exp()), |t| struck(t, 0.0008, 0.07));
    s.add(0.0, 1.2, 0.0, &v);
    s.hiss(1.4, |_| Biquad::band(R, 1500.0 * p, 0.8), |t| struck(t, 0.0005, 0.018));
    s.hiss(0.8, |_| Biquad::low(R, 500.0 * p, 0.7), |t| struck(t, 0.001, 0.045));
    drive(&mut s.out, 2.0);
    s.room(0.25, 0.2);
}
fn explosion(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let long = d / 3.5;
    let bumps = s.wander(9.0);
    s.hiss(1.6, |t| Biquad::low(R, p * (90.0 + 5500.0 * (-7.0 * t / long).exp()), 0.7), |t| struck(t, 0.002, 0.5 * long) * (0.6 + 0.7 * bumps(t)));
    let v = glide(d, |t| p * (30.0 + 80.0 * (-5.0 * t).exp()), |t| struck(t, 0.002, 0.7 * long));
    s.add(0.0, 1.3, 0.0, &v);
    let mut rumble = s.brown(s.n);
    sweep(&mut rumble, |_| Biquad::low(R, 110.0 * p, 0.7), |t| struck(t, 0.05, 0.9 * long) * (0.5 + bumps(t * 0.7)));
    s.add(0.0, 2.6, 0.0, &rumble);
    drive(&mut s.out, 1.8);
    // debris
    s.scatter(26.0, |r| {
        let (f, d) = (r.range(700.0, 4200.0), r.range(0.002, 0.012));
        let mut b = Biquad::band(R, f, 3.0);
        (r.f32().powi(3) * 1.2, (0..(d * 6.0 * R) as usize).map(|i| b.run(r.range(-1.0, 1.0)) * (-(i as f32) / R / d).exp()).collect())
    });
    let n = s.n;
    for i in 0..n {
        // the debris falls after the blast; nothing goes on for ever
        let t = i as f32 / R;
        let g = ((d - t) / (0.4 * d)).clamp(0.0, 1.0);
        s.out.left[i] *= g;
        s.out.right[i] *= g;
    }
    s.room(2.0 * long.max(0.3), 0.35);
}
fn thunder(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let mut t = 0.0;
    for k in 0..7 {
        let (at, g, f) = (t, 0.9 / (1.0 + k as f32 * 0.35), s.rng.range(900.0, 3200.0) * p);
        s.hiss(g, move |_| Biquad::low(R, f, 0.8), move |x| struck(x - at, 0.001, 0.05 + 0.02 * k as f32));
        t += s.rng.range(0.03, 0.14);
    }
    let (roll, slow) = (s.wander(5.0), s.wander(1.3));
    for side in [-0.7, 0.7] {
        let mut v = s.brown(s.n);
        sweep(&mut v, |t| Biquad::low(R, p * (70.0 + 260.0 * (-1.6 * t / d * 6.0).exp() + 60.0 * slow(t)), 0.8), |t| struck(t, 0.08, d * 0.33) * (0.25 + roll(t) * 0.8 + slow(t) * 0.6));
        s.add(0.0, 3.2, side, &v);
    }
    drive(&mut s.out, 1.2);
    s.room(3.5, 0.5);
}

// ------------------------------------------------------------------------------ small things
fn pop(s: &mut Synth) {
    let p = s.pitch;
    let v = glide(s.seconds, |t| p * (380.0 + 900.0 * (1.0 - (-t / 0.018).exp())), |t| struck(t, 0.0008, 0.022));
    s.add(0.0, 1.0, 0.0, &v);
    s.hiss(0.25, |_| Biquad::band(R, 3000.0 * p, 1.0), |t| struck(t, 0.0003, 0.002));
    s.room(0.15, 0.08);
}
fn boing(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let mut x = 0.0f32;
    let mut m = 0.0f32;
    s.tone(1.0, |t| {
        let wobble = 1.0 + 0.35 * (TAU * (11.0 * t - 3.0 * t * t)).sin() * (-t / (0.5 * d)).exp();
        let f = p * (150.0 + 130.0 * (t / d).powf(0.7)) * wobble;
        x = (x + f / R).fract();
        m = (m + 2.01 * f / R).fract();
        (TAU * x + 2.2 * (-t / (0.25 * d)).exp() * (TAU * m).sin()).sin() * struck(t, 0.002, 0.33 * d)
    });
    s.room(0.3, 0.12);
}
/// Something hard knocks: a few damped tones and a touch of noise.
fn knock(s: &mut Synth, at: f32, gain: f32, pan: f32, tones: &[(f32, f32)], noise: f32) {
    let p = s.pitch;
    let mut v = tone(0.12, |t| tones.iter().map(|(f, d)| (TAU * f * p * t).sin() * (-t / d).exp()).sum::<f32>() * (t * 8000.0).min(1.0));
    for (i, v) in v.iter_mut().enumerate().take(900) {
        *v += noise * s.rng.range(-1.0, 1.0) * (-(i as f32) / R / 0.0012).exp();
    }
    s.add(at, gain, pan, &v);
}
fn click(s: &mut Synth) {
    knock(s, 0.0, 1.0, 0.0, &[(2350.0, 0.0025), (4300.0, 0.0015), (900.0, 0.004)], 0.8);
    knock(s, (s.seconds * 0.55).min(0.075), 0.55, 0.0, &[(2900.0, 0.002), (5200.0, 0.0012), (1200.0, 0.003)], 0.6);
}
fn tick(s: &mut Synth) {
    knock(s, 0.0, 1.0, 0.0, &[(1850.0, 0.006), (3340.0, 0.004), (5600.0, 0.002)], 0.4);
    s.room(0.12, 0.1);
}
fn keys(s: &mut Synth) {
    let mut t = 0.02;
    while t < s.seconds - 0.06 {
        let (g, pan, k) = (s.rng.range(0.5, 1.0), s.rng.range(-0.35, 0.35), s.rng.range(0.85, 1.2));
        knock(s, t, g, pan, &[(1500.0 * k, 0.004), (3100.0 * k, 0.0025), (320.0 * k, 0.009)], 1.0);
        let up = s.rng.range(0.055, 0.09);
        knock(s, t + up, g * 0.35, pan, &[(2100.0 * k, 0.003), (3900.0 * k, 0.002)], 0.6);
        t += s.rng.range(0.08, 0.17);
        if s.rng.f32() < 0.12 {
            t += s.rng.range(0.15, 0.35);
        }
    }
    s.room(0.2, 0.12);
}
fn shutter(s: &mut Synth) {
    for (at, g, f) in [(0.0, 1.0, 1700.0), (0.035, 0.5, 2600.0), (0.13, 0.8, 1300.0), (0.16, 0.4, 2900.0)] {
        knock(s, at, g, 0.0, &[(f, 0.004), (f * 2.3, 0.002), (f * 0.31, 0.008)], 1.3);
    }
    s.hiss(0.12, |_| Biquad::band(R, 4200.0, 1.5), |t| hill(t - 0.03, 0.05, 0.11));
    s.room(0.2, 0.1);
}
fn beep(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    s.tone(1.0, |t| (TAU * 1000.0 * p * t).sin() * (t / 0.005).min(1.0) * ((d - t) / 0.005).clamp(0.0, 1.0));
}
fn ding(s: &mut Synth) {
    let d = s.seconds;
    for (k, pan) in [(1.0, -0.2), (1.0015, 0.2)] {
        let v = bell(1318.5 * s.pitch * k, d * 0.22, d);
        s.add(0.0, 0.7, pan, &v);
    }
    s.room(1.2, 0.15);
}
fn sparkle(s: &mut Synth) {
    let d = s.seconds;
    const NOTES: [f32; 5] = [0.0, 2.0, 4.0, 7.0, 9.0];
    let count = (d * 14.0).ceil() as usize;
    for i in 0..count {
        let x = i as f32 / count as f32;
        let step = (x * 10.0) as usize + s.rng.index(4);
        let f = 1046.5 * s.pitch * 2f32.powf((NOTES[step % 5] + 12.0 * (step / 5) as f32) / 12.0);
        let (at, g, pan) = (x * d * 0.6 + s.rng.range(0.0, 0.03), s.rng.range(0.15, 0.5) * (1.0 - 0.5 * x), s.rng.range(-0.8, 0.8));
        let v = bell(f, 0.16, 0.8);
        s.add(at, g, pan, &v);
    }
    s.hiss(0.05, |_| Biquad::high(R, 7000.0, 0.7), |t| hill(t, d * 0.3, d * 0.9));
    s.room(1.6, 0.4);
}
fn success(s: &mut Synth) {
    let step = (s.seconds * 0.12).min(0.14);
    for (i, n) in [0.0, 4.0, 7.0, 12.0].into_iter().enumerate().skip(1) {
        let v = bell(523.25 * s.pitch * 2f32.powf(n / 12.0), s.seconds * 0.2, s.seconds);
        s.add((i - 1) as f32 * step, 0.7, 0.0, &v);
    }
    s.room(0.9, 0.18);
}
fn error(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    let mut f = Biquad::low(R, 1500.0, 0.8);
    s.tone(1.0, |t| {
        let (x, f0) = if t < d * 0.45 { (t, 185.0) } else { (t - d * 0.45, 147.0) };
        let on = (x / 0.006).min(1.0) * ((d * 0.36 - x) / 0.012).clamp(0.0, 1.0);
        f.run((1..=9).step_by(2).map(|k| (TAU * f0 * p * k as f32 * t).sin() / k as f32).sum::<f32>()) * on
    });
    s.room(0.2, 0.1);
}
fn coin(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    s.tone(1.0, |t| {
        let (f, g) = if t < 0.075 { (987.8, 1.0) } else { (1318.5, struck(t - 0.075, 0.0005, d * 0.3)) };
        // a square, without the tones that would fold back
        (1..=15).step_by(2).filter(|k| f * p * *k as f32 <= 16000.0).map(|k| (TAU * f * p * k as f32 * t).sin() / k as f32).sum::<f32>() * g
    });
}
fn laser(s: &mut Synth) {
    let (d, p) = (s.seconds, s.pitch);
    for (k, pan) in [(1.0, -0.3), (1.012, 0.3)] {
        let v = glide(d, |t| p * k * (160.0 + 2900.0 * (-9.0 * t / d).exp()), |t| struck(t, 0.001, d * 0.35));
        s.add(0.0, 0.7, pan, &v);
    }
    drive(&mut s.out, 2.2);
    s.room(0.4, 0.2);
}
fn footstep(s: &mut Synth) {
    let mut t = 0.0;
    let mut side = -0.15;
    while t < s.seconds - 0.1 {
        let k = s.rng.range(0.88, 1.12);
        knock(s, t, 0.9 * k, side, &[(95.0 * k, 0.022), (210.0 * k, 0.012), (760.0 * k, 0.004)], 0.5);
        for (after, g, f, long) in [(0.0, 0.8, 900.0, 0.016), (0.07, 0.5, 1700.0, 0.022)] {
            let mut v = s.noise((0.12 * R) as usize);
            sweep(&mut v, |_| Biquad::band(R, f * k, 0.7), |x| struck(x, 0.003, long));
            s.add(t + after, g, side, &v);
        }
        side = -side;
        t += 0.52 / s.pitch.sqrt() * s.rng.range(0.97, 1.03);
    }
    s.room(0.35, 0.18);
}

// ------------------------------------------------------------------------------ backgrounds
fn heartbeat(s: &mut Synth) {
    // a whole number of beats, so that it can go on
    let beats = (s.whole * 1.25 * s.pitch).round().max(1.0);
    let gap = s.whole / beats;
    let mut t = 0.0;
    while t < s.seconds {
        for (after, f, g, d) in [(0.0, 58.0, 1.0, 0.055), (gap.min(0.8) * 0.34, 72.0, 0.65, 0.04)] {
            let v = glide(0.45, |t| f + 45.0 * (-60.0 * t).exp(), |t| struck(t, 0.006, d));
            s.add(t + after + 0.02, g, 0.0, &v);
        }
        t += gap;
    }
    drive(&mut s.out, 1.5);
    s.room(0.3, 0.12);
}
fn rain(s: &mut Synth) {
    let p = s.pitch;
    let gust = s.wander(0.4);
    s.hiss(0.16, |_| Biquad::band(R, 5200.0 * p, 0.35), |t| 0.85 + 0.3 * gust(t));
    s.hiss(0.12, |_| Biquad::band(R, 900.0 * p, 0.5), |t| 0.85 + 0.3 * gust(t));
    s.scatter(140.0, |r| {
        let (f, d) = (r.range(1100.0, 6500.0) * p, r.range(0.0015, 0.007));
        (0.02 + 0.22 * r.f32().powi(5), tone(d * 6.0, |t| (TAU * f * (1.0 + 6.0 * t) * t).sin() * struck(t, 0.0003, d)))
    });
    s.scatter(5.0, |r| {
        let (f, d) = (r.range(500.0, 1300.0) * p, r.range(0.01, 0.025));
        (0.03 + 0.12 * r.f32().powi(2), glide(d * 6.0, |t| f * (1.0 + 9.0 * t), |t| struck(t, 0.001, d)))
    });
    s.room(0.5, 0.12);
}
fn wind(s: &mut Synth) {
    let p = s.pitch;
    let (gust, slow) = (s.wander(0.45), s.wander(0.17));
    let force = |t: f32| {
        let x = ((0.55 * gust(t) + 0.45 * slow(t) - 0.2) / 0.6).clamp(0.0, 1.0);
        0.12 + 0.88 * x * x * (3.0 - 2.0 * x)
    };
    s.hiss(1.0, |t| Biquad::band(R, p * (170.0 + 420.0 * force(t)), 1.3), |t| force(t));
    s.hiss(0.5, |t| Biquad::band(R, p * (450.0 + 900.0 * force(t)), 3.5), |t| force(t).powf(1.8));
    s.hiss(0.12, |t| Biquad::band(R, p * (1800.0 + 2500.0 * force(t)), 0.8), |t| force(t).powi(2));
}
fn waves(s: &mut Synth) {
    let p = s.pitch;
    let count = (s.whole / 7.0 * p).round().max(1.0);
    let gap = s.whole / count;
    let uneven = s.wander(0.5);
    // slowly in, breaking, long hiss back
    let swell = |t: f32| {
        let x = (t / gap).fract();
        let up = (x / 0.38).min(1.0).powi(3);
        let down = if x > 0.38 { (-(x - 0.38) * 4.2).exp() } else { 1.0 };
        let old = if x < 0.38 { (-(x + 0.62) * 4.2).exp() } else { 0.0 };
        (up * down).max(old) * (0.8 + 0.4 * uneven(t))
    };
    s.hiss(0.9, |t| Biquad::low(R, p * (250.0 + 2600.0 * swell(t)), 0.6), |t| 0.12 + swell(t));
    s.hiss(0.35, |t| Biquad::band(R, p * (2500.0 + 3000.0 * swell(t)), 0.6), |t| 0.04 + swell(t).powf(1.5));
    let mut low = s.brown(s.n);
    sweep(&mut low, |_| Biquad::low(R, 120.0, 0.7), |t| 0.3 + swell(t));
    s.add(0.0, 1.0, 0.0, &low);
}
fn stream(s: &mut Synth) {
    let p = s.pitch;
    let flow = s.wander(1.5);
    s.hiss(0.05, |t| Biquad::band(R, p * (700.0 + 500.0 * flow(t)), 0.6), |_| 1.0);
    s.hiss(0.02, |_| Biquad::band(R, 4000.0 * p, 0.6), |t| 0.6 + flow(t));
    // bubbles: short tones that rise
    s.scatter(75.0, |r| {
        let (f, d) = (420.0 * 5.5f32.powf(r.f32()) * p, r.range(0.006, 0.035));
        (0.03 + 0.14 * r.f32().powi(3), glide(d * 5.0, |t| f * (1.0 + 4.0 * t), |t| struck(t, 0.002, d)))
    });
    s.room(0.4, 0.15);
}
fn fire(s: &mut Synth) {
    let p = s.pitch;
    let flare = s.wander(3.0);
    s.hiss(0.35, |t| Biquad::low(R, p * (140.0 + 260.0 * flare(t)), 0.7), |t| 0.5 + 0.8 * flare(t));
    s.hiss(0.03, |_| Biquad::band(R, 2600.0 * p, 0.5), |t| 0.5 + flare(t));
    s.scatter(16.0, |r| {
        let (f, d) = (r.range(900.0, 5500.0) * p, r.range(0.0008, 0.005));
        let mut b = Biquad::band(R, f, 1.4);
        (0.08 + 1.1 * r.f32().powi(5), (0..(d * 7.0 * R) as usize).map(|i| b.run(r.range(-1.0, 1.0)) * (-(i as f32) / R / d).exp()).collect())
    });
    s.room(0.25, 0.08);
}
fn engine(s: &mut Synth) {
    // four cylinders, each a little different
    let turn = 7.0 * s.pitch;
    let cylinder: [f32; 4] = std::array::from_fn(|_| s.rng.range(0.75, 1.1));
    let uneven = s.wander(6.0);
    let mut x = 0.0f32;
    let mut raw = vec![0f32; s.n];
    for (i, v) in raw.iter_mut().enumerate() {
        let t = i as f32 / R;
        x += turn * (0.98 + 0.04 * uneven(t)) / R;
        let k = x * 4.0;
        let (n, f) = (k as usize % 4, k.fract());
        // the pressure of one firing, and the rush of gas after it
        let fired = (f * 9.0).min(1.0) * (-f * 6.0).exp();
        *v = (fired * 2.4 - 0.35 + 0.35 * fired * s.rng.range(-1.0, 1.0)) * cylinder[n];
    }
    let mut mixed = vec![0f32; s.n];
    for (f, q, g) in [(62.0, 1.0, 1.0), (125.0, 2.0, 0.9), (290.0, 3.0, 0.5), (640.0, 3.0, 0.25), (1500.0, 2.0, 0.12)] {
        let mut b = Biquad::band(R, f * s.pitch.powf(0.35), q);
        mixed.iter_mut().zip(&raw).for_each(|(m, r)| *m += g * b.run(*r));
    }
    s.add(0.0, 2.0, 0.0, &mixed);
    drive(&mut s.out, 1.6);
    s.hiss(0.05, |_| Biquad::band(R, 2300.0, 0.6), |_| 1.0);
    s.room(0.25, 0.15);
}
fn birds(s: &mut Synth) {
    let p = s.pitch;
    s.hiss(0.012, |_| Biquad::band(R, 1500.0, 0.3), |_| 1.0);
    // a few birds, each with its own song and place
    let singers = 5;
    for _ in 0..singers {
        let r = &mut s.rng;
        let (f, pan, far) = (r.range(2300.0, 4600.0) * p, r.range(-0.9, 0.9), r.range(0.15, 0.6));
        let song: Vec<(f32, f32, f32, f32)> = (0..3 + r.index(5)).map(|_| (r.range(0.04, 0.16), r.range(0.8, 1.25), r.range(-0.3, 0.3), r.range(0.02, 0.09))).collect();
        let trill = r.range(0.0, 40.0);
        let mut t = r.range(0.0, 3.0);
        while t < s.seconds {
            for (long, start, bend, rest) in &song {
                let v = glide(*long, |x| f * (start + bend * x / long) * (1.0 + 0.03 * (TAU * trill * x).sin()), |x| hill(x, long * 0.3, *long));
                s.add(t, far * 0.5, pan, &v);
                t += long + rest;
            }
            t += s.rng.range(0.8, 4.5);
        }
    }
    s.room(1.3, 0.35);
}
fn crickets(s: &mut Synth) {
    let p = s.pitch;
    s.hiss(0.01, |_| Biquad::band(R, 900.0, 0.3), |_| 1.0);
    for (f, pan, far) in [(4350.0, -0.6, 0.5), (4720.0, 0.7, 0.35), (3950.0, 0.1, 0.18), (5100.0, -0.9, 0.12)] {
        let (gap, late) = (s.rng.range(0.55, 0.85), s.rng.range(0.0, 0.5));
        let v = tone(s.seconds, |t| {
            let x = (t + late) % gap;
            // three or four quick rubs, then a rest
            let n = x * 24.0;
            if n >= 4.0 { 0.0 } else { (TAU * f * p * t).sin() * (PI * n.fract()).sin().powi(2) * (0.6 + 0.13 * n.floor()) }
        });
        s.add(0.0, far, pan, &v);
    }
    s.room(0.6, 0.12);
}
fn ambience(s: &mut Synth) {
    let p = s.pitch;
    let slow = s.wander(0.3);
    s.hiss(0.3, |_| Biquad::low(R, 220.0 * p, 0.6), |t| 0.8 + 0.3 * slow(t));
    s.hiss(0.05, |_| Biquad::band(R, 900.0 * p, 0.4), |t| 0.9 + 0.2 * slow(t));
    s.room(0.8, 0.3);
}
fn drone(s: &mut Synth) {
    let p = s.pitch;
    for (k, pan, g) in [(1.0, 0.0, 1.0), (1.004, -0.7, 0.6), (0.9965, 0.7, 0.6), (1.5, -0.4, 0.35), (2.003, 0.4, 0.3), (0.5, 0.0, 0.8)] {
        let (open, level) = (s.wander(0.25), s.wander(0.35));
        let mut x = s.rng.f32();
        let mut f = Biquad::low(R, 200.0, 1.0);
        let mut i = 0u32;
        let v = tone(s.seconds, |t| {
            x = (x + 55.0 * p * k / R).fract();
            if i % 64 == 0 {
                f.tune(Biquad::low(R, p * (110.0 + 420.0 * open(t).powi(2)), 1.3));
            }
            i += 1;
            f.run(2.0 * x - 1.0) * (0.6 + 0.4 * level(t))
        });
        s.add(0.0, g * 0.4, pan, &v);
    }
    s.room(3.0, 0.4);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn centroid(a: &Audio) -> f32 {
        use rustfft::num_complex::Complex32;
        let n = a.left.len();
        let mut v: Vec<Complex32> = a.left.iter().map(|v| Complex32::new(*v, 0.0)).collect();
        rustfft::FftPlanner::new().plan_fft_forward(n).process(&mut v);
        let (mut sum, mut all) = (0.0, 0.0);
        for (i, c) in v[..n / 2].iter().enumerate() {
            sum += i as f32 * R / n as f32 * c.norm_sqr();
            all += c.norm_sqr();
        }
        sum / all
    }
    #[test]
    fn all_kinds() {
        for (k, words) in ALSO {
            assert!(SOUNDS.iter().any(|s| s.name == *k), "{k}");
            assert!(words.split(' ').all(|w| sound_kind(w).unwrap().name == *k), "{words}: a word stands for two sounds");
        }
        for k in SOUNDS {
            let a = make(k.name, None, 1.0, 1).unwrap();
            assert_eq!(a.left.len(), (k.seconds * R).round() as usize, "{}", k.name);
            let b = make(k.name, None, 1.0, 1).unwrap();
            assert!(a.left == b.left && a.right == b.right, "{} repeats", k.name);
            let all = || a.left.iter().chain(&a.right);
            assert!(all().all(|v| v.is_finite()), "{}", k.name);
            let peak = all().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((0.01..0.76).contains(&peak), "{} peak {peak}", k.name);
            let dc = a.left.iter().sum::<f32>() / a.left.len() as f32;
            assert!(dc.abs() < 0.01, "{} offset {dc}", k.name);
            if k.loops {
                // the step over the seam is no bigger than elsewhere
                let usual = a.left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
                assert!((a.left[0] - a.left[a.left.len() - 1]).abs() <= usual * 1.2 + 1e-4, "{} seam", k.name);
                let l = loudness(&a).unwrap();
                assert!((-40.0..-22.0).contains(&l), "{} {l}", k.name);
            } else {
                assert!(a.left[0].abs() < 0.01 && a.left[a.left.len() - 1].abs() < 0.001, "{} starts and ends in silence", k.name);
            }
        }
    }
    #[test]
    fn they_sound_as_named() {
        let c = |n: &str| centroid(&make(n, None, 1.0, 1).unwrap());
        for (name, lo, hi) in [("hit", 30.0, 300.0), ("rain", 2000.0, 8000.0), ("wind", 200.0, 2500.0), ("engine", 25.0, 500.0), ("crickets", 3000.0, 6000.0), ("beep", 990.0, 1010.0), ("sparkle", 1200.0, 6000.0), ("heartbeat", 40.0, 120.0), ("explosion", 30.0, 600.0)] {
            let f = c(name);
            assert!((lo..hi).contains(&f), "{name}: {f} Hz");
        }
        // a riser gets louder and brighter up to its end
        let a = make("riser", Some(3.0), 1.0, 1).unwrap();
        let part = |i: usize| Audio { rate: RATE, left: a.left[i * 48000..(i + 1) * 48000 - 4000].to_vec(), right: a.right[i * 48000..(i + 1) * 48000 - 4000].to_vec() };
        assert!(loudness(&part(2)).unwrap() > loudness(&part(0)).unwrap() + 8.0 && centroid(&part(2)) > 1.5 * centroid(&part(0)));
        // the whoosh goes from left to right
        let a = make("whoosh", None, 1.0, 1).unwrap();
        let power = |v: &[f32]| v.iter().map(|v| v * v).sum::<f32>();
        let n = a.left.len();
        assert!(power(&a.left[..n / 3]) > 2.0 * power(&a.right[..n / 3]) && power(&a.right[2 * n / 3..]) > 2.0 * power(&a.left[2 * n / 3..]));
    }
    #[test]
    fn any_length_and_wrong_names() {
        for k in SOUNDS {
            for (s, p) in [(0.02, 1.0), (0.1, 10.0), (1.3, 0.1)] {
                let a = make(k.name, Some(s), p, 5).unwrap();
                assert!(a.left.len() == (s * R).round() as usize && a.left.iter().all(|v| v.is_finite()), "{}", k.name);
            }
        }
        let e = |r: Result<Audio>| r.err().unwrap().to_string();
        assert!(e(make("wosh", None, 1.0, 1)).contains("whoosh"));
        assert!(e(make("pop", Some(0.0), 1.0, 1)).contains("seconds"));
        assert_ne!(make("rain", None, 1.0, 1).unwrap().left, make("rain", None, 1.0, 2).unwrap().left);
    }
}
