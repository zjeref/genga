//! Materials, node groups and their nodes.

use super::*;

/// Number of a kind of node, and the structure with its settings.
fn known(kind: &str) -> Option<(i32, Option<&'static str>)> {
    include_str!("nodes.txt").lines().map(|l| l.split(' ').collect::<Vec<_>>()).find(|w| w[0] == kind).map(|w| (w[1].parse().unwrap(), w.get(2).copied()))
}
fn number(k: SocketKind) -> (i32, &'static str) {
    match k {
        SocketKind::Float => (0, "Float"),
        SocketKind::Vector => (1, "Vector"),
        SocketKind::Color => (2, "Color"),
        SocketKind::Shader => (3, "Shader"),
        SocketKind::Bool => (4, "Bool"),
        SocketKind::Int => (6, "Int"),
    }
}

/// What stands in for the nodes that only Genga has: kind, and its sockets by Genga's names.
fn substitute(kind: &str) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
    Some(match kind {
        "GengaToon" => ("ShaderNodeBsdfPrincipled", &[("Color", "Base Color"), ("Normal", "Normal"), ("Alpha", "Alpha"), ("Emission Color", "Emission Color"), ("Emission Strength", "Emission Strength"), ("BSDF", "BSDF")]),
        "GengaSkyAnime" => ("ShaderNodeRGB", &[("Color", "Color")]),
        "GengaTime" => ("ShaderNodeValue", &[("Seconds", "Value"), ("Frame", "Value")]),
        _ => return None,
    })
}

struct Socket {
    /// in Genga
    name: String,
    /// in the file
    id: String,
    label: String,
    kind: SocketKind,
    value: Option<SocketValue>,
}

/// The type of data of a Mix node is part of the names of its sockets.
fn mix(node: &Node) -> (&'static str, SocketKind) {
    match node.prop_str("data_type") {
        "FLOAT" => ("Float", SocketKind::Float),
        "VECTOR" => ("Vector", SocketKind::Vector),
        _ => ("Color", SocketKind::Color),
    }
}

impl Write {
    pub fn material(&mut self, name: &str) {
        let m = self.doc.materials[name].clone();
        let mut r = self.start(Kind::Material, name, "Material", "MA");
        let c = m.diffuse_color.unwrap_or([0.8, 0.8, 0.8, 1.0]);
        r.set("r", c[0]).set("g", c[1]).set("b", c[2]).set("a", c[3]).bit("blend_flag", 4, m.use_backface_culling).set("index", m.pass_index);
        if let Some((_, n)) = m.node_tree.find("ShaderNodeBsdfPrincipled") {
            r.set("metallic", n.inputs.get("Metallic").map_or(0.0, |v| v.as_f32())).set("roughness", n.inputs.get("Roughness").map_or(0.5, |v| v.as_f32()));
        }
        let tree = self.tree(&m.node_tree, r.address, Kind::Material, name);
        let a = self.anim(Kind::Material, name, anim::Side::Own);
        r.set("nodetree", tree).set("adt", a);
        self.o.id(b"MA", &r);
    }

    /// The nodes that belong to a material or world.
    pub fn tree(&mut self, t: &NodeTree, owner: To, kind: Kind, name: &str) -> To {
        let mut r = self.o.rec("bNodeTree");
        r.set("id.name", "NTShader Nodetree").set("id.flag", 1024).set("owner_id", owner);
        self.nodes(&mut r, t, None, name);
        let a = self.anim(kind, name, anim::Side::Nodes);
        r.set("adt", a);
        self.o.put(&r)
    }

    pub fn node_group(&mut self, name: &str) {
        let g = self.doc.node_groups[name].clone();
        let mut r = self.start(Kind::NodeGroup, name, "bNodeTree", "NT");
        let a = self.anim(Kind::NodeGroup, name, anim::Side::Nodes);
        r.set("adt", a);
        self.nodes(&mut r, &g.node_tree, Some(&g), name);
        // ---- what goes in and out
        let mut items = vec![];
        for (output, s) in g.outputs.iter().map(|s| (true, s)).chain(g.inputs.iter().map(|s| (false, s))) {
            let (_, ty) = number(s.kind);
            let mut i = self.o.rec("bNodeTreeInterfaceSocket");
            let id = socket_id(&g, output, &s.name).unwrap_or_default();
            let texts = [s.name.as_str(), &format!("NodeSocket{ty}"), &id].map(|t| self.o.text(t));
            i.set("item.item_type", 1).set("name", texts[0]).set("socket_type", texts[1]).set("identifier", texts[2]).set("flag", if output { 2 } else { 1 });
            let value = self.value(s.kind, s.default.as_ref());
            i.set("socket_data", value);
            items.push(self.o.put(&i));
        }
        let count = items.len();
        let items = self.o.pointers(&items);
        r.set("tree_interface.root_panel.items_array", items).set("tree_interface.root_panel.items_num", count).set("tree_interface.next_uid", count + 1);
        self.o.id(b"NT", &r);
    }

    /// The value of a socket.
    fn value(&mut self, kind: SocketKind, v: Option<&SocketValue>) -> To {
        let ty = match kind {
            SocketKind::Float => "Float",
            SocketKind::Int => "Int",
            SocketKind::Bool => "Boolean",
            SocketKind::Vector => "Vector",
            SocketKind::Color => "RGBA",
            SocketKind::Shader => return To(0),
        };
        let mut r = self.o.rec(&format!("bNodeSocketValue{ty}"));
        if let Some(v) = v {
            match kind {
                SocketKind::Vector => { let c = v.as_rgba(); r.set("value", [c[0], c[1], c[2]]) }
                SocketKind::Color => r.set("value", v.as_rgba()),
                SocketKind::Float => r.set("value", v.as_f32()),
                _ => r.set("value", v.as_f32().round()),
            };
        }
        self.o.put(&r)
    }

    fn sockets(&self, n: &Node, group: Option<&NodeGroup>, output: bool) -> Vec<Socket> {
        let of_group = |g: &NodeGroup, out: bool| -> Vec<Socket> {
            (if out { &g.outputs } else { &g.inputs }).iter().map(|s| Socket {
                name: s.name.clone(), id: socket_id(g, out, &s.name).unwrap_or_default(), label: s.name.clone(), kind: s.kind,
                value: n.inputs.get(&s.name).cloned().filter(|_| !out).or_else(|| s.default.clone()),
            }).collect()
        };
        match (&*n.kind, group) {
            ("NodeGroupInput", Some(g)) => return if output { of_group(g, false) } else { vec![] },
            ("NodeGroupOutput", Some(g)) => return if output { vec![] } else { of_group(g, true) },
            ("ShaderNodeGroup", _) => return self.doc.node_groups.get(n.prop_str("node_tree")).map_or(vec![], |g| of_group(g, output)),
            _ => {}
        }
        let Ok(def) = node_def(&n.kind) else { return vec![] };
        let other = substitute(&n.kind).map(|s| s.1);
        let mut out: Vec<Socket> = vec![];
        for s in if output { &def.outputs } else { &def.inputs } {
            let value = if output { n.outputs.get(&s.name) } else { n.inputs.get(&s.name) }.cloned();
            let (mut id, mut kind) = (s.name.clone(), s.kind);
            if let Some(o) = other {
                let Some(o) = o.iter().find(|o| o.0 == s.name) else { continue };
                id = o.1.into();
                // two outputs may have become one
                if out.iter().any(|s| s.id == id) {
                    continue;
                }
            } else if n.kind == "ShaderNodeMix" {
                let (ty, k) = mix(n);
                let factor = s.name == "Factor";
                id = format!("{}_{}", s.name, if factor { "Float" } else { ty });
                kind = if factor { SocketKind::Float } else { k };
            }
            let label = id.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
            out.push(Socket { name: s.name.clone(), label: if n.kind == "ShaderNodeMix" { s.name.clone() } else { label.into() }, id, kind, value });
        }
        out
    }

    fn nodes(&mut self, r: &mut Rec, t: &NodeTree, group: Option<&NodeGroup>, who: &str) {
        let mut all: IndexMap<&String, Rec> = IndexMap::new();
        // (node, output, Genga's name) -> address
        let mut ends: HashMap<(&str, bool, String), To> = HashMap::new();
        for (i, (name, n)) in t.nodes.iter().enumerate() {
            let other = substitute(&n.kind);
            if n.kind == "GengaToon" {
                self.lacks("an anime material, which became a plain one", who);
            } else if n.kind == "GengaSkyAnime" {
                self.lacks("the painted sky, which became one colour", who);
            }
            let kind = other.map_or(&*n.kind, |o| o.0);
            let mut x = self.o.rec("bNode");
            x.set("name", name.as_str()).set("identifier", i + 1).set("idname", kind).set("label", n.label.as_str());
            x.set("locx", n.location[0]).set("locy", n.location[1]).bit("flag", 512, n.mute).bit("flag", 8, n.hide);
            let (number, storage) = known(kind).unwrap_or((match kind { "ShaderNodeGroup" => 2, "NodeGroupInput" => 7, _ => 8 }, None));
            x.set("type", number);
            if matches!(kind, "ShaderNodeOutputMaterial" | "ShaderNodeOutputWorld") {
                x.bit("flag", 64, true);
            }
            let mut s = storage.map(|s| self.o.rec(s));
            fields::write(&n.kind, &n.props, &mut x, "storage", s.as_mut());
            self.special(n, &mut x, s.as_mut());
            // names that got new numbers in Blender 5, as older ones know them
            match (kind, &mut s) {
                ("ShaderNodeBsdfPrincipled", _) if x.int("custom2") == 6 => _ = x.set("custom2", 4),
                ("ShaderNodeTexSky", Some(s)) if s.int("sky_model") == 3 => _ = s.set("sky_model", 2),
                _ => {}
            }
            if let Some(s) = s {
                let to = self.o.put(&s);
                x.set("storage", to);
            }
            for output in [false, true] {
                let mut list = vec![];
                let sockets = self.sockets(n, group, output);
                let ids: Vec<String> = sockets.iter().map(|s| s.id.clone()).collect();
                for mut s in sockets {
                    if kind == "ShaderNodeRGB" && other.is_some() {
                        s.value = n.inputs.get("Zenith Color").cloned();
                    }
                    let (number, ty) = self::number(s.kind);
                    let mut k = self.o.rec("bNodeSocket");
                    let value = self.value(s.kind, s.value.as_ref());
                    k.set("identifier", s.id.as_str()).set("name", s.label.as_str()).set("type", number).set("idname", &format!("NodeSocket{ty}")).set("in_out", if output { 2 } else { 1 });
                    k.set("limit", if output { 4095 } else { 1 }).set("default_value", value);
                    ends.insert((name, output, s.name), k.address);
                    list.push(k);
                }
                if n.kind == "ShaderNodeMix" {
                    list = self.all_of_mix(ids.into_iter().zip(list).collect(), output);
                }
                // plain, without highlights, unless the values say so
                if n.kind == "GengaToon" && !output {
                    for (id, v) in [("Roughness", 1.0), ("Specular IOR Level", 0.0)] {
                        let mut k = self.o.rec("bNodeSocket");
                        let value = self.value(SocketKind::Float, Some(&SocketValue::Float(v)));
                        k.set("identifier", id).set("name", id).set("idname", "NodeSocketFloat").set("in_out", 1).set("default_value", value);
                        list.push(k);
                    }
                }
                if other.is_some() && output && list.len() == 1 {
                    for s in &node_def(&n.kind).unwrap().outputs {
                        ends.entry((name, true, s.name.clone())).or_insert(list[0].address);
                    }
                }
                self.o.list(&mut x, if output { "outputs" } else { "inputs" }, list);
            }
            all.insert(name, x);
        }
        for (name, n) in &t.nodes {
            if let Some(p) = n.parent.as_ref().and_then(|p| all.get(p)).map(|p| p.address) {
                all[name].set("parent", p);
            }
        }
        let links = t.links.iter().filter_map(|l| {
            let from = *ends.get(&(l.from_node.as_str(), true, l.from_socket.clone()))?;
            let to = *ends.get(&(l.to_node.as_str(), false, l.to_socket.clone()))?;
            let mut k = self.o.rec("bNodeLink");
            k.set("fromnode", all.get(&l.from_node)?.address).set("tonode", all.get(&l.to_node)?.address).set("fromsock", from).set("tosock", to);
            Some(k)
        }).collect();
        self.o.list(r, "nodes", all.into_values().collect());
        self.o.list(r, "links", links);
    }

    /// A Mix node has sockets for every type of data, and hides those of the other types.
    fn all_of_mix(&mut self, mut used: HashMap<String, Rec>, output: bool) -> Vec<Rec> {
        let names: &[&str] = if output { &["Result"] } else { &["Factor", "A", "B"] };
        let types = [("Float", 0), ("Vector", 1), ("Color", 2), ("Rotation", 14)];
        let mut out = vec![];
        for group in if output { vec![&names[..]] } else { vec![&names[..1], &names[1..]] } {
            for (ty, number) in types.iter().filter(|t| group != ["Factor"] || t.1 < 2) {
                for name in group {
                    let id = format!("{name}_{ty}");
                    out.push(used.remove(&id).unwrap_or_else(|| {
                        let value = self.o.rec(&format!("bNodeSocketValue{}", if *ty == "Color" { "RGBA" } else { ty }));
                        let value = self.o.put(&value);
                        let mut k = self.o.rec("bNodeSocket");
                        k.set("identifier", id.as_str()).set("name", *name).set("type", *number).set("idname", &format!("NodeSocket{ty}")).set("in_out", if output { 2 } else { 1 });
                        k.set("limit", if output { 4095 } else { 1 }).set("default_value", value).bit("flag", 8, true);
                        k
                    }));
                }
            }
        }
        out
    }

    /// Settings that are not plain numbers.
    fn special(&mut self, n: &Node, x: &mut Rec, storage: Option<&mut Rec>) {
        match (&*n.kind, storage) {
            ("ShaderNodeTexImage" | "ShaderNodeTexEnvironment", Some(s)) => {
                let image = n.prop_str("image").to_string();
                x.set("id", self.to(Kind::Image, &image));
                if let Some(i) = self.doc.images.get(&image).filter(|i| i.frame_duration > 1) {
                    s.set("iuser.frames", i.frame_duration).set("iuser.sfra", i.frame_start).set("iuser.offset", i.frame_start - 1).set("iuser.cycl", 1);
                }
            }
            ("ShaderNodeGroup", _) => _ = x.set("id", self.to(Kind::NodeGroup, n.prop_str("node_tree"))),
            ("ShaderNodeAttribute", Some(s)) => _ = s.set("name", n.prop_str("attribute_name")),
            ("ShaderNodeValToRGB", Some(s)) => {
                let Some(ramp) = n.props.get("color_ramp") else { return };
                let how = ["LINEAR", "EASE", "B_SPLINE", "CARDINAL", "CONSTANT"].iter().position(|h| ramp["interpolation"] == *h).unwrap_or(0);
                let all = ramp["elements"].as_array().cloned().unwrap_or_default();
                s.set("ipotype", how).set("tot", all.len().min(32));
                for (i, e) in all.iter().take(32).enumerate() {
                    let at = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
                    s.set(&format!("data[{i}].pos"), at(&e["position"]));
                    for (k, f) in ["r", "g", "b", "a"].iter().enumerate() {
                        s.set(&format!("data[{i}].{f}"), e["color"].get(k).map_or(1.0, at));
                    }
                }
            }
            ("ShaderNodeRGBCurve", Some(s)) => {
                for i in 0..4 {
                    let points: Vec<[f32; 2]> = n.props.get("mapping").and_then(|m| serde_json::from_value(m["curves"][i].clone()).ok()).unwrap_or(vec![[0.0, 0.0], [1.0, 1.0]]);
                    let all: Vec<Rec> = points.iter().map(|p| { let mut c = self.o.rec("CurveMapPoint"); c.set("x", p[0]).set("y", p[1]); c }).collect();
                    let to = self.o.array(&all);
                    s.set(&format!("cm[{i}].curve"), to).set(&format!("cm[{i}].totpoint"), all.len());
                }
            }
            _ => {}
        }
    }

    /// The path that Blender has for an input or output of a node: `inputs["Roughness"]`, or its place
    /// where several have one name.
    pub fn socket_path(&self, n: &Node, group: Option<&NodeGroup>, output: bool, name: &str) -> Option<String> {
        let all = self.sockets(n, group, output);
        let i = all.iter().position(|s| s.name == name)?;
        let side = if output { "outputs" } else { "inputs" };
        let s = &all[i];
        if n.kind == "ShaderNodeMix" {
            // every type of data has its own sockets, all but one hidden
            let at = match (&*s.name, mix(n).0) { ("Factor", _) => 0, ("A", "Float") => 2, (_, "Float") => 3, ("A", "Vector") => 4, (_, "Vector") => 5, ("A", _) => 6, _ => 7 };
            return Some(format!("{side}[{at}]"));
        }
        let alone = all.iter().filter(|o| o.label == s.label).count() == 1 && s.id != "Fac";
        Some(if alone { format!("{side}[{}]", props::quote(&s.label)) } else { format!("{side}[{i}]") })
    }
}

/// Inputs and outputs of a group are told apart by a number.
fn socket_id(g: &NodeGroup, output: bool, name: &str) -> Option<String> {
    let i = if output { g.outputs.iter().position(|s| s.name == name)? } else { g.outputs.len() + g.inputs.iter().position(|s| s.name == name)? };
    Some(format!("Socket_{i}"))
}
