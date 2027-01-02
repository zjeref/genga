//! `scene.check_parts`: the parts of a machine through its whole movement. What hangs in the air, what comes
//! loose, what runs into something else, with the frame and a call that repairs it.

use super::{check::{SURFACES, cm, words}, num, xyz};
use crate::{
    pictures::{Shot, sheet, shot, store},
    *,
};
use genga_core::{glam::Affine3A, *};
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// Check a thing made of many parts while it moves: parts that hang free without touching anything, parts that come loose, parts that run into each other.
///
/// Every frame of the animation is looked at, or one moment when nothing moves. `fix: true` closes the gaps and hangs loose parts on what they belong to; for parts that hit each other it says at which frame, how deep and where, and the movement has to change. Look at `picture`: the parts in question are red. Example: `{"objects": "Crane*", "fix": true}`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CheckParts {
    /// the parts, or the object they hang on; default: everything that shows
    objects: Option<Names>,
    /// default: the frames of the scene when something moves
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    /// look at every n-th frame; default: so that it is about 60 moments
    every: Option<f32>,
    /// metres: what is closer than this touches; default by size, 1 mm for a machine of 2 metres
    touch: Option<f32>,
    /// metres: how deep parts may sink into each other more than at the start; default: 4 times `touch`
    depth: Option<f32>,
    /// parts that are meant to be as they are: names or patterns
    ignore: Option<Names>,
    /// repair what can be repaired (one undo step), then look again
    #[serde(default)]
    fix: bool,
    /// false: no picture
    #[serde(default = "yes")]
    picture: bool,
}
fn yes() -> bool {
    true
}
pub(crate) fn register(r: &mut Registry) {
    r.op("scene.check_parts", check);
}

/// A mesh with points all over it, in its own space.
struct Shape {
    bvh: MeshBvh,
    points: Vec<Vec3>,
}
impl Shape {
    fn new(m: &Mesh) -> Shape {
        let most = 3000;
        let mut points: Vec<Vec3> = m.positions.iter().step_by(m.vert_count().div_ceil(most).max(1)).copied().collect();
        // large faces have few corners: points along their edges, too
        let step = (m.bounds().size().max_element() / 16.0).max(1e-9);
        for e in m.edges.iter() {
            let [a, b] = e.map(|v| m.positions[v as usize]);
            let n = (a.distance(b) / step) as usize;
            points.extend((1..=n).map(|i| a.lerp(b, i as f32 / (n + 1) as f32)));
            if points.len() > most * 2 { break }
        }
        Shape { bvh: MeshBvh::new(m), points }
    }
}
#[derive(Clone)]
struct Part {
    shape: Arc<Shape>,
    mesh: Arc<Mesh>,
    to_world: Affine3A,
    bounds: Aabb,
    scale: f32,
}
fn apart(a: &Aabb, b: &Aabb) -> f32 {
    (a.min - b.max).max(b.min - a.max).max(Vec3::ZERO).length()
}
fn grown(b: &Aabb, d: f32) -> Aabb {
    Aabb::new(b.min - Vec3::splat(d), b.max + Vec3::splat(d))
}
/// How far two objects are from each other in a scene, and the middle between them, when it is not more
/// than `max`.
pub(super) fn between(e: &EvalScene, a: &str, b: &str, max: f32) -> Option<(f32, Vec3)> {
    let part = |n: &str| {
        let o = e.objects.get(n)?;
        let mesh = o.mesh.clone().filter(|m| m.face_count() > 0)?;
        let (bounds, to_world) = (mesh.bounds().transformed(&o.matrix_world), o.matrix_world);
        Some(Part { bounds, to_world, scale: to_world.to_scale_rotation_translation().0.abs().min_element().max(1e-9), shape: Arc::new(Shape::new(&mesh)), mesh })
    };
    let boxes = |n: &str| { let o = e.objects.get(n)?; Some(o.mesh.as_ref()?.bounds().transformed(&o.matrix_world)) };
    // most frames are far from it
    if apart(&boxes(a)?, &boxes(b)?) > max { return None }
    let (a, b) = (part(a)?, part(b)?);
    if crosses(&a, &b) {
        let m = Aabb::new(a.bounds.min.max(b.bounds.min), a.bounds.max.min(b.bounds.max));
        return Some((0.0, m.center()));
    }
    gap(&a, &b, max.min(a.bounds.union(&b.bounds).size().length()), 0.0).map(|g| (g.0, (g.1 + g.2) / 2.0))
}
/// The shortest way from `a` to `b`, when it is not longer than `max`: length, start, end.
fn gap(a: &Part, b: &Part, max: f32, enough: f32) -> Option<(f32, Vec3, Vec3)> {
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for (x, y, swap) in [(a, b, false), (b, a, true)] {
        let k = y.to_world.inverse() * x.to_world;
        let far = y.shape.bvh_box();
        for p in &x.shape.points {
            let limit = best.map_or(max, |b| b.0);
            let l = k.transform_point3(*p);
            if (l - l.clamp(far.min, far.max)).length() * y.scale > limit { continue }
            if let Some(h) = y.shape.bvh.nearest(l, limit / y.scale) {
                let (from, to) = (x.to_world.transform_point3(*p), y.to_world.transform_point3(h.position));
                let d = from.distance(to);
                if best.is_none_or(|b| d < b.0) {
                    best = Some(if swap { (d, to, from) } else { (d, from, to) });
                    if d <= enough { return best }
                }
            }
        }
    }
    best
}
/// Do edges of one go through the other, or is one inside the other?
fn crosses(a: &Part, b: &Part) -> bool {
    [(a, b), (b, a)].iter().any(|(x, y)| {
        let k = y.to_world.inverse() * x.to_world;
        let far = y.shape.bvh_box();
        let step = (x.mesh.edge_count() / 3000).max(1);
        x.shape.points.first().is_some_and(|p| { let l = k.transform_point3(*p); far.contains(l) && y.shape.bvh.contains(l) })
            || x.mesh.edges.iter().step_by(step).any(|e| {
                let [p, q] = e.map(|v| k.transform_point3(x.mesh.positions[v as usize]));
                Aabb::from_points(&[p, q]).intersects(&far) && y.shape.bvh.ray(p, q - p, 1.0).is_some()
            })
    })
}
/// How deep points of one lie in the other, and where.
fn depth(a: &Part, b: &Part) -> (f32, Vec3) {
    let mut most = (0f32, Vec3::ZERO);
    for (x, y) in [(a, b), (b, a)] {
        let k = y.to_world.inverse() * x.to_world;
        let far = y.shape.bvh_box();
        for p in &x.shape.points {
            let l = k.transform_point3(*p);
            if !far.contains(l) { continue }
            let Some(h) = y.shape.bvh.nearest(l, f32::INFINITY) else { continue };
            if h.distance * y.scale > most.0 && y.shape.bvh.contains(l) {
                most = (h.distance * y.scale, x.to_world.transform_point3(*p));
            }
        }
    }
    most
}
impl Shape {
    fn bvh_box(&self) -> Aabb {
        self.bvh.bounds()
    }
}

/// Parts that hold together.
fn groups(n: usize, touching: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
    let mut up: Vec<usize> = (0..n).collect();
    fn top(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i { up[i] = up[up[i]]; i = up[i] }
        i
    }
    for (a, b) in touching {
        let (a, b) = (top(&mut up, a), top(&mut up, b));
        up[a.max(b)] = a.min(b);
    }
    (0..n).map(|i| top(&mut up, i)).collect()
}

#[derive(Clone, Copy)]
struct Span {
    first: f32,
    last: f32,
    worst: f32,
    /// how far, at the worst frame
    far: f32,
    at: Vec3,
}
impl Span {
    fn add(all: &mut BTreeMap<(usize, usize), Span>, k: (usize, usize), f: f32, far: f32, at: Vec3) {
        let s = all.entry(k).or_insert(Span { first: f, last: f, worst: f, far, at });
        s.last = f;
        if far > s.far { (s.worst, s.far, s.at) = (f, far, at) }
    }
    fn frames(&self) -> String {
        if self.first == self.last { format!("at frame {}", num(self.first)) } else { format!("from frame {} to {}", num(self.first), num(self.last)) }
    }
}
struct Found {
    text: String,
    parts: Vec<String>,
    frame: f32,
    kind: &'static str,
    far: f32,
    at: Vec3,
    fix: Value,
}
struct Seen {
    found: Vec<Found>,
    /// groups of parts too far from everything to belong to it
    separate: usize,
    parts: usize,
    touch: f32,
}

fn check(s: &mut Session, p: CheckParts) -> Result<Value> {
    let names: Vec<String> = match &p.objects {
        Some(n) => s.targets(Some(n))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect::<IndexSet<_>>().into_iter().collect(),
        None => s.doc.objects.keys().cloned().collect(),
    };
    let ignored = |n: &str| p.ignore.as_ref().is_some_and(|l| l.list().iter().any(|p| matches(p, n)));
    let names: Vec<String> = names.into_iter().filter(|n| !ignored(n)).collect();
    let sc = s.doc.scene.clone();
    let (from, to) = match (p.frame_start, p.frame_end) {
        (None, None) if !moves(&s.doc) => (sc.frame_current, sc.frame_current),
        (a, b) => (a.unwrap_or(sc.frame_start as f32), b.unwrap_or(sc.frame_end as f32)),
    };
    if to < from {
        return Err(Error::invalid(format!("\"frame_end\" {} lies before \"frame_start\" {}", num(to), num(from))));
    }
    let every = p.every.unwrap_or(((to - from) / 60.0).ceil().max(1.0));
    if every <= 0.0 {
        return Err(Error::invalid("\"every\" must be above 0"));
    }
    let mut frames: Vec<f32> = (0..=((to - from) / every) as usize).map(|i| from + i as f32 * every).collect();
    if frames.last().is_some_and(|f| to - f > 0.01) { frames.push(to) }

    let mut seen = look(s, &names, &frames, &p)?;
    let mut fixed = vec![];
    if p.fix {
        for _ in 0..4 {
            let todo: Vec<(String, Value)> = seen.found.iter().filter(|f| !f.fix.is_null()).map(|f| (f.text.clone(), f.fix.clone())).collect();
            if todo.is_empty() { break }
            // parents are taken at the first moment, where everything still holds together
            s.doc.scene_mut().frame_current = from;
            for (text, fix) in todo {
                match s.sub(fix["op"].as_str().unwrap_or_default(), fix["params"].clone()) {
                    Ok(_) => fixed.push(text),
                    Err(e) => s.note(format!("{text}: could not be repaired: {e}")),
                }
            }
            s.doc.scene_mut().frame_current = sc.frame_current;
            seen = look(s, &names, &frames, &p)?;
        }
    }
    let list: Vec<Value> = seen.found.iter().take(60).map(|f| {
        let mut v = json!({ "check": f.kind, "text": f.text, "parts": f.parts, "frame": num(f.frame), "metres": num(f.far), "at": xyz(f.at) });
        if !f.fix.is_null() { v["fix"] = f.fix.clone() }
        v
    }).collect();
    let count = |k: &str| seen.found.iter().filter(|f| f.kind == k).count();
    let mut r = json!({ "findings": list, "floating": count("floating"), "loose": count("loose"), "collisions": count("collision"), "parts": seen.parts, "frames": frames.len(), "touch": num(seen.touch) });
    if seen.found.is_empty() {
        r["text"] = json!(if seen.parts < 2 { "there are no two parts to compare" } else { "everything holds together and nothing runs into anything" });
    }
    if seen.found.len() > 60 { s.note(format!("{} more findings are not listed; `objects` looks at fewer parts", seen.found.len() - 60)) }
    if seen.separate > 0 { r["separate_groups"] = json!(seen.separate) }
    if p.fix { r["fixed"] = json!(fixed) }
    if p.picture && !seen.found.is_empty() {
        let pick: Vec<&Found> = seen.found.iter().take(4).collect();
        let pics: Vec<(String, image::RgbaImage)> = pick.iter().map(|f| (format!("{}, frame {}: {}", f.kind, num(f.frame), f.parts.join(" + ")), red(s, f))).collect();
        r["picture"] = json!(store(&sheet(&pics, 2), None, "parts")?);
    }
    Ok(r)
}
/// The parts in question in red, everything else grey.
fn red(s: &mut Session, f: &Found) -> image::RgbaImage {
    let mut d = s.doc.bare();
    d.scene_mut().frame_current = f.frame;
    let paint = |d: &mut Doc, name: &str, c: [f32; 4]| {
        let mut t = NodeTree::principled();
        if let Some(n) = t.main_shader() {
            _ = t.nodes[&n].set_input("Base Color", &json!(c));
            _ = t.nodes[&n].set_input("Roughness", &json!(0.6));
        }
        d.add_material(name, Material { node_tree: t, ..Default::default() })
    };
    let (hot, calm) = (paint(&mut d, "Check Red", [0.9, 0.03, 0.02, 1.0]), paint(&mut d, "Check Grey", [0.3, 0.32, 0.35, 1.0]));
    for n in d.objects.keys().cloned().collect::<Vec<_>>() {
        let Ok(slots) = d.mesh_of(&n).map(|m| m.materials.len()) else { continue };
        let m = if f.parts.contains(&n) { &hot } else { &calm };
        if let Ok(o) = d.object_mut(&n) { o.materials = vec![Some(m.clone()); slots.max(1)] }
    }
    shot(s, &d, &Shot { width: 560, height: 420, samples: 16, focus: f.parts.clone(), from: vec3(-0.7, -1.0, 0.55) })
}
/// Is there any movement in the document?
fn moves(d: &Doc) -> bool {
    !d.actions.is_empty() || d.objects.values().any(|o| o.rigid_body.is_some() || !o.animation.is_empty())
}

fn look(s: &mut Session, names: &[String], frames: &[f32], p: &CheckParts) -> Result<Seen> {
    let mut shapes: HashMap<*const Mesh, (Arc<Mesh>, Arc<Shape>)> = HashMap::new();
    let mut rest: Vec<Option<Part>> = vec![];
    let mut kept: Vec<String> = vec![];
    let (mut touch, mut deep) = (0.0, 0.0);
    // (the place of b seen from a, touching, depth) of pairs, which stays true while they move together
    let mut known: HashMap<(usize, usize), (Affine3A, bool, Option<(f32, Vec3)>)> = HashMap::new();
    let mut held: Vec<(usize, usize)> = vec![];
    let (mut loose, mut hits): (BTreeMap<(usize, usize), Span>, BTreeMap<(usize, usize), Span>) = Default::default();
    let mut found = vec![];
    let mut separate = 0;
    // what rig.mechanism knows about the way of a rod in its cylinder
    let pistons: Vec<(String, Value)> = s.doc.objects.iter().filter_map(|(n, o)| Some((n.clone(), o.props.get("piston")?.clone()))).filter(|(_, v)| ["cylinder", "rod"].iter().any(|k| v[*k].as_str().is_some_and(|n| names.iter().any(|x| x == n)))).collect();
    let mut pushed: BTreeMap<(usize, usize), Span> = BTreeMap::new();
    for (at, f) in frames.iter().enumerate() {
        s.progress(at as f32 / frames.len() as f32 * 0.9, "Looking at the parts")?;
        let e = s.eval_at(*f);
        if at == 0 {
            kept = names.iter().filter(|n| e.objects.get(*n).is_some_and(|o| o.visible && o.mesh.as_ref().is_some_and(|m| m.face_count() > 0))).cloned().collect();
        }
        for (i, (base, v)) in pistons.iter().enumerate() {
            let (Some(a), Some(b)) = (e.objects.get(base), v["tip"].as_str().and_then(|t| e.objects.get(t))) else { continue };
            let (a, b) = (Vec3::from(a.matrix_world.translation), Vec3::from(b.matrix_world.translation));
            let (now, limit) = (a.distance(b), |k: &str| v[k].as_f64().unwrap_or(0.0) as f32);
            if now > limit("longest") * 1.001 { Span::add(&mut pushed, (i, 0), *f, now - limit("longest"), b) }
            if now < limit("shortest") * 0.999 { Span::add(&mut pushed, (i, 1), *f, limit("shortest") - now, b) }
        }
        let meshes: Vec<Option<(Arc<Mesh>, Affine3A)>> = kept.iter().map(|n| { let o = e.objects.get(n).filter(|o| o.visible)?; Some((o.mesh.clone().filter(|m| m.face_count() > 0)?, o.matrix_world)) }).collect();
        let new: Vec<Arc<Mesh>> = meshes.iter().flatten().map(|m| m.0.clone()).filter(|m| !shapes.contains_key(&Arc::as_ptr(m))).map(|m| (Arc::as_ptr(&m), m)).collect::<IndexMap<_, _>>().into_values().collect();
        let made: Vec<Arc<Shape>> = new.par_iter().map(|m| Arc::new(Shape::new(m))).collect();
        // those of the frame before are only needed when they are still in use
        if shapes.len() > 4 * kept.len() + 64 {
            let used: Vec<*const Mesh> = meshes.iter().flatten().map(|m| Arc::as_ptr(&m.0)).collect();
            shapes.retain(|k, _| used.contains(k));
        }
        for (m, shape) in new.into_iter().zip(made) { shapes.insert(Arc::as_ptr(&m), (m, shape)); }
        let parts: Vec<Option<Part>> = meshes.into_iter().map(|m| {
            let (mesh, to_world) = m?;
            let shape = shapes[&Arc::as_ptr(&mesh)].1.clone();
            let scale = to_world.to_scale_rotation_translation().0.abs().min_element().max(1e-9);
            let bounds = mesh.bounds().transformed(&to_world);
            Some(Part { shape, mesh, to_world, bounds, scale })
        }).collect();
        if at == 0 {
            // one huge floor does not make a screw coarse: the middle of the sizes counts
            let whole = parts.iter().flatten().fold(Aabb::EMPTY, |b, p| b.union(&p.bounds)).size().length();
            let mut sizes: Vec<f32> = parts.iter().flatten().map(|p| p.bounds.size().length()).collect();
            sizes.sort_by(f32::total_cmp);
            let usual = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0);
            touch = p.touch.unwrap_or((whole * 5e-4).min(usual * 0.02).clamp(1e-5, 0.01));
            deep = p.depth.unwrap_or(touch * 4.0);
        }
        // ---- pairs whose boxes meet
        let mut order: Vec<usize> = (0..parts.len()).filter(|i| parts[*i].is_some()).collect();
        order.sort_by(|a, b| parts[*a].as_ref().unwrap().bounds.min.x.total_cmp(&parts[*b].as_ref().unwrap().bounds.min.x));
        let near: Vec<(usize, usize)> = (0..order.len()).into_par_iter().flat_map_iter(|k| {
            let (parts, order) = (&parts, &order);
            let i = order[k];
            let b = grown(&parts[i].as_ref().unwrap().bounds, touch);
            order[k + 1..].iter().take_while(move |j| parts[**j].as_ref().unwrap().bounds.min.x <= b.max.x).filter(move |j| parts[**j].as_ref().unwrap().bounds.intersects(&b)).map(move |j| (i.min(*j), i.max(*j)))
        }).collect();
        let at_rest = at == 0;
        let fresh: Vec<((usize, usize), (Affine3A, bool, Option<(f32, Vec3)>))> = near.par_iter().filter_map(|k| {
            let (a, b) = (parts[k.0].as_ref().unwrap(), parts[k.1].as_ref().unwrap());
            let rel = a.to_world.inverse() * b.to_world;
            let same = |x: &Option<Part>, y: &Part| x.as_ref().is_some_and(|x| Arc::ptr_eq(&x.mesh, &y.mesh));
            let rigid = at_rest || same(&rest[k.0], a) && same(&rest[k.1], b);
            if let Some((was, ..)) = known.get(k) && rigid && was.abs_diff_eq(rel, touch * 1e-2) { return None }
            let g = gap(a, b, touch, touch * 0.25);
            let on = g.is_some() || crosses(a, b);
            // how deep it is matters only for what moves
            let d = (!at_rest).then(|| {
                let was = rest[k.0].as_ref().zip(rest[k.1].as_ref()).map_or(0.0, |(a, b)| if a.bounds.intersects(&b.bounds) { depth(a, b).0 } else { 0.0 });
                let now = depth(a, b);
                (now.0 - was, now.1)
            });
            Some((*k, (rel, on, d)))
        }).collect();
        known.extend(fresh);
        let on: Vec<(usize, usize)> = near.iter().filter(|k| known[*k].1).copied().collect();
        let group = groups(parts.len(), on.iter().copied());
        let size = |i: usize| parts[i].as_ref().map_or(0.0, |p| p.bounds.size().length());
        let mut weight: BTreeMap<usize, f32> = BTreeMap::new();
        for i in 0..parts.len() { if parts[i].is_some() { *weight.entry(group[i]).or_default() += size(i) } }
        let main = weight.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|x| *x.0).unwrap_or(0);

        if at == 0 {
            // ---- what hangs in the air from the start
            let whole = parts.iter().flatten().fold(Aabb::EMPTY, |b, p| b.union(&p.bounds)).size().length();
            for g in weight.keys().filter(|g| **g != main) {
                let own: Vec<usize> = (0..parts.len()).filter(|i| group[*i] == *g && parts[*i].is_some()).collect();
                let bounds = own.iter().fold(Aabb::EMPTY, |b, i| b.union(&parts[*i].as_ref().unwrap().bounds));
                if bounds.min.z.abs() < touch * 2.0 { separate += 1; continue } // it stands on the ground
                let reach = bounds.size().length().max(whole * 0.02);
                let mut others: Vec<(f32, usize)> = (0..parts.len()).filter(|j| group[*j] != *g).filter_map(|j| Some((apart(&parts[j].as_ref()?.bounds, &bounds), j))).filter(|x| x.0 <= reach).collect();
                others.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut best: Option<(f32, Vec3, Vec3, usize, usize)> = None;
                for (d, j) in others {
                    if best.is_some_and(|b| d > b.0) { break }
                    for i in &own {
                        let limit = best.map_or(reach, |b| b.0);
                        let (a, b) = (parts[*i].as_ref().unwrap(), parts[j].as_ref().unwrap());
                        if apart(&a.bounds, &b.bounds) > limit { continue }
                        if let Some(x) = gap(a, b, limit, 0.0).filter(|x| best.is_none_or(|b| x.0 < b.0)) { best = Some((x.0, x.1, x.2, *i, j)) }
                    }
                }
                let Some((d, a, b, i, j)) = best else { separate += 1; continue };
                let list: Vec<String> = own.iter().map(|i| kept[*i].clone()).collect();
                let who = if list.len() == 1 { format!("\"{}\" hangs", list[0]) } else { format!("\"{}\" and {} more parts hang", kept[i], list.len() - 1) };
                // a hair into it, so that they really meet
                let to = (b - a) * (1.0 + touch * 0.5 / d.max(1e-9));
                found.push(Found { text: format!("{who} free, {} from \"{}\"", cm(d), kept[j]), frame: *f, kind: "floating", far: d, at: a, fix: json!({ "op": "object.transform", "params": { "objects": list, "move": to.to_array(), "space": "world" } }), parts: std::iter::once(kept[j].clone()).chain(list).collect() });
            }
            held = on;
            rest = parts;
            continue;
        }
        // ---- what held at the start and no longer does
        for (i, j) in held.iter().filter(|(i, j)| group[*i] != group[*j] && parts[*i].is_some() && parts[*j].is_some()) {
            // the smaller group is the one that comes off
            let (a, b) = if (weight[&group[*i]], group[*j] == main) > (weight[&group[*j]], group[*i] == main) { (*j, *i) } else { (*i, *j) };
            let (x, y) = (parts[a].as_ref().unwrap(), parts[b].as_ref().unwrap());
            let Some((d, at, _)) = gap(x, y, x.bounds.union(&y.bounds).size().length(), touch) else { continue };
            if d > touch * 2.0 { Span::add(&mut loose, (a, b), *f, d, at) }
        }
        for k in &near {
            if let Some((d, at)) = known[k].2.filter(|d| d.0 > deep) { Span::add(&mut hits, *k, *f, d, at) }
        }
    }
    for ((i, short), x) in pushed {
        let [c, r] = ["cylinder", "rod"].map(|k| pistons[i].1[k].as_str().unwrap_or("").to_string());
        let text = if short == 0 { format!("\"{r}\" leaves \"{c}\" {}: {} too far at frame {}; move less, or make both longer", x.frames(), cm(x.far), num(x.worst)) } else { format!("\"{r}\" hits the end of \"{c}\" {}: {} too short at frame {}; move less, or fix its ends farther apart", x.frames(), cm(x.far), num(x.worst)) };
        found.push(Found { text, parts: vec![r, c], frame: x.worst, kind: if short == 0 { "loose" } else { "collision" }, far: x.far, at: x.at, fix: Value::Null });
    }
    // ---- one finding for each part that comes off, for the neighbour it stays closest to
    let mut by: BTreeMap<usize, Vec<(usize, Span)>> = BTreeMap::new();
    for ((a, b), x) in loose { by.entry(a).or_default().push((b, x)) }
    for (a, mut list) in by {
        list.sort_by(|a, b| a.1.far.total_cmp(&b.1.far));
        let (b, x) = list[0];
        // things lift off the ground all the time
        if words(&kept[b]).iter().any(|w| SURFACES.contains(&&**w)) && !words(&kept[a]).iter().any(|w| SURFACES.contains(&&**w)) { continue }
        let still = !animated(&s.doc, &kept[a]) && !s.doc.with_descendants(&kept[a]).contains(&kept[b]);
        let fix = if still { json!({ "op": "object.parent", "params": { "objects": [kept[a]], "parent": kept[b], "keep": true } }) } else { Value::Null };
        found.push(Found { text: format!("\"{}\" comes off \"{}\" {}, {} at frame {}", kept[a], kept[b], x.frames(), cm(x.far), num(x.worst)), parts: vec![kept[a].clone(), kept[b].clone()], frame: x.worst, kind: "loose", far: x.far, at: x.at, fix });
    }
    let mut hits: Vec<_> = hits.into_iter().collect();
    hits.sort_by(|a, b| b.1.far.total_cmp(&a.1.far));
    for ((a, b), x) in hits {
        found.push(Found { text: format!("\"{}\" runs {} deep into \"{}\" {}, worst at {}", kept[a], cm(x.far), kept[b], x.frames(), num(x.worst)), parts: vec![kept[a].clone(), kept[b].clone()], frame: x.worst, kind: "collision", far: x.far, at: x.at, fix: Value::Null });
    }
    Ok(Seen { found, separate, parts: kept.len(), touch })
}
/// Does the object move by itself: keys, constraints, a skeleton?
fn animated(d: &Doc, n: &str) -> bool {
    d.objects.get(n).is_some_and(|o| !o.animation.is_empty() || !o.constraints.is_empty() || o.rigid_body.is_some() || o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Armature { .. })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A post with an arm that turns, a lamp 3 cm beside the arm, and a wall in the way.
    fn crane() -> Session {
        let mut s = Session::with(Doc::empty());
        let mut add = |name: &str, size: [f32; 3], at: [f32; 3]| _ = s.call("object.add", json!({ "type": "cube", "name": name, "size": size, "location": at })).unwrap();
        add("Post", [0.4, 0.4, 2.0], [0.0, 0.0, 1.0]);
        add("Arm", [3.0, 0.2, 0.2], [1.4, 0.0, 2.1]);
        add("Lamp", [0.1, 0.1, 0.1], [2.0, 0.18, 2.1]);
        add("Hook", [0.1, 0.1, 0.3], [2.8, 0.0, 1.85]);
        add("Wall", [0.3, 1.0, 3.0], [0.0, 2.5, 1.5]);
        s.call("object.origin", json!({ "objects": "Arm", "to": [0.0, 0.0, 2.1] })).unwrap();
        s.call("anim.keys", json!({ "object": "Arm", "path": "rotation.z", "keys": [[1, 0], [31, 90]] })).unwrap();
        s.call("scene.set", json!({ "frame_start": 1, "frame_end": 31 })).unwrap();
        s
    }

    #[test]
    fn a_machine_is_watched_while_it_moves() {
        let mut s = crane();
        let r = s.call("scene.check_parts", json!({ "picture": false })).unwrap().result;
        let text = |k: &str| r["findings"].as_array().unwrap().iter().filter(|f| f["check"] == k).map(|f| f["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(text("floating").len() == 1 && text("floating")[0].contains("\"Lamp\" hangs free, 3.0 cm from \"Arm\""), "{r}");
        assert!(text("loose").len() == 1 && text("loose")[0].starts_with("\"Hook\" comes off \"Arm\" from frame 5"), "{r}");
        assert!(text("collision").len() == 2 && text("collision")[1].contains("\"Lamp\"") && text("collision")[0].contains("\"Arm\"") && text("collision")[0].contains("\"Wall\""), "{:?}", text("collision"));
        let hit = r["findings"].as_array().unwrap().iter().find(|f| f["check"] == "collision").unwrap();
        assert!(hit["frame"].as_f64().unwrap() > 24.0 && hit["metres"].as_f64().unwrap() > 0.09, "{hit}");
        assert_eq!(r["separate_groups"], 1, "the wall stands for itself: {r}");
    }

    #[test]
    fn gaps_close_and_loose_parts_hang_on() {
        let mut s = crane();
        let frame = s.doc.scene.frame_current;
        let r = s.call("scene.check_parts", json!({ "fix": true, "picture": false })).unwrap().result;
        assert!(r["floating"] == 0 && r["loose"] == 0, "{r}");
        assert_eq!(r["collisions"], 3, "what hangs on the arm now goes into the wall with it: {r}");
        assert!(s.doc.objects["Hook"].parent.as_deref() == Some("Arm") && s.doc.objects["Lamp"].parent.as_deref() == Some("Arm"));
        assert_eq!(s.doc.scene.frame_current, frame);
        // the lamp went straight to the arm
        let at = s.eval_at(1.0).objects["Lamp"].matrix_world.translation;
        assert!((at.y - 0.15).abs() < 0.002 && (at.x - 2.0).abs() < 1e-3, "{at}");
    }
}
