//! What a node tree comes down to in formats without nodes: numbers, pictures and a factor for each
//! property of a surface. Simple trees keep their pictures as they are, others are worked out by
//! [`Baker`]; what neither can do is named in a warning.

use crate::{bake::*, nodes::Tex, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Rgb,
    /// red, green, blue, alpha
    One(u8),
}
/// A value that is factor x channel of a picture x vertex colour, or less than that.
#[derive(Clone, Debug, PartialEq)]
pub struct Plain {
    pub factor: Vec4,
    pub pic: Option<(Tex, Channel)>,
    /// name of a colour attribute; empty = the active one
    pub colors: Option<String>,
}
impl Plain {
    fn just(factor: Vec4) -> Self {
        Plain { factor, pic: None, colors: None }
    }
    fn times(self, o: Plain) -> Option<Plain> {
        if self.pic.is_some() && o.pic.is_some() || self.colors.is_some() && o.colors.is_some() {
            return None;
        }
        Some(Plain { factor: self.factor * o.factor, pic: self.pic.or(o.pic), colors: self.colors.or(o.colors) })
    }
}

/// One property of a surface.
pub struct Prop<'a> {
    pub value: Source<'a>,
    /// the simple form, when there is one
    pub plain: Option<Plain>,
    /// what `value` reads: UV maps, vertex colours, size of the largest picture
    pub uv: Vec<String>,
    pub colors: bool,
    pub size: [u32; 2],
}
impl Prop<'_> {
    pub fn is(v: Vec4) -> Prop<'static> {
        Prop { value: Source::Is(v), plain: Some(Plain::just(v)), uv: vec![], colors: false, size: [0; 2] }
    }
    pub fn constant(&self) -> Option<Vec4> {
        match self.value {
            Source::Is(v) => Some(v),
            _ => None,
        }
    }
    pub fn rgb(&self) -> [f32; 3] {
        self.constant().unwrap_or(Vec4::ONE).truncate().to_array()
    }
    pub fn number(&self) -> f32 {
        self.constant().map_or(1.0, |v| v.x)
    }
    pub fn pic(&self) -> Option<&(Tex, Channel)> {
        self.plain.as_ref()?.pic.as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    Opaque,
    Mask(f32),
    Blend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Pbr,
    /// shows its colour whatever the light
    Unlit,
    /// the Anime Toon node; its inputs are in `props`
    Toon,
}

pub struct Surface<'a> {
    pub kind: Style,
    /// by the input names of Principled BSDF or Anime Toon; what is missing has its default
    pub props: IndexMap<&'static str, Prop<'a>>,
    pub alpha: Alpha,
    /// picture, strength
    pub normal: Option<(Tex, f32)>,
    pub coat_normal: Option<(Tex, f32)>,
    /// from the group "glTF Material Output"; the number says how much of it counts
    pub occlusion: Option<(Prop<'a>, f32)>,
    /// thin film thickness as a mix between two values
    pub film: Option<(Prop<'a>, f32, f32)>,
    /// metres of glass that light goes through, for programs that do not trace it
    pub thickness: Option<Prop<'a>>,
    /// colour and density of a Volume Absorption node
    pub absorption: Option<([f32; 3], f32)>,
    /// units per second and radians per second: pictures that move with the time
    pub scroll: [f32; 3],
    pub warnings: Vec<String>,
}
impl<'a> Surface<'a> {
    pub fn get(&self, name: &str) -> &Prop<'a> {
        &self.props[name]
    }
    /// For formats that know neither cartoon shading nor surfaces without light: the nearest plain one.
    pub fn plain(&mut self) {
        let color = match self.kind {
            Style::Pbr => return,
            Style::Unlit => "Emission Color",
            Style::Toon => "Color",
        };
        let color = self.props.shift_remove(color).unwrap();
        for (k, v) in [("Metallic", 0.0), ("Roughness", 1.0), ("Specular IOR Level", 0.0), ("Transmission Weight", 0.0), ("IOR", 1.5), ("Coat Weight", 0.0), ("Sheen Weight", 0.0), ("Anisotropic", 0.0)] {
            self.props.insert(k, Prop::is(grey(v)));
        }
        if self.kind == Style::Unlit {
            self.props.insert("Emission Strength", Prop::is(grey(0.0)));
            self.props.insert("Emission Color", Prop::is(Vec4::ONE));
        }
        self.props.insert("Base Color", color);
        if self.kind == Style::Toon {
            self.props.insert("Emission Strength", Prop::is(grey(1.0)));
        }
        for i in &node_def("ShaderNodeBsdfPrincipled").expect("in the catalogue").inputs {
            if let Some(d) = i.default.as_ref().filter(|_| !self.props.contains_key(&*i.name)) {
                self.props.insert(&i.name, Prop::is(d.as_rgba().into()));
            }
        }
        self.kind = Style::Pbr;
    }
}

/// `uv` of a picture that is looked up by the direction of the surface.
pub const MATCAP: &str = "\u{1}matcap";

/// Node groups replaced by what is in them.
pub fn flat(doc: &Doc, tree: &NodeTree) -> NodeTree {
    let mut t = tree.clone();
    for _ in 0..32 {
        let groups: Vec<String> = t.nodes.iter().filter(|(_, n)| n.kind == "ShaderNodeGroup" && !n.mute && n.prop_str("node_tree") != gltf::EXTRAS_GROUP).map(|n| n.0.clone()).collect();
        if groups.is_empty() || t.nodes.len() > 20_000 {
            break;
        }
        for name in groups {
            let node = t.nodes.shift_remove(&name).unwrap();
            let empty = NodeGroup::default();
            let g = doc.node_groups.get(node.prop_str("node_tree")).map_or(&empty, |g| &**g);
            let port = |side: &str, s: &str| format!("{name}\u{1}{side}\u{1}{s}");
            let inner = |n: &str| format!("{name}\u{1}{n}");
            // a Reroute node stands for each socket of the group
            for (side, sockets) in [("in", &g.inputs), ("out", &g.outputs)] {
                for s in sockets {
                    let mut r = Node::new("NodeReroute").expect("in the catalogue");
                    let v = node.inputs.get(&s.name).filter(|_| side == "in").or(s.default.as_ref());
                    if let Some(v) = v {
                        r.inputs.insert("Input".into(), SocketValue::Color(v.as_rgba()));
                    }
                    t.nodes.insert(port(side, &s.name), r);
                }
            }
            t.links.retain_mut(|l| {
                if l.to_node == name {
                    (l.to_node, l.to_socket) = (port("in", &l.to_socket), "Input".into());
                    return t.nodes.contains_key(&l.to_node);
                }
                if l.from_node == name {
                    (l.from_node, l.from_socket) = (port("out", &l.from_socket), "Output".into());
                    return t.nodes.contains_key(&l.from_node);
                }
                true
            });
            for (n, x) in g.node_tree.nodes.iter().filter(|(_, x)| !matches!(&*x.kind, "NodeGroupInput" | "NodeGroupOutput")) {
                t.nodes.insert(inner(n), x.clone());
            }
            let kind = |n: &str| g.node_tree.nodes.get(n).map_or("", |n| &*n.kind);
            for l in &g.node_tree.links {
                let (from_node, from_socket) = if kind(&l.from_node) == "NodeGroupInput" { (port("in", &l.from_socket), "Output".into()) } else { (inner(&l.from_node), l.from_socket.clone()) };
                let (to_node, to_socket) = if kind(&l.to_node) == "NodeGroupOutput" { (port("out", &l.to_socket), "Input".into()) } else { (inner(&l.to_node), l.to_socket.clone()) };
                if t.nodes.contains_key(&from_node) && t.nodes.contains_key(&to_node) {
                    t.links.push(Link { from_node, from_socket, to_node, to_socket });
                }
            }
        }
    }
    t
}

/// Reads one flat node tree.
pub struct Reader<'a> {
    doc: &'a Doc,
    tree: &'a NodeTree,
    /// at 0, 1 and 2 seconds
    bakers: [Baker<'a>; 3],
    scroll: Option<[f32; 3]>,
    warnings: Vec<String>,
}

type Layer<'a> = IndexMap<&'static str, Prop<'a>>;

impl<'a> Reader<'a> {
    pub fn new(doc: &'a Doc, tree: &'a NodeTree, album: &Album) -> Self {
        let first = Baker::with(doc, tree, album.clone());
        let at = |t: f32| {
            let mut b = first.again();
            b.time = t;
            b
        };
        Reader { doc, tree, bakers: [at(0.0), at(1.0), at(2.0)], scroll: None, warnings: vec![] }
    }
    pub fn picture(&self, name: &str) -> Option<Arc<Picture>> {
        self.bakers[0].picture(name).ok()
    }

    pub fn surface(&mut self) -> Surface<'a> {
        let out = self.tree.nodes.iter().find(|n| n.1.kind == "ShaderNodeOutputMaterial").map(|n| &**n.0);
        let mut s = Surface { kind: Style::Pbr, props: Layer::new(), alpha: Alpha::Opaque, normal: None, coat_normal: None, occlusion: None, film: None, thickness: None, absorption: None, scroll: [0.0; 3], warnings: vec![] };
        if let Some(out) = out {
            if let Some((node, socket)) = self.source(out, "Surface") {
                self.shader(node, socket, &mut s, 0);
            }
            if let Some((v, _)) = self.source(out, "Volume") {
                if self.tree.nodes[v].kind == "ShaderNodeVolumeAbsorption" {
                    let (c, d) = (self.prop(v, "Color"), self.prop(v, "Density"));
                    s.absorption = Some((c.rgb(), d.number()));
                } else {
                    self.warnings.push(format!("the volume shader {} was left out", self.tree.nodes[v].def().label));
                }
            }
            if self.tree.input_link(out, "Displacement").is_some() {
                self.warnings.push("displacement was left out; apply it to the mesh first".into());
            }
        }
        if let Some((g, _)) = self.tree.nodes.iter().find(|n| n.1.kind == "ShaderNodeGroup" && n.1.prop_str("node_tree") == gltf::EXTRAS_GROUP) {
            if self.tree.input_link(g, "Occlusion").is_some() {
                // 1 + strength * (picture - 1)
                let weak = self.source(g, "Occlusion").filter(|(m, _)| self.op(m) == "MULTIPLY_ADD").and_then(|(m, _)| {
                    let f = self.fixed(m, "Value_001")?;
                    ((self.fixed(m, "Value_002")? - 1.0 + f).abs() < 1e-5).then_some((m, f))
                });
                s.occlusion = Some(match weak {
                    Some((m, f)) => (self.prop(m, "Value"), f),
                    None => (self.prop_or(g, "Occlusion", Vec4::ONE), 1.0),
                });
            }
            s.thickness = Some(self.prop_or(g, "Thickness", Vec4::ZERO)).filter(|t| t.constant().is_none_or(|c| c.x > 0.0));
        }
        if s.props.is_empty() {
            self.principled(None, &mut s);
        }
        self.unlit(&mut s);
        s.scroll = self.scroll.unwrap_or_default();
        self.warnings.dedup();
        s.warnings = std::mem::take(&mut self.warnings);
        s
    }

    /// The output that feeds an input, through reroutes.
    fn source(&self, node: &str, socket: &str) -> Option<(&'a str, &'a str)> {
        let mut l = self.tree.input_link(node, socket)?;
        for _ in 0..200 {
            let n = self.tree.nodes.get(&l.from_node)?;
            match (&*n.kind, n.mute) {
                ("NodeReroute", _) => l = self.tree.input_link(&l.from_node, "Input")?,
                (_, true) => {
                    let def = n.def();
                    let kind = def.output(&l.from_socket)?.kind;
                    l = self.tree.input_link(&l.from_node, &def.inputs.iter().find(|i| i.kind == kind)?.name)?;
                }
                _ => return Some((&l.from_node, &l.from_socket)),
            }
        }
        None
    }

    /// Collect the properties of a shader and what is mixed into it.
    fn shader(&mut self, node: &'a str, _socket: &str, s: &mut Surface<'a>, depth: usize) {
        let n = &self.tree.nodes[node];
        let set = |s: &mut Surface<'a>, k: &'static str, v: f32| drop(s.props.insert(k, Prop::is(grey(v))));
        match &*n.kind {
            _ if depth > 32 => {}
            "ShaderNodeBsdfPrincipled" => self.principled(Some(node), s),
            "GengaToon" => {
                s.kind = Style::Toon;
                let mask = self.cutoff(node, "Alpha");
                for i in &n.def().inputs {
                    if !matches!(&*i.name, "Normal" | "Alpha") {
                        s.props.insert(&i.name, self.prop(node, &i.name));
                    }
                }
                self.alpha(mask, node, "Alpha", s);
                s.normal = self.normal(node, "Normal");
            }
            "ShaderNodeEmission" | "ShaderNodeBackground" => {
                self.principled(None, s);
                s.props.insert("Base Color", Prop::is(vec4(0.0, 0.0, 0.0, 1.0)));
                set(s, "Specular IOR Level", 0.0);
                set(s, "Roughness", 1.0);
                s.props.insert("Emission Color", self.prop(node, "Color"));
                s.props.insert("Emission Strength", self.prop(node, "Strength"));
            }
            "ShaderNodeBsdfDiffuse" | "ShaderNodeBsdfTranslucent" | "ShaderNodeBsdfToon" | "ShaderNodeSubsurfaceScattering" | "ShaderNodeBsdfSheen" => {
                self.principled(None, s);
                s.props.insert("Base Color", self.prop(node, "Color"));
                set(s, "Roughness", 1.0);
                set(s, "Specular IOR Level", 0.0);
                s.normal = self.normal(node, "Normal");
            }
            "ShaderNodeBsdfGlossy" => {
                self.principled(None, s);
                s.props.insert("Base Color", self.prop(node, "Color"));
                s.props.insert("Roughness", self.prop(node, "Roughness"));
                set(s, "Metallic", 1.0);
                s.normal = self.normal(node, "Normal");
            }
            "ShaderNodeBsdfGlass" | "ShaderNodeBsdfRefraction" => {
                self.principled(None, s);
                s.props.insert("Base Color", self.prop(node, "Color"));
                s.props.insert("Roughness", self.prop(node, "Roughness"));
                s.props.insert("IOR", self.prop(node, "IOR"));
                set(s, "Transmission Weight", 1.0);
                s.normal = self.normal(node, "Normal");
            }
            "ShaderNodeBsdfTransparent" => {
                self.principled(None, s);
                s.props.insert("Alpha", Prop::is(grey(0.0)));
                s.alpha = Alpha::Blend;
            }
            "ShaderNodeMixShader" | "ShaderNodeAddShader" => {
                let (a, b) = (self.source(node, "Shader"), self.source(node, "Shader_001"));
                let clear = |x: &Option<(&str, &str)>| x.is_some_and(|x| self.tree.nodes[x.0].kind == "ShaderNodeBsdfTransparent");
                let mix = n.kind == "ShaderNodeMixShader";
                match (a, b) {
                    // the usual cut-out: transparent where the factor is 0
                    (Some(_), Some(b)) if mix && clear(&a) => {
                        let mask = self.cutoff(node, "Fac");
                        self.shader(b.0, b.1, s, depth + 1);
                        self.alpha(mask, node, "Fac", s);
                    }
                    (Some(a), Some(_)) if mix && clear(&b) => {
                        self.shader(a.0, a.1, s, depth + 1);
                        let mut p = self.prop(node, "Fac");
                        p.plain = p.constant().map(|c| Plain::just(grey(1.0 - c.x)));
                        p.value = less(p.value);
                        self.see_through(p, s);
                    }
                    (Some(a), Some(b)) => {
                        // light of its own plus something else is one surface; other pairs are not
                        let glows = |x: (&str, &str)| self.tree.nodes[x.0].kind == "ShaderNodeEmission";
                        let f = self.prop(node, "Fac");
                        let f = if mix { f.constant().map_or(0.5, |v| v.x) } else { 0.5 };
                        let (main, other) = if glows(a) || (!glows(b) && mix && f > 0.5) { (b, a) } else { (a, b) };
                        self.shader(main.0, main.1, s, depth + 1);
                        if glows(other) && s.kind == Style::Pbr {
                            let mut e = Surface { props: Layer::new(), warnings: vec![], occlusion: None, normal: None, coat_normal: None, film: None, thickness: None, ..*s };
                            self.shader(other.0, other.1, &mut e, depth + 1);
                            for k in ["Emission Color", "Emission Strength"] {
                                s.props.insert(k, e.props.shift_remove(k).unwrap());
                            }
                            if mix {
                                self.warnings.push("light mixed into another shader was added in full".into());
                            }
                        } else {
                            let label = &self.tree.nodes[other.0].def().label;
                            self.warnings.push(format!("shaders cannot be mixed in this format; {label} was left out"));
                        }
                    }
                    (Some(x), None) | (None, Some(x)) => self.shader(x.0, x.1, s, depth + 1),
                    (None, None) => self.principled(None, s),
                }
            }
            _ => {
                self.warnings.push(format!("the shader {} has no counterpart in this format; a plain surface was written", n.def().label));
                self.principled(None, s);
                if n.inputs.contains_key("Color") {
                    s.props.insert("Base Color", self.prop(node, "Color"));
                }
            }
        }
    }

    fn principled(&mut self, node: Option<&'a str>, s: &mut Surface<'a>) {
        s.kind = Style::Pbr;
        let def = node_def("ShaderNodeBsdfPrincipled").expect("in the catalogue");
        for i in &def.inputs {
            let Some(d) = i.default.as_ref().filter(|_| i.name != "Alpha") else { continue };
            s.props.insert(&i.name, node.map_or_else(|| Prop::is(Vec4::from(d.as_rgba())), |n| self.prop(n, &i.name)));
        }
        s.props.insert("Alpha", Prop::is(Vec4::ONE));
        if let Some(n) = node {
            let mask = self.cutoff(n, "Alpha");
            self.alpha(mask, n, "Alpha", s);
            s.normal = self.normal(n, "Normal");
            s.film = self.source(n, "Thin Film Thickness").filter(|(m, _)| self.tree.nodes[*m].kind == "ShaderNodeMapRange" && self.fixed(m, "From Min") == Some(0.0) && self.fixed(m, "From Max") == Some(1.0)).and_then(|(m, _)| {
                let (lo, hi) = (self.fixed(m, "To Min")?, self.fixed(m, "To Max")?);
                Some((self.prop(m, "Value"), lo, hi))
            });
            s.coat_normal = if s.get("Coat Weight").constant() == Some(grey(0.0)) { None } else { self.normal(n, "Coat Normal") };
        }
    }

    /// The operation of a Math node, else nothing.
    fn op(&self, node: &str) -> &'a str {
        let n = &self.tree.nodes[node];
        if n.kind == "ShaderNodeMath" { n.prop_str("operation") } else { "" }
    }
    fn fixed(&self, node: &str, socket: &str) -> Option<f32> {
        if self.tree.input_link(node, socket).is_some() { None } else { self.tree.nodes[node].inputs.get(socket).map(|v| v.as_f32()) }
    }
    /// `alpha > c` and its other spellings: the socket with the alpha, and c.
    fn cutoff(&self, node: &str, socket: &str) -> Option<(&'a str, &'static str, f32)> {
        let (n, _) = self.source(node, socket)?;
        let (op, fixed) = (|n: &str| self.op(n), |n: &str, s: &str| self.fixed(n, s));
        match op(n) {
            "GREATER_THAN" => Some((n, "Value", fixed(n, "Value_001")?)),
            "ROUND" => Some((n, "Value", 0.5)),
            "SUBTRACT" if fixed(n, "Value") == Some(1.0) => {
                let (m, _) = self.source(n, "Value_001")?;
                (op(m) == "LESS_THAN").then(|| Some((m, "Value", fixed(m, "Value_001")?)))?
            }
            _ => None,
        }
    }
    fn alpha(&mut self, mask: Option<(&'a str, &'static str, f32)>, node: &'a str, socket: &str, s: &mut Surface<'a>) {
        if let Some((n, i, c)) = mask {
            let p = self.prop(n, i);
            if p.constant().is_none() {
                s.props.insert("Alpha", p);
                s.alpha = Alpha::Mask(c);
                return;
            }
        }
        let p = self.prop(node, socket);
        self.see_through(p, s);
    }
    fn see_through(&mut self, p: Prop<'a>, s: &mut Surface<'a>) {
        let full = match (p.constant(), &p.plain) {
            (Some(v), _) => v.x >= 1.0,
            (_, Some(Plain { factor, pic: Some((t, Channel::One(3))), colors: None })) => factor.x >= 1.0 && self.picture(&t.image).is_some_and(|i| i.is_opaque()),
            _ => false,
        };
        s.alpha = if full { Alpha::Opaque } else { Alpha::Blend };
        s.props.insert("Alpha", if full { Prop::is(Vec4::ONE) } else { p });
    }
    fn normal(&mut self, node: &str, socket: &str) -> Option<(Tex, f32)> {
        let (n, _) = self.source(node, socket)?;
        let kind = &*self.tree.nodes[n].kind;
        let found = (|| {
            if kind != "ShaderNodeNormalMap" || self.tree.nodes[n].prop_str("space") != "TANGENT" {
                return None;
            }
            let (i, from) = self.source(n, "Color")?;
            if from != "Color" || self.tree.nodes[i].kind != "ShaderNodeTexImage" {
                return None;
            }
            let t = self.tex(i)?;
            (self.doc.images.get(&t.image)?.colorspace != ColorSpace::Srgb).then_some(())?;
            Some((t, self.prop(n, "Strength").number()))
        })();
        if found.is_none() {
            self.warnings.push(match kind {
                "ShaderNodeBump" => "the Bump node was left out; bake it to a normal map first".into(),
                _ => format!("\"{socket}\" comes from {}, which is not a plain normal map; it was left out", self.tree.nodes[n].def().label),
            });
        }
        found
    }

    fn prop(&mut self, node: &'a str, socket: &str) -> Prop<'a> {
        let d = self.tree.nodes[node].inputs.get(socket).map_or(Vec4::ONE, |v| Vec4::from(v.as_rgba()));
        self.prop_or(node, socket, d)
    }
    fn prop_or(&mut self, node: &'a str, socket: &str, fallback: Vec4) -> Prop<'a> {
        let b = self.bakers[0].again();
        let v = b.input(node, socket);
        if let Ok(Source::Is(v)) = v {
            if b.moves.get() {
                self.warnings.push(format!("\"{socket}\" changes with the time; its value at the start was written"));
            }
            return Prop::is(v);
        }
        let float = self.tree.nodes[node].def().input(socket).is_some_and(|i| i.kind != SocketKind::Color);
        let plain = self.plain(node, socket, float, 0);
        let size = b.picture_size();
        match v {
            Ok(value) => {
                if plain.is_none() && b.moves.get() {
                    self.warnings.push(format!("\"{socket}\" changes with the time; the picture at the start was written"));
                }
                Prop { value, plain, uv: b.uv_maps(), colors: b.uses_colors(), size }
            }
            Err(_) if plain.is_some() => Prop { value: Source::Is(fallback), plain, uv: vec![], colors: false, size },
            Err(e) => {
                let e = e.to_string();
                self.warnings.push(format!("\"{socket}\" uses something that cannot be written ({}); a plain value was written instead. Bake it to a picture first", e.trim_end_matches('.')));
                Prop::is(fallback)
            }
        }
    }

    /// The simple form of what arrives at an input.
    fn plain(&mut self, node: &'a str, socket: &str, float: bool, depth: usize) -> Option<Plain> {
        if depth > 40 {
            return None;
        }
        if let Ok(Source::Is(v)) = self.bakers[0].again().input(node, socket) {
            return Some(Plain::just(v));
        }
        let (n, out) = self.source(node, socket)?;
        let x = &self.tree.nodes[n];
        let one = |s: &str| self.tree.input_link(n, s).is_none() && x.inputs.get(s).is_some_and(|v| v.as_f32() == 1.0);
        let p = match (&*x.kind, x.prop_str("operation")) {
            ("ShaderNodeTexImage", _) => {
                let t = self.tex(n)?;
                let channel = match out {
                    "Alpha" => Channel::One(3),
                    _ if !float => Channel::Rgb,
                    _ if self.picture(&t.image)?.is_grey() => Channel::One(0),
                    _ => return None,
                };
                Plain { factor: Vec4::ONE, pic: Some((t, channel)), colors: None }
            }
            ("ShaderNodeSeparateColor", _) if x.prop_str("mode") == "RGB" => {
                let k = ["Red", "Green", "Blue"].iter().position(|c| *c == out)?;
                let p = self.plain(n, "Color", false, depth + 1)?;
                let Some((t, Channel::Rgb)) = p.pic.filter(|_| p.colors.is_none()) else { return None };
                Plain { factor: grey(p.factor[k]), pic: Some((t, Channel::One(k as u8))), colors: None }
            }
            ("ShaderNodeVertexColor", _) => Plain { factor: Vec4::ONE, pic: None, colors: Some(x.prop_str("layer_name").into()) },
            ("ShaderNodeAttribute", _) => Plain { factor: Vec4::ONE, pic: None, colors: Some(x.prop_str("attribute_name").into()) },
            ("ShaderNodeMix", _) if x.prop_str("data_type") == "RGBA" && x.prop_str("blend_type") == "MULTIPLY" && one("Factor") => self.plain(n, "A", false, depth + 1)?.times(self.plain(n, "B", false, depth + 1)?)?,
            ("ShaderNodeMixRGB", _) if x.prop_str("blend_type") == "MULTIPLY" && one("Fac") => self.plain(n, "Color1", false, depth + 1)?.times(self.plain(n, "Color2", false, depth + 1)?)?,
            ("ShaderNodeMath", "MULTIPLY") if !x.prop_bool("use_clamp") => self.plain(n, "Value", true, depth + 1)?.times(self.plain(n, "Value_001", true, depth + 1)?)?,
            _ => return None,
        };
        // a colour that arrives at a number is its brightness
        let from_color = x.def().output(out).is_some_and(|o| o.kind == SocketKind::Color);
        if float && from_color && (p.pic.as_ref().is_some_and(|c| c.1 == Channel::Rgb) || p.colors.is_some()) {
            return None;
        }
        Some(p)
    }

    /// An Image Texture node with coordinates that other programs understand.
    fn tex(&mut self, node: &'a str) -> Option<Tex> {
        let n = &self.tree.nodes[node];
        let image = n.prop_str("image").to_string();
        if n.prop_str("projection") != "FLAT" || !self.doc.images.contains_key(&image) {
            return None;
        }
        let known = |s: &str| ["REPEAT", "EXTEND", "MIRROR", "CLIP"].into_iter().find(|k| *k == s).unwrap_or("REPEAT");
        let both = known(n.prop_str("extension"));
        let mut t = Tex { image, extension: both, closest: n.prop_str("interpolation") == "Closest", ..Default::default() };
        let Some((mut from, mut out)) = self.source(node, "Vector") else { return Some(t) };
        let kind = |n: &str| &*self.tree.nodes[n].kind;
        if kind(from) == "ShaderNodeVectorMath" && self.source(from, "Vector").is_some_and(|v| kind(v.0) == "ShaderNodeVectorTransform") {
            t.uv = MATCAP.into();
            return Some(t);
        }
        // one direction repeats, the other does not
        if kind(from) == "ShaderNodeCombineXYZ" {
            let mut ways = [both; 2];
            let mut split = None;
            for (k, axis) in ["X", "Y"].into_iter().enumerate() {
                let (mut a, mut socket) = self.source(from, axis)?;
                for _ in 0..2 {
                    match kind(a) {
                        "ShaderNodeClamp" => ways[k] = if ways[k] == "MIRROR" { "MIRROR" } else { "EXTEND" },
                        "ShaderNodeMath" if self.tree.nodes[a].prop_str("operation") == "PINGPONG" => ways[k] = "MIRROR",
                        _ => break,
                    }
                    (a, socket) = self.source(a, "Value")?;
                }
                if kind(a) != "ShaderNodeSeparateXYZ" || socket != axis || split.is_some_and(|s| s != a) {
                    return None;
                }
                split = Some(a);
            }
            t.extension = ways[0];
            t.vertical = (ways[0] != ways[1]).then_some((ways[1], [0.0; 2]));
            (from, out) = self.source(split?, "Vector")?;
        }
        if kind(from) == "ShaderNodeMapping" {
            if self.tree.nodes[from].prop_str("vector_type") != "POINT" {
                return None;
            }
            let at = |b: &Baker<'a>, s: &str| match b.again().input(from, s) {
                Ok(Source::Is(v)) => Some(v.truncate()),
                _ => None,
            };
            let now = |s: &str| at(&self.bakers[0], s);
            let (l, r, s) = (now("Location")?, now("Rotation")?, now("Scale")?);
            if r.truncate() != Vec2::ZERO {
                return None;
            }
            // something that moves evenly
            let (l1, l2) = (at(&self.bakers[1], "Location")?, at(&self.bakers[2], "Location")?);
            let (r1, r2) = (at(&self.bakers[1], "Rotation")?, at(&self.bakers[2], "Rotation")?);
            let (dl, dr) = (l1 - l, r1 - r);
            if (l2 - l1).distance(dl) > 1e-4 || (r2 - r1).distance(dr) > 1e-4 {
                return None;
            }
            t.scroll = [dl.x, dl.y, dr.z];
            if t.scroll != [0.0; 3] {
                if *self.scroll.get_or_insert(t.scroll) != t.scroll {
                    self.warnings.push("pictures that move at different speeds; the first speed was written for all".into());
                }
            }
            let place = ([l.x, l.y], r.z, [s.x, s.y]);
            t.transform = Some(place).filter(|p| *p != ([0.0; 2], 0.0, [1.0; 2]));
            let Some(up) = self.source(from, "Vector") else { return None };
            (from, out) = up;
        }
        match kind(from) {
            "ShaderNodeUVMap" => t.uv = self.tree.nodes[from].prop_str("uv_map").into(),
            "ShaderNodeTexCoord" if out == "UV" => {}
            _ => return None,
        }
        Some(t)
    }

    /// A black surface that only glows is one that ignores light.
    fn unlit(&self, s: &mut Surface<'a>) {
        let black = |k: &str| s.get(k).constant().is_some_and(|c| c.truncate() == Vec3::ZERO);
        let glows = s.get("Emission Strength").constant() == Some(grey(1.0));
        let flat = match s.kind {
            Style::Pbr => glows && black("Base Color") && black("Specular IOR Level") && black("Metallic") && black("Coat Weight") && black("Transmission Weight"),
            Style::Toon => glows && ["Color", "Shade Color", "Ambient", "Outline Width", "Rim Color", "Matcap", "Highlight Color", "Deep Shade Amount"].iter().all(|k| black(k)),
            Style::Unlit => false,
        };
        if flat {
            s.kind = Style::Unlit;
        }
    }
}
fn less(s: Source<'_>) -> Source<'_> {
    match s {
        Source::Is(v) => Source::Is(grey(1.0 - v.x)),
        Source::Varies(f) => Source::Varies(Box::new(move |p| grey(1.0 - f(p).x))),
    }
}

/// Several properties in one new picture.
pub struct Combined {
    pub image: image::DynamicImage,
    /// how to look it up (without a name)
    pub place: Tex,
    /// the picture holds pure channels; factors are left to the caller
    pub factored: bool,
}
/// Where a property goes: red, green, blue, alpha, or all three colours.
pub const WHOLE: usize = 4;

/// Draw `parts` (channel, property) into one picture; several for the same channel are multiplied.
/// `fill`: what other channels get. `bounds`: the UVs that are in use.
pub fn combine(r: &Reader, parts: &[(usize, &Prop)], fill: Vec4, srgb: bool, bounds: &dyn Fn(&str) -> (Vec2, Vec2)) -> Result<Combined> {
    const MOST: u32 = 4096;
    let moving: Vec<&(usize, &Prop)> = parts.iter().filter(|p| p.1.constant().is_none()).collect();
    let size = moving.iter().fold([0u32; 2], |s, p| [s[0].max(p.1.size[0]), s[1].max(p.1.size[1])]);
    let alpha = parts.iter().any(|p| p.0 == 3);
    let start = parts.iter().fold(fill, |mut c, p| {
        if p.0 == WHOLE { c = Vec3::ONE.extend(c.w) } else { c[p.0] = 1.0 }
        c
    });
    let put = |c: &mut Vec4, to: usize, v: Vec4| if to == WHOLE { *c *= v.truncate().extend(1.0) } else { c[to] *= v.x };

    // all looked up the same way: channel by channel, pixel by pixel
    let pics: Option<Vec<(usize, Arc<Picture>, Channel, &Tex)>> = moving.iter().map(|(to, p)| {
        let (t, c) = p.pic()?;
        Some((*to, r.picture(&t.image)?, *c, t))
    }).collect();
    let pics = pics.filter(|v| v.windows(2).all(|w| Tex { image: String::new(), ..w[0].3.clone() } == Tex { image: String::new(), ..w[1].3.clone() }));
    if let Some(pics) = pics.filter(|v| !v.is_empty()) {
        let image = draw(size, Vec2::ZERO, Vec2::ONE, srgb, alpha, |uv| {
            let mut c = start;
            for (to, i, channel, _) in &pics {
                let v = i.sample(uv, "EXTEND", false);
                put(&mut c, *to, match channel {
                    Channel::Rgb => v,
                    Channel::One(k) => Vec4::splat(v[*k as usize]),
                });
            }
            c
        });
        return Ok(Combined { image, place: Tex { image: String::new(), ..pics[0].3.clone() }, factored: true });
    }

    let uv: IndexSet<&String> = moving.iter().flat_map(|p| &p.1.uv).collect();
    if uv.len() > 1 {
        return Err(Error::unsupported("a picture put together from two UV maps"));
    }
    if moving.iter().any(|p| matches!(p.1.value, Source::Is(_))) {
        return Err(Error::unsupported("a picture that is not laid out by a UV map"));
    }
    let name = uv.first().map_or("", |s| s);
    let f = |uv: Vec2| {
        let place = Place { uv: vec![uv; 1], color: Vec4::ONE };
        let mut c = start;
        for (to, p) in parts {
            put(&mut c, *to, p.value.at(&place));
        }
        c
    };
    // does it repeat with every tile? Then one tile is enough
    let mut rng = Rng::new(7);
    let repeats = (0..64).all(|_| {
        let p = vec2(rng.f32(), rng.f32());
        let v = f(p);
        [Vec2::X, Vec2::Y].iter().all(|d| f(p + *d).abs_diff_eq(v, 0.02))
    });
    let (from, to) = if repeats { (Vec2::ZERO, Vec2::ONE) } else { bounds(name) };
    let to = to.max(from + Vec2::splat(1e-3));
    let extent = to - from;
    // a picture that is tiled inside the tile needs more pixels
    let tiles = moving.iter().filter_map(|p| p.1.pic()?.0.transform).fold(Vec2::ONE, |a, t| a.max(vec2(t.2[0].abs(), t.2[1].abs()))) * extent;
    let grow = |n: u32, by: f32| ((if n == 0 { 512 } else { n }) as f32 * by.max(1.0)).min(MOST as f32) as u32;
    let size = [grow(size[0], tiles.x), grow(size[1], tiles.y)];
    let image = draw(size, from, to, srgb, alpha, f);
    let place = Tex { uv: name.into(), extension: if repeats { "REPEAT" } else { "EXTEND" }, transform: (!repeats).then_some(([-from.x / extent.x, -from.y / extent.y], 0.0, [1.0 / extent.x, 1.0 / extent.y])), ..Default::default() };
    Ok(Combined { image, place, factored: false })
}

/// Work a picture out: `f` gives the linear colour at a UV position. Rows are made in parallel.
pub fn draw(size: [u32; 2], from: Vec2, to: Vec2, srgb: bool, alpha: bool, f: impl Fn(Vec2) -> Vec4 + Sync) -> image::DynamicImage {
    use rayon::prelude::*;
    let (w, h) = (size[0].max(1), size[1].max(1));
    let mut px = vec![0u8; w as usize * h as usize * 4];
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    px.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let t = vec2((x as f32 + 0.5) / w as f32, 1.0 - (y as f32 + 0.5) / h as f32);
            let c = f(from + (to - from) * t);
            for k in 0..3 {
                p[k] = byte(if srgb { color::linear_to_srgb(c[k].clamp(0.0, 1.0)) } else { c[k] });
            }
            p[3] = byte(c.w);
        }
    });
    let i = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, px).expect("the size fits"));
    if alpha { i } else { image::DynamicImage::ImageRgb8(i.to_rgb8()) }
}

/// The encoded picture as PNG or JPEG, which every program reads. The second value is the file extension.
pub fn portable(doc: &Doc, i: &Image) -> Option<(Vec<u8>, &'static str)> {
    let bytes = if i.packed.is_empty() && !i.filepath.is_empty() { std::fs::read(doc.resolve_path(&i.filepath)).ok()? } else { i.packed.to_vec() };
    match image_kind(&bytes) {
        Some(k @ ("png" | "jpg")) => return Some((bytes, k)),
        Some("webp" | "gif" | "bmp" | "tiff") => {
            use image::DynamicImage::*;
            // the numbers as they are
            let d = decode_picture(&bytes)?;
            let d = match d {
                ImageLuma8(_) | ImageLumaA8(_) | ImageRgb8(_) | ImageRgba8(_) | ImageLuma16(_) | ImageRgb16(_) | ImageRgba16(_) => d,
                _ => ImageRgba8(d.to_rgba8()),
            };
            return Some((gltf::png(&d), "png"));
        }
        _ => {}
    }
    let p = Pixels::load(doc, i)?;
    let srgb = i.colorspace == ColorSpace::Srgb;
    Some((gltf::png(&draw([p.width, p.height], Vec2::ZERO, Vec2::ONE, srgb, !p.is_opaque(), |uv| p.sample(uv, "EXTEND", true))), "png"))
}
