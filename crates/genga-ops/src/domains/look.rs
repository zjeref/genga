//! Whole looks in one call: light, sky, ink lines and grade that belong together.

use super::stage;
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

struct Look {
    name: &'static str,
    about: &'static str,
    /// name, degrees to the right of the camera, elevation, strength, angular size in degrees, colour
    lights: &'static [(&'static str, f32, f32, f32, f32, &'static str)],
    /// settings of the painted sky, and `fog`
    sky: fn() -> Value,
    /// what differs from the default lines and the neutral grade
    line: fn() -> Value,
    post: fn() -> Value,
}
const LOOKS: &[Look] = &[
    Look {
        name: "day", about: "clear light, crisp shadows, blue sky with white clouds",
        lights: &[("Key", -45.0, 48.0, 3.2, 0.0, "#fff4de")],
        sky: || json!({ "time": "day" }),
        line: || json!({}),
        post: || json!({ "bloom": 0.15, "bloom_threshold": 0.95, "diffusion": 0.06, "saturation": 0.05 }),
    },
    Look {
        name: "golden_hour", about: "low orange sun, violet shadows, glowing edges",
        lights: &[("Key", 62.0, 16.0, 3.0, 0.0, "#ffc38f"), ("Rim", -150.0, 25.0, 1.6, 0.0, "#ffb070")],
        sky: || json!({ "time": "sunset" }),
        line: || json!({ "color": "#3a1512" }),
        post: || json!({ "bloom": 0.35, "bloom_threshold": 0.8, "bloom_color": [1.0, 0.8, 0.6], "diffusion": 0.18, "saturation": 0.06, "lift": [0.012, 0.003, 0.02], "gain": [1.04, 0.95, 0.86] }),
    },
    Look {
        name: "night", about: "blue moonlight, stars, everything dimmed",
        lights: &[("Moon", 50.0, 45.0, 1.4, 0.0, "#c3d3ff")],
        sky: || json!({ "time": "night" }),
        line: || json!({ "color": "#060818" }),
        post: || json!({ "bloom": 0.4, "bloom_threshold": 0.6, "vignette": 0.2, "saturation": -0.1, "lift": [0.0, 0.003, 0.014], "gain": [0.46, 0.58, 0.9] }),
    },
    Look {
        name: "rain", about: "grey soft light, mist, colours washed out",
        lights: &[("Key", -20.0, 72.0, 1.6, 30.0, "#dfe7ee")],
        sky: || json!({ "zenith": "#76838f", "horizon": "#b9c2c9", "ground": "#8a949c", "cloud_color": "#b4bdc5", "cloud_shade": "#7b8791", "clouds": 0.95, "cloud_softness": 0.3, "sun_size": 0.0, "fog": { "start": 8.0, "depth": 70.0, "color": "#a9b4bd" } }),
        line: || json!({ "color": "#141a20" }),
        post: || json!({ "saturation": -0.28, "contrast": -0.05, "diffusion": 0.14, "gain": [0.8, 0.87, 0.95] }),
    },
    Look {
        name: "neon_city", about: "night with pink and cyan light from the sides, strong glow",
        lights: &[("Pink", -62.0, 22.0, 2.4, 0.0, "#ff9ad6"), ("Cyan", 128.0, 18.0, 2.8, 0.0, "#45e6ff")],
        sky: || json!({ "time": "night", "zenith": "#080620", "horizon": "#5a2a80", "ground": "#120a28", "cloud_color": "#6a3f9c", "cloud_shade": "#24164a", "stars": 0.25, "sun_size": 0.0, "fog": { "start": 15.0, "depth": 90.0, "color": "#3a1c66" } }),
        line: || json!({ "color": "#0a0418" }),
        post: || json!({ "bloom": 0.75, "bloom_threshold": 0.55, "bloom_radius": 0.12, "streaks": 0.12, "diffusion": 0.12, "contrast": 0.1, "saturation": 0.18, "vignette": 0.25, "chromatic_aberration": 0.08, "gain": [0.68, 0.62, 0.9] }),
    },
    Look {
        name: "dream", about: "pastel, soft glow over everything, thin violet lines",
        lights: &[("Key", -30.0, 60.0, 2.6, 8.0, "#fff0f5")],
        sky: || json!({ "zenith": "#b9b6f5", "horizon": "#ffe3ec", "ground": "#e8d6ea", "cloud_color": "#fff7fb", "cloud_shade": "#dcc4ec", "clouds": 0.6, "cloud_softness": 0.35, "sun_size": 0.0 }),
        line: || json!({ "color": "#4a2a55", "thickness": 1.5 }),
        post: || json!({ "bloom": 0.55, "bloom_threshold": 0.75, "bloom_radius": 0.15, "bloom_color": [1.0, 0.85, 0.95], "diffusion": 0.45, "contrast": -0.08, "lift": [0.03, 0.015, 0.03] }),
    },
    Look {
        name: "flashback", about: "faded warm colours, bright haze, a little grain",
        lights: &[("Key", -40.0, 45.0, 2.8, 4.0, "#fff1dc")],
        sky: || json!({ "zenith": "#a9b9c6", "horizon": "#efe6d2", "ground": "#c9bfa8", "cloud_color": "#fffaf0", "cloud_shade": "#cfc7b8", "clouds": 0.5, "cloud_softness": 0.3, "sun_size": 0.0 }),
        line: || json!({ "color": "#3a2a20", "thickness": 1.7 }),
        post: || json!({ "saturation": -0.6, "temperature": 0.3, "bloom": 0.4, "bloom_threshold": 0.75, "diffusion": 0.35, "contrast": -0.08, "lift": [0.045, 0.035, 0.02], "film_grain": 0.15, "vignette": 0.3 }),
    },
    Look {
        name: "horror", about: "cold light from below, a red edge, darkness around",
        lights: &[("Key", 28.0, -32.0, 1.8, 0.0, "#d4e8cc"), ("Rim", 150.0, 30.0, 1.8, 0.0, "#c0202c")],
        sky: || json!({ "zenith": "#050608", "horizon": "#1c2622", "ground": "#040505", "cloud_color": "#2c3630", "cloud_shade": "#0c1210", "clouds": 0.75, "sun_size": 0.0, "fog": { "start": 6.0, "depth": 40.0, "color": "#141c18" } }),
        line: || json!({ "color": "#020303", "thickness": 2.6, "wobble": 0.8, "wobble_step": 2, "color_from_surface": 0.2 }),
        post: || json!({ "contrast": 0.25, "saturation": -0.35, "vignette": 0.8, "film_grain": 0.25, "chromatic_aberration": 0.12, "gain": [0.52, 0.62, 0.5] }),
    },
    Look {
        name: "old_film", about: "black and white with a brown tone, grain, dark corners, 4:3",
        lights: &[("Key", -45.0, 45.0, 3.0, 0.0, "#ffffff")],
        sky: || json!({ "time": "day" }),
        line: || json!({ "color": "#100c08", "color_from_surface": 0.0 }),
        post: || json!({ "saturation": -1.0, "gain": [1.02, 0.93, 0.78], "lift": [0.012, 0.008, 0.004], "film_grain": 0.55, "vignette": 0.6, "contrast": 0.15, "bloom": 0.2, "bloom_threshold": 0.8, "letterbox": 1.3333 }),
    },
    Look {
        name: "comic", about: "thick black lines, dots in the shadows, loud flat colours",
        lights: &[("Key", -50.0, 45.0, 3.2, 0.0, "#ffffff")],
        sky: || json!({ "zenith": "#ffc928", "horizon": "#ffe680", "ground": "#ffd850", "clouds": 0.0, "sun_size": 0.0 }),
        line: || json!({ "color": "#000000", "thickness": 3.6, "color_from_surface": 0.0, "pressure": 1.0, "inner": 0.6 }),
        post: || json!({ "halftone": 0.65, "halftone_scale": 7.0, "saturation": 0.3, "contrast": 0.18 }),
    },
    Look {
        name: "pencil", about: "graphite on paper: dark lines that tremble, light grey tones",
        lights: &[("Key", -45.0, 50.0, 3.0, 0.0, "#ffffff")],
        sky: || json!({ "zenith": "#ffffff", "horizon": "#ffffff", "ground": "#ffffff", "clouds": 0.0, "sun_size": 0.0 }),
        line: || json!({ "color": "#2c2c30", "thickness": 1.8, "color_from_surface": 0.0, "wobble": 1.2, "wobble_step": 3, "pressure": 1.2, "inner": 0.8, "crease_angle": 0.7 }),
        post: || json!({ "saturation": -1.0, "lift": [0.035, 0.035, 0.034], "gain": [1.35, 1.35, 1.32], "paper": 0.6 }),
    },
    Look {
        name: "watercolour", about: "pale washes on rough paper, thin coloured lines",
        lights: &[("Key", -40.0, 52.0, 2.8, 6.0, "#fff8ec")],
        sky: || json!({ "zenith": "#a4c9e8", "horizon": "#f4efe2", "ground": "#e6dfcd", "cloud_color": "#fffdf8", "cloud_shade": "#cdd6e4", "clouds": 0.55, "cloud_softness": 0.45, "sun_size": 0.0 }),
        line: || json!({ "color": "#4a3c38", "thickness": 1.3, "color_from_surface": 1.0, "wobble": 0.6, "wobble_step": 4, "pressure": 1.0 }),
        post: || json!({ "paper": 1.0, "diffusion": 0.16, "saturation": -0.05, "contrast": -0.1, "lift": [0.05, 0.045, 0.04] }),
    },
];
/// what the lights of a look are called
const PREFIX: &str = "Look ";

/// Give the whole picture a look in one call: light from the right sides, sky, ink lines, glow and colour grade. The next call replaces everything the one before did; preset "none" takes it off again.
///
/// Presets: day, golden_hour, night, rain, neon_city, dream, flashback, horror, old_film, comic, pencil, watercolour (look.presets describes them). With `frame_start` and `frame_end` only that shot changes: everything is keyed, before and after the scene looks as it did. Suns that are there are switched off, lamps in the scene stay on. Made for render.settings {"engine": "TOON"}.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Apply {
    preset: String,
    /// first and last frame of the shot; without them the look is for the whole scene
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    /// frames it takes to change over at the start and the end of the shot; default 0 = a cut
    #[serde(default)]
    blend: f32,
    /// how much of the grade and the glow, 0..1 (default 1)
    strength: Option<f32>,
    /// default true: put up its lights
    lights: Option<bool>,
    /// default true: change sky and fog
    world: Option<bool>,
    /// default true: change the ink lines
    lines: Option<bool>,
    /// default true: change glow and colours
    grade: Option<bool>,
}
type Change = (Kind, String, String, Value);

fn apply(s: &mut Session, p: Apply) -> Result<Value> {
    let none = p.preset == "none";
    let look = LOOKS.iter().find(|l| l.name == p.preset);
    if look.is_none() && !none {
        return Err(Error::not_found("look", &p.preset, LOOKS.iter().map(|l| l.name).chain(["none"])));
    }
    let shot = match (p.frame_start, p.frame_end) {
        (None, None) => None,
        (a, b) => {
            let (a, b) = (a.unwrap_or(s.doc.scene.frame_start as f32), b.unwrap_or(s.doc.scene.frame_end as f32));
            if !(a <= b && a.is_finite() && b.is_finite()) {
                return Err(Error::invalid(format!("the shot ends (frame_end {b}) before it starts (frame_start {a})")));
            }
            Some((a.round(), b.round()))
        }
    };
    let strength = p.strength.unwrap_or(1.0).clamp(0.0, 1.0);
    let (lights, world, lines, grade) = (p.lights.unwrap_or(true), p.world.unwrap_or(true), p.lines.unwrap_or(true), p.grade.unwrap_or(true));
    let mut changes: Vec<Change> = vec![];
    let mut made = vec![];

    if lights {
        made = relight(s, look, shot, &mut changes)?;
    }
    if let (true, Some(l)) = (world, look) {
        sky(s, (l.sky)(), shot.is_some(), &mut changes)?;
    }
    let scene = |path: String, v: Value| (Kind::Scene, String::new(), path, v);
    let empty = || json!({});
    if lines {
        let own = LineSettings::default();
        let v = with(&own, look.map_or_else(empty, |l| (l.line)()))?;
        changes.extend(v.into_iter().filter(|x| x.0 != "mode").map(|(k, v)| scene(format!("line.{k}"), v)));
    }
    if grade {
        let own = serde_json::to_value(PostSettings::default())?;
        for (k, v) in with(&PostSettings::default(), look.map_or_else(empty, |l| (l.post)()))? {
            // sizes and thresholds are not amounts
            let part = !matches!(&*k, "bloom_threshold" | "bloom_radius" | "bloom_color" | "halftone_scale" | "letterbox" | "posterize");
            changes.push(scene(format!("post.{k}"), if part { between(&own[&k], &v, strength) } else { v }));
        }
    }

    let mut keyed = 0;
    match shot {
        None => {
            for (kind, name, path, v) in &changes {
                // what was keyed before would win
                unkey(s, *kind, name, path)?;
                let old = props::get(&s.doc, *kind, name, path)?;
                if old != *v {
                    props::set(&mut s.doc, *kind, name, path, v.clone())?;
                }
            }
        }
        Some(shot) => {
            for c in changes {
                keyed += key(s, c, shot, p.blend.max(0.0).round())? as usize;
            }
        }
    }
    if !none && s.doc.scene.render.engine != Engine::Toon {
        s.note("looks are made for the anime engine: render.settings {\"engine\": \"TOON\"}");
    }
    if p.preset == "rain" {
        s.note("falling drops: particles.add {\"preset\": \"rain\"}");
    }
    Ok(json!({ "preset": p.preset, "about": look.map(|l| l.about), "lights": made, "frames": shot.map(|s| [s.0, s.1]), "keyed": keyed }))
}

/// The settings `own` with `other` written over them; colours may be "#rrggbb".
fn with<T: serde::Serialize>(own: &T, other: Value) -> Result<serde_json::Map<String, Value>> {
    let Value::Object(mut m) = serde_json::to_value(own)? else { return Err(Error::other("settings are not an object")) };
    for (k, v) in other.as_object().into_iter().flatten() {
        let v = if v.is_string() { json!(color::parse_color(v)?) } else { v.clone() };
        m.insert(k.clone(), v);
    }
    Ok(m)
}
fn between(a: &Value, b: &Value, t: f32) -> Value {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.iter().zip(b).map(|(a, b)| between(a, b, t)).collect(),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => json!((a + (b - a) * t as f64) as f32),
            _ => b.clone(),
        },
    }
}

/// Switch the suns off and put up the lights of the look.
fn relight(s: &mut Session, look: Option<&Look>, shot: Option<(f32, f32)>, changes: &mut Vec<Change>) -> Result<Vec<String>> {
    let of_kind = |s: &Session, sun: bool| -> Vec<(String, String)> {
        s.doc.objects.iter().filter_map(|(n, o)| match &o.data {
            ObjectData::Light(l) => Some((n.clone(), l.clone())),
            _ => None,
        }).filter(|(_, l)| s.doc.light(l).is_ok_and(|l| (l.kind == LightKind::Sun) == sun)).collect()
    };
    let mine = |n: &str| n.starts_with(PREFIX);
    let suns = of_kind(s, true);
    if shot.is_none() {
        let old: Vec<&String> = suns.iter().map(|x| &x.0).filter(|n| mine(n)).collect();
        if !old.is_empty() {
            s.sub("object.delete", json!({ "objects": old }))?;
        }
        let others: Vec<&String> = suns.iter().map(|x| &x.0).filter(|n| !mine(n)).collect();
        let off = look.is_some();
        let turn: Vec<&String> = others.into_iter().filter(|n| s.doc.objects[*n].hide_render != off).collect();
        if !turn.is_empty() {
            s.sub("object.hide", json!({ "objects": turn, "hide": off }))?;
            s.note(format!("{} {}", if off { "switched off" } else { "switched on again:" }, turn.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")));
        }
    } else {
        changes.extend(suns.into_iter().map(|(_, l)| (Kind::Light, l, "energy".to_string(), json!(0.0))));
    }
    let Some(look) = look else { return Ok(vec![]) };

    // front = where the camera is
    let frame = shot.map_or(s.doc.scene.frame_current, |f| f.0);
    let camera = s.eval_at(frame).camera.as_ref().map(|c| Vec3::from(c.transform.translation));
    let (b, ..) = stage(s, None)?;
    let (c, r) = (b.center(), (b.size().length() * 0.5).clamp(0.3, 50.0));
    let front = camera.map(|k| k - c).filter(|d| d.truncate().length() > 1e-3).unwrap_or(Vec3::NEG_Y);
    let front = front.y.atan2(front.x);
    let mut made = vec![];
    for (name, right, up, energy, size, rgb) in look.lights {
        let (a, e) = (front + right.to_radians(), up.to_radians());
        let at = c + vec3(a.cos() * e.cos(), a.sin() * e.cos(), e.sin()) * (r * 5.0);
        let out = s.sub("light.add", json!({ "type": "SUN", "name": format!("{PREFIX}{name}"), "location": at, "target": c, "collection": "Lights", "energy": energy, "angle": size, "color": rgb }))?;
        let n = out["objects"][0]["name"].as_str().unwrap_or_default().to_string();
        if let (Some(_), ObjectData::Light(l)) = (shot, &s.doc.object(&n)?.data) {
            // dark before and after
            let l = l.clone();
            s.doc.light_mut(&l)?.energy = 0.0;
            changes.push((Kind::Light, l, "energy".into(), json!(energy)));
        }
        made.push(n);
    }
    s.doc.selection.objects.clear();
    s.doc.selection.active = None;
    Ok(made)
}

/// The painted sky; for a shot its colours are keyed.
fn sky(s: &mut Session, mut v: Value, shot: bool, changes: &mut Vec<Change>) -> Result<()> {
    let fog = v.as_object_mut().and_then(|o| o.remove("fog"));
    // the sun in the sky stands where the first light comes from
    if !shot {
        let sun = s.doc.objects.iter().find(|(n, o)| n.starts_with(PREFIX) && matches!(o.data, ObjectData::Light(_))).map(|(_, o)| o.location);
        let c = stage(s, None)?.0.center();
        if let Some(d) = sun.map(|l| l - c).filter(|d| d.z > 0.0 && d.truncate().length() > 1e-3) {
            v["rotation"] = json!(d.x.atan2(d.y).to_degrees());
            v["elevation"] = json!(d.z.atan2(d.truncate().length()).to_degrees());
        }
        let old = s.doc.scene.world.clone();
        if let Some(w) = &old {
            // colours that were keyed for the old sky
            s.doc.world_mut(w)?.animation = AnimData::default();
        }
        s.sub("world.set", json!({ "anime": v, "strength": 1.0, "fog": fog.unwrap_or(json!(false)) }))?;
        return Ok(());
    }
    // what the look wants, made in a document of its own
    let mut other = Session::new();
    other.doc.scene_mut().world = None;
    other.sub("world.set", json!({ "anime": v }))?;
    let sky_of = |d: &Doc| -> Option<(String, String)> {
        let w = d.scene.world.clone()?;
        let n = d.world(&w).ok()?.node_tree.find("GengaSkyAnime").map(|n| n.0.clone())?;
        Some((w, n))
    };
    let Some((from, node)) = sky_of(&other.doc) else { return Ok(()) };
    let want = other.doc.world(&from)?.node_tree.nodes[&node].inputs.clone();
    let have = match sky_of(&s.doc) {
        Some(h) => Some(h),
        None => plain(s)?,
    };
    let Some((w, n)) = have else {
        s.note("the background stays as it is: only a painted sky or a plain colour can change for one shot; start with world.set {\"anime\": \"day\"} for the whole scene");
        return Ok(());
    };
    for name in want.keys() {
        let path = format!("node_tree.nodes[{}].inputs[{}].default_value", props::quote(&n), props::quote(name));
        let from_path = format!("node_tree.nodes[{}].inputs[{}].default_value", props::quote(&node), props::quote(name));
        if let Ok(v) = props::get(&other.doc, Kind::World, &from, &from_path) && props::get_numbers(&s.doc, Kind::World, &w, &path).is_ok() {
            changes.push((Kind::World, w.clone(), path, v));
        }
    }
    Ok(())
}
/// Turn a world of one colour into a painted sky that looks the same.
fn plain(s: &mut Session) -> Result<Option<(String, String)>> {
    let Some(w) = s.doc.scene.world.clone() else {
        s.sub("world.set", json!({ "color": [0.05, 0.05, 0.05] }))?;
        return plain(s);
    };
    let tree = &s.doc.world(&w)?.node_tree;
    let Some(bg) = tree.main_shader() else { return Ok(None) };
    if tree.links.iter().any(|l| l.to_node == bg) {
        return Ok(None);
    }
    let get = |i: &str| props::get(&s.doc, Kind::World, &w, &format!("node_tree.nodes[{}].inputs[{}].default_value", props::quote(&bg), props::quote(i)));
    let (c, k) = (get("Color")?, get("Strength")?);
    s.sub("world.set", json!({ "anime": { "zenith": c, "horizon": c, "ground": c, "cloud_color": c, "cloud_shade": c, "sun_color": c, "clouds": 0.0, "sun_size": 0.0, "stars": 0.0 }, "strength": k }))?;
    Ok(s.doc.world(&w)?.node_tree.find("GengaSkyAnime").map(|n| (w.clone(), n.0.clone())))
}

fn action_of(s: &Session, kind: Kind, name: &str) -> Option<String> {
    match kind {
        Kind::Scene => s.doc.scene.animation.action.clone(),
        Kind::World => s.doc.world(name).ok()?.animation.action.clone(),
        Kind::Light => s.doc.light(name).ok()?.animation.action.clone(),
        _ => None,
    }
}
fn unkey(s: &mut Session, kind: Kind, name: &str, path: &str) -> Result<()> {
    if let Some(a) = action_of(s, kind, name) && s.doc.action(&a)?.fcurves.iter().any(|c| c.data_path == path) {
        s.doc.action_mut(&a)?.fcurves.retain(|c| c.data_path != path);
    }
    Ok(())
}
/// Hold a value during the shot; before and after it is what it was. False if it is that anyway.
fn key(s: &mut Session, (kind, name, path, v): Change, (from, to): (f32, f32), blend: f32) -> Result<bool> {
    // switches cannot be keyed
    let Ok(now) = props::get_numbers(&s.doc, kind, &name, &path) else { return Ok(false) };
    if v.is_boolean() {
        return Ok(false);
    }
    let list = |v: &Value| -> Vec<f32> { v.as_array().map_or_else(|| vec![v], |a| a.iter().collect()).iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect() };
    let want = list(&v);
    let curves = match action_of(s, kind, &name) {
        Some(a) => (0..now.len()).map(|i| s.doc.action(&a).ok().and_then(|x| x.curve(&path, i as u32).cloned())).collect(),
        None => vec![None; now.len()],
    };
    let at = |f: f32| -> Vec<f32> { curves.iter().zip(&now).map(|(c, v)| c.as_ref().map_or(*v, |c| c.eval(f))).collect() };
    let (before, after) = (at(from - 1.0), at(to + 1.0));
    let near = |a: &[f32]| a.len() == want.len() && a.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6);
    if want.len() != now.len() || near(&before) && near(&after) && curves.iter().all(|c| c.is_none()) {
        return Ok(false);
    }
    let what = |mut p: Value| {
        p["path"] = json!(path);
        p["kind"] = json!(kind.label());
        if !name.is_empty() {
            p["name"] = json!(name);
        }
        p
    };
    if curves.iter().any(|c| c.is_some()) {
        s.sub("anim.unkey", what(json!({ "frame_start": from, "frame_end": to }))).ok();
    }
    let blend = blend.min(((to - from) * 0.5).floor());
    let how = if blend > 0.0 { "linear" } else { "hold" };
    let row = |f: f32, v: &[f32], how: &str| -> Value { [json!(f)].into_iter().chain(v.iter().map(|x| json!(x))).chain([json!(how)]).collect() };
    let mut keys = vec![row(from - 1.0, &before, how), row(from + blend, &want, "hold")];
    if blend > 0.0 {
        keys.push(row(to - blend, &want, "linear"));
    }
    keys.push(row(to + 1.0, &after, "hold"));
    s.sub("anim.keys", what(json!({ "keys": keys })))?;
    Ok(true)
}

/// The looks of look.apply and what they are like.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Presets {}
fn presets(_: &mut Session, _: Presets) -> Result<Value> {
    Ok(json!({ "looks": LOOKS.iter().map(|l| (l.name.to_string(), json!(l.about))).collect::<serde_json::Map<_, _>>() }))
}

/// Make a model character read like a drawing: cel shading where its file has none, lines between locks of hair, brows and eyes that show through the fringe, an even light on the face. Done by file.import for VRM characters; call it again with other numbers to change it, or with 0 to switch a part off.
///
/// It finds face, hair and eyes by the names of the materials; say which they are if it does not.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Character {
    /// characters (default: every skeleton with a face or hair)
    objects: Option<Names>,
    /// colour of the shade: 0 = as in the file, 1 = worked out from each colour. Default: 1 where the file has the same colour for light and shade
    shade: Option<f32>,
    /// keep the normal maps of the file (default false): wrinkles in them tear the border between light and shade into pieces
    normal_maps: Option<bool>,
    /// width of the border between light and shade, 0 = a hard edge (default 0.04); null leaves the file's
    border: Option<f32>,
    /// cast shadows as an animator draws them (default true): small gaps closed, a fold throws none on what is right beside it, on the face only the fringe; false = exactly as they fall
    simple_shadows: Option<bool>,
    /// width of lines in the hair compared to others (default 0.6)
    hair_lines: Option<f32>,
    /// how much brows and lashes show through hair in front of them, 0..1 (default 0.55)
    through_hair: Option<f32>,
    /// 0..1: how evenly light falls on the face, instead of along every bump of the mesh (default 0.85)
    face: Option<f32>,
    /// materials of the face's skin, "*" allowed
    face_materials: Option<Names>,
    /// other skin: its shade is rose instead of grey
    skin_materials: Option<Names>,
    hair_materials: Option<Names>,
    /// brows, lashes, eyelids: what shows through hair
    eye_materials: Option<Names>,
}
/// After an import: what a character file cannot say.
pub(super) fn drawn(s: &mut Session, objects: Vec<String>) {
    character(s, Character { objects: Some(Names::Many(objects)), ..Default::default() }).ok();
}
fn character(s: &mut Session, p: Character) -> Result<Value> {
    // meshes and what they wear
    let all = match &p.objects {
        Some(o) => s.targets(Some(o))?,
        None => s.doc.objects.iter().filter(|(_, o)| matches!(&o.data, ObjectData::Armature(a) if s.doc.armature(a).is_ok_and(|a| !a.humanoid.is_empty()))).map(|x| x.0.clone()).collect(),
    };
    let mut meshes: IndexSet<String> = IndexSet::new();
    for o in all.iter().flat_map(|o| s.doc.with_descendants(o)) {
        if let ObjectData::Mesh(m) = &s.doc.object(&o)?.data {
            meshes.insert(m.clone());
        }
    }
    if meshes.is_empty() {
        return Err(Error::invalid("there is no character: `objects` takes the skeleton or the meshes of one (file.import brings in .vrm files)"));
    }
    let worn: IndexSet<String> = meshes.iter().flat_map(|m| s.doc.meshes[m].materials.iter().flatten().cloned().collect::<Vec<_>>()).collect();
    let is = |n: &str, words: &[&str]| { let n = n.to_lowercase(); words.iter().any(|w| n.contains(w)) };
    let given = |names: &Option<Names>, guess: &dyn Fn(&str) -> bool| -> IndexSet<String> {
        match names {
            Some(g) => worn.iter().filter(|n| g.list().iter().any(|g| matches(g, n))).cloned().collect(),
            None => worn.iter().filter(|n| guess(n)).cloned().collect(),
        }
    };
    let eye_parts = ["brow", "lash", "eyeline", "eyelid", "mayu", "matuge", "matsuge"];
    let hair = given(&p.hair_materials, &|n| is(n, &["hair", "kami", "fringe", "bangs"]) && !is(n, &["hairband", "accessor"]));
    let eyes = given(&p.eye_materials, &|n| is(n, &eye_parts));
    let face = given(&p.face_materials, &|n| is(n, &["face", "kao"]) && !is(n, &["mouth", "eye", "brow", "lash"]));

    let skin = given(&p.skin_materials, &|n| is(n, &["skin", "body", "face", "hada", "kao", "neck", "arm", "leg"]) && !is(n, &["cloth", "wear", "suit", "shoe", "armor", "mouth", "eye", "brow", "lash"]));

    let mut shaded = 0;
    for n in &worn {
        let mut m = (**s.doc.material(n)?).clone();
        let Some(k) = m.node_tree.surface().filter(|x| x.1.kind == "GengaToon").map(|x| x.0.clone()) else { continue };
        let before = m.clone();
        let t = &mut m.node_tree;
        let from = |t: &NodeTree, i: &str| t.input_link(&k, i).map(|l| (l.from_node.clone(), l.from_socket.clone()));
        let own = match (from(t, "Color"), from(t, "Shade Color")) {
            (Some(a), Some(b)) => a != b,
            (None, None) => t.nodes[&k].inputs.get("Color").map(|c| c.as_rgba()) != t.nodes[&k].inputs.get("Shade Color").map(|c| c.as_rgba()),
            _ => true,
        };
        let flat = is(n, &["eye", "mouth", "brow", "lash"]) && !face.contains(n);
        let auto = if flat { 0.0 } else { p.shade.unwrap_or(if own { 0.0 } else { 1.0 }).clamp(0.0, 1.0) };
        let node = t.node_mut(&k)?;
        let value = |node: &Node, i: &str| node.inputs.get(i).map_or(0.0, |v| v.as_f32());
        node.set_input("Auto Shade", &json!(auto))?;
        node.set_input("Simple Shadows", &json!(if p.simple_shadows == Some(false) { 0.0 } else if face.contains(n) { 1.0 } else { 0.5 }))?;
        if auto > 0.0 {
            shaded += 1;
            // lit from every side in the file, because light and shade were the same
            if !own && value(node, "Shade Shift") > 0.0 {
                node.set_input("Shade Shift", &json!(0.0))?;
            }
            node.set_input("Shade Softness", &json!(p.border.unwrap_or(0.04).clamp(0.0, 1.0)))?;
            if skin.contains(n) || face.contains(n) {
                skin_shade(t, &k, auto)?;
            }
        } else if let Some(b) = p.border.filter(|_| !flat) {
            node.set_input("Shade Softness", &json!(b.clamp(0.0, 1.0)))?;
        }
        if p.normal_maps != Some(true) {
            t.unlink(&k, "Normal");
            t.prune();
        }
        if hair.contains(n) {
            let node = t.node_mut(&k)?;
            let through = p.through_hair.unwrap_or(0.55).clamp(0.0, 1.0);
            node.set_input("See Through", &json!(through))?;
            if p.hair_lines.is_some() || value(node, "Outline Width") <= 0.0 {
                node.set_input("Outline Width", &json!(p.hair_lines.unwrap_or(0.6).max(0.0)))?;
                t.unlink(&k, "Outline Width");
            }
        }
        m.show_through = eyes.contains(n);
        if m != before {
            *s.doc.material_mut(n)? = m;
        }
    }

    let even = p.face.unwrap_or(0.85).clamp(0.0, 1.0);
    let mut evened = 0;
    for name in &meshes {
        let mesh = s.doc.meshes[name].clone();
        let slots: Vec<u32> = mesh.materials.iter().enumerate().filter(|(_, m)| m.as_ref().is_some_and(|m| face.contains(m))).map(|x| x.0 as u32).collect();
        if slots.is_empty() || (even == 0.0 && p.face.is_none()) {
            continue;
        }
        let (n, c) = even_face(&mesh, &slots, even);
        evened += c;
        s.doc.mesh_mut(name)?.corner_normals = n.into();
    }
    for (what, found) in [("face", &face), ("hair", &hair), ("eye", &eyes)] {
        if found.is_empty() {
            s.note(format!("no material is called anything like \"{what}\"; say which ones with {what}_materials"));
        }
    }
    Ok(json!({ "meshes": meshes, "face": face, "hair": hair, "eyes": eyes, "shaded_materials": shaded, "face_corners": evened }))
}

/// Skin in the shade: the same colour or picture, rosier.
fn skin_shade(t: &mut NodeTree, toon: &str, amount: f32) -> Result<()> {
    let tint = [0.90, 0.65, 0.66].map(|c| 1.0 + (c - 1.0) * amount);
    let feed = t.input_link(toon, "Color").map(|l| (l.from_node.clone(), l.from_socket.clone()));
    let node = t.node_mut(toon)?;
    node.set_input("Auto Shade", &json!(0.0))?;
    let Some((from, socket)) = feed else {
        let c = node.inputs["Color"].as_rgba();
        return node.set_input("Shade Color", &json!([c[0] * tint[0], c[1] * tint[1], c[2] * tint[2], c[3]]));
    };
    let mut mul = Node::new("ShaderNodeMix")?;
    mul.set_prop("blend_type", &json!("MULTIPLY"))?;
    mul.set_input("Factor", &json!(1.0))?;
    mul.set_input("B", &json!(tint))?;
    let mul = t.add(mul);
    t.link(&from, &socket, &mul, "A")?;
    t.link(&mul, "Result", toon, "Shade Color")
}

/// Normals of a face as if it were an egg, with some of the real ones around the nose. Characters look
/// along -Y at rest.
fn even_face(m: &Mesh, slots: &[u32], amount: f32) -> (Vec<Vec3>, usize) {
    // from the surface itself, so that doing it twice changes nothing
    let real = corner_normals(&Mesh { corner_normals: Buf::new(), ..m.clone() });
    let mut out = corner_normals(m);
    let faces: Vec<usize> = (0..m.face_count()).filter(|f| slots.contains(&m.material_of(*f))).collect();
    let corners = || faces.iter().flat_map(|f| m.face_range(*f));
    let at = |c: usize| m.positions[m.corner_verts[c] as usize];
    let b = Aabb::from_points(&corners().map(at).collect::<Vec<_>>());
    let half = b.size() * 0.5;
    if half.min_element() <= 0.0 {
        return (out, 0);
    }
    // the tip of the nose: furthest forward near the middle
    let nose = corners().map(at).filter(|p| (p.x - b.center().x).abs() < half.x * 0.2 && (p.z - b.center().z).abs() < half.z * 0.6).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or(b.center());
    // the face is the front of a head that goes on behind it
    let middle = vec3(b.center().x, b.min.y + half.x * 1.15, b.center().z + half.z * 0.1);
    for c in corners() {
        let d = at(c) - middle;
        // little up and down, so that the border of the shade runs from the forehead to the chin
        let egg = vec3(d.x, d.y, d.z * 0.45).normalize_or(real[c]);
        let near = at(c).distance(nose) / (half.z * 0.24);
        let k = amount * (1.0 - 0.45 * (-near * near).exp());
        // the back of the head and the ears keep theirs
        let k = k * smooth(-0.35, 0.1, real[c].dot(egg));
        out[c] = real[c].lerp(egg, k).normalize_or(real[c]);
    }
    let n = corners().count();
    (out, n)
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How the TOON engine draws things whose material is not Anime Toon: "painted" (default: soft tones with brush strokes, like a painted background), "cel" (flat tones and ink lines like a character) or "traced" (path traced with real light, behind the drawn things).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Style {
    #[schemars(extend("enum" = ["painted", "cel", "traced"]))]
    style: String,
    /// default: everything that is not Anime Toon
    objects: Option<Names>,
    materials: Option<Names>,
}
fn style(s: &mut Session, p: Style) -> Result<Value> {
    let to = match &*p.style.to_lowercase() {
        "painted" => AnimeStyle::Painted,
        "cel" => AnimeStyle::Cel,
        "traced" => AnimeStyle::Traced,
        o => return Err(Error::not_found("style", o, ["painted", "cel", "traced"])),
    };
    let mut names: IndexSet<String> = IndexSet::new();
    if let Some(o) = &p.objects {
        for o in s.targets(Some(o))? {
            for k in s.doc.with_descendants(&o) {
                let o = s.doc.object(&k)?;
                let own = match &o.data {
                    ObjectData::Mesh(m) => s.doc.mesh(m)?.materials.clone(),
                    ObjectData::Curve(m) => s.doc.curve(m)?.materials.clone(),
                    ObjectData::Font(m) => s.doc.text(m)?.materials.clone(),
                    _ => continue,
                };
                names.extend((0..own.len().max(o.materials.len())).filter_map(|i| o.material_slot(&own, i)).map(String::from));
            }
        }
    }
    if let Some(m) = &p.materials {
        names.extend(super::material::materials(&s.doc, m)?);
    }
    if p.objects.is_none() && p.materials.is_none() {
        names.extend(s.doc.materials.keys().cloned());
    }
    names.retain(|n| s.doc.materials.get(n).is_some_and(|m| m.node_tree.surface().is_none_or(|x| x.1.kind != "GengaToon")));
    if names.is_empty() {
        s.note("nothing to change: these things have no material, or an Anime Toon one, which is always drawn");
    }
    for n in &names {
        if s.doc.materials[n].anime_style != to {
            s.doc.material_mut(n)?.anime_style = to;
        }
    }
    Ok(json!({ "style": p.style, "materials": names }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("look.apply", apply);
    r.op("look.presets", presets);
    r.op("look.character", character);
    r.op("look.style", style);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call(s: &mut Session, op: &str, p: Value) -> Value {
        s.call(op, p).unwrap_or_else(|e| panic!("{op}: {e}")).result
    }
    #[test]
    fn every_look_applies_and_goes_away_again() {
        let mut s = Session::new();
        call(&mut s, "light.add", json!({ "type": "SUN", "name": "Mine" }));
        let (line, post) = (s.doc.scene.line.clone(), s.doc.scene.post.clone());
        for l in LOOKS {
            call(&mut s, "look.apply", json!({ "preset": l.name }));
            let mine = s.doc.objects.keys().filter(|n| n.starts_with(PREFIX)).count();
            assert_eq!(mine, l.lights.len(), "{}: the lights of the look before must go", l.name);
            assert!(s.doc.objects["Mine"].hide_render);
            assert_ne!(s.doc.scene.post, post, "{}", l.name);
            for (k, v) in (l.post)().as_object().unwrap() {
                let now = props::get_numbers(&s.doc, Kind::Scene, "", &format!("post.{k}")).unwrap();
                let want: Vec<f32> = v.as_array().map_or_else(|| vec![v.as_f64().unwrap() as f32], |a| a.iter().map(|x| x.as_f64().unwrap() as f32).collect());
                assert_eq!(now, want, "{} {k}", l.name);
            }
        }
        call(&mut s, "look.apply", json!({ "preset": "none" }));
        assert_eq!((&s.doc.scene.line, &s.doc.scene.post), (&line, &post));
        assert!(!s.doc.objects["Mine"].hide_render && !s.doc.objects.keys().any(|n| n.starts_with(PREFIX)));
        assert!(s.call("look.apply", json!({ "preset": "sunny" })).unwrap_err().to_string().contains("golden_hour"));
    }
    #[test]
    fn a_character_gets_shade_lines_and_an_even_face() {
        let mut s = Session::new();
        call(&mut s, "object.add", json!({ "type": "sphere", "name": "Head", "smooth": true }));
        call(&mut s, "material.add", json!({ "name": "Face_SKIN", "preset": "toon", "color": "#ffe0d0", "objects": "Head" }));
        call(&mut s, "object.add", json!({ "type": "sphere", "name": "Fringe" }));
        call(&mut s, "material.add", json!({ "name": "Hair", "preset": "toon", "color": "#334488", "objects": "Fringe" }));
        call(&mut s, "object.add", json!({ "type": "plane", "name": "Brows" }));
        call(&mut s, "material.add", json!({ "name": "Brow", "preset": "toon", "color": "#222233", "objects": "Brows" }));
        let set = |s: &mut Session, m: &str, i: &str, v: Value| s.doc.material_mut(m).map(|m| { let k = m.node_tree.surface().unwrap().0.clone(); m.node_tree.node_mut(&k).unwrap().set_input(i, &v).unwrap(); }).unwrap();
        let get = |s: &Session, m: &str, i: &str| s.doc.materials[m].node_tree.surface().unwrap().1.inputs[i].as_f32();
        // light and shade the same, as VRoid writes them
        let c = s.doc.materials["Face_SKIN"].node_tree.surface().unwrap().1.inputs["Color"].as_rgba();
        set(&mut s, "Face_SKIN", "Shade Color", json!(c));
        set(&mut s, "Face_SKIN", "Shade Shift", json!(1.0));
        set(&mut s, "Hair", "Outline Width", json!(0.0));
        let all = json!(["Head", "Fringe", "Brows"]);
        let r = call(&mut s, "look.character", json!({ "objects": all }));
        assert_eq!((r["face"][0].as_str(), r["hair"][0].as_str(), r["eyes"][0].as_str()), (Some("Face_SKIN"), Some("Hair"), Some("Brow")));
        assert_eq!((get(&s, "Face_SKIN", "Auto Shade"), get(&s, "Face_SKIN", "Shade Shift"), get(&s, "Hair", "Auto Shade")), (0.0, 0.0, 0.0));
        let shade = s.doc.materials["Face_SKIN"].node_tree.surface().unwrap().1.inputs["Shade Color"].as_rgba();
        assert!((shade[0] / c[0] - 0.90).abs() < 1e-3 && (shade[1] / c[1] - 0.65).abs() < 1e-3, "rosy shade on skin");
        assert!((get(&s, "Hair", "Outline Width") - 0.6).abs() < 1e-6 && (get(&s, "Hair", "See Through") - 0.55).abs() < 1e-6 && s.doc.materials["Brow"].show_through);
        let m = |s: &Session| match &s.doc.objects["Head"].data { ObjectData::Mesh(m) => s.doc.meshes[m].clone(), _ => panic!() };
        let one = m(&s);
        assert_eq!(one.corner_normals.len(), one.corner_count());
        assert!(one.corner_normals.iter().all(|n| (n.length() - 1.0).abs() < 1e-4));
        call(&mut s, "look.character", json!({ "objects": all }));
        assert_eq!(m(&s).corner_normals, one.corner_normals, "twice is the same as once");
        assert!(s.call("look.character", json!({})).unwrap_err().to_string().contains("character"));
        call(&mut s, "material.add", json!({ "name": "Wall", "color": "#998877" }));
        assert_eq!(call(&mut s, "look.style", json!({ "style": "traced" }))["materials"].as_array().unwrap().iter().filter(|n| *n == "Wall").count(), 1);
        assert!(s.doc.materials["Wall"].anime_style == AnimeStyle::Traced && s.doc.materials["Hair"].anime_style == AnimeStyle::Painted);
    }
    #[test]
    fn a_shot_has_its_own_look() {
        let mut s = Session::new();
        call(&mut s, "light.add", json!({ "type": "SUN", "name": "Mine", "energy": 3 }));
        call(&mut s, "world.set", json!({ "color": "#336699" }));
        let calm = s.doc.scene.post.clone();
        call(&mut s, "look.apply", json!({ "preset": "night", "frame_start": 25, "frame_end": 48 }));
        call(&mut s, "look.apply", json!({ "preset": "dream", "frame_start": 49, "frame_end": 60 }));
        let mut at = |f: f32| {
            let e = s.eval_at(f);
            let sun = |n: &str| e.lights.iter().filter(|l| l.object.starts_with(n)).map(|l| l.light.energy).sum::<f32>();
            (e.scene.post.clone(), sun("Mine"), sun(PREFIX), e.scene.line.thickness)
        };
        for f in [1.0, 24.0, 61.0, 90.0] {
            let (post, mine, look, _) = at(f);
            assert_eq!((post, mine, look), (calm.clone(), 3.0, 0.0), "frame {f}");
        }
        let (night, dream) = (at(25.0), at(60.0));
        assert_eq!(night, at(48.0));
        assert_eq!(dream, at(49.0));
        assert!(night.0.gain == [0.46, 0.58, 0.9] && night.1 == 0.0 && (night.2 - 1.4).abs() < 1e-6, "{night:?}");
        assert!(dream.0.diffusion == 0.45 && dream.3 == 1.5 && (dream.2 - 2.6).abs() < 1e-6, "{dream:?}");
        let zenith = |s: &mut Session, f: f32| {
            let e = s.eval_at(f);
            let t = &e.world.as_ref().unwrap().node_tree;
            serde_json::to_value(&t.nodes[t.find("GengaSkyAnime").unwrap().0].inputs["Zenith Color"]).unwrap()
        };
        assert!(zenith(&mut s, 24.0) == zenith(&mut s, 61.0) && zenith(&mut s, 24.0) != zenith(&mut s, 30.0));
        assert!(s.call("look.apply", json!({ "preset": "day", "frame_start": 9, "frame_end": 3 })).is_err());
    }
}
