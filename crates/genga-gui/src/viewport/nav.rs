//! Where a view looks from: orbiting, panning, zooming, fixed views, looking through the camera.

use egui::{Pos2, Rect, Vec2 as V2, pos2, vec2 as v2};
use genga_core::*;
use std::f32::consts::{FRAC_PI_2, PI};

/// Viewports see twice as wide as a camera with the same lens, as in Blender.
const WIDE: f32 = 2.0;
pub const TURN_SECONDS: f64 = 0.15;

#[derive(Clone, Debug, PartialEq)]
pub struct Nav {
    /// the point the view turns around
    pub target: Vec3,
    /// view to world; the view looks along its -Z
    pub rot: Quat,
    pub dist: f32,
    pub ortho: bool,
    /// mm
    pub lens: f32,
    /// look through the scene camera
    pub camera: bool,
    pub cam_zoom: f32,
    pub cam_pan: V2,
    /// orthographic because of a numpad view: turning goes back to perspective
    pub auto_ortho: bool,
}
impl Default for Nav {
    fn default() -> Self {
        Nav { target: Vec3::ZERO, rot: home(), dist: 18.0, ortho: false, lens: 50.0, camera: false, cam_zoom: 1.0, cam_pan: V2::ZERO, auto_ortho: false }
    }
}
/// The view a new scene starts with: from the right, front and above.
pub fn home() -> Quat {
    Quat::from_rotation_z(66.2f32.to_radians()) * Quat::from_rotation_x(63.5f32.to_radians())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
    Right,
    Left,
    Top,
    Bottom,
}
impl Side {
    pub const ALL: [Side; 6] = [Side::Front, Side::Back, Side::Right, Side::Left, Side::Top, Side::Bottom];
    pub fn rot(self) -> Quat {
        let up = Quat::from_rotation_x(FRAC_PI_2);
        match self {
            Side::Front => up,
            Side::Back => Quat::from_rotation_z(PI) * up,
            Side::Right => Quat::from_rotation_z(FRAC_PI_2) * up,
            Side::Left => Quat::from_rotation_z(-FRAC_PI_2) * up,
            Side::Top => Quat::IDENTITY,
            Side::Bottom => Quat::from_rotation_x(PI),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Side::Front => "Front",
            Side::Back => "Back",
            Side::Right => "Right",
            Side::Left => "Left",
            Side::Top => "Top",
            Side::Bottom => "Bottom",
        }
    }
    pub fn opposite(self) -> Side {
        match self {
            Side::Front => Side::Back,
            Side::Back => Side::Front,
            Side::Right => Side::Left,
            Side::Left => Side::Right,
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }
}

impl Nav {
    pub fn forward(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }
    pub fn side(&self) -> Option<Side> {
        Side::ALL.into_iter().find(|s| s.rot().dot(self.rot).abs() > 0.999_999)
    }
    pub fn name(&self, camera: Option<&str>) -> String {
        if self.camera {
            return camera.map_or("No Camera".into(), |c| format!("Camera \u{b7} {c}"));
        }
        let kind = if self.ortho { "Orthographic" } else { "Perspective" };
        format!("{} {kind}", self.side().map_or("User", |s| s.label()))
    }
    /// Turn like a globe: `d` in points.
    pub fn orbit(&mut self, d: V2, around: Option<Vec3>) {
        let speed = 0.4f32.to_radians();
        // upside down, left is right
        let flip = if (self.rot * Vec3::Y).z < -1e-4 { -1.0 } else { 1.0 };
        let old = self.rot;
        self.rot = (Quat::from_rotation_z(-d.x * speed * flip) * self.rot * Quat::from_rotation_x(-d.y * speed)).normalize();
        if let Some(p) = around {
            self.target = p + (self.rot * old.inverse()) * (self.target - p);
        }
        if std::mem::take(&mut self.auto_ortho) {
            self.ortho = false;
        }
    }
    pub fn roll(&mut self, angle: f32) {
        self.rot = (self.rot * Quat::from_rotation_z(angle)).normalize();
    }
    pub fn pan(&mut self, d: V2, area: Rect) {
        if self.camera {
            self.cam_pan += d;
            return;
        }
        let k = self.point_size(area);
        self.target += self.rot * vec3(-d.x * k, d.y * k, 0.0);
    }
    /// Metres per point at the distance of the target.
    fn point_size(&self, area: Rect) -> f32 {
        2.0 * self.half() * self.dist / area.width().max(area.height()).max(1.0)
    }
    /// Half of the longer side at distance 1.
    pub(crate) fn half(&self) -> f32 {
        18.0 / self.lens.max(1.0) * WIDE
    }
    /// `f` > 1 = closer. The point under `at` stays there.
    pub fn zoom(&mut self, f: f32, at: Option<Pos2>, area: Rect) {
        let off = at.map_or(V2::ZERO, |p| p - area.center());
        if self.camera {
            let z = (self.cam_zoom * f).clamp(0.1, 30.0);
            let g = z / self.cam_zoom;
            self.cam_pan = off + (self.cam_pan - off) * g;
            self.cam_zoom = z;
            return;
        }
        let k = self.point_size(area);
        let d = (self.dist / f).clamp(1e-3, 1e6);
        let g = 1.0 - d / self.dist;
        self.target += self.rot * vec3(off.x * k * g, -off.y * k * g, 0.0);
        self.dist = d;
    }
    pub fn look_from(&mut self, s: Side) {
        self.rot = s.rot();
        self.auto_ortho |= !self.ortho;
        (self.ortho, self.camera) = (true, false);
    }
    /// Fit a box into the view.
    pub fn frame(&mut self, b: &Aabb, area: Rect) {
        if b.is_empty() {
            return;
        }
        self.target = b.center();
        let r = b.radius().max(1e-3);
        let small = self.half() * area.width().min(area.height()) / area.width().max(area.height()).max(1.0);
        // a sphere touches the sides of the view cone at r / sin(angle)
        let a = small.atan();
        self.dist = if self.ortho { r * 1.15 / small } else { (r * 1.1 / a.sin()).max(r * 1.2) };
        if b.radius() < 1e-4 {
            self.dist = self.dist.max(5.0);
        }
        self.camera = false;
    }
    pub fn between(a: &Nav, b: &Nav, t: f32) -> Nav {
        let t = t * t * (3.0 - 2.0 * t);
        Nav {
            target: a.target.lerp(b.target, t),
            rot: a.rot.slerp(b.rot, t),
            dist: (a.dist.max(1e-6).ln() * (1.0 - t) + b.dist.max(1e-6).ln() * t).exp(),
            lens: lerp(a.lens, b.lens, t),
            cam_zoom: lerp(a.cam_zoom, b.cam_zoom, t),
            cam_pan: a.cam_pan + (b.cam_pan - a.cam_pan) * t,
            ..b.clone()
        }
    }
    pub fn eye_point(&self) -> Vec3 {
        self.target - self.forward() * self.dist
    }
}

/// A view at one moment: turns world points into screen points and back.
#[derive(Clone, Debug, PartialEq)]
pub struct Eye {
    pub area: Rect,
    pub view: Mat4,
    pub proj: Mat4,
    pub inv_vp: Mat4,
    pub ortho: bool,
    pub pos: Vec3,
    pub rot: Quat,
    /// what is visible at distance 1 (perspective) or in metres: left, right, bottom, top
    pub window: [f32; 4],
    pub near: f32,
    /// looking through the camera: its picture on the screen
    pub frame: Option<Rect>,
}
impl Eye {
    fn new(area: Rect, pos: Vec3, rot: Quat, ortho: bool, window: [f32; 4], near: f32, depth: f32) -> Eye {
        let view = Mat4::from_rotation_translation(rot, pos).inverse();
        let [l, r, b, t] = window;
        let proj = if ortho {
            // depth 1 behind the viewer .. 0 far away
            Mat4::from_cols(vec4(2.0 / (r - l), 0.0, 0.0, 0.0), vec4(0.0, 2.0 / (t - b), 0.0, 0.0), vec4(0.0, 0.0, 0.5 / depth, 0.0), vec4(-(r + l) / (r - l), -(t + b) / (t - b), 0.5, 1.0))
        } else {
            // endless and reversed: precision where it is needed
            Mat4::from_cols(vec4(2.0 / (r - l), 0.0, 0.0, 0.0), vec4(0.0, 2.0 / (t - b), 0.0, 0.0), vec4((r + l) / (r - l), (t + b) / (t - b), 0.0, -1.0), vec4(0.0, 0.0, near, 0.0))
        };
        Eye { area, view, proj, inv_vp: (proj * view).inverse(), ortho, pos, rot, window, near, frame: None }
    }
    pub fn of(nav: &Nav, area: Rect, cam: Option<&EvalCamera>, picture: (u32, u32), scene_size: f32) -> Eye {
        let (w, h) = (area.width().max(1.0), area.height().max(1.0));
        if let Some(c) = cam.filter(|_| nav.camera) {
            let (_, rot, pos) = c.transform.to_scale_rotation_translation();
            let ortho = c.camera.kind == CameraKind::Ortho;
            let f = if c.camera.kind == CameraKind::Pano { vec2(1.5, 1.5 * picture.1 as f32 / picture.0.max(1) as f32) } else { c.camera.half_extent(picture.0, picture.1) };
            let k = (w * 0.94 / (2.0 * f.x)).min(h * 0.92 / (2.0 * f.y)) * nav.cam_zoom;
            let long = f.x.max(f.y) * 2.0;
            let s = vec2(c.camera.shift_x, c.camera.shift_y) * long - vec2(nav.cam_pan.x, -nav.cam_pan.y) / k;
            let half = vec2(w, h) / (2.0 * k);
            let mut e = Eye::new(area, pos, rot, ortho, [s.x - half.x, s.x + half.x, s.y - half.y, s.y + half.y], c.camera.clip_start.clamp(1e-4, 10.0), scene_size * 4.0 + pos.length() + 100.0);
            e.frame = Some(Rect::from_center_size(area.center() + nav.cam_pan, v2(f.x * 2.0 * k, f.y * 2.0 * k)));
            return e;
        }
        let long = nav.half() * if nav.ortho { nav.dist } else { 1.0 };
        let (x, y) = if w >= h { (long, long * h / w) } else { (long * w / h, long) };
        let near = (nav.dist * 0.004).clamp(1e-4, 0.1);
        Eye::new(area, nav.eye_point(), nav.rot, nav.ortho, [-x, x, -y, y], near, scene_size * 4.0 + nav.dist * 4.0 + nav.target.length() + 100.0)
    }
    /// The same view for the renderers.
    pub fn camera(&self, like: Option<&EvalCamera>) -> EvalCamera {
        let [l, r, b, t] = self.window;
        let long = (r - l).max(t - b);
        let base = like.map(|c| (*c.camera).clone()).unwrap_or_default();
        let lens = if like.is_some() { base.lens } else { 50.0 };
        let cam = Camera {
            kind: match like {
                Some(c) => c.camera.kind,
                None if self.ortho => CameraKind::Ortho,
                None => CameraKind::Persp,
            },
            lens,
            sensor_fit: SensorFit::Auto,
            sensor_width: long * lens,
            ortho_scale: long,
            shift_x: (l + r) * 0.5 / long,
            shift_y: (b + t) * 0.5 / long,
            clip_start: if self.ortho { 0.0 } else { self.near },
            clip_end: 1e6,
            ..base
        };
        let mut pos = self.pos;
        if self.ortho && like.is_none() {
            // nothing may be behind the viewer
            pos += self.rot * Vec3::Z * (0.5 / self.proj.z_axis.z);
        }
        let tr = Affine3A::from_rotation_translation(self.rot, pos);
        EvalCamera { object: "".into(), camera: cam.into(), transform: tr, prev_transform: tr, focus_distance: like.map_or(10.0, |c| c.focus_distance) }
    }
    pub fn forward(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }
    pub fn right(&self) -> Vec3 {
        self.rot * Vec3::X
    }
    pub fn up(&self) -> Vec3 {
        self.rot * Vec3::Y
    }
    /// Towards the viewer, from a point.
    pub fn to_viewer(&self, p: Vec3) -> Vec3 {
        if self.ortho { -self.forward() } else { (self.pos - p).normalize_or(-self.forward()) }
    }
    /// Origin and unit direction of the ray under a screen point. It starts at the viewer
    /// (orthographic: far behind).
    pub fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let [l, r, b, t] = self.window;
        let u = (p - self.area.min) / self.area.size().max(v2(1.0, 1.0));
        let (x, y) = (l + (r - l) * u.x, t + (b - t) * u.y);
        if self.ortho {
            let back = 0.5 / self.proj.z_axis.z;
            (self.pos + self.rot * vec3(x, y, back), self.forward())
        } else {
            (self.pos, (self.rot * vec3(x, y, -1.0)).normalize())
        }
    }
    /// Screen point of a world point; `None` behind the viewer.
    pub fn project(&self, p: Vec3) -> Option<Pos2> {
        self.project_depth(p).map(|x| x.0)
    }
    /// With the distance in front of the viewer.
    pub fn project_depth(&self, p: Vec3) -> Option<(Pos2, f32)> {
        let v = self.view.transform_point3(p);
        if !self.ortho && v.z > -self.near {
            return None;
        }
        let c = self.proj * v.extend(1.0);
        let n = c.truncate() / c.w;
        n.is_finite().then(|| (pos2(self.area.left() + (n.x * 0.5 + 0.5) * self.area.width(), self.area.top() + (0.5 - n.y * 0.5) * self.area.height()), -v.z))
    }
    /// Metres that one point of the screen covers at a place.
    pub fn point_size(&self, p: Vec3) -> f32 {
        let one = (self.window[1] - self.window[0]) / self.area.width().max(1.0);
        if self.ortho { one } else { one * (-self.view.transform_point3(p).z).max(self.near) }
    }
    /// The world point under the mouse on a plane; `None` when the plane is seen edge-on or lies behind.
    pub fn on_plane(&self, m: Pos2, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let (o, d) = self.ray(m);
        let k = d.dot(normal);
        if k.abs() < 1e-4 {
            return None;
        }
        let t = (point - o).dot(normal) / k;
        (t > 0.0).then(|| o + d * t)
    }
    /// The world point under the mouse at the depth of `like`.
    pub fn at_depth_of(&self, m: Pos2, like: Vec3) -> Vec3 {
        self.on_plane(m, like, self.forward()).unwrap_or(like)
    }
    /// World movement that follows the mouse at the depth of `at`.
    pub fn drag(&self, d: V2, at: Vec3) -> Vec3 {
        let k = self.point_size(at);
        self.right() * d.x * k - self.up() * d.y * k
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn area() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), v2(800.0, 500.0))
    }
    #[test]
    fn rays_and_projection_agree() {
        for (ortho, side) in [(false, None), (true, None), (true, Some(Side::Front)), (false, Some(Side::Top))] {
            let mut n = Nav { ortho, ..Default::default() };
            if let Some(s) = side {
                n.rot = s.rot();
            }
            let e = Eye::of(&n, area(), None, (1920, 1080), 10.0);
            for p in [vec3(1.0, 2.0, 0.5), Vec3::ZERO, vec3(-2.0, 0.3, -1.0)] {
                let s = e.project(p).unwrap();
                let (o, d) = e.ray(s);
                let near = o + d * (p - o).dot(d);
                assert!(near.distance(p) < 2e-3, "{p} {near} {ortho} {side:?}");
            }
            let m = e.project(n.target).unwrap();
            assert!((m - area().center()).length() < 0.01);
        }
    }
    #[test]
    fn views_look_the_right_way() {
        assert!((Side::Front.rot() * Vec3::NEG_Z).abs_diff_eq(Vec3::Y, 1e-6));
        assert!((Side::Right.rot() * Vec3::NEG_Z).abs_diff_eq(Vec3::NEG_X, 1e-6));
        assert!((Side::Right.rot() * Vec3::X).abs_diff_eq(Vec3::Y, 1e-6));
        assert!((Side::Top.rot() * Vec3::Y).abs_diff_eq(Vec3::Y, 1e-6));
        for s in Side::ALL {
            assert_eq!(Nav { rot: s.rot(), ..Default::default() }.side(), Some(s));
        }
    }
    #[test]
    fn zoom_keeps_the_point_under_the_mouse() {
        let mut n = Nav::default();
        let e = Eye::of(&n, area(), None, (1, 1), 10.0);
        let m = pos2(700.0, 120.0);
        let p = e.at_depth_of(m, n.target);
        n.zoom(1.7, Some(m), area());
        let q = Eye::of(&n, area(), None, (1, 1), 10.0).project(p).unwrap();
        assert!((q - m).length() < 0.05, "{q:?}");
    }
    #[test]
    fn orbit_keeps_the_pivot_in_place() {
        let mut n = Nav::default();
        let pivot = vec3(2.0, 1.0, 0.5);
        let at = |n: &Nav| Eye::of(n, area(), None, (1, 1), 10.0).project_depth(pivot).unwrap();
        let a = at(&n);
        n.orbit(v2(130.0, -40.0), Some(pivot));
        let b = at(&n);
        assert!((a.0 - b.0).length() < 0.05 && (a.1 - b.1).abs() < 1e-3, "{a:?} {b:?}");
    }
    #[test]
    fn framing_shows_everything() {
        for ortho in [false, true] {
            let mut n = Nav { ortho, ..Default::default() };
            let b = Aabb::new(vec3(3.0, 3.0, 0.0), vec3(5.0, 9.0, 4.0));
            n.frame(&b, area());
            let e = Eye::of(&n, area(), None, (1, 1), 10.0);
            assert!(b.corners().iter().all(|c| area().contains(e.project(*c).unwrap())));
        }
    }
    #[test]
    fn renderer_camera_sees_the_same() {
        let cam = EvalCamera { object: "c".into(), camera: Camera { shift_x: 0.1, lens: 35.0, ..Default::default() }.into(), transform: Affine3A::from_rotation_translation(home(), vec3(5.0, -5.0, 4.0)), prev_transform: Affine3A::IDENTITY, focus_distance: 5.0 };
        for (nav, like) in [(Nav::default(), None), (Nav { ortho: true, ..Default::default() }, None), (Nav { camera: true, cam_zoom: 1.4, cam_pan: v2(30.0, 10.0), ..Default::default() }, Some(&cam))] {
            let e = Eye::of(&nav, area(), like, (1920, 1080), 10.0);
            let c = e.camera(like);
            for p in [vec3(0.5, 0.2, 0.3), vec3(-1.0, 1.0, 0.0)] {
                let a = e.project(p).unwrap();
                let b = c.project(p, 800, 500);
                let b = pos2(100.0 + b.x * 800.0, 50.0 + (1.0 - b.y) * 500.0);
                assert!((a - b).length() < 0.1, "{a:?} {b:?}");
            }
            if let Some(f) = e.frame {
                let q = cam.project(vec3(0.5, 0.2, 0.3), 1920, 1080);
                let a = e.project(vec3(0.5, 0.2, 0.3)).unwrap();
                assert!((f.left() + q.x * f.width() - a.x).abs() < 0.1 && (f.bottom() - q.y * f.height() - a.y).abs() < 0.1);
            }
        }
    }
}
