//! Building node trees for imported materials.

use crate::*;

/// An output socket: node name and socket name.
pub type Out = (String, &'static str);

/// A picture as a material uses it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tex {
    pub image: String,
    /// UV map name; empty = the active one
    pub uv: String,
    /// offset, rotation (radians, counter-clockwise), scale; origin bottom left
    pub transform: Option<([f32; 2], f32, [f32; 2])>,
    /// "REPEAT", "EXTEND", "MIRROR", "CLIP"
    pub extension: &'static str,
    /// the vertical direction when it differs, and half a pixel in both directions
    pub vertical: Option<(&'static str, [f32; 2])>,
    /// no smoothing between pixels
    pub closest: bool,
    /// moves with time: units per second in x and y, radians per second
    pub scroll: [f32; 3],
}

/// A material under construction: shader and output are there, helpers hang more nodes to the left.
pub struct Graph {
    pub tree: NodeTree,
    pub shader: String,
    /// image nodes made so far, so that two uses of a picture share one node
    images: Vec<(Tex, String)>,
    row: f32,
    /// give every picture a Mapping node, for something that wants to move it
    pub always_map: bool,
}
impl Graph {
    pub fn principled() -> Self {
        Self::around(NodeTree::principled())
    }
    pub fn toon() -> Self {
        Self::around(NodeTree::toon())
    }
    fn around(tree: NodeTree) -> Self {
        Graph { shader: tree.nodes.keys().next().unwrap().clone(), tree, images: vec![], row: 600.0, always_map: false }
    }
    pub fn add(&mut self, kind: &str, label: &str, x: f32) -> String {
        let mut n = Node::new(kind).expect("node type is in the catalogue").at(x, self.row);
        n.label = label.into();
        self.tree.add(n)
    }
    /// Start a new row of nodes below the ones made so far.
    pub fn next_row(&mut self) {
        self.row -= 300.0;
    }
    pub fn set(&mut self, node: &str, input: &str, v: SocketValue) {
        self.tree.nodes[node].inputs.insert(input.into(), v);
    }
    pub fn prop(&mut self, node: &str, name: &str, v: impl Into<Value>) {
        self.tree.nodes[node].props.insert(name.into(), v.into());
    }
    pub fn link(&mut self, from: &Out, to: &str, input: &str) {
        self.tree.link(&from.0, from.1, to, input).expect("sockets exist");
    }
    pub fn color(&mut self, input: &str, c: [f32; 3]) {
        let s = self.shader.clone();
        self.set(&s, input, SocketValue::Color([c[0], c[1], c[2], 1.0]));
    }
    pub fn value(&mut self, input: &str, v: f32) {
        let s = self.shader.clone();
        self.set(&s, input, SocketValue::Float(v));
    }
    pub fn output(&self) -> String {
        self.tree.find("ShaderNodeOutputMaterial").expect("materials start with one").0.clone()
    }
    /// Mix something over what an input has now; returns the Mix node, whose "B" is still free.
    pub fn over(&mut self, input: &str, factor: f32) -> String {
        let n = self.add("ShaderNodeMix", input, -100.0);
        self.set(&n, "Factor", SocketValue::Float(factor));
        let s = self.shader.clone();
        let now = self.tree.nodes[&s].inputs[input].clone();
        self.set(&n, "A", now);
        if let Some(l) = self.tree.input_link(&s, input).cloned() {
            self.tree.link(&l.from_node, &l.from_socket, &n, "A").expect("sockets exist");
        }
        self.tree.link(&n, "Result", &s, input).expect("sockets exist");
        n
    }
    /// The Mapping nodes, as ("uv", node path).
    pub fn mappings(&self, out: &mut Vec<(&'static str, String)>) {
        out.extend(self.tree.nodes.iter().filter(|(_, n)| n.kind == "ShaderNodeMapping").map(|(k, _)| ("uv", format!("node_tree.nodes[\"{k}\"]"))));
    }
    pub fn feed(&mut self, from: &Out, input: &str) {
        let s = self.shader.clone();
        self.link(from, &s, input);
    }
    /// Image Texture with its UV Map and Mapping nodes where they are needed.
    pub fn image(&mut self, t: &Tex, label: &str) -> String {
        if let Some((_, n)) = self.images.iter().find(|(x, _)| x == t) {
            return n.clone();
        }
        let n = self.add("ShaderNodeTexImage", label, -900.0);
        self.prop(&n, "image", t.image.clone());
        let wraps = [t.extension, t.vertical.map_or("", |v| v.0)];
        let extension = match wraps {
            ["" | "REPEAT", _] | [_, "REPEAT"] => "REPEAT",
            [_, "EXTEND"] => "EXTEND",
            [e, _] => e,
        };
        self.prop(&n, "extension", extension);
        self.prop(&n, "interpolation", if t.closest { "Closest" } else { "Linear" });
        let moves = t.scroll != [0.0; 3];
        let transform = t.transform.or((self.always_map || moves).then_some(([0.0; 2], 0.0, [1.0; 2])));
        if !t.uv.is_empty() || transform.is_some() || t.vertical.is_some() {
            let u = self.add("ShaderNodeUVMap", "", -1300.0);
            self.prop(&u, "uv_map", t.uv.clone());
            let mut uv: Out = (u, "UV");
            if let Some((offset, angle, scale)) = transform {
                let m = self.add("ShaderNodeMapping", "", -1100.0);
                self.set(&m, "Location", SocketValue::Vector([offset[0], offset[1], 0.0]));
                self.set(&m, "Rotation", SocketValue::Vector([0.0, 0.0, angle]));
                self.set(&m, "Scale", SocketValue::Vector([scale[0], scale[1], 1.0]));
                self.link(&uv, &m, "Vector");
                if moves {
                    self.scroll(&m, offset, angle, t.scroll);
                }
                uv = (m, "Vector");
            }
            if let Some((_, half)) = t.vertical {
                uv = self.wrap(&uv, wraps, extension, half);
            }
            self.link(&uv, &n, "Vector");
        }
        self.images.push((t.clone(), n.clone()));
        n
    }
    /// An Image Texture repeats the same way in both directions; nodes do what it cannot.
    fn wrap(&mut self, uv: &Out, wraps: [&str; 2], both: &str, half: [f32; 2]) -> Out {
        let (split, join) = (self.add("ShaderNodeSeparateXYZ", "", -1080.0), self.add("ShaderNodeCombineXYZ", "", -920.0));
        self.link(uv, &split, "Vector");
        for (k, axis) in ["X", "Y"].into_iter().enumerate() {
            let mut out: Out = (split.clone(), axis);
            if wraps[k] != both {
                if wraps[k] == "MIRROR" {
                    out = self.math("PINGPONG", &out, 1.0, "Mirror");
                }
                if both == "REPEAT" {
                    // stay half a pixel inside, where the opposite edge does not shine through
                    let c = self.add("ShaderNodeClamp", "", -1000.0);
                    self.set(&c, "Min", SocketValue::Float(half[k]));
                    self.set(&c, "Max", SocketValue::Float(1.0 - half[k]));
                    self.link(&out, &c, "Value");
                    out = (c, "Result");
                }
            }
            self.link(&out, &join, axis);
        }
        (join, "Vector")
    }
    /// Drive a Mapping node with the time.
    fn scroll(&mut self, mapping: &str, offset: [f32; 2], angle: f32, speed: [f32; 3]) {
        let time = (self.add("GengaTime", "", -1900.0), "Seconds");
        for (input, base, speeds) in [("Location", [offset[0], offset[1], 0.0], [speed[0], speed[1], 0.0]), ("Rotation", [0.0, 0.0, angle], [0.0, 0.0, speed[2]])] {
            if speeds == [0.0; 3] {
                continue;
            }
            let c = self.add("ShaderNodeCombineXYZ", "", -1500.0);
            for (k, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                self.set(&c, axis, SocketValue::Float(base[k]));
                if speeds[k] != 0.0 {
                    let m = self.math("MULTIPLY_ADD", &time, speeds[k], "");
                    self.set(&m.0, "Value_002", SocketValue::Float(base[k]));
                    self.link(&m, &c, axis);
                }
            }
            self.link(&(c, "Vector"), mapping, input);
        }
    }
    /// `from` times a colour.
    pub fn tint(&mut self, from: &Out, c: [f32; 3], label: &str) -> Out {
        let n = self.add("ShaderNodeMix", label, -500.0);
        self.prop(&n, "blend_type", "MULTIPLY");
        self.set(&n, "Factor", SocketValue::Float(1.0));
        self.set(&n, "B", SocketValue::Color([c[0], c[1], c[2], 1.0]));
        self.link(from, &n, "A");
        (n, "Result")
    }
    /// Product of two colour outputs.
    pub fn product(&mut self, a: &Out, b: &Out, label: &str) -> Out {
        let n = self.tint(a, [1.0; 3], label);
        self.link(b, &n.0, "B");
        n
    }
    pub fn math(&mut self, op: &str, a: &Out, b: f32, label: &str) -> Out {
        let n = self.add("ShaderNodeMath", label, -300.0);
        self.prop(&n, "operation", op);
        self.set(&n, "Value_001", SocketValue::Float(b));
        self.link(a, &n, "Value");
        (n, "Value")
    }
    /// `from` times a number; nothing is added for 1.
    pub fn times(&mut self, from: Out, f: f32, label: &str) -> Out {
        if f == 1.0 { from } else { self.math("MULTIPLY", &from, f, label) }
    }
    /// One colour channel ("Red", "Green", "Blue") of an image node.
    pub fn channel(&mut self, image: &str, which: &'static str) -> Out {
        let have = self.tree.links.iter().find(|l| l.from_node == image && l.from_socket == "Color" && self.tree.nodes[&l.to_node].kind == "ShaderNodeSeparateColor").map(|l| l.to_node.clone());
        let n = have.unwrap_or_else(|| {
            let n = self.add("ShaderNodeSeparateColor", "", -700.0);
            self.link(&(image.to_string(), "Color"), &n, "Color");
            n
        });
        (n, which)
    }
    pub fn normal_map(&mut self, image: &str, strength: f32, uv: &str) -> Out {
        let n = self.add("ShaderNodeNormalMap", "", -300.0);
        self.set(&n, "Strength", SocketValue::Float(strength));
        self.prop(&n, "uv_map", uv);
        self.link(&(image.to_string(), "Color"), &n, "Color");
        (n, "Normal")
    }
}

/// Store an encoded picture; the same bytes with the same colour space are stored once.
pub fn add_image(doc: &mut Doc, name: &str, bytes: impl Into<Buf<u8>>, colorspace: ColorSpace) -> String {
    let packed = bytes.into();
    if let Some((n, _)) = doc.images.iter().find(|(_, i)| i.colorspace == colorspace && i.packed == packed) {
        return n.clone();
    }
    doc.add_image(name, Image { packed, colorspace, ..Default::default() })
}
