//! Materials: node trees as glTF's PBR numbers and pictures, Anime Toon as MToon.

use super::{export::*, write::*, *};
use crate::{bake::grey, pbr::*};
use rayon::prelude::*;

#[derive(Default)]
pub struct Materials {
    pub list: Vec<Value>,
    pub textures: Vec<Value>,
    pub samplers: Vec<Value>,
    pub extensions: std::collections::BTreeSet<&'static str>,
    images: Vec<Stored>,
    album: crate::bake::Album,
    /// Genga images as bytes that glTF knows, before anybody asks for them
    ready: HashMap<String, Option<(Vec<u8>, &'static str)>>,
    /// Genga image -> picture of the file
    originals: HashMap<String, Option<usize>>,
    /// Genga material -> what it reads, and the materials made of it by the UV sets that it uses
    made: HashMap<String, (Needs, HashMap<Vec<usize>, usize>)>,
}
struct Stored {
    name: String,
    bytes: Vec<u8>,
    png: bool,
}
#[derive(Clone, Default)]
struct Needs {
    uv: IndexSet<String>,
    colors: Option<(String, bool)>,
}
/// How a mesh part uses a material.
pub struct Use {
    pub index: usize,
    /// how many sets of UVs the material counts on
    pub uvs: usize,
    /// colour attribute that tints it, and whether its alpha counts
    pub colors: Option<(String, bool)>,
}

impl Materials {
    /// Pictures of other formats have to be packed again, which takes long: all at once.
    pub fn prepare(doc: &Doc) -> Materials {
        let mut used: IndexSet<&str> = IndexSet::new();
        let trees = doc.materials.values().map(|m| &m.node_tree).chain(doc.node_groups.values().map(|g| &g.node_tree));
        for n in trees.flat_map(|t| t.nodes.values()).filter(|n| n.kind == "ShaderNodeTexImage") {
            used.insert(n.prop_str("image"));
        }
        let todo: Vec<(&String, &Arc<Image>)> = doc.images.iter().filter(|(n, i)| used.contains(&***n) && !matches!(image_kind(&i.packed), Some("png" | "jpg"))).collect();
        Materials { ready: todo.into_par_iter().map(|(n, i)| (n.clone(), portable(doc, i))).collect(), ..Default::default() }
    }
    fn picture(&mut self, name: &str, bytes: Vec<u8>, ext: &str) -> usize {
        if let Some(i) = self.images.iter().position(|p| p.bytes == bytes) {
            return i;
        }
        let name = unique_name(name, |n| self.images.iter().any(|p| p.name == n));
        self.images.push(Stored { name, bytes, png: ext == "png" });
        self.images.len() - 1
    }
    /// Where a material is in the file.
    pub fn written(&self, name: &str) -> Vec<usize> {
        let mut all: Vec<usize> = self.made.get(name).into_iter().flat_map(|m| m.1.values().copied()).collect();
        all.sort_unstable();
        all
    }
    /// What a material would look like in the file, without writing it.
    pub fn described(&mut self, doc: &Doc, name: &str) -> Option<Value> {
        let mat = doc.materials.get(name)?;
        let m = doc.meshes.values().find(|m| m.materials.iter().flatten().any(|n| n == name)).cloned().unwrap_or_default();
        let before = (self.images.len(), self.textures.len(), self.samplers.len(), self.originals.clone());
        let tree = flat(doc, &mat.node_tree);
        let mut r = Reader::new(doc, &tree, &self.album);
        let s = r.surface();
        let v = Job { e: self, doc, r, s, name, mesh: &m, needs: Needs::default(), warnings: vec![] }.write(mat);
        self.images.truncate(before.0);
        self.textures.truncate(before.1);
        self.samplers.truncate(before.2);
        self.originals = before.3;
        Some(v)
    }
    /// Append the pictures to the binary data.
    pub fn pictures(&mut self, bin: &mut Bin) -> Vec<Value> {
        self.images.iter().map(|p| json!({"name": p.name, "mimeType": if p.png { "image/png" } else { "image/jpeg" }, "bufferView": bin.view(&p.bytes, None)})).collect()
    }
    fn texture(&mut self, image: usize, t: &Tex) -> usize {
        let wrap = |w: &str| match w {
            "EXTEND" | "CLIP" => 33071,
            "MIRROR" => 33648,
            _ => 10497,
        };
        let mut s = json!({"magFilter": if t.closest { 9728 } else { 9729 }, "minFilter": if t.closest { 9728 } else { 9987 }});
        let ways = [t.extension, t.vertical.map_or(t.extension, |v| v.0)];
        for (k, w) in ["wrapS", "wrapT"].into_iter().zip(ways).filter(|w| wrap(w.1) != 10497) {
            s[k] = json!(wrap(w));
        }
        let sampler = self.samplers.iter().position(|x| *x == s).unwrap_or_else(|| {
            self.samplers.push(s);
            self.samplers.len() - 1
        });
        let t = json!({"sampler": sampler, "source": image});
        self.textures.iter().position(|x| *x == t).unwrap_or_else(|| {
            self.textures.push(t);
            self.textures.len() - 1
        })
    }
}
fn uv_index(m: &Mesh, name: &str) -> usize {
    m.uv_maps.iter().position(|u| u.name == name && !name.is_empty()).unwrap_or(m.active_uv.min(m.uv_maps.len().saturating_sub(1)))
}

/// One material on its way into the file.
struct Job<'a, 'b> {
    e: &'b mut Materials,
    doc: &'a Doc,
    r: Reader<'a>,
    s: Surface<'a>,
    name: &'a str,
    mesh: &'b Mesh,
    needs: Needs,
    warnings: Vec<String>,
}

impl Export<'_> {
    /// The material `name` as the mesh `m` needs it.
    pub fn material(&mut self, name: &str, m: &Mesh) -> Option<Use> {
        let doc = self.doc;
        let (name, mat) = doc.materials.get_key_value(name)?;
        let finish = |n: &Needs, index: usize| Use { index, uvs: n.uv.iter().map(|u| uv_index(m, u) + 1).max().unwrap_or(0), colors: n.colors.clone() };
        if let Some((n, made)) = self.materials.made.get(name) {
            if let Some(i) = made.get(&n.uv.iter().map(|u| uv_index(m, u)).collect::<Vec<_>>()) {
                return Some(finish(n, *i));
            }
        }
        let tree = flat(doc, &mat.node_tree);
        let mut r = Reader::new(doc, &tree, &self.materials.album);
        let s = r.surface();
        let mut j = Job { e: &mut self.materials, doc, r, s, name, mesh: m, needs: Needs::default(), warnings: vec![] };
        let value = j.write(mat);
        let (needs, mut warnings) = (std::mem::take(&mut j.needs), std::mem::take(&mut j.warnings));
        warnings.extend(std::mem::take(&mut j.s.warnings));
        drop(j);
        warnings.into_iter().for_each(|w| self.warn(format!("material \"{name}\": {w}")));
        if self.o.animations && !mat.animation.is_empty() {
            self.warn(format!("material \"{name}\": its animation was left out"));
        }
        let e = &mut self.materials;
        e.album.trim();
        e.list.push(value);
        let i = e.list.len() - 1;
        let out = finish(&needs, i);
        let key = needs.uv.iter().map(|u| uv_index(m, u)).collect();
        e.made.entry(name.clone()).or_insert_with(|| (needs, HashMap::new())).1.insert(key, i);
        Some(out)
    }
}

impl Job<'_, '_> {
    /// A texture reference for a picture that is looked up like `t`.
    fn reference(&mut self, image: usize, t: &Tex) -> Value {
        let set = uv_index(self.mesh, &t.uv);
        self.needs.uv.insert(t.uv.clone());
        let mut v = json!({"index": self.e.texture(image, t)});
        if set != 0 {
            v["texCoord"] = json!(set);
        }
        if let Some((l, r, s)) = t.transform {
            let (o, r, s) = material::texture_transform_back(l, r, s);
            let mut x = serde_json::Map::new();
            let o = o.map(|v| (v * 1e6).round() / 1e6 + 0.0);
            if o != [0.0; 2] {
                x.insert("offset".into(), shorts(&o));
            }
            if r != 0.0 {
                x.insert("rotation".into(), short(r));
            }
            if s != [1.0; 2] {
                x.insert("scale".into(), shorts(&s));
            }
            if !x.is_empty() {
                self.e.extensions.insert("KHR_texture_transform");
                v["extensions"] = json!({"KHR_texture_transform": x});
            }
        }
        v
    }
    fn original(&mut self, image: &str) -> Option<usize> {
        if let Some(i) = self.e.originals.get(image) {
            return *i;
        }
        let p = self.e.ready.remove(image).unwrap_or_else(|| self.doc.images.get(image).and_then(|i| portable(self.doc, i)));
        if p.is_none() {
            self.warnings.push(format!("the picture \"{image}\" cannot be read; it was left out"));
        }
        let made = p.map(|(b, ext)| self.e.picture(image, b, ext));
        self.e.originals.insert(image.into(), made);
        made
    }
    fn is_srgb(&self, image: &str) -> bool {
        self.doc.images.get(image).is_some_and(|i| i.colorspace == ColorSpace::Srgb)
    }

    /// The texture for some properties: (channel of the texture, property). The file's own picture is
    /// used when its channels are where glTF wants them. `whole`: other channels do not matter.
    /// Also says whether factors were left out of the picture.
    fn texture(&mut self, parts: &[(usize, &'static str)], srgb: bool, whole: bool, fill: Vec4) -> Option<(Value, bool)> {
        let moving: Vec<(usize, &'static str)> = parts.iter().copied().filter(|p| self.s.get(p.1).constant().is_none()).collect();
        self.texture_of(&moving, None, srgb, whole, fill)
    }
    fn texture_of(&mut self, names: &[(usize, &'static str)], other: Option<(usize, &Prop)>, srgb: bool, whole: bool, fill: Vec4) -> Option<(Value, bool)> {
        let props: Vec<(usize, &Prop)> = names.iter().map(|(c, n)| (*c, self.s.get(n))).chain(other).collect();
        if props.is_empty() || props.iter().all(|p| p.1.plain.as_ref().is_some_and(|p| p.pic.is_none())) {
            return None;
        }
        if props.iter().any(|p| p.1.colors && p.1.plain.is_none()) {
            self.warnings.push("vertex colours are used in a way that glTF cannot say; white was taken instead".into());
        }
        let first = props[0].1.pic().map(|p| p.0.clone());
        let in_place = whole && first.is_some() && props.iter().all(|(to, p)| p.pic().is_some_and(|(t, c)| Some(t) == first.as_ref() && match c {
            Channel::Rgb => *to == WHOLE,
            // the red channel of a grey picture is any channel
            Channel::One(k) => *to == *k as usize || (*k == 0 && *to < 3 && self.r.picture(&t.image).is_some_and(|i| i.is_grey())),
        }));
        // alpha has no colour space
        let colorful = props.iter().any(|p| p.0 != 3);
        if in_place && (!colorful || self.is_srgb(&first.as_ref().unwrap().image) == srgb) {
            let t = first.unwrap();
            let i = self.original(&t.image)?;
            return Some((self.reference(i, &t), true));
        }
        let (doc, mesh, name) = (self.doc, self.mesh, self.name);
        let bounds = |uv: &str| {
            let mut b = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
            let users = doc.objects.values().filter(|o| o.materials.iter().flatten().any(|m| m == name)).filter_map(|o| doc.meshes.get(o.data.name()?));
            for m in doc.meshes.values().filter(|m| m.materials.iter().flatten().any(|m| m == name)).chain(users).map(|m| &**m).chain([mesh]) {
                for v in m.uv_maps.get(uv_index(m, uv)).into_iter().flat_map(|u| u.data.iter()).filter(|v| v.is_finite()) {
                    b = (b.0.min(*v), b.1.max(*v));
                }
            }
            if b.0.is_finite() { b } else { (Vec2::ZERO, Vec2::ONE) }
        };
        match combine(&self.r, &props, fill, srgb, &bounds) {
            Ok(c) => {
                let label = names.first().map_or("Picture", |n| n.1);
                let i = self.e.picture(&format!("{} {label}", self.name), png(&c.image), "png");
                Some((self.reference(i, &c.place), c.factored))
            }
            Err(e) => {
                self.warnings.push(format!("the picture of \"{}\" was left out: {e}", names.first().map_or("", |n| n.1)));
                None
            }
        }
    }
    /// The number that belongs next to a texture.
    fn factor(&self, name: &str, factored: Option<bool>) -> Vec4 {
        let p = self.s.get(name);
        match (p.constant(), &p.plain) {
            (Some(v), _) => v,
            (_, Some(p)) if factored != Some(false) => p.factor,
            // the picture failed or has it all
            _ => Vec4::ONE,
        }
    }
    fn num(&self, name: &str) -> f32 {
        self.factor(name, None).x
    }
    fn is(&self, name: &str, v: f32) -> bool {
        self.s.get(name).constant() == Some(grey(v))
    }
    fn rgb(v: Vec4) -> Vec3 {
        v.truncate().max(Vec3::ZERO)
    }

    fn write(&mut self, mat: &Material) -> Value {
        let mut j = json!({"name": self.name});
        let mut x = serde_json::Map::new();
        let kind = self.s.kind;
        // ---- colour and alpha
        let color = match kind {
            Style::Pbr => "Base Color",
            Style::Unlit => "Emission Color",
            Style::Toon => "Color",
        };
        let see_through = self.s.alpha != Alpha::Opaque;
        let mut parts = vec![(WHOLE, color)];
        if see_through {
            parts.push((3, "Alpha"));
        }
        let t = self.texture(&parts, true, true, Vec4::ONE);
        let c = self.factor(color, t.as_ref().map(|t| t.1));
        let a = if see_through { self.factor("Alpha", t.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0) } else { 1.0 };
        let limited = Self::rgb(c).min(Vec3::ONE);
        if limited != Self::rgb(c) {
            self.warnings.push("a colour brighter than white was limited to 1".into());
        }
        let mut p = serde_json::Map::new();
        if (limited, a) != (Vec3::ONE, 1.0) {
            p.insert("baseColorFactor".into(), shorts(&[limited.x, limited.y, limited.z, a]));
        }
        if let Some((t, _)) = t {
            p.insert("baseColorTexture".into(), t);
        }
        match self.s.alpha {
            Alpha::Opaque => {}
            Alpha::Blend => j["alphaMode"] = json!("BLEND"),
            Alpha::Mask(c) => {
                j["alphaMode"] = json!("MASK");
                if c != 0.5 {
                    j["alphaCutoff"] = short(c.max(0.0));
                }
            }
        }
        if !mat.use_backface_culling {
            j["doubleSided"] = json!(true);
        }
        let names = |p: &Prop| p.plain.as_ref().and_then(|p| p.colors.clone());
        let tint = names(self.s.get(color));
        let clear = if see_through { names(self.s.get("Alpha")) } else { None };
        self.needs.colors = tint.clone().map(|t| (t, clear == tint));
        if clear.is_some() && clear != tint {
            self.warnings.push("alpha from vertex colours needs the colour from the same ones; it was left out".into());
        }

        // ---- shared by all kinds
        if let Some((t, strength)) = self.s.normal.clone() {
            if let Some(i) = self.original(&t.image) {
                let mut v = self.reference(i, &t);
                if strength != 1.0 {
                    v["scale"] = short(strength);
                }
                j["normalTexture"] = v;
            }
        }
        if kind != Style::Unlit {
            self.emission(&mut j, &mut x);
        }
        match kind {
            Style::Unlit => {
                p.insert("metallicFactor".into(), json!(0));
                p.insert("roughnessFactor".into(), short(0.9));
                x.insert("KHR_materials_unlit".into(), json!({}));
            }
            Style::Pbr => self.pbr(&mut j, &mut p, &mut x),
            Style::Toon => {
                p.insert("metallicFactor".into(), json!(0));
                p.insert("roughnessFactor".into(), short(0.9));
                x.insert("KHR_materials_unlit".into(), json!({}));
                let m = self.toon(mat, &mut j);
                x.insert("VRMC_materials_mtoon".into(), m);
            }
        }
        if !p.is_empty() {
            j["pbrMetallicRoughness"] = Value::Object(p);
        }
        if !x.is_empty() {
            const ALL: &[&str] = &[
                "KHR_materials_unlit", "KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_clearcoat", "KHR_materials_sheen", "KHR_materials_specular", "KHR_materials_emissive_strength", "KHR_materials_volume", "KHR_materials_iridescence",
                "KHR_materials_anisotropy", "VRMC_materials_mtoon",
            ];
            self.e.extensions.extend(ALL.iter().filter(|a| x.contains_key(**a)));
            j["extensions"] = Value::Object(x);
        }
        j
    }

    fn emission(&mut self, j: &mut Value, x: &mut serde_json::Map<String, Value>) {
        let (c, s) = ("Emission Color", "Emission Strength");
        if self.is(s, 0.0) || self.s.get(c).constant().is_some_and(|c| c.truncate() == Vec3::ZERO) {
            return;
        }
        let t = self.texture(&[(WHOLE, c), (WHOLE, s)], true, true, Vec4::ONE);
        let f = t.as_ref().map(|t| t.1);
        let v = Self::rgb(self.factor(c, f)) * self.factor(s, f).x.max(0.0);
        let top = v.max_element();
        if top <= 0.0 {
            return;
        }
        let k = if top > 1.0 { top } else { 1.0 };
        j["emissiveFactor"] = shorts(&(v / k).min(Vec3::ONE).to_array());
        if k > 1.0 {
            x.insert("KHR_materials_emissive_strength".into(), json!({"emissiveStrength": short(k)}));
        }
        if let Some((t, _)) = t {
            j["emissiveTexture"] = t;
        }
    }

    fn pbr(&mut self, j: &mut Value, p: &mut serde_json::Map<String, Value>, x: &mut serde_json::Map<String, Value>) {
        // ---- metal and roughness share a texture; a factor of 0 makes the other channel harmless
        let parts = [(1, "Roughness"), (2, "Metallic")];
        let whole = parts.iter().all(|(_, n)| self.s.get(n).constant().is_none_or(|v| v.x == 0.0));
        let t = self.texture(&parts, false, whole, Vec4::ONE);
        let f = t.as_ref().map(|t| t.1);
        for (k, n) in [("metallicFactor", "Metallic"), ("roughnessFactor", "Roughness")] {
            let v = self.factor(n, f).x.clamp(0.0, 1.0);
            if v != 1.0 {
                p.insert(k.into(), short(v));
            }
        }
        if let Some((t, _)) = t {
            p.insert("metallicRoughnessTexture".into(), t);
        }
        if let Some((o, strength)) = self.s.occlusion.take() {
            if let Some((mut t, _)) = self.texture_of(&[], Some((0, &o)), false, true, Vec4::ONE) {
                if strength != 1.0 {
                    t["strength"] = short(strength.clamp(0.0, 1.0));
                }
                j["occlusionTexture"] = t;
            }
        }
        let plain = |t: Option<(Value, bool)>| t.map(|t| t.0);

        // ---- glass
        let ior = self.num("IOR");
        if (ior - 1.5).abs() > 1e-4 {
            x.insert("KHR_materials_ior".into(), json!({"ior": if ior >= 999.0 { json!(0) } else { short(ior.max(1.0)) }}));
        }
        let glass = !self.is("Transmission Weight", 0.0);
        if glass {
            let t = self.texture(&[(0, "Transmission Weight")], false, true, Vec4::ONE);
            let mut v = json!({"transmissionFactor": short(self.factor("Transmission Weight", t.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0))});
            if let Some(t) = plain(t) {
                v["transmissionTexture"] = t;
            }
            x.insert("KHR_materials_transmission".into(), v);
        }
        let thick = self.s.thickness.take();
        if thick.is_some() || self.s.absorption.is_some() {
            // solid: about as thick as the thing itself
            let mut v = json!({"thicknessFactor": short(self.mesh.bounds().size().min_element().max(1e-3))});
            if let Some(p) = thick {
                let t = self.texture_of(&[], Some((1, &p)), false, true, Vec4::ONE);
                let f = match (p.constant(), &p.plain, &t) {
                    (Some(c), ..) => c.x,
                    (_, Some(p), Some((_, true))) => p.factor.x,
                    _ => 1.0,
                };
                v["thicknessFactor"] = short(f.max(0.0));
                if let Some((t, _)) = t {
                    v["thicknessTexture"] = t;
                }
            }
            if let Some((c, density)) = self.s.absorption.filter(|a| a.1 > 0.0) {
                v["attenuationDistance"] = short(1.0 / density);
                v["attenuationColor"] = shorts(&c.map(|c| (c.clamp(0.0, 1.0) - 1.0).exp()));
            }
            x.insert("KHR_materials_volume".into(), v);
        }

        // ---- reflections: 0.5 is glTF's full strength, more goes into the colour
        let level = self.num("Specular IOR Level");
        if !self.is("Specular IOR Level", 0.5) || self.s.get("Specular Tint").constant() != Some(Vec4::ONE) {
            let a = self.texture(&[(3, "Specular IOR Level")], false, true, Vec4::ONE);
            let b = self.texture(&[(WHOLE, "Specular Tint")], true, true, Vec4::ONE);
            let over = (level * 2.0).max(1.0);
            let tint = Self::rgb(self.factor("Specular Tint", b.as_ref().map(|t| t.1))) * over;
            let mut v = serde_json::Map::new();
            let strength = self.factor("Specular IOR Level", a.as_ref().map(|t| t.1)).x * if a.as_ref().is_some_and(|a| !a.1) { 1.0 } else { 2.0 };
            if strength < 1.0 {
                v.insert("specularFactor".into(), short(strength.max(0.0)));
            }
            if tint != Vec3::ONE {
                v.insert("specularColorFactor".into(), shorts(&tint.to_array()));
            }
            v.extend(plain(a).map(|t| ("specularTexture".to_string(), t)));
            v.extend(plain(b).map(|t| ("specularColorTexture".to_string(), t)));
            if !v.is_empty() {
                x.insert("KHR_materials_specular".into(), Value::Object(v));
            }
        }

        // ---- layers
        if !self.is("Coat Weight", 0.0) {
            let a = self.texture(&[(0, "Coat Weight")], false, true, Vec4::ONE);
            let b = self.texture(&[(1, "Coat Roughness")], false, true, Vec4::ONE);
            let mut v = json!({
                "clearcoatFactor": short(self.factor("Coat Weight", a.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0)),
                "clearcoatRoughnessFactor": short(self.factor("Coat Roughness", b.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0)),
            });
            let normal = self.s.coat_normal.clone().and_then(|(t, s)| {
                let i = self.original(&t.image)?;
                let mut v = self.reference(i, &t);
                if s != 1.0 {
                    v["scale"] = short(s);
                }
                Some(v)
            });
            for (k, t) in [("clearcoatTexture", plain(a)), ("clearcoatRoughnessTexture", plain(b)), ("clearcoatNormalTexture", normal)] {
                if let Some(t) = t {
                    v[k] = t;
                }
            }
            x.insert("KHR_materials_clearcoat".into(), v);
            if !self.is("Coat IOR", 1.5) || self.s.get("Coat Tint").constant() != Some(Vec4::ONE) {
                self.warnings.push("the colour and IOR of the coat were left out".into());
            }
        }
        if !self.is("Sheen Weight", 0.0) {
            let a = self.texture(&[(WHOLE, "Sheen Tint"), (WHOLE, "Sheen Weight")], true, true, Vec4::ONE);
            let b = self.texture(&[(3, "Sheen Roughness")], false, true, Vec4::ONE);
            let f = a.as_ref().map(|t| t.1);
            let tint = (Self::rgb(self.factor("Sheen Tint", f)) * self.factor("Sheen Weight", f).x).clamp(Vec3::ZERO, Vec3::ONE);
            let mut v = json!({"sheenColorFactor": shorts(&tint.to_array()), "sheenRoughnessFactor": short(self.factor("Sheen Roughness", b.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0))});
            for (k, t) in [("sheenColorTexture", plain(a)), ("sheenRoughnessTexture", plain(b))] {
                if let Some(t) = t {
                    v[k] = t;
                }
            }
            x.insert("KHR_materials_sheen".into(), v);
        }
        if !self.is("Thin Film Thickness", 0.0) {
            let film = self.s.film.take();
            let (lo, hi) = film.as_ref().map_or((0.0, self.num("Thin Film Thickness")), |f| (f.1, f.2));
            let mut v = json!({"iridescenceFactor": 1, "iridescenceIor": short(self.num("Thin Film IOR").max(1.0)), "iridescenceThicknessMaximum": short(hi.max(0.0))});
            if let Some((t, _)) = film.and_then(|f| self.texture_of(&[], Some((1, &f.0)), false, true, Vec4::ONE)) {
                v["iridescenceThicknessTexture"] = t;
                v["iridescenceThicknessMinimum"] = short(lo.max(0.0));
            }
            x.insert("KHR_materials_iridescence".into(), v);
        }
        if !self.is("Anisotropic", 0.0) {
            // red and green hold a direction, blue the strength
            let t = self.texture(&[(2, "Anisotropic")], false, true, vec4(1.0, 0.5, 1.0, 1.0));
            let mut v = json!({"anisotropyStrength": short(self.factor("Anisotropic", t.as_ref().map(|t| t.1)).x.clamp(0.0, 1.0)), "anisotropyRotation": short(self.num("Anisotropic Rotation") * std::f32::consts::TAU)});
            if let Some(t) = plain(t) {
                v["anisotropyTexture"] = t;
            }
            x.insert("KHR_materials_anisotropy".into(), v);
        }
        if !self.is("Subsurface Weight", 0.0) {
            self.warnings.push("glTF has no light under the skin (subsurface); it was left out".into());
        }
    }

    /// Anime Toon as VRMC_materials_mtoon, the reverse of `vrm::toon_v1`.
    fn toon(&mut self, mat: &Material, j: &mut Value) -> Value {
        use vrm::LINE_METRES;
        let mut m = json!({"specVersion": "1.0"});
        let t = self.texture(&[(WHOLE, "Shade Color")], true, true, Vec4::ONE);
        m["shadeColorFactor"] = shorts(&Self::rgb(self.factor("Shade Color", t.as_ref().map(|t| t.1))).min(Vec3::ONE).to_array());
        if let Some((t, _)) = t {
            m["shadeMultiplyTexture"] = t;
        }
        // light turns to shade over `soft` around `shift`
        m["shadingShiftFactor"] = short(self.num("Shade Shift").clamp(-1.0, 1.0));
        m["shadingToonyFactor"] = short(1.0 - self.num("Shade Softness").clamp(0.0, 1.0));
        m["giEqualizationFactor"] = short(0.9);
        // ---- rim
        let rim = self.s.get("Rim Color").constant() != Some(vec4(0.0, 0.0, 0.0, 1.0));
        if rim {
            let t = self.texture(&[(WHOLE, "Rim Color")], true, true, Vec4::ONE);
            m["parametricRimColorFactor"] = shorts(&Self::rgb(self.factor("Rim Color", t.as_ref().map(|t| t.1))).to_array());
            if let Some((t, _)) = t {
                m["rimMultiplyTexture"] = t;
            }
            let (power, lift) = vrm::rim_curve(self.num("Rim Width"), self.num("Rim Softness"));
            m["parametricRimFresnelPowerFactor"] = short(power);
            m["parametricRimLiftFactor"] = short(lift);
            m["rimLightingMixFactor"] = json!(1);
        }
        // ---- matcap
        let p = self.s.get("Matcap");
        match p.pic().filter(|p| p.0.uv == MATCAP).cloned() {
            Some((t, _)) => {
                let c = Self::rgb(self.factor("Matcap", None));
                if let Some(i) = self.original(&t.image) {
                    m["matcapTexture"] = json!({"index": self.e.texture(i, &Tex { extension: "EXTEND", ..t })});
                    m["matcapFactor"] = shorts(&c.to_array());
                }
            }
            None if p.constant().is_none_or(|c| c.truncate() != Vec3::ZERO) => self.warnings.push("the matcap is not a picture looked up by the camera's direction; it was left out".into()),
            None => {}
        }
        // ---- line
        let width = self.num("Outline Width").clamp(0.0, 10.0);
        if width > 0.0 {
            m["outlineWidthMode"] = json!("worldCoordinates");
            m["outlineWidthFactor"] = short(width * LINE_METRES);
            if let Some((t, factored)) = self.texture(&[(1, "Outline Width")], false, true, Vec4::ONE) {
                if !factored {
                    m["outlineWidthFactor"] = short(LINE_METRES);
                }
                m["outlineWidthMultiplyTexture"] = t;
            }
            let c = self.s.get("Outline Color");
            // glTF's line has one colour; a line tinted by the surface is "mixed with light"
            let base = self.s.get("Color");
            let tinted = c.pic().is_some() && c.pic().map(|p| &p.0) == base.pic().map(|p| &p.0);
            let mut line = Self::rgb(self.factor("Outline Color", None));
            if tinted {
                let lit = Self::rgb(self.factor("Color", None));
                line = vec3(line.x / lit.x.max(1e-3), line.y / lit.y.max(1e-3), line.z / lit.z.max(1e-3)).min(Vec3::ONE);
            } else if c.constant().is_none() {
                self.warnings.push("the outline has one colour in MToon; its picture was left out".into());
            }
            m["outlineColorFactor"] = shorts(&line.min(Vec3::ONE).to_array());
            m["outlineLightingMixFactor"] = json!(tinted as u32);
        }
        // ---- pictures that move
        let [u, v, r] = self.s.scroll;
        for (k, v) in [("uvAnimationScrollXSpeedFactor", u), ("uvAnimationScrollYSpeedFactor", -v), ("uvAnimationRotationSpeedFactor", r)] {
            if v != 0.0 {
                m[k] = short(v);
            }
        }
        if mat.pass_index != 0 && self.s.alpha == Alpha::Blend {
            m["renderQueueOffsetNumber"] = json!(mat.pass_index.clamp(-9, 9));
        }
        // ---- what only Genga has
        let own = Node::new("GengaToon").expect("in the catalogue");
        let mut keep = serde_json::Map::new();
        for k in vrm::ONLY_GENGA {
            let p = self.s.get(k);
            let Some(v) = p.constant() else {
                self.warnings.push(format!("the picture of \"{k}\" was left out; MToon has no such thing"));
                continue;
            };
            let v = match &own.inputs[*k] {
                SocketValue::Color(d) if Vec4::from(*d) != v => shorts(&v.to_array()),
                SocketValue::Float(d) if *d != v.x => short(v.x),
                _ => continue,
            };
            keep.insert(k.to_string(), v);
        }
        if !keep.is_empty() {
            j["extras"] = json!({"genga_toon": keep});
        }
        m
    }
}
