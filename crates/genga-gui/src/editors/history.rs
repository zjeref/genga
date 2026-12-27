//! The history: every step done to the document, still editable; kept versions with pictures; and the
//! library of parametric assets with the inputs of the selected one.

use crate::{app::MessageKind, fields::{self, Number}, forms::{Form, op_title}, icons::Icon, meta::{self, Spec}, widgets::{self, button, icon_button, note, right, row, section_with, toggle, wide_button}, *};
use egui::{Align2, Color32, CornerRadius, Id, Key, Rect, Role, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, WidgetInfo, pos2, vec2};
use image::RgbaImage;
use genga_core::{Doc, Step};
use genga_ops::{Reply, Session, domains::recipe::{self, Recipe}, pictures::{self, Shot}, versions};
use serde_json::Map;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, mpsc::{Receiver, channel}},
    time::Instant,
};

pub(crate) fn texture(ctx: &egui::Context, i: &RgbaImage) -> TextureHandle {
    ctx.load_texture("history", egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR)
}
/// Work with the renderer in a session of its own, on the render thread.
fn lent<T: Send + 'static>(app: &mut App, f: impl FnOnce(&mut Session) -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = app.egui.clone();
    app.worker.start(ctx.clone());
    app.worker.lend(move |r| {
        let mut s = Session::with(Doc::empty());
        if let Some(r) = r.take() {
            s.give_renderer(r);
        }
        let out = f(&mut s);
        *r = s.take_renderer();
        let _ = tx.send(out);
        ctx.request_repaint();
    });
    rx
}

// ---------------------------------------------------------------- before and after

/// Two states of a document, with a line to wipe between their pictures.
pub(crate) struct Pair {
    names: [String; 2],
    pub changes: Vec<String>,
    waiting: Option<Receiver<[RgbaImage; 2]>>,
    pictures: Option<[TextureHandle; 2]>,
    wipe: f32,
}
impl Pair {
    pub fn new(app: &mut App, a: &Doc, b: &Doc, names: [&str; 2]) -> Pair {
        let (a, b) = (a.bare(), b.bare());
        let changes = versions::differences(&mut Session::with(a.clone()), &mut Session::with(b.clone())).unwrap_or_else(|e| vec![e.to_string()]);
        let rx = lent(app, move |s| {
            let o = Shot { width: 640, height: 400, samples: 24, ..Default::default() };
            [pictures::shot(s, &a, &o), pictures::shot(s, &b, &o)]
        });
        Pair { names: names.map(String::from), changes, waiting: Some(rx), pictures: None, wipe: 0.5 }
    }
    pub fn news(&mut self, ctx: &egui::Context) {
        if let Some(p) = self.waiting.as_ref().and_then(|w| w.try_recv().ok()) {
            self.pictures = Some([texture(ctx, &p[0]), texture(ctx, &p[1])]);
            self.waiting = None;
        }
    }
    pub fn ready(&self) -> bool {
        self.pictures.is_some()
    }
    pub fn ui(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let Some([a, b]) = &self.pictures else {
            let (_, r) = ui.allocate_space(vec2(width, width * 0.625));
            ui.painter().rect_filled(r, 5.0, theme::WELL);
            if self.waiting.is_some() {
                ui.painter().text(r.center(), Align2::CENTER_CENTER, "Taking pictures…", theme::font(), theme::TEXT_DIM);
            }
            return;
        };
        let s = a.resolution_vec2();
        let (id, r) = ui.allocate_space(s * (width / s.x));
        let resp = ui.interact(r, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        resp.widget_info(|| WidgetInfo::slider(true, self.wipe as f64, "Before and after"));
        if let Some(p) = resp.interact_pointer_pos().or(resp.hover_pos()) {
            self.wipe = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0);
        }
        let x = r.left() + r.width() * self.wipe;
        let clip = r.intersect(ui.clip_rect());
        let p = ui.painter().with_clip_rect(clip);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(b.id(), r, uv, Color32::WHITE);
        p.with_clip_rect(clip.with_max_x(x.min(clip.right()))).image(a.id(), r, uv, Color32::WHITE);
        p.vline(x, r.y_range(), Stroke::new(1.5, Color32::WHITE));
        for (at, al, t, on) in [(r.left_top() + vec2(6.0, 6.0), Align2::LEFT_TOP, &self.names[0], self.wipe > 0.15), (r.right_top() + vec2(-6.0, 6.0), Align2::RIGHT_TOP, &self.names[1], self.wipe < 0.85)] {
            if on {
                let g = fields::cut(&p, t, theme::bold(11.0), Color32::WHITE, r.width() * 0.45);
                let b = al.anchor_size(at, g.size() + vec2(8.0, 4.0));
                p.rect_filled(b, 3.0, Color32::from_black_alpha(150));
                p.galley(b.min + vec2(4.0, 2.0), g, Color32::WHITE);
            }
        }
    }
    pub fn list(&self, ui: &mut Ui, most: usize) {
        for c in self.changes.iter().take(most) {
            ui.add(egui::Label::new(egui::RichText::new(format!("•  {c}")).color(Color32::from_gray(0xd0))).wrap());
        }
    }
}

// ---------------------------------------------------------------- work that goes on behind the panel

struct Behind {
    op: String,
    revision: u64,
    rx: Receiver<(Result<Reply>, Doc)>,
}
/// Variants to choose from.
pub(crate) struct Sheet {
    picture: TextureHandle,
    told: Vec<Value>,
    marked: Vec<usize>,
    /// what made it, for more of the same
    params: Value,
    bred: bool,
}
enum Thumb {
    Waiting(Receiver<RgbaImage>),
    Ready(TextureHandle),
}
/// What the history needs from the window even while its panel is closed.
#[derive(Default)]
pub struct Past {
    behind: Vec<Behind>,
    /// the change that is being dragged: what, and the document's revision after it
    live: Option<(String, u64)>,
    /// how long the last run took, and when it was
    pace: Option<(f32, Instant)>,
    /// waits until the last run is digested
    next: Option<(String, String, Value)>,
    pub(crate) compare: Option<(String, Pair)>,
    pub(crate) sheet: Option<Sheet>,
    asked: Value,
    thumbs: HashMap<String, Thumb>,
    library: Option<(Instant, Vec<(Arc<Recipe>, bool)>, Vec<String>)>,
}
impl Past {
    /// "Taking pictures" and the like.
    pub fn busy(&self) -> Option<&'static str> {
        self.behind.first().map(|b| match &*b.op {
            "version.save" => "Saving a version…",
            "version.open" => "Opening the version…",
            _ => "Making variants…",
        })
    }
    /// A comparison is open, with its pictures.
    pub fn compared(&self) -> bool {
        self.compare.as_ref().is_some_and(|c| c.1.ready())
    }
    pub fn has_variants(&self) -> bool {
        self.sheet.is_some()
    }
    pub(crate) fn library(&mut self) -> &(Instant, Vec<(Arc<Recipe>, bool)>, Vec<String>) {
        if self.library.as_ref().is_none_or(|l| l.0.elapsed().as_secs() > 5) {
            let (all, bad) = recipe::library();
            self.library = Some((Instant::now(), all, bad));
        }
        self.library.as_ref().unwrap()
    }
}

impl App {
    /// Run an operator again and again while one of its values is dragged. Each run takes the place of
    /// the one before, and together they are one undo step.
    pub fn amend(&mut self, key: String, op: &str, params: Value) -> bool {
        let down = self.egui.input(|i| i.pointer.any_down());
        if down && self.past.pace.is_some_and(|(cost, at)| cost > 0.05 && at.elapsed().as_secs_f32() < cost * 2.0) {
            self.past.next = Some((key, op.into(), params));
            self.egui.request_repaint();
            return true;
        }
        self.past.next = None;
        let start = Instant::now();
        let again = self.past.live.as_ref().is_some_and(|l| l.0 == key && l.1 == self.session.revision());
        if again {
            self.session.undo();
            // one line in the log for the whole drag
            self.log.pop_back();
        }
        let ok = self.run(op, params).is_some();
        if ok {
            self.past.live = Some((key, self.session.revision()));
        } else if again {
            self.session.redo();
            self.past.live = Some((key, self.session.revision()));
        }
        self.adjust = None;
        self.past.pace = Some((start.elapsed().as_secs_f32(), Instant::now()));
        ok
    }
    /// Run an operator that takes pictures on the render thread; the window goes on meanwhile.
    pub fn run_behind(&mut self, op: &str, params: Value) {
        self.finish_edit();
        let (doc, who) = (self.session.doc.clone(), self.session.who.clone());
        if matches!(op, "version.vary" | "version.breed") {
            self.past.asked = params.clone();
        }
        let (o, p) = (op.to_string(), params.clone());
        let rx = lent(self, move |s| {
            let mut t = Session::with(doc);
            t.who = who;
            if let Some(r) = s.take_renderer() {
                t.give_renderer(r);
            }
            let a = t.call(&o, p);
            if let Some(r) = t.take_renderer() {
                s.give_renderer(r);
            }
            (a, t.doc)
        });
        self.note(op, params, "You", None);
        self.past.behind.push(Behind { op: op.into(), revision: self.session.revision(), rx });
    }
    /// Compare two states of the document in the history panel.
    pub fn compare(&mut self, title: &str, a: &Doc, b: &Doc, names: [&str; 2]) {
        let p = Pair::new(self, a, b, names);
        self.past.compare = Some((title.into(), p));
    }
    pub(crate) fn history_news(&mut self) {
        // a drag has ended
        if self.egui.input(|i| !i.pointer.any_down() && !i.pointer.any_released()) {
            if let Some((k, op, p)) = self.past.next.take() {
                self.amend(k, &op, p);
            }
            self.past.live = None;
        } else if self.past.next.is_some() && self.past.pace.is_none_or(|(cost, at)| at.elapsed().as_secs_f32() >= cost * 2.0) {
            let (k, op, p) = self.past.next.take().unwrap();
            self.amend(k, &op, p);
        }
        let ctx = self.egui.clone();
        if let Some((_, p)) = &mut self.past.compare {
            p.news(&ctx);
        }
        for t in self.past.thumbs.values_mut() {
            if let Thumb::Waiting(rx) = t && let Ok(i) = rx.try_recv() {
                *t = Thumb::Ready(texture(&ctx, &i));
            }
        }
        let Some((i, (r, doc))) = self.past.behind.iter().enumerate().find_map(|(i, b)| Some((i, b.rx.try_recv().ok()?))) else { return };
        let b = self.past.behind.remove(i);
        let r = match r {
            Ok(r) => r,
            Err(e) => return self.say(MessageKind::Error, e.to_string()),
        };
        r.warnings.into_iter().for_each(|w| self.say(MessageKind::Warning, w));
        self.finish_edit();
        if b.revision == self.session.revision() {
            self.adjust = None;
            self.session.restore(doc, &b.op);
        } else if b.op == "version.open" {
            return self.say(MessageKind::Warning, "The document was changed meanwhile, so the version was not opened. Try again");
        } else {
            // only what is new, into the document as it is now
            let before = self.session.doc.clone();
            let mut now = before.clone();
            let h = Arc::make_mut(&mut now.history);
            for (k, v) in &doc.history.versions {
                h.versions.entry(k.clone()).or_insert_with(|| v.clone());
            }
            h.variants = doc.history.variants.clone();
            self.session.restore(now, &b.op);
        }
        if let Some(p) = r.result["picture"].as_str().filter(|_| b.op != "version.compare") {
            match image::open(p) {
                Ok(i) => {
                    let sheet = Sheet { picture: texture(&ctx, &i.to_rgba8()), told: r.result["variants"].as_array().cloned().unwrap_or_default(), marked: vec![], params: self.past.asked.clone(), bred: b.op == "version.breed" };
                    self.past.sheet = Some(sheet);
                }
                Err(e) => self.say(MessageKind::Error, format!("{p}: {e}")),
            }
        }
        if let Some(k) = r.result["kept"].as_str() {
            self.say(MessageKind::Info, format!("What was open before is kept as \"{k}\""));
        }
        self.egui.request_repaint();
    }
    /// A small picture of a recipe: it comes with the built-in ones, others are drawn once.
    pub(crate) fn thumb(&mut self, r: &Arc<Recipe>, own: bool) -> Option<TextureHandle> {
        let key = if own { format!("{}-{:x}", r.recipe, hash(&serde_json::to_string(&**r).unwrap_or_default())) } else { r.recipe.clone() };
        match self.past.thumbs.get(&key) {
            Some(Thumb::Ready(t)) => return Some(t.clone()),
            Some(_) => return None,
            None => {}
        }
        if let Some(i) = recipe::thumbnail(&r.recipe).filter(|_| !own).and_then(|b| image::load_from_memory(b).ok()) {
            let t = texture(&self.egui, &i.to_rgba8());
            self.past.thumbs.insert(key, Thumb::Ready(t.clone()));
            return Some(t);
        }
        // one after the other, so that the 3D view gets its turn
        if !self.past.thumbs.values().any(|t| matches!(t, Thumb::Waiting(_))) {
            let r = r.clone();
            let rx = lent(self, move |s| recipe::picture(s, &r, 192, 144));
            self.past.thumbs.insert(key, Thumb::Waiting(rx));
        }
        None
    }
}
fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------- the panel

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Steps,
    Versions,
    Library,
}
const TABS: [(Tab, &str); 3] = [(Tab::Steps, "Steps"), (Tab::Versions, "Versions"), (Tab::Library, "Library")];

pub struct History {
    tab: Tab,
    find: String,
    /// numbers as `recipe.steps` gives them
    picked: BTreeSet<usize>,
    last: usize,
    form: Option<(usize, Value, Form)>,
    folded: std::collections::HashSet<String>,
    rows: Option<(u64, String, usize, Vec<Row>)>,
    version: Option<String>,
    making: Option<Making>,
    asset: Option<(u64, Option<Asset>)>,
    shown: Option<String>,
}
impl Default for History {
    fn default() -> Self {
        History { tab: Tab::Steps, find: String::new(), picked: BTreeSet::new(), last: 0, form: None, folded: Default::default(), rows: None, version: None, making: None, asset: None, shown: None }
    }
}
#[derive(Clone)]
enum Row {
    /// index of its first step, how many
    Group(usize, usize),
    /// index, inside a group
    Step(usize, bool),
}
/// The selected object, as something made with a recipe.
struct Asset {
    root: String,
    recipe: Recipe,
    inputs: Map<String, Value>,
}
/// A recipe being made from steps.
struct Making {
    name: String,
    about: String,
    steps: Vec<usize>,
    /// where in the steps, its value, name of the input; on = will be an input
    values: Vec<(bool, String, Value, String)>,
}

/// "Add Object", "Changed by Hand"
fn title(s: &Step) -> String {
    match &*s.op {
        "data.patch" => "Changed by Hand".into(),
        "recipe.do" => "Several Steps".into(),
        op => op_title(op),
    }
}
/// What a step was about: names.
fn about(s: &Step) -> String {
    let names = |v: &Value| -> Vec<String> {
        match v {
            Value::String(t) => vec![t.clone()],
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            _ => vec![],
        }
    };
    let mut l: Vec<String> = s.made.iter().filter(|m| m.0 == "object").map(|m| m.1.clone()).collect();
    if l.is_empty() && s.op == "data.patch" {
        l = s.params["data"].as_object().into_iter().flatten().flat_map(|(k, v)| match v.as_object() {
            Some(o) if k != "scene" => o.keys().cloned().collect(),
            _ => vec!["Scene".to_string()],
        }).collect();
    }
    for k in ["objects", "object", "name", "camera", "material", "target", "kind"] {
        if !l.is_empty() {
            break;
        }
        l = names(&s.params[k]);
    }
    if l.is_empty() {
        l = s.made.iter().map(|m| m.1.clone()).collect();
    }
    l.dedup();
    let more = l.len().saturating_sub(2);
    l.truncate(2);
    format!("{}{}", l.join(", "), if more > 0 { format!(" +{more}") } else { String::new() })
}
fn agent(who: &str) -> bool {
    !matches!(who, "" | "window" | "script" | "You")
}
fn small(ui: &Ui, at: egui::Pos2, al: Align2, t: &str, c: Color32) -> Rect {
    ui.painter().text(at, al, t, egui::FontId::proportional(10.5), c)
}

impl History {
    /// Open the panel on a tab.
    fn tabs(&mut self, ui: &mut Ui) {
        for (t, label) in TABS {
            if toggle(ui, None, label, self.tab == t).clicked() {
                self.tab = t;
                self.find.clear();
            }
        }
    }

    // ------------------------------------------------ steps

    fn list(&mut self, app: &App) {
        let h = &app.session.doc.history;
        let key = (app.session.revision(), &self.find, self.folded.len());
        if self.rows.as_ref().is_some_and(|r| (r.0, &r.1, r.2) == key) {
            return;
        }
        let find = self.find.to_lowercase();
        let hit = |s: &Step| find.is_empty() || title(s).to_lowercase().contains(&find) || s.op.contains(&find) || about(s).to_lowercase().contains(&find) || genga_core::file::compact(&s.params).to_lowercase().contains(&find);
        let mut rows = vec![];
        let mut i = 0;
        while i < h.steps.len() {
            let g = &h.steps[i].group;
            let n = if g.is_empty() { 1 } else { h.steps[i..].iter().take_while(|s| s.group == *g).count() };
            let hits: Vec<usize> = (i..i + n).filter(|k| hit(&h.steps[*k])).collect();
            let grouped = n > 1 && !hits.is_empty();
            if grouped {
                rows.push(Row::Group(i, n));
            }
            if !grouped || !find.is_empty() || !self.folded.contains(&format!("{i}{g}")) {
                rows.extend(hits.into_iter().map(|k| Row::Step(k, grouped)));
            }
            i += n;
        }
        self.rows = Some((key.0, self.find.clone(), key.2, rows));
    }
    fn steps(&mut self, ui: &mut Ui, app: &mut App) {
        let h = app.session.doc.history.clone();
        let total = h.folded + h.steps.len();
        self.picked.retain(|n| *n > h.folded && *n <= total);
        let all = ui.max_rect();
        if h.steps.is_empty() {
            ui.add_space(all.height() * 0.15);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Nothing done yet").font(theme::bold(14.0)).color(Color32::WHITE));
                note(ui, "Everything you or an agent does appears here. Click a step later to change its numbers: what came after it follows.");
            });
            return;
        }
        let low = if self.picked.is_empty() { 0.0 } else { (all.height() * 0.52).clamp(120.0, 420.0) };
        let top = all.with_max_y(all.bottom() - low);
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("steps").max_rect(top.shrink2(vec2(6.0, 4.0))));
        self.search(&mut u, "Search the steps");
        self.list(app);
        let rows = self.rows.take().unwrap();
        let mut act = None;
        u.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical().id_salt(("steps", app.area)).auto_shrink([false, false]).stick_to_bottom(true).show_rows(&mut u, 21.0, rows.3.len() + (h.folded > 0) as usize, |ui, range| {
            for k in range {
                let k = if h.folded > 0 {
                    if k == 0 {
                        let (_, r) = ui.allocate_space(vec2(ui.available_width(), 21.0));
                        small(ui, r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &format!("Steps 1 to {} are part of the starting point", h.folded), theme::TEXT_DIM);
                        continue;
                    }
                    k - 1
                } else {
                    k
                };
                match &rows.3[k] {
                    Row::Group(i, n) => {
                        let s = &h.steps[*i];
                        let (id, r) = ui.allocate_space(vec2(ui.available_width(), 21.0));
                        let resp = ui.interact(r, id.with(("group", i)), Sense::click());
                        let key = format!("{i}{}", s.group);
                        let shut = self.folded.contains(&key);
                        resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, !shut, &s.group));
                        (if shut { Icon::Right } else { Icon::Down }).paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(9.0, 0.0), vec2(10.0, 10.0)), theme::TEXT_DIM);
                        let mut x = r.left() + 18.0;
                        if agent(&s.who) {
                            Icon::Agent.paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, r.center().y), vec2(13.0, 13.0)), theme::ACTIVE);
                            x += 18.0;
                        }
                        let c = small(ui, r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, &n.to_string(), theme::TEXT_DIM);
                        let g = fields::cut(ui.painter(), &s.group, theme::bold(theme::TEXT_SIZE), Color32::from_gray(0xd8), c.left() - x - 6.0);
                        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, theme::TEXT);
                        if resp.on_hover_text(&s.group).clicked() && !self.folded.remove(&key) {
                            self.folded.insert(key);
                        }
                    }
                    Row::Step(i, inner) => {
                        if let Some(a) = self.step_row(ui, &h.steps[*i], h.folded + i + 1, *inner) {
                            act = Some(a);
                        }
                    }
                }
            }
        });
        self.rows = Some(rows);
        if let Some(n) = act {
            self.pick(ui, n);
        }
        if low > 0.0 && !self.picked.is_empty() {
            let r = all.with_min_y(all.bottom() - low);
            ui.painter().rect_filled(r, 0.0, theme::CARD);
            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, theme::GAP));
            let mut u = ui.new_child(egui::UiBuilder::new().id_salt("step").max_rect(r.shrink2(vec2(9.0, 7.0))));
            self.details(&mut u, app, &h);
        }
    }
    fn step_row(&self, ui: &mut Ui, s: &Step, n: usize, inner: bool) -> Option<usize> {
        let (id, r) = ui.allocate_space(vec2(ui.available_width(), 21.0));
        let resp = ui.interact(r, id.with(("step", n)), Sense::click());
        let (t, what) = (title(s), about(s));
        let on = self.picked.contains(&n);
        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, format!("Step {n}: {t}")));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 3.0, if on { theme::SELECT_ROW } else { theme::CARD });
        }
        let x = r.left() + if inner { 14.0 } else { 4.0 };
        small(ui, pos2(x + 26.0, r.center().y), Align2::RIGHT_CENTER, &n.to_string(), theme::TEXT_DIM);
        let mut end = r.right() - 6.0;
        let mark = |icon: Icon, c: Color32, end: &mut f32| {
            icon.paint(ui.painter(), Rect::from_center_size(pos2(*end - 6.0, r.center().y), vec2(12.0, 12.0)), c);
            *end -= 17.0;
        };
        if s.off {
            mark(Icon::EyeOff, theme::TEXT_DIM, &mut end);
        } else if s.problem.is_some() {
            mark(Icon::Warning, theme::WARNING, &mut end);
        }
        if !inner && agent(&s.who) {
            mark(Icon::Agent, theme::ACTIVE, &mut end);
        }
        let c = if s.off { theme::TEXT_DIM } else { theme::TEXT };
        let g = fields::cut(ui.painter(), &t, theme::font(), c, (end - x - 34.0) * 0.62);
        let w = g.size().x;
        ui.painter().galley(pos2(x + 33.0, r.center().y - g.size().y / 2.0), g, c);
        let g = fields::cut(ui.painter(), &what, theme::font(), theme::TEXT_DIM, end - x - 41.0 - w);
        ui.painter().galley(pos2(x + 41.0 + w, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
        if s.off {
            ui.painter().hline(x + 33.0..=x + 33.0 + w, r.center().y, Stroke::new(1.0, theme::TEXT_DIM));
        }
        let resp = match &s.problem {
            Some(p) => resp.on_hover_text(format!("Left out the last time: {p}")),
            None => resp,
        };
        resp.clicked().then_some(n)
    }
    fn pick(&mut self, ui: &Ui, n: usize) {
        let m = ui.input(|i| i.modifiers);
        if m.shift && self.last > 0 {
            self.picked.extend(self.last.min(n)..=self.last.max(n));
        } else if m.command {
            if !self.picked.remove(&n) {
                self.picked.insert(n);
            }
        } else if self.picked.len() == 1 && self.picked.contains(&n) {
            self.picked.clear();
        } else {
            self.picked = [n].into();
        }
        self.last = n;
        self.form = None;
    }
    fn details(&mut self, ui: &mut Ui, app: &mut App, h: &genga_core::History) {
        let picked: Vec<usize> = self.picked.iter().copied().collect();
        let one = (picked.len() == 1).then(|| picked[0]);
        let first = &h.steps[picked[0] - h.folded - 1];
        ui.horizontal(|ui| {
            let t = match one {
                Some(_) => title(first),
                None => format!("{} Steps", picked.len()),
            };
            ui.label(egui::RichText::new(t).font(theme::bold(13.0)).color(Color32::WHITE));
            if one.is_some() && !matches!(&*first.who, "" | "window") {
                ui.label(egui::RichText::new(format!("by {}", first.who)).size(11.0).color(theme::TEXT_DIM));
            }
            right(ui, |ui| {
                if let Some(n) = one {
                    let total = h.folded + h.steps.len();
                    for (icon, tip, to, ok) in [(Icon::Up, "Do It Earlier", n.wrapping_sub(1), n > h.folded + 1), (Icon::Down, "Do It Later", n + 1, n < total)] {
                        if ui.add_enabled_ui(ok, |ui| icon_button(ui, icon, tip)).inner.clicked() && app.run("recipe.move", json!({ "step": n, "to": to })).is_some() {
                            self.picked = [to].into();
                            self.form = None;
                        }
                    }
                }
                let off = picked.iter().all(|n| h.steps[n - h.folded - 1].off);
                if icon_button(ui, if off { Icon::EyeOff } else { Icon::Eye }, if off { "Do It Again" } else { "Leave It Out" }).clicked() {
                    app.run("recipe.disable", json!({ "steps": picked, "disable": !off }));
                }
                if icon_button(ui, Icon::Package, "Make an Asset from This…").on_hover_text("Steps that can be placed again with other numbers").clicked() {
                    self.making = Some(Making::from(h, &picked));
                }
                if icon_button(ui, Icon::Trash, "Remove from the History").clicked() && app.run("recipe.remove", json!({ "steps": picked })).is_some() {
                    self.picked.clear();
                    self.form = None;
                }
            });
        });
        let Some(n) = one.filter(|_| !self.picked.is_empty()) else { return };
        // it may have moved or changed just now
        let h = app.session.doc.history.clone();
        let Some(step) = n.checked_sub(h.folded + 1).and_then(|i| h.steps.get(i)) else { return };
        egui::ScrollArea::vertical().id_salt(("step", app.area)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 6.0);
            if let Some(p) = &step.problem {
                ui.add(egui::Label::new(egui::RichText::new(format!("Left out: {p}")).color(theme::WARNING)).wrap());
            }
            if step.off {
                note(ui, "This step is left out.");
            }
            if !step.picks.is_null() {
                note(ui, "It works on points or faces by number. After changes before it, the closest match is taken.");
            }
            if step.op == "data.patch" {
                if let Some(p) = patch_rows(ui, &step.params) {
                    app.amend(format!("step {n}"), "recipe.change", json!({ "step": n, "params": p, "replace": true }));
                }
                return;
            }
            if self.form.as_ref().is_none_or(|f| f.0 != n || f.1 != step.params) {
                match Form::new(&step.op, step.params.clone()) {
                    Ok(f) => self.form = Some((n, step.params.clone(), f)),
                    Err(e) => return note(ui, &e.to_string()),
                }
            }
            let (_, known, form) = self.form.as_mut().unwrap();
            if form.fields(ui, app) {
                let p = form.params();
                let ok = app.amend(format!("step {n}"), "recipe.change", json!({ "step": n, "params": p, "replace": true }));
                // the form keeps what was typed, also when it does not work
                form.error = (!ok).then(|| app.messages.back().map(|m| m.text.clone()).unwrap_or_default());
                *known = app.session.doc.history.steps.get(n - app.session.doc.history.folded - 1).map(|s| s.params.clone()).unwrap_or_default();
            }
        });
    }
    fn search(&mut self, ui: &mut Ui, hint: &str) {
        let (_, r) = ui.allocate_space(vec2(ui.available_width(), theme::ROW + 1.0));
        let id = ui.scope_id().with("find");
        fields::search(ui, id, r, &mut self.find, hint);
        ui.add_space(3.0);
    }

    // ------------------------------------------------ versions

    fn versions(&mut self, ui: &mut Ui, app: &mut App) {
        let h = app.session.doc.history.clone();
        ui.horizontal(|ui| {
            if button(ui, Some(Icon::Plus), "Save This Version").on_hover_text("Keeps the document as it is now, inside the same file").clicked() {
                app.run_behind("version.save", json!({}));
            }
            if let Some(t) = app.past.busy() {
                ui.label(egui::RichText::new(t).color(theme::TEXT_DIM));
            }
        });
        ui.add_space(4.0);
        if h.versions.is_empty() {
            return note(ui, "Try something daring: save a version first, and come back to it whenever you like. Versions share what is the same, so they cost little space.");
        }
        self.version = self.version.take().filter(|v| h.versions.contains_key(v));
        let (picked, open) = cards(ui, h.versions.iter().rev().map(|(n, v)| (n.clone(), versions::ago(v.time), self.version.as_deref() == Some(n))).collect(), |ui, n| {
            let v = &h.versions[n];
            let id = Id::unique(("version", n, v.time, v.thumbnail.len()));
            let t: Option<TextureHandle> = ui.data(|d| d.get_temp(id));
            t.or_else(|| {
                let i = image::load_from_memory(&v.thumbnail).ok()?;
                let t = texture(ui.ctx(), &i.to_rgba8());
                ui.data_mut(|d| d.insert_temp(id, t.clone()));
                Some(t)
            })
        });
        if let Some(n) = picked {
            self.version = Some(n);
        }
        if let Some(n) = open {
            app.run_behind("version.open", json!({ "name": n }));
        }
        let Some(n) = self.version.clone() else { return };
        let v = h.versions[&n].clone();
        ui.add_space(6.0);
        egui::Frame::new().fill(theme::CARD).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let new = row(ui, "Name", |ui, r| fields::text(ui, Id::unique(("version-name", &n)), r, &n, "Version Name", "").value);
            if let Some(to) = new.filter(|t| !t.trim().is_empty()) {
                if app.run("version.rename", json!({ "name": n, "to": to })).is_some() {
                    self.version = Some(to);
                }
            }
            let new = row(ui, "Note", |ui, r| fields::text(ui, Id::unique(("version-note", &n)), r, &v.note, "Version Note", "what is special about it").value);
            if let Some(t) = new {
                app.run("version.rename", json!({ "name": n, "note": t }));
            }
            widgets::info_row(ui, "Has", &format!("{} objects, {} steps", v.doc.objects.len(), v.doc.history.folded + v.doc.history.steps.len()));
            ui.horizontal_wrapped(|ui| {
                if button(ui, Some(Icon::Folder), "Open").on_hover_text("The document as it was then. What is open now is kept as a version, if it is not one already").clicked() {
                    app.run_behind("version.open", json!({ "name": n }));
                }
                if button(ui, Some(Icon::Compare), "Compare with Now").clicked() {
                    let (a, b) = (v.doc.clone(), app.session.doc.clone());
                    app.compare(&format!("{n} and Now"), &a, &b, [&n, "Now"]);
                }
                let there: Vec<String> = app.session.doc.selection.objects.iter().filter(|o| v.doc.objects.contains_key(*o)).cloned().collect();
                if !there.is_empty() && button(ui, Some(Icon::Import), "Take Selected from It").on_hover_text(format!("{} as in \"{n}\", everything else stays", there.join(", "))).clicked() {
                    app.run("version.take", json!({ "from": n, "objects": there }));
                }
                if button(ui, Some(Icon::Trash), "Remove").clicked() {
                    app.run("version.remove", json!({ "versions": n }));
                }
            });
        });
    }

    // ------------------------------------------------ assets

    fn library(&mut self, ui: &mut Ui, app: &mut App) {
        let rev = app.session.revision();
        if self.asset.as_ref().is_none_or(|a| a.0 != rev) {
            let d = &app.session.doc;
            let found = d.selection.active.iter().chain(d.selection.objects.iter()).find_map(|o| recipe::made_with(d, o));
            self.asset = Some((rev, found.map(|(root, recipe, inputs)| Asset { root, recipe, inputs })));
        }
        if let Some(t) = app.past.busy() {
            ui.label(egui::RichText::new(t).color(theme::TEXT_DIM));
        }
        if let Some((_, Some(a))) = self.asset.take() {
            inputs(ui, app, &a);
            ui.add_space(6.0);
            self.asset = Some((rev, Some(a))).filter(|_| rev == app.session.revision());
        }
        self.search(ui, "Search the assets");
        let find: Vec<String> = self.find.to_lowercase().split_whitespace().map(String::from).collect();
        let (all, bad) = { let l = app.past.library(); (l.1.clone(), l.2.clone()) };
        let list: Vec<&(Arc<Recipe>, bool)> = all.iter().filter(|(r, _)| {
            let t = format!("{} {} {}", r.recipe, r.about, r.tags.join(" ")).to_lowercase();
            find.iter().all(|w| t.contains(w.as_str()))
        }).collect();
        if list.is_empty() {
            note(ui, "Nothing with this name. Pick steps on the first tab to make an asset of your own, or ask the assistant for one.");
        }
        let shown = self.shown.clone();
        let (picked, place) = cards(ui, list.iter().map(|(r, own)| (r.recipe.clone(), if *own { "yours".into() } else { String::new() }, shown.as_deref() == Some(&*r.recipe))).collect(), |_, n| {
            let (r, own) = list.iter().find(|x| x.0.recipe == n)?;
            app.thumb(r, *own)
        });
        let mut put = place;
        if let Some(n) = picked {
            self.shown = Some(n);
        }
        if let Some((r, own)) = self.shown.as_ref().and_then(|s| list.iter().find(|x| x.0.recipe == *s)) {
            ui.add_space(6.0);
            egui::Frame::new().fill(theme::CARD).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
                ui.label(egui::RichText::new(&r.recipe).font(theme::bold(13.0)).color(Color32::WHITE));
                note(ui, &r.about);
                note(ui, &format!("Adjustable: {}", r.inputs.keys().map(|k| meta::title(k).to_lowercase()).collect::<Vec<_>>().join(", ")));
                ui.horizontal_wrapped(|ui| {
                    if button(ui, Some(Icon::Plus), "Add to Scene").clicked() {
                        put = Some(r.recipe.clone());
                    }
                    if button(ui, Some(Icon::Grid), "Variants to Choose From").clicked() {
                        app.run_behind("version.vary", json!({ "recipe": r.recipe }));
                    }
                    if *own && button(ui, Some(Icon::Trash), "Delete").clicked() && app.run("recipe.delete", json!({ "name": r.recipe })).is_some() {
                        app.past.library = None;
                    }
                });
            });
        }
        if let Some(n) = put {
            let c = app.session.doc.scene.cursor_location;
            app.run("recipe.run", json!({ "name": n, "location": c }));
        }
        for b in &bad {
            ui.add(egui::Label::new(egui::RichText::new(b).color(theme::WARNING)).wrap());
        }
        let own = recipe::library_folder();
        note(ui, &format!("Your own assets are readable files in {}", own.display()));
    }

    // ------------------------------------------------ pages over the tabs

    /// Variants: click one to take it.
    fn sheet(&mut self, ui: &mut Ui, app: &mut App) {
        let Some(mut s) = app.past.sheet.take() else { return };
        let mut stay = true;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Choose One").font(theme::bold(13.0)).color(Color32::WHITE));
            right(ui, |ui| stay &= !icon_button(ui, Icon::Close, "Close the Variants").clicked());
        });
        let n = s.told.len().max(1);
        let columns = (n as f32).sqrt().ceil() as usize;
        let rows = n.div_ceil(columns);
        let size = s.picture.resolution_vec2();
        let k = (ui.available_width() / size.x).min(1.4);
        let (id, r) = ui.allocate_space(size * k);
        egui::Image::new(&s.picture).paint_at(ui, r);
        let cell = vec2(r.width() / columns as f32, r.height() / rows as f32);
        for i in 0..n {
            let c = Rect::from_min_size(r.min + vec2((i % columns) as f32 * cell.x, (i / columns) as f32 * cell.y), cell).shrink(1.0);
            let resp = ui.interact(c, id.with(i), Sense::click());
            let on = s.marked.contains(&(i + 1));
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Variant {}", i + 1)));
            if on || resp.hovered() {
                ui.painter().rect_stroke(c, 4.0, Stroke::new(2.0, if on { theme::ACTIVE } else { Color32::from_white_alpha(140) }), StrokeKind::Inside);
            }
            let t = &s.told[i];
            let told = |v: &Value| v.as_object().map(|o| o.iter().map(|(k, v)| format!("{}: {}", meta::title(k), plain(v))).collect::<Vec<_>>().join("\n")).unwrap_or_else(|| plain(v));
            let mut tip = [told(&t["inputs"]), told(&t["values"])].join("");
            if let Some(p) = t["problem"].as_str() {
                tip = format!("It does not work: {p}");
            }
            let resp = resp.on_hover_text(format!("{}\n\nClick to mark, double-click to take", if tip.is_empty() || tip == "null" { "As it is now".into() } else { tip }));
            if resp.double_clicked() {
                stay = app.run("version.pick", json!({ "number": i + 1 })).is_none();
            } else if resp.clicked() {
                match s.marked.iter().position(|m| *m == i + 1) {
                    Some(k) => drop(s.marked.remove(k)),
                    None => {
                        if s.marked.len() == 2 {
                            s.marked.remove(0);
                        }
                        s.marked.push(i + 1);
                    }
                }
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let busy = app.past.busy().is_some();
            if ui.add_enabled_ui(s.marked.len() == 1, |ui| button(ui, Some(Icon::Check), "Take It")).inner.on_disabled_hover_text("Mark one first").clicked() {
                stay = app.run("version.pick", json!({ "number": s.marked[0] })).is_none();
            }
            let recipe = s.told.iter().any(|t| t["inputs"].is_object());
            if recipe && ui.add_enabled_ui(s.marked.len() == 2 && !busy, |ui| button(ui, Some(Icon::Group), "Mix These Two")).inner.on_hover_text("Children of both, with a little chance of their own").on_disabled_hover_text("Mark two to get a mix of them").clicked() {
                app.run_behind("version.breed", json!({ "parents": s.marked, "seed": app.session.revision() }));
            }
            if !s.bred && ui.add_enabled_ui(!busy, |ui| button(ui, Some(Icon::Refresh), "Others")).inner.on_hover_text("New ones, by chance").clicked() {
                let mut p = s.params.clone();
                p["seed"] = json!(p["seed"].as_u64().unwrap_or(1) + 1);
                app.run_behind("version.vary", p);
            }
            if let Some(t) = app.past.busy() {
                ui.label(egui::RichText::new(t).color(theme::TEXT_DIM));
            }
        });
        if stay {
            app.past.sheet = Some(s);
        }
    }
    fn comparison(&mut self, ui: &mut Ui, app: &mut App) {
        let Some((title, mut p)) = app.past.compare.take() else { return };
        let mut stay = true;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&title).font(theme::bold(13.0)).color(Color32::WHITE));
            right(ui, |ui| stay = !icon_button(ui, Icon::Close, "Close the Comparison").clicked());
        });
        p.ui(ui);
        ui.add_space(4.0);
        if p.changes.is_empty() {
            note(ui, "They are the same.");
        }
        p.list(ui, 200);
        if stay {
            app.past.compare = Some((title, p));
        }
    }
    /// Which numbers of the steps can be set later?
    fn making(&mut self, ui: &mut Ui, app: &mut App) {
        let Some(mut m) = self.making.take() else { return };
        let mut stay = true;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("New Asset from {} Step{}", m.steps.len(), if m.steps.len() == 1 { "" } else { "s" })).font(theme::bold(13.0)).color(Color32::WHITE));
            right(ui, |ui| stay = !icon_button(ui, Icon::Close, "Cancel the Asset").clicked());
        });
        ui.spacing_mut().item_spacing.y = 4.0;
        if let Some(t) = row(ui, "Name", |ui, r| fields::text(ui, Id::unique("asset-name"), r, &m.name, "Asset Name", "Garden Lamp").value) {
            m.name = t;
        }
        if let Some(t) = row(ui, "What It Is", |ui, r| fields::text(ui, Id::unique("asset-about"), r, &m.about, "Asset Description", "for searching").value) {
            m.about = t;
        }
        ui.add_space(4.0);
        note(ui, "Tick what should be adjustable, and give it a name:");
        for (i, (on, at, v, name)) in m.values.iter_mut().enumerate() {
            let (_, r) = ui.allocate_space(vec2(ui.available_width(), theme::ROW));
            let half = r.left() + r.width() * 0.56;
            if fields::check_named(ui, Id::unique(("asset-value", i)), r.with_max_x(half), *on, &format!("{}  {}", label_of(at), plain(v)), at, None).clicked() {
                *on = !*on;
            }
            if *on && let Some(t) = fields::text(ui, Id::unique(("asset-input", i)), r.with_min_x(half + 4.0), name, &format!("Name of {at}"), "").value {
                *name = t.trim().to_lowercase().replace(' ', "_");
            }
        }
        ui.add_space(6.0);
        let ok = !m.name.trim().is_empty();
        if ui.add_enabled_ui(ok, |ui| wide_button(ui, Some(Icon::Save), "Save to the Library")).inner.on_disabled_hover_text("Give it a name first").clicked() {
            let mut inputs = Map::new();
            for (_, at, v, name) in m.values.iter().filter(|v| v.0) {
                let mut i = json!({ "value": v, "sets": [at] });
                if let Some(x) = v.as_f64() {
                    let (lo, hi) = if x > 0.0 { (x * 0.25, x * 4.0) } else if x < 0.0 { (x * 4.0, x * 0.25) } else { (-1.0, 1.0) };
                    (i["min"], i["max"]) = (json!((lo * 1e4).round() / 1e4), json!((hi * 1e4).round() / 1e4));
                    // a size of 2 is written like a count of 2
                    if !v.is_f64() && ["count", "segments", "rings", "sides", "levels", "seed", "cuts", "vertices", "copies", "steps"].iter().any(|k| at.ends_with(k)) {
                        (i["min"], i["max"], i["unit"]) = (json!(lo.floor()), json!(hi.ceil()), json!("count"));
                    }
                } else if v.is_string() {
                    i["unit"] = json!("color");
                }
                inputs.insert(if name.is_empty() { format!("value_{}", inputs.len() + 1) } else { name.clone() }, i);
            }
            if app.run("recipe.save", json!({ "name": m.name.trim(), "about": m.about, "steps": m.steps, "inputs": inputs })).is_some() {
                app.say(MessageKind::Info, format!("\"{}\" is in the library now", m.name.trim()));
                app.past.library = None;
                (self.tab, self.shown) = (Tab::Library, Some(m.name.trim().into()));
                stay = false;
            }
        }
        if stay {
            self.making = Some(m);
        }
    }
}
impl Making {
    fn from(h: &genga_core::History, picked: &[usize]) -> Making {
        let mut values = vec![];
        for (k, n) in picked.iter().enumerate() {
            let s = &h.steps[n - h.folded - 1];
            walk(&s.params, &mut format!("{}", k + 1), &mut |at, v| {
                let color = v.as_str().is_some_and(|t| t.starts_with('#'));
                if (v.is_number() || color) && values.len() < 60 {
                    let last = at.rsplit('.').next().unwrap_or("").to_string();
                    let axis = last.split_once('[').and_then(|x| ["x", "y", "z"].get(x.1.trim_end_matches(']').parse::<usize>().ok()?)).map(|a| format!("_{a}")).unwrap_or_default();
                    let base = format!("{}{axis}", last.split('[').next().unwrap_or("value"));
                    let name = genga_core::unique_name(&base, |n| values.iter().any(|v: &(bool, String, Value, String)| v.3 == n)).replace('.', "_");
                    values.push((false, at.to_string(), v.clone(), name));
                }
            });
        }
        Making { name: String::new(), about: String::new(), steps: picked.to_vec(), values }
    }
}
fn walk(v: &Value, at: &mut String, f: &mut dyn FnMut(&str, &Value)) {
    let n = at.len();
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                at.push('.');
                at.push_str(k);
                walk(v, at, f);
                at.truncate(n);
            }
        }
        // long lists are drawings, not settings
        Value::Array(a) if a.len() <= 4 || a.iter().any(|x| x.is_object()) => {
            for (i, v) in a.iter().enumerate() {
                at.push_str(&format!("[{i}]"));
                walk(v, at, f);
                at.truncate(n);
            }
        }
        Value::Array(_) => {}
        v => f(at, v),
    }
}
/// "2.size[0]" -> "Step 2, Size X"
fn label_of(at: &str) -> String {
    let (n, rest) = at.split_once('.').unwrap_or(("", at));
    let t: Vec<String> = rest.split('.').map(|p| match p.split_once('[') {
        Some((a, i)) => format!("{} {}", meta::title(a), i.trim_end_matches(']').parse::<usize>().ok().and_then(|i| ["X", "Y", "Z"].get(i).map(|x| x.to_string())).unwrap_or(i.trim_end_matches(']').into())),
        None => meta::title(p),
    }).collect();
    format!("{n}  {}", t.join(" "))
}
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |x| format!("{}", (x * 1000.0).round() / 1000.0)),
        v => genga_core::file::compact(v),
    }
}
fn hex([r, g, b, _]: [f32; 4]) -> String {
    let [r, g, b] = genga_core::color::linear_to_srgb8([r, g, b]);
    format!("#{r:02x}{g:02x}{b:02x}")
}
/// Cards in as many columns as fit. Returns the one clicked and the one double-clicked.
fn cards(ui: &mut Ui, items: Vec<(String, String, bool)>, mut picture: impl FnMut(&Ui, &str) -> Option<TextureHandle>) -> (Option<String>, Option<String>) {
    let (mut one, mut two) = (None, None);
    let width = ui.available_width();
    let columns = ((width + 6.0) / 116.0).floor().max(1.0);
    let w = ((width + 6.0) / columns - 6.0).min(190.0);
    let size = vec2(w, (w * 0.66).round() + 20.0);
    let rows = items.chunks(columns as usize);
    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
    for line in rows {
        ui.horizontal(|ui| {
            for (name, side, on) in line {
                let (id, r) = ui.allocate_space(size);
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let resp = ui.interact(r, id.with(name), Sense::click());
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, *on, name));
                let p = ui.painter();
                p.rect_filled(r, 5.0, if *on { theme::SELECT_ROW } else if resp.hovered() { theme::PANEL_HEAD } else { theme::CARD });
                let i = Rect::from_min_size(r.min + vec2(2.0, 2.0), vec2(size.x - 4.0, size.y - 22.0));
                match picture(ui, name) {
                    Some(t) => {
                        // fill the card, cut what is too much
                        let s = t.resolution_vec2();
                        let k = (i.width() / s.x).max(i.height() / s.y);
                        let cut = (Vec2::splat(1.0) - i.size() / (s * k)) / 2.0;
                        egui::Image::new(&t).uv(Rect::from_min_max(pos2(cut.x, cut.y), pos2(1.0 - cut.x, 1.0 - cut.y))).corner_radius(CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }).paint_at(ui, i);
                    }
                    None => {
                        p.rect_filled(i, 4.0, theme::WELL);
                        Icon::Package.paint(p, Rect::from_center_size(i.center(), vec2(18.0, 18.0)), theme::TEXT_DIM);
                    }
                }
                let y = r.bottom() - 10.0;
                let used = if side.is_empty() || size.x < 90.0 { 0.0 } else { small(ui, pos2(r.right() - 5.0, y), Align2::RIGHT_CENTER, side, theme::TEXT_DIM).width() + 6.0 };
                let g = fields::cut(ui.painter(), name, theme::font(), theme::TEXT, size.x - 10.0 - used);
                ui.painter().galley(pos2(r.left() + 5.0, y - g.size().y / 2.0), g, theme::TEXT);
                if resp.double_clicked() {
                    two = Some(name.clone());
                } else if resp.clicked() {
                    one = Some(name.clone());
                }
            }
        });
    }
    (one, two)
}

/// Inputs of an asset in the scene: drag, and it is built again.
fn inputs(ui: &mut Ui, app: &mut App, a: &Asset) {
    let mut new: Option<(String, Value)> = None;
    section_with(ui, "asset-inputs", &a.root, Some(Icon::Package), true, |_, _| {}, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (k, i) in &a.recipe.inputs {
            let now = a.inputs.get(k).unwrap_or(&i.value).clone();
            let label = if i.unit == "degrees" { format!("{} (°)", meta::title(k)) } else { meta::title(k) };
            let id = Id::unique(("asset", &a.root, k));
            let got = row(ui, &label, |ui, r| {
                let (v, resp) = if !i.options.is_empty() {
                    let o: Vec<(String, String)> = i.options.iter().map(|o| (plain(o), meta::title(&plain(o)))).collect();
                    let e = fields::choice(ui, id, r, &plain(&now), &o, &label, None);
                    (e.value.and_then(|v| i.options.iter().find(|o| plain(o) == v).cloned()), e.response)
                } else if i.is_color() {
                    let c = genga_core::color::parse_color(&now).unwrap_or([0.5, 0.5, 0.5, 1.0]);
                    let doc = &app.session.doc;
                    let e = fields::color(ui, id, r, c, false, &label, None, &|| widgets::palette(doc));
                    (e.value.map(|c| json!(hex(c))), e.response)
                } else if let Value::Bool(on) = now {
                    let q = fields::check_named(ui, id, r, on, "", &label, None);
                    (q.clicked().then(|| json!(!on)), q)
                } else if let Some(x) = now.as_f64() {
                    let unit = if i.unit == "m" { calc::Unit::Length } else { calc::Unit::None };
                    let spec = Spec { min: i.min.unwrap_or(f64::NEG_INFINITY), max: i.max.unwrap_or(f64::INFINITY), slider: i.min.zip(i.max), unit, decimals: if i.is_whole() { 0 } else { 3 }, ..Default::default() };
                    let e = fields::number(ui, id, r, x, &Number { whole: i.is_whole(), ..Number::new(&label, &spec) });
                    // short numbers: these end up in files and are read
                    (e.value.map(|v| if i.is_whole() { json!(v as i64) } else { json!((v * 1e4).round() / 1e4) }), e.response)
                } else {
                    let e = fields::text(ui, id, r, &plain(&now), &label, "");
                    (e.value.map(|t| json!(t)), e.response)
                };
                if !i.about.is_empty() {
                    resp.on_hover_text(&i.about);
                }
                v
            });
            if let Some(v) = got {
                new = Some((k.clone(), v));
            }
        }
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            if button(ui, Some(Icon::Grid), "Variants").on_hover_text("Nine others to choose from").clicked() {
                app.run_behind("version.vary", json!({ "object": a.root }));
            }
            if button(ui, Some(Icon::Undo), "Defaults").on_hover_text("All inputs as the recipe has them").clicked() {
                let all: Map<String, Value> = a.recipe.inputs.iter().map(|(k, i)| (k.clone(), i.value.clone())).collect();
                app.run("recipe.set", json!({ "objects": a.root, "inputs": all }));
            }
            if button(ui, Some(Icon::Unlink), "Unlink").on_hover_text("Plain objects from now on, without inputs").clicked() {
                app.run("recipe.unlink", json!({ "objects": a.root }));
            }
        });
    });
    if let Some((k, v)) = new {
        app.amend(format!("{} {k}", a.root), "recipe.set", json!({ "objects": a.root, "inputs": { k: v } }));
    }
}

/// Changes made by dragging and typing, as rows: number, colour, switch or text by path.
fn patch_rows(ui: &mut Ui, params: &Value) -> Option<Value> {
    let mut new = None;
    ui.spacing_mut().item_spacing.y = 3.0;
    let spec = Spec::default();
    let mut shown = 0;
    for (kind, names) in params["data"].as_object().into_iter().flatten() {
        let blocks: Vec<(String, &Value, String)> = match names.as_object() {
            Some(o) if kind != "scene" => o.iter().map(|(n, v)| (n.clone(), v, format!("/data/{}/{}", esc(kind), esc(n)))).collect(),
            _ => vec![("Scene".into(), names, format!("/data/{}", esc(kind)))],
        };
        for (name, v, at) in blocks {
            ui.label(egui::RichText::new(&name).font(theme::bold(theme::TEXT_SIZE)));
            if v.is_null() {
                note(ui, "removed");
            }
            leaves(v, &at, &mut |at, v| {
                shown += 1;
                if shown > 120 {
                    return;
                }
                let path = at.split('/').skip(if kind == "scene" { 3 } else { 4 }).collect::<Vec<_>>().join(".");
                let label = meta::label(&path);
                let id = Id::unique(("patch", at));
                row(ui, &label, |ui, r| match v {
                    Value::Array(a) => {
                        let w = r.width() / a.len() as f32;
                        for (i, x) in a.iter().enumerate() {
                            let c = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w - 1.0, r.height()));
                            let axis = ["X", "Y", "Z", "W"].get(i).copied().unwrap_or("");
                            let e = fields::number(ui, id.with(i), c, x.as_f64().unwrap_or(0.0), &Number::new(&format!("{label} {axis}"), &spec));
                            if let Some(n) = e.value {
                                new = Some((format!("{at}/{i}"), json!(n)));
                            }
                        }
                    }
                    Value::Number(x) => {
                        if let Some(n) = fields::number(ui, id, r, x.as_f64().unwrap_or(0.0), &Number { whole: !x.is_f64(), ..Number::new(&label, &spec) }).value {
                            new = Some((at.to_string(), if x.is_f64() { json!(n) } else { json!(n.round() as i64) }));
                        }
                    }
                    Value::Bool(on) => {
                        if fields::check_named(ui, id, r, *on, "", &label, None).clicked() {
                            new = Some((at.to_string(), json!(!on)));
                        }
                    }
                    v => {
                        let g = fields::cut(ui.painter(), &plain(v), theme::font(), theme::TEXT_DIM, r.width());
                        ui.painter().galley(pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
                    }
                });
            });
        }
    }
    if !params["select"].is_null() {
        note(ui, "The selection changed too.");
    }
    let (at, v) = new?;
    let mut p = params.clone();
    *p.pointer_mut(&at)? = v;
    Some(p)
}
fn esc(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
fn leaves(v: &Value, at: &str, f: &mut dyn FnMut(&str, &Value)) {
    match v {
        Value::Object(o) => o.iter().for_each(|(k, v)| leaves(v, &format!("{at}/{}", esc(k)), f)),
        Value::Array(a) if a.len() > 4 || a.is_empty() || !a.iter().all(|x| x.is_number()) => f(at, &json!(format!("{} values", a.len()))),
        Value::Null => {}
        v => f(at, v),
    }
}

impl Editor for History {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        self.tabs(ui);
        right(ui, |ui| {
            let h = &app.session.doc.history;
            let bad = h.steps.iter().filter(|s| s.problem.is_some() && !s.off).count();
            if self.tab == Tab::Steps && bad > 0 {
                ui.label(egui::RichText::new(format!("{bad} left out")).color(theme::WARNING)).on_hover_text("Steps that no longer work after a change before them. Click one to see why");
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, theme::PANEL);
        let page = if app.past.compare.is_some() { 1 } else if app.past.sheet.is_some() { 2 } else if self.making.is_some() { 3 } else { 0 };
        if page > 0 && !fields::is_typing(ui.ctx()) && ui.rect_contains_pointer(all) && ui.input(|i| i.key_pressed(Key::Escape)) {
            match page {
                1 => app.past.compare = None,
                2 => app.past.sheet = None,
                _ => self.making = None,
            }
        }
        if page == 0 && self.tab == Tab::Steps {
            return self.steps(ui, app);
        }
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt(("page", page)).max_rect(all.shrink2(vec2(8.0, 6.0))));
        egui::ScrollArea::vertical().id_salt(("history", app.area, page, self.tab as u8)).auto_shrink([false, false]).show(&mut u, |ui| {
            ui.set_width(ui.available_width() - 4.0);
            match (page, self.tab) {
                (1, _) => self.comparison(ui, app),
                (2, _) => self.sheet(ui, app),
                (3, _) => self.making(ui, app),
                (_, Tab::Versions) => self.versions(ui, app),
                _ => self.library(ui, app),
            }
        });
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        match self.tab {
            Tab::Steps => vec![("Click", "Change a Step".into()), ("Shift Click", "Pick a Range".into())],
            Tab::Versions => vec![("Click", "Details".into()), ("Double Click", "Open".into())],
            Tab::Library => vec![("Click", "Details".into()), ("Double Click", "Add to Scene".into())],
        }
    }
    fn save(&self) -> Value {
        json!({ "tab": TABS.iter().find(|t| t.0 == self.tab).unwrap().1 })
    }
    fn load(&mut self, v: &Value) {
        if let Some(t) = TABS.iter().find(|t| v["tab"] == t.1) {
            self.tab = t.0;
        }
    }
}
