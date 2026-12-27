//! Reading SVG drawings and path strings as Bezier splines.

use super::shapes::Pen;
use genga_core::glam::{Affine2, Mat2};
use genga_core::*;
use roxmltree::Node;
use std::collections::HashMap;
use std::f32::consts::TAU;

/// One element of a drawing. Y points up, units are those of the drawing.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub splines: Vec<Spline>,
    /// linear RGB
    pub fill: Option<[f32; 3]>,
    /// overlapping outlines add up instead of cutting holes
    pub nonzero: bool,
    /// linear RGB and width of the line
    pub stroke: Option<([f32; 3], f32)>,
}

/// The `d` attribute of a path: `"M0 0 L10 0 A5 5 0 0 1 10 10 Z"`. Y points down in it and up in
/// the result.
pub fn path(d: &str) -> Result<Vec<Spline>> {
    let (mut s, bad) = parse(d);
    if let Some(at) = bad {
        let rest: String = d[at..].chars().take(20).collect();
        return Err(Error::invalid(format!("cannot read this SVG path from \"{rest}\" on (character {at})")));
    }
    transform(&mut s, Affine2::from_scale(vec2(1.0, -1.0)));
    if s.is_empty() { Err(Error::invalid("this SVG path draws nothing")) } else { Ok(s) }
}

/// Everything a simple .svg file draws, in painting order, and what was left out.
pub fn drawing(text: &str) -> Result<(Vec<Drawn>, Vec<String>)> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| Error::invalid(format!("not a readable SVG: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(Error::invalid(format!("not an SVG drawing: it starts with <{}>", root.tag_name().name())));
    }
    let mut r = Reader { ids: doc.descendants().filter_map(|n| Some((n.attribute("id")?, n))).collect(), css: css(&doc), out: vec![], notes: vec![] };
    r.walk(root, Affine2::from_scale(vec2(1.0, -1.0)), &Style { fill: Some([0.0; 3]), ..Default::default() }, 0);
    Ok((r.out, r.notes))
}

#[derive(Clone, Default)]
struct Style {
    fill: Option<[f32; 3]>,
    evenodd: bool,
    stroke: Option<[f32; 3]>,
    width: Option<f32>,
}
struct Reader<'a> {
    ids: HashMap<&'a str, Node<'a, 'a>>,
    /// selector (".name", "#id", "tag") -> declarations
    css: Vec<(String, String)>,
    out: Vec<Drawn>,
    notes: Vec<String>,
}
impl<'a> Reader<'a> {
    fn note(&mut self, s: &str) {
        if !self.notes.iter().any(|n| n == s) {
            self.notes.push(s.into());
        }
    }
    /// A property from the style attribute, the style sheet or the attribute of that name.
    fn get(&self, n: Node<'a, 'a>, key: &str) -> Option<String> {
        let within = |css: &str| css.split(';').rev().filter_map(|d| d.split_once(':')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().trim_end_matches("!important").trim().to_string());
        n.attribute("style")
            .and_then(within)
            .or_else(|| {
                let names: Vec<String> = n.attribute("id").map(|i| format!("#{i}")).into_iter().chain(n.attribute("class").unwrap_or("").split_whitespace().map(|c| format!(".{c}"))).chain([n.tag_name().name().to_string()]).collect();
                names.iter().find_map(|s| self.css.iter().rev().filter(|(k, _)| k == s).find_map(|(_, d)| within(d)))
            })
            .or_else(|| n.attribute(key).map(|v| v.trim().to_string()))
    }
    fn paint(&mut self, v: &str) -> Option<[f32; 3]> {
        if v == "none" || v == "transparent" {
            return None;
        }
        if let Some(id) = v.strip_prefix("url(").and_then(|v| v.split(')').next()) {
            // a gradient or pattern: its first colour
            let id = id.trim_matches(['"', '\'', ' ']).trim_start_matches('#');
            self.note("gradients and patterns become one colour");
            let mut n = self.ids.get(id).copied();
            for _ in 0..8 {
                let Some(g) = n else { break };
                if let Some(c) = g.descendants().find_map(|s| self.get(s, "stop-color")) {
                    return color(&c);
                }
                n = href(g).and_then(|h| self.ids.get(h).copied());
            }
            return Some([0.5; 3]);
        }
        Some(color(v).unwrap_or([0.0; 3]))
    }
    fn walk(&mut self, n: Node<'a, 'a>, at: Affine2, style: &Style, depth: u32) {
        if !n.is_element() || depth > 60 || self.out.len() > 50_000 {
            return;
        }
        let tag = n.tag_name().name();
        if matches!(tag, "defs" | "clipPath" | "mask" | "symbol" | "marker" | "pattern" | "metadata" | "style" | "title" | "desc" | "linearGradient" | "radialGradient" | "script" | "filter") {
            return;
        }
        if self.get(n, "display").is_some_and(|v| v == "none") || self.get(n, "visibility").is_some_and(|v| v == "hidden") {
            return;
        }
        let mut st = style.clone();
        if let Some(v) = self.get(n, "fill").filter(|v| v != "inherit") {
            st.fill = self.paint(&v);
        }
        if let Some(v) = self.get(n, "stroke").filter(|v| v != "inherit") {
            st.stroke = self.paint(&v);
        }
        if let Some(v) = self.get(n, "stroke-width") {
            st.width = number(&v);
        }
        if let Some(v) = self.get(n, "fill-rule") {
            st.evenodd = v == "evenodd";
        }
        let at = n.attribute("transform").map_or(at, |t| at * matrix(t));
        let f = |k: &str| n.attribute(k).and_then(number).unwrap_or(0.0);
        let mut p = Pen::default();
        match tag {
            "path" => {
                let (s, bad) = parse(n.attribute("d").unwrap_or(""));
                if bad.is_some() {
                    self.note("a damaged path was read up to its error");
                }
                return self.draw(s, at, &st);
            }
            "rect" => {
                let (rx, ry) = (n.attribute("rx").and_then(number), n.attribute("ry").and_then(number));
                let r = vec2(rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                let size = vec2(f("width"), f("height"));
                if size.min_element() > 0.0 {
                    p.rectangle(vec2(f("x"), f("y")), size, r);
                }
            }
            "circle" | "ellipse" => {
                let r = if tag == "circle" { Vec2::splat(f("r")) } else { vec2(f("rx"), f("ry")) };
                if r.min_element() > 0.0 {
                    p.ellipse(vec2(f("cx"), f("cy")), r);
                }
            }
            "line" => p.lines(&[vec2(f("x1"), f("y1")), vec2(f("x2"), f("y2"))], false),
            "polyline" | "polygon" => {
                let v = numbers(n.attribute("points").unwrap_or(""));
                let v: Vec<Vec2> = v.chunks_exact(2).map(|c| vec2(c[0], c[1])).collect();
                if v.len() > 1 {
                    p.lines(&v, tag == "polygon");
                }
            }
            "use" => {
                let Some(o) = href(n).and_then(|h| self.ids.get(h).copied()) else { return self.note("a <use> points to nothing") };
                let at = at * Affine2::from_translation(vec2(f("x"), f("y")));
                if o.tag_name().name() == "symbol" {
                    o.children().for_each(|c| self.walk(c, at, &st, depth + 1));
                } else {
                    self.walk(o, at, &st, depth + 1);
                }
                return;
            }
            "text" => return self.note("text was left out: use text.add, or turn it into paths in the drawing program"),
            "image" => return self.note("pictures inside the drawing were left out"),
            _ => return n.children().for_each(|c| self.walk(c, at, &st, depth + 1)),
        }
        self.draw(p.finish(), at, &st);
    }
    fn draw(&mut self, mut s: Vec<Spline>, at: Affine2, st: &Style) {
        transform(&mut s, at);
        let scale = at.matrix2.determinant().abs().sqrt();
        let stroke = st.stroke.map(|c| (c, st.width.unwrap_or(1.0) * scale)).filter(|s| s.1 > 0.0);
        if !s.is_empty() && (st.fill.is_some() || stroke.is_some()) {
            self.out.push(Drawn { splines: s, fill: st.fill, nonzero: !st.evenodd, stroke });
        }
    }
}
fn href<'a>(n: Node<'a, 'a>) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == "href").and_then(|a| a.value().strip_prefix('#'))
}
fn css(doc: &roxmltree::Document) -> Vec<(String, String)> {
    let mut out = vec![];
    for s in doc.descendants().filter(|n| n.tag_name().name() == "style").filter_map(|n| n.text()) {
        for rule in s.split('}') {
            if let Some((names, body)) = rule.split_once('{') {
                out.extend(names.split(',').map(|n| (n.trim().to_string(), body.to_string())));
            }
        }
    }
    out
}
/// CSS colours; the usual names in their CSS meaning, `None` when unknown.
fn color(s: &str) -> Option<[f32; 3]> {
    let s = s.trim();
    if let Some(v) = s.strip_prefix("rgb(").or(s.strip_prefix("rgba(")) {
        let part = |x: &str| if let Some(p) = x.strip_suffix('%') { p.parse::<f32>().map(|v| v * 2.55).ok() } else { x.parse().ok() };
        let v: Vec<f32> = v.trim_end_matches(')').split([',', ' ', '/']).filter(|x| !x.is_empty()).filter_map(part).collect();
        return (v.len() >= 3).then(|| [v[0], v[1], v[2]].map(|c| color::srgb_to_linear((c / 255.0).clamp(0.0, 1.0))));
    }
    let hex = match &*s.to_ascii_lowercase() {
        "currentcolor" | "black" => 0x000000,
        "red" => 0xff0000,
        "lime" => 0x00ff00,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "orange" => 0xffa500,
        "purple" => 0x800080,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        _ => return color::parse_color_str(s).ok().map(|c| [c[0], c[1], c[2]]),
    };
    Some(color::srgb8_to_linear([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]))
}
fn transform(s: &mut [Spline], m: Affine2) {
    let f = |p: Vec3| m.transform_point2(p.truncate()).extend(0.0);
    for p in s.iter_mut().flat_map(|s| &mut s.points) {
        (p.co, p.handle_left, p.handle_right) = (f(p.co), f(p.handle_left), f(p.handle_right));
    }
}
fn matrix(s: &str) -> Affine2 {
    let mut m = Affine2::IDENTITY;
    for t in s.split(')') {
        let Some((name, v)) = t.split_once('(') else { continue };
        let v = numbers(v);
        let g = |i: usize, or: f32| v.get(i).copied().unwrap_or(or);
        m *= match name.trim_matches([' ', ',', '\n', '\t', '\r']) {
            "translate" => Affine2::from_translation(vec2(g(0, 0.0), g(1, 0.0))),
            "scale" => Affine2::from_scale(vec2(g(0, 1.0), g(1, g(0, 1.0)))),
            "rotate" => {
                let c = vec2(g(1, 0.0), g(2, 0.0));
                Affine2::from_translation(c) * Affine2::from_angle(g(0, 0.0).to_radians()) * Affine2::from_translation(-c)
            }
            "skewX" => Affine2::from_mat2(Mat2::from_cols(Vec2::X, vec2(g(0, 0.0).to_radians().tan(), 1.0))),
            "skewY" => Affine2::from_mat2(Mat2::from_cols(vec2(1.0, g(0, 0.0).to_radians().tan()), Vec2::Y)),
            "matrix" if v.len() >= 6 => Affine2::from_cols_array(&[v[0], v[1], v[2], v[3], v[4], v[5]]),
            _ => Affine2::IDENTITY,
        };
    }
    m
}

// ---------------------------------------------------------------- numbers and paths

/// Reads `10`, `-.5`, `1e-3`, one after the other with or without separators.
struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}
impl Scan<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.i += 1;
        }
    }
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let start = self.i;
        let mut j = start;
        let at = |j: usize| self.s.get(j).copied().unwrap_or(0);
        if matches!(at(j), b'+' | b'-') {
            j += 1;
        }
        let mut digits = 0;
        while at(j).is_ascii_digit() {
            (j, digits) = (j + 1, digits + 1);
        }
        if at(j) == b'.' {
            j += 1;
            while at(j).is_ascii_digit() {
                (j, digits) = (j + 1, digits + 1);
            }
        }
        if digits == 0 {
            return None;
        }
        if matches!(at(j), b'e' | b'E') {
            let k = if matches!(at(j + 1), b'+' | b'-') { j + 2 } else { j + 1 };
            if at(k).is_ascii_digit() {
                j = k;
                while at(j).is_ascii_digit() {
                    j += 1;
                }
            }
        }
        let v: f32 = std::str::from_utf8(&self.s[start..j]).ok()?.parse().ok().filter(|v: &f32| v.is_finite())?;
        self.i = j;
        Some(v)
    }
    /// 0 or 1, possibly glued to what follows
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
    fn point(&mut self) -> Option<Vec2> {
        Some(vec2(self.number()?, self.number()?))
    }
}
fn number(s: &str) -> Option<f32> {
    Scan { s: s.as_bytes(), i: 0 }.number()
}
fn numbers(s: &str) -> Vec<f32> {
    let mut r = Scan { s: s.as_bytes(), i: 0 };
    std::iter::from_fn(|| r.number()).collect()
}

/// What could be read, and where reading stopped if there was a mistake.
fn parse(d: &str) -> (Vec<Spline>, Option<usize>) {
    let mut r = Scan { s: d.as_bytes(), i: 0 };
    let mut pen = Pen::default();
    let mut bad = None;
    let mut cmd = 0u8;
    // the control point before, for smooth curves
    let (mut cubic, mut quad): (Option<Vec2>, Option<Vec2>) = (None, None);
    loop {
        r.skip();
        let Some(c) = r.s.get(r.i).copied() else { break };
        let start = r.i;
        if c.is_ascii_alphabetic() {
            if cmd == 0 && !matches!(c, b'M' | b'm') {
                bad = Some(start);
                break;
            }
            cmd = c;
            r.i += 1;
        } else if cmd == 0 || matches!(cmd, b'Z' | b'z') {
            bad = Some(start);
            break;
        }
        let here = pen.at();
        let o = if cmd.is_ascii_lowercase() { here } else { Vec2::ZERO };
        let mut next = (None, None);
        let ok = (|| {
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    pen.move_to(r.point()? + o);
                    // more pairs after it are lines
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
                }
                b'L' => pen.line_to(r.point()? + o),
                b'H' => pen.line_to(vec2(r.number()? + o.x, here.y)),
                b'V' => pen.line_to(vec2(here.x, r.number()? + o.y)),
                b'C' => {
                    let (a, b, p) = (r.point()? + o, r.point()? + o, r.point()? + o);
                    pen.cubic_to(a, b, p);
                    next.0 = Some(b);
                }
                b'S' => {
                    let (b, p) = (r.point()? + o, r.point()? + o);
                    pen.cubic_to(cubic.map_or(here, |c| here * 2.0 - c), b, p);
                    next.0 = Some(b);
                }
                b'Q' | b'T' => {
                    let q = if cmd.eq_ignore_ascii_case(&b'Q') { r.point()? + o } else { quad.map_or(here, |c| here * 2.0 - c) };
                    let p = r.point()? + o;
                    pen.cubic_to(here.lerp(q, 2.0 / 3.0), p.lerp(q, 2.0 / 3.0), p);
                    next.1 = Some(q);
                }
                b'A' => {
                    let (radii, turn, large, sweep, p) = (r.point()?, r.number()?, r.flag()?, r.flag()?, r.point()? + o);
                    arc(&mut pen, here, radii.abs(), turn.to_radians(), large, sweep, p);
                }
                b'Z' => pen.close(),
                _ => return None,
            }
            Some(())
        })();
        (cubic, quad) = next;
        if ok.is_none() {
            bad = Some(start);
            break;
        }
    }
    (pen.finish(), bad)
}
/// An elliptical arc given by its end points (SVG 1.1, appendix F.6).
fn arc(pen: &mut Pen, a: Vec2, mut r: Vec2, turn: f32, large: bool, sweep: bool, b: Vec2) {
    if a == b {
        return;
    }
    if r.min_element() <= 0.0 {
        return pen.line_to(b);
    }
    let rot = Mat2::from_angle(turn);
    let h = rot.transpose() * ((a - b) * 0.5);
    let too_far = (h / r).length_squared();
    if too_far > 1.0 {
        r *= too_far.sqrt();
    }
    // on the unit circle
    let u: Vec2 = h / r;
    let k = ((1.0f32 - u.length_squared()).max(0.0) / u.length_squared().max(1e-20)).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = vec2(u.y, -u.x) * k;
    let (from, to) = (u - c, -u - c);
    let start = from.y.atan2(from.x);
    let mut by = to.y.atan2(to.x) - start;
    if sweep && by < 0.0 {
        by += TAU;
    } else if !sweep && by > 0.0 {
        by -= TAU;
    }
    let center = (a + b) * 0.5 + rot * (c * r);
    let map = |p: Vec2| center + rot * (r * p);
    let n = (by.abs() / std::f32::consts::FRAC_PI_2 - 1e-4).ceil().max(1.0);
    let step = by / n;
    let s = (step * 0.25).tan() * 4.0 / 3.0;
    let on = |i: f32| {
        let (sin, cos) = (start + step * i).sin_cos();
        (vec2(cos, sin), vec2(-sin, cos) * s)
    };
    for i in 0..n as usize {
        let (p, q) = (on(i as f32), on(i as f32 + 1.0));
        pen.cubic_to(map(p.0 + p.1), map(q.0 - q.1), if i + 1 == n as usize { b } else { map(q.0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::to_mesh;
    use crate::carry::measure::*;

    fn area(s: Vec<Spline>) -> f64 {
        let m = to_mesh(&Curve { dimensions: CurveDimensions::TwoD, splines: s, extrude: 0.5, resolution_u: 24, ..Default::default() }, None, None);
        m.validate().unwrap();
        volume(&m)
    }
    #[test]
    fn path_commands() {
        use std::f64::consts::PI;
        for (d, want) in [
            ("M0 0H10V10H0Z", 100.0),
            ("m1,1 l10,0 0,10 -10,0z m2 2v6h6V3z", 100.0 - 36.0),
            ("M-5,0A5 5 0 1 1 5 0A5 5 0 1 1-5 0Z", 25.0 * PI),
            ("M-5 0a5 5 0 0110 0z", 12.5 * PI),
            ("M0 0Q5 10 10 0Z", 100.0 / 3.0),
            ("M0 0C0 10 10 10 10 0S20-10 20 0Z", 120.0),
        ] {
            let a = area(path(d).unwrap());
            assert_close(a, want, want * 4e-3, d);
        }
        // y down becomes y up
        let s = path("M0 0L3 -4").unwrap();
        assert_eq!(s[0].points[1].co, vec3(3.0, 4.0, 0.0));
        for d in ["", "L1 1", "M0 0 L1", "M0 0 X", "M0 0 A1 1 0 2 0 1 1", "nonsense", "M0 0 LéÜ"] {
            assert!(path(d).is_err(), "{d}");
        }
    }
    #[test]
    fn files() {
        let (d, notes) = drawing(
            r##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 100 100">
            <style>.a{fill:#ff0000} .b{fill:none;stroke:rgb(0,0,255);stroke-width:2px}</style>
            <defs><rect id="r" width="10" height="10"/><linearGradient id="g"><stop offset="0" stop-color="#00ff00"/></linearGradient></defs>
            <g transform="translate(10 20) scale(2)"><rect class="a" x="0" y="0" width="10" height="5"/><circle class="b" cx="5" cy="5" r="3"/></g>
            <use xlink:href="#r" x="50" y="50" style="fill:url(#g)"/><polygon points="0,0 10,0 0,10" fill="none"/><text x="3">hi</text>
            <path d="M0 0h4v4h-4z" display="none"/></svg>"##,
        )
        .unwrap();
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].fill, Some([1.0, 0.0, 0.0]));
        assert_close(area(d[0].splines.clone()), 200.0, 1e-2, "scaled");
        let b = Aabb::from_points(&d[0].splines[0].points.iter().map(|p| p.co).collect::<Vec<_>>());
        assert_eq!((b.min, b.max), (vec3(10.0, -30.0, 0.0), vec3(30.0, -20.0, 0.0)));
        assert_eq!((d[1].fill, d[1].stroke), (None, Some(([0.0, 0.0, 1.0], 4.0))));
        assert_eq!(d[2].fill, Some([0.0, 1.0, 0.0]));
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(drawing("<html/>").is_err());
        assert!(drawing("not xml").is_err());
        assert!(drawing("<svg><use href='#a' id='a'/></svg>").unwrap().0.is_empty());
    }
}
