//! Ready-made movement: shake, turntable, along a path; copying, mirroring and baking animation.

use super::{body::Body, channel::*, keys::*, sides::*};
use crate::*;
use genga_core::*;
use genga_eval::Skeleton;
use schemars::JsonSchema;
use serde::Deserialize;

/// Handheld shake or any other restless movement: smooth noise on top of the keys, the same every time for the same `seed`. For a camera, `{"objects": "Camera"}` alone gives a natural handheld look.
///
/// `strength` is the largest deviation: metres for location, degrees for rotation. `speed` is wobbles per second. With
/// `frame_start` and `frame_end` the shake is limited in time and fades out (an impact, an explosion): it is then written as one key per frame. `strength` 0 removes the noise.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Noise {
    objects: Option<Names>,
    /// default: location and rotation
    path: Option<Paths>,
    strength: Option<f32>,
    speed: Option<f32>,
    #[serde(default)]
    seed: u64,
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    /// with a frame range: fade out towards its end
    #[serde(default = "yes")]
    fade: bool,
    kind: Option<String>,
    name: Option<String>,
}
pub(super) fn noise(s: &mut Session, p: Noise) -> Result<Value> {
    let who = owners(s, p.objects.as_ref(), p.kind.as_deref(), p.name.as_deref())?;
    let paths = p.path.clone().unwrap_or(Paths::Many(vec!["location".into(), "rotation".into()]));
    let limited = p.frame_start.is_some() || p.frame_end.is_some();
    let speed = p.speed.unwrap_or(if limited { 12.0 } else { 1.0 });
    if !(speed > 0.0 && speed < 1000.0) || p.strength.is_some_and(|s| !(0.0..1e6).contains(&s)) {
        return Err(Error::invalid("`speed` (wobbles per second) has to be above 0 and `strength` 0 or more"));
    }
    let scale = (s.doc.scene.fps / speed).max(0.01);
    let mut done = vec![];
    for (k, path) in paths.list().iter().enumerate() {
        for c in channels(s, &who, path)? {
            let turns = matches!(c.unit, Unit::Turn(_));
            let strength = p.strength.unwrap_or(match c.unit {
                Unit::Degrees | Unit::Turn(_) => if limited { 1.5 } else { 0.5 },
                _ => if limited { 0.08 } else { 0.02 },
            });
            // a small turn of a quaternion is half as large in its numbers
            let inner = match c.unit { Unit::Degrees => strength.to_radians(), Unit::Turn(_) => strength.to_radians() * 0.5, _ => strength };
            let now = c.stored(&s.doc)?;
            let parts: Vec<u32> = c.components(now.len()).into_iter().filter(|i| !(turns && *i == 0)).collect();
            let mut rng = Rng::new(p.seed.wrapping_mul(1000) + k as u64 * 37 + c.name.bytes().fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64)) % 997);
            // a slow sway with a finer tremble on it
            let mut layers = |c: &mut FCurve| {
                for (part, f) in [(0.75, 1.0), (0.25, 0.37)] {
                    c.modifiers.push(FModifier::Noise { strength: inner * part * 2.0, scale: scale * f, phase: rng.range(0.0, 1000.0).round(), offset: 0.0 });
                }
            };
            if !limited {
                if strength > 0.0 && action_of(&s.doc, c.kind, &c.name).is_none_or(|a| a.curve(&c.path, c.index.unwrap_or(0)).is_none()) {
                    put(s, &c, &[Row { frame: s.doc.scene.frame_start as f32, value: now, style: None }])?;
                }
                if let Ok(a) = s.doc.ensure_action(c.kind, &c.name) {
                    for i in parts {
                        let Some(f) = a.fcurves.iter_mut().find(|f| f.data_path == c.path && f.array_index == i) else { continue };
                        f.modifiers.retain(|m| !matches!(m, FModifier::Noise { .. }));
                        if strength > 0.0 {
                            layers(f);
                        }
                    }
                }
                drop_empty_action(&mut s.doc, c.kind, &c.name)?;
            } else {
                let (a, b) = (check_frame(p.frame_start.unwrap_or(s.doc.scene.frame_start as f32))?, check_frame(p.frame_end.unwrap_or(s.doc.scene.frame_end as f32))?);
                if b - a < 1.0 || b - a > 100_000.0 {
                    return Err(Error::invalid(format!("the shake has to last from `frame_start` to a later `frame_end`, not from {a} to {b}")));
                }
                let curve = |i: u32| action_of(&s.doc, c.kind, &c.name).and_then(|a| a.curve(&c.path, i)).cloned();
                let all = c.components(now.len());
                let before: Vec<Option<FCurve>> = all.iter().map(|i| curve(*i)).collect();
                let shake: Vec<Option<FCurve>> = all.iter().map(|i| parts.contains(i).then(|| { let mut f = FCurve::new("", 0); f.insert(0.0, 0.0, Interpolation::Linear); layers(&mut f); f })).collect();
                let rows: Vec<Row> = (0..=(b - a) as usize)
                    .map(|n| {
                        let frame = a + n as f32;
                        let t = (frame - a) / (b - a);
                        // full strength at once: that is what an impact looks like
                        let env = if p.fade { (1.0 - t) * (1.0 - t) } else { (t.min(1.0 - t) * (b - a) / 2.0).min(1.0) };
                        let value = (0..all.len()).map(|i| before[i].as_ref().map_or(now[i], |c| c.eval(frame)) + shake[i].as_ref().map_or(0.0, |c| c.eval(frame) * env)).collect();
                        Row { frame, value, style: Some((Interpolation::Linear, Easing::Auto)) }
                    })
                    .collect();
                // keep how the animation goes on after the shake
                let after = before.iter().flatten().next().and_then(|c| c.keyframes.iter().rev().find(|k| k.frame <= b)).map(|k| (k.interpolation, k.easing));
                put(s, &c, &rows)?;
                if let Some((i, e)) = after {
                    for f in s.doc.ensure_action(c.kind, &c.name)?.fcurves.iter_mut().filter(|f| f.data_path == c.path) {
                        if let Some(k) = f.keyframes.iter_mut().find(|k| (k.frame - b).abs() < 0.5) {
                            (k.interpolation, k.easing) = (i, e);
                        }
                        f.update_handles();
                    }
                }
            }
            done.push(json!({ c.kind.label(): c.name, "path": c.label(), "strength": strength }));
        }
    }
    Ok(json!({ "noise": done, "speed": speed, "seed": p.seed }))
}

/// Turn objects once around, evenly, for showing them off; or with `camera: true` let the camera circle around them. The last frame is followed by the first without a jump, so the clip loops.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Turntable {
    objects: Option<Names>,
    /// length of one round; default: the frame range of the scene
    frames: Option<f32>,
    frame_start: Option<f32>,
    /// instead of `frames`: the last frame of the loop
    frame_end: Option<f32>,
    /// rounds in that time; negative turns the other way
    #[serde(default = "one")]
    turns: f32,
    /// "X", "Y" or "Z"
    #[serde(default = "axis_z")]
    axis: String,
    /// move the camera around the objects instead
    #[serde(default)]
    camera: bool,
}
fn one() -> f32 { 1.0 }
fn axis_z() -> String { "Z".into() }
pub(super) fn turntable(s: &mut Session, p: Turntable) -> Result<Value> {
    let (start, end) = (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32);
    let start = check_frame(p.frame_start.unwrap_or(start))?;
    let frames = p.frames.unwrap_or(p.frame_end.unwrap_or(end) + 1.0 - start);
    if !(frames >= 2.0 && frames < 1e6) || !p.turns.is_finite() || p.turns == 0.0 {
        return Err(Error::invalid("`frames` has to be 2 or more and `turns` not 0"));
    }
    let axis = match &*p.axis.to_uppercase() { "X" => 0, "Y" => 1, "Z" => 2, a => return Err(Error::not_found("axis", a, ["X", "Y", "Z"])) };
    let mut objects = s.targets(p.objects.as_ref())?;
    if p.camera {
        let cam = s.doc.scene.camera_at(start).map(String::from).ok_or_else(|| Error::invalid("the scene has no active camera; add one with camera.add"))?;
        objects.retain(|o| *o != cam);
        let mut b = Aabb::EMPTY;
        for o in &objects {
            b = b.union(&s.bounds(o)?);
        }
        if b.is_empty() {
            return Err(Error::invalid("`objects`: name what the camera should circle around"));
        }
        let place = s.matrix_world(&cam)?;
        let old = s.doc.object(&cam)?.parent.clone().filter(|p| p.starts_with("Turntable"));
        let pivot = match old {
            Some(p) => p,
            None => s.doc.add_object("Turntable", Object { location: b.center(), ..Default::default() }),
        };
        s.doc.object_mut(&pivot)?.location = b.center();
        s.doc.object_mut(&cam)?.parent = Some(pivot.clone());
        s.set_matrix_world(&cam, place)?;
        objects = vec![pivot];
    }
    for o in &objects {
        let mode = s.doc.object(o)?.rotation_mode;
        if matches!(mode, RotationMode::Quaternion | RotationMode::AxisAngle) {
            // a full round cannot be said in quaternions
            let ob = s.doc.object_mut(o)?;
            ob.rotation_euler = quat_to_euler(ob.rotation(), RotationMode::Xyz);
            ob.rotation_mode = RotationMode::Xyz;
        }
        let c = resolve(&s.doc, Kind::Object, o, &format!("rotation.{}", ["x", "y", "z"][axis]))?.remove(0);
        drop_keys(s, &c, |_| true)?;
        let v = c.stored(&s.doc)?[0];
        let line = Some((Interpolation::Linear, Easing::Auto));
        put(s, &c, &[Row { frame: start, value: vec![v], style: line }, Row { frame: start + frames, value: vec![v + std::f32::consts::TAU * p.turns], style: line }])?;
        for f in s.doc.ensure_action(Kind::Object, o)?.fcurves.iter_mut().filter(|f| f.data_path == c.path && f.array_index == axis as u32) {
            f.extrapolation = Extrapolation::Linear;
        }
    }
    Ok(json!({ "objects": objects, "loop": [start, start + frames - 1.0] }))
}

/// Send objects along a curve from `frame_start` to `frame_end` (default: the scene's range) with a Follow Path constraint. The curve can still be edited afterwards.
///
/// With `follow` (default) they turn with the path: `forward` is the side of the object that goes first,
/// `-Y` like the front of characters (`-Z` for cameras). Several objects follow each other `gap` apart (0.1 = a tenth of the path).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct AlongPath {
    objects: Option<Names>,
    /// a curve object
    curve: String,
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    #[serde(default = "yes")]
    follow: bool,
    /// "X", "-X", "Y", "-Y", "Z" or "-Z"
    forward: Option<String>,
    up: Option<String>,
    #[serde(default)]
    gap: f32,
    /// where on the path to start and end, 0..1
    from: Option<f32>,
    to: Option<f32>,
    /// default: smooth start and stop, or linear on a closed curve
    interpolation: Option<String>,
    /// go round and round on a closed curve
    #[serde(default)]
    repeat: bool,
}
pub(super) fn track_axis(s: &str) -> Result<TrackAxis> {
    let n = s.trim().to_uppercase().replace([' ', '-'], "_").replace('+', "");
    let n = match n.strip_prefix('_') { Some(a) => format!("NEGATIVE_{a}"), None => n };
    serde_json::from_value(json!(n)).map_err(|_| Error::not_found("axis", s, ["X", "Y", "Z", "-X", "-Y", "-Z"]))
}
pub(super) fn along_path(s: &mut Session, p: AlongPath) -> Result<Value> {
    let ObjectData::Curve(data) = &s.doc.object(&p.curve)?.data else {
        let curves: Vec<&str> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Curve(_))).map(|(n, _)| &**n).collect();
        return Err(Error::invalid(format!("\"{}\" is not a curve; {}", p.curve, if curves.is_empty() { "make one with curve.add".into() } else { format!("curves here: {}", curves.join(", ")) })));
    };
    let closed = s.doc.curve(data)?.splines.first().is_some_and(|s| s.use_cyclic);
    let (a, b) = (p.frame_start.unwrap_or(s.doc.scene.frame_start as f32), p.frame_end.unwrap_or(s.doc.scene.frame_end as f32));
    if check_frame(b)? <= check_frame(a)? {
        return Err(Error::invalid(format!("`frame_end` ({b}) has to come after `frame_start` ({a})")));
    }
    let style = parse_interpolation(p.interpolation.as_deref().unwrap_or(if closed || p.repeat { "linear" } else { "smooth" }))?;
    let objects = s.targets(p.objects.as_ref())?;
    let mut out = vec![];
    for (i, n) in objects.iter().filter(|n| **n != p.curve).enumerate() {
        let camera = matches!(s.doc.object(n)?.data, ObjectData::Camera(_) | ObjectData::Light(_));
        let forward = p.forward.as_deref().map(track_axis).transpose()?.unwrap_or(if camera { TrackAxis::NegativeZ } else { TrackAxis::NegativeY });
        let up = p.up.as_deref().map(track_axis).transpose()?.unwrap_or(if camera { TrackAxis::Y } else if forward.vec().z == 0.0 { TrackAxis::Z } else { TrackAxis::Y });
        if forward.vec().cross(up.vec()) == Vec3::ZERO {
            return Err(Error::invalid("`forward` and `up` have to be different axes"));
        }
        let o = s.doc.object_mut(n)?;
        o.constraints.retain(|c| !matches!(c.kind, ConstraintKind::FollowPath { .. }));
        o.location = Vec3::ZERO;
        if p.follow {
            o.set_rotation(Quat::IDENTITY);
        }
        o.constraints.insert(0, Constraint { name: "Follow Path".into(), ..Constraint::new(ConstraintKind::FollowPath { target: Some(p.curve.clone()), offset_factor: 0.0, use_curve_follow: p.follow, forward_axis: forward, up_axis: up }) });
        for path in if p.follow { vec!["location", "rotation"] } else { vec!["location"] } {
            for c in resolve(&s.doc, Kind::Object, n, path)? {
                drop_keys(s, &c, |_| true)?;
            }
        }
        s.doc.object_mut(n)?.location = Vec3::ZERO;
        let c = Channel { kind: Kind::Object, name: n.clone(), path: "constraints[\"Follow Path\"].offset_factor".into(), index: None, unit: Unit::Plain };
        drop_keys(s, &c, |_| true)?;
        let shift = p.gap * i as f32;
        let (from, to) = (p.from.unwrap_or(0.0) - shift, p.to.unwrap_or(1.0) - shift);
        put(s, &c, &[Row { frame: a, value: vec![from], style: Some(style) }, Row { frame: b, value: vec![to], style: Some(style) }])?;
        if p.repeat {
            for f in s.doc.ensure_action(Kind::Object, n)?.fcurves.iter_mut().filter(|f| f.data_path == c.path) {
                f.modifiers.push(FModifier::Cycles { mode_before: CycleMode::RepeatOffset, mode_after: CycleMode::RepeatOffset, cycles_before: 0, cycles_after: 0 });
            }
        }
        out.push(n.clone());
    }
    Ok(json!({ "objects": out, "curve": p.curve, "range": [a, b] }))
}

// ---------------------------------------------------------------- copying

/// Numbers of one property on their way to another bone or side: a linear map of the components.
struct Carry<'a> {
    n: usize,
    /// what components without keys are
    rest: &'a [f32],
    map: &'a dyn Fn(&[f32]) -> Vec<f32>,
}
/// Curves of `path` with the map applied. Curves keep their handles where the map only swaps signs;
/// otherwise every keyed frame is computed anew.
fn carry(a: &Action, path: &str, to: &str, c: &Carry) -> Vec<FCurve> {
    let have: Vec<Option<&FCurve>> = (0..c.n as u32).map(|i| a.curve(path, i)).collect();
    let row = |i: usize| (c.map)(&(0..c.n).map(|k| (k == i) as u32 as f32).collect::<Vec<_>>());
    let columns: Vec<Vec<f32>> = (0..c.n).map(row).collect();
    let signs: Option<Vec<f32>> = (0..c.n).map(|i| (0..c.n).all(|k| k == i || columns[k][i].abs() < 2e-3).then(|| columns[i][i]).filter(|s| (s.abs() - 1.0).abs() < 2e-3)).collect();
    if let Some(s) = signs {
        return have.iter().zip(s).enumerate().filter_map(|(i, (f, s))| {
            let mut f = FCurve { data_path: to.into(), array_index: i as u32, ..(*f)?.clone() };
            if s < 0.0 {
                for k in &mut f.keyframes {
                    (k.value, k.handle_left[1], k.handle_right[1]) = (-k.value, -k.handle_left[1], -k.handle_right[1]);
                }
                for m in &mut f.modifiers {
                    if let FModifier::Noise { strength, .. } = m {
                        *strength = -*strength;
                    }
                }
            }
            Some(f)
        }).collect();
    }
    let Some(lead) = have.iter().flatten().next() else { return vec![] };
    let mut frames: Vec<f32> = have.iter().flatten().flat_map(|f| f.keyframes.iter().map(|k| k.frame)).collect();
    frames.sort_by(f32::total_cmp);
    frames.dedup();
    let bare: Vec<Option<FCurve>> = have.iter().map(|f| f.map(|f| FCurve { modifiers: vec![], ..f.clone() })).collect();
    let mut out: Vec<FCurve> = (0..c.n as u32).map(|i| FCurve { modifiers: lead.modifiers.iter().filter(|m| !matches!(m, FModifier::Noise { .. })).cloned().collect(), extrapolation: lead.extrapolation, mute: lead.mute, ..FCurve::new(to, i) }).collect();
    for f in frames {
        let v = (c.map)(&bare.iter().enumerate().map(|(i, b)| b.as_ref().map_or(c.rest[i], |b| b.eval(f))).collect::<Vec<_>>());
        let style = lead.keyframes.iter().rev().find(|k| k.frame <= f).unwrap_or(&lead.keyframes[0]);
        for (i, o) in out.iter_mut().enumerate() {
            let k = o.insert(f, v[i], style.interpolation);
            o.keyframes[k].easing = style.easing;
        }
    }
    out.iter_mut().for_each(FCurve::update_handles);
    out
}
/// Euler curves of a bone as quaternion curves, frame by keyed frame.
fn as_quaternion(a: &Action, path: &str, mode: RotationMode) -> Action {
    let to = path.replace("rotation_euler", "rotation_quaternion");
    let have: Vec<Option<&FCurve>> = (0..3).map(|i| a.curve(path, i)).collect();
    let mut frames: Vec<f32> = have.iter().flatten().flat_map(|f| f.keyframes.iter().map(|k| k.frame)).collect();
    frames.sort_by(f32::total_cmp);
    frames.dedup();
    let mut out = Action::default();
    let mut last = Quat::IDENTITY;
    for f in frames {
        let e = Vec3::from_array(std::array::from_fn(|i| have[i].map_or(0.0, |c| c.eval(f))));
        let q = euler_to_quat(e, mode);
        last = if q.dot(last) < 0.0 { -q } else { q };
        out.key(&to, f, &[last.w, last.x, last.y, last.z], have.iter().flatten().next().unwrap().keyframes.iter().rev().find(|k| k.frame <= f).map_or(Interpolation::Bezier, |k| k.interpolation));
    }
    out
}
fn quat_map(f: impl Fn(Quat) -> Quat) -> impl Fn(&[f32]) -> Vec<f32> {
    move |v| {
        let q = Quat::from_xyzw(v[1], v[2], v[3], v[0]);
        let len = q.length();
        let r = if len > 0.0 { f(q / len) * len } else { q };
        vec![r.w, r.x, r.y, r.z]
    }
}
fn vec_map(f: impl Fn(Vec3) -> Vec3) -> impl Fn(&[f32]) -> Vec<f32> {
    move |v| f(vec3(v[0], v[1], v[2])).to_array().to_vec()
}

/// An armature object's skeleton.
pub(crate) fn skeleton(doc: &Doc, object: &str) -> Result<(std::sync::Arc<Armature>, Skeleton)> {
    let ObjectData::Armature(a) = &doc.object(object)?.data else {
        let rigs: Vec<&str> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| &**n).collect();
        return Err(Error::invalid(format!("\"{object}\" is not an armature; {}", if rigs.is_empty() { "add one with armature.add".into() } else { format!("armatures here: {}", rigs.join(", ")) })));
    };
    let a = doc.armature(a)?.clone();
    let s = Skeleton::new(&a);
    Ok((a, s))
}
/// The full name of a bone that was given by its own or its standard human name.
pub(super) fn bone_name(doc: &Doc, object: &str, bone: &str) -> Result<String> {
    let (a, _) = skeleton(doc, object)?;
    let i = super::body::find_bone(&a, bone)?;
    Ok(a.bones.get_index(i).unwrap().0.to_string())
}

/// Size of a skeleton.
pub(super) fn tall(a: &Armature) -> f32 {
    a.bones.values().fold(Aabb::EMPTY, |mut b, x| { b.add(x.head); b.add(x.tail); b }).size().max_element().max(0.0)
}
/// What a turn (in bone `f`'s channel) becomes on bone `g` of another skeleton: left * q * right. Bones of human arms
/// and legs end up pointing the same way even when the two characters rest in different poses.
pub(crate) fn bridge(ss: &Skeleton, sb: &Body, f: usize, ts: &Skeleton, tb: &Body, g: usize) -> (Quat, Quat) {
    let axes = |b: &Body| { let [l, f, u] = b.directions(); Quat::from_mat3(&Mat3::from_cols(l, -f, u)) };
    // armature space of the source -> of the target
    let frame = axes(tb) * axes(sb).inverse();
    let limb = |b: &Body, i: usize| b.role(i).is_some_and(|r| (r.starts_with("left") || r.starts_with("right")) && !r.ends_with("Eye") && !r.ends_with("Shoulder"));
    // from the target's rest direction to that of the source
    let fit = |f: usize, g: usize| {
        if !limb(sb, f) || !limb(tb, g) { return Quat::IDENTITY }
        let (want, have) = (frame * (rest_turn(ss, f) * Vec3::Y), rest_turn(ts, g) * Vec3::Y);
        let c = have.cross(want);
        c.try_normalize().map_or(Quat::IDENTITY, |a| Quat::from_axis_angle(a, c.length().atan2(have.dot(want))))
    };
    let above = match (ss.parent(f), ts.parent(g)) { (Some(p), Some(q)) if sb.role(p).is_some() && sb.role(p) == tb.role(q) => fit(p, q), _ => Quat::IDENTITY };
    let (rs, rt) = (rest_turn(ss, f), rest_turn(ts, g));
    ((rt.inverse() * above.inverse() * frame * rs).normalize(), (rs.inverse() * frame.inverse() * fit(f, g) * rt).normalize())
}

/// Give other objects the animation of `from`: a copy they own, so that later changes stay separate.
///
/// Between armatures bones are matched by name, else by their human bone (`leftHand`...), and turns are converted to the other skeleton's bone axes. `offset` moves the copies in time: with several targets each one starts `offset` frames after the one before, for crowds and waves.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct CopyAnim {
    from: String,
    to: Names,
    /// only these properties
    path: Option<Paths>,
    #[serde(default)]
    offset: f32,
}
pub(super) fn copy(s: &mut Session, p: CopyAnim) -> Result<Value> {
    let source = s.doc.object(&p.from)?.clone();
    if source.animation.is_empty() && source.animation.step < 2 {
        return Err(Error::invalid(format!("\"{}\" has no animation to copy", p.from)));
    }
    let own = [(Kind::Object, p.from.clone())];
    let only: Option<Vec<String>> = match &p.path {
        Some(l) => {
            let mut v = vec![];
            for x in l.list() {
                v.extend(channels(s, &own, x)?.into_iter().map(|c| c.path));
            }
            Some(v)
        }
        None => None,
    };
    let targets: Vec<String> = s.targets(Some(&p.to))?.into_iter().filter(|t| *t != p.from).collect();
    let mut out = vec![];
    for (i, t) in targets.iter().enumerate() {
        let shift = p.offset * (i + 1) as f32;
        let to = s.doc.object(t)?.clone();
        let rigs = match (&source.data, &to.data) {
            (ObjectData::Armature(a), ObjectData::Armature(b)) if a != b => {
                let with_body = |(a, s): (std::sync::Arc<Armature>, Skeleton)| { let b = Body::new(&a, &s); (a, s, b) };
                Some((with_body(skeleton(&s.doc, &p.from)?), with_body(skeleton(&s.doc, t)?)))
            }
            _ => None,
        };
        let mut missing = IndexSet::new();
        let mut convert = |a: &Action| -> Action {
            let mut new = Action::default();
            for path in a.fcurves.iter().map(|c| &*c.data_path).collect::<IndexSet<_>>() {
                if only.as_ref().is_some_and(|o| !o.iter().any(|x| x == path)) {
                    continue;
                }
                let plain = || a.fcurves.iter().filter(|c| c.data_path == path).cloned();
                let (Some(((sa, ss, sb), (ta, ts, tb))), Some((bone, field))) = (&rigs, props::split_bone(path)) else {
                    new.fcurves.extend(plain());
                    continue;
                };
                let role = |f: usize| tb.roles.get(sb.role(f)?).copied();
                let (Some(f), Some(g)) = (ss.find(bone), ts.find(bone).or_else(|| role(ss.find(bone)?))) else {
                    missing.insert(bone.to_string());
                    continue;
                };
                let to_path = |field: &str| format!("pose.bones[{}].{field}", props::quote(ts.name(g)));
                let (turn, back) = bridge(ss, sb, f, ts, tb, g);
                match field {
                    "rotation_quaternion" => new.fcurves.extend(carry(a, path, &to_path(field), &Carry { n: 4, rest: &[1.0, 0.0, 0.0, 0.0], map: &quat_map(|q| turn * q * back) })),
                    "rotation_euler" => {
                        let mode = source.pose.bones.get(bone).map_or(RotationMode::Xyz, |b| b.rotation_mode);
                        let q = as_quaternion(a, path, mode);
                        new.fcurves.extend(carry(&q, &path.replace("rotation_euler", "rotation_quaternion"), &to_path("rotation_quaternion"), &Carry { n: 4, rest: &[1.0, 0.0, 0.0, 0.0], map: &quat_map(|q| turn * q * back) }));
                    }
                    "location" => {
                        // steps grow with the character
                        let k = tall(ta) / tall(sa).max(1e-3);
                        new.fcurves.extend(carry(a, path, &to_path(field), &Carry { n: 3, rest: &[0.0; 3], map: &vec_map(|v| turn * v * if k > 1e-3 { k } else { 1.0 }) }));
                    }
                    _ => new.fcurves.extend(plain().map(|c| FCurve { data_path: to_path(field), ..c })),
                }
            }
            for c in &mut new.fcurves {
                for k in &mut c.keyframes {
                    k.frame += shift;
                    k.handle_left[0] += shift;
                    k.handle_right[0] += shift;
                }
            }
            new
        };
        let mut anim = if only.is_some() { to.animation.clone() } else { source.animation.clone() };
        let mut new_actions: Vec<(String, Action)> = vec![];
        if let Some(a) = source.animation.action.as_ref().and_then(|a| s.doc.actions.get(a)) {
            new_actions.push((String::new(), convert(a)));
        }
        if only.is_none() {
            for st in anim.nla_tracks.iter_mut().flat_map(|t| &mut t.strips) {
                (st.frame_start, st.frame_end) = (st.frame_start + shift, st.frame_end + shift);
                // strips can share an action as long as the bones are the same
                if let (true, Some(a)) = (rigs.is_some(), s.doc.actions.get(&st.action)) {
                    new_actions.push((st.action.clone(), convert(a)));
                }
            }
        }
        // euler bones that were converted turn with quaternions now
        for (_, a) in &new_actions {
            for b in a.fcurves.iter().filter_map(|c| props::split_bone(&c.data_path).filter(|(_, f)| *f == "rotation_quaternion")).map(|(b, _)| b.to_string()).collect::<IndexSet<_>>() {
                if s.doc.object(t)?.pose.bones.get(&b).is_some_and(|p| p.rotation_mode != RotationMode::Quaternion) {
                    s.doc.object_mut(t)?.pose.bones[&b].rotation_mode = RotationMode::Quaternion;
                }
            }
        }
        if let Some(((sa, ss, sb), (_, ts, tb))) = rigs.as_ref().filter(|_| only.is_none()) {
            // arms and legs without keys stand as they do there, also when the rest poses differ
            for g in 0..tb.count() {
                let Some(f) = ss.find(ts.name(g)).or_else(|| sb.roles.get(tb.role(g)?).copied()) else { continue };
                let (l, r) = bridge(ss, sb, f, ts, tb, g);
                let src = source.pose.bones.get(sa.bones.get_index(f).unwrap().0).map_or(Quat::IDENTITY, |b| b.rotation());
                let to = s.doc.object(t)?.pose.bones.get(ts.name(g)).map_or(Quat::IDENTITY, |b| b.rotation());
                let q = (l * src * r).normalize();
                if q.dot(to).abs() < 1.0 - 1e-6 {
                    s.doc.object_mut(t)?.pose.bones.entry(ts.name(g).into()).or_default().set_rotation(q);
                }
            }
        }
        if rigs.is_none() && only.is_none() {
            // curves mean something else in another rotation mode
            let o = s.doc.object_mut(t)?;
            o.rotation_mode = source.rotation_mode;
            for (n, b) in &source.pose.bones {
                o.pose.bones.entry(n.clone()).or_default().rotation_mode = b.rotation_mode;
            }
        }
        let mut n = 0;
        for (old, a) in new_actions {
            n += a.fcurves.iter().map(|c| c.keyframes.len()).sum::<usize>();
            if !old.is_empty() {
                let name = s.doc.add_action(&old, a);
                anim.nla_tracks.iter_mut().flat_map(|t| &mut t.strips).filter(|s| s.action == old).for_each(|s| s.action = name.clone());
            } else if only.is_some() {
                let mine = s.doc.ensure_action(Kind::Object, t)?;
                mine.fcurves.retain(|c| !a.fcurves.iter().any(|x| x.data_path == c.data_path && x.array_index == c.array_index));
                mine.fcurves.extend(a.fcurves);
                anim.action = s.doc.object(t)?.animation.action.clone();
            } else {
                anim.action = Some(s.doc.add_action(&format!("{t}Action"), a));
            }
        }
        // drivers may point at the old object
        for d in &mut anim.drivers {
            for v in &mut d.variables {
                for id in [&mut v.id, &mut v.id2] {
                    if *id == p.from {
                        *id = t.clone();
                    }
                }
            }
        }
        s.doc.object_mut(t)?.animation = anim;
        let paths = paths_of(&s.doc, Kind::Object, t);
        settle(&mut s.doc, Kind::Object, t, &paths.iter().map(|p| &**p).collect::<Vec<_>>())?;
        if !missing.is_empty() {
            s.note(format!("\"{t}\" has no bone for {}", missing.iter().take(12).cloned().collect::<Vec<_>>().join(", ")));
        }
        out.push(json!({ "object": t, "keys": n, "offset": shift }));
    }
    Ok(json!({ "copied": out }))
}

/// Swap left and right in an animation: a step with the left foot becomes one with the right. For armatures the bones change sides (names like `Hand.L`/`LeftHand`, or the human bone map); other objects are mirrored in X.
///
/// `object: true` also mirrors the way an armature object itself moves.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Mirror {
    objects: Option<Names>,
    #[serde(default)]
    object: bool,
}
pub(super) fn mirror(s: &mut Session, p: Mirror) -> Result<Value> {
    let mut out = vec![];
    let mut done = IndexSet::new();
    for n in s.targets(p.objects.as_ref())? {
        let o = s.doc.object(&n)?.clone();
        let names: Vec<String> = o.animation.action.iter().chain(o.animation.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action))).filter(|a| s.doc.actions.contains_key(*a)).cloned().collect();
        if names.is_empty() {
            return Err(Error::invalid(format!("\"{n}\" has no animation; to mirror a still pose use pose.mirror")));
        }
        let rig = if let ObjectData::Armature(_) = o.data { Some(skeleton(&s.doc, &n)?) } else { None };
        let pairs = rig.as_ref().map(|(a, _)| partners(a));
        for name in names {
            if !done.insert(name.clone()) {
                continue;
            }
            let a = s.doc.action(&name)?.clone();
            let mut new = Action::default();
            for path in a.fcurves.iter().map(|c| &*c.data_path).collect::<IndexSet<_>>() {
                let plain = || a.fcurves.iter().filter(|c| c.data_path == path).cloned();
                let whole = |map: &dyn Fn(&[f32]) -> Vec<f32>, n: usize| carry(&a, path, path, &Carry { n, rest: &[0.0; 4], map });
                if let (Some((_, sk)), Some(pairs), Some((bone, field))) = (&rig, &pairs, props::split_bone(path)) {
                    let Some(f) = sk.find(bone) else { continue };
                    let g = pairs[f];
                    let to = |field: &str| format!("pose.bones[{}].{field}", props::quote(sk.name(g)));
                    let turn = quat_map(|q| mirror_turn(sk, f, g, q));
                    let q_rest = [1.0, 0.0, 0.0, 0.0];
                    match field {
                        "rotation_quaternion" => new.fcurves.extend(carry(&a, path, &to(field), &Carry { n: 4, rest: &q_rest, map: &turn })),
                        "rotation_euler" => {
                            let mode = o.pose.bones.get(bone).map_or(RotationMode::Xyz, |b| b.rotation_mode);
                            let q = as_quaternion(&a, path, mode);
                            new.fcurves.extend(carry(&q, &path.replace("rotation_euler", "rotation_quaternion"), &to("rotation_quaternion"), &Carry { n: 4, rest: &q_rest, map: &turn }));
                            s.doc.object_mut(&n)?.pose.bones.entry(sk.name(g).into()).or_default().rotation_mode = RotationMode::Quaternion;
                        }
                        "location" => new.fcurves.extend(carry(&a, path, &to(field), &Carry { n: 3, rest: &[0.0; 3], map: &vec_map(|v| mirror_move(sk, f, g, v)) })),
                        _ => new.fcurves.extend(plain().map(|c| FCurve { data_path: to(field), ..c })),
                    }
                    continue;
                }
                let key = path.strip_prefix("expressions[\"").or_else(|| path.strip_prefix("shape_keys[\"")).and_then(|r| r.split_once('"'));
                if let Some((k, _)) = key {
                    let to = other_side(k).map(|m| path.replacen(k, &m, 1)).unwrap_or_else(|| path.into());
                    new.fcurves.extend(plain().map(|c| FCurve { data_path: to.clone(), ..c }));
                } else if rig.is_none() || p.object {
                    new.fcurves.extend(match path {
                        "location" => whole(&vec_map(|v| vec3(-v.x, v.y, v.z)), 3),
                        "rotation_euler" => whole(&vec_map(|v| vec3(v.x, -v.y, -v.z)), 3),
                        "rotation_quaternion" => whole(&quat_map(|q| Quat::from_xyzw(q.x, -q.y, -q.z, q.w)), 4),
                        _ => plain().collect(),
                    });
                } else {
                    new.fcurves.extend(plain());
                }
            }
            *s.doc.action_mut(&name)? = new;
        }
        let paths = paths_of(&s.doc, Kind::Object, &n);
        settle(&mut s.doc, Kind::Object, &n, &paths.iter().map(|p| &**p).collect::<Vec<_>>())?;
        out.push(n);
    }
    Ok(json!({ "mirrored": out }))
}

/// Turn everything that moves objects (constraints, parents' pulls, drivers, IK, physics) into plain keys, one per `step` frames. Afterwards the constraints are muted, the drivers removed and rigid bodies follow the keys.
///
/// Needed for export, for editing a simulated movement by hand, and to let go of a target. Default range: the scene's.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Bake {
    objects: Option<Names>,
    frame_start: Option<i32>,
    frame_end: Option<i32>,
    #[serde(default = "one")]
    step: f32,
    /// armatures: only these bones
    bones: Option<Vec<String>>,
    /// also bake bones that swing by themselves (hair, skirts) and stop them swinging
    #[serde(default)]
    springs: bool,
}
pub(super) fn bake(s: &mut Session, mut p: Bake) -> Result<Value> {
    let (a, b) = (p.frame_start.unwrap_or(s.doc.scene.frame_start), p.frame_end.unwrap_or(s.doc.scene.frame_end));
    if b < a || !(0.05..=1000.0).contains(&p.step) || (b - a) as f32 / p.step > 200_000.0 {
        return Err(Error::invalid(format!("cannot bake frames {a} to {b} in steps of {}; `frame_end` has to be at or after `frame_start`", p.step)));
    }
    let frames: Vec<f32> = (0..=((b - a) as f32 / p.step + 1e-3) as usize).map(|i| a as f32 + i as f32 * p.step).collect();
    let objects = s.targets(p.objects.as_ref())?;
    if let Some(bones) = &mut p.bones {
        *bones = objects.iter().flat_map(|o| bones.iter().map(|b| bone_name(&s.doc, o, b))).collect::<Result<_>>()?;
    }
    // the objects and what they hang on
    let mut all: IndexSet<String> = objects.iter().cloned().collect();
    for o in &objects {
        all.extend(s.doc.object(o)?.parent.clone().filter(|p| s.doc.objects.contains_key(p)));
    }
    let names: Vec<&str> = all.iter().map(|n| &**n).collect();
    let samples = s.range(&names, &frames)?;
    let style = Some((if p.step <= 1.0 { Interpolation::Linear } else { Interpolation::Bezier }, Easing::Auto));
    let mut out = vec![];
    for (k, n) in objects.iter().enumerate() {
        let o = s.doc.object(n)?.clone();
        let mine = &samples[k];
        let mut tracks: IndexMap<String, Vec<Vec<f32>>> = IndexMap::new();
        if p.bones.is_none() {
            let up = o.parent.as_ref().and_then(|p| Some((all.get_index_of(p)?, p)));
            let hang = up.and_then(|(i, p)| {
                let bone = o.parent_bone.as_ref()?;
                let (_, sk) = skeleton(&s.doc, p).ok()?;
                Some((i, sk.find(bone)?, sk.length(sk.find(bone)?)))
            });
            let path = match o.rotation_mode { RotationMode::Quaternion => "rotation_quaternion", RotationMode::AxisAngle => "rotation_axis_angle", _ => "rotation_euler" };
            let mut at = Object { rotation_mode: o.rotation_mode, ..(*mine[0].object).clone() };
            for (f, m) in mine.iter().enumerate() {
                let parent = match (up, hang) {
                    (Some((i, _)), None) => samples[i][f].matrix_world,
                    (_, Some((i, bone, len))) => samples[i][f].matrix_world * samples[i][f].bones[bone] * Affine3A::from_translation(Vec3::Y * len),
                    _ => Affine3A::IDENTITY,
                } * Affine3A::from_mat4(o.matrix_parent_inverse);
                at.set_matrix_basis(&Mat4::from(parent.inverse() * m.matrix_world));
                tracks.entry("location".into()).or_default().push(at.location.to_array().to_vec());
                let q = at.rotation_quaternion;
                tracks.entry(path.into()).or_default().push(match at.rotation_mode { RotationMode::Quaternion => vec![q.w, q.x, q.y, q.z], RotationMode::AxisAngle => at.rotation_axis_angle.to_vec(), _ => at.rotation_euler.to_array().to_vec() });
                tracks.entry("scale".into()).or_default().push(at.scale.to_array().to_vec());
            }
        }
        // whatever else drivers move
        for d in o.animation.drivers.iter().filter(|d| !d.mute && p.bones.is_none() && props::split_bone(&d.data_path).is_none() && !tracks.contains_key(&d.data_path)).map(|d| d.data_path.clone()).collect::<IndexSet<_>>() {
            let v: Vec<Vec<f32>> = mine.iter().filter_map(|m| props::object_numbers(&m.object, &d).ok()).collect();
            if v.len() == mine.len() {
                tracks.insert(d, v);
            }
        }
        let mut sprung = IndexSet::new();
        if let ObjectData::Armature(_) = &o.data {
            let (arm, mut sk) = skeleton(&s.doc, n)?;
            sprung = arm.springs.iter().flat_map(|c| c.bones.iter().cloned()).collect();
            for i in 0..arm.bones.len() {
                let name = sk.name(i).to_string();
                if p.bones.as_ref().is_some_and(|b| !b.contains(&name)) || !p.springs && sprung.contains(&name) {
                    continue;
                }
                let have = o.pose.bones.get(&name);
                let mode = have.map_or(RotationMode::Quaternion, |b| b.rotation_mode);
                let mut pb = PoseBone { rotation_mode: mode, ..Default::default() };
                let path = |f: &str| format!("pose.bones[{}].{f}", props::quote(&name));
                let (mut l, mut r, mut c) = (vec![], vec![], vec![]);
                for m in mine.iter().filter(|m| m.bones.len() == arm.bones.len()) {
                    sk.express(&m.object.expressions);
                    let (at, turn, scale) = sk.channels(i, &m.bones[i], &m.bones);
                    pb.set_rotation(turn);
                    let q = pb.rotation_quaternion;
                    l.push(at.to_array().map(snap).to_vec());
                    r.push(match mode { RotationMode::Quaternion => vec![q.w, q.x, q.y, q.z], RotationMode::AxisAngle => pb.rotation_axis_angle.to_vec(), _ => pb.rotation_euler.to_array().to_vec() });
                    c.push(scale.to_array().to_vec());
                }
                let still = |v: &[Vec<f32>], rest: &[f32]| v.iter().all(|x| x.iter().zip(rest).all(|(a, b)| (a - b).abs() < 1e-5));
                let old = paths_of(&s.doc, Kind::Object, n);
                let rot = match mode { RotationMode::Quaternion => "rotation_quaternion", RotationMode::AxisAngle => "rotation_axis_angle", _ => "rotation_euler" };
                let stored = have.cloned().unwrap_or_default();
                for (f, v, rest) in [("location", l, stored.location.to_array().to_vec()), (rot, r, props::get_numbers(&s.doc, Kind::Object, n, &path(rot))?), ("scale", c, stored.scale.to_array().to_vec())] {
                    if old.contains(&path(f)) || !still(&v, &rest) {
                        tracks.insert(path(f), v);
                    }
                }
            }
        }
        let mut count = 0;
        for (path, v) in &tracks {
            let c = Channel { kind: Kind::Object, name: n.clone(), path: path.clone(), index: None, unit: Unit::Plain };
            drop_keys(s, &c, |_| true)?;
            let steady = v.iter().all(|x| x.iter().zip(&v[0]).all(|(a, b)| (a - b).abs() < 1e-6));
            let rows: Vec<Row> = frames.iter().zip(v).take(if steady { 1 } else { usize::MAX }).map(|(f, v)| Row { frame: *f, value: v.clone(), style }).collect();
            count += rows.len();
            put(s, &c, &rows)?;
        }
        let ob = s.doc.object_mut(n)?;
        let gone = |path: &str| tracks.contains_key(path);
        ob.animation.drivers.retain(|d| !gone(&d.data_path));
        let mut muted = 0;
        if p.bones.is_none() {
            ob.constraints.iter_mut().for_each(|c| muted += !std::mem::replace(&mut c.mute, true) as usize);
            if let Some(b) = ob.rigid_body.as_mut().filter(|b| b.kind == RigidBodyKind::Active) {
                b.kinematic = true;
            }
        }
        for (name, b) in &mut ob.pose.bones {
            if p.bones.as_ref().is_none_or(|l| l.contains(name)) {
                b.constraints.iter_mut().for_each(|c| muted += !std::mem::replace(&mut c.mute, true) as usize);
            }
        }
        if p.springs && !sprung.is_empty() {
            if let ObjectData::Armature(a) = o.data.clone() {
                s.doc.armature_mut(&a)?.springs.clear();
            }
        }
        out.push(json!({ "object": n, "keys": count, "properties": tracks.len(), "muted_constraints": muted }));
    }
    Ok(json!({ "baked": out, "range": [a, b] }))
}
fn snap(x: f32) -> f32 {
    if x.abs() < 1e-7 { 0.0 } else { x }
}
