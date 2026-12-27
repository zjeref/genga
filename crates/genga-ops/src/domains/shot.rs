//! Shots: cameras that are placed by what they show. The camera work itself is in `genga-anime`.

use super::{act::{Stage, who}, num, xyz};
use crate::*;
use genga_anime::{act::seed_of, motion::*, shot::*};
use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the camera stands around the subject.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged, expecting = "expected front, three_quarter, profile, back, or one of them with _left or _right")]
enum Side { Name(String), Degrees(f32) }
fn around(side: &Side, auto: f32) -> Result<f32> {
    let n = match side { Side::Degrees(d) => return Ok(*d), Side::Name(n) => n };
    let k = n.trim().to_lowercase().replace([' ', '-', '/'], "_");
    let (base, s) = match (k.strip_suffix("_left"), k.strip_suffix("_right")) { (Some(b), _) => (b, 1.0), (_, Some(b)) => (b, -1.0), _ => (&*k, auto) };
    Ok(s * match base {
        "front" => 0.0,
        "three_quarter" | "3_4" | "34" | "three_quarters" => 34.0,
        "profile" | "side" => 88.0,
        "back_three_quarter" | "three_quarter_back" => 145.0,
        "back" | "behind" => 180.0,
        "left" => return Ok(88.0),
        "right" => return Ok(-88.0),
        _ => return Err(Error::not_found("side", n, ["front", "three_quarter", "three_quarter_left", "three_quarter_right", "profile", "left", "right", "back_three_quarter", "back"])),
    })
}
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged, expecting = "expected a name or a list of names")]
enum Many { One(String), All(Vec<String>) }
impl Many {
    fn list(&self) -> &[String] {
        match self { Many::One(n) => std::slice::from_ref(n), Many::All(v) => v }
    }
}

/// Put a camera on somebody for a part of the film, by the words of film making: a size, an angle, a side, a move. The lens, the place, the headroom, the room in front of a face are worked out; the camera never stands in a wall and nothing hides the subject; two people who talk are always seen from the same side of the line between them. Makes the camera, its keys and the cut.
///
/// Sizes: extreme_wide, wide, medium_wide, medium, medium_close, close_up, extreme_close_up.
/// Angles: eye_level, low, high, top, worm, dutch, over_shoulder and pov (both with `with`).
/// Moves: static, push_in, pull_out, pan_left, pan_right, tilt_up, tilt_down, truck_left, truck_right, orbit_left, orbit_right, crane_up, crane_down, follow, pan_with, handheld, whip_pan, dolly_zoom, crash_zoom.
///
/// Do it after the acting: a shot looks at what happens in its frames. Changed the acting? `shot.set {}` works all shots out again.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
struct Shot {
    /// default: "Shot 01" and so on
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// first frame of the shot; default: after the last shot
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_start: Option<f32>,
    /// last frame of the shot
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_end: Option<f32>,
    /// instead of `frame_end`; default 3
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seconds: Option<f32>,
    /// character, object or collection; several names make a two-shot or a group
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<Many>,
    /// whom the subject is with: over this shoulder, through these eyes; default: who stands in front of the subject
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "with")]
    partner: Option<String>,
    /// default medium
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<String>,
    /// the size it has at the end: a push or pull between the two
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to_size: Option<String>,
    /// default eye_level
    #[serde(default, skip_serializing_if = "Option::is_none")]
    angle: Option<String>,
    /// seen from: front, three_quarter (default), profile, back, with _left or _right for the subject's own left or right; or degrees around it, 0 = front, 90 = its left
    #[serde(default, skip_serializing_if = "Option::is_none")]
    side: Option<Side>,
    /// degrees above the subject, instead of `angle`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    elevation: Option<f32>,
    /// degrees the picture is tilted
    #[serde(default, skip_serializing_if = "Option::is_none")]
    roll: Option<f32>,
    /// focal length in mm; default: what suits the size
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lens: Option<f32>,
    /// one move or several: "push_in", ["orbit_left", "handheld"]
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "move")]
    moves: Option<Many>,
    /// how strong the move is, 1 = as usual
    #[serde(default, skip_serializing_if = "Option::is_none")]
    amount: Option<f32>,
    /// where the subject stands in the picture, as [left, top, right, bottom] from 0 to 1 with 0, 0 at the top left: the figure, down to where `size` cuts it, fills this box. As in a storyboard or a manga panel; without `size` the whole figure, or down to the waist if the box ends at the lower edge
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "box")]
    inside: Option<[f32; 4]>,
    /// anything of yours that is kept with the shot and comes back in every answer: "page 3 panel 5"
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "ref")]
    source: Option<Value>,
    /// how blurred the background is, 0 .. 1; default 0
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blur: Option<f32>,
    /// stand exactly there, even if something is in the way
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    exact: bool,
}
/// Kept on the camera object.
const KEY: &str = "genga_shot";

fn frame_of(name: &str, f: f32) -> Result<f32> {
    if f.is_finite() && f.abs() < 1e6 { Ok(f.round()) } else { Err(Error::invalid(format!("`{name}` is not a frame: {f}"))) }
}
/// All shots in order: camera, wish, first frame.
fn shots(doc: &Doc) -> Vec<(String, Shot, f32)> {
    let mut v: Vec<(String, Shot, f32)> = doc.objects.iter().filter_map(|(n, o)| {
        let w: Shot = serde_json::from_value(o.props.get(KEY)?.clone()).ok()?;
        let at = doc.scene.markers.iter().find(|m| m.camera.as_deref() == Some(n)).map(|m| m.frame).or(w.frame_start)?;
        Some((n.clone(), w, at))
    }).collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}
/// Something a shot looks at.
enum Looked { Person(Figure), Things(Vec<String>) }
fn looked(s: &Session, n: &str) -> Result<Looked> {
    if s.doc.collections.contains_key(n) && !s.doc.objects.contains_key(n) {
        let all: Vec<String> = s.doc.collection_objects(n);
        if all.is_empty() { return Err(Error::invalid(format!("the collection \"{n}\" is empty"))) }
        return Ok(Looked::Things(all));
    }
    let people = || s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(k, _)| &**k);
    if let Ok(r) = find(&s.doc, n) { return Ok(Looked::Person(who(s, Some(&r))?)) }
    if s.doc.objects.contains_key(n) { return Ok(Looked::Things(s.doc.with_descendants(n))) }
    Err(Error::not_found("character or object", n, people().chain(s.doc.objects.keys().map(|k| &**k)).chain(s.doc.collections.keys().map(|k| &**k))))
}
/// It, frame by frame.
fn moments(s: &mut Session, l: &Looked, frames: &[f32]) -> Result<Vec<Target>> {
    match l {
        Looked::Person(f) => Ok(stances(&s.doc, f, frames, None)?.iter().map(|x| Target::person(f, x)).collect()),
        Looked::Things(names) => {
            // corners at the current frame, carried along
            let mut parts: Vec<(String, Vec<Vec3>)> = vec![];
            for n in names {
                let e = s.eval();
                let Some(o) = e.objects.get(n) else { continue };
                let Some(b) = o.render_mesh.as_ref().map(|m| m.bounds).filter(|b| !b.is_empty()) else { continue };
                parts.push((n.clone(), b.corners().to_vec()));
            }
            if parts.is_empty() { return Err(Error::invalid(format!("there is nothing to see of \"{}\"", names[0]))) }
            let r = s.range(&parts.iter().map(|p| &*p.0).collect::<Vec<_>>(), frames)?;
            Ok((0..frames.len()).map(|i| {
                let corners: Vec<Vec3> = parts.iter().enumerate().flat_map(|(k, p)| p.1.iter().map(|c| r[k][i].matrix_world.transform_point3(*c)).collect::<Vec<_>>()).collect();
                Target::thing(&corners, r[0][i].matrix_world.transform_vector3(Vec3::NEG_Y))
            }).collect())
        }
    }
}
/// The character that `f` faces, if one is near.
fn opposite(s: &Session, f: &Figure, me: &Target, frame: f32) -> Result<Option<String>> {
    let mut best: Option<(f32, String)> = None;
    for (n, o) in &s.doc.objects {
        if *n == f.name || !matches!(o.data, ObjectData::Armature(_)) { continue }
        let Ok(g) = Figure::new(&s.doc, n) else { continue };
        let t = Target::person(&g, &stances(&s.doc, &g, &[frame], None)?[0]);
        let d = (t.hips - me.hips).with_z(0.0);
        let cost = d.length() * (1.6 - d.normalize_or(Vec3::ZERO).dot(me.front));
        if d.length() < 3.2 * me.height && d.normalize_or(Vec3::ZERO).dot(me.front) > -0.2 && best.as_ref().is_none_or(|b| cost < b.0) {
            best = Some((cost, n.clone()));
        }
    }
    Ok(best.map(|b| b.1))
}

struct Made { lips: Vec<Voiced>, frames: [f32; 2], hidden: f32, inside: f32, lens: f32, distance: f32, at: Vec3, seen: [f32; 4], source: Option<Value> }

/// Somebody speaks during a shot: for how many frames, and how much of it shows on the lips.
struct Voiced { who: String, frames: usize, lips: genga_anime::shot::Lips }

/// Who says something at these frames.
fn speaking(s: &Session, frames: &[f32]) -> Vec<(String, Vec<bool>)> {
    s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).filter_map(|(n, o)| {
        let said: Vec<(f32, f32)> = o.animation.nla_tracks.iter().filter(|t| t.name.starts_with("Lips")).flat_map(|t| &t.strips).filter(|c| c.name.starts_with("say") && !c.mute).map(|c| (c.frame_start, c.frame_end)).collect();
        let now: Vec<bool> = frames.iter().map(|f| said.iter().any(|c| *f >= c.0 && *f <= c.1)).collect();
        // the rest of a word at a cut is nothing
        (now.iter().filter(|x| **x).count() >= 6).then(|| (n.clone(), now))
    }).collect()
}

/// How far down the thigh the hem of a skirt hangs, where it is highest: 0 = hip, 1 = knee. One number per frame, and at rest.
/// `None`: no skirt.
pub(super) fn hem(s: &mut Session, who: &str, frames: &[f32]) -> Result<Option<(Vec<f32>, f32)>> {
    let Some(ObjectData::Armature(n)) = s.doc.objects.get(who).map(|o| &o.data) else { return Ok(None) };
    let a = s.doc.armature(n)?.clone();
    let role = |r: &str| a.humanoid.get(r).and_then(|b| a.bones.get_index_of(b));
    let (Some(l), Some(r)) = (role("leftUpperLeg").zip(role("leftLowerLeg")), role("rightUpperLeg").zip(role("rightLowerLeg"))) else { return Ok(None) };
    let ends: Vec<(usize, Vec3)> = a.springs.iter().filter(|c| c.hang).filter_map(|c| { let (i, _, b) = a.bones.get_full(c.bones.last()?)?; Some((i, Affine3A::from_mat4(b.rest_matrix()).inverse().transform_point3(b.tail))) }).collect();
    if ends.is_empty() { return Ok(None) }
    let highest = |m: &dyn Fn(usize) -> Affine3A| ends.iter().map(|(b, tail)| {
        let p = m(*b).transform_point3(*tail);
        // along the thigh it is nearer to
        [l, r].map(|(hip, knee)| {
            let (h, k) = (Vec3::from(m(hip).translation), Vec3::from(m(knee).translation));
            let t = (p - h).dot(k - h) / (k - h).length_squared().max(1e-8);
            (p.distance(h.lerp(k, t.clamp(0.0, 1.0))), t)
        }).into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
    }).fold(f32::MAX, f32::min);
    let rest = highest(&|b| Affine3A::from_mat4(a.bones[b].rest_matrix()));
    let all = s.range(&[who], frames)?.remove(0);
    Ok(Some((all.iter().filter(|x| x.bones.len() == a.bones.len()).map(|x| highest(&|b| x.bones[b])).collect(), rest)))
}
/// The first of these frames at which a skirt is above the middle of the thigh, though it is made longer.
pub(super) fn hem_high(s: &mut Session, who: &str, frames: &[f32]) -> Result<Option<f32>> {
    let Some((all, rest)) = hem(s, who, frames)? else { return Ok(None) };
    Ok(all.iter().zip(frames).find(|x| *x.0 < 0.5 && *x.0 < rest - 0.1).map(|x| *x.1))
}

/// Works a shot out and puts it on its camera. `name` is a camera that has it already, or a new one.
fn make(s: &mut Session, name: &str, w: &Shot, start: f32, end: f32) -> Result<Made> {
    let names: Vec<String> = match &w.subject {
        Some(m) => m.list().to_vec(),
        None => {
            // whoever is there
            let all: Vec<String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n.clone()).collect();
            if all.is_empty() { return Err(Error::invalid("what does the shot show? Pass `subject`: a character, an object or a collection")) }
            all
        }
    };
    if names.is_empty() { return Err(Error::invalid("`subject` is an empty list")) }
    let size = Size::parse(w.size.as_deref().unwrap_or(match w.inside { Some(b) if b[3] < 0.97 => "wide", _ => "medium" }))?;
    let mut angle = Angle::parse(w.angle.as_deref().unwrap_or("eye_level"))?;
    let to_size = w.to_size.as_deref().map(Size::parse).transpose()?;
    let moves = w.moves.iter().flat_map(|m| m.list()).map(|m| Move::parse(m)).collect::<Result<Vec<_>>>()?;
    let ok = |n: &str, v: Option<f32>, a: f32, b: f32| match v { Some(x) if !(x >= a && x <= b) => Err(Error::invalid(format!("`{n}` goes from {a} to {b}, not {x}"))), v => Ok(v) };
    let lens = ok("lens", w.lens, 8.0, 400.0)?;
    let amount = ok("amount", w.amount, 0.0, 4.0)?.unwrap_or(1.0);
    let blur = ok("blur", w.blur, 0.0, 1.0)?.unwrap_or(0.0);
    let mut above = ok("elevation", w.elevation, -89.0, 89.0)?;
    // a skirt that a pose, a jump or the wind lifts is not looked at from below
    for n in &names {
        let some: Vec<f32> = (0..=6).map(|i| (start + (end - start) * i as f32 / 6.0).round()).collect();
        let Some(f) = hem_high(s, n, &some)? else { continue };
        let low = matches!(angle, Angle::Low | Angle::Worm) || above.is_some_and(|x| x < -2.0);
        if low { (angle, above) = (Angle::EyeLevel, None) }
        s.note(format!("{name}: at frame {f} the skirt of \"{n}\" is above the middle of the thigh; {}", if low { "the camera stays at eye height. Another pose or trousers (character.outfit) allow a low one" } else { "another pose, less wind or trousers (character.outfit)?" }));
    }
    // the same wish gives the same picture, whatever its number is
    let words = format!("{:?} {:?} {:?} {:?}", w.subject, w.partner, w.size, w.angle);
    let frames: Vec<f32> = (0..=(end - start) as usize).map(|i| start + i as f32).collect();

    // things that are only there during this shot have to be there now
    let before = s.doc.scene.frame_current;
    s.doc.scene_mut().frame_current = start;
    let r = plan(s, name, w, &names, &frames, Wish { size, to_size, angle, around: None, above, roll: w.roll, lens, moves, amount, seed: seed_of(&words), free: !w.exact, inside: w.inside });
    s.doc.scene_mut().frame_current = before;
    let (shot, line, seen, voices) = r?;
    let lips = voices.into_iter().zip(&shot.lips).map(|((who, now), l)| Voiced { who, frames: now.iter().filter(|x| **x).count(), lips: *l }).collect();
    for n in &shot.notes { s.note(format!("{name}: {n}")) }

    // the camera
    let first = shot.takes[0];
    let mut cam = Camera { lens: first.lens, clip_start: 0.02, clip_end: 2000.0, ..Default::default() };
    let known = s.doc.objects.get(name).and_then(|o| match &o.data { ObjectData::Camera(c) => Some(c.clone()), _ => None });
    if blur > 0.0 {
        // a face stays sharp from nose to ear
        cam.dof = Dof { use_dof: true, focus_distance: first.focus, aperture_fstop: (5.6 * (0.09f32).powf(blur)).max(0.4) * (first.lens / 50.0).powf(0.7), ..Default::default() };
    }
    let data = match known {
        Some(d) => {
            let old = std::mem::take(&mut s.doc.camera_mut(&d)?.animation);
            *s.doc.camera_mut(&d)? = cam;
            forget(s, old);
            let old = std::mem::take(&mut s.doc.object_mut(name)?.animation);
            forget(s, old);
            d
        }
        None => {
            let d = s.doc.add_camera(name, cam);
            let mut o = Object::new(ObjectData::Camera(d.clone()));
            o.rotation_mode = RotationMode::Quaternion;
            s.doc.add_object(name, o);
            d
        }
    };
    if shot.moving {
        let rows = |f: &dyn Fn(&Take) -> Vec<f32>| -> Vec<Vec<f32>> { shot.takes.iter().map(f).collect() };
        let mut a = Action::default();
        let mut last = Quat::IDENTITY;
        let turns: Vec<Vec<f32>> = shot.takes.iter().map(|t| { let q = if t.turn.dot(last) < 0.0 { -t.turn } else { t.turn }; last = q; vec![q.w, q.x, q.y, q.z] }).collect();
        a.fcurves.extend(curves("location", start, &rows(&|t| t.at.to_array().to_vec()), 0.0005 * first.focus.clamp(0.3, 4.0)));
        a.fcurves.extend(curves("rotation_quaternion", start, &turns, 0.00025));
        let a = s.doc.add_action(name, a);
        s.doc.object_mut(name)?.animation.action = Some(a);
        let mut b = Action::default();
        if shot.takes.iter().any(|t| (t.lens - first.lens).abs() > 0.05) { b.fcurves.extend(curves("lens", start, &rows(&|t| vec![t.lens]), 0.05)) }
        if blur > 0.0 { b.fcurves.extend(curves("dof.focus_distance", start, &rows(&|t| vec![t.focus]), 0.004 * first.focus)) }
        if !b.fcurves.is_empty() {
            let b = s.doc.add_action(&format!("{name} lens"), b);
            s.doc.camera_mut(&data)?.animation.action = Some(b);
        }
    }
    let o = s.doc.object_mut(name)?;
    o.location = first.at;
    o.rotation_mode = RotationMode::Quaternion;
    o.rotation_quaternion = first.turn;
    let mut keep = w.clone();
    (keep.name, keep.seconds, keep.frame_start, keep.frame_end) = (None, None, Some(start), Some(end));
    o.props.insert(KEY.into(), serde_json::to_value(&keep).map_err(|e| Error::other(e.to_string()))?);
    match line { Some(l) => { o.props.insert("genga_line".into(), json!(l)); } None => { o.props.remove("genga_line"); } }
    Ok(Made { lips, frames: [start, end], hidden: shot.hidden, inside: shot.inside, lens: first.lens, distance: first.focus, at: first.at, seen, source: w.source.clone() })
}
fn forget(s: &mut Session, old: AnimData) {
    if let Some(a) = old.action && s.doc.orphans().contains(&(Kind::Action, a.clone())) { s.doc.detach(Kind::Action, &a); }
}
fn curves(path: &str, start: f32, rows: &[Vec<f32>], tolerance: f32) -> Vec<FCurve> {
    let keep = thin(rows, tolerance);
    (0..rows[0].len()).map(|i| {
        let mut c = FCurve::new(path, i as u32);
        c.keyframes = keep.iter().map(|k| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + *k as f32, rows[*k][i]) }).collect();
        c.update_handles();
        c
    }).collect()
}
/// (two names in order, side) of the line between two people.
type Line = (String, String, f32);

fn plan(s: &mut Session, name: &str, w: &Shot, names: &[String], frames: &[f32], mut wish: Wish) -> Result<(genga_anime::shot::Shot, Option<Line>, [f32; 4], Vec<(String, Vec<bool>)>)> {
    let all: Vec<Looked> = names.iter().map(|n| looked(s, n)).collect::<Result<_>>()?;
    let mut rows: Vec<Vec<Target>> = vec![vec![]; frames.len()];
    for l in &all { moments(s, l, frames)?.into_iter().zip(&mut rows).for_each(|(t, r)| r.push(t)) }
    let mid = frames.len() / 2;
    let person = |l: &Looked| match l { Looked::Person(f) => Some(f.name.clone()), _ => None };
    let shown: Vec<String> = all.iter().filter_map(person).collect();
    let partner = match (&w.partner, &all[..]) {
        (Some(p), _) => {
            let Looked::Person(f) = looked(s, p)? else { return Err(Error::invalid(format!("`with` is a character, not \"{p}\""))) };
            Some(f.name)
        }
        (None, [Looked::Person(f)]) => opposite(s, f, &rows[mid][0], frames[mid])?,
        _ => None,
    };
    if partner.as_ref().is_some_and(|p| shown.contains(p)) && all.len() == 1 { return Err(Error::invalid(format!("`with` and `subject` are both \"{}\"", shown[0]))) }
    let beside = match &partner { Some(p) => Some(moments(s, &Looked::Person(Figure::new(&s.doc, p)?), frames)?), None => None };
    // the line: between the subject and its partner, or between the first and the last of several
    let pair = match (&shown[..], &partner) { ([a], Some(b)) => Some((a.clone(), b.clone())), ([a, .., b], _) => Some((a.clone(), b.clone())), _ => None };
    let known = pair.as_ref().and_then(|(a, b)| {
        let list = shots(&s.doc);
        let of = |n: &str| -> Option<Line> { serde_json::from_value(s.doc.objects.get(n)?.props.get("genga_line")?.clone()).ok() };
        let now = frames[0];
        // another scene has a line of its own
        let (from, to) = super::plan::scene_of(&s.doc, now).unwrap_or((f32::MIN, f32::MAX));
        // the nearest shot before, else the next one after
        list.iter().rev().filter(|x| x.0 != name && x.2 < now && x.2 >= from).chain(list.iter().filter(|x| x.0 != name && x.2 >= now && x.2 <= to)).filter_map(|x| of(&x.0)).find_map(|l| if l.0 == *a && l.1 == *b { Some(l.2) } else if l.0 == *b && l.1 == *a { Some(-l.2) } else { None })
    });
    let mut others = vec![vec![]; frames.len()];
    let people: Vec<String> = s.doc.objects.iter().filter(|(n, o)| matches!(o.data, ObjectData::Armature(_)) && !shown.contains(n)).map(|(n, _)| n.clone()).collect();
    for n in people {
        if wish.angle == Angle::OverShoulder && partner.as_ref() == Some(&n) || wish.angle == Angle::Pov && partner.as_ref() == Some(&n) { continue }
        let visible = s.eval().objects.iter().any(|(k, o)| o.visible && o.render_mesh.is_some() && (*k == n || s.doc.with_descendants(&n).contains(k)));
        let Ok(f) = Figure::new(&s.doc, &n) else { continue };
        if !visible { continue }
        stances(&s.doc, &f, frames, None)?.iter().zip(&mut others).for_each(|(x, r)| r.push(Target::person(&f, x)));
    }
    let line = known.or_else(|| pair.is_some().then(|| {
        // new: from where the light and the room are open, as a rule the front of the set
        let (a, b) = (rows[mid][0].hips, beside.as_ref().map_or_else(|| rows[mid].last().unwrap().hips, |b| b[mid].hips));
        let d = b - a;
        if d.x * 1.0 >= 0.0 { 1.0 } else { -1.0 }
    }));
    if let Some(side) = &w.side {
        // without left or right: the side of the line
        let mut auto = 1.0;
        if let (Some(l), Some(b)) = (line, &beside) {
            let t = &rows[mid][0];
            let left = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) * t.front;
            auto = if (b[mid].hips - t.hips).with_z(0.0).cross(left).z * l > 0.0 { -1.0 } else { 1.0 };
        }
        wish.around = Some(around(side, auto)?);
    }
    let stage = Stage::new(s);
    let own: Vec<String> = all.iter().filter_map(|l| match l { Looked::Things(n) => Some(n.clone()), _ => None }).flatten().collect();
    let blocked = |a: Vec3, b: Vec3| -> Option<f32> {
        let d = b - a;
        let l = d.length();
        if l < 1e-5 { return None }
        stage.hit(a, d / l, l, &own)
    };
    let (fw, fh) = s.doc.scene.render.size();
    let voices = speaking(s, frames);
    let speakers = voices.iter().map(|(n, now)| Ok(Speaker { at: moments(s, &Looked::Person(Figure::new(&s.doc, n)?), frames)?, speaks: now.clone(), subject: shown.contains(n) })).collect::<Result<Vec<_>>>()?;
    let set = Set { speakers: &speakers, fps: s.doc.scene.fps, aspect: fw as f32 / fh.max(1) as f32, subjects: &rows, partner: beside.as_deref(), others: &others, line, blocked: &blocked };
    let shot = film(&wish, &set)?;
    // on which side it ended up
    let line = pair.map(|(a, b)| {
        let (p, q) = (rows[mid][0].hips, beside.as_ref().map_or_else(|| rows[mid].last().unwrap().hips, |b| b[mid].hips));
        let c = (q - p).with_z(0.0).cross(shot.takes[mid].at - p).z;
        (a, b, if c <= 0.0 { 1.0 } else { -1.0 })
    });
    let seen = seen(&shot.takes[mid], &rows[mid], wish.size, set.aspect);
    Ok((shot, line, seen, voices))
}
/// The cut to a camera; shots that lie under the new one make room.
fn cut(s: &mut Session, name: &str, start: f32, end: f32) -> Result<()> {
    let mut gone = vec![];
    for (n, w, at) in shots(&s.doc) {
        if n == name { continue }
        let last = w.frame_end.unwrap_or(at);
        if at >= start && at <= end {
            if last > end {
                s.note(format!("\"{n}\" now starts at frame {}", end + 1.0));
                s.doc.scene_mut().markers.iter_mut().filter(|m| m.camera.as_deref() == Some(&n)).for_each(|m| m.frame = end + 1.0);
                stamp(s, &n, Some(end + 1.0), None)?;
            } else {
                gone.push(n);
            }
        } else if at < start && last >= start {
            stamp(s, &n, None, Some(start - 1.0))?;
        }
    }
    for n in gone {
        s.note(format!("\"{n}\" lay under the new shot and is gone"));
        drop_shot(s, &n)?;
    }
    let sc = s.doc.scene_mut();
    sc.markers.retain(|m| m.camera.as_deref() != Some(name));
    sc.markers.push(Marker { name: name.into(), frame: start, camera: Some(name.into()) });
    sc.markers.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    if sc.camera.is_none() || start <= sc.frame_start as f32 { sc.camera = Some(name.into()) }
    longer(s, end);
    Ok(())
}
fn longer(s: &mut Session, end: f32) {
    let old = s.doc.scene.frame_end;
    if end.is_finite() && end < 1e6 && end as i32 > old {
        s.doc.scene_mut().frame_end = end as i32;
        s.note(format!("the scene ended at frame {old}; it now ends at {end}"));
    }
}
fn stamp(s: &mut Session, n: &str, start: Option<f32>, end: Option<f32>) -> Result<()> {
    if let Some(v) = s.doc.object_mut(n)?.props.get_mut(KEY) {
        if let Some(a) = start { v["frame_start"] = json!(a) }
        if let Some(b) = end { v["frame_end"] = json!(b) }
    }
    Ok(())
}
/// Name and first frame of every shot, in order.
pub(super) fn cuts(doc: &Doc) -> Vec<(String, f32)> {
    shots(doc).into_iter().map(|x| (x.0, x.2)).collect()
}
/// Move a shot in time; its keys are in the actions that come back.
pub(super) fn shift(s: &mut Session, n: &str, by: f32) -> Result<Vec<String>> {
    s.doc.scene_mut().markers.iter_mut().filter(|m| m.camera.as_deref() == Some(n)).for_each(|m| m.frame += by);
    s.doc.scene_mut().markers.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let o = s.doc.object_mut(n)?;
    if let Some(v) = o.props.get_mut(KEY) { for k in ["frame_start", "frame_end"] { if let Some(f) = v[k].as_f64() { v[k] = json!(f as f32 + by) } } }
    let (a, data) = (o.animation.action.clone(), o.data.clone());
    let b = match data { ObjectData::Camera(c) => s.doc.camera(&c)?.animation.action.clone(), _ => None };
    Ok(a.into_iter().chain(b).collect())
}
/// Shots that were named by us are numbered in their order again.
pub(super) fn number(s: &mut Session) -> Result<()> {
    let ours: Vec<String> = shots(&s.doc).into_iter().map(|x| x.0).filter(|n| n.strip_prefix("Shot ").is_some_and(|r| r.parse::<u32>().is_ok())).collect();
    let mut sorted = ours.clone();
    sorted.sort_by_key(|n| n[5..].parse::<u32>().unwrap_or(0));
    let right: Vec<String> = (1..=ours.len()).map(|i| format!("Shot {i:02}")).collect();
    if ours == sorted && ours == right { return Ok(()) }
    let away: Vec<String> = ours.iter().enumerate().map(|(i, n)| s.doc.rename(Kind::Object, n, &format!("shot to be {i}"))).collect::<Result<_>>()?;
    for (n, to) in away.iter().zip(&right) { s.doc.rename(Kind::Object, n, to)?; }
    s.doc.scene_mut().markers.iter_mut().filter(|m| m.camera.as_ref().is_some_and(|c| right.contains(c))).for_each(|m| m.name = m.camera.clone().unwrap());
    Ok(())
}
pub(super) fn drop_shot(s: &mut Session, n: &str) -> Result<()> {
    let o = s.doc.object(n)?;
    let (a, data) = (o.animation.action.clone(), o.data.clone());
    s.doc.scene_mut().markers.retain(|m| m.camera.as_deref() != Some(n));
    s.doc.remove(Kind::Object, n)?;
    if let ObjectData::Camera(c) = data {
        let b = s.doc.cameras.get(&c).and_then(|c| c.animation.action.clone());
        let free = s.doc.orphans();
        if free.contains(&(Kind::Camera, c.clone())) { s.doc.detach(Kind::Camera, &c); }
        for x in [a, b].into_iter().flatten() {
            if s.doc.orphans().contains(&(Kind::Action, x.clone())) { s.doc.detach(Kind::Action, &x); }
        }
    }
    let sc = s.doc.scene_mut();
    if sc.camera.as_deref().is_none_or(|c| c == n) { sc.camera = sc.markers.iter().find_map(|m| m.camera.clone()) }
    Ok(())
}
fn told(name: &str, m: &Made, fps: f32) -> Value {
    let mut v = json!({ "shot": name, "frames": m.frames, "seconds": num((m.frames[1] - m.frames[0] + 1.0) / fps), "lens": num(m.lens), "distance": num(m.distance), "camera": xyz(m.at), "box": m.seen.map(|x| (x * 100.0).round() / 100.0) });
    if let Some(r) = &m.source { v["ref"] = r.clone() }
    if m.hidden > 0.05 { v["hidden"] = json!(num(m.hidden)) }
    if m.inside < 0.95 { v["in_frame"] = json!(num(m.inside)) }
    if !m.lips.is_empty() {
        v["speaker_face"] = json!(m.lips.iter().all(|l| l.lips.seen >= 0.5));
        v["speakers"] = json!(m.lips.iter().map(|l| (l.who.clone(), json!({ "seen": num(l.lips.seen), "frames": l.frames, "why": (l.lips.seen < 0.95).then_some(l.lips.why) }))).collect::<serde_json::Map<_, _>>());
    }
    v
}
fn judge(s: &mut Session, name: &str, m: &Made) {
    for l in m.lips.iter().filter(|l| l.lips.seen < 0.5) { s.note(format!("{name}: the mouth of \"{}\" is seen only {:.0} % of the time while speaking, else it is {}", l.who, l.lips.seen * 100.0, l.lips.why)) }
    if m.hidden > 0.3 { s.note(format!("{name}: for {:.0} % of the time something stands before the subject; another `side`, a nearer `size`, or move the thing", m.hidden * 100.0)) }
    if m.inside < 0.7 { s.note(format!("{name}: the subject is out of the picture for {:.0} % of the time; `move`: \"follow\" stays with it", (1.0 - m.inside) * 100.0)) }
}
fn add_op(s: &mut Session, p: Shot) -> Result<Value> {
    let fps = s.doc.scene.fps;
    let list = shots(&s.doc);
    let start = match p.frame_start {
        Some(f) => frame_of("frame_start", f)?,
        None => list.last().map_or(s.doc.scene.frame_start as f32, |l| l.1.frame_end.unwrap_or(l.2) + 1.0),
    };
    let end = match (p.frame_end, p.seconds) {
        (Some(e), _) => frame_of("frame_end", e)?,
        (None, Some(t)) if t > 0.0 && t < 3600.0 => start + (t * fps).round() - 1.0,
        (None, Some(t)) => return Err(Error::invalid(format!("`seconds` is how long the shot is, not {t}"))),
        (None, None) => start + (3.0 * fps).round() - 1.0,
    };
    if end <= start { return Err(Error::invalid(format!("the shot would end at frame {end}, before it starts at {start}"))) }
    if end - start > 6000.0 { return Err(Error::invalid(format!("{} frames are too long for one shot", end - start))) }
    let name = match &p.name {
        Some(n) if s.doc.objects.get(n).is_some_and(|o| o.props.contains_key(KEY)) => n.clone(),
        n => {
            let base = n.clone().unwrap_or_else(|| (1..).map(|i| format!("Shot {i:02}")).find(|n| !s.doc.objects.contains_key(n)).unwrap());
            unique_name(&base, |n| s.doc.objects.contains_key(n))
        }
    };
    let m = make(s, &name, &p, start, end)?;
    cut(s, &name, start, end)?;
    judge(s, &name, &m);
    Ok(told(&name, &m, fps))
}

/// Several shots one after another, without gaps: each takes what shot.add takes; `seconds` or `frame_end` say how long. What is said in `defaults` holds for all.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Sequence {
    shots: Vec<Value>,
    /// default: after the last shot
    frame_start: Option<f32>,
    /// for all shots, as in shot.add
    defaults: Option<serde_json::Map<String, Value>>,
}
fn sequence_op(s: &mut Session, p: Sequence) -> Result<Value> {
    if p.shots.is_empty() { return Err(Error::invalid("`shots` is an empty list")) }
    // make room for all of them at once
    let fps = s.doc.scene.fps;
    let first = p.frame_start.or_else(|| shots(&s.doc).last().and_then(|l| l.1.frame_end).map(|e| e + 1.0)).unwrap_or(s.doc.scene.frame_start as f32);
    let end = p.shots.iter().fold(first, |at, v| {
        let of = |k: &str| v.get(k).or(p.defaults.as_ref().and_then(|d| d.get(k))).and_then(|x| x.as_f64()).map(|x| x as f32);
        of("frame_end").map_or(at + (of("seconds").unwrap_or(3.0) * fps).round(), |e| e + 1.0)
    }) - 1.0;
    longer(s, end);
    let mut at = p.frame_start;
    let mut out = vec![];
    for (i, v) in p.shots.into_iter().enumerate() {
        let Value::Object(own) = v else { return Err(Error::invalid(format!("shot {} is not an object like {{\"subject\": ..., \"size\": ..., \"seconds\": ...}}", i + 1))) };
        let mut all = p.defaults.clone().unwrap_or_default();
        all.extend(own);
        let mut w: Shot = serde_json::from_value(Value::Object(all)).map_err(|e| Error::invalid(format!("shot {}: {e}", i + 1)))?;
        w.frame_start = w.frame_start.or(at);
        let r = add_op(s, w).map_err(|e| Error::invalid(format!("shot {}: {e}", i + 1)))?;
        at = r["frames"][1].as_f64().map(|x| x as f32 + 1.0);
        out.push(r);
    }
    Ok(json!({ "shots": out }))
}

/// Change shots, or work them out again after the acting has changed (without other parameters: all of them).
#[derive(Deserialize, JsonSchema)]
struct SetShot {
    /// default: all
    shots: Option<Names>,
    /// what shot.add takes; null takes a wish away
    #[serde(flatten)]
    #[schemars(with = "Shot")]
    change: serde_json::Map<String, Value>,
}
fn picked(s: &Session, names: Option<&Names>) -> Result<Vec<(String, Shot, f32)>> {
    let all = shots(&s.doc);
    if all.is_empty() { return Err(Error::invalid("there are no shots yet: shot.add makes one")) }
    match names {
        None => Ok(all),
        Some(n) => n.list().iter().map(|n| all.iter().find(|a| a.0 == **n).cloned().ok_or_else(|| Error::not_found("shot", n, all.iter().map(|a| &*a.0)))).collect(),
    }
}
/// First and last frame of a shot.
pub(super) fn span(s: &Session, name: &str) -> Result<(f32, f32)> {
    let (n, w, at) = picked(s, Some(&Names::One(name.into())))?.remove(0);
    let next = shots(&s.doc).into_iter().find(|x| x.2 > at && x.0 != n).map_or(f32::MAX, |x| x.2 - 1.0);
    Ok((at, w.frame_end.unwrap_or(s.doc.scene.frame_end as f32).min(next).max(at)))
}
fn set_op(s: &mut Session, p: SetShot) -> Result<Value> {
    let fps = s.doc.scene.fps;
    let list = picked(s, p.shots.as_ref())?;
    let mut out = vec![];
    for (name, old, at) in list {
        let mut v = serde_json::to_value(&old).map_err(|e| Error::other(e.to_string()))?;
        for (k, x) in &p.change {
            if x.is_null() { v.as_object_mut().unwrap().remove(k); } else { v[k] = x.clone() }
        }
        let w: Shot = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
        let start = match p.change.get("frame_start") { Some(_) => frame_of("frame_start", w.frame_start.unwrap_or(at))?, None => at };
        let end = match (p.change.get("frame_end"), w.seconds) { (None, Some(t)) => start + (t * fps).round().max(2.0) - 1.0, _ => frame_of("frame_end", w.frame_end.unwrap_or(start + 71.0))? };
        if end <= start { return Err(Error::invalid(format!("\"{name}\" would end at frame {end}, before it starts at {start}"))) }
        let m = make(s, &name, &w, start, end)?;
        cut(s, &name, start, end)?;
        judge(s, &name, &m);
        out.push(told(&name, &m, fps));
    }
    Ok(json!({ "shots": out }))
}

/// The cut of the film: every shot with its time, what it shows and how, and what an editor would complain about.
#[derive(Deserialize, JsonSchema)]
struct ListShots {}
fn list_op(s: &mut Session, _: ListShots) -> Result<Value> {
    let fps = s.doc.scene.fps;
    let all = shots(&s.doc);
    let mut out = vec![];
    let mut wrong: Vec<String> = vec![];
    for (i, (n, w, at)) in all.iter().enumerate() {
        let next = all.get(i + 1).map(|x| x.2);
        let end = w.frame_end.unwrap_or(*at).min(next.map_or(f32::MAX, |n| n - 1.0));
        let v = serde_json::to_value(w).map_err(|e| Error::other(e.to_string()))?;
        let mut v = v.as_object().cloned().unwrap_or_default();
        v.remove("frame_start");
        v.remove("frame_end");
        let mut o = serde_json::Map::new();
        o.insert("shot".into(), json!(n));
        o.insert("frames".into(), json!([at, end]));
        o.insert("seconds".into(), json!(num((end - at + 1.0) / fps)));
        o.extend(v);
        out.push(Value::Object(o));
        if (end - at + 1.0) / fps < 0.6 { wrong.push(format!("{n} is only {:.2} s long: nobody can read that", (end - at + 1.0) / fps)) }
        if (end - at + 1.0) / fps > 12.0 { wrong.push(format!("{n} lasts {:.0} s without a cut", (end - at + 1.0) / fps)) }
        if let Some(x) = next && x > end + 1.0 { wrong.push(format!("frames {} to {} have no shot of their own: {n} goes on", end + 1.0, x - 1.0)) }
        if i > 0 {
            let p = &all[i - 1];
            let same = |a: &Shot, b: &Shot| a.subject.as_ref().map(|m| m.list().to_vec()) == b.subject.as_ref().map(|m| m.list().to_vec()) && a.size == b.size && a.angle == b.angle && a.partner == b.partner;
            let (a, b) = (s.doc.object(&p.0)?.location, s.doc.object(n)?.location);
            if same(&p.1, w) && a.distance(b) < 0.7 { wrong.push(format!("{} and {n} look almost the same: the cut jumps; change the size or the angle", p.0)) }
        }
    }
    let first = s.doc.scene.frame_start as f32;
    if let Some(a) = all.first() && a.2 > first && !s.doc.scene.markers.iter().any(|m| m.camera.is_some() && m.frame <= first) { wrong.push(format!("the film starts at frame {first}, the first shot at {}", a.2)) }
    if let Some(a) = all.last() { let e = a.1.frame_end.unwrap_or(a.2); if (s.doc.scene.frame_end as f32) > e + 1.0 { wrong.push(format!("after the last shot come {} more frames", s.doc.scene.frame_end as f32 - e)) } }
    let mut v = json!({ "shots": out });
    if !wrong.is_empty() { v["problems"] = json!(wrong) }
    Ok(v)
}

/// Take shots away, with their cameras and cuts.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveShots {
    /// default: all
    shots: Option<Names>,
}
fn remove_op(s: &mut Session, p: RemoveShots) -> Result<Value> {
    let list = picked(s, p.shots.as_ref())?;
    for x in &list { drop_shot(s, &x.0)? }
    Ok(json!({ "removed": list.iter().map(|x| &x.0).collect::<Vec<_>>() }))
}

/// All shots on one picture: how each begins, its middle, how it ends, one row per shot. The way to look at a film before rendering it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SheetParams {
    /// default: shots.png next to the document
    path: Option<String>,
    shots: Option<Names>,
    /// pictures per shot, default 3
    each: Option<u32>,
    /// rows side by side; default 1, 2 from seven shots on
    groups: Option<u32>,
    width: Option<u32>,
    samples: Option<u32>,
    engine: Option<String>,
}
fn sheet_op(s: &mut Session, p: SheetParams) -> Result<Value> {
    let list = picked(s, p.shots.as_ref())?;
    let each = p.each.unwrap_or(3).clamp(1, 12);
    let groups = p.groups.unwrap_or(if list.len() > 6 { 2 } else { 1 }).clamp(1, 8);
    let mut frames = vec![];
    for (_, w, at) in &list {
        let end = w.frame_end.unwrap_or(*at).max(*at);
        for i in 0..each { frames.push((at + (end - at) * if each == 1 { 0.5 } else { i as f32 / (each - 1) as f32 }).round()) }
    }
    let mut q = json!({ "frames": frames, "columns": each * groups, "path": p.path.unwrap_or("//shots.png".into()) });
    if let Some(w) = p.width { q["width"] = json!(w) }
    if let Some(w) = p.samples { q["samples"] = json!(w) }
    if let Some(w) = p.engine { q["engine"] = json!(w) }
    let mut v = s.sub("film.contact_sheet", q)?;
    v["shots"] = json!(list.iter().map(|x| &x.0).collect::<Vec<_>>());
    Ok(v)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("shot.add", add_op);
    r.op("shot.sequence", sequence_op);
    r.op("shot.set", set_op);
    r.op("shot.list", list_op).read_only();
    r.op("shot.remove", remove_op);
    r.op("shot.sheet", sheet_op).read_only();
}
