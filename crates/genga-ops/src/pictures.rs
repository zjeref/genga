//! Small pictures to judge things by: thumbnails, contact sheets, comparisons.

use crate::*;
use image::{Rgba, RgbaImage};
use genga_core::*;
use std::path::PathBuf;

/// What to show, and how.
#[derive(Clone, Debug)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    /// fill the picture with these, in neutral light; empty = the scene through its own camera
    pub focus: Vec<String>,
    /// where the camera stands, seen from the object
    pub from: Vec3,
}
impl Default for Shot {
    fn default() -> Self {
        Shot { width: 320, height: 320, samples: 24, focus: vec![], from: vec3(-0.55, -1.0, 0.42) }
    }
}
/// Take a picture of a document. Always gives one: without a working renderer it is a plain preview.
pub fn shot(s: &mut Session, doc: &Doc, o: &Shot) -> RgbaImage {
    let mut t = Session::with(doc.bare());
    t.recording = false;
    if let Some(r) = s.take_renderer() {
        t.give_renderer(r);
    }
    let img = take(&mut t, o).unwrap_or_else(|e| {
        log::warn!("no rendered picture, using a preview: {e}");
        plain(&mut t, o)
    });
    if let Some(r) = t.take_renderer() {
        s.give_renderer(r);
    }
    img
}
fn take(t: &mut Session, o: &Shot) -> Result<RgbaImage> {
    let seen = t.doc.scene.camera_at(t.doc.scene.frame_current).is_some();
    if !o.focus.is_empty() || !seen {
        t.doc.scene_mut().render.resolution_x = o.width;
        t.doc.scene_mut().render.resolution_y = o.height;
        let c = t.call("camera.add", json!({ "name": "Picture" }))?.result["objects"][0]["name"].clone();
        let mut p = json!({ "camera": c, "direction": o.from, "margin": 0.06 });
        if !o.focus.is_empty() {
            p["objects"] = json!(o.focus);
        }
        t.call("camera.frame", p)?;
        t.call("camera.active", json!({ "camera": c }))?;
    }
    // the light comes from where the camera stands, so that a back is not dark
    if !o.focus.is_empty() {
        t.call("light.rig", json!({ "preset": "studio", "target": o.focus }))?;
    } else if t.doc.lights.is_empty() && !lit(&t.doc) {
        t.call("light.rig", json!({ "preset": "studio" }))?;
    }
    let r = &mut t.doc.scene_mut().render;
    (r.resolution_x, r.resolution_y, r.resolution_percentage) = (o.width, o.height, 100);
    (r.samples, r.use_motion_blur, r.use_denoising, r.film_transparent) = (o.samples, false, true, false);
    let e = t.eval();
    t.renderer()?.picture(&e)
}
/// Light from the world or from glowing materials?
fn lit(d: &Doc) -> bool {
    d.scene.world.as_ref().and_then(|w| d.worlds.get(w)).is_some_and(|w| {
        let t = &w.node_tree;
        // a plain background has its light in the node; pictures and skies light by themselves
        t.nodes.values().any(|n| n.kind.contains("TexSky") || n.kind.contains("TexEnvironment"))
            || t.nodes.values().filter(|n| n.kind == "ShaderNodeBackground").any(|n| {
                let c = n.inputs.get("Color").and_then(|c| color::parse_color(&json!(c)).ok()).unwrap_or([0.0; 4]);
                c[0].max(c[1]).max(c[2]) * n.inputs.get("Strength").and_then(|s| json!(s).as_f64()).unwrap_or(1.0) as f32 > 0.15
            })
    })
}
fn plain(t: &mut Session, o: &Shot) -> RgbaImage {
    let e = t.eval();
    let items: Vec<preview::Item> = e
        .objects
        .iter()
        .filter(|(n, _)| o.focus.is_empty() || o.focus.contains(n))
        .filter_map(|(_, x)| x.mesh.as_deref().map(|m| preview::Item { mesh: m, transform: x.matrix_world, color: [0.72, 0.7, 0.66], edges: false }))
        .collect();
    let p = preview::view(&items, -o.from.normalize_or(Vec3::Y), o.width as usize, o.height as usize);
    RgbaImage::from_fn(o.width, o.height, |x, y| {
        let c = p.rgb[(y * o.width + x) as usize];
        Rgba([c[0], c[1], c[2], 255])
    })
}

/// Pictures side by side in rows, each with a label.
pub fn sheet(pictures: &[(String, RgbaImage)], columns: usize) -> RgbaImage {
    let n = pictures.len().max(1);
    let columns = columns.clamp(1, n) as u32;
    let (w, h) = pictures.iter().fold((1, 1), |a, p| (a.0.max(p.1.width()), a.1.max(p.1.height())));
    let (gap, bar) = (6, 24);
    let rows = (n as u32).div_ceil(columns);
    let mut out = RgbaImage::from_pixel(columns * (w + gap) + gap, rows * (h + bar + gap) + gap, Rgba([24, 25, 28, 255]));
    for (i, (label, p)) in pictures.iter().enumerate() {
        let (x, y) = (gap + (i as u32 % columns) * (w + gap), gap + (i as u32 / columns) * (h + bar + gap));
        image::imageops::replace(&mut out, p, x as i64, (y + bar) as i64);
        write_text(&mut out, x + 4, y + 5, 2, label, (w.saturating_sub(8) / 12) as usize);
    }
    out
}
pub fn png(i: &RgbaImage) -> Vec<u8> {
    let mut b = std::io::Cursor::new(vec![]);
    // opaque pictures need no alpha
    _ = image::DynamicImage::ImageRgba8(i.clone()).to_rgb8().write_to(&mut b, image::ImageFormat::Png);
    b.into_inner()
}
/// Write a picture to `path`, or to a new file in the temporary folder.
pub fn store(i: &RgbaImage, path: Option<&str>, name: &str) -> Result<PathBuf> {
    let p = match path {
        Some(p) => PathBuf::from(p),
        None => {
            let dir = std::env::temp_dir().join("genga");
            std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            dir.join(format!("{name}-{t}.png"))
        }
    };
    std::fs::write(&p, png(i)).map_err(|e| Error::io(&p, e))?;
    Ok(p)
}

/// Columns of 5 x 7 dots, lowest bit on top, from space to underscore.
const FONT: [[u8; 5]; 64] = [
    [0, 0, 0, 0, 0], [0, 0, 0x5f, 0, 0], [0, 7, 0, 7, 0], [0x14, 0x7f, 0x14, 0x7f, 0x14], [0x24, 0x2a, 0x7f, 0x2a, 0x12], [0x23, 0x13, 8, 0x64, 0x62], [0x36, 0x49, 0x55, 0x22, 0x50], [0, 5, 3, 0, 0],
    [0, 0x1c, 0x22, 0x41, 0], [0, 0x41, 0x22, 0x1c, 0], [0x14, 8, 0x3e, 8, 0x14], [8, 8, 0x3e, 8, 8], [0, 0x50, 0x30, 0, 0], [8, 8, 8, 8, 8], [0, 0x60, 0x60, 0, 0], [0x20, 0x10, 8, 4, 2],
    [0x3e, 0x51, 0x49, 0x45, 0x3e], [0, 0x42, 0x7f, 0x40, 0], [0x42, 0x61, 0x51, 0x49, 0x46], [0x21, 0x41, 0x45, 0x4b, 0x31], [0x18, 0x14, 0x12, 0x7f, 0x10], [0x27, 0x45, 0x45, 0x45, 0x39], [0x3c, 0x4a, 0x49, 0x49, 0x30], [1, 0x71, 9, 5, 3],
    [0x36, 0x49, 0x49, 0x49, 0x36], [6, 0x49, 0x49, 0x29, 0x1e], [0, 0x36, 0x36, 0, 0], [0, 0x56, 0x36, 0, 0], [8, 0x14, 0x22, 0x41, 0], [0x14, 0x14, 0x14, 0x14, 0x14], [0, 0x41, 0x22, 0x14, 8], [2, 1, 0x51, 9, 6],
    [0x32, 0x49, 0x79, 0x41, 0x3e], [0x7e, 0x11, 0x11, 0x11, 0x7e], [0x7f, 0x49, 0x49, 0x49, 0x36], [0x3e, 0x41, 0x41, 0x41, 0x22], [0x7f, 0x41, 0x41, 0x22, 0x1c], [0x7f, 0x49, 0x49, 0x49, 0x41], [0x7f, 9, 9, 9, 1], [0x3e, 0x41, 0x49, 0x49, 0x7a],
    [0x7f, 8, 8, 8, 0x7f], [0, 0x41, 0x7f, 0x41, 0], [0x20, 0x40, 0x41, 0x3f, 1], [0x7f, 8, 0x14, 0x22, 0x41], [0x7f, 0x40, 0x40, 0x40, 0x40], [0x7f, 2, 0xc, 2, 0x7f], [0x7f, 4, 8, 0x10, 0x7f], [0x3e, 0x41, 0x41, 0x41, 0x3e],
    [0x7f, 9, 9, 9, 6], [0x3e, 0x41, 0x51, 0x21, 0x5e], [0x7f, 9, 0x19, 0x29, 0x46], [0x46, 0x49, 0x49, 0x49, 0x31], [1, 1, 0x7f, 1, 1], [0x3f, 0x40, 0x40, 0x40, 0x3f], [0x1f, 0x20, 0x40, 0x20, 0x1f], [0x3f, 0x40, 0x38, 0x40, 0x3f],
    [0x63, 0x14, 8, 0x14, 0x63], [7, 8, 0x70, 8, 7], [0x61, 0x51, 0x49, 0x45, 0x43], [0, 0x7f, 0x41, 0x41, 0], [2, 4, 8, 0x10, 0x20], [0, 0x41, 0x41, 0x7f, 0], [4, 2, 1, 2, 4], [0x40, 0x40, 0x40, 0x40, 0x40],
];
fn write_text(i: &mut RgbaImage, x: u32, y: u32, size: u32, text: &str, most: usize) {
    for (n, c) in text.chars().take(most).enumerate() {
        let c = c.to_ascii_uppercase();
        let g = FONT[if (' '..='_').contains(&c) { c as usize - 32 } else { 31 }];
        for (cx, col) in g.iter().enumerate() {
            for cy in 0..7 {
                if col >> cy & 1 == 0 {
                    continue;
                }
                for d in 0..size * size {
                    let (px, py) = (x + (n as u32 * 6 + cx as u32) * size + d % size, y + cy * size + d / size);
                    if px < i.width() && py < i.height() {
                        i.put_pixel(px, py, Rgba([236, 232, 222, 255]));
                    }
                }
            }
        }
    }
}

/// A mesh from four sides, each group of faces in its own colour with its number on it.
pub fn numbered(m: &Mesh, groups: &[i32]) -> RgbaImage {
    const N: usize = 560;
    let (tris, faces) = m.triangulate();
    let of = |t: usize| groups.get(faces[t] as usize).copied().unwrap_or(1);
    let b = m.bounds();
    let (mid, r) = (b.center(), b.radius().max(1e-9));
    // neighbours in number are far apart in hue
    let paint = |g: i32| Vec3::from(color::hsv_to_rgb([(g as f32 * 0.381966).fract(), 0.5 + 0.2 * (g % 3) as f32 / 2.0, 0.95]));
    let views = [("front left", vec3(-0.7, -1.0, 0.5)), ("back right", vec3(0.7, 1.0, 0.5)), ("top", vec3(0.0, -0.05, 1.0)), ("below", vec3(0.5, -0.6, -1.0))];
    let pics: Vec<(String, RgbaImage)> = views
        .iter()
        .map(|(name, from)| {
            let d = from.normalize();
            let right = Vec3::Z.cross(d).normalize();
            let up = d.cross(right);
            let k = N as f32 * 0.47 / r;
            let see = |p: Vec3| { let q = p - mid; vec3(N as f32 * 0.5 + q.dot(right) * k, N as f32 * 0.5 - q.dot(up) * k, q.dot(d)) };
            let mut near = vec![f32::MIN; N * N];
            let mut id = vec![0i32; N * N];
            let mut out = RgbaImage::from_pixel(N as u32, N as u32, Rgba([44, 46, 50, 255]));
            for (t, v) in tris.iter().enumerate() {
                let p = v.map(|c| m.positions[m.corner_verts[c as usize] as usize]);
                let [a, b, c] = p.map(see);
                let area = (b - a).truncate().perp_dot((c - a).truncate());
                if area.abs() < 1e-6 { continue }
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(d);
                let light = 0.4 + 0.6 * (n.dot((d + up * 0.5 - right * 0.4).normalize())).abs();
                let g = of(t);
                let rgb = (paint(g) * light * 255.0).to_array().map(|c| c.clamp(0.0, 255.0) as u8);
                let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
                for y in lo.y.max(0.0) as usize..=(hi.y as usize).min(N - 1) {
                    for x in lo.x.max(0.0) as usize..=(hi.x as usize).min(N - 1) {
                        let q = vec2(x as f32 + 0.5, y as f32 + 0.5);
                        let u = (b.truncate() - q).perp_dot(c.truncate() - q) / area;
                        let v = (c.truncate() - q).perp_dot(a.truncate() - q) / area;
                        if u < 0.0 || v < 0.0 || u + v > 1.0 { continue }
                        let z = a.z * u + b.z * v + c.z * (1.0 - u - v);
                        let i = y * N + x;
                        if z > near[i] {
                            (near[i], id[i]) = (z, g);
                            out.put_pixel(x as u32, y as u32, Rgba([rgb[0], rgb[1], rgb[2], 255]));
                        }
                    }
                }
            }
            // how far each pixel is from the border of its group: the number stands where it is widest
            let mut deep: Vec<u16> = id.iter().map(|g| if *g == 0 { 0 } else { u16::MAX / 2 }).collect();
            let meet = |deep: &mut Vec<u16>, i: usize, j: Option<usize>| match j { Some(j) if id[j] == id[i] => deep[i] = deep[i].min(deep[j] + 1), _ => deep[i] = deep[i].min(1) };
            for i in 0..N * N { if id[i] != 0 { meet(&mut deep, i, (i % N > 0).then(|| i - 1)); meet(&mut deep, i, i.checked_sub(N)) } }
            for i in (0..N * N).rev() { if id[i] != 0 { meet(&mut deep, i, (i % N < N - 1).then(|| i + 1)); meet(&mut deep, i, (i + N < N * N).then(|| i + N)) } }
            for i in 0..N * N { if deep[i] == 1 { let p = out.get_pixel_mut((i % N) as u32, (i / N) as u32); p.0 = [p.0[0] / 3, p.0[1] / 3, p.0[2] / 3, 255] } }
            let mut best: std::collections::BTreeMap<i32, (u16, usize)> = Default::default();
            for i in 0..N * N { if id[i] != 0 && deep[i] > best.get(&id[i]).map_or(0, |b| b.0) { best.insert(id[i], (deep[i], i)); } }
            let mut order: Vec<(i32, (u16, usize))> = best.into_iter().filter(|b| b.1.0 >= 4).collect();
            order.sort_by(|a, b| b.1.0.cmp(&a.1.0));
            let mut taken: Vec<[i32; 4]> = vec![];
            for (g, (_, i)) in order {
                let text = g.to_string();
                let (w, h) = (text.len() as i32 * 12 + 4, 18);
                let (x, y) = (((i % N) as i32 - w / 2).clamp(0, N as i32 - w), ((i / N) as i32 - h / 2).clamp(0, N as i32 - h));
                if taken.iter().any(|t| x < t[2] && t[0] < x + w && y < t[3] && t[1] < y + h) { continue }
                taken.push([x, y, x + w, y + h]);
                for py in y..y + h { for px in x..x + w { out.put_pixel(px as u32, py as u32, Rgba([18, 19, 22, 255])) } }
                write_text(&mut out, x as u32 + 3, y as u32 + 2, 2, &text, text.len());
            }
            (name.to_string(), out)
        })
        .collect();
    sheet(&pics, 2)
}
