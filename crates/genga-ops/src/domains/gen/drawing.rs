//! Drawings: a picture painted over by words, and the movement between two painted pictures.

use super::{super::film, *};
use image::{GrayImage, Luma, RgbImage, imageops::FilterType};
use genga_gen::motion::{self, Tone};
use genga_video::{VideoOptions, VideoWriter};

/// Where a picture may change.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum Mask {
    /// a picture: white is painted, black stays
    File(String),
    Objects(MaskObjects),
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MaskObjects {
    /// only what these objects (with everything parented to them) cover, as the camera sees them
    objects: Names,
    /// so many pixels around them too (default 8; 24 when hair and clothes should get new outlines)
    grow: Option<u32>,
}
/// Paint a picture over in the look of the words: a plain render becomes a painted drawing with the same
/// place, pose and camera. 10 to 30 seconds each.
///
/// Say in this order: the kind of film, who and what is in the picture, what they do, the place. For an
/// anime frame begin with "Frame from a high budget Japanese anime film, hand painted background, clean cel
/// shading with soft gradients, fine ink lines, sunset light." Eyes, mouth and hands must be named, they
/// follow the words more than the picture. One in two or three pictures has a fault: use `tries` and choose.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Repaint {
    prompt: String,
    /// picture to paint over; default: what the scene camera sees now, rendered
    image: Option<String>,
    /// how much may change: 0.55 keeps the mistakes of the start too, 0.65 cleans them, 0.8 only keeps the composition (default 0.6)
    strength: Option<f32>,
    /// paint only here: a file with white where it may change, or {"objects": "Mira", "grow": 8}
    mask: Option<Mask>,
    /// 1 to 4 pictures with seeds that follow each other, to choose from
    tries: Option<u32>,
    /// another number gives another picture
    seed: Option<u64>,
    /// pixels of the result; default: as the picture it starts from
    width: Option<u32>,
    height: Option<u32>,
    /// PNG file; with several tries the seed is added to the name. Default: the temporary folder
    path: Option<String>,
    /// show the start next to the result
    #[serde(default)]
    compare: bool,
}
/// What the scene camera sees, through the renderer; `only` these objects on nothing.
fn camera_picture(s: &mut Session, w: Option<u32>, h: Option<u32>, only: Option<&Names>) -> Result<RgbaImage> {
    let to = store(&RgbaImage::new(1, 1), None, "camera")?;
    let mut p = json!({ "path": to });
    let mut size = |w: Option<u32>, h: Option<u32>| {
        if let Some(w) = w {
            p["width"] = json!(w);
        }
        if let Some(h) = h {
            p["height"] = json!(h);
        }
    };
    size(w, h);
    let before = s.doc.clone();
    if let Some(o) = only {
        let keep: std::collections::BTreeSet<String> = s.targets(Some(o))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
        let hide: Vec<String> = s.doc.objects.iter().filter(|(n, o)| !keep.contains(*n) && !matches!(o.data, ObjectData::Camera(_) | ObjectData::Light(_))).map(|(n, _)| n.clone()).collect();
        for n in hide {
            s.doc.object_mut(&n)?.hide_render = true;
        }
        p["transparent"] = json!(true);
        p["samples"] = json!(16);
    }
    let r = s.sub("render.image", p);
    s.doc = before;
    let i = r.and_then(|_| picture::read(&to));
    _ = std::fs::remove_file(&to);
    i
}
/// White where paint may go, as large as the picture.
fn mask_of(s: &mut Session, m: &Mask, (w, h): (u32, u32)) -> Result<GrayImage> {
    let (gray, grow) = match m {
        Mask::File(f) => {
            let i = load(s, f)?;
            (GrayImage::from_fn(i.width(), i.height(), |x, y| { let p = i.get_pixel(x, y); Luma([(p[0].max(p[1]).max(p[2]) as u32 * p[3] as u32 / 255) as u8]) }), 0)
        }
        Mask::Objects(o) => {
            let i = camera_picture(s, Some(w), Some(h), Some(&o.objects))?;
            (GrayImage::from_fn(i.width(), i.height(), |x, y| Luma([i.get_pixel(x, y)[3]])), o.grow.unwrap_or(8).min(200))
        }
    };
    let mut gray = if gray.dimensions() == (w, h) { gray } else { image::imageops::resize(&gray, w, h, FilterType::Triangle) };
    gray.pixels_mut().for_each(|p| p[0] = if p[0] > 100 { 255 } else { 0 });
    if grow > 0 {
        // a circle around every edge
        let r = grow as f32;
        let soft = image::imageops::fast_blur(&gray, r * 0.75);
        gray = GrayImage::from_fn(w, h, |x, y| Luma([if gray.get_pixel(x, y)[0] > 0 || soft.get_pixel(x, y)[0] > 23 { 255 } else { 0 }]));
    }
    let white = gray.pixels().filter(|p| p[0] > 0).count() as f32 / (w * h).max(1) as f32;
    if white < 0.0005 {
        return Err(Error::invalid(match m {
            Mask::File(f) => format!("the mask {f} is black everywhere, so nothing would be painted; white is where paint goes"),
            Mask::Objects(_) => "the camera does not see these objects, so nothing would be painted; look at the frame, or choose others".into(),
        }));
    }
    Ok(gray)
}
/// Sides that the painter can do: steps of 16, not more than 1536 x 1536 pixels in all or so.
fn paint_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let k = (1536.0 / w.max(h)).min(1.0).max(512.0 / w.max(h));
    let side = |v: f32| ((v * k / 16.0).round() as u32).max(16) * 16;
    (side(w), side(h))
}
fn check_words(prompt: &str, example: &str) -> Result<()> {
    if prompt.trim().is_empty() {
        return Err(Error::invalid(format!("\"prompt\" is empty; say what the picture shows, for example \"{example}\"")));
    }
    Ok(())
}
pub(super) fn repaint(s: &mut Session, p: Repaint) -> Result<Value> {
    check_words(&p.prompt, "Frame from a Japanese anime film, clean cel shading, fine ink lines. A girl with long black hair looks up, eyes open, lips closed. Station platform at sunset")?;
    let strength = p.strength.unwrap_or(0.6);
    if !(0.05..=1.0).contains(&strength) {
        return Err(Error::invalid(format!("\"strength\" is {strength}; use 0.05 to 1: 0.55 keeps nearly everything, 0.65 cleans it up, 0.8 keeps only the composition")));
    }
    let tries = p.tries.unwrap_or(1);
    if !(1..=4).contains(&tries) {
        return Err(Error::invalid(format!("\"tries\" is {tries}; use 1 to 4")));
    }
    for (v, what) in [(p.width, "width"), (p.height, "height")] {
        if v.is_some_and(|v| !(64..=8192).contains(&v)) {
            return Err(Error::invalid(format!("\"{what}\" is {}; use 64 to 8192 pixels", v.unwrap())));
        }
    }
    engine::ready(Pack::Words)?;
    let start = match &p.image {
        Some(i) => load(s, i)?,
        None => {
            s.progress(0.0, "Rendering what the camera sees")?;
            camera_picture(s, p.width, p.height, None)?
        }
    };
    let (w, h) = {
        let (a, b) = (start.width() as f32, start.height() as f32);
        match (p.width, p.height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ((w as f32 * b / a).round() as u32).max(1)),
            (None, Some(h)) => (((h as f32 * a / b).round() as u32).max(1), h),
            _ => start.dimensions(),
        }
    };
    let start = image::imageops::resize(&start, w, h, FilterType::Lanczos3);
    let mask = p.mask.as_ref().map(|m| mask_of(s, m, (w, h))).transpose()?;
    let (pw, ph) = paint_size(w, h);
    let a = save(&image::imageops::resize(&start, pw, ph, FilterType::Lanczos3), "start")?;
    let b = match &mask {
        Some(m) => {
            let at = a.with_extension("mask.png");
            image::imageops::resize(m, pw, ph, FilterType::Triangle).save(&at).map_err(|e| Error::other(format!("{}: {e}", at.display())))?;
            Some(at)
        }
        None => None,
    };
    let seed = p.seed.unwrap_or(7);
    free_card(s);
    let made = engine::pictures(&Words { prompt: p.prompt.trim(), width: pw, height: ph, seed, from: Some((&a, strength)), mask: b.as_deref(), count: tries }, &std::env::temp_dir().join("genga"), &mut |f, w| s.progress(0.02 + 0.96 * f, w).is_ok());
    for f in std::iter::once(&a).chain(&b) {
        _ = std::fs::remove_file(f);
    }
    let (files, cost) = made?;
    // outside the mask every pixel stays what it was
    let soft = mask.map(|m| image::imageops::fast_blur(&m, 2.0));
    let small = |i: &RgbaImage| { let k = 480.0 / i.width().max(i.height()) as f32; image::imageops::resize(i, (i.width() as f32 * k) as u32 + 1, (i.height() as f32 * k) as u32 + 1, FilterType::Triangle) };
    let mut tiles = vec![];
    if p.compare {
        tiles.push(("start".to_string(), small(&start)));
    }
    let to = p.path.map(|f| s.doc.resolve_path(&f));
    let mut out = vec![];
    for (i, f) in files.iter().enumerate() {
        let mut img = picture::read(f)?;
        _ = std::fs::remove_file(f);
        if img.dimensions() != (w, h) {
            img = image::imageops::resize(&img, w, h, FilterType::Lanczos3);
        }
        if let Some(m) = &soft {
            for ((x, y, q), o) in img.enumerate_pixels_mut().zip(start.pixels()) {
                let k = m.get_pixel(x, y)[0] as f32 / 255.0;
                q.0 = std::array::from_fn(|c| (o[c] as f32 + (q[c] as f32 - o[c] as f32) * k).round() as u8);
            }
        }
        let name = to.as_ref().map(|t| if tries > 1 { t.with_file_name(format!("{}-{}.png", t.file_stem().unwrap_or_default().to_string_lossy(), seed + i as u64)) } else { t.clone() });
        out.push(store(&img, name.map(|n| n.to_string_lossy().into_owned()).as_deref(), &format!("painted-{}", seed + i as u64))?);
        tiles.push((format!("seed {}", seed + i as u64), small(&img)));
    }
    let look = if tiles.len() == 1 { tiles.remove(0).1 } else { sheet(&tiles, 2) };
    Ok(json!({ "pictures": out, "picture": store(&look, None, "painted-small")?, "size": [w, h], "seconds": cost.seconds.round(), "graphics_memory_mb": cost.memory }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected painted pictures by number like {\"1\": \"place1.png\"}, or a folder with one for every picture")]
pub(super) enum Place {
    Some(std::collections::BTreeMap<String, String>),
    Folder(String),
}
/// Draw a movement, as an animator draws the in-betweens. Two ways:
///
/// 1. `guide`: a shot of this scene becomes drawn film. The scene says how everybody moves, the model only
///    draws them: film.guides (width 1664, fps 24) makes the folder, gen.repaint paints a few of its key
///    pictures, then `{"guide": "guides/run", "keys": {"1": "runs.png", "17": "brakes.png"}, "prompt": "..."}`
///    draws all between them, makes their lines crisp and puts the figures on the painted place, which never
///    flickers. 4 to 11 minutes for 6 to 8 drawings, half a second of film. Finished parts are kept: after a stop
///    the same call goes on where it was, after changing one key only what hangs on it is drawn again, and
///    `redo` draws single bad drawings again. For running, turning, sitting down, handing something over.
/// 2. `from` alone, or `from` and `to`: up to 2 seconds out of one or two painted pictures, 2 to 5 minutes.
///    For somebody who stays where they are: a blink, a look, words, wind in the hair. Give only `from` and
///    say in order what happens; two pictures that are nearly the same freeze and then fade.
///
/// Always say what the camera does: "The camera does not move." Leaves, birds or smoke in the pictures stand
/// still in the air: leave them out and add them as particles.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Move {
    /// who is seen, with hair and clothes, then what happens in order: "a teenage girl with long black hair in a white sailor uniform runs, brakes with one foot in front, then bends over with her hands on her knees."
    pub prompt: String,
    /// folder that film.guides made of a shot, with "width": 1664 and "fps": 24
    pub guide: Option<String>,
    /// with guide: the painted key pictures, by number or name: {"1": "runs.png", "25": "brakes.png", "49": "bent.png"}. Best are keys at most 8 drawings apart (16 pictures at 24 a second), where the pose changes most: a run with a key at both ends keeps the figure the same. Between keys further apart each part goes on from the last drawing of the one before
    #[serde(default)]
    pub keys: std::collections::BTreeMap<String, String>,
    /// with guide: the painted place, without the figures and their shadows. When the camera only turns: one or a few pictures of the folder "place" painted over, {"1": "place1.png", "49": "place49.png"}; they are carried along with the camera, so nothing flickers. When it travels: a folder with one for every picture (0001.png ...). Default: the render in the guide
    pub place: Option<Place>,
    /// with guide: how many pictures one drawing is shown. Default: about 12 drawings a second as in drawn films, so 2 at 24 pictures a second; the place moves in every picture. Keys may lie anywhere
    pub hold: Option<f32>,
    /// with guide: how often the model sees each drawing: 4 (default) keeps every one sharp, 40 to 100 seconds of work each; 1 is four times as quick, for slow movement
    pub repeat: Option<usize>,
    /// with guide: draw at most so many new parts of 6 to 8 drawings now (4 to 11 minutes each) and give the clip up to there; the same call goes on with the next ones. Default: all
    pub parts: Option<usize>,
    /// with guide: draw these drawings again, between their finished neighbours: [15, 17]. Each other seed is another try: {"15": 9, "17": 9} (a list takes the seed after `seed`). Leave everything else in the call as it was, and keep the ones you like in it
    pub redo: Option<Redo>,
    /// with guide: show the paintings themselves. Default: false. They give the look, but a painting is never quite like the drawings beside it and would flash up, so when all is drawn the model draws the keys too, between their finished neighbours
    pub keep_keys: Option<bool>,
    /// with guide: draw every finished drawing once more with thin clean lines, a few seconds each. Default: true
    pub crisp: Option<bool>,
    /// with guide: only this part of it, from picture `first` to `last`
    pub first: Option<usize>,
    pub last: Option<usize>,
    /// without guide: the picture it starts with
    pub from: Option<String>,
    /// the picture it ends with
    pub to: Option<String>,
    /// without guide: at most 2.0 (default)
    pub seconds: Option<f32>,
    pub seed: Option<u64>,
    /// .mp4, .mov, .webm, .gif, or pictures "run_####.png". Default: an .mp4 in the temporary folder
    pub path: Option<String>,
    /// without guide: leave out the drawings at the start that stand still
    #[serde(default)]
    pub trim_start: bool,
    /// pixels. With guide 1664 (default). Without, the model draws about 832 x 464, larger ones are enlarged and made crisper
    pub width: Option<u32>,
}
/// Drawings that are drawn again.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum Redo {
    /// numbers of the drawings
    Drawings(Vec<usize>),
    /// number and seed
    Seeds(std::collections::BTreeMap<String, u64>),
}
/// Where the film goes.
pub(super) fn output(s: &mut Session, path: Option<&str>, pictures: usize) -> Result<(PathBuf, film::Target)> {
    let path = match path {
        Some(f) => s.doc.resolve_path(f),
        None => store(&RgbaImage::new(1, 1), None, "motion").map(|f| { _ = std::fs::remove_file(&f); f.with_extension("mp4") })?,
    };
    let target = film::target(&path, pictures)?;
    if matches!(target, film::Target::Sound) {
        return Err(Error::invalid("a movement has no sound; use .mp4, .mov, .webm, .gif or pictures \"run_####.png\""));
    }
    // not after minutes of drawing
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
    }
    Ok((path, target))
}
/// Write `n` pictures as a clip or one by one; then the answer has their names. Nothing stays when it is
/// cancelled.
#[allow(clippy::too_many_arguments)]
pub(super) fn film_out(s: &mut Session, target: film::Target, path: &Path, (w, h): (u32, u32), fps: f32, n: usize, from: f32, picture: &mut dyn FnMut(usize) -> Result<RgbImage>) -> Result<Vec<PathBuf>> {
    let mut names = vec![];
    let at = |i: usize| from + (0.995 - from) * i as f32 / n as f32;
    match target {
        film::Target::Pictures(pattern) => {
            for i in 0..n {
                let f = pattern.file(i as i32 + 1);
                names.push(f.clone());
                if let Err(e) = s.progress(at(i), "Writing the drawings").and_then(|_| picture(i)).and_then(|d| d.save(&f).map_err(|e| Error::other(format!("{}: {e}", f.display())))) {
                    names.iter().for_each(|f| _ = std::fs::remove_file(f));
                    return Err(e);
                }
            }
        }
        _ => {
            let mut out = VideoWriter::create(path, &VideoOptions { width: w, height: h, fps, quality: 14 }, None)?;
            for i in 0..n {
                s.progress(at(i), "Writing the clip")?;
                out.write(&image::DynamicImage::ImageRgb8(picture(i)?).to_rgba8())?;
            }
            out.finish()?;
        }
    }
    Ok(names)
}
/// A key picture in the size of the drawings: filled, with a little cut off where the shape differs.
fn key(i: &RgbaImage, (w, h): (u32, u32)) -> RgbImage {
    image::DynamicImage::ImageRgba8(i.clone()).resize_to_fill(w, h, FilterType::Lanczos3).to_rgb8()
}
pub(super) fn motion(s: &mut Session, p: Move) -> Result<Value> {
    check_words(&p.prompt, "a girl in a sailor uniform runs along a platform, brakes and bends over with her hands on her knees. The camera follows her")?;
    super::guided::check(&p)?;
    if p.width.is_some_and(|w| !(64..=4096).contains(&w)) {
        return Err(Error::invalid(format!("\"width\" is {}; use 64 to 4096 pixels", p.width.unwrap())));
    }
    if let Some(g) = p.guide.clone() {
        return super::guided::draw(s, p, &g);
    }
    let mut n = engine::drawings(p.seconds.unwrap_or(2.0))?;
    let (path, target) = output(s, p.path.as_deref(), n)?;
    engine::ready(Pack::Motion)?;
    let a = load(s, p.from.as_deref().unwrap_or_default())?;
    let size = engine::motion_size(a.width(), a.height());
    if a.pixels().step_by(11).any(|q| q[3] < 200) {
        s.note("\"from\" is partly transparent; what lies behind it is drawn as it is stored, usually black. Paint a background first");
    }
    let b = p.to.as_ref().map(|t| load(s, t)).transpose()?;
    if let Some(b) = &b {
        let (x, y) = (a.width() as f32 / a.height() as f32, b.width() as f32 / b.height() as f32);
        if (x / y - 1.0).abs() > 0.03 {
            return Err(Error::invalid(format!("\"from\" is {} x {} and \"to\" is {} x {}; both need the same shape", a.width(), a.height(), b.width(), b.height())));
        }
    }
    let (first, last) = (key(&a, size), b.as_ref().map(|b| key(b, size)));
    if let Some(l) = &last {
        let d = motion::difference(&first, l);
        if d < 4.0 {
            s.note("the two pictures are nearly the same: such a movement usually freezes and then fades from one to the other. Give only \"from\" and say in order what happens (\"He blinks slowly, swallows, then raises his eyes\")");
        } else if d > 60.0 {
            s.note("the two pictures have hardly anything in common; a third one between them, and two calls, give a cleaner movement");
        }
    }
    let files = [Some(&first), last.as_ref()].map(|i| i.map(|i| save(&image::DynamicImage::ImageRgb8(i.clone()).to_rgba8(), "key")));
    let [fa, fb] = files;
    let (fa, fb) = (fa.unwrap()?, fb.transpose()?);
    free_card(s);
    let o = engine::Motion { prompt: p.prompt.trim(), from: &fa, to: fb.as_deref(), drawings: n, size, seed: p.seed.unwrap_or(7) };
    let made = engine::motion(
        &o,
        &mut |f, w| s.progress(0.95 * f, w).is_ok(),
        |files, cost| Ok((files.par_iter().map(|f| picture::read(f).map(|i| image::DynamicImage::ImageRgba8(i).to_rgb8())).collect::<Result<Vec<_>>>()?, cost)),
    );
    for f in std::iter::once(&fa).chain(&fb) {
        _ = std::fs::remove_file(f);
    }
    let (mut all, cost) = made?;
    motion::even_colors(&mut all, Tone::of(&first), last.as_ref().map(Tone::of));
    let facts = motion::facts(&all);
    let still = facts.still_start;
    let advice = if last.is_some() { "Give only \"from\", or a \"to\" that differs more in one thing" } else { "Say in order what happens, one verb after the other, or try another \"seed\"" };
    if still + 2 >= n {
        s.note(format!("nothing moves in this clip. {advice}"));
    } else if still * 10 >= n * 6 {
        s.note(format!("the first {still} of {n} drawings stand still, then everything changes in the last {}: look for a fade instead of a movement. {advice}", n - still));
    } else if still > 3 && !p.trim_start {
        s.note(format!("the first {still} drawings hardly move; \"trim_start\": true leaves them out, or cut the strip"));
    }
    let mut from = 0;
    if p.trim_start && still > 1 && n - still >= 4 {
        // one drawing of the pose stays
        from = still - 1;
        all.drain(..from);
        n = all.len();
    }
    // the sheet to judge by
    let tile = |i: &RgbImage| { let k = 320.0 / i.width().max(i.height()) as f32; let i = image::imageops::resize(i, (i.width() as f32 * k) as u32, (i.height() as f32 * k) as u32, FilterType::Triangle); image::DynamicImage::ImageRgb8(i).to_rgba8() };
    let tiles: Vec<(String, RgbaImage)> = all.iter().enumerate().filter(|(i, _)| i % 2 == 0 || *i + 1 == n).map(|(i, d)| (format!("{}", from + i + 1), tile(d))).collect();
    let look = store(&sheet(&tiles, if size.0 > size.1 { 5 } else { 9 }), None, "motion-sheet")?;
    // the clip
    let (w, h) = p.width.map_or(size, |w| (w, ((w as f32 * size.1 as f32 / size.0 as f32 / 2.0).round() as u32 * 2).max(2)));
    let fps = engine::DRAWINGS_PER_SECOND as f32;
    let big = |d: &RgbImage| if (w, h) == size { d.clone() } else if w > size.0 { motion::enlarge(d, w, h) } else { image::imageops::resize(d, w, h, FilterType::Lanczos3) };
    let names = film_out(s, target, &path, (w, h), fps, n, 0.95, &mut |i| Ok(big(&all[i])))?;
    let round = |v: f32| (v * 10.0).round() / 10.0;
    let mut r = json!({
        "clip": path, "picture": look, "drawings": n, "fps": fps, "length": super::super::num(n as f32 / fps), "size": [w, h],
        "still_start": still, "jump": round(facts.jump), "change": round(facts.change),
        "seconds": cost.seconds.round(), "graphics_memory_mb": cost.memory,
    });
    if names.is_empty() {
        r["next"] = json!(format!("look at every drawing on the sheet; then strip.add {{\"type\": \"movie\", \"path\": \"{}\"}}", path.display()));
    }
    Ok(r)
}
