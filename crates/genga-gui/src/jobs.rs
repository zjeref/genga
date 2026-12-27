//! Stills and films, rendered on the worker while the window stays usable.

use crate::{app::MessageKind, *};
use image::RgbaImage;
use genga_core::{Doc, RenderSettings, Scene};
use genga_ops::Session;
use genga_render::{Frame, Renderer, View};
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Instant};

pub const SLOTS: usize = 8;

/// A rendered picture, finished or on the way.
pub struct Shot {
    /// scene-linear, with depth, normals...
    pub frame: Arc<Frame>,
    /// ready to look at
    pub picture: RgbaImage,
    /// the settings it was made with
    pub scene: Arc<Scene>,
    pub frame_no: f32,
    pub seconds: f32,
    pub samples: f32,
    pub of: u32,
    pub done: bool,
}
#[derive(Default)]
pub struct Jobs {
    /// pictures to compare; `slot` is the one shown and rendered into
    pub slots: [Option<Arc<Shot>>; SLOTS],
    pub slot: usize,
    running: Vec<Job>,
}
struct Job {
    what: String,
    /// slot of a still
    slot: Option<usize>,
    path: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
    news: Arc<Mutex<News>>,
    since: Instant,
}
/// What the worker leaves for the window.
#[derive(Default)]
struct News {
    done: f32,
    text: String,
    shot: Option<Shot>,
    end: Option<Result<String>>,
}
/// For the status bar.
pub struct Info {
    pub what: String,
    /// 0..1
    pub done: f32,
    /// a job that an agent has started: its number
    pub agent: Option<u64>,
}
impl Jobs {
    pub fn running(&self) -> bool {
        !self.running.is_empty()
    }
    pub fn list(&self) -> Vec<Info> {
        self.running.iter().map(|j| {
            let n = j.news.lock().unwrap();
            let left = j.since.elapsed().as_secs_f32() * (1.0 - n.done) / n.done.max(1e-3);
            let left = if n.done > 0.03 && j.since.elapsed().as_secs() > 2 { format!(", {} left", time(left)) } else { String::new() };
            Info { what: format!("{}{}{left}", j.what, if n.text.is_empty() { String::new() } else { format!(": {}", n.text) }), done: n.done, agent: None }
        }).collect()
    }
    /// Is the picture in this slot being rendered?
    pub fn rendering(&self, slot: usize) -> bool {
        self.running.iter().any(|j| j.slot == Some(slot))
    }
    /// The picture that is shown.
    pub fn shot(&self) -> Option<&Arc<Shot>> {
        self.slots[self.slot].as_ref()
    }
}

/// "0.8 s", "2:05", "1:02:05"
pub fn time(s: f32) -> String {
    let n = s.round() as u64;
    match n {
        _ if s < 0.095 => format!("{:.0} ms", s * 1e3),
        _ if s < 10.0 => format!("{s:.1} s"),
        0..60 => format!("{n} s"),
        60..3600 => format!("{}:{:02} min", n / 60, n % 60),
        _ => format!("{}:{:02} h", n / 3600, n / 60 % 60),
    }
}

/// Everything the render thread needs for a still.
struct Still {
    scene: Arc<genga_core::EvalScene>,
    doc: Doc,
    view: View,
    settings: RenderSettings,
}
impl Still {
    fn run(self, r: &mut Renderer, news: &Mutex<News>, cancel: &AtomicBool, ctx: &egui::Context) -> Result<String> {
        let start = Instant::now();
        let mut overlay = genga_video::Overlay::default();
        let frame_no = self.doc.scene.frame_current;
        let mut shot = |f: Frame, done: bool| {
            let mut picture = genga_render::post::finish(f.clone(), &self.scene.scene, frame_no);
            // titles and subtitles of the film edit
            overlay.draw(&mut picture, &self.doc, frame_no);
            let s = Shot { samples: f.stats.samples, of: self.settings.samples as u32, frame: Arc::new(f), picture, scene: self.doc.scene.clone(), frame_no, seconds: start.elapsed().as_secs_f32(), done };
            let mut n = news.lock().unwrap();
            n.done = if done { 1.0 } else { (s.samples / s.of.max(1) as f32).min(0.99) };
            n.shot = Some(s);
            drop(n);
            ctx.request_repaint();
        };
        news.lock().unwrap().text = "loading the scene".into();
        r.sync(&self.scene)?;
        news.lock().unwrap().text.clear();
        r.begin(&self.view, &self.settings)?;
        // often at first, then rarely: each look at the picture costs a little
        let mut wait = 0.12;
        let mut last = Instant::now();
        loop {
            let done = r.step(40.0)?;
            let stop = cancel.load(Ordering::Relaxed);
            if done || stop || last.elapsed().as_secs_f32() > wait {
                match r.current() {
                    Ok(f) => shot(f, done || stop),
                    // a renderer without refining pictures
                    Err(genga_core::Error::Unsupported(_)) => {
                        let f = r.render(&self.view, &self.settings, &mut |p| {
                            news.lock().unwrap().done = p;
                            !cancel.load(Ordering::Relaxed)
                        })?;
                        shot(f, true);
                        return Ok(format!("Rendered in {}", time(start.elapsed().as_secs_f32())));
                    }
                    Err(e) => return Err(e),
                }
                wait = (wait * 1.5f32).min(2.0);
                last = Instant::now();
            }
            if stop {
                return Ok("Stopped: the picture is as far as it got".into());
            }
            if done {
                return Ok(format!("Rendered in {}", time(start.elapsed().as_secs_f32())));
            }
        }
    }
}

impl App {
    /// Pictures and progress from the render thread.
    pub(crate) fn jobs_news(&mut self) {
        let mut ended = vec![];
        for (i, j) in self.jobs.running.iter().enumerate() {
            let mut n = j.news.lock().unwrap();
            if let (Some(s), Some(slot)) = (n.shot.take(), j.slot) {
                self.jobs.slots[slot] = Some(Arc::new(s));
            }
            if let Some(e) = n.end.take() {
                ended.push((i, e, j.path.clone(), j.cancel.load(Ordering::Relaxed)));
            }
        }
        for (i, e, path, cancelled) in ended.into_iter().rev() {
            self.jobs.running.remove(i);
            match (e, path) {
                (Ok(t), Some(p)) => self.say_open(t, "Open", p),
                (Ok(t), None) => self.say(MessageKind::Info, t),
                (Err(_), _) if cancelled => self.say(MessageKind::Info, "Stopped"),
                (Err(e), _) => self.say(MessageKind::Error, format!("Rendering failed: {e}")),
            }
        }
        if self.jobs.running() {
            self.egui.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(e) = self.worker.take_error() {
            self.say(MessageKind::Error, format!("The graphics card: {e}"));
        }
    }
    fn start_job(&mut self, what: String, slot: Option<usize>, path: Option<PathBuf>, job: impl FnOnce(&mut Option<Renderer>, &Arc<Mutex<News>>, &Arc<AtomicBool>, &egui::Context) -> Result<String> + Send + 'static) {
        let (news, cancel) = (Arc::new(Mutex::new(News::default())), Arc::new(AtomicBool::new(false)));
        self.jobs.running.push(Job { what, slot, path, cancel: cancel.clone(), news: news.clone(), since: Instant::now() });
        let ctx = self.egui.clone();
        self.worker.start(ctx.clone());
        self.worker.lend(move |r| {
            /// Tells the window that it is over, even after a panic.
            struct End(Arc<Mutex<News>>, Option<Result<String>>, egui::Context);
            impl Drop for End {
                fn drop(&mut self) {
                    let e = self.1.take().unwrap_or_else(|| Err(Error::other("an unexpected error; the details are in the terminal")));
                    self.0.lock().unwrap_or_else(|e| e.into_inner()).end = Some(e);
                    self.2.request_repaint();
                }
            }
            let mut end = End(news.clone(), None, ctx.clone());
            end.1 = Some(if cancel.load(Ordering::Relaxed) { Err(Error::other("cancelled")) } else { job(r, &news, &cancel, &ctx) });
        });
    }
    /// F12: the scene's camera, into the current slot of the image viewer.
    pub fn render_image(&mut self) {
        self.finish_edit();
        if self.jobs.running.iter().any(|j| j.slot.is_some()) {
            return self.say(MessageKind::Info, "A picture is being rendered. Esc stops it");
        }
        let ready = {
            let s = self.session.picture();
            View::of(&s).map(|v| (s, v))
        };
        let (scene, view) = match ready {
            Ok(v) => v,
            Err(_) if self.session.doc.scene.camera.is_none() => return self.say(MessageKind::Error, "The scene has no camera. Add one with Add > Camera, or choose one in the Scene tab"),
            Err(e) => return self.say(MessageKind::Error, format!("The scene cannot be rendered: {e}")),
        };
        self.playing = None;
        self.view_render();
        let doc = self.session.doc.clone();
        let mut settings = doc.scene.render.clone();
        // the whole number of samples, while the picture can be watched
        settings.preview_samples = settings.samples;
        let slot = self.jobs.slot;
        let still = Still { scene, doc, view, settings };
        self.start_job("Rendering".into(), Some(slot), None, move |r, news, cancel, ctx| {
            let r = r.as_mut().ok_or_else(|| Error::other("no graphics card or processor to render with was found"))?;
            still.run(r, news, cancel, ctx)
        });
    }
    /// Ctrl+F12: the frame range as a video in the output folder.
    pub fn render_film(&mut self) {
        self.finish_edit();
        if !self.has_op("film.render") {
            return self.say(MessageKind::Warning, "This build cannot render films (the operator film.render is missing)");
        }
        if self.jobs.running.iter().any(|j| j.path.is_some()) {
            return self.say(MessageKind::Info, "A film is being rendered already");
        }
        if self.session.doc.scene.camera.is_none() {
            return self.say(MessageKind::Error, "The scene has no camera. Add one with Add > Camera, or choose one in the Scene tab");
        }
        let path = self.film_path();
        if let Some(Err(e)) = path.parent().map(std::fs::create_dir_all) {
            return self.say(MessageKind::Error, format!("The output folder cannot be made: {}: {e}", path.display()));
        }
        self.playing = None;
        let doc = self.session.doc.clone();
        let p = path.clone();
        self.start_job(format!("Film {}", files::name_of(&path)), None, Some(path), move |r, news, cancel, ctx| {
            let start = Instant::now();
            let mut s = Session::with(doc);
            if let Some(r) = r.take() {
                s.give_renderer(r);
            }
            let (news, cancel, ctx) = (news.clone(), cancel.clone(), ctx.clone());
            s.on_progress = Some(Box::new(move |done, what| {
                let mut n = news.lock().unwrap();
                (n.done, n.text) = (done, what.into());
                drop(n);
                ctx.request_repaint();
                !cancel.load(Ordering::Relaxed)
            }));
            let out = s.call("film.render", json!({ "path": p }));
            s.on_progress = None;
            *r = s.take_renderer();
            out.map(|_| format!("Film finished in {}: {}", time(start.elapsed().as_secs_f32()), files::name_of(&p)))
        });
        self.say(MessageKind::Info, "Rendering the film. You can go on working; the status bar shows how far it is");
    }
    /// A new file name in the output folder.
    fn film_path(&self) -> PathBuf {
        let d = &self.session.doc;
        let out = d.resolve_path(&d.scene.render.filepath);
        // "renders/" is a folder, "renders/film.mp4" a file
        if let Some(e) = out.extension().and_then(|e| e.to_str()) {
            if ["mp4", "webm", "gif", "mkv", "mov"].contains(&&*e.to_lowercase()) {
                return out;
            }
        }
        let stem = d.path.as_ref().and_then(|p| Path::new(p).file_stem()).map_or("film".into(), |s| s.to_string_lossy().into_owned());
        (1..).map(|i| out.join(if i == 1 { format!("{stem}.mp4") } else { format!("{stem}-{i}.mp4") })).find(|p| !p.exists()).unwrap()
    }
    /// Show the image viewer.
    pub fn view_render(&mut self) {
        let id = self.layout.reveal(EditorKind::Image);
        if let Some(a) = self.layout.area_mut(id) {
            a.editor.load(&json!({ "source": "render" }));
        }
    }
    /// Stop stills and films. A still keeps what it has.
    pub fn cancel_jobs(&mut self) {
        for j in &self.jobs.running {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }
    /// Save the rendered picture: 8 bits as png, jpg, webp..., all light values as exr or hdr.
    pub(crate) fn save_picture(&mut self, p: &Path) {
        let Some(s) = self.jobs.shot().cloned() else { return self.say(MessageKind::Info, "There is no picture yet: press F12") };
        let r = match files::extension(p).as_str() {
            "exr" => {
                let px: Vec<f32> = s.frame.color.iter().flatten().copied().collect();
                image::Rgba32FImage::from_raw(s.frame.width, s.frame.height, px).ok_or(()).map(|i| i.save(p))
            }
            "hdr" => {
                let px: Vec<f32> = s.frame.color.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
                image::Rgb32FImage::from_raw(s.frame.width, s.frame.height, px).ok_or(()).map(|i| i.save(p))
            }
            "jpg" | "jpeg" => std::fs::File::create(p).map(|f| image::DynamicImage::from(s.picture.clone()).to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 95))).map_err(|_| ()),
            _ => Ok(s.picture.save(p)),
        };
        match r {
            Ok(Ok(())) => self.say_open(format!("Saved {}", files::name_of(p)), "Open", p.into()),
            Ok(Err(e)) => self.say(MessageKind::Error, format!("{}: {e}", p.display())),
            Err(()) => self.say(MessageKind::Error, format!("{} cannot be written", p.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times() {
        assert_eq!([0.84, 12.4, 125.0, 3725.0].map(super::time), ["0.8 s", "12 s", "2:05 min", "1:02 h"]);
    }
}
