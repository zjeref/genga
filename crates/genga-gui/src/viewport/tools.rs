//! Modelling tools of edit mode. A tool shows its result while the mouse moves, computed from the
//! mesh as it was before; at the end the `mesh.*` operator makes it official ([`settle`]).

use super::{frame::{edited, number}, menus::Item, overlay::Overlay, select::mask_of, transform::{Kind, Lock, Made, Start, Typed}, *};
use crate::{icons::Icon as I, theme};
use app::MessageKind::{Info, Warning};
use egui::{Color32, Stroke};
use genga_geo::{bevel, edit, select as sel, topo::Topo};
use std::collections::HashSet;

/// Make a previewed change official: the operator runs from the state before, so that it can be
/// adjusted, repeated and seen by agents. When this build lacks it or it gives something else, what was
/// on the screen counts.
pub(super) fn settle(app: &mut App, label: &str, op: &str, params: Value, before: Doc, after: Doc) {
    if app.has_op(op) {
        app.session.doc = before.clone();
        if let Ok(r) = app.session.call(op, params.clone()) {
            if same(&app.session.doc, &after) {
                app.note(op, params, "You", None);
                r.warnings.into_iter().for_each(|w| app.say(Warning, w));
                app.adjust = if app.prefs.adjust_box { forms::Form::adjust(&app.session) } else { None };
                return;
            }
            app.session.undo();
        }
    }
    app.session.doc = after;
    app.session.push_undo(label, before);
}
/// Do two documents show the same, as far as a tool can have changed it?
fn same(a: &Doc, b: &Doc) -> bool {
    if a.objects.len() != b.objects.len() || a.selection.objects.len() != b.selection.objects.len() {
        return false;
    }
    let near = |p: Vec3, q: Vec3| p.distance(q) <= 1e-4 * (1.0 + p.abs().max_element());
    if a.selection.mode != Mode::Edit {
        return b.selection.objects.iter().all(|n| matches!((a.objects.get(n), b.objects.get(n)), (Some(x), Some(y)) if near(x.location, y.location)));
    }
    let (Some((_, x)), Some((_, y))) = (edited(a), edited(b)) else { return false };
    x.vert_count() == y.vert_count() && x.face_count() == y.face_count() && x.positions.iter().zip(y.positions.iter()).all(|(p, q)| near(*p, *q))
}

/// Selected faces, edges and vertices as lists.
fn picked(m: &Mesh) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    (sel::selection(m, Domain::Face), sel::selection(m, Domain::Edge), sel::selection(m, Domain::Point))
}

impl Viewport {
    pub(super) fn edit_command(&mut self, id: &str, app: &mut App, ctx: &egui::Context, now: f64) -> bool {
        let doc = &app.session.doc;
        if id == "object_mode" {
            self.set_mode(app, Mode::Object);
            return true;
        }
        if doc.selection.mode != Mode::Edit {
            app.say(Info, "This works in edit mode (Tab)");
            return true;
        }
        if edited(doc).is_none() {
            return self.part_command(id, app);
        }
        let op = |app: &mut App, op: &str, p: Value| mesh_op(app, op, p);
        match id {
            "mode_vertex" | "mode_edge" | "mode_face" => {
                let k = ["mode_vertex", "mode_edge", "mode_face"].iter().position(|x| *x == id).unwrap();
                let add = ctx.input(|i| i.modifiers.shift);
                self.element_mode(app, k, add);
            }
            "extrude" => self.extrude(app, None),
            "extrude_normals" => self.amount(app, What::Normals, None),
            "extrude_individual" => self.amount(app, What::Individual, None),
            "extrude_menu" => {
                let c = |l: &str, id| Item::cmd(l, None, id);
                let items = vec![c("Extrude Faces", "mesh.extrude"), c("Extrude Faces Along Normals", "mesh.extrude_normals"), c("Extrude Individual Faces", "mesh.extrude_individual")];
                self.open_menu("Extrude", items);
            }
            "inset" => self.amount(app, What::Inset { individual: false, boundary: true, depth: 0.0 }, None),
            "bevel" => self.amount(app, What::Bevel { verts: false, segments: self.bevel_segments, profile: 0.5, clamp: true }, None),
            "bevel_vertices" => self.amount(app, What::Bevel { verts: true, segments: self.bevel_segments, profile: 0.5, clamp: true }, None),
            "shrink_fatten" => self.amount(app, What::Fatten, None),
            "crease" => self.amount(app, What::Crease, None),
            "slide" => self.slide(app, None),
            "loop_cut" => {
                let Some((_, m)) = edited(&app.session.doc) else { return true };
                let m = m.clone();
                self.start(LoopCut { sides: sides(&m), mesh: m, edge: None, ring: vec![], closed: false, cuts: 1, typed: String::new() });
            }
            "knife" => self.start(Knife { lines: vec![vec![]], through: false, straight: false, next: None }),
            "bisect" => self.start(Bisect { from: None, to: self.mouse.unwrap_or_default() }),
            "rip" => self.rip(app),
            "fill" => op(app, "mesh.fill", json!({})),
            "bridge" => op(app, "mesh.bridge", json!({})),
            "subdivide" => op(app, "mesh.subdivide", json!({"cuts": 1})),
            "split" => op(app, "mesh.split", json!({})),
            "normals_outside" => op(app, "mesh.normals", json!({"action": "outside"})),
            "merge_menu" => self.open_menu("Merge", merge_items()),
            "delete_menu" => self.open_menu("Delete", delete_items()),
            "dissolve" => {
                let [vm, em, _] = app.session.doc.scene.tool.mesh_select_mode;
                op(app, "mesh.dissolve", json!({"what": if vm { "verts" } else if em { "edges" } else { "faces" }}));
            }
            "separate_menu" => {
                let i = |l: &str, by: &str| Item::op(l, None, "mesh.separate", json!({"by": by}));
                self.open_menu("Separate", vec![i("Selection", "selected"), i("By Material", "material"), i("By Loose Parts", "loose")]);
            }
            "duplicate" => self.duplicate_part(app),
            "edge_menu" => self.open_menu("Edge", edge_items()),
            "face_menu" => self.open_menu("Face", face_items()),
            "vertex_menu" => self.open_menu("Vertex", vertex_items()),
            "uv_menu" => {
                let i = |l: &str, m: &str| Item::op(l, None, "mesh.uv_unwrap", json!({"method": m}));
                let mark = |l: &str, v: bool| Item::op(l, None, "mesh.mark", json!({"what": "seam", "value": v as u8}));
                let items = vec![i("Unwrap", "seams"), i("Smart UV Project", "smart"), Item::line(), i("Cube Projection", "cube"), i("Cylinder Projection", "cylinder"), i("Sphere Projection", "sphere"), i("Follow Active Quads", "follow"), Item::line(), mark("Mark Seam", true), mark("Clear Seam", false)];
                self.open_menu("UV Mapping", items);
            }
            "select_linked" => {
                let m = self.mouse;
                self.select_linked(app, m);
            }
            "select_linked_all" => self.select_linked(app, None),
            "select_more" => self.select_grow(app, true),
            "select_less" => self.select_grow(app, false),
            "select_similar" => {
                let i = |l: &str, k: sel::Similar| Item::run(l, None, move |v, a| v.select_similar(a, k));
                use sel::Similar as S;
                let edges = app.session.doc.scene.tool.mesh_select_mode[1];
                let items = vec![i("Normal", S::Normal), i("Coplanar", S::Coplanar), i("Area / Length", if edges { S::Length } else { S::Area }), i("Material", S::Material), i("Number of Sides", S::Sides)];
                self.open_menu("Select Similar", items);
            }
            "hide" => self.hide_faces(app, Some(false)),
            "hide_others" => self.hide_faces(app, Some(true)),
            "show" => self.hide_faces(app, None),
            "parent_vertices" => app.say(Info, "Hooks: add a Hook modifier in the Properties editor"),
            _ => return false,
        }
        let _ = now;
        true
    }
    /// 1 2 3: work on vertices, edges or faces; with Shift several at once.
    pub(super) fn element_mode(&mut self, app: &mut App, k: usize, add: bool) {
        let mut now = app.session.doc.scene.tool.mesh_select_mode;
        let old = now;
        if add {
            now[k] ^= true;
            if now == [false; 3] {
                return;
            }
        } else {
            now = [k == 0, k == 1, k == 2];
        }
        if now == old {
            return;
        }
        app.session.doc.scene_mut().tool.mesh_select_mode = now;
        self.active_part = None;
        // what stays selected: whole edges when leaving vertices, whole faces when leaving edges
        let d = if now[0] { Domain::Point } else if now[1] { Domain::Edge } else { Domain::Face };
        let from = if old[0] { Domain::Point } else if old[1] { Domain::Edge } else { Domain::Face };
        let _ = from;
        self.set_mesh_selection(app, "Select Mode", |t| Some((d, mask_of(t.m, d))));
    }
    /// The object and mesh being edited, its matrix, and how large one point of the screen is in it.
    fn work(&self, app: &App) -> Option<(String, Arc<Mesh>, Affine3A, Vec3, f32)> {
        let (n, m) = edited(&app.session.doc)?;
        let to = self.world_of(n)?;
        let at = self.selected_points(app);
        let c = if at.is_empty() { Vec3::from(to.translation) } else { at.iter().sum::<Vec3>() / at.len() as f32 };
        let k = to.matrix3.determinant().abs().cbrt().max(1e-9);
        Some((n.to_string(), m.clone(), to, c, self.eye().point_size(c) / k))
    }
    fn put_mesh(app: &mut App, name: &str, m: Mesh) {
        if let Ok(x) = app.session.doc.mesh_of_mut(name) {
            *x = Mesh { primitive: None, ..m };
        }
    }

    // ------------------------------------------------------------ extrude, duplicate, rip

    /// Pull out what is selected and let it hang on the mouse.
    pub(super) fn extrude(&mut self, app: &mut App, drag: Option<Pos2>) {
        let Some((name, m, to, ..)) = self.work(app) else { return };
        let (f, e, v) = picked(&m);
        if v.is_empty() {
            return app.say(Info, "Select what should be extruded");
        }
        app.finish_edit();
        let made = match edit::extrude_region(&m, &f, &e, &v, &edit::Extrude::new(edit::Pull::Offset(Vec3::ZERO))) {
            Ok(x) => x.selected(),
            Err(e) => return app.say(Warning, e.to_string()),
        };
        let before = app.session.doc.clone();
        Self::put_mesh(app, &name, made);
        self.active_part = None;
        self.refresh(app);
        // faces leave along their normal, edges and vertices go where the mouse goes
        let axes = if f.is_empty() { None } else { transform::normal_axes(&m, &to, None) };
        let mode = if !f.is_empty() { "region" } else if !e.is_empty() { "edges" } else { "verts" };
        let made_by = Made { op: "mesh.extrude", params: json!({ "mode": mode }), before, label: "Extrude" };
        let lock = if axes.is_some() { Lock::Axis(2) } else { Lock::Free };
        self.transform(app, Kind::Move, Start { lock, axes, drag: drag.is_some(), from: drag, made_by: Some(made_by), label: Some("Extrude"), ..Default::default() });
    }
    fn duplicate_part(&mut self, app: &mut App) {
        let Some((name, m, ..)) = self.work(app) else { return };
        let (f, e, v) = picked(&m);
        if v.is_empty() {
            return app.say(Info, "Nothing is selected");
        }
        app.finish_edit();
        let before = app.session.doc.clone();
        let new = edit::duplicate(&m, &f, &e, &v, &[Affine3A::IDENTITY]).selected();
        Self::put_mesh(app, &name, new);
        self.active_part = None;
        self.refresh(app);
        self.transform(app, Kind::Move, Start { made_by: Some(Made { op: "mesh.duplicate", params: json!({}), before, label: "Duplicate" }), label: Some("Duplicate"), ..Default::default() });
    }
    /// Tear the mesh open along the selected edges (or at a vertex); the side under the mouse moves.
    fn rip(&mut self, app: &mut App) {
        let Some((name, m, to, ..)) = self.work(app) else { return };
        let mouse = self.mouse.unwrap_or(self.area.center());
        let eye = self.eye().clone();
        let (_, edges, verts) = picked(&m);
        if verts.is_empty() {
            return app.say(Info, "Select edges or vertices to rip");
        }
        let middle = verts.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / verts.len() as f32;
        // the side under the mouse goes along
        let towards = to.inverse().transform_point3(eye.at_depth_of(mouse, to.transform_point3(middle))) - middle;
        let new = match edit::rip(&m, &edges, if edges.is_empty() { &verts } else { &[] }, towards) {
            Ok(e) => e.selected(),
            Err(e) => return app.say(Info, e.to_string()),
        };
        app.finish_edit();
        let before = app.session.doc.clone();
        Self::put_mesh(app, &name, new);
        self.active_part = None;
        self.refresh(app);
        self.transform(app, Kind::Move, Start { made_by: Some(Made { op: "", params: json!({}), before, label: "Rip" }), label: Some("Rip"), ..Default::default() });
    }

    // ------------------------------------------------------------ hiding, similar

    fn hide_faces(&mut self, app: &mut App, others: Option<bool>) {
        let Some((name, m)) = edited(&app.session.doc).map(|(n, m)| (n.to_string(), m.clone())) else { return };
        let new = if let Some(others) = others {
            let [vm, em, _] = app.session.doc.scene.tool.mesh_select_mode;
            let d = if vm { Domain::Point } else if em { Domain::Edge } else { Domain::Face };
            let hit: Vec<bool> = mask_of(&m, d).into_iter().map(|x| x != others).collect();
            if !hit.contains(&true) {
                return app.say(Info, "Nothing is selected");
            }
            edit::hide(&m, &hit, d)
        } else {
            let Some(new) = edit::reveal(&m) else { return app.say(Info, "Nothing is hidden") };
            new
        };
        self.active_part = None;
        app.edit(if others.is_none() { "Show Hidden" } else { "Hide" }, |_| ());
        Self::put_mesh(app, &name, new);
        app.finish_edit();
    }
    fn select_similar(&mut self, app: &mut App, what: sel::Similar) {
        let [vm, em, _] = app.session.doc.scene.tool.mesh_select_mode;
        let d = if vm { Domain::Point } else if em { Domain::Edge } else { Domain::Face };
        self.set_mesh_selection(app, "Select Similar", |t| {
            let to = sel::selection(t.m, d);
            (!to.is_empty()).then(|| (d, sel::similar(t, what, d, &to, 0.01)))
        });
    }

    // ------------------------------------------------------------ tools armed in the toolbar

    /// The left button went down over the view: does the chosen tool take it?
    pub(super) fn start_tool(&mut self, app: &mut App, m: Pos2, ctx: &egui::Context, now: f64) -> bool {
        match self.tool {
            Tool::Cursor => self.put_cursor(app, m),
            Tool::Measure => {
                let Some(a) = self.ruler_point(m) else { return false };
                self.start(Ruler { a, b: a });
            }
            Tool::Extrude if edited(&app.session.doc).is_some() => self.extrude(app, Some(m)),
            Tool::Extrude => {
                self.part_command("extrude", app);
            }
            Tool::Inset => self.amount(app, What::Inset { individual: false, boundary: true, depth: 0.0 }, Some(m)),
            Tool::Bevel => self.amount(app, What::Bevel { verts: false, segments: self.bevel_segments, profile: 0.5, clamp: true }, Some(m)),
            Tool::LoopCut | Tool::Knife | Tool::Bisect => {
                let id = match self.tool {
                    Tool::LoopCut => "loop_cut",
                    Tool::Knife => "knife",
                    _ => "bisect",
                };
                self.edit_command(id, app, ctx, now);
                // this press already counts
                self.step(app, ctx, now);
            }
            _ => return false,
        }
        true
    }
    /// A point to measure from: a vertex close by, else the surface, else the depth of the cursor.
    fn ruler_point(&self, m: Pos2) -> Option<Vec3> {
        if let Some(t) = self.snap_target(m, SnapElement::Vertex, &HashSet::new(), None) {
            return Some(t.p);
        }
        Some(self.surface_at(m).map_or_else(|| self.eye().at_depth_of(m, self.views[self.hot].nav.target), |s| s.point))
    }

    // ------------------------------------------------------------ tools with one number

    pub(super) fn amount(&mut self, app: &mut App, what: What, drag: Option<Pos2>) {
        let Some((name, base, to, c, unit)) = self.work(app) else { return };
        let (f, e, v) = picked(&base);
        let need = match &what {
            What::Inset { .. } | What::Normals | What::Individual if f.is_empty() => Some("Select faces first"),
            What::Bevel { verts: false, .. } | What::Crease if e.is_empty() => Some("Select edges first"),
            What::Bevel { .. } | What::Fatten if v.is_empty() => Some("Nothing is selected"),
            _ => None,
        };
        if let Some(n) = need {
            return app.say(Info, n);
        }
        app.finish_edit();
        // lengths are metres of the scene, whatever the scale of the object
        let basis = to.matrix3;
        let size = basis.determinant().abs();
        let sized = basis != Mat3A::IDENTITY && size > 1e-18 && size.is_finite();
        let (base, to, unit) = if sized { (Arc::new(turned(&base, basis)), Affine3A::from_translation(to.translation.into()), self.eye().point_size(c)) } else { (base, to, unit) };
        let back = if sized { basis.inverse() } else { Mat3A::IDENTITY };
        let m = drag.or(self.mouse).unwrap_or(self.area.center());
        let center = self.eye().project(c).unwrap_or(m);
        let line = what.line(&base, |p| self.eye().project(to.transform_point3(p)), m);
        self.start(Amount { what, name, back, base, before: app.session.doc.clone(), unit, start: m, now: m, seen: m, center, drag: drag.is_some(), value: 0.0, shown: None, typed: Typed::default(), depth_mode: false, error: None, line });
    }
    /// G twice: selected edges (or vertices) slide along the edges beside them.
    pub(super) fn slide(&mut self, app: &mut App, drag: Option<Pos2>) {
        let Some((_, base, to, ..)) = self.work(app) else { return };
        let m = drag.or(self.mouse).unwrap_or(self.area.center());
        let eye = self.eye().clone();
        match slide_paths(&base, |p| eye.project(to.transform_point3(p)), m) {
            Some(p) => self.amount(app, What::Slide(p), drag),
            None => app.say(Info, "Nothing here can slide: select an edge loop or a vertex"),
        }
    }
}

/// A mesh with every point multiplied by a matrix; mirroring turns the faces around with it.
fn turned(m: &Mesh, by: Mat3A) -> Mesh {
    use rayon::prelude::*;
    let mut o = if by.determinant() < 0.0 { edit::flip(m, &(0..m.face_count() as u32).collect::<Vec<_>>()) } else { m.clone() };
    let all = |b: &Buf<Vec3>| -> Buf<Vec3> { b.par_iter().with_min_len(1 << 14).map(|p| by * *p).collect::<Vec<_>>().into() };
    o.positions = all(&o.positions);
    o.shape_keys.iter_mut().for_each(|k| k.positions = all(&k.positions));
    o
}
/// Run a mesh operator on the selection.
fn mesh_op(app: &mut App, op: &str, p: Value) {
    if app.has_op(op) {
        app.run(op, p);
    } else {
        app.say(Info, format!("\"{op}\" is not in this build"));
    }
}

/// A way for a vertex to slide: towards the first point below zero, towards the second above.
type Way = (u32, Vec3, Vec3);

pub enum What {
    Inset { individual: bool, boundary: bool, depth: f32 },
    Bevel { verts: bool, segments: u32, profile: f32, clamp: bool },
    /// extrude with even walls
    Normals,
    /// every face on its own
    Individual,
    Fatten,
    Crease,
    Slide(Vec<Way>),
    /// second half of the loop cut: where it goes
    Loop { edge: u32, cuts: u32, smooth: f32 },
}
impl What {
    fn label(&self) -> &'static str {
        match self {
            What::Inset { .. } => "Inset Faces",
            What::Bevel { .. } => "Bevel",
            What::Normals => "Extrude Along Normals",
            What::Individual => "Extrude Individual Faces",
            What::Fatten => "Shrink/Fatten",
            What::Crease => "Edge Crease",
            What::Slide(_) => "Slide",
            What::Loop { .. } => "Loop Cut and Slide",
        }
    }
    /// Slides follow a line on the screen: from where the value is -1 to where it is 1.
    fn line(&self, m: &Mesh, on: impl Fn(Vec3) -> Option<Pos2>, mouse: Pos2) -> Option<(Pos2, Pos2)> {
        match self {
            What::Slide(w) => w
                .iter()
                .filter_map(|(v, a, b)| {
                    let p = m.positions[*v as usize];
                    let (a, b, c) = (on(*a)?, on(*b)?, on(p)?);
                    // one side may be missing: the other one mirrored
                    let (a, b) = if a == c { (c + (c - b), b) } else if b == c { (a, c + (c - a)) } else { (a, b) };
                    Some(((c - mouse).length(), (a, b)))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .map(|x| x.1),
            What::Loop { edge, .. } => {
                let [a, b] = m.edges[*edge as usize].map(|v| on(m.positions[v as usize]));
                Some((a?, b?))
            }
            _ => None,
        }
    }
    fn number(&self) -> bool {
        matches!(self, What::Slide(_) | What::Loop { .. } | What::Crease)
    }
    /// The mesh with this much of it.
    fn apply(&self, m: &Arc<Mesh>, x: f32) -> Result<Mesh> {
        let (f, e, v) = picked(m);
        Ok(match self {
            What::Inset { individual, boundary, depth } => {
                let o = edit::Inset { thickness: x, depth: *depth, boundary: *boundary, even: true };
                if *individual { edit::inset_faces(m, &f, &o) } else { edit::inset_region(m, &f, &o) }.selected()
            }
            What::Bevel { verts, segments, profile, clamp } => {
                let o = bevel::BevelOptions { width: x, segments: *segments, profile: *profile, clamp: *clamp, ..Default::default() };
                let (mut out, faces) = if *verts { bevel::bevel_verts(m, &v, &o)? } else { bevel::bevel_edges(m, &e, &[], &o)? };
                sel::set_elements(&mut out, &[], &[], &faces);
                out
            }
            What::Normals => edit::extrude_region(m, &f, &[], &[], &edit::Extrude::new(edit::Pull::Even(x)))?.selected(),
            What::Individual => edit::extrude_faces(m, &f, &edit::Extrude::new(edit::Pull::Normal(x))).selected(),
            What::Fatten => {
                let n = edit::even_normals(m, 0..m.face_count() as u32);
                let mut out = (**m).clone();
                let mut p = m.positions.to_vec();
                v.iter().for_each(|i| p[*i as usize] += n[*i as usize].normalize_or_zero() * x);
                edit::set_positions(&mut out, p);
                out
            }
            What::Crease => {
                let mut out = (**m).clone();
                let old: Vec<f32> = e.iter().map(|i| m.edge_crease.get(*i as usize).copied().unwrap_or(0.0)).collect();
                // edges with the same crease in one go
                let mut by: Vec<(f32, Vec<u32>)> = vec![];
                for (c, i) in old.into_iter().zip(&e) {
                    match by.iter_mut().find(|b| b.0 == c) {
                        Some(b) => b.1.push(*i),
                        None => by.push((c, vec![*i])),
                    }
                }
                by.iter().for_each(|(c, l)| edit::mark(&mut out, l, edit::Mark::Crease, c + x));
                out
            }
            What::Slide(ways) => {
                let mut out = (**m).clone();
                let mut p = m.positions.to_vec();
                for (v, a, b) in ways {
                    let q = p[*v as usize];
                    p[*v as usize] = if x < 0.0 { q.lerp(*a, -x) } else { q.lerp(*b, x) };
                }
                edit::set_positions(&mut out, p);
                out
            }
            What::Loop { edge, cuts, smooth } => edit::loop_cut(m, *edge, *cuts, x, *smooth)?.selected(),
        })
    }
    /// The operator that does the same.
    fn op(&self, x: f32) -> (&'static str, Value) {
        match self {
            What::Inset { individual, depth, boundary } => ("mesh.inset", json!({"thickness": x, "depth": depth, "individual": individual, "boundary": boundary})),
            What::Bevel { verts, segments, profile, clamp } => ("mesh.bevel", json!({"width": x, "segments": segments, "profile": profile, "clamp": clamp, "affect": if *verts { "verts" } else { "edges" }})),
            What::Normals => ("mesh.extrude", json!({"even": true, "distance": x})),
            What::Individual => ("mesh.extrude", json!({"mode": "individual", "distance": x})),
            What::Loop { edge, cuts, .. } => ("mesh.loop_cut", json!({"edge": edge, "cuts": cuts, "slide": x})),
            _ => ("", Value::Null),
        }
    }
}

/// A tool whose result depends on one number: how far the mouse went, or what was typed.
struct Amount {
    what: What,
    name: String,
    /// with the size it has in the scene
    base: Arc<Mesh>,
    /// from there to the axes of the object
    back: Mat3A,
    before: Doc,
    /// size of one point of the screen in the mesh
    unit: f32,
    start: Pos2,
    now: Pos2,
    seen: Pos2,
    center: Pos2,
    drag: bool,
    value: f32,
    /// what the document shows now
    shown: Option<(f32, u32, u32)>,
    typed: Typed,
    /// inset: Ctrl changes the depth
    depth_mode: bool,
    error: Option<String>,
    line: Option<(Pos2, Pos2)>,
}
impl Amount {
    fn from_mouse(&self) -> f32 {
        if let Some((a, b)) = self.line {
            let d = b - a;
            let k = (self.now - self.start).dot(d) / d.length_sq().max(1.0) * 2.0;
            // the loop cut follows the mouse itself, a slide starts where it is
            return if matches!(self.what, What::Loop { .. }) { ((self.now - a).dot(d) / d.length_sq().max(1.0) * 2.0 - 1.0).clamp(-1.0, 1.0) } else { k.clamp(-1.0, 1.0) };
        }
        let out = (self.now - self.center).length() - (self.start - self.center).length();
        match self.what {
            // inwards makes an inset larger
            What::Inset { .. } => (-out * self.unit).max(0.0),
            What::Bevel { .. } => {
                // either way, so that a start far away from the middle works too
                out.abs() * self.unit
            }
            What::Crease => (out / 150.0).clamp(-1.0, 1.0),
            _ => out * self.unit,
        }
    }
    fn show(&mut self, app: &mut App) {
        let (extra, flags) = match &self.what {
            What::Bevel { segments, profile, clamp, .. } => (*segments, (profile * 1000.0) as u32 * 2 + *clamp as u32),
            What::Inset { individual, boundary, depth } => (depth.to_bits(), *individual as u32 + *boundary as u32 * 2),
            What::Loop { cuts, smooth, .. } => (*cuts, smooth.to_bits()),
            _ => (0, 0),
        };
        let key = (self.value, extra, flags);
        if self.shown == Some(key) {
            return;
        }
        self.shown = Some(key);
        // nothing yet: the mesh as it was
        let r = if self.value == 0.0 && !matches!(self.what, What::Loop { .. } | What::Inset { .. }) || matches!(self.what, What::Inset { depth, .. } if depth == 0.0 && self.value == 0.0) { Ok((*self.base).clone()) } else { self.what.apply(&self.base, self.value) };
        match r {
            Ok(m) => {
                let m = if self.back == Mat3A::IDENTITY { m } else { turned(&m, self.back) };
                self.error = None;
                let name = &self.name;
                app.edit(self.what.label(), |d| {
                    if let Ok(x) = d.mesh_of_mut(name) {
                        *x = Mesh { primitive: None, ..m };
                    }
                });
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn finish(&mut self, app: &mut App) {
        let after = app.session.doc.clone();
        app.cancel_edit();
        if self.value == 0.0 && self.typed.value(0).is_none() && !matches!(self.what, What::Loop { .. } | What::Inset { .. }) || self.error.is_some() {
            if let Some(e) = &self.error {
                app.say(Warning, e.clone());
            }
            app.session.doc = self.before.clone();
            return;
        }
        let (op, p) = self.what.op(self.value);
        settle(app, self.what.label(), op, p, self.before.clone(), after);
    }
}
impl Modal for Amount {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = cx.i.clone();
        self.now += (cx.m - self.seen) * if i.mods.shift { 0.1 } else { 1.0 };
        self.seen = cx.m;
        if i.key(Key::Escape) || i.right {
            if let What::Loop { .. } = self.what {
                // the cut stays, in the middle
                self.value = 0.0;
                self.show(cx.app);
                self.finish(cx.app);
                return Flow::Done;
            }
            cx.app.cancel_edit();
            return Flow::Cancel;
        }
        let wheel = i.wheel.round() as i32 + i.key(Key::PageUp) as i32 - i.key(Key::PageDown) as i32;
        let more = |n: &mut u32, max: u32| *n = (*n as i32 + wheel).clamp(1, max as i32) as u32;
        match &mut self.what {
            What::Bevel { verts, segments, profile, clamp } => {
                more(segments, 100);
                v.bevel_segments = *segments;
                if i.key(Key::V) {
                    *verts ^= true;
                }
                if i.key(Key::C) {
                    *clamp ^= true;
                }
                if i.key(Key::P) {
                    *profile = if *profile >= 0.99 { 0.15 } else { (*profile + 0.1).min(1.0) };
                }
            }
            What::Inset { individual, boundary, .. } => {
                if i.key(Key::I) {
                    *individual ^= true;
                }
                if i.key(Key::B) {
                    *boundary ^= true;
                }
                if i.mods.ctrl != self.depth_mode {
                    self.depth_mode = i.mods.ctrl;
                    (self.start, self.now) = (cx.m, cx.m);
                }
            }
            What::Loop { cuts, .. } => more(cuts, 1000),
            _ => {}
        }
        self.typed.input(&i, if matches!(self.what, What::Inset { .. }) { 2 } else { 1 });
        let moved = self.now != self.start || self.line.is_some() && matches!(self.what, What::Loop { .. });
        let mouse = self.from_mouse();
        if self.typed.on() {
            if let Some(x) = self.typed.value(0) {
                self.value = x;
            }
            if let (What::Inset { depth, .. }, Some(d)) = (&mut self.what, self.typed.value(1)) {
                *depth = d;
            }
        } else if self.depth_mode {
            let d = (self.start.y - self.now.y) * self.unit;
            if let What::Inset { depth, .. } = &mut self.what {
                *depth = d;
            }
        } else if moved {
            self.value = mouse;
            if i.mods.ctrl && self.what.number() {
                self.value = (self.value * 10.0).round() / 10.0;
            } else if i.mods.ctrl {
                let step = 10f32.powf((self.unit * 40.0).log10().floor());
                self.value = (self.value / step).round() * step;
            }
        }
        self.show(cx.app);
        let done = if self.drag { !i.down } else { i.press || i.key(Key::Enter) || i.key(Key::Space) };
        if done {
            self.finish(cx.app);
            return Flow::Done;
        }
        Flow::Go
    }
    fn overlay(&self, v: &Viewport, app: &App, _eye: &Eye, o: &mut Overlay) {
        let What::Slide(ways) = &self.what else { return };
        let Some(to) = edited(&app.session.doc).and_then(|(n, _)| v.world_of(n)) else { return };
        let mut pen = o.pen(true, theme::ACTIVE.gamma_multiply(0.6), None);
        for (i, a, b) in ways.iter().take(2000) {
            let p = to.transform_point3(self.base.positions[*i as usize]);
            pen.line(to.transform_point3(*a), p);
            pen.line(p, to.transform_point3(*b));
        }
    }
    fn paint(&self, _v: &Viewport, _eye: &Eye, p: &egui::Painter) {
        if self.line.is_none() && !self.drag {
            p.extend(egui::Shape::dashed_line(&[self.center, self.seen], Stroke::new(1.0, Color32::from_white_alpha(150)), 4.0, 4.0));
        }
    }
    fn text(&self) -> String {
        if let Some(e) = &self.error {
            return e.clone();
        }
        let x = if self.typed.on() { self.typed.show(0) } else if self.what.number() { number(self.value) } else { frame::length_text(self.value) };
        match &self.what {
            What::Bevel { verts, segments, profile, clamp } => format!("{} {x}   Segments {segments}   Shape {profile:.2}{}", if *verts { "Vertex Bevel" } else { "Bevel" }, if *clamp { "   Clamp" } else { "" }),
            What::Inset { individual, depth, .. } => format!("Inset {x}   Depth {}{}", if self.typed.on() { self.typed.show(1) } else { frame::length_text(*depth) }, if *individual { "   Individual" } else { "" }),
            What::Loop { cuts, .. } => format!("Loop Cut   Slide {x}   Cuts {cuts}"),
            w => format!("{} {x}", w.label()),
        }
    }
    fn hints(&self) -> Vec<Hint> {
        let mut h: Vec<Hint> = vec![("Left mouse", "Confirm".into()), ("Right mouse", if matches!(self.what, What::Loop { .. }) { "Center".into() } else { "Cancel".into() }), ("0-9", "Type a value".into()), ("Shift", "Precise".into())];
        match self.what {
            What::Bevel { .. } => h.extend([("Wheel", "Segments".into()), ("V", "Vertices".into()), ("P", "Shape".into()), ("C", "Clamp".into())]),
            What::Inset { .. } => h.extend([("Ctrl", "Depth".into()), ("I", "Individual".into()), ("B", "Boundary".into())]),
            What::Loop { .. } => h.push(("Wheel", "Cuts".into())),
            _ => {}
        }
        h
    }
    fn uses_wheel(&self) -> bool {
        matches!(self.what, What::Bevel { .. } | What::Loop { .. })
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::ResizeHorizontal)
    }
}

/// Where the selected edges, or lone vertices, can slide to.
fn slide_paths(m: &Mesh, on: impl Fn(Vec3) -> Option<Pos2>, mouse: Pos2) -> Option<Vec<Way>> {
    let t = Topo::new(m);
    let (_, edges, verts) = picked(m);
    let picked: HashSet<u32> = edges.iter().copied().collect();
    let p = |v: u32| m.positions[v as usize];
    if edges.is_empty() {
        // vertices: along the edge that points most towards the mouse
        let ways: Vec<Way> = verts
            .iter()
            .filter_map(|v| {
                let c = on(p(*v))?;
                let to = (mouse - c).normalized();
                let best = t.vert_edges()[*v as usize]
                    .iter()
                    .filter_map(|e| {
                        let [a, b] = m.edges[*e as usize];
                        let o = if a == *v { b } else { a };
                        Some(((on(p(o))? - c).normalized().dot(to), o))
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0))?;
                Some((*v, p(*v), p(best.1)))
            })
            .collect();
        return (!ways.is_empty()).then_some(ways);
    }
    // run along the chains, so that left stays left
    let mut around: HashMap<u32, Vec<u32>> = HashMap::new();
    for e in &edges {
        m.edges[*e as usize].iter().for_each(|v| around.entry(*v).or_default().push(*e));
    }
    let mut sides: HashMap<u32, [Option<Vec3>; 2]> = HashMap::new();
    let mut done: HashSet<u32> = HashSet::new();
    for first in &edges {
        if !done.insert(*first) {
            continue;
        }
        let mut todo = vec![(*first, m.edges[*first as usize][0], m.edges[*first as usize][1])];
        while let Some((e, a, b)) = todo.pop() {
            for c in t.edge_corners()[e as usize].iter() {
                let f = t.face_of(*c) as usize;
                let r = m.face_range(f);
                let vs = &m.corner_verts[r.clone()];
                let n = vs.len();
                let k = *c as usize - r.start;
                // the face runs from corner k to k+1 along this edge
                let (x, y) = (vs[k], vs[(k + 1) % n]);
                let side = if (x, y) == (a, b) { 0 } else { 1 };
                let (es, ce) = (vs[(k + n - 1) % n], vs[(k + 2) % n]);
                let (before_e, after_e) = (m.corner_edges[r.start + (k + n - 1) % n], m.corner_edges[r.start + (k + 1) % n]);
                if !picked.contains(&before_e) {
                    sides.entry(x).or_default()[side].get_or_insert(p(es));
                }
                if !picked.contains(&after_e) {
                    sides.entry(y).or_default()[side].get_or_insert(p(ce));
                }
            }
            for (v, forward) in [(b, true), (a, false)] {
                for n in &around[&v] {
                    if done.insert(*n) {
                        let [x, y] = m.edges[*n as usize];
                        let o = if x == v { y } else { x };
                        todo.push(if forward { (*n, v, o) } else { (*n, o, v) });
                    }
                }
            }
        }
    }
    let ways: Vec<Way> = sides.into_iter().filter(|(_, s)| s.iter().any(|x| x.is_some())).map(|(v, s)| (v, s[0].unwrap_or(p(v)), s[1].unwrap_or(p(v)))).collect();
    (!ways.is_empty()).then_some(ways)
}

// ---------------------------------------------------------------- loop cut

const NONE: u32 = u32::MAX;
/// The two faces of every edge.
fn sides(m: &Mesh) -> Vec<[u32; 2]> {
    let mut s = vec![[NONE; 2]; m.edge_count()];
    for f in 0..m.face_count() {
        for e in &m.corner_edges[m.face_range(f)] {
            let x = &mut s[*e as usize];
            if x[0] == NONE { x[0] = f as u32 } else { x[1] = f as u32 }
        }
    }
    s
}
/// Edges across a row of quads, each from its low to its high end, and whether it closes.
fn ring(m: &Mesh, sides: &[[u32; 2]], e: u32) -> (Vec<[u32; 2]>, bool) {
    let next = |e: u32, low: u32, f: u32| -> Option<(u32, [u32; 2])> {
        let r = m.face_range(f as usize);
        if f == NONE || r.len() != 4 {
            return None;
        }
        let k = m.corner_edges[r.clone()].iter().position(|x| *x == e)?;
        let v = |j: usize| m.corner_verts[r.start + (k + j) % 4];
        let across = m.corner_edges[r.start + (k + 2) % 4];
        Some((across, if v(0) == low { [v(3), v(2)] } else { [v(2), v(3)] }))
    };
    let start = m.edges[e as usize];
    let mut out = vec![start];
    for (dir, first) in sides[e as usize].into_iter().enumerate() {
        let (mut at, mut ends, mut f) = (e, start, first);
        let mut part = vec![];
        while f != NONE {
            let Some((n, v)) = next(at, ends[0], f) else { break };
            if n == e {
                out.extend(part);
                return (out, true);
            }
            part.push(v);
            if part.len() > sides.len() {
                break;
            }
            let s = sides[n as usize];
            (f, at, ends) = (if s[0] == f { s[1] } else { s[0] }, n, v);
        }
        if dir == 0 {
            out.extend(part);
        } else {
            part.reverse();
            part.extend(out);
            out = part;
        }
    }
    (out, false)
}

struct LoopCut {
    mesh: Arc<Mesh>,
    sides: Vec<[u32; 2]>,
    edge: Option<u32>,
    ring: Vec<[u32; 2]>,
    closed: bool,
    cuts: u32,
    typed: String,
}
impl Modal for LoopCut {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = &cx.i;
        if i.key(Key::Escape) || i.right {
            return Flow::Cancel;
        }
        let by = i.wheel.round() as i32 + i.key(Key::PageUp) as i32 - i.key(Key::PageDown) as i32;
        if by != 0 {
            self.cuts = (self.cuts as i32 + by).clamp(1, 1000) as u32;
            self.typed.clear();
        }
        self.typed.extend(i.text.chars().filter(|c| c.is_ascii_digit()));
        if i.key(Key::Backspace) {
            self.typed.pop();
        }
        if let Ok(n) = self.typed.parse::<u32>() {
            self.cuts = n.clamp(1, 1000);
        }
        let m = cx.m;
        let e = v.in_mesh(cx.app, |x| x.edge(m, 60.0)).flatten().map(|e| e.0);
        if e != self.edge {
            self.edge = e;
            (self.ring, self.closed) = match e {
                Some(e) => ring(&self.mesh, &self.sides, e),
                None => (vec![], false),
            };
        }
        if i.press || i.key(Key::Enter) {
            match self.edge.filter(|_| self.ring.len() > 1) {
                Some(edge) => {
                    // the cut goes on sliding until the next click (or until the button is up)
                    v.amount(cx.app, What::Loop { edge, cuts: self.cuts, smooth: 0.0 }, None);
                    return Flow::Done;
                }
                None => cx.app.say(Info, "A loop can only be cut across four-sided faces"),
            }
        }
        Flow::Go
    }
    fn overlay(&self, v: &Viewport, app: &App, _eye: &Eye, o: &mut Overlay) {
        if self.ring.len() < 2 {
            return;
        }
        let Some(to) = edited(&app.session.doc).and_then(|(n, _)| v.world_of(n)) else { return };
        let mut pen = o.pen(true, Color32::from_rgb(0xff, 0xe0, 0x20), None);
        pen.width = 1.6;
        for k in 0..self.cuts {
            let t = (k + 1) as f32 / (self.cuts + 1) as f32;
            pen.strip(self.ring.iter().map(|[a, b]| to.transform_point3(self.mesh.positions[*a as usize].lerp(self.mesh.positions[*b as usize], t))), self.closed);
        }
    }
    fn text(&self) -> String {
        format!("Loop Cut   Cuts {}", self.cuts)
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Left mouse", "Cut".into()), ("Wheel", "Number of Cuts".into()), ("Right mouse", "Cancel".into())]
    }
    fn uses_wheel(&self) -> bool {
        true
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::Crosshair)
    }
}

// ---------------------------------------------------------------- knife

struct Knife {
    /// points in the world, the direction they were seen in, whether they lie on an edge
    lines: Vec<Vec<(Vec3, Vec3, bool)>>,
    through: bool,
    /// multiples of 45 degrees
    straight: bool,
    next: Option<(Vec3, Vec3, bool)>,
}
impl Knife {
    fn cut(&self, app: &mut App, to: Affine3A) -> Result<Option<Mesh>> {
        let Some((_, m)) = edited(&app.session.doc) else { return Ok(None) };
        let mut m = (**m).clone();
        let inv = to.inverse();
        let mut cut = false;
        let little = m.bounds().size().max_element() * 3e-5;
        for l in &self.lines {
            // from edge to edge: such a piece lies in one plane with the eye, so it is exact in perspective
            let mut runs: Vec<&[(Vec3, Vec3, bool)]> = vec![];
            let mut from = 0;
            for k in 1..l.len() {
                if l[k].2 || k + 1 == l.len() {
                    runs.push(&l[from..=k]);
                    from = k;
                }
            }
            for w in runs {
                let look = w.iter().map(|x| x.1).sum::<Vec3>().normalize_or(w[0].1);
                let mut p: Vec<Vec3> = w.iter().map(|x| inv.transform_point3(x.0)).collect();
                // a hair across the border, so that rounding does not end the line before it
                let n = p.len();
                let (a, b) = ((p[0] - p[1]).normalize_or_zero(), (p[n - 1] - p[n - 2]).normalize_or_zero());
                p[0] += a * if w[0].2 { little } else { 0.0 };
                p[n - 1] += b * if w[n - 1].2 { little } else { 0.0 };
                let r = edit::knife(&m, None, &p, inv.transform_vector3(look), false, self.through);
                let r = match r {
                    Ok(r) => r,
                    // a piece outside the mesh
                    Err(_) => continue,
                };
                let old: Vec<bool> = if cut { r.mesh.edge_select.iter().map(|x| *x != 0).collect() } else { vec![] };
                m = r.mesh;
                let mut mask = old;
                mask.resize(m.edge_count(), false);
                r.edges.iter().for_each(|e| mask[*e as usize] = true);
                cut |= !r.edges.is_empty();
                m.edge_select = mask.into_iter().map(|x| x as u8).collect::<Vec<_>>().into();
            }
        }
        if !cut {
            return Ok(None);
        }
        let mask: Vec<bool> = m.edge_select.iter().map(|x| *x != 0).collect();
        sel::set_selection(&mut m, &mask, Domain::Edge);
        Ok(Some(m))
    }
}
impl Modal for Knife {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = cx.i.clone();
        if i.key(Key::Escape) {
            return Flow::Cancel;
        }
        if i.key(Key::Z) && i.mods.ctrl {
            // take back the last point
            if self.lines.last().is_some_and(|l| l.is_empty()) && self.lines.len() > 1 {
                self.lines.pop();
            }
            self.lines.last_mut().unwrap().pop();
        } else if i.key(Key::Z) {
            self.through ^= true;
        }
        if i.key(Key::C) {
            self.straight ^= true;
        }
        if i.right || i.key(Key::E) {
            // the next click begins a new line
            if self.lines.last().is_some_and(|l| !l.is_empty()) {
                self.lines.push(vec![]);
            }
        }
        if i.key(Key::Enter) || i.key(Key::Space) {
            let Some(to) = edited(&cx.app.session.doc).and_then(|(n, _)| v.world_of(n)) else { return Flow::Cancel };
            return match self.cut(cx.app, to) {
                Ok(Some(m)) => {
                    let name = edited(&cx.app.session.doc).unwrap().0.to_string();
                    cx.app.finish_edit();
                    cx.app.edit("Knife", |_| ());
                    Viewport::put_mesh(cx.app, &name, m);
                    cx.app.finish_edit();
                    v.active_part = None;
                    Flow::Done
                }
                Ok(None) => {
                    cx.app.say(Info, "The line does not cross the mesh");
                    Flow::Cancel
                }
                Err(e) => {
                    cx.app.say(Warning, e.to_string());
                    Flow::Cancel
                }
            };
        }
        // where the mouse is, pulled to vertices and edges
        let mut m = cx.m;
        let last = self.lines.last().and_then(|l| l.last()).copied();
        if let (true, Some(l)) = (self.straight, last.and_then(|l| cx.eye.project(l.0))) {
            let d = m - l;
            let a = (d.angle() / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
            m = l + V2::angled(a) * d.dot(V2::angled(a)).max(0.0);
        }
        let (free, middle) = (i.mods.ctrl, i.mods.shift);
        let hit = v
            .in_mesh(cx.app, |x| {
                let at = |i: u32| x.to_world.transform_point3(x.mesh.positions[i as usize]);
                if !free {
                    if let Some((i, _)) = x.vert(m, 9.0) {
                        return Some((at(i), true));
                    }
                    if let Some((i, _)) = x.edge(m, 8.0) {
                        let [a, b] = x.mesh.edges[i as usize].map(at);
                        let (pa, pb) = (x.eye.project(a)?, x.eye.project(b)?);
                        if middle {
                            return Some((a.lerp(b, 0.5), true));
                        }
                        // the point of the edge under the mouse, exact in perspective
                        let t = overlay::segment_2d(pa, pb, m).1;
                        let on = pa + (pb - pa) * t;
                        let (o, d) = x.eye.ray(on);
                        return Some((a + (b - a).normalize_or_zero() * transform::nearest_on_line(a, (b - a).normalize_or_zero(), o, d).clamp(0.0, a.distance(b)), true));
                    }
                }
                x.surface(m).map(|s| (s.1, false))
            })
            .flatten();
        let look = |p: Vec3| -cx.eye.to_viewer(p);
        self.next = Some(match hit {
            Some((p, s)) => (p, look(p), s),
            None => {
                let near = last.map_or(v.pivot(cx.app).unwrap_or(v.views[v.hot].nav.target), |l| l.0);
                let p = cx.eye.at_depth_of(m, near);
                (p, look(p), false)
            }
        });
        if i.press {
            self.lines.last_mut().unwrap().push(self.next.unwrap());
        }
        Flow::Go
    }
    fn overlay(&self, _v: &Viewport, _app: &App, _eye: &Eye, o: &mut Overlay) {
        let green = Color32::from_rgb(0x40, 0xf0, 0x60);
        for (k, l) in self.lines.iter().enumerate() {
            let mut p: Vec<Vec3> = l.iter().map(|x| x.0).collect();
            if let (true, Some(n)) = (k + 1 == self.lines.len() && !p.is_empty(), &self.next) {
                p.push(n.0);
            }
            let mut pen = o.pen(true, green, None);
            pen.width = 1.6;
            pen.strip(p, false);
            for x in l {
                o.pen(true, green, None).dot(x.0, 6.0, Color32::BLACK);
            }
        }
        if let Some((p, _, snapped)) = &self.next {
            o.pen(true, if *snapped { Color32::from_rgb(0xff, 0x60, 0x60) } else { green }, None).dot(*p, if *snapped { 8.0 } else { 5.0 }, Color32::BLACK);
        }
    }
    fn text(&self) -> String {
        let n: usize = self.lines.iter().map(|l| l.len()).sum();
        format!("Knife   {n} point{}{}{}   Enter cuts", if n == 1 { "" } else { "s" }, if self.through { "   Cut Through" } else { "" }, if self.straight { "   45°" } else { "" })
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Left mouse", "Add Point".into()), ("Enter", "Cut".into()), ("Right mouse", "New Line".into()), ("Shift", "Middle of Edge".into()), ("Ctrl", "No Snap".into()), ("C", "45°".into()), ("Z", "Cut Through".into()), ("Esc", "Cancel".into())]
    }
    fn can_navigate(&self) -> bool {
        true
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::Crosshair)
    }
}

// ---------------------------------------------------------------- bisect, ruler

/// A line drawn across the view cuts the selected faces along the plane behind it.
struct Bisect {
    from: Option<Pos2>,
    to: Pos2,
}
impl Modal for Bisect {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = &cx.i;
        if i.key(Key::Escape) || i.right {
            return Flow::Cancel;
        }
        self.to = cx.m;
        if i.press {
            self.from = Some(cx.m);
        }
        let Some(a) = self.from.filter(|a| i.release && (*a - cx.m).length() > 5.0) else {
            if i.release {
                self.from = None;
            }
            return Flow::Go;
        };
        let Some((name, m, to, c, _)) = v.work(cx.app) else { return Flow::Cancel };
        let (p, q) = (cx.eye.at_depth_of(a, c), cx.eye.at_depth_of(cx.m, c));
        let n = (q - p).cross(-cx.eye.to_viewer((p + q) * 0.5)).normalize_or(Vec3::X);
        let inv = to.inverse();
        // a plane's normal goes the other way round
        let (lp, ln) = (inv.transform_point3(p), (Mat3::from(to.matrix3).transpose() * n).normalize_or(Vec3::X));
        let faces = mask_of(&m, Domain::Face);
        let faces = if faces.contains(&true) { faces } else { vec![true; m.face_count()] };
        let before = cx.app.session.doc.clone();
        match edit::bisect(&m, &faces, lp, ln, edit::Clear::Nothing, false) {
            Ok(r) if r.edges.is_empty() => {
                cx.app.say(Info, "The line does not cross the mesh");
                Flow::Cancel
            }
            Ok(r) => {
                Viewport::put_mesh(cx.app, &name, r.selected());
                let after = cx.app.session.doc.clone();
                settle(cx.app, "Bisect", "mesh.bisect", json!({"point": lp.to_array(), "normal": ln.to_array(), "space": "local"}), before, after);
                v.active_part = None;
                Flow::Done
            }
            Err(e) => {
                cx.app.say(Warning, e.to_string());
                Flow::Cancel
            }
        }
    }
    fn paint(&self, _v: &Viewport, _eye: &Eye, p: &egui::Painter) {
        if let Some(a) = self.from {
            p.line_segment([a, self.to], Stroke::new(1.5, theme::ACTIVE));
            p.circle_filled(a, 3.0, theme::ACTIVE);
        }
    }
    fn text(&self) -> String {
        "Bisect: draw a line across the mesh".into()
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Left drag", "Cut".into()), ("Esc", "Cancel".into())]
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::Crosshair)
    }
}

struct Ruler {
    a: Vec3,
    b: Vec3,
}
impl Modal for Ruler {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        if cx.i.key(Key::Escape) || cx.i.right {
            return Flow::Cancel;
        }
        self.b = v.ruler_point(cx.m).unwrap_or(self.b);
        if cx.i.release {
            let short = cx.eye.project(self.a).zip(cx.eye.project(self.b)).is_none_or(|(a, b)| (a - b).length() < 4.0);
            if short {
                // a click takes the ruler under the mouse away
                let m = cx.m;
                let eye = &cx.eye;
                v.rulers.retain(|r| overlay::segment_distance(eye, r[0], r[1], m).is_none_or(|d| d.0 > 8.0));
            } else {
                v.rulers.push([self.a, self.b]);
            }
            return Flow::Done;
        }
        Flow::Go
    }
    fn paint(&self, _v: &Viewport, eye: &Eye, p: &egui::Painter) {
        paint_ruler(eye, p, [self.a, self.b]);
    }
    fn text(&self) -> String {
        let d = self.b - self.a;
        format!("{}   X {}   Y {}   Z {}", frame::length_text(d.length()), frame::length_text(d.x), frame::length_text(d.y), frame::length_text(d.z))
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Left drag", "Measure".into()), ("Click", "Remove a ruler".into())]
    }
}
pub(super) fn paint_ruler(eye: &Eye, p: &egui::Painter, [a, b]: [Vec3; 2]) {
    let (Some(x), Some(y)) = (eye.project(a), eye.project(b)) else { return };
    p.line_segment([x, y], Stroke::new(3.0, Color32::from_black_alpha(160)));
    p.line_segment([x, y], Stroke::new(1.5, Color32::WHITE));
    let n = (y - x).normalized().rot90() * 6.0;
    for c in [x, y] {
        p.line_segment([c - n, c + n], Stroke::new(1.5, Color32::WHITE));
    }
    let g = p.layout_no_wrap(frame::length_text(a.distance(b)), theme::font(), Color32::WHITE);
    let r = Rect::from_center_size(x + (y - x) * 0.5, g.size() + v2(12.0, 6.0));
    p.rect_filled(r, 4.0, Color32::from_black_alpha(200));
    p.galley(r.min + v2(6.0, 3.0), g, Color32::WHITE);
}

// ---------------------------------------------------------------- menus

fn c(l: &str, i: impl Into<Option<I>>, id: &'static str) -> Item {
    Item::cmd(l, i, id)
}
fn o(l: &str, op: &'static str, p: Value) -> Item {
    Item::op(l, None, op, p)
}
fn merge_items() -> Vec<Item> {
    let i = |l: &str, to: &str| o(l, "mesh.merge", json!({"to": to}));
    vec![i("At Center", "center"), i("At Cursor", "cursor"), i("Collapse", "collapse"), i("At First", "first"), i("At Last", "last"), Item::line(), o("By Distance", "mesh.merge", json!({"distance": 0.0001}))]
}
fn delete_items() -> Vec<Item> {
    let i = |l: &str, w: &str| o(l, "mesh.delete", json!({"what": w}));
    let d = |l: &str, w: &str| o(l, "mesh.dissolve", json!({"what": w}));
    vec![i("Vertices", "verts"), i("Edges", "edges"), i("Faces", "faces"), i("Only Edges & Faces", "edges_and_faces"), i("Only Faces", "only_faces"), Item::line(), d("Dissolve Vertices", "verts"), d("Dissolve Edges", "edges"), d("Dissolve Faces", "faces"), d("Limited Dissolve", "limited"), Item::line(), o("Collapse Edges & Faces", "mesh.merge", json!({"to": "collapse"}))]
}
pub(super) fn vertex_items() -> Vec<Item> {
    vec![
        c("Extrude Vertices", I::Extrude, "mesh.extrude"),
        c("Bevel Vertices", I::Bevel, "mesh.bevel_vertices"),
        c("New Edge/Face from Vertices", None, "mesh.fill"),
        c("Slide", None, "mesh.slide"),
        c("Rip", None, "mesh.rip"),
        Item::line(),
        o("Subdivide", "mesh.subdivide", json!({"cuts": 1})),
        o("Smooth Vertices", "mesh.smooth", json!({"factor": 0.5})),
        o("Randomize Vertices", "mesh.deform", json!({"kind": "randomize", "amount": 0.05})),
        c("Merge…", None, "mesh.merge_menu"),
        c("Separate…", None, "mesh.separate_menu"),
        c("Delete…", I::Trash, "mesh.delete_menu"),
    ]
}
pub(super) fn edge_items() -> Vec<Item> {
    let mark = |l: &str, w: &str, v: bool| o(l, "mesh.mark", json!({"what": w, "value": v as u8}));
    vec![
        c("Extrude Edges", I::Extrude, "mesh.extrude"),
        c("Bevel Edges", I::Bevel, "mesh.bevel"),
        o("Bridge Edge Loops", "mesh.bridge", json!({})),
        o("Subdivide", "mesh.subdivide", json!({"cuts": 1})),
        c("Loop Cut and Slide", I::LoopCut, "mesh.loop_cut"),
        c("Edge Slide", None, "mesh.slide"),
        Item::line(),
        c("Edge Crease", None, "mesh.crease"),
        mark("Mark Seam", "seam", true),
        mark("Clear Seam", "seam", false),
        mark("Mark Sharp", "sharp", true),
        mark("Clear Sharp", "sharp", false),
        Item::line(),
        o("Dissolve Edges", "mesh.dissolve", json!({"what": "edges"})),
        c("Delete…", I::Trash, "mesh.delete_menu"),
    ]
}
pub(super) fn face_items() -> Vec<Item> {
    vec![
        c("Extrude Faces", I::Extrude, "mesh.extrude"),
        c("Extrude Faces Along Normals", None, "mesh.extrude_normals"),
        c("Extrude Individual Faces", None, "mesh.extrude_individual"),
        c("Inset Faces", I::Inset, "mesh.inset"),
        Item::line(),
        o("Triangulate", "mesh.triangulate", json!({})),
        o("Tris to Quads", "mesh.quads", json!({})),
        o("Subdivide", "mesh.subdivide", json!({"cuts": 1})),
        c("Fill", None, "mesh.fill"),
        Item::line(),
        o("Shade Smooth", "mesh.shade", json!({"smooth": true})),
        o("Shade Flat", "mesh.shade", json!({"smooth": false})),
        o("Flip Normals", "mesh.normals", json!({"action": "flip"})),
        c("Recalculate Outside", None, "mesh.normals_outside"),
        Item::line(),
        c("Split", None, "mesh.split"),
        c("Separate…", None, "mesh.separate_menu"),
        o("Dissolve Faces", "mesh.dissolve", json!({"what": "faces"})),
        c("Delete…", I::Trash, "mesh.delete_menu"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cube() -> Mesh {
        Primitive::from_name("cube").unwrap().build()
    }
    #[test]
    fn ring_of_a_cube_goes_around_it() {
        let m = cube();
        let s = sides(&m);
        for e in 0..12 {
            let (r, closed) = ring(&m, &s, e);
            assert!(closed && r.len() == 4);
            // all low ends lie on the same side
            let d = m.positions[r[0][1] as usize] - m.positions[r[0][0] as usize];
            assert!(r.iter().all(|[a, b]| (m.positions[*b as usize] - m.positions[*a as usize]).dot(d) > 0.9 * d.length_squared()));
        }
    }
    #[test]
    fn edges_slide_to_both_sides() {
        let m = edit::loop_cut(&cube(), 0, 1, 0.0, 0.0).unwrap().selected();
        let w = slide_paths(&m, |p| Some(egui::pos2(p.x, p.y)), Pos2::ZERO).unwrap();
        assert_eq!(w.len(), 4);
        // left of one is left of all: the ends of the slide lie in one plane
        let a: Vec<Vec3> = w.iter().map(|x| x.1).collect();
        let b: Vec<Vec3> = w.iter().map(|x| x.2).collect();
        let d = (b[0] - a[0]).normalize();
        assert!(w.iter().all(|x| (x.1 - a[0]).dot(d).abs() < 1e-5 && (x.2 - b[0]).dot(d).abs() < 1e-5), "{a:?} {b:?}");
    }
}
