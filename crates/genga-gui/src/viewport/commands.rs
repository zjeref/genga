//! Commands by id: from keys, menus, buttons and the search.

use super::{frame::edited, menus::Item, nav::Side, select::{How, Kind as Shape, Region}, transform::{Kind, Start}, *};
use crate::{icons::Icon as I, keymap::{Command, Ctx, Run, cmd, icon}};
use app::MessageKind::{Info, Warning};

/// What the 3D view adds to the table of [`crate::keymap`].
pub const EXTRA: &[Command] = &[
    cmd(Ctx::View3D, "view3d.camera_active", "Use Active Object as Camera", "Ctrl+0", Run::Editor),
    cmd(Ctx::View3D, "view3d.lock_camera", "Lock Camera to View", "", Run::Editor),
    cmd(Ctx::View3D, "view3d.orbit_selection", "Orbit Around Selection", "", Run::Editor),
    cmd(Ctx::View3D, "view3d.face_orientation", "Show Face Orientation", "", Run::Editor),
    cmd(Ctx::View3D, "view3d.roll_left", "Roll Left", "Shift+4", Run::Editor),
    cmd(Ctx::View3D, "view3d.roll_right", "Roll Right", "Shift+6", Run::Editor),
    cmd(Ctx::View3D, "view3d.align_view", "Align View to Active", "Shift+7", Run::Editor),
    cmd(Ctx::View3D, "view3d.trackball", "Trackball Rotate", "", Run::Editor),
    cmd(Ctx::Edit, "mesh.slide", "Edge Slide", "", Run::Editor),
    cmd(Ctx::Edit, "mesh.extrude_normals", "Extrude Along Normals", "", Run::Editor),
    cmd(Ctx::Edit, "mesh.extrude_individual", "Extrude Individual Faces", "", Run::Editor),
    icon(Ctx::Edit, I::Knife, "mesh.bisect", "Bisect", "", Run::Editor),
    cmd(Ctx::Edit, "mesh.bridge", "Bridge Edge Loops", "", Run::Editor),
    cmd(Ctx::Edit, "mesh.subdivide", "Subdivide", "", Run::Editor),
];

impl Viewport {
    /// Carry out a command; false when there is none with this name.
    pub fn run_command(&mut self, id: &str, app: &mut App, ctx: &egui::Context, now: f64) -> bool {
        if self.prepared.is_none() {
            self.refresh(app);
        }
        self.menu = None;
        let k = self.hot.min(self.views.len() - 1);
        let ok = match id.split_once('.') {
            Some(("view3d", c)) => self.view_command(c, app, k, ctx, now),
            Some(("object", c)) => self.object_command(c, app),
            Some(("mesh", c)) => self.edit_command(c, app, ctx, now),
            Some(("pose", c)) => self.pose_command(c, app),
            Some(("sculpt" | "paint", c)) => self.brush_command(c, app),
            _ => false,
        };
        self.touch();
        app.egui.request_repaint();
        ok
    }
    fn view_command(&mut self, id: &str, app: &mut App, k: usize, ctx: &egui::Context, now: f64) -> bool {
        let side = |v: &mut Viewport, s: Side| {
            leave_camera_at(v, k);
            let mut to = v.views[k].goal().clone();
            to.look_from(s);
            v.views[k].turn_to(to, now);
        };
        let turn = |v: &mut Viewport, f: &dyn Fn(&mut Nav)| {
            leave_camera_at(v, k);
            let mut to = v.views[k].goal().clone();
            f(&mut to);
            v.views[k].turn_to(to, now);
        };
        let step = 15f32.to_radians();
        match id {
            "toolbar" => self.toolbar ^= true,
            "sidebar" => self.sidebar ^= true,
            "frame_all" => {
                let b = self.everything(&app.session.doc);
                self.frame_box(k, &b, now);
            }
            "frame_selected" => {
                let b = self.selection_bounds(app);
                if b.is_empty() {
                    app.say(Info, "Nothing is selected");
                } else {
                    self.frame_box(k, &b, now);
                }
            }
            "cursor_reset" => {
                app.edit("Reset 3D Cursor", |d| {
                    let s = d.scene_mut();
                    (s.cursor_location, s.cursor_rotation) = (Vec3::ZERO, Vec3::ZERO);
                });
                app.finish_edit();
                let b = self.everything(&app.session.doc);
                self.frame_box(k, &b, now);
            }
            "camera" => {
                let v = &mut self.views[k];
                if v.nav.camera {
                    let n = Nav { camera: false, ..v.goal().clone() };
                    (v.nav, v.turn) = (n, None);
                } else if self.prepared.as_ref().is_some_and(|p| p.scene.camera.is_some()) {
                    let n = Nav { camera: true, cam_pan: V2::ZERO, cam_zoom: 1.0, ..v.goal().clone() };
                    (v.nav, v.turn) = (n, None);
                } else {
                    app.say(Info, "The scene has no camera yet: add one with Shift+A");
                }
            }
            "camera_active" => {
                let d = &app.session.doc;
                match d.selection.active.clone().filter(|n| d.objects.contains_key(n)) {
                    Some(n) => {
                        app.edit("Set Active Camera", |d| d.scene_mut().camera = Some(n));
                        app.finish_edit();
                        self.refresh(app);
                        let v = &mut self.views[k];
                        v.nav.camera = true;
                    }
                    None => app.say(Info, "Select a camera first"),
                }
            }
            "camera_to_view" => self.camera_to_view(app, k),
            "front" => side(self, Side::Front),
            "back" => side(self, Side::Back),
            "right" => side(self, Side::Right),
            "left" => side(self, Side::Left),
            "top" => side(self, Side::Top),
            "bottom" => side(self, Side::Bottom),
            "opposite" => {
                let s = self.views[k].goal().side();
                match s {
                    Some(s) => side(self, s.opposite()),
                    None => turn(self, &|n| n.rot = Quat::from_rotation_z(std::f32::consts::PI) * n.rot),
                }
            }
            "perspective" => turn(self, &|n| n.ortho ^= true),
            "orbit_left" => turn(self, &|n| n.rot = Quat::from_rotation_z(-step) * n.rot),
            "orbit_right" => turn(self, &|n| n.rot = Quat::from_rotation_z(step) * n.rot),
            "orbit_up" => turn(self, &|n| n.rot *= Quat::from_rotation_x(-step)),
            "orbit_down" => turn(self, &|n| n.rot *= Quat::from_rotation_x(step)),
            "roll_left" => turn(self, &|n| n.roll(step)),
            "roll_right" => turn(self, &|n| n.roll(-step)),
            "align_view" => match app.session.doc.selection.active.as_deref().and_then(|n| self.world_of(n)) {
                Some(m) => {
                    let (_, r, p) = m.to_scale_rotation_translation();
                    turn(self, &|n| (n.rot, n.target, n.ortho) = (r, p, true));
                }
                None => app.say(Info, "Select an object first"),
            },
            "fly" => {
                leave_camera_at(self, k);
                self.start(Fly { view: k, before: self.views[k].nav.clone(), speed: 1.0, seen: None, vel: Vec3::ZERO });
            }
            "quad" => {
                let on = self.views.len() < 4;
                self.quad(on);
            }
            "local" => self.local_view(app, k, now),
            "lock_camera" => self.lock_camera ^= true,
            "orbit_selection" => self.orbit_selection ^= true,
            "shading_pie" => {
                let s = self.style.shading;
                let i = |l: &str, ic: I, x: Shading| Item::run(l, ic, move |v, _| v.set_shading(x)).on(s == x);
                let items = vec![
                    i("Wireframe", I::Wire, Shading::Wire),
                    i("Solid", I::Solid, Shading::Solid),
                    i("Material Preview", I::Preview, Shading::Material),
                    i("Rendered", I::Rendered, Shading::Rendered),
                    Item::cmd("Toggle X-Ray", I::XRay, "view3d.xray").on(self.see_through()),
                    Item::cmd("Toggle Overlays", I::Overlay, "view3d.overlays").on(self.overlays.on),
                ];
                self.open_pie("Shading", items);
            }
            "wireframe" => {
                let to = if self.style.shading == Shading::Wire { self.last_shading } else { Shading::Wire };
                self.set_shading(to);
            }
            "xray" => {
                if self.style.shading == Shading::Wire {
                    self.style.xray_wire ^= true;
                } else {
                    self.style.xray ^= true;
                }
            }
            "overlays" => self.overlays.on ^= true,
            "face_orientation" => self.overlays.face_orientation ^= true,
            "view_pie" => {
                let c = |l: &str, id| Item::cmd(l, None, id);
                let items = vec![c("Left", "view3d.left"), c("Right", "view3d.right"), c("Bottom", "view3d.bottom"), c("Top", "view3d.top"), c("Front", "view3d.front"), c("Back", "view3d.back"), c("View Camera", "view3d.camera"), c("View Selected", "view3d.frame_selected")];
                self.open_pie("View", items);
            }
            "mode_pie" => {
                let items = self.mode_items(app);
                if items.is_empty() {
                    app.say(Info, "Select an object first");
                } else {
                    self.open_pie("Mode", items);
                }
            }
            "cursor_pie" => {
                let d = |l: &str, f: fn(&mut Viewport, &mut App)| Item::run(l, I::Cursor, f);
                let s = |l: &str, f: fn(&mut Viewport, &mut App)| Item::run(l, I::SelectBox, f);
                let items = vec![
                    d("Cursor to Grid", |v, a| {
                        let g = transform::grid_step(v.eye(), a.session.doc.scene.cursor_location);
                        let p = (a.session.doc.scene.cursor_location / g).round() * g;
                        v.cursor_to(a, p);
                    }),
                    s("Selection to Grid", |v, a| {
                        let g = transform::grid_step(v.eye(), v.pivot(a).unwrap_or_default());
                        v.place_selection(a, "Selection to Grid", &|p| (p / g).round() * g);
                    }),
                    d("Cursor to Selected", |v, a| match v.pivot_of(a, Pivot::MedianPoint) {
                        Some(p) => v.cursor_to(a, p),
                        None => a.say(Info, "Nothing is selected"),
                    }),
                    s("Selection to Cursor", |v, a| {
                        let c = a.session.doc.scene.cursor_location;
                        v.place_selection(a, "Selection to Cursor", &|_| c);
                    }),
                    s("Selection to Cursor (Keep Offset)", |v, a| {
                        let c = a.session.doc.scene.cursor_location;
                        if let Some(m) = v.pivot_of(a, Pivot::MedianPoint) {
                            v.place_selection(a, "Selection to Cursor", &|p| p - m + c);
                        }
                    }),
                    s("Selection to Active", |v, a| match v.pivot_of(a, Pivot::ActiveElement) {
                        Some(c) => v.place_selection(a, "Selection to Active", &|_| c),
                        None => a.say(Info, "Nothing is active"),
                    }),
                    d("Cursor to World Origin", |v, a| v.cursor_to(a, Vec3::ZERO)),
                    d("Cursor to Active", |v, a| match v.pivot_of(a, Pivot::ActiveElement) {
                        Some(p) => v.cursor_to(a, p),
                        None => a.say(Info, "Nothing is active"),
                    }),
                ];
                self.open_pie("Snap", items);
            }
            "pivot_pie" => {
                let now = app.session.doc.scene.tool.transform_pivot_point;
                let items = PIVOTS.iter().map(|(p, l)| Item::run(l, I::Pivot, move |_, a| a.session.doc.scene_mut().tool.transform_pivot_point = *p).on(now == *p)).collect();
                self.open_pie("Pivot Point", items);
            }
            "orientation_pie" => {
                let now = app.session.doc.scene.tool.transform_orientation;
                let items = ORIENTATIONS.iter().map(|(p, l)| Item::run(l, I::Orientation, move |_, a| a.session.doc.scene_mut().tool.transform_orientation = *p).on(now == *p)).collect();
                self.open_pie("Orientation", items);
            }
            "falloff_pie" => {
                let now = app.session.doc.scene.tool.proportional_falloff;
                let items = FALLOFFS.iter().map(|(p, l)| Item::run(l, I::Proportional, move |_, a| a.session.doc.scene_mut().tool.proportional_falloff = *p).on(now == *p)).collect();
                self.open_pie("Falloff", items);
            }
            "snap" => app.session.doc.scene_mut().tool.use_snap ^= true,
            "proportional" => app.session.doc.scene_mut().tool.use_proportional_edit ^= true,
            "move" | "rotate" | "scale" | "trackball" => {
                let kind = match id {
                    "move" => Kind::Move,
                    "rotate" => Kind::Rotate,
                    "scale" => Kind::Scale,
                    _ => Kind::Trackball,
                };
                if !self.transform(app, kind, Start::default()) {
                    app.say(Info, "Nothing is selected");
                }
            }
            "select_all" => self.select_all(app, "all"),
            "select_none" => self.select_all(app, "none"),
            "select_invert" => self.select_all(app, "invert"),
            "select_box" | "select_circle" | "select_lasso" => {
                let m = self.mouse.unwrap_or(self.area.center());
                let kind = match id {
                    "select_box" => Shape::Box(m, m),
                    "select_circle" => Shape::Circle(m, self.brush.circle),
                    _ => Shape::Lasso(vec![]),
                };
                self.start(Region { kind, how: if id == "select_circle" { How::Add } else { How::Set }, button: PointerButton::Primary, waiting: true, end: false, painted: false });
            }
            "add_menu" => {
                let items = self.add_items(app);
                self.open_menu("Add", items);
            }
            "context_menu" => {
                let (title, items) = self.context_items(app);
                self.open_menu(title, items);
            }
            "measure" => self.tool = if self.tool == Tool::Measure { Tool::Select } else { Tool::Measure },
            _ => return false,
        }
        let _ = ctx;
        true
    }
    pub fn see_through(&self) -> bool {
        if self.style.shading == Shading::Wire { self.style.xray_wire } else { self.style.xray }
    }
    pub fn set_shading(&mut self, s: Shading) {
        if self.style.shading != Shading::Wire {
            self.last_shading = self.style.shading;
        }
        self.style.shading = s;
        self.touch();
    }
    /// Keep the work of an agent in view until the person turns the view, and find the new content
    /// when a document was opened or everything was replaced.
    pub(super) fn follow(&mut self, app: &mut App, now: f64) {
        let first = self.seen.names.is_empty();
        let other = self.seen.document != app.documents && !first;
        if !(first || other || self.seen.news != app.news) || self.modal.is_some() {
            return;
        }
        (self.seen.news, self.seen.document) = (app.news, app.documents);
        let Ok((b, names, _)) = app.session.subject(None) else { return };
        if names.is_empty() {
            // wait for what comes next
            return;
        }
        if first {
            self.seen = Seen { nav: self.views[0].nav.clone(), subject: b, names, ..self.seen };
            return;
        }
        let gone = other || !self.seen.names.iter().any(|n| app.session.doc.objects.contains_key(&**n));
        let untouched = self.seen.nav == *self.views[0].goal();
        let old = self.seen.subject;
        let fits = old.contains(b.min) && old.contains(b.max) && b.radius() > old.radius() * 0.4;
        self.seen.names = names;
        if gone || untouched && !fits {
            self.views[0].nav.camera &= !gone;
            self.frame_box(0, &b, now);
            (self.seen.nav, self.seen.subject) = (self.views[0].goal().clone(), b);
        }
    }
    /// What an agent wants the person to see (`view.show`).
    pub fn show(&mut self, w: genga_ops::domains::view::Show, now: f64) {
        if let Some(s) = w.shading {
            self.set_shading(match &*s {
                "wireframe" => Shading::Wire,
                "material" => Shading::Material,
                "rendered" => Shading::Rendered,
                _ => Shading::Solid,
            });
        }
        let v = &mut self.views[0];
        let mut to = v.goal().clone();
        if let Some(d) = w.direction {
            to.rot = genga_core::look_rotation(-d);
            (to.ortho, to.auto_ortho) = (false, false);
        }
        if let Some(b) = w.frame {
            to.frame(&b, v.eye.area);
        }
        if let Some(c) = w.camera {
            to.camera = c;
        }
        v.turn_to(to, now);
    }
    /// Fly to a box so that it fills the view.
    pub fn frame_box(&mut self, k: usize, b: &Aabb, now: f64) {
        let v = &mut self.views[k];
        if v.nav.camera {
            // the camera stays; only the picture is centred
            (v.nav.cam_pan, v.nav.cam_zoom) = (V2::ZERO, 1.0);
            return;
        }
        let mut to = v.goal().clone();
        to.frame(b, v.eye.area);
        v.turn_to(to, now);
    }
    /// Everything visible (only the local view's objects when it is on).
    pub fn everything(&self, doc: &Doc) -> Aabb {
        let Some(p) = &self.prepared else { return Aabb::EMPTY };
        let all = |origin: bool| {
            let ok = |n: &String| self.local.as_ref().is_none_or(|l| l.contains(n));
            p.scene.objects.keys().filter(|n| ok(n)).fold(Aabb::EMPTY, |b, n| b.union(&self.reach(doc, n, origin)))
        };
        let solid = match &self.local {
            None => p.bounds,
            Some(l) => l.iter().fold(Aabb::EMPTY, |b, n| b.union(&p.scene.bounds_of(n))),
        };
        // lamps and cameras far away do not make the scene small
        let b = solid.union(&all(false));
        if b.is_empty() { all(true) } else { b }
    }
    fn local_view(&mut self, app: &mut App, k: usize, now: f64) {
        if self.local.take().is_some() {
            if let Some(n) = self.before_local.take() {
                self.views[k].turn_to(n, now);
            }
            return;
        }
        let s = &app.session.doc.selection;
        if s.objects.is_empty() {
            app.say(Info, "Select what should be shown alone");
            return;
        }
        self.local = Some(s.objects.iter().cloned().collect());
        self.before_local = Some(self.views[k].goal().clone());
        let b = self.selection_bounds(app);
        self.frame_box(k, &b, now);
    }
    /// Four views at once: top, front and right beside the free one.
    pub fn quad(&mut self, on: bool) {
        if !on {
            self.views.truncate(1);
            self.hot = 0;
            return;
        }
        let n = self.views[0].goal().clone();
        self.views.truncate(1);
        for s in [Side::Top, Side::Front, Side::Right] {
            let mut n = Nav { camera: false, ..n.clone() };
            n.look_from(s);
            n.ortho = true;
            self.views.push(View::new(n));
        }
    }
    fn camera_to_view(&mut self, app: &mut App, k: usize) {
        let Some(cam) = Self::camera_object(app) else {
            return app.say(Info, "The scene has no camera yet: add one with Shift+A");
        };
        let e = self.views[k].eye.clone();
        let mut pos = e.pos;
        if e.ortho {
            pos = self.views[k].nav.eye_point();
        }
        app.edit("Align Camera to View", |_| ());
        let r = app.session.set_matrix_world(&cam, Affine3A::from_rotation_translation(e.rot, pos));
        app.finish_edit();
        if let Err(e) = r {
            return app.say(Warning, e.to_string());
        }
        let v = &mut self.views[k];
        (v.nav.camera, v.nav.cam_pan, v.nav.cam_zoom, v.turn) = (true, V2::ZERO, 1.0, None);
    }

    // ------------------------------------------------------------ cursor

    pub(super) fn cursor_to(&mut self, app: &mut App, p: Vec3) {
        app.edit("Set 3D Cursor", |d| d.scene_mut().cursor_location = p);
        app.finish_edit();
        self.touch();
    }
    /// The 3D cursor goes to the surface under the mouse, or to its own depth.
    pub(super) fn put_cursor(&mut self, app: &mut App, m: Pos2) {
        let eye = self.eye().clone();
        let p = self.surface_at(m).map_or_else(|| eye.at_depth_of(m, app.session.doc.scene.cursor_location), |s| s.point);
        self.cursor_to(app, p);
    }
    /// What the mouse points at.
    pub(super) fn surface_at(&self, m: Pos2) -> Option<pick::Surface> {
        let (o, d) = self.eye().ray(m);
        let p = self.prepared.as_ref()?;
        let l = &self.local;
        pick::surfaces(p, o, d, &|i| i.display_type != DisplayType::Bounds && l.as_ref().is_none_or(|l| l.contains(&*i.object))).into_iter().next()
    }
    fn pivot_of(&self, app: &App, how: Pivot) -> Option<Vec3> {
        if how == Pivot::ActiveElement {
            return self.active_point(app);
        }
        let doc = &app.session.doc;
        let pts: Vec<Vec3> = if doc.selection.mode == Mode::Object { doc.selection.objects.iter().filter_map(|n| self.world_of(n)).map(|m| m.translation.into()).collect() } else { self.selected_points(app) };
        (!pts.is_empty()).then(|| pts.iter().sum::<Vec3>() / pts.len() as f32)
    }
    /// Put every selected thing where `f` says, from where it is.
    fn place_selection(&mut self, app: &mut App, label: &str, f: &dyn Fn(Vec3) -> Vec3) {
        let doc = &app.session.doc;
        if doc.selection.mode == Mode::Object {
            let list: Vec<(String, Affine3A)> = doc.selection.objects.iter().filter_map(|n| Some((n.clone(), self.world_of(n)?))).collect();
            if list.is_empty() {
                return app.say(Info, "Nothing is selected");
            }
            app.edit(label, |_| ());
            for (n, mut m) in list {
                m.translation = f(m.translation.into()).into();
                if let Err(e) = app.session.set_matrix_world(&n, m) {
                    app.say(Warning, e.to_string());
                }
            }
            return app.finish_edit();
        }
        let Some(n) = doc.selection.active.clone() else { return };
        let Some(m) = self.world_of(&n) else { return };
        let inv = m.inverse();
        let to = |p: Vec3| inv.transform_point3(f(m.transform_point3(p)));
        match doc.objects.get(&n).map(|o| o.data.clone()) {
            Some(ObjectData::Mesh(d)) => {
                app.edit(label, |doc| {
                    let Some(me) = doc.meshes.get_mut(&d) else { return };
                    let me = Arc::make_mut(me);
                    let p: Vec<Vec3> = me.positions.iter().enumerate().map(|(i, p)| if me.vert_select.get(i) == Some(&1) { to(*p) } else { *p }).collect();
                    genga_geo::edit::set_positions(me, p);
                });
            }
            Some(ObjectData::Curve(d)) => {
                let picks = self.curve_picks.clone();
                app.edit(label, |doc| {
                    let Some(c) = doc.curves.get_mut(&d) else { return };
                    let c = Arc::make_mut(c);
                    for (s, p, k) in picks {
                        let Some(q) = c.splines.get_mut(s as usize).and_then(|s| s.points.get_mut(p as usize)) else { continue };
                        if k == 0 {
                            let d = to(q.co) - q.co;
                            (q.co, q.handle_left, q.handle_right) = (q.co + d, q.handle_left + d, q.handle_right + d);
                        }
                    }
                });
            }
            _ => return app.say(Info, "This works on objects, meshes and curves"),
        }
        app.finish_edit();
    }

    // ------------------------------------------------------------ objects

    fn object_command(&mut self, id: &str, app: &mut App) -> bool {
        let doc = &app.session.doc;
        match id {
            "duplicate" => self.duplicate(app, false),
            "duplicate_linked" => self.duplicate(app, true),
            "edit_mode" => self.toggle_mode(app),
            "parent_menu" => {
                let Some(a) = doc.selection.active.clone() else {
                    app.say(Info, "Select the children, then the parent");
                    return true;
                };
                let kids: Vec<String> = doc.selection.objects.iter().filter(|n| **n != a).cloned().collect();
                let p = |keep: bool| json!({"objects": kids, "parent": a, "keep": keep});
                let mut items = vec![Item::op("Object", I::Object, "object.parent", p(true)), Item::op("Object (Move to Parent)", None, "object.parent", p(false))];
                if matches!(doc.objects.get(&a).map(|o| &o.data), Some(ObjectData::Armature(_))) {
                    items.push(Item::line());
                    items.push(Item::op("Armature with Automatic Weights", I::Armature, "armature.bind", json!({"armature": a, "objects": kids})));
                    items.push(Item::op("Armature with Empty Groups", I::Armature, "armature.bind", json!({"armature": a, "objects": kids, "method": "empty"})));
                    if let Some(b) = &doc.selection.active_bone {
                        items.push(Item::op(&format!("Bone \"{b}\""), I::Bone, "object.parent", json!({"objects": kids, "parent": a, "bone": b})));
                    }
                }
                items.push(Item::line());
                items.push(Item::op("Clear Parent", None, "object.unparent", json!({})));
                self.open_menu("Set Parent To", items);
            }
            "apply_menu" => {
                let a = |l: &str, p: Value| Item::op(l, None, "object.apply", p);
                let items = vec![
                    a("Location", json!({"location": true})),
                    a("Rotation", json!({"rotation": true})),
                    a("Scale", json!({"scale": true})),
                    a("All Transforms", json!({})),
                    a("Rotation & Scale", json!({"rotation": true, "scale": true})),
                    Item::line(),
                    Item::op("Visual Geometry to Mesh", I::Mesh, "object.convert", json!({})),
                    Item::op("Make Single User", None, "object.single_user", json!({})),
                ];
                self.open_menu("Apply", items);
            }
            "collection_menu" => {
                if doc.selection.objects.is_empty() {
                    app.say(Info, "Nothing is selected");
                    return true;
                }
                let mut items = vec![Item::run("New Collection…", I::Collection, |_, a| {
                    let objects: Vec<String> = a.session.doc.selection.objects.iter().cloned().collect();
                    a.open_form("collection.add", json!({"name": "Collection", "objects": objects}));
                })];
                items.push(Item::line());
                items.extend(doc.collections.keys().take(60).map(|c| Item::op(c, I::Collection, "collection.link", json!({"collection": c}))));
                self.open_menu("Move to Collection", items);
            }
            "hide_others" => {
                let keep = &doc.selection.objects;
                let others: Vec<&String> = self.prepared.as_ref().unwrap().scene.objects.iter().filter(|(n, o)| o.visible && !keep.contains(*n)).map(|o| o.0).collect();
                if !others.is_empty() {
                    app.run("object.hide", json!({"objects": others, "hide": true}));
                }
            }
            "link_menu" => {
                let i = |l: &str, ic: I, what: &'static str| Item::run(l, ic, move |v, a| v.link_from_active(a, what));
                let items = vec![i("Object Data", I::Mesh, "data"), i("Materials", I::Material, "materials"), i("Modifiers", I::Modifier, "modifiers"), i("Animation", I::Key, "animation"), i("Collections", I::Collection, "collections")];
                self.open_menu("Copy from Active", items);
            }
            "select_grouped" | "select_linked" => {
                let i = |l: &str, what: &'static str| Item::run(l, None, move |_, a| select_like(a, what));
                let items = if id == "select_grouped" {
                    vec![i("Children", "children"), i("Immediate Children", "kids"), i("Parent", "parent"), i("Siblings", "siblings"), i("Type", "type"), i("Collection", "collection"), i("Color", "color")]
                } else {
                    vec![i("Object Data", "data"), i("Material", "material"), i("Instance Collection", "instance")]
                };
                self.open_menu(if id == "select_grouped" { "Select Grouped" } else { "Select Linked" }, items);
            }
            _ => return false,
        }
        true
    }
    fn toggle_mode(&mut self, app: &mut App) {
        let sel = &app.session.doc.selection;
        if sel.mode != Mode::Object {
            return self.set_mode(app, Mode::Object);
        }
        let Some(n) = sel.active.clone() else { return app.say(Info, "Select an object first") };
        match app.session.doc.objects.get(&n).map(|o| &o.data) {
            Some(ObjectData::Mesh(_) | ObjectData::Curve(_) | ObjectData::Armature(_)) => self.set_mode(app, Mode::Edit),
            Some(ObjectData::Font(_)) => app.say(Info, "Edit the words of a text object in the Properties editor"),
            _ => app.say(Info, format!("\"{n}\" has nothing to edit inside")),
        }
    }
    pub fn set_mode(&mut self, app: &mut App, m: Mode) {
        let from = app.session.doc.selection.mode;
        if from == m {
            return;
        }
        let v = serde_json::to_value(m).unwrap_or_default();
        if app.run("object.mode", json!({"mode": v})).is_some() {
            (self.active_part, self.shown_part) = (None, None);
            self.curve_picks.clear();
            self.bone_ends.clear();
            if !self.tool_fits(app, self.tool) {
                self.tool = Tool::Select;
            }
        }
    }
    pub(super) fn tool_fits(&self, app: &App, t: Tool) -> bool {
        let mesh = edited(&app.session.doc).is_some();
        match t {
            Tool::Extrude => app.session.doc.selection.mode == Mode::Edit,
            Tool::Inset | Tool::Bevel | Tool::LoopCut | Tool::Knife | Tool::Bisect => mesh,
            _ => true,
        }
    }
    pub(super) fn mode_items(&self, app: &App) -> Vec<Item> {
        let doc = &app.session.doc;
        let now = doc.selection.mode;
        let Some(o) = doc.selection.active.as_ref().and_then(|n| doc.objects.get(n)) else { return vec![] };
        MODES.iter().filter(|(m, ..)| fits(&o.data, *m)).map(|(m, l, i)| Item::run(l, *i, move |v, a| v.set_mode(a, *m)).on(now == *m)).collect()
    }
    /// Copies that hang on the mouse; one step in the history, however far they are moved.
    fn duplicate(&mut self, app: &mut App, linked: bool) {
        if app.session.doc.selection.objects.is_empty() {
            return app.say(Info, "Nothing is selected");
        }
        app.finish_edit();
        let before = app.session.doc.clone();
        let p = json!({ "linked": linked });
        if let Err(e) = app.session.sub("object.duplicate", p.clone()) {
            app.session.doc = before;
            return app.say(Warning, e.to_string());
        }
        // one step at the end, together with the move
        let after = app.session.doc.clone();
        app.session.undo();
        app.session.doc = after;
        self.refresh(app);
        let made = transform::Made { op: "object.duplicate", params: p, before, label: if linked { "Duplicate Linked" } else { "Duplicate Objects" } };
        if !self.transform(app, Kind::Move, Start { made_by: Some(made), ..Default::default() }) {
            app.say(Warning, "The copies cannot be moved");
        }
    }
    /// Give the other selected objects what the active one has.
    fn link_from_active(&mut self, app: &mut App, what: &str) {
        let d = &app.session.doc;
        let Some((n, a)) = d.selection.active.as_ref().and_then(|n| Some((n.clone(), d.objects.get(n)?.clone()))) else { return };
        let others: Vec<String> = d.selection.objects.iter().filter(|o| **o != n).cloned().collect();
        if others.is_empty() {
            return app.say(Info, "Select the objects that should change, then the one to copy from");
        }
        let mut skipped = 0;
        app.edit("Copy from Active", |d| {
            let slots = d.mesh_of(&n).ok().map(|m| m.materials.clone());
            for o in &others {
                if what == "materials" {
                    match (&slots, d.mesh_of_mut(o)) {
                        (Some(s), Ok(m)) => m.materials = s.clone(),
                        _ => skipped += 1,
                    }
                    continue;
                }
                if what == "collections" {
                    for c in d.collections.values_mut() {
                        let has = c.objects.contains(&n);
                        if has != c.objects.contains(o) {
                            let c = Arc::make_mut(c);
                            if has { c.objects.push(o.clone()) } else { c.objects.retain(|x| x != o) }
                        }
                    }
                    continue;
                }
                let Ok(x) = d.object_mut(o) else { continue };
                match what {
                    "data" if std::mem::discriminant(&x.data) == std::mem::discriminant(&a.data) => x.data = a.data.clone(),
                    "data" => skipped += 1,
                    "modifiers" => x.modifiers = a.modifiers.clone(),
                    _ => x.animation = a.animation.clone(),
                }
            }
        });
        app.finish_edit();
        if skipped > 0 {
            app.say(Warning, format!("{skipped} of the objects are of another type and stay as they are"));
        }
    }

    // ------------------------------------------------------------ bones

    fn pose_command(&mut self, id: &str, app: &mut App) -> bool {
        let doc = &app.session.doc;
        let Some(name) = doc.selection.active.clone() else { return true };
        let bones: Vec<String> = doc.selection.bones.iter().cloned().collect();
        if bones.is_empty() && !matches!(id, "object_mode" | "paste" | "paste_flipped") {
            app.say(Info, "Select bones first");
            return true;
        }
        let frame = doc.scene.frame_current;
        let paths = |doc: &Doc, b: &str| {
            let mode = doc.objects.get(&name).and_then(|o| o.pose.bones.get(b).map(|p| p.rotation_mode)).unwrap_or_default();
            let r = if mode == RotationMode::Quaternion { "rotation_quaternion" } else { "rotation_euler" };
            [bone_path(b, "location"), bone_path(b, r), bone_path(b, "scale")]
        };
        match id {
            "object_mode" => self.set_mode(app, Mode::Object),
            "key" => {
                let mut fail = None;
                app.edit("Insert Keyframe", |d| {
                    for b in &bones {
                        // a bone that never moved has no pose entry yet
                        if let Ok(o) = d.object_mut(&name) {
                            o.pose.bones.entry(b.clone()).or_default();
                        }
                        for p in paths(d, b) {
                            fail = d.key_current(Kind_::Object, &name, &p, frame, Interpolation::Bezier).err().or(fail.take());
                        }
                    }
                });
                app.finish_edit();
                match fail {
                    Some(e) => app.say(Warning, e.to_string()),
                    None => app.say(Info, format!("Keyed {} bone{} at frame {frame}", bones.len(), if bones.len() == 1 { "" } else { "s" })),
                }
            }
            "unkey" => {
                let mut n = 0;
                app.edit("Delete Keyframes", |d| {
                    let action = d.objects.get(&name).and_then(|o| o.animation.action.clone());
                    let wanted: Vec<String> = bones.iter().flat_map(|b| paths(d, b)).collect();
                    if let Some(a) = action.and_then(|a| d.actions.get_mut(&a)) {
                        for c in Arc::make_mut(a).fcurves.iter_mut().filter(|c| wanted.contains(&c.data_path)) {
                            let had = c.keyframes.len();
                            c.keyframes.retain(|k| (k.frame - frame).abs() > 0.01);
                            n += had - c.keyframes.len();
                        }
                    }
                });
                app.finish_edit();
                app.say(Info, if n == 0 { "No keys here at this frame".to_string() } else { format!("Removed {n} keys") });
            }
            "clear_location" | "clear_rotation" | "clear_scale" => {
                app.edit("Clear Pose", |d| {
                    let Ok(o) = d.object_mut(&name) else { return };
                    for b in &bones {
                        let p = o.pose.bones.entry(b.clone()).or_default();
                        match id {
                            "clear_location" => p.location = Vec3::ZERO,
                            "clear_scale" => p.scale = Vec3::ONE,
                            _ => (p.rotation_quaternion, p.rotation_euler) = (Quat::IDENTITY, Vec3::ZERO),
                        }
                    }
                    for b in &bones {
                        let [l, r, s] = paths(d, b);
                        let path = match id {
                            "clear_location" => l,
                            "clear_scale" => s,
                            _ => r,
                        };
                        transform::auto_key(d, &name, &path);
                    }
                });
                app.finish_edit();
            }
            "copy" => {
                let pose: IndexMap<String, PoseBone> = doc.objects.get(&name).map(|o| bones.iter().map(|b| (b.clone(), o.pose.bones.get(b).cloned().unwrap_or_default())).collect()).unwrap_or_default();
                app.say(Info, format!("Copied the pose of {} bones", pose.len()));
                app.egui.data_mut(|d| d.insert_temp(pose_id(), pose));
            }
            "paste" | "paste_flipped" => {
                let Some(pose) = app.egui.data(|d| d.get_temp::<IndexMap<String, PoseBone>>(pose_id())) else {
                    app.say(Info, "Copy a pose first");
                    return true;
                };
                let flip = id == "paste_flipped";
                app.edit("Paste Pose", |d| {
                    let known: Vec<String> = match d.objects.get(&name).map(|o| &o.data) {
                        Some(ObjectData::Armature(a)) => d.armature(a).map(|a| a.bones.keys().cloned().collect()).unwrap_or_default(),
                        _ => vec![],
                    };
                    for (b, p) in &pose {
                        let to = if flip { genga_geo::edit::mirror_name(b) } else { b.clone() };
                        if !known.contains(&to) {
                            continue;
                        }
                        let mut p = p.clone();
                        if flip {
                            p.location.x = -p.location.x;
                            let q = p.rotation_quaternion;
                            p.rotation_quaternion = Quat::from_xyzw(q.x, -q.y, -q.z, q.w);
                            p.rotation_euler = vec3(p.rotation_euler.x, -p.rotation_euler.y, -p.rotation_euler.z);
                        }
                        if let Ok(o) = d.object_mut(&name) {
                            let old = o.pose.bones.entry(to.clone()).or_default();
                            (old.location, old.rotation_quaternion, old.rotation_euler, old.scale, old.rotation_mode) = (p.location, p.rotation_quaternion, p.rotation_euler, p.scale, p.rotation_mode);
                        }
                        for path in paths(d, &to) {
                            transform::auto_key(d, &name, &path);
                        }
                    }
                });
                app.finish_edit();
            }
            _ => return false,
        }
        true
    }

    /// Entries of the right-click menu.
    fn context_items(&self, app: &App) -> (&'static str, Vec<Item>) {
        let c = |id: &'static str| match app.keymap.get(id) {
            Some(c) => Item::cmd(c.label, c.icon, id),
            None => Item::line(),
        };
        let o = |l: &str, op: &'static str, p: Value| Item::op(l, None, op, p);
        let doc = &app.session.doc;
        match doc.selection.mode {
            Mode::Edit if edited(doc).is_some() => match doc.scene.tool.mesh_select_mode {
                [true, ..] => ("Vertex", tools::vertex_items()),
                [_, true, _] => ("Edge", tools::edge_items()),
                _ => ("Face", tools::face_items()),
            },
            Mode::Edit => ("Edit", vec![c("mesh.extrude"), c("mesh.duplicate"), c("mesh.delete_menu"), Item::line(), c("view3d.select_all"), c("view3d.select_invert")]),
            Mode::Pose => ("Pose", vec![c("pose.key"), c("pose.unkey"), Item::line(), c("pose.clear_location"), c("pose.clear_rotation"), c("pose.clear_scale"), Item::line(), c("pose.copy"), c("pose.paste"), c("pose.paste_flipped")]),
            _ if doc.selection.objects.is_empty() => ("View", vec![Item::sub("Add", None, self.add_items(app)), Item::line(), c("view3d.frame_all"), c("view3d.camera"), c("view3d.select_all"), c("object.show")]),
            _ => (
                "Object",
                vec![
                    o("Shade Smooth", "object.shade", json!({"smooth": true})),
                    o("Shade Smooth by Angle", "object.shade", json!({"smooth": true, "angle": 30})),
                    o("Shade Flat", "object.shade", json!({"smooth": false})),
                    Item::line(),
                    c("object.duplicate"),
                    c("object.duplicate_linked"),
                    c("object.join"),
                    c("object.rename"),
                    Item::sub("Set Origin", I::Pivot, vec![o("Origin to Geometry", "object.origin", json!({"to": "center"})), o("Origin to Bottom", "object.origin", json!({"to": "bottom"})), o("Origin to Center of Mass", "object.origin", json!({"to": "mass"})), o("Origin to 3D Cursor", "object.origin", json!({"to": "cursor"}))]),
                    c("object.mirror"),
                    o("Convert to Mesh", "object.convert", json!({})),
                    o("Drop to the Ground", "place.drop", json!({})),
                    Item::line(),
                    c("object.parent_menu"),
                    c("object.collection_menu"),
                    c("object.apply_menu"),
                    Item::line(),
                    c("object.hide"),
                    c("object.delete"),
                ],
            ),
        }
    }
}
use genga_core::Kind as Kind_;

pub const PIVOTS: [(Pivot, &str); 5] = [(Pivot::BoundingBoxCenter, "Bounding Box Center"), (Pivot::Cursor, "3D Cursor"), (Pivot::IndividualOrigins, "Individual Origins"), (Pivot::MedianPoint, "Median Point"), (Pivot::ActiveElement, "Active Element")];
pub const ORIENTATIONS: [(Orientation, &str); 5] = [(Orientation::Global, "Global"), (Orientation::Local, "Local"), (Orientation::Normal, "Normal"), (Orientation::View, "View"), (Orientation::Cursor, "Cursor")];
pub const FALLOFFS: [(Falloff, &str); 8] = [(Falloff::Smooth, "Smooth"), (Falloff::Sphere, "Sphere"), (Falloff::Root, "Root"), (Falloff::InverseSquare, "Inverse Square"), (Falloff::Sharp, "Sharp"), (Falloff::Linear, "Linear"), (Falloff::Constant, "Constant"), (Falloff::Random, "Random")];
pub const MODES: [(Mode, &str, I); 6] = [(Mode::Object, "Object Mode", I::Object), (Mode::Edit, "Edit Mode", I::Vertex), (Mode::Sculpt, "Sculpt Mode", I::Brush), (Mode::VertexPaint, "Vertex Paint", I::Paint), (Mode::WeightPaint, "Weight Paint", I::Paint), (Mode::Pose, "Pose Mode", I::Bone)];

/// Does this kind of object have that mode?
pub fn fits(d: &ObjectData, m: Mode) -> bool {
    match m {
        Mode::Object => true,
        Mode::Edit => matches!(d, ObjectData::Mesh(_) | ObjectData::Curve(_) | ObjectData::Armature(_)),
        Mode::Pose => matches!(d, ObjectData::Armature(_)),
        _ => matches!(d, ObjectData::Mesh(_)),
    }
}
fn bone_path(b: &str, p: &str) -> String {
    format!("pose.bones[\"{b}\"].{p}")
}
fn pose_id() -> egui::Id {
    egui::Id::unique("genga copied pose")
}
fn leave_camera_at(v: &mut Viewport, k: usize) {
    let w = &mut v.views[k];
    if w.nav.camera {
        w.turn = None;
        let e = w.eye.clone();
        leave_camera(&mut w.nav, &e);
    }
}
fn select_like(app: &mut App, what: &str) {
    let d = &app.session.doc;
    let Some(a) = d.selection.active.clone() else { return app.say(Info, "Select an object first") };
    let Some(x) = d.objects.get(&a).cloned() else { return };
    let of = |n: &str| d.objects.get(n);
    let mats = |n: &str| d.mesh_of(n).map(|m| m.materials.iter().flatten().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mine = mats(&a);
    let homes: Vec<&String> = d.collections.iter().filter(|c| c.1.objects.contains(&a)).map(|c| c.0).collect();
    let below = d.with_descendants(&a);
    let hits: Vec<String> = d
        .objects
        .iter()
        .filter(|(n, o)| match what {
            "children" => **n != a && below.contains(*n),
            "kids" => o.parent.as_ref() == Some(&a),
            "parent" => x.parent.as_ref() == Some(*n),
            "siblings" => o.parent == x.parent,
            "type" => std::mem::discriminant(&o.data) == std::mem::discriminant(&x.data),
            "collection" => homes.iter().any(|c| d.collections[*c].objects.contains(*n)),
            "color" => o.color == x.color,
            "data" => o.data.name().is_some() && o.data == x.data,
            "material" => mats(n).iter().any(|m| mine.contains(m)),
            _ => o.instance_collection.is_some() && o.instance_collection == of(&a).and_then(|o| o.instance_collection.clone()),
        })
        .map(|o| o.0.clone())
        .collect();
    if hits.is_empty() {
        return app.say(Info, "Nothing found");
    }
    let keep = matches!(what, "type" | "collection" | "color" | "data" | "material" | "siblings" | "instance");
    app.run("object.select", json!({"objects": hits, "action": if keep { "add" } else { "set" }}));
}

/// Walking through the scene with W A S D and the mouse.
struct Fly {
    view: usize,
    before: Nav,
    speed: f32,
    seen: Option<f64>,
    vel: Vec3,
}
impl Modal for Fly {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = &cx.i;
        if i.key(Key::Escape) || i.right {
            v.views[self.view].nav = self.before.clone();
            return Flow::Cancel;
        }
        if i.press || i.key(Key::Enter) {
            return Flow::Done;
        }
        if i.wheel != 0.0 {
            self.speed = (self.speed * 1.2f32.powf(i.wheel)).clamp(0.001, 10_000.0);
        }
        let dt = self.seen.map_or(0.0, |t| (cx.now - t) as f32).clamp(0.0, 0.1);
        self.seen = Some(cx.now);
        let held = |k: Key| cx.ctx.input(|i| i.key_down(k)) as i32 as f32;
        let n = &mut v.views[self.view].nav;
        n.ortho = false;
        // looking around turns the head, not the world
        let eye = n.eye_point();
        n.rot = (Quat::from_rotation_z(-i.moved.x * 0.0035) * n.rot * Quat::from_rotation_x(-i.moved.y * 0.0035)).normalize();
        let way = vec3(held(Key::D) - held(Key::A), held(Key::E) - held(Key::Q), held(Key::S) - held(Key::W));
        let up = Vec3::Z * way.y;
        let fast = if i.mods.shift { 5.0 } else if i.mods.alt { 0.2 } else { 1.0 };
        let goal = (n.rot * vec3(way.x, 0.0, way.z) + up) * 3.0 * self.speed * fast;
        // starts and stops softly
        self.vel += (goal - self.vel) * (1.0 - (-dt * 12.0).exp());
        n.target = eye + self.vel * dt + n.rot * Vec3::NEG_Z * n.dist;
        Flow::Go
    }
    fn text(&self) -> String {
        format!("Fly   speed {:.2} m/s", self.speed * 3.0)
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("W A S D", "Move".into()), ("E Q", "Up / down".into()), ("Wheel", "Speed".into()), ("Shift", "Fast".into()), ("Click", "Stay here".into()), ("Esc", "Back".into())]
    }
    fn uses_wheel(&self) -> bool {
        true
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::Crosshair)
    }
}
