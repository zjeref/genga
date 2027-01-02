//! The 3D view: drawing, looking around, selecting, moving, modelling, sculpting.
//!
//! `mod.rs` holds the state and the order of things in a frame. Drawing: [`frame`] collects what a
//! view shows, [`draw`] groups the meshes, [`gpu`] draws on the graphics card. Doing: a running tool
//! is a [`Modal`]; everything else is a command by id ([`Viewport::command`]).

pub mod commands;
pub mod draw;
pub mod frame;
pub mod gizmo;
pub mod gpu;
pub mod looks;
pub mod menus;
pub mod nav;
pub mod overlay;
pub mod panels;
pub mod parts;
pub mod pick;
pub mod sculpt;
mod relief;
pub mod select;
pub mod tools;
pub mod transform;

use crate::*;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2 as V2, vec2 as v2};
use genga_core::*;
use nav::{Eye, Nav, TURN_SECONDS};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, mpsc, atomic::{AtomicU64, Ordering}},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shading {
    Wire,
    #[default]
    Solid,
    Material,
    Rendered,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolidColor {
    #[default]
    Material,
    Object,
    Random,
    Vertex,
    Single,
}
/// How surfaces look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub shading: Shading,
    pub color: SolidColor,
    /// no light, only colours
    pub flat: bool,
    pub cavity: bool,
    pub ridge: f32,
    pub valley: f32,
    /// soft darkening where things meet
    pub contact: bool,
    pub shadow: bool,
    /// thin dark lines around every object
    pub object_outline: bool,
    pub xray: bool,
    pub xray_alpha: f32,
    /// wireframe mode shows hidden lines too
    pub xray_wire: bool,
    pub scene_lights: bool,
    pub scene_world: bool,
}
impl Default for Style {
    fn default() -> Self {
        Style { shading: Shading::Solid, color: SolidColor::Material, flat: false, cavity: false, ridge: 1.0, valley: 1.0, contact: true, shadow: false, object_outline: true, xray: false, xray_alpha: 0.5, xray_wire: true, scene_lights: false, scene_world: false }
    }
}
/// Everything drawn over the surfaces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlays {
    pub on: bool,
    pub floor: bool,
    pub axis_x: bool,
    pub axis_y: bool,
    pub axis_z: bool,
    pub text: bool,
    pub stats: bool,
    pub cursor: bool,
    /// lights, cameras, empties, force fields
    pub extras: bool,
    pub relations: bool,
    pub outline: bool,
    pub bones: bool,
    pub bones_in_front: bool,
    pub sticks: bool,
    pub bone_names: bool,
    pub paths: bool,
    pub origins: bool,
    pub all_origins: bool,
    pub wireframe: bool,
    pub face_orientation: bool,
    pub normals: bool,
    pub measures: bool,
    pub names: bool,
    pub camera_limits: bool,
    /// camera view: how dark it is outside the picture
    pub passepartout: f32,
    pub thirds: bool,
    pub center: bool,
    pub safe_areas: bool,
    pub gizmo: bool,
    pub axes_ball: bool,
}
impl Default for Overlays {
    fn default() -> Self {
        Overlays {
            on: true, floor: true, axis_x: true, axis_y: true, axis_z: false, text: true, stats: false, cursor: true, extras: true, relations: true, outline: true, bones: true, bones_in_front: false, sticks: false,
            bone_names: false, paths: false, origins: true, all_origins: false, wireframe: false, face_orientation: false, normals: false, measures: false, names: false, camera_limits: true, passepartout: 0.5,
            thirds: false, center: false, safe_areas: false, gizmo: true, axes_ball: true,
        }
    }
}
/// What dragging with the left mouse button does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tool {
    #[default]
    Select,
    Circle,
    Lasso,
    Cursor,
    Move,
    Rotate,
    Scale,
    Transform,
    Measure,
    Extrude,
    Inset,
    Bevel,
    LoopCut,
    Knife,
    Bisect,
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// One picture: a whole view, or a quarter of it in quad view.
pub struct View {
    pub id: u64,
    pub nav: Nav,
    turn: Option<(Nav, Nav, f64)>,
    pub eye: Eye,
    pub frame: Option<Arc<gpu::Frame3d>>,
    key: Option<Key3d>,
    over: overlay::Overlay,
    /// newest rendered picture and its number
    pub picture: Option<(Arc<image::RgbaImage>, u64)>,
    /// what the renderer works on: scene, eye, settings
    asked: Option<(usize, u64, Eye, [u32; 2])>,
    moved: f64,
}
impl View {
    fn new(nav: Nav) -> View {
        let eye = Eye::of(&nav, Rect::from_min_size(Pos2::ZERO, v2(100.0, 100.0)), None, (16, 9), 10.0);
        View { id: NEXT.fetch_add(1, Ordering::Relaxed), nav, turn: None, eye, frame: None, key: None, over: Default::default(), picture: None, asked: None, moved: 0.0 }
    }
    /// Go there in a short, smooth movement.
    pub fn turn_to(&mut self, to: Nav, now: f64) {
        if to != self.nav {
            self.turn = Some((self.nav.clone(), to, now));
        }
    }
    /// Where the view is, or will be when it stops moving.
    pub fn goal(&self) -> &Nav {
        self.turn.as_ref().map_or(&self.nav, |t| &t.1)
    }
}
/// When all of this is the same, the picture is too.
#[derive(Clone, PartialEq)]
struct Key3d {
    scene: usize,
    revision: u64,
    tick: u64,
    eye: Eye,
    ppp: f32,
    style: Style,
    overlays: Overlays,
    picture: u64,
}

/// A tool that runs until it is confirmed or cancelled: moving, box select, bevel, a brush stroke.
pub trait Modal {
    /// Called every frame with the new input.
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow;
    /// Lines and points in space.
    fn overlay(&self, _v: &Viewport, _app: &App, _eye: &Eye, _o: &mut overlay::Overlay) {}
    /// Drawn flat over the view.
    fn paint(&self, _v: &Viewport, _eye: &Eye, _p: &egui::Painter) {}
    /// Values, shown in the header.
    fn text(&self) -> String {
        String::new()
    }
    fn hints(&self) -> Vec<Hint> {
        vec![]
    }
    /// Mouse navigation stays possible.
    fn can_navigate(&self) -> bool {
        false
    }
    fn uses_wheel(&self) -> bool {
        false
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        None
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Go,
    Done,
    Cancel,
}
/// What a tool gets every frame.
pub struct Cx<'a> {
    pub app: &'a mut App,
    pub ctx: egui::Context,
    pub eye: Eye,
    pub m: Pos2,
    pub i: Input,
    pub now: f64,
}
/// Mouse and keys of this frame.
#[derive(Clone, Default)]
pub struct Input {
    pub keys: Vec<(Key, Modifiers)>,
    pub text: String,
    /// steps, up is positive
    pub wheel: f32,
    pub press: bool,
    pub release: bool,
    pub right: bool,
    pub down: bool,
    pub mods: Modifiers,
    pub moved: V2,
    /// pressure of a pen
    pub force: Option<f32>,
}
impl Input {
    pub fn key(&self, k: Key) -> bool {
        self.keys.iter().any(|x| x.0 == k)
    }
    fn read(i: &egui::InputState) -> Input {
        let mut o = Input { mods: i.modifiers, press: i.pointer.primary_pressed(), release: i.pointer.primary_released(), right: i.pointer.button_pressed(PointerButton::Secondary), down: i.pointer.primary_down(), moved: i.pointer.delta(), ..Default::default() };
        for e in &i.events {
            match e {
                Event::Key { key, pressed: true, modifiers, .. } => o.keys.push((*key, *modifiers)),
                Event::Text(t) => o.text += t,
                Event::Touch { force, .. } => o.force = *force,
                Event::MouseWheel { unit, delta, .. } => {
                    let d = if delta.y != 0.0 { delta.y } else { delta.x };
                    o.wheel += match unit {
                        egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => d,
                        egui::MouseWheelUnit::Point => d / 50.0,
                    };
                }
                _ => {}
            }
        }
        o
    }
}

/// What the view was last pointed at without the person asking.
#[derive(Default)]
struct Seen {
    news: u64,
    document: u64,
    nav: Nav,
    subject: Aabb,
    names: Vec<String>,
}
struct NavDrag {
    kind: NavKind,
    view: usize,
    around: Option<Vec3>,
    button: PointerButton,
}
#[derive(Clone, Copy, PartialEq)]
enum NavKind {
    Orbit,
    Pan,
    Zoom,
}

pub struct Viewport {
    pub views: Vec<View>,
    /// the view under the mouse
    pub hot: usize,
    building: u64,
    pub style: Style,
    last_shading: Shading,
    pub overlays: Overlays,
    pub toolbar: bool,
    pub sidebar: bool,
    pub tab: panels::Tab,
    pub tool: Tool,
    pub(crate) modal: Option<Box<dyn Modal>>,
    /// only these objects are shown
    pub local: Option<IndexSet<String>>,
    before_local: Option<Nav>,
    pub lock_camera: bool,
    /// snapping to surfaces turns objects to stand on them
    pub align_to_normal: bool,
    pub orbit_selection: bool,

    prepared: Option<Arc<draw::Prepared>>,
    slots: draw::SlotCache,
    looks: looks::Looks,
    references: frame::References,
    instead: HashMap<String, Option<Arc<RenderMesh>>>,
    /// a mesh and what H left of it
    shown_part: Option<(Arc<Mesh>, Arc<Mesh>, Option<Arc<RenderMesh>>)>,
    pub active_part: Option<(Domain, u32)>,
    curve_picks: std::collections::HashSet<(u32, u32, u8)>,
    /// armature edit mode: ends of bones, 1 head, 2 tail
    bone_ends: std::collections::HashSet<(String, u8)>,
    paths: panels::Paths,
    bvh: Option<(Arc<Mesh>, Arc<genga_geo::bvh::MeshBvh>)>,
    bvh_job: Option<(Arc<Mesh>, mpsc::Receiver<genga_geo::bvh::MeshBvh>)>,

    /// the mesh being sculpted or painted
    table: Option<sculpt::Table>,
    /// lines of the measure tool
    pub rulers: Vec<[Vec3; 2]>,
    bevel_segments: u32,

    menu: Option<menus::Menu>,
    nav_drag: Option<NavDrag>,
    press: Option<(Pos2, bool)>,
    /// the last click, for going through what lies behind each other
    clicked: Option<(Pos2, Vec<String>)>,
    hover: Option<gizmo::Part>,
    pub brush: sculpt::Brush,
    tick: u64,
    opened: bool,
    seen: Seen,
    /// where the mouse was last seen over the view
    mouse: Option<Pos2>,
    area: Rect,
    blocked: Vec<Rect>,
    message: Option<(String, f64)>,
}
impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            views: vec![View::new(Nav::default())],
            hot: 0,
            building: 0,
            style: Style::default(),
            last_shading: Shading::Solid,
            overlays: Overlays::default(),
            toolbar: true,
            sidebar: false,
            tab: Default::default(),
            tool: Tool::Select,
            modal: None,
            local: None,
            before_local: None,
            lock_camera: false,
            align_to_normal: false,
            orbit_selection: false,
            prepared: None,
            slots: Default::default(),
            looks: Default::default(),
            references: Default::default(),
            instead: HashMap::new(),
            shown_part: None,
            active_part: None,
            curve_picks: Default::default(),
            bone_ends: Default::default(),
            paths: Default::default(),
            bvh: None,
            bvh_job: None,
            table: None,
            rulers: vec![],
            bevel_segments: 1,
            menu: None,
            nav_drag: None,
            press: None,
            clicked: None,
            hover: None,
            brush: Default::default(),
            tick: 0,
            opened: false,
            seen: Default::default(),
            mouse: None,
            area: Rect::ZERO,
            blocked: vec![],
            message: None,
        }
    }
}

impl Viewport {
    /// Evaluate the document if it changed.
    fn refresh(&mut self, app: &mut App) {
        // while it plays, as the film will show it
        let scene = if app.playing.is_some() { app.session.picture() } else { app.session.eval() };
        if self.prepared.as_ref().is_none_or(|p| !Arc::ptr_eq(&p.scene, &scene)) {
            self.prepared = Some(Arc::new(draw::Prepared::new(scene, &mut self.slots)));
        }
        self.hide_parts(app);
    }
    /// In edit mode, faces hidden with H are missing in the picture too.
    fn hide_parts(&mut self, app: &App) {
        let doc = &app.session.doc;
        self.instead.clear();
        self.lay_out(app);
        if doc.selection.mode != Mode::Edit {
            self.shown_part = None;
            return;
        }
        let Some((name, m)) = frame::edited(doc) else { return };
        self.visible_part(m);
        if !app.editing() {
            self.index_early(m);
        }
        if let Some((_, _, Some(r))) = &self.shown_part {
            self.instead.insert(name.to_string(), Some(r.clone()));
        }
    }
    fn visible_part(&mut self, m: &Arc<Mesh>) -> Arc<Mesh> {
        if let Some((a, b, _)) = &self.shown_part {
            if Arc::ptr_eq(a, m) {
                return b.clone();
            }
        }
        let has = genga_geo::edit::has_hidden(m);
        let (part, r) = match has.then(|| frame::without_hidden(m)).flatten() {
            Some(p) => {
                let r = RenderMesh::from_mesh(&p).shared();
                (Arc::new(p), Some(r))
            }
            None => (m.clone(), None),
        };
        self.shown_part = Some((m.clone(), part.clone(), r));
        part
    }
    pub fn world_of(&self, object: &str) -> Option<Affine3A> {
        self.prepared.as_ref()?.scene.objects.get(object).map(|o| o.matrix_world)
    }
    /// The picture must be drawn again although the document is the same.
    pub fn touch(&mut self) {
        self.tick += 1;
    }
    pub fn nav(&mut self) -> &mut Nav {
        let v = &mut self.views[self.hot];
        &mut v.nav
    }
    pub fn eye(&self) -> &Eye {
        &self.views[self.hot].eye
    }
    fn view_rects(&self, area: Rect) -> Vec<Rect> {
        if self.views.len() < 4 {
            return vec![area];
        }
        let c = area.center();
        vec![Rect::from_min_max(egui::pos2(c.x + 1.0, area.top()), egui::pos2(area.right(), c.y - 1.0)), Rect::from_min_max(area.min, c - v2(1.0, 1.0)), Rect::from_min_max(egui::pos2(area.left(), c.y + 1.0), egui::pos2(c.x - 1.0, area.bottom())), Rect::from_min_max(c + v2(1.0, 1.0), area.max)]
    }
    pub fn start(&mut self, m: impl Modal + 'static) {
        self.modal = Some(Box::new(m));
        self.touch();
    }
    pub fn busy(&self) -> bool {
        self.modal.is_some()
    }
    /// A short note at the top of the view.
    pub fn note(&mut self, text: impl Into<String>, now: f64) {
        self.message = Some((text.into(), now));
    }
    fn camera_object(app: &App) -> Option<String> {
        let sc = &app.session.doc.scene;
        sc.camera_at(sc.frame_current).map(|s| s.to_string())
    }

    /// Eyes for all views, moving ones a step further.
    fn look(&mut self, app: &App, rects: &[Rect], now: f64, ctx: &egui::Context) {
        let p = self.prepared.clone().unwrap();
        let sc = &app.session.doc.scene;
        let picture = (sc.render.resolution_x, sc.render.resolution_y);
        for (v, r) in self.views.iter_mut().zip(rects) {
            if let Some((a, b, t0)) = &v.turn {
                let t = ((now - t0) / TURN_SECONDS) as f32;
                if t >= 1.0 {
                    v.nav = b.clone();
                    v.turn = None;
                } else {
                    // through the camera and back is not a rotation around a point: it jumps
                    v.nav = if a.camera != b.camera { b.clone() } else { Nav::between(a, b, t) };
                    ctx.request_repaint();
                }
            }
            if v.nav.camera && p.scene.camera.is_none() {
                v.nav.camera = false;
            }
            let size = p.size.max(sc.cursor_location.length());
            let e = Eye::of(&v.nav, *r, p.scene.camera.as_ref(), picture, size);
            if e != v.eye {
                v.eye = e;
                v.moved = now;
            }
        }
    }

    fn navigate(&mut self, ui: &egui::Ui, resp: &egui::Response, app: &mut App, rects: &[Rect], now: f64) {
        let ctx = ui.ctx().clone();
        let pos = ui.input(|i| i.pointer.latest_pos());
        let hovered = resp.contains_pointer() && pos.is_some_and(|p| self.free(p)) || resp.dragged();
        let mods = ui.input(|i| i.modifiers);
        let busy_wheel = self.modal.as_ref().is_some_and(|m| m.uses_wheel());
        let may = self.modal.as_ref().is_none_or(|m| m.can_navigate());
        // start of a drag
        if self.nav_drag.is_none() && hovered && may {
            let pressed = |b| ui.input(|i| i.pointer.button_pressed(b));
            let button = if pressed(PointerButton::Middle) {
                Some(PointerButton::Middle)
            } else if mods.alt && !mods.ctrl && pressed(PointerButton::Primary) && self.modal.is_none() && !self.alt_click_selects(app) {
                Some(PointerButton::Primary)
            } else {
                None
            };
            if let (Some(button), Some(p)) = (button, pos) {
                if let Some(view) = rects.iter().position(|r| r.contains(p)) {
                    let kind = if mods.shift { NavKind::Pan } else if mods.ctrl { NavKind::Zoom } else { NavKind::Orbit };
                    let around = self.orbit_selection.then(|| self.selection_center(app)).flatten();
                    self.nav_drag = Some(NavDrag { kind, view, around, button });
                }
            }
        }
        let lock = self.lock_camera;
        let mut moved_camera = None;
        if let Some(d) = &self.nav_drag {
            let k = d.view.min(self.views.len() - 1);
            let delta = ui.input(|i| i.pointer.delta());
            if delta != V2::ZERO {
                let v = &mut self.views[k];
                if let Some((_, b, _)) = v.turn.take() {
                    v.nav = b;
                }
                let quad_side = k > 0;
                match d.kind {
                    NavKind::Orbit if quad_side => v.nav.pan(delta, rects[k]),
                    NavKind::Orbit => {
                        if v.nav.camera && lock {
                            moved_camera = Some((k, NavKind::Orbit, delta));
                        } else {
                            leave_camera(&mut v.nav, &v.eye);
                            v.nav.orbit(delta, d.around);
                        }
                    }
                    NavKind::Pan if v.nav.camera && lock => moved_camera = Some((k, NavKind::Pan, delta)),
                    NavKind::Pan => v.nav.pan(delta, rects[k]),
                    NavKind::Zoom => v.nav.zoom(1.01f32.powf(-delta.y), None, rects[k]),
                }
                ctx.request_repaint();
            }
            ctx.set_cursor_icon(match d.kind {
                NavKind::Orbit => egui::CursorIcon::Grabbing,
                NavKind::Pan => egui::CursorIcon::Move,
                NavKind::Zoom => egui::CursorIcon::ResizeVertical,
            });
            if !ui.input(|i| i.pointer.button_down(d.button)) {
                self.nav_drag = None;
            }
        }
        // wheel and touchpad
        if hovered && !busy_wheel {
            let events: Vec<_> = ui.input(|i| i.events.iter().filter(|e| matches!(e, Event::MouseWheel { .. } | Event::Zoom(_))).cloned().collect());
            for e in events {
                let Some(p) = pos else { continue };
                let k = rects.iter().position(|r| r.contains(p)).unwrap_or(0).min(self.views.len() - 1);
                let v = &mut self.views[k];
                match e {
                    Event::Zoom(f) => v.nav.zoom(f, Some(p), rects[k]),
                    Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, modifiers, .. } if !modifiers.ctrl => {
                        if modifiers.shift || k > 0 {
                            v.nav.pan(delta, rects[k]);
                        } else {
                            leave_camera(&mut v.nav, &v.eye);
                            v.nav.orbit(delta * 0.8, None);
                        }
                    }
                    Event::MouseWheel { unit, delta, modifiers, .. } => {
                        let n = if unit == egui::MouseWheelUnit::Point { delta.y / 50.0 } else { delta.y + delta.x };
                        let big = rects[k].width().max(1.0);
                        if modifiers.ctrl && unit != egui::MouseWheelUnit::Point {
                            v.nav.pan(v2(n * big * 0.04, 0.0), rects[k]);
                        } else if modifiers.shift {
                            v.nav.pan(v2(0.0, n * big * 0.04), rects[k]);
                        } else if v.nav.camera && lock {
                            moved_camera = Some((k, NavKind::Zoom, v2(0.0, n)));
                        } else {
                            let mut to = v.goal().clone();
                            to.zoom(1.2f32.powf(n), Some(p), rects[k]);
                            v.turn_to(to, now);
                        }
                    }
                    _ => {}
                }
                ctx.request_repaint();
            }
        }
        if let Some((k, kind, d)) = moved_camera {
            self.move_camera(app, k, kind, d);
        }
    }
    /// "Lock camera to view": looking around moves the camera itself.
    fn move_camera(&mut self, app: &mut App, k: usize, kind: NavKind, d: V2) {
        let Some(name) = Self::camera_object(app) else { return };
        let Some(m) = self.world_of(&name) else { return };
        let v = &self.views[k];
        let (s, rot, pos) = m.to_scale_rotation_translation();
        let mut n = Nav { rot, dist: (pos - v.nav.target).length().clamp(0.5, 1e4), camera: false, ..v.nav.clone() };
        n.target = pos + rot * Vec3::NEG_Z * n.dist;
        match kind {
            NavKind::Orbit => n.orbit(d, None),
            NavKind::Pan => n.target -= v.eye.drag(d, n.target),
            NavKind::Zoom => {
                let e = n.eye_point();
                n.target += (n.target - e) * (1.0 - 1.0 / 1.15f32.powf(d.y));
            }
        }
        let to = Affine3A::from_scale_rotation_translation(s, n.rot, n.eye_point());
        let (target, cam) = (n.target, name.clone());
        app.edit("Move Camera", |_| ());
        if app.session.set_matrix_world(&cam, to).is_ok() {
            self.views[k].nav.target = target;
        }
    }
    fn selection_center(&self, app: &App) -> Option<Vec3> {
        let b = self.selection_bounds(app);
        (!b.is_empty()).then(|| b.center())
    }
    /// Box around what is selected in the current mode.
    pub fn selection_bounds(&self, app: &App) -> Aabb {
        let Some(p) = &self.prepared else { return Aabb::EMPTY };
        let doc = &app.session.doc;
        let sel = &doc.selection;
        let mut b = Aabb::EMPTY;
        match sel.mode {
            Mode::Edit | Mode::Pose => {
                for q in self.selected_points(app) {
                    b.add(q);
                }
            }
            Mode::Object => {
                b = p.scene.instances.iter().filter(|i| sel.objects.contains(&*i.object)).fold(b, |b, i| b.union(&i.mesh.bounds.transformed(&i.transform)));
                b = sel.objects.iter().fold(b, |b, n| b.union(&self.reach(doc, n, true)));
            }
            _ => {}
        }
        if b.is_empty() && sel.mode != Mode::Object {
            if let Some(n) = &sel.active {
                b = p.scene.bounds_of(n);
            }
        }
        b
    }
    /// Box around an object without surfaces: its bones, the points of its curve, or its origin.
    fn reach(&self, doc: &Doc, name: &str, origin: bool) -> Aabb {
        let mut b = Aabb::EMPTY;
        let Some(o) = self.prepared.as_ref().and_then(|p| p.scene.objects.get(name)).filter(|o| o.visible) else { return b };
        let mut add = |p: Vec3| b.add(o.matrix_world.transform_point3(p));
        match doc.objects.get(name).map(|o| &o.data) {
            Some(ObjectData::Armature(a)) => {
                for (i, x) in doc.armatures.get(a).iter().flat_map(|a| a.bones.values()).enumerate() {
                    let m = o.bones.get(i).map_or(x.rest_matrix(), |m| Mat4::from(*m));
                    add(m.transform_point3(Vec3::ZERO));
                    add(m.transform_point3(Vec3::Y * x.length()));
                }
            }
            Some(ObjectData::Curve(c)) => doc.curves.get(c).iter().flat_map(|c| &c.splines).flat_map(|s| &s.points).for_each(|p| add(p.co)),
            _ => {}
        }
        if origin && b.is_empty() && o.render_mesh.as_ref().is_none_or(|m| m.tri_count() == 0) {
            b.add(o.matrix_world.translation.into());
        }
        b
    }
    /// World positions of selected vertices, curve points or bones.
    pub fn selected_points(&self, app: &App) -> Vec<Vec3> {
        let doc = &app.session.doc;
        let Some(name) = doc.selection.active.as_deref() else { return vec![] };
        let (Some(m), Some(ob)) = (self.world_of(name), doc.objects.get(name)) else { return vec![] };
        let to = |q: Vec3| m.transform_point3(q);
        match &ob.data {
            ObjectData::Mesh(_) => frame::edited(doc).map_or(vec![], |(_, me)| me.positions.iter().zip(me.vert_select.iter()).filter(|x| *x.1 != 0).map(|x| to(*x.0)).collect()),
            ObjectData::Curve(c) => {
                let Ok(c) = doc.curve(c) else { return vec![] };
                self.curve_picks
                    .iter()
                    .filter_map(|(s, i, k)| {
                        let p = c.splines.get(*s as usize)?.points.get(*i as usize)?;
                        Some(to(match k {
                            1 => p.handle_left,
                            2 => p.handle_right,
                            _ => p.co,
                        }))
                    })
                    .collect()
            }
            ObjectData::Armature(a) => {
                let Ok(a) = doc.armature(a) else { return vec![] };
                let e = self.prepared.as_ref().and_then(|p| p.scene.objects.get(name));
                a.bones
                    .iter()
                    .enumerate()
                    .flat_map(|(i, (n, b))| {
                        let whole = doc.selection.bones.contains(n);
                        let mat = match doc.selection.mode {
                            Mode::Pose => e.and_then(|e| e.bones.get(i)).map_or(b.rest_matrix(), |x| Mat4::from(*x)),
                            _ => b.rest_matrix(),
                        };
                        let ends = [whole || self.bone_ends.contains(&(n.clone(), 1)), whole || self.bone_ends.contains(&(n.clone(), 2))];
                        let y = [0.0, b.length()];
                        (0..2).filter(move |k| ends[*k]).map(move |k| mat.transform_point3(vec3(0.0, y[k], 0.0)))
                    })
                    .map(to)
                    .collect()
            }
            _ => vec![],
        }
    }

    /// Rendered mode: ask the render thread, take its newest picture.
    fn render(&mut self, app: &App, k: usize, ppp: f32, now: f64, ctx: &egui::Context) {
        let v = &mut self.views[k];
        if self.style.shading != Shading::Rendered {
            if v.asked.take().is_some() {
                app.worker.forget(v.id);
                v.picture = None;
            }
            return;
        }
        let p = self.prepared.as_ref().unwrap();
        let full = [(v.eye.area.width() * ppp).round().max(8.0), (v.eye.area.height() * ppp).round().max(8.0)];
        let long = full[0].max(full[1]);
        // coarse while things move, then fine
        let busy = now - v.moved < 0.18 || app.playing.is_some() || app.editing() || self.modal.is_some();
        let k = if busy { (480.0 / long).min(1.0) } else { (1600.0 / long).min(1.0) };
        let size = [(full[0] * k) as u32, (full[1] * k) as u32];
        let want = (Arc::as_ptr(&p.scene) as usize, app.session.revision(), v.eye.clone(), size);
        if v.asked.as_ref() != Some(&want) {
            let mut settings = p.scene.scene.render.clone();
            settings.samples = settings.preview_samples.max(1);
            if busy {
                settings.samples = settings.samples.min(8);
            }
            let like = p.scene.camera.as_ref().filter(|_| v.eye.frame.is_some());
            let view = genga_render::View { camera: v.eye.camera(like), width: size[0], height: size[1] };
            app.worker.show(v.id, worker::Wanted { scene: p.scene.clone(), view, settings });
            v.asked = Some(want);
        }
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(190));
        }
        if let Some(pic) = app.worker.picture(v.id) {
            if v.picture.as_ref().is_none_or(|x| x.1 != pic.serial) {
                v.picture = Some((pic.image, pic.serial));
            }
        }
    }

    /// Run a tool for one frame; true when it goes on.
    fn step(&mut self, app: &mut App, ctx: &egui::Context, now: f64) {
        let Some(mut modal) = self.modal.take() else { return };
        let i = ctx.input(Input::read);
        let m = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(self.area.center());
        let eye = self.views[self.hot].eye.clone();
        let flow = {
            let mut cx = Cx { app, ctx: ctx.clone(), eye, m, i, now };
            modal.step(self, &mut cx)
        };
        self.touch();
        match flow {
            Flow::Go => {
                if self.modal.is_none() {
                    self.modal = Some(modal);
                }
            }
            Flow::Done | Flow::Cancel => {
                self.instead.clear();
            }
        }
        // these keys were for the tool; Tab must not wander to a button either
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_))));
        ctx.request_repaint();
    }
}
/// Turning away from the camera: go on from where it stands.
fn leave_camera(n: &mut Nav, e: &Eye) {
    if !n.camera {
        return;
    }
    let d = n.dist.max(1.0);
    (n.camera, n.rot, n.target, n.cam_pan, n.cam_zoom) = (false, e.rot, e.pos + e.forward() * d, V2::ZERO, 1.0);
    n.ortho = e.ortho;
}

impl Editor for Viewport {
    fn header(&mut self, ui: &mut egui::Ui, app: &mut App) {
        panels::header(self, ui, app);
    }
    fn ui(&mut self, ui: &mut egui::Ui, app: &mut App) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        self.area = area;
        let now = ctx.input(|i| i.time);
        let ppp = ctx.pixels_per_point();
        let rects = self.view_rects(area);
        if app.session.doc.selection.mode != Mode::Object && app.session.doc.selection.active.is_none() {
            app.session.doc.selection.mode = Mode::Object;
        }
        self.refresh(app);
        self.look(app, &rects, now, &ctx);
        if !std::mem::replace(&mut self.opened, true) && self.views[0].nav == Nav::default() {
            // without a ground of many metres, which would make the rest a dot
            let b = app.session.subject(None).map_or_else(|_| self.everything(&app.session.doc), |s| s.0);
            // a scene about as large as a new one opens like a new one
            let r = b.radius();
            if r < 1.2 || b.center().length() + r > 6.0 {
                self.views[0].nav.frame(&b, area);
            }
        }

        self.follow(app, now);
        if let Some(w) = app.session.window.as_mut().and_then(|w| w.take()) {
            self.show(w, now);
        }

        let resp = ui.interact(area, ui.scope_id().with("view"), egui::Sense::click_and_drag());
        let pos = ctx.input(|i| i.pointer.latest_pos());
        let over = resp.contains_pointer() && pos.is_some_and(|p| self.free(p));
        if let (true, Some(p)) = (over, pos) {
            self.mouse = Some(p);
            // Tab is a command here: the button that egui gave the focus to must not take Space and Enter
            if !crate::fields::is_typing(&ctx) {
                ctx.memory_mut(|m| m.focused().map(|f| m.surrender_focus(f)));
            }
            if self.modal.is_none() && self.nav_drag.is_none() {
                self.hot = rects.iter().position(|r| r.contains(p)).unwrap_or(0);
            }
        }
        self.navigate(ui, &resp, app, &rects, now);
        if self.modal.is_some() {
            self.look(app, &rects, now, &ctx);
            self.step(app, &ctx, now);
        } else if self.nav_drag.is_none() {
            self.mouse_input(&resp, app, &ctx, now);
        }
        self.refresh(app);
        self.look(app, &rects, now, &ctx);

        // draw
        let painter = ui.painter_at(area);
        for k in 0..self.views.len() {
            self.render(app, k, ppp, now, &ctx);
            let key = Key3d {
                scene: Arc::as_ptr(&self.prepared.as_ref().unwrap().scene) as usize,
                revision: app.session.revision(),
                tick: self.tick,
                eye: self.views[k].eye.clone(),
                ppp,
                style: self.style.clone(),
                overlays: self.overlays.clone(),
                picture: self.views[k].picture.as_ref().map_or(0, |p| p.1),
            };
            let same = self.views[k].key.as_ref() == Some(&key) && !app.editing() && !(self.style.shading == Shading::Material && self.looks.busy());
            if !same || self.views[k].frame.is_none() {
                self.building = self.views[k].id;
                let (f, o) = self.build(app, k, ppp, &ctx);
                let v = &mut self.views[k];
                (v.frame, v.over, v.key) = (Some(Arc::new(f)), o, Some(key));
            }
            let v = &self.views[k];
            painter.with_clip_rect(rects[k]).add(egui_wgpu::Callback::new_paint_callback(rects[k], gpu::Paint(v.frame.clone().unwrap())));
            self.paint_flat(app, k, &painter.with_clip_rect(rects[k]), now);
        }
        self.panels(ui, app, now);
        self.show_menu(app, &ctx, now);
        if let Some(m) = &self.modal {
            if let Some(c) = m.cursor() {
                ctx.set_cursor_icon(c);
            }
        }
    }
    fn hints(&self, app: &App) -> Vec<Hint> {
        match &self.modal {
            Some(m) => m.hints(),
            None => self.idle_hints(app),
        }
    }
    fn commands(&self) -> &'static [keymap::Command] {
        commands::EXTRA
    }
    fn command(&mut self, id: &str, app: &mut App) -> bool {
        let ctx = app.egui.clone();
        let now = ctx.input(|i| i.time);
        self.run_command(id, app, &ctx, now)
    }
    fn modal(&self) -> bool {
        self.modal.is_some() || self.menu.is_some()
    }
    fn save(&self) -> Value {
        let n = self.views[0].goal();
        json!({
            "target": n.target, "rotation": [n.rot.w, n.rot.x, n.rot.y, n.rot.z], "distance": n.dist, "ortho": n.ortho, "lens": n.lens, "camera": n.camera,
            "shading": self.style, "overlays": self.overlays, "toolbar": self.toolbar, "sidebar": self.sidebar, "quad": self.views.len() == 4, "lock_camera": self.lock_camera, "orbit_selection": self.orbit_selection,
        })
    }
    fn load(&mut self, s: &Value) {
        let f = |k: &str| s.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        let b = |k: &str, d: bool| s.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let get = |k: &str| s.get(k).cloned().unwrap_or_default();
        let mut n = Nav::default();
        if let (Ok(t), Ok([w, x, y, z])) = (serde_json::from_value::<Vec3>(get("target")), serde_json::from_value::<[f32; 4]>(get("rotation"))) {
            n.target = t;
            n.rot = Quat::from_xyzw(x, y, z, w).try_normalize_or(nav::home());
            self.opened = true;
        }
        (n.dist, n.lens) = (f("distance").unwrap_or(n.dist).clamp(1e-3, 1e6), f("lens").unwrap_or(n.lens).clamp(1.0, 1000.0));
        (n.ortho, n.camera) = (b("ortho", false), b("camera", false));
        self.views = vec![View::new(n)];
        match get("shading") {
            Value::String(s) => {
                self.style.shading = match &*s {
                    "wireframe" => Shading::Wire,
                    "material" => Shading::Material,
                    "rendered" => Shading::Rendered,
                    _ => Shading::Solid,
                }
            }
            v => {
                if let Ok(x) = serde_json::from_value(v) {
                    self.style = x;
                }
            }
        }
        if let Ok(x) = serde_json::from_value(get("overlays")) {
            self.overlays = x;
        }
        (self.toolbar, self.sidebar, self.lock_camera, self.orbit_selection) = (b("toolbar", true), b("sidebar", false), b("lock_camera", false), b("orbit_selection", false));
        if b("quad", false) {
            self.quad(true);
        }
    }
}
trait Normal {
    fn try_normalize_or(self, d: Quat) -> Quat;
}
impl Normal for Quat {
    fn try_normalize_or(self, d: Quat) -> Quat {
        if self.is_finite() && self.length_squared() > 1e-6 { self.normalize() } else { d }
    }
}
