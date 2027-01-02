//! Films. Evaluating the scene, rendering it, drawing strips over it and encoding run side by side,
//! each one frame ahead of the next. The window calls [`render`] on a thread of its own with a copy
//! of the document; `film.render` is the operator around it.

use image::RgbaImage;
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_render::{Renderer, View};
use genga_video::{Audio, Codec, MAX_DEPTH, Overlay, Shots, VideoOptions, VideoWriter, fade, is_on, mix_with, shot_frame, strips_at};
use rayon::prelude::*;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, TrySendError, sync_channel},
    },
    time::{Duration, Instant},
};

/// What to render; everything that is `None` comes from the scene.
#[derive(Clone, Debug)]
pub struct Film {
    /// .mp4, .mov, .webm, .gif, .webp, .apng, pictures "shot_####.png", or only sound (.wav, .m4a).
    /// Relative to the folder of the document
    pub path: Option<String>,
    pub frame_start: Option<i32>,
    /// the last one, included
    pub frame_end: Option<i32>,
    /// 2 = every second frame, as long as before
    pub frame_step: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// 0.5 = half the width and height, for a quick look
    pub scale: f32,
    pub look: Look,
    pub sound: bool,
    /// bring the sound to this many LUFS; -14 for YouTube and Instagram
    pub loudness: Option<f32>,
    pub codec: Option<Codec>,
    /// 0 (best) .. 51
    pub quality: Option<u32>,
    /// picture sequences: leave out the frames whose file is there already
    pub resume: bool,
}
impl Default for Film {
    fn default() -> Self {
        Film { path: None, frame_start: None, frame_end: None, frame_step: 1, width: None, height: None, scale: 1.0, look: Look::default(), sound: true, loudness: None, codec: None, quality: None, resume: false }
    }
}
/// Render settings that count for one film only, in all its shots.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub engine: Option<Engine>,
    pub samples: Option<u32>,
    pub motion_blur: Option<bool>,
    /// see [`RenderSettings::upscale`]
    pub upscale: Option<bool>,
    /// these are the pictures of a film: upscale unless somebody says no. [`render`] sets it
    pub(super) moving: bool,
}
impl Look {
    fn of(&self, r: &RenderSettings) -> RenderSettings {
        let mut r = r.clone();
        r.engine = self.engine.unwrap_or(r.engine);
        r.samples = self.samples.unwrap_or(r.samples).max(1);
        r.upscale = match (self.upscale, r.upscale) {
            (Some(true), _) => Upscale::On,
            (Some(false), _) => Upscale::Off,
            (None, Upscale::Auto) if self.moving => Upscale::On,
            (None, u) => u,
        };
        r.use_motion_blur = self.motion_blur.unwrap_or(r.use_motion_blur) && r.engine != Engine::Solid && r.motion_blur_steps > 1 && r.motion_blur_shutter > 0.0;
        r
    }
}

/// How far a film is; shared with whoever shows it. All films under way: [`running`].
#[derive(Default)]
pub struct Watch {
    cancel: AtomicBool,
    now: Mutex<Progress>,
}
#[derive(Clone, Default)]
pub struct Progress {
    pub path: PathBuf,
    /// the frame that was finished last
    pub frame: i32,
    pub done: u32,
    pub total: u32,
    /// frames per second, lately
    pub fps: f32,
    pub seconds_left: Option<f32>,
    /// a small copy of the last picture, a few times a second
    pub picture: Option<Arc<RgbaImage>>,
}
impl Watch {
    /// The film stops within a frame and leaves no broken file.
    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }
    pub fn progress(&self) -> Progress {
        self.now.lock().unwrap().clone()
    }
}
static RUNNING: Mutex<Vec<Arc<Watch>>> = Mutex::new(vec![]);
/// Films being rendered in this process, whoever started them.
pub fn running() -> Vec<Arc<Watch>> {
    RUNNING.lock().unwrap().clone()
}
struct Registered(Arc<Watch>);
impl Registered {
    fn new(w: &Arc<Watch>) -> Registered {
        RUNNING.lock().unwrap().push(w.clone());
        Registered(w.clone())
    }
}
impl Drop for Registered {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().retain(|w| !Arc::ptr_eq(w, &self.0));
    }
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Report {
    pub path: PathBuf,
    /// pictures made now
    pub frames: u32,
    /// playing time
    pub seconds: f32,
    #[serde(skip_serializing_if = "zero")]
    pub width: u32,
    #[serde(skip_serializing_if = "zero")]
    pub height: u32,
    pub fps: f32,
    pub sound: bool,
    pub encoder: String,
    /// what rendered it
    pub renderer: String,
    /// pictures that were there already
    #[serde(skip_serializing_if = "zero")]
    pub skipped: u32,
    /// pictures like the one before, not rendered again
    #[serde(skip_serializing_if = "zero")]
    pub held: u32,
    pub took_seconds: f32,
    pub average_fps: f32,
    /// work per frame in each stage; the largest one sets the pace
    pub milliseconds: Milliseconds,
    #[serde(skip)]
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Milliseconds {
    pub evaluate: f32,
    pub render: f32,
    /// of `render`: tracing, and taking the noise out
    pub trace: f32,
    pub denoise: f32,
    pub finish: f32,
    pub encode: f32,
}
fn zero(v: &u32) -> bool {
    *v == 0
}

// ------------------------------------------------------------------------------ one frame, step by step

/// A document at a frame, evaluated: what the renderer needs, and the shots that lie over it.
struct Plate {
    doc: Arc<Doc>,
    frame: f32,
    /// more than one with motion blur; none when nothing of it can be seen
    moments: Vec<Arc<EvalScene>>,
    /// index of the strip
    shots: Vec<(usize, Plate)>,
    /// plates with the same number look the same before they are developed
    id: u64,
}
struct Exposed {
    doc: Arc<Doc>,
    frame: f32,
    picture: Option<RgbaImage>,
    shots: Vec<(usize, Exposed)>,
}

/// First step: evaluates documents, the film's own and those of its shots.
struct Planner {
    look: Look,
    shots: Shots,
    evaluators: HashMap<PathBuf, Evaluator>,
    count: u64,
    notes: Notes,
}
impl Planner {
    fn plate(&mut self, key: &Path, doc: &Arc<Doc>, frame: f32, depth: usize) -> Plate {
        let strips = strips_at(doc, frame);
        let mut on: Vec<usize> = (0..strips.len()).filter(|i| is_on(&strips[*i], frame)).collect();
        on.sort_by_key(|i| strips[*i].channel);
        let mut shots = vec![];
        let mut covered = false;
        // from the top: whatever lies under a full picture need not be made
        for i in on.into_iter().rev() {
            let s = &strips[i];
            let full = covers(s, frame);
            if let StripKind::Scene { filepath, scene_frame_start } = &s.kind {
                let path = doc.resolve_path(filepath);
                if depth >= MAX_DEPTH {
                    self.notes.add(format!("strip \"{}\" is not shown: scenes are nested too deep (does a scene show itself?)", s.name));
                    continue;
                }
                match self.shots.load(&path) {
                    Ok(d) => {
                        // the last picture stays when the shot is shorter than its strip
                        let at = shot_frame(s, *scene_frame_start, &doc.scene, &d.scene, frame).min(d.scene.frame_end.max(d.scene.frame_start) as f32);
                        shots.push((i, self.plate(&path, &d, at, depth + 1)));
                        // a shot without background shows what is below
                        covered = full && !d.scene.render.film_transparent;
                    }
                    Err(e) => self.notes.add(format!("strip \"{}\" is not shown: {e}", s.name)),
                }
            } else {
                covered = full;
            }
            if covered {
                break;
            }
        }
        let mut moments = vec![];
        if !covered {
            if doc.scene.camera_at(frame).is_none_or(|c| !doc.objects.contains_key(c)) {
                // a document of strips only is fine
                if strips.iter().all(|s| matches!(s.kind, StripKind::Sound { .. })) || !doc.objects.is_empty() {
                    self.notes.add(format!("{}the scene has no camera: its frames are black", if depth > 0 { format!("{}: ", key.display()) } else { String::new() }));
                }
            } else {
                let r = self.look.of(&doc.scene.render);
                let e = self.evaluators.entry(key.into()).or_default();
                let steps = if r.use_motion_blur { r.motion_blur_steps.min(r.samples) } else { 1 };
                moments = (0..steps).map(|k| e.picture(doc, frame, frame + if steps > 1 { ((k as f32 + 0.5) / steps as f32 - 0.5) * r.motion_blur_shutter } else { 0.0 }, Quality::Render)).collect();
            }
        }
        self.count += 1;
        Plate { doc: doc.clone(), frame, moments, shots, id: self.count }
    }
    /// Pictures that stay the same from one frame to the next are traced once.
    fn hold(&self, now: &Plate, next: &mut Plate) {
        if !Arc::ptr_eq(&now.doc, &next.doc) {
            return;
        }
        let r = self.look.of(&now.doc.scene.render);
        let noisy = r.use_animated_seed && matches!(r.engine, Engine::Path | Engine::Fast);
        if !noisy && !next.moments.is_empty() && now.moments.len() == next.moments.len() && now.moments.iter().zip(&next.moments).all(|(a, b)| looks_same(a, b)) {
            next.id = now.id;
        }
        for (i, n) in &mut next.shots {
            if let Some((_, p)) = now.shots.iter().find(|s| s.0 == *i) {
                self.hold(p, n);
            }
        }
    }
}
/// Does it hide everything below it? (A scene might still turn out to be transparent.)
fn covers(s: &Strip, frame: f32) -> bool {
    fade(s, frame) >= 1.0
        && s.key.is_none()
        && match &s.kind {
            StripKind::Scene { .. } => true,
            StripKind::Color { color, opacity } => color[3] * opacity >= 1.0,
            // these formats have no transparent parts
            StripKind::Movie { filepath, opacity, .. } => *opacity >= 1.0 && filepath.ends_with(".mp4") && std::path::Path::new(filepath).exists(),
            _ => false,
        }
}

/// Second step: traces and develops the pictures, on the thread that owns the renderer.
struct Exposer<'a> {
    renderer: &'a mut Renderer,
    sh: &'a Shared,
    look: Look,
    size: (u32, u32),
    /// the plate that is on the device
    traced: u64,
    held: u32,
}
impl Exposer<'_> {
    fn expose(&mut self, p: Plate, progress: &mut dyn FnMut(f32) -> bool) -> Result<Exposed> {
        let shots = p.shots.into_iter().map(|(i, s)| Ok((i, self.expose(s, progress)?))).collect::<Result<_>>()?;
        let mut picture = None;
        if let Some(scene) = p.moments.get(p.moments.len() / 2) {
            // the same light again: only grain, wobbling lines or colours may have changed
            let held = self.traced == p.id;
            if held {
                self.held += 1;
            } else {
                self.traced = 0;
                self.trace(&p.moments, progress)?;
                self.traced = p.id;
            }
            let (image, stats) = self.renderer.develop(&scene.scene, p.frame)?;
            self.renderer.warnings().into_iter().for_each(|n| self.sh.notes.add(n));
            for (i, ms) in [(4, stats.trace_ms), (5, stats.denoise_ms)].into_iter().filter(|_| !held) {
                self.sh.spent[i].fetch_add((ms * 1000.0) as u64, Relaxed);
            }
            picture = Some(image);
        }
        Ok(Exposed { doc: p.doc, frame: p.frame, picture, shots })
    }
    fn trace(&mut self, moments: &[Arc<EvalScene>], progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let scene = &moments[0];
        let settings = self.look.of(&scene.scene.render);
        let (w, h) = self.size;
        if moments.len() > 1 {
            return self.renderer.trace_motion(w, h, &settings, &mut |x| Ok(moments[((x * moments.len() as f32) as usize).min(moments.len() - 1)].clone()), progress);
        }
        self.renderer.sync(scene)?;
        self.renderer.trace(&View { width: w, height: h, ..View::of(scene)? }, &settings, progress)
    }
}
/// Would both give the same picture? (Animation on twos, titles over a still...)
pub(super) fn looks_same(a: &EvalScene, b: &EvalScene) -> bool {
    fn all<T>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>) -> bool {
        a.len() == b.len() && a.values().zip(b.values()).all(|(a, b)| Arc::ptr_eq(a, b))
    }
    let timed = |s: &EvalScene| {
        let mut trees = s.materials.values().map(|m| &m.node_tree).chain(s.node_groups.values().map(|g| &g.node_tree)).chain(s.world.iter().map(|w| &w.node_tree));
        trees.any(|t| t.nodes.values().any(|n| n.kind == "GengaTime"))
    };
    let instance = |a: &EvalInstance, b: &EvalInstance| Arc::ptr_eq(&a.mesh, &b.mesh) && a.transform == b.transform && a.materials == b.materials && a.color == b.color && a.random == b.random && a.visibility == b.visibility && a.particle_age == b.particle_age && a.pass_index == b.pass_index;
    let camera = |a: &EvalCamera, b: &EvalCamera| a.transform == b.transform && a.focus_distance == b.focus_distance && (Arc::ptr_eq(&a.camera, &b.camera) || a.camera == b.camera);
    let world = match (&a.world, &b.world) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    world
        && all(&a.materials, &b.materials)
        && all(&a.images, &b.images)
        && all(&a.node_groups, &b.node_groups)
        && a.scene.render == b.scene.render
        && a.scene.line == b.scene.line
        && a.lights == b.lights
        && a.instances.len() == b.instances.len()
        && a.instances.iter().zip(&b.instances).all(|(a, b)| instance(a, b))
        && matches!((&a.camera, &b.camera), (Some(a), Some(b)) if camera(a, b))
        && !timed(b)
}

/// Third step: the strips.
struct Finisher {
    size: (u32, u32),
    /// keep the alpha channel
    clear: bool,
    overlays: HashMap<*const Doc, Overlay>,
    /// so that those addresses stay taken
    docs: Vec<Arc<Doc>>,
    notes: Notes,
}
impl Finisher {
    fn finish(&mut self, x: Exposed) -> RgbaImage {
        let mut p = x.picture.unwrap_or_else(|| RgbaImage::from_pixel(self.size.0, self.size.1, image::Rgba([0, 0, 0, if self.clear { 0 } else { 255 }])));
        let shots = x.shots.into_iter().map(|(i, s)| (i, self.finish(s))).collect();
        let key = Arc::as_ptr(&x.doc);
        let o = self.overlays.entry(key).or_insert_with(|| {
            self.docs.push(x.doc.clone());
            Overlay::default()
        });
        o.draw_with(&mut p, &x.doc, x.frame, shots).into_iter().for_each(|w| self.notes.add(w));
        p
    }
    /// The last word: films without alpha are laid on black.
    fn picture(&mut self, x: Exposed) -> RgbaImage {
        let mut p = self.finish(x);
        if !self.clear {
            p.par_chunks_mut(4 * 4096).for_each(|c| {
                for q in c.chunks_exact_mut(4).filter(|q| q[3] < 255) {
                    let a = q[3] as u32;
                    (0..3).for_each(|i| q[i] = ((q[i] as u32 * a + 127) / 255) as u8);
                    q[3] = 255;
                }
            });
        }
        p
    }
}

/// Warnings of all stages, each once.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<String>>>);
impl Notes {
    fn add(&self, n: String) {
        let mut v = self.0.lock().unwrap();
        if !v.contains(&n) {
            v.push(n);
        }
    }
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

// ------------------------------------------------------------------------------ the pipeline

/// What the stages share.
#[derive(Default)]
struct Shared {
    /// something failed or the user has had enough: everybody stops
    stop: AtomicBool,
    done: AtomicU32,
    /// microseconds per stage; the last two are parts of the second
    spent: [AtomicU64; 6],
    notes: Notes,
}
impl Shared {
    fn timed<T>(&self, stage: usize, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        self.spent[stage].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        r
    }
}

/// Renders frames of a document, strips and all, and hands the pictures to `sink` in order, on
/// another thread. `progress` is told on this one how many frames are rendered; `false` stops it.
/// Returns how many pictures were held.
fn run<S>(doc: &Arc<Doc>, frames: &[f32], size: (u32, u32), look: &Look, clear: bool, renderer: &mut Renderer, sh: &Shared, progress: &mut dyn FnMut(f32) -> bool, sink: S) -> Result<u32>
where
    S: FnOnce(Receiver<(usize, RgbaImage)>) -> Result<()> + Send,
{
    let cancelled = || Error::other("cancelled");
    let crashed = |what: &str| Error::other(format!("{what} crashed; this is a bug in Genga"));
    std::thread::scope(|sc| {
        let (tx1, rx1) = sync_channel::<(usize, Plate)>(1);
        let (tx2, rx2) = sync_channel::<(usize, Exposed)>(1);
        let (tx3, rx3) = sync_channel::<(usize, RgbaImage)>(2);
        let planner = sc.spawn(move || {
            let mut p = Planner { look: look.clone(), shots: Shots::default(), evaluators: HashMap::new(), count: 0, notes: sh.notes.clone() };
            let key = doc.path.clone().unwrap_or_default();
            let mut ready: Option<(usize, Plate)> = None;
            for (i, f) in frames.iter().enumerate() {
                let mut plate = sh.timed(0, || p.plate(&key, doc, *f, 0));
                if let Some(last) = ready.take() {
                    p.hold(&last.1, &mut plate);
                    if sh.stop.load(Relaxed) || tx1.send(last).is_err() {
                        return;
                    }
                }
                ready = Some((i, plate));
            }
            ready.map(|r| tx1.send(r));
        });
        let finisher = sc.spawn(move || {
            let mut f = Finisher { size, clear, overlays: HashMap::new(), docs: vec![], notes: sh.notes.clone() };
            for (i, x) in rx2 {
                let p = sh.timed(2, || f.picture(x));
                if sh.stop.load(Relaxed) || tx3.send((i, p)).is_err() {
                    break;
                }
            }
        });
        let sink = sc.spawn(move || {
            let r = sink(rx3);
            if r.is_err() {
                sh.stop.store(true, Relaxed);
            }
            r
        });

        let mut e = Exposer { renderer, sh, look: look.clone(), size, traced: 0, held: 0 };
        let mut asked = Instant::now();
        let mut go_on = |part: f32, sh: &Shared| {
            if asked.elapsed() > Duration::from_millis(80) {
                asked = Instant::now();
                if !progress(part) {
                    sh.stop.store(true, Relaxed);
                }
            }
            !sh.stop.load(Relaxed)
        };
        let mut r = Ok(());
        let mut next = 0;
        'frames: loop {
            // a slow evaluation (a simulation, a big scene) must not keep the user from cancelling either
            let (i, plate) = match rx1.recv_timeout(Duration::from_millis(100)) {
                Ok(x) => x,
                Err(RecvTimeoutError::Timeout) => {
                    if go_on(next as f32, sh) {
                        continue;
                    }
                    break;
                }
                // all done; or the evaluator broke, and its thread tells why
                Err(RecvTimeoutError::Disconnected) => break,
            };
            next = i + 1;
            let t = Instant::now();
            let x = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.expose(plate, &mut |part| go_on(i as f32 + part.min(0.99), sh)))).unwrap_or_else(|_| Err(crashed("the renderer")));
            sh.spent[1].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
            let mut x = match x {
                Ok(x) => (i, x),
                Err(e) => {
                    sh.stop.store(true, Relaxed);
                    r = Err(e);
                    break;
                }
            };
            // waiting for a slow encoder must not keep the user from cancelling
            loop {
                match tx2.try_send(x) {
                    Ok(()) => break,
                    Err(TrySendError::Full(y)) => x = y,
                    Err(_) => break 'frames,
                }
                std::thread::sleep(Duration::from_millis(1));
                if !go_on(i as f32 + 1.0, sh) {
                    break 'frames;
                }
            }
            if !go_on(i as f32 + 1.0, sh) {
                break;
            }
        }
        drop((rx1, tx2));
        while !sink.is_finished() {
            std::thread::sleep(Duration::from_millis(2));
            go_on(frames.len() as f32, sh);
        }
        let held = e.held;
        let ends = (planner.join(), finisher.join(), sink.join());
        // the first cause: a failed file or evaluation makes the others stop as well
        ends.2.unwrap_or_else(|_| Err(crashed("the encoder")))?;
        ends.0.map_err(|_| crashed("the evaluation"))?;
        ends.1.map_err(|_| crashed("the overlay"))?;
        if sh.stop.load(Relaxed) && r.is_ok() {
            r = Err(cancelled());
        }
        r.map(|_| held)
    })
}

// ------------------------------------------------------------------------------ files

pub(super) enum Target {
    Sound,
    /// a single file, with room for alpha or without
    Video { clear: bool, sound: bool },
    /// folder and name parts around the number, digits, extension
    Pictures(Pattern),
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pattern {
    dir: PathBuf,
    before: String,
    digits: usize,
    after: String,
    ext: String,
}
impl Pattern {
    pub fn file(&self, frame: i32) -> PathBuf {
        let n = if self.digits == 0 { String::new() } else if frame < 0 { format!("-{:0w$}", -(frame as i64), w = self.digits.max(2) - 1) } else { format!("{frame:0w$}", w = self.digits) };
        self.dir.join(format!("{}{n}{}.{}", self.before, self.after, self.ext))
    }
}
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "bmp", "tga", "tiff"];
pub(super) fn target(path: &Path, frames: usize) -> Result<Target> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    if name.contains('#') {
        if !PICTURES.contains(&&*ext) || ext == "tiff" {
            return Err(Error::invalid(format!("pictures can be .png, .jpg, .webp, .bmp or .tga, not \".{ext}\"; example: \"shot_####.png\"")));
        }
        // the last group counts
        let end = stem.rfind('#').ok_or_else(|| Error::invalid(format!("put the #### before the extension: \"{}_####.png\"", stem.trim_end_matches('.'))))? + 1;
        let start = stem[..end].rfind(|c| c != '#').map_or(0, |i| i + stem[i..].chars().next().unwrap().len_utf8());
        return Ok(Target::Pictures(Pattern { dir, before: stem[..start].into(), digits: end - start, after: stem[end..].into(), ext }));
    }
    match &*ext {
        "wav" | "m4a" => Ok(Target::Sound),
        "mp4" | "m4v" | "mov" | "webm" => Ok(Target::Video { clear: false, sound: true }),
        "gif" | "apng" => Ok(Target::Video { clear: true, sound: false }),
        "webp" if frames > 1 => Ok(Target::Video { clear: true, sound: false }),
        e if PICTURES.contains(&e) && e != "tiff" => {
            if frames > 1 {
                return Err(Error::invalid(format!("{frames} frames do not fit into one .{ext} file; use \"{stem}_####.{ext}\" for one file each, or .mp4 for a film")));
            }
            Ok(Target::Pictures(Pattern { dir, before: stem, digits: 0, after: String::new(), ext }))
        }
        _ => Err(Error::invalid(format!("cannot write \"{name}\" as a film; use .mp4 (plays everywhere), .mov, .webm, .gif, .webp, .apng, a picture sequence like \"shot_####.png\", or .wav for the sound alone"))),
    }
}
/// Under another name first, so that a half written picture is never taken for a finished one.
pub(super) fn save_picture(p: &RgbaImage, path: &Path) -> Result<()> {
    use image::{ExtendedColorType::Rgb8, ExtendedColorType::Rgba8, ImageEncoder, codecs::*};
    let io = |e: &dyn std::fmt::Display| Error::io(path, e);
    let mut b = vec![];
    let (w, h) = p.dimensions();
    let opaque = p.par_chunks(4096).all(|c| c.iter().skip(3).step_by(4).all(|a| *a == 255));
    let rgb = || image::DynamicImage::ImageRgba8(p.clone()).into_rgb8();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let r = match &*ext {
        "png" => {
            let e = png::PngEncoder::new_with_quality(&mut b, png::CompressionType::Fast, png::FilterType::Adaptive);
            if opaque { e.write_image(&rgb(), w, h, Rgb8) } else { e.write_image(p, w, h, Rgba8) }
        }
        "webp" => webp::WebPEncoder::new_lossless(&mut b).write_image(p, w, h, Rgba8),
        "tga" => tga::TgaEncoder::new(&mut b).write_image(p, w, h, Rgba8),
        "bmp" => bmp::BmpEncoder::new(&mut b).write_image(&rgb(), w, h, Rgb8),
        _ => jpeg::JpegEncoder::new_with_quality(&mut b, 93).write_image(&rgb(), w, h, Rgb8),
    };
    r.map_err(|e| io(&e))?;
    let part = path.with_file_name(format!(".{}.part", path.file_name().unwrap_or_default().to_string_lossy()));
    std::fs::write(&part, b).and_then(|_| std::fs::rename(&part, path)).map_err(|e| {
        std::fs::remove_file(&part).ok();
        io(&e)
    })
}

/// Renders the film. `progress` gets 0..1 and a line of text now and then; `false` stops it, and so
/// does [`Watch::cancel`]: then the result is the error "cancelled" and no file is left behind
/// (finished pictures of a sequence stay, for `resume`).
pub fn render(doc: &Doc, o: &Film, renderer: &mut Renderer, watch: &Arc<Watch>, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<Report> {
    match attempt(doc, o, renderer, watch, progress) {
        // the driver's fault, not the film's; the second time another encoder is used
        Err(e) if e.to_string().contains(genga_video::GAVE_UP) => {
            let mut r = attempt(doc, o, renderer, watch, progress)?;
            r.warnings.push(format!("{}, so the film was rendered a second time", genga_video::GAVE_UP));
            Ok(r)
        }
        r => r,
    }
}
fn attempt(doc: &Doc, o: &Film, renderer: &mut Renderer, watch: &Arc<Watch>, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<Report> {
    let start = Instant::now();
    let doc = Arc::new(doc.clone());
    let sc = &doc.scene;
    let given = o.path.clone().filter(|p| !p.is_empty()).or_else(|| Some(sc.render.filepath.clone()).filter(|p| !p.is_empty()));
    let mut given = given.unwrap_or("//".into());
    if given.ends_with('/') || doc.resolve_path(&given).is_dir() {
        given = format!("{}/{}.mp4", given.strip_suffix('/').unwrap_or(&given), doc.path.as_ref().and_then(|p| p.file_stem()).map_or("film".into(), |s| s.to_string_lossy()));
    }
    let path = doc.resolve_path(&given);
    let path = if path.extension().is_none() { path.with_extension("mp4") } else { path };
    let path = std::path::absolute(&path).unwrap_or(path);
    let (a, b) = (o.frame_start.unwrap_or(sc.frame_start), o.frame_end.unwrap_or(sc.frame_end));
    if b < a {
        return Err(Error::invalid(format!("the last frame ({b}) lies before the first ({a})")));
    }
    let step = o.frame_step.max(1);
    let numbers: Vec<i32> = (a..=b).step_by(step as usize).collect();
    let (mut w, mut h) = sc.render.size();
    // one side given: the other keeps the shape
    match (o.width, o.height) {
        (Some(x), Some(y)) => (w, h) = (x, y),
        (Some(x), None) => (w, h) = (x, ((x as f64 * h as f64 / w as f64) / 2.0).round().max(0.5) as u32 * 2),
        (None, Some(y)) => (w, h) = (((y as f64 * w as f64 / h as f64) / 2.0).round().max(0.5) as u32 * 2, y),
        _ => {}
    }
    if !(0.01..=8.0).contains(&o.scale) {
        return Err(Error::invalid(format!("scale must be 0.01 to 8, not {}; 0.5 renders half the width and height", o.scale)));
    }
    if o.scale != 1.0 {
        let k = |v: u32| ((v as f32 * o.scale / 2.0).round() as u32 * 2).max(2);
        (w, h) = (k(w), k(h));
    }
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(Error::invalid(format!("a film of {w}x{h} pixels cannot be made; use 1 to 16384 on each side")));
    }
    let fps = sc.fps / step as f32;
    let seconds = numbers.len() as f32 / fps;
    let target = target(&path, numbers.len())?;
    let has_sound = |s: &Scene| s.strips.iter().any(|s| !s.mute && matches!(s.kind, StripKind::Sound { .. }));
    let sound = |notes: &Notes| -> Result<Option<Audio>> {
        let (x, w) = mix_with(&doc, a as f32, a as f32 + (numbers.len() * step as usize) as f32, o.loudness)?;
        w.into_iter().for_each(|w| notes.add(w));
        Ok(x)
    };
    let sh = Shared::default();
    let _known = Registered::new(watch);
    *watch.now.lock().unwrap() = Progress { path: path.clone(), total: numbers.len() as u32, frame: a, ..Default::default() };
    let mut report = Report { renderer: renderer.device_name(), path: path.clone(), frames: numbers.len() as u32, seconds, width: w, height: h, fps, ..Default::default() };

    let pattern = match target {
        Target::Sound => {
            let x = sound(&sh.notes)?.ok_or_else(|| Error::invalid("there is no sound to save: the document has no sound strips in these frames"))?;
            x.save(&path)?;
            return Ok(Report { frames: 0, width: 0, height: 0, sound: true, encoder: if path.extension().is_some_and(|e| e == "wav") { "WAV" } else { "AAC" }.into(), took_seconds: start.elapsed().as_secs_f32(), warnings: sh.notes.take(), ..report });
        }
        Target::Video { .. } => None,
        Target::Pictures(ref p) => Some(p.clone()),
    };
    let clear = sc.render.film_transparent && match &target {
        Target::Video { clear, .. } => *clear,
        _ => !matches!(path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(), Some("jpg" | "jpeg" | "bmp")),
    };
    if sc.render.film_transparent && !clear {
        sh.notes.add(format!("{} has no transparency: the film lies on black; use \"shot_####.png\", .webp or .apng to keep it", path.extension().unwrap_or_default().to_string_lossy()));
    }
    let with_sound = o.sound && matches!(target, Target::Video { sound: true, .. });
    if o.sound && !with_sound && has_sound(sc) {
        sh.notes.add(format!("{} holds no sound; use .mp4, or render the sound alone to a .wav file", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    let mut todo = numbers.clone();
    if let Some(p) = &pattern {
        if o.resume {
            todo.retain(|f| !std::fs::metadata(p.file(*f)).is_ok_and(|m| m.len() > 0));
            report.skipped = (numbers.len() - todo.len()) as u32;
        }
        std::fs::create_dir_all(if p.dir.as_os_str().is_empty() { Path::new(".") } else { &p.dir }).map_err(|e| Error::io(&p.dir, e))?;
    }
    report.frames = todo.len() as u32;
    let total = todo.len() as u32;
    watch.now.lock().unwrap().total = total;
    if todo.is_empty() {
        return Ok(Report { encoder: "nothing left to render".into(), warnings: sh.notes.take(), ..report });
    }

    let encoded: Mutex<(String, bool)> = Default::default();
    let frames: Vec<f32> = todo.iter().map(|f| *f as f32).collect();
    let quality = o.quality.unwrap_or(sc.render.video_quality);
    let sink = |rx: Receiver<(usize, RgbaImage)>| -> Result<()> {
        let mut pace = Pace::default();
        let mut through = |i: usize, small: Option<RgbaImage>| {
            sh.done.store(i as u32 + 1, Relaxed);
            let fps = pace.tick();
            let mut p = watch.now.lock().unwrap();
            (p.frame, p.done, p.fps) = (todo[i], i as u32 + 1, fps);
            p.seconds_left = (fps > 0.0).then(|| (total - p.done) as f32 / fps);
            if let Some(s) = small {
                p.picture = Some(Arc::new(s));
            }
        };
        let mut shown: Option<Instant> = None;
        let mut small = |p: &RgbaImage, last: bool| {
            (last || shown.is_none_or(|t| t.elapsed() > Duration::from_millis(250))).then(|| {
                shown = Some(Instant::now());
                let k = (640.0 / p.width().max(p.height()) as f32).min(1.0);
                image::imageops::thumbnail(p, ((p.width() as f32 * k) as u32).max(1), ((p.height() as f32 * k) as u32).max(1))
            })
        };
        if let Some(p) = &pattern {
            *encoded.lock().unwrap() = (format!("{} pictures", p.ext.to_uppercase()), false);
            // files are written side by side, a few at a time
            let limit = rayon::current_num_threads().clamp(2, 12);
            let mut open: VecDeque<(usize, Option<RgbaImage>, Receiver<Result<()>>)> = VecDeque::new();
            let mut finish = |x: (usize, Option<RgbaImage>, Receiver<Result<()>>)| {
                x.2.recv().unwrap_or_else(|_| Err(Error::other("writing a picture crashed; this is a bug in Genga")))?;
                through(x.0, x.1);
                Ok::<_, Error>(())
            };
            for (i, pic) in rx {
                let file = p.file(todo[i]);
                let s = small(&pic, i + 1 == todo.len());
                let (tx, done) = sync_channel(1);
                let spent = Instant::now();
                rayon::spawn(move || {
                    tx.send(save_picture(&pic, &file)).ok();
                });
                open.push_back((i, s, done));
                if open.len() >= limit {
                    finish(open.pop_front().unwrap())?;
                }
                sh.spent[3].fetch_add(spent.elapsed().as_micros() as u64, Relaxed);
            }
            return open.into_iter().try_for_each(finish);
        }
        let audio = if with_sound { sound(&sh.notes)?.map(Arc::new) } else { None };
        let mut w = VideoWriter::create_with(&path, &VideoOptions { width: w, height: h, fps, quality }, audio.clone(), o.codec)?;
        *encoded.lock().unwrap() = (w.encoder_name(), audio.is_some());
        w.notes().iter().for_each(|n| sh.notes.add(n.clone()));
        let mut count = 0;
        for (i, pic) in rx {
            sh.timed(3, || w.write(&pic))?;
            through(i, small(&pic, i + 1 == todo.len()));
            count += 1;
        }
        // stopped half way: dropping the writer removes the file
        if count < todo.len() || sh.stop.load(Relaxed) { Ok(()) } else { sh.timed(3, || w.finish()) }
    };
    let mut ask = |part: f32| {
        let p = watch.now.lock().unwrap().clone();
        let left = p.seconds_left.map_or(String::new(), |s| if s >= 90.0 { format!(", {:.0} min left", s / 60.0) } else { format!(", {s:.0} s left") });
        let speed = if p.fps > 0.0 { format!(", {:.1} fps", p.fps) } else { String::new() };
        !watch.cancel.load(Relaxed) && progress((part / total as f32).min(0.999), &format!("frame {} of {total}{speed}{left}", (p.done + 1).min(total)))
    };
    report.held = run(&doc, &frames, (w, h), &Look { moving: true, ..o.look.clone() }, clear, renderer, &sh, &mut ask, sink)?;
    (report.encoder, report.sound) = encoded.into_inner().unwrap();
    report.took_seconds = start.elapsed().as_secs_f32();
    report.average_fps = total as f32 / report.took_seconds.max(1e-3);
    let ms = |k: usize| sh.spent[k].load(Relaxed) as f32 / 1000.0 / total as f32;
    report.milliseconds = Milliseconds { evaluate: ms(0), render: ms(1), trace: ms(4), denoise: ms(5), finish: ms(2), encode: ms(3) };
    report.warnings = sh.notes.take();
    Ok(report)
}
/// Frames per second over the last second or two.
#[derive(Default)]
struct Pace(VecDeque<Instant>);
impl Pace {
    fn tick(&mut self) -> f32 {
        let now = Instant::now();
        self.0.push_back(now);
        while self.0.len() > 9 && now - self.0[0] > Duration::from_secs(2) {
            self.0.pop_front();
        }
        if self.0.len() < 2 { 0.0 } else { (self.0.len() - 1) as f32 / (now - self.0[0]).as_secs_f32().max(1e-6) }
    }
}

/// Finished pictures of single frames, strips and all, with warnings.
pub fn pictures(doc: &Doc, frames: &[f32], size: (u32, u32), look: &Look, renderer: &mut Renderer, progress: &mut dyn FnMut(f32) -> bool) -> Result<(Vec<RgbaImage>, Vec<String>)> {
    let sh = Shared::default();
    let out = Mutex::new(vec![]);
    let n = frames.len().max(1) as f32;
    run(&Arc::new(doc.clone()), frames, size, look, doc.scene.render.film_transparent, renderer, &sh, &mut |x| progress(x / n), |rx| {
        for (i, p) in rx {
            out.lock().unwrap().push(p);
            sh.done.store(i as u32 + 1, Relaxed);
        }
        Ok(())
    })?;
    Ok((out.into_inner().unwrap(), sh.notes.take()))
}

#[cfg(test)]
#[test]
fn films_are_upscaled_unless_somebody_says_no() {
    let of = |asked: Option<bool>, scene: Upscale, moving: bool| Look { upscale: asked, moving, ..Default::default() }.of(&RenderSettings { upscale: scene, ..Default::default() }).upscale;
    use Upscale::*;
    assert_eq!((of(None, Auto, true), of(None, Auto, false)), (On, Auto));
    assert_eq!((of(None, Off, true), of(None, On, false)), (Off, On));
    assert_eq!((of(Some(false), On, true), of(Some(true), Off, true)), (Off, On));
}
