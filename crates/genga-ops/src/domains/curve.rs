//! Curves: pipes, cables, rails, outlines, paths, drawings.

use crate::{
    domains::{
        file::select,
        num,
        object::{Placement, place_new, point},
        places, xyz,
    },
    *,
};
use genga_core::*;
use genga_geo::curve::{Path, handles, shapes, svg};
use schemars::JsonSchema;
use serde::Deserialize;

/// Points as written by callers.
#[derive(Clone, Debug, Deserialize)]
#[serde(transparent)]
struct Points(Value);
impl JsonSchema for Points {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Points".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "array", "description": "[x, y, z] each (z may be left out), or an object's name for its middle, or {\"co\": [x, y, z], \"radius\": 0.5, \"tilt\": 90, \"left\": [..], \"right\": [..]} with a factor for the thickness, a twist in degrees and Bezier handles. A list of lists makes separate lines" })
    }
}
impl Points {
    fn read(&self, s: &mut Session) -> Result<Vec<Vec<CurvePoint>>> {
        let list = self.0.as_array().filter(|l| !l.is_empty()).ok_or_else(|| Error::invalid("\"points\" is a list like [[0, 0, 0], [1, 0, 0.5]]"))?;
        // several lines: the first entry is itself a list of points
        if list[0].as_array().is_some_and(|p| p.first().is_some_and(|x| !x.is_number())) {
            return list.iter().map(|l| l.as_array().ok_or_else(|| Error::invalid("\"points\" mixes points and lists of points"))?.iter().map(|p| one(s, p)).collect()).collect();
        }
        Ok(vec![list.iter().map(|p| one(s, p)).collect::<Result<_>>()?])
    }
}
fn place(v: &Value) -> Option<Vec3> {
    let a: Vec<f32> = v.as_array()?.iter().map(|x| x.as_f64().map(|x| x as f32)).collect::<Option<_>>()?;
    let p = match a[..] {
        [x, y] => vec3(x, y, 0.0),
        [x, y, z] => vec3(x, y, z),
        _ => return None,
    };
    p.is_finite().then_some(p)
}
fn one(s: &mut Session, v: &Value) -> Result<CurvePoint> {
    let bad = || Error::invalid(format!("not a point: {v}. Write [x, y, z] or {{\"co\": [x, y, z], \"radius\": 0.5}}"));
    match v {
        Value::Object(o) => {
            const KEYS: [&str; 6] = ["co", "radius", "tilt", "left", "right", "weight"];
            if let Some(k) = o.keys().find(|k| !KEYS.contains(&&***k)) {
                return Err(Error::not_found("point setting", k, KEYS));
            }
            let co = o.get("co").and_then(place).ok_or_else(bad)?;
            let mut p = CurvePoint { co, handle_left: co, handle_right: co, ..Default::default() };
            for (k, x) in o {
                let n = || x.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).ok_or_else(bad);
                match &**k {
                    "radius" => p.radius = n()?,
                    "tilt" => p.tilt = n()?.to_radians(),
                    "weight" => p.weight = n()?,
                    "left" => (p.handle_left, p.handle_left_type) = (place(x).ok_or_else(bad)?, HandleType::Free),
                    "right" => (p.handle_right, p.handle_right_type) = (place(x).ok_or_else(bad)?, HandleType::Free),
                    _ => {}
                }
            }
            Ok(p)
        }
        Value::String(_) => {
            let co = point(s, v, &[])?;
            Ok(CurvePoint { co, handle_left: co, handle_right: co, ..Default::default() })
        }
        _ => {
            let co = place(v).ok_or_else(bad)?;
            Ok(CurvePoint { co, handle_left: co, handle_right: co, ..Default::default() })
        }
    }
}

/// Settings shared by curve.add and curve.edit.
#[derive(Clone, Default, Deserialize, JsonSchema)]
struct Look {
    /// "bezier" (default): smooth through all points; "poly": straight pieces; "nurbs": smooth, pulled towards the points
    kind: Option<String>,
    /// join the end to the beginning
    closed: Option<bool>,
    /// metres: makes a round pipe of this radius
    radius: Option<f32>,
    /// fill the closed outline: a flat plate, or a solid with `extrude`
    fill: Option<bool>,
    /// metres to each side: height of a ribbon, or half the thickness of a filled shape
    extrude: Option<f32>,
    /// metres: rounds the rims of a filled shape or ribbon
    bevel: Option<f32>,
    /// metres: grow (or shrink) a filled shape
    offset: Option<f32>,
    /// pieces between two points (default 12)
    resolution: Option<u32>,
    /// roundness of the pipe or the rim (default 4)
    roundness: Option<u32>,
    /// curve object used as the cross-section instead of a circle: rails, mouldings, gutters
    profile: Option<String>,
    /// curve object whose height sets the thickness from start to end: horns, tails
    taper: Option<String>,
    /// 0..1: draw only from here...
    start: Option<f32>,
    /// ...to here; key it to let a line grow (data.bevel_factor_end)
    end: Option<f32>,
    /// close the ends of a pipe (default true)
    caps: Option<bool>,
}
impl Look {
    fn put(&self, s: &Session, c: &mut Curve) -> Result<()> {
        if let Some(k) = &self.kind {
            let kind = match &*k.to_lowercase() {
                "bezier" | "smooth" => SplineKind::Bezier,
                "poly" | "straight" | "line" | "linear" => SplineKind::Poly,
                "nurbs" => SplineKind::Nurbs,
                _ => return Err(Error::not_found("curve kind", k, ["bezier", "poly", "nurbs"])),
            };
            for x in c.splines.iter_mut().filter(|x| x.kind != kind) {
                (x.kind, x.order, x.use_endpoint) = (kind, 4, true);
            }
        }
        if let Some(b) = self.closed {
            c.splines.iter_mut().for_each(|s| s.use_cyclic = b);
        }
        for (name, v, to, least) in [("radius\" or \"bevel", self.radius.or(self.bevel), &mut c.bevel_depth, 0.0), ("extrude", self.extrude, &mut c.extrude, 0.0), ("offset", self.offset, &mut c.offset, f32::MIN), ("start", self.start, &mut c.bevel_factor_start, 0.0), ("end", self.end, &mut c.bevel_factor_end, 0.0)] {
            if let Some(v) = v {
                if !(v.is_finite() && v >= least) {
                    return Err(Error::invalid(format!("\"{name}\" must not be negative, got {v}")));
                }
                *to = v;
            }
        }
        if let Some(b) = self.fill {
            c.dimensions = if b { CurveDimensions::TwoD } else { CurveDimensions::ThreeD };
        }
        for (n, to) in [(&self.profile, &mut c.bevel_object), (&self.taper, &mut c.taper_object)] {
            if let Some(n) = n {
                if !matches!(s.doc.object(n)?.data, ObjectData::Curve(_)) {
                    return Err(Error::invalid(format!("\"{n}\" is not a curve; profile and taper take curve objects")));
                }
                *to = Some(n.clone());
            }
        }
        c.resolution_u = self.resolution.unwrap_or(c.resolution_u).clamp(1, 1024);
        c.bevel_resolution = self.roundness.unwrap_or(c.bevel_resolution).min(32);
        c.use_fill_caps = self.caps.unwrap_or(c.use_fill_caps);
        Ok(())
    }
}
/// Slots for a new object: an existing material, or a simple one of this colour.
pub(crate) fn paint(s: &mut Session, name: &str, material: Option<&str>, color: Option<Color>) -> Result<Vec<Option<String>>> {
    Ok(match (material, color) {
        (Some(m), _) => {
            s.doc.material(m)?;
            vec![Some(m.into())]
        }
        (None, Some(c)) => vec![Some(s.doc.add_material(name, Material::simple(c.rgb(), 0.0, 0.5)))],
        _ => vec![],
    })
}

/// Add a curve: through points, a ready-made shape, or an SVG drawing. With `radius` it is a pipe, cable or rail, closed ones without radius are flat shapes, and any curve can be a path to move along or to bend things on.
///
/// Give one of `points`, `shape` or `svg`. Points are world positions unless `location` moves the curve. Closed outlines may lie in any plane.
#[derive(Deserialize, JsonSchema)]
struct Add {
    points: Option<Points>,
    /// line, circle, ellipse, ring, arc, pie, rectangle, polygon, star, gear, heart, arrow, spiral, helix, wave
    shape: Option<String>,
    /// settings of the shape, for example {"points": 6, "inner": 0.5}; a wrong name lists them. Angles in degrees
    params: Option<serde_json::Map<String, Value>>,
    /// path of an .svg file, the text of one, or a path string such as "M0 0 L10 0 L5 8 Z". Different colours become separate objects under one empty
    svg: Option<String>,
    /// metres along the largest side of a shape or drawing; drawings are 2 m without it
    size: Option<f32>,
    #[serde(flatten)]
    look: Look,
    #[serde(flatten)]
    place: Placement,
    /// existing material to use
    material: Option<String>,
    /// make a simple material of this colour
    color: Option<Color>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    if [p.points.is_some(), p.shape.is_some(), p.svg.is_some()].iter().filter(|b| **b).count() != 1 {
        return Err(Error::invalid("give one of \"points\", \"shape\" or \"svg\""));
    }
    if p.params.is_some() && p.shape.is_none() {
        return Err(Error::invalid("\"params\" belong to a \"shape\""));
    }
    if p.look.radius.is_some() && p.look.bevel.is_some() {
        return Err(Error::invalid("use \"radius\" for a pipe or \"bevel\" for the rims of a filled shape, not both"));
    }
    if p.size.is_some_and(|x| !(x.is_finite() && x > 0.0)) {
        return Err(Error::invalid("\"size\" must be positive"));
    }
    if let Some(d) = &p.svg {
        return draw(s, d, &p);
    }
    let mut c = Curve { use_fill_caps: true, ..Default::default() };
    let mut at = p.place.clone();
    let mut label = "Curve".to_string();
    if let Some(list) = &p.points {
        if p.size.is_some() {
            return Err(Error::invalid("\"size\" goes with \"shape\" and \"svg\"; points are already in metres"));
        }
        at.location.get_or_insert(Xyz(Vec3::ZERO));
        for mut points in list.read(s)? {
            // the first point again at the end means closed
            let round = points.len() > 3 && points[0].co == points[points.len() - 1].co;
            if round {
                points.pop();
            }
            if points.len() < 2 {
                return Err(Error::invalid("a curve needs at least two points"));
            }
            c.splines.push(Spline { points, use_cyclic: round, ..Default::default() });
        }
    } else if let Some(name) = &p.shape {
        c.splines = shapes::shape(name, p.params.as_ref().unwrap_or(&Default::default()))?;
        let word = name.replace(['_', '-'], " ");
        label = word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect();
        if let Some(size) = p.size {
            let f = size / bounds(&c).size().max_element().max(1e-9);
            c.splines.iter_mut().for_each(|x| map(x, |q| q * f));
        }
    }
    p.look.put(s, &mut c)?;
    let closed = c.splines.iter().all(|x| x.use_cyclic);
    let thick = c.bevel_depth > 0.0 || c.bevel_object.is_some();
    if p.look.fill.is_none() && closed && c.bevel_object.is_none() && p.look.radius.is_none() {
        c.dimensions = CurveDimensions::TwoD;
    }
    let filled = c.dimensions == CurveDimensions::TwoD;
    if p.look.fill == Some(true) {
        c.splines.iter_mut().for_each(close);
    }
    let base = p.place.name.clone().unwrap_or(label.clone());
    c.materials = paint(s, &base, p.material.as_deref(), p.color)?;
    // flat shapes live in the XY plane of their object, so turn the object into the plane of the points
    let plane = if filled && p.points.is_some() { lay_flat(s, &mut c) } else { Affine3A::IDENTITY };
    if !filled && !thick && c.extrude == 0.0 {
        s.note("this curve is only a path: it shows nothing in a render until it gets \"radius\" or \"extrude\"");
    }
    let length: f32 = (0..c.splines.len()).map(|i| Path::of(&c, i).length()).sum();
    let d = s.doc.add_curve(&base, c);
    let n = place_new(s, ObjectData::Curve(d), &label, &at)?;
    if plane != Affine3A::IDENTITY {
        let w = s.matrix_world(&n)?;
        s.set_matrix_world(&n, w * plane)?;
    }
    let mut v = places(s, &[n]);
    v["length"] = num(length);
    Ok(v)
}
fn map(s: &mut Spline, f: impl Fn(Vec3) -> Vec3) {
    for p in &mut s.points {
        (p.co, p.handle_left, p.handle_right) = (f(p.co), f(p.handle_left), f(p.handle_right));
    }
}
/// Join the ends by a straight line.
fn close(s: &mut Spline) {
    if !s.use_cyclic && s.points.len() > 1 {
        let last = s.points.len() - 1;
        s.points[last].handle_right_type = HandleType::Vector;
        s.points[0].handle_left_type = HandleType::Vector;
        s.use_cyclic = true;
    }
}
/// Box around the drawn line.
fn bounds(c: &Curve) -> Aabb {
    let mut b = Aabb::EMPTY;
    for i in 0..c.splines.len() {
        Path::of(c, i).points.iter().for_each(|p| b.add(*p));
    }
    if b.is_empty() { Aabb::new(Vec3::ZERO, Vec3::ZERO) } else { b }
}
/// Bring the outlines into the XY plane; returns the way back.
fn lay_flat(s: &mut Session, c: &mut Curve) -> Affine3A {
    let flat = |c: &Curve| c.splines.iter().flat_map(|x| x.points.iter().map(|p| p.co)).collect::<Vec<Vec3>>();
    let p = flat(c);
    let mut n = Vec3::ZERO;
    for x in &c.splines {
        let k = x.points.len();
        let a = (0..k).fold(Vec3::ZERO, |a, i| a + (x.points[i].co - x.points[0].co).cross(x.points[(i + 1) % k].co - x.points[0].co));
        if a.length_squared() > n.length_squared() {
            n = a;
        }
    }
    let Some(mut n) = n.try_normalize() else { return Affine3A::IDENTITY };
    // seen from above, or from the front
    if n.z < -1e-4 || (n.z.abs() <= 1e-4 && (n.y > 1e-4 || (n.y.abs() <= 1e-4 && n.x < 0.0))) {
        n = -n;
    }
    let up = (Vec3::Z - n * n.z).try_normalize().filter(|_| n.z < 0.9999).unwrap_or(Vec3::Y);
    let up = (up - n * up.dot(n)).normalize();
    let mid = p.iter().map(|p| p.dot(n)).sum::<f32>() / p.len() as f32;
    let off = p.iter().map(|p| (p.dot(n) - mid).abs()).fold(0.0, f32::max);
    if off > Aabb::from_points(&p).size().max_element() * 1e-3 {
        s.note(format!("the points do not lie in one plane (up to {} m off); the filled shape is flat", num(off)));
    }
    let to = Affine3A::from_mat3_translation(Mat3::from_cols(up.cross(n), up, n), n * mid);
    let back = to.inverse();
    c.splines.iter_mut().for_each(|x| map(x, |q| back.transform_point3(q)));
    to
}

/// One colour of a drawing.
struct Layer {
    color: [f32; 3],
    /// `None` = filled
    width: Option<f32>,
    splines: Vec<Spline>,
    boxes: Vec<Aabb>,
}
fn draw(s: &mut Session, d: &str, p: &Add) -> Result<Value> {
    let mut label = "Drawing".to_string();
    let parts = if d.trim_end().to_lowercase().ends_with(".svg") && !d.contains('<') {
        let at = s.doc.resolve_path(d.trim());
        let text = std::fs::read_to_string(&at).map_err(|e| Error::io(&at, e))?;
        label = at.file_stem().map_or(label, |f| f.to_string_lossy().into());
        svg::drawing(&text)?
    } else if d.contains('<') {
        svg::drawing(d)?
    } else {
        (vec![svg::Drawn { splines: svg::path(d)?, fill: Some([0.0; 3]), ..Default::default() }], vec![])
    };
    parts.1.iter().for_each(|n| s.note(n.clone()));
    let own_color = p.material.is_none() && p.color.is_none();
    let mut layers: Vec<Layer> = vec![];
    let mut all = Aabb::EMPTY;
    for x in parts.0 {
        let c = Curve { splines: x.splines.clone(), ..Default::default() };
        let b = bounds(&c);
        all = all.union(&b);
        let fill = x.fill.filter(|_| p.look.fill != Some(false)).map(|f| (f, None));
        let line = x.stroke.map(|(c, w)| (c, Some(w))).or(if fill.is_none() { x.fill.map(|f| (f, Some(0.0))) } else { None });
        for (color, width) in fill.into_iter().chain(line) {
            let color = if own_color { color } else { [0.0; 3] };
            let mut splines = x.splines.clone();
            if width.is_none() {
                splines.iter_mut().for_each(close);
            }
            // into an earlier layer of the same look, if nothing painted since then is in the way
            let hits = |l: &Layer| l.boxes.iter().any(|o| o.min.x < b.max.x && b.min.x < o.max.x && o.min.y < b.max.y && b.min.y < o.max.y);
            let mut home = None;
            for (i, l) in layers.iter().enumerate().rev() {
                if hits(l) {
                    break;
                }
                if l.color == color && l.width == width {
                    home = Some(i);
                }
            }
            match home {
                Some(i) => {
                    layers[i].splines.extend(splines);
                    layers[i].boxes.push(b);
                }
                None => layers.push(Layer { color, width, splines, boxes: vec![b] }),
            }
        }
    }
    if layers.is_empty() || all.size().max_element() <= 0.0 {
        return Err(Error::invalid("this SVG draws nothing that can become a curve"));
    }
    if layers.len() > 500 {
        return Err(Error::invalid(format!("this drawing needs {} separate objects; simplify it, or give one \"color\" for all of it", layers.len())));
    }
    let size = p.size.unwrap_or(2.0);
    let (f, mid) = (size / all.size().max_element(), all.center());
    let base = p.place.name.clone().unwrap_or(label);
    let given = paint(s, &base, p.material.as_deref(), p.color)?;
    let plain = layers.iter().all(|l| l.color == [0.0; 3]);
    let mut colors: Vec<([f32; 3], Vec<Option<String>>)> = vec![];
    let mut at = p.place.clone();
    at.name = Some(base.clone());
    let single = layers.len() == 1;
    let mut names = vec![];
    if !single {
        names.push(place_new(s, ObjectData::Empty, &base, &at)?);
    }
    for (i, l) in layers.into_iter().enumerate() {
        let mut c = Curve { splines: l.splines, use_fill_caps: true, dimensions: if l.width.is_none() { CurveDimensions::TwoD } else { CurveDimensions::ThreeD }, ..Default::default() };
        c.splines.iter_mut().for_each(|x| map(x, |q| (q - mid) * f));
        p.look.put(s, &mut c)?;
        if let Some(w) = l.width {
            // a line of the drawing: round, as thick as it was drawn
            c.dimensions = CurveDimensions::ThreeD;
            c.bevel_depth = p.look.radius.unwrap_or(w * f * 0.5);
        } else if p.look.radius.is_some() {
            c.dimensions = CurveDimensions::ThreeD;
        }
        c.materials = if !given.is_empty() || plain || !own_color {
            given.clone()
        } else {
            if !colors.iter().any(|x| x.0 == l.color) {
                let m = paint(s, &format!("{base} {}", super::hex(l.color)), None, Some(Color([l.color[0], l.color[1], l.color[2], 1.0])))?;
                colors.push((l.color, m));
            }
            colors.iter().find(|x| x.0 == l.color).unwrap().1.clone()
        };
        if single {
            let d = s.doc.add_curve(&base, c);
            names.push(place_new(s, ObjectData::Curve(d), &base, &at)?);
        } else {
            let d = s.doc.add_curve(&base, c);
            // later ones are painted over earlier ones
            let o = Object { parent: Some(names[0].clone()), location: Vec3::Z * (size * 0.002 * i as f32), ..Object::new(ObjectData::Curve(d)) };
            let n = s.doc.add_object(&format!("{base} {}", i + 1), o);
            if let Some(c) = &p.place.collection {
                s.sub("collection.link", json!({ "collection": c, "objects": n }))?;
            }
            names.push(n);
        }
    }
    select(s, &names[..1]);
    Ok(places(s, &names))
}

/// Change a curve: its points, thickness, filling and other settings.
#[derive(Deserialize, JsonSchema)]
struct Edit {
    /// default: the active one
    object: Option<String>,
    /// which line, when there are several (default 0)
    spline: Option<usize>,
    /// replace all points of that line (in the curve's own space)
    points: Option<Points>,
    /// more points at the end of that line
    add: Option<Points>,
    /// numbers of the points to take out
    remove: Option<Vec<usize>>,
    #[serde(flatten)]
    look: Look,
}
fn edit(s: &mut Session, p: Edit) -> Result<Value> {
    let n = curve_named(s, p.object.as_deref())?;
    let ObjectData::Curve(d) = s.doc.object(&n)?.data.clone() else { unreachable!() };
    let mut c = (**s.doc.curve(&d)?).clone();
    let i = p.spline.unwrap_or(0);
    if p.points.is_some() || p.add.is_some() || p.remove.is_some() {
        let new = p.points.as_ref().map(|x| x.read(s)).transpose()?;
        let more = p.add.as_ref().map(|x| x.read(s)).transpose()?;
        if i >= c.splines.len() && !(i == c.splines.len() && new.is_some()) {
            return Err(Error::invalid(format!("\"{n}\" has {} lines, numbered from 0", c.splines.len())));
        }
        if i == c.splines.len() {
            c.splines.push(Spline::default());
        }
        let x = &mut c.splines[i];
        if let Some(mut list) = new {
            x.points = list.swap_remove(0);
        }
        if let Some(r) = &p.remove {
            if let Some(bad) = r.iter().find(|k| **k >= x.points.len()) {
                return Err(Error::invalid(format!("there is no point {bad}: this line has {} points, numbered from 0", x.points.len())));
            }
            let mut k = 0;
            x.points.retain(|_| (!r.contains(&k), k += 1).0);
        }
        x.points.extend(more.into_iter().flatten().flatten());
        if x.points.len() < 2 {
            return Err(Error::invalid("a line needs at least two points"));
        }
    }
    p.look.put(s, &mut c)?;
    if p.look.fill == Some(true) {
        c.splines.iter_mut().for_each(close);
    }
    if c.dimensions == CurveDimensions::TwoD && c.splines.iter().flat_map(|x| &x.points).any(|p| p.co.z.abs() > 1e-5) {
        s.note("filled curves are flat: heights (z) are ignored");
    }
    *s.doc.curve_mut(&d)? = c;
    described(s, &n, None)
}
fn curve_named(s: &Session, name: Option<&str>) -> Result<String> {
    let n = s.target(name)?;
    let o = s.doc.object(&n)?;
    if !matches!(o.data, ObjectData::Curve(_)) {
        let known: Vec<&str> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Curve(_))).map(|(n, _)| &**n).take(12).collect();
        return Err(Error::invalid(format!("\"{n}\" is a {}, not a curve. {}", o.data.type_name().to_lowercase(), if known.is_empty() { "curve.add makes one".into() } else { format!("Curves here: {}", known.join(", ")) })));
    }
    Ok(n)
}
fn described(s: &mut Session, n: &str, samples: Option<usize>) -> Result<Value> {
    let ObjectData::Curve(d) = s.doc.object(n)?.data.clone() else { unreachable!() };
    let c = s.doc.curve(&d)?.clone();
    let to = s.matrix_world(n)?;
    let mut lines = vec![];
    for (i, x) in c.splines.iter().enumerate().take(20) {
        let path = Path::of(&c, i);
        let mut v = json!({ "kind": format!("{:?}", x.kind).to_lowercase(), "closed": x.use_cyclic, "length": num(path.length()), "point_count": x.points.len() });
        let few = x.points.len() <= 24;
        let hs = if x.kind == SplineKind::Bezier { handles(x) } else { vec![] };
        v[if few { "points" } else { "first_points" }] = x
            .points
            .iter()
            .enumerate()
            .take(24)
            .map(|(k, p)| {
                let own = [p.handle_left_type, p.handle_right_type].iter().any(|t| matches!(t, HandleType::Free | HandleType::Aligned));
                if p.radius == 1.0 && p.tilt == 0.0 && !own {
                    return xyz(p.co);
                }
                let mut v = json!({ "co": xyz(p.co) });
                if p.radius != 1.0 {
                    v["radius"] = num(p.radius);
                }
                if p.tilt != 0.0 {
                    v["tilt"] = num(p.tilt.to_degrees());
                }
                if own && !hs.is_empty() {
                    (v["left"], v["right"]) = (xyz(hs[k].0), xyz(hs[k].1));
                }
                v
            })
            .collect();
        if let Some(k) = samples.filter(|k| *k > 0) {
            // evenly spaced in the world
            let last = if x.use_cyclic || k == 1 { k } else { k - 1 };
            v["samples"] = (0..k.min(1000)).map(|j| { let q = path.at(j as f32 / last as f32); json!({ "at": xyz(to.transform_point3(q.0)), "direction": xyz(to.transform_vector3(q.1).normalize_or_zero()) }) }).collect();
        }
        lines.push(v);
    }
    let mut v = json!({ "object": n, "lines": lines, "filled": c.dimensions == CurveDimensions::TwoD, "resolution": c.resolution_u });
    if c.splines.len() > 20 {
        v["and_more"] = json!(c.splines.len() - 20);
    }
    let flat = c.dimensions == CurveDimensions::TwoD;
    for (k, x) in [(if flat { "bevel" } else { "radius" }, c.bevel_depth), ("extrude", c.extrude), ("offset", c.offset), ("start", c.bevel_factor_start), ("end", c.bevel_factor_end - 1.0)] {
        if x != 0.0 {
            v[k] = num(if k == "end" { c.bevel_factor_end } else { x });
        }
    }
    for (k, x) in [("profile", &c.bevel_object), ("taper", &c.taper_object)] {
        if let Some(x) = x {
            v[k] = json!(x);
        }
    }
    let b = s.bounds(n)?;
    v["size"] = xyz(b.size());
    Ok(v)
}

/// Length, points and settings of a curve; with `samples` also evenly spaced places along it in the world, to put things there.
#[derive(Deserialize, JsonSchema)]
struct Info {
    /// default: the active one
    object: Option<String>,
    /// how many places along each line
    samples: Option<usize>,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let n = curve_named(s, p.object.as_deref())?;
    described(s, &n, p.samples)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("curve.add", add);
    r.op("curve.edit", edit);
    r.op("curve.info", info).read_only();
}
