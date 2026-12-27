//! State shared by all editors.

use crate::{dialogs::Dialog, keymap::Keymap, layout::Layout, prefs::Prefs, propedit::Blocks, worker::Worker, *};
use genga_core::{Doc, Kind, Mode};
use genga_ops::Session;
use std::{collections::VecDeque, path::PathBuf, time::Instant};

pub struct App {
    /// The open document. Change it with [`App::run`] or [`App::edit`].
    pub session: Session,
    pub layout: Layout,
    /// Renders for viewports, stills and films on its own thread.
    pub worker: Worker,
    pub playing: Option<Playing>,
    /// Play only these frames.
    pub preview: Option<(f32, f32)>,
    /// Newest last.
    pub messages: VecDeque<Message>,
    pub prefs: Prefs,
    pub keymap: Keymap,
    /// Commands for editors ([`keymap::Run::Editor`]), handed over once everything is drawn.
    pub commands: Vec<&'static str>,
    /// The dialog in front of the window.
    pub dialog: Option<Dialog>,
    /// The editor being drawn right now: the number of its area. Stays the same while it lives.
    pub area: u64,
    /// Stills and films being rendered, and the pictures they made.
    pub jobs: jobs::Jobs,
    /// The link to agents such as Claude Code.
    pub agent: agent::Link,
    /// Assets on their way.
    pub makings: making::Makings,
    /// Counts the changes that did not come from the person at the window; 3D views follow them.
    pub news: u64,
    pub sound: crate::sound::Player,
    /// Counts the documents opened in this window.
    pub documents: u64,
    /// the conversation with the assistant
    pub assistant: editors::assistant::Chat,
    /// what the history panel waits for
    pub past: editors::history::Past,
    /// One Python for the console, scripts and agents: variables live on.
    pub python: genga_py::Python,
    pub(crate) scripts: editors::python::Scripts,
    /// Operators that ran, oldest first.
    pub log: VecDeque<Entry>,
    pub blocks: Blocks,
    /// The box in the corner that adjusts the last operation.
    pub adjust: Option<forms::Form>,
    pub files: files::Keeper,
    /// While a drag is going on: its label and the document before it began.
    drag: Option<(String, Doc)>,
    stats: (usize, Stats, std::collections::HashMap<usize, usize>),
    pub egui: egui::Context,
}
/// Playback runs by the clock: frames are skipped when the scene is too slow.
#[derive(Clone, Copy)]
pub struct Playing {
    pub since: Instant,
    pub from_frame: f32,
    pub backwards: bool,
}
#[derive(Clone, Debug)]
pub struct Message {
    pub text: String,
    pub kind: MessageKind,
    pub at: Instant,
    /// a button: its text and what it opens
    pub action: Option<(String, PathBuf)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Warning,
    Error,
}
/// Numbers for the status bar.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub objects: usize,
    pub selected: usize,
    pub vertices: usize,
    pub triangles: usize,
    /// of the whole program
    pub memory: u64,
    pub device: Option<String>,
}
/// One operator that ran.
#[derive(Clone, Debug)]
pub struct Entry {
    pub op: String,
    pub params: Value,
    /// "You", or the agent
    pub who: String,
    pub error: Option<String>,
    pub at: Instant,
    /// counts up
    pub id: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    First,
    Last,
    /// so many frames on
    Frame(i32),
    /// so many keys of the selection on
    Key(i32),
}

impl App {
    /// A window with default preferences that writes nothing to the user's folders. [`crate::run`]
    /// loads the real ones.
    pub fn new(mut session: Session) -> App {
        session.who = "window".into();
        session.window = Some(None);
        let prefs = Prefs::default();
        App {
            session,
            layout: Layout::default(),
            worker: Worker::default(),
            playing: None,
            preview: None,
            messages: VecDeque::new(),
            keymap: Keymap::new(&prefs.keys),
            prefs,
            commands: vec![],
            dialog: None,
            area: 0,
            jobs: Default::default(),
            agent: Default::default(),
            makings: Default::default(),
            news: 0,
            sound: Default::default(),
            documents: 0,
            assistant: Default::default(),
            past: Default::default(),
            python: genga_py::Python::new(),
            scripts: Default::default(),
            log: VecDeque::new(),
            blocks: Default::default(),
            adjust: None,
            files: Default::default(),
            drag: None,
            stats: Default::default(),
            egui: egui::Context::default(),
        }
    }
    /// Use the preferences and the saved layout in this folder.
    pub fn with_home(mut self, home: PathBuf) -> App {
        self.prefs = Prefs::load(home);
        self.keymap = Keymap::new(&self.prefs.keys);
        self.layout = Layout::load(&self.prefs);
        self
    }
    /// Connect to a window (or a test harness).
    pub fn attach(&mut self, cc: &eframe::CreationContext<'_>) {
        self.egui = cc.egui_ctx.clone();
        if let Some(rs) = &cc.wgpu_render_state {
            viewport::gpu::install(rs);
        }
        theme::apply(&cc.egui_ctx);
        flat::prepare(cc);
        theme::tooltips(&cc.egui_ctx, self.prefs.tooltips);
        widgets::set_folds(&cc.egui_ctx, &self.prefs.folds);
        self.set_scale(self.prefs.scale);
        self.worker.start(cc.egui_ctx.clone());
    }

    /// Run an operator as one undo step. Errors and warnings appear as messages; `None` = failed.
    pub fn run(&mut self, op: &str, params: Value) -> Option<Value> {
        self.finish_edit();
        let r = self.session.call(op, params.clone());
        self.note(op, params, "You", r.as_ref().err().map(|e| e.to_string()));
        match r {
            Ok(r) => {
                r.warnings.into_iter().for_each(|w| self.say(MessageKind::Warning, w));
                self.adjust = self.prefs.adjust_box.then(|| forms::Form::adjust(&self.session)).flatten();
                self.egui.request_repaint();
                Some(r.result)
            }
            Err(e) => {
                self.say(MessageKind::Error, e.to_string());
                None
            }
        }
    }
    /// Is this operator in this build? For menus that offer what other parts bring.
    pub fn has_op(&self, op: &str) -> bool {
        genga_ops::registry().get(op).is_ok()
    }
    /// Remember an operator for the log.
    pub fn note(&mut self, op: &str, params: Value, who: &str, error: Option<String>) {
        let id = self.log.back().map_or(0, |e| e.id + 1);
        self.log.push_back(Entry { op: op.into(), params, who: who.into(), error, at: Instant::now(), id });
        if self.log.len() > 1000 {
            self.log.pop_front();
        }
    }
    /// Change the document while something is being dragged or typed. Call it every frame with the
    /// same label; the first call remembers the old state and [`App::finish_edit`] (called by
    /// itself when the mouse button is up) makes one undo step.
    pub fn edit<R>(&mut self, label: &str, f: impl FnOnce(&mut Doc) -> R) -> R {
        if self.drag.as_ref().is_none_or(|d| d.0 != label) {
            self.finish_edit();
            self.adjust = None;
            self.drag = Some((label.into(), self.session.doc.clone()));
        }
        self.egui.request_repaint();
        f(&mut self.session.doc)
    }
    pub fn finish_edit(&mut self) {
        if let Some((label, before)) = self.drag.take() {
            self.session.push_undo(&label, before);
        }
    }
    /// Put everything back as it was before the drag (Escape, right mouse button).
    pub fn cancel_edit(&mut self) {
        if let Some((_, before)) = self.drag.take() {
            self.session.doc = before;
        }
    }
    pub fn editing(&self) -> bool {
        self.drag.is_some()
    }
    /// The document as it was before the running drag: the base for relative changes.
    pub fn before_edit(&self) -> &Doc {
        self.drag.as_ref().map_or(&self.session.doc, |d| &d.1)
    }

    pub fn say(&mut self, kind: MessageKind, text: impl Into<String>) {
        // some errors of the core lack the full stop
        let text = text.into().replace(" not found Available:", " not found. Available:");
        self.tell(Message { text, kind, at: Instant::now(), action: None });
    }
    /// A message with a button that opens a file or folder.
    pub fn say_open(&mut self, text: impl Into<String>, button: &str, path: PathBuf) {
        self.tell(Message { text: text.into(), kind: MessageKind::Info, at: Instant::now(), action: Some((button.into(), path)) });
    }
    fn tell(&mut self, m: Message) {
        // the same thing again only stays longer
        if let Some(l) = self.messages.back_mut().filter(|l| l.text == m.text) {
            l.at = m.at;
        } else {
            self.messages.push_back(m);
        }
        if self.messages.len() > 500 {
            self.messages.pop_front();
        }
        self.egui.request_repaint();
    }

    // ---------------------------------------------------------------- history

    pub fn undo(&mut self) {
        // while dragging, Ctrl+Z takes back the drag
        if self.editing() {
            self.cancel_edit();
            return;
        }
        self.adjust = None;
        match self.session.undo() {
            Some(l) => log::info!("undo {l}"),
            None => self.say(MessageKind::Info, "Nothing to undo"),
        }
        self.egui.request_repaint();
    }
    pub fn redo(&mut self) {
        self.finish_edit();
        self.adjust = None;
        if self.session.redo().is_none() {
            self.say(MessageKind::Info, "Nothing to redo");
        }
        self.egui.request_repaint();
    }
    pub fn repeat_last(&mut self) {
        match self.session.last_op().cloned() {
            Some((op, p)) => drop(self.run(&op, p)),
            None => self.say(MessageKind::Info, "Nothing to repeat"),
        }
    }
    /// F9: the parameters of the last operation in a dialog.
    pub fn adjust_last(&mut self) {
        match forms::Form::adjust(&self.session) {
            Some(mut f) => {
                f.open = true;
                self.adjust = Some(f);
            }
            None => self.say(MessageKind::Info, "Nothing to adjust"),
        }
    }
    /// Show an operator as a form, filled with `params`.
    pub fn open_form(&mut self, op: &str, params: Value) {
        match forms::Form::new(op, params) {
            Ok(f) => self.dialog = Some(Dialog::Form(f)),
            Err(e) => self.say(MessageKind::Error, e.to_string()),
        }
    }
    pub fn rename_dialog(&mut self) {
        match self.session.doc.selection.active.clone() {
            Some(n) => self.dialog = Some(Dialog::rename(Kind::Object, &n)),
            None => self.say(MessageKind::Info, "Select an object first"),
        }
    }
    pub fn search(&mut self, what: &str) {
        self.dialog = Some(Dialog::Search(search::Search::new(what)));
    }

    // ---------------------------------------------------------------- window

    pub fn set_scale(&mut self, s: f32) {
        self.prefs.scale = (s * 20.0).round().clamp(10.0, 60.0) / 20.0;
        self.egui.set_zoom_factor(self.prefs.scale);
        self.prefs.save();
    }
    pub fn toggle_fullscreen(&mut self) {
        let on = self.egui.input(|i| i.viewport().fullscreen.unwrap_or(false));
        self.egui.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
    }
    /// Counted again only when the scene changed.
    pub fn stats(&mut self) -> Stats {
        let e = self.session.eval();
        let key = std::sync::Arc::as_ptr(&e) as usize;
        let s = &mut self.stats;
        if s.0 != key {
            let mut n = Stats { objects: e.objects.len(), ..Default::default() };
            for i in &e.instances {
                // corners are split where normals or UVs differ: count the real vertices, once per mesh
                let v = s.2.entry(std::sync::Arc::as_ptr(&i.mesh) as usize).or_insert_with(|| i.mesh.vert_source.iter().max().map_or(i.mesh.positions.len(), |m| *m as usize + 1));
                n.vertices += *v;
                n.triangles += i.mesh.indices.len();
            }
            (s.0, s.1) = (key, n);
            if s.2.len() > 20_000 {
                s.2.clear();
            }
        }
        let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split(' ').nth(1)?.parse::<u64>().ok()).unwrap_or(0);
        Stats { selected: self.session.doc.selection.objects.len(), memory: pages * 4096, device: self.worker.device(), ..self.stats.1.clone() }
    }
    pub fn mode(&self) -> Mode {
        self.session.doc.selection.mode
    }

    // ---------------------------------------------------------------- time

    pub fn play(&mut self, on: bool) {
        self.playing = on.then(|| Playing { since: Instant::now(), from_frame: self.session.doc.scene.frame_current, backwards: false });
        self.egui.request_repaint();
    }
    pub fn play_reverse(&mut self) {
        let was = self.playing.is_some();
        self.play(!was);
        if let Some(p) = &mut self.playing {
            p.backwards = true;
        }
    }
    /// First and last frame that play: the preview range, else the scene's.
    pub fn play_range(&self) -> (f32, f32) {
        let s = &self.session.doc.scene;
        self.preview.unwrap_or((s.frame_start as f32, s.frame_end as f32))
    }
    /// The current frame is not part of the undo history.
    pub fn set_frame(&mut self, f: f32) {
        let moved = self.session.doc.scene.frame_current != f;
        self.session.doc.scene_mut().frame_current = f;
        if let Some(p) = &mut self.playing {
            (p.since, p.from_frame) = (Instant::now(), f);
        } else if moved && self.prefs.sound && self.prefs.scrub {
            let range = self.play_range();
            self.sound.hear(&self.session.doc, f, range);
        }
        self.egui.request_repaint();
    }
    pub fn jump(&mut self, to: Jump) {
        let now = self.session.doc.scene.frame_current;
        let (a, b) = self.play_range();
        let f = match to {
            Jump::First => a,
            Jump::Last => b,
            Jump::Frame(n) => now.round() + n as f32,
            Jump::Key(n) => {
                let k = self.key_frames();
                let hit = if n > 0 { k.iter().find(|f| **f > now + 0.01) } else { k.iter().rev().find(|f| **f < now - 0.01) };
                match hit {
                    Some(f) => *f,
                    None => return self.say(MessageKind::Info, if k.is_empty() { "The selection has no keys" } else { "No more keys in this direction" }),
                }
            }
        };
        self.set_frame(f);
    }
    /// Frames with keys on the selected objects and what they use, sorted.
    pub fn key_frames(&self) -> Vec<f32> {
        let mut out: Vec<f32> = editors::timeline::key_owners(&self.session.doc).iter().flat_map(|(k, n)| propedit::curves(&self.session.doc, *k, n).unwrap_or(&[])).flat_map(|c| c.keyframes.iter().map(|k| k.frame)).collect();
        out.sort_by(f32::total_cmp);
        out.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        out
    }
    pub fn add_marker(&mut self) {
        let f = self.session.doc.scene.frame_current.round();
        if self.has_op("marker.add") {
            self.run("marker.add", json!({ "frame": f }));
            return;
        }
        self.edit("Add Marker", |d| d.scene_mut().markers.push(genga_core::Marker { frame: f, name: format!("F_{f:02}"), camera: None }));
        self.finish_edit();
    }
    /// Cut to the selected camera at the marker on this frame (made when missing).
    pub fn bind_camera(&mut self) {
        let d = &self.session.doc;
        let f = d.scene.frame_current.round();
        let Some(cam) = d.selection.active.clone().filter(|n| d.objects.get(n).is_some_and(|o| matches!(o.data, genga_core::ObjectData::Camera(_)))) else {
            return self.say(MessageKind::Info, "Select the camera that should film from this frame on");
        };
        self.edit("Bind Camera to Marker", |d| {
            let m = &mut d.scene_mut().markers;
            match m.iter_mut().find(|m| m.frame == f) {
                Some(m) => m.camera = Some(cam.clone()),
                None => m.push(genga_core::Marker { frame: f, name: cam.clone(), camera: Some(cam.clone()) }),
            }
        });
        self.finish_edit();
    }
    fn advance(&mut self) {
        let (a, b) = self.play_range();
        self.sound.follow(&self.session.doc, self.playing.as_ref().filter(|_| self.prefs.sound), (a, b));
        if let Some(t) = self.sound.trouble() {
            self.say(MessageKind::Warning, t);
        }
        let Some(p) = self.playing else { return };
        let t = p.since.elapsed().as_secs_f32() * self.session.doc.scene.fps * if p.backwards { -1.0 } else { 1.0 };
        let f = (a + (p.from_frame + t - a).rem_euclid(b - a + 1.0)).floor();
        self.session.doc.scene_mut().frame_current = f;
        self.egui.request_repaint();
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.advance();
        self.agent_calls();
        if let Some(Some(w)) = &self.session.window
            && let Some(name) = w.workspace.clone()
        {
            self.layout.go(&name);
        }
        self.assistant_news();
        self.history_news();
        self.jobs_news();
        self.keep_files(ui);
        layout::show(ui, self);
        // without a 3D view nobody took the rest
        self.session.window = Some(None);
        // folds, sizes and choices the user made while the window was drawn
        // a tool in a view that is still running keeps its change open
        let modal = self.layout.areas().iter().any(|a| a.editor.modal());
        let up = ui.input(|i| !i.pointer.any_down()) && !fields::is_typing(ui.ctx()) && !modal;
        if up && self.editing() {
            self.finish_edit();
        }
    }
    fn on_exit(&mut self) {
        self.close_down();
    }
}
