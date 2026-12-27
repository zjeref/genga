//! Pictures and materials: glTF's PBR parameters and their extensions as node trees.

use super::*;
use rayon::prelude::*;

/// Material extensions this module understands; others are named in a warning.
const KNOWN: &[&str] = &[
    "KHR_materials_unlit", "KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_clearcoat", "KHR_materials_sheen", "KHR_materials_specular", "KHR_materials_emissive_strength", "KHR_materials_volume",
    "KHR_materials_iridescence", "KHR_materials_anisotropy", "KHR_materials_pbrSpecularGlossiness", "VRMC_materials_mtoon", "VRMC_materials_hdr_emissiveMultiplier",
];
/// The group that keeps what a path tracer does not need (baked occlusion, thickness) in the
/// material, under the names Blender's exporter looks for.
pub const EXTRAS_GROUP: &str = "glTF Material Output";

fn is_white(c: [f32; 3]) -> bool {
    c.iter().all(|v| (v - 1.0).abs() < 1e-5)
}
/// What can be animated in a material: ("color", path of the value).
pub type Paths = Vec<(&'static str, String)>;
pub fn input_path(node: &str, input: &str) -> String {
    format!("node_tree.nodes[\"{node}\"].inputs[\"{input}\"].default_value")
}

impl Import<'_> {
    /// Read all pictures at once: compressed ones take long.
    pub fn load_images(&mut self) {
        let f = self.f;
        let all = list(&f.json["images"]);
        let mut wanted = vec![false; all.len()];
        for t in list(&f.json["textures"]) {
            if let Some(i) = image_of(t).filter(|i| *i < all.len()) {
                wanted[i] = true;
            }
        }
        let loaded: Vec<Result<Vec<u8>, String>> = all.par_iter().zip(&wanted).map(|(i, w)| if *w { picture(f, i).map_err(|e| e.to_string()) } else { Err(String::new()) }).collect();
        for (i, r) in loaded.into_iter().enumerate() {
            let bytes = match r {
                Ok(b) => b.into(),
                Err(e) => {
                    if wanted[i] {
                        self.warn(format!("picture {}: {e}", describe(&all[i], i)));
                    }
                    Buf::new()
                }
            };
            self.pictures.push(bytes);
        }
    }

    /// A texture reference (`{"index": 3, "texCoord": 1, ...}`) as a picture to use in a node tree.
    pub fn texture(&mut self, t: &Value, cs: ColorSpace) -> Option<Tex> {
        let info = &self.f.json["textures"][index(&t["index"])?];
        let i = image_of(info)?;
        let bytes = self.pictures.get(i).filter(|b| !b.is_empty())?.clone();
        let image = match self.images.iter().find(|(k, _)| *k == (i, cs)) {
            Some((_, n)) => n.clone(),
            None => {
                let j = &self.f.json["images"][i];
                let uri = str_of(&j["uri"]);
                let from_file = if uri.starts_with("data:") { "" } else { uri.rsplit(['/', '\\']).next().unwrap_or("") };
                let name = [str_of(&j["name"]), from_file].into_iter().find(|n| !n.is_empty()).map(clean_name).unwrap_or_else(|| format!("Image_{i}"));
                let n = add_image(&mut self.out.doc, &name, bytes, cs);
                self.images.push(((i, cs), n.clone()));
                n
            }
        };
        let sampler = index(&info["sampler"]).map(|s| &self.f.json["samplers"][s]).unwrap_or(&Value::Null);
        let wrap = |k: &str| index(&sampler[k]).unwrap_or(10497);
        let way = |k: &str| match wrap(k) {
            33071 => "EXTEND",
            33648 => "MIRROR",
            _ => "REPEAT",
        };
        let (extension, v) = (way("wrapS"), way("wrapT"));
        let vertical = (extension != v).then(|| {
            let size = image::ImageReader::new(std::io::Cursor::new(&*self.pictures[i])).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).unwrap_or((1024, 1024));
            (v, [0.5 / size.0.max(1) as f32, 0.5 / size.1.max(1) as f32])
        });
        let x = &t["extensions"]["KHR_texture_transform"];
        let uv = index(&x["texCoord"]).or(index(&t["texCoord"])).unwrap_or(0);
        let transform = x.is_object().then(|| texture_transform(nums(&x["offset"]).unwrap_or([0.0; 2]), num(&x["rotation"], 0.0), nums(&x["scale"]).unwrap_or([1.0; 2]))).filter(|t| *t != ([0.0; 2], 0.0, [1.0; 2]));
        Some(Tex { image, uv: if uv == 0 { String::new() } else { uv_name(uv) }, transform, extension, vertical, closest: index(&sampler["magFilter"]) == Some(9728), scroll: [0.0; 3] })
    }

    /// The material for a slot. `colors`: the mesh has vertex colours, which tint the surface.
    pub fn material(&mut self, i: Option<usize>, colors: bool) -> Option<String> {
        let i = i.filter(|i| *i < list(&self.f.json["materials"]).len());
        if i.is_none() && !colors {
            return None;
        }
        if let Some(n) = self.materials.get(&(i, colors)) {
            return Some(n.clone());
        }
        let null = Value::Null;
        let j = i.map_or(&null, |i| &self.f.json["materials"][i]);
        let name = match (str_of(&j["name"]), i) {
            ("", Some(i)) => format!("Material_{i}"),
            ("", None) => "Vertex Colors".into(),
            (n, _) => clean_name(n),
        };
        for e in j["extensions"].as_object().into_iter().flatten().map(|e| e.0) {
            if !KNOWN.contains(&&**e) {
                self.warn(format!("the material extension {e} is not supported; its effect is missing"));
            }
        }
        let mut paths = Paths::new();
        let m = match i.and_then(|i| self.toon_material(i, j, &mut paths)) {
            Some(m) => m,
            None if self.o.toon && j["extensions"]["KHR_materials_unlit"].is_object() => self.unlit(i.unwrap(), j, colors, &mut paths),
            None => self.pbr(i, j, colors, &mut paths),
        };
        let n = self.out.doc.add_material(&name, m);
        if let Some(i) = i {
            for (k, p) in paths.into_iter().filter(|p| !p.1.is_empty()) {
                self.material_paths.entry((i, k)).or_default().push((n.clone(), p));
            }
        }
        self.materials.insert((i, colors), n.clone());
        Some(n)
    }

    /// Colour input = factor x picture. Returns where the factor is, for whatever animates it.
    pub fn tinted(&mut self, g: &mut Graph, input: &str, factor: [f32; 3], picture: Option<Out>, force: bool) -> String {
        match picture {
            None => {
                g.color(input, factor);
                input_path(&g.shader, input)
            }
            Some(p) if is_white(factor) && !force => {
                g.feed(&p, input);
                String::new()
            }
            Some(p) => {
                let t = g.tint(&p, factor, &format!("{input} Factor"));
                g.feed(&t, input);
                input_path(&t.0, "B")
            }
        }
    }
    /// Number input = factor x one channel of a picture.
    fn scaled(&mut self, g: &mut Graph, input: &str, factor: f32, tex: &Value, channel: &'static str) -> bool {
        g.value(input, factor);
        let Some(t) = self.texture(tex, ColorSpace::NonColor) else { return false };
        g.next_row();
        let image = g.image(&t, input);
        let out = if channel == "Alpha" { (image, "Alpha") } else { g.channel(&image, channel) };
        let out = g.times(out, factor, "");
        g.feed(&out, input);
        true
    }
    /// Alpha of picture, factor and vertex colours, according to the alpha mode.
    pub fn alpha(&mut self, g: &mut Graph, j: &Value, picture: Option<Out>, factor: f32, colors: Option<&str>, paths: &mut Paths, force: bool) {
        let mode = str_of(&j["alphaMode"]);
        if mode != "MASK" && mode != "BLEND" {
            return;
        }
        let mut out = picture;
        if let Some(c) = colors {
            let c = (c.to_string(), "Alpha");
            out = Some(match out {
                None => c,
                Some(o) => {
                    let m = g.math("MULTIPLY", &o, 1.0, "");
                    g.link(&c, &m.0, "Value_001");
                    m
                }
            });
        }
        g.value("Alpha", factor);
        let Some(mut out) = out else {
            if mode == "MASK" {
                g.value("Alpha", (factor >= num(&j["alphaCutoff"], 0.5)) as u32 as f32);
            } else {
                paths.push(("alpha", input_path(&g.shader, "Alpha")));
            }
            return;
        };
        if factor != 1.0 || force {
            out = g.math("MULTIPLY", &out, factor, "Alpha Factor");
            paths.push(("alpha", input_path(&out.0, "Value_001")));
        }
        if mode == "MASK" {
            out = g.math("LESS_THAN", &out, num(&j["alphaCutoff"], 0.5), "Alpha Cutoff");
            let inv = g.math("SUBTRACT", &out, 0.0, "");
            // 1 - (alpha < cutoff): a pixel exactly at the cutoff stays
            g.tree.unlink(&inv.0, "Value");
            g.set(&inv.0, "Value", SocketValue::Float(1.0));
            g.link(&out, &inv.0, "Value_001");
            out = inv;
        }
        g.feed(&out, "Alpha");
    }
    pub fn normal(&mut self, g: &mut Graph, tex: &Value, input: &str) {
        if let Some(t) = self.texture(tex, ColorSpace::NonColor) {
            g.next_row();
            let i = g.image(&t, input);
            let n = g.normal_map(&i, num(&tex["scale"], 1.0), &t.uv);
            g.feed(&n, input);
        }
    }
    /// Base colour picture and vertex colours multiplied; also the picture's alpha and the node with the vertex colours.
    pub fn base(&mut self, g: &mut Graph, tex: &Value, colors: bool) -> (Option<Out>, Option<Out>, Option<String>) {
        let image = self.texture(tex, ColorSpace::Srgb).map(|t| g.image(&t, "Base Color"));
        let mut color = image.clone().map(|i| (i, "Color"));
        let vc = colors.then(|| {
            g.next_row();
            let n = g.add("ShaderNodeVertexColor", "", -900.0);
            g.prop(&n, "layer_name", COLOR_NAME);
            n
        });
        if let Some(v) = &vc {
            let v = (v.clone(), "Color");
            color = Some(match color {
                Some(c) => g.product(&c, &v, "Vertex Color"),
                None => v,
            });
        }
        (color, image.map(|i| (i, "Alpha")), vc)
    }

    /// A surface that ignores light, as an anime toon material without shade.
    fn unlit(&mut self, i: usize, j: &Value, colors: bool, paths: &mut Paths) -> Material {
        let force = self.animated_materials.contains(&i);
        let mut g = Graph::toon();
        g.always_map = force;
        let p = &j["pbrMetallicRoughness"];
        let f: [f32; 4] = nums(&p["baseColorFactor"]).unwrap_or([1.0; 4]);
        let (color, alpha, vc) = self.base(&mut g, &p["baseColorTexture"], colors);
        let rgb = [f[0], f[1], f[2]];
        // no light, no shade, no line: the picture itself glows
        let path = self.tinted(&mut g, "Emission Color", rgb, color, force);
        paths.push(("color", path));
        for (k, v) in [("Color", [0.0; 3]), ("Shade Color", [0.0; 3])] {
            g.color(k, v);
        }
        g.value("Emission Strength", 1.0);
        g.value("Ambient", 0.0);
        g.value("Outline Width", 0.0);
        self.alpha(&mut g, j, alpha, f[3], vc.as_deref(), paths, force);
        g.mappings(paths);
        self.finish(g, j)
    }

    fn finish(&mut self, g: Graph, j: &Value) -> Material {
        Material { node_tree: g.tree, use_backface_culling: !flag(&j["doubleSided"]), ..Default::default() }
    }

    fn pbr(&mut self, i: Option<usize>, j: &Value, colors: bool, paths: &mut Paths) -> Material {
        let force = i.is_some_and(|i| self.animated_materials.contains(&i));
        let mut g = Graph::principled();
        g.always_map = force;
        let x = &j["extensions"];
        let sg = &x["KHR_materials_pbrSpecularGlossiness"];
        let p = if sg.is_object() { sg } else { &j["pbrMetallicRoughness"] };

        // ---- colour and alpha
        let key = |a: &'static str, b: &'static str| if sg.is_object() { b } else { a };
        let f: [f32; 4] = nums(&p[key("baseColorFactor", "diffuseFactor")]).unwrap_or([1.0; 4]);
        let rgb = [f[0], f[1], f[2]];
        let (color, alpha, vc) = self.base(&mut g, &p[key("baseColorTexture", "diffuseTexture")], colors);
        let unlit = x["KHR_materials_unlit"].is_object();
        if unlit {
            for (k, v) in [("Metallic", 0.0), ("Roughness", 1.0), ("Specular IOR Level", 0.0)] {
                g.value(k, v);
            }
            g.color("Base Color", [0.0; 3]);
            g.value("Emission Strength", 1.0);
            let path = self.tinted(&mut g, "Emission Color", rgb, color, force);
            paths.push(("color", path));
            self.alpha(&mut g, j, alpha, f[3], vc.as_deref(), paths, force);
            g.mappings(paths);
            return self.finish(g, j);
        }
        let path = self.tinted(&mut g, "Base Color", rgb, color, force);
        paths.push(("color", path));
        self.alpha(&mut g, j, alpha, f[3], vc.as_deref(), paths, force);

        // ---- metal and roughness
        if sg.is_object() {
            self.specular_glossiness(&mut g, sg);
        }
        let default_metal = if i.is_some() { 1.0 } else { 0.0 };
        let mr = &p["metallicRoughnessTexture"];
        let (m, r) = (num(&p["metallicFactor"], default_metal), num(&p["roughnessFactor"], 1.0));
        if sg.is_object() {
        } else if !self.scaled(&mut g, "Metallic", m, mr, "Blue") {
            paths.push(("metallic", input_path(&g.shader, "Metallic")));
        }
        if sg.is_object() {
        } else if !self.scaled(&mut g, "Roughness", r, mr, "Green") {
            paths.push(("roughness", input_path(&g.shader, "Roughness")));
        }
        let ior = &x["KHR_materials_ior"];
        // 0 stands for "infinite": a perfect mirror at every angle
        g.value("IOR", match num(&ior["ior"], 1.5) {
            0.0 => 1000.0,
            v => v.max(1.0),
        });
        self.normal(&mut g, &j["normalTexture"], "Normal");

        // ---- specular
        let s = &x["KHR_materials_specular"];
        if s.is_object() {
            // "Specular IOR Level" is 0.5 for a plain surface
            self.scaled(&mut g, "Specular IOR Level", num(&s["specularFactor"], 1.0) * 0.5, &s["specularTexture"], "Alpha");
            let tex = self.texture(&s["specularColorTexture"], ColorSpace::Srgb);
            g.next_row();
            let tex = tex.map(|t| (g.image(&t, "Specular Tint"), "Color"));
            self.tinted(&mut g, "Specular Tint", nums(&s["specularColorFactor"]).unwrap_or([1.0; 3]), tex, false);
        }

        // ---- emission
        let e: [f32; 3] = nums(&j["emissiveFactor"]).unwrap_or([0.0; 3]);
        if e != [0.0; 3] || force {
            let strength = num(&x["KHR_materials_emissive_strength"]["emissiveStrength"], 1.0) * num(&x["VRMC_materials_hdr_emissiveMultiplier"]["emissiveMultiplier"], 1.0);
            let tex = self.texture(&j["emissiveTexture"], ColorSpace::Srgb);
            g.next_row();
            let tex = tex.map(|t| (g.image(&t, "Emission"), "Color"));
            let path = self.tinted(&mut g, "Emission Color", e, tex, force);
            paths.push(("emission", path));
            g.value("Emission Strength", strength);
            paths.push(("emission strength", input_path(&g.shader, "Emission Strength")));
        }

        // ---- layers and special materials
        let c = &x["KHR_materials_clearcoat"];
        if num(&c["clearcoatFactor"], 0.0) > 0.0 {
            self.scaled(&mut g, "Coat Weight", num(&c["clearcoatFactor"], 0.0), &c["clearcoatTexture"], "Red");
            self.scaled(&mut g, "Coat Roughness", num(&c["clearcoatRoughnessFactor"], 0.0), &c["clearcoatRoughnessTexture"], "Green");
            self.normal(&mut g, &c["clearcoatNormalTexture"], "Coat Normal");
        }
        let s = &x["KHR_materials_sheen"];
        let tint: [f32; 3] = nums(&s["sheenColorFactor"]).unwrap_or([0.0; 3]);
        if tint != [0.0; 3] {
            g.value("Sheen Weight", 1.0);
            let tex = self.texture(&s["sheenColorTexture"], ColorSpace::Srgb);
            g.next_row();
            let tex = tex.map(|t| (g.image(&t, "Sheen Tint"), "Color"));
            self.tinted(&mut g, "Sheen Tint", tint, tex, false);
            self.scaled(&mut g, "Sheen Roughness", num(&s["sheenRoughnessFactor"], 0.0), &s["sheenRoughnessTexture"], "Alpha");
        }
        let t = &x["KHR_materials_transmission"];
        if num(&t["transmissionFactor"], 0.0) > 0.0 {
            self.scaled(&mut g, "Transmission Weight", num(&t["transmissionFactor"], 0.0), &t["transmissionTexture"], "Red");
        }
        let v = &x["KHR_materials_volume"];
        let thickness = num(&v["thicknessFactor"], 0.0);
        let distance = num(&v["attenuationDistance"], f32::INFINITY);
        let dye: [f32; 3] = nums(&v["attenuationColor"]).unwrap_or([1.0; 3]);
        if thickness > 0.0 && distance.is_finite() && distance > 0.0 && !is_white(dye) {
            g.next_row();
            let n = g.add("ShaderNodeVolumeAbsorption", "", 10.0);
            // absorption per metre is density * (1 - colour); glTF gives the colour left after `distance`
            let absorb = dye.map(|c| -c.clamp(1e-4, 1.0).ln() / (distance * self.scale));
            let density = absorb.iter().fold(1e-6f32, |a, b| a.max(*b));
            g.set(&n, "Color", SocketValue::Color([1.0 - absorb[0] / density, 1.0 - absorb[1] / density, 1.0 - absorb[2] / density, 1.0]));
            g.set(&n, "Density", SocketValue::Float(density));
            let out = g.output();
            g.link(&(n, "Volume"), &out, "Volume");
        }
        let f = &x["KHR_materials_iridescence"];
        if num(&f["iridescenceFactor"], 0.0) > 0.0 {
            let (lo, hi) = (num(&f["iridescenceThicknessMinimum"], 100.0), num(&f["iridescenceThicknessMaximum"], 400.0));
            g.value("Thin Film IOR", num(&f["iridescenceIor"], 1.3).max(1.0));
            g.value("Thin Film Thickness", hi);
            if let Some(t) = self.texture(&f["iridescenceThicknessTexture"], ColorSpace::NonColor) {
                g.next_row();
                let i = g.image(&t, "Thin Film Thickness");
                let green = g.channel(&i, "Green");
                let n = g.add("ShaderNodeMapRange", "", -300.0);
                g.set(&n, "To Min", SocketValue::Float(lo));
                g.set(&n, "To Max", SocketValue::Float(hi));
                g.link(&green, &n, "Value");
                g.feed(&(n, "Result"), "Thin Film Thickness");
            }
        }
        let a = &x["KHR_materials_anisotropy"];
        if num(&a["anisotropyStrength"], 0.0) > 0.0 {
            self.scaled(&mut g, "Anisotropic", num(&a["anisotropyStrength"], 0.0), &a["anisotropyTexture"], "Blue");
            g.value("Anisotropic Rotation", (num(&a["anisotropyRotation"], 0.0) / std::f32::consts::TAU).rem_euclid(1.0));
            g.next_row();
            let n = g.add("ShaderNodeTangent", "", -300.0);
            g.prop(&n, "direction_type", "UV_MAP");
            g.feed(&(n, "Tangent"), "Tangent");
        }

        // ---- kept for other programs
        let ao = self.texture(&j["occlusionTexture"], ColorSpace::NonColor);
        if ao.is_some() || thickness > 0.0 {
            self.extras_group();
            g.next_row();
            let n = g.add("ShaderNodeGroup", EXTRAS_GROUP, 10.0);
            g.prop(&n, "node_tree", EXTRAS_GROUP);
            g.set(&n, "Occlusion", SocketValue::Float(1.0));
            g.set(&n, "Thickness", SocketValue::Float(thickness));
            if let Some(t) = self.texture(&v["thicknessTexture"], ColorSpace::NonColor).filter(|_| thickness > 0.0) {
                let i = g.image(&t, "Thickness");
                let green = g.channel(&i, "Green");
                let m = g.math("MULTIPLY", &green, thickness, "Thickness Factor");
                g.link(&m, &n, "Thickness");
            }
            if let Some(t) = ao {
                let i = g.image(&t, "Occlusion");
                let red = g.channel(&i, "Red");
                let s = num(&j["occlusionTexture"]["strength"], 1.0);
                if s == 1.0 {
                    g.link(&red, &n, "Occlusion");
                } else {
                    // 1 + strength * (picture - 1)
                    let m = g.math("MULTIPLY_ADD", &red, s, "Occlusion Strength");
                    g.set(&m.0, "Value_002", SocketValue::Float(1.0 - s));
                    g.link(&m, &n, "Occlusion");
                }
            }
        }
        g.mappings(paths);
        self.finish(g, j)
    }
    /// The older "specular and glossiness" description. Bright reflections mean metal there: such places
    /// take their colour from the specular picture.
    fn specular_glossiness(&mut self, g: &mut Graph, sg: &Value) {
        const METAL: [f32; 2] = [0.2, 0.5];
        let spec: [f32; 3] = nums(&sg["specularFactor"]).unwrap_or([1.0; 3]);
        let gloss = num(&sg["glossinessFactor"], 1.0);
        let brightest = spec.iter().fold(0.0f32, |a, b| a.max(*b));
        g.value("Roughness", 1.0 - gloss);
        let Some(t) = self.texture(&sg["specularGlossinessTexture"], ColorSpace::Srgb) else {
            let m = ((brightest - METAL[0]) / (METAL[1] - METAL[0])).clamp(0.0, 1.0);
            g.value("Metallic", m);
            if m > 0.0 {
                let n = g.over("Base Color", m);
                g.set(&n, "B", SocketValue::Color([spec[0], spec[1], spec[2], 1.0]));
            }
            return;
        };
        g.next_row();
        let i = g.image(&t, "Specular Glossiness");
        let rough = g.math("MULTIPLY_ADD", &(i.clone(), "Alpha"), -gloss, "1 - Glossiness");
        g.set(&rough.0, "Value_002", SocketValue::Float(1.0));
        g.feed(&rough, "Roughness");
        let mut color = (i, "Color");
        if !is_white(spec) {
            color = g.tint(&color, spec, "Specular Factor");
        }
        let max = g.add("ShaderNodeSeparateColor", "", -700.0);
        g.prop(&max, "mode", "HSV");
        g.link(&color, &max, "Color");
        let metal = g.add("ShaderNodeMapRange", "Metal?", -500.0);
        g.set(&metal, "From Min", SocketValue::Float(METAL[0]));
        g.set(&metal, "From Max", SocketValue::Float(METAL[1]));
        g.link(&(max, "Blue"), &metal, "Value");
        let metal = (metal, "Result");
        g.feed(&metal, "Metallic");
        let n = g.over("Base Color", 1.0);
        g.link(&metal, &n, "Factor");
        g.link(&color, &n, "B");
    }
    fn extras_group(&mut self) {
        extras_group(&mut self.out.doc);
    }
}
/// Make sure that the group [`EXTRAS_GROUP`] exists.
pub fn extras_group(doc: &mut Doc) -> &'static str {
    if !doc.node_groups.contains_key(EXTRAS_GROUP) {
        let float = |name: &str, d: f32| GroupSocket { name: name.into(), kind: SocketKind::Float, default: Some(SocketValue::Float(d)) };
        let mut tree = NodeTree::default();
        tree.add(Node::new("NodeGroupInput").unwrap());
        doc.node_groups.insert(EXTRAS_GROUP.into(), Arc::new(NodeGroup { node_tree: tree, inputs: vec![float("Occlusion", 1.0), float("Thickness", 0.0)], outputs: vec![] }));
    }
    EXTRAS_GROUP
}

/// glTF's offset, rotation, scale (origin top left) as Mapping node values (origin bottom left).
pub fn texture_transform(o: [f32; 2], r: f32, s: [f32; 2]) -> ([f32; 2], f32, [f32; 2]) {
    let (sin, cos) = r.sin_cos();
    ([o[0] + sin * s[1], 1.0 - o[1] - cos * s[1]], r, s)
}
/// The way back, for the exporter.
pub fn texture_transform_back(l: [f32; 2], r: f32, s: [f32; 2]) -> ([f32; 2], f32, [f32; 2]) {
    let (sin, cos) = r.sin_cos();
    ([l[0] - sin * s[1], 1.0 - l[1] - cos * s[1]], r, s)
}

fn image_of(texture: &Value) -> Option<usize> {
    let x = &texture["extensions"];
    // the plain picture next to a GPU-compressed one has not been compressed twice
    index(&x["EXT_texture_webp"]["source"]).or(index(&texture["source"])).or(index(&x["KHR_texture_basisu"]["source"])).or(index(&x["EXT_texture_avif"]["source"])).or(index(&x["MSFT_texture_dds"]["source"]))
}
fn describe(j: &Value, i: usize) -> String {
    let n = [str_of(&j["name"]), str_of(&j["uri"])].into_iter().find(|n| !n.is_empty() && !n.starts_with("data:")).unwrap_or("");
    if n.is_empty() { i.to_string() } else { format!("\"{}\"", shorten(n)) }
}

/// The encoded picture, as PNG when nothing else in Genga could read the original.
fn picture(f: &File, j: &Value) -> Result<Vec<u8>> {
    let bytes = match (str_of(&j["uri"]), index(&j["bufferView"])) {
        ("", Some(v)) => {
            let b = f.view(v)?.0;
            f.spend(b.len())?;
            b.to_vec()
        }
        ("", None) => return Err(Error::invalid("it has no data")),
        (u, _) => f.uri(u)?,
    };
    match image_kind(&bytes) {
        Some("ktx2") => guarded("the KTX2 picture", || ktx2(&bytes)),
        Some("png" | "jpg" | "webp" | "gif" | "bmp" | "hdr" | "exr") => {
            let size = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
            match size {
                Some((w, h)) if w > 0 && h > 0 => Ok(bytes),
                _ => Err(Error::invalid("the picture is damaged")),
            }
        }
        Some(k) => Err(Error::unsupported(format!("{} pictures", k.to_uppercase()))),
        None if bytes.windows(4).take(32).any(|w| w == b"avif") => Err(Error::unsupported("AVIF pictures")),
        None => Err(Error::invalid("it is not a picture")),
    }
}
fn ktx2(b: &[u8]) -> Result<Vec<u8>, String> {
    use basisu::{DecodeFlags, TargetFormat, Transcoder};
    let t = Transcoder::new(b).map_err(|e| format!("{e:?}"))?;
    let (w, h) = t.base_dimensions();
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("impossible size {w} x {h}"));
    }
    let px = t.transcode(0, TargetFormat::Rgba32, DecodeFlags::NONE).map_err(|e| format!("{e:?}"))?;
    let img = image::RgbaImage::from_raw(w, h, px).ok_or("too little data")?;
    Ok(png(&if t.has_alpha() { img.into() } else { image::DynamicImage::ImageRgb8(image::DynamicImage::from(img).to_rgb8()) }))
}
pub fn png(i: &image::DynamicImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    i.write_with_encoder(image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Adaptive)).expect("writing to memory");
    out.into_inner()
}
