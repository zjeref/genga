//! How the window is divided: workspaces, areas, borders, corners. The bars around it are in
//! [`crate::menus`].

use crate::{fields, icons::Icon, *};
use egui::{Align, Color32, CursorIcon, Id, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use std::sync::atomic::{AtomicU64, Ordering};

/// How the window is divided. Areas can be split and joined; each has a header with the editor
/// switcher, as in Blender.
pub struct Layout {
    /// The workspace on the screen.
    pub root: Node,
    pub active: usize,
    /// Trees of the workspaces that are not on the screen; `None` = never opened.
    others: Vec<Option<Node>>,
    /// this area fills the window
    maximized: Option<u64>,
    /// the area under the mouse, or the last one that was
    pub hovered: u64,
    corner: Option<Corner>,
    /// request of a menu, carried out between frames
    todo: Vec<Change>,
}
pub enum Node {
    Area(Area),
    /// `ratio` is the share of `a`; `vertical` = a dividing line that runs up and down
    Split { vertical: bool, ratio: f32, a: Box<Node>, b: Box<Node> },
}
pub struct Area {
    pub id: u64,
    pub kind: EditorKind,
    pub editor: Box<dyn Editor>,
    /// width of the header's contents and how far it is scrolled
    head: (f32, f32),
    /// where it was drawn last, header included
    pub rect: Rect,
}
impl Area {
    pub fn new(kind: EditorKind) -> Area {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Area { id: NEXT.fetch_add(1, Ordering::Relaxed), kind, editor: kind.make(), head: (0.0, 0.0), rect: Rect::NOTHING }
    }
    pub fn with(kind: EditorKind, state: &Value) -> Area {
        let mut a = Self::new(kind);
        a.editor.load(state);
        a
    }
}
/// Holds the place of an editor while it is being drawn.
struct Away;
impl Editor for Away {
    fn ui(&mut self, _: &mut Ui, _: &mut App) {}
}
fn hole() -> Node {
    Node::Area(Area { id: 0, kind: EditorKind::Log, editor: Box::new(Away), head: (0.0, 0.0), rect: Rect::NOTHING })
}
/// A corner being dragged, and what would happen on release.
struct Corner {
    from: u64,
    start: egui::Pos2,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}
#[derive(Clone, Copy, Debug)]
enum Change {
    /// divide an area at this share of it
    Split(u64, bool, f32),
    Close(u64),
    /// swap the two sides of the split whose first area is this
    Swap(u64, u64),
    Dock { from: u64, to: u64, side: Side },
    Kind(u64, EditorKind),
}

/// Not in the row, only in the list at its end.
pub const TUCKED_AWAY: &[&str] = &["Film"];
pub const WORKSPACES: &[&str] = &["Assets", "Layout", "Modeling", "Sculpting", "UV", "Shading", "Animation", "Rendering", "Film", "Scripting", "Agent"];

fn split(vertical: bool, ratio: f32, a: Node, b: Node) -> Node {
    Node::Split { vertical, ratio, a: Box::new(a), b: Box::new(b) }
}
/// The ready layout of a workspace.
pub fn ready(name: &str) -> Node {
    use EditorKind::*;
    let area = |k| Node::Area(Area::new(k));
    let with = |k, v: Value| Node::Area(Area::with(k, &v));
    let side = |tab: &str| split(false, 0.32, area(Outliner), with(Properties, json!({ "tab": tab })));
    match name {
        "Assets" => area(Assets),
        "Modeling" => split(true, 0.79, area(View3D), side("modifiers")),
        "Sculpting" => split(true, 0.82, with(View3D, json!({ "shading": "solid" })), side("object")),
        "UV" => split(true, 0.8, split(true, 0.5, area(Uv), area(View3D)), side("data")),
        "Shading" => split(true, 0.79, split(false, 0.52, with(View3D, json!({ "shading": "material" })), area(Nodes)), side("material")),
        "Animation" => split(true, 0.8, split(false, 0.56, split(true, 0.42, with(View3D, json!({ "camera": true })), area(View3D)), split(false, 0.66, area(DopeSheet), area(Timeline))), side("object")),
        "Rendering" => split(true, 0.79, split(false, 0.94, area(Image), area(Timeline)), side("render")),
        "Film" => split(true, 0.8, split(false, 0.52, with(View3D, json!({ "camera": true, "shading": "material" })), split(false, 0.82, area(Sequencer), area(Timeline))), side("output")),
        "Scripting" => split(true, 0.42, split(false, 0.55, area(View3D), split(true, 0.5, area(Log), area(Outliner))), with(Python, json!({ "view": "both" }))),
        "Agent" => split(true, 0.7, split(false, 0.78, with(View3D, json!({ "shading": "material" })), split(true, 0.5, area(Timeline), with(Log, json!({ "view": "agent" })))), split(false, 0.36, area(History), area(Assistant))),
        _ => split(true, 0.79, split(false, 0.87, area(View3D), area(Timeline)), side("object")),
    }
}
impl Default for Layout {
    fn default() -> Self {
        Layout { root: ready("Assets"), active: 0, others: WORKSPACES.iter().map(|_| None).collect(), maximized: None, hovered: 0, corner: None, todo: vec![] }
    }
}

impl Layout {
    // ------------------------------------------------ workspaces

    pub fn workspace(&self) -> &'static str {
        WORKSPACES[self.active]
    }
    pub fn open_workspace(&mut self, i: usize) {
        if i != self.active && i < WORKSPACES.len() {
            let new = self.others[i].take().unwrap_or_else(|| ready(WORKSPACES[i]));
            self.others[self.active] = Some(std::mem::replace(&mut self.root, new));
            self.active = i;
            self.maximized = None;
            self.corner = None;
        }
    }
    /// Open a workspace by name.
    pub fn go(&mut self, name: &str) {
        if let Some(i) = WORKSPACES.iter().position(|w| *w == name) {
            self.open_workspace(i);
        }
    }
    pub fn step_workspace(&mut self, by: i32) {
        let n = WORKSPACES.len() as i32;
        let next = (1..n).map(|k| (self.active as i32 + by * k).rem_euclid(n) as usize).find(|i| !TUCKED_AWAY.contains(&WORKSPACES[*i]));
        self.open_workspace(next.unwrap_or(0));
    }
    /// The active workspace as it was in the beginning.
    pub fn reset(&mut self) {
        self.root = ready(self.workspace());
        self.maximized = None;
    }
    pub fn toggle_maximize(&mut self) {
        self.maximized = if self.maximized.is_some() { None } else { self.area(self.hovered).map(|a| a.id) };
    }
    pub fn is_maximized(&self) -> bool {
        self.maximized.is_some()
    }

    // ------------------------------------------------ areas

    pub fn areas(&self) -> Vec<&Area> {
        fn walk<'a>(n: &'a Node, out: &mut Vec<&'a Area>) {
            match n {
                Node::Area(a) => out.push(a),
                Node::Split { a, b, .. } => {
                    walk(a, out);
                    walk(b, out);
                }
            }
        }
        let mut out = vec![];
        walk(&self.root, &mut out);
        out
    }
    /// Is a tool running that owns mouse and keys (moving, cutting...)?
    pub fn busy(&self) -> bool {
        self.areas().iter().any(|a| a.editor.modal())
    }
    pub fn area(&self, id: u64) -> Option<&Area> {
        self.areas().into_iter().find(|a| a.id == id)
    }
    pub fn area_mut(&mut self, id: u64) -> Option<&mut Area> {
        match find(&mut self.root, id)? {
            Node::Area(a) => Some(a),
            _ => None,
        }
    }
    /// The area of this kind a command should go to: under the mouse, else the first one.
    pub fn area_for(&self, kinds: &[EditorKind]) -> Option<u64> {
        let all = self.areas();
        let hit = all.iter().find(|a| a.id == self.hovered && kinds.contains(&a.kind));
        hit.or_else(|| all.iter().find(|a| kinds.contains(&a.kind))).map(|a| a.id)
    }
    /// Show this editor somewhere: an area that already has it, else the biggest one that is no 3D view.
    pub fn reveal(&mut self, kind: EditorKind) -> u64 {
        if let Some(id) = self.area_for(&[kind]) {
            if self.maximized.is_some() {
                self.maximized = Some(id);
            }
            return id;
        }
        let mut sizes = vec![];
        places(&self.root, Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0)), &mut sizes, &mut vec![]);
        let big = |v3d: bool| sizes.iter().filter(|(id, _)| self.area(*id).is_some_and(|a| v3d || a.kind != EditorKind::View3D)).max_by(|a, b| a.1.area().total_cmp(&b.1.area())).map(|a| a.0);
        // a strip such as the timeline is no place for a picture
        let id = big(false).filter(|id| sizes.iter().any(|(i, r)| i == id && r.height() > 250.0 && r.width() > 500.0)).or_else(|| big(true)).unwrap_or(0);
        self.set_kind(id, kind);
        id
    }
    pub fn set_kind(&mut self, id: u64, kind: EditorKind) {
        if let Some(a) = self.area_mut(id).filter(|a| a.kind != kind) {
            // the number changes with the editor
            *a = Area::new(kind);
            let new = a.id;
            for x in [&mut self.hovered].into_iter().chain(self.maximized.as_mut()) {
                if *x == id {
                    *x = new;
                }
            }
        }
    }
    /// Divide an area in two; the new half shows the same editor.
    pub fn split_area(&mut self, id: u64, vertical: bool, ratio: f32) {
        if let Some(n) = find(&mut self.root, id) {
            let Node::Area(a) = &*n else { return };
            let twin = Node::Area(Area::with(a.kind, &a.editor.save()));
            let old = std::mem::replace(n, hole());
            *n = split(vertical, ratio, old, twin);
        }
    }
    /// Close an area: its neighbour takes the space. The last one stays.
    pub fn close(&mut self, id: u64) -> Option<Area> {
        fn cut(n: &mut Node, id: u64) -> Option<Area> {
            let Node::Split { a, b, .. } = n else { return None };
            let is = |n: &Node| matches!(n, Node::Area(x) if x.id == id);
            let (gone, keep) = match (is(a), is(b)) {
                (true, _) => (a, b),
                (_, true) => (b, a),
                _ => return cut(a, id).or_else(|| cut(b, id)),
            };
            let (gone, keep) = (std::mem::replace(&mut **gone, hole()), std::mem::replace(&mut **keep, hole()));
            *n = keep;
            match gone {
                Node::Area(g) => Some(g),
                _ => None,
            }
        }
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        cut(&mut self.root, id)
    }
    /// Move an area to a side of another one, or into its place.
    pub fn dock(&mut self, from: u64, to: u64, side: Side) {
        if from == to || self.area(to).is_none() {
            return;
        }
        let Some(area) = self.close(from) else { return };
        let Some(n) = find(&mut self.root, to) else { return };
        if side == Side::Center {
            *n = Node::Area(area);
            return;
        }
        let old = std::mem::replace(n, hole());
        let (new, vertical) = (Node::Area(area), matches!(side, Side::Left | Side::Right));
        *n = if matches!(side, Side::Left | Side::Top) { split(vertical, 0.5, new, old) } else { split(vertical, 0.5, old, new) };
    }
    fn swap(&mut self, x: u64, y: u64) {
        fn walk(n: &mut Node, x: u64, y: u64) {
            if let Node::Split { a, b, .. } = n {
                if first(a) == x && first(b) == y {
                    std::mem::swap(a, b);
                } else {
                    walk(a, x, y);
                    walk(b, x, y);
                }
            }
        }
        walk(&mut self.root, x, y);
    }
    fn apply(&mut self, c: Change) {
        match c {
            Change::Split(id, v, r) => self.split_area(id, v, r),
            Change::Close(id) => drop(self.close(id)),
            Change::Swap(a, b) => self.swap(a, b),
            Change::Dock { from, to, side } => self.dock(from, to, side),
            Change::Kind(id, k) => self.set_kind(id, k),
        }
    }

    // ------------------------------------------------ keeping

    pub fn to_value(&self) -> Value {
        let w: serde_json::Map<String, Value> = WORKSPACES.iter().enumerate().filter_map(|(i, n)| Some((n.to_string(), save_node(if i == self.active { &self.root } else { self.others[i].as_ref()? })))).collect();
        json!({ "active": self.workspace(), "workspaces": w })
    }
    pub fn from_value(v: &Value) -> Layout {
        let mut l = Layout::default();
        for (i, n) in WORKSPACES.iter().enumerate() {
            l.others[i] = load_node(&v["workspaces"][*n], 0);
        }
        // saved before there was a page for assets: show it once
        let old = v["workspaces"].is_object() && v["workspaces"][WORKSPACES[0]].is_null() && v["active"] != WORKSPACES[0];
        l.active = WORKSPACES.iter().position(|w| Some(*w) == v["active"].as_str() && !old).unwrap_or(0);
        l.root = l.others[l.active].take().unwrap_or_else(|| ready(WORKSPACES[l.active]));
        l
    }
    pub fn load(p: &prefs::Prefs) -> Layout {
        let v = p.home.as_ref().and_then(|h| std::fs::read_to_string(h.join("layout.json")).ok()).and_then(|s| s.parse::<Value>().ok());
        v.map_or_else(Layout::default, |v| Self::from_value(&v))
    }
    pub fn save(&self, p: &prefs::Prefs) {
        if let Some(h) = &p.home {
            prefs::write(&h.join("layout.json"), &serde_json::to_string_pretty(&self.to_value()).unwrap_or_default());
        }
    }
}
fn find(n: &mut Node, id: u64) -> Option<&mut Node> {
    if matches!(n, Node::Area(a) if a.id == id) {
        return Some(n);
    }
    match n {
        Node::Split { a, b, .. } => match find(a, id) {
            Some(x) => Some(x),
            None => find(b, id),
        },
        _ => None,
    }
}
fn first(n: &Node) -> u64 {
    match n {
        Node::Area(a) => a.id,
        Node::Split { a, .. } => first(a),
    }
}
fn save_node(n: &Node) -> Value {
    match n {
        Node::Area(a) => json!({ "editor": a.kind.id(), "state": a.editor.save() }),
        Node::Split { vertical, ratio, a, b } => json!({ "split": if *vertical { "columns" } else { "rows" }, "ratio": ratio, "a": save_node(a), "b": save_node(b) }),
    }
}
fn load_node(v: &Value, depth: usize) -> Option<Node> {
    if let Some(k) = v["editor"].as_str() {
        return Some(Node::Area(Area::with(EditorKind::from_id(k)?, &v["state"])));
    }
    let s = v["split"].as_str().filter(|_| depth < 12)?;
    Some(split(s == "columns", (v["ratio"].as_f64()? as f32).clamp(0.02, 0.98), load_node(&v["a"], depth + 1)?, load_node(&v["b"], depth + 1)?))
}

// ---------------------------------------------------------------- drawing

const GAP: f32 = 3.0;
pub const HEADER: f32 = 27.0;
const MIN: f32 = 60.0;

/// A dividing line: the way to its split, its rectangle, that of the whole split.
struct Bar {
    path: Vec<bool>,
    vertical: bool,
    r: Rect,
    whole: Rect,
    /// first areas of both sides, and whether a side is a single area
    ab: [(u64, bool); 2],
}
fn places(n: &Node, r: Rect, out: &mut Vec<(u64, Rect)>, bars: &mut Vec<Bar>) {
    fn walk(n: &Node, r: Rect, path: Vec<bool>, out: &mut Vec<(u64, Rect)>, bars: &mut Vec<Bar>) {
        match n {
            Node::Area(a) => out.push((a.id, r)),
            Node::Split { vertical, ratio, a, b } => {
                let g = GAP / 2.0;
                let (ra, rb, bar) = if *vertical {
                    let at = (r.left() + r.width() * ratio).round();
                    (r.with_max_x(at - g), r.with_min_x(at + g), Rect::from_x_y_ranges(at - GAP..=at + GAP, r.y_range()))
                } else {
                    let mut at = (r.top() + r.height() * ratio).round();
                    // too low to show anything: only its header, folded away
                    if r.bottom() - at < HEADER + 22.0 && matches!(**b, Node::Area(_)) {
                        at = (r.bottom() - HEADER - g).max(at).round();
                    }
                    (r.with_max_y(at - g), r.with_min_y(at + g), Rect::from_x_y_ranges(r.x_range(), at - GAP..=at + GAP))
                };
                let single = |n: &Node| (first(n), matches!(n, Node::Area(_)));
                bars.push(Bar { path: path.clone(), vertical: *vertical, r: bar, whole: r, ab: [single(a), single(b)] });
                let go = |s| path.iter().copied().chain([s]).collect::<Vec<_>>();
                walk(a, ra, go(false), out, bars);
                walk(b, rb, go(true), out, bars);
            }
        }
    }
    walk(n, r, vec![], out, bars);
}

/// The whole window.
pub fn show(ui: &mut Ui, app: &mut App) {
    let all = ui.max_rect();
    ui.painter().rect_filled(all, 0.0, theme::GAP);
    let blocked = app.dialog.as_ref().is_some_and(|d| d.modal());
    let top = all.with_max_y(all.top() + menus::TOP);
    let bottom = all.with_min_y(all.bottom() - menus::STATUS);
    menus::top_bar(ui, app, top);
    let r = Rect::from_min_max(pos2(all.left(), top.bottom()), pos2(all.right(), bottom.top()));
    let (mut areas, mut bars) = (vec![], vec![]);
    match app.layout.maximized.filter(|id| app.layout.area(*id).is_some()) {
        Some(id) => areas.push((id, r)),
        None => {
            app.layout.maximized = None;
            places(&app.layout.root, r, &mut areas, &mut bars);
        }
    }
    let pointer = ui.input(|i| i.pointer.latest_pos());
    // while a button is down the area keeps the mouse
    if ui.input(|i| !i.pointer.any_down()) && !blocked {
        if let Some((id, _)) = areas.iter().find(|a| pointer.is_some_and(|p| a.1.contains(p))) {
            app.layout.hovered = *id;
        }
    }
    if app.layout.area(app.layout.hovered).is_none() {
        app.layout.hovered = areas.first().map_or(0, |a| a.0);
    }
    for (id, r) in &areas {
        area(ui, app, *id, *r);
    }
    app.area = 0;
    for b in bars {
        border(ui, app, b);
    }
    corners(ui, app, &areas);
    menus::status_bar(ui, app, bottom);
    menus::adjust_box(ui, app, &areas);
    menus::toasts(ui, app, r);
    dialogs::show(ui, app);
    keys(ui, app);
    for c in std::mem::take(&mut app.layout.todo) {
        app.layout.apply(c);
        ui.ctx().request_repaint();
    }
    // commands for the editors, now that nothing is being drawn
    for id in std::mem::take(&mut app.commands) {
        let Some(c) = app.keymap.get(id).copied() else { continue };
        let Some(a) = app.layout.area_for(c.ctx.editors()) else {
            app.say(app::MessageKind::Info, format!("{}: open a {} first", c.label, c.ctx.label()));
            continue;
        };
        let done = with_editor(app, a, |e, app| e.command(id, app));
        if done == Some(false) {
            app.say(app::MessageKind::Info, format!("\"{}\" is not available here", c.label));
        }
        ui.ctx().request_repaint();
    }
}
/// Work with an editor and the app at the same time: it steps out of the layout meanwhile.
pub fn with_editor<R>(app: &mut App, id: u64, f: impl FnOnce(&mut Box<dyn Editor>, &mut App) -> R) -> Option<R> {
    let mut e = std::mem::replace(&mut app.layout.area_mut(id)?.editor, Box::new(Away));
    let before = std::mem::replace(&mut app.area, id);
    let r = f(&mut e, app);
    app.area = before;
    // it may have been replaced meanwhile
    if let Some(a) = app.layout.area_mut(id) {
        a.editor = e;
    }
    Some(r)
}

fn area(ui: &mut Ui, app: &mut App, id: u64, r: Rect) {
    let Some(a) = app.layout.area(id) else { return };
    let (kind, (width, off)) = (a.kind, a.head);
    if r.width() < 8.0 || r.height() < 8.0 {
        return;
    }
    let (head, body) = r.split_top_bottom_at_y((r.top() + HEADER).min(r.bottom()));
    let base = Id::unique(("genga-area", id));
    ui.painter().rect_filled(body, 0.0, theme::PANEL);
    ui.painter().rect_filled(head, 0.0, theme::HEADER);
    ui.add_enabled_ui(true, |_| {});
    let mut b = ui.new_child(UiBuilder::new().scope_id(base.with("body")).max_rect(body));
    b.set_clip_rect(body.intersect(ui.clip_rect()));
    with_editor(app, id, |e, app| e.ui(&mut b, app));

    // the header: scrolls sideways when it does not fit
    let bar = ui.interact(head, base.with("bar"), Sense::click());
    let view = Rect::from_min_max(pos2(head.left() + 5.0, head.top() + 3.0), pos2(head.right() - 5.0, head.bottom() - 3.0));
    let over = (width - view.width()).max(0.0);
    let mut off = off.clamp(0.0, over);
    if over > 0.0 && ui.rect_contains_pointer(head) {
        let d = ui.input(|i| i.smooth_scroll_delta());
        off = (off - d.x - d.y).clamp(0.0, over);
    }
    let content = Rect::from_min_size(pos2(view.left() - off, view.top()), vec2(view.width().max(width), view.height()));
    let mut h = ui.new_child(UiBuilder::new().scope_id(base.with("head")).max_rect(content).layout(egui::Layout::left_to_right(Align::Center)));
    h.set_clip_rect(head.shrink2(vec2(1.0, 0.0)).intersect(ui.clip_rect()));
    h.spacing_mut().item_spacing = vec2(3.0, 0.0);
    h.data_mut(|d| d.insert_temp(widgets::header_id(), view.width()));
    kind_switch(&mut h, app, id, kind);
    h.add_space(3.0);
    with_editor(app, id, |e, app| e.header(&mut h, app));
    let w = h.min_rect().width();
    if let Some(a) = app.layout.area_mut(id) {
        (a.head, a.rect) = ((w, off), r);
    }
    bar.context_menu(|ui| area_menu(ui, app, id));
}
fn area_menu(ui: &mut Ui, app: &mut App, id: u64) {
    use widgets::{menu_item, menu_line};
    ui.set_min_width(190.0);
    if menu_item(ui, Some(Icon::SplitV), "Vertical Split", "").clicked() {
        app.layout.todo.push(Change::Split(id, true, 0.5));
    }
    if menu_item(ui, Some(Icon::SplitH), "Horizontal Split", "").clicked() {
        app.layout.todo.push(Change::Split(id, false, 0.5));
    }
    menu_line(ui);
    let key = app.keymap.shortcut("screen.maximize");
    let big = app.layout.is_maximized();
    if menu_item(ui, Some(Icon::Maximize), if big { "Restore Areas" } else { "Maximize Area" }, &key).clicked() {
        app.layout.hovered = id;
        app.layout.toggle_maximize();
    }
    let many = app.layout.areas().len() > 1;
    ui.add_enabled_ui(many && !big, |ui| {
        if menu_item(ui, Some(Icon::Close), "Close Area", "").clicked() {
            app.layout.todo.push(Change::Close(id));
        }
    });
}
fn kind_switch(ui: &mut Ui, app: &mut App, id: u64, kind: EditorKind) {
    let (wid, r) = ui.allocate_space(vec2(38.0, theme::ROW));
    let resp = ui.interact(r, wid, Sense::click());
    let n = format!("Editor Type: {}", kind.label());
    resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, &n));
    let bg = if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET };
    ui.painter().rect_filled(r, theme::ROUND, bg);
    kind.icon().paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(15.0, 15.0)), theme::TEXT);
    Icon::Down.paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 9.0, r.center().y), vec2(9.0, 9.0)), theme::TEXT_DIM);
    egui::Popup::menu(&resp).show(|ui| {
        use EditorKind::*;
        ui.horizontal_top(|ui| {
            for (title, list) in [("General", &[View3D, Image, Uv, Nodes][..]), ("Animation", &[Timeline, DopeSheet, Graph, Sequencer]), ("Data", &[Outliner, Properties]), ("Scripting", &[Python, Log])] {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_width(136.0);
                    widgets::menu_title(ui, title);
                    for k in list {
                        if widgets::menu_item(ui, Some(k.icon()), k.label(), "").clicked() {
                            app.layout.todo.push(Change::Kind(id, *k));
                        }
                    }
                });
            }
        });
    });
    if !egui::Popup::is_any_open(ui.ctx()) {
        resp.on_hover_text(n);
    }
}

fn border(ui: &mut Ui, app: &mut App, b: Bar) {
    let id = Id::unique(("genga-border", app.layout.active, &b.path));
    let s = ui.interact(b.r, id, Sense::click_and_drag());
    if s.hovered() || s.dragged() {
        ui.ctx().set_cursor_icon(if b.vertical { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
        let line = b.r.shrink2(if b.vertical { vec2(GAP / 2.0, 0.0) } else { vec2(0.0, GAP / 2.0) });
        ui.painter().rect_filled(line, 0.0, if s.dragged() { theme::ACCENT } else { theme::mix(theme::GAP, theme::ACCENT, 0.6) });
    }
    if let (true, Some(p)) = (s.dragged_by(egui::PointerButton::Primary), s.interact_pointer_pos()) {
        let mut n = &mut app.layout.root;
        for side in &b.path {
            if let Node::Split { a, b, .. } = n {
                n = if *side { b } else { a };
            }
        }
        if let Node::Split { ratio, .. } = n {
            let (at, len) = if b.vertical { (p.x - b.whole.left(), b.whole.width()) } else { (p.y - b.whole.top(), b.whole.height()) };
            let m = (MIN / len).min(0.45);
            // headers stay visible: an area can be folded down to its header
            let low = if b.vertical { m } else { ((HEADER + 1.0) / len).min(0.45) };
            *ratio = (at / len).clamp(low, 1.0 - low);
        }
    }
    s.context_menu(|ui| {
        ui.set_min_width(170.0);
        use widgets::{menu_item, menu_line};
        let [(a, single_a), (c, single_b)] = b.ab;
        if menu_item(ui, Some(Icon::SplitV), "Vertical Split", "").clicked() {
            app.layout.todo.push(Change::Split(if b.vertical { a } else { app.layout.hovered }, true, 0.5));
        }
        if menu_item(ui, Some(Icon::SplitH), "Horizontal Split", "").clicked() {
            app.layout.todo.push(Change::Split(app.layout.hovered, false, 0.5));
        }
        menu_line(ui);
        let (l, r) = if b.vertical { ("Join Left", "Join Right") } else { ("Join Up", "Join Down") };
        ui.add_enabled_ui(single_a, |ui| {
            if menu_item(ui, Some(Icon::Join), l, "").on_hover_text("The other side takes the space").clicked() {
                app.layout.todo.push(Change::Close(a));
            }
        });
        ui.add_enabled_ui(single_b, |ui| {
            if menu_item(ui, Some(Icon::Join), r, "").on_hover_text("The other side takes the space").clicked() {
                app.layout.todo.push(Change::Close(c));
            }
        });
        menu_line(ui);
        if menu_item(ui, Some(Icon::Swap), "Swap Areas", "").clicked() {
            app.layout.todo.push(Change::Swap(a, c));
        }
    });
}

/// Drag a corner inside its area to split it, onto another area to dock it there or take its place.
fn corners(ui: &mut Ui, app: &mut App, areas: &[(u64, Rect)]) {
    if areas.len() == 1 && app.layout.is_maximized() {
        return;
    }
    const S: f32 = 11.0;
    for (id, r) in areas {
        for (i, c) in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()].into_iter().enumerate() {
            let z = Rect::from_center_size(c, egui::Vec2::splat(S * 2.0)).intersect(*r);
            // the header's buttons begin right of the corner
            let z = if i < 2 { z.with_max_y(z.top() + 6.0) } else { z };
            let s = ui.interact(z, Id::unique(("genga-corner", id, i)), Sense::drag());
            if s.hovered() || s.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            if s.drag_started() {
                app.layout.corner = Some(Corner { from: *id, start: c });
            }
        }
    }
    let Some(c) = &app.layout.corner else { return };
    let (from, start) = (c.from, c.start);
    let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let cancel = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) || i.pointer.secondary_pressed());
    let mut todo = None;
    let paint = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("genga-corner-hint")));
    let tag = |r: Rect, text: &str| {
        paint.rect(r, 6.0, theme::ACCENT.gamma_multiply(0.35), Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
        let g = paint.layout_no_wrap(text.into(), theme::bold(13.0), Color32::WHITE);
        let b = Rect::from_center_size(r.center(), g.size() + vec2(20.0, 10.0));
        paint.rect_filled(b, 6.0, theme::MENU);
        paint.galley(b.min + vec2(10.0, 5.0), g, Color32::WHITE);
    };
    if let Some((id, r)) = areas.iter().find(|a| a.1.contains(p)) {
        let d = p - start;
        if *id == from {
            if d.length() > 16.0 {
                let vertical = d.x.abs() > d.y.abs();
                let ratio = if vertical { (p.x - r.left()) / r.width() } else { (p.y - r.top()) / r.height() }.clamp(0.08, 0.92);
                let (a, b) = if vertical { r.split_left_right_at_fraction(ratio) } else { r.split_top_bottom_at_fraction(ratio) };
                let small = if ratio < 0.5 { a } else { b };
                tag(small, "Split");
                todo = Some(Change::Split(from, vertical, ratio));
            }
        } else {
            let q = (p - r.min) / r.size();
            let edge = [(q.x, Side::Left), (1.0 - q.x, Side::Right), (q.y, Side::Top), (1.0 - q.y, Side::Bottom)].into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((1.0, Side::Center));
            let side = if edge.0 < 0.25 { edge.1 } else { Side::Center };
            let (half, text) = match side {
                Side::Left => (r.split_left_right_at_fraction(0.5).0, "Move Here"),
                Side::Right => (r.split_left_right_at_fraction(0.5).1, "Move Here"),
                Side::Top => (r.split_top_bottom_at_fraction(0.5).0, "Move Here"),
                Side::Bottom => (r.split_top_bottom_at_fraction(0.5).1, "Move Here"),
                Side::Center => (*r, "Replace This Area"),
            };
            tag(half.shrink(2.0), text);
            todo = Some(Change::Dock { from, to: *id, side });
        }
    }
    ui.ctx().request_repaint();
    if cancel {
        app.layout.corner = None;
    } else if ui.input(|i| !i.pointer.any_down()) {
        app.layout.corner = None;
        app.layout.todo.extend(todo);
    }
}

/// Keys that no widget and no editor used.
fn keys(ui: &mut Ui, app: &mut App) {
    let ctx = ui.ctx().clone();
    if fields::is_typing(&ctx) || app.dialog.is_some() || egui::Popup::is_any_open(&ctx) {
        return;
    }
    let area = app.layout.hovered;
    let (kind, modal) = app.layout.area(area).map_or((EditorKind::View3D, false), |a| (a.kind, a.editor.modal()));
    if modal || app.layout.areas().iter().any(|a| a.editor.modal()) {
        return;
    }
    if app.playing.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        app.play(false);
    }
    if app.jobs.running() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        app.cancel_jobs();
    }
    let contexts = keymap::Ctx::of(kind, app.mode());
    let mut hits = vec![];
    ui.input_mut(|i| {
        let mods = i.modifiers;
        i.events.retain(|e| {
            use egui::{Event, Key};
            let (key, m) = match e {
                Event::Key { key, pressed: true, modifiers, .. } => (*key, *modifiers),
                // the window system turns these into events of their own
                Event::Copy => (Key::C, mods | egui::Modifiers::COMMAND),
                Event::Cut => (Key::X, mods | egui::Modifiers::COMMAND),
                Event::Paste(_) => (Key::V, mods | egui::Modifiers::COMMAND),
                _ => return true,
            };
            match app.keymap.find(&contexts, m, key) {
                Some(c) => {
                    hits.push(c.id);
                    false
                }
                None => true,
            }
        });
    });
    for id in hits {
        app.command(id);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn areas_split_join_dock_and_survive_saving() {
        let mut l = Layout::default();
        assert_eq!((l.workspace(), l.areas().len()), ("Assets", 1));
        l.go("Layout");
        assert_eq!(l.areas().len(), 4);
        let v3d = l.area_for(&[EditorKind::View3D]).unwrap();
        l.split_area(v3d, true, 0.3);
        assert_eq!(l.areas().iter().filter(|a| a.kind == EditorKind::View3D).count(), 2);
        let time = l.area_for(&[EditorKind::Timeline]).unwrap();
        l.dock(time, v3d, Side::Left);
        assert_eq!((l.areas().len(), l.areas()[0].id), (5, time));
        let out = l.area_for(&[EditorKind::Outliner]).unwrap();
        l.dock(out, v3d, Side::Center);
        assert_eq!(l.areas().len(), 4);
        assert!(l.area(v3d).is_none());
        l.go("Shading");
        l.set_kind(l.areas()[0].id, EditorKind::Image);
        let back = Layout::from_value(&l.to_value());
        assert_eq!((back.workspace(), back.areas()[0].kind, back.areas().len()), ("Shading", EditorKind::Image, l.areas().len()));
        // nonsense does no harm
        let odd = Layout::from_value(&json!({ "active": "Nope", "workspaces": { "Layout": { "split": "rows", "ratio": "x" } } }));
        assert_eq!((odd.workspace(), odd.areas().len()), ("Assets", 1));
        while l.areas().len() > 1 {
            l.close(l.areas()[0].id);
        }
        assert!(l.close(l.areas()[0].id).is_none());
    }
    #[test]
    fn every_workspace_opens() {
        let mut l = Layout::default();
        for w in WORKSPACES {
            l.go(w);
            assert_eq!(l.workspace(), *w);
            assert!(l.areas().len() >= if *w == "Assets" { 1 } else { 3 }, "{w}");
        }
        l.step_workspace(1);
        assert_eq!(l.workspace(), "Assets");
    }
}
