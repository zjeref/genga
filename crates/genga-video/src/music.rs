//! Simple music by synthesis: chords, bass, drums and a tune for a mood. It follows the rules that
//! make plain pop and film music pleasant: known chord progressions, close voices, a tune that repeats
//! itself, and layers that come and go every four bars.

use crate::{
    Audio,
    dsp::Biquad,
    limit, loudness,
    synth::{RATE, bell, glide, mix_in, room, struck},
};
use genga_core::{Error, Result, Rng};
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

const R: f32 = RATE as f32;
type Voice = fn(f32, f32, &mut Rng) -> Vec<f32>;

pub struct Mood {
    pub name: &'static str,
    pub help: &'static str,
    pub bpm: f32,
    scale: [u8; 7],
    /// lowest key note, MIDI
    key: u8,
    /// steps of the scale, one chord per bar
    chords: &'static [[u8; 4]],
    /// notes per chord
    rich: usize,
    /// instrument, level
    pad: (Voice, f32),
    comp: (Voice, f32, Comp),
    bass: (Voice, f32, &'static [f32]),
    lead: (Voice, f32),
    /// notes in the tune, 0..1
    busy: f32,
    drums: Drums,
    /// delay of every second eighth, part of an eighth
    swing: f32,
    /// seconds and strength of the room
    room: (f32, f32),
}
/// How the chord instrument plays.
#[derive(Clone, Copy, PartialEq)]
enum Comp {
    Whole,
    /// up and down through the chord in eighths
    Arpeggio,
    /// in sixteenths
    Fast,
    /// on the second half of each beat
    Offbeat,
    /// a syncopated rhythm
    Groove,
}
#[derive(Clone, Copy, PartialEq)]
enum Drums {
    None,
    Pop,
    Soft,
    Lofi,
    Four,
    Taiko,
    Drive,
    Pulse,
}
const MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [u8; 7] = [0, 2, 3, 5, 7, 8, 10];
const DORIAN: [u8; 7] = [0, 2, 3, 5, 7, 9, 10];
const LYDIAN: [u8; 7] = [0, 2, 4, 6, 7, 9, 11];
const HARMONIC: [u8; 7] = [0, 2, 3, 5, 7, 8, 11];
const PHRYGIAN: [u8; 7] = [0, 1, 3, 5, 7, 8, 10];

const LONG: &[f32] = &[0.0];
const HALVES: &[f32] = &[0.0, 2.0];
const EIGHTHS: &[f32] = &[0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5];
const WALK: &[f32] = &[0.0, 1.5, 2.0, 3.5];
const BOUNCE: &[f32] = &[0.0, 1.0, 2.0, 3.0];

/// Everything [`music`] can do.
pub const MOODS: &[Mood] = &[
    Mood { name: "happy", help: "bright pop with claps", bpm: 118.0, scale: MAJOR, key: 48, chords: &[[0, 4, 5, 3], [0, 3, 4, 3], [0, 5, 3, 4]], rich: 3, pad: (pad, 0.35), comp: (pluck, 1.00, Comp::Groove), bass: (bass, 0.9, WALK), lead: (mallet, 0.75), busy: 0.6, drums: Drums::Pop, swing: 0.0, room: (1.0, 0.2) },
    Mood { name: "inspiring", help: "slowly growing, for product films and achievements", bpm: 100.0, scale: MAJOR, key: 50, chords: &[[0, 4, 5, 3], [3, 0, 4, 5], [0, 2, 3, 4]], rich: 3, pad: (strings, 0.5), comp: (piano, 0.8, Comp::Arpeggio), bass: (bass, 0.8, EIGHTHS), lead: (bells, 0.80), busy: 0.35, drums: Drums::Soft, swing: 0.0, room: (1.8, 0.3) },
    Mood { name: "calm", help: "piano and soft pads, no drums", bpm: 72.0, scale: MAJOR, key: 48, chords: &[[0, 3, 0, 4], [0, 5, 3, 4], [3, 0, 4, 0]], rich: 4, pad: (pad, 0.6), comp: (piano, 0.7, Comp::Arpeggio), bass: (sub, 0.42, LONG), lead: (flute, 0.46), busy: 0.25, drums: Drums::None, swing: 0.0, room: (2.6, 0.4) },
    Mood { name: "sad", help: "lonely piano with strings", bpm: 66.0, scale: MINOR, key: 45, chords: &[[0, 5, 2, 6], [0, 3, 5, 4], [0, 6, 5, 4]], rich: 3, pad: (strings, 0.45), comp: (piano, 0.8, Comp::Arpeggio), bass: (sub, 0.48, LONG), lead: (piano, 0.7), busy: 0.3, drums: Drums::None, swing: 0.0, room: (2.4, 0.4) },
    Mood { name: "romantic", help: "warm piano, strings and flute", bpm: 80.0, scale: MAJOR, key: 53, chords: &[[0, 5, 1, 4], [0, 2, 3, 4], [3, 4, 2, 5]], rich: 4, pad: (strings, 0.6), comp: (piano, 0.7, Comp::Arpeggio), bass: (sub, 0.48, HALVES), lead: (flute, 0.45), busy: 0.35, drums: Drums::None, swing: 0.0, room: (2.0, 0.35) },
    Mood { name: "chill", help: "lofi beat with electric piano", bpm: 82.0, scale: DORIAN, key: 50, chords: &[[0, 3, 0, 4], [1, 4, 0, 5], [0, 5, 3, 4]], rich: 4, pad: (pad, 0.25), comp: (epiano, 0.9, Comp::Groove), bass: (sub, 0.77, WALK), lead: (epiano, 0.77), busy: 0.35, drums: Drums::Lofi, swing: 0.3, room: (0.9, 0.2) },
    Mood { name: "playful", help: "marimba and plucked strings, for cartoons", bpm: 126.0, scale: MAJOR, key: 53, chords: &[[0, 3, 4, 0], [0, 5, 1, 4], [0, 0, 3, 4]], rich: 3, pad: (pad, 0.0), comp: (pizzicato, 0.8, Comp::Offbeat), bass: (pizzicato, 1.0, BOUNCE), lead: (mallet, 0.72), busy: 0.75, drums: Drums::Soft, swing: 0.25, room: (0.7, 0.2) },
    Mood { name: "mystery", help: "bells over dark pads", bpm: 84.0, scale: LYDIAN, key: 45, chords: &[[0, 1, 0, 1], [0, 1, 5, 4], [0, 6, 1, 0]], rich: 3, pad: (pad, 0.7), comp: (bells, 0.45, Comp::Arpeggio), bass: (sub, 0.56, LONG), lead: (flute, 0.45), busy: 0.25, drums: Drums::None, swing: 0.0, room: (3.0, 0.5) },
    Mood { name: "tense", help: "ticking pulse, nothing resolves", bpm: 108.0, scale: HARMONIC, key: 43, chords: &[[0, 0, 5, 4], [0, 1, 0, 4], [0, 0, 3, 4]], rich: 3, pad: (strings, 0.50), comp: (pizzicato, 0.84, Comp::Fast), bass: (bass, 0.9, EIGHTHS), lead: (strings, 0.3), busy: 0.15, drums: Drums::Pulse, swing: 0.0, room: (1.6, 0.3) },
    Mood { name: "scary", help: "low drones and uneasy bells", bpm: 60.0, scale: PHRYGIAN, key: 41, chords: &[[0, 1, 0, 6], [0, 0, 1, 0], [0, 5, 1, 0]], rich: 3, pad: (pad, 0.9), comp: (bells, 0.3, Comp::Whole), bass: (sub, 0.80, LONG), lead: (bells, 0.4), busy: 0.2, drums: Drums::None, swing: 0.0, room: (3.5, 0.6) },
    Mood { name: "epic", help: "brass, strings and big drums, for trailers", bpm: 92.0, scale: MINOR, key: 43, chords: &[[0, 5, 2, 6], [0, 5, 6, 0], [0, 3, 5, 6]], rich: 3, pad: (strings, 0.8), comp: (strings, 0.60, Comp::Fast), bass: (bass, 0.9, EIGHTHS), lead: (brass, 0.75), busy: 0.3, drums: Drums::Taiko, swing: 0.0, room: (2.4, 0.4) },
    Mood { name: "action", help: "fast and hard, for chases", bpm: 140.0, scale: MINOR, key: 45, chords: &[[0, 0, 5, 6], [0, 6, 5, 6], [0, 3, 0, 6]], rich: 3, pad: (saws, 0.35), comp: (synth, 0.70, Comp::Fast), bass: (synth_bass, 1.0, EIGHTHS), lead: (brass, 0.70), busy: 0.4, drums: Drums::Drive, swing: 0.0, room: (1.2, 0.2) },
    Mood { name: "retro", help: "synthesizers of the eighties", bpm: 104.0, scale: MINOR, key: 45, chords: &[[0, 5, 2, 6], [5, 6, 0, 0], [0, 2, 6, 5]], rich: 3, pad: (saws, 0.55), comp: (synth, 0.56, Comp::Arpeggio), bass: (synth_bass, 1.0, EIGHTHS), lead: (synth, 0.90), busy: 0.45, drums: Drums::Four, swing: 0.0, room: (1.6, 0.3) },
];

#[derive(Clone, Copy, Debug)]
pub struct MusicOptions {
    /// `None` = what suits the mood, stretched a little so that the end fits
    pub bpm: Option<f32>,
    pub seconds: f32,
    pub seed: u64,
    pub drums: bool,
    /// leave it out under speech
    pub melody: bool,
    /// whole bars without an end, to be repeated
    pub looped: bool,
}
impl Default for MusicOptions {
    fn default() -> Self {
        MusicOptions { bpm: None, seconds: 30.0, seed: 1, drums: true, melody: true, looped: false }
    }
}
pub struct Music {
    pub audio: Audio,
    pub bpm: f32,
    /// seconds at which the bars start; the last one is the final chord
    pub bars: Vec<f32>,
    /// "D minor"
    pub key: String,
    /// one per bar: "Dm", "Bb", ...
    pub chords: Vec<String>,
}

struct Note {
    at: f32,
    long: f32,
    /// MIDI
    pitch: f32,
    gain: f32,
    pan: f32,
    voice: Voice,
    /// how much of it goes into the room
    send: f32,
    drum: bool,
}

/// Other words people use for them.
const ALSO: &[(&str, &str)] = &[
    ("happy", "cheerful upbeat joyful fun pop sunny"), ("inspiring", "uplifting motivational corporate hopeful inspirational"), ("calm", "relaxing relaxed peaceful ambient soft gentle"), ("sad", "melancholic melancholy emotional lonely"),
    ("romantic", "love tender warm"), ("chill", "lofi lo_fi relax jazzy"), ("playful", "funny comedy cute quirky cartoon"), ("mystery", "mysterious magical dreamy wonder"), ("tense", "suspense suspenseful thriller nervous"),
    ("scary", "horror spooky creepy dark"), ("epic", "cinematic heroic trailer battle orchestral"), ("action", "energetic fast chase intense rock"), ("retro", "8bit 8_bit chiptune game arcade"),
];
/// Finds one of [`MOODS`] by its name or a common other word.
pub fn mood(name: &str) -> Result<&'static Mood> {
    let n = name.trim().to_lowercase().replace([' ', '-'], "_");
    let n = ALSO.iter().find(|a| a.1.split(' ').any(|w| w == n)).map_or(&*n, |a| a.0);
    MOODS.iter().find(|m| m.name == n).ok_or_else(|| Error::not_found("mood", name, MOODS.iter().map(|m| m.name)))
}

/// Music for a mood, one of [`MOODS`]. The same options give the same music.
pub fn music(name: &str, o: &MusicOptions) -> Result<Music> {
    let m = mood(name)?;
    if !(1.0..=1200.0).contains(&o.seconds) {
        return Err(Error::invalid(format!("seconds must be 1 to 1200, not {}", o.seconds)));
    }
    if let Some(b) = o.bpm.filter(|b| !(40.0..=220.0).contains(b)) {
        return Err(Error::invalid(format!("bpm must be 40 to 220, not {b}")));
    }
    let mut rng = Rng::new(o.seed.wrapping_mul(7919) + 101);

    // how many bars, and how fast
    let mut bpm = o.bpm.unwrap_or(m.bpm);
    let tail = if o.looped { 0.0 } else { 1.6 };
    let fit = (o.seconds - tail).max(0.0) * bpm / 240.0;
    let mut bars = if o.looped { (fit.round() as usize).max(1) } else { fit as usize };
    if o.bpm.is_none() {
        // the last chord then has about two seconds
        let near = ((o.seconds - if o.looped { 0.0 } else { 2.2 }).max(0.0) * bpm / 240.0).round();
        let exact = 240.0 * near / (o.seconds - if o.looped { 0.0 } else { 2.2 }).max(0.1);
        if near >= 1.0 && (exact / bpm - 1.0).abs() < 0.12 {
            (bpm, bars) = (exact, near as usize);
        }
    }
    let beat = 60.0 / bpm;
    let bar = 4.0 * beat;
    let length = if o.looped { bars as f32 * bar } else { o.seconds };

    // harmony
    let key = m.key + rng.index(5) as u8;
    let first = m.chords[rng.index(m.chords.len())];
    let second = m.chords[rng.index(m.chords.len())];
    let step_of = |b: usize| if b >= bars { 0 } else if b / 4 % 4 == 2 { second[b % 4] } else { first[b % 4] };
    let tone = |step: i32| key as f32 + m.scale[step.rem_euclid(7) as usize] as f32 + 12.0 * step.div_euclid(7) as f32;
    let mut voices: Vec<Vec<f32>> = vec![];
    for b in 0..=bars {
        let rich = if b == bars { 3 } else { m.rich };
        let classes: Vec<f32> = (0..rich as i32).map(|k| tone(step_of(b) as i32 + 2 * k)).collect();
        let v = close(&classes, voices.last().map(|v| &v[..]), key as f32 + 14.0);
        voices.push(v);
    }

    // which layers play: up in steps of four bars, with a pause before the last climb
    let phrases = bars.div_ceil(4).max(1);
    let level = |b: usize| -> f32 {
        let p = b / 4;
        match phrases {
            1 => 0.8,
            2 => [0.6, 1.0][p.min(1)],
            3 => [0.45, 0.75, 1.0][p.min(2)],
            _ if p == 0 && !o.looped => 0.4,
            _ if p == 1 => 0.7,
            _ if p > 3 && p % 6 == 4 && p + 1 < phrases => 0.5,
            _ => 1.0,
        }
    };

    let mut notes: Vec<Note> = vec![];
    let loose = if matches!(m.drums, Drums::Four | Drums::Drive | Drums::Pulse) { 0.0 } else { 0.006 };
    let swing = |x: f32| if (x.fract() - 0.5).abs() < 0.01 { x + 0.5 * m.swing } else if x.fract() > 0.01 { x + 0.12 * m.swing } else { x };
    for b in 0..bars {
        let (t0, now, chord) = (b as f32 * bar, level(b), &voices[b]);
        let root = tone(step_of(b) as i32);
        let mut put = |rng: &mut Rng, voice: Voice, x: f32, long: f32, pitch: f32, gain: f32, pan: f32, send: f32| {
            let at = t0 + swing(x) * beat + rng.range(0.0, loose);
            notes.push(Note { at, long: long * beat, pitch, gain: gain * rng.range(0.9, 1.05), pan, voice, send, drum: false });
        };
        if m.pad.1 > 0.0 {
            for (k, p) in chord.iter().enumerate() {
                put(&mut rng, m.pad.0, 0.0, 4.05, *p, m.pad.1 * 0.30, [-0.6, 0.6, -0.25, 0.25][k % 4], 0.6);
            }
        }
        // the chord instrument
        let (voice, g) = (m.comp.0, m.comp.1 * (0.55 + 0.45 * now));
        let up = |k: usize| chord[k % chord.len()] + 12.0 * (k / chord.len()) as f32;
        match m.comp.2 {
            Comp::Whole => {
                for k in 0..chord.len() {
                    put(&mut rng, voice, k as f32 * 0.5, 3.0, up(k) + 12.0, g * 0.4, 0.3, 1.0);
                }
            }
            Comp::Arpeggio => {
                let shape: [usize; 8] = [[0, 1, 2, 3, 4, 3, 2, 1], [0, 2, 1, 2, 3, 2, 1, 2]][(o.seed % 2) as usize];
                for (i, k) in shape.iter().enumerate() {
                    if now > 0.45 || i % 2 == 0 {
                        put(&mut rng, voice, i as f32 * 0.5, 1.4, up(*k), g * if i == 0 { 0.5 } else { 0.36 }, -0.25 + 0.12 * *k as f32, 0.7);
                    }
                }
            }
            Comp::Fast => {
                for i in 0..16 {
                    let k = [0, 1, 2, 1, 0, 2, 1, 2][i % 8];
                    let g = g * [0.42, 0.2, 0.28, 0.2][i % 4];
                    if now > 0.45 || i % 2 == 0 {
                        put(&mut rng, voice, i as f32 * 0.25, 0.22, up(k), g, 0.35, 0.4);
                    }
                }
            }
            Comp::Offbeat => {
                for i in 0..4 {
                    for (k, p) in chord.iter().enumerate() {
                        put(&mut rng, voice, i as f32 + 0.5, 0.3, *p, g * 0.32, -0.3 + 0.2 * k as f32, 0.4);
                    }
                }
            }
            Comp::Groove => {
                let hits: &[f32] = if b % 2 == 0 { &[0.0, 1.5, 2.5, 3.0] } else { &[0.0, 1.5, 3.0, 3.5] };
                for x in hits.iter().take(if now > 0.45 { 4 } else { 2 }) {
                    for (k, p) in chord.iter().enumerate() {
                        put(&mut rng, voice, *x + 0.012 * k as f32, 1.0, *p, g * if *x == 0.0 { 0.36 } else { 0.27 }, -0.3 + 0.2 * k as f32, 0.5);
                    }
                }
            }
        }
        if now > 0.5 || (m.bass.2.len() == 1 && now > 0.3) {
            for (i, x) in m.bass.2.iter().enumerate() {
                let next = m.bass.2.get(i + 1).copied().unwrap_or(4.0);
                // a fifth now and then, mostly the root
                let p = if m.bass.2.len() == 4 && i == 2 { root + 7.0 } else if m.bass.2.len() == 8 && i == 7 && b % 2 == 1 { tone(step_of(b + 1) as i32 - 1) } else { root };
                let p = p - if key >= 48 { 12.0 } else { 0.0 } - if p - key as f32 > 7.0 { 12.0 } else { 0.0 };
                put(&mut rng, m.bass.0, *x, (next - x) * 0.92, p, m.bass.1 * if i == 0 { 0.62 } else { 0.5 }, 0.0, 0.06);
            }
        }
    }
    if o.melody && m.lead.1 > 0.0 {
        // two ideas of a bar each, in steps of the scale; they come back again and again
        let ideas: Vec<Vec<(f32, i32)>> = (0..4).map(|_| idea(&mut rng, m.busy)).collect();
        let line = key as f32 + if key < 47 { 26.0 } else { 21.0 };
        let mut last = line;
        for b in (0..bars).filter(|b| level(*b) > 0.65) {
            let second = b / 4 % 4 == 2;
            let (which, end) = match b % 4 {
                0 | 2 => (if second { 2 } else { 0 }, false),
                1 => (if second { 3 } else { 1 }, false),
                _ => (if second { 2 } else { 0 }, true),
            };
            let chord = &voices[b];
            let idea = &ideas[which];
            for (i, (x, shape)) in idea.iter().enumerate() {
                if end && *x >= 2.0 {
                    break;
                }
                let next = idea.get(i + 1).map_or(4.0, |n| n.0);
                // on one and three a note of the chord, else one of the scale
                let want = line + 1.75 * *shape as f32 + if b % 4 == 2 { 2.0 } else { 0.0 };
                let strong = x % 2.0 == 0.0;
                let ok = |p: &f32| if strong { chord.iter().any(|c| ((c - p) as i32).rem_euclid(12) == 0) } else { m.scale.contains(&(((*p as i32) - key as i32).rem_euclid(12) as u8)) };
                let far = |p: &f32| (p - want).abs() + if *p == last && i > 0 { 2.5 } else { 0.0 } + 2.0 * ((p - last).abs() - 7.0).max(0.0);
                let p = (-9..=9).map(|d| want.round() + d as f32).filter(ok).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(last);
                last = p;
                let long = if end && i + 1 == idea.iter().filter(|n| n.0 < 2.0).count() { 4.0 - x } else { next - x };
                notes.push(Note { at: b as f32 * bar + swing(*x) * beat + rng.range(0.0, loose), long: long * beat * 0.95, pitch: p, gain: m.lead.1 * if strong { 0.5 } else { 0.43 }, pan: 0.08, voice: m.lead.0, send: 0.8, drum: false });
            }
        }
    }
    let mut kicks = vec![];
    if o.drums {
        for b in 0..bars {
            drums(m.drums, b, bars, level(b), &mut rng, &mut |x: f32, voice: Voice, pitch: f32, gain: f32, pan: f32, send: f32| {
                let at = b as f32 * bar + swing(x) * beat;
                if std::ptr::fn_addr_eq(voice, kick as Voice) {
                    kicks.push(at);
                }
                notes.push(Note { at, long: 0.0, pitch, gain, pan, voice, send, drum: true });
            });
        }
    }
    if !o.looped {
        // the end: one chord that rings out
        let at = bars as f32 * bar;
        let long = (o.seconds - at).max(0.3);
        let mut put = |voice: Voice, pitch: f32, gain: f32, pan: f32, late: f32| notes.push(Note { at: at + late, long: long * 0.75, pitch, gain, pan, voice, send: 0.8, drum: false });
        for (k, p) in voices[bars].iter().enumerate() {
            put(m.pad.0, *p, m.pad.1 * 0.32, [-0.6, 0.6, 0.0][k % 3], 0.0);
            put(m.comp.0, *p, m.comp.1 * 0.42, -0.2 + 0.2 * k as f32, 0.02 * k as f32);
            put(m.comp.0, *p + 12.0, m.comp.1 * 0.25, 0.2, 0.06 + 0.03 * k as f32);
        }
        put(m.bass.0, tone(0) - if key >= 48 { 12.0 } else { 0.0 }, m.bass.1 * 0.62, 0.0, 0.0);
        if o.melody {
            let top = voices[bars].iter().map(|p| (p - key as f32).rem_euclid(12.0)).position(|c| c == 0.0).map_or(tone(0) + 24.0, |k| voices[bars][k] + 12.0);
            put(m.lead.0, top, m.lead.1 * 0.45, 0.05, 0.0);
        }
        if o.drums && m.drums != Drums::None && bars > 0 {
            let (d, g) = if m.drums == Drums::Taiko { (taiko as Voice, 0.9) } else { (kick as Voice, 0.7) };
            notes.push(Note { at, long: 0.0, pitch: 60.0, gain: g, pan: 0.0, voice: d, send: 0.3, drum: true });
            notes.push(Note { at, long: 0.0, pitch: 60.0, gain: 0.3, pan: 0.2, voice: crash, send: 0.4, drum: true });
        }
    }

    // all notes are made side by side, and added up in their order
    let n = (length * R).round() as usize;
    let extra = if o.looped { n.min((4.0 * R) as usize) } else { 0 };
    let new = || Audio::silence(RATE, n + extra);
    let (mut tune, mut beats, mut wet) = (new(), new(), new());
    for (c, some) in notes.chunks(256).enumerate() {
        let made: Vec<Vec<f32>> = some.par_iter().enumerate().map(|(i, x)| (x.voice)(440.0 * 2f32.powf((x.pitch - 69.0) / 12.0), x.long, &mut Rng::new(o.seed ^ ((c * 256 + i) as u64) << 20))).collect();
        for (x, v) in some.iter().zip(&made) {
            let at = (x.at * R) as usize;
            mix_in(if x.drum { &mut beats } else { &mut tune }, at, x.gain, x.pan, v);
            mix_in(&mut wet, at, x.gain * x.send, x.pan * 0.7, v);
        }
    }
    room(&mut wet, m.room.0, 1.0);
    // the bass drum pushes the rest aside for a moment
    let push = match m.drums {
        Drums::Four | Drums::Drive => 0.45,
        Drums::Pop | Drums::Lofi => 0.25,
        _ => 0.0,
    };
    if push > 0.0 {
        for at in &kicks {
            let i = (at * R) as usize;
            let end = (i + (0.35 * R) as usize).min(tune.left.len());
            for j in i..end {
                let t = (j - i) as f32 / R;
                let g = 1.0 - push * (t * 300.0).min(1.0) * (-t / 0.09).exp();
                tune.left[j] *= g;
                tune.right[j] *= g;
            }
        }
    }
    let mut a = tune;
    for (out, d, w) in [(&mut a.left, &beats.left, &wet.left), (&mut a.right, &beats.right, &wet.right)] {
        // the room keeps out of the way of the bass
        let mut cut = Biquad::high(R, 220.0, 0.7);
        out.iter_mut().zip(d).zip(w).for_each(|((o, d), w)| *o += d + m.room.1 * cut.run(*w));
        for i in 0..extra {
            out[i] += out[n + i];
        }
        out.truncate(n);
        if !o.looped {
            let fade = ((o.seconds - bars as f32 * bar) * 0.6 * R) as usize;
            let fade = fade.clamp(1, n);
            (0..fade).for_each(|i| out[n - 1 - i] *= (i as f32 / fade as f32 * PI / 2.0).sin());
        }
    }
    if let Some(l) = loudness(&a) {
        let g = 10f32.powf((-16.0 - l) / 20.0);
        a.left.iter_mut().chain(&mut a.right).for_each(|v| *v *= g);
    }
    limit(&mut a, 0.85);
    let minor = m.scale[2] == 3;
    // written with sharps or flats, as the key asks for
    let names = match (key + if minor { 3 } else { 0 }) % 12 {
        5 | 10 | 3 | 8 | 1 => ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"],
        _ => ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"],
    };
    let chords = (0..bars + if o.looped { 0 } else { 1 })
        .map(|b| {
            let s = step_of(b) as i32;
            let kind = match ((tone(s + 2) - tone(s)) as i32, (tone(s + 4) - tone(s)) as i32) {
                (3, 6) => "dim",
                (3, _) => "m",
                (4, 8) => "aug",
                (2, _) => "sus2",
                _ => "",
            };
            format!("{}{kind}", names[tone(s) as usize % 12])
        })
        .collect();
    Ok(Music { audio: a, bpm, bars: (0..bars + if o.looped { 0 } else { 1 }).map(|b| b as f32 * bar).collect(), key: format!("{} {}", names[key as usize % 12], if minor { "minor" } else { "major" }), chords })
}

/// The notes of a chord in the octave where the voices move least.
fn close(classes: &[f32], last: Option<&[f32]>, middle: f32) -> Vec<f32> {
    let n = classes.len();
    let mut best = (f32::MAX, vec![]);
    for turn in 0..n {
        for octave in -2..=3 {
            let mut v: Vec<f32> = (0..n).map(|k| classes[(k + turn) % n].rem_euclid(12.0) + 60.0).collect();
            for k in 1..n {
                while v[k] <= v[k - 1] {
                    v[k] += 12.0;
                }
            }
            v.iter_mut().for_each(|p| *p += 12.0 * octave as f32);
            let mean = v.iter().sum::<f32>() / n as f32;
            let moved = last.map_or(0.0, |l| v.iter().zip(l).map(|(a, b)| (a - b).abs()).sum::<f32>() / n as f32);
            let cost = moved + 0.5 * (mean - middle - 3.0).abs() + if v[0] < 47.0 { 6.0 } else { 0.0 };
            if cost < best.0 {
                best = (cost, v);
            }
        }
    }
    best.1
}
/// A bar of a tune: beats, and steps up or down from the middle.
fn idea(rng: &mut Rng, busy: f32) -> Vec<(f32, i32)> {
    const RHYTHMS: [&[f32]; 9] = [&[0.0, 3.0], &[0.0, 2.0], &[0.0, 2.0, 3.0], &[0.0, 1.5, 2.0], &[0.0, 1.0, 2.0, 3.0], &[0.0, 1.5, 2.0, 3.0], &[0.0, 0.5, 1.0, 2.0, 3.0], &[0.0, 0.5, 1.0, 1.5, 2.0, 3.0], &[0.0, 0.5, 1.0, 2.0, 2.5, 3.0]];
    let at = busy * 7.0 + rng.range(-1.0, 1.6);
    let r = RHYTHMS[(at.max(0.0) as usize).min(8)];
    let mut h = rng.index(4) as i32 - 1;
    let mut way = if h > 0 { -1 } else { 1 };
    r.iter()
        .enumerate()
        .map(|(i, x)| {
            if i > 0 {
                // mostly steps, a jump now and then; after a jump back the other way
                let far = [1, 1, 1, 2, 3][rng.index(5)];
                h += way * far;
                if far > 2 || h >= 4 || h <= -3 || rng.f32() < 0.3 {
                    way = -way;
                }
            }
            (*x, h)
        })
        .collect()
}

fn drums(kind: Drums, b: usize, bars: usize, level: f32, rng: &mut Rng, hit: &mut dyn FnMut(f32, Voice, f32, f32, f32, f32)) {
    if level < 0.45 || kind == Drums::None {
        return;
    }
    let full = level > 0.65;
    let last = b % 4 == 3;
    let fresh = b % 4 == 0 && b > 0 && level > 0.9;
    if fresh && !matches!(kind, Drums::Lofi | Drums::Pulse | Drums::Soft) {
        hit(0.0, crash, 60.0, 0.28, 0.3, 0.4);
    }
    // fills before the next four bars
    let fill = last && full && b + 1 < bars;
    match kind {
        Drums::None => {}
        Drums::Pop => {
            for x in [0.0, 2.0, 2.5] {
                hit(x, kick, 60.0, 0.75, 0.0, 0.03);
            }
            for x in [1.0, 3.0] {
                if full {
                    hit(x, clap, 60.0, 0.45, 0.0, 0.25);
                    hit(x, snare, 60.0, 0.3, 0.0, 0.15);
                }
            }
            for i in 0..8 {
                hit(i as f32 * 0.5, hat, 60.0, if i % 2 == 1 { 0.2 } else { 0.13 }, 0.3, 0.05);
            }
            if fill {
                for (i, x) in [3.25, 3.5, 3.75].iter().enumerate() {
                    hit(*x, snare, 62.0, 0.25 + 0.08 * i as f32, 0.0, 0.2);
                }
            }
        }
        Drums::Soft => {
            for i in 0..16 {
                hit(i as f32 * 0.25, shaker, 60.0, [0.16, 0.06, 0.1, 0.07][i % 4], -0.35, 0.1);
            }
            hit(0.0, kick, 57.0, 0.5, 0.0, 0.05);
            if full {
                hit(2.0, kick, 57.0, 0.42, 0.0, 0.05);
                hit(1.0, rim, 60.0, 0.2, 0.25, 0.3);
                hit(3.0, rim, 60.0, 0.22, 0.25, 0.3);
            }
        }
        Drums::Lofi => {
            for x in [0.0, 1.75, 2.5] {
                if full || x == 0.0 {
                    hit(x, kick, 58.0, 0.7, 0.0, 0.03);
                }
            }
            for x in [1.0, 3.0] {
                hit(x, snare, 57.0, 0.36, 0.05, 0.2);
            }
            for i in 0..8 {
                hit(i as f32 * 0.5, hat, 57.0, [0.13, 0.07, 0.11, 0.08][i % 4] * rng.range(0.8, 1.2), 0.25, 0.05);
            }
        }
        Drums::Four => {
            for x in 0..4 {
                hit(x as f32, kick, 60.0, 0.75, 0.0, 0.02);
                hit(x as f32 + 0.5, hat, 60.0, 0.2, 0.2, 0.05);
            }
            if full {
                for x in [1.0, 3.0] {
                    hit(x, snare, 60.0, 0.5, 0.0, 0.6);
                    hit(x, clap, 60.0, 0.25, 0.0, 0.5);
                }
                for i in 0..16 {
                    hit(i as f32 * 0.25, hat, 64.0, 0.07, -0.25, 0.05);
                }
            }
            if fill {
                for (i, x) in [3.0, 3.25, 3.5, 3.75].iter().enumerate() {
                    hit(*x, taiko, 72.0 - 3.0 * i as f32, 0.4, -0.4 + 0.27 * i as f32, 0.4);
                }
            }
        }
        Drums::Taiko => {
            let hits: &[(f32, f32)] = if full { &[(0.0, 1.0), (1.5, 0.6), (2.0, 0.85), (3.0, 0.6), (3.5, 0.7)] } else { &[(0.0, 0.8), (2.0, 0.5)] };
            for (x, g) in hits {
                hit(*x, taiko, 60.0, 0.75 * g, -0.1, 0.5);
            }
            if full {
                for x in [1.0, 2.5, 2.75] {
                    hit(x, taiko, 67.0, 0.3, 0.35, 0.5);
                }
            }
            if fill {
                for i in 0..8 {
                    hit(2.0 + i as f32 * 0.25, taiko, 65.0 - i as f32, 0.22 + 0.05 * i as f32, 0.2, 0.5);
                }
            }
        }
        Drums::Drive => {
            for x in [0.0f32, 0.75, 1.5, 2.0, 2.75, 3.25] {
                if full || x.fract() == 0.0 {
                    hit(x, kick, 61.0, 0.72, 0.0, 0.02);
                }
            }
            for x in [1.0, 3.0] {
                hit(x, snare, 61.0, 0.55, 0.0, 0.2);
            }
            for i in 0..16 {
                hit(i as f32 * 0.25, hat, 62.0, [0.18, 0.07, 0.13, 0.07][i % 4], 0.25, 0.03);
            }
            if fill {
                for i in 0..4 {
                    hit(3.0 + i as f32 * 0.25, snare, 60.0, 0.3 + 0.07 * i as f32, 0.0, 0.2);
                }
            }
        }
        Drums::Pulse => {
            for i in 0..8 {
                hit(i as f32 * 0.5, rim, 66.0, if i % 2 == 0 { 0.2 } else { 0.1 }, 0.3, 0.3);
            }
            hit(0.0, taiko, 57.0, 0.55, 0.0, 0.4);
            if full {
                hit(2.75, taiko, 57.0, 0.35, 0.0, 0.4);
                hit(3.0, taiko, 57.0, 0.45, 0.0, 0.4);
            }
        }
    }
}

// ------------------------------------------------------------------------------ instruments
// frequency, seconds held -> samples, with the time to die away

fn play(seconds: f32, mut f: impl FnMut(usize, f32) -> f32) -> Vec<f32> {
    (0..(seconds * R) as usize).map(|i| f(i, i as f32 / R)).collect()
}
/// Attack, hold, release.
fn held(t: f32, attack: f32, long: f32, release: f32) -> f32 {
    let up = (t / attack).min(1.0);
    let down = ((long + release - t) / release).clamp(0.0, 1.0);
    let s = |x: f32| x * x * (3.0 - 2.0 * x);
    s(up) * s(down)
}
/// A saw without the tones that would fold back (PolyBLEP).
fn saw(x: f32, dx: f32) -> f32 {
    let mut v = 2.0 * x - 1.0;
    if x < dx {
        let t = x / dx;
        v -= t + t - t * t - 1.0;
    } else if x > 1.0 - dx {
        let t = (x - 1.0) / dx;
        v -= t * t + t + t + 1.0;
    }
    v
}
/// Several saws slightly out of tune, through a low pass that may move.
fn ensemble(f: f32, seconds: f32, spread: f32, count: usize, vibrato: f32, rng: &mut Rng, cut: impl Fn(f32) -> f32, level: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut x: Vec<(f32, f32)> = (0..count).map(|k| (rng.f32(), f * (1.0 + spread * (2.0 * k as f32 / (count.max(2) - 1) as f32 - 1.0)))).collect();
    let phase = rng.f32();
    let mut low = [Biquad::low(R, cut(0.0), 0.6), Biquad::low(R, cut(0.0), 0.8)];
    let gain = 1.0 / (count as f32).sqrt();
    let mut bend = 1.0;
    play(seconds, |i, t| {
        if i % 32 == 0 {
            let c = cut(t).min(17000.0);
            low[0].tune(Biquad::low(R, c, 0.6));
            low[1].tune(Biquad::low(R, c, 0.8));
            bend = 1.0 + vibrato * (TAU * (5.2 * t + phase)).sin() * (t * 2.0).min(1.0);
        }
        let mut v = 0.0;
        for (x, f) in &mut x {
            let dx = *f * bend / R;
            *x += dx;
            if *x >= 1.0 {
                *x -= 1.0;
            }
            v += saw(*x, dx);
        }
        let v = low[0].run(v * gain);
        low[1].run(v) * level(t)
    })
}
fn pad(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    ensemble(f, long + 0.9, 0.0045, 4, 0.0, rng, |t| 500.0 + 1.2 * f + 350.0 * (t * 0.9).sin(), |t| 0.8 * held(t, 0.45f32.min(long * 0.5), long, 0.9))
}
fn saws(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    ensemble(f, long + 0.4, 0.007, 5, 0.0, rng, |t| 1800.0 + 900.0 * (t * 1.3).sin(), |t| 0.6 * held(t, 0.03, long, 0.4))
}
fn strings(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    let short = long < 0.35;
    let (a, r) = if short { (0.012, 0.16) } else { (0.16f32.min(long * 0.4), 0.45) };
    ensemble(f, long + r, 0.0035, 4, 0.0035, rng, |_| if short { 3400.0 } else { 2300.0 + f }, move |t| 0.62 * held(t, a, long, r))
}
fn brass(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    ensemble(f, long + 0.25, 0.0025, 3, 0.002, rng, |t| f * (1.5 + 5.5 * (1.0 - (-t / 0.09).exp()) * (0.55 + 0.45 * (-t / 0.5).exp())), |t| 0.75 * held(t, 0.05, long, 0.25))
}
fn synth(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    ensemble(f, long + 0.25, 0.0035, 2, if long > 0.6 { 0.003 } else { 0.0 }, rng, |t| 900.0 + f + 3800.0 * (-t / 0.18).exp(), |t| 0.7 * held(t, 0.006, long, 0.25) * (0.55 + 0.45 * (-t / 0.35).exp()))
}
fn synth_bass(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    let low = glide(long + 0.08, |_| f, |t| 0.6 * held(t, 0.005, long, 0.08));
    let mut v = ensemble(f, long + 0.08, 0.002, 2, 0.0, rng, |t| 180.0 + 1700.0 * (-t / 0.1).exp(), |t| 0.7 * held(t, 0.004, long, 0.08));
    v.iter_mut().zip(low).for_each(|(v, l)| *v = ((*v + l) * 1.2).tanh() * 0.85);
    v
}
fn bass(f: f32, long: f32, _: &mut Rng) -> Vec<f32> {
    // a finger on a string: round, with a little growl at the start
    let long = long.min(2.5);
    play(long + 0.1, |_, t| {
        let bite = (-t / 0.07).exp();
        let x = TAU * f * t;
        (x.sin() + (0.32 + 0.3 * bite) * (2.0 * x).sin() + (0.12 + 0.25 * bite) * (3.0 * x).sin() + 0.15 * bite * (5.0 * x).sin()) * 0.6 * held(t, 0.007, long, 0.1) * (0.45 + 0.55 * (-t / 0.7).exp())
    })
}
fn sub(f: f32, long: f32, _: &mut Rng) -> Vec<f32> {
    play(long + 0.25, |_, t| {
        let x = TAU * f * t;
        (x.sin() + 0.18 * (2.0 * x).sin() + 0.05 * (3.0 * x).sin()) * 0.75 * held(t, 0.03, long, 0.25)
    })
}
fn piano(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    // low strings ring long, high ones shortly; the damper falls at the end of the note
    let ring = (2.6 * (220.0 / f).powf(0.55)).clamp(0.35, 4.5);
    let long = long.max(0.4) + 0.5;
    let seconds = (long + 0.35).min(ring * 4.0);
    let parts: Vec<(f32, f32, f32, f32)> = (1..=12)
        .map(|k| k as f32)
        .map(|k| (f * k * (1.0 + 0.0004 * k * k).sqrt(), k))
        .take_while(|(fk, _)| *fk < 9000.0)
        .map(|(fk, k)| (fk, (-0.42 * (k - 1.0)).exp() * if k == 7.0 { 0.3 } else { 1.0 }, ring / (1.0 + 0.35 * (k - 1.0)), rng.range(0.0008, 0.0016)))
        .collect();
    let mut knock = Biquad::low(R, 900.0, 0.7);
    let mut v = play(seconds, |_, t| {
        // two strings a hair apart
        parts.iter().map(|(f, g, d, off)| g * ((TAU * f * t).sin() + 0.6 * (TAU * f * (1.0 + off) * t).sin()) * (0.65 * (-t / (0.28 * d)).exp() + 0.35 * (-t / d).exp())).sum::<f32>() * 0.42 * (t * 450.0).min(1.0) * ((long + 0.35 - t) / 0.35).clamp(0.0, 1.0)
    });
    for (i, v) in v.iter_mut().enumerate().take(2400) {
        *v += knock.run(rng.range(-0.35, 0.35)) * (-(i as f32) / R / 0.008).exp();
    }
    v
}
fn epiano(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    let long = long.max(0.5) + 0.2;
    let wave = rng.f32();
    play(long + 0.3, |_, t| {
        let x = TAU * f * t;
        let body = (x + 1.1 * (-t / 0.9).exp() * x.sin()).sin();
        let tine = (x + 0.35 * (-t / 0.12).exp() * (14.0 * x).sin()).sin();
        (0.65 * body + 0.35 * tine) * (-t / 1.4).exp() * (t * 500.0).min(1.0) * (1.0 + 0.14 * (TAU * (4.6 * t + wave)).sin()) * 0.7 * ((long + 0.3 - t) / 0.3).clamp(0.0, 1.0)
    })
}
/// Karplus and Strong: a short noise running round a delay as long as one swing of the string.
fn string(f: f32, seconds: f32, bright: f32, ring: f32, rng: &mut Rng) -> Vec<f32> {
    let period = R / f - 0.5;
    let n = (period as usize).max(2);
    let frac = period - n as f32;
    let mut soft = Biquad::low(R, bright, 0.7);
    let mut line: Vec<f32> = (0..n + 1).map(|_| soft.run(rng.range(-1.0, 1.0))).collect();
    let mean = line.iter().sum::<f32>() / line.len() as f32;
    let top = line.iter().fold(1e-6f32, |a, v| a.max((v - mean).abs()));
    line.iter_mut().for_each(|v| *v = (*v - mean) / top);
    let keep = 10f32.powf(-3.0 / (f * ring));
    let (mut i, mut last) = (0, 0.0);
    play(seconds, |_, t| {
        let j = if i + 1 == line.len() { 0 } else { i + 1 };
        let v = line[i] * frac + line[j] * (1.0 - frac);
        line[i] = 0.5 * (v + last) * keep;
        last = v;
        i = j;
        v * ((seconds - t) / 0.06).min(1.0) * (t * 1500.0).min(1.0) * 1.6
    })
}
fn pluck(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    string(f, long.max(0.5) + 0.5, 3500.0, 1.8, rng)
}
fn pizzicato(f: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    string(f, 0.55, 2200.0, 0.42, rng)
}
fn mallet(f: f32, _: f32, _: &mut Rng) -> Vec<f32> {
    let d = (0.42 * (440.0 / f).powf(0.5)).clamp(0.12, 0.8);
    play(d * 4.0, |_, t| {
        let x = TAU * f * t;
        (x.sin() * (-t / d).exp() + 0.35 * (3.93 * x).sin() * (-t / (0.16 * d)).exp() + 0.12 * (9.2 * x).sin() * (-t / (0.05 * d)).exp()) * (t * 900.0).min(1.0) * 0.85 * ((4.0 * d - t) * 30.0).min(1.0)
    })
}
fn bells(f: f32, long: f32, _: &mut Rng) -> Vec<f32> {
    let s = (long + 1.0).min(3.0);
    let mut v = bell(f, 0.8, s);
    let n = v.len();
    (0..n.min(4800)).for_each(|i| v[n - 1 - i] *= i as f32 / 4800.0);
    v
}
fn flute(f: f32, long: f32, rng: &mut Rng) -> Vec<f32> {
    let mut air = Biquad::band(R, f * 2.0, 1.2);
    let mut x = 0.0f32;
    play(long + 0.18, |_, t| {
        x = (x + f * (1.0 + 0.006 * (TAU * 5.0 * t).sin() * ((t - 0.25) * 2.5).clamp(0.0, 1.0)) / R).fract();
        let p = TAU * x;
        let breath = air.run(rng.range(-1.0, 1.0)) * (0.07 + 0.25 * (-t / 0.05).exp());
        (p.sin() + 0.22 * (2.0 * p).sin() + 0.08 * (3.0 * p).sin() + breath) * held(t, 0.07, long, 0.18) * 0.62
    })
}
fn kick(f: f32, _: f32, _: &mut Rng) -> Vec<f32> {
    let k = f / 261.6;
    let mut v = glide(0.42, |t| k * (47.0 + 110.0 * (-t / 0.028).exp()), |t| struck(t, 0.0012, 0.12) * ((0.42 - t) * 40.0).min(1.0));
    v.iter_mut().for_each(|v| *v = (1.5 * *v).tanh());
    v
}
fn snare(f: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let k = f / 261.6;
    let (mut wires, mut low) = (Biquad::high(R, 1700.0 * k, 0.7), Biquad::low(R, 9000.0 * k, 0.7));
    play(0.3, |_, t| {
        let skin = (TAU * 185.0 * k * t).sin() * struck(t, 0.0007, 0.045) + 0.5 * (TAU * 331.0 * k * t).sin() * struck(t, 0.0007, 0.03);
        (0.7 * skin + 0.75 * low.run(wires.run(rng.range(-1.0, 1.0))) * struck(t, 0.0008, 0.065)) * ((0.3 - t) * 30.0).min(1.0)
    })
}
fn clap(_: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let mut b = Biquad::band(R, 1300.0, 0.9);
    play(0.3, |_, t| {
        // several hands
        let e = [0.0, 0.011, 0.021].iter().map(|a| struck(t - a, 0.0004, 0.004)).sum::<f32>() + struck(t - 0.03, 0.0005, 0.055);
        b.run(rng.range(-1.0, 1.0)) * e * 1.5 * ((0.3 - t) * 30.0).min(1.0)
    })
}
fn hat(f: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let k = f / 261.6;
    let (mut a, mut b) = (Biquad::high(R, 7000.0 * k, 0.8), Biquad::band(R, 10500.0, 0.8));
    play(0.12, |_, t| b.run(a.run(rng.range(-1.0, 1.0))) * struck(t, 0.0004, 0.022) * 1.6)
}
fn shaker(_: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let mut b = Biquad::band(R, 6500.0, 0.9);
    play(0.11, |_, t| b.run(rng.range(-1.0, 1.0)) * held(t, 0.018, 0.018, 0.06))
}
fn rim(f: f32, _: f32, _: &mut Rng) -> Vec<f32> {
    let k = f / 261.6;
    play(0.08, |_, t| ((TAU * 1720.0 * k * t).sin() + 0.6 * (TAU * 820.0 * k * t).sin()) * struck(t, 0.0003, 0.009))
}
fn taiko(f: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let k = f / 261.6;
    let mut skin = Biquad::low(R, 600.0 * k, 0.8);
    let low = glide(1.1, |t| k * (62.0 + 45.0 * (-t / 0.04).exp()), |t| struck(t, 0.002, 0.24));
    let high = glide(1.1, |t| k * (118.0 + 40.0 * (-t / 0.03).exp()), |t| 0.5 * struck(t, 0.002, 0.11));
    play(1.1, |i, t| ((low[i.min(low.len() - 1)] + high[i.min(high.len() - 1)] + 1.3 * skin.run(rng.range(-1.0, 1.0)) * struck(t, 0.001, 0.02)) * 1.3).tanh() * ((1.1 - t) * 10.0).min(1.0))
}
fn crash(_: f32, _: f32, rng: &mut Rng) -> Vec<f32> {
    let (mut a, mut b) = (Biquad::high(R, 3500.0, 0.7), Biquad::low(R, 12000.0, 0.7));
    play(2.0, |_, t| b.run(a.run(rng.range(-1.0, 1.0))) * struck(t, 0.002, 0.45) * ((2.0 - t) * 4.0).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze;
    #[test]
    fn every_mood() {
        assert!(ALSO.iter().all(|(m, words)| words.split(' ').all(|w| mood(w).unwrap().name == *m)));
        for m in MOODS {
            let o = MusicOptions { seconds: 12.0, ..Default::default() };
            let a = music(m.name, &o).unwrap();
            assert_eq!(a.audio.left.len(), 576000, "{}", m.name);
            assert!((a.bpm / m.bpm - 1.0).abs() < 0.13 && a.chords.len() == a.bars.len(), "{} {}", m.name, a.bpm);
            assert!(a.key.starts_with(a.chords.last().unwrap().trim_end_matches('m')), "{} ends at home", m.name);
            let l = loudness(&a.audio).unwrap();
            assert!((-18.0..-15.0).contains(&l), "{} {l} LUFS", m.name);
            assert!(a.audio.left.iter().chain(&a.audio.right).all(|v| v.is_finite() && v.abs() <= 0.86));
            assert!(a.audio.left[575_900..].iter().all(|v| v.abs() < 0.01), "{} rings out", m.name);
            let b = music(m.name, &o).unwrap();
            assert!(a.audio.left == b.audio.left, "{} repeats", m.name);
        }
    }
    #[test]
    fn the_beat_is_where_it_says() {
        for (mood, bpm) in [("retro", 104.0), ("action", 140.0), ("happy", 120.0)] {
            let m = music(mood, &MusicOptions { seconds: 24.0, bpm: Some(bpm), ..Default::default() }).unwrap();
            let r = analyze(&m.audio);
            let found = r.tempo.unwrap();
            assert!([1.0, 2.0, 0.5].iter().any(|k| (found * k / bpm - 1.0).abs() < 0.01), "{mood} {bpm}: heard {found}");
            assert_eq!(m.bars[1], 240.0 / bpm);
        }
    }
    #[test]
    fn options() {
        let of = |o: MusicOptions| music("happy", &o).unwrap();
        let base = MusicOptions { seconds: 8.0, ..Default::default() };
        let all = of(base);
        assert!(of(MusicOptions { drums: false, ..base }).audio.left != all.audio.left);
        assert!(of(MusicOptions { melody: false, ..base }).audio.left != all.audio.left);
        assert!(of(MusicOptions { seed: 2, ..base }).audio.left != all.audio.left);
        // whole bars, and no step at the seam
        let l = of(MusicOptions { looped: true, bpm: Some(120.0), ..base });
        assert_eq!((l.audio.left.len(), l.bars.len()), (384000, 4));
        assert!((l.audio.left[0] - l.audio.left[383999]).abs() < 0.1);
        // a short one is a single chord
        let s = of(MusicOptions { seconds: 2.0, ..base });
        assert!(s.bars == [0.0] && s.audio.left.len() == 96000);
        assert!(music("hapy", &base).err().unwrap().to_string().contains("happy"));
        assert!(music("happy", &MusicOptions { bpm: Some(5.0), ..base }).is_err());
    }
}
