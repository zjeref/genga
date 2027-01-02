//! Node trees to values: one place per node type. Links are followed from the output backwards, through
//! groups, reroutes and muted nodes, so nodes that lead nowhere cost nothing.

use super::{
    program::{Builder, Val},
    sky::{self, SkyKey},
    tables,
};
use genga_core::*;
use genga_kernel::shade::Questions;
use genga_kernel::svm::{self, color, input as attr, maths::{self, m, vm}, noise, op, voronoi};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// A picture a program looks at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageKey {
    /// name of the scene's image
    Scene(String),
    Sky(SkyKey),
}

/// A value with the type of its socket.
#[derive(Clone, Copy, Debug)]
pub struct Typed {
    pub val: Val,
    pub kind: SocketKind,
}

/// One node tree on the way down: the material's own, or that of a group instance.
pub struct Level<'a> {
    tree: &'a NodeTree,
    into: HashMap<(&'a str, &'a str), &'a Link>,
    from: HashSet<(&'a str, &'a str)>,
    /// the group node this level is inside of
    parent: Option<(usize, &'a str)>,
    group: Option<&'a NodeGroup>,
    children: HashMap<&'a str, Option<usize>>,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct At<'a> {
    pub level: usize,
    pub node: &'a str,
}
/// Where a link really comes from.
pub enum Source<'a> {
    Output(At<'a>, &'a str),
    Constant(SocketValue, SocketKind),
}

pub struct Lower<'a> {
    pub b: Builder,
    pub levels: Vec<Level<'a>>,
    groups: &'a IndexMap<String, Arc<NodeGroup>>,
    /// groups this material depends on, for the cache
    pub used_groups: Vec<(&'a str, Arc<NodeGroup>)>,
    slot: &'a dyn Fn(&ImageKey) -> Option<u32>,
    pub used_images: Vec<ImageKey>,
    memo: HashMap<(At<'a>, &'a str, u32), Typed>,
    pub busy: HashSet<(At<'a>, &'a str, u32)>,
    pub warnings: Vec<String>,
    /// something is so wrong that the whole material turns magenta
    pub broken: bool,
    /// first Sky Texture with a disc: what it looks at, direction and angular size of its sun
    pub sun: Option<(Val, [f32; 3], f32)>,
    /// for light that bounces off the surface unseen: no bumps, and nothing is near
    far: bool,
    /// what the material always asks about its surroundings, in the order of the answers: rays (and bit 15 =
    /// inside), distance. See `genga_kernel::integrator::ahead`
    pub asks: Vec<[u32; 2]>,
    /// it also asks what is only known while it runs
    pub asks_late: bool,
    /// shaders visited so far, against trees that repeat themselves endlessly
    pub shaders: u32,
}

const MAGENTA: [f32; 3] = [1.0, 0.0, 1.0];
/// Filter width of Bump in hundredths of a pixel.
const BUMP_WIDTH: u32 = 10;

impl<'a> Lower<'a> {
    pub fn new(tree: &'a NodeTree, groups: &'a IndexMap<String, Arc<NodeGroup>>, slot: &'a dyn Fn(&ImageKey) -> Option<u32>) -> Self {
        let mut l = Lower { b: Builder::default(), levels: vec![], groups, used_groups: vec![], slot, used_images: vec![], memo: HashMap::new(), busy: HashSet::new(), warnings: vec![], broken: false, sun: None, far: false, asks: vec![], asks_late: false, shaders: 0 };
        l.enter(tree, None, None);
        l
    }
    /// The same for light that bounces off the surface unseen.
    pub fn new_far(tree: &'a NodeTree, groups: &'a IndexMap<String, Arc<NodeGroup>>, slot: &'a dyn Fn(&ImageKey) -> Option<u32>) -> Self {
        Lower { far: true, ..Lower::new(tree, groups, slot) }
    }
    pub fn warn(&mut self, m: String) {
        if !self.warnings.contains(&m) {
            self.warnings.push(m);
        }
    }
    fn enter(&mut self, tree: &'a NodeTree, parent: Option<(usize, &'a str)>, group: Option<&'a NodeGroup>) -> usize {
        let mut into = HashMap::with_capacity(tree.links.len());
        let mut from = HashSet::with_capacity(tree.links.len());
        for l in &tree.links {
            into.entry((&*l.to_node, &*l.to_socket)).or_insert(l);
            from.insert((&*l.from_node, &*l.from_socket));
        }
        self.levels.push(Level { tree, into, from, parent, group, children: HashMap::new() });
        self.levels.len() - 1
    }
    pub fn node(&self, at: At<'a>) -> &'a Node {
        &self.levels[at.level].tree.nodes[at.node]
    }
    /// The node that carries the material's result: the last one, as in Blender when several are active.
    pub fn output_node(&self, level: usize, kind: &str) -> Option<At<'a>> {
        self.levels[level].tree.nodes.iter().find(|(_, n)| n.kind == kind && !n.mute).map(|(k, _)| At { level, node: k })
    }
    fn group_level(&mut self, at: At<'a>) -> Option<usize> {
        if let Some(l) = self.levels[at.level].children.get(at.node) {
            return *l;
        }
        let name = self.node(at).props.get("node_tree").and_then(|v| v.as_str()).unwrap_or("");
        let mut found = None;
        // a group inside itself would never end
        let mut up = Some(at.level);
        let mut inside = false;
        while let Some(l) = up {
            let level = &self.levels[l];
            inside |= level.group.is_some_and(|g| self.groups.get(name).is_some_and(|h| std::ptr::eq(g, &**h)));
            up = level.parent.map(|p| p.0);
        }
        match self.groups.get_key_value(name) {
            _ if inside => {
                self.warn(format!("node group \"{name}\" contains itself"));
                self.broken = true;
            }
            None => {
                self.warn(format!("node \"{}\": there is no node group \"{name}\"", at.node));
                self.broken = true;
            }
            Some((k, g)) => {
                if !self.used_groups.iter().any(|(n, _)| n == k) {
                    self.used_groups.push((k, g.clone()));
                }
                found = Some(self.enter(&g.node_tree, Some((at.level, at.node)), Some(g)));
            }
        }
        self.levels[at.level].children.insert(at.node, found);
        found
    }

    /// Follow what is plugged into an input to the node that computes it. `None`: nothing is.
    pub fn source(&mut self, at: At<'a>, socket: &str) -> Option<Source<'a>> {
        let (mut at, mut socket): (At<'a>, String) = (at, socket.to_string());
        for _ in 0..1000 {
            let link = *self.levels[at.level].into.get(&(at.node, socket.as_str()))?;
            let from = At { level: at.level, node: &link.from_node };
            let Some(n) = self.levels[at.level].tree.nodes.get(&link.from_node) else {
                self.warn(format!("the link into \"{}\" {} comes from a node that does not exist (\"{}\")", at.node, socket, link.from_node));
                self.broken = true;
                return None;
            };
            match n.kind.as_str() {
                "NodeReroute" => (at, socket) = (from, "Input".into()),
                "NodeGroupInput" => {
                    let level = &self.levels[at.level];
                    let (Some((up, name)), Some(g)) = (level.parent, level.group) else { return None };
                    let outer = At { level: up, node: name };
                    let node = self.node(outer);
                    if self.levels[up].into.contains_key(&(name, link.from_socket.as_str())) {
                        (at, socket) = (outer, link.from_socket.clone());
                        continue;
                    }
                    let s = g.inputs.iter().find(|s| s.name == link.from_socket);
                    let v = node.inputs.get(&link.from_socket).cloned().or_else(|| s.and_then(|s| s.default.clone()));
                    return v.map(|v| {
                        let kind = s.map_or(kind_of(&v), |s| s.kind);
                        Source::Constant(v, kind)
                    });
                }
                _ if n.mute => {
                    let want = self.input_kind(at, &socket);
                    let into = &self.levels[at.level].into;
                    let d = node_def(&n.kind).ok()?;
                    let is_shader = |k: SocketKind| k == SocketKind::Shader;
                    let same = |k: SocketKind| want.is_none_or(|w| is_shader(w) == is_shader(k));
                    // pass on the first input that fits, connected ones first
                    let pass = d.inputs.iter().filter(|s| same(s.kind)).min_by_key(|s| (!into.contains_key(&(from.node, s.name.as_str())), Some(s.kind) != d.output(&link.from_socket).map(|o| o.kind)))?;
                    if !into.contains_key(&(from.node, pass.name.as_str())) {
                        return n.inputs.get(&pass.name).map(|v| Source::Constant(v.clone(), pass.kind));
                    }
                    (at, socket) = (from, pass.name.clone());
                }
                "ShaderNodeGroup" => {
                    let inner = self.group_level(from)?;
                    let end = self.output_node(inner, "NodeGroupOutput")?;
                    if !self.levels[inner].into.contains_key(&(end.node, link.from_socket.as_str())) {
                        let g = self.levels[inner].group?;
                        let s = g.outputs.iter().find(|s| s.name == link.from_socket);
                        let v = self.node(end).inputs.get(&link.from_socket).cloned().or_else(|| s.and_then(|s| s.default.clone()))?;
                        let kind = s.map_or(kind_of(&v), |s| s.kind);
                        return Some(Source::Constant(v, kind));
                    }
                    (at, socket) = (end, link.from_socket.clone());
                }
                _ => return Some(Source::Output(from, &link.from_socket)),
            }
        }
        self.warn(format!("links around \"{}\" go in a circle", at.node));
        None
    }
    fn input_kind(&self, at: At<'a>, socket: &str) -> Option<SocketKind> {
        node_def(&self.node(at).kind).ok()?.input(socket).map(|s| s.kind)
    }

    /// The value of a connected input, whatever its type.
    pub fn linked(&mut self, at: At<'a>, socket: &str, shift: u32) -> Option<Typed> {
        match self.source(at, socket)? {
            Source::Output(from, out) => Some(self.output(from, out, shift)),
            Source::Constant(v, kind) => Some(self.constant(&v, kind)),
        }
    }
    fn constant(&mut self, v: &SocketValue, kind: SocketKind) -> Typed {
        let val = match kind {
            SocketKind::Vector | SocketKind::Color | SocketKind::Shader => {
                let c = v.as_rgba();
                self.b.vec3([c[0], c[1], c[2]])
            }
            _ => self.b.float(v.as_f32()),
        };
        Typed { val, kind }
    }
    pub fn convert(&mut self, t: Typed, to: SocketKind) -> Val {
        use SocketKind::*;
        match (t.val.width, to) {
            (1, Int) => self.b.math(m::TRUNC, t.val, t.val, t.val),
            (3, Float | Int | Bool) => {
                let how = if t.kind == Vector { maths::AVERAGE } else { maths::LUMINANCE };
                self.b.op(op::VTOF, how, 1, &[t.val, t.val], &[])
            }
            // one number becomes three equal ones without any code
            _ => t.val,
        }
    }
    /// Value of an input: from its link, or typed in. Numbers have width 1; vectors and colours have
    /// width 3, or 1 for "three times the same".
    pub fn value(&mut self, at: At<'a>, socket: &str, shift: u32) -> Val {
        let def = node_def(&self.node(at).kind).ok().and_then(|d| d.input(socket));
        let kind = def.map_or(SocketKind::Color, |s| s.kind);
        if let Some(t) = self.linked(at, socket, shift) {
            return self.convert(t, kind);
        }
        let v = self.node(at).inputs.get(socket).or(def.and_then(|d| d.default.as_ref())).cloned().unwrap_or(SocketValue::Float(0.0));
        self.constant(&v, kind).val
    }
    /// A vector input that means something else than zero when nothing is connected.
    fn vector_or(&mut self, at: At<'a>, socket: &str, shift: u32, own: u32) -> Val {
        if let Some(t) = self.linked(at, socket, shift) {
            return self.convert(t, SocketKind::Vector);
        }
        // typed-in values only exist for sockets that have a default
        if let Some(v) = self.node(at).inputs.get(socket).cloned() {
            return self.constant(&v, SocketKind::Vector).val;
        }
        self.ask(own, shift)
    }
    /// A normal input; [`Val::NONE`] when nothing is connected.
    pub fn normal(&mut self, at: At<'a>, socket: &str, shift: u32) -> Val {
        match self.linked(at, socket, shift) {
            Some(t) => {
                let v = self.convert(t, SocketKind::Vector);
                // zero = "not connected" in files from other programs
                if self.b.is(v, 0.0) { Val::NONE } else { v }
            }
            None => Val::NONE,
        }
    }
    /// Something about the surface point.
    pub fn ask(&mut self, what: u32, shift: u32) -> Val {
        let moves = matches!(what, attr::POSITION | attr::UV | attr::OBJECT_POSITION | attr::GENERATED | attr::CAMERA_POSITION);
        let p = what | if moves && shift != 0 { (shift | BUMP_WIDTH << 2) << 6 } else { 0 };
        self.b.op(op::INPUT, p, if what < attr::FIRST_SCALAR { 3 } else { 1 }, &[], &[])
    }
    fn wants(&self, at: At<'a>, out: &str) -> bool {
        self.levels[at.level].from.contains(&(at.node, out))
    }

    pub fn output(&mut self, at: At<'a>, out: &'a str, shift: u32) -> Typed {
        let key = (at, out, shift);
        if let Some(t) = self.memo.get(&key) {
            return *t;
        }
        let zero = |s: &mut Self| Typed { val: s.b.vec3([0.0; 3]), kind: SocketKind::Color };
        if self.busy.len() > 400 {
            self.warn(format!("node chain is too long at \"{}\"", at.node));
            return zero(self);
        }
        if !self.busy.insert(key) {
            self.warn(format!("links around \"{}\" go in a circle", at.node));
            return zero(self);
        }
        let node = self.node(at);
        let t = match node_def(&node.kind) {
            Err(_) => {
                self.warn(format!("node \"{}\" has the unknown type {}", at.node, node.kind));
                self.broken = true;
                Typed { val: self.b.vec3(MAGENTA), kind: SocketKind::Color }
            }
            Ok(d) => match d.output(out) {
                None => {
                    self.warn(format!("node \"{}\" ({}) has no output \"{out}\"", at.node, d.label));
                    self.broken = true;
                    zero(self)
                }
                Some(s) => Typed { val: self.compute(at, node, d, out, shift), kind: s.kind },
            },
        };
        self.busy.remove(&key);
        self.memo.insert(key, t);
        t
    }

    fn compute(&mut self, at: At<'a>, n: &'a Node, d: &'static NodeDef, out: &'a str, sh: u32) -> Val {
        let zero = self.b.float(0.0);
        let choice = |p: &str| index_of(n, d, p);
        match d.kind.as_str() {
            // ---------------------------------------------------------------- textures
            "ShaderNodeTexImage" => self.image_texture(at, n, out, sh),
            "ShaderNodeTexEnvironment" => {
                let v = self.vector_or(at, "Vector", sh, attr::POSITION);
                let Some(slot) = self.image(n.prop_str("image"), at) else { return self.b.vec3(MAGENTA) };
                let p = filter_of(n) | (n.prop_str("projection") == "MIRROR_BALL") as u32 * 8;
                self.b.op(op::ENVIRONMENT, p, 3, &[v], &[slot])
            }
            "ShaderNodeTexSky" => {
                let v = self.vector_or(at, "Vector", sh, attr::GENERATED);
                let key = SkyKey::of(n);
                let (words, sun) = sky::words(&key, n);
                if let (None, Some((d, angle))) = (&self.sun, sun) {
                    self.sun = Some((v, d, angle));
                }
                let Some(slot) = self.key(ImageKey::Sky(key)) else { return self.b.vec3(MAGENTA) };
                let mut data = vec![slot];
                data.extend(words.iter().map(|x| x.to_bits()));
                self.b.op(op::SKY, 0, 3, &[v], &data)
            }
            "GengaSkyAnime" => {
                let (e, r) = (n.prop_f32("sun_elevation"), n.prop_f32("sun_rotation"));
                let sun = self.b.vec3([e.cos() * r.sin(), e.cos() * r.cos(), e.sin()]);
                let mut a = vec![self.vector_or(at, "Vector", sh, attr::GENERATED)];
                for s in ["Zenith Color", "Horizon Color", "Ground Color", "Cloud Color", "Cloud Shade Color", "Cloud Amount", "Cloud Scale", "Cloud Softness", "Cloud Drift", "Sun Color", "Sun Size", "Star Amount"] {
                    a.push(self.value(at, s, sh));
                }
                a.push(sun);
                self.b.op(op::ANIME_SKY, 0, 3, &a, &[])
            }
            "ShaderNodeTexNoise" => {
                let dims = dims_of(n);
                let kind = match n.prop_str("noise_type") {
                    "MULTIFRACTAL" => noise::MULTIFRACTAL,
                    "RIDGED_MULTIFRACTAL" => noise::RIDGED,
                    "HYBRID_MULTIFRACTAL" => noise::HYBRID,
                    "HETERO_TERRAIN" => noise::HETERO,
                    _ => noise::FBM,
                };
                let normalize = kind == noise::FBM && n.props.get("normalize").and_then(|v| v.as_bool()).unwrap_or(true);
                let color = out == "Color" || self.wants(at, "Color");
                let v = if dims == 1 { zero } else { self.vector_or(at, "Vector", sh, attr::GENERATED) };
                let w = if dims == 1 || dims == 4 { self.value(at, "W", sh) } else { zero };
                let detail = self.value(at, "Detail", sh);
                let (mut rough, mut lac) = (zero, zero);
                if !self.b.is(detail, 0.0) {
                    rough = self.value(at, "Roughness", sh);
                    lac = self.value(at, "Lacunarity", sh);
                }
                // (the first octave is number 0)
                let coarse = self.far && kind != noise::RIDGED && self.b.get1(detail).is_none_or(|d| d.ceil() >= noise::SEEN_FAR as f32);
                let scale = self.value(at, "Scale", sh);
                let offset = if kind >= noise::RIDGED { self.value(at, "Offset", sh) } else { zero };
                let gain = if matches!(kind, noise::RIDGED | noise::HYBRID) { self.value(at, "Gain", sh) } else { zero };
                let bend = self.value(at, "Distortion", sh);
                let p = kind | (dims - 1) << 3 | (normalize as u32) << 5 | (color as u32) << 6 | (coarse as u32) << 7;
                let r = self.b.op(op::NOISE, p, if color { 3 } else { 1 }, &[v, w, scale, detail, rough, lac, offset, gain, bend], &[]);
                if out == "Fac" { r.part(0, 1) } else { r }
            }
            "ShaderNodeTexVoronoi" => {
                let dims = dims_of(n);
                let feature = match n.prop_str("feature") {
                    "F2" => voronoi::F2,
                    "SMOOTH_F1" => voronoi::SMOOTH_F1,
                    "DISTANCE_TO_EDGE" => voronoi::TO_EDGE,
                    "N_SPHERE_RADIUS" => voronoi::N_SPHERE,
                    _ => voronoi::F1,
                };
                let points = feature <= voronoi::SMOOTH_F1;
                if (out == "Radius") != (feature == voronoi::N_SPHERE) || !points && matches!(out, "Color" | "Position" | "W") {
                    return zero;
                }
                let metric = if dims == 1 || !points { voronoi::EUCLIDEAN } else { choice("distance") };
                let full = points && (out != "Distance" || ["Color", "Position", "W"].iter().any(|o| self.wants(at, o)));
                let v = if dims == 1 { zero } else { self.vector_or(at, "Vector", sh, attr::GENERATED) };
                let w = if dims == 1 || dims == 4 { self.value(at, "W", sh) } else { zero };
                let scale = self.value(at, "Scale", sh);
                let detail = if feature == voronoi::N_SPHERE { zero } else { self.value(at, "Detail", sh) };
                let (mut rough, mut lac) = (zero, zero);
                if !self.b.is(detail, 0.0) {
                    rough = self.value(at, "Roughness", sh);
                    lac = self.value(at, "Lacunarity", sh);
                }
                let smooth = if feature == voronoi::SMOOTH_F1 { self.value(at, "Smoothness", sh) } else { zero };
                let exponent = if metric == voronoi::MINKOWSKI { self.value(at, "Exponent", sh) } else { zero };
                let random = self.value(at, "Randomness", sh);
                let p = feature | (dims - 1) << 3 | metric << 5 | (n.prop_bool("normalize") as u32) << 7 | (full as u32) << 8;
                let r = self.b.op(op::VORONOI, p, if full { 8 } else { 1 }, &[v, w, scale, detail, rough, lac, smooth, exponent, random], &[]);
                match out {
                    "Color" => r.part(1, 3),
                    "Position" => r.part(4, 3),
                    "W" => r.part(7, 1),
                    _ => r.part(0, 1),
                }
            }
            "ShaderNodeTexWave" => {
                let rings = n.prop_str("wave_type") == "RINGS";
                let direction = choice(if rings { "rings_direction" } else { "bands_direction" });
                let mut a = vec![self.vector_or(at, "Vector", sh, attr::GENERATED)];
                for s in ["Scale", "Distortion", "Detail", "Detail Scale", "Detail Roughness", "Phase Offset"] {
                    a.push(self.value(at, s, sh));
                }
                if self.b.is(a[2], 0.0) {
                    a[3..6].fill(zero);
                }
                self.b.op(op::WAVE, rings as u32 | direction << 1 | choice("wave_profile") << 3, 1, &a, &[])
            }
            "ShaderNodeTexMagic" => {
                let v = self.vector_or(at, "Vector", sh, attr::GENERATED);
                let (scale, bend) = (self.value(at, "Scale", sh), self.value(at, "Distortion", sh));
                let c = self.b.op(op::MAGIC, (n.prop_f32("turbulence_depth") as u32).min(10), 3, &[v, scale, bend], &[]);
                if out == "Fac" { self.b.op(op::VTOF, maths::AVERAGE, 1, &[c, c], &[]) } else { c }
            }
            "ShaderNodeTexChecker" => {
                let v = self.vector_or(at, "Vector", sh, attr::GENERATED);
                let scale = self.value(at, "Scale", sh);
                let f = self.b.op(op::CHECKER, 0, 1, &[v, scale], &[]);
                if out == "Fac" {
                    return f;
                }
                let (a, b) = (self.value(at, "Color1", sh), self.value(at, "Color2", sh));
                self.mix(f, b, a)
            }
            "ShaderNodeTexBrick" => {
                let v = self.vector_or(at, "Vector", sh, attr::GENERATED);
                let mut a = vec![v];
                for s in ["Scale", "Mortar Size", "Mortar Smooth", "Bias", "Brick Width", "Row Height"] {
                    a.push(self.value(at, s, sh));
                }
                a.push(self.b.float(n.prop_f32("offset")));
                a.push(self.b.float(n.prop_f32("squash")));
                let every = |k: &str| (n.prop_f32(k) as u32).min(255);
                let r = self.b.op(op::BRICK, every("offset_frequency") | every("squash_frequency") << 8, 2, &a, &[]);
                if out == "Fac" {
                    return r.part(0, 1);
                }
                let [c1, c2, mortar] = ["Color1", "Color2", "Mortar"].map(|s| self.value(at, s, sh));
                let brick = self.mix(r.part(1, 1), c1, c2);
                self.mix(r.part(0, 1), brick, mortar)
            }
            "ShaderNodeTexGradient" => {
                let v = self.vector_or(at, "Vector", sh, attr::GENERATED);
                self.b.op(op::GRADIENT, choice("gradient_type"), 1, &[v], &[])
            }
            "ShaderNodeTexWhiteNoise" => {
                let dims = dims_of(n);
                let v = if dims == 1 { zero } else { self.value(at, "Vector", sh) };
                let w = if dims == 1 || dims == 4 { self.value(at, "W", sh) } else { zero };
                let color = out == "Color";
                self.b.op(op::WHITE_NOISE, dims - 1 | (color as u32) << 2, if color { 3 } else { 1 }, &[v, w], &[])
            }

            // ---------------------------------------------------------------- input
            "ShaderNodeTexCoord" => self.ask(
                match out {
                    "Generated" => attr::GENERATED,
                    "Normal" => attr::OBJECT_NORMAL,
                    "UV" => attr::UV,
                    "Object" => attr::OBJECT_POSITION,
                    "Camera" => attr::CAMERA_POSITION,
                    "Window" => attr::WINDOW,
                    _ => attr::REFLECTION,
                },
                sh,
            ),
            "ShaderNodeUVMap" => self.ask(attr::UV, sh),
            "ShaderNodeAttribute" => self.attribute(n.prop_str("attribute_name"), out, sh),
            "ShaderNodeVertexColor" => self.ask(if out == "Alpha" { attr::COLOR_ALPHA } else { attr::COLOR }, sh),
            "ShaderNodeNewGeometry" => match out {
                "Tangent" => self.b.op(op::TANGENT, 2, 3, &[], &[]),
                _ => self.ask(
                    match out {
                        "Position" => attr::POSITION,
                        "Normal" => attr::NORMAL,
                        "True Normal" => attr::GEO_NORMAL,
                        "Incoming" => attr::INCOMING,
                        "Parametric" => attr::PARAMETRIC,
                        "Backfacing" => attr::BACKFACING,
                        "Pointiness" => attr::POINTINESS,
                        _ => attr::ISLAND_RANDOM,
                    },
                    sh,
                ),
            },
            "ShaderNodeObjectInfo" => self.ask(
                match out {
                    "Location" => attr::OBJECT_LOCATION,
                    "Color" => attr::OBJECT_COLOR,
                    "Alpha" => attr::OBJECT_ALPHA,
                    "Object Index" => attr::OBJECT_INDEX,
                    "Material Index" => attr::MATERIAL_INDEX,
                    _ => attr::OBJECT_RANDOM,
                },
                sh,
            ),
            // particles are instances: their place and colour come from there, speed is not known
            "ShaderNodeParticleInfo" => match out {
                "Age" => {
                    let a = self.ask(attr::PARTICLE_AGE, sh);
                    self.b.math(m::MAXIMUM, a, zero, zero)
                }
                "Random" => self.ask(attr::OBJECT_RANDOM, sh),
                "Index" => {
                    let (r, k) = (self.ask(attr::OBJECT_RANDOM, sh), self.b.float(65536.0));
                    let i = self.b.mul(r, k);
                    self.b.math(m::FLOOR, i, i, i)
                }
                "Location" => self.ask(attr::OBJECT_LOCATION, sh),
                "Lifetime" | "Size" => self.b.float(1.0),
                _ => zero,
            },
            "ShaderNodeCameraData" => self.ask(
                match out {
                    "View Vector" => attr::VIEW_VECTOR,
                    "View Z Depth" => attr::VIEW_DEPTH,
                    _ => attr::VIEW_DISTANCE,
                },
                sh,
            ),
            "ShaderNodeLightPath" => self.ask(
                match out {
                    "Is Camera Ray" => attr::RAY_BIT,
                    "Is Shadow Ray" => attr::RAY_BIT + 1,
                    "Is Diffuse Ray" => attr::RAY_BIT + 2,
                    "Is Glossy Ray" => attr::RAY_BIT + 3,
                    "Is Singular Ray" => attr::RAY_BIT + 4,
                    "Is Reflection Ray" => attr::RAY_BIT + 5,
                    "Is Transmission Ray" => attr::RAY_BIT + 6,
                    "Ray Length" => attr::RAY_LENGTH,
                    _ => attr::RAY_DEPTH,
                },
                sh,
            ),
            "ShaderNodeFresnel" => {
                let a = [self.value(at, "IOR", sh), self.normal(at, "Normal", sh)];
                self.b.op(op::FRESNEL, 0, 1, &a, &[])
            }
            "ShaderNodeLayerWeight" => {
                let a = [self.value(at, "Blend", sh), self.normal(at, "Normal", sh)];
                self.b.op(op::LAYER_WEIGHT, (out == "Facing") as u32, 1, &a, &[])
            }
            "ShaderNodeRGB" | "ShaderNodeValue" => {
                let v = n.outputs.get(out).cloned().unwrap_or(SocketValue::Float(0.5));
                self.constant(&v, if out == "Color" { SocketKind::Color } else { SocketKind::Float }).val
            }
            "ShaderNodeTangent" => {
                let p = match (n.prop_str("direction_type"), n.prop_str("axis")) {
                    ("UV_MAP", _) => 3,
                    (_, "X") => 0,
                    (_, "Y") => 1,
                    _ => 2,
                };
                self.b.op(op::TANGENT, p, 3, &[], &[])
            }
            "ShaderNodeWireframe" => {
                let s = self.value(at, "Size", sh);
                self.b.op(op::WIREFRAME, n.prop_bool("use_pixel_size") as u32, 1, &[s], &[])
            }
            "ShaderNodeAmbientOcclusion" => {
                let o = if self.far {
                    self.b.float(1.0)
                } else {
                    let a = [self.normal(at, "Normal", sh), self.value(at, "Distance", sh)];
                    let what = (n.prop_f32("samples") as u32).clamp(1, 128) | (n.prop_bool("inside") as u32) << 15;
                    self.b.traces_rays = true;
                    let known = self.b.get1(a[1]).filter(|_| a[0] == Val::NONE).map(|d| [what, d.to_bits()]);
                    let slot = known.and_then(|q| match self.asks.iter().position(|o| *o == q) {
                        Some(k) => Some(k),
                        None if self.asks.len() < Questions::MOST as usize => {
                            self.asks.push(q);
                            Some(self.asks.len() - 1)
                        }
                        None => None,
                    });
                    self.asks_late |= slot.is_none();
                    self.b.op(op::OPENNESS, what | slot.map_or(0, |k| k as u32 + 1) << 8, 1, &a, &[])
                };
                if out == "AO" {
                    return o;
                }
                let c = self.value(at, "Color", sh);
                self.b.vmul(c, o)
            }
            "GengaTime" => self.ask(if out == "Seconds" { attr::SECONDS } else { attr::FRAME }, sh),

            // ---------------------------------------------------------------- color
            "ShaderNodeMix" => {
                let t = self.value(at, "Factor", sh);
                let t = if n.props.get("clamp_factor").and_then(|v| v.as_bool()).unwrap_or(true) { self.saturate(t) } else { t };
                let kind = n.prop_str("data_type");
                if kind == "FLOAT" {
                    let [a, b] = ["A", "B"].map(|s| {
                        // the sockets are declared as colours; a number passes unchanged
                        match self.linked(at, s, sh) {
                            Some(t) => self.convert(t, SocketKind::Float),
                            None => {
                                let v = n.inputs.get(s).map_or(0.0, |v| match v {
                                    SocketValue::Color(c) => c[0],
                                    v => v.as_f32(),
                                });
                                self.b.float(v)
                            }
                        }
                    });
                    return self.b.op(op::MATH, m::MIX, 1, &[a, b, t], &[]);
                }
                let (a, b) = (self.value(at, "A", sh), self.value(at, "B", sh));
                let mode = if kind == "VECTOR" { color::MIX } else { choice("blend_type") };
                let limit = kind != "VECTOR" && n.prop_bool("clamp_result");
                self.blend(mode, t, a, b, limit)
            }
            "ShaderNodeMixRGB" => {
                let t = self.value(at, "Fac", sh);
                let t = self.saturate(t);
                let (a, b) = (self.value(at, "Color1", sh), self.value(at, "Color2", sh));
                self.blend(choice("blend_type"), t, a, b, n.prop_bool("use_clamp"))
            }
            "ShaderNodeRGBCurve" => {
                let (t, c) = (self.value(at, "Fac", sh), self.value(at, "Color", sh));
                let Some((lo, hi, rows)) = tables::curves(n.props.get("mapping")) else { return c };
                let mut data = vec![lo.to_bits(), hi.to_bits()];
                data.extend(rows.iter().flatten().map(|x| x.to_bits()));
                let r = self.b.op(op::TABLE, (rows.len() as u32) << 2, 3, &[c], &data);
                self.mix(t, c, r)
            }
            "ShaderNodeHueSaturation" => {
                let a = ["Hue", "Saturation", "Value", "Fac", "Color"].map(|s| self.value(at, s, sh));
                self.b.op(op::HSV, 0, 3, &a, &[])
            }
            "ShaderNodeBrightContrast" => {
                let a = ["Color", "Bright", "Contrast"].map(|s| self.value(at, s, sh));
                self.b.op(op::BRIGHT_CONTRAST, 0, 3, &a, &[])
            }
            "ShaderNodeGamma" => {
                let a = ["Color", "Gamma"].map(|s| self.value(at, s, sh));
                self.b.op(op::GAMMA, 0, 3, &a, &[])
            }
            "ShaderNodeInvert" => {
                let (t, c) = (self.value(at, "Fac", sh), self.value(at, "Color", sh));
                let one = self.b.float(1.0);
                let flipped = self.b.vmath(vm::SUBTRACT, one, c, one);
                self.mix(t, c, flipped)
            }

            // ---------------------------------------------------------------- vector
            "ShaderNodeMapping" => {
                let kind = choice("vector_type");
                let v = self.value(at, "Vector", sh);
                let [l, r, s] = ["Location", "Rotation", "Scale"].map(|s| self.value(at, s, sh));
                self.mapping(kind, v, l, r, s)
            }
            "ShaderNodeBump" => {
                let normal = self.normal(at, "Normal", sh);
                if sh != 0 || self.far {
                    // a bump inside the height of another bump only tilts it once
                    return if normal == Val::NONE { self.ask(attr::NORMAL, 0) } else { normal };
                }
                let h = [0, 1, 2].map(|k| self.value(at, "Height", k));
                let (strength, distance) = (self.value(at, "Strength", 0), self.value(at, "Distance", 0));
                self.bump(normal, strength, distance, h, n.prop_bool("invert"))
            }
            "ShaderNodeNormalMap" if self.far => self.ask(attr::NORMAL, 0),
            "ShaderNodeNormalMap" => {
                let a = ["Strength", "Color"].map(|s| self.value(at, s, sh));
                let flip = n.prop_str("convention") == "DIRECTX";
                self.b.op(op::NORMAL_MAP, choice("space") | (flip as u32) << 3, 3, &a, &[])
            }
            "ShaderNodeDisplacement" => {
                let h = self.lifted(at, sh);
                let v = self.displacement_direction(at, sh);
                self.b.vmul(v, h)
            }
            "ShaderNodeNormal" => {
                let own = n.outputs.get("Normal").map_or(Vec3::Z, |v| v.as_vec3()).normalize_or(Vec3::Z);
                let own = self.b.vec3(own.to_array());
                if out == "Normal" {
                    return own;
                }
                let v = self.value(at, "Normal", sh);
                let v = self.b.vmath(vm::NORMALIZE, v, v, v);
                self.b.op(op::VTOF, maths::DOT, 1, &[own, v], &[])
            }
            "ShaderNodeVectorRotate" => {
                let [v, c] = ["Vector", "Center"].map(|s| self.value(at, s, sh));
                let back = n.prop_bool("invert");
                let axis = match n.prop_str("rotation_type") {
                    "X_AXIS" => self.b.vec3([1.0, 0.0, 0.0]),
                    "Y_AXIS" => self.b.vec3([0.0, 1.0, 0.0]),
                    "Z_AXIS" => self.b.vec3([0.0, 0.0, 1.0]),
                    "EULER_XYZ" => {
                        let r = self.value(at, "Rotation", sh);
                        return self.b.op(op::ROTATE, 1 + back as u32, 3, &[v, c, r, zero], &[]);
                    }
                    _ => self.value(at, "Axis", sh),
                };
                let a = self.value(at, "Angle", sh);
                let a = if back { self.b.math(m::SUBTRACT, zero, a, zero) } else { a };
                self.b.op(op::ROTATE, 0, 3, &[v, c, axis, a], &[])
            }
            "ShaderNodeVectorTransform" => {
                let v = self.value(at, "Vector", sh);
                let space = |p: &str| match n.prop_str(p) {
                    "OBJECT" => svm::vectors::OBJECT,
                    "CAMERA" => svm::vectors::CAMERA,
                    _ => svm::vectors::WORLD,
                };
                let (from, to) = (space("convert_from"), space("convert_to"));
                if from == to { v } else { self.b.op(op::SPACE, choice("vector_type") | from << 2 | to << 4, 3, &[v], &[]) }
            }

            // ---------------------------------------------------------------- converter
            "ShaderNodeValToRGB" => {
                let f = self.value(at, "Fac", sh);
                let r = match tables::ramp(n.props.get("color_ramp")) {
                    tables::Ramp::Direct { mode, elements } => {
                        let data: Vec<u32> = elements.iter().flat_map(|(p, c)| [*p, c[0], c[1], c[2], c[3]]).map(f32::to_bits).collect();
                        self.b.op(op::RAMP, mode | (elements.len() as u32) << 2, 4, &[f], &data)
                    }
                    tables::Ramp::Table(rows) => {
                        let mut data = vec![0f32.to_bits(), 1f32.to_bits()];
                        data.extend(rows.iter().flatten().map(|x| x.to_bits()));
                        let f = self.saturate(f);
                        self.b.op(op::TABLE, 3 | (rows.len() as u32) << 2, 4, &[f], &data)
                    }
                };
                if out == "Alpha" { r.part(3, 1) } else { r.part(0, 3) }
            }
            "ShaderNodeMath" => {
                let k = choice("operation");
                let a = self.value(at, "Value", sh);
                let one = k == m::SQRT || matches!(k, m::INVERSE_SQRT..=m::EXPONENT | m::SIGN | m::ROUND..=m::FRACT | m::SINE..=m::ARCTANGENT | m::SINH..=m::DEGREES);
                let three = matches!(k, m::MULTIPLY_ADD | m::COMPARE | m::SMOOTH_MIN | m::SMOOTH_MAX | m::WRAP);
                let b = if one { zero } else { self.value(at, "Value_001", sh) };
                let c = if three { self.value(at, "Value_002", sh) } else { zero };
                if n.prop_bool("use_clamp") { self.b.op(op::MATH, k | 0x100, 1, &[a, b, c], &[]) } else { self.b.math(k, a, b, c) }
            }
            "ShaderNodeVectorMath" => self.vector_math(at, n.prop_str("operation"), out, sh),
            "ShaderNodeMapRange" => {
                let x = self.value(at, "Value", sh);
                let mode = choice("interpolation_type");
                let mut a = vec![x];
                for s in ["From Min", "From Max", "To Min", "To Max"] {
                    a.push(self.value(at, s, sh));
                }
                a.push(if mode == 1 { self.value(at, "Steps", sh) } else { zero });
                let limit = n.props.get("clamp").and_then(|v| v.as_bool()).unwrap_or(true);
                self.b.op(op::MAP_RANGE, mode | (limit as u32) << 2, 1, &a, &[])
            }
            "ShaderNodeClamp" => {
                let a = ["Value", "Min", "Max"].map(|s| self.value(at, s, sh));
                self.b.op(op::CLAMP, (n.prop_str("clamp_type") == "RANGE") as u32, 1, &a, &[])
            }
            "ShaderNodeSeparateXYZ" => {
                let v = self.value(at, "Vector", sh);
                part_of(v, ["X", "Y", "Z"].iter().position(|s| *s == out).unwrap_or(0))
            }
            "ShaderNodeCombineXYZ" => {
                let a = ["X", "Y", "Z"].map(|s| self.value(at, s, sh));
                self.combine(a)
            }
            "ShaderNodeSeparateColor" => {
                let v = self.value(at, "Color", sh);
                let v = match n.prop_str("mode") {
                    "HSV" => self.b.op(op::COLOR, 0, 3, &[v], &[]),
                    "HSL" => self.b.op(op::COLOR, 2, 3, &[v], &[]),
                    _ => v,
                };
                part_of(v, ["Red", "Green", "Blue"].iter().position(|s| *s == out).unwrap_or(0))
            }
            "ShaderNodeCombineColor" => {
                let a = ["Red", "Green", "Blue"].map(|s| self.value(at, s, sh));
                let v = self.combine(a);
                match n.prop_str("mode") {
                    "HSV" => self.b.op(op::COLOR, 1, 3, &[v], &[]),
                    "HSL" => self.b.op(op::COLOR, 3, 3, &[v], &[]),
                    _ => v,
                }
            }
            "ShaderNodeRGBToBW" => {
                let c = self.value(at, "Color", sh);
                self.convert(Typed { val: c, kind: SocketKind::Color }, SocketKind::Float)
            }
            "ShaderNodeBlackbody" => {
                let t = self.value(at, "Temperature", sh);
                self.blackbody(t)
            }
            "ShaderNodeWavelength" => {
                let t = self.value(at, "Wavelength", sh);
                self.lookup(t, tables::wavelength())
            }
            "ShaderNodeShaderToRGB" => self.shader_to_rgb(at, out, sh),
            kind => {
                self.warn(format!("node \"{}\" ({kind}) cannot be used here", at.node));
                self.broken = true;
                self.b.vec3(MAGENTA)
            }
        }
    }

    // ---------------------------------------------------------------- helpers
    fn saturate(&mut self, v: Val) -> Val {
        match self.b.get1(v) {
            Some(x) => self.b.float(x.clamp(0.0, 1.0)),
            None => {
                let (z, o) = (self.b.float(0.0), self.b.float(1.0));
                self.b.op(op::CLAMP, 0, 1, &[v, z, o], &[])
            }
        }
    }
    /// a + (b - a) * t
    pub fn mix(&mut self, t: Val, a: Val, b: Val) -> Val {
        self.blend(color::MIX, t, a, b, false)
    }
    fn blend(&mut self, mode: u32, t: Val, a: Val, b: Val, limit: bool) -> Val {
        // with a factor of 0 every mode returns the first colour
        let r = if self.b.is(t, 0.0) && a.width == 3 {
            a
        } else if mode == color::MIX && (a == b || self.b.is(t, 1.0) && b.width == 3) {
            b
        } else {
            self.b.op(op::BLEND, mode, 3, &[t, a, b], &[])
        };
        if limit { self.b.vmath(vm::SATURATE, r, r, r) } else { r }
    }
    fn combine(&mut self, a: [Val; 3]) -> Val {
        if a[0] == a[1] && a[1] == a[2] {
            return a[0];
        }
        self.b.op(op::COMBINE, 0, 3, &a, &[])
    }
    fn lookup(&mut self, x: Val, (lo, hi, rows): (f32, f32, &[[f32; 3]])) -> Val {
        let (a, b) = (self.b.float(lo), self.b.float(hi));
        let x = self.b.op(op::CLAMP, 0, 1, &[x, a, b], &[]);
        let mut data = vec![lo.to_bits(), hi.to_bits()];
        data.extend(rows.iter().flatten().map(|x| x.to_bits()));
        self.b.op(op::TABLE, 1 | (rows.len() as u32) << 2, 3, &[x], &data)
    }
    pub fn blackbody(&mut self, kelvin: Val) -> Val {
        self.lookup(kelvin, tables::blackbody())
    }
    /// The Mapping node: a matrix when its settings are fixed.
    fn mapping(&mut self, kind: u32, v: Val, l: Val, r: Val, s: Val) -> Val {
        let zero = self.b.vec3([0.0; 3]);
        let settings = [l, r, s];
        let fixed: Vec<[f32; 3]> = settings.iter().filter_map(|x| self.b.get(*x).map(|c| if c.len() == 1 { [c[0]; 3] } else { [c[0], c[1], c[2]] })).collect();
        let l = if kind < 2 { l } else { zero };
        if fixed.len() < 3 || v.is_constant() {
            return self.b.op(op::MAPPING, kind, 3, &[v, l, r, s], &[]);
        }
        if kind < 3 && self.b.is(l, 0.0) && self.b.is(r, 0.0) && self.b.is(s, 1.0) && v.width == 3 {
            return v;
        }
        // the map is affine (before normalizing): three unit vectors and the origin say it all
        let at = |b: &mut Builder, v: [f32; 3]| {
            let v = b.vec3(v);
            let k = if kind == 3 { 4 } else { kind };
            let r = b.op(op::MAPPING, k, 3, &[v, l, r, s], &[]);
            let c = b.get(r).unwrap();
            Vec3::new(c[0], c[1], c[2])
        };
        let o = at(&mut self.b, [0.0; 3]);
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|e| at(&mut self.b, e) - o);
        let m = self.b.constant(&[x.x, y.x, z.x, o.x, x.y, y.y, z.y, o.y, x.z, y.z, z.z, o.z]);
        self.b.op(op::TRANSFORM, (kind == 3) as u32, 3, &[v, m], &[])
    }
    /// Tilt `normal` by three heights: here, and a little to two sides.
    pub fn bump(&mut self, normal: Val, strength: Val, distance: Val, h: [Val; 3], invert: bool) -> Val {
        if h[0] == h[1] && h[1] == h[2] || self.b.is(strength, 0.0) || self.b.is(distance, 0.0) {
            return if normal == Val::NONE { self.ask(attr::NORMAL, 0) } else { normal };
        }
        self.b.op(op::BUMP, BUMP_WIDTH | (invert as u32) << 15, 3, &[normal, strength, distance, h[0], h[1], h[2]], &[])
    }
    /// How far a Displacement node moves the surface along its normal, metres.
    pub fn displacement_height(&mut self, at: At<'a>, sh: u32) -> Val {
        let h = self.lifted(at, sh);
        if self.node(at).prop_str("space") == "WORLD" {
            return h;
        }
        // a stretched object stretches its displacement
        let (d, n) = (self.displacement_direction(at, sh), self.ask(attr::NORMAL, 0));
        let k = self.b.op(op::VTOF, maths::DOT, 1, &[d, n], &[]);
        self.b.mul(h, k)
    }
    /// World vector for a height of 1.
    fn displacement_direction(&mut self, at: At<'a>, sh: u32) -> Val {
        let own = self.normal(at, "Normal", sh);
        let world = self.node(at).prop_str("space") == "WORLD";
        let (own, linked) = if own == Val::NONE { (self.ask(if world { attr::NORMAL } else { attr::OBJECT_NORMAL }, 0), false) } else { (own, true) };
        if world {
            return own;
        }
        let space = |kind: u32, from: u32, to: u32| kind | from << 2 | to << 4;
        use svm::vectors::{OBJECT, WORLD};
        let own = if linked { self.b.op(op::SPACE, space(2, WORLD, OBJECT), 3, &[own], &[]) } else { own };
        self.b.op(op::SPACE, space(0, OBJECT, WORLD), 3, &[own], &[])
    }
    /// (Height - Midlevel) * Scale of a Displacement node.
    fn lifted(&mut self, at: At<'a>, sh: u32) -> Val {
        let [h, mid, scale] = ["Height", "Midlevel", "Scale"].map(|s| self.value(at, s, sh));
        let d = self.b.math(m::SUBTRACT, h, mid, mid);
        self.b.mul(d, scale)
    }
    fn vector_math(&mut self, at: At<'a>, name: &str, out: &str, sh: u32) -> Val {
        let zero = self.b.float(0.0);
        let a = self.value(at, "Vector", sh);
        let to_float = match name {
            "DOT_PRODUCT" => Some(maths::DOT),
            "DISTANCE" => Some(maths::DISTANCE),
            "LENGTH" => Some(maths::LENGTH),
            _ => None,
        };
        if to_float.is_some() != (out == "Value") {
            return zero;
        }
        let one = ["LENGTH", "SCALE", "NORMALIZE", "ABSOLUTE", "SIGN", "ROUND", "FLOOR", "CEIL", "FRACTION", "SINE", "COSINE", "TANGENT"].contains(&name);
        let b = if one { zero } else { self.value(at, "Vector_001", sh) };
        if let Some(k) = to_float {
            return self.b.op(op::VTOF, k, 1, &[a, b], &[]);
        }
        let c = match name {
            "MULTIPLY_ADD" | "FACEFORWARD" | "WRAP" => self.value(at, "Vector_002", sh),
            "REFRACT" => self.value(at, "Scale", sh),
            _ => zero,
        };
        let k = match name {
            "SCALE" => {
                let s = self.value(at, "Scale", sh);
                return self.b.vmul(a, s);
            }
            "SUBTRACT" => vm::SUBTRACT,
            "MULTIPLY" => vm::MULTIPLY,
            "DIVIDE" => vm::DIVIDE,
            "MULTIPLY_ADD" => vm::MULTIPLY_ADD,
            "CROSS_PRODUCT" => vm::CROSS_PRODUCT,
            "PROJECT" => vm::PROJECT,
            "REFLECT" => vm::REFLECT,
            "REFRACT" => vm::REFRACT,
            "FACEFORWARD" => vm::FACEFORWARD,
            "NORMALIZE" => vm::NORMALIZE,
            "ABSOLUTE" => vm::ABSOLUTE,
            "POWER" => vm::POWER,
            "SIGN" => vm::SIGN,
            "MINIMUM" => vm::MINIMUM,
            "MAXIMUM" => vm::MAXIMUM,
            "ROUND" => vm::ROUND,
            "FLOOR" => vm::FLOOR,
            "CEIL" => vm::CEIL,
            "FRACTION" => vm::FRACTION,
            "MODULO" => vm::MODULO,
            "WRAP" => vm::WRAP,
            "SNAP" => vm::SNAP,
            "SINE" => vm::SINE,
            "COSINE" => vm::COSINE,
            "TANGENT" => vm::TANGENT,
            _ => vm::ADD,
        };
        self.b.vmath(k, a, b, c)
    }
    fn key(&mut self, k: ImageKey) -> Option<u32> {
        let slot = (self.slot)(&k)?;
        if !self.used_images.contains(&k) {
            self.used_images.push(k);
        }
        Some(slot)
    }
    fn image(&mut self, name: &str, at: At<'a>) -> Option<u32> {
        if name.is_empty() {
            self.warn(format!("node \"{}\" has no image", at.node));
            return None;
        }
        let s = self.key(ImageKey::Scene(name.into()));
        if s.is_none() {
            self.warn(format!("node \"{}\" uses the image \"{name}\", which does not exist", at.node));
        }
        s
    }
    fn image_texture(&mut self, at: At<'a>, n: &'a Node, out: &str, sh: u32) -> Val {
        let Some(slot) = self.image(n.prop_str("image"), at) else {
            return if out == "Alpha" { self.b.float(1.0) } else { self.b.vec3(MAGENTA) };
        };
        let alpha = out == "Alpha" || self.wants(at, "Alpha");
        let extend = match n.prop_str("extension") {
            "EXTEND" => svm::image::EXTEND,
            "CLIP" => svm::image::CLIP,
            "MIRROR" => svm::image::MIRROR,
            _ => svm::image::REPEAT,
        };
        let p = filter_of(n) | extend << 3 | (alpha as u32) << 6;
        let projection = match n.prop_str("projection") {
            "BOX" => 1,
            "SPHERE" => 2,
            "TUBE" => 3,
            _ => 0,
        };
        let v = self.vector_or(at, "Vector", sh, attr::UV);
        let width = 3 + alpha as u8;
        let r = if projection == 0 {
            self.b.op(op::IMAGE, p, width, &[v], &[slot])
        } else {
            let blend = self.b.float(n.prop_f32("projection_blend").clamp(0.0, 1.0));
            self.b.op(op::IMAGE_PROJECT, p | projection << 7, width, &[v, blend], &[slot])
        };
        if out == "Alpha" { r.part(3, 1) } else { r.part(0, 3) }
    }
    /// Meshes carry one colour attribute and one UV map to the renderer, whatever their names are.
    fn attribute(&mut self, name: &str, out: &str, sh: u32) -> Val {
        let low = name.to_lowercase();
        let what = if low.starts_with("uv") {
            attr::UV
        } else {
            match low.as_str() {
                "position" => attr::OBJECT_POSITION,
                "normal" => attr::OBJECT_NORMAL,
                "object_random" | "random" => attr::OBJECT_RANDOM,
                "generated" => attr::GENERATED,
                _ => attr::COLOR,
            }
        };
        if out == "Alpha" {
            return if what == attr::COLOR { self.ask(attr::COLOR_ALPHA, sh) } else { self.b.float(1.0) };
        }
        let v = self.ask(what, sh);
        if out == "Fac" && v.width == 3 { self.b.op(op::VTOF, maths::AVERAGE, 1, &[v, v], &[]) } else { v }
    }
}

fn part_of(v: Val, i: usize) -> Val {
    if v.width == 1 { v } else { v.part(i as u8, 1) }
}
fn kind_of(v: &SocketValue) -> SocketKind {
    match v {
        SocketValue::Color(_) => SocketKind::Color,
        SocketValue::Vector(_) => SocketKind::Vector,
        _ => SocketKind::Float,
    }
}
fn dims_of(n: &Node) -> u32 {
    let d = if n.props.contains_key("noise_dimensions") { n.prop_str("noise_dimensions") } else { n.prop_str("voronoi_dimensions") };
    match d {
        "1D" => 1,
        "2D" => 2,
        "4D" => 4,
        _ => 3,
    }
}
fn filter_of(n: &Node) -> u32 {
    match n.prop_str("interpolation") {
        "Closest" => svm::image::CLOSEST,
        "Cubic" => svm::image::CUBIC,
        "Smart" => svm::image::SMART,
        _ => svm::image::LINEAR,
    }
}
/// Position of an enum property's value in the catalogue; the machine counts the same way.
fn index_of(n: &Node, d: &NodeDef, prop: &str) -> u32 {
    let Some(PropKind::Enum(all)) = d.props.iter().find(|p| p.name == prop).map(|p| &p.kind) else { return 0 };
    all.iter().position(|a| a == n.prop_str(prop)).unwrap_or(0) as u32
}
