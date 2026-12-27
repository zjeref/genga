//! FBX, versions 7.x, binary and text: what Maya, 3ds Max, MotionBuilder, Mixamo and Unity shops use.

mod anim;
pub mod export;
mod material;
mod mesh;
mod pictures;
mod read;
mod write;

pub use export::{Look, write};
pub use pictures::{For, Picture, pictures};
use crate::{stage::*, *};
use glam::{DMat4, DQuat, DVec3};
use read::{Record, Tree};
use std::collections::{HashMap, HashSet};

/// One entry of the "Objects" section.
struct Item<'a> {
    rec: &'a Record,
    name: String,
    /// third property: "Mesh", "LimbNode", "Skin"...
    sub: String,
}
struct Scene<'a> {
    tree: &'a Tree,
    items: IndexMap<i64, Item<'a>>,
    /// what hangs below an object: (child, property it feeds)
    below: HashMap<i64, Vec<(i64, String)>>,
    above: HashMap<i64, Vec<(i64, String)>>,
    /// default properties by kind of object
    templates: HashMap<String, &'a Record>,
    /// ticks per second
    clock: f64,
}

impl<'a> Scene<'a> {
    fn new(tree: &'a Tree) -> Result<Self> {
        let root = &tree.root;
        let objects = root.child("Objects").ok_or_else(|| Error::invalid("the FBX file has no objects; it may be cut off"))?;
        let mut items = IndexMap::new();
        for r in &objects.children {
            let (Some(id), Some(name)) = (r.int(0), r.raw(1)) else { continue };
            items.insert(id, Item { rec: r, name: plain_name(name), sub: r.text(2).into_owned() });
        }
        let (mut below, mut above) = (HashMap::<i64, Vec<(i64, String)>>::new(), HashMap::<i64, Vec<(i64, String)>>::new());
        for c in root.child("Connections").into_iter().flat_map(|c| &c.children) {
            let (Some(a), Some(b)) = (c.int(1), c.int(2)) else { continue };
            // "OO" object to object, "OP" object to a property
            let what = c.text(3).into_owned();
            below.entry(b).or_default().push((a, what.clone()));
            above.entry(a).or_default().push((b, what));
        }
        let templates = root.child("Definitions").into_iter().flat_map(|d| d.all("ObjectType")).filter_map(|t| Some((t.text(0).into_owned(), t.child("PropertyTemplate")?))).collect();
        let head = root.child("FBXHeaderExtension");
        let new_clock = tree.version >= 8000 && head.and_then(|h| h.child("OtherFlags")).and_then(|o| o.child("TCDefinition")).and_then(|t| t.int(0)) == Some(127);
        Ok(Scene { tree, items, below, above, templates, clock: if new_clock { 141_120_000.0 } else { 46_186_158_000.0 } })
    }
    /// Objects of one kind below another.
    fn under(&self, id: i64, kind: &'a str) -> impl Iterator<Item = (i64, &Item<'a>)> {
        self.below.get(&id).into_iter().flatten().filter_map(move |(c, _)| Some((*c, self.items.get(c)?))).filter(move |(_, i)| i.rec.name == kind)
    }
    fn property<'r>(&'r self, r: &'r Record, name: &str) -> Option<&'r Record> {
        let find = |r: &'r Record| r.child("Properties70")?.children.iter().find(|p| p.raw(0) == Some(name.as_bytes()));
        find(r).or_else(|| find(self.templates.get(&*r.name)?))
    }
    fn number(&self, r: &Record, name: &str) -> Option<f64> {
        self.property(r, name)?.float(4).filter(|v| v.is_finite())
    }
    fn vector(&self, r: &Record, name: &str) -> Option<DVec3> {
        let p = self.property(r, name)?;
        Some(DVec3::new(p.float(4)?, p.float(5)?, p.float(6)?)).filter(|v| v.is_finite())
    }
}

/// `Name\0\x01Model` in binary files, `Model::Name` in text files.
fn plain_name(b: &[u8]) -> String {
    let b = match b.windows(2).position(|w| w == [0, 1]) {
        Some(n) => &b[..n],
        None => b.windows(2).position(|w| w == b"::").map_or(b, |n| &b[n + 2..]),
    };
    let t = text::name(b);
    t.chars().filter(|c| !c.is_control()).collect()
}

/// How a node's location, rotation and scale become a matrix.
#[derive(Clone)]
struct Pivot {
    t: DVec3,
    /// degrees
    r: DVec3,
    s: DVec3,
    order: RotationMode,
    pre: DQuat,
    post: DQuat,
    rotation_offset: DVec3,
    rotation_pivot: DVec3,
    scaling_offset: DVec3,
    scaling_pivot: DVec3,
    /// this parent's own scale does not reach the node
    unscaled: Option<usize>,
}
impl Pivot {
    fn of(s: &Scene, r: &Record) -> Self {
        let v = |n: &str, d: f64| -> DVec3 { s.vector(r, n).unwrap_or(DVec3::splat(d)) };
        // without this switch only the plain rotation counts
        let active = s.number(r, "RotationActive").unwrap_or(0.0) != 0.0;
        let order = if active { s.number(r, "RotationOrder").unwrap_or(0.0) as i64 } else { 0 };
        let order = match order {
            1 => RotationMode::Xzy,
            2 => RotationMode::Yzx,
            3 => RotationMode::Yxz,
            4 => RotationMode::Zxy,
            5 => RotationMode::Zyx,
            _ => RotationMode::Xyz,
        };
        let turn = |n: &str| if active { turned(v(n, 0.0), RotationMode::Xyz) } else { DQuat::IDENTITY };
        Pivot {
            t: v("Lcl Translation", 0.0),
            r: v("Lcl Rotation", 0.0),
            s: v("Lcl Scaling", 1.0),
            order,
            pre: turn("PreRotation"),
            post: turn("PostRotation"),
            rotation_offset: v("RotationOffset", 0.0),
            rotation_pivot: v("RotationPivot", 0.0),
            scaling_offset: v("ScalingOffset", 0.0),
            scaling_pivot: v("ScalingPivot", 0.0),
            unscaled: None,
        }
    }
    fn matrix(&self, t: DVec3, r: DQuat, s: DVec3, above: Option<DVec3>) -> Mat4 {
        let q = self.pre * r * self.post.inverse();
        let m = DMat4::from_translation(t + self.rotation_offset + self.rotation_pivot)
            * DMat4::from_scale(above.filter(|a| a.abs().min_element() > 1e-9).map_or(DVec3::ONE, |a| a.recip()))
            * DMat4::from_quat(q)
            * DMat4::from_translation(-self.rotation_pivot + self.scaling_offset + self.scaling_pivot)
            * DMat4::from_scale(s)
            * DMat4::from_translation(-self.scaling_pivot);
        m.as_mat4()
    }
    fn still(&self, all: &[Pivot]) -> Mat4 {
        self.matrix(self.t, turned(self.r, self.order), self.s, self.unscaled.map(|p| all[p].s))
    }
}
/// Degrees around X, Y and Z, one after the other in the given order.
fn turned(d: DVec3, order: RotationMode) -> DQuat {
    let (o, i) = order.order();
    let r = d.to_array().map(f64::to_radians);
    DQuat::from_euler(o, r[i[0]], r[i[1]], r[i[2]])
}

pub fn import(path: &Path, o: &ImportOptions, fps: f32) -> Result<Imported> {
    let tree = read::open(path)?;
    if tree.version < 7000 {
        let v = tree.version;
        return Err(Error::unsupported(format!("FBX version {}.{}; save the file again as FBX 2011 or newer (7.x), for example with Autodesk's free FBX Converter, or as glTF", v / 1000, v / 100 % 10)));
    }
    let s = Scene::new(&tree)?;
    let mut out = Imported::default();
    if let Some(h) = tree.root.child("FBXHeaderExtension") {
        let by = h.child_text("Creator");
        if !by.is_empty() {
            out.info.insert("generator".into(), json!(by.trim()));
        }
        if let Some(m) = h.child("SceneInfo").and_then(|i| i.child("MetaData")) {
            for k in ["Title", "Author"] {
                let t = m.child_text(k);
                if !t.is_empty() {
                    out.info.insert(k.to_lowercase(), json!(t));
                }
            }
        }
    }
    let settings = tree.root.child("GlobalSettings");
    let set = |n: &str| settings.and_then(|g| s.property(g, n)).and_then(|p| p.float(4));
    let unit = set("UnitScaleFactor").filter(|u| u.is_finite() && *u > 0.0).unwrap_or(1.0) as f32 * 0.01;
    // which file axis points right, to the front and up
    let axis = |name: &str, or: usize| {
        let k = set(&format!("{name}Axis")).unwrap_or(or as f64);
        let sign = if set(&format!("{name}AxisSign")).unwrap_or(1.0) < 0.0 { -1.0 } else { 1.0 };
        (if (0.0..3.0).contains(&k) { k as usize } else { or }, sign as f32)
    };
    let (right, front, up) = (axis("Coord", 0), axis("Front", 2), axis("Up", 1));
    let mut turn = [Vec3::ZERO; 3];
    turn[right.0] = Vec3::X * right.1;
    turn[front.0] = Vec3::NEG_Y * front.1;
    turn[up.0] = Vec3::Z * up.1;
    let mut turn = Mat3::from_cols_array_2d(&turn.map(|v| v.to_array()));
    if turn.determinant().abs() < 0.5 {
        turn = Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y);
    }

    let mut i = Import { s: &s, path, out, materials: HashMap::new(), pictures: HashMap::new(), shapes: vec![], shape_of: HashMap::new(), node_of: HashMap::new(), pivots: vec![], channels: HashMap::new() };
    let nodes = i.nodes();
    let clips = anim::clips(&s, &i.node_of, &i.pivots, &i.channels, &mut i.out.warnings);
    let stage = Stage { nodes, shapes: i.shapes, clips, to_genga: Mat4::from_mat3(turn * scale_or(o, unit)), fps, label: stem(path), out: i.out };
    Ok(stage.build())
}

struct Import<'a, 'b> {
    s: &'b Scene<'a>,
    path: &'b Path,
    out: Imported,
    materials: HashMap<i64, String>,
    /// texture object and use -> image name
    pictures: HashMap<(i64, bool), Option<String>>,
    shapes: Vec<Shape>,
    /// geometry and its extra transform -> shape
    shape_of: HashMap<(i64, [u32; 16]), Option<usize>>,
    node_of: HashMap<i64, usize>,
    pivots: Vec<Pivot>,
    /// blend shape channel -> shapes that have it, by name
    channels: HashMap<i64, Vec<Target>>,
}

/// A shape key that a channel of the file moves.
#[derive(Clone)]
struct Target {
    shape: usize,
    key: String,
    /// at which values (percent) of the channel its shapes are complete, and which of them this is
    steps: Vec<f32>,
    step: usize,
}
impl Target {
    fn weight(&self, v: f32) -> f32 {
        let here = self.steps[self.step];
        let before = if self.step == 0 { 0.0 } else { self.steps[self.step - 1] };
        let up = if self.step > 0 && v <= before { 0.0 } else { (v - before) / (here - before) };
        match self.steps.get(self.step + 1) {
            Some(next) if v > here => ((next - v) / (next - here)).max(0.0),
            _ => up,
        }
    }
}

impl Import<'_, '_> {
    fn warn(&mut self, w: String) {
        if self.out.warnings.len() < 60 && !self.out.warnings.contains(&w) {
            self.out.warnings.push(w);
        }
    }

    /// All models, parents first.
    fn nodes(&mut self) -> Vec<Part> {
        let s = self.s;
        let is_model = |id: &i64| s.items.get(id).is_some_and(|i| i.rec.name == "Model");
        let parent_of = |id: i64| s.above.get(&id).into_iter().flatten().map(|p| p.0).find(is_model);
        let mut order: Vec<i64> = vec![];
        let mut seen: HashSet<i64> = HashSet::new();
        // MotionBuilder puts its own seven views into every file
        let view = |n: &str| n == "Camera Switcher" || ["Perspective", "Front", "Back", "Left", "Right", "Top", "Bottom"].iter().any(|v| n.strip_prefix("Producer ") == Some(v));
        let models: Vec<i64> = s.items.iter().filter(|(_, i)| i.rec.name == "Model" && !(view(&i.name) && i.sub != "Mesh")).map(|(k, _)| *k).collect();
        // roots first; whatever is left then runs in a circle and is taken as it comes
        for start in models.iter().filter(|m| parent_of(**m).is_none()).chain(&models) {
            let mut todo = vec![*start];
            while let Some(id) = todo.pop() {
                if seen.insert(id) {
                    order.push(id);
                    let kids: Vec<i64> = s.under(id, "Model").map(|c| c.0).filter(|c| parent_of(*c) == Some(id)).collect();
                    todo.extend(kids.into_iter().rev());
                }
            }
        }
        // rest places that no skin tells
        let mut bind: HashMap<i64, Mat4> = HashMap::new();
        for p in s.items.values().filter(|i| i.rec.name == "Pose" && i.sub == "BindPose") {
            for n in p.rec.all("PoseNode") {
                if let (Some(id), Ok(m)) = (n.child("Node").and_then(|n| n.int(0)), s.tree.doubles(n.child("Matrix"))) {
                    if let Ok(m) = <[f64; 16]>::try_from(m) {
                        bind.insert(id, DMat4::from_cols_array(&m).as_mat4());
                    }
                }
            }
        }
        for (k, id) in order.iter().enumerate() {
            self.node_of.insert(*id, k);
            let mut p = Pivot::of(s, s.items[id].rec);
            if s.number(s.items[id].rec, "InheritType") == Some(2.0) {
                p.unscaled = parent_of(*id).and_then(|p| self.node_of.get(&p).copied()).filter(|p| *p < k);
            }
            self.pivots.push(p);
        }
        let mut nodes: Vec<Part> = vec![];
        for (k, id) in order.iter().enumerate() {
            let item = &s.items[id];
            let parent = parent_of(*id).and_then(|p| self.node_of.get(&p).copied()).filter(|p| *p < k);
            let mut n = Part::new(&*item.name, parent, What::Group, self.pivots[k].still(&self.pivots));
            n.hidden = s.number(item.rec, "Visibility") == Some(0.0) || s.number(item.rec, "Show") == Some(0.0);
            let attribute = s.under(*id, "NodeAttribute").next();
            let kind = attribute.map_or(&*item.sub, |a| if a.1.sub.is_empty() { &*item.sub } else { &*a.1.sub });
            match (&*item.sub, kind) {
                ("LimbNode" | "Limb", _) | (_, "LimbNode" | "Limb") => {
                    n.what = What::Joint;
                    n.rest = bind.get(id).copied();
                }
                (_, "Camera") => {
                    (n.what, n.turn) = (What::Camera(attribute.map_or(Camera::default(), |a| self.camera(a.1.rec))), Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
                }
                (_, "Light") => {
                    (n.what, n.turn) = (What::Light(attribute.map_or(Light::default(), |a| self.light(a.1.rec))), Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
                }
                _ => {}
            }
            let materials: Vec<Option<String>> = s.under(*id, "Material").map(|m| m.0).collect::<Vec<_>>().into_iter().map(|m| Some(self.material(m))).collect();
            let geometry: Vec<(i64, String)> = s.under(*id, "Geometry").map(|(g, i)| (g, i.sub.clone())).collect();
            for (g, sub) in geometry {
                if sub != "Mesh" {
                    self.warn(format!("\"{}\" is a {sub} object, which is left out; turn it into a mesh before exporting", item.name));
                    continue;
                }
                if let Some(shape) = self.shape(g, *id, &materials) {
                    n.what = What::Mesh(shape);
                    if self.shapes[shape].mesh.materials != materials {
                        n.materials = materials.clone();
                    }
                    break;
                }
            }
            nodes.push(n);
        }
        // the places of joints when the meshes were bound to them
        for (id, item) in s.items.iter().filter(|(_, i)| i.sub == "Cluster") {
            let link = s.under(*id, "Model").next().and_then(|m| self.node_of.get(&m.0));
            if let (Some(n), Ok(m)) = (link, s.tree.doubles(item.rec.child("TransformLink"))) {
                if let Ok(m) = <[f64; 16]>::try_from(m) {
                    nodes[*n].rest = Some(DMat4::from_cols_array(&m).as_mat4());
                }
            }
        }
        nodes
    }

    fn camera(&self, r: &Record) -> Camera {
        let s = self.s;
        let get = |n: &str| s.number(r, n);
        let inch = 25.4;
        let mut c = Camera::default();
        let (w, h) = (get("FilmWidth").unwrap_or(0.816).max(1e-3) * inch, get("FilmHeight").unwrap_or(0.612).max(1e-3) * inch);
        (c.sensor_width, c.sensor_height) = (w as f32, h as f32);
        // 0 = width and height, 1 = horizontal, 2 = vertical angle, 3 = focal length
        let half = |a: f64| (a.clamp(0.1, 179.0).to_radians() * 0.5).tan();
        let lens = match get("ApertureMode").unwrap_or(2.0) as i64 {
            0 => get("FieldOfViewX").map(|a| w * 0.5 / half(a)),
            1 => get("FieldOfView").map(|a| w * 0.5 / half(a)),
            2 => get("FieldOfView").map(|a| h * 0.5 / half(a)),
            _ => None,
        };
        c.lens = get("FocalLength").filter(|_| get("ApertureMode") == Some(3.0) || lens.is_none()).or(lens).unwrap_or(35.0).clamp(0.1, 10_000.0) as f32;
        c.shift_x = (get("FilmOffsetX").unwrap_or(0.0) * inch / w) as f32;
        c.shift_y = (get("FilmOffsetY").unwrap_or(0.0) * inch / w) as f32;
        let unit = 0.01;
        c.clip_start = (get("NearPlane").unwrap_or(10.0) * unit).clamp(1e-4, 1e4) as f32;
        c.clip_end = (get("FarPlane").unwrap_or(100_000.0) * unit).clamp(1.0, 1e6) as f32;
        if get("CameraProjectionType") == Some(1.0) {
            c.kind = CameraKind::Ortho;
            c.ortho_scale = (get("OrthoZoom").unwrap_or(1.0) * unit * 100.0).clamp(1e-3, 1e5) as f32;
        }
        if let Some(d) = get("FocusDistance") {
            c.dof.focus_distance = (d * unit) as f32;
        }
        c.dof.use_dof = get("UseDepthOfField").is_some_and(|v| v != 0.0);
        c
    }
    fn light(&self, r: &Record) -> Light {
        let s = self.s;
        let get = |n: &str| s.number(r, n);
        let kind = match get("LightType").unwrap_or(0.0) as i64 {
            1 => LightKind::Sun,
            2 => LightKind::Spot,
            3 => LightKind::Area,
            _ => LightKind::Point,
        };
        let mut l = Light::new(kind);
        let c = s.vector(r, "Color").unwrap_or(DVec3::ONE);
        l.color = c.as_vec3().max(Vec3::ZERO).to_array();
        // 100 is the usual strength; lamps of other programs have no watts
        let strength = (get("Intensity").unwrap_or(100.0) / 100.0) as f32;
        l.energy = strength * match kind { LightKind::Sun => 1.0, _ => 10.0 };
        l.use_shadow = get("CastShadows").is_none_or(|v| v != 0.0);
        if kind == LightKind::Spot {
            let outer = get("OuterAngle").unwrap_or(45.0).clamp(0.5, 179.0);
            let inner = get("InnerAngle").unwrap_or(outer * 0.85).clamp(0.0, outer);
            l.spot_size = (outer as f32).to_radians();
            l.spot_blend = (1.0 - inner / outer) as f32;
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_eval::{Evaluator, Quality};

    #[test]
    fn a_skinned_clip_with_a_shape_key() {
        let d = std::env::temp_dir().join(format!("genga-fbx-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("sample.fbx");
        std::fs::write(&p, include_str!("sample.fbx")).unwrap();
        let r = crate::import(&p, &ImportOptions::default()).unwrap();
        assert_eq!(r.warnings, Vec::<String>::new());
        let doc = &r.doc;
        assert_eq!((doc.scene.frame_start, doc.scene.frame_end), (1, 25));
        assert!(doc.actions.contains_key("Bend"));
        let sheet = |frame: f32| {
            let s = Evaluator::new().eval(doc, frame, Quality::Render);
            let i = s.instances.iter().find(|i| &*i.object == "Sheet").unwrap();
            i.mesh.positions.iter().map(|v| i.transform.transform_point3(*v)).collect::<Vec<_>>()
        };
        let near = |a: Vec3, b: Vec3| assert!(a.abs_diff_eq(b, 1e-4), "{a} is not {b}");
        let still = sheet(1.0);
        near(still[1], vec3(1.0, 0.0, 0.0));
        near(still[2], vec3(1.0, 0.0, 2.0));
        // the upper joint sits one metre up and turns a quarter around the file's Z; the key moves 0.5 to the front
        let bent = sheet(25.0);
        near(bent[1], vec3(1.0, 0.0, 0.0));
        near(bent[2], vec3(-1.0, -0.5, 2.0));
        near(bent[3], vec3(-1.0, 0.0, 1.0));
        // flat tangents: half way at half time, and slow at the start
        near(sheet(13.0)[3], vec3(-(0.5f32.sqrt()), 0.0, 1.0 + 0.5f32.sqrt()));
        assert!(sheet(2.0)[3].x > -0.01);
        let eye = &doc.objects["Eye"];
        near(eye.location, vec3(0.0, -5.0, 1.0));
        near(Quat::from_mat4(&eye.matrix_basis()) * Vec3::NEG_Z, Vec3::Y);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
