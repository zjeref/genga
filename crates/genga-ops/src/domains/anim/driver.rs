//! Drivers: properties computed from others.

use super::channel::*;
use crate::*;
use genga_core::*;
use genga_eval::Expr;
use schemars::JsonSchema;
use serde::Deserialize;

/// Compute a property from others, every frame: a wheel that turns as far as the car drives, a lamp that is brighter when someone is near.
///
/// `path` as in anim.key. `expression` is one line of arithmetic: `+ - * / // % **`, comparisons, `a if test else b`, `sin cos sqrt min max abs floor clamp lerp smoothstep noise radians`..., `pi`, `frame` and the names in `variables`:
/// `{"x": "Car.location.x"}` reads a property, `{"d": {"distance": ["Lamp", "Hero"]}}` a distance in metres,
/// `{"a": {"angle": ["Upper", "Lower"]}}` the angle between two objects in degrees, `{"h": {"object": "Rig", "bone": "Head", "world": "location.z"}}` a place in the world after parents and constraints. Rotations are in degrees on both sides.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    objects: Option<Names>,
    path: String,
    expression: String,
    /// name in the expression -> what it reads
    #[serde(default)]
    variables: serde_json::Map<String, Value>,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn add(s: &mut Session, p: Add) -> Result<Value> {
    let who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let mut vars = vec![];
    let mut text = p.expression.trim().to_string();
    for (n, v) in &p.variables {
        if n.is_empty() || !n.chars().all(|c| c.is_alphanumeric() || c == '_') || n.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(Error::invalid(format!("variable name \"{n}\": use letters, digits and _")));
        }
        let (var, turn) = variable(&s.doc, n, v)?;
        if turn {
            text = replace_name(&text, n, &format!("degrees({n})"));
        }
        vars.push(var);
    }
    let names: Vec<&str> = vars.iter().map(|v| &*v.name).collect();
    Expr::parse(&text, &names).map_err(|e| Error::invalid(format!("`expression`: {e}")))?;
    let before = s.scene_warnings();
    let mut out = vec![];
    for c in channels(s, &who, &p.path)? {
        let n = c.stored(&s.doc)?.len();
        let expression = match c.unit {
            Unit::Degrees => format!("radians({text})"),
            Unit::Turn(_) => return Err(Error::invalid(format!("\"{}\" turns with quaternions, which an expression cannot set; change its rotation_mode to \"XYZ\" first", c.name))),
            Unit::Inverted => format!("not ({text})"),
            Unit::Plain => text.clone(),
        };
        let a = s.doc.animation_mut(c.kind, &c.name)?;
        for i in c.components(n) {
            a.drivers.retain(|d| d.data_path != c.path || d.array_index != i);
            a.drivers.push(Driver { data_path: c.path.clone(), array_index: i, expression: expression.clone(), variables: vars.clone(), mute: false });
        }
        out.push((c, n));
    }
    // say at once when it cannot work
    for w in s.scene_warnings().into_iter().filter(|w| !before.contains(w)) {
        s.note(w);
    }
    let shown = s.eval();
    let list: Vec<Value> = out.iter().map(|(c, _)| {
        let now = match c.kind {
            Kind::Object => s.range(&[&c.name], &[shown.frame]).ok().and_then(|r| props::object_numbers(&r[0][0].object, &c.path).ok()).map(|v| c.index.map_or_else(|| v.clone(), |i| v.get(i as usize).copied().into_iter().collect())),
            _ => None,
        };
        let mut v = json!({ c.kind.label(): c.name, "path": c.label() });
        if let Some(n) = now {
            v["value"] = value_of(&c.show(&n));
        }
        v
    }).collect();
    Ok(json!({ "driven": list, "expression": text }))
}

/// Replace whole words only.
fn replace_name(text: &str, name: &str, by: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        out.push_str(if word == name { by } else { &word });
        word.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

/// `"Cube.001.location.x"` -> the longest object name that fits, and the rest.
fn object_and_path<'a>(doc: &Doc, text: &'a str) -> Result<(String, &'a str)> {
    let hit = text.match_indices(['.', '[']).filter(|(i, _)| doc.objects.contains_key(&text[..*i])).map(|(i, _)| i).last();
    match hit {
        Some(i) => Ok((text[..i].into(), text[i..].trim_start_matches('.'))),
        None => Err(Error::not_found("object", text.split('.').next().unwrap_or(text), doc.objects.keys().map(|k| &**k))),
    }
}
/// One variable, and whether it is an angle in radians.
fn variable(doc: &Doc, name: &str, v: &Value) -> Result<(DriverVar, bool)> {
    let base = DriverVar { name: name.into(), id_type: "objects".into(), ..Default::default() };
    let help = || Error::invalid(format!("variable \"{name}\": expected \"Object.location.x\", {{\"distance\": [\"A\", \"B\"]}}, {{\"angle\": [\"A\", \"B\"]}} or {{\"object\": \"A\", \"world\": \"location.z\"}}"));
    let read = |kind: Kind, owner: &str, path: &str| -> Result<(DriverVar, bool)> {
        if let (Kind::Object, true) = (kind, path.starts_with("matrix_world")) {
            return Ok((DriverVar { id: owner.into(), data_path: path.into(), ..base.clone() }, false));
        }
        let c = resolve(doc, kind, owner, path)?.remove(0);
        if c.stored(doc)?.len() != 1 {
            return Err(Error::invalid(format!("variable \"{name}\": `{path}` has several numbers; name one, like \"{path}.x\"")));
        }
        let path = match c.index { Some(i) => format!("{}[{i}]", c.path), None => c.path.clone() };
        Ok((DriverVar { id_type: c.kind.plural().into(), id: c.name.clone(), data_path: path, ..base.clone() }, c.unit == Unit::Degrees))
    };
    let o = match v {
        Value::String(t) => {
            let (o, path) = object_and_path(doc, t)?;
            return read(Kind::Object, &o, path);
        }
        Value::Object(o) => o,
        _ => return Err(help()),
    };
    let text = |k: &str| o.get(k).and_then(|v| v.as_str());
    // an object, or a bone: "Rig", {"object": "Rig", "bone": "Hand.L"}, ["Rig", "Hand.L"]
    let place = |v: &Value| -> Result<(String, String)> {
        let (o, b) = match v {
            Value::String(o) => (&**o, ""),
            Value::Array(a) => (a.first().and_then(|v| v.as_str()).ok_or_else(help)?, a.get(1).and_then(|v| v.as_str()).unwrap_or("")),
            Value::Object(m) => (m.get("object").and_then(|v| v.as_str()).ok_or_else(help)?, m.get("bone").and_then(|v| v.as_str()).unwrap_or("")),
            _ => return Err(help()),
        };
        doc.object(o)?;
        let b = if b.is_empty() { String::new() } else { super::moves::bone_name(doc, o, b)? };
        Ok((o.into(), b))
    };
    for (key, kind) in [("distance", DriverVarKind::LocDiff), ("angle", DriverVarKind::RotationDiff)] {
        if let Some(two) = o.get(key) {
            let [a, b] = two.as_array().map(|a| &a[..]).ok_or_else(help)? else { return Err(help()) };
            let ((id, bone), (id2, bone2)) = (place(a)?, place(b)?);
            return Ok((DriverVar { kind, id, bone, id2, bone2, id_type: String::new(), ..base }, kind == DriverVarKind::RotationDiff));
        }
    }
    if let Some(w) = text("world").or(text("local")) {
        let (id, bone) = place(v)?;
        let (p, axis) = w.rsplit_once('.').unwrap_or((w, ""));
        let what = match (p, axis) { ("location", _) => "LOC", ("rotation", _) => "ROT", ("scale", _) => "SCALE", _ => return Err(Error::invalid(format!("variable \"{name}\": \"{w}\" should be like \"location.z\", \"rotation.x\" or \"scale.y\""))) };
        let axis = match axis { "x" | "y" | "z" => axis.to_uppercase(), "" if what == "SCALE" => "AVG".into(), _ => return Err(Error::invalid(format!("variable \"{name}\": say which axis, like \"{p}.z\""))) };
        return Ok((DriverVar { kind: DriverVarKind::Transforms, id, bone, transform_type: format!("{what}_{axis}"), space: if text("world").is_some() { Space::World } else { Space::Local }, id_type: String::new(), ..base }, what == "ROT"));
    }
    match (text("object").or(text("name")), text("path")) {
        (Some(n), Some(p)) => read(text("kind").map(Kind::parse).transpose()?.unwrap_or(Kind::Object), n, p),
        (None, Some(p)) if text("kind").is_some_and(|k| k == "scene") => read(Kind::Scene, "", p),
        _ => Err(help()),
    }
}

/// Take away drivers: those of `path`, or all of the objects. The properties stay as they are now.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    objects: Option<Names>,
    path: Option<String>,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let list: Vec<Channel> = match &p.path {
        Some(path) => channels(s, &who, path)?,
        None => who.iter().flat_map(|(k, n)| s.doc.animation(*k, n).map(|a| a.drivers.iter().map(|d| of_curve(*k, n, &d.data_path)).collect::<Vec<_>>()).unwrap_or_default()).collect(),
    };
    let frame = s.doc.scene.frame_current;
    let mut n = 0;
    for c in list {
        let gone: Vec<Driver> = s.doc.animation(c.kind, &c.name)?.drivers.iter().filter(|d| d.data_path == c.path && c.index.is_none_or(|i| i == d.array_index)).cloned().collect();
        if gone.is_empty() {
            continue;
        }
        if c.kind == Kind::Object {
            let now = props::object_numbers(&s.range(&[&c.name], &[frame])?[0][0].object, &c.path).unwrap_or_default();
            let sets: Vec<props::Set> = gone.iter().filter_map(|d| Some(props::Set { path: &d.data_path, index: d.array_index, value: *now.get(d.array_index as usize)? })).collect();
            super::keys::write(&mut s.doc, c.kind, &c.name, &sets)?;
        }
        s.doc.animation_mut(c.kind, &c.name)?.drivers.retain(|d| !gone.contains(d));
        n += gone.len();
    }
    if n == 0 {
        s.note("there were no such drivers");
    }
    Ok(json!({ "removed": n }))
}

pub(super) fn describe(d: &Driver) -> Value {
    let vars: serde_json::Map<String, Value> = d.variables.iter().map(|v| {
        let bone = |o: &str, b: &str| if b.is_empty() { o.to_string() } else { format!("{o} / {b}") };
        (v.name.clone(), json!(match v.kind {
            DriverVarKind::SingleProp => format!("{}.{}", v.id, v.data_path),
            DriverVarKind::LocDiff => format!("distance {} - {}", bone(&v.id, &v.bone), bone(&v.id2, &v.bone2)),
            DriverVarKind::RotationDiff => format!("angle {} - {}", bone(&v.id, &v.bone), bone(&v.id2, &v.bone2)),
            DriverVarKind::Transforms => format!("{} of {}", v.transform_type, bone(&v.id, &v.bone)),
        }))
    }).collect();
    let mut v = json!({ "path": d.data_path, "index": d.array_index, "expression": d.expression });
    if !vars.is_empty() {
        v["variables"] = vars.into();
    }
    v
}

pub(super) fn register(r: &mut Registry) {
    r.op("driver.add", add);
    r.op("driver.remove", remove);
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_whole_words_are_replaced() {
        assert_eq!(super::replace_name("a + aa * sin(a)", "a", "degrees(a)"), "degrees(a) + aa * sin(degrees(a))");
    }
}
