//! What the node, graph, dope sheet, UV and sequencer editors share: a plane that pans and zooms,
//! its grid and rulers, box selection, moving things with G/R/S, and command tables that menus and
//! keys are made from.

use crate::*;
use egui::{Align2, Color32, CursorIcon, Event, FontId, Id, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};

pub const RULER: f32 = 22.0;
pub const NONE: Modifiers = Modifiers::NONE;
pub const SHIFT: Modifiers = Modifiers::SHIFT;
pub const CTRL: Modifiers = Modifiers::COMMAND;
pub const ALT: Modifiers = Modifiers::ALT;
pub const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: true };

/// A plane seen through a rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    /// on the screen; give it every frame
    pub rect: Rect,
    /// the world point in the middle of `rect`
    pub center: Pos2,
    /// points on the screen per world unit
    pub scale: Vec2,
    /// world y grows downwards (rows) instead of upwards (graphs, nodes, UVs)
    pub down: bool,
    /// both axes zoom together
    pub same: bool,
    /// with `same`: how much wider a unit of x is than one of y (UVs over a wide picture)
    pub aspect: f32,
    /// y scrolls but does not zoom: time lines with rows
    pub rows: bool,
    pub min_scale: f32,
    pub max_scale: f32,
    pub(crate) panning: bool,
}

impl Canvas {
    pub fn plane(center: Pos2, scale: f32, min_scale: f32, max_scale: f32) -> Canvas {
        Canvas { rect: Rect::NOTHING, center, scale: Vec2::splat(scale), down: false, same: true, aspect: 1.0, rows: false, min_scale, max_scale, panning: false }
    }
    /// x is frames, y is anything
    pub fn graph() -> Canvas {
        Canvas { scale: vec2(6.0, 40.0), same: false, min_scale: 1e-4, max_scale: 1e5, ..Canvas::plane(pos2(60.0, 0.0), 1.0, 1e-4, 1e5) }
    }
    /// x is frames, y is points from the top row
    pub fn rows() -> Canvas {
        Canvas { scale: vec2(6.0, 1.0), same: false, rows: true, down: true, ..Canvas::graph() }
    }

    pub fn x(&self, x: f32) -> f32 {
        self.rect.center().x + (x - self.center.x) * self.scale.x
    }
    pub fn y(&self, y: f32) -> f32 {
        let d = (y - self.center.y) * self.scale.y;
        self.rect.center().y + if self.down { d } else { -d }
    }
    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.x(x), self.y(y))
    }
    pub fn world(&self, p: Pos2) -> Pos2 {
        let d = (p - self.rect.center()) / self.scale;
        pos2(self.center.x + d.x, self.center.y + if self.down { d.y } else { -d.y })
    }
    pub fn world_rect(&self, r: Rect) -> Rect {
        Rect::from_two_pos(self.world(r.min), self.world(r.max))
    }
    /// What can be seen, in world units.
    pub fn visible(&self) -> Rect {
        self.world_rect(self.rect)
    }
    /// A movement on the screen in world units.
    pub fn delta(&self, d: Vec2) -> Vec2 {
        vec2(d.x / self.scale.x, if self.down { d.y } else { -d.y } / self.scale.y)
    }
    pub fn set_aspect(&mut self, a: f32) {
        self.aspect = a.clamp(0.01, 100.0);
        self.scale.x = self.scale.y * self.aspect;
    }
    pub fn pan(&mut self, d: Vec2) {
        self.center -= self.delta(d);
    }
    pub fn zoom(&mut self, at: Pos2, f: Vec2) {
        let before = self.world(at);
        let f = if self.rows { vec2(f.x, 1.0) } else { f };
        let new = self.scale * f;
        self.scale = vec2(new.x.clamp(self.min_scale, self.max_scale), new.y.clamp(self.min_scale, self.max_scale));
        if self.same {
            self.scale.y = self.scale.x / self.aspect;
        }
        self.center += before - self.world(at);
    }
    /// Show `b` with a margin (points on the screen). Rows keep their place.
    pub fn fit(&mut self, b: Rect, margin: f32) {
        if !b.is_finite() || self.rect.width() < 4.0 {
            return;
        }
        let room = (self.rect.size() - Vec2::splat(2.0 * margin)).max(Vec2::splat(20.0));
        let s = vec2(room.x / b.width().max(1e-3), room.y / b.height().max(1e-6));
        let s = if self.same { vec2(self.aspect, 1.0) * (s.x / self.aspect).min(s.y) } else { s };
        let lim = |v: f32| v.clamp(self.min_scale, self.max_scale);
        self.scale = vec2(lim(s.x), if self.rows { 1.0 } else { lim(s.y) });
        self.center = pos2(b.center().x, if self.rows { self.center.y } else { b.center().y });
    }

    /// Middle drag pans, Ctrl+middle drag and the wheel zoom at the mouse, Ctrl+wheel moves
    /// sideways, Shift+wheel up and down; two fingers on a touchpad pan. Call before drawing.
    pub fn navigate(&mut self, ui: &Ui) -> bool {
        let before = (self.center, self.scale);
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return false };
        let here = self.rect.contains(p) && on_top(ui, p);
        let (middle, pressed, moved, mods) = ui.input(|i| (i.pointer.button_down(PointerButton::Middle), i.pointer.button_pressed(PointerButton::Middle), i.pointer.delta(), i.modifiers));
        self.panning = middle && (self.panning || pressed && here);
        if self.panning {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if mods.command {
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                let f = if self.same { Vec2::splat((-moved.y * 0.01).exp()) } else { vec2((moved.x * 0.01).exp(), (-moved.y * 0.01).exp()) };
                self.zoom(start, f);
            } else {
                self.pan(moved);
            }
        } else if here {
            let mut turns = vec![];
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    Event::MouseWheel { unit, delta, modifiers, .. } => {
                        turns.push((*unit, *delta, *modifiers));
                        false
                    }
                    _ => true,
                });
                i.smooth_scroll_delta = Vec2::ZERO;
            });
            for (unit, d, m) in turns {
                let lines = match unit {
                    egui::MouseWheelUnit::Line => d,
                    egui::MouseWheelUnit::Page => d * 8.0,
                    egui::MouseWheelUnit::Point if !m.any() => {
                        self.pan(d);
                        continue;
                    }
                    egui::MouseWheelUnit::Point => d / 40.0,
                };
                let l = if lines.y != 0.0 { lines.y } else { lines.x };
                match (m.command, m.shift) {
                    (true, _) => self.pan(vec2(l * 40.0, 0.0)),
                    (_, true) => self.pan(vec2(0.0, l * 40.0)),
                    _ if lines.y == 0.0 => self.pan(vec2(l * 40.0, 0.0)),
                    _ => self.zoom(p, Vec2::splat(1.18f32.powf(l))),
                }
            }
            let pinch = ui.input(|i| i.events.iter().filter_map(|e| if let Event::Zoom(z) = e { Some(*z) } else { None }).product::<f32>());
            if pinch != 1.0 {
                self.zoom(p, Vec2::splat(pinch));
            }
        }
        before != (self.center, self.scale)
    }
    /// A list beside a canvas: wheel and middle drag scroll it. Returns how far.
    pub fn scroll(ui: &Ui, area: Rect) -> f32 {
        let Some(p) = ui.input(|i| i.pointer.latest_pos()).filter(|p| area.contains(*p) && on_top(ui, *p)) else { return 0.0 };
        let _ = p;
        ui.input_mut(|i| {
            let mut by = if i.pointer.button_down(PointerButton::Middle) { i.pointer.delta().y } else { 0.0 };
            i.events.retain(|e| match e {
                Event::MouseWheel { unit, delta, .. } => {
                    by += delta.y * if *unit == egui::MouseWheelUnit::Point { 1.0 } else { 40.0 };
                    false
                }
                _ => true,
            });
            i.smooth_scroll_delta = Vec2::ZERO;
            by
        })
    }
    /// For lists of rows: no scrolling past the ends.
    pub fn clamp_rows(&mut self, height: f32) {
        let h = self.rect.height();
        self.center.y = self.center.y.clamp(h * 0.5, (height - h * 0.5).max(h * 0.5));
    }
    pub fn save(&self) -> Value {
        json!([self.center.x, self.center.y, self.scale.x, self.scale.y])
    }
    pub fn load(&mut self, v: &Value) {
        if let Ok([x, y, w, h]) = serde_json_from::<[f32; 4]>(v) {
            if [x, y, w, h].iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0 {
                (self.center, self.scale) = (pos2(x, y), vec2(w, h));
            }
        }
    }
}
fn serde_json_from<T: serde::de::DeserializeOwned>(v: &Value) -> std::result::Result<T, serde_json::Error> {
    serde_json::from_value(v.clone())
}

/// Is this editor what the mouse points at here, not a menu or window above it?
pub fn on_top(ui: &Ui, p: Pos2) -> bool {
    ui.ctx().layer_id_at(p).is_none_or(|l| l == ui.layer_id())
}
/// Do keys go to this part of the window? As in Blender: to the editor under the mouse, unless
/// something is being typed.
pub fn has_keys(ui: &Ui, rect: Rect) -> bool {
    ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| rect.contains(p) && on_top(ui, p)) && !egui::Popup::is_any_open(ui.ctx())
}
/// Was this key pressed with exactly these modifiers? Nobody else gets it then.
pub fn pressed(ui: &Ui, mods: Modifiers, key: Key) -> bool {
    ui.input_mut(|i| {
        let n = i.events.len();
        i.events.retain(|e| !matches!(e, Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && modifiers.matches_exact(mods)));
        i.events.len() < n
    })
}

/// Distance between grid lines so that they are at least `min` points apart: 1, 2, 5, 10, 20...
pub fn step(scale: f32, min: f32) -> f32 {
    let raw = (min / scale).max(1e-9);
    let p = 10f32.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0].map(|k| k * p).into_iter().find(|s| *s >= raw * 0.999).unwrap_or(p * 10.0)
}
/// Multiples of `step` inside a range, at most 400.
pub fn ticks(from: f32, to: f32, step: f32) -> impl Iterator<Item = f32> {
    let a = (from / step).ceil() as i64;
    let b = (to / step).floor() as i64;
    (a..=b.min(a + 400)).map(move |i| i as f32 * step)
}
pub fn number(v: f32, step: f32) -> String {
    let digits = (-step.log10().floor()).clamp(0.0, 6.0) as usize;
    let s = format!("{v:.digits$}");
    if s.trim_start_matches('-').trim_matches(['0', '.']).is_empty() { "0".into() } else { s }
}
/// Up to three decimals, no needless zeros.
pub fn short(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}
/// Text on one line, cut with "…" when it does not fit.
pub fn text_in(p: &Painter, r: Rect, align: Align2, text: &str, size: f32, color: Color32) {
    if r.width() < size * 0.8 || text.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(r.width());
    let g = p.layout_job(job);
    let at = align.align_size_within_rect(g.size(), r);
    p.galley(at.min, g, color);
}
/// A small note in a corner: what a running G/R/S does, "nothing selected"...
pub fn note(p: &Painter, r: Rect, text: &str) {
    let g = p.layout_no_wrap(text.into(), font(12.0), theme::TEXT);
    let at = r.left_top() + vec2(10.0, 8.0);
    p.rect_filled(Rect::from_min_size(at, g.size()).expand2(vec2(7.0, 4.0)), 4.0, Color32::from_black_alpha(170));
    p.galley(at, g, theme::TEXT);
}
/// What to do first, in the middle of an empty editor.
pub fn empty(p: &Painter, r: Rect, title: &str, hint: &str) {
    p.text(r.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, title, font(13.0), theme::TEXT);
    p.text(r.center() + vec2(0.0, 10.0), Align2::CENTER_CENTER, hint, font(12.0), theme::TEXT_DIM);
}

// ---------------------------------------------------------------- time

const RULER_BACK: Color32 = Color32::from_gray(0x17);

/// Lines at frames, darker outside of the scene's range, and the ruler with the playhead on top of
/// `c.rect`. The ruler takes `RULER` points above it.
pub fn time_grid(p: &Painter, c: &Canvas, start: f32, end: f32) {
    let (v, r) = (c.visible(), c.rect);
    let out = Color32::from_black_alpha(70);
    let (a, b) = (c.x(start).clamp(r.left(), r.right()), c.x(end).clamp(r.left(), r.right()));
    p.rect_filled(r.with_max_x(a), 0.0, out);
    p.rect_filled(r.with_min_x(b), 0.0, out);
    let s = step(c.scale.x, 60.0).max(1.0);
    let small = s / if s % 5.0 == 0.0 { 5.0 } else { 2.0 };
    if small >= 1.0 && small * c.scale.x > 8.0 {
        ticks(v.left(), v.right(), small).for_each(|x| { p.vline(c.x(x), r.y_range(), Stroke::new(1.0, Color32::from_white_alpha(5))); });
    }
    ticks(v.left(), v.right(), s).for_each(|x| { p.vline(c.x(x), r.y_range(), Stroke::new(1.0, Color32::from_white_alpha(14))); });
}
/// Numbers, the playhead, and dragging it. Returns true while it is dragged.
pub fn time_ruler(ui: &Ui, app: &mut App, c: &Canvas, id: Id) -> bool {
    let r = Rect::from_min_max(pos2(c.rect.left(), c.rect.top() - RULER), pos2(c.rect.right(), c.rect.top()));
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 0.0, RULER_BACK);
    let v = c.visible();
    let s = step(c.scale.x, 60.0).max(1.0);
    for x in ticks(v.left(), v.right(), s) {
        p.text(pos2(c.x(x), r.center().y), Align2::CENTER_CENTER, number(x, s), font(11.0), theme::TEXT_DIM);
    }
    let resp = ui.interact(r, id.with("ruler"), Sense::click_and_drag());
    let held = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    if let (true, Some(m)) = (held, resp.interact_pointer_pos()) {
        let f = c.world(m).x;
        set_frame(app, if ui.input(|i| i.modifiers.shift) { (f * 100.0).round() / 100.0 } else { f.round() });
    }
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    held
}
/// The line at the current frame through the editor and its number in the ruler.
pub fn playhead(ui: &Ui, app: &App, c: &Canvas) {
    let f = app.session.doc.scene.frame_current;
    let x = c.x(f);
    let area = c.rect.with_min_y(c.rect.top() - RULER);
    if x < area.left() - 40.0 || x > area.right() + 40.0 {
        return;
    }
    let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    p.vline(x, c.rect.y_range(), Stroke::new(2.0, theme::PLAYHEAD));
    let g = p.layout_no_wrap(short(f), font(11.0), Color32::WHITE);
    let b = Rect::from_center_size(pos2(x, area.top() + RULER * 0.5), vec2(g.size().x.max(18.0) + 10.0, RULER - 5.0));
    p.rect_filled(b, 4.0, theme::PLAYHEAD);
    p.galley(b.center() - g.size() * 0.5, g, Color32::WHITE);
}
/// The current frame is not part of the undo history.
pub fn set_frame(app: &mut App, f: f32) {
    if app.session.doc.scene.frame_current != f && f.is_finite() {
        app.session.doc.scene_mut().frame_current = f;
        if app.playing.is_some() {
            app.play(true);
        }
        app.egui.request_repaint();
    }
}

// ---------------------------------------------------------------- box selection

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Set,
    Add,
    Remove,
}
impl Pick {
    /// Shift adds, Ctrl removes.
    pub fn from(m: Modifiers) -> Pick {
        if m.command { Pick::Remove } else if m.shift { Pick::Add } else { Pick::Set }
    }
}
/// A box dragged over the canvas. After B it waits for the drag; dragging empty space starts one at once.
#[derive(Clone, Copy, Debug)]
pub struct BoxSelect {
    from: Option<Pos2>,
}
pub enum Boxing {
    Going,
    Cancelled,
    Done(Rect, Pick),
}
impl BoxSelect {
    pub fn waiting() -> Self {
        BoxSelect { from: None }
    }
    pub fn from(p: Pos2) -> Self {
        BoxSelect { from: Some(p) }
    }
    pub fn update(&mut self, ui: &Ui, area: Rect) -> Boxing {
        let (at, pressed, down, stop, mods) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.secondary_pressed() || i.key_pressed(Key::Escape), i.modifiers));
        let Some(at) = at else { return Boxing::Going };
        if stop {
            return Boxing::Cancelled;
        }
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        let Some(from) = self.from else {
            let line = Stroke::new(1.0, Color32::from_white_alpha(70));
            p.hline(area.x_range(), at.y, line);
            p.vline(at.x, area.y_range(), line);
            if pressed {
                if !area.contains(at) {
                    return Boxing::Cancelled;
                }
                self.from = Some(at);
            }
            return Boxing::Going;
        };
        let r = Rect::from_two_pos(from, at);
        if !down {
            return Boxing::Done(r, Pick::from(mods));
        }
        let c = if mods.command { theme::ERROR } else { Color32::WHITE };
        p.rect(r, 0.0, c.gamma_multiply(0.08), Stroke::new(1.0, c.gamma_multiply(0.8)), egui::StrokeKind::Inside);
        Boxing::Going
    }
}

// ---------------------------------------------------------------- moving with G, R, S

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrabKind {
    Move,
    Rotate,
    Scale,
}
/// A running move, turn or resize: started by a key it follows the mouse until a click, started by
/// a drag until the button is up. X and Y lock an axis, digits give exact amounts, Shift is
/// slow, right mouse or Escape cancel.
#[derive(Clone, Debug)]
pub struct Grab {
    pub kind: GrabKind,
    start: Pos2,
    /// the mouse in the last frame
    last: Pos2,
    /// on the screen; for turning and resizing
    pivot: Pos2,
    moved: Vec2,
    turned: f32,
    axis: Option<usize>,
    /// `Some(0)`: only sideways makes sense here
    only: Option<usize>,
    typed: [String; 2],
    typing: usize,
    held: bool,
    fresh: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Amount {
    /// world units
    pub by: Vec2,
    pub scale: Vec2,
    /// radians, counter-clockwise
    pub angle: f32,
    /// Ctrl: the other way round than the editor's snap setting
    pub snap: bool,
    /// numbers were typed: take them as they are
    pub exact: bool,
    pub phase: Phase,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Going,
    Done,
    Cancelled,
}
impl Grab {
    /// Follow the mouse until a click. `id` is the same as for [`Grab::update`].
    pub fn key(ui: &Ui, id: Id, kind: GrabKind, pivot: Pos2, only: Option<usize>) -> Grab {
        // the window ends an edit when no button is down and nothing has the keyboard
        ui.memory_mut(|m| m.request_focus(id.with("grab")));
        let start = ui.input(|i| i.pointer.latest_pos()).unwrap_or(pivot);
        Grab { kind, start, last: start, pivot, moved: Vec2::ZERO, turned: 0.0, axis: only, only, typed: Default::default(), typing: only.unwrap_or(0), held: false, fresh: true }
    }
    /// A drag with the left button is under way: it began at `start`.
    pub fn drag(ui: &Ui, id: Id, start: Pos2, only: Option<usize>) -> Grab {
        Grab { held: true, start, last: start, ..Self::key(ui, id, GrabKind::Move, start, only) }
    }
    /// `id` keeps the keyboard while this runs, so that nothing else reacts to the digits.
    pub fn update(&mut self, ui: &Ui, c: &Canvas, id: Id) -> Amount {
        ui.interact(c.rect, id.with("grab"), Sense::click());
        let id = id.with("grab");
        ui.memory_mut(|m| {
            m.request_focus(id);
            m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
        });
        ui.ctx().set_cursor_icon(if self.kind == GrabKind::Move { CursorIcon::Move } else { CursorIcon::Crosshair });
        let (at, mods, up, click, right) = ui.input(|i| (i.pointer.latest_pos().unwrap_or(self.last), i.modifiers, !i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.secondary_pressed()));
        let delta = at - self.last;
        self.last = at;
        let before = self.start + self.moved;
        self.moved += delta * if mods.shift { 0.1 } else { 1.0 };
        let now = self.start + self.moved;
        let (a, b) = (before - self.pivot, now - self.pivot);
        if a.length() > 1.0 && b.length() > 1.0 {
            // up on the screen is positive
            let d = -(b.angle() - a.angle());
            self.turned += (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        }
        let mut phase = Phase::Going;
        let events = ui.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Key { key, pressed: true, .. } => match key {
                    Key::X | Key::Y if self.only.is_none() && self.kind != GrabKind::Rotate => {
                        let k = (key == Key::Y) as usize;
                        self.axis = (self.axis != Some(k)).then_some(k);
                        self.typing = self.axis.unwrap_or(0);
                    }
                    Key::Tab if self.axis.is_none() && self.kind == GrabKind::Move => self.typing ^= 1,
                    Key::Backspace => drop(self.typed[self.typing].pop()),
                    Key::Minus => match self.typed[self.typing].strip_prefix('-') {
                        Some(s) => self.typed[self.typing] = s.to_string(),
                        None => self.typed[self.typing].insert(0, '-'),
                    },
                    Key::Enter => phase = Phase::Done,
                    Key::Escape => phase = Phase::Cancelled,
                    _ => {}
                },
                Event::Text(t) => self.typed[self.typing].extend(t.chars().filter(|c| c.is_ascii_digit() || *c == '.')),
                _ => {}
            }
        }
        if right {
            phase = Phase::Cancelled;
        } else if self.held && up || !self.held && click && !self.fresh {
            phase = Phase::Done;
        }
        self.fresh = false;
        if phase != Phase::Going {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        let num = |k: usize| self.typed[k].parse::<f32>().ok();
        let exact = num(0).is_some() || num(1).is_some();
        let lock = |v: Vec2, rest: f32| match self.axis {
            Some(0) => vec2(v.x, rest),
            Some(_) => vec2(rest, v.y),
            None => v,
        };
        let mut out = Amount { by: Vec2::ZERO, scale: Vec2::splat(1.0), angle: 0.0, snap: mods.command, exact, phase };
        match self.kind {
            GrabKind::Move => {
                let v = if exact { vec2(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0)) } else { c.delta(self.moved) };
                out.by = lock(v, 0.0);
            }
            GrabKind::Scale => {
                let base = (self.start - self.pivot).length().max(8.0);
                let sign = if (self.start - self.pivot).dot(now - self.pivot) < 0.0 { -1.0 } else { 1.0 };
                let f = num(self.typing).unwrap_or(sign * (now - self.pivot).length() / base);
                out.scale = lock(Vec2::splat(f), 1.0);
            }
            GrabKind::Rotate => out.angle = num(0).map_or(self.turned, f32::to_radians),
        }
        out
    }
    /// What is happening, for [`note`].
    pub fn label(&self, a: &Amount) -> String {
        let axis = match self.axis {
            Some(k) if self.only.is_none() => ["  along X", "  along Y"][k],
            _ => "",
        };
        let typed = if a.exact { "  (typed)" } else { "" };
        match self.kind {
            GrabKind::Move if self.only.is_some() => format!("Move {}{typed}", short(a.by[self.only.unwrap()])),
            GrabKind::Move => format!("Move {}, {}{axis}{typed}", short(a.by.x), short(a.by.y)),
            GrabKind::Scale => format!("Scale {}{axis}{typed}", short(if self.axis == Some(1) { a.scale.y } else { a.scale.x })),
            GrabKind::Rotate => format!("Rotate {}°{typed}", short(a.angle.to_degrees())),
        }
    }
    pub fn hints() -> Vec<Hint> {
        [("X / Y", "Lock axis"), ("0-9", "Type amount"), ("Shift", "Slow"), ("Ctrl", "Snap"), ("Enter / Click", "Confirm"), ("Esc", "Cancel")].map(|(a, b)| (a, b.to_string())).into()
    }
}

// ---------------------------------------------------------------- commands

/// Commands of an editor: what it is, the header menu it is in, its name there (a leading "-" draws
/// a line above it), its keys and its id. They are part of the window's keymap ([`register`]), so
/// that they can be searched and their keys changed.
pub struct Cmd<C: 'static>(pub C, pub &'static str, pub &'static str, pub &'static str, pub &'static str);

/// The commands for [`Editor::commands`]; ids become "prefix.id".
pub fn register<C>(ctx: keymap::Ctx, prefix: &str, cmds: &'static [Cmd<C>]) -> Vec<keymap::Command> {
    cmds.iter().map(|c| keymap::cmd(ctx, format!("{prefix}.{}", c.4).leak(), c.2.trim_start_matches('-'), c.3, keymap::Run::Editor)).collect()
}
/// Which command an id of the keymap is.
pub fn command<C: Copy>(cmds: &[Cmd<C>], id: &str) -> Option<C> {
    let id = id.split_once('.')?.1;
    cmds.iter().find(|c| c.4 == id).map(|c| c.0)
}
/// A right-click menu at a place on the screen.
pub fn popup(ui: &Ui, id: Id, at: Pos2, open: &mut bool, add: impl FnOnce(&mut Ui)) {
    egui::Popup::new(id.with("menu"), ui.ctx().clone(), at, ui.layer_id()).kind(egui::PopupKind::Menu).style(egui::containers::menu::menu_style).open_bool(open).show(|ui| {
        ui.set_min_width(190.0);
        add(ui)
    });
}
/// A menu row with its shortcut; closes the menu when clicked.
pub fn item(ui: &mut Ui, label: &str, keys: &str) -> bool {
    let r = widgets::menu_item(ui, None, label, keys).clicked();
    if r {
        ui.close();
    }
    r
}
fn rows<C: Copy>(ui: &mut Ui, app: &App, prefix: &str, cmds: &[Cmd<C>], menu: &str, out: &mut Option<C>) {
    let mut first = true;
    for c in cmds.iter().filter(|c| c.1 == menu) {
        let label = c.2.strip_prefix('-');
        if label.is_some() && !first {
            widgets::menu_line(ui);
        }
        first = false;
        if item(ui, label.unwrap_or(c.2), &app.keymap.shortcut(&format!("{prefix}.{}", c.4))) {
            *out = Some(c.0);
        }
    }
}
/// Header menus in table order.
pub fn menus<C: Copy>(ui: &mut Ui, app: &App, prefix: &str, cmds: &[Cmd<C>]) -> Option<C> {
    let mut seen: Vec<&str> = vec![];
    let mut out = None;
    for c in cmds {
        if !seen.contains(&c.1) {
            seen.push(c.1);
            widgets::menu(ui, c.1, |ui| rows(ui, app, prefix, cmds, c.1, &mut out));
        }
    }
    out
}
/// Entries of some menus, for a right-click menu.
pub fn context<C: Copy>(ui: &mut Ui, app: &App, prefix: &str, cmds: &[Cmd<C>], which: &[&str]) -> Option<C> {
    let mut out = None;
    for (i, m) in which.iter().enumerate() {
        if i > 0 {
            widgets::menu_line(ui);
        }
        rows(ui, app, prefix, cmds, m, &mut out);
    }
    out
}
/// The text of a paste (Ctrl+V), when the mouse is over the editor. Call while drawing: afterwards
/// the window takes the event for the "Paste" command, which has no text.
pub fn pasted(ui: &Ui, rect: Rect) -> Option<String> {
    if !has_keys(ui, rect) {
        return None;
    }
    let mut out = None;
    ui.input_mut(|i| {
        i.events.retain(|e| match e {
            Event::Paste(t) if out.is_none() => {
                out = Some(t.clone());
                false
            }
            _ => true,
        })
    });
    out
}

/// Open the file dialog of the window; [`asked`] gives the answer in a later frame. `kind` is one of
/// "image", "sound", "subtitle".
pub fn ask_file(ui: &Ui, app: &mut App, kind: &'static str) {
    app.pick_file(kind, (genga_core::Kind::Image, String::new(), format!("{:?}{kind}", ui.scope_id())));
}
pub fn asked(ui: &Ui, kind: &'static str) -> Option<std::path::PathBuf> {
    ui.data_mut(|d| d.remove_temp(Id::unique(format!("{:?}{kind}", ui.scope_id()))))
}

// ---------------------------------------------------------------- rows of side panels

/// A number of a side panel that is not a property of a datablock. `spec`: see [`meta::Spec::parse`].
pub fn num_row(ui: &mut Ui, label: &str, v: f64, spec: &'static str) -> Option<f64> {
    widgets::row(ui, label, |ui, r| num_at(ui, r, label, v, spec))
}
pub fn num_at(ui: &mut Ui, r: Rect, name: &str, v: f64, spec: &'static str) -> Option<f64> {
    let s = meta::Spec::parse(spec, "");
    let whole = spec.split_whitespace().any(|t| t == ".0");
    fields::number(ui, ui.scope_id().with(name), r, v, &fields::Number { whole, ..fields::Number::new(name, &s) }).value
}
pub fn check_row(ui: &mut Ui, label: &str, on: bool) -> Option<bool> {
    widgets::row(ui, "", |ui, r| fields::check_at(ui, ui.scope_id().with(label), r, on, label, None).clicked().then_some(!on))
}
pub fn choice_row(ui: &mut Ui, label: &str, v: &str, options: &[(&str, &str)]) -> Option<String> {
    let o: Vec<(String, String)> = options.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    widgets::row(ui, label, |ui, r| fields::choice(ui, ui.scope_id().with(label), r, v, &o, label, None).value)
}
pub fn color_row(ui: &mut Ui, app: &App, label: &str, v: [f32; 4], alpha: bool) -> Option<[f32; 4]> {
    widgets::row(ui, label, |ui, r| fields::color(ui, ui.scope_id().with(label), r, v, alpha, label, None, &|| widgets::palette(&app.session.doc)).value)
}
/// A choice out of a fixed table; `true` when it changed.
pub fn table_row<T: PartialEq + Copy>(ui: &mut Ui, label: &str, v: &mut T, table: &[(T, &str)]) -> bool {
    let now = table.iter().find(|t| t.0 == *v).map_or("", |t| t.1);
    let new = choice_row(ui, label, now, &table.iter().map(|t| (t.1, t.1)).collect::<Vec<_>>());
    new.and_then(|n| table.iter().find(|t| t.1 == n)).inspect(|t| *v = t.0).is_some()
}
pub fn text_row(ui: &mut Ui, label: &str, v: &str, hint: &str) -> Option<String> {
    widgets::row(ui, label, |ui, r| fields::text(ui, ui.scope_id().with(label), r, v, label, hint).value)
}
/// A search field in a header.
pub fn filter(ui: &mut Ui, text: &mut String) {
    let (id, r) = ui.allocate_space(vec2(130.0, theme::ROW));
    let mut own = ui.new_child(egui::UiBuilder::new().id_salt("filter").max_rect(r));
    fields::search(&mut own, id, r, text, "Filter");
}
/// The side panel at the right of an editor.
pub fn side_panel(ui: &mut Ui, r: Rect, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect_filled(r, 0.0, theme::PANEL);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("side").max_rect(r.shrink(8.0)));
    ui.set_clip_rect(r);
    egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, add);
}

/// The empty space of a canvas: register it before everything that is drawn on it.
pub fn back(ui: &Ui, c: &Canvas, id: Id) -> Response {
    let r = ui.interact(c.rect, id.with("back"), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Canvas"));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c() -> Canvas {
        Canvas { rect: Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 200.0)), ..Canvas::graph() }
    }
    #[test]
    fn screen_and_world_agree() {
        for down in [false, true] {
            let c = Canvas { down, ..c() };
            let p = pos2(133.0, 77.0);
            assert!((c.at(c.world(p).x, c.world(p).y) - p).length() < 1e-3);
        }
        assert!(c().y(1.0) < c().y(0.0), "graphs grow upwards");
    }
    #[test]
    fn zoom_keeps_the_point_under_the_mouse() {
        let mut k = c();
        let p = pos2(180.0, 210.0);
        let w = k.world(p);
        k.zoom(p, vec2(3.0, 0.5));
        assert!((k.world(p) - w).length() < 1e-2, "{:?} {w:?}", k.world(p));
        assert!((k.scale.x - 18.0).abs() < 1e-3);
    }
    #[test]
    fn fit_shows_everything() {
        let mut k = c();
        k.fit(Rect::from_min_max(pos2(1.0, -3.0), pos2(250.0, 9.0)), 20.0);
        assert!((k.x(1.0) - 120.0).abs() < 0.1 && (k.y(9.0) - 70.0).abs() < 0.1);
        let before = k;
        k.fit(Rect::NOTHING, 20.0);
        assert_eq!(k, before);
    }
    #[test]
    fn steps_are_round() {
        assert_eq!([step(6.0, 60.0), step(1.0, 60.0), step(100.0, 60.0)], [10.0, 100.0, 1.0]);
        assert!((step(1000.0, 60.0) - 0.1).abs() < 1e-6);
        assert_eq!((number(0.30000001, 0.1), number(-0.0, 1.0), short(2.5004)), ("0.3".into(), "0".into(), "2.5".into()));
        assert_eq!(ticks(-3.0, 7.0, 5.0).collect::<Vec<_>>(), [0.0, 5.0]);
    }
}
