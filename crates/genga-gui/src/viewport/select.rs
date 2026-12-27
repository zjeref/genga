//! Selecting: clicks, boxes, circles and drawn shapes; loops, linked parts, growing.

use super::{frame::edited, overlay::*, pick::*, *};
use egui::{Color32, Stroke};
use genga_geo::{bvh::MeshBvh, select as sel, topo::Topo};
use std::{collections::HashSet, sync::mpsc};

/// What a selection does with the one there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Set,
    Add,
    Take,
    Toggle,
}
/// Points around the mouse in which lines and vertices are found.
const REACH: f32 = 14.0;

fn same_shape(a: &Mesh, b: &Mesh) -> bool {
    a.positions.ptr_eq(&b.positions) && a.corner_verts.ptr_eq(&b.corner_verts)
}

impl Viewport {
    /// Mouse without a running tool: hover, click, start of a drag.
    pub(super) fn mouse_input(&mut self, resp: &egui::Response, app: &mut App, ctx: &egui::Context, now: f64) {
        let Some(m) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let i = ctx.input(Input::read);
        let over = resp.contains_pointer() && self.free(m);
        let mode = app.session.doc.selection.mode;
        if matches!(mode, Mode::Sculpt | Mode::VertexPaint | Mode::WeightPaint) {
            if over && i.press && !i.mods.alt {
                self.stroke(app, m, &i);
            }
            return;
        }
        let hover = if over && self.press.is_none() { self.gizmo_at(app, m) } else { None };
        if over && hover.is_some() {
            ctx.request_repaint();
        }
        if self.press.is_none() {
            self.hover = hover;
        }
        if resp.is_pointer_button_down_on() && i.press && over {
            self.press = Some((m, i.mods.alt));
            if let Some(part) = self.hover {
                self.press = None;
                self.drag_gizmo(app, part, m, now);
                return;
            }
            if self.start_tool(app, m, ctx, now) {
                self.press = None;
                return;
            }
        }
        // ctrl + right drag draws a shape
        if over && ctx.input(|i| i.pointer.button_pressed(PointerButton::Secondary)) && i.mods.ctrl {
            self.start(Region { kind: Kind::Lasso(vec![m]), how: if i.mods.shift { How::Take } else { How::Set }, button: PointerButton::Secondary, waiting: false, end: false, painted: false });
            return;
        }
        if over && resp.secondary_clicked() {
            if i.mods.shift {
                self.put_cursor(app, m);
            } else {
                self.command("view3d.context_menu", app);
            }
            return;
        }
        if let Some((from, _)) = self.press {
            if i.down && (m - from).length() > 4.0 {
                self.press = None;
                let how = if i.mods.shift { How::Add } else if i.mods.ctrl { How::Take } else { How::Set };
                let kind = match self.tool {
                    Tool::Lasso => Kind::Lasso(vec![from, m]),
                    Tool::Circle => Kind::Circle(m, self.brush.circle),
                    _ => Kind::Box(from, m),
                };
                self.start(Region { kind, how, button: PointerButton::Primary, waiting: false, end: false, painted: false });
            } else if i.release {
                self.press = None;
                let double = resp.double_clicked() && mode == Mode::Edit;
                self.click(app, from, i.mods, double);
            } else if !i.down {
                self.press = None;
            }
        }
    }
    /// In edit mode Alt+click selects loops, so it does not turn the view (unless it drags).
    pub(super) fn alt_click_selects(&self, app: &App) -> bool {
        app.session.doc.selection.mode == Mode::Edit && edited(&app.session.doc).is_some()
    }

    // ------------------------------------------------------------ objects

    fn selectable<'a>(&'a self, doc: &'a Doc) -> impl Fn(&str) -> bool + Sync + 'a {
        let local = self.local.as_ref();
        move |n: &str| doc.objects.get(n).is_some_and(|o| !o.hide_select) && local.is_none_or(|l| l.contains(n))
    }
    /// Objects under a point of the screen, nearest first.
    pub fn objects_at(&self, app: &App, m: Pos2) -> Vec<String> {
        let Some(p) = &self.prepared else { return vec![] };
        let eye = self.eye();
        let ok = self.selectable(&app.session.doc);
        let (o, d) = eye.ray(m);
        let wires = self.style.shading == Shading::Wire;
        let wire = move |i: &EvalInstance| i.display_type == DisplayType::Bounds || i.display_type == DisplayType::Wire && !wires;
        let hits = surfaces(p, o, d, &|i| ok(&i.object) && !wire(i));
        // along the ray, whatever the view: metres in front of the eye
        let depth = |t: f32| if eye.ortho { t - 0.5 / eye.proj.z_axis.z } else { t };
        let mut found: Vec<(f32, String)> = hits.iter().map(|h| (depth(h.depth), p.scene.instances[h.instance as usize].object.to_string())).collect();
        for (w, dist, z) in self.views[self.hot].over.pick(eye, m, 7.0) {
            if let Who::Object(n) = w {
                if ok(n) {
                    // a line under the mouse wins over the surface it lies on
                    found.push((z - dist.max(0.5).recip() * eye.point_size(eye.at_depth_of(m, Vec3::ZERO)) * 6.0 - z.abs() * 0.01, n.clone()));
                }
            }
        }
        if self.style.shading == Shading::Wire {
            // only lines count: nearest line of a mesh to the mouse
            let near = self.wire_at(app, m);
            if !near.is_empty() {
                return near;
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut names: IndexSet<String> = IndexSet::new();
        names.extend(found.into_iter().map(|f| f.1));
        names.into_iter().collect()
    }
    fn wire_at(&self, app: &App, m: Pos2) -> Vec<String> {
        let p = self.prepared.as_ref().unwrap();
        let eye = self.eye();
        let ok = self.selectable(&app.session.doc);
        let mut v: Vec<(f32, String)> = vec![];
        for (n, e) in &p.scene.objects {
            let Some(mesh) = e.mesh.as_ref().filter(|_| e.visible && ok(n)) else { continue };
            let near = MeshView { mesh, to_world: e.matrix_world, eye, bvh: None, hidden: Default::default() }.edge(m, 8.0);
            if let Some((_, d)) = near {
                v.push((d, n.clone()));
            }
        }
        for (w, d, _) in self.views[self.hot].over.pick(eye, m, 8.0) {
            if let Who::Object(n) = w {
                if ok(n) {
                    v.push((d, n.clone()));
                }
            }
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let names: IndexSet<String> = v.into_iter().map(|x| x.1).collect();
        names.into_iter().collect()
    }

    pub(super) fn click(&mut self, app: &mut App, m: Pos2, mods: Modifiers, double: bool) {
        match app.session.doc.selection.mode {
            Mode::Object => self.click_object(app, m, mods),
            Mode::Edit if edited(&app.session.doc).is_some() => self.click_mesh(app, m, mods, double),
            _ => self.click_part(app, m, mods),
        }
    }
    fn click_object(&mut self, app: &mut App, m: Pos2, mods: Modifiers) {
        let under = self.objects_at(app, m);
        let sel = &app.session.doc.selection;
        // clicking again goes to what lies behind
        let again = self.clicked.as_ref().is_some_and(|(p, l)| (*p - m).length() < 4.0 && *l == under);
        let pick = match (&sel.active, again && !mods.shift) {
            (Some(a), true) if sel.objects.contains(a) => under.iter().position(|n| n == a).map_or(0, |i| (i + 1) % under.len().max(1)),
            _ => 0,
        };
        self.clicked = Some((m, under.clone()));
        match under.get(pick) {
            Some(n) => {
                let (is, active) = (sel.objects.contains(n), sel.active.as_deref() == Some(n));
                if !mods.shift && is && active && sel.objects.len() == 1 {
                    return;
                }
                // Shift on a selected object first makes it the active one, then lets it go
                let action = if !mods.shift { "set" } else if is && active { "remove" } else { "add" };
                app.run("object.select", json!({ "objects": [n], "action": action }));
            }
            None if !mods.shift && !sel.objects.is_empty() => {
                app.run("object.select", json!({ "action": "none" }));
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ parts of a mesh

    /// Index of the edited mesh for sight lines; `None` with X-ray.
    pub(super) fn sight(&mut self, m: &Arc<Mesh>) -> Option<Arc<MeshBvh>> {
        if self.style.xray || self.style.shading == Shading::Wire {
            return None;
        }
        self.bvh_of(m)
    }
    pub(super) fn bvh_of(&mut self, m: &Arc<Mesh>) -> Option<Arc<MeshBvh>> {
        if m.face_count() == 0 {
            return None;
        }
        // the same shape with another selection needs no new index
        if self.bvh.as_ref().is_none_or(|b| !same_shape(&b.0, m)) {
            let ready = self.bvh_job.take().filter(|j| same_shape(&j.0, m)).and_then(|j| j.1.recv().ok());
            self.bvh = Some((m.clone(), Arc::new(ready.unwrap_or_else(|| MeshBvh::new(m)))));
        }
        self.bvh.as_ref().map(|b| b.1.clone())
    }
    /// The index of a big mesh takes a second: begin before the first click needs it.
    pub(super) fn index_early(&mut self, m: &Arc<Mesh>) {
        let has = self.bvh.as_ref().is_some_and(|b| same_shape(&b.0, m)) || self.bvh_job.as_ref().is_some_and(|j| same_shape(&j.0, m));
        if has || m.face_count() < 20_000 || self.modal.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let mesh = m.clone();
        std::thread::spawn(move || tx.send(MeshBvh::new(&mesh)));
        self.bvh_job = Some((m.clone(), rx));
    }
    /// Look at the edited mesh with a function that finds something in it.
    pub(super) fn in_mesh<R>(&mut self, app: &App, f: impl FnOnce(&MeshView) -> R) -> Option<R> {
        let (name, m) = edited(&app.session.doc).map(|(n, m)| (n.to_string(), m.clone()))?;
        let bvh = self.sight(&m);
        let to_world = self.world_of(&name)?;
        let eye = self.eye().clone();
        Some(f(&MeshView { mesh: &m, to_world, eye: &eye, bvh, hidden: Hidden::of(&m) }))
    }
    /// The vertex, edge or face under the mouse, of the kinds that are switched on.
    pub fn part_at(&mut self, app: &App, m: Pos2) -> Option<(Domain, u32)> {
        let [vm, em, fm] = app.session.doc.scene.tool.mesh_select_mode;
        self.in_mesh(app, |v| {
            let mut best: Option<(f32, Domain, u32)> = None;
            let mut take = |d: f32, k: Domain, i: u32| {
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, k, i));
                }
            };
            let wide = if vm as u8 + em as u8 + fm as u8 == 1 { 60.0 } else { REACH };
            if vm {
                v.vert(m, wide).into_iter().for_each(|(i, d)| take(d - 4.0, Domain::Point, i));
            }
            if em {
                v.edge(m, wide).into_iter().for_each(|(i, d)| take(d, Domain::Edge, i));
            }
            if fm {
                v.face(m).into_iter().for_each(|(i, _)| take(if vm || em { REACH * 0.6 } else { 0.0 }, Domain::Face, i));
            }
            best.map(|b| (b.1, b.2))
        })
        .flatten()
    }
    fn click_mesh(&mut self, app: &mut App, m: Pos2, mods: Modifiers, double: bool) {
        if mods.alt || double {
            return self.click_loop(app, m, mods);
        }
        let Some((k, i)) = self.part_at(app, m) else {
            if !mods.shift && !mods.ctrl {
                self.set_mesh_selection(app, "Select None", |t| Some((Domain::Point, vec![false; t.m.vert_count()])));
            }
            return;
        };
        if let (true, Some((a, from))) = (mods.ctrl, self.active_part.filter(|a| a.0 == k)) {
            // Ctrl: the way from the active one
            return self.click_path(app, a, from, i);
        }
        let was = edited(&app.session.doc).is_some_and(|x| part_selected(x.1, k, i));
        let how = if mods.shift { How::Toggle } else { How::Set };
        self.active_part = if how == How::Toggle && was && self.active_part == Some((k, i)) { None } else { Some((k, i)) };
        let off = mods.shift && was;
        self.set_mesh_selection(app, "Select", move |t| {
            let mut mask = if how == How::Set { vec![false; sel::count(t.m, k)] } else { mask_of(t.m, k) };
            mask[i as usize] = !off;
            Some((k, mask))
        });
    }
    /// Alt+click: the loop of an edge; in face mode the band of faces. With Ctrl the ring across.
    fn click_loop(&mut self, app: &mut App, m: Pos2, mods: Modifiers) {
        let [vm, em, fm] = app.session.doc.scene.tool.mesh_select_mode;
        let faces = fm && !vm && !em;
        let Some(Some((e, _))) = self.in_mesh(app, |v| v.edge(m, 60.0)) else { return };
        let add = mods.shift;
        let ring = mods.ctrl;
        self.active_part = Some((Domain::Edge, e));
        self.set_mesh_selection(app, "Select Loop", move |t| {
            let k = if faces { Domain::Face } else { Domain::Edge };
            let mut mask = if add { mask_of(t.m, k) } else { vec![false; sel::count(t.m, k)] };
            let list: Vec<u32> = if faces || ring {
                let (edges, across, _) = t.edge_ring(e);
                if faces { across } else { edges }
            } else {
                t.edge_loop(e).0
            };
            let all = add && list.iter().all(|i| mask[*i as usize]);
            list.iter().for_each(|i| mask[*i as usize] = !all);
            Some((k, mask))
        });
    }
    fn click_path(&mut self, app: &mut App, k: Domain, from: u32, to: u32) {
        self.active_part = Some((k, to));
        self.set_mesh_selection(app, "Select Path", move |t| {
            let mut mask = mask_of(t.m, k);
            for i in path(t, k, from, to) {
                mask[i as usize] = true;
            }
            Some((k, mask))
        });
    }
    /// Change what is selected in the edited mesh, as one undo step.
    pub(super) fn set_mesh_selection(&mut self, app: &mut App, label: &str, f: impl FnOnce(&Topo) -> Option<(Domain, Vec<bool>)>) {
        let Some((name, m)) = edited(&app.session.doc).map(|(n, m)| (n.to_string(), m.clone())) else { return };
        let t = Topo::new(&m);
        let Some((k, mut mask)) = f(&t) else { return };
        // hidden parts stay out
        let h = Hidden::of(&m);
        for (i, x) in mask.iter_mut().enumerate() {
            *x &= !match k {
                Domain::Edge => h.edge(i),
                Domain::Face => h.face(i),
                _ => h.vert(i),
            };
        }
        app.finish_edit();
        app.edit(label, |d| {
            if let Ok(m) = d.mesh_of_mut(&name) {
                sel::set_selection(m, &mask, k);
            }
        });
        app.finish_edit();
        self.touch();
    }

    // ------------------------------------------------------------ bones and curve points

    fn click_part(&mut self, app: &mut App, m: Pos2, mods: Modifiers) {
        let eye = self.eye();
        let hits: Vec<Who> = self.views[self.hot].over.pick(eye, m, 12.0).into_iter().map(|h| h.0.clone()).collect();
        // ends of bones and points before whole bones
        let who = hits.iter().find(|w| matches!(w, Who::Bone(_, _, 1 | 2) | Who::Curve(..))).or(hits.iter().find(|w| matches!(w, Who::Bone(..)))).cloned();
        self.pick_parts(app, who.into_iter().collect(), if mods.shift { How::Toggle } else { How::Set });
    }
    fn pick_parts(&mut self, app: &mut App, who: Vec<Who>, how: How) {
        let mut sel = app.session.doc.selection.clone();
        if how == How::Set {
            sel.bones.clear();
            sel.active_bone = None;
            self.bone_ends.clear();
            self.curve_picks.clear();
        }
        for w in who {
            match w {
                Who::Curve(s, p, k) => {
                    let id = (s, p, k);
                    match how {
                        How::Take => _ = self.curve_picks.remove(&id),
                        How::Toggle if self.curve_picks.contains(&id) => _ = self.curve_picks.remove(&id),
                        _ => _ = self.curve_picks.insert(id),
                    }
                }
                Who::Bone(_, b, part) if part > 0 && sel.mode == Mode::Edit => {
                    let id = (b, part);
                    match how {
                        How::Take => _ = self.bone_ends.remove(&id),
                        How::Toggle if self.bone_ends.contains(&id) => _ = self.bone_ends.remove(&id),
                        _ => _ = self.bone_ends.insert(id),
                    }
                }
                Who::Bone(_, b, _) => {
                    let on = sel.bones.contains(&b);
                    let off = how == How::Take || how == How::Toggle && on && sel.active_bone.as_ref() == Some(&b);
                    if off {
                        sel.bones.shift_remove(&b);
                        if sel.active_bone.as_ref() == Some(&b) {
                            sel.active_bone = sel.bones.last().cloned();
                        }
                    } else {
                        sel.bones.insert(b.clone());
                        sel.active_bone = Some(b);
                    }
                }
                Who::Object(_) => {}
            }
        }
        if app.session.doc.selection != sel {
            app.edit("Select", |d| d.selection = sel);
            app.finish_edit();
        }
        self.touch();
    }

    // ------------------------------------------------------------ shapes

    pub(super) fn select_shape(&mut self, app: &mut App, shape: &Shape2, how: How) {
        let doc = &app.session.doc;
        match doc.selection.mode {
            Mode::Object => {
                let Some(p) = self.prepared.clone() else { return };
                let found = {
                    let ok = self.selectable(doc);
                    let eye = self.eye();
                    let mut v = objects_in(&p, &self.views[self.hot].over, eye, shape, &|i| ok(&i.object));
                    v.retain(|n| ok(n));
                    v
                };
                let now = &doc.selection.objects;
                let same = match how {
                    How::Set => found == *now,
                    How::Add => found.is_subset(now),
                    _ => found.is_disjoint(now),
                };
                if same {
                    return;
                }
                let names: Vec<String> = found.into_iter().collect();
                let action = match how {
                    How::Set if names.is_empty() => {
                        app.run("object.select", json!({"action": "none"}));
                        return;
                    }
                    How::Set => "set",
                    How::Add => "add",
                    _ => "remove",
                };
                app.run("object.select", json!({ "objects": names, "action": action }));
            }
            Mode::Edit if edited(doc).is_some() => {
                let [vm, em, _] = doc.scene.tool.mesh_select_mode;
                let k = if vm { Domain::Point } else if em { Domain::Edge } else { Domain::Face };
                let brush = matches!(shape, Shape2::Circle(..));
                let Some(found) = self.in_mesh(app, |v| match k {
                    Domain::Point => v.verts_in(shape),
                    Domain::Edge => v.edges_in(shape, brush),
                    _ => v.faces_in(shape),
                }) else {
                    return;
                };
                if how != How::Set && !found.contains(&true) {
                    return;
                }
                self.set_mesh_selection(app, "Select", |t| {
                    let mut mask = if how == How::Set { vec![false; found.len()] } else { mask_of(t.m, k) };
                    mask.iter_mut().zip(&found).filter(|x| *x.1).for_each(|x| *x.0 = how != How::Take);
                    Some((k, mask))
                });
            }
            Mode::Edit | Mode::Pose => {
                let eye = self.eye();
                let o = &self.views[self.hot].over;
                let edit = doc.selection.mode == Mode::Edit;
                let mut found: HashSet<u32> = HashSet::new();
                for (a, b, w) in &o.picks {
                    if let (Some(a), Some(b)) = (eye.project(*a), eye.project(*b)) {
                        let whole = matches!(o.who[*w as usize], Who::Bone(_, _, 0));
                        if if whole && edit { false } else { shape.touches(a, b) } {
                            found.insert(*w);
                        }
                    }
                }
                let mut who: Vec<Who> = found.into_iter().map(|w| o.who[w as usize].clone()).filter(|w| !matches!(w, Who::Object(_))).collect();
                who.sort_by_key(|w| format!("{w:?}"));
                // both ends = the bone
                if edit {
                    let ends: HashSet<(String, u8)> = who.iter().filter_map(|w| if let Who::Bone(_, b, k) = w { Some((b.clone(), *k)) } else { None }).collect();
                    let whole: Vec<Who> = who.iter().filter_map(|w| if let Who::Bone(o, b, 1) = w { ends.contains(&(b.clone(), 2)).then(|| Who::Bone(o.clone(), b.clone(), 0)) } else { None }).collect();
                    who.extend(whole);
                }
                self.pick_parts(app, who, how);
            }
            _ => {}
        }
    }

    /// All, none or the opposite.
    pub fn select_all(&mut self, app: &mut App, action: &str) {
        let doc = &app.session.doc;
        match doc.selection.mode {
            Mode::Object => {
                let ok = self.selectable(doc);
                let scene = &self.prepared.as_ref().unwrap().scene;
                let all: Vec<String> = scene.objects.iter().filter(|(n, o)| o.visible && ok(n)).map(|o| o.0.to_string()).collect();
                let p = match action {
                    "none" => json!({"action": "none"}),
                    "invert" => json!({"action": "set", "objects": all.iter().filter(|n| !doc.selection.objects.contains(*n)).collect::<Vec<_>>()}),
                    _ => json!({"action": "add", "objects": all}),
                };
                drop(ok);
                // the active object stays the active one
                let active = doc.selection.active.clone().filter(|_| action == "all");
                if p["objects"].as_array().is_some_and(|a| a.is_empty()) {
                    app.run("object.select", json!({"action": "none"}));
                    return;
                }
                app.run("object.select", p);
                if let Some(a) = active {
                    app.session.doc.selection.active = Some(a);
                }
            }
            Mode::Edit if edited(doc).is_some() => {
                let [vm, em, _] = doc.scene.tool.mesh_select_mode;
                let k = if vm { Domain::Point } else if em { Domain::Edge } else { Domain::Face };
                if action != "all" {
                    self.active_part = None;
                }
                let action = action.to_string();
                self.set_mesh_selection(app, "Select All", |t| {
                    let n = sel::count(t.m, k);
                    Some((
                        k,
                        match &*action {
                            "none" => vec![false; n],
                            "invert" => mask_of(t.m, k).into_iter().map(|x| !x).collect(),
                            _ => vec![true; n],
                        },
                    ))
                });
            }
            Mode::Edit | Mode::Pose => {
                let all = self.all_parts(app);
                let now: HashSet<String> = self.selected_parts(app).iter().map(|w| format!("{w:?}")).collect();
                let who = match action {
                    "none" => vec![],
                    "invert" => all.into_iter().filter(|w| !now.contains(&format!("{w:?}"))).collect(),
                    _ => all,
                };
                self.pick_parts(app, who, How::Set);
            }
            _ => {}
        }
    }
    fn all_parts(&self, app: &App) -> Vec<Who> {
        let doc = &app.session.doc;
        let Some(n) = doc.selection.active.clone() else { return vec![] };
        match doc.objects.get(&n).map(|o| &o.data) {
            Some(ObjectData::Curve(c)) => doc.curve(c).map_or(vec![], |c| c.splines.iter().enumerate().flat_map(|(s, l)| (0..l.points.len()).map(move |p| Who::Curve(s as u32, p as u32, 0))).collect()),
            Some(ObjectData::Armature(a)) => doc.armature(a).map_or(vec![], |a| a.bones.iter().filter(|b| !b.1.hide).map(|b| Who::Bone(n.clone(), b.0.clone(), 0)).collect()),
            _ => vec![],
        }
    }
    fn selected_parts(&self, app: &App) -> Vec<Who> {
        let sel = &app.session.doc.selection;
        let n = sel.active.clone().unwrap_or_default();
        let curves = self.curve_picks.iter().map(|(s, p, k)| Who::Curve(*s, *p, *k));
        curves.chain(sel.bones.iter().map(|b| Who::Bone(n.clone(), b.clone(), 0))).collect()
    }

    /// Everything connected to what is selected, or to what is under the mouse.
    pub(super) fn select_linked(&mut self, app: &mut App, under: Option<Pos2>) {
        let at = match under {
            Some(m) => match self.part_at(app, m) {
                Some(p) => Some(p),
                None => return,
            },
            None => None,
        };
        self.set_mesh_selection(app, "Select Linked", move |t| {
            let (part, n) = genga_geo::topo::vert_islands(t.m);
            let mut on = vec![false; n];
            match at {
                Some((k, i)) => {
                    let v = match k {
                        Domain::Edge => t.m.edges[i as usize][0],
                        Domain::Face => t.m.face_verts(i as usize)[0],
                        _ => i,
                    };
                    on[part[v as usize] as usize] = true;
                }
                None => t.m.vert_select.iter().zip(&part).filter(|x| *x.0 != 0).for_each(|x| on[*x.1 as usize] = true),
            }
            let had = mask_of(t.m, Domain::Point);
            Some((Domain::Point, part.iter().zip(had).map(|(p, h)| on[*p as usize] || h).collect()))
        });
    }
    pub(super) fn select_grow(&mut self, app: &mut App, more: bool) {
        let [vm, em, _] = app.session.doc.scene.tool.mesh_select_mode;
        let k = if vm { Domain::Point } else if em { Domain::Edge } else { Domain::Face };
        self.set_mesh_selection(app, if more { "Select More" } else { "Select Less" }, |t| {
            let now = mask_of(t.m, k);
            Some((k, if more { sel::more(t, &now, k) } else { sel::less(t, &now, k) }))
        });
    }
}

fn part_selected(m: &Mesh, k: Domain, i: u32) -> bool {
    match k {
        Domain::Edge => &m.edge_select,
        Domain::Face => &m.face_select,
        _ => &m.vert_select,
    }
    .get(i as usize)
    .is_some_and(|x| *x != 0)
}
pub fn mask_of(m: &Mesh, k: Domain) -> Vec<bool> {
    (0..sel::count(m, k) as u32).map(|i| part_selected(m, k, i)).collect()
}
/// Shortest way between two vertices, edges or faces over the mesh.
fn path(t: &Topo, k: Domain, a: u32, b: u32) -> Vec<u32> {
    use genga_geo::topo::{Over, shortest_path};
    match k {
        Domain::Face => shortest_path(t, Over::Faces, a, b).unwrap_or_default(),
        Domain::Edge => {
            // over the vertices, then the edges between them
            let v = shortest_path(t, Over::Verts, t.m.edges[a as usize][0], t.m.edges[b as usize][0]).unwrap_or_default();
            let between = |x: u32, y: u32| t.vert_edges()[x as usize].iter().copied().find(|e| t.m.edges[*e as usize].contains(&y));
            [a, b].into_iter().chain(v.windows(2).filter_map(|w| between(w[0], w[1]))).collect()
        }
        _ => shortest_path(t, Over::Verts, a, b).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------- drawing a shape

pub enum Kind {
    Box(Pos2, Pos2),
    Circle(Pos2, f32),
    Lasso(Vec<Pos2>),
}
/// Box, circle or lasso being drawn.
pub struct Region {
    pub kind: Kind,
    pub how: How,
    pub button: PointerButton,
    /// started by a key: waits for the mouse button
    pub waiting: bool,
    pub end: bool,
    /// a circle has already selected something in this stroke
    pub painted: bool,
}
impl Modal for Region {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        if cx.i.key(Key::Escape) || cx.i.right && self.button == PointerButton::Primary {
            return Flow::Cancel;
        }
        let down = cx.ctx.input(|i| i.pointer.button_down(self.button));
        if let Kind::Circle(at, r) = &mut self.kind {
            // stays until it is ended; every stroke paints
            *at = cx.m;
            if cx.i.wheel != 0.0 {
                *r = (*r * 1.12f32.powf(cx.i.wheel)).clamp(4.0, 600.0);
                v.brush.circle = *r;
            }
            if cx.i.key(Key::Enter) || cx.i.key(Key::C) {
                return Flow::Done;
            }
            let take = cx.i.mods.ctrl || cx.i.mods.shift && self.waiting || cx.ctx.input(|i| i.pointer.middle_down());
            if down || cx.ctx.input(|i| i.pointer.middle_down()) {
                let how = if take { How::Take } else if self.how == How::Set && !self.painted { How::Set } else { How::Add };
                v.select_shape(cx.app, &Shape2::Circle(cx.m, *r), how);
                self.painted = true;
            } else if !self.waiting {
                return Flow::Done;
            }
            return Flow::Go;
        }
        if self.waiting {
            if cx.i.press {
                self.waiting = false;
                self.kind = match self.kind {
                    Kind::Lasso(_) => Kind::Lasso(vec![cx.m]),
                    _ => Kind::Box(cx.m, cx.m),
                };
                self.how = if cx.i.mods.shift { How::Add } else if cx.i.mods.ctrl { How::Take } else { How::Set };
            } else if let Kind::Box(a, b) = &mut self.kind {
                (*a, *b) = (cx.m, cx.m);
            }
            return Flow::Go;
        }
        match &mut self.kind {
            Kind::Box(_, b) => *b = cx.m,
            Kind::Lasso(p) => {
                if p.last().is_none_or(|l| (*l - cx.m).length() > 3.0) {
                    p.push(cx.m);
                }
            }
            Kind::Circle(..) => {}
        }
        if down {
            return Flow::Go;
        }
        let shape = match &self.kind {
            Kind::Box(a, b) => Shape2::Box(Rect::from_two_pos(*a, *b)),
            Kind::Lasso(p) if p.len() > 2 => Shape2::Lasso(p.clone()),
            _ => return Flow::Cancel,
        };
        v.select_shape(cx.app, &shape, self.how);
        Flow::Done
    }
    fn paint(&self, v: &Viewport, _eye: &Eye, p: &egui::Painter) {
        let (dark, light) = (Stroke::new(1.0, Color32::from_black_alpha(160)), Stroke::new(1.0, Color32::from_white_alpha(230)));
        let dashed = |pts: Vec<Pos2>| {
            p.add(egui::Shape::line(pts.clone(), dark));
            p.extend(egui::Shape::dashed_line(&pts, light, 4.0, 4.0));
        };
        match &self.kind {
            Kind::Box(a, _) if self.waiting => {
                // cross hair over the whole view
                dashed(vec![egui::pos2(v.area.left(), a.y), egui::pos2(v.area.right(), a.y)]);
                dashed(vec![egui::pos2(a.x, v.area.top()), egui::pos2(a.x, v.area.bottom())]);
            }
            Kind::Box(a, b) => {
                let r = Rect::from_two_pos(*a, *b);
                p.rect_filled(r, 0.0, Color32::from_white_alpha(10));
                dashed(vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()]);
            }
            Kind::Circle(c, r) => {
                p.circle_filled(*c, *r, Color32::from_white_alpha(8));
                dashed((0..=48).map(|i| *c + v2((i as f32 / 48.0 * std::f32::consts::TAU).cos(), (i as f32 / 48.0 * std::f32::consts::TAU).sin()) * *r).collect());
            }
            Kind::Lasso(q) if q.len() > 1 => {
                let mut l = q.clone();
                l.push(q[0]);
                dashed(l);
            }
            _ => {}
        }
    }
    fn text(&self) -> String {
        match self.kind {
            Kind::Circle(_, r) => format!("Circle Select   Radius {r:.0}"),
            Kind::Box(..) => "Box Select".into(),
            Kind::Lasso(_) => "Lasso Select".into(),
        }
    }
    fn hints(&self) -> Vec<Hint> {
        match self.kind {
            Kind::Circle(..) => vec![("Left mouse", "Select".into()), ("Ctrl", "Deselect".into()), ("Wheel", "Size".into()), ("Enter", "Done".into())],
            _ => vec![("Shift", "Add".into()), ("Ctrl", "Take Away".into()), ("Esc", "Cancel".into())],
        }
    }
    fn uses_wheel(&self) -> bool {
        matches!(self.kind, Kind::Circle(..))
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::Crosshair)
    }
}
