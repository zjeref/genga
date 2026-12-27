//! Moving, rotating, scaling: objects, parts of meshes and curves, bones. With axis locks, typed
//! numbers, snapping, pivots, orientations and proportional editing.

use super::{frame::{edited, length_text, number}, overlay::*, pick::*, *};
use crate::calc;
use crate::theme;
use egui::Color32;
use genga_geo::edit;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Move,
    Rotate,
    Scale,
    /// turning around both axes of the screen (R twice)
    Trackball,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    #[default]
    Free,
    Axis(usize),
    /// everything but this axis
    Plane(usize),
}
/// How a transform begins.
#[derive(Default)]
pub struct Start {
    pub lock: Lock,
    /// confirmed by letting go of the mouse button
    pub drag: bool,
    pub from: Option<Pos2>,
    /// axes to use instead of the chosen orientation
    pub axes: Option<Mat3>,
    /// what made the things that are moved, so that both are one step
    pub made_by: Option<Made>,
    pub label: Option<&'static str>,
    /// only this part of the screen moves: X and Y of a view plane
    pub view_plane: bool,
}

/// New parts that hang on the mouse: copies, extrusions. The document already holds them, not moved yet.
pub struct Made {
    pub op: &'static str,
    /// the move becomes `offset`
    pub params: Value,
    /// without the new parts
    pub before: Doc,
    pub label: &'static str,
}

struct ObjectItem {
    name: String,
    world: Affine3A,
    start: Object,
    /// world = parent * basis
    parent: Affine3A,
    weight: f32,
}
struct BoneItem {
    name: String,
    /// posed, armature space
    mat: Mat4,
    basis: Mat4,
    connected: bool,
}
enum Items {
    Objects(Vec<ObjectItem>),
    Mesh { data: String, base: Arc<Mesh>, sel: Vec<bool>, weights: Vec<f32>, group: Vec<u32>, centers: Vec<Vec3>, mirror: Vec<(u32, u32)> },
    Curve { data: String, base: Arc<Curve>, parts: Vec<(usize, usize, u8, f32)> },
    Pose { object: String, base: Arc<Object>, bones: Vec<BoneItem>, reach: bool },
    Rest { data: String, base: Arc<Armature>, ends: Vec<(String, bool, bool)> },
}

/// Numbers being typed: up to three, `Tab` goes to the next.
#[derive(Default)]
pub(super) struct Typed {
    text: [String; 3],
    at: usize,
    minus: [bool; 3],
}
impl Typed {
    pub fn on(&self) -> bool {
        self.text.iter().any(|t| !t.is_empty()) || self.minus.contains(&true)
    }
    pub fn value(&self, i: usize) -> Option<f32> {
        let v = if self.text[i].is_empty() { None } else { calc::eval(&self.text[i], calc::Unit::None).map(|v| v as f32) };
        match (v, self.minus[i]) {
            (Some(v), m) => Some(if m { -v } else { v }),
            _ => None,
        }
    }
    pub fn input(&mut self, i: &Input, parts: usize) -> bool {
        let mut used = false;
        for c in i.text.chars() {
            match c {
                '-' if self.text[self.at].is_empty() || !self.text[self.at].ends_with(['*', '/', '+', '(']) && !self.text[self.at].contains(['*', '/', '+', '(']) => self.minus[self.at] ^= true,
                '0'..='9' | '.' | ',' | '+' | '-' | '*' | '/' | '(' | ')' if c.is_ascii_digit() || c == '.' || c == ',' || c == '(' || !self.text[self.at].is_empty() => self.text[self.at].push(c),
                _ => continue,
            }
            used = true;
        }
        if i.key(Key::Backspace) {
            used = true;
            if self.text[self.at].pop().is_none() {
                self.minus[self.at] = false;
            }
        }
        if i.key(Key::Tab) && self.on() {
            self.at = (self.at + 1) % parts.max(1);
            used = true;
        }
        used
    }
    pub fn show(&self, i: usize) -> String {
        format!("[{}{}{}]", if self.minus[i] { "-" } else { "" }, self.text[i], if self.at == i { "|" } else { "" })
    }
}

pub struct Target {
    pub p: Vec3,
    pub n: Option<Vec3>,
    pub what: SnapElement,
}

pub struct Transform {
    kind: Kind,
    items: Items,
    to_world: Affine3A,
    pivot: Vec3,
    individual: bool,
    axes: Mat3,
    /// global when `axes` are local and the other way round: what pressing X twice gives
    other_axes: Mat3,
    use_other: bool,
    /// every object about its own axes
    own_axes: bool,
    lock: Lock,
    drag: bool,
    view_plane: bool,
    start: Pos2,
    /// the mouse, slower while Shift is held
    now: Pos2,
    seen: Pos2,
    angle: f32,
    last_angle: f32,
    typed: Typed,
    snapped: Option<Target>,
    /// B: pick the point that lands on the target
    choosing: bool,
    base_point: Option<Vec3>,
    made_by: Option<Made>,
    label: String,
    /// bones that `pose.reach` moves by the wrist or ankle, not by their end
    limbs: std::cell::RefCell<HashMap<String, bool>>,
    text: String,
    applied: edit::Move,
    settings: ToolSettings,
    align: bool,
    points: Vec<Vec3>,
    skip: HashSet<String>,
}

impl Viewport {
    /// Axes of an orientation, as columns.
    pub fn orientation_axes(&self, app: &App, o: Orientation) -> Mat3 {
        let doc = &app.session.doc;
        let active = doc.selection.active.as_deref().and_then(|n| self.world_of(n));
        let turned = |m: &Affine3A| Mat3::from_quat(m.to_scale_rotation_translation().1);
        match o {
            Orientation::Global => Mat3::IDENTITY,
            Orientation::View => Mat3::from_quat(self.eye().rot),
            Orientation::Cursor => Mat3::from_quat(euler_to_quat(doc.scene.cursor_rotation, RotationMode::Xyz)),
            Orientation::Local => match (doc.selection.mode, active) {
                (Mode::Pose, Some(m)) => self.active_bone_axes(app, &m).unwrap_or_else(|| turned(&m)),
                (_, Some(m)) => turned(&m),
                _ => Mat3::IDENTITY,
            },
            Orientation::Normal => match (doc.selection.mode, active, edited(doc)) {
                (Mode::Edit, Some(m), Some((_, mesh))) => normal_axes(mesh, &m, self.active_part).unwrap_or_else(|| turned(&m)),
                (Mode::Pose, Some(m), _) => self.active_bone_axes(app, &m).unwrap_or_else(|| turned(&m)),
                (_, Some(m), _) => turned(&m),
                _ => Mat3::IDENTITY,
            },
        }
    }
    fn active_bone_axes(&self, app: &App, m: &Affine3A) -> Option<Mat3> {
        let doc = &app.session.doc;
        let n = doc.selection.active.as_deref()?;
        let ObjectData::Armature(a) = &doc.objects.get(n)?.data else { return None };
        let a = doc.armature(a).ok()?;
        let b = doc.selection.active_bone.as_ref()?;
        let i = a.bones.get_index_of(b)?;
        let e = self.prepared.as_ref()?.scene.objects.get(n)?;
        let mat = *m * e.bones.get(i).copied().unwrap_or(Affine3A::from_mat4(a.bones[i].rest_matrix()));
        Some(Mat3::from_quat(mat.to_scale_rotation_translation().1))
    }
    /// The point things turn around, in the world.
    pub fn pivot(&self, app: &App) -> Option<Vec3> {
        let doc = &app.session.doc;
        let sel = &doc.selection;
        let how = doc.scene.tool.transform_pivot_point;
        let points = if sel.mode == Mode::Object { sel.objects.iter().filter_map(|n| self.world_of(n)).map(|m| m.translation.into()).collect() } else { self.selected_points(app) };
        if points.is_empty() {
            return None;
        }
        Some(match how {
            Pivot::Cursor => doc.scene.cursor_location,
            Pivot::BoundingBoxCenter => {
                let b = Aabb::from_points(&points);
                b.center()
            }
            Pivot::ActiveElement => self.active_point(app).unwrap_or_else(|| mean(&points)),
            _ => mean(&points),
        })
    }
    pub(super) fn active_point(&self, app: &App) -> Option<Vec3> {
        let doc = &app.session.doc;
        let n = doc.selection.active.as_deref()?;
        let m = self.world_of(n)?;
        match doc.selection.mode {
            Mode::Object => Some(m.translation.into()),
            Mode::Edit => {
                let (_, mesh) = edited(doc)?;
                let (k, i) = self.active_part?;
                ((i as usize) < genga_geo::select::count(mesh, k)).then(|| m.transform_point3(genga_geo::select::center(mesh, k, i)))
            }
            Mode::Pose => {
                let axes = self.active_bone_matrix(app)?;
                Some((m * axes).translation.into())
            }
            _ => None,
        }
    }
    fn active_bone_matrix(&self, app: &App) -> Option<Affine3A> {
        let doc = &app.session.doc;
        let n = doc.selection.active.as_deref()?;
        let ObjectData::Armature(a) = &doc.objects.get(n)?.data else { return None };
        let i = doc.armature(a).ok()?.bones.get_index_of(doc.selection.active_bone.as_ref()?)?;
        self.prepared.as_ref()?.scene.objects.get(n)?.bones.get(i).copied()
    }

    /// Begin to move, turn or size what is selected. False when there is nothing.
    pub fn transform(&mut self, app: &mut App, kind: Kind, s: Start) -> bool {
        app.finish_edit();
        let tool = app.session.doc.scene.tool.clone();
        let Some(pivot) = self.pivot(app) else { return false };
        let Some((items, to_world, points, skip)) = self.items(app, pivot, &tool) else { return false };
        let orient = tool.transform_orientation;
        let normal_ok = s.axes.is_none();
        let axes = s.axes.unwrap_or_else(|| self.orientation_axes(app, orient));
        let other = if orient == Orientation::Global && normal_ok { self.orientation_axes(app, Orientation::Local) } else { Mat3::IDENTITY };
        let m = s.from.or(self.mouse).unwrap_or(self.area.center());
        let label = s.label.unwrap_or(match kind {
            Kind::Move => "Move",
            Kind::Rotate | Kind::Trackball => "Rotate",
            Kind::Scale => "Scale",
        });
        self.start(Transform {
            kind,
            items,
            to_world,
            pivot,
            individual: tool.transform_pivot_point == Pivot::IndividualOrigins,
            axes,
            other_axes: other,
            use_other: false,
            own_axes: orient == Orientation::Local && normal_ok,
            lock: s.lock,
            drag: s.drag,
            view_plane: s.view_plane,
            start: m,
            now: m,
            seen: m,
            angle: 0.0,
            last_angle: f32::NAN,
            typed: Typed::default(),
            snapped: None,
            choosing: false,
            base_point: None,
            made_by: s.made_by,
            label: label.into(),
            limbs: Default::default(),
            text: String::new(),
            applied: edit::Move::default(),
            align: self.align_to_normal,
            settings: tool,
            points,
            skip,
        });
        true
    }

    #[allow(clippy::type_complexity)]
    fn items(&self, app: &App, pivot: Vec3, tool: &ToolSettings) -> Option<(Items, Affine3A, Vec<Vec3>, HashSet<String>)> {
        let doc = &app.session.doc;
        let sel = &doc.selection;
        let scene = &self.prepared.as_ref()?.scene;
        if sel.mode == Mode::Object {
            // children of moved objects follow by themselves
            let above = |n: &str| {
                let mut p = doc.objects.get(n).and_then(|o| o.parent.clone());
                for _ in 0..256 {
                    match p {
                        Some(q) if sel.objects.contains(&q) => return true,
                        Some(q) => p = doc.objects.get(&q).and_then(|o| o.parent.clone()),
                        None => return false,
                    }
                }
                false
            };
            let mut list: Vec<(String, f32)> = sel.objects.iter().filter(|n| !above(n) && scene.objects.get(*n).is_some_and(|o| o.visible)).map(|n| (n.clone(), 1.0)).collect();
            let mut skip: HashSet<String> = list.iter().flat_map(|n| doc.with_descendants(&n.0)).collect();
            if tool.use_proportional_edit {
                let at: Vec<Vec3> = list.iter().map(|n| scene.objects[&n.0].matrix_world.translation.into()).collect();
                for (n, o) in &scene.objects {
                    if o.visible && !skip.contains(n) && doc.objects.get(n).is_some_and(|x| x.parent.is_none() && !x.hide_select) {
                        let p: Vec3 = o.matrix_world.translation.into();
                        let d = at.iter().map(|q| q.distance(p)).fold(f32::INFINITY, f32::min);
                        list.push((n.clone(), d));
                    }
                }
                skip.extend(list.iter().map(|n| n.0.clone()));
            }
            let k = sel.objects.iter().filter(|n| !above(n)).count();
            let frame = doc.scene.frame_current;
            let items: Vec<ObjectItem> = list
                .into_iter()
                .enumerate()
                .filter_map(|(i, (name, d))| {
                    let start = with_animation(doc, &name, frame)?;
                    let world = scene.objects.get(&name)?.matrix_world;
                    let parent = world * Affine3A::from_mat4(start.matrix_basis()).inverse();
                    // for the others the weight field holds the distance until the first step
                    Some(ObjectItem { name, world, start, parent, weight: if i < k { -1.0 } else { d } })
                })
                .collect();
            let mut points: Vec<Vec3> = vec![];
            for i in scene.instances.iter().filter(|i| sel.objects.contains(&*i.object)) {
                if i.mesh.positions.len() < 5000 {
                    points.extend(i.mesh.positions.iter().map(|p| i.transform.transform_point3(*p)));
                } else {
                    points.extend(i.mesh.positions.iter().step_by(i.mesh.positions.len() / 5000).map(|p| i.transform.transform_point3(*p)));
                }
            }
            if points.is_empty() {
                points = items.iter().map(|i| i.world.translation.into()).collect();
            }
            return (!items.is_empty()).then_some((Items::Objects(items), Affine3A::IDENTITY, points, skip));
        }
        let name = sel.active.clone()?;
        let m = self.world_of(&name)?;
        let ob = doc.objects.get(&name)?;
        let points = self.selected_points(app);
        let skip = HashSet::from([name.clone()]);
        let items = match &ob.data {
            ObjectData::Mesh(data) if sel.mode == Mode::Edit => {
                let base = doc.meshes.get(data)?.clone();
                let sel: Vec<bool> = (0..base.vert_count()).map(|i| base.vert_select.get(i) == Some(&1)).collect();
                if !sel.contains(&true) {
                    return None;
                }
                let (group, centers) = if tool.transform_pivot_point == Pivot::IndividualOrigins { edit::selected_islands(&base, &sel) } else { (vec![], vec![]) };
                let mirror = if tool.use_mesh_mirror_x { mirrored(&base, &sel) } else { vec![] };
                Items::Mesh { data: data.clone(), sel, weights: vec![], group, centers, mirror, base }
            }
            ObjectData::Curve(data) if sel.mode == Mode::Edit => {
                let base = doc.curves.get(data)?.clone();
                let mut parts: Vec<(usize, usize, u8, f32)> = self.curve_picks.iter().map(|(s, p, k)| (*s as usize, *p as usize, *k, 1.0)).filter(|x| base.splines.get(x.0).is_some_and(|s| x.1 < s.points.len())).collect();
                if tool.use_proportional_edit {
                    let inv = m.inverse();
                    let r = tool.proportional_size / inv.matrix3.x_axis.length().recip().max(1e-9);
                    let at: Vec<Vec3> = points.iter().map(|p| inv.transform_point3(*p)).collect();
                    for (s, l) in base.splines.iter().enumerate() {
                        for (p, q) in l.points.iter().enumerate() {
                            if !parts.iter().any(|x| x.0 == s && x.1 == p) {
                                let d = at.iter().map(|a| a.distance(q.co)).fold(f32::INFINITY, f32::min);
                                let w = tool.proportional_falloff.at(d / r);
                                if d < r && w > 0.0 {
                                    parts.push((s, p, 0, w));
                                }
                            }
                        }
                    }
                }
                Items::Curve { data: data.clone(), base, parts }
            }
            ObjectData::Armature(data) if sel.mode == Mode::Pose => {
                let a = doc.armature(data).ok()?;
                let e = scene.objects.get(&name)?;
                let above = |b: &str| {
                    let mut p = a.bones.get(b).and_then(|b| b.parent.clone());
                    while let Some(q) = p {
                        if sel.bones.contains(&q) {
                            return true;
                        }
                        p = a.bones.get(&q).and_then(|b| b.parent.clone());
                    }
                    false
                };
                let frame = doc.scene.frame_current;
                let start = with_animation(doc, &name, frame)?;
                let bones: Vec<BoneItem> = sel
                    .bones
                    .iter()
                    .filter(|b| !above(b))
                    .filter_map(|b| {
                        let i = a.bones.get_index_of(b)?;
                        let mat = e.bones.get(i).map_or(a.bones[i].rest_matrix(), |m| Mat4::from(*m));
                        let basis = start.pose.bones.get(b).map_or(Mat4::IDENTITY, |p| p.matrix_basis());
                        Some(BoneItem { name: b.clone(), mat, basis, connected: a.bones[i].use_connect && a.bones[i].parent.is_some() })
                    })
                    .collect();
                if bones.is_empty() {
                    return None;
                }
                let reach = bones.iter().all(|b| b.connected);
                Items::Pose { object: name, base: Arc::new(start), bones, reach }
            }
            ObjectData::Armature(data) if sel.mode == Mode::Edit => {
                let base = doc.armatures.get(data)?.clone();
                let ends = base
                    .bones
                    .keys()
                    .filter_map(|b| {
                        let all = sel.bones.contains(b);
                        let (h, t) = (all || self.bone_ends.contains(&(b.clone(), 1)), all || self.bone_ends.contains(&(b.clone(), 2)));
                        (h || t).then(|| (b.clone(), h, t))
                    })
                    .collect::<Vec<_>>();
                if ends.is_empty() {
                    return None;
                }
                Items::Rest { data: data.clone(), base, ends }
            }
            _ => return None,
        };
        let _ = pivot;
        Some((items, m, points, skip))
    }

    /// What the mouse can snap to: the nearest vertex or edge on the screen, or the surface below.
    pub(super) fn snap_target(&self, m: Pos2, what: SnapElement, skip: &HashSet<String>, own: Option<(&Mesh, &Affine3A, &[bool])>) -> Option<Target> {
        let p = self.prepared.as_ref()?;
        let eye = self.eye();
        let (o, d) = eye.ray(m);
        let local = self.local.as_ref();
        let wanted = |i: &EvalInstance| !skip.contains(&*i.object) && local.is_none_or(|l| l.contains(&*i.object));
        let front = surfaces(p, o, d, &wanted).into_iter().next();
        match what {
            SnapElement::Face => {
                let mut best = front.map(|h| (h.depth, h.point, h.normal));
                if let Some((mesh, t, moving)) = own {
                    let all = MeshView { mesh, to_world: *t, eye, bvh: Some(Arc::new(genga_geo::bvh::MeshBvh::new(mesh))), hidden: Hidden::of(mesh) };
                    if let Some((f, q, n)) = all.surface(m) {
                        let still = mesh.face_verts(f as usize).iter().all(|v| !moving[*v as usize]);
                        let z = (q - o).dot(d);
                        if still && best.is_none_or(|b| z < b.0) {
                            best = Some((z, q, n));
                        }
                    }
                }
                best.map(|b| Target { p: b.1, n: Some(b.2), what })
            }
            SnapElement::Volume => {
                let h = front?;
                let i = &p.scene.instances[h.instance as usize];
                let inv = i.transform.inverse();
                let (lo, ld) = (inv.transform_point3(h.point + d * 1e-4), inv.transform_vector3(d));
                let out = ray_mesh(&i.mesh, lo, ld).map_or(0.0, |x| x.0);
                Some(Target { p: h.point + d * out * 0.5, n: Some(h.normal), what })
            }
            SnapElement::Vertex | SnapElement::Edge => {
                let limit = front.as_ref().map(|h| h.depth);
                let mut best: Option<(f32, Vec3, Option<Vec3>)> = None;
                let mut look = |mesh: &Mesh, t: &Affine3A, moving: Option<&[bool]>| {
                    let v = MeshView { mesh, to_world: *t, eye, bvh: None, hidden: Hidden::of(mesh) };
                    let at = v.screen();
                    let free = |i: u32| moving.is_none_or(|s| !s[i as usize]);
                    let near = |q: Vec3| limit.is_none_or(|l| (q - o).dot(d) <= l * 1.002 + eye.point_size(q) * 3.0 || self.style.xray);
                    if what == SnapElement::Vertex {
                        for (i, s) in at.iter().enumerate() {
                            let Some(s) = s else { continue };
                            let dist = (*s - m).length();
                            if dist < 24.0 && best.as_ref().is_none_or(|b| dist < b.0) && free(i as u32) {
                                let q = t.transform_point3(mesh.positions[i]);
                                if near(q) {
                                    best = Some((dist, q, None));
                                }
                            }
                        }
                    } else {
                        for e in mesh.edges.iter() {
                            let (Some(a), Some(b)) = (at[e[0] as usize], at[e[1] as usize]) else { continue };
                            if !free(e[0]) || !free(e[1]) {
                                continue;
                            }
                            let (dist, _) = segment_2d(a, b, m);
                            if dist < 24.0 && best.as_ref().is_none_or(|b| dist < b.0) {
                                let (a, b) = (t.transform_point3(mesh.positions[e[0] as usize]), t.transform_point3(mesh.positions[e[1] as usize]));
                                let k = nearest_on_line(a, b - a, o, d).clamp(0.0, 1.0);
                                let q = a.lerp(b, k);
                                if near(q) {
                                    best = Some((dist, q, None));
                                }
                            }
                        }
                    }
                };
                for (i, x) in p.scene.instances.iter().enumerate() {
                    let (c, r) = p.ball(i);
                    let reach = r + eye.point_size(c) * 24.0;
                    if (c - o).cross(d).length() > reach || !wanted(x) {
                        continue;
                    }
                    if let Some(mesh) = p.scene.objects.get(&*x.object).and_then(|e| e.mesh.as_ref()) {
                        look(mesh, &x.transform, None);
                    }
                }
                if let Some((mesh, t, moving)) = own {
                    look(mesh, t, Some(moving));
                }
                best.map(|b| Target { p: b.1, n: b.2.or(front.map(|f| f.normal)), what })
            }
            _ => None,
        }
    }
}

fn mean(p: &[Vec3]) -> Vec3 {
    let c = p.iter().fold(glam::DVec3::ZERO, |a, b| a + b.as_dvec3()) / p.len().max(1) as f64;
    c.as_vec3()
}
/// An object with the animated values of a frame in its fields.
fn with_animation(doc: &Doc, name: &str, frame: f32) -> Option<Object> {
    let mut o = (**doc.objects.get(name)?).clone();
    let Some(a) = o.animation.action.as_ref().and_then(|a| doc.actions.get(a)) else { return Some(o) };
    let sets: Vec<_> = a.fcurves.iter().filter(|c| !c.mute && !c.keyframes.is_empty()).collect();
    for c in sets {
        let v = c.eval(frame);
        let i = c.array_index as usize;
        let put = |t: &mut Vec3| {
            if i < 3 {
                t[i] = v;
            }
        };
        let quat = |q: &mut Quat| {
            let mut x = [q.w, q.x, q.y, q.z];
            if i < 4 {
                x[i] = v;
            }
            *q = Quat::from_xyzw(x[1], x[2], x[3], x[0]);
        };
        match props::split_bone(&c.data_path) {
            Some((b, field)) => {
                let p = o.pose.bones.entry(b.to_string()).or_default();
                match field {
                    "location" => put(&mut p.location),
                    "rotation_euler" => put(&mut p.rotation_euler),
                    "scale" => put(&mut p.scale),
                    "rotation_quaternion" => quat(&mut p.rotation_quaternion),
                    _ => {}
                }
            }
            None => match &*c.data_path {
                "location" => put(&mut o.location),
                "rotation_euler" => put(&mut o.rotation_euler),
                "scale" => put(&mut o.scale),
                "rotation_quaternion" => quat(&mut o.rotation_quaternion),
                _ => {}
            },
        }
    }
    Some(o)
}
fn is_animated(doc: &Doc, name: &str, path: &str) -> bool {
    doc.objects.get(name).and_then(|o| o.animation.action.as_ref()).and_then(|a| doc.actions.get(a)).is_some_and(|a| a.fcurves.iter().any(|c| c.data_path == path))
}
/// Key a channel when it is animated already or automatic keys are on.
pub(super) fn auto_key(doc: &mut Doc, name: &str, path: &str) {
    if doc.scene.tool.use_keyframe_insert_auto || is_animated(doc, name, path) {
        let f = doc.scene.frame_current;
        let _ = doc.key_current(Kind_::Object, name, path, f, Interpolation::Bezier);
    }
}
use genga_core::Kind as Kind_;

/// Pairs of vertices that mirror each other in X; the first one is moved.
fn mirrored(m: &Mesh, sel: &[bool]) -> Vec<(u32, u32)> {
    let key = |p: Vec3| ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64, (p.z * 1e4).round() as i64);
    let at: HashMap<_, u32> = m.positions.iter().zip(0..).map(|(p, i)| (key(*p), i)).collect();
    (0..m.vert_count()).filter(|i| sel[*i]).filter_map(|i| at.get(&key(m.positions[i] * vec3(-1.0, 1.0, 1.0))).map(|j| (i as u32, *j))).filter(|(i, j)| i == j || !sel[*j as usize]).collect()
}
/// Axes on the selection: Z along the average normal, X along an edge.
pub fn normal_axes(m: &Mesh, t: &Affine3A, active: Option<(Domain, u32)>) -> Option<Mat3> {
    let nt = t.matrix3.inverse().transpose();
    let on = |b: &[u8], i: usize| b.get(i) == Some(&1);
    let mut n = Vec3::ZERO;
    let mut x = Vec3::ZERO;
    let faces: Vec<usize> = match active {
        Some((Domain::Face, f)) if on(&m.face_select, f as usize) => vec![f as usize],
        _ => (0..m.face_count()).filter(|f| on(&m.face_select, *f)).collect(),
    };
    for f in &faces {
        n += m.face_normal_raw(*f);
        let v = m.face_verts(*f);
        x = m.positions[v[1] as usize] - m.positions[v[0] as usize];
    }
    if n.length_squared() < 1e-16 {
        let vn = m.vert_normals();
        (0..m.vert_count()).filter(|v| on(&m.vert_select, *v)).for_each(|v| n += vn[v]);
        if let Some(e) = (0..m.edge_count()).find(|e| on(&m.edge_select, *e)) {
            x = m.positions[m.edges[e][1] as usize] - m.positions[m.edges[e][0] as usize];
        }
    }
    let n = Vec3::from(nt * glam::Vec3A::from(n)).try_normalize()?;
    let x = t.transform_vector3(x);
    let x = (x - n * x.dot(n)).try_normalize().unwrap_or_else(|| n.any_orthonormal_vector());
    Some(Mat3::from_cols(x, n.cross(x), n))
}
/// Parameter on the line `a + t * dir` nearest to a ray.
pub fn nearest_on_line(a: Vec3, dir: Vec3, o: Vec3, d: Vec3) -> f32 {
    let w = a - o;
    let (aa, bb, ab) = (dir.dot(dir), d.dot(d), dir.dot(d));
    let den = aa * bb - ab * ab;
    if den.abs() < 1e-12 * aa.max(1e-20) * bb {
        return 0.0;
    }
    (ab * d.dot(w) - bb * dir.dot(w)) / den
}

impl Transform {
    fn frame_axes(&self) -> Mat3 {
        if self.use_other { self.other_axes } else { self.axes }
    }
    fn axis_name(&self) -> String {
        let n = ["X", "Y", "Z"];
        let how = if self.use_other == (self.settings.transform_orientation == Orientation::Global) {
            match self.settings.transform_orientation {
                Orientation::Global => "local",
                Orientation::Local => "local",
                Orientation::Normal => "normal",
                Orientation::View => "view",
                Orientation::Cursor => "cursor",
            }
        } else {
            "global"
        };
        match self.lock {
            Lock::Free => String::new(),
            Lock::Axis(i) => format!("   along {how} {}", n[i]),
            Lock::Plane(i) => format!("   locking {how} {}", n[i]),
        }
    }
    fn press_axis(&mut self, i: usize, plane: bool) {
        let want = if plane && self.kind != Kind::Rotate { Lock::Plane(i) } else { Lock::Axis(i) };
        if self.lock != want {
            (self.lock, self.use_other) = (want, false);
        } else if !self.use_other {
            self.use_other = true;
        } else {
            (self.lock, self.use_other) = (Lock::Free, false);
        }
        if self.kind == Kind::Trackball {
            self.kind = Kind::Rotate;
        }
    }
    fn own(&self) -> Option<(&Mesh, &Affine3A, &[bool])> {
        match &self.items {
            Items::Mesh { base, sel, .. } => Some((base, &self.to_world, sel)),
            _ => None,
        }
    }

    /// The movement the mouse, the numbers and snapping ask for.
    fn solve(&mut self, v: &Viewport, cx: &Cx) -> edit::Move {
        let eye = &cx.eye;
        let a = self.frame_axes();
        let snap = self.settings.use_snap != cx.i.mods.ctrl;
        let fine = cx.i.mods.shift;
        let mut out = edit::Move { pivot: self.pivot, axes: Quat::from_mat3(&a).normalize(), ..Default::default() };
        self.snapped = None;
        match self.kind {
            Kind::Move => {
                let mut d = match self.lock {
                    Lock::Free => eye.at_depth_of(self.now, self.pivot) - eye.at_depth_of(self.start, self.pivot),
                    Lock::Axis(i) => {
                        let n = a.col(i);
                        let along = |m: Pos2| {
                            let (o, d) = eye.ray(m);
                            nearest_on_line(self.pivot, n, o, d)
                        };
                        // an axis that points at the viewer follows the mouse up and down
                        if eye.to_viewer(self.pivot).dot(n).abs() > 0.995 { n * (self.start.y - self.now.y) * eye.point_size(self.pivot) } else { n * (along(self.now) - along(self.start)) }
                    }
                    Lock::Plane(i) => {
                        let n = a.col(i);
                        match (eye.on_plane(self.now, self.pivot, n), eye.on_plane(self.start, self.pivot, n)) {
                            (Some(p), Some(q)) if eye.to_viewer(self.pivot).dot(n).abs() > 0.05 => p - q,
                            _ => {
                                let d = eye.drag(self.now - self.start, self.pivot);
                                d - n * d.dot(n)
                            }
                        }
                    }
                };
                let hold = |d: Vec3| match self.lock {
                    Lock::Free => d,
                    Lock::Axis(i) => a.col(i) * d.dot(a.col(i)),
                    Lock::Plane(i) => d - a.col(i) * d.dot(a.col(i)),
                };
                if self.typed.on() {
                    let val = |i: usize| self.typed.value(i).unwrap_or(0.0);
                    d = match self.lock {
                        Lock::Axis(i) => a.col(i) * val(0),
                        Lock::Plane(i) => {
                            let (u, w) = ([1, 0, 0][i], [2, 2, 1][i]);
                            a.col(u) * val(0) + a.col(w) * val(1)
                        }
                        Lock::Free => a * vec3(val(0), val(1), val(2)),
                    };
                } else if snap {
                    match self.settings.snap_element {
                        SnapElement::Increment | SnapElement::Grid => {
                            let step = grid_step(eye, self.pivot) * if fine { 0.1 } else { 1.0 };
                            let round = |x: f32| (x / step).round() * step;
                            if self.settings.snap_element == SnapElement::Grid {
                                let p = self.pivot + d;
                                let q = p.map(round);
                                d = hold(q - self.pivot);
                            } else {
                                let l = a.transpose() * d;
                                d = a * l.map(round);
                            }
                        }
                        what => {
                            if let Some(t) = v.snap_target(cx.m, what, &self.skip, self.own()) {
                                let base = self.base_point.unwrap_or_else(|| self.nearest_point(&t, eye));
                                d = hold(t.p - base);
                                self.snapped = Some(t);
                            }
                        }
                    }
                }
                out.translation = d;
                if let (Some(Target { n: Some(n), .. }), true) = (&self.snapped, self.align) {
                    out.rotation = Quat::from_rotation_arc(Vec3::Z, *n);
                }
                let l = a.transpose() * d;
                self.text = match self.lock {
                    Lock::Axis(i) if self.typed.on() => format!("D: {} m = {}{}", self.typed.show(0), length_text(l[i]), self.axis_name()),
                    Lock::Axis(i) => format!("D: {}{}", length_text(l[i]), self.axis_name()),
                    _ if self.typed.on() => format!("D: {} {} {} m  ({}){}", self.typed.show(0), self.typed.show(1), self.typed.show(2), length_text(d.length()), self.axis_name()),
                    _ => format!("Dx: {}   Dy: {}   Dz: {}   ({}){}", length_text(l.x), length_text(l.y), length_text(l.z), length_text(d.length()), self.axis_name()),
                };
            }
            Kind::Rotate => {
                let c = eye.project(self.pivot).unwrap_or(eye.area.center());
                let front = eye.to_viewer(self.pivot);
                let axis = match self.lock {
                    Lock::Free => front,
                    Lock::Axis(i) | Lock::Plane(i) => a.col(i),
                };
                let side = if axis.dot(front) < 0.0 { -1.0 } else { 1.0 };
                // a ring that is pulled stays under the mouse; otherwise the angle on the screen counts
                let flat = self.drag && axis.dot(front).abs() > 0.15;
                let (u, v) = axis.any_orthonormal_pair();
                let dir = |m: Pos2| match eye.on_plane(m, self.pivot, axis).filter(|_| flat) {
                    Some(p) => -side * (p - self.pivot).dot(v).atan2((p - self.pivot).dot(u)),
                    None => (m - c).angle(),
                };
                if self.last_angle.is_nan() {
                    self.last_angle = dir(self.start);
                }
                let mut step = dir(self.now) - self.last_angle;
                step -= (step / std::f32::consts::TAU).round() * std::f32::consts::TAU;
                if (self.now - c).length() > 1.0 {
                    self.angle -= step;
                    self.last_angle = dir(self.now);
                }
                let mut ang = self.angle * side;
                if let Some(x) = self.typed.value(0) {
                    ang = x.to_radians();
                } else if self.typed.on() {
                    ang = 0.0;
                } else if snap {
                    let s = if fine { 1.0f32 } else { 5.0 }.to_radians();
                    ang = (ang / s).round() * s;
                }
                out.rotation = Quat::from_axis_angle(axis, ang);
                self.text = if self.typed.on() { format!("Rotation: {}° = {}°{}", self.typed.show(0), number(ang.to_degrees()), self.axis_name()) } else { format!("Rotation: {:.2}°{}", ang.to_degrees(), self.axis_name()) };
            }
            Kind::Trackball => {
                let d = self.now - self.start;
                out.rotation = Quat::from_axis_angle(eye.up(), d.x * 0.01) * Quat::from_axis_angle(eye.right(), d.y * 0.01);
                self.text = format!("Trackball: {:.1}°  {:.1}°", (d.y * 0.01).to_degrees(), (d.x * 0.01).to_degrees());
            }
            Kind::Scale => {
                let c = eye.project(self.pivot).unwrap_or(eye.area.center());
                let (s0, s1) = (self.start - c, self.now - c);
                let mut k = s1.length() / s0.length().max(4.0);
                if s0.dot(s1) < 0.0 {
                    k = -k;
                }
                if snap && !self.typed.on() {
                    let s = if fine { 0.01 } else { 0.1 };
                    k = (k / s).round() * s;
                }
                let mut s = match self.lock {
                    Lock::Free => Vec3::splat(k),
                    Lock::Axis(i) => {
                        let mut s = Vec3::ONE;
                        s[i] = k;
                        s
                    }
                    Lock::Plane(i) => {
                        let mut s = Vec3::splat(k);
                        s[i] = 1.0;
                        s
                    }
                };
                if self.typed.on() {
                    let one = self.typed.value(0).unwrap_or(1.0);
                    s = match self.lock {
                        Lock::Free if self.typed.at == 0 && self.typed.text[1].is_empty() => Vec3::splat(one),
                        Lock::Free => vec3(one, self.typed.value(1).unwrap_or(1.0), self.typed.value(2).unwrap_or(1.0)),
                        Lock::Axis(i) => {
                            let mut s = Vec3::ONE;
                            s[i] = one;
                            s
                        }
                        Lock::Plane(i) => {
                            let mut s = Vec3::splat(one);
                            s[i] = 1.0;
                            s
                        }
                    };
                }
                out.scale = s;
                self.text = match self.lock {
                    _ if self.typed.on() => format!("Scale: {}{}", self.typed.show(0), self.axis_name()),
                    Lock::Free => format!("Scale: {:.4}", s.x),
                    Lock::Axis(i) => format!("Scale: {:.4}{}", s[i], self.axis_name()),
                    Lock::Plane(i) => format!("Scale: {:.4}{}", s[(i + 1) % 3], self.axis_name()),
                };
            }
        }
        if self.settings.use_proportional_edit {
            self.text += &format!("   Proportional size: {}", length_text(self.settings.proportional_size));
        }
        out
    }
    /// The selected point that should land on a target: for surfaces the one that touches first.
    fn nearest_point(&self, t: &Target, eye: &Eye) -> Vec3 {
        if let (SnapElement::Face, Some(n), Items::Objects(_)) = (t.what, t.n, &self.items) {
            if self.align {
                // it will stand on its bottom
                let low = self.points.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
                return vec3(self.pivot.x, self.pivot.y, low.min(self.pivot.z));
            }
            let deep = self.points.iter().map(|p| (self.pivot - *p).dot(n)).fold(0.0, f32::max);
            return self.pivot - n * deep;
        }
        let at = eye.project(t.p).unwrap_or(self.start);
        let from = self.start + (at - self.now);
        // nearest to where the mouse took hold
        let _ = from;
        self.points.iter().copied().min_by(|a, b| (*a - t.p).length_squared().total_cmp(&(*b - t.p).length_squared())).unwrap_or(self.pivot)
    }

    fn weights(&mut self) {
        let connected = self.align_connected();
        let t = &self.settings;
        let scale = Vec3::from(self.to_world.matrix3.x_axis).length().max(1e-9);
        match &mut self.items {
            Items::Mesh { base, sel, weights, .. } => {
                *weights = if t.use_proportional_edit {
                    edit::influence(base, sel, &edit::Proportional { radius: t.proportional_size / scale, falloff: t.proportional_falloff, connected })
                } else {
                    vec![]
                };
            }
            _ => {}
        }
    }
    fn align_connected(&self) -> bool {
        false
    }

    fn apply(&mut self, app: &mut App, mv: &edit::Move) {
        let label = self.label.clone();
        let inv = self.to_world.inverse();
        // the same movement in the space of the data
        let into = |mv: &edit::Move, pivot: Vec3| {
            let to = |p: Vec3| {
                let w = self.to_world.transform_point3(p);
                w
            };
            let _ = to;
            edit::Move { pivot, ..*mv }
        };
        let move_point = |p: Vec3, w: f32, pivot: Option<Vec3>, mv: &edit::Move| -> Vec3 {
            let q = self.to_world.transform_point3(p);
            let m = into(mv, pivot.map_or(mv.pivot, |c| self.to_world.transform_point3(c)));
            // translations stay exact: no way there and back through the world
            if mv.rotation == Quat::IDENTITY && mv.scale == Vec3::ONE {
                return p + inv.transform_vector3(mv.translation * w);
            }
            inv.transform_point3(m.apply(q, w))
        };
        match &self.items {
            Items::Objects(list) => {
                let t = &self.settings;
                let changes: Vec<(String, Object)> = list
                    .iter()
                    .filter_map(|o| {
                        let w = if o.weight < 0.0 { 1.0 } else { t.proportional_falloff.at(o.weight / t.proportional_size.max(1e-9)) };
                        if w <= 0.0 && o.weight >= 0.0 {
                            return Some((o.name.clone(), o.start.clone()));
                        }
                        Some((o.name.clone(), self.moved(o, w, mv)))
                    })
                    .collect();
                let kind = self.kind;
                let turned = mv.rotation != Quat::IDENTITY;
                app.edit(&label, |d| {
                    for (n, o) in changes {
                        let Ok(x) = d.object_mut(&n) else { continue };
                        (x.location, x.rotation_euler, x.rotation_quaternion, x.rotation_axis_angle, x.scale) = (o.location, o.rotation_euler, o.rotation_quaternion, o.rotation_axis_angle, o.scale);
                        let rot = match x.rotation_mode {
                            RotationMode::Quaternion => "rotation_quaternion",
                            RotationMode::AxisAngle => "rotation_axis_angle",
                            _ => "rotation_euler",
                        };
                        auto_key(d, &n, "location");
                        if turned {
                            auto_key(d, &n, rot);
                        }
                        if kind == Kind::Scale {
                            auto_key(d, &n, "scale");
                        }
                    }
                });
            }
            Items::Mesh { data, base, sel, weights, group, centers, mirror, .. } => {
                let mut p: Vec<Vec3> = {
                    use rayon::prelude::*;
                    base.positions
                        .par_iter()
                        .enumerate()
                        .with_min_len(2048)
                        .map(|(i, p)| {
                            let w = if sel[i] { 1.0 } else { weights.get(i).copied().unwrap_or(0.0) };
                            if w == 0.0 {
                                return *p;
                            }
                            let c = if self.individual { group.get(i).and_then(|g| centers.get(*g as usize)).copied() } else { None };
                            move_point(*p, w, c, mv)
                        })
                        .collect()
                };
                for (i, j) in mirror {
                    p[*j as usize] = if i == j { p[*i as usize] * vec3(0.0, 1.0, 1.0) } else { p[*i as usize] * vec3(-1.0, 1.0, 1.0) };
                }
                let mut m = (**base).clone();
                edit::set_positions(&mut m, p);
                app.edit(&label, |d| _ = d.meshes.insert(data.clone(), Arc::new(m)));
            }
            Items::Curve { data, base, parts } => {
                let mut c = (**base).clone();
                let whole: HashSet<(usize, usize)> = parts.iter().filter(|p| p.2 == 0).map(|p| (p.0, p.1)).collect();
                for (s, i, k, w) in parts {
                    let q = &base.splines[*s].points[*i];
                    let t = &mut c.splines[*s].points[*i];
                    match k {
                        0 => {
                            t.co = move_point(q.co, *w, None, mv);
                            t.handle_left = move_point(q.handle_left, *w, None, mv);
                            t.handle_right = move_point(q.handle_right, *w, None, mv);
                        }
                        k if !whole.contains(&(*s, *i)) => {
                            let left = *k == 1;
                            let (h, o) = if left { (q.handle_left, q.handle_right) } else { (q.handle_right, q.handle_left) };
                            let n = move_point(h, *w, None, mv);
                            // the other handle stays in line
                            let opposite = q.co - (n - q.co).normalize_or_zero() * (o - q.co).length();
                            let aligned = matches!(if left { q.handle_left_type } else { q.handle_right_type }, HandleType::Aligned | HandleType::Auto | HandleType::AutoClamped);
                            for ty in [&mut t.handle_left_type, &mut t.handle_right_type] {
                                if matches!(ty, HandleType::Auto | HandleType::AutoClamped) {
                                    *ty = HandleType::Aligned;
                                }
                            }
                            if left {
                                (t.handle_left, t.handle_right) = (n, if aligned { opposite } else { o });
                            } else {
                                (t.handle_right, t.handle_left) = (n, if aligned { opposite } else { o });
                            }
                        }
                        _ => {}
                    }
                }
                auto_handles(&mut c);
                app.edit(&label, |d| _ = d.curves.insert(data.clone(), Arc::new(c)));
            }
            Items::Pose { object, base, bones, reach } => {
                if *reach && self.kind == Kind::Move {
                    return self.reach(app, mv);
                }
                let mut poses: Vec<(String, PoseBone)> = vec![];
                for b in bones {
                    let world = Mat4::from(self.to_world) * b.mat;
                    let head = world.transform_point3(Vec3::ZERO);
                    let mv = if self.individual || bones.len() == 1 && self.settings.transform_pivot_point != Pivot::Cursor { edit::Move { pivot: head, ..*mv } } else { *mv };
                    let to = matrix_of(&mv);
                    let arm = Mat4::from(inv) * to * world;
                    let basis = b.basis * b.mat.inverse() * arm;
                    let mut p = base.pose.bones.get(&b.name).cloned().unwrap_or_default();
                    let (l, r, s) = decompose(&basis);
                    match self.kind {
                        Kind::Move => p.location = l,
                        Kind::Scale => {
                            p.scale = p.scale * mv.scale;
                            if !b.connected {
                                p.location = l;
                            }
                        }
                        _ => {
                            p.set_rotation(r);
                            let _ = s;
                            if !b.connected && (l - p.location).length() > 1e-6 {
                                p.location = l;
                            }
                        }
                    }
                    poses.push((b.name.clone(), p));
                }
                let kind = self.kind;
                app.edit(&label, |d| set_pose(d, object, poses, kind));
            }
            Items::Rest { data, base, ends } => {
                let mut a = (**base).clone();
                for (b, h, t) in ends {
                    let old = &base.bones[b];
                    let (nh, nt) = (if *h { move_point(old.head, 1.0, None, mv) } else { old.head }, if *t { move_point(old.tail, 1.0, None, mv) } else { old.tail });
                    let nb = &mut a.bones[b];
                    (nb.head, nb.tail) = (nh, nt);
                }
                // glued ends move together
                let moved: Vec<(String, bool, bool)> = ends.clone();
                for (b, h, t) in moved {
                    if h && base.bones[&b].use_connect {
                        if let Some(p) = base.bones[&b].parent.clone() {
                            let head = a.bones[&b].head;
                            if let Some(p) = a.bones.get_mut(&p) {
                                p.tail = head;
                            }
                        }
                    }
                    if t {
                        let tail = a.bones[&b].tail;
                        for (_, c) in a.bones.iter_mut().filter(|(_, c)| c.use_connect && c.parent.as_deref() == Some(&b)) {
                            c.head = tail;
                        }
                    }
                }
                app.edit(&label, |d| _ = d.armatures.insert(data.clone(), Arc::new(a)));
            }
        }
    }
    /// An object after the movement.
    fn moved(&self, o: &ObjectItem, w: f32, mv: &edit::Move) -> Object {
        let mut x = o.start.clone();
        let origin: Vec3 = o.world.translation.into();
        let own = Mat3::from_quat(o.world.to_scale_rotation_translation().1);
        let local = self.own_axes && !self.use_other || self.use_other && self.settings.transform_orientation == Orientation::Global;
        let mv = &edit::Move { pivot: if self.individual { origin } else { mv.pivot }, axes: if local { Quat::from_mat3(&own).normalize() } else { mv.axes }, ..*mv };
        let mut shift = mv.translation * w;
        let (_, pr, _) = o.parent.to_scale_rotation_translation();
        let turn = Quat::IDENTITY.slerp(mv.rotation, w);
        let pure = mv.rotation == Quat::IDENTITY && mv.scale == Vec3::ONE;
        if local && self.lock != Lock::Free && self.kind == Kind::Move && self.snapped.is_none() {
            // along its own axis
            let l = self.frame_axes().transpose() * mv.translation;
            shift = own * l * w;
        }
        if !pure {
            if turn != Quat::IDENTITY {
                let turn = if local && matches!(self.lock, Lock::Axis(_)) && self.kind == Kind::Rotate {
                    let (_, ang) = mv.rotation.to_axis_angle();
                    let Lock::Axis(i) = self.lock else { unreachable!() };
                    let sign = mv.rotation.to_axis_angle().0.dot(self.frame_axes().col(i)).signum();
                    Quat::from_axis_angle(own.col(i), ang * sign * w)
                } else {
                    turn
                };
                x.set_rotation((pr.inverse() * turn * pr * o.start.rotation()).normalize());
            }
            if mv.scale != Vec3::ONE {
                // how much each axis of the object is stretched
                let s = Vec3::ONE.lerp(mv.scale, w);
                let stretch = |v: Vec3| mv.axes * ((mv.axes.inverse() * v) * s);
                for i in 0..3 {
                    let a = own.col(i);
                    x.scale[i] = o.start.scale[i] * stretch(a).dot(a);
                }
            }
            if !self.align_only() {
                shift = mv.apply(origin, w) - origin;
            }
        }
        x.location = o.start.location + Vec3::from(o.parent.matrix3.inverse() * glam::Vec3A::from(shift));
        x
    }
    /// Rotation that comes from standing on a surface turns objects on the spot.
    fn align_only(&self) -> bool {
        self.kind == Kind::Move
    }
    /// Pull on the end of a chain of bones: inverse kinematics.
    fn reach(&self, app: &mut App, mv: &edit::Move) {
        let Items::Pose { object, base, bones, .. } = &self.items else { return };
        let label = self.label.clone();
        let doc_before = app.before_edit().clone();
        let mut ops = vec![];
        for b in bones {
            let world = Mat4::from(self.to_world) * b.mat;
            let Some(arm) = doc_before.objects.get(object).and_then(|o| o.data.name()).and_then(|a| doc_before.armatures.get(a)) else { continue };
            let len = arm.bones.get(&b.name).map_or(0.0, |b| b.length());
            // as far up as the bones hang together
            let mut chain = 1;
            let mut at = arm.bones.get(&b.name);
            while let Some(p) = at.filter(|x| x.use_connect && chain < 4).and_then(|x| arm.bones.get(x.parent.as_ref()?)) {
                (chain, at) = (chain + 1, Some(p));
            }
            let (head, tail) = (world.transform_point3(Vec3::ZERO), world.transform_point3(vec3(0.0, len, 0.0)));
            ops.push((b.name.clone(), head + mv.translation, tail + mv.translation, chain));
        }
        let _ = base;
        app.edit(&label, |_| ());
        app.session.doc = app.before_edit().clone();
        for (bone, head, tail, chain) in ops {
            let limb = self.limbs.borrow().get(&bone).copied();
            let before = app.session.doc.clone();
            let mut pull = |t: Vec3, limb: bool| {
                let mut p = json!({ "armature": object, "bone": bone, "target": [t.x, t.y, t.z] });
                if !limb {
                    p["chain"] = json!(chain);
                }
                app.session.sub("pose.reach", p)
            };
            let ok = pull(if limb == Some(true) { head } else { tail }, limb == Some(true));
            if ok.is_err() {
                reach_simple(&mut app.session.doc, object, &bone, tail, &self.to_world);
            } else if limb.is_none() {
                // hands and feet of a figure are carried by the limb above: see which end went to the target
                let now = app.session.eval();
                let place = now.objects.get(object).and_then(|o| Some(o.matrix_world * *o.bones.get(app.session.doc.armatures.get(before.objects[object].data.name()?)?.bones.get_index_of(&bone)?)?));
                let is = place.is_some_and(|m| Vec3::from(m.translation).distance(tail) < m.transform_point3(Vec3::Y * (tail - head).length() / m.matrix3.y_axis.length().max(1e-9)).distance(tail));
                self.limbs.borrow_mut().insert(bone.clone(), is);
                if is {
                    app.session.doc = before;
                    _ = app.session.sub("pose.reach", json!({ "armature": object, "bone": bone, "target": [head.x, head.y, head.z] }));
                }
            }
        }
    }
}
/// Bend the two bones above and the bone itself until the tail is at `target` (world).
fn reach_simple(doc: &mut Doc, object: &str, bone: &str, target: Vec3, world: &Affine3A) {
    let Some(ObjectData::Armature(a)) = doc.objects.get(object).map(|o| o.data.clone()) else { return };
    let Some(a) = doc.armatures.get(&a).cloned() else { return };
    let mut chain = vec![bone.to_string()];
    while chain.len() < 3 {
        let last = &a.bones[chain.last().unwrap()];
        match last.parent.as_ref().filter(|_| last.use_connect) {
            Some(p) => chain.push(p.clone()),
            None => break,
        }
    }
    let goal = world.inverse().transform_point3(target);
    let mut pose = doc.objects[object].pose.clone();
    fn posed(a: &Armature, p: &Pose, b: &str) -> Mat4 {
        let x = &a.bones[b];
        let own = p.bones.get(b).map_or(Mat4::IDENTITY, |p| p.matrix_basis());
        match &x.parent {
            Some(q) => posed(a, p, q) * a.bones[q].rest_matrix().inverse() * x.rest_matrix() * own,
            None => x.rest_matrix() * own,
        }
    }
    let len = a.bones[bone].length();
    for _ in 0..24 {
        for b in &chain {
            let m = posed(&a, &pose, b);
            let head = m.transform_point3(Vec3::ZERO);
            let tip = posed(&a, &pose, bone).transform_point3(vec3(0.0, len, 0.0));
            if tip.distance(goal) < 1e-4 {
                break;
            }
            let (Some(u), Some(v)) = ((tip - head).try_normalize(), (goal - head).try_normalize()) else { continue };
            let turn = Quat::from_rotation_arc(u, v);
            let q = m.to_scale_rotation_translation().1;
            let p = pose.bones.entry(b.clone()).or_default();
            p.set_rotation((p.rotation() * q.inverse() * turn * q).normalize());
        }
    }
    let list = chain.iter().map(|b| (b.clone(), pose.bones.get(b).cloned().unwrap_or_default())).collect();
    set_pose(doc, object, list, Kind::Rotate);
}
fn set_pose(d: &mut Doc, object: &str, poses: Vec<(String, PoseBone)>, kind: Kind) {
    let Ok(o) = d.object_mut(object) else { return };
    let mut keys = vec![];
    for (n, p) in poses {
        let rot = match p.rotation_mode {
            RotationMode::Quaternion => "rotation_quaternion",
            RotationMode::AxisAngle => "rotation_axis_angle",
            _ => "rotation_euler",
        };
        let base = format!("pose.bones[{}].", props::quote(&n));
        keys.push(base.clone() + "location");
        if matches!(kind, Kind::Rotate | Kind::Trackball) {
            keys.push(base.clone() + rot);
        }
        if kind == Kind::Scale {
            keys.push(base + "scale");
        }
        o.pose.bones.insert(n, p);
    }
    for k in keys {
        auto_key(d, object, &k);
    }
}
fn matrix_of(m: &edit::Move) -> Mat4 {
    let a = Mat4::from_quat(m.axes);
    Mat4::from_translation(m.pivot + m.translation) * Mat4::from_quat(m.rotation) * a * Mat4::from_scale(m.scale) * a.inverse() * Mat4::from_translation(-m.pivot)
}
/// Handles of type Auto follow their neighbours.
pub fn auto_handles(c: &mut Curve) {
    for s in c.splines.iter_mut().filter(|s| s.kind == SplineKind::Bezier) {
        let n = s.points.len();
        let co: Vec<Vec3> = s.points.iter().map(|p| p.co).collect();
        for i in 0..n {
            let prev = if i > 0 { co[i - 1] } else if s.use_cyclic { co[n - 1] } else { co[i] * 2.0 - co[(i + 1).min(n - 1)] };
            let next = if i + 1 < n { co[i + 1] } else if s.use_cyclic { co[0] } else { co[i] * 2.0 - co[i.saturating_sub(1)] };
            let p = &mut s.points[i];
            let (a, b) = (co[i] - prev, next - co[i]);
            let (la, lb) = (a.length().max(1e-9), b.length().max(1e-9));
            let t = (a / la + b / lb).normalize_or_zero();
            for (ty, h, dir, l) in [(p.handle_left_type, &mut p.handle_left, -1.0, la), (p.handle_right_type, &mut p.handle_right, 1.0, lb)] {
                match ty {
                    HandleType::Auto | HandleType::AutoClamped => *h = co[i] + t * dir * l * 0.39,
                    HandleType::Vector => *h = co[i] + if dir < 0.0 { -a } else { b } / 3.0,
                    _ => {}
                }
            }
        }
    }
}
/// Size of the grid cells that are visible at a place.
pub fn grid_step(eye: &Eye, at: Vec3) -> f32 {
    let one = eye.point_size(at) * 14.0;
    10f32.powf(one.max(1e-6).log10().ceil()).clamp(1e-4, 1e4)
}

impl Modal for Transform {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = cx.i.clone();
        // slower with Shift; jumps back to the mouse never happen
        self.now += (cx.m - self.seen) * if i.mods.shift { 0.1 } else { 1.0 };
        self.seen = cx.m;
        if self.choosing {
            // the point that will land on the target
            let what = if matches!(self.settings.snap_element, SnapElement::Edge) { SnapElement::Edge } else { SnapElement::Vertex };
            let t = v.snap_target(cx.m, what, &HashSet::new(), None);
            self.text = "Click the point to snap from".into();
            if i.press {
                if let Some(t) = &t {
                    self.base_point = Some(t.p);
                    self.settings.use_snap = true;
                    if matches!(self.settings.snap_element, SnapElement::Increment | SnapElement::Grid) {
                        self.settings.snap_element = SnapElement::Vertex;
                    }
                    self.pivot = t.p;
                }
                self.choosing = false;
                (self.start, self.now) = (cx.m, cx.m);
            } else if i.key(Key::Escape) || i.key(Key::B) || i.right {
                self.choosing = false;
            }
            self.snapped = t;
            return Flow::Go;
        }
        let shifted = |k: Key| i.keys.iter().find(|x| x.0 == k).map(|x| x.1.shift);
        for (n, k) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
            if let Some(s) = shifted(k) {
                self.press_axis(n, s);
            }
        }
        for (k, kind) in [(Key::G, Kind::Move), (Key::R, Kind::Rotate), (Key::S, Kind::Scale)] {
            if i.key(k) && !i.mods.ctrl {
                let twice = self.kind == kind;
                if twice && kind == Kind::Move && matches!(self.items, Items::Mesh { .. }) && self.made_by.is_none() {
                    // G twice slides along the edges
                    cx.app.cancel_edit();
                    v.command("mesh.slide", cx.app);
                    return Flow::Cancel;
                }
                self.kind = if twice && kind == Kind::Rotate { Kind::Trackball } else { kind };
                (self.start, self.now, self.angle, self.last_angle) = (cx.m, cx.m, 0.0, f32::NAN);
                self.typed = Typed::default();
            }
        }
        if i.key(Key::O) {
            self.settings.use_proportional_edit ^= true;
            let on = self.settings.use_proportional_edit;
            cx.app.session.doc.scene_mut().tool.use_proportional_edit = on;
            self.weights();
        }
        if i.key(Key::B) && self.kind == Kind::Move {
            self.choosing = true;
        }
        if i.key(Key::A) && self.kind == Kind::Move && self.snapped.is_some() {
            self.align ^= true;
            v.align_to_normal = self.align;
        }
        let mut resize = i.wheel;
        if i.key(Key::PageUp) {
            resize += 1.0;
        }
        if i.key(Key::PageDown) {
            resize -= 1.0;
        }
        if resize != 0.0 && self.settings.use_proportional_edit {
            self.settings.proportional_size = (self.settings.proportional_size * 1.1f32.powf(resize)).clamp(1e-4, 1e5);
            let r = self.settings.proportional_size;
            cx.app.session.doc.scene_mut().tool.proportional_size = r;
            self.weights();
        }
        if let Items::Mesh { weights, .. } = &self.items {
            if self.settings.use_proportional_edit && weights.is_empty() {
                self.weights();
            }
        }
        self.typed.input(&i, 3);
        if i.key(Key::Escape) || i.right {
            cx.app.cancel_edit();
            if let Some(m) = self.made_by.take() {
                // the new parts stay where they were made
                cx.app.session.push_undo(m.label, m.before);
            }
            return Flow::Cancel;
        }
        let mut mv = self.solve(v, cx);
        if self.view_plane && self.lock == Lock::Free && self.kind == Kind::Move && self.snapped.is_none() {
            mv.translation -= cx.eye.forward() * mv.translation.dot(cx.eye.forward());
        }
        self.apply(cx.app, &mv);
        self.applied = mv;
        let done = if self.drag { !i.down } else { i.press || i.key(Key::Enter) || i.key(Key::Space) };
        if done || self.drag && i.key(Key::Enter) {
            self.finish(cx.app);
            return Flow::Done;
        }
        Flow::Go
    }
    fn overlay(&self, _v: &Viewport, _app: &App, eye: &Eye, o: &mut Overlay) {
        let a = self.frame_axes();
        let at = self.pivot + if self.kind == Kind::Move && self.lock == Lock::Free { self.applied.translation } else { Vec3::ZERO };
        let long = eye.point_size(self.pivot) * 4000.0;
        let colors = [theme::AXIS_X, theme::AXIS_Y, theme::AXIS_Z];
        for i in 0..3 {
            let on = match self.lock {
                Lock::Free => false,
                Lock::Axis(k) => k == i,
                Lock::Plane(k) => k != i,
            };
            if on {
                let mut pen = o.pen(true, colors[i].gamma_multiply(0.9), None);
                pen.width = 1.2;
                pen.line(self.pivot - a.col(i) * long, self.pivot + a.col(i) * long);
            }
        }
        if self.settings.use_proportional_edit {
            let mut pen = o.pen(true, Color32::from_white_alpha(200), None);
            sphere_ring(&mut pen, eye, at, self.settings.proportional_size);
        }
        if let Some(t) = &self.snapped {
            let mut pen = o.pen(true, theme::ACTIVE, None);
            pen.width = 2.0;
            let r = eye.point_size(t.p) * 7.0;
            match t.what {
                SnapElement::Vertex => pen.strip([eye.right() + eye.up(), eye.up() - eye.right(), -eye.right() - eye.up(), eye.right() - eye.up()].map(|q| t.p + q * r * 0.8), true),
                _ => pen.circle(t.p, eye.right() * r, eye.up() * r, 20),
            }
            if let Some(n) = t.n {
                pen.line(t.p, t.p + n * r * 3.0);
            }
        }
    }
    fn paint(&self, _v: &Viewport, eye: &Eye, p: &egui::Painter) {
        if matches!(self.kind, Kind::Rotate | Kind::Scale) && !self.drag {
            if let Some(c) = eye.project(self.pivot) {
                p.extend(egui::Shape::dashed_line(&[c, self.seen], egui::Stroke::new(1.0, Color32::from_white_alpha(150)), 4.0, 4.0));
            }
        }
    }
    fn text(&self) -> String {
        self.text.clone()
    }
    fn hints(&self) -> Vec<Hint> {
        if self.choosing {
            return vec![("Left mouse", "Choose Point".into()), ("Esc", "Back".into())];
        }
        let mut h: Vec<Hint> = vec![("Left mouse", "Confirm".into()), ("Right mouse", "Cancel".into()), ("X Y Z", "Axis".into()), ("Shift+X Y Z", "Plane".into()), ("Ctrl", "Snap".into()), ("Shift", "Precise".into())];
        if self.kind == Kind::Move {
            h.push(("B", "Snap Base".into()));
        }
        h.push(if self.settings.use_proportional_edit { ("Wheel", "Influence".into()) } else { ("O", "Proportional".into()) });
        h
    }
    fn uses_wheel(&self) -> bool {
        self.settings.use_proportional_edit
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(match self.kind {
            Kind::Move => egui::CursorIcon::Move,
            Kind::Scale => egui::CursorIcon::ResizeNwSe,
            _ => egui::CursorIcon::Grabbing,
        })
    }
}
impl Transform {
    fn finish(&mut self, app: &mut App) {
        let Some(made) = self.made_by.take() else { return app.finish_edit() };
        let d = self.applied.translation;
        let after = app.session.doc.clone();
        // forget the drag: the step begins before the new parts
        app.cancel_edit();
        let mut params = made.params;
        params[if made.op == "mesh.duplicate" { "move" } else { "offset" }] = json!([d.x, d.y, d.z]);
        if self.kind == Kind::Move && !self.settings.use_proportional_edit {
            super::tools::settle(app, made.label, made.op, params, made.before, after);
        } else {
            app.session.doc = after;
            app.session.push_undo(made.label, made.before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_numbers() {
        let mut t = Typed::default();
        let mut put = |s: &str| {
            t.input(&Input { text: s.into(), ..Default::default() }, 3);
            t.value(0)
        };
        assert_eq!(put("2"), Some(2.0));
        assert_eq!(put("-"), Some(-2.0));
        assert_eq!(put("-"), Some(2.0));
        assert_eq!(put("*1.5"), Some(3.0));
    }
    #[test]
    fn point_on_a_line_nearest_to_a_ray() {
        let t = nearest_on_line(Vec3::ZERO, Vec3::X, vec3(3.0, 5.0, 1.0), Vec3::NEG_Y);
        assert!((t - 3.0).abs() < 1e-5);
        assert_eq!(nearest_on_line(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X), 0.0);
    }
}
