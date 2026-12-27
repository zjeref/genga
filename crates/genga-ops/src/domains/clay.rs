//! Clay: modelling with solids that melt into each other. The shapes stay editable; the mesh is
//! made by the CLAY modifier.

use crate::{
    domains::{degrees, hex, num, object::*, xyz},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// One lump of clay. Which size fields count depends on `shape`; nothing else is an error.
#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShapeIn {
    /// to find it again; made from the shape when missing
    name: Option<String>,
    /// sphere {size | radius}, box {size, round}, cylinder {radius, height, top, round}, cone {radius, height, round}, capsule {from, to, radius, end}, torus {radius, thick, arc}, tube {points, radius, closed, smooth}, extrude {outline, height, smooth, round}, revolve {outline, smooth, round}, plane {} (everything below its z = 0, only to cut or intersect), group {shapes}
    shape: Option<String>,
    /// "add" (default), "cut" (take away), "intersect" (keep only what is inside this too), "paint" (only colour: stripes, cheeks)
    #[schemars(with = "Option<String>")]
    op: Option<ClayOp>,
    /// metres over which it melts into what is there, shape and colour; 0 = sharp edge
    blend: Option<f32>,
    /// centre of the shape, [x, y, z]
    #[schemars(with = "Option<[f32; 3]>")]
    location: Option<Vec3>,
    /// degrees
    #[schemars(with = "Option<[f32; 3]>")]
    rotation: Option<Vec3>,
    scale: Option<Xyz>,
    color: Option<Color>,
    /// a material of its own instead of the colour: glass, chrome
    material: Option<String>,
    /// also on the other side: "x", "xy"...
    mirror: Option<String>,
    /// full size, [x, y, z] or one number
    size: Option<Xyz>,
    radius: Option<f32>,
    height: Option<f32>,
    /// radius at the top of a cylinder
    top: Option<f32>,
    /// radius of rounded edges; a revolve grows by it
    round: Option<f32>,
    #[schemars(with = "Option<[f32; 3]>")]
    from: Option<Vec3>,
    #[schemars(with = "Option<[f32; 3]>")]
    to: Option<Vec3>,
    /// radius at `to`
    end: Option<f32>,
    /// radius of a torus' tube
    thick: Option<f32>,
    /// degrees of a torus that are there (default 360)
    arc: Option<f32>,
    /// tube: [[x, y, z], ...] or [[x, y, z, radius], ...]
    points: Option<Vec<Vec<f32>>>,
    /// tube: join the ends
    closed: Option<bool>,
    /// a curve through the points instead of straight pieces (tubes: default true)
    smooth: Option<bool>,
    /// extrude: closed outline [[x, y], ...]; revolve: profile [[distance from the axis, z], ...], turned around Z
    #[schemars(with = "Option<Vec<[f32; 2]>>")]
    outline: Option<Vec<Vec2>>,
    /// group: shapes that are worked together first
    shapes: Option<Vec<Value>>,
    /// this many copies, each moved by `step` and turned by `turn` around `axis`
    count: Option<u32>,
    #[schemars(with = "Option<[f32; 3]>")]
    step: Option<Vec3>,
    /// degrees per copy: count 6, turn 60 = a ring
    turn: Option<f32>,
    /// x, y or z (default), through the model's origin
    axis: Option<String>,
    /// degrees per metre around its own Z
    twist: Option<f32>,
    /// degrees per metre along its own Z, towards X
    bend: Option<f32>,
    /// top narrower than the bottom: -0.5; wider: 0.5
    taper: Option<f32>,
    /// wall thickness; 0 = solid
    hollow: Option<f32>,
    /// metres added all around
    grow: Option<f32>,
    hide: Option<bool>,
}
impl ShapeIn {
    /// Names of the size fields that were given.
    fn sizes(&self) -> Vec<&'static str> {
        [
            ("size", self.size.is_some()), ("radius", self.radius.is_some()), ("height", self.height.is_some()), ("top", self.top.is_some()), ("round", self.round.is_some()), ("from", self.from.is_some()), ("to", self.to.is_some()),
            ("end", self.end.is_some()), ("thick", self.thick.is_some()), ("arc", self.arc.is_some()), ("points", self.points.is_some()), ("closed", self.closed.is_some()), ("smooth", self.smooth.is_some()), ("outline", self.outline.is_some()), ("shapes", self.shapes.is_some()),
        ]
        .into_iter()
        .filter(|x| x.1)
        .map(|x| x.0)
        .collect()
    }
    /// The solid this describes; what is not given comes from `old`.
    fn solid(&self, old: Option<&Solid>) -> Result<Solid> {
        let kind = self.shape.as_deref().map(|s| s.to_lowercase());
        let kind = match (&kind, old) {
            (Some(k), _) => match &**k {
                "ball" | "ellipsoid" | "egg" => "sphere",
                "cube" | "rounded_box" => "box",
                "pipe" | "curve" => "tube",
                "lathe" => "revolve",
                "ring" | "donut" => "torus",
                k => k,
            }
            .to_string(),
            (None, Some(o)) => o.name().into(),
            (None, None) => return Err(Error::invalid(format!("which \"shape\"? One of {}", all_names()))),
        };
        // a change of kind starts from that kind's defaults
        let old = old.filter(|o| o.name() == kind || kind == "cone" && o.name() == "cylinder");
        let takes: &[&str] = match &*kind {
            "sphere" => &["size", "radius"],
            "box" => &["size", "round"],
            "cylinder" => &["radius", "height", "top", "round"],
            "cone" => &["radius", "height", "top", "round"],
            "capsule" => &["from", "to", "radius", "end", "height"],
            "torus" => &["radius", "thick", "arc"],
            "tube" => &["points", "radius", "closed", "smooth"],
            "extrude" => &["outline", "height", "smooth", "round"],
            "revolve" => &["outline", "smooth", "round"],
            "plane" => &[],
            "group" => &["shapes"],
            _ => return Err(Error::not_found("clay shape", &kind, Solid::NAMES.into_iter().chain(["cone"]))),
        };
        if let Some(bad) = self.sizes().into_iter().find(|s| !takes.contains(s)) {
            return Err(Error::invalid(format!("a {kind} has no \"{bad}\"; it takes {}", if takes.is_empty() { "no sizes, only location and rotation".into() } else { takes.join(", ") })));
        }
        let outline = |old: Option<&Vec<Vec2>>| self.outline.clone().or(old.cloned()).filter(|o| o.len() > 1).ok_or_else(|| Error::invalid(format!("{kind} needs \"outline\": [[x, y], [x, y], ...]")));
        Ok(match &*kind {
            "sphere" => {
                let size = self.size.map(|s| s.0).or(self.radius.map(|r| Vec3::splat(2.0 * r)));
                Solid::Sphere { size: size.or(match old { Some(Solid::Sphere { size }) => Some(*size), _ => None }).unwrap_or(Vec3::ONE) }
            }
            "box" => {
                let (s, r) = match old { Some(Solid::Box { size, round }) => (*size, *round), _ => (Vec3::ONE, 0.0) };
                Solid::Box { size: self.size.map_or(s, |s| s.0), round: self.round.unwrap_or(r) }
            }
            "cylinder" | "cone" => {
                let (r, h, t, o) = match old { Some(Solid::Cylinder { radius, height, top, round }) => (*radius, *height, *top, *round), _ => (0.5, 1.0, (kind == "cone").then_some(0.0), 0.0) };
                Solid::Cylinder { radius: self.radius.unwrap_or(r), height: self.height.unwrap_or(h), top: self.top.or(t), round: self.round.unwrap_or(o) }
            }
            "capsule" => {
                let (f, t, r, e) = match old { Some(Solid::Capsule { from, to, radius, end }) => (*from, *to, *radius, *end), _ => (vec3(0.0, 0.0, -0.25), vec3(0.0, 0.0, 0.25), 0.25, None) };
                let radius = self.radius.unwrap_or(r);
                let (f, t) = self.height.map_or((f, t), |h| { let z = Vec3::Z * (h * 0.5 - radius).max(0.0); (-z, z) });
                Solid::Capsule { from: self.from.unwrap_or(f), to: self.to.unwrap_or(t), radius, end: self.end.or(e) }
            }
            "torus" => {
                let (r, t, a) = match old { Some(Solid::Torus { radius, thick, arc }) => (*radius, *thick, *arc), _ => (0.5, 0.1, std::f32::consts::TAU) };
                Solid::Torus { radius: self.radius.unwrap_or(r), thick: self.thick.unwrap_or(t), arc: self.arc.map_or(a, f32::to_radians) }
            }
            "tube" => {
                let (p, c, s) = match old { Some(Solid::Tube { points, closed, smooth }) => (points.clone(), *closed, *smooth), _ => (vec![], false, true) };
                let points = match &self.points {
                    None => p.into_iter().map(|q| [q[0], q[1], q[2], self.radius.unwrap_or(q[3])]).collect(),
                    Some(list) => {
                        let r = self.radius.or(p.first().map(|p| p[3])).unwrap_or(0.05);
                        list.iter().map(|q| if q.len() == 3 || q.len() == 4 { Ok([q[0], q[1], q[2], q.get(3).copied().unwrap_or(r)]) } else { Err(Error::invalid("a tube point is [x, y, z] or [x, y, z, radius]")) }).collect::<Result<Vec<_>>>()?
                    }
                };
                if points.is_empty() {
                    return Err(Error::invalid("tube needs \"points\": [[x, y, z], [x, y, z], ...]"));
                }
                Solid::Tube { points, closed: self.closed.unwrap_or(c), smooth: self.smooth.unwrap_or(s) }
            }
            "extrude" => {
                let (o, h, s, r) = match old { Some(Solid::Extrude { outline, height, smooth, round }) => (Some(outline), *height, *smooth, *round), _ => (None, 0.1, false, 0.0) };
                Solid::Extrude { outline: outline(o)?, height: self.height.unwrap_or(h), smooth: self.smooth.unwrap_or(s), round: self.round.unwrap_or(r) }
            }
            "revolve" => {
                let (o, s, r) = match old { Some(Solid::Revolve { outline, smooth, round }) => (Some(outline), *smooth, *round), _ => (None, false, 0.0) };
                Solid::Revolve { outline: outline(o)?, smooth: self.smooth.unwrap_or(s), round: self.round.unwrap_or(r) }
            }
            "plane" => Solid::Plane {},
            _ => {
                let shapes = match (&self.shapes, old) {
                    (Some(v), _) => {
                        let mut out = vec![];
                        for v in v {
                            let i: ShapeIn = serde_json::from_value(v.clone()).map_err(|e| Error::invalid(format!("shape inside the group: {e}")))?;
                            let s = i.onto(None, &names(&out))?;
                            out.push(s);
                        }
                        out
                    }
                    (None, Some(Solid::Group { shapes })) => shapes.clone(),
                    _ => return Err(Error::invalid("group needs \"shapes\": [{\"shape\": ...}, ...]")),
                };
                Solid::Group { shapes }
            }
        })
    }
    /// `old` with the given fields changed, or a new shape.
    fn onto(&self, old: Option<&ClayShape>, taken: &[String]) -> Result<ClayShape> {
        let mut c = old.cloned().unwrap_or_default();
        if old.is_none() || self.shape.is_some() || !self.sizes().is_empty() {
            c.solid = self.solid(old.map(|o| &o.solid))?;
        }
        if old.is_none() {
            let base = self.name.clone().unwrap_or_else(|| { let n = self.shape.as_deref().unwrap_or("shape"); n[..1].to_uppercase() + &n[1..] });
            c.name = unique_name(&base, |n| taken.iter().any(|t| t == n));
        }
        c.op = self.op.unwrap_or(c.op);
        c.blend = self.blend.unwrap_or(c.blend).max(0.0);
        c.location = self.location.unwrap_or(c.location);
        c.rotation = self.rotation.map_or(c.rotation, |r| r.map(f32::to_radians));
        c.scale = self.scale.map_or(c.scale, |s| s.0);
        c.color = self.color.map(|c| c.rgb()).or(c.color);
        c.material = self.material.clone().or(c.material);
        if let Some(m) = &self.mirror {
            let m = m.to_lowercase();
            if let Some(bad) = m.chars().find(|c| !"xyz".contains(*c)) {
                return Err(Error::invalid(format!("mirror is \"x\", \"y\", \"z\" or several like \"xy\"; not \"{bad}\"")));
            }
            c.mirror = ['x', 'y', 'z'].map(|a| m.contains(a));
        }
        c.count = self.count.unwrap_or(c.count).max(1);
        if c.count > 4096 {
            return Err(Error::invalid("count can be at most 4096"));
        }
        c.step = self.step.unwrap_or(c.step);
        c.turn = self.turn.map_or(c.turn, f32::to_radians);
        c.axis = match self.axis.as_deref().map(|a| a.to_lowercase()).as_deref() {
            None => c.axis,
            Some("x") => Axis::X,
            Some("y") => Axis::Y,
            Some("z") => Axis::Z,
            Some(a) => return Err(Error::invalid(format!("axis is x, y or z, not \"{a}\""))),
        };
        c.twist = self.twist.map_or(c.twist, f32::to_radians);
        c.bend = self.bend.map_or(c.bend, f32::to_radians);
        c.taper = self.taper.unwrap_or(c.taper).max(-0.95);
        c.hollow = self.hollow.unwrap_or(c.hollow).max(0.0);
        c.grow = self.grow.unwrap_or(c.grow);
        c.hide = self.hide.unwrap_or(c.hide);
        if matches!(c.solid, Solid::Plane {}) && c.op == ClayOp::Add {
            return Err(Error::invalid(format!("\"{}\": a plane has no end, so it can only \"cut\" or \"intersect\"; use a box for a flat slab", c.name)));
        }
        Ok(c)
    }
}
fn all_names() -> String {
    Solid::NAMES.into_iter().chain(["cone"]).collect::<Vec<_>>().join(", ")
}
fn names(v: &[ClayShape]) -> Vec<String> {
    let mut out = vec![];
    for s in v {
        out.push(s.name.clone());
        if let Solid::Group { shapes } = &s.solid {
            out.extend(names(shapes));
        }
    }
    out
}
fn find<'a>(v: &'a mut Vec<ClayShape>, name: &str) -> Option<(&'a mut Vec<ClayShape>, usize)> {
    if let Some(i) = v.iter().position(|s| s.name == name) {
        return Some((v, i));
    }
    v.iter_mut().find_map(|s| if let Solid::Group { shapes } = &mut s.solid { find(shapes, name) } else { None })
}

/// One shape or several.
#[derive(Deserialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
enum Shapes {
    Many(Vec<Value>),
    One(serde_json::Map<String, Value>),
}
impl JsonSchema for Shapes {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Shapes".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let one = g.subschema_for::<ShapeIn>();
        schemars::json_schema!({ "type": ["array", "object"], "items": one, "description": "a list of shapes, or one" })
    }
}
impl Shapes {
    fn read(self) -> Result<Vec<ShapeIn>> {
        let v = match self {
            Shapes::Many(v) => v,
            Shapes::One(m) => vec![Value::Object(m)],
        };
        v.into_iter().enumerate().map(|(i, v)| {
            let n = v["name"].as_str().map_or(format!("shape {}", i + 1), |n| format!("shape \"{n}\""));
            serde_json::from_value(v).map_err(|e| Error::invalid(format!("{n}: {e}")))
        }).collect()
    }
}

/// The clay modifier of an object.
fn settings<'a>(s: &'a mut Session, object: &str) -> Result<&'a mut ClaySettings> {
    let o = s.doc.object_mut(object)?;
    o.modifiers.iter_mut().find_map(|m| if let ModifierKind::Clay(c) = &mut m.kind { Some(c) } else { None }).ok_or_else(|| Error::invalid(format!("\"{object}\" is not a clay model; make one with clay.add")))
}
fn put_in(c: &mut ClaySettings, new: Vec<ShapeIn>, before: Option<&str>) -> Result<Vec<String>> {
    let mut at = match before {
        None => c.shapes.len(),
        Some(b) => c.shapes.iter().position(|s| s.name == b).ok_or_else(|| Error::not_found("shape", b, c.shapes.iter().map(|s| &*s.name)))?,
    };
    let mut made = vec![];
    for (i, n) in new.into_iter().enumerate() {
        let what = n.name.clone().unwrap_or(format!("{}", i + 1));
        let shape = n.onto(None, &names(&c.shapes)).map_err(|e| Error::invalid(format!("shape {what}: {e}")))?;
        made.push(shape.name.clone());
        c.shapes.insert(at, shape);
        at += 1;
    }
    if names(&c.shapes).len() > 2000 {
        return Err(Error::invalid("more than 2000 shapes; use `count` for copies, or several clay objects"));
    }
    Ok(made)
}
fn check_materials(s: &Session, c: &ClaySettings) -> Result<()> {
    c.materials().iter().try_for_each(|m| s.doc.material(m).map(drop))
}
/// What to tell after a change: size of the result, and anything that went wrong.
fn report(s: &mut Session, object: &str) -> Result<Value> {
    let e = s.eval();
    let m = e.objects.get(object).and_then(|o| o.mesh.clone());
    let faces = m.as_ref().map_or(0, |m| m.face_count());
    let c = settings(s, object)?.clone();
    if faces == 0 && !c.shapes.is_empty() {
        s.note("nothing is left of this clay: the cuts remove everything, or all sizes are zero");
    }
    let b = m.map_or(Aabb::EMPTY, |m| m.bounds());
    Ok(json!({ "object": object, "shapes": c.shapes.len(), "faces": faces, "size": if b.is_empty() { Value::Null } else { xyz(b.size()) } }))
}

/// Model with solids that melt into each other, like clay: a figure, a mug, a car from a few dozen shapes. Always one clean closed surface, however much is cut and joined; every shape stays editable (clay.set).
///
/// Shapes are worked in from first to last: `{"shapes": [{"shape": "sphere", "size": [1, 0.8, 1], "color": "tan"}, {"shape": "capsule", "from": [0.3, 0, 0.3], "to": [0.5, 0, 0.9], "radius": 0.12, "end": 0.03, "blend": 0.1, "mirror": "x"}]}`. `blend` is the radius of the soft transition; 0 gives a sharp edge. A cut only affects shapes before it, so put eyes and buttons after the cuts. All numbers in metres and degrees, relative to the object. With `object`, adds to an existing model.
#[derive(Deserialize, JsonSchema)]
struct Add {
    /// add to this clay model instead of making a new one
    object: Option<String>,
    shapes: Shapes,
    /// with `object`: work the new shapes in before this one
    before: Option<String>,
    #[serde(flatten)]
    place: Placement,
    /// for the whole model instead of the default clay material, which shows the colours of the shapes
    material: Option<String>,
    /// 0..1, 0.5 by default
    roughness: Option<f32>,
    /// 1 = normal, 2 = twice as fine
    detail: Option<f32>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let new = p.shapes.read()?;
    if new.is_empty() {
        return Err(Error::invalid("\"shapes\" is empty"));
    }
    let (name, made) = match &p.object {
        Some(o) => {
            let c = settings(s, o)?;
            let made = put_in(c, new, p.before.as_deref())?;
            c.detail = p.detail.unwrap_or(c.detail);
            (o.clone(), made)
        }
        None => {
            let mut c = ClaySettings { detail: p.detail.unwrap_or(1.0), ..Default::default() };
            let made = put_in(&mut c, new, None)?;
            let base = p.place.name.clone().unwrap_or("Clay".into());
            let material = match &p.material {
                Some(m) => s.doc.material(m).map(|_| m.clone())?,
                None => clay_material(s, p.roughness.unwrap_or(0.5))?,
            };
            let mesh = s.doc.add_mesh(&base, Mesh { materials: vec![Some(material)], ..Default::default() });
            let n = place_new(s, ObjectData::Mesh(mesh), &base, &p.place)?;
            s.doc.object_mut(&n)?.modifiers.push(Modifier::new(ModifierKind::Clay(c)));
            (n, made)
        }
    };
    let c = settings(s, &name)?.clone();
    check_materials(s, &c)?;
    let mut v = report(s, &name)?;
    v["added"] = json!(made);
    Ok(v)
}
/// A material that shows the colours of the shapes; shared by models with the same roughness.
fn clay_material(s: &mut Session, roughness: f32) -> Result<String> {
    let mut m = Material::simple([0.8; 3], 0.0, roughness.clamp(0.0, 1.0));
    let t = &mut m.node_tree;
    let c = t.add(Node::new("ShaderNodeVertexColor")?.at(-200.0, 300.0));
    t.link(&c, "Color", "Principled BSDF", "Base Color")?;
    if let Some((n, _)) = s.doc.materials.iter().find(|(n, x)| n.starts_with("Clay") && ***x == m) {
        return Ok(n.clone());
    }
    Ok(s.doc.add_material("Clay", m))
}

/// Change shapes of a clay model: only the fields that are given. `{"shapes": {"name": "Ear", "blend": 0.1}}` or a list of them.
#[derive(Deserialize, JsonSchema)]
struct Set {
    object: Option<String>,
    /// each with the `name` of an existing shape and what to change (see clay.add)
    shapes: Option<Shapes>,
    /// 1 = normal, 2 = twice as fine
    detail: Option<f32>,
    /// how much finer the final render is than the viewport (default 2)
    render_detail: Option<f32>,
    /// big polygons where it is flat (default true); false = the same size everywhere
    adaptive: Option<bool>,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let c = settings(s, &n)?;
    for i in p.shapes.map(|s| s.read()).transpose()?.unwrap_or_default() {
        let all = names(&c.shapes);
        let Some(name) = &i.name else { return Err(Error::invalid(format!("which shape? Give its \"name\". There are: {}", all.join(", ")))) };
        let (list, at) = find(&mut c.shapes, name).ok_or_else(|| Error::not_found("shape", name, all.iter().map(|s| &**s)))?;
        list[at] = i.onto(Some(&list[at]), &[]).map_err(|e| Error::invalid(format!("shape \"{name}\": {e}")))?;
    }
    for (new, old, range) in [(p.detail, &mut c.detail, 0.05..16.0), (p.render_detail, &mut c.render_detail, 0.1..8.0)] {
        if let Some(v) = new {
            if !range.contains(&v) {
                return Err(Error::invalid(format!("detail is {} to {}, 1 is normal", range.start, range.end)));
            }
            *old = v;
        }
    }
    c.adaptive = p.adaptive.unwrap_or(c.adaptive);
    let c = c.clone();
    check_materials(s, &c)?;
    report(s, &n)
}

/// Take shapes out of a clay model.
#[derive(Deserialize, JsonSchema)]
struct Remove {
    object: Option<String>,
    /// names of shapes
    shapes: Names,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let c = settings(s, &n)?;
    for w in p.shapes.list() {
        let all = names(&c.shapes);
        let hits: Vec<String> = all.iter().filter(|a| matches(w, a)).cloned().collect();
        if hits.is_empty() {
            return Err(Error::not_found("shape", w, all.iter().map(|s| &**s)));
        }
        for h in hits {
            if let Some((list, at)) = find(&mut c.shapes, &h) {
                list.remove(at);
            }
        }
    }
    report(s, &n)
}

/// Work a shape in earlier or later. Order matters: a cut only affects what comes before it.
#[derive(Deserialize, JsonSchema)]
struct Order {
    object: Option<String>,
    shape: String,
    /// put it right before this shape; without it: last
    before: Option<String>,
}
fn order(s: &mut Session, p: Order) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let c = settings(s, &n)?;
    let at = |c: &ClaySettings, x: &str| c.shapes.iter().position(|s| s.name == x).ok_or_else(|| Error::not_found("shape", x, c.shapes.iter().map(|s| &*s.name)));
    let i = at(c, &p.shape)?;
    let shape = c.shapes.remove(i);
    let to = match &p.before {
        Some(b) => at(c, b)?,
        None => c.shapes.len(),
    };
    c.shapes.insert(to, shape);
    Ok(json!({ "order": c.shapes.iter().map(|s| &s.name).collect::<Vec<_>>() }))
}

/// The shapes of a clay model with their settings, as clay.add takes them.
#[derive(Deserialize, JsonSchema)]
struct Info {
    object: Option<String>,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let c = settings(s, &n)?.clone();
    let mut v = report(s, &n)?;
    v["detail"] = num(c.detail);
    v["shapes"] = Value::Array(c.shapes.iter().map(describe).collect());
    Ok(v)
}
/// A shape in the form operators take.
pub(crate) fn describe(c: &ClayShape) -> Value {
    let mut v = json!({ "name": c.name, "shape": c.solid.name() });
    let mut put = |k: &str, x: Value| { v[k] = x; };
    match &c.solid {
        Solid::Sphere { size } => put("size", xyz(*size)),
        Solid::Box { size, round } => { put("size", xyz(*size)); if *round > 0.0 { put("round", num(*round)); } }
        Solid::Cylinder { radius, height, top, round } => { put("radius", num(*radius)); put("height", num(*height)); if let Some(t) = top { put("top", num(*t)); } if *round > 0.0 { put("round", num(*round)); } }
        Solid::Capsule { from, to, radius, end } => { put("from", xyz(*from)); put("to", xyz(*to)); put("radius", num(*radius)); if let Some(t) = end { put("end", num(*t)); } }
        Solid::Torus { radius, thick, arc } => { put("radius", num(*radius)); put("thick", num(*thick)); if *arc < 6.283 { put("arc", num(arc.to_degrees())); } }
        Solid::Tube { points, closed, smooth } => { put("points", json!(points.iter().map(|p| p.map(num)).collect::<Vec<_>>())); if *closed { put("closed", json!(true)); } if !smooth { put("smooth", json!(false)); } }
        Solid::Extrude { outline, height, smooth, round } => { put("outline", json!(outline.iter().map(|p| [num(p.x), num(p.y)]).collect::<Vec<_>>())); put("height", num(*height)); if *smooth { put("smooth", json!(true)); } if *round > 0.0 { put("round", num(*round)); } }
        Solid::Revolve { outline, smooth, round } => { put("outline", json!(outline.iter().map(|p| [num(p.x), num(p.y)]).collect::<Vec<_>>())); if *smooth { put("smooth", json!(true)); } if *round > 0.0 { put("round", num(*round)); } }
        Solid::Plane {} => {}
        Solid::Group { shapes } => put("shapes", Value::Array(shapes.iter().map(describe).collect())),
    }
    let d = ClayShape::default();
    if c.op != d.op { put("op", json!(c.op)); }
    if c.blend != 0.0 { put("blend", num(c.blend)); }
    if c.location != d.location { put("location", xyz(c.location)); }
    if c.rotation != d.rotation { put("rotation", degrees(c.rotation)); }
    if c.scale != d.scale { put("scale", xyz(c.scale)); }
    if let Some(x) = c.color { put("color", json!(hex(x))); }
    if let Some(m) = &c.material { put("material", json!(m)); }
    if c.mirror != d.mirror { put("mirror", json!(["x", "y", "z"].iter().zip(c.mirror).filter(|m| m.1).map(|m| *m.0).collect::<String>())); }
    if c.count > 1 {
        put("count", json!(c.count));
        if c.step != Vec3::ZERO { put("step", xyz(c.step)); }
        if c.turn != 0.0 { put("turn", num(c.turn.to_degrees())); }
        if c.axis != Axis::Z { put("axis", json!(if c.axis == Axis::X { "x" } else { "y" })); }
    }
    for (k, x) in [("twist", c.twist.to_degrees()), ("bend", c.bend.to_degrees()), ("taper", c.taper), ("hollow", c.hollow), ("grow", c.grow)] {
        if x != 0.0 { put(k, num(x)); }
    }
    if c.hide { put("hide", json!(true)); }
    v
}

/// Turn clay into a plain mesh with evenly sized quads, for sculpting, UVs or a game. The clay shapes are gone afterwards (undo or a version brings them back).
#[derive(Deserialize, JsonSchema)]
struct ToMesh {
    objects: Option<Names>,
    /// about this many faces (default 5000)
    faces: Option<usize>,
    /// keep the clay and make the mesh a new object next to it
    #[serde(default)]
    keep: bool,
}
fn to_mesh(s: &mut Session, p: ToMesh) -> Result<Value> {
    let mut out = vec![];
    let faces = p.faces.unwrap_or(5000);
    if !(20..=4_000_000).contains(&faces) {
        return Err(Error::invalid("faces is 20 to 4000000"));
    }
    let targets = s.targets(p.objects.as_ref())?;
    for (i, n) in targets.iter().enumerate() {
        s.progress(i as f32 / targets.len() as f32, "making meshes")?;
        let c = settings(s, n)?.clone();
        let slots = s.doc.mesh_of(n)?.materials.clone();
        let m = genga_geo::clay::even_quads(&c, faces, &slots);
        let made = m.face_count();
        let target = if p.keep { s.doc.duplicate(std::slice::from_ref(n), false, 1)?[0][n].clone() } else { n.clone() };
        s.doc.object_mut(&target)?.modifiers.retain(|m| !matches!(m.kind, ModifierKind::Clay(_)));
        *s.doc.mesh_of_mut(&target)? = m;
        out.push(json!({ "object": target, "faces": made }));
    }
    Ok(json!({ "meshes": out }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("clay.add", add);
    r.op("clay.set", set);
    r.op("clay.remove", remove);
    r.op("clay.order", order);
    r.op("clay.info", info).read_only();
    r.op("clay.to_mesh", to_mesh);
}
