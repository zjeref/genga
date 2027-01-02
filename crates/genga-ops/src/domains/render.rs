//! Pictures: `render.image`, `render.settings`, `render.devices`. Films are `film.render`.

use crate::*;
use genga_core::*;
use genga_render::{Frame, View, post};
use schemars::JsonSchema;
use serde::Deserialize;
use std::{collections::BTreeMap, path::{Path, PathBuf}, time::Instant};

const ENGINES: [&str; 4] = ["PATH", "FAST", "TOON", "SOLID"];
const PASSES: [&str; 5] = ["combined", "depth", "normal", "albedo", "objects"];

/// Render one picture to a file. Everything given here counts for this picture only; the scene's own
/// settings (`render.settings`) stay as they are.
///
/// Returns the path, size, time and what did the work. With `pass: "objects"` also a list of the
/// visible objects with their colour and place in the picture, with `pass: "depth"` the range in metres.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Image {
    /// file to write: .png, .jpg or .exr (32-bit float, all passes in one file); `####` becomes the
    /// frame number. Default: a new file in the temporary folder
    path: Option<String>,
    /// camera object; default: the scene's active camera
    camera: Option<String>,
    /// default: the current frame
    frame: Option<f32>,
    /// PATH = best quality, FAST = nearly the same in a moment, TOON = anime with ink lines, SOLID = clay
    #[schemars(with = "Option<String>", extend("enum" = ENGINES))]
    engine: Option<Engine>,
    /// per pixel; more = less noise
    samples: Option<u32>,
    /// pixels; with only one of width and height, the other one follows
    width: Option<u32>,
    height: Option<u32>,
    /// the background becomes transparent
    transparent: Option<bool>,
    /// remove the remaining noise
    denoise: Option<bool>,
    /// true makes PATH 10 to 20 times faster and a little softer, see render.settings. Default: as the scene says
    upscale: Option<bool>,
    /// "combined" is the finished picture. The others show one buffer: depth (near = bright), normal
    /// (world XYZ as RGB), albedo (colours without light), objects (one colour each)
    #[schemars(extend("enum" = PASSES))]
    pass: Option<String>,
}
fn image(s: &mut Session, p: Image) -> Result<Value> {
    let start = Instant::now();
    let pass = p.pass.as_deref().unwrap_or("combined");
    if !PASSES.contains(&pass) {
        return Err(Error::not_found("pass", pass, PASSES));
    }
    let frame = p.frame.unwrap_or(s.doc.scene.frame_current);
    if !frame.is_finite() {
        return Err(Error::invalid("frame must be a number"));
    }
    let path = target(p.path.as_deref(), frame)?;
    let kind = Kind::of(&path)?;

    // a copy of the document with the wishes for this picture
    let mut doc = s.doc.clone();
    if let Some(c) = p.camera {
        if !matches!(doc.object(&c)?.data, ObjectData::Camera(_)) {
            let cameras: Vec<&String> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Camera(_))).map(|(n, _)| n).collect();
            return Err(Error::invalid(format!("\"{c}\" is not a camera; cameras in this document: {cameras:?}")));
        }
        std::sync::Arc::make_mut(&mut doc.scene).camera = Some(c);
    }
    let r = &mut std::sync::Arc::make_mut(&mut doc.scene).render;
    let (w, h) = r.size();
    let ratio = w as f32 / h as f32;
    let other = |n: f32| n.round().clamp(1.0, 65536.0) as u32;
    let (w, h) = match (p.width, p.height) {
        (None, None) => (w, h),
        (Some(w), None) => (w, other(w as f32 / ratio)),
        (None, Some(h)) => (other(h as f32 * ratio), h),
        (Some(w), Some(h)) => (w, h),
    };
    (r.resolution_x, r.resolution_y, r.resolution_percentage) = (w, h, 100);
    let was = r.engine;
    let now = p.engine.unwrap_or(was);
    r.engine = now;
    r.samples = p.samples.unwrap_or(r.samples);
    r.film_transparent = p.transparent.unwrap_or(r.film_transparent);
    r.use_denoising = p.denoise.unwrap_or(r.use_denoising);
    r.upscale = p.upscale.map_or(r.upscale, |u| if u { Upscale::On } else { Upscale::Off });
    if p.samples == Some(0) {
        return Err(Error::invalid("samples must be at least 1"));
    }
    if pass != "combined" {
        // buffers of the first hit need no light
        (r.samples, r.use_denoising, r.use_motion_blur) = (r.samples.min(16), false, false);
    }
    let set = r.clone();
    let look = &mut std::sync::Arc::make_mut(&mut doc.scene).view;
    look.view_transform = view_after(was, now, look.view_transform);

    // ---- trace
    let scene = s.picture_render(&doc, frame, frame);
    let view = View { width: w, height: h, ..View::of(&scene)? };
    s.renderer()?;
    let mut renderer = s.take_renderer().unwrap();
    let blur = set.use_motion_blur && set.engine != Engine::Solid && set.motion_blur_steps > 1 && set.motion_blur_shutter > 0.0;
    let traced = if blur {
        // two callbacks need the session, never at the same time
        let s = std::cell::RefCell::new(&mut *s);
        let mut at = |t: f32| Ok(s.borrow_mut().picture_render(&doc, frame, frame + (t - 0.5) * set.motion_blur_shutter));
        renderer.render_motion(w, h, &set, &mut at, &mut |done| s.borrow_mut().progress(done, "rendering").is_ok())
    } else {
        renderer.sync(&scene).and_then(|_| renderer.render(&view, &set, &mut |done| s.progress(done, "rendering").is_ok()))
    };
    let notes = renderer.warnings();
    s.give_renderer(renderer);
    let f = traced?;
    notes.into_iter().for_each(|n| s.note(n));

    // ---- write
    let stats = f.stats.clone();
    let mut reply = json!({
        "path": path.display().to_string(), "width": w, "height": h, "frame": frame, "engine": set.engine,
        "samples": round(stats.samples), "device": stats.device, "denoiser": stats.denoiser, "rays": stats.rays,
        "ms": { "scene": round(stats.sync_ms), "trace": round(stats.trace_ms), "denoise": round(stats.denoise_ms) },
    });
    // figures can show an earlier drawing
    let shown = genga_eval::drawing(&doc.scene, frame);
    if shown != frame && doc.objects.values().any(|o| matches!(o.data, ObjectData::Armature(_))) { reply["figures_from_frame"] = json!(round(shown)) }
    match pass {
        "depth" => reply["range"] = json!(post::depth_range(&f).map(|r| r.map(round))),
        "objects" => reply["objects"] = visible(&f, &scene)?,
        _ => {}
    }
    if kind == Kind::Exr {
        write_exr(&path, &f, pass, &super::comp::cryptomatte(&f, &scene, &doc))?;
    } else {
        let img = if pass == "combined" { post::finish(f, &doc.scene, frame) } else { post::pass(&f, pass)? };
        let done = if kind == Kind::Jpeg {
            let file = std::fs::File::create(&path).map_err(|e| Error::io(&path, e))?;
            image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 93).encode_image(&on_black(&img))
        } else {
            img.save(&path)
        };
        done.map_err(|e| Error::io(&path, e))?;
    }
    reply["ms"]["total"] = json!(round(start.elapsed().as_secs_f32() * 1e3));
    Ok(reply)
}
fn round(x: f32) -> f32 {
    (x * 100.0).round() / 100.0
}

#[derive(PartialEq)]
enum Kind {
    Png,
    Jpeg,
    Exr,
}
impl Kind {
    fn of(path: &Path) -> Result<Kind> {
        match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("png") => Ok(Kind::Png),
            Some("jpg" | "jpeg") => Ok(Kind::Jpeg),
            Some("exr") => Ok(Kind::Exr),
            Some(e @ ("mp4" | "mov" | "mkv" | "webm" | "gif")) => Err(Error::invalid(format!("render.image makes one picture; for .{e} use film.render"))),
            _ => Err(Error::invalid(format!("cannot tell the picture format of \"{}\"; use .png, .jpg or .exr", path.display()))),
        }
    }
}
/// The file to write, its folder made. Without a wish: `<temp>/genga/render_<n>.png`, a new name each time.
fn target(path: Option<&str>, frame: f32) -> Result<PathBuf> {
    let made = |p: &Path| std::fs::create_dir_all(p).map_err(|e| Error::io(p, e));
    let Some(p) = path.filter(|p| !p.trim().is_empty()) else {
        let dir = std::env::temp_dir().join("genga");
        made(&dir)?;
        let number = |e: std::fs::DirEntry| e.file_name().to_str()?.strip_prefix("render_")?.split('.').next()?.parse::<u32>().ok();
        let mut n = std::fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))?.flatten().filter_map(number).max().unwrap_or(0) + 1;
        loop {
            let p = dir.join(format!("render_{n}.png"));
            // creating it reserves the name: other sessions may be rendering too
            match std::fs::File::create_new(&p) {
                Ok(_) => return Ok(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => return Err(Error::io(&p, e)),
            }
        }
    };
    let mut text = p.to_string();
    if let Some(a) = text.find('#') {
        let n = text[a..].chars().take_while(|c| *c == '#').count();
        text.replace_range(a..a + n, &format!("{:0n$}", frame.round() as i64));
    }
    let mut p = PathBuf::from(text);
    if p.is_dir() {
        return Err(Error::invalid(format!("\"{}\" is a folder; give a file name like \"{}\"", p.display(), p.join("picture.png").display())));
    }
    if p.extension().is_none() {
        p.set_extension("png");
    }
    if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        made(d)?;
    }
    Ok(p)
}
fn on_black(p: &image::RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(p.width(), p.height(), |x, y| {
        let c = p.get_pixel(x, y).0;
        image::Rgb([0, 1, 2].map(|k| (c[k] as u32 * c[3] as u32 / 255) as u8))
    })
}

/// Every object in view: its colour in the "objects" picture, how much it covers, and where.
fn visible(f: &Frame, scene: &EvalScene) -> Result<Value> {
    struct Seen {
        count: u64,
        min: [u32; 2],
        max: [u32; 2],
        /// a pixel that shows nothing else
        pure: Option<[u32; 2]>,
    }
    let k = f.aux_scale.max(1);
    let picture = post::pass(f, "objects")?;
    let mut all: BTreeMap<&str, Seen> = BTreeMap::new();
    for y in 0..f.height {
        for x in 0..f.width {
            let at = |i: u32| f.instance_id[((y * k + i / k) * f.width * k + x * k + i % k) as usize];
            let id = at(0);
            let Some(i) = scene.instances.get(id.wrapping_sub(1) as usize) else { continue };
            let s = all.entry(&i.object).or_insert(Seen { count: 0, min: [x, y], max: [x, y], pure: None });
            s.count += 1;
            (s.min, s.max) = ([s.min[0].min(x), s.min[1].min(y)], [s.max[0].max(x), s.max[1].max(y)]);
            if s.pure.is_none() && (1..k * k).all(|i| at(i) == id) {
                s.pure = Some([x, y]);
            }
        }
    }
    let mut list: Vec<_> = all.into_iter().collect();
    list.sort_by_key(|(_, s)| std::cmp::Reverse(s.count));
    let pixels = (f.width as f32 * f.height as f32).max(1.0);
    let line = |(name, s): (&str, Seen)| {
        let c = s.pure.map(|p| picture.get_pixel(p[0], p[1]).0);
        json!({ "object": name, "color": c.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])), "percent": round(s.count as f32 / pixels * 100.0), "box": [s.min[0], s.min[1], s.max[0] + 1, s.max[1] + 1] })
    };
    Ok(list.into_iter().take(200).map(line).collect())
}

/// Linear light as 32-bit floats: R G B A, and for "combined" also Z, normal.XYZ, albedo.RGB and
/// Cryptomatte layers for objects and whole things.
fn write_exr(path: &Path, f: &Frame, pass: &str, matte: &super::comp::Matte) -> Result<()> {
    use exr::prelude::{AnyChannel, AnyChannels, FlatSamples, Image, SmallVec, WritableImage};
    let (w, h, k) = (f.width as usize, f.height as usize, f.aux_scale.max(1) as usize);
    // of the finer samples of a pixel, the nearest one
    let near: Vec<usize> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (0..k * k).map(|j| (y * k + j / k) * w * k + x * k + j % k).min_by(|a, b| f.depth[*a].total_cmp(&f.depth[*b])).unwrap()
        })
        .collect();
    let mut channels = SmallVec::new();
    let mut add = |name: &str, v: Vec<f32>| channels.push(AnyChannel::new(name, FlatSamples::F32(v)));
    let three = |add: &mut dyn FnMut(&str, Vec<f32>), names: [&str; 3], get: &dyn Fn(usize) -> [f32; 3]| (0..3).for_each(|c| add(names[c], (0..w * h).map(|i| get(i)[c]).collect()));
    const RGB: [&str; 3] = ["R", "G", "B"];
    match pass {
        "depth" => add("Z", near.iter().map(|i| f.depth[*i]).collect()),
        "normal" => three(&mut add, RGB, &|i| f.normal[near[i]]),
        "albedo" => three(&mut add, RGB, &|i| f.albedo[i]),
        "objects" => add("objects.id", near.iter().map(|i| f.instance_id[*i] as f32).collect()),
        _ => {
            (0..4).for_each(|c| add(["R", "G", "B", "A"][c], f.color.iter().map(|p| p[c]).collect()));
            add("Z", near.iter().map(|i| f.depth[*i]).collect());
            three(&mut add, ["normal.X", "normal.Y", "normal.Z"], &|i| f.normal[near[i]]);
            three(&mut add, ["albedo.R", "albedo.G", "albedo.B"], &|i| f.albedo[i]);
            matte.channels.iter().for_each(|(n, v)| add(n, v.clone()));
        }
    }
    let mut image = Image::from_channels((w, h), AnyChannels::sort(channels));
    if pass == "combined" {
        for (k, v) in &matte.notes {
            // names outside of Latin-1 have no place in the file
            if let (Some(k), Some(v)) = (exr::meta::attribute::Text::new_or_none(k), exr::meta::attribute::Text::new_or_none(v)) { image.layer_data.attributes.other.insert(k, exr::meta::attribute::AttributeValue::Text(v)); }
        }
    }
    image.write().to_file(path).map_err(|e| Error::io(path, e))
}

/// Change how this scene is rendered, for pictures and films. Without parameters: show the settings.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// PATH = best quality, FAST = few samples and bounces with denoising, TOON = anime with ink lines,
    /// SOLID = clay for a quick look
    #[schemars(with = "Option<String>", extend("enum" = ENGINES))]
    engine: Option<Engine>,
    /// how light becomes picture colours: AgX like film, Standard exactly as given. Changing the engine to
    /// TOON takes Standard and changing it back takes AgX, unless you say otherwise
    #[schemars(with = "Option<String>")]
    view_transform: Option<ViewTransform>,
    /// AUTO takes the best there is
    #[schemars(with = "Option<String>", extend("enum" = ["AUTO", "OPTIX", "CUDA", "CPU"]))]
    device: Option<Device>,
    /// pixels
    width: Option<u32>,
    height: Option<u32>,
    /// of the resolution, 1..=1000; 50 = half width and height
    percentage: Option<u32>,
    /// per pixel, for final pictures
    samples: Option<u32>,
    /// per pixel, in the window
    preview_samples: Option<u32>,
    /// stop early where the picture is clean
    adaptive: Option<bool>,
    /// smaller = cleaner and slower; 0.01 is fine for films
    noise_threshold: Option<f32>,
    denoise: Option<bool>,
    #[schemars(with = "Option<String>", extend("enum" = ["AUTO", "OPTIX", "BUILTIN"]))]
    denoiser: Option<Denoiser>,
    /// ON makes PATH 10 to 20 times faster (FAST: about twice): a quarter of the pixels is traced, in PATH with
    /// an eighth of the `samples`, and the
    /// AI denoiser draws the full size; very fine patterns get a little softer. OFF traces every pixel. AUTO:
    /// films yes, single pictures no. Needs an NVIDIA RTX card, elsewhere nothing changes
    #[schemars(with = "Option<String>", extend("enum" = ["AUTO", "ON", "OFF"]))]
    upscale: Option<Upscale>,
    /// how often light may bounce in all
    max_bounces: Option<u32>,
    diffuse_bounces: Option<u32>,
    glossy_bounces: Option<u32>,
    transmission_bounces: Option<u32>,
    /// surfaces with alpha one behind the other
    transparent_bounces: Option<u32>,
    volume_bounces: Option<u32>,
    /// limits bright dots, 0 = off
    clamp_direct: Option<f32>,
    clamp_indirect: Option<f32>,
    /// softens mirrored light that causes bright dots, 0..2
    blur_glossy: Option<f32>,
    /// light spots behind glass and mirrors
    caustics: Option<bool>,
    seed: Option<u32>,
    /// other noise in every frame
    animated_seed: Option<bool>,
    /// softness of edges, pixels
    filter_width: Option<f32>,
    /// the background becomes transparent
    transparent: Option<bool>,
    motion_blur: Option<bool>,
    /// part of a frame the shutter is open; 0.5 is usual in films
    shutter: Option<f32>,
    /// moments rendered while it is open
    motion_blur_steps: Option<u32>,
    /// where films and pictures go
    path: Option<String>,
    /// of videos: 0 (best) .. 51
    video_quality: Option<u32>,
}
/// Flat anime colours must arrive as they were chosen, light of real scenes needs the film curve.
pub(super) fn view_after(was: Engine, now: Engine, view: ViewTransform) -> ViewTransform {
    match (was == Engine::Toon, now == Engine::Toon, view) {
        (false, true, ViewTransform::AgX) => ViewTransform::Standard,
        (true, false, ViewTransform::Standard) => ViewTransform::AgX,
        _ => view,
    }
}
fn settings(s: &mut Session, p: Settings) -> Result<Value> {
    let mut new = s.doc.scene.render.clone();
    let r = &mut new;
    fn number<T: PartialOrd + Copy + std::fmt::Debug>(name: &str, to: &mut T, v: Option<T>, low: T, high: T) -> Result<()> {
        match v {
            Some(v) if !(v >= low && v <= high) => Err(Error::invalid(format!("{name} must be {low:?} to {high:?}, not {v:?}"))),
            Some(v) => {
                *to = v;
                Ok(())
            }
            None => Ok(()),
        }
    }
    fn set<T>(to: &mut T, v: Option<T>) {
        if let Some(v) = v {
            *to = v;
        }
    }
    let was = r.engine;
    set(&mut r.engine, p.engine);
    let mut view = view_after(was, r.engine, s.doc.scene.view.view_transform);
    set(&mut view, p.view_transform);
    set(&mut r.device, p.device);
    number("width", &mut r.resolution_x, p.width, 1, 32768)?;
    number("height", &mut r.resolution_y, p.height, 1, 32768)?;
    number("percentage", &mut r.resolution_percentage, p.percentage, 1, 1000)?;
    number("samples", &mut r.samples, p.samples, 1, 65536)?;
    number("preview_samples", &mut r.preview_samples, p.preview_samples, 1, 65536)?;
    set(&mut r.use_adaptive_sampling, p.adaptive);
    number("noise_threshold", &mut r.adaptive_threshold, p.noise_threshold, 0.0001, 1.0)?;
    set(&mut r.use_denoising, p.denoise);
    set(&mut r.denoiser, p.denoiser);
    set(&mut r.upscale, p.upscale);
    number("max_bounces", &mut r.max_bounces, p.max_bounces, 0, 1024)?;
    number("diffuse_bounces", &mut r.diffuse_bounces, p.diffuse_bounces, 0, 1024)?;
    number("glossy_bounces", &mut r.glossy_bounces, p.glossy_bounces, 0, 1024)?;
    number("transmission_bounces", &mut r.transmission_bounces, p.transmission_bounces, 0, 1024)?;
    number("transparent_bounces", &mut r.transparent_max_bounces, p.transparent_bounces, 0, 1024)?;
    number("volume_bounces", &mut r.volume_bounces, p.volume_bounces, 0, 1024)?;
    number("clamp_direct", &mut r.sample_clamp_direct, p.clamp_direct, 0.0, 1e9)?;
    number("clamp_indirect", &mut r.sample_clamp_indirect, p.clamp_indirect, 0.0, 1e9)?;
    number("blur_glossy", &mut r.blur_glossy, p.blur_glossy, 0.0, 2.0)?;
    set(&mut r.use_caustics, p.caustics);
    set(&mut r.seed, p.seed);
    set(&mut r.use_animated_seed, p.animated_seed);
    number("filter_width", &mut r.filter_width, p.filter_width, 0.01, 10.0)?;
    set(&mut r.film_transparent, p.transparent);
    set(&mut r.use_motion_blur, p.motion_blur);
    number("shutter", &mut r.motion_blur_shutter, p.shutter, 0.0, 2.0)?;
    number("motion_blur_steps", &mut r.motion_blur_steps, p.motion_blur_steps, 1, 256)?;
    set(&mut r.filepath, p.path);
    number("video_quality", &mut r.video_quality, p.video_quality, 0, 51)?;
    if *r != s.doc.scene.render {
        std::sync::Arc::make_mut(&mut s.doc.scene).render = r.clone();
    }
    if view != s.doc.scene.view.view_transform {
        std::sync::Arc::make_mut(&mut s.doc.scene).view.view_transform = view;
    }
    let (w, h) = r.size();
    Ok(json!({
        "engine": r.engine, "view_transform": view, "device": r.device, "width": r.resolution_x, "height": r.resolution_y, "percentage": r.resolution_percentage, "pixels": [w, h],
        "samples": r.samples, "preview_samples": r.preview_samples, "adaptive": r.use_adaptive_sampling, "noise_threshold": r.adaptive_threshold, "denoise": r.use_denoising, "denoiser": r.denoiser, "upscale": r.upscale,
        "max_bounces": r.max_bounces, "diffuse_bounces": r.diffuse_bounces, "glossy_bounces": r.glossy_bounces, "transmission_bounces": r.transmission_bounces,
        "transparent_bounces": r.transparent_max_bounces, "volume_bounces": r.volume_bounces, "clamp_direct": r.sample_clamp_direct, "clamp_indirect": r.sample_clamp_indirect,
        "blur_glossy": r.blur_glossy, "caustics": r.use_caustics, "seed": r.seed, "animated_seed": r.use_animated_seed, "filter_width": r.filter_width, "transparent": r.film_transparent,
        "motion_blur": r.use_motion_blur, "shutter": r.motion_blur_shutter, "motion_blur_steps": r.motion_blur_steps, "path": r.filepath, "video_quality": r.video_quality,
    }))
}

/// What can render on this machine, best first, and what is missing for the rest.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Devices {}
fn devices(s: &mut Session, _: Devices) -> Result<Value> {
    let list = genga_render::devices();
    let auto = list.iter().find(|d| d.available).map(|d| d.device);
    let set = s.doc.scene.render.device;
    let lines: Vec<Value> = list
        .iter()
        .map(|d| {
            let mut v = json!({ "device": d.device, "name": d.name, "available": d.available });
            if let Some(why) = &d.reason {
                v["missing"] = json!(why);
            }
            if d.memory > 0 {
                v["memory_gb"] = json!(round(d.memory as f32 / (1u64 << 30) as f32));
            }
            v
        })
        .collect();
    Ok(json!({ "devices": lines, "setting": set, "used": if set == Device::Auto { json!(auto) } else { json!(set) } }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("render.image", image).read_only();
    r.op("render.settings", settings);
    r.op("render.devices", devices).read_only();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start-up scene, small and on the processor.
    fn session() -> Session {
        let mut s = Session::new();
        s.call("render.settings", json!({ "device": "CPU", "width": 96, "height": 54, "samples": 4, "denoise": false })).unwrap();
        s
    }
    fn file(name: &str) -> String {
        std::env::temp_dir().join(format!("genga_render_op_{}_{name}", std::process::id())).display().to_string()
    }

    #[test]
    fn a_picture_with_overrides_leaves_the_document_alone() {
        let mut s = session();
        let before = s.doc.scene.clone();
        let (undo, _) = (s.history().0.len(), 0);
        let path = file("a_####.png");
        let r = s.call("render.image", json!({ "path": path, "width": 64, "samples": 2, "engine": "FAST", "frame": 7, "transparent": true })).unwrap().result;
        assert_eq!((&r["width"], &r["height"]), (&json!(64), &json!(36)), "the other side follows: {r}");
        let p = path.replace("####", "0007");
        assert_eq!(r["path"], json!(p));
        let img = image::open(&p).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (64, 36));
        assert_eq!(img.get_pixel(1, 1).0[3], 0, "no background");
        assert_eq!(img.get_pixel(32, 18).0[3], 255, "the cube is solid");
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc.scene) && s.history().0.len() == undo);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn unnamed_pictures_get_new_names() {
        let mut s = session();
        let a = s.call("render.image", json!({ "engine": "SOLID" })).unwrap().result["path"].as_str().unwrap().to_string();
        let b = s.call("render.image", json!({ "engine": "SOLID" })).unwrap().result["path"].as_str().unwrap().to_string();
        assert!(a != b && a.ends_with(".png") && Path::new(&a).parent().unwrap().ends_with("genga"), "{a} {b}");
        for p in [a, b] {
            assert!(image::open(&p).unwrap().width() == 96);
            std::fs::remove_file(p).unwrap();
        }
    }
    #[test]
    fn passes_tell_what_is_where() {
        let mut s = session();
        let p = file("o.png");
        let r = s.call("render.image", json!({ "path": p, "pass": "objects" })).unwrap().result;
        let o = &r["objects"][0];
        assert_eq!(o["object"], json!("Cube"), "{r}");
        let b: Vec<f32> = o["box"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let img = image::open(&p).unwrap().to_rgba8();
        let c = img.get_pixel(((b[0] + b[2]) / 2.0) as u32, ((b[1] + b[3]) / 2.0) as u32).0;
        assert_eq!(o["color"], json!(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])));
        assert_eq!(img.get_pixel(0, 0).0, [0, 0, 0, 255]);

        let r = s.call("render.image", json!({ "path": p, "pass": "depth" })).unwrap().result;
        let eye = s.matrix_world("Camera").unwrap().translation.length();
        let near = r["range"][0].as_f64().unwrap() as f32;
        assert!(near < eye && near > eye - 2.0, "{r}");
        for pass in ["normal", "albedo"] {
            s.call("render.image", json!({ "path": p, "pass": pass })).unwrap();
        }
        std::fs::remove_file(p).unwrap();
        let e = s.call("render.image", json!({ "pass": "deep" })).unwrap_err().to_string();
        assert!(e.contains("depth"), "{e}");
    }
    #[test]
    fn exr_keeps_light_as_it_is() {
        let mut s = session();
        let (p, q) = (file("x.exr"), file("x.jpg"));
        s.call("render.image", json!({ "path": p, "samples": 1 })).unwrap();
        let img = image::open(&p).unwrap().to_rgba32f();
        assert_eq!(img.dimensions(), (96, 54));
        assert!(img.get_pixel(48, 27).0[0] > 0.0);
        use exr::prelude::*;
        let all = read_first_flat_layer_from_file(&p).unwrap();
        let names: Vec<String> = all.layer_data.channel_data.list.iter().map(|c| c.name.to_string()).collect();
        assert!(["R", "Z", "normal.X", "albedo.G"].iter().all(|n| names.iter().any(|m| m == n)), "{names:?}");
        s.call("render.image", json!({ "path": q, "samples": 1 })).unwrap();
        assert_eq!(image::open(&q).unwrap().width(), 96);
        [p, q].iter().for_each(|f| std::fs::remove_file(f).unwrap());
    }
    #[test]
    fn mistakes_are_explained() {
        let mut s = session();
        let mut fails = |p: Value, words: &str| {
            let e = s.call("render.image", p).unwrap_err().to_string();
            assert!(e.contains(words), "{e}");
        };
        fails(json!({ "path": "/tmp/film.mp4" }), "film.render");
        fails(json!({ "path": "/tmp/x.psd" }), ".png, .jpg or .exr");
        fails(json!({ "camera": "Cube" }), "cameras in this document: [\"Camera\"]");
        fails(json!({ "engine": "EVE" }), "PATH");
        fails(json!({ "width": 0 }), "0x");
        let e = s.call("render.settings", json!({ "samples": 0 })).unwrap_err().to_string();
        assert!(e.contains("samples must be 1 to"), "{e}");
    }
    #[test]
    fn settings_change_and_report() {
        let mut s = session();
        let r = s.call("render.settings", json!({ "percentage": 50, "engine": "TOON", "motion_blur": true })).unwrap().result;
        assert_eq!((&r["pixels"], &r["engine"]), (&json!([48, 27]), &json!("TOON")));
        assert!(s.doc.scene.render.use_motion_blur);
        assert_eq!(s.call("render.settings", json!({})).unwrap().result, r);
        s.undo();
        assert_eq!(s.doc.scene.render.engine, Engine::Path);
    }
    #[test]
    fn anime_colours_arrive_as_chosen() {
        let mut s = session();
        let mut after = |p: Value| {
            s.call("render.settings", p).unwrap();
            s.doc.scene.view.view_transform
        };
        assert_eq!(after(json!({ "engine": "TOON" })), ViewTransform::Standard);
        assert_eq!(after(json!({ "engine": "PATH" })), ViewTransform::AgX);
        assert_eq!(after(json!({ "engine": "TOON", "view_transform": "AgX" })), ViewTransform::AgX);
        assert_eq!(after(json!({ "samples": 8 })), ViewTransform::AgX);
    }
    #[test]
    fn devices_say_what_is_missing() {
        let r = Session::new().call("render.devices", json!({})).unwrap().result;
        let list = r["devices"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert!(list.iter().all(|d| d["available"] == json!(true) || !d["missing"].as_str().unwrap().is_empty()), "{r}");
        assert_eq!(list[2]["available"], json!(true), "the processor can always render");
    }
}
