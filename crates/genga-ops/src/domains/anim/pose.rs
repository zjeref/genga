//! Posing: angles in words, reaching, copying, mirroring.

use super::{armature::is_finger, body::*, channel::*, constraint::world_of, keys::*, moves::{bridge, skeleton, tall}, sides::*};
use crate::*;
use genga_core::*;
use genga_eval::Skeleton;
use schemars::JsonSchema;
use serde::Deserialize;

/// An armature object at one frame: channel values and what one needs to change them.
struct Posing {
    rig: String,
    arm: std::sync::Arc<Armature>,
    sk: Skeleton,
    body: Body,
    pose: Pose,
    /// posed bones by channels alone, without constraints
    at: Vec<Affine3A>,
    /// as they are shown
    shown: Vec<Affine3A>,
    world: Affine3A,
    frame: f32,
}
impl Posing {
    fn new(s: &mut Session, rig: Option<&str>, frame: Option<f32>) -> Result<Posing> {
        let rig = rig_name(s, rig)?;
        let frame = check_frame(frame.unwrap_or(s.doc.scene.frame_current))?;
        let (arm, mut sk) = skeleton(&s.doc, &rig)?;
        let now = s.range(&[&rig], &[frame])?.remove(0).remove(0);
        sk.express(&now.object.expressions);
        let body = Body::new(&arm, &sk);
        let pose = now.object.pose.clone();
        let at = sk.posed(&pose);
        let shown = if now.bones.len() == at.len() { now.bones.to_vec() } else { at.clone() };
        Ok(Posing { rig, arm, sk, body, pose, at, shown, world: now.matrix_world, frame })
    }
    fn bone(&mut self, i: usize) -> &mut PoseBone {
        self.pose.bones.entry(self.sk.name(i).to_string()).or_default()
    }
    fn turn_of(&self, i: usize) -> Quat {
        self.pose.bones.get(self.sk.name(i)).map_or(Quat::IDENTITY, |b| b.rotation())
    }
    fn update(&mut self) {
        self.at = self.sk.posed(&self.pose);
    }
    /// Take over the place a bone has in `posed`.
    fn take(&mut self, i: usize, posed: &[Affine3A]) {
        let (l, r, c) = self.sk.channels(i, &posed[i], posed);
        let old = self.pose.bones.get(self.sk.name(i)).cloned().unwrap_or_default();
        let b = self.bone(i);
        if !l.abs_diff_eq(old.location, 1e-5) { b.location = l }
        if !c.abs_diff_eq(old.scale, 1e-4) { b.scale = c }
        b.set_rotation(r);
    }
    /// Which channels of a bone differ from the document.
    fn store(&self, s: &mut Session, bones: &IndexSet<usize>, key: bool, style: Option<&str>) -> Result<Vec<String>> {
        let style = style.map(parse_interpolation).transpose()?;
        let mut keyed = IndexSet::new();
        let had: IndexSet<String> = paths_of(&s.doc, Kind::Object, &self.rig);
        let here = (self.frame - s.doc.scene.frame_current).abs() < 1e-4;
        for &i in bones {
            let name = self.sk.name(i).to_string();
            let b = self.pose.bones.get(&name).cloned().unwrap_or_default();
            if here {
                let o = s.doc.object_mut(&self.rig)?.pose.bones.entry(name.clone()).or_default();
                *o = PoseBone { constraints: std::mem::take(&mut o.constraints), ik_stretch: o.ik_stretch, ..b.clone() };
            } else if !s.doc.object(&self.rig)?.pose.bones.contains_key(&name) {
                s.doc.object_mut(&self.rig)?.pose.bones.insert(name.clone(), PoseBone { rotation_mode: b.rotation_mode, ..Default::default() });
            }
            let q = b.rotation_quaternion;
            let (field, turn) = match b.rotation_mode {
                RotationMode::Quaternion => ("rotation_quaternion", vec![q.w, q.x, q.y, q.z]),
                RotationMode::AxisAngle => ("rotation_axis_angle", b.rotation_axis_angle.to_vec()),
                _ => ("rotation_euler", b.rotation_euler.to_array().to_vec()),
            };
            for (f, v, rest) in [(field, turn, false), ("location", b.location.to_array().to_vec(), b.location == Vec3::ZERO), ("scale", b.scale.to_array().to_vec(), b.scale == Vec3::ONE)] {
                let path = format!("pose.bones[{}].{f}", props::quote(&name));
                // a pose always keys the turn; place and size when they are used
                if !(had.contains(&path) || key && !rest) {
                    continue;
                }
                let c = Channel { kind: Kind::Object, name: self.rig.clone(), path, index: None, unit: Unit::Plain };
                let v = if field == "rotation_quaternion" && f == field { near_last(&s.doc, &c, self.frame, v) } else { v };
                put(s, &c, &[Row { frame: self.frame, value: v, style }])?;
                keyed.insert(name.clone());
            }
        }
        Ok(keyed.into_iter().collect())
    }
    /// Bones whose constraints decide in place of what a pose says.
    fn warn_constrained(&self, s: &mut Session, bones: &IndexSet<usize>) {
        let held: Vec<String> = bones.iter().map(|i| self.sk.name(*i)).filter(|n| self.pose.bones.get(*n).is_some_and(|b| b.constraints.iter().any(|c| !c.mute && c.influence > 0.0))).map(String::from).collect();
        if !held.is_empty() {
            s.note(format!("{} have constraints that go on top of the pose; mute them with constraint.set if the pose should show", held.join(", ")));
        }
    }
}
/// The sign of a quaternion that turns the short way from the key before.
fn near_last(doc: &Doc, c: &Channel, frame: f32, v: Vec<f32>) -> Vec<f32> {
    let Some(a) = action_of(doc, c.kind, &c.name) else { return v };
    let last: Option<Vec<f32>> = (0..4).map(|i| {
        let k = &a.curve(&c.path, i)?.keyframes;
        k.iter().rev().find(|k| k.frame < frame).or_else(|| k.iter().find(|k| k.frame > frame)).map(|k| k.value)
    }).collect();
    match last {
        Some(l) if l.iter().zip(&v).map(|(a, b)| a * b).sum::<f32>() < 0.0 => v.into_iter().map(|x| -x).collect(),
        _ => v,
    }
}
/// The armature meant by a call: named, active, the one of a character's mesh, or the only one.
pub(super) fn rig_name(s: &Session, name: Option<&str>) -> Result<String> {
    if let Some(n) = name {
        return armature_of(&s.doc, n).map_or_else(|| skeleton(&s.doc, n).map(|_| n.to_string()), Ok);
    }
    if let Some(a) = s.doc.selection.active.as_deref().and_then(|a| armature_of(&s.doc, a)) {
        return Ok(a);
    }
    let rigs: Vec<&String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n).collect();
    match rigs[..] {
        [one] => Ok(one.clone()),
        [] => Err(Error::invalid("there is no armature; add one with armature.add")),
        _ => Err(Error::invalid(format!("which armature? Pass `armature`: {}", rigs.iter().map(|r| &***r).collect::<Vec<_>>().join(", ")))),
    }
}
/// "fingers", "leftFingers" and "rightFingers" mean all bones of the fingers.
fn bones_of(p: &Posing, name: &str) -> Result<Vec<usize>> {
    let plain: String = name.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect();
    let side = match &*plain { "fingers" => "", "leftfingers" => "left", "rightfingers" => "right", _ => return Ok(vec![find_bone(&p.arm, name)?]) };
    let out: Vec<usize> = p.body.roles.iter().filter(|(r, _)| is_finger(r) && r.starts_with(side)).map(|(_, b)| *b).collect();
    if out.is_empty() { Err(Error::invalid(format!("\"{}\" has no finger bones", p.rig))) } else { Ok(out) }
}

/// Pose a skeleton: turn bones by angles that mean the same on every character.
///
/// `bones` is `{"LeftUpperArm": {"raise": 30, "forward": 60}, "leftLowerArm": {"bend": 90}, "head": {"turn": 20}}`; bones go by their own name or the standard human one. Angles in degrees; what you leave out stays as it is.
/// - upperArm: `raise` 0 = hangs down, 90 = straight out to the side, 180 = up; `forward` 90 = points to the front; `twist` + = outwards
/// - upperLeg: `forward` 90 = thigh level as when sitting, `out` = sideways, `twist` + = toes outwards
/// - lowerArm, lowerLeg: `bend` 0 = straight, 90 = right angle; `twist`
/// - hand: `bend` + = towards the palm, `side` + = towards the thumb, `twist`; fingers (or "leftFingers" for all): `curl` 0..90, `spread`
/// - foot, toes: `bend` + = toes up, `turn` + = outwards, `roll`; shoulder: `raise`, `forward`
/// - hips, spine, chest, neck, head, eyes and all other bones: `bend` + = forward/down, `lean` + = to the character's left, `turn` + = to its left
///
/// Also for any bone: `rotation` [x, y, z] in the bone's own axes, `quaternion` [w, x, y, z], `location` (bone axes), `move` [x, y, z] in metres in world directions (hips: down to crouch), `scale`, `direction` [x, y, z] where the bone points in the world, `look_at` (point or object: head and eyes face it). With `frame` the pose is keyed there. `mirror` gives the other side the same pose.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Set {
    #[serde(alias = "object")]
    armature: Option<String>,
    /// bone -> angles
    bones: serde_json::Map<String, Value>,
    /// key the pose here
    frame: Option<f32>,
    /// how it moves on from this key: smooth, linear, hold...
    interpolation: Option<String>,
    #[serde(default)]
    mirror: bool,
    /// start from the rest pose instead of the pose as it is
    #[serde(default)]
    reset: bool,
}
pub(super) fn set(s: &mut Session, p: Set) -> Result<Value> {
    let mut a = Posing::new(s, p.armature.as_deref(), p.frame)?;
    let mut touched = IndexSet::new();
    if p.reset {
        touched.extend(rest_all(&mut a));
    }
    // parents first: a direction is relative to where the parent stands
    let mut jobs: Vec<(usize, &str, &Value)> = vec![];
    for (n, v) in &p.bones {
        for i in bones_of(&a, n)? {
            jobs.push((i, n, v));
        }
    }
    let rank: Vec<usize> = { let mut r = vec![0; a.arm.bones.len()]; a.sk.order().iter().enumerate().for_each(|(k, b)| r[*b] = k); r };
    jobs.sort_by_key(|j| rank[j.0]);
    for (i, asked, v) in jobs {
        one(s, &mut a, i, asked, v)?;
        a.update();
        touched.insert(i);
        if p.mirror {
            let to = partners(&a.arm)[i];
            if to != i {
                copy_side(&mut a, i, to);
                a.update();
                touched.insert(to);
            }
        }
    }
    let keyed = a.store(s, &touched, p.frame.is_some(), p.interpolation.as_deref())?;
    a.warn_constrained(s, &touched);
    let mut out = report(s, &a, &touched)?;
    if !keyed.is_empty() {
        out["keyed"] = json!({ "frame": tidy(a.frame), "bones": keyed.len() });
        if p.frame.is_none() {
            s.note(format!("these bones are animated, so the pose was keyed at frame {}", tidy(a.frame)));
        }
    }
    Ok(out)
}
fn copy_side(a: &mut Posing, from: usize, to: usize) {
    let src = a.pose.bones.get(a.sk.name(from)).cloned().unwrap_or_default();
    let (q, l) = (mirror_turn(&a.sk, from, to, src.rotation()), mirror_move(&a.sk, from, to, src.location));
    let b = a.bone(to);
    (b.location, b.scale) = (l, src.scale);
    b.set_rotation(q);
}
fn rest_all(a: &mut Posing) -> Vec<usize> {
    let moved: Vec<usize> = (0..a.arm.bones.len()).filter(|i| a.pose.bones.get(a.sk.name(*i)).is_some_and(|b| *b != PoseBone { constraints: b.constraints.clone(), rotation_mode: b.rotation_mode, ik_stretch: b.ik_stretch, ..Default::default() })).collect();
    for i in &moved {
        let b = a.bone(*i);
        *b = PoseBone { constraints: std::mem::take(&mut b.constraints), rotation_mode: b.rotation_mode, ik_stretch: b.ik_stretch, ..Default::default() };
    }
    a.update();
    moved
}
fn numbers<const N: usize>(what: &str, v: &Value) -> Result<[f32; N]> {
    let l: Vec<f32> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).filter(|x| x.is_finite()).collect()).unwrap_or_default();
    l.try_into().map_err(|_| Error::invalid(format!("`{what}` needs {N} numbers, not {v}")))
}
/// A point in the world: `[x, y, z]`, an object, or `{"object": "Rig", "bone": "Head"}`.
fn point(s: &mut Session, what: &str, v: &Value) -> Result<Vec3> {
    let (o, b) = match v {
        Value::Array(_) => return Ok(numbers::<3>(what, v)?.into()),
        Value::String(o) => (&**o, ""),
        Value::Object(m) if m.contains_key("object") => (m["object"].as_str().unwrap_or(""), m.get("bone").and_then(|b| b.as_str()).unwrap_or("")),
        _ => return Err(Error::invalid(format!("`{what}` is a point [x, y, z], an object's name or {{\"object\": \"...\", \"bone\": \"...\"}}"))),
    };
    let bone = if b.is_empty() { String::new() } else { let (a, _) = skeleton(&s.doc, o)?; let i = find_bone(&a, b)?; a.bones.get_index(i).unwrap().0.clone() };
    Ok(world_of(s, o, &bone)?.translation.into())
}

fn one(s: &mut Session, a: &mut Posing, i: usize, asked: &str, v: &Value) -> Result<()> {
    let name = a.sk.name(i).to_string();
    // [x, y, z] alone = rotation
    let map = match v {
        Value::Array(_) => [("rotation".to_string(), v.clone())].into_iter().collect(),
        Value::Object(m) => m.clone(),
        _ => return Err(Error::invalid(format!("\"{asked}\": expected angles like {{\"{}\": 30}}, not {v}", a.body.names(i)[0]))),
    };
    let mut angles: Option<[f32; 3]> = None;
    for (k, v) in &map {
        if let Some((n, sign)) = a.body.find(i, k) {
            let x = v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).ok_or_else(|| Error::invalid(format!("\"{asked}\": `{k}` is an angle in degrees, not {v}")))?;
            let now = angles.get_or_insert_with(|| a.body.angles(i, a.turn_of(i)));
            // thumbs do not curl as far as fingers do
            now[n] = x * sign * if a.body.role(i).is_some_and(|r| r.contains("Thumb") && asked.to_lowercase().ends_with("fingers")) { 0.45 } else { 1.0 };
            continue;
        }
        // where the bone is carried to when it does nothing
        let carried = a.sk.carried(i, &a.at);
        let into = |d: Vec3| a.world.inverse().transform_vector3(d);
        match &**k {
            "rotation" => {
                let mode = match a.bone(i).rotation_mode { RotationMode::Quaternion | RotationMode::AxisAngle => RotationMode::Xyz, m => m };
                let e = Vec3::from(numbers::<3>(k, v)?) * std::f32::consts::PI / 180.0;
                let b = a.bone(i);
                if b.rotation_mode == mode { b.rotation_euler = e } else { b.set_rotation(euler_to_quat(e, mode)) }
            }
            "quaternion" => {
                let [w, x, y, z] = numbers::<4>(k, v)?;
                let q = Quat::from_xyzw(x, y, z, w);
                if q.length() < 1e-6 { return Err(Error::invalid(format!("\"{asked}\": the quaternion is zero"))) }
                a.bone(i).set_rotation(q.normalize());
            }
            "location" => a.bone(i).location = numbers::<3>(k, v)?.into(),
            "scale" => a.bone(i).scale = match v.as_f64() { Some(x) => Vec3::splat(x as f32), None => numbers::<3>(k, v)?.into() },
            "move" => {
                let d = into(numbers::<3>(k, v)?.into());
                a.bone(i).location = carried.inverse().transform_vector3(d);
            }
            "direction" => {
                let d = into(numbers::<3>(k, v)?.into()).try_normalize().ok_or_else(|| Error::invalid(format!("\"{asked}\": `direction` is zero")))?;
                let l = carried.inverse().transform_vector3(d).normalize_or(Vec3::Y);
                a.bone(i).set_rotation(arc(Vec3::Y, l));
            }
            "look_at" => {
                let target = a.world.inverse().transform_point3(point(s, k, v)?);
                let place = a.at[i];
                // the head turns around its base but looks from the eyes
                let eyes = a.body.role(i).filter(|r| *r == "head").map_or(Vec3::ZERO, |_| {
                    let e: Vec<Vec3> = ["leftEye", "rightEye"].iter().filter_map(|r| a.body.roles.get(*r)).map(|b| a.arm.bones[*b].head).collect();
                    if e.len() == 2 { a.sk.rest(i).inverse().transform_point3((e[0] + e[1]) / 2.0) } else { Vec3::Y * a.sk.length(i) * 0.5 }
                });
                let [left, front, up] = a.body.directions();
                let in_rest = a.sk.rest(i) * carried.inverse();
                for _ in 0..4 {
                    let from = if eyes == Vec3::ZERO { place.translation.into() } else { a.at[i].transform_point3(eyes) };
                    let Some(d) = in_rest.transform_vector3(target - from).try_normalize() else { break };
                    let q = [(-d.dot(up)).clamp(-1.0, 1.0).asin().to_degrees(), 0.0, d.dot(left).atan2(d.dot(front)).to_degrees()];
                    let turn = match a.body.role(i) {
                        Some(r) if !matches!(r, "head" | "neck" | "leftEye" | "rightEye" | "hips" | "spine" | "chest" | "upperChest") => arc(Vec3::Y, carried.inverse().transform_vector3(target - from).normalize_or(Vec3::Y)),
                        _ => axial(a, i, q),
                    };
                    a.bone(i).set_rotation(turn);
                    a.update();
                }
            }
            _ => {
                let words: Vec<&str> = a.body.names(i).into_iter().chain(["rotation", "quaternion", "location", "move", "scale", "direction", "look_at"]).collect();
                return Err(Error::not_found(&format!("angle of \"{name}\""), k, words));
            }
        }
    }
    if let Some(n) = angles {
        let q = a.body.turn(i, n);
        a.bone(i).set_rotation(q);
    }
    Ok(())
}
/// Shortest turn between two directions, exact for small ones too.
fn arc(a: Vec3, b: Vec3) -> Quat {
    let c = a.cross(b);
    match c.try_normalize() {
        Some(axis) => Quat::from_axis_angle(axis, c.length().atan2(a.dot(b))),
        None if a.dot(b) < 0.0 => Quat::from_axis_angle(a.any_orthonormal_vector(), std::f32::consts::PI),
        None => Quat::IDENTITY,
    }
}
fn axial(a: &Posing, i: usize, deg: [f32; 3]) -> Quat {
    let [left, front, up] = a.body.directions();
    let axes = Quat::from_mat3(&Mat3::from_cols(left, -front, up));
    let [x, y, z] = deg.map(f32::to_radians);
    let rest = rest_turn(&a.sk, i);
    (rest.inverse() * axes * Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * axes.inverse() * rest).normalize()
}

/// What the touched bones look like now.
fn report(s: &mut Session, a: &Posing, bones: &IndexSet<usize>) -> Result<Value> {
    let now = s.range(&[&a.rig], &[a.frame])?.remove(0).remove(0);
    let few: Vec<usize> = bones.iter().copied().filter(|i| bones.len() <= 16 || !a.body.role(*i).is_some_and(is_finger)).collect();
    let v: serde_json::Map<String, Value> = few.into_iter().map(|i| {
        let m = now.matrix_world * now.bones.get(i).copied().unwrap_or(a.at[i]);
        let names = a.body.names(i);
        let q = now.object.pose.bones.get(a.sk.name(i)).map_or(Quat::IDENTITY, |b| b.rotation());
        let angles: serde_json::Map<String, Value> = names.iter().zip(a.body.angles(i, q)).map(|(n, x)| (n.to_string(), json!(round(x, 1)))).collect();
        let mut v = json!({ "tail": place(m.transform_point3(Vec3::Y * a.sk.length(i))) });
        v.as_object_mut().unwrap().extend(angles);
        (a.sk.name(i).to_string(), v)
    }).collect();
    Ok(json!({ "armature": a.rig, "bones": v }))
}
fn round(x: f32, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    let r = (x as f64 * k).round() / k;
    if r == 0.0 { 0.0 } else { r }
}
fn place(p: Vec3) -> Value {
    json!(p.to_array().map(|x| round(x, 3)))
}

/// Bend an arm, leg, tail or neck so that it reaches a point: put the hand on the door handle, the foot on the step.
///
/// `bone` "leftHand" or "rightFoot" moves the wrist or ankle to `target` with the arm or leg; with `touch` the palm or sole goes there. For any other bone its far end reaches the target, bending `chain` bones (default: up to the root). `pole` is where the elbow or knee points. Feet keep their direction, hands follow the arm unless `keep_rotation` says otherwise. The answer says by how much it `misses` when the target is too far away. With `frame` it is keyed.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Reach {
    #[serde(alias = "object")]
    armature: Option<String>,
    bone: String,
    /// world point [x, y, z], object, or {"object": "...", "bone": "..."}
    target: Value,
    chain: Option<usize>,
    /// point or object
    pole: Option<Value>,
    #[serde(default)]
    touch: bool,
    keep_rotation: Option<bool>,
    frame: Option<f32>,
    interpolation: Option<String>,
}
pub(super) fn reach(s: &mut Session, p: Reach) -> Result<Value> {
    let mut a = Posing::new(s, p.armature.as_deref(), p.frame)?;
    let i = find_bone(&a.arm, &p.bone)?;
    let inv = a.world.inverse();
    let target = inv.transform_point3(point(s, "target", &p.target)?);
    let pole = p.pole.as_ref().map(|v| point(s, "pole", v)).transpose()?.map(|p| inv.transform_point3(p));
    let role = a.body.role(i).unwrap_or("").to_string();
    // hands and feet are carried by the limb above them
    let end = role.ends_with("Hand") || role.ends_with("Foot");
    let tip = if end { a.sk.parent(i).unwrap_or(i) } else { i };
    let end = end && tip != i;
    let chain = a.sk.chain(tip, match p.chain { Some(0) => usize::MAX, Some(n) => n, None if end => 2, None => 0 });
    let mut posed = a.at.clone();
    let keep = p.keep_rotation.unwrap_or(role.ends_with("Foot"));
    let was = posed[i];
    // the palm is half a hand further, the sole under the foot
    let contact = |m: &Affine3A| -> Vec3 {
        if !(p.touch && end) { return m.translation.into() }
        let len = a.sk.length(i);
        if role.ends_with("Hand") {
            return m.transform_point3(Vec3::Y * len * 0.8);
        }
        // the ankle's height above the ground, at rest
        let up = a.body.directions()[2];
        let rest = a.sk.rest(i);
        let floor = a.arm.bones.values().map(|b| b.head.dot(up).min(b.tail.dot(up))).fold(f32::INFINITY, f32::min).min(0.0);
        let below = rest.inverse().transform_point3(Vec3::from(rest.translation) - up * (Vec3::from(rest.translation).dot(up) - floor));
        m.transform_point3(below)
    };
    let mut miss = 0.0;
    // the contact point moves with the turn of the hand, so close in on it
    for _ in 0..if p.touch && end { 12 } else { 1 } {
        let off = contact(&posed[i]) - Vec3::from(posed[i].translation);
        a.sk.reach(&chain, target - if end { off } else { Vec3::ZERO }, pole, &mut posed);
        if end && keep {
            let mut m = was;
            m.translation = posed[i].translation;
            a.sk.place(i, m, &mut posed);
        }
        miss = if end { contact(&posed[i]).distance(target) } else { posed[i].transform_point3(Vec3::Y * a.sk.length(i)).distance(target) };
        if miss < 1e-5 { break }
    }
    let mut touched: IndexSet<usize> = chain.iter().copied().collect();
    if end && keep { touched.insert(i); }
    for b in &touched {
        a.take(*b, &posed);
    }
    a.update();
    let keyed = a.store(s, &touched, p.frame.is_some(), p.interpolation.as_deref())?;
    a.warn_constrained(s, &touched);
    let scale = a.world.matrix3.x_axis.length();
    let mut out = report(s, &a, &touched)?;
    out["misses"] = json!(round(miss * scale, 4));
    if miss * scale > 0.01 {
        s.note(format!("the target is {} m out of reach; move the character closer, or lean its spine", round(miss * scale, 3)));
    }
    if !keyed.is_empty() {
        out["keyed"] = json!({ "frame": tidy(a.frame), "bones": keyed.len() });
    }
    Ok(out)
}

/// Back to the rest pose: all bones or some. With `frame` the rest pose is keyed there; keys are not removed (anim.clear does that).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Reset {
    #[serde(alias = "object")]
    armature: Option<String>,
    bones: Option<Names>,
    frame: Option<f32>,
}
pub(super) fn reset(s: &mut Session, p: Reset) -> Result<Value> {
    let mut a = Posing::new(s, p.armature.as_deref(), p.frame)?;
    let only = some_bones(&a, p.bones.as_ref())?;
    let before = a.pose.clone();
    let mut touched: IndexSet<usize> = rest_all(&mut a).into_iter().collect();
    if let Some(l) = only {
        for i in touched.iter().filter(|i| !l.contains(*i)) {
            a.pose.bones[a.sk.name(*i)] = before.bones[a.sk.name(*i)].clone();
        }
        touched.retain(|i| l.contains(i));
        if p.frame.is_some() { touched.extend(l) }
    } else if p.frame.is_some() {
        // a rest pose is a pose: key everything that moves in this animation
        for path in paths_of(&s.doc, Kind::Object, &a.rig) {
            touched.extend(props::split_bone(&path).and_then(|(b, _)| a.sk.find(b)));
        }
    }
    let keyed = a.store(s, &touched, p.frame.is_some(), None)?;
    Ok(json!({ "armature": a.rig, "reset": touched.len(), "keyed": keyed.len() }))
}
fn some_bones(a: &Posing, names: Option<&Names>) -> Result<Option<IndexSet<usize>>> {
    let Some(names) = names else { return Ok(None) };
    let mut out = IndexSet::new();
    for n in names.list() {
        if n.contains('*') {
            out.extend((0..a.arm.bones.len()).filter(|i| matches(n, a.sk.name(*i))));
        } else {
            out.extend(bones_of(a, n)?);
        }
    }
    Ok(Some(out))
}

/// Where the bones are: head and tail in the world, the angles pose.set uses, and lengths. Fingers are left out unless you name them in `bones` (patterns work: `"*Index*"`).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Info {
    #[serde(alias = "object")]
    armature: Option<String>,
    bones: Option<Names>,
    frame: Option<f32>,
}
pub(super) fn info(s: &mut Session, p: Info) -> Result<Value> {
    let a = Posing::new(s, p.armature.as_deref(), p.frame)?;
    let list: Vec<usize> = match some_bones(&a, p.bones.as_ref())? {
        Some(l) => l.into_iter().collect(),
        None => a.sk.order().iter().copied().filter(|i| !a.body.role(*i).is_some_and(is_finger)).collect(),
    };
    let has_roles = !a.body.roles.is_empty();
    let bones: serde_json::Map<String, Value> = list.iter().take(200).map(|&i| {
        let m = a.world * a.shown[i];
        let mut v = json!({ "head": place(m.translation.into()), "tail": place(m.transform_point3(Vec3::Y * a.sk.length(i))) });
        let o = v.as_object_mut().unwrap();
        if let Some(r) = a.body.role(i).filter(|r| r.to_lowercase() != a.sk.name(i).to_lowercase()) {
            o.insert("human".into(), json!(r));
        }
        if !has_roles || p.bones.is_some() {
            o.insert("parent".into(), json!(a.sk.parent(i).map(|p| a.sk.name(p))));
            o.insert("length".into(), json!(round(a.sk.length(i), 4)));
        }
        // what one sees, constraints and all
        let (l, q, c) = a.sk.channels(i, &a.shown[i], &a.shown);
        for (n, x) in a.body.names(i).iter().zip(a.body.angles(i, q)) {
            o.insert(n.to_string(), json!(round(x, 1)));
        }
        if p.bones.is_some() {
            o.insert("rotation".into(), json!(quat_to_euler(q, RotationMode::Xyz).to_array().map(|x| round(x.to_degrees(), 1))));
        }
        if l.length() > 1e-4 { o.insert("location".into(), place(l)); }
        if !c.abs_diff_eq(Vec3::ONE, 1e-3) { o.insert("scale".into(), place(c)); }
        if let Some(b) = a.pose.bones.get(a.sk.name(i)).filter(|b| !b.constraints.is_empty()) {
            o.insert("constraints".into(), json!(b.constraints.iter().map(super::constraint::describe).collect::<Result<Vec<_>>>().unwrap_or_default()));
        }
        (a.sk.name(i).to_string(), v)
    }).collect();
    let b = a.shown.iter().enumerate().fold(Aabb::EMPTY, |mut b, (i, m)| {
        let m = a.world * *m;
        b.add(m.translation.into());
        b.add(m.transform_point3(Vec3::Y * a.sk.length(i)));
        b
    });
    let mut out = json!({ "armature": a.rig, "frame": tidy(a.frame), "bones": bones, "count": a.arm.bones.len() });
    if !b.is_empty() { out["bounds"] = json!([place(b.min), place(b.max)]) }
    if list.len() > 200 { out["not_shown"] = json!(list.len() - 200) }
    if !a.arm.expressions.is_empty() { out["expressions"] = json!(a.arm.expressions.keys().collect::<Vec<_>>()) }
    Ok(out)
}

/// Copy a pose to another armature or another frame. Between characters bones match by name or human bone; arms and legs point the same way even if one rests in a T-pose and the other with its arms down.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct CopyPose {
    from: Option<String>,
    /// default: the same armature
    to: Option<Names>,
    bones: Option<Names>,
    /// frame to read
    frame: Option<f32>,
    /// key the pose at this frame
    to_frame: Option<f32>,
}
pub(super) fn copy(s: &mut Session, p: CopyPose) -> Result<Value> {
    let a = Posing::new(s, p.from.as_deref(), p.frame)?;
    let only = some_bones(&a, p.bones.as_ref())?;
    if p.to.is_none() && p.to_frame.is_none() {
        return Err(Error::invalid("say where the pose goes: `to` another armature, or `to_frame`"));
    }
    let targets = match &p.to { Some(n) => s.targets(Some(n))?, None => vec![a.rig.clone()] };
    let mut out = vec![];
    for t in targets {
        let mut b = Posing::new(s, Some(&t), p.to_frame)?;
        let same = std::sync::Arc::ptr_eq(&a.arm, &b.arm);
        let mut touched = IndexSet::new();
        for &g in &b.sk.order().to_vec() {
            let f = if same { Some(g) } else { a.sk.find(b.sk.name(g)).or_else(|| a.body.roles.get(b.body.role(g)?).copied()) };
            let Some(f) = f.filter(|f| only.as_ref().is_none_or(|o| o.contains(f))) else { continue };
            let src = a.pose.bones.get(a.sk.name(f)).cloned().unwrap_or_default();
            let known = b.pose.bones.contains_key(b.sk.name(g));
            let (l, r) = if same { (Quat::IDENTITY, Quat::IDENTITY) } else { bridge(&a.sk, &a.body, f, &b.sk, &b.body, g) };
            // at rest here is not always at rest there
            let still = src.matrix_basis() == Mat4::IDENTITY && (l * r).w.abs() > 1.0 - 1e-6;
            if still && !known && p.to_frame.is_none() { continue }
            let k = tall(&b.arm) / tall(&a.arm).max(1e-6);
            let to = b.bone(g);
            to.set_rotation((l * src.rotation() * r).normalize());
            to.scale = src.scale;
            to.location = if same { src.location } else { l * src.location * k };
            touched.insert(g);
        }
        let keyed = b.store(s, &touched, p.to_frame.is_some(), None)?;
        out.push(json!({ "armature": b.rig, "bones": touched.len(), "keyed": keyed.len() }));
    }
    Ok(json!({ "copied": out }))
}

/// Swap the left and right side of a pose. With `bones` only the other side changes: `["LeftUpperArm", "LeftLowerArm"]` gives the right arm the mirrored pose of the left one.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Mirror {
    #[serde(alias = "object")]
    armature: Option<String>,
    bones: Option<Names>,
    frame: Option<f32>,
}
pub(super) fn mirror(s: &mut Session, p: Mirror) -> Result<Value> {
    let mut a = Posing::new(s, p.armature.as_deref(), p.frame)?;
    let pairs = partners(&a.arm);
    let from: Vec<usize> = match some_bones(&a, p.bones.as_ref())? { Some(l) => l.into_iter().collect(), None => (0..pairs.len()).collect() };
    let before = Pose { bones: a.pose.bones.clone(), ..a.pose.clone() };
    let mut touched = IndexSet::new();
    for i in from {
        let to = pairs[i];
        if !before.bones.contains_key(a.sk.name(i)) && !before.bones.contains_key(a.sk.name(to)) { continue }
        let src = before.bones.get(a.sk.name(i)).cloned().unwrap_or_default();
        let (q, l) = (mirror_turn(&a.sk, i, to, src.rotation()), mirror_move(&a.sk, i, to, src.location));
        let b = a.bone(to);
        (b.location, b.scale) = (l, src.scale);
        b.set_rotation(q);
        touched.insert(to);
    }
    a.update();
    let keyed = a.store(s, &touched, p.frame.is_some(), None)?;
    let mut out = report(s, &a, &touched)?;
    if !keyed.is_empty() { out["keyed"] = json!({ "frame": tidy(a.frame), "bones": keyed.len() }) }
    Ok(out)
}

pub(super) fn register(r: &mut Registry) {
    r.op("pose.set", set);
    r.op("pose.reach", reach);
    r.op("pose.reset", reset);
    r.op("pose.info", info).read_only();
    r.op("pose.copy", copy);
    r.op("pose.mirror", mirror);
}
