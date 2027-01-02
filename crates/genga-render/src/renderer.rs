//! [`Renderer`]: one device, the scene it holds, and the picture being made.

use crate::{
    device::*,
    sync::Synced,
    *,
};
use image::RgbaImage;
use genga_kernel::film::COUNT_BLOCK;
use genga_kernel::{math as km, types as kt};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc, thread::JoinHandle, time::Instant};

// buffers of the picture; the scene has its own keys in `sync`
const COLOR: Key = 100;
const HALF: Key = 101;
const ALBEDO: Key = 102;
const NORMAL: Key = 103;
const MOTION: Key = 104;
const BEHIND: Key = 105;
const CAUGHT: Key = 106;
const OUT_COLOR: Key = 110;
const OUT_ALBEDO: Key = 111;
const OUT_NORMAL: Key = 112;
const OUT_MOTION: Key = 113;
const OUT_DENOISED: Key = 114;
const OUT_COUNT: Key = 115;
const GUIDE_NORMAL: Key = 120;
const GUIDE_IDS: Key = 121;
const GUIDE_LINE: Key = 122;
/// the path-traced layer behind the drawn one, with and without noise
const BACK: Key = 123;
const BACK_CLEAN: Key = 124;
/// which of the two it is
const LAYER: Key = 128;

/// No launch should take longer: Windows resets a graphics card that does not answer for 2 seconds.
const LONGEST_LAUNCH_MS: f32 = 100.0;

/// One rendering device with the scene it holds. Create once and keep it: `sync` only uploads what
/// changed. May be used from any thread, one at a time.
pub struct Renderer {
    device: Box<dyn Backend>,
    /// `Auto` was asked for: another device may step in
    auto: bool,
    pub(crate) scene: Synced,
    params: Option<kt::Params>,
    job: Option<Job>,
    film: Film,
    /// milliseconds per million samples, from the last launches (0 = unknown)
    pace: f32,
    sync_ms: f32,
    lines: LineMode,
    back: Option<Back>,
    /// settings of the scene that is on the device
    doc: Option<Arc<Scene>>,
    /// what the device was last told, to tell it to another one if this one fails
    kept: Option<EvalScene>,
    /// camera and frame of the last finished picture, to recognise the next frame of a film
    last: Option<(EvalCamera, f32, u32, u32)>,
    notes: Vec<String>,
    /// why the last picture was not denoised by OptiX
    other_denoiser: Option<String>,
    /// why it was not upscaled
    not_doubled: Option<String>,
    /// tables for `develop`
    room: post::Room,
    /// what lies beside the ink lines
    pub(crate) beside: Frame,
}

/// The picture's buffers on the device.
#[derive(Default)]
struct Film {
    width: u32,
    height: u32,
    guide_scale: u32,
    catchers: bool,
    /// `OUT_DENOISED` is twice as wide and high
    double: bool,
    at: HashMap<Key, u64>,
}

/// A picture in progress.
struct Job {
    p: kt::Params,
    settings: RenderSettings,
    /// what is traced
    view: View,
    /// the finished picture: as `view`, or twice as wide and high
    full: View,
    /// samples every pixel should get
    samples: u32,
    done: u32,
    /// rows finished of the pass that is running, and how many samples that pass adds
    row: u32,
    pass: u32,
    /// the quick small picture is all there is so far
    coarse: u32,
    /// samples at the last look for clean pixels
    checked: u32,
    finished: bool,
    trace_ms: f32,
    /// the averages on the device are up to date
    resolved: bool,
    /// ... and so is what the denoiser made of them
    clean: Option<Clean>,
    /// the device holds this picture's buffers for ink lines
    guided: bool,
    /// ... and here they are at home
    lines: Option<Frame>,
    drawing: Option<Drawing>,
    /// draw them as soon as they are found, see `draw_ahead`
    ahead: bool,
    /// one picture that is waited for, not the viewport
    whole: bool,
}

/// The path-traced layer of a TOON picture, and what it was made from.
struct Back {
    changes: u64,
    view: View,
    settings: RenderSettings,
    /// buffer that holds it
    key: Key,
    rays: u64,
    trace_ms: f32,
    denoise_ms: f32,
    denoiser: &'static str,
}

/// Ink that the processor draws while the device still traces the light.
struct Drawing {
    set: LineSettings,
    frame: f32,
    hand: JoinHandle<(Frame, Vec<u32>)>,
}
fn inked(s: &Scene) -> bool {
    s.line.mode == LineMode::On || (s.line.mode == LineMode::Auto && s.render.engine == Engine::Toon)
}

/// An averaged and, if wanted, denoised picture on the device.
#[derive(Clone)]
struct Clean {
    key: Key,
    /// the denoiser at home still has to do its work
    noisy: bool,
    stats: Stats,
}

impl Renderer {
    /// `Auto` picks OptiX, then CUDA, then the CPU. Asking for a device that is not there is an error
    /// that says what is missing.
    pub fn new(device: Device) -> Result<Renderer> {
        Ok(Renderer { device: open(device)?, auto: device == Device::Auto, scene: Synced::default(), params: None, job: None, film: Film::default(), pace: 0.0, sync_ms: 0.0, lines: LineMode::Off, back: None, doc: None, kept: None, last: None, notes: vec![], other_denoiser: None, not_doubled: None, room: post::Room::default(), beside: Frame::default() })
    }
    /// The device in use (never `Auto`).
    pub fn device(&self) -> Device {
        self.device.kind()
    }
    /// For people: "NVIDIA GeForce RTX 5060 Laptop GPU (OptiX)".
    pub fn device_name(&self) -> String {
        self.device.name()
    }
    /// Problems of the last `sync` and `render` that did not stop the picture: missing images,
    /// a device that had to be replaced.
    pub fn warnings(&self) -> Vec<String> {
        self.scene.warnings.iter().chain(&self.notes).chain(&self.other_denoiser).chain(&self.not_doubled).cloned().collect()
    }

    /// Bring the device up to date with the scene. Unchanged meshes, materials and images (same
    /// `Arc`) cost nothing; meshes that only moved vertices are refitted.
    pub fn sync(&mut self, scene: &EvalScene) -> Result<()> {
        self.notes.clear();
        self.job = None;
        if self.device.lost() {
            // the driver was reset; start again with an empty card
            self.device = open(if self.auto { Device::Auto } else { self.device.kind() })?;
            self.forget();
        }
        let start = Instant::now();
        let r = match self.scene.update(&mut *self.device, scene) {
            Err(e) if self.step_down(&e) => self.scene.update(&mut *self.device, scene),
            r => r,
        };
        if r.is_err() {
            // half a scene must not be rendered, and must not be taken for uploaded
            (self.params, self.scene) = (None, Synced::default());
        }
        self.params = Some(r?);
        self.lines = scene.scene.line.mode;
        self.doc = Some(scene.scene.clone());
        if self.auto && self.device.kind() != Device::Cpu {
            self.kept = Some(scene.clone());
        }
        self.sync_ms = ms(start);
        Ok(())
    }
    /// With `Auto`, continue on the processor when the graphics card gives up.
    fn step_down(&mut self, why: &Error) -> bool {
        if !self.auto || self.device.kind() == Device::Cpu {
            return false;
        }
        let Ok(cpu) = open(Device::Cpu) else { return false };
        self.notes.push(format!("{} gave up ({why}); this picture was rendered on the processor instead, which is much slower", self.device.name()));
        self.device = cpu;
        self.forget();
        true
    }
    fn forget(&mut self) {
        (self.scene, self.params, self.film, self.pace, self.back, self.room) = (Synced::default(), None, Film::default(), 0.0, None, post::Room::default());
    }

    /// Trace a whole picture with the engine and sample count in `settings`, then denoise.
    /// `progress` gets 0..1 now and then; returning `false` cancels (then the result is `Err`).
    pub fn render(&mut self, view: &View, settings: &RenderSettings, progress: &mut dyn FnMut(f32) -> bool) -> Result<Frame> {
        let mut go_on = true;
        let mut watch = |p: f32| {
            go_on &= progress(p);
            go_on
        };
        let whole = |r: &mut Renderer, progress: &mut dyn FnMut(f32) -> bool| {
            r.trace_here(view, settings, false, progress)?;
            r.fetch()
        };
        match whole(self, &mut watch) {
            Err(e) if go_on && self.again_elsewhere(&e)? => whole(self, progress),
            r => r,
        }
    }
    /// Only trace; the picture stays on the device, for [`Renderer::develop`].
    pub fn trace(&mut self, view: &View, settings: &RenderSettings, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let mut go_on = true;
        let mut watch = |p: f32| {
            go_on &= progress(p);
            go_on
        };
        match self.trace_here(view, settings, true, &mut watch) {
            Err(e) if go_on && self.again_elsewhere(&e)? => self.trace_here(view, settings, true, progress),
            r => r,
        }
    }
    fn trace_here(&mut self, view: &View, settings: &RenderSettings, develop: bool, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        (self.other_denoiser, self.not_doubled) = (None, None);
        if self.scene.traced && settings.engine == Engine::Toon {
            self.background(view, settings, true, progress)?;
        }
        self.start(view, settings, true)?;
        // quick pictures are finished before the loop below ever asks
        if !progress(0.0) {
            self.job = None;
            return Err(Error::other("cancelled"));
        }
        if develop {
            let mut j = self.job.take().unwrap();
            // the first samples of a drawn picture fill the line buffers as well
            j.ahead = j.p.settings.flags & kt::SET_LINES != 0;
            if !j.ahead {
                self.draw_ahead(&mut j)?;
            }
            self.job = Some(j);
        }
        while !self.advance(80.0)? {
            let j = self.job.as_ref().unwrap();
            let part = (j.done as f32 + j.pass as f32 * j.row as f32 / view.height as f32) / j.samples as f32;
            if !progress(part.min(0.99)) {
                self.job = None;
                return Err(Error::other("cancelled"));
            }
        }
        progress(1.0);
        Ok(())
    }
    /// The traced picture with all its buffers.
    fn fetch(&mut self) -> Result<Frame> {
        let mut j = self.job.take().ok_or_else(|| Error::other("trace a picture first"))?;
        let r = self.lines(&mut j).and_then(|_| self.collect(&mut j));
        self.job = Some(j);
        r
    }
    /// The picture that was traced last (or as far as it is, after `step`), finished: ink lines, lens,
    /// glow, grading, view transform. The same as [`post::finish`] of the [`Frame`], but everything
    /// happens on the device and only 8-bit pixels come back. May be asked again, with other settings or
    /// another `frame` for grain and wobble, until the next picture is traced.
    pub fn develop(&mut self, scene: &Scene, frame: f32) -> Result<(RgbaImage, Stats)> {
        let mut j = self.job.take().ok_or_else(|| Error::other("trace a picture before developing it"))?;
        let r = self.develop_here(&mut j, scene, frame);
        self.job = Some(j);
        r
    }
    fn develop_here(&mut self, j: &mut Job, scene: &Scene, frame: f32) -> Result<(RgbaImage, Stats)> {
        let (set, inked) = (&scene.line, inked(scene));
        let ahead = j.drawing.take().filter(|d| inked && d.set == *set && (d.frame == frame || set.wobble == 0.0));
        let start = Instant::now();
        let c = self.clean(j)?;
        let clean = ms(start);
        if c.noisy {
            if inked {
                self.lines(j)?;
            }
            let f = self.collect(j)?;
            let stats = f.stats.clone();
            return Ok((post::finish(f, scene, frame), stats));
        }
        let ink = if let Some(d) = ahead {
            let (beside, ink) = d.hand.join().map_err(|_| Error::other("internal: drawing the ink lines failed"))?;
            self.beside = beside;
            ink
        } else if inked {
            self.find_lines(j, set)?;
            post::ink(&self.beside, scene, frame)
        } else {
            vec![]
        };
        let drawn = ms(start);
        let color = self.film.at[&c.key];
        let p = kt::Params { width: j.full.width, height: j.full.height, ..j.p };
        let image = post::on_device(&mut *self.device, &mut self.room, &p, color, &ink, scene, frame)?;
        log::debug!("developing: average and denoise {clean:.1} ms, lines {:.1}, effects and copy {:.1}", drawn - clean, ms(start) - drawn);
        Ok((image, c.stats))
    }
    /// After a failure with `Auto`: is there a device that has the scene now and can try again?
    fn again_elsewhere(&mut self, why: &Error) -> Result<bool> {
        if matches!(why, Error::Invalid(_)) || self.kept.is_none() || !self.step_down(why) {
            return Ok(false);
        }
        let scene = self.kept.take().unwrap();
        self.params = Some(self.scene.update(&mut *self.device, &scene)?);
        Ok(true)
    }
    /// Ink lines are found in buffers of twice the resolution.
    fn guide_scale(&self, settings: &RenderSettings) -> u32 {
        if self.lines == LineMode::On || (self.lines == LineMode::Auto && settings.engine == Engine::Toon) { 2 } else { 1 }
    }

    /// One picture with motion blur: the scene is rendered at `settings.motion_blur_steps` moments
    /// while the shutter is open, and the light is added up. `scene_at` gets the shutter position,
    /// 0 = opening, 1 = closing, always increasing, and returns the scene at that moment (with
    /// Blender's timing: frame + (position - 0.5) * `motion_blur_shutter`). The camera of each scene is
    /// used, so camera moves blur too. Samples are shared out between the moments.
    pub fn render_motion(&mut self, width: u32, height: u32, settings: &RenderSettings, scene_at: &mut dyn FnMut(f32) -> Result<Arc<EvalScene>>, progress: &mut dyn FnMut(f32) -> bool) -> Result<Frame> {
        self.trace_motion(width, height, settings, scene_at, progress)?;
        self.fetch()
    }
    /// [`Renderer::render_motion`] for [`Renderer::develop`].
    pub fn trace_motion(&mut self, width: u32, height: u32, settings: &RenderSettings, scene_at: &mut dyn FnMut(f32) -> Result<Arc<EvalScene>>, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let steps = settings.motion_blur_steps.clamp(1, settings.samples.max(1));
        // ink lines and ids come from the middle moment
        let middle = steps / 2;
        let (mut trace_ms, mut sync_ms) = (0.0, 0.0);
        let (mut all, mut seed) = (0, 0);
        for k in 0..steps {
            if !progress(k as f32 / steps as f32) {
                self.job = None;
                return Err(Error::other("cancelled"));
            }
            let scene = scene_at((k as f32 + 0.5) / steps as f32)?;
            let view = View { width, height, ..View::of(&scene)? };
            self.sync(&scene)?;
            sync_ms += self.sync_ms;
            if k == 0 {
                self.start(&view, settings, true)?;
                let p = &mut self.job.as_mut().unwrap().p;
                if p.mode == kt::MODE_TOON {
                    (p.mode, p.settings.flags) = (kt::MODE_TOON_FINE, (p.settings.flags | kt::SET_EVERY) & !(kt::SET_LINES | kt::SET_LAYERS));
                }
                all = self.job.as_ref().unwrap().samples;
                seed = self.job.as_ref().unwrap().p.settings.seed;
            } else {
                self.resume(&view, settings, all * k / steps, seed)?;
            }
            self.job.as_mut().unwrap().samples = all * (k + 1) / steps;
            while !self.advance(80.0)? {
                let j = self.job.as_ref().unwrap();
                if !progress((j.done as f32 / all.max(1) as f32).min(0.99)) {
                    self.job = None;
                    return Err(Error::other("cancelled"));
                }
            }
            let mut j = self.job.take().unwrap();
            if k == middle {
                self.guide(&mut j, self.guide_scale(settings))?;
            }
            trace_ms += j.trace_ms;
            self.job = Some(j);
        }
        let j = self.job.as_mut().unwrap();
        (j.guided, j.trace_ms, self.sync_ms) = (true, trace_ms, sync_ms);
        progress(1.0);
        Ok(())
    }

    /// Interactive use: start over (camera or scene changed) ...
    pub fn begin(&mut self, view: &View, settings: &RenderSettings) -> Result<()> {
        (self.other_denoiser, self.not_doubled) = (None, None);
        let first = |r: &mut Renderer| {
            if r.scene.traced && settings.engine == Engine::Toon {
                r.background(view, settings, false, &mut |_| true)?;
            }
            r.start(view, settings, false)
        };
        match first(self) {
            Err(e) if self.again_elsewhere(&e)? => first(self),
            r => r,
        }
    }
    /// ... then call this repeatedly: adds samples for about `budget_ms`, returns true when finished.
    /// The first step always gives a whole picture, if need be a coarse one.
    pub fn step(&mut self, budget_ms: f32) -> Result<bool> {
        self.advance(budget_ms)
    }
    /// The picture so far (denoised when `settings.use_denoising`). The buffers for ink lines are only
    /// filled when lines are on; `render` always fills them.
    pub fn current(&mut self) -> Result<Frame> {
        let mut j = self.job.take().ok_or_else(|| Error::other("call begin before current"))?;
        let r = if self.guide_scale(&j.settings) > 1 { self.lines(&mut j) } else { Ok(()) };
        let r = r.and_then(|_| self.collect(&mut j));
        self.job = Some(j);
        r
    }

    /// Everything in one go: sync, render from the scene camera, ink lines, post effects, 8 bit.
    pub fn picture(&mut self, scene: &EvalScene) -> Result<RgbaImage> {
        self.sync(scene)?;
        self.trace(&View::of(scene)?, &scene.scene.render, &mut |_| true)?;
        Ok(self.develop(&scene.scene, scene.frame)?.0)
    }

    // ------------------------------------------------------------ the picture in progress

    /// Can the AI draw this picture from one with a quarter of the pixels? `whole` pictures only.
    fn doubles(&mut self, view: &View, settings: &RenderSettings) -> bool {
        let (w, h) = (view.width, view.height);
        let fits = (w | h) & 1 == 0 && w.min(h) >= 128 && settings.use_denoising && settings.denoiser != Denoiser::Builtin && matches!(settings.engine, Engine::Path | Engine::Fast);
        if settings.upscale != Upscale::On || !fits {
            return false;
        }
        match self.device.can_double(w / 2, h / 2) {
            Ok(()) => true,
            // this computer or device does not have it
            Err(Error::Unsupported(_)) => false,
            Err(e) => {
                self.not_doubled = Some(format!("every pixel was traced, which is slower than upscaling: {e}"));
                false
            }
        }
    }
    fn start(&mut self, full: &View, settings: &RenderSettings, whole: bool) -> Result<()> {
        let mut p = self.params.ok_or_else(|| Error::other("call sync before rendering"))?;
        let (w, h) = (full.width, full.height);
        if w == 0 || h == 0 || w.max(h) > 32768 {
            return Err(Error::invalid(format!("cannot render {w}x{h} pixels; use 1 to 32768 on each side")));
        }
        let double = whole && self.doubles(full, settings);
        let view = &if double { halved(full) } else { full.clone() };
        let (w, h) = (view.width, view.height);
        let mut samples = plan(&mut p, view, settings, self.scene.frame, whole)?;
        if double {
            samples = fewer(&mut p, settings, samples);
        }
        if p.mode == kt::MODE_PATH {
            self.scene.measure(&mut *self.device, &mut p)?;
            self.params = self.params.map(|q| kt::Params { cells: p.cells, ..q });
        }
        self.allocate(w, h, p.settings.flags & kt::SET_CATCHERS != 0, double)?;
        if whole && p.mode == kt::MODE_TOON && self.guide_scale(settings) == 2 {
            self.allocate_guides(w, h, 2)?;
            p.settings.flags |= kt::SET_LINES;
        }
        let behind = self.back.as_ref().filter(|_| p.mode == kt::MODE_TOON && self.scene.traced).and_then(|b| self.film.at.get(&b.key).copied());
        if let Some(b) = behind {
            self.film.at.insert(LAYER, b);
            p.settings.flags = (p.settings.flags | kt::SET_LAYERS) & !kt::SET_CATCHERS;
        }
        self.point_to_film(&mut p);
        // can one pass be done in time for a first look?
        let pass_ms = self.pace * (w * h) as f32 * 1e-6;
        let coarse = if whole {
            1
        } else if self.pace == 0.0 {
            if self.device.kind() == Device::Cpu { 4 } else { 1 }
        } else {
            [1, 2, 4].into_iter().find(|c| pass_ms <= 25.0 * (c * c) as f32).unwrap_or(8)
        };
        self.job = Some(Job { p, settings: settings.clone(), view: view.clone(), full: full.clone(), samples, done: 0, row: 0, pass: 0, coarse, checked: 0, finished: false, trace_ms: 0.0, resolved: false, clean: None, guided: false, lines: None, drawing: None, ahead: false, whole });
        Ok(())
    }
    /// Go on in the same buffers after the scene has moved.
    fn resume(&mut self, full: &View, settings: &RenderSettings, done: u32, seed: u32) -> Result<()> {
        let mut p = self.params.ok_or_else(|| Error::other("call sync before rendering"))?;
        let view = &if self.film.double { halved(full) } else { full.clone() };
        let mut samples = plan(&mut p, view, settings, self.scene.frame, true)?;
        if self.film.double {
            samples = fewer(&mut p, settings, samples);
        }
        if p.mode == kt::MODE_PATH {
            self.scene.measure(&mut *self.device, &mut p)?;
            self.params = self.params.map(|q| kt::Params { cells: p.cells, ..q });
        }
        // the noise pattern goes on, it does not start again
        p.settings.seed = seed;
        if p.mode == kt::MODE_TOON {
            (p.mode, p.settings.flags) = (kt::MODE_TOON_FINE, p.settings.flags | kt::SET_EVERY);
        }
        if !self.film.catchers {
            // one that appears while the shutter is open has no buffers
            p.settings.flags &= !kt::SET_CATCHERS;
        }
        self.point_to_film(&mut p);
        self.job = Some(Job { p, settings: settings.clone(), view: view.clone(), full: full.clone(), samples, done, row: 0, pass: 0, coarse: 1, checked: done, finished: false, trace_ms: 0.0, resolved: false, clean: None, guided: false, lines: None, drawing: None, ahead: false, whole: true });
        Ok(())
    }

    /// Zeroed buffers for a new picture.
    fn allocate(&mut self, width: u32, height: u32, catchers: bool, double: bool) -> Result<()> {
        let n = width as usize * height as usize;
        let same = (self.film.width, self.film.height, self.film.catchers, self.film.double) == (width, height, catchers, double);
        if !same {
            // give back first: the new ones may only fit then
            for k in std::mem::take(&mut self.film).at.keys() {
                self.device.free(*k);
            }
        }
        let mut list = vec![COLOR, HALF, ALBEDO, NORMAL, MOTION];
        if catchers {
            list.extend([BEHIND, CAUGHT]);
        }
        if !same {
            list.extend([OUT_COLOR, OUT_ALBEDO, OUT_NORMAL, OUT_DENOISED, OUT_MOTION, OUT_COUNT]);
        }
        for k in list {
            let bytes = match k {
                OUT_MOTION => n * 8,
                OUT_COUNT => n.div_ceil(COUNT_BLOCK) * 16,
                OUT_DENOISED if double => n * 64,
                _ => n * 16,
            };
            match self.device.output(k, bytes) {
                Ok(a) => {
                    self.film.at.insert(k, a);
                }
                Err(e) => {
                    for k in std::mem::take(&mut self.film).at.keys() {
                        self.device.free(*k);
                    }
                    self.back = None;
                    return Err(Error::other(format!("{e}. A picture of {width}x{height} needs about {} MB on the device: render smaller, or set the device to CPU", n * 184 / 1_000_000)));
                }
            }
        }
        (self.film.width, self.film.height, self.film.catchers, self.film.double) = (width, height, catchers, double);
        Ok(())
    }
    fn point_to_film(&self, p: &mut kt::Params) {
        let at = |k: Key| self.film.at.get(&k).copied().unwrap_or(0) as *mut km::V4;
        p.film = kt::Film {
            color: at(COLOR), half: at(HALF), albedo: at(ALBEDO), normal: at(NORMAL), motion: at(MOTION), behind: at(BEHIND), caught: at(CAUGHT), out_color: at(OUT_COLOR), out_albedo: at(OUT_ALBEDO),
            out_normal: at(OUT_NORMAL), out_motion: at(OUT_MOTION).cast(), out_count: at(OUT_COUNT), guide_normal: at(GUIDE_NORMAL), guide_ids: at(GUIDE_IDS).cast(), guide_line: at(GUIDE_LINE),
            layer: at(LAYER), guide_scale: self.film.guide_scale.max(1), pad: 0,
        };
    }

    /// Trace for about `budget` milliseconds, in launches that are never dangerously long.
    fn advance(&mut self, budget: f32) -> Result<bool> {
        let mut j = self.job.take().ok_or_else(|| Error::other("call begin before step"))?;
        let r = self.trace_for(&mut j, budget);
        self.job = Some(j);
        r
    }
    fn trace_for(&mut self, j: &mut Job, budget: f32) -> Result<bool> {
        let start = Instant::now();
        let (w, h) = (j.view.width, j.view.height);
        let adaptive = j.settings.use_adaptive_sampling && j.settings.engine == Engine::Path;
        let drawn = j.p.mode == kt::MODE_TOON;
        while !j.finished {
            if j.coarse > 1 {
                // a small picture first, stretched over the whole view until the real one is there
                let t = Instant::now();
                (j.p.coarse, j.p.samples, j.p.y0) = (j.coarse, 1, 0);
                let (cw, ch) = (w.div_ceil(j.coarse), h.div_ceil(j.coarse));
                self.device.launch(&j.p, cw, ch)?;
                self.measure(ms(t), cw * ch);
                self.resolve(j)?;
                j.trace_ms += ms(t);
                (j.coarse, j.p.coarse) = (1, 1);
                self.allocate(w, h, self.film.catchers, self.film.double)?;
                self.point_to_film(&mut j.p);
                return Ok(false);
            }
            if drawn {
                return self.draw(j);
            }
            let first = !j.whole && j.done == 0;
            let left = budget - ms(start);
            // the viewport gets a whole picture from its first step
            if left <= 0.0 && !first {
                return Ok(false);
            }
            // ---- how much fits
            // (a whole picture is always worth a full launch: short ones do not fill the card)
            let goal = if j.whole { LONGEST_LAUNCH_MS } else { left.min(LONGEST_LAUNCH_MS).max(2.0) };
            let row_ms = self.pace * w as f32 * 1e-6;
            if j.row == 0 {
                // (whole pictures with few samples: with many, the launch waits for the pixel with the longest paths)
                let mut n = if self.pace > 0.0 { (goal / (row_ms * h as f32).max(1e-6)) as u32 } else { 1 };
                if adaptive {
                    // stop where the next look at the noise is due
                    n = n.min((j.checked + ADAPTIVE_STEP).saturating_sub(j.done));
                }
                j.pass = n.clamp(1, (j.samples - j.done).max(1));
            }
            // nothing known yet: a few rows tell
            let rows = if self.pace > 0.0 { (goal / (row_ms * j.pass as f32).max(1e-9)).min(1e6) as u32 } else { h.div_ceil(8) };
            // a pass that nearly fits should not leave a sliver behind
            let rows = rows.max(1).min(h - j.row);
            let rows = if (h - j.row - rows) * 6 < rows { h - j.row } else { rows };

            let t = Instant::now();
            (j.p.coarse, j.p.samples, j.p.y0) = (1, j.pass, j.row);
            self.device.launch(&j.p, w, rows)?;
            let took = ms(t);
            j.trace_ms += took;
            (j.resolved, j.clean) = (false, None);
            if j.checked == 0 {
                // later passes skip finished pixels and would look too fast
                self.measure(took, w * rows * j.pass);
            }
            j.row += rows;
            if j.row >= h {
                j.row = 0;
                j.done += j.pass;
                j.finished = j.done >= j.samples;
                if adaptive && !j.finished && j.done >= j.checked + ADAPTIVE_STEP {
                    j.checked = j.done;
                    self.whole_picture(j, kt::MODE_CONVERGE, w, h)?;
                    j.finished = self.count(j)?.2 >= w as u64 * h as u64;
                }
            }
        }
        Ok(true)
    }
    /// The anime engine: four samples everywhere, then more at edges, then even more where the lens blurs.
    /// Nothing gets better with time, so it is done in one go; cut in strips only for safety.
    fn draw(&mut self, j: &mut Job) -> Result<bool> {
        let (w, h) = (j.view.width, j.view.height);
        let start = Instant::now();
        let base = j.p;
        let pass = |me: &mut Self, mode: u32, samples: u32, share: f32| -> Result<()> {
            let mut p = kt::Params { mode, samples, coarse: 1, y0: 0, ..base };
            while p.y0 < h {
                // nothing known yet: a few rows tell
                let row_ms = me.pace * w as f32 * 1e-6 * samples as f32 * share;
                let rows = if me.pace > 0.0 { (LONGEST_LAUNCH_MS / row_ms.max(1e-9)).min(1e6) as u32 } else { h.div_ceil(8) };
                let rows = rows.clamp(1, h - p.y0);
                let t = Instant::now();
                me.device.launch(&p, w, rows)?;
                if mode == kt::MODE_TOON {
                    me.measure(ms(t), w * rows * samples);
                }
                p.y0 += rows;
            }
            Ok(())
        };
        pass(self, kt::MODE_TOON, genga_kernel::toon::GRID, 1.0)?;
        let grid = ms(start);
        j.guided = base.settings.flags & kt::SET_LINES != 0;
        if j.ahead {
            self.draw_ahead(j)?;
        }
        let lines = ms(start);
        self.whole_picture(j, kt::MODE_RESOLVE, w, h)?;
        // most pixels are left alone
        pass(self, kt::MODE_TOON_FINE, FINE, 0.5)?;
        if base.camera.aperture > 0.0 {
            for _ in 1..(j.settings.samples / FINE).clamp(1, 16) {
                pass(self, kt::MODE_TOON_FINE, FINE, 0.5)?;
            }
        }
        self.whole_picture(j, kt::MODE_RESOLVE, w, h)?;
        if base.settings.flags & kt::SET_LAYERS != 0 {
            self.whole_picture(j, kt::MODE_OVER, w, h)?;
        }
        (j.done, j.finished, j.resolved, j.clean) = (j.samples, true, true, None);
        j.trace_ms += ms(start) - (lines - grid);
        log::debug!("drawn: four samples {grid:.1} ms, edges {:.1}", ms(start) - lines);
        Ok(true)
    }
    /// The path-traced layer that shows between and behind what is drawn. Made anew only when something
    /// has changed since the last picture.
    fn background(&mut self, view: &View, settings: &RenderSettings, whole: bool, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let mut s = RenderSettings { engine: Engine::Path, ..settings.clone() };
        if !whole {
            s.samples = s.preview_samples.min(8);
        }
        // the camera stands still: the same noise in every frame, so nothing flickers
        let last = self.back.take();
        let stands = last.as_ref().is_some_and(|b| b.view.camera == view.camera && (b.view.width, b.view.height) == (view.width, view.height));
        if let Some(b) = last.filter(|b| stands && b.changes == self.scene.changes && b.settings == s && self.film.at.contains_key(&b.key)) {
            self.back = Some(Back { rays: 0, trace_ms: 0.0, denoise_ms: 0.0, ..b });
            return Ok(());
        }
        s.use_animated_seed = !stands && self.is_next_frame(view);
        self.start(view, &s, true)?;
        let bytes = view.width as usize * view.height as usize * 16;
        for k in [BACK, BACK_CLEAN] {
            let a = self.device.output(k, bytes)?;
            self.film.at.insert(k, a);
        }
        let p = &mut self.job.as_mut().unwrap().p;
        p.settings.flags |= kt::SET_LAYERS | kt::SET_RARE;
        p.film.out_color = self.film.at[&BACK] as _;
        while !self.advance(80.0)? {
            let j = self.job.as_ref().unwrap();
            if !progress((j.done as f32 / j.samples as f32).min(0.99)) {
                self.job = None;
                return Err(Error::other("cancelled"));
            }
        }
        let mut j = self.job.take().unwrap();
        self.resolve(&mut j)?;
        let (rays, ..) = self.count(&mut j)?;
        let t = Instant::now();
        let mut b = Back { changes: self.scene.changes, view: view.clone(), settings: RenderSettings { use_animated_seed: settings.use_animated_seed, ..s }, key: BACK, rays, trace_ms: j.trace_ms, denoise_ms: 0.0, denoiser: "" };
        if settings.use_denoising {
            let temporal = whole && j.settings.use_animated_seed;
            let job = DenoiseJob { width: view.width, height: view.height, color: BACK, albedo: OUT_ALBEDO, normal: OUT_NORMAL, flow: whole.then_some(OUT_MOTION), temporal, output: BACK_CLEAN, blend: 0.0, double: false };
            if self.optix_denoise(&job, settings.denoiser) {
                (b.key, b.denoiser) = (BACK_CLEAN, "OptiX");
            } else {
                self.lines(&mut j)?;
                let n = bytes / 16;
                let (mut color, mut albedo) = (vec![[0f32; 4]; n], vec![[0f32; 4]; n]);
                self.device.download(BACK, bytemuck::cast_slice_mut(&mut color))?;
                self.device.download(OUT_ALBEDO, bytemuck::cast_slice_mut(&mut albedo))?;
                let mut f = Frame { color, albedo: albedo.iter().map(|a| [a[0], a[1], a[2]]).collect(), ..j.lines.take().unwrap() };
                f.stats.samples = j.samples as f32;
                post::denoise(&mut f);
                self.film.at.insert(BACK, self.device.upload(BACK, bytemuck::cast_slice(&f.color))?);
                b.denoiser = "built-in";
            }
            b.denoise_ms = ms(t);
        }
        self.back = Some(b);
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn set_pace(&mut self, ms_per_million_samples: f32) {
        self.pace = ms_per_million_samples;
    }
    fn measure(&mut self, took: f32, samples: u32) {
        let now = took / (samples as f32 * 1e-6);
        // rise at once, sink slowly: better too short than too long
        self.pace = if self.pace == 0.0 || now > self.pace { now } else { self.pace * 0.6 + now * 0.4 }.max(1e-4);
    }
    /// One of the cheap passes over all pixels.
    fn whole_picture(&mut self, j: &mut Job, mode: u32, w: u32, h: u32) -> Result<()> {
        let p = kt::Params { mode, y0: 0, ..j.p };
        self.device.launch(&p, w, h)
    }
    fn resolve(&mut self, j: &mut Job) -> Result<()> {
        if !j.resolved {
            // before the first pass is through, the coarse picture stays up
            if j.done > 0 || j.p.coarse > 1 {
                self.whole_picture(j, kt::MODE_RESOLVE, j.view.width, j.view.height)?;
            }
            j.resolved = true;
        }
        Ok(())
    }
    /// Rays, samples and finished pixels so far.
    fn count(&mut self, j: &mut Job) -> Result<(u64, u64, u64)> {
        let blocks = (j.view.width as usize * j.view.height as usize).div_ceil(COUNT_BLOCK);
        self.whole_picture(j, kt::MODE_COUNT, blocks as u32, 1)?;
        let mut c = vec![[0f32; 4]; blocks];
        self.device.download(OUT_COUNT, bytemuck::cast_slice_mut(&mut c))?;
        let sum = |k: usize| c.iter().map(|c| c[k] as f64).sum::<f64>() as u64;
        Ok((sum(0), sum(1), sum(2)))
    }

    /// Normals, depth, ids and line colours of the surfaces in view, once per picture.
    fn lines(&mut self, j: &mut Job) -> Result<()> {
        if j.lines.is_none() {
            self.guide(j, self.guide_scale(&j.settings))?;
            let scale = self.film.guide_scale;
            let n = j.full.width as usize * j.full.height as usize * (scale * scale) as usize;
            let mut g = Guides { scale, normal: vec![[0.0; 4]; n], ids: vec![[0; 2]; n], line: vec![[0.0; 4]; n] };
            self.device.download(GUIDE_NORMAL, bytemuck::cast_slice_mut(&mut g.normal))?;
            self.device.download(GUIDE_IDS, bytemuck::cast_slice_mut(&mut g.ids))?;
            self.device.download(GUIDE_LINE, bytemuck::cast_slice_mut(&mut g.line))?;
            let mut f = Frame { width: j.full.width, height: j.full.height, pixel_size: j.full.pixel_size(), blur: j.full.blur(), ..Default::default() };
            g.put_into(&mut f, self.scene.line_color, self.scene.line_from_surface);
            j.lines = Some(f);
        }
        Ok(())
    }
    fn allocate_guides(&mut self, width: u32, height: u32, scale: u32) -> Result<()> {
        if self.film.guide_scale != scale || !self.film.at.contains_key(&GUIDE_LINE) {
            for (k, bytes) in [(GUIDE_NORMAL, 16), (GUIDE_IDS, 8), (GUIDE_LINE, 16)] {
                let a = self.device.output(k, width as usize * height as usize * (scale * scale) as usize * bytes)?;
                self.film.at.insert(k, a);
            }
            self.film.guide_scale = scale;
        }
        Ok(())
    }
    /// Trace them: `scale` rays across each pixel. They stay on the device.
    fn guide(&mut self, j: &mut Job, scale: u32) -> Result<()> {
        if !j.guided {
            let (w, h) = (j.full.width, j.full.height);
            self.allocate_guides(w, h, scale)?;
            self.point_to_film(&mut j.p);
            let mut p = kt::Params { mode: kt::MODE_GUIDES, coarse: 1, samples: scale * scale, y0: 0, width: w, height: h, ..j.p };
            // far cheaper than a pass of the path tracer, but on a big picture still worth cutting
            let rows = if self.device.kind() == Device::Cpu { h } else { (24_000_000 / (w * p.samples)).max(1) };
            while p.y0 < h {
                self.device.launch(&p, w, rows.min(h - p.y0))?;
                p.y0 += rows;
            }
            j.guided = true;
        }
        // (a picture with motion blur took them from another moment)
        self.point_to_film(&mut j.p);
        Ok(())
    }

    /// Find ink lines on the device and bring home what lies beside them.
    fn find_lines(&mut self, j: &mut Job, set: &LineSettings) -> Result<()> {
        let start = Instant::now();
        self.guide(j, self.guide_scale(&j.settings))?;
        log::debug!("line buffers {:.1} ms", ms(start));
        post::net(&mut *self.device, &kt::Params { width: j.full.width, height: j.full.height, ..j.p }, set, &j.full, &mut self.beside)
    }
    /// Let the processor draw the ink that [`Renderer::develop`] will ask for, if it does as the scene says.
    fn draw_ahead(&mut self, j: &mut Job) -> Result<()> {
        let Some(doc) = self.doc.clone().filter(|d| inked(d) && self.device.kind() != Device::Cpu) else { return Ok(()) };
        let start = Instant::now();
        self.find_lines(j, &doc.line)?;
        let (beside, frame, set) = (std::mem::take(&mut self.beside), self.scene.frame, doc.line.clone());
        let hand = std::thread::spawn(move || {
            let start = Instant::now();
            let ink = post::ink(&beside, &doc, frame);
            log::debug!("ink drawn in {:.1} ms", ms(start));
            (beside, ink)
        });
        j.drawing = Some(Drawing { set, frame, hand });
        log::debug!("ink lines found in {:.1} ms", ms(start));
        Ok(())
    }

    /// Average and denoise.
    fn clean(&mut self, j: &mut Job) -> Result<Clean> {
        if let Some(c) = &j.clean {
            return Ok(c.clone());
        }
        let (w, h) = (j.view.width, j.view.height);
        self.resolve(j)?;
        let (rays, samples, _) = self.count(j)?;
        let mut stats = Stats { device: self.device.name(), samples: samples as f32 / (w as f32 * h as f32), rays, sync_ms: self.sync_ms, trace_ms: j.trace_ms, ..Default::default() };
        let (start, set) = (Instant::now(), &j.settings);
        let wanted = set.use_denoising && matches!(set.engine, Engine::Path | Engine::Fast);
        let mut denoised = false;
        if wanted && set.denoiser != Denoiser::Builtin {
            let temporal = j.whole && self.is_next_frame(&j.view);
            let job = DenoiseJob { width: w, height: h, color: OUT_COLOR, albedo: OUT_ALBEDO, normal: OUT_NORMAL, flow: j.whole.then_some(OUT_MOTION), temporal, output: OUT_DENOISED, blend: 0.0, double: self.film.double };
            denoised = self.optix_denoise(&job, set.denoiser);
            stats.denoise_ms = ms(start);
        }
        if j.whole {
            self.last = Some((j.view.camera.clone(), self.scene.frame, w, h));
        }
        stats.denoiser = if denoised && self.film.double { "OptiX, upscaled" } else if denoised { "OptiX" } else if wanted { "built-in" } else { "" }.into();
        if let Some(b) = self.back.as_ref().filter(|_| j.p.settings.flags & kt::SET_LAYERS != 0) {
            stats.rays += b.rays;
            stats.trace_ms += b.trace_ms;
            stats.denoise_ms += b.denoise_ms;
            stats.denoiser = b.denoiser.into();
        }
        let c = Clean { key: if denoised { OUT_DENOISED } else { OUT_COLOR }, noisy: wanted && !denoised, stats };
        j.clean = Some(c.clone());
        Ok(c)
    }
    /// A missing denoiser must not cost the picture; `Stats::denoiser` always says which one it was.
    fn optix_denoise(&mut self, job: &DenoiseJob, wanted: Denoiser) -> bool {
        if wanted == Denoiser::Builtin {
            return false;
        }
        let done = self.device.denoise(job);
        let ok = matches!(done, Ok(true));
        self.other_denoiser = match done {
            // nobody asked for OptiX, and this computer or device does not have it
            Err(Error::Unsupported(_)) if wanted == Denoiser::Auto => None,
            Err(e) => Some(format!("the OptiX denoiser could not be used, the built-in one did the work: {e}")),
            Ok(_) => None,
        };
        ok
    }
    /// The finished light and the buffers around it, at home.
    fn collect(&mut self, j: &mut Job) -> Result<Frame> {
        let c = self.clean(j)?;
        if c.noisy {
            self.lines(j)?;
        }
        let double = self.film.double;
        let (w, n) = (j.view.width as usize, j.view.width as usize * j.view.height as usize);
        let inked = j.lines.is_some();
        let mut f = match j.lines.take() {
            Some(l) => l,
            None => Frame { width: j.full.width, height: j.full.height, aux_scale: 1, pixel_size: j.full.pixel_size(), ..Default::default() },
        };
        f.stats = c.stats;
        f.color = vec![[0.0; 4]; if c.key == OUT_DENOISED && double { n * 4 } else { n }];
        self.device.download(c.key, bytemuck::cast_slice_mut(&mut f.color))?;
        if f.color.len() == n && double {
            f.color = doubled(&f.color, w);
        }
        if j.whole || inked {
            let mut a = vec![[0f32; 4]; n];
            self.device.download(OUT_ALBEDO, bytemuck::cast_slice_mut(&mut a))?;
            let a = if double { doubled(&a, w) } else { a };
            f.albedo = a.par_iter().map(|a| [a[0], a[1], a[2]]).collect();
        }
        if j.whole {
            f.motion = vec![[0.0; 2]; n];
            self.device.download(OUT_MOTION, bytemuck::cast_slice_mut(&mut f.motion))?;
            if double {
                f.motion.par_iter_mut().for_each(|m| *m = m.map(|v| v * 2.0));
                f.motion = doubled(&f.motion, w);
            }
        }
        if c.noisy {
            let start = Instant::now();
            post::denoise(&mut f);
            f.stats.denoise_ms = ms(start);
        }
        Ok(f)
    }
    /// Does this picture follow the last one in a film?
    fn is_next_frame(&self, v: &View) -> bool {
        self.last.as_ref().is_some_and(|(c, frame, w, h)| {
            let step = self.scene.frame - frame;
            c.object == v.camera.object && (*w, *h) == (v.width, v.height) && step > 0.0 && step <= 2.0 && c.transform.abs_diff_eq(v.camera.prev_transform, 1e-3)
        })
    }
}

/// Buffers for ink lines, as the kernel writes them.
struct Guides {
    scale: u32,
    /// world normal, depth
    normal: Vec<[f32; 4]>,
    ids: Vec<[u32; 2]>,
    line: Vec<[f32; 4]>,
}
impl Guides {
    /// `from_surface`: share of the surface's own ink in the lines of materials without an opinion.
    fn put_into(self, f: &mut Frame, line_color: [f32; 4], from_surface: f32) {
        f.aux_scale = self.scale;
        f.normal = self.normal.par_iter().map(|n| [n[0], n[1], n[2]]).collect();
        f.depth = self.normal.par_iter().map(|n| n[3]).collect();
        f.instance_id = self.ids.par_iter().map(|i| i[0]).collect();
        f.material_id = self.ids.par_iter().map(|i| i[1]).collect();
        f.line = self.line;
        f.line.par_iter_mut().for_each(|l| *l = post::ink_color(*l, line_color, from_surface));
    }
}

/// Samples per pixel at the edges of a TOON picture.
const FINE: u32 = 16;
/// How much of the pixel filter stays when the AI doubles the picture.
const UPSCALED_FILTER: f32 = 0.67;
/// Samples between two looks for clean pixels.
const ADAPTIVE_STEP: u32 = 16;

/// The same picture with half the width and height.
fn halved(v: &View) -> View {
    View { width: v.width / 2, height: v.height / 2, ..v.clone() }
}
/// Twice as wide and high: every pixel becomes four.
fn doubled<T: Copy + Send + Sync>(a: &[T], width: usize) -> Vec<T> {
    let w = width * 2;
    (0..a.len() * 4).into_par_iter().map(|i| a[i / w / 2 * width + i % w / 2]).collect()
}
/// Settings for a picture that the AI will double; returns how many samples to take instead of `samples`.
fn fewer(p: &mut kt::Params, s: &RenderSettings, samples: u32) -> u32 {
    // textures as sharp as the finished picture needs them, and no blur over the neighbours
    p.camera.detail = 0.5;
    p.settings.filter_width = (s.filter_width * UPSCALED_FILTER).clamp(0.01, 10.0);
    let samples = if s.engine == Engine::Fast { samples } else { (samples / 8).max(samples.min(8)) };
    p.settings.log2_samples = samples.next_power_of_two().ilog2().min(16);
    samples
}

fn ms(t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1e3
}

/// Camera and settings in the kernel's terms; returns how many samples every pixel should get.
fn plan(p: &mut kt::Params, view: &View, s: &RenderSettings, frame: f32, whole: bool) -> Result<u32> {
    let c = &*view.camera.camera;
    let rigid = |t: &Affine3A| {
        let (_, r, t) = t.to_scale_rotation_translation();
        Affine3A::from_rotation_translation(r.normalize(), t)
    };
    let to_world = rigid(&view.camera.transform);
    if !to_world.is_finite() {
        return Err(Error::invalid(format!("the camera \"{}\" has a broken transform (scale 0 or not a number); set its scale to 1", view.camera.object)));
    }
    let before = Some(rigid(&view.camera.prev_transform)).filter(|t| t.is_finite()).unwrap_or(to_world);
    let half = c.half_extent(view.width, view.height).max(Vec2::splat(1e-6));
    let longest = 2.0 * half.max_element();
    let half = km::v2(half.x, half.y);
    let ortho = c.kind == CameraKind::Ortho;
    let fstop = c.dof.aperture_fstop.max(1e-3);
    p.camera = kt::Camera {
        to_world: m34(&to_world),
        previous: m34(&before.inverse()),
        to_camera: m34(&to_world.inverse()),
        half,
        previous_half: half,
        shift: km::v2(c.shift_x * longest, c.shift_y * longest),
        kind: match c.kind {
            CameraKind::Persp => kt::CAMERA_PERSP,
            CameraKind::Ortho => kt::CAMERA_ORTHO,
            CameraKind::Pano => kt::CAMERA_PANO,
        },
        blades: c.dof.aperture_blades,
        aperture: if c.dof.use_dof && c.kind != CameraKind::Pano { if ortho { 0.5 / fstop } else { c.lens * 0.5e-3 / fstop } } else { 0.0 },
        aperture_rotation: c.dof.aperture_rotation,
        aperture_ratio: c.dof.aperture_ratio.clamp(0.01, 100.0),
        focus: view.camera.focus_distance.max(1e-3),
        clip_start: c.clip_start.max(0.0),
        clip_end: c.clip_end.max(c.clip_start + 1e-3),
        detail: 1.0,
        pad: 0,
    };
    (p.width, p.height, p.x0, p.y0, p.coarse, p.samples) = (view.width, view.height, 0, 0, 1, 1);

    let fast = s.engine == Engine::Fast;
    p.mode = match s.engine {
        Engine::Path | Engine::Fast => kt::MODE_PATH,
        Engine::Toon => kt::MODE_TOON,
        Engine::Solid => kt::MODE_SOLID,
    };
    let few = |v: u32, most: u32| if fast { v.min(most) } else { v.min(1024) };
    let wanted = if whole { s.samples } else { s.preview_samples }.clamp(1, 65536);
    // one number of samples has to do for all engines: the others need far fewer than the path tracer
    let samples = match s.engine {
        Engine::Path => wanted,
        Engine::Fast => (wanted / if whole { 32 } else { 4 }).clamp(1, 16),
        Engine::Toon => FINE,
        Engine::Solid => 8,
    };
    let k = &mut p.settings;
    k.max_bounces = few(s.max_bounces, 4);
    k.diffuse_bounces = few(s.diffuse_bounces, 2);
    k.glossy_bounces = few(s.glossy_bounces, 2);
    k.transmission_bounces = few(s.transmission_bounces, 6);
    k.transparent_bounces = s.transparent_max_bounces.min(1024);
    k.volume_bounces = few(s.volume_bounces, 1);
    k.clamp_direct = s.sample_clamp_direct.max(0.0);
    k.clamp_indirect = if fast { if s.sample_clamp_indirect > 0.0 { s.sample_clamp_indirect.min(4.0) } else { 4.0 } } else { s.sample_clamp_indirect.max(0.0) };
    k.blur_glossy = s.blur_glossy.clamp(0.0, 2.0);
    k.filter_width = s.filter_width.clamp(0.01, 10.0);
    let moving = if s.use_animated_seed { (frame * 1000.0).round() as i64 as u32 } else { 0 };
    k.seed = genga_kernel::sampling::hash2(s.seed, moving);
    k.log2_samples = samples.next_power_of_two().ilog2().min(16);
    k.adaptive_threshold = s.adaptive_threshold.max(1e-4);
    k.adaptive_min = ADAPTIVE_STEP;
    k.walk_steps = if fast { 32 } else { 256 };
    let flag = |b: bool, f: u32| if b { f } else { 0 };
    k.flags |= flag(s.film_transparent, kt::SET_TRANSPARENT_FILM) | flag(!s.use_caustics, kt::SET_NO_CAUSTICS) | flag(fast, kt::SET_FAST) | flag(s.engine == Engine::Solid, kt::SET_CAVITY) | flag(s.engine == Engine::Toon, kt::SET_DRAWN);
    Ok(samples)
}
