//! Handles to drag: arrows, rings and boxes on the selection, and the ball of axes in the corner.

use super::{nav::Side, overlay::segment_2d, transform::{Kind, Lock, Start}, *};
use crate::{icons::Icon, theme};
use egui::{Align2, Color32, FontId, Painter, Shape, Stroke, pos2};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Move(usize),
    /// the plane without this axis
    MovePlane(usize),
    MoveView,
    Rotate(usize),
    RotateView,
    Scale(usize),
    ScalePlane(usize),
    ScaleAll,
}
/// Length of the arrows in points.
const SIZE: f32 = 82.0;
const COLORS: [Color32; 3] = [theme::AXIS_X, theme::AXIS_Y, theme::AXIS_Z];

struct Handles {
    c: Vec3,
    at: Pos2,
    axes: Mat3,
    /// metres per point
    k: f32,
    tool: Tool,
}
impl Handles {
    /// Start and end of an arrow, in points from the middle.
    fn span(&self) -> (f32, f32) {
        if self.tool == Tool::Transform { (SIZE * 1.12, SIZE * 1.42) } else { (SIZE * 0.22, SIZE) }
    }
    fn scale_span(&self) -> (f32, f32) {
        if self.tool == Tool::Transform { (SIZE * 0.2, SIZE * 0.72) } else { (SIZE * 0.22, SIZE) }
    }
    fn has(&self, t: Tool) -> bool {
        self.tool == t || self.tool == Tool::Transform
    }
    fn p(&self, eye: &Eye, dir: Vec3, points: f32) -> Option<Pos2> {
        eye.project(self.c + dir * points * self.k)
    }
    /// Is the axis seen from the side enough to pull it?
    fn axis_alpha(&self, eye: &Eye, i: usize) -> f32 {
        let d = eye.to_viewer(self.c).dot(self.axes.col(i)).abs();
        ((0.985 - d) * 20.0).clamp(0.0, 1.0)
    }
    fn plane_alpha(&self, eye: &Eye, i: usize) -> f32 {
        ((eye.to_viewer(self.c).dot(self.axes.col(i)).abs() - 0.12) * 8.0).clamp(0.0, 1.0)
    }
    fn square(&self, eye: &Eye, i: usize) -> Option<[Pos2; 4]> {
        let (u, v) = (self.axes.col((i + 1) % 3), self.axes.col((i + 2) % 3));
        let (a, b) = (SIZE * 0.36, SIZE * 0.52);
        let q = |x: f32, y: f32| eye.project(self.c + (u * x + v * y) * self.k);
        Some([q(a, a)?, q(b, a)?, q(b, b)?, q(a, b)?])
    }
    /// The visible half of a ring.
    fn ring(&self, eye: &Eye, i: usize) -> Vec<Vec<Pos2>> {
        let (u, v) = (self.axes.col((i + 1) % 3), self.axes.col((i + 2) % 3));
        let front = eye.to_viewer(self.c);
        let mut out: Vec<Vec<Pos2>> = vec![vec![]];
        for s in 0..=64 {
            let a = s as f32 / 64.0 * TAU;
            let d = u * a.cos() + v * a.sin();
            match self.p(eye, d, SIZE).filter(|_| d.dot(front) > -0.03) {
                Some(q) => out.last_mut().unwrap().push(q),
                None if !out.last().unwrap().is_empty() => out.push(vec![]),
                None => {}
            }
        }
        out.retain(|l| l.len() > 1);
        out
    }
}

impl Viewport {
    fn handles(&self, app: &App) -> Option<Handles> {
        if !(self.overlays.on && self.overlays.gizmo) || !matches!(self.tool, Tool::Move | Tool::Rotate | Tool::Scale | Tool::Transform) {
            return None;
        }
        let c = self.pivot(app)?;
        let eye = self.eye();
        let at = eye.project(c)?;
        let axes = self.orientation_axes(app, app.session.doc.scene.tool.transform_orientation);
        Some(Handles { c, at, axes, k: eye.point_size(c), tool: self.tool })
    }
    pub(super) fn gizmo_at(&self, app: &App, m: Pos2) -> Option<Part> {
        let h = self.handles(app)?;
        let eye = self.eye();
        let mut best: Option<(f32, Part)> = None;
        let mut take = |d: f32, part: Part| {
            if d < 9.0 && best.is_none_or(|b| d < b.0) {
                best = Some((d, part));
            }
        };
        let r = (m - h.at).length();
        for i in 0..3 {
            let line = |(a, b): (f32, f32)| Some(segment_2d(h.p(eye, h.axes.col(i), a)?, h.p(eye, h.axes.col(i), b + 6.0)?, m).0);
            if h.axis_alpha(eye, i) > 0.3 {
                if h.has(Tool::Move) {
                    line(h.span()).into_iter().for_each(|d| take(d, Part::Move(i)));
                }
                if h.has(Tool::Scale) {
                    line(h.scale_span()).into_iter().for_each(|d| take(d, Part::Scale(i)));
                }
            }
            if h.has(Tool::Rotate) {
                for l in h.ring(eye, i) {
                    let d = l.windows(2).map(|w| segment_2d(w[0], w[1], m).0).fold(f32::INFINITY, f32::min);
                    take(d + 0.5, Part::Rotate(i));
                }
            }
            if h.tool != Tool::Rotate && h.plane_alpha(eye, i) > 0.3 {
                if let Some(q) = h.square(eye, i) {
                    if super::pick::Shape2::Lasso(q.to_vec()).contains(m) {
                        take(2.0, if h.tool == Tool::Scale { Part::ScalePlane(i) } else { Part::MovePlane(i) });
                    }
                }
            }
        }
        if h.has(Tool::Rotate) {
            take((r - SIZE * 1.18).abs() + 1.0, Part::RotateView);
        }
        if h.has(Tool::Move) && r < 13.0 {
            take(r * 0.2, Part::MoveView);
        }
        if h.tool == Tool::Scale && (r < 13.0 || (r - SIZE * 1.18).abs() < 5.0) {
            take(1.5, Part::ScaleAll);
        }
        best.map(|b| b.1)
    }
    pub(super) fn drag_gizmo(&mut self, app: &mut App, part: Part, m: Pos2, _now: f64) {
        let (kind, lock) = match part {
            Part::Move(i) => (Kind::Move, Lock::Axis(i)),
            Part::MovePlane(i) => (Kind::Move, Lock::Plane(i)),
            Part::MoveView => (Kind::Move, Lock::Free),
            Part::Rotate(i) => (Kind::Rotate, Lock::Axis(i)),
            Part::RotateView => (Kind::Rotate, Lock::Free),
            Part::Scale(i) => (Kind::Scale, Lock::Axis(i)),
            Part::ScalePlane(i) => (Kind::Scale, Lock::Plane(i)),
            Part::ScaleAll => (Kind::Scale, Lock::Free),
        };
        self.transform(app, kind, Start { lock, drag: true, from: Some(m), ..Default::default() });
        self.hover = Some(part);
    }
    pub(super) fn paint_gizmo(&self, app: &App, p: &Painter) {
        let Some(h) = self.handles(app) else { return };
        let eye = self.eye();
        let running = self.modal.is_some();
        if running && self.hover.is_none() {
            return;
        }
        let show = |part: Part| !running || self.hover == Some(part);
        let color = |part: Part, c: Color32, a: f32| {
            let hot = self.hover == Some(part);
            let c = if hot { bright(c) } else { c.gamma_multiply(0.92) };
            c.gamma_multiply(if hot { 1.0 } else { a })
        };
        if h.has(Tool::Rotate) {
            if show(Part::RotateView) {
                p.circle_stroke(h.at, SIZE * 1.18, Stroke::new(1.6, color(Part::RotateView, Color32::from_white_alpha(170), 1.0)));
            }
            for i in 0..3 {
                if show(Part::Rotate(i)) {
                    for l in h.ring(eye, i) {
                        p.add(Shape::line(l, Stroke::new(if self.hover == Some(Part::Rotate(i)) { 3.0 } else { 2.2 }, color(Part::Rotate(i), COLORS[i], 1.0))));
                    }
                }
            }
        }
        // far handles first
        let mut order = [0usize, 1, 2];
        let depth = |i: usize| h.axes.col(i).dot(eye.to_viewer(h.c));
        order.sort_by(|a, b| depth(*a).total_cmp(&depth(*b)));
        if h.tool != Tool::Rotate {
            for i in order {
                let part = if h.tool == Tool::Scale { Part::ScalePlane(i) } else { Part::MovePlane(i) };
                let a = h.plane_alpha(eye, i);
                if let (true, true, Some(q)) = (show(part), a > 0.05, h.square(eye, i)) {
                    let c = color(part, COLORS[i], a);
                    p.add(Shape::convex_polygon(q.to_vec(), c.gamma_multiply(0.45), Stroke::new(1.2, c)));
                }
            }
        }
        for i in order {
            let a = h.axis_alpha(eye, i);
            let dir = h.axes.col(i);
            if h.has(Tool::Scale) && show(Part::Scale(i)) && a > 0.02 {
                let (from, to) = h.scale_span();
                if let (Some(x), Some(y)) = (h.p(eye, dir, from), h.p(eye, dir, to)) {
                    let c = color(Part::Scale(i), COLORS[i], a);
                    p.line_segment([x, y], Stroke::new(2.4, c));
                    p.rect_filled(Rect::from_center_size(y, v2(11.0, 11.0)), 1.5, c);
                }
            }
            if h.has(Tool::Move) && show(Part::Move(i)) && a > 0.02 {
                let (from, to) = h.span();
                if let (Some(x), Some(y), Some(tip)) = (h.p(eye, dir, from), h.p(eye, dir, to - 4.0), h.p(eye, dir, to + 14.0)) {
                    let c = color(Part::Move(i), COLORS[i], a);
                    p.line_segment([x, y], Stroke::new(2.4, c));
                    let d = (tip - y).normalized();
                    let n = v2(-d.y, d.x) * 6.0;
                    let mut cone = vec![tip, y + n, y - n];
                    if (tip - y).length() < 4.0 {
                        cone = (0..12).map(|k| y + egui::Vec2::angled(k as f32 / 12.0 * TAU) * 6.0).collect();
                    }
                    p.add(Shape::convex_polygon(cone, c, Stroke::NONE));
                }
            }
        }
        if h.has(Tool::Move) && show(Part::MoveView) {
            p.circle_stroke(h.at, 11.0, Stroke::new(2.0, color(Part::MoveView, Color32::from_white_alpha(200), 1.0)));
        }
        if h.tool == Tool::Scale && show(Part::ScaleAll) {
            let c = color(Part::ScaleAll, Color32::from_white_alpha(170), 1.0);
            p.circle_stroke(h.at, 11.0, Stroke::new(2.0, c));
            p.circle_stroke(h.at, SIZE * 1.18, Stroke::new(1.6, c));
        }
    }

    // ------------------------------------------------------------ axes in the corner

    /// Ball of axes with buttons below it: click an axis to look along it, drag to turn.
    pub(super) fn axes_ball(&mut self, ui: &mut egui::Ui, app: &mut App, k: usize, corner: Pos2, now: f64) {
        const R: f32 = 34.0;
        let c = corner + v2(-R - 12.0, R + 12.0);
        let area = Rect::from_center_size(c, v2(R * 2.0 + 16.0, R * 2.0 + 16.0));
        self.blocked.push(area);
        let id = ui.scope_id().with(("ball", k));
        let r = ui.interact(area, id, egui::Sense::click_and_drag());
        let view = self.views[k].eye.rot.inverse();
        let m = ui.input(|i| i.pointer.latest_pos()).filter(|_| r.contains_pointer());
        let p = ui.painter().clone();
        if r.contains_pointer() || r.dragged() {
            p.circle_filled(c, R + 8.0, Color32::from_white_alpha(28));
        }
        let mut ends: Vec<(f32, usize, bool, Pos2)> = vec![];
        for i in 0..3 {
            for plus in [true, false] {
                let d = view * (Vec3::AXES[i] * if plus { 1.0 } else { -1.0 });
                ends.push((d.z, i, plus, c + v2(d.x, -d.y) * R));
            }
        }
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let hot = m.and_then(|m| ends.iter().rev().find(|e| (e.3 - m).length() < 9.0).map(|e| (e.1, e.2)));
        for (z, i, plus, q) in &ends {
            let near = 0.62 + 0.38 * (z * 0.5 + 0.5);
            let col = mix(theme::VIEW, COLORS[*i], near);
            if *plus {
                p.line_segment([c, *q], Stroke::new(2.2, col));
            }
            let on = hot == Some((*i, *plus));
            if *plus {
                p.circle_filled(*q, 8.2, col);
            } else {
                p.circle(*q, 7.4, mix(theme::VIEW, COLORS[*i], 0.32), Stroke::new(1.4, col));
            }
            if *plus || on {
                let name = ["X", "Y", "Z"][*i];
                let t = if *plus { name.to_string() } else { format!("-{name}") };
                p.text(*q + v2(0.0, 0.5), Align2::CENTER_CENTER, t, FontId::proportional(11.0), if on { Color32::WHITE } else { Color32::from_gray(0x18) });
            }
        }
        if r.dragged() {
            let d = r.drag_delta();
            let v = &mut self.views[k];
            v.turn = None;
            leave_camera(&mut v.nav, &v.eye);
            v.nav.orbit(d, None);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if r.clicked() {
            if let Some((i, plus)) = hot {
                let side = [[Side::Left, Side::Right], [Side::Front, Side::Back], [Side::Bottom, Side::Top]][i][plus as usize];
                let v = &mut self.views[k];
                let mut to = v.goal().clone();
                let side = if to.side() == Some(side) { side.opposite() } else { side };
                to.look_from(side);
                v.turn_to(to, now);
            }
        }
        // zoom, pan, camera, perspective
        let mut y = area.bottom() + 16.0;
        let camera = app.session.doc.scene.camera.is_some();
        let nav = self.views[k].nav.clone();
        let place = self.views[k].eye.area;
        for (n, icon, tip) in [(0, Icon::Search, "Zoom: drag up and down"), (1, Icon::Move, "Pan: drag"), (2, Icon::Camera, "Camera view"), (3, Icon::Grid, "Perspective / orthographic")] {
            // no room for them in a small area
            if n == 2 && !camera || y + 20.0 > place.bottom() {
                continue;
            }
            let b = Rect::from_center_size(pos2(corner.x - 24.0, y), v2(26.0, 26.0));
            self.blocked.push(b);
            let r = ui.interact(b, id.with(n), egui::Sense::click_and_drag());
            let on = n == 2 && nav.camera || n == 3 && nav.ortho;
            let bg = if on { theme::ACCENT } else { Color32::from_black_alpha(if r.contains_pointer() || r.dragged() { 130 } else { 70 }) };
            ui.painter().circle_filled(b.center(), 13.0, bg);
            icon.paint(ui.painter(), Rect::from_center_size(b.center(), v2(15.0, 15.0)), Color32::from_gray(0xe6));
            let v = &mut self.views[k];
            match n {
                0 if r.dragged() => v.nav.zoom(1.01f32.powf(-r.drag_delta().y), None, v.eye.area),
                1 if r.dragged() => v.nav.pan(r.drag_delta(), v.eye.area),
                2 if r.clicked() => _ = self.command("view3d.camera", app),
                3 if r.clicked() => _ = self.command("view3d.perspective", app),
                _ => {}
            }
            r.on_hover_text(tip);
            y += 30.0;
        }
    }
}
fn bright(c: Color32) -> Color32 {
    let f = |x: u8| ((x as f32) * 0.45 + 255.0 * 0.55) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}
