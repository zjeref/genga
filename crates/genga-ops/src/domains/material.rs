//! Materials, their node trees, and images.

use crate::{
    domains::{hex, num, xyz},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::OnceLock;

// ---------------------------------------------------------------- presets

pub(super) fn presets() -> &'static serde_json::Map<String, Value> {
    static P: OnceLock<serde_json::Map<String, Value>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../presets/materials.json")).expect("presets/materials.json"))
}
fn preset(name: &str) -> Result<&'static Value> {
    presets().get(name).ok_or_else(|| Error::not_found("preset", name, presets().keys().map(|k| &**k)))
}
/// Fill in `$color`, its relatives, `$scale:5` and `$grain` (the turn that brings the direction of the
/// grain to X).
fn fill(v: &Value, color: [f32; 4], scale: f32, grain: Axis) -> Result<Value> {
    let rgb = [color[0], color[1], color[2]];
    let toned = |f: f32| {
        let [h, s, v] = color::rgb_to_hsv(rgb.map(color::linear_to_srgb));
        let (s, v) = if f > 1.0 { (s / f.sqrt(), 1.0 - (1.0 - v) / f) } else { ((s * 1.1).min(1.0), v * f) };
        let c = color::hsv_to_rgb([h, s, v]).map(color::srgb_to_linear);
        json!([c[0], c[1], c[2], 1.0])
    };
    Ok(match v {
        Value::String(s) => match s.as_str() {
            "$color" => json!(color),
            "$light" => toned(1.7),
            "$dark" => toned(0.62),
            s if s.starts_with("$tone:") => toned(s[6..].parse().map_err(|e| Error::other(format!("{s}: {e}")))?),
            "$shade" => json!(color::shade_of(rgb)),
            s if s.starts_with("$scale:") => json!(s[7..].parse::<f32>().map_err(|e| Error::other(format!("{s}: {e}")))? * scale),
            "$grain" => match grain {
                Axis::X => json!([0, 0, 0]),
                Axis::Y => json!([0, 0, -std::f32::consts::FRAC_PI_2]),
                Axis::Z => json!([0, std::f32::consts::FRAC_PI_2, 0]),
            },
            _ => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| fill(x, color, scale, grain)).collect::<Result<_>>()?),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| Ok((k.clone(), fill(x, color, scale, grain)?))).collect::<Result<_>>()?),
        _ => v.clone(),
    })
}
/// A material from the preset list.
pub(crate) fn from_preset(name: &str, color: Option<[f32; 4]>, scale: f32) -> Result<Material> {
    from_preset_along(name, color, scale, Axis::X)
}
pub(super) fn from_preset_along(name: &str, color: Option<[f32; 4]>, scale: f32, grain: Axis) -> Result<Material> {
    let p = preset(name)?;
    let color = color.map_or_else(|| color::parse_color(&p["color"]), Ok)?;
    let mut m = Material::default();
    for (key, tree) in [("principled", NodeTree::principled()), ("toon", NodeTree::toon()), ("emission", NodeTree::shader("ShaderNodeEmission"))] {
        let Some(inputs) = p[key].as_object() else { continue };
        m.node_tree = tree;
        let n = m.node_tree.main_shader().unwrap();
        for (k, v) in inputs {
            m.node_tree.nodes[&n].set_input(k, &fill(v, color, scale, grain)?)?;
        }
        return Ok(m);
    }
    m.node_tree = genga_core::file::tree_from_value(fill(&json!({ "nodes": p["nodes"], "links": p["links"] }), color, scale, grain)?)?;
    m.node_tree.arrange();
    m.diffuse_color = Some(color);
    Ok(m)
}

// ---------------------------------------------------------------- inputs by friendly name

/// "base_color", "color", "transmission", "Coat Weight"... -> the socket's real name.
fn socket(d: &NodeDef, key: &str) -> Result<String> {
    let plain = |s: &str| s.to_lowercase().replace([' ', '-'], "_");
    let k = plain(key);
    let k = match k.as_str() {
        "clearcoat" => "coat",
        "transparency" | "opacity" => "alpha",
        "emissive" => "emission",
        "specular" => "specular_ior_level",
        "shadow_color" => "shade_color",
        "sss" => "subsurface",
        k => k,
    };
    // by number, as in Blender's node.inputs[1]
    if let Some(s) = key.parse::<usize>().ok().and_then(|i| d.inputs.get(i)) {
        return Ok(s.name.clone());
    }
    let all = d.inputs.iter().map(|s| &s.name);
    for want in [k.to_string(), format!("base_{k}"), format!("{k}_weight"), format!("{k}_color")] {
        if let Some(n) = all.clone().find(|n| plain(n) == want) {
            return Ok(n.clone());
        }
    }
    Err(Error::not_found(&format!("{} input", d.label), key, all.map(|n| &**n)))
}
/// Connect two sockets, named as loosely as `socket` allows.
fn plug(t: &mut NodeTree, from: &str, output: &str, to: &str, input: &str) -> Result<()> {
    let (a, b) = (t.node(from)?.def(), t.node(to)?.def());
    let plain = |s: &str| s.to_lowercase().replace([' ', '-'], "_");
    let out = output.parse::<usize>().ok().and_then(|i| a.outputs.get(i)).or_else(|| a.outputs.iter().find(|s| plain(&s.name) == plain(output)));
    let out = out.map_or(output.to_string(), |s| s.name.clone());
    let input = if b.category == "group" { input.to_string() } else { socket(b, input)? };
    t.link(from, &out, to, &input)
}
/// Set inputs of a node; what fed them is unplugged.
fn set_inputs(s: &mut Session, t: &mut NodeTree, node: &str, inputs: &serde_json::Map<String, Value>) -> Result<()> {
    for (k, v) in inputs {
        let n = t.node_mut(node)?;
        if n.def().category == "group" {
            n.inputs.insert(k.clone(), serde_json::from_value(v.clone())?);
            continue;
        }
        let name = socket(n.def(), k)?;
        n.set_input(&name, v)?;
        if let Some(l) = t.input_link(node, &name) {
            s.note(format!("\"{name}\" was fed by \"{}\"; that link is gone now", l.from_node));
            t.unlink(node, &name);
        }
    }
    Ok(())
}

/// The settings people reach for. Flattened into material.add and material.set.
#[derive(Default, Deserialize, JsonSchema)]
struct Looks {
    color: Option<Color>,
    /// 0 or 1
    metallic: Option<f32>,
    /// 0 = mirror, 1 = matte
    roughness: Option<f32>,
    /// 0 = invisible, 1 = solid
    alpha: Option<f32>,
    /// glass-like, 0..1
    transmission: Option<f32>,
    /// colour of the light it gives off (sets emission_strength to 1 unless given)
    emission: Option<Color>,
    emission_strength: Option<f32>,
    /// any other input of the shader by name: {"Coat Weight": 1, "sheen": 0.5, "ior": 1.33}
    inputs: Option<serde_json::Map<String, Value>>,
}
impl Looks {
    fn inputs(&self, shader: &NodeDef) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        let mut put = |k: &str, v: Option<Value>| v.map(|v| m.insert(k.into(), v));
        put("color", self.color.map(|c| json!(c)));
        put("metallic", self.metallic.map(|v| json!(v)));
        put("roughness", self.roughness.map(|v| json!(v)));
        put("alpha", self.alpha.map(|v| json!(v)));
        put("transmission", self.transmission.map(|v| json!(v)));
        let plain_emitter = shader.kind == "ShaderNodeEmission";
        put(if plain_emitter { "Color" } else { "Emission Color" }, self.emission.map(|c| json!(c)));
        let k = self.emission_strength.or(self.emission.filter(|_| !plain_emitter).map(|_| 1.0));
        put(if plain_emitter { "Strength" } else { "Emission Strength" }, k.map(|v| json!(v)));
        m.extend(self.inputs.clone().into_iter().flatten());
        m
    }
    fn apply(&self, s: &mut Session, m: &mut Material) -> Result<()> {
        let Some(n) = m.node_tree.main_shader() else { return Err(Error::invalid("this material has no surface shader; use node.set on its nodes")) };
        let inputs = self.inputs(m.node_tree.nodes[&n].def());
        set_inputs(s, &mut m.node_tree, &n, &inputs)?;
        if let (Some(c), true) = (self.color, m.diffuse_color.is_some()) {
            m.diffuse_color = Some(c.0);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- materials

/// An axis of the object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Axis {
    X,
    Y,
    Z,
}
/// The longest side of an object, in its own axes and at its size in the scene. X when none is.
pub(super) fn longest(d: &Doc, object: &str) -> Axis {
    let Ok(o) = d.object(object) else { return Axis::X };
    let ObjectData::Mesh(m) = &o.data else { return Axis::X };
    let Ok(m) = d.mesh(m) else { return Axis::X };
    if m.positions.is_empty() {
        return Axis::X;
    }
    let l = Aabb::from_points(m.positions.iter()).size() * o.scale.abs();
    if l.z > l.x * 1.05 && l.z > l.y * 1.05 { Axis::Z } else if l.y > l.x * 1.05 { Axis::Y } else { Axis::X }
}

/// Make a material and optionally put it on objects.
///
/// Start from a preset (material.presets lists them: wood, glass, gold, skin, water, brick, toon, toon_skin...) and change what you like, or just give color, metallic and roughness.
#[derive(Deserialize, JsonSchema)]
struct Add {
    name: Option<String>,
    preset: Option<String>,
    #[serde(flatten)]
    looks: Looks,
    /// size of the preset's pattern: 2 = twice as fine
    scale: Option<f32>,
    /// wood and brushed metal: the object's own axis along which the grain runs. Default: the longest
    /// side of the (first) object it is put on
    grain: Option<Axis>,
    /// put it on these objects
    objects: Option<Names>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let on = match &p.objects {
        Some(o) => s.targets(Some(o))?,
        None => vec![],
    };
    let along = p.grain.unwrap_or_else(|| on.first().map_or(Axis::X, |o| longest(&s.doc, o)));
    let grained = p.preset.as_ref().and_then(|n| presets().get(n)).is_some_and(|v| v.to_string().contains("$grain"));
    if grained && p.grain.is_none() {
        let other: Vec<&str> = on.iter().filter(|o| longest(&s.doc, o) != along).map(|o| &**o).collect();
        if !other.is_empty() {
            s.note(format!("the grain follows the longest side of \"{}\"; {} are longer in another direction and look better with a material of their own", on[0], other.join(", ")));
        }
    }
    let mut m = match &p.preset {
        Some(n) => from_preset_along(n, p.looks.color.map(|c| c.0), p.scale.unwrap_or(1.0), along)?,
        None => Material::default(),
    };
    let looks = Looks { color: p.looks.color.filter(|_| p.preset.is_none()), ..p.looks };
    looks.apply(s, &mut m)?;
    let name = p.name.clone().unwrap_or_else(|| p.preset.as_deref().map_or("Material".into(), title));
    let n = s.doc.add_material(&name, m);
    if let Some(o) = &p.objects {
        s.sub("material.assign", json!({ "objects": o, "material": n }))?;
    }
    Ok(json!({ "name": n, "color": hex3(s.doc.material(&n)?.preview_color()) }))
}
fn title(s: &str) -> String {
    s.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}
fn hex3(c: [f32; 4]) -> String {
    hex([c[0], c[1], c[2]])
}

/// Change a material: the common settings by name, everything else through `inputs`.
#[derive(Deserialize, JsonSchema)]
struct Set {
    /// one material, a list or a pattern
    material: Names,
    #[serde(flatten)]
    looks: Looks,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let names = materials(&s.doc, &p.material)?;
    for n in &names {
        let mut m = (**s.doc.material(n)?).clone();
        p.looks.apply(s, &mut m)?;
        *s.doc.material_mut(n)? = m;
    }
    describe(s, &names)
}
pub(super) fn materials(d: &Doc, names: &Names) -> Result<Vec<String>> {
    let mut out = IndexSet::new();
    for n in names.list() {
        if n.contains('*') && !d.materials.contains_key(n) {
            out.extend(d.materials.keys().filter(|k| matches(n, k)).cloned());
        } else {
            d.material(n)?;
            out.insert(n.clone());
        }
    }
    if out.is_empty() { Err(Error::invalid("no material matches")) } else { Ok(out.into_iter().collect()) }
}
fn describe(s: &Session, names: &[String]) -> Result<Value> {
    let one = |n: &String| info_of(&s.doc, n, false);
    if let [n] = names { one(n) } else { Ok(json!({ "materials": names.iter().map(one).collect::<Result<Vec<_>>>()? })) }
}
/// The set slots of an object's data, wherever they live.
fn slots<'a>(d: &'a mut Doc, object: &str) -> Result<Option<&'a mut Vec<Option<String>>>> {
    let data = d.object(object)?.data.clone();
    Ok(match &data {
        ObjectData::Mesh(n) => Some(&mut d.mesh_mut(n)?.materials),
        ObjectData::Curve(n) => Some(&mut d.curve_mut(n)?.materials),
        ObjectData::Font(n) => Some(&mut d.text_mut(n)?.materials),
        _ => None,
    })
}

/// Put a material on objects. It replaces what they had, or only one slot. For some faces of a mesh use mesh.material.
#[derive(Deserialize, JsonSchema)]
struct Assign {
    objects: Option<Names>,
    /// null takes the material away
    material: Option<String>,
    /// slot number from 0; adds slots when needed
    slot: Option<usize>,
}
fn assign(s: &mut Session, p: Assign) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    if let Some(m) = &p.material {
        s.doc.material(m)?;
    }
    let mut done = vec![];
    for n in &names {
        // an object without own slots (empty, light, group parent) hands it to its children
        for k in if slots(&mut s.doc, n)?.is_some() { vec![n.clone()] } else { s.doc.with_descendants(n) } {
            let Some(sl) = slots(&mut s.doc, &k)? else { continue };
            match p.slot {
                Some(i) => {
                    if sl.len() <= i {
                        sl.resize(i + 1, None);
                    }
                    sl[i] = p.material.clone();
                }
                None => *sl = vec![p.material.clone()],
            }
            if let (None, ObjectData::Mesh(m)) = (p.slot, s.doc.object(&k)?.data.clone()) {
                let m = s.doc.mesh_mut(&m)?;
                if !m.face_material.is_empty() {
                    m.face_material = Buf::new();
                }
            }
            done.push(k);
        }
    }
    if done.is_empty() {
        return Err(Error::invalid(format!("{} cannot carry a material", names.join(", "))));
    }
    Ok(json!({ "material": p.material, "objects": done }))
}

/// Turn materials into anime cel shading: flat light colour, flat shadow colour, ink outline. Textures are kept.
///
/// Without `material` and `objects` it converts every material in the scene. render.settings {"engine": "TOON"} renders the look.
#[derive(Deserialize, JsonSchema)]
struct Toon {
    material: Option<Names>,
    objects: Option<Names>,
    color: Option<Color>,
    /// colour in shadow; default: a matching darker, richer tone
    shade: Option<Color>,
    /// moves the border between light and shadow: -1..1, higher = more shadow
    shift: Option<f32>,
    /// 0 = hard edge, 1 = very soft
    softness: Option<f32>,
    /// colour of a shiny spot, for hair, eyes, metal
    highlight: Option<Color>,
    highlight_size: Option<f32>,
    /// colour of light around the silhouette
    rim: Option<Color>,
    rim_width: Option<f32>,
    /// ink line thickness, 0 = none, 1 = the scene's line width
    outline: Option<f32>,
    outline_color: Option<Color>,
}
fn toon(s: &mut Session, p: Toon) -> Result<Value> {
    let mut names = IndexSet::new();
    if let Some(m) = &p.material {
        names.extend(materials(&s.doc, m)?);
    }
    if let Some(o) = &p.objects {
        for o in s.targets(Some(o))? {
            for k in s.doc.with_descendants(&o) {
                let Some(sl) = slots(&mut s.doc, &k)? else { continue };
                if sl.iter().all(|m| m.is_none()) {
                    let m = s.doc.add_material(&k, Material::simple([0.8; 3], 0.0, 0.5));
                    *slots(&mut s.doc, &k)?.unwrap() = vec![Some(m.clone())];
                    names.insert(m);
                } else {
                    names.extend(sl.iter().flatten().cloned());
                }
            }
        }
    }
    if p.material.is_none() && p.objects.is_none() {
        names.extend(s.doc.materials.keys().cloned());
    }
    if names.is_empty() {
        return Err(Error::invalid("there are no materials yet; material.add {\"preset\": \"toon\"} makes one"));
    }
    for n in &names {
        let old = s.doc.material(n)?.clone();
        let t = &old.node_tree;
        let is_toon = t.surface().is_some_and(|x| x.1.kind == "GengaToon");
        let mut m = if is_toon { (*old).clone() } else { Material { node_tree: t.clone(), ..(*old).clone() } };
        if !is_toon {
            // keep the texture that fed the old base colour
            let main = t.main_shader();
            let key = main.as_ref().and_then(|k| ["Base Color", "Color"].into_iter().find(|c| t.nodes[k].inputs.contains_key(*c)));
            let feed = main.as_ref().zip(key).and_then(|(k, c)| t.input_link(k, c).cloned());
            let normal = main.as_ref().and_then(|k| t.input_link(k, "Normal").cloned());
            let alpha = main.as_ref().and_then(|k| t.input_link(k, "Alpha").cloned());
            let get = |k: &str| main.as_ref().and_then(|m| t.nodes[m].inputs.get(k)).cloned();
            let lit = old.preview_color();
            let mut u = if feed.is_some() || normal.is_some() || alpha.is_some() { t.clone() } else { NodeTree::default() };
            let mut k = Node::new("GengaToon")?;
            k.set_input("Color", &json!(lit))?;
            k.set_input("Shade Color", &json!(color::shade_of([lit[0], lit[1], lit[2]])))?;
            if let Some(SocketValue::Float(e)) = get("Emission Strength").filter(|v| v.as_f32() > 0.0) {
                k.set_input("Emission Strength", &json!(e))?;
                k.set_input("Emission Color", &json!(get("Emission Color").map_or([1.0; 4], |c| c.as_rgba())))?;
            }
            if let Some(a) = get("Alpha") {
                k.set_input("Alpha", &json!(a.as_f32()))?;
            }
            let k = u.add(k);
            let out = match u.find("ShaderNodeOutputMaterial") {
                Some((o, _)) => o.clone(),
                None => u.add(Node::new("ShaderNodeOutputMaterial")?),
            };
            u.link(&k, "BSDF", &out, "Surface")?;
            if let Some(l) = feed {
                u.link(&l.from_node, &l.from_socket, &k, "Color")?;
                // the shadow colour is the same texture, tinted
                let mut mul = Node::new("ShaderNodeMix")?;
                mul.set_prop("blend_type", &json!("MULTIPLY"))?;
                mul.set_input("Factor", &json!(1.0))?;
                mul.set_input("B", &json!(color::shade_of([0.8; 3]).map(|c| c / 0.8)))?;
                let mul = u.add(mul);
                u.link(&l.from_node, &l.from_socket, &mul, "A")?;
                u.link(&mul, "Result", &k, "Shade Color")?;
            }
            for (l, to) in [(normal, "Normal"), (alpha, "Alpha")] {
                if let Some(l) = l {
                    u.link(&l.from_node, &l.from_socket, &k, to)?;
                }
            }
            u.prune();
            u.arrange();
            m.node_tree = u;
            m.diffuse_color = Some(lit);
        }
        let k = m.node_tree.surface().map(|x| x.0.clone()).unwrap();
        let mut i = serde_json::Map::new();
        let mut put = |k: &str, v: Option<Value>| v.map(|v| i.insert(k.into(), v));
        put("Color", p.color.map(|c| json!(c)));
        put("Shade Color", p.shade.or(p.color.map(|c| { let [r, g, b] = color::shade_of(c.rgb()); Color([r, g, b, 1.0]) })).map(|c| json!(c)));
        put("Shade Shift", p.shift.map(|v| json!(v)));
        put("Shade Softness", p.softness.map(|v| json!(v)));
        put("Highlight Color", p.highlight.map(|c| json!(c)));
        put("Highlight Size", p.highlight_size.map(|v| json!(v)));
        put("Rim Color", p.rim.map(|c| json!(c)));
        put("Rim Width", p.rim_width.map(|v| json!(v)));
        put("Outline Width", p.outline.map(|v| json!(v)));
        put("Outline Color", p.outline_color.map(|c| json!(c)));
        set_inputs(s, &mut m.node_tree, &k, &i)?;
        if let Some(c) = p.color {
            m.diffuse_color = Some(c.0);
        }
        *s.doc.material_mut(n)? = m;
    }
    describe(s, &names.into_iter().collect::<Vec<_>>())
}

/// The material presets with their default colours.
#[derive(Deserialize, JsonSchema)]
struct Presets {
    /// only those mentioning this word
    search: Option<String>,
}
fn list_presets(_: &mut Session, p: Presets) -> Result<Value> {
    let q = p.search.unwrap_or_default().to_lowercase();
    let m: serde_json::Map<String, Value> = presets().iter().filter(|(k, v)| k.contains(&q) || v["about"].as_str().unwrap_or("").contains(&q)).map(|(k, v)| (k.clone(), json!(format!("{} ({})", v["about"].as_str().unwrap_or(""), v["color"].as_str().unwrap_or(""))))).collect();
    Ok(Value::Object(m))
}

/// What a material looks like: its shader's settings and what feeds them, and who uses it.
#[derive(Deserialize, JsonSchema)]
struct Info {
    material: String,
    /// include the whole node tree
    #[serde(default)]
    nodes: bool,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    info_of(&s.doc, &p.material, p.nodes)
}
fn value(v: &SocketValue) -> Value {
    match v {
        SocketValue::Color(c) if c.iter().all(|x| (0.0..=1.0).contains(x)) => json!(hex3(*c)),
        SocketValue::Color(c) => json!(c.map(num)),
        SocketValue::Vector(v) => xyz(*v),
        SocketValue::Float(f) => num(*f),
        v => json!(v),
    }
}
fn info_of(d: &Doc, name: &str, nodes: bool) -> Result<Value> {
    let m = d.material(name)?;
    let t = &m.node_tree;
    let mut v = json!({ "name": name, "color": hex3(m.preview_color()) });
    if let Some(k) = t.main_shader() {
        let n = &t.nodes[&k];
        let base = Node::new(&n.kind)?;
        v["shader"] = json!(n.def().label);
        let mut i = serde_json::Map::new();
        for s in &n.def().inputs {
            if let Some(l) = t.input_link(&k, &s.name) {
                i.insert(s.name.clone(), json!(format!("from \"{}\" {}", l.from_node, l.from_socket)));
            } else if let Some(x) = n.inputs.get(&s.name).filter(|x| base.inputs.get(&s.name) != Some(*x)) {
                i.insert(s.name.clone(), value(x));
            }
        }
        v["inputs"] = Value::Object(i);
    }
    let users: Vec<&String> = d.objects.iter().filter(|(_, o)| crate::domains::scene::own_materials(d, o).iter().any(|m| m.as_deref() == Some(name))).map(|x| x.0).collect();
    v["used_by"] = json!(users.iter().take(20).collect::<Vec<_>>());
    if users.len() > 20 {
        v["used_by_count"] = json!(users.len());
    }
    if nodes {
        v["node_tree"] = genga_core::file::tree_to_value(t)?;
    }
    Ok(v)
}

// ---------------------------------------------------------------- images

/// Load a picture (PNG, JPEG, WebP, TGA, HDR, EXR...) for use in materials, the world or video overlays. The same file is not loaded twice.
#[derive(Deserialize, JsonSchema)]
struct ImageAdd {
    path: String,
    name: Option<String>,
    /// "sRGB" for colours, "Non-Color" for normal maps, roughness and masks; default guessed from the file name
    colorspace: Option<ColorSpaceName>,
    /// carry the file inside the .genga file
    #[serde(default)]
    pack: bool,
}
#[derive(Clone, Copy, PartialEq, Deserialize, JsonSchema)]
enum ColorSpaceName {
    #[serde(rename = "sRGB", alias = "srgb")]
    Srgb,
    #[serde(rename = "Non-Color", alias = "non_color", alias = "raw")]
    NonColor,
    #[serde(rename = "Linear", alias = "linear")]
    Linear,
}
fn image_add(s: &mut Session, p: ImageAdd) -> Result<Value> {
    let n = load_image(s, &p.path, p.name.as_deref(), p.colorspace)?;
    if p.pack && s.doc.image(&n)?.packed.is_empty() {
        let at = s.doc.resolve_path(&p.path);
        s.doc.image_mut(&n)?.packed = std::fs::read(&at).map_err(|e| Error::other(format!("{}: {e}", at.display())))?.into();
    }
    Ok(json!({ "name": n }))
}
fn load_image(s: &mut Session, path: &str, name: Option<&str>, space: Option<ColorSpaceName>) -> Result<String> {
    let at = s.doc.resolve_path(path);
    if !at.is_file() {
        return Err(Error::invalid(format!("there is no picture at {}", at.display())));
    }
    let stem = at.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let low = stem.to_lowercase();
    let ext = at.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let space = match space {
        Some(ColorSpaceName::Srgb) => ColorSpace::Srgb,
        Some(ColorSpaceName::NonColor) => ColorSpace::NonColor,
        Some(ColorSpaceName::Linear) => ColorSpace::Linear,
        None if ext == "hdr" || ext == "exr" => ColorSpace::Linear,
        None if ["normal", "_nor", "rough", "metal", "_ao", "height", "bump", "disp", "mask", "specular"].iter().any(|k| low.contains(k)) => ColorSpace::NonColor,
        None => ColorSpace::Srgb,
    };
    let same = s.doc.images.iter().find(|(_, i)| !i.filepath.is_empty() && s.doc.resolve_path(&i.filepath) == at && i.colorspace == space).map(|x| x.0.clone());
    if let (Some(n), None) = (&same, name) {
        return Ok(n.clone());
    }
    Ok(s.doc.add_image(name.unwrap_or(&stem), Image { filepath: path.into(), colorspace: space, ..Default::default() }))
}

/// Use pictures as textures of a material: colour, roughness, normal map and so on, wired up correctly.
#[derive(Deserialize, JsonSchema)]
struct Texture {
    material: String,
    /// picture file (or image name) for the colour
    image: Option<String>,
    /// more pictures by purpose: {"color": "wood.jpg", "roughness": "...", "normal": "...", "metallic": "...", "bump": "...", "alpha": "...", "emission": "..."}
    maps: Option<serde_json::Map<String, Value>>,
    /// repeat the picture this many times
    scale: Option<Xyz>,
    /// "uv" (default) or "box": projects from the sides, for objects without good UVs
    projection: Option<String>,
    /// how strong the normal or bump map is
    strength: Option<f32>,
    /// pixel art: no smoothing
    #[serde(default)]
    pixelated: bool,
}
fn texture(s: &mut Session, p: Texture) -> Result<Value> {
    let mut maps: IndexMap<String, String> = IndexMap::new();
    maps.extend(p.image.clone().map(|i| ("color".into(), i)));
    for (k, v) in p.maps.iter().flatten() {
        maps.insert(k.to_lowercase(), v.as_str().ok_or_else(|| Error::invalid(format!("maps.{k} must be a file path or image name")))?.into());
    }
    if maps.is_empty() {
        return Err(Error::invalid("give \"image\" or \"maps\""));
    }
    let boxed = match p.projection.as_deref() {
        None | Some("uv") => false,
        Some("box") => true,
        Some(o) => return Err(Error::not_found("projection", o, ["uv", "box"])),
    };
    let mut t = s.doc.material(&p.material)?.node_tree.clone();
    let main = t.main_shader().ok_or_else(|| Error::invalid("the material has no surface shader"))?;
    let def = t.nodes[&main].def();
    // one coordinate source for all pictures
    let place = if boxed || p.scale.is_some() {
        let c = t.add(Node::new("ShaderNodeTexCoord")?);
        let mut m = Node::new("ShaderNodeMapping")?;
        m.set_input("Scale", &json!(p.scale.map_or(Vec3::ONE, |s| s.0)))?;
        let m = t.add(m);
        t.link(&c, if boxed { "Object" } else { "UV" }, &m, "Vector")?;
        Some(m)
    } else {
        None
    };
    let mut wired = serde_json::Map::new();
    for (what, src) in &maps {
        let data = !matches!(what.as_str(), "color" | "base_color" | "emission" | "shade_color");
        let img = if s.doc.images.contains_key(src) { src.clone() } else { load_image(s, src, None, Some(if data { ColorSpaceName::NonColor } else { ColorSpaceName::Srgb }))? };
        let mut n = Node::new("ShaderNodeTexImage")?;
        n.set_prop("image", &json!(img))?;
        if boxed {
            n.set_prop("projection", &json!("BOX"))?;
            n.set_prop("projection_blend", &json!(0.2))?;
        }
        if p.pixelated {
            n.set_prop("interpolation", &json!("Closest"))?;
        }
        let n = t.add(n);
        t.nodes[&n].label = title(what);
        if let Some(m) = &place {
            t.link(m, "Vector", &n, "Vector")?;
        }
        let to = match what.as_str() {
            "normal" | "bump" | "height" => {
                let is_normal = what == "normal";
                let mut k = Node::new(if is_normal { "ShaderNodeNormalMap" } else { "ShaderNodeBump" })?;
                k.set_input("Strength", &json!(p.strength.unwrap_or(1.0)))?;
                if !is_normal {
                    k.set_input("Distance", &json!(0.02))?;
                }
                let k = t.add(k);
                t.link(&n, "Color", &k, if is_normal { "Color" } else { "Height" })?;
                t.link(&k, "Normal", &main, "Normal")?;
                "Normal".to_string()
            }
            "alpha" => {
                // a picture made for this has no alpha channel of its own
                t.link(&n, if maps.get("color") == Some(src) { "Alpha" } else { "Color" }, &main, "Alpha")?;
                "Alpha".to_string()
            }
            k => {
                let to = socket(def, k)?;
                t.link(&n, "Color", &main, &to)?;
                if to == "Emission Color" && t.nodes[&main].inputs["Emission Strength"].as_f32() == 0.0 {
                    t.nodes[&main].set_input("Emission Strength", &json!(1.0))?;
                }
                to
            }
        };
        wired.insert(to, json!(img));
    }
    t.arrange();
    s.doc.material_mut(&p.material)?.node_tree = t;
    Ok(json!({ "material": p.material, "textures": wired }))
}

// ---------------------------------------------------------------- nodes

#[derive(Clone, PartialEq)]
enum Owner {
    Material(String),
    World(String),
    Group(String),
}
/// `"Wood"`, `"world"`, `"group:Dirt"`, `"material:world"`.
fn owner(d: &Doc, name: &str) -> Result<Owner> {
    if let Some(n) = name.strip_prefix("material:") {
        return d.material(n).map(|_| Owner::Material(n.into()));
    }
    if let Some(n) = name.strip_prefix("group:") {
        return d.node_group(n).map(|_| Owner::Group(n.into()));
    }
    if d.materials.contains_key(name) {
        return Ok(Owner::Material(name.into()));
    }
    if name == "world" || d.worlds.contains_key(name) {
        let w = if name == "world" { d.scene.world.clone() } else { Some(name.into()) };
        return w.map(Owner::World).ok_or_else(|| Error::invalid("the scene has no world yet; world.set makes one"));
    }
    if d.node_groups.contains_key(name) {
        return Ok(Owner::Group(name.into()));
    }
    d.material(name).map(|_| unreachable!())
}
fn tree(d: &Doc, o: &Owner) -> Result<NodeTree> {
    Ok(match o {
        Owner::Material(n) => d.material(n)?.node_tree.clone(),
        Owner::World(n) => d.world(n)?.node_tree.clone(),
        Owner::Group(n) => d.node_group(n)?.node_tree.clone(),
    })
}
fn put_tree(d: &mut Doc, o: &Owner, t: NodeTree) -> Result<()> {
    if let Some((n, k)) = t.nodes.iter().filter(|(_, n)| n.kind == "ShaderNodeGroup").find_map(|(k, n)| Some((n.prop_str("node_tree").to_string(), k)).filter(|(n, _)| !d.node_groups.contains_key(n))) {
        return Err(Error::invalid(format!("node \"{k}\": {}", Error::not_found("node group", &n, d.node_groups.keys().map(|k| &**k)))));
    }
    if let Some((n, _)) = t.nodes.iter().find(|(_, n)| n.def().props.iter().any(|p| matches!(p.kind, PropKind::Image) && n.props[&p.name].as_str().is_some_and(|i| !d.images.contains_key(i)))) {
        let i = t.nodes[n].prop_str("image").to_string();
        return Err(Error::invalid(format!("node \"{n}\": {}. image.add loads a picture", Error::not_found("image", &i, d.images.keys().map(|k| &**k)))));
    }
    match o {
        Owner::Material(n) => d.material_mut(n)?.node_tree = t,
        Owner::World(n) => d.world_mut(n)?.node_tree = t,
        Owner::Group(n) => d.node_group_mut(n)?.node_tree = t,
    }
    Ok(())
}

/// Read or write a whole node tree at once: the quickest way to build a shader.
///
/// Write: {"owner": "Wood", "nodes": {"Noise": {"type": "ShaderNodeTexNoise", "inputs": {"Scale": 4}}, "Shader": {"type": "ShaderNodeBsdfPrincipled"}, "Out": {"type": "ShaderNodeOutputMaterial"}}, "links": [["Noise", "Fac", "Shader", "Roughness"], ["Shader", "BSDF", "Out", "Surface"]]}. A missing material is made. Without `nodes` it returns the tree. node.types lists node types.
#[derive(Deserialize, JsonSchema)]
struct Tree {
    /// material name, "world", or "group:Name"
    owner: String,
    nodes: Option<serde_json::Map<String, Value>>,
    /// [from node, output, to node, input]
    links: Option<Vec<[String; 4]>>,
}
fn node_tree(s: &mut Session, p: Tree) -> Result<Value> {
    let Some(nodes) = p.nodes else {
        if p.links.is_some() {
            return Err(Error::invalid("links without nodes; use node.link to add a link"));
        }
        return genga_core::file::tree_to_value(&tree(&s.doc, &owner(&s.doc, &p.owner)?)?);
    };
    let placed = nodes.values().any(|n| n.get("location").is_some());
    let mut t = genga_core::file::tree_from_value(json!({ "nodes": nodes, "links": [] }))?;
    for [from, output, to, input] in p.links.iter().flatten() {
        plug(&mut t, from, output, to, input)?;
    }
    let o = match owner(&s.doc, &p.owner) {
        Ok(o) => o,
        Err(_) if !p.owner.contains(':') && p.owner != "world" => Owner::Material(s.doc.add_material(&p.owner, Material::default())),
        Err(_) if p.owner == "world" => {
            let w = s.doc.add_world("World", World::default());
            s.doc.scene_mut().world = Some(w.clone());
            Owner::World(w)
        }
        Err(e) => return Err(e),
    };
    if !matches!(o, Owner::Group(_)) && t.surface().is_none() && t.find("ShaderNodeOutputMaterial").is_none_or(|(n, _)| t.input_link(n, "Volume").is_none()) {
        s.note("nothing is linked to the output's Surface, so this renders black");
    }
    if !placed {
        t.arrange();
    }
    let n = t.nodes.len();
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "owner": p.owner, "nodes": n }))
}

/// Make a reusable node group. Inside, "Group Input" and "Group Output" nodes carry the named sockets; use it with a node of type ShaderNodeGroup and {"node_tree": name}.
#[derive(Deserialize, JsonSchema)]
struct Group {
    name: String,
    /// [{"name": "Scale", "kind": "FLOAT", "default": 5}]; kinds: FLOAT, INT, BOOL, VECTOR, COLOR, SHADER
    inputs: Vec<Socket>,
    outputs: Vec<Socket>,
    nodes: serde_json::Map<String, Value>,
    links: Vec<[String; 4]>,
}
#[derive(Deserialize, JsonSchema)]
struct Socket {
    name: String,
    kind: String,
    default: Option<Value>,
}
fn group(s: &mut Session, p: Group) -> Result<Value> {
    let sockets = |v: &[Socket]| {
        v.iter()
            .map(|s| {
                let kind: SocketKind = serde_json::from_value(json!(s.kind.to_uppercase())).map_err(|_| Error::not_found("socket kind", &s.kind, ["FLOAT", "INT", "BOOL", "VECTOR", "COLOR", "SHADER"]))?;
                Ok(GroupSocket { name: s.name.clone(), kind, default: s.default.as_ref().map(|d| SocketValue::coerce(d, kind)).transpose()? })
            })
            .collect::<Result<Vec<_>>>()
    };
    let mut t = genga_core::file::tree_from_value(json!({ "nodes": p.nodes, "links": [] }))?;
    for [from, output, to, input] in &p.links {
        plug(&mut t, from, output, to, input)?;
    }
    t.arrange();
    let g = NodeGroup { node_tree: t, inputs: sockets(&p.inputs)?, outputs: sockets(&p.outputs)? };
    let n = if s.doc.node_groups.contains_key(&p.name) {
        *s.doc.node_group_mut(&p.name)? = g;
        p.name.clone()
    } else {
        s.doc.add_node_group(&p.name, g)
    };
    Ok(json!({ "name": n }))
}

/// Add one node to a tree, optionally wired up right away.
#[derive(Deserialize, JsonSchema)]
struct NodeAdd {
    /// material name, "world", or "group:Name"
    owner: String,
    /// "ShaderNodeTexNoise" or "Noise Texture"; see node.types
    #[serde(rename = "type")]
    ty: String,
    name: Option<String>,
    inputs: Option<serde_json::Map<String, Value>>,
    props: Option<serde_json::Map<String, Value>>,
    /// plug into: [output, node, input], for example ["Fac", "Principled BSDF", "Roughness"]
    to: Option<[String; 3]>,
    /// [x, y] in the node editor
    location: Option<[f32; 2]>,
}
fn node_add(s: &mut Session, p: NodeAdd) -> Result<Value> {
    let o = owner(&s.doc, &p.owner)?;
    let mut t = tree(&s.doc, &o)?;
    let mut n = Node::new(&p.ty)?;
    for (k, v) in p.props.iter().flatten() {
        n.set_prop(k, v)?;
    }
    n.location = p.location.unwrap_or_else(|| match p.to.as_ref().and_then(|t2| t.nodes.get(&t2[1])) {
        Some(m) => [m.location[0] - 260.0, m.location[1]],
        None => [-300.0, 300.0 - 40.0 * t.nodes.len() as f32],
    });
    let name = unique_name(p.name.as_deref().unwrap_or(&n.def().label), |k| t.nodes.contains_key(k));
    t.nodes.insert(name.clone(), n);
    set_inputs(s, &mut t, &name, p.inputs.as_ref().unwrap_or(&Default::default()))?;
    if let Some([out, node, input]) = &p.to {
        plug(&mut t, &name, out, node, input)?;
    }
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "name": name }))
}

/// Change a node: input values, options, name, mute.
#[derive(Deserialize, JsonSchema)]
struct NodeSet {
    owner: String,
    node: String,
    inputs: Option<serde_json::Map<String, Value>>,
    props: Option<serde_json::Map<String, Value>>,
    /// new name
    name: Option<String>,
    label: Option<String>,
    mute: Option<bool>,
    /// draw it collapsed in the node editor
    hide: Option<bool>,
    /// name of the Frame node to put it in; "" takes it out
    parent: Option<String>,
    location: Option<[f32; 2]>,
}
fn node_set(s: &mut Session, p: NodeSet) -> Result<Value> {
    let o = owner(&s.doc, &p.owner)?;
    let mut t = tree(&s.doc, &o)?;
    if let Some(f) = p.parent.as_deref().filter(|f| !f.is_empty()) {
        if t.node(f)?.kind != "NodeFrame" || f == p.node {
            return Err(Error::invalid(format!("\"{f}\" is not a Frame node; node.add {{\"type\": \"NodeFrame\"}} makes one")));
        }
    }
    let n = t.node_mut(&p.node)?;
    if let Some(f) = p.parent {
        n.parent = (!f.is_empty()).then_some(f);
    }
    n.hide = p.hide.unwrap_or(n.hide);
    for (k, v) in p.props.iter().flatten() {
        n.set_prop(k, v)?;
    }
    // Value and RGB nodes keep their setting on the output
    let mut inputs = p.inputs.unwrap_or_default();
    for (k, v) in std::mem::take(&mut inputs) {
        match n.def().output(&k).filter(|_| n.outputs.contains_key(&k)) {
            Some(d) => {
                n.outputs.insert(k, SocketValue::coerce(&v, d.kind)?);
            }
            None => {
                inputs.insert(k, v);
            }
        }
    }
    n.label = p.label.unwrap_or(std::mem::take(&mut n.label));
    n.mute = p.mute.unwrap_or(n.mute);
    n.location = p.location.unwrap_or(n.location);
    set_inputs(s, &mut t, &p.node, &inputs)?;
    let mut name = p.node.clone();
    if let Some(new) = p.name.filter(|n| *n != p.node) {
        name = unique_name(&new, |k| t.nodes.contains_key(k));
        let i = t.nodes.get_index_of(&p.node).unwrap();
        let n = t.nodes.shift_remove(&p.node).unwrap();
        t.nodes.shift_insert(i, name.clone(), n);
        t.nodes.values_mut().filter(|n| n.parent.as_deref() == Some(&*p.node)).for_each(|n| n.parent = Some(name.clone()));
        for l in &mut t.links {
            for x in [&mut l.from_node, &mut l.to_node] {
                if *x == p.node {
                    *x = name.clone();
                }
            }
        }
    }
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "name": name }))
}

/// Connect nodes. An input has one source: a new link replaces the old one.
#[derive(Deserialize, JsonSchema)]
struct NodeLink {
    owner: String,
    /// [node, output]
    from: [String; 2],
    /// [node, input]
    to: [String; 2],
}
fn node_link(s: &mut Session, p: NodeLink) -> Result<Value> {
    let o = owner(&s.doc, &p.owner)?;
    let mut t = tree(&s.doc, &o)?;
    plug(&mut t, &p.from[0], &p.from[1], &p.to[0], &p.to[1])?;
    if reaches(&t, &p.to[0], &p.from[0]) {
        return Err(Error::invalid(format!("\"{}\" already feeds \"{}\"; that would be a circle", p.to[0], p.from[0])));
    }
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "ok": true }))
}
/// Does `a` feed `b`, directly or through others?
fn reaches(t: &NodeTree, a: &str, b: &str) -> bool {
    let mut todo = vec![a];
    let mut seen = IndexSet::new();
    while let Some(n) = todo.pop() {
        if n == b {
            return true;
        }
        if seen.insert(n) {
            todo.extend(t.links.iter().filter(|l| l.from_node == n).map(|l| &*l.to_node));
        }
    }
    false
}

/// Unplug an input of a node.
#[derive(Deserialize, JsonSchema)]
struct NodeUnlink {
    owner: String,
    node: String,
    input: String,
}
fn node_unlink(s: &mut Session, p: NodeUnlink) -> Result<Value> {
    let o = owner(&s.doc, &p.owner)?;
    let mut t = tree(&s.doc, &o)?;
    let d = t.node(&p.node)?.def();
    if t.input_link(&p.node, &p.input).is_none() {
        return Err(Error::invalid(format!("nothing is plugged into {:?} of \"{}\"; linked inputs: {:?}", p.input, d.label, t.links.iter().filter(|l| l.to_node == p.node).map(|l| &l.to_socket).collect::<Vec<_>>())));
    }
    t.unlink(&p.node, &p.input);
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "ok": true }))
}

/// Remove nodes and their links.
#[derive(Deserialize, JsonSchema)]
struct NodeRemove {
    owner: String,
    nodes: Names,
}
fn node_remove(s: &mut Session, p: NodeRemove) -> Result<Value> {
    let o = owner(&s.doc, &p.owner)?;
    let mut t = tree(&s.doc, &o)?;
    for n in p.nodes.list() {
        t.node(n)?;
        t.remove(n);
    }
    put_tree(&mut s.doc, &o, t)?;
    Ok(json!({ "removed": p.nodes.list() }))
}

/// Node types with their inputs, outputs and options. Search by word ("noise", "color"), or give the exact type for defaults and ranges.
#[derive(Deserialize, JsonSchema)]
struct NodeTypes {
    search: Option<String>,
}
fn node_types(_: &mut Session, p: NodeTypes) -> Result<Value> {
    let q = p.search.unwrap_or_default().to_lowercase();
    let exact = node_defs().values().find(|d| d.kind.eq_ignore_ascii_case(&q) || d.label.eq_ignore_ascii_case(&q));
    if let Some(d) = exact {
        let sock = |s: &SocketDef| {
            let mut v = json!({ "name": s.name, "kind": s.kind });
            if let Some(x) = &s.default {
                v["default"] = value(x);
            }
            if s.min.is_finite() && s.max.is_finite() {
                v["range"] = json!([num(s.min), num(s.max)]);
            }
            v
        };
        let prop = |p: &PropDef| {
            let mut v = json!({ "name": p.name, "default": p.default });
            if let PropKind::Enum(all) = &p.kind {
                v["choices"] = json!(all);
            }
            v
        };
        return Ok(json!({ "type": d.kind, "label": d.label, "category": d.category, "inputs": d.inputs.iter().map(sock).collect::<Vec<_>>(), "outputs": d.outputs.iter().map(sock).collect::<Vec<_>>(), "props": d.props.iter().map(prop).collect::<Vec<_>>() }));
    }
    let mut out = serde_json::Map::new();
    for d in node_defs().values().filter(|d| d.kind.to_lowercase().contains(&q) || d.label.to_lowercase().contains(&q) || d.category == q) {
        let names = |v: &[SocketDef]| v.iter().map(|s| &*s.name).collect::<Vec<_>>().join(", ");
        let v = if q.is_empty() { json!(d.label) } else { json!(format!("{} | in: {} | out: {}{}", d.label, names(&d.inputs), names(&d.outputs), if d.props.is_empty() { String::new() } else { format!(" | options: {}", d.props.iter().map(|p| &*p.name).collect::<Vec<_>>().join(", ")) })) };
        out.insert(d.kind.clone(), v);
    }
    if out.is_empty() {
        return Err(Error::not_found("node type", &q, node_defs().keys().map(|k| &**k)));
    }
    Ok(Value::Object(out))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("material.add", add);
    r.op("material.assign", assign);
    r.op("material.set", set);
    r.op("material.toon", toon);
    r.op("material.texture", texture);
    r.op("material.info", info).read_only();
    r.op("material.presets", list_presets).read_only();
    r.op("image.add", image_add);
    r.op("node.tree", node_tree);
    r.op("node.group", group);
    r.op("node.add", node_add);
    r.op("node.set", node_set);
    r.op("node.link", node_link);
    r.op("node.unlink", node_unlink);
    r.op("node.remove", node_remove);
    r.op("node.types", node_types).read_only();
}
