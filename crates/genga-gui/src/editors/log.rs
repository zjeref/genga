//! What happened: messages, every operator that ran with its parameters, and what agents do.

use crate::{app::MessageKind, fields, icons::Icon, widgets::{icon_button, icon_group, menu_item, menu_line, note, right}, *};
use egui::{Color32, Id, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use std::{collections::BTreeSet, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Operators,
    Messages,
    Problems,
}
pub struct Log {
    agent: bool,
    show: Show,
    query: String,
    focus_search: bool,
    /// numbers of operators in `App::log`
    picked: BTreeSet<u64>,
    anchor: Option<u64>,
    /// agent calls whose whole text is shown
    open: BTreeSet<u64>,
    connect: bool,
    /// a picture shown big: call, number
    big: Option<(u64, usize)>,
}
impl Default for Log {
    fn default() -> Self {
        Log { agent: false, show: Show::All, query: String::new(), focus_search: false, picked: BTreeSet::new(), anchor: None, open: BTreeSet::new(), connect: false, big: None }
    }
}

/// JSON as a Python literal.
fn python(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Array(a) => format!("[{}]", a.iter().map(python).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", json!(k), python(v))).collect::<Vec<_>>().join(", ")),
        v => v.to_string(),
    }
}
/// `genga.ops.object.add(type="cube")`
pub fn as_python(op: &str, p: &Value) -> String {
    if op == "python" {
        return p["code"].as_str().unwrap_or("").trim_end().to_string();
    }
    let args: Vec<String> = p.as_object().map(|o| o.iter().map(|(k, v)| format!("{k}={}", python(v))).collect()).unwrap_or_default();
    format!("genga.ops.{op}({})", args.join(", "))
}
/// `{"op": "object.add", "type": "cube"}`, a step of genga_run.
pub fn as_json(op: &str, p: &Value) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("op".into(), json!(op));
    if let Some(o) = p.as_object() {
        out.extend(o.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    Value::Object(out)
}
/// "just now", "3 min"
fn ago(t: Instant) -> String {
    match t.elapsed().as_secs() {
        0..5 => "now".into(),
        s @ 5..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

enum Line {
    /// index in `App::log`
    Op(usize),
    Message(usize),
}

impl Log {
    fn copy(&self, ui: &Ui, app: &mut App, py: bool) {
        let n = app.log.iter().filter(|e| self.picked.is_empty() && e.error.is_none() || self.picked.contains(&e.id)).count();
        if n == 0 {
            return app.say(MessageKind::Info, "No operators to copy yet");
        }
        let list: Vec<&app::Entry> = app.log.iter().filter(|e| self.picked.is_empty() && e.error.is_none() || self.picked.contains(&e.id)).collect();
        let t = if py {
            let native = list.iter().any(|e| e.op != "python");
            format!("{}{}\n", if native { "import genga\n\n" } else { "" }, list.iter().map(|e| as_python(&e.op, &e.params)).collect::<Vec<_>>().join("\n"))
        } else {
            format!("[\n{}\n]", list.iter().map(|e| format!("  {}", as_json(&e.op, &e.params))).collect::<Vec<_>>().join(",\n"))
        };
        ui.ctx().copy_text(t);
        app.say(MessageKind::Info, format!("{n} operator{} copied as {}", if n == 1 { "" } else { "s" }, if py { "Python" } else { "JSON" }));
    }
    fn lines(&self, app: &App) -> Vec<Line> {
        let q = self.query.trim().to_lowercase();
        let mut out: Vec<(Instant, Line)> = vec![];
        if self.show != Show::Messages {
            out.extend(app.log.iter().enumerate().filter(|(_, e)| (self.show != Show::Problems || e.error.is_some()) && (q.is_empty() || e.op.contains(&q) || e.who.to_lowercase().contains(&q) || e.params.to_string().to_lowercase().contains(&q))).map(|(i, e)| (e.at, Line::Op(i))));
        }
        if self.show != Show::Operators {
            out.extend(app.messages.iter().enumerate().filter(|(_, m)| (self.show != Show::Problems || m.kind != MessageKind::Info) && (q.is_empty() || m.text.to_lowercase().contains(&q))).map(|(i, m)| (m.at, Line::Message(i))));
        }
        out.sort_by_key(|l| l.0);
        out.into_iter().map(|l| l.1).collect()
    }
    fn history(&mut self, ui: &mut Ui, app: &mut App) {
        let lines = self.lines(app);
        let r = ui.max_rect();
        ui.painter().rect_filled(r, 0.0, theme::WELL);
        if lines.is_empty() {
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, if self.query.is_empty() { "Everything you and agents do appears here" } else { "Nothing found" }, theme::font(), theme::TEXT_DIM);
            return;
        }
        // details of one picked operator at the bottom
        let one = if self.picked.len() == 1 { app.log.iter().find(|e| self.picked.contains(&e.id)).map(|e| (e.op.clone(), e.params.clone(), e.error.clone())) } else { None };
        let detail = one.filter(|_| r.height() > 170.0);
        let list = if detail.is_some() { r.with_max_y(r.bottom() - (r.height() * 0.38).min(190.0)) } else { r };
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("log-lines").max_rect(list));
        u.set_clip_rect(list.intersect(ui.clip_rect()));
        u.spacing_mut().item_spacing.y = 0.0;
        let mut again = None;
        let mut copy = None;
        egui::ScrollArea::vertical().id_salt("log").auto_shrink(false).stick_to_bottom(true).show_rows(&mut u, 21.0, lines.len(), |ui, range| {
            for i in range {
                let (_, r) = ui.allocate_space(vec2(ui.available_width(), 21.0));
                let p = ui.painter().clone();
                if i % 2 == 1 {
                    p.rect_filled(r, 0.0, Color32::from_white_alpha(5));
                }
                let id = Id::unique(("log-line", app.area, i));
                let resp = ui.interact(r, id, Sense::click());
                let mid = r.center().y;
                let when = |t: Instant| {
                    let g = p.layout_no_wrap(ago(t), egui::FontId::proportional(11.0), Color32::from_gray(0x70));
                    p.galley(pos2(r.right() - 6.0 - g.size().x, mid - g.size().y / 2.0), g, Color32::WHITE);
                };
                match &lines[i] {
                    Line::Message(m) => {
                        let m = &app.messages[*m];
                        let (icon, c) = match m.kind {
                            MessageKind::Info => (Icon::Info, theme::TEXT_DIM),
                            MessageKind::Warning => (Icon::Warning, theme::WARNING),
                            MessageKind::Error => (Icon::Error, theme::ERROR),
                        };
                        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &m.text));
                        icon.paint(&p, Rect::from_center_size(pos2(r.left() + 13.0, mid), vec2(13.0, 13.0)), c);
                        let c = if m.kind == MessageKind::Info { Color32::from_gray(0xb8) } else { theme::TEXT };
                        let g = fields::cut(&p, &m.text.replace('\n', " "), theme::font(), c, r.width() - 80.0);
                        p.galley(pos2(r.left() + 26.0, mid - g.size().y / 2.0), g, c);
                        when(m.at);
                        let t = m.text.clone();
                        resp.on_hover_text(&t).context_menu(|ui| {
                            if menu_item(ui, Some(Icon::Copy), "Copy Text", "").clicked() {
                                ui.ctx().copy_text(t.clone());
                            }
                        });
                    }
                    Line::Op(k) => {
                        let e = &app.log[*k];
                        let on = self.picked.contains(&e.id);
                        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &e.op));
                        if on || resp.hovered() {
                            p.rect_filled(r, 0.0, if on { theme::SELECT_ROW } else { Color32::from_white_alpha(10) });
                        }
                        let mine = e.who == "You";
                        let c = if e.error.is_some() { theme::ERROR } else if mine { theme::ACCENT } else { Color32::from_rgb(0xd9, 0x7e, 0xb8) };
                        if mine { Icon::Record } else { Icon::Agent }.paint(&p, Rect::from_center_size(pos2(r.left() + 13.0, mid), vec2(13.0, 13.0)), c);
                        let g = p.layout_no_wrap(e.op.clone(), theme::mono(), theme::TEXT);
                        let x = r.left() + 26.0 + g.size().x + 10.0;
                        p.galley(pos2(r.left() + 26.0, mid - g.size().y / 2.0), g, theme::TEXT);
                        let t = match &e.error {
                            Some(e) => e.replace('\n', " "),
                            None if e.op == "python" => e.params["code"].as_str().unwrap_or("").replace('\n', "; "),
                            None => e.params.as_object().map(|o| o.iter().map(|(k, v)| format!("{k} {}", v.as_str().map_or_else(|| v.to_string(), String::from))).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
                        };
                        let c = if e.error.is_some() { Color32::from_rgb(0xff, 0x9a, 0x90) } else { theme::TEXT_DIM };
                        let g = fields::cut(&p, &t.chars().take(400).collect::<String>(), theme::font(), c, r.right() - x - 60.0);
                        p.galley(pos2(x, mid - g.size().y / 2.0), g, c);
                        when(e.at);
                        let nr = e.id;
                        if resp.clicked() || resp.secondary_clicked() && !on {
                            let m = ui.input(|i| i.modifiers);
                            if m.shift && self.anchor.is_some() {
                                let a = self.anchor.unwrap();
                                self.picked.extend(app.log.iter().map(|e| e.id).filter(|i| (a.min(nr)..=a.max(nr)).contains(i)));
                            } else if m.command {
                                if !self.picked.remove(&nr) {
                                    self.picked.insert(nr);
                                }
                                self.anchor = Some(nr);
                            } else {
                                let only = self.picked.len() == 1 && on;
                                self.picked.clear();
                                if !only {
                                    self.picked.insert(nr);
                                }
                                self.anchor = Some(nr);
                            }
                        }
                        let (op, params) = (e.op.clone(), e.params.clone());
                        resp.context_menu(|ui| {
                            ui.set_min_width(160.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            if menu_item(ui, Some(Icon::Copy), "Copy as Python", "").clicked() {
                                copy = Some(true);
                            }
                            if menu_item(ui, Some(Icon::Copy), "Copy as JSON", "").clicked() {
                                copy = Some(false);
                            }
                            menu_line(ui);
                            if op != "python" && menu_item(ui, Some(Icon::Redo), "Run Again", "").clicked() {
                                again = Some((op.clone(), params.clone(), false));
                            }
                            if op != "python" && menu_item(ui, None, "Run with Changes…", "").clicked() {
                                again = Some((op.clone(), params.clone(), true));
                            }
                        });
                    }
                }
            }
        });
        if let Some(py) = copy {
            self.copy(ui, app, py);
        }
        match again {
            Some((op, p, true)) => app.open_form(&op, p),
            Some((op, p, false)) => drop(app.run(&op, p)),
            None => {}
        }
        if let Some((op, params, error)) = detail {
            let b = r.with_min_y(list.bottom());
            ui.painter().rect_filled(b, 0.0, theme::PANEL);
            ui.painter().hline(b.x_range(), b.top(), Stroke::new(1.0, theme::LINE));
            let mut u = ui.new_child(egui::UiBuilder::new().id_salt("log-detail").max_rect(b.shrink2(vec2(9.0, 6.0))));
            u.set_clip_rect(b.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical().id_salt("log-detail").auto_shrink(false).show(&mut u, |ui| {
                if let Ok(d) = genga_ops::registry().get(&op) {
                    note(ui, d.summary());
                }
                if let Some(e) = error {
                    ui.add(egui::Label::new(egui::RichText::new(e).color(Color32::from_rgb(0xff, 0x9a, 0x90))).wrap().selectable(true));
                }
                let t = if op == "python" { params["code"].as_str().unwrap_or("").to_string() } else { serde_json::to_string_pretty(&params).unwrap_or_default() };
                ui.add(egui::Label::new(egui::RichText::new(t).font(theme::mono())).wrap().selectable(true));
            });
        }
    }

    fn agents(&mut self, ui: &mut Ui, app: &mut App) {
        let r = ui.max_rect();
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("agent").max_rect(r.shrink2(vec2(8.0, 0.0))));
        u.set_clip_rect(r.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("agent").auto_shrink(false).show(&mut u, |ui| {
            ui.add_space(8.0);
            if app.agent.calls.is_empty() || self.connect {
                agent::connect_page(ui, app);
                ui.add_space(10.0);
            }
            ui.spacing_mut().item_spacing.y = 5.0;
            // ---- one card for each call, newest first
            let calls = std::mem::take(&mut app.agent.calls);
            let mut calls = calls;
            for c in calls.iter_mut().rev() {
                egui::Frame::new().fill(theme::CARD).corner_radius(5.0).inner_margin(egui::Margin::symmetric(9, 7)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let (_, h) = ui.allocate_space(vec2(ui.available_width(), 18.0));
                    let p = ui.painter().clone();
                    let (icon, color) = match (c.took, c.failed) {
                        (None, _) => (Icon::Clock, theme::ACCENT),
                        (_, true) => (Icon::Error, theme::ERROR),
                        _ => (Icon::Check, theme::OK),
                    };
                    icon.paint(&p, Rect::from_center_size(pos2(h.left() + 7.0, h.center().y), vec2(14.0, 14.0)), color);
                    let right = match c.took {
                        Some(t) => format!("{} · {}", jobs::time(t), ago(c.since)),
                        None => format!("working, {} s", c.since.elapsed().as_secs()),
                    };
                    let g = p.layout_no_wrap(right, egui::FontId::proportional(11.0), theme::TEXT_DIM);
                    let end = h.right() - g.size().x;
                    p.galley(pos2(end, h.center().y - g.size().y / 2.0), g, theme::TEXT);
                    let g = fields::cut(&p, &c.what, theme::bold(theme::TEXT_SIZE), Color32::WHITE, end - h.left() - 30.0);
                    let resp = ui.interact(h, Id::unique(("agent-call", app.area, c.id)), Sense::click());
                    let l = format!("Call {}: {}", c.id + 1, c.what);
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &l));
                    p.galley(pos2(h.left() + 20.0, h.center().y - g.size().y / 2.0), g, Color32::WHITE);
                    let open = self.open.contains(&c.id);
                    if resp.on_hover_text("Click for everything that was asked and answered").clicked() && !self.open.remove(&c.id) {
                        self.open.insert(c.id);
                    }
                    if c.took.is_none() {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                    }
                    note(ui, &format!("{} · {}", c.client, c.tool));
                    // ---- pictures
                    if c.textures.len() != c.images.len() {
                        c.textures = c.images.iter().filter_map(|b| image::load_from_memory(b).ok()).map(|i| {
                            let i = i.to_rgba8();
                            ui.ctx().load_texture("agent", egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR)
                        }).collect();
                        // broken pictures are not tried again
                        c.images.truncate(c.textures.len());
                    }
                    if !c.textures.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (i, t) in c.textures.iter().enumerate() {
                                let s = t.resolution_vec2();
                                let k = (ui.available_width() / s.x).min(150.0 / s.y).min(1.0);
                                let (id, r) = ui.allocate_space(s * k);
                                let resp = ui.interact(r, id, Sense::click());
                                resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("Picture {} of call {}", i + 1, c.id + 1)));
                                egui::Image::new(t).corner_radius(4.0).paint_at(ui, r);
                                if resp.on_hover_text("Click to enlarge").clicked() {
                                    self.big = Some((c.id, i));
                                }
                            }
                        });
                    }
                    if !c.text.is_empty() {
                        let short: String = if open { c.text.clone() } else {
                            let l: Vec<&str> = c.text.lines().take(3).collect();
                            let t: String = l.join("\n").chars().take(260).collect();
                            if t.len() < c.text.len() { format!("{t}…") } else { t }
                        };
                        let col = if c.failed { Color32::from_rgb(0xff, 0x9a, 0x90) } else { Color32::from_gray(0xc0) };
                        ui.add(egui::Label::new(egui::RichText::new(short).color(col)).wrap().selectable(open));
                    }
                    if open {
                        ui.separator();
                        let t = serde_json::to_string_pretty(&c.params).unwrap_or_default();
                        ui.add(egui::Label::new(egui::RichText::new(t).font(theme::mono()).color(theme::TEXT_DIM)).wrap().selectable(true));
                    }
                });
            }
            // ---- a picture over the window
            if let Some((id, i)) = self.big {
                match calls.iter().find(|c| c.id == id).and_then(|c| c.textures.get(i)) {
                    Some(t) => {
                        let screen = ui.ctx().content_rect();
                        let s = t.resolution_vec2();
                        let k = ((screen.width() - 80.0) / s.x).min((screen.height() - 80.0) / s.y);
                        let m = egui::Modal::new(Id::unique("agent-picture")).frame(egui::Frame::NONE).show(ui.ctx(), |ui| {
                            let r = ui.add(egui::Image::new(t).fit_to_exact_size(s * k).sense(Sense::click()).alt_text("Picture"));
                            r.clicked()
                        });
                        if m.inner || m.should_close() {
                            self.big = None;
                        }
                    }
                    None => self.big = None,
                }
            }
            app.agent.calls = calls;
            ui.add_space(12.0);
        });
    }
}

impl Editor for Log {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(a) = icon_group(ui, self.agent, &[(true, Icon::Agent, "Agent"), (false, Icon::Log, "Log")]) {
            self.agent = a;
        }
        if self.agent {
            let clients = app.agent.clients();
            let (c, t) = match app.agent.busy() {
                Some(b) => (theme::ACCENT, format!("{} is working", b.client)),
                None if clients.is_empty() => (Color32::from_gray(0x70), "No agent connected".into()),
                None => (theme::OK, format!("{} connected", clients.join(", "))),
            };
            ui.add_space(4.0);
            let (_, r) = ui.allocate_space(vec2(10.0, theme::ROW));
            ui.painter().circle_filled(r.center(), 4.0, c);
            ui.label(t);
            let many = !app.agent.calls.is_empty();
            right(ui, |ui| {
                if many && widgets::toggle(ui, Some(Icon::Help), "Connect…", self.connect).clicked() {
                    self.connect = !self.connect;
                }
                if many && icon_button(ui, Icon::Trash, "Clear Calls").clicked() {
                    app.agent.calls.retain(|c| c.took.is_none());
                }
            });
            return;
        }
        let kinds = [(Show::All, "All"), (Show::Operators, "Operators"), (Show::Messages, "Messages"), (Show::Problems, "Problems")];
        if widgets::header_width(ui) > 560.0 {
            for (s, l) in kinds {
                if widgets::toggle(ui, None, l, self.show == s).clicked() {
                    self.show = s;
                }
            }
        } else {
            let options: Vec<(String, String)> = kinds.iter().map(|k| (k.1.into(), k.1.into())).collect();
            let now = kinds.iter().find(|k| k.0 == self.show).map_or("All", |k| k.1);
            let (id, r) = ui.allocate_space(vec2(92.0, theme::ROW));
            if let Some(v) = fields::choice(ui, id, r, now, &options, "Show", None).value {
                self.show = kinds.iter().find(|k| k.1 == v).map_or(Show::All, |k| k.0);
            }
        }
        let w = (widgets::header_width(ui) - ui.min_rect().width() - 84.0).clamp(60.0, 220.0);
        let (id, r) = ui.allocate_space(vec2(w, theme::ROW));
        let s = fields::search(ui, id, r, &mut self.query, "Search Log");
        if std::mem::take(&mut self.focus_search) {
            s.request_focus();
        }
        right(ui, |ui| {
            let what = if self.picked.is_empty() { "all operators" } else { "the chosen operators" };
            let b = icon_button(ui, Icon::Copy, "Copy Operators");
            egui::Popup::menu(&b).show(|ui| {
                ui.set_min_width(190.0);
                if menu_item(ui, Some(Icon::Python), "Copy as Python", "").on_hover_text(format!("Copy {what} as a Python script")).clicked() {
                    self.copy(ui, app, true);
                }
                if menu_item(ui, Some(Icon::Copy), "Copy as JSON", "").on_hover_text(format!("Copy {what} as JSON, for agents and `genga call`")).clicked() {
                    self.copy(ui, app, false);
                }
            });
            if icon_button(ui, Icon::Trash, "Clear Log").clicked() {
                app.log.clear();
                app.messages.clear();
                self.picked.clear();
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        if self.agent { self.agents(ui, app) } else { self.history(ui, app) }
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        if self.agent {
            return vec![("Click", "Open a Call".into())];
        }
        vec![("Click", "Details".into()), ("Ctrl", "Choose Several".into()), ("Shift", "Range".into()), ("Right Click", "Copy, Run Again".into())]
    }
    fn save(&self) -> Value {
        json!({ "view": if self.agent { "agent" } else { "log" } })
    }
    fn load(&mut self, v: &Value) {
        self.agent = v["view"] == "agent";
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies() {
        let p = json!({ "type": "cube", "size": [1, 2.5], "smooth": true, "parent": null });
        assert_eq!(as_python("object.add", &p), "genga.ops.object.add(type=\"cube\", size=[1, 2.5], smooth=True, parent=None)");
        assert_eq!(as_json("object.add", &p).to_string(), r#"{"op":"object.add","type":"cube","size":[1,2.5],"smooth":true,"parent":null}"#);
    }
}
