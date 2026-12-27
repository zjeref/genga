//! Putting things where they belong, measured by their real size: on, next to, in rows, looking at.

use crate::{
    domains::{num, object::{axis_index, point, tops}, places, xyz},
    *,
};
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

fn group_bounds(s: &mut Session, names: &[String]) -> Result<Aabb> {
    names.iter().try_fold(Aabb::EMPTY, |b, n| Ok(b.union(&s.bounds(n)?)))
}
/// The shape of the object itself; of its children when it has none (an empty that holds a group), but
/// not of `without`, which may hang on it already.
fn own_bounds(s: &mut Session, name: &str, without: &[String]) -> Result<Aabb> {
    s.doc.object(name)?;
    let gone: IndexSet<String> = without.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    let e = s.eval();
    let of = |n: &str| e.objects.get(n).and_then(|o| o.render_mesh.as_ref().map(|m| session::box_at(m, &o.matrix_world))).filter(|b| !b.is_empty());
    let b = of(name).unwrap_or_else(|| s.doc.with_descendants(name).iter().filter(|n| !gone.contains(*n)).filter_map(|n| of(n)).fold(Aabb::EMPTY, |a, b| a.union(&b)));
    if b.is_empty() || !e.objects.contains_key(name) { s.bounds(name) } else { Ok(b) }
}
/// Shift by world metres.
pub(crate) fn move_by(s: &mut Session, names: &[String], d: Vec3) -> Result<()> {
    for n in tops(&s.doc, names) {
        let mut m = s.matrix_world(&n)?;
        m.translation += Vec3A::from(d);
        s.set_matrix_world(&n, m)?;
    }
    Ok(())
}
const SIDES: [(&str, usize, f32); 6] = [("top", 2, 1.0), ("bottom", 2, -1.0), ("left", 0, -1.0), ("right", 0, 1.0), ("front", 1, -1.0), ("back", 1, 1.0)];
fn side(n: &str) -> Result<(usize, f32)> {
    SIDES.iter().find(|x| x.0 == n).map(|x| (x.1, x.2)).ok_or_else(|| Error::not_found("side", n, SIDES.map(|x| x.0)))
}

/// Put objects against another one so that they touch: a cup on a table, a picture on a wall. Several objects move as one group.
#[derive(Deserialize, JsonSchema)]
struct On {
    objects: Names,
    target: String,
    /// top (default), bottom, left (-X), right (+X), front (-Y), back (+Y)
    side: Option<String>,
    /// metres between them; negative sinks in
    gap: Option<f32>,
    /// where on that side: "center" (default), "keep" (do not slide), or metres from the centre [right, back] on top/bottom, [along, up] on the other sides
    at: Option<At>,
    /// true: rest on the real surface (default on top: a table with pegs, a chair, a bowl); false: against the bounding box (default on the other sides)
    surface: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum At {
    Word(String),
    Offset([f32; 2]),
}
fn on(s: &mut Session, p: On) -> Result<Value> {
    let names = s.targets(Some(&p.objects))?;
    let (axis, sign) = side(p.side.as_deref().unwrap_or("top"))?;
    if names.contains(&p.target) {
        return Err(Error::invalid(format!("\"{}\" cannot be placed on itself", p.target)));
    }
    let (b, t) = (group_bounds(s, &names)?, own_bounds(s, &p.target, &names)?);
    let mut d = t.center() - b.center();
    let others: Vec<usize> = (0..3).filter(|i| *i != axis).collect();
    match &p.at {
        None => {}
        Some(At::Offset(o)) => others.iter().zip(o).for_each(|(i, x)| d[*i] += x),
        Some(At::Word(w)) if w == "center" => {}
        Some(At::Word(w)) if w == "keep" => others.iter().for_each(|i| d[*i] = 0.0),
        Some(At::Word(w)) => return Err(Error::not_found("place", w, ["center", "keep"])),
    }
    let gap = p.gap.unwrap_or(0.0);
    d[axis] = if sign > 0.0 { t.max[axis] - b.min[axis] + gap } else { t.min[axis] - b.max[axis] - gap };
    move_by(s, &names, d)?;
    if p.surface.unwrap_or(axis == 2 && sign > 0.0) {
        let mut dir = Vec3::ZERO;
        dir[axis] = -sign;
        match contact(s, &names, std::slice::from_ref(&p.target), dir)? {
            Some(way) => {
                move_by(s, &names, dir * (way - gap))?;
                let deep = way - gap;
                if p.surface.is_none() && deep > (t.size()[axis] * 0.1).max(0.02) {
                    s.note(format!("it rests on the real surface, {deep:.2} m under the highest point of \"{}\"; `surface`: false puts it up there", p.target));
                }
            }
            None => s.note("nothing of the target lies below; used its bounding box"),
        }
    }
    Ok(places(s, &names))
}

/// A mesh in the world, ready for rays.
pub(crate) struct Solid {
    pub name: String,
    pub bvh: Arc<MeshBvh>,
    pub mesh: Arc<Mesh>,
    pub to_world: Affine3A,
    pub to_local: Affine3A,
    pub bounds: Aabb,
}
pub(crate) fn solids(s: &mut Session, names: &[String]) -> Vec<Solid> {
    let e = s.eval();
    names
        .iter()
        .flat_map(|n| s.doc.with_descendants(n))
        .collect::<IndexSet<_>>()
        .into_iter()
        .filter_map(|n| {
            let o = e.objects.get(&n).filter(|o| o.visible)?;
            let (mesh, to_world) = (o.mesh.clone()?, o.matrix_world);
            let bvh = s.bvh(&n)?;
            let bounds = mesh.bounds().transformed(&to_world);
            Some(Solid { name: n, bvh, mesh, to_world, to_local: to_world.inverse(), bounds })
        })
        .collect()
}
impl Solid {
    /// Distance in units of `d`, position and normal in the world.
    pub fn ray(&self, o: Vec3, d: Vec3, max: f32) -> Option<(f32, Vec3, Vec3)> {
        let h = self.bvh.ray(self.to_local.transform_point3(o), self.to_local.transform_vector3(d), max)?;
        let n = Vec3::from(self.to_local.matrix3.transpose() * Vec3A::from(h.normal)).normalize_or(Vec3::Z);
        Some((h.distance, o + d * h.distance, n))
    }
    /// A few thousand vertices spread over the mesh, in the world.
    pub fn points(&self) -> impl Iterator<Item = Vec3> + '_ {
        let step = (self.mesh.vert_count() / 4000).max(1);
        self.mesh.positions.iter().step_by(step).map(|p| self.to_world.transform_point3(*p))
    }
}
/// How far `names` can travel along `dir` until they touch `onto`. They start one own height
/// earlier, so that something half sunk in comes out on top.
pub(crate) fn contact(s: &mut Session, names: &[String], onto: &[String], dir: Vec3) -> Result<Option<f32>> {
    let (m, mut t) = (solids(s, names), solids(s, onto));
    // a mug that hangs on the table is no part of what it falls on
    t.retain(|x| !m.iter().any(|y| y.name == x.name));
    let b = m.iter().fold(Aabb::EMPTY, |b, x| b.union(&x.bounds));
    let back = b.size().dot(dir.abs()) + 1e-4;
    let mut best = f32::INFINITY;
    for a in &m {
        for x in &t {
            for p in a.points() {
                if let Some((d, ..)) = x.ray(p - dir * back, dir, best) {
                    best = d;
                }
            }
            for p in x.points() {
                if let Some((d, ..)) = a.ray(p + dir * back, -dir, best) {
                    best = d;
                }
            }
        }
    }
    Ok(best.is_finite().then_some(best - back))
}

/// Let objects fall until they touch what is below them (or the ground at z = 0). For trees on a hill, props on uneven surfaces.
#[derive(Deserialize, JsonSchema)]
struct Drop {
    objects: Option<Names>,
    /// only land on these; default: every other visible object
    onto: Option<Names>,
    /// drop each object by itself (default) or all as one group
    #[serde(default)]
    group: bool,
}
fn drop(s: &mut Session, p: Drop) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let own: IndexSet<String> = names.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    let e = s.eval();
    let mut floor: Vec<String> = match &p.onto {
        Some(o) => s.targets(Some(o))?,
        None => e.objects.iter().filter(|(n, o)| o.visible && o.render_mesh.is_some() && !own.contains(*n)).map(|(n, _)| n.clone()).collect(),
    };
    let groups: Vec<Vec<String>> = if p.group { vec![names.clone()] } else { tops(&s.doc, &names).into_iter().map(|n| vec![n]).collect() };
    let mut grounded = vec![];
    for g in &groups {
        let mine: IndexSet<String> = g.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
        let others: Vec<String> = floor.iter().filter(|n| !mine.contains(*n)).cloned().collect();
        let t = match contact(s, g, &others, Vec3::NEG_Z)? {
            Some(t) => t,
            None => {
                grounded.extend(g.iter().cloned());
                group_bounds(s, g)?.min.z
            }
        };
        move_by(s, g, Vec3::NEG_Z * t)?;
        // things dropped earlier are ground for the next ones
        if p.onto.is_none() {
            floor.extend(mine);
        }
    }
    if !grounded.is_empty() {
        s.note(format!("nothing below {}; put on the ground at z = 0", grounded.join(", ")));
    }
    Ok(places(s, &names))
}

/// Line objects up with another object or a point: same height, same left edge, same middle.
#[derive(Deserialize, JsonSchema)]
struct Align {
    objects: Names,
    /// "x", "y", "z" or several: "xy"
    axis: String,
    /// object name, [x, y, z], "world" or "cursor"; default: the first of the objects
    to: Option<Value>,
    /// which part of each object: "center" (default), "min", "max" or "origin"
    edge: Option<String>,
}
fn align(s: &mut Session, p: Align) -> Result<Value> {
    let names = s.targets(Some(&p.objects))?;
    let axes: Vec<usize> = p.axis.chars().map(|c| axis_index(&c.to_string())).collect::<Result<_>>()?;
    let edge = p.edge.as_deref().unwrap_or("center");
    let at = |s: &mut Session, n: &str| -> Result<Vec3> {
        let b = s.bounds(n)?;
        Ok(match edge {
            "center" => b.center(),
            "min" => b.min,
            "max" => b.max,
            "origin" => s.matrix_world(n)?.translation.into(),
            e => return Err(Error::not_found("edge", e, ["center", "min", "max", "origin"])),
        })
    };
    let goal = match &p.to {
        None => at(s, &names[0])?,
        Some(Value::String(n)) if s.doc.objects.contains_key(n) => at(s, n)?,
        Some(v) => point(s, v, &names)?,
    };
    for n in &names {
        let d = goal - at(s, n)?;
        let d = Vec3::from_array(std::array::from_fn(|i| if axes.contains(&i) { d[i] } else { 0.0 }));
        move_by(s, std::slice::from_ref(n), d)?;
    }
    Ok(places(s, &names))
}

/// Space objects evenly along an axis. With `gap`: that many metres between neighbours, starting at the first; without: between the two outermost ones.
#[derive(Deserialize, JsonSchema)]
struct Distribute {
    objects: Names,
    axis: String,
    /// metres of air between neighbours; 0 = touching (stack things with axis "z")
    gap: Option<f32>,
}
fn distribute(s: &mut Session, p: Distribute) -> Result<Value> {
    let mut names = s.targets(Some(&p.objects))?;
    let i = axis_index(&p.axis)?;
    let mut b: IndexMap<String, Aabb> = names.iter().map(|n| Ok((n.clone(), s.bounds(n)?))).collect::<Result<_>>()?;
    b.sort_by(|_, a, _, b| a.center()[i].total_cmp(&b.center()[i]));
    names = b.keys().cloned().collect();
    if names.len() < 2 {
        return Err(Error::invalid("needs at least two objects"));
    }
    let total: f32 = b.values().map(|b| b.size()[i]).sum();
    let gap = p.gap.unwrap_or((b[b.len() - 1].max[i] - b[0].min[i] - total) / (b.len() - 1) as f32);
    let mut x = b[0].min[i];
    for (n, bb) in &b {
        let mut d = Vec3::ZERO;
        d[i] = x - bb.min[i];
        move_by(s, std::slice::from_ref(n), d)?;
        x += bb.size()[i] + gap;
    }
    Ok(places(s, &names))
}

/// Turn objects towards a target. Cameras and lights aim at it; other objects turn their front (-Y) to it.
#[derive(Deserialize, JsonSchema)]
struct LookAt {
    objects: Option<Names>,
    /// object name or [x, y, z]
    target: Value,
    /// only turn around the vertical axis (default for things that are not cameras or lights)
    upright: Option<bool>,
    /// keep looking while things move: adds a Track To constraint (target must be an object)
    #[serde(default)]
    track: bool,
}
fn look_at(s: &mut Session, p: LookAt) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    let goal = point(s, &p.target, &[])?;
    for n in &names {
        let aims = matches!(s.doc.object(n)?.data, ObjectData::Camera(_) | ObjectData::Light(_));
        if p.track {
            let Some(t) = p.target.as_str().filter(|t| s.doc.objects.contains_key(*t)) else { return Err(Error::invalid("track needs an object name as target")) };
            let (track_axis, up_axis) = if aims { ("NEGATIVE_Z", "Y") } else { ("NEGATIVE_Y", "Z") };
            s.sub("constraint.add", json!({ "object": n, "type": "TRACK_TO", "target": t, "settings": { "track_axis": track_axis, "up_axis": up_axis } }))?;
            continue;
        }
        let (sc, _, t) = s.matrix_world(n)?.to_scale_rotation_translation();
        let mut d = goal - t;
        if p.upright.unwrap_or(!aims) {
            d.z = 0.0;
        }
        let Some(d) = d.try_normalize() else {
            s.note(format!("\"{n}\" is at the target itself, so it cannot turn towards it"));
            continue;
        };
        let r = if aims { look_rotation(d) } else { track_rotation(d, Vec3::NEG_Y, Vec3::Z) };
        s.set_matrix_world(n, Affine3A::from_scale_rotation_translation(sc, r, t))?;
    }
    Ok(places(s, &names))
}

/// Arrange objects in rows and columns, or fill a grid with copies of one object.
#[derive(Deserialize, JsonSchema)]
struct Grid {
    objects: Option<Names>,
    /// how many along x, y (and z): copies are made when there are fewer objects than places
    count: Option<Vec<u32>>,
    /// metres from middle to middle, one number or [x, y, z]; default: the largest size plus 20 %
    spacing: Option<Xyz>,
    /// middle of the grid; default: the first object
    center: Option<Xyz>,
}
fn grid(s: &mut Session, p: Grid) -> Result<Value> {
    let mut names = tops(&s.doc, &s.targets(p.objects.as_ref())?);
    let n = names.len() as u32;
    let c = match p.count.as_deref() {
        Some([x]) => [*x, 1, 1],
        Some([x, y]) => [*x, *y, 1],
        Some([x, y, z]) => [*x, *y, *z],
        Some(_) => return Err(Error::invalid("count is [columns, rows] or [columns, rows, layers]")),
        None => {
            let x = (n as f32).sqrt().ceil() as u32;
            [x, n.div_ceil(x), 1]
        }
    };
    let total = c.iter().map(|v| *v as u64).product::<u64>();
    if total == 0 || total > 100_000 {
        return Err(Error::invalid("the grid must have 1 to 100000 places"));
    }
    let total = total as usize;
    let mut size = Vec3::ZERO;
    for k in &names {
        size = size.max(s.bounds(k)?.size());
    }
    let sp = p.spacing.map_or(size * 1.2, |x| x.0);
    let first: Vec3 = s.matrix_world(&names[0])?.translation.into();
    let half = vec3((c[0] - 1) as f32, (c[1] - 1) as f32, (c[2] - 1) as f32) * 0.5 * sp;
    let start = p.center.map_or(first, |x| x.0 - half);
    copies(s, &mut names, total)?;
    for (i, k) in names.iter().take(total).enumerate() {
        let i = i as u32;
        let q = vec3((i % c[0]) as f32, (i / c[0] % c[1]) as f32, (i / (c[0] * c[1])) as f32) * sp + start;
        put(s, k, q, None)?;
    }
    names.truncate(total);
    crate::domains::file::select(s, &names);
    Ok(places(s, &names))
}
/// Add linked copies until there are `n`.
fn copies(s: &mut Session, names: &mut Vec<String>, n: usize) -> Result<()> {
    let base = names.clone();
    while names.len() < n {
        let take = (n - names.len()).min(base.len());
        let all: Vec<String> = base[..take].iter().flat_map(|b| s.doc.with_descendants(b)).collect();
        let times = if take == base.len() { (n - names.len()) / base.len() } else { 1 };
        for m in s.doc.duplicate(&all, true, times)? {
            names.extend(base[..take].iter().map(|b| m[b].clone()));
        }
    }
    Ok(())
}
/// Set world position (and rotation) without asking for a full evaluation when there is no parent.
fn put(s: &mut Session, n: &str, at: Vec3, r: Option<Quat>) -> Result<()> {
    if s.doc.object(n)?.parent.is_none() {
        let o = s.doc.object_mut(n)?;
        o.location = at;
        if let Some(r) = r {
            o.set_rotation(r);
        }
        return Ok(());
    }
    let (sc, r0, _) = s.matrix_world(n)?.to_scale_rotation_translation();
    s.set_matrix_world(n, Affine3A::from_scale_rotation_translation(sc, r.unwrap_or(r0), at))
}

/// Arrange objects in a circle or arc, or fill it with copies of one object: chairs around a table, a clock face.
#[derive(Deserialize, JsonSchema)]
struct Ring {
    objects: Option<Names>,
    radius: f32,
    /// how many in total; copies are made when needed
    count: Option<usize>,
    /// object name or [x, y, z]; default: the world origin at the objects' height
    center: Option<Value>,
    /// where the objects' front (-Y) points: "in", "out", "along" or "keep" (default "keep")
    face: Option<String>,
    /// degrees of the first one, 0 = +X, counter-clockwise
    start: Option<f32>,
    /// degrees covered, default 360
    arc: Option<f32>,
}
fn ring(s: &mut Session, p: Ring) -> Result<Value> {
    let mut names = tops(&s.doc, &s.targets(p.objects.as_ref())?);
    let n = p.count.unwrap_or(names.len());
    if n == 0 || n > 100_000 {
        return Err(Error::invalid("count must be 1 to 100000"));
    }
    let z = s.matrix_world(&names[0])?.translation.z;
    let c = match &p.center {
        Some(v) => point(s, v, &names)?,
        None => Vec3::ZERO,
    };
    copies(s, &mut names, n)?;
    names.truncate(n);
    let arc = p.arc.unwrap_or(360.0).to_radians();
    let step = if (arc.abs() - std::f32::consts::TAU).abs() < 1e-4 { arc / n as f32 } else { arc / (n.max(2) - 1) as f32 };
    let face = p.face.as_deref().unwrap_or("keep");
    if !["in", "out", "along", "keep"].contains(&face) {
        return Err(Error::not_found("face", face, ["in", "out", "along", "keep"]));
    }
    let z = if matches!(&p.center, Some(Value::Array(_))) { c.z } else { z };
    for (i, k) in names.iter().enumerate() {
        let a = p.start.unwrap_or(0.0).to_radians() + step * i as f32;
        let d = vec3(a.cos(), a.sin(), 0.0);
        let r = match face {
            "in" => Some(-d),
            "out" => Some(d),
            "along" => Some(vec3(-d.y, d.x, 0.0)),
            _ => None,
        };
        // turns about the vertical only: a leaf that leans keeps leaning
        let q = s.matrix_world(k)?.to_scale_rotation_translation().1;
        let twist = if q.z.abs() + q.w.abs() < 1e-5 { Quat::IDENTITY } else { Quat::from_xyzw(0.0, 0.0, q.z, q.w).normalize() };
        put(s, k, (c + d * p.radius).with_z(z), r.map(|f| track_rotation(f, Vec3::NEG_Y, Vec3::Z) * twist.inverse() * q))?;
    }
    crate::domains::file::select(s, &names);
    Ok(places(s, &names))
}

/// Sizes and distances: one object's box, or how far two objects (or points) are apart.
#[derive(Deserialize, JsonSchema)]
struct Measure {
    /// object name or [x, y, z]
    a: Value,
    b: Option<Value>,
}
fn measure(s: &mut Session, p: Measure) -> Result<Value> {
    let mut side = |v: &Value| -> Result<(Aabb, Option<String>)> {
        if let Some(n) = v.as_str().filter(|n| s.doc.objects.contains_key(*n)) {
            return Ok((s.bounds(n)?, Some(n.to_string())));
        }
        let q = point(s, v, &[])?;
        Ok((Aabb::new(q, q), None))
    };
    let (a, an) = side(&p.a)?;
    let describe = |b: &Aabb| json!({ "min": xyz(b.min), "max": xyz(b.max), "size": xyz(b.size()), "center": xyz(b.center()) });
    let Some(v) = &p.b else { return Ok(describe(&a)) };
    let (b, bn) = side(v)?;
    let gap = (a.min - b.max).max(b.min - a.max);
    let mut out = json!({
        "a": describe(&a),
        "b": describe(&b),
        "center_distance": num(a.center().distance(b.center())),
        "from_a_to_b": xyz(b.center() - a.center()),
        "gap": xyz(gap),
        "boxes_overlap": gap.max_element() < 0.0,
    });
    // true distance between the surfaces
    if let (Some(an), Some(bn)) = (an, bn) {
        let (x, y) = (solids(s, &[an]), solids(s, &[bn]));
        let mut best = f32::INFINITY;
        for (x, y) in x.iter().flat_map(|x| y.iter().map(move |y| (x, y))) {
            for (p, q) in [(x, y), (y, x)] {
                let k = q.to_world.to_scale_rotation_translation().0.abs().max_element().max(1e-9);
                for v in p.points() {
                    if let Some(h) = q.bvh.nearest(q.to_local.transform_point3(v), best / q.to_world.to_scale_rotation_translation().0.abs().min_element().max(1e-9)) {
                        best = best.min(q.to_world.transform_point3(h.position).distance(v)).min(h.distance * k);
                    }
                }
            }
        }
        if best.is_finite() {
            out["surface_distance"] = num(best);
        }
    }
    Ok(out)
}

/// What a straight line hits first: is something in the way, what is under this point?
#[derive(Deserialize, JsonSchema)]
struct Raycast {
    /// object name or [x, y, z]
    from: Value,
    /// aim at this object or point ...
    to: Option<Value>,
    /// ... or go this way; default straight down
    direction: Option<Xyz>,
    /// objects the line passes through
    ignore: Option<Names>,
}
fn raycast(s: &mut Session, p: Raycast) -> Result<Value> {
    let o = point(s, &p.from, &[])?;
    let (d, max) = match (&p.to, p.direction) {
        (Some(t), _) => { let d = point(s, t, &[])? - o; (d.normalize_or_zero(), d.length() + 1e-4) }
        (None, Some(d)) => (d.0.normalize_or_zero(), f32::INFINITY),
        _ => (Vec3::NEG_Z, f32::INFINITY),
    };
    if d == Vec3::ZERO {
        return Err(Error::invalid("the direction has no length"));
    }
    let mut skip: IndexSet<String> = p.ignore.as_ref().map(|n| s.targets(Some(n))).transpose()?.unwrap_or_default().into_iter().collect();
    skip.extend(p.from.as_str().map(String::from));
    let all: Vec<String> = s.doc.objects.keys().filter(|n| !skip.contains(*n)).cloned().collect();
    let mut best: Option<(f32, Vec3, Vec3, String)> = None;
    for x in solids(s, &all).into_iter().filter(|x| !skip.contains(&x.name)) {
        if let Some((t, q, n)) = x.ray(o, d, best.as_ref().map_or(max, |b| b.0)) {
            best = Some((t, q, n, x.name));
        }
    }
    Ok(match best {
        Some((t, q, n, name)) => json!({ "hit": true, "object": name, "location": xyz(q), "normal": xyz(n), "distance": num(t) }),
        None => json!({ "hit": false }),
    })
}

/// Find objects that run into each other: a check after laying out a scene. Parents and their children are not reported.
#[derive(Deserialize, JsonSchema)]
struct Overlaps {
    /// default: everything visible
    objects: Option<Names>,
    /// ignore overlaps less deep than this (default 0.001 m)
    tolerance: Option<f32>,
}
fn overlaps(s: &mut Session, p: Overlaps) -> Result<Value> {
    let names = match &p.objects {
        Some(n) => s.targets(Some(n))?,
        None => s.doc.objects.keys().cloned().collect(),
    };
    let tol = p.tolerance.unwrap_or(0.001);
    let all = solids(s, &names);
    let root = |n: &str| { let mut n = n.to_string(); for _ in 0..s.doc.objects.len() { match s.doc.objects[&n].parent.clone() { Some(q) => n = q, None => break } } n };
    let roots: Vec<String> = all.iter().map(|x| root(&x.name)).collect();
    let mut out = vec![];
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            let (a, b) = (&all[i], &all[j]);
            let gap = (a.bounds.min - b.bounds.max).max(b.bounds.min - a.bounds.max).max_element();
            if roots[i] == roots[j] || gap > -tol {
                continue;
            }
            // how deep vertices of one lie in the other
            let deep = |x: &Solid, y: &Solid| {
                let k = y.to_world.to_scale_rotation_translation().0.abs().min_element();
                let mut inside = 0;
                let mut n = 0;
                let d = x.points().fold(0f32, |m, v| {
                    n += 1;
                    let q = y.to_local.transform_point3(v);
                    if y.bounds.contains(v) && y.bvh.contains(q) {
                        inside += 1;
                        return m.max(y.bvh.nearest(q, f32::INFINITY).map_or(0.0, |h| h.distance * k));
                    }
                    m
                });
                (d, inside == n)
            };
            let ((da, ia), (db, ib)) = (deep(a, b), deep(b, a));
            // edges may cross without any vertex inside
            let crossing = || [(a, b), (b, a)].iter().any(|(x, y)| {
                let step = (x.mesh.edge_count() / 4000).max(1);
                x.mesh.edges.iter().step_by(step).any(|e| {
                    let [p, q] = e.map(|v| x.to_world.transform_point3(x.mesh.positions[v as usize]));
                    let l = p.distance(q);
                    y.ray(p, q - p, 1.0).is_some_and(|(t, ..)| t * l > tol && (1.0 - t) * l > tol)
                })
            });
            let d = da.max(db);
            if d > tol || crossing() {
                let how = if ia { format!("\"{}\" is inside \"{}\"", a.name, b.name) } else if ib { format!("\"{}\" is inside \"{}\"", b.name, a.name) } else { "they cut into each other".into() };
                out.push(json!({ "a": a.name, "b": b.name, "depth": num(d), "how": how }));
            }
        }
    }
    Ok(json!({ "overlaps": out, "checked": all.len() }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("place.on", on);
    r.op("place.drop", drop);
    r.op("place.align", align);
    r.op("place.distribute", distribute);
    r.op("place.look_at", look_at);
    r.op("place.grid", grid);
    r.op("place.ring", ring);
    r.op("place.measure", measure).read_only();
    r.op("place.raycast", raycast).read_only();
    r.op("place.overlaps", overlaps).read_only();
}
