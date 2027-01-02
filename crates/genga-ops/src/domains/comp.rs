//! Putting pictures together: green screens, cutting out by name, layers.

use super::{grade, num, strip};
use crate::{pictures, *};
use image::{Rgba, RgbaImage};
use genga_core::*;
use genga_render::{Frame, View, post};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

pub(crate) fn register(r: &mut Registry) {
    r.op("comp.key", key);
    r.op("comp.cutout", cutout);
    r.op("comp.merge", merge);
}

// ---------------------------------------------------------------- green screen

/// Take the green or blue screen out of a film or picture and lay it over the scene: `{"path": "actor.mp4"}` is enough. The colour of the screen is found at the edges of the picture, its light is taken off hair and skin, soft edges stay soft. Answers with the original, the matte, what is left, and all of it over the scene.
///
/// The film becomes a strip on the time line, so film.render has it in place; call it again with `strip` to change the numbers. Something of the screen stays: more `range`. Parts of the actor vanish: less. Green things of the actor get thin: less `soft`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KeyP {
    /// film or picture in front of a screen
    path: Option<String>,
    /// or a strip that is already on the time line
    strip: Option<String>,
    /// "auto" (default), "green", "blue", or the colour of the screen
    color: Option<String>,
    /// 0..1, default 0.35: how unlike the screen a colour may be and still go
    range: Option<f32>,
    /// 0..1, default 0.8: width of soft edges; less makes them harder
    soft: Option<f32>,
    /// 0..1, default 1: take the light of the screen off the actor
    spill: Option<f32>,
    /// where the strip begins; default: the first frame
    frame_start: Option<f32>,
    /// pictures: size, 1 = as large as the frame
    scale: Option<f32>,
    /// pictures: [x, y], 0..1 from the left and from the bottom
    location: Option<[f32; 2]>,
    /// take the key off again
    #[serde(default)]
    off: bool,
}
fn key(s: &mut Session, p: KeyP) -> Result<Value> {
    let name = match (&p.strip, &p.path) {
        (Some(n), None) => n.clone(),
        (None, Some(f)) => {
            let full = s.doc.resolve_path(f);
            let still = image::ImageReader::open(&full).map_err(|e| Error::io(&full, e))?.with_guessed_format().is_ok_and(|r| r.format().is_some_and(|f| f != image::ImageFormat::Gif));
            let start = p.frame_start.unwrap_or(s.doc.scene.frame_start as f32);
            let mut q = json!({ "type": if still { "image" } else { "movie" }, "path": f, "frame_start": start });
            if still { for (k, v) in [("scale", json!(p.scale)), ("location", json!(p.location))] { if !v.is_null() { q[k] = v } } }
            let r = s.sub("strip.add", q)?;
            r["name"].as_str().or(r["strip"].as_str()).ok_or_else(|| Error::other("the strip has no name"))?.to_string()
        }
        _ => return Err(Error::invalid("give \"path\" (a film or picture) or \"strip\" (one that is on the time line)")),
    };
    let i = strip::strip_index(&s.doc, &name)?;
    if !matches!(s.doc.scene.strips[i].kind, StripKind::Image { .. } | StripKind::Movie { .. }) { return Err(Error::invalid(format!("strip \"{name}\" is no film and no picture"))) }
    let old = s.doc.scene.strips[i].key;
    s.doc.scene_mut().strips[i].key = None;
    if p.off { return Ok(json!({ "strip": name, "key": null })) }
    let plain = grade::alone(s, &name)?;
    let mut k = old.unwrap_or_default();
    match p.color.as_deref().map(|c| c.trim().to_lowercase()).as_deref() {
        None if old.is_some() => {}
        None | Some("auto") => k.color = screen(&plain).ok_or_else(|| Error::invalid("there is no green or blue screen at the edges of the picture; say which colour it has: {\"color\": \"#3fae4a\"}"))?,
        Some("green") => k.color = near(&plain, 1.0 / 3.0).unwrap_or(color::srgb8_to_linear([32, 177, 64])),
        Some("blue") => k.color = near(&plain, 0.62).unwrap_or(color::srgb8_to_linear([24, 76, 190])),
        Some(c) => { let c = color::parse_color(&json!(c))?; k.color = [c[0], c[1], c[2]] }
    }
    for (name, v, to) in [("range", p.range, &mut k.range), ("soft", p.soft, &mut k.soft), ("spill", p.spill, &mut k.spill)] {
        let Some(v) = v else { continue };
        if !(0.0..=1.0).contains(&v) { return Err(Error::invalid(format!("\"{name}\" is {v}; 0 to 1 is possible"))) }
        *to = v;
    }
    let i = strip::strip_index(&s.doc, &name)?;
    s.doc.scene_mut().strips[i].key = Some(k);
    let cut = grade::alone(s, &name)?;
    let (from, to) = (s.doc.scene.strips[i].frame_start, s.doc.scene.strips[i].frame_end);
    // over what the film shows while the strip is there
    let mut d = s.doc.clone();
    d.scene_mut().frame_current = d.scene.frame_current.clamp(from, (to - 1.0).max(from));
    let whole = grade::seen(s, &[&d], grade::WIDE)?.remove(0);
    let n = (cut.width() * cut.height()).max(1) as f32;
    let seen = plain.pixels().filter(|c| c[3] > 0).count().max(1) as f32;
    let share = |f: &dyn Fn(u8) -> bool| cut.pixels().zip(plain.pixels()).filter(|(c, p)| p[3] > 0 && f(c[3])).count() as f32 / seen * 100.0;
    let (there, soft) = (share(&|a| a > 250), share(&|a| a > 5 && a <= 250));
    if there + soft < 0.5 { s.note("nearly nothing is left: lower \"range\", or the colour of the screen is wrong") }
    if there + soft > 97.0 { s.note("nearly nothing was taken away: raise \"range\", or the colour of the screen is wrong") }
    if soft > 25.0 { s.note("much of the picture is half there: the screen is lit unevenly; raise \"range\" or lower \"soft\"") }
    _ = n;
    let matte = RgbaImage::from_fn(cut.width(), cut.height(), |x, y| { let a = cut.get_pixel(x, y)[3]; Rgba([a, a, a, 255]) });
    let sheet = pictures::sheet(&[("ORIGINAL".into(), plain), ("MATTE, WHITE STAYS".into(), matte), ("CUT OUT".into(), checked(&cut)), ("IN THE FILM".into(), whole)], 2);
    let hex = color::linear_to_srgb8(k.color);
    Ok(json!({ "strip": name, "frames": [num(from), num(to - 1.0)], "screen": format!("#{:02x}{:02x}{:02x}", hex[0], hex[1], hex[2]), "range": num(k.range), "soft": num(k.soft), "spill": num(k.spill), "stays_percent": num(there), "soft_percent": num(soft), "picture": pictures::store(&sheet, None, "key")? }))
}
/// The strong green or blue that most of the border has.
fn screen(p: &RgbaImage) -> Option<[f32; 3]> {
    let (w, h) = p.dimensions();
    let edge = (w.min(h) / 12).max(2);
    let all: Vec<[u8; 3]> = p.enumerate_pixels().filter(|(x, y, c)| c[3] > 250 && (*x < edge || *y < edge || *x >= w - edge)).map(|(_, _, c)| [c[0], c[1], c[2]]).collect();
    let mut count = [0usize; 36];
    let hue = |c: &[u8; 3]| { let [h, s, v] = color::rgb_to_hsv(c.map(|v| v as f32 / 255.0)); (s > 0.3 && v > 0.15 && (0.2..0.72).contains(&h)).then_some((h * 36.0) as usize % 36) };
    all.iter().filter_map(hue).for_each(|h| count[h] += 1);
    let best = (0..36).max_by_key(|h| count[*h])?;
    if count[best] * 6 < all.len().max(1) { return None }
    middle(all.iter().filter(|c| hue(c).is_some_and(|h| h.abs_diff(best) <= 1)).copied().collect())
}
/// The usual colour among those with about this hue.
fn near(p: &RgbaImage, hue: f32) -> Option<[f32; 3]> {
    let v: Vec<[u8; 3]> = p.pixels().map(|c| [c[0], c[1], c[2]]).filter(|c| { let [h, s, v] = color::rgb_to_hsv(c.map(|v| v as f32 / 255.0)); (h - hue).abs() < 0.09 && s > 0.3 && v > 0.15 }).collect();
    (v.len() > 200).then(|| middle(v)).flatten()
}
fn middle(mut v: Vec<[u8; 3]>) -> Option<[f32; 3]> {
    if v.is_empty() { return None }
    Some(color::srgb8_to_linear([0, 1, 2].map(|k| { let n = v.len() / 2; v.select_nth_unstable_by_key(n, |c| c[k]).1[k] })))
}
/// Over grey checks, so that holes can be seen.
fn checked(p: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(p.width(), p.height(), |x, y| {
        let (c, a) = (p.get_pixel(x, y), p.get_pixel(x, y)[3] as u32);
        let back = if (x / 12 + y / 12) % 2 == 0 { 92 } else { 128 };
        Rgba([0, 1, 2].map(|k| ((c[k] as u32 * a + back * (255 - a)) / 255) as u8).into_iter().chain([255]).collect::<Vec<_>>().try_into().unwrap())
    })
}

// ---------------------------------------------------------------- cutting out

/// Render the scene in layers, cut out by name: every object (with its children) or group of objects as its own PNG with transparent background, and everything else as the background. `{"layers": {"crane": "Crane", "people": ["Anna", "Ben"]}}`. Put them together again with comp.merge, each with its own colours, or take them to another program.
///
/// Laid over each other in the order of the answer they give the whole picture again: a layer has only what the camera sees of it. With `whole: true` it also has what other things hide. For Nuke, Fusion or After Effects: render.image to an .exr has Cryptomatte layers with all object names in it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cutout {
    /// {"name": object or list of objects (patterns like "Wheel*" work)}, or a list of objects that become one layer each
    layers: Layers,
    /// folder for the files; default: a new one in the temporary folder
    folder: Option<String>,
    frame: Option<f32>,
    width: Option<u32>,
    height: Option<u32>,
    samples: Option<u32>,
    /// also what is hidden behind other things
    #[serde(default)]
    whole: bool,
    /// also a black and white matte for each
    #[serde(default)]
    mattes: bool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Layers {
    Named(BTreeMap<String, Names>),
    List(Vec<String>),
}
fn cutout(s: &mut Session, p: Cutout) -> Result<Value> {
    let asked: Vec<(String, Names)> = match p.layers {
        Layers::Named(m) => m.into_iter().collect(),
        Layers::List(l) => l.into_iter().map(|n| (n.clone(), Names::from(&*n))).collect(),
    };
    if asked.is_empty() || asked.len() > 24 { return Err(Error::invalid("1 to 24 layers are possible")) }
    let mut of: BTreeMap<String, usize> = BTreeMap::new();
    for (i, (_, n)) in asked.iter().enumerate() { for o in s.targets(Some(n))? { for x in s.doc.with_descendants(&o) { of.entry(x).or_insert(i); } } }
    let frame = p.frame.unwrap_or(s.doc.scene.frame_current);
    if s.doc.scene.camera_at(frame).is_none() { return Err(Error::invalid("the scene has no camera; camera.frame sets one up")) }
    let folder = match &p.folder {
        Some(f) => s.doc.resolve_path(f),
        None => std::env::temp_dir().join("genga").join(format!("layers-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()))),
    };
    std::fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;

    let mut doc = s.doc.clone();
    let r = &mut doc.scene_mut().render;
    let (w, h) = r.size();
    let (w, h) = match (p.width, p.height) { (None, None) => (w, h), (Some(x), None) => (x, (x * h).div_ceil(w)), (None, Some(y)) => ((y * w).div_ceil(h), y), (Some(x), Some(y)) => (x, y) };
    if w == 0 || h == 0 || w > 8192 || h > 8192 { return Err(Error::invalid("the picture can have 1 to 8192 pixels per side")) }
    (r.resolution_x, r.resolution_y, r.resolution_percentage, r.use_motion_blur) = (w, h, 100, false);
    if let Some(n) = p.samples { r.samples = n.max(1) }
    // glow and bars belong to the finished picture
    let post = &mut doc.scene_mut().post;
    (post.bloom, post.streaks, post.diffusion, post.letterbox, post.film_grain, post.vignette, post.chromatic_aberration, post.lens_distortion) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);

    // ---- who is where, four times as fine as the picture
    let scene = s.picture_render(&doc, frame, frame);
    let names: Vec<Option<usize>> = scene.instances.iter().map(|i| of.get(&*i.object).copied()).collect();
    let cover = if p.whole { None } else { Some(shares(s, &doc, &scene, (w, h), &names, asked.len())?) };
    let mut files = vec![];
    let mut shown = vec![];
    let mut whole: Option<RgbaImage> = None;
    let count = asked.len() + 1;
    for i in 0..count {
        s.progress(i as f32 / count as f32, "rendering layers")?;
        // the others still throw shadows and show in mirrors
        let mut d = doc.clone();
        let back = i == asked.len();
        let names: Vec<String> = d.objects.keys().cloned().collect();
        for n in names {
            let mine = of.get(&n).copied();
            if if back { mine.is_some() } else { mine != Some(i) } { if let Ok(o) = d.object_mut(&n) { o.visible_camera = false; } }
        }
        d.scene_mut().render.film_transparent = !back || doc.scene.render.film_transparent;
        let mut pic = shot(s, &d, frame)?;
        if let (Some(c), false) = (&cover, back) {
            // how much of each pixel it has, seen from the camera; the colour is its own, without a fringe
            pic.par_chunks_mut(4).enumerate().for_each(|(k, px)| px[3] = px[3].min((c[k * asked.len() + i] * 255.0 + 0.5) as u8));
        }
        let name = if back { "background".to_string() } else { asked[i].0.clone() };
        let file = folder.join(format!("{}{}.png", if back { "0-" } else { "" }, name.replace(['/', '\\', ':'], "-")));
        pic.save(&file).map_err(|e| Error::io(&file, e))?;
        let covers = pic.pixels().map(|c| c[3] as f32).sum::<f32>() / 2.55 / (w * h) as f32;
        let mut line = json!({ "layer": name, "path": file, "covers_percent": num(covers.min(100.0)) });
        if p.mattes && !back {
            let m = folder.join(format!("{}-matte.png", asked[i].0.replace(['/', '\\', ':'], "-")));
            image::GrayImage::from_fn(w, h, |x, y| image::Luma([pic.get_pixel(x, y)[3]])).save(&m).map_err(|e| Error::io(&m, e))?;
            line["matte"] = json!(m);
        }
        if covers == 0.0 && !back { s.note(format!("the camera sees nothing of layer \"{}\"", asked[i].0)) }
        shown.push((name.to_uppercase(), checked(&grade::fitted(&pic, 480, 480))));
        if back { files.insert(0, line); whole = Some(pic) } else { files.push(line) }
    }
    _ = whole;
    let last = shown.pop().unwrap();
    shown.insert(0, last);
    let n = shown.len();
    let sheet = pictures::sheet(&shown, if n <= 4 { 2 } else { 3 });
    Ok(json!({ "folder": folder, "width": w, "height": h, "layers": files, "picture": pictures::store(&sheet, None, "layers")? }))
}
fn traced(s: &mut Session, d: &Doc, frame: f32) -> Result<Frame> {
    let scene = s.picture_render(d, frame, frame);
    let set = d.scene.render.clone();
    let (w, h) = set.size();
    let view = View { width: w, height: h, ..View::of(&scene)? };
    s.renderer()?;
    let mut r = s.take_renderer().unwrap();
    let f = r.sync(&scene).and_then(|_| r.render(&view, &set, &mut |done| s.progress(done, "rendering").is_ok()));
    s.give_renderer(r);
    f
}
fn shot(s: &mut Session, d: &Doc, frame: f32) -> Result<RgbaImage> {
    Ok(post::finish(traced(s, d, frame)?, &d.scene, frame))
}
/// For every pixel the share of each layer.
fn shares(s: &mut Session, doc: &Doc, scene: &EvalScene, (w, h): (u32, u32), layer: &[Option<usize>], layers: usize) -> Result<Vec<f32>> {
    let mut d = doc.clone();
    let fine = if w.max(h) <= 2048 { 4 } else { 2 };
    let r = &mut d.scene_mut().render;
    (r.resolution_x, r.resolution_y, r.samples, r.use_denoising, r.engine) = (w * fine, h * fine, 1, false, Engine::Fast);
    _ = scene;
    let f = traced(s, &d, 0.0f32.max(scene.frame))?;
    let (k, wide) = ((f.aux_scale.max(1) * fine) as usize, (w * fine * f.aux_scale.max(1)) as usize);
    let mut out = vec![0f32; (w * h) as usize * layers];
    out.par_chunks_mut(w as usize * layers).enumerate().for_each(|(y, row)| {
        for x in 0..w as usize {
            for j in 0..k * k {
                let id = f.instance_id[(y * k + j / k) * wide + x * k + j % k];
                if let Some(l) = layer.get(id.wrapping_sub(1) as usize).copied().flatten() { row[x * layers + l] += 1.0 / (k * k) as f32 }
            }
        }
    });
    Ok(out)
}

// ---------------------------------------------------------------- merging

/// Lay pictures over each other, the first one at the bottom: blend modes, opacity, mattes, blur, place, and own colours for each (the words of grade.set). `{"layers": [{"image": "0-background.png", "blur": 4}, {"image": "crane.png", "grade": {"look": "vivid"}}], "path": "out.png"}`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Merge {
    layers: Vec<Layer>,
    /// .png or .jpg; default: a new file in the temporary folder
    path: Option<String>,
    /// colours of the finished picture
    grade: Option<grade::Set>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Layer {
    /// a file, or an image of the document
    image: Option<String>,
    /// or a plain colour
    color: Option<Color>,
    #[serde(default)]
    blend: Blend,
    /// 0..1
    opacity: Option<f32>,
    /// picture whose brightness says where this layer is (a matte)
    matte: Option<String>,
    #[serde(default)]
    invert_matte: bool,
    /// take a green or blue screen away first: "auto", "green", "blue" or a colour
    key: Option<String>,
    /// pixels
    blur: Option<f32>,
    /// pixels to the right and up
    #[serde(default)]
    r#move: [f32; 2],
    /// around the middle
    scale: Option<f32>,
    grade: Option<grade::Set>,
}
#[derive(Clone, Copy, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Blend {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Lighten,
    Darken,
    Difference,
    /// hue and strength of this layer, brightness of what is below
    Color,
}
fn load(s: &Session, name: &str) -> Result<RgbaImage> {
    let path = s.doc.resolve_path(name);
    if path.is_file() { return Ok(image::open(&path).map_err(|e| Error::io(&path, e))?.to_rgba8()) }
    grade::picture_of(s, name)
}
fn merge(s: &mut Session, p: Merge) -> Result<Value> {
    let mut out: Option<Vec<Vec4>> = None;
    let mut size = (0, 0);
    // a colour at the bottom takes the size of the first picture
    for l in &p.layers { if let (Some(i), (0, 0)) = (&l.image, size) { size = load(s, i)?.dimensions() } }
    if size == (0, 0) { return Err(Error::invalid("at least one layer needs an \"image\"")) }
    let (w, h) = size;
    for (n, l) in p.layers.iter().enumerate() {
        let mut pic = match (&l.image, &l.color) {
            (Some(i), None) => load(s, i)?,
            (None, Some(c)) => { let k = color::linear_to_srgb8(c.rgb()); RgbaImage::from_pixel(w, h, Rgba([k[0], k[1], k[2], (c.0[3].clamp(0.0, 1.0) * 255.0) as u8])) }
            _ => return Err(Error::invalid(format!("layer {n} needs either \"image\" or \"color\""))),
        };
        if let Some(k) = &l.key {
            let mut key = ScreenKey::default();
            key.color = match &*k.trim().to_lowercase() { "auto" => screen(&pic).ok_or_else(|| Error::invalid(format!("layer {n} has no green or blue screen at its edges; give its colour")))?, "green" => near(&pic, 1.0 / 3.0).unwrap_or(key.color), "blue" => near(&pic, 0.62).unwrap_or(color::srgb8_to_linear([24, 76, 190])), c => { let c = color::parse_color(&json!(c))?; [c[0], c[1], c[2]] } };
            genga_video::cut(&mut pic, &key);
        }
        if let Some(g) = &l.grade { genga_video::paint(&mut pic, &grade::grade_of(&s.doc, g)?.table("", 33)); }
        let scale = l.scale.unwrap_or(1.0);
        if !(0.001..=100.0).contains(&scale) { return Err(Error::invalid(format!("the scale of layer {n} is {scale}; 1 leaves it as it is"))) }
        // premultiplied from here on
        let mut px = placed(&pic, (w, h), scale, l.r#move);
        if let Some(m) = &l.matte {
            let m = placed(&load(s, m)?, (w, h), scale, l.r#move);
            px.par_iter_mut().zip(&m).for_each(|(c, m)| { let v = m.truncate().dot(grade_luma()) + 0.0; *c *= if l.invert_matte { 1.0 - v } else { v } });
        }
        if let Some(b) = l.blur.filter(|b| *b > 0.0) { soften(&mut px, w as usize, b.min(500.0)) }
        let o = l.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
        match &mut out {
            None => { px.par_iter_mut().for_each(|c| *c *= o); out = Some(px) }
            Some(below) => below.par_iter_mut().zip(&px).for_each(|(b, t)| *b = blended(*b, *t * o, l.blend)),
        }
    }
    let out = out.unwrap_or_default();
    let mut pic = RgbaImage::from_fn(w, h, |x, y| {
        let c = out[(y * w + x) as usize];
        let k = if c.w > 1e-4 { c.truncate() / c.w } else { Vec3::ZERO };
        let k = (k.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).to_array().map(|v| v as u8);
        Rgba([k[0], k[1], k[2], (c.w.clamp(0.0, 1.0) * 255.0 + 0.5) as u8])
    });
    if let Some(g) = &p.grade { genga_video::paint(&mut pic, &grade::grade_of(&s.doc, g)?.table("", 33)); }
    let path = match &p.path {
        Some(f) => {
            let mut f = s.doc.resolve_path(f);
            if f.extension().is_none() { f.set_extension("png"); }
            if let Some(d) = f.parent().filter(|d| !d.as_os_str().is_empty()) { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?; }
            let jpg = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
            if jpg { image::DynamicImage::ImageRgba8(pic.clone()).to_rgb8().save(&f) } else { pic.save(&f) }.map_err(|e| Error::io(&f, e))?;
            f
        }
        None => pictures::store(&pic, None, "merge")?,
    };
    Ok(json!({ "path": path, "width": w, "height": h, "layers": p.layers.len() }))
}
fn grade_luma() -> Vec3 {
    genga_core::grade::LUMA
}
/// A picture on the canvas: in the middle, moved and scaled. Premultiplied.
fn placed(p: &RgbaImage, (w, h): (u32, u32), scale: f32, go: [f32; 2]) -> Vec<Vec4> {
    // pictures of another size are fitted first
    let fit = (w as f32 / p.width() as f32).min(h as f32 / p.height() as f32) * scale;
    let own;
    let p = if (fit - 1.0).abs() < 1e-3 { p } else { own = image::imageops::resize(p, ((p.width() as f32 * fit).round() as u32).clamp(1, 16384), ((p.height() as f32 * fit).round() as u32).clamp(1, 16384), image::imageops::FilterType::CatmullRom); &own };
    let (ox, oy) = ((w as f32 - p.width() as f32) / 2.0 + go[0], (h as f32 - p.height() as f32) / 2.0 - go[1]);
    let (ox, oy) = (ox.round() as i64, oy.round() as i64);
    (0..(w * h) as usize).into_par_iter().map(|i| {
        let (x, y) = ((i as u32 % w) as i64 - ox, (i as u32 / w) as i64 - oy);
        if x < 0 || y < 0 || x >= p.width() as i64 || y >= p.height() as i64 { return Vec4::ZERO }
        let c = p.get_pixel(x as u32, y as u32).0.map(|v| v as f32 / 255.0);
        vec3(c[0], c[1], c[2]).extend(1.0) * c[3]
    }).collect()
}
/// Three boxes are nearly a bell curve.
fn soften(p: &mut [Vec4], w: usize, radius: f32) {
    let r = ((radius / 1.7).round() as usize).max(1);
    let line = |v: &mut [Vec4]| {
        let n = v.len();
        for _ in 0..3 {
            let src = v.to_vec();
            let at = |i: i64| src[i.clamp(0, n as i64 - 1) as usize];
            let mut sum: Vec4 = (-(r as i64)..=r as i64).map(at).sum();
            for (i, o) in v.iter_mut().enumerate() {
                *o = sum / (2 * r + 1) as f32;
                sum += at(i as i64 + r as i64 + 1) - at(i as i64 - r as i64);
            }
        }
    };
    p.par_chunks_mut(w).for_each(line);
    let h = p.len() / w.max(1);
    let columns: Vec<Vec<Vec4>> = (0..w).into_par_iter().map(|x| { let mut c: Vec<Vec4> = (0..h).map(|y| p[y * w + x]).collect(); line(&mut c); c }).collect();
    p.par_chunks_mut(w).enumerate().for_each(|(y, row)| row.iter_mut().zip(&columns).for_each(|(o, c)| *o = c[y]));
}
fn blended(b: Vec4, t: Vec4, how: Blend) -> Vec4 {
    if t.w <= 0.0 && how != Blend::Add { return b }
    if how == Blend::Add { return (b + t).min(Vec4::splat(1.0).with_w(1.0)) }
    if how == Blend::Normal { return t + b * (1.0 - t.w) }
    let (cb, ct) = (if b.w > 0.0 { b.truncate() / b.w } else { Vec3::ZERO }, t.truncate() / t.w);
    let each = |f: &dyn Fn(f32, f32) -> f32| Vec3::from_array(std::array::from_fn(|k| f(cb[k], ct[k])));
    let m = match how {
        Blend::Multiply => cb * ct,
        Blend::Screen => cb + ct - cb * ct,
        Blend::Overlay => each(&|b, t| if b < 0.5 { 2.0 * b * t } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - t) }),
        Blend::SoftLight => each(&|b, t| if t < 0.5 { b - (1.0 - 2.0 * t) * b * (1.0 - b) } else { b + (2.0 * t - 1.0) * (b.sqrt() - b) }),
        Blend::Lighten => cb.max(ct),
        Blend::Darken => cb.min(ct),
        Blend::Difference => (cb - ct).abs(),
        Blend::Color => { let l = grade_luma(); (ct + (cb.dot(l) - ct.dot(l))).clamp(Vec3::ZERO, Vec3::ONE) }
        Blend::Normal | Blend::Add => ct,
    };
    // where nothing is below, the layer stays as it is
    let c = ct.lerp(m, b.w);
    (c * t.w).extend(t.w) + b * (1.0 - t.w)
}

// ---------------------------------------------------------------- Cryptomatte

/// MurmurHash3 (32 bit) of a name, as the Cryptomatte standard wants it.
fn murmur(name: &str) -> u32 {
    let (data, mut h) = (name.as_bytes(), 0u32);
    let mix = |k: u32| k.wrapping_mul(0xcc9e2d51).rotate_left(15).wrapping_mul(0x1b873593);
    let parts = data.chunks_exact(4);
    let rest = parts.remainder();
    for c in parts { h = (h ^ mix(u32::from_le_bytes(c.try_into().unwrap()))).rotate_left(13).wrapping_mul(5).wrapping_add(0xe6546b64) }
    if !rest.is_empty() { h ^= mix(rest.iter().enumerate().fold(0, |k, (i, b)| k | (*b as u32) << (8 * i))) }
    h ^= data.len() as u32;
    h = (h ^ h >> 16).wrapping_mul(0x85ebca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2ae35);
    h ^ h >> 16
}
/// The number that stands for a name in the picture: never infinite or not a number.
fn number(h: u32) -> f32 {
    f32::from_bits(h & 0x807f_ffff | (h >> 23 & 255).clamp(1, 254) << 23)
}
/// Channels and notes for an EXR file: which objects each pixel shows, and how much of them.
pub(super) struct Matte {
    pub channels: Vec<(String, Vec<f32>)>,
    pub notes: Vec<(String, String)>,
}
pub(super) fn cryptomatte(f: &Frame, scene: &EvalScene, doc: &Doc) -> Matte {
    let (w, h, k) = (f.width as usize, f.height as usize, f.aux_scale.max(1) as usize);
    let mut out = Matte { channels: vec![], notes: vec![] };
    // by object, and by the whole thing that an object belongs to
    let whole = |n: &str| { let mut n = n.to_string(); while let Some(p) = doc.objects.get(&n).and_then(|o| o.parent.clone()) { n = p } n };
    for (layer, name) in [("CryptoObject", &(|n: &str| n.to_string()) as &dyn Fn(&str) -> String), ("CryptoAsset", &whole)] {
        let names: Vec<String> = scene.instances.iter().map(|i| name(&i.object)).collect();
        let hash: Vec<f32> = names.iter().map(|n| number(murmur(n))).collect();
        let mut c = vec![vec![0f32; w * h]; 8];
        for i in 0..w * h {
            let mut n: Vec<(f32, f32)> = vec![];
            for j in 0..k * k {
                let id = f.instance_id.get((i / w * k + j / k) * w * k + i % w * k + j % k).copied().unwrap_or(0);
                let Some(v) = hash.get(id.wrapping_sub(1) as usize) else { continue };
                match n.iter_mut().find(|x| x.0 == *v) { Some(x) => x.1 += 1.0, None => n.push((*v, 1.0)) }
            }
            n.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (r, (v, count)) in n.iter().take(4).enumerate() { (c[r * 2][i], c[r * 2 + 1][i]) = (*v, count / (k * k) as f32) }
        }
        for (r, v) in c.into_iter().enumerate() { out.channels.push((format!("{layer}{:02}.{}", r / 4, ["R", "G", "B", "A"][r % 4]), v)) }
        let list: BTreeMap<&String, String> = names.iter().map(|n| (n, format!("{:08x}", number(murmur(n)).to_bits()))).collect();
        let id = &format!("{:08x}", murmur(layer))[..7];
        for (k, v) in [("name", layer.to_string()), ("hash", "MurmurHash3_32".into()), ("conversion", "uint32_to_float32".into()), ("manifest", json!(list).to_string())] { out.notes.push((format!("cryptomatte/{id}/{k}"), v)) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values from the reference implementation of MurmurHash3_x86_32 with seed 0.
    #[test]
    fn names_get_the_standard_numbers() {
        assert_eq!(murmur(""), 0);
        assert_eq!(murmur("hello"), 0x248bfa47);
        assert_eq!(murmur("hello, world"), 0x149bbb7f);
        assert_eq!(murmur("The quick brown fox jumps over the lazy dog"), 0x2e4ff723);
        assert!((0..20000).all(|i| number(murmur(&i.to_string())).is_normal()));
    }
    fn stage() -> Session {
        let mut s = Session::with(Doc::empty());
        s.call("object.add", json!({"type": "cube", "name": "Box", "size": 1, "location": [0, 0, 0.5]})).unwrap();
        s.call("object.add", json!({"type": "sphere", "name": "Ball", "size": 1, "location": [0.7, -1, 0.5]})).unwrap();
        s.call("object.add", json!({"type": "plane", "name": "Floor", "size": 20})).unwrap();
        s.call("material.add", json!({"name": "Red", "color": "#c03020", "objects": "Box"})).unwrap();
        s.call("light.rig", json!({"preset": "studio"})).unwrap();
        s.call("camera.add", json!({"location": [3, -6, 3], "target": [0, 0, 0.5]})).unwrap();
        s.doc.scene_mut().render.device = Device::Cpu;
        s
    }
    #[test]
    fn layers_give_the_picture_again() {
        let mut s = stage();
        let dir = std::env::temp_dir().join(format!("genga-layers-{}", std::process::id()));
        let r = s.call("comp.cutout", json!({"layers": {"box": "Box", "ball": "Ball"}, "folder": dir, "width": 160, "height": 90, "samples": 32})).unwrap().result;
        let files: Vec<&str> = r["layers"].as_array().unwrap().iter().map(|l| l["path"].as_str().unwrap()).collect();
        assert_eq!(files.len(), 3);
        let m = s.call("comp.merge", json!({"layers": files.iter().map(|f| json!({"image": f})).collect::<Vec<_>>(), "path": dir.join("all.png")})).unwrap().result;
        s.call("render.image", json!({"path": dir.join("one.png"), "width": 160, "height": 90, "samples": 32})).unwrap();
        let (a, b) = (image::open(m["path"].as_str().unwrap()).unwrap().to_rgb8(), image::open(dir.join("one.png")).unwrap().to_rgb8());
        let d: f32 = a.pixels().zip(b.pixels()).map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k]) as f32).sum::<f32>()).sum::<f32>() / (160.0 * 90.0 * 3.0);
        assert!(d < 4.0, "{d} of 255 levels apart");
        // the ball stands in front of the box: the box has a bite there
        let bx = image::open(files[2]).unwrap().to_rgba8();
        assert!(bx.pixels().any(|p| p[3] == 255) && bx.pixels().any(|p| p[3] == 0));
        _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_green_screen_picture_comes_over_the_scene() {
        let mut s = stage();
        let f = std::env::temp_dir().join(format!("genga-green-{}.png", std::process::id()));
        RgbaImage::from_fn(320, 180, |x, y| if (120..200).contains(&x) && y > 50 { Rgba([200, 120, 90, 255]) } else { Rgba([38, 190u8.saturating_sub((y / 6) as u8), 66, 255]) }).save(&f).unwrap();
        let r = s.call("comp.key", json!({"path": f})).unwrap().result;
        let stays = r["stays_percent"].as_f64().unwrap();
        assert!((stays - 18.0).abs() < 1.5 && r["soft_percent"].as_f64().unwrap() < 2.0, "{r}");
        let n = r["strip"].clone();
        let r = s.call("comp.key", json!({"strip": n, "off": true})).unwrap().result;
        assert!(r["key"].is_null() && s.doc.scene.strips[0].key.is_none());
        _ = std::fs::remove_file(f);
    }
}
