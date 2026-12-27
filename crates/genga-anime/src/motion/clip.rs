//! Acting as clips on layers. Every kind of movement has its own layer, so that a wave does not stop
//! the walk below it, and what is on a layer are ordinary actions that people can edit.

use super::figure::*;
use genga_core::*;
use genga_eval::Evaluator;

/// The layers of a character, lowest first.
pub const LAYERS: &[&str] = &["Body", "Carry", "Arms", "Grip", "Look", "Accent", "Mood", "Life", "Face", "Lips"];

/// What a character looks like at some frames, with the layers up to `top` (all of them for `None`).
pub fn stances(doc: &Doc, f: &Figure, frames: &[f32], top: Option<&str>) -> Result<Vec<Stance>> {
    let top = top.and_then(|t| LAYERS.iter().position(|l| *l == t));
    let first = frames.iter().copied().fold(f32::MAX, f32::min);
    let last = frames.iter().copied().fold(f32::MIN, f32::max);
    let mut d = doc.clone();
    let mut gone = vec![];
    for t in &mut d.object_mut(&f.name)?.animation.nla_tracks {
        t.mute |= top.is_some_and(|top| rank(&t.name).is_some_and(|r| r > top));
        // only what matters at these frames: a long film has hundreds of clips
        let before = t.strips.iter().filter(|s| s.frame_end <= first).map(|s| s.frame_end).fold(f32::MIN, f32::max);
        let mute = t.mute;
        t.strips.retain(|s| {
            let keep = !mute && s.frame_start <= last && s.frame_end >= before;
            if !keep { gone.push(s.action.clone()) }
            keep
        });
    }
    d.actions.retain(|n, _| !gone.contains(n));
    // hair and skirts would be simulated from the first frame on
    if let ObjectData::Armature(a) = &d.object(&f.name)?.data {
        let a = a.clone();
        if !d.armature(&a)?.springs.is_empty() { d.armature_mut(&a)?.springs.clear() }
    }
    Ok(Evaluator::new().range(&d, &[&f.name], frames)?.remove(0).iter().map(|s| f.read(s)).collect())
}
/// "Accent 2" -> the place of "Accent".
pub fn rank(track: &str) -> Option<usize> {
    let name = track.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    LAYERS.iter().position(|l| *l == name)
}

/// How a clip goes on its layer.
#[derive(Clone, Debug)]
pub struct Put<'a> {
    pub layer: &'a str,
    /// name of the clip and its action
    pub name: &'a str,
    pub blend: NlaBlend,
    pub blend_in: f32,
    pub blend_out: f32,
    /// keep the last pose until the next clip
    pub hold: bool,
    pub repeat: f32,
    /// what was on the layer during this time goes, also for clips that add to what is below
    pub alone: bool,
}
impl Default for Put<'_> {
    fn default() -> Self {
        Put { layer: "Body", name: "Clip", blend: NlaBlend::Replace, blend_in: 0.0, blend_out: 0.0, hold: true, repeat: 1.0, alone: false }
    }
}

/// Lay an action on a character's layer from `start` to `end`. On a layer that is taken, `Replace` clips
/// win over what was there; others get a layer of their own beside it. Returns the clip's name.
pub fn lay(doc: &mut Doc, rig: &str, action: Action, start: f32, put: &Put) -> Result<String> {
    let (a, b) = action.range().ok_or_else(|| Error::other("an empty clip"))?;
    let b = if b > a { b } else { a + 1.0 };
    let end = start + (b - a) * put.repeat;
    let action = doc.add_action(&format!("{rig} {}", put.name), action);
    let anim = &mut doc.object_mut(rig)?.animation;
    let used = |n: &str| anim.nla_tracks.iter().any(|t| t.strips.iter().any(|s| s.name == n));
    let name = unique_name(put.name, used);
    let strip = NlaStrip {
        name: name.clone(), action, frame_start: start, frame_end: end, action_frame_start: a, action_frame_end: b,
        repeat: put.repeat, blend_type: put.blend, blend_in: put.blend_in.min((end - start) / 2.0), blend_out: put.blend_out.min((end - start) / 2.0), hold: put.hold,
        ..Default::default()
    };
    let free = |t: &NlaTrack| t.strips.iter().all(|o| o.frame_end <= start || o.frame_start >= end);
    let own = rank(put.layer);
    let same = |t: &NlaTrack| if own.is_some() { rank(&t.name) == own } else { t.name == put.layer };
    let at = if put.blend == NlaBlend::Replace || put.alone {
        anim.nla_tracks.iter().position(|t| t.name == put.layer)
    } else {
        anim.nla_tracks.iter().position(|t| same(t) && free(t))
    };
    let at = at.unwrap_or_else(|| {
        let name = unique_layer(put.layer, &anim.nla_tracks);
        // above everything that belongs below; layers that people made stay on top of ours
        let i = anim.nla_tracks.iter().rposition(|t| match (rank(&t.name), own) { (Some(a), Some(b)) => a <= b, (None, None) => true, _ => false }).map_or(0, |i| i + 1);
        anim.nla_tracks.insert(i, NlaTrack { name, ..Default::default() });
        i
    });
    let strips = &mut anim.nla_tracks[at].strips;
    clear_range(strips, start, end);
    strips.push(strip);
    strips.sort_by(|a, b| a.frame_start.total_cmp(&b.frame_start));
    Ok(name)
}
/// Keep an action as a clip of its own, the way files with several clips are kept: on a muted layer of its name, in place of
/// the one that was there. It does not play until it is asked for.
pub fn lay_quietly(doc: &mut Doc, object: &str, name: &str, action: Action) -> Result<()> {
    let (a, b) = action.range().ok_or_else(|| Error::other("an empty clip"))?;
    drop_clips(doc, object, |layer, _| layer == name)?;
    let action = doc.add_action(&format!("{object} {name}"), action);
    let tracks = &mut doc.object_mut(object)?.animation.nla_tracks;
    tracks.retain(|t| t.name != name);
    let strip = NlaStrip { name: name.into(), action, frame_start: a, frame_end: b.max(a + 1.0), action_frame_start: a, action_frame_end: b.max(a + 1.0), ..Default::default() };
    tracks.push(NlaTrack { name: name.into(), mute: true, strips: vec![strip], ..Default::default() });
    Ok(())
}
fn unique_layer(base: &str, tracks: &[NlaTrack]) -> String {
    (1..).map(|i| if i == 1 { base.to_string() } else { format!("{base} {i}") }).find(|n| !tracks.iter().any(|t| t.name == *n)).unwrap()
}
/// Make room on a layer: clips end where the new one starts, or go away when it covers them.
fn clear_range(strips: &mut Vec<NlaStrip>, start: f32, end: f32) {
    strips.retain_mut(|s| {
        if s.frame_end <= start || s.frame_start >= end {
            return true;
        }
        let per = (s.action_frame_end - s.action_frame_start) * s.scale;
        if s.frame_start < start - 0.5 {
            s.frame_end = start;
            s.repeat = (start - s.frame_start) / per.max(1e-3);
            s.blend_out = 0.0;
            return true;
        }
        // what goes on after the new clip keeps its end
        if s.frame_end > end + 0.5 && s.repeat == 1.0 && !s.use_reverse {
            s.action_frame_start += (end - s.frame_start) / s.scale;
            s.frame_start = end;
            s.blend_in = 0.0;
            return true;
        }
        false
    });
}

/// Clips that would hold their last pose for ever do so until `at`, and fade out during the last `fade` frames.
pub fn finish(strips: &mut [NlaStrip], at: f32, fade: f32) {
    for i in 0..strips.len() {
        let next = strips.get(i + 1).map_or(f32::MAX, |n| n.frame_start);
        let c = &mut strips[i];
        if !c.hold || c.frame_end > at || next <= at { continue }
        if c.repeat == 1.0 && !c.use_reverse {
            // past its last key an action stays as it is
            c.action_frame_end += (at - c.frame_end) / c.scale;
            c.frame_end = at;
        }
        c.hold = false;
        c.blend_out = fade.min((c.frame_end - c.frame_start) / 2.0);
    }
}

/// The same for clips that are still going on: nothing of them is left after `at`.
pub fn stop(strips: &mut [NlaStrip], at: f32, fade: f32) {
    finish(strips, at, fade);
    for c in strips.iter_mut().filter(|c| c.frame_start < at && c.frame_end > at) {
        if c.repeat == 1.0 && !c.use_reverse { c.action_frame_end -= (c.frame_end - at) / c.scale }
        (c.frame_end, c.hold, c.blend_out) = (at, false, fade.min((at - c.frame_start) / 2.0));
    }
}

/// Take clips away, and their actions if nobody else uses them.
pub fn drop_clips(doc: &mut Doc, rig: &str, gone: impl Fn(&str, &NlaStrip) -> bool) -> Result<usize> {
    let mut actions = vec![];
    for t in &mut doc.object_mut(rig)?.animation.nla_tracks {
        let layer = t.name.clone();
        t.strips.retain(|s| if gone(&layer, s) { actions.push(s.action.clone()); false } else { true });
    }
    let n = actions.len();
    if n > 0 {
        let free: Vec<String> = doc.orphans().into_iter().filter(|(k, a)| *k == Kind::Action && actions.contains(a)).map(|(_, a)| a).collect();
        for a in free { doc.remove(Kind::Action, &a)? }
    }
    Ok(n)
}

/// Which bones a clip moves, and whether it moves the character through the world.
pub struct Mask {
    pub bones: Vec<usize>,
    pub travel: bool,
}
impl Mask {
    pub fn all(f: &Figure) -> Mask {
        let mut bones: Vec<usize> = f.body.roles.values().copied().filter(|b| !f.bones.eyes.contains(&Some(*b))).collect();
        bones.sort_unstable();
        bones.dedup();
        Mask { bones, travel: true }
    }
    pub fn only(bones: Vec<usize>) -> Mask {
        Mask { bones, travel: false }
    }
}

/// Keys for a run of stances, one per frame from `start`; those that change nothing are left out.
/// Every frame between two keys is within a fraction of a millimetre and a tenth of a degree.
pub fn keys(doc: &mut Doc, f: &Figure, start: f32, run: &[Stance], mask: &Mask) -> Result<Action> {
    let mut a = Action::default();
    let mut write = |path: String, rows: Vec<Vec<f32>>, tolerance: f32| {
        let keep = thin(&rows, tolerance);
        for i in 0..rows[0].len() {
            let mut c = FCurve::new(path.clone(), i as u32);
            c.keyframes = keep.iter().map(|k| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(start + *k as f32, rows[*k][i]) }).collect();
            c.update_handles();
            a.fcurves.push(c);
        }
    };
    if run.is_empty() {
        return Ok(a);
    }
    let o = doc.object_mut(&f.name)?;
    if mask.travel {
        // the parent, if any, is taken to stand still
        let to_basis = o.matrix_basis() * Mat4::from(f.world0.inverse());
        let mut last = o.rotation_euler;
        let mut lastq = o.rotation_quaternion;
        let (mode, mut place, mut turn) = (o.rotation_mode, vec![], vec![]);
        for s in run {
            let (at, q, _) = genga_core::decompose(&(to_basis * Mat4::from(f.world(s))));
            place.push(at.to_array().to_vec());
            turn.push(match mode {
                RotationMode::Quaternion | RotationMode::AxisAngle => {
                    lastq = if q.dot(lastq) < 0.0 { -q } else { q };
                    vec![lastq.w, lastq.x, lastq.y, lastq.z]
                }
                m => {
                    last = quat_to_euler_near(q, m, last);
                    last.to_array().to_vec()
                }
            });
        }
        if mode == RotationMode::AxisAngle {
            o.rotation_mode = RotationMode::Quaternion;
        }
        write("location".into(), place, 0.0004);
        write(if matches!(mode, RotationMode::Quaternion | RotationMode::AxisAngle) { "rotation_quaternion" } else { "rotation_euler" }.into(), turn, 0.0006);
        let name = f.bone_name(f.bones.hips).to_string();
        write(format!("pose.bones[{}].location", props::quote(&name)), run.iter().map(|s| f.hips_channel(s).to_array().to_vec()).collect(), 0.0003 * f.size.leg);
    }
    for &b in &mask.bones {
        let name = f.bone_name(b).to_string();
        let p = o.pose.bones.entry(name.clone()).or_default();
        if p.rotation_mode != RotationMode::Quaternion {
            let q = p.rotation();
            p.rotation_mode = RotationMode::Quaternion;
            p.rotation_quaternion = q;
        }
        let mut last = Quat::IDENTITY;
        let rows = run.iter().map(|s| {
            let q = if s.turn[b].dot(last) < 0.0 { -s.turn[b] } else { s.turn[b] };
            last = q;
            vec![q.w, q.x, q.y, q.z]
        }).collect();
        // a foot is a leg's length away from the hip: a tenth of a degree shows there as sliding
        let far = b == f.bones.hips || f.bones.leg.iter().any(|l| l.contains(&b));
        write(format!("pose.bones[{}].rotation_quaternion", props::quote(&name)), rows, if far { 0.0002 } else { 0.0008 });
    }
    Ok(a)
}
/// The rows needed so that straight lines between them stay within `tolerance` of all others.
pub fn thin(rows: &[Vec<f32>], tolerance: f32) -> Vec<usize> {
    let n = rows.len();
    if n < 3 {
        return (0..n).collect();
    }
    let mut keep = vec![0];
    let mut a = 0;
    while a < n - 1 {
        // the longest step that fits
        let fits = |b: usize| (a + 1..b).all(|k| {
            let t = (k - a) as f32 / (b - a) as f32;
            rows[k].iter().zip(&rows[a]).zip(&rows[b]).all(|((x, p), q)| (p + (q - p) * t - x).abs() <= tolerance)
        });
        let mut b = a + 1;
        while b < n - 1 && b - a < 48 && fits(b + 1) {
            b += 1;
        }
        keep.push(b);
        a = b;
    }
    keep
}

/// Keys of face shapes: name -> (frame, value).
pub fn face_keys(rows: &IndexMap<String, Vec<(f32, f32)>>, interpolation: Interpolation) -> Action {
    let mut a = Action::default();
    for (name, keys) in rows {
        let mut c = FCurve::new(format!("expressions[{}]", props::quote(name)), 0);
        for (f, v) in keys {
            c.insert(*f, *v, interpolation);
        }
        c.update_handles();
        a.fcurves.push(c);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thin_keeps_what_matters() {
        let rows: Vec<Vec<f32>> = (0..100).map(|i| vec![if i < 50 { i as f32 } else { 50.0 }]).collect();
        let k = thin(&rows, 0.01);
        assert!(k.contains(&0) && k.contains(&50) && k.contains(&99) && k.len() < 8, "{k:?}");
    }
    #[test]
    fn a_new_clip_cuts_the_old_one() {
        let s = |a: f32, b: f32| NlaStrip { frame_start: a, frame_end: b, action_frame_start: 1.0, action_frame_end: 1.0 + b - a, ..Default::default() };
        let mut v = vec![s(1.0, 40.0), s(40.0, 60.0), s(60.0, 100.0)];
        clear_range(&mut v, 30.0, 70.0);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].frame_end, v[1].frame_start, v[1].action_frame_start), (30.0, 70.0, 11.0));
        assert!((v[0].repeat - 29.0 / 39.0).abs() < 1e-5);
    }
}
