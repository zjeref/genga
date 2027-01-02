//! What a colourist does, on the scene or on one strip of the time line: wheels, curves, tables, matching
//! a reference picture, and scopes to see what is there.

use super::{num, strip};
use crate::{pictures, *};
use image::{Rgba, RgbaImage};
use genga_core::{grade::LUMA, *};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

pub(crate) fn register(r: &mut Registry) {
    r.op("grade.set", set);
    r.op("grade.match", matched);
    r.op("grade.scopes", scopes);
    r.op("grade.lut", lut);
}

/// Colours of the whole picture, or of one strip on the time line (`strip`): looks, wheels, curves and .cube tables, as in a grading program. Answers with a picture of before and after.
///
/// The easy way: `{"look": "teal_orange"}`, or words for the three wheels: `{"shadows": {"color": "teal", "amount": 0.4}, "highlights": {"color": "orange", "amount": 0.3}, "contrast": 0.15}`. Only what is given changes; `{"reset": true}` starts again. It works on rendered pictures, films and the window alike. To look like another picture: grade.match. To see numbers: grade.scopes.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Set {
    /// a strip with a film, picture or scene; default: everything that is rendered
    strip: Option<String>,
    /// a ready look to start from
    #[schemars(extend("enum" = LOOKS.map(|l| l.0)))]
    look: Option<String>,
    /// how much of `look`, 0..1 (default 1)
    look_strength: Option<f32>,
    /// the dark wheel (lift): {"color": "teal", "amount": 0..1}, a number (0 = unchanged, 0.02 is a lot), or [r, g, b]
    #[serde(alias = "lift")]
    shadows: Option<Wheel>,
    /// the middle wheel (gamma): {"color": .., "amount": ..}, a number (1 = unchanged, 1.2 brighter), or [r, g, b]
    #[serde(alias = "gamma", alias = "mid")]
    midtones: Option<Wheel>,
    /// the bright wheel (gain): {"color": .., "amount": ..}, a number (1 = unchanged), or [r, g, b]
    #[serde(alias = "gain")]
    highlights: Option<Wheel>,
    /// stops, of the whole scene
    exposure: Option<f32>,
    /// 0 = unchanged, -1..1
    contrast: Option<f32>,
    /// 0 = unchanged, -1 = grey, 1 = double
    saturation: Option<f32>,
    /// -1 blue .. 1 orange
    temperature: Option<f32>,
    /// -1 green .. 1 magenta
    tint: Option<f32>,
    /// points [in, out], 0..1, for all channels: [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]]. An empty list takes it away
    curve: Option<Vec<[f32; 2]>>,
    red: Option<Vec<[f32; 2]>>,
    green: Option<Vec<[f32; 2]>>,
    blue: Option<Vec<[f32; 2]>>,
    /// a .cube file; "none" takes it away
    lut: Option<String>,
    /// 0..1
    lut_strength: Option<f32>,
    /// forget all earlier colour changes first
    reset: bool,
    /// false: no picture
    picture: Option<bool>,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Wheel {
    Level(f32),
    Channels([f32; 3]),
    Color {
        color: Color,
        /// 0..1, default 0.3
        amount: Option<f32>,
        /// brightness, as the plain number
        level: Option<f32>,
    },
}
impl Wheel {
    /// `zero`: the value that changes nothing; `reach`: how far a full amount pushes.
    fn value(&self, name: &str, zero: f32, reach: f32) -> Result<[f32; 3]> {
        let v = match self {
            Wheel::Level(l) => [*l; 3],
            Wheel::Channels(c) => *c,
            Wheel::Color { color, amount, level } => {
                let a = amount.unwrap_or(0.3);
                if !(0.0..=1.0).contains(&a) { return Err(Error::invalid(format!("the amount of \"{name}\" is {a}; 0 to 1 is possible"))) }
                // only the hue counts, and brightness stays
                let [h, s, _] = color::rgb_to_hsv([0, 1, 2].map(|k| color::linear_to_srgb(color.0[k])));
                let pure = Vec3::from(color::hsv_to_rgb([h, if s > 0.0 { 1.0 } else { 0.0 }, 1.0]));
                let push = (pure - pure.dot(LUMA)) * a * reach;
                (push + level.unwrap_or(zero)).to_array()
            }
        };
        if v.iter().any(|v| !v.is_finite() || v.abs() > 16.0) { return Err(Error::invalid(format!("\"{name}\" is {v:?}; {zero} changes nothing"))) }
        Ok(v)
    }
}

/// Name, what it is for, settings.
const LOOKS: [(&str, &str, fn() -> Set); 12] = [
    ("teal_orange", "cinema: cool shadows, warm skin", || Set { shadows: tone("#00a0b0", 0.45), midtones: tone("#ff9a50", 0.1), highlights: tone("#ffb060", 0.3), contrast: Some(0.12), saturation: Some(0.08), ..Set::default() }),
    ("film_print", "projected film: soft shoulder, slightly warm, deep colours", || Set { midtones: tone("#ffcf9a", 0.08), contrast: Some(0.1), curve: Some(vec![[0.0, 0.03], [0.2, 0.17], [0.7, 0.75], [1.0, 0.965]]), saturation: Some(0.06), ..Set::default() }),
    ("bleach_bypass", "hard and nearly grey, like war films", || Set { contrast: Some(0.35), saturation: Some(-0.55), ..Set::default() }),
    ("faded", "lifted blacks, little contrast, like an old photograph", || Set { curve: Some(vec![[0.0, 0.11], [0.3, 0.33], [0.75, 0.76], [1.0, 0.93]]), saturation: Some(-0.25), highlights: tone("#ffe6b0", 0.15), ..Set::default() }),
    ("noir", "black and white with deep shadows", || Set { saturation: Some(-1.0), contrast: Some(0.35), curve: Some(vec![[0.0, 0.0], [0.25, 0.17], [0.7, 0.78], [1.0, 1.0]]), ..Set::default() }),
    ("sepia", "brown and white", || Set { saturation: Some(-1.0), shadows: tone("#8a4a10", 0.5), midtones: tone("#ffb060", 0.35), highlights: tone("#ffe0a8", 0.3), ..Set::default() }),
    ("cold", "blue and hard: thrillers, winter", || Set { temperature: Some(-0.45), saturation: Some(-0.12), contrast: Some(0.15), shadows: tone("#1050c0", 0.3), ..Set::default() }),
    ("golden", "late warm sun", || Set { temperature: Some(0.45), highlights: tone("#ffb040", 0.3), saturation: Some(0.1), ..Set::default() }),
    ("day_for_night", "turns a day into a blue night", || Set { highlights: Some(Wheel::Channels([0.2, 0.27, 0.46])), midtones: Some(Wheel::Level(0.88)), saturation: Some(-0.35), contrast: Some(0.1), ..Set::default() }),
    ("matrix", "green shadows, pale light", || Set { shadows: tone("#00a040", 0.45), midtones: tone("#60ff80", 0.14), saturation: Some(-0.2), contrast: Some(0.15), ..Set::default() }),
    ("vivid", "strong colours for products and nature", || Set { saturation: Some(0.3), contrast: Some(0.12), ..Set::default() }),
    ("pastel", "light, soft and friendly", || Set { midtones: Some(Wheel::Level(1.18)), contrast: Some(-0.2), saturation: Some(-0.08), highlights: tone("#ffd0dc", 0.12), ..Set::default() }),
];
fn tone(c: &str, amount: f32) -> Option<Wheel> {
    Some(Wheel::Color { color: Color(color::parse_color(&json!(c)).unwrap_or([1.0; 4])), amount: Some(amount), level: None })
}

/// The grade that is there: of a strip or of the scene.
fn current(d: &Doc, strip: Option<&str>) -> Result<Grade> {
    Ok(match strip {
        Some(n) => d.scene.strips[strip::strip_index(d, n)?].grade.as_deref().cloned().unwrap_or_default(),
        None => Grade::of(&d.scene.post),
    })
}
fn write(d: &mut Doc, strip: Option<&str>, g: Grade) -> Result<()> {
    match strip {
        Some(n) => {
            let i = strip::strip_index(d, n)?;
            let k = &mut d.scene_mut().strips[i];
            if !matches!(k.kind, StripKind::Image { .. } | StripKind::Movie { .. } | StripKind::Scene { .. }) { return Err(Error::invalid(format!("strip \"{n}\" has no picture of its own; grade strips with a film, a picture or a scene"))) }
            k.grade = (g != Grade::default()).then(|| Arc::new(g));
        }
        None => g.write(&mut d.scene_mut().post),
    }
    Ok(())
}
fn points(name: &str, p: &[[f32; 2]]) -> Result<Buf<[f32; 2]>> {
    if p.iter().flatten().any(|v| !(-0.5..=1.5).contains(v)) { return Err(Error::invalid(format!("\"{name}\" has a point outside of 0..1"))) }
    if p.len() == 1 { return Err(Error::invalid(format!("\"{name}\" needs at least two points, for example [[0, 0.05], [1, 1]]"))) }
    let mut p = p.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if p.windows(2).any(|w| w[1][0] - w[0][0] < 1e-4) { return Err(Error::invalid(format!("\"{name}\" has two points above each other"))) }
    Ok(p.into())
}
fn lay(d: &Doc, g: &mut Grade, p: &Set) -> Result<()> {
    if let Some(w) = &p.shadows { g.lift = w.value("shadows", 0.0, 0.05)? }
    if let Some(w) = &p.midtones { g.mid = w.value("midtones", 1.0, 0.8)? }
    if let Some(w) = &p.highlights { g.gain = w.value("highlights", 1.0, 0.9)? }
    for (name, v, to) in [("contrast", p.contrast, &mut g.contrast), ("saturation", p.saturation, &mut g.saturation), ("temperature", p.temperature, &mut g.temperature), ("tint", p.tint, &mut g.tint), ("lut_strength", p.lut_strength, &mut g.lut_strength)] {
        let Some(v) = v else { continue };
        if !(-2.0..=4.0).contains(&v) { return Err(Error::invalid(format!("\"{name}\" is {v}; 0 changes nothing, 0.2 is clear to see, 1 is strong"))) }
        *to = v;
    }
    for (name, v, to) in [("curve", &p.curve, &mut g.curves.all), ("red", &p.red, &mut g.curves.red), ("green", &p.green, &mut g.curves.green), ("blue", &p.blue, &mut g.curves.blue)] {
        if let Some(v) = v { *to = points(name, v)? }
    }
    match p.lut.as_deref() {
        None => {}
        Some("none" | "") => g.lut = None,
        Some(f) => {
            let path = d.resolve_path(f);
            let text = std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
            let name = path.file_stem().map_or("lut".into(), |n| n.to_string_lossy().into_owned());
            g.lut = Some(Arc::new(ColorTable::read(&name, &text)?));
        }
    }
    Ok(())
}
/// A grade by itself, from the same words.
pub(super) fn grade_of(d: &Doc, p: &Set) -> Result<Grade> {
    let mut g = match &p.look { Some(n) => { let l = LOOKS.iter().find(|l| l.0 == *n).ok_or_else(|| Error::not_found("look", n, LOOKS.iter().map(|l| l.0)))?; let mut g = Grade::default(); lay(d, &mut g, &l.2())?; part(&g, p.look_strength.unwrap_or(1.0).clamp(0.0, 1.0)) } None => Grade::default() };
    lay(d, &mut g, p)?;
    if let Some(e) = p.exposure { g.gain = g.gain.map(|v| v * e.exp2()) }
    Ok(g)
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let strip = p.strip.as_deref();
    let old = current(&s.doc, strip)?;
    let before = s.doc.clone();
    let mut g = if p.reset { Grade::default() } else { old.clone() };
    if let Some(n) = &p.look {
        let l = LOOKS.iter().find(|l| l.0 == *n).ok_or_else(|| Error::not_found("look", n, LOOKS.iter().map(|l| l.0)))?;
        let mut new = Grade::default();
        lay(&s.doc, &mut new, &l.2())?;
        g = part(&new, p.look_strength.unwrap_or(1.0).clamp(0.0, 1.0));
    }
    lay(&s.doc, &mut g, &p)?;
    if let Some(e) = p.exposure {
        if !(-20.0..=20.0).contains(&e) { return Err(Error::invalid("\"exposure\" is in stops: 1 = twice as bright, -1 = half")) }
        match strip { None => s.doc.scene_mut().view.exposure = e, Some(_) => g.gain = g.gain.map(|v| v * e.exp2()) }
    }
    write(&mut s.doc, strip, g.clone())?;
    let mut out = shown(&g);
    if let Some(n) = strip { out["strip"] = json!(n) }
    if p.picture.unwrap_or(true) { picture(s, &before, &mut out)? }
    Ok(out)
}
/// Part of a look: numbers half way, curves half way.
fn part(g: &Grade, t: f32) -> Grade {
    let z = Grade::default();
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let three = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| mix(a[k], b[k]));
    let line = |c: &Buf<[f32; 2]>| c.iter().map(|p| [p[0], mix(p[0], p[1])]).collect();
    Grade {
        contrast: g.contrast * t, saturation: g.saturation * t, temperature: g.temperature * t, tint: g.tint * t, lift: three(z.lift, g.lift), mid: three(z.mid, g.mid), gain: three(z.gain, g.gain),
        curves: Curves { all: line(&g.curves.all), red: line(&g.curves.red), green: line(&g.curves.green), blue: line(&g.curves.blue) }, lut: g.lut.clone(), lut_strength: g.lut_strength * t,
    }
}
/// What differs from a neutral grade.
fn shown(g: &Grade) -> Value {
    let z = Grade::default();
    let mut m = serde_json::Map::new();
    for (k, v, n) in [("contrast", g.contrast, z.contrast), ("saturation", g.saturation, z.saturation), ("temperature", g.temperature, z.temperature), ("tint", g.tint, z.tint)] { if v != n { m.insert(k.into(), num(v)); } }
    for (k, v, n) in [("shadows", g.lift, z.lift), ("midtones", g.mid, z.mid), ("highlights", g.gain, z.gain)] { if v != n { m.insert(k.into(), json!(v.map(num))); } }
    for (k, v) in [("curve", &g.curves.all), ("red", &g.curves.red), ("green", &g.curves.green), ("blue", &g.curves.blue)] { if !v.is_empty() { m.insert(k.into(), json!(v.to_vec())); } }
    if let Some(t) = &g.lut { m.insert("lut".into(), json!({ "name": t.name, "strength": num(g.lut_strength) })); }
    json!({ "grade": m })
}

/// Long side of the pictures that answers show.
pub(super) const WIDE: u32 = 640;
fn size(d: &Doc, wide: u32) -> (u32, u32) {
    let (w, h) = d.scene.render.size();
    let k = wide as f32 / w.max(h) as f32;
    (((w as f32 * k).round() as u32).max(16), ((h as f32 * k).round() as u32).max(16))
}
/// What the film shows at the current frame, with everything on the time line.
pub(super) fn seen(s: &mut Session, docs: &[&Doc], wide: u32) -> Result<Vec<RgbaImage>> {
    let look = super::film::Look { engine: None, samples: Some(24), motion_blur: Some(false), ..Default::default() };
    docs.iter()
        .map(|d| {
            let (size, frame) = (size(d, wide), d.scene.frame_current);
            let mut d = (*d).clone();
            d.scene_mut().render.film_transparent = false;
            // without a camera there is still something to grade
            if d.scene.camera_at(frame).is_none() && !d.objects.is_empty() && d.scene.strips.iter().all(|x| !genga_video::is_on(x, frame)) { return Ok(pictures::shot(s, &d, &pictures::Shot { width: size.0, height: size.1, ..Default::default() })); }
            let (mut p, notes) = strip::with_renderer_on(s, &d, |doc, r, tell| super::film::pictures(doc, &[frame], size, &look, r, &mut |x| tell(x, "picture")))?;
            notes.into_iter().for_each(|n| s.note(n));
            p.pop().ok_or_else(|| Error::other("no picture came"))
        })
        .collect()
}
fn picture(s: &mut Session, before: &Doc, out: &mut Value) -> Result<()> {
    let now = s.doc.clone();
    let p = seen(s, &[before, &now], WIDE)?;
    let m = Measured::of(&p[1]);
    out["measured"] = m.numbers();
    let sheet = pictures::sheet(&["BEFORE", "AFTER"].into_iter().map(String::from).zip(p).collect::<Vec<_>>(), 2);
    out["picture"] = json!(pictures::store(&sheet, None, "grade")?);
    Ok(())
}

// ---------------------------------------------------------------- matching

/// Give the scene (or one strip) the colours of another picture: brightness, contrast and the tint of shadows, middle tones and highlights, as a colourist does for shots that must fit together. Answers with the reference, before and after.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Match {
    /// a picture file, a film (its middle is taken), or an image of the document
    reference: String,
    /// change this strip instead of the scene
    strip: Option<String>,
    /// 0..1
    #[serde(default = "most")]
    strength: f32,
    /// only the tint: brightness and contrast stay
    #[serde(default)]
    only_color: bool,
}
fn most() -> f32 {
    0.9
}
fn matched(s: &mut Session, p: Match) -> Result<Value> {
    if !(0.0..=1.0).contains(&p.strength) { return Err(Error::invalid("\"strength\" goes from 0 to 1")) }
    let reference = picture_of(s, &p.reference)?;
    let strip = p.strip.as_deref();
    // what is matched is the picture without an earlier table
    let mut g = current(&s.doc, strip)?;
    (g.lut, g.lut_strength) = (None, 1.0);
    let before = s.doc.clone();
    write(&mut s.doc, strip, g.clone())?;
    let clean = s.doc.clone();
    let now = match strip { Some(n) => alone(s, n)?, None => seen(s, &[&clean], WIDE)?.remove(0) };
    let (a, b) = (Zones::of(&now)?, Zones::of(&reference)?);
    let name = std::path::Path::new(&p.reference).file_stem().map_or("reference".into(), |n| n.to_string_lossy().into_owned());
    g.lut = Some(Arc::new(ColorTable::made(&format!("match {name}"), 33, |c| a.towards(&b, c, p.only_color))));
    g.lut_strength = p.strength;
    write(&mut s.doc, strip, g)?;
    let after = s.doc.clone();
    let p = seen(s, &[&before, &after], WIDE)?;
    let small = fitted(&reference, p[0].width(), p[0].height());
    let sheet = pictures::sheet(&["REFERENCE", "BEFORE", "AFTER"].into_iter().map(String::from).zip([small, p[0].clone(), p[1].clone()]).collect::<Vec<_>>(), 3);
    Ok(json!({ "lut": format!("match {name}"), "reference": Measured::of(&reference).numbers(), "before": Measured::of(&p[0]).numbers(), "after": Measured::of(&p[1]).numbers(), "picture": pictures::store(&sheet, None, "match")? }))
}
/// A strip without the rest of the film.
pub(super) fn alone(s: &mut Session, strip: &str) -> Result<RgbaImage> {
    let i = strip::strip_index(&s.doc, strip)?;
    let mut x = s.doc.scene.strips[i].clone();
    let frame = s.doc.scene.frame_current.clamp(x.frame_start, (x.frame_end - 1.0).max(x.frame_start));
    (x.fade_in, x.fade_out, x.mute, x.channel) = (0.0, 0.0, false, 1);
    let mut d = Doc::empty();
    d.path = s.doc.path.clone();
    d.images = s.doc.images.clone();
    d.scene_mut().render = s.doc.scene.render.clone();
    d.scene_mut().render.film_transparent = true;
    d.scene_mut().fps = s.doc.scene.fps;
    d.scene_mut().frame_current = frame;
    d.scene_mut().strips = vec![x];
    let look = super::film::Look { engine: None, samples: Some(24), motion_blur: Some(false), ..Default::default() };
    let size = size(&d, WIDE);
    let (mut p, notes) = strip::with_renderer_on(s, &d, |doc, r, tell| super::film::pictures(doc, &[frame], size, &look, r, &mut |x| tell(x, "strip")))?;
    notes.into_iter().for_each(|n| s.note(n));
    p.pop().ok_or_else(|| Error::other("no picture came"))
}
/// A picture from a file, a film or the document, made small enough to measure.
pub(super) fn picture_of(s: &Session, name: &str) -> Result<RgbaImage> {
    let path = s.doc.resolve_path(name);
    let p = if let (false, Ok(i)) = (path.is_file(), s.doc.image(name)) {
        let b = if i.packed.is_empty() { let f = s.doc.resolve_path(&i.filepath); std::fs::read(&f).map_err(|e| Error::io(&f, e))? } else { i.packed.to_vec() };
        image::load_from_memory(&b).map_err(|e| Error::invalid(format!("image \"{name}\": {e}")))?.to_rgba8()
    } else if !path.is_file() {
        return Err(Error::invalid(format!("there is no picture at {} and no image \"{name}\" in the document", path.display())));
    } else if let Ok(b) = image::open(&path) {
        b.to_rgba8()
    } else {
        let mut m = genga_video::Movie::open(&path)?;
        let t = m.info().seconds as f64 / 2.0;
        (*m.at(t)?).clone()
    };
    Ok(if p.width().max(p.height()) > 1600 { fitted(&p, 1600, 1600) } else { p })
}
/// Scaled so that it fits into a box.
pub(super) fn fitted(p: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let k = (w as f32 / p.width() as f32).min(h as f32 / p.height() as f32);
    image::imageops::resize(p, ((p.width() as f32 * k) as u32).max(1), ((p.height() as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle)
}

fn lab(c: Vec3) -> Vec3 {
    let c = c.map(color::srgb_to_linear);
    let l = vec3(c.dot(vec3(0.41222147, 0.53633254, 0.05144599)), c.dot(vec3(0.2119035, 0.6806995, 0.10739696)), c.dot(vec3(0.08830246, 0.28171884, 0.6299787))).max(Vec3::ZERO).map(f32::cbrt);
    vec3(l.dot(vec3(0.21045426, 0.7936178, -0.00407205)), l.dot(vec3(1.9779985, -2.4285922, 0.4505937)), l.dot(vec3(0.02590404, 0.78277177, -0.80867577)))
}
fn unlab(o: Vec3) -> Vec3 {
    let l = vec3(o.x + 0.39633778 * o.y + 0.21580376 * o.z, o.x - 0.10556135 * o.y - 0.06385417 * o.z, o.x - 0.08948418 * o.y - 1.2914855 * o.z);
    let l = l * l * l;
    vec3(l.dot(vec3(4.0767417, -3.3077116, 0.23096994)), l.dot(vec3(-1.2684381, 2.6097574, -0.3413194)), l.dot(vec3(-0.00419609, -0.7034186, 1.7076147))).max(Vec3::ZERO).map(color::linear_to_srgb)
}
/// How bright a picture is, step by step, and which tint each brightness has.
struct Zones {
    /// lightness below which 0, 1/16, .. of the picture lies
    steps: [f32; 17],
    /// for dark, middle and bright: mean and spread of the two colour axes
    tint: [(Vec2, f32); 3],
}
impl Zones {
    fn of(p: &RgbaImage) -> Result<Zones> {
        let every = ((p.width() * p.height()) as usize / 60_000).max(1);
        let all: Vec<Vec3> = p.pixels().step_by(every).filter(|c| c[3] > 127).map(|c| lab(vec3(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0)).collect();
        if all.len() < 64 { return Err(Error::invalid("there is nothing in the picture to match")) }
        let mut l: Vec<f32> = all.iter().map(|c| c.x).collect();
        l.sort_by(f32::total_cmp);
        let steps = std::array::from_fn(|i| l[((l.len() - 1) as f32 * (0.005 + 0.99 * i as f32 / 16.0)) as usize]);
        let tint = std::array::from_fn(|z| {
            let w = |c: &Vec3| Zones::weight(Zones::rank(&steps, c.x))[z];
            let sum = all.iter().map(w).sum::<f32>().max(1e-6);
            let mean = all.iter().map(|c| vec2(c.y, c.z) * w(c)).sum::<Vec2>() / sum;
            let spread = (all.iter().map(|c| (vec2(c.y, c.z) - mean).length_squared() * w(c)).sum::<f32>() / sum).sqrt();
            (mean, spread)
        });
        Ok(Zones { steps, tint })
    }
    /// Which part of the picture is darker, 0..1.
    fn rank(steps: &[f32; 17], l: f32) -> f32 {
        let i = steps.partition_point(|s| *s <= l);
        if i == 0 { return 0.0 }
        if i > 16 { return 1.0 }
        (i as f32 - 1.0 + (l - steps[i - 1]) / (steps[i] - steps[i - 1]).max(1e-6)) / 16.0
    }
    fn weight(r: f32) -> [f32; 3] {
        let d = (1.0 - r * 2.0).clamp(0.0, 1.0);
        let b = (r * 2.0 - 1.0).clamp(0.0, 1.0);
        [d, 1.0 - d - b, b]
    }
    /// A colour of this picture as it would be in the other one.
    fn towards(&self, o: &Zones, c: Vec3, only_color: bool) -> Vec3 {
        let x = lab(c);
        // lightness: a line through the steps of both, never steeper or flatter than a picture can stand
        let mut line: Vec<[f32; 2]> = vec![[0.0, (o.steps[0] - self.steps[0]).max(0.0) * 0.5]];
        for i in 0..17 {
            let (a, b) = (self.steps[i], o.steps[i]);
            let last = line[line.len() - 1];
            if a - last[0] < 0.015 { continue }
            line.push([a, b.clamp(last[1] + (a - last[0]) * 0.35, last[1] + (a - last[0]) * 2.6)]);
        }
        let last = line[line.len() - 1];
        if last[0] < 0.985 { line.push([1.0, 1.0f32.max(last[1]).min(last[1] + (1.0 - last[0]) * 2.6)]) }
        let l = if only_color { x.x } else { grade::curve_at(&line, x.x) };
        let w = Zones::weight(Zones::rank(&self.steps, x.x));
        let mut ab = Vec2::ZERO;
        for z in 0..3 {
            let (a, b) = (self.tint[z], o.tint[z]);
            let k = ((b.1 + 0.01) / (a.1 + 0.01)).clamp(0.5, 1.8);
            ab += (b.0 + (vec2(x.y, x.z) - a.0) * k) * w[z];
        }
        // black and white have no tint
        let ends = (l / 0.15).clamp(0.0, 1.0) * ((1.02 - l) / 0.08).clamp(0.0, 1.0);
        unlab(vec3(l, ab.x * ends, ab.y * ends)).clamp(Vec3::ZERO, Vec3::ONE)
    }
}

// ---------------------------------------------------------------- scopes

/// Measure the picture as a colourist does: waveform, RGB parade, vectorscope and histogram in one picture, the same in numbers, and in words what is wrong with it: crushed shadows, burnt highlights, a colour cast.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scopes {
    /// measure this file or image instead of what the scene shows
    image: Option<String>,
    /// or only this strip
    strip: Option<String>,
}
fn scopes(s: &mut Session, p: Scopes) -> Result<Value> {
    let d = s.doc.clone();
    let p = match (&p.image, &p.strip) {
        (Some(i), _) => fitted(&picture_of(s, i)?, WIDE, WIDE),
        (_, Some(n)) => alone(s, n)?,
        _ => seen(s, &[&d], WIDE)?.remove(0),
    };
    let m = Measured::of(&p);
    let mut r = m.numbers();
    r["says"] = json!(m.says());
    r["picture"] = json!(pictures::store(&drawn(&p), None, "scopes")?);
    Ok(r)
}
struct Measured {
    /// luma at 1 %, 50 % and 99 %
    levels: [f32; 3],
    /// percent that is black or white
    crushed: f32,
    burnt: f32,
    saturation: f32,
    /// mean colour of the darkest and brightest quarter
    dark: Vec3,
    bright: Vec3,
}
impl Measured {
    fn of(p: &RgbaImage) -> Measured {
        let mut all: Vec<Vec3> = p.pixels().filter(|c| c[3] > 127).map(|c| vec3(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0).collect();
        if all.is_empty() { all.push(Vec3::ZERO) }
        all.sort_by(|a, b| a.dot(LUMA).total_cmp(&b.dot(LUMA)));
        let n = all.len();
        let at = |t: f32| all[((n - 1) as f32 * t) as usize].dot(LUMA);
        let share = |f: &dyn Fn(&Vec3) -> bool| all.iter().filter(|c| f(c)).count() as f32 / n as f32 * 100.0;
        let mean = |v: &[Vec3]| v.iter().sum::<Vec3>() / v.len().max(1) as f32;
        Measured { levels: [at(0.01), at(0.5), at(0.99)], crushed: share(&|c| c.max_element() < 2.5 / 255.0), burnt: share(&|c| c.min_element() > 252.5 / 255.0), saturation: all.iter().map(|c| color::rgb_to_hsv(c.to_array())[1]).sum::<f32>() / n as f32, dark: mean(&all[..n.div_ceil(4)]), bright: mean(&all[n - n.div_ceil(4)..]) }
    }
    fn numbers(&self) -> Value {
        let hex = |c: Vec3| { let c = (c * 255.0 + 0.5).to_array().map(|v| v as u8); format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) };
        json!({ "black": num(self.levels[0]), "middle": num(self.levels[1]), "white": num(self.levels[2]), "crushed_percent": num(self.crushed), "burnt_percent": num(self.burnt), "saturation": num(self.saturation), "shadows": hex(self.dark), "highlights": hex(self.bright) })
    }
    fn says(&self) -> Vec<String> {
        let mut v = vec![];
        let [b, m, w] = self.levels;
        if self.crushed > 3.0 { v.push(format!("{:.0} % is pure black: raise the shadows, {{\"curve\": [[0, 0.04], [1, 1]]}}", self.crushed)) }
        if self.burnt > 3.0 { v.push(format!("{:.0} % is burnt to white: lower exposure or highlights", self.burnt)) }
        if b > 0.12 { v.push(format!("nothing is darker than {:.0} %: the picture looks foggy; lower the shadows or add contrast", b * 100.0)) }
        if w < 0.75 { v.push(format!("nothing is brighter than {:.0} %: raise highlights or exposure", w * 100.0)) }
        if m < 0.15 { v.push("most of it is dark: raise the midtones".into()) } else if m > 0.75 { v.push("most of it is very bright: lower the midtones".into()) }
        for (name, c) in [("shadows", self.dark), ("highlights", self.bright)] {
            let [h, s, _] = color::rgb_to_hsv(c.to_array());
            if s > 0.22 && c.max_element() > 0.08 { v.push(format!("the {name} lean to {}", hue_name(h))) }
        }
        if self.saturation < 0.05 { v.push("it has almost no colour".into()) } else if self.saturation > 0.65 { v.push("the colours are very strong".into()) }
        if v.is_empty() { v.push("black, white and colours are in the usual range".into()) }
        v
    }
}
fn hue_name(h: f32) -> &'static str {
    ["red", "orange", "yellow", "green", "green", "teal", "cyan", "blue", "blue", "violet", "magenta", "pink"][((h * 12.0 + 0.5) as usize) % 12]
}
fn drawn(p: &RgbaImage) -> RgbaImage {
    const W: usize = 512;
    const H: usize = 320;
    let back = Rgba([16, 17, 19, 255]);
    let lines = |i: &mut RgbaImage| for t in 1..4 { for x in 0..i.width() { i.put_pixel(x, i.height() * t / 4, Rgba([44, 46, 52, 255])) } };
    // points that lie on each other get brighter
    let glow = |n: f32, most: f32| (n / most).powf(0.45).min(1.0);
    let y_of = |v: f32| ((1.0 - v.clamp(0.0, 1.0)) * (H - 1) as f32) as usize;
    let on: Vec<(f32, Vec3)> = p.enumerate_pixels().filter(|c| c.2[3] > 127).map(|(x, _, c)| (x as f32 / p.width() as f32, vec3(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0)).collect();
    let trace = |from: usize, wide: usize, f: &dyn Fn(Vec3) -> f32, tone: [f32; 3], to: &mut Vec<Vec3>| {
        let mut n = vec![0f32; wide * H];
        for (x, c) in &on { n[y_of(f(*c)) * wide + ((x * wide as f32) as usize).min(wide - 1)] += 1.0 }
        let most = (on.len() as f32 / wide as f32 / 10.0).max(1.0);
        for y in 0..H { for x in 0..wide { let v = n[y * wide + x]; if v > 0.0 { to[y * W + from + x] += Vec3::from(tone) * (0.25 + 0.75 * glow(v, most)) } } }
    };
    let finish = |v: Vec<Vec3>| { let mut i = RgbaImage::from_pixel(W as u32, H as u32, back); lines(&mut i); for (k, c) in v.iter().enumerate() { if *c != Vec3::ZERO { let c = (c.min(Vec3::ONE) * 255.0).to_array().map(|v| v as u8); i.put_pixel((k % W) as u32, (k / W) as u32, Rgba([c[0], c[1], c[2], 255])) } } i };
    let mut wave = vec![Vec3::ZERO; W * H];
    trace(0, W, &|c| c.dot(LUMA), [0.85, 0.9, 0.85], &mut wave);
    let mut parade = vec![Vec3::ZERO; W * H];
    for (k, t) in [[1.0, 0.3, 0.25], [0.3, 1.0, 0.35], [0.35, 0.5, 1.0]].into_iter().enumerate() { trace(k * W / 3 + 4, W / 3 - 8, &|c| c[k], t, &mut parade) }
    // histogram
    let mut hist = vec![Vec3::ZERO; W * H];
    for k in 0..3 {
        let mut n = vec![0f32; 128];
        for (_, c) in &on { n[(c[k] * 127.0) as usize] += 1.0 }
        // one full bar at the ends must not press the rest flat
        let mut sorted = n.clone();
        sorted.sort_by(f32::total_cmp);
        let most = sorted[122].max(1.0);
        for x in 0..W { let h = ((n[x * 128 / W] / most).min(1.0) * (H - 4) as f32) as usize; for y in H - h..H { hist[y * W + x][k] += 0.75 } }
    }
    // hue around the middle, strength outwards
    let mut vector = vec![Vec3::ZERO; W * H];
    let (cx, cy, r) = (W as f32 / 2.0, H as f32 / 2.0, H as f32 * 0.9);
    let tone = |c: Vec3| { let y = c.dot(vec3(0.299, 0.587, 0.114)); vec2((c.z - y) * 0.564, (c.x - y) * 0.713) };
    let place = |t: Vec2| (((cx + t.x * r) as usize).min(W - 1), ((cy - t.y * r) as usize).min(H - 1));
    let mut n = vec![(0f32, Vec3::ZERO); W * H];
    for (_, c) in &on { let (x, y) = place(tone(*c)); let q = &mut n[y * W + x]; q.0 += 1.0; q.1 += *c }
    for (k, (c, sum)) in n.iter().enumerate() { if *c > 0.0 { let m = *sum / *c; vector[k] = (m / m.max_element().max(0.05)).lerp(Vec3::ONE, 0.15) * (0.3 + 0.7 * glow(*c, on.len() as f32 / 2000.0)) } }
    for (name, h) in [("r", 0.0), ("y", 1.0), ("g", 2.0), ("c", 3.0), ("b", 4.0), ("m", 5.0)] {
        _ = name;
        let c = Vec3::from(color::hsv_to_rgb([h / 6.0, 1.0, 0.75]));
        let (x, y) = place(tone(c));
        for d in -5i32..=5 { for (px, py) in [(x as i32 + d, y as i32 - 5), (x as i32 + d, y as i32 + 5), (x as i32 - 5, y as i32 + d), (x as i32 + 5, y as i32 + d)] { if px >= 0 && py >= 0 && (px as usize) < W && (py as usize) < H { vector[py as usize * W + px as usize] = c } } }
    }
    // where skin of every shade lies
    for i in 0..140 { let t = vec2(-0.5376, 0.8432) * i as f32 / 140.0 * 0.4; let (x, y) = place(t); vector[y * W + x] = vector[y * W + x].max(Vec3::splat(0.35)) }
    let mut all = vec![("PICTURE".to_string(), fitted(p, W as u32, H as u32)), ("WAVEFORM".into(), finish(wave)), ("RGB PARADE".into(), finish(parade))];
    all.extend([("HISTOGRAM".into(), finish(hist)), ("VECTORSCOPE, LINE = SKIN".into(), finish(vector))]);
    pictures::sheet(&all, 3)
}

/// Write the colour changes of the scene or a strip as a .cube table, for DaVinci Resolve, Nuke, Premiere, Photoshop or a camera monitor. It works on finished sRGB pictures.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WriteLut {
    /// .cube
    path: String,
    strip: Option<String>,
    /// steps per side
    #[serde(default = "side")]
    size: u32,
}
fn side() -> u32 {
    33
}
fn lut(s: &mut Session, p: WriteLut) -> Result<Value> {
    if !(2..=65).contains(&p.size) { return Err(Error::invalid("\"size\" goes from 2 to 65; 17, 33 and 65 are usual")) }
    let g = current(&s.doc, p.strip.as_deref())?;
    if g == Grade::default() { return Err(Error::invalid("there are no colour changes to write; make some with grade.set or grade.match")) }
    let mut path = s.doc.resolve_path(&p.path);
    if path.extension().is_none() { path.set_extension("cube"); }
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?; }
    let name = path.file_stem().map_or("genga".into(), |n| n.to_string_lossy().into_owned());
    std::fs::write(&path, g.table(&name, p.size as usize).cube()).map_err(|e| Error::io(&path, e))?;
    Ok(json!({ "path": path, "size": p.size }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage() -> Session {
        let mut s = Session::with(Doc::empty());
        s.call("object.add", json!({"type": "sphere", "name": "Ball", "size": 2, "location": [0, 0, 1]})).unwrap();
        s.call("object.add", json!({"type": "plane", "name": "Floor", "size": 20})).unwrap();
        s.call("material.add", json!({"name": "Red", "color": "#c05030", "objects": "Ball"})).unwrap();
        s.call("light.rig", json!({"preset": "studio"})).unwrap();
        s.call("camera.add", json!({"location": [3, -6, 3], "target": [0, 0, 0.8]})).unwrap();
        s.doc.scene_mut().render.device = Device::Cpu;
        (s.doc.scene_mut().render.resolution_x, s.doc.scene_mut().render.resolution_y) = (320, 180);
        s
    }
    #[test]
    fn every_look_changes_the_picture_and_reset_takes_it_away() {
        let mut s = stage();
        for l in LOOKS {
            let g = grade_of(&s.doc, &Set { look: Some(l.0.into()), ..Set::default() }).unwrap();
            assert!(g != Grade::default(), "{}", l.0);
            // black and white stay on their ends, and nothing gets more than it can be
            let (b, w) = (g.picture([0; 3]), g.picture([255; 3]));
            assert!(b.iter().all(|v| *v < 60) && w.iter().any(|v| *v > if l.0 == "day_for_night" { 120 } else { 190 }), "{}: {b:?} {w:?}", l.0);
        }
        let r = s.call("grade.set", json!({"look": "noir"})).unwrap().result;
        assert!(r["measured"]["saturation"].as_f64().unwrap() < 0.02, "{r}");
        let r = s.call("grade.set", json!({"reset": true, "shadows": {"color": "blue", "amount": 0.6}, "picture": false})).unwrap().result;
        let l = s.doc.scene.post.lift;
        assert!(l[2] > 0.015 && l[0] < 0.0 && Vec3::from(l).dot(LUMA).abs() < 1e-6, "{r}");
        s.call("grade.set", json!({"reset": true, "picture": false})).unwrap();
        assert_eq!(Grade::of(&s.doc.scene.post), Grade::default());
        let e = s.call("grade.set", json!({"look": "teal"})).unwrap_err().to_string();
        assert!(e.contains("teal_orange"), "{e}");
    }
    #[test]
    fn a_picture_takes_the_colours_of_another() {
        let mut s = stage();
        let f = std::env::temp_dir().join(format!("genga-match-{}.png", std::process::id()));
        // a dark blue evening
        RgbaImage::from_fn(200, 120, |x, y| { let v = (x + y) as f32 / 320.0; Rgba([(20.0 + 60.0 * v) as u8, (30.0 + 90.0 * v) as u8, (70.0 + 130.0 * v) as u8, 255]) }).save(&f).unwrap();
        let r = s.call("grade.match", json!({"reference": f, "strength": 1})).unwrap().result;
        let v = |w: &str, k: &str| r[w][k].as_f64().unwrap();
        assert!((v("after", "middle") - v("reference", "middle")).abs() < (v("before", "middle") - v("reference", "middle")).abs() * 0.4, "{r}");
        let blue = |w: &str| { let c = r[w]["highlights"].as_str().unwrap(); i32::from_str_radix(&c[5..7], 16).unwrap() - i32::from_str_radix(&c[1..3], 16).unwrap() };
        assert!(blue("before") < 10 && blue("after") > 40, "{r}");
        // the same table in a file of another program
        let c = f.with_extension("cube");
        s.call("grade.lut", json!({"path": c})).unwrap();
        s.call("grade.set", json!({"reset": true, "lut": c, "picture": false})).unwrap();
        assert!(s.doc.scene.post.lut.as_ref().unwrap().side == 33);
        for x in [f, c] { _ = std::fs::remove_file(x) }
    }
    #[test]
    fn scopes_say_what_is_wrong() {
        let mut s = stage();
        s.call("grade.set", json!({"exposure": 6, "picture": false})).unwrap();
        let r = s.call("grade.scopes", json!({})).unwrap().result;
        assert!(r["says"].as_array().unwrap().iter().any(|t| t.as_str().unwrap().contains("burnt")), "{r}");
        assert!(std::path::Path::new(r["picture"].as_str().unwrap()).is_file());
    }
}
