//! Named states of the document, what differs between two of them, and variants to choose from.

use crate::{
    domains::{hex, recipe::{Input, Recipe, inputs_of}},
    *,
};
use genga_core::*;

/// What differs from `a` to `b`, in words.
pub fn differences(a: &mut Session, b: &mut Session) -> Result<Vec<String>> {
    let (da, db) = (a.doc.clone(), b.doc.clone());
    let mut out = vec![];
    let list = |v: &[String]| if v.len() > 8 { format!("{} and {} more", v[..8].join(", "), v.len() - 8) } else { v.join(", ") };
    for kind in [Kind::Object, Kind::Material, Kind::Light, Kind::Camera] {
        let (na, nb) = (da.names(kind), db.names(kind));
        let new: Vec<String> = nb.iter().filter(|n| !na.contains(n)).map(|n| n.to_string()).collect();
        let old: Vec<String> = na.iter().filter(|n| !nb.contains(n)).map(|n| n.to_string()).collect();
        if matches!(kind, Kind::Object | Kind::Material) {
            if !new.is_empty() {
                out.push(format!("new {}{}: {}", kind.label(), if new.len() > 1 { "s" } else { "" }, list(&new)));
            }
            if !old.is_empty() {
                out.push(format!("{}{} gone: {}", kind.label(), if old.len() > 1 { "s" } else { "" }, list(&old)));
            }
        }
        for n in nb.iter().filter(|n| na.contains(n) && !da.shares(&db, kind, n)) {
            let (va, vb) = (da.to_value(kind, n)?, db.to_value(kind, n)?);
            if va == vb {
                continue;
            }
            let mut what = vec![];
            if kind == Kind::Object {
                let (p, q) = (a.matrix_world(n)?.translation, b.matrix_world(n)?.translation);
                if (p - q).length() > 1e-4 {
                    what.push(format!("moved {} m to [{}, {}, {}]", short(p.distance(q)), short(q.x), short(q.y), short(q.z)));
                }
            }
            changes("", &va, &vb, &mut what);
            if !what.is_empty() {
                let more = what.len().saturating_sub(6);
                what.truncate(6);
                out.push(format!("{} \"{n}\": {}{}", kind.label(), what.join("; "), if more > 0 { format!("; {more} more settings") } else { String::new() }));
            }
        }
    }
    for n in db.meshes.keys().filter(|n| da.meshes.contains_key(*n)) {
        let (x, y) = (&da.meshes[n], &db.meshes[n]);
        if std::sync::Arc::ptr_eq(x, y) || patch::same_mesh(x, y) {
            continue;
        }
        // the shapes of a clay model are in its modifier
        if x.face_count().min(y.face_count()) == 0 {
            continue;
        }
        let (p, q) = (x.bounds().size(), y.bounds().size());
        let mut what = if x.face_count() != y.face_count() { format!("{} -> {} faces", x.face_count(), y.face_count()) } else { "shape changed".into() };
        if (p - q).length() > 1e-3 * p.length() {
            what += &format!(", {} x {} x {} m -> {} x {} x {} m", short(p.x), short(p.y), short(p.z), short(q.x), short(q.y), short(q.z));
        }
        out.push(format!("mesh \"{n}\": {what}"));
    }
    if da.scene != db.scene {
        let mut what = vec![];
        changes("", &da.to_value(Kind::Scene, "")?, &db.to_value(Kind::Scene, "")?, &mut what);
        if !what.is_empty() {
            what.truncate(6);
            out.push(format!("scene: {}", what.join("; ")));
        }
    }
    Ok(out)
}
fn short(x: f32) -> String {
    let d = if x.abs() >= 100.0 { 1 } else if x.abs() >= 1.0 { 2 } else { 3 };
    let s = format!("{x:.d$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}
fn word(v: &Value) -> String {
    match v {
        Value::Null => "nothing".into(),
        Value::Number(n) => short(n.as_f64().unwrap_or(0.0) as f32),
        Value::Array(a) if a.len() <= 4 && a.iter().all(|x| x.is_number()) => format!("[{}]", a.iter().map(word).collect::<Vec<_>>().join(", ")),
        v => {
            let s = file::compact(v);
            if s.len() > 48 { format!("{}...", s.chars().take(40).collect::<String>()) } else { s }
        }
    }
}
/// Equal but for the rounding of a recalculated matrix.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| (x - y).abs() <= 1e-5 * x.abs().max(1.0)),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| alike(x, y)),
        _ => a == b,
    }
}
fn changes(at: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if alike(a, b) || at == "location" || at == "selected" {
        return;
    }
    let at = at.strip_prefix("props.recipe.inputs.").unwrap_or(at);
    if at == "rotation_euler" && let Some([x, y, z]) = b.as_array().map(|v| [0, 1, 2].map(|i| v.get(i).and_then(Value::as_f64).unwrap_or(0.0).to_degrees() as f32)) {
        return out.push(format!("turned to [{}°, {}°, {}°]", short((x * 10.0).round() / 10.0), short((y * 10.0).round() / 10.0), short((z * 10.0).round() / 10.0)));
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                changes(&path, x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.iter().chain(y).any(|v| v.is_object()) => {
            for i in 0..x.len().max(y.len()) {
                let name = |v: &[Value]| v.get(i).and_then(|v| v["name"].as_str()).map(String::from);
                let path = format!("{at}[{}]", name(y).or(name(x)).unwrap_or(i.to_string()));
                changes(&path, x.get(i).unwrap_or(&Value::Null), y.get(i).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Null, y) => out.push(format!("{at} added{}", if y.is_object() { String::new() } else { format!(": {}", word(y)) })),
        (_, Value::Null) => out.push(format!("{at} removed")),
        _ => out.push(format!("{at} {} -> {}", word(a), word(b))),
    }
}

// ================================================================ variants

pub type Inputs = serde_json::Map<String, Value>;

/// `count` sets of inputs around `now`, spread evenly over what is possible. `spread` 1 = the whole
/// range, 0.1 = nearly the same. Inputs in `fixed` stay.
pub fn vary(r: &Recipe, now: &Inputs, fixed: &Inputs, count: usize, spread: f32, seed: u64) -> Result<Vec<Inputs>> {
    let mut rng = Rng::new(seed.wrapping_mul(0x9e3779b97f4a7c15) ^ 0x51ab);
    let mut out = vec![now.clone(); count];
    for (k, i) in &r.inputs {
        // one from each part of the range, in random order
        let mut part: Vec<usize> = (0..count).collect();
        for n in (1..count).rev() {
            part.swap(n, rng.index(n + 1));
        }
        for (v, p) in out.iter_mut().zip(part) {
            if fixed.contains_key(k) {
                continue;
            }
            let t = (p as f32 + rng.f32()) / count as f32;
            v.insert(k.clone(), between(i, &now[k], t, spread, &mut rng));
        }
    }
    out.iter_mut().for_each(|v| v.extend(fixed.clone()));
    out.iter().map(|v| inputs_of(r, v)).collect()
}
fn between(i: &Input, now: &Value, t: f32, spread: f32, rng: &mut Rng) -> Value {
    if !i.options.is_empty() {
        return if rng.f32() < spread { i.options[((t * i.options.len() as f32) as usize).min(i.options.len() - 1)].clone() } else { now.clone() };
    }
    match now {
        Value::Bool(b) => json!(if rng.f32() < spread { t > 0.5 } else { *b }),
        Value::Number(_) => {
            let x = now.as_f64().unwrap_or(0.0);
            let lo = i.min.unwrap_or(if x == 0.0 { -1.0 } else { x.min(x * 2.0).min(x * 0.5) });
            let hi = i.max.unwrap_or(if x == 0.0 { 1.0 } else { x.max(x * 2.0).max(x * 0.5) });
            // half below and half above what it is now, so that wide ranges do not pull everything up
            let t = t as f64;
            let far = if t < 0.5 { x + (lo - x) * (1.0 - t * 2.0) } else { x + (hi - x) * (t * 2.0 - 1.0) };
            round(i, x + (far - x) * spread as f64, lo, hi)
        }
        _ if i.is_color() => match color::parse_color(now) {
            Ok(c) => {
                let [h, s, v] = color::rgb_to_hsv([c[0], c[1], c[2]].map(color::linear_to_srgb));
                // wood, stone and leaves stay what they are; paint and cloth may be any colour
                let free = if s < 0.75 && (0.02..0.42).contains(&h) { 0.09 } else { 0.5 };
                let h = (h + (t - 0.5) * free * spread).rem_euclid(1.0);
                let c = color::hsv_to_rgb([h, (s * rng.range(1.0 - 0.35 * spread, 1.0 + 0.25 * spread)).min(1.0), (v * rng.range(1.0 - 0.35 * spread, 1.0 + 0.2 * spread)).min(1.0)]);
                json!(hex(c.map(color::srgb_to_linear)))
            }
            Err(_) => now.clone(),
        },
        _ => now.clone(),
    }
}
/// Three digits are enough to choose by, and stay readable.
fn round(i: &Input, x: f64, lo: f64, hi: f64) -> Value {
    if i.is_whole() {
        return json!(x.round().clamp(lo, hi) as i64);
    }
    let d = 10f64.powi(2 - x.abs().max(1e-6).log10().floor() as i32);
    json!(((x * d).round() / d).clamp(lo, hi))
}
/// Children of two parents: every input from one of them, or between them, and a little of its own.
pub fn breed(r: &Recipe, a: &Inputs, b: &Inputs, count: usize, spread: f32, seed: u64) -> Result<Vec<Inputs>> {
    let mut rng = Rng::new(seed.wrapping_mul(0x9e3779b97f4a7c15) ^ 0xbeed);
    (0..count)
        .map(|_| {
            let mut v = Inputs::new();
            for (k, i) in &r.inputs {
                let (x, y) = (&a[k], &b[k]);
                let mix = match (x.as_f64(), y.as_f64()) {
                    (Some(p), Some(q)) if rng.f32() < 0.6 && k != "seed" => {
                        let t = rng.f32() as f64;
                        round(i, p + (q - p) * t, i.min.unwrap_or(f64::MIN), i.max.unwrap_or(f64::MAX))
                    }
                    _ if i.is_color() && rng.f32() < 0.5 => match (color::parse_color(x), color::parse_color(y)) {
                        (Ok(p), Ok(q)) => {
                            let t = rng.f32();
                            json!(hex([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t]))
                        }
                        _ => x.clone(),
                    },
                    _ => if rng.f32() < 0.5 { x.clone() } else { y.clone() },
                };
                let t = rng.f32();
                let v2 = if rng.f32() < 0.35 { between(i, &mix, t, spread, &mut rng) } else { mix };
                v.insert(k.clone(), v2);
            }
            inputs_of(r, &v)
        })
        .collect()
}
/// Steps in which numbers may be `{"$range": [low, high]}` and anything `{"$pick": [a, b, c]}`: one
/// way to fill them in. Returns the steps and what was chosen.
pub fn choose(steps: &Value, t: &mut dyn FnMut() -> f32) -> Result<(Value, Vec<Value>)> {
    fn go(v: &Value, t: &mut dyn FnMut() -> f32, out: &mut Vec<Value>) -> Result<Value> {
        Ok(match v {
            Value::Object(o) if o.contains_key("$range") => {
                let r: Vec<f64> = o["$range"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
                let [lo, hi] = r[..] else { return Err(Error::invalid("$range is [low, high]")) };
                let x = lo + (hi - lo) * t() as f64;
                let whole = o["$range"].as_array().unwrap().iter().all(|x| x.is_i64() || x.is_u64()) && hi - lo >= 2.0;
                let x = if whole { json!(x.round() as i64) } else { json!((x * 1000.0).round() / 1000.0) };
                out.push(x.clone());
                x
            }
            Value::Object(o) if o.contains_key("$pick") => {
                let a = o["$pick"].as_array().filter(|a| !a.is_empty()).ok_or_else(|| Error::invalid("$pick is a list"))?;
                let x = a[((t() * a.len() as f32) as usize).min(a.len() - 1)].clone();
                out.push(x.clone());
                x
            }
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| Ok((k.clone(), go(x, t, out)?))).collect::<Result<_>>()?),
            Value::Array(a) => Value::Array(a.iter().map(|x| go(x, t, out)).collect::<Result<_>>()?),
            v => v.clone(),
        })
    }
    let mut out = vec![];
    Ok((go(steps, t, &mut out)?, out))
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
/// "just now", "5 min ago", for seconds since 1970.
pub fn ago(t: u64) -> String {
    let s = now().saturating_sub(t);
    match s {
        _ if t == 0 => String::new(),
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}
