//! Shader node trees, and the catalogue of node types (`node_defs.txt`).

use crate::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub node_tree: NodeTree,
    /// colour in solid view, linear RGBA; `None` = taken from the node tree
    pub diffuse_color: Option<[f32; 4]>,
    pub use_backface_culling: bool,
    pub pass_index: i32,
    /// how the TOON engine draws it when it is not an Anime Toon material
    pub anime_style: AnimeStyle,
    /// eyes and brows: seen through materials with "See Through" (hair) right in front of them
    pub show_through: bool,
    pub animation: AnimData,
}
impl Default for Material {
    fn default() -> Self {
        Material { node_tree: NodeTree::principled(), diffuse_color: None, use_backface_culling: false, pass_index: 0, anime_style: AnimeStyle::Painted, show_through: false, animation: AnimData::default() }
    }
}
/// What the TOON engine makes of materials that are not Anime Toon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AnimeStyle {
    /// a painted background: soft steps of light, brushed edges, colours that vary a little
    #[default]
    Painted,
    /// flat colours with hard shadows, like the characters
    Cel,
    /// path traced with bounce light, behind and between the drawn characters
    Traced,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeTree {
    pub nodes: IndexMap<String, Node>,
    pub links: Vec<Link>,
}

/// A reusable node tree. Inside it, "Group Input" and "Group Output" carry the sockets listed here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeGroup {
    pub node_tree: NodeTree,
    pub inputs: Vec<GroupSocket>,
    pub outputs: Vec<GroupSocket>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupSocket {
    pub name: String,
    pub kind: SocketKind,
    #[serde(default)]
    pub default: Option<SocketValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Blender's `bl_idname`, e.g. "ShaderNodeBsdfPrincipled"
    #[serde(rename = "type")]
    pub kind: String,
    /// value used when nothing is linked in; always complete (see [`Node::new`])
    #[serde(default)]
    pub inputs: IndexMap<String, SocketValue>,
    /// only for nodes whose *output* is the setting (RGB, Value)
    #[serde(default)]
    pub outputs: IndexMap<String, SocketValue>,
    /// enum choices, image names, ramps...; always complete
    #[serde(default)]
    pub props: serde_json::Map<String, Value>,
    #[serde(default)]
    pub location: [f32; 2],
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub mute: bool,
    /// drawn collapsed in the node editor
    #[serde(default)]
    pub hide: bool,
    /// the Frame node this one is in
    #[serde(default)]
    pub parent: Option<String>,
}

/// `from` output -> `to` input. In JSON: `["Noise Texture", "Fac", "Principled BSDF", "Roughness"]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "LinkRepr", into = "[String; 4]")]
pub struct Link {
    pub from_node: String,
    pub from_socket: String,
    pub to_node: String,
    pub to_socket: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LinkRepr {
    Short([String; 4]),
    Long { from_node: String, from_socket: String, to_node: String, to_socket: String },
}
impl From<LinkRepr> for Link {
    fn from(r: LinkRepr) -> Link {
        match r {
            LinkRepr::Short([from_node, from_socket, to_node, to_socket]) | LinkRepr::Long { from_node, from_socket, to_node, to_socket } => Link { from_node, from_socket, to_node, to_socket },
        }
    }
}
impl From<Link> for [String; 4] {
    fn from(l: Link) -> Self {
        [l.from_node, l.from_socket, l.to_node, l.to_socket]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SocketValue {
    Bool(bool),
    Float(f32),
    Color([f32; 4]),
    Vector([f32; 3]),
    Text(String),
}
impl SocketValue {
    pub fn as_f32(&self) -> f32 {
        match self {
            SocketValue::Bool(b) => *b as u32 as f32,
            SocketValue::Float(f) => *f,
            SocketValue::Color(c) => c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722,
            SocketValue::Vector(v) => (v[0] + v[1] + v[2]) / 3.0,
            SocketValue::Text(_) => 0.0,
        }
    }
    pub fn as_rgba(&self) -> [f32; 4] {
        match self {
            SocketValue::Color(c) => *c,
            SocketValue::Vector(v) => [v[0], v[1], v[2], 1.0],
            o => {
                let f = o.as_f32();
                [f, f, f, 1.0]
            }
        }
    }
    pub fn as_vec3(&self) -> Vec3 {
        let c = self.as_rgba();
        vec3(c[0], c[1], c[2])
    }
    /// Convert to what a socket of this kind stores ("#ff0000" and 0.5 both work for a colour).
    pub fn coerce(v: &Value, kind: SocketKind) -> Result<SocketValue> {
        let nums = || v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect::<Vec<_>>());
        Ok(match kind {
            SocketKind::Color => SocketValue::Color(color::parse_color(v)?),
            SocketKind::Vector => match (nums().as_deref(), v.as_f64()) {
                (Some([x, y, z, ..]), _) => SocketValue::Vector([*x, *y, *z]),
                (Some([x, y]), _) => SocketValue::Vector([*x, *y, 0.0]),
                (_, Some(f)) => SocketValue::Vector([f as f32; 3]),
                _ => return Err(Error::invalid(format!("expected [x, y, z], got {v}"))),
            },
            SocketKind::Bool => SocketValue::Bool(v.as_bool().or(v.as_f64().map(|f| f != 0.0)).ok_or_else(|| Error::invalid(format!("expected true/false, got {v}")))?),
            SocketKind::Float | SocketKind::Int => SocketValue::Float(v.as_f64().or(v.as_bool().map(|b| b as u32 as f64)).ok_or_else(|| Error::invalid(format!("expected a number, got {v}")))? as f32),
            SocketKind::Shader => return Err(Error::invalid("a shader socket has no value; link something to it")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SocketKind {
    Float,
    Int,
    Bool,
    Vector,
    Color,
    Shader,
}
#[derive(Clone, Debug)]
pub struct SocketDef {
    pub name: String,
    pub kind: SocketKind,
    /// `None`: nothing sensible to type in (shaders, and vectors that default to "the surface's own")
    pub default: Option<SocketValue>,
    pub min: f32,
    pub max: f32,
}
#[derive(Clone, Debug)]
pub enum PropKind {
    Enum(Vec<String>),
    Bool,
    Int,
    Float,
    Image,
    /// `{"interpolation": "LINEAR", "elements": [{"position": 0, "color": [r,g,b,a]}, ...]}`
    Ramp,
    /// `{"curves": [[[x,y],...] x4]}`: R, G, B, combined
    Curves,
    Text,
}
#[derive(Clone, Debug)]
pub struct PropDef {
    pub name: String,
    pub kind: PropKind,
    pub default: Value,
}
#[derive(Clone, Debug)]
pub struct NodeDef {
    pub kind: String,
    pub label: String,
    pub category: String,
    pub inputs: Vec<SocketDef>,
    pub outputs: Vec<SocketDef>,
    pub props: Vec<PropDef>,
}
impl NodeDef {
    pub fn input(&self, name: &str) -> Option<&SocketDef> {
        self.inputs.iter().find(|s| s.name == name)
    }
    pub fn output(&self, name: &str) -> Option<&SocketDef> {
        self.outputs.iter().find(|s| s.name == name)
    }
}

/// Every node type, keyed by type string, in catalogue order.
pub fn node_defs() -> &'static IndexMap<String, NodeDef> {
    static DEFS: OnceLock<IndexMap<String, NodeDef>> = OnceLock::new();
    DEFS.get_or_init(|| parse_defs(include_str!("node_defs.txt")))
}

/// Accepts the type ("ShaderNodeTexNoise"), the label ("Noise Texture") or an old Blender name.
pub fn node_def(name: &str) -> Result<&'static NodeDef> {
    let defs = node_defs();
    let name = match name {
        "ShaderNodeBsdfAnisotropic" => "ShaderNodeBsdfGlossy",
        "ShaderNodeTexMusgrave" => "ShaderNodeTexNoise",
        "ShaderNodeSeparateRGB" => "ShaderNodeSeparateColor",
        "ShaderNodeCombineRGB" => "ShaderNodeCombineColor",
        "ShaderNodeBsdfVelvet" => "ShaderNodeBsdfSheen",
        n => n,
    };
    defs.get(name)
        .or_else(|| defs.values().find(|d| d.label.eq_ignore_ascii_case(name)))
        .ok_or_else(|| Error::not_found("node type", name, defs.keys().map(|k| &**k)))
}

fn parse_defs(text: &str) -> IndexMap<String, NodeDef> {
    let mut out: IndexMap<String, NodeDef> = IndexMap::new();
    for (ln, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let die = |m: &str| -> ! { panic!("node_defs.txt line {}: {m}: {line}", ln + 1) };
        if !line.starts_with(' ') {
            let mut p = l.split('"');
            let (kind, label, cat) = (p.next().unwrap().trim(), p.next().unwrap_or_else(|| die("no label")), p.next().unwrap_or("").trim());
            out.insert(kind.into(), NodeDef { kind: kind.into(), label: label.into(), category: cat.into(), inputs: vec![], outputs: vec![], props: vec![] });
            continue;
        }
        let def = out.last_mut().unwrap_or_else(|| die("no node yet")).1;
        let (what, rest) = l.split_once(' ').unwrap_or_else(|| die("empty line"));
        let (name, spec) = rest.split_once(": ").unwrap_or_else(|| die("missing \": \""));
        let words: Vec<&str> = spec.split_whitespace().collect();
        if what == "prop" {
            let first = words.get(1).copied();
            let (kind, default) = match words[0] {
                "enum" => (PropKind::Enum(words[1..].iter().map(|s| s.to_string()).collect()), json!(first.unwrap())),
                "bool" => (PropKind::Bool, json!(first == Some("true"))),
                "int" => (PropKind::Int, json!(first.unwrap().parse::<i64>().unwrap())),
                "float" => (PropKind::Float, json!(first.unwrap().parse::<f64>().unwrap())),
                "image" => (PropKind::Image, Value::Null),
                "string" => (PropKind::Text, json!("")),
                "ramp" => (PropKind::Ramp, json!({"interpolation": "LINEAR", "elements": [{"position": 0.0, "color": [0.0, 0.0, 0.0, 1.0]}, {"position": 1.0, "color": [1.0, 1.0, 1.0, 1.0]}]})),
                "curves" => {
                    let id = json!([[0.0, 0.0], [1.0, 1.0]]);
                    (PropKind::Curves, json!({ "curves": [id, id, id, id] }))
                }
                _ => die("unknown property kind"),
            };
            def.props.push(PropDef { name: name.into(), kind, default });
            continue;
        }
        let (mut min, mut max) = (f32::NEG_INFINITY, f32::INFINITY);
        let mut nums = vec![];
        for w in &words[1..] {
            if let Some((a, b)) = w.split_once("..") {
                (min, max) = (a.parse().unwrap_or_else(|_| die("range")), b.parse().unwrap_or_else(|_| die("range")));
            } else {
                nums.push(w.parse::<f32>().unwrap_or_else(|_| die("number")));
            }
        }
        let (kind, default) = match (words[0], &nums[..]) {
            ("float", n) => (SocketKind::Float, Some(SocketValue::Float(n.first().copied().unwrap_or(0.0)))),
            ("int", n) => (SocketKind::Int, Some(SocketValue::Float(n.first().copied().unwrap_or(0.0)))),
            ("bool", n) => (SocketKind::Bool, Some(SocketValue::Bool(n.first().is_some_and(|x| *x != 0.0)))),
            ("vector", [x, y, z]) => (SocketKind::Vector, Some(SocketValue::Vector([*x, *y, *z]))),
            ("vector", _) => (SocketKind::Vector, None),
            ("color", [r, g, b, a]) => (SocketKind::Color, Some(SocketValue::Color([*r, *g, *b, *a]))),
            ("color", _) => (SocketKind::Color, Some(SocketValue::Color([0.0, 0.0, 0.0, 1.0]))),
            ("shader", _) => (SocketKind::Shader, None),
            _ => die("unknown socket kind"),
        };
        let s = SocketDef { name: name.into(), kind, default, min, max };
        match what {
            "in" => def.inputs.push(s),
            "out" => def.outputs.push(s),
            _ => die("expected in, out or prop"),
        }
    }
    out
}

impl Node {
    /// A node with every input and property at its default.
    pub fn new(kind: &str) -> Result<Node> {
        let d = node_def(kind)?;
        let mut n = Node { kind: d.kind.clone(), inputs: IndexMap::new(), outputs: IndexMap::new(), props: Default::default(), location: [0.0; 2], label: String::new(), mute: false, hide: false, parent: None };
        for s in &d.inputs {
            if let Some(v) = &s.default {
                n.inputs.insert(s.name.clone(), v.clone());
            }
        }
        if matches!(d.kind.as_str(), "ShaderNodeRGB" | "ShaderNodeValue" | "ShaderNodeNormal") {
            for s in &d.outputs {
                n.outputs.extend(s.default.clone().map(|v| (s.name.clone(), v)));
            }
        }
        for p in &d.props {
            n.props.insert(p.name.clone(), p.default.clone());
        }
        Ok(n)
    }
    pub fn def(&self) -> &'static NodeDef {
        node_def(&self.kind).expect("node type was checked when the node was made")
    }
    pub fn with(mut self, input: &str, v: SocketValue) -> Self {
        self.inputs.insert(input.into(), v);
        self
    }
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.location = [x, y];
        self
    }
    /// Set an input from JSON, checking the name and converting the value.
    pub fn set_input(&mut self, name: &str, v: &Value) -> Result<()> {
        let d = self.def();
        let s = d.input(name).ok_or_else(|| Error::not_found(&format!("{} input", d.label), name, d.inputs.iter().map(|s| &*s.name)))?;
        self.inputs.insert(name.into(), SocketValue::coerce(v, s.kind)?);
        Ok(())
    }
    /// Set a property from JSON, checking the name and the value. Colours in ramps may be text.
    pub fn set_prop(&mut self, name: &str, v: &Value) -> Result<()> {
        let d = self.def();
        let p = d.props.iter().find(|p| p.name == name).ok_or_else(|| Error::not_found(&format!("{} property", d.label), name, d.props.iter().map(|p| &*p.name)))?;
        let bad = |want: &str| Error::invalid(format!("{} {name} is {want}, not {v}", d.label));
        let v = match &p.kind {
            PropKind::Enum(all) => {
                let s = v.as_str().ok_or_else(|| bad("a word"))?;
                match all.iter().find(|a| a.eq_ignore_ascii_case(s)) {
                    Some(a) => json!(a),
                    None => return Err(Error::not_found(&format!("{} {name}", d.label), s, all.iter().map(|a| &**a))),
                }
            }
            PropKind::Bool => json!(v.as_bool().or(v.as_f64().map(|f| f != 0.0)).ok_or_else(|| bad("true or false"))?),
            PropKind::Int => json!(v.as_i64().or(v.as_f64().map(|f| f.round() as i64)).ok_or_else(|| bad("a whole number"))?),
            PropKind::Float => v.is_number().then(|| v.clone()).ok_or_else(|| bad("a number"))?,
            PropKind::Image if v.is_null() || v.as_str() == Some("") => Value::Null,
            PropKind::Image | PropKind::Text => v.is_string().then(|| v.clone()).ok_or_else(|| bad("a name"))?,
            PropKind::Ramp => ramp(v).ok_or_else(|| bad("{\"elements\": [{\"position\": 0..1, \"color\": \"#rrggbb\"}, ...], \"interpolation\": \"LINEAR|EASE|CONSTANT|CARDINAL|B_SPLINE\"}"))?,
            PropKind::Curves => {
                let ok = v["curves"].as_array().is_some_and(|c| c.len() == 4 && c.iter().all(|c| c.as_array().is_some_and(|p| p.len() >= 2 && p.iter().all(|q| q[0].is_number() && q[1].is_number()))));
                ok.then(|| v.clone()).ok_or_else(|| bad("{\"curves\": [red, green, blue, all]}, each a list of [x, y] points"))?
            }
        };
        self.props.insert(name.into(), v);
        Ok(())
    }
    pub fn prop_str(&self, name: &str) -> &str {
        self.props.get(name).and_then(|v| v.as_str()).unwrap_or("")
    }
    pub fn prop_f32(&self, name: &str) -> f32 {
        self.props.get(name).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
    }
    pub fn prop_bool(&self, name: &str) -> bool {
        self.props.get(name).and_then(|v| v.as_bool()).unwrap_or(false)
    }
}

/// A colour ramp in its stored form: elements sorted by position, colours as numbers. Also accepts
/// a plain list `[[0, "#000"], [1, "white"]]`.
fn ramp(v: &Value) -> Option<Value> {
    let list = v.as_array().or(v["elements"].as_array())?;
    let mut e = list
        .iter()
        .map(|e| {
            let (p, c) = if e.is_array() { (&e[0], &e[1]) } else { (&e["position"], &e["color"]) };
            Some((p.as_f64()?, color::parse_color(c).ok()?))
        })
        .collect::<Option<Vec<_>>>()?;
    if e.is_empty() {
        return None;
    }
    e.sort_by(|a, b| a.0.total_cmp(&b.0));
    let how = match v.get("interpolation") {
        None => "LINEAR",
        Some(i) => ["LINEAR", "EASE", "CONSTANT", "CARDINAL", "B_SPLINE"].into_iter().find(|k| i.as_str().is_some_and(|i| i.eq_ignore_ascii_case(k)))?,
    };
    Some(json!({ "interpolation": how, "elements": e.iter().map(|(p, c)| json!({ "position": p, "color": c })).collect::<Vec<_>>() }))
}

impl NodeTree {
    /// Principled BSDF -> Material Output: what a new material looks like.
    pub fn principled() -> Self {
        Self::single("ShaderNodeBsdfPrincipled", "BSDF", "ShaderNodeOutputMaterial")
    }
    /// Anime Toon -> Material Output.
    pub fn toon() -> Self {
        Self::single("GengaToon", "BSDF", "ShaderNodeOutputMaterial")
    }
    /// One shader node -> Material Output.
    pub fn shader(kind: &str) -> Self {
        let out = node_def(kind).ok().and_then(|d| d.outputs.first()).map_or("BSDF", |s| &*s.name);
        Self::single(kind, out, "ShaderNodeOutputMaterial")
    }
    /// Background of one colour.
    pub fn world_color(rgb: [f32; 3], strength: f32) -> Self {
        let mut t = Self::single("ShaderNodeBackground", "Background", "ShaderNodeOutputWorld");
        let n = &mut t.nodes["Background"];
        n.inputs.insert("Color".into(), SocketValue::Color([rgb[0], rgb[1], rgb[2], 1.0]));
        n.inputs.insert("Strength".into(), SocketValue::Float(strength));
        t
    }
    fn single(shader: &str, socket: &str, output: &str) -> Self {
        let mut t = NodeTree::default();
        let s = t.add(Node::new(shader).unwrap().at(10.0, 300.0));
        let o = t.add(Node::new(output).unwrap().at(300.0, 300.0));
        t.link(&s, socket, &o, "Surface").unwrap();
        t
    }
    /// Add a node named after its label ("Noise Texture", "Noise Texture.001"...); returns the name.
    pub fn add(&mut self, node: Node) -> String {
        let name = unique_name(&node.def().label, |n| self.nodes.contains_key(n));
        self.nodes.insert(name.clone(), node);
        name
    }
    pub fn node(&self, name: &str) -> Result<&Node> {
        self.nodes.get(name).ok_or_else(|| Error::not_found("node", name, self.nodes.keys().map(|k| &**k)))
    }
    pub fn node_mut(&mut self, name: &str) -> Result<&mut Node> {
        if !self.nodes.contains_key(name) {
            return Err(self.node(name).unwrap_err());
        }
        Ok(self.nodes.get_mut(name).unwrap())
    }
    /// Connect; replaces whatever fed that input.
    pub fn link(&mut self, from: &str, from_socket: &str, to: &str, to_socket: &str) -> Result<()> {
        let (a, b) = (self.node(from)?.def(), self.node(to)?.def());
        if a.category != "group" && a.output(from_socket).is_none() {
            return Err(Error::not_found(&format!("{} output", a.label), from_socket, a.outputs.iter().map(|s| &*s.name)));
        }
        if b.category != "group" && b.input(to_socket).is_none() {
            return Err(Error::not_found(&format!("{} input", b.label), to_socket, b.inputs.iter().map(|s| &*s.name)));
        }
        self.links.retain(|l| !(l.to_node == to && l.to_socket == to_socket));
        self.links.push(Link { from_node: from.into(), from_socket: from_socket.into(), to_node: to.into(), to_socket: to_socket.into() });
        Ok(())
    }
    pub fn unlink(&mut self, to: &str, to_socket: &str) {
        self.links.retain(|l| !(l.to_node == to && l.to_socket == to_socket));
    }
    pub fn remove(&mut self, name: &str) -> Option<Node> {
        self.links.retain(|l| l.from_node != name && l.to_node != name);
        let gone = self.nodes.shift_remove(name);
        let outer = gone.as_ref().and_then(|n| n.parent.clone());
        self.nodes.values_mut().filter(|n| n.parent.as_deref() == Some(name)).for_each(|n| n.parent = outer.clone());
        gone
    }
    pub fn input_link(&self, node: &str, socket: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.to_node == node && l.to_socket == socket)
    }
    pub fn find(&self, kind: &str) -> Option<(&String, &Node)> {
        self.nodes.iter().find(|(_, n)| n.kind == kind)
    }
    /// Remove nodes that feed no output node.
    pub fn prune(&mut self) {
        let mut keep: IndexSet<String> = self.nodes.iter().filter(|(_, n)| matches!(n.def().category.as_str(), "output" | "group")).map(|(k, _)| k.clone()).collect();
        let mut i = 0;
        while i < keep.len() {
            keep.extend(self.links.iter().filter(|l| l.to_node == keep[i]).map(|l| l.from_node.clone()).collect::<Vec<_>>());
            i += 1;
        }
        self.nodes.retain(|k, _| keep.contains(k));
        self.links.retain(|l| keep.contains(&l.to_node) && keep.contains(&l.from_node));
    }
    /// Lay the nodes out in columns, inputs left of what they feed.
    pub fn arrange(&mut self) {
        let mut depth: IndexMap<String, usize> = self.nodes.keys().map(|n| (n.clone(), 0)).collect();
        // longest way to the output; a loop stops at the number of nodes
        for _ in 0..self.nodes.len() {
            let mut changed = false;
            for l in &self.links {
                let (Some(&to), Some(&from)) = (depth.get(&l.to_node), depth.get(&l.from_node)) else { continue };
                if from < to + 1 && to < self.nodes.len() {
                    depth[&l.from_node] = to + 1;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut y: IndexMap<usize, f32> = IndexMap::new();
        for (name, n) in &mut self.nodes {
            let d = depth[name];
            let row = y.entry(d).or_insert(300.0);
            n.location = [300.0 - 260.0 * d as f32, *row];
            let def = node_def(&n.kind).map(|d| d.inputs.len() + d.outputs.len() + d.props.len()).unwrap_or(4);
            *row -= 70.0 + 22.0 * def as f32;
        }
    }
    /// The node that gives a material its look: the first one with a base colour, going back from
    /// the output through mixes; for smoke and fog the volume shader.
    pub fn main_shader(&self) -> Option<String> {
        let volume = || {
            let (out, _) = self.find("ShaderNodeOutputMaterial").or(self.find("ShaderNodeOutputWorld"))?;
            Some(&self.input_link(out, "Volume")?.from_node)
        };
        let mut todo: std::collections::VecDeque<&str> = [self.surface().map(|s| s.0).or_else(volume)?.as_str()].into();
        let mut seen = IndexSet::new();
        let mut clear = None;
        while let Some(n) = todo.pop_front() {
            let Some(node) = self.nodes.get(n).filter(|_| seen.insert(n)) else { continue };
            if node.kind == "ShaderNodeBsdfTransparent" {
                clear = clear.or(Some(n.to_string()));
            } else if ["Base Color", "Color"].iter().any(|k| node.inputs.contains_key(*k)) {
                return Some(n.into());
            }
            todo.extend(self.links.iter().filter(|l| l.to_node == n && l.to_socket.starts_with("Shader")).map(|l| &*l.from_node));
        }
        clear
    }
    /// The shader node plugged into the output's Surface (skipping nothing else).
    pub fn surface(&self) -> Option<(&String, &Node)> {
        let (out, _) = self.nodes.iter().find(|(_, n)| n.kind == "ShaderNodeOutputMaterial" || n.kind == "ShaderNodeOutputWorld")?;
        let l = self.input_link(out, "Surface")?;
        self.nodes.get_key_value(&l.from_node)
    }
}

impl Material {
    /// Material with a plain Principled shader.
    pub fn simple(rgb: [f32; 3], metallic: f32, roughness: f32) -> Self {
        let mut m = Material::default();
        let n = &mut m.node_tree.nodes["Principled BSDF"];
        n.inputs.insert("Base Color".into(), SocketValue::Color([rgb[0], rgb[1], rgb[2], 1.0]));
        n.inputs.insert("Metallic".into(), SocketValue::Float(metallic));
        n.inputs.insert("Roughness".into(), SocketValue::Float(roughness));
        m
    }
    /// Cel-shaded material: lit colour and shadow colour.
    pub fn toon(lit: [f32; 3], shade: [f32; 3]) -> Self {
        let mut m = Material { node_tree: NodeTree::toon(), ..Default::default() };
        let n = &mut m.node_tree.nodes["Anime Toon"];
        n.inputs.insert("Color".into(), SocketValue::Color([lit[0], lit[1], lit[2], 1.0]));
        n.inputs.insert("Shade Color".into(), SocketValue::Color([shade[0], shade[1], shade[2], 1.0]));
        m
    }
    /// Best single colour for solid view, icons and exporters.
    pub fn preview_color(&self) -> [f32; 4] {
        if let Some(c) = self.diffuse_color {
            return c;
        }
        let Some((_, n)) = self.node_tree.surface() else { return [0.8, 0.8, 0.8, 1.0] };
        ["Base Color", "Color"].iter().find_map(|k| n.inputs.get(*k)).map_or([0.8, 0.8, 0.8, 1.0], |v| v.as_rgba())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_parses_and_every_node_builds() {
        assert!(node_defs().len() > 75, "{}", node_defs().len());
        for k in node_defs().keys() {
            let n = Node::new(k).unwrap();
            let back: Node = serde_json::from_value(serde_json::to_value(&n).unwrap()).unwrap();
            assert_eq!(n, back, "{k}");
        }
    }
    #[test]
    fn linking_checks_names() {
        let mut t = NodeTree::principled();
        let n = t.add(Node::new("Noise Texture").unwrap());
        t.link(&n, "Fac", "Principled BSDF", "Roughness").unwrap();
        let e = t.link(&n, "Color", "Principled BSDF", "Base Colour").unwrap_err().to_string();
        assert!(e.contains("Base Color"), "{e}");
        t.link(&n, "Color", "Principled BSDF", "Roughness").unwrap();
        assert_eq!(t.links.len(), 2, "an input has one source");
        t.remove(&n);
        assert_eq!(t.links.len(), 1);
    }
    #[test]
    fn ramps_and_choices_are_checked() {
        let mut n = Node::new("Color Ramp").unwrap();
        n.set_prop("color_ramp", &json!([[1, "white"], [0, "#ff0000"]])).unwrap();
        assert_eq!(n.props["color_ramp"]["elements"][0]["color"], json!([1.0, 0.0, 0.0, 1.0]));
        assert!(n.set_prop("color_ramp", &json!({ "elements": [{ "position": 0 }] })).is_err());
        let mut n = Node::new("Noise Texture").unwrap();
        n.set_prop("noise_dimensions", &json!("4d")).unwrap();
        assert_eq!(n.prop_str("noise_dimensions"), "4D");
        assert!(n.set_prop("noise_dimensions", &json!("5D")).unwrap_err().to_string().contains("4D"));
    }
    #[test]
    fn values_convert() {
        let mut n = Node::new("ShaderNodeBsdfPrincipled").unwrap();
        n.set_input("Base Color", &json!("#ff0000")).unwrap();
        assert_eq!(n.inputs["Base Color"].as_rgba(), [1.0, 0.0, 0.0, 1.0]);
        assert!(n.set_input("Roughness", &json!("shiny")).is_err());
        assert!(n.set_prop("distribution", &json!("GXX")).unwrap_err().to_string().contains("GGX"));
    }
}
