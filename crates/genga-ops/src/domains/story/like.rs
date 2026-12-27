//! People and places after a picture.

use super::{board::*, colors, data::*, manga, sheet::{Portrait, portrait}};
use crate::*;
use image::{RgbImage, imageops};
use genga_anime::character::presets;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Build a member of the cast after a picture. You look at the picture and choose the words: `look` takes what character.create takes (age, hair, eyes, outfit ...; character.presets lists the words). The colours of hair, eyes, skin and clothes are measured in the picture. The answer shows picture and character side by side at the same angle: compare haircut, eyes, clothes, and call it again with what has to change; two or three times is normal. In a black-and-white drawing you choose the colours in `look`; they stay the same in every scene.
///
/// `{"name": "Mira", "image": "mira.png", "look": {"age": 16, "hair": {"style": "bob", "fringe": "blunt"}, "outfit": "school_sailor"}, "side": "three_quarter left"}`
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CharacterLike {
    name: String,
    /// a picture file; default: the one this person was made after before
    image: Option<String>,
    /// or a panel of the manga: "p1.3"
    panel: Option<String>,
    /// where the person is in the picture: [left, top, right, bottom] from 0 to 1
    #[serde(rename = "box")]
    area: Option<[f32; 4]>,
    /// words for character.create; merged with what is there
    look: Option<Json>,
    /// where to measure, [x, y] from 0 to 1 of the picture: {"hair": [0.5, 0.1], "eyes": ..., "skin": ..., "top": ..., "over": ..., "bottom": ..., "shoes": ..., "socks": ...}. Points that you set are safer than the ones that are guessed
    #[schemars(with = "Option<std::collections::BTreeMap<String, [f32; 2]>>")]
    points: Option<IndexMap<String, [f32; 2]>>,
    /// false: no colours from the picture
    measure: Option<bool>,
    /// how the person is turned in the picture: "front" (default), "three_quarter left", "profile right", "back"
    side: Option<String>,
    /// "low", "high"; default eye level
    angle: Option<String>,
    /// how much the picture shows: "wide" (whole figure, default), "medium", "medium_close", "close_up"
    size: Option<String>,
    role: Option<String>,
    /// how the voice sounds: "a girl of 16, bright, a little hoarse"
    voice: Option<Value>,
}
const SPOTS: [&str; 8] = ["hair", "eyes", "skin", "top", "over", "bottom", "shoes", "socks"];

/// The picture a person or place is made after, and the name it is kept under.
fn source(s: &Session, t: &Story, image: Option<&str>, panel: Option<&str>, had: Option<&Json>) -> Result<(RgbImage, String)> {
    if let Some(p) = panel {
        let (i, k) = t.panel(p)?;
        return Ok((manga::crop(t, i, k, &load(s, &t.pages[i].file)?, false).0, id(i, k)));
    }
    if let Some(f) = image {
        if t.panel(f).is_ok() && !f.contains(['/', '.']) { return source(s, t, None, Some(f), None) }
        let f = kept(s, f)?;
        return Ok((load(s, &f)?, f));
    }
    let was: Vec<String> = had.and_then(|m| m.get("pictures")).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    match was.first() {
        Some(f) if t.panel(f).is_ok() && !f.contains('/') => source(s, t, None, Some(f), None),
        Some(f) => source(s, t, Some(f), None, None),
        None => Err(Error::invalid("after which picture? \"image\": a file, or \"panel\": \"p1.3\"")),
    }
}
fn area(b: Option<[f32; 4]>) -> Result<[f32; 4]> {
    let b = b.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    if !(b[0] >= -0.01 && b[1] >= -0.01 && b[2] <= 1.01 && b[3] <= 1.01 && b[2] - b[0] > 0.02 && b[3] - b[1] > 0.02) { return Err(Error::invalid(format!("the box is [left, top, right, bottom] from 0 to 1 of the picture, not {b:?}"))) }
    Ok(b.map(|v| v.clamp(0.0, 1.0)))
}
fn part(img: &RgbImage, b: [f32; 4]) -> RgbImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    imageops::crop_imm(img, (b[0] * w) as u32, (b[1] * h) as u32, (((b[2] - b[0]) * w) as u32).max(1), (((b[3] - b[1]) * h) as u32).max(1)).to_image()
}
fn character_like(s: &mut Session, p: CharacterLike) -> Result<Value> {
    let mut t = get(s)?;
    let key = t.person(&p.name).cloned().unwrap_or(p.name.clone());
    let mut c = t.cast.get(&key).cloned().unwrap_or_default();
    let (img, from) = source(s, &t, p.image.as_deref(), p.panel.as_deref(), Some(&c))?;
    let b = area(p.area)?;
    // ---- words
    if let Some(l) = p.look {
        let known = &registry().get("character.create")?.schema["properties"];
        if let Some(k) = l.keys().find(|k| known.get(&***k).is_none()) { return Err(Error::invalid(format!("look: {}", Error::not_found("word", k, known.as_object().into_iter().flatten().map(|x| &**x.0))))) }
        let mut v = Value::Object(c);
        genga_anime::character::spec::merge(&mut v, &Value::Object(l));
        c = v.as_object().cloned().unwrap_or_default();
    }
    if let Some(r) = p.role { c.insert("role".into(), json!(r)); }
    if let Some(v) = &p.voice { c.insert("voice".into(), super::voice::given(s, v)?); }
    let mut files: Vec<String> = c.get("pictures").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    files.retain(|f| *f != from);
    files.insert(0, from.clone());
    c.insert("pictures".into(), json!(files));
    // ---- colours
    let mut measured = Json::new();
    let mut marks: Vec<(&str, [f32; 2])> = vec![];
    if p.measure != Some(false) && !c.contains_key("file") {
        if colors::grey(&part(&img, b)) {
            if p.points.is_some() { s.note("the picture is black and white: no colours can be measured; choose them in `look`, {\"hair\": {\"color\": \"#3a2a22\"}}") }
            else { s.note("the picture is black and white: choose the colours in `look`; they stay the same in every scene") }
        } else {
            let given = p.points.unwrap_or_default();
            if let Some(k) = given.keys().find(|k| !SPOTS.contains(&&***k)) { return Err(Error::not_found("part to measure", k, SPOTS)) }
            marks = colors::body(&img, b).into_iter().filter(|m| !given.contains_key(m.0)).collect();
            marks.extend(given.iter().map(|(k, v)| (*SPOTS.iter().find(|x| **x == *k).unwrap(), *v)));
            if marks.is_empty() { s.note("no face was found in the picture, so nothing was measured: set `points`, or `box` around the person") }
            for (k, at) in &marks { measured.insert(k.to_string(), json!(colors::hex(colors::at(&img, *at, (b[3] - b[1]) * if *k == "eyes" { 0.004 } else { 0.012 })))); }
        }
    }
    dye(&mut c, &measured);
    if !measured.is_empty() { c.insert("colors".into(), Value::Object(measured.clone())); }
    // ---- side by side
    let left = part(&img, b);
    let h = 900u32;
    let left = fit(&left, 1100, h);
    let how = Portrait { size: p.size.unwrap_or("wide".into()), side: p.side.or(Some("front".into())), angle: p.angle, width: left.width().clamp(300, 1100) / 2 * 2, height: left.height().max(200) / 2 * 2, feeling: None, trim: false };
    let mut u = t.clone();
    u.cast.insert(key.clone(), c.clone());
    let me = portrait(s, &u, &key, &c, &[how])?.remove(0);
    let mut o = Board::new(left.width() + me.width() + 36, left.height().max(me.height()) + 76, PAPER);
    o.picture(&left, 12, 40);
    o.picture(&me, left.width() as i64 + 24, 40);
    o.write("the picture", 12.0 + left.width() as f32 / 2.0, 20.0, 18.0, GREY);
    o.write(&key, 24.0 + left.width() as f32 + me.width() as f32 / 2.0, 20.0, 20.0, INK);
    for (k, at) in &marks {
        let q = [(at[0] - b[0]) / (b[2] - b[0]), (at[1] - b[1]) / (b[3] - b[1])];
        if q.iter().any(|v| !(0.0..=1.0).contains(v)) { continue }
        o.plate(k, 12.0 + q[0] * left.width() as f32 + 5.0, 40.0 + q[1] * left.height() as f32 - 9.0, 13.0, BLUE);
        let c = [12.0 + q[0] * left.width() as f32, 40.0 + q[1] * left.height() as f32];
        o.block([c[0] - 4.0, c[1] - 4.0, c[0] + 4.0, c[1] + 4.0], RED);
    }
    let mut x = 16.0;
    let y = o.canvas.img.height() as f32 - 28.0;
    for (k, v) in &measured {
        let text = format!("{k} {}", v.as_str().unwrap_or(""));
        let rgb = Color::parse(v.as_str().unwrap_or("#888888"));
        o.block([x, y, x + 22.0, y + 20.0], rgb);
        let w = wide(&text) * 14.0;
        o.write(&text, x + 30.0 + w / 2.0, y + 10.0, 14.0, INK);
        x += w + 52.0;
    }
    let file = save(s, &o.done(), &format!("{}look/{}.jpg", t.folder, slug(&key)))?;
    t.cast.insert(key.clone(), c.clone());
    put(s, &t)?;
    let words: Json = c.into_iter().filter(|(k, _)| k != "pictures" && k != "colors").collect();
    Ok(json!({ "name": key, "measured": measured, "cast": words, "pictures": [file], "next": "compare both: hair, eyes, clothes, age, colours. Correct with character.like {\"name\": ..., \"look\": {...}} or `points`; then the next one" }))
}
struct Color;
impl Color {
    fn parse(h: &str) -> [u8; 3] {
        let n = u32::from_str_radix(h.trim_start_matches('#'), 16).unwrap_or(0x888888);
        [(n >> 16) as u8, (n >> 8) as u8, n as u8]
    }
}
/// Measured colours into the description. A piece of clothing needs its kind next to its colour.
fn dye(c: &mut Json, by: &Json) {
    let object = |v: Option<&Value>, word: &str| -> Json { match v { Some(Value::Object(m)) => m.clone(), Some(Value::String(s)) => Json::from_iter([(word.to_string(), json!(s))]), _ => Json::new() } };
    let preset = c.get("preset").and_then(|p| p.as_str()).and_then(|p| presets::cast().get(p).cloned()).unwrap_or(json!({}));
    if let Some(x) = by.get("skin") { c.insert("skin".into(), x.clone()); }
    for k in ["hair", "eyes"] { if let Some(x) = by.get(k) { let mut m = object(c.get(k), if k == "hair" { "style" } else { "shape" }); m.insert("color".into(), x.clone()); c.insert(k.into(), Value::Object(m)); } }
    let mut fit = object(c.get("outfit").or(preset.get("outfit")), "preset");
    let set = fit.get("preset").and_then(|p| p.as_str()).and_then(|p| presets::outfits().get(p).cloned()).unwrap_or(json!({}));
    let mut any = false;
    for k in ["top", "over", "bottom", "shoes", "socks"] {
        let Some(x) = by.get(k) else { continue };
        // what is seen on the chest of somebody in a jacket is the jacket
        let k = if k == "top" && !by.contains_key("over") && (fit.contains_key("over") || set.get("over").is_some()) { "over" } else { k };
        let Some(piece) = fit.get(k).or(set.get(k)) else { continue };
        let mut m = object(Some(piece), "type");
        m.insert("color".into(), x.clone());
        fit.insert(k.into(), Value::Object(m));
        any = true;
    }
    if any { c.insert("outfit".into(), Value::Object(fit)); }
}

/// Make a place of the story after a picture. Two ways:
///
/// Built: `build` is a list of operators (floor, walls, assets with recipe.run, a sky with light.rig), the picture is what to compare with. Best when people walk about, sit down, open doors, and for black-and-white panels.
///
/// Painted (without `build`): the picture itself becomes the place. Its lower part lies on the ground, its upper part stands behind the people, and it goes on mirrored around them, so that the camera may turn and move a little; people stand on it and throw shadows. Say where the horizon is: the height, 0 to 1 from the top, where the lines of the floor would meet. The picture should show no people, no text.
///
/// The answer shows the picture beside the place with a figure in it, and the main colours of the picture to build with.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlaceLike {
    name: String,
    image: Option<String>,
    /// or a panel of the manga
    panel: Option<String>,
    /// only this part of the picture
    #[serde(rename = "box")]
    area: Option<[f32; 4]>,
    /// operators, as in film.plan
    build: Option<Vec<Value>>,
    /// names for spots: {"door": [3, 1]}
    marks: Option<Json>,
    /// painted: 0 to 1 from the top; default 0.5
    horizon: Option<f32>,
    /// painted: metres to what stands behind; 6 for a room, 14 for a street (default), 40 for a wide land
    distance: Option<f32>,
    /// painted: metres above the ground the picture is seen from; default 1.5
    eye: Option<f32>,
    /// "day" (default), "sunset", "night": the light on the people
    time: Option<String>,
    /// from where the place is compared with the picture: {"location": [0, -6, 1.5], "target": [0, 0, 1.2], "lens": 32}
    camera: Option<Json>,
}
fn place_like(s: &mut Session, p: PlaceLike) -> Result<Value> {
    let mut t = get(s)?;
    let key = t.places.keys().find(|k| k.eq_ignore_ascii_case(&p.name)).cloned().unwrap_or(p.name.clone());
    let mut c = t.places.get(&key).cloned().unwrap_or_default();
    let (img, from) = source(s, &t, p.image.as_deref(), p.panel.as_deref(), Some(&c))?;
    let b = area(p.area)?;
    let img = if p.area.is_some() { part(&img, b) } else { img };
    c.insert("pictures".into(), json!([from]));
    if let Some(m) = p.marks { c.insert("marks".into(), Value::Object(m)); }
    let time = p.time.or(c.get("time").and_then(|t| t.as_str().map(String::from))).unwrap_or("day".into());
    let light = match &*time.to_lowercase() { "day" | "morning" | "noon" => "anime_day", "sunset" | "evening" | "dusk" | "dawn" => "anime_sunset", "night" => "anime_night", x => return Err(Error::not_found("time", x, ["day", "sunset", "night"])) };
    c.insert("time".into(), json!(time));
    let eye = p.eye.unwrap_or(1.5);
    let painted = p.build.is_none() && (c.get("build").is_none() || c.get("how") == Some(&json!("painted")) || p.horizon.is_some());
    if let Some(v) = p.build { c.insert("build".into(), json!(v)); c.insert("how".into(), json!("built")); }
    else if painted {
        let file = if p.area.is_some() || p.panel.is_some() || t.panel(&from).is_ok() { let f = format!("{}pictures/{}.png", t.folder, slug(&key)); save(s, &img, &f)?; f } else { from.clone() };
        if !t.pages.is_empty() && t.panel(&from).is_ok() { s.note("a panel has people and bubbles in it, and they are now painted on the wall: \"build\" makes a clean place, or use a picture without them") }
        let was = c.get("build").and_then(|b| b[0].as_object().cloned()).filter(|_| c.get("how") == Some(&json!("painted"))).unwrap_or_default();
        let old = |k: &str, d: f32| was.get(k).and_then(|v| v.as_f64()).map_or(d, |v| v as f32);
        let op = json!({ "op": "place.painted", "image": file, "horizon": super::super::num(p.horizon.unwrap_or(old("horizon", 0.5))), "distance": super::super::num(p.distance.unwrap_or(old("distance", 14.0))), "eye": super::super::num(p.eye.unwrap_or(old("eye", 1.5))), "name": key });
        c.insert("build".into(), json!([op, { "op": "light.rig", "preset": light }]));
        c.insert("how".into(), json!("painted"));
    }
    let palette: Vec<String> = colors::palette(&img, 7).into_iter().filter(|g| g.1 > 0.02).map(|g| format!("{} {:.0} %", colors::hex(g.0), g.1 * 100.0)).collect();
    // ---- beside each other
    let shape = t.size[1] as f32 / t.size[0] as f32;
    let (w, h) = (760u32, (760.0 * shape) as u32 / 2 * 2);
    let cam = |x: f32, y: f32, z: f32, to: [f32; 3], lens: f32| json!({ "location": [x, y, z], "target": to, "lens": lens });
    let views: Vec<(&str, Value)> = match p.camera { Some(m) => vec![("the place", Value::Object(m))], None => vec![("the place", cam(0.0, -5.0, eye, [0.0, 0.0, eye], 31.0)), ("from the side, closer", cam(-2.6, -2.2, 1.4, [0.0, 0.0, 1.15], 40.0))] };
    let mut o = Board::new(12 + (w + 12) * (1 + views.len() as u32), h + 48, PAPER);
    let small = fit(&img, w, h);
    o.picture(&small, 12 + (w - small.width()) as i64 / 2, 36 + (h - small.height()) as i64 / 2);
    o.write("the picture", 12.0 + w as f32 / 2.0, 18.0, 18.0, GREY);
    for (i, (name, v)) in views.iter().enumerate() {
        let img = seen(s, &c, v, (w, h))?;
        let x = 12 + (w + 12) * (i as u32 + 1);
        o.picture(&img, x as i64, 36);
        o.write(name, x as f32 + w as f32 / 2.0, 18.0, 18.0, INK);
    }
    let file = save(s, &o.done(), &format!("{}look/place_{}.jpg", t.folder, slug(&key)))?;
    let how = c["how"].clone();
    t.places.insert(key.clone(), c);
    put(s, &t)?;
    Ok(json!({ "name": key, "how": how, "colors": palette, "pictures": [file], "next": if how == "painted" { "does the floor lie flat under the figure, is the figure as large as somebody who stands there? Otherwise change `horizon` and `distance`" } else { "compare: what is missing, are the colours right? Call place.like again with a better `build`" } }))
}
/// A place alone with somebody in it, from a camera.
fn seen(s: &mut Session, place: &Json, camera: &Value, size: (u32, u32)) -> Result<RgbImage> {
    let mut u = Session::with(Doc::empty());
    u.recording = false;
    u.doc.path = s.doc.path.clone();
    let r = (|| {
        u.sub("character.create", json!({ "name": "Stand-in", "preset": "girl", "location": [0, 0, 0] }))?;
        for (i, o) in place.get("build").and_then(|b| b.as_array()).into_iter().flatten().enumerate() {
            let mut m = o.as_object().cloned().ok_or_else(|| Error::invalid(format!("step {} of `build` is no operator: {{\"op\": \"object.add\", ...}}", i + 1)))?;
            let Some(Value::String(op)) = m.remove("op") else { return Err(Error::invalid(format!("step {} of `build` has no \"op\"", i + 1))) };
            u.sub(&op, Value::Object(m)).map_err(|e| Error::invalid(format!("step {} of `build`, {op}: {e}", i + 1)))?;
        }
        let mut q = camera.as_object().cloned().unwrap_or_default();
        q.insert("name".into(), json!("Look"));
        u.sub("camera.add", Value::Object(q))?;
        u.sub("camera.active", json!({ "camera": "Look" }))?;
        u.doc.scene_mut().view.view_transform = ViewTransform::Standard;
        let q = &mut u.doc.scene_mut().render;
        (q.resolution_x, q.resolution_y, q.resolution_percentage, q.engine, q.samples, q.use_motion_blur) = (size.0, size.1, 100, Engine::Toon, 16, false);
        if let Some(r) = s.take_renderer() { u.give_renderer(r) }
        let e = u.eval();
        u.renderer()?.picture(&e)
    })();
    if let Some(r) = u.take_renderer() { s.give_renderer(r) }
    Ok(image::DynamicImage::ImageRgba8(r?).into_rgb8())
}

/// A picture as a place around [0, 0]: what is below its horizon lies on the ground, what is above stands behind, and it goes on mirrored all around. People stand on it and throw shadows. The camera sees the picture itself from [0, -5] at the height `eye` with a 31 mm lens; from elsewhere it stays plausible for some metres. place.like uses it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Painted {
    image: String,
    /// 0 to 1 from the top, default 0.5
    horizon: Option<f32>,
    /// metres to what stands behind, default 14
    distance: Option<f32>,
    /// metres above the ground the picture is seen from, default 1.5
    eye: Option<f32>,
    /// degrees the picture is wide, default 60
    angle: Option<f32>,
    name: Option<String>,
}
fn painted(s: &mut Session, p: Painted) -> Result<Value> {
    let f = s.doc.resolve_path(&p.image);
    let img = load(s, &p.image)?;
    let hor = p.horizon.unwrap_or(0.5);
    if !(0.02..=0.95).contains(&hor) { return Err(Error::invalid(format!("horizon {hor}: 0 to 1 from the top of the picture; usually 0.3 to 0.7"))) }
    let (far, eye) = (p.distance.unwrap_or(14.0), p.eye.unwrap_or(1.5));
    if !(1.0..=2000.0).contains(&far) || !(0.1..=200.0).contains(&eye) { return Err(Error::invalid("distance is 1 to 2000 metres, eye 0.1 to 200")) }
    let around = p.angle.unwrap_or(60.0);
    if !(30.0..=120.0).contains(&around) { return Err(Error::invalid(format!("angle {around}: 30 to 120 degrees; 60 is usual"))) }
    // an even number of sides, so that every second one can be mirrored
    let n = ((360.0 / around / 2.0).round() as usize * 2).max(4);
    let half = std::f32::consts::PI / n as f32;
    let tan = half.tan();
    // heights of the picture per unit of slope
    let k = img.width() as f32 / img.height() as f32 / (2.0 * tan);
    let name = p.name.unwrap_or("Painted".into());
    let e = vec3(0.0, -5.0, 0.0);
    const ACROSS: usize = 10;
    let mirror = |v: f32| { let m = v.rem_euclid(2.0); if m > 1.0 { 2.0 - m } else { m } };
    // rings on the ground, closer together near the eye; then the wall upwards
    let near = (eye * k / (1.0 - hor)).min(far * 0.5);
    let mut ground: Vec<f32> = vec![];
    let mut d = near * 0.12;
    while d < far { ground.push(d); d *= if d < near { 1.25 } else { 1.09 } }
    ground.push(far);
    let top = eye + hor * far / k;
    let rows: Vec<Vec<(f32, f32, f32)>> = vec![
        // distance, height, row of the picture
        ground.iter().map(|d| (*d, 0.0, { let v = hor + eye / d * k; if v > 1.0 { (2.0 - v).max(1.0 - 0.15 * (v - 1.0).min(1.0) - 0.02).max(0.84) } else { v } })).collect(),
        (0..=8).map(|i| { let z = top * i as f32 / 8.0; (far, z, hor - (z - eye) / far * k) }).map(|r| (r.0, r.1, r.2.clamp(0.0, 0.999)))
            // above the picture only its highest part goes on, closed like a tent
            .chain([(1.0, 0.3, 0.05), (0.92, 0.6, 0.09), (0.7, 0.85, 0.12), (0.4, 1.0, 0.14), (0.002, 1.08, 0.15)].map(|(d, h, v)| (far * d, top + far * h, v))).collect(),
    ];
    let mut names = vec![];
    for (part, rings) in ["Ground", "Backdrop"].iter().zip(rows) {
        let mut pos: Vec<Vec3> = vec![];
        let mut faces: Vec<[u32; 4]> = vec![];
        let mut uvs: Vec<Vec2> = vec![];
        for side in 0..n {
            let turn = Quat::from_rotation_z(-2.0 * half * side as f32);
            let first = pos.len() as u32;
            for (d, z, _) in &rings { for i in 0..=ACROSS { let l = (i as f32 / ACROSS as f32 * 2.0 - 1.0) * tan * d; pos.push(e + turn * vec3(l, *d, *z)) } }
            let uv = |r: usize, i: usize| { let x = i as f32 / ACROSS as f32; vec2(if side % 2 == 1 { 1.0 - x } else { x }, 1.0 - mirror(rings[r].2)) };
            if *part == "Ground" {
                // under the eye, closed with the colours of the lower edge
                let c = pos.len() as u32;
                pos.push(e);
                for i in (0..ACROSS).step_by(2) { faces.push([c, first + i as u32 + 2, first + i as u32 + 1, first + i as u32]); uvs.extend([uv(0, i + 1), uv(0, i + 2), uv(0, i + 1), uv(0, i)]) }
            }
            for r in 0..rings.len() - 1 { for i in 0..ACROSS {
                let at = |r: usize, i: usize| first + (r * (ACROSS + 1) + i) as u32;
                // the ground is seen from above, the wall from inside
                faces.push([at(r, i), at(r, i + 1), at(r + 1, i + 1), at(r + 1, i)]);
                uvs.extend([uv(r, i), uv(r, i + 1), uv(r + 1, i + 1), uv(r + 1, i)]);
            } }
        }
        let mut m = Mesh::from_polygons(pos, &faces, &[])?;
        genga_geo::uv::set_uv(&mut m, None, uvs);
        let mat = s.doc.add_material(&format!("{name} {part}"), Material::simple([0.8; 3], 0.0, 1.0));
        m.materials = vec![Some(mat.clone())];
        let label = format!("{name} {part}");
        let data = s.doc.add_mesh(&label, m);
        let obj = s.doc.add_object(&label, Object::new(ObjectData::Mesh(data)));
        s.sub("material.texture", json!({ "material": mat, "maps": { "color": f } }))?;
        // the light is in the picture already: the wall takes none, the ground enough to show shadows
        paint(&mut s.doc.material_mut(&mat)?.node_tree, if *part == "Ground" { 0.4 } else { 0.0 })?;
        if *part != "Ground" {
            let o = s.doc.object_mut(&obj)?;
            (o.visible_shadow, o.visible_diffuse, o.visible_glossy) = (false, false, false);
        }
        names.push(obj);
    }
    Ok(json!({ "objects": names, "size": [img.width(), img.height()] }))
}
/// A picture that shines by itself, but for the part `lit` that needs a light.
fn paint(t: &mut NodeTree, lit: f32) -> Result<()> {
    let (Some(img), Some(out)) = (t.find("ShaderNodeTexImage").map(|n| n.0.clone()), t.find("ShaderNodeOutputMaterial").map(|n| n.0.clone())) else { return Ok(()) };
    let mut k = Node::new("GengaToon")?;
    for c in ["Color", "Shade Color", "Deep Shade Color"] { k.set_input(c, &json!([0, 0, 0, 1]))?; }
    for (n, v) in [("Shade Softness", 0.15), ("Outline Width", 0.0), ("Emission Strength", 1.0 - lit)] { k.set_input(n, &json!(v))?; }
    let k = t.add(k);
    t.link(&k, "BSDF", &out, "Surface")?;
    t.link(&img, "Color", &k, "Emission Color")?;
    if lit > 0.0 {
        for (to, by) in [("Color", [1.0; 3]), ("Shade Color", color::shade_of([0.8; 3]).map(|c| c / 0.8))] {
            let mut m = Node::new("ShaderNodeMix")?;
            m.set_prop("blend_type", &json!("MULTIPLY"))?;
            m.set_input("Factor", &json!(1.0))?;
            m.set_input("B", &json!(by.map(|c| c * lit)))?;
            let m = t.add(m);
            t.link(&img, "Color", &m, "A")?;
            t.link(&m, "Result", &k, to)?;
        }
    }
    t.prune();
    t.arrange();
    Ok(())
}

pub(super) fn register(r: &mut Registry) {
    r.op("character.like", character_like);
    r.op("place.like", place_like);
    r.op("place.painted", painted);
}
