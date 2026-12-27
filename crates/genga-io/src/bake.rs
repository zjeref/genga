//! Node trees worked out without a renderer: exporters turn the answers into numbers and textures,
//! quick previews into pixels. Covers everything that depends on UVs, pictures and vertex colours;
//! nodes that need the scene (position, view, light) or a procedural texture are named in the error.

use crate::*;
use std::{cell::{Cell, RefCell}, collections::HashMap, path::PathBuf, sync::OnceLock};

/// Where a surface is looked at.
#[derive(Clone, Debug)]
pub struct Place {
    /// in the order of [`Baker::uv_maps`]
    pub uv: Vec<Vec2>,
    pub color: Vec4,
}
pub type Fun<'a> = Box<dyn Fn(&Place) -> Vec4 + Send + Sync + 'a>;

/// The value of a socket. Numbers fill x, y and z, so that they also work as grey and as vectors.
pub enum Source<'a> {
    Is(Vec4),
    Varies(Fun<'a>),
}
impl Source<'_> {
    pub fn at(&self, p: &Place) -> Vec4 {
        match self {
            Source::Is(v) => *v,
            Source::Varies(f) => f(p),
        }
    }
}
fn map<'a, const N: usize>(args: [Source<'a>; N], f: impl Fn([Vec4; N]) -> Vec4 + Send + Sync + 'a) -> Source<'a> {
    if args.iter().all(|a| matches!(a, Source::Is(_))) {
        let p = Place { uv: vec![], color: Vec4::ONE };
        return Source::Is(f(std::array::from_fn(|i| args[i].at(&p))));
    }
    Source::Varies(Box::new(move |p| f(std::array::from_fn(|i| args[i].at(p)))))
}
pub fn grey(v: f32) -> Vec4 {
    vec4(v, v, v, 1.0)
}
fn rgb(c: [f32; 3], alpha: f32) -> Vec4 {
    vec4(c[0], c[1], c[2], alpha)
}
fn color3(c: Vec4) -> [f32; 3] {
    [c.x, c.y, c.z]
}

/// A decoded picture, with linear colours on reading.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    data: Texels,
    table: Option<Box<[f32; 256]>>,
    linear: bool,
}
enum Texels {
    Bytes(Vec<[u8; 4]>),
    Floats(Vec<[f32; 4]>),
}
impl Pixels {
    pub fn load(doc: &Doc, i: &Image) -> Option<Pixels> {
        Pixels::read(&doc.resolve_path(&i.filepath), i)
    }
    fn read(path: &Path, i: &Image) -> Option<Pixels> {
        let srgb = i.colorspace == ColorSpace::Srgb;
        if let (Some(g), true, true) = (&i.generated, i.packed.is_empty(), i.filepath.is_empty()) {
            return Some(Pixels { width: 1, height: 1, data: Texels::Floats(vec![g.color]), table: None, linear: true });
        }
        let bytes = if i.packed.is_empty() { std::fs::read(path).ok()? } else { i.packed.to_vec() };
        let d = decode_picture(&bytes)?;
        let (width, height) = (d.width(), d.height());
        if width == 0 || height == 0 {
            return None;
        }
        let float = matches!(d, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
        let data = if float { Texels::Floats(d.to_rgba32f().pixels().map(|p| p.0).collect()) } else { Texels::Bytes(d.to_rgba8().pixels().map(|p| p.0).collect()) };
        let table = (!float).then(|| Box::new(std::array::from_fn(|k| if srgb { color::srgb_to_linear(k as f32 / 255.0) } else { k as f32 / 255.0 })));
        Some(Pixels { width, height, data, table, linear: float })
    }
    fn texel(&self, x: u32, y: u32) -> Vec4 {
        let i = (y * self.width + x) as usize;
        match (&self.data, &self.table) {
            (Texels::Bytes(b), Some(t)) => {
                let p = b[i];
                vec4(t[p[0] as usize], t[p[1] as usize], t[p[2] as usize], p[3] as f32 / 255.0)
            }
            (Texels::Floats(f), _) => Vec4::from(f[i]),
            _ => Vec4::ONE,
        }
    }
    /// `extension` and `closest` as in the Image Texture node; UV origin at the bottom left.
    pub fn sample(&self, uv: Vec2, extension: &str, closest: bool) -> Vec4 {
        if !uv.is_finite() || (extension == "CLIP" && (uv.min_element() < 0.0 || uv.max_element() > 1.0)) {
            return Vec4::ZERO;
        }
        let wrap = |i: i64, n: u32| -> u32 {
            let n = n as i64;
            (match extension {
                "EXTEND" | "CLIP" => i.clamp(0, n - 1),
                "MIRROR" => {
                    let k = i.rem_euclid(2 * n);
                    if k < n { k } else { 2 * n - 1 - k }
                }
                _ => i.rem_euclid(n),
            }) as u32
        };
        let (x, y) = (uv.x as f64 * self.width as f64, (1.0 - uv.y as f64) * self.height as f64);
        if closest {
            return self.texel(wrap(x.floor() as i64, self.width), wrap(y.floor() as i64, self.height));
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = ((x - x.floor()) as f32, (y - y.floor()) as f32);
        let (x, y) = (x.floor() as i64, y.floor() as i64);
        let t = |dx: i64, dy: i64| self.texel(wrap(x + dx, self.width), wrap(y + dy, self.height));
        t(0, 0).lerp(t(1, 0), fx).lerp(t(0, 1).lerp(t(1, 1), fx), fy)
    }
    pub fn is_linear(&self) -> bool {
        self.linear
    }
    /// Is every pixel a shade of grey?
    pub fn is_grey(&self) -> bool {
        use rayon::prelude::*;
        match &self.data {
            Texels::Bytes(b) => b.par_iter().with_min_len(1 << 14).all(|p| p[0] == p[1] && p[1] == p[2]),
            Texels::Floats(b) => b.par_iter().with_min_len(1 << 14).all(|p| p[0] == p[1] && p[1] == p[2]),
        }
    }
    pub fn is_opaque(&self) -> bool {
        use rayon::prelude::*;
        match &self.data {
            Texels::Bytes(b) => b.par_iter().with_min_len(1 << 14).all(|p| p[3] == 255),
            Texels::Floats(b) => b.par_iter().with_min_len(1 << 14).all(|p| p[3] >= 1.0),
        }
    }
}

/// A picture that is decoded when somebody asks for its pixels: exporters often only pass it on.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    image: Arc<Image>,
    path: PathBuf,
    pixels: OnceLock<Pixels>,
    grey: OnceLock<bool>,
    opaque: OnceLock<bool>,
}
impl Picture {
    fn open(doc: &Doc, image: &Arc<Image>) -> Option<Picture> {
        let path = doc.resolve_path(&image.filepath);
        let (width, height) = if image.packed.is_empty() && image.filepath.is_empty() {
            image.generated.as_ref().map(|_| (1, 1))?
        } else {
            let size = |b: &[u8]| image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok();
            if image.packed.is_empty() { size(&std::fs::read(&path).ok()?)? } else { size(&image.packed)? }
        };
        (width > 0 && height > 0).then(|| Picture { width, height, image: image.clone(), path, pixels: OnceLock::new(), grey: OnceLock::new(), opaque: OnceLock::new() })
    }
    /// The decoded pixels; one white pixel when the file is damaged after its head.
    pub fn pixels(&self) -> &Pixels {
        self.pixels.get_or_init(|| Pixels::read(&self.path, &self.image).unwrap_or(Pixels { width: 1, height: 1, data: Texels::Floats(vec![[1.0; 4]]), table: None, linear: true }))
    }
    pub fn sample(&self, uv: Vec2, extension: &str, closest: bool) -> Vec4 {
        self.pixels().sample(uv, extension, closest)
    }
    pub fn is_grey(&self) -> bool {
        *self.grey.get_or_init(|| self.pixels().is_grey())
    }
    pub fn is_opaque(&self) -> bool {
        // files without an alpha channel
        *self.opaque.get_or_init(|| self.image.packed.starts_with(&[0xff, 0xd8, 0xff]) || self.pixels().is_opaque())
    }
}
/// Pictures that several trees share.
#[derive(Clone, Default)]
pub struct Album(Arc<std::sync::Mutex<HashMap<String, Option<Arc<Picture>>>>>);
impl Album {
    fn get(&self, doc: &Doc, name: &str) -> Option<Arc<Picture>> {
        self.0.lock().unwrap().entry(name.into()).or_insert_with(|| doc.images.get(name).and_then(|i| Picture::open(doc, i)).map(Arc::new)).clone()
    }
    /// Forget the decoded pixels when they take more than a gigabyte.
    pub fn trim(&self) {
        let mut a = self.0.lock().unwrap();
        if a.values().flatten().filter(|p| p.pixels.get().is_some()).map(|p| p.width as usize * p.height as usize * 4).sum::<usize>() > 1 << 30 {
            a.clear();
        }
    }
}

/// Works out sockets of one node tree.
pub struct Baker<'a> {
    doc: &'a Doc,
    tree: &'a NodeTree,
    album: Album,
    uv_maps: RefCell<IndexSet<String>>,
    colors: Cell<bool>,
    size: Cell<[u32; 2]>,
    /// seconds, for the Time node
    pub time: f32,
    /// something depends on the Time node
    pub moves: Cell<bool>,
}
/// A tree inside a tree: `up` is the scope with the group node.
struct Scope<'a, 's> {
    tree: &'a NodeTree,
    up: Option<(&'s Scope<'a, 's>, &'a str)>,
    depth: usize,
}

impl<'a> Baker<'a> {
    pub fn new(doc: &'a Doc, tree: &'a NodeTree) -> Self {
        Baker::with(doc, tree, Album::default())
    }
    /// Use pictures that others have decoded.
    pub fn with(doc: &'a Doc, tree: &'a NodeTree, album: Album) -> Self {
        Baker { doc, tree, album, uv_maps: Default::default(), colors: Cell::new(false), size: Cell::new([0; 2]), time: 0.0, moves: Cell::new(false) }
    }
    /// A new one with the same decoded pictures, which has not read anything yet.
    pub fn again(&self) -> Self {
        Baker { time: self.time, ..Baker::with(self.doc, self.tree, self.album.clone()) }
    }
    /// UV maps that the sources made so far read; "" is the active one.
    pub fn uv_maps(&self) -> Vec<String> {
        self.uv_maps.borrow().iter().cloned().collect()
    }
    pub fn uses_colors(&self) -> bool {
        self.colors.get()
    }
    /// Size of the largest picture that the sources made so far read.
    pub fn picture_size(&self) -> [u32; 2] {
        self.size.get()
    }
    /// What arrives at an input.
    pub fn input(&self, node: &'a str, socket: &str) -> Result<Source<'a>> {
        self.read(&Scope { tree: self.tree, up: None, depth: 0 }, node, socket)
    }

    fn uv(&self, name: &str) -> Source<'a> {
        let i = self.uv_maps.borrow_mut().insert_full(name.into()).0;
        Source::Varies(Box::new(move |p| p.uv.get(i).map_or(Vec4::ZERO, |v| vec4(v.x, v.y, 0.0, 1.0))))
    }
    fn read(&self, s: &Scope<'a, '_>, node: &'a str, socket: &str) -> Result<Source<'a>> {
        let n = s.tree.node(node)?;
        let to = n.def().input(socket).map(|d| d.kind);
        let Some(l) = s.tree.input_link(node, socket) else {
            return match n.inputs.get(socket) {
                Some(v) => Ok(Source::Is(Vec4::from(v.as_rgba()))),
                None => Err(Error::invalid(format!("\"{socket}\" of {} is not connected", n.def().label))),
            };
        };
        let (v, from) = self.output(s, &l.from_node, &l.from_socket)?;
        Ok(match (from, to) {
            (SocketKind::Color, Some(SocketKind::Float | SocketKind::Int | SocketKind::Bool)) => map([v], |[c]| grey(c.dot(vec4(0.2126, 0.7152, 0.0722, 0.0)))),
            (SocketKind::Vector, Some(SocketKind::Float | SocketKind::Int | SocketKind::Bool)) => map([v], |[c]| grey((c.x + c.y + c.z) / 3.0)),
            _ => v,
        })
    }

    fn output(&self, s: &Scope<'a, '_>, node: &'a str, socket: &str) -> Result<(Source<'a>, SocketKind)> {
        if s.depth > 200 {
            return Err(Error::invalid("the nodes form a loop"));
        }
        let s = &Scope { tree: s.tree, up: s.up, depth: s.depth + 1 };
        let n = s.tree.node(node)?;
        let def = n.def();
        let kind = def.output(socket).map_or(SocketKind::Color, |d| d.kind);
        let get = |name: &str| self.read(s, node, name);
        let number = |name: &str| get(name);
        if n.mute {
            let first = def.inputs.iter().find(|i| i.kind == kind).ok_or_else(|| Error::invalid(format!("{} is switched off", def.label)))?;
            return Ok((get(&first.name)?, kind));
        }
        let op = n.prop_str("operation").to_string();
        let v = match &*n.kind {
            "ShaderNodeRGB" | "ShaderNodeValue" => Source::Is(Vec4::from(n.outputs.get(socket).map_or([0.0; 4], |v| v.as_rgba()))),
            "NodeReroute" => {
                let Some(l) = s.tree.input_link(node, "Input") else { return Ok((get("Input")?, kind)) };
                return self.output(s, &l.from_node, &l.from_socket);
            }
            "ShaderNodeGroup" => {
                let name = n.prop_str("node_tree");
                let g = self.doc.node_groups.get(name).ok_or_else(|| Error::not_found("node group", name, self.doc.node_groups.keys().map(|k| &**k)))?;
                let (out, _) = g.node_tree.find("NodeGroupOutput").ok_or_else(|| Error::invalid(format!("the node group \"{name}\" has no output")))?;
                let inner = Scope { tree: &g.node_tree, up: Some((s, node)), depth: s.depth };
                if let Some(l) = g.node_tree.input_link(out, socket) {
                    return self.output(&inner, &l.from_node, &l.from_socket);
                }
                let d = g.outputs.iter().find(|o| o.name == socket);
                return Ok((Source::Is(d.and_then(|d| d.default.as_ref()).map_or(Vec4::ZERO, |v| Vec4::from(v.as_rgba()))), d.map_or(kind, |d| d.kind)));
            }
            "NodeGroupInput" => {
                let Some((up, group)) = s.up else { return Err(Error::invalid("a Group Input outside of a group")) };
                if let Some(l) = up.tree.input_link(group, socket) {
                    return self.output(&Scope { tree: up.tree, up: up.up, depth: s.depth }, &l.from_node, &l.from_socket);
                }
                let own = up.tree.node(group)?;
                let d = self.doc.node_groups.get(own.prop_str("node_tree")).and_then(|g| g.inputs.iter().find(|i| i.name == socket));
                let v = own.inputs.get(socket).or(d.and_then(|d| d.default.as_ref()));
                return Ok((Source::Is(v.map_or(Vec4::ZERO, |v| Vec4::from(v.as_rgba()))), d.map_or(kind, |d| d.kind)));
            }
            "ShaderNodeTexImage" => {
                let i = self.picture(n.prop_str("image"))?;
                if n.prop_str("projection") != "FLAT" {
                    return Err(Error::unsupported(format!("{} with projection {}", def.label, n.prop_str("projection"))));
                }
                let (extension, closest) = (n.prop_str("extension"), n.prop_str("interpolation") == "Closest");
                let uv = if s.tree.input_link(node, "Vector").is_some() { get("Vector")? } else { self.uv("") };
                let alpha = socket == "Alpha";
                map([uv], move |[v]| {
                    let c = i.sample(vec2(v.x, v.y), extension, closest);
                    if alpha { grey(c.w) } else { c }
                })
            }
            "ShaderNodeUVMap" => self.uv(n.prop_str("uv_map")),
            "ShaderNodeTexCoord" if socket == "UV" => self.uv(""),
            "ShaderNodeVertexColor" | "ShaderNodeAttribute" => {
                self.colors.set(true);
                let alpha = socket == "Alpha";
                Source::Varies(Box::new(move |p| if alpha { grey(p.color.w) } else { p.color }))
            }
            "GengaTime" => {
                self.moves.set(true);
                Source::Is(grey(if socket == "Frame" { self.time * 24.0 } else { self.time }))
            }
            "ShaderNodeMapping" => {
                let kind = n.prop_str("vector_type");
                map([get("Vector")?, get("Location")?, get("Rotation")?, get("Scale")?], move |[v, l, r, s]| {
                    let q = euler_to_quat(r.truncate(), RotationMode::Xyz);
                    let (v, l, s) = (v.truncate(), l.truncate(), s.truncate());
                    let over = |a: Vec3, b: Vec3| vec3(div(a.x, b.x), div(a.y, b.y), div(a.z, b.z));
                    (match kind {
                        "TEXTURE" => over(q.inverse() * (v - l), s),
                        "VECTOR" => q * (v * s),
                        "NORMAL" => (q * over(v, s)).normalize_or_zero(),
                        _ => q * (v * s) + l,
                    }).extend(1.0)
                })
            }
            "ShaderNodeMix" => {
                let (mode, clamp_factor, clamp) = (n.prop_str("blend_type"), n.prop_bool("clamp_factor"), n.prop_bool("clamp_result"));
                let mode = if n.prop_str("data_type") == "RGBA" { mode } else { "MIX" };
                map([number("Factor")?, get("A")?, get("B")?], move |[t, a, b]| blend(mode, if clamp_factor { t.x.clamp(0.0, 1.0) } else { t.x }, a, b, clamp))
            }
            "ShaderNodeMixRGB" => {
                let (mode, clamp) = (n.prop_str("blend_type"), n.prop_bool("use_clamp"));
                map([number("Fac")?, get("Color1")?, get("Color2")?], move |[t, a, b]| blend(mode, t.x.clamp(0.0, 1.0), a, b, clamp))
            }
            "ShaderNodeMath" => {
                let clamp = n.prop_bool("use_clamp");
                if math(&op, 1.0, 1.0, 1.0).is_none() {
                    return Err(Error::unsupported(format!("Math {op}")));
                }
                map([number("Value")?, number("Value_001")?, number("Value_002")?], move |[a, b, c]| {
                    let v = math(&op, a.x, b.x, c.x).unwrap_or(0.0);
                    let v = if v.is_finite() { v } else { 0.0 };
                    grey(if clamp { v.clamp(0.0, 1.0) } else { v })
                })
            }
            "ShaderNodeVectorMath" => {
                if vector_math(&op, Vec3::ONE, Vec3::ONE, Vec3::ONE, 1.0).is_none() {
                    return Err(Error::unsupported(format!("Vector Math {op}")));
                }
                map([get("Vector")?, get("Vector_001")?, get("Vector_002")?, number("Scale")?], move |[a, b, c, s]| vector_math(&op, a.truncate(), b.truncate(), c.truncate(), s.x).unwrap_or(Vec3::ZERO).extend(1.0))
            }
            "ShaderNodeMapRange" => {
                let (mode, clamp) = (n.prop_str("interpolation_type"), n.prop_bool("clamp"));
                map([number("Value")?, number("From Min")?, number("From Max")?, number("To Min")?, number("To Max")?, number("Steps")?], move |[v, a, b, lo, hi, steps]| {
                    let t = div(v.x - a.x, b.x - a.x);
                    let smooth = t.clamp(0.0, 1.0);
                    let t = match mode {
                        "STEPPED" => div(((steps.x + 1.0) * t).floor(), steps.x),
                        "SMOOTHSTEP" => smooth * smooth * (3.0 - 2.0 * smooth),
                        "SMOOTHERSTEP" => smooth.powi(3) * (smooth * (smooth * 6.0 - 15.0) + 10.0),
                        _ => t,
                    };
                    let r = lo.x + t * (hi.x - lo.x);
                    grey(if clamp { r.clamp(lo.x.min(hi.x), lo.x.max(hi.x)) } else { r })
                })
            }
            "ShaderNodeClamp" => map([number("Value")?, number("Min")?, number("Max")?], |[v, a, b]| grey(v.x.clamp(a.x.min(b.x), a.x.max(b.x)))),
            "ShaderNodeSeparateXYZ" => {
                let k = ["X", "Y", "Z"].iter().position(|x| *x == socket).unwrap_or(0);
                map([get("Vector")?], move |[v]| grey(v[k]))
            }
            "ShaderNodeCombineXYZ" => map([number("X")?, number("Y")?, number("Z")?], |[x, y, z]| vec4(x.x, y.x, z.x, 1.0)),
            "ShaderNodeSeparateColor" => {
                let (k, mode) = (["Red", "Green", "Blue"].iter().position(|x| *x == socket).unwrap_or(0), n.prop_str("mode"));
                map([get("Color")?], move |[c]| {
                    grey(match mode {
                        "HSV" => color::rgb_to_hsv(color3(c))[k],
                        "HSL" => rgb_to_hsl(color3(c))[k],
                        _ => c[k],
                    })
                })
            }
            "ShaderNodeCombineColor" => {
                let mode = n.prop_str("mode");
                map([number("Red")?, number("Green")?, number("Blue")?], move |[r, g, b]| {
                    let c = [r.x, g.x, b.x];
                    rgb(match mode {
                        "HSV" => color::hsv_to_rgb(c),
                        "HSL" => hsl_to_rgb(c),
                        _ => c,
                    }, 1.0)
                })
            }
            "ShaderNodeRGBToBW" => map([get("Color")?], |[c]| grey(c.dot(vec4(0.2126, 0.7152, 0.0722, 0.0)))),
            "ShaderNodeInvert" => map([number("Fac")?, get("Color")?], |[t, c]| c.truncate().lerp(Vec3::ONE - c.truncate(), t.x.clamp(0.0, 1.0)).extend(c.w)),
            "ShaderNodeGamma" => map([get("Color")?, number("Gamma")?], |[c, g]| c.truncate().map(|v| if v > 0.0 { v.powf(g.x) } else { v }).extend(c.w)),
            "ShaderNodeBrightContrast" => map([get("Color")?, number("Bright")?, number("Contrast")?], |[c, b, k]| c.truncate().map(|v| ((1.0 + k.x) * v + b.x - k.x * 0.5).max(0.0)).extend(c.w)),
            "ShaderNodeHueSaturation" => map([number("Hue")?, number("Saturation")?, number("Value")?, number("Fac")?, get("Color")?], |[h, s, v, t, c]| {
                let mut x = color::rgb_to_hsv(color3(c));
                x = [(x[0] + h.x + 0.5).rem_euclid(1.0), (x[1] * s.x).clamp(0.0, 1.0), x[2] * v.x];
                let new = Vec3::from(color::hsv_to_rgb(x)).max(Vec3::ZERO);
                c.truncate().lerp(new, t.x).extend(c.w)
            }),
            "ShaderNodeValToRGB" => {
                let ramp = Ramp::read(&n.props["color_ramp"]);
                let alpha = socket == "Alpha";
                map([number("Fac")?], move |[t]| {
                    let c = ramp.at(t.x);
                    if alpha { grey(c.w) } else { c }
                })
            }
            "ShaderNodeRGBCurve" => {
                let curves: Vec<Vec<Vec2>> = list(&n.props["mapping"]["curves"]).iter().map(|c| list(c).iter().filter_map(|p| Some(vec2(p[0].as_f64()? as f32, p[1].as_f64()? as f32))).collect()).collect();
                map([number("Fac")?, get("Color")?], move |[t, c]| {
                    let f = |k: usize, v: f32| curves.get(k).map_or(v, |p| polyline(p, v));
                    let new = vec3(f(0, f(3, c.x)), f(1, f(3, c.y)), f(2, f(3, c.z)));
                    c.truncate().lerp(new, t.x).extend(c.w)
                })
            }
            "ShaderNodeBlackbody" => map([number("Temperature")?], |[t]| rgb(color::blackbody(t.x), 1.0)),
            _ => return Err(Error::unsupported(format!("the node {}", def.label))),
        };
        Ok((v, kind))
    }
    pub fn picture(&self, name: &str) -> Result<Arc<Picture>> {
        let p = self.album.get(self.doc, name).ok_or_else(|| Error::invalid(format!("the picture \"{name}\" cannot be read")))?;
        let s = self.size.get();
        self.size.set([s[0].max(p.width), s[1].max(p.height)]);
        Ok(p)
    }
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}
fn div(a: f32, b: f32) -> f32 {
    if b != 0.0 { a / b } else { 0.0 }
}

struct Ramp {
    stops: Vec<(f32, Vec4)>,
    mode: String,
}
impl Ramp {
    fn read(v: &Value) -> Ramp {
        let mut stops: Vec<(f32, Vec4)> = list(&v["elements"]).iter().map(|e| (e["position"].as_f64().unwrap_or(0.0) as f32, Vec4::from(color::parse_color(&e["color"]).unwrap_or([0.0, 0.0, 0.0, 1.0])))).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ramp { stops, mode: v["interpolation"].as_str().unwrap_or("LINEAR").into() }
    }
    fn at(&self, t: f32) -> Vec4 {
        let i = self.stops.partition_point(|s| s.0 <= t);
        match (i.checked_sub(1).and_then(|i| self.stops.get(i)), self.stops.get(i)) {
            (Some(a), Some(b)) => {
                let u = div(t - a.0, b.0 - a.0);
                a.1.lerp(b.1, match &*self.mode {
                    "CONSTANT" => 0.0,
                    "EASE" | "B_SPLINE" | "CARDINAL" => u * u * (3.0 - 2.0 * u),
                    _ => u,
                })
            }
            (Some(s), None) | (None, Some(s)) => s.1,
            _ => vec4(0.0, 0.0, 0.0, 1.0),
        }
    }
}
/// Straight lines through the points of a curve.
fn polyline(p: &[Vec2], x: f32) -> f32 {
    let i = p.partition_point(|q| q.x <= x);
    match (i.checked_sub(1).and_then(|i| p.get(i)), p.get(i)) {
        (Some(a), Some(b)) => a.y + (b.y - a.y) * div(x - a.x, b.x - a.x),
        (Some(q), None) | (None, Some(q)) => q.y,
        _ => x,
    }
}
fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (hi + lo) / 2.0;
    [color::rgb_to_hsv(c)[0], if hi == lo { 0.0 } else { (hi - lo) / if l > 0.5 { 2.0 - hi - lo } else { hi + lo } }, l]
}
fn hsl_to_rgb([h, s, l]: [f32; 3]) -> [f32; 3] {
    let v = l + s * l.min(1.0 - l);
    color::hsv_to_rgb([h, if v > 0.0 { 2.0 * (1.0 - l / v) } else { 0.0 }, v])
}

fn blend(mode: &str, t: f32, a: Vec4, b: Vec4, clamp: bool) -> Vec4 {
    let (x, y, r) = (a.truncate(), b.truncate(), 1.0 - t);
    let each = |f: &dyn Fn(f32, f32) -> f32| vec3(f(x.x, y.x), f(x.y, y.y), f(x.z, y.z));
    let hsv = |v: Vec3| color::rgb_to_hsv(v.to_array());
    let back = |c: [f32; 3]| Vec3::from(color::hsv_to_rgb(c));
    let c = match mode {
        "DARKEN" => x.lerp(x.min(y), t),
        "MULTIPLY" => x * (Vec3::splat(r) + y * t),
        "BURN" => each(&|a, b| if r + t * b <= 0.0 { 0.0 } else { (1.0 - (1.0 - a) / (r + t * b)).clamp(0.0, 1.0) }),
        "LIGHTEN" => x.lerp(x.max(y), t),
        "SCREEN" => Vec3::ONE - (Vec3::splat(r) + (Vec3::ONE - y) * t) * (Vec3::ONE - x),
        "DODGE" => each(&|a, b| if a == 0.0 { 0.0 } else if 1.0 - t * b <= 0.0 { 1.0 } else { (a / (1.0 - t * b)).min(1.0) }),
        "ADD" => x + y * t,
        "OVERLAY" => each(&|a, b| if a < 0.5 { a * (r + 2.0 * t * b) } else { 1.0 - (r + 2.0 * t * (1.0 - b)) * (1.0 - a) }),
        "SOFT_LIGHT" => each(&|a, b| r * a + t * ((1.0 - a) * b * a + a * (1.0 - (1.0 - b) * (1.0 - a)))),
        "LINEAR_LIGHT" => x + (y * 2.0 - Vec3::ONE) * t,
        "DIFFERENCE" => x.lerp((x - y).abs(), t),
        "EXCLUSION" => x.lerp(x + y - x * y * 2.0, t).max(Vec3::ZERO),
        "SUBTRACT" => x - y * t,
        "DIVIDE" => each(&|a, b| if b != 0.0 { r * a + t * a / b } else { a }),
        "HUE" if hsv(y)[1] != 0.0 => x.lerp(back([hsv(y)[0], hsv(x)[1], hsv(x)[2]]), t),
        "SATURATION" if hsv(x)[1] != 0.0 => back([hsv(x)[0], lerp(hsv(x)[1], hsv(y)[1], t), hsv(x)[2]]),
        "COLOR" if hsv(y)[1] != 0.0 => x.lerp(back([hsv(y)[0], hsv(y)[1], hsv(x)[2]]), t),
        "VALUE" => back([hsv(x)[0], hsv(x)[1], lerp(hsv(x)[2], hsv(y)[2], t)]),
        "HUE" | "SATURATION" | "COLOR" => x,
        _ => x.lerp(y, t),
    };
    (if clamp { c.clamp(Vec3::ZERO, Vec3::ONE) } else { c }).extend(lerp(a.w, b.w, t))
}
fn math(op: &str, a: f32, b: f32, c: f32) -> Option<f32> {
    let is = |t: bool| t as u32 as f32;
    let smooth_min = |a: f32, b: f32| if c != 0.0 { a.min(b) - ((c - (a - b).abs()).max(0.0) / c).powi(3) * c / 6.0 } else { a.min(b) };
    Some(match op {
        "ADD" => a + b,
        "SUBTRACT" => a - b,
        "MULTIPLY" => a * b,
        "DIVIDE" => div(a, b),
        "MULTIPLY_ADD" => a * b + c,
        "POWER" => a.powf(b),
        "LOGARITHM" => if a > 0.0 && b > 0.0 { div(a.ln(), b.ln()) } else { 0.0 },
        "SQRT" => a.max(0.0).sqrt(),
        "INVERSE_SQRT" => if a > 0.0 { 1.0 / a.sqrt() } else { 0.0 },
        "ABSOLUTE" => a.abs(),
        "EXPONENT" => a.exp(),
        "MINIMUM" => a.min(b),
        "MAXIMUM" => a.max(b),
        "LESS_THAN" => is(a < b),
        "GREATER_THAN" => is(a > b),
        "SIGN" => if a == 0.0 { 0.0 } else { a.signum() },
        "COMPARE" => is((a - b).abs() <= c.max(1e-5)),
        "SMOOTH_MIN" => smooth_min(a, b),
        "SMOOTH_MAX" => -smooth_min(-a, -b),
        "ROUND" => (a + 0.5).floor(),
        "FLOOR" => a.floor(),
        "CEIL" => a.ceil(),
        "TRUNC" => a.trunc(),
        "FRACT" => a - a.floor(),
        "MODULO" => if b != 0.0 { a % b } else { 0.0 },
        "FLOORED_MODULO" => if b != 0.0 { a.rem_euclid(b) } else { 0.0 },
        "WRAP" => if b != c { a - (b - c) * ((a - c) / (b - c)).floor() } else { c },
        "SNAP" => div(a, b).floor() * b,
        "PINGPONG" => if b != 0.0 { (((a - b) / (b * 2.0)).rem_euclid(1.0) * b * 2.0 - b).abs() } else { 0.0 },
        "SINE" => a.sin(),
        "COSINE" => a.cos(),
        "TANGENT" => a.tan(),
        "ARCSINE" => a.clamp(-1.0, 1.0).asin(),
        "ARCCOSINE" => a.clamp(-1.0, 1.0).acos(),
        "ARCTANGENT" => a.atan(),
        "ARCTAN2" => a.atan2(b),
        "SINH" => a.sinh(),
        "COSH" => a.cosh(),
        "TANH" => a.tanh(),
        "RADIANS" => a.to_radians(),
        "DEGREES" => a.to_degrees(),
        _ => return None,
    })
}
fn vector_math(op: &str, a: Vec3, b: Vec3, c: Vec3, s: f32) -> Option<Vec3> {
    let each = |f: fn(f32, f32) -> f32| vec3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z));
    Some(match op {
        "ADD" => a + b,
        "SUBTRACT" => a - b,
        "MULTIPLY" => a * b,
        "DIVIDE" => each(div),
        "MULTIPLY_ADD" => a * b + c,
        "CROSS_PRODUCT" => a.cross(b),
        "PROJECT" => if b == Vec3::ZERO { Vec3::ZERO } else { a.project_onto(b) },
        "DOT_PRODUCT" => Vec3::splat(a.dot(b)),
        "DISTANCE" => Vec3::splat(a.distance(b)),
        "LENGTH" => Vec3::splat(a.length()),
        "SCALE" => a * s,
        "NORMALIZE" => a.normalize_or_zero(),
        "ABSOLUTE" => a.abs(),
        "MINIMUM" => a.min(b),
        "MAXIMUM" => a.max(b),
        "FLOOR" => a.floor(),
        "CEIL" => a.ceil(),
        "FRACTION" => a - a.floor(),
        "MODULO" => each(|a, b| if b != 0.0 { a % b } else { 0.0 }),
        "SNAP" => each(|a, b| div(a, b).floor() * b),
        "SINE" => a.map(f32::sin),
        "COSINE" => a.map(f32::cos),
        "TANGENT" => a.map(f32::tan),
        _ => return None,
    })
}
