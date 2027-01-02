//! `pose.match`: from a drawing back to a pose, a place and a camera.

use super::{act::{lay_body, now, ready, settle, who}, num, xyz};
use crate::*;
use image::RgbaImage;
use genga_anime::{act::{Eye, Guess, Mark, Place, Seen, Sitter, Someone, at_ease, at_limit, fit, hand_shapes, part, place, pose, shape_numbers, strike}, motion::{Figure, LEFT, RIGHT, Stance, near_angle, stop}};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Put a character into the pose of a drawing, a manga panel or a photo. Look at the picture, write down where you see the eyes, the chin, the shoulders, elbows, wrists, finger tips, hips, knees and feet, and Genga finds the pose, and the camera that sees it like that: lens, distance and angle. The answer has a picture with the drawing and the character side by side, how far every mark is off in % of the picture width, and what cannot be reached and why.
///
/// Few marks are enough: the head and one hand. The rest comes from the most fitting pose of the library, and joints never bend further than they can. L and R are the character's OWN left and right: of somebody who looks at you, eyeL is on the right side of the picture. `pose` in the answer is the pose in the notation of act.pose, to use again or to change.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MatchParams {
    character: Option<String>,
    /// {"eyeL": [x, y], ...} from the top left corner: in pixels, or as shares of width and height when all are 0 to 1. Places: eyeL eyeR nose mouth chin crown forehead earL earR neck shoulderL elbowL wristL palmL hipL kneeL ankleL heelL toeL, finger tips thumbL indexL middleL ringL littleL, and the same with R. They may lie outside of the picture
    #[serde(default)]
    marks: BTreeMap<String, [f32; 2]>,
    /// what is not to be seen: ["wristL", "legs", "eyes"]. It ends up behind something or outside of the picture; eyes that are hidden mean a person seen from behind
    #[serde(default)]
    hidden: Vec<String>,
    /// what the person does, if you know: names of poses, the most likely first, as "sit_floor" (act.pose lists them)
    like: Option<Names>,
    /// where the body turns to in the picture: front, back, left, right, front_left ... (left = the left side of the picture)
    facing: Option<String>,
    /// where the picture is seen from: level, low, below, high, above, top (straight down). Say it when you see it: marks alone tell little about it
    from: Option<String>,
    /// nothing touches the ground: jumping, falling
    #[serde(default)]
    air: bool,
    /// shapes of the hands: {"left": "fist"}: open, flat, point, hold, claw ...
    #[serde(default)]
    hands: BTreeMap<String, String>,
    /// several characters in one picture: {"Mira": {"marks": .., "hidden": ..}, "Ken": {..}} instead of `character` and `marks`
    #[serde(default)]
    people: BTreeMap<String, Person>,
    /// the drawing: .png, .jpg or .webp
    picture: Option<String>,
    /// [width, height] of the drawing when there is no file
    size: Option<[u32; 2]>,
    /// a camera that stays as it is; the characters then move to where the picture has them. Without it, or with a name that is not there yet, a camera is made, and the character with the most marks stays
    camera: Option<String>,
    /// default true: when the person is drawn with wider shoulders, a larger head or a larger hand towards the lens than the character has, use its cheats for that (expressions wideShoulders, bigHead, bigLeftHand, bigRightHand). false: keep its own proportions
    cheat: Option<bool>,
    /// true: find the lens, distance and angle again for a camera that is there. Default: only when it is new
    fit_camera: Option<bool>,
    /// default: at once, at the current frame
    frame: Option<f32>,
    /// time to get into the pose from what the character did before; default 0 = at once
    seconds: Option<f32>,
    /// default true; false only answers
    apply: Option<bool>,
    /// where the picture with both side by side goes; default: match_<character>.png next to the document
    path: Option<String>,
}
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Person {
    marks: BTreeMap<String, [f32; 2]>,
    #[serde(default)]
    hidden: Vec<String>,
    like: Option<Names>,
    facing: Option<String>,
    #[serde(default)]
    air: bool,
    #[serde(default)]
    hands: BTreeMap<String, String>,
}

/// Off by more than this, in shares of the picture width, is told.
const OFF: f32 = 0.02;

fn match_op(s: &mut Session, p: MatchParams) -> Result<Value> {
    let mut people = p.people;
    if people.is_empty() {
        people.insert(who(s, p.character.as_deref())?.name, Person { marks: p.marks, hidden: p.hidden, like: p.like, facing: p.facing, air: p.air, hands: p.hands });
    } else if p.character.is_some() || !p.marks.is_empty() {
        return Err(Error::invalid("either `character` with `marks`, or `people` with marks for each"));
    }

    // ---- the picture
    let drawing = p.picture.as_ref().map(|f| { let f = s.doc.resolve_path(f); image::open(&f).map(|i| i.into_rgba8()).map_err(|e| Error::invalid(format!("{}: {e}", f.display()))) }).transpose()?;
    let (w, h) = match (&drawing, p.size) {
        (Some(d), _) => d.dimensions(),
        (None, Some([w, h])) if w > 0 && h > 0 => (w, h),
        _ => return Err(Error::invalid("pass the `picture`, or its `size` [width, height]")),
    };
    let wide = w as f32 / h as f32;
    if !(0.15..=7.0).contains(&wide) { return Err(Error::invalid(format!("a picture of {w}x{h} is too narrow for a camera; cut it"))) }
    let shares = people.values().flat_map(|x| x.marks.values()).flatten().all(|v| (-0.3..=1.3).contains(v));
    // shares of the width from the middle, y up
    let to = |[x, y]: [f32; 2]| if shares { vec2(x - 0.5, (0.5 - y) / wide) } else { vec2(x / w as f32 - 0.5, (0.5 * h as f32 - y) / w as f32) };
    let pixel = |v: Vec2| vec2((v.x + 0.5) * w as f32, 0.5 * h as f32 - v.y * w as f32);
    let back = |v: Vec2| if shares { json!([num(v.x + 0.5), num(0.5 - v.y * wide)]) } else { let q = pixel(v); json!([q.x.round(), q.y.round()]) };

    // ---- who
    let frame = p.frame.unwrap_or(s.doc.scene.frame_current).round();
    let apply = p.apply.unwrap_or(true);
    let mut figures = vec![];
    for n in people.keys() {
        let f = if apply { ready(s, Some(n))? } else { who(s, Some(n))? };
        if figures.iter().any(|x: &Figure| x.name == f.name) { return Err(Error::invalid(format!("{} is in the picture twice", f.name))) }
        figures.push(f);
    }
    let mut folk = vec![];
    for (f, (name, x)) in figures.iter().zip(&people) {
        let stand = now(s, f, frame, Some("Body"))?;
        let home = Stance { at: stand.at, yaw: stand.yaw, ..strike(f, &at_ease(f, &stand), &pose("stand")?)? };
        folk.push(Sitter::new(f, seen(name, x, &to)?, home, true).cheating(p.cheat.unwrap_or(true)));
    }

    // ---- the camera
    let given = p.camera.as_ref().filter(|n| s.doc.objects.contains_key(*n) && p.fit_camera != Some(true)).cloned();
    if given.is_none() && p.fit_camera == Some(false) { return Err(Error::invalid("`fit_camera` false needs the name of a `camera` that is there")) }
    let (sw, sh) = s.doc.scene.render.size();
    // the drawing lies inside of the film picture, as large as it can
    let inside = |half: Vec2| { let film = half.x / half.y; if wide > film { half.x } else { half.y * wide } };
    let eye = match &given {
        Some(n) => {
            let e = s.eval_at(frame);
            let ObjectData::Camera(data) = &s.doc.object(n)?.data else { return Err(Error::invalid(format!("\"{n}\" is not a camera"))) };
            let c = s.doc.cameras.get(data).cloned().ok_or_else(|| Error::not_found("camera", n, s.doc.cameras.keys().map(|k| &**k)))?;
            if c.kind == CameraKind::Ortho { return Err(Error::invalid(format!("\"{n}\" has no perspective (ORTHO); pose.match needs a camera with a lens"))) }
            let m = e.objects.get(&**n).map(|o| o.matrix_world).ok_or_else(|| Error::invalid(format!("the camera \"{n}\" is hidden")))?;
            let half = c.half_extent(sw, sh);
            let long = 0.5 / inside(half);
            let shift = 2.0 * half.max_element();
            let (_, turn, at) = m.to_scale_rotation_translation();
            Some(Eye { at, turn, long, off: -vec2(c.shift_x, c.shift_y) * shift * long })
        }
        None => None,
    };
    let fixed = eye.is_some();
    let tilt = p.from.as_ref().map(|w| match &*w.to_lowercase() {
        "level" | "eye_level" => Ok(0.0f32), "low" => Ok(14.0), "below" | "from_below" => Ok(30.0), "high" => Ok(-20.0), "above" | "from_above" => Ok(-42.0), "top" => Ok(-80.0),
        _ => Err(Error::not_found("direction", w, ["level", "low", "below", "high", "above", "top"])),
    }).transpose()?.map(f32::to_radians);
    if tilt.is_some() && fixed { return Err(Error::invalid(format!("`from` is for a camera that is looked for; \"{}\" stays as it is. `fit_camera`: true changes it", given.as_deref().unwrap_or("")))) }
    s.progress(0.1, "trying poses")?;
    let (mut found, folk) = fit(folk, wide, eye, tilt)?;
    for x in &mut found.folk { x.yaw = near_angle(x.yaw, 0.0) }

    // ---- what came out
    let stances: Vec<Stance> = folk.iter().zip(&found.folk).map(|(w, x)| Ok(Stance { at: x.at, yaw: x.yaw, ..strike(w.figure, &w.home, &pose(&x.text())?)? })).collect::<Result<_>>()?;
    let mut out = json!({});
    let (mut dots, mut all_off, mut told) = (vec![], vec![], serde_json::Map::new());
    for ((w, x), st) in folk.iter().zip(&found.folk).zip(&stances) {
        let mut off = serde_json::Map::new();
        let mut far = vec![];
        for m in &w.seen.marks {
            let q = w.seen_at(&found.eye, st, m.place).truncate();
            let d = q.distance(m.at);
            dots.push((m.name.clone(), m.at, q));
            off.insert(m.name.clone(), percent(d));
            all_off.push(d);
            if d > OFF { far.push((m, d, q)) }
        }
        let mut one = json!({ "pose": x.text(), "began_with": x.from, "off": off });
        if !far.is_empty() {
            far.sort_by(|a, b| b.1.total_cmp(&a.1));
            one["cannot"] = json!(far.iter().map(|(m, d, q)| json!({ "mark": m.name, "off": percent(*d), "asked": back(m.at), "is_at": back(*q), "why": why(w, x, st, &found, m) })).collect::<Vec<_>>());
        }
        if !w.cheats.is_empty() { one["cheats"] = Value::Object(w.cheats.iter().map(|(n, v)| (n.to_string(), num(*v))).collect()) }
        if !fixed && !w.free { one["stays_at"] = xyz(x.at) } else { one["at"] = xyz(x.at); one["yaw"] = num(x.yaw.to_degrees()) }
        told.insert(w.figure.name.clone(), one);
    }
    swapped(s, &folk, &found, wide, (eye, tilt))?;
    let mean = all_off.iter().sum::<f32>() / all_off.len().max(1) as f32;
    out["mean_off"] = percent(mean);
    let first = folk[0].figure.name.clone();

    // ---- the camera
    if given.is_none() {
        let name = p.camera.clone().unwrap_or("Match".into());
        // half the width that the picture has at one metre, then what the film sees around it
        let half = 0.5 / found.eye.long;
        let film = sw as f32 / sh.max(1) as f32;
        let across = if wide > film { half } else { half / wide * film };
        let long_side = if sw >= sh { across } else { across / film };
        let lens = 18.0 / long_side;
        let r = quat_to_euler(found.eye.turn, RotationMode::Xyz);
        if apply {
            if s.doc.objects.get(&name).is_some_and(|o| !matches!(o.data, ObjectData::Camera(_))) { return Err(Error::invalid(format!("\"{name}\" is not a camera; give another name in `camera`"))) }
            if s.doc.objects.contains_key(&name) { s.sub("object.delete", json!({ "objects": [name] }))?; }
            s.sub("camera.add", json!({ "name": name, "location": found.eye.at.to_array(), "rotation": r.to_array().map(f32::to_degrees), "lens": lens, "active": true }))?;
            let ObjectData::Camera(data) = s.doc.object(&name)?.data.clone() else { unreachable!("it was made as a camera") };
            // a hand in front of the lens
            if let Some(c) = s.doc.cameras.get_mut(&data) { std::sync::Arc::make_mut(c).clip_start = 0.02 }
        }
        let look = found.eye.turn * Vec3::NEG_Z;
        let head = stances[0].place(folk[0].figure.scale).transform_point3(folk[0].figure.joints(&stances[0])[*folk[0].figure.bones.head.last().unwrap()].at);
        out["camera"] = json!({ "name": name, "lens": num(lens.round()), "to_the_head": num(found.eye.at.distance(head)), "location": xyz(found.eye.at), "rotation": super::degrees(r), "looks": if look.z > 0.05 { format!("up by {:.0} degrees", look.z.asin().to_degrees()) } else if look.z < -0.05 { format!("down by {:.0} degrees", -look.z.asin().to_degrees()) } else { "level".into() } });
    }

    // ---- into the document
    if apply {
        for (w, st) in folk.iter().zip(&stances) {
            let f = w.figure;
            let first = s.doc.scene.frame_start as f32;
            let label = format!("match {}", if folk.len() > 1 { "picture" } else { "pose" });
            let seconds = p.seconds.unwrap_or(0.0).clamp(0.0, 60.0);
            let steps = (seconds * s.doc.scene.fps).round() as usize;
            let from = now(s, f, frame, Some("Accent"))?;
            let run: Vec<Stance> = if steps == 0 { vec![st.clone(); 2] } else { (0..=steps).map(|i| { let t = i as f32 / steps as f32; f.mix(&from, st, t * t * (3.0 - 2.0 * t)) }).collect() };
            // nothing else happens yet: it is like that from the beginning
            let start = if steps == 0 && frame <= first { first } else { frame };
            let (clip, end) = lay_body(s, f, start, &run, &label)?;
            settle(s, f, start, end)?;
            // how head and shoulders are is drawn too: what a look or a feeling adds to them ends here, the face stays
            for t in s.doc.object_mut(&f.name)?.animation.nla_tracks.iter_mut().filter(|t| ["Look", "Mood"].contains(&&*t.name)) {
                if steps == 0 { stop(&mut t.strips, start - 1.0, 0.0) } else { stop(&mut t.strips, end, steps as f32) }
                t.strips.retain(|c| c.frame_end < start || c.frame_start > start || steps > 0);
            }
            let t = told.get_mut(&f.name).unwrap();
            // drawn wider or larger than built: from here on; before, as it was
            for n in ["wideShoulders", "bigHead", "bigLeftHand", "bigRightHand"] {
                let v = w.cheats.iter().find(|c| c.0 == n).map_or(0.0, |c| c.1);
                let was = s.range(&[&f.name], &[start])?[0][0].object.expressions.get(n).copied().unwrap_or(0.0);
                if v == was || !f.armature.expressions.contains_key(n) { continue }
                s.doc.object_mut(&f.name)?.expressions.entry(n.into()).or_insert(0.0);
                let path = format!("expressions[{}]", props::quote(n));
                if start > first && was == 0.0 { s.doc.key(Kind::Object, &f.name, &path, first, &[0.0], Interpolation::Constant)? }
                s.doc.key(Kind::Object, &f.name, &path, start, &[v], Interpolation::Constant)?;
            }
            t["clip"] = json!(clip);
            t["frames"] = json!([start, end]);
        }
    }

    if apply {
        for w in &folk {
            let n = &w.figure.name;
            if super::shot::hem_high(s, n, &[frame])?.is_some() { s.note(format!("in this pose the skirt of \"{n}\" is above the middle of the thigh; give marks for the knees, another pose, or trousers (character.outfit)")) }
        }
    }

    // ---- side by side
    let path = s.doc.resolve_path(p.path.as_deref().unwrap_or(&format!("//match_{}.png", first.replace(['/', '\\', ' '], "_"))));
    let path = std::path::absolute(&path).unwrap_or(path);
    if let Some(d) = path.parent() { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))? }
    if apply {
        s.progress(0.8, "drawing")?;
        let big = if w >= h { 800.0 / w as f32 } else { 800.0 / h as f32 };
        let (pw, ph) = (((w as f32 * big).round() as u32).max(16), ((h as f32 * big).round() as u32).max(16));
        let ours = shot(s, &found.eye, frame, (pw, ph))?;
        side_by_side(drawing.as_ref(), &ours, &dots, wide).save(&path).map_err(|e| Error::io(&path, e))?;
        out["path"] = json!(path);
    }
    if told.len() == 1 {
        for (k, v) in told.into_iter().next().unwrap().1.as_object().unwrap() { out[k] = v.clone() }
        out["character"] = json!(first);
    } else { out["people"] = Value::Object(told) }
    Ok(out)
}

fn percent(d: f32) -> Value {
    json!((d as f64 * 1000.0).round() / 10.0)
}
/// The marks as numbers, mistakes told.
fn seen(name: &str, x: &Person, to: &impl Fn([f32; 2]) -> Vec2) -> Result<Seen> {
    let mut marks: Vec<Mark> = vec![];
    for (word, at) in &x.marks {
        let (n, place) = place(word)?;
        if !at.iter().all(|v| v.is_finite()) { return Err(Error::invalid(format!("{name}, {word}: [x, y] in the picture, not {at:?}"))) }
        if marks.iter().any(|m| m.name == n) { return Err(Error::invalid(format!("{name}: {n} is there twice"))) }
        marks.push(Mark { name: n, place, at: to(*at) });
    }
    if marks.len() < 2 { return Err(Error::invalid(format!("{name}: at least two marks, better four: both eyes, the chin and a hand"))) }
    let mut hidden = vec![];
    for word in &x.hidden { for n in part(word)? { if !marks.iter().any(|m| m.name == n) { hidden.push(place(&n)?.1) } } }
    let like: Vec<String> = x.like.iter().flat_map(|n| n.list().to_vec()).map(|n| { pose(&n)?; Ok(n.to_lowercase().replace([' ', '-'], "_")) }).collect::<Result<_>>()?;
    let facing = x.facing.as_ref().map(|w| {
        let l = w.to_lowercase();
        let mut d = Vec2::ZERO;
        for (n, v) in [("front", Vec2::Y), ("back", Vec2::NEG_Y), ("left", Vec2::NEG_X), ("right", Vec2::X)] { if l.contains(n) { d += v } }
        d.try_normalize().ok_or_else(|| Error::invalid(format!("facing \"{w}\": front, back, left, right, front_left, front_right, back_left or back_right")))
    }).transpose()?;
    let mut hands = [None, None];
    for (side, shape) in &x.hands {
        let i = match side.to_lowercase().as_str() { "left" | "l" => vec![LEFT], "right" | "r" => vec![RIGHT], "both" => vec![LEFT, RIGHT], _ => return Err(Error::invalid(format!("hands: {{\"left\": \"fist\", \"right\": \"open\"}}, not \"{side}\""))) };
        if shape_numbers(shape).is_none() { return Err(Error::not_found("hand shape", shape, hand_shapes())) }
        for k in i { hands[k] = Some(shape.clone()) }
    }
    Ok(Seen { marks, hidden, like, facing, air: x.air, hands })
}

/// Why a mark is not where it should be.
fn why(w: &Sitter, x: &Someone, st: &Stance, g: &Guess, m: &Mark) -> String {
    let f = w.figure;
    let scale = f.scale;
    // the chain that carries it: from the trunk outwards
    let (side, arm, chain): (usize, bool, &[fn(usize) -> Place]) = match m.place {
        Place::Elbow(s) => (s, true, &[Place::Shoulder, Place::Elbow]),
        Place::Wrist(s) | Place::Palm(s) | Place::Tip(s, _) => (s, true, &[Place::Shoulder, Place::Elbow, Place::Wrist]),
        Place::Knee(s) => (s, false, &[Place::Hip, Place::Knee]),
        Place::Ankle(s) | Place::Heel(s) | Place::Toe(s) => (s, false, &[Place::Hip, Place::Knee, Place::Ankle]),
        _ => {
            return if matches!(m.place, Place::Shoulder(_) | Place::Hip(_) | Place::Neck) { format!("{}'s trunk has other proportions than the drawing, or the marks of the head and the trunk do not go together", f.name) } else { format!("{}'s head has other proportions than the drawn one, or a mark of the face is wrong", f.name) };
        }
    };
    let asked = |p: Place| w.seen.marks.iter().find(|k| k.place == p).map(|k| k.at);
    let at = |p: Place| w.seen_at(&g.eye, st, p);
    let limb = if arm { "arm" } else { "leg" };
    // metres between two marks if they were as far away as the first one is
    let own = |a: Place, b: Place| -> f32 {
        let (u, l, e) = if arm { let [u, l, e] = f.bones.arm[side]; (u, l, e) } else { let [u, l, e] = f.bones.leg[side]; (u, l, e) };
        let r = |b: usize| f.rest[b].at;
        let (up, low) = (r(u).distance(r(l)) * scale, r(l).distance(r(e)) * scale);
        match (a, b) { (Place::Shoulder(_) | Place::Hip(_), Place::Elbow(_) | Place::Knee(_)) => up, (Place::Shoulder(_) | Place::Hip(_), _) => up + low, _ => low }
    };
    for n in (1..chain.len()).rev() {
        for k in 0..n {
            let (a, b) = (chain[k](side), chain[n](side));
            let (from, end) = (asked(a).unwrap_or(at(a).truncate()), if n + 1 == chain.len() && !matches!(m.place, Place::Elbow(_) | Place::Knee(_)) { asked(b).or((b == m.place).then_some(m.at)) } else { asked(b) });
            let Some(end) = end else { continue };
            let need = from.distance(end) / g.eye.long * at(a).z.min(at(b).z);
            let have = own(a, b);
            if need > have * 1.04 {
                let part = match (k, n, arm) { (0, 1, true) => "upper arm", (1, 2, true) => "forearm", (0, 1, false) => "thigh", (1, 2, false) => "shin", (_, _, true) => "arm", _ => "leg" };
                return format!("{}'s {part} is too short: these marks ask for {:.2} m, it has {:.2} m", f.name, need, have);
            }
        }
    }
    // longer than the drawn limb: it keeps its direction instead of coming towards the viewer
    if let Some(n) = chain.iter().position(|c| c(side) == m.place).filter(|n| *n > 0) {
        let (a, from) = (chain[n - 1](side), at(chain[n - 1](side)).truncate());
        let (drawn, ours) = (asked(a).unwrap_or(from).distance(m.at), from.distance(at(m.place).truncate()));
        if ours > 1.05 * drawn { return format!("{}'s {limb} is longer than the drawn one, by {:.0} % here, and keeps its direction{}", f.name, (ours / drawn.max(1e-4) - 1.0) * 100.0, if arm { "; mark the palm too if the hand must touch something there" } else { "" }) }
    }
    let ends = at_limit(f, x, side, arm);
    if !ends.is_empty() { return format!("a joint is at its end: {} no further", ends.join(", ")) }
    if matches!(m.place, Place::Tip(..)) { return "the hand or the finger is drawn longer than this one, or curled in another way; `hands` can name its shape".into() }
    format!("the other marks of this {limb} pull elsewhere, or a mark is wrong; look at the picture")
}

/// Were left and right mixed up? Then the marks fit much better the other way round.
fn swapped(s: &mut Session, folk: &[Sitter], g: &Guess, wide: f32, (eye, tilt): (Option<Eye>, Option<f32>)) -> Result<()> {
    let off = |folk: &[Sitter], g: &Guess| {
        let all: Vec<f32> = folk.iter().zip(&g.folk).flat_map(|(w, x)| { let st = w.stance(x); w.seen.marks.iter().map(|m| w.seen_at(&g.eye, &st, m.place).truncate().distance(m.at)).collect::<Vec<_>>() }).collect();
        all.iter().sum::<f32>() / all.len().max(1) as f32
    };
    let now = off(folk, g);
    // a strange pose can hide it too: then the marks are met but the cost is high
    if now < 0.015 && g.cost < 9.0 * folk.len() as f32 { return Ok(()) }
    let turned: Vec<Sitter> = folk.iter().map(|w| {
        let mut seen = w.seen.clone();
        for m in &mut seen.marks {
            let Some(n) = m.name.strip_suffix('L').map(|b| format!("{b}R")).or_else(|| m.name.strip_suffix('R').map(|b| format!("{b}L"))) else { continue };
            if let Ok((name, place)) = place(&n) { (m.name, m.place) = (name, place) }
        }
        Sitter::new(w.figure, seen, w.home.clone(), true).cheating(w.cheat)
    }).collect();
    let (other, turned) = fit(turned, wide, eye, tilt)?;
    let then = off(&turned, &other);
    if then < 0.5 * now && other.cost < 0.5 * g.cost { s.note(format!("L and R look mixed up: the other way round the marks are off by {:.1} % instead of {:.1} %. eyeL is the character's own left eye, on the right side of the picture when they look at you", then * 100.0, now * 100.0)) }
    Ok(())
}

/// What the found camera sees, in the shape of the drawing.
fn shot(s: &mut Session, eye: &Eye, frame: f32, (w, h): (u32, u32)) -> Result<RgbaImage> {
    let mut doc = s.doc.clone();
    let half = 0.5 / eye.long;
    let long_side = if w >= h { half } else { half * h as f32 / w as f32 };
    let longest = 2.0 * long_side;
    let cam = Camera { lens: 18.0 / long_side, sensor_width: 36.0, shift_x: -eye.off.x / eye.long / longest, shift_y: -eye.off.y / eye.long / longest, clip_start: 0.02, ..Default::default() };
    let name = "genga match".to_string();
    doc.cameras.insert(name.clone(), std::sync::Arc::new(cam));
    let mut o = Object { data: ObjectData::Camera(name.clone()), location: eye.at, ..Default::default() };
    o.rotation_mode = RotationMode::Quaternion;
    o.rotation_quaternion = eye.turn;
    doc.objects.insert(name.clone(), std::sync::Arc::new(o));
    let sc = doc.scene_mut();
    (sc.camera, sc.render.use_motion_blur) = (Some(name), false);
    sc.markers.clear();
    sc.strips.clear();
    sc.render.samples = sc.render.samples.min(8);
    let e = s.eval_render(&doc, frame);
    s.renderer()?;
    let mut r = s.take_renderer().ok_or_else(|| Error::other("the renderer is gone"))?;
    let set = e.scene.render.clone();
    let f = (|| { r.sync(&e)?; r.render(&genga_render::View { width: w, height: h, ..genga_render::View::of(&e)? }, &set, &mut |_| true) })();
    s.give_renderer(r);
    Ok(genga_render::post::finish(f?, &e.scene, frame))
}
/// The drawing with the marks, and the character with the same marks and where they came to lie.
fn side_by_side(drawing: Option<&RgbaImage>, ours: &RgbaImage, dots: &[(String, Vec2, Vec2)], wide: f32) -> RgbaImage {
    const GAP: u32 = 8;
    let (w, h) = ours.dimensions();
    let mut out = RgbaImage::from_pixel(2 * w + GAP, h, image::Rgba([24, 24, 26, 255]));
    let left = drawing.map(|d| image::imageops::resize(d, w, h, image::imageops::FilterType::Triangle)).unwrap_or(RgbaImage::from_pixel(w, h, image::Rgba([70, 70, 74, 255])));
    for (at, p) in [(0, &left), (w + GAP, ours)] {
        for (x, y, c) in p.enumerate_pixels() {
            let a = c[3] as u32;
            let mix = |k: usize| ((c[k] as u32 * a + 235 * (255 - a)) / 255) as u8;
            out.put_pixel(at + x, y, image::Rgba([mix(0), mix(1), mix(2), 255]));
        }
    }
    let size = h.min(w) as f32;
    let to = |v: Vec2, x: u32| vec3((v.x + 0.5) * w as f32 + x as f32, (0.5 - v.y * wide) * h as f32, 0.0);
    let (red, green, dark) = ([230, 40, 40], [30, 170, 70], [20, 20, 20]);
    let mut names = Doc::empty();
    let r = (size / 130.0).max(2.5);
    for (n, asked, is) in dots {
        for x in [0, w + GAP] {
            let a = to(*asked, x);
            if a.x < x as f32 - r || a.x > (x + w) as f32 + r { continue }
            super::guides::blob(&mut out, a, a, r + 1.5, false, dark);
            super::guides::blob(&mut out, a, a, r, false, red);
        }
        let (a, b) = (to(*asked, w + GAP), to(*is, w + GAP));
        if a.x > (w + GAP) as f32 && b.x > (w + GAP) as f32 {
            super::guides::blob(&mut out, a, b, 1.0, false, green);
            super::guides::blob(&mut out, b, b, r * 0.8, false, green);
        }
        let l = to(*asked, 0);
        if l.x < 0.0 || l.x > w as f32 { continue }
        let (sw, sh) = (out.width() as f32, out.height() as f32);
        names.scene_mut().strips.push(Strip { name: n.clone(), channel: 1, frame_start: 0.0, frame_end: 1.0, mute: false, fade_in: 0.0, fade_out: 0.0,
            key: None, grade: None, kind: StripKind::Text(TextStrip { text: n.clone(), size: 0.022 * size / sh, outline: 0.5, color: [1.0, 1.0, 1.0, 1.0], location: Some([(l.x + 0.035 * size).min(w as f32 - 0.04 * size) / sw, 1.0 - (l.y - 0.022 * size) / sh]), ..Default::default() }) });
    }
    genga_video::Overlay::default().draw(&mut out, &names, 0.0);
    out
}

pub(crate) fn register(r: &mut Registry) {
    r.op("pose.match", match_op);
}
