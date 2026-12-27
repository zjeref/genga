//! VRM 0.x and 1.0: what makes a glTF file an anime character. Human bones, expressions, spring
//! bones, constraints, look-at, licence, and MToon as the Anime Toon shader. Also VRMA motion files.

use super::{material::Paths, *};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Version {
    V0,
    V1,
    /// VRMC_vrm_animation: a skeleton with human bones and motion, no body
    Motion,
}

pub fn version(j: &Value) -> Option<Version> {
    let e = &j["extensions"];
    [("VRMC_vrm", Version::V1), ("VRM", Version::V0), ("VRMC_vrm_animation", Version::Motion)].into_iter().find(|(k, _)| e[*k].is_object()).map(|v| v.1)
}
fn root(j: &Value, v: Version) -> &Value {
    &j["extensions"][match v {
        Version::V0 => "VRM",
        Version::V1 => "VRMC_vrm",
        Version::Motion => "VRMC_vrm_animation",
    }]
}
pub fn title(j: &Value) -> Option<String> {
    let e = &j["extensions"];
    [&e["VRMC_vrm"]["meta"]["name"], &e["VRM"]["meta"]["title"]].into_iter().map(str_of).find(|t| !t.trim().is_empty()).map(clean_name)
}

/// Standard bone -> node.
pub fn human_nodes(j: &Value, v: Version) -> IndexMap<String, usize> {
    let h = &root(j, v)["humanoid"]["humanBones"];
    let raw: Vec<(String, Option<usize>)> = if v == Version::V0 {
        list(h).iter().map(|b| {
            // 0.x counts the thumb from the first visible joint
            let name = str_of(&b["bone"]).replace("ThumbProximal", "ThumbMetacarpal").replace("ThumbIntermediate", "ThumbProximal");
            (name, index(&b["node"]))
        }).collect()
    } else {
        h.as_object().into_iter().flatten().map(|(k, b)| (k.clone(), index(&b["node"]))).collect()
    };
    let count = list(&j["nodes"]).len();
    HUMAN_BONES.iter().filter_map(|b| Some((b.to_string(), raw.iter().find(|r| r.0 == *b)?.1.filter(|n| *n < count)?))).collect()
}

/// Nodes that have to be bones, whatever the skins say.
pub fn named_nodes(j: &Value, v: Version) -> Vec<usize> {
    let mut out: Vec<usize> = human_nodes(j, v).into_values().collect();
    let count = list(&j["nodes"]).len();
    match v {
        Version::V0 => {
            let s = &root(j, v)["secondaryAnimation"];
            out.extend(list(&s["boneGroups"]).iter().flat_map(|g| list(&g["bones"])).filter_map(index));
            out.extend(list(&s["colliderGroups"]).iter().filter_map(|g| index(&g["node"])));
        }
        Version::V1 => {
            let s = &j["extensions"]["VRMC_springBone"];
            out.extend(list(&s["springs"]).iter().flat_map(|g| list(&g["joints"])).filter_map(|n| index(&n["node"])));
            out.extend(list(&s["colliders"]).iter().filter_map(|c| index(&c["node"])));
            for (i, n) in list(&j["nodes"]).iter().enumerate() {
                let c = &n["extensions"]["VRMC_node_constraint"]["constraint"];
                if let Some((_, c)) = c.as_object().and_then(|c| c.iter().next()).filter(|_| n["mesh"].is_null()) {
                    out.push(i);
                    out.extend(index(&c["source"]));
                }
            }
        }
        Version::Motion => {}
    }
    out.retain(|n| *n < count);
    out
}

/// The axis of its node that an aim or roll constraint is about.
pub fn constraint_axis(what: &str, c: &Value) -> Option<Vec3> {
    Some(match (what, str_of(&c["aimAxis"]), str_of(&c["rollAxis"])) {
        ("aim", "PositiveX", _) | ("roll", _, "X") => Vec3::X,
        ("aim", "NegativeX", _) => Vec3::NEG_X,
        ("aim", "PositiveY", _) | ("roll", _, "Y") => Vec3::Y,
        ("aim", "NegativeY", _) => Vec3::NEG_Y,
        ("aim", "NegativeZ", _) => Vec3::NEG_Z,
        ("aim" | "roll", ..) => Vec3::Z,
        _ => return None,
    })
}

/// Node -> expression, for the nodes of a motion file whose movement means a face.
pub fn expression_nodes(j: &Value) -> HashMap<usize, String> {
    let e = &j["extensions"]["VRMC_vrm_animation"]["expressions"];
    ["preset", "custom"].iter().flat_map(|k| e[*k].as_object().into_iter().flatten()).filter_map(|(k, v)| Some((index(&v["node"])?, clean_name(k)))).collect()
}

/// Materials that expressions change.
pub fn changed_materials(j: &Value, v: Version) -> Vec<usize> {
    if v == Version::V0 {
        let names: Vec<&str> = list(&j["materials"]).iter().map(|m| str_of(&m["name"])).collect();
        let groups = list(&root(j, v)["blendShapeMaster"]["blendShapeGroups"]);
        return groups.iter().flat_map(|g| list(&g["materialValues"])).flat_map(|m| names.iter().enumerate().filter(|n| *n.1 == str_of(&m["materialName"])).map(|n| n.0)).collect();
    }
    expressions_v1(j).flat_map(|(_, e)| ["materialColorBinds", "textureTransformBinds"].iter().flat_map(|k| list(&e[*k]))).filter_map(|b| index(&b["material"])).collect()
}
fn expressions_v1(j: &Value) -> impl Iterator<Item = (&String, &Value)> {
    let e = &j["extensions"]["VRMC_vrm"]["expressions"];
    ["preset", "custom"].into_iter().flat_map(|k| e[k].as_object().into_iter().flatten())
}

/// 0.x preset and other usual names -> [`EXPRESSIONS`].
fn standard_expression(name: &str) -> Option<&'static str> {
    let n: String = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    let n = match &*n {
        "joy" => "happy",
        "sorrow" => "sad",
        "fun" => "relaxed",
        "a" => "aa",
        "i" => "ih",
        "u" => "ou",
        "e" => "ee",
        "o" => "oh",
        "blinkl" => "blinkleft",
        "blinkr" => "blinkright",
        "surprise" => "surprised",
        o => o,
    };
    EXPRESSIONS.iter().copied().find(|e| e.eq_ignore_ascii_case(n))
}

/// MToon 0.x and 1.0 in one form. Colours are linear.
struct Toon {
    color: [f32; 4],
    color_tex: Value,
    shade: [f32; 3],
    shade_tex: Value,
    /// light angle (as N.L) at which light turns into shade, and how wide the change is
    shift: f32,
    soft: f32,
    shift_tex: Value,
    normal: Value,
    emission: [f32; 3],
    emission_tex: Value,
    rim: [f32; 3],
    rim_tex: Value,
    rim_power: f32,
    rim_lift: f32,
    matcap: [f32; 3],
    matcap_tex: Value,
    /// as a factor of the scene's line thickness
    outline: f32,
    outline_tex: Value,
    outline_channel: &'static str,
    outline_color: [f32; 3],
    outline_mix: f32,
    /// units and radians per second, origin bottom left
    scroll: [f32; 3],
    /// alphaMode, alphaCutoff, doubleSided
    alpha: Value,
    queue: i32,
}

/// A line of the scene's usual thickness (2 pixels at 1080p) is about this wide on a character that
/// fills the picture from head to chest.
pub const LINE_METRES: f32 = 0.0008;

/// Settings of Anime Toon that MToon lacks. Genga's files keep them next to it.
pub const ONLY_GENGA: &[&str] = &["Deep Shade Color", "Deep Shade Amount", "Shadow Strength", "Highlight Color", "Highlight Size", "Highlight Softness", "Highlight Stretch", "Rim Pixels", "Rim Direction", "See Through", "Auto Shade", "Simple Shadows", "Ambient"];

/// MToon's rim is (1 - N.V + lift)^power; Anime Toon wants the width of the band and how soft it
/// ends.
fn rim_band(power: f32, lift: f32) -> (f32, f32) {
    let at = |v: f32| v.powf(1.0 / power.max(0.05)) - lift;
    ((1.0 - at(0.5)).clamp(0.0, 1.0), ((at(0.9) - at(0.1)) * 0.6).clamp(0.0, 1.0))
}
/// The way back: (power, lift).
pub fn rim_curve(width: f32, softness: f32) -> (f32, f32) {
    // the softness grows with 1 / power up to about 1.4
    let (mut lo, mut hi) = (0.01f32, 1.4f32);
    for _ in 0..30 {
        let x = (lo + hi) * 0.5;
        if (0.9f32.powf(x) - 0.1f32.powf(x)) * 0.6 < softness { lo = x } else { hi = x }
    }
    (1.0 / lo, 0.5f32.powf(lo) - (1.0 - width))
}

impl Import<'_> {
    pub fn toon_material(&mut self, i: usize, j: &Value, paths: &mut Paths) -> Option<Material> {
        if !self.o.toon {
            return None;
        }
        let v1 = &j["extensions"]["VRMC_materials_mtoon"];
        let t = if v1.is_object() {
            toon_v1(j, v1)
        } else {
            let p = &self.f.json["extensions"]["VRM"]["materialProperties"][i];
            match str_of(&p["shader"]) {
                "VRM/MToon" => toon_v0(p),
                _ => return None,
            }
        };
        let mut m = self.toon(i, t, paths);
        for (k, v) in j["extras"]["genga_toon"].as_object().into_iter().flatten().filter(|(k, _)| ONLY_GENGA.contains(&&***k)) {
            let _ = m.node_tree.nodes.get_mut("Anime Toon").map(|n| n.set_input(k, v));
        }
        Some(m)
    }

    fn toon(&mut self, i: usize, t: Toon, paths: &mut Paths) -> Material {
        let force = self.animated_materials.contains(&i);
        let mut g = Graph::toon();
        g.always_map = force;
        let tex = |me: &mut Self, g: &mut Graph, v: &Value, label: &str, cs: ColorSpace| -> Option<String> {
            let mut t2 = me.texture(v, cs)?;
            t2.scroll = t.scroll;
            Some(g.image(&t2, label))
        };
        // ---- lit colour
        let picture = tex(self, &mut g, &t.color_tex, "Color", ColorSpace::Srgb);
        let mut base = picture.clone().map(|p| (p, "Color"));
        let rgb = [t.color[0], t.color[1], t.color[2]];
        let path = self.tinted(&mut g, "Color", rgb, base.clone(), force);
        paths.push(("color", path));
        self.alpha(&mut g, &t.alpha, picture.map(|p| (p, "Alpha")), t.color[3], None, paths, force);
        // ---- shade
        g.next_row();
        let shade = tex(self, &mut g, &t.shade_tex, "Shade Color", ColorSpace::Srgb).map(|p| (p, "Color"));
        let path = self.tinted(&mut g, "Shade Color", t.shade, shade, force);
        paths.push(("shade", path));
        g.value("Shade Shift", t.shift.clamp(-1.0, 1.0));
        g.value("Shade Softness", t.soft.clamp(0.0, 1.0));
        g.next_row();
        if let Some(p) = tex(self, &mut g, &t.shift_tex, "Shade Shift", ColorSpace::NonColor) {
            let red = g.channel(&p, "Red");
            let m = g.math("MULTIPLY_ADD", &red, num(&t.shift_tex["scale"], 1.0), "Shade Shift");
            g.set(&m.0, "Value_002", SocketValue::Float(t.shift));
            g.feed(&m, "Shade Shift");
        }
        self.normal(&mut g, &t.normal, "Normal");
        // ---- light of its own
        g.next_row();
        let glow = tex(self, &mut g, &t.emission_tex, "Emission", ColorSpace::Srgb).map(|p| (p, "Color")).filter(|_| t.emission != [0.0; 3] || force);
        let path = self.tinted(&mut g, "Emission Color", t.emission, glow, force);
        paths.push(("emission", path));
        // ---- rim: MToon's (1 - N.V + lift)^power, as a band around its half-way point
        g.next_row();
        let rim = tex(self, &mut g, &t.rim_tex, "Rim Color", ColorSpace::Srgb).map(|p| (p, "Color")).filter(|_| t.rim != [0.0; 3] || force);
        let path = self.tinted(&mut g, "Rim Color", t.rim, rim, force);
        paths.push(("rim", path));
        let (width, softness) = rim_band(t.rim_power, t.rim_lift);
        g.value("Rim Width", width);
        g.value("Rim Softness", softness);
        // ---- matcap: a picture looked up by where the surface faces, seen from the camera
        if let Some(mut m) = self.texture(&t.matcap_tex, ColorSpace::Srgb).filter(|_| t.matcap != [0.0; 3] || force) {
            m.transform = None;
            m.uv = String::new();
            m.extension = "EXTEND";
            g.next_row();
            let n = g.add("ShaderNodeTexImage", "Matcap", -900.0);
            g.prop(&n, "image", m.image);
            g.prop(&n, "extension", "EXTEND");
            let normal = g.add("ShaderNodeNewGeometry", "", -1500.0);
            let turn = g.add("ShaderNodeVectorTransform", "", -1300.0);
            g.prop(&turn, "vector_type", "NORMAL");
            g.prop(&turn, "convert_from", "WORLD");
            g.prop(&turn, "convert_to", "CAMERA");
            g.link(&(normal, "Normal"), &turn, "Vector");
            // a Vector Math node, not a Mapping node: expressions must not move this
            let place = g.add("ShaderNodeVectorMath", "", -1100.0);
            g.prop(&place, "operation", "MULTIPLY_ADD");
            g.set(&place, "Vector_001", SocketValue::Vector([0.495; 3]));
            g.set(&place, "Vector_002", SocketValue::Vector([0.5; 3]));
            g.link(&(turn, "Vector"), &place, "Vector");
            g.link(&(place, "Vector"), &n, "Vector");
            let path = self.tinted(&mut g, "Matcap", t.matcap, Some((n, "Color")), force);
            paths.push(("matcap", path));
        }
        // ---- line
        g.value("Outline Width", t.outline.clamp(0.0, 10.0));
        if t.outline > 0.0 {
            g.next_row();
            if let Some(p) = tex(self, &mut g, &t.outline_tex, "Outline Width", ColorSpace::NonColor) {
                let c = g.channel(&p, t.outline_channel);
                let c = g.times(c, t.outline.clamp(0.0, 10.0), "Outline Width");
                g.feed(&c, "Outline Width");
            }
            // a "mixed" line is a darker version of the surface it runs around
            let tinted = t.outline_mix > 0.5;
            let color = if tinted { [0, 1, 2].map(|k| t.outline_color[k] * rgb[k]) } else { t.outline_color };
            let path = self.tinted(&mut g, "Outline Color", color, base.take().filter(|_| tinted), force);
            paths.push(("outline", path));
        }
        g.mappings(paths);
        Material { node_tree: g.tree, use_backface_culling: !flag(&t.alpha["doubleSided"]), pass_index: t.queue, ..Default::default() }
    }
}

fn toon_v1(j: &Value, m: &Value) -> Toon {
    let p = &j["pbrMetallicRoughness"];
    let rgb = |k: &str, d: f32| nums(&m[k]).unwrap_or([d; 3]);
    let width = num(&m["outlineWidthFactor"], 0.0);
    let strength = num(&j["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"], 1.0);
    let toony = num(&m["shadingToonyFactor"], 0.9);
    Toon {
        color: nums(&p["baseColorFactor"]).unwrap_or([1.0; 4]),
        color_tex: p["baseColorTexture"].clone(),
        shade: rgb("shadeColorFactor", 0.0),
        shade_tex: m["shadeMultiplyTexture"].clone(),
        shift: num(&m["shadingShiftFactor"], 0.0),
        soft: 1.0 - toony,
        shift_tex: m["shadingShiftTexture"].clone(),
        normal: j["normalTexture"].clone(),
        emission: nums(&j["emissiveFactor"]).unwrap_or([0.0; 3]).map(|c| c * strength),
        emission_tex: j["emissiveTexture"].clone(),
        rim: rgb("parametricRimColorFactor", 0.0),
        rim_tex: m["rimMultiplyTexture"].clone(),
        rim_power: num(&m["parametricRimFresnelPowerFactor"], 5.0),
        rim_lift: num(&m["parametricRimLiftFactor"], 0.0),
        matcap: rgb("matcapFactor", 1.0),
        matcap_tex: m["matcapTexture"].clone(),
        outline: match str_of(&m["outlineWidthMode"]) {
            "worldCoordinates" => width / LINE_METRES,
            // part of the picture's height
            "screenCoordinates" => width * 1080.0 / 2.0,
            _ => 0.0,
        },
        outline_tex: m["outlineWidthMultiplyTexture"].clone(),
        outline_channel: "Green",
        outline_color: rgb("outlineColorFactor", 0.0),
        outline_mix: num(&m["outlineLightingMixFactor"], 1.0),
        scroll: [num(&m["uvAnimationScrollXSpeedFactor"], 0.0), -num(&m["uvAnimationScrollYSpeedFactor"], 0.0), num(&m["uvAnimationRotationSpeedFactor"], 0.0)],
        alpha: json!({"alphaMode": j["alphaMode"], "alphaCutoff": j["alphaCutoff"], "doubleSided": j["doubleSided"]}),
        queue: num(&m["renderQueueOffsetNumber"], 0.0) as i32,
    }
}

fn toon_v0(p: &Value) -> Toon {
    let f = |k: &str, d: f32| num(&p["floatProperties"][k], d);
    let v = |k: &str, d: [f32; 4]| nums::<4>(&p["vectorProperties"][k]).unwrap_or(d);
    let linear = |k: &str, d: [f32; 4]| {
        let c = v(k, d);
        [color::srgb_to_linear(c[0].max(0.0)), color::srgb_to_linear(c[1].max(0.0)), color::srgb_to_linear(c[2].max(0.0))]
    };
    let [ox, oy, sx, sy] = v("_MainTex", [0.0, 0.0, 1.0, 1.0]);
    let tex = |k: &str| match index(&p["textureProperties"][k]) {
        Some(i) => json!({"index": i, "extensions": {"KHR_texture_transform": {"offset": [ox, 1.0 - oy - sy], "scale": [sx, sy]}}}),
        None => Value::Null,
    };
    let mut normal = tex("_BumpMap");
    if normal.is_object() {
        normal["scale"] = json!(f("_BumpScale", 1.0));
    }
    let (shift, toony) = (f("_ShadeShift", 0.0), f("_ShadeToony", 0.9));
    let full = lerp(1.0, shift, toony);
    let e = v("_EmissionColor", [0.0; 4]);
    let width = f("_OutlineWidth", 0.0);
    let main = v("_Color", [1.0; 4]);
    let [r, g, b] = linear("_Color", [1.0; 4]);
    Toon {
        color: [r, g, b, main[3].clamp(0.0, 1.0)],
        color_tex: tex("_MainTex"),
        shade: linear("_ShadeColor", [0.97, 0.81, 0.86, 1.0]),
        shade_tex: tex("_ShadeTexture"),
        shift: -(full + shift) / 2.0,
        soft: (full - shift) / 2.0,
        shift_tex: Value::Null,
        normal,
        emission: [e[0], e[1], e[2]],
        emission_tex: tex("_EmissionMap"),
        rim: linear("_RimColor", [0.0; 4]),
        rim_tex: tex("_RimTexture"),
        rim_power: f("_RimFresnelPower", 1.0),
        rim_lift: f("_RimLift", 0.0),
        matcap: [1.0; 3],
        matcap_tex: index(&p["textureProperties"]["_SphereAdd"]).map_or(Value::Null, |i| json!({ "index": i })),
        // centimetres; the screen mode counts in hundredths of half the picture's height
        outline: match f("_OutlineWidthMode", 0.0) as i32 {
            1 => width * 0.01 / LINE_METRES,
            2 => width * 0.01 * 540.0 / 2.0,
            _ => 0.0,
        },
        outline_tex: tex("_OutlineWidthTexture"),
        outline_channel: "Red",
        outline_color: linear("_OutlineColor", [0.0, 0.0, 0.0, 1.0]),
        outline_mix: if f("_OutlineColorMode", 0.0) as i32 == 1 { f("_OutlineLightingMix", 1.0) } else { 0.0 },
        scroll: [f("_UvAnimScrollX", 0.0), f("_UvAnimScrollY", 0.0), f("_UvAnimRotation", 0.0) * std::f32::consts::TAU],
        alpha: json!({
            "alphaMode": match f("_BlendMode", 0.0) as i32 { 1 => "MASK", 2 | 3 => "BLEND", _ => "OPAQUE" },
            "alphaCutoff": f("_Cutoff", 0.5),
            "doubleSided": f("_CullMode", 2.0) as i32 != 2,
        }),
        queue: num(&p["renderQueue"], 0.0).max(0.0) as i32,
    }
}

// ---------------------------------------------------------------- the character
impl Import<'_> {
    /// Everything about a VRM that is not a mesh, a bone or a material.
    pub fn build_character(&mut self) {
        let v = self.vrm.unwrap();
        let f = self.f;
        let j = &f.json;
        let Some(s) = self.skeletons.first() else {
            self.warn("the character has no human bones; it was imported as plain objects".into());
            return;
        };
        let (object, data) = (s.object.clone(), s.data.clone());
        let mut a = (**self.out.doc.armature(&data).expect("made with the skeleton")).clone();
        a.humanoid = human_nodes(j, v).into_iter().filter_map(|(b, n)| Some((b, self.bone(n)?.1.name.clone()))).collect();
        let mut props = serde_json::Map::new();
        match v {
            Version::V0 => {
                a.expressions = self.expressions_v0(root(j, v));
                a.springs = self.springs_v0(&root(j, v)["secondaryAnimation"]);
                props.insert("look_at".into(), self.look_at_v0(&root(j, v)["firstPerson"], &a));
            }
            Version::V1 => {
                a.expressions = self.expressions_v1(j);
                a.springs = self.springs_v1(&j["extensions"]["VRMC_springBone"]);
                props.insert("look_at".into(), self.look_at_v1(&root(j, v)["lookAt"]));
            }
            Version::Motion => {
                let named = expression_nodes(j);
                a.expressions = EXPRESSIONS.iter().map(|e| e.to_string()).filter(|e| named.values().any(|n| n == e)).map(|e| (e, Expression::default())).collect();
                named.values().for_each(|n| { a.expressions.entry(n.clone()).or_default(); });
            }
        }
        // the usual names first, in the usual order
        a.expressions.sort_by_cached_key(|k, _| EXPRESSIONS.iter().position(|e| e == k).unwrap_or(EXPRESSIONS.len()));
        if v == Version::V1 {
            self.constraints(&object);
        }
        if v != Version::Motion {
            let missing: Vec<&str> = ["hips", "spine", "head", "leftUpperArm", "leftLowerArm", "leftHand", "rightUpperArm", "rightLowerArm", "rightHand", "leftUpperLeg", "leftLowerLeg", "leftFoot", "rightUpperLeg", "rightLowerLeg", "rightFoot"].into_iter().filter(|b| !a.humanoid.contains_key(*b)).collect();
            if !missing.is_empty() {
                self.warn(format!("the character lacks these human bones: {}; poses and motions will not reach them", missing.join(", ")));
            }
            self.meta(root(j, v), v, &mut props);
        }
        *self.out.doc.armature_mut(&data).unwrap() = a;
        if let Ok(o) = self.out.doc.object_mut(&object) {
            if !props.is_empty() {
                o.props.insert("vrm".into(), Value::Object(props));
            }
        }
    }

    /// Author, licence and permissions: into the object (they travel with the scene) and the result.
    fn meta(&mut self, r: &Value, v: Version, props: &mut serde_json::Map<String, Value>) {
        let m = &r["meta"];
        let text = |k: &str| Some(str_of(&m[k])).filter(|s| !s.trim().is_empty()).map(|s| json!(s));
        let mut info = serde_json::Map::new();
        info.insert("vrm_version".into(), json!(if v == Version::V0 { "0.x" } else { "1.0" }));
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                info.insert(k.into(), v);
            }
        };
        let mut allowed = serde_json::Map::new();
        if v == Version::V0 {
            put("title", text("title"));
            put("authors", text("author"));
            put("license", text("licenseName"));
            put("license_url", text("otherLicenseUrl"));
            put("permission_url", text("otherPermissionUrl"));
            for (k, f) in [("use_by", "allowedUserName"), ("violence", "violentUssageName"), ("sexual", "sexualUssageName"), ("commercial", "commercialUssageName")] {
                allowed.extend(text(f).map(|t| (k.to_string(), t)));
            }
        } else {
            put("title", text("name"));
            let all: Vec<&str> = list(&m["authors"]).iter().map(str_of).collect();
            put("authors", (!all.is_empty()).then(|| json!(all.join(", "))));
            put("copyright", text("copyrightInformation"));
            put("license_url", text("licenseUrl").or(text("otherLicenseUrl")));
            for (k, f) in [("use_by", "avatarPermission"), ("commercial", "commercialUsage"), ("credit", "creditNotation"), ("modification", "modification"), ("redistribution", "allowRedistribution"), ("violence", "allowExcessivelyViolentUsage"), ("sexual", "allowExcessivelySexualUsage"), ("political_or_religious", "allowPoliticalOrReligiousUsage"), ("antisocial_or_hate", "allowAntisocialOrHateUsage")] {
                allowed.extend(m.get(f).filter(|v| v.is_string() || v.is_boolean()).map(|v| (k.to_string(), v.clone())));
            }
        }
        put("allowed", (!allowed.is_empty()).then(|| Value::Object(allowed)));
        self.out.info.extend(info.clone());
        props.extend(info);
        let raw: serde_json::Map<String, Value> = m.as_object().into_iter().flatten().filter(|(k, v)| !matches!(&***k, "texture" | "thumbnailImage") && v.to_string().len() < 8192).map(|(k, v)| (k.clone(), v.clone())).collect();
        props.insert("meta".into(), Value::Object(raw));
    }

    // ---------------------------------------------------------------- expressions
    fn shape_binds(&self, objects: &[String], key: Option<usize>, weight: f32, out: &mut Vec<ShapeBind>) {
        let Some(key) = key else { return };
        for o in objects {
            if let Some(k) = self.out.doc.mesh_of(o).ok().and_then(|m| m.shape_keys.get(key + 1)) {
                if !out.iter().any(|b| b.object == *o && b.shape_key == k.name) {
                    out.push(ShapeBind { object: o.clone(), shape_key: k.name.clone(), weight });
                }
            }
        }
    }
    fn color_bind(&self, material: usize, what: &'static str, c: [f32; 4], out: &mut Vec<MaterialBind>) {
        let add = |what: &'static str, value: Vec<f32>, out: &mut Vec<MaterialBind>| {
            for (m, path) in self.material_paths.get(&(material, what)).into_iter().flatten() {
                out.push(MaterialBind { material: m.clone(), path: path.clone(), value: value.clone() });
            }
        };
        add(what, vec![c[0], c[1], c[2], 1.0], out);
        if what == "color" {
            add("alpha", vec![c[3]], out);
        }
    }
    /// `location` and `scale` are Mapping node values.
    fn uv_bind(&self, material: usize, location: [Option<f32>; 2], scale: [Option<f32>; 2], out: &mut Vec<MaterialBind>) {
        for (m, path) in self.material_paths.get(&(material, "uv")).into_iter().flatten() {
            let Some(n) = path.split('"').nth(1).and_then(|n| self.out.doc.material(m).ok()?.node_tree.nodes.get(n)) else { continue };
            for (input, to) in [("Location", location), ("Scale", scale)] {
                let now = n.inputs[input].as_vec3();
                let value = [to[0].unwrap_or(now.x), to[1].unwrap_or(now.y), now.z];
                if Vec3::from(value) != now {
                    out.push(MaterialBind { material: m.clone(), path: format!("{path}.inputs[\"{input}\"].default_value"), value: value.to_vec() });
                }
            }
        }
    }

    fn expressions_v0(&mut self, r: &Value) -> IndexMap<String, Expression> {
        let mut out: IndexMap<String, Expression> = IndexMap::new();
        let names: Vec<&str> = list(&self.f.json["materials"]).iter().map(|m| str_of(&m["name"])).collect();
        for g in list(&r["blendShapeMaster"]["blendShapeGroups"]) {
            let (name, preset) = (str_of(&g["name"]), str_of(&g["presetName"]));
            let known = standard_expression(preset).or_else(|| standard_expression(name)).filter(|k| !out.contains_key(*k));
            let key = known.map_or_else(|| clean_name(if name.is_empty() { preset } else { name }), str::to_string);
            let mut e = Expression { is_binary: flag(&g["isBinary"]), ..Default::default() };
            for b in list(&g["binds"]) {
                let Some(mesh) = index(&b["mesh"]) else { continue };
                let objects: Vec<String> = self.nodes.iter().filter(|n| n.mesh == Some(mesh)).flat_map(|n| n.shows.clone()).collect();
                self.shape_binds(&objects, index(&b["index"]), num(&b["weight"], 100.0) / 100.0, &mut e.shape_keys);
            }
            for m in list(&g["materialValues"]) {
                let v = &m["targetValue"];
                let c: [f32; 4] = nums(v).unwrap_or([1.0; 4]);
                let gamma = [color::srgb_to_linear(c[0].max(0.0)), color::srgb_to_linear(c[1].max(0.0)), color::srgb_to_linear(c[2].max(0.0)), c[3]];
                for i in names.iter().enumerate().filter(|n| *n.1 == str_of(&m["materialName"])).map(|n| n.0).collect::<Vec<_>>() {
                    match str_of(&m["propertyName"]) {
                        "_Color" => self.color_bind(i, "color", gamma, &mut e.materials),
                        "_ShadeColor" => self.color_bind(i, "shade", gamma, &mut e.materials),
                        "_RimColor" => self.color_bind(i, "rim", gamma, &mut e.materials),
                        "_OutlineColor" => self.color_bind(i, "outline", gamma, &mut e.materials),
                        "_EmissionColor" => self.color_bind(i, "emission", c, &mut e.materials),
                        // scale x, scale y, offset x, offset y
                        "_MainTex_ST" => self.uv_bind(i, [Some(c[2]), Some(c[3])], [Some(c[0]), Some(c[1])], &mut e.materials),
                        "_MainTex_ST_S" => self.uv_bind(i, [Some(c[2]), None], [Some(c[0]), None], &mut e.materials),
                        "_MainTex_ST_T" => self.uv_bind(i, [None, Some(c[3])], [None, Some(c[1])], &mut e.materials),
                        p => self.warn(format!("expression \"{key}\" changes the material setting {}, which Genga does not have", shorten(p))),
                    }
                }
            }
            out.insert(unique_name(&key, |n| out.contains_key(n)), e);
        }
        out
    }

    fn expressions_v1(&mut self, j: &Value) -> IndexMap<String, Expression> {
        let mut out: IndexMap<String, Expression> = IndexMap::new();
        for (name, x) in expressions_v1(j) {
            let over = |k: &str| match str_of(&x[k]) {
                "block" => ExpressionOverride::Block,
                "blend" => ExpressionOverride::Blend,
                _ => ExpressionOverride::None,
            };
            let mut e = Expression { is_binary: flag(&x["isBinary"]), override_blink: over("overrideBlink"), override_look_at: over("overrideLookAt"), override_mouth: over("overrideMouth"), ..Default::default() };
            for b in list(&x["morphTargetBinds"]) {
                let Some(n) = index(&b["node"]).and_then(|n| self.nodes.get(n)) else { continue };
                self.shape_binds(&n.shows.clone(), index(&b["index"]), num(&b["weight"], 1.0), &mut e.shape_keys);
            }
            for b in list(&x["materialColorBinds"]) {
                let Some(i) = index(&b["material"]) else { continue };
                let what = match str_of(&b["type"]) {
                    "color" => "color",
                    "emissionColor" => "emission",
                    "shadeColor" => "shade",
                    "matcapColor" => "matcap",
                    "rimColor" => "rim",
                    "outlineColor" => "outline",
                    _ => continue,
                };
                self.color_bind(i, what, nums(&b["targetValue"]).unwrap_or([1.0; 4]), &mut e.materials);
            }
            for b in list(&x["textureTransformBinds"]) {
                let Some(i) = index(&b["material"]) else { continue };
                let (l, _, s) = material::texture_transform(nums(&b["offset"]).unwrap_or([0.0; 2]), 0.0, nums(&b["scale"]).unwrap_or([1.0; 2]));
                self.uv_bind(i, l.map(Some), s.map(Some), &mut e.materials);
            }
            let key = standard_expression(name).filter(|k| !out.contains_key(*k)).map_or_else(|| clean_name(name), str::to_string);
            out.insert(unique_name(&key, |n| out.contains_key(n)), e);
        }
        out
    }

    // ---------------------------------------------------------------- springs
    fn collider(&self, node: usize, offset: Vec3, tail: Vec3, radius: f32) -> Option<SpringCollider> {
        let (_, b) = self.bone(node)?;
        let to_bone = b.turn.inverse();
        Some(SpringCollider { bone: b.name.clone(), offset: to_bone.transform_point3(offset), tail: to_bone.transform_point3(tail), radius: radius.max(0.0) * self.scale })
    }
    fn springs_v0(&mut self, s: &Value) -> Vec<SpringChain> {
        // 0.x wrote these vectors with Unity's z axis
        let unity = |v: &Value| vec3(num(&v["x"], 0.0), num(&v["y"], 0.0), -num(&v["z"], 0.0));
        let groups: Vec<Vec<SpringCollider>> = list(&s["colliderGroups"]).iter().map(|g| {
            let node = index(&g["node"]);
            list(&g["colliders"]).iter().filter_map(|c| {
                let o = unity(&c["offset"]);
                self.collider(node?, o, o, num(&c["radius"], 0.0))
            }).collect()
        }).collect();
        let mut out: Vec<SpringChain> = vec![];
        for g in list(&s["boneGroups"]) {
            let base = SpringChain {
                stiffness: num(&g["stiffiness"], num(&g["stiffness"], 1.0)),
                drag: num(&g["dragForce"], 0.4).clamp(0.0, 1.0),
                gravity: num(&g["gravityPower"], 0.0),
                gravity_dir: (self.axes.turn * unity(&g["gravityDir"])).normalize_or(Vec3::NEG_Z),
                radius: num(&g["hitRadius"], 0.02) * self.scale,
                colliders: list(&g["colliderGroups"]).iter().filter_map(index).filter_map(|i| groups.get(i)).flatten().cloned().collect(),
                ..Default::default()
            };
            for r in list(&g["bones"]).iter().filter_map(index) {
                // every bone below the named one swings; a fork starts another chain
                let mut starts = vec![r];
                while let Some(mut n) = starts.pop() {
                    let mut chain = SpringChain { ..base.clone() };
                    while let Some((_, b)) = self.bone(n) {
                        chain.bones.push(b.name.clone());
                        let kids: Vec<usize> = self.nodes[n].children.iter().copied().filter(|c| self.bone(*c).is_some()).collect();
                        let Some((first, more)) = kids.split_first() else { break };
                        starts.extend(more.iter().rev());
                        n = *first;
                    }
                    self.add_chain(chain, str_of(&g["comment"]), &mut out);
                }
            }
        }
        out
    }
    fn springs_v1(&mut self, s: &Value) -> Vec<SpringChain> {
        let colliders: Vec<Option<SpringCollider>> = list(&s["colliders"]).iter().map(|c| {
            let (sphere, capsule) = (&c["shape"]["sphere"], &c["shape"]["capsule"]);
            let shape = if capsule.is_object() { capsule } else { sphere };
            let offset = Vec3::from(nums(&shape["offset"]).unwrap_or([0.0; 3]));
            let tail = if capsule.is_object() { nums(&shape["tail"]).map_or(offset, Vec3::from) } else { offset };
            self.collider(index(&c["node"])?, offset, tail, num(&shape["radius"], 0.0))
        }).collect();
        if list(&s["colliders"]).iter().any(|c| c["extensions"]["VRMC_springBone_extended_collider"].is_object()) {
            self.warn("some spring colliders are planes or hollow; their simple stand-ins are used".into());
        }
        let groups: Vec<Vec<SpringCollider>> = list(&s["colliderGroups"]).iter().map(|g| list(&g["colliders"]).iter().filter_map(index).filter_map(|i| colliders.get(i)?.clone()).collect()).collect();
        let mut out = vec![];
        for g in list(&s["springs"]) {
            let joints = list(&g["joints"]);
            let mut chain = SpringChain { colliders: list(&g["colliderGroups"]).iter().filter_map(index).filter_map(|i| groups.get(i)).flatten().cloned().collect(), ..Default::default() };
            // the last joint only says where the chain ends
            let moving = &joints[..joints.len().saturating_sub(1).max(joints.len().min(1))];
            chain.bones = moving.iter().filter_map(|n| Some(self.bone(index(&n["node"])?)?.1.name.clone())).collect();
            let mean = |k: &str, d: f32| moving.iter().map(|j| num(&j[k], d)).sum::<f32>() / moving.len().max(1) as f32;
            chain.stiffness = mean("stiffness", 1.0);
            chain.drag = mean("dragForce", 0.5).clamp(0.0, 1.0);
            chain.gravity = mean("gravityPower", 0.0);
            chain.radius = mean("hitRadius", 0.0) * self.scale;
            let dir: Vec3 = moving.iter().map(|j| Vec3::from(nums(&j["gravityDir"]).unwrap_or([0.0, -1.0, 0.0]))).sum();
            chain.gravity_dir = (self.axes.turn * dir).normalize_or(Vec3::NEG_Z);
            self.add_chain(chain, str_of(&g["name"]), &mut out);
        }
        out
    }
    fn add_chain(&self, mut c: SpringChain, label: &str, out: &mut Vec<SpringChain>) {
        if c.bones.is_empty() {
            return;
        }
        let base = if label.trim().is_empty() { c.bones[0].clone() } else { clean_name(label) };
        c.name = unique_name(&base, |n| out.iter().any(|o| o.name == n));
        out.push(c);
    }

    // ---------------------------------------------------------------- look-at
    fn look_at_v0(&self, f: &Value, a: &Armature) -> Value {
        let o = &f["firstPersonBoneOffset"];
        let offset = self.axes.point(vec3(num(&o["x"], 0.0), num(&o["y"], 0.0), -num(&o["z"], 0.0)));
        let range = |k: &str| json!({"input_max": num(&f[k]["xRange"], 90.0), "output": num(&f[k]["yRange"], 10.0)});
        // "BlendShape" moves the eyes with the look* expressions
        let kind = if str_of(&f["lookAtTypeName"]) == "BlendShape" || !a.humanoid.contains_key("leftEye") { "expression" } else { "bone" };
        json!({"type": kind, "offset_from_head": offset.to_array(), "horizontal_inner": range("lookAtHorizontalInner"), "horizontal_outer": range("lookAtHorizontalOuter"), "vertical_down": range("lookAtVerticalDown"), "vertical_up": range("lookAtVerticalUp")})
    }
    fn look_at_v1(&self, l: &Value) -> Value {
        let offset = self.axes.point(nums(&l["offsetFromHeadBone"]).unwrap_or([0.0; 3]).into());
        let range = |k: &str| json!({"input_max": num(&l[k]["inputMaxValue"], 90.0), "output": num(&l[k]["outputScale"], 10.0)});
        json!({"type": if str_of(&l["type"]) == "expression" { "expression" } else { "bone" }, "offset_from_head": offset.to_array(), "horizontal_inner": range("rangeMapHorizontalInner"), "horizontal_outer": range("rangeMapHorizontalOuter"), "vertical_down": range("rangeMapVerticalDown"), "vertical_up": range("rangeMapVerticalUp")})
    }

    // ---------------------------------------------------------------- node constraints
    fn constraints(&mut self, object: &str) {
        let mut made: Vec<(String, Constraint)> = vec![];
        for (i, n) in self.nodes.iter().enumerate() {
            let c = &n.j["extensions"]["VRMC_node_constraint"]["constraint"];
            let Some((what, c)) = c.as_object().and_then(|c| c.iter().next()) else { continue };
            let Some(from) = index(&c["source"]) else { continue };
            let (Some((_, me)), Some((_, source))) = (self.bone(i), self.bone(from)) else { continue };
            let (target, subtarget) = (Some(object.to_string()), source.name.clone());
            // an axis of the node as the nearest axis of the bone
            let axis = |v: Vec3| {
                let v = me.turn.inverse().transform_vector3(v).normalize_or(Vec3::Y);
                let k = (0..3).max_by(|a, b| v[*a].abs().total_cmp(&v[*b].abs())).unwrap();
                (k, v[k] < 0.0)
            };
            let kind = match &**what {
                "aim" => {
                    use TrackAxis::*;
                    let track_axis = match axis(constraint_axis(what, c).unwrap()) {
                        (0, false) => X,
                        (0, true) => NegativeX,
                        (1, false) => Y,
                        (1, true) => NegativeY,
                        (_, false) => Z,
                        (_, true) => NegativeZ,
                    };
                    ConstraintKind::DampedTrack { target, subtarget, track_axis }
                }
                "roll" => {
                    let (k, _) = axis(constraint_axis(what, c).unwrap());
                    ConstraintKind::CopyRotation { target, subtarget, use_x: k == 0, use_y: k == 1, use_z: k == 2, invert_x: false, invert_y: false, invert_z: false, mix_mode: MixMode::Replace }
                }
                "rotation" => ConstraintKind::CopyRotation { target, subtarget, use_x: true, use_y: true, use_z: true, invert_x: false, invert_y: false, invert_z: false, mix_mode: MixMode::Replace },
                _ => continue,
            };
            let aim = matches!(kind, ConstraintKind::DampedTrack { .. });
            let mut k = Constraint::new(kind);
            k.influence = num(&c["weight"], 1.0).clamp(0.0, 1.0);
            if !aim {
                // "rotation" copies the turn in the nodes' own axes. That is the same turn of the bones
                // when both have the same axes in their nodes, or in the rest pose
                let apart = |a: &Mat4, b: &Mat4| skeleton::turn_of(a).angle_between(skeleton::turn_of(b));
                let alike = what == "rotation" && apart(&me.turn, &source.turn) < apart(&me.rest, &source.rest);
                (k.owner_space, k.target_space) = (Space::Local, if alike { Space::Local } else { Space::LocalOwnerOrient });
            }
            made.push((me.name.clone(), k));
        }
        if let Ok(o) = self.out.doc.object_mut(object) {
            for (bone, c) in made {
                o.pose.bones.entry(bone).or_default().constraints.push(c);
            }
        }
    }
}
