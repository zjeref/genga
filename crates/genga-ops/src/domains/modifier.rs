//! Modifiers and booleans.

use crate::{
    domains::{
        file::select,
        object::{shown, single_user},
    },
    *,
};
use genga_core::*;
use genga_geo::{Resolver, modifiers};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

type Map = serde_json::Map<String, Value>;

// ---------------------------------------------------------------- settings

/// Settings that hold radians; callers write degrees.
const ANGLES: &[(&str, &str)] = &[("BEVEL", "angle_limit"), ("DECIMATE", "angle_limit"), ("SCREW", "angle"), ("EDGE_SPLIT", "split_angle"), ("SCATTER", "random_rotation"), ("SCATTER", "random_tilt"), ("SIMPLE_DEFORM", "angle")];
fn is_angle(ty: &str, key: &str) -> bool {
    ANGLES.contains(&(ty, key))
}

/// What each type is for, with the settings that matter most.
fn about(ty: &str) -> &'static str {
    match ty {
        "SUBSURF" => "Round, smooth surface from a coarse mesh. `levels` in the viewport, `render_levels` in renders. Edges with a crease stay sharp",
        "MIRROR" => "Adds the other half: model one side of the plane through the object's origin. `use_bisect_axis` cuts away what sticks out on the wrong side",
        "ARRAY" => "Copies in a row. `relative_offset_displace` counts in sizes of the mesh ([1.1, 0, 0] = side by side with a gap); `use_constant_offset` + `constant_offset_displace` in metres; `offset_object` for turning and growing copies",
        "SOLIDIFY" => "Thickness for sheets and open surfaces. `offset` -1 grows inwards, 0 both ways, 1 outwards",
        "BEVEL" => "Rounds edges sharper than `angle_limit`. `width` in metres, `segments` for roundness, `harden_normals` for clean shading of flat faces",
        "BOOLEAN" => "Cuts with, adds or intersects another object; hide that one. For a cut at once use mesh.boolean",
        "DECIMATE" => "Fewer faces. COLLAPSE keeps `ratio` of them, UNSUBDIV undoes subdivision, DISSOLVE joins faces that are flat within `angle_limit`",
        "REMESH" => "A new, closed, even skin made of quads of `voxel_size` metres: joins parts that go through each other",
        "TRIANGULATE" => "Only triangles",
        "WELD" => "Joins vertices closer than `merge_threshold` metres",
        "WIREFRAME" => "Turns edges into bars",
        "SCREW" => "Turns an outline around an axis: vases, bowls, threads (`screw_offset`, `iterations`)",
        "SKIN" => "Limbs around the edges of a stick figure; a vertex attribute \"skin_radius\" sets the thickness. Follow it with SUBSURF",
        "BUILD" => "Faces appear one after the other from `frame_start` on, during `frame_duration` frames",
        "MASK" => "Hides vertices outside of a vertex group",
        "EDGE_SPLIT" => "Splits faces apart at sharp edges",
        "SCATTER" => "Copies of `object` (or of all objects in `collection`) over the surface: grass, trees, studs. `density` per square metre or a fixed `count`; `distance_min` keeps them apart; `align_to_normal` 0 = upright, 1 = off the surface",
        "CLAY" => "Solids that melt into each other and replace the mesh; made and changed with clay.add, clay.set and clay.remove",
        "ARMATURE" => "Bends the mesh with a skeleton by its vertex groups; armature.bind sets this up",
        "DISPLACE" => "Moves the surface by a `texture`: terrain, bumps. The mesh needs enough vertices: subdivide first. `texture` {\"type\": CLOUDS, VORONOI, MUSGRAVE, WOOD, MARBLE, STUCCI or IMAGE, \"noise_scale\", \"noise_depth\", \"image\"}",
        "SIMPLE_DEFORM" => "Twist, bend (`angle`), taper or stretch (`factor`) along `deform_axis`",
        "SMOOTH" => "Evens out bumps",
        "CAST" => "Pushes the shape towards a ball, cylinder or box",
        "WAVE" => "Ripples that run over a fine grid as time passes",
        "SHRINKWRAP" => "Lays the mesh onto the surface of `target`: labels, roads on terrain, clothes. `offset` metres above it",
        "CURVE" => "Bends the mesh along a curve object; the mesh runs along its own `deform_axis`",
        "OCEAN" => "Replaces the mesh by a patch of rolling sea; key `time` (seconds) to make it move",
        "CLOTH" => "Cloth simulation; cloth.add sets it up from presets",
        "COLLISION" => "Stops cloth and particles; see collision.add",
        _ => "",
    }
}

/// A number as people write it: 0.1, not 0.10000000149.
fn tidy(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => *v = json!(format!("{:.5e}", n.as_f64().unwrap()).parse::<f64>().unwrap() + 0.0),
        Value::Array(a) => a.iter_mut().for_each(tidy),
        Value::Object(o) => o.values_mut().for_each(tidy),
        _ => {}
    }
}
/// The settings of a modifier as callers write them.
fn settings_of(k: &ModifierKind) -> Map {
    let Ok(Value::Object(mut v)) = serde_json::to_value(k) else { return Map::new() };
    v.remove("type");
    for (key, x) in &mut v {
        if is_angle(k.type_name(), key) {
            *x = json!(x.as_f64().unwrap_or(0.0).to_degrees());
        }
        tidy(x);
    }
    v
}
/// Only what differs from the defaults.
fn special(k: &ModifierKind) -> Map {
    let base = ModifierKind::from_type(k.type_name()).map(|d| settings_of(&d)).unwrap_or_default();
    settings_of(k).into_iter().filter(|(key, v)| base.get(key) != Some(v)).collect()
}
fn is_choice(default: &Value) -> bool {
    default.as_str().is_some_and(|s| s.len() > 1 && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')) || matches!(default.as_str(), Some("X" | "Y" | "Z"))
}
/// Bring a value into the form that the data model wants, guided by the setting's default.
fn fitting(what: &str, default: &Value, now: &Value, x: &Value) -> Result<Value> {
    Ok(match (default, x) {
        (Value::Bool(_), Value::Number(n)) if n.as_f64() == Some(0.0) || n.as_f64() == Some(1.0) => json!(n.as_f64() == Some(1.0)),
        (Value::Number(d), Value::Number(n)) if !d.is_f64() && n.as_f64().is_some_and(|f| f.fract() == 0.0 && f.abs() < 1e15) => json!(n.as_f64().unwrap() as i64),
        (_, Value::String(s)) if is_choice(default) => json!(match &*s.trim().to_uppercase().replace([' ', '-'], "_") {
            "INTERSECTION" => "INTERSECT",
            "SUBTRACT" | "CUT" | "MINUS" => "DIFFERENCE",
            "ADD" | "JOIN" => "UNION",
            k => k,
        }),
        // "XY" for [true, true, false]
        (Value::Array(d), Value::String(s)) if d.len() == 3 && d[0].is_boolean() && !s.is_empty() && s.to_lowercase().chars().all(|c| "xyz".contains(c)) => json!(["x", "y", "z"].map(|a| s.to_lowercase().contains(a))),
        (Value::Array(d), Value::Array(_)) if d.len() == 3 && d[0].is_boolean() => x.clone(),
        (Value::Object(d), Value::Object(new)) => {
            let mut v = now.as_object().cloned().unwrap_or_default();
            for (k, x) in new {
                let Some(d0) = d.get(k) else { return Err(Error::not_found(&format!("{what} setting"), k, d.keys().map(|k| &**k))) };
                v.insert(k.clone(), fitting(k, d0, &v[k], x)?);
            }
            Value::Object(v)
        }
        (Value::Object(d), Value::String(s)) if d.contains_key("type") => return fitting(what, default, now, &json!({ "type": s })),
        _ => x.clone(),
    })
}
/// `now` with new settings.
fn changed(s: &mut Session, now: &ModifierKind, new: &Map) -> Result<ModifierKind> {
    let ty = now.type_name();
    let default = serde_json::to_value(ModifierKind::from_type(ty)?)?;
    let mut v = serde_json::to_value(now)?;
    for (k, x) in new {
        if k == "type" {
            if x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(ty)) {
                continue;
            }
            return Err(Error::invalid(format!("this modifier is a {ty}; add another one for {x}")));
        }
        let d = default.get(k).ok_or_else(|| Error::not_found(&format!("{ty} setting"), k, default.as_object().unwrap().keys().map(|k| &**k).filter(|k| *k != "type")))?;
        let mut x = fitting(k, d, &v[k], x)?;
        if is_angle(ty, k) {
            x = json!(x.as_f64().ok_or_else(|| Error::invalid(format!("{ty} setting \"{k}\" is an angle in degrees, not {x}")))?.to_radians());
        }
        if k == "texture" {
            if let Some(i) = x["image"].as_str().filter(|i| !s.doc.images.contains_key(*i)).map(String::from) {
                x["image"] = s.sub("image.add", json!({ "path": i }))?["name"].clone();
            }
            if !x["image"].is_null() && new["texture"].get("type").is_none() {
                x["type"] = json!("IMAGE");
            }
        }
        // one at a time, so that the message can say which one is wrong
        v[k] = x;
        if let Err(e) = serde_json::from_value::<ModifierKind>(v.clone()) {
            return Err(Error::invalid(format!("{ty} setting \"{k}\": {e}")));
        }
    }
    Ok(serde_json::from_value(v)?)
}
/// `"bevel"`, `"Subdivision Surface"`, `"twist"` -> a modifier with default settings.
fn kind_named(name: &str) -> Result<ModifierKind> {
    let key = name.trim().to_uppercase().replace([' ', '-'], "_");
    if let "TWIST" | "BEND" | "TAPER" | "STRETCH" = &*key {
        return Ok(serde_json::from_value(json!({ "type": "SIMPLE_DEFORM", "deform_method": key }))?);
    }
    let key = match &*key {
        "SUBDIVISION" | "SUBDIVISION_SURFACE" | "SUBDIVIDE" | "SUBSURFACE" => "SUBSURF",
        "SMOOTH_BY_ANGLE" | "EDGESPLIT" => "EDGE_SPLIT",
        "SIMPLEDEFORM" => "SIMPLE_DEFORM",
        "DISTRIBUTE" => "SCATTER",
        k => k,
    };
    ModifierKind::from_type(key).map_err(|_| Error::not_found("modifier type", name, ModifierKind::types().iter().map(|t| t.0)))
}
/// Do the names in the settings mean something? Warns about what is still missing.
fn check(s: &mut Session, object: &str, m: &Modifier) -> Result<()> {
    use ModifierKind::*;
    let o = s.doc.object(object)?;
    if !o.data.is_geometry() {
        return Err(Error::invalid(format!("\"{object}\" is {}, it has no geometry to modify", article(o.data.type_name()))));
    }
    for r in m.kind.object_refs() {
        let other = s.doc.object(r)?;
        if r == object {
            return Err(Error::invalid(format!("\"{object}\" cannot be used by its own {} modifier; name another object", m.kind.type_name())));
        }
        let (fits, want) = match &m.kind {
            Curve { .. } => (matches!(other.data, ObjectData::Curve(_)), "a curve"),
            Array { curve, .. } if curve.as_deref() == Some(r) => (matches!(other.data, ObjectData::Curve(_)), "a curve"),
            Armature { .. } => (matches!(other.data, ObjectData::Armature(_)), "an armature"),
            Boolean { .. } | Shrinkwrap { .. } => (other.data.is_geometry(), "an object with a surface"),
            _ => (true, ""),
        };
        if !fits {
            return Err(Error::invalid(format!("{} needs {want}, but \"{r}\" is {}", m.kind.type_name(), article(other.data.type_name()))));
        }
    }
    let group = match &m.kind {
        Solidify { vertex_group: g, .. } | Bevel { vertex_group: g, .. } | Mask { vertex_group: g, .. } | Scatter { vertex_group: g, .. } | Displace { vertex_group: g, .. } | Smooth { vertex_group: g, .. } | Wave { vertex_group: g, .. } | Shrinkwrap { vertex_group: g, .. } | Curve { vertex_group: g, .. } => &**g,
        _ => "",
    };
    if let Ok(mesh) = s.doc.mesh_of(object) {
        if !group.is_empty() && !mesh.vertex_groups.iter().any(|g| g == group) {
            return Err(Error::not_found(&format!("vertex group of \"{object}\""), group, mesh.vertex_groups.iter().map(|g| &**g)));
        }
    }
    let missing = match &m.kind {
        Boolean { object: None, .. } | Armature { object: None, .. } | Curve { object: None, .. } => Some("object"),
        Shrinkwrap { target: None, .. } => Some("target"),
        Scatter { object: None, collection: None, .. } => Some("object\" or \"collection"),
        Array { fit_type: ArrayFit::FitCurve, curve: None, .. } => Some("curve"),
        Displace { texture, .. } if texture.kind == TextureKind::Image && texture.image.is_none() => Some("texture\": {\"image\": ...} instead of \"texture"),
        Mask { vertex_group, .. } if vertex_group.is_empty() => Some("vertex_group"),
        _ => None,
    };
    if let Scatter { collection: Some(c), .. } = &m.kind {
        s.doc.collection(c)?;
    }
    if let Some(k) = missing {
        s.note(format!("{} does nothing until \"{k}\" is set", m.kind.type_name()));
    }
    Ok(())
}
fn article(ty: &str) -> String {
    let t = ty.to_lowercase();
    if t.starts_with(['a', 'e', 'i', 'o', 'u']) { format!("an {t}") } else { format!("a {t}") }
}

/// Which modifier of an object: its name, its type, or its number from the top.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(untagged)]
enum Which {
    Index(usize),
    Name(String),
}
impl JsonSchema for Which {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Which".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": ["string", "integer"], "description": "name of the modifier, its type (\"BEVEL\") or its number from the top, starting at 0" })
    }
}
fn position(s: &Session, object: &str, w: Option<&Which>) -> Result<usize> {
    let list = &s.doc.object(object)?.modifiers;
    if list.is_empty() {
        return Err(Error::invalid(format!("\"{object}\" has no modifiers")));
    }
    let all = || list.iter().map(|m| &*m.name);
    match w {
        None if list.len() == 1 => Ok(0),
        None => Err(Error::invalid(format!("\"{object}\" has several modifiers; pass \"modifier\": {}", all().collect::<Vec<_>>().join(", ")))),
        Some(Which::Index(i)) => (*i < list.len()).then_some(*i).ok_or_else(|| Error::invalid(format!("\"{object}\" has only {} modifiers, numbered from 0", list.len()))),
        Some(Which::Name(n)) => list
            .iter()
            .position(|m| m.name == *n)
            .or_else(|| {
                let same: Vec<usize> = list.iter().enumerate().filter(|(_, m)| m.name.eq_ignore_ascii_case(n) || kind_named(n).is_ok_and(|k| k.type_name() == m.kind.type_name())).map(|x| x.0).collect();
                (same.len() == 1).then(|| same[0])
            })
            .ok_or_else(|| Error::not_found(&format!("modifier of \"{object}\""), n, all())),
    }
}
/// Faces and vertices after all modifiers.
fn count(s: &mut Session, object: &str, v: &mut Value) {
    if let Some(m) = s.eval().objects.get(object).and_then(|o| o.mesh.clone()) {
        v["vertices"] = json!(m.vert_count());
        v["faces"] = json!(m.face_count());
    }
}

// ---------------------------------------------------------------- operators

/// Add a modifier: a change of shape that stays adjustable and can be removed again.
///
/// Modifiers work from top to bottom; the new one goes last unless `index` is given. `modifier.types` lists the types, `modifier.types {"type": "BEVEL"}` the settings of one.
#[derive(Deserialize, JsonSchema)]
struct Add {
    /// default: the selection
    objects: Option<Names>,
    /// SUBSURF, MIRROR, ARRAY, SOLIDIFY, BEVEL, BOOLEAN, DECIMATE, REMESH, TRIANGULATE, WELD, WIREFRAME, SCREW, SKIN, BUILD, MASK, EDGE_SPLIT, SCATTER, ARMATURE, DISPLACE, SIMPLE_DEFORM, SMOOTH, CAST, WAVE, SHRINKWRAP, CURVE, OCEAN, CLOTH, COLLISION
    #[serde(rename = "type")]
    ty: String,
    name: Option<String>,
    /// Blender's names; angles in degrees, lengths in metres. What is left out keeps its default
    settings: Option<Map>,
    /// place in the stack: 0 = first
    index: Option<usize>,
    /// bake it into the mesh at once
    #[serde(default)]
    apply: bool,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let kind = changed(s, &kind_named(&p.ty)?, &p.settings.unwrap_or_default())?;
    let names = s.targets(p.objects.as_ref())?;
    let mut done = vec![];
    for n in &names {
        let mut m = Modifier::new(kind.clone());
        let base = p.name.clone().unwrap_or(m.name);
        let o = s.doc.object(n)?;
        m.name = unique_name(&base, |x| o.modifiers.iter().any(|m| m.name == x));
        check(s, n, &m)?;
        let name = m.name.clone();
        let o = s.doc.object_mut(n)?;
        let at = p.index.unwrap_or(usize::MAX).min(o.modifiers.len());
        o.modifiers.insert(at, m);
        done.push((n.clone(), name));
    }
    let settings = special(&kind);
    let mut out = vec![];
    for (n, m) in &done {
        let mut v = json!({ "object": n, "modifier": m });
        if p.apply {
            s.sub("modifier.apply", json!({ "objects": [n], "modifier": m }))?;
            v["applied"] = json!(true);
        }
        if out.len() < 20 {
            count(s, n, &mut v);
        }
        out.push(v);
    }
    let more = out.len().saturating_sub(20);
    out.truncate(20);
    let mut v = json!({ "added": out });
    if more > 0 {
        v["and_more"] = json!(more);
    }
    if !settings.is_empty() {
        v["settings"] = Value::Object(settings);
    }
    Ok(v)
}

/// Change the settings of a modifier, its name, or whether it is switched on.
#[derive(Deserialize, JsonSchema)]
struct Set {
    /// one object or several with the same kind of modifier; default: the active one
    object: Option<Names>,
    modifier: Option<Which>,
    /// Blender's names; angles in degrees, lengths in metres
    settings: Option<Map>,
    /// new name
    name: Option<String>,
    show_viewport: Option<bool>,
    show_render: Option<bool>,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let names = match &p.object {
        Some(_) => s.targets(p.object.as_ref())?,
        None => vec![s.target(None)?],
    };
    let mut out = vec![];
    for n in &names {
        let i = position(s, n, p.modifier.as_ref())?;
        let mut m = s.doc.object(n)?.modifiers[i].clone();
        if let Some(x) = &p.settings {
            m.kind = changed(s, &m.kind, x)?;
        }
        if let Some(x) = &p.name {
            let o = s.doc.object(n)?;
            m.name = unique_name(x, |x| o.modifiers.iter().enumerate().any(|(j, m)| j != i && m.name == x));
        }
        m.show_viewport = p.show_viewport.unwrap_or(m.show_viewport);
        m.show_render = p.show_render.unwrap_or(m.show_render);
        check(s, n, &m)?;
        s.doc.object_mut(n)?.modifiers[i] = m;
        out.push(described(s, n, i)?);
    }
    Ok(if out.len() == 1 { out.pop().unwrap() } else { json!({ "changed": out }) })
}
fn described(s: &mut Session, n: &str, i: usize) -> Result<Value> {
    let m = s.doc.object(n)?.modifiers[i].clone();
    let mut v = json!({ "object": n, "modifier": m.name, "type": m.kind.type_name(), "index": i, "settings": settings_of(&m.kind) });
    if !m.show_viewport || !m.show_render {
        v["off"] = json!(if m.show_render { "in the viewport" } else if m.show_viewport { "in renders" } else { "everywhere" });
    }
    count(s, n, &mut v);
    Ok(v)
}

/// The modifiers of an object from top to bottom, with all their settings.
#[derive(Deserialize, JsonSchema)]
struct Info {
    /// default: the active one
    object: Option<String>,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let list: Vec<Value> = s
        .doc
        .object(&n)?
        .modifiers
        .iter()
        .map(|m| {
            let mut v = json!({ "name": m.name, "type": m.kind.type_name(), "settings": settings_of(&m.kind) });
            if !m.show_viewport {
                v["show_viewport"] = json!(false);
            }
            if !m.show_render {
                v["show_render"] = json!(false);
            }
            v
        })
        .collect();
    let mut v = json!({ "object": n, "modifiers": list });
    if let Ok(m) = s.doc.mesh_of(&n) {
        v["before"] = json!({ "vertices": m.vert_count(), "faces": m.face_count() });
    }
    let mut after = json!({});
    count(s, &n, &mut after);
    v["after"] = after;
    Ok(v)
}

/// Remove a modifier; the shape goes back to what it was without it.
#[derive(Deserialize, JsonSchema)]
struct Remove {
    /// default: the selection
    objects: Option<Names>,
    /// "*" removes all of them
    modifier: Option<Which>,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let mut out = vec![];
    for n in &names {
        if matches!(&p.modifier, Some(Which::Name(x)) if x == "*") {
            let gone = std::mem::take(&mut s.doc.object_mut(n)?.modifiers);
            out.extend(gone.iter().map(|m| json!([n, m.name])));
            continue;
        }
        let i = position(s, n, p.modifier.as_ref())?;
        let m = s.doc.object_mut(n)?.modifiers.remove(i);
        out.push(json!([n, m.name]));
    }
    Ok(json!({ "removed": out }))
}

/// Change the order of the modifiers.
#[derive(Deserialize, JsonSchema)]
struct Move {
    /// default: the active one
    object: Option<String>,
    modifier: Which,
    /// new number from the top (0 = first), or "first", "last", "up", "down"
    to: Value,
}
fn shift(s: &mut Session, p: Move) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let i = position(s, &n, Some(&p.modifier))?;
    let list = &mut s.doc.object_mut(&n)?.modifiers;
    let last = list.len() - 1;
    let to = match &p.to {
        Value::Number(k) if k.is_u64() => (k.as_u64().unwrap() as usize).min(last),
        Value::String(w) => match &*w.to_lowercase() {
            "first" | "top" => 0,
            "last" | "bottom" => last,
            "up" => i.saturating_sub(1),
            "down" => (i + 1).min(last),
            _ => return Err(Error::not_found("place", w, ["first", "last", "up", "down"])),
        },
        x => return Err(Error::invalid(format!("\"to\" is a number from 0 to {last}, \"first\", \"last\", \"up\" or \"down\", not {x}"))),
    };
    let m = list.remove(i);
    list.insert(to, m);
    let order: Vec<String> = list.iter().map(|m| m.name.clone()).collect();
    Ok(json!({ "object": n, "modifiers": order }))
}

/// Bake modifiers into the mesh. The shape stays as it looks now, at the current frame.
///
/// Without `modifier` the whole stack is baked. With it, that one and those above it, since they come first. SCATTER leaves real, linked objects behind. Curves and text become meshes. Shape keys are baked one by one and kept, where every one of them gives the same vertices.
#[derive(Deserialize, JsonSchema)]
struct Apply {
    /// default: the selection
    objects: Option<Names>,
    modifier: Option<Which>,
    /// bake the current look and lose the shape keys
    #[serde(default)]
    drop_shape_keys: bool,
}
fn apply(s: &mut Session, p: Apply) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let mut out = vec![];
    let explicit = p.objects.is_some() && names.len() == 1;
    for n in &names {
        let o = s.doc.object(n)?;
        if o.modifiers.is_empty() && !(explicit || p.modifier.is_some()) {
            continue;
        }
        let last = match &p.modifier {
            Some(w) => position(s, n, Some(w))?,
            None => o.modifiers.len().checked_sub(1).ok_or_else(|| Error::invalid(format!("\"{n}\" has no modifiers")))?,
        };
        out.push(bake(s, n, last, p.modifier.is_some(), p.drop_shape_keys)?);
    }
    if out.is_empty() {
        s.note("none of these objects has modifiers");
    }
    Ok(json!({ "applied": out }))
}
/// Apply the modifiers up to number `last`.
fn bake(s: &mut Session, n: &str, last: usize, named: bool, drop_keys: bool) -> Result<Value> {
    let stack = s.doc.object(n)?.modifiers.clone();
    let mut used: Vec<Modifier> = vec![];
    let mut rest: Vec<Modifier> = vec![];
    for (i, m) in stack.iter().enumerate() {
        // one that was switched off is only applied when it was asked for
        if i > last || !(m.show_viewport || (named && i == last)) {
            rest.push(m.clone());
        } else {
            used.push(Modifier { show_viewport: true, ..m.clone() });
        }
    }
    let applied: Vec<String> = used.iter().map(|m| m.name.clone()).collect();
    if named && used.len() > 1 {
        s.note(format!("\"{n}\": applied {} as well, which came before \"{}\"", applied[..used.len() - 1].iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", "), applied[used.len() - 1]));
    }
    // copies on the surface become objects, made from the shape they stand on
    let mut copies = vec![];
    for i in 0..used.len() {
        if matches!(used[i].kind, ModifierKind::Scatter { .. }) {
            s.doc.object_mut(n)?.modifiers = used[..i].to_vec();
            copies.extend(scattered(s, n, &used[i])?);
        }
    }
    s.doc.object_mut(n)?.modifiers = used;
    let (now, materials) = shown(s, n)?;
    let mut mesh = (*now).clone();
    mesh.shape_keys.clear();
    if let Some(old) = s.doc.mesh_of(n).ok().filter(|m| m.shape_keys.len() > 1 && !drop_keys).cloned() {
        mesh = with_keys(s, n, &old, &applied)?;
    }
    mesh.primitive = None;
    mesh.materials = materials;
    mesh.validate().map_err(|e| Error::other(format!("\"{n}\": {e}")))?;
    let (v, f, keys) = (mesh.vert_count(), mesh.face_count(), mesh.shape_keys.len());
    single_user(s, n)?;
    let old = s.doc.object(n)?.data.clone();
    match &old {
        ObjectData::Mesh(m) => drop(s.doc.meshes.insert(m.clone(), Arc::new(mesh))),
        other => {
            let d = s.doc.add_mesh(n, mesh);
            s.doc.object_mut(n)?.data = ObjectData::Mesh(d);
            s.doc.detach(if matches!(other, ObjectData::Curve(_)) { Kind::Curve } else { Kind::Text }, other.name().unwrap_or(""));
            s.note(format!("\"{n}\" is a mesh now"));
        }
    }
    let o = s.doc.object_mut(n)?;
    o.materials.clear();
    o.modifiers = rest;
    if keys == 0 {
        o.shape_keys.clear();
    }
    let mut r = json!({ "object": n, "modifiers": applied, "vertices": v, "faces": f });
    if keys > 0 {
        r["shape_keys"] = json!(keys);
    }
    if !copies.is_empty() {
        r["copies"] = json!(copies.len());
    }
    Ok(r)
}
/// The object's shape with each shape key alone, as the shape keys of the result.
fn with_keys(s: &mut Session, n: &str, old: &Arc<Mesh>, applied: &[String]) -> Result<Mesh> {
    let ObjectData::Mesh(data) = s.doc.object(n)?.data.clone() else { unreachable!("only meshes have shape keys") };
    let mut out: Option<Mesh> = None;
    for (i, k) in old.shape_keys.iter().enumerate() {
        // the basis is the mesh itself
        let positions = if i == 0 { old.positions.clone() } else { k.positions.clone() };
        s.doc.meshes.insert(data.clone(), Arc::new(Mesh { positions, shape_keys: vec![], corner_normals: Buf::new(), primitive: None, ..(**old).clone() }));
        let m = shown(s, n)?.0;
        let key = ShapeKey { name: k.name.clone(), positions: m.positions.clone() };
        match &mut out {
            None => out = Some(Mesh { shape_keys: vec![key], ..(*m).clone() }),
            Some(o) if o.vert_count() == m.vert_count() && o.corner_verts == m.corner_verts && o.face_offsets == m.face_offsets => o.shape_keys.push(key),
            Some(_) => {
                return Err(Error::invalid(format!(
                    "\"{n}\" has shape keys, and with \"{}\" they no longer have the same vertices, so {} cannot be applied to them. Pass \"drop_shape_keys\": true to keep only the current look, or remove the keys first",
                    k.name,
                    applied.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", ")
                )));
            }
        }
    }
    s.doc.meshes.insert(data, old.clone());
    out.ok_or_else(|| Error::other("no shape keys"))
}

/// The scene as SCATTER sees it.
struct Around {
    scene: Arc<EvalScene>,
    doc: Doc,
}
impl Resolver for Around {
    fn matrix_world(&self, o: &str) -> Option<Affine3A> {
        self.scene.objects.get(o).map(|o| o.matrix_world)
    }
    fn mesh(&self, o: &str) -> Option<Arc<Mesh>> {
        self.scene.objects.get(o)?.mesh.clone()
    }
    fn curve(&self, o: &str) -> Option<Arc<Curve>> {
        match &self.doc.objects.get(o)?.data {
            ObjectData::Curve(c) => self.doc.curves.get(c).cloned(),
            _ => None,
        }
    }
    fn skin_matrices(&self, _: &str) -> Option<Arc<IndexMap<String, Affine3A>>> {
        None
    }
    fn image(&self, n: &str) -> Option<Arc<Image>> {
        self.doc.images.get(n).cloned()
    }
    fn collection_objects(&self, n: &str) -> Vec<String> {
        self.doc.collection_objects(n)
    }
}
const MOST_COPIES: usize = 20_000;
/// Make objects of the copies on `n`, whose modifiers are those before `m`.
fn scattered(s: &mut Session, n: &str, m: &Modifier) -> Result<Vec<String>> {
    let around = Around { scene: s.eval(), doc: s.doc.clone() };
    let mesh = shown(s, n)?.0;
    let c = &s.doc.scene;
    let cx = modifiers::ModifierContext { frame: c.frame_current, fps: c.fps, render: false, matrix_world: s.matrix_world(n)?, scene: &around };
    let list = modifiers::apply(&mesh, m, &cx)?.instances;
    if list.len() > MOST_COPIES {
        return Err(Error::invalid(format!("\"{}\" makes {} copies; more than {MOST_COPIES} objects would be hard to work with. Lower its density, or leave it as a modifier", m.name, list.len())));
    }
    let homes: Vec<String> = s.doc.collections_of(n).map(String::from).collect();
    let mut by_object: IndexMap<String, Vec<Affine3A>> = IndexMap::new();
    for (o, at, _) in list {
        by_object.entry(o).or_default().push(at);
    }
    let mut out = vec![];
    for (o, places) in by_object {
        let made: Vec<String> = s.doc.duplicate(std::slice::from_ref(&o), true, places.len())?.into_iter().map(|m| m[&o].clone()).collect();
        for (c, at) in made.iter().zip(places) {
            let k = s.doc.object_mut(c)?;
            (k.parent, k.parent_bone) = (Some(n.into()), None);
            k.matrix_parent_inverse = Mat4::IDENTITY;
            (k.hide_viewport, k.hide_render) = (false, false);
            k.constraints.clear();
            k.set_matrix_basis(&Mat4::from(at));
        }
        // they belong where the surface is, not where the original is kept
        let set: IndexSet<&str> = made.iter().map(|m| &**m).collect();
        for (name, c) in &mut s.doc.collections {
            let home = homes.contains(name);
            if home || c.objects.iter().any(|x| set.contains(&**x)) {
                let c = Arc::make_mut(c);
                c.objects.retain(|x| !set.contains(&**x));
                if home {
                    c.objects.extend(made.iter().cloned());
                }
            }
        }
        out.extend(made);
    }
    Ok(out)
}

/// All modifier types and what they are for; with `type`: its settings with defaults and choices.
#[derive(Deserialize, JsonSchema)]
struct Types {
    /// for example "ARRAY"
    #[serde(rename = "type")]
    ty: Option<String>,
}
fn types(_: &mut Session, p: Types) -> Result<Value> {
    let Some(t) = p.ty else {
        return Ok(Value::Object(ModifierKind::types().iter().map(|(t, _)| (t.to_string(), json!(about(t)))).collect()));
    };
    let k = kind_named(&t)?;
    let ty = k.type_name();
    let raw = serde_json::to_value(&k)?;
    let mut choices = Map::new();
    let mut list = |key: &str, default: &Value, probe: Value| {
        if is_choice(default) {
            // the parser knows the choices
            let e = serde_json::from_value::<ModifierKind>(probe).err().map(|e| e.to_string()).unwrap_or_default();
            let names: Vec<&str> = e.split('`').skip(3).step_by(2).collect();
            choices.insert(key.into(), json!(names));
        }
    };
    for (key, d) in raw.as_object().unwrap().iter().filter(|(k, _)| *k != "type") {
        list(key, d, json!({ "type": ty, key: "?" }));
        for (sub, d) in d.as_object().into_iter().flatten() {
            list(&format!("{key}.{sub}"), d, json!({ "type": ty, key: { sub: "?" } }));
        }
    }
    let mut v = json!({ "type": ty, "about": about(ty), "settings": settings_of(&k) });
    if !choices.is_empty() {
        v["choices"] = Value::Object(choices);
    }
    let degrees: Vec<&str> = ANGLES.iter().filter(|a| a.0 == ty).map(|a| a.1).collect();
    if !degrees.is_empty() {
        v["degrees"] = json!(degrees);
    }
    Ok(v)
}

// ---------------------------------------------------------------- mesh.boolean

/// Cut, join or intersect solids at once: a window in a wall, a hole through a block, letters carved into a plate.
///
/// The cutters are removed afterwards unless `keep` is true. The object's own modifiers are applied first. For a cut that stays movable use modifier.add with type BOOLEAN.
#[derive(Deserialize, JsonSchema)]
struct Boolean {
    /// the object that is changed; default: the active one
    object: Option<String>,
    /// one or more objects to cut with, or a pattern: "Window*"
    with: Names,
    /// "difference" (default) cuts away, "union" joins, "intersect" keeps what is in both
    operation: Option<String>,
    /// keep the cutters
    #[serde(default)]
    keep: bool,
}
fn boolean(s: &mut Session, p: Boolean) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let op = match &*p.operation.as_deref().unwrap_or("difference").to_lowercase() {
        "difference" | "subtract" | "cut" | "minus" => BooleanOp::Difference,
        "union" | "add" | "join" => BooleanOp::Union,
        "intersect" | "intersection" => BooleanOp::Intersect,
        x => return Err(Error::not_found("operation", x, ["difference", "union", "intersect"])),
    };
    let cutters: Vec<String> = s.targets(Some(&p.with))?.into_iter().filter(|c| *c != n).collect();
    if cutters.is_empty() {
        return Err(Error::invalid(format!("\"with\" names only \"{n}\" itself; give another object to {} it with", if op == BooleanOp::Union { "join" } else { "cut" })));
    }
    if s.doc.mesh_of(&n).is_ok_and(|m| m.shape_keys.len() > 1) {
        return Err(Error::invalid(format!("\"{n}\" has shape keys, which a cut would destroy. Add a BOOLEAN modifier instead, or bake the current look first with object.convert")));
    }
    let back = s.matrix_world(&n)?.inverse();
    if !back.is_finite() {
        return Err(Error::invalid(format!("\"{n}\" is scaled to nothing")));
    }
    let (own, slots) = shown(s, &n)?;
    let mine = own.bounds();
    let mut own = Mesh { primitive: None, ..(*own).clone() };
    own.materials = slots;
    let mut others = vec![];
    for c in &cutters {
        let (m, slots) = shown(s, c)?;
        let t = back * s.matrix_world(c)?;
        let b = m.bounds().transformed(&t);
        if m.face_count() == 0 {
            s.note(format!("\"{c}\" has no faces"));
        } else if op != BooleanOp::Union && (b.min.cmpgt(mine.max).any() || b.max.cmplt(mine.min).any()) {
            s.note(format!("\"{c}\" does not touch \"{n}\""));
        }
        others.push((Mesh { materials: slots, ..(*m).clone() }, t));
    }
    let with: Vec<(&Mesh, Affine3A)> = others.iter().map(|(m, t)| (m, *t)).collect();
    let out = genga_geo::boolean::boolean(&own, &with, op)?;
    out.validate().map_err(|e| Error::other(format!("the cut failed: {e}")))?;
    if out.face_count() == 0 {
        return Err(Error::invalid(format!("nothing is left of \"{n}\"; {}", if op == BooleanOp::Intersect { "the objects do not overlap" } else { "the cutters cover all of it" })));
    }
    let (v, f) = (out.vert_count(), out.face_count());
    if !s.doc.object(&n)?.modifiers.is_empty() {
        s.note(format!("the modifiers of \"{n}\" were applied"));
    }
    single_user(s, &n)?;
    let old = s.doc.object(&n)?.data.clone();
    if let ObjectData::Mesh(m) = &old {
        s.doc.meshes.insert(m.clone(), Arc::new(out));
    } else {
        let d = s.doc.add_mesh(&n, out);
        s.doc.object_mut(&n)?.data = ObjectData::Mesh(d);
        s.doc.detach(if matches!(old, ObjectData::Curve(_)) { Kind::Curve } else { Kind::Text }, old.name().unwrap_or(""));
    }
    let o = s.doc.object_mut(&n)?;
    o.modifiers.clear();
    o.materials.clear();
    let mut r = json!({ "object": n, "vertices": v, "faces": f });
    if !p.keep {
        s.sub("object.delete", json!({ "objects": cutters }))?;
        r["removed"] = json!(cutters);
    }
    select(s, std::slice::from_ref(&n));
    Ok(r)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("modifier.add", add);
    r.op("modifier.set", set);
    r.op("modifier.info", info).read_only();
    r.op("modifier.remove", remove);
    r.op("modifier.move", shift);
    r.op("modifier.apply", apply);
    r.op("modifier.types", types).read_only();
    r.op("mesh.boolean", boolean);
}
