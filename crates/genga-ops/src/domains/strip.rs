//! The film's time line: sound, subtitles, titles, pictures, other scenes, screen effects; and
//! `film.render`.

mod sound;
#[cfg(test)]
mod tests;
mod text;

use super::film;
use crate::*;
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use schemars::JsonSchema;
use serde::Deserialize;

// ------------------------------------------------------------------------------ shared

/// Where strips go when no channel is given: higher channels lie on top.
#[derive(Clone, Copy, PartialEq)]
enum Lane {
    Sound = 1,
    /// other scenes and films
    Shot = 9,
    Picture = 17,
    Effect = 21,
    Text = 25,
    Fade = 30,
}
struct New {
    name: String,
    lane: Lane,
    channel: Option<u32>,
    start: f32,
    end: f32,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    kind: StripKind,
}
impl New {
    /// Puts the strip into the document. Returns its name and the values worth knowing.
    fn add(self, s: &mut Session) -> Result<(String, serde_json::Map<String, Value>)> {
        let (start, end) = range(&s.doc.scene, self.start, self.end)?;
        let strips = &s.doc.scene.strips;
        let name = unique_name(if self.name.trim().is_empty() { "Strip" } else { self.name.trim() }, |n| strips.iter().any(|s| s.name == n));
        let base = self.lane as u32;
        let channel = self.channel.unwrap_or_else(|| {
            let taken: Vec<u32> = strips.iter().filter(|s| s.frame_start < end && s.frame_end > start).map(|s| s.channel).collect();
            let free = (base..).find(|c| !taken.contains(c)).unwrap();
            match self.lane {
                // the newer one lies on top, so that its fade-in is a cross-fade
                Lane::Shot | Lane::Picture => taken.iter().filter(|c| (base..base + 7).contains(c)).max().map_or(free, |c| c + 1),
                _ => free,
            }
        });
        let len = end - start;
        let fade = |f: Option<f32>, what: &str| match f {
            Some(f) if !(0.0..=len).contains(&f) => Err(Error::invalid(format!("{what} is {f} frames, but the strip has only {len}"))),
            f => Ok(f.unwrap_or(0.0)),
        };
        let strip = Strip { name: name.clone(), channel, frame_start: start, frame_end: end, mute: false, fade_in: fade(self.fade_in, "fade_in")?, fade_out: fade(self.fade_out, "fade_out")?, key: None, grade: None, kind: self.kind };
        s.doc.scene_mut().strips.push(strip);
        let mut r = serde_json::Map::new();
        r.insert("strip".into(), json!(name));
        r.insert("frame_start".into(), json!(start));
        r.insert("frame_end".into(), json!(end));
        r.insert("channel".into(), json!(channel));
        Ok((name, r))
    }
}
/// Strips end before `frame_end`; naming the film's last frame means "to the end".
fn range(sc: &Scene, start: f32, end: f32) -> Result<(f32, f32)> {
    let end = if end == sc.frame_end as f32 { end + 1.0 } else { end };
    if !(end > start) || !start.is_finite() || !end.is_finite() {
        return Err(Error::invalid(format!("frame_end ({end}) must come after frame_start ({start})")));
    }
    Ok((start, end))
}
/// Numbers as people write them: 0.7, not 0.699999988079071.
fn tidy(v: impl Into<Value>) -> Value {
    match v.into() {
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, tidy(v))).collect(),
        Value::Array(a) => a.into_iter().map(tidy).collect(),
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(0.0);
            let k = if x.abs() < 1.0 { 1e6 } else { 1e3 };
            json!((x * k).round() / k)
        }
        v => v,
    }
}
fn film_end(s: &Session) -> f32 {
    s.doc.scene.frame_end as f32 + 1.0
}
/// Names in any spelling: "focus_lines", "Focus Lines", "FOCUS_LINES".
fn choice<T: serde::de::DeserializeOwned>(what: &str, name: &str, all: &[&str]) -> Result<T> {
    let n = name.trim().to_lowercase().replace([' ', '-'], "_");
    serde_json::from_value(json!(n.to_uppercase())).map_err(|_| Error::not_found(what, name, all.iter().copied()))
}
pub(super) fn strip_index(doc: &Doc, name: &str) -> Result<usize> {
    let all = &doc.scene.strips;
    all.iter().position(|s| s.name == name).ok_or_else(|| {
        if all.is_empty() { Error::invalid(format!("strip \"{name}\" not found: the time line is empty")) } else { Error::not_found("strip", name, all.iter().map(|s| &*s.name)) }
    })
}
fn strip_indices(doc: &Doc, names: &Names) -> Result<Vec<usize>> {
    let mut out = vec![];
    for n in names.list() {
        if n.contains('*') && doc.scene.strips.iter().all(|s| s.name != *n) {
            let hits: Vec<usize> = (0..doc.scene.strips.len()).filter(|i| matches(n, &doc.scene.strips[*i].name)).collect();
            if hits.is_empty() {
                return Err(Error::invalid(format!("no strip matches \"{n}\"")));
            }
            out.extend(hits);
        } else {
            out.push(strip_index(doc, n)?);
        }
    }
    out.sort();
    out.dedup();
    if out.is_empty() { Err(Error::invalid("\"strips\" is an empty list")) } else { Ok(out) }
}
/// Paths are kept relative to the document when the file lies next to it or below.
fn keep_path(doc: &Doc, given: &str) -> String {
    let full = doc.resolve_path(given);
    match (&doc.path, full.strip_prefix(doc.base_dir())) {
        (Some(_), Ok(r)) if !given.starts_with("//") => format!("//{}", r.display()),
        _ => given.into(),
    }
}
fn stem(path: &str) -> String {
    std::path::Path::new(path.trim_start_matches("//")).file_stem().map_or("Strip".into(), |s| s.to_string_lossy().into_owned())
}

// ------------------------------------------------------------------------------ effects

/// Add a screen effect, drawn as in anime. focus_lines (rushing towards a point), speed_lines
/// (sideways motion), impact_frame (inverted high contrast drawing for a hit, 2 to 6 frames), flash,
/// shake, zoom_blur, old_film, glitch, letterbox (cinema bars), fade_in and fade_out (from and to
/// black, or `color`). Without `frame_end` it gets the length that usually works.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddEffect {
    effect: String,
    frame_start: f32,
    /// first frame without it
    frame_end: Option<f32>,
    /// 1 = normal, 0.5 subtle, 2 violent
    strength: Option<f32>,
    /// of the lines, the flash or the fade
    color: Option<Color>,
    /// where lines and blur point to: [x, y], 0..1 from the left and from the bottom
    center: Option<[f32; 2]>,
    /// an object to point at instead, where the camera sees it at `frame_start`
    target: Option<String>,
    seed: Option<u32>,
    /// frames each drawing is held (default 2)
    step: Option<u32>,
    /// frames
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    channel: Option<u32>,
    name: Option<String>,
}
const EFFECTS: [&str; 11] = ["focus_lines", "speed_lines", "impact_frame", "flash", "shake", "zoom_blur", "old_film", "glitch", "letterbox", "fade_in", "fade_out"];
fn add_effect(s: &mut Session, p: AddEffect) -> Result<Value> {
    let kind = p.effect.trim().to_lowercase().replace([' ', '-'], "_");
    let fps = s.doc.scene.fps;
    let frames = |at24: f32| (at24 * fps / 24.0).round().max(1.0);
    if !EFFECTS.contains(&&*kind) {
        return Err(Error::not_found("effect", &p.effect, EFFECTS));
    }
    if let Some(v) = p.strength.filter(|v| !(0.0..=10.0).contains(v)) {
        return Err(Error::invalid(format!("strength must be 0 to 10, not {v}")));
    }
    let long = match &*kind {
        "old_film" | "letterbox" => (film_end(s) - p.frame_start).max(1.0),
        k => frames(match k {
            "focus_lines" | "speed_lines" => 24.0,
            "impact_frame" => 4.0,
            "flash" | "zoom_blur" => 10.0,
            "shake" | "glitch" => 14.0,
            _ => 12.0,
        }),
    };
    let (start, end) = (p.frame_start, p.frame_end.unwrap_or(p.frame_start + long));
    let name = p.name.unwrap_or_else(|| kind.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "));
    if kind.starts_with("fade") {
        let end = range(&s.doc.scene, start, end)?.1;
        let color = p.color.map_or([0.0, 0.0, 0.0, 1.0], |c| c.0);
        // one frame is all of the colour
        let len = Some(end - start - 1.0);
        let (fade_in, fade_out) = if kind == "fade_in" { (None, len) } else { (len, None) };
        return New { name, lane: Lane::Fade, channel: p.channel, start, end, fade_in, fade_out, kind: StripKind::Color { color, opacity: p.strength.unwrap_or(1.0).min(1.0) } }.add(s).map(|r| tidy(r.1));
    }
    let effect: ScreenEffect = choice("effect", &kind, &EFFECTS)?;
    let center = match (&p.center, &p.target) {
        (Some(_), Some(_)) => return Err(Error::invalid("give \"center\" or \"target\", not both")),
        (Some(c), _) => *c,
        (_, Some(t)) => seen_at(s, t, start)?,
        _ => [0.5, 0.5],
    };
    let color = p.color.map_or(match effect {
        ScreenEffect::FocusLines | ScreenEffect::Letterbox => [0.0, 0.0, 0.0, 1.0],
        _ => [1.0; 4],
    }, |c| c.0);
    // a shake dies away, unless told otherwise
    let fade_out = p.fade_out.or((effect == ScreenEffect::Shake).then_some((range(&s.doc.scene, start, end)?.1 - start) * 0.7));
    let kind = StripKind::Effect { effect, strength: p.strength.unwrap_or(1.0), color, center, seed: p.seed.unwrap_or(0), step: p.step.unwrap_or(2).max(1) };
    New { name, lane: Lane::Effect, channel: p.channel, start, end, fade_in: p.fade_in, fade_out, kind }.add(s).map(|r| tidy(r.1))
}
/// Where the camera sees the middle of an object: 0..1 from the left and from the bottom.
fn seen_at(s: &Session, object: &str, frame: f32) -> Result<[f32; 2]> {
    s.doc.object(object)?;
    let e = Evaluator::new().eval(&s.doc, frame, Quality::Viewport);
    let cam = e.camera.as_ref().ok_or_else(|| Error::invalid("the scene has no camera; pass \"center\" instead of \"target\""))?;
    let b = e.bounds_of(object);
    let at = if b.is_empty() { e.objects.get(object).map_or(Vec3::ZERO, |o| o.matrix_world.translation.into()) } else { (b.min + b.max) * 0.5 };
    let (w, h) = s.doc.scene.render.size();
    let c = cam.projection(w, h) * cam.view() * at.extend(1.0);
    if c.w <= 0.0 {
        return Err(Error::invalid(format!("\"{object}\" is behind the camera at frame {frame}; pass \"center\" instead of \"target\"")));
    }
    Ok([(c.x / c.w * 0.5 + 0.5).clamp(-0.5, 1.5), (c.y / c.w * 0.5 + 0.5).clamp(-0.5, 1.5)])
}

// ------------------------------------------------------------------------------ strips

/// Put another scene, a film, a picture or a colour card on the time line. `scene`: another .genga
/// file as a shot, with its cameras, sound and subtitles; `movie`: a video file, covers the frame;
/// `image`: a logo, a picture in picture; `color`: a card. Sound, text and effects have their own:
/// sound.add, subtitle.add, effect.add.
/// Overlap two shots and give the second one a `fade_in` for a cross-fade.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddStrip {
    /// scene, movie, image or color
    #[serde(rename = "type")]
    kind: String,
    /// default: the end of the last strip of this type, so that shots follow each other
    frame_start: Option<f32>,
    /// first frame without it; default: as long as the shot or film is, else to the end
    frame_end: Option<f32>,
    /// the .genga, video or picture file
    path: Option<String>,
    /// an image of the document instead of a file
    image: Option<String>,
    /// scene: the first frame of that file to show. Default: its frame_start
    scene_frame_start: Option<f32>,
    /// movie: seconds to skip
    offset: Option<f32>,
    color: Option<Color>,
    /// image: its centre, 0..1 from the left and from the bottom
    location: Option<[f32; 2]>,
    /// image: 1 = fits the frame
    scale: Option<f32>,
    /// 0..1
    opacity: Option<f32>,
    /// frames
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    channel: Option<u32>,
    name: Option<String>,
}
fn add_strip(s: &mut Session, p: AddStrip) -> Result<Value> {
    let kind = p.kind.trim().to_lowercase();
    let file = |s: &Session| -> Result<String> {
        let f = p.path.as_deref().ok_or_else(|| Error::invalid(format!("a {kind} strip needs \"path\"")))?;
        let full = s.doc.resolve_path(f);
        std::fs::metadata(&full).map_err(|e| Error::io(&full, e))?;
        Ok(keep_path(&s.doc, f))
    };
    let same = |k: &StripKind| matches!((k, &*kind), (StripKind::Scene { .. }, "scene") | (StripKind::Movie { .. }, "movie") | (StripKind::Image { .. }, "image") | (StripKind::Color { .. }, "color"));
    let first = s.doc.scene.frame_start as f32;
    let next = if kind == "scene" || kind == "movie" { s.doc.scene.strips.iter().filter(|x| same(&x.kind)).map(|x| x.frame_end).fold(first, f32::max) } else { first };
    let start = p.frame_start.unwrap_or(next);
    let opacity = p.opacity.unwrap_or(1.0);
    let (name, lane, end, kind) = match &*kind {
        "scene" => {
            let path = file(s)?;
            let l = genga_core::file::load(s.doc.resolve_path(&path))?;
            let sc = &l.doc.scene;
            let from = p.scene_frame_start.unwrap_or(sc.frame_start as f32);
            let long = ((sc.frame_end as f32 + 1.0 - from) * s.doc.scene.fps / sc.fps.max(1e-3)).round();
            if long < 1.0 && p.frame_end.is_none() {
                return Err(Error::invalid(format!("scene_frame_start {from} lies after the last frame ({}) of {path}", sc.frame_end)));
            }
            if sc.fps != s.doc.scene.fps {
                s.note(format!("{path} runs at {} frames per second, this film at {}; the shot keeps its speed", sc.fps, s.doc.scene.fps));
            }
            (stem(&path), Lane::Shot, start + long, StripKind::Scene { filepath: path, scene_frame_start: from })
        }
        "movie" => {
            let path = file(s)?;
            let m = genga_video::Movie::open(s.doc.resolve_path(&path))?;
            let offset = p.offset.unwrap_or(0.0).max(0.0);
            let long = ((m.info().seconds as f32 - offset) * s.doc.scene.fps).round();
            if long < 1.0 {
                return Err(Error::invalid(format!("offset {offset} lies after the end of the film ({:.1} s)", m.info().seconds)));
            }
            (stem(&path), Lane::Shot, start + long, StripKind::Movie { filepath: path, offset, opacity })
        }
        "image" => {
            let image = match (&p.image, &p.path) {
                (Some(i), None) => s.doc.image(i).map(|_| i.clone())?,
                (None, Some(_)) => {
                    let path = file(s)?;
                    match s.doc.images.iter().find(|i| i.1.filepath == path) {
                        Some(i) => i.0.clone(),
                        None => {
                            let full = s.doc.resolve_path(&path);
                            let packed = std::fs::read(&full).map_err(|e| Error::io(&full, e))?;
                            image::load_from_memory(&packed).map_err(|e| Error::io(&full, e))?;
                            s.doc.add_image(&stem(&path), Image { filepath: path, packed: packed.into(), ..Default::default() })
                        }
                    }
                }
                _ => return Err(Error::invalid("an image strip needs \"path\" (a file) or \"image\" (one of the document)")),
            };
            (image.clone(), Lane::Picture, film_end(s), StripKind::Image { image, location: p.location.unwrap_or([0.5, 0.5]), scale: p.scale.unwrap_or(1.0), opacity })
        }
        "color" | "colour" => ("Color".into(), Lane::Picture, film_end(s), StripKind::Color { color: p.color.map_or([0.0, 0.0, 0.0, 1.0], |c| c.0), opacity }),
        "sound" => return Err(Error::invalid("use sound.add for sound")),
        "text" | "subtitle" | "title" => return Err(Error::invalid("use subtitle.add for text")),
        "effect" => return Err(Error::invalid("use effect.add for effects")),
        _ => return Err(Error::not_found("strip type", &p.kind, ["scene", "movie", "image", "color"])),
    };
    let shot = lane == Lane::Shot;
    let (_, mut r) = New { name: p.name.unwrap_or(name), lane, channel: p.channel, start, end: p.frame_end.unwrap_or(end), fade_in: p.fade_in, fade_out: p.fade_out, kind }.add(s)?;
    let last = r["frame_end"].as_f64().unwrap_or(0.0) as i32 - 1;
    if shot && last > s.doc.scene.frame_end {
        r.insert("note".into(), json!(format!("the film ends at frame {}, before this strip does; scene.set {{\"frame_end\": {last}}} shows all of it", s.doc.scene.frame_end)));
    }
    Ok(tidy(r))
}

/// Change strips: move, cut, fade, mute, rename. `settings` changes what is their own (text, volume,
/// color, size...), with the names that strip.list shows.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetStrip {
    /// name, list or pattern
    strips: Names,
    /// move so that it starts here, as long as before
    frame: Option<f32>,
    /// cut or extend the start; sound and film stay in place
    frame_start: Option<f32>,
    /// cut or extend the end; first frame without it
    frame_end: Option<f32>,
    channel: Option<u32>,
    mute: Option<bool>,
    /// frames
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    /// new name
    name: Option<String>,
    /// own properties of the strip, like {"volume": 0.5} or {"text": "Hello", "size": 0.06}
    settings: Option<serde_json::Map<String, Value>>,
}
fn set_strip(s: &mut Session, p: SetStrip) -> Result<Value> {
    let which = strip_indices(&s.doc, &p.strips)?;
    if which.len() > 1 && p.name.is_some() {
        return Err(Error::invalid("\"name\" needs a single strip"));
    }
    let (fps, scene) = (s.doc.scene.fps, s.doc.scene.clone());
    let mut out = vec![];
    for i in which {
        let mut x = scene.strips[i].clone();
        if let Some(f) = p.frame {
            (x.frame_start, x.frame_end) = (f, f + x.frame_end - x.frame_start);
        }
        if let Some(f) = p.frame_start {
            slide(&mut x, f, fps, &s.doc)?;
        }
        if let Some(f) = p.frame_end {
            x.frame_end = f;
        }
        if p.frame_start.is_some() || p.frame_end.is_some() {
            (x.frame_start, x.frame_end) = range(&scene, x.frame_start, x.frame_end)?;
        }
        let len = x.frame_end - x.frame_start;
        for (f, v, what) in [(&mut x.fade_in, p.fade_in, "fade_in"), (&mut x.fade_out, p.fade_out, "fade_out")] {
            if let Some(v) = v {
                if !(0.0..=len).contains(&v) {
                    return Err(Error::invalid(format!("{what} is {v} frames, but \"{}\" has {len}", x.name)));
                }
                *f = v;
            }
            *f = f.min(len);
        }
        x.channel = p.channel.unwrap_or(x.channel);
        x.mute = p.mute.unwrap_or(x.mute);
        if let Some(set) = &p.settings {
            x = with_settings(&s.doc, x, set)?;
        }
        if let Some(n) = &p.name {
            if scene.strips.iter().enumerate().any(|(k, o)| k != i && o.name == *n) {
                return Err(Error::invalid(format!("there is already a strip \"{n}\"")));
            }
            rename_curves(&mut s.doc, &x.name, n);
            x.name = n.clone();
        }
        out.push(describe(&s.doc, &x));
        s.doc.scene_mut().strips[i] = x;
    }
    Ok(json!({ "strips": out }))
}
/// Moves the start without moving what is heard or seen.
fn slide(x: &mut Strip, to: f32, fps: f32, doc: &Doc) -> Result<()> {
    let by = to - x.frame_start;
    match &mut x.kind {
        StripKind::Sound { offset, pitch, repeat: false, .. } => *offset = (*offset + by / fps * *pitch).max(0.0),
        StripKind::Movie { offset, .. } => *offset = (*offset + by / fps).max(0.0),
        StripKind::Scene { filepath, scene_frame_start } => {
            let shot = genga_core::file::load(doc.resolve_path(filepath)).map_or(fps, |l| l.doc.scene.fps);
            *scene_frame_start += by * shot / fps;
        }
        _ => {}
    }
    x.frame_start = to;
    Ok(())
}
fn with_settings(doc: &Doc, x: Strip, set: &serde_json::Map<String, Value>) -> Result<Strip> {
    let mut v = serde_json::to_value(&x)?;
    let own: Vec<String> = v.as_object().unwrap().keys().filter(|k| !["type", "name"].contains(&&***k)).cloned().collect();
    let mut y = x;
    for (k, new) in set {
        if !own.contains(k) {
            return Err(Error::not_found("setting", k, own.iter().map(|s| &**s)));
        }
        let new = if k.contains("color") { json!(color::parse_color(new)?) } else if ["style", "effect"].contains(&&**k) { new.as_str().map_or(new.clone(), |s| json!(s.trim().to_uppercase().replace([' ', '-'], "_"))) } else { new.clone() };
        v[k] = new;
        y = serde_json::from_value(v.clone()).map_err(|e| Error::invalid(format!("{k}: {e}")))?;
    }
    match &y.kind {
        StripKind::Sound { sound, .. } => doc.sound(sound).map(|_| ())?,
        StripKind::Image { image, .. } => doc.image(image).map(|_| ())?,
        _ => {}
    }
    range(&doc.scene, y.frame_start, y.frame_end)?;
    Ok(y)
}
/// Keyframes point at strips by name.
fn rename_curves(doc: &mut Doc, from: &str, to: &str) {
    let (a, b) = (format!("strips[{}]", json!(from)), format!("strips[{}]", json!(to)));
    let Some(action) = doc.scene.animation.action.clone() else { return };
    if doc.actions.get(&action).is_some_and(|x| x.fcurves.iter().any(|c| c.data_path.starts_with(&a))) {
        if let Ok(x) = doc.action_mut(&action) {
            x.fcurves.iter_mut().filter(|c| c.data_path.starts_with(&a)).for_each(|c| c.data_path = c.data_path.replacen(&a, &b, 1));
        }
    }
}

/// Cut a strip in two at a frame.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Split {
    strip: String,
    /// first frame of the second part
    frame: f32,
}
fn split(s: &mut Session, p: Split) -> Result<Value> {
    let i = strip_index(&s.doc, &p.strip)?;
    let mut a = s.doc.scene.strips[i].clone();
    if p.frame <= a.frame_start || p.frame >= a.frame_end {
        return Err(Error::invalid(format!("\"{}\" runs from {} to {}; frame {} does not lie inside", a.name, a.frame_start, a.frame_end, p.frame)));
    }
    let mut b = a.clone();
    b.name = unique_name(&a.name, |n| s.doc.scene.strips.iter().any(|s| s.name == n));
    let fps = s.doc.scene.fps;
    slide(&mut b, p.frame, fps, &s.doc)?;
    a.frame_end = p.frame;
    (a.fade_out, b.fade_in) = (0.0, 0.0);
    a.fade_in = a.fade_in.min(a.frame_end - a.frame_start);
    b.fade_out = b.fade_out.min(b.frame_end - b.frame_start);
    let names = json!([a.name, b.name]);
    let strips = &mut s.doc.scene_mut().strips;
    strips[i] = a;
    strips.insert(i + 1, b);
    Ok(json!({ "strips": names }))
}

/// Take strips off the time line. Sounds that nothing uses any more leave the document too.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Remove {
    /// name, list or pattern; "*" = all
    strips: Names,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let which = strip_indices(&s.doc, &p.strips)?;
    let sc = s.doc.scene_mut();
    let gone: Vec<Strip> = which.iter().rev().map(|i| sc.strips.remove(*i)).collect();
    for g in &gone {
        if let StripKind::Sound { sound, .. } = &g.kind {
            if !s.doc.scene.strips.iter().any(|x| matches!(&x.kind, StripKind::Sound { sound: o, .. } if o == sound)) {
                s.doc.sounds.shift_remove(sound);
            }
        }
    }
    Ok(json!({ "removed": gone.iter().rev().map(|g| &g.name).collect::<Vec<_>>() }))
}

/// Everything on the time line in order of time, with what is wrong with it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {
    /// only what plays at this frame
    frame: Option<f32>,
    /// only this type: sound, text, image, movie, scene, color, effect
    #[serde(rename = "type")]
    kind: Option<String>,
}
fn list(s: &mut Session, p: List) -> Result<Value> {
    const TYPES: [&str; 7] = ["sound", "text", "image", "movie", "scene", "color", "effect"];
    let kind = p.kind.as_ref().map(|k| k.trim().to_uppercase());
    if let Some(k) = &kind {
        if !TYPES.contains(&&*k.to_lowercase()) {
            return Err(Error::not_found("strip type", k, TYPES));
        }
    }
    let mut v: Vec<&Strip> = s.doc.scene.strips.iter().filter(|x| p.frame.is_none_or(|f| f >= x.frame_start && f < x.frame_end)).collect();
    v.sort_by(|a, b| a.frame_start.total_cmp(&b.frame_start).then(a.channel.cmp(&b.channel)));
    let v: Vec<Value> = v.into_iter().map(|x| describe(&s.doc, x)).filter(|x| kind.as_ref().is_none_or(|k| x["type"] == **k)).collect();
    Ok(tidy(json!({ "strips": v, "fps": s.doc.scene.fps, "frame_start": s.doc.scene.frame_start, "frame_end": s.doc.scene.frame_end })))
}
/// All values that are not the usual ones.
fn describe(doc: &Doc, x: &Strip) -> Value {
    let mut v = serde_json::to_value(x).unwrap_or_default();
    let o = v.as_object_mut().unwrap();
    let usual = serde_json::to_value(TextStrip::default()).unwrap_or_default();
    let text = matches!(x.kind, StripKind::Text(_));
    o.retain(|k, v| match &**k {
        "mute" | "fade_in" | "fade_out" | "pan" | "offset" | "duck" | "repeat" | "speech" | "seed" => *v != json!(false) && v.as_f64() != Some(0.0),
        "volume" | "pitch" | "opacity" | "strength" => v.as_f64() != Some(1.0),
        "text" => true,
        k if text => usual[k] != *v,
        _ => true,
    });
    let missing = match &x.kind {
        StripKind::Sound { sound, .. } => match doc.sound(sound) {
            Err(e) => Some(e.to_string()),
            Ok(d) if d.packed.is_empty() && !doc.resolve_path(&d.filepath).exists() => Some(format!("{} is missing", d.filepath)),
            _ => None,
        },
        StripKind::Image { image, .. } => doc.image(image).err().map(|e| e.to_string()),
        StripKind::Movie { filepath, .. } | StripKind::Scene { filepath, .. } => (!doc.resolve_path(filepath).exists()).then(|| format!("{filepath} is missing")),
        _ => None,
    };
    if let Some(m) = missing {
        o.insert("problem".into(), json!(m));
    }
    tidy(v)
}

// ------------------------------------------------------------------------------ films

/// Render the animation to a film with sound, or to pictures. By extension: .mp4 (plays everywhere),
/// .mov, .webm, .gif, .webp, .apng, pictures "shot_####.png", or the sound alone (.wav, .m4a).
/// Subtitles, titles and effects are in it, other .genga files on the time line are rendered as shots,
/// and markers with a camera cut. Try `scale` 0.5 and few `samples` first, and look at
/// film.contact_sheet.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RenderFilm {
    /// relative to the document; default: the scene's render.filepath
    path: Option<String>,
    frame_start: Option<i32>,
    /// the last frame, included
    frame_end: Option<i32>,
    /// 2 = every second frame, with the same length
    frame_step: Option<u32>,
    /// PATH, FAST, TOON or SOLID, for this film only, in all shots
    engine: Option<String>,
    /// per pixel, for this film only
    samples: Option<u32>,
    /// with only one of width and height the shape stays
    width: Option<u32>,
    height: Option<u32>,
    /// 0.5 = half the width and height
    scale: Option<f32>,
    /// default: as the scene says
    motion_blur: Option<bool>,
    /// false traces every pixel: PATH is 10 to 20 times slower, and very fine patterns are a little sharper. Default:
    /// as the scene's render.upscale says, which is true for films. Only matters for PATH and FAST
    upscale: Option<bool>,
    /// default true
    sound: Option<bool>,
    /// bring the sound to this loudness in LUFS: -14 for YouTube and Instagram
    loudness: Option<f32>,
    /// h264 (default), hevc or av1: smaller files, fewer players
    codec: Option<String>,
    /// 0 (best) to 51; 18 looks lossless, 28 is small
    quality: Option<u32>,
    /// pictures: go on with a sequence, leave out frames whose file exists
    resume: Option<bool>,
}
fn engine(name: Option<&str>) -> Result<Option<Engine>> {
    name.map(|n| choice("engine", n, &["PATH", "FAST", "TOON", "SOLID"])).transpose()
}
fn render_film(s: &mut Session, p: RenderFilm) -> Result<Value> {
    let codec = match p.codec.as_deref().map(|c| c.trim().to_lowercase().replace(['.', '-'], "")).as_deref() {
        None => None,
        Some("h264" | "avc") => Some(genga_video::Codec::H264),
        Some("hevc" | "h265") => Some(genga_video::Codec::Hevc),
        Some("av1") => Some(genga_video::Codec::Av1),
        Some(c) => return Err(Error::not_found("codec", c, ["h264", "hevc", "av1"])),
    };
    let o = film::Film {
        path: p.path,
        frame_start: p.frame_start,
        frame_end: p.frame_end,
        frame_step: p.frame_step.unwrap_or(1),
        width: p.width,
        height: p.height,
        scale: p.scale.unwrap_or(1.0),
        look: film::Look { engine: engine(p.engine.as_deref())?, samples: p.samples, motion_blur: p.motion_blur, upscale: p.upscale, ..Default::default() },
        sound: p.sound.unwrap_or(true),
        loudness: p.loudness,
        codec,
        quality: p.quality,
        resume: p.resume.unwrap_or(false),
    };
    if s.doc.scene.camera_at(s.doc.scene.frame_start as f32).is_none() && !s.doc.scene.strips.iter().any(|x| !matches!(x.kind, StripKind::Sound { .. } | StripKind::Effect { .. })) && !o.path.as_deref().is_some_and(|p| p.ends_with(".wav") || p.ends_with(".m4a")) {
        return Err(Error::invalid("the scene has no camera; add one with camera.add {\"location\": [7, -7, 5], \"target\": [0, 0, 0]}"));
    }
    let r = with_renderer(s, |doc, r, progress| film::render(doc, &o, r, &Default::default(), progress))?;
    r.warnings.iter().for_each(|w| s.note(w.clone()));
    Ok(tidy(serde_json::to_value(&r)?))
}
/// The session's renderer and its way to tell how far things are.
pub(super) fn with_renderer<T>(s: &mut Session, f: impl FnOnce(&Doc, &mut genga_render::Renderer, &mut dyn FnMut(f32, &str) -> bool) -> Result<T>) -> Result<T> {
    let doc = s.doc.clone();
    with_renderer_on(s, &doc, f)
}
/// The same for another document.
pub(super) fn with_renderer_on<T>(s: &mut Session, doc: &Doc, f: impl FnOnce(&Doc, &mut genga_render::Renderer, &mut dyn FnMut(f32, &str) -> bool) -> Result<T>) -> Result<T> {
    s.renderer()?;
    let mut r = s.take_renderer().ok_or_else(|| Error::other("the renderer is gone"))?;
    let mut tell = s.on_progress.take();
    let out = f(doc, &mut r, &mut |x, what| tell.as_mut().is_none_or(|t| t(x, what)));
    s.give_renderer(r);
    s.on_progress = tell;
    out
}
/// Frames of the film side by side on one picture, with their numbers. The way to check timing, cuts,
/// subtitles and movement at a glance. Shows the scene, or a finished video file with `movie`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContactSheet {
    /// where the picture goes, .png or .jpg; default: next to the document
    path: Option<String>,
    /// which frames; default: `count` of them, evenly spread
    frames: Option<Vec<f32>>,
    /// default 12
    count: Option<u32>,
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    /// default: what makes the sheet about as wide as it is high
    columns: Option<u32>,
    /// of the whole sheet in pixels, default 1600
    width: Option<u32>,
    /// show this video file instead of the scene
    movie: Option<String>,
    engine: Option<String>,
    /// default: few, denoised
    samples: Option<u32>,
}
fn contact_sheet(s: &mut Session, p: ContactSheet) -> Result<Value> {
    let movie = p.movie.as_ref().map(|m| genga_video::Movie::open(s.doc.resolve_path(m))).transpose()?;
    let sc = &s.doc.scene;
    let (fps, zero) = movie.as_ref().map_or((sc.fps, sc.frame_start as f32), |m| (m.info().fps as f32, sc.frame_start as f32));
    let last = movie.as_ref().map_or(sc.frame_end as f32, |m| zero + (m.info().seconds as f32 * fps).round() - 1.0);
    let frames = match p.frames {
        Some(f) if f.is_empty() => return Err(Error::invalid("\"frames\" is an empty list")),
        Some(f) => f,
        None => {
            let (a, b) = (p.frame_start.unwrap_or(zero), p.frame_end.unwrap_or(last));
            if b < a {
                return Err(Error::invalid(format!("frame_end ({b}) lies before frame_start ({a})")));
            }
            let n = p.count.unwrap_or(12).clamp(1, 400).min((b - a) as u32 + 1);
            (0..n).map(|i| if n == 1 { a } else { (a + (b - a) * i as f32 / (n - 1) as f32).round() }).collect()
        }
    };
    if frames.len() > 400 {
        return Err(Error::invalid(format!("{} frames are too many for one picture; 400 at most", frames.len())));
    }
    let shape = match &movie {
        Some(m) => m.info().width as f32 / m.info().height.max(1) as f32,
        None => {
            let (w, h) = sc.render.size();
            w as f32 / h as f32
        }
    };
    let n = frames.len() as u32;
    // cells a little higher than the picture, for the number
    let columns = p.columns.unwrap_or_else(|| ((n as f32 / shape * 1.25).sqrt().ceil() as u32).max(if shape > 1.0 { 3 } else { 5 })).clamp(1, n);
    let width = p.width.unwrap_or(1600).clamp(64, 8192);
    const GAP: u32 = 6;
    let cw = ((width.saturating_sub(GAP * (columns + 1))) / columns).max(16);
    let ch = ((cw as f32 / shape).round() as u32).max(9);
    let label = (cw / 14).clamp(14, 30);
    let rows = n.div_ceil(columns);
    let size = (GAP + columns * (cw + GAP), GAP + rows * (ch + label + GAP));
    if size.1 > 16384 {
        return Err(Error::invalid(format!("the sheet would be {} pixels high; use more columns or fewer frames", size.1)));
    }
    let look = film::Look { engine: engine(p.engine.as_deref())?, samples: Some(p.samples.unwrap_or(sc.render.samples.min(32))), ..Default::default() };
    let mut notes = vec![];
    let pictures = match movie {
        Some(mut m) => frames.iter().map(|f| Ok(image::imageops::resize(&*m.at(((f - zero + 0.5) / fps).max(0.0) as f64)?, cw, ch, image::imageops::FilterType::Triangle))).collect::<Result<Vec<_>>>()?,
        None => {
            let (p, w) = with_renderer(s, |doc, r, progress| film::pictures(doc, &frames, (cw, ch), &look, r, &mut |x| progress(x, "contact sheet")))?;
            notes = w;
            p
        }
    };
    notes.into_iter().for_each(|w| s.note(w));

    let mut sheet = image::RgbaImage::from_pixel(size.0, size.1, image::Rgba([24, 24, 26, 255]));
    let mut names = Doc::empty();
    for (i, (f, pic)) in frames.iter().zip(&pictures).enumerate() {
        let (x, y) = (GAP + (i as u32 % columns) * (cw + GAP), GAP + (i as u32 / columns) * (ch + label + GAP));
        // checks show where a film is transparent
        for (px, py, c) in pic.enumerate_pixels() {
            let a = c[3] as u32;
            let back = if (px / 8 + py / 8) % 2 == 0 { 90 } else { 120 };
            sheet.put_pixel(x + px, y + py, image::Rgba([0, 1, 2].map(|k| ((c[k] as u32 * a + back * (255 - a)) / 255) as u8).into_iter().chain([255]).collect::<Vec<_>>().try_into().unwrap()));
        }
        let text = format!("{f}   {:.2} s", (f - zero) / fps);
        names.scene_mut().strips.push(Strip {
            name: format!("{i}"),
            channel: 1,
            frame_start: 0.0,
            frame_end: 1.0,
            mute: false,
            fade_in: 0.0,
            fade_out: 0.0,
            key: None, grade: None, kind: StripKind::Text(TextStrip { text, size: label as f32 * 0.72 / size.1 as f32, outline: 0.0, color: [0.75, 0.75, 0.75, 1.0], location: Some([(x as f32 + cw as f32 / 2.0) / size.0 as f32, 1.0 - (y as f32 + ch as f32 + label as f32 / 2.0) / size.1 as f32]), ..Default::default() }),
        });
    }
    genga_video::Overlay::default().draw(&mut sheet, &names, 0.0);
    let path = s.doc.resolve_path(p.path.as_deref().unwrap_or("//contact_sheet.png"));
    let path = std::path::absolute(&path).unwrap_or(path);
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
    }
    image::DynamicImage::ImageRgba8(sheet).into_rgb8().save(&path).map_err(|e| Error::io(&path, e))?;
    Ok(json!({ "path": path, "frames": frames, "columns": columns, "width": size.0, "height": size.1 }))
}

pub(crate) fn register(r: &mut Registry) {
    sound::register(r);
    text::register(r);
    r.op("effect.add", add_effect);
    r.op("strip.add", add_strip);
    r.op("strip.set", set_strip);
    r.op("strip.split", split);
    r.op("strip.remove", remove);
    r.op("strip.list", list).read_only();
    r.op("film.render", render_film).read_only();
    r.op("film.contact_sheet", contact_sheet).read_only();
}
