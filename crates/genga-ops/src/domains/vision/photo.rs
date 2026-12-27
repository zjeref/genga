//! `camera.match` and `image.depth`: standing where the photographer stood.

use crate::*;
use genga_core::*;
use genga_vision::{models, photo::{self, Known, Line, Near, View}};
use image::{ImageDecoder, RgbImage};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edge {
    from: [f32; 2],
    to: [f32; 2],
    /// the world axis along which this edge runs: "x" (to the side), "y" (away from the camera), "z" (up); leave it out if unsure
    axis: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Point {
    /// in the picture
    at: [f32; 2],
    /// where that is in the world, metres
    world: [f32; 3],
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Stretch {
    from: [f32; 2],
    to: [f32; 2],
    metres: f32,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Shadow {
    /// the top of something upright
    top: [f32; 2],
    /// its foot on the ground, straight below the top
    base: [f32; 2],
    /// the end of its shadow on the ground, which the top throws
    tip: [f32; 2],
}

/// Set up the scene for a photo: a camera with the photo's lens and view, the photo as background, a ground that only shows shadows, and light like in the photo. Objects placed on the ground then look as if they stood there.
///
/// Finds the camera from straight edges (rooms, streets, furniture), else from the ground. Places in the picture are 0..1 from its top left corner. The answer has a picture with a one-metre grid, a one-metre cube at the world's origin and the horizon drawn in: look at it. If it is off, help with two or more `lines`, the `horizon`, the `lens`, or `points`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Match {
    image: String,
    /// edges that you see in the photo: [{"from": [0.1, 0.8], "to": [0.4, 0.6], "axis": "y"}]
    lines: Option<Vec<Edge>>,
    /// four or more places whose position in the world you know: [{"at": [0.3, 0.7], "world": [0, 0, 0]}]
    points: Option<Vec<Point>>,
    /// two places on the horizon (the height of the camera's eye, where the ground ends)
    horizon: Option<[[f32; 2]; 2]>,
    /// focal length in mm on a 36 mm wide picture; default: from the photo's data or found
    lens: Option<f32>,
    /// of the camera over the ground, metres; default 1.6. Sets the size of everything
    height: Option<f32>,
    /// better than `height`: two places on the ground whose distance you know
    distance: Option<Stretch>,
    /// the place on the ground that becomes the world's origin; default [0.5, 0.75]
    origin: Option<[f32; 2]>,
    /// match the light (default true)
    light: Option<bool>,
    /// tells exactly where the sun stands
    shadow: Option<Shadow>,
    /// name of the new camera
    name: Option<String>,
    /// where to save the picture for checking
    picture: Option<String>,
}

/// A photo from disk, upright, and the lens it was taken with (mm on 36 mm) if the file says so.
fn open(s: &Session, path: &str) -> Result<(std::path::PathBuf, RgbImage, Option<f32>, bool)> {
    let at = s.doc.resolve_path(path);
    let bad = |e: String| Error::invalid(format!("{}: {e}; use PNG, JPEG, WebP or TIFF", at.display()));
    if !at.is_file() {
        return Err(Error::invalid(format!("there is no picture at {}", at.display())));
    }
    let mut d = image::ImageReader::open(&at).and_then(|r| r.with_guessed_format()).map_err(|e| Error::io(&at, e))?.into_decoder().map_err(|e| bad(e.to_string()))?;
    let lens = d.exif_metadata().ok().flatten().and_then(|e| lens_of(&e));
    let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut i = image::DynamicImage::from_decoder(d).map_err(|e| bad(e.to_string()))?;
    i.apply_orientation(turn);
    if i.width() < 32 || i.height() < 32 {
        return Err(Error::invalid("the picture is smaller than 32 pixels"));
    }
    Ok((at, i.to_rgb8(), lens, turn != image::metadata::Orientation::NoTransforms))
}
/// The focal length as if on 35 mm film, from the data that cameras write into their files.
fn lens_of(exif: &[u8]) -> Option<f32> {
    let e = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = e.starts_with(b"II");
    let u16_at = |i: usize| e.get(i..i + 2).map(|b| { let b = [b[0], b[1]]; if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } });
    let u32_at = |i: usize| e.get(i..i + 4).map(|b| { let b = [b[0], b[1], b[2], b[3]]; if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } });
    let find = |dir: usize, tag: u16| (0..u16_at(dir)? as usize).map(|k| dir + 2 + k * 12).find(|i| u16_at(*i) == Some(tag));
    let sub = u32_at(find(u32_at(4)? as usize, 0x8769)? + 8)? as usize;
    let mm = u16_at(find(sub, 0xA405)? + 8)? as f32;
    (5.0..2000.0).contains(&mm).then_some(mm)
}

fn inside(name: &str, p: [f32; 2]) -> Result<Vec2> {
    if p.iter().all(|v| (-0.5..=1.5).contains(v)) { Ok(Vec2::from(p)) } else { Err(Error::invalid(format!("`{name}`: {p:?} is not a place in the picture; give 0..1 from the top left corner, e.g. [0.5, 0.75]"))) }
}

pub(super) fn matching(s: &mut Session, p: Match) -> Result<Value> {
    let (path, img, film, turned) = open(s, &p.image)?;
    let size = vec2(img.width() as f32, img.height() as f32);
    let long = size.max_element();
    if p.lens.is_some_and(|l| !(5.0..=2000.0).contains(&l)) {
        return Err(Error::invalid("`lens` is in mm on a 36 mm wide picture: 24 is wide, 50 normal, 100 tele"));
    }
    let height = p.height.unwrap_or(1.6);
    if !(0.01..=5000.0).contains(&height) {
        return Err(Error::invalid("`height` of the camera must be between 0.01 and 5000 metres"));
    }
    // the data of a photo counts the diagonal of 35 mm film
    let film = film.map(|mm| mm / 43.27 * size.length());
    let focal = p.lens.map(|l| l / 36.0 * long).or(film);
    let mut known = Known { focal, ..Default::default() };
    for l in p.lines.iter().flatten() {
        let axis = match l.axis.as_deref().map(str::to_lowercase).as_deref() {
            None => None,
            Some("x") => Some(0),
            Some("y") => Some(1),
            Some("z") => Some(2),
            Some(o) => return Err(Error::invalid(format!("`axis`: \"{o}\"; use \"x\" (sideways), \"y\" (away) or \"z\" (up)"))),
        };
        known.lines.push((Line { a: inside("lines", l.from)? * size, b: inside("lines", l.to)? * size }, axis));
    }
    let near = if models::model(models::DEPTH).ready() { s.progress(0.1, "looking at the depth")?; Some(photo::near(&img, 518)?) } else { None };
    s.progress(0.5, "looking for the camera")?;
    let found = photo::lines(&img);
    let mut from = "";
    let mut stand: Option<Vec3> = None;
    let mut miss = None;
    let mut view: Option<View> = None;
    if let Some(points) = &p.points {
        let v = points.iter().map(|p| Ok((inside("points", p.at)? * size, Vec3::from(p.world)))).collect::<Result<Vec<_>>>()?;
        let (w, at, m) = photo::from_points(&v, focal, size).ok_or_else(|| Error::invalid(format!("`points`: {} are too few; give at least four that are not on one line (three when `lens` is given)", v.len())))?;
        if m > 0.02 * long {
            s.note(format!("the points miss their places by {:.1} % of the picture on average: check their positions", m / long * 100.0));
        }
        (view, stand, miss, from) = (Some(w), Some(at), Some(m), "points");
    } else if let Some([a, b]) = p.horizon {
        let (a, b) = (inside("horizon", a)? * size, inside("horizon", b)? * size);
        let turn = photo::level(a, b, focal.unwrap_or(0.85 * long), size).ok_or_else(|| Error::invalid("`horizon` needs two different places, best at the left and right side"))?;
        (view, from) = (Some(turn), "horizon");
    }
    if view.is_none() {
        let lines = photo::from_lines(&found, &known, size).filter(|v| v.sure > 0.2 || !known.lines.is_empty());
        let ground = || near.as_ref().and_then(|n| photo::from_ground(n, focal, size));
        if let Some(v) = lines {
            (view, from) = (Some(v), "edges");
        } else if let Some(v) = ground() {
            (view, from) = (Some(v), "ground");
            s.note("too few straight edges: the camera follows from the ground and the horizon, the lens is a guess. `horizon`, `lines` or `lens` make it better");
        }
    }
    let view = view.unwrap_or_else(|| {
        from = "guess";
        s.note("nothing in this picture tells how the camera stood; this is a level camera at eye height. Give `horizon`, `lines` or `points`");
        let y = size.y * 0.42;
        photo::level(vec2(0.0, y), vec2(size.x, y), focal.unwrap_or(0.85 * long), size).expect("a level line")
    });
    let lens_known = focal.is_some() || view.lens_found && from != "horizon";
    if !lens_known && from != "guess" && from != "ground" {
        s.note("the focal length does not follow from this picture; if objects look too deep or too flat, give `lens` (phones: about 26)");
    }

    // how high, and where the origin is
    let mut high = height;
    let hit = |px: Vec2, h: f32| { let d = view.ray(px, size); (d.z < -1e-3).then(|| d * (h / -d.z)) };
    if let Some(d) = &p.distance {
        let (a, b) = (inside("distance", d.from)? * size, inside("distance", d.to)? * size);
        let (Some(a), Some(b)) = (hit(a, 1.0), hit(b, 1.0)) else { return Err(Error::invalid("`distance`: both places must be on the ground, below the horizon")) };
        if d.metres <= 0.0 || a.distance(b) < 1e-4 {
            return Err(Error::invalid("`distance` needs two different places and `metres` above 0"));
        }
        high = d.metres / a.distance(b);
    }
    let at = match stand {
        Some(at) => at,
        None => {
            let o = inside("origin", p.origin.unwrap_or([0.5, 0.75]))? * size;
            match hit(o, high).filter(|d| d.length() < 200.0 * high) {
                Some(d) => (-d).with_z(high),
                None => {
                    if p.origin.is_some() { return Err(Error::invalid("`origin` is above the horizon; choose a place on the ground")) }
                    let ahead = (view.turn * Vec3::NEG_Z).with_z(0.0).normalize_or(Vec3::Y);
                    (ahead * -4.0 * high).with_z(high)
                }
            }
        }
    };

    // the light
    let scale = near.as_ref().and_then(|n| photo::measure(n, &view, size, at.z.abs().max(0.01)));
    let mut light = near.as_ref().zip(scale).map(|(n, k)| photo::light(&img, n, &view, k));
    let sun = match &p.shadow {
        Some(h) => {
            let (top, base, tip) = (inside("shadow", h.top)? * size, inside("shadow", h.base)? * size, inside("shadow", h.tip)? * size);
            let (Some(b), Some(t)) = (hit(base, at.z), hit(tip, at.z)) else { return Err(Error::invalid("`shadow`: `base` and `tip` must be on the ground, below the horizon")) };
            // the top is over the base, on its line of sight
            let d = view.ray(top, size);
            let k = b.with_z(0.0).dot(d.with_z(0.0)) / d.with_z(0.0).length_squared().max(1e-6);
            Some(((b.with_z(d.z * k)) - t).try_normalize().filter(|v| v.z > 0.02).ok_or_else(|| Error::invalid("`shadow`: the light would come from below; `top` is the upper end of the object, `tip` the end of its shadow"))?)
        }
        None => None,
    };
    if let Some(d) = sun {
        let l = light.get_or_insert(photo::Light { to: d, sun: Vec3::splat(1.2), sky: Vec3::splat(0.6), sure: 1.0 });
        (l.to, l.sure) = (d, 1.0);
        // a hard shadow: most of the light is sun
        let all = l.sun.element_sum() + l.sky.element_sum();
        (l.sun, l.sky) = (l.sun * (0.7 * all / l.sun.element_sum()), l.sky * (0.3 * all / l.sky.element_sum()));
    }

    // the scene
    s.progress(0.8, "setting up the scene")?;
    let file = if turned { pictures::store(&image::DynamicImage::ImageRgb8(img.clone()).to_rgba8(), None, "upright")? } else { path };
    let picture = s.sub("image.add", json!({ "path": file }))?["name"].clone();
    let name = unique_name(p.name.as_deref().unwrap_or("Photo Camera"), |n| s.doc.objects.contains_key(n) || s.doc.cameras.contains_key(n));
    let lens = view.focal / long * 36.0;
    s.doc.cameras.insert(name.clone(), Arc::new(Camera { lens, sensor_width: 36.0, clip_start: 0.02, clip_end: 5000.0, ..Default::default() }));
    s.doc.add_object(&name, Object::new(ObjectData::Camera(name.clone())));
    s.set_matrix_world(&name, Affine3A::from_rotation_translation(view.turn, at))?;
    s.doc.scene_mut().camera = Some(name.clone());
    let k = (1920.0 / long).min(1.0);
    let even = |v: f32| ((v * k / 2.0).round() as u32 * 2).max(2);
    s.sub("scene.set", json!({ "width": even(size.x), "height": even(size.y) }))?;
    s.doc.scene_mut().view.view_transform = ViewTransform::Standard;
    let l = light.unwrap_or(photo::Light { to: vec3(-0.4, -0.5, 0.75).normalize(), sun: Vec3::splat(0.8), sky: Vec3::splat(0.7), sure: 0.0 });
    let sky = l.sky.max_element().max(1e-3);
    s.sub("node.tree", json!({ "owner": "world",
        "nodes": {
            "Coordinates": { "type": "ShaderNodeTexCoord" },
            "Photo": { "type": "ShaderNodeTexImage", "props": { "image": picture, "extension": "EXTEND" } },
            "Seen": { "type": "ShaderNodeBackground" },
            "Light": { "type": "ShaderNodeBackground", "inputs": { "Color": [l.sky.x / sky, l.sky.y / sky, l.sky.z / sky, 1.0], "Strength": sky } },
            "Ray": { "type": "ShaderNodeLightPath" },
            "Mix": { "type": "ShaderNodeMixShader" },
            "Out": { "type": "ShaderNodeOutputWorld" }
        },
        "links": [["Coordinates", "Window", "Photo", "Vector"], ["Photo", "Color", "Seen", "Color"], ["Ray", "Is Camera Ray", "Mix", "Fac"], ["Light", "Background", "Mix", "1"], ["Seen", "Background", "Mix", "2"], ["Mix", "Shader", "Out", "Surface"]]
    }))?;
    // shadows fall on a plane that nobody sees
    let wide = (60.0 * at.z.abs()).clamp(5.0, 400.0);
    let ground = unique_name("Photo Ground", |n| s.doc.objects.contains_key(n) || s.doc.meshes.contains_key(n));
    let m = Mesh::from_polygons([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].iter().map(|c| vec3(c[0], c[1], 0.0) * wide).collect(), &[[0u32, 1, 2, 3]], &[])?;
    s.doc.meshes.insert(ground.clone(), Arc::new(m));
    let mut o = Object::new(ObjectData::Mesh(ground.clone()));
    o.is_shadow_catcher = true;
    s.doc.add_object(&ground, o);
    let mut lamp = Value::Null;
    if p.light.unwrap_or(true) {
        let n = unique_name("Photo Sun", |n| s.doc.objects.contains_key(n) || s.doc.lights.contains_key(n));
        let most = l.sun.max_element().max(1e-3);
        // unsure or weak light: soft shadows
        let angle = if sun.is_some() { 1.0f32 } else { 12.0 - 9.0 * l.sure };
        s.doc.lights.insert(n.clone(), Arc::new(Light { kind: LightKind::Sun, color: (l.sun / most).to_array(), energy: most * std::f32::consts::PI, angle: angle.to_radians(), ..Default::default() }));
        s.doc.add_object(&n, Object::new(ObjectData::Light(n.clone())));
        s.set_matrix_world(&n, Affine3A::from_rotation_translation(Quat::from_rotation_arc(Vec3::Z, l.to), l.to * 5.0))?;
        lamp = json!(n);
        if l.sure < 0.3 {
            s.note(if near.is_none() { "without the depth network the direction of the light is a guess: vision.setup {\"models\": \"depth\", \"confirm\": true}, or `shadow` with the end of a shadow".to_string() } else { "the light comes from everywhere, or its direction is hard to see; `shadow` tells it exactly".to_string() });
        }
    }

    let check = drawing(&img, &view, at, if known.lines.is_empty() { &found } else { &[] }, &known);
    let file = pictures::store(&image::DynamicImage::ImageRgb8(check).to_rgba8(), p.picture.as_deref(), "camera")?;
    let num = super::super::num;
    let far = |x: f32| view.pixel(view.ray(vec2(x * size.x, size.y / 2.0), size).with_z(0.0), size).map(|p| num(p.y / size.y));
    Ok(json!({
        "camera": name, "lens": num(lens), "lens_from": if p.lens.is_some() { "you" } else if film.is_some() { "the photo's data" } else if lens_known { "the picture" } else { "a guess" },
        "looks_down": num(view.tilt().to_degrees()), "tipped": num(view.roll().to_degrees()), "height": num(at.z), "location": super::super::xyz(at),
        "from": from, "certainty": num(view.sure), "misses_pixels": miss.map(num), "horizon": [far(0.0), far(1.0)],
        "ground": ground, "sun": lamp, "sun_elevation": num(l.to.z.asin().to_degrees()), "sun_azimuth": num(l.to.x.atan2(l.to.y).to_degrees()), "light_certainty": num(l.sure),
        "picture": file, "next": "look at the picture: the grid must lie on the ground and the cube stand upright. Then put objects on the ground around the origin and render"
    }))
}

/// The photo with the edges in the colours of their axes, the horizon, a grid and a cube of 1 m.
fn drawing(img: &RgbImage, view: &View, at: Vec3, lines: &[Line], known: &Known) -> RgbImage {
    let k = (1400.0 / img.width().max(img.height()) as f32).min(1.0);
    let (w, h) = ((img.width() as f32 * k) as u32, (img.height() as f32 * k) as u32);
    let mut out = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
    let size = vec2(img.width() as f32, img.height() as f32);
    const AXES: [[u8; 3]; 3] = [[255, 70, 60], [70, 210, 80], [70, 130, 255]];
    for (l, axis) in lines.iter().take(150).map(|l| (l, None)).chain(known.lines.iter().map(|(l, a)| (l, *a))) {
        // the axis whose vanishing point the edge meets
        let mid = (l.a + l.b) / 2.0;
        let dir = (l.b - l.a).normalize_or(Vec2::X);
        let off = |a: Vec3| { let d = view.ray(mid, size); let to = view.pixel(d + a * 0.02, size).unwrap_or(mid) - mid; to.normalize_or(vec2(-dir.y, dir.x)).perp_dot(dir).abs() };
        let best = axis.or_else(|| (0..3).filter(|i| off(Vec3::AXES[*i]) < 0.035).min_by(|a, b| off(Vec3::AXES[*a]).total_cmp(&off(Vec3::AXES[*b]))));
        genga_vision::line(&mut out, l.a * k, l.b * k, best.map_or([150; 3], |i| AXES[i]), 1.0);
    }
    let mut stroke = |a: Vec3, b: Vec3, c: [u8; 3], r: f32| {
        // only what is in front of the camera
        let ahead = view.turn * Vec3::NEG_Z;
        let (mut a, mut b) = (a - at, b - at);
        let (da, db) = (a.dot(ahead) - 0.05, b.dot(ahead) - 0.05);
        if da < 0.0 && db < 0.0 { return }
        if da < 0.0 { a = a.lerp(b, da / (da - db)) }
        if db < 0.0 { b = b.lerp(a, db / (db - da)) }
        if let (Some(a), Some(b)) = (view.pixel(a, size), view.pixel(b, size)) {
            let wide = size.max_element() * 3.0;
            if a.abs().max_element() < wide && b.abs().max_element() < wide { genga_vision::line(&mut out, a * k, b * k, c, r) }
        }
    };
    let step = { let u = at.z.abs() / 1.6; 10f32.powf(u.max(0.01).log10().round()) };
    for i in -4..=4 {
        // in pieces, so that nothing near the camera vanishes
        for j in -4..4 {
            let (i, j) = (i as f32 * step, j as f32 * step);
            stroke(vec3(i, j, 0.0), vec3(i, j + step, 0.0), [235, 235, 235], 0.7);
            stroke(vec3(j, i, 0.0), vec3(j + step, i, 0.0), [235, 235, 235], 0.7);
        }
    }
    let c = |i: usize| vec3(if i & 1 == 0 { -0.5 } else { 0.5 }, if i & 2 == 0 { -0.5 } else { 0.5 }, if i & 4 == 0 { 0.0 } else { 1.0 }) * step;
    for i in 0..8usize {
        for (b, color) in AXES.iter().enumerate() {
            if i & (1 << b) == 0 { stroke(c(i), c(i | 1 << b), *color, 1.6) }
        }
    }
    let ends = [0.0, 1.0].map(|x| view.pixel(view.ray(vec2(x * size.x, size.y / 2.0), size).with_z(0.0), size));
    if let [Some(a), Some(b)] = ends { genga_vision::line(&mut out, a * k, b * k, [255, 220, 40], 1.2) }
    out
}

// ---------------------------------------------------------------- depth

/// Turn a flat picture into depth: a relief whose near parts move against the far ones when the camera moves (backgrounds with parallax), or a grey depth picture (white = near).
///
/// The relief is a mesh with the picture on it, seen from its own camera exactly like the picture. Edges between near and far are cut, and what appears behind them is filled in from the surroundings; moves of about a tenth of the distance to the nearest thing look right. With `camera` from camera.match it stands on that camera's ground, in metres.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Depth {
    image: String,
    /// "relief" (default) or "picture"
    #[serde(rename = "as")]
    kind: Option<String>,
    /// distance of the nearest and the farthest things, metres; default [2, 20]. Not used with `camera`
    range: Option<[f32; 2]>,
    /// a camera that camera.match made for this picture
    camera: Option<String>,
    /// focal length in mm on a 36 mm wide picture (default 30), without `camera`
    lens: Option<f32>,
    /// squares along the longer side of the mesh, 32 to 1024 (default 320)
    detail: Option<u32>,
    /// fill in what the near parts hide (default true)
    behind: Option<bool>,
    /// true = lit by the lights of the scene; default: shows the picture as it is
    #[serde(default)]
    lit: bool,
    /// name of the new object
    name: Option<String>,
    /// for "picture": where to save it (16-bit PNG)
    output: Option<String>,
}

pub(super) fn depth(s: &mut Session, p: Depth) -> Result<Value> {
    let kind = p.kind.as_deref().unwrap_or("relief");
    if !["relief", "picture"].contains(&kind) {
        return Err(Error::invalid(format!("`as`: \"{kind}\"; use \"relief\" or \"picture\"")));
    }
    let [close, far] = p.range.unwrap_or([2.0, 20.0]);
    if !(close > 0.0 && far > close && far.is_finite()) {
        return Err(Error::invalid("`range` is [nearest, farthest] in metres, e.g. [2, 20]"));
    }
    let detail = p.detail.unwrap_or(320);
    if !(32..=1024).contains(&detail) {
        return Err(Error::invalid("`detail` must be between 32 and 1024"));
    }
    models::need(&[models::DEPTH])?;
    let (path, img, _, turned) = open(s, &p.image)?;
    s.progress(0.1, "looking at the picture")?;
    let near = photo::near(&img, 518)?;
    let (lo, hi) = { let mut v = near.v.clone(); v.sort_by(f32::total_cmp); (v[v.len() / 200], v[v.len() - 1 - v.len() / 500]) };
    let part = |v: f32| ((v - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
    let size = vec2(img.width() as f32, img.height() as f32);
    if kind == "picture" {
        let out = image::ImageBuffer::from_fn(img.width(), img.height(), |x, y| image::Luma([(part(near.at((vec2(x as f32, y as f32) + 0.5) / size)) * 65535.0) as u16]));
        let file = match &p.output { Some(o) => s.doc.resolve_path(o), None => pictures::store(&image::RgbaImage::new(1, 1), None, "depth")? };
        image::DynamicImage::ImageLuma16(out).save_with_format(&file, image::ImageFormat::Png).map_err(|e| Error::other(format!("{}: {e}", file.display())))?;
        return Ok(json!({ "picture": file, "size": [img.width(), img.height()], "white": "near" }));
    }

    // the camera from which the relief looks like the picture
    let long = size.max_element();
    let (view, at, over) = match &p.camera {
        Some(c) => {
            let ObjectData::Camera(d) = &s.doc.object(c)?.data else { return Err(Error::invalid(format!("\"{c}\" is not a camera; camera.match makes one for a photo"))) };
            let lens = s.doc.camera(d)?.lens;
            let (_, q, t) = s.matrix_world(c)?.to_scale_rotation_translation();
            let v = View { turn: q, focal: lens / 36.0 * long, sure: 1.0, lens_found: true };
            let k = photo::measure(&near, &v, size, t.z.abs().max(0.01));
            if k.is_none() { s.note("no ground was found in this picture, so `range` decides about the distances") }
            (v, t, k)
        }
        None => (View { turn: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), focal: p.lens.unwrap_or(30.0) / 36.0 * long, sure: 1.0, lens_found: false }, vec3(0.0, 0.0, 1.6), None),
    };
    // 1 / distance along the view
    let inverse = |v: f32| match over {
        Some([k, o]) => ((v - o) / k).clamp(1.0 / 300.0, 20.0 / at.z.abs().max(0.05)),
        None => 1.0 / far + (1.0 / close - 1.0 / far) * part(v),
    };
    s.progress(0.6, "building the relief")?;
    let r = relief(&img, &near, &inverse, detail as usize, p.behind.unwrap_or(true));
    let name = unique_name(&p.name.clone().unwrap_or_else(|| path.file_stem().map_or("Relief".into(), |f| f.to_string_lossy().to_string())), |n| s.doc.objects.contains_key(n) || s.doc.meshes.contains_key(n));
    let file = if turned { pictures::store(&image::DynamicImage::ImageRgb8(img.clone()).to_rgba8(), None, "upright")? } else { path };
    let picture = s.sub("image.add", json!({ "path": file }))?["name"].as_str().unwrap_or_default().to_string();
    let mut made = vec![];
    let mut count = 0;
    for (k, layer) in r.into_iter().enumerate() {
        let n = if k == 0 { name.clone() } else { format!("{name} Behind") };
        let n = unique_name(&n, |n| s.doc.objects.contains_key(n) || s.doc.meshes.contains_key(n));
        let texture = match layer.picture {
            None => picture.clone(),
            Some(i) => {
                let mut b = std::io::Cursor::new(vec![]);
                i.write_to(&mut b, image::ImageFormat::Png).map_err(|e| Error::other(e.to_string()))?;
                let n = unique_name(&n, |n| s.doc.images.contains_key(n));
                s.doc.images.insert(n.clone(), Arc::new(Image { packed: b.into_inner().into(), ..Default::default() }));
                n
            }
        };
        let points: Vec<Vec3> = layer.spots.iter().map(|(uv, d)| { let p = *uv * size; view.turn.inverse() * view.ray(p, size) / *d }).collect();
        let mut m = Mesh::from_polygons(points, &layer.faces, &[])?;
        let uv: Vec<Vec2> = m.corner_verts.iter().map(|v| { let u = layer.spots[*v as usize].0; vec2(u.x, 1.0 - u.y) }).collect();
        m.uv_maps.push(UvMap { name: "UVMap".into(), data: uv.into() });
        count += layer.faces.len();
        s.doc.meshes.insert(n.clone(), Arc::new(m));
        // its origin is the eye: the relief can be scaled there without a visible change
        s.doc.add_object(&n, Object::new(ObjectData::Mesh(n.clone())));
        s.set_matrix_world(&n, Affine3A::from_rotation_translation(view.turn, at))?;
        let (shader, socket) = if p.lit { ("ShaderNodeBsdfDiffuse", "BSDF") } else { ("ShaderNodeEmission", "Emission") };
        let mat = unique_name(&n, |n| s.doc.materials.contains_key(n));
        s.sub("node.tree", json!({ "owner": mat, "nodes": { "Picture": { "type": "ShaderNodeTexImage", "props": { "image": texture, "extension": "EXTEND" } }, "Surface": { "type": shader }, "Out": { "type": "ShaderNodeOutputMaterial" } }, "links": [["Picture", "Color", "Surface", "Color"], ["Surface", socket, "Out", "Surface"]] }))?;
        s.sub("material.assign", json!({ "objects": n, "material": mat }))?;
        made.push(n);
    }
    let mut camera = p.camera.clone();
    if camera.is_none() {
        let n = unique_name(&format!("{name} Camera"), |n| s.doc.objects.contains_key(n) || s.doc.cameras.contains_key(n));
        s.doc.cameras.insert(n.clone(), Arc::new(Camera { lens: view.focal / long * 36.0, sensor_width: 36.0, clip_end: 2000.0, ..Default::default() }));
        s.doc.add_object(&n, Object::new(ObjectData::Camera(n.clone())));
        s.set_matrix_world(&n, Affine3A::from_rotation_translation(view.turn, at))?;
        if s.doc.scene.camera.is_none() { s.doc.scene_mut().camera = Some(n.clone()) }
        camera = Some(n);
    }
    let dist = |v: f32| super::super::num(1.0 / inverse(v));
    Ok(json!({ "objects": made, "camera": camera, "faces": count, "nearest": dist(hi), "farthest": dist(lo), "metric": over.is_some(), "next": "key the camera a little sideways or forwards for parallax; scene.set gives the picture the right width and height" }))
}

struct Layer {
    /// place in the picture 0..1, and 1 / distance
    spots: Vec<(Vec2, f32)>,
    faces: Vec<[u32; 4]>,
    /// another picture than the original
    picture: Option<RgbImage>,
}
fn relief(img: &RgbImage, near: &Near, inverse: &dyn Fn(f32) -> f32, detail: usize, behind: bool) -> Vec<Layer> {
    let size = vec2(img.width() as f32, img.height() as f32);
    let k = detail as f32 / size.max_element();
    let (w, h) = (((size.x * k).round() as usize).max(2), ((size.y * k).round() as usize).max(2));
    let uv = |x: usize, y: usize| vec2(x as f32 / w as f32, y as f32 / h as f32);
    let n = (w + 1) * (h + 1);
    let mut d: Vec<f32> = (0..n).map(|i| inverse(near.at(uv(i % (w + 1), i / (w + 1))))).collect();
    let around = |d: &[f32], i: usize, r: usize| { let (x, y) = (i % (w + 1), i / (w + 1)); let mut m = (f32::MAX, f32::MIN); for b in y.saturating_sub(r)..=(y + r).min(h) { for a in x.saturating_sub(r)..=(x + r).min(w) { let v = d[b * (w + 1) + a]; m = (m.0.min(v), m.1.max(v)) } } m };
    // the network blurs the step between near and far: decide for one side
    for _ in 0..3 {
        let old = d.clone();
        for i in 0..n {
            let (lo, hi) = around(&old, i, 1);
            let (wl, wh) = around(&old, i, 2);
            if wh > wl * 1.18 { d[i] = if old[i] - lo < hi - old[i] { lo } else { hi } }
        }
    }
    let torn = |d: &[f32], q: &[usize; 4]| { let (mut lo, mut hi) = (f32::MAX, f32::MIN); q.iter().for_each(|i| { lo = lo.min(d[*i]); hi = hi.max(d[*i]) }); hi > lo * 1.16 };
    let quads = || (0..w * h).map(|i| { let a = i / w * (w + 1) + i % w; [a, a + w + 1, a + w + 2, a + 1] });
    let build = |d: &[f32], keep: &dyn Fn(&[usize; 4]) -> bool, picture| {
        let mut place = vec![u32::MAX; n];
        let mut l = Layer { spots: vec![], faces: vec![], picture };
        for q in quads().filter(|q| keep(q)) {
            l.faces.push(q.map(|i| { if place[i] == u32::MAX { place[i] = l.spots.len() as u32; l.spots.push((uv(i % (w + 1), i / (w + 1)), d[i])) } place[i] }));
        }
        l
    };
    let mut out = vec![build(&d, &|q| !torn(&d, q), None)];
    if !behind {
        return out;
    }
    // everything that stands in front of something farther nearby goes away and is filled from there
    let reach = (detail / 28).max(3);
    let front: Vec<bool> = (0..n).map(|i| d[i] > around(&d, i, reach).0 * 1.22).collect();
    if !front.iter().any(|f| *f) {
        return out;
    }
    let (gw, gh) = (w + 1, h + 1);
    let deep: Vec<f32> = (0..n).map(|i| if front[i] { around(&d, i, reach).0 * 0.97 } else { d[i] * 0.985 }).collect();
    // the object goes on behind its rim: no colours from there either
    let least = |v: &[f32], step: usize, len: usize| -> Vec<f32> { (0..n).map(|i| { let k = i / step % len; let first = i - k * step; (k.saturating_sub(4 * reach)..=(k + 4 * reach).min(len - 1)).map(|k| v[first + k * step]).fold(f32::MAX, f32::min) }).collect() };
    let wall = least(&least(&d, 1, gw), gw, gh);
    let solid: Vec<bool> = (0..n).map(|i| front[i] || d[i] > wall[i] * 1.22).collect();
    // the colours the same way, on up to 1024 pixels
    let c = (1024.0 / size.max_element()).min(1.0);
    let (cw, ch) = (((size.x * c) as usize).max(2), ((size.y * c) as usize).max(2));
    let small = image::imageops::resize(img, cw as u32, ch as u32, image::imageops::FilterType::Triangle);
    let near_front = |x: usize, y: usize| { let g = vec2((x as f32 + 0.5) / cw as f32 * w as f32, (y as f32 + 0.5) / ch as f32 * h as f32); let (gx, gy) = (g.x.round() as usize, g.y.round() as usize); (gy.saturating_sub(1)..=(gy + 1).min(h)).any(|b| (gx.saturating_sub(1)..=(gx + 1).min(w)).any(|a| solid[b * gw + a])) };
    let hole: Vec<bool> = (0..cw * ch).map(|i| near_front(i % cw, i / cw)).collect();
    let v = fill(cw, ch, &small.pixels().map(|p| p.0.map(|c| c as f32)).collect::<Vec<_>>(), &hole);
    let picture = RgbImage::from_fn(cw as u32, ch as u32, |x, y| image::Rgb(v[y as usize * cw + x as usize].map(|c| c.round() as u8)));
    let wide: Vec<bool> = (0..n).map(|i| { let (x, y) = (i % gw, i / gw); (y.saturating_sub(2)..=(y + 2).min(h)).any(|b| (x.saturating_sub(2)..=(x + 2).min(w)).any(|a| front[b * gw + a])) }).collect();
    // farther in than the filled rim the object itself goes on: that is not what lies behind it
    let behind = |i: usize| deep[i] <= around(&deep, i, reach).0 * 1.22;
    out.push(build(&deep, &|q| q.iter().any(|i| wide[*i]) && q.iter().all(|i| behind(*i)), Some(picture)));
    out
}
/// Fill holes smoothly from their surroundings: averages of ever larger cells, then back down.
fn fill(w: usize, h: usize, v: &[[f32; 3]], hole: &[bool]) -> Vec<[f32; 3]> {
    if w < 3 && h < 3 || !hole.iter().any(|h| *h) {
        return v.to_vec();
    }
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let mut sum = vec![[0f32; 4]; hw * hh];
    for i in (0..w * h).filter(|i| !hole[*i]) {
        let s = &mut sum[i / w / 2 * hw + i % w / 2];
        for k in 0..3 { s[k] += v[i][k] }
        s[3] += 1.0;
    }
    let half: Vec<[f32; 3]> = sum.iter().map(|s| std::array::from_fn(|k| s[k] / s[3].max(1.0))).collect();
    let gone: Vec<bool> = sum.iter().map(|s| s[3] == 0.0).collect();
    let half = if gone.iter().all(|g| *g) { half } else { fill(hw, hh, &half, &gone) };
    let mut out = v.to_vec();
    for i in (0..w * h).filter(|i| hole[*i]) {
        let (x, y) = (((i % w) as f32 - 0.5) / 2.0, ((i / w) as f32 - 0.5) / 2.0);
        let (x, y) = (x.clamp(0.0, hw as f32 - 1.0), y.clamp(0.0, hh as f32 - 1.0));
        let (a, b) = (x as usize, y as usize);
        let (c, d) = ((a + 1).min(hw - 1), (b + 1).min(hh - 1));
        let (fx, fy) = (x - a as f32, y - b as f32);
        out[i] = std::array::from_fn(|k| (half[b * hw + a][k] * (1.0 - fx) + half[b * hw + c][k] * fx) * (1.0 - fy) + (half[d * hw + a][k] * (1.0 - fx) + half[d * hw + c][k] * fx) * fy);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_step_is_cut_and_filled() {
        // a near square in front of a far wall
        let near = Near { size: [64, 64], v: (0..64 * 64).map(|i| if (20..44).contains(&(i % 64)) && (20..44).contains(&(i / 64)) { 1.0 } else { 0.0 }).collect() };
        let img = RgbImage::from_fn(128, 128, |x, y| if (40..88).contains(&x) && (40..88).contains(&y) { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) });
        let l = relief(&img, &near, &|v| 0.1 + 0.4 * v, 64, true);
        assert_eq!(l.len(), 2);
        assert!(l[0].faces.len() < 64 * 64 && l[0].faces.len() > 3600, "{}", l[0].faces.len());
        // no face reaches from near to far
        for f in &l[0].faces { let d = f.map(|i| l[0].spots[i as usize].1); assert!((d.iter().copied().fold(0.0, f32::max) - d.iter().copied().fold(9.0, f32::min)) < 0.05) }
        // behind the square there is wall
        assert!(l[1].spots.iter().all(|s| s.1 < 0.12));
        let p = l[1].picture.as_ref().unwrap();
        assert!(p.get_pixel(42, 64).0[2] > 200 && p.get_pixel(42, 64).0[0] < 60, "{:?}", p.get_pixel(42, 64));
    }
    #[test]
    fn the_lens_is_read_from_the_photo() {
        // big-endian TIFF: one entry that points to the second list, there the focal length
        let mut e = b"MM\0\x2a\0\0\0\x08".to_vec();
        e.extend([0, 1, 0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0]);
        e.extend([0, 1, 0xA4, 0x05, 0, 3, 0, 0, 0, 1, 0, 28, 0, 0]);
        assert_eq!(lens_of(&e), Some(28.0));
        assert_eq!(lens_of(&e[..20]), None);
    }
}
