//! Pictures for the editors, made on background threads: the images of a document as textures, and
//! small rendered balls that show a material or a preset.

use crate::*;
use egui::{ColorImage, Context, Id, TextureHandle, TextureOptions};
use image::{RgbaImage, imageops::FilterType};
use genga_core::*;
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
};

/// Longest side of a texture made from an image; bigger ones are reduced for display.
pub const MAX_SIDE: u32 = 4096;

#[derive(Clone)]
pub enum Loaded {
    Loading,
    Failed(String),
    Ready { texture: TextureHandle, size: [u32; 2] },
}
struct Slot {
    source: Arc<Image>,
    state: Loaded,
}
#[derive(Default)]
struct Store {
    images: HashMap<String, Slot>,
    balls: HashMap<String, Ball>,
    /// why the last ball could not be made
    trouble: Option<String>,
}
struct Ball {
    /// what it was rendered from; another pointer = out of date
    of: Vec<usize>,
    texture: Option<TextureHandle>,
}
type Shared = Arc<Mutex<Store>>;
fn store(ctx: &Context) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with::<Shared>(Id::unique("pictures"), Default::default).clone())
}
fn to_egui(p: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([p.width() as usize, p.height() as usize], p.as_raw())
}

/// An image datablock as a texture. Starts loading at the first call and wakes the window when done.
pub fn image(ctx: &Context, doc: &Doc, name: &str) -> Loaded {
    let Some(src) = doc.images.get(name) else { return Loaded::Failed(format!("there is no image \"{name}\"")) };
    let shared = store(ctx);
    let mut s = shared.lock().unwrap();
    if let Some(slot) = s.images.get(name).filter(|k| Arc::ptr_eq(&k.source, src)) {
        return slot.state.clone();
    }
    // keep showing the old picture until the new one is there
    let old = s.images.get(name).map(|k| k.state.clone()).filter(|k| matches!(k, Loaded::Ready { .. })).unwrap_or(Loaded::Loading);
    s.images.insert(name.into(), Slot { source: src.clone(), state: old.clone() });
    let (src, dir, name, ctx, shared2) = (src.clone(), doc.base_dir(), name.to_string(), ctx.clone(), shared.clone());
    rayon::spawn(move || {
        let r = pixels(&src, &dir);
        let state = match r {
            Ok(p) => {
                let size = [p.width(), p.height()];
                let side = size[0].max(size[1]);
                let small = if side > MAX_SIDE { image::imageops::resize(&p, (size[0] * MAX_SIDE / side).max(1), (size[1] * MAX_SIDE / side).max(1), FilterType::Triangle) } else { p };
                Loaded::Ready { texture: ctx.load_texture(format!("image {name}"), to_egui(&small), TextureOptions::LINEAR_REPEAT), size }
            }
            Err(e) => Loaded::Failed(e.to_string()),
        };
        if let Some(k) = shared2.lock().unwrap().images.get_mut(&name).filter(|k| Arc::ptr_eq(&k.source, &src)) {
            k.state = state;
        }
        ctx.request_repaint();
    });
    old
}
/// The pixels of an image, ready for the screen (sRGB, 8 bit, row 0 on top).
pub fn pixels(i: &Image, base_dir: &std::path::Path) -> Result<RgbaImage> {
    let decode = |b: &[u8]| image::load_from_memory(b).map_err(|e| Error::other(format!("cannot read this picture: {e}")));
    let p = if !i.packed.is_empty() {
        decode(&i.packed)?
    } else if !i.filepath.is_empty() {
        let at = base_dir.join(&i.filepath);
        decode(&std::fs::read(&at).map_err(|e| Error::io(&at, e))?)?
    } else {
        let g = i.generated.clone().unwrap_or(GeneratedImage { width: 256, height: 256, color: [0.0, 0.0, 0.0, 1.0], uv_grid: false });
        return Ok(generated(&g));
    };
    let float = matches!(p, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
    if !float {
        return Ok(p.into_rgba8());
    }
    let p = p.into_rgba32f();
    let mut out = RgbaImage::new(p.width(), p.height());
    for (o, c) in out.pixels_mut().zip(p.pixels()) {
        let [r, g, b] = color::linear_to_srgb8([c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]);
        o.0 = [r, g, b, (c[3].clamp(0.0, 1.0) * 255.0) as u8];
    }
    Ok(out)
}
/// One colour, or a grid whose cells all look different.
pub fn generated(g: &GeneratedImage) -> RgbaImage {
    let (w, h) = (g.width.clamp(1, 16384), g.height.clamp(1, 16384));
    let [r, gr, b] = color::linear_to_srgb8([g.color[0], g.color[1], g.color[2]].map(|c| c.clamp(0.0, 1.0)));
    let plain = [r, gr, b, (g.color[3].clamp(0.0, 1.0) * 255.0) as u8];
    if !g.uv_grid {
        return RgbaImage::from_pixel(w, h, image::Rgba(plain));
    }
    RgbaImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32 * 8.0, y as f32 / h as f32 * 8.0);
        let (i, j) = (u as u32, v as u32);
        let line = u.fract() < 0.02 || v.fract() < 0.02;
        let light = if (i + j) % 2 == 0 { 0.62 } else { 0.36 };
        let c = color::hsv_to_rgb([(i as f32 + j as f32 * 0.37) / 8.0 % 1.0, 0.45, if line { 0.9 } else { light }]);
        image::Rgba([(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, 255])
    })
}

// ---------------------------------------------------------------- balls

struct Job {
    key: String,
    doc: Doc,
}
/// The newest wish per ball.
type Jobs = Arc<(Mutex<Vec<Job>>, Condvar)>;
const BALL: u32 = 160;

/// A ball with this material. `None` until the first picture is there; then the last one while a
/// newer is on its way.
pub fn material(ctx: &Context, doc: &Doc, name: &str) -> Option<TextureHandle> {
    let m = doc.materials.get(name)?;
    let of = vec![Arc::as_ptr(m) as usize, groups_id(doc)];
    ball(ctx, format!("material {name}"), of, || {
        let mut d = stage(doc);
        d.materials.insert("ball".into(), m.clone());
        d
    })
}
/// A mirror ball and a grey one in this world.
pub fn world(ctx: &Context, doc: &Doc, name: &str) -> Option<TextureHandle> {
    let w = doc.worlds.get(name)?;
    ball(ctx, format!("world {name}"), vec![Arc::as_ptr(w) as usize, groups_id(doc)], || {
        let mut d = stage(doc);
        d.worlds.insert("World".into(), w.clone());
        d.materials.insert("ball".into(), Material::simple([0.8; 3], 1.0, 0.05).into());
        for n in ["Key", "Fill", "Floor"] {
            let _ = d.remove(Kind::Object, n);
        }
        d
    })
}
/// A material preset with its default colour.
pub fn preset(ctx: &Context, name: &str) -> Option<TextureHandle> {
    ball(ctx, format!("preset {name}"), vec![0], || {
        let mut s = genga_ops::Session::with(stage(&Doc::empty()));
        s.doc.materials.shift_remove("ball");
        let _ = s.call("material.add", json!({ "preset": name, "name": "ball" }));
        s.doc
    })
}
fn groups_id(d: &Doc) -> usize {
    d.node_groups.values().map(|g| Arc::as_ptr(g) as usize).fold(0, |a, b| a.rotate_left(5) ^ b)
}
fn ball(ctx: &Context, key: String, of: Vec<usize>, doc: impl FnOnce() -> Doc) -> Option<TextureHandle> {
    let shared = store(ctx);
    let mut s = shared.lock().unwrap();
    let b = s.balls.entry(key.clone()).or_insert(Ball { of: vec![], texture: None });
    let now = b.texture.clone();
    if b.of == of {
        return now;
    }
    b.of = of;
    drop(s);
    let mut first = false;
    let jobs = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with::<Jobs>(Id::unique("balls"), || {
            first = true;
            Jobs::default()
        })
        .clone()
    });
    {
        let mut q = jobs.0.lock().unwrap();
        q.retain(|j| j.key != key);
        q.push(Job { key, doc: doc() });
    }
    if first {
        let ctx = ctx.clone();
        std::thread::Builder::new().name("material balls".into()).spawn(move || render_balls(&jobs, &shared, &ctx)).expect("start a thread");
    } else {
        jobs.1.notify_one();
    }
    now
}
/// Balls are traced on the processor: the graphics card holds the scene of the 3D view, and
/// changing scenes there would make the view start over.
fn render_balls(jobs: &(Mutex<Vec<Job>>, Condvar), shared: &Shared, ctx: &Context) {
    let mut renderer = None;
    loop {
        let job = {
            let mut q = jobs.0.lock().unwrap();
            while q.is_empty() {
                q = jobs.1.wait(q).unwrap();
            }
            // the newest wish first: that is what the user looks at
            q.pop().unwrap()
        };
        let r = match &mut renderer {
            Some(r) => r,
            None => match genga_render::Renderer::new(Device::Cpu) {
                Ok(r) => renderer.insert(r),
                Err(e) => {
                    shared.lock().unwrap().trouble = Some(e.to_string());
                    return;
                }
            },
        };
        let scene = genga_eval::Evaluator::new().eval(&job.doc, 1.0, genga_eval::Quality::Render);
        let newer = || jobs.0.lock().unwrap().iter().any(|j| j.key == job.key);
        let made = refine(r, &scene, newer, |p| {
            let t = ctx.load_texture(&job.key, to_egui(&p), TextureOptions::LINEAR);
            if let Some(b) = shared.lock().unwrap().balls.get_mut(&job.key) {
                b.texture = Some(t);
            }
            ctx.request_repaint();
        });
        shared.lock().unwrap().trouble = made.err().map(|e| e.to_string());
        ctx.request_repaint();
    }
}
/// Show the picture while it gets better; stop when a `newer` one is wanted.
fn refine(r: &mut genga_render::Renderer, scene: &genga_core::EvalScene, newer: impl Fn() -> bool, show: impl Fn(RgbaImage)) -> Result<()> {
    r.sync(scene)?;
    r.begin(&genga_render::View::of(scene)?, &scene.scene.render)?;
    let mut last: Option<std::time::Instant> = None;
    loop {
        let done = r.step(60.0)?;
        if done || last.is_none_or(|l| l.elapsed().as_millis() > 250) {
            show(r.develop(&scene.scene, scene.frame)?.0);
            last = Some(std::time::Instant::now());
        }
        if done || newer() {
            return Ok(());
        }
    }
}
/// Why there is no ball, when it could not be rendered.
pub fn trouble(ctx: &Context) -> Option<String> {
    store(ctx).lock().unwrap().trouble.clone()
}
/// A ball on a dark floor with two soft lights, and the images and groups of `doc`.
fn stage(doc: &Doc) -> Doc {
    let mut d = Doc::empty();
    (d.images, d.node_groups, d.path) = (doc.images.clone(), doc.node_groups.clone(), doc.path.clone());
    let mesh = |p: Primitive, smooth: bool| {
        let mut m = p.build();
        m.set_smooth(smooth);
        m
    };
    let mut ball = mesh(Primitive::UvSphere { radius: 1.0, segments: 64, rings: 32 }, true);
    ball.materials = vec![Some("ball".into())];
    let mut floor = mesh(Primitive::Plane { size: 40.0 }, false);
    floor.materials = vec![Some("floor".into())];
    d.add_mesh("Ball", ball);
    d.add_mesh("Floor", floor);
    d.materials.insert("floor".into(), Material::simple([0.09; 3], 0.0, 0.6).into());
    d.add_object("Ball", Object { data: ObjectData::Mesh("Ball".into()), ..Default::default() });
    d.add_object("Floor", Object { data: ObjectData::Mesh("Floor".into()), location: vec3(0.0, 0.0, -1.0), ..Default::default() });
    for (name, at, energy, size) in [("Key", vec3(-3.0, -3.5, 4.5), 420.0, 2.5), ("Fill", vec3(4.5, -2.0, 1.5), 110.0, 3.0)] {
        let mut l = Light::new(LightKind::Area);
        (l.energy, l.size) = (energy, size);
        d.add_light(name, l);
        let q = Quat::from_rotation_arc(Vec3::NEG_Z, (-at).normalize());
        d.add_object(name, Object { data: ObjectData::Light(name.into()), location: at, rotation_mode: RotationMode::Quaternion, rotation_quaternion: q, ..Default::default() });
    }
    d.add_camera("Camera", Camera { lens: 85.0, ..Default::default() });
    let eye = vec3(0.0, -7.4, 1.3);
    let tilt = std::f32::consts::FRAC_PI_2 - (eye.z / eye.y.abs()).atan();
    d.add_object("Camera", Object { data: ObjectData::Camera("Camera".into()), location: eye, rotation_euler: vec3(tilt, 0.0, 0.0), ..Default::default() });
    let w = d.add_world("World", World { node_tree: NodeTree::world_color([0.22, 0.23, 0.25], 1.0), ..Default::default() });
    let s = d.scene_mut();
    (s.camera, s.world) = (Some("Camera".into()), Some(w));
    s.view.view_transform = ViewTransform::Standard;
    let r = &mut s.render;
    (r.resolution_x, r.resolution_y, r.samples, r.engine, r.use_denoising, r.max_bounces) = (BALL, BALL, 48, Engine::Path, true, 8);
    d
}
