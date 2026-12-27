//! Constraints of objects and bones.

use super::{channel::tidy, moves::{bone_name, skeleton, track_axis}};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

struct About {
    ty: &'static str,
    what: &'static str,
    target: bool,
    /// one line for each setting beyond the common ones
    settings: &'static [(&'static str, &'static str)],
}
const AXES: &str = "X, Y, Z, -X, -Y or -Z";
const LIMITS: &[(&str, &str)] = &[("min", "[x, y, z], null = no limit"), ("max", "[x, y, z], null = no limit"), ("min_x, max_x, min_y, ...", "one side of one axis")];
const TURN_LIMITS: &[(&str, &str)] = &[("min", "[x, y, z] in degrees, null = no limit"), ("max", "[x, y, z] in degrees, null = no limit"), ("min_x, max_x, min_y, ...", "one side of one axis, degrees")];
const USE_AXES: (&str, &str) = ("use_x, use_y, use_z", "which axes to copy");
const INVERT: (&str, &str) = ("invert_x, invert_y, invert_z", "copy these the other way round");
const MIX: &str = "REPLACE, or BEFORE / AFTER: on top of the own one, as if the target were its parent / its child";
const ABOUT: &[About] = &[
    About { ty: "COPY_LOCATION", what: "stay where the target is", target: true, settings: &[USE_AXES, INVERT, ("use_offset", "add the own location instead of losing it")] },
    About { ty: "COPY_ROTATION", what: "turn like the target", target: true, settings: &[USE_AXES, INVERT, ("mix_mode", "REPLACE, ADD (the angles), BEFORE or AFTER the own rotation")] },
    About { ty: "COPY_SCALE", what: "be as big as the target", target: true, settings: &[USE_AXES, ("use_offset", "multiply the own scale instead of losing it"), ("power", "2 = twice as strong, 0.5 = half")] },
    About { ty: "COPY_TRANSFORMS", what: "same place, turn and size as the target", target: true, settings: &[("mix_mode", MIX)] },
    About { ty: "LIMIT_LOCATION", what: "never leave a box", target: false, settings: LIMITS },
    About { ty: "LIMIT_ROTATION", what: "never turn further than this, like a door or a knee", target: false, settings: TURN_LIMITS },
    About { ty: "LIMIT_SCALE", what: "never get smaller or bigger than this", target: false, settings: LIMITS },
    About { ty: "LIMIT_DISTANCE", what: "stay within a distance of the target, like a dog on a lead", target: true, settings: &[("distance", "metres; default: the distance now"), ("limit_mode", "INSIDE, OUTSIDE or ONSURFACE")] },
    About { ty: "TRACK_TO", what: "look at the target and stay upright: cameras, eyes, turrets", target: true, settings: &[("track_axis", AXES), ("up_axis", AXES)] },
    About { ty: "DAMPED_TRACK", what: "point one axis at the target by the shortest turn", target: true, settings: &[("track_axis", AXES)] },
    About { ty: "LOCKED_TRACK", what: "turn around one axis only to face the target, like a weathercock", target: true, settings: &[("track_axis", AXES), ("lock_axis", "X, Y or Z: the axis it turns around")] },
    About { ty: "STRETCH_TO", what: "stretch along Y until it reaches the target, like rubber or a piston", target: true, settings: &[("rest_length", "metres; 0 = the length at rest"), ("bulge", "how much it gets thinner when it gets longer"), ("keep_axis", "SWING_Y: the shortest turn, PLANE_X or PLANE_Z: that axis stays in its plane")] },
    About { ty: "FOLLOW_PATH", what: "sit on a curve; anim.path sets this up with keys", target: true, settings: &[("offset_factor", "0..1 along the curve; animate this"), ("use_curve_follow", "turn with the curve"), ("forward_axis", AXES), ("up_axis", AXES)] },
    About { ty: "CHILD_OF", what: "a parent that can be switched on and off by keying `influence`: pick up, carry, put down", target: true, settings: &[("inverse_matrix", "leave out to stay in place now")] },
    About { ty: "IK", what: "bones only: bend the chain so that the tail of this bone reaches the target", target: true, settings: &[("chain_count", "bones in the chain; 0 = up to the root. Default 2 for a human's lower arm or leg"), ("pole_target", "object the elbow or knee points to"), ("pole_subtarget", "a bone of it"), ("pole_angle", "degrees; leave out to have it found"), ("use_rotation", "the last bone also turns like the target"), ("use_stretch", "bones with ik_stretch may get longer")] },
    About { ty: "FLOOR", what: "never sink below the target", target: true, settings: &[("offset", "metres above it")] },
    About { ty: "SHRINKWRAP", what: "stick to the surface of the target mesh", target: true, settings: &[("distance", "above the surface, in the units of the target (metres unless it is scaled)"), ("wrap_mode", "ON_SURFACE, INSIDE or OUTSIDE (only kept on that side), OUTSIDE_SURFACE or ABOVE_SURFACE (always on it, distance outside)")] },
    About { ty: "ARMATURE", what: "follow several bones or objects at once, like skin does", target: false, settings: &[("targets", "[{target, subtarget (bone), weight, inverse_matrix}]; without inverse_matrix it stays in place now")] },
];
fn about(ty: &str) -> Result<&'static About> {
    let n = ty.trim().to_uppercase().replace([' ', '-'], "_");
    let n = match &*n { "INVERSE_KINEMATICS" => "IK", "LOOK_AT" => "TRACK_TO", "PARENT" => "CHILD_OF", n => n };
    ABOUT.iter().find(|a| a.ty == n).ok_or_else(|| Error::not_found("constraint type", ty, ConstraintKind::TYPES.iter().copied()))
}

/// What constraints there are, or with `type` everything about one: settings, defaults, choices.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Types {
    #[serde(rename = "type")]
    ty: Option<String>,
}
pub(super) fn types(_s: &mut Session, p: Types) -> Result<Value> {
    let Some(ty) = p.ty else {
        return Ok(ABOUT.iter().map(|a| (a.ty.to_string(), json!(a.what))).collect::<serde_json::Map<_, _>>().into());
    };
    let a = about(&ty)?;
    let mut defaults = plain(&ConstraintKind::from_type(a.ty)?)?;
    ["type", "target", "subtarget", "inverse_matrix", "pole_target", "pole_subtarget"].iter().for_each(|k| drop(defaults.shift_remove(*k)));
    let settings: serde_json::Map<String, Value> = a.settings.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
    Ok(json!({ "type": a.ty, "what": a.what, "needs_target": a.target, "settings": settings, "defaults": defaults,
        "common": { "influence": "0..1, can be keyed: constraints[\"Name\"].influence", "owner_space": "WORLD, LOCAL; for bones also POSE, LOCAL_WITH_PARENT", "target_space": "as owner_space", "head_tail": "bone targets: 0 = head, 1 = tail" } }))
}

/// Settings as JSON, angles in degrees and empty names left out.
fn plain(k: &ConstraintKind) -> Result<serde_json::Map<String, Value>> {
    let Value::Object(mut m) = serde_json::to_value(k)? else { unreachable!() };
    let deg = |v: &mut Value| if let Some(x) = v.as_f64() { *v = json!(tidy(x.to_degrees() as f32)) };
    if matches!(k, ConstraintKind::LimitRotation { .. }) {
        m.iter_mut().filter_map(|(_, v)| v.as_array_mut()).flatten().for_each(deg);
    }
    if let Some(v) = m.get_mut("pole_angle") {
        deg(v);
    }
    m.retain(|_, v| !v.is_null() && *v != json!(""));
    Ok(m)
}
pub(super) fn describe(c: &Constraint) -> Result<Value> {
    let mut m = plain(&c.kind)?;
    m.shift_remove("inverse_matrix");
    let mut v = json!({ "name": c.name });
    let o = v.as_object_mut().unwrap();
    o.extend(m);
    if c.influence != 1.0 { o.insert("influence".into(), json!(tidy(c.influence))); }
    if c.mute { o.insert("mute".into(), json!(true)); }
    if c.owner_space != Space::World { o.insert("owner_space".into(), json!(c.owner_space)); }
    if c.target_space != Space::World { o.insert("target_space".into(), json!(c.target_space)); }
    if c.head_tail != 0.0 { o.insert("head_tail".into(), json!(c.head_tail)); }
    Ok(v)
}
fn space(s: &str) -> Result<Space> {
    let n = s.trim().to_uppercase().replace([' ', '-'], "_");
    serde_json::from_value(json!(n)).map_err(|_| Error::not_found("space", s, ["WORLD", "LOCAL", "LOCAL_WITH_PARENT", "POSE", "LOCAL_OWNER_ORIENT"]))
}

/// Put settings into a constraint, by Blender's names, with angles in degrees.
fn apply(c: &mut Constraint, settings: &serde_json::Map<String, Value>) -> Result<()> {
    let Value::Object(mut m) = serde_json::to_value(&c.kind)? else { unreachable!() };
    let turn = matches!(c.kind, ConstraintKind::LimitRotation { .. });
    let scale = if turn { std::f32::consts::PI / 180.0 } else { 1.0 };
    let number = |k: &str, v: &Value| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).ok_or_else(|| Error::invalid(format!("`{k}` should be a number, not {v}")));
    let limits = m.contains_key("min") && m.contains_key("max");
    // `use_min_x` after `min_x`, whatever the order of the call
    let mut list: Vec<(&String, &Value)> = settings.iter().collect();
    list.sort_by_key(|(k, _)| k.starts_with("use_m"));
    for (k, v) in list {
        match &**k {
            "influence" => c.influence = number(k, v)?.clamp(0.0, 1.0),
            "mute" => c.mute = v.as_bool().ok_or_else(|| Error::invalid("`mute` is true or false"))?,
            "head_tail" => c.head_tail = number(k, v)?.clamp(0.0, 1.0),
            "owner_space" | "target_space" => {
                let sp = space(v.as_str().ok_or_else(|| Error::invalid(format!("`{k}` is a name like \"LOCAL\"")))?)?;
                *(if k == "owner_space" { &mut c.owner_space } else { &mut c.target_space }) = sp;
            }
            "min" | "max" if limits => {
                let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| Error::invalid(format!("`{k}` is [x, y, z]; use null where there is no limit")))?;
                m[k] = a.iter().map(|x| if x.is_null() { Ok(Value::Null) } else { Ok(json!(number(k, x)? * scale)) }).collect::<Result<Value>>()?;
            }
            _ if limits && k.trim_start_matches("use_").split_once('_').is_some_and(|(s, a)| matches!(s, "min" | "max") && matches!(a, "x" | "y" | "z")) => {
                let (side, axis) = k.trim_start_matches("use_").split_once('_').unwrap();
                let slot = &mut m[side][(axis.as_bytes()[0] - b'x') as usize];
                if k.starts_with("use_") {
                    match v.as_bool() {
                        Some(true) if slot.is_null() => *slot = json!(0.0),
                        Some(false) => *slot = Value::Null,
                        Some(true) => {}
                        None => return Err(Error::invalid(format!("`{k}` is true or false"))),
                    }
                } else {
                    *slot = if v.is_null() { Value::Null } else { json!(number(k, v)? * scale) };
                }
            }
            "track_axis" | "up_axis" | "lock_axis" | "forward_axis" if m.contains_key(k) => m[k] = serde_json::to_value(track_axis(v.as_str().ok_or_else(|| Error::invalid(format!("`{k}` is one of {AXES}")))?)?)?,
            "limit_mode" if m.contains_key(k) => m[k] = json!(format!("LIMITDIST_{}", v.as_str().unwrap_or("").to_uppercase().trim_start_matches("LIMITDIST_"))),
            "pole_angle" if m.contains_key(k) => m[k] = json!(number(k, v)?.to_radians()),
            _ if m.contains_key(k) && k != "type" => m[k] = v.clone(),
            _ => {
                let mut names: Vec<&str> = m.keys().map(|k| &**k).filter(|k| !matches!(*k, "type")).chain(["influence", "mute", "owner_space", "target_space", "head_tail"]).collect();
                if limits {
                    names.extend(["min_x", "max_x", "min_y", "max_y", "min_z", "max_z"]);
                }
                return Err(Error::not_found(&format!("{} setting", c.kind.label()), k, names));
            }
        }
    }
    let label = c.kind.label();
    c.kind = serde_json::from_value(m.into()).map_err(|e| Error::invalid(format!("{label}: {e}; constraint.types {{\"type\": \"...\"}} lists the settings")))?;
    if let ConstraintKind::LimitLocation { min, max } | ConstraintKind::LimitRotation { min, max } | ConstraintKind::LimitScale { min, max } = &c.kind {
        if let Some(i) = (0..3).find(|i| matches!((min[*i], max[*i]), (Some(a), Some(b)) if a > b)) {
            return Err(Error::invalid(format!("{label}: the minimum of {} is above its maximum", ["x", "y", "z"][i])));
        }
    }
    Ok(())
}

/// Tie an object or bone to another one: look at it, copy it, follow it, reach for it with a hand.
///
/// `bone` is the bone that gets the constraint, `target_bone` a bone of the target armature. constraint.types lists the types and their `settings` (degrees). Without other settings TRACK_TO points a camera's lens, and the front (-Y) of anything else. CHILD_OF keeps the object where it is now. On bones, limits work in LOCAL space unless told otherwise. An IK pole angle is found by itself.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    /// one or more objects
    #[serde(alias = "objects")]
    object: Option<Names>,
    #[serde(rename = "type")]
    ty: String,
    target: Option<String>,
    bone: Option<String>,
    #[serde(alias = "subtarget")]
    target_bone: Option<String>,
    name: Option<String>,
    /// 0..1
    influence: Option<f32>,
    owner_space: Option<String>,
    target_space: Option<String>,
    #[serde(default)]
    settings: serde_json::Map<String, Value>,
}
pub(super) fn add(s: &mut Session, mut p: Add) -> Result<Value> {
    let a = about(&p.ty)?;
    if let Some(t) = &p.target {
        s.doc.object(t).map_err(|e| Error::invalid(format!("{e}. The target is another object; an empty made with object.add will do")))?;
    } else if a.target && !p.settings.contains_key("target") {
        return Err(Error::invalid(format!("{} needs `target`, the object to {}", a.ty, a.what)));
    }
    if let Some(b) = &mut p.target_bone {
        *b = bone_name(&s.doc, p.target.as_deref().unwrap_or(""), b)?;
    }
    if a.ty == "IK" && p.bone.is_none() {
        return Err(Error::invalid("IK goes on a bone: pass `bone`, the last one of the chain (the lower arm, not the hand)"));
    }
    let objects = s.targets(p.object.as_ref())?;
    let before = s.scene_warnings();
    let mut out = vec![];
    for n in objects {
        if p.target.as_deref() == Some(&*n) && (p.bone.is_none() || p.target_bone.is_none()) {
            return Err(Error::invalid(format!("\"{n}\" cannot be its own target")));
        }
        let mut c = Constraint::new(ConstraintKind::from_type(a.ty)?);
        let eye = matches!(s.doc.object(&n)?.data, ObjectData::Camera(_) | ObjectData::Light(_));
        let bone = p.bone.as_ref().map(|b| bone_name(&s.doc, &n, b)).transpose()?;
        let human = match &bone {
            Some(b) => {
                let (arm, _) = skeleton(&s.doc, &n)?;
                arm.humanoid.iter().any(|(r, h)| h == b && matches!(&**r, "leftLowerArm" | "rightLowerArm" | "leftLowerLeg" | "rightLowerLeg"))
            }
            None => false,
        };
        // defaults that do what one expects of this owner
        match &mut c.kind {
            ConstraintKind::TrackTo { track_axis, up_axis, .. } => (*track_axis, *up_axis) = match (&p.bone, eye) {
                (Some(_), _) => (TrackAxis::Y, TrackAxis::Z),
                (None, true) => (TrackAxis::NegativeZ, TrackAxis::Y),
                (None, false) => (TrackAxis::NegativeY, TrackAxis::Z),
            },
            ConstraintKind::DampedTrack { track_axis, .. } if p.bone.is_none() => *track_axis = if eye { TrackAxis::NegativeZ } else { TrackAxis::NegativeY },
            ConstraintKind::LockedTrack { track_axis, lock_axis, .. } => (*track_axis, *lock_axis) = if p.bone.is_some() { (TrackAxis::Z, TrackAxis::Y) } else { (TrackAxis::NegativeY, TrackAxis::Z) },
            ConstraintKind::FollowPath { forward_axis, up_axis, .. } => (*forward_axis, *up_axis) = if eye { (TrackAxis::NegativeZ, TrackAxis::Y) } else { (TrackAxis::NegativeY, TrackAxis::Z) },
            ConstraintKind::LimitLocation { .. } | ConstraintKind::LimitRotation { .. } | ConstraintKind::LimitScale { .. } if p.bone.is_some() => c.owner_space = Space::Local,
            ConstraintKind::Ik { chain_count, .. } if human => *chain_count = 2,
            _ => {}
        }
        let mut set = p.settings.clone();
        let mut also = |k: &str, v: Option<Value>| if let Some(v) = v { set.insert(k.into(), v); };
        also("target", p.target.clone().map(Value::from));
        also("subtarget", p.target_bone.clone().map(Value::from));
        also("influence", p.influence.map(|x| json!(x)));
        also("owner_space", p.owner_space.clone().map(Value::from));
        also("target_space", p.target_space.clone().map(Value::from));
        apply(&mut c, &set)?;
        check_targets(&s.doc, &c)?;
        complete(s, &n, bone.as_deref(), &mut c, &set)?;
        if matches!(c.kind, ConstraintKind::FollowPath { .. }) && s.doc.object(&n)?.location.length() > 1e-4 {
            s.note(format!("\"{n}\" keeps its own location on top of the path; set it to 0 to sit on the curve"));
        }
        let list = stack(&mut s.doc, &n, bone.as_deref())?;
        c.name = unique_name(p.name.as_deref().unwrap_or(c.kind.label()), |x| list.iter().any(|c| c.name == x));
        list.push(c.clone());
        let mut v = json!({ "object": n, "constraint": describe(&c)? });
        if let Some(b) = &bone {
            v["bone"] = json!(b);
        }
        out.push(v);
    }
    for w in s.scene_warnings().into_iter().filter(|w| !before.contains(w)) {
        s.note(w);
    }
    for v in &mut out {
        v["now"] = place(s, v["object"].as_str().unwrap(), v["bone"].as_str())?;
    }
    Ok(if out.len() == 1 { out.remove(0) } else { json!({ "added": out }) })
}
fn check_targets(doc: &Doc, c: &Constraint) -> Result<()> {
    for (o, b) in c.kind.targets() {
        doc.object(o)?;
        if !b.is_empty() {
            let (a, _) = skeleton(doc, o)?;
            a.bones.get(b).ok_or_else(|| Error::not_found("bone", b, a.bones.keys().map(|k| &**k)))?;
        }
        match (&c.kind, &doc.object(o)?.data) {
            (ConstraintKind::FollowPath { .. }, ObjectData::Curve(_)) | (ConstraintKind::Shrinkwrap { .. }, ObjectData::Mesh(_)) => {}
            (ConstraintKind::FollowPath { .. }, _) => return Err(Error::invalid(format!("\"{o}\" is not a curve"))),
            (ConstraintKind::Shrinkwrap { .. }, _) => return Err(Error::invalid(format!("\"{o}\" is not a mesh"))),
            _ => {}
        }
    }
    Ok(())
}
/// Settings that are measured in the scene when the caller leaves them out.
fn complete(s: &mut Session, object: &str, bone: Option<&str>, c: &mut Constraint, given: &serde_json::Map<String, Value>) -> Result<()> {
    match &mut c.kind {
        ConstraintKind::ChildOf { target: Some(t), subtarget, inverse_matrix } if !given.contains_key("inverse_matrix") => {
            *inverse_matrix = Mat4::from(world_of(s, t, subtarget)?.inverse());
        }
        ConstraintKind::Armature { targets } => {
            if targets.is_empty() {
                return Err(Error::invalid("an ARMATURE constraint needs \"settings\": {\"targets\": [{\"target\": \"Rig\", \"subtarget\": \"Hand.L\", \"weight\": 1}]}"));
            }
            for (i, t) in targets.iter_mut().enumerate() {
                if let Some(o) = t.target.as_deref().filter(|_| given.get("targets").is_none_or(|g| g[i].get("inverse_matrix").is_none())) {
                    t.inverse_matrix = Mat4::from(world_of(s, o, &t.subtarget)?.inverse());
                }
            }
        }
        ConstraintKind::LimitDistance { target: Some(t), subtarget, distance, .. } if !given.contains_key("distance") => {
            let (a, b) = (world_of(s, t, subtarget)?, world_of(s, object, bone.unwrap_or(""))?);
            *distance = (a.translation - b.translation).length();
        }
        ConstraintKind::Ik { pole_target: Some(p), pole_subtarget, pole_angle, chain_count, .. } if !given.contains_key("pole_angle") => {
            let (_, sk) = skeleton(&s.doc, object)?;
            let world = s.matrix_world(object)?;
            let pole = world.inverse().transform_point3(world_of(s, p, pole_subtarget)?.translation.into());
            let tip = sk.find(bone.unwrap_or("")).ok_or_else(|| Error::invalid("IK needs a bone"))?;
            *pole_angle = natural_pole_angle(&sk, tip, *chain_count as usize, pole);
        }
        _ => {}
    }
    Ok(())
}
/// The angle between the first bone's X axis and the side its elbow sticks out to at rest, so
/// that the elbow points to the pole.
pub(super) fn natural_pole_angle(s: &genga_eval::Skeleton, tip: usize, count: usize, pole: Vec3) -> f32 {
    let chain = s.chain(tip, if count == 0 { usize::MAX } else { count });
    let m = s.rest(chain[0]);
    let root = Vec3::from(m.translation);
    let end = s.rest(tip).transform_point3(Vec3::Y * s.length(tip));
    let axis = (end - root).normalize_or(Vec3::Y);
    let off = |p: Vec3| (p - root) - axis * (p - root).dot(axis);
    let elbow = chain[1..].iter().map(|b| off(s.rest(*b).translation.into())).max_by(|a, b| a.length_squared().total_cmp(&b.length_squared())).unwrap_or(Vec3::ZERO);
    let side = if elbow.length() > 0.005 * (end - root).length() { elbow } else { off(pole) };
    side.dot(m.matrix3.z_axis.into()).atan2(side.dot(m.matrix3.x_axis.into()))
}
/// World matrix of an object, or of a bone at its head.
pub(super) fn world_of(s: &mut Session, object: &str, bone: &str) -> Result<Affine3A> {
    let m = s.matrix_world(object)?;
    if bone.is_empty() {
        return Ok(m);
    }
    let (_, sk) = skeleton(&s.doc, object)?;
    let i = sk.find(bone).ok_or_else(|| Error::not_found("bone", bone, sk.order().iter().map(|b| sk.name(*b))))?;
    let e = s.eval();
    Ok(m * e.objects.get(object).and_then(|o| o.bones.get(i).copied()).unwrap_or(sk.rest(i)))
}
fn place(s: &mut Session, object: &str, bone: Option<&str>) -> Result<Value> {
    let m = world_of(s, object, bone.unwrap_or(""))?;
    let (_, q, at) = m.to_scale_rotation_translation();
    Ok(json!({ "location": at.to_array().map(tidy), "rotation": quat_to_euler(q, RotationMode::Xyz).to_array().map(|x| tidy(x.to_degrees())) }))
}
fn stack<'a>(doc: &'a mut Doc, object: &str, bone: Option<&str>) -> Result<&'a mut Vec<Constraint>> {
    if let Some(b) = bone {
        let (a, _) = skeleton(doc, object)?;
        a.bones.get(b).ok_or_else(|| Error::not_found("bone", b, a.bones.keys().map(|k| &**k)))?;
        return Ok(&mut doc.object_mut(object)?.pose.bones.entry(b.into()).or_default().constraints);
    }
    Ok(&mut doc.object_mut(object)?.constraints)
}
fn position(list: &[Constraint], owner: &str, name: &str) -> Result<usize> {
    let by_type = || {
        let ty = about(name).ok()?.ty;
        let mut hits = list.iter().enumerate().filter(|(_, c)| serde_json::to_value(&c.kind).is_ok_and(|v| v["type"] == ty));
        hits.next().map(|(i, _)| i).filter(|_| hits.next().is_none())
    };
    list.iter().position(|c| c.name == name).or_else(by_type).ok_or_else(|| {
        if list.is_empty() { Error::invalid(format!("\"{owner}\" has no constraints; for a bone's constraints pass `bone`")) } else { Error::not_found("constraint", name, list.iter().map(|c| &*c.name)) }
    })
}

/// Change a constraint: `influence`, `mute`, `target` and any of its settings (degrees). To switch it over time key
/// `constraints["Name"].influence` with anim.key.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Set {
    object: Option<String>,
    bone: Option<String>,
    /// its name, or its type if there is only one of that type
    constraint: String,
    target: Option<String>,
    #[serde(alias = "subtarget")]
    target_bone: Option<String>,
    influence: Option<f32>,
    mute: Option<bool>,
    owner_space: Option<String>,
    target_space: Option<String>,
    /// new name
    name: Option<String>,
    /// place in the stack, 0 = first; constraints work in this order
    index: Option<usize>,
    #[serde(default)]
    settings: serde_json::Map<String, Value>,
}
pub(super) fn set(s: &mut Session, p: Set) -> Result<Value> {
    let object = s.target(p.object.as_deref())?;
    let bone = p.bone.map(|b| bone_name(&s.doc, &object, &b)).transpose()?;
    let bone = bone.as_deref();
    let list = stack(&mut s.doc, &object, bone)?;
    let mut at = position(list, bone.unwrap_or(&object), &p.constraint)?;
    let mut c = list[at].clone();
    let target_bone = match &p.target_bone {
        Some(b) if !b.is_empty() => {
            let old = c.kind.targets().first().map(|t| t.0.to_string());
            Some(bone_name(&s.doc, p.target.as_deref().or(old.as_deref()).unwrap_or(""), b)?)
        }
        b => b.clone(),
    };
    let mut set = p.settings;
    let mut also = |k: &str, v: Option<Value>| if let Some(v) = v { set.insert(k.into(), v); };
    also("target", p.target.map(Value::from));
    also("subtarget", target_bone.map(Value::from));
    also("influence", p.influence.map(|x| json!(x)));
    also("mute", p.mute.map(Value::from));
    also("owner_space", p.owner_space.map(Value::from));
    also("target_space", p.target_space.map(Value::from));
    apply(&mut c, &set)?;
    check_targets(&s.doc, &c)?;
    if set.contains_key("pole_target") {
        complete(s, &object, bone, &mut c, &set)?;
    }
    let list = stack(&mut s.doc, &object, bone)?;
    let old = c.name.clone();
    if let Some(n) = p.name {
        c.name = unique_name(&n, |x| x != old && list.iter().any(|c| c.name == x));
    }
    let new = c.name.clone();
    list[at] = c.clone();
    if let Some(i) = p.index {
        let c = list.remove(at);
        at = i.min(list.len());
        list.insert(at, c);
    }
    if new != old {
        // keys on it follow the new name
        let head = bone.map_or(String::new(), |b| format!("pose.bones[{}].", props::quote(b)));
        let (a, b) = (format!("{head}constraints[{}].", props::quote(&old)), format!("{head}constraints[{}].", props::quote(&new)));
        let anim = s.doc.object(&object)?.animation.clone();
        for act in anim.action.iter().chain(anim.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action))) {
            if s.doc.action(act).is_ok_and(|x| x.fcurves.iter().any(|f| f.data_path.starts_with(&a))) {
                s.doc.action_mut(act)?.fcurves.iter_mut().filter(|f| f.data_path.starts_with(&a)).for_each(|f| f.data_path = f.data_path.replacen(&a, &b, 1));
            }
        }
        s.doc.object_mut(&object)?.animation.drivers.iter_mut().filter(|d| d.data_path.starts_with(&a)).for_each(|d| d.data_path = d.data_path.replacen(&a, &b, 1));
    }
    let now = place(s, &object, bone)?;
    Ok(json!({ "object": object, "constraint": describe(&c)?, "index": at, "now": now }))
}

/// Remove a constraint, or all of them. With `keep` the object or bone stays where the constraint had put it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    #[serde(alias = "objects")]
    object: Option<Names>,
    bone: Option<String>,
    /// names or types; default: all
    constraint: Option<Names>,
    #[serde(default)]
    keep: bool,
}
pub(super) fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let mut gone = vec![];
    for n in s.targets(p.object.as_ref())? {
        let world = s.matrix_world(&n)?;
        let e = s.eval();
        let bone = p.bone.as_ref().map(|b| bone_name(&s.doc, &n, b)).transpose()?;
        let list = stack(&mut s.doc, &n, bone.as_deref())?;
        let at: Vec<usize> = match &p.constraint {
            Some(names) => names.list().iter().map(|c| position(list, bone.as_deref().unwrap_or(&n), c)).collect::<Result<_>>()?,
            None => (0..list.len()).collect(),
        };
        let mut i = 0;
        list.retain(|c| {
            i += 1;
            let out = at.contains(&(i - 1));
            if out {
                gone.push(c.name.clone());
            }
            !out
        });
        if !p.keep || at.is_empty() {
            continue;
        }
        match &bone {
            None => s.set_matrix_world(&n, world)?,
            Some(b) => {
                let (_, mut sk) = skeleton(&s.doc, &n)?;
                let posed: Vec<Affine3A> = e.objects.get(&n).map(|o| o.bones.to_vec()).unwrap_or_default();
                let now = s.doc.scene.frame_current;
                sk.express(&s.range(&[&n], &[now])?[0][0].object.expressions);
                if let Some(i) = sk.find(b).filter(|i| *i < posed.len()) {
                    let (l, r, c) = sk.channels(i, &posed[i], &posed);
                    let pb = s.doc.object_mut(&n)?.pose.bones.entry(b.clone()).or_default();
                    (pb.location, pb.scale) = (l, c);
                    pb.set_rotation(r);
                }
            }
        }
    }
    Ok(json!({ "removed": gone }))
}

pub(super) fn register(r: &mut Registry) {
    r.op("constraint.add", add);
    r.op("constraint.set", set);
    r.op("constraint.remove", remove);
    r.op("constraint.types", types).read_only();
}
