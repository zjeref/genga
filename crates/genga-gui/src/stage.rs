//! A small 3D view that only shows: one model on its own, turning until somebody takes it, with a move
//! playing. The big one is [`crate::viewport`]; both use the same drawing.

use crate::{theme, viewport::{Overlays, Shading, Style, draw::{self, DrawCx, Prepared, SlotCache}, gpu::*, looks::Looks, nav::{Eye, Nav}, overlay::rgba}, *};
use egui::{PointerButton, Rect, Role, Sense, Ui, WidgetInfo};
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use std::{collections::HashMap, sync::Arc};

/// Degrees a second.
const TURN: f32 = 22.0;

pub struct Stage {
    id: u64,
    nav: Nav,
    /// nobody has touched it yet
    turning: bool,
    fitted: Option<egui::Vec2>,
    doc: Option<Doc>,
    /// where the model is at rest
    bounds: Aabb,
    /// the same with the moves that have played: what the view has room for
    room: Aabb,
    /// how far that reaches from the line it turns around
    reach: f32,
    triangles: usize,
    eval: Evaluator,
    now: Option<(f32, Arc<Prepared>)>,
    slots: SlotCache,
    looks: Looks,
    pub wire: bool,
    pub bones: bool,
    last: Option<(Key, Arc<Frame3d>)>,
}
/// What decides the picture.
#[derive(PartialEq)]
struct Key {
    scene: usize,
    eye: Eye,
    ppp: f32,
    wire: bool,
    bones: bool,
}
impl Default for Stage {
    fn default() -> Self {
        // far away from the numbers of the big views
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 40);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Stage { id, nav: Nav::default(), turning: true, fitted: None, doc: None, bounds: Aabb::EMPTY, room: Aabb::EMPTY, reach: 0.0, triangles: 0, eval: Evaluator::new(), now: None, slots: SlotCache::default(), looks: Looks::default(), wire: false, bones: false, last: None }
    }
}
impl Stage {
    /// Show this document from now on. `same`: it is the model that was there, only changed, so the view stays.
    pub fn set(&mut self, doc: Option<Doc>, same: bool) {
        (self.doc, self.now) = (doc, None);
        if !same {
            // nothing of the last model stays: its meshes and textures live as long as somebody holds them
            (self.eval, self.slots, self.looks, self.last) = (Evaluator::new(), SlotCache::default(), Looks::default(), None);
            (self.turning, self.fitted) = (true, None);
            self.nav = Nav { rot: self.begin(), ..Default::default() };
        }
        let at = self.doc.as_ref().map(|d| d.scene.frame_current);
        self.bounds = self.reaches(at.as_slice(), Aabb::EMPTY);
        if same {
            // it may have another size now
            self.fitted = self.fitted.filter(|_| !self.turning);
        }
    }
    /// Makes room for the model as it is in these frames, beside what is in `room`. Returns the box around it.
    fn reaches(&mut self, frames: &[f32], room: Aabb) -> Aabb {
        let Some(d) = &self.doc else {
            (self.room, self.reach) = (Aabb::EMPTY, 0.0);
            return Aabb::EMPTY;
        };
        let scenes: Vec<_> = frames.iter().map(|f| self.eval.eval(d, *f, Quality::Viewport)).collect();
        let b = scenes.iter().fold(Aabb::EMPTY, |b, s| b.union(&s.bounds()));
        self.room = room.union(&b);
        let c = self.room.center().truncate();
        // a move that stays inside leaves the view alone
        self.reach = if self.room == room { self.reach } else { 0.0 };
        for i in scenes.iter().flat_map(|s| &s.instances) {
            // every tenth point is enough, and never more than some thousands
            let step = (i.mesh.positions.len() / 5000).max(1);
            for p in i.mesh.positions.iter().step_by(step) {
                self.reach = self.reach.max(i.transform.transform_point3(*p).truncate().distance(c));
            }
        }
        if let Some(s) = scenes.first() {
            self.triangles = s.instances.iter().map(|i| i.mesh.tri_count()).sum();
        }
        b
    }
    /// The same model in motion, or at rest again. The view stays, unless nobody has touched it and the move
    /// needs more room: the lid of a chest, someone who falls over.
    pub fn swap(&mut self, doc: Doc, move_: Option<[f32; 2]>) {
        // the evaluator stays: with its UV maps the textures made for the preview stay as well
        (self.doc, self.now) = (Some(doc), None);
        if let Some([from, to]) = move_.filter(|_| self.turning) {
            let old = self.room;
            self.reaches(&[0.0, 0.25, 0.5, 0.75, 1.0].map(|k| from + (to - from) * k), old);
            let more = |a: Vec3, b: Vec3| (a - b).max_element() > old.size().max_element() * 0.05;
            if more(self.room.max, old.max) || more(old.min, self.room.min) {
                self.fitted = None;
            }
        }
    }
    /// Width, depth and height at rest, and the triangles that are shown.
    pub fn size(&self) -> (Vec3, usize) {
        (self.bounds.size(), self.triangles)
    }
    pub fn is_empty(&self) -> bool {
        self.doc.is_none()
    }
    pub fn doc(&self) -> Option<&Doc> {
        self.doc.as_ref()
    }
    /// Where the camera stands at first: in front, and above a room without a roof, to look into it.
    fn begin(&self) -> Quat {
        let open = |o: &genga_core::Object| o.props.get("kit_room").is_some_and(|r| r["items"].as_array().is_some_and(|l| !l.iter().any(|i| i[0] == "roof")));
        let from_above = self.doc.as_ref().is_some_and(|d| d.objects.values().any(|o| open(o)));
        Quat::from_rotation_z(-0.5) * Quat::from_rotation_x(if from_above { 0.8 } else { 1.42 })
    }
    /// Start turning again, from the front.
    pub fn reset(&mut self) {
        (self.turning, self.fitted) = (true, None);
        self.nav.rot = self.begin();
    }
    /// Draw into `area`. `frame`: the moment of the move that plays, `None` = as it stands.
    pub fn ui(&mut self, ui: &mut Ui, area: Rect, frame: Option<f32>, name: &str) {
        if area.width() < 8.0 || area.height() < 8.0 || self.doc.is_none() {
            return;
        }
        let resp = ui.interact(area, egui::Id::unique(("stage", self.id)), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, name));
        self.moved(ui, area, &resp);
        let doc = self.doc.as_ref().unwrap();
        let frame = frame.unwrap_or(doc.scene.frame_current);
        if self.now.as_ref().is_none_or(|n| n.0 != frame) {
            let scene = self.eval.eval(doc, frame, Quality::Viewport);
            self.now = Some((frame, Arc::new(Prepared::new(scene, &mut self.slots))));
        }
        let p = self.now.as_ref().unwrap().1.clone();
        let ppp = ui.ctx().pixels_per_point();
        let eye = Eye::of(&self.nav, area, None, (1, 1), p.size);
        let key = Key { scene: Arc::as_ptr(&p.scene) as usize, eye, ppp, wire: self.wire, bones: self.bones };
        if self.last.as_ref().is_none_or(|l| l.0 != key) || self.looks.busy() {
            let f = self.build(&p, &key.eye, ppp, ui.ctx());
            self.last = Some((key, Arc::new(f)));
        }
        let f = self.last.as_ref().unwrap().1.clone();
        ui.painter_at(area).add(egui_wgpu::Callback::new_paint_callback(area, Paint(f)));
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("stage-busy"), self.looks.busy()));
        // thirty pictures a second are enough to turn, and none when nobody looks
        if self.turning && ui.input(|i| i.focused) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
    }
    /// As near as it can be without leaving the picture while it turns: about 80 % of the height.
    fn fit(&mut self, area: Rect) {
        self.nav.frame(&self.room, area);
        if self.room.is_empty() || self.reach < 1e-4 {
            return;
        }
        let half = self.nav.half() / area.width().max(area.height());
        let (across, up) = (half * area.width(), half * area.height());
        // how much the camera looks down
        let look = self.nav.rot * Vec3::Z;
        let (sin, cos) = (look.z.clamp(-1.0, 1.0), look.truncate().length());
        let h = self.room.size().z * 0.5;
        let mut dist = h * cos / (up * 0.82);
        for k in 0..24 {
            let (s, c) = (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
            for z in [-h, h] {
                // towards the camera, upwards and to the side, seen from the camera
                let near = c * self.reach * cos + z * sin;
                let (y, x) = ((z * cos - c * self.reach * sin).abs(), (s * self.reach).abs());
                dist = dist.max(near + y / (up * 0.97)).max(near + x / (across * 0.95));
            }
        }
        self.nav.dist = dist;
    }
    fn moved(&mut self, ui: &mut Ui, area: Rect, resp: &egui::Response) {
        if self.fitted != Some(area.size()) {
            if self.turning || self.fitted.is_none() {
                self.fit(area);
            }
            self.fitted = Some(area.size());
        }
        if resp.double_clicked() {
            self.reset();
        }
        if resp.dragged() {
            self.turning = false;
            let d = resp.drag_delta();
            if resp.dragged_by(PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
                self.nav.orbit(d, None);
            } else {
                self.nav.pan(d, area);
            }
        }
        if resp.hovered() {
            let y = ui.input(|i| i.smooth_scroll_delta().y);
            if y != 0.0 {
                self.turning = false;
                self.nav.zoom((y * 0.003).exp(), None, area);
            }
        }
        if self.turning {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            self.nav.rot = Quat::from_rotation_z((TURN * dt).to_radians()) * self.nav.rot;
        }
    }
    fn build(&mut self, p: &Prepared, eye: &Eye, ppp: f32, ctx: &egui::Context) -> Frame3d {
        let mut f = Frame3d { id: self.id, size: [(eye.area.width() * ppp).round().max(1.0) as u32, (eye.area.height() * ppp).round().max(1.0) as u32], ..Default::default() };
        let style = Style { shading: Shading::Material, ..Default::default() };
        let overlays = Overlays { wireframe: self.wire, ..Default::default() };
        let (none, instead) = (IndexSet::new(), HashMap::new());
        let cx = DrawCx { eye, style: &style, overlays: &overlays, selected: &none, active: None, outline: false, only: None, instead: &instead, paint: false, picture: false, ctx };
        draw::meshes(&mut f, p, &mut self.looks, &cx);
        self.ground(&mut f.layers[0]);
        if self.bones {
            self.skeleton(&mut f.layers[1], p);
        }
        let mut u = ViewUniform {
            view: eye.view.to_cols_array_2d(),
            proj: eye.proj.to_cols_array_2d(),
            inv_vp: eye.inv_vp.to_cols_array_2d(),
            inv_proj: eye.proj.inverse().to_cols_array_2d(),
            cam: eye.pos.extend(1.0).into(),
            size: [(eye.area.width() * ppp).round(), (eye.area.height() * ppp).round(), ppp, 4.0],
            bg_top: rgba(theme::STAGE[0]),
            bg_bottom: rgba(theme::STAGE[1]),
            ..Default::default()
        };
        u.mode[0] = 1;
        (u.fx[2], u.fx[3]) = (0.5, (eye.point_size(self.nav.target) * 45.0).max(1e-5));
        (u.fx2[1], u.fx2[2]) = (1.0, 0.0012);
        f.view = u;
        f
    }
    /// A soft dark spot, so that it stands and does not float.
    fn ground(&self, l: &mut Layer) {
        let b = &self.bounds;
        if b.is_empty() {
            return;
        }
        let (c, r) = (b.center().truncate().extend(b.min.z), (b.size().truncate() * 0.72).max(genga_core::glam::Vec2::splat(b.size().z * 0.12)));
        let n = 48;
        let at = |k: usize, s: f32| { let a = k as f32 / n as f32 * std::f32::consts::TAU; FillVert { p: (c + vec3(a.cos() * r.x * s, a.sin() * r.y * s, 0.0)).into(), color: [0, 0, 0, (110.0 * (1.0 - s).powf(1.5)) as u8] } };
        for (s, t) in [(0.0, 0.35), (0.35, 0.65), (0.65, 0.85), (0.85, 1.0)] {
            for k in 0..n {
                l.fills.extend([at(k, s), at(k, t), at(k + 1, t), at(k, s), at(k + 1, t), at(k + 1, s)]);
            }
        }
    }
    fn skeleton(&self, l: &mut Layer, p: &Prepared) {
        let Some(doc) = &self.doc else { return };
        for (n, o) in &doc.objects {
            let (ObjectData::Armature(a), Some(e)) = (&o.data, p.scene.objects.get(&**n)) else { continue };
            let Ok(a) = doc.armature(a) else { continue };
            for (b, m) in a.bones.values().zip(e.bones.iter()) {
                let m = e.matrix_world * *m;
                let (head, tail) = (m.transform_point3(Vec3::ZERO), m.transform_point3(Vec3::Y * b.head.distance(b.tail)));
                let c = [255, 190, 90, 255];
                l.lines.push(Line { a: head.into(), b: tail.into(), ca: c, cb: [255, 190, 90, 150], width: 2.0, dash: 0.0 });
                l.dots.push(Dot { p: head.into(), color: [255, 226, 180, 255], edge: [40, 26, 10, 255], size: 6.0 });
            }
        }
    }
}
/// Only this model and what belongs to it, standing at the origin.
pub fn alone(d: &Doc, object: &str) -> Doc {
    let all = genga_ops::domains::asset_parts(d, object);
    let mut d = d.clone();
    let at = {
        let mut top = object;
        while let Some(p) = d.objects.get(top).and_then(|o| o.parent.as_deref()).filter(|p| d.objects.contains_key(*p)) {
            top = p;
        }
        d.objects.get(top).map_or(Vec3::ZERO, |o| o.location)
    };
    d.objects.retain(|n, _| all.iter().any(|a| a == n));
    for o in d.objects.values_mut().filter(|o| o.parent.is_none()) {
        Arc::make_mut(o).location -= at;
    }
    // what waits for a hand stands close beside the figure, so that both can be seen large
    let held = d.objects.get(object).and_then(|o| o.props.get("asset")?["held"].as_str()).map(String::from);
    if let Some(h) = held.filter(|h| d.objects.get(h).is_some_and(|o| o.parent.is_none())) {
        let ends = |n: &str| d.mesh_of(n).ok().map(|m| m.bounds());
        if let (Some(a), Some(b)) = (ends(object), ends(&h)) {
            let o = Arc::make_mut(&mut d.objects[&h]);
            o.location.x = a.max.x - b.min.x * o.scale.x + a.size().z * 0.05;
        }
    }
    d
}
