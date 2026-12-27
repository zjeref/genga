//! Acting: characters walk, gesture, look, speak. The movement itself is made in `genga-anime`.

use super::{num, place::{Solid, solids}, xyz};
use crate::*;
use genga_anime::{act::*, motion::*};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

// ---------------------------------------------------------------- shared

/// The character of a call: named, active, or the only one.
pub(super) fn who(s: &Session, name: Option<&str>) -> Result<Figure> {
    let name = match name {
        Some(n) => find(&s.doc, n)?,
        None => {
            let rigs: Vec<&String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n).collect();
            match (&rigs[..], s.doc.selection.active.as_deref().and_then(|a| find(&s.doc, a).ok())) {
                ([one], _) => one.to_string(),
                (_, Some(a)) => a,
                ([], _) => return Err(Error::invalid("there is no character yet: character.create makes one, file.import brings one in (.vrm, .glb, .fbx)")),
                _ => return Err(Error::invalid(format!("which character? Pass `character`: {}", rigs.iter().map(|r| &***r).collect::<Vec<_>>().join(", ")))),
            }
        }
    };
    Figure::new(&s.doc, &name)
}
fn frame_ok(what: &str, f: f32) -> Result<f32> {
    if f.is_finite() && f.abs() < 1e6 { Ok(f) } else { Err(Error::invalid(format!("`{what}` is not a frame: {f}"))) }
}
fn seconds(start: f32, end: Option<f32>, fps: f32) -> Result<Option<f32>> {
    match end {
        Some(e) if frame_ok("frame_end", e)? < start + 2.0 => Err(Error::invalid(format!("`frame_end` {e} leaves no time after the start at frame {start}"))),
        e => Ok(e.map(|e| (e - start) / fps)),
    }
}
/// When to start: as asked, else after what the character did last.
fn begin(s: &Session, f: &Figure, asked: Option<f32>) -> Result<f32> {
    if let Some(a) = asked {
        return Ok(frame_ok("frame_start", a)?.round());
    }
    let a = &s.doc.object(&f.name)?.animation;
    let busy = |t: &&NlaTrack| rank(&t.name).is_some_and(|r| ["Body", "Arms", "Accent", "Lips"].contains(&LAYERS[r]));
    Ok(a.nla_tracks.iter().filter(busy).flat_map(|t| &t.strips).filter(|c| c.frame_end > c.frame_start + 1.0).map(|s| s.frame_end).reduce(f32::max).unwrap_or(s.doc.scene.frame_start as f32).round())
}
/// Lay a movement of the whole body; returns the clip and its last frame.
pub(super) fn lay_body(s: &mut Session, f: &Figure, start: f32, run: &[Stance], name: &str) -> Result<(String, f32)> {
    let end = start + (run.len() - 1).max(1) as f32;
    let action = keys(&mut s.doc, f, start, run, &Mask::all(f))?;
    let clip = lay(&mut s.doc, &f.name, action, start, &Put { layer: "Body", name, ..Default::default() })?;
    cover(s, end);
    Ok((clip, end))
}
/// Arms, spine and head on top of what the body does.
fn lay_upper(s: &mut Session, f: &Figure, start: f32, keys_: &[Key], name: &str, strength: f32, hold: bool) -> Result<(Vec<String>, f32)> {
    let fps = s.doc.scene.fps;
    let frames = (keys_.last().map_or(0.0, |k| k.at) * fps).ceil().max(1.0) as usize;
    let end = start + frames as f32;
    let times: Vec<f32> = (0..=frames).map(|i| start + i as f32).collect();
    let base = stances(&s.doc, f, &times, Some("Carry"))?;
    let from = now(s, f, start, Some("Accent"))?;
    let out = layered(f, &base, &from, keys_, fps, strength)?;
    let mut clips = vec![];
    if !out.arm_bones.is_empty() {
        let a = keys(&mut s.doc, f, start, &out.arms, &Mask::only(out.arm_bones))?;
        clips.push(lay(&mut s.doc, &f.name, a, start, &Put { layer: "Arms", name, hold, ..Default::default() })?);
    }
    if out.accent.iter().any(|x| out.accent_bones.iter().any(|b| x.turn[*b].angle_between(Quat::IDENTITY) > 0.004)) {
        let a = keys(&mut s.doc, f, start, &out.accent, &Mask::only(out.accent_bones))?;
        clips.push(lay(&mut s.doc, &f.name, a, start, &Put { layer: "Accent", name, blend: NlaBlend::Combine, hold, alone: true, ..Default::default() })?);
    }
    cover(s, end);
    Ok((clips, end))
}
/// The character at a frame, with the layers up to `top`.
pub(super) fn now(s: &Session, f: &Figure, frame: f32, top: Option<&str>) -> Result<Stance> {
    Ok(stances(&s.doc, f, &[frame], top)?.remove(0))
}
/// What characters stand on and may not walk into: everything solid that is no character.
pub(super) struct Stage(Vec<Solid>);
impl Stage {
    pub(super) fn new(s: &mut Session) -> Stage {
        let doc = &s.doc;
        let people: IndexSet<&str> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| &**n).collect();
        let worn = |n: &str| {
            let mut next = Some(n);
            for _ in 0..32 {
                let Some(o) = next.and_then(|n| doc.objects.get(n)) else { return false };
                let bound = |t: Option<&str>| t.is_some_and(|t| people.contains(t));
                if bound(next) || o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if bound(object.as_deref()))) || o.constraints.iter().any(|c| c.kind.targets().iter().any(|t| bound(Some(t.0)))) {
                    return true;
                }
                next = o.parent.as_deref();
            }
            false
        };
        let names: Vec<String> = doc.objects.keys().filter(|n| !worn(n) && doc.objects[*n].particle_systems.is_empty()).cloned().collect();
        Stage(solids(s, &names))
    }
    fn ray(&self, o: Vec3, d: Vec3, max: f32) -> Option<(f32, Vec3, &str)> {
        let mut best: Option<(f32, Vec3, &str)> = None;
        for x in &self.0 {
            if let Some((t, _, n)) = x.ray(o, d, best.map_or(max, |b| b.0)) {
                best = Some((t, n, &x.name));
            }
        }
        best
    }
    /// Distance to the first solid thing on a ray, leaving some out.
    pub(super) fn hit(&self, o: Vec3, d: Vec3, max: f32, without: &[String]) -> Option<f32> {
        self.0.iter().filter(|x| !without.contains(&x.name)).fold(None, |b, x| x.ray(o, d, b.unwrap_or(max)).map(|h| h.0).or(b))
    }
    /// The ground below a point; without any, the plane z = 0.
    pub(super) fn ground(&self, p: Vec3) -> Option<(f32, Vec3)> {
        match self.ray(p, Vec3::NEG_Z, 1e4) {
            Some((t, n, _)) => Some((p.z - t, n)),
            None => (p.z >= 0.0).then_some((0.0, Vec3::Z)),
        }
    }
}
/// The end of a clip may not lie behind the end of the scene.
fn cover(s: &mut Session, end: f32) {
    if end.ceil() as i32 > s.doc.scene.frame_end {
        let old = s.doc.scene.frame_end;
        s.doc.scene_mut().frame_end = end.ceil() as i32;
        s.note(format!("the scene ended at frame {old}; it now ends at {}", end.ceil()));
        // everybody goes on breathing
        let people: Vec<String> = s.doc.objects.iter().filter(|(_, o)| o.props.contains_key("genga_alive")).map(|(n, _)| n.clone()).collect();
        for n in people {
            if let Ok(f) = Figure::new(&s.doc, &n) { let _ = alive(s, &f); }
        }
    }
}

/// A place in the world: `[x, y]`, `[x, y, z]`, an object or a character.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected a place: [x, y], [x, y, z] or the name of an object or character")]
pub(super) enum Spot {
    Point(Vec<f32>),
    Thing(String),
}
/// Where somebody should go: in front of a thing or character, or right to a point.
fn spot(s: &mut Session, f: &Figure, from: Vec3, to: &Spot, stop: Option<f32>, frame: f32) -> Result<(Vec3, Option<Vec3>)> {
    let leg = f.size.leg * f.scale;
    match to {
        Spot::Point(v) => match v[..] {
            [x, y] => Ok((vec3(x, y, from.z), None)),
            [x, y, z] => Ok((vec3(x, y, z), None)),
            _ => Err(Error::invalid("a place is [x, y] or [x, y, z]")),
        },
        Spot::Thing(n) => {
            if !s.doc.objects.contains_key(n) && !s.doc.collections.contains_key(n) {
                return Err(Error::not_found("object", n, s.doc.objects.keys().map(|k| &**k)));
            }
            let (c, near) = match find(&s.doc, n).ok().filter(|r| s.doc.objects.contains_key(r)) {
                Some(r) => {
                    let o = Figure::new(&s.doc, &r)?;
                    (now(s, &o, frame, None)?.at, 0.95 * leg)
                }
                None => {
                    let b = s.bounds(n)?;
                    let c = b.center();
                    // the edge of its box on our side
                    let d = (from - c).truncate();
                    let h = b.size().truncate() / 2.0;
                    let t = (h.x / d.x.abs().max(1e-6)).min(h.y / d.y.abs().max(1e-6)).min(1.0);
                    (c.with_z(from.z), (d * t).length() + 0.3 * leg)
                }
            };
            let d = (from - c).with_z(0.0);
            let near = stop.unwrap_or(near);
            Ok((if d.length() > near { c + d.normalize_or(Vec3::NEG_Y) * near } else { from }.with_z(from.z), Some(c)))
        }
    }
}

// ---------------------------------------------------------------- walking

/// Walk to a place, an object or another character, or along a path: feet stay planted, steps fit the speed and the size of the character, stairs and slopes are climbed. It starts from the pose and place the character has at `frame_start` and ends standing.
///
/// Styles: neutral, happy, sad, tired, sneaky, proud, march, old, child, cool, graceful, zombie. `to` with a name stops in front of it, facing it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Walk {
    character: Option<String>,
    /// [x, y], [x, y, z], an object or a character
    to: Option<Spot>,
    /// several places in a row [[x, y], ...], or the name of a curve object
    path: Option<Way>,
    /// metres per second; default: what suits the style and the leg length
    speed: Option<f32>,
    style: Option<String>,
    /// default: when its last body action ends
    frame_start: Option<f32>,
    /// arrive here; sets the speed
    frame_end: Option<f32>,
    /// how far in front of an object or character to stop, metres
    stop: Option<f32>,
    /// look this way at the end: degrees (0 = -Y, 90 = +X), a place or a name
    face: Option<Face>,
}
/// Run: as act.walk, faster. Styles: run (default), jog, sprint, desperate, panic, ninja; every walking style works too.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Run {
    character: Option<String>,
    /// [x, y], [x, y, z], an object or a character
    to: Option<Spot>,
    /// several places in a row [[x, y], ...], or the name of a curve object
    path: Option<Way>,
    /// metres per second
    speed: Option<f32>,
    style: Option<String>,
    /// how far the trunk leans forward, degrees; default: as the style (jog 8, run 18, desperate 27, sprint 25)
    lean: Option<f32>,
    /// 1 = as the style; 0.5 = without trying hard, 1.5 = with everything: arms, height, twist, legs
    effort: Option<f32>,
    /// default: when its last body action ends
    frame_start: Option<f32>,
    /// arrive here; sets the speed
    frame_end: Option<f32>,
    /// how far in front of an object or character to stop, metres
    stop: Option<f32>,
    /// look this way at the end: degrees (0 = -Y, 90 = +X), a place or a name
    face: Option<Face>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected places [[x, y], [x, y], ...] or the name of a curve")]
enum Way {
    Points(Vec<Vec<f32>>),
    Curve(String),
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected degrees, a place [x, y] or a name")]
enum Face {
    Degrees(f32),
    At(Spot),
}
fn face(s: &mut Session, f: &Figure, from: Vec3, near: f32, face: &Face, frame: f32) -> Result<f32> {
    Ok(match face {
        Face::Degrees(d) => near_angle(frame_ok("face", *d)?.to_radians(), near),
        Face::At(p) => {
            let (q, c) = spot(s, f, from, p, Some(0.0), frame)?;
            let d = c.unwrap_or(q) - from;
            if d.truncate().length() < 1e-3 { near } else { near_angle(yaw_of(d), near) }
        }
    })
}
fn walk(s: &mut Session, p: Walk) -> Result<Value> {
    go(s, Run { character: p.character, to: p.to, path: p.path, speed: p.speed, style: p.style, lean: None, effort: None, frame_start: p.frame_start, frame_end: p.frame_end, stop: p.stop, face: p.face }, false)
}
fn run(s: &mut Session, p: Run) -> Result<Value> {
    go(s, p, true)
}
/// Figures on twos: seconds until the next new drawing, and between two of them.
fn beat(s: &Session, start: f32) -> Option<[f32; 2]> {
    let (sc, n) = (&s.doc.scene, s.doc.scene.figures_every as f32);
    let last = genga_eval::drawing(sc, start);
    (n >= 2.0).then(|| [if start - last < 0.01 { 0.0 } else { last + n - start }, n].map(|x| x / sc.fps))
}
fn go(s: &mut Session, p: Run, run: bool) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    for (n, v, a, b) in [("lean", p.lean, -20.0, 45.0), ("effort", p.effort, 0.2, 1.6)] {
        if let Some(v) = v.filter(|v| !(*v >= a && *v <= b)) { return Err(Error::invalid(format!("`{n}` goes from {a} to {b}, not {v}"))) }
    }
    let g = gait(p.style.as_deref().unwrap_or(if run { "run" } else { "neutral" }), run)?.with(p.lean, p.effort);
    let start = begin(s, &f, p.frame_start)?;
    let from = now(s, &f, start, Some("Body"))?;
    let mut path = vec![];
    let mut at_end = None;
    match (&p.path, &p.to) {
        (Some(Way::Points(v)), _) => {
            for q in v {
                path.push(match q[..] {
                    [x, y] => vec3(x, y, from.at.z),
                    [x, y, z] => vec3(x, y, z),
                    _ => return Err(Error::invalid("`path` is a list of places [x, y] or [x, y, z]")),
                });
            }
        }
        (Some(Way::Curve(c)), _) => {
            let info = s.sub("curve.info", json!({ "object": c, "samples": 24 }))?;
            path = info["samples"].as_array().into_iter().flatten().filter_map(|p| serde_json::from_value::<[f32; 3]>(p.get("location").unwrap_or(p).clone()).ok()).map(Vec3::from).collect();
            if path.len() < 2 {
                return Err(Error::invalid(format!("\"{c}\" is not a curve one can walk along")));
            }
        }
        (None, None) => return Err(Error::invalid("where to? Pass `to` (a place [x, y], an object or a character) or `path`")),
        _ => {}
    }
    if let Some(to) = &p.to {
        let last = path.last().copied().unwrap_or(from.at);
        let (q, c) = spot(s, &f, last, to, p.stop, start)?;
        at_end = c.filter(|c| (*c - q).truncate().length() > 0.05).map(|c| yaw_of(c - q));
        path.push(q);
    }
    if path.is_empty() {
        return Err(Error::invalid("`path` is empty"));
    }
    let end = *path.last().unwrap();
    let face = match &p.face {
        Some(x) => Some(face(s, &f, end, from.yaw, x, start)?),
        None => at_end,
    };
    let fps = s.doc.scene.fps;
    let seconds = seconds(start, p.frame_end, fps)?;
    let stage = Stage::new(s);
    let trip = Trip { path, gait: g, speed: p.speed, seconds, face, stop: true, rolling: false, beat: beat(s, start), steps: None };
    let trail = travel(&f, &from, &trip, fps, &|p| stage.ground(p))?;
    trail.notes.iter().for_each(|n| s.note(n.clone()));
    let (clip, end) = lay_body(s, &f, start, &trail.run, if run { "run" } else { "walk" })?;
    let last = trail.run.last().unwrap();
    Ok(json!({ "character": f.name, "clip": clip, "frames": [start, end], "steps": trail.steps, "distance": num(trail.distance), "speed": num(trail.speed), "location": xyz(last.at), "facing": num(near_angle(last.yaw, 0.0).to_degrees()) }))
}

/// Turn on the spot with small steps: to a direction in degrees, a place, an object or a character.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Turn {
    character: Option<String>,
    /// degrees (0 = -Y, 90 = +X), a place [x, y] or a name
    to: Face,
    style: Option<String>,
    /// default: when its last body action ends
    frame_start: Option<f32>,
    /// done by this frame
    frame_end: Option<f32>,
}
fn turn(s: &mut Session, p: Turn) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let g = gait(p.style.as_deref().unwrap_or("neutral"), false)?;
    let start = begin(s, &f, p.frame_start)?;
    let from = now(s, &f, start, Some("Body"))?;
    let to = face(s, &f, from.at, from.yaw, &p.to, start)?;
    let fps = s.doc.scene.fps;
    let seconds = seconds(start, p.frame_end, fps)?;
    let stage = Stage::new(s);
    let trail = travel(&f, &from, &Trip { path: vec![], gait: g, speed: None, seconds, face: Some(to), stop: true, rolling: false, beat: beat(s, start), steps: None }, fps, &|p| stage.ground(p))?;
    let (clip, end) = lay_body(s, &f, start, &trail.run, "turn")?;
    Ok(json!({ "character": f.name, "clip": clip, "frames": [start, end], "facing": num(near_angle(to, 0.0).to_degrees()) }))
}

// ---------------------------------------------------------------- poses and gestures

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Hand { Left, Right }

/// Take a pose and keep it: "hands_on_hips", "arms_crossed", "heroic", "sit_floor", "think", "fight" ... (an unknown name lists all).
///
/// Whoever walks or sits only moves the upper body. A pose can also be written: `"ra:80,10,0,90 rh:open sp:5,0,10 hd:0,12,0"`; the guide "acting" explains the notation. It makes clips on the NLA layers Body, Arms and Accent.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PoseParams {
    character: Option<String>,
    pose: String,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// back to standing at this frame; default: keep the pose
    frame_end: Option<f32>,
    /// time to get there; 0 = at once. Default: quick, about 0.25, and a slow drift after it; 0 at the start of the film
    seconds: Option<f32>,
    /// snap (default: off at once; a held pose then creeps the last bit), smooth, wind (moves back first), hit, linear
    ease: Option<EaseName>,
    /// swap left and right
    #[serde(default)]
    mirror: bool,
    /// true: only arms, spine and head. Default: when the character sits or walks
    upper: Option<bool>,
}
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum EaseName { Snap, Smooth, Wind, Hit, Linear }
impl From<EaseName> for Ease {
    fn from(e: EaseName) -> Ease {
        match e { EaseName::Snap => Ease::Snap, EaseName::Smooth => Ease::Smooth, EaseName::Wind => Ease::Wind, EaseName::Hit => Ease::Hit, EaseName::Linear => Ease::Linear }
    }
}
/// Only the upper body is free: the character sits, kneels or is on the way somewhere.
fn busy(s: &Session, f: &Figure, start: f32, end: f32) -> Result<bool> {
    let a = &s.doc.object(&f.name)?.animation;
    let walks = a.nla_tracks.iter().filter(|t| t.name == "Body").flat_map(|t| &t.strips).any(|c| c.frame_start < end - 1.0 && c.frame_end > start + 1.0);
    let now = now(s, f, start, Some("Body"))?;
    Ok(walks || sits(f, &now))
}
/// On a chair or on the ground, upright, the knees in front.
fn sits(f: &Figure, s: &Stance) -> bool {
    let j = f.joints(s);
    let b = &f.bones;
    let up = f.turned(&j, *b.spine.last().unwrap_or(&b.hips)) * Vec3::Z;
    let leg = f.size.leg;
    up.z > 0.6 && (0..2).all(|i| {
        let [u, k, a] = b.leg[i].map(|b| j[b].at);
        u.z - a.z.min(k.z) < 0.72 * leg && k.z > u.z - 0.22 * leg && (u.y - k.y).max((u.x - k.x).abs()) > 0.2 * leg && a.z < 0.4 * leg
    })
}
fn pose_op(s: &mut Session, p: PoseParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let mut what = pose(&p.pose)?;
    if p.mirror { what = what.mirrored() }
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let whole_time = seconds(start, p.frame_end, fps)?;
    let from = now(s, &f, start, Some("Accent"))?;
    let below = now(s, &f, start, Some("Body"))?;
    let legs = what.has_legs() || what.hips.is_some() || what.shift.is_some();
    let upper = match p.upper {
        Some(u) => u,
        // a pose with legs of its own ends sitting; one without leaves the body alone
        None => !legs || (busy(s, &f, start, p.frame_end.unwrap_or(start + 2.0))? && !what.leg.iter().any(|l| matches!(l, Some(Leg::Angles(_))))),
    };
    let ease = p.ease.map_or(Ease::Snap, Ease::from);
    let first = start <= s.doc.scene.frame_start as f32 && s.doc.object(&f.name)?.animation.nla_tracks.iter().all(|t| t.strips.is_empty());
    let home = strike(&f, &at_ease(&f, &below), &pose("stand")?)?;
    let goal = strike(&f, &home, &what)?;
    let time = match p.seconds {
        Some(t) if t.is_finite() && (0.0..=60.0).contains(&t) => t,
        Some(t) => return Err(Error::invalid(format!("`seconds` is the time to get into the pose, 0 to 60, not {t}"))),
        None if first => 0.0,
        None if p.ease.is_some() => 0.45 + if upper { 0.0 } else { 0.7 * (goal.hips.z - from.hips.z).abs() / f.size.leg },
        None if upper => QUICK,
        None => 0.33 + 0.8 * (goal.hips.z - from.hips.z).abs() / f.size.leg,
    };
    let mut list = vec![Key { at: time, ease, pose: Some(if upper { what.upper() } else { what }) }];
    // quick there, then drift
    if whole_time.is_none() && time > 0.0 && p.seconds.is_none() && p.ease.is_none() { list.push(Key { at: time + STAY, ease: Ease::Linear, pose: list[0].pose.clone() }) }
    if let Some(t) = whole_time {
        let back = (0.4f32).min(t / 3.0);
        list.push(Key { at: (t - back).max(time), ease: Ease::Linear, pose: list[0].pose.clone() });
        list.push(Key { at: t.max(time + 0.1), ease: Ease::Smooth, pose: None });
    }
    let label = if p.pose.contains([':', '>']) { "pose" } else { &p.pose };
    let hold = p.frame_end.is_none();
    let (clips, end) = if upper {
        lay_upper(s, &f, start, &list, label, 1.0, hold)?
    } else {
        let frames = (list.last().unwrap().at * fps).ceil() as usize;
        let run = whole(&f, &from, &home, &list, fps, frames.max(1), &|_| (from.at, from.yaw))?;
        let (c, e) = lay_body(s, &f, start, &run, label)?;
        settle(s, &f, start, e)?;
        (vec![c], e)
    };
    Ok(json!({ "character": f.name, "clips": clips, "frames": [start, end], "there": (start + time * fps).round(), "part": if upper { "upper body" } else { "whole body" } }))
}
/// A movement of the whole body took over what arms, spine and head did on their own.
pub(super) fn settle(s: &mut Session, f: &Figure, start: f32, end: f32) -> Result<()> {
    for t in &mut s.doc.object_mut(&f.name)?.animation.nla_tracks {
        if !rank(&t.name).is_some_and(|r| ["Arms", "Accent"].contains(&LAYERS[r])) { continue }
        // held until here, then into what the body does
        finish(&mut t.strips, start, 4.0);
        t.strips.retain(|c| c.frame_end <= start + 0.5 || c.frame_start >= end);
    }
    Ok(())
}

/// Make a gesture: wave, nod, shake_head, shrug, point, clap, bow, namaste, think, facepalm, laugh, cry, cheer, come_here, salute, punch, kick, type, drink, phone ... or dance: sway, step_touch, disco, bollywood, bhangra, idol, robot, twist (an unknown name lists all).
///
/// Gestures of arms and head go on top of walking and sitting. `at` makes the hand point there. Repeating ones (clap, type, dances) go on until `frame_end`. New ones can be written: `".3> ra:70,20,60,100 rh:open ; [ .2~ rw:0,12 ; .2~ rw:0,-12 ]x3 ; .4~ ."`, see the guide "acting".
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GestureParams {
    character: Option<String>,
    gesture: String,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// fill the time until then: repeat, or hold longer
    frame_end: Option<f32>,
    /// which hand leads
    hand: Option<Hand>,
    /// for point, offer, come_here ...: a place, an object or a character
    at: Option<Spot>,
    /// how often the repeating part comes
    times: Option<u32>,
    /// 1 = as made, 2 = twice as fast
    speed: Option<f32>,
    /// how big: 0.5 small .. 1.5 large
    strength: Option<f32>,
    /// dances: beats per minute, default 120
    bpm: Option<f32>,
    /// keep the last pose instead of going back
    #[serde(default)]
    hold: bool,
    /// true: only arms, spine and head. Default: when the character sits or walks
    upper: Option<bool>,
}
fn part_of(v: Option<f32>, name: &str, def: f32, min: f32, max: f32) -> Result<f32> {
    match v {
        None => Ok(def),
        Some(x) if (min..=max).contains(&x) => Ok(x),
        Some(x) => Err(Error::invalid(format!("`{name}` goes from {min} to {max}, not {x}"))),
    }
}
fn gesture_op(s: &mut Session, p: GestureParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let written = p.gesture.contains([':', '>']) && p.gesture.contains([' ', ';']);
    let (label, part, text) = if written { ("gesture", Part::Upper, &*p.gesture) } else { let g = gesture(&p.gesture)?; (g.name, g.part, g.keys) };
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let fill = seconds(start, p.frame_end, fps)?;
    let speed = part_of(p.speed, "speed", 1.0, 0.1, 10.0)?;
    let strength = part_of(p.strength, "strength", 1.0, 0.1, 2.0)?;
    let bpm = part_of(p.bpm, "bpm", 120.0, 30.0, 300.0)?;
    let unit = if part == Part::Dance { 60.0 / bpm } else { 1.0 } / speed;
    let mut list = score(text, p.times, fill, unit)?;
    let from = now(s, &f, start, Some("Accent"))?;
    // a full hand does not wave
    let mut left = p.hand == Some(Hand::Left) || (p.hand.is_none() && p.at.is_none() && !["drink", "eat", "phone", "texting", "slash"].contains(&label) && full_hand(s, &f, start) == Some(RIGHT));
    if let Some(at) = &p.at {
        let (q, c) = spot(s, &f, from.at, at, Some(0.0), start)?;
        // people are pointed at in the chest, things in the middle
        let target = match at {
            Spot::Point(v) => vec3(q.x, q.y, v.get(2).copied().unwrap_or(from.at.z + 0.7 * f.size.height * f.scale)),
            Spot::Thing(n) => match find(&s.doc, n).ok().filter(|r| s.doc.objects.contains_key(r)) {
                Some(r) => { let o = Figure::new(&s.doc, &r)?; let b = now(s, &o, start, None)?; b.place(o.scale).transform_point3(o.mark(&o.joints(&b), "chest").unwrap_or(Vec3::Z)) }
                None => { let b = s.bounds(n)?; c.unwrap_or(q).with_z(b.center().z) }
            },
        };
        let d = target - from.at;
        let off = near_angle(yaw_of(d) - from.yaw, 0.0).to_degrees();
        if p.hand.is_none() { left = off > 12.0 }
        if off.abs() > 110.0 { s.note(format!("that is behind \"{}\": act.turn first", f.name)) }
        let mut any = false;
        for k in &mut list {
            let Some(p) = &mut k.pose else { continue };
            // the arm that reaches out furthest is the one that points
            if matches!(p.arm[RIGHT], Some(Arm::Angles([_, fwd, _, bend, _])) if fwd > 45.0 && bend < 60.0) {
                p.arm[RIGHT] = Some(Arm::Toward { at: target, touch: false });
                if let Some(h) = &mut p.head { h[2] = 0.0 }
                any = true;
            }
        }
        if !any { return Err(Error::invalid(format!("\"{label}\" does not go to a place; `at` works with point, stop, come_here, shoo"))) }
        if left { list = mirror(list) }
    } else if left {
        list = mirror(list);
    }
    if p.hold {
        while list.last().is_some_and(|k| k.pose.is_none()) { list.pop(); }
        if list.is_empty() { return Err(Error::invalid("nothing is left to hold")) }
    }
    let end = start + list.last().map_or(0.0, |k| k.at) * fps;
    let upper = p.upper.unwrap_or(part == Part::Upper || busy(s, &f, start, end)?);
    let (clips, end) = if upper {
        let list: Vec<Key> = list.into_iter().map(|k| Key { pose: k.pose.map(|p| p.upper()), ..k }).collect();
        lay_upper(s, &f, start, &list, label, strength, p.hold)?
    } else {
        let below = now(s, &f, start, Some("Body"))?;
        let home = if calm(&f, &below) { below } else { strike(&f, &at_ease(&f, &below), &pose("stand")?)? };
        let frames = (list.last().unwrap().at * fps).ceil() as usize;
        let run = whole(&f, &from, &home, &list, fps, frames.max(1), &|_| (from.at, from.yaw))?;
        let (c, e) = lay_body(s, &f, start, &run, label)?;
        settle(s, &f, start, e)?;
        (vec![c], e)
    };
    Ok(json!({ "character": f.name, "clips": clips, "frames": [start, end], "part": if upper { "upper body" } else { "whole body" } }))
}
/// Does the character just stand there?
pub(super) fn calm(f: &Figure, s: &Stance) -> bool {
    let j = f.joints(s);
    let b = &f.bones;
    let leg = f.size.leg;
    !sits(f, s) && (0..2).all(|i| {
        let a = j[b.leg[i][2]].at;
        let r = f.rest[b.leg[i][2]].at;
        (a.z - r.z).abs() < 0.03 * leg && (a - r).truncate().length() < 0.25 * leg && j[b.arm[i][2]].at.z < j[b.hips].at.z + 0.12 * leg
    })
}

// ---------------------------------------------------------------- jump, sit, stand

/// Jump on the spot, or to a place: crouch, take off, fly in a true arc, land, get up. Lands on whatever is there: a box, a stair.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct JumpParams {
    character: Option<String>,
    /// [x, y], [x, y, z] or a name; default: on the spot
    to: Option<Spot>,
    /// how high the feet come, metres; default 0.35 of the leg, more if the way needs it
    height: Option<f32>,
    /// default: after what the character did last
    frame_start: Option<f32>,
}
fn jump_op(s: &mut Session, p: JumpParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let from = now(s, &f, start, Some("Accent"))?;
    let stage = Stage::new(s);
    let leg = f.size.leg * f.scale;
    let to = match &p.to {
        None => None,
        Some(t) => {
            let (q, _) = spot(s, &f, from.at, t, Some(0.0), start)?;
            let top = if matches!(t, Spot::Point(v) if v.len() == 3) { q.z + 0.3 } else { from.at.z + 4.0 * leg };
            let z = stage.ground(q.with_z(top)).map_or(from.at.z, |g| g.0);
            Some(q.with_z(z))
        }
    };
    let far = to.map_or(0.0, |t| (t - from.at).truncate().length());
    if far > 4.0 * leg { s.note(format!("{far:.1} m is a long way for one jump")) }
    let height = part_of(p.height, "height", (0.35 * leg).max(0.16 * far), 0.02, 50.0)?;
    let home = strike(&f, &at_ease(&f, &from), &pose("stand")?)?;
    let j = jump(&f, &from, &home, &Leap { to, height }, s.doc.scene.fps)?;
    let (clip, end) = lay_body(s, &f, start, &j.run, "jump")?;
    settle(s, &f, start, end)?;
    Ok(json!({ "character": f.name, "clip": clip, "frames": [start, end], "in_the_air": [start + j.air[0].round(), start + j.air[1].round()], "location": xyz(j.run.last().unwrap().at) }))
}

/// Sit down on a chair, a bench, a box or the ground: walks there first if needed, turns, sits, hands where they belong. `act.stand` gets up again; gestures and speech in between move only the upper body.
///
/// Styles: upright, relaxed, lap (hands in the lap), forward (elbows on the knees), sad, table (hands on the table), legs_crossed. On the ground: `on: "ground"` with floor, seiza, hug_knees.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SitParams {
    character: Option<String>,
    /// an object, or "ground"
    on: String,
    style: Option<String>,
    /// which way to look, sitting: degrees, a place or a name. Default: away from the backrest
    face: Option<Face>,
    /// metres along a bench from its middle, + = to the left of who sits
    #[serde(default)]
    side: f32,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// true: sits from the start, no way there
    #[serde(default)]
    at_once: bool,
}
/// Where one can sit on an object: found by rays from above.
fn seat(s: &mut Session, f: &Figure, n: &str, from: Vec3, look: Option<f32>, side: f32) -> Result<Seat> {
    if !s.doc.objects.contains_key(n) && !s.doc.collections.contains_key(n) {
        return Err(Error::not_found("object", n, s.doc.objects.keys().map(|k| &**k)));
    }
    let names: Vec<String> = if s.doc.objects.contains_key(n) { s.doc.with_descendants(n) } else { s.doc.collection_objects(n) };
    let stage = Stage(solids(s, &names));
    let b = s.bounds(n)?;
    let leg = f.size.leg * f.scale;
    let floor = Stage::new(s).ground(from + Vec3::Z * 0.3).map_or(from.z, |g| g.0);
    const N: usize = 25;
    let at = |i: usize, k: usize| vec3(b.min.x + b.size().x * (i as f32 + 0.5) / N as f32, b.min.y + b.size().y * (k as f32 + 0.5) / N as f32, b.max.z + 0.1);
    let hits: Vec<Option<(f32, Vec3)>> = (0..N * N).map(|i| {
        let p = at(i % N, i / N);
        stage.ray(p, Vec3::NEG_Z, 1e3).map(|(t, n, _)| (p.z - t, n))
    }).collect();
    // the largest flat area at a height one can sit on
    let ok = |h: f32| (0.12 * leg..1.35 * leg).contains(&(h - floor));
    let flat: Vec<f32> = hits.iter().flatten().filter(|h| h.1.z > 0.8 && ok(h.0)).map(|h| h.0).collect();
    let level = flat.iter().copied().max_by_key(|h| flat.iter().filter(|o| (*o - h).abs() < 0.05 * leg).count())
        .ok_or_else(|| Error::invalid(format!("there is nothing to sit on at \"{n}\": no flat place between {:.2} and {:.2} m above the ground", 0.12 * leg, 1.35 * leg)))?;
    let on = |i: usize| hits[i].is_some_and(|h| (h.0 - level).abs() < 0.06 * leg);
    let pts: Vec<Vec3> = (0..N * N).filter(|i| on(*i)).map(|i| at(i % N, i / N).with_z(level)).collect();
    let mid = pts.iter().sum::<Vec3>() / pts.len() as f32;
    let high: Vec<Vec3> = (0..N * N).filter(|i| hits[*i].is_some_and(|h| h.0 > level + 0.2 * leg)).map(|i| at(i % N, i / N).with_z(level)).collect();
    let front = match look {
        Some(y) => facing(y),
        None => {
            // away from the backrest, along an axis of the thing
            let m = s.matrix_world(n).map(|m| Vec3::from(m.matrix3.x_axis).with_z(0.0).normalize_or(Vec3::X)).unwrap_or(Vec3::X);
            let axes = [m, Vec3::Z.cross(m), -m, -Vec3::Z.cross(m)];
            let want = if high.len() > 3 { mid - high.iter().sum::<Vec3>() / high.len() as f32 } else {
                // benches and beds: over the long side; else towards who comes
                let long = |a: Vec3| pts.iter().map(|p| (*p - mid).dot(a).abs()).fold(0.0, f32::max);
                let narrow = if long(axes[0]) > 1.4 * long(axes[1]) { Some(axes[1]) } else if long(axes[1]) > 1.4 * long(axes[0]) { Some(axes[0]) } else { None };
                match narrow { Some(a) => a * (from - mid).dot(a).signum(), None => from - mid }
            };
            axes.into_iter().max_by(|a, b| a.dot(want).total_cmp(&b.dot(want))).unwrap()
        }
    };
    let left = Vec3::Z.cross(front) * -1.0;
    let left = if left.dot(facing(yaw_of(front) + std::f32::consts::FRAC_PI_2)) < 0.0 { -left } else { left };
    let row: Vec<f32> = pts.iter().filter(|p| ((**p - mid).dot(left) - side).abs() < 0.16 * leg).map(|p| (*p - mid).dot(front)).collect();
    if row.is_empty() {
        return Err(Error::invalid(format!("`side` {side} is beside \"{n}\"")));
    }
    let (a, z) = row.iter().fold((f32::MAX, f32::MIN), |(a, z), v| (a.min(*v), z.max(*v)));
    Ok(Seat { edge: (mid + left * side + front * z).with_z(level), yaw: yaw_of(front), depth: z - a })
}
fn sit_op(s: &mut Session, p: SitParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let mut start = begin(s, &f, p.frame_start)?;
    let from = now(s, &f, start, Some("Accent"))?;
    let look = match &p.face { Some(x) => Some(face(s, &f, from.at, from.yaw, x, start)?), None => None };
    let fps = s.doc.scene.fps;
    let first = start;
    if matches!(&*p.on.to_lowercase(), "ground" | "floor" | "") {
        let style = p.style.as_deref().unwrap_or("floor");
        let name = match style { "floor" | "upright" | "legs_crossed" => "sit_floor", "relaxed" | "hug_knees" => "hug_knees", "seiza" | "lap" => "seiza", n => return Err(Error::not_found("way to sit on the ground", n, ["floor", "seiza", "hug_knees"])) };
        let v = s.sub("act.pose", json!({ "character": f.name, "pose": name, "frame_start": start, "ease": "smooth", "seconds": if p.at_once { 0.0 } else { 1.0 } }))?;
        return Ok(json!({ "character": f.name, "frames": v["frames"], "clips": v["clips"] }));
    }
    let seat = seat(s, &f, &p.on, from.at, look, p.side)?;
    let floor = Stage::new(s).ground(from.at + Vec3::Z * 0.3).map_or(from.at.z, |g| g.0);
    let place = before(&f, &seat, floor);
    let mut stand = from;
    let yaw = near_angle(seat.yaw, stand.yaw);
    if p.at_once {
        stand = Stance { at: place, yaw: seat.yaw, ..strike(&f, &at_ease(&f, &stand), &pose("stand")?)? };
    } else if (place - stand.at).truncate().length() > 0.12 * f.size.leg * f.scale || (yaw - stand.yaw).abs() > 0.2 {
        // around the seat, not through it
        let mut path = vec![];
        let front = facing(seat.yaw);
        let d = stand.at - seat.edge;
        if d.dot(front) < 0.25 * f.size.leg * f.scale && d.truncate().length() > 0.3 {
            let b = s.bounds(&p.on)?;
            let left = facing(seat.yaw + std::f32::consts::FRAC_PI_2);
            let half = 0.5 * (b.size().x * left.x.abs() + b.size().y * left.y.abs()) + 0.4 * f.size.leg * f.scale;
            let side = if d.dot(left) >= 0.0 { 1.0 } else { -1.0 };
            path.push((b.center() + left * half * side + front * ((seat.edge - b.center()).dot(front) + 0.35 * f.size.leg * f.scale)).with_z(floor).to_array().to_vec());
        }
        path.push(place.to_array().to_vec());
        let v = s.sub("act.walk", json!({ "character": f.name, "path": path, "face": seat.yaw.to_degrees(), "frame_start": start }))?;
        start = v["frames"][1].as_f64().unwrap_or(start as f64) as f32;
        stand = now(s, &f, start, Some("Accent"))?;
    }
    let mut run = sit(&f, &stand, &seat, p.style.as_deref().unwrap_or("upright"), fps)?;
    if p.at_once { run = vec![run.pop().unwrap(); 2] }
    let (clip, end) = lay_body(s, &f, start, &run, "sit")?;
    settle(s, &f, start, end)?;
    Ok(json!({ "character": f.name, "clip": clip, "frames": [first, end], "sits_from": start, "seat": xyz(seat.edge), "facing": num(near_angle(seat.yaw, 0.0).to_degrees()) }))
}
/// Get up from a chair, the ground or any pose, and stand at ease.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StandParams {
    character: Option<String>,
    /// default: after what the character did last
    frame_start: Option<f32>,
}
fn stand_op(s: &mut Session, p: StandParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let from = now(s, &f, start, Some("Accent"))?;
    let home = strike(&f, &at_ease(&f, &from), &pose("stand")?)?;
    let run = rise(&f, &from, &home, s.doc.scene.fps)?;
    let (clip, end) = lay_body(s, &f, start, &run, "stand")?;
    settle(s, &f, start, end)?;
    Ok(json!({ "character": f.name, "clip": clip, "frames": [start, end] }))
}

// ---------------------------------------------------------------- looking

/// Look at a character, an object, a place, the "camera", or "ahead", "left", "right", "up", "down", "away": eyes first, then head, then chest, a blink on large moves. Follows whatever moves; keeps looking until `frame_end`, or the next look.
///
/// Do it after the walks and poses of that time are made: it is worked out on top of them.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LookParams {
    character: Option<String>,
    /// a name, a place [x, y, z], "camera", or ahead, left, right, up, down, away
    at: Spot,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// then look ahead again
    frame_end: Option<f32>,
    /// the head stays
    #[serde(default)]
    eyes_only: bool,
    /// how far head and chest go along: 1 = natural
    strength: Option<f32>,
}
/// Where a look goes to, frame by frame.
fn sights(s: &mut Session, f: &Figure, base: &[Stance], at: &Spot, frames: &[f32]) -> Result<Vec<Option<Vec3>>> {
    let way = |yaw: f32, pitch: f32| -> Vec<Option<Vec3>> {
        base.iter().map(|b| {
            let j = f.joints(b);
            let eye = f.mark(&j, "eyes").unwrap_or(vec3(0.0, 0.0, 0.9 * f.size.height));
            let d = Quat::from_rotation_z(yaw.to_radians()) * (Quat::from_rotation_x(-pitch.to_radians()) * Vec3::NEG_Y);
            Some(b.place(f.scale).transform_point3(eye + d * 4.0 * f.size.height))
        }).collect()
    };
    let name = match at {
        Spot::Point(v) => {
            let p = match v[..] { [x, y] => vec3(x, y, base[0].at.z + 0.9 * f.size.height * f.scale), [x, y, z] => vec3(x, y, z), _ => return Err(Error::invalid("a place is [x, y] or [x, y, z]")) };
            return Ok(vec![Some(p); frames.len()]);
        }
        Spot::Thing(n) => n.clone(),
    };
    if !s.doc.objects.contains_key(&name) && !s.doc.collections.contains_key(&name) {
        match &*name.to_lowercase() {
            "ahead" | "front" | "forward" | "none" => return Ok(vec![None; frames.len()]),
            "left" => return Ok(way(50.0, -4.0)),
            "right" => return Ok(way(-50.0, -4.0)),
            "up" => return Ok(way(0.0, 34.0)),
            "down" => return Ok(way(0.0, -38.0)),
            "away" => return Ok(way(-42.0, -22.0)),
            "camera" => {
                let cams: Vec<Option<String>> = frames.iter().map(|x| s.doc.scene.camera_at(*x).map(String::from)).collect();
                let mut names: Vec<&str> = cams.iter().flatten().map(|c| &**c).collect();
                names.sort_unstable();
                names.dedup();
                if names.is_empty() { return Err(Error::invalid("the scene has no camera to look at yet")) }
                let r = s.range(&names, frames)?;
                return Ok(cams.iter().enumerate().map(|(i, c)| c.as_ref().map(|c| r[names.iter().position(|n| n == c).unwrap()][i].matrix_world.translation.into())).collect());
            }
            _ => return Err(Error::not_found("object", &name, s.doc.objects.keys().map(|k| &**k).chain(["camera", "ahead", "left", "right", "up", "down", "away"]))),
        }
    }
    if let Some(r) = find(&s.doc, &name).ok().filter(|_| s.doc.objects.contains_key(&name)) {
        if r == f.name { return Err(Error::invalid(format!("\"{name}\" cannot look at itself"))) }
        let o = Figure::new(&s.doc, &r)?;
        return Ok(stances(&s.doc, &o, frames, Some("Accent"))?.iter().map(|b| Some(b.place(o.scale).transform_point3(o.mark(&o.joints(b), "eyes").unwrap_or(vec3(0.0, 0.0, 0.9 * o.size.height))))).collect());
    }
    let c = s.bounds(&name)?.center();
    if s.doc.objects.contains_key(&name) {
        let m = s.matrix_world(&name)?.inverse().transform_point3(c);
        return Ok(s.range(&[&name], frames)?[0].iter().map(|x| Some(x.matrix_world.transform_point3(m))).collect());
    }
    Ok(vec![Some(c); frames.len()])
}
fn look_op(s: &mut Session, p: LookParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let length = seconds(start, p.frame_end, fps)?;
    let end = match length { Some(t) => start + t * fps, None => (s.doc.scene.frame_end as f32).max(start + fps) }.round();
    let strength = part_of(p.strength, "strength", 1.0, 0.0, 1.5)?;
    let (clip, blink, side) = gaze(s, &f, &p.at, start, end, p.eyes_only, strength, length.is_none())?;
    if length.is_some() {
        gaze(s, &f, &Spot::Thing("ahead".into()), end, end + (0.8 * fps).round(), p.eyes_only, strength, false)?;
    }
    if side.abs() > 105.0 {
        s.note(format!("that is {:.0} degrees to the side of \"{}\", more than a neck can do: act.turn first", side.abs(), f.name));
    }
    Ok(json!({ "character": f.name, "clip": clip, "frames": [start, end], "blinks": blink, "to_the_side": num(side) }))
}
#[allow(clippy::too_many_arguments)]
pub(super) fn gaze(s: &mut Session, f: &Figure, at: &Spot, start: f32, end: f32, eyes_only: bool, strength: f32, hold: bool) -> Result<(String, bool, f32)> {
    let fps = s.doc.scene.fps;
    let frames: Vec<f32> = (0..=(end - start) as usize).map(|i| start + i as f32).collect();
    let base = stances(&s.doc, f, &frames, Some("Grip"))?;
    let before = now(s, f, start, Some("Look"))?;
    let to = sights(s, f, &base, at, &frames)?;
    let g = look(f, &base, (&before, [0.0; 2]), &to, fps, eyes_only, strength);
    let mut run = g.add;
    let mut bones = g.bones;
    let has_eyes = f.bones.eyes.iter().any(|e| e.is_some());
    if has_eyes {
        run.iter_mut().zip(&g.eyes).for_each(|(s, e)| eye_turn(f, s, *e));
        bones.extend(f.bones.eyes.into_iter().flatten());
    }
    let mut action = keys(&mut s.doc, f, start, &run, &Mask::only(bones))?;
    if !has_eyes {
        // eyes that are drawn: shapes for the four directions
        let mut rows: IndexMap<String, Vec<(f32, f32)>> = IndexMap::new();
        for (n, of) in [("lookLeft", [1.0, 0.0]), ("lookRight", [-1.0, 0.0]), ("lookUp", [0.0, 1.0]), ("lookDown", [0.0, -1.0])] {
            if !f.armature.expressions.contains_key(n) { continue }
            let v: Vec<(f32, f32)> = g.eyes.iter().enumerate().map(|(i, e)| (start + i as f32, ((e[0] * of[0] / 30.0) + (e[1] * of[1] / 20.0)).clamp(0.0, 1.0))).collect();
            let keep: Vec<(f32, f32)> = v.iter().enumerate().filter(|(i, x)| *i == 0 || *i + 1 == v.len() || (x.1 - v[i - 1].1).abs() > 0.004 || (v[i + 1].1 - x.1).abs() > 0.004).map(|(_, x)| *x).collect();
            if keep.iter().any(|k| k.1 > 0.0) { rows.insert(n.into(), keep); }
        }
        action.fcurves.extend(face_keys(&rows, Interpolation::Linear).fcurves);
    }
    let clip = lay(&mut s.doc, &f.name, action, start, &Put { layer: "Look", name: "look", blend: NlaBlend::Combine, alone: true, hold, ..Default::default() })?;
    if g.blink {
        shut(s, f, &[start + 1.0], "blink")?;
    }
    Ok((clip, g.blink, g.side))
}

// ---------------------------------------------------------------- being alive

/// The shapes that close the eyes.
fn lids(f: &Figure) -> Vec<&'static str> {
    let has = |n: &str| f.armature.expressions.contains_key(n);
    if has("blink") { vec!["blink"] } else { ["blinkLeft", "blinkRight"].into_iter().filter(|n| has(n)).collect() }
}
/// Blinks at these frames.
fn shut(s: &mut Session, f: &Figure, at: &[f32], name: &str) -> Result<()> {
    let curve = blink_curve(at, s.doc.scene.fps);
    if curve.is_empty() || lids(f).is_empty() { return Ok(()) }
    let rows = lids(f).into_iter().map(|n| (n.to_string(), curve.clone())).collect();
    let a = face_keys(&rows, Interpolation::Linear);
    let start = curve[0].0;
    lay(&mut s.doc, &f.name, a, start, &Put { layer: "Life", name, blend: NlaBlend::Combine, hold: false, ..Default::default() })?;
    Ok(())
}
/// The character of a call, standing at ease if it still is as it was built, and breathing.
pub(super) fn ready(s: &mut Session, name: Option<&str>) -> Result<Figure> {
    let f = who(s, name)?;
    let o = s.doc.object(&f.name)?;
    let a = &o.animation;
    // a character that was built standing at ease has its arms posed already
    let ease: Vec<&str> = f.ease.iter().map(|e| f.bone_name(e.0)).collect();
    let moved = a.action.is_some() || a.nla_tracks.iter().any(|t| !t.strips.is_empty()) || o.pose.bones.iter().any(|(n, b)| b.rotation().angle_between(Quat::IDENTITY) > 0.01 && !ease.contains(&&**n));
    let first = s.doc.scene.frame_start as f32;
    if !moved {
        let home = strike(&f, &at_ease(&f, &f.at_rest()), &pose("stand")?)?;
        lay_body(s, &f, first, &[home.clone(), home], "stand")?;
    }
    alive(s, &f)?;
    Ok(f)
}
/// Breathing and blinking through the whole film, unless somebody took it away.
fn alive(s: &mut Session, f: &Figure) -> Result<()> {
    let (first, last) = (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32);
    let life: Vec<(String, f32, f32)> = s.doc.object(&f.name)?.animation.nla_tracks.iter().filter(|t| rank(&t.name) == rank("Life")).flat_map(|t| &t.strips).map(|c| (c.name.clone(), c.frame_start, c.frame_end)).collect();
    let has = |n: &str| life.iter().find(|l| l.0 == n);
    let fresh = s.doc.object(&f.name)?.props.get("genga_alive").is_none();
    if !fresh && has("breath").is_none_or(|b| b.2 >= last && b.1 <= first) { return Ok(()) }
    s.doc.object_mut(&f.name)?.props.insert("genga_alive".into(), json!(true));
    drop_clips(&mut s.doc, &f.name, |l, c| rank(l) == rank("Life") && ["breath", "blinks"].contains(&&*c.name))?;
    let fps = s.doc.scene.fps;
    let mut rng = Rng::new(seed_of(&f.name));
    let length = (fps * 4.0 * rng.range(3.3, 4.1)).round();
    let (run, bones) = breath(f, length as usize, 1.0);
    let a = keys(&mut s.doc, f, first, &run, &Mask::only(bones))?;
    // whole rounds, a little past the end so that a longer scene need not start again at once
    lay(&mut s.doc, &f.name, a, first, &Put { layer: "Life", name: "breath", blend: NlaBlend::Combine, hold: false, repeat: ((last - first) / length).ceil().max(1.0), ..Default::default() })?;
    let at = blinks(&mut rng, first, last, fps);
    shut(s, f, &at, "blinks")
}
/// Breath and blinks once more, for a film that got another length.
pub(super) fn still(s: &mut Session, rig: &str) -> Result<()> {
    let f = Figure::new(&s.doc, rig)?;
    s.doc.object_mut(rig)?.props.remove("genga_alive");
    alive(s, &f)
}
/// Alive while nothing happens: shifts the weight, looks about a little. Breathing and blinking are always there.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdleParams {
    character: Option<String>,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// default: end of the scene
    frame_end: Option<f32>,
    /// other seeds move otherwise
    seed: Option<u64>,
    /// 0.3 calm .. 2 restless
    strength: Option<f32>,
}
fn idle_op(s: &mut Session, p: IdleParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let time = seconds(start, p.frame_end, fps)?.unwrap_or((s.doc.scene.frame_end as f32 - start) / fps);
    if time < 1.0 {
        return Err(Error::invalid(format!("from frame {start} on there is no time left to idle; pass `frame_end`")));
    }
    let strength = part_of(p.strength, "strength", 1.0, 0.1, 3.0)?;
    let mut rng = Rng::new(seed_of(&f.name).wrapping_add(p.seed.unwrap_or(start as u64)));
    let list = idle(&mut rng, time, strength);
    let from = now(s, &f, start, Some("Body"))?;
    let (clips, end) = if calm(&f, &from) {
        let run = whole(&f, &from, &from, &list, fps, (time * fps).round() as usize, &|_| (from.at, from.yaw))?;
        let (c, e) = lay_body(s, &f, start, &run, "idle")?;
        (vec![c], e)
    } else {
        // who sits, or holds a pose, keeps the arms where they are
        let list: Vec<Key> = list.into_iter().map(|k| Key { pose: k.pose.map(|p| Posture { spine: p.spine.map(|x| x.map(|v| v * 0.5)), head: p.head, ..Default::default() }), ..k }).collect();
        lay_upper(s, &f, start, &list, "idle", 1.0, false)?
    };
    Ok(json!({ "character": f.name, "clips": clips, "frames": [start, end] }))
}

/// Show a feeling in the face, eased in and out, with a little of it in the posture: happy, gentle, excited, laughing, sad, crying, worried, scared, angry, annoyed, serious, surprised, shy, relaxed, tired, thinking, proud, disgusted, neutral, or any expression the character has. The feeling before it fades.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmotionParams {
    character: Option<String>,
    expression: String,
    /// 0..1, default 1
    strength: Option<f32>,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// back to neutral from here; default: keep it
    frame_end: Option<f32>,
    /// false: only the face
    posture: Option<bool>,
}
fn shapes(f: &Figure) -> impl Iterator<Item = &str> {
    f.armature.expressions.iter().filter(|(_, e)| e.bones.is_empty()).map(|(k, _)| &**k).filter(|k| !k.starts_with("blink") && !k.starts_with("look") && !["aa", "ih", "ou", "ee", "oh", "neutral"].contains(k))
}
/// How a character shows a feeling: the shape and how strongly, and the posture that goes with it.
struct Show { shape: Option<(String, f32)>, posture: &'static str }
fn feeling(s: &mut Session, f: &Figure, name: &str, talking: bool) -> Result<Show> {
    let own = |n: &str| shapes(f).find(|k| k.eq_ignore_ascii_case(n)).map(String::from);
    let Some(m) = mood(name) else {
        // a shape of its own
        return match own(name) {
            Some(k) => Ok(Show { shape: Some((k, 1.0)), posture: "sp:0,0,0" }),
            None => Err(Error::not_found("feeling", name, MOODS.iter().map(|m| m.words[0]).chain(shapes(f)))),
        };
    };
    if m.shapes.is_empty() { return Ok(Show { shape: None, posture: m.posture }) }
    let list = if talking && !m.talking.is_empty() { m.talking } else { m.shapes };
    let shape = list.iter().find_map(|(n, k)| Some((own(n)?, *k)));
    if shape.is_none() { s.note(format!("\"{}\" has no face shape for \"{name}\": only the posture changes", f.name)) }
    Ok(Show { shape, posture: m.posture })
}
fn emotion_op(s: &mut Session, p: EmotionParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let time = seconds(start, p.frame_end, fps)?;
    let strength = part_of(p.strength, "strength", 1.0, 0.0, 1.0)?;
    let show = feeling(s, &f, &p.expression, false)?;
    feel(s, &f, start, time.map(|t| start + t * fps), &show, strength, p.posture.unwrap_or(true))?;
    let end = time.map_or(start, |t| start + t * fps);
    cover(s, end);
    Ok(json!({ "character": f.name, "expression": show.shape.as_ref().map_or("neutral", |x| &x.0), "frames": [start, if time.is_some() { json!(end) } else { json!("until the next one") }] }))
}
fn feel(s: &mut Session, f: &Figure, start: f32, end: Option<f32>, show: &Show, strength: f32, posture: bool) -> Result<()> {
    let shape = show.shape.as_ref().map(|x| &*x.0);
    let (body, strength) = (strength, strength * show.shape.as_ref().map_or(1.0, |x| x.1));
    let fps = s.doc.scene.fps;
    let k = (fps / 24.0).max(0.5);
    let now_ = s.range(&[&f.name], &[start])?[0][0].object.expressions.clone();
    let mut rows: IndexMap<String, Vec<(f32, f32)>> = IndexMap::new();
    let at = |x: f32| (start + x * k).round();
    for n in shapes(f) {
        let v = now_.get(n).copied().unwrap_or(0.0);
        if Some(n) == shape {
            // a touch too much, then settle
            let mut r = vec![(start, v), (at(5.0), (strength * 1.08).min(1.0)), (at(9.0), strength)];
            if let Some(e) = end { r.extend([(e.max(at(10.0)), strength), (e.max(at(10.0)) + (7.0 * k).round(), 0.0)]) }
            rows.insert(n.into(), r);
        } else if v > 0.001 {
            rows.insert(n.into(), vec![(start, v), (at(4.0), 0.0)]);
        }
    }
    if !rows.is_empty() {
        let a = face_keys(&rows, Interpolation::Bezier);
        lay(&mut s.doc, &f.name, a, start, &Put { layer: "Face", name: shape.unwrap_or("neutral"), hold: end.is_none(), ..Default::default() })?;
    }
    if !posture { return Ok(()) }
    let (how, strength): (Posture, f32) = (show.posture.parse()?, body);
    let zero = Stance { hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; f.rest.len()], ..f.at_rest() };
    let mut goal = zero.clone();
    if let Some(d) = how.spine { f.spine(&mut goal, d.map(|x| x * strength)) }
    if let Some(d) = how.head { f.head(&mut goal, d.map(|x| x * strength)) }
    for i in 0..2 { if let (Some([a, b]), Some(x)) = (how.shoulder[i], f.bones.shoulder[i]) { f.set(&mut goal, x, [a * strength, b * strength, 0.0]) } }
    let (low, high) = (now(s, f, start, Some("Accent"))?, now(s, f, start, Some("Mood"))?);
    let was = Stance { turn: low.turn.iter().zip(&high.turn).map(|(a, b)| a.inverse() * *b).collect(), ..zero.clone() };
    let there = ((QUICK + STAY) * fps).ceil();
    let frames = end.map_or(there, |e| (e - start).max(there) + (10.0 * k).round()) as usize;
    let run: Vec<Stance> = (0..=frames).map(|i| {
        let on = f.mix(&was, &goal, quick(i as f32 / fps));
        match end { Some(e) => f.mix(&on, &zero, smoothstep(e - start, frames as f32, i as f32)), None => on }
    }).collect();
    let bones: Vec<usize> = f.bones.spine.iter().chain(&f.bones.head).copied().chain(f.bones.shoulder.into_iter().flatten()).collect();
    if run.iter().any(|s| bones.iter().any(|b| s.turn[*b].angle_between(Quat::IDENTITY) > 0.003)) {
        let a = keys(&mut s.doc, f, start, &run, &Mask::only(bones))?;
        lay(&mut s.doc, &f.name, a, start, &Put { layer: "Mood", name: shape.unwrap_or("neutral"), blend: NlaBlend::Combine, alone: true, hold: end.is_none(), ..Default::default() })?;
    }
    Ok(())
}

// ---------------------------------------------------------------- hands and things

/// Reach for a place, an object or a character with one hand and keep it there: a door handle, a shoulder, a button. Leans in when it is far.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReachParams {
    character: Option<String>,
    /// [x, y, z] or a name
    at: Spot,
    /// default: the nearer one
    hand: Option<Hand>,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// let go and take the arm back; default: stay
    frame_end: Option<f32>,
    /// time to get there, default 0.5
    seconds: Option<f32>,
    /// open, flat, fist, point, pinch, hold ...; default relaxed
    shape: Option<String>,
}
fn point_of(s: &mut Session, f: &Figure, at: &Spot, frame: f32) -> Result<Vec3> {
    match at {
        Spot::Point(v) => match v[..] { [x, y, z] => Ok(vec3(x, y, z)), _ => Err(Error::invalid("a place for a hand is [x, y, z]")) },
        Spot::Thing(n) => match find(&s.doc, n).ok().filter(|r| *r != f.name && s.doc.objects.contains_key(r) && s.doc.objects.contains_key(n)) {
            Some(r) => {
                let o = Figure::new(&s.doc, &r)?;
                let b = now(s, &o, frame, None)?;
                let j = o.joints(&b);
                let me = now(s, f, frame, Some("Body"))?.at;
                // the nearer shoulder
                Ok(["shoulderL", "shoulderR"].iter().filter_map(|m| o.mark(&j, m)).map(|p| b.place(o.scale).transform_point3(p)).min_by(|a, b| a.distance(me).total_cmp(&b.distance(me))).unwrap_or(b.at))
            }
            None => {
                if !s.doc.objects.contains_key(n) { return Err(Error::not_found("object", n, s.doc.objects.keys().map(|k| &**k))) }
                let e = s.eval_at(frame);
                Ok(e.objects.get(&**n).and_then(|o| Some(o.mesh.as_ref()?.bounds().transformed(&o.matrix_world).center())).unwrap_or(s.matrix_world(n)?.translation.into()))
            }
        },
    }
}
/// The arm movement of a reach: [there, back again].
fn reach_keys(f: &Figure, from: &Stance, at: Vec3, side: usize, t: f32, shape: &str) -> Result<Vec<Key>> {
    let j = f.joints(from);
    let own = from.place(f.scale).inverse().transform_point3(at);
    let d = own - j[f.bones.arm[side][0]].at;
    let over = (d.length() - 0.92 * (f.size.arm + 0.7 * f.size.hand)).max(0.0);
    // lean only as far as it helps
    let bend = (over / (0.55 * f.size.leg)).clamp(0.0, 0.6).to_degrees() * (-d.y / d.length()).max(0.0);
    let turn = 14.0 * -sign(side) * (over > 0.0) as i32 as f32;
    let mut p: Posture = format!("sp:{bend},0,{turn} hd:{},0,{} as:0,0", -0.5 * bend, -0.6 * turn).parse()?;
    p.shoulder[1 - side] = None;
    p.shoulder[side] = Some([if own.z > j[f.bones.arm[side][0]].at.z { 12.0 } else { 2.0 }, 9.0]);
    p.arm[side] = Some(Arm::Toward { at, touch: true });
    p.hand[side] = Some(shape.into());
    Ok(vec![Key { at: t, ease: Ease::Snap, pose: Some(p) }])
}
fn nearer(f: &Figure, from: &Stance, at: Vec3) -> usize {
    if from.place(f.scale).inverse().transform_point3(at).x > 0.02 * f.size.leg { LEFT } else { RIGHT }
}
fn reach_op(s: &mut Session, p: ReachParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let time = seconds(start, p.frame_end, fps)?;
    let t = part_of(p.seconds, "seconds", 0.5, 0.05, 30.0)?;
    let at = point_of(s, &f, &p.at, start + t * fps)?;
    let from = now(s, &f, start + t * fps, Some("Body"))?;
    let side = p.hand.map_or(nearer(&f, &from, at), |h| h as usize);
    let mut list = reach_keys(&f, &from, at, side, t, p.shape.as_deref().unwrap_or("relaxed"))?;
    if let Some(time) = time {
        let back = 0.4f32.min(time / 3.0);
        list.push(Key { at: (time - back).max(t), ease: Ease::Linear, pose: list[0].pose.clone() });
        list.push(Key { at: time.max(t + 0.1), ease: Ease::Smooth, pose: None });
    } else {
        list.push(Key { at: t + STAY, ease: Ease::Linear, pose: list[0].pose.clone() });
    }
    let (clips, end) = lay_upper(s, &f, start, &list, "reach", 1.0, time.is_none())?;
    let there = now(s, &f, start + (t * fps).ceil() + 3.0, None)?;
    let palm = f.mark(&f.joints(&there), ["palmL", "palmR"][side]).map_or(there.at, |p| there.place(f.scale).transform_point3(p));
    let miss = palm.distance(at) - 0.5 * f.size.hand * f.scale;
    if miss > 0.12 * f.size.leg * f.scale {
        s.note(format!("the hand stays {miss:.2} m away: walk closer first"));
    }
    Ok(json!({ "character": f.name, "clips": clips, "hand": (if side == LEFT { "left" } else { "right" }), "frames": [start, end] }))
}

/// Take something into the hand and carry it: a cup, a sword, a phone, a letter. What is near is reached for; what is far is in the hand at once. From then on the thing goes where the hand goes, until `frame_end` (it stays where it is let go) or `act.give`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HoldParams {
    character: Option<String>,
    /// the object
    prop: String,
    /// default right
    hand: Option<Hand>,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// let go here
    frame_end: Option<f32>,
    /// in the hand from the start, without reaching
    #[serde(default)]
    at_once: bool,
    /// how it lies in the hand, degrees around its own axes [x, y, z]; its longest side goes along the fist by itself
    rotation: Option<[f32; 3]>,
    /// how the arm carries it: low, up (in front of the chest), as_is (the arm stays free). Default: low, and as_is for what fits into the fist
    carry: Option<Carry>,
}
#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Carry { Low, Up, AsIs }
/// The world matrix of a hand at a frame.
fn hand_at(s: &mut Session, f: &Figure, side: usize, frame: f32) -> Result<Affine3A> {
    let e = s.eval_at(frame);
    let o = e.objects.get(&*f.name).ok_or_else(|| Error::other(format!("\"{}\" is hidden", f.name)))?;
    Ok(o.matrix_world * o.bones[f.bones.arm[side][2]])
}
/// How a thing lies in a hand: the matrix it should have in the world.
fn in_hand(s: &mut Session, f: &Figure, side: usize, prop: &str, frame: f32, rotation: [f32; 3]) -> Result<Affine3A> {
    let st = now(s, f, frame, None)?;
    let j = f.joints(&st);
    let hand = f.bones.arm[side][2];
    let place = st.place(f.scale);
    let turn = Quat::from_rotation_z(st.yaw) * f.turned(&j, hand);
    let [fingers, palm] = f.hand_axes[side].map(|v| (turn * v).normalize());
    // the axis of a fist: towards the thumb
    let thumb = (palm.cross(fingers) * sign(side)).normalize();
    let at = f.mark(&j, ["palmL", "palmR"][side]).map_or(place.transform_point3(j[hand].at), |p| place.transform_point3(p));
    let b = match &s.doc.object(prop)?.data { ObjectData::Mesh(m) => s.doc.mesh(m)?.bounds(), _ => { let m = s.matrix_world(prop)?.inverse(); s.bounds(prop)?.transformed(&m) } };
    let scale = s.matrix_world(prop)?.to_scale_rotation_translation().0;
    let size = b.size() * scale;
    // longest side along the fist; upright things stay upright
    let (long, side_axis) = if size.z >= 0.6 * size.max_element() { (Vec3::Z, Vec3::X) } else if size.x >= size.y { (Vec3::X, Vec3::Y) } else { (Vec3::Y, Vec3::X) };
    let from = Mat3::from_cols(side_axis, long.cross(side_axis), long);
    let to = Mat3::from_cols(fingers, thumb.cross(fingers), thumb);
    let q = Quat::from_mat3(&(to * from.transpose())) * euler_to_quat(Vec3::from(rotation.map(f32::to_radians)), RotationMode::Xyz);
    let thick = (q.inverse() * palm).abs().dot(size) * 0.5;
    let grip = at + palm * thick.min(0.35 * f.size.hand * f.scale) + fingers * 0.12 * f.size.hand * f.scale;
    // things much longer than a hand are held near the lower third
    let along = if size.max_element() > 2.5 * f.size.hand * f.scale { -0.5 * size.max_element() + 0.5 * f.size.hand * f.scale } else { 0.0 };
    let m = Affine3A::from_scale_rotation_translation(scale, q, Vec3::ZERO);
    let c = m.transform_vector3(b.center());
    Ok(Affine3A::from_scale_rotation_translation(scale, q, grip - thumb * along - c))
}
fn grips(o: &Object) -> impl Iterator<Item = &Constraint> {
    o.constraints.iter().filter(|c| c.name.starts_with("held by "))
}
/// Fasten a thing to a hand from a frame on.
fn attach(s: &mut Session, f: &Figure, side: usize, prop: &str, frame: f32, at: Affine3A) -> Result<()> {
    let hand = hand_at(s, f, side, frame)?;
    let own = alone(s, prop, frame)?;
    let name = unique_name(&format!("held by {}", f.name), |n| s.doc.objects[prop].constraints.iter().any(|c| c.name == n));
    let inverse = Mat4::from(hand.inverse() * at * own.inverse());
    s.doc.object_mut(prop)?.constraints.push(Constraint { name: name.clone(), influence: 0.0, ..Constraint::new(ConstraintKind::ChildOf { target: Some(f.name.clone()), subtarget: f.bone_name(f.bones.arm[side][2]).into(), inverse_matrix: inverse }) });
    let path = format!("constraints[{}].influence", props::quote(&name));
    let first = s.doc.scene.frame_start as f32;
    if frame > first { s.doc.key(Kind::Object, prop, &path, first, &[0.0], Interpolation::Constant)? }
    s.doc.key(Kind::Object, prop, &path, frame, &[1.0], Interpolation::Constant)
}
/// Where a thing would be without any hand.
fn alone(s: &Session, prop: &str, frame: f32) -> Result<Affine3A> {
    let mut free = s.doc.clone();
    free.object_mut(prop)?.constraints.retain(|c| !c.name.starts_with("held by "));
    Ok(genga_eval::Evaluator::new().range(&free, &[prop], &[frame])?[0][0].matrix_world)
}
/// Key where a thing is by itself, given in the world.
fn key_own(s: &mut Session, prop: &str, frame: f32, m: Affine3A, how: Interpolation) -> Result<()> {
    let e = s.eval_at(frame);
    let o = s.doc.object(prop)?;
    let mode = o.rotation_mode;
    let to = o.matrix_parent_inverse.inverse() * o.parent.as_ref().map_or(Mat4::IDENTITY, |p| e.objects.get(&**p).map_or(Mat4::IDENTITY, |p| Mat4::from(p.matrix_world.inverse()))) * Mat4::from(m);
    let (at, q, _) = genga_core::decompose(&to);
    let (path, v) = match mode {
        RotationMode::Quaternion => ("rotation_quaternion", vec![q.w, q.x, q.y, q.z]),
        RotationMode::AxisAngle => { let (a, t) = q.to_axis_angle(); ("rotation_axis_angle", vec![t, a.x, a.y, a.z]) }
        m => ("rotation_euler", quat_to_euler(q, m).to_array().to_vec()),
    };
    let first = s.doc.scene.frame_start as f32;
    if frame > first { for p in ["location", path] { s.doc.key_current(Kind::Object, prop, p, first, Interpolation::Constant)? } }
    s.doc.key(Kind::Object, prop, "location", frame, &at.to_array(), how)?;
    s.doc.key(Kind::Object, prop, path, frame, &v, how)
}
/// Let go of a thing; if nobody else takes it, it stays where it is.
fn detach(s: &mut Session, prop: &str, frame: f32, stays: bool) -> Result<()> {
    let e = s.eval_at(frame);
    let m = e.objects.get(prop).map(|o| o.matrix_world);
    let names: Vec<String> = grips(s.doc.object(prop)?).map(|c| c.name.clone()).collect();
    for n in names {
        s.doc.key(Kind::Object, prop, &format!("constraints[{}].influence", props::quote(&n)), frame, &[0.0], Interpolation::Constant)?;
    }
    if let (Some(m), true) = (m, stays) {
        key_own(s, prop, frame, m, Interpolation::Constant)?;
    }
    Ok(())
}
/// Let go of what is held: put it down (`on` a table, a place) or drop it; what is dropped falls to whatever is below.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReleaseParams {
    character: Option<String>,
    /// default: what the character holds
    prop: Option<String>,
    /// an object or a place [x, y, z] to put it on; default: it falls
    on: Option<Spot>,
    /// default: after what the character did last
    frame_start: Option<f32>,
}
fn release_op(s: &mut Session, p: ReleaseParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let mine = format!("held by {}", f.name);
    let prop = match p.prop {
        Some(x) => { s.doc.object(&x)?; x }
        None => s.doc.objects.iter().filter(|(_, o)| o.constraints.iter().any(|c| c.name.starts_with(&mine))).last().map(|x| x.0.clone()).ok_or_else(|| Error::invalid(format!("\"{}\" holds nothing", f.name)))?,
    };
    let Some(side) = full_hand(s, &f, start) else { return Err(Error::invalid(format!("\"{}\" does not hold \"{prop}\" at frame {start}", f.name))) };
    let world = |s: &mut Session, at: f32| { let e = s.eval_at(at); e.objects.get(&*prop).map(|o| (o.matrix_world, o.render_mesh.as_ref().map_or(o.matrix_world.translation.z, |m| m.bounds.transformed(&o.matrix_world).min.z))).ok_or_else(|| Error::other(format!("\"{prop}\" is hidden"))) };
    let key = |s: &mut Session, at: f32, x: Vec3, how: Interpolation| s.doc.key(Kind::Object, &prop, "location", at, &x.to_array(), how);
    let (gone, mut end);
    let rest = match &p.on {
        Some(on) => {
            // as near as possible on the top of it
            let st = now(s, &f, start, Some("Body"))?;
            let mut goal = match on {
                Spot::Thing(n) if find(&s.doc, n).is_err() || !matches!(s.doc.objects.get(n).map(|o| &o.data), Some(ObjectData::Armature(_))) => {
                    let b = s.bounds(n)?;
                    let from = st.at + st.front() * 0.6 * f.size.arm * f.scale;
                    let inset = (b.size() * 0.2).min(Vec3::splat(0.12));
                    from.clamp(b.min + inset, b.max - inset).with_z(b.max.z)
                }
                x => point_of(s, &f, x, start)?,
            };
            if let Some((z, _)) = Stage::new(s).ground(goal + Vec3::Z * 0.05) { if (z - goal.z).abs() < 0.3 { goal.z = z } }
            let mut list = reach_keys(&f, &st, goal + Vec3::Z * 0.06, side, 0.55, "relaxed")?;
            list.push(Key { at: 0.8, ease: Ease::Linear, pose: list[0].pose.clone() });
            list.push(Key { at: 1.35, ease: Ease::Smooth, pose: None });
            end = lay_upper(s, &f, start, &list, "put", 1.0, false)?.1;
            gone = start + (0.65 * fps).round();
            Some(goal.z)
        }
        None => { gone = start + 1.0; end = gone; None }
    };
    let (m, low) = world(s, gone)?;
    detach(s, &prop, gone, true)?;
    hold_until(s, &f, "Carry", gone)?;
    hold_until(s, &f, "Grip", gone)?;
    if s.doc.object(&prop)?.parent.is_none() {
        let at = Vec3::from(m.translation);
        match rest {
            Some(z) => key(s, gone, at + Vec3::Z * (z - low), Interpolation::Constant)?,
            None => {
                let ground = Stage::new(s).0.iter().filter(|x| x.name != prop).filter_map(|x| x.ray(at, Vec3::NEG_Z, 1e3).map(|h| at.z - h.0)).fold(f32::NEG_INFINITY, f32::max);
                let fall = (low - if ground.is_finite() { ground } else { 0.0 }).max(0.0);
                let time = (2.0 * fall / 9.81).sqrt() * fps;
                for i in 0..=time.ceil() as usize {
                    let t = (i as f32 / time.max(1e-3)).min(1.0);
                    key(s, gone + i as f32, at - Vec3::Z * fall * t * t, Interpolation::Linear)?;
                }
                end = end.max(gone + time.ceil());
            }
        }
    }
    cover(s, end);
    Ok(json!({ "character": f.name, "prop": prop, "let_go": gone, "frames": [start, end] }))
}
/// How an arm carries something, below all gestures: it comes back to this after each of them.
/// It fits into a fist, so the arm may hang while it is held.
fn tiny(s: &mut Session, prop: &str, frame: f32) -> bool {
    s.eval_at(frame).objects.get(prop).and_then(|o| o.render_mesh.as_ref().map(|m| m.bounds.transformed(&o.matrix_world).size().max_element())).is_some_and(|x| x < 0.085)
}
/// The arm that carries something, from `start` on; `then` = (seconds, how) is what it changes to.
fn carry_arm(s: &mut Session, f: &Figure, side: usize, how: &str, then: Option<(f32, &str)>, start: f32, end: Option<f32>) -> Result<()> {
    if how.is_empty() { return Ok(()) }
    let base = now(s, f, start, Some("Body"))?;
    let held = |how: &str| -> Result<Stance> {
        let mut p: Posture = how.parse()?;
        if side == LEFT { p = p.mirrored() }
        let mut held = base.clone();
        arms(f, &mut held, &p)?;
        Ok(held)
    };
    let fps = s.doc.scene.fps;
    let first = held(how)?;
    let second = then.map(|t| Ok::<_, Error>((t.0, held(t.1)?))).transpose()?;
    let bones: Vec<usize> = f.bones.arm[side].into_iter().chain(f.bones.shoulder[side]).collect();
    let last = end.map_or(second.as_ref().map_or(8.0, |t| (t.0 + 0.7) * fps + 1.0), |e| (e - start).max(4.0)) as usize;
    let run: Vec<Stance> = (0..=last).map(|i| second.as_ref().map_or_else(|| first.clone(), |(t, b)| f.mix(&first, b, Ease::Smooth.at((i as f32 / fps - t) / 0.6)))).collect();
    let a = keys(&mut s.doc, f, start, &run, &Mask::only(bones))?;
    lay(&mut s.doc, &f.name, a, start, &Put { layer: "Carry", name: "carry", hold: end.is_none(), blend_in: 3.0, blend_out: if end.is_some() { 8.0 } else { 0.0 }, ..Default::default() })?;
    Ok(())
}
/// A clip that would hold for ever holds until this frame, then fades.
fn hold_until(s: &mut Session, f: &Figure, layer: &str, frame: f32) -> Result<()> {
    drop_clips(&mut s.doc, &f.name, |l, c| l == layer && c.frame_start >= frame)?;
    let Some(last) = s.doc.object(&f.name)?.animation.nla_tracks.iter().find(|t| t.name == layer).and_then(|t| t.strips.last()).filter(|c| c.hold).cloned() else { return Ok(()) };
    let bones: Vec<usize> = (0..f.rest.len()).filter(|b| s.doc.actions[&last.action].fcurves.iter().any(|c| c.data_path.starts_with(&format!("pose.bones[{}]", props::quote(f.bone_name(*b)))))).collect();
    let st = now(s, f, frame, Some(layer))?;
    for t in &mut s.doc.object_mut(&f.name)?.animation.nla_tracks { if t.name == layer { if let Some(c) = t.strips.last_mut() { c.hold = false } } }
    let from = last.frame_end.min(frame - 1.0);
    let run = vec![st; (frame - from) as usize + 7];
    let a = keys(&mut s.doc, f, from, &run, &Mask::only(bones))?;
    lay(&mut s.doc, &f.name, a, from, &Put { layer, name: &last.name, hold: false, blend_out: 6.0, ..Default::default() })?;
    Ok(())
}
/// The hand that holds something at a frame.
fn full_hand(s: &Session, f: &Figure, frame: f32) -> Option<usize> {
    s.doc.objects.iter().find_map(|(_, o)| {
        let c = grips(o).filter(|c| c.name.starts_with(&format!("held by {}", f.name))).find(|c| {
            let path = format!("constraints[{}].influence", props::quote(&c.name));
            let a = o.animation.action.as_ref().and_then(|a| s.doc.actions.get(a));
            a.and_then(|a| a.fcurves.iter().find(|x| x.data_path == path)).is_some_and(|x| x.eval(frame) > 0.5)
        })?;
        let bone = c.kind.targets().first()?.1.to_string();
        (0..2).find(|i| f.bone_name(f.bones.arm[*i][2]) == bone)
    })
}
/// Close the fingers between two frames.
fn grip(s: &mut Session, f: &Figure, side: usize, start: f32, end: Option<f32>) -> Result<()> {
    let bones: Vec<usize> = f.bones.fingers[side].iter().map(|x| x.0).collect();
    if bones.is_empty() { return Ok(()) }
    let open = now(s, f, start - 3.0, Some("Grip"))?;
    let mut shut = open.clone();
    shape_hand(f, &mut shut, side, "hold")?;
    let last = end.map_or(8, |e| (e - start) as usize + 8);
    let run: Vec<Stance> = (0..=last).map(|i| {
        let a = smoothstep(0.0, 5.0, i as f32) * end.map_or(1.0, |e| 1.0 - smoothstep(e - start, e - start + 5.0, i as f32));
        f.mix(&open, &shut, a)
    }).collect();
    let a = keys(&mut s.doc, f, start - 3.0, &run, &Mask::only(bones))?;
    lay(&mut s.doc, &f.name, a, start - 3.0, &Put { layer: "Grip", name: "grip", hold: end.is_none(), ..Default::default() })?;
    Ok(())
}
fn hold_op(s: &mut Session, p: HoldParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    s.doc.object(&p.prop)?;
    if s.doc.with_descendants(&f.name).contains(&p.prop) || p.prop == f.name {
        return Err(Error::invalid(format!("\"{}\" is part of \"{}\"", p.prop, f.name)));
    }
    let side = p.hand.map_or(RIGHT, |h| h as usize);
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let time = seconds(start, p.frame_end, fps)?;
    let at = point_of(s, &f, &Spot::Thing(p.prop.clone()), start)?;
    let from = now(s, &f, start, Some("Body"))?;
    let shoulder = from.place(f.scale).transform_point3(f.joints(&from)[f.bones.arm[side][0]].at);
    let near = shoulder.distance(at) < 1.35 * (f.size.arm + f.size.hand) * f.scale;
    // what is small goes along in the hanging hand
    let carry = match p.carry.unwrap_or(if tiny(s, &p.prop, start) { Carry::AsIs } else { Carry::Low }) { Carry::Low => "ra:11,16,0,44 rs:0,0", Carry::Up => "ra:14,38,8,92 rs:1,3", Carry::AsIs => "" };
    let reach = near && !p.at_once;
    let taken = if reach { start + (0.5 * fps).round() + 2.0 } else { start };
    if let Some(t) = time { if start + t * fps < taken + 2.0 { return Err(Error::invalid(format!("`frame_end` leaves no time to hold it: it is taken at frame {taken}"))) } }
    let gone = time.map(|t| start + t * fps);
    let mut end = taken;
    carry_arm(s, &f, side, carry, None, taken, gone)?;
    if reach {
        let mut list = reach_keys(&f, &from, at, side, 0.5, "open")?;
        list.push(Key { at: 0.6, ease: Ease::Linear, pose: list[0].pose.clone() });
        list.push(Key { at: 1.1, ease: Ease::Smooth, pose: None });
        end = lay_upper(s, &f, start, &list, "hold", 1.0, false)?.1;
    }
    let place = in_hand(s, &f, side, &p.prop, taken, p.rotation.unwrap_or([0.0; 3]))?;
    detach(s, &p.prop, taken, false)?;
    attach(s, &f, side, &p.prop, taken, place)?;
    if let Some(g) = gone { detach(s, &p.prop, g, true)? }
    grip(s, &f, side, taken, gone)?;
    if let Some(g) = gone { end = end.max(g) }
    cover(s, end);
    Ok(json!({ "character": f.name, "prop": p.prop, "hand": (if side == LEFT { "left" } else { "right" }), "taken": taken, "until": gone, "reached": reach, "frames": [start, end] }))
}

/// Hand over what somebody holds to another character: both reach out, the thing changes hands, both take their arm back: the giver lowers it, the receiver draws it in, and lowers it if the thing fits into the fist. They should stand about one step apart (act.walk with `to` the other one).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GiveParams {
    character: Option<String>,
    to: String,
    /// default: what the character holds
    prop: Option<String>,
    /// default: after what both did last
    frame_start: Option<f32>,
}
fn give_op(s: &mut Session, p: GiveParams) -> Result<Value> {
    let a = ready(s, p.character.as_deref())?;
    let b = ready(s, Some(&p.to))?;
    if a.name == b.name { return Err(Error::invalid("`to` is the character itself")) }
    let start = match p.frame_start { Some(_) => begin(s, &a, p.frame_start)?, None => begin(s, &a, None)?.max(begin(s, &b, None)?) };
    let fps = s.doc.scene.fps;
    let mine = format!("held by {}", a.name);
    let holds = |s: &Session, o: &str| s.doc.objects[o].constraints.iter().any(|c| c.name.starts_with(&mine));
    let prop = match p.prop {
        Some(x) => { s.doc.object(&x)?; x }
        None => s.doc.objects.keys().filter(|o| holds(s, o)).last().cloned().ok_or_else(|| Error::invalid(format!("\"{}\" holds nothing: act.hold first, or pass `prop`", a.name)))?,
    };
    if !holds(s, &prop) {
        s.sub("act.hold", json!({ "character": a.name, "prop": prop, "frame_start": (start - 1.0).max(s.doc.scene.frame_start as f32), "at_once": true }))?;
    }
    let bone = |s: &Session| s.doc.objects[&prop].constraints.iter().rev().find(|c| c.name.starts_with(&mine)).and_then(|c| c.kind.targets().first().map(|t| t.1.to_string()));
    let side = bone(s).and_then(|n| (0..2).find(|i| a.bone_name(a.bones.arm[*i][2]) == n)).unwrap_or(RIGHT);
    let (sa, sb) = (now(s, &a, start, Some("Body"))?, now(s, &b, start, Some("Body"))?);
    let gap = (sa.at - sb.at).truncate().length();
    let reach = 0.8 * (a.size.arm * a.scale + b.size.arm * b.scale) + 0.5 * (a.size.hand * a.scale + b.size.hand * b.scale);
    if gap > reach * 1.25 { s.note(format!("they stand {gap:.1} m apart, more than their arms reach; act.walk to: \"{}\" first", b.name)) }
    let k = a.size.arm * a.scale / (a.size.arm * a.scale + b.size.arm * b.scale);
    let chest = |f: &Figure, s: &Stance| s.place(f.scale).transform_point3(f.mark(&f.joints(s), "heart").unwrap_or(vec3(0.0, 0.0, 0.7 * f.size.height)));
    let mid = chest(&a, &sa).lerp(chest(&b, &sb), k) - Vec3::Z * 0.08 * a.size.leg * a.scale;
    let other = nearer(&b, &sb, mid + facing(sb.yaw + std::f32::consts::FRAC_PI_2) * -0.05);
    let give = |f: &Figure, st: &Stance, side: usize, t: f32, stay: f32| -> Result<Vec<Key>> {
        let mut l = reach_keys(f, st, mid, side, t, "open")?;
        l.push(Key { at: t + stay, ease: Ease::Linear, pose: l[0].pose.clone() });
        Ok(l)
    };
    let mut la = give(&a, &sa, side, 0.55, 0.5)?;
    la.push(Key { at: 1.5, ease: Ease::Smooth, pose: None });
    let mut lb = give(&b, &sb, other, 0.8, 0.2)?;
    lb.push(Key { at: 1.6, ease: Ease::Smooth, pose: None });
    let swap = start + (0.9 * fps).round();
    hold_until(s, &a, "Carry", swap)?;
    hold_until(s, &a, "Grip", swap)?;
    // drawn back to have a look at it; then the arm hangs again, or carries it close to the body
    if tiny(s, &prop, swap) { carry_arm(s, &b, other, "ra:14,30,10,92 rs:0,1", None, swap, Some(swap + (1.8 * fps).round()))? } else { carry_arm(s, &b, other, "ra:12,20,0,62 rs:0,0", Some((1.5, "ra:9,0,8,82 rs:0,0")), swap, None)? }
    let e1 = lay_upper(s, &a, start, &la, "give", 1.0, false)?.1;
    let e2 = lay_upper(s, &b, start, &lb, "take", 1.0, false)?.1;
    let at = s.eval_at(swap).objects.get(&*prop).map(|o| o.matrix_world).ok_or_else(|| Error::other(format!("\"{prop}\" is hidden")))?;
    let palm = in_hand(s, &b, other, &prop, swap, [0.0; 3])?;
    detach(s, &prop, swap, false)?;
    attach(s, &b, other, &prop, swap, palm)?;
    // both hands are at it for a moment: it glides from one palm into the other
    let own = alone(s, &prop, swap)?;
    key_own(s, &prop, swap, own * palm.inverse() * at, Interpolation::Linear)?;
    key_own(s, &prop, swap + (0.2 * fps).round().max(2.0), own, Interpolation::Constant)?;
    grip(s, &b, other, swap, None)?;
    let end = e1.max(e2);
    cover(s, end);
    Ok(json!({ "from": a.name, "to": b.name, "prop": prop, "changes_hands": swap, "frames": [start, end] }))
}

// ---------------------------------------------------------------- speaking

/// Speak a line: the lips follow the sounds, head and hands the words that matter. With `audio` (a recording, see the guide "acting") the sounds are looked for in it, best together with the `text` that is said; with text alone the line gets natural timing.
///
/// *Stars* or CAPITALS stress a word, "..." is a pause, (what stands in brackets) is not said. English, Hindi (Devanagari or Latin letters) and Japanese kana.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SayParams {
    character: Option<String>,
    text: Option<String>,
    /// a sound file, or a sound of the document; it is put on the time line too
    audio: Option<String>,
    /// default: after what the character did last
    frame_start: Option<f32>,
    /// en, hi, ja, other; default: told from the text
    language: Option<String>,
    /// a feeling for this line, as in act.emotion; it stays afterwards
    emotion: Option<String>,
    /// text only: 1 = calm film dialogue
    speed: Option<f32>,
    /// how wide the mouth opens, 0.5 mumbling .. 1.3 shouting
    mouth: Option<f32>,
    /// how much hands and head go along, 0 .. 1; default 0.5
    gestures: Option<f32>,
    /// show the text
    #[serde(default)]
    subtitle: bool,
    /// drawn like a TV series: the mouth changes on threes, without in-betweens
    #[serde(default)]
    limited: bool,
    /// of the sound
    volume: Option<f32>,
}
fn say_op(s: &mut Session, p: SayParams) -> Result<Value> {
    use genga_anime::speech::*;
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let mut open = part_of(p.mouth, "mouth", 1.0, 0.0, 2.0)?;
    let speed = part_of(p.speed, "speed", 1.0, 0.3, 4.0)?;
    let energy = part_of(p.gestures, "gestures", 0.5, 0.0, 1.0)?;
    let text = p.text.as_deref().unwrap_or("").trim();
    let language = match &p.language { Some(l) => Language::parse(l)?, None => Language::guess(text) };
    let words = read(text, language);
    let heard = match &p.audio {
        None => None,
        Some(a) => {
            let known = s.doc.sounds.contains_key(a);
            let label = format!("{}: {}", f.name, text.chars().take(24).collect::<String>());
            let mut q = json!({ "frame": start, "speech": true, "name": label.trim_end_matches(": ") });
            q[if known { "sound" } else { "path" }] = json!(a);
            if let Some(v) = p.volume { q["volume"] = json!(v) }
            let v = s.sub("sound.add", q)?;
            let name = if known { a.clone() } else { v["sound"].as_str().map(String::from).ok_or_else(|| Error::other("sound.add gave no sound"))? };
            let audio = genga_video::load(&s.doc, &name)?.resampled(16000);
            let mono: Vec<f32> = audio.left.iter().zip(audio.right.iter()).map(|(a, b)| (a + b) / 2.0).collect();
            Some(hear(&mono, 16000))
        }
    };
    let line = match (&heard, words.is_empty()) {
        (Some(h), false) => align(words, h),
        (Some(h), true) => guess(h),
        (None, false) => speak(words, speed),
        (None, true) => return Err(Error::invalid("nothing to say: pass `text`, `audio` or both")),
    };
    if heard.is_some() && line.phones.iter().all(|p| p.sound.name == "SIL") {
        s.note("no voice is heard in the sound");
    }
    let end = start + (line.length * fps).ceil();
    if let Some(e) = &p.emotion {
        let show = feeling(s, &f, e, true)?;
        feel(s, &f, start, None, &show, 1.0, true)?;
    }
    // a face whose feelings switch the mouth off could not speak
    let shown = s.range(&[&f.name], &[start + 6.0])?[0][0].object.expressions.clone();
    if let ObjectData::Armature(a) = s.doc.object(&f.name)?.data.clone() {
        let stops: Vec<String> = s.doc.armature(&a)?.expressions.iter().filter(|(n, e)| e.override_mouth != ExpressionOverride::None && shown.get(*n).is_some_and(|v| *v > 0.01)).map(|(n, _)| n.clone()).collect();
        for n in stops {
            s.doc.armature_mut(&a)?.expressions[&n].override_mouth = ExpressionOverride::None;
            s.note(format!("the expression \"{n}\" of \"{}\" switched the lips off; it no longer does", f.name));
        }
    }
    // a smile is already open
    if shown.get("happy").is_some_and(|v| *v > 0.3) { open *= 0.85 }
    let mut m = mouth(&line, fps, open);
    if p.limited {
        // every third frame, whole shapes
        let mut held: Vec<(f32, [f32; 5])> = vec![];
        for (t, v) in m {
            let t = (t / 3.0).round() * 3.0;
            match held.last_mut() { Some(l) if l.0 >= t => { if v.iter().sum::<f32>() > l.1.iter().sum::<f32>() { l.1 = v } } _ => held.push((t, v)) }
        }
        m = held;
    }
    let mut rows: IndexMap<String, Vec<(f32, f32)>> = IndexMap::new();
    for (i, n) in MOUTHS.iter().enumerate() {
        if f.armature.expressions.contains_key(*n) { rows.insert(n.to_string(), m.iter().map(|k| (start + k.0, k.1[i])).collect()); }
    }
    if rows.is_empty() {
        s.note(format!("\"{}\" has no mouth shapes (aa, ih, ou, ee, oh): only head and hands speak", f.name));
    } else {
        let a = face_keys(&rows, if p.limited { Interpolation::Constant } else { Interpolation::Linear });
        lay(&mut s.doc, &f.name, a, start + m[0].0, &Put { layer: "Lips", name: "say", hold: false, ..Default::default() })?;
    }
    if energy > 0.0 {
        let list = nods(&line, energy, seed_of(text) ^ seed_of(&f.name));
        if !list.is_empty() { lay_upper(s, &f, start, &list, "say", 1.0, false)?; }
        hands(s, &f, &line, seed_of(text), start, energy)?;
    }
    if p.subtitle && !text.is_empty() {
        let list = pieces(text, &line, 64);
        for (i, (t, a, z)) in list.iter().enumerate() {
            let (a, z) = (start + (a * fps).floor(), start + (z * fps).ceil());
            // one at a time
            let z = list.get(i + 1).map_or(z.max(a + 6.0), |n| z.min(start + (n.1 * fps).floor() - 1.0));
            s.sub("subtitle.add", json!({ "text": t, "speaker": f.name, "frame_start": a, "frame_end": z }))?;
        }
    }
    cover(s, end);
    let stressed: Vec<Value> = line.words.iter().filter(|w| w.stress >= 0.6).map(|w| json!([w.text, start + (w.start * fps).round()])).collect();
    Ok(json!({ "character": f.name, "frames": [start, end], "seconds": num(line.length), "words": line.words.len(), "stressed": stressed }))
}
const NO: &[&str] = &["no", "not", "never", "nothing", "nobody", "don't", "can't", "won't", "didn't", "isn't", "nahi", "nahin", "नहीं", "मत", "कभी"];
const ME: &[&str] = &["i", "me", "my", "mine", "myself", "main", "mujhe", "mera", "meri", "mere", "मैं", "मुझे", "मेरा", "मेरी", "मेरे"];
/// The head goes along with what is said.
fn nods(line: &genga_anime::speech::Line, energy: f32, seed: u64) -> Vec<Key> {
    let mut rng = Rng::new(seed);
    let mut list: Vec<Key> = vec![];
    let mut side = if rng.f32() < 0.5 { 1.0 } else { -1.0 };
    let k = 0.5 + energy;
    let mut push = |at: f32, ease: Ease, sp: [f32; 3], hd: [f32; 3]| {
        if at > list.last().map_or(0.02, |k| k.at + 0.06) { list.push(Key { at, ease, pose: Some(Posture { spine: Some(sp.map(|x| x * k)), head: Some(hd.map(|x| x * k)), ..Default::default() }) }) }
    };
    let mut free = 0.0;
    for (i, w) in line.words.iter().enumerate() {
        let v = line.phones.iter().find(|p| p.word == i && p.sound.vowel).map_or(w.start, |p| p.start);
        let low = w.text.to_lowercase();
        let ends = w.after != ' ' && w.after != ',';
        if v < free { continue }
        if NO.contains(&&*low) {
            push(v - 0.04, Ease::Smooth, [0.0, 0.0, 2.0 * side], [2.0, 0.0, 9.0 * side]);
            push(v + 0.17, Ease::Smooth, [0.0, 0.0, -2.0 * side], [3.0, 0.0, -9.0 * side]);
            push(v + 0.36, Ease::Smooth, [0.0, 0.0, 1.0 * side], [2.0, 0.0, 5.0 * side]);
            free = v + 0.7;
        } else if w.after == '?' && ends {
            push(v + 0.14, Ease::Smooth, [-1.5, 0.0, 0.0], [-5.0, 7.0 * side, 2.0 * side]);
            free = v + 0.6;
        } else if w.stress >= 0.6 {
            let a = 3.0 + 4.5 * w.stress;
            push(v - 0.1, Ease::Smooth, [-0.6, 0.0, 0.0], [-0.4 * a, 1.5 * side, 2.0 * side]);
            push(v + 0.07, Ease::Smooth, [1.4 * w.stress, 1.0 * side, 0.0], [a, 2.5 * side, 3.0 * side]);
            push(v + 0.34, Ease::Smooth, [0.5, 1.2 * side, 0.0], [1.0, 3.0 * side, 3.0 * side]);
            free = v + 0.5;
            if ends || rng.f32() < 0.4 { side = -side }
        }
    }
    if list.is_empty() { return list }
    let end = list.last().unwrap().at.max(line.length - 0.2) + 0.4;
    list.push(Key { at: end, ease: Ease::Smooth, pose: None });
    list
}
/// Hands beat on the words that matter, if they are free.
fn hands(s: &mut Session, f: &Figure, line: &genga_anime::speech::Line, seed: u64, start: f32, energy: f32) -> Result<()> {
    let fps = s.doc.scene.fps;
    let mut rng = Rng::new(seed_of(&f.name) ^ seed);
    let full = full_hand(s, f, start);
    let gap = 3.4 - 2.2 * energy;
    let mut free = 0.0f32;
    let mut last = "";
    let mut left = rng.f32() < 0.4;
    for (i, w) in line.words.iter().enumerate() {
        if w.stress < 0.6 || w.start < free { continue }
        let v = line.phones.iter().find(|p| p.word == i && p.sound.vowel).map_or(w.start, |p| p.start);
        let low = w.text.to_lowercase();
        let near = |list: &[&str]| line.words[i.saturating_sub(2)..=i].iter().any(|w| list.contains(&&*w.text.to_lowercase()));
        let name = if NO.contains(&&*low) || near(NO) { "talk_away" } else if near(ME) && last != "talk_self" && rng.f32() < 0.6 { "talk_self" } else if w.stress >= 0.95 && w.after == '!' { "talk_chop" } else { ["talk_open", "talk_beat", "talk_both", "talk_open", "talk_beat"][rng.index(5)] };
        let name = if name == last || (name == "talk_both" && full.is_some()) { "talk_beat" } else { name };
        let mut list = score(gesture(name)?.keys, None, None, 1.0)?;
        // the stroke lands on the vowel
        let at = (v - list[1].at).max(0.0);
        let (a, z) = (start + (at * fps).round(), start + ((at + list.last().unwrap().at) * fps).round());
        let taken = s.doc.object(&f.name)?.animation.nla_tracks.iter().filter(|t| t.name == "Arms").flat_map(|t| &t.strips).any(|c| c.frame_start < z && (c.frame_end > a || c.hold));
        if taken { free = w.start + 0.8; continue }
        left = match full { Some(x) => x == RIGHT, None => if rng.f32() < 0.35 { !left } else { left } };
        for k in &mut list { if let Some(p) = &mut k.pose { p.spine = None; p.head = None; } }
        if left { list = mirror(list) }
        lay_upper(s, f, a, &list, name, 0.8 + 0.4 * energy, false)?;
        free = at + list.last().unwrap().at + gap * rng.range(0.4, 1.0);
        last = name;
    }
    Ok(())
}

/// Move a character like a recorded person: motion capture or animation from a .bvh, .fbx, .glb file or another character. Works between any two figures; steps are as long as the legs allow, feet that stand still do so here too.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MocapParams {
    character: Option<String>,
    /// .bvh, .fbx, .glb, .gltf, .vrm with a skeleton that moves
    file: Option<String>,
    /// instead of a file: another character of this document
    from: Option<String>,
    /// which animation of the file, by name; default: the first
    clip: Option<String>,
    /// default: when the character's last movement ended
    frame_start: Option<f32>,
    /// use only from this second of the recording
    from_second: Option<f32>,
    /// up to this second
    to_second: Option<f32>,
    /// 2 = twice as fast
    speed: Option<f32>,
}
fn mocap_op(s: &mut Session, p: MocapParams) -> Result<Value> {
    let f = ready(s, p.character.as_deref())?;
    let start = begin(s, &f, p.frame_start)?;
    let fps = s.doc.scene.fps;
    let speed = part_of(p.speed, "speed", 1.0, 0.1, 10.0)?;
    let (doc, name) = match (&p.file, &p.from) {
        (Some(file), None) => {
            let path = s.doc.resolve_path(file);
            if file.to_lowercase().ends_with(".bvh") {
                let text = std::fs::read(&path).map_err(|e| Error::io(&path, e))?;
                (bvh::read(&String::from_utf8_lossy(&text), "Recording", fps)?, "Recording".to_string())
            } else {
                let mut t = Session::new();
                t.call("file.new", json!({ "empty": true }))?;
                t.doc.scene_mut().fps = fps;
                t.call("file.import", json!({ "path": path }))?;
                let rigs: Vec<String> = t.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|x| x.0.clone()).collect();
                let moves = |n: &&String| !t.doc.objects[*n].animation.is_empty();
                let n = rigs.iter().find(moves).or(rigs.first()).cloned().ok_or_else(|| Error::invalid(format!("{file} holds no skeleton")))?;
                (t.doc, n)
            }
        }
        (None, Some(n)) => (s.doc.clone(), find(&s.doc, n)?),
        _ => return Err(Error::invalid("pass `file`, a recording, or `from`, another character")),
    };
    let mut doc = doc;
    let clips: Vec<String> = doc.actions.iter().filter(|(_, a)| a.fcurves.iter().any(|c| c.data_path.starts_with("pose.bones["))).map(|x| x.0.clone()).collect();
    if let Some(c) = &p.clip {
        let n = clips.iter().find(|n| *n == c).or_else(|| clips.iter().find(|n| n.to_lowercase().contains(&c.to_lowercase()))).cloned().ok_or_else(|| Error::not_found("clip", c, clips.iter().map(|n| &**n)))?;
        let a = &mut doc.object_mut(&name)?.animation;
        a.nla_tracks.clear();
        a.action = Some(n);
    }
    let anim = &doc.object(&name)?.animation;
    let range = anim.action.as_ref().and_then(|a| doc.actions[a].range()).into_iter().chain(anim.nla_tracks.iter().flat_map(|t| &t.strips).map(|c| (c.frame_start, c.frame_end))).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let Some((a, b)) = range.filter(|r| r.1 > r.0) else { return Err(Error::invalid(format!("the skeleton \"{name}\" does not move{}", if clips.is_empty() { String::new() } else { format!("; its clips: {}", clips.join(", ")) }))) };
    let (first, last) = (a + p.from_second.unwrap_or(0.0).max(0.0) * fps, p.to_second.map_or(b, |t| (a + t * fps).min(b)));
    if last - first < 1.0 { return Err(Error::invalid(format!("nothing is left between these seconds; the recording is {:.1} s long", (b - a) / fps))) }
    if last - first > 60_000.0 { return Err(Error::invalid("that is too long for one clip; use `from_second` and `to_second`")) }
    let src = Figure::new(&doc, &name).map_err(|e| Error::invalid(format!("this skeleton is not a human one: {e}")))?;
    let count = ((last - first) / speed).round().max(1.0) as usize;
    let frames: Vec<f32> = (0..=count).map(|i| (first + i as f32 * speed).min(last)).collect();
    let run = stances(&doc, &src, &frames, None)?;
    let from = at_ease(&f, &now(s, &f, start, Some("Body"))?);
    let moved = retarget(&src, &run, &f, &from);
    let label = p.clip.clone().unwrap_or("mocap".into());
    let (clip, end) = lay_body(s, &f, start, &moved, &label)?;
    settle(s, &f, start, end)?;
    let z = moved.last().unwrap();
    let mut v = json!({ "character": f.name, "clip": clip, "frames": [start, end], "seconds": num(count as f32 / fps), "location": super::xyz(z.at), "facing": num(z.yaw.to_degrees()) });
    if clips.len() > 1 { v["clips_in_file"] = json!(clips) }
    Ok(v)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("act.say", say_op);
    r.op("act.jump", jump_op);
    r.op("act.sit", sit_op);
    r.op("act.stand", stand_op);
    r.op("act.look", look_op);
    r.op("act.idle", idle_op);
    r.op("act.emotion", emotion_op);
    r.op("act.reach", reach_op);
    r.op("act.hold", hold_op);
    r.op("act.give", give_op);
    r.op("act.release", release_op);
    r.op("act.pose", pose_op);
    r.op("act.gesture", gesture_op);
    r.op("act.walk", walk);
    r.op("act.run", run);
    r.op("act.turn", turn);
    r.op("act.mocap", mocap_op);
}
