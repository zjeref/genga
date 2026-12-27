//! Menus that open at the mouse: lists and pies.

use super::*;
use crate::{icons::Icon, theme};
use egui::{Align2, Color32, FontId, Stroke};
use std::rc::Rc;

/// What an entry does.
#[derive(Clone)]
pub enum Act {
    /// a command by id
    Cmd(&'static str),
    Op(&'static str, Value),
    Do(Rc<dyn Fn(&mut Viewport, &mut App)>),
    Sub(Vec<Item>),
    Line,
}
#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub icon: Option<Icon>,
    /// the one in use now
    pub on: bool,
    pub act: Act,
}
impl Item {
    pub fn cmd(label: &str, icon: impl Into<Option<Icon>>, id: &'static str) -> Item {
        Item { label: label.into(), icon: icon.into(), on: false, act: Act::Cmd(id) }
    }
    pub fn op(label: &str, icon: impl Into<Option<Icon>>, op: &'static str, p: Value) -> Item {
        Item { label: label.into(), icon: icon.into(), on: false, act: Act::Op(op, p) }
    }
    pub fn run(label: &str, icon: impl Into<Option<Icon>>, f: impl Fn(&mut Viewport, &mut App) + 'static) -> Item {
        Item { label: label.into(), icon: icon.into(), on: false, act: Act::Do(Rc::new(f)) }
    }
    pub fn sub(label: &str, icon: impl Into<Option<Icon>>, items: Vec<Item>) -> Item {
        Item { label: label.into(), icon: icon.into(), on: false, act: Act::Sub(items) }
    }
    pub fn line() -> Item {
        Item { label: String::new(), icon: None, on: false, act: Act::Line }
    }
    pub fn on(mut self, on: bool) -> Item {
        self.on = on;
        self
    }
}
pub struct Menu {
    title: String,
    items: Vec<Item>,
    pie: bool,
    at: Pos2,
    since: f64,
    /// a pie opened by a key that is still down
    key: Option<Key>,
    size: V2,
}
/// Directions of the entries of a pie, in Blender's order: left, right, below, above, corners.
const SPOTS: [(f32, f32); 8] = [(-1.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (-0.72, -0.72), (0.72, -0.72), (-0.72, 0.72), (0.72, 0.72)];

impl Viewport {
    pub(super) fn open_menu(&mut self, title: &str, items: Vec<Item>) {
        self.open(title, items, false);
    }
    pub(super) fn open_pie(&mut self, title: &str, items: Vec<Item>) {
        self.open(title, items, true);
    }
    fn open(&mut self, title: &str, items: Vec<Item>, pie: bool) {
        let at = self.mouse.unwrap_or(self.area.center());
        self.menu = Some(Menu { title: title.into(), items, pie, at, since: f64::NAN, key: None, size: V2::ZERO });
    }
    pub(super) fn act(&mut self, app: &mut App, a: &Act) {
        match a {
            Act::Cmd(id) => {
                self.command(id, app);
            }
            Act::Op(op, p) => {
                app.run(op, p.clone());
            }
            Act::Do(f) => f(self, app),
            Act::Sub(_) | Act::Line => {}
        }
        self.touch();
        app.egui.request_repaint();
    }
    pub(super) fn show_menu(&mut self, app: &mut App, ctx: &egui::Context, now: f64) {
        let Some(mut m) = self.menu.take() else { return };
        if m.since.is_nan() {
            m.since = now;
            m.key = ctx.input(|i| i.keys_down.iter().copied().find(|k| !matches!(k, Key::Escape | Key::Enter)));
        }
        let (chosen, close) = if m.pie { self.pie(&mut m, ctx, now) } else { self.list(&mut m, app, ctx, now) };
        // keys were for the menu
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_))));
        match chosen {
            Some(a) => self.act(app, &a),
            None if !close => self.menu = Some(m),
            None => ctx.request_repaint(),
        }
    }

    fn list(&mut self, m: &mut Menu, app: &App, ctx: &egui::Context, now: f64) -> (Option<Act>, bool) {
        let mut chosen = None;
        let area = ctx.content_rect();
        // open upwards or to the left when there is no room
        let at = egui::pos2(m.at.x.min(area.right() - m.size.x - 4.0).max(area.left() + 4.0), (m.at.y - 12.0).min(area.bottom() - m.size.y - 4.0).max(area.top() + 4.0));
        let r = egui::Area::new(egui::Id::unique("genga view menu")).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_min_width(150.0);
                title(ui, &m.title);
                line(ui);
                rows(ui, app, &m.items, &mut chosen);
            });
        });
        if m.size != r.response.rect.size() {
            m.size = r.response.rect.size();
            ctx.request_repaint();
        }
        if chosen.is_none() {
            chosen = letter(&m.items, ctx);
        }
        let outside = now > m.since && ctx.input(|i| i.pointer.any_pressed()) && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| ctx.layer_id_at(p).is_none_or(|l| l.order < egui::Order::Foreground));
        (chosen, outside || ctx.input(|i| i.key_pressed(Key::Escape)))
    }

    fn pie(&mut self, m: &mut Menu, ctx: &egui::Context, now: f64) -> (Option<Act>, bool) {
        const R: f32 = 96.0;
        let area = ctx.content_rect();
        let c = egui::pos2(m.at.x.clamp(area.left() + 170.0, (area.right() - 170.0).max(area.left() + 170.0)), m.at.y.clamp(area.top() + 130.0, (area.bottom() - 130.0).max(area.top() + 130.0)));
        let mouse = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(c);
        let d = mouse - m.at.min(area.max).max(area.min) + (m.at - c) * 0.0;
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("genga pie")));
        let grow = (((now - m.since) / 0.1).clamp(0.0, 1.0) as f32).sqrt();
        if grow < 1.0 {
            ctx.request_repaint();
        }
        let font = FontId::proportional(12.5);
        // boxes first: pointing at one counts as well as pointing in its direction
        let boxes: Vec<(usize, Rect)> = m
            .items
            .iter()
            .enumerate()
            .take(8)
            .filter(|(_, i)| !matches!(i.act, Act::Line))
            .map(|(i, x)| {
                let (dx, dy) = SPOTS[i];
                let w = p.layout_no_wrap(x.label.clone(), font.clone(), Color32::WHITE).size().x + if x.icon.is_some() { 42.0 } else { 22.0 };
                let at = c + v2(dx * R + dx.signum() * if dx != 0.0 { w * 0.5 } else { 0.0 }, dy * R * 0.92) * grow;
                (i, Rect::from_center_size(at, v2(w, 27.0)))
            })
            .collect();
        let hot = boxes.iter().find(|b| b.1.contains(mouse)).map(|b| b.0).or_else(|| {
            (d.length() > 14.0).then(|| {
                let a = d.normalized();
                boxes.iter().map(|b| (b.0, v2(SPOTS[b.0].0, SPOTS[b.0].1).normalized().dot(a))).filter(|b| b.1 > 0.6).max_by(|x, y| x.1.total_cmp(&y.1)).map(|b| b.0)
            })?
        });
        p.circle_stroke(c, 17.0, Stroke::new(5.0, Color32::from_black_alpha(150)));
        if d.length() > 6.0 {
            let a = d.angle();
            let arc: Vec<Pos2> = (-8..=8).map(|k| c + V2::angled(a + k as f32 * 0.07) * 17.0).collect();
            p.add(egui::Shape::line(arc, Stroke::new(5.0, theme::ACCENT)));
        }
        p.text(c - v2(0.0, 32.0), Align2::CENTER_CENTER, &m.title, FontId::proportional(12.0), Color32::from_gray(0xd0));
        for (i, r) in &boxes {
            let x = &m.items[*i];
            let bg = if hot == Some(*i) { theme::ACCENT } else if x.on { Color32::from_rgb(0x38, 0x4c, 0x6c) } else { Color32::from_gray(0x24) };
            p.rect(*r, 5.0, bg.gamma_multiply(0.97), Stroke::new(1.0, Color32::from_gray(0x12)), egui::StrokeKind::Outside);
            let mut left = r.left() + 11.0;
            if let Some(ic) = x.icon {
                ic.paint(&p, Rect::from_center_size(egui::pos2(left + 7.0, r.center().y), v2(15.0, 15.0)), theme::TEXT);
                left += 21.0;
            }
            p.text(egui::pos2(left, r.center().y), Align2::LEFT_CENTER, &x.label, font.clone(), theme::TEXT);
        }
        let release = m.key.is_some_and(|k| !ctx.input(|i| i.key_down(k)));
        if release {
            m.key = None;
        }
        let pick = ctx.input(|i| i.pointer.primary_pressed()) || release && d.length() > 24.0 && now - m.since > 0.12;
        let cancel = ctx.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_pressed());
        let chosen = if pick { hot.map(|h| m.items[h].act.clone()) } else if now > m.since { letter(&m.items, ctx) } else { None };
        (chosen, cancel || pick)
    }

    /// Entries of the Add menu.
    pub fn add_items(&self, app: &App) -> Vec<Item> {
        let mesh = |l: &str, t: &'static str| Item::run(l, Icon::Mesh, move |v, a| v.add_object(a, t, Value::Null));
        let doc = &app.session.doc;
        let has = |op: &str| app.has_op(op);
        let mut v = vec![Item::sub(
            "Mesh",
            Icon::Mesh,
            vec![mesh("Plane", "plane"), mesh("Cube", "cube"), mesh("Circle", "circle"), mesh("UV Sphere", "uv_sphere"), mesh("Ico Sphere", "ico_sphere"), mesh("Cylinder", "cylinder"), mesh("Cone", "cone"), mesh("Torus", "torus"), Item::line(), mesh("Grid", "grid"), mesh("Monkey", "monkey"), mesh("Rounded Box", "rounded_box"), mesh("Capsule", "capsule")],
        )];
        if doc.selection.mode == Mode::Edit {
            return match doc.selection.active.as_ref().and_then(|n| doc.objects.get(n)).map(|o| &o.data) {
                Some(ObjectData::Armature(_)) => vec![Item::run("Bone", Icon::Bone, |v, a| v.add_bone(a))],
                Some(ObjectData::Mesh(_)) => match v.remove(0).act {
                    Act::Sub(l) => l,
                    _ => vec![],
                },
                _ => vec![],
            };
        }
        let curve = |l: &str, s: Value| Item::run(l, Icon::Curve, move |v, a| v.add_with(a, "curve.add", s.clone()));
        v.push(Item::sub(
            "Curve",
            Icon::Curve,
            vec![
                curve("Bézier", json!({"points": [[-1, 0, 0], [0, 0.5, 0], [1, 0, 0]], "kind": "BEZIER"})),
                curve("Circle", json!({"shape": "circle"})),
                curve("Path", json!({"points": [[-2, 0, 0], [-1, 0, 0], [0, 0, 0], [1, 0, 0], [2, 0, 0]], "kind": "NURBS"})),
                curve("Poly Line", json!({"points": [[-1, 0, 0], [0, 0, 0], [1, 0, 0]], "kind": "POLY"})),
            ],
        ));
        v.push(Item::run("Text", Icon::Text, |v, a| v.add_with(a, "text.add", json!({"text": "Text"}))));
        v.push(Item::line());
        let bone = json!({"name": "Armature", "bones": [{"name": "Bone", "head": [0, 0, 0], "tail": [0, 0, 1]}]});
        let mut arm = vec![Item::run("Single Bone", Icon::Bone, move |v, a| v.add_armature(a, bone.clone()))];
        for (label, preset) in [("Human", "human"), ("Four Legs", "quadruped"), ("Bird", "bird"), ("Chain", "chain")] {
            arm.push(Item::run(label, Icon::Armature, move |v, a| v.add_armature(a, json!({ "preset": preset }))));
        }
        v.push(Item::sub("Armature", Icon::Armature, arm));
        if has("character.add") {
            v.push(Item::run("Character", Icon::Armature, |v, a| v.add_with(a, "character.add", json!({}))));
        }
        let empty = |l: &str, t: EmptyDisplay| Item::run(l, Icon::Empty, move |v, a| v.add_empty(a, t));
        v.push(Item::sub(
            "Empty",
            Icon::Empty,
            vec![empty("Plain Axes", EmptyDisplay::PlainAxes), empty("Arrows", EmptyDisplay::Arrows), empty("Single Arrow", EmptyDisplay::SingleArrow), empty("Circle", EmptyDisplay::Circle), empty("Cube", EmptyDisplay::Cube), empty("Sphere", EmptyDisplay::Sphere), empty("Cone", EmptyDisplay::Cone)],
        ));
        let images: Vec<Item> = doc
            .images
            .keys()
            .take(40)
            .map(|n| {
                let n = n.clone();
                Item::run(&n.clone(), Icon::Image, move |v, a| v.add_reference(a, &n))
            })
            .collect();
        if !images.is_empty() {
            v.push(Item::sub("Reference Picture", Icon::Image, images));
        }
        v.push(Item::line());
        let light = |l: &str, i: Icon, t: &'static str| Item::run(l, i, move |v, a| v.add_object(a, t, Value::Null));
        v.push(Item::sub("Light", Icon::Light, vec![light("Point", Icon::Light, "point"), light("Sun", Icon::Sun, "sun"), light("Spot", Icon::Spot, "spot"), light("Area", Icon::Area, "area")]));
        v.push(Item::run("Camera", Icon::Camera, |v, a| v.add_object(a, "camera", Value::Null)));
        let force = |l: &str, t: &'static str| Item::run(l, Icon::Physics, move |v, a| v.add_with(a, "force.add", json!({"type": t})));
        v.push(Item::sub("Force Field", Icon::Physics, vec![force("Force", "FORCE"), force("Wind", "WIND"), force("Vortex", "VORTEX"), force("Turbulence", "TURBULENCE"), force("Drag", "DRAG")]));
        let groups: Vec<Item> = doc
            .collections
            .keys()
            .take(60)
            .map(|n| {
                let n = n.clone();
                Item::run(&n.clone(), Icon::Collection, move |v, a| v.add_with(a, "collection.instance", json!({"source": n, "hide_source": false})))
            })
            .collect();
        if !groups.is_empty() {
            v.push(Item::sub("Collection Instance", Icon::Collection, groups));
        }
        v
    }
    fn cursor_place(app: &App) -> Value {
        json!(app.session.doc.scene.cursor_location.to_array())
    }
    /// A size that can be seen: 1 unless the view is very close or very far.
    fn fitting(&self, app: &App) -> f32 {
        let at = app.session.doc.scene.cursor_location;
        let eye = self.eye();
        let h = eye.point_size(at) * eye.area.height().min(eye.area.width());
        let nice = |x: f32| {
            let p = 10f32.powf(x.log10().floor());
            [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * p).min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(1.0)
        };
        if h > 80.0 || h < 1.2 { nice((h * 0.12).max(1e-4)) } else { 1.0 }
    }
    pub(super) fn add_object(&mut self, app: &mut App, ty: &'static str, extra: Value) {
        let k = self.fitting(app);
        let mut p = json!({ "type": ty, "location": Self::cursor_place(app) });
        let is_shape = Primitive::from_name(ty).ok();
        if let (Some(s), true) = (&is_shape, k != 1.0) {
            p["size"] = json!(s.build().bounds().size().max_element() * k);
        }
        if let Value::Object(o) = extra {
            o.into_iter().for_each(|(a, b)| p[a] = b);
        }
        if app.session.doc.selection.mode == Mode::Edit && is_shape.is_some() {
            return self.add_into_mesh(app, p);
        }
        app.run("object.add", p);
    }
    /// In edit mode a new shape becomes part of the mesh.
    fn add_into_mesh(&mut self, app: &mut App, p: Value) {
        let Some(into) = app.session.doc.selection.active.clone() else { return };
        app.finish_edit();
        let before = app.session.doc.clone();
        let done = (|| -> Result<()> {
            let n = app.session.sub("object.add", p)?;
            let name = n["name"].as_str().or(n["object"].as_str()).map(str::to_string).or(app.session.doc.selection.active.clone()).unwrap_or_default();
            let to = app.session.matrix_world(&into)?.inverse() * app.session.matrix_world(&name)?;
            let mut part = (**app.session.doc.mesh_of(&name)?).clone();
            let pos: Vec<Vec3> = part.positions.iter().map(|q| to.transform_point3(*q)).collect();
            part.positions = pos.into();
            part.primitive = None;
            part.vert_select = vec![1u8; part.vert_count()].into();
            part.edge_select = vec![1u8; part.edge_count()].into();
            part.face_select = vec![1u8; part.face_count()].into();
            let old = (**app.session.doc.mesh_of(&into)?).clone();
            let mut base = old.clone();
            base.vert_select = vec![0u8; base.vert_count()].into();
            base.edge_select = vec![0u8; base.edge_count()].into();
            base.face_select = vec![0u8; base.face_count()].into();
            let own = |mesh| genga_geo::join::Part { mesh, transform: Affine3A::IDENTITY, materials: None };
            let mut all = genga_geo::join::join(&[own(&base), own(&part)]);
            all.materials = old.materials.clone();
            app.session.doc = before.clone();
            *app.session.doc.mesh_of_mut(&into)? = all;
            Ok(())
        })();
        match done {
            Ok(()) => app.session.push_undo("Add Shape", before),
            Err(e) => {
                app.session.doc = before;
                app.say(app::MessageKind::Error, e.to_string());
            }
        }
        self.touch();
    }
    pub(super) fn add_with(&mut self, app: &mut App, op: &'static str, mut p: Value) {
        p["location"] = Self::cursor_place(app);
        app.run(op, p);
    }
    fn add_armature(&mut self, app: &mut App, p: Value) {
        self.add_with(app, "armature.add", p);
    }
    fn add_empty(&mut self, app: &mut App, t: EmptyDisplay) {
        let k = self.fitting(app);
        let p = json!({ "type": "empty", "location": Self::cursor_place(app) });
        if app.run("object.add", p).is_some() {
            if let Some(n) = app.session.doc.selection.active.clone() {
                // part of the same step
                if let Ok(o) = app.session.doc.object_mut(&n) {
                    (o.empty_display_type, o.empty_display_size) = (t, k);
                }
            }
        }
    }
    /// An empty that shows a picture, facing the view.
    pub fn add_reference(&mut self, app: &mut App, image: &str) {
        let p = json!({ "type": "empty", "name": image, "location": Self::cursor_place(app) });
        let rot = self.eye().rot;
        if app.run("object.add", p).is_some() {
            if let Some(n) = app.session.doc.selection.active.clone() {
                if let Ok(o) = app.session.doc.object_mut(&n) {
                    o.set_rotation(rot);
                    o.empty_display_size = 5.0;
                    o.props.insert("reference_image".into(), json!({ "image": image, "alpha": 1.0 }));
                }
            }
        }
    }
}
fn title(ui: &mut egui::Ui, t: &str) {
    let g = ui.painter().layout_no_wrap(t.into(), FontId::proportional(12.0), theme::TEXT_DIM);
    let (_, r) = ui.allocate_space(v2(g.size().x + 20.0, 20.0));
    ui.painter().galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
}
fn line(ui: &mut egui::Ui) {
    let (_, r) = ui.allocate_space(v2(if ui.is_sizing_pass() { 10.0 } else { ui.available_width() }, 7.0));
    ui.painter().hline(r.x_range().shrink(3.0), r.center().y, Stroke::new(1.0, Color32::from_gray(0x3a)));
}
pub(super) fn rows(ui: &mut egui::Ui, app: &App, items: &[Item], chosen: &mut Option<Act>) {
    let accel = letters(items);
    for (n, i) in items.iter().enumerate() {
        match &i.act {
            Act::Line => line(ui),
            Act::Sub(l) => {
                let shown = crate::widgets::submenu(ui, i.icon, &i.label, |ui| {
                    ui.set_min_width(130.0);
                    rows(ui, app, l, chosen);
                });
                let _ = shown;
            }
            a => {
                let keys = match a {
                    Act::Cmd(id) => app.keymap.shortcut(id),
                    _ => String::new(),
                };
                let keys = if keys.is_empty() { accel[n].map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default() } else { keys };
                let icon = if i.on { Some(Icon::Check) } else { i.icon };
                if crate::widgets::menu_item(ui, icon, &i.label, &keys).clicked() {
                    *chosen = Some(a.clone());
                }
            }
        }
    }
}
/// A letter for every entry: the first of its label that is still free.
fn letters(items: &[Item]) -> Vec<Option<char>> {
    let mut used = std::collections::HashSet::new();
    items
        .iter()
        .map(|i| {
            let words = i.label.split_whitespace().filter_map(|w| w.chars().next());
            let c = words.chain(i.label.chars()).map(|c| c.to_ascii_lowercase()).find(|c| c.is_ascii_alphabetic() && !used.contains(c))?;
            used.insert(c);
            Some(c)
        })
        .collect()
}
fn letter(items: &[Item], ctx: &egui::Context) -> Option<Act> {
    let typed = ctx.input(|i| i.events.iter().find_map(|e| match e {
        Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !modifiers.any() || modifiers.shift_only() => Some(*key),
        _ => None,
    }))?;
    let name = typed.name().to_ascii_lowercase();
    let i = letters(items).iter().position(|c| c.is_some_and(|c| name == c.to_string()))?;
    match &items[i].act {
        Act::Sub(_) | Act::Line => None,
        a => Some(a.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entries_get_different_letters() {
        let l = letters(&[Item::cmd("Vertices", None, "a"), Item::cmd("Edges", None, "b"), Item::cmd("Edge Loops", None, "c"), Item::cmd("Faces", None, "d")]);
        assert_eq!(l, [Some('v'), Some('e'), Some('l'), Some('f')]);
    }
}
