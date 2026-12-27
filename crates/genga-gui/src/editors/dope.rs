//! Dope sheet: when things happen. Keys of objects, of one action, of shape keys, or whole
//! actions as strips (NLA).
#![allow(dropping_copy_types)]

mod nla;

use super::{graph::{grip, markers, mute}, keys::*, keytool::*};
use crate::{canvas::*, icons::Icon, *};
use egui::{Color32, PointerButton, Pos2, Rect, Stroke, Ui, pos2, vec2};
use genga_core::*;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Show {
    #[default]
    Keys,
    Action,
    Shapes,
    Strips,
}
const SHOWS: [(Show, &str, &str); 4] = [
    (Show::Keys, "Dope Sheet", "Keys of everything that is selected"),
    (Show::Action, "Action", "Keys of one action, and which action the active object uses"),
    (Show::Shapes, "Shape Keys", "Keys of shape key values"),
    (Show::Strips, "NLA Strips", "Whole actions as strips that can be moved, repeated and mixed"),
];

pub struct DopeSheet {
    canvas: Canvas,
    show: Show,
    all: bool,
    search: String,
    width: f32,
    side: bool,
    tool: Tool,
    todo: Option<Act>,
    fit: Option<bool>,
    nla: nla::Nla,
}
impl Default for DopeSheet {
    fn default() -> Self {
        DopeSheet { canvas: Canvas::rows(), show: Show::Keys, all: false, search: String::new(), width: 210.0, side: false, tool: Tool::default(), todo: None, fit: Some(false), nla: Default::default() }
    }
}

/// All keys of a row at one time.
#[derive(Clone, Copy, Default)]
struct Cell {
    keys: u32,
    selected: u32,
    /// the value stays the same until the next key
    holds: u32,
    how: Option<Interpolation>,
    mixed: bool,
}
fn cells(d: &Doc, src: &[Source], row: &Row, k: &Keys, from: f32, to: f32) -> Vec<(f32, Cell)> {
    let mut m: BTreeMap<At, Cell> = BTreeMap::new();
    let one = row.curves.len() == 1;
    let mut out: Vec<(f32, Cell)> = vec![];
    for (a, i) in &row.curves {
        let s = &src[*a as usize];
        let Some(c) = s.curves(d).get(*i as usize) else { continue };
        let id = s.info[*i as usize].id;
        let first = c.keyframes.partition_point(|q| q.frame < from).saturating_sub(1);
        for (j, q) in c.keyframes.iter().enumerate().skip(first) {
            let next = c.keyframes.get(j + 1);
            let holds = next.is_some_and(|n| q.interpolation == Interpolation::Constant || (n.value - q.value).abs() < 1e-5 && (q.handle_right[1] - q.value).abs() < 1e-4 && (n.handle_left[1] - n.value).abs() < 1e-4);
            let new = Cell { keys: 1, selected: k.sel.get(&(id, at(q.frame))).is_some() as u32, holds: holds as u32, how: Some(q.interpolation), mixed: false };
            if one {
                out.push((q.frame, new));
            } else {
                let e = m.entry(at(q.frame)).or_default();
                e.mixed |= e.how.is_some_and(|h| h != q.interpolation);
                e.how = Some(q.interpolation);
                e.keys += 1;
                e.selected += new.selected;
                e.holds += new.holds;
            }
            if q.frame > to {
                break;
            }
        }
    }
    if one { out } else { m.into_iter().map(|(t, c)| (t as f32 / 1000.0, c)).collect() }
}
fn how_color(c: &Cell) -> Color32 {
    match c.how {
        _ if c.mixed => Color32::from_gray(0xd8),
        Some(Interpolation::Bezier) => Color32::from_gray(0xd8),
        Some(Interpolation::Linear) => Color32::from_rgb(0x9c, 0xd6, 0x7c),
        Some(Interpolation::Constant) => Color32::from_rgb(0x8f, 0xb8, 0xe8),
        _ => Color32::from_rgb(0xd8, 0x9c, 0xe0),
    }
}
fn diamond(m: &mut egui::Mesh, c: Pos2, r: f32, color: Color32) {
    let i = m.vertices.len() as u32;
    for v in [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)] {
        m.colored_vertex(c + v, color);
    }
    m.add_triangle(i, i + 1, i + 2);
    m.add_triangle(i, i + 2, i + 3);
}

/// Datablock whose action the action mode is about: what is active.
fn active(d: &Doc) -> Option<(Kind, String)> {
    let a = d.selection.active.as_ref().filter(|a| d.objects.contains_key(*a))?;
    Some((Kind::Object, a.clone()))
}

impl Editor for DopeSheet {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        let r = egui::ComboBox::from_id_salt("mode").width(96.0).selected_text(SHOWS.iter().find(|s| s.0 == self.show).unwrap().1).show_ui(ui, |ui| {
            for (s, l, tip) in SHOWS {
                if ui.selectable_value(&mut self.show, s, l).on_hover_text(tip).clicked() {
                    self.fit = Some(false);
                }
            }
        });
        widgets::named(&r.response, "What is shown");
        if self.show == Show::Strips {
            self.nla.header(ui, app);
            return;
        }
        if let Some(a) = menus(ui, app, "dope", DOPE) {
            self.todo = Some(a);
        }
        ui.separator();
        if self.show == Show::Action {
            action_picker(ui, app);
        } else {
            ui.toggle_value(&mut self.all, "All Objects").on_hover_text("Keys of everything, not only of the selection");
        }
        filter(ui, &mut self.search);
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let full = ui.max_rect();
        let id = ui.scope_id().with("dope");
        let width = self.width.min(full.width() * 0.5);
        // markers have a band of their own below the rows
        let band = if app.session.doc.scene.markers.is_empty() { 0.0 } else { 18.0 };
        let area = full.with_max_x(full.left() + width).with_max_y(full.bottom() - band);
        self.canvas.rect = Rect::from_min_max(pos2(area.right(), full.top() + RULER), full.max - vec2(0.0, band));
        ui.painter().rect_filled(full, 0.0, theme::WELL);
        let cues = |ui: &Ui, app: &mut App, c: &Canvas| {
            if band > 0.0 {
                ui.painter().rect_filled(full.with_min_y(full.bottom() - band), 0.0, Color32::from_gray(0x17));
                markers(ui, app, &Canvas { rect: c.rect.with_max_y(full.bottom()), ..*c }, id);
            }
        };
        if self.show == Show::Strips {
            self.nla.ui(ui, app, &mut self.canvas, area, id, &mut self.fit);
            cues(ui, app, &self.canvas);
            grip(ui, id, &mut self.width, area);
            return;
        }
        let keys = shared(ui.ctx());
        let mut k = keys.lock().unwrap();
        let d = app.session.doc.clone();
        let which = match self.show {
            Show::Shapes => if self.all { Which::All } else { Which::Shapes },
            _ if self.all && self.show == Show::Keys => Which::All,
            _ => Which::Selected,
        };
        let mut src = sources(&d, which, &mut k);
        if self.show == Show::Action {
            let who = active(&d);
            src.retain(|s| who.as_ref().is_some_and(|w| w.0 == s.kind && w.1 == s.name));
        }
        let lines = rows(&src, &k, true, &self.search, self.show == Show::Shapes);
        let height = lines.len() as f32 * LINE;
        self.canvas.center.y -= Canvas::scroll(ui, area);
        self.canvas.navigate(ui);
        self.canvas.clamp_rows(height);
        // hidden is only about curves in the graph
        let curves: Vec<(u32, u32)> = lines.first().map(|l| l.curves.clone()).unwrap_or_default();
        let maps = HashMap::new();
        if let Some(sel) = self.fit.take() {
            let v = View { canvas: self.canvas, id, src: &src, curves: &curves, maps: &maps, graph: false };
            let mut b = v.bounds(&d, &k, sel && !k.sel.is_empty());
            if !b.is_finite() || b.width() < 1.0 {
                b = Rect::from_x_y_ranges(d.scene.frame_start as f32..=d.scene.frame_end as f32, 0.0..=1.0);
            }
            self.canvas.fit(b, 30.0);
        }
        let c = self.canvas;
        let v = View { canvas: c, id, src: &src, curves: &curves, maps: &maps, graph: false };
        let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
        let see = c.visible();
        let first = (see.top() / LINE).floor().max(0.0) as usize;
        let last = ((see.bottom() / LINE).ceil().max(0.0) as usize).min(lines.len());
        let line = |i: usize| Rect::from_min_max(pos2(c.rect.left(), c.y(i as f32 * LINE)), pos2(c.rect.right(), c.y((i + 1) as f32 * LINE)));
        for i in first..last {
            let ground = match lines[i].kind {
                RowKind::Summary => Color32::from_rgb(0x38, 0x2a, 0x1c),
                RowKind::Source => Color32::from_rgb(0x24, 0x2d, 0x37),
                RowKind::Group => Color32::from_rgb(0x22, 0x29, 0x22),
                RowKind::Curve if k.chosen.contains(&lines[i].key) => Color32::from_rgb(0x26, 0x2e, 0x3b),
                RowKind::Curve => Color32::from_gray(0x20),
            };
            p.rect_filled(line(i).shrink2(vec2(0.0, 0.5)), 0.0, ground);
        }
        time_grid(&p, &c, d.scene.frame_start as f32, d.scene.frame_end as f32);
        let back = back(ui, &c, id);
        let table: Vec<Vec<(f32, Cell)>> = each(lines[first.min(last)..last].iter().collect(), lines.len() > 60, |r| cells(&d, &src, r, &k, see.left() - 1.0, see.right() + 1.0));
        let mut dots = egui::Mesh::default();
        let mut holds = egui::Mesh::default();
        for (i, row) in table.iter().enumerate() {
            let line_ = &lines[first + i];
            let y = line(first + i).center().y;
            let r = if line_.kind == RowKind::Curve { 4.6 } else { 5.4 };
            let locked = line_.curves.iter().all(|(a, b)| k.locked.contains(&src[*a as usize].info[*b as usize].id));
            let mut drawn = (f32::NEG_INFINITY, false);
            for (j, (t, cell)) in row.iter().enumerate() {
                let x = c.x(*t);
                if let (true, Some(n)) = (cell.holds == cell.keys, row.get(j + 1)) {
                    let b = Rect::from_x_y_ranges(x.max(c.rect.left() - 5.0)..=c.x(n.0).min(c.rect.right() + 5.0), y - 3.0..=y + 3.0);
                    if b.width() > 2.0 {
                        holds.add_colored_rect(b, if cell.selected > 0 { theme::ACTIVE.gamma_multiply(0.45) } else { Color32::from_white_alpha(if cell.how == Some(Interpolation::Constant) { 46 } else { 30 }) });
                    }
                }
                // many keys on the same point: one diamond, selected if any is
                let on = cell.selected > 0;
                if x - drawn.0 < 0.8 && (drawn.1 || !on) {
                    continue;
                }
                drawn = (x, on);
                diamond(&mut dots, pos2(x, y), r + 1.3, Color32::from_black_alpha(200));
                let full = how_color(cell);
                let color = if on { if cell.selected < cell.keys { theme::ACTIVE.lerp_to_gamma(full, 0.45) } else { theme::ACTIVE } } else if locked { Color32::from_gray(0x70) } else { full };
                diamond(&mut dots, pos2(x, y), r, color);
            }
        }
        p.add(holds);
        p.add(dots);
        cues(ui, app, &c);
        time_ruler(ui, app, &c, id);
        playhead(ui, app, &c);
        if src.is_empty() {
            let hint = match self.show {
                Show::Shapes => "Select a mesh whose shape keys are animated",
                Show::Action => "Choose an action in the header, or press I in the 3D view to key the active object",
                _ => "Select an object with keys, or press I in the 3D view to make one",
            };
            empty(&p, c.rect, "No keys here", hint);
        }

        // mouse
        let near = |m: Pos2| -> Option<(usize, At)> {
            let i = (c.world(m).y / LINE).floor();
            let i = (i >= first as f32 && i < last as f32).then_some(i as usize)?;
            table[i - first].iter().map(|(t, _)| ((c.x(*t) - m.x).abs(), at(*t))).filter(|x| x.0 < 7.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| (i, x.1))
        };
        let pick = |k: &Keys, i: usize, t: At| -> Vec<(CurveId, At)> {
            lines[i].curves.iter().map(|(a, b)| (&src[*a as usize], *b as usize)).filter(|(s, b)| !k.locked.contains(&s.info[*b].id) && s.curves(&d).get(*b).is_some_and(|c| find(c, t).is_some())).map(|(s, b)| (s.info[b].id, t)).collect()
        };
        let mods = ui.input(|i| i.modifiers);
        let mouse = ui.input(|i| i.pointer.latest_pos());
        if self.tool.idle() && self.tool.menu.is_none() {
            if back.drag_started_by(PointerButton::Primary) {
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
                match near(start) {
                    Some((i, t)) => {
                        let hit = pick(&k, i, t);
                        if !hit.iter().any(|h| k.sel.contains_key(h)) {
                            if !mods.shift {
                                k.sel.clear();
                            }
                            k.sel.extend(hit.into_iter().map(|h| (h, KEY)));
                        }
                        // a handle selected in the graph moves its key here
                        k.sel.values_mut().for_each(|p| *p = KEY);
                        self.tool.drag(ui, &d, &k, &v);
                    }
                    None => self.tool.mode = Doing::Box(BoxSelect::from(start)),
                }
            } else if let (true, Some(m)) = (back.clicked(), mouse) {
                match near(m) {
                    Some((i, t)) => {
                        let hit = pick(&k, i, t);
                        if mods.shift && hit.iter().all(|h| k.sel.contains_key(h)) {
                            hit.iter().for_each(|h| drop(k.sel.remove(h)));
                        } else {
                            if !mods.shift {
                                k.sel.clear();
                            }
                            k.sel.extend(hit.into_iter().map(|h| (h, KEY)));
                        }
                        if lines[i].kind == RowKind::Curve {
                            k.active = Some(lines[i].key);
                        }
                    }
                    None if !mods.shift => k.sel.clear(),
                    None => {}
                }
            }
            if let (true, Some(m)) = (back.clicked_by(PointerButton::Secondary), mouse) {
                if let Some((i, t)) = near(m) {
                    let hit = pick(&k, i, t);
                    if !hit.iter().any(|h| k.sel.contains_key(h)) {
                        k.sel = hit.into_iter().map(|h| (h, KEY)).collect();
                    }
                }
                self.tool.menu = Some((m, Menu::Context));
            }
            if let Some((i, t)) = mouse.filter(|m| c.rect.contains(*m) && on_top(ui, *m)).and_then(near) {
                let y = line(i).center().y;
                p.add(egui::Shape::closed_line([vec2(0.0, -8.0), vec2(8.0, 0.0), vec2(0.0, 8.0), vec2(-8.0, 0.0)].map(|v| pos2(c.x(t as f32 / 1000.0), y) + v).to_vec(), Stroke::new(1.2, Color32::WHITE)));
            }
        }
        let hit = |r: Rect| -> Vec<(CurveId, At, u8)> {
            let w = c.world_rect(r);
            let mut out = vec![];
            for (i, l) in lines.iter().enumerate() {
                let y = (i as f32 + 0.5) * LINE;
                if y < w.top() || y > w.bottom() {
                    continue;
                }
                for (a, b) in &l.curves {
                    let s = &src[*a as usize];
                    let id = s.info[*b as usize].id;
                    out.extend(s.curves(&d)[*b as usize].keyframes.iter().filter(|q| q.frame >= w.left() && q.frame <= w.right()).map(|q| (id, at(q.frame), KEY)));
                }
            }
            out
        };
        self.tool.running(ui, app, &mut k, &v, hit);

        let list_rect = area.with_min_y(area.top() + RULER);
        ui.painter().rect_filled(area.with_max_y(list_rect.top()), 0.0, Color32::from_gray(0x17));
        let l = Canvas { rect: list_rect, ..c };
        if let Some(Listed::Mute(which, on)) = list(ui, id.with("list"), &l, list_rect, &d, &src, &lines, &mut k, false) {
            mute(app, &src, &which, on);
        }
        grip(ui, id, &mut self.width, area);
        scroll_bar(ui, &mut self.canvas, height, id);

        let picked = self.tool.menus(ui, app, &mut k, &v);
        self.tool.paste(ui, app, &mut k, &v, full);
        let todo = self.todo.take().or(picked);
        match todo {
            Some(Act::ViewAll) => self.fit = Some(false),
            Some(Act::ViewSelected) => self.fit = Some(true),
            Some(Act::Side) => self.side = !self.side,
            Some(a) => self.tool.act(ui, app, &mut k, &v, a),
            None => {}
        }
    }

    fn hints(&self, _app: &App) -> Vec<Hint> {
        if self.show == Show::Strips { self.nla.hints() } else { hints(&self.tool, false) }
    }
    fn commands(&self) -> &'static [keymap::Command] {
        static ALL: std::sync::OnceLock<Vec<keymap::Command>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            let mut v = register(keymap::Ctx::Dope, "dope", DOPE);
            let more = register(keymap::Ctx::Dope, "dope", nla::CMDS);
            v.extend(more.into_iter().filter(|c| !DOPE.iter().any(|d| c.id.ends_with(&format!(".{}", d.4)))));
            v
        })
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        if self.show == Show::Strips {
            return self.nla.command(id);
        }
        self.todo = command(DOPE, id);
        self.todo.is_some()
    }
    fn modal(&self) -> bool {
        !self.tool.idle() || self.show == Show::Strips && self.nla.modal()
    }
    fn save(&self) -> Value {
        json!({ "view": self.canvas.save(), "mode": SHOWS.iter().position(|s| s.0 == self.show), "all": self.all, "width": self.width })
    }
    fn load(&mut self, v: &Value) {
        self.show = SHOWS[v["mode"].as_u64().unwrap_or(0).min(3) as usize].0;
        self.all = v["all"].as_bool().unwrap_or(false);
        self.width = v["width"].as_f64().map_or(210.0, |w| w as f32).clamp(90.0, 600.0);
        if v["view"].is_array() {
            self.canvas.load(&v["view"]);
            self.fit = None;
        }
    }
}

/// A thin bar at the right when there are more rows than fit.
pub fn scroll_bar(ui: &Ui, c: &mut Canvas, height: f32, id: egui::Id) {
    let h = c.rect.height();
    if height <= h {
        return;
    }
    let track = c.rect.with_min_x(c.rect.right() - 9.0);
    let top = (c.center.y - h * 0.5) / height;
    let knob = Rect::from_min_size(pos2(track.left() + 2.0, track.top() + top * h), vec2(5.0, (h / height * h).max(18.0)));
    let r = ui.interact(track, id.with("scroll"), egui::Sense::drag());
    ui.painter().rect_filled(knob, 2.5, Color32::from_white_alpha(if r.hovered() || r.dragged() { 110 } else { 50 }));
    if r.dragged() {
        c.center.y += r.drag_delta().y * height / h;
        c.clamp_rows(height);
    }
}

/// Which action the active object plays.
fn action_picker(ui: &mut Ui, app: &mut App) {
    let d = app.session.doc.clone();
    let Some((kind, name)) = active(&d) else { return };
    let now = d.animation(kind, &name).ok().and_then(|a| a.action.clone());
    let set = |app: &mut App, label: &str, a: Option<String>| {
        app.finish_edit();
        app.edit(label, |d| drop(d.animation_mut(kind, &name).map(|n| n.action = a)));
        app.finish_edit();
    };
    let r = egui::ComboBox::from_id_salt("action").width(130.0).selected_text(now.as_deref().unwrap_or("No action")).show_ui(ui, |ui| {
        for (a, x) in &d.actions {
            let r = x.range().map_or(String::new(), |r| format!("   {} to {}", short(r.0), short(r.1)));
            if ui.selectable_label(now.as_ref() == Some(a), format!("{a}{r}")).clicked() {
                set(app, "Choose Action", Some(a.clone()));
            }
        }
    });
    widgets::named(&r.response, "Action");
    if ui.button("New").on_hover_text("An empty action for this object; the old one stays in the file").clicked() {
        app.finish_edit();
        app.edit("New Action", |d| {
            let a = d.add_action(&format!("{name}Action"), Action::default());
            let _ = d.animation_mut(kind, &name).map(|n| n.action = Some(a));
        });
        app.finish_edit();
    }
    if let Some(a) = &now {
        if widgets::icon_button(ui, Icon::Copy, "Go on with a copy of this action").clicked() {
            app.finish_edit();
            app.edit("Duplicate Action", |d| {
                let copy = (*d.actions[a]).clone();
                let n = d.add_action(a, copy);
                let _ = d.animation_mut(kind, &name).map(|x| x.action = Some(n));
            });
            app.finish_edit();
        }
        if widgets::icon_button(ui, Icon::Close, "Take the action off this object; it stays in the file").clicked() {
            set(app, "Unlink Action", None);
        }
        if ui.button("Push Down").on_hover_text("Turn the action into an NLA strip, so that another one can be made on top").clicked() {
            nla::push_down(app, kind, &name);
        }
    }
}
