//! Lines and signs over the scene: lights, cameras, empties, bones, curves, paths. What can be
//! clicked is remembered next to its lines, so picking sees exactly what is drawn.

use super::{gpu::*, nav::Eye};
use crate::theme;
use egui::{Color32, Pos2};
use genga_core::*;
use std::f32::consts::{PI, TAU};

/// sRGB colour to the linear 0..1 numbers of an instance; the edit shaders draw them as they are.
pub fn rgba(c: Color32) -> [f32; 4] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]
}
fn bytes(c: Color32) -> [u8; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [r, g, b, a]
}

/// Something that can be clicked although it has no surface.
#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    Object(String),
    /// part: 0 whole, 1 head, 2 tail
    Bone(String, String, u8),
    /// spline, point, part: 0 the point, 1 left handle, 2 right handle
    Curve(u32, u32, u8),
}
#[derive(Clone, Debug)]
pub struct Label {
    pub at: Pos2,
    pub text: String,
    pub color: Color32,
    pub center: bool,
}
#[derive(Default)]
pub struct Overlay {
    pub layers: [Layer; 2],
    pub labels: Vec<Label>,
    /// line pieces and what they belong to
    pub picks: Vec<(Vec3, Vec3, u32)>,
    pub who: Vec<Who>,
    /// solid bones: triangles that can be hit
    pub solids: Vec<([Vec3; 3], u32)>,
}

/// Draws into one layer with one colour and, if wanted, one owner.
pub struct Pen<'a> {
    o: &'a mut Overlay,
    layer: usize,
    pub color: Color32,
    pub width: f32,
    pub dash: f32,
    who: Option<u32>,
}
impl Overlay {
    pub fn pen(&mut self, front: bool, color: Color32, who: Option<Who>) -> Pen<'_> {
        let who = who.map(|w| {
            self.who.push(w);
            self.who.len() as u32 - 1
        });
        Pen { o: self, layer: front as usize, color, width: 1.2, dash: 0.0, who }
    }
    /// The nearest clickable line within `reach` points of the mouse: owner, distance in points, depth.
    pub fn pick(&self, eye: &Eye, m: Pos2, reach: f32) -> Vec<(&Who, f32, f32)> {
        let mut best: Vec<(f32, f32)> = vec![(f32::INFINITY, 0.0); self.who.len()];
        for (a, b, w) in &self.picks {
            if let Some((d, z)) = segment_distance(eye, *a, *b, m) {
                let x = &mut best[*w as usize];
                if d < x.0 {
                    *x = (d, z);
                }
            }
        }
        let (o, d) = eye.ray(m);
        for (t, w) in &self.solids {
            if let Some(z) = hit(o, d, t) {
                let x = &mut best[*w as usize];
                if x.0 > 0.0 || z < x.1 {
                    *x = (0.0, z);
                }
            }
        }
        let mut v: Vec<_> = best.iter().enumerate().filter(|(_, b)| b.0 <= reach).map(|(i, b)| (&self.who[i], b.0, b.1)).collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)));
        v
    }
}
/// Distance along the ray to a triangle.
pub fn hit(o: Vec3, d: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det == 0.0 {
        return None;
    }
    let (id, s) = (1.0 / det, o - t[0]);
    let u = s.dot(p) * id;
    let q = s.cross(e1);
    let v = d.dot(q) * id;
    let r = e2.dot(q) * id;
    (u >= -1e-6 && v >= -1e-6 && u + v <= 1.0 + 1e-6 && r > 0.0).then_some(r)
}
/// Points between a line and the mouse on the screen, and the depth there.
pub fn segment_distance(eye: &Eye, a: Vec3, b: Vec3, m: Pos2) -> Option<(f32, f32)> {
    let (pa, pb) = match (eye.project_depth(a), eye.project_depth(b)) {
        (Some(a), Some(b)) => (a, b),
        // cut at the viewer
        (Some(p), None) | (None, Some(p)) => (p, p),
        _ => return None,
    };
    let (d, t) = segment_2d(pa.0, pb.0, m);
    Some((d, pa.1 + (pb.1 - pa.1) * t))
}
pub fn segment_2d(a: Pos2, b: Pos2, m: Pos2) -> (f32, f32) {
    let ab = b - a;
    let t = if ab.length_sq() > 1e-9 { ((m - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    ((a + ab * t - m).length(), t)
}

impl Pen<'_> {
    pub fn line(&mut self, a: Vec3, b: Vec3) {
        let c = bytes(self.color);
        self.o.layers[self.layer].lines.push(Line { a: a.into(), b: b.into(), ca: c, cb: c, width: self.width, dash: self.dash });
        if let Some(w) = self.who {
            self.o.picks.push((a, b, w));
        }
    }
    pub fn strip(&mut self, p: impl IntoIterator<Item = Vec3>, closed: bool) {
        let p: Vec<Vec3> = p.into_iter().collect();
        p.windows(2).for_each(|w| self.line(w[0], w[1]));
        if closed && p.len() > 2 {
            self.line(p[p.len() - 1], p[0]);
        }
    }
    pub fn circle(&mut self, c: Vec3, x: Vec3, y: Vec3, n: usize) {
        self.strip((0..n).map(|i| c + x * (i as f32 / n as f32 * TAU).cos() + y * (i as f32 / n as f32 * TAU).sin()), true);
    }
    pub fn dot(&mut self, p: Vec3, size: f32, edge: Color32) {
        self.o.layers[self.layer].dots.push(Dot { p: p.into(), color: bytes(self.color), edge: bytes(edge), size });
        if let Some(w) = self.who {
            self.o.picks.push((p, p, w));
        }
    }
    /// A filled triangle that can be hit anywhere.
    pub fn fill(&mut self, t: [Vec3; 3], color: Color32) {
        let c = bytes(color);
        self.o.layers[self.layer].fills.extend(t.map(|p| FillVert { p: p.into(), color: c }));
        if let Some(w) = self.who {
            self.o.solids.push((t, w));
        }
    }
    pub fn label(&mut self, eye: &Eye, p: Vec3, text: impl Into<String>, center: bool) {
        if let Some(at) = eye.project(p) {
            self.o.labels.push(Label { at, text: text.into(), color: self.color, center });
        }
    }
}

/// Where a light, camera, empty or force field stands, in metres and axes.
struct Stand {
    p: Vec3,
    x: Vec3,
    y: Vec3,
    z: Vec3,
}
fn stand(m: &Affine3A) -> Stand {
    let n = |v: glam::Vec3A, d: Vec3| Vec3::from(v).normalize_or(d);
    Stand { p: m.translation.into(), x: n(m.matrix3.x_axis, Vec3::X), y: n(m.matrix3.y_axis, Vec3::Y), z: n(m.matrix3.z_axis, Vec3::Z) }
}

pub fn light(pen: &mut Pen, eye: &Eye, l: &Light, m: &Affine3A) {
    let s = stand(m);
    let px = eye.point_size(s.p);
    let (r, u) = (eye.right(), eye.up());
    pen.dot(s.p, 5.0, Color32::TRANSPARENT);
    pen.circle(s.p, r * px * 8.0, u * px * 8.0, 20);
    pen.dash = 2.5;
    pen.circle(s.p, r * px * 13.0, u * px * 13.0, 32);
    // down to the floor, to see where it stands
    pen.dash = 0.0;
    let old = pen.who.take();
    let c = pen.color;
    pen.color = c.gamma_multiply(0.45);
    if l.kind != LightKind::Sun && s.p.z.abs() > px * 14.0 {
        pen.line(s.p - Vec3::Z * (px * 14.0).copysign(s.p.z), vec3(s.p.x, s.p.y, 0.0));
        pen.dot(vec3(s.p.x, s.p.y, 0.0), 3.0, Color32::TRANSPARENT);
    }
    pen.color = c;
    pen.who = old;
    match l.kind {
        LightKind::Point => {
            if l.shadow_soft_size > px * 15.0 {
                pen.color = c.gamma_multiply(0.6);
                pen.circle(s.p, r * l.shadow_soft_size, u * l.shadow_soft_size, 48);
                pen.color = c;
            }
        }
        LightKind::Sun => {
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                let d = r * a.cos() + u * a.sin();
                pen.line(s.p + d * px * 16.0, s.p + d * px * 21.0);
            }
            pen.line(s.p, s.p - s.z * px * 90.0);
        }
        LightKind::Spot => {
            let len = l.energy.max(1.0).sqrt().clamp(1.0, 20.0) * 0.12;
            let len = len.max(px * 40.0);
            let k = (l.spot_size * 0.5).clamp(0.01, 1.55).tan().min(4.0) * len;
            let c0 = s.p - s.z * len;
            pen.circle(c0, s.x * k, s.y * k, 40);
            for d in [s.x, -s.x, s.y, -s.y] {
                pen.line(s.p, c0 + d * k);
            }
            if l.spot_blend > 0.01 {
                pen.color = c.gamma_multiply(0.5);
                let k = k * (1.0 - l.spot_blend);
                pen.circle(c0, s.x * k, s.y * k, 40);
                pen.color = c;
            }
        }
        LightKind::Area => {
            let (a, b) = (l.size * 0.5, if matches!(l.shape, AreaShape::Rectangle | AreaShape::Ellipse) { l.size_y } else { l.size } * 0.5);
            // the light grows with its object
            let (x, y) = (Vec3::from(m.matrix3.x_axis) * a, Vec3::from(m.matrix3.y_axis) * b);
            if matches!(l.shape, AreaShape::Disk | AreaShape::Ellipse) {
                pen.circle(s.p, x, y, 40);
            } else {
                pen.strip([s.p + x + y, s.p - x + y, s.p - x - y, s.p + x - y], true);
            }
            pen.line(s.p, s.p - s.z * px * 60.0);
        }
    }
}

pub fn camera(pen: &mut Pen, eye: &Eye, c: &Camera, m: &Affine3A, picture: (u32, u32), is_scene_camera: bool, limits: bool) {
    let s = stand(m);
    let h = c.half_extent(picture.0, picture.1);
    let long = h.x.max(h.y) * 2.0;
    let shift = vec2(c.shift_x, c.shift_y) * long;
    // one metre wide, unless it would be tiny on the screen
    let size = 1.0f32.max(eye.point_size(s.p) * 34.0);
    let at = |x: f32, y: f32, z: f32| s.p + s.x * x + s.y * y - s.z * z;
    let (k, d) = if c.kind == CameraKind::Ortho { (1.0, 0.5) } else { (size / long, size / long) };
    let (cx, cy) = (shift.x * k, shift.y * k);
    let (hx, hy) = (h.x * k, h.y * k);
    let corners = [at(cx + hx, cy + hy, d), at(cx - hx, cy + hy, d), at(cx - hx, cy - hy, d), at(cx + hx, cy - hy, d)];
    if c.kind == CameraKind::Pano {
        pen.circle(s.p, s.x * size * 0.3, s.y * size * 0.3, 32);
        pen.circle(s.p, s.x * size * 0.3, s.z * size * 0.3, 32);
        pen.circle(s.p, s.y * size * 0.3, s.z * size * 0.3, 32);
        return;
    }
    pen.strip(corners, true);
    for q in corners {
        let from = if c.kind == CameraKind::Ortho { q + s.z * d * 2.0 } else { s.p };
        pen.line(from, q);
    }
    // which way is up
    let t = [at(cx - hx * 0.6, cy + hy * 1.12, d), at(cx + hx * 0.6, cy + hy * 1.12, d), at(cx, cy + hy * 1.12 + hx * 0.55, d)];
    if is_scene_camera {
        let color = pen.color;
        pen.fill(t, color);
    }
    pen.strip(t, true);
    if limits {
        let color = pen.color;
        (pen.color, pen.who) = (color.gamma_multiply(0.7), None);
        pen.line(s.p - s.z * c.clip_start, s.p - s.z * c.clip_end);
        if c.dof.use_dof {
            let f = s.p - s.z * c.dof.focus_distance;
            let r = size * 0.12;
            pen.line(f - s.x * r, f + s.x * r);
            pen.line(f - s.y * r, f + s.y * r);
        }
    }
}

pub fn empty(pen: &mut Pen, eye: &Eye, o: &Object, m: &Affine3A) {
    let z = o.empty_display_size;
    let p = |x: f32, y: f32, k: f32| m.transform_point3(vec3(x, y, k) * z);
    let ring = |pen: &mut Pen, f: &dyn Fn(f32, f32) -> Vec3| pen.strip((0..32).map(|i| i as f32 / 32.0 * TAU).map(|a| f(a.cos(), a.sin())), true);
    match o.empty_display_type {
        EmptyDisplay::PlainAxes => {
            pen.line(p(-1.0, 0.0, 0.0), p(1.0, 0.0, 0.0));
            pen.line(p(0.0, -1.0, 0.0), p(0.0, 1.0, 0.0));
            pen.line(p(0.0, 0.0, -1.0), p(0.0, 0.0, 1.0));
        }
        EmptyDisplay::Arrows => {
            for (i, name) in ["X", "Y", "Z"].iter().enumerate() {
                let v = |a: f32, b: f32| {
                    let mut q = [0.0; 3];
                    q[i] = a;
                    q[(i + 1) % 3] = b;
                    p(q[0], q[1], q[2])
                };
                pen.line(v(0.0, 0.0), v(1.0, 0.0));
                pen.line(v(1.0, 0.0), v(0.88, 0.06));
                pen.line(v(1.0, 0.0), v(0.88, -0.06));
                pen.label(eye, v(1.12, 0.0), *name, true);
            }
        }
        EmptyDisplay::SingleArrow => {
            pen.line(p(0.0, 0.0, 0.0), p(0.0, 0.0, 0.75));
            let c = [p(0.035, 0.035, 0.75), p(-0.035, 0.035, 0.75), p(-0.035, -0.035, 0.75), p(0.035, -0.035, 0.75)];
            pen.strip(c, true);
            c.iter().for_each(|q| pen.line(*q, p(0.0, 0.0, 1.0)));
        }
        EmptyDisplay::Circle => ring(pen, &|a, b| p(a, 0.0, b)),
        EmptyDisplay::Cube => {
            for a in [-1.0, 1.0] {
                pen.strip([p(-1.0, -1.0, a), p(1.0, -1.0, a), p(1.0, 1.0, a), p(-1.0, 1.0, a)], true);
                for b in [-1.0, 1.0] {
                    pen.line(p(a, b, -1.0), p(a, b, 1.0));
                }
            }
        }
        EmptyDisplay::Sphere => {
            ring(pen, &|a, b| p(a, b, 0.0));
            ring(pen, &|a, b| p(a, 0.0, b));
            ring(pen, &|a, b| p(0.0, a, b));
        }
        EmptyDisplay::Cone => {
            ring(pen, &|a, b| p(a, 0.0, b));
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                pen.line(p(a.cos(), 0.0, a.sin()), p(0.0, 2.0, 0.0));
            }
        }
    }
}

pub fn force(pen: &mut Pen, eye: &Eye, f: &ForceField, m: &Affine3A) {
    let s = stand(m);
    let r = eye.point_size(s.p) * 26.0;
    match f.kind {
        ForceKind::Wind => {
            for i in 0..4 {
                let k = r * (0.5 + i as f32 * 0.28);
                let up = s.z * r * i as f32 * 0.6 * f.strength.signum();
                pen.circle(s.p + up, s.x * k, s.y * k, 28);
            }
        }
        ForceKind::Vortex => {
            let turn = |t: f32| s.p + (s.x * (t * TAU * 2.5).cos() + s.y * (t * TAU * 2.5).sin()) * r * (0.2 + t * 1.2);
            pen.strip((0..60).map(|i| turn(i as f32 / 59.0)), false);
        }
        _ => {
            for k in [0.5, 1.0, 1.5] {
                pen.circle(s.p, s.x * r * k, s.y * r * k, 32);
            }
            pen.line(s.p - s.z * r, s.p + s.z * r);
        }
    }
}

/// The 3D cursor: a ring of red and white dashes with a cross, always the same size.
pub fn cursor(o: &mut Overlay, eye: &Eye, p: Vec3) {
    let k = eye.point_size(p);
    let (r, u) = (eye.right() * k, eye.up() * k);
    let n = 16;
    for i in 0..n {
        let a = |j: f32| (i as f32 + j) / n as f32 * TAU;
        let at = |x: f32| p + (r * x.cos() + u * x.sin()) * 10.0;
        let mut pen = o.pen(true, if i % 2 == 0 { Color32::from_rgb(230, 30, 40) } else { Color32::WHITE }, None);
        pen.width = 1.4;
        pen.line(at(a(0.0)), at(a(1.0)));
    }
    let mut pen = o.pen(true, Color32::from_black_alpha(220), None);
    pen.width = 1.2;
    for d in [r, -r, u, -u] {
        pen.line(p + d * 6.0, p + d * 15.0);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct BoneLook {
    pub fill: Color32,
    pub wire: Color32,
    pub head: Option<Color32>,
    pub tail: Option<Color32>,
}
/// One bone, Blender's long double pyramid. `m` places a bone of `len` metres along +Y.
pub fn bone(pen: &mut Pen, eye: &Eye, m: &Mat4, len: f32, look: BoneLook, stick: bool) {
    let p = |v: Vec3| m.transform_point3(v);
    let (head, tail) = (p(Vec3::ZERO), p(vec3(0.0, len, 0.0)));
    if stick {
        (pen.color, pen.width) = (Color32::from_black_alpha(220), 5.5);
        pen.line(head, tail);
        (pen.color, pen.width) = (look.fill.gamma_multiply(1.3).to_opaque(), 3.5);
        pen.line(head, tail);
        pen.width = 1.2;
    } else {
        let (a, w) = (len * 0.1, len * 0.1);
        let ring = [p(vec3(w, a, w)), p(vec3(w, a, -w)), p(vec3(-w, a, -w)), p(vec3(-w, a, w))];
        let c = (head + tail) * 0.5;
        for i in 0..4 {
            let (x, y) = (ring[i], ring[(i + 1) % 4]);
            for t in [[head, y, x], [tail, x, y]] {
                let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                let n = if n.dot((t[0] + t[1] + t[2]) / 3.0 - c) < 0.0 { -n } else { n };
                let v = eye.view.transform_vector3(n);
                let light = 0.45 + 0.55 * (v.dot(vec3(-0.35, 0.45, 0.82).normalize()) * 0.5 + 0.5);
                pen.fill(t, scale(look.fill, light));
            }
        }
        pen.color = look.wire;
        pen.strip(ring, true);
        for q in ring {
            pen.line(head, q);
            pen.line(q, tail);
        }
    }
    let r = len * 0.05;
    for (q, c) in [(head, look.head), (tail, look.tail)] {
        pen.color = c.unwrap_or(look.wire);
        let px = (r / eye.point_size(q)).clamp(2.5, 7.0) * 2.0;
        let fill = c.unwrap_or(look.fill);
        let who = pen.who;
        pen.who = None;
        pen.color = fill;
        pen.dot(q, px, look.wire);
        pen.who = who;
    }
}
fn scale(c: Color32, k: f32) -> Color32 {
    let f = |x: u8| (x as f32 * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// Points along a spline for drawing, whatever its kind.
pub fn spline_points(s: &Spline, steps: usize) -> Vec<Vec3> {
    let n = s.points.len();
    if n < 2 {
        return s.points.iter().map(|p| p.co).collect();
    }
    let spans = if s.use_cyclic { n } else { n - 1 };
    match s.kind {
        SplineKind::Poly => s.points.iter().map(|p| p.co).chain(s.use_cyclic.then(|| s.points[0].co)).collect(),
        SplineKind::Bezier => {
            let mut v = vec![s.points[0].co];
            for i in 0..spans {
                let (a, b) = (&s.points[i], &s.points[(i + 1) % n]);
                for k in 1..=steps {
                    let t = k as f32 / steps as f32;
                    let u = 1.0 - t;
                    v.push(a.co * (u * u * u) + a.handle_right * (3.0 * u * u * t) + b.handle_left * (3.0 * u * t * t) + b.co * (t * t * t));
                }
            }
            v
        }
        SplineKind::Nurbs => {
            let k = (s.order.max(2) as usize).min(n);
            let pts: Vec<Vec4> = (0..if s.use_cyclic { n + k - 1 } else { n }).map(|i| s.points[i % n].co.extend(1.0) * s.points[i % n].weight.max(1e-6)).collect();
            let m = pts.len();
            let ends = s.use_endpoint && !s.use_cyclic;
            let knot = |i: usize| if ends { (i.clamp(k - 1, m) - (k - 1)) as f32 } else { i as f32 };
            let (a, b) = (knot(k - 1), knot(m));
            let total = steps * spans;
            (0..=total)
                .map(|j| {
                    let t = a + (b - a) * (j as f32 / total as f32).min(0.999_999);
                    let span = (k - 1..m).rev().find(|i| knot(*i) <= t).unwrap_or(k - 1);
                    let mut d: Vec<Vec4> = (0..k).map(|q| pts[(span + 1 + q).saturating_sub(k).min(m - 1)]).collect();
                    for r in 1..k {
                        for q in (r..k).rev() {
                            let i = span + 1 + q - k;
                            let (lo, hi) = (knot(i), knot(i + k - r));
                            let w = if hi > lo { (t - lo) / (hi - lo) } else { 0.0 };
                            d[q] = d[q - 1] * (1.0 - w) + d[q] * w;
                        }
                    }
                    d[k - 1].truncate() / d[k - 1].w
                })
                .collect()
        }
    }
}

/// A curve in edit mode: the line, its points and their handles.
pub fn edit_curve(o: &mut Overlay, c: &Curve, m: &Affine3A, picked: &std::collections::HashSet<(u32, u32, u8)>) {
    for (si, s) in c.splines.iter().enumerate() {
        let mut pen = o.pen(true, Color32::from_black_alpha(200), None);
        pen.width = 1.5;
        pen.strip(spline_points(s, 12).into_iter().map(|p| m.transform_point3(p)), false);
        if s.kind != SplineKind::Bezier {
            let mut pen = o.pen(true, Color32::from_rgb(0x90, 0x60, 0x40), None);
            pen.strip(s.points.iter().map(|p| m.transform_point3(p.co)), s.use_cyclic);
        }
        for (pi, p) in s.points.iter().enumerate() {
            let id = |k: u8| (si as u32, pi as u32, k);
            let who = |k: u8| Some(Who::Curve(si as u32, pi as u32, k));
            let on = |k: u8| picked.contains(&id(k));
            let at = m.transform_point3(p.co);
            if s.kind == SplineKind::Bezier && (on(0) || on(1) || on(2) || s.points.len() < 200) {
                for (k, h, ty) in [(1, p.handle_left, p.handle_left_type), (2, p.handle_right, p.handle_right_type)] {
                    let q = m.transform_point3(h);
                    let c = match ty {
                        HandleType::Free => Color32::from_rgb(0x40, 0x40, 0x40),
                        HandleType::Auto => Color32::from_rgb(0x90, 0x90, 0x00),
                        HandleType::Vector => Color32::from_rgb(0x40, 0x90, 0x30),
                        _ => Color32::from_rgb(0xb0, 0x40, 0x90),
                    };
                    o.pen(true, c, None).line(at, q);
                    o.pen(true, if on(k) { Color32::WHITE } else { c }, who(k)).dot(q, 6.0, Color32::BLACK);
                }
            }
            o.pen(true, if on(0) { theme::ACTIVE } else { Color32::BLACK }, who(0)).dot(at, 6.5, Color32::TRANSPARENT);
        }
    }
}

/// A dashed ring with a filled middle: radius of proportional editing, brushes.
pub fn sphere_ring(pen: &mut Pen, eye: &Eye, p: Vec3, r: f32) {
    pen.circle(p, eye.right() * r, eye.up() * r, 64);
}
pub const HALF_TURN: f32 = PI;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splines_pass_through_their_points() {
        let pts = [vec3(0.0, 0.0, 0.0), vec3(1.0, 2.0, 0.0), vec3(3.0, 1.0, 1.0), vec3(4.0, 0.0, 0.0), vec3(5.0, 1.0, 0.0)];
        let make = |kind, order, use_endpoint| Spline { kind, order, use_endpoint, points: pts.iter().map(|p| CurvePoint { co: *p, handle_left: *p, handle_right: *p, ..Default::default() }).collect(), ..Default::default() };
        let b = spline_points(&make(SplineKind::Bezier, 0, false), 8);
        assert!(pts.iter().all(|p| b.iter().any(|q| q.abs_diff_eq(*p, 1e-5))));
        let n = spline_points(&make(SplineKind::Nurbs, 4, true), 8);
        assert!(n[0].abs_diff_eq(pts[0], 1e-4) && n.last().unwrap().abs_diff_eq(pts[4], 1e-2), "{:?}", n.last());
        assert!(n.iter().all(|p| p.is_finite()));
        // order 2 is the polygon itself
        let l = spline_points(&make(SplineKind::Nurbs, 2, true), 8);
        assert!(l.iter().any(|q| q.abs_diff_eq(pts[2], 1e-3)));
    }
}
