//! Playing, scrubbing, the keys of the selection, markers and camera cuts.

use crate::{app::Jump, dialogs::Dialog, fields, icons::Icon, meta::Spec, widgets::{Target, icon_button, icon_toggle, menu, menu_item, menu_line, right, submenu}, *};
use egui::{Color32, Id, Key, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use genga_core::{Action, Doc, Interpolation, Kind, ObjectData};
use std::{collections::HashSet, sync::Arc};

const RULER: f32 = 22.0;
const MARKERS: f32 = 20.0;
const LINE: f32 = 20.0;

/// What the keys of the selection belong to: objects, and the data and materials they use. Without a
/// selection: everything that is animated.
pub fn key_owners(d: &Doc) -> Vec<(Kind, String)> {
    let mut out: Vec<(Kind, String)> = vec![];
    let all = d.selection.objects.is_empty();
    let mut add = |k: Kind, n: &str| {
        let animated = d.animation(k, n).is_ok_and(|a| a.action.is_some());
        if animated && !out.iter().any(|o| o.0 == k && o.1 == n) {
            out.push((k, n.to_string()));
        }
    };
    let names: Vec<&String> = if all { d.objects.keys().collect() } else { d.selection.objects.iter().collect() };
    for n in names {
        let Some(o) = d.objects.get(n) else { continue };
        add(Kind::Object, n);
        let mut mats: Vec<&String> = o.materials.iter().flatten().collect();
        match &o.data {
            ObjectData::Light(l) => add(Kind::Light, l),
            ObjectData::Camera(c) => add(Kind::Camera, c),
            ObjectData::Font(f) => add(Kind::Text, f),
            ObjectData::Curve(c) => add(Kind::Curve, c),
            ObjectData::Mesh(m) => mats.extend(d.meshes.get(m).into_iter().flat_map(|m| m.materials.iter().flatten())),
            _ => {}
        }
        for m in mats {
            add(Kind::Material, m);
        }
    }
    if all {
        d.worlds.keys().for_each(|w| add(Kind::World, w));
        add(Kind::Scene, "");
    }
    out
}

/// A key as it is drawn: whose, and when (in hundredths of a frame).
type Pick = (Kind, String, i64);
fn at(f: f32) -> i64 {
    (f as f64 * 100.0).round() as i64
}
struct Line {
    kind: Kind,
    name: String,
    /// frame, and whether it holds its value until the next one
    keys: Vec<(f32, bool)>,
}
enum Drag {
    Scrub,
    Pan,
    /// in frames and y, with the selection it adds to
    Box { from: egui::Pos2, frame: f32, before: HashSet<Pick> },
    Keys(Move),
    Marker(usize),
    /// drawing the preview range, from this frame
    Range(f32),
}
struct Move {
    /// frame under the mouse at the start
    from: f32,
    actions: Vec<(String, Arc<Action>, HashSet<i64>)>,
    copy: bool,
    by: f32,
    /// started with a key: the mouse moves without a button
    free: bool,
}

pub struct Timeline {
    /// frames at the left and right edge; `None`: the whole range
    view: Option<(f32, f32)>,
    picked: HashSet<Pick>,
    drag: Option<Drag>,
    lines: Vec<Line>,
    made: (u64, u64),
    marker: Option<usize>,
    /// waiting for a drag that sets the preview range
    ask_range: bool,
    start_move: Option<bool>,
    scroll: f32,
    /// clock times of the last pictures while playing
    shown: Vec<(f64, f32)>,
}
impl Default for Timeline {
    fn default() -> Self {
        Timeline { view: None, picked: HashSet::new(), drag: None, lines: vec![], made: (u64::MAX, 0), marker: None, ask_range: false, start_move: None, scroll: 0.0, shown: vec![] }
    }
}

/// A step between numbers of the ruler that leaves `room` pixels.
fn ruler_step(pixels_per_frame: f32, room: f32) -> f32 {
    for s in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0] {
        if s * pixels_per_frame >= room {
            return s;
        }
    }
    10000.0
}
fn diamond(p: &egui::Painter, c: egui::Pos2, r: f32, fill: Color32, hold: bool) {
    let pts = if hold { vec![c + vec2(-r * 0.8, -r * 0.8), c + vec2(r * 0.8, -r * 0.8), c + vec2(r * 0.8, r * 0.8), c + vec2(-r * 0.8, r * 0.8)] } else { vec![c + vec2(0.0, -r), c + vec2(r, 0.0), c + vec2(0.0, r), c + vec2(-r, 0.0)] };
    p.add(egui::Shape::convex_polygon(pts, fill, Stroke::new(1.0, Color32::from_gray(0x14))));
}
/// The keys on `frames` moved (or copied) by `by` frames; others on the way are replaced.
fn moved(a: &Action, frames: &HashSet<i64>, by: f32, copy: bool) -> Action {
    let mut a = a.clone();
    for c in &mut a.fcurves {
        let mut go: Vec<_> = c.keyframes.iter().filter(|k| frames.contains(&at(k.frame))).copied().collect();
        if go.is_empty() {
            continue;
        }
        if !copy {
            c.keyframes.retain(|k| !frames.contains(&at(k.frame)));
        }
        for k in &mut go {
            k.frame += by;
            k.handle_left[0] += by;
            k.handle_right[0] += by;
        }
        c.keyframes.retain(|k| !go.iter().any(|g| (g.frame - k.frame).abs() < 0.01));
        c.keyframes.extend(go);
        c.keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        c.update_handles();
    }
    a
}

impl Timeline {
    fn rebuild(&mut self, app: &App) {
        use std::hash::{Hash, Hasher};
        let d = &app.session.doc;
        let mut h = std::hash::DefaultHasher::new();
        d.selection.objects.iter().for_each(|o| o.hash(&mut h));
        let made = (app.session.revision(), h.finish());
        if made == self.made && !app.editing() {
            return;
        }
        self.made = made;
        self.lines = key_owners(d).into_iter().map(|(kind, name)| {
            let mut keys: Vec<(f32, bool)> = propedit::curves(d, kind, &name).unwrap_or(&[]).iter().flat_map(|c| c.keyframes.iter().map(|k| (k.frame, k.interpolation == Interpolation::Constant))).collect();
            keys.sort_by(|a, b| a.0.total_cmp(&b.0));
            keys.dedup_by(|a, b| {
                let same = (a.0 - b.0).abs() < 0.005;
                b.1 &= a.1 || !same;
                same
            });
            Line { kind, name, keys }
        }).filter(|l| !l.keys.is_empty()).collect();
        let lines = &self.lines;
        if self.drag.is_none() && self.start_move.is_none() {
            self.picked.retain(|p| lines.iter().any(|l| l.kind == p.0 && l.name == p.1 && l.keys.iter().any(|k| at(k.0) == p.2)));
        }
    }
    fn range(&self, app: &App) -> (f32, f32) {
        let s = &app.session.doc.scene;
        let (a, b) = (s.frame_start as f32, s.frame_end as f32);
        let pad = ((b - a) * 0.03).max(1.0);
        self.view.unwrap_or((a - pad, b + pad))
    }
    /// The actions behind the picked keys, as they are now.
    fn actions(&self, app: &App) -> Vec<(String, Arc<Action>, HashSet<i64>)> {
        let d = &app.session.doc;
        let mut out: Vec<(String, Arc<Action>, HashSet<i64>)> = vec![];
        for (k, n, f) in &self.picked {
            let Some(a) = d.animation(*k, n).ok().and_then(|a| a.action.clone()) else { continue };
            match out.iter_mut().find(|o| o.0 == a) {
                Some(o) => drop(o.2.insert(*f)),
                None => {
                    if let Some(x) = d.actions.get(&a) {
                        out.push((a, x.clone(), [*f].into()));
                    }
                }
            }
        }
        out
    }
    fn shift(&mut self, app: &mut App, by: f32) {
        let Some(Drag::Keys(m)) = &mut self.drag else { return };
        if m.by == by {
            return;
        }
        m.by = by;
        let new: Vec<_> = m.actions.iter().map(|(n, a, f)| (n.clone(), moved(a, f, by, m.copy))).collect();
        app.edit(if m.copy { "Duplicate Keys" } else { "Move Keys" }, |d| {
            for (n, a) in new {
                d.actions.insert(n, Arc::new(a));
            }
        });
    }
    fn end_move(&mut self, app: &mut App, keep: bool) {
        let Some(Drag::Keys(m)) = self.drag.take() else { return };
        if keep {
            self.picked = self.picked.drain().map(|(k, n, f)| (k, n, f + at(m.by))).collect();
            app.finish_edit();
        } else {
            app.cancel_edit();
        }
        self.made.0 = u64::MAX;
    }
    /// Change the picked keys.
    fn change(&mut self, app: &mut App, label: &str, f: impl Fn(&mut genga_core::FCurve, &HashSet<i64>)) {
        let a = self.actions(app);
        if a.is_empty() {
            return app.say(app::MessageKind::Info, "Select keys first");
        }
        app.edit(label, |d| {
            for (n, _, frames) in a {
                if let Some(a) = d.actions.get_mut(&n) {
                    for c in &mut Arc::make_mut(a).fcurves {
                        f(c, &frames);
                        c.update_handles();
                    }
                }
            }
        });
        app.finish_edit();
    }
    fn delete(&mut self, app: &mut App) {
        if self.picked.is_empty() {
            if let Some(i) = self.marker.take().filter(|i| *i < app.session.doc.scene.markers.len()) {
                app.edit("Delete Marker", |d| drop(d.scene_mut().markers.remove(i)));
                app.finish_edit();
                return;
            }
        }
        self.change(app, "Delete Keys", |c, f| c.keyframes.retain(|k| !f.contains(&at(k.frame))));
        self.picked.clear();
    }
    fn key_menu(&mut self, ui: &mut Ui, app: &mut App) {
        ui.set_min_width(180.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        widgets::commands(ui, app, &["timeline.key", "timeline.move", "timeline.duplicate", "timeline.delete"]);
        menu_line(ui);
        submenu(ui, Some(Icon::Graph), "Interpolation", |ui| {
            ui.set_min_width(130.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            use Interpolation as I;
            for (l, i) in [("Constant (Hold)", I::Constant), ("Linear", I::Linear), ("Bezier (Smooth)", I::Bezier), ("Bounce", I::Bounce), ("Elastic", I::Elastic), ("Back", I::Back)] {
                if menu_item(ui, None, l, "").clicked() {
                    self.change(app, "Set Interpolation", |c, f| c.keyframes.iter_mut().filter(|k| f.contains(&at(k.frame))).for_each(|k| k.interpolation = i));
                }
            }
        });
        menu_line(ui);
        widgets::commands(ui, app, &["timeline.select_all", "timeline.select_none"]);
    }
    fn marker_menu(&mut self, ui: &mut Ui, app: &mut App, i: Option<usize>) {
        ui.set_min_width(180.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        widgets::commands(ui, app, &["marker.add_here", "marker.bind_camera"]);
        let Some(i) = i.or(self.marker).filter(|i| *i < app.session.doc.scene.markers.len()) else { return };
        menu_line(ui);
        let m = app.session.doc.scene.markers[i].clone();
        if menu_item(ui, Some(Icon::Rename), "Rename Marker…", "").clicked() {
            rename_marker(app, i);
        }
        if menu_item(ui, None, "Jump to Marker", "").clicked() {
            app.set_frame(m.frame);
        }
        if m.camera.is_some() && menu_item(ui, Some(Icon::Unlink), "Remove Camera Cut", "").clicked() {
            app.edit("Remove Camera Cut", |d| d.scene_mut().markers[i].camera = None);
            app.finish_edit();
        }
        if menu_item(ui, Some(Icon::Trash), "Delete Marker", "").clicked() {
            app.edit("Delete Marker", |d| drop(d.scene_mut().markers.remove(i)));
            app.finish_edit();
            self.marker = None;
        }
    }
}
fn rename_marker(app: &mut App, i: usize) {
    let n = app.session.doc.scene.markers[i].name.clone();
    app.dialog = Some(Dialog::rename_item(Target { kind: Kind::Scene, name: "" }, &format!("markers[{i}].name"), &n));
}

impl Editor for Timeline {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        menu(ui, "View", |ui| {
            widgets::commands(ui, app, &["timeline.frame_all", "timeline.frame_selected", "-", "timeline.preview_range", "timeline.clear_preview", "timeline.set_start", "timeline.set_end"]);
        });
        menu(ui, "Key", |ui| self.key_menu(ui, app));
        menu(ui, "Marker", |ui| self.marker_menu(ui, app, None));
        ui.add_space(8.0);
        let auto = app.session.doc.scene.tool.use_keyframe_insert_auto;
        let (id, r) = ui.allocate_space(vec2(22.0, theme::ROW));
        let b = fields::icon_at(ui, id, r, Icon::Record, "Auto Keying: every change sets a key", auto);
        if auto {
            Icon::Record.paint(ui.painter(), Rect::from_center_size(r.center(), vec2(16.0, 16.0)), theme::ERROR);
        }
        if b.clicked() {
            // a switch of the window, not a step to undo
            app.session.doc.scene_mut().tool.use_keyframe_insert_auto = !auto;
        }
        ui.add_space(4.0);
        for (i, tip, what) in [(Icon::First, "Jump to Start", Jump::First), (Icon::PrevKey, "Previous Keyframe", Jump::Key(-1))] {
            if icon_button(ui, i, tip).clicked() {
                app.jump(what);
            }
        }
        let now = app.playing.map(|p| p.backwards);
        if icon_toggle(ui, if now == Some(true) { Icon::Pause } else { Icon::PlayBack }, "Play Backwards", now == Some(true)).clicked() {
            app.play_reverse();
        }
        if icon_toggle(ui, if now == Some(false) { Icon::Pause } else { Icon::Play }, if now == Some(false) { "Pause" } else { "Play" }, now == Some(false)).clicked() {
            app.play(now.is_none());
        }
        for (i, tip, what) in [(Icon::NextKey, "Next Keyframe", Jump::Key(1)), (Icon::Last, "Jump to End", Jump::Last)] {
            if icon_button(ui, i, tip).clicked() {
                app.jump(what);
            }
        }
        if !app.session.doc.scene.strips.is_empty() && icon_toggle(ui, Icon::Sound, "Play Sound", app.prefs.sound).clicked() {
            app.prefs.sound = !app.prefs.sound;
            app.prefs.save();
        }
        // how fast it really plays
        let fps = app.session.doc.scene.fps;
        if app.playing.is_some() {
            let (t, f) = (ui.input(|i| i.time), app.session.doc.scene.frame_current);
            if self.shown.last().is_none_or(|l| l.1 != f) {
                self.shown.push((t, f));
            }
            self.shown.retain(|s| t - s.0 < 1.0);
            if let (Some(a), true) = (self.shown.first(), self.shown.len() > 4) {
                let real = (self.shown.len() - 1) as f64 / (t - a.0).max(0.01);
                let slow = real < fps as f64 * 0.95;
                let text = if slow { format!("{real:.0} of {fps} fps") } else { format!("{fps} fps") };
                ui.label(egui::RichText::new(text).color(if slow { theme::WARNING } else { theme::TEXT_DIM })).on_hover_text("Pictures shown per second. Frames are left out so that the time is right.");
            }
        } else {
            self.shown.clear();
        }
        right(ui, |ui| {
            let spec = Spec::default();
            let field = |ui: &mut Ui, name: &str, label: &str, v: f64, w: f32| {
                let (id, r) = ui.allocate_space(vec2(w, theme::ROW));
                fields::number(ui, id, r, v, &fields::Number { whole: true, label, ..fields::Number::new(name, &spec) }).value
            };
            let (now, a, b) = {
                let s = &app.session.doc.scene;
                (s.frame_current as f64, s.frame_start as f64, s.frame_end as f64)
            };
            if let Some(v) = field(ui, "Current Frame", "", now, 62.0) {
                app.set_frame(v as f32);
            }
            ui.add_space(4.0);
            if let Some(v) = field(ui, "Start Frame", "Start", a, 82.0) {
                app.edit("Change Frame Range", |d| {
                    let s = d.scene_mut();
                    s.frame_start = v.max(0.0) as _;
                    s.frame_end = s.frame_end.max(s.frame_start);
                });
            }
            if let Some(v) = field(ui, "End Frame", "End", b, 82.0) {
                app.edit("Change Frame Range", |d| {
                    let s = d.scene_mut();
                    s.frame_end = v.max(0.0) as _;
                    s.frame_start = s.frame_start.min(s.frame_end);
                });
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        self.rebuild(app);
        let all = ui.max_rect();
        let p = ui.painter().clone();
        let has_markers = !app.session.doc.scene.markers.is_empty();
        let (ruler, rest) = all.split_top_bottom_at_y(all.top() + RULER);
        let (body, foot) = if has_markers && rest.height() > MARKERS + 9.0 { rest.split_top_bottom_at_y(rest.bottom() - MARKERS) } else { (rest, rest.with_min_y(rest.bottom())) };
        let (mut a, mut b) = self.range(app);

        // ---- zoom and pan
        let main = ui.interact(all, Id::unique(("timeline", app.area)), Sense::click_and_drag());
        main.widget_info(|| WidgetInfo::labeled(Role::Pane, true, "Timeline"));
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|m| all.contains(*m));
        let (wheel, pinch, m) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
        if let Some(at) = mouse.filter(|_| main.hovered() || main.dragged()) {
            let per = (b - a) / all.width();
            let under = a + (at.x - all.left()) * per;
            let many = self.lines.len() as f32 * LINE + LINE > body.height();
            if pinch != 1.0 || wheel.y != 0.0 && !m.shift && !m.command {
                let k = (1.0 / pinch) * (-wheel.y * 0.004).exp();
                let k = k.clamp(2.0 / (b - a), 200000.0 / (b - a));
                (a, b) = (under + (a - under) * k, under + (b - under) * k);
                self.view = Some((a, b));
            } else if wheel.x != 0.0 || wheel.y != 0.0 && m.command {
                let dx = (wheel.x + if m.command { wheel.y } else { 0.0 }) * per;
                (a, b) = (a - dx, b - dx);
                self.view = Some((a, b));
            } else if wheel.y != 0.0 && many {
                self.scroll = (self.scroll - wheel.y).max(0.0);
            }
        }
        if main.dragged_by(egui::PointerButton::Middle) {
            let d = ui.input(|i| i.pointer.delta().x) * (b - a) / all.width();
            (a, b) = (a - d, b - d);
            self.view = Some((a, b));
        }
        let per = all.width() / (b - a);
        let x_of = |f: f32| all.left() + (f - a) * per;
        let f_of = |x: f32| a + (x - all.left()) / per;

        // ---- backgrounds
        let (s0, s1) = (app.session.doc.scene.frame_start as f32, app.session.doc.scene.frame_end as f32);
        p.rect_filled(all, 0.0, theme::GAP);
        let inside = Rect::from_x_y_ranges(x_of(s0).max(all.left())..=x_of(s1).min(all.right()), body.y_range());
        if inside.width() > 0.0 {
            p.rect_filled(inside, 0.0, Color32::from_gray(0x2b));
        }
        if let Some((x, y)) = app.preview {
            let r = Rect::from_x_y_ranges(x_of(x).max(all.left())..=x_of(y).min(all.right()), all.top()..=body.bottom());
            if r.width() > 0.0 {
                p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0xd0, 0x80, 0x30, 26));
            }
        }
        // ---- ruler and grid
        p.rect_filled(ruler, 0.0, Color32::from_gray(0x22));
        let step = ruler_step(per, 46.0);
        let small = ruler_step(per, 8.0);
        let mut f = (a / small).floor() * small;
        while f <= b {
            let x = x_of(f);
            if (f / step).round() * step == f {
                p.vline(x, body.y_range(), Stroke::new(1.0, Color32::from_black_alpha(70)));
                p.text(pos2(x, ruler.center().y), egui::Align2::CENTER_CENTER, format!("{f:.0}"), egui::FontId::proportional(11.0), if f >= s0 && f <= s1 { Color32::from_gray(0xb8) } else { theme::TEXT_DIM });
            } else {
                p.vline(x, body.y_range(), Stroke::new(1.0, Color32::from_black_alpha(26)));
            }
            f += small;
        }

        // ---- keys
        let lines = self.lines.len();
        // one line for all, and one for each owner when there is room
        let detail = lines > 1 && body.height() > LINE * 2.0;
        let rows = if detail { lines + 1 } else { 1 };
        self.scroll = self.scroll.min((rows as f32 * LINE - body.height()).max(0.0));
        let clip = p.with_clip_rect(body.intersect(ui.clip_rect()));
        let hover = mouse.filter(|m| body.contains(*m) && main.hovered());
        let mut hit: Option<(usize, f32)> = None;
        let first_y = if rows as f32 * LINE < body.height() && !detail { body.center().y } else { body.top() + LINE * 0.5 + 2.0 - self.scroll };
        for row in 0..rows {
            if lines == 0 {
                break;
            }
            let y = first_y + row as f32 * LINE;
            if y < body.top() - LINE || y > body.bottom() + LINE {
                continue;
            }
            if row % 2 == 1 {
                clip.rect_filled(Rect::from_x_y_ranges(body.x_range(), y - LINE / 2.0..=y + LINE / 2.0), 0.0, Color32::from_white_alpha(5));
            }
            let members = if row == 0 { &self.lines[..] } else { &self.lines[row - 1..row] };
            let mut last = f32::MIN;
            for l in members {
                for (f, hold) in &l.keys {
                    let x = x_of(*f);
                    if x < all.left() - 8.0 || x > all.right() + 8.0 {
                        continue;
                    }
                    let on = self.picked.contains(&(l.kind, l.name.clone(), at(*f)));
                    // thousands of keys on one spot are one drawing
                    if (x - last).abs() < 0.5 && !on {
                        continue;
                    }
                    last = x;
                    let near = hover.is_some_and(|h| (h.x - x).abs() < 6.0 && (h.y - y).abs() < 8.0);
                    if near {
                        hit = Some((row, *f));
                    }
                    let c = if on { theme::ACTIVE } else { Color32::from_gray(if near { 0xff } else { 0xc4 }) };
                    diamond(&clip, pos2(x, y), if near { 6.0 } else { 5.0 }, c, *hold);
                }
            }
            if detail {
                let name = if row == 0 { "All" } else { &self.lines[row - 1].name };
                let g = p.layout_no_wrap(name.into(), egui::FontId::proportional(11.0), Color32::from_gray(0xb0));
                let r = Rect::from_min_size(pos2(all.left() + 4.0, y - g.size().y / 2.0), g.size()).expand2(vec2(3.0, 1.0));
                clip.rect_filled(r, 3.0, Color32::from_black_alpha(130));
                clip.galley(r.min + vec2(3.0, 1.0), g, Color32::WHITE);
            }
        }
        if lines == 0 && body.height() > 24.0 && body.width() > 300.0 {
            let t = if app.session.doc.selection.objects.is_empty() { "No animation yet: select an object and press I in the 3D view to set a key" } else { "The selection has no keys: press I in the 3D view to set one" };
            clip.text(pos2(body.center().x, body.center().y), egui::Align2::CENTER_CENTER, t, theme::font(), Color32::from_gray(0x6e));
        }

        // ---- markers
        if foot.height() > 1.0 {
            p.rect_filled(foot, 0.0, Color32::from_gray(0x22));
            let clip = p.with_clip_rect(foot.intersect(ui.clip_rect()));
            let markers = app.session.doc.scene.markers.clone();
            let mut order: Vec<usize> = (0..markers.len()).collect();
            order.sort_by(|a, b| markers[*a].frame.total_cmp(&markers[*b].frame));
            for (n, i) in order.iter().enumerate() {
                let mk = &markers[*i];
                let x = x_of(mk.frame);
                let next = order.get(n + 1).map_or(f32::MAX, |j| x_of(markers[*j].frame));
                let g = p.layout_no_wrap(if mk.name.is_empty() { mk.camera.clone().unwrap_or_default() } else { mk.name.clone() }, egui::FontId::proportional(11.0), Color32::WHITE);
                let w = (18.0 + g.size().x).min(next - x - 2.0).max(12.0);
                let r = Rect::from_min_size(pos2(x - 7.0, foot.top()), vec2(w, foot.height()));
                if !r.intersects(foot) {
                    continue;
                }
                let resp = ui.interact(r.intersect(foot), Id::unique(("marker", app.area, *i)), Sense::click_and_drag());
                let l = format!("Marker {}", mk.name);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &l));
                let c = if self.marker == Some(*i) { theme::ACTIVE } else if resp.hovered() { Color32::WHITE } else { Color32::from_gray(0xc0) };
                if mk.camera.is_some() {
                    Icon::Camera.paint(&clip, Rect::from_center_size(pos2(x, foot.center().y), vec2(13.0, 13.0)), c);
                    p.vline(x, all.top()..=foot.top(), Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x6c, 0xcc, 0x92, 90)));
                } else {
                    clip.add(egui::Shape::convex_polygon(vec![pos2(x, foot.top() + 4.0), pos2(x + 5.0, foot.top() + 13.0), pos2(x - 5.0, foot.top() + 13.0)], c, Stroke::NONE));
                }
                p.with_clip_rect(r.intersect(foot)).galley_with_override_text_color(pos2(x + 9.0, foot.center().y - g.size().y / 2.0), g, c);
                if resp.clicked() {
                    self.marker = Some(*i);
                    self.picked.clear();
                }
                if resp.double_clicked() {
                    rename_marker(app, *i);
                }
                if resp.drag_started() {
                    self.marker = Some(*i);
                    self.drag = Some(Drag::Marker(*i));
                }
                resp.on_hover_text(match &mk.camera {
                    Some(c) => format!("{} on frame {}: cut to {c}", mk.name, mk.frame),
                    None => format!("{} on frame {}", mk.name, mk.frame),
                }).context_menu(|ui| self.marker_menu(ui, app, Some(*i)));
            }
        }

        // ---- the current frame
        let now = app.session.doc.scene.frame_current;
        let x = x_of(now);
        if x > all.left() - 30.0 && x < all.right() + 30.0 {
            p.vline(x, ruler.bottom()..=all.bottom(), Stroke::new(1.5, theme::PLAYHEAD));
            let g = p.layout_no_wrap(if now.fract().abs() < 0.001 { format!("{now:.0}") } else { format!("{now:.2}") }, egui::FontId::proportional(11.0), Color32::WHITE);
            let r = Rect::from_center_size(pos2(x, ruler.center().y), vec2(g.size().x.max(14.0) + 10.0, 17.0));
            p.rect_filled(r, 4.0, theme::PLAYHEAD);
            p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        }

        // ---- mouse
        let pos = ui.input(|i| i.pointer.latest_pos());
        let (down, up, press) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.primary_pressed()));
        let snap = |f: f32| if m.command { f } else { f.round() };
        if let Some(copy) = self.start_move.take() {
            let actions = self.actions(app);
            if actions.is_empty() {
                app.say(app::MessageKind::Info, "Select keys first");
            } else {
                self.drag = Some(Drag::Keys(Move { from: f_of(pos.map_or(all.center().x, |p| p.x)), actions, copy, by: 0.0, free: true }));
            }
        }
        if main.contains_pointer() && press && self.drag.is_none() {
            if let Some(q) = pos {
                if self.ask_range {
                    self.drag = Some(Drag::Range(snap(f_of(q.x))));
                } else if ruler.contains(q) || hit.is_none() && lines == 0 && body.contains(q) {
                    self.drag = Some(Drag::Scrub);
                } else if let Some((row, f)) = hit {
                    let of: Vec<Pick> = if row == 0 { &self.lines[..] } else { &self.lines[row - 1..row] }.iter().filter(|l| l.keys.iter().any(|k| at(k.0) == at(f))).map(|l| (l.kind, l.name.clone(), at(f))).collect();
                    let had = of.iter().all(|p| self.picked.contains(p));
                    if m.shift && had {
                        self.picked.retain(|p| !of.contains(p));
                    } else if !had {
                        if !m.shift {
                            self.picked.clear();
                        }
                        self.picked.extend(of);
                    }
                    self.marker = None;
                    self.drag = Some(Drag::Keys(Move { from: f_of(q.x), actions: self.actions(app), copy: false, by: 0.0, free: false }));
                } else if body.contains(q) {
                    let before = if m.shift { self.picked.clone() } else { HashSet::new() };
                    if !m.shift {
                        self.picked.clear();
                        self.marker = None;
                    }
                    self.drag = Some(Drag::Box { from: q, frame: f_of(q.x), before });
                }
            }
        }
        if main.drag_started_by(egui::PointerButton::Middle) {
            self.drag = Some(Drag::Pan);
        }
        let q = pos.unwrap_or(all.center());
        match &mut self.drag {
            Some(Drag::Scrub) => {
                app.set_frame(snap(f_of(q.x)).max(0.0));
            }
            Some(Drag::Marker(i)) if down => {
                let (i, f) = (*i, snap(f_of(q.x)));
                if app.session.doc.scene.markers.get(i).is_some_and(|m| m.frame != f) {
                    app.edit("Move Marker", |d| d.scene_mut().markers[i].frame = f);
                }
            }
            Some(Drag::Range(from)) => {
                let f = snap(f_of(q.x));
                app.preview = Some((from.min(f).max(0.0), from.max(f)));
                if up {
                    self.ask_range = false;
                    app.preview = app.preview.filter(|p| p.1 > p.0);
                }
            }
            Some(Drag::Box { from, frame, before }) => {
                let r = Rect::from_two_pos(pos2(x_of(*frame), from.y), q);
                p.rect(r, 0.0, Color32::from_white_alpha(14), Stroke::new(1.0, Color32::from_white_alpha(150)), egui::StrokeKind::Inside);
                let (f0, f1) = (f_of(r.left()), f_of(r.right()));
                let mut new = before.clone();
                if r.width() > 2.0 || r.height() > 2.0 {
                    for (i, l) in self.lines.iter().enumerate() {
                        let y = first_y + (i + 1) as f32 * LINE;
                        let touch = |y: f32| y + 5.0 > r.top() && y - 5.0 < r.bottom();
                        if touch(first_y) || detail && touch(y) {
                            new.extend(l.keys.iter().filter(|k| k.0 >= f0 && k.0 <= f1).map(|k| (l.kind, l.name.clone(), at(k.0))));
                        }
                    }
                }
                self.picked = new;
            }
            Some(Drag::Keys(mv)) => {
                let raw = f_of(q.x) - mv.from;
                let by = if m.command { raw } else { raw.round() };
                let (free, now) = (mv.free, mv.by);
                self.shift(app, by);
                p.text(pos2(q.x + 12.0, q.y - 14.0), egui::Align2::LEFT_CENTER, format!("{now:+.0} frames"), theme::font(), Color32::WHITE);
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                let (enter, esc, right) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape), i.pointer.secondary_pressed()));
                if esc || right {
                    self.end_move(app, false);
                } else if if free { press || enter } else { up || !down } {
                    self.end_move(app, true);
                }
            }
            _ => {}
        }
        if up || !down && !matches!(&self.drag, Some(Drag::Keys(_))) && !ui.input(|i| i.pointer.middle_down()) {
            self.drag = self.drag.take().filter(|d| matches!(d, Drag::Keys(_)));
        }
        if self.ask_range && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.ask_range = false;
        }
        if main.hovered() && self.drag.is_none() {
            if self.ask_range {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            } else if hit.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        // the playhead stays in sight
        if app.playing.is_some() && self.view.is_some() && self.drag.is_none() && (now < a || now > b) {
            self.view = Some((now, now + (b - a)));
        }
        main.context_menu(|ui| self.key_menu(ui, app));
    }

    fn command(&mut self, id: &str, app: &mut App) -> bool {
        match id {
            "timeline.frame_all" => self.view = None,
            "timeline.frame_selected" => {
                let f: Vec<f32> = self.picked.iter().map(|p| p.2 as f32 / 100.0).collect();
                let f = if f.is_empty() { self.lines.iter().flat_map(|l| l.keys.iter().map(|k| k.0)).collect() } else { f };
                let (a, b) = f.iter().fold((f32::MAX, f32::MIN), |a, f| (a.0.min(*f), a.1.max(*f)));
                if a <= b {
                    let pad = ((b - a) * 0.08).max(3.0);
                    self.view = Some((a - pad, b + pad));
                }
            }
            "timeline.preview_range" => {
                self.ask_range = true;
                app.say(app::MessageKind::Info, "Drag over the frames that should play");
            }
            "timeline.clear_preview" => app.preview = None,
            "timeline.set_start" | "timeline.set_end" => {
                let f = app.session.doc.scene.frame_current.round().max(0.0);
                app.edit("Change Frame Range", |d| {
                    let s = d.scene_mut();
                    if id == "timeline.set_start" {
                        s.frame_start = f as _;
                        s.frame_end = s.frame_end.max(s.frame_start);
                    } else {
                        s.frame_end = f as _;
                        s.frame_start = s.frame_start.min(s.frame_end);
                    }
                });
                app.finish_edit();
            }
            "timeline.select_all" => self.picked = self.lines.iter().flat_map(|l| l.keys.iter().map(|k| (l.kind, l.name.clone(), at(k.0)))).collect(),
            "timeline.select_none" => {
                self.picked.clear();
                self.marker = None;
            }
            "timeline.move" => self.start_move = Some(false),
            "timeline.duplicate" => self.start_move = Some(true),
            "timeline.delete" => self.delete(app),
            _ => return false,
        }
        true
    }
    fn modal(&self) -> bool {
        matches!(&self.drag, Some(Drag::Keys(m)) if m.free)
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        if self.modal() {
            return vec![("Click", "Confirm".into()), ("Esc", "Cancel".into()), ("Ctrl", "Between Frames".into())];
        }
        if self.ask_range {
            return vec![("Drag", "Preview Range".into()), ("Esc", "Cancel".into())];
        }
        vec![("Drag Ruler", "Scrub".into()), ("Drag Key", "Move".into()), ("Drag", "Box Select".into()), ("Wheel", "Zoom".into()), ("Middle", "Pan".into()), ("Space", "Play".into())]
    }
    fn save(&self) -> Value {
        json!({ "view": self.view })
    }
    fn load(&mut self, v: &Value) {
        self.view = serde_json::from_value(v["view"].clone()).ok().filter(|v: &(f32, f32)| v.1 > v.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_and_replace() {
        let mut a = Action::default();
        for (f, v) in [(1.0, 0.0), (10.0, 5.0), (20.0, 7.0)] {
            a.key("location", f, &[v, 0.0, 0.0], Interpolation::Bezier);
        }
        let frames = |a: &Action| a.fcurves[0].keyframes.iter().map(|k| (k.frame, k.value)).collect::<Vec<_>>();
        // onto another key: that one is replaced
        assert_eq!(frames(&moved(&a, &[at(10.0)].into(), 10.0, false)), [(1.0, 0.0), (20.0, 5.0)]);
        assert_eq!(frames(&moved(&a, &[at(10.0)].into(), -20.0, false)), [(-10.0, 5.0), (1.0, 0.0), (20.0, 7.0)]);
        assert_eq!(frames(&moved(&a, &[at(1.0)].into(), 4.0, true)), [(1.0, 0.0), (5.0, 0.0), (10.0, 5.0), (20.0, 7.0)]);
        assert_eq!((ruler_step(10.0, 46.0), ruler_step(1.0, 46.0)), (5.0, 50.0));
    }
}
