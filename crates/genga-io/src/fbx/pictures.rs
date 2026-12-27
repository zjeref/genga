//! Pictures the way each program wants them next to an FBX, which has no word for most of what a glTF material says.

use crate::{gltf::{Made, index, list, num, nums, str_of}, *};
use image::{DynamicImage, RgbImage, RgbaImage, imageops::FilterType};
use std::collections::HashMap;

/// Who reads the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum For {
    /// Blender, Godot, Maya ...: roughness and metal as two grey pictures
    #[default]
    Plain,
    /// metal in the colours, smoothness in alpha
    Unity,
    /// occlusion, roughness and metal in one picture, normals with the green side down
    Unreal,
}
/// A picture for the folder.
pub struct Picture {
    pub file: String,
    pub bytes: Vec<u8>,
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn shown(v: f32) -> f32 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}
fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}
fn png(i: impl Into<DynamicImage>) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(vec![]);
    i.into().write_to(&mut out, image::ImageFormat::Png).map_err(|e| Error::invalid(format!("cannot write a picture: {e}")))?;
    Ok(out.into_inner())
}
/// The channels multiplied by what the material says; colours as light, alpha as it is.
fn tint(i: &DynamicImage, by: [f32; 4]) -> RgbaImage {
    let row: [[u8; 256]; 4] = std::array::from_fn(|k| std::array::from_fn(|v| { let v = v as f32 / 255.0; if k == 3 { byte(v * by[3]) } else { byte(shown(linear(v) * by[k])) } }));
    let mut i = i.to_rgba8();
    i.pixels_mut().for_each(|p| for k in 0..4 { p.0[k] = row[k][p.0[k] as usize] });
    i
}

/// Turns the pictures of a finished glTF into those for an FBX: numbers that go with a picture are put into it, because
/// programs take the one or the other. The pictures that the FBX names come first, in the order of the glTF's list,
/// then those that have to be put into the material by hand.
pub fn pictures(m: &mut Made, asset: &str, who: For) -> Result<Vec<Picture>> {
    let old = m.json.clone();
    let source = |t: &Value| index(&t["index"]).and_then(|t| index(&old["textures"][t]["source"]));
    let raw = |i: usize| -> Result<(&[u8], &str)> {
        let v = &old["bufferViews"][index(&old["images"][i]["bufferView"]).unwrap_or(usize::MAX)];
        let (at, n) = (index(&v["byteOffset"]).unwrap_or(0), index(&v["byteLength"]).unwrap_or(0));
        let b = m.bin.get(at..at + n).filter(|b| !b.is_empty()).ok_or_else(|| Error::invalid("a picture of the material is missing"))?;
        Ok((b, if str_of(&old["images"][i]["mimeType"]) == "image/jpeg" { "jpg" } else { "png" }))
    };
    let open = |i: usize| -> Result<DynamicImage> { raw(i).and_then(|b| image::load_from_memory(b.0).map_err(|e| Error::invalid(format!("cannot read the picture \"{}\": {e}", str_of(&old["images"][i]["name"]))))) };
    let (mut named, mut loose): (Vec<Picture>, Vec<Picture>) = Default::default();
    let mut textures: Vec<Value> = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let count = list(&old["materials"]).len();
    let mut materials = old["materials"].clone();
    for x in materials.as_array_mut().into_iter().flatten() {
        let mut stem = asset.to_string();
        if count > 1 {
            let own = str_of(&x["name"]);
            if own.to_lowercase().starts_with(&stem.to_lowercase()) { stem.clear() } else { stem += "_" }
            stem.extend(own.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }));
        }
        // the same picture with the same numbers once
        let mut give = |x: &mut Value, key: String, what: &str, sampler: &Value, bytes: &mut dyn FnMut() -> Result<(Vec<u8>, String)>| -> Result<()> {
            let at = match seen.get(&key) {
                Some(i) => *i,
                None => {
                    let (bytes, ext) = bytes()?;
                    named.push(Picture { file: format!("{stem}_{what}.{ext}"), bytes });
                    let mut t = json!({ "source": named.len() - 1 });
                    if !sampler.is_null() { t["sampler"] = sampler.clone() }
                    textures.push(t);
                    seen.insert(key, textures.len() - 1);
                    textures.len() - 1
                }
            };
            *x = json!({ "index": at });
            Ok(())
        };
        let sampler = |t: &Value| index(&t["index"]).map_or(Value::Null, |t| old["textures"][t]["sampler"].clone());
        // colour
        let pbr = x["pbrMetallicRoughness"].clone();
        if let Some(i) = source(&pbr["baseColorTexture"]) {
            let by = nums::<4>(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]);
            let mut t = Value::Null;
            give(&mut t, format!("base {i} {by:?}"), "BaseColor", &sampler(&pbr["baseColorTexture"]), &mut || {
                if by == [1.0; 4] { return raw(i).map(|(b, e)| (b.to_vec(), e.to_string())) }
                let p = tint(&open(i)?, by);
                let clear = p.pixels().any(|p| p.0[3] < 255);
                Ok((if clear { png(p)? } else { png(DynamicImage::from(p).to_rgb8())? }, "png".into()))
            })?;
            x["pbrMetallicRoughness"]["baseColorTexture"] = t;
            x["pbrMetallicRoughness"]["baseColorFactor"] = json!([1, 1, 1, 1]);
        }
        if let Some(i) = source(&x["emissiveTexture"]) {
            let by = nums::<3>(&x["emissiveFactor"]).unwrap_or([0.0; 3]);
            let s = sampler(&x["emissiveTexture"]);
            let mut t = Value::Null;
            give(&mut t, format!("glow {i} {by:?}"), "Emissive", &s, &mut || {
                if by == [1.0; 3] { return raw(i).map(|(b, e)| (b.to_vec(), e.to_string())) }
                Ok((png(DynamicImage::from(tint(&open(i)?, [by[0], by[1], by[2], 1.0])).to_rgb8())?, "png".into()))
            })?;
            x["emissiveTexture"] = t;
            x["emissiveFactor"] = json!([1, 1, 1]);
        }
        if let Some(i) = source(&x["normalTexture"]) {
            let scale = num(&x["normalTexture"]["scale"], 1.0);
            let s = sampler(&x["normalTexture"]);
            let mut t = Value::Null;
            give(&mut t, format!("normal {i} {scale}"), "Normal", &s, &mut || {
                if scale == 1.0 && who != For::Unreal { return raw(i).map(|(b, e)| (b.to_vec(), e.to_string())) }
                let mut p = open(i)?.to_rgb8();
                p.pixels_mut().for_each(|p| {
                    let v = Vec3::from_array(p.0.map(|v| v as f32 / 127.5 - 1.0)) * vec3(scale, if who == For::Unreal { -scale } else { scale }, 1.0);
                    p.0 = v.normalize_or(Vec3::Z).to_array().map(|v| byte(v * 0.5 + 0.5));
                });
                Ok((png(p)?, "png".into()))
            })?;
            x["normalTexture"] = t;
        }
        // roughness, metal, occlusion
        let (mr, ao) = (source(&pbr["metallicRoughnessTexture"]), source(&x["occlusionTexture"]));
        if mr.is_none() && ao.is_none() { continue }
        let (rough, metal, dark) = (num(&pbr["roughnessFactor"], 1.0), num(&pbr["metallicFactor"], 1.0), num(&x["occlusionTexture"]["strength"], 1.0));
        let a = mr.map(open).transpose()?.map(|i| i.to_rgb8());
        let b = match ao { Some(i) if Some(i) == mr => a.clone(), Some(i) => Some(open(i)?.to_rgb8()), None => None };
        let (w, h) = [&a, &b].into_iter().flatten().map(|i| i.dimensions()).max().unwrap();
        let fit = |i: Option<RgbImage>| i.map(|i| if i.dimensions() == (w, h) { i } else { image::imageops::resize(&i, w, h, FilterType::Triangle) });
        let (a, b) = (fit(a), fit(b));
        let at = |u: u32, v: u32| {
            let p = a.as_ref().map_or([255; 3], |i| i.get_pixel(u, v).0).map(|v| v as f32 / 255.0);
            let o = b.as_ref().map_or(1.0, |i| i.get_pixel(u, v).0[0] as f32 / 255.0);
            [1.0 + dark * (o - 1.0), p[1] * rough, p[2] * metal]
        };
        let grey = |k: usize| image::GrayImage::from_fn(w, h, |u, v| image::Luma([byte(at(u, v)[k])]));
        let s = if mr.is_some() { sampler(&pbr["metallicRoughnessTexture"]) } else { Value::Null };
        let key = |k: usize| format!("{k} {mr:?} {ao:?} {rough} {metal} {dark}");
        let mut aside = |what: &str, bytes: Vec<u8>| loose.push(Picture { file: format!("{stem}_{what}.png"), bytes });
        match who {
            For::Unreal => aside("ORM", png(RgbImage::from_fn(w, h, |u, v| image::Rgb(at(u, v).map(byte))))?),
            For::Unity => {
                if mr.is_some() { aside("MetallicSmoothness", png(RgbaImage::from_fn(w, h, |u, v| { let [_, r, m] = at(u, v); image::Rgba([byte(m), byte(m), byte(m), byte(1.0 - r)]) }))?) }
                if ao.is_some() { aside("Occlusion", png(grey(0))?) }
            }
            For::Plain => {
                if ao.is_some() { aside("Occlusion", png(grey(0))?) }
                if mr.is_some() {
                    let mut t = json!({});
                    give(&mut t["roughness"], key(1), "Roughness", &s, &mut || Ok((png(grey(1))?, "png".into())))?;
                    // without metal anywhere a number says the same
                    if metal > 0.0 && a.as_ref().unwrap().pixels().any(|p| p.0[2] > 2) {
                        give(&mut t["metal"], key(2), "Metallic", &s, &mut || Ok((png(grey(2))?, "png".into())))?;
                    } else {
                        x["pbrMetallicRoughness"]["metallicFactor"] = json!(0);
                    }
                    x["fbx"] = t;
                }
            }
        }
    }
    let j = &mut m.json;
    j["materials"] = materials;
    j["textures"] = textures.into();
    let mut images = vec![];
    for p in &named {
        m.bin.resize(m.bin.len().next_multiple_of(4), 0);
        let views = j["bufferViews"].as_array_mut().unwrap();
        views.push(json!({ "buffer": 0, "byteOffset": m.bin.len(), "byteLength": p.bytes.len() }));
        images.push(json!({ "name": p.file.rsplit_once('.').unwrap().0, "mimeType": if p.file.ends_with("jpg") { "image/jpeg" } else { "image/png" }, "bufferView": views.len() - 1 }));
        m.bin.extend_from_slice(&p.bytes);
    }
    j["images"] = images.into();
    j.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    named.append(&mut loose);
    Ok(named)
}
