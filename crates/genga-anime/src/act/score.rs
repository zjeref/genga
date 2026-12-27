//! Movement as a row of key poses with a feel for timing: fast attacks, overshoot, holds, and limbs that
//! follow the body one after the other.

use super::*;
use crate::motion::*;

/// How a movement gets to its next pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    /// slow in, slow out
    Smooth,
    /// off at once, a little too far, back
    Snap,
    /// a small move the other way first, then a snap
    Wind,
    /// faster and faster: into a hit
    Hit,
    Linear,
}
impl Ease {
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let back = |t: f32, c: f32| 1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2);
        match self {
            Ease::Smooth => t * t * t * (t * (6.0 * t - 15.0) + 10.0),
            Ease::Snap => back(t, 1.15),
            Ease::Wind => {
                const A: f32 = 0.3;
                if t < A { -0.075 * (std::f32::consts::PI * t / A).sin().powi(2) } else { let u = (t - A) / (1.0 - A); let b = back(u, 1.15); b * smoothstep(0.0, 0.3, u) }
            }
            Ease::Hit => t.powf(2.4),
            Ease::Linear => t,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Key<P = Posture> {
    /// seconds from the start
    pub at: f32,
    pub ease: Ease,
    /// `None` = back to what the character does without this
    pub pose: Option<P>,
}

/// `".3> ra:20 ; [ .2~ ra:30 ; .2~ ra:10 ]x3 ; .4~ ."`: seconds, how to get there (`~` smooth, `>` snap, `^` wind up
/// and snap, `<` hit, `=` linear), and what changes. `.` lets go. The part in brackets repeats.
pub fn score(text: &str, repeat: Option<u32>, fill: Option<f32>, unit: f32) -> Result<Vec<Key>> {
    Ok(marked(text, repeat, fill, unit)?.0)
}
/// One key as it is written: when, how to get there, what changes.
type Said = (f32, Ease, String);
/// The same, with what stands behind an exclamation mark: `.1< slash !hit` = at that key something is hit.
pub fn marked(text: &str, repeat: Option<u32>, fill: Option<f32>, unit: f32) -> Result<(Vec<Key>, Vec<(f32, String)>)> {
    let (said, mut marks) = read(text, repeat, fill, unit)?;
    let mut now = Posture::default();
    let mut out: Vec<Key> = vec![];
    for (at, ease, what) in said {
        let pose = if what == "." { now = Posture::default(); None } else { now.add(&what)?; Some(now.clone()) };
        out.push(Key { at, ease, pose });
    }
    // a hold that fills the time
    if let (false, true, Some(t)) = (text.contains('['), repeat.is_none(), fill) {
        let end = out.last().map_or(0.0, |k| k.at);
        if let (Some(i), true) = (out.iter().position(|k| k.pose.is_none()).filter(|i| *i > 0), t > end) {
            let from = out[i - 1].at;
            out[i..].iter_mut().for_each(|k| k.at += t - end);
            marks.iter_mut().filter(|m| m.0 > from).for_each(|m| m.0 += t - end);
            out.insert(i, Key { at: from + t - end, ease: Ease::Linear, pose: out[i - 1].pose.clone() });
        }
    }
    Ok((out, marks))
}
/// The keys of a movement in words, repeats written out, whatever kind of body the poses are for; and its marks.
pub fn read(text: &str, repeat: Option<u32>, fill: Option<f32>, unit: f32) -> Result<(Vec<Said>, Vec<(f32, String)>)> {
    let bad = |w: &str| Error::invalid(format!("movement: cannot read \"{w}\"; a key looks like \".3> ra:20,40\""));
    let list = |part: &str| -> Result<Vec<(f32, Ease, String)>> {
        part.split(';').map(str::trim).filter(|k| !k.is_empty()).map(|k| {
            let at = k.find(['~', '>', '^', '<', '=']).ok_or_else(|| bad(k))?;
            let t: f32 = k[..at].trim().parse().map_err(|_| bad(k))?;
            let ease = match &k[at..at + 1] { "~" => Ease::Smooth, ">" => Ease::Snap, "^" => Ease::Wind, "<" => Ease::Hit, _ => Ease::Linear };
            Ok((t * unit, ease, k[at + 1..].trim().to_string()))
        }).collect()
    };
    let (before, inside, after, times) = match text.split_once('[') {
        Some((a, rest)) => {
            let (b, c) = rest.split_once(']').ok_or_else(|| bad(rest))?;
            let c = c.trim_start();
            let (n, c) = match c.strip_prefix('x') { Some(c) => { let e = c.find(|c: char| !c.is_ascii_digit()).unwrap_or(c.len()); (c[..e].parse().map_err(|_| bad(c))?, &c[e..]) } None => (1, c) };
            (list(a)?, list(b)?, list(c)?, n)
        }
        None => (list(text)?, vec![], vec![], 1),
    };
    let long = |v: &[(f32, Ease, String)]| v.iter().map(|k| k.0).sum::<f32>();
    let once = long(&inside);
    let times = match (repeat, fill) {
        (Some(n), _) => n.max(1),
        (None, Some(t)) if once > 0.0 => (((t - long(&before) - long(&after)) / once).round() as u32).max(1),
        _ => times,
    };
    if times > 10_000 {
        return Err(Error::invalid("that repeats too often"));
    }
    let (mut out, mut marks, mut at) = (vec![], vec![], 0.0);
    for (t, ease, what) in before.iter().chain((0..times).flat_map(|_| &inside)).chain(&after) {
        at += t;
        let (say, mark): (Vec<&str>, Vec<&str>) = what.split_whitespace().partition(|w| !w.starts_with('!'));
        marks.extend(mark.iter().map(|m| (at, m[1..].to_string())));
        out.push((at, *ease, say.join(" ")));
    }
    Ok((out, marks))
}
pub fn mirror(keys: Vec<Key>) -> Vec<Key> {
    keys.into_iter().map(|k| Key { pose: k.pose.map(Posture::mirrored), ..k }).collect()
}
/// How much of the time before key `i` has passed.
fn part<P>(keys: &[Key<P>], i: usize, t: f32) -> f32 {
    let from = if i == 0 { 0.0 } else { keys[i - 1].at };
    if keys[i].at <= from + 1e-4 { 1.0 } else { ((t - from) / (keys[i].at - from)).clamp(0.0, 1.0) }
}
/// Between which keys a time lies (index of the next one; -1 = the start), and how far.
///
/// Quick there, then drift, as in drawn shots: a snap into a pose that is held leaves a small part of the way to the hold,
/// which goes it evenly in [`STAY`] seconds and then stands still. `share`: how much of [`DRIFT`] this bone takes.
pub fn between<P: PartialEq>(keys: &[Key<P>], t: f32, share: f32) -> (isize, usize, f32) {
    let i = keys.partition_point(|k| k.at <= t).min(keys.len() - 1);
    let u = part(keys, i, t);
    let hold = |i: usize| keys.get(i + 1).filter(|n| matches!(keys[i].ease, Ease::Snap | Ease::Wind) && n.ease == Ease::Linear && n.pose.is_some() && n.pose == keys[i].pose).map(|n| n.at - keys[i].at);
    let left = |h: f32| share * DRIFT * (h / 0.4).min(1.0);
    if let Some(h) = i.checked_sub(1).and_then(hold) { return (i as isize - 2, i - 1, creep(left(h), u * (h / STAY).max(1.0))) }
    let Some(h) = hold(i) else { return (i as isize - 1, i, keys[i].ease.at(u)) };
    let out = |u: f32| (1.0 - left(h)) * (1.0 - (1.0 - u).powi(3));
    let e = if keys[i].ease == Ease::Snap { out(u) } else if u < 0.3 { Ease::Wind.at(u) } else { let w = (u - 0.3) / 0.7; out(w) * smoothstep(0.0, 0.3, w) };
    (i as isize - 1, i, e)
}
const DRIFT: f32 = 0.1;
fn creep(left: f32, u: f32) -> f32 { 1.0 - left * (1.0 - u.clamp(0.0, 1.0)) }
/// The same for one movement: there in [`QUICK`] seconds, then [`STAY`] seconds of drift.
pub fn quick(t: f32) -> f32 {
    if t < QUICK { (1.0 - DRIFT) * (1.0 - (1.0 - t.max(0.0) / QUICK).powi(3)) } else { creep(DRIFT, (t - QUICK) / STAY) }
}
pub const QUICK: f32 = 0.25;
pub const STAY: f32 = 0.8;
/// How much of the drift the bones take: hands that touch something hardly leave it.
fn shares(f: &Figure, keys: &[Key]) -> Vec<f32> {
    let mut v = vec![1.0; f.rest.len()];
    for side in [LEFT, RIGHT] {
        let of = |a: &Option<Arm>| match a { Some(Arm::Toward { touch: true, .. }) => 0.0, Some(Arm::Goal { .. }) => 0.35, _ => 1.0 };
        let least = keys.iter().filter_map(|k| k.pose.as_ref()).map(|p| of(&p.arm[side])).fold(1.0, f32::min);
        f.bones.arm[side].iter().chain(&f.bones.shoulder[side]).for_each(|b| v[*b] = least);
    }
    v
}
/// How much later than the hips a bone moves, seconds.
fn lags(f: &Figure) -> Vec<f32> {
    let b = &f.bones;
    let mut v = vec![0.05; f.rest.len()];
    v[b.hips] = 0.0;
    b.spine.iter().enumerate().for_each(|(i, x)| v[*x] = 0.012 + 0.01 * i as f32);
    b.head.iter().enumerate().for_each(|(i, x)| v[*x] = 0.035 + 0.02 * i as f32);
    for s in 0..2 {
        if let Some(x) = b.shoulder[s] { v[x] = 0.02 }
        for (k, x) in b.arm[s].iter().enumerate() { v[*x] = 0.03 + 0.028 * k as f32 }
        for (x, finger, k) in &b.fingers[s] { v[*x] = 0.095 + 0.008 * *finger as f32 + 0.012 * *k as f32 }
    }
    v
}

pub struct Layered {
    /// arms and hands, to replace what is below; which bones
    pub arms: Vec<Stance>,
    pub arm_bones: Vec<usize>,
    /// what spine and head add to it
    pub accent: Vec<Stance>,
    pub accent_bones: Vec<usize>,
}
/// Act with arms, spine and head on top of what the body does: `base` is the character at every frame without
/// this, `from` what it looks like at the start.
pub fn layered(f: &Figure, base: &[Stance], from: &Stance, keys: &[Key], fps: f32, strength: f32) -> Result<Layered> {
    let (lag, share) = (lags(f), shares(f, keys));
    let zero = Stance { hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; f.rest.len()], ..base[0].clone() };
    let mut arm_bones: Vec<usize> = vec![];
    for side in [LEFT, RIGHT] {
        let any = |g: &dyn Fn(&Posture) -> bool| keys.iter().any(|k| k.pose.as_ref().is_some_and(g));
        let arm = any(&|p| p.arm[side].is_some());
        if arm { arm_bones.extend(&f.bones.arm[side]) } else if any(&|p| p.wrist[side].is_some()) { arm_bones.push(f.bones.arm[side][2]) }
        if arm || any(&|p| p.shoulder[side].is_some()) { arm_bones.extend(f.bones.shoulder[side]) }
        if any(&|p| p.hand[side].is_some()) { arm_bones.extend(f.bones.fingers[side].iter().map(|x| x.0)) }
    }
    // what another gesture still holds goes back too
    arm_bones.extend(f.arm_bones().into_iter().filter(|b| from.turn[*b].angle_between(base[0].turn[*b]) > 0.02));
    arm_bones.sort_unstable();
    arm_bones.dedup();
    let accent_bones: Vec<usize> = f.bones.spine.iter().chain(&f.bones.head).copied().collect();
    // each key on the body as it is at that time
    let mut poses: Vec<Option<(Vec<Quat>, Vec<Quat>)>> = vec![];
    for k in keys {
        let Some(p) = &k.pose else { poses.push(None); continue };
        let b = &base[((k.at * fps).round() as usize).min(base.len() - 1)];
        let mut add = zero.clone();
        if let Some(d) = p.spine { f.spine(&mut add, d.map(|x| x * strength)) }
        if let Some(d) = p.head { f.head(&mut add, d.map(|x| x * strength)) }
        let mut s = b.clone();
        accent_bones.iter().for_each(|b| s.turn[*b] = s.turn[*b] * add.turn[*b]);
        arms(f, &mut s, &p.arms_only())?;
        poses.push(Some((s.turn, add.turn)));
    }
    let value = |i: usize, bone: usize, t: f32, arm: bool| {
        let own = if arm { base[i].turn[bone] } else { Quat::IDENTITY };
        let pick = |k: usize| poses[k].as_ref().map_or(own, |p| if arm { p.0[bone] } else { p.1[bone] });
        let (a, b, e) = between(keys, t, share[bone]);
        let first = || if arm { from.turn[bone] } else { base[0].turn[bone].inverse() * from.turn[bone] };
        turn_part(if a < 0 { first() } else { pick(a as usize) }, pick(b), e)
    };
    // a fast to and fro would be blurred by long tails
    let beat = keys.windows(2).map(|w| w[1].at - w[0].at).fold(f32::MAX, f32::min);
    let tail = (beat / 0.3).clamp(0.35, 1.0);
    let end = keys.last().map_or(0.0, |k| k.at);
    let (mut a, mut c) = (vec![], vec![]);
    for (i, b) in base.iter().enumerate() {
        let t = i as f32 / fps;
        // all bones are home when the clip ends
        let time = |bone: usize| (t - lag[bone] * tail).max(0.0) + (lag[bone] * tail) * smoothstep(end - 0.3, end, t);
        let mut s = b.clone();
        arm_bones.iter().for_each(|x| s.turn[*x] = value(i, *x, time(*x), true));
        a.push(s);
        let mut s = zero.clone();
        accent_bones.iter().for_each(|x| s.turn[*x] = value(i, *x, time(*x), false));
        c.push(s);
    }
    Ok(Layered { arms: a, arm_bones, accent: c, accent_bones })
}

/// Act with the whole body: feet stay where they are or take steps, the rest swings over them. Each key is a pose
/// on top of the one the character starts from; `None` = back to `home`.
pub fn whole(f: &Figure, start: &Stance, home: &Stance, keys: &[Key], fps: f32, frames: usize, root: &dyn Fn(f32) -> (Vec3, f32)) -> Result<Vec<Stance>> {
    struct Drawn { s: Stance, foot: [Foot; 2], knee: [Vec3; 2], air: bool }
    let draw = |s: Stance, air: bool| { let j = f.joints(&s); Drawn { foot: [f.foot_of(&j, 0), f.foot_of(&j, 1)], knee: [f.knee_of(&j, 0), f.knee_of(&j, 1)], s, air } };
    let first = draw(start.clone(), false);
    let mut poses = vec![];
    for k in keys {
        poses.push(match &k.pose { Some(p) => draw(strike(f, home, p)?, p.air), None => draw(home.clone(), false) });
    }
    // where the ball of a foot is; a foot that should go hardly anywhere stays where it is
    let ball = |x: usize, foot: &Foot| foot.ankle + foot.turn * f.sole[x].roll;
    let still = root(0.0) == root(keys.last().map_or(0.0, |k| k.at));
    for i in 0..poses.len() {
        let last = if i == 0 { &first } else { &poses[i - 1] };
        if !still || last.air || poses[i].air || keys[i].pose.is_none() { continue }
        let was = last.foot;
        for x in 0..2 {
            let now = poses[i].foot[x];
            let (a, b) = (ball(x, &was[x]), ball(x, &now));
            let way = |q: Quat| { let d = q * Vec3::NEG_Y; d.x.atan2(-d.y) };
            let turned = way(was[x].turn) - way(now.turn);
            if a.truncate().distance(b.truncate()) > 0.045 * f.size.leg || turned.abs() > 0.2 || (a.z - b.z).abs() > 0.04 * f.size.leg { continue }
            let turn = Quat::from_rotation_z(turned) * now.turn;
            poses[i].foot[x] = Foot { ankle: a.with_z(b.z) - turn * f.sole[x].roll, turn, ..now };
        }
    }
    let (lag, share) = (lags(f), shares(f, keys));
    let leg = f.size.leg;
    let end = keys.last().map_or(0.0, |k| k.at);
    let beat = keys.windows(2).map(|w| w[1].at - w[0].at).fold(f32::MAX, f32::min);
    let tail = (beat / 0.3).clamp(0.35, 1.0);
    let pick = |k: isize| if k < 0 { &first } else { &poses[k as usize] };
    let mut out = vec![];
    for i in 0..=frames {
        let t = i as f32 / fps;
        let (at, yaw) = root(t);
        let (a, b, e) = between(keys, t, 1.0);
        let (a, b) = (pick(a).s.hips, pick(b as isize).s.hips);
        let mut s = Stance { at, yaw, hips: a + (b - a) * e, turn: vec![Quat::IDENTITY; f.rest.len()] };
        for bone in 0..f.rest.len() {
            let l = lag[bone] * tail;
            let (a, b, e) = between(keys, (t - l).max(0.0) + l * smoothstep(end - 0.3, end, t), share[bone]);
            s.turn[bone] = turn_part(pick(a).s.turn[bone], pick(b as isize).s.turn[bone], e);
        }
        // the feet go when they have to, one after the other, and stand when the pose is there
        let (k, _, e) = between(keys, t, 0.0);
        let k = (k + 1) as usize;
        let (a, b) = (pick(k as isize - 1), pick(k as isize));
        let from = if k == 0 { 0.0 } else { keys[k - 1].at };
        // a foot on the ground stays where it is in the world when the character goes on
        let world = |d: &Drawn, x: usize, when: f32| {
            let (p, w) = root(when);
            if a.air || b.air || (p == at && w == yaw) { return (d.foot[x], d.knee[x]) }
            let turn = Quat::from_rotation_z(w - yaw);
            let there = Quat::from_rotation_z(-yaw) * (p - at) / f.scale;
            (Foot { ankle: there + turn * d.foot[x].ankle, turn: turn * d.foot[x].turn, ..d.foot[x] }, turn * d.knee[x])
        };
        let [fa, fb] = [(a, from), (b, keys[k].at)].map(|(d, t)| [world(d, 0, t), world(d, 1, t)]);
        let u = part(keys, k, t);
        let far = [0, 1].map(|x| ball(x, &fa[x].0).distance(ball(x, &fb[x].0)));
        let both = far[0] > 0.05 * leg && far[1] > 0.05 * leg && keys[k].at - from > 0.18 && !a.air && !b.air;
        let first_foot = if far[1] > far[0] { 1 } else { 0 };
        let mut goals = vec![];
        for x in 0..2 {
            let (p, q) = (fa[x].0, fb[x].0);
            let (on, to) = (ball(x, &p), ball(x, &q));
            let flat = (on - to).truncate().length();
            if a.air || b.air {
                // off the ground before it goes elsewhere, there before it comes down
                let e = if !a.air { ((e - 0.18) / 0.82).max(0.0) } else if !b.air { (e / 0.82).min(1.0) } else { e };
                goals.push((Foot { ankle: p.ankle.lerp(q.ankle, e), turn: p.turn.slerp(q.turn, e), toes: p.toes + (q.toes - p.toes) * e }, fa[x].1.lerp(fb[x].1, e).normalize_or(Vec3::NEG_Y)));
                continue;
            }
            let [begin, stop] = if !both { [0.02, 0.86] } else if x == first_foot { [0.0, 0.52] } else { [0.42, 0.95] };
            let steps = flat > 0.03 * leg;
            // up first, then over, then down: a foot does not wipe over the ground
            let v = ((u - begin) / (stop - begin)).clamp(0.0, 1.0);
            let w = if steps { smoothstep(0.1, 0.9, v) } else { smoothstep(0.0, 1.0, v) };
            let turn = p.turn.slerp(q.turn, w);
            // it turns on its ball
            let mut at = on.lerp(to, w);
            if steps { at.z += (0.32 * flat).clamp(0.05 * leg, 0.13 * leg) * (std::f32::consts::PI * v).sin().max(0.0).powf(0.7) }
            let foot = Foot { ankle: at - turn * f.sole[x].roll, turn, toes: p.toes + (q.toes - p.toes) * w };
            goals.push((foot, fa[x].1.lerp(fb[x].1, w).normalize_or(Vec3::NEG_Y)));
        }
        let mut j = f.joints(&s);
        if !b.air || !a.air {
            let most = (0..2).map(|x| f.reach_height(&j, x, goals[x].0.ankle, 0.998)).fold(f32::MAX, f32::min) - f.rest[f.bones.hips].at.z;
            if s.hips.z > most && !(a.air || b.air) {
                s.hips.z = most;
                j = f.joints(&s);
            }
        }
        for (x, (foot, knee)) in goals.iter().enumerate() {
            f.leg(&mut s, &mut j, x, foot, *knee);
        }
        out.push(s);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scores_read_and_repeat() {
        let k = score(".3> ra:20 ; [ .2~ ra:30 ; .2~ ra:10 ]x3 ; .4~ .", None, None, 1.0).unwrap();
        assert_eq!(k.len(), 8);
        assert!((k[7].at - 1.9).abs() < 1e-4 && k[7].pose.is_none());
        let k = score(".3> ra:20 ; [ .2~ ra:30 ; .2~ ra:10 ]x3 ; .4~ .", None, Some(4.7), 1.0).unwrap();
        assert_eq!(k.len(), 2 + 20);
        let k = score(".3> ra:20 ; .5= ; .4~ .", None, Some(3.0), 1.0).unwrap();
        assert!((k.last().unwrap().at - 3.0).abs() < 1e-4 && k.len() == 4, "the hold is longer: {k:?}");
        assert!(score("ra:20", None, None, 1.0).is_err());
        for e in [Ease::Smooth, Ease::Snap, Ease::Wind, Ease::Hit, Ease::Linear] {
            assert!(e.at(0.0).abs() < 1e-5 && (e.at(1.0) - 1.0).abs() < 1e-5, "{e:?}");
        }
    }
    #[test]
    fn quick_there_then_drift() {
        let k = score(".25> ra:90 ; 1= ; .4~ .", None, None, 1.0).unwrap();
        let at = |t: f32, share: f32| { let (a, b, e) = between(&k, t, share); assert_eq!((a, b), (-1, 0), "{t}"); e };
        // four pictures of 24 a second, then it creeps on evenly, then it stands
        assert!(at(4.0 / 24.0, 1.0) > 0.85 && at(0.2499, 1.0) < 0.925);
        let hold: Vec<f32> = (6..=29).map(|i| at(i as f32 / 24.0, 1.0)).collect();
        assert!(hold[..19].windows(2).all(|w| w[1] - w[0] > 0.004 && w[1] - w[0] < 0.007) && hold[20..].iter().all(|h| *h == 1.0), "{hold:?}");
        // a hand on a door handle is there at once and stays
        assert!((at(0.26, 0.0) - 1.0).abs() < 1e-5 && (at(1.0, 0.0) - 1.0).abs() < 1e-5);
        assert!((quick(QUICK + STAY) - 1.0).abs() < 1e-5 && quick(0.0) == 0.0 && (quick(QUICK - 1e-4) - quick(QUICK + 1e-4)).abs() < 1e-3);
    }
}
