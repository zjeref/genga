//! `material.wear`: age that follows the shape. Bright edges, dirt in corners, dust on top, streaks of
//! rain, rust, moss and chipped paint, as nodes between a material and its shader: pictures show it at once,
//! asset.finish and mesh.bake write it into the textures.

use super::material::{materials, presets};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("material.wear", wear);
}

/// Make a material worn and old, where a real thing would be: worn edges, dirt in corners and at the foot, dust on top, rain streaks, rust, moss, chipped paint. `{"objects": "Crate", "amount": 0.4}` is enough; 0 is new (and takes it away), 0.3 used, 0.6 old, 1 ruined.
///
/// Call it after the objects have the material: the width of the edges follows their size. Calling it again changes only what is given. It works with every material; what comes out at the edges depends on what it is made of (`like`).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Wear {
    /// material or list of materials
    material: Option<Names>,
    /// or: all materials of these objects
    objects: Option<Names>,
    /// 0 new .. 1 ruined; sets everything below that is not given
    amount: Option<f32>,
    /// default: found out from the material
    like: Option<Like>,
    /// what lies under paint: "metal" (default), "wood" or "stone"
    under: Option<Under>,
    /// 0..1: bright, rubbed edges
    edges: Option<f32>,
    /// 0..1, paint: flakes that have come off
    chips: Option<f32>,
    /// 0..1: dark dirt in corners and gaps
    dirt: Option<f32>,
    /// 0..1: mud at the foot, up to half a metre above the ground
    ground: Option<f32>,
    /// 0..1: dust on what looks up
    dust: Option<f32>,
    /// 0..1: dark streaks down the sides
    rain: Option<f32>,
    /// 0..1, metal and paint on metal
    rust: Option<f32>,
    /// 0..1: moss on top and in corners
    moss: Option<f32>,
    /// width of a worn edge, metres; default: from the size of the objects. Stains are six times as large
    width: Option<f32>,
    /// another number = other spots
    seed: Option<f32>,
    /// other colours: {"dirt": "#3a2f22", "dust": .., "rust": .., "moss": .., "edges": .., "under": .., "rain": ..}
    #[serde(default)]
    colors: serde_json::Map<String, Value>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Like {
    Wood,
    Metal,
    Paint,
    Stone,
    Cloth,
    /// leather, plastic, bone and everything else
    Plain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Under {
    Metal,
    Wood,
    Stone,
}
const LEVELS: [&str; 8] = ["edges", "chips", "dirt", "ground", "dust", "rain", "rust", "moss"];
const COLORS: [(&str, &str); 7] = [("dirt", "#2a2018"), ("dust", "#a89b86"), ("rust", "#643116"), ("moss", "#4d5a26"), ("edges", ""), ("under", ""), ("rain", "#1f1a15")];

fn wear(s: &mut Session, p: Wear) -> Result<Value> {
    let mut list: Vec<String> = vec![];
    if let Some(m) = &p.material { list.extend(materials(&s.doc, m)?) }
    if let Some(o) = &p.objects {
        for n in s.targets(Some(o))?.iter().flat_map(|n| s.doc.with_descendants(n)) {
            // a flame or a light panel does not age, the lamp around it does
            let ages = |m: &String| s.doc.materials.get(m).is_some_and(|m| m.node_tree.main_shader().is_some_and(|n| m.node_tree.nodes[&n].kind == "ShaderNodeBsdfPrincipled"));
            list.extend(on(&s.doc, &n).into_iter().filter(ages))
        }
    }
    list.sort();
    list.dedup();
    if list.is_empty() { return Err(Error::invalid("nothing to wear: pass \"material\", or \"objects\" that have materials")) }
    let mut given = serde_json::Map::new();
    let all: [(&str, Option<f32>); 11] = [("amount", p.amount), ("edges", p.edges), ("chips", p.chips), ("dirt", p.dirt), ("ground", p.ground), ("dust", p.dust), ("rain", p.rain), ("rust", p.rust), ("moss", p.moss), ("width", p.width), ("seed", p.seed)];
    for (k, v) in all {
        let Some(v) = v else { continue };
        let ok = match k { "width" => v > 0.0 && v < 10.0, "seed" => v.is_finite(), _ => (0.0..=1.0).contains(&v) };
        if !ok { return Err(Error::invalid(format!("\"{k}\" is {v}; {}", if k == "width" { "it is in metres and more than 0, for example 0.01" } else { "0 to 1 is possible: 0 new, 0.3 used, 0.6 old, 1 ruined" }))) }
        given.insert(k.into(), json!(v));
    }
    if let Some(l) = p.like { given.insert("like".into(), json!(l)); }
    if let Some(l) = p.under { given.insert("under".into(), json!(l)); }
    let mut colors = serde_json::Map::new();
    for (k, v) in &p.colors {
        if !COLORS.iter().any(|c| c.0 == k) { return Err(Error::not_found("colour", k, COLORS.map(|c| c.0))) }
        colors.insert(k.clone(), json!(color::parse_color(v)?));
    }
    if given.is_empty() && colors.is_empty() { given.insert("amount".into(), json!(0.35)); }
    let mut out = serde_json::Map::new();
    for name in list {
        let mut tree = s.doc.material(&name)?.node_tree.clone();
        let mut all = take_off(&mut tree)?;
        let mut c = all.remove("colors").and_then(|c| c.as_object().cloned()).unwrap_or_default();
        // a new amount starts afresh, single values stay when only others change
        if given.contains_key("amount") { LEVELS.iter().for_each(|k| { all.shift_remove(*k); }) }
        all.extend(given.clone());
        c.extend(colors.clone());
        let size = all.get("width").and_then(|v| v.as_f64()).map(|v| v as f32);
        let (width, reach) = sizes(s, &name, size)?;
        let like = all.get("like").and_then(|l| serde_json::from_value(l.clone()).ok()).unwrap_or_else(|| kind_of(&tree));
        let levels = levels(&all, like);
        if levels.iter().any(|l| *l > 0.0) { put_on(&mut tree, like, &all, &levels, &c, width, reach)?; }
        let shown: serde_json::Map<String, Value> = LEVELS.iter().zip(levels).filter(|l| l.1 > 0.0).map(|(k, v)| (k.to_string(), super::num(v))).collect();
        out.insert(name.clone(), json!({ "like": like, "wear": shown, "width": super::num(width) }));
        tree.arrange();
        s.doc.material_mut(&name)?.node_tree = tree;
    }
    Ok(json!({ "materials": out }))
}
/// Materials that an object shows.
pub(super) fn on(d: &Doc, object: &str) -> Vec<String> {
    let Some(o) = d.objects.get(object) else { return vec![] };
    let own = match &o.data { ObjectData::Mesh(m) => d.meshes.get(m).map(|m| m.materials.clone()), _ => None }.unwrap_or_default();
    o.materials.iter().chain(&own).flatten().filter(|m| d.materials.contains_key(*m)).cloned().collect()
}
/// How wide worn edges are, and how far dirt reaches out of a corner.
pub(super) fn sizes(s: &mut Session, material: &str, width: Option<f32>) -> Result<(f32, f32)> {
    let users: Vec<String> = s.doc.objects.keys().filter(|n| on(&s.doc, n).iter().any(|m| m == material)).cloned().collect();
    let (mut whole, mut thin) = (Aabb::EMPTY, vec![]);
    for n in &users {
        let b = s.bounds(n)?;
        let z = b.size();
        if z.max_element() > 0.0 { whole = whole.union(&b); thin.push(z.min_element()) }
    }
    thin.sort_by(f32::total_cmp);
    let span = if thin.is_empty() { 1.0 } else { whole.size().length() };
    let thin = thin.get(thin.len() / 2).copied().unwrap_or(0.1).max(span * 0.004);
    let auto = (span * 0.011).min(thin * 0.35).max(span * 0.002);
    // a given width is the measure for everything, so that equal materials of different things stay equal
    Ok(match width { Some(w) => (w, w * 6.0), None => (auto, (span * 0.06).max(auto * 2.0)) })
}
/// What a material is made of: by the preset it came from, else by its numbers.
pub(super) fn kind_of(t: &NodeTree) -> Like {
    let name = presets().iter().filter_map(|(k, p)| Some((k, p["nodes"].as_object()?))).filter(|(_, n)| n.len() > 3 && n.keys().all(|k| t.nodes.contains_key(k))).max_by_key(|(_, n)| n.len()).map(|(k, _)| k.as_str());
    match name {
        Some("wood" | "wood_floor" | "timber") => return Like::Wood,
        Some("stone" | "cut_stone" | "concrete" | "brick" | "marble" | "asphalt" | "tiles" | "plaster") => return Like::Stone,
        Some("fabric" | "velvet" | "cloth") => return Like::Cloth,
        Some("iron" | "rust" | "brushed_metal") => return Like::Metal,
        Some("paint" | "car_paint") => return Like::Paint,
        _ => {}
    }
    let Some(m) = t.main_shader() else { return Like::Plain };
    if t.input_link(&m, "Metallic").is_none() && t.nodes[&m].inputs.get("Metallic").is_some_and(|v| v.as_f32() > 0.5) { Like::Metal } else { Like::Plain }
}
fn levels(all: &serde_json::Map<String, Value>, like: Like) -> [f32; 8] {
    let a = all.get("amount").and_then(|a| a.as_f64()).unwrap_or(0.0) as f32;
    let late = |from: f32| ((a - from) / (1.0 - from)).max(0.0);
    let on_metal = all.get("under").is_none_or(|u| u == "metal");
    //                     edges    chips     dirt     ground   dust      rain     rust       moss
    let usual = match like {
        Like::Wood =>  [a * 0.9, 0.0,      a * 0.9, a * 0.5, a * 0.35, a * 0.4, 0.0,       late(0.4)],
        Like::Metal => [a * 0.9, 0.0,      a * 0.8, a * 0.3, a * 0.2,  a * 0.3, late(0.15), 0.0],
        Like::Paint => [a,       a,        a * 0.8, a * 0.5, a * 0.3,  a * 0.6, if on_metal { late(0.1) } else { 0.0 }, 0.0],
        Like::Stone => [a * 0.8, 0.0,      a,       a * 0.6, a * 0.3,  a * 0.7, 0.0,       late(0.3)],
        Like::Cloth => [0.0,     0.0,      a,       a * 0.6, a * 0.5,  0.0,     0.0,       0.0],
        Like::Plain => [a * 0.7, 0.0,      a * 0.8, a * 0.4, a * 0.4,  a * 0.3, 0.0,       0.0],
    };
    std::array::from_fn(|i| all.get(LEVELS[i]).and_then(|v| v.as_f64()).map_or(usual[i], |v| v as f32))
}

// ---------------------------------------------------------------- nodes

const FIRST: &str = "Wear";
/// Shader input, the node that holds what fed it before, and that node's input.
const CHANNELS: [(&str, &str, &str); 4] = [("Base Color", "Wear Color", "A"), ("Roughness", "Wear Roughness", "Value"), ("Metallic", "Wear Metallic", "Value"), ("Normal", "Wear Normal", "Normal")];

/// Remove the wear of an earlier call and return its settings.
pub(super) fn take_off(t: &mut NodeTree) -> Result<serde_json::Map<String, Value>> {
    let Some(shader) = t.main_shader() else { return Ok(Default::default()) };
    let mut old = serde_json::Map::new();
    for (input, node, socket) in CHANNELS {
        let Some(n) = t.nodes.get(node).cloned() else { continue };
        if input == "Base Color" { old = serde_json::from_str(&n.label).unwrap_or_default(); }
        let from = t.input_link(node, socket).cloned();
        t.unlink(&shader, input);
        match from {
            Some(l) => t.link(&l.from_node, &l.from_socket, &shader, input)?,
            None => if let Some(v) = n.inputs.get(socket).filter(|_| input != "Normal") { t.nodes[&shader].inputs.insert(input.into(), v.clone()); },
        }
    }
    for n in t.nodes.keys().filter(|n| n.starts_with(FIRST)).cloned().collect::<Vec<_>>() { t.remove(&n); }
    Ok(old)
}
/// A node and one of its outputs.
pub(super) type Out = (String, &'static str);
/// Adds nodes whose names begin with the same word, so that they can be taken off again.
pub(super) struct Net<'a> {
    pub t: &'a mut NodeTree,
    pub first: String,
}
impl Net<'_> {
    pub fn node(&mut self, name: &str, kind: &str, props: Value, inputs: &[(&str, In)]) -> Result<String> {
        let mut n = Node::new(kind)?;
        for (k, v) in props.as_object().into_iter().flatten() { n.set_prop(k, v)?; }
        for (k, v) in inputs { if let In::Is(v) = v { n.set_input(k, v)?; } }
        let name = unique_name(&format!("{} {name}", self.first), |x| self.t.nodes.contains_key(x));
        self.t.nodes.insert(name.clone(), n);
        for (k, v) in inputs { if let In::From(o) = v { self.t.link(&o.0, o.1, &name, k)?; } }
        Ok(name)
    }
    pub fn math(&mut self, name: &str, op: &str, a: In, b: In) -> Result<Out> {
        Ok((self.node(name, "ShaderNodeMath", json!({ "operation": op }), &[("Value", a), ("Value_001", b)])?, "Value"))
    }
    /// 0 below `lo`, 1 above `hi`, soft between; the other way round when `lo` is larger.
    pub fn step(&mut self, name: &str, v: In, lo: f32, hi: f32, to: f32) -> Result<Out> {
        let (a, b, x, y) = if lo <= hi { (lo, hi, 0.0, to) } else { (hi, lo, to, 0.0) };
        Ok((self.node(name, "ShaderNodeMapRange", json!({ "interpolation_type": "SMOOTHSTEP" }), &[("Value", v), ("From Min", n(a)), ("From Max", n(b.max(a + 1e-4))), ("To Min", n(x)), ("To Max", n(y))])?, "Result"))
    }
    pub fn noise(&mut self, name: &str, at: &Out, scale: f32, detail: f32) -> Result<Out> {
        Ok((self.node(name, "ShaderNodeTexNoise", json!({}), &[("Vector", In::From(at.clone())), ("Scale", n(scale)), ("Detail", n(detail)), ("Roughness", n(0.62))])?, "Fac"))
    }
    fn mix(&mut self, name: &str, t: &Out, a: &Out, b: In, blend: &str) -> Result<Out> {
        Ok((self.node(name, "ShaderNodeMix", json!({ "blend_type": blend }), &[("Factor", In::From(t.clone())), ("A", In::From(a.clone())), ("B", b)])?, "Result"))
    }
    fn blend(&mut self, name: &str, t: &Out, a: &Out, b: f32) -> Result<Out> {
        let d = self.math(&format!("{name} To"), "SUBTRACT", n(b), In::From(a.clone()))?;
        Ok((self.node(name, "ShaderNodeMath", json!({ "operation": "MULTIPLY_ADD" }), &[("Value", In::From(t.clone())), ("Value_001", In::From(d)), ("Value_002", In::From(a.clone()))])?, "Value"))
    }
    /// A colour that is darker and lighter with a grain.
    fn tones(&mut self, name: &str, color: Value, grain: &Out, by: f32, from: f32) -> Result<Out> {
        let v = self.step(&format!("{name} Value"), In::From(grain.clone()), 0.3, 0.7, 1.0)?;
        let v = self.node(&format!("{name} Bright"), "ShaderNodeMath", json!({ "operation": "MULTIPLY_ADD" }), &[("Value", In::From(v)), ("Value_001", n(by)), ("Value_002", n(from))])?;
        Ok((self.node(&format!("{name} Tones"), "ShaderNodeHueSaturation", json!({}), &[("Color", In::Is(color)), ("Value", In::From((v, "Value")))])?, "Color"))
    }
}
#[derive(Clone)]
pub(super) enum In {
    Is(Value),
    From(Out),
}
pub(super) fn n(v: f32) -> In {
    In::Is(json!(v))
}

#[allow(clippy::too_many_arguments)]
fn put_on(t: &mut NodeTree, like: Like, all: &serde_json::Map<String, Value>, l: &[f32; 8], colors: &serde_json::Map<String, Value>, width: f32, reach: f32) -> Result<()> {
    let shader = t.main_shader().ok_or_else(|| Error::invalid("this material has no surface shader; start from material.add"))?;
    if t.nodes[&shader].kind != "ShaderNodeBsdfPrincipled" {
        return Err(Error::invalid("material.wear works on materials with a Principled shader; make one with material.add"));
    }
    let [edges, chips, dirt, ground, dust, rain, rust, moss] = *l;
    let own = |k: &str| colors.get(k).cloned();
    let color = |k: &str| own(k).unwrap_or_else(|| json!(COLORS.iter().find(|c| c.0 == k).unwrap().1));
    let mut set = all.clone();
    set.insert("colors".into(), json!(colors));

    // what fed the shader goes through one node each, so that it can be taken off again
    for (input, node, socket) in CHANNELS {
        let mut x = Node::new(match input { "Base Color" => "ShaderNodeMix", "Normal" => "ShaderNodeBump", _ => "ShaderNodeMath" })?;
        match input {
            "Base Color" => { x.set_input("Factor", &json!(0))?; x.label = Value::Object(set.clone()).to_string(); }
            "Normal" => {}
            _ => { x.set_prop("operation", &json!("ADD"))?; x.set_input("Value_001", &json!(0))?; }
        }
        let from = t.input_link(&shader, input).cloned();
        if from.is_none() && input != "Normal" { if let Some(v) = t.nodes[&shader].inputs.get(input) { x.inputs.insert(socket.into(), v.clone()); } }
        t.nodes.insert(node.into(), x);
        if let Some(f) = from { t.link(&f.from_node, &f.from_socket, node, socket)?; }
    }
    let (mut col, mut rough, mut metal): (Out, Out, Out) = (("Wear Color".into(), "Result"), ("Wear Roughness".into(), "Value"), ("Wear Metallic".into(), "Value"));
    let g = &mut Net { t, first: FIRST.into() };

    // where: place in the world, moved by the seed
    let geo = g.node("Geometry", "ShaderNodeNewGeometry", json!({}), &[])?;
    let seed = all.get("seed").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let coord = g.node("Coordinates", "ShaderNodeTexCoord", json!({}), &[])?;
    let moved = g.node("Seeded", "ShaderNodeVectorMath", json!({ "operation": "ADD" }), &[("Vector", In::From((coord, "Object"))), ("Vector_001", In::Is(json!([seed * 7.31, seed * 3.17, seed * 5.93])))])?;
    // many copies of one tile or board do not all get the same patch
    let each = g.node("Object", "ShaderNodeObjectInfo", json!({}), &[])?;
    let far = g.node("Own Place", "ShaderNodeVectorMath", json!({ "operation": "SCALE" }), &[("Vector", In::Is(json!([41.0, 23.0, 67.0]))), ("Scale", In::From((each, "Random")))])?;
    let at: Out = (g.node("Place", "ShaderNodeVectorMath", json!({ "operation": "ADD" }), &[("Vector", In::From((moved, "Vector"))), ("Vector_001", In::From((far, "Vector")))])?, "Vector");
    let xyz = g.node("Height", "ShaderNodeSeparateXYZ", json!({}), &[("Vector", In::From((geo.clone(), "Position")))])?;
    let facing = g.node("Facing", "ShaderNodeSeparateXYZ", json!({}), &[("Vector", In::From((geo.clone(), "Normal")))])?;
    // patterns get their size from the reach of the dirt, about a sixteenth of the thing
    let broad = g.noise("Broad", &at, 0.35 / reach, 5.0)?;
    let fine = g.noise("Fine", &at, 2.2 / reach, 6.0)?;
    let spots = g.math("Spots", "MULTIPLY_ADD", In::From(broad.clone()), n(0.55))?;
    g.t.nodes[&spots.0].set_input("Value_002", &json!(0.0))?;
    let half = g.math("Fine Half", "MULTIPLY", In::From(fine.clone()), n(0.45))?;
    g.t.link(&half.0, half.1, &spots.0, "Value_002")?;
    // 0 in the open, about half in a corner
    let open = g.node("Corners", "ShaderNodeAmbientOcclusion", json!({ "samples": 16 }), &[("Distance", n(reach))])?;
    let corner = g.math("Corner", "SUBTRACT", n(1.0), In::From((open, "AO")))?;
    let inside = g.node("Edges", "ShaderNodeAmbientOcclusion", json!({ "samples": 16, "inside": true }), &[("Distance", n(width))])?;
    let edge = g.math("Edge", "SUBTRACT", n(1.0), In::From((inside, "AO")))?;
    let mut height: Vec<(Out, f32)> = vec![];

    // metal below paint rusts first where water stays
    let mut bare: Option<Out> = None;
    if like == Like::Paint && (chips > 0.0 || edges > 0.0) {
        let e = g.math("Chip Edge", "MULTIPLY", In::From(edge.clone()), n(1.5 * edges.max(chips)))?;
        let sum = g.math("Chip Sum", "ADD", In::From(e), In::From(spots.clone()))?;
        let line = 0.81 - 0.27 * chips.max(edges * 0.5).powf(0.7);
        let chip = g.step("Chips", In::From(sum), line, line + 0.012, 1.0)?;
        let under = all.get("under").and_then(|u| u.as_str()).unwrap_or("metal");
        let tone = own("under").unwrap_or_else(|| json!(match under { "wood" => "#8a6a48", "stone" => "#8d877b", _ => "#77787b" }));
        col = g.mix("Bare Color", &chip, &col, In::Is(tone), "MIX")?;
        rough = g.blend("Bare Roughness", &chip, &rough, if under == "metal" { 0.42 } else { 0.85 })?;
        metal = g.blend("Bare Metallic", &chip, &metal, if under == "metal" { 1.0 } else { 0.0 })?;
        height.push((chip.clone(), -1.0));
        bare = Some(chip);
    } else if edges > 0.0 {
        // rubbed bright, broken up by the pattern
        let e = g.math("Edge Strong", "MULTIPLY", In::From(edge.clone()), n(1.3))?;
        let sum = g.math("Edge Sum", "ADD", In::From(e), In::From(spots.clone()))?;
        let line = if like == Like::Metal { 0.9 } else { 1.0 } - 0.42 * edges;
        let worn = g.step("Worn", In::From(sum), line - 0.08, line + 0.12, (0.35 + edges * 0.6).min(1.0))?;
        match own("edges") {
            Some(c) => col = g.mix("Edge Color", &worn, &col, In::Is(c), "MIX")?,
            None => {
                let (gain, grey) = match like { Like::Metal => (2.1, "#b9babd"), Like::Wood => (1.75, "#b08c62"), Like::Stone => (1.4, "#b5afa2"), _ => (1.4, "#b0aaa0") };
                let light = g.node("Edge Light", "ShaderNodeVectorMath", json!({ "operation": "SCALE" }), &[("Vector", In::From(col.clone())), ("Scale", n(gain))])?;
                let toned = g.node("Edge Tone", "ShaderNodeMix", json!({}), &[("Factor", n(0.4)), ("A", In::From((light, "Vector"))), ("B", In::Is(json!(grey)))])?;
                col = g.mix("Edge Color", &worn, &col, In::From((toned, "Result")), "MIX")?;
            }
        }
        rough = g.blend("Edge Roughness", &worn, &rough, match like { Like::Metal => 0.3, Like::Wood => 0.75, _ => 0.8 })?;
        height.push((worn, if like == Like::Metal { -0.15 } else { -0.4 }));
    }
    if rust > 0.0 {
        let wet = g.math("Rust Corner", "MULTIPLY", In::From(corner.clone()), n(0.7))?;
        let mut sum = g.math("Rust Sum", "ADD", In::From(wet), In::From(spots.clone()))?;
        let mut line = 0.84 - 0.36 * rust.powf(0.6);
        if let Some(b) = &bare {
            // around and on the bare places
            let more = g.math("Rust Bare", "MULTIPLY", In::From(b.clone()), n(0.55))?;
            sum = g.math("Rust On Bare", "ADD", In::From(sum), In::From(more))?;
            line += 0.3;
        }
        let mask = g.step("Rust", In::From(sum), line, line + 0.1, 0.95)?;
        let c = color("rust");
        let dark = g.tones("Rust", c, &fine, 1.25, 0.42)?;
        col = g.mix("Rust Color", &mask, &col, In::From(dark), "MIX")?;
        rough = g.blend("Rust Roughness", &mask, &rough, 0.92)?;
        metal = g.blend("Rust Metallic", &mask, &metal, 0.0)?;
        let grain = g.math("Rust Grain", "MULTIPLY", In::From(mask), In::From(fine.clone()))?;
        height.push((grain, 0.9));
    }
    if rain > 0.0 {
        let long = g.node("Rain Stretch", "ShaderNodeMapping", json!({}), &[("Vector", In::From((geo.clone(), "Position"))), ("Scale", In::Is(json!([1.6 / reach, 1.6 / reach, 0.09 / reach])))])?;
        let lines = g.noise("Rain Lines", &(long, "Vector"), 1.0, 3.0)?;
        let streak = g.step("Rain Streaks", In::From(lines), 0.62 - 0.12 * rain, 0.78 - 0.12 * rain, 1.0)?;
        let up = g.math("Rain Side", "ABSOLUTE", In::From((facing.clone(), "Z")), n(0.0))?;
        let side = g.step("Rain Walls", In::From(up), 0.7, 0.2, 0.75 * rain.sqrt())?;
        let mask = g.math("Rain", "MULTIPLY", In::From(streak), In::From(side))?;
        col = g.mix("Rain Color", &mask, &col, In::Is(color("rain")), "MIX")?;
    }
    if dirt > 0.0 {
        let c = g.math("Dirt Corner", "MULTIPLY", In::From(corner.clone()), n(1.5))?;
        let sum = g.math("Dirt Sum", "ADD", In::From(c), In::From(half.clone()))?;
        let line = 0.72 - 0.36 * dirt;
        let mask = g.step("Dirt", In::From(sum), line, line + 0.42, (0.45 + 0.5 * dirt).min(0.92))?;
        col = g.mix("Dirt Color", &mask, &col, In::Is(color("dirt")), "MIX")?;
        rough = g.blend("Dirt Roughness", &mask, &rough, 0.9)?;
        metal = g.blend("Dirt Metallic", &mask, &metal, 0.0)?;
    }
    if ground > 0.0 {
        let top = (reach * 5.0).min(0.5) * (0.4 + ground);
        let wavy = g.math("Ground Wave", "MULTIPLY", In::From(spots.clone()), n(top))?;
        let z = g.math("Ground Height", "ADD", In::From((xyz.clone(), "Z")), In::From(wavy))?;
        let mask = g.step("Ground", In::From(z), top * 1.2, top * 0.25, 0.7 * ground.sqrt())?;
        col = g.mix("Ground Color", &mask, &col, In::Is(color("dirt")), "MIX")?;
        rough = g.blend("Ground Roughness", &mask, &rough, 0.92)?;
        metal = g.blend("Ground Metallic", &mask, &metal, 0.0)?;
    }
    if dust > 0.0 {
        let up = g.step("Dust Up", In::From((facing.clone(), "Z")), 0.45, 0.95, 1.0)?;
        let spread = g.step("Dust Spread", In::From(spots.clone()), 0.62 - 0.4 * dust, 0.8 - 0.2 * dust, 0.8 * dust.sqrt())?;
        let mask = g.math("Dust", "MULTIPLY", In::From(up), In::From(spread))?;
        col = g.mix("Dust Color", &mask, &col, In::Is(color("dust")), "MIX")?;
        rough = g.blend("Dust Roughness", &mask, &rough, 0.95)?;
        metal = g.blend("Dust Metallic", &mask, &metal, 0.0)?;
    }
    if moss > 0.0 {
        let up = g.step("Moss Up", In::From((facing, "Z")), 0.1, 0.9, 0.4)?;
        let wet = g.math("Moss Wet", "MULTIPLY_ADD", In::From(corner), n(0.9))?;
        g.t.link(&up.0, up.1, &wet.0, "Value_002")?;
        let sum = g.math("Moss Sum", "ADD", In::From(wet), In::From(spots))?;
        let line = 1.1 - 0.24 * moss.powf(0.7);
        let mask = g.step("Moss", In::From(sum), line, line + 0.09, 0.95)?;
        let tone = g.tones("Moss", color("moss"), &fine, 1.0, 0.5)?;
        col = g.mix("Moss Color", &mask, &col, In::From(tone), "MIX")?;
        rough = g.blend("Moss Roughness", &mask, &rough, 0.95)?;
        metal = g.blend("Moss Metallic", &mask, &metal, 0.0)?;
        let soft = g.math("Moss Soft", "MULTIPLY", In::From(mask), In::From(fine))?;
        height.push((soft, 1.6));
    }
    // what came off lies lower, what grew lies higher
    let mut sum: Option<Out> = None;
    for (o, k) in height {
        let x = g.math("Relief", "MULTIPLY_ADD", In::From(o), n(k))?;
        match &sum { Some(b) => g.t.link(&b.0, b.1, &x.0, "Value_002")?, None => { g.t.nodes[&x.0].set_input("Value_002", &json!(0.0))?; } }
        sum = Some(x);
    }
    let bump = &mut g.t.nodes["Wear Normal"];
    bump.set_input("Strength", &json!(if sum.is_some() { 0.6 } else { 0.0 }))?;
    bump.set_input("Distance", &json!(width * 0.35))?;
    if let Some(h) = sum { g.t.link(&h.0, h.1, "Wear Normal", "Height")?; }
    g.t.link(&col.0, col.1, &shader, "Base Color")?;
    g.t.link(&rough.0, rough.1, &shader, "Roughness")?;
    g.t.link(&metal.0, metal.1, &shader, "Metallic")?;
    g.t.link("Wear Normal", "Normal", &shader, "Normal")?;
    Ok(())
}
