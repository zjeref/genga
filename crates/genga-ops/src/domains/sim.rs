//! Physics: rigid bodies, cloth, particles, force fields, spring bones, baking to keyframes.

use crate::{
    domains::{file::select, material, num, xyz},
    *,
};
use genga_core::*;
use genga_sim::{BodyInput, best_shape, check_bodies, is_closed, solid_volume};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::sync::Arc;

type Map = serde_json::Map<String, Value>;

/// `now` with some of its settings replaced; unknown names are an error that lists the known ones.
fn changed<T: Serialize + DeserializeOwned>(now: &T, new: &Map, what: &str) -> Result<T> {
    let mut v = serde_json::to_value(now)?;
    let o = v.as_object_mut().unwrap();
    for (k, x) in new {
        let Some(old) = o.get(k) else { return Err(Error::not_found(what, k, o.keys().map(|k| &**k))) };
        // types like "FACE" are also understood in small letters
        let shout = old.as_str().is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_uppercase() || c == '_'));
        let x = match x {
            Value::String(s) if shout => json!(s.to_uppercase()),
            Value::Number(n) if old.is_u64() && n.as_f64().is_some_and(|f| f.fract() == 0.0 && f >= 0.0) => json!(n.as_f64().unwrap() as u64),
            _ => x.clone(),
        };
        o.insert(k.clone(), x);
    }
    serde_json::from_value(v).map_err(|e| Error::invalid(format!("{what}: {e}")))
}
fn body_shape(s: &mut Session, n: &str) -> Option<(Arc<RenderMesh>, Affine3A)> {
    let e = s.eval();
    let o = e.objects.get(n)?;
    Some((o.render_mesh.clone().filter(|m| m.tri_count() > 0)?, o.matrix_world))
}
/// The targets that have a surface; an error that helps when one has none.
fn solids(s: &mut Session, names: Option<&Names>, what: &str) -> Result<Vec<String>> {
    let list = s.targets(names)?;
    for n in &list {
        if body_shape(s, n).is_none() {
            let below: Vec<String> = s.doc.with_descendants(n).into_iter().filter(|c| c != n).collect();
            let parts: Vec<String> = below.into_iter().filter(|c| body_shape(s, c).is_some()).collect();
            return Err(Error::invalid(if parts.is_empty() {
                format!("\"{n}\" has no surface, so it cannot be {what}")
            } else {
                format!("\"{n}\" has no surface of its own, only its children have: use them ({}), or make one object of them first with object.join", some(&parts))
            }));
        }
    }
    Ok(list)
}
/// `"A", "B", "C" and 5 more`
fn some(names: &[String]) -> String {
    let mut t = names.iter().take(3).map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
    if names.len() > 3 {
        t += &format!(" and {} more", names.len() - 3);
    }
    t
}

// ---------------------------------------------------------------- rigid bodies

/// word, kg/m^3, friction, bounce
const STUFF: &[(&str, f32, f32, f32)] = &[
    ("wood", 600.0, 0.5, 0.15), ("steel", 7850.0, 0.4, 0.2), ("iron", 7870.0, 0.45, 0.15), ("metal", 7800.0, 0.4, 0.2), ("aluminium", 2700.0, 0.4, 0.2),
    ("copper", 8960.0, 0.4, 0.15), ("gold", 19300.0, 0.4, 0.1), ("lead", 11340.0, 0.45, 0.05), ("stone", 2600.0, 0.65, 0.1), ("concrete", 2400.0, 0.7, 0.05),
    ("brick", 1900.0, 0.7, 0.05), ("glass", 2500.0, 0.35, 0.2), ("ceramic", 2300.0, 0.4, 0.15), ("ice", 917.0, 0.04, 0.05), ("snow", 300.0, 0.3, 0.0),
    ("rubber", 1100.0, 0.9, 0.75), ("plastic", 950.0, 0.35, 0.35), ("cardboard", 90.0, 0.5, 0.05), ("paper", 700.0, 0.45, 0.0), ("foam", 40.0, 0.6, 0.3),
    ("cork", 240.0, 0.6, 0.4), ("leather", 860.0, 0.6, 0.1), ("bone", 1900.0, 0.4, 0.2), ("flesh", 1000.0, 0.6, 0.05), ("fruit", 900.0, 0.5, 0.15),
    ("soil", 1500.0, 0.7, 0.0), ("water", 1000.0, 0.1, 0.0), ("balloon", 3.0, 0.5, 0.5),
];

#[derive(Default, Deserialize, JsonSchema)]
struct BodyParams {
    /// "active" (falls and moves by physics) or "passive" (floor, walls, ramps; may be animated and then pushes others). Default: active
    #[serde(rename = "type")]
    ty: Option<String>,
    /// "box", "sphere", "capsule", "cylinder", "cone", "hull" (wraps the shape like foil) or "mesh" (exact, holes included). Default: what suits the object
    shape: Option<String>,
    /// kg. Default: volume times the density of `material`
    mass: Option<f32>,
    /// what it is made of; sets mass, friction and bounce: wood, steel, stone, concrete, glass, ice, rubber, plastic, cardboard, foam, balloon...
    material: Option<String>,
    /// 0 = ice, 0.5 = wood, 1 = rubber
    friction: Option<f32>,
    /// 0 = falls dead, 1 = jumps back to the same height; of two things that meet the larger value counts
    bounce: Option<f32>,
    /// start velocity in m/s, world axes: throw it
    velocity: Option<Xyz>,
    /// start spin in degrees per second around the world axes
    spin: Option<Xyz>,
    /// true = follow its animation instead of physics. Key it (`rigid_body.kinematic`) to let go of a carried thing
    kinematic: Option<bool>,
    /// share of the speed lost per second, 0..1; 0.04 is air
    linear_damping: Option<f32>,
    /// share of the spin lost per second, 0..1
    angular_damping: Option<f32>,
}
/// Make objects solid: they fall, roll, stack and knock each other over. Floors and walls need `"type": "passive"`.
///
/// Physics starts at the first frame of the scene from where the objects stand; `velocity` throws them. Mass comes from the size and `material`. Example, a tower on a floor: `{"objects": "Floor", "type": "passive"}`, then `{"objects": "Brick*", "material": "brick"}`. Objects that already have a body get the new settings.
#[derive(Deserialize, JsonSchema)]
struct RigidAdd {
    /// default: the selection
    objects: Option<Names>,
    #[serde(flatten)]
    body: BodyParams,
}
fn parse_shape(t: &str) -> Result<CollisionShape> {
    Ok(match t.to_lowercase().replace([' ', '-'], "_").as_str() {
        "box" | "cube" => CollisionShape::Box,
        "sphere" | "ball" => CollisionShape::Sphere,
        "capsule" => CollisionShape::Capsule,
        "cylinder" => CollisionShape::Cylinder,
        "cone" => CollisionShape::Cone,
        "hull" | "convex_hull" | "convex" => CollisionShape::ConvexHull,
        "mesh" | "exact" => CollisionShape::Mesh,
        _ => return Err(Error::not_found("shape", t, ["box", "sphere", "capsule", "cylinder", "cone", "hull", "mesh"])),
    })
}
fn parse_body_type(t: &str) -> Result<RigidBodyKind> {
    match t.to_lowercase().as_str() {
        "active" | "dynamic" => Ok(RigidBodyKind::Active),
        "passive" | "static" => Ok(RigidBodyKind::Passive),
        _ => Err(Error::not_found("type", t, ["active", "passive"])),
    }
}
pub(super) fn stuff(name: &str) -> Result<&'static (&'static str, f32, f32, f32)> {
    let n = name.to_lowercase();
    STUFF.iter().find(|m| m.0 == n || (n == "aluminum" && m.0 == "aluminium") || (n == "rock" && m.0 == "stone")).ok_or_else(|| Error::not_found("material", name, STUFF.iter().map(|m| m.0)))
}
impl BodyParams {
    fn apply(&self, b: &mut RigidBody, mesh: &RenderMesh, m: &Affine3A, new: bool) -> Result<()> {
        let kind = self.ty.as_deref().map(parse_body_type).transpose()?;
        let made_of = self.material.as_deref().map(stuff).transpose()?;
        let other_kind = kind.is_some_and(|k| k != b.kind);
        b.kind = kind.unwrap_or(b.kind);
        if let Some(t) = &self.shape {
            b.collision_shape = parse_shape(t)?;
        } else if new || other_kind {
            b.collision_shape = best_shape(mesh, m, b.kind == RigidBodyKind::Active);
        }
        if let Some((_, _, friction, bounce)) = made_of {
            (b.friction, b.restitution) = (*friction, *bounce);
        }
        if let Some(kg) = self.mass {
            if !(kg > 0.0) || !kg.is_finite() {
                return Err(Error::invalid(format!("mass must be more than 0 kg, got {kg}")));
            }
            b.mass = kg;
        } else if new || made_of.is_some() {
            b.mass = (solid_volume(mesh, m) * made_of.map_or(600.0, |x| x.1)).clamp(1e-4, 1e7);
        }
        let share = |name: &str, v: Option<f32>, to: &mut f32, most: f32| match v {
            Some(v) if !(0.0..=most).contains(&v) => Err(Error::invalid(format!("{name} goes from 0 to {most}, got {v}"))),
            Some(v) => Ok(*to = v),
            None => Ok(()),
        };
        share("friction", self.friction, &mut b.friction, 10.0)?;
        share("bounce", self.bounce, &mut b.restitution, 1.0)?;
        share("linear_damping", self.linear_damping, &mut b.linear_damping, 1.0)?;
        share("angular_damping", self.angular_damping, &mut b.angular_damping, 1.0)?;
        b.kinematic = self.kinematic.unwrap_or(b.kinematic);
        b.initial_velocity = self.velocity.map_or(b.initial_velocity, |v| v.0);
        b.initial_angular_velocity = self.spin.map_or(b.initial_angular_velocity, |v| v.0.map(f32::to_radians));
        Ok(())
    }
}
fn shape_word(c: CollisionShape) -> &'static str {
    match c {
        CollisionShape::Box => "box",
        CollisionShape::Sphere => "sphere",
        CollisionShape::Capsule => "capsule",
        CollisionShape::Cylinder => "cylinder",
        CollisionShape::Cone => "cone",
        CollisionShape::ConvexHull => "hull",
        CollisionShape::Mesh => "mesh",
    }
}
fn body_info(n: &str, b: &RigidBody) -> Value {
    let mut v = json!({ "object": n, "type": if b.kind == RigidBodyKind::Active { "active" } else { "passive" }, "shape": shape_word(b.collision_shape) });
    if b.kind == RigidBodyKind::Active {
        v["mass"] = num(b.mass);
    }
    if b.kinematic {
        v["kinematic"] = json!(true);
    }
    if !b.enabled {
        v["enabled"] = json!(false);
    }
    v
}
/// Up to 20 entries, then only how many more there are.
fn listed(list: Vec<Value>) -> Value {
    let n = list.len();
    if n <= 20 {
        return Value::Array(list);
    }
    let mut l: Vec<Value> = list.into_iter().take(20).collect();
    l.push(json!(format!("and {} more", n - 20)));
    Value::Array(l)
}
/// All bodies as physics sees them at the first frame.
fn bodies(s: &mut Session) -> Vec<BodyInput> {
    let e = s.eval_at(s.doc.scene.frame_start as f32);
    s.doc
        .objects
        .iter()
        .filter_map(|(n, o)| {
            let b = o.rigid_body.as_ref().filter(|b| b.enabled)?;
            let x = e.objects.get(n)?;
            Some(BodyInput { object: n.as_str().into(), settings: b.clone(), mesh: x.render_mesh.clone()?, transform: x.matrix_world })
        })
        .collect()
}
fn is_collider(o: &Object) -> bool {
    o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Collision { .. })) || o.rigid_body.as_ref().is_some_and(|b| b.enabled && b.kind == RigidBodyKind::Passive)
}
/// Something big and solid-looking under these objects that does not take part in physics yet.
fn ground(s: &mut Session, names: &[String]) -> Option<String> {
    let mut b = Aabb::EMPTY;
    for n in names {
        b = b.union(&s.bounds(n).ok()?);
    }
    let e = s.eval();
    let mut best: Option<(f32, String)> = None;
    for (n, o) in &s.doc.objects {
        let (Some(x), false) = (e.objects.get(n), names.contains(n) || is_collider(o)) else { continue };
        let Some(m) = x.render_mesh.as_ref().filter(|m| x.visible && m.tri_count() > 0) else { continue };
        let c = m.bounds.transformed(&x.matrix_world);
        let over = |a: usize| c.max[a].min(b.max[a]) - c.min[a].max(b.min[a]) >= 0.0;
        let size = c.size();
        if over(0) && over(1) && c.min.z < b.center().z && best.as_ref().is_none_or(|x| size.x * size.y > x.0) {
            best = Some((size.x * size.y, n.clone()));
        }
    }
    best.map(|b| b.1)
}
fn rigid_add(s: &mut Session, p: RigidAdd) -> Result<Value> {
    let names = solids(s, p.objects.as_ref(), "a rigid body")?;
    let mut out = vec![];
    for n in &names {
        let (mesh, m) = body_shape(s, n).unwrap();
        let old = s.doc.object(n)?.rigid_body.clone();
        let new = old.is_none();
        let mut b = old.unwrap_or_default();
        p.body.apply(&mut b, &mesh, &m, new)?;
        out.push(body_info(n, &b));
        s.doc.object_mut(n)?.rigid_body = Some(b);
    }
    body_notes(s, &names);
    Ok(json!({ "bodies": listed(out) }))
}
/// What would spoil the first run.
fn body_notes(s: &mut Session, names: &[String]) {
    let active: Vec<String> = names.iter().filter(|n| s.doc.objects[*n].rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Active)).cloned().collect();
    if active.is_empty() {
        return;
    }
    if !s.doc.objects.values().any(|o| o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Passive && b.enabled)) {
        let hint = match ground(s, &active) {
            Some(g) => format!("nothing stops the fall yet: rigidbody.add {{\"objects\": \"{g}\", \"type\": \"passive\"}}"),
            None => "nothing stops the fall yet: add a floor and make it passive with rigidbody.add {\"type\": \"passive\"}".into(),
        };
        s.note(hint);
    }
    if s.doc.objects.values().filter(|o| o.rigid_body.is_some()).count() <= 3000 {
        for w in check_bodies(&bodies(s)).into_iter().take(4) {
            s.note(w);
        }
    }
    let moving: Vec<String> = active.into_iter().filter(|n| {
        let o = &s.doc.objects[n];
        !o.rigid_body.as_ref().unwrap().kinematic && has_keys(&s.doc, o, &["location", "rotation"])
    }).collect();
    if !moving.is_empty() {
        s.note(format!("{} already moves by keyframes; physics takes over from the first frame on. Set \"kinematic\" and key it off where the thing is let go", some(&moving)));
    }
}
fn has_keys(d: &Doc, o: &Object, paths: &[&str]) -> bool {
    let a = o.animation.action.as_ref().and_then(|a| d.actions.get(a));
    a.is_some_and(|a| a.fcurves.iter().any(|c| paths.iter().any(|p| c.data_path.starts_with(p)))) || o.animation.drivers.iter().any(|c| paths.iter().any(|p| c.data_path.starts_with(p)))
}

/// Change settings of rigid bodies; what is not given stays as it is.
///
/// `"material": "steel"` sets mass, friction and bounce again. `"enabled": false` takes the body out of physics without losing its settings.
#[derive(Deserialize, JsonSchema)]
struct RigidSet {
    /// default: the selection
    objects: Option<Names>,
    #[serde(flatten)]
    body: BodyParams,
    enabled: Option<bool>,
}
fn rigid_set(s: &mut Session, p: RigidSet) -> Result<Value> {
    let names = solids(s, p.objects.as_ref(), "a rigid body")?;
    if let Some(n) = names.iter().find(|n| s.doc.objects[*n].rigid_body.is_none()) {
        return Err(Error::invalid(format!("\"{n}\" has no rigid body; make one with rigidbody.add")));
    }
    let mut out = vec![];
    for n in &names {
        let (mesh, m) = body_shape(s, n).unwrap();
        let b = s.doc.object_mut(n)?.rigid_body.as_mut().unwrap();
        p.body.apply(b, &mesh, &m, false)?;
        b.enabled = p.enabled.unwrap_or(b.enabled);
        out.push(body_info(n, b));
    }
    Ok(json!({ "bodies": listed(out) }))
}

/// Take objects out of physics: they stay where their location says.
#[derive(Deserialize, JsonSchema)]
struct RigidRemove {
    /// default: the selection
    objects: Option<Names>,
}
fn rigid_remove(s: &mut Session, p: RigidRemove) -> Result<Value> {
    let names: Vec<String> = s.targets(p.objects.as_ref())?.into_iter().filter(|n| s.doc.objects[n].rigid_body.is_some()).collect();
    for n in &names {
        s.doc.object_mut(n)?.rigid_body = None;
    }
    if names.is_empty() {
        s.note("none of these objects has a rigid body");
    }
    Ok(json!({ "removed": names }))
}

// ---------------------------------------------------------------- cloth

/// name, kg/m^2, stretch, bending, damping, pressure, pinned side, collides with itself
const CLOTHS: &[(&str, f32, f32, f32, f32, f32, &str, bool)] = &[
    ("cotton", 0.3, 15.0, 0.5, 5.0, 0.0, "", false),
    ("silk", 0.15, 5.0, 0.05, 2.0, 0.0, "", false),
    ("denim", 0.5, 40.0, 10.0, 10.0, 0.0, "", false),
    ("leather", 0.9, 80.0, 60.0, 25.0, 0.0, "", false),
    ("rubber", 2.0, 1.5, 25.0, 5.0, 0.0, "", false),
    ("flag", 0.12, 15.0, 4.0, 3.0, 0.0, "left", false),
    ("curtain", 0.35, 20.0, 1.0, 5.0, 0.0, "top", false),
    ("cape", 0.35, 20.0, 2.0, 5.0, 0.0, "top", true),
    ("skirt", 0.3, 20.0, 1.5, 5.0, 0.0, "top", true),
    ("balloon", 0.1, 30.0, 0.5, 5.0, 5.0, "", false),
];
const SIDES: &[&str] = &["top", "bottom", "left", "right", "front", "back", "corners", "top_corners", "border", "none"];

/// Which vertices stay put: one of the sides, a vertex group, or vertex numbers.
#[derive(Clone, Deserialize)]
#[serde(untagged, expecting = "expected \"top\", \"left\", \"corners\", a vertex group, a vertex number, or a list of these")]
enum Pin {
    Name(String),
    Vert(u32),
    Many(Vec<Pin>),
}
impl JsonSchema for Pin {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Pin".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": ["string", "integer", "array"], "items": { "type": ["string", "integer"] } })
    }
}

/// Turn a mesh into cloth: flags, curtains, capes, skirts, tablecloths, balloons.
///
/// It needs a mesh with many small faces; a plain plane gets them by itself. What it should fall on or drape over goes into `collide`. Examples: tablecloth `{"object": "Cloth", "collide": "Table"}`, flag `{"object": "Flag", "preset": "flag", "wind": 8}` (standing upright, pole on its left side), cape `{"object": "Cape", "preset": "cape", "collide": "Body"}`. The motion starts at the first frame; look at later frames with scene.frame.
#[derive(Deserialize, JsonSchema)]
struct ClothAdd {
    /// default: the active object
    object: Option<String>,
    /// cotton (default), silk, denim, leather, rubber, flag, curtain, cape, skirt, balloon
    preset: Option<String>,
    /// what holds it: "top", "bottom", "left" (-X), "right", "front" (-Y), "back", "corners", "top_corners", "border", a vertex group, vertex numbers, a list of these, or "none". Default depends on the preset
    pin: Option<Pin>,
    /// objects it must not go through; they get a collision modifier
    collide: Option<Names>,
    /// wind in m/s, blowing from the pinned side or against the sheet: 3 = breeze, 8 = fresh, 15 = storm. Default: 7 for a flag when the scene has no wind yet
    wind: Option<f32>,
    /// about how many vertices a plain plane is divided into; default 2500
    detail: Option<u32>,
    /// fine tuning: quality, mass (kg/m^2), tension_stiffness, bending_stiffness, damping, air_damping, pressure, collision_distance, use_self_collision, frame_start
    settings: Option<Map>,
}
/// World positions of the mesh as it is stored.
fn world_points(s: &mut Session, n: &str) -> Result<Vec<Vec3>> {
    let m = s.matrix_world(n)?;
    Ok(s.doc.mesh_of(n)?.positions.iter().map(|p| m.transform_point3(*p)).collect())
}
fn side(name: &str, p: &[Vec3], m: &Mesh) -> Result<Option<Vec<u32>>> {
    let b = Aabb::from_points(p);
    let size = b.size();
    let all = |f: &dyn Fn(Vec3) -> bool| (0..p.len() as u32).filter(|i| f(p[*i as usize])).collect::<Vec<u32>>();
    let (axis, up) = match name {
        "top" | "top_corners" => (2, true),
        "bottom" => (2, false),
        "left" => (0, false),
        "right" => (0, true),
        "front" => (1, false),
        "back" => (1, true),
        "corners" => {
            // the points farthest out along the diagonals of its two long directions
            let thin = (0..3).min_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap();
            let (u, v) = ((thin + 1) % 3, (thin + 2) % 3);
            let c = b.center();
            let far = |a: f32, b: f32| (0..p.len() as u32).max_by(|i, j| { let k = |i: u32| { let d = p[i as usize] - c; a * d[u] / size[u].max(1e-9) + b * d[v] / size[v].max(1e-9) }; k(*i).total_cmp(&k(*j)) }).unwrap();
            let mut l = vec![far(1.0, 1.0), far(1.0, -1.0), far(-1.0, 1.0), far(-1.0, -1.0)];
            l.sort_unstable();
            l.dedup();
            return Ok(Some(l));
        }
        "border" => {
            let mut uses = vec![0u32; m.edge_count()];
            m.corner_edges.iter().for_each(|e| uses[*e as usize] += 1);
            let mut on = vec![false; p.len()];
            m.edges.iter().zip(&uses).filter(|(_, n)| **n == 1).for_each(|(e, _)| e.iter().for_each(|v| on[*v as usize] = true));
            return Ok(Some((0..p.len() as u32).filter(|i| on[*i as usize]).collect()));
        }
        "none" => return Ok(Some(vec![])),
        _ => return Ok(None),
    };
    let flat = size[axis] < 0.02 * size.max_element();
    let edge = if up { b.max[axis] } else { b.min[axis] };
    // one row of vertices, also in a fine mesh and when the edge is a little ragged
    let step = m.edges.iter().map(|e| p[e[0] as usize].distance(p[e[1] as usize])).sum::<f32>() / m.edge_count().max(1) as f32;
    let near = (0.02 * size[axis]).min(0.4 * step).max(1e-5 * size.max_element());
    let row = all(&|q| (q[axis] - edge).abs() <= near);
    if flat || row.len() * 2 > p.len() {
        return Err(Error::invalid(format!("the cloth lies flat, so \"{name}\" would hold all of it; use another side ({}), or stand it up first with object.transform", if axis == 2 { "left, right, front, back, corners" } else { "top, bottom, corners" })));
    }
    if name == "top_corners" {
        let other = if size.x > size.y { 0 } else { 1 };
        let by = |a: &&u32, b: &&u32| p[**a as usize][other].total_cmp(&p[**b as usize][other]);
        return Ok(Some(vec![*row.iter().min_by(by).unwrap(), *row.iter().max_by(by).unwrap()]));
    }
    Ok(Some(row))
}
/// A vertex group for the pins; its name, or "" for none.
fn pin_group(s: &mut Session, n: &str, pin: &Pin) -> Result<(String, usize)> {
    let p = world_points(s, n)?;
    let mesh = s.doc.mesh_of(n)?.clone();
    if let Pin::Name(g) = pin {
        if let Some(i) = mesh.vertex_groups.iter().position(|x| x == g) {
            return Ok((g.clone(), (0..p.len()).filter(|v| mesh.deform.weight(*v, i as u32) > 0.0).count()));
        }
    }
    let mut on = std::collections::BTreeSet::new();
    let mut todo = vec![pin.clone()];
    while let Some(x) = todo.pop() {
        match x {
            Pin::Many(l) => todo.extend(l),
            Pin::Vert(v) if (v as usize) < p.len() => drop(on.insert(v)),
            Pin::Vert(v) => return Err(Error::invalid(format!("pin: there is no vertex {v}, \"{n}\" has {}", p.len()))),
            Pin::Name(t) => {
                if let Some(i) = mesh.vertex_groups.iter().position(|x| *x == t) {
                    on.extend((0..p.len() as u32).filter(|v| mesh.deform.weight(*v as usize, i as u32) > 0.5));
                } else if let Some(l) = side(&t.to_lowercase().replace([' ', '-'], "_"), &p, &mesh)? {
                    on.extend(l);
                } else {
                    return Err(Error::not_found("pin", &t, SIDES.iter().copied().chain(mesh.vertex_groups.iter().map(|g| &**g))));
                }
            }
        }
    }
    if on.is_empty() {
        return Ok((String::new(), 0));
    }
    let m = s.doc.mesh_of_mut(n)?;
    let g = m.vertex_groups.iter().position(|g| g == "Pin").unwrap_or_else(|| {
        m.vertex_groups.push("Pin".into());
        m.vertex_groups.len() - 1
    }) as u32;
    let mut rows = m.deform.to_rows(p.len());
    for (v, r) in rows.iter_mut().enumerate() {
        r.retain(|w| w.group != g);
        if on.contains(&(v as u32)) {
            r.push(VertWeight { group: g, weight: 1.0 });
        }
    }
    m.deform = Deform::from_rows(&rows);
    Ok(("Pin".into(), on.len()))
}
/// Cloth needs small faces to fold.
fn finer(s: &mut Session, n: &str, want: u32) -> Result<()> {
    let scale = s.matrix_world(n)?.to_scale_rotation_translation().0.abs();
    let m = s.doc.mesh_of(n)?;
    let have = m.vert_count();
    if have as u32 * 2 >= want {
        return Ok(());
    }
    if let Some(Primitive::Grid { size, .. }) = m.primitive {
        // back to one rectangle
        let ObjectData::Mesh(name) = s.doc.object(n)?.data.clone() else { unreachable!() };
        let mut one = Primitive::Plane { size }.build();
        one.materials = m.materials.clone();
        *s.doc.mesh_mut(&name)? = one;
    }
    let m = s.doc.mesh_of(n)?;
    if m.face_count() == 1 && m.vert_count() == 4 {
        // an even grid between the corners
        let q: [Vec3; 4] = std::array::from_fn(|i| m.positions[m.face_verts(0)[i] as usize]);
        let side = |a: usize, b: usize| ((q[b] - q[a]) * scale).length();
        let aspect = ((side(0, 1) + side(3, 2)) / (side(1, 2) + side(0, 3)).max(1e-6)).clamp(1e-3, 1e3);
        let x = ((want as f32 * aspect).sqrt().round() as u32).clamp(2, 1000);
        let y = ((want as f32 / aspect).sqrt().round() as u32).clamp(2, 1000);
        let mut new = Primitive::Grid { x_subdivisions: x, y_subdivisions: y, size: 1.0 }.build();
        let at: Vec<Vec2> = new.positions.iter().map(|p| p.truncate() + 0.5).collect();
        for (p, w) in new.positions.make_mut().iter_mut().zip(&at) {
            *p = q[0].lerp(q[1], w.x).lerp(q[3].lerp(q[2], w.x), w.y);
        }
        new.uv_maps = m.uv_maps.iter().map(|old| {
            let c: [Vec2; 4] = std::array::from_fn(|i| old.data[i]);
            let uv = new.corner_verts.iter().map(|v| at[*v as usize]).map(|w| c[0].lerp(c[1], w.x).lerp(c[3].lerp(c[2], w.x), w.y)).collect::<Vec<_>>();
            UvMap { name: old.name.clone(), data: uv.into() }
        }).collect();
        new.active_uv = m.active_uv;
        new.primitive = None;
        new.materials = m.materials.clone();
        new.set_smooth(true);
        let ObjectData::Mesh(name) = s.doc.object(n)?.data.clone() else { unreachable!() };
        *s.doc.mesh_mut(&name)? = new;
        return Ok(());
    }
    if have < 400 {
        let cuts = ((want as f32 / have.max(1) as f32).sqrt().ceil() as u32 - 1).clamp(1, 24);
        if registry().get("mesh.subdivide").is_ok() && s.sub("mesh.subdivide", json!({ "object": n, "cuts": cuts })).is_ok() {
            s.note(format!("\"{n}\" had only {have} vertices; every edge was cut into {} so that it can fold", cuts + 1));
        } else {
            s.note(format!("\"{n}\" has only {have} vertices and will fold like cardboard; subdivide it first (mesh.subdivide)"));
        }
    }
    Ok(())
}
fn cloth_add(s: &mut Session, p: ClothAdd) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    if s.doc.mesh_of(&n)?.face_count() == 0 {
        return Err(Error::invalid(format!("\"{n}\" has no faces to make cloth of")));
    }
    let name = p.preset.as_deref().unwrap_or("cotton").to_lowercase();
    let c = CLOTHS.iter().find(|c| c.0 == name).ok_or_else(|| Error::not_found("preset", &name, CLOTHS.iter().map(|c| c.0)))?;
    finer(s, &n, p.detail.unwrap_or(2500).clamp(9, 200_000))?;
    if s.doc.mesh_of(&n)?.face_smooth.iter().all(|f| *f == 0) {
        s.doc.mesh_of_mut(&n)?.set_smooth(true);
    }
    let points = world_points(s, &n)?;
    let size = Aabb::from_points(&points).size();
    let pin = p.pin.clone().unwrap_or(Pin::Name(if c.6.is_empty() { "none".into() } else { c.6.into() }));
    let (group, held) = pin_group(s, &n, &pin)?;
    let mut set = ClothSettings {
        mass: c.1, tension_stiffness: c.2, bending_stiffness: c.3, damping: c.4, pressure: c.5, use_self_collision: c.7, pin_group: group.clone(),
        collision_distance: (size.max_element() * 0.01).clamp(0.001, 0.015),
        frame_start: s.doc.scene.frame_start as f32,
        ..Default::default()
    };
    if let Some(x) = &p.settings {
        set = changed(&set, x, "cloth setting")?;
    }
    let o = s.doc.object_mut(&n)?;
    o.modifiers.retain(|m| !matches!(m.kind, ModifierKind::Cloth(_)));
    // thickness is put on afterwards
    let at = o.modifiers.iter().position(|m| matches!(m.kind, ModifierKind::Solidify { .. })).unwrap_or(o.modifiers.len());
    o.modifiers.insert(at, Modifier::new(ModifierKind::Cloth(set)));
    if let Some(c) = &p.collide {
        let mut list = vec![];
        for x in s.targets(Some(c))? {
            list.extend(s.doc.with_descendants(&x));
        }
        list.retain(|x| *x != n && body_shape(s, x).is_some() && !is_collider(&s.doc.objects[x]));
        list.sort();
        list.dedup();
        for x in list {
            collide(s, &x, None, None)?;
        }
    }
    let windy = s.doc.objects.values().any(|o| o.force_field.as_ref().is_some_and(|f| f.kind == ForceKind::Wind));
    let mut made = vec![];
    if let Some(speed) = p.wind.or((name == "flag" && !windy).then_some(7.0)).filter(|w| *w != 0.0) {
        made.push(blow(s, &n, &points, &group, speed)?);
    }
    let coll = s.doc.objects.iter().filter(|(k, o)| **k != n && is_collider(o)).count();
    if held == 0 && coll == 0 && name != "balloon" {
        s.note("nothing holds this cloth: pin a side (\"pin\": \"top\") or give it something to fall on (\"collide\": \"Table\")");
    } else if held == 0 && coll == 0 {
        s.note("the balloon will fall for ever: add a floor with collision.add");
    }
    if name == "flag" && size.z < 0.1 * size.max_element() {
        s.note("the flag lies flat; stand it up with object.transform {\"rotation\": [90, 0, 0]}");
    }
    select(s, std::slice::from_ref(&n));
    let mut v = json!({ "object": n, "preset": name, "vertices": points.len(), "pinned": held, "colliders": coll });
    if !made.is_empty() {
        v["made"] = json!(made);
    }
    Ok(v)
}
/// A wind that sets this cloth in motion.
fn blow(s: &mut Session, n: &str, points: &[Vec3], group: &str, speed: f32) -> Result<String> {
    let mesh = s.doc.mesh_of(n)?;
    let g = mesh.vertex_groups.iter().position(|x| x == group);
    let held: Vec<Vec3> = points.iter().enumerate().filter(|(i, _)| g.is_some_and(|g| mesh.deform.weight(*i, g as u32) > 0.0)).map(|p| *p.1).collect();
    let b = Aabb::from_points(points);
    let mean = |l: &[Vec3]| l.iter().sum::<Vec3>() / l.len().max(1) as f32;
    let away = if held.is_empty() { Vec3::ZERO } else { mean(points) - mean(&held) };
    let level = vec3(away.x, away.y, 0.0);
    let dir = if level.length() > 0.2 * b.size().max_element() {
        // a little from the side, or it would only stretch
        Quat::from_rotation_z(0.25) * level.normalize()
    } else {
        // through the sheet: along its thinnest direction
        let z = b.size();
        if z.x < z.y { Vec3::X } else { Vec3::Y }
    };
    let from = b.center() - dir * (b.size().max_element() * 0.8 + 0.5);
    let f = ForceField { kind: ForceKind::Wind, strength: speed, noise: 0.3, ..Default::default() };
    make_field(s, "Wind", f, from, dir)
}
fn make_field(s: &mut Session, name: &str, f: ForceField, at: Vec3, dir: Vec3) -> Result<String> {
    let q = Quat::from_rotation_arc(Vec3::Z, dir.normalize_or(Vec3::Z));
    let show = match f.kind {
        ForceKind::Wind => EmptyDisplay::SingleArrow,
        ForceKind::Vortex => EmptyDisplay::Circle,
        _ => EmptyDisplay::Sphere,
    };
    let o = Object { location: at, rotation_euler: quat_to_euler(q, RotationMode::Xyz), force_field: Some(f), empty_display_type: show, empty_display_size: 0.5, ..Object::new(ObjectData::Empty) };
    Ok(s.doc.add_object(name, o))
}

/// Stop simulating cloth: the mesh goes back to its own shape.
///
/// To keep the shape of the current frame, use object.convert first.
#[derive(Deserialize, JsonSchema)]
struct ClothRemove {
    /// default: the selection
    objects: Option<Names>,
}
fn cloth_remove(s: &mut Session, p: ClothRemove) -> Result<Value> {
    remove_modifier(s, p.objects.as_ref(), "cloth", |m| matches!(m, ModifierKind::Cloth(_)))
}
fn remove_modifier(s: &mut Session, names: Option<&Names>, what: &str, is: fn(&ModifierKind) -> bool) -> Result<Value> {
    let names: Vec<String> = s.targets(names)?.into_iter().filter(|n| s.doc.objects[n].modifiers.iter().any(|m| is(&m.kind))).collect();
    for n in &names {
        s.doc.object_mut(n)?.modifiers.retain(|m| !is(&m.kind));
    }
    if names.is_empty() {
        s.note(format!("none of these objects has {what}"));
    }
    Ok(json!({ "removed": names }))
}

// ---------------------------------------------------------------- collision

/// Make objects stop cloth and particles, also while they move or deform (a dancing body).
///
/// Passive rigid bodies already do this; for rigid bodies use rigidbody.add instead.
#[derive(Deserialize, JsonSchema)]
struct CollisionAdd {
    /// default: the selection
    objects: Option<Names>,
    /// metres kept free above the surface; default 1 cm, less on small things
    thickness: Option<f32>,
    /// 0 = slips off like silk on ice, 0.5 = default, 1 = sticks
    friction: Option<f32>,
}
fn collide(s: &mut Session, n: &str, thickness: Option<f32>, friction: Option<f32>) -> Result<Value> {
    let size = body_shape(s, n).map_or(1.0, |(m, t)| m.bounds.transformed(&t).size().max_element());
    let o = s.doc.object_mut(n)?;
    let old = o.modifiers.iter().find_map(|m| if let ModifierKind::Collision { thickness, friction } = m.kind { Some((thickness, friction)) } else { None });
    let t = thickness.or(old.map(|o| o.0)).unwrap_or((size * 0.02).clamp(0.0005, 0.01));
    let f = friction.or(old.map(|o| o.1)).unwrap_or(0.5);
    if !(0.0..=10.0).contains(&f) || !(0.0..100.0).contains(&t) {
        return Err(Error::invalid("thickness is in metres (0.01) and friction goes from 0 to 1"));
    }
    let kind = ModifierKind::Collision { thickness: t, friction: f };
    match o.modifiers.iter_mut().find(|m| matches!(m.kind, ModifierKind::Collision { .. })) {
        Some(m) => m.kind = kind,
        None => o.modifiers.push(Modifier::new(kind)),
    }
    Ok(json!({ "object": n, "thickness": num(t), "friction": num(f) }))
}
fn collision_add(s: &mut Session, p: CollisionAdd) -> Result<Value> {
    let names = solids(s, p.objects.as_ref(), "a collider")?;
    let list = names.iter().map(|n| collide(s, n, p.thickness, p.friction)).collect::<Result<Vec<_>>>()?;
    Ok(json!({ "colliders": listed(list) }))
}
/// Let cloth and particles pass through objects again.
#[derive(Deserialize, JsonSchema)]
struct CollisionRemove {
    /// default: the selection
    objects: Option<Names>,
}
fn collision_remove(s: &mut Session, p: CollisionRemove) -> Result<Value> {
    remove_modifier(s, p.objects.as_ref(), "a collision modifier", |m| matches!(m, ModifierKind::Collision { .. }))
}

// ---------------------------------------------------------------- particles

const PARTICLES: &[&str] = &["snow", "rain", "sparks", "smoke", "petals", "confetti", "dust", "bubbles", "fireworks", "magic"];
/// Marks objects that an effect made for itself; the value is the emitter they belong to.
const PART_OF: &str = "particle_effect";

/// Snow, rain, sparks, smoke puffs, petals, confetti, dust, bubbles, fireworks, magic glitter, or your own particles.
///
/// Snow, rain, petals, confetti, dust, magic and fireworks go around the whole scene, or around `object`. Sparks, smoke and bubbles come out of `object`, or of a small source made at `location`. Without `preset` the object gets a plain system with `settings`. Weather is already falling at the first frame. Particles land on things that have a collision modifier (collision.add) or are passive bodies. Change it later with particles.set.
#[derive(Deserialize, JsonSchema)]
struct ParticlesAdd {
    /// what gives off the particles, or what they surround; see above
    object: Option<String>,
    /// snow, rain, sparks, smoke, petals, confetti, dust, bubbles, fireworks, magic
    preset: Option<String>,
    /// place of the source for sparks, smoke, bubbles, magic; default: the 3D cursor
    location: Option<Xyz>,
    /// 1 = as designed, 2 = twice as many
    amount: Option<f32>,
    color: Option<Color>,
    /// metres
    size: Option<f32>,
    seed: Option<u32>,
    /// name of the source and the system
    name: Option<String>,
    /// fine tuning: count, frame_start, frame_end, lifetime (frames), lifetime_random, emit_from (VERT, FACE, VOLUME), normal_velocity, object_velocity, random_velocity, angular_velocity, gravity, drag, turbulence, turbulence_scale, size, size_random, grow, shrink, instance_object, shape (SPHERE, CUBE, PETAL, BILLBOARD, STREAK), material, collide, bounce
    settings: Option<Map>,
}
/// Where an effect plays: the box around things, and its middle.
struct Stage {
    b: Aabb,
    fps: f32,
    first: f32,
    last: f32,
}
fn stage(s: &mut Session, around: Option<&str>) -> Result<Stage> {
    let mut b = Aabb::EMPTY;
    if let Some(n) = around {
        b = s.bounds(n)?;
    } else {
        let e = s.eval();
        for (n, o) in &s.doc.objects {
            let Some(x) = e.objects.get(n).filter(|x| x.visible && !o.props.contains_key(PART_OF)) else { continue };
            if let Some(m) = x.render_mesh.as_ref().filter(|m| m.tri_count() > 0) {
                b = b.union(&m.bounds.transformed(&x.matrix_world));
            }
        }
        // a wide landscape: only what the camera looks at
        let cam = s.doc.scene.camera.clone().and_then(|c| s.matrix_world(&c).ok());
        if let Some(c) = cam.filter(|_| !b.is_empty() && b.size().truncate().max_element() > 24.0) {
            let ahead = Vec3::from(-c.matrix3.z_axis);
            let mid = Vec3::from(c.translation) + vec3(ahead.x, ahead.y, 0.0).normalize_or_zero() * 9.0;
            let near = Aabb::new(vec3(mid.x - 12.0, mid.y - 12.0, b.min.z), vec3(mid.x + 12.0, mid.y + 12.0, b.max.z));
            let z = b.min.z.max(c.translation.z - 12.0).min(c.translation.z);
            b = Aabb::new(vec3(near.min.x, near.min.y, z), vec3(near.max.x, near.max.y, b.max.z.min(c.translation.z + 3.0).max(z)));
        }
    }
    if b.is_empty() {
        b = Aabb::new(vec3(-2.0, -2.0, 0.0), vec3(2.0, 2.0, 2.0));
    }
    let c = &s.doc.scene;
    Ok(Stage { b, fps: c.fps.max(1.0), first: c.frame_start as f32, last: (c.frame_end as f32).max(c.frame_start as f32 + 1.0) })
}
impl Stage {
    /// Middle and size of a cloud over the stage, `h` metres high.
    fn sky(&self, h: f32) -> (Vec3, Vec3) {
        let (c, size) = (self.b.center(), self.b.size());
        let side = |a: f32| (a + 3.0).clamp(6.0, 30.0);
        let z = self.b.max.z.max(self.b.min.z + 3.0) + 1.5;
        (vec3(c.x, c.y, z + h * 0.5), vec3(side(size.x), side(size.y), h))
    }
}
/// A box of edges: marks where weather starts, and shows in no render.
fn cloud(size: Vec3) -> Mesh {
    let p: Vec<Vec3> = (0..8).map(|i| vec3((i & 1) as f32 - 0.5, (i >> 1 & 1) as f32 - 0.5, (i >> 2) as f32 - 0.5) * size).collect();
    let e: Vec<[u32; 2]> = (0..8u32).flat_map(|i| [1, 2, 4].into_iter().filter(move |b| i & b == 0).map(move |b| [i, i | b])).collect();
    Mesh::from_polygons::<[u32; 3]>(p, &[], &e).expect("edges of a box")
}
fn helper(s: &mut Session, name: &str, mesh: Mesh, at: Vec3, of: Option<&str>) -> String {
    let m = s.doc.add_mesh(name, mesh);
    let n = s.doc.add_object(name, Object { location: at, ..Object::new(ObjectData::Mesh(m)) });
    let of = of.unwrap_or(&n).to_string();
    s.doc.object_mut(&n).expect("just added").props.insert(PART_OF.into(), json!(of));
    n
}
/// The thing that is drawn at every particle: about 1 m big, hidden itself.
fn sprite(s: &mut Session, name: &str, mut mesh: Mesh, material: &str, of: &str) -> String {
    mesh.materials = vec![Some(material.into())];
    let n = helper(s, name, mesh, Vec3::ZERO, Some(of));
    let o = s.doc.object_mut(&n).expect("just added");
    (o.hide_viewport, o.hide_render) = (true, true);
    n
}
fn paint(s: &mut Session, name: &str, preset: &str, color: [f32; 4], tweak: &[(&str, Value)]) -> Result<String> {
    let mut m = material::from_preset(preset, Some(color), 1.0)?;
    let n = m.node_tree.main_shader().ok_or_else(|| Error::other("material without a shader"))?;
    for (k, v) in tweak {
        m.node_tree.nodes[&n].set_input(k, v)?;
    }
    m.diffuse_color = Some(color);
    Ok(s.doc.add_material(name, m))
}
/// A material whose colour differs from particle to particle.
fn mixed(s: &mut Session, name: &str, colors: &[&str], glow: f32) -> Result<String> {
    let step = 1.0 / colors.len() as f32;
    let ramp: Vec<Value> = colors.iter().enumerate().map(|(i, c)| json!({ "position": i as f32 * step, "color": c })).collect();
    let shader = if glow > 0.0 { json!({ "type": "ShaderNodeEmission", "inputs": { "Strength": glow } }) } else { json!({ "type": "ShaderNodeBsdfPrincipled", "inputs": { "Roughness": 0.45 } }) };
    let tree = json!({
        "nodes": { "Info": { "type": "ShaderNodeObjectInfo" }, "Colors": { "type": "ShaderNodeValToRGB", "props": { "color_ramp": { "interpolation": "CONSTANT", "elements": ramp } } }, "Shader": shader, "Output": { "type": "ShaderNodeOutputMaterial" } },
        "links": [["Info", "Random", "Colors", "Fac"], ["Colors", "Color", "Shader", if glow > 0.0 { "Color" } else { "Base Color" }], ["Shader", if glow > 0.0 { "Emission" } else { "BSDF" }, "Output", "Surface"]]
    });
    let mut m = Material { node_tree: file::tree_from_value(tree)?, ..Default::default() };
    m.node_tree.arrange();
    m.diffuse_color = Some(color::parse_color(&json!(colors[0]))?);
    Ok(s.doc.add_material(name, m))
}
/// Smoke that fades out towards its edge.
fn puff_material(s: &mut Session, name: &str, color: [f32; 4]) -> Result<String> {
    let tree = json!({
        "nodes": {
            "Edge": { "type": "ShaderNodeLayerWeight", "inputs": { "Blend": 0.4 } },
            "Fade": { "type": "ShaderNodeMapRange", "inputs": { "From Min": 0.0, "From Max": 0.8, "To Min": 0.32, "To Max": 0.0 } },
            "Shader": { "type": "ShaderNodeBsdfPrincipled", "inputs": { "Base Color": color, "Roughness": 1.0, "Specular IOR Level": 0.0 } },
            "Output": { "type": "ShaderNodeOutputMaterial" }
        },
        "links": [["Edge", "Facing", "Fade", "Value"], ["Fade", "Result", "Shader", "Alpha"], ["Shader", "BSDF", "Output", "Surface"]]
    });
    let mut m = Material { node_tree: file::tree_from_value(tree)?, ..Default::default() };
    m.node_tree.arrange();
    m.diffuse_color = Some(color);
    Ok(s.doc.add_material(name, m))
}
/// A ball with bumps like a small cloud.
fn puff() -> Mesh {
    let mut m = Primitive::IcoSphere { subdivisions: 4, radius: 0.42 }.build();
    m.touch();
    for p in m.positions.make_mut() {
        let q = *p * 7.0;
        let bump = (q.x + 1.3 * (q.y * 1.1).sin()).sin() * (q.y * 1.3 + (q.z * 0.9).cos()).sin() + 0.5 * (q.z * 2.1 + q.x * 1.7).sin() * (q.y * 1.9 + 0.7).cos();
        *p *= 1.0 + 0.14 * bump;
    }
    m.set_smooth(true);
    m
}

fn particles_add(s: &mut Session, p: ParticlesAdd) -> Result<Value> {
    let amount = p.amount.unwrap_or(1.0);
    if !(amount > 0.0 && amount <= 1000.0) {
        return Err(Error::invalid(format!("amount is a factor like 0.5 or 2, got {amount}")));
    }
    if let Some(n) = &p.object {
        s.doc.object(n)?;
    }
    let Some(preset) = p.preset.as_deref().map(|p| p.trim().to_lowercase()) else {
        let n = s.target(p.object.as_deref())?;
        s.doc.mesh_of(&n)?;
        let c = &s.doc.scene;
        let mut set = ParticleSystem { name: p.name.clone().unwrap_or("Particles".into()), frame_start: c.frame_start as f32, frame_end: c.frame_end as f32, ..Default::default() };
        set.count = (set.count as f32 * amount) as u32;
        return attach(s, &p, &n, vec![set], vec![]);
    };
    let preset = match preset.as_str() {
        "smoke puffs" | "smoke_puffs" | "steam" => "smoke",
        "glitter" | "magic glitter" | "fairy dust" => "magic",
        "leaves" | "sakura" => "petals",
        "firework" => "fireworks",
        x => PARTICLES.iter().find(|q| **q == x || q.trim_end_matches('s') == x).ok_or_else(|| Error::not_found("preset", x, PARTICLES.iter().copied()))?,
    };
    let around = !matches!(preset, "sparks" | "smoke" | "bubbles");
    let mut st = stage(s, p.object.as_deref().filter(|_| around))?;
    if preset == "magic" && p.object.is_none() {
        // around one spot, not around the world
        let c = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
        st.b = Aabb::new(c - vec3(0.5, 0.5, 0.0), c + vec3(0.5, 0.5, 1.8));
    }
    if preset == "fireworks" {
        return fireworks(s, &p, &st, amount);
    }
    let title = p.name.clone().unwrap_or_else(|| preset[..1].to_uppercase() + &preset[1..]);
    let col = |d: &str| p.color.map_or_else(|| color::parse_color(&json!(d)).expect("a colour"), |c| c.0);
    let f = |seconds: f32| (seconds * st.fps).round().max(1.0);
    let (first, last) = (st.first, st.last);
    let mut set = ParticleSystem { name: title.clone(), frame_start: first, frame_end: last, ..Default::default() };
    // so many per second for the whole time
    let rate = |set: &mut ParticleSystem, per_second: f32| set.count = (per_second * amount * (set.frame_end - set.frame_start) / st.fps).round().clamp(1.0, 5e6) as u32;
    let mut made: Vec<String> = vec![];
    let floor = st.b.min.z;
    // falling things: from a cloud over the stage, early enough to have reached the floor
    let fall = |s: &mut Session, set: &mut ParticleSystem, speed: f32, rest: f32| {
        let (at, size) = st.sky(1.0);
        let n = helper(s, &title, cloud(size), at, None);
        let down = (at.z + 0.5 - floor) / speed;
        set.emit_from = EmitFrom::Volume;
        set.normal_velocity = 0.0;
        set.lifetime = f(down + rest);
        set.collide = true;
        (n, size.x * size.y, down)
    };
    let emitter = match preset {
        "snow" => {
            set = ParticleSystem { gravity: 0.3, drag: 2.6, turbulence: 0.9, turbulence_scale: 1.6, random_velocity: 0.3, size: 0.026, size_random: 0.6, shrink: 0.06, bounce: 0.0, ..set };
            let (n, area, down) = fall(s, &mut set, 1.0, 2.5);
            set.frame_start = first - f(down * 1.1);
            rate(&mut set, area * 6.0);
            set.material = Some(paint(s, &title, "matte", col("#ffffff"), &[("Emission Color", json!([1.0, 1.0, 1.0, 1.0])), ("Emission Strength", json!(0.25))])?);
            n
        }
        "rain" => {
            set = ParticleSystem { gravity: 1.0, drag: 1.1, object_velocity: vec3(0.0, 0.0, -8.5), random_velocity: 0.4, size: 0.035, size_random: 0.4, bounce: 0.05, shape: ParticleShape::Streak, ..set };
            let (n, area, down) = fall(s, &mut set, 8.8, 0.12);
            set.frame_start = first - f(down * 1.2);
            rate(&mut set, area * 45.0);
            set.material = Some(paint(s, &title, "glossy_plastic", col("#cfe2f2"), &[("Alpha", json!(0.45)), ("Emission Color", json!(col("#cfe2f2"))), ("Emission Strength", json!(0.12))])?);
            n
        }
        "petals" => {
            set = ParticleSystem { gravity: 0.3, drag: 2.8, turbulence: 2.2, turbulence_scale: 2.2, random_velocity: 0.4, angular_velocity: 2.6, size: 0.045, size_random: 0.35, bounce: 0.0, shape: ParticleShape::Petal, ..set };
            let (n, area, down) = fall(s, &mut set, 0.95, 4.0);
            set.frame_start = first - f(down * 1.1);
            rate(&mut set, area * 1.3);
            set.material = Some(paint(s, &title, "matte", col("#f9bcd0"), &[])?);
            n
        }
        "confetti" => {
            set = ParticleSystem { gravity: 0.5, drag: 2.4, turbulence: 2.6, turbulence_scale: 1.2, random_velocity: 1.0, angular_velocity: 9.0, size: 0.045, size_random: 0.3, bounce: 0.1, shape: ParticleShape::Petal, ..set };
            let (n, area, down) = fall(s, &mut set, 1.9, 0.0);
            // in the picture from the first frame, and on the floor to the last
            set.frame_start = first - f(down * 0.7);
            set.lifetime = (last - set.frame_start) + f(1.0);
            set.frame_end = (first + f(3.0)).min(last);
            rate(&mut set, area * 14.0);
            let m = match p.color {
                Some(c) => paint(s, &title, "plastic", c.0, &[])?,
                None => mixed(s, &title, &["#ff3b5c", "#ffc928", "#25c26e", "#2f8bff", "#b44dff", "#ff8a1f"], 0.0)?,
            };
            let mut sheet = Primitive::Grid { x_subdivisions: 3, y_subdivisions: 1, size: 1.0 }.build();
            sheet.touch();
            sheet.positions.make_mut().iter_mut().for_each(|p| *p = vec3(p.x, p.y * 0.55, p.x * p.x * 0.5));
            sheet.set_smooth(true);
            let piece = sprite(s, "Confetti Piece", sheet, &m, &n);
            set.instance_object = Some(piece.clone());
            made.push(piece);
            n
        }
        "dust" => {
            let (c, size) = (st.b.center(), st.b.size());
            let room = vec3((size.x + 1.0).clamp(3.0, 20.0), (size.y + 1.0).clamp(3.0, 20.0), (size.z + 1.0).clamp(2.5, 6.0));
            let n = helper(s, &title, cloud(room), vec3(c.x, c.y, floor + room.z * 0.5), None);
            set = ParticleSystem { gravity: 0.0, drag: 1.2, turbulence: 0.12, turbulence_scale: 0.8, random_velocity: 0.05, normal_velocity: 0.0, emit_from: EmitFrom::Volume, size: 0.006, size_random: 0.7, grow: 0.25, shrink: 0.25, lifetime: f(9.0), lifetime_random: 0.4, ..set };
            set.frame_start = first - set.lifetime;
            rate(&mut set, (room.x * room.y * room.z * 30.0).min(6000.0) / 7.0);
            set.material = Some(paint(s, &title, "matte", col("#fff3dc"), &[("Emission Color", json!(col("#fff3dc"))), ("Emission Strength", json!(0.6))])?);
            n
        }
        "magic" => {
            let (c, size) = (st.b.center(), st.b.size());
            let r = (size.truncate().max_element() * 0.62).max(0.05);
            let ring = Primitive::Circle { vertices: 48, radius: r, fill: false }.build();
            let n = helper(s, &title, ring, vec3(c.x, c.y, floor + size.z * 0.04), None);
            let rise = (size.z.max(r) * 1.15 / 2.4).max(0.05);
            set = ParticleSystem { emit_from: EmitFrom::Vert, gravity: 0.0, drag: 3.0, normal_velocity: 0.0, random_velocity: r * 0.5, turbulence: r * 1.6, turbulence_scale: r * 0.8, size: (r * 0.1).clamp(0.004, 0.2), size_random: 0.8, grow: 0.08, shrink: 0.35, lifetime: f(2.8), lifetime_random: 0.5, ..set };
            rate(&mut set, 170.0);
            set.material = Some(match p.color {
                Some(c) => paint(s, &title, "glow", c.0, &[("Strength", json!(14.0))])?,
                None => mixed(s, &title, &["#7fe9ff", "#c99bff", "#ffe08a", "#8affc7"], 14.0)?,
            });
            // the swirl that carries them up around it
            let swirl = ForceField { kind: ForceKind::Vortex, strength: r * 2.2, flow: rise, distance_max: r * 1.8, ..Default::default() };
            let v = make_field(s, &format!("{title} Swirl"), swirl, vec3(c.x, c.y, floor), Vec3::Z)?;
            s.doc.object_mut(&v)?.props.insert(PART_OF.into(), json!(n));
            made.push(v);
            n
        }
        _ => {
            // from a thing, or from a small source
            let at = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
            let own = p.object.is_none();
            let reach = match &p.object {
                Some(n) => {
                    s.doc.mesh_of(n)?;
                    s.bounds(n)?.size().max_element().max(1e-3)
                }
                None => 0.0,
            };
            let source = |s: &mut Session, r: f32| match &p.object {
                Some(n) => n.clone(),
                None => {
                    // one point per direction, no faces: it is not drawn
                    let ball = Primitive::IcoSphere { subdivisions: 3, radius: r }.build();
                    let dots = Mesh::from_polygons::<[u32; 3]>(ball.positions.to_vec(), &[], &[]).expect("points");
                    helper(s, &title, dots, at, None)
                }
            };
            match preset {
                "sparks" => {
                    set = ParticleSystem { gravity: 1.0, drag: 0.7, random_velocity: 1.6, normal_velocity: if own { 1.2 } else { 2.0 }, object_velocity: if own { vec3(0.0, 0.0, 3.2) } else { Vec3::ZERO }, size: 0.03, size_random: 0.5, shrink: 0.8, lifetime: f(1.2), lifetime_random: 0.7, shape: ParticleShape::Streak, collide: true, bounce: 0.45, ..set };
                    rate(&mut set, 420.0);
                    set.material = Some(paint(s, &title, "glow", col("#ff9a3c"), &[("Strength", json!(40.0))])?);
                    source(s, 0.02)
                }
                "smoke" => {
                    let size = if own { 0.45 } else { (reach * 0.4).clamp(0.02, 2.0) };
                    set = ParticleSystem { gravity: -0.05 * size / 0.45, drag: 0.7, random_velocity: 0.2 * size, normal_velocity: if own { 0.0 } else { 0.15 * size }, object_velocity: vec3(0.0, 0.0, 1.3 * size), turbulence: 0.8 * size, turbulence_scale: 2.5 * size, angular_velocity: 0.5, size, size_random: 0.4, grow: 0.6, shrink: 0.2, lifetime: f(4.0), lifetime_random: 0.35, ..set };
                    rate(&mut set, 26.0);
                    let n = source(s, 0.05);
                    let m = puff_material(s, &title, col("#d8dade"))?;
                    let piece = sprite(s, "Smoke Puff", puff(), &m, &n);
                    set.instance_object = Some(piece.clone());
                    made.push(piece);
                    n
                }
                _ => {
                    let size = if own { 0.09 } else { (reach * 0.12).clamp(0.01, 0.4) };
                    set = ParticleSystem { gravity: -0.03, drag: 1.4, random_velocity: 0.35, normal_velocity: 0.4, object_velocity: vec3(0.0, 0.0, 0.35), turbulence: 0.8, turbulence_scale: 1.2, size, size_random: 0.7, grow: 0.06, shrink: 0.0, lifetime: f(6.0), lifetime_random: 0.6, collide: true, bounce: 0.7, ..set };
                    rate(&mut set, 13.0);
                    let m = paint(s, &title, "soap_bubble", col("#ffffff"), &[])?;
                    let n = source(s, 0.12);
                    let piece = sprite(s, "Bubble", Primitive::UvSphere { segments: 32, rings: 16, radius: 0.5 }.build(), &m, &n);
                    set.instance_object = Some(piece.clone());
                    made.push(piece);
                    n
                }
            }
        }
    };
    attach(s, &p, &emitter, vec![set], made)
}
/// Put the finished systems on the emitter, with the caller's own wishes on top.
fn attach(s: &mut Session, p: &ParticlesAdd, emitter: &str, sets: Vec<ParticleSystem>, made: Vec<String>) -> Result<Value> {
    let mut out = vec![];
    for mut set in sets {
        set.size = p.size.unwrap_or(set.size);
        set.seed = p.seed.unwrap_or(set.seed);
        if let Some(n) = &p.name {
            set.name = n.clone();
        }
        if p.preset.is_none() {
            if let Some(c) = p.color {
                let name = set.name.clone();
                set.material = Some(paint(s, &name, "plastic", c.0, &[])?);
            }
        }
        if let Some(x) = &p.settings {
            set = changed(&set, x, "particle setting")?;
        }
        check_system(&s.doc, &set)?;
        let o = s.doc.object_mut(emitter)?;
        set.name = unique_name(&set.name, |n| o.particle_systems.iter().any(|x| x.name == n));
        out.push(json!({ "system": set.name, "count": set.count, "frames": [num(set.frame_start), num(set.frame_end)], "lifetime": num(set.lifetime) }));
        o.particle_systems.push(set);
    }
    select(s, &[emitter.to_string()]);
    let wants = s.doc.objects[emitter].particle_systems.iter().any(|x| x.collide);
    if wants && !s.doc.objects.values().any(|o| is_collider(o)) {
        let g = ground(s, &[emitter.to_string()]);
        s.note(match g {
            Some(g) => format!("no object is a collider yet, so they pass through everything; to land on \"{g}\": collision.add {{\"objects\": \"{g}\"}}"),
            None => "no object is a collider yet, so they pass through everything (collision.add)".into(),
        });
    }
    let mut v = json!({ "object": emitter, "systems": out });
    if !made.is_empty() {
        v["made"] = json!(made);
    }
    Ok(v)
}
fn check_system(d: &Doc, p: &ParticleSystem) -> Result<()> {
    if let Some(o) = &p.instance_object {
        d.object(o)?;
    }
    if let Some(m) = &p.material {
        d.material(m)?;
    }
    if !(p.lifetime > 0.0) || p.frame_end < p.frame_start || !(p.size >= 0.0) {
        return Err(Error::invalid(format!("lifetime ({}) must be more than 0 frames, frame_end ({}) not before frame_start ({}), size ({}) not negative", p.lifetime, p.frame_end, p.frame_start, p.size)));
    }
    if p.count > 5_000_000 {
        return Err(Error::invalid(format!("{} particles are more than any computer here can draw; stay below 5000000", p.count)));
    }
    Ok(())
}
/// Rockets that climb and burst, one emitter each.
fn fireworks(s: &mut Session, p: &ParticlesAdd, st: &Stage, amount: f32) -> Result<Value> {
    let title = p.name.clone().unwrap_or("Firework".into());
    let colors = ["#ff5a4d", "#ffd36b", "#6bd0ff", "#c58bff", "#7dff9a", "#ff8fd0"];
    let seconds = (st.last - st.first) / st.fps;
    let n = ((seconds / 0.9).ceil() * amount).round().clamp(1.0, 60.0) as usize;
    // behind the stage as the camera sees it
    let cam = s.doc.scene.camera.clone().and_then(|c| s.matrix_world(&c).ok());
    let mid = st.b.center();
    let back = cam.map_or(Vec3::Y, |c| (mid - Vec3::from(c.translation)).with_z(0.0).normalize_or(Vec3::Y));
    let across = back.cross(Vec3::Z).normalize_or(Vec3::X);
    let wide = (st.b.size().truncate().max_element() * 0.8).clamp(8.0, 30.0);
    let size = wide / 14.0;
    let ground = mid.with_z(st.b.min.z) + back * (wide * 0.9);
    let height = st.b.size().z.max(wide * 0.75);
    let mut r = Rng::new(p.seed.unwrap_or(0) as u64 + 77);
    let climb = (1.1 * st.fps).round();
    let glow: Vec<String> = colors.iter().take(n).map(|c| {
        let c = p.color.map_or_else(|| color::parse_color(&json!(c)).expect("a colour"), |c| c.0);
        paint(s, &title, "glow", c, &[("Strength", json!(30.0))])
    }).collect::<Result<_>>()?;
    let trail = paint(s, &format!("{title} Trail"), "glow", color::parse_color(&json!("#ffcf8a"))?, &[("Strength", json!(12.0))])?;
    let mut names: Vec<String> = vec![];
    let mut systems = vec![];
    for i in 0..n {
        // one after the other, the places left and right by turns
        let burst = (st.first + climb + (st.last - st.first - climb * 1.6).max(0.0) * (i as f32 + r.range(0.0, 0.5)) / n as f32).round();
        let x = ((i * 5 % 8) as f32 / 7.0 - 0.5) * wide + r.range(-0.06, 0.06) * wide;
        let top = ground + across * x + Vec3::Z * height * r.range(0.8, 1.15) + back * r.range(-0.1, 0.2) * wide;
        let foot = (ground + across * x * 0.8).with_z(ground.z);
        let ball = Primitive::IcoSphere { subdivisions: 4, radius: 0.02 }.build();
        let dots = Mesh::from_polygons::<[u32; 3]>(ball.positions.to_vec(), &[], &[]).expect("points");
        let of = names.first().cloned();
        let e = helper(s, &title, dots, foot, of.as_deref());
        // fast at first, slower towards the top
        for k in 0..=6 {
            let t = k as f32 / 6.0;
            let q = foot.lerp(top, 1.0 - (1.0 - t) * (1.0 - t));
            s.doc.key(Kind::Object, &e, "location", burst - climb * (1.0 - t), &q.to_array(), Interpolation::Linear)?;
        }
        let v = 17.0 * size;
        let burst_of = ParticleSystem {
            name: "Burst".into(), count: (600.0 * amount.clamp(0.3, 4.0)) as u32, seed: i as u32 + 1, frame_start: burst, frame_end: burst, emit_from: EmitFrom::Vert, normal_velocity: v, random_velocity: v * 0.22, gravity: 0.3, drag: 2.3,
            size: 0.2 * size, size_random: 0.4, shrink: 0.5, lifetime: 1.9 * st.fps, lifetime_random: 0.4, shape: ParticleShape::Streak, material: Some(glow[i % glow.len()].clone()), ..Default::default()
        };
        let tail = ParticleSystem {
            name: "Trail".into(), count: 90, seed: i as u32 + 1, frame_start: burst - climb, frame_end: burst, emit_from: EmitFrom::Vert, normal_velocity: 0.0, random_velocity: 0.5 * size, gravity: 0.25, drag: 1.0, size: 0.07 * size, size_random: 0.5, shrink: 1.0,
            lifetime: 0.6 * st.fps, lifetime_random: 0.5, material: Some(trail.clone()), ..Default::default()
        };
        for mut x in [burst_of, tail] {
            if let Some(k) = &p.settings {
                x = changed(&x, k, "particle setting")?;
            }
            x.size *= p.size.map_or(1.0, |k| k / (0.2 * size));
            check_system(&s.doc, &x)?;
            s.doc.object_mut(&e)?.particle_systems.push(x);
        }
        systems.push(json!({ "object": e, "bursts_at": num(burst) }));
        names.push(e);
    }
    select(s, &names);
    if seconds < 2.5 {
        s.note(format!("the scene is only {seconds:.1} s long; a rocket needs about 3 s to climb, burst and fade (scene.frames)"));
    }
    Ok(json!({ "object": names[0], "systems": listed(systems) }))
}

/// Change particle systems of an object; what is not given stays as it is.
///
/// Example: `{"object": "Snow", "settings": {"count": 8000, "size": 0.05}}`. The settings are those of particles.add.
#[derive(Deserialize, JsonSchema)]
struct ParticlesSet {
    /// default: the active object
    object: Option<String>,
    /// default: all systems of the object
    system: Option<String>,
    settings: Map,
}
fn systems(d: &Doc, object: &str, system: Option<&str>) -> Result<Vec<usize>> {
    let l = &d.object(object)?.particle_systems;
    if l.is_empty() {
        let have: Vec<String> = d.objects.iter().filter(|o| !o.1.particle_systems.is_empty()).map(|o| o.0.clone()).collect();
        return Err(Error::invalid(format!("\"{object}\" has no particles{}", if have.is_empty() { "; make some with particles.add".to_string() } else { format!("; these have: {}", some(&have)) })));
    }
    match system {
        None => Ok((0..l.len()).collect()),
        Some(n) => l.iter().position(|p| p.name == n).map(|i| vec![i]).ok_or_else(|| Error::not_found("particle system", n, l.iter().map(|p| &*p.name))),
    }
}
fn particles_set(s: &mut Session, p: ParticlesSet) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let mut out = vec![];
    for i in systems(&s.doc, &n, p.system.as_deref())? {
        let new = changed(&s.doc.objects[&n].particle_systems[i], &p.settings, "particle setting")?;
        check_system(&s.doc, &new)?;
        out.push(json!({ "system": new.name, "count": new.count, "frames": [num(new.frame_start), num(new.frame_end)], "lifetime": num(new.lifetime), "size": num(new.size) }));
        s.doc.object_mut(&n)?.particle_systems[i] = new;
    }
    Ok(json!({ "object": n, "systems": out }))
}

/// Remove particle systems, and the helper objects that particles.add made for them.
#[derive(Deserialize, JsonSchema)]
struct ParticlesRemove {
    /// default: the active object
    object: Option<String>,
    /// default: all systems of the object
    system: Option<String>,
}
fn particles_remove(s: &mut Session, p: ParticlesRemove) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    let gone = systems(&s.doc, &n, p.system.as_deref())?;
    let o = s.doc.object_mut(&n)?;
    let mut i = 0;
    o.particle_systems.retain(|_| { i += 1; !gone.contains(&(i - 1)) });
    let mut objects = vec![];
    if o.particle_systems.is_empty() {
        let part = |s: &Session, k: &str| s.doc.objects[k].props.get(PART_OF).and_then(|v| v.as_str()) == Some(&n);
        objects = s.doc.objects.keys().filter(|k| part(s, k)).cloned().collect::<Vec<_>>();
        for k in &objects {
            let used = s.doc.objects.iter().any(|(m, o)| !objects.contains(m) && o.particle_systems.iter().any(|p| p.instance_object.as_ref() == Some(k)));
            if !used {
                s.doc.remove(Kind::Object, k)?;
            }
        }
        s.doc.selection.objects.retain(|k| !objects.contains(k));
        if s.doc.selection.active.as_ref().is_some_and(|a| objects.contains(a)) {
            s.doc.selection.active = None;
        }
    }
    Ok(json!({ "object": n, "removed_systems": gone.len(), "removed_objects": objects }))
}

// ---------------------------------------------------------------- force fields

/// Add a force field: wind, turbulence, vortex, a push away from a point, drag. It moves cloth, particles and rigid bodies, and wind blows through the hair and skirts of characters.
///
/// Wind blows along `direction` with `strength` metres per second everywhere (3 = breeze, 8 = fresh, 15 = storm). "force" pushes away from its place and "force" with a negative strength pulls in. "vortex" whirls around its axis, "turbulence" makes the air swirl, "drag" slows things down. Limit it with `range`.
#[derive(Deserialize, JsonSchema)]
struct ForceAdd {
    /// wind, force, vortex, turbulence, drag
    #[serde(rename = "type")]
    ty: String,
    /// wind, vortex, turbulence: speed of the air in m/s (default 6, 3, 3); force: push in m/s^2, for rigid bodies newtons (default 10); drag: share of the speed lost per second (default 1)
    strength: Option<f32>,
    /// default: the 3D cursor
    location: Option<Xyz>,
    /// where the wind blows to, or the axis of a vortex; default [1, 0, 0] for wind and up for the others
    direction: Option<Xyz>,
    /// metres; nothing happens farther away. Default: no limit
    range: Option<f32>,
    /// how fast it gets weaker with distance r: strength / (1 + r)^falloff. Default 0 = the same everywhere, 2 for "force"
    falloff: Option<f32>,
    /// gusts, 0..1; default 0.3 for wind
    noise: Option<f32>,
    /// vortex: air speed along the axis; force: moving air as well
    flow: Option<f32>,
    /// turbulence: size of the swirls in metres; default 1
    size: Option<f32>,
    seed: Option<u32>,
    /// make this object the source instead of a new empty; the wind blows along its own Z axis
    object: Option<String>,
    name: Option<String>,
}
fn force_add(s: &mut Session, p: ForceAdd) -> Result<Value> {
    let (kind, name) = match p.ty.to_lowercase().as_str() {
        "wind" => (ForceKind::Wind, "Wind"),
        "force" | "push" | "attract" | "point" => (ForceKind::Force, "Force"),
        "vortex" | "whirl" | "tornado" => (ForceKind::Vortex, "Vortex"),
        "turbulence" | "noise" => (ForceKind::Turbulence, "Turbulence"),
        "drag" => (ForceKind::Drag, "Drag"),
        t => return Err(Error::not_found("type", t, ["wind", "force", "vortex", "turbulence", "drag"])),
    };
    let strength = p.strength.unwrap_or(match kind {
        ForceKind::Wind => 6.0,
        ForceKind::Force => 10.0,
        ForceKind::Drag => 1.0,
        _ => 3.0,
    });
    let strength = if p.ty.eq_ignore_ascii_case("attract") { -strength.abs() } else { strength };
    let f = ForceField {
        kind,
        strength,
        flow: p.flow.unwrap_or(0.0),
        noise: p.noise.unwrap_or(if kind == ForceKind::Wind { 0.3 } else { 0.0 }),
        falloff_power: p.falloff.unwrap_or(if kind == ForceKind::Force { 2.0 } else { 0.0 }),
        distance_max: p.range.unwrap_or(0.0),
        seed: p.seed.unwrap_or(0),
    };
    if [f.strength, f.flow, f.noise, f.falloff_power, f.distance_max].iter().any(|v| !v.is_finite()) || f.distance_max < 0.0 || f.falloff_power < 0.0 {
        return Err(Error::invalid("range and falloff must not be negative"));
    }
    let up = if kind == ForceKind::Wind { Vec3::X } else { Vec3::Z };
    let dir = p.direction.map_or(up, |d| d.0);
    if dir.length() < 1e-6 {
        return Err(Error::invalid("direction must not be [0, 0, 0]"));
    }
    let n = match &p.object {
        Some(n) => {
            s.doc.object_mut(n)?.force_field = Some(f);
            n.clone()
        }
        None => {
            let at = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
            let n = make_field(s, p.name.as_deref().unwrap_or(name), f, at, dir)?;
            if let Some(k) = p.size {
                s.doc.object_mut(&n)?.scale = Vec3::splat(k.max(1e-3));
            }
            select(s, std::slice::from_ref(&n));
            n
        }
    };
    if kind == ForceKind::Force {
        let heavy = s.doc.objects.iter().filter_map(|(k, o)| o.rigid_body.as_ref().filter(|b| b.kind == RigidBodyKind::Active).map(|b| (b.mass, k))).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((kg, k)) = heavy.filter(|h| strength.abs() < h.0) {
            s.note(format!("\"{k}\" weighs {kg:.0} kg: a push of {:.0} N hardly moves it; take a strength of {:.0} or more, or make it lighter", strength.abs(), kg * 10.0));
        }
    }
    if !s.doc.objects.values().any(|o| o.rigid_body.is_some() || !o.particle_systems.is_empty() || o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Cloth(_)))) && s.doc.armatures.values().all(|a| a.springs.is_empty()) {
        s.note("nothing in the scene feels it yet: it moves cloth (cloth.add), particles (particles.add), rigid bodies (rigidbody.add) and the hair and skirts of characters");
    }
    Ok(json!({ "object": n, "type": name.to_lowercase(), "strength": num(strength), "direction": if p.object.is_none() { xyz(dir.normalize()) } else { Value::Null } }))
}
/// Remove force fields. Empties that were only there for the field go as well.
#[derive(Deserialize, JsonSchema)]
struct ForceRemove {
    /// default: the selection
    objects: Option<Names>,
}
fn force_remove(s: &mut Session, p: ForceRemove) -> Result<Value> {
    let names: Vec<String> = s.targets(p.objects.as_ref())?.into_iter().filter(|n| s.doc.objects[n].force_field.is_some()).collect();
    for n in &names {
        let o = s.doc.object_mut(n)?;
        o.force_field = None;
        if matches!(o.data, ObjectData::Empty) && o.instance_collection.is_none() && s.doc.children_of(n).next().is_none() {
            s.sub("object.delete", json!({ "objects": n }))?;
        }
    }
    if names.is_empty() {
        s.note("none of these objects has a force field");
    }
    Ok(json!({ "removed": names }))
}

// ---------------------------------------------------------------- springs

/// name, stiffness, drag, gravity, radius as share of the bone length, words in bone names
const SPRINGS: &[(&str, f32, f32, f32, f32, &[&str])] = &[
    ("hair", 0.8, 0.4, 0.12, 0.12, &["hair", "bang", "ahoge", "ponytail", "pony", "braid", "twintail", "fringe", "sidelock"]),
    ("ribbon", 0.35, 0.3, 0.2, 0.08, &["ribbon", "string", "strap", "scarf", "tie", "tassel", "lace", "cord", "cloth", "cape", "cloak", "sleeve"]),
    ("skirt", 0.7, 0.45, 0.15, 0.12, &["skirt", "dress", "hem", "coat", "jacket"]),
    ("tail", 0.9, 0.35, 0.03, 0.12, &["tail"]),
    ("ears", 2.5, 0.5, 0.0, 0.1, &["ear", "antenna", "wing", "feather"]),
];
/// Let bone chains swing by themselves: hair, ribbons, skirts, tails, ears.
///
/// Without `bones` it looks for chains by their names ("Hair_L_01", "skirt.003"...). With `bones` give the first bone of each chain; everything below it swings too. Head, neck, chest, arms and legs keep the chains out if the skeleton knows which bones those are (its humanoid map). A chain that has springs already gets the new settings.
#[derive(Deserialize, JsonSchema)]
struct SpringAdd {
    /// the armature; default: the active object, or the only armature there is
    armature: Option<String>,
    /// first bones of the chains, or patterns like "Hair*"; default: found by name
    bones: Option<Names>,
    /// hair, ribbon, skirt, tail, ears; default: guessed from the bone names
    preset: Option<String>,
    /// how strongly it goes back to its pose: 0.2 = limp, 1 = hair, 3 = stiff
    stiffness: Option<f32>,
    /// 0 = swings for long, 1 = stops at once
    drag: Option<f32>,
    /// pull downwards; 0 keeps the modelled shape
    gravity: Option<f32>,
    /// thickness of the strands in metres, for keeping out of the body
    radius: Option<f32>,
    /// make the body keep the chains out; default true
    collide: Option<bool>,
}
fn find_armature(s: &Session, name: Option<&str>) -> Result<(String, String)> {
    let data = |n: &str| match s.doc.objects.get(n).map(|o| &o.data) {
        Some(ObjectData::Armature(a)) => Some(a.clone()),
        _ => None,
    };
    if let Some(n) = name {
        s.doc.object(n)?;
        return data(n).map(|a| (n.to_string(), a)).ok_or_else(|| Error::invalid(format!("\"{n}\" is not an armature")));
    }
    if let Some((n, a)) = s.doc.selection.active.as_ref().and_then(|n| Some((n.clone(), data(n)?))) {
        return Ok((n, a));
    }
    let all: Vec<&String> = s.doc.objects.keys().filter(|n| data(n).is_some()).collect();
    match &all[..] {
        [n] => Ok((n.to_string(), data(n).unwrap())),
        [] => Err(Error::invalid("there is no armature; springs need bones (armature.add)")),
        l => Err(Error::invalid(format!("which armature? pass \"armature\": {}", some(&l.iter().map(|n| n.to_string()).collect::<Vec<_>>())))),
    }
}
/// The bones below `root`, one list per strand; side branches become strands of their own.
fn strands(a: &Armature, root: &str) -> Vec<Vec<String>> {
    let mut out = vec![];
    let mut todo = vec![root.to_string()];
    while let Some(first) = todo.pop() {
        let mut chain = vec![first];
        loop {
            let last = chain.last().unwrap().clone();
            let tail = a.bones[&last].tail;
            let mut kids: Vec<&String> = a.bones.iter().filter(|(_, b)| b.parent.as_deref() == Some(&last)).map(|b| b.0).collect();
            kids.sort_by(|x, y| a.bones[*x].head.distance(tail).total_cmp(&a.bones[*y].head.distance(tail)));
            if kids.is_empty() || chain.len() > a.bones.len() {
                break;
            }
            let next = kids.remove(0).clone();
            todo.extend(kids.into_iter().cloned());
            chain.push(next);
        }
        out.push(chain);
    }
    out
}
fn spring_word<'a>(bone: &str) -> Option<&'a (&'a str, f32, f32, f32, f32, &'a [&'a str])> {
    let l = bone.to_lowercase();
    // "ponytail" is hair, "heart" has no ears: look for whole words where the word is short
    let parts: Vec<&str> = l.split(|c: char| !c.is_ascii_alphabetic()).collect();
    SPRINGS.iter().find(|p| p.5.iter().any(|w| if w.len() > 4 { l.contains(w) } else { parts.iter().any(|x| x == w || x.strip_suffix('s') == Some(w)) || (w.len() == 4 && l.contains(w)) }))
}
fn spring_add(s: &mut Session, p: SpringAdd) -> Result<Value> {
    let (object, data) = find_armature(s, p.armature.as_deref())?;
    let a = s.doc.armature(&data)?.clone();
    let preset = p.preset.as_deref().map(|n| {
        let n = n.to_lowercase();
        SPRINGS.iter().find(|q| q.0 == n || q.0.trim_end_matches('s') == n).ok_or_else(|| Error::not_found("preset", &n, SPRINGS.iter().map(|q| q.0)))
    }).transpose()?;
    let human = |b: &str| a.humanoid.values().any(|v| v == b);
    let hits: Vec<String> = match &p.bones {
        Some(names) => {
            let mut out = vec![];
            for n in names.list() {
                let l: Vec<String> = if a.bones.contains_key(n) { vec![n.clone()] } else { a.bones.keys().filter(|k| n.contains('*') && matches(n, k)).cloned().collect() };
                if l.is_empty() {
                    return Err(Error::not_found("bone", n, a.bones.keys().map(|k| &**k)));
                }
                out.extend(l);
            }
            out
        }
        None => a.bones.keys().filter(|b| !human(b) && spring_word(b).is_some_and(|w| preset.is_none_or(|p| p.0 == w.0))).cloned().collect(),
    };
    // only the topmost of each family
    let below = |b: &str| {
        let mut b = a.bones[b].parent.clone();
        for _ in 0..a.bones.len() {
            let Some(x) = b else { return false };
            if hits.contains(&x) {
                return true;
            }
            b = a.bones.get(&x).and_then(|x| x.parent.clone());
        }
        false
    };
    let roots: Vec<String> = hits.iter().filter(|b| !below(b)).cloned().collect();
    if roots.is_empty() {
        return Err(Error::invalid(format!("no bones of \"{object}\" look like {}; name the first bone of each chain in \"bones\" ({})", preset.map_or("hair, ribbons, skirts, tails or ears", |p| p.0), some(&a.bones.keys().cloned().collect::<Vec<_>>()))));
    }
    let body = if p.collide.unwrap_or(true) { body_colliders(s, &object, &a) } else { vec![] };
    let face = if p.collide.unwrap_or(true) { face(&a) } else { None };
    let mut springs = a.springs.clone();
    let mut out = vec![];
    for root in &roots {
        for (i, bones) in strands(&a, root).into_iter().enumerate() {
            // where a character's own body hangs on the chain, the spring ends
            let bones: Vec<String> = bones.into_iter().take_while(|b| !human(b)).collect();
            if bones.is_empty() {
                continue;
            }
            let k = preset.or_else(|| spring_word(root)).unwrap_or(&SPRINGS[0]);
            let length = bones.iter().map(|b| a.bones[b].length()).sum::<f32>() / bones.len() as f32;
            let radius = p.radius.unwrap_or((length * k.4).clamp(0.001, 0.1));
            let mut c = SpringChain {
                name: if i == 0 { root.clone() } else { bones[0].clone() },
                bones: bones.clone(),
                stiffness: p.stiffness.unwrap_or(k.1),
                drag: p.drag.unwrap_or(k.2),
                gravity: p.gravity.unwrap_or(k.3),
                radius,
                ..Default::default()
            };
            if !(c.stiffness >= 0.0) || !(0.0..=1.0).contains(&c.drag) || !(c.radius >= 0.0) || !c.gravity.is_finite() {
                return Err(Error::invalid("stiffness and radius must not be negative, drag goes from 0 to 1"));
            }
            c.colliders = body.iter().chain(face.iter().filter(|_| k.0 == "hair")).filter_map(|b| fit(b, &a, &bones, radius)).collect();
            springs.retain(|x| !x.bones.iter().any(|b| bones.contains(b)));
            out.push(json!({ "chain": c.name, "bones": bones.len(), "like": k.0, "colliders": c.colliders.len() }));
            springs.push(c);
        }
    }
    s.doc.armature_mut(&data)?.springs = springs;
    if body.is_empty() && p.collide != Some(false) {
        s.note("the chains can pass through the body: the armature has no humanoid map that says which bones are head, chest and legs");
    }
    select(s, std::slice::from_ref(&object));
    Ok(json!({ "armature": object, "chains": listed(out) }))
}
/// A capsule around a bone of the body, in armature space at rest, and its bone.
struct Limb {
    bone: String,
    a: Vec3,
    b: Vec3,
    radius: f32,
}
/// Limbs as thick as the skinned mesh around them.
fn body_colliders(s: &Session, object: &str, a: &Armature) -> Vec<Limb> {
    const PARTS: &[(&str, f32)] = &[("head", 0.5), ("neck", 0.45), ("upperChest", 0.6), ("chest", 0.6), ("spine", 0.6), ("hips", 0.8), ("leftUpperLeg", 0.18), ("rightUpperLeg", 0.18), ("leftLowerLeg", 0.13), ("rightLowerLeg", 0.13), ("leftUpperArm", 0.16), ("rightUpperArm", 0.16), ("leftLowerArm", 0.13), ("rightLowerArm", 0.13)];
    let limbs: Vec<(&String, &Bone, f32)> = PARTS.iter().filter_map(|(h, r)| { let n = a.humanoid.get(*h)?; Some((n, a.bones.get(n)?, *r)) }).collect();
    // distances of the skin to the bone it follows most
    let mut far: Vec<Vec<f32>> = vec![vec![]; limbs.len()];
    for o in s.doc.objects.values() {
        let on = o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object: Some(x), .. } if x == object));
        let ObjectData::Mesh(m) = &o.data else { continue };
        let Some(m) = s.doc.meshes.get(m).filter(|_| on) else { continue };
        let which: Vec<Option<usize>> = m.vertex_groups.iter().map(|g| limbs.iter().position(|l| l.0 == g)).collect();
        for (i, p) in m.positions.iter().enumerate() {
            let Some(w) = m.deform.of(i).iter().max_by(|a, b| a.weight.total_cmp(&b.weight)) else { continue };
            let Some(l) = which.get(w.group as usize).copied().flatten() else { continue };
            let b = limbs[l].1;
            let d = b.tail - b.head;
            let t = ((*p - b.head).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0);
            far[l].push(p.distance(b.head + d * t));
        }
    }
    limbs
        .iter()
        .zip(far)
        .map(|((n, b, share), mut d)| {
            let len = b.length();
            let radius = if d.len() >= 8 {
                d.sort_by(f32::total_cmp);
                d[d.len() * 6 / 10]
            } else {
                len * share
            };
            Limb { bone: n.to_string(), a: b.head, b: b.tail, radius: radius.min(len * 2.0) }
        })
        .filter(|l| l.radius > 1e-4)
        .collect()
}
/// The space in front of the eyes: the hair of somebody who bends down falls beside the face.
fn face(a: &Armature) -> Option<Limb> {
    let b = |r: &str| { let n = a.humanoid.get(r)?; Some((n, a.bones.get(n)?)) };
    let ((n, h), (_, l), (_, r)) = (b("head")?, b("leftEye")?, b("rightEye")?);
    let (mid, wide) = ((l.head + r.head) / 2.0, l.head.distance(r.head));
    let up = (h.tail - h.head).normalize_or_zero();
    let ahead = (mid - h.head).reject_from(up).normalize_or_zero();
    (wide > 1e-3 && ahead != Vec3::ZERO).then(|| { let c = mid - up * 0.4 * wide; Limb { bone: n.to_string(), a: c, b: c + ahead * 5.0 * wide, radius: wide } })
}
/// The limb as a collider for one chain: never so thick that the chain touches it at rest.
fn fit(l: &Limb, a: &Armature, chain: &[String], radius: f32) -> Option<SpringCollider> {
    if chain.contains(&l.bone) {
        return None;
    }
    let d = l.b - l.a;
    let near = |p: Vec3| { let t = ((p - l.a).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0); p.distance(l.a + d * t) };
    let free = chain.iter().map(|b| near(a.bones[b].tail)).fold(f32::INFINITY, f32::min) - radius;
    let r = l.radius.min(free);
    if r < l.radius * 0.3 {
        return None;
    }
    let to_bone = a.bones[&l.bone].rest_matrix().inverse();
    Some(SpringCollider { bone: l.bone.clone(), offset: to_bone.transform_point3(l.a), tail: to_bone.transform_point3(l.b), radius: r })
}
/// Stop bone chains from swinging.
#[derive(Deserialize, JsonSchema)]
struct SpringRemove {
    armature: Option<String>,
    /// names of chains or of bones in them, patterns allowed; default: all chains
    chains: Option<Names>,
}
fn spring_remove(s: &mut Session, p: SpringRemove) -> Result<Value> {
    let (object, data) = find_armature(s, p.armature.as_deref())?;
    let hit = |c: &SpringChain| p.chains.as_ref().is_none_or(|n| n.list().iter().any(|n| matches(n, &c.name) || c.bones.iter().any(|b| matches(n, b))));
    let mut gone = vec![];
    s.doc.armature_mut(&data)?.springs.retain(|c| { if hit(c) { gone.push(c.name.clone()); } !hit(c) });
    if gone.is_empty() {
        s.note(format!("no such chain on \"{object}\""));
    }
    Ok(json!({ "armature": object, "removed": gone }))
}

// ---------------------------------------------------------------- baking and looking

/// Turn physics into keyframes: rigid bodies get location and rotation keys, swinging bones get pose keys.
///
/// Afterwards they no longer depend on the simulation: they can be edited, exported, and look the same whatever else changes. The bodies follow their keys and still push others. Cloth and particles stay simulated. Without `objects` everything that can be baked is baked.
#[derive(Deserialize, JsonSchema)]
struct Bake {
    objects: Option<Names>,
    /// default: first frame of the scene
    frame_start: Option<i32>,
    /// default: last frame of the scene
    frame_end: Option<i32>,
}
/// Frames that matter: while nothing changes, only the ends of the pause.
fn needed(rows: &[Vec<f32>], still: f32) -> Vec<usize> {
    let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= still);
    let n = rows.len();
    let mut out = vec![];
    for i in 0..n {
        let quiet = i > 0 && i + 1 < n && out.last().is_some_and(|l: &usize| same(&rows[i], &rows[*l])) && same(&rows[i], &rows[i + 1]);
        if !quiet {
            out.push(i);
        }
    }
    out
}
fn write_keys(a: &mut Action, path: &str, frames: &[f32], rows: &[Vec<f32>]) {
    let keep = needed(rows, 1e-5);
    let (first, last) = (frames[0], frames[frames.len() - 1]);
    for i in 0..rows[0].len() {
        let c = a.curve_mut(path, i as u32);
        c.keyframes.retain(|k| k.frame < first || k.frame > last);
        c.keyframes.extend(keep.iter().map(|f| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(frames[*f], rows[*f][i]) }));
        c.keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        c.update_handles();
    }
}
/// Rotations as (w, x, y, z), each on the same side as the one before.
fn smooth_turns(q: impl Iterator<Item = Quat>) -> Vec<Vec<f32>> {
    let mut last = Quat::IDENTITY;
    q.map(|q| {
        last = if last.dot(q) < 0.0 { -q } else { q };
        vec![last.w, last.x, last.y, last.z]
    })
    .collect()
}
fn bake(s: &mut Session, p: Bake) -> Result<Value> {
    let scene = &s.doc.scene;
    let (from, to) = (p.frame_start.unwrap_or(scene.frame_start), p.frame_end.unwrap_or(scene.frame_end));
    if to < from || to as i64 - from as i64 > 100_000 {
        return Err(Error::invalid(format!("frame_end ({to}) must come after frame_start ({from})")));
    }
    let moves = |o: &Object| o.rigid_body.as_ref().is_some_and(|b| b.enabled && !b.kinematic && b.kind == RigidBodyKind::Active);
    let list = match &p.objects {
        Some(n) => s.targets(Some(n))?,
        None => s.doc.objects.keys().cloned().collect(),
    };
    let swings = |s: &Session, n: &str| match &s.doc.objects[n].data {
        ObjectData::Armature(a) => s.doc.armatures.get(a).filter(|a| !a.springs.is_empty()).cloned(),
        _ => None,
    };
    let bodies: Vec<String> = list.iter().filter(|n| moves(&s.doc.objects[*n])).cloned().collect();
    let rigs: Vec<(String, Arc<Armature>)> = list.iter().filter_map(|n| Some((n.clone(), swings(s, n)?))).collect();
    if bodies.is_empty() && rigs.is_empty() {
        let soft = list.iter().any(|n| { let o = &s.doc.objects[n]; !o.particle_systems.is_empty() || o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Cloth(_))) });
        return Err(Error::invalid(if soft { "cloth and particles cannot become keyframes; they are computed the same way every time, so there is no need to. To keep the shape of one frame use object.convert" } else { "nothing here moves by physics: no active rigid bodies and no springs" }));
    }
    for n in &bodies {
        if s.doc.objects[n].parent_bone.is_some() {
            return Err(Error::invalid(format!("\"{n}\" hangs on a bone; take it off first with object.unparent")));
        }
    }
    // springs of these bones only
    let strands: Vec<Vec<usize>> = rigs.iter().map(|(_, a)| {
        let mut b: Vec<usize> = a.springs.iter().flat_map(|c| &c.bones).filter_map(|b| a.bones.get_index_of(b)).collect();
        b.sort_unstable();
        b.dedup();
        b
    }).collect();
    let frames: Vec<f32> = (from..=to).map(|f| f as f32).collect();
    let mut places: Vec<Vec<Mat4>> = vec![Vec::with_capacity(frames.len()); bodies.len()];
    let mut turns: Vec<Vec<Vec<Quat>>> = strands.iter().map(|b| vec![Vec::with_capacity(frames.len()); b.len()]).collect();
    for (i, f) in frames.iter().enumerate() {
        s.progress(i as f32 / frames.len() as f32, "running the physics")?;
        let e = s.eval_at(*f);
        for (n, out) in bodies.iter().zip(&mut places) {
            let o = &s.doc.objects[n];
            let base = o.parent.as_ref().and_then(|p| e.objects.get(p)).map_or(Mat4::IDENTITY, |p| Mat4::from(p.matrix_world)) * o.matrix_parent_inverse;
            let world = e.objects.get(n).map_or(Mat4::IDENTITY, |x| Mat4::from(x.matrix_world));
            out.push(if base.determinant().abs() > 1e-12 { base.inverse() * world } else { world });
        }
        for (((n, a), bones), out) in rigs.iter().zip(&strands).zip(&mut turns) {
            let Some(x) = e.objects.get(n).filter(|x| x.bones.len() == a.bones.len()) else { return Err(Error::other(format!("the bones of \"{n}\" were not evaluated"))) };
            for (b, out) in bones.iter().zip(out) {
                let bone = &a.bones[*b];
                let base = match bone.parent.as_ref().and_then(|p| a.bones.get_index_of(p)) {
                    Some(p) => Mat4::from(x.bones[p]) * a.bones[p].rest_matrix().inverse() * bone.rest_matrix(),
                    None => bone.rest_matrix(),
                };
                out.push((base.inverse() * Mat4::from(x.bones[*b])).to_scale_rotation_translation().1.normalize());
            }
        }
    }
    for (n, m) in bodies.iter().zip(&places) {
        let parts: Vec<(Vec3, Quat)> = m.iter().map(|m| { let (_, q, t) = m.to_scale_rotation_translation(); (t, q) }).collect();
        let a = s.doc.ensure_action(Kind::Object, n)?;
        a.fcurves.retain(|c| !c.data_path.starts_with("rotation"));
        write_keys(a, "location", &frames, &parts.iter().map(|p| p.0.to_array().to_vec()).collect::<Vec<_>>());
        write_keys(a, "rotation_quaternion", &frames, &smooth_turns(parts.iter().map(|p| p.1)));
        let o = s.doc.object_mut(n)?;
        o.rotation_mode = RotationMode::Quaternion;
        o.rigid_body.as_mut().unwrap().kinematic = true;
    }
    for (((n, a), bones), turns) in rigs.iter().zip(&strands).zip(&turns) {
        for (b, q) in bones.iter().zip(turns) {
            let name = a.bones.get_index(*b).unwrap().0;
            s.doc.object_mut(n)?.pose.bones.entry(name.clone()).or_default().rotation_mode = RotationMode::Quaternion;
            let path = format!("pose.bones[{}].rotation_quaternion", json!(name));
            write_keys(s.doc.ensure_action(Kind::Object, n)?, &path, &frames, &smooth_turns(q.iter().copied()));
        }
        let ObjectData::Armature(data) = s.doc.objects[n].data.clone() else { unreachable!() };
        s.doc.armature_mut(&data)?.springs.clear();
    }
    Ok(json!({ "bodies": bodies.len(), "armatures": rigs.iter().map(|r| &r.0).collect::<Vec<_>>(), "frames": [from, to] }))
}

/// What moves by physics in this scene, and what looks wrong with it.
///
/// Lists rigid bodies, cloth, colliders, particles, force fields and springs. `warnings` names the usual mistakes: things that start inside each other, nothing to land on, meshes too coarse to fold, open colliders.
#[derive(Deserialize, JsonSchema)]
struct SimInfo {}
fn info(s: &mut Session, _: SimInfo) -> Result<Value> {
    let first = s.doc.scene.frame_start as f32;
    let now = s.eval();
    let start = s.eval_at(first);
    let d = s.doc.clone();
    let mut warn: Vec<String> = vec![];
    let (mut rigid, mut cloth, mut colliders, mut particles, mut forces, mut springs) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let any_collider = |not: &str| d.objects.iter().any(|(n, o)| n != not && is_collider(o));
    let mut kinds = [0usize; 2];
    for (n, o) in &d.objects {
        let shape = start.objects.get(n).and_then(|x| x.render_mesh.as_ref());
        if let Some(b) = &o.rigid_body {
            rigid.push(body_info(n, b));
            kinds[(b.kind == RigidBodyKind::Active) as usize] += b.enabled as usize;
            if b.enabled && b.kind == RigidBodyKind::Active && !b.kinematic && has_keys(&d, o, &["location", "rotation"]) {
                warn.push(format!("the keyframes of \"{n}\" have no effect, physics moves it; rigidbody.set {{\"kinematic\": true}} makes it follow them"));
            }
        }
        for m in &o.modifiers {
            match &m.kind {
                ModifierKind::Cloth(c) => {
                    let mesh = start.objects.get(n).and_then(|x| x.mesh.as_ref());
                    let group = mesh.and_then(|m| m.vertex_groups.iter().position(|g| *g == c.pin_group));
                    let held = mesh.zip(group).map_or(0, |(m, g)| (0..m.vert_count()).filter(|v| m.deform.weight(*v, g as u32) > 0.0).count());
                    let count = mesh.map_or(0, |m| m.vert_count());
                    cloth.push(json!({ "object": n, "vertices": count, "pinned": held, "self_collision": c.use_self_collision, "from_frame": num(c.frame_start) }));
                    if !c.pin_group.is_empty() && held == 0 {
                        warn.push(format!("cloth \"{n}\": nothing is in its pin group \"{}\"; pin it again with cloth.add", c.pin_group));
                    }
                    if held == 0 && !any_collider(n) {
                        warn.push(format!("cloth \"{n}\" is neither pinned nor is there anything to fall on"));
                    }
                    if count < 200 {
                        warn.push(format!("cloth \"{n}\" has only {count} vertices, it cannot fold; subdivide the mesh"));
                    }
                    if c.pressure != 0.0 && shape.is_some_and(|m| !is_closed(m)) {
                        warn.push(format!("cloth \"{n}\" has pressure but holes in its mesh; it needs a closed one"));
                    }
                }
                ModifierKind::Collision { thickness, .. } => {
                    colliders.push(json!({ "object": n, "thickness": num(*thickness) }));
                    if let Some(m) = shape.filter(|m| !is_closed(m) && m.bounds.size().min_element() > 0.05 * m.bounds.size().max_element()) {
                        warn.push(format!("collider \"{n}\" is open ({} triangles, not a closed surface): it stops things, but what starts inside is not pushed out", m.tri_count()));
                    }
                }
                _ => {}
            }
        }
        for p in &o.particle_systems {
            let alive = now.instances.iter().filter(|i| &*i.object == n && i.particle_age >= 0.0).count();
            particles.push(json!({ "object": n, "system": p.name, "count": p.count, "frames": [num(p.frame_start), num(p.frame_end)], "lifetime": num(p.lifetime), "alive_now": alive }));
            if p.frame_start > d.scene.frame_end as f32 || p.frame_end + p.lifetime < first {
                warn.push(format!("particles \"{}\" of \"{n}\" live only from frame {} to {}, outside the scene", p.name, p.frame_start, p.frame_end + p.lifetime));
            }
            if p.collide && !any_collider(n) {
                warn.push(format!("particles \"{}\" of \"{n}\" should bounce, but no object is a collider (collision.add)", p.name));
            }
            if p.instance_object.as_ref().is_some_and(|o| !d.objects.contains_key(o)) {
                warn.push(format!("particles \"{}\" of \"{n}\" draw an object that is gone: \"{}\"", p.name, p.instance_object.as_ref().unwrap()));
            }
        }
        if let Some(f) = &o.force_field {
            forces.push(json!({ "object": n, "type": f.kind, "strength": num(f.strength), "range": if f.distance_max > 0.0 { num(f.distance_max) } else { json!("everywhere") } }));
        }
        if let ObjectData::Armature(a) = &o.data {
            for c in d.armatures.get(a).iter().flat_map(|a| &a.springs) {
                springs.push(json!({ "armature": n, "chain": c.name, "bones": c.bones.len(), "colliders": c.colliders.len() }));
            }
        }
    }
    if kinds[1] > 0 && kinds[0] == 0 {
        warn.push("bodies fall for ever: no passive body (rigidbody.add {\"type\": \"passive\"})".into());
    }
    if !rigid.is_empty() {
        warn.extend(check_bodies(&bodies(s)));
    }
    let mut v = json!({ "frames": [s.doc.scene.frame_start, s.doc.scene.frame_end] });
    for (k, l) in [("rigid_bodies", rigid), ("cloth", cloth), ("colliders", colliders), ("particles", particles), ("forces", forces), ("springs", springs)] {
        if !l.is_empty() {
            v[k] = listed(l);
        }
    }
    if v.as_object().unwrap().len() == 1 {
        s.note("nothing in this scene moves by physics");
    }
    // what is computed by now; frames are computed when they are first shown
    let ready: Vec<Value> = s.simulated().into_iter().filter_map(|x| {
        warn.extend(x.warnings.iter().filter(|w| !warn.contains(w)).cloned().collect::<Vec<_>>());
        let (a, b) = x.frames?;
        let kind = match x.kind { genga_eval::SimKind::RigidBodies => "rigid bodies", genga_eval::SimKind::Springs => "springs", genga_eval::SimKind::Cloth => "cloth", genga_eval::SimKind::Particles => "particles" };
        let mut v = json!({ "what": kind, "frames": [num(a), num(b)] });
        if !x.object.is_empty() {
            v["object"] = json!(&*x.object);
        }
        Some(v)
    }).collect();
    if !ready.is_empty() {
        v["computed"] = listed(ready);
    }
    let more = warn.len().saturating_sub(20);
    warn.truncate(20);
    if more > 0 {
        warn.push(format!("and {more} more"));
    }
    v["warnings"] = json!(warn);
    Ok(v)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("rigidbody.add", rigid_add);
    r.op("rigidbody.set", rigid_set);
    r.op("rigidbody.remove", rigid_remove);
    r.op("cloth.add", cloth_add);
    r.op("cloth.remove", cloth_remove);
    r.op("collision.add", collision_add);
    r.op("collision.remove", collision_remove);
    r.op("particles.add", particles_add);
    r.op("particles.set", particles_set);
    r.op("particles.remove", particles_remove);
    r.op("force.add", force_add);
    r.op("force.remove", force_remove);
    r.op("spring.add", spring_add);
    r.op("spring.remove", spring_remove);
    r.op("sim.bake", bake);
    r.op("sim.info", info).read_only();
}
