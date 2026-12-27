//! F3: every command and every operator by a few letters; also the list of recent files and the undo
//! history.

use crate::{dialogs::Dialog, fields, icons::Icon, *};
use egui::{Key, Modifiers, Ui, vec2};

pub struct Search {
    what: What,
    query: String,
    at: usize,
    fresh: bool,
    scroll: f32,
}
#[derive(Clone, Copy, PartialEq)]
enum What {
    Commands,
    Recent,
    History,
}
struct Hit {
    icon: Option<Icon>,
    label: String,
    /// dim, behind the label
    note: String,
    keys: String,
    help: String,
    act: Act,
}
#[derive(Clone)]
enum Act {
    Command(&'static str),
    Operator(&'static str),
    /// add an object of this type
    Add(&'static str),
    /// add this modifier to the selected objects
    Modifier(&'static str),
    Open(std::path::PathBuf),
    /// go to this many undo steps
    Step(usize),
}

const OBJECTS: [&str; 18] = ["plane", "cube", "circle", "sphere", "ico_sphere", "cylinder", "cone", "torus", "grid", "capsule", "rounded_box", "monkey", "empty", "camera", "point_light", "sun_light", "spot_light", "area_light"];

impl Search {
    pub fn new(what: &str) -> Search {
        let w = match what {
            "recent" => What::Recent,
            "history" => What::History,
            _ => What::Commands,
        };
        Search { what: w, query: if w == What::Commands { what.into() } else { String::new() }, at: 0, fresh: true, scroll: 0.0 }
    }
    fn hits(&self, app: &App) -> Vec<Hit> {
        let mut out: Vec<(i32, Hit)> = vec![];
        match self.what {
            What::Commands => {
                let here = keymap::Ctx::of(app.layout.area(app.layout.hovered).map_or(EditorKind::View3D, |a| a.kind), app.mode());
                for c in app.keymap.iter().filter(|c| c.id != "app.search") {
                    let near = here.contains(&c.ctx);
                    let Some(s) = score(&self.query, &[c.label, c.ctx.label(), c.id]) else { continue };
                    // commands of modes and editors that are not on the screen would do nothing
                    if !near && self.query.is_empty() {
                        continue;
                    }
                    let note = if c.ctx == keymap::Ctx::Window { String::new() } else { c.ctx.label().into() };
                    out.push((s + if near { 4 } else { 0 }, Hit { icon: c.icon, label: c.label.into(), note, keys: app.keymap.shortcut(c.id), help: String::new(), act: Act::Command(c.id) }));
                }
                if !self.query.is_empty() && app.mode() == genga_core::Mode::Object {
                    for ty in OBJECTS {
                        let l = format!("Add {}", meta::title(ty));
                        if let Some(s) = score(&self.query, &[&l, "add object mesh"]) {
                            out.push((s + 6, Hit { icon: Some(Icon::Plus), label: l, note: "Object".into(), keys: String::new(), help: String::new(), act: Act::Add(ty) }));
                        }
                    }
                    for (ty, name) in genga_core::ModifierKind::types().iter().filter(|_| app.session.doc.selection.active.is_some()) {
                        let l = format!("Add {name} Modifier");
                        if let Some(s) = score(&self.query, &[&l]) {
                            out.push((s + 2, Hit { icon: Some(Icon::of_modifier(ty)), label: l, note: "Active object".into(), keys: String::new(), help: String::new(), act: Act::Modifier(ty) }));
                        }
                    }
                }
                for d in genga_ops::registry().iter().filter(|_| !self.query.is_empty()) {
                    let title = forms::op_title(d.name);
                    if let Some(s) = score(&self.query, &[&title, d.name, d.summary()]) {
                        out.push((s, Hit { icon: Some(Icon::Gear), label: title, note: d.name.into(), keys: String::new(), help: d.doc.clone(), act: Act::Operator(d.name) }));
                    }
                }
            }
            What::Recent => {
                for (i, p) in app.prefs.recent.iter().enumerate() {
                    let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                    if let Some(s) = score(&self.query, &[&n, &dir]) {
                        out.push((s * 100 - i as i32, Hit { icon: Some(Icon::File), label: n, note: dir, keys: String::new(), help: String::new(), act: Act::Open(p.clone()) }));
                    }
                }
            }
            What::History => {
                let (steps, undone) = app.session.history();
                let now = steps.len() - undone;
                for (i, l) in std::iter::once("Start").chain(steps.iter().copied()).enumerate() {
                    let l = if l.contains('.') { forms::op_title(l) } else { l.to_string() };
                    if let Some(s) = score(&self.query, &[&l]) {
                        out.push((s * 1000 + i as i32, Hit { icon: Some(if i == now { Icon::Check } else if i > now { Icon::Redo } else { Icon::Undo }), label: l, note: if i > now { "undone".into() } else { String::new() }, keys: String::new(), help: String::new(), act: Act::Step(i) }));
                    }
                }
            }
        }
        out.sort_by_key(|h| std::cmp::Reverse(h.0));
        out.truncate(300);
        out.into_iter().map(|h| h.1).collect()
    }
    /// Draws the list; returns false when it is done.
    pub fn show(&mut self, ui: &mut Ui, app: &mut App) -> bool {
        ui.set_width(460.0);
        let (id, r) = ui.allocate_space(vec2(ui.available_width(), 28.0));
        let hint = match self.what {
            What::Commands => "Search commands",
            What::Recent => "Search recent files",
            What::History => "Search history",
        };
        let resp = fields::search(ui, id, r, &mut self.query, hint);
        if std::mem::take(&mut self.fresh) || !resp.has_focus() {
            resp.request_focus();
        }
        if resp.changed() {
            self.at = 0;
        }
        let hits = self.hits(app);
        let (up, down, enter) = ui.input_mut(|i| (i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp), i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown), i.key_pressed(Key::Enter)));
        if !hits.is_empty() {
            self.at = (self.at + down + hits.len() * (up + 1) - up).rem_euclid(hits.len());
        }
        ui.add_space(4.0);
        let mut act = (enter && !hits.is_empty()).then(|| hits[self.at].act.clone());
        if hits.is_empty() {
            ui.label(egui::RichText::new("Nothing found").color(theme::TEXT_DIM));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut list = egui::ScrollArea::vertical().max_height(384.0);
        if up + down > 0 || resp.changed() {
            // rows outside the visible part are not drawn: scroll to them by hand
            let y = self.at as f32 * 24.0;
            list = list.vertical_scroll_offset(self.scroll.clamp((y + 24.0 - 384.0).max(0.0), y));
        }
        self.scroll = list.show_rows(ui, 24.0, hits.len(), |ui, rows| {
            for i in rows {
                let h = &hits[i];
                let (rid, r) = ui.allocate_space(vec2(ui.available_width(), 24.0));
                let resp = ui.interact(r, rid, egui::Sense::click());
                let l = h.label.clone();
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::MenuItem, true, &l));
                if i == self.at || resp.hovered() {
                    ui.painter().rect_filled(r, theme::ROUND, if i == self.at { theme::MENU_HOVER } else { egui::Color32::from_white_alpha(14) });
                }
                let p = ui.painter();
                if let Some(ic) = h.icon {
                    ic.paint(p, egui::Rect::from_center_size(egui::pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)), theme::TEXT);
                }
                let g = p.layout_no_wrap(h.label.clone(), theme::font(), theme::TEXT);
                let mut x = r.left() + 28.0;
                p.galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g.clone(), theme::TEXT);
                x += g.size().x + 10.0;
                let k = p.layout_no_wrap(h.keys.clone(), theme::font(), theme::TEXT_DIM);
                let kx = r.right() - 8.0 - k.size().x;
                p.galley(egui::pos2(kx, r.center().y - k.size().y / 2.0), k, theme::TEXT_DIM);
                let n = fields::cut(p, &h.note, egui::FontId::proportional(11.0), theme::TEXT_DIM, kx - x - 8.0);
                p.galley(egui::pos2(x, r.center().y - n.size().y / 2.0), n, theme::TEXT_DIM);
                if resp.clicked() {
                    act = Some(h.act.clone());
                }
                if !h.help.is_empty() {
                    resp.on_hover_text(&h.help);
                }
            }
        }).state.clamped_offset().y;
        let Some(act) = act else { return true };
        app.dialog = None;
        match act {
            Act::Command(id) => app.command(id),
            Act::Operator(n) => {
                let needs = forms::Form::new(n, json!({})).is_ok_and(|f| !f.missing().is_empty());
                if needs {
                    app.open_form(n, json!({}));
                } else {
                    app.run(n, json!({}));
                    if let Some(f) = &mut app.adjust {
                        f.open = true;
                    }
                }
            }
            Act::Add(ty) => drop(app.run("object.add", json!({ "type": ty }))),
            Act::Modifier(ty) => crate::editors::properties::add_modifier(app, ty),
            Act::Open(p) => app.open_file(p),
            Act::Step(i) => {
                let (steps, undone) = app.session.history();
                let now = steps.len() - undone;
                for _ in i..now {
                    app.session.undo();
                }
                for _ in now..i {
                    app.session.redo();
                }
                app.adjust = None;
            }
        }
        // the action may have opened a dialog of its own
        matches!(app.dialog, Some(Dialog::Search(_)))
    }
}

/// How well letters fit: all words must appear, best at the start of a word, else the letters in order.
pub fn score(query: &str, texts: &[&str]) -> Option<i32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let mut total = 0;
    for w in q.split_whitespace() {
        let mut best = None;
        for (i, t) in texts.iter().enumerate() {
            let l = t.to_lowercase();
            let weight = 30 / (i as i32 + 1);
            let s = match l.find(w) {
                Some(0) if l.len() == w.len() => Some(weight * 5),
                Some(0) => Some(weight * 4),
                Some(p) if !l.as_bytes()[p - 1].is_ascii_alphanumeric() => Some(weight * 3),
                Some(_) => Some(weight * 2),
                // "shsm" finds "Shade Smooth"
                None if i == 0 && initials(w, &l) => Some(weight / 2),
                None => None,
            };
            best = best.max(s);
        }
        total += best?;
    }
    // short names first
    Some(total * 10 - texts[0].len().min(60) as i32 / 4)
}
/// All letters of `w` appear in order, each at the start of a word or right after the last hit.
fn initials(w: &str, text: &str) -> bool {
    fn go(w: &[u8], t: &[u8], at: usize) -> bool {
        let Some(c) = w.first() else { return true };
        (at..t.len()).any(|i| t[i] == *c && (i == at || i == 0 || !t[i - 1].is_ascii_alphanumeric()) && go(&w[1..], t, i + 1))
    }
    w.len() > 1 && w.len() < 12 && go(w.as_bytes(), text.as_bytes(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letters_find_names() {
        let s = |q, t: &str| score(q, &[t]);
        assert!(s("sh", "Shade Smooth") > s("sh", "Push"));
        assert!(s("shsm", "Shade Smooth").is_some());
        assert!(s("smooth shade", "Shade Smooth").is_some());
        assert!(s("xyz", "Shade Smooth").is_none());
        assert!(score("save", &["Save"]) > score("save", &["Save As…"]));
    }
}
