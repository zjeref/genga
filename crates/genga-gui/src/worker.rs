//! The render thread. It owns the only `Renderer` of the window: one copy of the scene in graphics
//! memory, shared by viewports, stills and films.

use genga_core::*;
use genga_render::{Renderer, View};
use std::sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, Ordering}};

#[derive(Default)]
pub struct Worker {
    shared: Arc<Shared>,
    started: bool,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    quit: AtomicBool,
}
#[derive(Default)]
struct State {
    /// per viewport: what to show next, newest only
    wanted: IndexMap<u64, Wanted>,
    pictures: IndexMap<u64, Picture>,
    /// what each viewport asked for last
    asked: IndexMap<u64, Wanted>,
    jobs: Vec<Job>,
    error: Option<String>,
    device: Option<String>,
}
#[derive(Clone)]
pub struct Wanted {
    pub scene: Arc<EvalScene>,
    pub view: View,
    pub settings: RenderSettings,
}
/// The newest picture of a viewport.
#[derive(Clone)]
pub struct Picture {
    /// ready for the screen: look, ink lines, grain
    pub image: Arc<image::RgbaImage>,
    /// goes up with every new picture
    pub serial: u64,
    /// no more samples to come
    pub done: bool,
}
type Job = Box<dyn FnOnce(&mut Option<Renderer>) + Send>;

impl Worker {
    pub fn start(&mut self, ctx: egui::Context) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let shared = self.shared.clone();
        std::thread::Builder::new().name("render".into()).spawn(move || work(shared, ctx)).expect("start the render thread");
    }
    /// Show this in viewport `id`. Calling it again replaces what was asked before.
    pub fn show(&self, id: u64, w: Wanted) {
        let mut s = self.shared.state.lock().unwrap();
        s.asked.insert(id, w.clone());
        s.wanted.insert(id, w);
        drop(s);
        self.shared.wake.notify_one();
    }
    /// What a viewport shows, to take a picture of the same.
    pub fn asked(&self, id: u64) -> Option<Wanted> {
        self.shared.state.lock().unwrap().asked.get(&id).cloned()
    }
    pub fn picture(&self, id: u64) -> Option<Picture> {
        self.shared.state.lock().unwrap().pictures.get(&id).cloned()
    }
    /// The viewport is gone or shows something else.
    pub fn forget(&self, id: u64) {
        let mut s = self.shared.state.lock().unwrap();
        s.wanted.shift_remove(&id);
        s.pictures.shift_remove(&id);
        s.asked.shift_remove(&id);
    }
    /// Use the renderer for something long (a still, a film). Viewports wait meanwhile.
    pub fn run(&self, job: impl FnOnce(&mut Renderer) + Send + 'static) {
        self.lend(|r| r.as_mut().map_or((), job));
    }
    /// The same for work that needs to own the renderer, such as a session of its own
    /// (`give_renderer`, `take_renderer`). It is there when the job starts; put it back at the end.
    pub fn lend(&self, job: impl FnOnce(&mut Option<Renderer>) + Send + 'static) {
        self.shared.state.lock().unwrap().jobs.push(Box::new(job));
        self.shared.wake.notify_one();
    }
    /// Name of the graphics card, once something was drawn.
    pub fn device(&self) -> Option<String> {
        self.shared.state.lock().unwrap().device.clone()
    }
    pub fn take_error(&self) -> Option<String> {
        self.shared.state.lock().unwrap().error.take()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        self.shared.wake.notify_one();
    }
}

fn work(shared: Arc<Shared>, ctx: egui::Context) {
    let fail = |e: Error| {
        shared.state.lock().unwrap().error = Some(e.to_string());
        ctx.request_repaint();
    };
    let mut renderer: Option<Renderer> = None;
    // the viewport being refined, and its picture count
    let mut current: Option<(u64, Arc<EvalScene>)> = None;
    let mut serial = 0;
    // The first start after an update takes up to a minute, because the graphics driver compiles our
    // code. Until then the processor draws; this is the engine we wait for.
    let mut waiting: Option<Engine> = None;
    loop {
        if waiting.is_some_and(|e| genga_render::prepare(Device::Auto, e).unwrap_or(true)) {
            (waiting, renderer, current) = (None, None, None);
            let mut s = shared.state.lock().unwrap();
            for (id, w) in s.asked.clone() {
                s.wanted.entry(id).or_insert(w);
            }
        }
        let (job, wanted) = {
            let mut s = shared.state.lock().unwrap();
            while s.jobs.is_empty() && s.wanted.is_empty() && current.is_none() && !shared.quit.load(Ordering::Relaxed) {
                if waiting.is_some() {
                    s = shared.wake.wait_timeout(s, std::time::Duration::from_millis(300)).unwrap().0;
                    break;
                }
                s = shared.wake.wait(s).unwrap();
            }
            if shared.quit.load(Ordering::Relaxed) {
                return;
            }
            let job = (!s.jobs.is_empty()).then(|| s.jobs.remove(0));
            (job, s.wanted.shift_remove_index(0))
        };
        // stills and films are worth waiting for
        if job.is_some() && waiting.take().is_some() {
            renderer = None;
        }
        if let (None, Some(w), None) = (&job, &wanted, waiting)
            && genga_render::prepare(Device::Auto, w.1.settings.engine).is_ok_and(|ready| !ready)
        {
            (waiting, renderer) = (Some(w.1.settings.engine), None);
        }
        if renderer.is_none() {
            match Renderer::new(if waiting.is_some() { Device::Cpu } else { Device::Auto }) {
                Ok(r) => {
                    let name = if waiting.is_some() { "Processor, until the graphics card is ready".into() } else { r.device_name() };
                    shared.state.lock().unwrap().device = Some(name);
                    renderer = Some(r);
                }
                // jobs are still called, with nothing to draw on: they report it to who asked
                Err(e) => fail(e),
            }
        }
        if let Some(j) = job {
            // one bad job must not end all drawing
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| j(&mut renderer))).is_err() {
                fail(Error::other("rendering failed unexpectedly; the details are in the terminal"));
                renderer = None;
            }
            current = None;
            ctx.request_repaint();
        }
        let Some(r) = &mut renderer else {
            current = None;
            continue;
        };
        if let Some((id, w)) = wanted {
            match r.sync(&w.scene).and_then(|_| r.begin(&w.view, &w.settings)) {
                Ok(()) => current = Some((id, w.scene)),
                Err(e) => {
                    fail(e);
                    current = None;
                }
            }
        }
        if let Some((id, scene)) = current.clone() {
            match r.step(16.0).and_then(|done| Ok((done, r.develop(&scene.scene, scene.frame)?.0))) {
                Ok((done, image)) => {
                    serial += 1;
                    shared.state.lock().unwrap().pictures.insert(id, Picture { image: Arc::new(image), serial, done });
                    ctx.request_repaint();
                    if done {
                        current = None;
                    }
                }
                Err(e) => {
                    fail(e);
                    current = None;
                }
            }
        }
    }
}
