//! Everything that opens in front of the window.

use crate::{fields, files::{self, Then}, forms::Form, icons::Icon, search::Search, widgets::{self, Target}, *};
use egui::{Align2, Color32, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use genga_core::{Doc, Driver, DriverVar, Kind};

pub use crate::files::FileFor;

pub enum Dialog {
    Search(Search),
    Form(Form),
    Files(files::Browser),
    Preferences(Preferences),
    Shortcuts(Shortcuts),
    Agent,
    About,
    Rename(Rename),
    Driver(DriverEdit),
    /// unsaved changes: save them before going on?
    Unsaved(Then),
    /// work a crashed window left behind
    Recover(Vec<files::Left>),
}
#[derive(Default)]
pub struct Preferences {}
#[derive(Default)]
pub struct Shortcuts {
    query: String,
    /// waiting for a new key for this command
    set: Option<&'static str>,
}
pub struct Rename {
    kind: Kind,
    /// a name inside a datablock: which block, and the path to the name
    inside: Option<(String, String)>,
    old: String,
    new: String,
    fresh: bool,
}
pub struct DriverEdit {
    kind: Kind,
    name: String,
    path: String,
    index: u32,
    driver: Driver,
}
impl Dialog {
    pub fn rename(kind: Kind, name: &str) -> Dialog {
        Dialog::Rename(Rename { kind, inside: None, old: name.into(), new: name.into(), fresh: true })
    }
    /// Rename something inside a datablock, such as a modifier.
    pub fn rename_item(t: Target, path: &str, name: &str) -> Dialog {
        Dialog::Rename(Rename { kind: t.kind, inside: Some((t.name.into(), path.into())), old: name.into(), new: name.into(), fresh: true })
    }
    pub fn driver(t: Target, path: &str, index: u32, d: &Doc) -> Dialog {
        let old = d.animation(t.kind, t.name).ok().and_then(|a| a.drivers.iter().find(|d| d.data_path == path && d.array_index == index)).cloned();
        let driver = old.unwrap_or_else(|| Driver { expression: "frame / 24".into(), ..Default::default() });
        Dialog::Driver(DriverEdit { kind: t.kind, name: t.name.into(), path: path.into(), index, driver })
    }
    /// Does it keep the mouse from the window behind it?
    pub fn modal(&self) -> bool {
        true
    }
}

/// A window in the middle with a title. `None` = closed by Escape, its button or a click outside.
fn frame<R>(ui: &Ui, id: &str, title: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let screen = ui.ctx().content_rect();
    let width = width.min(screen.width() - 40.0);
    let mut close = false;
    let m = egui::Modal::new(Id::unique(("genga-dialog", id))).backdrop_color(Color32::from_black_alpha(90)).frame(egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(14, 10)).corner_radius(8.0)).show(ui.ctx(), |ui| {
        ui.set_width(width);
        ui.set_max_height(screen.height() - 60.0);
        let (_, r) = ui.allocate_space(vec2(width, 24.0));
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, title, theme::bold(14.0), Color32::WHITE);
        close = fields::icon_at(ui, Id::unique(("genga-dialog-close", id)), Rect::from_min_size(pos2(r.right() - 22.0, r.top() + 1.0), vec2(22.0, 22.0)), Icon::Close, "Close", false).clicked();
        ui.add_space(6.0);
        add(ui)
    });
    // a click outside while a text field is open only ends the typing
    (!close && !m.should_close()).then_some(m.inner)
}
/// Buttons at the bottom right; the last one is the main one. Returns the index that was pressed.
pub fn buttons(ui: &mut Ui, labels: &[&str], enabled: bool) -> Option<usize> {
    ui.add_space(8.0);
    let mut out = None;
    let widths: Vec<f32> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), theme::font(), theme::TEXT).size().x.max(50.0) + 28.0).collect();
    let (id, r) = ui.allocate_space(vec2(ui.available_width(), 26.0));
    let mut x = r.right() - widths.iter().map(|w| w + 6.0).sum::<f32>() + 6.0;
    for (i, l) in labels.iter().enumerate() {
        let b = Rect::from_min_size(pos2(x, r.top()), vec2(widths[i], r.height()));
        x += widths[i] + 6.0;
        let main = i + 1 == labels.len();
        ui.add_enabled_ui(enabled || !main, |ui| {
            if fields::button_at(ui, id.with(i), b, None, l, main, theme::ROUND.into()).clicked() {
                out = Some(i);
            }
        });
    }
    out
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(mut d) = app.dialog.take() else { return };
    let enter = !egui::Popup::is_any_open(ui.ctx());
    let enter = |ui: &Ui| enter && ui.input(|i| i.key_pressed(Key::Enter));
    let keep = match &mut d {
        Dialog::Search(s) => {
            let screen = ui.ctx().content_rect();
            let area = egui::Area::new(Id::unique("genga-search")).anchor(Align2::CENTER_TOP, vec2(0.0, (screen.height() * 0.14).round()));
            let m = egui::Modal::new(Id::unique("genga-search-modal")).area(area.order(egui::Order::Foreground)).backdrop_color(Color32::TRANSPARENT).show(ui.ctx(), |ui| s.show(ui, app));
            m.inner && !m.should_close()
        }
        Dialog::Form(f) => {
            let mut done = false;
            let r = frame(ui, "form", &f.title(), 420.0, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(f.def.doc.split("\n\n").next().unwrap_or("")).color(theme::TEXT_DIM)).wrap());
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(ui.ctx().content_rect().height() - 220.0).show(ui, |ui| f.fields(ui, app));
                let ready = f.missing().is_empty();
                let b = buttons(ui, &["Cancel", "Run"], ready);
                let go = b == Some(1) || ready && !fields::is_typing(ui.ctx()) && enter(ui);
                if go {
                    match app.session.call(f.def.name, f.params()) {
                        Ok(r) => {
                            app.note(f.def.name, f.params(), "You", None);
                            r.warnings.into_iter().for_each(|w| app.say(app::MessageKind::Warning, w));
                            if f.def.read_only {
                                app.say(app::MessageKind::Info, genga_core::file::compact(&r.result));
                            }
                            app.adjust = Form::adjust(&app.session);
                            done = true;
                        }
                        // the form stays, so that the value can be corrected
                        Err(e) => f.error = Some(e.to_string()),
                    }
                }
                b != Some(0)
            });
            r == Some(true) && !done
        }
        Dialog::Files(b) => {
            let title = b.title();
            let size = ui.ctx().content_rect().size();
            let r = frame(ui, "files", title, (size.x - 80.0).min(960.0), |ui| b.show(ui, app));
            r == Some(true)
        }
        Dialog::Preferences(p) => frame(ui, "preferences", "Preferences", 460.0, |ui| p.show(ui, app)).is_some(),
        Dialog::Shortcuts(s) => frame(ui, "shortcuts", "Keyboard Shortcuts", 620.0, |ui| s.show(ui, app)).is_some() || s.set.is_some(),
        Dialog::Agent => frame(ui, "agent", "Connect an AI Agent", 600.0, |ui| agent::connect_page(ui, app)).is_some(),
        Dialog::About => frame(ui, "about", concat!("About ", product!()), 380.0, |ui| {
            ui.label(format!("{NAME} {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(4.0);
            widgets::note(ui, "Game assets from pictures, modeling, materials, animation and rendering in one program, for people and for AI agents.");
            ui.add_space(6.0);
            ui.label(format!("Graphics: {}", app.worker.device().unwrap_or("not used yet".into())));
            ui.label(format!("{} operators, {} commands", genga_ops::registry().iter().count(), app.keymap.iter().count()));
        })
        .is_some(),
        Dialog::Rename(n) => {
            let mut done = false;
            let r = frame(ui, "rename", &n.inside.as_ref().map_or(format!("Rename {}", n.kind.label()), |_| "Rename".into()), 320.0, |ui| {
                let (id, r) = ui.allocate_space(vec2(ui.available_width(), 26.0));
                fields::well(ui, r, theme::FIELD);
                let e = ui.put(fields::line(ui, r), egui::TextEdit::singleline(&mut n.new).id(id).frame(egui::Frame::NONE.inner_margin(vec2(8.0, 0.0)))).accessible_name("Name");
                if std::mem::take(&mut n.fresh) {
                    e.request_focus();
                    fields::select_all(ui.ctx(), id, &n.new);
                }
                let ok = !n.new.trim().is_empty();
                let b = buttons(ui, &["Cancel", "Rename"], ok);
                done = b == Some(1) || ok && enter(ui);
                b != Some(0)
            });
            if done && n.new.trim() != n.old {
                match &n.inside {
                    Some((block, path)) => {
                        app.set_prop(Target { kind: n.kind, name: block }, path, json!(n.new.trim()), "Rename");
                        app.finish_edit();
                    }
                    None => app.rename(n.kind, &n.old, n.new.trim()),
                }
            }
            r == Some(true) && !done
        }
        Dialog::Driver(e) => {
            let title = format!("Driver: {}", e.path);
            frame(ui, "driver", &title, 460.0, |ui| e.show(ui, app)) == Some(true)
        }
        Dialog::Unsaved(then) => {
            let name = menus::title(app).trim_end_matches(" •").to_string();
            let r = frame(ui, "unsaved", "Save changes before closing?", 380.0, |ui| {
                widgets::note(ui, &format!("{name} has changes that are not saved yet."));
                buttons(ui, &["Don't Save", "Cancel", "Save"], true).or(enter(ui).then_some(2))
            });
            match r {
                None | Some(Some(1)) => false,
                Some(None) => true,
                Some(Some(b)) => {
                    let then = std::mem::replace(then, Then::Nothing);
                    if b == 0 {
                        app.go_on(then);
                    } else {
                        app.save_then(then);
                    }
                    false
                }
            }
        }
        Dialog::Recover(list) => {
            let r = frame(ui, "recover", "Recover unsaved work?", 480.0, |ui| {
                widgets::note(ui, concat!(product!(), " was closed without saving. These copies were kept:"));
                ui.add_space(6.0);
                let mut pick = None;
                for (i, l) in list.iter().enumerate() {
                    if widgets::wide_button(ui, Some(Icon::File), &l.label).clicked() {
                        pick = Some(i);
                    }
                }
                (pick, buttons(ui, &["Delete Copies", "Later"], true))
            });
            match r {
                None | Some((_, Some(1))) => false,
                Some((Some(i), _)) => {
                    app.recover(list.remove(i));
                    false
                }
                Some((_, Some(0))) => {
                    list.iter().for_each(|l| l.remove());
                    false
                }
                _ => true,
            }
        }
    };
    if keep && app.dialog.is_none() {
        app.dialog = Some(d);
    }
}

impl Preferences {
    fn show(&mut self, ui: &mut Ui, app: &mut App) {
        ui.spacing_mut().item_spacing.y = 4.0;
        let before = serde_json::to_string(&app.prefs).unwrap_or_default();
        let id = Id::unique("genga-prefs");
        let percent = meta::Spec::parse("0.5..3 /0.005 %", "");
        widgets::section(ui, "Interface", true, |ui| {
            let s = widgets::row(ui, "Size", |ui, r| fields::number(ui, id.with("scale"), r, app.prefs.scale as f64, &fields::Number::new("Interface Size", &percent)));
            if let Some(v) = s.value.filter(|_| !s.response.dragged()) {
                app.set_scale(v as f32);
            } else if let Some(v) = s.value {
                // the size changes when the mouse is let go: else the field runs away from it
                app.prefs.scale = v as f32;
            }
            if s.response.drag_stopped() {
                app.set_scale(app.prefs.scale);
            }
            for (label, v) in [("Tooltips", &mut app.prefs.tooltips), ("Adjust box after an operation", &mut app.prefs.adjust_box), ("Play sound", &mut app.prefs.sound), ("Hear the sound while dragging the time", &mut app.prefs.scrub)] {
                widgets::row(ui, "", |ui, r| if fields::check_at(ui, id.with(label), r, *v, label, None).clicked() { *v = !*v });
            }
            theme::tooltips(ui.ctx(), app.prefs.tooltips);
        });
        ui.add_space(4.0);
        widgets::section(ui, "Files", true, |ui| {
            let minutes = meta::Spec::parse("0..120 /0.05 .1", "");
            if let Some(v) = widgets::row(ui, "Autosave Every", |ui, r| fields::number(ui, id.with("autosave"), r, app.prefs.autosave_minutes as f64, &fields::Number::new("Autosave Minutes", &minutes))).value {
                app.prefs.autosave_minutes = v as f32;
            }
            widgets::info_row(ui, "", if app.prefs.autosave_minutes > 0.0 { "minutes, into ~/.cache/genga/autosave" } else { "never" });
            widgets::row(ui, "", |ui, r| if fields::check_at(ui, id.with("ask"), r, app.prefs.ask_unsaved, "Ask before closing unsaved work", None).clicked() { app.prefs.ask_unsaved = !app.prefs.ask_unsaved });
        });
        ui.add_space(8.0);
        if widgets::wide_button(ui, None, "Keyboard Shortcuts…").clicked() {
            app.dialog = Some(Dialog::Shortcuts(Default::default()));
        }
        if serde_json::to_string(&app.prefs).unwrap_or_default() != before {
            app.prefs.save();
        }
    }
}

impl Shortcuts {
    fn show(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(id) = self.set {
            // the next key that is pressed
            let hit = ui.input_mut(|i| {
                let k = i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*modifiers, *key)),
                    egui::Event::Copy => Some((Modifiers::COMMAND, Key::C)),
                    egui::Event::Cut => Some((Modifiers::COMMAND, Key::X)),
                    egui::Event::Paste(_) => Some((Modifiers::COMMAND, Key::V)),
                    _ => None,
                });
                i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
                k
            });
            if let Some((m, k)) = hit {
                if k != Key::Escape {
                    let keys = if k == Key::Backspace { String::new() } else { keymap::store((m, k)) };
                    app.prefs.keys.insert(id.into(), keys);
                    app.keys_changed();
                    let c = app.keymap.conflicts(id).iter().map(|c| c.label).collect::<Vec<_>>().join(", ");
                    if !c.is_empty() {
                        app.say(app::MessageKind::Warning, format!("This key is also used by: {c}"));
                    }
                }
                self.set = None;
            }
        }
        let (id, r) = ui.allocate_space(vec2(ui.available_width(), 24.0));
        let s = fields::search(ui, id, r, &mut self.query, "Search name or key");
        if !fields::is_typing(ui.ctx()) && self.set.is_none() {
            s.request_focus();
        }
        ui.add_space(4.0);
        let all: Vec<keymap::Command> = app.keymap.iter().copied().collect();
        let q = self.query.to_lowercase();
        // titles and commands as one list, so that only visible rows are drawn
        let mut rows: Vec<std::result::Result<keymap::Command, &str>> = vec![];
        let mut contexts: Vec<keymap::Ctx> = vec![];
        for c in &all {
            if !contexts.contains(&c.ctx) {
                contexts.push(c.ctx);
            }
        }
        for x in contexts {
            let hits: Vec<_> = all.iter().filter(|c| c.ctx == x && (q.is_empty() || search::score(&q, &[c.label, x.label()]).is_some() || app.keymap.shortcut(c.id).to_lowercase() == q)).collect();
            if !hits.is_empty() {
                rows.push(Err(x.label()));
                rows.extend(hits.into_iter().map(|c| Ok(*c)));
            }
        }
        let h = (ui.ctx().content_rect().height() - 210.0).clamp(120.0, 520.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().max_height(h).auto_shrink(false).show_rows(ui, 23.0, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (rid, r) = ui.allocate_space(vec2(ui.available_width() - 8.0, 23.0));
                let c = match row {
                    Err(t) => {
                        ui.painter().text(r.left_center() + vec2(2.0, 2.0), Align2::LEFT_CENTER, *t, theme::bold(theme::TEXT_SIZE), Color32::WHITE);
                        continue;
                    }
                    Ok(c) => c,
                };
                if ui.rect_contains_pointer(r) {
                    ui.painter().rect_filled(r, theme::ROUND, Color32::from_white_alpha(8));
                }
                if let Some(i) = c.icon {
                    i.paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(14.0, 14.0)), theme::TEXT_DIM);
                }
                ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, c.label, theme::font(), theme::TEXT);
                let changed = app.prefs.keys.contains_key(c.id);
                let keys = app.keymap.keys(c.id).iter().map(|k| keymap::show(*k)).collect::<Vec<_>>().join(",  ");
                let b = Rect::from_min_max(pos2(r.right() - 190.0, r.top() + 1.5), pos2(r.right() - 24.0, r.bottom() - 1.5));
                let waiting = self.set == Some(c.id);
                let text = if waiting { "Press a key…" } else if keys.is_empty() { "—" } else { &keys };
                let resp = ui.interact(b, rid.with("key"), Sense::click());
                let n = format!("Key for {}", c.label);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &n));
                fields::well(ui, b, if waiting { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::FIELD });
                ui.painter().text(b.center(), Align2::CENTER_CENTER, text, theme::font(), if changed { Color32::WHITE } else { theme::TEXT });
                if resp.on_hover_text("Click, then press the new key. Backspace removes it.").clicked() {
                    self.set = Some(c.id);
                }
                if changed && fields::icon_at(ui, rid.with("reset"), Rect::from_min_max(pos2(r.right() - 22.0, r.top()), r.max), Icon::Undo, &format!("Default key for {}", c.label), false).clicked() {
                    app.prefs.keys.shift_remove(c.id);
                    app.keys_changed();
                }
            }
        });
    }
}

impl DriverEdit {
    /// False = done.
    fn show(&mut self, ui: &mut Ui, app: &mut App) -> bool {
        ui.spacing_mut().item_spacing.y = 4.0;
        let id = Id::unique("genga-driver");
        widgets::note(ui, "The value is calculated on every frame. Use frame, the variables below, + - * / and functions such as sin, clamp, lerp, noise.");
        let d = &mut self.driver;
        if let Some(v) = widgets::row(ui, "Expression", |ui, r| fields::text(ui, id.with("e"), r, &d.expression, "Expression", "sin(frame / 10)")).value {
            d.expression = v;
        }
        let mut gone = None;
        for (i, v) in d.variables.iter_mut().enumerate() {
            let vid = id.with(i);
            widgets::section_with(ui, ("driver-var", i), &format!("Variable {}", v.name), None, true, |ui, r| {
                if fields::icon_at(ui, vid.with("x"), Rect::from_min_max(pos2(r.right() - 20.0, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0)), Icon::Close, "Remove Variable", false).clicked() {
                    gone = Some(i);
                }
            }, |ui| {
                if let Some(n) = widgets::row(ui, "Name", |ui, r| fields::text(ui, vid.with("n"), r, &v.name, "Variable Name", "x")).value {
                    v.name = n;
                }
                let kind = Kind::parse(&v.id_type).unwrap_or(Kind::Object);
                if let Some(n) = widgets::row(ui, "Of", |ui, r| widgets::pick_block(ui, app, vid.with("id"), r, kind, None, None, Some(&*v.id).filter(|n| !n.is_empty()), "Variable Owner")) {
                    v.id = n.unwrap_or_default();
                }
                if let Some(n) = widgets::row(ui, "Property", |ui, r| fields::text(ui, vid.with("p"), r, &v.data_path, "Variable Property", "location.x")).value {
                    v.data_path = n;
                }
            });
        }
        if let Some(i) = gone {
            d.variables.remove(i);
        }
        if widgets::button(ui, Some(Icon::Plus), "Add Variable").clicked() {
            let name = ["x", "y", "z", "a", "b", "c"].iter().find(|n| d.variables.iter().all(|v| v.name != **n)).copied().unwrap_or("v");
            d.variables.push(DriverVar { name: name.into(), id_type: Kind::Object.plural().into(), id: String::new(), data_path: "location.x".into(), ..Default::default() });
        }
        match buttons(ui, &["Cancel", "OK"], !d.expression.trim().is_empty()) {
            Some(0) => false,
            Some(_) => {
                app.set_driver(Target { kind: self.kind, name: &self.name }, &self.path, self.index, Some(self.driver.clone()));
                false
            }
            None => true,
        }
    }
}

impl App {
    pub(crate) fn keys_changed(&mut self) {
        self.keymap = keymap::Keymap::new(&self.prefs.keys);
        self.prefs.save();
    }
    /// Rename any datablock.
    pub fn rename(&mut self, kind: Kind, old: &str, new: &str) {
        if kind == Kind::Object {
            self.run("object.rename", json!({ "object": old, "name": new }));
        } else {
            self.run("data.rename", json!({ "kind": kind.plural(), "name": old, "new_name": new }));
        }
    }
}
