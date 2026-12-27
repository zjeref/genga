//! Layers of clips, and markers.

use super::{channel::tidy, keys::{check_frame, choice}};
use crate::*;
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Name a frame, or cut to another camera: from a marker with `camera` on, that camera renders.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MarkerAdd {
    /// default: the current frame
    frame: Option<f32>,
    name: Option<String>,
    /// camera object to cut to
    camera: Option<String>,
}
pub(super) fn marker_add(s: &mut Session, p: MarkerAdd) -> Result<Value> {
    let frame = check_frame(p.frame.unwrap_or(s.doc.scene.frame_current))?;
    if let Some(c) = &p.camera {
        if !matches!(s.doc.object(c)?.data, ObjectData::Camera(_)) {
            return Err(Error::invalid(format!("\"{c}\" is not a camera")));
        }
    }
    let name = p.name.or_else(|| p.camera.clone()).unwrap_or_else(|| format!("F_{}", tidy(frame)));
    let name = unique_name(&name, |n| s.doc.scene.markers.iter().any(|m| m.name == n));
    let sc = s.doc.scene_mut();
    if p.camera.is_some() {
        // one cut per frame
        sc.markers.retain(|m| m.frame != frame || m.camera.is_none());
    }
    sc.markers.push(Marker { name: name.clone(), frame, camera: p.camera });
    sc.markers.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    Ok(json!({ "name": name, "frame": frame, "markers": markers(&s.doc) }))
}
pub(super) fn markers(doc: &Doc) -> Value {
    doc.scene.markers.iter().map(|m| if let Some(c) = &m.camera { json!({ "frame": m.frame, "name": m.name, "camera": c }) } else { json!({ "frame": m.frame, "name": m.name }) }).collect()
}
/// Remove markers by `name`, by `frame`, or `all` of them.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MarkerRemove {
    name: Option<Names>,
    frame: Option<f32>,
    #[serde(default)]
    all: bool,
}
pub(super) fn marker_remove(s: &mut Session, p: MarkerRemove) -> Result<Value> {
    let hit = |m: &Marker| p.all || p.name.as_ref().is_some_and(|n| n.list().iter().any(|n| matches(n, &m.name))) || p.frame.is_some_and(|f| (f - m.frame).abs() < 1e-3);
    let gone: Vec<String> = s.doc.scene.markers.iter().filter(|m| hit(m)).map(|m| m.name.clone()).collect();
    if gone.is_empty() && !p.all {
        return Err(match &p.name {
            Some(n) => Error::not_found("marker", &n.list().join(", "), s.doc.scene.markers.iter().map(|m| &*m.name)),
            None => Error::invalid(format!("no marker there; markers: {}", markers(&s.doc))),
        });
    }
    s.doc.scene_mut().markers.retain(|m| !gone.contains(&m.name));
    Ok(json!({ "removed": gone }))
}

/// Play an action as a clip on a layer: a walk that repeats, a wave of the hand on top of it, a clip played backwards or slower. Without `action` the object's own current action becomes the clip.
///
/// Clips on higher tracks win over lower ones: `blend` is `replace` (default), `combine`, `add`, `subtract` or `multiply`, `influence` 0..1 how much.
/// `bones` limits a clip to some bones. `blend_in`/`blend_out` fade in frames. A clip that overlaps others goes to a new track unless `track` names one.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    object: Option<String>,
    action: Option<String>,
    /// default: where the clip starts itself
    frame_start: Option<f32>,
    /// default: long enough for the whole clip and its repeats; shorter cuts it off
    frame_end: Option<f32>,
    /// part of the action to play, default all of it
    action_range: Option<[f32; 2]>,
    name: Option<String>,
    track: Option<String>,
    blend: Option<String>,
    influence: Option<f32>,
    /// how often to play it
    repeat: Option<f32>,
    /// 2 = half speed
    scale: Option<f32>,
    reverse: Option<bool>,
    blend_in: Option<f32>,
    blend_out: Option<f32>,
    /// keep the last pose after the clip ends (default true)
    hold: Option<bool>,
    bones: Option<Vec<String>>,
}
/// Change a clip: any of the settings of nla.add, `mute`, or a new place in time.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Set {
    object: Option<String>,
    /// name of the clip
    strip: String,
    action: Option<String>,
    /// moves the clip
    frame_start: Option<f32>,
    frame_end: Option<f32>,
    action_range: Option<[f32; 2]>,
    name: Option<String>,
    blend: Option<String>,
    influence: Option<f32>,
    repeat: Option<f32>,
    scale: Option<f32>,
    reverse: Option<bool>,
    blend_in: Option<f32>,
    blend_out: Option<f32>,
    hold: Option<bool>,
    bones: Option<Vec<String>>,
    mute: Option<bool>,
}
const BLENDS: &[&str] = &["REPLACE", "COMBINE", "ADD", "SUBTRACT", "MULTIPLY"];
fn natural_length(s: &NlaStrip) -> f32 {
    (s.action_frame_end - s.action_frame_start).max(1e-3) * s.scale * s.repeat
}
fn full_names(doc: &Doc, object: &str, bones: &mut Option<Vec<String>>) -> Result<()> {
    bones.iter_mut().flatten().try_for_each(|b| super::moves::bone_name(doc, object, b).map(|n| *b = n))
}
fn clip_range(doc: &Doc, action: &str) -> Result<(f32, f32)> {
    let (a, b) = doc.action(action)?.range().ok_or_else(|| Error::invalid(format!("action \"{action}\" has no keys")))?;
    Ok((a, if b > a { b } else { a + 1.0 }))
}
fn positive(what: &str, v: f32) -> Result<f32> {
    if v > 0.0 && v < 1e6 { Ok(v) } else { Err(Error::invalid(format!("`{what}` has to be above 0, not {v}"))) }
}
pub(super) fn add(s: &mut Session, mut p: Add) -> Result<Value> {
    let object = s.target(p.object.as_deref())?;
    full_names(&s.doc, &object, &mut p.bones)?;
    let own = s.doc.object(&object)?.animation.action.clone();
    let action = match (&p.action, &own) {
        (Some(a), _) => a.clone(),
        (None, Some(a)) => a.clone(),
        (None, None) => return Err(Error::invalid(format!("\"{object}\" has no action of its own; pass `action`. Actions here: {}", s.doc.actions.keys().cloned().collect::<Vec<_>>().join(", ")))),
    };
    let (a, b) = match p.action_range {
        Some([a, b]) if b > a => (a, b),
        Some(_) => return Err(Error::invalid("`action_range` is [first, last] frame of the action")),
        None => clip_range(&s.doc, &action)?,
    };
    let mut st = NlaStrip { action: action.clone(), action_frame_start: a, action_frame_end: b, frame_start: check_frame(p.frame_start.unwrap_or(a))?, ..Default::default() };
    st.scale = positive("scale", p.scale.unwrap_or(1.0))?;
    st.repeat = positive("repeat", p.repeat.unwrap_or(1.0))?;
    st.use_reverse = p.reverse.unwrap_or(false);
    st.influence = p.influence.unwrap_or(1.0).clamp(0.0, 1.0);
    st.blend_type = p.blend.as_deref().map(|b| choice("blend mode", b, BLENDS)).transpose()?.unwrap_or_default();
    (st.blend_in, st.blend_out) = (p.blend_in.unwrap_or(0.0).max(0.0), p.blend_out.unwrap_or(0.0).max(0.0));
    st.hold = p.hold.unwrap_or(true);
    st.bones = p.bones.unwrap_or_default();
    st.frame_end = p.frame_end.map(check_frame).transpose()?.unwrap_or(st.frame_start + natural_length(&st));
    if st.frame_end <= st.frame_start {
        return Err(Error::invalid(format!("the clip would end at {} before it starts at {}", st.frame_end, st.frame_start)));
    }
    let anim = &mut s.doc.object_mut(&object)?.animation;
    // the layered clips show only what the action on top leaves free
    let taken = anim.action.as_ref() == Some(&action);
    if taken {
        anim.action = None;
    }
    let used = |n: &str| anim.nla_tracks.iter().any(|t| t.strips.iter().any(|s| s.name == n));
    st.name = unique_name(p.name.as_deref().unwrap_or(&action), used);
    let free = |t: &NlaTrack| t.strips.iter().all(|o| o.frame_end <= st.frame_start || o.frame_start >= st.frame_end);
    let at = match &p.track {
        Some(n) => match anim.nla_tracks.iter().position(|t| t.name == *n) {
            Some(i) if free(&anim.nla_tracks[i]) => i,
            Some(_) => return Err(Error::invalid(format!("track \"{n}\" is taken from frame {} to {}; leave out `track` to get a new one", st.frame_start, st.frame_end))),
            None => {
                anim.nla_tracks.push(NlaTrack { name: n.clone(), ..Default::default() });
                anim.nla_tracks.len() - 1
            }
        },
        // the top track if there is room, so that the newest clip is on top
        None => match anim.nla_tracks.last() {
            Some(t) if free(t) => anim.nla_tracks.len() - 1,
            _ => {
                let n = unique_name("NlaTrack", |n| anim.nla_tracks.iter().any(|t| t.name == n));
                anim.nla_tracks.push(NlaTrack { name: n, ..Default::default() });
                anim.nla_tracks.len() - 1
            }
        },
    };
    let track = &mut anim.nla_tracks[at];
    track.strips.push(st.clone());
    track.strips.sort_by(|a, b| a.frame_start.total_cmp(&b.frame_start));
    let name = track.name.clone();
    if let Some(top) = anim.action.clone() {
        s.note(format!("the action \"{top}\" of \"{object}\" plays on top of all clips; push it down with nla.add without `action`, if it should not"));
    }
    Ok(json!({ "object": object, "strip": st.name, "track": name, "range": [tidy(st.frame_start), tidy(st.frame_end)] }))
}
pub(super) fn set(s: &mut Session, mut p: Set) -> Result<Value> {
    let object = s.target(p.object.as_deref())?;
    full_names(&s.doc, &object, &mut p.bones)?;
    let range = p.action.as_deref().map(|a| clip_range(&s.doc, a)).transpose()?;
    let anim = &mut s.doc.object_mut(&object)?.animation;
    let names: Vec<String> = anim.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| s.name.clone())).collect();
    let Some((ti, si)) = anim.nla_tracks.iter().enumerate().find_map(|(i, t)| Some((i, t.strips.iter().position(|s| s.name == p.strip)?))) else {
        return Err(Error::not_found("clip", &p.strip, names.iter().map(|n| &**n)));
    };
    let mut st = anim.nla_tracks[ti].strips[si].clone();
    let full = (st.frame_end - st.frame_start - natural_length(&st)).abs() < 1e-2;
    let length = st.frame_end - st.frame_start;
    if let (Some(a), Some(r)) = (p.action, range) {
        (st.action, st.action_frame_start, st.action_frame_end) = (a, r.0, r.1);
    }
    if let Some([a, b]) = p.action_range {
        if b <= a {
            return Err(Error::invalid("`action_range` is [first, last] frame of the action"));
        }
        (st.action_frame_start, st.action_frame_end) = (a, b);
    }
    if let Some(v) = p.scale { st.scale = positive("scale", v)? }
    if let Some(v) = p.repeat { st.repeat = positive("repeat", v)? }
    if let Some(v) = p.reverse { st.use_reverse = v }
    if let Some(v) = p.influence { st.influence = v.clamp(0.0, 1.0) }
    if let Some(v) = p.blend { st.blend_type = choice("blend mode", &v, BLENDS)? }
    if let Some(v) = p.blend_in { st.blend_in = v.max(0.0) }
    if let Some(v) = p.blend_out { st.blend_out = v.max(0.0) }
    if let Some(v) = p.hold { st.hold = v }
    if let Some(v) = p.bones { st.bones = v }
    if let Some(v) = p.mute { st.mute = v }
    if let Some(v) = p.frame_start { st.frame_start = check_frame(v)? }
    st.frame_end = p.frame_end.map(check_frame).transpose()?.unwrap_or(st.frame_start + if full { natural_length(&st) } else { length });
    if st.frame_end <= st.frame_start {
        return Err(Error::invalid(format!("the clip would end at {} before it starts at {}", st.frame_end, st.frame_start)));
    }
    if let Some(n) = p.name {
        st.name = unique_name(&n, |n| n != p.strip && names.iter().any(|x| x == n));
    }
    let track = &mut anim.nla_tracks[ti];
    track.strips.remove(si);
    let free = track.strips.iter().all(|o| o.frame_end <= st.frame_start || o.frame_start >= st.frame_end);
    if free {
        track.strips.push(st.clone());
        track.strips.sort_by(|a, b| a.frame_start.total_cmp(&b.frame_start));
    } else {
        let n = unique_name("NlaTrack", |n| anim.nla_tracks.iter().any(|t| t.name == n));
        anim.nla_tracks.insert(ti + 1, NlaTrack { name: n.clone(), strips: vec![st.clone()], ..Default::default() });
        s.note(format!("\"{}\" overlaps another clip now and moved to its own track \"{n}\"", st.name));
    }
    Ok(json!({ "object": object, "strip": strip_json(&st) }))
}

/// Remove a clip (`strip`) or a whole layer (`track`); without either, all layers of the object. Actions stay in the file.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    object: Option<String>,
    strip: Option<String>,
    track: Option<String>,
}
pub(super) fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let object = s.target(p.object.as_deref())?;
    let anim = &mut s.doc.object_mut(&object)?.animation;
    let strips = |t: &[NlaTrack]| t.iter().map(|t| t.strips.len()).sum::<usize>();
    let before = strips(&anim.nla_tracks);
    if let Some(n) = &p.track {
        if !anim.nla_tracks.iter().any(|t| t.name == *n) {
            return Err(Error::not_found("track", n, anim.nla_tracks.iter().map(|t| &*t.name)));
        }
        anim.nla_tracks.retain(|t| t.name != *n);
    }
    if let Some(n) = &p.strip {
        if !anim.nla_tracks.iter().flat_map(|t| &t.strips).any(|s| s.name == *n) {
            return Err(Error::not_found("clip", n, anim.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &*s.name))));
        }
        anim.nla_tracks.iter_mut().for_each(|t| t.strips.retain(|s| s.name != *n));
        anim.nla_tracks.retain(|t| !t.strips.is_empty());
    }
    if p.track.is_none() && p.strip.is_none() {
        anim.nla_tracks.clear();
    }
    Ok(json!({ "object": object, "removed": before - strips(&anim.nla_tracks) }))
}

fn strip_json(s: &NlaStrip) -> Value {
    let mut v = json!({ "name": s.name, "action": s.action, "range": [tidy(s.frame_start), tidy(s.frame_end)] });
    let d = NlaStrip::default();
    let mut put = |k: &str, x: Value, plain: bool| if !plain { v[k] = x };
    put("blend", json!(s.blend_type), s.blend_type == d.blend_type);
    put("influence", json!(s.influence), s.influence == 1.0);
    put("repeat", json!(s.repeat), s.repeat == 1.0);
    put("scale", json!(s.scale), s.scale == 1.0);
    put("reverse", json!(true), !s.use_reverse);
    put("blend_in", json!(s.blend_in), s.blend_in == 0.0);
    put("blend_out", json!(s.blend_out), s.blend_out == 0.0);
    put("hold", json!(false), s.hold);
    put("mute", json!(true), !s.mute);
    put("bones", json!(s.bones), s.bones.is_empty());
    v
}
/// Tracks, bottom first.
pub(super) fn describe(a: &AnimData) -> Value {
    a.nla_tracks.iter().map(|t| { let mut v = json!({ "track": t.name, "strips": t.strips.iter().map(strip_json).collect::<Vec<_>>() }); if t.mute { v["mute"] = json!(true) } v }).collect()
}

pub(super) fn register(r: &mut Registry) {
    r.op("marker.add", marker_add);
    r.op("marker.remove", marker_remove);
    r.op("nla.add", add);
    r.op("nla.set", set);
    r.op("nla.remove", remove);
}
