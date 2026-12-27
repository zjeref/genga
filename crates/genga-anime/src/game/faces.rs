//! What the face does in a clip: it blinks, narrows its eyes for a blow and shouts, closes them for ever.
//! The names are those of VRM: "blink", "angry", "aa".

use super::*;

/// When, how many seconds after that, and how much: the begin, a mark or the end of the clip.
type Keys = &'static [(&'static str, f32, f32)];
/// Which clips, which expression.
const FACES: &[(&str, &str, Keys)] = &[
    ("blow", "angry", &[("begin", 0.0, 0.0), ("hit", -0.25, 0.9), ("hit", 0.2, 0.8), ("end", 0.0, 0.0)]),
    ("blow", "blink", &[("begin", 0.0, 0.0), ("hit", -0.2, 0.3), ("hit", 0.12, 0.35), ("end", -0.1, 0.0)]),
    ("blow", "aa", &[("begin", 0.0, 0.0), ("hit", -0.14, 0.05), ("hit", -0.02, 0.85), ("hit", 0.16, 0.6), ("hit", 0.42, 0.0)]),
    ("hurt", "angry", &[("begin", 0.0, 0.0), ("hurt", 0.05, 0.6), ("end", 0.0, 0.0)]),
    ("hurt", "blink", &[("begin", 0.0, 0.0), ("hurt", 0.02, 0.85), ("hurt", 0.18, 0.5), ("end", -0.1, 0.0)]),
    ("hurt", "aa", &[("begin", 0.0, 0.0), ("hurt", 0.03, 0.7), ("hurt", 0.2, 0.35), ("end", -0.1, 0.0)]),
    ("die", "angry", &[("begin", 0.0, 0.0), ("hurt", 0.05, 0.6), ("fall", 0.1, 0.0)]),
    ("die", "blink", &[("begin", 0.0, 0.0), ("hurt", 0.02, 0.8), ("hurt", 0.2, 0.45), ("fall", -0.05, 0.6), ("fall", 0.3, 1.0)]),
    ("die", "aa", &[("begin", 0.0, 0.0), ("hurt", 0.03, 0.8), ("fall", 0.0, 0.6), ("fall", 0.45, 0.2)]),
    ("wave", "happy", &[("begin", 0.0, 0.0), ("begin", 0.35, 0.7), ("end", -0.35, 0.7), ("end", 0.0, 0.0)]),
    ("cheer", "happy", &[("begin", 0.0, 0.9)]),
    ("cheer", "aa", &[("begin", 0.0, 0.45)]),
    ("dance", "happy", &[("begin", 0.0, 0.5)]),
];
/// All that a clip may move: each clip says something about each, so that no face of the clip before stays.
pub const USED: [&str; 4] = ["blink", "angry", "happy", "aa"];

/// The expressions of a clip: pictures from its start, and how much.
pub fn face(t: &Take, fps: f32) -> Vec<(&'static str, Vec<(f32, f32)>)> {
    let end = (t.frames.len() - 1) as f32;
    let mark = |w: &str| match w { "begin" => Some(0.0), "end" => Some(end), w => t.marks.iter().find(|m| m.what == w).map(|m| m.at) };
    let has = |w: &str| mark(w).is_some();
    // what happens in it says more than its name
    let kind = if has("hurt") && has("fall") { "die" } else if has("hurt") { "hurt" } else if has("hit") { "blow" } else { &*t.name };
    USED.iter().map(|e| {
        let mut keys: Vec<(f32, f32)> = vec![];
        for (at, after, v) in FACES.iter().filter(|f| f.0 == kind && f.1 == *e).flat_map(|f| f.2) {
            let Some(at) = mark(at) else { continue };
            let at = (at + after * fps).round().clamp(0.0, end);
            // in a short clip the later key counts
            keys.retain(|k| k.0 < at);
            keys.push((at, *v));
        }
        if kind == "talk" && *e == "aa" { keys = speech(end, fps) }
        if *e == "blink" && t.loops && keys.is_empty() { keys = blinks(&t.name, end, fps) }
        if keys.is_empty() { keys.push((0.0, 0.0)) }
        (*e, keys)
    }).collect()
}
/// Shut in a twentieth of a second, open again in a tenth; now and then, never like a clock.
fn blinks(name: &str, end: f32, fps: f32) -> Vec<(f32, f32)> {
    let mut r = Rng::new(name.bytes().fold(7, |a: u64, b| a.wrapping_mul(31).wrapping_add(b as u64)));
    // a step is over before anybody would blink
    if end / fps < 1.8 { return vec![] }
    let n = (end / fps / 1.9).round() as usize;
    let mut keys = vec![(0.0, 0.0)];
    for i in 0..n {
        let early = if i % 2 == 0 { 0.1 } else { 0.55 };
        let at = ((i as f32 + early + 0.3 * r.f32()) / n as f32 * end).round();
        let (shut, open) = ((0.06 * fps).round().max(1.0), (0.13 * fps).round().max(2.0));
        if at <= keys.last().unwrap().0 || at + shut + open + 1.0 >= end { continue }
        keys.extend([(at, 0.0), (at + shut, 1.0), (at + shut + 1.0, 1.0), (at + shut + 1.0 + open, 0.0)]);
    }
    keys.push((end, 0.0));
    keys
}
/// A mouth that says something nobody hears: syllables, and a rest after some of them.
fn speech(end: f32, fps: f32) -> Vec<(f32, f32)> {
    let mut r = Rng::new(11);
    let mut keys = vec![(0.0, 0.0)];
    let mut at = 0.1 * fps;
    while at + 0.3 * fps < end {
        for _ in 0..2 + r.index(4) {
            if at + 0.25 * fps >= end { break }
            keys.push(((at + 0.08 * fps).round(), 0.25 + 0.45 * r.f32()));
            at += (0.15 + 0.07 * r.f32()) * fps;
            keys.push((at.round(), 0.05));
        }
        at += (0.12 + 0.35 * r.f32()) * fps;
        keys.push((at.round(), 0.0));
    }
    keys.retain({ let mut last = -1.0; move |k| { let ok = k.0 > last; if ok { last = k.0 } ok } });
    keys.push((end, 0.0));
    keys
}

/// Where the face of a skeleton is: in its own expressions, or in the shape keys of a mesh that hangs on it.
pub enum Where {
    Rig,
    Mesh(String),
}
pub fn find_face(doc: &Doc, rig: &str) -> Option<Where> {
    let o = doc.object(rig).ok()?;
    let ObjectData::Armature(a) = &o.data else { return None };
    if doc.armature(a).ok()?.expressions.contains_key("blink") { return Some(Where::Rig) }
    doc.objects.iter().find(|(n, o)| {
        let worn = o.parent.as_deref() == Some(rig) || o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if object.as_deref() == Some(rig)));
        worn && doc.mesh_of(n).is_ok_and(|m| m.shape_keys.iter().any(|k| k.name == "blink"))
    }).map(|(n, _)| Where::Mesh(n.clone()))
}
/// The curves of a clip's face, from picture `start` on; `map` = "expressions" or "shape_keys", `have` = the names that are there.
pub fn write_face(t: &Take, fps: f32, start: f32, map: &str, have: &dyn Fn(&str) -> bool) -> Vec<FCurve> {
    let end = (t.frames.len() - 1) as f32;
    face(t, fps).into_iter().filter(|(e, _)| have(e)).map(|(e, mut keys)| {
        if keys.last().unwrap().0 < end { let v = keys.last().unwrap().1; keys.push((end, v)) }
        let mut c = FCurve::new(format!("{map}[{}]", props::quote(e)), 0);
        c.keyframes = keys.iter().map(|k| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + k.0, k.1) }).collect();
        c.update_handles();
        c
    }).collect()
}
