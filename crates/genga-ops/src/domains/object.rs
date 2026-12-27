//! Objects: making, moving, copying, parenting, joining.

use crate::{
    domains::{file::select, places, scene::own_materials},
    *,
};
use genga_core::*;
use genga_geo::join::{Part, join as join_meshes};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

/// Where a new object goes. Flattened into the operators that make objects.
#[derive(Clone, Default, Deserialize, JsonSchema)]
pub(crate) struct Placement {
    /// gets a number when the name is taken
    pub name: Option<String>,
    /// world position; default: the 3D cursor (the origin unless moved)
    pub location: Option<Xyz>,
    /// degrees, XYZ Euler
    pub rotation: Option<Xyz>,
    pub scale: Option<Xyz>,
    /// object to attach to; the new object stays at the given world position
    pub parent: Option<String>,
    /// collection to put it in (made if missing)
    pub collection: Option<String>,
}
/// Add an object for `data`, place it and select it. Returns its name.
pub(crate) fn place_new(s: &mut Session, data: ObjectData, name: &str, p: &Placement) -> Result<String> {
    let mut o = Object::new(data);
    o.location = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
    o.rotation_euler = p.rotation.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians));
    o.scale = p.scale.map_or(Vec3::ONE, |x| x.0);
    let n = s.doc.add_object(p.name.as_deref().unwrap_or(name), o);
    if let Some(c) = &p.collection {
        s.sub("collection.link", json!({ "collection": c, "objects": n }))?;
    }
    if let Some(parent) = &p.parent {
        set_parent(s, &n, parent, None, true)?;
    }
    select(s, std::slice::from_ref(&n));
    Ok(n)
}

/// Add an object: a shape (cube, sphere, cylinder, cone, torus, plane, grid, circle, capsule, rounded_box, ico_sphere, pyramid, prism (a gable roof, ridge along Y), monkey), an empty, a camera or a light (point, sun, spot, area).
///
/// `size` is the finished size in metres: `{"type": "cube", "size": [4, 0.2, 3]}` is a wall. For text use text.add, for curves curve.add, for skeletons armature.add.
#[derive(Deserialize, JsonSchema)]
struct Add {
    #[serde(rename = "type")]
    ty: String,
    #[serde(flatten)]
    place: Placement,
    /// full size in metres, [x, y, z] or one number for the largest side
    size: Option<Xyz>,
    /// settings of the shape: segments, rings, radius, depth, vertices... (see mesh primitives)
    params: Option<serde_json::Map<String, Value>>,
    /// existing material to use
    material: Option<String>,
    /// make a simple material of this colour
    color: Option<Color>,
    /// smooth shading, hard corners stay hard; default depends on the shape
    smooth: Option<bool>,
}
const SHAPES: [&str; 15] = ["cube", "rounded_box", "sphere", "ico_sphere", "cylinder", "cone", "pyramid", "prism", "torus", "capsule", "plane", "grid", "circle", "monkey", "empty"];
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let ty = p.ty.to_lowercase();
    let place = || {
        let mut v = json!({});
        let q = &p.place;
        for (k, x) in [("name", json!(q.name)), ("location", json!(q.location)), ("rotation", json!(q.rotation)), ("parent", json!(q.parent)), ("collection", json!(q.collection))] {
            if !x.is_null() {
                v[k] = x;
            }
        }
        v
    };
    match &*ty {
        "camera" => return s.sub("camera.add", place()),
        "light" | "point" | "point_light" | "sun" | "sun_light" | "spot" | "spot_light" | "area" | "area_light" => {
            let mut v = place();
            v["type"] = json!(ty.trim_end_matches("_light").replace("light", "point").to_uppercase());
            if let Some(c) = p.color {
                v["color"] = json!(c.rgb());
            }
            return s.sub("light.add", v);
        }
        "text" | "font" => return Err(Error::invalid("use text.add {\"text\": \"...\"} for text")),
        "curve" => return Err(Error::invalid("use curve.add for curves")),
        "armature" => return Err(Error::invalid("use armature.add for skeletons")),
        "empty" => {
            let n = place_new(s, ObjectData::Empty, "Empty", &p.place)?;
            return Ok(places(s, &[n]));
        }
        _ => {}
    }
    // two everyday shapes that a cone and a cylinder make, set straight to the axes
    let (base_shape, sides) = match &*ty {
        "pyramid" => ("cone", 4),
        "prism" => ("cylinder", 3),
        t => (t, 0),
    };
    let mut shape = serde_json::to_value(Primitive::from_name(base_shape).map_err(|_| Error::not_found("shape", &ty, SHAPES))?)?;
    if sides > 0 {
        shape["vertices"] = json!(sides);
    }
    for (k, v) in p.params.iter().flatten() {
        let o = shape.as_object_mut().unwrap();
        if k == "shape" || !o.contains_key(k) {
            return Err(Error::not_found(&format!("{ty} setting"), k, o.keys().map(|k| &**k).filter(|k| *k != "shape")));
        }
        o.insert(k.clone(), v.clone());
    }
    // rounder than Blender's 32, so that a table top does not show its corners
    if sides == 0 && matches!(shape["shape"].as_str(), Some("cylinder" | "cone" | "circle")) && !p.params.as_ref().is_some_and(|q| q.contains_key("vertices")) {
        shape["vertices"] = json!(64);
    }
    let faces: f64 = shape.as_object().into_iter().flatten().filter(|(k, _)| *k != "subdivisions").filter_map(|(_, v)| v.as_u64()).map(|v| v.max(1) as f64).product();
    if faces > 4e6 {
        return Err(Error::invalid(format!("params: a {ty} with about {faces:.0} faces is too much; stay below 4 million (256 x 128 is round enough for a close-up)")));
    }
    let prim: Primitive = serde_json::from_value(shape).map_err(|e| Error::invalid(format!("params: {e}")))?;
    let label = prim.label();
    let mut mesh = prim.build();
    if sides > 0 {
        let first = mesh.positions[0];
        let turn = Quat::from_rotation_z(if sides == 4 { std::f32::consts::PI / 4.0 } else { std::f32::consts::PI / 2.0 } - first.y.atan2(first.x));
        // the ridge of a prism lies along Y
        let turn = if sides == 3 { Quat::from_rotation_x(std::f32::consts::PI / 2.0) * turn } else { turn };
        mesh.positions.make_mut().iter_mut().for_each(|p| *p = turn * *p);
        mesh.touch();
        let middle = mesh.bounds().center();
        mesh.positions.make_mut().iter_mut().for_each(|p| *p -= middle);
        mesh.set_smooth(false);
        mesh.touch();
    }
    if let Some(size) = p.size {
        let have = mesh.bounds().size();
        let want = size.0;
        // one number means the largest side
        let f = if want.x == want.y && want.y == want.z { Vec3::splat(want.x / have.max_element().max(1e-9)) } else { Vec3::from_array(std::array::from_fn(|i| if have[i] > 1e-9 { want[i] / have[i] } else { 1.0 })) };
        if !f.is_finite() || f.min_element() <= 0.0 {
            return Err(Error::invalid(format!("size must be positive, got {want}")));
        }
        mesh = match resized(&prim, f).filter(|_| sides == 0) {
            Some(q) => q.build(),
            None => {
                mesh.positions.make_mut().iter_mut().for_each(|p| *p *= f);
                mesh.touch();
                mesh
            }
        };
    }
    match p.smooth {
        Some(false) => mesh.set_smooth(false),
        // shapes with round parts already have the right faces smooth (a cylinder has flat ends)
        Some(true) if mesh.face_smooth.iter().all(|f| *f == 0) => mesh.set_smooth_by_angle(60f32.to_radians()),
        _ => {}
    }
    let label = match sides {
        4 => "Pyramid",
        3 => "Prism",
        _ => label,
    };
    let base = p.place.name.clone().unwrap_or(label.into());
    let material = match (&p.material, p.color) {
        (Some(m), _) => {
            s.doc.material(m)?;
            Some(m.clone())
        }
        (None, Some(c)) => Some(s.doc.add_material(&base, Material::simple(c.rgb(), 0.0, 0.5))),
        _ => None,
    };
    mesh.materials = material.into_iter().map(Some).collect();
    let m = s.doc.add_mesh(&base, mesh);
    let n = place_new(s, ObjectData::Mesh(m), label, &p.place)?;
    Ok(places(s, &[n]))
}
/// The same recipe scaled by `f`, where the recipe can say it.
fn resized(p: &Primitive, f: Vec3) -> Option<Primitive> {
    let even = f.x == f.y && f.y == f.z;
    let mut q = p.clone();
    match &mut q {
        Primitive::RoundedBox { size, radius, .. } => {
            *size *= f;
            *radius *= f.min_element();
        }
        Primitive::Cylinder { radius, depth, .. } if f.x == f.y => (*radius, *depth) = (*radius * f.x, *depth * f.z),
        Primitive::Cone { radius1, radius2, depth, .. } if f.x == f.y => (*radius1, *radius2, *depth) = (*radius1 * f.x, *radius2 * f.x, *depth * f.z),
        Primitive::Plane { size } | Primitive::Grid { size, .. } if f.x == f.y => *size *= f.x,
        Primitive::Circle { radius, .. } if f.x == f.y => *radius *= f.x,
        Primitive::Cube { size } if even => *size *= f.x,
        Primitive::UvSphere { radius, .. } | Primitive::IcoSphere { radius, .. } if even => *radius *= f.x,
        Primitive::Capsule { radius, depth, .. } if even => (*radius, *depth) = (*radius * f.x, *depth * f.x),
        Primitive::Torus { major_radius, minor_radius, .. } if even => (*major_radius, *minor_radius) = (*major_radius * f.x, *minor_radius * f.x),
        _ => return None,
    }
    Some(q)
}

/// Delete objects. Children stay where they are unless `children` is true; the collision shapes and lights that asset.finish made go with their asset.
#[derive(Deserialize, JsonSchema)]
struct Delete {
    objects: Option<Names>,
    /// delete everything parented to them too
    #[serde(default)]
    children: bool,
}
fn delete(s: &mut Session, p: Delete) -> Result<Value> {
    let mut names: IndexSet<String> = s.targets(p.objects.as_ref())?.into_iter().collect();
    if p.children {
        names = names.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    }
    let along: Vec<String> = names.iter().flat_map(|n| s.doc.children_of(n)).filter(|c| super::asset_finish::goes_along(&s.doc, c)).map(String::from).collect();
    names.extend(along);
    let kids: Vec<String> = names.iter().flat_map(|n| s.doc.children_of(n)).filter(|c| !names.contains(*c)).map(String::from).collect();
    let orphans: Vec<(String, Affine3A)> = kids.into_iter().map(|c| s.matrix_world(&c).map(|m| (c, m))).collect::<Result<_>>()?;
    let before: IndexSet<(Kind, String)> = s.doc.orphans().into_iter().collect();
    for n in &names {
        s.doc.remove(Kind::Object, n)?;
    }
    // their own meshes, lights... go with them; shared materials and images stay
    for (k, n) in s.doc.orphans() {
        if !before.contains(&(k, n.clone())) && matches!(k, Kind::Mesh | Kind::Curve | Kind::Text | Kind::Light | Kind::Camera | Kind::Armature) {
            s.doc.detach(k, &n);
        }
    }
    for (c, m) in &orphans {
        let o = s.doc.object_mut(c)?;
        o.set_matrix_basis(&Mat4::from(*m));
    }
    Ok(json!({ "deleted": names, "kept_children": orphans.iter().map(|o| &o.0).collect::<Vec<_>>() }))
}

/// Copy objects (with everything parented to them). Several copies continue the offset and rotation step by step: a staircase, a fence.
#[derive(Deserialize, JsonSchema)]
struct Duplicate {
    objects: Option<Names>,
    /// share the mesh, so that editing one edits all (saves memory for many copies)
    #[serde(default)]
    linked: bool,
    /// metres between copies
    offset: Option<Xyz>,
    /// degrees added per copy, around the world origin axes through the first object
    rotation: Option<Xyz>,
    /// how many copies (default 1)
    count: Option<usize>,
    /// copy parented objects too (default true)
    children: Option<bool>,
}
fn duplicate(s: &mut Session, p: Duplicate) -> Result<Value> {
    let count = p.count.unwrap_or(1);
    if count == 0 || count > 100_000 {
        return Err(Error::invalid("count must be 1 to 100000"));
    }
    let names = s.targets(p.objects.as_ref())?;
    let mut all: IndexSet<String> = names.iter().cloned().collect();
    if p.children.unwrap_or(true) {
        all = names.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    }
    let all: Vec<String> = all.into_iter().collect();
    let roots: Vec<String> = all.iter().filter(|n| s.doc.objects[&**n].parent.as_ref().is_none_or(|q| !all.contains(q))).cloned().collect();
    let world: Vec<Affine3A> = roots.iter().map(|n| s.matrix_world(n)).collect::<Result<_>>()?;
    let copies = s.doc.duplicate(&all, p.linked, count)?;
    let pivot: Vec3 = world[0].translation.into();
    let step = Affine3A::from_translation(p.offset.map_or(Vec3::ZERO, |o| o.0)) * Affine3A::from_translation(pivot) * Affine3A::from_quat(euler_to_quat(p.rotation.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians)), RotationMode::Xyz)) * Affine3A::from_translation(-pivot);
    let mut m = Affine3A::IDENTITY;
    let mut made = vec![];
    // same parent as the original, so moving the world matrix only needs the parent's inverse once
    let to_basis: Vec<Mat4> = roots.iter().zip(&world).map(|(n, w)| s.doc.objects[&**n].matrix_basis() * Mat4::from(w.inverse())).collect();
    for c in &copies {
        m = step * m;
        for ((r, w), b) in roots.iter().zip(&world).zip(&to_basis) {
            if p.offset.is_some() || p.rotation.is_some() {
                s.doc.object_mut(&c[r])?.set_matrix_basis(&(*b * Mat4::from(m * *w)));
            }
            made.push(c[r].clone());
        }
    }
    select(s, &made);
    Ok(places(s, &made))
}

/// Rename an object. Everything that refers to it follows.
#[derive(Deserialize, JsonSchema)]
struct Rename {
    object: Option<String>,
    /// gets a number if it is taken
    name: String,
}
fn rename(s: &mut Session, p: Rename) -> Result<Value> {
    let n = s.target(p.object.as_deref())?;
    Ok(json!({ "name": s.doc.rename(Kind::Object, &n, &p.name)? }))
}

/// Move, rotate, scale objects. Absolute: location, rotation, scale, size. Relative: move, rotate, resize.
///
/// `null` leaves a component alone: `{"location": [null, null, 1.5]}` only sets the height. Several objects turn and resize around `pivot`.
#[derive(Deserialize, JsonSchema)]
struct Transform {
    objects: Option<Names>,
    /// new position
    location: Option<Axes>,
    /// new rotation in degrees
    rotation: Option<Axes>,
    scale: Option<Axes>,
    /// new full size in metres; null keeps a side, one number sets the largest side and keeps the proportions
    size: Option<Size>,
    /// shift by metres
    #[serde(rename = "move")]
    shift: Option<Xyz>,
    /// turn by degrees around x, y, z
    rotate: Option<Xyz>,
    /// multiply the size
    resize: Option<Xyz>,
    /// axes for location, move and rotate: "world" (default), "local" (the object's own) or "parent"
    space: Option<String>,
    /// "origin" (each its own, default), "center" (middle of all), "cursor", "world", an object name or [x, y, z]
    pivot: Option<Value>,
}
#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(untagged)]
enum Size {
    Largest(f32),
    Each([Option<f32>; 3]),
}
/// Without those whose parent (or grandparent...) is in the list as well: they follow by themselves.
pub(crate) fn tops(d: &Doc, names: &[String]) -> Vec<String> {
    let set: IndexSet<&str> = names.iter().map(|n| &**n).collect();
    let below = |n: &str| {
        let mut q = d.objects.get(n).and_then(|o| o.parent.as_deref());
        for _ in 0..d.objects.len() {
            match q {
                Some(x) if set.contains(x) => return true,
                Some(x) => q = d.objects.get(x).and_then(|o| o.parent.as_deref()),
                None => return false,
            }
        }
        false
    };
    names.iter().filter(|n| !below(n)).cloned().collect()
}
/// A place named by a word, an object or coordinates.
pub(crate) fn point(s: &mut Session, v: &Value, group: &[String]) -> Result<Vec3> {
    if let Ok(p) = serde_json::from_value::<Vec3>(v.clone()) {
        return Ok(p);
    }
    let name = v.as_str().ok_or_else(|| Error::invalid(format!("expected [x, y, z], an object name, \"center\", \"cursor\" or \"world\", not {v}")))?;
    if s.doc.objects.contains_key(name) {
        return Ok(s.bounds(name)?.center());
    }
    match name {
        "center" => {
            let mut b = Aabb::EMPTY;
            for n in group {
                b = b.union(&s.bounds(n)?);
            }
            Ok(b.center())
        }
        "cursor" => Ok(s.doc.scene.cursor_location),
        "world" | "origin" => Ok(Vec3::ZERO),
        _ => Err(s.doc.object(name).unwrap_err()),
    }
}
fn transform(s: &mut Session, p: Transform) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let space = p.space.as_deref().unwrap_or("world");
    if !["world", "local", "parent"].contains(&space) {
        return Err(Error::not_found("space", space, ["world", "local", "parent"]));
    }
    // absolute values first
    for n in &names {
        let has_parent = s.doc.object(n)?.parent.is_some() && space == "world";
        if p.location.is_some() || p.rotation.is_some() || p.scale.is_some() {
            if has_parent && (p.location.is_some() || p.rotation.is_some()) {
                let (sc, r, t) = s.matrix_world(n)?.to_scale_rotation_translation();
                let t = p.location.map_or(t, |l| l.over(t));
                let e = quat_to_euler(r, RotationMode::Xyz);
                let r = p.rotation.map_or(r, |x| euler_to_quat(Axes(x.0.map(|d| d.map(f32::to_radians))).over(e), RotationMode::Xyz));
                s.set_matrix_world(n, Affine3A::from_scale_rotation_translation(sc, r, t))?;
            } else {
                let o = s.doc.object_mut(n)?;
                if let Some(l) = p.location {
                    o.location = l.over(o.location);
                }
                if let Some(r) = p.rotation {
                    let r = Axes(r.0.map(|d| d.map(f32::to_radians)));
                    if matches!(o.rotation_mode, RotationMode::Quaternion | RotationMode::AxisAngle) {
                        let e = r.over(quat_to_euler(o.rotation(), RotationMode::Xyz));
                        o.set_rotation(euler_to_quat(e, RotationMode::Xyz));
                    } else {
                        o.rotation_euler = r.over(o.rotation_euler);
                    }
                }
            }
            if let Some(x) = p.scale {
                let o = s.doc.object_mut(n)?;
                o.scale = x.over(o.scale);
            }
        }
        if let Some(size) = p.size {
            // measured along the object's own axes, as in the N panel
            let local = s.eval().objects.get(n).and_then(|o| o.render_mesh.clone()).map(|m| m.bounds.size()).filter(|b| b.max_element() > 0.0).ok_or_else(|| Error::invalid(format!("\"{n}\" has no geometry, so it has no size")))?;
            let o = s.doc.object_mut(n)?;
            let now = local * o.scale.abs();
            match size {
                Size::Largest(m) if m > 0.0 => o.scale *= m / now.max_element(),
                Size::Each(e) if e.iter().flatten().all(|v| *v > 0.0) => {
                    for i in 0..3 {
                        if let (Some(m), true) = (e[i], local[i] > 1e-9) {
                            o.scale[i] = o.scale[i].signum() * m / local[i];
                        }
                    }
                }
                _ => return Err(Error::invalid("size must be positive")),
            }
        }
    }
    if p.shift.is_some() || p.rotate.is_some() || p.resize.is_some() {
        let pivot = match &p.pivot {
            Some(v) if v.as_str() != Some("origin") => Some(point(s, v, &names)?),
            _ => None,
        };
        for n in &tops(&s.doc, &names) {
            let m = s.matrix_world(n)?;
            let origin: Vec3 = m.translation.into();
            let axes = match space {
                "local" => m.to_scale_rotation_translation().1,
                "parent" => match s.doc.object(n)?.parent.clone() {
                    Some(q) => s.matrix_world(&q)?.to_scale_rotation_translation().1,
                    None => Quat::IDENTITY,
                },
                _ => Quat::IDENTITY,
            };
            let c = pivot.unwrap_or(origin);
            let turn = axes * euler_to_quat(p.rotate.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians)), RotationMode::Xyz) * axes.inverse();
            let f = p.resize.map_or(Vec3::ONE, |r| r.0);
            if f.abs().min_element() == 0.0 {
                return Err(Error::invalid("resize by 0 would flatten the object for good"));
            }
            let (sc, r, _) = m.to_scale_rotation_translation();
            let t = c + turn * (axes * (axes.inverse() * (origin - c) * f)) + axes * p.shift.map_or(Vec3::ZERO, |v| v.0);
            s.set_matrix_world(n, Affine3A::from_scale_rotation_translation(sc * f, turn * r, t))?;
        }
    }
    Ok(places(s, &names))
}

/// Remember where children are, run `f`, put them back.
fn keep_children(s: &mut Session, names: &[String], f: impl FnOnce(&mut Session) -> Result<()>) -> Result<()> {
    let kids: Vec<String> = names.iter().flat_map(|n| s.doc.children_of(n).map(String::from).collect::<Vec<_>>()).filter(|c| !names.contains(c)).collect();
    let at: Vec<Affine3A> = kids.iter().map(|c| s.matrix_world(c)).collect::<Result<_>>()?;
    f(s)?;
    for (c, w) in kids.iter().zip(at) {
        let now = s.matrix_world(c)?;
        let o = s.doc.object_mut(c)?;
        // world = P * inverse * basis; keep the basis (it may be animated), adjust the inverse
        let basis = o.matrix_basis();
        o.matrix_parent_inverse = o.matrix_parent_inverse * basis * Mat4::from(now.inverse() * w) * basis.inverse();
    }
    Ok(())
}
/// Give an object its own copy of its data when others use it too.
pub(crate) fn single_user(s: &mut Session, n: &str) -> Result<()> {
    let data = s.doc.object(n)?.data.clone();
    if s.doc.objects.values().filter(|o| o.data == data).count() < 2 {
        return Ok(());
    }
    let new = match &data {
        ObjectData::Mesh(m) => ObjectData::Mesh(s.doc.add_mesh(m, s.doc.mesh(m)?.clone())),
        ObjectData::Curve(m) => ObjectData::Curve(s.doc.add_curve(m, s.doc.curve(m)?.clone())),
        ObjectData::Font(m) => ObjectData::Font(s.doc.add_text(m, s.doc.text(m)?.clone())),
        ObjectData::Light(m) => ObjectData::Light(s.doc.add_light(m, s.doc.light(m)?.clone())),
        ObjectData::Camera(m) => ObjectData::Camera(s.doc.add_camera(m, s.doc.camera(m)?.clone())),
        ObjectData::Armature(m) => ObjectData::Armature(s.doc.add_armature(m, s.doc.armature(m)?.clone())),
        ObjectData::Empty => return Ok(()),
    };
    s.doc.object_mut(n)?.data = new;
    Ok(())
}
/// Apply `m` to the geometry itself. False when this type has none to change.
fn transform_data(s: &mut Session, n: &str, m: Affine3A) -> Result<bool> {
    single_user(s, n)?;
    let size = m.matrix3.determinant().abs().cbrt();
    match s.doc.object(n)?.data.clone() {
        ObjectData::Mesh(_) => {
            let mesh = s.doc.mesh_of_mut(n)?;
            if m.matrix3.determinant() < 0.0 {
                let materials = mesh.materials.clone();
                let recipe = Part { mesh, transform: m, materials: None };
                let j = join_meshes(&[recipe]);
                *mesh = Mesh { materials, active_uv: mesh.active_uv, active_color: mesh.active_color, ..j };
            } else {
                mesh.positions.make_mut().iter_mut().for_each(|p| *p = m.transform_point3(*p));
                for k in &mut mesh.shape_keys {
                    k.positions.make_mut().iter_mut().for_each(|p| *p = m.transform_point3(*p));
                }
                if !mesh.corner_normals.is_empty() {
                    let it = m.matrix3.inverse().transpose();
                    mesh.corner_normals.make_mut().iter_mut().for_each(|p| *p = Vec3::from(it * Vec3A::from(*p)).normalize_or_zero());
                }
            }
        }
        ObjectData::Curve(c) => {
            let c = s.doc.curve_mut(&c)?;
            for p in c.splines.iter_mut().flat_map(|s| &mut s.points) {
                (p.co, p.handle_left, p.handle_right) = (m.transform_point3(p.co), m.transform_point3(p.handle_left), m.transform_point3(p.handle_right));
            }
            (c.bevel_depth, c.extrude, c.offset) = (c.bevel_depth * size, c.extrude * size, c.offset * size);
        }
        ObjectData::Armature(a) => {
            for b in s.doc.armature_mut(&a)?.bones.values_mut() {
                let z = Vec3::from(m.matrix3 * Vec3A::from(b.rest_rotation() * Vec3::Z));
                (b.head, b.tail) = (m.transform_point3(b.head), m.transform_point3(b.tail));
                b.roll = b.roll_for_z(z.normalize_or(Vec3::Z));
            }
        }
        ObjectData::Font(_) => return Err(Error::invalid(format!("\"{n}\" is a text object; convert it to a mesh first (object.convert), or change its size with text.set"))),
        _ => return Ok(false),
    }
    Ok(true)
}

/// Bake location, rotation and scale into the geometry, so that the object's own values become 0, 0 and 1. Do this before bevels, unwrapping or physics on scaled objects.
#[derive(Deserialize, JsonSchema)]
struct Apply {
    objects: Option<Names>,
    /// default: all three; name one or more to apply only those
    location: Option<bool>,
    rotation: Option<bool>,
    scale: Option<bool>,
}
fn apply(s: &mut Session, p: Apply) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let all = p.location.is_none() && p.rotation.is_none() && p.scale.is_none();
    let on = |x: Option<bool>| x.unwrap_or(all);
    let mut skipped = vec![];
    keep_children(s, &names, |s| {
        for n in &names {
            let o = s.doc.object(n)?;
            let old = o.matrix_basis();
            let t = if on(p.location) { Vec3::ZERO } else { o.location };
            let r = if on(p.rotation) { Quat::IDENTITY } else { o.rotation() };
            let sc = if on(p.scale) { Vec3::ONE } else { o.scale };
            if sc.abs().min_element() == 0.0 {
                return Err(Error::invalid(format!("\"{n}\" has a scale of 0")));
            }
            let new = Mat4::from_scale_rotation_translation(sc, r, t);
            if transform_data(s, n, Affine3A::from_mat4(new.inverse() * old))? {
                let o = s.doc.object_mut(n)?;
                (o.location, o.scale) = (t, sc);
                o.set_rotation(r);
            } else {
                skipped.push(n.clone());
            }
        }
        Ok(())
    })?;
    if !skipped.is_empty() {
        s.note(format!("nothing to bake into: {}", skipped.join(", ")));
    }
    Ok(places(s, &names))
}

/// Move the origin (the point objects turn around) without moving the geometry.
#[derive(Deserialize, JsonSchema)]
struct Origin {
    objects: Option<Names>,
    /// "center" of the bounding box, "bottom" (middle of the underside: good for things that stand), "mass", "cursor", "world" or [x, y, z]
    to: Value,
}
fn origin(s: &mut Session, p: Origin) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    for n in &names {
        let m = s.matrix_world(n)?;
        let mesh = s.doc.mesh_of(n).ok().cloned();
        let local_box = || mesh.as_ref().map(|m| m.bounds()).filter(|b| !b.is_empty());
        let w = match p.to.as_str() {
            Some("center" | "geometry") => m.transform_point3(local_box().map_or(Vec3::ZERO, |b| b.center())),
            Some("bottom") => {
                let mut b = Aabb::EMPTY;
                mesh.iter().flat_map(|x| x.positions.iter()).for_each(|q| b.add(m.transform_point3(*q)));
                if b.is_empty() { m.translation.into() } else { b.center().with_z(b.min.z) }
            }
            Some("mass" | "median") => {
                let q = mesh.as_ref().map(|x| x.positions.iter().sum::<Vec3>() / x.vert_count().max(1) as f32);
                m.transform_point3(q.unwrap_or(Vec3::ZERO))
            }
            _ => point(s, &p.to, &names)?,
        };
        let shift = m.inverse().transform_point3(w);
        keep_children(s, std::slice::from_ref(n), |s| {
            if !transform_data(s, n, Affine3A::from_translation(-shift))? {
                return Err(Error::invalid(format!("\"{n}\" has no geometry; move the object itself")));
            }
            let o = s.doc.object_mut(n)?;
            let b = o.matrix_basis();
            o.location = b.transform_point3(shift);
            Ok(())
        })?;
    }
    Ok(places(s, &names))
}

pub(crate) fn set_parent(s: &mut Session, child: &str, parent: &str, bone: Option<&str>, keep: bool) -> Result<()> {
    let po = s.doc.object(parent)?;
    if let Some(b) = bone {
        let ObjectData::Armature(a) = &po.data else { return Err(Error::invalid(format!("\"{parent}\" has no bones"))) };
        let a = s.doc.armature(a)?;
        if !a.bones.contains_key(b) {
            return Err(Error::not_found("bone", b, a.bones.keys().map(|k| &**k)));
        }
    }
    if s.doc.with_descendants(child).iter().any(|n| n == parent) {
        return Err(Error::invalid(format!("\"{parent}\" is \"{child}\" itself or one of its children; that would be a loop")));
    }
    let world = s.matrix_world(child)?;
    let o = s.doc.object(child)?;
    // the numbers of an animated object come from its keys, now and after this
    let (moves, mut basis) = (!o.animation.is_empty(), o.matrix_basis());
    if moves {
        let frame = s.doc.scene.frame_current;
        if let Some(x) = s.range(&[child], &[frame])?.first().and_then(|r| r.first()) { basis = x.object.matrix_basis() }
    }
    {
        let o = s.doc.object_mut(child)?;
        o.parent = Some(parent.into());
        o.parent_bone = bone.map(String::from);
        o.matrix_parent_inverse = Mat4::IDENTITY;
    }
    if keep {
        // what the parent contributes = world without inverse * basis^-1; the child's own numbers
        // become its world transform, and stay readable
        let p = s.matrix_world(child)? * Affine3A::from_mat4(basis.inverse());
        let o = s.doc.object_mut(child)?;
        o.matrix_parent_inverse = Mat4::from(p.inverse());
        if moves {
            // keys stay as they are: what they said about the world, they now say about the parent
            o.matrix_parent_inverse *= Mat4::from(world) * basis.inverse();
        } else {
            o.set_matrix_basis(&Mat4::from(world));
        }
    }
    Ok(())
}

/// Attach objects to a parent, so that they move with it.
#[derive(Deserialize, JsonSchema)]
struct Parent {
    objects: Names,
    parent: String,
    /// attach to this bone of the parent armature
    bone: Option<String>,
    /// stay where they are now (default); false: jump to the parent's origin
    keep: Option<bool>,
}
fn parent(s: &mut Session, p: Parent) -> Result<Value> {
    let names = s.targets(Some(&p.objects))?;
    for n in &names {
        set_parent(s, n, &p.parent, p.bone.as_deref(), p.keep.unwrap_or(true))?;
    }
    Ok(places(s, &names))
}

/// Detach objects from their parent.
#[derive(Deserialize, JsonSchema)]
struct Unparent {
    objects: Option<Names>,
    /// stay where they are now (default true)
    keep: Option<bool>,
}
fn unparent(s: &mut Session, p: Unparent) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    for n in &names {
        let w = s.matrix_world(n)?;
        let o = s.doc.object_mut(n)?;
        (o.parent, o.parent_bone, o.matrix_parent_inverse) = (None, None, Mat4::IDENTITY);
        if p.keep.unwrap_or(true) {
            o.set_matrix_basis(&Mat4::from(w));
        }
    }
    Ok(places(s, &names))
}

/// Choose what operators without `objects` work on.
#[derive(Deserialize, JsonSchema)]
struct Select {
    /// names or patterns; with action "all"/"none"/"invert" not needed
    objects: Option<Names>,
    /// "set" (default), "add", "remove", "toggle", "all", "none", "invert"
    action: Option<String>,
    /// only this type: MESH, LIGHT, CAMERA, ARMATURE...
    #[serde(rename = "type")]
    ty: Option<String>,
    /// also select children
    #[serde(default)]
    children: bool,
}
fn select_op(s: &mut Session, p: Select) -> Result<Value> {
    let action = p.action.as_deref().unwrap_or(if p.objects.is_none() { "all" } else { "set" });
    let mut names: Vec<String> = match (&p.objects, action) {
        (Some(n), _) => s.targets(Some(n))?,
        (None, "none") => vec![],
        (None, _) => s.doc.objects.iter().filter(|(_, o)| !o.hide_viewport && !o.hide_select).map(|(n, _)| n.clone()).collect(),
    };
    if p.children {
        names = names.iter().flat_map(|n| s.doc.with_descendants(n)).collect::<IndexSet<_>>().into_iter().collect();
    }
    if let Some(t) = &p.ty {
        let t = t.to_uppercase();
        let known = ["EMPTY", "MESH", "CURVE", "FONT", "LIGHT", "CAMERA", "ARMATURE"];
        if !known.contains(&&*t) {
            return Err(Error::not_found("object type", &t, known));
        }
        names.retain(|n| s.doc.objects[&**n].data.type_name() == t);
    }
    let sel = &mut s.doc.selection;
    match action {
        "set" | "all" => sel.objects = names.iter().cloned().collect(),
        "none" => sel.objects.clear(),
        "add" => sel.objects.extend(names.iter().cloned()),
        "remove" => sel.objects.retain(|n| !names.contains(n)),
        "toggle" | "invert" => names.iter().for_each(|n| if !sel.objects.shift_remove(n) { sel.objects.insert(n.clone()); }),
        a => return Err(Error::not_found("action", a, ["set", "add", "remove", "toggle", "all", "none", "invert"])),
    }
    if matches!(action, "set" | "add") {
        sel.active = names.last().cloned();
    } else if sel.active.as_ref().is_none_or(|a| !sel.objects.contains(a)) {
        sel.active = sel.objects.last().cloned();
    }
    Ok(json!({ "selected": sel.objects, "active": sel.active }))
}

/// Switch between object mode and working on the inside of the active object.
#[derive(Deserialize, JsonSchema)]
struct SetMode {
    /// OBJECT, EDIT (mesh, curve or armature), POSE (armature), SCULPT, VERTEX_PAINT, WEIGHT_PAINT
    mode: String,
    object: Option<String>,
}
fn mode(s: &mut Session, p: SetMode) -> Result<Value> {
    let m: Mode = serde_json::from_value(json!(p.mode.to_uppercase())).map_err(|_| Error::not_found("mode", &p.mode, ["OBJECT", "EDIT", "POSE", "SCULPT", "VERTEX_PAINT", "WEIGHT_PAINT"]))?;
    if m != Mode::Object {
        let n = s.target(p.object.as_deref())?;
        let t = s.doc.object(&n)?.data.type_name();
        let ok = match m {
            Mode::Pose => t == "ARMATURE",
            Mode::Edit => matches!(t, "MESH" | "CURVE" | "ARMATURE" | "FONT"),
            _ => t == "MESH",
        };
        if !ok {
            return Err(Error::invalid(format!("a {t} object has no {} mode", p.mode.to_uppercase())));
        }
        s.doc.selection.objects.insert(n.clone());
        s.doc.selection.active = Some(n);
    }
    s.doc.selection.mode = m;
    Ok(json!({ "mode": m, "object": s.doc.selection.active }))
}

/// Hide or show objects.
#[derive(Deserialize, JsonSchema)]
struct Hide {
    objects: Option<Names>,
    /// false = show again
    hide: Option<bool>,
    /// "all" (default), "viewport" or "render"
    #[serde(rename = "where")]
    place: Option<String>,
}
fn hide(s: &mut Session, p: Hide) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let on = p.hide.unwrap_or(true);
    let w = p.place.as_deref().unwrap_or("all");
    if !["all", "viewport", "render"].contains(&w) {
        return Err(Error::not_found("where", w, ["all", "viewport", "render"]));
    }
    for n in &names {
        let o = s.doc.object_mut(n)?;
        if w != "render" {
            o.hide_viewport = on;
        }
        if w != "viewport" {
            o.hide_render = on;
        }
    }
    Ok(json!({ "hidden": on, "objects": names }))
}

/// Smooth or flat shading of whole objects.
#[derive(Deserialize, JsonSchema)]
struct Shade {
    objects: Option<Names>,
    /// true (default) = smooth, false = facets
    smooth: Option<bool>,
    /// smooth, but keep edges sharper than this many degrees hard: 30 suits most objects
    angle: Option<f32>,
}
fn shade(s: &mut Session, p: Shade) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let mut n_done = 0;
    for n in &names {
        let ObjectData::Mesh(m) = s.doc.object(n)?.data.clone() else { continue };
        let m = s.doc.mesh_mut(&m)?;
        match p.angle {
            Some(a) => m.set_smooth_by_angle(a.to_radians()),
            None => {
                m.set_smooth(p.smooth.unwrap_or(true));
                m.edge_sharp = Buf::new();
            }
        }
        n_done += 1;
    }
    if n_done == 0 {
        return Err(Error::invalid("none of these is a mesh object"));
    }
    Ok(json!({ "changed": n_done }))
}

/// Everything about objects: transforms in world space, size, settings that differ from the defaults, modifiers, constraints, data, children.
#[derive(Deserialize, JsonSchema)]
struct ObjInfo {
    objects: Option<Names>,
}
fn info(s: &mut Session, p: ObjInfo) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let mut out = serde_json::Map::new();
    for n in names.iter().take(20) {
        let mut v = places(s, std::slice::from_ref(n))["objects"][0].clone();
        let b = s.bounds(n)?;
        let o = s.doc.object(n)?.clone();
        if b.size().max_element() > 0.0 {
            v["bounds"] = json!({ "min": super::xyz(b.min), "max": super::xyz(b.max) });
        }
        v["settings"] = genga_core::file::block(&s.doc, Kind::Object, n)?;
        let kids: Vec<_> = s.doc.children_of(n).collect();
        if !kids.is_empty() {
            v["children"] = json!(kids);
        }
        let own = own_materials(&s.doc, &o);
        let slots = own.len().max(o.materials.len());
        if slots > 0 {
            v["materials"] = json!((0..slots).map(|i| o.material_slot(own, i)).collect::<Vec<_>>());
        }
        match &o.data {
            ObjectData::Light(l) => v["light"] = genga_core::file::block(&s.doc, Kind::Light, l)?,
            ObjectData::Camera(l) => v["camera"] = genga_core::file::block(&s.doc, Kind::Camera, l)?,
            ObjectData::Font(l) => v["text"] = genga_core::file::block(&s.doc, Kind::Text, l)?,
            ObjectData::Armature(a) => v["bones"] = json!(s.doc.armature(a)?.bones.keys().collect::<Vec<_>>()),
            _ => {}
        }
        let count = |m: &Mesh| json!({ "vertices": m.vert_count(), "edges": m.edge_count(), "faces": m.face_count(), "triangles": m.tri_count() });
        if let Ok(m) = s.doc.mesh_of(n) {
            v["mesh"] = count(m);
            if !m.shape_keys.is_empty() {
                v["shape_keys"] = json!(m.shape_keys.iter().map(|k| (k.name.clone(), json!(o.shape_keys.get(&k.name).copied().unwrap_or(0.0)))).collect::<serde_json::Map<_, _>>());
            }
        }
        if let Some(m) = s.eval().objects.get(n).and_then(|o| o.mesh.clone()).filter(|_| !o.modifiers.is_empty()) {
            v["after_modifiers"] = count(&m);
        }
        if let Some(a) = o.animation.action.as_ref().and_then(|a| s.doc.actions.get(a)) {
            v["animated"] = json!(a.fcurves.iter().map(|c| format!("{}[{}]: {} keys", c.data_path, c.array_index, c.keyframes.len())).collect::<Vec<_>>());
        }
        out.insert(n.clone(), v);
    }
    if names.len() > 20 {
        s.note(format!("{} more objects matched; showing 20", names.len() - 20));
    }
    Ok(Value::Object(out))
}

/// The mesh an object shows right now, and its materials per slot.
pub(crate) fn shown(s: &mut Session, n: &str) -> Result<(Arc<Mesh>, Vec<Option<String>>)> {
    let e = s.eval();
    let m = e.objects.get(n).and_then(|o| o.mesh.clone()).ok_or_else(|| Error::invalid(format!("\"{n}\" has no geometry")))?;
    let o = s.doc.object(n)?;
    let mats = (0..m.materials.len().max(o.materials.len())).map(|i| o.material_slot(&m.materials, i).map(String::from)).collect();
    Ok((m, mats))
}

/// Merge several objects into one mesh object. Modifiers of the added ones are applied; the target keeps its own.
#[derive(Deserialize, JsonSchema)]
struct Join {
    objects: Option<Names>,
    /// the object that stays; default: the first of `objects`, or the active one when working on the selection
    into: Option<String>,
    /// new name for the result
    name: Option<String>,
}
fn join(s: &mut Session, p: Join) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let geo: Vec<String> = names.iter().filter(|n| s.doc.objects[&**n].data.is_geometry()).cloned().collect();
    let into = match p.into {
        Some(n) => { s.doc.mesh_of(&n)?; n }
        None => s.doc.selection.active.clone().filter(|a| p.objects.is_none() && geo.contains(a) && s.doc.mesh_of(a).is_ok()).or(geo.iter().find(|n| s.doc.mesh_of(n).is_ok()).cloned()).ok_or_else(|| Error::invalid("nothing to join: none of these is a mesh"))?,
    };
    let others: Vec<String> = geo.into_iter().filter(|n| *n != into).collect();
    if others.is_empty() {
        return Err(Error::invalid("join needs at least two mesh objects"));
    }
    let back = s.matrix_world(&into)?.inverse();
    let base = s.doc.mesh_of(&into)?.clone();
    let o = s.doc.object(&into)?.clone();
    let mats = (0..base.materials.len().max(o.materials.len())).map(|i| o.material_slot(&base.materials, i).map(String::from)).collect();
    let mut parts = vec![(base, Affine3A::IDENTITY, mats)];
    for n in &others {
        let (m, mats) = shown(s, n)?;
        parts.push((m, back * s.matrix_world(n)?, mats));
    }
    let list: Vec<Part> = parts.iter().map(|(m, t, mats)| Part { mesh: m, transform: *t, materials: Some(mats.clone()) }).collect();
    let mut out = join_meshes(&list);
    out.touch();
    single_user(s, &into)?;
    let ObjectData::Mesh(m) = s.doc.object(&into)?.data.clone() else { unreachable!() };
    s.doc.meshes.insert(m, Arc::new(out));
    s.doc.object_mut(&into)?.materials.clear();
    s.sub("object.delete", json!({ "objects": others }))?;
    let mut n = into;
    if let Some(new) = p.name {
        n = s.doc.rename(Kind::Object, &n, &new)?;
    }
    select(s, std::slice::from_ref(&n));
    Ok(places(s, &[n]))
}

/// Turn curves, text and modified objects into plain editable meshes.
#[derive(Deserialize, JsonSchema)]
struct Convert {
    objects: Option<Names>,
    /// "mesh" (default)
    to: Option<String>,
    /// keep the originals and convert copies
    #[serde(default)]
    keep: bool,
}
fn convert(s: &mut Session, p: Convert) -> Result<Value> {
    if let Some(t) = p.to.as_deref().filter(|t| !t.eq_ignore_ascii_case("mesh")) {
        return Err(Error::not_found("target type", t, ["mesh"]));
    }
    let names = s.targets(p.objects.as_ref())?;
    let mut done = vec![];
    for n in &names {
        let (m, mats) = shown(s, n)?;
        let name = if p.keep { s.doc.duplicate(std::slice::from_ref(n), true, 1)?[0][n].clone() } else { n.clone() };
        let old = s.doc.object(&name)?.data.clone();
        let mut m = (*m).clone();
        m.materials = mats;
        m.touch();
        let d = s.doc.add_mesh(&name, m);
        let o = s.doc.object_mut(&name)?;
        o.data = ObjectData::Mesh(d);
        o.modifiers.clear();
        o.materials.clear();
        o.shape_keys.clear();
        if s.doc.objects.values().all(|o| o.data != old) {
            let k = match &old { ObjectData::Mesh(_) => Kind::Mesh, ObjectData::Curve(_) => Kind::Curve, _ => Kind::Text };
            s.doc.detach(k, old.name().unwrap_or(""));
        }
        done.push(name);
    }
    select(s, &done);
    Ok(places(s, &done))
}

/// Mirror objects at a plane, as copies (default) or in place: the other shoe, the left arm. "Left"/"Right" and ".L"/".R" in names are swapped.
#[derive(Deserialize, JsonSchema)]
struct Mirror {
    objects: Option<Names>,
    /// "x" (default), "y" or "z": the axis that is flipped
    axis: Option<String>,
    /// the plane goes through here: [x, y, z], an object, "cursor", "world" (default)
    center: Option<Value>,
    /// false: flip the objects themselves
    copy: Option<bool>,
}
fn mirror(s: &mut Session, p: Mirror) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let i = axis_index(p.axis.as_deref().unwrap_or("x"))?;
    let c = p.center.as_ref().map(|v| point(s, v, &names)).transpose()?.unwrap_or(Vec3::ZERO);
    let mut f = Vec3::ONE;
    f[i] = -1.0;
    let plane = Affine3A::from_translation(c) * Affine3A::from_scale(f) * Affine3A::from_translation(-c);
    let flip = Affine3A::from_scale(vec3(-1.0, 1.0, 1.0));
    let mut done = vec![];
    for n in &names {
        let w = plane * s.matrix_world(n)? * flip;
        let mut name = n.clone();
        if p.copy.unwrap_or(true) {
            name = s.doc.duplicate(std::slice::from_ref(n), false, 1)?[0][n].clone();
            let other = swap_side(n);
            if other != *n {
                name = s.doc.rename(Kind::Object, &name, &other)?;
            }
        }
        if s.doc.object(&name)?.data.is_geometry() {
            transform_data(s, &name, flip)?;
        }
        s.set_matrix_world(&name, w)?;
        done.push(name);
    }
    select(s, &done);
    Ok(places(s, &done))
}
pub(crate) fn axis_index(a: &str) -> Result<usize> {
    ["x", "y", "z"].iter().position(|x| x.eq_ignore_ascii_case(a)).ok_or_else(|| Error::not_found("axis", a, ["x", "y", "z"]))
}
/// "LeftArm" <-> "RightArm", "hand.L" <-> "hand.R", "arm_l" <-> "arm_r"
pub(crate) fn swap_side(n: &str) -> String {
    for (a, b) in [("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")] {
        if n.contains(a) {
            return n.replacen(a, b, 1);
        }
        if n.contains(b) {
            return n.replacen(b, a, 1);
        }
    }
    let (stem, num) = match n.rsplit_once('.') {
        Some((s, d)) if d.len() == 3 && d.bytes().all(|b| b.is_ascii_digit()) => (s, format!(".{d}")),
        _ => (n, String::new()),
    };
    for sep in ['.', '_', '-', ' '] {
        for (a, b) in [('L', 'R'), ('R', 'L'), ('l', 'r'), ('r', 'l')] {
            if let Some(s) = stem.strip_suffix(a).and_then(|s| s.strip_suffix(sep)) {
                return format!("{s}{sep}{b}{num}");
            }
        }
    }
    n.into()
}

/// Give objects their own copy of shared mesh, light or camera data.
#[derive(Deserialize, JsonSchema)]
struct SingleUser {
    objects: Option<Names>,
}
fn make_single(s: &mut Session, p: SingleUser) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    for n in &names {
        single_user(s, n)?;
    }
    Ok(json!({ "data": names.iter().map(|n| (n.clone(), json!(s.doc.objects[&**n].data.name()))).collect::<serde_json::Map<_, _>>() }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("object.add", add);
    r.op("object.delete", delete);
    r.op("object.duplicate", duplicate);
    r.op("object.rename", rename);
    r.op("object.transform", transform);
    r.op("object.apply", apply);
    r.op("object.origin", origin);
    r.op("object.parent", parent);
    r.op("object.unparent", unparent);
    r.op("object.select", select_op);
    r.op("object.mode", mode);
    r.op("object.hide", hide);
    r.op("object.shade", shade);
    r.op("object.info", info).read_only();
    r.op("object.join", join);
    r.op("object.convert", convert);
    r.op("object.mirror", mirror);
    r.op("object.single_user", make_single);
}
