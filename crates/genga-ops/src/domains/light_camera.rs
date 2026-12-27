//! Lights, cameras and the world around the scene.

use crate::{
    domains::{degrees, num, object::{Placement, place_new, point}, places, xyz},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::f32::consts::PI;

// ---------------------------------------------------------------- lights

/// Add a light. Without `energy` it is made as bright as needed to light the target well from where it stands.
#[derive(Deserialize, JsonSchema)]
struct LightAdd {
    /// POINT (bulb), SUN (parallel rays, position does not matter), SPOT (cone), AREA (soft panel)
    #[serde(rename = "type")]
    ty: Option<String>,
    #[serde(flatten)]
    place: Placement,
    /// aim at this object or [x, y, z] (wins over rotation)
    #[serde(alias = "look_at")]
    target: Option<Value>,
    /// watts; for SUN W/m2 (3 = daylight)
    energy: Option<f32>,
    color: Option<Color>,
    /// kelvin instead of a colour: 1900 candle, 2700 bulb, 5500 sun, 8000 shade, 12000 blue sky
    temperature: Option<f32>,
    /// metres: bulb radius or panel side; bigger = softer shadows. [x, y] for a rectangle
    size: Option<Value>,
    /// SUN: apparent size in degrees; 0.5 = real sun, 5 = soft, 0 = razor sharp
    angle: Option<f32>,
    /// SPOT: full cone in degrees
    spot_size: Option<f32>,
    /// SPOT: soft edge, 0..1
    blend: Option<f32>,
    /// AREA: round instead of square
    #[serde(default)]
    round: bool,
}
fn light_add(s: &mut Session, p: LightAdd) -> Result<Value> {
    let ty = p.ty.as_deref().unwrap_or("POINT").to_uppercase();
    let kind = match ty.as_str() {
        "POINT" => LightKind::Point,
        "SUN" | "DIRECTIONAL" => LightKind::Sun,
        "SPOT" => LightKind::Spot,
        "AREA" => LightKind::Area,
        _ => return Err(Error::not_found("light type", &ty, ["POINT", "SUN", "SPOT", "AREA"])),
    };
    let mut l = Light::new(kind);
    if let Some(c) = p.color {
        l.color = c.rgb();
    }
    if let Some(k) = p.temperature {
        (l.use_temperature, l.temperature) = (true, k);
    }
    match &p.size {
        None => {}
        Some(v) => {
            let (x, y) = match (v.as_f64(), v[0].as_f64(), v[1].as_f64()) {
                (Some(a), ..) => (a, None),
                (_, Some(a), b) => (a, b),
                _ => return Err(Error::invalid(format!("size is metres or [x, y], not {v}"))),
            };
            (l.size, l.size_y) = (x as f32, y.unwrap_or(x) as f32);
            l.shadow_soft_size = x as f32;
            if y.is_some_and(|y| y != x) {
                l.shape = AreaShape::Rectangle;
            }
        }
    }
    if p.round {
        l.shape = if l.shape == AreaShape::Rectangle { AreaShape::Ellipse } else { AreaShape::Disk };
    }
    if let Some(a) = p.angle {
        l.angle = a.to_radians();
    }
    if let Some(a) = p.spot_size {
        l.spot_size = a.to_radians();
    }
    if let Some(b) = p.blend {
        l.spot_blend = b;
    }
    let label = match kind { LightKind::Point => "Point", LightKind::Sun => "Sun", LightKind::Spot => "Spot", LightKind::Area => "Area" };
    let data = s.doc.add_light(p.place.name.as_deref().unwrap_or(label), l);
    let n = place_new(s, ObjectData::Light(data.clone()), label, &p.place)?;
    // lights without a direction point down
    let here: Vec3 = s.matrix_world(&n)?.translation.into();
    let goal = match &p.target {
        Some(t) => Some(point(s, t, &[])?),
        None => None,
    };
    if let Some(g) = goal.filter(|g| g.distance(here) > 1e-6) {
        let sc = s.doc.object(&n)?.scale;
        s.set_matrix_world(&n, Affine3A::from_scale_rotation_translation(sc, look_rotation(g - here), here))?;
    }
    let e = match p.energy {
        Some(e) => e,
        None => {
            let d = match goal {
                Some(g) => g.distance(here),
                None => stage(s, None)?.0.center().distance(here),
            };
            wanted_energy(kind, d.max(0.3), 3.0)
        }
    };
    s.doc.light_mut(&data)?.energy = e;
    let mut v = places(s, &[n]);
    v["energy"] = num(e);
    Ok(v)
}
/// Power that gives `irradiance` W/m2 at distance `d`: 3 makes a white surface look white.
fn wanted_energy(kind: LightKind, d: f32, irradiance: f32) -> f32 {
    let e = match kind {
        LightKind::Sun => irradiance,
        LightKind::Area => irradiance * PI * d * d,
        _ => irradiance * 4.0 * PI * d * d,
    };
    // two significant digits: these numbers get read
    let k = 10f32.powf(e.max(1e-6).log10().floor() - 1.0);
    (e / k).round() * k
}
/// A direction as a word or [x, y, z]: from the subject to whoever looks at it.
pub(crate) fn side(v: &Value) -> Result<Vec3> {
    Ok(match v {
        Value::String(d) => match d.as_str() {
            "front" => vec3(0.0, -1.0, 0.0),
            "back" => vec3(0.0, 1.0, 0.0),
            "left" => vec3(-1.0, 0.0, 0.0),
            "right" => vec3(1.0, 0.0, 0.0),
            "top" => vec3(0.0, 0.0, 1.0),
            "bottom" => vec3(0.0, 0.0, -1.0),
            "three_quarter" => vec3(0.75, -1.0, 0.45),
            "three_quarter_left" => vec3(-0.75, -1.0, 0.45),
            "low" => vec3(0.35, -1.0, -0.12),
            "high" => vec3(0.35, -1.0, 1.0),
            o => return Err(Error::not_found("direction", o, ["front", "back", "left", "right", "top", "bottom", "three_quarter", "three_quarter_left", "low", "high"])),
        },
        v => serde_json::from_value(v.clone()).map_err(|_| Error::invalid(format!("direction is a word or [x, y, z], not {v}")))?,
    })
}
/// What the scene is about: the box around the given objects, or around everything except oversized
/// grounds and backdrops; plus the names of those left out.
pub(crate) fn stage(s: &mut Session, names: Option<&Names>) -> Result<(Aabb, Vec<String>, Vec<String>)> {
    let unit = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
    if let Some(n) = names {
        let n = s.targets(Some(n))?;
        let mut b = Aabb::EMPTY;
        for k in &n {
            b = b.union(&s.bounds(k)?);
        }
        return Ok((b, n, vec![]));
    }
    let e = s.eval();
    let mut all: Vec<(String, Aabb)> = e
        .objects
        .iter()
        .filter(|(_, o)| o.visible)
        .filter_map(|(n, o)| Some((n.clone(), o.render_mesh.as_ref()?.bounds.transformed(&o.matrix_world))))
        .chain(crate::session::shown_by_empties(&e).into_iter().map(|(n, b)| (n.to_string(), b)))
        .filter(|(_, b)| !b.is_empty())
        .collect();
    if all.is_empty() {
        return Ok((unit, vec![], vec![]));
    }
    // a ground is much wider than what stands on it
    all.sort_by(|a, b| a.1.size().max_element().total_cmp(&b.1.size().max_element()));
    let mut keep = 1;
    while keep < all.len() {
        let near = all[..keep].iter().fold(Aabb::EMPTY, |b, x| b.union(&x.1));
        let next = &all[keep].1;
        if next.size().max_element() > 3.0 * near.size().max_element().max(0.5) && next.size().min_element() < 0.2 * next.size().max_element() {
            break;
        }
        keep += 1;
    }
    let left: Vec<String> = all[keep..].iter().map(|x| x.0.clone()).collect();
    all.truncate(keep);
    let b = all.iter().fold(Aabb::EMPTY, |b, x| b.union(&x.1));
    Ok((b, all.into_iter().map(|x| x.0).collect(), left))
}

/// Light the scene with a ready-made setup, placed around the target and turned to the active camera. Replaces the lights that are there unless `keep` is true.
///
/// Presets: three_point (classic, for anything), studio (big soft panels), product (bright, clean, white surroundings), portrait, dramatic (one hard light, dark), rim (glowing edges, dark), day, sunset, night, overcast, anime_day, anime_sunset, anime_night (sharp sun and a painted sky).
#[derive(Deserialize, JsonSchema)]
struct Rig {
    preset: String,
    /// default: everything except large grounds
    target: Option<Names>,
    /// overall brightness, 1 = as designed
    strength: Option<f32>,
    /// keep the existing lights
    #[serde(default)]
    keep: bool,
    /// change the world (sky, background) too; default true
    world: Option<bool>,
}
const RIGS: [&str; 13] = ["three_point", "studio", "product", "portrait", "dramatic", "rim", "day", "sunset", "night", "overcast", "anime_day", "anime_sunset", "anime_night"];
/// name, kind, azimuth from the camera (degrees, positive = to the right), elevation, distance in
/// target radii, panel size in radii, irradiance, kelvin (0 = `rgb`), rgb
type RigLight = (&'static str, LightKind, f32, f32, f32, f32, f32, f32, &'static str);
fn rig(s: &mut Session, p: Rig) -> Result<Value> {
    use LightKind::*;
    let (lights, world): (Vec<RigLight>, Value) = match &*p.preset {
        "three_point" => (vec![("Key", Area, -40.0, 40.0, 4.0, 2.0, 3.4, 5200.0, ""), ("Fill", Area, 50.0, 15.0, 4.5, 3.0, 0.8, 7000.0, ""), ("Rim", Area, 160.0, 45.0, 4.0, 1.2, 4.5, 6500.0, "")], json!({ "color": "#3a3d44", "strength": 0.35 })),
        "studio" => (vec![("Top", Area, 0.0, 80.0, 3.5, 4.0, 2.6, 6000.0, ""), ("Left", Area, -75.0, 20.0, 4.0, 2.6, 1.6, 5600.0, ""), ("Right", Area, 75.0, 20.0, 4.0, 2.6, 1.0, 6800.0, "")], json!({ "color": "#8b8f96", "strength": 0.35 })),
        "product" => (vec![("Top", Area, 0.0, 85.0, 3.0, 5.0, 2.6, 6200.0, ""), ("Left", Area, -90.0, 15.0, 3.5, 3.0, 1.8, 6000.0, ""), ("Right", Area, 90.0, 15.0, 3.5, 3.0, 1.8, 6000.0, "")], json!({ "color": "#ffffff", "strength": 0.9 })),
        "portrait" => (vec![("Key", Area, -45.0, 35.0, 3.5, 1.4, 3.2, 4800.0, ""), ("Fill", Area, 60.0, 5.0, 4.5, 3.0, 0.5, 6500.0, ""), ("Hair", Area, 170.0, 60.0, 3.5, 0.8, 5.0, 5600.0, "")], json!({ "color": "#23262c", "strength": 0.4 })),
        "dramatic" => (vec![("Key", Spot, -65.0, 45.0, 5.0, 0.12, 6.0, 4300.0, ""), ("Edge", Area, 140.0, 20.0, 4.0, 0.6, 1.2, 9000.0, "")], json!({ "color": "#05060a", "strength": 0.3 })),
        "rim" => (vec![("Rim Left", Area, -145.0, 25.0, 3.5, 1.2, 7.0, 0.0, "#6fb7ff"), ("Rim Right", Area, 145.0, 25.0, 3.5, 1.2, 7.0, 0.0, "#ff9a5c"), ("Front", Area, 0.0, 30.0, 5.0, 3.0, 0.15, 6500.0, "")], json!({ "color": "#030408", "strength": 0.3 })),
        "day" => (vec![], json!({ "sky": { "elevation": 48.0, "rotation": -40.0 } })),
        "sunset" => (vec![], json!({ "sky": { "elevation": 4.0, "rotation": 35.0 } })),
        "night" => (vec![("Moon", Sun, 130.0, 38.0, 6.0, 0.5, 0.35, 0.0, "#9db8ff")], json!({ "color": "#0a1230", "strength": 0.35 })),
        "overcast" => (vec![("Clouds", Sun, 0.0, 80.0, 6.0, 40.0, 1.0, 7200.0, "")], json!({ "color": "#c3ccd6", "strength": 0.9 })),
        "anime_day" => (vec![("Sun", Sun, -50.0, 50.0, 6.0, 0.0, 3.2, 0.0, "#fff4de")], json!({ "anime": "day" })),
        "anime_sunset" => (vec![("Sun", Sun, 60.0, 16.0, 6.0, 0.0, 3.2, 0.0, "#ffb27a")], json!({ "anime": "sunset" })),
        "anime_night" => (vec![("Moon", Sun, 55.0, 45.0, 6.0, 0.0, 1.3, 0.0, "#a9c1ff")], json!({ "anime": "night" })),
        n => return Err(Error::not_found("rig", n, RIGS)),
    };
    let (b, ..) = stage(s, p.target.as_ref())?;
    let (c, r) = (b.center(), (b.size().length() * 0.5).max(0.3));
    if !p.keep {
        let old: Vec<String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Light(_))).map(|x| x.0.clone()).collect();
        if !old.is_empty() {
            s.sub("object.delete", json!({ "objects": old }))?;
            s.note(format!("replaced the lights {}", old.join(", ")));
        }
    }
    // front = where the camera is
    let e = s.eval();
    let front = e.camera.as_ref().map(|k| Vec3::from(k.transform.translation) - c).filter(|d| d.truncate().length() > 1e-3).unwrap_or(Vec3::NEG_Y);
    let front = front.y.atan2(front.x);
    let k = p.strength.unwrap_or(1.0);
    let mut made = vec![];
    for (name, kind, az, el, dist, size, irradiance, kelvin, rgb) in lights {
        // seen from the camera, right is counter-clockwise around the target
        let (a, el) = (front + az.to_radians(), el.to_radians());
        let d = dist * r;
        let at = c + vec3(a.cos() * el.cos(), a.sin() * el.cos(), el.sin()) * d;
        let mut v = json!({ "type": format!("{kind:?}").to_uppercase(), "name": name, "location": at, "target": c, "collection": "Lights", "energy": wanted_energy(kind, d, irradiance * k) });
        match kind {
            Sun => v["angle"] = json!(size),
            Spot => {
                v["size"] = json!(size * r);
                v["spot_size"] = json!((2.0 * (r * 1.5 / d).atan()).to_degrees());
                v["blend"] = json!(0.4);
            }
            _ => v["size"] = json!(size * r),
        }
        if kelvin > 0.0 {
            v["temperature"] = json!(kelvin);
        } else {
            v["color"] = json!(rgb);
        }
        let out = s.sub("light.add", v)?;
        made.push(out["objects"][0]["name"].clone());
    }
    if p.world.unwrap_or(true) {
        let mut w = world;
        if k != 1.0 {
            w["strength"] = json!(w["strength"].as_f64().unwrap_or(1.0) as f32 * k);
        }
        s.sub("world.set", w)?;
    }
    s.doc.selection.objects.clear();
    s.doc.selection.active = None;
    Ok(json!({ "lights": made, "around": xyz(c) }))
}

// ---------------------------------------------------------------- cameras

/// Add a camera and look through it. For a good view of something without guessing numbers use camera.frame.
#[derive(Deserialize, JsonSchema)]
struct CameraAdd {
    #[serde(flatten)]
    place: Placement,
    /// aim at this object or [x, y, z] (wins over rotation)
    #[serde(alias = "look_at")]
    target: Option<Value>,
    /// focal length in mm: 20 very wide, 35 wide, 50 normal, 85 portrait, 200 telephoto
    lens: Option<f32>,
    /// "PERSP" (default), "ORTHO" or "PANO" (360 degrees)
    #[serde(rename = "type")]
    ty: Option<String>,
    /// ORTHO: visible width in metres
    ortho_scale: Option<f32>,
    /// make it the scene's camera (default true)
    active: Option<bool>,
}
fn camera_add(s: &mut Session, p: CameraAdd) -> Result<Value> {
    let mut c = Camera::default();
    if let Some(t) = &p.ty {
        c.kind = serde_json::from_value(json!(t.to_uppercase())).map_err(|_| Error::not_found("camera type", t, ["PERSP", "ORTHO", "PANO"]))?;
    }
    c.lens = p.lens.unwrap_or(c.lens);
    c.ortho_scale = p.ortho_scale.unwrap_or(c.ortho_scale);
    let data = s.doc.add_camera(p.place.name.as_deref().unwrap_or("Camera"), c);
    let mut place = p.place.clone();
    if place.location.is_none() {
        place.location = Some(Xyz(vec3(7.36, -6.93, 4.96)));
        if p.target.is_none() && place.rotation.is_none() {
            place.rotation = Some(Xyz(vec3(63.56, 0.62, 46.69)));
        }
    }
    let aim = p.target.is_none() && place.rotation.is_none();
    let n = place_new(s, ObjectData::Camera(data), "Camera", &place)?;
    let here: Vec3 = s.matrix_world(&n)?.translation.into();
    let goal = match &p.target {
        Some(t) => Some(point(s, t, &[])?),
        None if aim => Some(stage(s, None)?.0.center()),
        None => None,
    };
    if let Some(g) = goal.filter(|g| g.distance(here) > 1e-6) {
        s.set_matrix_world(&n, Affine3A::from_scale_rotation_translation(Vec3::ONE, look_rotation(g - here), here))?;
    }
    if p.active.unwrap_or(true) {
        s.doc.scene_mut().camera = Some(n.clone());
    }
    Ok(places(s, &[n]))
}

/// Move a camera so that objects fill the picture, from the direction you choose. Makes a camera when there is none.
#[derive(Deserialize, JsonSchema)]
struct Frame {
    /// default: everything except large grounds
    objects: Option<Names>,
    /// where the camera stands: front, back, left, right, top, bottom, three_quarter, three_quarter_left, low (heroic), high, or a vector from the object to the camera [x, y, z]; default: its present direction
    direction: Option<Value>,
    /// empty space around, 0.1 = 10 % (default)
    margin: Option<f32>,
    /// default: the active camera
    camera: Option<String>,
    /// change the focal length in mm
    lens: Option<f32>,
    /// move the subject in the picture: [x, y] from -1 to 1, [-0.33, 0] puts it on the left third
    offset: Option<[f32; 2]>,
}
fn frame(s: &mut Session, p: Frame) -> Result<Value> {
    let (mut v, mut at, mut dir) = frame_from(s, &p, None)?;
    if p.direction.as_ref().is_some_and(|d| d == "bottom") {
        return Ok(v);
    }
    // not from under the ground it stands on
    let e = s.eval();
    let flat: Vec<(String, Aabb)> = e
        .objects
        .iter()
        .filter(|(_, o)| o.visible)
        .filter_map(|(n, o)| Some((n.clone(), o.render_mesh.as_ref()?.bounds.transformed(&o.matrix_world))))
        .filter(|(_, b)| b.size().z < 0.05 * b.size().truncate().min_element())
        .collect();
    let above = |at: Vec3| flat.iter().find(|(_, b)| at.z < b.max.z + 0.002 * b.size().z.max(1.0) && (b.min.truncate().cmplt(at.truncate()) & b.max.truncate().cmpgt(at.truncate())).all());
    let mut ground = None;
    for _ in 0..24 {
        let Some((n, _)) = above(at) else { break };
        ground = Some(n.clone());
        dir = (dir.normalize() + Vec3::Z * 0.05).normalize();
        (v, at, dir) = frame_from(s, &p, Some(dir))?;
    }
    if let Some(n) = ground {
        s.note(format!("raised the camera: from the direction asked for it would stand below \"{n}\""));
    }
    Ok(v)
}
/// What was done, where the camera stands, the direction towards it.
fn frame_from(s: &mut Session, p: &Frame, direction: Option<Vec3>) -> Result<(Value, Vec3, Vec3)> {
    let name = match p.camera.clone().or_else(|| s.doc.scene.camera_at(s.doc.scene.frame_current).map(String::from)) {
        Some(c) => c,
        None => s.sub("camera.add", json!({}))?["objects"][0]["name"].as_str().unwrap_or("Camera").to_string(),
    };
    let ObjectData::Camera(data) = s.doc.object(&name)?.data.clone() else { return Err(Error::invalid(format!("\"{name}\" is not a camera"))) };
    let (b, names, left) = stage(s, p.objects.as_ref())?;
    if names.is_empty() {
        return Err(Error::invalid("there is nothing to look at yet"));
    }
    if !left.is_empty() && direction.is_none() {
        s.note(format!("not framed because much larger than the rest: {}. Pass \"objects\" to choose", left.join(", ")));
    }
    let now = s.matrix_world(&name)?;
    let to_camera = match &p.direction {
        _ if direction.is_some() => direction.unwrap(),
        None => -Vec3::from(now.transform_vector3a(Vec3A::NEG_Z)),
        Some(v) => side(v)?,
    };
    let rot = look_rotation(-to_camera.normalize_or(Vec3::NEG_Y));
    if let Some(l) = p.lens {
        s.doc.camera_mut(&data)?.lens = l;
    }
    let mut cam = (**s.doc.camera(&data)?).clone();
    let (w, h) = s.doc.scene.render.size();
    let m = p.margin.unwrap_or(0.1).clamp(0.0, 0.9);
    // every vertex counts: a box around a leaning or round thing would leave too much air
    let e = s.eval();
    let (right, up, fwd) = (rot * Vec3::X, rot * Vec3::Y, rot * Vec3::NEG_Z);
    let c = b.center();
    let mut pts: Vec<Vec3> = vec![];
    for n in names.iter().flat_map(|n| s.doc.with_descendants(n)).collect::<IndexSet<_>>() {
        let Some(o) = e.objects.get(&n) else { continue };
        let Some(rm) = &o.render_mesh else { continue };
        let step = (rm.positions.len() / 20_000).max(1);
        pts.extend(rm.positions.iter().step_by(step).map(|q| {
            let d = o.matrix_world.transform_point3(*q) - c;
            vec3(d.dot(right), d.dot(up), d.dot(fwd))
        }));
        // generated geometry without a mesh of its own (instances) at least by its box
        pts.extend(rm.bounds.transformed(&o.matrix_world).corners().iter().take(if step > 1 { 8 } else { 0 }).map(|q| { let d = *q - c; vec3(d.dot(right), d.dot(up), d.dot(fwd)) * 0.9 }));
    }
    // copies of collections by their boxes
    for q in crate::session::shown_by_empties(&e).iter().filter(|(n, _)| names.iter().any(|k| **k == ***n)).flat_map(|x| x.1.corners()) {
        let d = q - c;
        pts.push(vec3(d.dot(right), d.dot(up), d.dot(fwd)));
    }
    if pts.is_empty() {
        pts = b.corners().iter().map(|q| { let d = *q - c; vec3(d.dot(right), d.dot(up), d.dot(fwd)) }).collect();
    }
    let half = cam.half_extent(w, h);
    let off = p.offset.map_or(Vec2::ZERO, |o| Vec2::from(o));
    // the part of the picture the subject may use, as tangents
    let room = (Vec2::ONE - off.abs() - m).max(Vec2::splat(0.05));
    let (lo, hi) = (off - room, off + room);
    let at = if cam.kind == CameraKind::Ortho {
        let (mn, mx) = pts.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, z), q| (a.min(*q), z.max(*q)));
        let need = ((mx.x - mn.x) / (hi.x - lo.x) / half.x).max((mx.y - mn.y) / (hi.y - lo.y) / half.y).max(1e-6);
        cam.ortho_scale *= need;
        s.doc.camera_mut(&data)?.ortho_scale = cam.ortho_scale;
        let mid = (mn + mx) * 0.5 - ((lo + hi) * 0.5 * half * need).extend(0.0);
        c + right * mid.x + up * mid.y + fwd * (mn.z - (mx.z - mn.z).max(1.0) - cam.clip_start)
    } else {
        // each picture edge is a plane that all points must be behind; two edges give the distance
        let (lo, hi) = (lo * half, hi * half);
        let edge = |k: usize| {
            let a = pts.iter().map(|q| q[k] - hi[k] * q.z).fold(f32::NEG_INFINITY, f32::max);
            let z = pts.iter().map(|q| q[k] - lo[k] * q.z).fold(f32::INFINITY, f32::min);
            (a, z, (z - a) / (hi[k] - lo[k]))
        };
        let (x, y) = (edge(0), edge(1));
        let near = pts.iter().map(|q| q.z).fold(f32::INFINITY, f32::min) - cam.clip_start * 1.5;
        let d = x.2.min(y.2).min(near);
        // where there is room to spare, slide sideways until both margins look equal
        let middle = |(a, z, _): (f32, f32, f32), k: usize| {
            let (mut from, mut to) = (a + hi[k] * d, z + lo[k] * d);
            for _ in 0..24 {
                let c = (from + to) * 0.5;
                let (l, h) = pts.iter().map(|q| (q[k] - c) / (q.z - d)).fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
                if l + h > lo[k] + hi[k] { from = c } else { to = c }
            }
            (from + to) * 0.5
        };
        c + right * middle(x, 0) + up * middle(y, 1) + fwd * d
    };
    let far = at.distance(c) + b.size().length();
    if far > cam.clip_end {
        s.doc.camera_mut(&data)?.clip_end = far * 2.0;
    }
    s.set_matrix_world(&name, Affine3A::from_scale_rotation_translation(Vec3::ONE, rot, at))?;
    if s.doc.scene.camera.is_none() {
        s.doc.scene_mut().camera = Some(name.clone());
    }
    Ok((json!({ "camera": name, "location": xyz(at), "rotation": degrees(quat_to_euler(rot, RotationMode::Xyz)), "distance": num(at.distance(c)), "framed": names }), at, to_camera))
}

/// Choose the camera that renders. With `frame` it is a cut: from that frame on this camera renders (a marker on the timeline).
#[derive(Deserialize, JsonSchema)]
struct Active {
    camera: String,
    frame: Option<f32>,
}
fn active(s: &mut Session, p: Active) -> Result<Value> {
    if !matches!(s.doc.object(&p.camera)?.data, ObjectData::Camera(_)) {
        return Err(Error::invalid(format!("\"{}\" is not a camera; cameras: {}", p.camera, s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Camera(_))).map(|x| &**x.0).collect::<Vec<_>>().join(", "))));
    }
    let sc = s.doc.scene_mut();
    match p.frame {
        None => {
            sc.camera = Some(p.camera.clone());
            let cuts = sc.markers.iter().filter(|m| m.camera.is_some()).count();
            if cuts > 0 {
                s.note(format!("{cuts} camera cuts on the timeline still win over this; pass \"frame\" to add a cut, or marker.remove"));
            }
        }
        Some(f) => {
            sc.markers.retain(|m| !(m.camera.is_some() && m.frame == f));
            sc.markers.push(Marker { name: p.camera.clone(), frame: f, camera: Some(p.camera.clone()) });
            sc.markers.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            if sc.camera.is_none() {
                sc.camera = Some(p.camera.clone());
            }
        }
    }
    let cuts: Vec<Value> = s.doc.scene.markers.iter().filter_map(|m| Some(json!({ "frame": num(m.frame), "camera": m.camera.as_ref()? }))).collect();
    Ok(json!({ "camera": p.camera, "cuts": cuts }))
}

/// Blur what is nearer or farther than the subject (depth of field).
#[derive(Deserialize, JsonSchema)]
struct Focus {
    /// keep this object sharp, also while it moves; or a point [x, y, z]
    target: Option<Value>,
    /// or a fixed distance in metres
    distance: Option<f32>,
    /// 1.4 = strong blur, 2.8 = portrait, 8 = little
    fstop: Option<f32>,
    /// 0 = round blur spots, 6 = hexagons
    blades: Option<u32>,
    /// turn the blur off
    #[serde(default)]
    off: bool,
    camera: Option<String>,
}
fn focus(s: &mut Session, p: Focus) -> Result<Value> {
    let name = p.camera.clone().or_else(|| s.doc.scene.camera_at(s.doc.scene.frame_current).map(String::from)).ok_or_else(|| Error::invalid("there is no camera; camera.add makes one"))?;
    let ObjectData::Camera(data) = s.doc.object(&name)?.data.clone() else { return Err(Error::invalid(format!("\"{name}\" is not a camera"))) };
    let mut dof = s.doc.camera(&data)?.dof.clone();
    dof.use_dof = !p.off;
    if let Some(t) = &p.target {
        if let Some(n) = t.as_str().filter(|n| s.doc.objects.contains_key(*n)) {
            dof.focus_object = Some(n.into());
        } else {
            let q = point(s, t, &[])?;
            let m = s.matrix_world(&name)?;
            dof.focus_object = None;
            dof.focus_distance = (-m.inverse().transform_point3(q).z).max(0.01);
        }
    }
    if let Some(d) = p.distance {
        (dof.focus_object, dof.focus_distance) = (None, d);
    }
    dof.aperture_fstop = p.fstop.unwrap_or(dof.aperture_fstop);
    dof.aperture_blades = p.blades.unwrap_or(dof.aperture_blades);
    let out = json!({ "camera": name, "on": dof.use_dof, "focus": dof.focus_object.clone().map_or(num(dof.focus_distance), |o| json!(o)), "fstop": num(dof.aperture_fstop) });
    s.doc.camera_mut(&data)?.dof = dof;
    Ok(out)
}

// ---------------------------------------------------------------- world

/// What surrounds the scene: a colour, a real sky, a 360-degree picture or an anime sky; and fog.
#[derive(Deserialize, JsonSchema)]
struct WorldSet {
    /// plain background colour
    color: Option<Color>,
    /// two colours [horizon, top] for a soft gradient
    gradient: Option<[Color; 2]>,
    /// real sky with sun: true, or {"elevation": 15, "rotation": 30, "dust": 1, "sun": true} (degrees); "endless": false leaves it black below the horizon
    sky: Option<Value>,
    /// panorama picture file (HDR, EXR, JPEG) that lights the scene
    hdri: Option<String>,
    /// turn the panorama, degrees
    rotation: Option<f32>,
    /// painted sky: "day", "sunset", "night", or {"time": "day", "clouds": 0.5, "zenith": "#...", "horizon": "#...", ...}
    anime: Option<Value>,
    /// brightness, default 1. For the real sky 1 is the right exposure at any height of the sun
    strength: Option<f32>,
    /// fog: {"start": 5, "depth": 40, "color": "#a8bccd"} in metres, or false
    fog: Option<Value>,
}
fn world_set(s: &mut Session, p: WorldSet) -> Result<Value> {
    let name = match s.doc.scene.world.clone() {
        Some(w) => w,
        None => {
            let w = s.doc.add_world("World", World::default());
            s.doc.scene_mut().world = Some(w.clone());
            w
        }
    };
    let mut w = (**s.doc.world(&name)?).clone();
    let given = [p.color.is_some(), p.gradient.is_some(), p.sky.as_ref().is_some_and(|v| *v != json!(false)), p.hdri.is_some(), p.anime.is_some()];
    if given.iter().filter(|g| **g).count() > 1 {
        return Err(Error::invalid("choose one of color, gradient, sky, hdri and anime"));
    }
    let what;
    // coordinates -> texture -> background -> output
    let textured = |tex: Node, strength: f32| -> Result<NodeTree> {
        let mut t = NodeTree::world_color([1.0; 3], strength);
        let n = t.add(tex);
        t.link(&n, "Color", "Background", "Color")?;
        Ok(t)
    };
    let k = p.strength.unwrap_or(1.0);
    if let Some(c) = p.color {
        w.node_tree = NodeTree::world_color(c.rgb(), k);
        what = "color";
    } else if let Some([a, b]) = p.gradient {
        let mut ramp = Node::new("ShaderNodeValToRGB")?;
        ramp.set_prop("color_ramp", &json!([[0.45, a.0], [0.95, b.0]]))?;
        let mut t = textured(ramp, k)?;
        // height above the horizon, -1..1 -> 0..1
        let c = t.add(Node::new("ShaderNodeTexCoord")?);
        let sep = t.add(Node::new("ShaderNodeSeparateXYZ")?);
        let mut map = Node::new("ShaderNodeMapRange")?;
        map.set_input("From Min", &json!(-1.0))?;
        let map = t.add(map);
        t.link(&c, "Generated", &sep, "Vector")?;
        t.link(&sep, "Z", &map, "Value")?;
        t.link(&map, "Result", "Color Ramp", "Fac")?;
        w.node_tree = t;
        what = "gradient";
    } else if let Some(v) = p.sky.as_ref().filter(|v| **v != json!(false)) {
        let mut n = Node::new("ShaderNodeTexSky")?;
        let mut endless = true;
        for (key, x) in v.as_object().into_iter().flatten() {
            let bad = || Error::invalid(format!("sky.{key} must be a number"));
            match key.as_str() {
                "elevation" => n.set_prop("sun_elevation", &json!(x.as_f64().ok_or_else(bad)?.to_radians()))?,
                "rotation" => n.set_prop("sun_rotation", &json!(x.as_f64().ok_or_else(bad)?.to_radians()))?,
                "dust" => n.set_prop("dust_density", x)?,
                "air" => n.set_prop("air_density", x)?,
                "ozone" => n.set_prop("ozone_density", x)?,
                "altitude" => n.set_prop("altitude", x)?,
                "sun" => n.set_prop("sun_disc", x)?,
                "sun_strength" => n.set_prop("sun_intensity", x)?,
                "endless" => endless = x.as_bool().ok_or_else(|| Error::invalid("sky.endless is true or false"))?,
                o => return Err(Error::not_found("sky setting", o, ["elevation", "rotation", "dust", "air", "ozone", "altitude", "sun", "sun_strength", "endless"])),
            }
        }
        let bright = k * sky_exposure(&n);
        let mut t = textured(n, bright)?;
        if endless {
            // the sky is black below the horizon: go on with the colour of the horizon
            let c = t.add(Node::new("ShaderNodeTexCoord")?);
            let mut up = Node::new("ShaderNodeVectorMath")?;
            up.set_prop("operation", &json!("MAXIMUM"))?;
            up.set_input("Vector_001", &json!([-2.0, -2.0, 0.004]))?;
            let up = t.add(up);
            t.link(&c, "Generated", &up, "Vector")?;
            t.link(&up, "Vector", "Sky Texture", "Vector")?;
        }
        w.node_tree = t;
        what = "sky";
    } else if let Some(path) = &p.hdri {
        let img = s.sub("image.add", json!({ "path": path }))?["name"].clone();
        let mut n = Node::new("ShaderNodeTexEnvironment")?;
        n.set_prop("image", &img)?;
        let mut t = textured(n, k)?;
        let c = t.add(Node::new("ShaderNodeTexCoord")?);
        let mut m = Node::new("ShaderNodeMapping")?;
        m.set_input("Rotation", &json!([0.0, 0.0, p.rotation.unwrap_or(0.0).to_radians()]))?;
        let m = t.add(m);
        t.link(&c, "Generated", &m, "Vector")?;
        t.link(&m, "Vector", "Environment Texture", "Vector")?;
        w.node_tree = t;
        what = "hdri";
    } else if let Some(v) = &p.anime {
        w.node_tree = textured(anime_sky(v)?, k)?;
        what = "anime";
    } else {
        what = "unchanged";
        if let Some(k) = p.strength {
            let bg = w.node_tree.main_shader().ok_or_else(|| Error::invalid("the world has no Background node; give a color or sky"))?;
            let sky = w.node_tree.nodes.values().find(|n| n.kind == "ShaderNodeTexSky").map_or(1.0, sky_exposure);
            w.node_tree.nodes[&bg].set_input("Strength", &json!(k * sky))?;
        }
        if let Some(r) = p.rotation {
            let m = w.node_tree.find("ShaderNodeMapping").map(|x| x.0.clone()).ok_or_else(|| Error::invalid("rotation turns an hdri; there is none"))?;
            w.node_tree.nodes[&m].set_input("Rotation", &json!([0.0, 0.0, r.to_radians()]))?;
        }
    }
    if what != "unchanged" {
        w.node_tree.arrange();
    }
    match &p.fog {
        None => {}
        Some(Value::Bool(b)) => w.use_mist = *b,
        Some(Value::Object(o)) => {
            w.use_mist = true;
            for (key, x) in o {
                let f = || x.as_f64().map(|f| f as f32).ok_or_else(|| Error::invalid(format!("fog.{key} must be a number")));
                match key.as_str() {
                    "start" => w.mist_start = f()?,
                    "depth" => w.mist_depth = f()?.max(0.01),
                    "color" => {
                        let c = color::parse_color(x)?;
                        w.mist_color = [c[0], c[1], c[2]];
                    }
                    o => return Err(Error::not_found("fog setting", o, ["start", "depth", "color"])),
                }
            }
        }
        Some(o) => return Err(Error::invalid(format!("fog is true, false or an object, not {o}"))),
    }
    let fog = w.use_mist;
    *s.doc.world_mut(&name)? = w;
    Ok(json!({ "world": name, "background": what, "fog": fog }))
}
/// The real sky has the brightness of the real one: noon is 50 times as bright as sunset. This is the
/// strength that exposes a scene under it like a photographer would, evenings a little darker.
fn sky_exposure(n: &Node) -> f32 {
    // measured on grey ground at strength 1, aiming at 0.5 for noon and 0.2 at the horizon
    const AT: [(f32, f32); 11] = [(-6.0, 2.0), (-2.0, 1.4), (0.0, 1.0), (1.0, 0.75), (2.0, 0.55), (4.0, 0.34), (8.0, 0.17), (15.0, 0.085), (30.0, 0.043), (48.0, 0.028), (90.0, 0.021)];
    let e = n.prop_f32("sun_elevation").to_degrees();
    let i = AT.partition_point(|p| p.0 < e).clamp(1, AT.len() - 1);
    let ((a, x), (b, y)) = (AT[i - 1], AT[i]);
    let t = ((e - a) / (b - a)).clamp(0.0, 1.0);
    // most of the light is the sun's
    (x.ln() + (y.ln() - x.ln()) * t).exp() * if n.prop_bool("sun_disc") { 1.0 } else { 4.0 }
}
fn anime_sky(v: &Value) -> Result<Node> {
    let time = v.as_str().or(v["time"].as_str()).unwrap_or("day");
    let base = match time {
        "day" => json!({ "Zenith Color": "#2f7be0", "Horizon Color": "#b9e3f7", "Ground Color": "#8fb3c9", "Cloud Color": "#ffffff", "Cloud Shade Color": "#b4cbe8", "Cloud Amount": 0.48, "Sun Color": "#fffbe8", "elevation": 45.0 }),
        "sunset" => json!({ "Zenith Color": "#3b4a9c", "Horizon Color": "#ff9a5a", "Ground Color": "#5a4a6e", "Cloud Color": "#ffd3a1", "Cloud Shade Color": "#b0608a", "Cloud Amount": 0.5, "Sun Color": "#fff0c0", "Sun Size": 0.09, "elevation": 7.0 }),
        "night" => json!({ "Zenith Color": "#0b1238", "Horizon Color": "#33467f", "Ground Color": "#141a35", "Cloud Color": "#5a6ca8", "Cloud Shade Color": "#2a3466", "Cloud Amount": 0.35, "Sun Color": "#f4f3ff", "Sun Size": 0.05, "Star Amount": 0.7, "elevation": 40.0 }),
        o => return Err(Error::not_found("time", o, ["day", "sunset", "night"])),
    };
    let mut n = Node::new("GengaSkyAnime")?;
    let names = [("zenith", "Zenith Color"), ("horizon", "Horizon Color"), ("ground", "Ground Color"), ("cloud_color", "Cloud Color"), ("cloud_shade", "Cloud Shade Color"), ("clouds", "Cloud Amount"), ("cloud_scale", "Cloud Scale"), ("cloud_softness", "Cloud Softness"), ("drift", "Cloud Drift"), ("sun_color", "Sun Color"), ("sun_size", "Sun Size"), ("stars", "Star Amount")];
    let empty = serde_json::Map::new();
    for (k, x) in base.as_object().unwrap().iter().chain(v.as_object().unwrap_or(&empty)) {
        match k.as_str() {
            "time" => {}
            "elevation" | "rotation" => n.set_prop(&format!("sun_{k}"), &json!(x.as_f64().ok_or_else(|| Error::invalid(format!("anime.{k} must be degrees")))?.to_radians()))?,
            k => {
                let to = names.iter().find(|m| m.0 == k || m.1 == k).ok_or_else(|| Error::not_found("anime sky setting", k, names.iter().map(|m| m.0).chain(["time", "elevation", "rotation"])))?;
                n.set_input(to.1, x)?;
            }
        }
    }
    Ok(n)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("light.add", light_add);
    r.op("light.rig", rig);
    r.op("camera.add", camera_add);
    r.op("camera.frame", frame);
    r.op("camera.active", active);
    r.op("camera.focus", focus);
    r.op("world.set", world_set);
}
