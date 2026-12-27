//! The bars at the top and bottom, messages, and the box that adjusts the last operation.

use crate::{app::MessageKind, fields, icons::Icon, layout::{TUCKED_AWAY, WORKSPACES}, widgets::{commands, menu, menu_item, menu_line, submenu}, *};
use egui::{Align2, Color32, Id, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};

pub const TOP: f32 = 31.0;
pub const STATUS: f32 = 23.0;

/// Menus, workspace tabs, name of the file.
pub fn top_bar(ui: &mut Ui, app: &mut App, r: Rect) {
    ui.painter().rect_filled(r, 0.0, theme::HEADER);
    let mut u = ui.new_child(UiBuilder::new().id_salt("genga-top").max_rect(r.shrink2(vec2(8.0, 3.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    u.spacing_mut().item_spacing = vec2(1.0, 0.0);
    let ui = &mut u;
    menu(ui, "File", |ui| file_menu(ui, app));
    menu(ui, "Edit", |ui| {
        commands(ui, app, &["edit.undo", "edit.redo", "edit.history", "-", "edit.repeat_last", "edit.adjust_last", "-", "app.search", "object.rename", "-", "app.preferences"]);
    });
    menu(ui, "Render", |ui| {
        let busy = app.jobs.running();
        commands(ui, app, &["render.image", "render.animation", "-", "render.view", "render.open_folder"]);
        if busy {
            menu_line(ui);
            commands(ui, app, &["render.cancel"]);
        }
    });
    menu(ui, "Window", |ui| {
        commands(ui, app, &["screen.maximize", "screen.fullscreen", "-", "screen.next_workspace", "screen.previous_workspace", "screen.reset", "-", "screen.bigger", "screen.smaller", "screen.normal"]);
    });
    menu(ui, "Help", |ui| commands(ui, app, &["help.shortcuts", "app.search", "-", "help.agent", "-", "help.about"]));
    ui.add_space(10.0);
    let title = title(app);
    let g = ui.painter().layout_no_wrap(title.clone(), theme::font(), theme::TEXT_DIM);
    let left = ui.cursor().left();
    let room = r.right() - 12.0 - left;
    // the tabs matter more than the name
    let name_w = if room - tabs_width(ui) > 60.0 { (room - tabs_width(ui) - 16.0).min(g.size().x + 4.0) } else { 0.0 };
    tabs(ui, app, Rect::from_min_max(pos2(left, r.top()), pos2(r.right() - 12.0 - name_w, r.bottom())));
    if name_w > 0.0 {
        let c = if app.session.is_dirty() { theme::TEXT } else { theme::TEXT_DIM };
        let g = fields::cut(ui.painter(), &title, theme::font(), c, name_w);
        let nr = Rect::from_center_size(pos2(r.right() - 10.0 - name_w / 2.0, r.center().y), vec2(name_w, r.height()));
        ui.painter().galley(pos2(nr.right() - g.size().x, nr.center().y - g.size().y / 2.0), g, c);
        let resp = ui.interact(nr, Id::unique("genga-file-name"), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title));
        resp.on_hover_text(app.session.doc.path.as_ref().map_or("Not saved yet".into(), |p| p.display().to_string()));
    }
}
/// "scene.genga •": the dot means unsaved changes.
pub fn title(app: &App) -> String {
    let n = app.session.doc.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().to_string());
    if app.session.is_dirty() { format!("{n} •") } else { n }
}
fn tabs_width(ui: &Ui) -> f32 {
    WORKSPACES.iter().filter(|w| !TUCKED_AWAY.contains(w)).map(|w| ui.painter().layout_no_wrap(w.to_string(), theme::font(), theme::TEXT).size().x + 19.0).sum()
}
fn tabs(ui: &mut Ui, app: &mut App, r: Rect) {
    // when there is little room the space between the names goes first, then the last ones into a list
    let full = tabs_width(ui);
    // room for the arrow at the end
    let (full, room) = (full + 22.0, r.width());
    let pad = if full <= room { 18.0 } else { (18.0 - (full - room) / (WORKSPACES.len() - TUCKED_AWAY.len()) as f32).max(9.0) };
    let mut x = r.left();
    let mut hidden = vec![];
    for (i, w) in WORKSPACES.iter().enumerate() {
        let on = i == app.layout.active;
        if TUCKED_AWAY.contains(w) {
            hidden.push(i);
            continue;
        }
        let g = ui.painter().layout_no_wrap(w.to_string(), theme::font(), theme::TEXT);
        let t = Rect::from_min_max(pos2(x, r.top() + 3.0), pos2(x + g.size().x + pad, r.bottom() - 3.0));
        if t.right() > r.right() - 22.0 {
            hidden.push(i);
            continue;
        }
        x = t.right() + 1.0;
        let resp = ui.interact(t, Id::unique(("genga-tab", w)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, *w));
        if on || resp.hovered() || resp.has_focus() {
            let c = if on { theme::WIDGET } else { Color32::from_white_alpha(12) };
            ui.painter().rect_filled(t, theme::ROUND, c);
        }
        ui.painter().galley(t.center() - g.size() / 2.0, g, if on { Color32::WHITE } else { theme::mix(theme::TEXT_DIM, theme::TEXT, 0.6) });
        if resp.clicked() {
            open(app, i);
        }
    }
    if !hidden.is_empty() {
        let b = Rect::from_min_size(pos2(x + 1.0, r.top() + 6.0), vec2(20.0, r.height() - 8.0));
        let resp = fields::icon_at(ui, Id::unique("genga-tabs-more"), b, Icon::Down, "More Workspaces", hidden.contains(&app.layout.active));
        egui::Popup::menu(&resp).show(|ui| {
            for i in hidden {
                if menu_item(ui, (i == app.layout.active).then_some(Icon::Check), WORKSPACES[i], "").clicked() {
                    open(app, i);
                }
            }
        });
    }
}
/// Workspaces for editing also change the mode, as in Blender.
fn open(app: &mut App, i: usize) {
    use genga_core::Mode;
    app.layout.open_workspace(i);
    let d = &app.session.doc;
    let mesh = d.selection.active.as_ref().and_then(|n| d.objects.get(n)).is_some_and(|o| matches!(o.data, genga_core::ObjectData::Mesh(_)));
    let want = match (WORKSPACES[i], mesh) {
        ("Modeling" | "UV", true) => Mode::Edit,
        ("Sculpting", true) => Mode::Sculpt,
        _ => Mode::Object,
    };
    if app.mode() != want && !(want == Mode::Object && app.mode() == Mode::Pose) {
        // like looking at another part of the window: no step in the history, no unsaved change
        let sel = &mut app.session.doc.selection;
        sel.mode = want;
        sel.objects.extend(sel.active.clone());
        app.adjust = None;
        app.egui.request_repaint();
    }
}

fn file_menu(ui: &mut Ui, app: &mut App) {
    ui.set_min_width(230.0);
    submenu(ui, Some(Icon::FileNew), "New", |ui| {
        for (id, label, _) in files::STARTERS {
            if menu_item(ui, None, label, if *id == "general" { "Ctrl+N" } else { "" }).clicked() {
                app.new_file(id);
            }
            if *id == "empty" {
                menu_line(ui);
            }
        }
    });
    commands(ui, app, &["file.open"]);
    let recent = app.prefs.recent.clone();
    ui.add_enabled_ui(!recent.is_empty(), |ui| {
        submenu(ui, None, "Open Recent", |ui| {
            for p in recent.iter().take(14) {
                let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if menu_item(ui, Some(Icon::File), &n, "").on_hover_text(p.display().to_string()).clicked() {
                    app.open_file(p.clone());
                }
            }
        });
    });
    commands(ui, app, &["file.revert", "-", "file.save", "file.save_as", "file.save_copy", "-", "file.append", "file.import", "file.export", "-", "file.pack", "file.purge", "-", "app.quit"]);
}

/// Hints for the mouse and keys, jobs, numbers of the scene, graphics card.
pub fn status_bar(ui: &mut Ui, app: &mut App, r: Rect) {
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, theme::HEADER);
    let dim = theme::TEXT_DIM;
    let small = egui::FontId::proportional(11.0);
    // right: numbers
    let mut x = r.right() - 10.0;
    let right = |text: String, c: Color32, x: &mut f32| {
        let g = p.layout_no_wrap(text, small.clone(), c);
        *x -= g.size().x;
        p.galley(pos2(*x, r.center().y - g.size().y / 2.0), g, c);
        *x -= 14.0;
    };
    let s = app.stats();
    if let Some(d) = &s.device {
        right(d.clone(), dim, &mut x);
    }
    if r.width() > 900.0 {
        right(format!("Memory {}", bytes(s.memory)), dim, &mut x);
    }
    let page = app.layout.workspace() == "Assets";
    // the asset page has the numbers of its asset beside it; those of the whole scene would only confuse there
    if !page {
        right(format!("Triangles {}", count(s.triangles)), dim, &mut x);
        if r.width() > 700.0 {
            right(format!("Vertices {}", count(s.vertices)), dim, &mut x);
        }
        right(format!("Objects {}/{}", s.selected, s.objects), dim, &mut x);
    }
    // before them: jobs
    // the asset page shows the asset that is being made itself, with its own Stop
    let agents = app.agent.jobs.iter().filter(|j| !page || j.asset.is_none()).map(|j| jobs::Info { what: j.what.clone(), done: j.done, agent: Some(j.job) });
    let list: Vec<jobs::Info> = app.jobs.list().into_iter().chain(agents).collect();
    for (i, j) in list.into_iter().enumerate() {
        let w = 210.0;
        let b = Rect::from_min_max(pos2(x - w, r.top() + 3.0), pos2(x, r.bottom() - 3.0));
        x -= w + 12.0;
        let bar = b.with_max_x(b.right() - 20.0);
        p.rect_filled(bar, 3.0, theme::FIELD);
        p.rect_filled(bar.with_max_x(bar.left() + bar.width() * j.done.clamp(0.0, 1.0)), 3.0, theme::ACCENT);
        let g = fields::cut(&p, &format!("{} {:.0} %", j.what, j.done * 100.0), small.clone(), Color32::WHITE, bar.width() - 10.0);
        p.galley(pos2(bar.left() + 6.0, bar.center().y - g.size().y / 2.0), g, Color32::WHITE);
        if fields::icon_at(ui, Id::unique(("genga-job", i)), b.with_min_x(b.right() - 18.0), Icon::Close, if j.agent.is_some() { "Stop" } else { "Stop (Esc)" }, false).clicked() {
            match j.agent {
                Some(n) => app.stop_agent_job(n),
                None => app.cancel_jobs(),
            }
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    // left: what mouse and keys do here
    let hovered = app.layout.hovered;
    let hints = app.layout.area(hovered).map(|a| a.editor.hints(app)).unwrap_or_default();
    let mut at = r.left() + 10.0;
    for (key, what) in hints {
        let k = p.layout_no_wrap(key.into(), small.clone(), theme::TEXT);
        let t = p.layout_no_wrap(what, small.clone(), dim);
        let w = k.size().x + t.size().x + 16.0;
        if at + w > x {
            break;
        }
        let kr = Rect::from_center_size(pos2(at + k.size().x / 2.0 + 4.0, r.center().y), vec2(k.size().x + 8.0, 15.0));
        p.rect(kr, 3.0, theme::WIDGET, Stroke::NONE, egui::StrokeKind::Inside);
        p.galley(kr.center() - k.size() / 2.0, k, theme::TEXT);
        p.galley(pos2(kr.right() + 5.0, r.center().y - t.size().y / 2.0), t, dim);
        at += w + 10.0;
    }
}
/// 1234567 -> "1,234,567"
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
pub fn bytes(n: u64) -> String {
    match n as f64 {
        n if n >= 1e9 => format!("{:.1} GB", n / 1e9),
        n if n >= 1e6 => format!("{:.0} MB", n / 1e6),
        n => format!("{:.0} kB", n / 1e3),
    }
}

/// Newest messages above the status bar, for a few seconds. All stay in the Log.
pub fn toasts(ui: &mut Ui, app: &mut App, r: Rect) {
    let now = std::time::Instant::now();
    let life = |m: &app::Message| match (m.kind, m.action.is_some()) {
        (_, true) => 20.0,
        (MessageKind::Info, _) => 3.5,
        _ => 8.0,
    };
    let mut y = r.bottom() - 10.0;
    let mut gone = None;
    let mut open = None;
    let shown: Vec<usize> = (0..app.messages.len()).rev().take(6).filter(|i| now.duration_since(app.messages[*i].at).as_secs_f32() < life(&app.messages[*i])).collect();
    for i in shown {
        let m = &app.messages[i];
        let left = life(m) - now.duration_since(m.at).as_secs_f32();
        let alpha = (left / 0.4).min(1.0);
        let (icon, c) = match m.kind {
            MessageKind::Info => (Icon::Info, theme::mix(theme::ACCENT, Color32::WHITE, 0.35)),
            MessageKind::Warning => (Icon::Warning, theme::WARNING),
            MessageKind::Error => (Icon::Error, theme::ERROR),
        };
        let area = egui::Area::new(Id::unique(("genga-toast", i))).order(egui::Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(pos2(r.right() - 10.0, y)).show(ui.ctx(), |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::new().fill(theme::MENU).stroke(Stroke::new(1.0, theme::mix(theme::MENU, c, 0.4))).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 7)).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
                ui.set_max_width(440.0);
                ui.horizontal(|ui| {
                    icon.show(ui, 16.0, c);
                    ui.add(egui::Label::new(egui::RichText::new(&m.text).color(theme::TEXT)).wrap());
                    if let Some((b, p)) = &m.action {
                        if widgets::button(ui, Some(Icon::Folder), b).clicked() {
                            open = Some(p.clone());
                        }
                    }
                    if widgets::icon_button(ui, Icon::Close, "Dismiss").clicked() {
                        gone = Some(i);
                    }
                });
            });
        });
        y = area.response.rect.top() - 6.0;
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(if left < 0.45 { 0.016 } else { left - 0.4 }));
    }
    if let Some(m) = gone.and_then(|i| app.messages.get_mut(i)) {
        m.at = now.checked_sub(std::time::Duration::from_secs(60)).unwrap_or(m.at);
    }
    if let Some(p) = open {
        app.open_outside(&p);
    }
}

/// Bottom left of the biggest 3D view: the last operation, folded; open it to change its settings.
pub fn adjust_box(ui: &mut Ui, app: &mut App, areas: &[(u64, Rect)]) {
    let Some(mut form) = app.adjust.take() else { return };
    let v3d = areas.iter().filter(|a| app.layout.area(a.0).is_some_and(|x| x.kind == EditorKind::View3D)).max_by(|a, b| a.1.area().total_cmp(&b.1.area()));
    let Some((id, r)) = v3d.filter(|a| a.1.width() > 260.0 && a.1.height() > 160.0) else {
        app.adjust = Some(form);
        return;
    };
    if app.layout.area(*id).is_some_and(|a| a.editor.modal()) || app.playing.is_some() {
        app.adjust = Some(form);
        return;
    }
    let mut changed = false;
    let w = 280.0f32.min(r.width() - 80.0);
    egui::Area::new(Id::unique("genga-adjust")).order(egui::Order::Middle).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos2(r.left() + 48.0, r.bottom() - 10.0)).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(theme::MENU).corner_radius(6.0).inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
            ui.set_width(w);
            let (rid, h) = ui.allocate_space(vec2(w, 22.0));
            let resp = ui.interact(h, rid, Sense::click());
            let t = form.title();
            let (l, on) = (t.clone(), form.open);
            resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, on, &l));
            (if form.open { Icon::Down } else { Icon::Right }).paint(ui.painter(), Rect::from_center_size(pos2(h.left() + 9.0, h.center().y), vec2(11.0, 11.0)), theme::TEXT_DIM);
            ui.painter().text(pos2(h.left() + 20.0, h.center().y), Align2::LEFT_CENTER, t, theme::font(), if resp.hovered() { Color32::WHITE } else { theme::TEXT });
            if resp.clicked() {
                form.open = !form.open;
            }
            if form.open {
                let most = (r.height() - 90.0).clamp(80.0, 420.0);
                // `min_scrolled_height`: the box grows upwards, the space below it says nothing
                egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).show(ui, |ui| changed = form.fields(ui, app));
                ui.add_space(4.0);
            }
        });
    });
    if changed {
        let p = form.params();
        match app.session.adjust_last(p.clone()) {
            Ok(r) => {
                form.error = None;
                r.warnings.into_iter().for_each(|w| app.say(MessageKind::Warning, w));
                if let Some(e) = app.log.back_mut() {
                    e.params = p;
                }
            }
            Err(e) => form.error = Some(e.to_string()),
        }
        app.egui.request_repaint();
    }
    // undo, a new operation or a dialog replaces it
    if app.adjust.is_none() {
        app.adjust = Some(form);
    }
}
