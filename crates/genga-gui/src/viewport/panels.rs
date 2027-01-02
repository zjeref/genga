//! What lies around and over the picture: header, toolbar, sidebar, texts, guides.

use super::{commands::*, frame::{edited, length_text, number}, sculpt::{is_paint, title}, *};
use crate::{calc::Unit, fields::{self, Number}, icons::Icon as I, meta::Spec, theme, widgets::{self as w, Target}};
use egui::{Align2, Color32, FontId, Sense, Stroke, Ui, pos2};
use genga_geo::sculpt::Kind as BrushKind;
use genga_core::Kind as K;
use std::sync::mpsc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Item,
    Tool,
    View,
}
/// Frame, place, key on it.
type Path = Vec<(f32, Vec3, bool)>;
/// Ways of animated objects through space, worked out on a thread of their own.
#[derive(Default)]
pub struct Paths {
    pub lines: Vec<(String, Path)>,
    key: Option<(u64, Vec<String>)>,
    job: Option<mpsc::Receiver<Vec<(String, Path)>>>,
}

const BAR: f32 = 34.0;
const SIDE: f32 = 236.0;
const TABS: f32 = 20.0;

// ---------------------------------------------------------------- header

pub fn header(v: &mut Viewport, ui: &mut Ui, app: &mut App) {
    if let Some(m) = &v.modal {
        let t = m.text();
        if !t.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t).color(theme::TEXT));
            return;
        }
    }
    let mode = app.session.doc.selection.mode;
    mode_box(v, ui, app);
    let mesh = edited(&app.session.doc).is_some() && mode == Mode::Edit;
    if mesh {
        let now = app.session.doc.scene.tool.mesh_select_mode;
        let (id, r) = ui.allocate_space(v2(72.0, theme::ROW));
        for (k, (icon, tip)) in [(I::Vertex, "Vertices (1)"), (I::Edge, "Edges (2)"), (I::Face, "Faces (3)")].into_iter().enumerate() {
            let c = Rect::from_min_size(pos2(r.left() + 24.0 * k as f32, r.top()), v2(23.0, r.height()));
            let resp = ui.interact(c, id.with(k), Sense::click());
            let bg = if now[k] { theme::ACCENT } else if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET };
            ui.painter().rect_filled(c, fields::ends(k == 0, k == 2), bg);
            icon.paint(ui.painter(), Rect::from_center_size(c.center(), v2(15.0, 15.0)), theme::TEXT);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, now[k], tip));
            if resp.on_hover_text(tip).clicked() {
                let add = ui.input(|i| i.modifiers.shift);
                v.element_mode(app, k, add);
            }
        }
    }
    menus(v, ui, app, mode, mesh);
    ui.add_space(6.0);
    tool_settings(ui, app, mode);
    w::right(ui, |ui| {
        if w::icon_toggle(ui, I::Overlay, "Overlays (Shift+Alt+Z)", v.overlays.on).clicked() {
            v.overlays.on ^= true;
        }
        w::popover(ui, I::Down, "Overlay settings", 372.0, |ui| overlays(v, ui));
        let through = v.see_through();
        if w::icon_toggle(ui, I::XRay, "See through (Alt+Z)", through).clicked() {
            app.command("view3d.xray");
        }
        ui.add_space(4.0);
        let s = v.style.shading;
        if let Some(s) = w::icon_group(ui, s, &[(Shading::Wire, I::Wire, "Wireframe"), (Shading::Solid, I::Solid, "Solid"), (Shading::Material, I::Preview, "Material Preview"), (Shading::Rendered, I::Rendered, "Rendered")]) {
            v.set_shading(s);
        }
        w::popover(ui, I::Down, "Shading settings", 260.0, |ui| shading(v, ui, app));
    });
}
fn mode_box(v: &mut Viewport, ui: &mut Ui, app: &mut App) {
    let now = app.session.doc.selection.mode;
    let (_, label, icon) = MODES.iter().find(|m| m.0 == now).unwrap();
    let (id, r) = ui.allocate_space(v2(126.0, theme::ROW));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, *label));
    fields::drop_box(ui, r, &resp, Some(*icon), label, None);
    let items = v.mode_items(app);
    egui::Popup::menu(&resp).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if items.is_empty() {
            w::menu_title(ui, "Select an object to change the mode");
        }
        for i in items {
            if w::menu_item(ui, if i.on { Some(I::Check) } else { i.icon }, &i.label, "").clicked() {
                v.act(app, &i.act);
            }
        }
    });
}
fn menus(v: &mut Viewport, ui: &mut Ui, app: &mut App, mode: Mode, mesh: bool) {
    w::menu(ui, "View", |ui| {
        let mut check = |ui: &mut Ui, on: bool, label: &str, id: &str| {
            let keys = app.keymap.shortcut(id);
            if w::menu_item(ui, on.then_some(I::Check), label, &keys).clicked() {
                app.command(id);
            }
        };
        check(ui, v.toolbar, "Toolbar", "view3d.toolbar");
        check(ui, v.sidebar, "Sidebar", "view3d.sidebar");
        check(ui, v.lock_camera, "Lock Camera to View", "view3d.lock_camera");
        check(ui, v.orbit_selection, "Orbit Around Selection", "view3d.orbit_selection");
        w::menu_line(ui);
        w::commands(ui, app, &["view3d.frame_all", "view3d.frame_selected", "view3d.local", "-", "view3d.camera", "view3d.camera_to_view", "view3d.camera_active", "-"]);
        w::submenu(ui, None, "Viewpoint", |ui| w::commands(ui, app, &["view3d.front", "view3d.back", "view3d.right", "view3d.left", "view3d.top", "view3d.bottom", "-", "view3d.align_view"]));
        w::submenu(ui, None, "Navigation", |ui| w::commands(ui, app, &["view3d.orbit_left", "view3d.orbit_right", "view3d.orbit_up", "view3d.orbit_down", "view3d.roll_left", "view3d.roll_right", "view3d.opposite", "-", "view3d.fly"]));
        w::commands(ui, app, &["view3d.perspective", "view3d.quad"]);
    });
    if !matches!(mode, Mode::Sculpt | Mode::VertexPaint | Mode::WeightPaint) {
        w::menu(ui, "Select", |ui| {
            w::commands(ui, app, &["view3d.select_all", "view3d.select_none", "view3d.select_invert", "-", "view3d.select_box", "view3d.select_circle", "view3d.select_lasso", "-"]);
            match mode {
                Mode::Edit => w::commands(ui, app, &["mesh.select_linked_all", "mesh.select_more", "mesh.select_less", "mesh.select_similar"]),
                Mode::Object => w::commands(ui, app, &["object.select_grouped", "object.select_linked", "object.select_children"]),
                _ => {}
            }
        });
    }
    if mode == Mode::Object || mode == Mode::Edit {
        let items = v.add_items(app);
        let mut chosen = None;
        w::menu(ui, "Add", |ui| menus::rows(ui, app, &items, &mut chosen));
        if let Some(a) = chosen {
            v.act(app, &a);
        }
    }
    match mode {
        Mode::Object => {
            w::menu(ui, "Object", |ui| {
                w::submenu(ui, None, "Transform", |ui| w::commands(ui, app, &["view3d.move", "view3d.rotate", "view3d.scale", "view3d.trackball", "-", "object.origin_geometry", "object.origin_cursor"]));
                w::submenu(ui, None, "Clear", |ui| w::commands(ui, app, &["object.clear_location", "object.clear_rotation", "object.clear_scale"]));
                w::commands(ui, app, &["object.apply_menu", "object.mirror", "-", "object.duplicate", "object.duplicate_linked", "object.join", "-", "object.parent_menu", "object.unparent", "object.collection_menu", "object.link_menu", "-", "object.shade_smooth", "object.shade_auto", "object.shade_flat", "object.subdivision", "-", "object.hide", "object.hide_others", "object.show", "-", "object.delete"]);
            });
        }
        Mode::Edit if mesh => {
            w::menu(ui, "Mesh", |ui| {
                w::submenu(ui, None, "Transform", |ui| w::commands(ui, app, &["view3d.move", "view3d.rotate", "view3d.scale", "mesh.shrink_fatten"]));
                w::commands(ui, app, &["mesh.extrude_menu", "mesh.duplicate", "mesh.split", "mesh.separate_menu", "-", "mesh.bisect", "mesh.knife", "mesh.merge_menu", "mesh.normals_outside", "-", "mesh.hide", "mesh.hide_others", "mesh.show", "-", "mesh.delete_menu"]);
            });
            for (l, items) in [("Vertex", tools::vertex_items()), ("Edge", tools::edge_items()), ("Face", tools::face_items())] {
                let mut chosen = None;
                w::menu(ui, l, |ui| menus::rows(ui, app, &items, &mut chosen));
                if let Some(a) = chosen {
                    v.act(app, &a);
                }
            }
            w::menu(ui, "UV", |ui| w::commands(ui, app, &["mesh.uv_menu"]));
        }
        Mode::Edit => {
            let l = if matches!(active_data(app), Some(ObjectData::Armature(_))) { "Armature" } else { "Curve" };
            w::menu(ui, l, |ui| w::commands(ui, app, &["mesh.extrude", "mesh.subdivide", "mesh.fill", "mesh.rip", "-", "mesh.hide", "mesh.show", "-", "mesh.delete_menu"]));
        }
        Mode::Pose => {
            w::menu(ui, "Pose", |ui| w::commands(ui, app, &["pose.key", "pose.unkey", "-", "pose.clear_location", "pose.clear_rotation", "pose.clear_scale", "-", "pose.copy", "pose.paste", "pose.paste_flipped"]));
        }
        Mode::Sculpt => {
            w::menu(ui, "Mask", |ui| {
                for (l, what) in [("Clear Mask", "clear"), ("Fill Mask", "fill"), ("Invert Mask", "invert"), ("Smooth Mask", "blur")] {
                    if w::menu_item(ui, None, l, "").clicked() {
                        v.whole_mask(app, what);
                    }
                }
            });
        }
        _ => {}
    }
}
fn active_data(app: &App) -> Option<&ObjectData> {
    let d = &app.session.doc;
    d.selection.active.as_ref().and_then(|n| d.objects.get(n)).map(|o| &o.data)
}
/// Orientation, pivot, snapping, proportional editing.
fn tool_settings(ui: &mut Ui, app: &mut App, mode: Mode) {
    if matches!(mode, Mode::Sculpt | Mode::VertexPaint | Mode::WeightPaint) {
        return;
    }
    let mut t = app.session.doc.scene.tool.clone();
    let old = t.clone();
    if let Some(x) = pick_one(ui, I::Orientation, "Transform Orientation (,)", 84.0, t.transform_orientation, &ORIENTATIONS) {
        t.transform_orientation = x;
    }
    if let Some(x) = pick_one(ui, I::Pivot, "Pivot Point (.)", 0.0, t.transform_pivot_point, &PIVOTS) {
        t.transform_pivot_point = x;
    }
    ui.add_space(2.0);
    if w::icon_toggle(ui, I::Snap, "Snapping (Shift+Tab)", t.use_snap).clicked() {
        t.use_snap ^= true;
    }
    w::popover(ui, I::Down, "Snap to", 170.0, |ui| {
        for (e, l) in SNAPS {
            radio(ui, l, &mut t.snap_element, e);
        }
    });
    if w::icon_toggle(ui, I::Proportional, "Proportional Editing (O)", t.use_proportional_edit).clicked() {
        t.use_proportional_edit ^= true;
    }
    w::popover(ui, I::Down, "Falloff", 170.0, |ui| {
        for (e, l) in FALLOFFS {
            radio(ui, l, &mut t.proportional_falloff, e);
        }
        value(ui, "Size", &mut t.proportional_size, 0.0001..=10_000.0, Unit::Length, 3);
    });
    if t != old {
        app.session.doc.scene_mut().tool = t;
    }
}
const SNAPS: [(SnapElement, &str); 6] = [(SnapElement::Increment, "Increment"), (SnapElement::Grid, "Grid"), (SnapElement::Vertex, "Vertex"), (SnapElement::Edge, "Edge"), (SnapElement::Face, "Face"), (SnapElement::Volume, "Volume")];

/// A button with an icon (and the choice, when there is room) that opens a list.
fn pick_one<T: PartialEq + Copy>(ui: &mut Ui, icon: I, tip: &str, width: f32, now: T, options: &[(T, &str)]) -> Option<T> {
    let label = options.iter().find(|o| o.0 == now).map_or("", |o| o.1);
    let (id, r) = ui.allocate_space(v2(width.max(36.0), theme::ROW));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tip));
    fields::drop_box(ui, r, &resp, Some(icon), if width > 0.0 { label } else { "" }, None);
    let mut out = None;
    egui::Popup::menu(&resp).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        w::menu_title(ui, tip);
        for (v, l) in options {
            if w::menu_item(ui, (*v == now).then_some(I::Check), l, "").clicked() {
                out = Some(*v);
            }
        }
    });
    resp.on_hover_text(format!("{tip}: {label}"));
    out
}

// ---------------------------------------------------------------- small rows for settings of the view

pub(super) fn check(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    let (id, r) = ui.allocate_space(v2(ui.available_width(), theme::ROW));
    let hit = fields::check_at(ui, id, r, *on, label, None).clicked();
    *on ^= hit;
    hit
}
fn radio<T: PartialEq>(ui: &mut Ui, label: &str, now: &mut T, v: T) {
    if w::menu_item(ui, (*now == v).then_some(I::Check), label, "").clicked() {
        *now = v;
    }
}
pub(super) fn value(ui: &mut Ui, label: &str, x: &mut f32, range: std::ops::RangeInclusive<f32>, unit: Unit, decimals: usize) -> bool {
    let (lo, hi) = (*range.start() as f64, *range.end() as f64);
    let spec = Spec { min: lo, max: hi, slider: (hi - lo <= 1000.0 && unit == Unit::None).then_some((lo, hi)), unit, decimals, ..Default::default() };
    let id = ui.scope_id().with(("value", label));
    let new = w::row(ui, label, |ui, r| fields::number(ui, id, r, *x as f64, &Number::new(label, &spec)).value);
    if let Some(n) = new {
        *x = (n as f32).clamp(*range.start(), *range.end());
    }
    new.is_some()
}
fn head(ui: &mut Ui, t: &str) {
    ui.add_space(3.0);
    ui.label(egui::RichText::new(t).font(theme::bold(theme::TEXT_SIZE)).color(theme::TEXT));
}
fn overlays(v: &mut Viewport, ui: &mut Ui) {
    let o = &mut v.overlays;
    ui.columns(2, |c| {
        let u = &mut c[0];
        head(u, "Guides");
        check(u, "Grid Floor", &mut o.floor);
        check(u, "X Axis", &mut o.axis_x);
        check(u, "Y Axis", &mut o.axis_y);
        check(u, "Z Axis", &mut o.axis_z);
        check(u, "Text Info", &mut o.text);
        check(u, "Statistics", &mut o.stats);
        check(u, "3D Cursor", &mut o.cursor);
        head(u, "Camera View");
        check(u, "Thirds", &mut o.thirds);
        check(u, "Center", &mut o.center);
        check(u, "Safe Areas", &mut o.safe_areas);
        value(u, "Outside", &mut o.passepartout, 0.0..=1.0, Unit::None, 2);
        head(u, "Controls");
        check(u, "Gizmos", &mut o.gizmo);
        check(u, "Axis Ball", &mut o.axes_ball);
        let u = &mut c[1];
        head(u, "Objects");
        check(u, "Lights, Cameras, Empties", &mut o.extras);
        check(u, "Relationship Lines", &mut o.relations);
        check(u, "Outline Selected", &mut o.outline);
        check(u, "Origins", &mut o.origins);
        check(u, "All Origins", &mut o.all_origins);
        check(u, "Names", &mut o.names);
        check(u, "Measurements", &mut o.measures);
        check(u, "Motion Paths", &mut o.paths);
        check(u, "Camera Limits", &mut o.camera_limits);
        head(u, "Bones");
        check(u, "Bones", &mut o.bones);
        check(u, "In Front", &mut o.bones_in_front);
        check(u, "Sticks", &mut o.sticks);
        check(u, "Bone Names", &mut o.bone_names);
        head(u, "Geometry");
        check(u, "Wireframe", &mut o.wireframe);
        check(u, "Face Orientation", &mut o.face_orientation);
        check(u, "Normals", &mut o.normals);
    });
}
fn shading(v: &mut Viewport, ui: &mut Ui, app: &mut App) {
    let s = &mut v.style;
    match s.shading {
        Shading::Wire => {
            check(ui, "See Through", &mut s.xray_wire);
        }
        Shading::Solid => {
            head(ui, "Light");
            let mut studio = !s.flat;
            if check(ui, "Studio Light", &mut studio) {
                s.flat = !studio;
            }
            head(ui, "Color");
            for (c, l) in [(SolidColor::Material, "Material"), (SolidColor::Object, "Object"), (SolidColor::Vertex, "Vertex Colors"), (SolidColor::Random, "Random"), (SolidColor::Single, "Single")] {
                radio(ui, l, &mut s.color, c);
            }
            head(ui, "Options");
            check(ui, "Contact Shading", &mut s.contact);
            check(ui, "Shadow", &mut s.shadow);
            check(ui, "Cavity", &mut s.cavity);
            if s.cavity {
                value(ui, "Ridge", &mut s.ridge, 0.0..=2.5, Unit::None, 2);
                value(ui, "Valley", &mut s.valley, 0.0..=2.5, Unit::None, 2);
            }
            check(ui, "Object Outline", &mut s.object_outline);
            check(ui, "X-Ray", &mut s.xray);
            if s.xray {
                value(ui, "Alpha", &mut s.xray_alpha, 0.05..=1.0, Unit::None, 2);
            }
        }
        Shading::Material => {
            head(ui, "Lighting");
            check(ui, "Scene Lights", &mut s.scene_lights);
            check(ui, "Scene World", &mut s.scene_world);
            check(ui, "Contact Shading", &mut s.contact);
        }
        Shading::Rendered => {
            let r = &app.session.doc.scene.render;
            w::info_row(ui, "Engine", &format!("{:?}", r.engine));
            let mut n = r.preview_samples as f32;
            if value(ui, "Samples", &mut n, 1.0..=4096.0, Unit::None, 0) {
                app.session.doc.scene_mut().render.preview_samples = n as u32;
            }
            if let Some(d) = app.worker.device() {
                w::info_row(ui, "Device", &d);
            }
        }
    }
}

// ---------------------------------------------------------------- toolbar

struct Btn {
    icon: Option<I>,
    tip: &'static str,
    tool: Option<Tool>,
    brush: Option<BrushKind>,
}
fn tools_of(app: &App) -> Vec<Vec<Btn>> {
    let t = |icon, tip, tool| Btn { icon: Some(icon), tip, tool: Some(tool), brush: None };
    let b = |tip, k| Btn { icon: None, tip, tool: None, brush: Some(k) };
    let mode = app.session.doc.selection.mode;
    if mode == Mode::Sculpt {
        use BrushKind as B;
        return vec![
            vec![b("Draw (V)", B::Draw), b("Clay (C)", B::Clay), b("Clay Strips", B::ClayStrips), b("Layer", B::Layer), b("Inflate (I)", B::Inflate), b("Crease (Shift+C)", B::Crease)],
            vec![b("Smooth (S)", B::Smooth), b("Flatten", B::Flatten), b("Fill", B::Fill), b("Scrape", B::Scrape), b("Pinch", B::Pinch)],
            vec![b("Grab (G)", B::Grab), b("Snake Hook", B::SnakeHook), b("Nudge", B::Nudge)],
            vec![b("Mask (M)", B::Mask)],
        ];
    }
    if is_paint(mode) {
        return vec![];
    }
    let mut v = vec![
        vec![t(I::SelectBox, "Select Box (B)", Tool::Select), t(I::SelectCircle, "Select Circle (C)", Tool::Circle), t(I::SelectLasso, "Select Lasso", Tool::Lasso), t(I::Cursor, "Cursor", Tool::Cursor)],
        vec![t(I::Move, "Move (G)", Tool::Move), t(I::Rotate, "Rotate (R)", Tool::Rotate), t(I::Scale, "Scale (S)", Tool::Scale), t(I::Transform, "Transform", Tool::Transform)],
        vec![t(I::Measure, "Measure", Tool::Measure)],
    ];
    if mode == Mode::Edit {
        if edited(&app.session.doc).is_some() {
            v.push(vec![t(I::Extrude, "Extrude (E)", Tool::Extrude), t(I::Inset, "Inset Faces (I)", Tool::Inset), t(I::Bevel, "Bevel (Ctrl+B)", Tool::Bevel), t(I::LoopCut, "Loop Cut (Ctrl+R)", Tool::LoopCut), t(I::Knife, "Knife (K)", Tool::Knife), t(I::SplitV, "Bisect", Tool::Bisect)]);
        } else {
            v.push(vec![t(I::Extrude, "Extrude (E)", Tool::Extrude)]);
        }
    }
    v
}

impl Viewport {
    /// Is this place of the view free, not under a panel or button?
    pub(super) fn free(&self, p: Pos2) -> bool {
        !self.blocked.iter().any(|b| b.contains(p))
    }
    /// Toolbar, sidebar and axis ball, drawn over the picture.
    pub(super) fn panels(&mut self, ui: &mut Ui, app: &mut App, now: f64) {
        self.blocked.clear();
        self.motion_paths(app);
        let area = self.area;
        let side = if self.sidebar { SIDE.min(area.width() - 40.0).max(0.0) } else { 0.0 };
        if self.toolbar {
            self.tool_bar(ui, app);
        }
        if side > 0.0 {
            self.side_bar(ui, app, Rect::from_min_max(pos2(area.right() - side, area.top()), area.max));
        }
        if self.overlays.axes_ball && area.width() > 260.0 && area.height() > 200.0 {
            let rects = self.view_rects(area);
            for (k, r) in rects.iter().enumerate() {
                let right = r.right() - if r.right() >= area.right() - 1.0 { side } else { 0.0 };
                if right - r.left() > 250.0 {
                    self.axes_ball(ui, app, k, pos2(right, r.top()), now);
                }
            }
        }
        if self.overlays.on && self.overlays.stats {
            self.statistics(ui, app);
        }
    }
    fn tool_bar(&mut self, ui: &mut Ui, app: &mut App) {
        let groups = tools_of(app);
        let n: usize = groups.iter().map(|g| g.len()).sum();
        if n == 0 {
            return;
        }
        let room = self.area.height() - 12.0;
        // two columns when one does not fit
        let full = n as f32 * 29.0 + groups.len() as f32 * 6.0;
        let cols = if full > room { 2 } else { 1 };
        let (x0, mut y) = (self.area.left() + 5.0, self.area.top() + 6.0);
        for g in groups {
            let rows = g.len().div_ceil(cols);
            let back = Rect::from_min_size(pos2(x0, y), v2(29.0 * cols.min(g.len()) as f32, rows as f32 * 29.0));
            if back.bottom() > self.area.bottom() {
                break;
            }
            ui.painter().rect_filled(back, 5.0, Color32::from_rgba_unmultiplied(0x30, 0x30, 0x30, 235));
            self.blocked.push(back);
            for (i, b) in g.iter().enumerate() {
                let r = Rect::from_min_size(pos2(x0 + 29.0 * (i % cols) as f32, y + 29.0 * (i / cols) as f32), v2(29.0, 29.0)).shrink(1.0);
                let on = b.tool.map_or(b.brush == Some(self.brush.kind), |t| t == self.tool);
                let resp = ui.interact(r, ui.scope_id().with(("tool", b.tip)), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, b.tip));
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 4.0, if on { theme::ACCENT } else { theme::WIDGET });
                }
                match (b.icon, b.brush) {
                    (Some(i), _) => i.paint(ui.painter(), r.shrink(5.5), theme::TEXT),
                    (_, Some(k)) => profile(ui.painter(), r.shrink(4.5), k),
                    _ => {}
                }
                if resp.on_hover_text(b.tip).clicked() {
                    match (b.tool, b.brush) {
                        (Some(t), _) => self.tool = t,
                        (_, Some(k)) => self.brush.kind = k,
                        _ => {}
                    }
                    self.touch();
                }
            }
            y = back.bottom() + 6.0;
        }
    }
    fn side_bar(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        self.blocked.push(r);
        // eats clicks beside the fields
        ui.interact(r, ui.scope_id().with("sidebar"), Sense::click_and_drag());
        let body = r.with_max_x(r.right() - TABS);
        let strip = r.with_min_x(r.right() - TABS);
        ui.painter().rect_filled(body, 0.0, theme::PANEL);
        ui.painter().rect_filled(strip, 0.0, theme::WELL);
        let mut y = strip.top() + 4.0;
        for (t, l) in [(Tab::Item, "Item"), (Tab::Tool, "Tool"), (Tab::View, "View")] {
            let g = ui.painter().layout_no_wrap(l.into(), theme::font(), if t == self.tab { theme::TEXT } else { theme::TEXT_DIM });
            let c = Rect::from_min_size(pos2(strip.left(), y), v2(TABS, g.size().x + 18.0));
            let resp = ui.interact(c, ui.scope_id().with(("tab", l)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, t == self.tab, l));
            if t == self.tab {
                ui.painter().rect_filled(c, egui::CornerRadius { ne: 4, se: 4, nw: 0, sw: 0 }, theme::PANEL);
            }
            let at = pos2(c.center().x + g.size().y / 2.0, c.center().y - g.size().x / 2.0);
            ui.painter().add(egui::epaint::TextShape::new(at, g, theme::TEXT).with_angle(std::f32::consts::FRAC_PI_2));
            if resp.clicked() {
                self.tab = t;
            }
            y = c.bottom() + 3.0;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink2(v2(6.0, 4.0))).id_salt("side"), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                match self.tab {
                    Tab::Item => self.item_tab(ui, app),
                    Tab::Tool => self.tool_tab(ui, app),
                    Tab::View => self.view_tab(ui, app),
                }
            });
        });
    }
    fn item_tab(&mut self, ui: &mut Ui, app: &mut App) {
        let sel = &app.session.doc.selection;
        let Some(n) = sel.active.clone() else { return w::note(ui, "Nothing is active. Click an object.") };
        let mode = sel.mode;
        let Some(ob) = app.session.doc.objects.get(&n).cloned() else { return };
        let t = Target { kind: K::Object, name: &n };
        match (&ob.data, mode) {
            (ObjectData::Mesh(_), Mode::Edit) => return self.mesh_tab(ui, app),
            (ObjectData::Armature(data), Mode::Edit) => {
                let Some(b) = app.session.doc.selection.active_bone.clone() else { return w::note(ui, "Click a bone.") };
                let t = Target { kind: K::Armature, name: data };
                w::section(ui, &format!("Bone \"{b}\""), true, |ui| {
                    for (p, l) in [("head", "Head"), ("tail", "Tail"), ("roll", "Roll"), ("use_connect", "Connected"), ("use_deform", "Deforms")] {
                        w::prop(ui, app, t, &format!("bones[\"{b}\"].{p}"), l);
                    }
                });
                return;
            }
            (ObjectData::Armature(_), Mode::Pose) => {
                let Some(b) = app.session.doc.selection.active_bone.clone() else { return w::note(ui, "Click a bone.") };
                let m = ob.pose.bones.get(&b).map_or(RotationMode::Quaternion, |p| p.rotation_mode);
                w::section(ui, &format!("Bone \"{b}\""), true, |ui| {
                    if !ob.pose.bones.contains_key(&b) {
                        w::note(ui, "At rest. Move or rotate it to pose it.");
                        return;
                    }
                    let r = if m == RotationMode::Quaternion { "rotation_quaternion" } else { "rotation_euler" };
                    for (p, l) in [("location", "Location"), (r, "Rotation"), ("rotation_mode", "Mode"), ("scale", "Scale")] {
                        w::prop(ui, app, t, &format!("pose.bones[\"{b}\"].{p}"), l);
                    }
                });
                return;
            }
            (ObjectData::Curve(c), Mode::Edit) => {
                let mut p: Vec<(u32, u32, u8)> = self.curve_picks.iter().filter(|p| p.2 == 0).copied().collect();
                p.sort();
                let Some((s, i, _)) = p.first().copied() else { return w::note(ui, "Select a point.") };
                let t = Target { kind: K::Curve, name: c };
                w::section(ui, "Point", true, |ui| {
                    for (p, l) in [("co", "Location"), ("radius", "Radius"), ("tilt", "Tilt"), ("handle_left_type", "Left Handle"), ("handle_right_type", "Right Handle")] {
                        w::prop(ui, app, t, &format!("splines[{s}].points[{i}].{p}"), l);
                    }
                });
                return;
            }
            _ => {}
        }
        w::section(ui, "Transform", true, |ui| {
            w::prop(ui, app, t, "location", "Location");
            let r = match ob.rotation_mode {
                RotationMode::Quaternion => "rotation_quaternion",
                RotationMode::AxisAngle => "rotation_axis_angle",
                _ => "rotation_euler",
            };
            w::prop(ui, app, t, r, "Rotation");
            w::prop(ui, app, t, "rotation_mode", "Mode");
            w::prop(ui, app, t, "scale", "Scale");
        });
        // size in the object's own axes
        let e = self.prepared.as_ref().and_then(|p| p.scene.objects.get(&n)).and_then(|o| Some((o.render_mesh.as_ref()?.bounds, o.matrix_world)));
        if let Some((b, m)) = e.filter(|e| !e.0.is_empty()) {
            let s = m.to_scale_rotation_translation().0.abs();
            let size = b.size() * s;
            w::section(ui, "Dimensions", true, |ui| {
                for (i, l) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let mut x = size[i];
                    if value(ui, l, &mut x, 0.0..=1e6, Unit::Length, 3) && size[i] > 1e-9 && x > 0.0 {
                        let k = x / size[i];
                        app.edit("Change Dimensions", |d| {
                            if let Ok(o) = d.object_mut(&n) {
                                o.scale[i] *= k;
                            }
                        });
                    }
                }
            });
        }
    }
    /// Middle of the selected vertices, and what the selected edges carry.
    fn mesh_tab(&mut self, ui: &mut Ui, app: &mut App) {
        let Some((name, m)) = edited(&app.session.doc).map(|(n, m)| (n.to_string(), m.clone())) else { return };
        let on: Vec<u32> = genga_geo::select::selection(&m, Domain::Point);
        if on.is_empty() {
            return w::note(ui, "Nothing is selected.");
        }
        let mid = on.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / on.len() as f32;
        let edges = genga_geo::select::selection(&m, Domain::Edge);
        let faces = genga_geo::select::selection(&m, Domain::Face);
        w::section(ui, if on.len() == 1 { "Vertex" } else { "Median" }, true, |ui| {
            for (i, l) in ["X", "Y", "Z"].into_iter().enumerate() {
                let mut x = mid[i];
                if value(ui, l, &mut x, -1e6..=1e6, Unit::Length, 4) {
                    let d = x - mid[i];
                    app.edit("Move Vertices", |doc| {
                        if let Ok(me) = doc.mesh_of_mut(&name) {
                            let mut p = me.positions.to_vec();
                            on.iter().for_each(|v| p[*v as usize][i] += d);
                            genga_geo::edit::set_positions(me, p);
                        }
                    });
                }
            }
        });
        if !edges.is_empty() {
            w::section(ui, "Edges", true, |ui| {
                use genga_geo::edit::Mark;
                let mean = |b: &Buf<f32>| edges.iter().map(|e| b.get(*e as usize).copied().unwrap_or(0.0)).sum::<f32>() / edges.len() as f32;
                for (l, b, k) in [("Crease", &m.edge_crease, Mark::Crease), ("Bevel Weight", &m.edge_bevel_weight, Mark::Bevel)] {
                    let mut x = mean(b);
                    if value(ui, l, &mut x, 0.0..=1.0, Unit::None, 2) {
                        app.edit(l, |doc| {
                            if let Ok(me) = doc.mesh_of_mut(&name) {
                                genga_geo::edit::mark(me, &edges, k, x);
                            }
                        });
                    }
                }
                let long: f32 = edges.iter().map(|e| { let [a, b] = m.edges[*e as usize]; m.positions[a as usize].distance(m.positions[b as usize]) }).sum();
                w::info_row(ui, if edges.len() == 1 { "Length" } else { "Total Length" }, &length_text(long));
            });
        }
        w::section(ui, "Selection", true, |ui| {
            w::info_row(ui, "Vertices", &format!("{} / {}", on.len(), m.vert_count()));
            w::info_row(ui, "Edges", &format!("{} / {}", edges.len(), m.edge_count()));
            w::info_row(ui, "Faces", &format!("{} / {}", faces.len(), m.face_count()));
        });
    }
    fn tool_tab(&mut self, ui: &mut Ui, app: &mut App) {
        let mode = app.session.doc.selection.mode;
        if mode == Mode::Sculpt {
            let t = title(self.brush.kind);
            w::section(ui, &format!("{t} Brush"), true, |ui| {
                let b = &mut self.brush;
                value(ui, "Radius", &mut b.radius, 1.0..=500.0, Unit::None, 0);
                let mut s = b.strength();
                if value(ui, "Strength", &mut s, 0.0..=1.0, Unit::None, 2) {
                    b.set_strength(s);
                }
                value(ui, "Auto-Smooth", &mut b.autosmooth, 0.0..=1.0, Unit::None, 2);
                falloff(ui, &mut b.falloff);
                check(ui, "Front Faces Only", &mut b.front_only);
            });
            self.pattern_section(ui, app);
            w::section(ui, "Symmetry", true, |ui| {
                for (k, l) in ["Mirror X", "Mirror Y", "Mirror Z"].into_iter().enumerate() {
                    check(ui, l, &mut self.brush.symmetry[k]);
                }
            });
            w::section(ui, "Mask", true, |ui| {
                for (l, what) in [("Clear", "clear"), ("Invert", "invert"), ("Smooth", "blur")] {
                    if w::wide_button(ui, None, l).clicked() {
                        self.whole_mask(app, what);
                    }
                }
            });
            self.layer_sections(ui, app);
            return;
        }
        if is_paint(mode) {
            w::section(ui, "Brush", true, |ui| {
                let b = &mut self.brush;
                if mode == Mode::VertexPaint {
                    let palette = || w::palette(&app.session.doc);
                    let id = ui.scope_id().with("paint color");
                    let c = w::row(ui, "Color", |ui, r| fields::color(ui, id, r, [b.color[0], b.color[1], b.color[2], 1.0], false, "Color", None, &palette).value);
                    if let Some(c) = c {
                        b.color = [c[0], c[1], c[2]];
                    }
                } else {
                    value(ui, "Weight", &mut b.weight, 0.0..=1.0, Unit::None, 3);
                }
                value(ui, "Radius", &mut b.paint_radius, 1.0..=500.0, Unit::None, 0);
                value(ui, "Strength", &mut b.paint_strength, 0.0..=1.0, Unit::None, 2);
                falloff(ui, &mut b.falloff);
                check(ui, "Front Faces Only", &mut b.front_only);
            });
            if mode == Mode::WeightPaint {
                let doc = &app.session.doc;
                let groups = doc.selection.active.as_ref().and_then(|n| doc.mesh_of(n).ok()).map(|m| m.vertex_groups.clone()).unwrap_or_default();
                w::section(ui, "Vertex Group", true, |ui| {
                    if groups.is_empty() {
                        w::note(ui, "The first stroke makes a group.");
                    }
                    let now = self.brush.group.clone().filter(|g| groups.contains(g)).or(groups.first().cloned());
                    for g in &groups {
                        if w::menu_item(ui, (now.as_ref() == Some(g)).then_some(I::Check), g, "").clicked() {
                            self.brush.group = Some(g.clone());
                        }
                    }
                });
            }
            return;
        }
        w::section(ui, "Transform", true, |ui| {
            let mut t = app.session.doc.scene.tool.clone();
            let old = t.clone();
            check(ui, "Auto-Key", &mut t.use_keyframe_insert_auto);
            if mode == Mode::Edit {
                check(ui, "Mirror X", &mut t.use_mesh_mirror_x);
            }
            check(ui, "Snap", &mut t.use_snap);
            check(ui, "Align to Surface", &mut self.align_to_normal);
            check(ui, "Proportional", &mut t.use_proportional_edit);
            if t.use_proportional_edit {
                value(ui, "Size", &mut t.proportional_size, 0.0001..=10_000.0, Unit::Length, 3);
            }
            if t != old {
                app.session.doc.scene_mut().tool = t;
            }
        });
        if self.tool == Tool::Measure {
            w::section(ui, "Rulers", true, |ui| {
                for r in &self.rulers {
                    w::info_row(ui, "Length", &length_text(r[0].distance(r[1])));
                }
                if self.rulers.is_empty() {
                    w::note(ui, "Drag in the view to measure. Vertices attract the ends; a click on a ruler removes it.");
                } else if w::wide_button(ui, Some(I::Trash), "Remove All").clicked() {
                    self.rulers.clear();
                }
            });
        }
    }
    fn view_tab(&mut self, ui: &mut Ui, app: &mut App) {
        let k = self.hot.min(self.views.len() - 1);
        w::section(ui, "View", true, |ui| {
            let n = &mut self.views[k].nav;
            value(ui, "Focal Length", &mut n.lens, 1.0..=250.0, Unit::None, 1);
            let mut ortho = n.ortho;
            if check(ui, "Orthographic", &mut ortho) {
                app.command("view3d.perspective");
            }
            let mut local = self.local.is_some();
            if check(ui, "Local View", &mut local) {
                app.command("view3d.local");
            }
            check(ui, "Lock Camera to View", &mut self.lock_camera);
            check(ui, "Orbit Around Selection", &mut self.orbit_selection);
        });
        w::section(ui, "3D Cursor", true, |ui| {
            let mut c = app.session.doc.scene.cursor_location;
            for (i, l) in ["X", "Y", "Z"].into_iter().enumerate() {
                if value(ui, l, &mut c[i], -1e6..=1e6, Unit::Length, 4) {
                    app.edit("Set 3D Cursor", |d| d.scene_mut().cursor_location = c);
                }
            }
        });
        w::section(ui, "Reference Pictures", false, |ui| {
            let images: Vec<String> = app.session.doc.images.keys().cloned().collect();
            if images.is_empty() {
                w::note(ui, "Load a picture first (File, or drop it on the window).");
            }
            for i in images.iter().take(30) {
                if w::menu_item(ui, Some(I::Image), i, "").clicked() {
                    self.add_reference(app, i);
                }
            }
        });
    }
    fn statistics(&self, ui: &Ui, app: &mut App) {
        let mut lines: Vec<(String, String)> = vec![];
        if let Some((_, m)) = edited(&app.session.doc) {
            let n = |b: &Buf<u8>| b.iter().filter(|x| **x != 0).count();
            lines.push(("Vertices".into(), format!("{} / {}", number_of(n(&m.vert_select)), number_of(m.vert_count()))));
            lines.push(("Edges".into(), format!("{} / {}", number_of(n(&m.edge_select)), number_of(m.edge_count()))));
            lines.push(("Faces".into(), format!("{} / {}", number_of(n(&m.face_select)), number_of(m.face_count()))));
        } else {
            let s = app.stats();
            lines.push(("Objects".into(), format!("{} / {}", number_of(s.selected), number_of(s.objects))));
            lines.push(("Vertices".into(), number_of(s.vertices)));
            lines.push(("Triangles".into(), number_of(s.triangles)));
        }
        let left = self.area.left() + if self.toolbar { BAR + 14.0 } else { 12.0 };
        let mut y = self.area.top() + if self.overlays.text { 58.0 } else { 12.0 };
        for (a, b) in lines {
            shadow_text(ui.painter(), pos2(left, y), Align2::LEFT_TOP, &a, theme::font(), Color32::from_gray(0xd8));
            shadow_text(ui.painter(), pos2(left + 70.0, y), Align2::LEFT_TOP, &b, theme::font(), Color32::from_gray(0xd8));
            y += 16.0;
        }
    }

    // ------------------------------------------------------------ over the picture

    /// Texts, guides and handles of one view, drawn flat on top of it.
    pub(super) fn paint_flat(&mut self, app: &App, k: usize, p: &egui::Painter, now: f64) {
        let eye = self.views[k].eye.clone();
        let area = eye.area;
        let (ov, on) = (&self.overlays, self.overlays.on);
        if let Some(f) = eye.frame {
            self.camera_frame(app, p, &eye, f);
        }
        if on {
            for l in &self.views[k].over.labels {
                let a = if l.center { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER };
                shadow_text(p, l.at, a, &l.text, theme::font(), l.color);
            }
        }
        if self.tool == Tool::Measure {
            self.rulers.iter().for_each(|r| tools::paint_ruler(&eye, p, *r));
        }
        if k == self.hot && ov.gizmo && self.modal.is_none() {
            self.paint_gizmo(app, p);
        }
        if let Some(m) = self.modal.as_ref().filter(|_| k == self.hot) {
            m.paint(self, &eye, p);
        }
        if k == self.hot {
            self.paint_brush(p);
        }
        if on && ov.text {
            let left = area.left() + if self.toolbar && area.left() <= self.area.left() { BAR + 14.0 } else { 12.0 };
            let cam = Self::camera_object(app);
            let font = FontId::proportional(12.5);
            let name = self.views[k].goal().name(cam.as_deref());
            let name = if self.local.is_some() { format!("{name} (Local)") } else { name };
            shadow_text(p, pos2(left, area.top() + 9.0), Align2::LEFT_TOP, &name, font.clone(), Color32::from_gray(0xe6));
            shadow_text(p, pos2(left, area.top() + 26.0), Align2::LEFT_TOP, &self.second_line(app), font, Color32::from_gray(0xe6));
            if eye.ortho && eye.frame.is_none() {
                let g = transform::grid_step(&eye, self.views[k].nav.target);
                shadow_text(p, pos2(left, area.top() + 43.0), Align2::LEFT_TOP, &length_text(g), theme::font(), Color32::from_gray(0xb8));
            }
        }
        if self.style.shading == Shading::Rendered && self.views[k].picture.is_none() {
            shadow_text(p, area.center(), Align2::CENTER_CENTER, "Preparing the render…", FontId::proportional(14.0), Color32::from_gray(0xd0));
        }
        if let Some((t, at)) = self.message.clone().filter(|_| k == self.hot) {
            if now - at < 2.5 {
                shadow_text(p, area.center_top() + v2(0.0, 24.0), Align2::CENTER_TOP, &t, FontId::proportional(13.0), Color32::WHITE);
                p.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            } else {
                self.message = None;
            }
        }
    }
    /// "(12) Collection | Cube"
    fn second_line(&self, app: &App) -> String {
        let d = &app.session.doc;
        let f = d.scene.frame_current;
        let mut t = format!("({})", number(f));
        if let Some(n) = d.selection.active.as_ref().filter(|n| d.objects.contains_key(*n)) {
            if let Some((c, _)) = d.collections.iter().find(|c| c.1.objects.contains(n)) {
                t += &format!(" {c} |");
            }
            t += &format!(" {n}");
            if let (Some(b), true) = (&d.selection.active_bone, matches!(d.selection.mode, Mode::Pose | Mode::Edit)) {
                t += &format!(" : {b}");
            }
        }
        t
    }
    /// Camera view: everything outside of the picture is darker, with helping lines inside.
    fn camera_frame(&self, app: &App, p: &egui::Painter, eye: &Eye, f: Rect) {
        let a = eye.area;
        let dark = Color32::from_black_alpha((self.overlays.passepartout.clamp(0.0, 1.0) * 255.0) as u8);
        for r in [Rect::from_min_max(a.min, pos2(a.right(), f.top())), Rect::from_min_max(pos2(a.left(), f.bottom()), a.max), Rect::from_min_max(pos2(a.left(), f.top()), f.left_bottom()), Rect::from_min_max(f.right_top(), pos2(a.right(), f.bottom()))] {
            if r.is_positive() {
                p.rect_filled(r.intersect(a), 0.0, dark);
            }
        }
        if !self.overlays.on {
            return;
        }
        p.rect_stroke(f, 0.0, Stroke::new(1.0, Color32::from_black_alpha(200)), egui::StrokeKind::Outside);
        let cam = Self::camera_object(app);
        let d = &app.session.doc.selection;
        let c = match cam.as_deref() {
            Some(n) if d.active.as_deref() == Some(n) && d.objects.contains(n) => theme::ACTIVE,
            Some(n) if d.objects.contains(n) => theme::SELECTED,
            _ => Color32::from_gray(0x90),
        };
        let line = Stroke::new(1.0, c);
        for (x, y) in [(f.left_top(), f.right_top()), (f.right_top(), f.right_bottom()), (f.right_bottom(), f.left_bottom()), (f.left_bottom(), f.left_top())] {
            p.extend(egui::Shape::dashed_line(&[x, y], line, 4.0, 3.0));
        }
        let guide = Stroke::new(1.0, Color32::from_white_alpha(90));
        if self.overlays.thirds {
            for t in [1.0 / 3.0, 2.0 / 3.0] {
                p.vline(f.left() + f.width() * t, f.y_range(), guide);
                p.hline(f.x_range(), f.top() + f.height() * t, guide);
            }
        }
        if self.overlays.center {
            p.vline(f.center().x, f.y_range(), guide);
            p.hline(f.x_range(), f.center().y, guide);
        }
        if self.overlays.safe_areas {
            for k in [0.93, 0.8] {
                p.rect_stroke(Rect::from_center_size(f.center(), f.size() * k), 4.0, guide, egui::StrokeKind::Middle);
            }
        }
        if let Some(n) = cam {
            shadow_text(p, f.left_bottom() + v2(2.0, 4.0), Align2::LEFT_TOP, &n, theme::font(), Color32::from_gray(0xc0));
        }
    }

    // ------------------------------------------------------------ motion paths

    fn motion_paths(&mut self, app: &App) {
        if let Some(r) = &self.paths.job {
            match r.try_recv() {
                Ok(l) => {
                    (self.paths.lines, self.paths.job) = (l, None);
                    self.touch();
                }
                Err(mpsc::TryRecvError::Disconnected) => self.paths.job = None,
                Err(_) => return,
            }
        }
        if !self.overlays.on || !self.overlays.paths {
            if !self.paths.lines.is_empty() {
                self.paths = Default::default();
                self.touch();
            }
            return;
        }
        if app.editing() || app.playing.is_some() {
            return;
        }
        let doc = &app.session.doc;
        let names: Vec<String> = doc.selection.objects.iter().take(20).cloned().collect();
        let key = (app.session.revision(), names.clone());
        if self.paths.key.as_ref() == Some(&key) {
            return;
        }
        self.paths.key = Some(key);
        let (tx, rx) = mpsc::channel();
        self.paths.job = Some(rx);
        let (doc, ctx) = (doc.clone(), app.egui.clone());
        std::thread::spawn(move || {
            let mut e = genga_eval::Evaluator::new();
            let (a, b) = (doc.scene.frame_start, doc.scene.frame_end);
            let step = ((b - a) / 500).max(1);
            let mut lines: Vec<(String, Path)> = names.iter().map(|n| (n.clone(), vec![])).collect();
            let keys: Vec<Vec<f32>> = names.iter().map(|n| crate::propedit::curves(&doc, K::Object, n).unwrap_or(&[]).iter().flat_map(|c| c.keyframes.iter().map(|k| k.frame)).collect()).collect();
            for f in (a..=b).step_by(step.max(1) as usize) {
                let s = e.eval(&doc, f as f32, genga_eval::Quality::Viewport);
                for (l, k) in lines.iter_mut().zip(&keys) {
                    if let Some(o) = s.objects.get(&l.0) {
                        l.1.push((f as f32, o.matrix_world.translation.into(), k.iter().any(|x| (x - f as f32).abs() < 0.5)));
                    }
                }
            }
            // what stands still has no path
            lines.retain(|l| l.1.iter().any(|p| p.1.distance(l.1[0].1) > 1e-5));
            let _ = tx.send(lines);
            ctx.request_repaint();
        });
    }

    /// What mouse and keys do when no tool is running.
    pub(super) fn idle_hints(&self, app: &App) -> Vec<Hint> {
        let mode = app.session.doc.selection.mode;
        let mut h: Vec<Hint> = match mode {
            Mode::Sculpt => vec![("Left drag", title(self.brush.kind)), ("Ctrl", "Invert".into()), ("Shift", "Smooth".into()), ("F", "Size".into())],
            Mode::VertexPaint | Mode::WeightPaint => vec![("Left drag", "Paint".into()), ("Ctrl", "Erase".into()), ("Shift", "Blur".into()), ("F", "Size".into())],
            _ => vec![(
                "Left mouse",
                match self.tool {
                    Tool::Cursor => "Set 3D Cursor",
                    Tool::Measure => "Measure",
                    Tool::Extrude => "Extrude",
                    Tool::Inset => "Inset",
                    Tool::Bevel => "Bevel",
                    Tool::LoopCut => "Loop Cut",
                    Tool::Knife => "Knife",
                    Tool::Bisect => "Bisect",
                    _ => "Select",
                }
                .into(),
            )],
        };
        h.push(("Middle mouse", "Orbit".into()));
        h.push(("Shift+Middle", "Pan".into()));
        match mode {
            Mode::Object => h.extend([("Shift+A", "Add".into()), ("G R S", "Move, Rotate, Scale".into())]),
            Mode::Edit => h.extend([("Alt+Click", "Loop".into()), ("E", "Extrude".into()), ("Ctrl+R", "Loop Cut".into())]),
            Mode::Pose => h.extend([("R", "Rotate".into()), ("I", "Key".into())]),
            _ => {}
        }
        h
    }
}
fn falloff(ui: &mut Ui, f: &mut Falloff) {
    let options: Vec<(String, String)> = FALLOFFS.iter().map(|(_, l)| (l.to_string(), l.to_string())).collect();
    let now = FALLOFFS.iter().find(|x| x.0 == *f).map_or("", |x| x.1);
    let id = ui.scope_id().with("falloff");
    if let Some(n) = w::row(ui, "Falloff", |ui, r| fields::choice(ui, id, r, now, &options, "Falloff", None).value) {
        *f = FALLOFFS.iter().find(|x| x.1 == n).map_or(*f, |x| x.0);
    }
}
/// 1,234,567
fn number_of(n: usize) -> String {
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
pub(super) fn shadow_text(p: &egui::Painter, at: Pos2, a: Align2, t: &str, font: FontId, c: Color32) {
    let g = p.layout_no_wrap(t.into(), font, c);
    let r = a.anchor_size(at, g.size());
    p.galley_with_override_text_color(r.min + v2(1.0, 1.0), g.clone(), Color32::from_black_alpha(170));
    p.galley(r.min, g, c);
}
/// A brush as a cut through the surface it makes, on a field of 16 by 16.
fn profile(p: &egui::Painter, r: Rect, k: BrushKind) {
    use BrushKind as B;
    let (pts, ground): (&[(f32, f32)], bool) = match k {
        B::Draw => (&[(1.0, 12.0), (4.0, 11.0), (6.0, 6.0), (8.0, 4.0), (10.0, 6.0), (12.0, 11.0), (15.0, 12.0)], true),
        B::Clay => (&[(1.0, 12.0), (3.0, 11.0), (5.0, 7.0), (11.0, 7.0), (13.0, 11.0), (15.0, 12.0)], true),
        B::ClayStrips => (&[(1.0, 12.0), (3.0, 12.0), (3.0, 9.0), (7.0, 9.0), (7.0, 6.0), (13.0, 6.0), (13.0, 12.0), (15.0, 12.0)], true),
        B::Layer => (&[(1.0, 12.0), (4.0, 12.0), (4.0, 8.0), (12.0, 8.0), (12.0, 12.0), (15.0, 12.0)], true),
        B::Inflate => (&[(1.0, 12.0), (5.0, 12.0), (3.0, 9.0), (3.5, 6.0), (6.0, 3.5), (10.0, 3.5), (12.5, 6.0), (13.0, 9.0), (11.0, 12.0), (15.0, 12.0)], false),
        B::Crease => (&[(1.0, 5.0), (5.0, 6.0), (7.0, 9.0), (8.0, 13.0), (9.0, 9.0), (11.0, 6.0), (15.0, 5.0)], false),
        B::Smooth => (&[(1.0, 10.0), (3.0, 8.0), (5.0, 7.5), (7.0, 8.5), (9.0, 9.5), (11.0, 9.5), (13.0, 8.0), (15.0, 7.0)], false),
        B::Flatten => (&[(1.0, 13.0), (4.0, 8.0), (12.0, 8.0), (15.0, 13.0)], true),
        B::Fill => (&[(1.0, 6.0), (4.0, 6.0), (6.0, 9.0), (10.0, 9.0), (12.0, 6.0), (15.0, 6.0)], true),
        B::Scrape => (&[(1.0, 12.0), (3.0, 7.0), (13.0, 5.0), (15.0, 12.0)], true),
        B::Pinch => (&[(1.0, 12.0), (6.0, 11.0), (7.5, 4.0), (8.5, 4.0), (10.0, 11.0), (15.0, 12.0)], false),
        B::Grab => (&[(1.0, 12.0), (5.0, 11.0), (8.0, 5.0), (12.0, 3.0), (13.0, 6.0), (12.0, 11.0), (15.0, 12.0)], true),
        B::SnakeHook => (&[(1.0, 13.0), (4.0, 12.0), (5.0, 7.0), (8.0, 3.5), (12.0, 3.0), (14.0, 5.0), (11.0, 5.5), (9.0, 8.0), (9.0, 12.0), (15.0, 13.0)], false),
        B::Nudge => (&[(2.0, 8.0), (13.0, 8.0), (9.5, 4.5), (13.0, 8.0), (9.5, 11.5)], false),
        B::Mask => (&[(3.0, 8.0), (4.5, 4.5), (8.0, 3.0), (11.5, 4.5), (13.0, 8.0), (11.5, 11.5), (8.0, 13.0), (4.5, 11.5), (3.0, 8.0)], false),
    };
    let at = |(x, y): (f32, f32)| r.min + v2(x, y) * (r.width() / 16.0);
    if ground {
        p.line_segment([at((1.0, 14.0)), at((15.0, 14.0))], Stroke::new(1.0, theme::TEXT_DIM));
    }
    if k == B::Mask {
        p.add(egui::Shape::convex_polygon([(8.0, 3.0), (11.5, 4.5), (13.0, 8.0), (11.5, 11.5), (8.0, 13.0)].map(at).to_vec(), theme::TEXT, Stroke::NONE));
    }
    p.add(egui::Shape::line(pts.iter().map(|q| at(*q)).collect(), Stroke::new(1.5, theme::TEXT)));
}

#[cfg(test)]
mod tests {
    #[test]
    fn thousands() {
        assert_eq!(super::number_of(1234567), "1,234,567");
        assert_eq!(super::number_of(999), "999");
    }
}
