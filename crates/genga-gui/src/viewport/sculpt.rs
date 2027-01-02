//! Sculpting, vertex colours and weights: brush strokes on the surface. The mesh under work lies on a
//! [`Table`]; a stroke changes that and the document gets it when the button is let go, as one step.

use super::{frame::edited, *};
use crate::theme;
use app::MessageKind::Info;
use egui::{Color32, Stroke as Pen};
use genga_geo::{edit, sculpt::{self, Kind, Lay, Pattern, Pressed, Sculptor}};
use rayon::prelude::*;

/// What the brushes are set to.
pub struct Brush {
    /// circle select, in points
    pub circle: f32,
    pub kind: Kind,
    /// in points on the screen
    pub radius: f32,
    strengths: [f32; 15],
    pub falloff: Falloff,
    pub symmetry: [bool; 3],
    pub autosmooth: f32,
    pub front_only: bool,
    /// vertex paint, linear
    pub color: [f32; 3],
    pub paint_radius: f32,
    pub paint_strength: f32,
    pub weight: f32,
    /// vertex group that weight paint changes
    pub group: Option<String>,
    /// what is pressed in: its name, the heights, how it lies and its usual size compared with the radius
    pub pattern: Option<(String, Arc<Pattern>, Lay, f32)>,
    /// times the usual size
    pub pattern_size: f32,
    /// turns the pattern, degrees
    pub roll: f32,
    /// stay inside the face group where the stroke begins
    pub within: bool,
    /// shape key that strokes go into; `None` = the mesh itself
    pub layer: Option<String>,
    /// face groups are shown in colours
    pub show_groups: bool,
}
impl Default for Brush {
    fn default() -> Self {
        Brush {
            circle: 25.0,
            kind: Kind::Draw,
            radius: 50.0,
            strengths: std::array::from_fn(|i| Kind::NAMES[i].1.strength()),
            falloff: Falloff::Smooth,
            symmetry: [true, false, false],
            autosmooth: 0.0,
            front_only: true,
            color: [0.8, 0.1, 0.05],
            paint_radius: 50.0,
            paint_strength: 1.0,
            weight: 1.0,
            group: None,
            pattern: None,
            pattern_size: 1.0,
            roll: 0.0,
            within: false,
            layer: None,
            show_groups: false,
        }
    }
}
fn index(k: Kind) -> usize {
    Kind::NAMES.iter().position(|n| n.1 == k).unwrap_or(0)
}
impl Brush {
    pub fn strength(&self) -> f32 {
        self.strengths[index(self.kind)]
    }
    pub fn set_strength(&mut self, x: f32) {
        self.strengths[index(self.kind)] = x.clamp(0.0, 2.0);
    }
}
/// The mesh with its layers mixed in: what the eye sees and the brush works on.
fn mixed(m: &Mesh, values: &[f32]) -> Vec<Vec3> {
    let mut p = m.positions.to_vec();
    for (k, v) in m.shape_keys.iter().zip(values).skip(1).filter(|(k, v)| **v != 0.0 && k.positions.len() == m.vert_count()) {
        p.par_iter_mut().with_min_len(8192).zip(&k.positions[..]).zip(&m.positions[..]).for_each(|((p, k), b)| *p += (*k - *b) * *v);
    }
    p
}
fn mask_of(m: &Mesh) -> Option<&Attribute> {
    m.attributes.iter().find(|a| a.name == sculpt::MASK)
}
pub fn is_paint(m: Mode) -> bool {
    matches!(m, Mode::VertexPaint | Mode::WeightPaint)
}
/// "clay_strips" -> "Clay Strips"
pub fn title(k: Kind) -> String {
    Kind::NAMES[index(k)].0.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

/// The mesh being sculpted or painted.
pub struct Table {
    name: String,
    mode: Mode,
    group: Option<String>,
    /// the mesh of the document that lies here
    src: Arc<Mesh>,
    sculptor: Sculptor,
    /// what the view shows
    render: Arc<RenderMesh>,
    /// colours or weights (in x) per vertex or corner while a stroke runs
    paint: Vec<[f32; 4]>,
    corners: bool,
    /// how much of each shape key is mixed in
    values: Vec<f32>,
    /// with layers: the mixed shape before the stroke
    start: Vec<Vec3>,
    /// a colour per vertex that shows its face group
    groups: Vec<[f32; 3]>,
}
impl Table {
    fn new(name: &str, m: &Arc<Mesh>, mode: Mode, group: Option<String>, values: Vec<f32>, old: Option<Table>) -> Table {
        let keys = |a: &Mesh, b: &Mesh| a.shape_keys.len() == b.shape_keys.len() && a.shape_keys.iter().zip(&b.shape_keys).all(|(a, b)| a.positions.ptr_eq(&b.positions));
        let same = old.filter(|o| o.name == name && o.src.positions.ptr_eq(&m.positions) && o.src.corner_verts.ptr_eq(&m.corner_verts) && keys(&o.src, m) && o.values == values && mask_of(&o.src) == mask_of(m) && !(mode == Mode::Sculpt && o.mode != mode));
        let start = if m.shape_keys.is_empty() { vec![] } else { mixed(m, &values) };
        let seen = if start.is_empty() { (**m).clone() } else { Mesh { positions: start.clone().into(), shape_keys: vec![], ..(**m).clone() } };
        let (sculptor, base) = match same {
            Some(mut o) => {
                o.sculptor.regroup(m);
                (o.sculptor, Some(o.render))
            }
            None => (Sculptor::new(&seen, None), None),
        };
        let mut t = Table { name: name.into(), mode, group, src: m.clone(), sculptor, render: base.clone().unwrap_or_default(), paint: vec![], corners: false, values, start, groups: vec![] };
        if base.is_none() || t.src.face_smooth.len() != m.face_smooth.len() || mode == Mode::VertexPaint {
            t.render = Arc::new(RenderMesh::from_mesh(&seen));
        }
        t.load();
        t.colors();
        t
    }
    /// Colours or weights from the mesh.
    fn load(&mut self) {
        let m = &self.src;
        (self.paint, self.corners) = match self.mode {
            Mode::VertexPaint => match m.colors.get(m.active_color).filter(|c| !c.data.is_empty()) {
                Some(c) => (c.data.to_vec(), c.domain == Domain::Corner),
                None => (vec![[1.0; 4]; m.vert_count()], false),
            },
            Mode::WeightPaint => {
                let g = self.group.as_ref().and_then(|g| m.vertex_groups.iter().position(|x| x == g));
                (g.map_or(vec![[0.0; 4]; m.vert_count()], |g| edit::group_weights(m, g as u32).into_iter().map(|w| [w, 0.0, 0.0, 0.0]).collect()), false)
            }
            _ => (vec![], false),
        };
    }
    /// Colours for the view: the painted ones, a map of the weights, or the mask as a shade.
    fn colors(&mut self) {
        let src = &self.render.vert_source;
        let colors: Vec<[f32; 4]> = match self.mode {
            Mode::VertexPaint if self.corners => {
                let mut m = (*self.src).clone();
                if let Some(c) = m.colors.get_mut(m.active_color) {
                    c.data = self.paint.clone().into();
                }
                self.render = Arc::new(RenderMesh::from_mesh(&m));
                return;
            }
            Mode::VertexPaint => src.par_iter().map(|s| self.paint[*s as usize]).collect(),
            Mode::WeightPaint => src.par_iter().map(|s| heat(self.paint[*s as usize][0])).collect(),
            _ => {
                let mask = self.sculptor.mask();
                if !self.groups.is_empty() {
                    src.par_iter().map(|s| { let k = 1.0 - 0.75 * mask[*s as usize]; let c = self.groups[*s as usize]; [c[0] * k, c[1] * k, c[2] * k, 1.0] }).collect()
                } else if mask.par_iter().all(|x| *x == 0.0) {
                    if self.render.colors.is_empty() {
                        return;
                    }
                    vec![]
                } else {
                    src.par_iter().map(|s| { let g = 0.6 * (1.0 - 0.75 * mask[*s as usize]); [g, g, g, 1.0] }).collect()
                }
            }
        };
        let r = Arc::make_mut(&mut self.render);
        // colours are part of what `topology` promises to be equal
        r.topology = RenderMesh::new_topology_id();
        r.colors = colors.into();
    }
    /// Colours of the face groups, or none.
    fn show_groups(&mut self, on: bool) {
        let g = if on { sculpt::face_groups(&self.src) } else { vec![] };
        let mut c = vec![([0f32; 3], 0f32); if g.is_empty() { 0 } else { self.src.vert_count() }];
        for (f, g) in g.iter().enumerate() {
            let col = group_color(*g);
            for v in self.src.face_verts(f) {
                let x = &mut c[*v as usize];
                (0..3).for_each(|i| x.0[i] += col[i]);
                x.1 += 1.0;
            }
        }
        self.groups = c.into_iter().map(|(c, n)| if n > 0.0 { c.map(|x| x / n) } else { [0.6; 3] }).collect();
    }
    /// Show the shape as it is now.
    fn shape(&mut self) {
        let p = self.sculptor.positions();
        let old = &self.render;
        let smooth = old.positions.len() == p.len() && self.src.face_smooth.iter().all(|s| *s != 0) && !self.src.face_smooth.is_empty();
        let new = if smooth {
            let n = self.sculptor.normals();
            let positions: Vec<Vec3> = old.vert_source.par_iter().with_min_len(8192).map(|s| p[*s as usize]).collect();
            let normals: Vec<Vec3> = old.vert_source.par_iter().with_min_len(8192).map(|s| n[*s as usize]).collect();
            RenderMesh { bounds: Aabb::from_points(&positions), positions: positions.into(), normals: normals.into(), ..(**old).clone() }
        } else {
            old.with_positions(p)
        };
        self.render = Arc::new(new);
    }
}
/// Light colours that neighbours in number do not share.
fn group_color(g: i32) -> [f32; 3] {
    let hue = (g as f32 * 0.618_034).rem_euclid(1.0) * 6.0;
    [5.0, 3.0, 1.0].map(|n: f32| { let k = (n + hue).rem_euclid(6.0); 0.62 - 0.34 * k.min(4.0 - k).clamp(0.0, 1.0) })
}
/// Blue, green, yellow, red.
fn heat(w: f32) -> [f32; 4] {
    let w = w.clamp(0.0, 1.0);
    let steps = [[0.0, 0.0, 0.8], [0.0, 0.7, 0.7], [0.0, 0.8, 0.0], [0.9, 0.8, 0.0], [0.9, 0.02, 0.0]];
    let x = w * 4.0;
    let i = (x as usize).min(3);
    let t = x - i as f32;
    let c: [f32; 3] = std::array::from_fn(|k| steps[i][k] * (1.0 - t) + steps[i + 1][k] * t);
    [c[0], c[1], c[2], 1.0]
}

impl Viewport {
    /// In the brush modes the active mesh lies on the table and is shown from there.
    pub(super) fn lay_out(&mut self, app: &App) {
        let doc = &app.session.doc;
        let mode = doc.selection.mode;
        let mesh = if mode == Mode::Sculpt || is_paint(mode) { active_mesh(doc) } else { None };
        let Some((name, m)) = mesh else {
            self.table = None;
            return;
        };
        let group = (mode == Mode::WeightPaint).then(|| self.weight_group(doc, m)).flatten();
        // layers are shown as far as they are turned up, as everywhere else
        let on = doc.objects.get(name).map(|o| &o.shape_keys);
        let values: Vec<f32> = if mode == Mode::Sculpt { m.shape_keys.iter().map(|k| on.and_then(|o| o.get(&k.name)).copied().unwrap_or(0.0)).collect() } else { vec![] };
        let fits = self.table.as_ref().is_some_and(|t| Arc::ptr_eq(&t.src, m) && t.name == name && t.mode == mode && t.group == group && t.values == values);
        let groups = mode == Mode::Sculpt && self.brush.show_groups && sculpt::has_groups(m);
        if !fits {
            let old = self.table.take();
            self.table = Some(Table::new(name, m, mode, group, values, old));
        }
        let t = self.table.as_mut().unwrap();
        if !fits && groups || groups == t.groups.is_empty() {
            t.show_groups(groups);
            t.colors();
        }
        let t = self.table.as_ref().unwrap();
        self.instead.insert(t.name.clone(), Some(t.render.clone()));
    }
    /// The group being painted: the chosen one, the one of the selected bone, or the first.
    fn weight_group(&self, doc: &Doc, m: &Mesh) -> Option<String> {
        let has = |g: &String| m.vertex_groups.contains(g);
        self.brush.group.clone().filter(has).or(doc.selection.active_bone.clone().filter(has)).or(m.vertex_groups.first().cloned())
    }
    /// Colours of the table's mesh replace the material.
    pub(super) fn shows_colors(&self) -> bool {
        self.table.as_ref().is_some_and(|t| !t.render.colors.is_empty())
    }
    fn brush_radius(&self) -> f32 {
        if self.table.as_ref().is_some_and(|t| is_paint(t.mode)) { self.brush.paint_radius } else { self.brush.radius }
    }
    /// The surface under the mouse: place and normal in the mesh, and the size of a point there.
    fn brush_hit(&self, m: Pos2) -> Option<(Vec3, Vec3, f32, Affine3A)> {
        let t = self.table.as_ref()?;
        let to = self.world_of(&t.name)?;
        let inv = to.inverse();
        let eye = self.eye();
        let (o, d) = eye.ray(m);
        let h = t.sculptor.pick(inv.transform_point3(o), inv.transform_vector3(d).normalize_or_zero())?;
        let k = to.matrix3.determinant().abs().cbrt().max(1e-9);
        Some((h.position, h.normal, eye.point_size(to.transform_point3(h.position)) / k, to))
    }

    /// The button went down over the mesh.
    pub(super) fn stroke(&mut self, app: &mut App, m: Pos2, i: &Input) {
        let Some((at, _, unit, to)) = self.brush_hit(m) else { return };
        let mode = app.session.doc.selection.mode;
        if mode == Mode::WeightPaint && self.table.as_ref().is_some_and(|t| t.group.is_none()) {
            // the first group comes by itself
            let Some(name) = self.table.as_ref().map(|t| t.name.clone()) else { return };
            app.edit("Add Vertex Group", |d| {
                if let Ok(m) = d.mesh_of_mut(&name) {
                    edit::vertex_group(m, "Group");
                }
            });
            app.finish_edit();
            self.lay_out(app);
        }
        let radius = self.brush_radius() * unit;
        if let (Mode::Sculpt, Some(l), Some(t)) = (mode, &self.brush.layer, &self.table) {
            match t.src.shape_keys.iter().position(|k| k.name == *l) {
                None => self.brush.layer = None,
                Some(k) if t.values[k].abs() < 0.05 => return app.say(Info, format!("The layer \"{l}\" is turned off. Turn it up to sculpt on it.")),
                _ => {}
            }
        }
        let b = &self.brush;
        let pressure = i.pressure();
        let t = self.table.as_mut().unwrap();
        if mode == Mode::Sculpt {
            let kind = if i.mods.shift { Kind::Smooth } else { b.kind };
            let strength = if i.mods.shift { b.strengths[index(Kind::Smooth)] } else { b.strength() };
            let pattern = b.pattern.as_ref().filter(|_| kind.presses());
            // a print has its own outline
            let falloff = if pattern.is_some_and(|p| p.2 != Lay::Surface) { Falloff::Constant } else { b.falloff };
            let brush = sculpt::Brush { kind, radius, strength, falloff, invert: i.mods.ctrl && !i.mods.shift, symmetry: b.symmetry, autosmooth: b.autosmooth, front_only: b.front_only, within: b.within, ..Default::default() };
            let print = pattern.is_some_and(|p| p.2 == Lay::Stamp).then_some(brush);
            t.sculptor.press(pattern.map(|(_, p, lay, k)| Pressed { pattern: p.clone(), lay: *lay, size: radius * k * b.pattern_size.max(0.01), roll: b.roll.to_radians() }));
            t.sculptor.begin(brush, at, pressure);
            let masks = kind == Kind::Mask;
            if masks { t.colors() } else { t.shape() }
            self.start(Dab { sculpt: Some(kind), print, radius, last: at, blur: false, invert: false, to, changed: true });
        } else {
            let mut d = Dab { sculpt: None, print: None, radius, last: at, blur: i.mods.shift, invert: i.mods.ctrl, to, changed: true };
            Dab::paint(&mut d, t, &self.brush, at, self.views[self.hot].eye.to_viewer(to.transform_point3(at)), pressure);
            t.colors();
            self.start(d);
        }
        self.show_table();
    }
    fn show_table(&mut self) {
        if let Some(t) = &self.table {
            self.instead.insert(t.name.clone(), Some(t.render.clone()));
        }
        self.touch();
    }
    /// The brush as a ring on the surface.
    pub(super) fn paint_brush(&self, p: &egui::Painter) {
        let Some(m) = self.mouse.filter(|_| self.table.is_some() && self.menu.is_none() && self.nav_drag.is_none()) else { return };
        if !self.views[self.hot].eye.area.contains(m) || self.blocked.iter().any(|b| b.contains(m)) || self.modal.as_ref().is_some_and(|m| m.cursor().is_some()) {
            return;
        }
        let r = self.brush_radius();
        let color = if is_paint(self.table.as_ref().unwrap().mode) { Color32::WHITE } else { Color32::from_rgb(0xff, 0x9a, 0x9a) };
        let Some((at, n, unit, to)) = self.brush_hit(m) else {
            p.circle_stroke(m, r, Pen::new(1.0, color.gamma_multiply(0.4)));
            return;
        };
        let eye = self.eye();
        let ring = |at: Vec3, n: Vec3, color: Color32| {
            let (x, y) = n.any_orthonormal_pair();
            let pts: Vec<Pos2> = (0..=48).filter_map(|i| { let a = i as f32 / 48.0 * std::f32::consts::TAU; eye.project(to.transform_point3(at + (x * a.cos() + y * a.sin()) * r * unit)) }).collect();
            p.add(egui::Shape::line(pts.clone(), Pen::new(2.5, Color32::from_black_alpha(90))));
            p.add(egui::Shape::line(pts, Pen::new(1.3, color)));
        };
        ring(at, n, color);
        if self.table.as_ref().unwrap().mode == Mode::Sculpt {
            for k in (0..3).filter(|k| self.brush.symmetry[*k]) {
                let mut s = Vec3::ONE;
                s[k] = -1.0;
                ring(at * s, n * s, color.gamma_multiply(0.35));
            }
        }
        if let (Some(a), Some(b)) = (eye.project(to.transform_point3(at)), eye.project(to.transform_point3(at + n * r * unit * 0.4 * self.brush.strength().min(1.0)))) {
            p.line_segment([a, b], Pen::new(1.3, color));
        }
    }
    pub(super) fn brush_command(&mut self, id: &str, app: &mut App) -> bool {
        let kind = |s: &str| Kind::parse(s).ok();
        let paint = is_paint(app.session.doc.selection.mode);
        match id {
            "object_mode" => self.set_mode(app, Mode::Object),
            "size" | "strength" => {
                let Some(m) = self.mouse else { return true };
                let size = id == "size";
                let old = match (paint, size) {
                    (true, true) => self.brush.paint_radius,
                    (true, false) => self.brush.paint_strength,
                    (false, true) => self.brush.radius,
                    _ => self.brush.strength(),
                };
                let r = if size { old } else { old * 100.0 };
                self.start(Resize { center: m - v2(r, 0.0), size, paint, old, now: old });
            }
            "smaller" | "larger" => {
                let k = if id == "larger" { 1.15 } else { 1.0 / 1.15 };
                let r = if paint { &mut self.brush.paint_radius } else { &mut self.brush.radius };
                *r = (*r * k).clamp(1.0, 1000.0);
            }
            k => match kind(k) {
                Some(k) => self.brush.kind = k,
                None => return false,
            },
        }
        self.touch();
        true
    }
    /// Change the whole mask: clear, fill, invert, soften.
    pub(super) fn whole_mask(&mut self, app: &mut App, what: &str) {
        let Some(t) = &mut self.table else { return app.say(Info, "Masks belong to sculpt mode") };
        match what {
            "clear" => t.sculptor.edit_mask(|_, _| 0.0),
            "fill" => t.sculptor.edit_mask(|_, _| 1.0),
            "invert" => t.sculptor.edit_mask(|_, x| 1.0 - x),
            _ => t.sculptor.blur_mask(2),
        }
        t.colors();
        self.table_to_doc(app, "Mask");
    }
    /// The document gets what is on the table.
    fn table_to_doc(&mut self, app: &mut App, label: &str) {
        let Some(t) = &mut self.table else { return };
        let mut m = (*t.src).clone();
        match t.mode {
            Mode::Sculpt if t.start.is_empty() => t.sculptor.write(&mut m, None),
            // what changed goes into the layer, or into the mesh and with it into all layers
            Mode::Sculpt => {
                let k = self.brush.layer.as_ref().and_then(|l| m.shape_keys.iter().position(|k| k.name == *l)).filter(|k| *k > 0);
                let by = k.map_or(1.0, |k| t.values[k]);
                let now = t.sculptor.positions();
                let mut p = edit::shape(&m, k);
                p.par_iter_mut().with_min_len(8192).zip(now).zip(&t.start).for_each(|((p, n), s)| if n != s { *p += (*n - *s) / by });
                t.start = now.to_vec();
                edit::set_shape(&mut m, k, p);
                sculpt::write_mask(&mut m, t.sculptor.mask());
            }
            Mode::VertexPaint => {
                if m.colors.is_empty() {
                    m.colors.push(ColorAttribute { name: "Color".into(), domain: Domain::Point, data: Buf::new() });
                    m.active_color = 0;
                }
                let k = m.active_color.min(m.colors.len() - 1);
                m.colors[k].domain = if t.corners { Domain::Corner } else { Domain::Point };
                m.colors[k].data = t.paint.clone().into();
            }
            _ => {
                let Some(g) = t.group.as_ref().and_then(|g| m.vertex_groups.iter().position(|x| x == g)) else { return };
                let old = edit::group_weights(&m, g as u32);
                let changed: Vec<(u32, Option<f32>)> = t.paint.iter().zip(&old).zip(0u32..).filter(|((n, o), _)| n[0] != **o).map(|((n, _), i)| (i, Some(n[0]))).collect();
                edit::set_weights(&mut m, g as u32, changed, edit::WeightMode::Replace);
            }
        }
        let name = t.name.clone();
        app.edit(label, |d| {
            if let Ok(x) = d.mesh_of_mut(&name) {
                *x = m;
            }
        });
        app.finish_edit();
        // what was written is what lies here: nothing has to be read again
        if let Some((_, m)) = active_mesh(&app.session.doc) {
            t.src = m.clone();
        }
        self.touch();
    }
}
fn active_mesh(doc: &Doc) -> Option<(&str, &Arc<Mesh>)> {
    if let Some(e) = edited(doc) {
        return Some(e);
    }
    let n = doc.selection.active.as_deref()?;
    match &doc.objects.get(n)?.data {
        ObjectData::Mesh(m) => Some((n, doc.meshes.get(m)?)),
        _ => None,
    }
}
impl Input {
    /// How hard a pen presses; 1 for a mouse.
    fn pressure(&self) -> f32 {
        self.force.unwrap_or(1.0).clamp(0.02, 1.0)
    }
}

/// A stroke while the button is down.
struct Dab {
    sculpt: Option<Kind>,
    /// one print, which goes where the mouse goes until the button is let go
    print: Option<sculpt::Brush>,
    radius: f32,
    last: Vec3,
    blur: bool,
    invert: bool,
    to: Affine3A,
    changed: bool,
}
impl Dab {
    /// Colour or weight around a point.
    fn paint(&mut self, t: &mut Table, b: &Brush, at: Vec3, viewer: Vec3, pressure: f32) {
        let r = self.radius;
        let pos = t.sculptor.positions();
        let nrm = t.sculptor.normals();
        let look = self.to.inverse().transform_vector3(viewer);
        let k = b.paint_strength * pressure;
        let falloff = b.falloff;
        let front = b.front_only;
        let force = |v: u32| {
            let d = pos[v as usize].distance(at) / r;
            if d >= 1.0 || front && nrm[v as usize].dot(look) < 0.0 { 0.0 } else { falloff.at(d) * k }
        };
        let weight = t.mode == Mode::WeightPaint;
        let goal = if weight {
            [if self.invert { 0.0 } else { b.weight }, 0.0, 0.0, 0.0]
        } else if self.invert {
            [1.0; 4]
        } else {
            [b.color[0], b.color[1], b.color[2], 1.0]
        };
        // blurring takes the average of the neighbours
        let near: Option<Vec<([f32; 4], f32)>> = (self.blur && !t.corners).then(|| {
            let mut s = vec![([0.0; 4], 0.0); t.paint.len()];
            for [a, b] in t.src.edges.iter().map(|e| e.map(|v| v as usize)) {
                for (x, y) in [(a, b), (b, a)] {
                    (0..4).for_each(|i| s[x].0[i] += t.paint[y][i]);
                    s[x].1 += 1.0;
                }
            }
            s
        });
        let verts = &t.src.corner_verts;
        let corners = t.corners;
        t.paint.par_iter_mut().enumerate().with_min_len(8192).for_each(|(i, c)| {
            let f = force(if corners { verts[i] } else { i as u32 });
            if f > 0.0 {
                let g = match &near {
                    Some(n) if n[i].1 > 0.0 => n[i].0.map(|x| x / n[i].1),
                    _ => goal,
                };
                *c = std::array::from_fn(|k| c[k] + (g[k] - c[k]) * f.min(1.0));
            }
        });
    }
}
impl Modal for Dab {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        let i = &cx.i;
        if i.key(Key::Escape) {
            if let Some(t) = &mut v.table {
                t.sculptor.cancel();
                t.load();
                if self.sculpt.is_some() {
                    t.shape();
                }
                t.colors();
            }
            v.show_table();
            return Flow::Cancel;
        }
        // brushes that carry move in the plane of the screen, the others follow the surface
        let drags = self.sculpt.is_some_and(|k| k.drags());
        let at = if drags { Some(self.to.inverse().transform_point3(cx.eye.at_depth_of(cx.m, self.to.transform_point3(self.last)))) } else { v.brush_hit(cx.m).map(|h| h.0) };
        let brush = std::mem::take(&mut v.brush);
        if let (Some(at), Some(t)) = (at, &mut v.table) {
            if let Some(b) = self.print {
                if at != self.last {
                    t.sculptor.cancel();
                    t.sculptor.begin(b, at, i.pressure());
                    if self.sculpt == Some(Kind::Mask) { t.colors() } else { t.shape() }
                    self.last = at;
                }
            } else if self.sculpt.is_some() {
                // building up goes on while the hand rests
                let c = if at.distance(self.last) > self.radius * 1e-3 { t.sculptor.stroke_to(at, i.pressure()) } else { Default::default() };
                if !c.verts.is_empty() {
                    if self.sculpt == Some(Kind::Mask) { t.colors() } else { t.shape() }
                }
                self.last = at;
            } else {
                let (d, step) = (at - self.last, self.radius * 0.2);
                let n = (d.length() / step).floor() as usize;
                let viewer = cx.eye.to_viewer(self.to.transform_point3(at));
                for k in 0..n.min(200) {
                    self.paint(t, &brush, self.last + d.normalize_or_zero() * step * (k + 1) as f32, viewer, i.pressure());
                }
                if n > 0 {
                    self.last += d.normalize_or_zero() * step * n as f32;
                    t.colors();
                }
            }
        }
        v.brush = brush;
        v.show_table();
        if i.down {
            return Flow::Go;
        }
        if let Some(t) = &mut v.table {
            t.sculptor.end();
        }
        let label = match self.sculpt {
            Some(k) => format!("Sculpt: {}", title(k)),
            None if cx.app.session.doc.selection.mode == Mode::WeightPaint => "Weight Paint".into(),
            None => "Vertex Paint".into(),
        };
        if self.changed {
            v.table_to_doc(cx.app, &label);
        }
        Flow::Done
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Release", "Finish the stroke".into()), ("Esc", "Take it back".into())]
    }
}

/// F: the radius or strength follows the mouse.
struct Resize {
    center: Pos2,
    size: bool,
    paint: bool,
    old: f32,
    now: f32,
}
impl Resize {
    fn set(&self, v: &mut Viewport, x: f32) {
        match (self.paint, self.size) {
            (true, true) => v.brush.paint_radius = x,
            (true, false) => v.brush.paint_strength = x,
            (false, true) => v.brush.radius = x,
            _ => v.brush.set_strength(x),
        }
    }
}
impl Modal for Resize {
    fn step(&mut self, v: &mut Viewport, cx: &mut Cx) -> Flow {
        if cx.i.key(Key::Escape) || cx.i.right {
            self.set(v, self.old);
            return Flow::Cancel;
        }
        let d = (cx.m - self.center).length();
        self.now = if self.size { d.clamp(1.0, 1000.0) } else { (d / 100.0).clamp(0.0, 1.0) };
        self.set(v, self.now);
        if cx.i.press || cx.i.key(Key::Enter) { Flow::Done } else { Flow::Go }
    }
    fn paint(&self, _v: &Viewport, _eye: &Eye, p: &egui::Painter) {
        let r = if self.size { self.now } else { 100.0 };
        p.circle(self.center, r, Color32::from_white_alpha(18), Pen::new(1.5, Color32::WHITE));
        if !self.size {
            p.circle_filled(self.center, r * self.now, Color32::from_white_alpha(50));
        }
        let t = if self.size { format!("{:.0} px", self.now) } else { format!("{:.2}", self.now) };
        p.text(self.center, egui::Align2::CENTER_CENTER, t, theme::bold(15.0), Color32::WHITE);
    }
    fn text(&self) -> String {
        if self.size { format!("Brush Size {:.0} px", self.now) } else { format!("Brush Strength {:.2}", self.now) }
    }
    fn hints(&self) -> Vec<Hint> {
        vec![("Left mouse", "Confirm".into()), ("Right mouse", "Cancel".into())]
    }
    fn cursor(&self) -> Option<egui::CursorIcon> {
        Some(egui::CursorIcon::ResizeHorizontal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_colours() {
        assert_eq!(title(Kind::ClayStrips), "Clay Strips");
        assert_eq!(heat(0.0), [0.0, 0.0, 0.8, 1.0]);
        assert!(heat(1.0)[0] > 0.8 && heat(1.0)[1] < 0.1);
        let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
        assert!((1..30).all(|g| far(group_color(g), group_color(g + 1)) > 0.2));
    }
}
