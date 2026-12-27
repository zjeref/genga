//! Setting, changing and listing keyframes.

use super::channel::*;
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Set a keyframe: the property has this value at this frame, and moves smoothly between keys.
///
/// `path`: `"location"`, `"rotation"` (degrees), `"scale"`, one axis (`"location.z"`), `"visible"`,
/// `"shape.<shape key>"`, `"expression.happy"`, `"bone.<name>.rotation"`, `"material.Roughness"`, `"lens"` and
/// `"focus_distance"` on cameras, `"energy"` and `"color"` on lights, or any Blender data path. A list of paths keys all of them; `value` is then a list with one value each.
///
/// Without `value` the property is keyed as it is now, for example as object.transform left it. `interpolation` says how it moves from this key to the next one: `smooth` (default), `linear`, `hold` (jump), `ease_in`, `ease_out`,
/// `overshoot`, `bounce`, `elastic`, or Blender's names.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Key {
    objects: Option<Names>,
    path: Paths,
    /// default: the current frame
    frame: Option<f32>,
    /// number, list, true/false or colour
    value: Option<Value>,
    interpolation: Option<String>,
    /// for things that are not objects: "materials", "worlds", "scene", "lights"...
    kind: Option<String>,
    /// with `kind`: which one
    name: Option<String>,
}
pub(super) fn key(s: &mut Session, p: Key) -> Result<Value> {
    let frame = check_frame(p.frame.unwrap_or(s.doc.scene.frame_current))?;
    let style = p.interpolation.as_deref().map(parse_interpolation).transpose()?;
    let who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let paths = p.path.list();
    if paths.is_empty() {
        return Err(Error::invalid("`path` is an empty list"));
    }
    let values: Vec<Option<&Value>> = match (&p.path, &p.value) {
        (_, None) => vec![None; paths.len()],
        (Paths::One(_), Some(v)) => vec![Some(v)],
        (Paths::Many(_), Some(Value::Array(v))) if v.len() == paths.len() => v.iter().map(Some).collect(),
        (Paths::Many(_), Some(_)) => return Err(Error::invalid(format!("{} paths need a list of {} values, one for each", paths.len(), paths.len()))),
    };
    let mut keyed = vec![];
    let mut range: Option<(f32, f32)> = None;
    for (path, v) in paths.iter().zip(values) {
        for c in channels(s, &who, path)? {
            let row = match v {
                Some(v) => c.parse(&s.doc, v, before(&s.doc, &c, frame).as_deref())?,
                None => c.stored(&s.doc)?,
            };
            let r = put(s, &c, &[Row { frame, value: row.clone(), style: style.or_else(|| style_of(&s.doc, &c, frame)) }])?;
            range = Some(range.map_or(r, |a| (a.0.min(r.0), a.1.max(r.1))));
            keyed.push(json!({ c.kind.label(): c.name, "path": c.label(), "frame": frame, "value": value_of(&c.show(&row)) }));
        }
    }
    let range = range.map(|r| [r.0, r.1]);
    Ok(json!({ "keyed": keyed, "range": range }))
}

/// Animate one property with a whole list of keys: `[[frame, value...], ...]`. Example:
///
/// `{"object": "Ball", "path": "location", "keys": [[1, 0,0,5], [12, 0,0,0, "bounce"], [30, 4,0,0]]}`.
///
/// Paths, units and `interpolation` as in anim.key; a word at the end of a row sets the interpolation from that key on. Keys at other frames stay unless `replace` is true.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Keys {
    object: Option<String>,
    path: String,
    /// rows of frame and value, e.g. [[1, 0], [20, 90]] or [[1, [0, 0, 0]], [20, [1, 0, 0]]]
    #[schemars(with = "Vec<Vec<Value>>")]
    keys: Vec<Value>,
    /// default for all rows
    interpolation: Option<String>,
    /// remove all keys this property had before
    #[serde(default)]
    replace: bool,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn keys(s: &mut Session, p: Keys) -> Result<Value> {
    if p.keys.is_empty() {
        return Err(Error::invalid("`keys` is empty; give rows like [1, 0, 0, 0] (frame, then the value)"));
    }
    let style = p.interpolation.as_deref().map(parse_interpolation).transpose()?;
    let who = owners(s, p.object.as_deref().map(Names::from).as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let mut out = vec![];
    for c in channels(s, &who[..1], &p.path)? {
        let mut rows: Vec<Row> = vec![];
        for r in &p.keys {
            let bad = || Error::invalid(format!("row {r}: expected [frame, value...] like [10, 0, 0, 2] or [10, 0, 0, 2, \"linear\"]"));
            let mut r = r.as_array().ok_or_else(bad)?.clone();
            let frame = check_frame(r.first().and_then(|f| f.as_f64()).ok_or_else(bad)? as f32)?;
            // a word after the value; a lone word may be a colour
            let word = if r.len() > 2 { r.last().and_then(|v| v.as_str()).map(String::from) } else { None };
            let own = word.map(|w| parse_interpolation(&w)).transpose()?;
            if own.is_some() {
                r.pop();
            }
            let v = match &r[1..] {
                [] => return Err(bad()),
                [one] => one.clone(),
                many => Value::Array(many.to_vec()),
            };
            let near = rows.last().map(|r| r.value.clone());
            rows.push(Row { frame, value: c.parse(&s.doc, &v, near.as_deref())?, style: own.or(style) });
        }
        if p.replace {
            drop_keys(s, &c, |_| true)?;
        }
        let range = put(s, &c, &rows)?;
        let n = rows_of(&s.doc, &c).len();
        out.push(json!({ c.kind.label(): c.name, "path": c.label(), "keys": n, "range": [range.0, range.1] }));
    }
    Ok(if out.len() == 1 { out.remove(0) } else { json!({ "keyed": out }) })
}

pub(super) fn check_frame(f: f32) -> Result<f32> {
    if f.is_finite() && f.abs() < 1e7 { Ok(f) } else { Err(Error::invalid(format!("{f} is not a usable frame number"))) }
}

pub(super) struct Row {
    pub frame: f32,
    /// in the document's units
    pub value: Vec<f32>,
    pub style: Option<(Interpolation, Easing)>,
}

/// Write keys; returns the channel's first and last frame.
pub(super) fn put(s: &mut Session, c: &Channel, rows: &[Row]) -> Result<(f32, f32)> {
    let parts = c.components(rows.first().map_or(0, |r| r.value.len()));
    let a = s.doc.ensure_action(c.kind, &c.name)?;
    let mut range = (f32::MAX, f32::MIN);
    for (i, part) in parts.iter().enumerate() {
        let curve = a.curve_mut(&c.path, *part);
        for r in rows {
            let (ip, easing) = r.style.unwrap_or(if c.path.starts_with("hide_") { (Interpolation::Constant, Easing::Auto) } else { Default::default() });
            let k = curve.insert(r.frame, r.value[i], ip);
            curve.keyframes[k].easing = easing;
        }
        curve.update_handles();
        if let Some(r) = curve.range() {
            range = (range.0.min(r.0), range.1.max(r.1));
        }
    }
    settle(&mut s.doc, c.kind, &c.name, &[&c.path])?;
    warn_shared(s, c);
    Ok(range)
}

fn warn_shared(s: &mut Session, c: &Channel) {
    let Ok(Some(a)) = s.doc.animation(c.kind, &c.name).map(|a| a.action.clone()) else { return };
    if c.kind != Kind::Object {
        return;
    }
    let others: Vec<&str> = s.doc.objects.iter().filter(|(n, o)| **n != c.name && o.animation.action.as_ref() == Some(&a)).map(|(n, _)| &**n).take(4).collect();
    if !others.is_empty() {
        let text = format!("\"{}\" shares its action \"{a}\" with {}: they move alike. Give it its own with anim.copy", c.name, others.join(", "));
        s.note(text);
    }
}

/// The document keeps the value an animated property has at the current frame, as Blender does. So
/// a later key without a value, or taking the animation away, does not make things jump.
pub(super) fn settle(doc: &mut Doc, kind: Kind, name: &str, paths: &[&str]) -> Result<()> {
    let frame = doc.scene.frame_current;
    let anim = doc.animation(kind, name)?;
    if !anim.nla_tracks.is_empty() {
        return Ok(());
    }
    let Some(a) = anim.action.as_ref().and_then(|a| doc.actions.get(a)).cloned() else { return Ok(()) };
    let sets: Vec<props::Set> = a.fcurves.iter().filter(|c| !c.keyframes.is_empty() && !c.mute && paths.contains(&&*c.data_path)).map(|c| props::Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
    write(doc, kind, name, &sets)
}
pub(super) fn write(doc: &mut Doc, kind: Kind, name: &str, sets: &[props::Set]) -> Result<()> {
    if sets.is_empty() {
        return Ok(());
    }
    match kind {
        Kind::Object => drop(props::apply_object(doc.object_mut(name)?, sets)),
        Kind::Curve => drop(props::apply(doc.curve_mut(name)?, kind, sets)),
        Kind::Text => drop(props::apply(doc.text_mut(name)?, kind, sets)),
        Kind::Light => drop(props::apply(doc.light_mut(name)?, kind, sets)),
        Kind::Camera => drop(props::apply(doc.camera_mut(name)?, kind, sets)),
        Kind::Material => drop(props::apply(doc.material_mut(name)?, kind, sets)),
        Kind::World => drop(props::apply(doc.world_mut(name)?, kind, sets)),
        Kind::Scene => drop(props::apply(doc.scene_mut(), kind, sets)),
        _ => {}
    }
    Ok(())
}

pub(super) fn action_of<'a>(doc: &'a Doc, kind: Kind, name: &str) -> Option<&'a std::sync::Arc<Action>> {
    doc.actions.get(doc.animation(kind, name).ok()?.action.as_ref()?)
}
/// Value of the last key before `frame`, if the whole vector is keyed.
fn before(doc: &Doc, c: &Channel, frame: f32) -> Option<Vec<f32>> {
    let a = action_of(doc, c.kind, &c.name)?;
    let n = c.stored(doc).ok()?.len();
    c.components(n).iter().map(|i| Some(a.curve(&c.path, *i)?.keyframes.iter().rev().find(|k| k.frame < frame)?.value)).collect()
}
/// How an existing key at this frame moves on.
fn style_of(doc: &Doc, c: &Channel, frame: f32) -> Option<(Interpolation, Easing)> {
    let k = action_of(doc, c.kind, &c.name)?.curve(&c.path, c.index.unwrap_or(0))?.keyframes.iter().find(|k| (k.frame - frame).abs() < 1e-3)?;
    Some((k.interpolation, k.easing))
}

/// Remove keys whose frame passes `which`; curves left empty go away. Returns how many went.
pub(super) fn drop_keys(s: &mut Session, c: &Channel, which: impl Fn(f32) -> bool) -> Result<usize> {
    if action_of(&s.doc, c.kind, &c.name).is_none() {
        return Ok(0);
    }
    settle(&mut s.doc, c.kind, &c.name, &[&c.path])?;
    let mut gone = 0;
    let a = s.doc.ensure_action(c.kind, &c.name)?;
    for f in a.fcurves.iter_mut().filter(|f| f.data_path == c.path && c.index.is_none_or(|i| i == f.array_index)) {
        let n = f.keyframes.len();
        f.keyframes.retain(|k| !which(k.frame));
        if f.keyframes.len() < n {
            gone += n - f.keyframes.len();
            f.update_handles();
        }
    }
    a.fcurves.retain(|f| !f.keyframes.is_empty());
    drop_empty_action(&mut s.doc, c.kind, &c.name)?;
    Ok(gone)
}
/// An action nobody needs any more should not stay behind.
pub(super) fn drop_empty_action(doc: &mut Doc, kind: Kind, name: &str) -> Result<()> {
    let Some(a) = doc.animation(kind, name)?.action.clone() else { return Ok(()) };
    if doc.actions.get(&a).is_some_and(|a| a.fcurves.is_empty()) {
        doc.remove(Kind::Action, &a)?;
        doc.animation_mut(kind, name)?.action = None;
    }
    Ok(())
}

/// Curve paths of a datablock, or only the given ones.
fn curve_channels(s: &Session, who: &[(Kind, String)], paths: Option<&Paths>) -> Result<Vec<Channel>> {
    match paths {
        Some(p) => {
            let mut out = vec![];
            for p in p.list() {
                out.extend(channels(s, who, p)?);
            }
            Ok(out)
        }
        None => Ok(who.iter().flat_map(|(k, n)| paths_of(&s.doc, *k, n).into_iter().map(|p| of_curve(*k, n, &p)).collect::<Vec<_>>()).collect()),
    }
}
pub(super) fn paths_of(doc: &Doc, kind: Kind, name: &str) -> IndexSet<String> {
    action_of(doc, kind, name).into_iter().flat_map(|a| a.fcurves.iter().map(|c| c.data_path.clone())).collect()
}
/// An object together with its light, camera, curve or text, whose settings are animated as well.
pub(super) fn with_data(doc: &Doc, who: &[(Kind, String)]) -> Vec<(Kind, String)> {
    let mut out = vec![];
    for (k, n) in who {
        out.push((*k, n.clone()));
        if *k == Kind::Object {
            let data = match doc.objects.get(n).map(|o| &o.data) {
                Some(ObjectData::Light(d)) => Some((Kind::Light, d)),
                Some(ObjectData::Camera(d)) => Some((Kind::Camera, d)),
                Some(ObjectData::Curve(d)) => Some((Kind::Curve, d)),
                Some(ObjectData::Font(d)) => Some((Kind::Text, d)),
                _ => None,
            };
            out.extend(data.map(|(k, d)| (k, d.clone())).filter(|d| !out.contains(d)));
        }
    }
    out
}

/// Remove keyframes: those at `frame`, or from `frame_start` to `frame_end`, of the given `path` or of everything.
///
/// Without `frame` it uses the current one. To remove a whole animation use anim.clear.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Unkey {
    objects: Option<Names>,
    path: Option<Paths>,
    frame: Option<f32>,
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn unkey(s: &mut Session, p: Unkey) -> Result<Value> {
    let mut who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    if p.path.is_none() {
        who = with_data(&s.doc, &who);
    }
    let (a, b) = match (p.frame, p.frame_start, p.frame_end) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => return Err(Error::invalid("give either `frame` or `frame_start` and `frame_end`")),
        (None, None, None) => (s.doc.scene.frame_current, s.doc.scene.frame_current),
        (Some(f), ..) => (f, f),
        (None, a, b) => (a.unwrap_or(f32::MIN), b.unwrap_or(f32::MAX)),
    };
    let mut n = 0;
    for c in curve_channels(s, &who, p.path.as_ref())? {
        n += drop_keys(s, &c, |f| f >= a - 1e-3 && f <= b + 1e-3)?;
    }
    if n == 0 {
        s.note(if a == b { format!("there was no key at frame {a}") } else { format!("there were no keys from frame {a} to {b}") });
    }
    Ok(json!({ "removed": n }))
}

/// Remove animation: all keys of `path`, or without `path` everything that animates the objects (keys, NLA strips, drivers, on-twos). Properties keep the value they have at the current frame.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Clear {
    objects: Option<Names>,
    path: Option<Paths>,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn clear(s: &mut Session, p: Clear) -> Result<Value> {
    let who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let mut n = 0;
    if p.path.is_some() {
        for c in curve_channels(s, &who, p.path.as_ref())? {
            n += drop_keys(s, &c, |_| true)?;
        }
        return Ok(json!({ "removed": n }));
    }
    let who = with_data(&s.doc, &who);
    let mut names = vec![];
    for (kind, name) in &who {
        if s.doc.animation(*kind, name)?.is_empty() && s.doc.animation(*kind, name)?.step < 2 {
            continue;
        }
        for c in curve_channels(s, &[(*kind, name.clone())], None)? {
            n += drop_keys(s, &c, |_| true)?;
        }
        *s.doc.animation_mut(*kind, name)? = AnimData::default();
        names.push(name.clone());
    }
    Ok(json!({ "removed": n, "cleared": names }))
}

/// What is animated, in short: range, keys per property as `[frame, value...]` rows (ready for anim.keys), strips, drivers, on-twos.
///
/// Without `objects` it lists everything in the file that is animated, and the markers. `limit` is the largest number of keys shown per property.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Info {
    objects: Option<Names>,
    path: Option<Paths>,
    #[serde(default = "twelve")]
    limit: usize,
    kind: Option<String>,
    name: Option<String>,
}
fn twelve() -> usize { 12 }
pub(super) fn info(s: &mut Session, p: Info) -> Result<Value> {
    let everything = p.objects.is_none() && p.kind.is_none() && p.name.is_none();
    let who: Vec<(Kind, String)> = if everything {
        [Kind::Scene, Kind::Object, Kind::Light, Kind::Camera, Kind::Curve, Kind::Text, Kind::Material, Kind::World]
            .into_iter()
            .flat_map(|k| if k == Kind::Scene { vec![String::new()] } else { s.doc.names(k).into_iter().map(String::from).collect() }.into_iter().map(move |n| (k, n)))
            .filter(|(k, n)| s.doc.animation(*k, n).is_ok_and(|a| !a.is_empty() || a.step > 1))
            .collect()
    } else {
        with_data(&s.doc, &owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?)
    };
    let sc = &s.doc.scene;
    let mut out = json!({ "frame": sc.frame_current, "frame_start": sc.frame_start, "frame_end": sc.frame_end, "fps": sc.fps });
    if everything && !sc.markers.is_empty() {
        out["markers"] = super::nla::markers(&s.doc);
    }
    let many = who.len() > 12;
    let mut list = serde_json::Map::new();
    for (k, n) in &who {
        let a = s.doc.animation(*k, n)?;
        if a.is_empty() && a.step < 2 && (!everything && who.len() > 1) {
            continue;
        }
        let mut v = serde_json::Map::new();
        if let Some(act) = action_of(&s.doc, *k, n) {
            v.insert("action".into(), json!(a.action));
            if let Some(r) = act.range() {
                v.insert("range".into(), json!([r.0, r.1]));
            }
            let wanted = match &p.path {
                Some(_) => curve_channels(s, &[(*k, n.clone())], p.path.as_ref()).unwrap_or_default().into_iter().map(|c| c.path).collect(),
                None => paths_of(&s.doc, *k, n),
            };
            let mut props = serde_json::Map::new();
            for path in wanted {
                for c in split(&s.doc, of_curve(*k, n, &path)) {
                    if many { props.insert(c.label(), json!(rows_of(&s.doc, &c).len())); } else { props.insert(c.label(), describe(&s.doc, &c, p.limit)); }
                }
            }
            v.insert("properties".into(), props.into());
        }
        if !a.nla_tracks.is_empty() {
            v.insert("nla".into(), super::nla::describe(a));
        }
        if !a.drivers.is_empty() {
            v.insert("drivers".into(), a.drivers.iter().map(super::driver::describe).collect());
        }
        if a.step > 1 {
            v.insert("hold".into(), json!(a.step));
        }
        let title = if *k == Kind::Object || *k == Kind::Scene { if n.is_empty() { "scene".into() } else { n.clone() } } else { format!("{} {n}", k.label()) };
        list.insert(title, v.into());
    }
    out["animated"] = list.into();
    Ok(out)
}
/// A channel of the whole vector if all its components are keyed, else one per component.
fn split(doc: &Doc, c: Channel) -> Vec<Channel> {
    let parts: Vec<u32> = action_of(doc, c.kind, &c.name).into_iter().flat_map(|a| a.fcurves.iter().filter(|f| f.data_path == c.path).map(|f| f.array_index)).collect();
    if c.stored(doc).map_or(parts.len() < 2, |v| v.len() == parts.len()) { vec![c] } else { parts.into_iter().map(|i| Channel { index: Some(i), ..c.clone() }).collect() }
}
/// (frame, value of all components) at every keyed frame, in the caller's units.
pub(super) fn rows_of(doc: &Doc, c: &Channel) -> Vec<(f32, Vec<f32>)> {
    let Some(a) = action_of(doc, c.kind, &c.name) else { return vec![] };
    let mut curves: Vec<&FCurve> = a.fcurves.iter().filter(|f| f.data_path == c.path && c.index.is_none_or(|i| i == f.array_index)).collect();
    curves.sort_by_key(|f| f.array_index);
    let mut frames: Vec<f32> = curves.iter().flat_map(|f| f.keyframes.iter().map(|k| k.frame)).collect();
    frames.sort_by(f32::total_cmp);
    frames.dedup();
    frames.into_iter().map(|f| (f, c.show(&curves.iter().map(|c| c.keyframes.iter().find(|k| k.frame == f).map_or_else(|| FCurve { modifiers: vec![], ..(*c).clone() }.eval(f), |k| k.value)).collect::<Vec<_>>()))).collect()
}
fn describe(doc: &Doc, c: &Channel, limit: usize) -> Value {
    let rows = rows_of(doc, c);
    let a = action_of(doc, c.kind, &c.name).unwrap();
    let curve = a.fcurves.iter().find(|f| f.data_path == c.path && c.index.is_none_or(|i| i == f.array_index)).unwrap();
    let style = |f: f32| curve.keyframes.iter().find(|k| k.frame == f).map(|k| {
        let word = |v: Value| v.as_str().unwrap_or("").to_lowercase();
        let i = word(json!(k.interpolation));
        match k.easing { Easing::Auto => i, e => format!("{i}_{}", word(json!(e)).trim_start_matches("ease_")) }
    });
    let styles: IndexSet<String> = curve.keyframes.iter().filter_map(|k| style(k.frame)).collect();
    let n = rows.len();
    let show = |(f, v): &(f32, Vec<f32>)| {
        let mut row = vec![json!(tidy(*f))];
        row.extend(v.iter().map(|x| json!((*x as f64 * 1e4).round() / 1e4)));
        if styles.len() > 1 {
            row.extend(style(*f).map(|s| json!(s)));
        }
        Value::Array(row)
    };
    let limit = limit.max(2);
    let mut out = serde_json::Map::new();
    out.insert("keys".into(), if n <= limit { rows.iter().map(show).collect() } else { rows[..limit - 1].iter().chain(&rows[n - 1..]).map(show).collect() });
    if n > limit {
        out.insert("not_shown".into(), json!(n - limit));
    }
    if styles.len() == 1 && styles[0] != "bezier" {
        out.insert("interpolation".into(), json!(styles[0]));
    }
    if curve.extrapolation == Extrapolation::Linear {
        out.insert("extrapolation".into(), json!("linear"));
    }
    if !curve.modifiers.is_empty() {
        out.insert("modifiers".into(), json!(curve.modifiers));
    }
    if curve.mute {
        out.insert("mute".into(), json!(true));
    }
    out.into()
}

/// Change how values move between existing keys: `smooth`, `linear`, `hold`, `ease_in`, `ease_out`, `overshoot`, `bounce`, `elastic`... for all keys or only those from `frame_start` to `frame_end`.
///
/// `handles` sets the type of the curve handles of smooth keys; `handle_left` and `handle_right` place them exactly, as [frames, value] from the key: `{"path": "location.z", "frame_start": 10, "frame_end": 10, "handle_right": [4, 0.5]}`. `extrapolation` says what happens before the first and after the last key: `constant` stays, `linear` goes on. `mute` switches the animation of the path off.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Interpolate {
    objects: Option<Names>,
    path: Option<Paths>,
    interpolation: Option<String>,
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    /// auto, auto_clamped, vector, aligned, free
    handles: Option<String>,
    /// [frames before the key, value difference]
    handle_left: Option<[f32; 2]>,
    /// [frames after the key, value difference]
    handle_right: Option<[f32; 2]>,
    mute: Option<bool>,
    /// constant or linear
    extrapolation: Option<String>,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn interpolation(s: &mut Session, p: Interpolate) -> Result<Value> {
    let style = p.interpolation.as_deref().map(parse_interpolation).transpose()?;
    let handles: Option<HandleType> = p.handles.as_deref().map(|h| choice("handle type", h, &["AUTO", "AUTO_CLAMPED", "VECTOR", "ALIGNED", "FREE"])).transpose()?;
    let extra: Option<Extrapolation> = p.extrapolation.as_deref().map(|h| choice("extrapolation", h, &["CONSTANT", "LINEAR"])).transpose()?;
    let sides = [p.handle_left, p.handle_right];
    let placed = sides.iter().any(|s| s.is_some());
    if style.is_none() && handles.is_none() && extra.is_none() && p.mute.is_none() && !placed {
        return Err(Error::invalid("give `interpolation`, `handles`, `handle_left`, `handle_right`, `extrapolation` or `mute`"));
    }
    if sides.iter().flatten().any(|h| !(h[0].is_finite() && h[1].is_finite())) {
        return Err(Error::invalid("a handle is [frames, value], two numbers"));
    }
    let (a, b) = (p.frame_start.unwrap_or(f32::MIN) - 1e-3, p.frame_end.unwrap_or(f32::MAX) + 1e-3);
    let mut turns = false;
    let n = edit(s, &p.objects, &p.path, &p.kind, &p.name, |c, unit| {
        if let Some(e) = extra {
            c.extrapolation = e;
        }
        if let Some(m) = p.mute {
            c.mute = m;
        }
        if placed && matches!(unit, Unit::Turn(_)) {
            turns = true;
            return 1;
        }
        let k = if *unit == Unit::Degrees { 1f32.to_radians() } else { 1.0 };
        let place = |h: [f32; 2], sign: f32, key: &Keyframe| [key.frame + sign * h[0].abs(), key.value + h[1] * k];
        let mut n = 0;
        for k in c.keyframes.iter_mut().filter(|k| k.frame >= a && k.frame <= b) {
            if let Some((i, e)) = style {
                (k.interpolation, k.easing) = (i, e);
            }
            if let Some(h) = handles {
                (k.handle_left_type, k.handle_right_type) = (h, h);
            }
            if placed {
                // the side that is not given stays where it is
                (k.handle_left_type, k.handle_right_type) = (HandleType::Free, HandleType::Free);
                sides[0].iter().for_each(|h| k.handle_left = place(*h, -1.0, k));
                sides[1].iter().for_each(|h| k.handle_right = place(*h, 1.0, k));
                if style.is_none() { k.interpolation = Interpolation::Bezier }
            }
            n += 1;
        }
        n
    })?;
    if turns {
        return Err(Error::invalid("handles belong to one number; turning bones have four: name one, like `pose.bones[\"Head\"].rotation_quaternion[1]`"));
    }
    Ok(json!({ "changed_keys": n }))
}
/// An enum from its Blender name, in any case.
pub(super) fn choice<T: serde::de::DeserializeOwned>(what: &str, s: &str, all: &[&str]) -> Result<T> {
    let n = s.trim().to_uppercase().replace([' ', '-'], "_");
    serde_json::from_value(json!(n)).map_err(|_| Error::not_found(what, s, all.iter().copied()))
}
/// Change all curves a call is about; `f` returns how many keys it touched.
fn edit(s: &mut Session, objects: &Option<Names>, path: &Option<Paths>, kind: &Option<String>, name: &Option<String>, mut f: impl FnMut(&mut FCurve, &Unit) -> usize) -> Result<usize> {
    let mut who = owners(s, objects.as_ref(), kind.as_deref(), name.as_deref())?;
    if path.is_none() {
        who = with_data(&s.doc, &who);
    }
    let list = curve_channels(s, &who, path.as_ref())?;
    let mut seen = std::collections::HashSet::new();
    let mut n = 0;
    for c in &list {
        let Some(a) = s.doc.animation(c.kind, &c.name)?.action.clone().filter(|a| s.doc.actions.contains_key(a)) else { continue };
        // a shared action is changed once
        if !seen.insert((a.clone(), c.path.clone(), c.index)) {
            continue;
        }
        for curve in s.doc.action_mut(&a)?.fcurves.iter_mut().filter(|x| x.data_path == c.path && c.index.is_none_or(|i| i == x.array_index)) {
            n += f(curve, &c.unit);
            curve.update_handles();
        }
        settle(&mut s.doc, c.kind, &c.name, &[&c.path])?;
    }
    if list.is_empty() || n == 0 {
        s.note("nothing changed: these objects have no such keys; anim.info shows what is animated");
    }
    Ok(n)
}

/// Move or stretch animation in time: first `scale` around `pivot` (default: the first key), then `offset` frames later. `scale` 2 = half speed.
///
/// `frame_start` and `frame_end` choose the keys that move, the others stay; keys that land on a frame that has one replace it. With `copy` the originals stay as well: repeat a gesture later.
///
/// Includes the keys of lights and cameras and NLA strips. `to: [start, end]` fits the animation between two frames instead.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Retime {
    objects: Option<Names>,
    path: Option<Paths>,
    offset: Option<f32>,
    scale: Option<f32>,
    pivot: Option<f32>,
    to: Option<[f32; 2]>,
    /// only keys from this frame on
    frame_start: Option<f32>,
    /// only keys up to this frame
    frame_end: Option<f32>,
    #[serde(default)]
    copy: bool,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn retime(s: &mut Session, p: Retime) -> Result<Value> {
    if p.to.is_some() && (p.scale.is_some() || p.offset.is_some()) {
        return Err(Error::invalid("give either `to` or `scale`/`offset`"));
    }
    if p.to.is_none() && p.scale.is_none() && p.offset.is_none() {
        return Err(Error::invalid("give `offset` (frames), `scale` (2 = half speed) or `to` ([start, end])"));
    }
    let mut who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    if p.path.is_none() {
        who = with_data(&s.doc, &who);
    }
    let list = curve_channels(s, &who, p.path.as_ref())?;
    let part = p.frame_start.is_some() || p.frame_end.is_some();
    let (first, last) = (p.frame_start.unwrap_or(f32::MIN) - 1e-3, p.frame_end.unwrap_or(f32::MAX) + 1e-3);
    let chosen = |f: f32| f >= first && f <= last;
    // clips move only with everything else
    let whole = p.path.is_none() && !part && !p.copy;
    let strips = |s: &Session| -> Vec<(f32, f32)> { if !whole { vec![] } else { who.iter().filter_map(|(k, n)| s.doc.animation(*k, n).ok()).flat_map(|a| a.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| (s.frame_start, s.frame_end)))).collect() } };
    let range = |s: &Session| list.iter().filter_map(|c| Some(action_of(&s.doc, c.kind, &c.name)?.fcurves.iter().filter(|f| f.data_path == c.path && c.index.is_none_or(|i| i == f.array_index)).flat_map(|f| f.keyframes.iter().map(|k| k.frame).filter(|f| chosen(*f))).fold(None, |r: Option<(f32, f32)>, f| Some(r.map_or((f, f), |r| (r.0.min(f), r.1.max(f)))))?)).chain(strips(s)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let Some(now) = range(s) else { return Err(Error::invalid(if part { "there are no keys between these frames; anim.info shows what is animated" } else { "these objects have no animation to move; anim.info shows what is animated" })) };
    let (scale, offset, pivot) = match p.to {
        Some([a, b]) => ((check_frame(b)? - check_frame(a)?) / (now.1 - now.0).max(1e-3), a - now.0, now.0),
        None => (p.scale.unwrap_or(1.0), p.offset.unwrap_or(0.0), p.pivot.unwrap_or(now.0)),
    };
    if !(scale > 0.0 && scale.is_finite() && offset.is_finite()) {
        return Err(Error::invalid("`scale` has to be above 0; to play backwards use nla.add with \"reverse\": true"));
    }
    let map = |f: f32| (f - pivot) * scale + pivot + offset;
    check_frame(map(now.0)).and(check_frame(map(now.1)))?;
    edit(s, &p.objects, &p.path, &p.kind, &p.name, |c, _| {
        let (mut moved, mut rest): (Vec<Keyframe>, Vec<Keyframe>) = std::mem::take(&mut c.keyframes).into_iter().partition(|k| chosen(k.frame));
        if p.copy {
            rest.extend(moved.iter().cloned());
        }
        for k in &mut moved {
            k.frame = map(k.frame);
            k.handle_left[0] = map(k.handle_left[0]);
            k.handle_right[0] = map(k.handle_right[0]);
        }
        let n = moved.len();
        rest.retain(|k| !moved.iter().any(|m| (m.frame - k.frame).abs() < 1e-3));
        moved.append(&mut rest);
        moved.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        c.keyframes = moved;
        if whole {
            for m in &mut c.modifiers {
                if let FModifier::Stepped { frame_offset, .. } = m {
                    *frame_offset = map(*frame_offset);
                }
            }
        }
        n
    })?;
    if whole {
        for (k, n) in &who {
            if s.doc.animation(*k, n)?.nla_tracks.is_empty() {
                continue;
            }
            for st in s.doc.animation_mut(*k, n)?.nla_tracks.iter_mut().flat_map(|t| &mut t.strips) {
                (st.frame_start, st.frame_end) = (map(st.frame_start), map(st.frame_end));
                (st.scale, st.blend_in, st.blend_out) = (st.scale * scale, st.blend_in * scale, st.blend_out * scale);
            }
        }
    }
    Ok(json!({ "range": [tidy(map(now.0)), tidy(map(now.1))], "was": [tidy(now.0), tidy(now.1)] }))
}

/// Repeat the keyed animation before and after its keys: a loop from a few keys.
///
/// `mode`: `repeat` (the last key should equal the first), `offset` (each round goes on from where the last one ended: walking forward), `mirror` (there and back), `none` (stop repeating). `times` limits the repeats.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Cycle {
    objects: Option<Names>,
    path: Option<Paths>,
    #[serde(default = "repeat")]
    mode: String,
    /// repeats after the last key; 0 or nothing = forever
    #[serde(default)]
    times: u32,
    /// repeat before the first key as well
    #[serde(default = "yes")]
    before: bool,
    kind: Option<String>,
    name: Option<String>,
}
fn repeat() -> String { "repeat".into() }
pub(super) fn yes() -> bool { true }
pub(super) fn cycle(s: &mut Session, p: Cycle) -> Result<Value> {
    let mode = match &*p.mode.to_lowercase().replace([' ', '-'], "_") {
        "repeat" | "loop" => CycleMode::Repeat,
        "offset" | "repeat_offset" => CycleMode::RepeatOffset,
        "mirror" | "ping_pong" | "pingpong" => CycleMode::Mirror,
        "none" | "off" => CycleMode::None,
        _ => return Err(Error::not_found("cycle mode", &p.mode, ["repeat", "offset", "mirror", "none"])),
    };
    let mut jumps = IndexSet::new();
    let n = edit(s, &p.objects, &p.path, &p.kind, &p.name, |c, _| {
        c.modifiers.retain(|m| !matches!(m, FModifier::Cycles { .. }));
        if mode != CycleMode::None && c.keyframes.len() > 1 {
            c.modifiers.insert(0, FModifier::Cycles { mode_before: if p.before { mode } else { CycleMode::None }, mode_after: mode, cycles_before: 0, cycles_after: p.times });
            let (a, b) = (c.keyframes[0].value, c.keyframes[c.keyframes.len() - 1].value);
            if mode == CycleMode::Repeat && (a - b).abs() > 1e-3 {
                jumps.insert(c.data_path.clone());
            }
        }
        c.keyframes.len()
    })?;
    if !jumps.is_empty() {
        s.note(format!("{} starts and ends with different values, so every repeat jumps; key the first value again at the end, or use mode \"offset\"", jumps.into_iter().collect::<Vec<_>>().join(", ")));
    }
    Ok(json!({ "mode": json!(mode), "keys": n }))
}

/// Animated on twos: hold every pose for `step` frames, the look of drawn animation, while the camera and everything else stay smooth. 2 = twos, 3 = threes, 1 = off.
///
/// Applies to the objects, what is parented to them and the armatures that move them.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Hold {
    objects: Option<Names>,
    #[serde(default = "two")]
    step: u32,
    /// include children and the armatures behind the objects
    #[serde(default = "yes")]
    children: bool,
}
fn two() -> u32 { 2 }
pub(super) fn hold(s: &mut Session, p: Hold) -> Result<Value> {
    if p.step > 100 {
        return Err(Error::invalid("`step` is a number of frames, usually 2 or 3; 1 turns it off"));
    }
    let mut names = IndexSet::new();
    for n in s.targets(p.objects.as_ref())? {
        if p.children {
            names.extend(armature_of(&s.doc, &n));
            names.extend(s.doc.with_descendants(&n));
        }
        names.insert(n);
    }
    if p.children {
        for a in names.clone() {
            names.extend(s.doc.with_descendants(&a));
        }
    }
    let names: Vec<String> = names.into_iter().filter(|n| !matches!(s.doc.objects[n].data, ObjectData::Camera(_) | ObjectData::Light(_))).collect();
    let step = if p.step < 2 { 0 } else { p.step };
    for n in &names {
        s.doc.object_mut(n)?.animation.step = step;
    }
    Ok(json!({ "objects": names, "step": p.step.max(1) }))
}
