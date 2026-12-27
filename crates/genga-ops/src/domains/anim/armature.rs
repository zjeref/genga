//! Armatures: adding, editing, binding.

use super::{body, moves::skeleton, presets, sides::other_side, weights};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

/// One bone. Without `head` it starts at the end of its parent and stays attached to it.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub(super) struct BoneSpec {
    name: String,
    parent: Option<String>,
    /// [x, y, z] in the armature's space
    head: Option<Vec3Param>,
    tail: Option<Vec3Param>,
    /// instead of `tail`: `length` along `direction`
    length: Option<f32>,
    direction: Option<Vec3Param>,
    /// degrees
    roll: Option<f32>,
    /// instead of `roll`: where the bone's Z axis looks
    z_axis: Option<Vec3Param>,
    connect: Option<bool>,
    /// false = never moves a mesh (controls, IK targets)
    deform: Option<bool>,
}
type Vec3Param = [f32; 3];
fn finite(what: &str, v: Vec3Param) -> Result<Vec3> {
    let v = Vec3::from(v);
    if v.is_finite() { Ok(v) } else { Err(Error::invalid(format!("{what}: {v} is not finite"))) }
}
fn add_bones(a: &mut Armature, specs: &[BoneSpec]) -> Result<Vec<String>> {
    for (i, s) in specs.iter().enumerate() {
        if s.name.trim().is_empty() || a.bones.contains_key(&s.name) || specs[..i].iter().any(|o| o.name == s.name) {
            return Err(Error::invalid(format!("bone name \"{}\" is {}", s.name, if s.name.trim().is_empty() { "empty" } else { "there twice" })));
        }
    }
    // parents may come later in the list
    let mut todo: Vec<&BoneSpec> = specs.iter().collect();
    let mut out = vec![];
    while !todo.is_empty() {
        let before = todo.len();
        let mut later = vec![];
        for s in todo {
            let mut above = s.parent.clone();
            let parent = match &mut above {
                Some(p) => match a.bones.get(p) {
                    Some(b) => Some(b.clone()),
                    None if specs.iter().any(|o| o.name == *p) => {
                        later.push(s);
                        continue;
                    }
                    // a standard human name
                    None => {
                        let (n, b) = body::find_bone(a, p).ok().and_then(|i| a.bones.get_index(i)).ok_or_else(|| Error::not_found("parent bone", p, a.bones.keys().chain(specs.iter().map(|s| &s.name)).map(|k| &**k)))?;
                        *p = n.clone();
                        Some(b.clone())
                    }
                },
                None => None,
            };
            let head = match (s.head, &parent) {
                (Some(h), _) => finite("head", h)?,
                (None, Some(p)) => p.tail,
                (None, None) => Vec3::ZERO,
            };
            let tail = match (s.tail, s.length, s.direction) {
                (Some(t), None, None) => finite("tail", t)?,
                (Some(_), ..) => return Err(Error::invalid(format!("bone \"{}\": give either `tail` or `length` and `direction`", s.name))),
                (None, l, d) => {
                    let along = parent.as_ref().map_or(Vec3::Z, |p| (p.tail - p.head).normalize_or(Vec3::Z));
                    let d = d.map(|d| finite("direction", d)).transpose()?.map_or(Some(along), |d| d.try_normalize()).ok_or_else(|| Error::invalid(format!("bone \"{}\": `direction` is zero", s.name)))?;
                    head + d * l.unwrap_or_else(|| parent.as_ref().map_or(1.0, |p| p.length()))
                }
            };
            if head.distance(tail) < 1e-5 {
                return Err(Error::invalid(format!("bone \"{}\" has no length: head and tail are both {head}", s.name)));
            }
            let mut b = Bone { parent: above, head, tail, use_deform: s.deform.unwrap_or(true), ..Default::default() };
            b.use_connect = match (s.connect, &parent) {
                (Some(true), Some(p)) => {
                    b.head = p.tail;
                    true
                }
                (Some(true), None) => return Err(Error::invalid(format!("bone \"{}\" has no parent to connect to", s.name))),
                (c, p) => c.unwrap_or(s.head.is_none() && p.is_some()),
            };
            b.roll = match (s.roll, s.z_axis) {
                (Some(r), _) => r.to_radians(),
                (None, Some(z)) => b.roll_for_z(finite("z_axis", z)?),
                _ => 0.0,
            };
            a.bones.insert(s.name.clone(), b);
            out.push(s.name.clone());
        }
        if later.len() == before {
            return Err(Error::invalid(format!("bones {} are each other's parents", later.iter().map(|s| &*s.name).collect::<Vec<_>>().join(", "))));
        }
        todo = later;
    }
    Ok(out)
}

/// Add a skeleton: a `preset`, or your own `bones`.
///
/// Presets: `human` (standard humanoid bones like "LeftUpperArm" that poses, walks and mocap know, T-pose, `height` in metres; `heads` tall: 7.5 adult, 6 anime, 3 chibi; `arms_down` 45 = A-pose), `chain` (`count` bones over `length` metres along `direction`, or joints at `points`: ropes, tails, tentacles),
/// `quadruped` and `bird`. They face -Y and stand on the ground. Then armature.bind the mesh and pose it with pose.set.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    name: Option<String>,
    preset: Option<String>,
    bones: Option<Vec<BoneSpec>>,
    location: Option<Vec3Param>,
    /// metres
    height: Option<f32>,
    heads: Option<f32>,
    arms_down: Option<f32>,
    /// default true
    fingers: Option<bool>,
    count: Option<usize>,
    length: Option<f32>,
    direction: Option<Vec3Param>,
    points: Option<Vec<Vec3Param>>,
}
pub(super) fn add(s: &mut Session, p: Add) -> Result<Value> {
    let size = |default: f32| {
        let h = p.height.unwrap_or(default);
        if h > 0.0 && h < 1e5 { Ok(h) } else { Err(Error::invalid(format!("`height` {h} should be above 0"))) }
    };
    let preset = p.preset.as_deref().map(|p| p.trim().to_lowercase());
    let mut a = match preset.as_deref() {
        Some("human" | "humanoid" | "person" | "character") => {
            let heads = p.heads.unwrap_or(7.5);
            if !(1.5..=12.0).contains(&heads) {
                return Err(Error::invalid(format!("`heads` {heads} should be between 1.5 and 12")));
            }
            presets::human(size(1.7)?, heads, p.arms_down.unwrap_or(0.0).clamp(-90.0, 90.0), p.fingers.unwrap_or(true))
        }
        Some("chain" | "tail" | "rope" | "tentacle") => {
            let points: Vec<Vec3> = match &p.points {
                Some(l) => l.iter().map(|v| finite("points", *v)).collect::<Result<_>>()?,
                None => {
                    let n = p.count.unwrap_or(4);
                    if !(1..=1000).contains(&n) {
                        return Err(Error::invalid("`count` should be between 1 and 1000"));
                    }
                    let d = finite("direction", p.direction.unwrap_or([0.0, 0.0, 1.0]))?.try_normalize().ok_or_else(|| Error::invalid("`direction` is zero"))?;
                    let l = p.length.or(p.height).unwrap_or(1.0);
                    (0..=n).map(|i| d * l * i as f32 / n as f32).collect()
                }
            };
            if points.len() < 2 || points.windows(2).any(|w| w[0].distance(w[1]) < 1e-5) {
                return Err(Error::invalid("a chain needs at least two different points"));
            }
            presets::chain(&points, "Bone")
        }
        Some("quadruped" | "dog" | "cat" | "horse") => presets::quadruped(size(if preset.as_deref() == Some("horse") { 1.6 } else { 0.6 })?),
        Some("bird") => presets::bird(size(0.3)?),
        Some(n) => return Err(Error::not_found("preset", n, ["human", "chain", "quadruped", "bird"])),
        None if p.bones.is_none() => return Err(Error::invalid("pass `preset` (human, chain, quadruped, bird) or `bones`: [{\"name\": \"Root\", \"head\": [0, 0, 0], \"tail\": [0, 0, 1]}, ...]")),
        None => Armature::default(),
    };
    add_bones(&mut a, p.bones.as_deref().unwrap_or(&[]))?;
    if a.humanoid.is_empty() {
        a.humanoid = body::guess_roles(&a);
    }
    let name = p.name.as_deref().unwrap_or(match preset.as_deref() { Some("human" | "humanoid" | "person" | "character") => "Rig", _ => "Armature" });
    let data = s.doc.add_armature(name, a);
    let at = finite("location", p.location.unwrap_or_default())?;
    let object = s.doc.add_object(name, Object { location: at, show_in_front: true, ..Object::new(ObjectData::Armature(data.clone())) });
    s.doc.selection.objects = [object.clone()].into_iter().collect();
    s.doc.selection.active = Some(object.clone());
    let a = s.doc.armature(&data)?;
    let human = !a.humanoid.is_empty();
    let mut v = json!({ "object": object, "bones": a.bones.len() });
    if a.bones.len() <= 30 || !human {
        v["names"] = json!(a.bones.keys().take(100).collect::<Vec<_>>());
    } else {
        v["names"] = json!(a.humanoid.iter().filter(|(r, _)| !is_finger(r)).map(|(_, b)| b).collect::<Vec<_>>());
        v["fingers"] = json!("LeftThumb.., LeftIndex.., LeftMiddle.., LeftRing.., LeftLittle + Proximal, Intermediate, Distal (thumb: Metacarpal, Proximal, Distal); same for Right");
    }
    if human {
        v["humanoid"] = json!(true);
    }
    Ok(v)
}
pub(super) fn is_finger(role: &str) -> bool {
    ["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| role.contains(f))
}

/// Move a bone's ends: both with `by`, or each on its own.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct Shift {
    head: Option<Vec3Param>,
    tail: Option<Vec3Param>,
    /// move both ends by this
    by: Option<Vec3Param>,
    /// degrees
    roll: Option<f32>,
    z_axis: Option<Vec3Param>,
    /// new parent; "" = none
    parent: Option<String>,
    connect: Option<bool>,
    deform: Option<bool>,
}
/// Change a skeleton at rest: `add` bones, `move` them, `rename` or `remove` them. Bones attached to a moved tail go along; children of a removed bone go to its parent. Renaming fixes keys, constraints and vertex groups.
///
/// `mirror`: do the same on the other side ("Left..." and "Right...", ".L" and ".R"; +X is left), and make bones that are missing there.
/// `humanoid` says which bone plays which standard human bone, `{"leftHand": "Palm_L"}`, or `"guess"` from the names.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    object: Option<String>,
    #[serde(default)]
    add: Vec<BoneSpec>,
    /// bone name -> changes
    #[serde(default, rename = "move", alias = "set")]
    shift: BTreeMap<String, Shift>,
    /// old name -> new name
    #[serde(default)]
    rename: BTreeMap<String, String>,
    #[serde(default)]
    remove: Vec<String>,
    #[serde(default)]
    mirror: bool,
    humanoid: Option<Value>,
}
pub(super) fn edit(s: &mut Session, p: Edit) -> Result<Value> {
    let object = s.target(p.object.as_deref())?;
    skeleton(&s.doc, &object)?;
    let ObjectData::Armature(data) = s.doc.object(&object)?.data.clone() else { unreachable!() };
    let mut a = (**s.doc.armature(&data)?).clone();
    let find = |a: &Armature, n: &str| body::find_bone(a, n).map(|i| a.bones.get_index(i).unwrap().0.clone());
    let flip = |v: Vec3| vec3(-v.x, v.y, v.z);
    let mut touched = IndexSet::new();

    let new = add_bones(&mut a, &p.add)?;
    touched.extend(new.iter().cloned());
    for (n, m) in &p.shift {
        let n = find(&a, n)?;
        let mut b = a.bones[&n].clone();
        let (h, t) = (b.head, b.tail);
        if let Some(d) = m.by {
            let d = finite("by", d)?;
            (b.head, b.tail) = (h + d, t + d);
        }
        if let Some(v) = m.head { b.head = finite("head", v)? }
        if let Some(v) = m.tail { b.tail = finite("tail", v)? }
        if b.length() < 1e-5 {
            return Err(Error::invalid(format!("bone \"{n}\" would have no length")));
        }
        if let Some(q) = &m.parent {
            b.parent = if q.is_empty() { None } else { Some(find(&a, q)?) };
            b.use_connect &= b.parent.is_some();
        }
        // the bone keeps its look when it swings: same roll as measured from where its Z axis was
        let z = Quat::from_rotation_arc((t - h).normalize_or(Vec3::Z), (b.tail - b.head).normalize_or(Vec3::Z)) * (a.bones[&n].rest_rotation() * Vec3::Z);
        b.roll = match (m.roll, m.z_axis) {
            (Some(r), _) => r.to_radians(),
            (None, Some(z)) => b.roll_for_z(finite("z_axis", z)?),
            _ => b.roll_for_z(z),
        };
        if let Some(d) = m.deform { b.use_deform = d }
        if let Some(c) = m.connect {
            b.use_connect = c && b.parent.is_some();
            if let Some(q) = b.parent.as_ref().filter(|_| b.use_connect) { b.head = a.bones[q].tail }
        }
        // glued joints move together
        if b.use_connect && b.head != h && m.connect.is_none() {
            if let Some(q) = b.parent.clone() { a.bones[&q].tail = b.head }
        }
        for c in a.bones.values_mut().filter(|c| c.use_connect && c.parent.as_ref() == Some(&n)) {
            c.head = b.tail;
        }
        a.bones[&n] = b;
        touched.insert(n);
    }
    if p.mirror {
        let sided: Vec<String> = if touched.is_empty() { a.bones.keys().cloned().collect() } else { touched.iter().cloned().collect() };
        for n in sided {
            let Some(o) = other_side(&n) else { continue };
            if touched.contains(&o) || (touched.is_empty() && a.bones[&n].head.x < 0.0) {
                continue;
            }
            let b = a.bones[&n].clone();
            let mut c = Bone { head: flip(b.head), tail: flip(b.tail), parent: b.parent.as_ref().map(|q| other_side(q).filter(|q| a.bones.contains_key(q) || touched.contains(q)).unwrap_or_else(|| q.clone())), ..b.clone() };
            c.roll = c.roll_for_z(flip(b.rest_rotation() * Vec3::Z));
            a.bones.insert(o, c);
        }
    }
    let mut removed = vec![];
    for n in &p.remove {
        let list: Vec<String> = if n.contains('*') { a.bones.keys().filter(|b| matches(n, b)).cloned().collect() } else { vec![find(&a, n)?] };
        for n in list {
            let b = a.bones.shift_remove(&n).unwrap();
            for c in a.bones.values_mut().filter(|c| c.parent.as_ref() == Some(&n)) {
                c.parent = b.parent.clone();
                c.use_connect = false;
            }
            a.humanoid.retain(|_, v| *v != n);
            a.springs.iter_mut().for_each(|s| s.bones.retain(|b| *b != n));
            removed.push(n);
        }
    }
    a.springs.retain(|s| !s.bones.is_empty());
    if let Some(l) = a.bones.keys().find(|n| {
        let mut b = &a.bones[*n];
        (0..=a.bones.len()).all(|_| b.parent.as_ref().and_then(|p| a.bones.get(p)).map(|p| b = p).is_some())
    }) {
        return Err(Error::invalid(format!("bone \"{l}\" would be its own ancestor")));
    }
    match &p.humanoid {
        Some(Value::String(g)) if matches!(&**g, "guess" | "auto") => {
            a.humanoid = body::guess_roles(&a);
            if a.humanoid.is_empty() {
                s.note("the bone names say nothing about a human; pass `humanoid`: {\"hips\": \"...\", \"leftHand\": \"...\"}");
            }
        }
        Some(Value::Object(m)) => {
            for (r, b) in m {
                let role = HUMAN_BONES.iter().find(|h| h.eq_ignore_ascii_case(r)).ok_or_else(|| Error::not_found("human bone", r, HUMAN_BONES.iter().copied()))?;
                match b.as_str() {
                    Some(b) => drop(a.humanoid.insert(role.to_string(), find(&a, b)?)),
                    None => drop(a.humanoid.shift_remove(*role)),
                }
            }
        }
        Some(v) => return Err(Error::invalid(format!("`humanoid` is \"guess\" or {{\"leftHand\": \"bone name\"}}, not {v}"))),
        None => {}
    }
    let mut renamed = vec![];
    for (old, new) in &p.rename {
        let old = find(&a, old)?;
        if a.bones.contains_key(new) || new.is_empty() {
            return Err(Error::invalid(format!("cannot rename \"{old}\" to \"{new}\": {}", if new.is_empty() { "the name is empty" } else { "there is such a bone" })));
        }
        renamed.push((old, new.clone()));
    }
    for (old, new) in &renamed {
        let (i, _, b) = a.bones.shift_remove_full(old).unwrap();
        a.bones.shift_insert(i, new.clone(), b);
        let fix = |n: &mut String| if n == old { *n = new.clone() };
        a.bones.values_mut().filter_map(|b| b.parent.as_mut()).for_each(fix);
        a.humanoid.values_mut().for_each(fix);
        for s in &mut a.springs {
            s.bones.iter_mut().for_each(fix);
            s.colliders.iter_mut().for_each(|c| fix(&mut c.bone));
        }
        a.expressions.values_mut().flat_map(|e| &mut e.bones).for_each(|b| fix(&mut b.bone));
    }
    let count = a.bones.len();
    *s.doc.armature_mut(&data)? = a;
    let users: Vec<String> = s.doc.objects.iter().filter(|(_, o)| o.data == ObjectData::Armature(data.clone())).map(|(n, _)| n.clone()).collect();
    if !renamed.is_empty() || !removed.is_empty() {
        follow_names(&mut s.doc, &users, &renamed, &removed)?;
    }
    Ok(json!({ "object": object, "bones": count, "added": new, "removed": removed }))
}
/// Everything that names a bone of these armature objects follows its new name.
fn follow_names(doc: &mut Doc, rigs: &[String], renamed: &[(String, String)], removed: &[String]) -> Result<()> {
    let is_rig = |n: &Option<String>| n.as_ref().is_some_and(|n| rigs.contains(n));
    let new = |b: &str| renamed.iter().find(|(o, _)| o == b).map(|(_, n)| n.clone());
    let path = |p: &str| -> Option<String> {
        let (b, f) = props::split_bone(p)?;
        Some(format!("pose.bones[{}].{f}", props::quote(&new(b)?)))
    };
    let mut meshes = IndexSet::new();
    let mut actions: IndexSet<String> = IndexSet::new();
    let names: Vec<String> = doc.objects.keys().cloned().collect();
    for n in names {
        let o = doc.object(&n)?;
        let deformed = o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if is_rig(object)));
        if let (true, ObjectData::Mesh(m)) = (deformed, &o.data) {
            meshes.insert(m.clone());
        }
        let mut c = (**o).clone();
        let fix = |k: &mut ConstraintKind| {
            use ConstraintKind::*;
            match k {
                CopyLocation { target, subtarget, .. } | CopyRotation { target, subtarget, .. } | CopyScale { target, subtarget, .. } | CopyTransforms { target, subtarget, .. } | LimitDistance { target, subtarget, .. }
                | TrackTo { target, subtarget, .. } | DampedTrack { target, subtarget, .. } | LockedTrack { target, subtarget, .. } | StretchTo { target, subtarget, .. } | ChildOf { target, subtarget, .. } | Floor { target, subtarget, .. } => {
                    if let Some(b) = new(subtarget).filter(|_| is_rig(target)) { *subtarget = b }
                }
                Ik { target, subtarget, pole_target, pole_subtarget, .. } => {
                    if let Some(b) = new(subtarget).filter(|_| is_rig(target)) { *subtarget = b }
                    if let Some(b) = new(pole_subtarget).filter(|_| is_rig(pole_target)) { *pole_subtarget = b }
                }
                Armature { targets } => for t in targets {
                    if let Some(b) = new(&t.subtarget).filter(|_| is_rig(&t.target)) { t.subtarget = b }
                }
                _ => {}
            }
        };
        c.constraints.iter_mut().for_each(|x| fix(&mut x.kind));
        c.pose.bones.values_mut().flat_map(|b| &mut b.constraints).for_each(|x| fix(&mut x.kind));
        if is_rig(&c.parent) {
            if let Some(b) = c.parent_bone.as_deref().and_then(new) { c.parent_bone = Some(b) }
        }
        for v in c.animation.drivers.iter_mut().flat_map(|d| &mut d.variables) {
            if let Some(b) = new(&v.bone).filter(|_| rigs.contains(&v.id)) { v.bone = b }
            if let Some(b) = new(&v.bone2).filter(|_| rigs.contains(&v.id2)) { v.bone2 = b }
            if let Some(q) = path(&v.data_path).filter(|_| rigs.contains(&v.id)) { v.data_path = q }
        }
        if rigs.contains(&n) {
            c.pose.bones.retain(|b, _| !removed.contains(b));
            c.pose.bones = c.pose.bones.into_iter().map(|(k, v)| (new(&k).unwrap_or(k), v)).collect();
            c.animation.drivers.iter_mut().for_each(|d| if let Some(q) = path(&d.data_path) { d.data_path = q });
            actions.extend(c.animation.action.iter().cloned());
            for s in c.animation.nla_tracks.iter_mut().flat_map(|t| &mut t.strips) {
                s.bones.iter_mut().for_each(|b| if let Some(x) = new(b) { *b = x });
                actions.insert(s.action.clone());
            }
        }
        if c != **o {
            *doc.object_mut(&n)? = c;
        }
    }
    for a in actions {
        if doc.action(&a).is_ok_and(|x| x.fcurves.iter().any(|f| path(&f.data_path).is_some())) {
            doc.action_mut(&a)?.fcurves.iter_mut().for_each(|f| if let Some(q) = path(&f.data_path) { f.data_path = q });
        }
    }
    for m in meshes {
        if doc.mesh(&m)?.vertex_groups.iter().any(|g| new(g).is_some()) {
            doc.mesh_mut(&m)?.vertex_groups.iter_mut().for_each(|g| if let Some(x) = new(g) { *g = x });
        }
    }
    Ok(())
}

/// Make a skeleton move meshes: weights for every vertex, the armature modifier, and the armature as parent.
///
/// `auto` (default) works for bodies and their clothes: weights spread like heat from the nearest bone inside the body, so legs and arms do not pull on each other.
/// `rigid`: every separate part of a mesh follows one bone whole (robots, armour, toys). `envelope`: by distance alone. `keep`: use the vertex groups that are there.
/// `empty`: a vertex group without vertices for every bone, to fill by hand. The meshes have to stand where the bones are at rest.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Bind {
    armature: Option<String>,
    objects: Names,
    /// auto, rigid, envelope, keep or empty
    method: Option<String>,
    /// only these bones
    bones: Option<Vec<String>>,
    /// bones per vertex, default 4, at most 8
    max_influences: Option<usize>,
    /// make the armature the parent (default true)
    parent: Option<bool>,
    /// keep the volume of strongly twisted joints
    #[serde(default)]
    preserve_volume: bool,
}
pub(super) fn bind(s: &mut Session, p: Bind) -> Result<Value> {
    let rig = super::pose::rig_name(s, p.armature.as_deref())?;
    let (a, _) = skeleton(&s.doc, &rig)?;
    let method = match p.method.as_deref().unwrap_or("auto").to_lowercase().as_str() {
        "auto" | "automatic" | "heat" => weights::Method::Heat,
        "rigid" | "parts" => weights::Method::Rigid,
        "envelope" => weights::Method::Envelope,
        "keep" | "none" => weights::Method::Keep,
        "empty" => weights::Method::Empty,
        m => return Err(Error::not_found("method", m, ["auto", "rigid", "envelope", "keep", "empty"])),
    };
    let only: Option<Vec<usize>> = p.bones.as_ref().map(|l| l.iter().map(|b| body::find_bone(&a, b)).collect::<Result<_>>()).transpose()?;
    let use_bones: Vec<usize> = (0..a.bones.len()).filter(|i| only.as_ref().map_or(a.bones[*i].use_deform, |o| o.contains(i))).collect();
    if use_bones.is_empty() {
        return Err(Error::invalid(format!("no bone of \"{rig}\" deforms meshes")));
    }
    let objects: Vec<String> = s.targets(Some(&p.objects))?.into_iter().filter(|n| *n != rig).collect();
    let to_rig = s.matrix_world(&rig)?.inverse();
    let mut parts = vec![];
    for n in &objects {
        let m = s.doc.mesh_of(n)?.clone();
        parts.push(weights::Part { to_rig: to_rig * s.matrix_world(n)?, mesh: m });
    }
    let max = p.max_influences.unwrap_or(4).clamp(1, 8);
    let found = if matches!(method, weights::Method::Keep | weights::Method::Empty) { None } else { Some(weights::weights(&a, &use_bones, &parts, method, max, true, None)) };
    let mut out = vec![];
    let mut seen: IndexMap<String, usize> = IndexMap::new();
    for (i, n) in objects.iter().enumerate() {
        let ObjectData::Mesh(data) = s.doc.object(n)?.data.clone() else { continue };
        if let Some(w) = found.as_ref().map(|f| &f[i]) {
            if let Some(j) = seen.insert(data.clone(), i) {
                s.note(format!("\"{n}\" and \"{}\" share the mesh \"{data}\"; the weights of the last one count", objects[j]));
            }
            if w.far {
                s.note(format!("\"{n}\" is not where the bones of \"{rig}\" are; check its place and size"));
            }
            write_groups(s.doc.mesh_mut(&data)?, &a, &w.rows);
        } else if method == weights::Method::Empty {
            let m = s.doc.mesh_mut(&data)?;
            write_groups(m, &a, &vec![vec![]; m.vert_count()]);
            m.vertex_groups.extend(use_bones.iter().map(|b| a.bones.get_index(*b).unwrap().0.clone()));
        } else if !s.doc.mesh(&data)?.vertex_groups.iter().any(|g| a.bones.contains_key(g)) {
            s.note(format!("\"{n}\" has no vertex group named like a bone of \"{rig}\""));
        }
        if p.parent.unwrap_or(true) && s.doc.object(n)?.parent.as_deref() != Some(&*rig) && !s.doc.with_descendants(n).contains(&rig) {
            let world = s.matrix_world(n)?;
            let o = s.doc.object_mut(n)?;
            (o.parent, o.parent_bone, o.matrix_parent_inverse) = (Some(rig.clone()), None, Mat4::IDENTITY);
            s.set_matrix_world(n, world)?;
        }
        let o = s.doc.object_mut(n)?;
        let kind = ModifierKind::Armature { object: Some(rig.clone()), use_vertex_groups: true, use_deform_preserve_volume: p.preserve_volume };
        match o.modifiers.iter_mut().find(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if object.is_none() || object.as_ref() == Some(&rig))) {
            Some(m) => m.kind = kind,
            None => {
                // bend first, then make it smooth
                let at = o.modifiers.iter().position(|m| matches!(m.kind, ModifierKind::Subsurf { .. })).unwrap_or(o.modifiers.len());
                o.modifiers.insert(at, Modifier::new(kind));
            }
        }
        let m = s.doc.mesh_of(n)?;
        let used: IndexSet<u32> = m.deform.weights.iter().filter(|w| w.weight > 0.0).map(|w| w.group).collect();
        out.push(json!({ "object": n, "verts": m.vert_count(), "bones": used.iter().filter(|g| m.vertex_groups.get(**g as usize).is_some_and(|g| a.bones.contains_key(g))).count() }));
    }
    Ok(json!({ "armature": rig, "bound": out }))
}
/// Weights of the `auto` method for meshes that stand where `rig` is at rest, without changing anything.
/// `hands`: it may hold things in its hands.
pub(crate) fn skin(s: &mut Session, rig: &str, objects: &[String], hands: bool, fixed: Option<&[Vec<u32>]>) -> Result<Vec<weights::Weights>> {
    let (a, _) = skeleton(&s.doc, rig)?;
    let to_rig = s.matrix_world(rig)?.inverse();
    let mut parts = vec![];
    for n in objects {
        parts.push(weights::Part { to_rig: to_rig * s.matrix_world(n)?, mesh: s.doc.mesh_of(n)?.clone() });
    }
    let bones: Vec<usize> = (0..a.bones.len()).filter(|i| a.bones[*i].use_deform).collect();
    Ok(weights::weights(&a, &bones, &parts, weights::Method::Heat, 4, hands, fixed))
}
/// Replace the groups of the armature's bones; other groups of the mesh stay.
pub(crate) fn write_groups(m: &mut Mesh, a: &Armature, rows: &[Vec<(u32, f32)>]) {
    let n = m.vert_count();
    let old = m.deform.to_rows(n);
    let keep: Vec<Option<u32>> = {
        let mut next = 0;
        m.vertex_groups.iter().map(|g| (!a.bones.contains_key(g)).then(|| { next += 1; next - 1 })).collect()
    };
    let mut names: Vec<String> = m.vertex_groups.iter().filter(|g| !a.bones.contains_key(*g)).cloned().collect();
    let mut used: Vec<u32> = rows.iter().flatten().map(|w| w.0).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    used.sort();
    let index: IndexMap<u32, u32> = used.iter().enumerate().map(|(i, b)| (*b, (names.len() + i) as u32)).collect();
    names.extend(used.iter().map(|b| a.bones.get_index(*b as usize).unwrap().0.clone()));
    let new: Vec<Vec<VertWeight>> = rows.iter().zip(old).map(|(r, o)| {
        let mut out: Vec<VertWeight> = o.into_iter().filter_map(|w| Some(VertWeight { group: (*keep.get(w.group as usize)?)?, weight: w.weight })).collect();
        out.extend(r.iter().map(|(b, w)| VertWeight { group: index[b], weight: *w }));
        out
    }).collect();
    m.vertex_groups = names;
    m.deform = Deform::from_rows(&new);
}

pub(super) fn register(r: &mut Registry) {
    r.op("armature.add", add);
    r.op("armature.edit", edit);
    r.op("armature.bind", bind);
}
