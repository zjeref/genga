//! `file.web_page`: a model as one page that turns in every browser.

use crate::{pictures, *};
use base64::Engine;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::{collections::{HashMap, hash_map::Entry}, path::Path};

pub(crate) fn register(r: &mut Registry) {
    r.op("file.web_page", page).read_only();
}

const PAGE: &str = include_str!("../web/page.html");
/// Size of the picture of the surroundings.
const LIGHT: (usize, usize) = (512, 256);

/// Write a model as one web page (.html) that everybody can turn, zoom and inspect in a browser, also without internet: `{"path": "crane.html", "objects": "Crane", "title": "Our crane"}`.
///
/// The page holds everything: shapes, textures, animation, the light of the scene and buttons for clay, wires, colour, roughness, metal, normals and UV. Materials made of nodes (presets, wear, layers) are baked into textures on a copy; what moves together becomes one piece. The document stays as it is.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebPage {
    /// file to write, ending in .html
    path: String,
    /// with everything parented to them; default: everything visible
    objects: Option<Names>,
    /// shown on the page; default: the name of the file
    title: Option<String>,
    /// default: a light grey
    background: Option<Color>,
    /// seconds for one turn by itself until somebody touches it (default 24); 0: it stands still
    turn: Option<f32>,
    /// most pixels per side of a texture: 256 to 4096 (default 2048; baked pieces less when there are many). 0: do not bake, such materials get a plain colour
    texture: Option<u32>,
    /// most triangles of the baked pieces together (default 200000)
    faces: Option<usize>,
    /// default true
    animations: Option<bool>,
    /// false: no picture in the answer
    picture: Option<bool>,
}

fn page(s: &mut Session, p: WebPage) -> Result<Value> {
    if !p.path.to_lowercase().ends_with(".html") { return Err(Error::invalid(format!("\"path\" must end in .html, not \"{}\"", p.path))) }
    if p.texture.is_some_and(|t| t != 0 && !(256..=4096).contains(&t)) { return Err(Error::invalid("\"texture\" is 256 to 4096 pixels, or 0 for no baking")) }
    if p.turn.is_some_and(|t| !(t == 0.0 || (1.0..=600.0).contains(&t))) { return Err(Error::invalid("\"turn\" is 1 to 600 seconds, or 0 for a model that stands still")) }
    let before = s.doc.clone();
    let r = write(s, &p);
    s.doc = before;
    r
}

fn write(s: &mut Session, p: &WebPage) -> Result<Value> {
    let asked: Vec<String> = match &p.objects { Some(o) => s.targets(Some(o))?, None => s.doc.objects.iter().filter(|(_, o)| !o.hide_render && !o.hide_viewport).map(|(n, _)| n.clone()).collect() };
    let mut names: IndexSet<String> = asked.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    names.retain(|n| { let o = &s.doc.objects[n]; !(o.hide_viewport || o.hide_render || matches!(o.data, ObjectData::Camera(_) | ObjectData::Light(_))) });
    if names.is_empty() { return Err(Error::invalid("there is nothing to show: pass \"objects\" that can be seen")) }
    let solid: Vec<String> = names.iter().filter(|n| s.bounds(n).is_ok_and(|b| !b.is_empty())).cloned().collect();
    let mut all: Option<Aabb> = None;
    for n in &solid { let b = s.bounds(n)?; all = Some(all.map_or(b, |a| a.union(&b))) }
    let Some(all) = all else { return Err(Error::invalid("these objects have no surface")) };
    let frame = s.doc.scene.frame_current;
    let eye = s.doc.scene.camera_at(frame).map(String::from).and_then(|c| s.matrix_world(&c).ok()).map(|m| Vec3::from(m.translation) - all.center()).filter(|v| v.length() > all.size().length() * 0.3).unwrap_or(vec3(-0.6, -1.0, 0.45)).normalize();
    let sun = s.doc.objects.iter().find(|(_, o)| matches!(&o.data, ObjectData::Light(l) if s.doc.lights.get(l).is_some_and(|l| matches!(l.kind, LightKind::Sun { .. }))) && !o.hide_render).map(|(n, _)| n.clone()).and_then(|n| s.matrix_world(&n).ok()).map(|m| m.transform_vector3(Vec3::Z).normalize());
    let (light, sky_sun) = surroundings(&s.doc, frame);

    let o = genga_io::ExportOptions { objects: names.iter().cloned().collect(), apply_modifiers: true, animations: p.animations.unwrap_or(true) };
    let mut baked = 0;
    let mut show = o.objects.clone();
    if p.texture != Some(0) {
        // which materials cannot be written as they are?
        let plain = genga_io::ExportOptions { animations: false, ..o.clone() };
        let lost: IndexSet<String> = genga_io::gltf::make("page", &s.doc, &plain)?.warnings.iter().filter(|w| w.contains("cannot be written") || w.contains("cannot be mixed") || w.contains("has no counterpart")).filter_map(|w| Some(w.strip_prefix("material \"")?.split("\": ").next()?.to_string())).collect();
        let todo: Vec<String> = solid.iter().filter(|n| super::wear::on(&s.doc, n).iter().any(|m| lost.contains(m))).cloned().collect();
        if !todo.is_empty() {
            (show, baked) = bake(s, p, &solid, &todo, &names)?;
            // what asset.finish says about its pieces is about games
            for w in s.take_notes() { if w.contains("plain colours") { s.note(w) } }
        }
    }
    let mut made = genga_io::gltf::make("page", &s.doc, &genga_io::ExportOptions { objects: show.clone(), ..o })?;
    light_pictures(&mut made, p.texture.filter(|t| *t > 0).unwrap_or(2048));
    for w in made.warnings.iter().filter(|w| !w.contains("animates places")) { s.note(w.clone()) }
    let count = |k: &str| made.json[k].as_array().map_or(0, |a| a.len());
    let triangles: u64 = made.json["nodes"].as_array().into_iter().flatten().filter_map(|n| n["mesh"].as_u64()).flat_map(|m| made.json["meshes"][m as usize]["primitives"].as_array().into_iter().flatten()).filter_map(|x| made.json["accessors"][x["indices"].as_u64()? as usize]["count"].as_u64()).sum::<u64>() / 3;
    let (pictures, clips) = (count("images"), count("animations"));
    let glb = genga_io::gltf::glb(made.json, made.bin)?;

    let title = p.title.clone().unwrap_or_else(|| Path::new(&p.path).file_stem().map_or("Model".into(), |x| x.to_string_lossy().replace(['-', '_'], " ")));
    let text = title.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let back = p.background.map_or([232, 234, 237], |c| color::linear_to_srgb8([c.0[0], c.0[1], c.0[2]]));
    let key = sun.or(sky_sun.map(|x| x.0)).unwrap_or(vec3(-0.55, -0.6, 0.9)).normalize();
    // somebody under the ground would see nothing lit
    let key = if key.z < 0.15 { vec3(key.x, key.y, 0.15).normalize() } else { key };
    let tint = sky_sun.filter(|_| sun.is_none()).map_or(Vec3::ONE, |x| x.1);
    let turned = |v: Vec3| [v.x, v.z, -v.y];
    let set = json!({ "light": [LIGHT.0, LIGHT.1], "from": turned(eye), "key": turned(key), "keyColor": (tint * 2.0).to_array(), "turn": p.turn.unwrap_or(24.0), "back": back.map(|v| v as f32 / 255.0) });
    let b64 = base64::engine::general_purpose::STANDARD;
    // the big parts last, so that no marker inside them is taken for one of ours
    let (head, rest) = PAGE.split_once("{{SETTINGS}}").expect("in the page");
    let head = head.replace("{{TITLE}}", &text).replace("{{BACK}}", &format!("#{:02x}{:02x}{:02x}", back[0], back[1], back[2]));
    let (a, rest) = rest.split_once("{{LIGHT}}").expect("in the page");
    let (b, c) = rest.split_once("{{MODEL}}").expect("in the page");
    let c = c.replace("{{BACK}}", "");
    let out = [&head, &*set.to_string().replace('<', "\\u003c"), a, &b64.encode(&light), b, &b64.encode(&glb), &c].concat();
    if let Some(d) = Path::new(&p.path).parent().filter(|d| !d.as_os_str().is_empty()) { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))? }
    std::fs::write(&p.path, &out).map_err(|e| Error::io(Path::new(&p.path), e))?;
    if out.len() > 40 << 20 { s.note(format!("the page is {} MB, slow to send over the internet; smaller \"texture\" or \"faces\" make it lighter", out.len() >> 20)) }
    let mut r = json!({ "path": p.path, "bytes": out.len(), "triangles": triangles, "textures": pictures, "animations": clips, "baked_pieces": baked, "says": "open it in a browser, send it, or put it on a website; it needs no other file" });
    if p.picture.unwrap_or(true) {
        let doc = s.doc.clone();
        let img = pictures::shot(s, &doc, &pictures::Shot { width: 720, height: 540, samples: 32, focus: show.into_iter().filter(|n| doc.objects.contains_key(n)).collect(), from: eye });
        r["picture"] = json!(pictures::store(&img, None, "web_page")?);
    }
    Ok(r)
}

/// A new object in the collections of another one.
fn put(s: &mut Session, name: &str, o: Object, like: &str) -> Result<String> {
    let home: Vec<String> = s.doc.collections_of(like).map(String::from).collect();
    let n = s.doc.add_object(name, o);
    for c in home { s.doc.collection_mut(&c)?.objects.push(n.clone()) }
    Ok(n)
}
/// Does the shape itself change while it plays?
fn bends(o: &Object) -> bool {
    o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Armature { .. })) || !o.shape_keys.is_empty() && !o.animation.is_empty()
}
/// Objects that move together become one piece with one set of textures. Gives the objects to show and how many pieces were made.
fn bake(s: &mut Session, p: &WebPage, solid: &[String], todo: &[String], names: &IndexSet<String>) -> Result<(Vec<String>, usize)> {
    let moves = |d: &Doc, n: &str| { let o = &d.objects[n]; !o.animation.is_empty() || !o.constraints.is_empty() || o.rigid_body.is_some() };
    let mover = |d: &Doc, n: &str| { let mut at = Some(n.to_string()); while let Some(x) = at { if moves(d, &x) { return Some(x) } at = d.objects[&x].parent.clone() } None };
    let mut groups: IndexMap<Option<String>, Vec<String>> = IndexMap::new();
    for n in solid.iter().filter(|n| !bends(&s.doc.objects[*n])) { groups.entry(mover(&s.doc, n)).or_default().push(n.clone()) }
    groups.retain(|_, l| l.iter().any(|n| todo.contains(n)));
    let bent = todo.iter().filter(|n| bends(&s.doc.objects[*n])).count();
    if bent > 0 { s.note(format!("{bent} part{} with a skeleton kept plain colours; asset.finish or mesh.bake gives them textures first", if bent == 1 { "" } else { "s" })) }
    // links of a track, wheels: one of them is baked, the others show the same
    type Same = (String, String);
    let same = |d: &Doc, l: &[String]| -> Option<Same> { let [n] = l else { return None }; let o = &d.objects[n]; let ObjectData::Mesh(m) = &o.data else { return None }; Some((m.clone(), serde_json::to_string(&(&o.materials, &o.modifiers)).ok()?)) };
    let mut first: HashMap<Same, usize> = HashMap::new();
    let mut alike: Vec<Option<usize>> = vec![];
    for (i, l) in groups.values().enumerate() { alike.push(same(&s.doc, l).and_then(|k| match first.entry(k) { Entry::Occupied(e) => Some(*e.get()), Entry::Vacant(e) => { e.insert(i); None } })) }
    let own = alike.iter().filter(|a| a.is_none()).count();
    if own > 48 { return Err(Error::invalid(format!("{own} parts that move on their own need textures; join some, pass fewer \"objects\", or \"texture\": 0 for plain colours"))) }
    let size = p.texture.unwrap_or(match own { 1 => 2048, 2..=6 => 1024, _ => 512 });
    let mut triangles = vec![];
    for l in groups.values() { let mut t = 0; for n in l { t += s.eval().instances.iter().filter(|i| &*i.object == n).map(|i| i.mesh.indices.len()).sum::<usize>() } triangles.push(t.max(12)) }
    let most = p.faces.unwrap_or(200_000) as f32 / triangles.iter().zip(&alike).map(|(t, a)| if a.is_none() { *t } else { 0 }).sum::<usize>().max(1) as f32;

    let mut out: Vec<String> = names.iter().filter(|n| !groups.values().flatten().any(|x| x == *n)).cloned().collect();
    let mut made: Vec<(String, Mat4)> = vec![];
    for (i, (by, list)) in groups.iter().enumerate() {
        let place = s.matrix_world(&list[0])?;
        let name = unique_name(&by.clone().unwrap_or_else(|| "Model".into()).to_lowercase(), |n| s.doc.objects.contains_key(n));
        let name = match alike[i] {
            Some(k) => {
                let (of, back) = made[k].clone();
                let mut o = (**s.doc.object(&of)?).clone();
                (o.parent, o.matrix_parent_inverse) = (None, Mat4::IDENTITY);
                o.set_matrix_basis(&(Mat4::from(place) * back));
                put(s, &name, o, &list[0])?
            }
            None => {
                let mut pieces = vec![];
                for n in list {
                    let at = s.matrix_world(n)?;
                    let mut o = (**s.doc.object(n)?).clone();
                    (o.parent, o.parent_bone, o.matrix_parent_inverse) = (None, None, Mat4::IDENTITY);
                    o.constraints.clear();
                    o.animation = Default::default();
                    o.rigid_body = None;
                    o.set_matrix_basis(&Mat4::from(at));
                    pieces.push(put(s, &format!("{n} piece"), o, n)?);
                }
                let r = s.sub("asset.finish", json!({ "objects": pieces, "name": name, "pivot": "origin", "texture": size, "faces": ((triangles[i] as f32 * most.min(1.0)) as usize).max(12), "round": 0.0 }))?;
                // the shapes to bump into are for games
                let unseen: Vec<String> = s.doc.with_descendants(r["object"].as_str().unwrap_or(&name)).into_iter().filter(|n| s.doc.objects[n].hide_viewport).chain(pieces).collect();
                s.sub("object.delete", json!({ "objects": unseen }))?;
                r["object"].as_str().unwrap_or(&name).to_string()
            }
        };
        let of = s.matrix_world(&name)?;
        made.push((name.clone(), if alike[i].is_none() { Mat4::from(place).inverse() * Mat4::from(of) } else { Mat4::IDENTITY }));
        out.extend(s.doc.with_descendants(&name).into_iter().filter(|n| !s.doc.objects[n].hide_viewport));
        if let Some(by) = by { s.sub("object.parent", json!({ "objects": [name], "parent": by, "keep": true }))?; }
    }
    // what was baked stays only as the thing that moves
    for n in groups.values().flatten() {
        let o = s.doc.object_mut(n)?;
        (o.data, o.modifiers, o.particle_systems) = (ObjectData::Empty, vec![], vec![]);
        o.materials.clear();
        o.shape_keys.clear();
        out.push(n.clone());
    }
    Ok((out, made.len()))
}
/// Pictures no larger than `most` pixels, and as JPEG where nothing is see-through: a tenth of the size.
fn light_pictures(m: &mut genga_io::gltf::Made, most: u32) {
    use rayon::prelude::*;
    let whole = |v: &Value| v.as_u64().unwrap_or(0) as usize;
    let views: Vec<(usize, usize)> = m.json["bufferViews"].as_array().into_iter().flatten().map(|v| (whole(&v["byteOffset"]), whole(&v["byteLength"]))).collect();
    let pictures: Vec<(usize, usize)> = m.json["images"].as_array().into_iter().flatten().enumerate().map(|(i, v)| (i, whole(&v["bufferView"]))).collect();
    let bin = &m.bin;
    let new: HashMap<usize, (usize, Vec<u8>, &str)> = pictures.into_par_iter().filter_map(|(i, v)| {
        let old = &bin[views[v].0..views[v].0 + views[v].1];
        let mut d = image::load_from_memory(old).ok()?;
        let large = d.width().max(d.height()) > most;
        if large { d = d.resize(most, most, image::imageops::FilterType::Triangle) }
        let clear = d.color().has_alpha() && d.to_rgba8().pixels().any(|p| p[3] < 255);
        let mut b = vec![];
        if clear { d.write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).ok()? } else { image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 90).encode_image(&d.to_rgb8()).ok()? }
        (large || b.len() < old.len()).then_some((v, (i, b, if clear { "image/png" } else { "image/jpeg" })))
    }).collect();
    let mut out = Vec::with_capacity(bin.len());
    for (v, (at, long)) in views.iter().enumerate() {
        out.resize(out.len().next_multiple_of(4), 0);
        let from = out.len();
        match new.get(&v) { Some(n) => { out.extend_from_slice(&n.1); m.json["images"][n.0]["mimeType"] = json!(n.2) } None => out.extend_from_slice(&bin[*at..at + long]) }
        let long = out.len() - from;
        m.json["bufferViews"][v]["byteOffset"] = json!(from);
        m.json["bufferViews"][v]["byteLength"] = json!(long);
    }
    m.bin = out;
}

/// What is around the model as RGBE, with its mean brightness at 0.78, and where a sun stands in it and its colour.
fn surroundings(d: &Doc, frame: f32) -> (Vec<u8>, Option<(Vec3, Vec3)>) {
    let (w, h) = LIGHT;
    let world = d.scene.world_at(frame).and_then(|w| d.worlds.get(w));
    let picture = world.and_then(|w| {
        let t = &w.node_tree;
        let n = t.find("ShaderNodeTexEnvironment")?;
        let p = genga_io::bake::Pixels::load(d, d.images.get(n.1.prop_str("image"))?)?;
        let turn = t.find("ShaderNodeMapping").and_then(|m| m.1.inputs.get("Rotation")).map_or(Vec3::ZERO, |v| v.as_vec3());
        Some((p, euler_to_quat(turn, RotationMode::Xyz)))
    });
    let box_light = |v: Vec3, at: Vec3, wide: f32, high: f32| { let z = at.normalize(); let x = Vec3::Z.cross(z).normalize(); let y = z.cross(x); let k = v.dot(z); if k <= 0.0 { return 0.0 } let soft = |a: f32, l: f32| 1.0 - ((a.abs() - l) / 0.06).clamp(0.0, 1.0); soft(v.dot(x) / k, wide) * soft(v.dot(y) / k, high) };
    let at = |v: Vec3| -> Vec3 {
        match &picture {
            Some((p, q)) => {
                let v = *q * v;
                let uv = vec2(0.5 - v.y.atan2(v.x) / std::f32::consts::TAU, v.z.clamp(-1.0, 1.0).asin() / std::f32::consts::PI + 0.5);
                // as many looks as the picture has pixels for
                let n = (p.width as usize / w).clamp(1, 6);
                let mut c = Vec3::ZERO;
                for i in 0..n * n { let o = vec2(((i % n) as f32 + 0.5) / n as f32 - 0.5, ((i / n) as f32 + 0.5) / n as f32 - 0.5) / vec2(w as f32, h as f32); c += p.sample(uv + o, "REPEAT", false).truncate() }
                c / (n * n) as f32
            }
            // a room with soft lamps, as for product photos
            None => Vec3::splat(if v.z > 0.0 { 0.55 + 0.35 * v.z } else { 0.42 + 0.13 * (1.0 + v.z) }) + Vec3::splat(7.0) * box_light(v, vec3(-1.0, -0.9, 1.1), 0.55, 0.4) + Vec3::splat(3.0) * box_light(v, vec3(1.3, -0.5, 0.5), 0.3, 0.8) + Vec3::splat(5.0) * box_light(v, vec3(0.4, 1.2, 0.9), 0.9, 0.16),
        }
    };
    use rayon::prelude::*;
    let dir = |x: usize, y: usize| { let (u, v) = (((x as f32 + 0.5) / w as f32 - 0.5) * std::f32::consts::TAU, (y as f32 + 0.5) / h as f32 * std::f32::consts::PI); let g = vec3(v.sin() * u.cos(), v.cos(), v.sin() * u.sin()); vec3(g.x, -g.z, g.y) };
    let colors: Vec<Vec3> = (0..w * h).into_par_iter().map(|i| { let c = at(dir(i % w, i / w)); if c.is_finite() { c.max(Vec3::ZERO) } else { Vec3::ZERO } }).collect();
    let weight = |i: usize| ((i / w) as f32 + 0.5).mul_add(std::f32::consts::PI / h as f32, 0.0).sin();
    let bright = |c: Vec3| c.dot(vec3(0.2126, 0.7152, 0.0722));
    let total: f32 = (0..w * h).map(weight).sum();
    let mean = ((0..w * h).map(|i| bright(colors[i]) * weight(i)).sum::<f32>() / total).max(1e-5);
    let sun = picture.as_ref().and_then(|_| { let i = (0..w * h).max_by(|a, b| bright(colors[*a]).total_cmp(&bright(colors[*b])))?; let c = colors[i]; (bright(c) > mean * 15.0 && dir(i % w, i / w).z > 0.05).then(|| (dir(i % w, i / w), (c / bright(c)).lerp(Vec3::ONE, 0.5))) });
    let k = 0.78 / mean;
    let out = colors.iter().flat_map(|c| { let c = *c * k; let m = c.max_element(); if m < 1e-9 { return [0; 4] } let e = m.log2().floor() as i32 + 1; let f = 256.0 / (e as f32).exp2(); [(c.x * f) as u8, (c.y * f) as u8, (c.z * f) as u8, (e + 128).clamp(1, 255) as u8] }).collect();
    (out, sun)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_page_holds_everything_and_changes_nothing() {
        let mut s = Session::with(Doc::empty());
        for (n, x) in [("Base", 0.0), ("Lamp", 0.9), ("Arm", 2.0)] { s.call("object.add", json!({"type": "cube", "name": n, "size": 1, "location": [x, 0, 0.5]})).unwrap(); }
        s.call("material.add", json!({"name": "Old", "preset": "rust", "objects": ["Base", "Arm", "Lamp"]})).unwrap();
        s.call("anim.keys", json!({"object": "Arm", "path": "location.z", "keys": [[1, 0.5], [20, 2]]})).unwrap();
        let before = s.doc.clone();
        let f = std::env::temp_dir().join(format!("genga-page-{}.html", std::process::id()));
        let r = s.call("file.web_page", json!({"path": f, "title": "A <b> & c", "texture": 256, "picture": false})).unwrap().result;
        let t = std::fs::read_to_string(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
        assert!(before.objects.iter().zip(&s.doc.objects).all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(a.1, b.1)) && before.materials.len() == s.doc.materials.len());
        assert_eq!((&r["baked_pieces"], &r["animations"]), (&json!(2), &json!(1)), "{r}");
        assert!(t.contains("<title>A &lt;b&gt; &amp; c</title>") && !t.contains("{{"));
        let glb = base64::engine::general_purpose::STANDARD.decode(t.split("id=\"model\">").nth(1).unwrap().split('<').next().unwrap()).unwrap();
        let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let j: Value = serde_json::from_slice(&glb[20..20 + n]).unwrap();
        assert!(j["materials"].as_array().unwrap().iter().all(|m| m["pbrMetallicRoughness"]["baseColorTexture"].is_object()), "{}", j["materials"]);
        // plain materials need no baking
        s.call("material.add", json!({"name": "Red", "color": "#c01010", "objects": ["Base", "Arm", "Lamp"]})).unwrap();
        let r = s.call("file.web_page", json!({"path": f, "picture": false})).unwrap().result;
        assert_eq!((&r["baked_pieces"], &r["triangles"]), (&json!(0), &json!(36)), "{r}");
        std::fs::remove_file(&f).unwrap();
        assert!(s.call("file.web_page", json!({"path": "a.glb"})).is_err());
    }
}
