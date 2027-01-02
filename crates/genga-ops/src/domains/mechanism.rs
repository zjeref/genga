//! `rig.mechanism`: machine parts that move as real ones do, each in one call.

use super::{num, xyz};
use crate::{pictures, *};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("rig.mechanism", mechanism);
}

/// Make a machine move like a real one, one joint per call:
/// - `hinge`: `objects` turn around `at` (a point, or the object that is the pin), `min` to `max` degrees
/// - `slide`: they move along `axis`, `min` to `max` metres
/// - `piston`: `cylinder` and `rod` always point at each other while their ends stay on what carries them
/// - `gears`: the first of `objects` turns the others by their teeth, each the other way round
/// - `wheel`: turns as far as its vehicle drives
/// - `rope`: a rope, rod or spring between two things that stretches as they move
/// - `track`: links run round a closed curve, as on an excavator, moved by one number
///
/// The answer says what to animate: `{"object": "Arm Hinge", "path": "rotation.z"}` for anim.keys; everything else follows. Build from the base outwards: hinge the boom on the cab, the arm on the boom, then the pistons between them. Check it afterwards with scene.check_parts, which finds parts that come off or run into each other.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Mechanism {
    kind: Kind,
    /// hinge, slide: the parts that move together. gears: the gears in the order in which they touch. wheel: the wheels
    objects: Option<Names>,
    /// hinge: the axle: [x, y, z] in the world, or the name of a pin or bolt
    at: Option<Place>,
    /// "x", "y", "z", "-x" ... or [x, y, z]: axle of a hinge, gear or wheel, direction of a slide. Default: the pin's long side, else x; gears and wheels: their thin side
    axis: Option<Value>,
    /// lowest: degrees for a hinge, metres for a slide
    min: Option<f32>,
    max: Option<f32>,
    /// what it is fixed to and moves with; default: its parent
    on: Option<String>,
    /// piston
    cylinder: Option<String>,
    rod: Option<String>,
    /// piston: what the cylinder sits on. rope: an object or a point
    from: Option<Place>,
    /// piston: what the rod pushes. rope: an object or a point
    to: Option<Place>,
    /// gears: teeth of each; default: measured from their size
    teeth: Option<Vec<u32>>,
    /// wheel: metres; default: measured. rope: half its thickness, default 0.01
    radius: Option<f32>,
    /// wheel: the vehicle
    vehicle: Option<String>,
    /// track: a closed curve
    curve: Option<String>,
    /// track: one link, its long side along Y
    link: Option<String>,
    /// track: default: as many as fit
    count: Option<u32>,
    /// false: no picture
    picture: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Hinge,
    Slide,
    Piston,
    Gears,
    Wheel,
    Rope,
    Track,
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Place {
    Point([f32; 3]),
    Object(String),
}

fn mechanism(s: &mut Session, p: Mechanism) -> Result<Value> {
    if let Some(o) = &p.on { s.doc.object(o)?; }
    let parts = || p.objects.as_ref().ok_or_else(|| Error::invalid(format!("a {} needs \"objects\"", word(p.kind))));
    let mut r = match p.kind {
        Kind::Hinge | Kind::Slide => { let list = s.targets(Some(parts()?))?; joint(s, &p, list)? }
        Kind::Gears => { let list = s.targets(Some(parts()?))?; gears(s, &p, list)? }
        Kind::Wheel => { let list = s.targets(Some(parts()?))?; wheels(s, &p, list)? }
        Kind::Piston => piston(s, &p)?,
        Kind::Rope => rope(s, &p)?,
        Kind::Track => track(s, &p)?,
    };
    r["kind"] = json!(word(p.kind));
    if p.picture.unwrap_or(true) { if let Some(i) = tried(s, &r)? { r["picture"] = json!(i) } }
    if let Some(m) = r.as_object_mut() { m.shift_remove("try"); }
    Ok(r)
}
fn word(k: Kind) -> &'static str {
    match k { Kind::Hinge => "hinge", Kind::Slide => "slide", Kind::Piston => "piston", Kind::Gears => "gears", Kind::Wheel => "wheel", Kind::Rope => "rope", Kind::Track => "track" }
}
/// The mechanism at a few settings, so that it can be seen to move.
fn tried(s: &mut Session, r: &Value) -> Result<Option<std::path::PathBuf>> {
    let Some(t) = r["try"].as_object() else { return Ok(None) };
    let (object, path) = (t["object"].as_str().unwrap_or(""), t["path"].as_str().unwrap_or(""));
    let show: Vec<String> = serde_json::from_value(t["show"].clone()).unwrap_or_default();
    let mut pics = vec![];
    for v in t["values"].as_array().into_iter().flatten() {
        let mut d = s.doc.clone();
        props::set(&mut d, genga_core::Kind::Object, object, &path.replace("rotation.", "rotation_euler."), if path.starts_with("rotation") { json!(v.as_f64().unwrap_or(0.0).to_radians()) } else { v.clone() })?;
        pics.push((format!("{} = {v}", path.to_uppercase()), pictures::shot(s, &d, &pictures::Shot { focus: show.clone(), width: 360, height: 360, samples: 16, ..Default::default() })));
    }
    Ok(if pics.is_empty() { None } else { Some(pictures::store(&pictures::sheet(&pics, 3), None, "mechanism")?) })
}

/// An empty at a place whose Z axis looks along `z`.
fn empty(s: &mut Session, name: &str, at: Vec3, z: Vec3, parent: Option<&str>, size: f32) -> Result<String> {
    let n = unique_name(name, |n| s.doc.objects.contains_key(n));
    let turn = if z.dot(Vec3::Z) > 0.9999 { Quat::IDENTITY } else { Quat::from_rotation_arc(Vec3::Z, z.normalize_or(Vec3::Z)) };
    let mut o = Object { data: ObjectData::Empty, location: at, ..Default::default() };
    o.set_matrix_basis(&Mat4::from_rotation_translation(turn, at));
    o.empty_display_size = size;
    let n = s.doc.add_object(&n, o);
    if let Some(p) = parent {
        // the same collections as what it moves, or it is lost when that is hidden
        for c in s.doc.collections_of(p).map(String::from).collect::<Vec<_>>() { s.doc.collection_mut(&c)?.objects.push(n.clone()) }
        keep_under(s, &n, p)?;
    }
    Ok(n)
}
fn keep_under(s: &mut Session, n: &str, parent: &str) -> Result<()> {
    s.sub("object.parent", json!({ "objects": [n], "parent": parent, "keep": true })).map(|_| ())
}
fn hold(s: &mut Session, n: &str, name: &str, space: Space, kind: ConstraintKind) -> Result<()> {
    s.doc.object_mut(n)?.constraints.push(Constraint { name: name.into(), mute: false, influence: 1.0, owner_space: space, target_space: Space::World, head_tail: 0.0, kind });
    Ok(())
}
/// All points of an object in the world.
fn points(s: &mut Session, n: &str) -> Result<Vec<Vec3>> {
    let e = s.eval();
    let o = e.objects.get(n).ok_or_else(|| Error::not_found("object", n, e.objects.keys().map(|k| &**k)))?;
    let m = o.mesh.as_ref().filter(|m| !m.positions.is_empty()).ok_or_else(|| Error::invalid(format!("\"{n}\" has no shape to measure")))?;
    Ok(m.positions.iter().map(|p| o.matrix_world.transform_point3(*p)).collect())
}
/// The long and the thin direction of an object, from how its points are spread.
fn shape(pts: &[Vec3]) -> (Vec3, Vec3, Vec3) {
    let b = Aabb::from_points(pts);
    let c = b.center();
    let mut m = Mat3::ZERO;
    for p in pts { let d = *p - c; m += Mat3::from_cols(d * d.x, d * d.y, d * d.z); }
    // power iteration: enough for directions
    let top = |m: Mat3| { let mut v = vec3(0.577, 0.607, 0.547); for _ in 0..200 { v = (m * v).normalize_or(v) } v };
    let long = top(m);
    let most = (m * long).dot(long);
    let thin = top(Mat3::from_diagonal(Vec3::splat(most * 1.001)) - m);
    (c, long, thin)
}
/// Straight directions are meant when they are nearly so.
fn straight(v: Vec3) -> Vec3 {
    let a = v.abs();
    let k = a.max_element();
    if k > 0.9995 { (v / k).map(|x| if x.abs() < 0.9 { 0.0 } else { x.signum() }) } else { v }
}
fn direction(p: &Mechanism) -> Result<Option<Vec3>> {
    p.axis.as_ref().map(|a| genga_geo::select::direction(a)).transpose()
}

fn joint(s: &mut Session, p: &Mechanism, list: Vec<String>) -> Result<Value> {
    if list.is_empty() { return Err(Error::invalid("\"objects\" is empty")) }
    let turns = p.kind == Kind::Hinge;
    let mut axis = direction(p)?;
    let at = match &p.at {
        Some(Place::Point(q)) => Vec3::from(*q),
        Some(Place::Object(o)) => {
            let pts = points(s, o)?;
            let (c, long, _) = shape(&pts);
            axis = axis.or(Some(straight(long)));
            c
        }
        None if turns => return Err(Error::invalid("a hinge needs \"at\": the point it turns around, or the name of its pin")),
        None => s.bounds(&list[0])?.center(),
    };
    // a pin has no front: turn the axis so that it looks along +
    let axis = axis.unwrap_or(if turns { Vec3::X } else { Vec3::Z });
    let axis = if p.axis.is_none() && axis.element_sum() < 0.0 { -axis } else { axis };
    let (lo, hi) = (p.min, p.max);
    if let (Some(a), Some(b)) = (lo, hi) { if a > b { return Err(Error::invalid(format!("\"min\" ({a}) is more than \"max\" ({b})"))) } }
    let on = p.on.clone().or_else(|| s.doc.objects[&list[0]].parent.clone());
    if let Some(o) = &on { if list.iter().any(|n| n == o || s.doc.with_descendants(n).contains(o)) { return Err(Error::invalid(format!("\"{o}\" moves with the parts already; \"on\" is what they are fixed to"))) } }
    let size = list.iter().map(|n| s.bounds(n).map_or(0.0, |b| b.size().length())).fold(0.0, f32::max) * 0.12;
    let what = if turns { "Hinge" } else { "Slide" };
    // the mount has the direction, so that the number on the joint itself is the pure angle or way
    let mount = empty(s, &format!("{} {what} Mount", list[0]), at, axis, on.as_deref(), size * 0.5)?;
    let free = empty(s, &format!("{} {what}", list[0]), at, axis, Some(&mount), size)?;
    { let o = s.doc.object_mut(&free)?; o.set_matrix_basis(&Mat4::IDENTITY); (o.matrix_parent_inverse, o.rotation_mode) = (Mat4::IDENTITY, RotationMode::Xyz); }
    for c in s.doc.collections_of(&list[0]).map(String::from).collect::<Vec<_>>() { for n in [&mount, &free] { if !s.doc.collections_of(n).any(|x| x == c) { s.doc.collection_mut(&c)?.objects.push(n.clone()) } } }
    for n in &list { keep_under(s, n, &free)?; }
    let (path, one) = if turns { ("rotation.z", 1f32.to_radians()) } else { ("location.z", 1.0) };
    if lo.is_some() || hi.is_some() {
        let (min, max) = ([Some(0.0), Some(0.0), lo.map(|v| v * one)], [Some(0.0), Some(0.0), hi.map(|v| v * one)]);
        let kind = if turns { ConstraintKind::LimitRotation { min, max } } else { ConstraintKind::LimitLocation { min, max } };
        hold(s, &free, "Limits", Space::Local, kind)?;
    }
    let (a, b) = if turns { (lo.unwrap_or(-30.0), hi.unwrap_or(30.0)) } else { (lo.unwrap_or(0.0), hi.unwrap_or(size * 3.0)) };
    let mut show = list.clone();
    show.extend(on.iter().cloned());
    Ok(json!({ "animate": { "object": free, "path": path }, "unit": if turns { "degrees" } else { "metres" }, "min": lo.map(num), "max": hi.map(num), "at": xyz(at), "axis": xyz(axis), "on": on, "moves": list, "try": { "object": free, "path": path, "values": [num(a), num((a + b) / 2.0), num(b)], "show": show } }))
}

fn piston(s: &mut Session, p: &Mechanism) -> Result<Value> {
    let (Some(c), Some(r)) = (p.cylinder.clone(), p.rod.clone()) else { return Err(Error::invalid("a piston needs \"cylinder\" and \"rod\", two objects; prop recipe \"hydraulic_cylinder\" makes a pair")) };
    if c == r { return Err(Error::invalid("\"cylinder\" and \"rod\" are the same object; mesh.separate makes two of it")) }
    let (a, b) = (points(s, &c)?, points(s, &r)?);
    let ((ca, long, _), (cb, _, _)) = (shape(&a), shape(&b));
    // from the cylinder towards the rod
    let d = cb - ca;
    let size = Aabb::from_points(&a).size().length();
    let axis = if d.length() > size * 0.1 && d.normalize().dot(long).abs() > 0.9 { long * d.dot(long).signum() } else if d.length() > size * 0.1 { d.normalize() } else { return Err(Error::invalid(format!("the middles of \"{c}\" and \"{r}\" lie on each other, so nobody knows which way it pushes; pull the rod out a little first"))) };
    let along = |v: &[Vec3]| v.iter().map(|q| (*q - ca).dot(axis)).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x)));
    let (ac, bc) = (along(&a), along(&b));
    let (base, tip) = (ca + axis * ac.0, ca + axis * bc.1);
    let held = |s: &Session, w: &Option<Place>, n: &str, key: &str| -> Result<Option<String>> {
        Ok(match w {
            Some(Place::Object(o)) => { s.doc.object(o)?; if *o == c || *o == r { return Err(Error::invalid(format!("\"{key}\" is the thing that carries the piston's end, not the piston itself"))) } Some(o.clone()) }
            Some(Place::Point(_)) => return Err(Error::invalid(format!("\"{key}\" of a piston is an object that its end is fixed to"))),
            None => s.doc.objects[n].parent.clone(),
        })
    };
    let (from, to) = (held(s, &p.from, &c, "from")?, held(s, &p.to, &r, "to")?);
    if from == to { s.note("both ends of the piston are on the same thing, so it will never move; give \"from\" and \"to\"") }
    let show = [Some(c.clone()), Some(r.clone()), from.clone(), to.clone()].into_iter().flatten().collect::<Vec<_>>();
    _ = show;
    let base_at = empty(s, &format!("{c} Base"), base, axis, from.as_deref(), size * 0.1)?;
    let tip_at = empty(s, &format!("{r} Tip"), tip, -axis, to.as_deref(), size * 0.1)?;
    // each looks at a fixed point where the other one is held. At each other would be a circle: one of them would be a step behind
    let base_eye = empty(s, &format!("{c} Base Point"), base, Vec3::Z, from.as_deref(), size * 0.05)?;
    let tip_eye = empty(s, &format!("{r} Tip Point"), tip, Vec3::Z, to.as_deref(), size * 0.05)?;
    for (n, t) in [(&base_at, &tip_eye), (&tip_at, &base_eye)] { hold(s, n, "Aim", Space::World, ConstraintKind::DampedTrack { target: Some(t.clone()), subtarget: String::new(), track_axis: TrackAxis::Z })?; }
    keep_under(s, &c, &base_at)?;
    keep_under(s, &r, &tip_at)?;
    let (now, body, rod) = (bc.1 - ac.0, ac.1 - ac.0, bc.1 - bc.0);
    // at least a tenth of the rod stays inside
    let (short, long) = (body.max(rod), body + rod * 0.9);
    // scene.check_parts looks at it while it moves
    s.doc.object_mut(&base_at)?.props.insert("piston".into(), json!({ "tip": tip_at, "cylinder": c, "rod": r, "shortest": short, "longest": long }));
    if now < short * 0.999 { s.note(format!("the rod sticks out of the closed end of the cylinder: it is {rod:.3} m long, the cylinder {body:.3}")) }
    Ok(json!({ "follows": [from, to], "length": num(now), "shortest": num(short), "longest": num(long), "base": xyz(base), "tip": xyz(tip), "says": format!("it can push {:.3} m further out and {:.3} m in before the rod leaves the cylinder or hits its end", (long - now).max(0.0), (now - short).max(0.0)) }))
}

fn gears(s: &mut Session, p: &Mechanism, list: Vec<String>) -> Result<Value> {
    if list.len() < 2 { return Err(Error::invalid("gears need at least two \"objects\", in the order in which they touch")) }
    if p.teeth.as_ref().is_some_and(|t| t.len() != list.len() || t.contains(&0)) { return Err(Error::invalid(format!("\"teeth\" needs a number for each of the {} gears", list.len()))) }
    let given = direction(p)?;
    let mut all = vec![];
    for n in &list {
        let pts = points(s, n)?;
        let (_, _, thin) = shape(&pts);
        let axis = given.unwrap_or(straight(if thin.element_sum() < 0.0 { -thin } else { thin }));
        // the middle of a gear is the middle of its rim
        let c = Aabb::from_points(&pts).center();
        let r = pts.iter().map(|q| { let d = *q - c; (d - axis * d.dot(axis)).length() }).fold(0.0, f32::max);
        all.push((c, axis, r));
    }
    let size = |i: usize| p.teeth.as_ref().map_or(all[i].2, |t| t[i] as f32);
    let mut pins: Vec<String> = vec![];
    let mut ratios = vec![];
    for (i, n) in list.iter().enumerate() {
        let (c, axis, r) = all[i];
        let on = p.on.clone().or_else(|| s.doc.objects[n].parent.clone());
        let mount = empty(s, &format!("{n} Axle Mount"), c, axis, on.as_deref(), r * 0.2)?;
        let pin = empty(s, &format!("{n} Axle"), c, axis, Some(&mount), r * 0.4)?;
        { let o = s.doc.object_mut(&pin)?; o.set_matrix_basis(&Mat4::IDENTITY); (o.matrix_parent_inverse, o.rotation_mode) = (Mat4::IDENTITY, RotationMode::Xyz); }
        keep_under(s, n, &pin)?;
        if i > 0 {
            // outside on outside turns back, a small one inside a ring turns the same way
            let (apart, big) = (c.distance(all[i - 1].0), r.max(all[i - 1].2));
            let way = if apart < big * 0.9 && apart > 0.02 * big { 1.0 } else if apart <= 0.02 * big { 1.0 } else { -1.0 } * axis.dot(all[i - 1].1).signum();
            let k = if apart <= 0.02 * big { 1.0 } else { size(i - 1) / size(i) } * way;
            s.sub("driver.add", json!({ "objects": [pin], "path": "rotation.z", "expression": format!("a * {k}"), "variables": { "a": format!("{}.rotation.z", pins[i - 1]) } }))?;
            ratios.push(num(k));
            if apart > (r + all[i - 1].2) * 1.1 { s.note(format!("\"{}\" and \"{n}\" do not touch: {:.3} m apart, {:.3} m would fit", list[i - 1], apart, r + all[i - 1].2)) }
        }
        pins.push(pin);
    }
    Ok(json!({ "animate": { "object": pins[0], "path": "rotation.z" }, "unit": "degrees", "ratios": ratios, "axles": pins, "try": { "object": pins[0], "path": "rotation.z", "values": [0, 30, 60], "show": list } }))
}

fn wheels(s: &mut Session, p: &Mechanism, list: Vec<String>) -> Result<Value> {
    let car = p.vehicle.clone().or_else(|| p.on.clone()).ok_or_else(|| Error::invalid("a wheel needs \"vehicle\": the object that drives"))?;
    s.doc.object(&car)?;
    let given = direction(p)?;
    let mut out = vec![];
    for n in &list {
        let pts = points(s, n)?;
        let (_, _, thin) = shape(&pts);
        let axis = given.unwrap_or(straight(thin));
        let axis = if axis.element_sum() < 0.0 { -axis } else { axis };
        let b = Aabb::from_points(&pts);
        let c = b.center();
        let r = p.radius.unwrap_or_else(|| pts.iter().map(|q| { let d = *q - c; (d - axis * d.dot(axis)).length() }).fold(0.0, f32::max));
        if r <= 0.0 { return Err(Error::invalid("the radius of a wheel is more than 0")) }
        if axis.z.abs() > 0.9 { return Err(Error::invalid(format!("the axle of \"{n}\" stands upright; give \"axis\""))) }
        let mount = empty(s, &format!("{n} Axle Mount"), c, axis, Some(&car), r * 0.3)?;
        let pin = empty(s, &format!("{n} Axle"), c, axis, Some(&mount), r * 0.5)?;
        { let o = s.doc.object_mut(&pin)?; o.set_matrix_basis(&Mat4::IDENTITY); (o.matrix_parent_inverse, o.rotation_mode) = (Mat4::IDENTITY, RotationMode::Xyz); }
        keep_under(s, n, &pin)?;
        // rolling without slipping: the lowest point stands still
        let way = Vec3::Z.cross(axis).normalize() * -1.0;
        let k = (1.0 / r).to_degrees();
        s.sub("driver.add", json!({ "objects": [pin], "path": "rotation.z", "expression": format!("(x * {} + y * {}) * {k}", way.x, way.y), "variables": { "x": format!("{car}.location.x"), "y": format!("{car}.location.y") } }))?;
        out.push(json!({ "wheel": n, "axle": pin, "radius": num(r), "rolls_along": xyz(way) }));
    }
    s.note("the wheels turn with the vehicle's own location along a straight line; for curved roads and steering use asset.move");
    Ok(json!({ "animate": { "object": car, "path": "location" }, "wheels": out }))
}

fn rope(s: &mut Session, p: &Mechanism) -> Result<Value> {
    let (Some(a), Some(b)) = (&p.from, &p.to) else { return Err(Error::invalid("a rope needs \"from\" and \"to\": objects or points")) };
    let r = p.radius.unwrap_or(0.01);
    if !(r > 0.0 && r < 100.0) { return Err(Error::invalid("\"radius\" is in metres and more than 0")) }
    // it ends on the surface that looks at the other end, or where a point is given
    let place = |s: &mut Session, x: &Place| -> Result<Vec3> { Ok(match x { Place::Point(q) => Vec3::from(*q), Place::Object(o) => { s.doc.object(o)?; let b = s.bounds(o)?; if b.is_empty() { s.matrix_world(o)?.translation.into() } else { b.center() } } }) };
    let (pa, pb) = (place(s, a)?, place(s, b)?);
    let length = pa.distance(pb);
    if length < 1e-5 { return Err(Error::invalid("both ends of the rope are at the same place")) }
    let names = [a, b].map(|x| match x { Place::Object(o) => Some(o.clone()), _ => None });
    let n = unique_name("Rope", |n| s.doc.objects.contains_key(n));
    let ends: Vec<String> = [(pa, &names[0], "Start"), (pb, &names[1], "End")].into_iter().map(|(q, o, w)| empty(s, &format!("{n} {w}"), q, Vec3::Z, o.as_deref(), r * 6.0)).collect::<Result<_>>()?;
    let made = s.sub("object.add", json!({ "type": "cylinder", "name": n, "size": [r * 2.0, r * 2.0, length], "smooth": true }))?;
    let n = made["objects"][0]["name"].as_str().or(made["name"].as_str()).unwrap_or(&n).to_string();
    // its long side along Y, its start in the origin
    let m = s.doc.mesh_of_mut(&n)?;
    m.primitive = None;
    m.positions = m.positions.iter().map(|q| vec3(q.x, q.z + length * 0.5, -q.y)).collect();
    s.doc.object_mut(&n)?.set_matrix_basis(&Mat4::IDENTITY);
    hold(s, &n, "Start", Space::World, ConstraintKind::CopyLocation { target: Some(ends[0].clone()), subtarget: String::new(), use_x: true, use_y: true, use_z: true, use_offset: false, invert_x: false, invert_y: false, invert_z: false })?;
    hold(s, &n, "Stretch", Space::World, ConstraintKind::StretchTo { target: Some(ends[1].clone()), subtarget: String::new(), rest_length: length, bulge: 0.0, keep_axis: KeepAxis::PlaneX })?;
    Ok(json!({ "object": n, "ends": ends, "length": num(length), "says": "move its ends or what they hang on; the rope follows" }))
}

/// Every link turned around its own running direction, on top of what the path does.
fn turn_links(s: &mut Session, links: &[String], quarters: u32) -> Result<()> {
    for l in links {
        let o = s.doc.object_mut(l)?;
        let scale = o.scale;
        o.set_matrix_basis(&(Mat4::from_rotation_y(quarters as f32 * std::f32::consts::FRAC_PI_2) * Mat4::from_scale(scale)));
    }
    Ok(())
}
fn track(s: &mut Session, p: &Mechanism) -> Result<Value> {
    let (Some(curve), Some(link)) = (p.curve.clone(), p.link.clone()) else { return Err(Error::invalid("a track needs \"curve\" (a closed curve) and \"link\" (the object of one link); for a track that stands still mesh.along {\"kind\": \"track\"} is simpler")) };
    if !matches!(s.doc.object(&curve)?.data, ObjectData::Curve(_)) { return Err(Error::invalid(format!("\"{curve}\" is no curve; curve.add {{\"closed\": true}} makes one"))) }
    let info = s.sub("curve.info", json!({ "object": curve, "samples": 64 }))?;
    let long: f32 = info["lines"].as_array().into_iter().flatten().filter_map(|x| x["length"].as_f64()).sum::<f64>() as f32;
    if long < 1e-4 { return Err(Error::invalid(format!("the curve \"{curve}\" has no length"))) }
    let pts = points(s, &link)?;
    let (_, to, _) = { let m = s.matrix_world(&link)?; let back = m.inverse(); let b = Aabb::from_points(&pts.iter().map(|q| back.transform_point3(*q)).collect::<Vec<_>>()); (b, b.size() * m.to_scale_rotation_translation().0, 0) };
    let pitch = to.y.max(1e-4);
    let n = p.count.unwrap_or((long / pitch).round() as u32);
    if !(3..=600).contains(&n) { return Err(Error::invalid(format!("{n} links: 3 to 600 are possible; the curve is {long:.2} m long, a link {pitch:.3} m"))) }
    // from the line itself: an open loop has no surface, so its bounds say nothing
    let line: Vec<Vec3> = info["lines"].as_array().into_iter().flatten().flat_map(|l| l["samples"].as_array().into_iter().flatten()).filter_map(|q| serde_json::from_value::<[f32; 3]>(q["at"].clone()).ok().map(Vec3::from)).collect();
    let middle = if line.is_empty() { s.bounds(&curve)?.center() } else { Aabb::from_points(&line).center() };
    let on = p.on.clone().or_else(|| s.doc.objects[&curve].parent.clone());
    let control = empty(s, &format!("{link} Drive"), middle, Vec3::Z, on.as_deref(), long * 0.02)?;
    s.doc.object_mut(&control)?.props.insert("metres".into(), json!(0.0));
    let first = (*s.doc.objects[&link]).clone();
    let home: Vec<String> = s.doc.collections_of(&link).map(String::from).collect();
    let mut links = vec![];
    for i in 0..n {
        let name = if i == 0 { link.clone() } else {
            let x = unique_name(&format!("{link} {:03}", i + 1), |x| s.doc.objects.contains_key(x));
            let x = s.doc.add_object(&x, first.clone());
            for c in &home { s.doc.collection_mut(c)?.objects.push(x.clone()) }
            x
        };
        {
            let o = s.doc.object_mut(&name)?;
            (o.parent, o.matrix_parent_inverse) = (None, Mat4::IDENTITY);
            let scale = o.scale;
            o.set_matrix_basis(&Mat4::from_scale(scale));
            o.constraints.clear();
        }
        hold(s, &name, "Run", Space::World, ConstraintKind::FollowPath { target: Some(curve.clone()), offset_factor: i as f32 / n as f32, use_curve_follow: true, forward_axis: TrackAxis::Y, up_axis: TrackAxis::Z })?;
        s.sub("driver.add", json!({ "objects": [name], "path": "constraints[\"Run\"].offset_factor", "expression": format!("(x / {long} + {}) % 1", i as f32 / n as f32), "variables": { "x": format!("{control}[\"metres\"]") } }))?;
        links.push(name);
    }
    // the links lie flat: what was up on the link looks away from the middle of the loop
    let mut best = (f32::MIN, 0);
    for quarters in 0..4 {
        turn_links(s, &links, quarters)?;
        let e = s.eval();
        let out: f32 = links.iter().filter_map(|l| e.objects.get(l)).map(|o| (Vec3::from(o.matrix_world.translation) - middle).normalize_or_zero().dot(o.matrix_world.transform_vector3(Vec3::Z).normalize_or_zero())).sum::<f32>() / n as f32;
        if out > best.0 + 1e-3 { best = (out, quarters) }
    }
    turn_links(s, &links, best.1)?;
    let gap = long / n as f32 - pitch;
    if gap.abs() > pitch * 0.12 { s.note(format!("{n} links of {pitch:.3} m on {long:.2} m leave {gap:.3} m between them; {} would fit", (long / pitch).round())) }
    Ok(json!({ "animate": { "object": control, "path": "[\"metres\"]" }, "unit": "metres", "links": n, "pitch": num(long / n as f32), "length": num(long), "try": { "object": control, "path": "[\"metres\"]", "values": [0.0, num(long / n as f32 * 0.5)], "show": links } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(s: &mut Session, kind: &str, name: &str, size: [f32; 3], at: [f32; 3]) {
        s.call("object.add", json!({"type": kind, "name": name, "size": size, "location": at})).unwrap();
    }
    fn at(s: &mut Session, n: &str, p: Vec3) -> Vec3 {
        s.eval().objects[n].matrix_world.transform_point3(p)
    }
    /// A door-like arm on a post, pushed by a cylinder.
    #[test]
    fn a_piston_follows_an_arm_on_a_hinge() {
        let mut s = Session::with(Doc::empty());
        part(&mut s, "cube", "Post", [0.4, 0.4, 2.0], [0.0, 0.0, 1.0]);
        part(&mut s, "cube", "Arm", [3.0, 0.2, 0.2], [1.5, 0.0, 2.1]);
        part(&mut s, "cylinder", "Pin", [0.1, 0.1, 0.6], [0.0, 0.0, 2.1]);
        s.call("object.transform", json!({"objects": "Pin", "rotate": [90, 0, 0]})).unwrap();
        for (n, z, r, l) in [("Cyl", 0.5, 0.12, 0.8), ("Rod", 1.2, 0.06, 0.9)] {
            // from (0.3, 0.5) up to the arm
            s.call("object.add", json!({"type": "cylinder", "name": n, "size": [r, r, l], "location": [0.3 + (z - 0.1) * 0.5, 0.0, 0.5 + (z - 0.1) * 0.9]})).unwrap();
            s.call("object.transform", json!({"objects": n, "rotation": [0, (0.5f32).atan2(0.9).to_degrees(), 0]})).unwrap();
        }
        let r = s.call("rig.mechanism", json!({"kind": "hinge", "objects": "Arm", "at": "Pin", "min": -20, "max": 50, "on": "Post", "picture": false})).unwrap().result;
        let (o, path) = (r["animate"]["object"].as_str().unwrap().to_string(), r["animate"]["path"].as_str().unwrap().replace("rotation.", "rotation_euler."));
        assert!(Vec3::from_slice(&serde_json::from_value::<Vec<f32>>(r["axis"].clone()).unwrap()).abs().distance(Vec3::Y) < 0.01, "{r}");
        let r = s.call("rig.mechanism", json!({"kind": "piston", "cylinder": "Cyl", "rod": "Rod", "from": "Post", "to": "Arm", "picture": false})).unwrap().result;
        let before = (at(&mut s, "Cyl", Vec3::ZERO), at(&mut s, "Rod", Vec3::ZERO), at(&mut s, "Arm", vec3(1.0, 0.0, 0.0)));
        for turn in [-15.0f32, 20.0, 90.0] {
            props::set(&mut s.doc, genga_core::Kind::Object, &o, &path, json!(turn.to_radians())).unwrap();
            let arm = at(&mut s, "Arm", vec3(1.0, 0.0, 0.0));
            let angle = (arm.z - 2.1).atan2(arm.x).to_degrees().abs();
            assert!((angle - turn.abs().min(50.0)).abs() < 0.5 || (angle - 20.0).abs() < 0.5, "the arm is at {angle} for {turn}");
            // cylinder and rod lie on one line, and the rod is as far from the arm as before
            let (c, d) = (at(&mut s, "Cyl", Vec3::ZERO), at(&mut s, "Rod", Vec3::ZERO));
            let axis = (at(&mut s, "Cyl", Vec3::Z) - c).normalize();
            let off = (d - c) - axis * (d - c).dot(axis);
            assert!(off.length() < 0.002, "{turn}: {off}");
            assert!(c.distance(before.0) < 0.4);
        }
        assert!(r["longest"].as_f64().unwrap() > r["length"].as_f64().unwrap(), "{r}");
        // the whole machine drives off and turns: the same picture as before, seen from the machine
        props::set(&mut s.doc, genga_core::Kind::Object, &o, &path, json!(0.0)).unwrap();
        part(&mut s, "cube", "Car", [1.0, 1.0, 0.2], [0.0, 0.0, 0.0]);
        s.call("object.parent", json!({"objects": "Post", "parent": "Car"})).unwrap();
        let seen = |s: &mut Session| { let e = s.eval(); let car = e.objects["Car"].matrix_world.inverse(); ["Cyl", "Rod", "Arm"].map(|n| [Vec3::ZERO, Vec3::Z].map(|q| car.transform_point3(e.objects[n].matrix_world.transform_point3(q)))) };
        let still = seen(&mut s);
        for (to, turn) in [(vec3(2.0, 0.0, 0.0), 0.0f32), (vec3(-7.0, 3.0, 1.0), 70.0)] {
            let car = s.doc.object_mut("Car").unwrap();
            (car.location, car.rotation_euler.z) = (to, turn.to_radians());
            for (a, b) in still.iter().flatten().zip(seen(&mut s).iter().flatten()) { assert!(a.distance(*b) < 1e-3, "at {to}: {a} is now {b}") }
        }
        let car = s.doc.object_mut("Car").unwrap();
        (car.location, car.rotation_euler.z) = (Vec3::ZERO, 0.0);
        // too far, and the rod leaves the cylinder
        s.call("scene.set", json!({"frame_start": 1, "frame_end": 20})).unwrap();
        s.call("anim.keys", json!({"object": o, "path": "rotation.z", "keys": [[1, 0], [10, -20], [20, 20]]})).unwrap();
        let r = s.call("scene.check_parts", json!({"objects": ["Cyl", "Rod", "Arm", "Post"], "picture": false})).unwrap().result;
        assert!(r.to_string().contains(r#"\"Rod\" leaves \"Cyl\""#), "{r}");
    }
    #[test]
    fn gears_turn_by_their_teeth_and_wheels_by_the_way() {
        let mut s = Session::with(Doc::empty());
        part(&mut s, "cylinder", "A", [1.0, 1.0, 0.1], [0.0, 0.0, 1.0]);
        part(&mut s, "cylinder", "B", [2.0, 2.0, 0.1], [1.5, 0.0, 1.0]);
        let r = s.call("rig.mechanism", json!({"kind": "gears", "objects": ["A", "B"], "picture": false})).unwrap().result;
        assert!((r["ratios"][0].as_f64().unwrap() + 0.5).abs() < 0.01, "{r}");
        props::set(&mut s.doc, genga_core::Kind::Object, r["animate"]["object"].as_str().unwrap(), "rotation_euler.z", json!(1.0)).unwrap();
        let b = at(&mut s, "B", Vec3::X) - at(&mut s, "B", Vec3::ZERO);
        assert!((b.y.atan2(b.x) + 0.5).abs() < 0.01, "{b}");
        // a car that drives one turn of its wheels to the front (-Y)
        part(&mut s, "cube", "Car", [1.0, 3.0, 0.5], [5.0, 0.0, 0.8]);
        part(&mut s, "cylinder", "Wheel", [0.6, 0.6, 0.2], [5.6, 1.0, 0.3]);
        s.call("object.transform", json!({"objects": "Wheel", "rotate": [0, 90, 0]})).unwrap();
        s.call("rig.mechanism", json!({"kind": "wheel", "objects": "Wheel", "vehicle": "Car", "picture": false})).unwrap();
        let low = s.eval().objects["Wheel"].matrix_world.inverse().transform_point3(vec3(5.6, 1.0, 0.0));
        s.doc.object_mut("Car").unwrap().location.y -= 0.03;
        let p = at(&mut s, "Wheel", low);
        assert!((p - vec3(5.6, 1.0, 0.0)).length() < 0.003, "the lowest point stands still while it rolls: {p}");
    }
    #[test]
    fn ropes_reach_and_tracks_run() {
        let mut s = Session::with(Doc::empty());
        part(&mut s, "cube", "Load", [0.5, 0.5, 0.5], [0.0, 0.0, 1.0]);
        let r = s.call("rig.mechanism", json!({"kind": "rope", "from": [0, 0, 5], "to": "Load", "radius": 0.02, "picture": false})).unwrap().result;
        let n = r["object"].as_str().unwrap().to_string();
        s.doc.object_mut("Load").unwrap().location = vec3(1.0, 2.0, 0.5);
        let b = s.bounds(&n).unwrap();
        assert!(b.min.distance(vec3(0.0, 0.0, 0.5)) < 0.06 && b.max.distance(vec3(1.0, 2.0, 5.0)) < 0.06, "{b:?}");
        s.call("curve.add", json!({"shape": "circle", "name": "Loop", "size": 2.0})).unwrap();
        part(&mut s, "cube", "Shoe", [0.4, 0.3, 0.05], [0.0, 0.0, 0.0]);
        let r = s.call("rig.mechanism", json!({"kind": "track", "curve": "Loop", "link": "Shoe", "picture": false})).unwrap().result;
        assert_eq!(r["links"], 21, "{r}");
        let a = at(&mut s, "Shoe", Vec3::ZERO);
        let next = at(&mut s, "Shoe 002", Vec3::ZERO);
        let step = r["pitch"].as_f64().unwrap();
        props::set(&mut s.doc, genga_core::Kind::Object, r["animate"]["object"].as_str().unwrap(), "[\"metres\"]", json!(step)).unwrap();
        let b = at(&mut s, "Shoe", Vec3::ZERO);
        assert!(a.distance(b) > 0.25 && b.distance(next) < 0.01, "{a} {b} {next}");
        // the plates lie flat around the loop, on the ground plan and on a loop that stands upright
        s.call("curve.add", json!({"points": [[3, 0, 0], [4, 0, 0], [4, 0, 1], [3, 0, 1]], "name": "Upright", "closed": true})).unwrap();
        part(&mut s, "cube", "Plate", [0.4, 0.2, 0.04], [0.0, 0.0, 0.0]);
        s.call("rig.mechanism", json!({"kind": "track", "curve": "Upright", "link": "Plate", "picture": false})).unwrap();
        // a loop without a surface, beside the middle of the world
        s.call("curve.add", json!({"points": [[3, -4, 0], [4, -4, 0], [4, -4, 1], [3, -4, 1]], "name": "Line", "closed": true, "fill": false, "kind": "poly"})).unwrap();
        part(&mut s, "cube", "Tread", [0.4, 0.2, 0.04], [0.0, 0.0, 0.0]);
        s.call("rig.mechanism", json!({"kind": "track", "curve": "Line", "link": "Tread", "picture": false})).unwrap();
        for (n, middle) in [("Shoe", Vec3::ZERO), ("Shoe 007", Vec3::ZERO), ("Plate", vec3(3.5, 0.0, 0.5)), ("Plate 008", vec3(3.5, 0.0, 0.5)), ("Tread", vec3(3.5, -4.0, 0.5)), ("Tread 008", vec3(3.5, -4.0, 0.5)), ("Tread 015", vec3(3.5, -4.0, 0.5))] {
            let (p, up) = (at(&mut s, n, Vec3::ZERO), at(&mut s, n, Vec3::Z) - at(&mut s, n, Vec3::ZERO));
            assert!((p - middle).normalize().dot(up.normalize()) > 0.6, "{n}: {p} {up}");
        }
    }
}
