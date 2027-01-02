//! `material.layers`: materials on top of each other, each with a mask that follows the shape, as in a
//! texture painting program. Everything stays nodes: layers can be changed, moved and taken off.

use super::{material, num, wear::{self, In, Net, Out, n}};
use crate::{pictures, *};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("material.layers", layers);
}

/// Put materials over a material, each only where its mask says: `{"objects": "Grab", "layers": [{"look": "paint", "color": "#e07a10"}, {"look": "iron", "mask": "edges"}, {"color": "#111111", "mask": {"kind": "stripes", "width": 0.1, "angle": 45}, "only": "top"}]}`. The first layer lies at the bottom.
///
/// Masks follow the shape by themselves (smart masks): edges, corners, top, below, ground, patches, streaks, scratches, stripes, checks, painted (the vertex colours of mesh.color), picture (a logo or decal), all. Without `action` the layers are added to those that are there. mesh.bake and asset.finish write the result into textures; material.wear goes over it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Layers {
    /// material to change
    material: Option<String>,
    /// or: the material of these objects
    objects: Option<Names>,
    #[serde(default)]
    layers: Vec<Layer>,
    #[serde(default)]
    action: Action,
    /// remove, move: which layer, by name or number from 1 (the lowest)
    layer: Option<Which>,
    /// move: its new number
    to: Option<usize>,
    /// false: no picture
    picture: Option<bool>,
}
#[derive(Clone, Copy, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Action {
    /// put `layers` on top of those that are there
    #[default]
    Add,
    /// instead of those that are there
    Set,
    Remove,
    Move,
    /// take all off
    Clear,
    /// only show what is there
    List,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Which {
    Number(usize),
    Name(String),
}
#[derive(Clone, Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// a material of the document or a preset: gold, rust, paint, dirt, leather ... (material.presets)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metallic: Option<f32>,
    /// light it gives off
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emission: Option<Color>,
    /// where it is; default: everywhere. A list: only where all of them are
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<Masks>,
    /// a second mask in one word: {"mask": "stripes", "only": "top"}
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<MaskKind>,
    /// 0..1, how much of the mask is covered (default 0.5)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount: Option<f32>,
    /// 0..1
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opacity: Option<f32>,
    /// metres: how far it stands out (a coat of paint 0.0005), or less than 0 for something worn away
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<f32>,
    /// finer (2) or coarser (0.5) pattern of the preset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<f32>,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(untagged)]
enum Masks {
    Kind(MaskKind),
    One(Mask),
    All(Vec<Masks>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum MaskKind {
    All,
    /// edges that stick out, where things rub
    Edges,
    /// corners and gaps, where dirt stays
    Corners,
    /// what looks up
    Top,
    /// what looks down
    Below,
    /// near the ground, up to `width` metres
    Ground,
    Patches,
    /// runs down the sides
    Streaks,
    Scratches,
    Stripes,
    Checks,
    /// vertex colours: `channel`
    Painted,
    /// `image`, laid out by the UV map: bright or solid parts are covered
    Picture,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Mask {
    kind: MaskKind,
    /// metres: of an edge, a stripe, a patch; default: from the size of the object
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<f32>,
    /// stripes, scratches: degrees
    #[serde(default, skip_serializing_if = "Option::is_none")]
    angle: Option<f32>,
    /// 0..1: soft to sharp border, default 0.7
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sharp: Option<f32>,
    /// 0..1: how ragged the border is; default 0.5, for stripes and checks 0
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ragged: Option<f32>,
    /// everywhere else instead
    #[serde(default)]
    invert: bool,
    /// another number = other spots
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seed: Option<f32>,
    /// painted: "red", "green", "blue" or "alpha"; default: brightness
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    /// picture: image of the document or a file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
}

const STACK: &str = "Layers";
/// What a layer can change, and what kind of number it is.
const CHANNELS: [(&str, &str); 15] = [
    ("Base Color", "RGBA"), ("Metallic", "FLOAT"), ("Roughness", "FLOAT"), ("IOR", "FLOAT"), ("Alpha", "FLOAT"), ("Normal", "VECTOR"), ("Subsurface Weight", "FLOAT"), ("Specular IOR Level", "FLOAT"),
    ("Anisotropic", "FLOAT"), ("Transmission Weight", "FLOAT"), ("Coat Weight", "FLOAT"), ("Coat Roughness", "FLOAT"), ("Sheen Weight", "FLOAT"), ("Emission Color", "RGBA"), ("Emission Strength", "FLOAT"),
];

fn layers(s: &mut Session, p: Layers) -> Result<Value> {
    let name = match (&p.material, &p.objects) {
        (Some(m), _) => { s.doc.material(m)?; m.clone() }
        (None, Some(o)) => {
            let list = s.targets(Some(o))?;
            let all: Vec<String> = list.iter().flat_map(|n| wear::on(&s.doc, n)).collect::<IndexSet<_>>().into_iter().collect();
            match all.len() {
                0 => s.sub("material.add", json!({ "name": format!("{} Material", list[0]), "objects": o }))?["name"].as_str().unwrap_or_default().to_string(),
                1 => all[0].clone(),
                _ => return Err(Error::invalid(format!("these objects have several materials: {}; pass \"material\"", all.join(", ")))),
            }
        }
        _ => return Err(Error::invalid("which one? pass \"material\" or \"objects\"")),
    };
    let mut tree = s.doc.material(&name)?.node_tree.clone();
    if p.action == Action::List { return Ok(json!({ "material": name, "layers": told(&stack(&tree)) })) }
    let shader = tree.main_shader().filter(|n| tree.nodes[n].kind == "ShaderNodeBsdfPrincipled").ok_or_else(|| Error::invalid("material.layers works on materials with a Principled shader; make one with material.add"))?;
    // wear lies over the layers: off, and on again afterwards
    let old_wear = wear::take_off(&mut tree)?;
    let mut list = take_off(&mut tree, &shader)?;
    let which = |list: &Vec<Layer>| -> Result<usize> {
        match &p.layer {
            Some(Which::Number(i)) if (1..=list.len()).contains(i) => Ok(i - 1),
            Some(Which::Name(n)) => (0..list.len()).find(|i| title(&list[*i], *i) == *n).ok_or_else(|| Error::not_found("layer", n, (0..list.len()).map(|i| title(&list[i], i)).collect::<Vec<_>>().iter().map(|s| &**s))),
            _ => Err(Error::invalid(format!("\"layer\" is a name or a number from 1 to {}", list.len()))),
        }
    };
    match p.action {
        Action::Add | Action::Set => {
            if p.layers.is_empty() { return Err(Error::invalid("\"layers\" is empty, for example [{\"look\": \"iron\", \"mask\": \"edges\"}]")) }
            if p.action == Action::Set { list.clear() }
            list.extend(p.layers.clone());
        }
        Action::Remove => { let i = which(&list)?; list.remove(i); }
        Action::Move => { let i = which(&list)?; let l = list.remove(i); let to = p.to.ok_or_else(|| Error::invalid("\"to\" is the new number of the layer"))?.clamp(1, list.len() + 1); list.insert(to - 1, l); }
        Action::Clear => list.clear(),
        Action::List => {}
    }
    if list.len() > 16 { return Err(Error::invalid("16 layers are the most; bake the lower ones into a texture first")) }
    let users: Vec<String> = s.doc.objects.keys().filter(|o| wear::on(&s.doc, o).iter().any(|m| *m == name)).cloned().collect();
    if !list.is_empty() {
        let (width, reach) = wear::sizes(s, &name, None)?;
        put_on(s, &mut tree, &shader, &list, width, reach, users.first().map(|s| &**s))?;
    }
    tree.arrange();
    s.doc.material_mut(&name)?.node_tree = tree;
    if !old_wear.is_empty() {
        let mut q = Value::Object(old_wear);
        q["material"] = json!(name);
        s.sub("material.wear", q)?;
    }
    let mut r = json!({ "material": name, "layers": told(&list) });
    if p.picture.unwrap_or(true) && !users.is_empty() {
        let focus = match &p.objects { Some(o) => s.targets(Some(o))?, None => users.into_iter().take(8).collect() };
        let doc = s.doc.clone();
        let pics = [("FRONT", vec3(-0.55, -1.0, 0.42)), ("BACK", vec3(0.6, 1.0, 0.5))].map(|(n, from)| (n.to_string(), pictures::shot(s, &doc, &pictures::Shot { focus: focus.clone(), from, width: 480, height: 480, samples: 32 })));
        r["picture"] = json!(pictures::store(&pictures::sheet(&pics, 2), None, "layers")?);
    }
    Ok(r)
}
fn title(l: &Layer, i: usize) -> String {
    l.name.clone().or(l.look.clone()).unwrap_or_else(|| format!("Layer {}", i + 1))
}
fn told(l: &[Layer]) -> Value {
    l.iter().enumerate().map(|(i, l)| { let mut v = serde_json::to_value(l).unwrap_or_default(); v["number"] = json!(i + 1); v["name"] = json!(title(l, i)); if let Some(c) = l.color { v["color"] = json!(c.0.map(num)) } short(&mut v); v }).collect()
}
/// 0.4, not 0.4000000059604645
fn short(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => *v = json!((n.as_f64().unwrap_or(0.0) * 1e5).round() / 1e5),
        Value::Array(a) => a.iter_mut().for_each(short),
        Value::Object(o) => o.values_mut().for_each(short),
        _ => {}
    }
}
/// The layers that a material remembers.
fn stack(t: &NodeTree) -> Vec<Layer> {
    t.nodes.get(STACK).and_then(|n| serde_json::from_str::<Value>(&n.label).ok()).and_then(|v| serde_json::from_value(v["layers"].clone()).ok()).unwrap_or_default()
}
/// The material without its layers, and what they were.
fn take_off(t: &mut NodeTree, shader: &str) -> Result<Vec<Layer>> {
    let list = stack(t);
    let Some(base) = t.nodes.get(STACK).and_then(|n| serde_json::from_str::<Value>(&n.label).ok()).map(|v| v["base"].clone()) else { return Ok(list) };
    for n in t.nodes.keys().filter(|n| **n == STACK || n.starts_with("Layer ")).cloned().collect::<Vec<_>>() { t.remove(&n); }
    for (input, from) in base.as_object().into_iter().flatten() {
        match from.as_array() {
            Some(l) => { let at = |i: usize| l[i].as_str().unwrap_or_default().to_string(); if t.nodes.contains_key(&at(0)) { t.link(&at(0), &at(1), shader, input)? } }
            None => t.unlink(shader, input),
        }
    }
    Ok(list)
}

fn put_on(s: &mut Session, t: &mut NodeTree, shader: &str, list: &[Layer], width: f32, reach: f32, first: Option<&str>) -> Result<()> {
    let mut base = serde_json::Map::new();
    // what feeds each channel so far: a socket, or nothing when it is a plain number
    let mut now: Vec<Option<(String, String)>> = vec![];
    for (input, _) in CHANNELS {
        let l = t.input_link(shader, input).map(|l| (l.from_node.clone(), l.from_socket.clone()));
        now.push(l);
    }
    let mut changed = [false; CHANNELS.len()];
    for (i, l) in list.iter().enumerate() {
        for (k, v, most) in [("amount", l.amount, 1.0), ("opacity", l.opacity, 1.0), ("roughness", l.roughness, 1.0), ("metallic", l.metallic, 1.0)] { if let Some(v) = v { if !(0.0..=most).contains(&v) { return Err(Error::invalid(format!("\"{k}\" of layer {} is {v}; 0 to 1 is possible", i + 1))) } } }
        // ---- the look of the layer, as a material of its own
        let mut m = match &l.look {
            Some(n) if s.doc.materials.contains_key(n) => (**s.doc.material(n)?).clone(),
            Some(n) if material::presets().contains_key(n) => material::from_preset_along(n, l.color.map(|c| c.0), l.scale.unwrap_or(1.0), first.map_or(material::Axis::X, |o| material::longest(&s.doc, o)))?,
            Some(n) => { let all: Vec<String> = s.doc.materials.keys().cloned().chain(material::presets().keys().cloned()).collect(); return Err(Error::not_found("material or preset", n, all.iter().map(|s| &**s))) }
            None if l.color.is_none() && l.roughness.is_none() && l.metallic.is_none() && l.emission.is_none() => return Err(Error::invalid(format!("layer {} looks like nothing: give \"look\", \"color\", \"roughness\" or \"metallic\"", i + 1))),
            None => Material { node_tree: { let mut t = NodeTree::principled(); if let Some(c) = l.color { let n = t.main_shader().unwrap(); t.nodes[&n].set_input("Base Color", &json!(c))?; } t }, ..Material::default() },
        };
        let own = m.node_tree.main_shader().filter(|n| m.node_tree.nodes[n].kind == "ShaderNodeBsdfPrincipled").ok_or_else(|| Error::invalid(format!("\"{}\" has no Principled shader and cannot be a layer", l.look.clone().unwrap_or_default())))?;
        // layers and wear of the other material stay its own affair, but count as its look
        if let (Some(_), Some(c), false) = (&l.look, l.color, l.look.as_ref().is_some_and(|n| material::presets().contains_key(n) && !s.doc.materials.contains_key(n))) { m.node_tree.unlink(&own, "Base Color"); m.node_tree.nodes[&own].set_input("Base Color", &json!(c))?; }
        for (k, v) in [("Roughness", l.roughness), ("Metallic", l.metallic)] { if let Some(v) = v { m.node_tree.unlink(&own, k); m.node_tree.nodes[&own].set_input(k, &json!(v))?; } }
        if let Some(c) = l.emission { m.node_tree.nodes[&own].set_input("Emission Color", &json!(c))?; m.node_tree.nodes[&own].set_input("Emission Strength", &json!(1.0))?; }
        // a plain colour changes only the colour
        let only: Option<Vec<&str>> = l.look.is_none().then(|| [("Base Color", l.color.is_some()), ("Roughness", l.roughness.is_some() || l.color.is_some()), ("Metallic", l.metallic.is_some() || l.color.is_some()), ("Emission Color", l.emission.is_some()), ("Emission Strength", l.emission.is_some())].into_iter().filter(|x| x.1).map(|x| x.0).collect());

        let g = &mut Net { t, first: format!("Layer {}", i + 1) };
        // ---- its nodes, renamed
        let mut names: IndexMap<String, String> = IndexMap::new();
        for (k, x) in &m.node_tree.nodes {
            if *k == own || x.kind == "ShaderNodeOutputMaterial" { continue }
            let new = unique_name(&format!("Layer {} {k}", i + 1), |x| g.t.nodes.contains_key(x));
            let mut x = x.clone();
            x.label.clear();
            g.t.nodes.insert(new.clone(), x);
            names.insert(k.clone(), new);
        }
        for k in &m.node_tree.links { if let (Some(a), Some(b)) = (names.get(&k.from_node), names.get(&k.to_node)) { g.t.link(a, &k.from_socket, b, &k.to_socket)?; } }

        // ---- where
        let mut all: Vec<Mask> = vec![];
        match &l.mask { Some(m) => flat(m, &mut all), None => {} }
        if let Some(k) = l.only { all.push(plain(k)) }
        let amount = l.amount.unwrap_or(0.5);
        let mut mask: Option<Out> = None;
        for m in &all {
            let Some(o) = masked(s, g, m, amount, width, reach, first)? else { continue };
            mask = Some(match mask { None => o, Some(a) => g.math("Both", "MULTIPLY", In::From(a), In::From(o))? });
        }
        let opacity = l.opacity.unwrap_or(1.0);
        let t_in = match &mask { None => n(opacity), Some(m) if opacity < 1.0 => In::From(g.math("Opacity", "MULTIPLY", In::From(m.clone()), n(opacity))?), Some(m) => In::From(m.clone()) };

        // ---- channel by channel
        for (c, (input, kind)) in CHANNELS.iter().enumerate() {
            if only.as_ref().is_some_and(|o| !o.contains(input)) { continue }
            let new_link = m.node_tree.input_link(&own, input).and_then(|l| Some((names.get(&l.from_node)?.clone(), l.from_socket.clone())));
            let value = |t: &NodeTree, sh: &str| t.nodes[sh].inputs.get(*input).cloned();
            if new_link.is_none() && now[c].is_none() && (*input == "Normal" || value(&m.node_tree, &own) == value(g.t, shader) && !changed[c]) { continue }
            if !changed[c] {
                base.insert(input.to_string(), match &now[c] { Some((a, b)) => json!([a, b]), None => Value::Null });
                changed[c] = true;
            }
            let x = g.node(&format!("Mix {input}"), "ShaderNodeMix", json!({ "data_type": kind }), &[("Factor", t_in.clone())])?;
            let flat_normal = |g: &mut Net| -> Result<(String, String)> { let n = unique_name(&format!("{} Plain Normal", g.first), |x| g.t.nodes.contains_key(x)); g.t.nodes.insert(n.clone(), Node::new("ShaderNodeNewGeometry")?); Ok((n, "Normal".into())) };
            for (socket, from, v) in [("A", now[c].clone(), value(g.t, shader)), ("B", new_link, value(&m.node_tree, &own))] {
                match from {
                    Some((a, b)) => g.t.link(&a, &b, &x, socket)?,
                    None if *input == "Normal" => { let (a, b) = flat_normal(g)?; g.t.link(&a, &b, &x, socket)?; }
                    None => if let Some(v) = v { let v = match (v, *kind) { (SocketValue::Color(c), _) => SocketValue::Color(c), (v, _) => { let f = v.as_f32(); SocketValue::Color([f, f, f, 1.0]) } }; g.t.nodes[&x].inputs.insert(socket.into(), v); }
                }
            }
            now[c] = Some((x, "Result".into()));
        }
        if let (Some(h), Some(m)) = (l.height.filter(|h| *h != 0.0), &mask) {
            if !(-1.0..=1.0).contains(&h) { return Err(Error::invalid("\"height\" is in metres: 0.0005 is a coat of paint, 0.005 a weld")) }
            let c = CHANNELS.iter().position(|c| c.0 == "Normal").unwrap();
            if !changed[c] { base.insert("Normal".into(), match &now[c] { Some((a, b)) => json!([a, b]), None => Value::Null }); changed[c] = true }
            let b = g.node("Step", "ShaderNodeBump", json!({ "invert": h < 0.0 }), &[("Strength", n(1.0)), ("Distance", n(h.abs())), ("Height", In::From(m.clone()))])?;
            if let Some((a, o)) = &now[c] { g.t.link(a, o, &b, "Normal")?; }
            now[c] = Some((b, "Normal".into()));
        }
    }
    for (c, (input, _)) in CHANNELS.iter().enumerate() { if let (true, Some((a, b))) = (changed[c], &now[c]) { t.link(a, b, shader, input)?; } }
    let mut keep = Node::new("ShaderNodeValue")?;
    keep.label = json!({ "base": base, "layers": list }).to_string();
    t.nodes.insert(STACK.into(), keep);
    Ok(())
}
fn plain(kind: MaskKind) -> Mask {
    Mask { kind, width: None, angle: None, sharp: None, ragged: None, invert: false, seed: None, channel: None, image: None }
}
fn flat(m: &Masks, to: &mut Vec<Mask>) {
    match m { Masks::Kind(k) => to.push(plain(*k)), Masks::One(m) => to.push(m.clone()), Masks::All(l) => l.iter().for_each(|m| flat(m, to)) }
}
/// A mask as nodes: 1 where the layer is. `None` = everywhere.
fn masked(s: &mut Session, g: &mut Net, m: &Mask, amount: f32, width: f32, reach: f32, first: Option<&str>) -> Result<Option<Out>> {
    use MaskKind::*;
    if m.width.is_some_and(|w| !(w > 0.0 && w < 1000.0)) { return Err(Error::invalid("the \"width\" of a mask is in metres and more than 0")) }
    let (coord, geo) = (g.node("Coordinates", "ShaderNodeTexCoord", json!({}), &[])?, g.node("Geometry", "ShaderNodeNewGeometry", json!({}), &[])?);
    let seed = m.seed.unwrap_or(0.0);
    let at: Out = (g.node("Place", "ShaderNodeVectorMath", json!({ "operation": "ADD" }), &[("Vector", In::From((coord.clone(), "Object"))), ("Vector_001", In::Is(json!([seed * 7.31 + 1.7, seed * 3.17, seed * 5.93])))])?, "Vector");
    let wide = m.width.unwrap_or(match m.kind { Edges => width * 2.2, Corners => reach, Ground => reach * 4.0, Patches => reach * 2.0, Streaks => reach * 0.5, Scratches => width * 0.25, Stripes | Checks => reach * 1.2, _ => reach });
    let along = |g: &mut Net, o: Out| -> Result<Out> { let x = g.node("Axes", "ShaderNodeSeparateXYZ", json!({}), &[("Vector", In::From(o))])?; Ok((x, "Z")) };
    // how much each place wants it, 0..1
    let want: Out = match m.kind {
        All => return Ok(m.invert.then(|| g.math("None", "MULTIPLY", n(0.0), n(0.0))).transpose()?),
        Edges | Corners => {
            let ao = g.node("Hidden", "ShaderNodeAmbientOcclusion", json!({ "samples": 16, "inside": m.kind == Edges }), &[("Distance", n(wide))])?;
            g.node("Open", "ShaderNodeMapRange", json!({}), &[("Value", In::From((ao, "AO"))), ("From Min", n(1.0)), ("From Max", n(0.5)), ("To Min", n(0.0)), ("To Max", n(1.0))]).map(|x| (x, "Result"))?
        }
        Top | Below => { let z = along(g, (geo.clone(), "Normal"))?; let z = if m.kind == Below { g.math("Down", "MULTIPLY", In::From(z), n(-1.0))? } else { z }; z }
        Ground => { let z = along(g, (geo.clone(), "Position"))?; g.node("Height", "ShaderNodeMapRange", json!({}), &[("Value", In::From(z)), ("From Min", n(0.0)), ("From Max", n(wide * 2.0)), ("To Min", n(1.0)), ("To Max", n(0.0))]).map(|x| (x, "Result"))? }
        Patches => { let o = g.noise("Patches", &at, 1.0 / wide, 5.0)?; g.node("Spread", "ShaderNodeMapRange", json!({}), &[("Value", In::From(o)), ("From Min", n(0.28)), ("From Max", n(0.72)), ("To Min", n(0.0)), ("To Max", n(1.0))]).map(|x| (x, "Result"))? }
        Streaks => {
            let long = g.node("Stretch", "ShaderNodeMapping", json!({}), &[("Vector", In::From((geo.clone(), "Position"))), ("Location", In::Is(json!([seed * 3.3, seed * 1.9, 0]))), ("Scale", In::Is(json!([1.0 / wide, 1.0 / wide, 0.05 / wide])))])?;
            let o = g.noise("Streaks", &(long, "Vector"), 1.0, 3.0)?;
            let o = g.node("Spread", "ShaderNodeMapRange", json!({}), &[("Value", In::From(o)), ("From Min", n(0.32)), ("From Max", n(0.7)), ("To Min", n(0.0)), ("To Max", n(1.0))]).map(|x| (x, "Result"))?;
            let z = along(g, (geo.clone(), "Normal"))?;
            let up = g.math("Upright", "ABSOLUTE", In::From(z), n(0.0))?;
            let side = g.step("Sides", In::From(up), 0.75, 0.3, 1.0)?;
            g.math("On Sides", "MULTIPLY", In::From(o), In::From(side))?
        }
        Scratches => {
            let a = m.angle.unwrap_or(25.0);
            let mut best: Option<Out> = None;
            for (k, turn) in [(1.0, a), (0.6, a + 67.0)] {
                let long = g.node("Stretch", "ShaderNodeMapping", json!({}), &[("Vector", In::From(at.clone())), ("Rotation", In::Is(json!([0.3 * k, 0.25 * k, turn.to_radians()]))), ("Scale", In::Is(json!([0.004 / wide, 0.16 / wide * k, 0.16 / wide * k])))])?;
                let o = g.noise("Lines", &(long, "Vector"), 1.0, 0.0)?;
                let d = g.math("Middle", "SUBTRACT", In::From(o), n(0.5))?;
                let d = g.math("Away", "ABSOLUTE", In::From(d), n(0.0))?;
                let o = g.node("Thin", "ShaderNodeMapRange", json!({}), &[("Value", In::From(d)), ("From Min", n(0.0)), ("From Max", n(0.03)), ("To Min", n(1.0)), ("To Max", n(0.0))]).map(|x| (x, "Result"))?;
                best = Some(match best { None => o, Some(b) => g.math("Either", "MAXIMUM", In::From(b), In::From(o))? });
            }
            // not everywhere: in bundles
            let o = g.noise("Bundles", &at, 0.05 / wide, 1.0)?;
            let o = g.step("Bundle", In::From(o), 0.46, 0.6, 1.0)?;
            g.math("Scratches", "MULTIPLY", In::From(best.unwrap()), In::From(o))?
        }
        Stripes => {
            // across the two longest sides of the thing
            let size = first.map(|f| s.bounds(f).map(|b| b.size())).transpose()?.unwrap_or(Vec3::ONE);
            let a = m.angle.unwrap_or(0.0).to_radians();
            let (u, v) = if size.z > size.x.min(size.y) { (if size.x >= size.y { Vec3::X } else { Vec3::Y }, Vec3::Z) } else { (Vec3::X, Vec3::Y) };
            let d = (u * a.cos() + v * a.sin()) / (wide * 2.0);
            let o = g.node("Across", "ShaderNodeVectorMath", json!({ "operation": "DOT_PRODUCT" }), &[("Vector", In::From(at.clone())), ("Vector_001", In::Is(json!(d.to_array())))])?;
            let o = g.math("Repeat", "FRACT", In::From((o, "Value")), n(0.0))?;
            let o = g.math("Centre", "SUBTRACT", In::From(o), n(0.5))?;
            let o = g.math("Distance", "ABSOLUTE", In::From(o), n(0.0))?;
            g.math("Stripe", "MULTIPLY_ADD", In::From(o), n(-2.0)).and_then(|x| { g.t.nodes[&x.0].set_input("Value_002", &json!(1.0))?; Ok(x) })?
        }
        Checks => { let c = g.node("Checks", "ShaderNodeTexChecker", json!({}), &[("Vector", In::From(at.clone())), ("Scale", n(1.0 / wide))])?; (c, "Fac") }
        Painted => {
            let c = g.node("Painted", "ShaderNodeVertexColor", json!({}), &[])?;
            match m.channel.as_deref() {
                Some("alpha") => (c, "Alpha"),
                x => {
                    let x = match x { None => None, Some("red") => Some("Red"), Some("green") => Some("Green"), Some("blue") => Some("Blue"), Some(o) => return Err(Error::not_found("channel", o, ["red", "green", "blue", "alpha"])) };
                    match x { Some(x) => { let d = g.node("Channel", "ShaderNodeSeparateColor", json!({}), &[("Color", In::From((c, "Color")))])?; (d, x) } None => { let d = g.node("Brightness", "ShaderNodeRGBToBW", json!({}), &[("Color", In::From((c, "Color")))])?; (d, "Val") } }
                }
            }
        }
        Picture => {
            let f = m.image.as_ref().ok_or_else(|| Error::invalid("a \"picture\" mask needs \"image\": a file or an image of the document"))?;
            let image = if s.doc.images.contains_key(f) { f.clone() } else { s.sub("image.add", json!({ "path": f }))?["name"].as_str().map_or_else(|| f.clone(), String::from) };
            let solid = s.doc.image(&image).ok().and_then(|i| image::load_from_memory(&i.packed).ok()).is_none_or(|p| p.to_rgba8().pixels().all(|c| c[3] == 255));
            let x = g.node("Picture", "ShaderNodeTexImage", json!({ "image": image, "extension": "CLIP" }), &[("Vector", In::From((coord.clone(), "UV")))])?;
            if solid { let d = g.node("Brightness", "ShaderNodeRGBToBW", json!({}), &[("Color", In::From((x, "Color")))])?; (d, "Val") } else { (x, "Alpha") }
        }
    };
    // a pattern of its own needs no ragged border
    let exact = matches!(m.kind, Stripes | Checks | Painted | Picture);
    let ragged = m.ragged.unwrap_or(if exact || m.kind == Scratches { 0.0 } else { 0.5 }).clamp(0.0, 1.0);
    let soft = (1.0 - m.sharp.unwrap_or(if exact { 0.96 } else { 0.7 }).clamp(0.0, 1.0)) * 0.5 + 0.005;
    let mut v = want;
    if ragged > 0.0 {
        let o = g.noise("Ragged", &at, 2.5 / wide, 6.0)?;
        let o = g.math("Ragged Middle", "SUBTRACT", In::From(o), n(0.5))?;
        let k = g.math("Ragged Sum", "MULTIPLY_ADD", In::From(o), n(ragged * 1.5))?;
        g.t.link(&v.0, v.1, &k.0, "Value_002")?;
        v = k;
    }
    // the middle of a flat side stays free, also with a ragged border
    let line = if matches!(m.kind, Edges | Corners) { 0.95 - 0.85 * amount.clamp(0.0, 1.0) } else { 1.0 - amount.clamp(0.0, 1.0) };
    let o = g.step("Mask", In::From(v), line - soft, line + soft, 1.0)?;
    Ok(Some(if m.invert { g.math("Inverted", "SUBTRACT", n(1.0), In::From(o))? } else { o }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_go_on_and_come_off_again() {
        let mut s = Session::with(Doc::empty());
        s.call("object.add", json!({"type": "cube", "name": "Box", "size": 1})).unwrap();
        s.call("material.add", json!({"name": "M", "preset": "paint", "color": "#3060a0", "objects": "Box"})).unwrap();
        let before = s.doc.material("M").unwrap().node_tree.clone();
        let r = s.call("material.layers", json!({"objects": "Box", "picture": false, "layers": [{"look": "gold", "mask": "edges"}, {"name": "Lines", "color": "#101010", "mask": {"kind": "stripes", "width": 0.1, "angle": 45}, "only": "top", "height": 0.001}, {"look": "dirt", "mask": ["corners", {"kind": "top", "invert": true}], "amount": 0.4}]})).unwrap().result;
        assert_eq!(r["layers"].as_array().unwrap().len(), 3);
        let t = &s.doc.material("M").unwrap().node_tree;
        let sh = t.main_shader().unwrap();
        for c in ["Base Color", "Roughness", "Metallic", "Normal"] { assert!(t.input_link(&sh, c).is_some(), "{c}") }
        // wear over layers, layers changed under the wear
        s.call("material.wear", json!({"objects": "Box", "amount": 0.5})).unwrap();
        let r = s.call("material.layers", json!({"material": "M", "action": "remove", "layer": "Lines", "picture": false})).unwrap().result;
        assert_eq!(r["layers"].as_array().unwrap().len(), 2);
        assert!(s.doc.material("M").unwrap().node_tree.nodes.contains_key("Wear Color"));
        s.call("material.layers", json!({"material": "M", "action": "move", "layer": 2, "to": 1, "picture": false})).unwrap();
        assert_eq!(s.call("material.layers", json!({"material": "M", "action": "list"})).unwrap().result["layers"][0]["name"], "dirt");
        s.call("material.wear", json!({"material": "M", "amount": 0})).unwrap();
        s.call("material.layers", json!({"material": "M", "action": "clear", "picture": false})).unwrap();
        let after = &s.doc.material("M").unwrap().node_tree;
        assert_eq!(before.nodes.keys().collect::<IndexSet<_>>(), after.nodes.keys().collect::<IndexSet<_>>());
        let links = |t: &NodeTree| t.links.iter().map(|l| format!("{}.{}>{}.{}", l.from_node, l.from_socket, l.to_node, l.to_socket)).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(links(&before), links(after));
        let e = s.call("material.layers", json!({"material": "M", "layers": [{"look": "golden"}]})).unwrap_err().to_string();
        assert!(e.contains("gold"), "{e}");
    }
}
