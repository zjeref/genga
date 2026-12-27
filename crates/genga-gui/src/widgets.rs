//! Building blocks for property editors: rows with a label on the left and a value on the right.
//! They read and write document properties by path (`genga_core::props`), so undo, keyframe colours
//! and the right-click menu work the same everywhere. Fields without a document are in [`crate::fields`].

use crate::{
    fields::{self, Number},
    icons::Icon,
    meta::{self, Spec, What},
    propedit::{Animated, lookup},
    *,
};
use egui::{Align2, Color32, CornerRadius, Event, Id, Key, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use genga_core::{Kind, ObjectData, props};

/// Which datablock a row belongs to.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub kind: Kind,
    pub name: &'a str,
}

// ---------------------------------------------------------------- property rows

/// A row for any property: number, vector, colour, checkbox, choice, reference or text, by its type
/// and what [`meta`] knows about it. An empty label is made from the path ("Roughness" for
/// `...inputs["Roughness"]`). Returns true when it changed.
pub fn prop(ui: &mut Ui, app: &mut App, t: Target, path: &str, label: &str) -> bool {
    let made;
    let label = if label.is_empty() || path.ends_with(label) && label.contains(['[', '_', '.']) {
        made = meta::label(path);
        &made
    } else {
        label
    };
    if let Some((kind, name, path)) = propedit::resolve(&app.session.doc, t, path) {
        return prop(ui, app, Target { kind, name: &name }, &path, label);
    }
    let Some(block) = app.block(t.kind, t.name) else { return false };
    let spec = meta::spec(t.kind, &block, path);
    prop_with(ui, app, t, path, label, &spec)
}
/// [`prop`] with your own range, unit or choices.
pub fn prop_with(ui: &mut Ui, app: &mut App, t: Target, path: &str, label: &str, spec: &Spec) -> bool {
    found(ui, label, path) && any(ui, app, t, path, label, spec, &mut None)
}
/// A row for the input of a node: with a coloured dot beside the label. Returns the dot, for a menu.
pub(crate) fn prop_socket(ui: &mut Ui, app: &mut App, t: Target, path: &str, label: &str, spec: &Spec, color: Color32) -> Response {
    let mut dot = Some((color, None));
    any(ui, app, t, path, label, spec, &mut dot);
    dot.and_then(|d| d.1).unwrap_or_else(|| ui.interact(Rect::NOTHING, Id::unique(("no-dot", path)).with(ui.scope_id()), Sense::hover()))
}
/// Label with a socket's dot between it and the value.
pub(crate) fn socket_dot(ui: &mut Ui, l: Rect, label: &str, color: Color32, linked: bool, salt: impl std::hash::Hash + std::fmt::Debug) -> Response {
    row_label(ui, l.with_max_x(l.right() - 11.0), label, "");
    let c = pos2(l.right() - 1.0, l.center().y);
    let resp = ui.interact(Rect::from_center_size(c, vec2(15.0, l.height())), Id::unique(("socket", salt)).with(ui.scope_id()), Sense::click());
    let n = format!("Link {label}");
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &n));
    ui.painter().circle_filled(c, if resp.hovered() { 5.0 } else { 4.0 }, color);
    if !linked {
        ui.painter().circle_filled(c, 2.0, theme::CARD);
    }
    resp.on_hover_text("Plug in a texture or another node")
}
type Dot = Option<(Color32, Option<Response>)>;
fn any(ui: &mut Ui, app: &mut App, t: Target, path: &str, label: &str, spec: &Spec, dot: &mut Dot) -> bool {
    let Some(block) = app.block(t.kind, t.name) else { return false };
    let v = match lookup(&block, path) {
        Some(v) => v.clone(),
        // bones and shape keys at rest are not stored
        None => match props::get_numbers(&app.session.doc, t.kind, t.name, path) {
            Ok(v) if v.len() == 1 => json!(v[0]),
            Ok(v) => json!(v),
            Err(_) if path.starts_with("pose.bones") && path.ends_with(".rotation_mode") => json!(genga_core::PoseBone::default().rotation_mode),
            Err(_) => return false,
        },
    };
    let can_key = app.session.doc.animation(t.kind, t.name).is_ok();
    let id = Id::unique(("prop", t.kind, t.name, path)).with(ui.scope_id());
    let mut row = Row { ui, app, t, path, label, spec, id, can_key, block, dot };
    match (&v, &spec.what) {
        (Value::Bool(b), _) => row.check(*b),
        (Value::String(s), What::Choice { options, row: side }) => row.choice(s, options, *side),
        (Value::Null | Value::String(_), What::Ref(kind, filter)) => row.reference(v.as_str(), *kind, *filter),
        (Value::String(_), What::Bone) => row.pick_name(v.as_str(), Icon::Bone, bones),
        (Value::Null, What::Bone) => row.pick_name(None, Icon::Bone, bones),
        (Value::String(_), What::Group) => row.pick_name(v.as_str(), Icon::VertexGroup, |r| r.app.session.doc.mesh_of(r.t.name).map(|m| m.vertex_groups.clone()).unwrap_or_default()),
        (Value::Null | Value::String(_), What::Font) => row.pick_name(v.as_str(), Icon::Font, |_| genga_fonts::families()),
        (Value::String(s), What::File(kind)) => row.file(s, kind),
        (Value::String(s), What::Long) => row.long_text(s),
        (Value::String(s), _) => row.text(s),
        (Value::Null, What::Color) => row.no_color(),
        (Value::Null, _) => row.text(""),
        (Value::Number(n), _) => row.numbers(&[n.as_f64().unwrap_or(0.0)], n.is_u64() || n.is_i64(), false),
        (Value::Array(a), What::Color) if a.len() == 3 || a.len() == 4 => row.color(a),
        (Value::Array(a), _) if a.is_empty() => false,
        (Value::Array(a), _) if a.iter().all(|x| x.is_number()) => {
            let n: Vec<f64> = a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            row.numbers(&n, a.iter().all(|x| x.is_u64() || x.is_i64()), true)
        }
        (Value::Array(a), _) if a.iter().all(|x| x.is_boolean()) => row.checks(a),
        _ => false,
    }
}

struct Row<'a, 'b> {
    ui: &'a mut Ui,
    app: &'a mut App,
    t: Target<'b>,
    path: &'b str,
    label: &'b str,
    spec: &'b Spec,
    id: Id,
    can_key: bool,
    block: std::rc::Rc<Value>,
    dot: &'a mut Dot,
}
impl Row<'_, '_> {
    fn set(&mut self, v: Value, together: bool) -> bool {
        let label = if together { "Change Values".into() } else { format!("Change {}", self.label) };
        self.app.set_prop(self.t, self.path, v, &label)
    }
    /// Label left, returns the rectangles for the value and for the key button.
    fn space(&mut self, label: &str) -> (Rect, Rect) {
        let (l, v, k) = columns(self.ui, self.can_key);
        match self.dot.take() {
            Some((c, None)) => *self.dot = Some((c, Some(socket_dot(self.ui, l, label, c, false, self.id)))),
            // the first row of a vector has it
            old => {
                let l = if old.is_some() { l.with_max_x(l.right() - 11.0) } else { l };
                *self.dot = old;
                row_label(self.ui, l, label, self.spec.help);
            }
        }
        (v, k)
    }
    /// The dot at the end of the row: click to set a key, again to remove it.
    fn key_button(&mut self, r: Rect, state: Animated, index: usize) {
        if !self.can_key || r.width() < 4.0 {
            return;
        }
        let resp = self.ui.interact(r, self.id.with(("key", index)), Sense::click());
        let axis = if index > 0 { format!(" {}", index + 1) } else { String::new() };
        let (label, on) = (format!("Animate {}{axis}", self.label), state != Animated::No);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &label));
        let c = resp.rect.center();
        let icon = Rect::from_center_size(c, vec2(11.0, 11.0));
        match state {
            Animated::Keyed => Icon::Key.paint(self.ui.painter(), icon, theme::KEYED),
            Animated::Yes => Icon::KeyOff.paint(self.ui.painter(), icon, theme::ANIMATED),
            Animated::Driven => Icon::Driver.paint(self.ui.painter(), icon, theme::mix(theme::DRIVEN, Color32::WHITE, 0.35)),
            Animated::No if resp.hovered() => Icon::KeyOff.paint(self.ui.painter(), icon, theme::TEXT),
            Animated::No => drop(self.ui.painter().circle_filled(c, 1.5, Color32::from_gray(0x6c))),
        }
        if resp.clicked() {
            match state {
                Animated::Keyed => self.app.remove_key(self.t, self.path, false),
                Animated::Driven => self.app.dialog = Some(dialogs::Dialog::driver(self.t, self.path, 0, &self.app.session.doc)),
                _ => self.app.insert_key(self.t, self.path),
            }
        }
        let tip = match state {
            Animated::Keyed => "Remove the key on this frame",
            Animated::Driven => "Edit the driver",
            _ => "Set a key on this frame",
        };
        resp.on_hover_text(format!("{tip}  (I)"));
    }
    fn state(&self, index: usize) -> Animated {
        if self.can_key { self.app.animated(self.t, self.path, index as u32) } else { Animated::No }
    }
    /// Keys while the mouse is over a field, tooltip and context menu.
    fn extras(&mut self, r: Response, index: Option<usize>, value: &Value) -> bool {
        let mut changed = false;
        if r.hovered() && !self.ui.ctx().text_edit_focused() {
            let ctrl = self.ui.input(|i| i.modifiers.command);
            let mut paste = None;
            let (copy, reset, key, unkey) = self.ui.input_mut(|i| {
                let mut copy = false;
                i.events.retain(|e| match e {
                    Event::Copy => {
                        copy = true;
                        false
                    }
                    Event::Paste(s) => {
                        paste = Some(s.clone());
                        false
                    }
                    _ => true,
                });
                let none = egui::Modifiers::NONE;
                (copy, i.consume_key(none, Key::Backspace) || i.consume_key(egui::Modifiers::COMMAND, Key::Backspace), self.can_key && i.consume_key(none, Key::I), self.can_key && i.consume_key(egui::Modifiers::ALT, Key::I))
            });
            if copy {
                self.copy(value, index);
            }
            if let Some(s) = paste {
                changed |= self.paste(&s, value, index);
            }
            if reset {
                changed |= self.reset(index.filter(|_| ctrl), value);
            }
            if key {
                self.app.insert_key(self.t, self.path);
            }
            if unkey {
                self.app.remove_key(self.t, self.path, false);
            }
        }
        let state = self.state(index.unwrap_or(0));
        // an id of its own: drop-downs and colours have a popup already, and one id for both opens neither
        egui::Popup::context_menu(&r).id(r.id.with("right-click")).show(|ui| {
            ui.set_min_width(210.0);
            let mut act = "";
            let mut item = |ui: &mut Ui, i, l, k, id| {
                if menu_item(ui, i, l, k).clicked() {
                    act = id;
                }
            };
            if self.can_key {
                match state {
                    Animated::Keyed => {
                        item(ui, Some(Icon::Key), "Replace Keyframe", "I", "key");
                        item(ui, None, "Delete Keyframe", "Alt+I", "unkey");
                        item(ui, None, "Clear Keyframes", "", "clear");
                    }
                    Animated::Driven => {
                        item(ui, Some(Icon::Driver), "Edit Driver…", "", "driver");
                        item(ui, None, "Delete Driver", "", "undrive");
                    }
                    _ => {
                        item(ui, Some(Icon::Key), "Insert Keyframe", "I", "key");
                        if state == Animated::Yes {
                            item(ui, None, "Clear Keyframes", "", "clear");
                        }
                        item(ui, Some(Icon::Driver), "Add Driver…", "", "driver");
                    }
                }
                menu_line(ui);
            }
            item(ui, Some(Icon::Undo), if index.is_some() { "Reset All to Default" } else { "Reset to Default Value" }, "Backspace", "reset");
            if index.is_some() {
                item(ui, None, "Reset Only This One", "Ctrl+Backspace", "reset-one");
            }
            item(ui, Some(Icon::Copy), "Copy Value", "Ctrl+C", "copy");
            if self.t.kind == Kind::Object && self.app.session.doc.selection.objects.len() > 1 {
                item(ui, None, "Copy to Selected", "", "selected");
            }
            menu_line(ui);
            item(ui, None, "Copy Property Path", "", "path");
            item(ui, None, "Copy as Operator Call", "", "call");
            match act {
                "key" => self.app.insert_key(self.t, self.path),
                "unkey" => self.app.remove_key(self.t, self.path, false),
                "clear" => self.app.remove_key(self.t, self.path, true),
                "undrive" => self.app.set_driver(self.t, self.path, index.unwrap_or(0) as u32, None),
                "driver" => self.app.dialog = Some(dialogs::Dialog::driver(self.t, self.path, index.unwrap_or(0) as u32, &self.app.session.doc)),
                "reset" => changed |= self.reset(None, value),
                "reset-one" => changed |= self.reset(index, value),
                "copy" => self.copy(value, index),
                "path" => ui.ctx().copy_text(self.path.into()),
                "call" => ui.ctx().copy_text(format!("prop.set {}", json!({ "kind": self.t.kind.plural(), "name": self.t.name, "path": self.path, "value": value }))),
                "selected" => {
                    let names: Vec<String> = self.app.session.doc.selection.objects.iter().filter(|n| **n != self.t.name).cloned().collect();
                    let (path, v) = (self.path, value.clone());
                    let n = self.app.edit("Copy to Selected", |d| names.iter().filter(|n| props::set(d, Kind::Object, n, path, v.clone()).is_ok()).count());
                    self.app.finish_edit();
                    self.app.say(app::MessageKind::Info, format!("{} copied to {n} objects", self.label));
                }
                _ => {}
            }
        });
        if !self.spec.help.is_empty() || !self.path.is_empty() {
            let (help, path) = (self.spec.help, self.path);
            r.on_hover_ui(|ui| {
                if !help.is_empty() {
                    ui.label(help);
                }
                ui.label(egui::RichText::new(path).color(theme::TEXT_DIM).size(11.0));
            });
        }
        changed
    }
    fn copy(&self, value: &Value, index: Option<usize>) {
        let v = index.and_then(|i| value.get(i)).unwrap_or(value);
        // people paste degrees
        let text = match (v, self.spec.unit) {
            (Value::Number(n), u) => format!("{}", (n.as_f64().unwrap_or(0.0) * u.scale() * 1e6).round() / 1e6),
            (Value::String(s), _) => s.clone(),
            (v, _) => v.to_string(),
        };
        self.ui.ctx().copy_text(text);
    }
    fn paste(&mut self, s: &str, value: &Value, index: Option<usize>) -> bool {
        let new = match (value, index) {
            (Value::Array(a), Some(i)) => match s.trim().parse::<Value>() {
                Ok(Value::Array(b)) if b.len() == a.len() => Value::Array(b),
                _ => {
                    let Some(x) = calc::eval(s, self.spec.unit) else { return false };
                    let mut a = a.clone();
                    a[i] = json!(x / self.spec.unit.scale());
                    Value::Array(a)
                }
            },
            (Value::Number(_), _) => match calc::eval(s, self.spec.unit) {
                Some(x) => json!(x / self.spec.unit.scale()),
                None => return false,
            },
            (Value::String(_), _) => json!(s.trim()),
            _ => match s.trim().parse::<Value>() {
                Ok(v) => v,
                Err(_) => json!(s.trim()),
            },
        };
        let r = self.set(new, false);
        self.app.finish_edit();
        r
    }
    /// Back to the default: the whole value, or one number of it.
    fn reset(&mut self, one: Option<usize>, now: &Value) -> bool {
        let Some(mut v) = propedit::default_value(self.t.kind, &self.block, self.path) else { return false };
        if let (Some(i), Some(now), Some(a)) = (one, now.as_array(), v.as_array_mut()) {
            (0..a.len().min(now.len())).filter(|k| *k != i).for_each(|k| a[k] = now[k].clone());
        }
        let r = self.set(v, false);
        self.app.finish_edit();
        r
    }

    fn numbers(&mut self, stored: &[f64], whole: bool, vector: bool) -> bool {
        let n = stored.len();
        // keys decide the value on this frame
        let now: Vec<f64> = (0..n).map(|i| if self.can_key { self.app.animated_value(self.t, self.path, i as u32).unwrap_or(stored[i]) } else { stored[i] }).collect();
        let value = if vector { json!(now) } else if whole { json!(now[0].round() as i64) } else { json!(now[0]) };
        let names: &[&str] = match (n, self.path.ends_with("quaternion"), self.path.ends_with("axis_angle")) {
            (4, true, _) => &["W", "X", "Y", "Z"],
            (4, _, true) => &["Angle", "X", "Y", "Z"],
            (2..=4, ..) => &["X", "Y", "Z", "W"],
            _ => &[],
        };
        let gap = std::mem::replace(&mut self.ui.spacing_mut().item_spacing.y, if n > 1 { 1.0 } else { 4.0 });
        let mut changed = false;
        let mut out = now.clone();
        let mut together = false;
        for i in 0..n {
            let part = names.get(i).copied().unwrap_or("");
            let shown = match (i, n) {
                (_, 1) => self.label.to_string(),
                (0, _) => format!("{} {part}", self.label),
                _ if part.is_empty() => format!("{}", i + 1),
                _ => part.to_string(),
            };
            if i + 1 == n {
                self.ui.spacing_mut().item_spacing.y = gap;
            }
            let (r, k) = self.space(&shown);
            let name = if n == 1 { self.label.to_string() } else { format!("{} {part}", self.label) };
            let state = self.state(i);
            let f = Number { whole, tint: state.color(), round: fields::stack(i == 0, i + 1 == n), ..Number::new(&name, self.spec) };
            let e = fields::number(self.ui, self.id.with(i), r, now[i], &f);
            if let Some(x) = e.value {
                (out[i], together) = (x, together || e.together);
                // Ctrl+Shift would be nicer, but Shift is taken: scale together with Ctrl+Alt
                changed = true;
            }
            changed |= self.extras(e.response, vector.then_some(i), &value) && false;
            self.key_button(k, state, i);
        }
        if changed {
            let v = if !vector { if whole { json!(out[0].round() as i64) } else { json!(out[0]) } } else if whole { json!(out.iter().map(|x| x.round() as i64).collect::<Vec<_>>()) } else { json!(out) };
            return self.set(v, together);
        }
        false
    }
    fn check(&mut self, on: bool) -> bool {
        let on = if self.can_key { self.app.animated_value(self.t, self.path, 0).map_or(on, |v| v >= 0.5) } else { on };
        let not = self.spec.what == What::Not;
        let (mut r, k) = self.space("");
        // long labels start further left before they are cut
        let need = self.ui.painter().layout_no_wrap(self.label.into(), theme::font(), theme::TEXT).size().x + 23.0;
        r.min.x = (r.right() - need).max(r.left() - r.width().max(0.0) * 0.65).min(r.left());
        let state = self.state(0);
        let resp = fields::check_at(self.ui, self.id, r, on != not, self.label, state.color());
        let changed = resp.clicked() && self.set(json!(!on), false);
        let c = self.extras(resp, None, &json!(on));
        self.key_button(k, state, 0);
        changed || c
    }
    /// Three switches side by side: the axes of a mirror.
    fn checks(&mut self, a: &[Value]) -> bool {
        let (r, _) = self.space(self.label);
        let mut out = None;
        let w = r.width() / a.len() as f32;
        for (i, v) in a.iter().enumerate() {
            let c = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w - 1.0, r.height()));
            let axis = ["X", "Y", "Z", "W"].get(i).copied().unwrap_or("?");
            let on = v.as_bool().unwrap_or(false);
            let resp = self.ui.interact(c, self.id.with(i), Sense::click());
            let name = format!("{} {axis}", self.label);
            resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &name));
            let bg = if on { theme::ACCENT } else { theme::WIDGET };
            self.ui.painter().rect_filled(c, fields::ends(i == 0, i + 1 == a.len()), if resp.hovered() { theme::mix(bg, Color32::WHITE, 0.1) } else { bg });
            self.ui.painter().text(c.center(), Align2::CENTER_CENTER, axis, theme::font(), theme::TEXT);
            if resp.clicked() {
                let mut a = a.to_vec();
                a[i] = json!(!on);
                out = Some(Value::Array(a));
            }
            self.extras(resp, None, &Value::Array(a.to_vec()));
        }
        out.is_some_and(|v| self.set(v, false))
    }
    fn choice(&mut self, s: &str, options: &[(String, String)], side: bool) -> bool {
        let (r, _) = self.space(self.label);
        let e = if side { fields::choice_row(self.ui, self.id, r, s, options, self.label) } else { fields::choice(self.ui, self.id, r, s, options, self.label, None) };
        let changed = e.value.is_some_and(|v| self.set(json!(v), false));
        self.extras(e.response, None, &json!(s)) || changed
    }
    fn reference(&mut self, s: Option<&str>, kind: Kind, filter: Option<&'static str>) -> bool {
        let (r, _) = self.space(self.label);
        let skip = (kind == Kind::Object && self.t.kind == Kind::Object).then_some(self.t.name);
        let picked = pick_block(self.ui, self.app, self.id, r, kind, filter, skip, s, self.label);
        picked.is_some_and(|v| self.set(json!(v), false))
    }
    fn pick_name(&mut self, s: Option<&str>, icon: Icon, list: impl FnOnce(&Self) -> Vec<String>) -> bool {
        let (r, _) = self.space(self.label);
        let was_null = lookup(&self.block, self.path).is_none_or(|v| v.is_null());
        let open = egui::Popup::is_id_open(self.ui.ctx(), self.id.with("popup"));
        let names = if open { list(self) } else { vec![] };
        let picked = pick(self.ui, self.id, r, icon, s.filter(|s| !s.is_empty()), self.label, &names, None);
        // names are "" when empty, optional references null
        picked.is_some_and(|v| self.set(if v.is_none() && !was_null && matches!(self.spec.what, What::Bone | What::Group) { json!("") } else { json!(v) }, false))
    }
    fn text(&mut self, s: &str) -> bool {
        let (r, _) = self.space(self.label);
        let e = fields::text(self.ui, self.id, r, s, self.label, "");
        let changed = e.value.is_some_and(|v| self.set(json!(v), false));
        self.extras(e.response, None, &json!(s)) || changed
    }
    fn long_text(&mut self, s: &str) -> bool {
        let (l, v, _) = columns(self.ui, false);
        row_label(self.ui, l, self.label, self.spec.help);
        let mut t = s.to_string();
        let rows = t.lines().count().clamp(2, 8);
        let area = Rect::from_min_size(v.min, vec2(v.width(), rows as f32 * 15.0 + 6.0));
        self.ui.advance_cursor_after_rect(area);
        self.ui.painter().rect_filled(area, theme::ROUND, theme::FIELD);
        let te = egui::TextEdit::multiline(&mut t).id(self.id).frame(egui::Frame::NONE.inner_margin(vec2(6.0, 3.0))).font(theme::font()).desired_rows(rows).desired_width(area.width());
        let resp = self.ui.put(area, te).accessible_name(self.label);
        let changed = resp.changed();
        changed && self.set(json!(t), false)
    }
    fn file(&mut self, s: &str, kind: &'static str) -> bool {
        let (r, _) = self.space(self.label);
        let (a, b) = r.split_left_right_at_x(r.right() - 22.0);
        let e = fields::text(self.ui, self.id, a, s, self.label, "");
        let mut changed = e.value.is_some_and(|v| self.set(json!(v), false));
        if fields::icon_at(self.ui, self.id.with("open"), b, Icon::Folder, "Choose…", false).clicked() {
            self.app.pick_file(kind, (self.t.kind, self.t.name.into(), self.path.into()));
        }
        changed |= self.extras(e.response, None, &json!(s));
        changed
    }
    fn color(&mut self, a: &[Value]) -> bool {
        let mut c = [1.0f32; 4];
        for (i, x) in a.iter().enumerate() {
            c[i] = self.app.animated_value(self.t, self.path, i as u32).unwrap_or(x.as_f64().unwrap_or(0.0)) as f32;
        }
        let (r, k) = self.space(self.label);
        let state = self.state(0);
        let doc = &self.app.session.doc;
        let e = fields::color(self.ui, self.id, r, c, a.len() == 4, self.label, state.color(), &|| palette(doc));
        let changed = e.value.is_some_and(|v| self.set(json!(v[..a.len()]), false));
        let c = self.extras(e.response, None, &Value::Array(a.to_vec()));
        self.key_button(k, state, 0);
        changed || c
    }
    /// An optional colour that is not set.
    fn no_color(&mut self) -> bool {
        let (r, _) = self.space(self.label);
        let resp = fields::button_at(self.ui, self.id, r, None, "Automatic", false, theme::ROUND.into()).on_hover_text("Click to choose a colour");
        resp.clicked() && self.set(json!([0.8, 0.8, 0.8, 1.0]), false)
    }
}
fn bones(r: &Row) -> Vec<String> {
    // of the armature this row points at: the target next to it, the parent, or the object itself
    let d = &r.app.session.doc;
    if let (Kind::Armature, Some(a)) = (r.t.kind, d.armatures.get(r.t.name)) {
        return a.bones.keys().cloned().collect();
    }
    let near = r.path.rsplit_once('.').map(|(a, last)| format!("{a}.{}", if last.starts_with("pole") { "pole_target" } else { "target" }));
    let arm = near.and_then(|p| lookup(&r.block, &p).and_then(|v| v.as_str()).map(String::from)).or_else(|| r.block["parent"].as_str().map(String::from)).unwrap_or(r.t.name.into());
    match d.objects.get(&arm).map(|o| &o.data) {
        Some(ObjectData::Armature(a)) => d.armatures.get(a).map(|a| a.bones.keys().cloned().collect()).unwrap_or_default(),
        _ => vec![],
    }
}
/// The colours used in the document, for the picker.
pub fn palette(d: &genga_core::Doc) -> Vec<[f32; 3]> {
    let mut out: Vec<[f32; 3]> = vec![];
    for m in d.materials.values().take(60) {
        let c = m.preview_color();
        let c = [c[0], c[1], c[2]];
        if !out.iter().any(|o| o.iter().zip(c).all(|(a, b)| (a - b).abs() < 0.004)) {
            out.push(c);
        }
    }
    out
}

/// A checkbox for a property without a row of its own, for section headers and tight places.
pub fn prop_check(ui: &mut Ui, app: &mut App, t: Target, path: &str, label: &str, r: Rect) -> bool {
    let on = app.block(t.kind, t.name).and_then(|b| lookup(&b, path).and_then(|v| v.as_bool())).unwrap_or(false);
    let id = Id::unique(("check", t.kind, t.name, path)).with(ui.scope_id());
    fields::check_at(ui, id, r, on, label, None).clicked() && app.set_prop(t, path, json!(!on), &format!("Change {label}"))
}

// ---------------------------------------------------------------- rows

/// The three parts of a row: label, value, key button (empty when `key` is false).
pub fn columns(ui: &mut Ui, key: bool) -> (Rect, Rect, Rect) {
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), theme::ROW));
    let k = if key { 15.0 } else { 0.0 };
    let split = r.left() + ((r.width() - k) * 0.42).min(190.0);
    (r.with_max_x(split - 5.0), Rect::from_min_max(pos2(split, r.top()), pos2(r.right() - k, r.bottom())), r.with_min_x(r.right() - k))
}
/// The label at the left of a row, right-aligned.
pub fn row_label(ui: &Ui, r: Rect, label: &str, _help: &str) {
    if label.is_empty() || !ui.is_rect_visible(r) {
        return;
    }
    let c = if ui.is_enabled() { Color32::from_gray(0xd2) } else { theme::TEXT_DIM };
    let mut g = fields::cut(ui.painter(), label, theme::font(), c, r.width());
    if g.elided {
        // a little smaller is easier to read than half a word
        let mut f = theme::font();
        f.size *= 0.88;
        g = fields::cut(ui.painter(), label, f, c, r.width());
    }
    if cfg!(debug_assertions) && g.elided {
        // the window test lists labels that do not fit
        ui.data_mut(|d| d.get_temp_mut_or_default::<std::collections::BTreeSet<String>>(Id::unique("genga-cut-labels")).insert(label.into()));
    }
    ui.painter().galley(pos2(r.right() - g.size().x, r.center().y - g.size().y / 2.0), g, c);
}
/// A row with anything at the right side: gets the rectangle of the value column.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui, Rect) -> R) -> R {
    let (l, v, _) = columns(ui, false);
    row_label(ui, l, label, "");
    add(ui, v)
}
/// A line of plain information.
pub fn info_row(ui: &mut Ui, label: &str, text: &str) {
    if !found(ui, label, "") {
        return;
    }
    row(ui, label, |ui, r| {
        let g = fields::cut(ui.painter(), text, theme::font(), theme::TEXT_DIM, r.width());
        ui.painter().galley(pos2(r.left() + 2.0, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
    });
}
/// Dim text over the whole width, wrapped.
pub fn note(ui: &mut Ui, text: &str) {
    if search_text(ui.ctx()).is_empty() {
        ui.add(egui::Label::new(egui::RichText::new(text).color(theme::TEXT_DIM)).wrap());
    }
}
/// A button over the whole width.
pub fn wide_button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    let (id, r) = ui.allocate_space(vec2(ui.available_width(), theme::ROW + 2.0));
    fields::button_at(ui, id, r, icon, label, false, theme::ROUND.into())
}
/// A button as wide as its text.
pub fn button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    toggle(ui, icon, label, false)
}
pub fn toggle(ui: &mut Ui, icon: Option<Icon>, label: &str, on: bool) -> Response {
    let w = ui.painter().layout_no_wrap(label.into(), theme::font(), theme::TEXT).size().x;
    let (id, r) = ui.allocate_space(vec2(w + 20.0 + icon.map_or(0.0, |_| 18.0), theme::ROW));
    fields::button_at(ui, id, r, icon, label, on, theme::ROUND.into())
}
/// What screen readers and tests call a drop-down that shows only its value.
pub fn named(r: &Response, name: &str) {
    r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, r.enabled(), name));
}
/// A button that is only an icon.
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    icon_toggle(ui, icon, tip, false)
}
/// An icon that is on or off.
pub fn icon_toggle(ui: &mut Ui, icon: Icon, tip: &str, on: bool) -> Response {
    let (id, r) = ui.allocate_space(vec2(22.0, theme::ROW));
    fields::icon_at(ui, id, r, icon, tip, on)
}
/// Icons joined to one group, of which one is on. Returns the one that was clicked.
pub fn icon_group<T: PartialEq + Copy>(ui: &mut Ui, now: T, options: &[(T, Icon, &str)]) -> Option<T> {
    let (id, r) = ui.allocate_space(vec2(24.0 * options.len() as f32, theme::ROW));
    let mut out = None;
    for (i, (v, icon, tip)) in options.iter().enumerate() {
        let c = Rect::from_min_size(pos2(r.left() + 24.0 * i as f32, r.top()), vec2(23.0, r.height()));
        let resp = ui.interact(c, id.with(i), Sense::click());
        let on = *v == now;
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, tip));
        let bg = if on { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET };
        ui.painter().rect_filled(c, fields::ends(i == 0, i + 1 == options.len()), bg);
        icon.paint(ui.painter(), Rect::from_center_size(c.center(), vec2(15.0, 15.0)), theme::TEXT);
        if resp.on_hover_text(*tip).clicked() {
            out = Some(*v);
        }
    }
    out
}

pub(crate) fn header_id() -> Id {
    Id::unique("genga-header-width")
}
/// How wide the visible part of the header is.
pub fn header_width(ui: &Ui) -> f32 {
    ui.data(|d| d.get_temp(header_id())).unwrap_or(ui.max_rect().width())
}
/// Things at the right end of an area's header, drawn from left to right.
pub fn right<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with("right");
    let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let view = header_width(ui);
    let used = ui.min_rect().width();
    ui.add_space((view - used - width - ui.spacing().item_spacing.x).max(4.0));
    let r = ui.scope(add);
    let w = r.response.rect.width();
    if (w - width).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, w));
        ui.ctx().request_repaint();
    }
    r.inner
}

// ---------------------------------------------------------------- sections and search

fn search_id() -> Id {
    Id::unique("genga-prop-search")
}
/// What is typed into the search box of the property editor being drawn; empty = show everything.
pub fn search_text(ctx: &egui::Context) -> String {
    ctx.data(|d| d.get_temp(search_id())).unwrap_or_default()
}
/// Filter the rows drawn by `f`: only labels that contain `text`.
pub fn with_search<R>(ui: &mut Ui, text: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.data_mut(|d| d.insert_temp(search_id(), text.to_lowercase()));
    let r = f(ui);
    ui.data_mut(|d| d.remove::<String>(search_id()));
    r
}
/// Should this row be drawn? Prints the title of its section before the first hit.
pub fn found(ui: &mut Ui, label: &str, path: &str) -> bool {
    let s = search_text(ui.ctx());
    if s.is_empty() {
        return true;
    }
    let title: Option<(String, bool)> = ui.data(|d| d.get_temp(search_id().with("title")));
    let hit = s.split_whitespace().all(|w| label.to_lowercase().contains(w) || path.to_lowercase().contains(w) || title.as_ref().is_some_and(|t| t.0.to_lowercase().contains(w)));
    if hit {
        if let Some((t, false)) = title {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(&t).font(theme::bold(theme::TEXT_SIZE)));
            ui.data_mut(|d| d.insert_temp(search_id().with("title"), (t, true)));
        }
    }
    hit
}

/// Which sections the user opened or folded, by title: the same everywhere, kept in the preferences.
#[derive(Clone, Default)]
struct Folds(genga_core::IndexMap<String, bool>);
fn folds_id() -> Id {
    Id::unique("genga-folds")
}
pub(crate) fn set_folds(ctx: &egui::Context, f: &genga_core::IndexMap<String, bool>) {
    ctx.data_mut(|d| d.insert_temp(folds_id(), Folds(f.clone())));
}
pub(crate) fn folds(ctx: &egui::Context) -> genga_core::IndexMap<String, bool> {
    ctx.data(|d| d.get_temp::<Folds>(folds_id())).unwrap_or_default().0
}

/// A foldable section with a title bar.
pub fn section(ui: &mut Ui, title: &str, open: bool, add: impl FnOnce(&mut Ui)) {
    section_with(ui, title, title, None, open, |_, _| {}, add);
}
/// A section with an icon and things in its title bar (`header` gets the space right of the title).
/// `salt` keeps the fold state apart when titles repeat. Returns the response of the title bar.
pub fn section_with(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, title: &str, icon: Option<Icon>, open: bool, header: impl FnOnce(&mut Ui, Rect), add: impl FnOnce(&mut Ui)) -> Response {
    let id = Id::unique(("section", &salt)).with(ui.scope_id());
    if !search_text(ui.ctx()).is_empty() {
        let old: Option<(String, bool)> = ui.data(|d| d.get_temp(search_id().with("title")));
        ui.data_mut(|d| d.insert_temp(search_id().with("title"), (title.to_string(), false)));
        add(ui);
        ui.data_mut(|d| match old {
            Some(o) => drop(d.insert_temp(search_id().with("title"), o)),
            None => d.remove::<(String, bool)>(search_id().with("title")),
        });
        return ui.interact(Rect::NOTHING, id, Sense::hover());
    }
    let key = format!("{salt:?}");
    let mut on = ui.data_mut(|d| d.get_temp_mut_or_default::<Folds>(folds_id()).0.get(&key).copied()).unwrap_or(open);
    let nested = ui.stack().iter().any(|s| s.info.tags.contains("genga-section"));
    let bg = ui.painter().add(egui::Shape::Noop);
    let left = ui.available_rect_before_wrap().left();
    let width = ui.available_width();
    let (_, head) = ui.allocate_space(vec2(width, 24.0));
    let resp = ui.interact(head, id.with("head"), Sense::click());
    let t = title.to_string();
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, on, &t));
    if resp.clicked() {
        on = !on;
        ui.data_mut(|d| d.get_temp_mut_or_default::<Folds>(folds_id()).0.insert(key, on));
    }
    let hover = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
    let pad = if nested { 2.0 } else { 6.0 };
    (if on { Icon::Down } else { Icon::Right }).paint(ui.painter(), Rect::from_center_size(pos2(head.left() + pad + 6.0, head.center().y), vec2(11.0, 11.0)), theme::TEXT_DIM);
    let mut x = head.left() + pad + 16.0;
    if let Some(i) = icon {
        i.paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, head.center().y), vec2(14.0, 14.0)), hover);
        x += 19.0;
    }
    let g = ui.painter().layout_no_wrap(title.into(), if nested { theme::font() } else { theme::bold(theme::TEXT_SIZE) }, hover);
    ui.painter().galley(pos2(x, head.center().y - g.size().y / 2.0), g.clone(), hover);
    header(ui, Rect::from_min_max(pos2(x + g.size().x + 6.0, head.top()), pos2(head.right() - pad, head.bottom())));
    let mut bottom = head.bottom();
    if on {
        let info = egui::UiStackInfo::default().with_tag("genga-section");
        let indent = if nested { 4.0 } else { 8.0 };
        let area = Rect::from_min_max(pos2(left + indent, head.bottom() + 2.0), pos2(left + width - if nested { 0.0 } else { 6.0 }, f32::INFINITY));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(area).ui_stack_info(info));
        add(&mut child);
        bottom = child.min_rect().bottom() + if nested { 2.0 } else { 7.0 };
        ui.advance_cursor_after_rect(Rect::from_min_max(pos2(left, head.bottom()), pos2(left + width, bottom)));
    }
    if !nested {
        let r = Rect::from_min_max(head.min, pos2(head.right(), bottom));
        ui.painter().set(bg, egui::epaint::RectShape::filled(r, CornerRadius::same(theme::ROUND + 1), theme::CARD));
    }
    resp
}

// ---------------------------------------------------------------- picking datablocks

/// A field that shows a datablock and lets the user pick another. `Some(None)` = cleared.
#[expect(clippy::too_many_arguments)]
pub fn pick_block(ui: &mut Ui, app: &App, id: Id, r: Rect, kind: Kind, filter: Option<&str>, skip: Option<&str>, value: Option<&str>, name: &str) -> Option<Option<String>> {
    let d = &app.session.doc;
    let names: Vec<String> = if egui::Popup::is_id_open(ui.ctx(), id.with("popup")) {
        let ok = |n: &str| Some(n) != skip && (kind != Kind::Object || filter.is_none_or(|f| f.split(',').any(|f| d.objects[n].data.type_name() == f)));
        d.names(kind).into_iter().filter(|n| ok(n)).map(String::from).collect()
    } else {
        vec![]
    };
    let icon = |n: &str| if kind == Kind::Object { d.objects.get(n).map_or(Icon::Object, |o| Icon::of_object(d, o)) } else { Icon::of_kind(kind) };
    let missing = value.is_some_and(|v| !d.contains(kind, v));
    let out = pick(ui, id, r, value.map_or(Icon::of_kind(kind), icon), value, name, &names, Some(&icon));
    if missing {
        ui.painter().rect_stroke(r, theme::ROUND, egui::Stroke::new(1.0, theme::ERROR), egui::StrokeKind::Inside);
    }
    // dropped from the outliner
    if let Some(p) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|p| p.kind == kind && ui.rect_contains_pointer(r)) {
        ui.painter().rect_stroke(r, theme::ROUND, egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            return p.names.first().cloned().map(Some);
        }
    }
    out
}
/// Datablocks dragged out of the outliner or an asset list.
#[derive(Clone, Debug)]
pub struct Dragged {
    pub kind: Kind,
    pub names: Vec<String>,
}
/// A searchable list of names behind a drop-down field.
#[expect(clippy::too_many_arguments)]
pub fn pick(ui: &mut Ui, id: Id, r: Rect, icon: Icon, value: Option<&str>, name: &str, names: &[String], icon_of: Option<&dyn Fn(&str) -> Icon>) -> Option<Option<String>> {
    let mut out = None;
    let field = if value.is_some() { r.with_max_x(r.right() - 20.0) } else { r };
    let resp = ui.interact(field, id, Sense::click());
    let (n, v, e) = (name.to_string(), value.unwrap_or("").to_string(), ui.is_enabled());
    resp.widget_info(|| WidgetInfo { current_text_value: Some(v.clone()), ..WidgetInfo::labeled(Role::ComboBox, e, &n) });
    fields::drop_box(ui, field, &resp, Some(icon), value.unwrap_or("—"), None);
    if value.is_some() && fields::icon_at(ui, id.with("clear"), Rect::from_min_max(pos2(field.right() + 1.0, r.top()), r.max), Icon::Close, &format!("Clear {name}"), false).clicked() {
        out = Some(None);
    }
    let query_id = id.with("query");
    if resp.clicked() {
        ui.data_mut(|d| d.insert_temp(query_id, (String::new(), true)));
    }
    egui::Popup::menu(&resp).id(id.with("popup")).width(r.width().max(180.0)).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let (mut q, fresh): (String, bool) = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
        let (_, s) = ui.allocate_space(vec2(ui.available_width(), theme::ROW + 2.0));
        let sr = fields::search(ui, query_id.with("edit"), s, &mut q, "Search");
        if fresh {
            sr.request_focus();
        }
        let l = q.to_lowercase();
        let hits: Vec<&String> = names.iter().filter(|n| l.is_empty() || n.to_lowercase().contains(&l)).collect();
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if enter {
            if let Some(h) = hits.first() {
                out = Some(Some((*h).clone()));
                ui.close();
            }
        }
        ui.data_mut(|d| d.insert_temp(query_id, (q, false)));
        if hits.is_empty() {
            ui.label(egui::RichText::new(if names.is_empty() { "Nothing to pick here" } else { "No match" }).color(theme::TEXT_DIM));
        }
        egui::ScrollArea::vertical().max_height(340.0).min_scrolled_height(340.0).show_rows(ui, 22.0, hits.len(), |ui, rows| {
            for h in &hits[rows] {
                if menu_item(ui, Some(icon_of.map_or(icon, |f| f(h))), h, "").clicked() {
                    out = Some(Some((*h).clone()));
                    ui.close();
                }
            }
        });
    });
    out
}

// ---------------------------------------------------------------- menus

/// One entry of a menu: icon, text, shortcut. Works in any popup menu.
pub fn menu_item(ui: &mut Ui, icon: Option<Icon>, label: &str, shortcut: &str) -> Response {
    let p = ui.painter();
    let c = if ui.is_enabled() { theme::TEXT } else { theme::TEXT_DIM };
    let g = p.layout_no_wrap(label.into(), theme::font(), c);
    let k = p.layout_no_wrap(shortcut.into(), theme::font(), theme::TEXT_DIM);
    let w = 26.0 + g.size().x + if shortcut.is_empty() { 10.0 } else { k.size().x + 34.0 };
    let w = w.max(if ui.is_sizing_pass() { 0.0 } else { ui.available_width() });
    ui.spacing_mut().item_spacing.y = 0.0;
    let (id, r) = ui.allocate_space(vec2(w, 22.0));
    let resp = ui.interact(r, id, Sense::click());
    let (l, e) = (label.to_string(), ui.is_enabled());
    resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, e, &l));
    paint_item(ui, r, &resp, false, icon, g, c);
    if !shortcut.is_empty() {
        let hot = resp.hovered() || resp.has_focus();
        ui.painter().galley_with_override_text_color(pos2(r.right() - 8.0 - k.size().x, r.center().y - k.size().y / 2.0), k, if hot { theme::TEXT } else { theme::TEXT_DIM });
    }
    resp
}
fn paint_item(ui: &Ui, r: Rect, resp: &Response, open: bool, icon: Option<Icon>, g: std::sync::Arc<egui::Galley>, c: Color32) {
    if resp.hovered() || resp.has_focus() || open {
        ui.painter().rect_filled(r, theme::ROUND, if ui.is_enabled() { theme::MENU_HOVER } else { Color32::from_white_alpha(10) });
    }
    if let Some(i) = icon {
        i.paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(14.0, 14.0)), c);
    }
    ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, c);
}
/// An entry that opens another menu.
pub fn submenu<R>(ui: &mut Ui, icon: Option<Icon>, label: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let g = ui.painter().layout_no_wrap(label.into(), theme::font(), theme::TEXT);
    let w = (26.0 + g.size().x + 30.0).max(if ui.is_sizing_pass() { 0.0 } else { ui.available_width() });
    ui.spacing_mut().item_spacing.y = 0.0;
    let (id, r) = ui.allocate_space(vec2(w, 22.0));
    let resp = ui.interact(r, id, Sense::click());
    let l = label.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, &l));
    let open = egui::containers::menu::SubMenu::id_from_widget_id(resp.id);
    let open = egui::Popup::is_id_open(ui.ctx(), open);
    paint_item(ui, r, &resp, open, icon, g, theme::TEXT);
    Icon::Right.paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 10.0, r.center().y), vec2(11.0, 11.0)), theme::TEXT_DIM);
    egui::containers::menu::SubMenu::new().show(ui, &resp, add).map(|r| r.inner)
}
pub fn menu_line(ui: &mut Ui) {
    let (_, r) = ui.allocate_space(vec2(if ui.is_sizing_pass() { 10.0 } else { ui.available_width() }, 9.0));
    ui.painter().hline(r.x_range().shrink(4.0), r.center().y, egui::Stroke::new(1.0, Color32::from_gray(0x36)));
}
/// A dim title inside a menu.
pub fn menu_title(ui: &mut Ui, text: &str) {
    let (_, r) = ui.allocate_space(vec2(ui.painter().layout_no_wrap(text.into(), theme::font(), theme::TEXT).size().x + 20.0, 20.0));
    ui.painter().text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, text, theme::font(), theme::TEXT_DIM);
}
/// Commands of the [`keymap`] as menu entries with icon and shortcut. `"-"` draws a line.
pub fn commands(ui: &mut Ui, app: &mut App, ids: &[&str]) {
    for id in ids {
        if *id == "-" {
            menu_line(ui);
            continue;
        }
        let Some(c) = app.keymap.get(id).copied() else { continue };
        let keys = app.keymap.shortcut(id);
        if menu_item(ui, c.icon, c.label, &keys).clicked() {
            app.command(id);
        }
    }
}
/// A menu in a header bar: the word, and the list below it.
pub fn menu<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let g = ui.painter().layout_no_wrap(label.into(), theme::font(), theme::TEXT);
    let (id, r) = ui.allocate_space(vec2(g.size().x + 14.0, theme::ROW + 2.0));
    let resp = ui.interact(r, id, Sense::click());
    let l = label.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &l));
    menu_at(ui, &resp, r, g, add)
}
fn menu_at<R>(ui: &mut Ui, resp: &Response, r: Rect, g: std::sync::Arc<egui::Galley>, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let id = egui::Popup::default_response_id(resp);
    let open = egui::Popup::is_id_open(ui.ctx(), id);
    // with one menu open, moving to the next word opens that one
    if !open && resp.hovered() {
        let bar = Id::unique("genga-menu-bar").with(ui.scope_id());
        if ui.data(|d| d.get_temp::<Id>(bar)).is_some_and(|o| egui::Popup::is_id_open(ui.ctx(), o)) {
            egui::Popup::open_id(ui.ctx(), id);
        }
    }
    if open {
        ui.data_mut(|d| d.insert_temp(Id::unique("genga-menu-bar").with(ui.scope_id()), id));
    }
    if open || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, theme::ROUND, if open { theme::ACCENT } else { Color32::from_white_alpha(20) });
    }
    ui.painter().galley(r.center() - g.size() / 2.0, g, theme::TEXT);
    egui::Popup::menu(resp).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    }).map(|r| r.inner)
}
/// A small arrow button with a popover: settings that belong to the button left of it.
pub fn popover<R>(ui: &mut Ui, icon: Icon, tip: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let resp = icon_button(ui, icon, tip);
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(width);
        add(ui)
    }).map(|r| r.inner)
}
