//! `sim.shatter`: things break into pieces that fit, and physics takes them from there.

use super::{check_parts, num, xyz};
use crate::{pictures, *};
use genga_core::*;
use genga_geo::{boolean::boolean, bvh::MeshBvh, edit::{gradient_noise, loose_parts}};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("sim.shatter", shatter);
}

/// Break things into pieces that fit together exactly, and let physics scatter them: `{"objects": "Vase", "hit_by": "Floor"}` breaks it in the moment it lands, `{"objects": "Wall", "hit_by": "Ball", "pattern": "impact"}` where the ball strikes, `{"objects": "Rock", "frame": 20, "force": 6}` blows it up at frame 20. Answers with pictures of the way it goes.
///
/// Until then the whole thing moves as before, by keys or by physics, and the pieces take over its speed. Every piece is an object in the collection "<name> Pieces". `{"physics": false}` only cuts. Needs closed solids: give a window pane a thickness first (mesh.extrude, or the SOLIDIFY modifier).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Shatter {
    /// default: the selection
    objects: Option<Names>,
    /// for each object, 2 to 400
    #[serde(default = "two_dozen")]
    pieces: u32,
    #[serde(default)]
    pattern: Pattern,
    /// the object that breaks it, in the moment they touch. It also says where
    hit_by: Option<String>,
    /// when it breaks; default: when `hit_by` touches it, else the first frame of the scene
    frame: Option<f32>,
    /// where it is hit, in the world: smaller pieces there, and `force` pushes away from it
    at: Option<[f32; 3]>,
    /// speed in m/s that the pieces get away from `at` (or from the middle); 0 = they only fall
    force: Option<f32>,
    /// what it is made of, for weight and bounce: stone, glass, wood, brick, ceramic, ice, concrete ...
    material: Option<String>,
    /// material or colour of the broken sides; default: as outside
    inside: Option<String>,
    /// 0..1: how uneven the broken sides are; default 0.5, for glass 0
    rough: Option<f32>,
    /// false: only cut, no physics
    #[serde(default = "yes")]
    physics: bool,
    #[serde(default)]
    seed: u64,
    /// false: no pictures
    #[serde(default = "yes")]
    picture: bool,
}
fn two_dozen() -> u32 {
    24
}
fn yes() -> bool {
    true
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Pattern {
    /// pieces of about the same size: stone, ceramic
    #[default]
    Even,
    /// small at the place where it is hit, large far away: glass, walls
    Impact,
    /// long pieces along the longest side: wood
    Splinters,
    /// slabs across the longest side: columns, chocolate
    Slices,
}

fn shatter(s: &mut Session, p: Shatter) -> Result<Value> {
    if !(2..=400).contains(&p.pieces) { return Err(Error::invalid(format!("\"pieces\" is {}; 2 to 400 are possible", p.pieces))) }
    let stuff = match &p.material { Some(m) => Some(super::sim::stuff(m)?), None => None };
    let rough = p.rough.unwrap_or(if p.material.as_deref() == Some("glass") { 0.0 } else { 0.5 }).clamp(0.0, 1.0);
    let list: Vec<String> = s.targets(p.objects.as_ref())?;
    let list: Vec<String> = list.into_iter().filter(|n| s.doc.objects.get(n).is_some_and(|o| !matches!(o.data, ObjectData::Camera(_) | ObjectData::Light(_) | ObjectData::Empty))).collect();
    if list.is_empty() { return Err(Error::invalid("nothing to break: pass \"objects\"")) }
    if list.len() * p.pieces as usize > 1500 { return Err(Error::invalid(format!("{} objects with {} pieces each are too many for physics; 1500 pieces in all at most", list.len(), p.pieces))) }
    if let Some(h) = &p.hit_by { s.doc.object(h)?; if list.contains(h) { return Err(Error::invalid(format!("\"{h}\" cannot break itself"))) } }
    let inside = match &p.inside {
        None => None,
        Some(m) if s.doc.materials.contains_key(m) => Some(m.clone()),
        Some(c) => {
            let c = color::parse_color(&json!(c)).map_err(|_| Error::invalid(format!("\"inside\" is \"{c}\", which is neither a material of the document nor a colour")))?;
            s.sub("material.add", json!({ "name": "Broken", "color": c, "roughness": 0.9 }))?["name"].as_str().map(String::from)
        }
    };
    let (first, last) = (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32);
    let mut out = vec![];
    let mut shown: Vec<String> = vec![];
    let mut centres = std::collections::HashMap::new();
    let mut moment = first;
    for (k, name) in list.iter().enumerate() {
        s.progress(k as f32 / list.len() as f32 * 0.7, "breaking")?;
        // ---- when and where
        let mut at = p.at.map(Vec3::from);
        let frame = match (p.frame, &p.hit_by) {
            (Some(f), h) => {
                if !(first..=last).contains(&f) { return Err(Error::invalid(format!("frame {f} lies outside of the scene, {first} to {last}"))) }
                if let (Some(h), None) = (h, at) { let e = s.eval_at(f); at = check_parts::between(&e, name, h, f32::INFINITY).map(|g| g.1); }
                f
            }
            (None, Some(h)) => {
                let mut found = None;
                let mut f = first;
                // the two frames before: fast things are never seen touching, they bounce between two frames
                let mut was: [Option<(f32, Vec3)>; 2] = [None; 2];
                while f <= last {
                    let e = s.eval_at(f);
                    let size = e.objects.get(name).map_or(1.0, |o| o.mesh.as_ref().map_or(1.0, |m| m.bounds().transformed(&o.matrix_world).size().length()));
                    let now = check_parts::between(&e, name, h, size * 3.0);
                    if let Some(g) = now.filter(|g| g.0 < size * 0.01) { found = Some((f, g.1)); break }
                    if let [Some(a), Some(b)] = was && b.0 - (a.0 - b.0) <= 0.0 { found = Some((f - 1.0, b.1)); break }
                    was = [was[1], now];
                    f += 1.0;
                }
                let (f, place) = found.ok_or_else(|| Error::invalid(format!("\"{h}\" does not touch \"{name}\" between frame {first} and {last}; move it, or say when with \"frame\"")))?;
                if f == first && p.physics { s.note(format!("\"{h}\" touches \"{name}\" from the first frame on")) }
                at = at.or(Some(place));
                f
            }
            _ => first,
        };
        moment = if k == 0 { frame } else { moment.min(frame) };
        // ---- what it looks like then, in the world
        let e = s.eval_at(frame);
        let o = e.objects.get(name).ok_or_else(|| Error::not_found("object", name, e.objects.keys().map(|k| &**k)))?;
        let mesh = o.mesh.clone().filter(|m| m.face_count() > 0).ok_or_else(|| Error::invalid(format!("\"{name}\" has no surface to break")))?;
        let to_world = o.matrix_world;
        let before = (frame > first).then(|| s.eval_at(frame - 1.0).objects.get(name).map(|o| o.matrix_world)).flatten();
        let own = s.doc.objects[name].materials.clone();
        let mut whole = (*mesh).clone();
        whole.positions = whole.positions.iter().map(|p| to_world.transform_point3(*p)).collect();
        if to_world.matrix3.determinant() < 0.0 { { let all: Vec<u32> = (0..whole.face_count() as u32).collect(); whole = genga_geo::edit::flip(&whole, &all) } }
        (whole.levels, whole.primitive) = Default::default();
        whole.shape_keys = Default::default();
        for (i, m) in own.iter().enumerate() { if let Some(m) = m { if whole.materials.len() <= i { whole.materials.resize(i + 1, None) } whole.materials[i] = Some(m.clone()); } }
        let volume = volume(&whole);
        let b = whole.bounds();
        if volume.abs() < 1e-6 * b.size().length().powi(3) { return Err(Error::invalid(format!("\"{name}\" is a surface without inside; give it a thickness: modifier.add {{\"object\": \"{name}\", \"type\": \"SOLIDIFY\", \"settings\": {{\"thickness\": 0.02}}}}"))) }

        // ---- cut
        let cells = cells(&whole, &p, at, rough, p.seed ^ k as u64);
        let parts: Vec<Result<Vec<Mesh>>> = cells.par_iter().map(|c| Ok(loose_parts(&boolean(&whole, &[(c, Affine3A::IDENTITY)], BooleanOp::Intersect)?))).collect();
        let mut pieces = vec![];
        for c in parts { pieces.extend(c?) }
        let usual = volume.abs() / pieces.len().max(1) as f32;
        pieces.retain(|m| m.face_count() >= 4 && self::volume(m).abs() > usual * 1e-3);
        if pieces.len() < 2 { return Err(Error::invalid(format!("\"{name}\" stayed in one piece; is it a closed solid? mesh.repair closes holes"))) }

        // ---- new objects
        let (speed, spin) = match before { Some(m) => carried(&m, &to_world, s.doc.scene.fps), None => (Vec3::ZERO, Vec3::ZERO) };
        let middle = to_world.transform_point3(mesh.bounds().center());
        // the pieces keep the coordinates of the whole thing, or the patterns in its material (bricks, wood)
        // would jump in the moment it breaks
        let (size, turned, origin) = to_world.to_scale_rotation_translation();
        let (size, turned, origin) = if to_world.matrix3.determinant() > 0.0 && Affine3A::from_scale_rotation_translation(size, turned, origin).abs_diff_eq(to_world, 1e-4) { (size, turned.normalize(), origin) } else { (Vec3::ONE, Quat::IDENTITY, middle) };
        let to_own = Affine3A::from_scale_rotation_translation(size, turned, origin).inverse();
        let from = at.unwrap_or(middle);
        let push = p.force.unwrap_or(0.0);
        let reach = b.size().length().max(1e-6) * 0.35;
        let old = s.doc.object(name)?.clone();
        let density = match stuff { Some(x) => x.1, None => old.rigid_body.as_ref().map_or(2000.0, |r| (r.mass / volume.abs().max(1e-9)).clamp(1.0, 20000.0)) };
        let group = s.sub("collection.add", json!({ "name": format!("{name} Pieces") }))?["name"].as_str().map_or_else(|| format!("{name} Pieces"), String::from);
        let waits = p.physics && frame > first;
        let action = waits.then(|| { let a = switch(&["rigid_body.enabled"], first, frame, [0.0, 1.0], &["hide_render", "hide_viewport"]); s.doc.add_action(&format!("{name} Breaks"), a) });
        let mut r = Rng::new(p.seed ^ 0x5eed);
        let mut names = vec![];
        for (i, mut m) in pieces.into_iter().enumerate() {
            let v = self::volume(&m).abs();
            let c = centre(&m);
            m.positions = m.positions.iter().map(|q| to_own.transform_point3(*q)).collect();
            // broken edges are sharp, whatever the outside is like
            let broken: Vec<u32> = m.materials.iter().enumerate().filter(|(_, x)| x.as_deref() == Some(INSIDE)).map(|(i, _)| i as u32).collect();
            let new: Vec<bool> = (0..m.face_count()).map(|f| broken.contains(&m.material_of(f))).collect();
            m.face_smooth = (0..m.face_count()).map(|f| (!new[f] && m.is_smooth(f)) as u8).collect();
            let sharp: Vec<u8> = { let t = genga_geo::topo::Topo::new(&m); (0..m.edge_count() as u32).map(|e| { let (mut a, mut b) = (false, false); t.edge_faces(e).for_each(|f| if new[f as usize] { a = true } else { b = true }); (a && b) as u8 | m.edge_sharp.get(e as usize).copied().unwrap_or(0) }).collect() };
            m.edge_sharp = sharp.into();
            let outside = m.materials.iter().flatten().find(|x| *x != INSIDE).cloned().or_else(|| whole.materials.iter().flatten().next().cloned());
            for x in &mut m.materials { if x.as_deref() == Some(INSIDE) { *x = inside.clone().or_else(|| outside.clone()) } }
            let n = unique_name(&format!("{name} Piece {:03}", i + 1), |n| s.doc.objects.contains_key(n));
            let data = s.doc.add_mesh(&n, m);
            let mut o = Object { data: ObjectData::Mesh(data), location: origin, scale: size, ..Default::default() };
            o.set_rotation(turned);
            if p.physics {
                let away = c - from;
                let d = away.length();
                let dir = if d > 1e-6 { away / d } else { Vec3::Z };
                let v0 = speed + spin.cross(c - middle) + dir * push / (1.0 + (d / reach).powi(2));
                let turn = spin + r.unit_vec3() * push * 0.8;
                let (friction, bounce) = stuff.map_or((0.6, 0.1), |x| (x.2, x.3));
                o.rigid_body = Some(RigidBody { mass: (v * density).clamp(1e-4, 1e7), friction, restitution: bounce, enabled: !waits, initial_velocity: v0, initial_angular_velocity: turn, ..Default::default() });
                o.animation.action = action.clone();
            }
            let n = s.doc.add_object(&n, o);
            s.doc.collection_mut(&group)?.objects.push(n.clone());
            centres.insert(n.clone(), c);
            names.push(n);
        }
        // ---- the whole thing goes when the pieces come
        if waits {
            let gone = switch(&["hide_render", "hide_viewport"], first, frame, [0.0, 1.0], if old.rigid_body.is_some() { &["rigid_body.enabled"] } else { &[] });
            let d = &mut s.doc;
            match d.objects[name].animation.action.clone() {
                // keys of its own stay
                Some(a) if d.actions.get(&a).is_some() => { let users = d.objects.values().filter(|o| o.animation.action.as_ref() == Some(&a)).count(); let a = if users > 1 { let c = (*d.actions[&a]).clone(); let n = d.add_action(&a, c); d.object_mut(name)?.animation.action = Some(n.clone()); n } else { a }; let x = d.action_mut(&a)?; x.fcurves.retain(|c| !gone.fcurves.iter().any(|g| g.data_path == c.data_path)); x.fcurves.extend(gone.fcurves); }
                _ => { let a = d.add_action(&format!("{name} Gone"), gone); d.object_mut(name)?.animation.action = Some(a); }
            }
        } else {
            let o = s.doc.object_mut(name)?;
            (o.hide_render, o.hide_viewport, o.rigid_body) = (true, true, None);
        }
        shown.push(name.clone());
        shown.extend(names.iter().cloned());
        out.push(json!({ "object": name, "pieces": names.len(), "collection": group, "frame": num(frame), "at": at.map(xyz), "first": names[0], "last": names[names.len() - 1] }));
    }
    s.doc.selection.objects = shown.iter().filter(|n| !list.contains(n)).cloned().collect();

    // ---- something must be there to fall on, and what hits must be solid
    if p.physics {
        if let Some(h) = &p.hit_by { if s.doc.objects[h].rigid_body.is_none() { s.sub("rigidbody.add", json!({ "objects": h, "type": "passive" }))?; s.note(format!("\"{h}\" is solid now (a passive rigid body), so that the pieces feel it")) } }
        if !s.doc.objects.values().any(|o| o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Passive)) {
            let floor = s.doc.objects.keys().find(|n| { let n = n.to_lowercase(); ["floor", "ground", "terrain", "table", "street"].iter().any(|w| n.contains(w)) }).cloned();
            match floor {
                Some(f) => { s.sub("rigidbody.add", json!({ "objects": f, "type": "passive" }))?; s.note(format!("\"{f}\" catches the pieces now (a passive rigid body)")) }
                None => s.note("nothing catches the pieces: they fall for ever. Make the floor solid with rigidbody.add {\"objects\": \"Floor\", \"type\": \"passive\"}"),
            }
        }
        if p.hit_by.is_none() && p.force.is_none() { s.note("nothing pushes the pieces, so what stands on the ground may simply keep standing; give \"force\" or \"hit_by\"") }
    }
    let mut r = json!({ "broken": out });
    if p.picture {
        let seconds = |t: f32| (moment + t * s.doc.scene.fps).round().min(last);
        let mut frames = if p.physics { vec![(moment - 1.0).max(first), seconds(0.12), seconds(0.5), seconds(1.5)] } else { vec![moment] };
        frames.dedup();
        let mut focus = shown.clone();
        focus.extend(p.hit_by.iter().filter(|h| { let b = s.bounds(h).map_or(0.0, |b| b.size().length()); let w = s.bounds(&shown[1]).map_or(1.0, |b| b.size().length()); b < w * 12.0 }).cloned());
        let mut pics = vec![];
        for (i, f) in frames.iter().enumerate() {
            s.progress(0.7 + 0.3 * i as f32 / frames.len() as f32, "pictures")?;
            let mut d = s.doc.clone();
            d.scene_mut().frame_current = *f;
            if !p.physics {
                // pulled apart a little, or nobody sees the cuts
                let (names, c) = (&shown[1..], s.bounds(&shown[0]).map(|b| b.center()).unwrap_or_default());
                for n in names { if let Ok(o) = d.object_mut(n) { o.location += (centres[n] - c) * 0.25; } }
            }
            pics.push((format!("FRAME {f}"), pictures::shot(s, &d, &pictures::Shot { focus: focus.clone(), width: 400, height: 400, samples: 16, ..Default::default() })));
        }
        r["picture"] = json!(pictures::store(&pictures::sheet(&pics, 2), None, "shatter")?);
    }
    Ok(r)
}
/// Name of the broken sides until they get their material.
const INSIDE: &str = "\u{1}inside";

/// Keys that turn things on or off at a frame: `to` for `paths`, the opposite for `other`.
fn switch(paths: &[&str], first: f32, at: f32, to: [f32; 2], other: &[&str]) -> Action {
    let key = |f: f32, v: f32| Keyframe { interpolation: Interpolation::Constant, ..Keyframe::new(f, v) };
    let line = |p: &str, a: f32, b: f32| FCurve { data_path: p.into(), keyframes: vec![key(first, a), key(at, b)], ..Default::default() };
    Action { fcurves: paths.iter().map(|p| line(p, to[0], to[1])).chain(other.iter().map(|p| line(p, 1.0 - to[0], 1.0 - to[1]))).collect() }
}
/// Speed and spin of something that went from one place to another in one frame.
fn carried(a: &Affine3A, b: &Affine3A, fps: f32) -> (Vec3, Vec3) {
    let (_, ra, ta) = a.to_scale_rotation_translation();
    let (_, rb, tb) = b.to_scale_rotation_translation();
    let (axis, angle) = (rb * ra.conjugate()).normalize().to_axis_angle();
    let angle = if angle > std::f32::consts::PI { angle - std::f32::consts::TAU } else { angle };
    ((tb - ta) * fps, axis * angle * fps)
}
fn volume(m: &Mesh) -> f32 {
    let (t, _) = m.triangulate();
    let c = m.bounds().center();
    let p = |c0: u32| m.positions[m.corner_verts[c0 as usize] as usize] - c;
    t.iter().map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2])))).sum::<f32>() / 6.0
}
fn centre(m: &Mesh) -> Vec3 {
    let (t, _) = m.triangulate();
    let o = m.bounds().center();
    let p = |c0: u32| m.positions[m.corner_verts[c0 as usize] as usize] - o;
    let (mut sum, mut all) = (Vec3::ZERO, 0.0);
    for t in &t { let (a, b, c) = (p(t[0]), p(t[1]), p(t[2])); let v = a.dot(b.cross(c)); sum += (a + b + c) * v; all += v * 4.0; }
    if all.abs() > 1e-20 && (sum / all).is_finite() { o + sum / all } else { o }
}

/// The room of each piece: everything that is closer to its point than to the others'.
fn cells(m: &Mesh, p: &Shatter, at: Option<Vec3>, rough: f32, seed: u64) -> Vec<Mesh> {
    let b = m.bounds();
    let size = b.size();
    let long = (0..3).max_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap();
    // distances are measured in a squeezed room, so that pieces come out long or flat
    let squeeze = match p.pattern {
        Pattern::Splinters => { let mut v = Vec3::ONE; v[long] = (size.element_sum() - size[long]) / 2.0 / size[long] * 0.9; v }
        Pattern::Slices => { let mut v = Vec3::splat(0.02); v[long] = 1.0; v }
        _ => Vec3::ONE,
    };
    let inside = MeshBvh::new(m);
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x51a7);
    let want = p.pieces as usize;
    let hit = at.unwrap_or(b.center()) * squeeze;
    let reach = (size * squeeze).length();
    let mut points: Vec<Vec3> = vec![];
    let mut tries = 0;
    while points.len() < want && tries < want * 400 {
        // the best of a few: not too close to the others
        let mut best: Option<(f32, Vec3)> = None;
        for _ in 0..if p.pattern == Pattern::Impact { 3 } else { 8 } {
            tries += 1;
            let q = vec3(r.range(b.min.x, b.max.x), r.range(b.min.y, b.max.y), r.range(b.min.z, b.max.z));
            if tries < want * 200 && !inside.contains(q) { continue }
            let q = q * squeeze;
            if p.pattern == Pattern::Impact {
                let far = q.distance(hit) / reach;
                if r.f32() > (-far * 7.0).exp() + 0.02 { continue }
            }
            let d = points.iter().map(|o| o.distance_squared(q)).fold(f32::MAX, f32::min);
            if best.is_none_or(|b| d > b.0) { best = Some((d, q)) }
        }
        if let Some((d, q)) = best { if d > 0.0 { points.push(q) } }
    }
    let grow = size.max_element() * 0.05 + 1e-4;
    let (lo, hi) = ((b.min - grow) * squeeze, (b.max + grow) * squeeze);
    // about as wide as a piece
    let wide = (size.x * size.y * size.z / want as f32).cbrt().min(size.min_element() * 2.0);
    let noise = |q: Vec3| -> Vec3 {
        let f = 2.2 / wide;
        let n = |o: f32| gradient_noise(q * f + Vec3::splat(o), 1) + 0.5 * gradient_noise(q * f * 2.3 + Vec3::splat(o + 9.0), 1);
        vec3(n(3.1 + seed as f32 % 97.0), n(41.7), n(83.3)) * wide * 0.13 * rough
    };
    (0..points.len()).into_par_iter().map(|i| {
        let mut c = Convex::new(lo, hi);
        let mut order: Vec<usize> = (0..points.len()).filter(|j| *j != i).collect();
        order.sort_by(|a, b| points[*a].distance_squared(points[i]).total_cmp(&points[*b].distance_squared(points[i])));
        for j in order {
            let way = points[j] - points[i];
            // farther ones cannot reach it any more
            if way.length() * 0.5 > c.reach(points[i]) { break }
            c.cut((points[i] + points[j]) * 0.5, way.normalize());
        }
        let back = Vec3::ONE / squeeze;
        let mut m = c.mesh(back);
        if rough > 0.0 && p.pattern != Pattern::Slices {
            m = genga_geo::edit::triangulate(&m, &(0..m.face_count() as u32).collect::<Vec<_>>(), genga_geo::edit::QuadCut::Best).mesh;
            for _ in 0..5 {
                let long: f32 = m.edges.iter().map(|e| m.positions[e[0] as usize].distance(m.positions[e[1] as usize])).fold(0.0, f32::max);
                if long < wide * 0.4 || m.face_count() > 6000 { break }
                m = genga_geo::edit::subdivide(&m, &(0..m.edge_count() as u32).collect::<Vec<_>>(), &genga_geo::edit::Subdivide { cuts: 1, ..Default::default() }).mesh;
            }
            m.positions = m.positions.iter().map(|q| *q + noise(*q)).collect();
        }
        m.materials = vec![Some(INSIDE.into())];
        m
    }).collect()
}
/// A solid without dents, as polygons.
struct Convex(Vec<Vec<Vec3>>);
impl Convex {
    fn new(a: Vec3, b: Vec3) -> Convex {
        let p = |x: u8, y: u8, z: u8| vec3(if x == 0 { a.x } else { b.x }, if y == 0 { a.y } else { b.y }, if z == 0 { a.z } else { b.z });
        Convex([[(0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 0, 0)], [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)], [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)], [(0, 1, 0), (0, 1, 1), (1, 1, 1), (1, 1, 0)], [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)], [(1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)]].iter().map(|f| f.iter().map(|q| p(q.0, q.1, q.2)).collect()).collect())
    }
    fn reach(&self, from: Vec3) -> f32 {
        self.0.iter().flatten().map(|p| p.distance(from)).fold(0.0, f32::max)
    }
    /// Keep what lies behind the plane, and close it.
    fn cut(&mut self, at: Vec3, n: Vec3) {
        let side = |p: &Vec3| (*p - at).dot(n);
        if self.0.iter().flatten().all(|p| side(p) <= 0.0) { return }
        let mut rim: Vec<Vec3> = vec![];
        for f in &mut self.0 {
            let mut new = vec![];
            for i in 0..f.len() {
                let (a, b) = (f[i], f[(i + 1) % f.len()]);
                let (x, y) = (side(&a), side(&b));
                if x <= 0.0 { new.push(a) }
                if (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0) { let q = a + (b - a) * (x / (x - y)); new.push(q); rim.push(q) }
                if x == 0.0 { rim.push(a) }
            }
            *f = if new.len() >= 3 { new } else { vec![] };
        }
        self.0.retain(|f| f.len() >= 3);
        if rim.len() < 3 { return }
        let c = rim.iter().sum::<Vec3>() / rim.len() as f32;
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        rim.sort_by(|a, b| { let t = |p: &Vec3| (*p - c).dot(v).atan2((*p - c).dot(u)); t(a).total_cmp(&t(b)) });
        self.0.push(rim);
    }
    fn mesh(&self, scale: Vec3) -> Mesh {
        let size = self.0.iter().flatten().fold(Aabb::EMPTY, |mut b, p| { b.add(*p); b }).size().length();
        let eps = (size * 1e-5).max(1e-12);
        let mut pos: Vec<Vec3> = vec![];
        let mut faces: Vec<Vec<u32>> = vec![];
        for f in &self.0 {
            let mut g: Vec<u32> = vec![];
            for p in f {
                let i = pos.iter().position(|q| q.distance_squared(*p) < eps * eps).unwrap_or_else(|| { pos.push(*p); pos.len() - 1 }) as u32;
                if g.last() != Some(&i) { g.push(i) }
            }
            if g.len() > 1 && g[0] == g[g.len() - 1] { g.pop(); }
            if g.len() >= 3 { faces.push(g) }
        }
        Mesh::from_polygons(pos.iter().map(|p| *p * scale).collect(), &faces, &[]).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Session {
        let mut s = Session::with(Doc::empty());
        s.call("object.add", json!({"type": "plane", "name": "Floor", "size": 20})).unwrap();
        s.call("rigidbody.add", json!({"objects": "Floor", "type": "passive"})).unwrap();
        s.call("scene.set", json!({"frame_start": 1, "frame_end": 60})).unwrap();
        s
    }
    fn solid(s: &Session, n: &str) -> f32 {
        let m = s.doc.mesh_of(n).unwrap();
        m.validate().unwrap();
        let t = genga_geo::topo::Topo::new(m);
        assert!((0..m.edge_count() as u32).all(|e| t.edge_valence(e) == 2), "{n} is open");
        volume(m)
    }
    #[test]
    fn pieces_fill_the_whole() {
        for (pattern, what) in [("even", "cube"), ("impact", "torus"), ("splinters", "cylinder"), ("slices", "cube")] {
            let mut s = scene();
            s.call("object.add", json!({"type": what, "name": "Thing", "location": [0, 0, 2]})).unwrap();
            let whole = volume(s.doc.mesh_of("Thing").unwrap());
            let r = s.call("sim.shatter", json!({"objects": "Thing", "pieces": 12, "pattern": pattern, "physics": false, "picture": false})).unwrap().result;
            let names: Vec<String> = s.doc.objects.keys().filter(|n| n.contains("Piece")).cloned().collect();
            assert!(names.len() >= 10, "{pattern}: {r}");
            let sum: f32 = names.iter().map(|n| solid(&s, n)).sum();
            assert!((sum / whole - 1.0).abs() < 0.01, "{pattern}: {sum} of {whole}");
        }
    }
    /// Bricks and wood grain follow the coordinates of an object: they must not jump when it breaks.
    #[test]
    fn pieces_keep_the_coordinates_of_the_whole() {
        let mut s = scene();
        s.call("object.add", json!({"type": "cube", "name": "Wall", "size": [4, 0.3, 3], "location": [1, 2, 1.5], "rotation": [0, 0, 30]})).unwrap();
        s.call("object.transform", json!({"objects": "Wall", "scale": [1, 1, 1.5]})).unwrap();
        let wall = s.eval_at(1.0).objects["Wall"].matrix_world;
        let room = s.doc.mesh_of("Wall").unwrap().bounds();
        s.call("sim.shatter", json!({"objects": "Wall", "pieces": 12, "physics": false, "picture": false})).unwrap();
        let e = s.eval_at(1.0);
        let pieces: Vec<_> = e.objects.iter().filter(|(n, _)| n.contains("Piece")).collect();
        assert!(pieces.len() >= 10);
        for (n, o) in pieces {
            assert!(o.matrix_world.abs_diff_eq(wall, 1e-4), "{n}: {:?}", o.matrix_world);
            let b = s.doc.mesh_of(n).unwrap().bounds();
            assert!(b.min.cmpge(room.min - 1e-3).all() && b.max.cmple(room.max + 1e-3).all(), "{n}: {b:?}");
        }
    }
    #[test]
    fn a_falling_vase_breaks_when_it_lands() {
        let mut s = scene();
        s.call("object.add", json!({"type": "sphere", "name": "Vase", "size": 0.6, "location": [0, 0, 2]})).unwrap();
        s.call("rigidbody.add", json!({"objects": "Vase", "material": "ceramic"})).unwrap();
        let r = s.call("sim.shatter", json!({"objects": "Vase", "hit_by": "Floor", "pieces": 10, "force": 1.5, "material": "ceramic", "picture": false})).unwrap().result;
        let f = r["broken"][0]["frame"].as_f64().unwrap() as f32;
        // 1.7 m take 0.59 s
        assert!((f - 1.0 - 0.59 * s.doc.scene.fps).abs() < 2.5, "{r}");
        let e = s.eval_at(f - 1.0);
        assert!(e.objects["Vase"].visible && !e.objects["Vase Piece 001"].visible);
        let at = e.objects["Vase"].matrix_world.translation.z;
        assert!(at < 0.7, "{at}");
        let e = s.eval_at(60.0);
        assert!(!e.objects["Vase"].visible && e.objects["Vase Piece 001"].visible);
        let places: Vec<Vec3> = e.objects.iter().filter(|(n, _)| n.contains("Piece")).map(|(_, o)| o.matrix_world.transform_point3(o.mesh.as_ref().unwrap().bounds().center())).collect();
        assert!(places.iter().all(|p| p.z > 0.0 && p.z < 0.5), "{places:?}");
        assert!(places.iter().map(|p| p.truncate().length()).fold(0.0, f32::max) > 0.35, "they lie around: {places:?}");
    }
    #[test]
    fn what_cannot_break_says_why() {
        let mut s = scene();
        s.call("object.add", json!({"type": "cube", "name": "Box", "location": [0, 0, 1]})).unwrap();
        s.call("object.add", json!({"type": "cube", "name": "Far", "location": [9, 0, 5]})).unwrap();
        let e = s.call("sim.shatter", json!({"objects": "Floor", "picture": false})).unwrap_err().to_string();
        assert!(e.contains("SOLIDIFY"), "{e}");
        let e = s.call("sim.shatter", json!({"objects": "Box", "hit_by": "Far", "picture": false})).unwrap_err().to_string();
        assert!(e.contains("does not touch"), "{e}");
    }
}
