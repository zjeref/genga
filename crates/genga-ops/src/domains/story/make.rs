//! The film of a story in four steps, shot by shot: what is finished stays, only what has changed is made again.

use super::{board::*, colors, data::*, sheet::{Take, make, shots}, speaker, voice};
use super::super::{film, num, strip::with_renderer};
use crate::*;
use image::RgbImage;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Quality {
    /// small and fast, with voices, music and subtitles: to judge story, acting, cuts and timing
    #[default]
    Animatic,
    /// one drawing of every shot in full size; painted when a painter is installed (gen.setup): to judge the look
    Keys,
    /// the whole film with the painted keys standing in their time; without a painter the moving film in two thirds of its size
    Preview,
    /// the film. Painted, with drawn movement, when gen.motion is installed: many hours, so it tells the time first; otherwise drawn by Genga itself in minutes
    Final,
}
impl Quality {
    fn name(self) -> &'static str {
        match self { Quality::Animatic => "animatic", Quality::Keys => "keys", Quality::Preview => "preview", Quality::Final => "final" }
    }
}
/// Make the film of the story, in four steps that you show to the user one after the other: `animatic` (minutes: judge story and timing), `keys` (one finished drawing per shot: judge the look), `preview`, `final`. Lines without a sound are spoken first when a voice is installed. Everything is made shot by shot and kept in the folder "film": after a change only the changed shots are made again, after a stop the same call goes on. Look at the sheet that comes back before you show the film.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MakeFilm {
    #[serde(default)]
    quality: Quality,
    /// only these scenes, by name; the file is then named after them
    scenes: Option<Vec<String>>,
    /// how the painter paints, in words: "hand-drawn anime film, soft evening light, painted background". Kept for the next steps
    look: Option<String>,
    /// final: start although it takes hours; without it the answer tells the time only. A story with `auto` starts at once
    #[serde(default)]
    go: bool,
    /// stop after about this many minutes; the next call goes on
    minutes: Option<f32>,
    /// make these scenes anew although nothing has changed
    again: Option<Vec<String>>,
    /// false: do not speak lines that have no sound yet
    speak: Option<bool>,
    /// default: film/animatic.mp4 ... in the folder of the story
    path: Option<String>,
}
const LOOK: &str = "hand-drawn anime film, clean ink lines, soft cel shading, painted background";
/// Work of the card for one drawing between two painted keys, one painted key; seconds, measured on an 8 GB laptop card.
const DRAWING: f32 = 40.0;
const PAINTING: f32 = 20.0;

/// One shot and where its film is kept.
struct Clip { take: Take, name: String, file: String, probe: Vec<f32> }
/// How the shots of one step are made.
struct Way { quality: Quality, size: (u32, u32), step: u32, samples: u32, engine: Option<Engine>, painted: bool }
impl Way {
    fn new(t: &Story, q: Quality, paint: bool, draw: bool) -> Way {
        let (w, h) = (t.size[0], t.size[1]);
        let (scale, step, samples, engine) = match q { Quality::Animatic => ((640.0 / w.max(h) as f32).min(1.0), 2, 4, Some(Engine::Toon)), Quality::Keys => ((1664.0 / w.max(h) as f32).max(1.0), 1, 32, None), Quality::Preview => (0.667, 1, 8, None), Quality::Final => (1.0, 1, 32, None) };
        let even = |x: u32| ((x as f32 * scale / 2.0).round() as u32 * 2).max(2);
        Way { quality: q, size: (even(w), even(h)), step, samples, engine, painted: match q { Quality::Keys | Quality::Preview => paint, Quality::Final => draw, _ => false } }
    }
}

/// Which painters are there: for pictures, for movement.
fn painters(s: &mut Session) -> (bool, bool) {
    let has = |n: &str| registry().get(n).is_ok();
    if !has(&by("gen.status")) { return (false, false) }
    let v = s.sub(&by("gen.status"), json!({})).unwrap_or_default();
    (has(&by("gen.repaint")) && v["words_to_picture"] == "ready", has(&by("gen.motion")) && has("film.guides") && v["scene_to_drawn_film"] == "ready")
}
fn story_film(s: &mut Session, p: MakeFilm) -> Result<Value> {
    let mut t = get(s)?;
    if t.scenes.is_empty() { return Err(Error::invalid("the story has no scenes yet; story.check tells what is open")) }
    for n in p.scenes.iter().chain(&p.again).flatten() { if !t.scenes.iter().any(|x| x.name.eq_ignore_ascii_case(n)) { return Err(Error::not_found("scene", n, t.scenes.iter().map(|x| &*x.name))) } }
    if let Some(l) = &p.look && t.look != *l { t.look = l.clone(); put(s, &t)?; }
    let begun = Instant::now();
    let late = || p.minutes.is_some_and(|m| begun.elapsed().as_secs_f32() > m * 60.0);
    let among = |v: &Option<Vec<String>>, n: &str| v.as_ref().is_some_and(|v| v.iter().any(|x| x.eq_ignore_ascii_case(n)));

    // ---- voices first: they decide how long everything is
    let silent = voice::lines(&t).into_iter().filter(|l| !s.doc.resolve_path(&l.file).exists()).count();
    if silent > 0 && p.speak != Some(false) {
        if speaker::ready() { s.sub("voice.say", json!({}))?; }
        else { s.note(format!("{silent} lines have no sound: nothing that can speak is installed (voice.setup). They stand as subtitles, with moving lips, for as long as their text needs")) }
    }
    let told = make(s, &t)?;
    if told.is_null() { return Err(Error::invalid("the scenes are empty; story.set fills them")) }

    // ---- what there is and what is missing
    let (paint, draw) = if p.quality == Quality::Animatic { (false, false) } else { painters(s) };
    let dir = format!("{}film/", t.folder);
    let way = Way::new(&t, p.quality, paint, draw);
    // painted keys in their time: the drawings of the step before
    let reel = p.quality == Quality::Preview && paint;
    let keys = Way::new(&t, Quality::Keys, paint, draw);
    let every = clips(s, &t, &told, &dir, if reel { &keys } else { &way });
    let drawn_keys = if p.quality == Quality::Final && draw { clips(s, &t, &told, &dir, &keys) } else { vec![] };
    let mine: Vec<usize> = (0..every.len()).filter(|i| p.scenes.is_none() || among(&p.scenes, &every[*i].take.scene)).collect();
    if mine.is_empty() { return Err(Error::invalid("there is no shot in these scenes")) }
    let list = s.doc.resolve_path(&format!("{dir}clips.json"));
    let mut known: IndexMap<String, Vec<f32>> = std::fs::read(&list).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut todo = vec![];
    for i in &mine {
        let c = &every[*i];
        let f = s.doc.resolve_path(&c.file);
        // moved by hand since then, or wanted anew
        if among(&p.again, &c.take.scene) || known.get(&c.name).is_none_or(|k| !alike(k, &c.probe)) { _ = std::fs::remove_file(&f); }
        if !f.exists() { todo.push(*i) }
    }
    let kept = mine.len() - todo.len();
    if way.painted && p.quality == Quality::Final && !p.go && !t.auto && !todo.is_empty() {
        let time = |i: &usize| (every[*i].take.seconds * 12.0).ceil() * DRAWING + (every[*i].take.seconds.ceil() + 2.0) * PAINTING;
        let all: f32 = todo.iter().map(time).sum();
        let long = todo.iter().max_by(|a, b| time(a).total_cmp(&time(b))).unwrap();
        return Ok(json!({ "estimate": { "hours": num((all / 360.0).ceil() / 10.0), "shots": todo.len(), "finished": kept, "longest": format!("a shot in \"{}\": {:.0} minutes", every[*long].take.scene, time(long) / 60.0) },
            "next": "tell the user the time; after a yes story.film {\"quality\": \"final\", \"go\": true}. It goes on after a stop; `minutes` makes it in portions, `scenes` only a part" }));
    }

    // ---- shot by shot
    let mut made = 0;
    for (k, i) in todo.iter().enumerate() {
        if made > 0 && late() { break }
        let c = &every[*i];
        let word = format!("shot {} of {}, \"{}\"", k + 1, todo.len(), c.take.scene);
        let n = todo.len() as f32;
        within(s, k as f32 / n * 0.94, (k as f32 + 1.0) / n * 0.94, word, |s| match (p.quality, way.painted) {
            (Quality::Keys, _) | (Quality::Preview, true) => key(s, &t, c, &keys),
            (Quality::Final, true) => drawn(s, &t, c, &drawn_keys[*i], &keys, &dir),
            _ => moving(s, c, &way),
        })?;
        known.insert(c.name.clone(), c.probe.clone());
        text(&list, &serde_json::to_string(&known).unwrap_or_default())?;
        made += 1;
    }
    if made < todo.len() { return Ok(json!({ "quality": p.quality.name(), "finished": kept + made, "of": mine.len(), "next": "the time is over; the same call goes on" })) }
    if p.scenes.is_none() { tidy(s, &dir, if reel { &keys } else { &way }, &every) }

    // ---- together
    let name = match &p.scenes { None => p.quality.name().to_string(), Some(v) => format!("{}_{}", p.quality.name(), slug(&v.join(" "))) };
    let mine: Vec<&Clip> = mine.iter().map(|i| &every[*i]).collect();
    let mut out = json!({ "quality": p.quality.name(), "shots": mine.len(), "made": made, "kept": kept });
    let sheets = if p.quality == Quality::Keys {
        out["painted"] = json!(paint);
        out["next"] = json!(if paint { "show it to the user: is this the look? Other words in `look` paint it anew. Then story.film {\"quality\": \"preview\"}" } else { "no painter is installed (gen.setup shows what it needs), so this is how Genga draws by itself. Show it to the user, then story.film {\"quality\": \"final\"}" });
        let pics = mine.iter().map(|c| load(s, &c.file)).collect::<Result<Vec<_>>>()?;
        overview(&mine, &pics)
    } else {
        let path = p.path.clone().unwrap_or(format!("{dir}{name}.mp4"));
        let doc = joined(s, &mine, reel);
        let size = if way.painted { (t.size[0], t.size[1]) } else { way.size };
        let (a, b) = if p.scenes.is_none() { (doc.scene.frame_start, doc.scene.frame_end) } else { (mine[0].take.frames[0] as i32, mine.last().unwrap().take.frames[1] as i32) };
        let o = film::Film { path: Some(path), frame_start: Some(a), frame_end: Some(b), width: Some(size.0), height: Some(size.1), quality: Some(18), loudness: (p.quality == Quality::Final).then_some(-14.0), ..Default::default() };
        let keep = std::mem::replace(&mut s.doc, doc);
        let r = within(s, 0.94, 0.99, "putting the shots together".into(), |s| {
            let r = with_renderer(s, |doc, r, tell| film::render(doc, &o, r, &Default::default(), tell))?;
            let at: Vec<f32> = mine.iter().map(|c| c.take.frame).collect();
            let small = if t.size[0] > t.size[1] { (440, 440 * t.size[1] / t.size[0] / 2 * 2) } else { (240, 240 * t.size[1] / t.size[0] / 2 * 2) };
            Ok((r, with_renderer(s, |doc, r, tell| film::pictures(doc, &at, small, &film::Look::default(), r, &mut |x| tell(x, "")))?.0))
        });
        s.doc = keep;
        let (r, pics) = r?;
        r.warnings.iter().for_each(|w| s.note(w.clone()));
        out["film"] = json!(r.path);
        out["seconds"] = num(r.seconds);
        out["size"] = json!([r.width, r.height]);
        out["next"] = json!(match p.quality {
            Quality::Animatic if t.auto => "look at the picture: who speaks, where are we, what happens? Correct the script, then story.film {\"quality\": \"final\"}",
            Quality::Animatic => "look at the picture: who speaks, where are we, what happens? Correct the script; then show the film to the user and wait for a yes before `keys`",
            Quality::Preview => "show it to the user; then story.film {\"quality\": \"final\"}",
            _ => "look at the picture, then give the film to the user",
        });
        overview(&mine, &pics.into_iter().map(|i| image::DynamicImage::ImageRgba8(i).into_rgb8()).collect::<Vec<_>>())
    };
    let mut files = vec![];
    for (i, x) in sheets.iter().enumerate() { files.push(json!(save(s, x, &format!("{dir}{name}_{}.jpg", i + 1))?)); }
    out["pictures"] = json!(files);
    Ok(out)
}
/// Do a part of the work and tell how far the whole is.
fn within<T>(s: &mut Session, from: f32, to: f32, word: String, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let Some(tell) = s.on_progress.take() else { return f(s) };
    let tell = std::sync::Arc::new(std::sync::Mutex::new(tell));
    let t = tell.clone();
    s.on_progress = Some(Box::new(move |x, _| t.lock().unwrap()(from + (to - from) * x.clamp(0.0, 1.0), &word)));
    let r = f(s);
    s.on_progress = None;
    s.on_progress = std::sync::Arc::into_inner(tell).and_then(|m| m.into_inner().ok());
    r
}
/// The shots with the names of their files. A name holds everything the shot is made of, so what is there is right.
fn clips(s: &mut Session, t: &Story, told: &Value, dir: &str, way: &Way) -> Vec<Clip> {
    let film = s.doc.scene.props.get("genga_film").cloned().unwrap_or_default();
    let units: Vec<(String, f32, f32)> = film["units"].as_array().into_iter().flatten().filter_map(|u| {
        let v = u["scenes"].as_array()?;
        Some((u["key"].as_str()?.to_string(), v.first()?["start"].as_f64()? as f32, v.last()?["end"].as_f64()? as f32))
    }).collect();
    let whole = format!("{} {} {:?} {} {} {:?} {} {}", json!(t.setup), json!(t.film), way.size, way.step, way.samples, way.engine, way.painted, if way.painted { &*t.look } else { "" });
    let mut nth: IndexMap<String, usize> = IndexMap::new();
    shots(told, t).into_iter().map(|take| {
        let (a, b) = (take.frames[0], take.frames[1]);
        let u = units.iter().find(|u| u.1 <= a && a <= u.2);
        let key = genga_anime::act::seed_of(&format!("{} {} {} {whole} {}", u.map_or("", |u| &u.0), a - u.map_or(0.0, |u| u.1), b - a, if way.quality == Quality::Keys { take.frame - a } else { 0.0 }));
        let n = nth.entry(take.scene.clone()).or_default();
        *n += 1;
        let name = format!("{}_{:02}_{:08x}", slug(&take.scene), n, key as u32);
        let file = format!("{dir}{}/{name}.{}", way.quality.name(), if way.quality == Quality::Keys { "png" } else { "mp4" });
        let probe = [a, ((a + b) / 2.0).round(), b].iter().flat_map(|f| probe(&s.eval_at(*f))).collect();
        Clip { take, name: format!("{} {name}", way.quality.name()), file, probe }
    }).collect()
}
/// Where the camera is and where things are: tells a shot that was corrected by hand.
fn probe(e: &EvalScene) -> Vec<f32> {
    let mut v: Vec<f32> = e.camera.iter().flat_map(|c| { let m = c.transform; [m.translation.x, m.translation.y, m.translation.z, m.matrix3.z_axis.x, m.matrix3.z_axis.y, m.matrix3.z_axis.z, c.camera.lens / 50.0] }).collect();
    let mut sum = Vec3A::ZERO;
    for (i, x) in e.instances.iter().enumerate() { sum += x.transform.transform_point3a(x.mesh.bounds.center().into()) * (1.0 + (i % 7) as f32) }
    v.extend(sum.to_array());
    v
}
fn alike(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.02)
}
/// The document without anything over the picture.
fn plain(s: &Session) -> Doc {
    let mut d = s.doc.clone();
    d.scene_mut().strips.clear();
    d
}
/// The moving shot as Genga draws it, without sound and words.
fn moving(s: &mut Session, c: &Clip, way: &Way) -> Result<()> {
    let part = c.file.replace(".mp4", ".part.mp4");
    let o = film::Film { path: Some(part.clone()), frame_start: Some(c.take.frames[0] as i32), frame_end: Some(c.take.frames[1] as i32), frame_step: way.step, width: Some(way.size.0), height: Some(way.size.1), look: film::Look { engine: way.engine, samples: Some(way.samples), motion_blur: (way.quality != Quality::Final).then_some(false), ..Default::default() }, sound: false, quality: Some(14), ..Default::default() };
    let d = plain(s);
    let r = with_renderer(s, |_, r, tell| film::render(&d, &o, r, &Default::default(), tell))?;
    // said once, when the shots are put together
    r.warnings.iter().filter(|w| !w.starts_with("encoding on")).for_each(|w| s.note(w.clone()));
    rename(s, &part, &c.file)
}
/// Independent of the folder the document was opened from.
fn full(s: &Session, f: &str) -> String {
    let p = s.doc.resolve_path(f);
    std::path::absolute(&p).unwrap_or(p).to_string_lossy().into_owned()
}
fn rename(s: &Session, from: &str, to: &str) -> Result<()> {
    let to = s.doc.resolve_path(to);
    std::fs::rename(s.doc.resolve_path(from), &to).map_err(|e| Error::io(&to, e))
}
/// The drawing that stands for a shot; painted when somebody can.
fn key(s: &mut Session, t: &Story, c: &Clip, way: &Way) -> Result<()> {
    let d = plain(s);
    let img = with_renderer(s, |_, r, tell| film::pictures(&d, &[c.take.frame], way.size, &film::Look { engine: way.engine, samples: Some(way.samples), motion_blur: Some(false), ..Default::default() }, r, &mut |x| tell(x * 0.3, "")))?.0.remove(0);
    let img = image::DynamicImage::ImageRgba8(img).into_rgb8();
    if !way.painted { save(s, &img, &c.file)?; return Ok(()) }
    let raw = c.file.replace(".png", "_drawn.png");
    save(s, &img, &raw)?;
    paint(s, t, c, &raw, &c.file, true)
}
/// Let the painter go over a picture.
fn paint(s: &mut Session, t: &Story, c: &Clip, from: &str, to: &str, people: bool) -> Result<()> {
    let part = to.replace(".png", ".part.png");
    let (a, b) = (full(s, from), full(s, &part));
    s.sub(&by("gen.repaint"), json!({ "prompt": words(t, c, people), "image": a, "strength": 0.5, "path": b }))?;
    rename(s, &part, to)
}
/// What is to be seen, for a painter who knows nothing of the story.
fn words(t: &Story, c: &Clip, people: bool) -> String {
    let look = if t.look.is_empty() { LOOK } else { &t.look };
    let mut v = vec![look.trim_end_matches('.').to_string()];
    if let Some(p) = t.places.iter().find(|p| p.0.eq_ignore_ascii_case(&c.take.place)) {
        let of = |k: &str| p.1.get(k).and_then(|x| x.as_str()).map(String::from);
        v.push(of("notes").unwrap_or(c.take.place.clone()));
        if let Some(x) = of("time").filter(|x| x != "day") { v.push(x) }
    }
    if people { for (n, m) in &t.cast { if c.take.people.iter().any(|x| x.eq_ignore_ascii_case(n)) { v.push(colors::person(m)) } } } else { v.push("empty, no people".into()) }
    v.join(". ")
}
/// The shot as drawn film: guides out of the scene, painted keys, and drawings between them. Every part is kept.
fn drawn(s: &mut Session, t: &Story, c: &Clip, middle: &Clip, keys: &Way, dir: &str) -> Result<()> {
    let home = format!("{dir}final/{}", c.file.rsplit('/').next().unwrap_or("").trim_end_matches(".mp4"));
    let (a, b) = (c.take.frames[0], c.take.frames[1]);
    if !s.doc.resolve_path(&middle.file).exists() { key(s, t, middle, keys)? }
    // a painted key at the beginning and for every second, so that nothing drifts, and the one that was approved
    let mut at: Vec<f32> = (0..).map(|i| a + i as f32 * t.fps).take_while(|f| *f == a || *f < b - t.fps * 0.6).collect();
    at.retain(|f| *f == a || (f - c.take.frame).abs() > t.fps * 0.4);
    if c.take.frame > a { at.push(c.take.frame) }
    at.sort_by(f32::total_cmp);
    let named: Json = at.iter().map(|f| (format!("k{:04}", (f - a) as i32), json!(f))).collect();
    let mark = s.doc.resolve_path(&format!("{home}/guide.json"));
    let guide: Value = match std::fs::read(&mark).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) => v,
        None => {
            let shape = t.size[1] as f32 / t.size[0] as f32;
            let w = if shape > 1.0 { 480 } else { 832 };
            let mut v = s.sub("film.guides", json!({ "frame_start": a, "frame_end": b, "path": full(s, &format!("{home}/guide")), "fps": t.fps, "width": w, "keys": named, "key_width": keys.size.0 }))?;
            // the last picture may lie a little before the end of the shot
            v["shot"] = json!([a, b]);
            text(&mark, &v.to_string())?;
            v
        }
    };
    let folder = std::path::PathBuf::from(full(s, &format!("{home}/guide")));
    let mut list = Json::new();
    for k in guide["keys"].as_array().into_iter().flatten() {
        let (n, f) = (k["name"].as_str().unwrap_or(""), k["frame"].as_f64().unwrap_or(0.0) as f32);
        let to = if (f - middle.take.frame).abs() < 0.51 { middle.file.clone() } else { format!("{home}/{n}.png") };
        if !s.doc.resolve_path(&to).exists() { paint(s, t, c, &folder.join(k["file"].as_str().unwrap_or("")).to_string_lossy(), &to, true)? }
        list.insert(k["picture"].to_string(), json!(full(s, &to)));
    }
    let place = format!("{home}/place.png");
    if !s.doc.resolve_path(&place).exists() { paint(s, t, c, &folder.join("place/0001.png").to_string_lossy(), &place, false)? }
    let part = c.file.replace(".mp4", ".part.mp4");
    s.sub(&by("gen.motion"), json!({ "guide": folder, "keys": list, "place": { "1": full(s, &place) }, "prompt": words(t, c, true), "path": full(s, &part) }))?;
    rename(s, &part, &c.file)
}
/// The document with the finished shots over the scene, under everything else on the time line.
fn joined(s: &Session, clips: &[&Clip], stills: bool) -> Doc {
    let mut d = s.doc.clone();
    let pics: Vec<Option<String>> = clips.iter().map(|c| stills.then(|| d.add_image(&c.name, Image { filepath: full(s, &c.file), ..Default::default() }))).collect();
    let q = d.scene_mut();
    for x in &mut q.strips { x.channel += 1 }
    for (c, pic) in clips.iter().zip(pics) {
        let kind = match pic {
            Some(image) => StripKind::Image { image, location: [0.5, 0.5], scale: 1.0, opacity: 1.0 },
            None => StripKind::Movie { filepath: full(s, &c.file), offset: 0.0, opacity: 1.0 },
        };
        q.strips.push(Strip { name: c.name.clone(), channel: 0, frame_start: c.take.frames[0], frame_end: c.take.frames[1] + 1.0, mute: false, fade_in: 0.0, fade_out: 0.0, key: None, grade: None, kind });
    }
    q.strips.sort_by_key(|x| x.channel);
    d
}
/// Shots that are in the film no more.
fn tidy(s: &Session, dir: &str, way: &Way, clips: &[Clip]) {
    let folder = s.doc.resolve_path(&format!("{dir}{}", way.quality.name()));
    let used: IndexSet<&str> = clips.iter().filter_map(|c| c.file.rsplit('/').next()).map(|f| f.rsplit_once('.').map_or(f, |x| x.0)).collect();
    for f in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        let base = n.split('.').next().unwrap_or("").trim_end_matches("_drawn").to_string();
        // only names of ours: scene_01_1a2b3c4d
        let ours = base.rsplit_once('_').is_some_and(|(_, h)| h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()));
        if !ours || used.contains(&*base) { continue }
        _ = if f.path().is_dir() { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) };
    }
}
/// A frame of every shot with who says what.
fn overview(clips: &[&Clip], pics: &[RgbImage]) -> Vec<RgbImage> {
    let Some(first) = pics.first() else { return vec![] };
    let columns = if first.width() > first.height() { 4 } else { 7 };
    let w = (1800 - 16 * (columns + 1)) / columns;
    let h = w * first.height() / first.width();
    let mut out = vec![];
    let rows: Vec<_> = clips.iter().zip(pics).enumerate().collect();
    for page in rows.chunks((columns * (2300 / (h + 70)).max(1)) as usize) {
        let mut b = Board::new(1800, page.len().div_ceil(columns as usize) as u32 * (h + 70) + 16, PAPER);
        for (k, (i, (c, p))) in page.iter().enumerate() {
            let (x, y) = (16 + (k as u32 % columns) * (w + 16), 16 + (k as u32 / columns) * (h + 70));
            b.picture(&fit(p, w, h), x as i64, y as i64);
            let mid = x as f32 + w as f32 / 2.0;
            b.write(&format!("{}   {}   {}   {:.1} s", i + 1, c.take.panel.map_or(String::new(), |(i, j)| id(i, j)), c.take.scene, c.take.seconds), mid, (y + h) as f32 + 12.0, 13.0, GREY);
            b.paragraph(&c.take.says, mid, (y + h) as f32 + 22.0, w as f32, 14.0, 2, INK);
        }
        out.push(b.done());
    }
    out
}

/// The painter's operators; in the tests of this file others that need no models.
fn by(op: &str) -> String { if cfg!(test) { op.replace("gen.", "stand_in.") } else { op.into() } }
pub(super) fn register(r: &mut Registry) {
    r.op("story.film", story_film);
    #[cfg(test)]
    tests::stand_ins(r);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    /// Painters that only colour the picture; they are there when the document says so.
    #[derive(Deserialize, JsonSchema)]
    #[serde(transparent)]
    struct Any(Json);
    pub fn stand_ins(r: &mut Registry) {
        r.op("stand_in.status", |s: &mut Session, _: Any| { let w = if s.doc.scene.props.contains_key("painters") { "ready" } else { "missing" }; Ok(json!({ "words_to_picture": w, "scene_to_drawn_film": w })) });
        r.op("stand_in.repaint", |s: &mut Session, p: Any| {
            let of = |k: &str| p.0[k].as_str().unwrap().to_string();
            assert!(of("prompt").contains("ink"), "{}", of("prompt"));
            let mut img = image::open(of("image")).unwrap().into_rgb8();
            for p in img.pixels_mut() { p.0[0] = 255 - p.0[0] / 4 }
            save(s, &img, &of("path"))?;
            Ok(json!({}))
        });
        r.op("stand_in.motion", |s: &mut Session, p: Any| {
            let folder = std::path::PathBuf::from(p.0["guide"].as_str().unwrap());
            for n in ["depth", "lines", "mask", "place"] { assert!(folder.join(n).join("0001.png").exists(), "{n}") }
            let keys = p.0["keys"].as_object().unwrap();
            assert!(keys.contains_key("1") && keys.values().all(|k| std::path::Path::new(k.as_str().unwrap()).exists()), "{keys:?}");
            assert!(std::path::Path::new(p.0["place"]["1"].as_str().unwrap()).exists());
            let g: Value = serde_json::from_slice(&std::fs::read(folder.parent().unwrap().join("guide.json")).unwrap()).unwrap();
            s.sub("film.render", json!({ "path": p.0["path"], "frame_start": g["shot"][0].as_f64().unwrap() as i32, "frame_end": g["shot"][1].as_f64().unwrap() as i32, "width": 128, "height": 72, "engine": "SOLID", "samples": 1, "sound": false }))
        });
    }
    fn story(name: &str) -> (Session, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("genga-story-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut s = Session::new();
        s.doc.path = Some(d.join("a.genga"));
        s.call("story.new", json!({ "title": "Late" })).unwrap();
        s.call("story.set", json!({ "size": [128, 72], "film": { "engine": "SOLID" }, "cast": { "Mira": { "preset": "sailor_girl" } },
            "places": { "Street": { "build": [{ "op": "object.add", "type": "plane", "name": "Road", "size": 20 }] } },
            "scenes": { "Morning": { "place": "Street", "script": ["Mira at [0, 0]", "SHOT wide of Mira", "WAIT 1", "SHOT medium of Mira", "Mira (worried): Too late!"] },
                "Evening": { "place": "Street", "script": ["Mira at [0, 0]", "SHOT wide of Mira", "Mira (sad): Again."] } } })).unwrap();
        (s, d)
    }
    fn film(s: &mut Session, p: Value) -> Value { s.call("story.film", p).unwrap().result }
    #[test]
    fn only_changed_shots_are_made_again() {
        let (mut s, d) = story("again");
        let v = film(&mut s, json!({ "quality": "animatic", "minutes": 0 }));
        assert_eq!((v["finished"].as_u64(), v["of"].as_u64()), (Some(1), Some(3)), "a time limit stops after a shot: {v}");
        let v = film(&mut s, json!({ "quality": "animatic" }));
        assert_eq!((v["made"].as_u64(), v["kept"].as_u64()), (Some(2), Some(1)), "{v}");
        assert!(std::path::Path::new(v["film"].as_str().unwrap()).exists() || d.join(v["film"].as_str().unwrap()).exists());
        let shown = genga_video::Movie::open(v["film"].as_str().unwrap()).unwrap().at(1.0).unwrap();
        assert!(shown.pixels().filter(|p| p.0[1] > 60).count() > 1000, "the shots are in the film");
        // a line of the second scene
        s.call("story.set", json!({ "scenes": { "Evening": { "script": ["Mira at [0, 0]", "SHOT wide of Mira", "Mira (sad): And again."] } } })).unwrap();
        let v = film(&mut s, json!({ "quality": "animatic" }));
        assert_eq!((v["made"].as_u64(), v["kept"].as_u64()), (Some(1), Some(2)), "{v}");
        // a camera corrected by hand
        s.call("shot.set", json!({ "shots": "Shot 02", "size": "close_up" })).unwrap();
        let v = film(&mut s, json!({ "quality": "animatic" }));
        assert_eq!((v["made"].as_u64(), v["kept"].as_u64()), (Some(1), Some(2)), "{v}");
        let files = std::fs::read_dir(s.doc.resolve_path(&format!("{}film/animatic", get(&s).unwrap().folder))).unwrap().count();
        assert_eq!(files, 3, "old shots are taken away");
        _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn painted_final_asks_first() {
        let (mut s, d) = story("paint");
        s.doc.scene_mut().props.insert("painters".into(), json!(true));
        let v = film(&mut s, json!({ "quality": "keys" }));
        assert_eq!(v["painted"], json!(true), "{v}");
        let v = film(&mut s, json!({ "quality": "preview" }));
        assert_eq!(v["made"].as_u64(), Some(0), "the keys are used: {v}");
        let v = film(&mut s, json!({ "quality": "final" }));
        assert!(v["estimate"]["hours"].as_f64().unwrap() > 0.1, "{v}");
        let v = film(&mut s, json!({ "quality": "final", "go": true, "scenes": ["Evening"] }));
        assert_eq!(v["made"].as_u64(), Some(1), "{v}");
        let v = film(&mut s, json!({ "quality": "final", "go": true }));
        assert_eq!((v["made"].as_u64(), v["kept"].as_u64()), (Some(2), Some(1)), "{v}");
        _ = std::fs::remove_dir_all(d);
    }
}
