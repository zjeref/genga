//! Input fields that know nothing about documents: numbers, text, choices, colours, buttons. Property
//! rows ([`crate::widgets`]), generated forms and node sockets are built from these. All of them take
//! the rectangle they fill, so the caller decides about the layout.

use crate::{calc, icons::Icon, meta::Spec, theme};
use egui::{Modifiers, Align2, Color32, CornerRadius, CursorIcon, Event, Id, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

// ---------------------------------------------------------------- numbers

/// How a number field looks. `name` is for screen readers and tests, `label` is drawn inside.
#[derive(Clone, Copy)]
pub struct Number<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub spec: &'a Spec,
    pub whole: bool,
    /// background, for animated values
    pub tint: Option<Color32>,
    pub round: CornerRadius,
}
impl<'a> Number<'a> {
    pub fn new(name: &'a str, spec: &'a Spec) -> Self {
        Number { name, label: "", spec, whole: false, tint: None, round: theme::ROUND.into() }
    }
}
pub struct Edited<T> {
    /// the new value, when it changed
    pub value: Option<T>,
    /// several fields are changing together (use one undo label for all)
    pub together: bool,
    pub response: Response,
}

/// The one field that is being typed into.
#[derive(Clone, Default)]
struct Typing {
    id: Option<Id>,
    text: String,
    fresh: bool,
    /// fields that get the same value (collected by dragging over them)
    also: Vec<Id>,
    /// Tab: this field opens next
    open: Option<Id>,
}
/// Number fields in the order they are drawn, for Tab.
#[derive(Clone, Default)]
struct Order {
    pass: u64,
    now: Vec<Id>,
    before: Vec<Id>,
}
/// Dragging across several fields: first down over them, then sideways to change all.
#[derive(Clone)]
struct Sweep {
    owner: Id,
    from: egui::Pos2,
    ids: Vec<Id>,
    /// where the sideways part began
    slide: Option<f32>,
}
#[derive(Clone, Copy)]
struct Drag {
    start: f64,
    moved: f64,
}
fn typing_id() -> Id {
    Id::unique("genga-typing")
}
fn sweep_id() -> Id {
    Id::unique("genga-sweep")
}
fn commit_id() -> Id {
    Id::unique("genga-commit")
}

/// Drag sideways to change (Shift = fine, Ctrl = steps), click to type (arithmetic and units work),
/// drag over several fields to change them together, arrows at the ends to step.
pub fn number(ui: &mut Ui, id: Id, r: Rect, v: f64, n: &Number) -> Edited<f64> {
    let s = n.spec;
    let k = s.unit.scale();
    let fix = |x: f64| {
        let x = if n.whole { x.round() } else { x };
        x.clamp(s.min, s.max.max(s.min))
    };
    let mut typing: Typing = ui.data(|d| d.get_temp(typing_id())).unwrap_or_default();
    let sweep: Option<Sweep> = ui.data(|d| d.get_temp(sweep_id()));
    let mut out = None;
    let mut together = false;

    // a value typed for several fields at once
    if let Some((mut ids, x)) = ui.data(|d| d.get_temp::<(Vec<Id>, f64)>(commit_id())) {
        if let Some(i) = ids.iter().position(|i| *i == id) {
            ids.swap_remove(i);
            (out, together) = (Some(fix(x)), true);
            ui.data_mut(|d| if ids.is_empty() { d.remove::<(Vec<Id>, f64)>(commit_id()) } else { let _ = d.insert_temp(commit_id(), (ids, x)); });
        }
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| {
        let o = d.get_temp_mut_or_default::<Order>(Id::unique("genga-order"));
        if o.pass != pass {
            o.pass = pass;
            o.before = std::mem::take(&mut o.now);
        }
        o.now.push(id);
    });
    if typing.open == Some(id) {
        typing = Typing { id: Some(id), text: edit_text(v, n), fresh: true, ..Default::default() };
        ui.data_mut(|d| d.insert_temp(typing_id(), typing.clone()));
    }

    if typing.id == Some(id) {
        ui.painter().rect_filled(r, n.round, theme::FIELD);
        let te = egui::TextEdit::singleline(&mut typing.text).id(id.with("text")).frame(egui::Frame::NONE.inner_margin(vec2(6.0, 0.0))).font(theme::font()).desired_width(r.width());
        let resp = ui.put(line(ui, r), te).accessible_name(n.name);
        ui.painter().rect_stroke(r, n.round, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
        if typing.fresh {
            resp.request_focus();
            select_all(ui.ctx(), id.with("text"), &typing.text);
            typing.fresh = false;
        }
        // consumed: the field that opens next is drawn in this very frame and must not see it
        let (tab, back, esc) = ui.input_mut(|i| (i.key_pressed(Key::Tab) && i.count_and_consume_key(Modifiers::NONE, Key::Tab) + i.count_and_consume_key(Modifiers::SHIFT, Key::Tab) > 0, i.modifiers.shift, i.key_pressed(Key::Escape)));
        if resp.lost_focus() || tab {
            if !esc {
                if let Some(x) = calc::eval(&typing.text, s.unit).map(|x| x / k) {
                    if (x - v).abs() > 1e-9 * v.abs().max(1e-3) {
                        out = Some(fix(x));
                    }
                    let also: Vec<Id> = typing.also.iter().copied().filter(|i| *i != id).collect();
                    if !also.is_empty() {
                        together = true;
                        ui.data_mut(|d| d.insert_temp(commit_id(), (also, x)));
                    }
                }
            }
            let open = ui.data(|d| d.get_temp::<Order>(Id::unique("genga-order"))).filter(|_| tab).and_then(|o| {
                let i = o.before.iter().position(|i| *i == id)?;
                o.before.get(if back { i.checked_sub(1)? } else { i + 1 }).copied()
            });
            typing = Typing { open, ..Default::default() };
            resp.surrender_focus();
            ui.ctx().request_repaint();
        }
        ui.data_mut(|d| d.insert_temp(typing_id(), typing));
        return Edited { value: out, together, response: resp };
    }

    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (name, enabled) = (n.name.to_string(), ui.is_enabled());
    resp.widget_info(|| WidgetInfo { label: Some(name.clone()), ..WidgetInfo::drag_value(enabled, v * k) });
    let hot = resp.hovered() || resp.dragged();
    let slider = s.slider.filter(|(a, b)| b > a);

    // ---- dragging
    let m = ui.input(|i| i.modifiers);
    let slide = |ui: &Ui, dx: f64| {
        let mut d: Drag = ui.data(|t| t.get_temp(id.with("drag"))).unwrap_or(Drag { start: v, moved: 0.0 });
        d.moved += dx * if m.shift { 0.1 } else { 1.0 };
        ui.data_mut(|t| t.insert_temp(id.with("drag"), d));
        let speed = match slider {
            Some((a, b)) => (b - a) / r.width().max(20.0) as f64,
            None if s.step > 0.0 => s.step.max(d.start.abs() * 0.004),
            None if n.whole => (d.start.abs() * 0.004).max(0.12),
            None => step(s).max(d.start.abs() * 0.004) * 0.1,
        };
        let mut x = d.start + d.moved * speed;
        if m.ctrl || m.command {
            // whole steps of what is shown: 1 m, 5 degrees, 0.1 of a slider
            let g = match (s.unit, slider) {
                (calc::Unit::Angle, _) => 5.0 / k,
                (calc::Unit::Percent, _) => 10.0 / k,
                (_, Some((a, b))) if !n.whole => (b - a) / 10.0,
                _ => 1.0,
            } * if m.shift { 0.1 } else { 1.0 };
            x = (x / g).round() * g;
        }
        // dragging a slider stays inside it, typing may leave it
        if let Some((a, b)) = slider {
            x = x.clamp(a.min(v), b.max(v));
        }
        let x = fix(x);
        (x != v).then_some(x)
    };
    if resp.drag_started_by(egui::PointerButton::Primary) {
        // read before `data_mut`: both take the same lock
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center());
        ui.data_mut(|d| {
            d.remove::<Drag>(id.with("drag"));
            d.insert_temp(sweep_id(), Sweep { owner: id, from, ids: vec![id], slide: None });
        });
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(r.center());
        let dx = ui.input(|i| i.pointer.delta().x) as f64;
        match sweep.filter(|s| s.owner == id) {
            Some(mut s) if s.ids.len() > 1 || (pos.y - s.from.y).abs() > 14.0 && ui.data(|d| d.get_temp::<Drag>(id.with("drag")).is_none_or(|d| d.moved.abs() < 6.0)) => {
                if s.slide.is_none() && (pos.x - s.from.x).abs() > 30.0 && s.ids.len() > 1 {
                    s.slide = Some(pos.x);
                }
                if s.slide.is_some() {
                    (out, together) = (slide(ui, dx).or(out), true);
                }
                ui.data_mut(|d| d.insert_temp(sweep_id(), s));
            }
            _ => out = slide(ui, dx).or(out),
        }
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    } else if let Some(mut s) = ui.data(|d| d.get_temp::<Sweep>(sweep_id())).filter(|s| s.owner != id) {
        let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(s.from);
        let down = ui.input(|i| i.pointer.primary_down());
        let (a, b) = (s.from.y.min(pos.y), s.from.y.max(pos.y));
        let on_way = (a..=b).contains(&r.center().y) && r.x_range().contains(s.from.x) && b - a > 14.0;
        if down && s.slide.is_none() && on_way && !s.ids.contains(&id) {
            s.ids.push(id);
            ui.data_mut(|d| {
                d.remove::<Drag>(id.with("drag"));
                d.insert_temp(sweep_id(), s.clone());
            });
        }
        if down && s.slide.is_some() && s.ids.contains(&id) {
            (out, together) = (slide(ui, ui.input(|i| i.pointer.delta().x) as f64).or(out), true);
        }
        if !down && s.ids.contains(&id) {
            ui.data_mut(|d| d.remove::<Drag>(id.with("drag")));
        }
    }
    let swept = ui.data(|d| d.get_temp::<Sweep>(sweep_id())).is_some_and(|s| s.ids.len() > 1 && s.ids.contains(&id));
    if resp.drag_stopped() {
        let s = ui.data(|d| d.get_temp::<Sweep>(sweep_id()));
        ui.data_mut(|d| {
            d.remove::<Sweep>(sweep_id());
            d.remove::<Drag>(id.with("drag"));
        });
        // swept over fields but not sideways: type one value for all
        if let Some(s) = s.filter(|s| s.owner == id && s.ids.len() > 1 && s.slide.is_none()) {
            ui.data_mut(|d| d.insert_temp(typing_id(), Typing { id: Some(id), text: edit_text(v, n), fresh: true, also: s.ids, ..Default::default() }));
        }
    }

    // ---- clicking: arrows step, the rest opens the text
    let arrows = slider.is_none() && r.width() > 54.0;
    let at = ui.input(|i| i.pointer.interact_pos());
    let side = at.filter(|p| arrows && r.contains(*p)).map_or(0, |p| if p.x < r.left() + 13.0 { -1 } else if p.x > r.right() - 13.0 { 1 } else { 0 });
    if resp.clicked() {
        if side != 0 && resp.clicked_by(egui::PointerButton::Primary) && !resp.double_clicked() {
            out = Some(fix(v + side as f64 * if n.whole { 1.0 } else { step(s) }));
        } else {
            ui.data_mut(|d| d.insert_temp(typing_id(), Typing { id: Some(id), text: edit_text(v, n), fresh: true, ..Default::default() }));
        }
        ui.ctx().request_repaint();
    }

    // ---- painting
    let shown = out.unwrap_or(v);
    let base = n.tint.map_or(theme::WIDGET, |t| theme::mix(t, theme::WIDGET, 0.25));
    let bg = if swept { theme::ACCENT } else if hot { theme::mix(base, Color32::WHITE, 0.09) } else { base };
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r.expand(1.0)));
    p.rect_filled(r, n.round, bg);
    if let Some((a, b)) = slider {
        let t = ((shown - a) / (b - a)).clamp(0.0, 1.0) as f32;
        if t > 0.0 {
            let w = r.with_max_x(r.left() + r.width() * t);
            let c = if n.tint.is_some() { theme::mix(bg, Color32::WHITE, 0.22) } else { theme::ACCENT };
            p.with_clip_rect(p.clip_rect().intersect(w)).rect_filled(r, n.round, c);
        }
    }
    if hot && arrows && !resp.dragged() && ui.is_enabled() {
        for (i, x, s) in [(Icon::Left, r.left() + 7.0, -1), (Icon::Right, r.right() - 7.0, 1)] {
            i.paint(&p, Rect::from_center_size(pos2(x, r.center().y), vec2(11.0, 11.0)), if side == s { theme::TEXT } else { theme::TEXT_DIM });
        }
    }
    let color = if ui.is_enabled() { theme::TEXT } else { theme::TEXT_DIM };
    let pad = if arrows { 14.0 } else { 7.0 };
    let label_w = if n.label.is_empty() {
        0.0
    } else {
        let g = p.layout_no_wrap(n.label.into(), theme::font(), color);
        let w = g.size().x;
        p.galley(pos2(r.left() + pad, r.center().y - g.size().y / 2.0), g, color);
        w + 6.0
    };
    // fewer decimals before anything is cut off
    let room = r.width() - 2.0 * pad.min(8.0) - label_w;
    let mut d = if n.whole { 0 } else { s.decimals };
    let g = loop {
        let g = p.layout_no_wrap(calc::show(shown, s.unit, d), theme::font(), color);
        if d == 0 || g.size().x <= room {
            break g;
        }
        d -= 1;
    };
    let x = if n.label.is_empty() { r.center().x - g.size().x / 2.0 } else { r.right() - pad - g.size().x };
    p.galley(pos2(x.max(r.left() + 3.0), r.center().y - g.size().y / 2.0), g, color);
    if resp.has_focus() {
        p.rect_stroke(r, n.round, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    if hot && ui.is_enabled() && !resp.dragged() {
        ui.ctx().set_cursor_icon(if side == 0 { CursorIcon::ResizeHorizontal } else { CursorIcon::PointingHand });
    }
    Edited { value: out, together, response: resp }
}
/// One click on an arrow, in stored units.
fn step(s: &Spec) -> f64 {
    use calc::Unit::*;
    match s.unit {
        Angle => 1f64.to_radians(),
        Percent => 0.01,
        Pixels | Frames | Millimetres | Degrees | Kelvin => 1.0,
        Watts => 1.0,
        _ => 0.1,
    }
}
/// What appears when typing starts: all digits that matter.
fn edit_text(v: f64, n: &Number) -> String {
    let x = v * n.spec.unit.scale();
    if n.whole {
        return format!("{}", x.round());
    }
    let s = format!("{:.6}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" || s == "-" { "0".into() } else if x != 0.0 && x.abs() < 1e-5 { format!("{x:e}") } else { s.into() }
}
/// The background of a field to type in; the thin edge keeps it visible on dark dialogs.
pub(crate) fn well(ui: &Ui, r: Rect, fill: Color32) {
    ui.painter().rect(r, theme::ROUND, fill, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
}
/// The middle of a field, as high as one line of text.
pub(crate) fn line(ui: &Ui, r: Rect) -> Rect {
    let h = ui.fonts_mut(|f| f.row_height(&theme::font())).min(r.height());
    Rect::from_center_size(r.center(), vec2(r.width(), h))
}
pub(crate) fn select_all(ctx: &egui::Context, id: Id, text: &str) {
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let r = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
    st.cursor.set_char_range(Some(r));
    egui::TextEdit::store_state(ctx, id, st);
}
/// Is some number or text field being typed into?
pub fn is_typing(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused() || ctx.data(|d| d.get_temp::<Typing>(typing_id())).is_some_and(|t| t.id.is_some())
}

// ---------------------------------------------------------------- text

/// One line of text. The new text comes back once, on Enter or when the field is left; Escape cancels.
pub fn text(ui: &mut Ui, id: Id, r: Rect, value: &str, name: &str, hint: &str) -> Edited<String> {
    text_as(ui, id, r, value, value, name, hint)
}
/// A folder or a file: "~/games/…/models" as long as nobody types, the whole path in the tooltip.
pub fn path(ui: &mut Ui, id: Id, r: Rect, value: &str, name: &str, hint: &str) -> Edited<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let short = short_path(value, &home, |t| ui.painter().layout_no_wrap(t.into(), theme::font(), theme::TEXT).size().x <= r.width() - 14.0);
    let mut e = text_as(ui, id, r, value, &short, name, hint);
    if !value.is_empty() {
        e.response = e.response.on_hover_text(value);
    }
    e
}
/// The middle goes first; the end is what people look for.
fn short_path(p: &str, home: &str, fits: impl Fn(&str) -> bool) -> String {
    let own = Some(p).filter(|_| home.len() > 1).and_then(|p| p.strip_prefix(home)).filter(|r| r.is_empty() || r.starts_with('/'));
    let whole = own.map_or(p.to_string(), |r| format!("~{r}"));
    if fits(&whole) {
        return whole;
    }
    let parts: Vec<&str> = whole.split('/').collect();
    let first = if parts[0].is_empty() { parts.get(1).map_or(String::new(), |f| format!("/{f}")) } else { parts[0].to_string() };
    let from = if parts[0].is_empty() { 3 } else { 2 };
    let shorter = (from..parts.len()).map(|k| format!("{first}/…/{}", parts[k..].join("/"))).find(|t| fits(t));
    shorter.unwrap_or_else(|| {
        let last: Vec<char> = parts.last().unwrap_or(&"").chars().collect();
        (0..last.len()).map(|k| format!("…{}", last[k..].iter().collect::<String>())).find(|t| fits(t)).unwrap_or_else(|| "…".into())
    })
}
fn text_as(ui: &mut Ui, id: Id, r: Rect, value: &str, shown: &str, name: &str, hint: &str) -> Edited<String> {
    let key = id.with("buffer");
    let focused = ui.memory(|m| m.has_focus(id));
    let mut buf = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| shown.to_string());
    let hot = ui.rect_contains_pointer(r);
    well(ui, r, if hot && !focused { theme::FIELD_HOVER } else { theme::FIELD });
    let te = egui::TextEdit::singleline(&mut buf).id(id).frame(egui::Frame::NONE.inner_margin(vec2(6.0, 0.0))).font(theme::font()).desired_width(r.width()).hint_text(egui::RichText::new(hint).color(theme::TEXT_DIM));
    let resp = ui.put(line(ui, r), te).accessible_name(name);
    if resp.gained_focus() {
        if shown != value {
            buf = value.to_string();
        }
        select_all(ui.ctx(), id, &buf);
    }
    let mut out = None;
    if resp.has_focus() {
        ui.painter().rect_stroke(r, theme::ROUND, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
        ui.data_mut(|d| d.insert_temp(key, buf));
    } else {
        if resp.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape)) && buf != value {
            out = Some(buf);
        }
        ui.data_mut(|d| d.remove::<String>(key));
    }
    Edited { value: out, together: false, response: resp }
}
/// A search box with a magnifying glass; `value` changes with every letter.
pub fn search(ui: &mut Ui, id: Id, r: Rect, value: &mut String, hint: &str) -> Response {
    well(ui, r, theme::FIELD);
    Icon::Search.paint(ui.painter(), Rect::from_min_size(r.min + vec2(5.0, (r.height() - 13.0) / 2.0), vec2(13.0, 13.0)), theme::TEXT_DIM);
    let te = egui::TextEdit::singleline(value).id(id).frame(egui::Frame::NONE.inner_margin(vec2(2.0, 0.0))).font(theme::font()).hint_text(egui::RichText::new(hint).color(theme::TEXT_DIM));
    let inner = Rect::from_min_max(pos2(r.left() + 21.0, r.top()), pos2(r.right() - 20.0, r.bottom()));
    let resp = ui.put(line(ui, inner), te.desired_width(inner.width())).accessible_name(hint);
    if resp.has_focus() {
        ui.painter().rect_stroke(r, theme::ROUND, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    if !value.is_empty() {
        let x = Rect::from_min_size(pos2(r.right() - 19.0, r.top()), vec2(18.0, r.height()));
        if icon_at(ui, id.with("clear"), x, Icon::Close, "Clear", false).clicked() {
            value.clear();
            resp.request_focus();
        }
    }
    resp
}

// ---------------------------------------------------------------- buttons and switches

fn paint_button(ui: &Ui, r: Rect, resp: &Response, on: bool, round: CornerRadius) -> Color32 {
    let bg = match (on, resp.is_pointer_button_down_on(), resp.hovered()) {
        (true, _, h) => theme::mix(theme::ACCENT, Color32::WHITE, if h { 0.12 } else { 0.0 }),
        (_, true, _) => theme::ACCENT,
        (_, _, true) => theme::WIDGET_HOVER,
        _ => theme::WIDGET,
    };
    ui.painter().rect_filled(r, round, if ui.is_enabled() { bg } else { bg.gamma_multiply(0.5) });
    if resp.has_focus() {
        ui.painter().rect_stroke(r, round, Stroke::new(1.0, theme::ACCENT), StrokeKind::Inside);
    }
    if ui.is_enabled() { theme::TEXT } else { theme::TEXT_DIM }
}
fn info(resp: &Response, ui: &Ui, role: Role, name: &str, on: Option<bool>) {
    let (n, e) = (name.to_string(), ui.is_enabled());
    resp.widget_info(|| match on {
        Some(on) => WidgetInfo::selected(role, e, on, &n),
        None => WidgetInfo::labeled(role, e, &n),
    });
}
/// Text cut with "…" at `width`.
pub fn cut(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(4.0));
    p.layout_job(job)
}
/// A button with an icon, a text or both.
pub fn button_at(ui: &mut Ui, id: Id, r: Rect, icon: Option<Icon>, label: &str, on: bool, round: CornerRadius) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    info(&resp, ui, Role::Button, label, on.then_some(true));
    let c = paint_button(ui, r, &resp, on, round);
    let iw = icon.map_or(0.0, |_| 18.0);
    let g = cut(ui.painter(), label, theme::font(), c, r.width() - iw - 8.0);
    let w = g.size().x + iw;
    let x = r.center().x - w / 2.0;
    if let Some(i) = icon {
        i.paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, r.center().y), vec2(14.0, 14.0)), c);
    }
    ui.painter().galley(pos2(x + iw, r.center().y - g.size().y / 2.0), g, c);
    resp
}
/// Only an icon, no box until the mouse is over it.
pub fn icon_at(ui: &mut Ui, id: Id, r: Rect, icon: Icon, tip: &str, on: bool) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    info(&resp, ui, Role::Button, tip, on.then_some(true));
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, theme::ROUND, if on { theme::ACCENT } else { Color32::from_white_alpha(22) });
    }
    let c = if !ui.is_enabled() { theme::TEXT_DIM.gamma_multiply(0.5) } else if on || resp.hovered() { theme::TEXT } else { Color32::from_gray(0xc4) };
    let s = r.height().min(r.width()).min(20.0) * 0.78;
    icon.paint(ui.painter(), Rect::from_center_size(r.center(), vec2(s, s)), c);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}
pub fn check_at(ui: &mut Ui, id: Id, r: Rect, on: bool, label: &str, tint: Option<Color32>) -> Response {
    check_named(ui, id, r, on, label, label, tint)
}
/// A checkbox whose name differs from the text beside it, which may be empty.
pub fn check_named(ui: &mut Ui, id: Id, r: Rect, on: bool, label: &str, name: &str, tint: Option<Color32>) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    info(&resp, ui, Role::CheckBox, name, Some(on));
    let b = Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), vec2(14.0, 14.0));
    let bg = tint.unwrap_or(if on { theme::ACCENT } else { theme::WIDGET });
    ui.painter().rect_filled(b, 3.0, if resp.hovered() { theme::mix(bg, Color32::WHITE, 0.1) } else { bg });
    if on {
        Icon::Check.paint(ui.painter(), b.shrink(1.0), Color32::WHITE);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(b.expand(1.0), 3.0, Stroke::new(1.0, theme::ACCENT), StrokeKind::Outside);
    }
    let c = if ui.is_enabled() { theme::TEXT } else { theme::TEXT_DIM };
    let g = cut(ui.painter(), label, theme::font(), c, r.width() - 22.0);
    ui.painter().galley(pos2(r.left() + 21.0, r.center().y - g.size().y / 2.0), g, c);
    resp
}

// ---------------------------------------------------------------- choices

/// A drop-down list. `options`: (value, label).
pub fn choice(ui: &mut Ui, id: Id, r: Rect, value: &str, options: &[(String, String)], name: &str, tint: Option<Color32>) -> Edited<String> {
    let resp = ui.interact(r, id, Sense::click());
    let label = options.iter().find(|o| o.0 == value).map_or(value, |o| &o.1);
    let (n, l, e) = (name.to_string(), label.to_string(), ui.is_enabled());
    resp.widget_info(|| WidgetInfo { current_text_value: Some(l.clone()), ..WidgetInfo::labeled(Role::ComboBox, e, &n) });
    drop_box(ui, r, &resp, None, label, tint);
    let mut out = None;
    egui::Popup::menu(&resp).width(r.width().max(110.0)).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).min_scrolled_height(300.0).show(ui, |ui| {
            for (v, l) in options {
                if crate::widgets::menu_item(ui, if v == value { Some(Icon::Check) } else { None }, l, "").clicked() {
                    out = Some(v.clone());
                }
            }
        });
    });
    // the wheel with Ctrl steps through the list, as in Blender
    if resp.hovered() && ui.input(|i| i.modifiers.ctrl) {
        let d = ui.input_mut(|i| {
            let mut d = 0;
            i.events.retain(|e| match e {
                Event::MouseWheel { delta, .. } => {
                    d -= delta.y.signum() as i32;
                    false
                }
                _ => true,
            });
            d
        });
        if let Some(i) = options.iter().position(|o| o.0 == value).filter(|_| d != 0) {
            out = options.get((i as i32 + d).clamp(0, options.len() as i32 - 1) as usize).map(|o| o.0.clone()).filter(|o| o != value);
        }
    }
    Edited { value: out, together: false, response: resp }
}
/// The closed form of a drop-down: icon, text, arrow.
pub fn drop_box(ui: &Ui, r: Rect, resp: &Response, icon: Option<Icon>, label: &str, tint: Option<Color32>) {
    let base = tint.map_or(Color32::from_gray(0x28), |t| theme::mix(t, Color32::from_gray(0x28), 0.3));
    let p = ui.painter();
    p.rect_filled(r, theme::ROUND, if resp.hovered() { theme::mix(base, Color32::WHITE, 0.07) } else { base });
    p.rect_stroke(r, theme::ROUND, Stroke::new(1.0, if resp.has_focus() { theme::ACCENT } else { Color32::from_gray(0x4a) }), StrokeKind::Inside);
    let c = if ui.is_enabled() { theme::TEXT } else { theme::TEXT_DIM };
    let mut x = r.left() + 7.0;
    if let Some(i) = icon {
        i.paint(p, Rect::from_center_size(pos2(x + 6.0, r.center().y), vec2(14.0, 14.0)), c);
        x += 18.0;
    }
    let g = cut(p, label, theme::font(), c, r.right() - x - 18.0);
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, c);
    Icon::Down.paint(p, Rect::from_center_size(pos2(r.right() - 10.0, r.center().y), vec2(11.0, 11.0)), theme::TEXT_DIM);
}
/// A few choices side by side.
pub fn choice_row(ui: &mut Ui, id: Id, r: Rect, value: &str, options: &[(String, String)], name: &str) -> Edited<String> {
    // equal parts when every text fits into its part, else each as wide as it needs
    let n = options.len().max(1) as f32;
    let need: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap(o.1.clone(), theme::font(), theme::TEXT).size().x + 6.0).collect();
    let free = (r.width() - need.iter().sum::<f32>()) / n;
    if free < -0.5 && options.len() > 1 {
        return choice(ui, id, r, value, options, name, None);
    }
    let even = need.iter().all(|w| *w <= r.width() / n);
    let mut x = r.left();
    let mut out = None;
    let mut all: Option<Response> = None;
    for (i, (v, l)) in options.iter().enumerate() {
        let w = if even { r.width() / n } else { need[i] + free };
        let c = Rect::from_min_size(pos2(x, r.top()), vec2(w - if i + 1 < options.len() { 1.0 } else { 0.0 }, r.height()));
        x += w;
        let round = ends(i == 0, i + 1 == options.len());
        let resp = ui.interact(c, id.with(i), Sense::click());
        info(&resp, ui, Role::RadioButton, &format!("{name}: {l}"), Some(v == value));
        let col = paint_button(ui, c, &resp, v == value, round);
        let g = cut(ui.painter(), l, theme::font(), col, c.width() - 4.0);
        ui.painter().galley(pos2(c.center().x - g.size().x / 2.0, c.center().y - g.size().y / 2.0), g, col);
        if resp.clicked() && v != value {
            out = Some(v.clone());
        }
        all = Some(all.map_or(resp.clone(), |a| a | resp));
    }
    Edited { value: out, together: false, response: all.unwrap_or_else(|| ui.interact(r, id, Sense::hover())) }
}
/// Round the outer corners of things that stand side by side.
pub fn ends(first: bool, last: bool) -> CornerRadius {
    let (a, b) = (if first { theme::ROUND } else { 0 }, if last { theme::ROUND } else { 0 });
    CornerRadius { nw: a, sw: a, ne: b, se: b }
}
/// The same for things on top of each other.
pub fn stack(first: bool, last: bool) -> CornerRadius {
    let (a, b) = (if first { theme::ROUND } else { 0 }, if last { theme::ROUND } else { 0 });
    CornerRadius { nw: a, ne: a, sw: b, se: b }
}

// ---------------------------------------------------------------- colours

/// A colour swatch that opens a picker. Colours are scene-linear. `palette`: colours to pick from.
pub fn color(ui: &mut Ui, id: Id, r: Rect, value: [f32; 4], alpha: bool, name: &str, tint: Option<Color32>, palette: &dyn Fn() -> Vec<[f32; 3]>) -> Edited<[f32; 4]> {
    let resp = ui.interact(r, id, Sense::click());
    info(&resp, ui, Role::ColorWell, name, None);
    let p = ui.painter();
    let c = theme::show_color([value[0], value[1], value[2]]);
    p.rect_filled(r, theme::ROUND, c);
    if alpha && value[3] < 0.999 {
        // right half: over a checkerboard
        let half = r.with_min_x(r.center().x);
        let q = p.with_clip_rect(p.clip_rect().intersect(half));
        q.rect_filled(r, theme::ROUND, Color32::from_gray(0x60));
        let s = r.height() / 2.0;
        for i in 0..(half.width() / s).ceil() as i32 {
            q.rect_filled(Rect::from_min_size(half.min + vec2(i as f32 * s, if i % 2 == 0 { 0.0 } else { s }), vec2(s, s)), 0.0, Color32::from_gray(0xa0));
        }
        q.rect_filled(r, theme::ROUND, c.gamma_multiply(value[3].clamp(0.0, 1.0)));
    }
    let line = tint.unwrap_or(if resp.hovered() { Color32::from_gray(0x9a) } else { Color32::from_gray(0x55) });
    p.rect_stroke(r, theme::ROUND, Stroke::new(if tint.is_some() { 2.0 } else { 1.0 }, line), StrokeKind::Inside);
    let mut out = None;
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(228.0);
        out = picker(ui, id.with("picker"), value, alpha, palette);
    });
    Edited { value: out, together: false, response: resp }
}
/// The colour picker itself: hue ring replaced by a square and a bar, numbers, hex, palette.
pub fn picker(ui: &mut Ui, id: Id, value: [f32; 4], alpha: bool, palette: &dyn Fn() -> Vec<[f32; 3]>) -> Option<[f32; 4]> {
    use genga_core::color::{hsv_to_rgb, linear_to_srgb, rgb_to_hsv, srgb_to_linear};
    // brighter than white is kept as a factor
    let gain = value[0].max(value[1]).max(value[2]).max(1.0);
    let srgb = [0, 1, 2].map(|i| linear_to_srgb((value[i] / gain).clamp(0.0, 1.0)));
    let mut hsv = rgb_to_hsv(srgb);
    // greys have no hue: keep the last one
    let kept: Option<[f32; 3]> = ui.data(|d| d.get_temp(id));
    if let Some(k) = kept {
        let same = hsv_to_rgb(k).iter().zip(srgb).all(|(a, b)| (a - b).abs() < 2e-3);
        if same {
            hsv = k;
        }
    }
    let (w, pad) = (ui.available_width(), 4.0);
    let (area, _) = ui.allocate_exact_size(vec2(w, 150.0), Sense::hover());
    let sq = Rect::from_min_max(area.min + vec2(pad, pad), pos2(area.right() - 26.0, area.bottom() - pad));
    let bar = Rect::from_min_max(pos2(area.right() - 18.0, sq.top()), pos2(area.right() - pad, sq.bottom()));
    let pure = |h: f32, s: f32, v: f32| {
        let c = hsv_to_rgb([h, s, v]).map(|x| (x * 255.0).round() as u8);
        Color32::from_rgb(c[0], c[1], c[2])
    };
    let mut m = egui::Mesh::default();
    const N: u32 = 12;
    for y in 0..=N {
        for x in 0..=N {
            let (s, v) = (x as f32 / N as f32, 1.0 - y as f32 / N as f32);
            m.colored_vertex(sq.lerp_inside(vec2(s, 1.0 - v)), pure(hsv[0], s, v));
            if x < N && y < N {
                let i = y * (N + 1) + x;
                m.add_triangle(i, i + 1, i + N + 1);
                m.add_triangle(i + 1, i + N + 2, i + N + 1);
            }
        }
    }
    ui.painter().add(m);
    let mut m = egui::Mesh::default();
    for y in 0..=24u32 {
        let c = pure(y as f32 / 24.0, 1.0, 1.0);
        m.colored_vertex(bar.lerp_inside(vec2(0.0, y as f32 / 24.0)), c);
        m.colored_vertex(bar.lerp_inside(vec2(1.0, y as f32 / 24.0)), c);
        if y < 24 {
            m.add_triangle(y * 2, y * 2 + 1, y * 2 + 2);
            m.add_triangle(y * 2 + 1, y * 2 + 3, y * 2 + 2);
        }
    }
    ui.painter().add(m);
    let mut changed = false;
    let a = ui.interact(sq, id.with("sv"), Sense::click_and_drag());
    info(&a, ui, Role::ColorWell, "Saturation and brightness", None);
    if let Some(p) = a.interact_pointer_pos() {
        hsv[1] = ((p.x - sq.left()) / sq.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((p.y - sq.top()) / sq.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let b = ui.interact(bar.expand(3.0), id.with("hue"), Sense::click_and_drag());
    info(&b, ui, Role::Slider, "Hue", None);
    if let Some(p) = b.interact_pointer_pos() {
        hsv[0] = ((p.y - bar.top()) / bar.height()).clamp(0.0, 0.9999);
        changed = true;
    }
    let at = sq.lerp_inside(vec2(hsv[1], 1.0 - hsv[2]));
    ui.painter().circle(at, 5.0, pure(hsv[0], hsv[1], hsv[2]), Stroke::new(1.5, Color32::WHITE));
    ui.painter().circle_stroke(at, 6.2, Stroke::new(1.0, Color32::from_black_alpha(160)));
    let y = bar.top() + bar.height() * hsv[0];
    ui.painter().rect(Rect::from_center_size(pos2(bar.center().x, y), vec2(bar.width() + 6.0, 5.0)), 2.0, pure(hsv[0], 1.0, 1.0), Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);

    let mut out = value;
    if changed {
        ui.data_mut(|d| d.insert_temp(id, hsv));
        let c = hsv_to_rgb(hsv);
        (0..3).for_each(|i| out[i] = srgb_to_linear(c[i]) * gain);
    }
    // ---- numbers
    let mode_id = id.with("mode");
    let mut mode: u8 = ui.data(|d| d.get_temp(mode_id)).unwrap_or(0);
    let row = |ui: &mut Ui| ui.allocate_exact_size(vec2(w, theme::ROW), Sense::hover()).0.shrink2(vec2(pad, 0.5));
    let r = row(ui);
    let names: Vec<(String, String)> = ["RGB", "HSV"].iter().enumerate().map(|(i, n)| (i.to_string(), n.to_string())).collect();
    if let Some(m) = choice_row(ui, id.with("modes"), r, &mode.to_string(), &names, "Colour model").value {
        mode = m.parse().unwrap_or(0);
        ui.data_mut(|d| d.insert_temp(mode_id, mode));
    }
    let spec = Spec { min: 0.0, slider: Some((0.0, 1.0)), ..Default::default() };
    let one = Spec { max: 1.0, ..spec.clone() };
    for i in 0..3 {
        let r = row(ui);
        let label = [["Red", "Green", "Blue"], ["Hue", "Saturation", "Value"]][mode as usize & 1][i];
        let n = Number { label, round: stack(i == 0, i == 2), ..Number::new(label, if mode == 0 { &spec } else { &one }) };
        let v = if mode == 0 { value[i] } else { hsv[i] };
        if let Some(x) = number(ui, id.with(("n", mode, i)), r.expand2(vec2(0.0, 1.0)), v as f64, &n).value {
            if mode == 0 {
                out[i] = x as f32;
            } else {
                hsv[i] = x as f32;
                ui.data_mut(|d| d.insert_temp(id, hsv));
                let c = hsv_to_rgb(hsv);
                (0..3).for_each(|i| out[i] = srgb_to_linear(c[i]) * gain);
            }
            changed = true;
        }
    }
    if alpha {
        let r = row(ui);
        if let Some(x) = number(ui, id.with("alpha"), r, value[3] as f64, &Number { label: "Alpha", ..Number::new("Alpha", &one) }).value {
            (out[3], changed) = (x as f32, true);
        }
    }
    let r = row(ui);
    let [cr, cg, cb] = genga_core::color::linear_to_srgb8([out[0], out[1], out[2]]);
    let (l, f) = r.split_left_right_at_x(r.left() + 34.0);
    ui.painter().text(l.left_center(), Align2::LEFT_CENTER, "Hex", theme::font(), theme::TEXT_DIM);
    if let Some(t) = text(ui, id.with("hex"), f, &format!("#{cr:02x}{cg:02x}{cb:02x}"), "Hex", "#rrggbb").value {
        let t = if t.starts_with('#') || !t.chars().all(|c| c.is_ascii_hexdigit()) { t } else { format!("#{t}") };
        if let Ok(c) = genga_core::color::parse_color_str(&t) {
            out[..3].copy_from_slice(&c[..3]);
            changed = true;
        }
    }
    let colors = palette();
    if !colors.is_empty() {
        let s = 18.0;
        let cols = ((w - 2.0 * pad) / (s + 2.0)).floor().max(1.0) as usize;
        let rows = colors.len().min(cols * 2).div_ceil(cols);
        let (r, _) = ui.allocate_exact_size(vec2(w, rows as f32 * (s + 2.0) + 2.0), Sense::hover());
        for (i, c) in colors.iter().take(cols * 2).enumerate() {
            let q = Rect::from_min_size(r.min + vec2(pad + (i % cols) as f32 * (s + 2.0), 2.0 + (i / cols) as f32 * (s + 2.0)), vec2(s, s));
            let resp = ui.interact(q, id.with(("palette", i)), Sense::click());
            info(&resp, ui, Role::Button, &format!("Palette colour {}", i + 1), None);
            ui.painter().rect(q, 3.0, theme::show_color(*c), Stroke::new(1.0, if resp.hovered() { Color32::WHITE } else { theme::LINE }), StrokeKind::Inside);
            if resp.clicked() {
                out[..3].copy_from_slice(c);
                changed = true;
            }
        }
    }
    (changed && out != value).then_some(out)
}
