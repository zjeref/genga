//! `genga_look`: pictures to judge by eye.

use crate::{canvas, gpu, raster::{self, Seen, Shot}, tools::Answer};
use image::RgbImage;
use genga_core::*;
use genga_ops::{Names, Session};
use genga_render::View;
use serde::Deserialize;
use std::{collections::HashSet, sync::Arc, time::{Duration, Instant}};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub view: Option<Value>,
    pub objects: Option<Names>,
    pub hide: Option<Names>,
    #[serde(default)]
    pub alone: bool,
    pub frame: Option<f32>,
    pub frames: Option<Value>,
    pub size: Option<Value>,
    pub engine: Option<String>,
    pub labels: Option<bool>,
    #[serde(default)]
    pub wire: bool,
    pub grid: Option<bool>,
}

/// Where to look from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Camera,
    /// towards the camera; `true` = orthographic, along an axis
    Direction(Vec3, bool),
}
const NAMED: [(&str, Vec3, bool); 10] = [
    ("front", Vec3::NEG_Y, true),
    ("back", Vec3::Y, true),
    ("left", Vec3::NEG_X, true),
    ("right", Vec3::X, true),
    ("top", Vec3::Z, true),
    ("bottom", Vec3::NEG_Z, true),
    ("three_quarter", vec3(0.75, -1.0, 0.6), false),
    ("three_quarter_left", vec3(-0.75, -1.0, 0.6), false),
    ("three_quarter_back", vec3(0.75, 1.0, 0.6), false),
    ("above", vec3(0.25, -0.6, 1.6), false),
];
fn axes(name: &str) -> &'static str {
    match name {
        "front" => "front (x →, z ↑)",
        "back" => "back (x ←, z ↑)",
        "left" => "left (y ←, z ↑)",
        "right" => "right (y →, z ↑)",
        "top" => "top (x →, y ↑)",
        "bottom" => "bottom (x →, y ↓)",
        _ => "",
    }
}
const VIEWS: &str = "\"camera\", \"sheet\", \"turntable\", \"front\", \"back\", \"left\", \"right\", \"top\", \"bottom\", \"three_quarter\", \"three_quarter_left\", \"three_quarter_back\", \"above\" or [x, y, z]";

/// Who is hidden, who is shown.
#[derive(Clone)]
struct Cast {
    hide: HashSet<String>,
    only: Option<HashSet<String>>,
}
impl Cast {
    fn shows(&self, i: &EvalInstance) -> bool {
        !self.hide.contains(&*i.object) && self.only.as_ref().is_none_or(|o| o.contains(&*i.object))
    }
}

pub fn look(s: &mut Session, p: &Look) -> Result<Answer> {
    let start = Instant::now();
    let now = s.doc.scene.frame_current;
    let kept = s.doc.scene.clone();
    let r = inner(s, p, now);
    // looking changes nothing
    s.doc.scene = kept;
    let (mut text, image) = r?;
    text.push_str(&format!(" [{} ms]", start.elapsed().as_millis()));
    Ok(Answer { text, images: vec![canvas::encode(&image)] })
}

fn inner(s: &mut Session, p: &Look, now: f32) -> Result<(String, RgbImage)> {
    let names = |s: &mut Session, n: &Option<Names>| -> Result<Option<HashSet<String>>> {
        let Some(n) = n else { return Ok(None) };
        Ok(Some(s.targets(Some(n))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect()))
    };
    let focus = names(s, &p.objects)?;
    let hide = names(s, &p.hide)?.unwrap_or_default();
    if p.alone && focus.is_none() {
        return Err(Error::invalid("\"alone\" shows only the given objects; pass \"objects\""));
    }
    let cast = Cast { hide, only: focus.clone().filter(|_| p.alone) };
    if let Some(f) = p.frame {
        s.doc.scene_mut().frame_current = f;
    }
    let frame = p.frame.unwrap_or(now);
    let word = p.view.as_ref().map(|v| v.as_str().unwrap_or("").to_lowercase().replace([' ', '-'], "_"));
    let has_camera = s.eval().camera.is_some();
    let from = match (&p.view, word.as_deref()) {
        (None, _) if focus.is_some() || !has_camera => From::Direction(NAMED[6].1, false),
        (None, _) | (_, Some("camera")) => From::Camera,
        (_, Some("sheet" | "four" | "quad" | "all" | "turntable")) => From::Direction(NAMED[6].1, false),
        (_, Some("iso" | "perspective" | "persp")) => From::Direction(NAMED[6].1, false),
        (Some(v), Some("")) => {
            let d: Vec3 = serde_json::from_value(v.clone()).map_err(|_| Error::invalid(format!("view is {VIEWS}, not {v}")))?;
            From::Direction(d.try_normalize().ok_or_else(|| Error::invalid("the direction must not be zero"))?, false)
        }
        (_, Some(w)) => match NAMED.iter().find(|n| n.0 == w) {
            Some(n) => From::Direction(n.1, n.2),
            None => match s.doc.objects.get(p.view.as_ref().and_then(|v| v.as_str()).unwrap_or("")).map(|o| &o.data) {
                // the name of a camera
                Some(ObjectData::Camera(_)) => {
                    s.doc.scene_mut().camera = p.view.as_ref().and_then(|v| v.as_str()).map(String::from);
                    s.doc.scene_mut().markers.clear();
                    From::Camera
                }
                _ => return Err(Error::invalid(format!("unknown view \"{w}\"; use {VIEWS}, or the name of a camera"))),
            },
        },
        (Some(_), None) => unreachable!("word is there when view is"),
    };
    if from == From::Camera && !has_camera && s.eval().camera.is_none() {
        return Err(Error::invalid("the scene has no camera: camera.frame makes one, or look with \"view\": \"three_quarter\""));
    }
    let long = match &p.size {
        None => 1024.0,
        Some(Value::String(w)) if w == "small" => 640.0,
        Some(Value::String(w)) if w == "medium" => 1024.0,
        Some(Value::String(w)) if w == "large" => 1456.0,
        Some(v) => v.as_f64().filter(|v| (64.0..=2048.0).contains(v)).ok_or_else(|| Error::invalid(format!("size is \"small\" (640), \"medium\" (1024), \"large\" (1456) or the longer side in pixels, 64 to 2048, not {v}")))? as f32,
    };
    let engine = p.engine.as_deref().map(str::to_lowercase);
    let real = match engine.as_deref() {
        None => match from {
            From::Camera => true,
            From::Direction(_, ortho) => !ortho && focus.is_some() && !p.wire && !matches!(word.as_deref(), Some("sheet" | "turntable")),
        },
        Some("render" | "real" | "fast" | "path" | "toon" | "cycles" | "eevee" | "anime") => true,
        Some("solid" | "clay" | "workbench") => false,
        Some(e) => return Err(Error::not_found("engine", e, ["render", "solid"])),
    } && !p.wire;
    let mut job = Job { cast, real, labels: p.labels, wire: p.wire, grid: p.grid, notes: vec![], device: String::new() };

    if let Some(v) = &p.frames {
        return strip(s, &mut job, v, from, &focus, long);
    }
    match word.as_deref() {
        Some("sheet" | "four" | "quad" | "all") => {
            let (w, h) = even(long * 0.62, long * 0.47);
            let mut cells = vec![];
            let mut seen = IndexMap::new();
            for (name, d, ortho) in [NAMED[6], NAMED[0], NAMED[3], NAMED[4]] {
                let mut shot = job.take(s, From::Direction(d, ortho), &focus, w, h)?;
                shot.decorate(s, &job, job.labels.unwrap_or(true), true);
                seen.extend(shot.seen);
                cells.push((if ortho { format!("{}, grid {}", axes(name), meters(shot.step)) } else { "three_quarter".into() }, shot.image));
            }
            let mut text = format!("Sheet of four views at frame {frame}.");
            job.finish(&mut text);
            Ok((text, canvas::sheet(&cells, 2)))
        }
        Some("turntable") => {
            let (w, h) = even(long * 0.36, long * 0.36);
            let mut cells = vec![];
            for k in 0..8 {
                let a = (k as f32 * 45.0 - 90.0).to_radians();
                let mut shot = job.take(s, From::Direction(vec3(a.cos(), a.sin(), 0.4).normalize(), false), &focus, w, h)?;
                shot.decorate(s, &job, job.labels.unwrap_or(false), false);
                cells.push((["front", "front right", "right", "back right", "back", "back left", "left", "front left"][k].to_string(), shot.image));
            }
            let mut text = format!("Turntable: eight views around the objects at frame {frame}.");
            job.finish(&mut text);
            Ok((text, canvas::sheet(&cells, 4)))
        }
        _ => {
            let (w, h) = match from {
                From::Camera => {
                    let (w, h) = s.doc.scene.render.size();
                    let k = long / w.max(h) as f32;
                    even(w as f32 * k, h as f32 * k)
                }
                _ => even(long, long * 0.7),
            };
            let mut shot = job.take(s, from, &focus, w, h)?;
            let ortho = matches!(from, From::Direction(_, true));
            shot.decorate(s, &job, job.labels.unwrap_or(false), ortho);
            let mut text = match from {
                From::Camera => {
                    let e = s.eval();
                    let c = e.camera.as_ref().unwrap();
                    let lens = if c.camera.kind == CameraKind::Ortho { format!("orthographic, {} wide", meters(c.camera.ortho_scale)) } else { format!("{} mm", c.camera.lens.round()) };
                    format!("What the camera \"{}\" sees ({lens}) at frame {frame}, {w}x{h}.", c.object)
                }
                From::Direction(_, true) => format!("View {}, orthographic, grid {}, frame {frame}.", axes(word.as_deref().unwrap_or("")), meters(shot.step)),
                From::Direction(..) => format!("View from {} at frame {frame}.", word.as_deref().filter(|w| !w.is_empty()).unwrap_or(if p.view.is_some() { "that direction" } else { "three_quarter" })),
            };
            text.push_str(&report(s, &shot, &job, from == From::Camera, &focus));
            job.finish(&mut text);
            Ok((text, shot.image))
        }
    }
}
fn even(w: f32, h: f32) -> (u32, u32) {
    (w.round().max(16.0) as u32, h.round().max(16.0) as u32)
}
fn meters(m: f32) -> String {
    if m < 0.01 { format!("{} mm", (m * 1e4).round() / 10.0) } else if m < 1.0 { format!("{} cm", (m * 1e3).round() / 10.0) } else { format!("{} m", (m * 100.0).round() / 100.0) }
}

/// Several moments next to each other.
fn strip(s: &mut Session, job: &mut Job, v: &Value, from: From, focus: &Option<HashSet<String>>, long: f32) -> Result<(String, RgbImage)> {
    let (a, b) = (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32);
    let bad = || Error::invalid(format!("frames is how many to show (2 to 16, spread over {a}-{b}), or a list like [1, 12, 24], not {v}"));
    let spread = |n: usize| (0..n).map(|k| (a + (b - a) * k as f32 / (n - 1).max(1) as f32).round()).collect::<Vec<f32>>();
    let mut frames: Vec<f32> = match v {
        Value::Bool(true) => spread(6),
        Value::Number(n) => spread(n.as_u64().filter(|n| (1..=16).contains(n)).ok_or_else(bad)? as usize),
        Value::Array(l) => l.iter().map(|f| f.as_f64().map(|f| f as f32)).collect::<Option<_>>().ok_or_else(bad)?,
        _ => return Err(bad()),
    };
    frames.dedup();
    if frames.is_empty() || frames.len() > 16 {
        return Err(bad());
    }
    let columns = match frames.len() { n @ 1..=4 => if n == 4 { 2 } else { n }, 5..=9 => 3, _ => 4 };
    let (rw, rh) = if from == From::Camera { s.doc.scene.render.size() } else { (4, 3) };
    let rows = frames.len().div_ceil(columns) as f32;
    // the sheet stays within the same number of pixels as one picture
    let (cw, ratio) = ((long * 1.35 / columns as f32), rh as f32 / rw as f32);
    let k = (1.15e6 / (cw * cw * ratio * columns as f32 * rows)).sqrt().min(1.0);
    let (w, h) = even(cw * k, cw * k * ratio);
    // all views of a strip stand still: they frame everything that happens
    let mut area = Aabb::EMPTY;
    if from != From::Camera {
        for f in &frames {
            s.doc.scene_mut().frame_current = *f;
            area = area.union(&job.area(s, focus)?);
        }
    }
    let mut cells = vec![];
    let mut moved = vec![];
    let mut before: Option<Arc<EvalScene>> = None;
    for f in &frames {
        s.doc.scene_mut().frame_current = *f;
        let mut shot = job.take_at(s, from, w, h, area)?;
        shot.decorate(s, job, job.labels.unwrap_or(false), false);
        cells.push((format!("frame {f}  {:.1} s", s.doc.scene.seconds(*f)), shot.image));
        let e = s.eval();
        if let Some(b) = &before {
            for (n, o) in &e.objects {
                let still = b.objects.get(n).is_some_and(|q| q.matrix_world.abs_diff_eq(o.matrix_world, 1e-4) && match (&q.render_mesh, &o.render_mesh) { (Some(a), Some(b)) => Arc::ptr_eq(a, b), (None, None) => true, _ => false } && q.bones.iter().zip(o.bones.iter()).all(|(a, b)| a.abs_diff_eq(*b, 1e-4)));
                if !still && !moved.contains(n) {
                    moved.push(n.clone());
                }
            }
        }
        before = Some(e);
    }
    let mut text = format!("{} frames from {}.", cells.len(), if from == From::Camera { "the camera".into() } else { format!("a fixed view, {} wide", meters(area.size().max_element())) });
    if frames.len() > 1 {
        text.push_str(&match moved.len() {
            0 => " Nothing moves between them.".to_string(),
            1..=12 => format!(" Moving: {}.", moved.join(", ")),
            n => format!(" Moving: {} and {} more.", moved[..10].join(", "), n - 10),
        });
    }
    job.finish(&mut text);
    Ok((text, canvas::sheet(&cells, columns)))
}

struct Job {
    cast: Cast,
    real: bool,
    labels: Option<bool>,
    wire: bool,
    grid: Option<bool>,
    notes: Vec<String>,
    device: String,
}
struct Picture {
    image: RgbImage,
    seen: IndexMap<String, Seen>,
    scene: Arc<EvalScene>,
    camera: EvalCamera,
    /// grid lines every so many metres
    step: f32,
}
impl Job {
    fn finish(&mut self, text: &mut String) {
        if !self.device.is_empty() {
            text.push_str(&format!(" {}.", self.device));
        }
        self.notes.dedup();
        for n in self.notes.drain(..) {
            text.push_str(&format!(" {n}."));
        }
    }
    /// What a view that chooses its own place should show.
    fn area(&self, s: &mut Session, focus: &Option<HashSet<String>>) -> Result<Aabb> {
        let e = s.eval();
        let of = |f: &dyn Fn(&EvalInstance) -> bool| e.instances.iter().filter(|i| self.cast.shows(i) && f(i) && !i.mesh.bounds.is_empty()).fold(Aabb::EMPTY, |b, i| b.union(&i.mesh.bounds.transformed(&i.transform)));
        let b = match focus {
            Some(f) => {
                let b = of(&|i| f.contains(&*i.object));
                // lights, cameras, empties, bones have no geometry
                f.iter().filter_map(|n| e.objects.get(n)).filter(|o| o.render_mesh.is_none()).map(|o| Vec3::from(o.matrix_world.translation)).fold(b, |b, p| b.union(&Aabb::new(p - 0.1, p + 0.1)))
            }
            None => {
                let (_, names, _) = s.subject(None)?;
                let names: HashSet<String> = names.into_iter().collect();
                let b = of(&|i| names.contains(&*i.object));
                if b.is_empty() { of(&|_| true) } else { b }
            }
        };
        Ok(if b.is_empty() || !b.min.is_finite() || !b.max.is_finite() { Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0)) } else { b })
    }
    fn take(&mut self, s: &mut Session, from: From, focus: &Option<HashSet<String>>, w: u32, h: u32) -> Result<Picture> {
        let area = if from == From::Camera { Aabb::EMPTY } else { self.area(s, focus)? };
        self.take_at(s, from, w, h, area)
    }
    fn take_at(&mut self, s: &mut Session, from: From, w: u32, h: u32, area: Aabb) -> Result<Picture> {
        let scene = s.eval();
        let (camera, ortho) = match from {
            From::Camera => (scene.camera.clone().ok_or_else(|| Error::invalid(format!("there is no camera at frame {}", scene.frame)))?, false),
            From::Direction(d, ortho) => (stand(&area, d, ortho, w, h), ortho),
        };
        let cast = self.cast.clone();
        let step = raster::nice_step(camera.camera.half_extent(w, h).x * 2.0 / w as f32 * 45.0);
        let shot = Shot { scene: &scene, camera: camera.clone(), width: w, height: h, show: &|i| cast.shows(i), grid: self.grid.unwrap_or(from != From::Camera), wire: self.wire };
        if self.real {
            match gpu::lend(s, Duration::from_millis(1500)) {
                Ok(None) => {
                    let image = self.render(s, &scene, &camera, w, h)?;
                    // who is where, from a quarter of the pixels
                    let seen = raster::visible(&Shot { width: (w / 2).max(8), height: (h / 2).max(8), ..shot });
                    return Ok(Picture { image, seen, scene, camera, step });
                }
                Ok(Some(t)) => self.device = format!("Plain colours without the scene's light, because the graphics card is still being prepared (for {t:.0} s so far; minutes on its very first use on a computer, else seconds). Look again to see light and materials"),
                Err(e) => self.device = format!("Plain colours without the scene's light, because the renderer does not start: {e}"),
            }
        }
        if self.device.is_empty() {
            self.device = "Plain material colours and neutral light, not the scene's lighting".into();
        }
        let d = raster::draw(&shot);
        let mut image = d.image;
        if ortho && shot.grid {
            ruler(&mut image, &camera, step);
        }
        Ok(Picture { image, seen: d.seen, scene, camera, step })
    }
    fn render(&mut self, s: &mut Session, scene: &Arc<EvalScene>, camera: &EvalCamera, w: u32, h: u32) -> Result<RgbImage> {
        let mut e = (**scene).clone();
        e.instances.retain(|i| self.cast.shows(i));
        if &*camera.object == "view" && genga_ops::domains::unlit(&e) {
            // a sun over the left shoulder of whoever looks
            let from = camera.transform.transform_vector3(vec3(-0.5, 0.8, 1.0)).normalize_or(Vec3::Z);
            e.world = Some(Arc::new(World { node_tree: NodeTree::world_color([0.5; 3], 1.0), ..Default::default() }));
            e.lights.push(EvalLight { object: "neutral light".into(), light: Arc::new(Light { kind: LightKind::Sun, energy: 3.0, angle: 0.2, ..Default::default() }), transform: Affine3A::from_quat(look_rotation(-from)) });
            self.notes.push("The scene has no light, so this picture has a neutral one: light.rig makes your own".into());
        }
        let sc = Arc::make_mut(&mut e.scene);
        let slow = {
            let r = s.renderer()?;
            r.device() == Device::Cpu
        };
        let r = &mut sc.render;
        if r.engine == Engine::Path {
            r.engine = Engine::Fast;
        }
        // "fast" takes a fixed share of these
        r.samples = if slow { 32 } else { 512 };
        r.use_denoising = true;
        r.use_motion_blur = false;
        let (w2, h2) = if slow { (w / 2, h / 2) } else { (w, h) };
        let settings = r.clone();
        let started = Instant::now();
        let rr = s.renderer()?;
        rr.sync(&e)?;
        let f = rr.render(&View { camera: camera.clone(), width: w2, height: h2 }, &settings, &mut |_| started.elapsed().as_secs() < 20)?;
        self.device = format!("Quick render, {}", f.stats.device);
        for n in rr.warnings() {
            self.notes.push(n);
        }
        let img = canvas::flatten(&genga_render::post::finish(f, &e.scene, e.frame));
        Ok(if slow { image::imageops::resize(&img, w, h, image::imageops::FilterType::CatmullRom) } else { img })
    }
}

/// A camera that sees the whole box.
fn stand(b: &Aabb, d: Vec3, ortho: bool, w: u32, h: u32) -> EvalCamera {
    let d = d.normalize_or(Vec3::NEG_Y);
    let rot = if d.z.abs() > 0.999 { if d.z > 0.0 { Quat::IDENTITY } else { Quat::from_rotation_x(std::f32::consts::PI) } } else { look_rotation(-d) };
    let c = b.center();
    let pts: Vec<Vec3> = b.corners().iter().map(|p| rot.inverse() * (*p - c)).collect();
    let mut cam = Camera { kind: if ortho { CameraKind::Ortho } else { CameraKind::Persp }, lens: 45.0, ..Default::default() };
    let deep = pts.iter().map(|p| p.z.abs()).fold(0.0, f32::max);
    let reach;
    if ortho {
        cam.ortho_scale = 1.0;
        let e = cam.half_extent(w, h);
        cam.ortho_scale = pts.iter().map(|p| (p.x.abs() / e.x).max(p.y.abs() / e.y)).fold(1e-3, f32::max) * 1.16;
        reach = deep + cam.ortho_scale + 1.0;
    } else {
        let e = cam.half_extent(w, h) / 1.12;
        reach = pts.iter().map(|p| (p.x.abs() / e.x).max(p.y.abs() / e.y) + p.z).fold(1e-3, f32::max);
    }
    // far enough in front of the box, and everything behind it stays visible too
    let size = b.size().length().max(1e-3);
    cam.clip_start = if ortho { 0.0 } else { (reach - deep) * 0.2 }.max(reach * 1e-4);
    cam.clip_end = reach + size * 60.0;
    let t = Affine3A::from_rotation_translation(rot, c + rot * Vec3::Z * reach);
    EvalCamera { object: "view".into(), camera: Arc::new(cam), transform: t, prev_transform: t, focus_distance: reach }
}

/// Metres along the bottom and left edge.
fn ruler(img: &mut RgbImage, c: &EvalCamera, step: f32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let half = c.camera.half_extent(img.width(), img.height());
    let (_, r, t) = c.transform.to_scale_rotation_translation();
    let every = if step / (half.x * 2.0) * w < 60.0 { 2.0 } else { 1.0 };
    let show = |v: f32| {
        let v = (v / step).round() * step;
        if step >= 1.0 { format!("{v:.0}") } else if step >= 0.1 { format!("{v:.1}") } else { format!("{v:.2}") }
    };
    for (axis, len) in [(Vec3::X, w), (Vec3::Y, h)] {
        let a = r * axis;
        let mid = t.dot(a);
        let ext = if axis == Vec3::X { half.x } else { half.y };
        // a world axis pointing left or down reads backwards
        let sign = a.to_array().into_iter().max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap().signum();
        let s = step * every;
        for k in ((mid - ext) / s).ceil() as i32..=((mid + ext) / s).floor() as i32 {
            let v = k as f32 * s;
            let at = ((v - mid) / ext * 0.5 + 0.5) * len;
            let label = show(v * sign);
            if axis == Vec3::X {
                let x = at - canvas::text_width(&label, 11.0) * 0.5;
                if x > 30.0 && at < w - 14.0 {
                    canvas::text(img, x, h - 15.0, &label, 11.0, [175, 180, 190]);
                }
            } else if at > 20.0 && at < h - 30.0 {
                canvas::text(img, 4.0, h - at - 7.0, &label, 11.0, [175, 180, 190]);
            }
        }
    }
}

impl Picture {
    /// Names, and marks for things that have no surface: lights, cameras, empties, bones.
    fn decorate(&mut self, s: &Session, job: &Job, labels: bool, helpers: bool) {
        let (w, h) = (self.image.width() as f32, self.image.height() as f32);
        let vp = self.camera.projection(self.image.width(), self.image.height()) * self.camera.view();
        let to_px = |c: Vec4| vec2((c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h);
        let point = |p: Vec3| Some(vp * p.extend(1.0)).filter(|c| c.z >= 0.0).map(to_px);
        let segment = |a: Vec3, b: Vec3| raster::cut(vp * a.extend(1.0), vp * b.extend(1.0)).map(|(a, b)| (to_px(a), to_px(b)));
        let inside = |p: Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x < w && p.y < h;
        let mut names: Vec<(String, Vec2, f32)> = vec![];
        if helpers {
            for (n, o) in &s.doc.objects {
                let Some(e) = self.scene.objects.get(n).filter(|_| !job.cast.hide.contains(n) && job.cast.only.as_ref().is_none_or(|q| q.contains(n))) else { continue };
                let m = e.matrix_world;
                let at = Vec3::from(m.translation);
                let dir = m.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
                let color = match &o.data {
                    ObjectData::Light(l) => {
                        let kind = s.doc.light(l).map(|l| l.kind).unwrap_or_default();
                        if let Some((a, b)) = (kind != LightKind::Point).then(|| segment(at, at + dir * self.step * 1.5)).flatten() {
                            canvas::line(&mut self.image, a, b, 1.0, [255, 205, 70], 0.8);
                        }
                        [255, 205, 70]
                    }
                    ObjectData::Camera(c) => {
                        let (Ok(c), (_, r, _)) = (s.doc.camera(c), m.to_scale_rotation_translation()) else { continue };
                        let e = if c.kind == CameraKind::Ortho { Vec2::splat(0.3) } else { c.half_extent(s.doc.scene.render.resolution_x, s.doc.scene.render.resolution_y) };
                        let far = self.step * 1.6;
                        let q = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| at + r * (vec3(x * e.x, y * e.y, -1.0) * far));
                        for k in 0..4 {
                            for (a, b) in [(at, q[k]), (q[k], q[(k + 1) % 4])] {
                                if let Some((a, b)) = segment(a, b) {
                                    canvas::line(&mut self.image, a, b, 1.0, [120, 190, 255], 0.8);
                                }
                            }
                        }
                        [120, 190, 255]
                    }
                    ObjectData::Armature(a) => {
                        let Ok(a) = s.doc.armature(a) else { continue };
                        for (b, bone) in e.bones.iter().zip(a.bones.values()) {
                            let t = m * *b;
                            let (head, tail) = (t.transform_point3(Vec3::ZERO), t.transform_point3(Vec3::Y * bone.length()));
                            if let Some((a, b)) = segment(head, tail) {
                                canvas::line(&mut self.image, a, b, 2.0, [90, 230, 170], 0.9);
                                canvas::dot(&mut self.image, a, 2.5, [90, 230, 170]);
                            }
                        }
                        [90, 230, 170]
                    }
                    ObjectData::Empty if o.instance_collection.is_none() => [200, 200, 210],
                    _ => continue,
                };
                if let Some(p) = point(at).filter(|p| inside(*p)) {
                    canvas::dot(&mut self.image, p, 4.0, color);
                    names.push((n.clone(), p + vec2(0.0, 12.0), 0.0));
                }
            }
        }
        if !labels {
            return;
        }
        names.extend(self.seen.iter().map(|(n, s)| (n.clone(), s.center * vec2(w, h), s.area)));
        // big things last: a floor's name matters less than that of the cup on it
        names.sort_by(|a, b| a.2.total_cmp(&b.2));
        let size = (h * 0.026).clamp(10.0, 14.0);
        let mut taken: Vec<[i32; 4]> = vec![[0, 0, (w * 0.4) as i32, 24]];
        let mut left = 0;
        for (n, p, _) in names {
            let tw = canvas::text_width(&n, size) as i32 + 9;
            let th = (size * 1.22) as i32 + 3;
            let clear = |x: i32, y: i32| x >= 0 && y >= 0 && x + tw <= w as i32 && y + th <= h as i32 && !taken.iter().any(|t| x < t[0] + t[2] && t[0] < x + tw && y < t[1] + t[3] && t[1] < y + th);
            let spots = [(0, 0), (0, -th), (0, th), (0, -2 * th), (0, 2 * th), (-tw / 2, 0), (tw / 2, 0), (-tw / 2, -th), (tw / 2, th)];
            match spots.iter().map(|(dx, dy)| (p.x as i32 - tw / 2 + dx, p.y as i32 - th / 2 + dy)).find(|(x, y)| clear(*x, *y)) {
                Some((x, y)) => taken.push(canvas::tag(&mut self.image, x, y, &n, size)),
                None => left += 1,
            }
        }
        if left > 0 {
            canvas::tag(&mut self.image, 5, h as i32 - 38, &format!("{left} names left out"), size);
        }
    }
}
/// What the eye would miss: objects that do not show, a picture that is too dark.
fn report(s: &mut Session, pic: &Picture, job: &Job, camera: bool, focus: &Option<HashSet<String>>) -> String {
    let mut out = String::new();
    let (w, h) = (pic.image.width(), pic.image.height());
    let mut outside = vec![];
    let mut behind = vec![];
    let mut tiny = vec![];
    let mut cut = vec![];
    let mut boxes: IndexMap<&str, Aabb> = IndexMap::new();
    for i in pic.scene.instances.iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0 && job.cast.shows(i) && !i.mesh.bounds.is_empty()) {
        let b = boxes.entry(&*i.object).or_insert(Aabb::EMPTY);
        *b = b.union(&i.mesh.bounds.transformed(&i.transform));
    }
    for (n, b) in &boxes {
        if focus.as_ref().is_some_and(|f| !f.contains(*n)) {
            continue;
        }
        match pic.seen.get(*n) {
            Some(v) if v.area > 0.0001 => {
                // cut off, unless it is a wall or a ground that goes on beyond the picture anyway
                let c: Vec<Vec3> = b.corners().iter().map(|p| pic.camera.project(*p, w, h)).collect();
                let (lo, hi) = c.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(p.truncate()), b.max(p.truncate())));
                let size = hi - lo;
                if c.iter().all(|p| p.z > 0.0) && size.max_element() < 0.8 && (lo.min_element() < -0.03 || hi.max_element() > 1.03) {
                    cut.push(n.to_string());
                }
            }
            Some(_) => tiny.push(n.to_string()),
            None => {
                let q = pic.camera.project(b.center(), w, h);
                if q.z > 0.0 && (0.0..1.0).contains(&q.x) && (0.0..1.0).contains(&q.y) { behind.push(n.to_string()) } else { outside.push(n.to_string()) }
            }
        }
    }
    let list = |v: &[String]| if v.len() > 8 { format!("{} and {} more", v[..8].join(", "), v.len() - 8) } else { v.join(", ") };
    if camera || focus.is_some() {
        if !outside.is_empty() {
            out.push_str(&format!(" Outside the picture: {}.", list(&outside)));
        }
        if !cut.is_empty() {
            out.push_str(&format!(" Cut off by the edge: {}.", list(&cut)));
        }
        if !behind.is_empty() {
            out.push_str(&format!(" Hidden behind or inside other things: {}.", list(&behind)));
        }
        if !tiny.is_empty() {
            out.push_str(&format!(" Too small to see: {}.", list(&tiny)));
        }
    }
    if boxes.is_empty() {
        out.push_str(" The scene has nothing to draw yet.");
    }
    if camera && !job.device.starts_with("Plain") && !boxes.is_empty() {
        let l: Vec<f32> = pic.image.pixels().step_by(37).map(|p| (p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07) / 255.0).collect();
        let n = l.len().max(1) as f32;
        let mean = l.iter().sum::<f32>() / n;
        let white = l.iter().filter(|v| **v > 0.985).count() as f32 / n;
        if mean < 0.06 {
            out.push_str(&format!(" The picture is very dark (mean brightness {:.0} %): stronger lights or light.rig.", mean * 100.0));
        } else if white > 0.35 && s.doc.scene.world.as_ref().is_none_or(|_| mean > 0.75) {
            out.push_str(&format!(" {:.0} % of the picture is pure white: lower the lights or the world's strength.", white * 100.0));
        }
    }
    out
}

/// A strip of small pictures of a film, for the answer of `genga_film`.
pub fn contact_sheet(s: &mut Session, from: i32, to: i32) -> Result<Vec<u8>> {
    let n = ((to - from + 1).max(1) as usize).min(9);
    let frames: Vec<i32> = (0..n).map(|k| from + ((to - from) as f32 * k as f32 / (n - 1).max(1) as f32).round() as i32).collect();
    let a = look(s, &Look { frames: Some(json!(frames)), view: Some(json!("camera")), ..Default::default() })?;
    Ok(a.images.into_iter().next().unwrap_or_default())
}
