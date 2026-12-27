//! What the node editor needs to know about trees: which sockets a node shows and what they are
//! called, what is wrong with a link, and changes to several nodes at once.

use genga_core::*;
use std::collections::{HashMap, HashSet};

/// The tree being edited.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Material(String),
    World(String),
    Group(String),
}
impl Owner {
    pub fn tree<'a>(&self, d: &'a Doc) -> Option<&'a NodeTree> {
        Some(match self {
            Owner::Material(n) => &d.materials.get(n)?.node_tree,
            Owner::World(n) => &d.worlds.get(n)?.node_tree,
            Owner::Group(n) => &d.node_groups.get(n)?.node_tree,
        })
    }
    pub fn tree_mut<'a>(&self, d: &'a mut Doc) -> Option<&'a mut NodeTree> {
        Some(match self {
            Owner::Material(n) => &mut d.material_mut(n).ok()?.node_tree,
            Owner::World(n) => &mut d.world_mut(n).ok()?.node_tree,
            Owner::Group(n) => &mut d.node_group_mut(n).ok()?.node_tree,
        })
    }
    /// What the `node.*` operators call it.
    pub fn id(&self) -> String {
        match self {
            Owner::Material(n) => format!("material:{n}"),
            Owner::World(n) => n.clone(),
            Owner::Group(n) => format!("group:{n}"),
        }
    }
    pub fn data(&self) -> (Kind, &str) {
        match self {
            Owner::Material(n) => (Kind::Material, n),
            Owner::World(n) => (Kind::World, n),
            Owner::Group(n) => (Kind::NodeGroup, n),
        }
    }
    pub fn group<'a>(&self, d: &'a Doc) -> Option<&'a NodeGroup> {
        match self {
            Owner::Group(n) => d.node_groups.get(n).map(|g| &**g),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sock {
    /// the name links use
    pub id: String,
    pub label: String,
    pub kind: SocketKind,
    pub min: f32,
    pub max: f32,
    /// foldable part of a big node
    pub panel: Option<&'static str>,
    pub default: Option<SocketValue>,
}
impl Sock {
    fn of(d: &SocketDef) -> Sock {
        Sock { id: d.name.clone(), label: d.name.split("_00").next().unwrap_or(&d.name).into(), kind: d.kind, min: d.min, max: d.max, panel: None, default: d.default.clone() }
    }
    fn group(g: &GroupSocket) -> Sock {
        Sock { id: g.name.clone(), label: g.name.clone(), kind: g.kind, min: f32::NEG_INFINITY, max: f32::INFINITY, panel: None, default: g.default.clone() }
    }
}

const ONE: &[&str] = &["SQRT", "INVERSE_SQRT", "ABSOLUTE", "EXPONENT", "SIGN", "ROUND", "FLOOR", "CEIL", "TRUNC", "FRACT", "SINE", "COSINE", "TANGENT", "ARCSINE", "ARCCOSINE", "ARCTANGENT", "SINH", "COSH", "TANH", "RADIANS", "DEGREES", "LENGTH", "NORMALIZE", "FRACTION", "SCALE"];
const THREE: &[&str] = &["MULTIPLY_ADD", "COMPARE", "SMOOTH_MIN", "SMOOTH_MAX", "WRAP", "FACEFORWARD"];

/// Labels of the inputs of a Math node.
fn math_labels(op: &str) -> [&'static str; 3] {
    match op {
        "POWER" => ["Base", "Exponent", ""],
        "LOGARITHM" => ["Value", "Base", ""],
        "MULTIPLY_ADD" => ["Value", "Multiplier", "Addend"],
        "COMPARE" => ["Value", "Value", "Epsilon"],
        "SMOOTH_MIN" | "SMOOTH_MAX" => ["Value", "Value", "Distance"],
        "WRAP" => ["Value", "Max", "Min"],
        "SNAP" => ["Value", "Increment", ""],
        "PINGPONG" => ["Value", "Scale", ""],
        "LESS_THAN" | "GREATER_THAN" => ["Value", "Threshold", ""],
        _ => ["Value", "Value", "Value"],
    }
}
/// Blender shows only the sockets that do something with the chosen options.
fn shown(n: &Node, socket: &str, is_input: bool) -> bool {
    let p = |k: &str| n.prop_str(k);
    match n.kind.as_str() {
        "ShaderNodeMath" => match socket {
            "Value_001" => !ONE.contains(&p("operation")),
            "Value_002" => THREE.contains(&p("operation")),
            _ => true,
        },
        "ShaderNodeVectorMath" => {
            let op = p("operation");
            match (socket, is_input) {
                ("Vector_001", _) => !ONE.contains(&op),
                ("Vector_002", _) => THREE.contains(&op),
                ("Scale", _) => matches!(op, "SCALE" | "REFRACT"),
                ("Value", false) => matches!(op, "DOT_PRODUCT" | "DISTANCE" | "LENGTH"),
                ("Vector", false) => !matches!(op, "DOT_PRODUCT" | "DISTANCE" | "LENGTH"),
                _ => true,
            }
        }
        "ShaderNodeTexNoise" | "ShaderNodeTexVoronoi" | "ShaderNodeTexWhiteNoise" => {
            let dim = if n.kind == "ShaderNodeTexVoronoi" { p("voronoi_dimensions") } else { p("noise_dimensions") };
            let feature = p("feature");
            match socket {
                "W" => matches!(dim, "1D" | "4D") && (is_input || !matches!(feature, "DISTANCE_TO_EDGE" | "N_SPHERE_RADIUS")),
                "Vector" => dim != "1D",
                "Offset" => matches!(p("noise_type"), "RIDGED_MULTIFRACTAL" | "HYBRID_MULTIFRACTAL" | "HETERO_TERRAIN"),
                "Gain" => matches!(p("noise_type"), "RIDGED_MULTIFRACTAL" | "HYBRID_MULTIFRACTAL"),
                "Smoothness" => feature == "SMOOTH_F1",
                "Exponent" => p("distance") == "MINKOWSKI" && !matches!(feature, "DISTANCE_TO_EDGE" | "N_SPHERE_RADIUS"),
                "Radius" => feature == "N_SPHERE_RADIUS",
                "Distance" => feature != "N_SPHERE_RADIUS",
                "Position" => !matches!(feature, "DISTANCE_TO_EDGE" | "N_SPHERE_RADIUS"),
                "Color" => !matches!(feature, "DISTANCE_TO_EDGE" | "N_SPHERE_RADIUS"),
                "Detail" | "Roughness" | "Lacunarity" => feature != "N_SPHERE_RADIUS",
                _ => true,
            }
        }
        "ShaderNodeMapRange" => socket != "Steps" || p("interpolation_type") == "STEPPED",
        "ShaderNodeVectorRotate" => match socket {
            "Axis" => p("rotation_type") == "AXIS_ANGLE",
            "Angle" => p("rotation_type") != "EULER_XYZ",
            "Rotation" => p("rotation_type") == "EULER_XYZ",
            _ => true,
        },
        "ShaderNodeBsdfPrincipled" => socket != "Subsurface IOR" || p("subsurface_method") == "RANDOM_WALK_SKIN",
        _ => true,
    }
}
pub fn prop_shown(n: &Node, prop: &str) -> bool {
    let p = |k: &str| n.prop_str(k);
    match (n.kind.as_str(), prop) {
        ("ShaderNodeMix", "blend_type" | "clamp_result") => p("data_type") == "RGBA",
        ("ShaderNodeTexWave", "bands_direction") => p("wave_type") == "BANDS",
        ("ShaderNodeTexWave", "rings_direction") => p("wave_type") == "RINGS",
        ("ShaderNodeTexImage", "projection_blend") => p("projection") == "BOX",
        ("ShaderNodeTangent", "axis") => p("direction_type") == "RADIAL",
        ("ShaderNodeTangent", "uv_map") => p("direction_type") == "UV_MAP",
        ("ShaderNodeNormalMap", "uv_map") => p("space") == "TANGENT",
        ("ShaderNodeTexVoronoi", "distance") => !matches!(p("feature"), "DISTANCE_TO_EDGE" | "N_SPHERE_RADIUS"),
        ("ShaderNodeTexSky", "sun_size" | "sun_intensity") => n.prop_bool("sun_disc"),
        ("ShaderNodeGroup", "node_tree") => true,
        _ => true,
    }
}
fn panel(kind: &str, s: &str) -> Option<&'static str> {
    let has = |list: &[&'static str]| list.iter().copied().find(|p| s.starts_with(p));
    match kind {
        "ShaderNodeBsdfPrincipled" => match s {
            "Diffuse Roughness" => Some("Diffuse"),
            "Anisotropic" | "Anisotropic Rotation" | "Tangent" => Some("Specular"),
            _ => has(&["Subsurface", "Specular", "Transmission", "Coat", "Sheen", "Emission", "Thin Film"]),
        },
        "GengaToon" => match s {
            "Shade Color" | "Shade Shift" | "Shade Softness" => None,
            "Shadow Strength" => Some("Deep Shade"),
            _ => has(&["Deep Shade", "Highlight", "Rim", "Emission", "Outline"]),
        },
        "GengaSkyAnime" => has(&["Cloud", "Sun"]),
        _ => None,
    }
}

/// Sockets on the left. `me` is the group this tree belongs to, for its input and output nodes.
pub fn inputs(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, name: &str, n: &Node) -> Vec<Sock> {
    let linked = |s: &str| t.links.iter().any(|l| l.to_node == name && l.to_socket == s);
    match n.kind.as_str() {
        "ShaderNodeGroup" => d.node_groups.get(n.prop_str("node_tree")).map(|g| g.inputs.iter().map(Sock::group).collect()).unwrap_or_default(),
        "NodeGroupOutput" => me.map(|g| g.outputs.iter().map(Sock::group).collect()).unwrap_or_default(),
        "NodeReroute" => vec![Sock { kind: reroute_kind(d, me, t, name), ..Sock::of(&n.def().inputs[0]) }],
        _ => {
            let mut v: Vec<Sock> = n.def().inputs.iter().filter(|s| shown(n, &s.name, true) || linked(&s.name)).map(Sock::of).collect();
            if n.kind == "ShaderNodeMath" {
                let l = math_labels(n.prop_str("operation"));
                for (s, l) in v.iter_mut().zip(l) {
                    s.label = l.into();
                }
            }
            for s in &mut v {
                s.panel = panel(&n.kind, &s.id);
                if let Some(rest) = s.panel.and_then(|p| s.id.strip_prefix(p)).map(str::trim).filter(|r| !r.is_empty()) {
                    s.label = rest.into();
                }
                if n.kind == "ShaderNodeMix" && matches!(&*s.id, "A" | "B") {
                    s.kind = mix_kind(n);
                }
                if n.kind == "ShaderNodeCombineColor" {
                    s.label = channel(n.prop_str("mode"), &s.id).into();
                }
            }
            // panels last, each in one piece
            let mut order: Vec<Option<&str>> = vec![None];
            for s in &v {
                if !order.contains(&s.panel) {
                    order.push(s.panel);
                }
            }
            v.sort_by_key(|s| order.iter().position(|p| *p == s.panel));
            v
        }
    }
}
/// Sockets on the right.
pub fn outputs(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, name: &str, n: &Node) -> Vec<Sock> {
    let linked = |s: &str| t.links.iter().any(|l| l.from_node == name && l.from_socket == s);
    match n.kind.as_str() {
        "ShaderNodeGroup" => d.node_groups.get(n.prop_str("node_tree")).map(|g| g.outputs.iter().map(Sock::group).collect()).unwrap_or_default(),
        "NodeGroupInput" => me.map(|g| g.inputs.iter().map(Sock::group).collect()).unwrap_or_default(),
        "NodeReroute" => vec![Sock { kind: reroute_kind(d, me, t, name), ..Sock::of(&n.def().outputs[0]) }],
        _ => {
            let mut v: Vec<Sock> = n.def().outputs.iter().filter(|s| shown(n, &s.name, false) || linked(&s.name)).map(Sock::of).collect();
            for s in &mut v {
                match n.kind.as_str() {
                    "ShaderNodeMix" => s.kind = mix_kind(n),
                    "ShaderNodeSeparateColor" => s.label = channel(n.prop_str("mode"), &s.id).into(),
                    _ => {}
                }
            }
            v
        }
    }
}
fn mix_kind(n: &Node) -> SocketKind {
    match n.prop_str("data_type") {
        "FLOAT" => SocketKind::Float,
        "VECTOR" => SocketKind::Vector,
        _ => SocketKind::Color,
    }
}
fn channel<'a>(mode: &str, s: &'a str) -> &'a str {
    match (mode, s) {
        ("HSV" | "HSL", "Red") => "Hue",
        ("HSV" | "HSL", "Green") => "Saturation",
        ("HSV", "Blue") => "Value",
        ("HSL", "Blue") => "Lightness",
        _ => s,
    }
}
/// A reroute has the kind of whatever feeds it.
fn reroute_kind(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, name: &str) -> SocketKind {
    let mut at = name;
    for _ in 0..64 {
        let Some(l) = t.input_link(at, "Input") else { break };
        let Some(n) = t.nodes.get(&l.from_node) else { break };
        if n.kind != "NodeReroute" {
            return output_kind(d, me, n, &l.from_socket).unwrap_or(SocketKind::Color);
        }
        at = &l.from_node;
    }
    SocketKind::Color
}
fn output_kind(d: &Doc, me: Option<&NodeGroup>, n: &Node, socket: &str) -> Option<SocketKind> {
    match n.kind.as_str() {
        "ShaderNodeGroup" => d.node_groups.get(n.prop_str("node_tree"))?.outputs.iter().find(|s| s.name == socket).map(|s| s.kind),
        "NodeGroupInput" => me?.inputs.iter().find(|s| s.name == socket).map(|s| s.kind),
        "ShaderNodeMix" => Some(mix_kind(n)),
        _ => n.def().output(socket).map(|s| s.kind),
    }
}

/// Why a link does nothing, for each link that is wrong.
pub fn faults(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree) -> HashMap<usize, &'static str> {
    let mut out = HashMap::new();
    let mut socks: HashMap<(&str, bool), Vec<Sock>> = HashMap::new();
    for (name, n) in &t.nodes {
        socks.insert((name, false), inputs(d, me, t, name, n));
        socks.insert((name, true), outputs(d, me, t, name, n));
    }
    let kind = |node: &str, socket: &str, out: bool| socks.get(&(node, out)).and_then(|v| v.iter().find(|s| s.id == socket)).map(|s| s.kind);
    for (i, l) in t.links.iter().enumerate() {
        match (kind(&l.from_node, &l.from_socket, true), kind(&l.to_node, &l.to_socket, false)) {
            (None, _) | (_, None) => drop(out.insert(i, "This socket does not exist any more")),
            (Some(SocketKind::Shader), Some(k)) if k != SocketKind::Shader && t.nodes[&l.to_node].kind != "NodeReroute" => drop(out.insert(i, "A shader only fits into a green shader socket. Shader to RGB turns it into a colour")),
            _ => {}
        }
    }
    // circles: take away nodes without inputs, and what loses its last input by that; then the same
    // from the other end. What is left feeds itself.
    let mut left: HashSet<&str> = t.nodes.keys().map(|k| &**k).collect();
    for back in [false, true] {
        let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut count: HashMap<&str, usize> = HashMap::new();
        for l in t.links.iter().filter(|l| left.contains(&*l.from_node) && left.contains(&*l.to_node)) {
            let (a, b) = if back { (&*l.to_node, &*l.from_node) } else { (&*l.from_node, &*l.to_node) };
            next.entry(a).or_default().push(b);
            *count.entry(b).or_default() += 1;
        }
        let mut free: Vec<&str> = left.iter().filter(|k| !count.contains_key(*k)).copied().collect();
        while let Some(k) = free.pop() {
            left.remove(k);
            for b in next.get(k).into_iter().flatten() {
                let n = count.get_mut(b).unwrap();
                *n -= 1;
                if *n == 0 {
                    free.push(b);
                }
            }
        }
    }
    for (i, l) in t.links.iter().enumerate() {
        if left.contains(&*l.from_node) && left.contains(&*l.to_node) {
            out.insert(i, "These nodes feed each other in a circle");
        }
    }
    out
}

/// How well an output of kind `from` goes into an input of kind `to`: 0 = not at all.
pub fn fits(from: SocketKind, to: SocketKind) -> u8 {
    use SocketKind::*;
    match (from, to) {
        (a, b) if a == b => 3,
        (Shader, _) | (_, Shader) => 0,
        (Color, Vector) | (Vector, Color) | (Float, Int | Bool) | (Int | Bool, Float) => 2,
        _ => 1,
    }
}
/// The best partner on a node for a link that ends (`into`) or starts there. A free socket is
/// better than a used one, a higher one better than a lower one.
pub fn partner(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, name: &str, kind: SocketKind, into: bool) -> Option<String> {
    let n = t.nodes.get(name)?;
    let all = if into { inputs(d, me, t, name, n) } else { outputs(d, me, t, name, n) };
    let score = |s: &Sock| {
        let f = if into { fits(kind, s.kind) } else { fits(s.kind, kind) };
        let free = !into || t.input_link(name, &s.id).is_none();
        (f > 0, free, f)
    };
    let mut best: Option<(&Sock, (bool, bool, u8))> = None;
    for s in &all {
        let k = score(s);
        if k.0 && best.is_none_or(|b| k > b.1) {
            best = Some((s, k));
        }
    }
    best.map(|b| b.0.id.clone())
}

/// The title a node shows: its label, what it does, or its type.
pub fn title(n: &Node) -> String {
    if !n.label.is_empty() {
        return n.label.clone();
    }
    match n.kind.as_str() {
        "ShaderNodeMath" | "ShaderNodeVectorMath" => words(n.prop_str("operation")),
        "ShaderNodeMix" if n.prop_str("data_type") == "RGBA" && n.prop_str("blend_type") != "MIX" => words(n.prop_str("blend_type")),
        "ShaderNodeGroup" if !n.prop_str("node_tree").is_empty() => n.prop_str("node_tree").into(),
        "ShaderNodeTexImage" | "ShaderNodeTexEnvironment" if !n.prop_str("image").is_empty() => n.prop_str("image").into(),
        _ => n.def().label.clone(),
    }
}
/// "MULTIPLY_ADD" -> "Multiply Add"
pub fn words(s: &str) -> String {
    match s {
        "MULTI_GGX" => return "Multiscatter GGX".into(),
        "FBM" => return "fBM".into(),
        "RGBA" => return "Color".into(),
        "EULER_XYZ" => return "Euler".into(),
        "B_SPLINE" => return "B-Spline".into(),
        _ => {}
    }
    s.split('_')
        .map(|w| match w {
            "GGX" | "RGB" | "HSV" | "HSL" | "UV" | "SAW" | "XYZ" => w.to_string(),
            w if w.len() <= 2 && w.chars().next().is_some_and(|c| c.is_ascii_digit()) => w.to_string(),
            w if w.chars().any(|c| c.is_lowercase()) => w.to_string(),
            w => {
                let mut c = w.chars();
                c.next().map(|f| f.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------- changes

/// Nodes and the links between them, ready for the clipboard.
pub fn copy(t: &NodeTree, names: &IndexSet<String>) -> NodeTree {
    let has = |n: &String| names.contains(n);
    let mut nodes: IndexMap<String, Node> = t.nodes.iter().filter(|(k, _)| has(k)).map(|(k, n)| (k.clone(), n.clone())).collect();
    for n in nodes.values_mut() {
        n.parent = n.parent.take().filter(has);
    }
    NodeTree { nodes, links: t.links.iter().filter(|l| has(&l.from_node) && has(&l.to_node)).cloned().collect() }
}
/// Put copied nodes in, moved by `by`. Returns old name -> new name.
pub fn paste(t: &mut NodeTree, from: &NodeTree, by: [f32; 2]) -> IndexMap<String, String> {
    let mut map = IndexMap::new();
    for (k, n) in &from.nodes {
        let name = unique_name(k, |x| t.nodes.contains_key(x));
        let mut n = n.clone();
        n.location = [n.location[0] + by[0], n.location[1] + by[1]];
        t.nodes.insert(name.clone(), n);
        map.insert(k.clone(), name);
    }
    for new in map.values() {
        let n = &mut t.nodes[new];
        n.parent = n.parent.take().and_then(|p| map.get(&p).cloned());
    }
    for l in &from.links {
        if let (Some(a), Some(b)) = (map.get(&l.from_node), map.get(&l.to_node)) {
            t.links.push(Link { from_node: a.clone(), from_socket: l.from_socket.clone(), to_node: b.clone(), to_socket: l.to_socket.clone() });
        }
    }
    map
}
/// Remove a node and let what fed it feed what it fed (Ctrl+X).
pub fn bridge_out(d: &Doc, me: Option<&NodeGroup>, t: &mut NodeTree, name: &str) {
    let Some(n) = t.nodes.get(name) else { return };
    let outs = outputs(d, me, t, name, n);
    let ins = inputs(d, me, t, name, n);
    let feeds: Vec<(SocketKind, Link)> = ins.iter().filter_map(|s| Some((s.kind, t.input_link(name, &s.id)?.clone()))).collect();
    let mut new = vec![];
    for l in t.links.iter().filter(|l| l.from_node == name) {
        let kind = outs.iter().find(|s| s.id == l.from_socket).map_or(SocketKind::Color, |s| s.kind);
        let best = feeds.iter().filter(|f| fits(f.0, kind) > 0).max_by_key(|f| fits(f.0, kind) == 3);
        if let Some((_, f)) = best {
            new.push(Link { from_node: f.from_node.clone(), from_socket: f.from_socket.clone(), ..l.clone() });
        }
    }
    t.remove(name);
    for l in new {
        t.links.retain(|x| !(x.to_node == l.to_node && x.to_socket == l.to_socket));
        t.links.push(l);
    }
}
/// Put a node into the middle of a link. False when it has no fitting sockets.
pub fn insert_into(d: &Doc, me: Option<&NodeGroup>, t: &mut NodeTree, name: &str, link: &Link) -> bool {
    let kind = t.nodes.get(&link.from_node).and_then(|n| outputs(d, me, t, &link.from_node, n).into_iter().find(|s| s.id == link.from_socket)).map_or(SocketKind::Color, |s| s.kind);
    let to = t.nodes.get(&link.to_node).and_then(|n| inputs(d, me, t, &link.to_node, n).into_iter().find(|s| s.id == link.to_socket)).map_or(kind, |s| s.kind);
    let (Some(i), Some(o)) = (partner(d, me, t, name, kind, true), partner(d, me, t, name, to, false)) else { return false };
    if t.nodes[name].kind == "NodeFrame" || link.from_node == name || link.to_node == name {
        return false;
    }
    t.links.retain(|l| l != link);
    let _ = t.link(&link.from_node, &link.from_socket, name, &i);
    let _ = t.link(name, &o, &link.to_node, &link.to_socket);
    true
}
/// Put the nodes into a new group. Links that cross the border become its sockets.
pub fn make_group(d: &mut Doc, owner: &Owner, names: &IndexSet<String>) -> Result<String> {
    let me = owner.group(d).cloned();
    let t = owner.tree(d).ok_or_else(|| Error::invalid("no node tree"))?.clone();
    let names: IndexSet<String> = names.iter().filter(|n| t.nodes.get(*n).is_some_and(|n| !matches!(n.kind.as_str(), "NodeGroupInput" | "NodeGroupOutput") && n.def().category != "output")).cloned().collect();
    if names.is_empty() {
        return Err(Error::invalid("select the nodes for the group; outputs cannot go into one"));
    }
    let mut g = NodeGroup { node_tree: copy(&t, &names), ..Default::default() };
    let (gi, go) = (Node::new("NodeGroupInput")?, Node::new("NodeGroupOutput")?);
    let xs = || names.iter().map(|n| t.nodes[n].location[0]);
    let (left, right) = (xs().fold(f32::MAX, f32::min), xs().fold(f32::MIN, f32::max));
    let ys: f32 = names.iter().map(|n| t.nodes[n].location[1]).sum::<f32>() / names.len() as f32;
    let gi = g.node_tree.add(gi.at(left - 220.0, ys));
    let go = g.node_tree.add(go.at(right + 260.0, ys));
    let mut node = Node::new("ShaderNodeGroup")?;
    node.location = [(left + right) * 0.5, ys];
    let node_name = unique_name("Group", |k| t.nodes.contains_key(k));
    let (mut ins, mut outs): (IndexMap<(String, String), String>, IndexMap<(String, String), String>) = Default::default();
    let mut outer = vec![];
    for l in &t.links {
        let (a, b) = (names.contains(&l.from_node), names.contains(&l.to_node));
        let from = (l.from_node.clone(), l.from_socket.clone());
        if b && !a {
            let s = inputs(d, me.as_ref(), &t, &l.to_node, &t.nodes[&l.to_node]).into_iter().find(|s| s.id == l.to_socket);
            let name = ins.entry(from).or_insert_with(|| {
                let s = s.as_ref();
                let label = unique_name(s.map_or(&l.to_socket, |s| if s.label == "Value" { &l.to_node } else { &s.label }), |k| g.inputs.iter().any(|i| i.name == k));
                let value = t.nodes[&l.to_node].inputs.get(&l.to_socket).cloned();
                node.inputs.extend(value.clone().map(|v| (label.clone(), v)));
                g.inputs.push(GroupSocket { name: label.clone(), kind: s.map_or(SocketKind::Color, |s| s.kind), default: value });
                outer.push(Link { from_node: l.from_node.clone(), from_socket: l.from_socket.clone(), to_node: node_name.clone(), to_socket: label.clone() });
                label
            });
            g.node_tree.links.push(Link { from_node: gi.clone(), from_socket: name.clone(), to_node: l.to_node.clone(), to_socket: l.to_socket.clone() });
        } else if a && !b {
            let name = outs.entry(from).or_insert_with(|| {
                let s = outputs(d, me.as_ref(), &t, &l.from_node, &t.nodes[&l.from_node]).into_iter().find(|s| s.id == l.from_socket);
                let label = unique_name(s.as_ref().map_or(&l.from_socket, |s| &s.label), |k| g.outputs.iter().any(|i| i.name == k));
                g.outputs.push(GroupSocket { name: label.clone(), kind: s.map_or(SocketKind::Color, |s| s.kind), default: None });
                g.node_tree.links.push(Link { from_node: l.from_node.clone(), from_socket: l.from_socket.clone(), to_node: go.clone(), to_socket: label.clone() });
                label
            });
            outer.push(Link { from_node: node_name.clone(), from_socket: name.clone(), to_node: l.to_node.clone(), to_socket: l.to_socket.clone() });
        }
    }
    let gname = d.add_node_group("NodeGroup", g);
    node.set_prop("node_tree", &json!(gname))?;
    let t = owner.tree_mut(d).unwrap();
    for n in &names {
        t.remove(n);
    }
    t.nodes.insert(node_name.clone(), node);
    t.links.extend(outer);
    Ok(node_name)
}
/// Replace a group node by copies of what is in the group.
pub fn ungroup(d: &mut Doc, owner: &Owner, name: &str) -> Option<IndexSet<String>> {
    let node = owner.tree(d)?.nodes.get(name).filter(|n| n.kind == "ShaderNodeGroup")?.clone();
    let g = d.node_groups.get(node.prop_str("node_tree"))?.clone();
    let t = owner.tree_mut(d)?;
    let ends = |k: &str| g.node_tree.nodes.get(k).map(|n| n.kind.as_str()).filter(|k| matches!(*k, "NodeGroupInput" | "NodeGroupOutput"));
    let inner: IndexSet<String> = g.node_tree.nodes.keys().filter(|k| ends(k).is_none()).cloned().collect();
    let mid = |f: fn(&Node) -> f32| inner.iter().map(|k| f(&g.node_tree.nodes[k])).sum::<f32>() / inner.len().max(1) as f32;
    let by = [node.location[0] - mid(|n| n.location[0]), node.location[1] - mid(|n| n.location[1])];
    let map = paste(t, &copy(&g.node_tree, &inner), by);
    let old = t.links.clone();
    for l in &g.node_tree.links {
        match (ends(&l.from_node), ends(&l.to_node)) {
            (Some("NodeGroupInput"), None) => {
                let to = &map[&l.to_node];
                if let Some(o) = old.iter().find(|o| o.to_node == name && o.to_socket == l.from_socket) {
                    t.links.push(Link { from_node: o.from_node.clone(), from_socket: o.from_socket.clone(), to_node: to.clone(), to_socket: l.to_socket.clone() });
                } else if let Some(v) = node.inputs.get(&l.from_socket) {
                    t.nodes[to].inputs.insert(l.to_socket.clone(), v.clone());
                }
            }
            (None, Some("NodeGroupOutput")) => {
                for o in old.iter().filter(|o| o.from_node == name && o.from_socket == l.to_socket) {
                    t.links.push(Link { from_node: map[&l.from_node].clone(), from_socket: l.from_socket.clone(), to_node: o.to_node.clone(), to_socket: o.to_socket.clone() });
                }
            }
            _ => {}
        }
    }
    t.remove(name);
    Some(map.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wood() -> (Doc, Owner) {
        let mut d = Doc::startup();
        let o = Owner::Material("Material".into());
        let t = o.tree_mut(&mut d).unwrap();
        let c = t.add(Node::new("Texture Coordinate").unwrap());
        let n = t.add(Node::new("Noise Texture").unwrap());
        let r = t.add(Node::new("Color Ramp").unwrap());
        t.link(&c, "Object", &n, "Vector").unwrap();
        t.link(&n, "Fac", &r, "Fac").unwrap();
        t.link(&r, "Color", "Principled BSDF", "Base Color").unwrap();
        t.link(&n, "Fac", "Principled BSDF", "Roughness").unwrap();
        (d, o)
    }
    fn set(names: &[&str]) -> IndexSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn grouping_and_back_keeps_the_wiring() {
        let (mut d, o) = wood();
        let before = o.tree(&d).unwrap().clone();
        let name = make_group(&mut d, &o, &set(&["Noise Texture", "Color Ramp", "Material Output"])).unwrap();
        let t = o.tree(&d).unwrap();
        assert_eq!(t.nodes.len(), 4, "coordinate, shader, output, group");
        let g = &d.node_groups["NodeGroup"];
        assert_eq!((g.inputs.len(), g.outputs.len()), (1, 2));
        assert_eq!(g.inputs[0].kind, SocketKind::Vector);
        assert!(faults(&d, None, t).is_empty());
        assert!(faults(&d, Some(g), &g.node_tree).is_empty());
        ungroup(&mut d, &o, &name).unwrap();
        let t = o.tree(&d).unwrap();
        let sorted = |t: &NodeTree| {
            let mut l: Vec<[String; 4]> = t.links.iter().cloned().map(Into::into).collect();
            l.sort();
            l
        };
        assert_eq!(sorted(t), sorted(&before));
        assert_eq!(t.nodes.len(), before.nodes.len());
    }
    #[test]
    fn wrong_links_say_why() {
        let (mut d, o) = wood();
        let t = o.tree_mut(&mut d).unwrap();
        assert!(t.link("Principled BSDF", "BSDF", "Color Ramp", "Fac").is_ok());
        let t = o.tree(&d).unwrap();
        let f = faults(&d, None, t);
        let why: HashSet<&str> = f.values().copied().collect();
        assert!(why.iter().any(|w| w.contains("circle")), "{why:?}");
        assert_eq!(f.len(), 2, "ramp -> shader -> ramp: {f:?}");
    }
    #[test]
    fn insert_and_bridge() {
        let (mut d, o) = wood();
        let copy = d.clone();
        let t = o.tree_mut(&mut d).unwrap();
        let g = t.add(Node::new("Gamma").unwrap());
        let link = t.links.iter().find(|l| l.to_socket == "Base Color").unwrap().clone();
        assert!(insert_into(&copy, None, t, &g, &link));
        assert_eq!(t.input_link("Principled BSDF", "Base Color").unwrap().from_node, g);
        assert_eq!(t.input_link(&g, "Color").unwrap().from_node, "Color Ramp");
        bridge_out(&copy, None, t, &g);
        assert_eq!(t.input_link("Principled BSDF", "Base Color").unwrap(), &link);
        let sorted = |t: &NodeTree| {
            let mut l: Vec<String> = t.links.iter().map(|l| format!("{l:?}")).collect();
            l.sort();
            l
        };
        let before = o.tree(&copy).unwrap();
        assert_eq!((&t.nodes, sorted(t)), (&before.nodes, sorted(before)));
    }
    #[test]
    fn only_useful_sockets_show() {
        let (d, _) = wood();
        let count = |kind: &str, set: &[(&str, &str)]| {
            let mut n = Node::new(kind).unwrap();
            for (k, v) in set {
                n.set_prop(k, &json!(v)).unwrap();
            }
            (inputs(&d, None, &NodeTree::default(), "x", &n).len(), outputs(&d, None, &NodeTree::default(), "x", &n).len())
        };
        assert_eq!(count("Math", &[("operation", "SINE")]), (1, 1));
        assert_eq!(count("Math", &[("operation", "WRAP")]), (3, 1));
        assert_eq!(count("Vector Math", &[("operation", "DOT_PRODUCT")]), (2, 1));
        assert_eq!(count("Noise Texture", &[]), (6, 2));
        assert_eq!(count("Noise Texture", &[("noise_dimensions", "4D")]), (7, 2));
        assert_eq!(count("Voronoi Texture", &[("feature", "DISTANCE_TO_EDGE")]).1, 1);
        assert_eq!((words("MULTIPLY_ADD"), words("3D"), words("Linear")), ("Multiply Add".into(), "3D".into(), "Linear".into()));
    }
}
