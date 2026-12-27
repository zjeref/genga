//! Materials: the classic Phong ones, and those of 3ds Max, Maya and Arnold that are close to
//! Principled BSDF.

use super::*;
use crate::nodes::{Graph, Tex, add_image};

/// Names of one property in different programs, without what stands before the last "|".
const BASE: &[&str] = &["basecolor", "base_color", "basecolor_map", "base_color_map", "tex_color_map", "diffusecolor", "diffuse"];
const METAL: &[&str] = &["metalness", "metallic", "metalness_map", "metallic_map", "tex_metallic_map", "reflectionfactor"];
const ROUGH: &[&str] = &["roughness", "specularroughness", "specular_roughness", "roughness_map", "tex_roughness_map", "diffuseroughness", "shininessexponent", "shininess"];
const NORMAL: &[&str] = &["normalmap", "normalcamera", "norm_map", "normal_map", "tex_normal_map", "bump_map", "bump"];
const GLOW: &[&str] = &["emissivecolor", "emissioncolor", "emission_color", "emit_color", "emission_map", "emit_color_map", "tex_emissive_map"];
const SOLID: &[&str] = &["opacity", "cutout_map", "alpha", "opacity_map", "transparencyfactor", "transparentcolor"];

impl Import<'_, '_> {
    pub fn material(&mut self, id: i64) -> String {
        if let Some(n) = self.materials.get(&id) {
            return n.clone();
        }
        let s = self.s;
        let item = &s.items[&id];
        let r = item.rec;
        let short = |n: &str| n.rsplit('|').next().unwrap_or(n).to_ascii_lowercase();
        // values of the material itself, by short name
        let mut own: HashMap<String, Vec<f64>> = HashMap::new();
        let mut modern = false;
        for p in r.child("Properties70").into_iter().flat_map(|p| &p.children) {
            let name = p.text(0);
            modern |= name.contains('|') && METAL.contains(&&*short(&name));
            let v: Vec<f64> = (4..p.props.len().min(8)).map_while(|i| p.float(i)).filter(|v| v.is_finite()).collect();
            own.insert(short(&name), v);
        }
        let one = |names: &[&str]| names.iter().find_map(|n| own.get(*n)).and_then(|v| v.first().copied()).map(|v| v as f32);
        let rgb = |names: &[&str]| names.iter().find_map(|n| own.get(*n)).filter(|v| v.len() >= 3).map(|v| [v[0] as f32, v[1] as f32, v[2] as f32].map(|v| v.max(0.0)));
        let classic = |n: &str| s.number(r, n).map(|v| v as f32);
        let mut g = Graph::principled();
        let scaled = |c: [f32; 3], f: f32| c.map(|v| v * f);
        let base = if modern { rgb(&BASE[..5]) } else { None };
        let diffuse = s.vector(r, "DiffuseColor").map_or([0.8; 3], |v| v.as_vec3().max(Vec3::ZERO).to_array());
        g.color("Base Color", base.unwrap_or_else(|| scaled(diffuse, classic("DiffuseFactor").unwrap_or(1.0))));
        if modern {
            g.value("Metallic", one(&METAL[..5]).unwrap_or(0.0).clamp(0.0, 1.0));
            g.value("Roughness", one(&ROUGH[..6]).unwrap_or(0.5).clamp(0.0, 1.0));
        } else {
            g.value("Metallic", if &*r.child_text("ShadingModel").to_lowercase() == "lambert" { 0.0 } else { own.get("reflectionfactor").and_then(|v| v.first()).map_or(0.0, |v| *v as f32).clamp(0.0, 1.0) });
            // an exponent of 100 is a mirror, 0 is chalk
            let shine = classic("ShininessExponent").or(classic("Shininess")).unwrap_or(20.0).clamp(0.0, 100.0);
            g.value("Roughness", (1.0 - (shine / 100.0).sqrt()).clamp(0.0, 1.0));
            if own.contains_key("specularfactor") {
                // Phong's full highlight is Principled's usual one
                g.value("Specular IOR Level", (classic("SpecularFactor").unwrap_or(0.5) * 2.0).clamp(0.0, 1.0));
            }
        }
        let glow = rgb(GLOW).unwrap_or([0.0; 3]);
        let strength = one(&["emissivefactor", "emission", "emission_strength", "emissive_intensity"]).unwrap_or(1.0).max(0.0);
        if glow != [0.0; 3] {
            g.color("Emission Color", glow);
            g.value("Emission Strength", strength);
        }
        let alpha = match (own.get("opacity").and_then(|v| v.first()), own.get("transparencyfactor").and_then(|v| v.first())) {
            (Some(o), _) => *o as f32,
            (_, Some(t)) => 1.0 - (*t * own.get("transparentcolor").filter(|c| c.len() >= 3).map_or(1.0, |c| (c[0] + c[1] + c[2]) / 3.0)) as f32,
            _ => 1.0,
        };
        g.value("Alpha", alpha.clamp(0.0, 1.0));

        let textures: Vec<(i64, String)> = s.below.get(&id).into_iter().flatten().filter(|(t, _)| s.items.get(t).is_some_and(|i| i.rec.name == "Texture" || i.rec.name == "LayeredTexture")).map(|(t, p)| (*t, short(p))).collect();
        let find = |names: &[&str]| names.iter().find_map(|n| textures.iter().find(|t| t.1 == *n)).map(|t| (t.0, t.1.clone()));
        if let Some((t, _)) = find(BASE) {
            if let Some(i) = self.picture(&mut g, t, "Base Color", true, &item.name) {
                g.feed(&(i.clone(), "Color"), "Base Color");
                // one picture for colour and cut-out
                if find(SOLID).is_some_and(|x| self.file_of(x.0) == self.file_of(t)) {
                    g.feed(&(i, "Alpha"), "Alpha");
                }
            }
        }
        if let Some((t, _)) = find(SOLID).filter(|x| find(BASE).is_none_or(|b| self.file_of(x.0) != self.file_of(b.0))) {
            if let Some(i) = self.picture(&mut g, t, "Alpha", false, &item.name) {
                g.feed(&(i, "Color"), "Alpha");
            }
        }
        for (names, input) in [(METAL, "Metallic"), (ROUGH, "Roughness")] {
            if let Some((t, name)) = find(names) {
                if let Some(i) = self.picture(&mut g, t, input, false, &item.name) {
                    let out: nodes::Out = (i, "Color");
                    // shininess is the opposite of roughness
                    let out = if name.starts_with("shininess") { let n = g.math("SUBTRACT", &out, 0.0, "Roughness"); swap_inputs(&mut g, &n.0); n } else { out };
                    g.feed(&out, input);
                }
            }
        }
        if let Some((t, _)) = find(GLOW) {
            if let Some(i) = self.picture(&mut g, t, "Emission", true, &item.name) {
                g.feed(&(i, "Color"), "Emission Color");
                g.value("Emission Strength", if strength > 0.0 { strength } else { 1.0 });
            }
        }
        if let Some((t, name)) = find(NORMAL) {
            if let Some(i) = self.picture(&mut g, t, "Normal", false, &item.name) {
                let image = g.tree.nodes[&i].prop_str("image").to_string();
                if name == "bump" && !looks_like_normals(&self.out.doc, &image) {
                    let b = g.add("ShaderNodeBump", "", -300.0);
                    let f = classic("BumpFactor").unwrap_or(1.0).clamp(0.0, 1.0);
                    g.set(&b, "Strength", SocketValue::Float(f));
                    g.set(&b, "Distance", SocketValue::Float(0.02));
                    g.link(&(i, "Color"), &b, "Height");
                    g.feed(&(b, "Normal"), "Normal");
                } else {
                    let n = g.normal_map(&i, 1.0, "");
                    g.feed(&n, "Normal");
                }
            }
        }
        let name = if item.name.is_empty() { "Material" } else { &item.name };
        let name = self.out.doc.add_material(name, Material { node_tree: g.tree, ..Default::default() });
        self.materials.insert(id, name.clone());
        name
    }

    fn file_of(&self, texture: i64) -> String {
        let r = self.s.items[&texture].rec;
        let a = r.child_text("RelativeFilename");
        if a.is_empty() { r.child_text("FileName").into_owned() } else { a.into_owned() }
    }
    /// Image Texture node for a texture of the file.
    fn picture(&mut self, g: &mut Graph, texture: i64, label: &str, colour: bool, material: &str) -> Option<String> {
        let s = self.s;
        // of pictures in layers the lowest one
        let texture = if s.items[&texture].rec.name == "LayeredTexture" {
            self.warn(format!("material \"{material}\": of the layered pictures for {label} only the first is used"));
            s.under(texture, "Texture").next()?.0
        } else {
            texture
        };
        let key = (texture, colour);
        if !self.pictures.contains_key(&key) {
            let found = self.load(texture, colour);
            let found = found.map_err(|e| self.warn(format!("material \"{material}\": {e}"))).ok();
            self.pictures.insert(key, found);
        }
        let image = self.pictures[&key].clone()?;
        let r = s.items[&texture].rec;
        let two = |a: &str, d: f64| s.vector(r, a).unwrap_or(DVec3::splat(d));
        let (offset, turn, scale) = (two("Translation", 0.0), two("Rotation", 0.0), two("Scaling", 1.0));
        let moved = offset != DVec3::ZERO || turn != DVec3::ZERO || scale != DVec3::ONE;
        let clamp = s.number(r, "WrapModeU") == Some(1.0);
        let uv = s.property(r, "UVSet").map(|p| p.text(4).into_owned()).filter(|u| !u.is_empty() && u != "default").unwrap_or_default();
        g.next_row();
        // the picture is moved, the coordinates go the other way
        let transform = moved.then(|| {
            let sc = [1.0 / nonzero(scale.x), 1.0 / nonzero(scale.y)];
            ([(-offset.x * sc[0]) as f32, (-offset.y * sc[1]) as f32], -(turn.z.to_radians()) as f32, sc.map(|v| v as f32))
        });
        // names of UV maps in textures are often wrong
        let known = self.shapes.iter().any(|s| s.mesh.uv_maps.iter().any(|m| m.name == uv)) || s.items.values().any(|i| i.rec.name == "Geometry" && i.rec.all("LayerElementUV").nth(1).is_some_and(|_| i.rec.all("LayerElementUV").any(|l| l.child_text("Name") == uv)));
        Some(g.image(&Tex { image, uv: if known { uv } else { String::new() }, transform, extension: if clamp { "EXTEND" } else { "REPEAT" }, ..Default::default() }, label))
    }
    fn load(&mut self, texture: i64, colour: bool) -> Result<String> {
        let s = self.s;
        let r = s.items[&texture].rec;
        let video = s.under(texture, "Video").next().map(|v| v.1.rec);
        let mut names: Vec<String> = [Some(r), video].into_iter().flatten().flat_map(|r| ["RelativeFilename", "FileName", "Filename"].map(|k| r.child_text(k).into_owned())).filter(|n| !n.is_empty()).collect();
        names.dedup();
        let inside = video.and_then(|v| v.child("Content")).and_then(|c| {
            let mut all: Vec<u8> = vec![];
            for p in &c.props {
                if let read::Prop::Text(t) = p {
                    all.extend(t);
                }
            }
            if all.is_empty() || image_kind(&all).is_some() {
                return Some(all);
            }
            // text files hold the bytes as base64
            use base64::Engine;
            all.retain(|c| !c.is_ascii_whitespace());
            base64::engine::general_purpose::STANDARD.decode(&all).ok().or(Some(all))
        }).filter(|b| !b.is_empty());
        let bytes = match inside {
            Some(b) => b,
            None => {
                let mut last = Error::invalid("a texture has no file");
                let found = names.iter().find_map(|n| read_sibling(self.path, n, true).map_err(|e| last = e).ok());
                // Unity and others put the pictures next to the model in a folder with its name
                let fbm = names.first().and_then(|n| {
                    let file = n.replace('\\', "/");
                    let file = file.rsplit('/').next()?.to_string();
                    read_sibling(self.path, &format!("{}.fbm/{file}", stem(self.path)), true).ok()
                });
                found.or(fbm).ok_or(last)?
            }
        };
        let label = names.first().map(|n| n.replace('\\', "/")).and_then(|n| n.rsplit('/').next().map(String::from)).filter(|n| !n.is_empty()).unwrap_or_else(|| s.items[&texture].name.clone());
        if image_kind(&bytes).is_none() && !label.to_lowercase().ends_with(".tga") {
            return Err(Error::invalid(format!("\"{}\" is not a picture that Genga can read", shorten(&label))));
        }
        Ok(add_image(&mut self.out.doc, &label, bytes, if colour { ColorSpace::Srgb } else { ColorSpace::NonColor }))
    }
}
fn nonzero(v: f64) -> f64 {
    if v.abs() < 1e-6 { 1.0 } else { v }
}
/// `a - b` becomes `1 - a`.
fn swap_inputs(g: &mut Graph, node: &str) {
    if let Some(l) = g.tree.links.iter_mut().find(|l| l.to_node == node && l.to_socket == "Value") {
        l.to_socket = "Value_001".into();
    }
    g.set(node, "Value", SocketValue::Float(1.0));
}
/// Mostly light blue: a normal map that a program filed under bump.
fn looks_like_normals(doc: &Doc, image: &str) -> bool {
    let Some(p) = doc.images.get(image).and_then(|i| decode_picture(&i.packed)) else { return false };
    let p = p.thumbnail(32, 32).to_rgb8();
    let blue = p.pixels().filter(|p| p[2] > 150 && p[2] as i32 > p[0] as i32 + 30 && p[2] as i32 > p[1] as i32 + 30).count();
    blue * 2 > (p.width() * p.height()) as usize
}
