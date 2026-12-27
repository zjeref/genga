//! Materials and their nodes. Genga's nodes carry Blender's names; what differs is translated here.

use super::{file::*, *};

/// Nodes that Genga has under another name, or something close to them.
fn substitute(kind: &str) -> Option<(&'static str, bool)> {
    Some(match kind {
        // the same thing
        "ShaderNodeBsdfAnisotropic" => ("ShaderNodeBsdfGlossy", true),
        "ShaderNodeSeparateRGB" | "ShaderNodeSeparateHSV" => ("ShaderNodeSeparateColor", true),
        "ShaderNodeCombineRGB" | "ShaderNodeCombineHSV" => ("ShaderNodeCombineColor", true),
        "ShaderNodeBsdfVelvet" => ("ShaderNodeBsdfSheen", true),
        "ShaderNodeOutputLight" => return None,
        // near enough
        "ShaderNodeBsdfMetallic" | "ShaderNodeEeveeSpecular" | "ShaderNodeBsdfHairPrincipled" | "ShaderNodeBsdfHair" => ("ShaderNodeBsdfPrincipled", false),
        "ShaderNodeBsdfRayPortal" => ("ShaderNodeBsdfTransparent", false),
        "ShaderNodeTexMusgrave" => ("ShaderNodeTexNoise", true),
        "ShaderNodeTexGabor" => ("ShaderNodeTexNoise", false),
        "ShaderNodeFloatCurve" | "ShaderNodeVectorCurve" => ("ShaderNodeRGBCurve", true),
        _ => return None,
    })
}
/// The name of a socket in Genga for an identifier (and a name) in the file.
fn socket(kind: &str, to: &str, id: &str, name: &str, output: bool, data_type: &str) -> Option<String> {
    let known = |s: &str| {
        let d = node_def(to).ok()?;
        (if output { d.output(s) } else { d.input(s) }).map(|_| s.to_string())
    };
    let renamed = match (kind, id) {
        ("ShaderNodeMix", _) => {
            // one set of sockets per type of data, all but one hidden
            let (stem, ty) = id.split_once('_')?;
            let want = match (stem, data_type) {
                ("Factor", _) => &["Float"][..],
                (_, "FLOAT") => &["Float"],
                (_, "VECTOR") => &["Vector"],
                (_, "ROTATION") => &["Rotation"],
                _ => &["Color"],
            };
            return want.contains(&ty).then(|| stem.to_string());
        }
        ("ShaderNodeBsdfPrincipled", s) => match s {
            "Subsurface" => "Subsurface Weight",
            "Specular" => "Specular IOR Level",
            "Transmission" => "Transmission Weight",
            "Clearcoat" | "Coat" => "Coat Weight",
            "Clearcoat Roughness" => "Coat Roughness",
            "Clearcoat Normal" => "Coat Normal",
            "Sheen" => "Sheen Weight",
            "Emission" => "Emission Color",
            s => s,
        },
        ("ShaderNodeBsdfMetallic", "Edge Tint") => "Specular Tint",
        ("ShaderNodeEeveeSpecular", "Emissive Color") => "Emission Color",
        ("ShaderNodeEeveeSpecular", "Clear Coat") => "Coat Weight",
        ("ShaderNodeEeveeSpecular", "Clear Coat Roughness") => "Coat Roughness",
        ("ShaderNodeBsdfHairPrincipled" | "ShaderNodeBsdfHair", "Color") => "Base Color",
        ("ShaderNodeBsdfHair", "RoughnessU") => "Roughness",
        ("ShaderNodeSeparateRGB" | "ShaderNodeSeparateHSV", "Image") | ("ShaderNodeCombineRGB", "Image") => "Color",
        (_, "R" | "H") if to.ends_with("Color") => "Red",
        (_, "G" | "S") if to.ends_with("Color") => "Green",
        (_, "B" | "V") if to.ends_with("Color") => "Blue",
        ("ShaderNodeBsdfVelvet", "Sigma") => "Roughness",
        ("ShaderNodeTexMusgrave", "Dimension") => "Roughness",
        ("ShaderNodeFloatCurve", "Factor") => "Fac",
        ("ShaderNodeFloatCurve", "Value") | ("ShaderNodeVectorCurve", "Vector") => "Color",
        ("ShaderNodeTexWhiteNoise", s) => s,
        (_, s) => s,
    };
    if kind == "NodeReroute" {
        return Some(if output { "Output" } else { "Input" }.into());
    }
    // older files write "Shader.001" for "Shader_001"; newer ones say "Factor" where older ones and Genga
    // say "Fac"; names help where identifiers changed
    let old = renamed.replace('.', "_");
    [renamed, &old, name, "Fac"].iter().take(if matches!(id, "Factor" | "Fac") || name == "Factor" { 4 } else { 3 }).find_map(|s| known(s))
}

fn default_value(s: &At) -> Option<Value> {
    let ty = s.int("type");
    let mut d = s.to("default_value")?;
    if !d.kind().starts_with("bNodeSocketValue") {
        // files before 2.9 do not say what these bytes are
        let kind = match ty { 0 => "Float", 1 => "Vector", 2 => "RGBA", 4 => "Boolean", 6 => "Int", 7 => "String", _ => return None };
        d = *s.all_as("default_value", &format!("bNodeSocketValue{kind}")).first()?;
    }
    Some(match ty {
        // a colour or a vector
        1 | 2 => d.value("value"),
        0 | 4 | 6 => json!(d.f("value")),
        7 => json!(d.text("value")),
        _ => return None,
    })
}
fn hidden(s: &At) -> bool {
    s.on("flag", 8)
}
/// What the nodes of a lamp say, when they are as simple as a colour times a strength:
/// colour, strength, temperature, and whether there is more to it.
pub fn emission(tree: &At) -> ([f32; 3], f32, Option<f32>, bool) {
    let links = tree.list("links");
    let from = |node: &At, id: &str| links.iter().find(|l| l.to("tonode").as_ref() == Some(node) && l.to("tosock").is_some_and(|s| s.text("identifier") == id)).and_then(|l| l.to("fromnode"));
    let input = |node: &At, id: &str| node.list("inputs").into_iter().find(|s| s.text("identifier") == id).and_then(|s| default_value(&s));
    let nodes = tree.list("nodes");
    let Some(e) = nodes.iter().find(|n| n.text("idname") == "ShaderNodeOutputLight").and_then(|o| from(o, "Surface")) else { return ([1.0; 3], 1.0, None, false) };
    if e.text("idname") != "ShaderNodeEmission" {
        return ([1.0; 3], 1.0, None, true);
    }
    let mut more = from(&e, "Strength").is_some();
    let mut strength = input(&e, "Strength").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    if more {
        // a falloff node passes its strength on
        if let Some(n) = from(&e, "Strength").filter(|n| n.text("idname") == "ShaderNodeLightFalloff" && from(n, "Strength").is_none()) {
            strength = input(&n, "Strength").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        } else {
            strength = 1.0;
        }
    }
    let rgb = |v: Option<Value>| v.and_then(|v| serde_json::from_value::<Vec<f32>>(v).ok()).filter(|v| v.len() >= 3).map_or([1.0; 3], |v| [v[0], v[1], v[2]]);
    let (mut color, mut kelvin) = (rgb(input(&e, "Color")), None);
    if let Some(n) = from(&e, "Color") {
        color = [1.0; 3];
        match &*n.text("idname") {
            "ShaderNodeBlackbody" if from(&n, "Temperature").is_none() => kelvin = input(&n, "Temperature").and_then(|v| v.as_f64()).map(|v| v as f32),
            "ShaderNodeRGB" => color = rgb(n.list("outputs").first().and_then(default_value)),
            _ => more = true,
        }
    }
    (color, strength, kelvin, more)
}

fn ramp(b: &At) -> Value {
    let n = b.int("tot").clamp(0, 32) as usize;
    let how = match b.int("ipotype") {
        1 => "EASE",
        2 => "B_SPLINE",
        3 => "CARDINAL",
        4 => "CONSTANT",
        _ => "LINEAR",
    };
    json!({ "interpolation": how, "elements": b.subs("data").iter().take(n).map(|e| json!({ "position": e.f("pos"), "color": [e.f("r"), e.f("g"), e.f("b"), e.f("a")] })).collect::<Vec<_>>() })
}
/// Red, green, blue and all together. `one` = the file has a single curve (Float Curve).
fn curves(m: &At, one: bool) -> Value {
    let straight = json!([[0.0, 0.0], [1.0, 1.0]]);
    let read = |c: &At| -> Value {
        let p: Vec<Value> = c.all_as("curve", "CurveMapPoint").iter().take(c.int("totpoint").max(0) as usize).map(|p| json!([p.f("x"), p.f("y")])).collect();
        if p.len() >= 2 { p.into() } else { straight.clone() }
    };
    let c = m.subs("cm");
    let at = |i: usize| c.get(i).map_or(straight.clone(), read);
    if one { json!({ "curves": [straight, straight, straight, at(0)] }) } else { json!({ "curves": [at(0), at(1), at(2), at(3)] }) }
}

impl<'a> Import<'a> {
    pub fn material(&mut self, address: u64) -> Option<String> {
        if let Some(n) = self.names.get(&address) {
            return Some(n.clone());
        }
        let (_, m) = self.f.datablock(address).filter(|(c, _)| c == b"MA")?;
        let name = id_name(&m);
        let color = [m.f("r"), m.f("g"), m.f("b"), m.f_or("a", 1.0)];
        let (metallic, roughness) = (m.f("metallic"), m.f_or("roughness", 0.5));
        let node_tree = match m.to("nodetree").filter(|_| m.int("use_nodes") != 0 || self.f.version >= 500) {
            Some(t) => self.tree(&t, &name),
            None => Material::simple([color[0], color[1], color[2]], metallic, roughness).node_tree,
        };
        let v = Material { node_tree, diffuse_color: Some(color), use_backface_culling: m.on("blend_flag", 4), pass_index: m.int("index") as i32, ..Default::default() };
        let n = self.doc.add_material(&name, v);
        self.names.insert(address, n.clone());
        Some(n)
    }

    /// A group of nodes; `instance` tells what goes in and out.
    fn node_group(&mut self, address: u64, instance: &At<'a>) -> Option<String> {
        if let Some(n) = self.names.get(&address) {
            return Some(n.clone());
        }
        let (_, t) = self.f.datablock(address).filter(|(c, _)| c == b"NT")?;
        let name = id_name(&t);
        let mut sides = [vec![], vec![]];
        for (side, list) in [instance.list("inputs"), instance.list("outputs")].iter().enumerate() {
            let mut names: HashMap<String, String> = HashMap::new();
            for s in list.iter().filter(|s| !hidden(s)) {
                let kind = match s.int("type") {
                    1 => SocketKind::Vector,
                    2 => SocketKind::Color,
                    3 => SocketKind::Shader,
                    4 => SocketKind::Bool,
                    6 => SocketKind::Int,
                    0 => SocketKind::Float,
                    _ => continue,
                };
                let n = unique_name(&s.text("name"), |n| names.values().any(|v| v == n));
                names.insert(s.text("identifier"), n.clone());
                let default = default_value(s).and_then(|v| SocketValue::coerce(&v, kind).ok());
                sides[side].push(GroupSocket { name: n, kind, default });
            }
            self.group_sockets.insert((address, side == 1), names);
        }
        // named before its nodes are read: a damaged file may contain itself
        let n = self.doc.add_node_group(&name, NodeGroup::default());
        self.names.insert(address, n.clone());
        let [inputs, outputs] = sides;
        let node_tree = self.nodes(&t, &name, Some(address));
        if let Ok(g) = self.doc.node_group_mut(&n) {
            *g = NodeGroup { node_tree, inputs, outputs };
        }
        Some(n)
    }

    pub fn tree(&mut self, t: &At<'a>, who: &str) -> NodeTree {
        self.nodes(t, who, None)
    }

    /// `group`: the address of the group these nodes are in.
    fn nodes(&mut self, t: &At<'a>, who: &str, group: Option<u64>) -> NodeTree {
        let mut out = NodeTree::default();
        // what each node of the file became: its kind in Genga, its type of data, its group
        let mut became: HashMap<String, (String, String, u64)> = HashMap::new();
        let all = t.list("nodes");
        let is_output = |k: &str| matches!(k, "ShaderNodeOutputMaterial" | "ShaderNodeOutputWorld");
        // the output in use: the active one, or one for Cycles
        let last = all.iter().filter(|n| is_output(&n.text("idname"))).max_by_key(|n| (n.int("custom1") != 1, n.on("flag", 64), n.int("custom1") == 2)).map(|n| n.text("name"));
        for n in &all {
            let (kind, name) = (n.text("idname"), n.text("name"));
            if is_output(&kind) && last.as_ref() != Some(&name) {
                continue;
            }
            let mut to = kind.clone();
            if node_def(&kind).is_err() {
                match substitute(&kind) {
                    Some((k, same)) => {
                        to = k.into();
                        if !same {
                            self.lacks(format!("the node \"{}\", replaced by \"{}\"", label(&kind), node_def(k).map_or(k, |d| &d.label)), who);
                        }
                    }
                    None => {
                        if !matches!(&*kind, "ShaderNodeOutputAOV" | "ShaderNodeOutputLight" | "ShaderNodeOutputLineStyle") && !n.on("flag", 512) {
                            self.lacks(format!("the node \"{}\", which Genga does not have", label(&kind)), who);
                        }
                        continue;
                    }
                }
            }
            let Ok(mut node) = Node::new(&to) else { continue };
            let v = fields::read(&kind, n);
            let data_type = v.get("data_type").and_then(|d| d.as_str()).unwrap_or("").to_string();
            for (k, v) in v {
                let _ = node.set_prop(&k, &v);
            }
            let id = n.address("id");
            self.special(n, &kind, &mut node, who);
            if to == "ShaderNodeGroup" {
                match self.node_group(id, n) {
                    Some(g) => _ = node.props.insert("node_tree".into(), json!(g)),
                    None => {
                        self.lacks("a node group that is missing from the file", who);
                        continue;
                    }
                }
            }
            // ---- values
            for s in n.list("inputs").iter().filter(|s| !hidden(s) || kind == "ShaderNodeMix") {
                let (i, label) = (s.text("identifier"), s.text("name"));
                let Some(v) = default_value(s) else { continue };
                if to == "ShaderNodeGroup" {
                    if let Some(g) = self.group_sockets.get(&(id, false)).and_then(|m| m.get(&i)) {
                        let v = match s.int("type") {
                            1 => SocketValue::coerce(&v, SocketKind::Vector),
                            2 => SocketValue::coerce(&v, SocketKind::Color),
                            _ => SocketValue::coerce(&v, SocketKind::Float),
                        };
                        if let Ok(v) = v {
                            node.inputs.insert(g.clone(), v);
                        }
                    }
                } else if let Some(name) = socket(&kind, &to, &i, &label, false, &data_type).filter(|n| node.inputs.contains_key(n)) {
                    // the others (Vector of a texture, Normal) have no value of their own, whatever the file says
                    let _ = node.set_input(&name, &v);
                }
            }
            if !node.outputs.is_empty() {
                for s in n.list("outputs") {
                    if let (Some(v), Some(have)) = (default_value(&s), node.outputs.get_mut(&s.text("identifier"))) {
                        let kind = match have {
                            SocketValue::Color(_) => SocketKind::Color,
                            SocketValue::Vector(_) => SocketKind::Vector,
                            _ => SocketKind::Float,
                        };
                        if let Ok(v) = SocketValue::coerce(&v, kind) {
                            *have = v;
                        }
                    }
                }
            }
            self.older(n, &kind, &mut node);
            node.location = if n.has("location") { n.floats("location") } else { [n.f("locx"), n.f("locy")] };
            node.label = n.text("label");
            node.mute = n.on("flag", 512);
            node.hide = n.on("flag", 8);
            if let Some(p) = n.to("parent") {
                node.parent = Some(p.text("name"));
            }
            out.nodes.insert(name.clone(), node);
            became.insert(name, (kind, data_type, if to == "ShaderNodeGroup" { id } else { 0 }));
        }
        // a frame that was left out holds nothing
        let names: HashSet<String> = out.nodes.keys().cloned().collect();
        out.nodes.values_mut().for_each(|n| n.parent = n.parent.take().filter(|p| names.contains(p)));

        // ---- links
        let mut taken: HashSet<(String, String)> = HashSet::new();
        for l in t.list("links") {
            let (Some(from), Some(to), Some(a), Some(b)) = (l.to("fromnode"), l.to("tonode"), l.to("fromsock"), l.to("tosock")) else { continue };
            if l.on("flag", 16) || hidden(&a) || hidden(&b) {
                continue;
            }
            let end = |n: &At, s: &At, output: bool| -> Option<(String, String)> {
                let name = n.text("name");
                let (kind, data_type, inner) = became.get(&name)?;
                let (id, label) = (s.text("identifier"), s.text("name"));
                let place = match &**kind {
                    "NodeGroupInput" => self.group_sockets.get(&(group?, false))?.get(&id)?.clone(),
                    "NodeGroupOutput" => self.group_sockets.get(&(group?, true))?.get(&id)?.clone(),
                    "ShaderNodeGroup" => self.group_sockets.get(&(*inner, output))?.get(&id)?.clone(),
                    k => socket(k, &out.nodes.get(&name)?.kind, &id, &label, output, data_type)?,
                };
                Some((name, place))
            };
            if let (Some((from_node, from_socket)), Some((to_node, to_socket))) = (end(&from, &a, true), end(&to, &b, false)) {
                if taken.insert((to_node.clone(), to_socket.clone())) {
                    out.links.push(Link { from_node, from_socket, to_node, to_socket });
                }
            }
        }
        out
    }

    /// Settings that are not plain numbers.
    fn special(&mut self, n: &At<'a>, kind: &str, node: &mut Node, who: &str) {
        let s = n.to("storage");
        match kind {
            "ShaderNodeTexImage" | "ShaderNodeTexEnvironment" => {
                let image = self.image(n.address("id"));
                if let (Some(name), Some(s)) = (&image, &s) {
                    // pictures that change with time
                    let u = s.sub("iuser");
                    if let Ok(i) = self.doc.image_mut(name).map(|i| (i.filepath.is_empty(), i)) {
                        if !i.0 && u.int("frames") > 1 {
                            i.1.frame_duration = u.int("frames").clamp(1, 1 << 20) as u32;
                            i.1.frame_start = u.int("sfra") as i32;
                        }
                    }
                }
                node.props.insert("image".into(), json!(image));
            }
            "ShaderNodeValToRGB" => {
                if let Some(s) = s {
                    let _ = node.set_prop("color_ramp", &ramp(&s));
                }
            }
            "ShaderNodeRGBCurve" | "ShaderNodeVectorCurve" | "ShaderNodeFloatCurve" => {
                if let Some(s) = s {
                    let _ = node.set_prop("mapping", &curves(&s, kind == "ShaderNodeFloatCurve"));
                    if kind == "ShaderNodeVectorCurve" {
                        // x, y, z only
                        if let Some(c) = node.props["mapping"]["curves"].as_array_mut() {
                            c[3] = json!([[0.0, 0.0], [1.0, 1.0]]);
                        }
                    }
                }
            }
            "ShaderNodeAttribute" => {
                if let Some(s) = s {
                    let _ = node.set_prop("attribute_name", &json!(s.text("name")));
                    if s.int("type") != 0 {
                        self.lacks("an Attribute node that reads from the object or view layer, not from the shape", who);
                    }
                }
            }
            "ShaderNodeTexCoord" if n.address("id") != 0 => self.lacks("texture coordinates of another object; Genga uses the object's own", who),
            "ShaderNodeBsdfAnisotropic" | "ShaderNodeBsdfRefraction" => {
                let d = [(0, "BECKMANN"), (1, "SHARP"), (2, "GGX"), (3, "ASHIKHMIN_SHIRLEY"), (4, "MULTI_GGX")].iter().find(|d| d.0 == n.int("custom1")).map_or("GGX", |d| d.1);
                let _ = node.set_prop("distribution", &json!(d));
            }
            "ShaderNodeSeparateHSV" | "ShaderNodeCombineHSV" => _ = node.set_prop("mode", &json!("HSV")),
            "ShaderNodeMath" if n.int("custom1") == 0 => {}
            "ShaderNodeBsdfMetallic" => {
                let _ = node.set_input("Metallic", &json!(1.0));
            }
            _ => {}
        }
    }

    /// Settings whose meaning changed between versions of Blender.
    fn older(&mut self, n: &At<'a>, kind: &str, node: &mut Node) {
        let input = |id: &str| n.list("inputs").into_iter().find(|s| s.text("identifier") == id).and_then(|s| default_value(&s));
        let number = |id: &str| input(id).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let v = self.f.version;
        match kind {
            "ShaderNodeBsdfPrincipled" if v < 400 => {
                // subsurface radius had no scale of its own
                let _ = node.set_input("Subsurface Scale", &json!(1.0));
                // tints were amounts, not colours
                let base: Vec<f32> = input("Base Color").and_then(|b| serde_json::from_value(b).ok()).unwrap_or(vec![0.8; 4]);
                let tint = |t: f32| json!([0, 1, 2].iter().map(|i| 1.0 + (base[*i] - 1.0) * t).chain([1.0]).collect::<Vec<f32>>());
                let _ = node.set_input("Specular Tint", &tint(number("Specular Tint")));
                let _ = node.set_input("Sheen Tint", &tint(number("Sheen Tint")));
                if input("Emission Strength").is_none() {
                    let _ = node.set_input("Emission Strength", &json!(1.0));
                }
                // black light with full strength means no light
                if input("Emission").is_some_and(|e| e.as_array().is_some_and(|a| a.iter().take(3).all(|c| c.as_f64() == Some(0.0)))) && !self.linked_input(n, "Emission") {
                    let _ = node.set_input("Emission Color", &json!([1.0, 1.0, 1.0, 1.0]));
                    let _ = node.set_input("Emission Strength", &json!(0.0));
                }
            }
            // the roughness of a file is squared, the one of the node is not
            "ShaderNodeBsdfGlossy" | "ShaderNodeBsdfGlass" | "ShaderNodeBsdfRefraction" | "ShaderNodeBsdfAnisotropic" if v < 280 => {
                let _ = node.set_input("Roughness", &json!(number("Roughness").max(0.0).sqrt()));
            }
            "ShaderNodeMapping" if v < 281 => {
                // the values were settings of the node, not sockets
                if let Some(s) = n.to("storage").filter(|s| s.has("loc")) {
                    for (socket, field) in [("Location", "loc"), ("Rotation", "rot"), ("Scale", "size")] {
                        let _ = node.set_input(socket, &json!(s.vec3(field)));
                    }
                    let kind = ["TEXTURE", "POINT", "VECTOR", "NORMAL"].get(s.int("type") as usize).copied().unwrap_or("POINT");
                    let _ = node.set_prop("vector_type", &json!(kind));
                }
            }
            _ => {}
        }
    }
    /// The name in Genga of a socket of a node.
    pub fn socket_of(&self, n: &At<'a>, s: &At<'a>, output: bool) -> Option<String> {
        let kind = n.text("idname");
        let (id, name) = (s.text("identifier"), s.text("name"));
        if kind == "ShaderNodeGroup" {
            return self.group_sockets.get(&(n.address("id"), output))?.get(&id).cloned();
        }
        let to = if node_def(&kind).is_ok() { &*kind } else { substitute(&kind)?.0 };
        let v = fields::read(&kind, n);
        socket(&kind, to, &id, &name, output, v.get("data_type").and_then(|d| d.as_str()).unwrap_or(""))
    }
    fn linked_input(&self, n: &At, id: &str) -> bool {
        n.list("inputs").iter().any(|s| s.text("identifier") == id && s.address("link") != 0)
    }
}

/// "ShaderNodeTexGabor" -> "Tex Gabor"
fn label(kind: &str) -> String {
    let k = kind.trim_start_matches("ShaderNode").trim_start_matches("Node");
    let mut out = String::new();
    for (i, c) in k.char_indices() {
        if i > 0 && c.is_uppercase() && !out.ends_with(|p: char| p.is_uppercase()) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_names_of_all_ages() {
        let s = |kind: &str, id: &str, name: &str, out: bool| socket(kind, substitute(kind).map_or(kind, |s| s.0), id, name, out, "").unwrap_or_default();
        // before 2.80 a dot, and two sockets of one name
        assert_eq!(s("ShaderNodeMixShader", "Shader.001", "Shader", false), "Shader_001");
        assert_eq!(s("ShaderNodeMixShader", "Shader_001", "Shader", false), "Shader_001");
        assert_eq!(s("ShaderNodeMath", "Value.001", "Value", false), "Value_001");
        assert_eq!(s("ShaderNodeBsdfPrincipled", "Specular", "Specular", false), "Specular IOR Level");
        assert_eq!(s("ShaderNodeMixShader", "Factor", "Factor", false), "Fac");
        // these have no value of their own, a typed-in one would hide the UV map
        assert!(!Node::new("ShaderNodeTexImage").unwrap().inputs.contains_key("Vector"));
        assert!(!Node::new("ShaderNodeBsdfPrincipled").unwrap().inputs.contains_key("Normal"));
    }
}
