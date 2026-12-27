//! What can be animated, by the names people use: `"rotation"` in degrees instead of quaternions,
//! `"material.Roughness"` instead of a node path, `"lens"` on a camera object.

use crate::Names;
use genga_core::*;

/// How the numbers a caller gives differ from those in the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Unit {
    Plain,
    /// degrees outside, radians inside
    Degrees,
    /// Euler angles in degrees outside, a quaternion or axis and angle inside
    Turn(RotationMode),
    /// "visible" outside, "hidden" inside
    Inverted,
}

/// One animatable property of one datablock.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Channel {
    pub kind: Kind,
    pub name: String,
    /// data path, as F-curves have it
    pub path: String,
    /// only this component
    pub index: Option<u32>,
    pub unit: Unit,
}

/// Axis suffix: `location.z`, `location[2]`.
fn split_axis(path: &str) -> (&str, Option<u32>) {
    if let Some((p, a)) = path.rsplit_once('.') {
        let i = match a {
            "x" | "r" => 0,
            "y" | "g" => 1,
            "z" | "b" => 2,
            "a" => 3,
            _ => return (path, None),
        };
        return (p, Some(i));
    }
    match path.strip_suffix(']').and_then(|p| p.rsplit_once('[')).and_then(|(p, i)| Some((p, i.trim().parse().ok()?))) {
        Some((p, i)) if !p.is_empty() => (p, Some(i)),
        _ => (path, None),
    }
}

/// Transform names, for objects and bones alike.
fn transform(name: &str, mode: RotationMode) -> Option<(&'static str, Unit)> {
    Some(match name {
        "location" | "position" | "loc" => ("location", Unit::Plain),
        "scale" => ("scale", Unit::Plain),
        "rotation" | "rot" => match mode {
            RotationMode::Quaternion => ("rotation_quaternion", Unit::Turn(mode)),
            RotationMode::AxisAngle => ("rotation_axis_angle", Unit::Turn(mode)),
            _ => ("rotation_euler", Unit::Degrees),
        },
        _ => return None,
    })
}

/// The datablock behind an object that has settings of its own to animate.
fn data_of(o: &Object) -> Option<(Kind, &str)> {
    Some(match &o.data {
        ObjectData::Light(n) => (Kind::Light, n),
        ObjectData::Camera(n) => (Kind::Camera, n),
        ObjectData::Curve(n) => (Kind::Curve, n),
        ObjectData::Font(n) => (Kind::Text, n),
        _ => return None,
    })
}

/// `Base Color` = `base_color` = `basecolor`
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A node input by its name alone, looked for in the nodes nearest the output first.
fn node_input(tree: &NodeTree, name: &str) -> Option<String> {
    let want = plain(name);
    let mut order: Vec<&str> = vec![];
    let is_end = |n: &Node| n.kind.contains("Output");
    order.extend(tree.nodes.iter().filter(|(_, n)| is_end(n)).map(|(k, _)| &**k));
    let mut i = 0;
    while i < order.len() {
        let to = order[i];
        for l in tree.links.iter().filter(|l| l.to_node == to) {
            if !order.contains(&&*l.from_node) {
                order.push(&l.from_node);
            }
        }
        i += 1;
    }
    order.extend(tree.nodes.keys().map(|k| &**k).filter(|k| !order.contains(k)).collect::<Vec<_>>());
    for n in order {
        let node = tree.nodes.get(n)?;
        if is_end(node) {
            continue;
        }
        let socket = node.inputs.keys().find(|k| plain(k) == want).or_else(|| match &*want {
            "color" => node.inputs.keys().find(|k| plain(k) == "basecolor"),
            "emission" => node.inputs.keys().find(|k| plain(k) == "emissionstrength"),
            _ => None,
        });
        if let Some(s) = socket {
            return Some(format!("node_tree.nodes[{}].inputs[{}]", props::quote(n), props::quote(s)));
        }
    }
    None
}

/// The armature that carries an object's face: itself, or the one that deforms or holds it.
pub(super) fn armature_of(doc: &Doc, name: &str) -> Option<String> {
    let o = doc.objects.get(name)?;
    let is = |n: &str| matches!(doc.objects.get(n).map(|o| &o.data), Some(ObjectData::Armature(_)));
    if is(name) {
        return Some(name.into());
    }
    let by = o.modifiers.iter().find_map(|m| if let ModifierKind::Armature { object: Some(a), .. } = &m.kind { Some(a) } else { None });
    by.or(o.parent.as_ref()).filter(|a| is(a)).cloned()
}

/// Find what `path` means for a datablock. Usually one channel; `visible` is two.
pub(super) fn resolve(doc: &Doc, kind: Kind, name: &str, path: &str) -> Result<Vec<Channel>> {
    let path = path.trim();
    if path.is_empty() {
        return Err(Error::invalid("`path` is empty; use for example \"location\", \"rotation\", \"scale.z\", \"expression.happy\" or \"lens\""));
    }
    let one = |kind: Kind, name: &str, path: String, index: Option<u32>, unit: Unit| -> Result<Vec<Channel>> {
        let c = Channel { kind, name: name.into(), path, index, unit };
        let n = c.numbers(doc)?.len();
        match index {
            Some(i) if i as usize >= n => Err(Error::invalid(format!("`{}` has {n} component(s), there is no number {i}", c.path))),
            Some(_) if matches!(unit, Unit::Turn(_)) => Err(Error::invalid(format!("\"{name}\" turns with {}, which has no separate x, y, z; key \"rotation\" as a whole, or set its rotation_mode to \"XYZ\" first", if unit == Unit::Turn(RotationMode::Quaternion) { "quaternions" } else { "axis and angle" }))),
            // a component of a single number
            Some(_) if n == 1 => Ok(vec![Channel { index: None, ..c }]),
            _ => Ok(vec![c]),
        }
    };
    let (base, index) = split_axis(path);
    let node_path = |kind: Kind, name: &str, tree: &NodeTree, p: &str| -> Result<Vec<Channel>> {
        let (b, i) = split_axis(p);
        let (full, i) = match node_input(tree, p) {
            Some(f) => (f, None),
            None => (node_input(tree, b).unwrap_or_else(|| p.into()), i),
        };
        one(kind, name, full, i, Unit::Plain).map_err(|e| {
            let sockets: IndexSet<&str> = tree.nodes.values().filter(|n| !n.kind.contains("Output")).flat_map(|n| n.inputs.keys().map(|k| &**k)).collect();
            if p.contains(['.', '[']) { e } else { Error::not_found(&format!("{} input", kind.label()), p, sockets) }
        })
    };
    match kind {
        Kind::Material => return node_path(kind, name, &doc.material(name)?.node_tree, path),
        Kind::World => return node_path(kind, name, &doc.world(name)?.node_tree, path),
        Kind::Object => {}
        Kind::Light if base == "spot_angle" => return one(kind, name, "spot_size".into(), None, Unit::Degrees),
        Kind::Light if base == "sun_angle" => return one(kind, name, "angle".into(), None, Unit::Degrees),
        Kind::Camera if matches!(base, "focus_distance" | "aperture_fstop") => return one(kind, name, format!("dof.{base}"), None, Unit::Plain),
        _ => return one(kind, name, base.into(), index, Unit::Plain),
    }

    let o = doc.object(name)?;
    if let Some((p, unit)) = transform(base, o.rotation_mode) {
        return one(kind, name, p.into(), index, unit);
    }
    let bone_path = base.strip_prefix("pose.").unwrap_or(base);
    if bone_path.starts_with("bones[") || bone_path.starts_with("bone.") {
        let full = match bone_path.strip_prefix("bone.") {
            Some(r) => {
                let (b, f) = r.rsplit_once('.').ok_or_else(|| Error::invalid(format!("`{path}`: write bone.<name>.rotation, .location or .scale")))?;
                format!("pose.bones[{}].{f}", props::quote(b))
            }
            None => format!("pose.{bone_path}"),
        };
        if let Some((bone, field)) = props::split_bone(&full) {
            let mode = o.pose.bones.get(bone).map_or(RotationMode::Quaternion, |b| b.rotation_mode);
            if let Some((f, unit)) = transform(field, mode) {
                return one(kind, name, format!("pose.bones[{}].{f}", props::quote(bone)), index, unit);
            }
        }
        return one(kind, name, full, index, Unit::Plain);
    }
    let key = |prefix: &[&str]| prefix.iter().find_map(|p| path.strip_prefix(p)?.strip_prefix('.'));
    if let Some(e) = key(&["expression", "expressions"]) {
        let a = armature_of(doc, name).ok_or_else(|| Error::invalid(format!("\"{name}\" has no armature, so it has no expressions; its shape keys are \"shape.<name>\"")))?;
        return one(kind, &a, format!("expressions[{}]", props::quote(e)), None, Unit::Plain);
    }
    if let Some(k) = key(&["shape", "shape_key", "shape_keys"]) {
        return one(kind, name, format!("shape_keys[{}]", props::quote(k)), None, Unit::Plain);
    }
    if let Some(p) = path.strip_prefix("material") {
        let (slot, p) = match p.strip_prefix("s").unwrap_or(p) {
            q if q.starts_with('[') => q.find(']').map(|e| (q[1..e].trim_matches(['"', '\'']).to_string(), q[e + 1..].trim_start_matches('.'))).unwrap_or_default(),
            q => (String::new(), q.trim_start_matches('.')),
        };
        let own: Vec<Option<String>> = match &o.data {
            ObjectData::Mesh(m) => doc.mesh(m)?.materials.clone(),
            ObjectData::Curve(c) => doc.curve(c)?.materials.clone(),
            ObjectData::Font(t) => doc.text(t)?.materials.clone(),
            _ => vec![],
        };
        let used: IndexSet<&str> = (0..own.len().max(o.materials.len())).filter_map(|i| o.material_slot(&own, i)).collect();
        let m = match slot.parse::<usize>() {
            _ if slot.is_empty() => used.first().copied(),
            Ok(i) => used.get_index(i).copied(),
            Err(_) => used.get(&*slot).copied(),
        };
        let Some(m) = m else {
            return Err(if used.is_empty() { Error::invalid(format!("\"{name}\" has no material; give it one with material.add")) } else { Error::not_found("material", &slot, used) });
        };
        return node_path(Kind::Material, m, &doc.material(m)?.node_tree, p);
    }
    if matches!(path, "visible" | "hide" | "hidden") {
        let unit = if path == "visible" { Unit::Inverted } else { Unit::Plain };
        return Ok(["hide_viewport", "hide_render"].map(|p| Channel { kind, name: name.into(), path: p.into(), index: None, unit }).into());
    }
    // settings of the light, camera, curve or text come before the object's (both have a colour)
    if let Some((k, data)) = data_of(o) {
        let p = path.strip_prefix("data.").unwrap_or(path);
        if let Ok(c) = resolve(doc, k, data, p) {
            return Ok(c);
        }
    }
    one(kind, name, base.into(), index, Unit::Plain).map_err(|e| {
        let more = match data_of(o) {
            Some((Kind::Camera, _)) => "\"lens\", \"focus_distance\"",
            Some((Kind::Light, _)) => "\"energy\", \"color\"",
            _ => "\"expression.happy\", \"shape.<key>\", \"material.Roughness\", \"visible\"",
        };
        Error::invalid(format!("{e}. Common paths: \"location\", \"rotation\", \"scale\", one axis like \"location.z\", {more}"))
    })
}

impl Channel {
    fn numbers(&self, doc: &Doc) -> Result<Vec<f32>> {
        props::get_numbers(doc, self.kind, &self.name, &self.path)
    }
    /// The value in the document, all components, in the document's units.
    pub fn stored(&self, doc: &Doc) -> Result<Vec<f32>> {
        let v = self.numbers(doc)?;
        Ok(match self.index {
            Some(i) => vec![v[i as usize]],
            None => v,
        })
    }
    /// Components on the F-curves.
    pub fn components(&self, count: usize) -> Vec<u32> {
        self.index.map_or_else(|| (0..count as u32).collect(), |i| vec![i])
    }

    /// What a caller wrote -> the document's numbers. `near`: the key before, so that turns take the
    /// short way.
    pub fn parse(&self, doc: &Doc, v: &Value, near: Option<&[f32]>) -> Result<Vec<f32>> {
        let have = self.stored(doc)?;
        let label = self.label();
        let is_color = plain(&self.path).ends_with("color");
        let mut n: Vec<f32> = match v {
            Value::Bool(b) => vec![*b as u32 as f32],
            Value::Number(x) => vec![x.as_f64().unwrap_or(0.0) as f32],
            Value::Array(a) => a.iter().map(|x| x.as_f64().map(|x| x as f32).ok_or_else(|| Error::invalid(format!("`{label}`: {v} should be numbers")))).collect::<Result<_>>()?,
            Value::String(_) if is_color => color::parse_color(v)?[..have.len().min(4)].to_vec(),
            _ => return Err(Error::invalid(format!("`{label}`: cannot key {v}; give a number or a list of {}", have.len()))),
        };
        if n.iter().any(|x| !x.is_finite()) {
            return Err(Error::invalid(format!("`{label}`: {v} is not finite")));
        }
        if let (Unit::Turn(mode), true) = (self.unit, n.len() < 4) {
            let [x, y, z] = n[..] else { return Err(Error::invalid(format!("`{label}` needs [x, y, z] in degrees, or 4 numbers"))) };
            let q = euler_to_quat(vec3(x, y, z) * std::f32::consts::PI / 180.0, RotationMode::Xyz);
            return Ok(if mode == RotationMode::Quaternion {
                let q = [q.w, q.x, q.y, q.z];
                let flip = near.is_some_and(|p| p.len() == 4 && p.iter().zip(&q).map(|(a, b)| a * b).sum::<f32>() < 0.0);
                q.map(|x| if flip { -x } else { x }).to_vec()
            } else {
                let (axis, angle) = q.to_axis_angle();
                vec![angle, axis.x, axis.y, axis.z]
            });
        }
        if n.len() == 1 && have.len() > 1 && (self.path.ends_with("scale") || is_color) {
            n = vec![n[0]; have.len()];
        }
        if is_color && have.len() == 4 && n.len() == 3 {
            n.push(have[3]);
        }
        if n.len() != have.len() {
            return Err(Error::invalid(format!("`{label}` needs {} number(s), got {}", have.len(), n.len())));
        }
        // Blender's own angle properties are in radians: catch degrees before a prop spins 57 times too far
        let raw_angle = ["rotation_euler", "spot_size", "pole_angle"].iter().any(|a| self.path.ends_with(a)) && self.unit == Unit::Plain;
        if raw_angle && n.iter().any(|x| x.abs() >= 10.0 && x % 5.0 == 0.0) {
            return Err(Error::invalid(format!("`{label}` is in radians, as in Blender; {v} looks like degrees. Use \"{}\", which takes degrees", if self.path.ends_with("spot_size") { "spot_angle" } else { "rotation" })));
        }
        Ok(n.into_iter().map(|x| self.inward(x)).collect())
    }
    fn inward(&self, x: f32) -> f32 {
        match self.unit {
            Unit::Degrees => x.to_radians(),
            Unit::Inverted => 1.0 - x,
            _ => x,
        }
    }
    /// The document's numbers as the caller would write them, rounded for reading.
    pub fn show(&self, v: &[f32]) -> Vec<f32> {
        if let (Unit::Turn(mode), [a, b, c, d]) = (self.unit, v) {
            let q = if mode == RotationMode::Quaternion { Quat::from_xyzw(*b, *c, *d, *a) } else { Quat::from_axis_angle(vec3(*b, *c, *d).normalize_or(Vec3::Y), *a) };
            let e = quat_to_euler(q.normalize(), RotationMode::Xyz);
            return e.to_array().map(|x| tidy(x.to_degrees())).to_vec();
        }
        v.iter().map(|x| match self.unit { Unit::Degrees => tidy(x.to_degrees()), Unit::Inverted => 1.0 - x, _ => tidy(*x) }).collect()
    }
    /// The path as a caller would write it.
    pub fn label(&self) -> String {
        let p = match self.unit {
            Unit::Degrees if self.path == "spot_size" => "spot_angle".into(),
            Unit::Degrees if self.path == "angle" => "sun_angle".into(),
            Unit::Degrees | Unit::Turn(_) => match self.path.rsplit_once('.') {
                Some((a, _)) => format!("{a}.rotation"),
                None => "rotation".into(),
            },
            Unit::Inverted => "visible".into(),
            Unit::Plain => self.path.clone(),
        };
        match self.index {
            Some(i) => format!("{p}.{}", ["x", "y", "z", "w"].get(i as usize).unwrap_or(&"?")),
            None => p,
        }
    }
}

/// Four significant digits after the point and no "-0".
pub(super) fn tidy(x: f32) -> f32 {
    let r = (x as f64 * 1e4).round() / 1e4;
    if r == 0.0 { 0.0 } else { r as f32 }
}
/// One number stays a number, more become a list.
pub(super) fn value_of(v: &[f32]) -> Value {
    let n = |x: &f32| json!((*x as f64 * 1e4).round() / 1e4);
    if let [x] = v { n(x) } else { Value::Array(v.iter().map(n).collect()) }
}

/// A channel for each F-curve path of a datablock, in the caller's units.
pub(super) fn of_curve(kind: Kind, name: &str, path: &str) -> Channel {
    let unit = if path.ends_with("rotation_euler") {
        Unit::Degrees
    } else if path.ends_with("rotation_quaternion") {
        Unit::Turn(RotationMode::Quaternion)
    } else if path.ends_with("rotation_axis_angle") {
        Unit::Turn(RotationMode::AxisAngle)
    } else if kind == Kind::Light && matches!(path, "spot_size" | "angle") {
        Unit::Degrees
    } else {
        Unit::Plain
    };
    Channel { kind, name: name.into(), path: path.into(), index: None, unit }
}

/// Interpolation and easing by Blender's names and by everyday ones.
pub(super) fn parse_interpolation(s: &str) -> Result<(Interpolation, Easing)> {
    use {Easing::*, Interpolation::*};
    let n = s.trim().to_lowercase().replace(['-', ' '], "_");
    let (base, easing) = [("_in_out", EaseInOut), ("_in", EaseIn), ("_out", EaseOut)].iter().find_map(|(e, k)| Some((n.strip_suffix(e)?, *k))).unwrap_or((&n, Auto));
    let i = match base {
        "smooth" | "bezier" | "auto" => Bezier,
        "linear" => Linear,
        "hold" | "constant" | "step" | "stepped" => Constant,
        "ease" => return Ok((Cubic, if easing == Auto { EaseInOut } else { easing })),
        "sine" => Sine,
        "quad" | "quadratic" => Quad,
        "cubic" => Cubic,
        "quart" => Quart,
        "quint" => Quint,
        "expo" | "exponential" => Expo,
        "circ" | "circular" => Circ,
        "back" | "overshoot" => Back,
        "bounce" => Bounce,
        "elastic" | "spring" => Elastic,
        _ => return Err(Error::not_found("interpolation", s, INTERPOLATIONS.iter().copied())),
    };
    Ok((i, easing))
}
const INTERPOLATIONS: &[&str] = &["smooth", "linear", "hold", "ease_in", "ease_out", "ease_in_out", "overshoot", "bounce", "elastic", "sine", "quad", "cubic", "quart", "quint", "expo", "circ", "back", "bezier", "constant"];

/// Which datablocks a call is about: `kind` + `name` for materials, worlds..., else objects.
pub(super) fn owners(s: &crate::Session, objects: Option<&Names>, kind: Option<&str>, name: Option<&str>) -> Result<Vec<(Kind, String)>> {
    let kind = kind.map(Kind::parse).transpose()?.unwrap_or(Kind::Object);
    if kind == Kind::Object {
        let given = name.map(Names::from);
        return Ok(s.targets(objects.or(given.as_ref()))?.into_iter().map(|n| (kind, n)).collect());
    }
    if kind == Kind::Scene {
        return Ok(vec![(kind, String::new())]);
    }
    let Some(names) = name.map(Names::from).or_else(|| objects.cloned()) else {
        return Err(Error::invalid(format!("which {}? Pass \"name\"", kind.label())));
    };
    names.list().iter().map(|n| s.doc.animation(kind, n).map(|_| (kind, n.clone()))).collect()
}

/// The channels a call is about; paths that exist for some of the owners only are fine.
pub(super) fn channels(s: &crate::Session, owners: &[(Kind, String)], path: &str) -> Result<Vec<Channel>> {
    let mut out: Vec<Channel> = vec![];
    for (k, n) in owners {
        for c in resolve(&s.doc, *k, n, path)? {
            // linked data and shared armatures come up more than once
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    Ok(out)
}

/// `"location"` or `["location", "rotation"]`
#[derive(Clone, Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub(super) enum Paths {
    One(String),
    Many(Vec<String>),
}
impl Paths {
    pub fn list(&self) -> &[String] {
        match self {
            Paths::One(s) => std::slice::from_ref(s),
            Paths::Many(v) => v,
        }
    }
}
