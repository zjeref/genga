//! `sound.*`

use super::*;
use genga_video::{Audio, Band, MusicOptions};

pub(super) fn register(r: &mut Registry) {
    r.op("sound.add", add);
    r.op("sound.info", info).read_only();
    r.op("sound.make", make);
    r.op("sound.music", music);
    r.op("sound.animate", animate);
}

/// `true`, or how much: 0..1.
#[derive(Clone, Copy, Deserialize)]
#[serde(untagged, expecting = "expected true, false or a number from 0 to 1")]
enum Duck {
    On(bool),
    By(f32),
}
impl Duck {
    fn amount(self) -> Result<f32> {
        match self {
            Duck::On(b) => Ok(if b { 0.75 } else { 0.0 }),
            Duck::By(v) if (0.0..=1.0).contains(&v) => Ok(v),
            Duck::By(v) => Err(Error::invalid(format!("duck must be 0 to 1, not {v}; 0.75 makes good room for speech"))),
        }
    }
}
impl JsonSchema for Duck {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Duck".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": ["boolean", "number"], "description": "make room for speech: true, or how much, 0..1" })
    }
}

/// Put a sound file on the time line: WAV, MP3, OGG, FLAC, M4A, Opus or the sound of a video. It is
/// packed into the document unless it is big or `link` is set. Say `speech` for voices and `duck` for
/// music, then the music steps back while somebody speaks.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// the file
    path: Option<String>,
    /// a sound that is in the document already
    sound: Option<String>,
    /// where it starts; default: the start of the film
    frame: Option<f32>,
    /// first frame without it; default: as long as the sound is
    frame_end: Option<f32>,
    /// 1 = as recorded
    volume: Option<f32>,
    /// seconds of the file to skip
    offset: Option<f32>,
    /// frames
    fade_in: Option<f32>,
    /// frames
    fade_out: Option<f32>,
    /// over and over, to `frame_end` or the end of the film
    repeat: Option<bool>,
    /// somebody speaks: other sounds with `duck` get quieter meanwhile
    speech: Option<bool>,
    duck: Option<Duck>,
    /// -1 left .. 1 right
    pan: Option<f32>,
    /// speed and pitch, 2 = an octave higher and twice as fast
    pitch: Option<f32>,
    /// keep only the path, do not pack the file
    link: Option<bool>,
    channel: Option<u32>,
    name: Option<String>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let sound = match (&p.path, &p.sound) {
        (None, Some(n)) => s.doc.sound(n).map(|_| n.clone())?,
        (Some(f), None) => add_file(s, f, p.link)?,
        _ => return Err(Error::invalid("give \"path\" (a file) or \"sound\" (one of the document)")),
    };
    let audio = genga_video::load(&s.doc, &sound)?;
    let offset = p.offset.unwrap_or(0.0);
    if !(0.0..audio.seconds().max(1e-3)).contains(&offset) {
        return Err(Error::invalid(format!("offset is {offset} s, but the sound has only {:.2} s", audio.seconds())));
    }
    place(s, &sound, &audio, p.name.unwrap_or_else(|| sound.clone()), Play {
        frame: p.frame, frame_end: p.frame_end, until: None, volume: p.volume, offset, fade_in: p.fade_in, fade_out: p.fade_out, repeat: p.repeat.unwrap_or(false),
        speech: p.speech.unwrap_or(false), duck: p.duck.map_or(Ok(0.0), Duck::amount)?, pan: p.pan, pitch: p.pitch, channel: p.channel,
    })
    .map(tidy)
}
/// Bigger files stay outside.
const PACK: u64 = 24 << 20;
fn add_file(s: &mut Session, given: &str, link: Option<bool>) -> Result<String> {
    let full = s.doc.resolve_path(given);
    let size = std::fs::metadata(&full).map_err(|e| Error::io(&full, e))?.len();
    let path = keep_path(&s.doc, given);
    let link = link.unwrap_or_else(|| {
        if size > PACK {
            s.note(format!("{given} is big ({} MB), so it is linked, not packed: keep the file where it is", size >> 20));
        }
        size > PACK
    });
    let packed: Buf<u8> = if link { Default::default() } else { std::fs::read(&full).map_err(|e| Error::io(&full, e))?.into() };
    if let Some((n, _)) = s.doc.sounds.iter().find(|(_, o)| if link { o.packed.is_empty() && o.filepath == path } else { !o.packed.is_empty() && o.packed == packed }) {
        return Ok(n.clone());
    }
    let name = s.doc.add_sound(&stem(given), Sound { filepath: path, packed });
    // not a sound at all: tell it now
    genga_video::load(&s.doc, &name).map_err(|e| Error::io(&full, e))?;
    Ok(name)
}

struct Play {
    frame: Option<f32>,
    frame_end: Option<f32>,
    /// the sound ends here
    until: Option<f32>,
    volume: Option<f32>,
    offset: f32,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    repeat: bool,
    speech: bool,
    duck: f32,
    pan: Option<f32>,
    pitch: Option<f32>,
    channel: Option<u32>,
}
fn place(s: &mut Session, sound: &str, a: &Audio, name: String, p: Play) -> Result<serde_json::Map<String, Value>> {
    let fps = s.doc.scene.fps;
    let within = |v: Option<f32>, usual: f32, lo: f32, hi: f32, what: &str| match v {
        Some(v) if !(lo..=hi).contains(&v) => Err(Error::invalid(format!("{what} must be {lo} to {hi}, not {v}"))),
        v => Ok(v.unwrap_or(usual)),
    };
    let volume = within(p.volume, 1.0, 0.0, 10.0, "volume")?;
    let pan = within(p.pan, 0.0, -1.0, 1.0, "pan")?;
    let pitch = within(p.pitch, 1.0, 0.1, 10.0, "pitch")?;
    let long = ((a.seconds() - p.offset) / pitch * fps).ceil().max(1.0);
    let (start, end) = match (p.frame, p.until) {
        (Some(_), Some(_)) => return Err(Error::invalid("give \"frame\" (where it starts) or \"until\" (where it ends), not both")),
        (None, Some(u)) => (u - long, u),
        (f, None) => {
            let f = f.unwrap_or(s.doc.scene.frame_start as f32);
            (f, p.frame_end.unwrap_or(if p.repeat { film_end(s).max(f + 1.0) } else { f + long }))
        }
    };
    let kind = StripKind::Sound { sound: sound.into(), volume, pan, offset: p.offset, pitch, repeat: p.repeat, duck: p.duck, speech: p.speech };
    let (_, mut r) = New { name, lane: Lane::Sound, channel: p.channel, start, end, fade_in: p.fade_in, fade_out: p.fade_out, kind }.add(s)?;
    if p.speech {
        // music that would drown the voice
        let loud: Vec<String> = s.doc.scene.strips.iter().filter(|x| !x.mute && x.frame_start < end && x.frame_end > start && x.frame_end - x.frame_start > 5.0 * fps && matches!(x.kind, StripKind::Sound { duck: 0.0, speech: false, volume, .. } if volume > 0.3)).map(|x| x.name.clone()).collect();
        if let Some(m) = loud.first() {
            s.note(format!("\"{m}\" plays on at full volume under this speech; strip.set {{\"strips\": \"{m}\", \"settings\": {{\"duck\": 0.75}}}} makes room"));
        }
    }
    if start >= film_end(s) {
        s.note(format!("this starts at frame {start}, after the film's last frame ({})", s.doc.scene.frame_end));
    }
    r.insert("sound".into(), json!(sound));
    r.insert("seconds".into(), json!(a.seconds()));
    Ok(r)
}

/// What is in a sound: length, loudness, tempo, beats, hits, silence, speech. Beats, bars and the
/// others come as frames, to cut and move with them. For a strip the numbers are frames of the film, else
/// they count from the start of the film. `loudness_per_frame` goes from 0 to 1 (the loudest frame).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Info {
    /// a strip, a sound of the document, or a file
    sound: String,
    /// default: that of the scene
    fps: Option<f32>,
    /// for loudness_per_frame: all (default), bass (kick drum), mid (voices) or treble (cymbals)
    band: Option<String>,
    /// loudness only from this frame on
    frame_start: Option<i32>,
    /// loudness only up to this frame, included
    frame_end: Option<i32>,
}
/// A sound and where it lies: frame = `zero` + seconds * `rate`.
struct Placed {
    audio: std::sync::Arc<Audio>,
    zero: f32,
    rate: f32,
    /// frames in which it is heard
    from: f32,
    to: f32,
    strip: Option<String>,
}
fn find(s: &Session, name: &str, fps: Option<f32>) -> Result<Placed> {
    let sc = &s.doc.scene;
    let fps = fps.unwrap_or(sc.fps);
    if !(1.0..=1000.0).contains(&fps) {
        return Err(Error::invalid(format!("fps must be 1 to 1000, not {fps}")));
    }
    if let Some(x) = sc.strips.iter().find(|x| x.name == name) {
        let StripKind::Sound { sound, offset, pitch, .. } = &x.kind else { return Err(Error::invalid(format!("strip \"{name}\" is not a sound"))) };
        let k = fps / sc.fps;
        let rate = fps / pitch.max(0.01);
        return Ok(Placed { audio: genga_video::load(&s.doc, sound)?, zero: x.frame_start * k - offset * rate, rate, from: x.frame_start * k, to: x.frame_end * k, strip: Some(x.name.clone()) });
    }
    let zero = sc.frame_start as f32;
    let audio = if s.doc.sounds.contains_key(name) {
        genga_video::load(&s.doc, name)?
    } else {
        let f = s.doc.resolve_path(name);
        if !f.exists() {
            return Err(Error::not_found("sound", name, sc.strips.iter().filter(|x| matches!(x.kind, StripKind::Sound { .. })).map(|x| &*x.name).chain(s.doc.sounds.keys().map(|k| &**k))));
        }
        std::sync::Arc::new(Audio::load(f)?)
    };
    let to = zero + audio.seconds() * fps;
    Ok(Placed { audio, zero, rate: fps, from: zero, to, strip: None })
}
fn band(name: Option<&str>) -> Result<Band> {
    Ok(match name.unwrap_or("all").trim().to_lowercase().as_str() {
        "all" => Band::All,
        "bass" => Band::Bass,
        "mid" => Band::Mid,
        "treble" => Band::Treble,
        n => return Err(Error::not_found("band", n, ["all", "bass", "mid", "treble"])),
    })
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let x = find(s, &p.sound, p.fps)?;
    let a = genga_video::analyze(&x.audio);
    let on = |t: &f32| (x.from - 0.5..x.to).contains(&(x.zero + t * x.rate));
    let frame = |t: f32| ((x.zero + t * x.rate) * 10.0).round() / 10.0;
    let list = |v: &[f32]| v.iter().filter(|t| on(t)).map(|t| frame(*t)).collect::<Vec<_>>();
    let parts = |v: &[(f32, f32)]| v.iter().filter(|(a, b)| x.zero + b * x.rate > x.from && x.zero + a * x.rate < x.to).map(|(a, b)| [frame(*a).max(x.from), frame(*b).min(x.to)]).collect::<Vec<_>>();
    let one = |v: f32| (v * 10.0).round() / 10.0;
    let mut r = json!({
        "seconds": (a.seconds * 1000.0).round() / 1000.0,
        "frames": [one(x.from), one(x.to)],
        "loudness_lufs": a.loudness.map(one),
        "peak_db": one(20.0 * a.peak.max(1e-5).log10()),
        "tempo": a.tempo.map(|t| one(t * x.rate / p.fps.unwrap_or(s.doc.scene.fps))),
        "beats": list(&a.beats),
        "bars": list(&a.bars),
        "hits": a.hits.iter().filter(|h| on(&h.0)).map(|h| json!([frame(h.0), (h.1 * 100.0).round() / 100.0])).collect::<Vec<_>>(),
        "silence": parts(&a.silence),
        "speech": parts(&a.speech),
    });
    if let Some(n) = &x.strip {
        r["strip"] = json!(n);
    }
    let first = p.frame_start.unwrap_or(x.from.floor() as i32).max(x.from.floor() as i32);
    let last = p.frame_end.unwrap_or(x.to.ceil() as i32 - 1).min(x.to.ceil() as i32 - 1);
    let count = (last - first + 1).max(0) as usize;
    if count > 3000 && p.frame_start.is_none() && p.frame_end.is_none() {
        s.note(format!("loudness_per_frame is left out, it would have {count} numbers; ask for a part with frame_start and frame_end"));
        return Ok(tidy(r));
    }
    let v = loudness_per_frame(&x, band(p.band.as_deref())?, first, count);
    r["loudness_per_frame"] = json!({ "frame_start": first, "values": v.iter().map(|v| (v * 100.0).round() / 100.0).collect::<Vec<_>>() });
    Ok(tidy(r))
}
/// 0..1, 1 = the loudest frame of the whole sound.
fn loudness_per_frame(x: &Placed, b: Band, first: i32, count: usize) -> Vec<f32> {
    let step = 1.0 / x.rate as f64;
    let all = genga_video::levels(&x.audio, b, 0.0, step, (x.audio.seconds() as f64 / step).ceil() as usize);
    let top = all.iter().fold(1e-6f32, |a, v| a.max(*v));
    genga_video::levels(&x.audio, b, (first as f64 - x.zero as f64) * step, step, count).into_iter().enumerate().map(|(i, v)| if first as f32 + (i as f32) < x.to && first as f32 + i as f32 + 1.0 > x.from { v / top } else { 0.0 }).collect()
}

/// Make a sound effect without any file. Moving air: whoosh, swish, riser, drop. Blows: hit, punch,
/// explosion, thunder. Small things: pop, boing, click, tick, keys (typing), beep, ding, sparkle,
/// success, error, coin, laser, shutter, footstep. Backgrounds that repeat: heartbeat, rain, wind,
/// waves, stream, fire, engine, birds, crickets, ambience (room tone), drone.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Make {
    kind: String,
    /// where it starts; default: the start of the film
    frame: Option<f32>,
    /// where it ends instead: a riser until the cut
    until: Option<f32>,
    /// backgrounds: play up to here; default: to the end of the film
    frame_end: Option<f32>,
    /// length; every kind has a usual one
    seconds: Option<f32>,
    /// 1 = normal, 2 = an octave higher, 0.5 = bigger and deeper
    pitch: Option<f32>,
    /// another variation
    seed: Option<u32>,
    /// default 1, backgrounds 0.6
    volume: Option<f32>,
    /// -1 left .. 1 right
    pan: Option<f32>,
    /// frames; backgrounds have a short one by themselves
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    duck: Option<Duck>,
    channel: Option<u32>,
    name: Option<String>,
    /// write a sound file (.wav, .m4a) instead of a strip
    path: Option<String>,
}
fn make(s: &mut Session, p: Make) -> Result<Value> {
    let k = genga_video::sound_kind(&p.kind)?;
    let (kind, loops) = (k.name, k.loops);
    let a = genga_video::make_sound(kind, p.seconds, p.pitch.unwrap_or(1.0), p.seed.unwrap_or(1) as u64)?;
    if let Some(f) = &p.path {
        return save(s, &a, f, json!({}));
    }
    let sound = pack(s, kind, &a)?;
    let fps = s.doc.scene.fps;
    let start = p.frame.unwrap_or(s.doc.scene.frame_start as f32);
    // a background that is asked for with a length plays once
    let repeat = loops && p.until.is_none() && (p.seconds.is_none() || p.frame_end.is_some());
    let long = if repeat { p.frame_end.unwrap_or(film_end(s)) - start } else { a.seconds() * fps };
    let soft = loops.then_some((0.5 * fps).round().min((long / 4.0).floor()).max(0.0));
    place(s, &sound, &a, p.name.unwrap_or(kind.into()), Play {
        frame: p.frame, frame_end: p.frame_end, until: p.until, volume: p.volume.or(loops.then_some(0.6)), offset: 0.0, fade_in: p.fade_in.or(soft), fade_out: p.fade_out.or(soft), repeat,
        speech: false, duck: p.duck.map_or(Ok(0.0), Duck::amount)?, pan: p.pan, pitch: None, channel: p.channel,
    })
    .map(tidy)
}
fn save(s: &Session, a: &Audio, path: &str, mut r: Value) -> Result<Value> {
    let f = s.doc.resolve_path(path);
    a.save(&f)?;
    r["path"] = json!(f);
    r["seconds"] = json!(a.seconds());
    Ok(tidy(r))
}
/// Into the document; the same sound only once.
fn pack(s: &mut Session, name: &str, a: &Audio) -> Result<String> {
    let bytes: Buf<u8> = if a.seconds() < 3.0 { a.to_wav() } else { a.to_m4a()? }.into();
    if let Some((n, _)) = s.doc.sounds.iter().find(|(_, o)| o.packed == bytes) {
        return Ok(n.clone());
    }
    Ok(s.doc.add_sound(name, Sound { filepath: String::new(), packed: bytes }))
}

/// Make music for a mood: chords, bass, drums and a tune, with a proper end. happy, inspiring, calm,
/// sad, romantic, chill, playful, mystery, tense, scary, epic, action, retro. Returns the frames of
/// its bars, to cut on. It makes room for speech by itself; leave the `melody` out under long speech.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MakeMusic {
    mood: String,
    /// default: what suits the mood, adjusted so that the end fits
    bpm: Option<f32>,
    /// default: to the end of the film
    seconds: Option<f32>,
    /// another piece in the same mood
    seed: Option<u32>,
    /// where it starts; default: the start of the film
    frame: Option<f32>,
    /// default 0.7
    volume: Option<f32>,
    drums: Option<bool>,
    melody: Option<bool>,
    /// whole bars without an end, repeated to `frame_end` or the end of the film
    repeat: Option<bool>,
    frame_end: Option<f32>,
    /// frames
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    duck: Option<Duck>,
    channel: Option<u32>,
    name: Option<String>,
    /// write a sound file (.wav, .m4a) instead of a strip
    path: Option<String>,
}
fn music(s: &mut Session, p: MakeMusic) -> Result<Value> {
    let mood = genga_video::mood(&p.mood)?;
    let fps = s.doc.scene.fps;
    let start = p.frame.unwrap_or(s.doc.scene.frame_start as f32);
    let repeat = p.repeat.unwrap_or(false);
    let end = match p.frame_end {
        Some(e) => range(&s.doc.scene, start, e)?.1,
        None => film_end(s),
    };
    let seconds = p.seconds.unwrap_or(if repeat { 30.0 } else { ((end - start) / fps).max(1.0) });
    let o = MusicOptions { bpm: p.bpm, seconds, seed: p.seed.unwrap_or(1) as u64, drums: p.drums.unwrap_or(true), melody: p.melody.unwrap_or(true), looped: repeat };
    let m = genga_video::music(mood.name, &o)?;
    let frame = |t: f32| start + t * fps;
    let facts = json!({
        "mood": format!("{}: {}", mood.name, mood.help), "bpm": m.bpm, "key": m.key, "chords": m.chords.join(" "),
        "bars": m.bars.iter().map(|b| frame(*b)).collect::<Vec<_>>(), "frames_per_beat": 60.0 / m.bpm * fps,
    });
    if let Some(f) = &p.path {
        return save(s, &m.audio, f, facts);
    }
    let sound = pack(s, &format!("{} music", mood.name), &m.audio)?;
    let mut r = place(s, &sound, &m.audio, p.name.unwrap_or_else(|| "Music".into()), Play {
        frame: Some(start), frame_end: if repeat { Some(end) } else { None }, until: None, volume: p.volume.or(Some(0.7)), offset: 0.0, fade_in: p.fade_in, fade_out: p.fade_out.or(repeat.then_some((fps * 1.5).round().min((end - start) / 2.0))), repeat,
        speech: false, duck: p.duck.map_or(Ok(0.75), Duck::amount)?, pan: None, pitch: None, channel: p.channel,
    })?;
    r.extend(facts.as_object().unwrap().clone());
    Ok(tidy(r))
}

/// Let something move with a sound. Sets keyframes on a property, one per frame, from `low` (silence)
/// to `high` (loudest). A light that flashes with the bass: {"sound": "Music", "band": "bass", "kind":
/// "lights", "name": "Lamp", "path": "energy", "low": 50, "high": 400}.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Animate {
    /// a strip, a sound of the document, or a file
    sound: String,
    /// "objects" (default), "materials", "lights", "scene"...
    kind: Option<String>,
    /// default: the active object
    name: Option<String>,
    /// a number, or one part of a vector: "scale[2]"; "scale" alone = all three
    path: String,
    low: f32,
    high: f32,
    /// all (default), bass, mid or treble
    band: Option<String>,
    /// seconds to fall back after a peak, default 0.2
    release: Option<f32>,
    frame_start: Option<i32>,
    frame_end: Option<i32>,
}
fn animate(s: &mut Session, p: Animate) -> Result<Value> {
    let x = find(s, &p.sound, None)?;
    let kind = p.kind.as_deref().map_or(Ok(Kind::Object), Kind::parse)?;
    let name = match (&p.name, kind) {
        (Some(n), _) => n.clone(),
        (None, Kind::Object) => s.target(None)?,
        (None, Kind::Scene) => String::new(),
        _ => return Err(Error::invalid("give \"name\": which one?")),
    };
    let fps = s.doc.scene.fps;
    let first = p.frame_start.unwrap_or(x.from.round() as i32);
    let last = p.frame_end.unwrap_or((x.to.ceil() as i32 - 1).min(s.doc.scene.frame_end));
    if last < first {
        return Err(Error::invalid(format!("no frames to animate: from {first} to {last}")));
    }
    let mut v = loudness_per_frame(&x, band(p.band.as_deref())?, first, (last - first + 1) as usize);
    // up at once, down slowly
    let keep = (-1.0 / (p.release.unwrap_or(0.2).max(0.0) * fps).max(1e-3)).exp();
    let mut e = 0.0f32;
    v.iter_mut().for_each(|v| {
        e = v.max(e * keep);
        *v = e;
    });
    // which numbers: "scale" has three
    let old = props::get(&s.doc, kind, &name, &p.path)?;
    let parts = match &old {
        Value::Array(a) if a.iter().all(|v| v.is_number()) => a.len(),
        Value::Number(_) => 0,
        _ => return Err(Error::invalid(format!("\"{}\" is not a number and cannot follow a sound", p.path))),
    };
    let (path, single) = match p.path.strip_suffix(']').and_then(|x| x.rsplit_once('[')) {
        Some((a, i)) if parts == 0 && i.parse::<u32>().is_ok() => (a.to_string(), i.parse().ok()),
        _ => (p.path.clone(), None),
    };
    let which: Vec<u32> = if parts > 0 { (0..parts as u32).collect() } else { vec![single.unwrap_or(0)] };
    let keys: Vec<(f32, f32)> = v.iter().enumerate().map(|(i, v)| ((first + i as i32) as f32, p.low + (p.high - p.low) * v)).collect();
    let action = match s.doc.animation(kind, &name)?.action.clone() {
        Some(a) if s.doc.actions.contains_key(&a) => a,
        _ => {
            let a = s.doc.add_action(&format!("{}Action", if name.is_empty() { "Scene" } else { &name }), Action::default());
            s.doc.animation_mut(kind, &name)?.action = Some(a.clone());
            a
        }
    };
    let a = s.doc.action_mut(&action)?;
    for i in &which {
        let c = match a.fcurves.iter().position(|c| c.data_path == path && c.array_index == *i) {
            Some(k) => &mut a.fcurves[k],
            None => {
                a.fcurves.push(FCurve::new(path.clone(), *i));
                a.fcurves.last_mut().unwrap()
            }
        };
        c.keyframes.retain(|k| k.frame < first as f32 || k.frame > last as f32);
        for (f, v) in &keys {
            c.insert(*f, *v, Interpolation::Linear);
        }
    }
    Ok(json!({ "action": action, "path": path, "keys": keys.len() * which.len(), "frame_start": first, "frame_end": last }))
}
