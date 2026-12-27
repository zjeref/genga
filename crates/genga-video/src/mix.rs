//! The sound of a film: all sound strips, faded, panned, ducked, added up and kept from clipping.

use crate::{
    Audio,
    audio::Kernel,
    loudness::{limit, loudness},
    strips::{MAX_DEPTH, Shots, Source, strip_curve},
};
use genga_core::*;
use rayon::prelude::*;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

const RATE: f64 = 48000.0;
/// -1 dB: the encoders overshoot a little
const CEILING: f32 = 0.891;

/// All SOUND strips (and sound of MOVIE and SCENE strips) of a document between two frames (end
/// exclusive), with volumes, fades, pan, ducking under speech, limited to avoid clipping. 48 kHz.
/// `None` = silent. Sounds that cannot be read are left out with a warning in the log.
pub fn mix(doc: &Doc, start: f32, end: f32) -> Result<Option<Audio>> {
    let (a, warnings) = mix_with(doc, start, end, None)?;
    warnings.iter().for_each(|w| log::warn!("{w}"));
    Ok(a)
}
/// The same with warnings returned, and optionally brought to a loudness in LUFS (-14 for YouTube and
/// Instagram, -23 for television).
pub fn mix_with(doc: &Doc, start: f32, end: f32, target: Option<f32>) -> Result<(Option<Audio>, Vec<String>)> {
    let seconds = (end - start) as f64 / doc.scene.fps.max(1e-3) as f64;
    if seconds > 6.0 * 3600.0 {
        return Err(Error::invalid(format!("{:.1} hours of sound are too much at once; make the film in parts", seconds / 3600.0)));
    }
    let mut c = Collect { shots: Shots::default(), layers: vec![], warnings: vec![] };
    if seconds > 0.0 {
        c.doc(doc, start as f64, (0.0, seconds), &[], false, 0);
    }
    let Collect { layers, mut warnings, .. } = c;
    if layers.is_empty() {
        return Ok((None, warnings));
    }
    let n = (seconds * RATE).round() as usize;
    let (speech, rest): (Vec<Layer>, Vec<Layer>) = layers.into_iter().partition(|l| l.speech);
    let mut out = sum(&speech, n, &[]);
    let duck = if rest.iter().any(|l| l.duck > 0.0) { envelope(&out) } else { vec![] };
    let other = sum(&rest, n, &duck);
    for (a, b) in [(&mut out.left, &other.left), (&mut out.right, &other.right)] {
        a.par_iter_mut().zip(b).for_each(|(a, b)| *a += b);
    }
    if let Some(t) = target {
        if let Some(l) = loudness(&out) {
            let louder = |a: &mut Audio, db: f32| a.left.par_iter_mut().chain(&mut a.right).for_each(|v| *v *= 10f32.powf(db / 20.0));
            // more than +24 dB would mostly bring up noise
            let need = (t.clamp(-60.0, -5.0) - l).min(24.0);
            louder(&mut out, need);
            // what the limiter takes away comes back, but it is not to be driven hard
            let mut test = out.clone();
            limit(&mut test, CEILING);
            let lost = (l + need - loudness(&test).unwrap_or(l + need)).clamp(0.0, 1.5);
            louder(&mut out, lost * 1.3);
        }
    }
    let loudest = out.left.par_iter().chain(&out.right).map(|v| v.abs()).reduce(|| 0.0, f32::max);
    if loudest > CEILING * 4.0 {
        warnings.push(format!("the sound is {:.0} dB too loud and is held down; lower the volume of some strips", 20.0 * (loudest / CEILING).log10()));
    }
    limit(&mut out, CEILING);
    Ok((Some(out), warnings))
}

/// One sound on the time line. Times in seconds of the film.
struct Layer {
    sound: Arc<Audio>,
    /// where it is heard
    from: f64,
    to: f64,
    /// where its strip starts, maybe before `from`
    begin: f64,
    /// seconds of the file at `begin`
    offset: f64,
    pitch: f64,
    repeat: bool,
    volume: Level,
    pan: Level,
    fades: Vec<Fade>,
    /// soften the start or end, where the sound is cut in the middle
    cut: (bool, bool),
    speech: bool,
    duck: f32,
}
#[derive(Clone)]
struct Fade {
    from: f64,
    to: f64,
    fade_in: f64,
    fade_out: f64,
}
impl Fade {
    fn at(&self, t: f64) -> f32 {
        let ramp = |x: f64, len: f64| if len <= 0.0 { 1.0 } else { ((x / len).clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin() as f32 };
        ramp(t - self.from, self.fade_in) * ramp(self.to - t, self.fade_out)
    }
}
enum Level {
    Fixed(f32),
    /// frame at second 0, frames per second
    Curve(FCurve, f64, f64),
}
impl Level {
    fn at(&self, t: f64) -> f32 {
        let v = match self {
            Level::Fixed(v) => *v,
            Level::Curve(c, first, fps) => c.eval((first + t * fps) as f32),
        };
        if v.is_finite() { v } else { 0.0 }
    }
}

struct Collect {
    shots: Shots,
    layers: Vec<Layer>,
    warnings: Vec<String>,
}
impl Collect {
    fn warn(&mut self, strip: &Strip, e: impl std::fmt::Display) {
        let w = format!("strip \"{}\" is silent: {e}", strip.name);
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }
    /// `first`: the document's frame at second `window.0`.
    fn doc(&mut self, doc: &Doc, first: f64, window: (f64, f64), fades: &[Fade], speech_in: bool, depth: usize) {
        let fps = doc.scene.fps.max(1e-3) as f64;
        let zero = first - window.0 * fps;
        for (k, s) in doc.scene.strips.iter().enumerate() {
            let (begin, end) = ((s.frame_start as f64 - zero) / fps, (s.frame_end as f64 - zero) / fps);
            let (from, to) = (begin.max(window.0), end.min(window.1));
            // also leaves out NaN
            if s.mute || !(to > from) {
                continue;
            }
            let fades = |end: f64| -> Vec<Fade> { fades.iter().cloned().chain([Fade { from: begin, to: end, fade_in: s.fade_in as f64 / fps, fade_out: s.fade_out as f64 / fps }]).collect() };
            let level = |field: &str, v: f32| strip_curve(doc, k, field).map_or(Level::Fixed(v), |c| Level::Curve(c.clone(), zero, fps));
            match &s.kind {
                StripKind::Sound { sound, volume, pan, offset, pitch, repeat, duck, speech } => {
                    let a = match load(doc, sound) {
                        Ok(a) => a,
                        Err(e) => {
                            self.warn(s, e);
                            continue;
                        }
                    };
                    let pitch = if pitch.is_finite() { pitch.clamp(0.05, 20.0) as f64 } else { 1.0 };
                    let offset = offset.max(0.0) as f64;
                    let last = if *repeat { end } else { end.min(begin + (a.left.len() as f64 / a.rate as f64 - offset) / pitch) };
                    if last > from {
                        let cut = (offset > 0.0 || begin < from, last >= end);
                        self.layers.push(Layer { from, to: to.min(last), begin, offset, pitch, repeat: *repeat, volume: level("volume", *volume), pan: level("pan", *pan), fades: fades(last), cut, speech: *speech || speech_in, duck: duck.clamp(0.0, 1.0), sound: a });
                    }
                }
                StripKind::Movie { filepath, offset, .. } => match load_file(&doc.resolve_path(filepath)) {
                    Ok(Some(a)) => {
                        let offset = offset.max(0.0) as f64;
                        let last = end.min(begin + a.left.len() as f64 / a.rate as f64 - offset);
                        if last > from {
                            let cut = (offset > 0.0 || begin < from, last >= end);
                            self.layers.push(Layer { from, to: to.min(last), begin, offset, pitch: 1.0, repeat: false, volume: Level::Fixed(1.0), pan: Level::Fixed(0.0), fades: fades(last), cut, speech: speech_in, duck: 0.0, sound: a });
                        }
                    }
                    Ok(None) => {}
                    Err(e) => self.warn(s, e),
                },
                StripKind::Scene { filepath, scene_frame_start } => {
                    if depth >= MAX_DEPTH {
                        self.warn(s, "scenes are nested too deep (does a scene show itself?)");
                        continue;
                    }
                    match self.shots.load(&doc.resolve_path(filepath)) {
                        Ok(d) => {
                            let first = *scene_frame_start as f64 + (from - begin) * d.scene.fps.max(1e-3) as f64;
                            self.doc(&d, first, (from, to), &fades(end), speech_in, depth + 1);
                        }
                        Err(e) => self.warn(s, e),
                    }
                }
                _ => {}
            }
        }
    }
}

impl Layer {
    /// Output sample where it starts, and its samples.
    fn render(&self, total: usize, duck: &[f32]) -> (usize, Audio) {
        let at = ((self.from * RATE).round() as usize).min(total);
        let n = ((self.to * RATE).round() as usize).min(total) - at;
        let (rate, len) = (self.sound.rate as f64, self.sound.left.len());
        let speed = rate * self.pitch / RATE;
        let start = (self.offset + (at as f64 / RATE - self.begin) * self.pitch) * rate;
        let start = if self.repeat { start.rem_euclid(len as f64) } else { start };
        // also when both were dithered or compressed
        let mono = self.sound.left.iter().zip(&self.sound.right).all(|(l, r)| (l - r).abs() < 5e-4);
        let run = |src: &[f32]| -> Vec<f32> {
            if speed != 1.0 {
                return Kernel::new(speed).run(src, start, speed, n, self.repeat);
            }
            // sample for sample
            let first = start.round() as i64;
            let get = |i: i64| if self.repeat { src[i.rem_euclid(len as i64) as usize] } else { usize::try_from(i).ok().and_then(|i| src.get(i)).copied().unwrap_or(0.0) };
            (0..n as i64).map(|i| get(first + i)).collect()
        };
        let left = run(&self.sound.left);
        let right = if mono { left.clone() } else { run(&self.sound.right) };
        let mut a = Audio { rate: RATE as u32, left, right };
        // gains change slowly: computed every 64 samples, straight lines between
        const STEP: usize = 64;
        let gains = |i: usize| {
            let t = (at + i) as f64 / RATE;
            let mut g = self.volume.at(t).clamp(0.0, 100.0);
            self.fades.iter().for_each(|f| g *= f.at(t));
            if self.duck > 0.0 {
                let k = (at + i) / BLOCK;
                let down = duck.get(k).map_or(0.0, |a| a + (duck.get(k + 1).unwrap_or(a) - a) * ((at + i) % BLOCK) as f32 / BLOCK as f32);
                g *= 1.0 - self.duck * down;
            }
            (g, self.pan.at(t).clamp(-1.0, 1.0))
        };
        const SOFT: f64 = 0.003;
        a.left.par_chunks_mut(STEP).zip(a.right.par_chunks_mut(STEP)).with_min_len(64).enumerate().for_each(|(k, (l, r))| {
            let (a, b) = (gains(k * STEP), gains((k + 1) * STEP));
            for (j, (l, r)) in l.iter_mut().zip(r).enumerate() {
                let x = j as f32 / STEP as f32;
                let mut g = a.0 + (b.0 - a.0) * x;
                let pan = a.1 + (b.1 - a.1) * x;
                let t = (at + k * STEP + j) as f64 / RATE;
                if self.cut.0 && t - self.from < SOFT {
                    g *= ((t - self.from) / SOFT).max(0.0) as f32;
                }
                if self.cut.1 && self.to - t < SOFT {
                    g *= ((self.to - t) / SOFT).max(0.0) as f32;
                }
                let (mut p, mut q) = (*l * g, *r * g);
                if pan != 0.0 && mono {
                    // constant power, 1 in the middle
                    let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                    (p, q) = (p * a.cos() * std::f32::consts::SQRT_2, q * a.sin() * std::f32::consts::SQRT_2);
                } else if pan != 0.0 {
                    // the far side moves over to the near one
                    let a = pan.abs() * std::f32::consts::FRAC_PI_2;
                    (p, q) = if pan > 0.0 { (p * a.cos(), q + p * a.sin()) } else { (p + q * a.sin(), q * a.cos()) };
                }
                (*l, *r) = (p, q);
            }
        });
        (at, a)
    }
}
fn sum(layers: &[Layer], n: usize, duck: &[f32]) -> Audio {
    let mut out = Audio::silence(RATE as u32, n);
    // a few at a time: long films with many sounds would need too much memory otherwise
    for some in layers.chunks(8) {
        for (at, a) in some.par_iter().map(|l| l.render(n, duck)).collect::<Vec<_>>() {
            out.left[at..].iter_mut().zip(a.left).for_each(|(o, v)| *o += v);
            out.right[at..].iter_mut().zip(a.right).for_each(|(o, v)| *o += v);
        }
    }
    out
}

/// 10 ms
const BLOCK: usize = 480;
/// How much music makes room for speech, 0..1 every 10 ms: down just before someone speaks, held over
/// short pauses, slowly up again.
fn envelope(speech: &Audio) -> Vec<f32> {
    let level: Vec<f32> = speech.left.par_chunks(BLOCK).zip(speech.right.par_chunks(BLOCK)).map(|(l, r)| (l.iter().chain(r).map(|v| v * v).sum::<f32>() / (l.len() * 2) as f32).sqrt()).collect();
    let loudest = level.iter().fold(0.0f32, |a, b| a.max(*b));
    if loudest < 1e-4 {
        return vec![0.0; level.len()];
    }
    let speaks = |v: f32| v > (loudest * 0.03).max(0.001);
    const HOLD: usize = 45;
    let (attack, release) = (1.0 / 15.0, 1.0 / 70.0);
    let mut env = vec![0f32; level.len()];
    let (mut hold, mut e) = (0, 0f32);
    for (o, l) in env.iter_mut().zip(&level) {
        hold = if speaks(*l) { HOLD } else { hold.saturating_sub(1) };
        e = if hold > 0 { 1.0 } else { (e - release).max(0.0) };
        *o = e;
    }
    e = 0.0;
    for o in env.iter_mut().rev() {
        e = o.max(e - attack);
        *o = e * e * (3.0 - 2.0 * e);
    }
    env
}

/// Decoded sounds, shared by everything in the process; those unused for longest go first.
static CACHE: Mutex<Vec<(Source, Option<Arc<Audio>>)>> = Mutex::new(vec![]);
/// samples per channel; 8 bytes each
const CACHE_SIZE: usize = 80_000_000;
fn cached(key: Source, load: impl FnOnce() -> Result<Option<Audio>>) -> Result<Option<Arc<Audio>>> {
    {
        let mut c = CACHE.lock().unwrap();
        if let Some(i) = c.iter().position(|h| h.0.same(&key)) {
            let h = c.remove(i);
            let a = h.1.clone();
            c.push(h);
            return Ok(a);
        }
    }
    let a = load()?.map(Arc::new);
    let mut c = CACHE.lock().unwrap();
    c.push((key, a.clone()));
    let size = |c: &[(Source, Option<Arc<Audio>>)]| c.iter().filter_map(|h| h.1.as_ref()).map(|a| a.left.len()).sum::<usize>();
    while c.len() > 1 && size(&c) > CACHE_SIZE {
        c.remove(0);
    }
    Ok(a)
}
/// A Sound datablock, decoded. Kept in memory for the next time.
pub fn load(doc: &Doc, sound: &str) -> Result<Arc<Audio>> {
    let s = doc.sound(sound)?;
    let r = if !s.packed.is_empty() {
        cached(Source::Packed(s.packed.clone()), || Audio::decode(&s.packed).map(Some))
    } else if s.filepath.is_empty() {
        return Err(Error::invalid(format!("sound \"{sound}\" has no file")));
    } else {
        load_file(&doc.resolve_path(&s.filepath))
    };
    r?.ok_or_else(|| Error::invalid(format!("sound \"{sound}\": there is no sound in this file")))
}
/// The sound of a file; `None` for films without any.
fn load_file(path: &Path) -> Result<Option<Arc<Audio>>> {
    cached(Source::file(path)?, || Audio::of_film(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(f: f32, level: f32, seconds: f32, rate: u32) -> Audio {
        let v: Vec<f32> = (0..(rate as f32 * seconds) as usize).map(|i| (i as f32 / rate as f32 * f * std::f32::consts::TAU).sin() * level).collect();
        Audio { rate, left: v.clone(), right: v }
    }
    fn doc(sounds: &[(&str, Audio)], strips: Value) -> Doc {
        let mut d = Doc::empty();
        for (n, a) in sounds {
            d.add_sound(n, Sound { packed: a.to_wav().into(), ..Default::default() });
        }
        d.scene_mut().strips = serde_json::from_value(strips).unwrap();
        d
    }
    /// RMS between two times, in dB
    fn db(v: &[f32], from: f32, to: f32) -> f32 {
        let s = &v[(from * 48000.0) as usize..(to * 48000.0) as usize];
        10.0 * (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).max(1e-12).log10()
    }

    #[test]
    fn places_fades_pan_and_offset() {
        // 24 fps: frame 25 = second 1
        let d = doc(&[("a", tone(440.0, 0.5, 4.0, 48000))], json!([{"type": "SOUND", "name": "a", "sound": "a", "frame_start": 25, "frame_end": 73, "fade_in": 24, "pan": 1.0, "volume": 0.5}]));
        let a = mix(&d, 1.0, 97.0).unwrap().unwrap();
        assert_eq!((a.rate, a.left.len()), (48000, 4 * 48000));
        assert!(a.left[..48000].iter().chain(&a.right[..48000]).chain(&a.right[3 * 48000..]).all(|v| *v == 0.0));
        assert!(db(&a.left, 1.0, 3.0) < -90.0, "all on the right");
        let full = 20.0 * (0.25f32).log10();
        assert!((db(&a.right, 2.1, 2.9) - full).abs() < 0.1, "{} {full}", db(&a.right, 2.1, 2.9));
        // half way through the fade: -3 dB
        assert!((db(&a.right, 1.48, 1.52) - full + 3.0).abs() < 0.3);
        // from the middle: the same as cutting it out of the whole
        let b = mix(&d, 37.0, 61.0).unwrap().unwrap();
        let far = b.right.iter().zip(&a.right[72000..]).skip(200).take(47600).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(far < 1e-4, "{far}");
        assert!(mix(&d, 73.0, 97.0).unwrap().is_none());
        assert!(mix(&Doc::startup(), 1.0, 97.0).unwrap().is_none());
    }
    #[test]
    fn pitch_resampling_and_repeat() {
        let d = doc(&[("a", tone(441.0, 0.5, 1.0, 44100))], json!([{"type": "SOUND", "name": "a", "sound": "a", "frame_start": 1, "frame_end": 97, "pitch": 2.0, "repeat": true}]));
        let a = mix(&d, 1.0, 97.0).unwrap().unwrap();
        // 882 Hz all the way through, no gap where it starts again
        let want: Vec<f32> = (0..4 * 48000).map(|i| (i as f64 / 48000.0 * 882.0 * std::f64::consts::TAU).sin() as f32 * 0.5).collect();
        let far = a.left.iter().zip(&want).take(4 * 48000 - 200).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far < 2e-3, "{far}");
    }
    #[test]
    fn music_makes_room_for_speech() {
        let d = doc(
            &[("music", tone(100.0, 0.4, 8.0, 48000)), ("voice", tone(3000.0, 0.4, 2.0, 48000))],
            json!([{"type": "SOUND", "name": "m", "sound": "music", "frame_start": 1, "frame_end": 193, "duck": 0.75}, {"type": "SOUND", "name": "v", "sound": "voice", "frame_start": 73, "frame_end": 121, "speech": true}]),
        );
        let a = mix(&d, 1.0, 193.0).unwrap().unwrap();
        // the 100 Hz part alone, measured over whole periods
        let music = |t: f32| {
            let s = &a.left[(t * 48000.0) as usize..][..4800];
            let (mut c, mut q) = (0.0, 0.0);
            s.iter().enumerate().for_each(|(i, v)| {
                let w = i as f32 / 480.0 * std::f32::consts::TAU;
                c += v * w.cos();
                q += v * w.sin();
            });
            (c * c + q * q).sqrt() / 2400.0 / 0.4
        };
        let curve: Vec<f32> = (0..79).map(|i| music(i as f32 * 0.1)).collect();
        assert!((curve[25] - 1.0).abs() < 0.02, "{curve:?}");
        assert!((curve[31..50].iter().fold(0.0, |a: f32, b| a.max(*b)) - 0.25).abs() < 0.02, "{curve:?}");
        assert!((curve[65] - 1.0).abs() < 0.02, "{curve:?}");
        assert!(curve[25..32].windows(2).all(|w| w[1] <= w[0] + 0.01) && curve[52..65].windows(2).all(|w| w[1] >= w[0] - 0.01), "{curve:?}");
        assert!(curve[55] < 0.9 && curve[55] > 0.25, "slowly up: {curve:?}");
    }
    #[test]
    fn loud_mixes_stay_below_the_ceiling_and_hit_the_target() {
        let s = |k: i32| json!({"type": "SOUND", "name": format!("s{k}"), "sound": "a", "frame_start": 1, "frame_end": 97, "volume": 1.0});
        let d = doc(&[("a", tone(330.0, 0.9, 4.0, 48000))], json!([s(1), s(2), s(3), s(4), s(5)]));
        let (a, w) = mix_with(&d, 1.0, 97.0, None).unwrap();
        assert!(crate::true_peak(&a.unwrap()) < 0.9);
        assert!(w[0].contains("too loud"), "{w:?}");
        let (a, _) = mix_with(&d, 1.0, 97.0, Some(-20.0)).unwrap();
        assert!((loudness(&a.unwrap()).unwrap() + 20.0).abs() < 0.2);
    }
    #[test]
    fn missing_sounds_and_animated_volume() {
        let mut d = doc(&[("a", tone(440.0, 0.5, 4.0, 48000))], json!([{"type": "SOUND", "name": "a", "sound": "a", "frame_start": 1, "frame_end": 97}, {"type": "SOUND", "name": "b", "sound": "gone", "frame_start": 1, "frame_end": 97}]));
        d.key(Kind::Scene, "", "strips[\"a\"].volume", 1.0, &[0.0], Interpolation::Linear).unwrap();
        d.key(Kind::Scene, "", "strips[\"a\"].volume", 49.0, &[1.0], Interpolation::Linear).unwrap();
        let (a, w) = mix_with(&d, 1.0, 97.0, None).unwrap();
        assert!(w.len() == 1 && w[0].contains("\"b\"") && w[0].contains("gone"), "{w:?}");
        let a = a.unwrap();
        let full = db(&a.left, 2.5, 3.5);
        assert!((db(&a.left, 0.98, 1.02) - full + 6.02).abs() < 0.2);
    }
    #[test]
    fn scenes_bring_their_sound() {
        let dir = std::env::temp_dir().join("genga-mix-test");
        std::fs::create_dir_all(&dir).unwrap();
        let shot = {
            let mut d = doc(&[("a", tone(440.0, 0.5, 9.0, 48000))], json!([{"type": "SOUND", "name": "a", "sound": "a", "frame_start": 1, "frame_end": 300}]));
            d.scene_mut().fps = 30.0;
            d
        };
        file::save(&shot, dir.join("shot.genga")).unwrap();
        let mut d = doc(&[], json!([{"type": "SCENE", "name": "s", "filepath": "shot.genga", "frame_start": 25, "frame_end": 73, "scene_frame_start": 31}, {"type": "SCENE", "name": "me", "filepath": "film.genga", "frame_start": 73, "frame_end": 97, "scene_frame_start": 73}]));
        d.path = Some(dir.join("film.genga"));
        file::save(&d, dir.join("film.genga")).unwrap();
        let (a, w) = mix_with(&d, 1.0, 97.0, None).unwrap();
        let a = a.unwrap();
        assert!(a.left[..48000].iter().all(|v| *v == 0.0) && db(&a.left, 1.1, 2.9) > -10.0);
        assert!(w.iter().any(|w| w.contains("nested too deep")), "{w:?}");
        // second 1 of the film is second 1 of the shot
        let want = (0.5f64 * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
        assert!((a.left[72000] - want).abs() < 1e-3);
    }
}
