//! Property paths, Blender style: `location`, `modifiers["Subdivision"].levels`,
//! `node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value`,
//! `pose.bones["Arm"].rotation_quaternion`, `shape_keys["Smile"]`, `["my_custom_prop"]`.
//!
//! A path is resolved against the JSON form of a datablock, so every field that is saved in files can
//! be read, set, keyed and driven without extra code. Transforms, bones and shape keys skip JSON:
//! those are what animation touches every frame.

use crate::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Name(String),
    Key(String),
    Index(usize),
}

/// Split a path into segments.
pub fn parse_path(path: &str) -> Result<Vec<Seg>> {
    let mut out = vec![];
    let b = path.as_bytes();
    let bad = |why: &str| Error::invalid(format!("bad property path `{path}`: {why}"));
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'.' => i += 1,
            b'[' => {
                i += 1;
                let quote = *b.get(i).ok_or_else(|| bad("ends after ["))?;
                if quote == b'"' || quote == b'\'' {
                    let mut s = Vec::new();
                    i += 1;
                    loop {
                        match b.get(i) {
                            None => return Err(bad("missing closing quote")),
                            Some(b'\\') if i + 1 < b.len() => {
                                s.push(b[i + 1]);
                                i += 2;
                            }
                            Some(c) if *c == quote => break,
                            Some(c) => {
                                s.push(*c);
                                i += 1;
                            }
                        }
                    }
                    out.push(Seg::Key(String::from_utf8(s).map_err(|_| bad("not text"))?));
                    i += 1;
                } else {
                    let end = path[i..].find(']').ok_or_else(|| bad("missing ]"))? + i;
                    out.push(Seg::Index(path[i..end].trim().parse().map_err(|_| bad("expected a number or a quoted name inside [ ]"))?));
                    i = end;
                }
                if b.get(i) != Some(&b']') {
                    return Err(bad("missing ]"));
                }
                i += 1;
            }
            _ => {
                let end = path[i..].find(['.', '[']).map_or(path.len(), |e| e + i);
                out.push(Seg::Name(path[i..end].into()));
                i = end;
            }
        }
    }
    if out.is_empty() { Err(bad("empty")) } else { Ok(out) }
}

/// Quote a name for use in a path: `modifiers["..."]`.
pub fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Follow `segs` into a datablock's JSON.
fn walk<'v>(root: &'v mut Value, segs: &[Seg], path: &str) -> Result<&'v mut Value> {
    let mut v = root;
    for (depth, s) in segs.iter().enumerate() {
        // `inputs["X"].default_value` and `key_blocks["X"].value`: our sockets and keys are the value itself
        if let Seg::Name(n) = s {
            if (n == "default_value" || n == "value") && !(v.is_object() && v.get(n).is_some()) {
                continue;
            }
        }
        let comp = |n: &str| match n {
            "x" | "r" => Some(0),
            "y" | "g" => Some(1),
            "z" | "b" => Some(2),
            "w" | "a" => Some(3),
            _ => None,
        };
        let missing = |v: &Value, name: &str| {
            let have: Vec<String> = match v {
                Value::Object(m) => m.keys().cloned().collect(),
                Value::Array(a) => a.iter().filter_map(|x| x.get("name").and_then(|n| n.as_str()).map(String::from)).collect(),
                _ => vec![],
            };
            Error::not_found(&format!("`{path}`: property"), name, have.iter().map(|s| &**s))
        };
        v = match s {
            // custom properties: ["name"] straight on the datablock
            Seg::Key(n) if depth == 0 => {
                if v.get("props").and_then(|p| p.get(n)).is_none() {
                    return Err(missing(v.get("props").unwrap_or(&Value::Null), n));
                }
                v.get_mut("props").unwrap().get_mut(n).unwrap()
            }
            Seg::Name(n) | Seg::Key(n) => {
                let found = match &*v {
                    Value::Object(m) => m.contains_key(n).then_some(None),
                    Value::Array(a) => match a.iter().position(|x| x.get("name").and_then(|x| x.as_str()) == Some(n)) {
                        Some(i) => Some(Some(i)),
                        None => comp(n).filter(|i| *i < a.len() && a[*i].is_number()).map(Some),
                    },
                    _ => None,
                };
                match found {
                    Some(None) => v.get_mut(n).unwrap(),
                    Some(Some(i)) => &mut v[i],
                    None => return Err(missing(v, n)),
                }
            }
            Seg::Index(i) => {
                let len = match &*v {
                    Value::Array(a) => a.len(),
                    Value::Object(m) => m.len(),
                    _ => 0,
                };
                if *i >= len {
                    return Err(Error::invalid(format!("`{path}`: index {i} out of range, there are {len}")));
                }
                match v {
                    Value::Array(a) => &mut a[*i],
                    Value::Object(m) => m.values_mut().nth(*i).unwrap(),
                    _ => unreachable!(),
                }
            }
        };
    }
    Ok(v)
}

/// Blender spells some places differently; map them to ours.
fn canonical(kind: Kind, segs: &mut Vec<Seg>) {
    let name = |s: &Seg, n: &str| matches!(s, Seg::Name(x) if x == n);
    if kind == Kind::Object {
        // data.shape_keys.key_blocks["Smile"].value
        if segs.len() >= 4 && name(&segs[0], "data") && name(&segs[1], "shape_keys") && name(&segs[2], "key_blocks") {
            segs.drain(..1);
            segs.remove(1);
        }
    }
    if kind == Kind::Scene && segs.len() >= 2 && (name(&segs[0], "view_settings") || name(&segs[0], "eevee") || name(&segs[0], "cycles")) {
        segs[0] = Seg::Name(if name(&segs[0], "view_settings") { "view" } else { "render" }.into());
    }
}

/// Where a property really lives: `data.energy` of a light object is `energy` of its light,
/// `active_material.pass_index` belongs to the material, `world.mist_start` of the scene to its world.
pub fn resolve(doc: &Doc, kind: Kind, name: &str, path: &str) -> Result<(Kind, String, String)> {
    let same = || Ok((kind, name.to_string(), path.to_string()));
    let none = |what: &str| Error::invalid(format!("{} \"{name}\" has no {what}, so `{path}` does not exist", kind.label()));
    match kind {
        Kind::Object => {
            if let Some(rest) = path.strip_prefix("data.").filter(|r| !r.starts_with("shape_keys")) {
                let o = doc.object(name)?;
                let k = match &o.data {
                    ObjectData::Empty => return Err(none("data")),
                    ObjectData::Mesh(_) => Kind::Mesh,
                    ObjectData::Curve(_) => Kind::Curve,
                    ObjectData::Font(_) => Kind::Text,
                    ObjectData::Light(_) => Kind::Light,
                    ObjectData::Camera(_) => Kind::Camera,
                    ObjectData::Armature(_) => Kind::Armature,
                };
                return Ok((k, o.data.name().unwrap().into(), rest.into()));
            }
            let (slot, rest) = if let Some(r) = path.strip_prefix("active_material.") {
                (0, r)
            } else if let Some((i, r)) = path.strip_prefix("material_slots[").and_then(|r| r.split_once("].material.")) {
                (i.parse().map_err(|_| Error::invalid(format!("`{path}`: expected material_slots[0]")))?, r)
            } else {
                return same();
            };
            let o = doc.object(name)?;
            let own = doc.mesh_of(name).map(|m| &m.materials[..]).unwrap_or(&[]);
            let m = o.material_slot(own, slot).ok_or_else(|| none("material there"))?;
            Ok((Kind::Material, m.into(), rest.into()))
        }
        Kind::Scene => match path.strip_prefix("world.") {
            Some(rest) => Ok((Kind::World, doc.scene.world.clone().ok_or_else(|| none("world"))?, rest.into())),
            None => same(),
        },
        _ => same(),
    }
}

fn is_heavy(kind: Kind) -> bool {
    matches!(kind, Kind::Mesh)
}

pub fn get(doc: &Doc, kind: Kind, name: &str, path: &str) -> Result<Value> {
    let mut segs = parse_path(path)?;
    canonical(kind, &mut segs);
    if is_heavy(kind) && matches!(&segs[0], Seg::Name(n) if matches!(&**n, "positions" | "edges" | "face_offsets" | "corner_verts" | "corner_edges")) {
        return Err(Error::invalid(format!("`{path}` holds raw geometry; use the mesh operators or `mesh.data` instead")));
    }
    let mut v = doc.to_value(kind, name)?;
    walk(&mut v, &segs, path).cloned()
}

/// [`get`] on a datablock that is already in its JSON form, for callers that read many properties.
pub fn find<'v>(root: &'v mut Value, kind: Kind, path: &str) -> Result<&'v mut Value> {
    let mut segs = parse_path(path)?;
    canonical(kind, &mut segs);
    walk(root, &segs, path)
}

/// Set a property. Colours accept "#rrggbb" and names, single numbers fill vectors, integers and
/// floats convert.
pub fn set(doc: &mut Doc, kind: Kind, name: &str, path: &str, value: Value) -> Result<()> {
    set_many(doc, kind, name, &[(path.into(), value)])
}

/// Set several properties of one datablock at once: all or nothing.
pub fn set_many(doc: &mut Doc, kind: Kind, name: &str, items: &[(String, Value)]) -> Result<()> {
    if is_heavy(kind) && items.iter().any(|(p, _)| !matches!(p.split(['.', '[']).next().unwrap_or(""), "materials" | "active_uv" | "active_color" | "vertex_groups")) {
        return Err(Error::invalid("mesh geometry is changed with the mesh operators, not by setting properties"));
    }
    let mut root = doc.to_value(kind, name)?;
    for (path, value) in items {
        let mut segs = parse_path(path)?;
        canonical(kind, &mut segs);
        // new custom properties may be created on the fly
        if let ([Seg::Key(k)], Some(Value::Object(p))) = (&segs[..], root.get_mut("props")) {
            p.insert(k.clone(), value.clone());
            continue;
        }
        let is_color = segs.iter().rev().any(|s| matches!(s, Seg::Name(n) | Seg::Key(n) if n.to_lowercase().contains("color")));
        let slot = match walk(&mut root, &segs, path) {
            Ok(s) => s,
            // maps that may gain entries: shape key values, pose bones
            Err(e) => match (&segs[..], root.is_object()) {
                ([Seg::Name(m), Seg::Key(k), ..], true) if (m == "shape_keys" || m == "expressions") && kind == Kind::Object => {
                    root[m][k] = json!(0.0);
                    walk(&mut root, &segs, path)?
                }
                ([Seg::Name(p), Seg::Name(b), Seg::Key(k), ..], true) if p == "pose" && b == "bones" && kind == Kind::Object => {
                    check_bone(doc, name, k)?;
                    root["pose"]["bones"][k] = serde_json::to_value(PoseBone::default())?;
                    walk(&mut root, &segs, path)?
                }
                _ => return Err(e),
            },
        };
        *slot = coerce(slot, value, is_color).map_err(|e| Error::invalid(format!("`{path}`: {e}")))?;
    }
    doc.set_value(kind, name, root).map_err(|e| Error::invalid(format!("{} \"{name}\": {e}", kind.label())))
}

fn check_bone(doc: &Doc, object: &str, bone: &str) -> Result<()> {
    match &doc.object(object)?.data {
        ObjectData::Armature(a) => {
            let a = doc.armature(a)?;
            if a.bones.contains_key(bone) { Ok(()) } else { Err(Error::not_found("bone", bone, a.bones.keys().map(|k| &**k))) }
        }
        _ => Err(Error::invalid(format!("\"{object}\" is not an armature, it has no bones"))),
    }
}

/// Convert `new` to the shape `old` has, where that is unambiguous.
fn coerce(old: &Value, new: &Value, is_color: bool) -> Result<Value> {
    Ok(match (old, new) {
        (Value::Array(o), Value::String(_)) if is_color && (o.len() == 3 || o.len() == 4) => {
            let c = color::parse_color(new)?;
            json!(c[..o.len()])
        }
        (Value::Null, Value::String(s)) if is_color && (s.starts_with('#') || color::parse_color(new).is_ok()) => json!(color::parse_color(new)?),
        (Value::Array(o), Value::Number(_)) if !o.is_empty() && o.iter().all(|x| x.is_number()) => {
            let mut a = vec![new.clone(); o.len()];
            if is_color && o.len() == 4 {
                a[3] = o[3].clone();
            }
            Value::Array(a)
        }
        (Value::Array(o), Value::Array(n)) if o.iter().all(|x| x.is_number()) && matches!(o.len(), 2..=4) && !n.is_empty() && n.iter().all(|x| x.is_number()) => {
            if is_color && o.len() == 4 && n.len() == 3 {
                let mut n = n.clone();
                n.push(o[3].clone());
                Value::Array(n)
            } else if is_color && o.len() == 3 && n.len() == 4 {
                Value::Array(n[..3].to_vec())
            } else if o.len() != n.len() {
                return Err(Error::invalid(format!("expected {} numbers, got {}", o.len(), n.len())));
            } else {
                new.clone()
            }
        }
        (Value::Bool(_), Value::Number(n)) => json!(n.as_f64() != Some(0.0)),
        (Value::Number(o), Value::Bool(b)) => if o.is_f64() { json!(*b as u32 as f64) } else { json!(*b as u32) },
        // integer fields refuse 3.0 otherwise
        (Value::Number(o), Value::Number(n)) if !o.is_f64() && n.is_f64() => {
            let f = n.as_f64().unwrap().round();
            if o.is_u64() && f >= 0.0 { json!(f as u64) } else { json!(f as i64) }
        }
        _ => new.clone(),
    })
}

/// The numbers behind a path of an object that is not (or no longer) the one in a [`Doc`], such as
/// an evaluated copy. `location.x` and `location[0]` give one number.
pub fn object_numbers(o: &Object, path: &str) -> Result<Vec<f32>> {
    if let Some(v) = fast_get(o, path) {
        return Ok(v);
    }
    let part = match path.rsplit_once('.') {
        Some((p, c)) if matches!(c, "x" | "y" | "z") => Some((p, c.as_bytes()[0] as usize - b'x' as usize)),
        _ => path.strip_suffix(']').and_then(|p| p.rsplit_once('[')).and_then(|(p, i)| Some((p, i.parse().ok()?))),
    };
    if let Some(v) = part.and_then(|(p, i)| fast_get(o, p)?.get(if p.ends_with("quaternion") && path.ends_with(char::is_alphabetic) { i + 1 } else { i }).copied()) {
        return Ok(vec![v]);
    }
    numbers_in(o, Kind::Object, path)
}
/// The same for any other datablock.
pub fn numbers_in<T: serde::Serialize>(t: &T, kind: Kind, path: &str) -> Result<Vec<f32>> {
    let mut segs = parse_path(path)?;
    canonical(kind, &mut segs);
    let mut v = serde_json::to_value(t)?;
    as_numbers(walk(&mut v, &segs, path)?, path)
}
fn as_numbers(v: &Value, path: &str) -> Result<Vec<f32>> {
    match v {
        Value::Bool(b) => Ok(vec![*b as u32 as f32]),
        Value::Number(n) => Ok(vec![n.as_f64().unwrap_or(0.0) as f32]),
        Value::Array(a) if !a.is_empty() && a.iter().all(|x| x.is_number()) => Ok(a.iter().map(|x| x.as_f64().unwrap() as f32).collect()),
        v => Err(Error::invalid(format!("`{path}` is {}, only numbers and vectors can be animated", kind_of(v)))),
    }
}

/// The numbers behind a path (1 for scalars, N for vectors): what can be keyed.
pub fn get_numbers(doc: &Doc, kind: Kind, name: &str, path: &str) -> Result<Vec<f32>> {
    if kind == Kind::Object {
        if let Some(v) = fast_get(doc.object(name)?, path) {
            return Ok(v);
        }
        // bones and shape keys exist even while they are at rest and not stored
        if let Ok(segs) = parse_path(path) {
            match &segs[..] {
                [Seg::Name(p), Seg::Name(b), Seg::Key(k), Seg::Name(f)] if p == "pose" && b == "bones" => {
                    check_bone(doc, name, k)?;
                    if let Some(v) = bone_get(&PoseBone::default(), f) {
                        return Ok(v);
                    }
                }
                [Seg::Name(s), Seg::Key(k), ..] if s == "shape_keys" => {
                    let have = doc.mesh_of(name).map(|m| m.shape_keys.iter().map(|k| k.name.clone()).collect::<Vec<_>>()).unwrap_or_default();
                    return if have.iter().any(|h| h == k) { Ok(vec![0.0]) } else { Err(Error::not_found("shape key", k, have.iter().map(|s| &**s))) };
                }
                [Seg::Name(s), Seg::Key(k), ..] if s == "expressions" => {
                    let ObjectData::Armature(a) = &doc.object(name)?.data else { return Err(Error::invalid(format!("\"{name}\" is not an armature, it has no expressions"))) };
                    let have = &doc.armature(a)?.expressions;
                    return if have.contains_key(k) { Ok(vec![0.0]) } else { Err(Error::not_found("expression", k, have.keys().map(|s| &**s))) };
                }
                _ => {}
            }
        }
    }
    as_numbers(&get(doc, kind, name, path)?, path)
}
fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "empty",
        Value::Bool(_) => "true/false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "a group of properties",
    }
}

// ---------------------------------------------------------------- fast paths for animation

/// One animated component to apply: path, component, value.
pub struct Set<'a> {
    pub path: &'a str,
    pub index: u32,
    pub value: f32,
}

/// Apply animated values to an object. Transforms, bones and shape keys are written directly; the
/// rest goes through one JSON round trip. Unknown paths are returned, not fatal: a file may hold
/// curves for a modifier that was since removed.
pub fn apply_object(o: &mut Object, sets: &[Set]) -> Vec<String> {
    let mut slow = vec![];
    for s in sets {
        if !fast_set(o, s.path, s.index as usize, s.value) {
            slow.push(Set { ..*s });
        }
    }
    if slow.is_empty() { vec![] } else { apply(o, Kind::Object, &slow) }
}

/// Apply animated values to any datablock through its JSON form.
pub fn apply<T: serde::Serialize + serde::de::DeserializeOwned>(t: &mut T, kind: Kind, sets: &[Set]) -> Vec<String> {
    let mut failed = vec![];
    let Ok(mut root) = serde_json::to_value(&*t) else { return vec!["cannot serialise".into()] };
    for s in sets {
        let r = parse_path(s.path).and_then(|mut segs| {
            canonical(kind, &mut segs);
            let slot = walk(&mut root, &segs, s.path)?;
            let slot = match slot {
                Value::Array(a) => a.get_mut(s.index as usize).ok_or_else(|| Error::invalid(format!("`{}` has no component {}", s.path, s.index)))?,
                v => v,
            };
            *slot = match slot {
                Value::Bool(_) => json!(s.value >= 0.5),
                Value::Number(n) if n.is_u64() => json!(s.value.round().max(0.0) as u64),
                Value::Number(n) if n.is_i64() => json!(s.value.round() as i64),
                _ => json!(s.value),
            };
            Ok(())
        });
        if let Err(e) = r {
            failed.push(e.to_string());
        }
    }
    match serde_json::from_value(root) {
        Ok(v) => *t = v,
        Err(e) => failed.push(e.to_string()),
    }
    failed
}

fn quat_set(q: &mut Quat, i: usize, v: f32) {
    match i {
        0 => q.w = v,
        1 => q.x = v,
        2 => q.y = v,
        _ => q.z = v,
    }
}
/// `pose.bones["Arm"].location` -> ("Arm", "location")
pub fn split_bone(path: &str) -> Option<(&str, &str)> {
    let r = path.strip_prefix("pose.bones[")?;
    let q = r.as_bytes().first().filter(|c| **c == b'"' || **c == b'\'')?;
    let end = r[1..].find(*q as char)? + 1;
    if r[1..end].contains('\\') {
        return None;
    }
    Some((&r[1..end], r[end + 1..].strip_prefix("].")?))
}
/// `shape_keys["Smile"]` with prefix `shape_keys` -> "Smile"
fn split_key<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let r = path.strip_prefix(prefix)?.strip_prefix("[\"")?;
    let (n, rest) = r.split_once("\"]")?;
    (matches!(rest, "" | ".value") && !n.contains('\\')).then_some(n)
}
fn fast_set(o: &mut Object, path: &str, i: usize, v: f32) -> bool {
    match path {
        "location" if i < 3 => o.location[i] = v,
        "rotation_euler" if i < 3 => o.rotation_euler[i] = v,
        "scale" if i < 3 => o.scale[i] = v,
        "rotation_quaternion" if i < 4 => quat_set(&mut o.rotation_quaternion, i, v),
        "hide_viewport" => o.hide_viewport = v >= 0.5,
        "hide_render" => o.hide_render = v >= 0.5,
        "color" if i < 4 => o.color[i] = v,
        _ => {
            if let Some((bone, field)) = split_bone(path) {
                if !matches!(field, "location" | "rotation_quaternion" | "rotation_euler" | "scale") || i > 3 {
                    return false;
                }
                if !o.pose.bones.contains_key(bone) {
                    o.pose.bones.insert(bone.into(), PoseBone::default());
                }
                let b = &mut o.pose.bones[bone];
                match field {
                    "location" => b.location[i.min(2)] = v,
                    "scale" => b.scale[i.min(2)] = v,
                    "rotation_euler" => {
                        b.rotation_euler[i.min(2)] = v;
                        if b.rotation_mode == RotationMode::Quaternion {
                            b.rotation_mode = RotationMode::Xyz;
                        }
                    }
                    _ => quat_set(&mut b.rotation_quaternion, i, v),
                }
            } else if let Some((map, k)) = split_key(path, "shape_keys").map(|k| (&mut o.shape_keys, k)).or_else(|| Some((&mut o.expressions, split_key(path, "expressions")?))) {
                match map.get_mut(k) {
                    Some(s) => *s = v,
                    None => {
                        map.insert(k.into(), v);
                    }
                }
            } else {
                return false;
            }
        }
    }
    true
}
fn wxyz(q: Quat) -> Vec<f32> {
    vec![q.w, q.x, q.y, q.z]
}
fn bone_get(b: &PoseBone, field: &str) -> Option<Vec<f32>> {
    Some(match field {
        "location" => b.location.to_array().to_vec(),
        "scale" => b.scale.to_array().to_vec(),
        "rotation_euler" => b.rotation_euler.to_array().to_vec(),
        "rotation_quaternion" => wxyz(b.rotation_quaternion),
        _ => return None,
    })
}
fn fast_get(o: &Object, path: &str) -> Option<Vec<f32>> {
    Some(match path {
        "location" => o.location.to_array().to_vec(),
        "rotation_euler" => o.rotation_euler.to_array().to_vec(),
        "scale" => o.scale.to_array().to_vec(),
        "rotation_quaternion" => wxyz(o.rotation_quaternion),
        _ => match split_bone(path) {
            Some((bone, field)) => return bone_get(o.pose.bones.get(bone)?, field),
            None => vec![*split_key(path, "shape_keys").map(|k| o.shape_keys.get(k)).or_else(|| Some(o.expressions.get(split_key(path, "expressions")?)))??],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_parse() {
        let s = parse_path("node_tree.nodes[\"A \\\"b\\\".c\"].inputs[0].default_value").unwrap();
        assert_eq!(s, [Seg::Name("node_tree".into()), Seg::Name("nodes".into()), Seg::Key("A \"b\".c".into()), Seg::Name("inputs".into()), Seg::Index(0), Seg::Name("default_value".into())]);
        for bad in ["", "a[", "a[\"b", "a[x]", "a[1"] {
            assert!(parse_path(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn get_and_set_the_blender_way() {
        let mut d = Doc::startup();
        d.object_mut("Cube").unwrap().modifiers.push(Modifier::new(ModifierKind::from_type("SUBSURF").unwrap()));
        let c = |d: &mut Doc, p: &str, v: Value| set(d, Kind::Object, "Cube", p, v);
        c(&mut d, "location", json!([1, 2, 3])).unwrap();
        c(&mut d, "location.z", json!(9)).unwrap();
        c(&mut d, "scale", json!(2)).unwrap();
        c(&mut d, "modifiers[\"Subdivision\"].levels", json!(3.0)).unwrap();
        c(&mut d, "[\"tag\"]", json!("hero")).unwrap();
        let o = d.object("Cube").unwrap();
        assert_eq!((o.location, o.scale), (vec3(1.0, 2.0, 9.0), Vec3::splat(2.0)));
        assert_eq!(get(&d, Kind::Object, "Cube", "modifiers[0].levels").unwrap(), json!(3));
        assert_eq!(o.props["tag"], "hero");
        let p = "node_tree.nodes[\"Principled BSDF\"].inputs[\"Base Color\"].default_value";
        set(&mut d, Kind::Material, "Material", p, json!("#ff0000")).unwrap();
        assert_eq!(get(&d, Kind::Material, "Material", p).unwrap(), json!([1.0, 0.0, 0.0, 1.0]));
        // Blender index style: inputs[2] is Roughness
        assert_eq!(get(&d, Kind::Material, "Material", "node_tree.nodes[\"Principled BSDF\"].inputs[2].default_value").unwrap(), json!(0.5));
        set(&mut d, Kind::Scene, "", "render.engine", json!("CYCLES")).unwrap();
        assert_eq!(d.scene.render.engine, Engine::Path);
    }
    #[test]
    fn errors_help() {
        let mut d = Doc::startup();
        let e = set(&mut d, Kind::Object, "Cube", "loction", json!([0, 0, 0])).unwrap_err().to_string();
        assert!(e.contains("did you mean \"location\""), "{e}");
        let e = set(&mut d, Kind::Object, "Cube", "location", json!([0, 0])).unwrap_err().to_string();
        assert!(e.contains("expected 3 numbers"), "{e}");
        assert!(set(&mut d, Kind::Object, "Cube", "scale", json!("big")).is_err());
        assert_eq!(d.object("Cube").unwrap().location, Vec3::ZERO);
    }
    #[test]
    fn animation_fast_and_slow_paths() {
        let mut o = Object { modifiers: vec![Modifier::new(ModifierKind::from_type("BEVEL").unwrap())], ..Default::default() };
        let failed = apply_object(&mut o, &[
            Set { path: "location", index: 1, value: 4.0 },
            Set { path: "pose.bones[\"Arm\"].rotation_quaternion", index: 0, value: 0.5 },
            Set { path: "shape_keys[\"Smile\"]", index: 0, value: 0.7 },
            Set { path: "modifiers[\"Bevel\"].width", index: 0, value: 0.3 },
            Set { path: "modifiers[\"Gone\"].width", index: 0, value: 0.3 },
        ]);
        assert_eq!(failed.len(), 1);
        assert_eq!((o.location.y, o.shape_keys["Smile"], o.pose.bones["Arm"].rotation_quaternion.w), (4.0, 0.7, 0.5));
        assert!(matches!(&o.modifiers[0].kind, ModifierKind::Bevel { width, .. } if *width == 0.3));
    }
}
