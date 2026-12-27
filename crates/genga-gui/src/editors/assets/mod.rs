//! The front door: a picture or a few words become a model for a game. One page with three faces: the
//! question ([`start`]), ready-made things ([`ready`]) and the asset on the table ([`table`]), and below
//! them the shelf with everything made so far. All of it goes through operators: `asset.create`,
//! `asset.list`, `asset.open`, `asset.check`, `asset.export`, `gen.setup`, `recipe.run`, `nature.*`.

mod nature;
mod ready;
mod start;
mod table;
mod told;

use crate::{app::MessageKind, fields, icons::Icon, making::Ended, stage::Stage, widgets, *};
use egui::{Align2, Color32, FontId, Id, Rect, Role, Sense, Stroke, StrokeKind, TextureHandle, Ui, WidgetInfo, pos2, vec2};
use genga_core::{Doc, ObjectData};
use genga_ops::Session;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, channel}},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Face {
    #[default]
    Start,
    Ready,
    Table,
}
#[derive(Default)]
pub struct Assets {
    face: Face,
    start: start::Start,
    ready: ready::Ready,
    table: Option<table::Table>,
    shelf: Shelf,
    pictures: Pictures,
    /// a tree, a plant or a rock on its way
    grows: Option<nature::Growing>,
    /// starts and ends of assets seen so far
    news: u64,
}

/// Everything in the folder of the assets.
#[derive(Default)]
struct Shelf {
    list: Vec<Value>,
    asked: Option<Receiver<Result<Value>>>,
    at: Option<Instant>,
    folder: PathBuf,
}

/// Operators that work on a thread of their own, with a document of their own.
struct Work {
    done: Receiver<(Result<Value>, Doc)>,
    /// how far, and what is done now
    now: Arc<Mutex<(f32, String)>>,
    stop: Arc<AtomicBool>,
    /// goes on when nobody waits for it any more: files that are being written
    keep: bool,
}
impl Work {
    fn poll(&self) -> Option<(Result<Value>, Doc)> {
        self.done.try_recv().ok()
    }
    fn now(&self) -> (f32, String) {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }
}
/// What nobody waits for stops at its next step.
impl Drop for Work {
    fn drop(&mut self) {
        if !self.keep {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}
fn ask(app: &App, doc: Doc, op: &str, params: Value) -> Work {
    ask_all(app, doc, vec![(op.to_string(), params)])
}
/// Several, one after another. What fails is left out and named in `failed`; the answer is that of the last one
/// that worked.
fn ask_all(app: &App, doc: Doc, steps: Vec<(String, Value)>) -> Work {
    let (now, stop) = (Arc::new(Mutex::new((0.0, String::new()))), Arc::new(AtomicBool::new(false)));
    let (said, halt, count) = (now.clone(), stop.clone(), steps.len().max(1) as f32);
    let (tx, rx) = channel();
    let (ctx, who) = (app.egui.clone(), app.session.who.clone());
    std::thread::spawn(move || {
        let mut s = Session::with(doc);
        s.who = who;
        let (mut good, mut bad) = (None, vec![]);
        for (k, (op, params)) in steps.into_iter().enumerate() {
            if halt.load(Ordering::Relaxed) {
                break;
            }
            let (said, halt) = (said.clone(), halt.clone());
            s.on_progress = Some(Box::new(move |done, what| {
                if let Ok(mut n) = said.lock() {
                    *n = ((k as f32 + done) / count, what.into());
                }
                !halt.load(Ordering::Relaxed)
            }));
            let before = s.doc.clone();
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.call(&op, params))).unwrap_or_else(|_| Err(Error::other(format!("{op} crashed; this is a bug in {NAME}"))));
            match r {
                Ok(r) => good = Some(r.result),
                Err(e) => {
                    s.doc = before;
                    bad.push(e);
                }
            }
        }
        let r = match good {
            Some(mut v) => {
                if !bad.is_empty() && v.is_object() {
                    v["failed"] = json!(bad.iter().map(|e| e.to_string()).collect::<Vec<_>>());
                }
                Ok(v)
            }
            None => Err(bad.into_iter().next().unwrap_or_else(|| Error::other("there is nothing to do"))),
        };
        let _ = tx.send((r, std::mem::take(&mut s.doc)));
        ctx.request_repaint();
    });
    Work { done: rx, now, stop, keep: false }
}
fn list(app: &App, folder: &Path) -> Receiver<Result<Value>> {
    let (tx, rx) = channel();
    let (p, ctx) = (json!({ "path": folder }), app.egui.clone());
    std::thread::spawn(move || {
        let _ = tx.send(Session::with(Doc::empty()).call("asset.list", p).map(|r| r.result));
        ctx.request_repaint();
    });
    rx
}

/// Picture files as textures, read again when they change. Those of the shelf and of the steps are kept small, the
/// large ones only as long as they are looked at.
#[derive(Default)]
struct Pictures {
    all: HashMap<(PathBuf, u32), Slot>,
    swept: Option<Instant>,
}
/// Pixels of the longer side: in a row of many, and alone.
const SMALL: u32 = 256;
const LARGE: u32 = 1400;
#[derive(Default)]
struct Slot {
    time: Option<SystemTime>,
    looked: Option<Instant>,
    texture: Option<TextureHandle>,
    coming: Option<Receiver<Option<egui::ColorImage>>>,
}
impl Pictures {
    fn small(&mut self, ctx: &egui::Context, p: &Path) -> Option<TextureHandle> {
        self.get(ctx, p, SMALL)
    }
    fn large(&mut self, ctx: &egui::Context, p: &Path) -> Option<TextureHandle> {
        self.get(ctx, p, LARGE)
    }
    fn get(&mut self, ctx: &egui::Context, p: &Path, size: u32) -> Option<TextureHandle> {
        if self.swept.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.swept = Some(Instant::now());
            // `looked` is renewed about every second while it is shown
            self.all.retain(|k, s| s.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(if k.1 == LARGE { 4 } else { 60 })));
        }
        let s = self.all.entry((p.into(), size)).or_default();
        if let Some(i) = s.coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            s.coming = None;
            if let Some(i) = i {
                s.texture = Some(ctx.load_texture(p.to_string_lossy(), i, egui::TextureOptions::LINEAR));
            }
        }
        if s.coming.is_none() && s.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(700)) {
            s.looked = Some(Instant::now());
            let time = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            if time.is_some() && time != s.time {
                s.time = time;
                let (tx, rx) = channel();
                let (p, ctx) = (p.to_path_buf(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(read(&p, size));
                    ctx.request_repaint();
                });
                s.coming = Some(rx);
            }
        }
        s.texture.clone()
    }
}
fn read(p: &Path, size: u32) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(p).ok()?;
    let i = image::load_from_memory(&bytes).ok()?;
    // no larger than it is ever shown
    let i = if i.width().max(i.height()) > size { i.resize(size, size, image::imageops::FilterType::Triangle) } else { i };
    let i = i.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()))
}
/// As large as it fits, in the middle.
fn fitted(r: Rect, size: egui::Vec2) -> Rect {
    let k = (r.width() / size.x.max(1.0)).min(r.height() / size.y.max(1.0));
    Rect::from_center_size(r.center(), size * k)
}
fn paint(ui: &Ui, t: &TextureHandle, r: Rect) {
    egui::Image::new(t).corner_radius(4.0).paint_at(ui, fitted(r, t.resolution_vec2()));
}
/// A button with a colour of its own: the one thing to do next.
fn main_button(ui: &mut Ui, id: Id, r: Rect, label: &str, on: bool) -> egui::Response {
    let resp = ui.interact(r, id, if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, label));
    let c = if !on { theme::WIDGET.gamma_multiply(0.6) } else if resp.hovered() { theme::mix(theme::ACCENT, Color32::WHITE, 0.14) } else { theme::ACCENT };
    ui.painter().rect_filled(r, 6.0, c);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, label, theme::bold(13.0), if on { Color32::WHITE } else { theme::TEXT_DIM });
    resp
}
fn label(ui: &Ui, at: egui::Pos2, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    ui.painter().text(at, align, text, font, color)
}
/// "1.20 m", "45 cm"
fn metres(m: f64) -> String {
    if m < 1.0 { format!("{:.0} cm", m * 100.0) } else { format!("{m:.2} m") }
}
fn clock(seconds: f64) -> String {
    if seconds < 1.0 { String::new() } else if seconds < 90.0 { format!("{seconds:.0} s") } else { format!("{}:{:02} min", seconds as u64 / 60, seconds as u64 % 60) }
}
/// What a person calls it.
fn kind_name(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("Thing", |k| k.1)
}
const KINDS: [(&str, &str); 9] = [("human", "Character"), ("beast", "Animal"), ("bird", "Bird"), ("vehicle", "Vehicle"), ("openable", "Chest or door"), ("machine", "Machine"), ("plant", "Plant"), ("other", "Other creature"), ("object", "Prop")];

impl Editor for Assets {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        for (f, icon, text) in [(Face::Start, Icon::Plus, "New"), (Face::Ready, Icon::Grid, "Ready-made")] {
            if widgets::toggle(ui, Some(icon), text, self.face == f).clicked() {
                self.face = f;
            }
        }
        if let Some(t) = &self.table {
            if widgets::toggle(ui, Some(Icon::Package), &t.name(), self.face == Face::Table).clicked() {
                self.face = Face::Table;
            }
        }
        widgets::right(ui, |ui| {
            let folder = app.prefs.assets_folder();
            if widgets::icon_button(ui, Icon::Folder, "Open the Folder of the Assets").clicked() {
                app.open_outside(&folder);
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        self.poll(app);
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, theme::PANEL);
        let with_shelf = !self.shelf.list.is_empty() && all.height() > 330.0;
        let (body, shelf) = all.split_top_bottom_at_y(all.bottom() - if with_shelf { 88.0 } else { 0.0 });
        match self.face {
            Face::Start => self.start(ui, app, body),
            Face::Ready => self.ready(ui, app, body),
            Face::Table => self.on_table(ui, app, body),
        }
        if with_shelf {
            self.shelf(ui, app, shelf);
        }
    }
    fn hints(&self, _: &App) -> Vec<Hint> {
        match self.face {
            Face::Start => vec![("Drop", "A picture".into()), ("Ctrl V", "Paste one".into())],
            Face::Ready => vec![("Click", "Put it in the scene".into())],
            // as long as there are only pictures of it there is nothing to turn
            Face::Table if self.table.as_ref().is_none_or(|t| !t.turns) => vec![],
            Face::Table => vec![("Drag", "Turn".into()), ("Wheel", "Closer".into()), ("Shift Drag", "Move the view".into()), ("Double Click", "From the front".into())],
        }
    }
    fn save(&self) -> Value {
        json!({ "folder": self.table.as_ref().and_then(|t| t.folder.clone()) })
    }
    fn load(&mut self, v: &Value) {
        // a file was dropped here
        if let Some(p) = v["drop"].as_str() {
            self.start.take(Path::new(p));
            self.face = Face::Start;
        }
        if let Some(f) = v["folder"].as_str().map(PathBuf::from).filter(|f| f.is_dir()) {
            self.put(table::Table::new(f));
            self.face = Face::Table;
        }
        if v["tab"] == "ready" {
            self.face = Face::Ready;
        }
    }
}

impl Assets {
    /// Another asset on the table. The view goes over to it: a new one would keep its own pictures on the
    /// graphics card beside those of the last.
    fn put(&mut self, mut t: table::Table) {
        if let Some(old) = self.table.take() {
            t.take_stage(old);
            crate::files::let_go();
        }
        self.table = Some(t);
    }
    fn poll(&mut self, app: &mut App) {
        if let Some(room) = app.makings.room.take() {
            self.put(table::Table::of_scene(room));
            self.face = Face::Table;
        }
        // somebody has started one, here or over the link
        if app.makings.news != self.news {
            self.news = app.makings.news;
            self.shelf.at = None;
            if let Some(f) = app.makings.latest.take() {
                if self.table.as_ref().is_none_or(|t| t.folder.as_ref() != Some(&f)) {
                    self.put(table::Table::new(f));
                }
                self.face = Face::Table;
            }
        }
        self.grown(app);
        if let Some(t) = &mut self.table {
            t.growing = self.grows.as_ref().filter(|g| t.object.is_some() && g.old == t.object).map(|g| g.work.now().0);
        }
        // a number was changed: another one, once the mouse is up
        let new = self.table.as_mut().filter(|t| t.changed && !app.egui.input(|i| i.pointer.any_down())).and_then(|t| {
            t.changed = false;
            Some((t.wish.clone()?, t.object.clone()?))
        });
        if let Some(((_, op, p), o)) = new {
            self.grow(app, &op, p, Some(o));
        }
        let folder = app.prefs.assets_folder();
        if folder != self.shelf.folder {
            self.shelf = Shelf { folder: folder.clone(), ..Default::default() };
        }
        if let Some(r) = self.shelf.asked.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.shelf.asked = None;
            // no folder yet = nothing made yet
            self.shelf.list = r.ok().and_then(|v| v["assets"].as_array().cloned()).unwrap_or_default();
            // files for an engine without the model behind them cannot be opened here
            self.shelf.list.retain(|a| a["path"].as_str().is_some_and(|p| Path::new(p).join("steps").is_dir()));
        }
        if self.shelf.asked.is_none() && self.shelf.at.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            self.shelf.at = Some(Instant::now());
            if folder.is_dir() {
                self.shelf.asked = Some(list(app, &folder));
            }
        }
    }
    fn shelf(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        ui.painter().rect_filled(r, 0.0, theme::WELL);
        let mut b = ui.new_child(egui::UiBuilder::new().scope_id(Id::unique("assets-shelf")).max_rect(r.shrink2(vec2(10.0, 6.0))));
        b.set_clip_rect(r);
        let now = self.table.as_ref().and_then(|t| t.folder.clone());
        let mut chosen = None;
        egui::ScrollArea::horizontal().auto_shrink(false).show(&mut b, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for a in &self.shelf.list {
                    let (name, path) = (a["name"].as_str().unwrap_or_default(), PathBuf::from(a["path"].as_str().unwrap_or_default()));
                    let (id, r) = ui.allocate_space(vec2(72.0, 76.0));
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let resp = ui.interact(r, id, Sense::click());
                    let on = now.as_ref() == Some(&path) && self.face == Face::Table;
                    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Asset {name}")));
                    let pic = r.with_max_y(r.top() + 60.0);
                    ui.painter().rect_filled(pic, 5.0, if on { theme::SELECT_ROW } else if resp.hovered() { theme::WIDGET } else { theme::CARD });
                    match a["picture"].as_str().and_then(|p| self.pictures.small(ui.ctx(), Path::new(p))) {
                        Some(t) => paint(ui, &t, pic.shrink(3.0)),
                        None => Icon::Package.paint(ui.painter(), Rect::from_center_size(pic.center(), vec2(22.0, 22.0)), theme::TEXT_DIM),
                    }
                    // a dot for what goes on or went wrong
                    let dot = if app.making(&path).is_some() || a["now"].is_object() { Some(theme::ACCENT) } else if a["failed"].is_object() { Some(theme::ERROR) } else { None };
                    if let Some(c) = dot {
                        ui.painter().circle_filled(pic.right_top() + vec2(-8.0, 8.0), 4.0, c);
                    }
                    let g = fields::cut(ui.painter(), name, FontId::proportional(11.0), theme::TEXT, r.width());
                    ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, pic.bottom() + 3.0), g, theme::TEXT);
                    if resp.on_hover_text(path.display().to_string()).clicked() {
                        chosen = Some(path);
                    }
                }
            });
        });
        if let Some(p) = chosen {
            if now != Some(p.clone()) {
                self.put(table::Table::new(p));
            }
            self.face = Face::Table;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_nobody_waits_for_stops() {
        let mut app = App::new(Session::new());
        app.run("recipe.run", json!({ "name": "Crate" })).expect("a crate");
        let w = ask(&app, app.session.doc.clone(), "asset.finish", json!({ "objects": "Crate", "texture": 2048 }));
        let start = Instant::now();
        while w.now().0 < 0.2 {
            assert!(w.poll().is_none() && start.elapsed().as_secs() < 120, "{:?}", w.now());
            std::thread::sleep(Duration::from_millis(5));
        }
        // the thread holds the other half of this as long as it works
        let (now, left) = (w.now.clone(), Instant::now());
        drop(w);
        while Arc::strong_count(&now) > 1 {
            assert!(left.elapsed().as_secs() < 30, "it still works: {:?}", now.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("stopped after {:.2} s at {:?}", left.elapsed().as_secs_f32(), now.lock().unwrap());
        assert!(now.lock().unwrap().0 < 0.95);
    }
}
