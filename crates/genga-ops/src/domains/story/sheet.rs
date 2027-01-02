//! One picture to approve: who plays, where, and every shot.

use super::{board::*, data::*, manga, project::plan};
use super::super::{act::Stage, film, strip::with_renderer};
use crate::*;
use image::{RgbImage, RgbaImage};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// The story on one picture, to show to the user before the film is made: the cast beside the pictures it was made after, the places, and a frame of every shot with who says what; for a manga each shot stands beside its panel. Makes the film in the document first, as film.plan does (only what has changed). Long stories get several pictures.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SheetParams {
    /// only these scenes, by name; default all
    scenes: Option<Vec<String>>,
    /// default: sheet_1.jpg ... in the story's folder
    path: Option<String>,
    /// default TOON
    engine: Option<String>,
}
const WIDE: u32 = 1800;
const EDGE: f32 = 36.0;

fn sheet(s: &mut Session, p: SheetParams) -> Result<Value> {
    let t = get(s)?;
    if t.cast.is_empty() && t.scenes.is_empty() { return Err(Error::invalid("there is nothing to show yet: story.set fills in cast, places and scenes")) }
    for n in p.scenes.iter().flatten() { if !t.scenes.iter().any(|x| x.name.eq_ignore_ascii_case(n)) { return Err(Error::not_found("scene", n, t.scenes.iter().map(|x| &*x.name))) } }
    let film = make(s, &t)?;
    let shots = shots(&film, &t);
    let shown: Vec<&Take> = shots.iter().filter(|x| p.scenes.as_ref().is_none_or(|v| v.iter().any(|n| n.eq_ignore_ascii_case(&x.scene)))).collect();
    let shape = t.size[1] as f32 / t.size[0] as f32;
    let manga = !t.pages.is_empty();
    let columns = match (manga, shape > 1.0) { (true, false) => 3, (true, true) => 5, (false, false) => 4, (false, true) => 7 };
    let cell = (WIDE as f32 - 2.0 * EDGE - 16.0 * (columns - 1) as f32) / columns as f32;
    let fw = if manga { cell * 0.6 } else { cell };
    let (fw, fh) = ((fw / 2.0) as u32 * 2, (fw * shape / 2.0) as u32 * 2);
    let engine = p.engine.as_deref().unwrap_or("TOON").to_uppercase();
    let look = film::Look { engine: Some(serde_json::from_value(json!(engine)).map_err(|_| Error::not_found("engine", &engine, ["TOON", "FAST", "PATH", "SOLID"]))?), samples: Some(8), motion_blur: Some(false), ..Default::default() };
    let mut at: Vec<f32> = shown.iter().map(|x| x.frame).collect();
    // a wide look at every place, from the shot that shows most of it
    let homes: Vec<(String, Option<f32>)> = t.places.keys().map(|n| (n.clone(), shots.iter().filter(|x| x.place.eq_ignore_ascii_case(n)).min_by_key(|x| x.far).map(|x| x.frame))).collect();
    at.extend(homes.iter().filter_map(|h| h.1));
    let frames: Vec<RgbImage> = if at.is_empty() { vec![] } else {
        // the picture alone: words are written beside it
        let keep = s.doc.clone();
        s.doc.scene_mut().strips.retain(|x| !matches!(x.kind, StripKind::Text(_)));
        let r = with_renderer(s, |doc, r, progress| film::pictures(doc, &at, (fw, fh), &look, r, &mut |x| progress(x, "frames of the shots")));
        s.doc = keep;
        r?.0.into_iter().map(|i| image::DynamicImage::ImageRgba8(i).into_rgb8()).collect()
    };
    let mut parts: Vec<RgbImage> = vec![title(&t, &film)];
    if p.scenes.is_none() {
        parts.push(people(s, &t)?);
        if !t.places.is_empty() { parts.push(places(s, &t, &homes, &frames[shown.len().min(frames.len())..])?) }
    }
    let mut page = 0;
    let mut pic: Option<(usize, RgbImage)> = None;
    for x in &t.scenes {
        let mine: Vec<(usize, &&Take)> = shown.iter().enumerate().filter(|y| y.1.scene == x.name).collect();
        if mine.is_empty() { continue }
        for (i, row) in mine.chunks(columns).enumerate() {
            let words = 92.0;
            let top = if i == 0 { 46.0 } else { 0.0 };
            let mut b = Board::new(WIDE, (top + fh as f32 + words) as u32, PAPER);
            if i == 0 {
                let sec: f32 = mine.iter().map(|y| y.1.seconds).sum();
                page += 1;
                b.write(&format!("{page}.  {}   ·   {}   ·   {sec:.0} s", x.name, if x.place.is_empty() { "no place" } else { &x.place }), WIDE as f32 / 2.0, 24.0, 21.0, INK);
            }
            for (k, (n, y)) in row.iter().enumerate() {
                let left = EDGE + k as f32 * (cell + 16.0);
                let mut mid = left + cell / 2.0;
                if manga {
                    if let Some((i, j)) = y.panel {
                        if pic.as_ref().is_none_or(|p| p.0 != i) { pic = Some((i, load(s, &t.pages[i].file)?)) }
                        let c = fit(&manga::crop(&t, i, j, &pic.as_ref().unwrap().1, false).0, (cell * 0.38) as u32, fh);
                        b.picture(&c, (left + cell * 0.38 - c.width() as f32) as i64, (top + (fh - c.height()) as f32 / 2.0) as i64);
                    }
                    mid = left + cell * 0.4 + fw as f32 / 2.0;
                }
                b.picture(&frames[*n], (mid - fw as f32 / 2.0) as i64, top as i64);
                let y0 = top + fh as f32 + 4.0;
                b.write(&format!("{}{}   {:.1} s", y.panel.map_or(String::new(), |(i, j)| format!("{}   ", id(i, j))), y.what, y.seconds), left + cell / 2.0, y0 + 9.0, 14.0, GREY);
                b.paragraph(&y.says, left + cell / 2.0, y0 + 20.0, cell, 15.0, 3, INK);
            }
            parts.push(b.done());
        }
    }
    // pages of about the same height
    let mut files = vec![];
    let mut rest = parts.into_iter().peekable();
    while rest.peek().is_some() {
        let mut v = vec![];
        let mut h = 0;
        while let Some(x) = rest.next_if(|x| v.is_empty() || h + x.height() < 2300) { h += x.height(); v.push(x) }
        let mut b = Board::new(WIDE, h + 24, PAPER);
        let mut y = 12;
        for x in &v { b.picture(x, 0, y); y += x.height() as i64 }
        let n = files.len() + 1;
        let path = p.path.clone().map_or(format!("{}sheet_{n}.jpg", t.folder), |f| if n == 1 { f } else { let (a, e) = f.rsplit_once('.').unwrap_or((&f, "jpg")); format!("{a}_{n}.{e}") });
        files.push(json!(save(s, &b.done(), &path)?));
    }
    let holes = holes(s, &t, &shown);
    Ok(json!({ "seconds": film["seconds"], "shots": shown.len(), "pictures": files, "faults": holes, "next": if t.auto { "correct what is wrong, then story.film" } else { "correct what is wrong, then show it to the user together with story.film {\"quality\": \"animatic\"} and wait for a yes" } }))
}
/// Shots in a room that show the sky where a wall should be, or are taken from outside.
fn holes(s: &mut Session, t: &Story, shown: &[&Take]) -> Vec<String> {
    let mut out = vec![];
    let mut stages: IndexMap<&str, Option<Stage>> = IndexMap::new();
    let now = s.doc.scene.frame_current;
    for x in shown {
        let stage = stages.entry(&*x.place).or_insert_with(|| {
            s.doc.scene_mut().frame_current = x.frame;
            let g = Stage::new(s);
            // a room has a ceiling and at least two walls
            let up = g.hit(vec3(0.0, 0.0, 1.9), Vec3::Z, 8.0, &[]).is_some();
            let sides = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y].iter().filter(|d| g.hit(vec3(0.0, 0.0, 1.8), **d, 25.0, &[]).is_some()).count();
            (up && sides >= 2).then_some(g)
        });
        let painted = t.places.iter().any(|p| p.0.eq_ignore_ascii_case(&x.place) && p.1.get("how") == Some(&json!("painted")));
        if stage.is_none() && !painted { continue }
        let e = s.eval_at(x.frame);
        let Some(c) = &e.camera else { continue };
        if painted {
            let wide = 2.0 * (18.0 / c.camera.lens).atan().to_degrees();
            if wide > 66.0 { out.push(format!("scene \"{}\", {}: the picture painted around \"{}\" repeats itself from so far: a closer size (medium_wide), or `lens` 35", x.scene, x.what, x.place)) }
            continue;
        }
        let Some(g) = stage else { continue };
        let (r, o) = (c.transform.matrix3, Vec3::from(c.transform.translation));
        let q = &s.doc.scene.render;
        let (w, h) = (q.resolution_x as f32, q.resolution_y as f32);
        let half = 18.0 / c.camera.lens / w.max(h);
        let mut free = 0;
        for i in 0..12 { for j in 0..8 {
            let v = r * Vec3A::new(((i as f32 + 0.5) / 6.0 - 1.0) * half * w, ((j as f32 + 0.5) / 4.0 - 1.0) * half * h, -1.0);
            free += g.hit(o, v.normalize().into(), 500.0, &[]).is_none() as usize;
        } }
        if g.hit(o, Vec3::Z, 8.0, &[]).is_none() { out.push(format!("scene \"{}\", {}: the camera stands outside of the room \"{}\": a closer size, or a larger room", x.scene, x.what, x.place)) }
        else if free > 10 { out.push(format!("scene \"{}\", {}: {} % of the picture is sky where a wall of \"{}\" should be: build all four walls", x.scene, x.what, free * 100 / 96, x.place)) }
    }
    s.doc.scene_mut().frame_current = now;
    out
}
/// Make the film in the document and describe it as film.check does.
pub fn make(s: &mut Session, t: &Story) -> Result<Value> {
    if t.scenes.iter().all(|x| x.script.is_empty()) { return Ok(Value::Null) }
    let p = plan(t, s);
    s.sub("film.plan", Value::Object(p.clone())).map_err(|e| Error::invalid(format!("{e}\nstory.check lists everything that is open")))?;
    s.sub("film.check", Value::Object(p))
}
/// One shot of the film.
#[derive(Clone)]
pub struct Take { pub scene: String, pub people: Vec<String>, pub place: String, pub what: String, pub says: String, pub seconds: f32, pub frame: f32, pub frames: [f32; 2], pub panel: Option<(usize, usize)>, far: usize }
pub fn shots(film: &Value, t: &Story) -> Vec<Take> {
    let mut v = vec![];
    for x in film["scenes"].as_array().into_iter().flatten() {
        let says: Vec<(f64, String, String)> = x["lines"].as_array().into_iter().flatten().filter_map(|l| Some((l["start"].as_f64()?, l["says"].as_str()?.to_string(), l["who"].as_str().unwrap_or("").to_string()))).collect();
        for q in x["shots"].as_array().into_iter().flatten() {
            let (a, b) = (q["frames"][0].as_f64().unwrap_or(1.0) as f32, q["frames"][1].as_f64().unwrap_or(1.0) as f32);
            let (from, sec) = (q["start"].as_f64().unwrap_or(0.0), q["seconds"].as_f64().unwrap_or(0.0));
            let text = |k: &str| match &q[k] { Value::String(s) => s.replace('_', " "), Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "), _ => String::new() };
            let size = text("size");
            v.push(Take {
                scene: x["ref"].as_str().unwrap_or("").into(),
                people: match &q["subject"] { Value::String(n) => vec![n.clone()], Value::Array(a) => a.iter().filter_map(|x| Some(x.as_str()?.to_string())).collect(), _ => vec![] },
                place: x["place"].as_str().unwrap_or("").into(),
                far: genga_anime::shot::Size::parse(&size).map_or(3, |z| z as usize),
                what: [size, text("subject"), text("move")].into_iter().filter(|x| !x.is_empty() && x != "static").collect::<Vec<_>>().join(" · "),
                says: says.iter().filter(|l| l.0 >= from - 0.05 && l.0 < from + sec - 0.05).map(|l| if l.2.is_empty() { l.1.clone() } else { format!("{}: {}", l.2, l.1) }).collect::<Vec<_>>().join("  "),
                seconds: sec as f32, frame: (a + (b - a) * 0.4).round(), frames: [a, b],
                panel: q["ref"].as_str().and_then(|r| t.panel(r).ok()),
            });
        }
    }
    v
}
fn title(t: &Story, film: &Value) -> RgbImage {
    let words = if t.text.is_empty() { String::new() } else { t.text.clone() };
    let lines = wrap(&words, (WIDE as f32 - 300.0) / 17.0).len().min(5) as f32;
    let mut b = Board::new(WIDE, (84.0 + lines * 17.0 * 1.3 + 14.0) as u32, PAPER);
    b.write(&t.title, WIDE as f32 / 2.0, 34.0, 38.0, INK);
    let sec = film["seconds"].as_f64().map_or(String::new(), |x| format!("{x:.0} seconds   ·   "));
    b.write(&format!("{sec}{} x {}   ·   {}{}", t.size[0], t.size[1], t.language, if t.pages.is_empty() { String::new() } else { format!("   ·   after {} pages", t.pages.len()) }), WIDE as f32 / 2.0, 68.0, 15.0, GREY);
    b.paragraph(&words, WIDE as f32 / 2.0, 84.0, WIDE as f32 - 300.0, 17.0, 5, INK);
    b.done()
}
/// The pictures somebody was made after, as they are kept: files or panels.
pub fn references(s: &Session, t: &Story, m: &Json) -> Vec<RgbImage> {
    let list: Vec<String> = m.get("pictures").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    list.iter().filter_map(|f| match t.panel(f) { Ok((i, k)) if !f.contains('/') => Some(manga::crop(t, i, k, &load(s, &t.pages[i].file).ok()?, false).0), _ => load(s, f).ok() }).collect()
}
fn people(s: &mut Session, t: &Story) -> Result<RgbImage> {
    let folk: Vec<(&String, &Json)> = t.cast.iter().filter(|c| !c.0.eq_ignore_ascii_case("narrator")).collect();
    let per = folk.len().clamp(3, 5);
    let cell = (WIDE as f32 - 2.0 * EDGE) / per as f32;
    let h = 330.0;
    let rows = folk.len().div_ceil(per).max(1);
    let mut b = Board::new(WIDE, (rows as f32 * (h + 86.0)) as u32, PAPER);
    for (i, (n, c)) in folk.iter().enumerate() {
        let (x, y) = (EDGE + (i % per) as f32 * cell, (i / per) as f32 * (h + 86.0));
        let refs: Vec<RgbImage> = references(s, t, c).iter().take(1).map(|r| fit(r, (cell * 0.46) as u32, h as u32)).collect();
        // whole and close, beside the picture they were made after
        let views = [Portrait { trim: true, ..Portrait::default() }, Portrait { size: "close_up".into(), side: Some("front".into()), width: 480, height: 560, ..Portrait::default() }];
        let room = cell - 24.0 - refs.iter().map(|r| r.width() as f32 + 8.0).sum::<f32>();
        let me: Vec<RgbImage> = portrait(s, t, n, c, &views)?.iter().zip([0.42, 0.56]).map(|(i, k)| fit(i, (room * k) as u32, h as u32)).collect();
        let all: f32 = refs.iter().chain(&me).map(|r| r.width() as f32 + 8.0).sum::<f32>() - 8.0;
        let mut at = x + (cell - all) / 2.0;
        for r in refs.iter().chain(&me) { b.picture(r, at as i64, (y + (h - r.height() as f32) / 2.0) as i64); at += r.width() as f32 + 8.0 }
        b.write(n, x + cell / 2.0, y + h + 14.0, 21.0, INK);
        let end = b.paragraph(c.get("role").and_then(|r| r.as_str()).unwrap_or(""), x + cell / 2.0, y + h + 28.0, cell - 24.0, 15.0, 2, INK);
        if let Some(v) = c.get("voice").and_then(|v| v["like"].as_str()) { b.paragraph(&format!("voice: {v}"), x + cell / 2.0, end, cell - 24.0, 13.0, 1, GREY); }
    }
    Ok(b.done())
}
fn places(s: &Session, t: &Story, homes: &[(String, Option<f32>)], frames: &[RgbImage]) -> Result<RgbImage> {
    let per = homes.len().clamp(2, 3);
    let cell = (WIDE as f32 - 2.0 * EDGE) / per as f32;
    let h = 210.0;
    let mut b = Board::new(WIDE, (homes.len().div_ceil(per) as f32 * (h + 44.0)) as u32, PAPER);
    let mut frames = frames.iter();
    for (i, (n, at)) in homes.iter().enumerate() {
        let (x, y) = (EDGE + (i % per) as f32 * cell, (i / per) as f32 * (h + 44.0));
        let mut all: Vec<RgbImage> = references(s, t, &t.places[n]).iter().take(1).map(|r| fit(r, (cell * 0.47) as u32, h as u32)).collect();
        if at.is_some() && let Some(f) = frames.next() { all.push(fit(f, (cell * 0.47) as u32, h as u32)) }
        let w: f32 = all.iter().map(|r| r.width() as f32 + 8.0).sum::<f32>() - 8.0;
        let mut at = x + (cell - w) / 2.0;
        for r in &all { b.picture(r, at as i64, (y + (h - r.height() as f32) / 2.0) as i64); at += r.width() as f32 + 8.0 }
        b.write(n, x + cell / 2.0, y + h + 16.0, 19.0, INK);
    }
    Ok(b.done())
}

/// From where somebody is shown.
#[derive(Clone)]
pub struct Portrait { pub size: String, pub side: Option<String>, pub angle: Option<String>, pub width: u32, pub height: u32, pub feeling: Option<String>, /** nothing around the figure */ pub trim: bool }
impl Default for Portrait {
    fn default() -> Self {
        Portrait { size: "wide".into(), side: None, angle: None, width: 480, height: 860, feeling: None, trim: false }
    }
}
/// Somebody of the cast alone before a plain ground, drawn as in the film.
pub fn portrait(s: &mut Session, t: &Story, name: &str, c: &Json, views: &[Portrait]) -> Result<Vec<RgbImage>> {
    let mut u = Session::with(Doc::empty());
    u.recording = false;
    u.doc.path = s.doc.path.clone();
    let mut look: Json = plan(&Story { cast: IndexMap::from_iter([(name.to_string(), c.clone())]), scenes: vec![], ..t.clone() }, s)["cast"][name].as_object().cloned().unwrap_or_default();
    look.remove("step");
    if let Some(o) = look.get("object").and_then(|o| o.as_str()).map(String::from) {
        // made by hand in the document: the document with nothing else to see
        u = Session::with(s.doc.bare());
        u.recording = false;
        let keep = u.doc.with_descendants(&o);
        for n in u.doc.objects.keys().cloned().collect::<Vec<_>>() { if !keep.contains(&n) { u.doc.object_mut(&n)?.hide_render = true } }
    }
    let r = (|| -> Result<Vec<RgbaImage>> {
        let who = if let Some(o) = look.get("object").and_then(|o| o.as_str()) { o.to_string() } else if let Some(f) = look.get("file").cloned() {
            u.sub("file.import", json!({ "path": f }))?;
            u.doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|x| x.0.clone()).ok_or_else(|| Error::invalid(format!("{f} holds no character with a skeleton")))?
        } else {
            look.insert("name".into(), json!(name));
            u.sub("character.create", Value::Object(look.clone()))?["name"].as_str().unwrap_or(name).to_string()
        };
        u.sub("world.set", json!({ "anime": "day" }))?;
        if let Some(r) = s.take_renderer() { u.give_renderer(r) }
        views.iter().enumerate().map(|(i, how)| {
            let f = 14.0 + 40.0 * i as f32;
            if let Some(x) = &how.feeling { u.sub("act.emotion", json!({ "character": who, "expression": x, "frame_start": f - 13.0 }))?; }
            let d = u.doc.scene_mut();
            d.frame_current = f;
            d.view.view_transform = ViewTransform::Standard;
            let q = &mut d.render;
            (q.resolution_x, q.resolution_y, q.resolution_percentage) = (how.width, how.height, 100);
            (q.engine, q.samples, q.film_transparent, q.use_motion_blur) = (Engine::Toon, 16, true, false);
            let mut p = json!({ "subject": who, "size": how.size, "frame_start": f - 13.0, "frame_end": f + 26.0 });
            if let Some(x) = &how.side { p["side"] = json!(x) }
            if let Some(x) = &how.angle { p["angle"] = json!(x) }
            u.sub("shot.add", p)?;
            // light from beside the camera, so that the colours are seen and not their shadow side
            let front = u.eval().camera.as_ref().map_or(0.0, |k| k.transform.translation.y.atan2(k.transform.translation.x)) - 0.35;
            if i > 0 { u.sub("object.delete", json!({ "objects": ["Sun"] }))?; }
            u.sub("light.add", json!({ "type": "SUN", "name": "Sun", "location": [front.cos() * 5.0, front.sin() * 5.0, 5.0], "target": [0, 0, 1.2], "energy": 3.2, "angle": 0, "color": "#fff4de" }))?;
            let e = u.eval();
            u.renderer()?.picture(&e)
        }).collect()
    })();
    if let Some(r) = u.take_renderer() { s.give_renderer(r) }
    let list = r.map_err(|e| Error::invalid(format!("{name}: {e}")))?;
    let ground = [226u32, 230, 236];
    Ok(list.into_iter().zip(views).map(|(img, how)| {
        let img = if how.trim { trimmed(&img, 14) } else { img };
        RgbImage::from_fn(img.width(), img.height(), |x, y| { let c = img.get_pixel(x, y).0; let a = c[3] as u32; image::Rgb([0, 1, 2].map(|i| ((c[i] as u32 * a + ground[i] * (255 - a)) / 255) as u8)) })
    }).collect())
}
/// Without what is empty around it, but for a small edge.
fn trimmed(img: &RgbaImage, edge: u32) -> RgbaImage {
    let mut b = [u32::MAX, u32::MAX, 0, 0];
    for (x, y, p) in img.enumerate_pixels() { if p.0[3] > 20 { b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)] } }
    if b[0] > b[2] { return img.clone() }
    let (l, t) = (b[0].saturating_sub(edge), b[1].saturating_sub(edge));
    image::imageops::crop_imm(img, l, t, (b[2] + edge + 1).min(img.width()) - l, (b[3] + edge + 1).min(img.height()) - t).to_image()
}

pub(super) fn register(r: &mut Registry) {
    r.op("story.sheet", sheet);
}
