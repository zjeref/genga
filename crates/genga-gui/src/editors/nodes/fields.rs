//! Values inside nodes. Painted by hand so that they zoom with the node and stay sharp; menus and
//! colour pickers open at normal size.

use super::tree::words;
use crate::{canvas::*, *};
use egui::{Align2, Color32, CursorIcon, Id, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, Role, pos2, vec2};
use genga_core::color;

const BACK: Color32 = Color32::from_gray(0x24);
const BACK_HOVER: Color32 = Color32::from_gray(0x2e);
const EDGE: Color32 = Color32::from_gray(0x16);

/// Where a value stands with animation: decides the colour of its field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyed {
    #[default]
    No,
    /// has keys, none here
    Animated,
    /// has a key on this frame
    Here,
    Driven,
}
impl Keyed {
    fn tint(self) -> Option<Color32> {
        match self {
            Keyed::No => None,
            Keyed::Animated => Some(theme::ANIMATED),
            Keyed::Here => Some(theme::KEYED),
            Keyed::Driven => Some(theme::DRIVEN),
        }
    }
}

pub struct Num<'a> {
    pub label: &'a str,
    pub min: f32,
    pub max: f32,
    pub whole: bool,
    /// stored in radians, shown in degrees
    pub degrees: bool,
    pub keyed: Keyed,
}
impl<'a> Num<'a> {
    pub fn new(label: &'a str) -> Self {
        Num { label, min: f32::NEG_INFINITY, max: f32::INFINITY, whole: false, degrees: false, keyed: Keyed::No }
    }
    pub fn range(self, min: f32, max: f32) -> Self {
        Num { min, max, ..self }
    }
}
/// What the user did to a value.
pub enum Edit<T> {
    /// still dragging
    Drag(T),
    /// typed or chosen: one step
    Set(T),
}

fn back(ui: &Ui, r: Rect, z: f32, resp: &Response, keyed: Keyed) {
    let c = match keyed.tint() {
        Some(k) => k.lerp_to_gamma(Color32::BLACK, 0.25),
        None if resp.hovered() || resp.dragged_by(egui::PointerButton::Primary) => BACK_HOVER,
        None => BACK,
    };
    ui.painter().rect(r, 4.0 * z, c, Stroke::new(1.0, EDGE), StrokeKind::Inside);
}

/// Drag sideways to change, click to type, Shift for small steps. A 0..1 value is shown as a bar.
pub fn number(ui: &mut Ui, id: Id, r: Rect, z: f32, n: &Num, v: f32) -> (Response, Option<Edit<f32>>) {
    let show = |v: f32| if n.degrees { v.to_degrees() } else { v };
    let read = |v: f32| if n.degrees { v.to_radians() } else { v };
    let lim = |v: f32| {
        let v = v.clamp(n.min, n.max);
        if n.whole { v.round() } else { v }
    };
    let typing = id.with("typing");
    if let Some(mut text) = ui.data(|d| d.get_temp::<String>(typing)) {
        let resp = ui.put(r, egui::TextEdit::singleline(&mut text).id(id.with("text")).font(font((11.5 * z).max(8.0))).margin(vec2(5.0 * z, 1.0)));
        let first = ui.data(|d| d.get_temp::<bool>(id.with("first"))).unwrap_or(false);
        if first {
            resp.request_focus();
            select_all(ui, id.with("text"), &text);
            ui.data_mut(|d| d.remove::<bool>(id.with("first")));
        } else if resp.lost_focus() || !resp.has_focus() {
            ui.data_mut(|d| d.remove::<String>(typing));
            let out = if ui.input(|i| i.key_pressed(Key::Escape)) { None } else { arithmetic(&text) };
            return (resp, out.map(|x| Edit::Set(lim(read(x as f32)))));
        }
        ui.data_mut(|d| d.insert_temp(typing, text));
        return (resp, None);
    }
    let resp = ui.interact(r, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::SpinButton, true, n.label);
        i.value = Some(show(v) as f64);
        i
    });
    back(ui, r, z, &resp, n.keyed);
    let slider = n.max - n.min <= 2.0 && !n.whole;
    if slider {
        let f = ((v - n.min) / (n.max - n.min)).clamp(0.0, 1.0);
        let w = (r.width() * f).max(0.0);
        if w > 1.0 {
            let rad = (4.0 * z).min(w * 0.5);
            ui.painter().rect_filled(r.with_max_x(r.left() + w).shrink(1.0), rad, theme::ACCENT.gamma_multiply(if resp.hovered() { 1.0 } else { 0.85 }));
        }
    }
    let inner = r.shrink2(vec2(7.0 * z, 0.0));
    let text = if n.whole { format!("{}", show(v).round() as i64) } else if n.degrees { format!("{}°", short(show(v))) } else { long(v) };
    if n.label.is_empty() {
        text_in(ui.painter(), inner, Align2::CENTER_CENTER, &text, 11.5 * z, theme::TEXT);
    } else {
        let g = ui.painter().layout_no_wrap(text, font(11.5 * z), theme::TEXT);
        let at = Align2::RIGHT_CENTER.align_size_within_rect(g.size(), inner);
        let room = at.left() - inner.left() - 4.0 * z;
        ui.painter().galley(at.min, g, theme::TEXT);
        text_in(ui.painter(), Rect::from_min_size(inner.min, vec2(room, inner.height())), Align2::LEFT_CENTER, n.label, 11.5 * z, theme::TEXT);
    }
    if resp.clicked() {
        let t = if n.whole { format!("{}", v.round() as i64) } else { short6(show(v)) };
        ui.data_mut(|d| {
            d.insert_temp(typing, t);
            d.insert_temp(id.with("first"), true);
        });
        ui.ctx().request_repaint();
    }
    let at = id.with("at");
    if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.data_mut(|d| d.insert_temp(at, v));
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        let (dx, m) = ui.input(|i| (i.pointer.delta().x, i.modifiers));
        let slow = if m.shift { 0.1 } else { 1.0 };
        let now = ui.data(|d| d.get_temp::<f32>(at)).unwrap_or(v);
        let speed = if slider { (n.max - n.min) / r.width().max(20.0) } else if n.whole { 0.1 } else if n.degrees { 0.5f32.to_radians() } else { 0.01 * now.abs().clamp(1.0, 1e5) / z.clamp(0.5, 1.0) };
        let now = (now + dx * speed * slow).clamp(n.min, n.max);
        ui.data_mut(|d| d.insert_temp(at, now));
        let new = lim(if m.command && !n.whole { let s = if n.degrees { 5f32.to_radians() } else { 0.1 }; (now / s).round() * s } else { now });
        if new != v {
            return (resp, Some(Edit::Drag(new)));
        }
    }
    (resp, None)
}
fn select_all(ui: &Ui, id: Id, text: &str) {
    let mut s = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    s.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
    s.store(ui.ctx(), id);
}
/// As Blender shows node values: three decimals, more for tiny ones.
fn long(v: f32) -> String {
    match v.abs() {
        a if a >= 1e5 => format!("{v:.0}"),
        a if a >= 1000.0 => format!("{v:.1}"),
        a if a > 0.0 && a < 0.01 => format!("{v:.5}"),
        _ => format!("{v:.3}"),
    }
}
fn short6(v: f32) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `2*3.5`, `pi/4`, `-(1+2)^2`. Also `1,5`.
pub fn arithmetic(s: &str) -> Option<f64> {
    struct P<'a>(&'a [u8], usize);
    impl P<'_> {
        fn peek(&mut self) -> u8 {
            while self.0.get(self.1) == Some(&b' ') {
                self.1 += 1;
            }
            self.0.get(self.1).copied().unwrap_or(0)
        }
        fn sum(&mut self) -> Option<f64> {
            let mut v = self.product()?;
            loop {
                match self.peek() {
                    b'+' => { self.1 += 1; v += self.product()? }
                    b'-' => { self.1 += 1; v -= self.product()? }
                    _ => return Some(v),
                }
            }
        }
        fn product(&mut self) -> Option<f64> {
            let mut v = self.power()?;
            loop {
                match self.peek() {
                    b'*' => { self.1 += 1; v *= self.power()? }
                    b'/' => { self.1 += 1; v /= self.power()? }
                    b'%' => { self.1 += 1; v %= self.power()? }
                    _ => return Some(v),
                }
            }
        }
        fn power(&mut self) -> Option<f64> {
            if self.peek() == b'-' {
                self.1 += 1;
                return Some(-self.power()?);
            }
            let v = self.atom()?;
            if self.peek() == b'^' {
                self.1 += 1;
                return Some(v.powf(self.power()?));
            }
            Some(v)
        }
        fn atom(&mut self) -> Option<f64> {
            if self.peek() == b'+' {
                self.1 += 1;
            }
            if self.peek() == b'(' {
                self.1 += 1;
                let v = self.sum()?;
                return (self.peek() == b')').then(|| { self.1 += 1; v });
            }
            let from = self.1;
            while matches!(self.0.get(self.1), Some(c) if c.is_ascii_alphanumeric() || *c == b'.' || (matches!(c, b'+' | b'-') && self.1 > from && self.0[self.1 - 1] == b'e' && self.0[from].is_ascii_digit())) {
                self.1 += 1;
            }
            match std::str::from_utf8(&self.0[from..self.1]).ok()? {
                "pi" => Some(std::f64::consts::PI),
                "tau" => Some(std::f64::consts::TAU),
                w => w.parse().ok().filter(|v: &f64| v.is_finite()),
            }
        }
    }
    let s = s.trim().trim_end_matches('°').replace(',', ".").to_lowercase();
    let mut p = P(s.as_bytes(), 0);
    let v = p.sum()?;
    (p.peek() == 0 && v.is_finite()).then_some(v)
}

pub fn check(ui: &mut Ui, id: Id, r: Rect, z: f32, label: &str, on: bool, keyed: Keyed) -> (Response, bool) {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    let b = Rect::from_center_size(pos2(r.left() + 8.0 * z, r.center().y), vec2(13.0 * z, 13.0 * z));
    let fill = if on { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { keyed.tint().unwrap_or(theme::WIDGET) };
    ui.painter().rect_filled(b, 3.0 * z, fill);
    if on {
        let w = Stroke::new(1.8 * z, Color32::WHITE);
        let k = |x: f32, y: f32| b.min + b.size() * vec2(x, y);
        ui.painter().add(egui::Shape::line(vec![k(0.22, 0.52), k(0.42, 0.72), k(0.78, 0.28)], w));
    }
    text_in(ui.painter(), r.with_min_x(b.right() + 6.0 * z), Align2::LEFT_CENTER, label, 11.5 * z, theme::TEXT);
    let hit = resp.clicked();
    (resp, hit)
}

pub fn arrow(ui: &Ui, c: Pos2, s: f32, color: Color32) {
    ui.painter().add(egui::Shape::line(vec![c + vec2(-s, -s * 0.5), c + vec2(0.0, s * 0.5), c + vec2(s, -s * 0.5)], Stroke::new((s * 0.45).max(1.0), color)));
}
/// A field that opens a list. Long lists get several columns.
pub fn choice(ui: &mut Ui, id: Id, r: Rect, z: f32, label: &str, now: &str, all: &[String]) -> Option<String> {
    let resp = ui.interact(r, id, Sense::click());
    let text = words(now);
    resp.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::ComboBox, true, label);
        i.current_text_value = Some(text.clone());
        i
    });
    let c = if resp.hovered() { theme::WIDGET_HOVER.gamma_multiply(0.8) } else { BACK_HOVER };
    ui.painter().rect(r, 4.0 * z, c, Stroke::new(1.0, EDGE), StrokeKind::Inside);
    text_in(ui.painter(), r.shrink2(vec2(7.0 * z, 0.0)).with_max_x(r.right() - 18.0 * z), Align2::LEFT_CENTER, &text, 11.5 * z, theme::TEXT);
    arrow(ui, pos2(r.right() - 10.0 * z, r.center().y), 3.5 * z, theme::TEXT_DIM);
    let resp = resp.on_hover_text(label);
    let mut out = None;
    egui::Popup::menu(&resp).show(|ui| {
        if !label.is_empty() {
            ui.label(egui::RichText::new(label).color(theme::TEXT_DIM));
        }
        ui.horizontal_top(|ui| {
            for part in all.chunks(14) {
                ui.vertical(|ui| {
                    ui.set_min_width(110.0);
                    for a in part {
                        if ui.add_sized([110.0, 20.0], egui::Button::selectable(a == now, words(a)).right_text("")).clicked() {
                            out = Some(a.clone());
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    out
}

pub fn text_field(ui: &mut Ui, id: Id, r: Rect, z: f32, hint: &str, now: &str) -> Option<String> {
    let key = id.with("typed");
    let mut text = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| now.to_string());
    let resp = ui.put(r, egui::TextEdit::singleline(&mut text).id(id).hint_text(hint).font(font((11.5 * z).max(7.0))).margin(vec2(6.0 * z, 2.0 * z)));
    if resp.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, text));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(key));
    (resp.lost_focus() && text != now && !ui.input(|i| i.key_pressed(Key::Escape))).then_some(text)
}

/// Linear colour to what the screen shows.
pub fn screen(c: [f32; 4]) -> Color32 {
    let [r, g, b] = color::linear_to_srgb8([c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)]);
    Color32::from_rgb(r, g, b)
}
/// A colour patch that opens a picker.
pub fn swatch(ui: &mut Ui, id: Id, r: Rect, z: f32, label: &str, c: [f32; 4], alpha: bool) -> Option<Edit<[f32; 4]>> {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, label));
    let solid = screen(c);
    ui.painter().rect_filled(r, 4.0 * z, solid);
    if alpha && c[3] < 1.0 {
        let half = r.with_min_x(r.center().x);
        checker(ui, half, 4.0 * z);
        ui.painter().rect_filled(half, 0.0, Color32::from_rgba_unmultiplied(solid.r(), solid.g(), solid.b(), (c[3] * 255.0) as u8));
    }
    ui.painter().rect_stroke(r, 4.0 * z, Stroke::new(1.0, if resp.hovered() { Color32::WHITE } else { EDGE }), StrokeKind::Inside);
    let resp = resp.on_hover_text(format!("{label}  #{:02x}{:02x}{:02x}", solid.r(), solid.g(), solid.b()));
    let mut out = None;
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| out = picker(ui, id, c, alpha));
    out
}
/// Square and hue bar, values and hex.
pub fn picker(ui: &mut Ui, id: Id, c: [f32; 4], alpha: bool) -> Option<Edit<[f32; 4]>> {
    ui.set_width(220.0);
    let mut out = None;
    // values brighter than white keep their brightness
    let top = c[0].max(c[1]).max(c[2]).max(1.0);
    // hue survives greys and black while the picker is open
    let key = id.with("hsva");
    let now = egui::ecolor::Hsva::from_rgba_premultiplied(c[0] / top * c[3], c[1] / top * c[3], c[2] / top * c[3], c[3]);
    let same = |a: egui::ecolor::Hsva| {
        let r = a.to_rgba_unmultiplied();
        (0..4).all(|i| (r[i] - if i < 3 { c[i] / top } else { c[3] }).abs() < 2e-3)
    };
    let mut h = ui.data(|d| d.get_temp(key)).filter(|h| same(*h)).unwrap_or(now);
    let kind = if alpha { egui::color_picker::Alpha::OnlyBlend } else { egui::color_picker::Alpha::Opaque };
    if egui::color_picker::color_picker_hsva_2d(ui, &mut h, kind) {
        ui.data_mut(|d| d.insert_temp(key, h));
        let r = h.to_rgba_unmultiplied();
        out = Some(Edit::Drag([r[0] * top, r[1] * top, r[2] * top, if alpha { r[3] } else { c[3] }]));
    }
    ui.horizontal(|ui| {
        ui.label("Hex");
        let s = screen(c);
        let hex = format!("#{:02x}{:02x}{:02x}", s.r(), s.g(), s.b());
        let r = ui.available_rect_before_wrap().with_max_y(ui.cursor().top() + 20.0);
        if let Some(t) = text_field(ui, id.with("hex"), Rect::from_min_size(r.min, vec2(120.0, 20.0)), 1.0, "#rrggbb", &hex) {
            if let Ok(n) = color::parse_color_str(&t) {
                out = Some(Edit::Set([n[0], n[1], n[2], c[3]]));
            }
        }
    });
    out
}
pub fn checker(ui: &Ui, r: Rect, s: f32) {
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 0.0, Color32::from_gray(90));
    let (nx, ny) = ((r.width() / s).ceil().min(80.0) as i32, (r.height() / s).ceil().min(80.0) as i32);
    for y in 0..ny {
        for x in (y % 2..nx).step_by(2) {
            p.rect_filled(Rect::from_min_size(r.min + vec2(x as f32, y as f32) * s, vec2(s, s)), 0.0, Color32::from_gray(140));
        }
    }
}

// ---------------------------------------------------------------- colour ramps

pub const RAMP_HEIGHT: f32 = 92.0;
type Stop = (f32, [f32; 4]);
fn stops(v: &Value) -> Vec<Stop> {
    let mut e: Vec<Stop> = v["elements"].as_array().into_iter().flatten().filter_map(|e| Some((e["position"].as_f64()? as f32, color::parse_color(&e["color"]).ok()?))).collect();
    if e.is_empty() {
        e = vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0; 4])];
    }
    e
}
fn ramp_value(e: &[Stop], how: &str) -> Value {
    json!({ "interpolation": how, "elements": e.iter().map(|(p, c)| json!({ "position": p, "color": c })).collect::<Vec<_>>() })
}
/// The ramp at `x`, as the renderer computes it.
pub fn ramp_at(e: &[Stop], how: &str, x: f32) -> [f32; 4] {
    let i = e.partition_point(|k| k.0 <= x);
    let last = e.len() - 1;
    if !matches!(how, "CARDINAL" | "B_SPLINE") {
        if i == 0 || i > last {
            return e[i.min(last)].1;
        }
        let (a, b) = (e[i - 1], e[i]);
        let t = (x - a.0) / (b.0 - a.0).max(1e-6);
        let t = match how {
            "CONSTANT" => 0.0,
            "EASE" => t * t * (3.0 - 2.0 * t),
            _ => t,
        };
        return std::array::from_fn(|c| a.1[c] + (b.1[c] - a.1[c]) * t);
    }
    let k = |j: usize| e[(i + j).saturating_sub(2).min(last)].1;
    let a = if i == 0 { 0.0 } else { e[i - 1].0 };
    let b = if i > last { 1.0 } else { e[i].0 };
    let t = if b > a { ((x - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
    let (s, t2, t3) = (1.0 - t, t * t, t * t * t);
    let w = if how == "B_SPLINE" {
        [s * s * s / 6.0, (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0, (3.0 * s * s * s - 6.0 * s * s + 4.0) / 6.0, t3 / 6.0]
    } else {
        let c = 0.71;
        [-c * t3 + 2.0 * c * t2 - c * t, (2.0 - c) * t3 + (c - 3.0) * t2 + 1.0, (c - 2.0) * t3 + (3.0 - 2.0 * c) * t2 + c * t, c * t3 - c * t2]
    };
    std::array::from_fn(|c| (0..4).map(|j| k(j)[c] * w[j]).sum::<f32>().clamp(0.0, 1.0))
}
/// Buttons, the bar with its handles, and the chosen stop. Ctrl+click on the bar adds a stop.
pub fn ramp(ui: &mut Ui, id: Id, r: Rect, z: f32, v: &Value) -> Option<Edit<Value>> {
    let mut e = stops(v);
    let how = v["interpolation"].as_str().unwrap_or("LINEAR").to_string();
    let sel_id = id.with("stop");
    let mut sel = ui.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0).min(e.len() - 1);
    let mut out = None;
    let row = |i: f32| Rect::from_min_size(pos2(r.left(), r.top() + i * 23.0 * z), vec2(r.width(), 20.0 * z));
    let cut = |r: Rect, a: f32, b: f32| Rect::from_x_y_ranges(r.left() + r.width() * a..=r.left() + r.width() * b - 2.0 * z, r.y_range());
    let top = row(0.0);
    let b = 22.0 * z / r.width();
    if small_button(ui, id.with("add"), cut(top, 0.0, b), z, "+", "Add a stop") && e.len() < 32 {
        let (a, c) = if sel + 1 < e.len() { (sel, sel + 1) } else { (sel.saturating_sub(1), sel) };
        let x = (e[a].0 + e[c].0) * 0.5;
        sel = c.max(1).min(e.len());
        e.insert(sel, (x, ramp_at(&e, &how, x)));
        out = Some(Edit::Set(ramp_value(&e, &how)));
    }
    if small_button(ui, id.with("remove"), cut(top, b, 2.0 * b), z, "−", "Remove the chosen stop") && e.len() > 1 {
        e.remove(sel);
        sel = sel.min(e.len() - 1);
        out = Some(Edit::Set(ramp_value(&e, &how)));
    }
    if small_button(ui, id.with("flip"), cut(top, 2.0 * b, 3.0 * b), z, "↔", "Flip the ramp") {
        e.iter_mut().for_each(|s| s.0 = 1.0 - s.0);
        e.reverse();
        sel = e.len() - 1 - sel;
        out = Some(Edit::Set(ramp_value(&e, &how)));
    }
    let all: Vec<String> = ["LINEAR", "EASE", "CONSTANT", "CARDINAL", "B_SPLINE"].map(String::from).into();
    if let Some(h) = choice(ui, id.with("how"), cut(top, 3.0 * b, 1.0), z, "Interpolation", &how, &all) {
        out = Some(Edit::Set(ramp_value(&e, &h)));
    }
    // the bar
    let bar = Rect::from_min_size(row(1.0).min, vec2(r.width(), 26.0 * z)).shrink2(vec2(4.0 * z, 0.0));
    let resp = ui.interact(bar.expand2(vec2(4.0 * z, 4.0 * z)), id.with("bar"), Sense::click_and_drag());
    if e.iter().any(|s| s.1[3] < 1.0) {
        checker(ui, bar, 5.0 * z);
    }
    let n = 64;
    let mut m = egui::Mesh::default();
    for i in 0..=n {
        let x = i as f32 / n as f32;
        // a sharp step at every constant stop needs no extra points: 64 columns are finer than the eye here
        let c = ramp_at(&e, &how, x);
        let s = screen(c);
        let s = Color32::from_rgba_unmultiplied(s.r(), s.g(), s.b(), (c[3].clamp(0.0, 1.0) * 255.0) as u8);
        let px = bar.left() + bar.width() * x;
        m.colored_vertex(pos2(px, bar.top()), s);
        m.colored_vertex(pos2(px, bar.bottom()), s);
        if i > 0 {
            let k = i as u32 * 2;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    ui.painter().add(m);
    ui.painter().rect_stroke(bar, 0.0, Stroke::new(1.0, EDGE), StrokeKind::Outside);
    let grab = id.with("grab");
    let at = |p: Pos2| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
    let press = ui.input(|i| i.pointer.press_origin());
    if let (true, Some(p)) = (resp.drag_started_by(egui::PointerButton::Primary) || resp.clicked(), press.or(resp.interact_pointer_pos())) {
        let x = at(p);
        if ui.input(|i| i.modifiers.command) {
            let k = e.partition_point(|s| s.0 < x);
            e.insert(k, (x, ramp_at(&stops(v), &how, x)));
            sel = k;
            out = Some(Edit::Set(ramp_value(&e, &how)));
        } else {
            sel = (0..e.len()).min_by(|a, b| (e[*a].0 - x).abs().total_cmp(&(e[*b].0 - x).abs())).unwrap_or(0);
            ui.data_mut(|d| d.insert_temp(grab, e[sel].0));
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.command) {
        let from = ui.data(|d| d.get_temp::<f32>(grab)).unwrap_or(e[sel].0);
        let now = (from + ui.input(|i| i.pointer.delta().x * if i.modifiers.shift { 0.1 } else { 1.0 }) / bar.width()).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(grab, now));
        let mut s = e.remove(sel);
        s.0 = now;
        sel = e.partition_point(|k| k.0 < now);
        e.insert(sel, s);
        out = Some(Edit::Drag(ramp_value(&e, &how)));
    }
    for (i, s) in e.iter().enumerate() {
        let x = bar.left() + bar.width() * s.0;
        let on = i == sel;
        let c = pos2(x, bar.bottom());
        ui.painter().vline(x, bar.y_range(), Stroke::new(if on { 1.6 } else { 1.0 }, if on { Color32::WHITE } else { Color32::from_gray(60) }));
        let b = Rect::from_center_size(c + vec2(0.0, 5.0 * z), vec2(8.0, 8.0) * z);
        ui.painter().rect(b, 1.5 * z, screen(s.1), Stroke::new(if on { 1.6 * z } else { 1.0 }, if on { Color32::WHITE } else { Color32::BLACK }), StrokeKind::Outside);
    }
    let low = Rect::from_min_size(pos2(r.left(), bar.bottom() + 17.0 * z), vec2(r.width(), 20.0 * z));
    let (rx, ed) = number(ui, id.with("pos"), cut(low, 0.0, 0.55), z, &Num::new("Pos").range(0.0, 1.0), e[sel].0);
    drop(rx);
    match ed {
        Some(Edit::Drag(x)) | Some(Edit::Set(x)) => {
            let mut s = e.remove(sel);
            s.0 = x;
            sel = e.partition_point(|k| k.0 < x);
            e.insert(sel, s);
            out = Some(Edit::Drag(ramp_value(&e, &how)));
        }
        None => {}
    }
    match swatch(ui, id.with("color"), cut(low, 0.55, 1.0), z, "Color of the stop", e[sel].1, true) {
        Some(Edit::Drag(c)) => {
            e[sel].1 = c;
            out = Some(Edit::Drag(ramp_value(&e, &how)));
        }
        Some(Edit::Set(c)) => {
            e[sel].1 = c;
            out = Some(Edit::Set(ramp_value(&e, &how)));
        }
        None => {}
    }
    ui.data_mut(|d| d.insert_temp(sel_id, sel));
    out
}
pub fn small_button(ui: &mut Ui, id: Id, r: Rect, z: f32, text: &str, tip: &str) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    ui.painter().rect_filled(r, 3.0 * z, if resp.is_pointer_button_down_on() { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font(12.0 * z), theme::TEXT);
    resp.on_hover_text(tip).clicked()
}

// ---------------------------------------------------------------- RGB curves

pub const CURVES_HEIGHT: f32 = 186.0;
/// Bezier handles of a curve through points: the same rule as the shader compiler's.
fn handles(p: &[[f32; 2]]) -> Vec<[[f32; 2]; 2]> {
    use genga_core::{Vec2, vec2};
    const HANDLE: f32 = 0.390411;
    let v = |i: usize| Vec2::from(p[i]);
    let n = p.len();
    let near = |i: usize, back: bool| {
        let (a, b) = (v(i) - v(i - 1), v(i + 1) - v(i));
        (a.normalize_or_zero() + b.normalize_or_zero()).normalize_or_zero() * HANDLE * if back { -a.length() } else { b.length() }
    };
    (0..n.saturating_sub(1))
        .map(|i| {
            let (a, b, first, last) = (v(i), v(i + 1), i == 0, i + 2 == n);
            let long = (b - a).length() * HANDLE;
            let mut l = if first { Vec2::ZERO } else { near(i, false) };
            let mut r = if last { Vec2::ZERO } else { near(i + 1, true) };
            if first {
                let d = b + r - a;
                l = vec2(d.x.max(0.0), d.y).normalize_or_zero() * long;
            }
            if last {
                let d = a + if first { Vec2::ZERO } else { l } - b;
                r = vec2(d.x.min(0.0), d.y).normalize_or_zero() * long;
            }
            let (wide, room) = (l.x.abs() + r.x.abs(), b.x - a.x);
            let k = if wide > room { room / wide } else { 1.0 };
            [(a + l * k).to_array(), (b + r * k).to_array()]
        })
        .collect()
}
/// Channel tabs, the graph, and the chosen point. Click adds a point, X removes it.
pub fn curves(ui: &mut Ui, id: Id, r: Rect, z: f32, v: &Value) -> Option<Edit<Value>> {
    let mut all: Vec<Vec<[f32; 2]>> = serde_json::from_value(v["curves"].clone()).unwrap_or_default();
    all.resize(4, vec![[0.0, 0.0], [1.0, 1.0]]);
    let (tab_id, sel_id) = (id.with("tab"), id.with("point"));
    let mut tab = ui.data(|d| d.get_temp::<usize>(tab_id)).unwrap_or(3);
    let mut sel = ui.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0);
    let mut out = None;
    let value = |all: &Vec<Vec<[f32; 2]>>| {
        let mut n = v.clone();
        n["curves"] = json!(all);
        n
    };
    let colors = [theme::AXIS_X, theme::AXIS_Y, theme::AXIS_Z, Color32::from_gray(220)];
    let w = r.width() / 5.0;
    for (k, (i, l)) in [(3, "C"), (0, "R"), (1, "G"), (2, "B")].into_iter().enumerate() {
        let b = Rect::from_min_size(pos2(r.left() + w * k as f32, r.top()), vec2(w - 2.0 * z, 19.0 * z));
        let resp = ui.interact(b, id.with(("tab", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, tab == i, ["Red", "Green", "Blue", "Combined"][i]));
        ui.painter().rect_filled(b, 3.0 * z, if tab == i { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
        ui.painter().text(b.center(), Align2::CENTER_CENTER, l, font(11.5 * z), if tab == i { Color32::WHITE } else { colors[i] });
        if resp.clicked() {
            (tab, sel) = (i, 0);
        }
    }
    if small_button(ui, id.with("reset"), Rect::from_min_size(pos2(r.left() + 4.0 * w, r.top()), vec2(w, 19.0 * z)), z, "↺", "Reset this curve") {
        all[tab] = vec![[0.0, 0.0], [1.0, 1.0]];
        out = Some(Edit::Set(value(&all)));
    }
    let g = Rect::from_min_max(pos2(r.left(), r.top() + 23.0 * z), pos2(r.right(), r.bottom() - 25.0 * z));
    let resp = ui.interact(g, id.with("graph"), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(g.intersect(ui.clip_rect()));
    p.rect_filled(g, 2.0, theme::WELL);
    for i in 1..4 {
        let t = i as f32 / 4.0;
        let s = Stroke::new(1.0, Color32::from_gray(0x2c));
        p.vline(g.left() + g.width() * t, g.y_range(), s);
        p.hline(g.x_range(), g.top() + g.height() * t, s);
    }
    let place = |q: [f32; 2]| pos2(g.left() + g.width() * q[0], g.bottom() - g.height() * q[1]);
    for i in [0, 1, 2, 3] {
        if i != tab && all[i] != [[0.0, 0.0], [1.0, 1.0]] {
            draw_curve(&p, &all[i], place, Stroke::new(z, colors[i].gamma_multiply(0.45)), g);
        }
    }
    let c = &mut all[tab];
    let world = |q: Pos2| [((q.x - g.left()) / g.width()).clamp(0.0, 1.0), ((g.bottom() - q.y) / g.height()).clamp(0.0, 1.0)];
    let press = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
    if let (true, Some(m)) = (resp.drag_started_by(egui::PointerButton::Primary) || resp.clicked(), press) {
        let near = (0..c.len()).map(|i| (i, place(c[i]).distance(m))).min_by(|a, b| a.1.total_cmp(&b.1));
        match near {
            Some((i, d)) if d < 9.0 * z.max(0.8) => sel = i,
            _ => {
                let q = world(m);
                sel = c.partition_point(|k| k[0] < q[0]);
                c.insert(sel, q);
                out = Some(Edit::Drag(Value::Null));
            }
        }
    }
    sel = sel.min(c.len() - 1);
    if let (true, Some(m)) = (resp.dragged_by(egui::PointerButton::Primary), resp.interact_pointer_pos()) {
        let mut q = world(m);
        // points keep their order
        if sel > 0 { q[0] = q[0].max(c[sel - 1][0] + 0.001) }
        if sel + 1 < c.len() { q[0] = q[0].min(c[sel + 1][0] - 0.001) }
        if q != c[sel] {
            c[sel] = q;
            out = Some(Edit::Drag(Value::Null));
        }
    }
    if resp.hovered() && c.len() > 2 && (pressed(ui, NONE, Key::X) || pressed(ui, NONE, Key::Delete)) {
        c.remove(sel);
        sel = sel.min(c.len() - 1);
        out = Some(Edit::Set(Value::Null));
    }
    draw_curve(&p, c, place, Stroke::new(1.6 * z, colors[tab]), g);
    for (i, q) in c.iter().enumerate() {
        let on = i == sel;
        p.circle(place(*q), 3.2 * z, if on { Color32::WHITE } else { Color32::from_gray(30) }, Stroke::new(1.2 * z, Color32::WHITE));
    }
    let low = Rect::from_min_size(pos2(r.left(), g.bottom() + 4.0 * z), vec2(r.width(), 20.0 * z));
    let mut q = c[sel];
    for (k, l) in ["X", "Y"].into_iter().enumerate() {
        let f = Rect::from_min_size(pos2(low.left() + low.width() * 0.5 * k as f32, low.top()), vec2(low.width() * 0.5 - 2.0 * z, low.height()));
        if let (_, Some(Edit::Drag(x) | Edit::Set(x))) = number(ui, id.with(("xy", k)), f, z, &Num::new(l).range(-10.0, 10.0), q[k]) {
            q[k] = x;
        }
    }
    if q != c[sel] {
        c[sel] = q;
        c.sort_by(|a, b| a[0].total_cmp(&b[0]));
        sel = c.iter().position(|k| *k == q).unwrap_or(0);
        out = Some(Edit::Drag(Value::Null));
    }
    ui.data_mut(|d| {
        d.insert_temp(tab_id, tab);
        d.insert_temp(sel_id, sel);
    });
    match out {
        Some(Edit::Drag(_)) => Some(Edit::Drag(value(&all))),
        Some(Edit::Set(_)) => Some(Edit::Set(value(&all))),
        None => None,
    }
}
fn draw_curve(p: &egui::Painter, c: &[[f32; 2]], place: impl Fn([f32; 2]) -> Pos2, s: Stroke, g: Rect) {
    let (a, b) = (place(c[0]), place(c[c.len() - 1]));
    let h = handles(c);
    // beyond the end points it goes on straight
    if let (Some(first), Some(last)) = (h.first(), h.last()) {
        let out = |from: Pos2, to: Pos2, x: f32| from + (to - from) * if (to.x - from.x).abs() > 0.01 { (x - from.x) / (to.x - from.x) } else { 0.0 };
        p.line_segment([out(a, place(first[0]), g.left()), a], s);
        p.line_segment([b, out(b, place(last[1]), g.right())], s);
    }
    for (i, h) in h.iter().enumerate() {
        p.add(egui::epaint::CubicBezierShape::from_points_stroke([place(c[i]), place(h[0]), place(h[1]), place(c[i + 1])], false, Color32::TRANSPARENT, s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_sums() {
        for (s, v) in [("2*3.5", 7.0), (" 1,5 ", 1.5), ("-(1+2)^2", -9.0), ("pi/2", std::f64::consts::FRAC_PI_2), ("90°", 90.0), ("1e-3", 0.001), ("7-2-1", 4.0), ("--2", 2.0)] {
            assert!((arithmetic(s).unwrap() - v).abs() < 1e-9, "{s}");
        }
        for s in ["", "abc", "1/0", "2*", "(1", "1 2"] {
            assert_eq!(arithmetic(s), None, "{s}");
        }
    }
    #[test]
    fn ramps_pass_through_their_stops() {
        let e = [(0.0, [0.0, 0.0, 0.0, 1.0]), (0.4, [1.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])];
        for how in ["LINEAR", "EASE", "CONSTANT", "CARDINAL"] {
            for (p, c) in e {
                let g = ramp_at(&e, how, p);
                assert!((0..4).all(|i| (g[i] - c[i]).abs() < 1e-4), "{how} {p}: {g:?}");
            }
        }
        assert_eq!(ramp_at(&e, "CONSTANT", 0.39), e[0].1);
        assert!((ramp_at(&e, "LINEAR", 0.2)[0] - 0.5).abs() < 1e-5);
    }
}
