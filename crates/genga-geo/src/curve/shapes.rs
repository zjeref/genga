//! Ready-made curves: circle, star, heart, spiral...

use genga_core::*;
use std::f32::consts::{FRAC_PI_2, TAU};

/// Names and settings (with defaults) for [`shape`]. Metres and degrees.
pub fn shapes() -> &'static [(&'static str, &'static [(&'static str, f32)])] {
    &[
        ("line", &[("length", 2.0)]),
        ("circle", &[("radius", 1.0)]),
        ("ellipse", &[("radius_x", 1.0), ("radius_y", 0.6)]),
        ("ring", &[("radius", 1.0), ("inner", 0.7)]),
        ("arc", &[("radius", 1.0), ("start", 0.0), ("angle", 90.0)]),
        ("pie", &[("radius", 1.0), ("start", 0.0), ("angle", 90.0), ("inner", 0.0)]),
        ("rectangle", &[("width", 2.0), ("height", 1.0), ("corner", 0.0)]),
        ("polygon", &[("sides", 6.0), ("radius", 1.0)]),
        ("star", &[("points", 5.0), ("radius", 1.0), ("inner", 0.4)]),
        ("gear", &[("teeth", 12.0), ("radius", 1.0), ("depth", 0.2), ("hole", 0.3)]),
        ("heart", &[("width", 2.0)]),
        ("arrow", &[("length", 2.0), ("width", 0.4), ("head_length", 0.7), ("head_width", 1.0)]),
        ("spiral", &[("turns", 3.0), ("start_radius", 0.1), ("end_radius", 1.0), ("height", 0.0)]),
        ("helix", &[("turns", 5.0), ("radius", 1.0), ("height", 2.0)]),
        ("wave", &[("length", 4.0), ("height", 0.5), ("waves", 3.0)]),
    ]
}

/// One of [`shapes`], in the XY plane around the origin (helix and spiral rise along Z).
pub fn shape(name: &str, settings: &serde_json::Map<String, Value>) -> Result<Vec<Spline>> {
    let key = match &*name.to_lowercase().replace([' ', '-'], "_") {
        "rounded_rectangle" | "rect" | "square" | "rounded_rect" => "rectangle".to_string(),
        "coil" | "spring" => "helix".into(),
        "sine" | "sine_wave" | "zigzag" => "wave".into(),
        "sector" | "wedge" => "pie".into(),
        "washer" | "donut" => "ring".into(),
        "segment" => "line".into(),
        "hexagon" => "polygon".into(),
        n => n.into(),
    };
    let (_, known) = shapes().iter().find(|s| s.0 == key).ok_or_else(|| Error::not_found("curve shape", name, shapes().iter().map(|s| s.0)))?;
    let mut v: Vec<f32> = known.iter().map(|k| k.1).collect();
    match name {
        "square" => v[1] = 2.0,
        n if n.starts_with("rounded") => v[2] = 0.2,
        _ => {}
    }
    for (k, x) in settings {
        let i = known.iter().position(|n| n.0 == k).ok_or_else(|| Error::not_found(&format!("{key} setting"), k, known.iter().map(|n| n.0)))?;
        v[i] = x.as_f64().map(|x| x as f32).filter(|x| x.is_finite() && x.abs() < 1e6).ok_or_else(|| Error::invalid(format!("{key} setting \"{k}\" must be a number, not {x}")))?;
    }
    let count = |x: f32, least: f32| x.round().clamp(least, 10_000.0) as usize;
    let on = |r: f32, a: f32| vec2(a.cos(), a.sin()) * r;
    let mut p = Pen::default();
    match &*key {
        "line" => p.lines(&[vec2(-v[0] * 0.5, 0.0), vec2(v[0] * 0.5, 0.0)], false),
        "circle" => p.ellipse(Vec2::ZERO, Vec2::splat(v[0])),
        "ellipse" => p.ellipse(Vec2::ZERO, vec2(v[0], v[1])),
        "ring" => {
            p.ellipse(Vec2::ZERO, Vec2::splat(v[0]));
            p.ellipse(Vec2::ZERO, Vec2::splat(v[1]));
        }
        "arc" => {
            let (a, by) = (v[1].to_radians(), v[2].to_radians());
            p.move_to(on(v[0], a));
            p.arc(Vec2::ZERO, Vec2::splat(v[0]), a, by);
        }
        "pie" => {
            let (a, by) = (v[1].to_radians(), v[2].clamp(-360.0, 360.0).to_radians());
            p.move_to(on(v[0], a));
            p.arc(Vec2::ZERO, Vec2::splat(v[0]), a, by);
            p.line_to(on(v[3], a + by));
            if v[3] != 0.0 {
                p.arc(Vec2::ZERO, Vec2::splat(v[3]), a + by, -by);
            }
            p.close();
        }
        "rectangle" => p.rectangle(vec2(-v[0], -v[1]) * 0.5, vec2(v[0], v[1]), Vec2::splat(v[2])),
        "polygon" => {
            let n = count(v[0], 3.0);
            p.lines(&(0..n).map(|i| on(v[1], FRAC_PI_2 + TAU * i as f32 / n as f32)).collect::<Vec<_>>(), true);
        }
        "star" => {
            let n = count(v[0], 2.0) * 2;
            p.lines(&(0..n).map(|i| on(v[1 + i % 2], FRAC_PI_2 + TAU * i as f32 / n as f32)).collect::<Vec<_>>(), true);
        }
        "gear" => {
            let n = count(v[0], 3.0);
            // each tooth: up, across, down, along the bottom
            let low = v[1] - v[2];
            let outline = (0..n).flat_map(|i| [(low, -0.25), (v[1], -0.13), (v[1], 0.13), (low, 0.25)].map(|(r, a)| on(r, FRAC_PI_2 + TAU * (i as f32 + a) / n as f32))).collect::<Vec<_>>();
            p.lines(&outline, true);
            if v[3] > 0.0 {
                p.ellipse(Vec2::ZERO, Vec2::splat(v[3]));
            }
        }
        "heart" => {
            let k = v[0] * 0.5;
            let mut half = |s: f32, back: bool| {
                let q = |x: f32, y: f32| vec2(x * s, y) * k;
                // notch, top of the lobe, side, tip
                let c = [[q(0.0, 0.5), q(0.08, 0.72), q(0.28, 0.85), q(0.5, 0.85)], [q(0.5, 0.85), q(0.8, 0.85), q(1.0, 0.63), q(1.0, 0.34)], [q(1.0, 0.34), q(1.0, -0.12), q(0.42, -0.45), q(0.0, -0.9)]];
                if back {
                    c.iter().rev().for_each(|c| p.cubic_to(c[2], c[1], c[0]));
                } else {
                    p.move_to(c[0][0]);
                    c.iter().for_each(|c| p.cubic_to(c[1], c[2], c[3]));
                }
            };
            half(-1.0, false);
            half(1.0, true);
            p.close();
        }
        "arrow" => {
            let (x, w, neck, h) = (v[0] * 0.5, v[1] * 0.5, v[0] * 0.5 - v[2], v[3] * 0.5);
            p.lines(&[vec2(-x, -w), vec2(neck, -w), vec2(neck, -h), vec2(x, 0.0), vec2(neck, h), vec2(neck, w), vec2(-x, w)], true);
        }
        "spiral" | "helix" => {
            let (turns, r0, r1, h) = if key == "helix" { (v[0], v[1], v[1], v[2]) } else { (v[0], v[1], v[2], v[3]) };
            let n = count(turns.abs() * 8.0, 2.0);
            let a = turns * TAU;
            // makes the pieces of a circle exact: its handles are a little longer than the derivative says
            let step = a / n as f32;
            let k = if step == 0.0 { 1.0 } else { (step * 0.25).tan() * 4.0 / step };
            return Ok(vec![through(n, |t| {
                let (c, s) = ((a * t).cos(), (a * t).sin());
                let (r, dr) = (r0 + (r1 - r0) * t, r1 - r0);
                (vec3(r * c, r * s, h * t), vec3(dr * c - r * a * k * s, dr * s + r * a * k * c, h))
            })]);
        }
        _ => {
            let (a, n) = (v[2] * TAU, count(v[2].abs() * 4.0, 2.0));
            return Ok(vec![through(n, |t| (vec3(v[0] * (t - 0.5), v[1] * 0.5 * (a * t).sin(), 0.0), vec3(v[0], v[1] * 0.5 * a * (a * t).cos(), 0.0)))]);
        }
    }
    Ok(p.finish())
}
/// `n` Bezier pieces that follow a function giving position and derivative for t in 0..1.
fn through(n: usize, f: impl Fn(f32) -> (Vec3, Vec3)) -> Spline {
    let points = (0..=n)
        .map(|i| {
            let (co, d) = f(i as f32 / n as f32);
            let d = d / (3 * n) as f32;
            CurvePoint { co, handle_left: co - d, handle_right: co + d, handle_left_type: HandleType::Aligned, handle_right_type: HandleType::Aligned, ..Default::default() }
        })
        .collect();
    Spline { points, ..Default::default() }
}

/// Draws Bezier splines in the XY plane like a pen on paper.
#[derive(Default)]
pub(crate) struct Pen {
    done: Vec<Spline>,
    now: Vec<CurvePoint>,
}
impl Pen {
    pub fn at(&self) -> Vec2 {
        self.now.last().map_or(Vec2::ZERO, |p| p.co.truncate())
    }
    fn put(&mut self) {
        let points = std::mem::take(&mut self.now);
        if points.len() > 1 {
            self.done.push(Spline { points, ..Default::default() });
        }
    }
    pub fn move_to(&mut self, p: Vec2) {
        self.put();
        self.now.push(node(p));
    }
    pub fn line_to(&mut self, p: Vec2) {
        let Some(last) = self.now.last_mut() else { return self.now.push(node(p)) };
        let q = p.extend(0.0);
        last.handle_right_type = HandleType::Vector;
        last.handle_right = last.co.lerp(q, 1.0 / 3.0);
        let handle_left = q.lerp(last.co, 1.0 / 3.0);
        self.now.push(CurvePoint { handle_left_type: HandleType::Vector, handle_left, ..node(p) });
    }
    pub fn cubic_to(&mut self, a: Vec2, b: Vec2, p: Vec2) {
        if let Some(last) = self.now.last_mut() {
            (last.handle_right_type, last.handle_right) = (HandleType::Free, a.extend(0.0));
        }
        self.now.push(CurvePoint { handle_left: b.extend(0.0), ..node(p) });
    }
    /// Go on along an ellipse, from angle `start` for `by` radians. The pen must already be there.
    pub fn arc(&mut self, c: Vec2, r: Vec2, start: f32, by: f32) {
        let by = by.clamp(-100.0 * TAU, 100.0 * TAU);
        let n = (by.abs() / FRAC_PI_2 - 1e-4).ceil().max(1.0);
        let step = by / n;
        let k = (step * 0.25).tan() * 4.0 / 3.0;
        let on = |a: f32| (c + r * vec2(a.cos(), a.sin()), r * vec2(-a.sin(), a.cos()) * k);
        for i in 0..n as usize {
            let (a, b) = (on(start + step * i as f32), on(start + step * (i + 1) as f32));
            self.cubic_to(a.0 + a.1, b.0 - b.1, b.0);
        }
    }
    pub fn ellipse(&mut self, c: Vec2, r: Vec2) {
        self.move_to(c + vec2(r.x, 0.0));
        self.arc(c, r, 0.0, TAU);
        self.close();
    }
    pub fn rectangle(&mut self, min: Vec2, size: Vec2, corner: Vec2) {
        let r = corner.abs().min(size.abs() * 0.5);
        let max = min + size;
        if r.min_element() <= 0.0 {
            return self.lines(&[min, vec2(max.x, min.y), max, vec2(min.x, max.y)], true);
        }
        self.move_to(vec2(min.x + r.x, min.y));
        for (i, c) in [vec2(max.x - r.x, min.y + r.y), max - r, vec2(min.x + r.x, max.y - r.y), min + r].into_iter().enumerate() {
            let a = (i as f32 - 1.0) * FRAC_PI_2;
            let start = c + r * vec2(a.cos(), a.sin());
            if start.distance(self.at()) > size.abs().max_element() * 1e-6 {
                self.line_to(start);
            }
            self.arc(c, r, a, FRAC_PI_2);
        }
        self.close();
    }
    pub fn lines(&mut self, p: &[Vec2], closed: bool) {
        self.move_to(p[0]);
        p[1..].iter().for_each(|p| self.line_to(*p));
        if closed {
            self.close();
        }
    }
    /// Join the end to the beginning. The pen stays at the beginning.
    pub fn close(&mut self) {
        let Some(first) = self.now.first().cloned() else { return };
        let n = self.now.len();
        let size = Aabb::from_points(&self.now.iter().map(|p| p.co).collect::<Vec<_>>()).size().max_element();
        if n > 2 && self.now[n - 1].co.distance(first.co) <= size * 1e-5 {
            let end = self.now.pop().unwrap();
            (self.now[0].handle_left, self.now[0].handle_left_type) = (end.handle_left, end.handle_left_type);
        } else if n > 1 {
            self.now[n - 1].handle_right_type = HandleType::Vector;
            self.now[0].handle_left_type = HandleType::Vector;
        }
        self.put();
        if let Some(s) = self.done.last_mut().filter(|_| n > 1) {
            s.use_cyclic = true;
        }
        self.now.push(node(first.co.truncate()));
    }
    pub fn finish(mut self) -> Vec<Spline> {
        self.put();
        self.done
    }
}
fn node(p: Vec2) -> CurvePoint {
    let co = p.extend(0.0);
    CurvePoint { co, handle_left: co, handle_right: co, handle_left_type: HandleType::Free, handle_right_type: HandleType::Free, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::{Path, to_mesh};
    use crate::carry::measure::*;

    fn filled(name: &str, v: Value) -> Mesh {
        let splines = shape(name, v.as_object().unwrap()).unwrap();
        let m = to_mesh(&Curve { dimensions: CurveDimensions::TwoD, splines, extrude: 0.5, resolution_u: 32, ..Default::default() }, None, None);
        m.validate().unwrap();
        m
    }
    #[test]
    fn volumes_of_closed_shapes() {
        use std::f64::consts::PI;
        for (name, v, want) in [
            ("circle", json!({"radius": 2}), 4.0 * PI),
            ("ellipse", json!({}), 0.6 * PI),
            ("ring", json!({"inner": 0.5}), 0.75 * PI),
            ("pie", json!({"angle": 270, "inner": 0.5}), 0.75 * 0.75 * PI),
            ("pie", json!({"angle": -90, "start": 20}), 0.25 * PI),
            ("rectangle", json!({"width": 3}), 3.0),
            ("rounded rectangle", json!({"corner": 0.5}), 1.0 + PI * 0.25),
            ("square", json!({}), 4.0),
            ("polygon", json!({}), 1.5 * 3f64.sqrt()),
            ("star", json!({"points": 2, "inner": 1.0}), 2.0),
            ("arrow", json!({}), 1.3 * 0.4 + 0.35),
        ] {
            let m = filled(name, v);
            assert_close(volume(&m), want, want * 2e-3, name);
            assert_eq!(open_edges(&m), 0, "{name}");
        }
        for name in ["gear", "heart"] {
            assert!(volume(&filled(name, json!({}))) > 1.0, "{name}");
        }
    }
    #[test]
    fn lines_in_space() {
        let length = |name: &str, v: Value| Path::of(&Curve { splines: shape(name, v.as_object().unwrap()).unwrap(), resolution_u: 32, ..Default::default() }, 0).length() as f64;
        let turn = std::f64::consts::TAU;
        assert_close(length("helix", json!({"turns": 3, "height": 1.5})), 3.0 * (turn * turn + 0.25).sqrt(), 5e-3, "helix");
        assert_close(length("arc", json!({"angle": 180})), turn / 2.0, 2e-3, "arc");
        assert_close(length("spiral", json!({"turns": 1, "start_radius": 1, "end_radius": 1})), turn, 5e-3, "spiral");
        assert_close(length("line", json!({"length": 5})), 5.0, 1e-5, "line");
        assert!(length("wave", json!({})) > 4.0);
    }
    #[test]
    fn mistakes_are_explained() {
        assert!(shape("hart", &Default::default()).unwrap_err().to_string().contains("heart"));
        let e = shape("star", json!({"point": 5}).as_object().unwrap()).unwrap_err().to_string();
        assert!(e.contains("points"), "{e}");
        for (name, known) in shapes() {
            for (k, _) in *known {
                for x in [0.0, -1.0, 1e5] {
                    let c = Curve { dimensions: CurveDimensions::TwoD, splines: shape(name, json!({ *k: x }).as_object().unwrap()).unwrap(), resolution_u: 2, ..Default::default() };
                    to_mesh(&c, None, None).validate().unwrap();
                }
            }
        }
    }
}
