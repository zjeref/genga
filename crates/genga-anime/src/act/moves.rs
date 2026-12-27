//! Jumping, sitting down and getting up, looking, idling, breathing: movements that are worked out, not drawn.

use super::*;
use crate::motion::*;

fn text(s: &str) -> Posture {
    s.parse().expect("a built-in pose reads")
}
fn key(at: f32, ease: Ease, pose: Posture) -> Key {
    Key { at, ease, pose: Some(pose) }
}

// ---------------------------------------------------------------- jumping

pub struct Leap {
    /// where to land; `None` = here
    pub to: Option<Vec3>,
    /// how far the feet leave the ground, metres in the world
    pub height: f32,
}
pub struct Jump {
    pub run: Vec<Stance>,
    /// frames after the start: off the ground, down again
    pub air: [f32; 2],
}
/// Crouch, take off, fly in a true arc, land, get up.
pub fn jump(f: &Figure, from: &Stance, home: &Stance, leap: &Leap, fps: f32) -> Result<Jump> {
    const G: f32 = 9.81;
    let to = leap.to.unwrap_or(from.at);
    let rise = to.z - from.at.z;
    let far = (to - from.at).truncate().length();
    let h = leap.height.max(rise + 0.08).max(0.08);
    let (up, down) = ((2.0 * h / G).sqrt(), (2.0 * (h - rise) / G).sqrt());
    let air = up + down;
    let yaw = if far > 0.05 { near_angle(yaw_of(to - from.at), from.yaw) } else { from.yaw };
    let big = (h / (0.5 * f.size.leg * f.scale)).clamp(0.4, 1.3);
    let deep = -(0.12 + 0.13 * big);
    let (t0, t1) = (0.2 + 0.12 * big, 0.3 + 0.14 * big);
    // take off and land on whole frames, so that the drawing at contact exists
    let off = (t1 * fps).round() / fps;
    let on = ((off + air) * fps).round() / fps;
    let lean = (far * 14.0).min(18.0);
    let keys = [
        key(t0, Ease::Smooth, text(&format!("mv:0,-.05,{deep} hi:{},0,0 sp:15,0,0 hd:-22,0,0 aa:20,-46,0,22 ah:relaxed as:0,-6", 26.0 + 8.0 * big))),
        key(off, Ease::Hit, text(&format!("mv:0,.06,.05 hi:{},0,0 sp:-7,0,0 hd:-8,0,0 af:0,-.02,6,46 aa:30,104,0,34 ah:open as:14,0", 4.0 + lean))),
        key(off + 0.5 * (on - off), Ease::Smooth, text(&format!("air mv:0,0,.04 hi:{},0,0 sp:6,0,3 hd:-8,0,0 rl:{},3,0,{} ll:{},4,0,{} at:-24 aa:62,48,0,30 ah:open as:10,0", 6.0 + lean, 20.0 + 14.0 * big, 44.0 + 22.0 * big, 34.0 + 26.0 * big, 66.0 + 26.0 * big))),
        key(on, Ease::Smooth, text("air mv:0,0,0 hi:10,0,0 sp:6,0,0 hd:-6,0,0 al:20,4,4,16 at:-4 aa:52,22,0,30 ah:open as:8,0")),
        key(on + 0.12, Ease::Snap, text(&format!("mv:0,-.06,{} hi:{},0,0 sp:18,0,0 hd:-18,0,0 af:.03,0,10,0 aa:34,8,0,34 ah:open as:2,2", deep * 1.15, 24.0 + 10.0 * big))),
        Key { at: on + 0.62, ease: Ease::Smooth, pose: None },
    ];
    let end = (keys[5].at * fps).ceil() as usize;
    let v = (rise + 0.5 * G * (on - off) * (on - off)) / (on - off);
    let root = |t: f32| {
        let u = ((t - off) / (on - off)).clamp(0.0, 1.0);
        let a = u * (on - off);
        let z = if t <= off { 0.0 } else if t >= on { rise } else { v * a - 0.5 * G * a * a };
        ((from.at + (to - from.at) * u).with_z(from.at.z + z), from.yaw + (yaw - from.yaw) * smoothstep(0.0, 0.8, u))
    };
    Ok(Jump { run: whole(f, from, home, &keys, fps, end, &root)?, air: [off * fps, on * fps] })
}

// ---------------------------------------------------------------- sitting

/// How to sit: what the upper body does once down.
pub const SEATS: &[(&str, &str)] = &[
    ("upright", "hi:-4,0,0 sp:6,0,0 hd:-2,0,0 aa>knee+0,-.1,1.35@ffd/d/ob ah:relaxed as:0,2"),
    ("relaxed", "hi:-17,0,0 sp:9,0,0 hd:7,0,0 ra>knee+.0,-.6,1.1@ffd/d/ob la>knee+0,-.4,.85@fid/d/ob ah:relaxed as:0,0"),
    ("lap", "hi:0,0,0 sp:-1,0,0 hd:0,0,0 ra>knee+-.55,-.9,.8@iif/d/ob la>knee+-.55,-1.0,1.0@iif/d/ob ah:relaxed as:0,3"),
    ("forward", "hi:20,0,0 sp:19,0,0 hd:-22,0,0 aa>knee+-.2,.7,.35@ffid/iu/ob ah:relaxed as:4,8"),
    ("sad", "hi:6,0,0 sp:26,0,0 hd:26,0,0 aa>knee+-.3,-.2,.7@fid/d/ob ah:relaxed as:-5,8"),
    ("table", "hi:5,0,0 sp:9,0,0 hd:-3,0,0 aa>belly+.3,1.25,.25@ffi/d/ob ah:relaxed as:3,8"),
    ("legs_crossed", "hi:-8,0,0 sp:7,0,0 hd:-1,0,0 ra>xknee+.0,.1,.7@fid/d/do la>knee+.0,-.5,.9@fid/d/ob ah:relaxed as:0,2"),
];
pub struct Seat {
    /// the middle of the front edge of the seat, world
    pub edge: Vec3,
    /// which way one looks, sitting there
    pub yaw: f32,
    /// from the front edge to the back, metres
    pub depth: f32,
}
/// Where to stand before sitting down.
pub fn before(f: &Figure, seat: &Seat, floor: f32) -> Vec3 {
    (seat.edge + facing(seat.yaw) * 0.14 * f.size.leg * f.scale).with_z(floor)
}
pub fn sit(f: &Figure, from: &Stance, seat: &Seat, style: &str, fps: f32) -> Result<Vec<Stance>> {
    let how = SEATS.iter().find(|s| s.0 == style).ok_or_else(|| Error::not_found("way to sit", style, SEATS.iter().map(|s| s.0)))?.1;
    let leg = f.size.leg;
    let edge = from.place(f.scale).inverse().transform_point3(seat.edge);
    let back = (0.3 * leg).min((seat.depth / f.scale - 0.12 * leg).max(0.08 * leg)) + if style == "relaxed" { 0.08 * leg } else { 0.0 };
    let rest = f.rest[f.bones.hips].at;
    let goal = vec3(edge.x, edge.y + back, edge.z + 0.12 * leg) - rest;
    let shift = [goal.x / leg, -goal.y / leg, goal.z / leg];
    let with = |t: &str, m: [f32; 3]| { let mut p = text(t); p.shift = Some(m); p };
    let mid = |k: f32, z: f32| [shift[0] * k, shift[1] * k, z];
    let dangling = edge.z > 0.62 * leg;
    let mut down = with(&format!("{how} hi:16,0,0 sp:12,0,0 hd:-12,0,0"), shift);
    let mut done = with(how, shift);
    if dangling {
        for p in [&mut down, &mut done] { p.add("air al:86,4,0,78 at:-14")? }
    } else if style == "legs_crossed" {
        done.add(&format!("rf:-.3,{},-6,-34,{}", 0.56, 0.36 * edge.z / (0.5 * leg)))?;
    }
    let drop = (-shift[2]).clamp(0.2, 1.0);
    let keys = [
        key(0.3, Ease::Smooth, with("hi:27,0,0 sp:13,0,0 hd:-16,0,0 aa:12,16,0,24", mid(0.45, shift[2] * 0.28))),
        key(0.42 + 0.5 * drop, Ease::Smooth, down),
        key(0.85 + 0.5 * drop, Ease::Smooth, done),
    ];
    whole(f, from, from, &keys, fps, (keys[2].at * fps).ceil() as usize, &|_| (from.at, from.yaw))
}
/// From a chair, the floor or any pose back to `home`.
pub fn rise(f: &Figure, from: &Stance, home: &Stance, fps: f32) -> Result<Vec<Stance>> {
    let leg = f.size.leg;
    let low = (-from.hips.z / leg).clamp(0.0, 1.2);
    let back = (from.hips.y / leg).clamp(-0.6, 0.6);
    let mut keys = vec![];
    if low > 0.2 {
        let mut lean = text("hi:38,0,0 sp:16,0,0 hd:-22,0,0 aa:12,34,0,40 ah:relaxed");
        lean.shift = Some([0.0, -back * 0.85, -low * 0.96]);
        let mut over = text("hi:26,0,0 sp:10,0,0 hd:-14,0,0 aa:12,8,0,24 ah:relaxed");
        over.shift = Some([0.0, -back * 0.35, -low * 0.42]);
        keys.push(key(0.38, Ease::Smooth, lean));
        keys.push(key(0.42 + 0.34 * low.max(0.4), Ease::Smooth, over));
    }
    let t = keys.last().map_or(0.0, |k: &Key| k.at);
    keys.push(Key { at: t + 0.45, ease: Ease::Smooth, pose: None });
    whole(f, from, home, &keys, fps, (keys.last().unwrap().at * fps).ceil() as usize, &|_| (from.at, from.yaw))
}

// ---------------------------------------------------------------- looking

/// What a look adds to spine, neck, head and eyes, frame by frame.
pub struct Gaze {
    pub add: Vec<Stance>,
    pub bones: Vec<usize>,
    /// eyes against the head: left, up, degrees
    pub eyes: Vec<[f32; 2]>,
    /// the head turns far: people blink then
    pub blink: bool,
    /// how far the target is to the side of the chest at the end, degrees
    pub side: f32,
}
/// Eyes go first, then the head, then the chest. `base` is the character without looking, `from` the look it
/// starts with, `target` the place in the world at every frame, `None` = straight ahead again.
pub fn look(f: &Figure, base: &[Stance], from: (&Stance, [f32; 2]), target: &[Option<Vec3>], fps: f32, eyes_only: bool, strength: f32) -> Gaze {
    let b = &f.bones;
    let head = *b.head.last().unwrap_or(&b.hips);
    let chest = *b.spine.last().unwrap_or(&b.hips);
    let bones: Vec<usize> = b.spine.iter().chain(&b.head).copied().collect();
    let zero = Stance { hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; f.rest.len()], ..base[0].clone() };
    let first: Vec<Quat> = bones.iter().map(|x| base[0].turn[*x].inverse() * from.0.turn[*x]).collect();
    let mut g = Gaze { add: vec![], bones: bones.clone(), eyes: vec![], blink: false, side: 0.0 };
    // the whole look for one frame: what to add when head and chest are there
    let there = |s: &Stance, to: Option<Vec3>, near: f32| -> (Vec<Quat>, f32) {
        let Some(to) = to else { return (vec![Quat::IDENTITY; bones.len()], 0.0) };
        let j = f.joints(s);
        let eye = f.mark(&j, "eyes").unwrap_or(j[head].at);
        let d = (s.place(f.scale).inverse().transform_point3(to) - eye).normalize_or(Vec3::NEG_Y);
        let c = f.turned(&j, chest);
        let v = c.inverse() * d;
        // behind the back the head stays on the side where it is
        let yaw = yaw_of(v).to_degrees();
        let yaw = if yaw.abs() > 150.0 && near.abs() > 90.0 && near * yaw < 0.0 { yaw - 360.0 * yaw.signum() } else { yaw };
        let (yaw, pitch) = (yaw, v.z.clamp(-1.0, 1.0).asin().to_degrees());
        if eyes_only { return (vec![Quat::IDENTITY; bones.len()], yaw) }
        let (y, p) = (yaw * strength, pitch * strength);
        let wide = (y.abs() - 25.0).max(0.0);
        // who has to look behind turns the chest as well
        let chest_yaw = ((0.3 * wide).min(22.0) + (0.4 * (y.abs() - 110.0)).clamp(0.0, 26.0)) * y.signum();
        let head_yaw = (0.82 * y - chest_yaw).clamp(-66.0, 66.0);
        let head_pitch = (0.72 * p).clamp(-42.0, 34.0);
        let mut n = s.clone();
        let mut add = zero.clone();
        f.spine(&mut add, [0.0, 0.0, chest_yaw]);
        b.spine.iter().for_each(|x| n.turn[*x] = n.turn[*x] * add.turn[*x]);
        let mut j = f.joints(&n);
        let c = f.turned(&j, chest);
        let own = c.inverse() * f.turned(&j, head);
        let goal = c * Quat::from_rotation_z(head_yaw.to_radians()) * Quat::from_rotation_x(-head_pitch.to_radians()) * Quat::IDENTITY.slerp(own, 0.4);
        let d = goal * f.turned(&j, head).inverse();
        for (i, x) in b.head.iter().enumerate() {
            let w = if i + 1 == b.head.len() { 1.0 } else { 0.45 };
            let to = turn_part(Quat::IDENTITY, d, w);
            // the neck goes part of the way, the head all of it
            let turn = if w == 1.0 { goal * f.rest[*x].turn } else { to * j[*x].turn };
            f.aim(&mut n, &mut j, *x, turn);
        }
        (bones.iter().map(|x| s.turn[*x].inverse() * n.turn[*x]).collect(), yaw)
    };
    let (goal0, _) = there(&base[0], target[0], 0.0);
    let way = first.last().zip(goal0.last()).map_or(0.0, |(a, b)| a.angle_between(*b)).to_degrees();
    g.blink = way > 22.0 && !eyes_only;
    let time = 0.26 + 0.24 * (way / 70.0).min(1.5);
    for (i, s) in base.iter().enumerate() {
        let t = i as f32 / fps;
        let (goal, side) = there(s, target[i], g.side);
        g.side = side;
        let mut add = zero.clone();
        let mut n = s.clone();
        for (k, x) in bones.iter().enumerate() {
            let late = if b.spine.contains(x) { 0.13 } else { 0.07 };
            add.turn[*x] = turn_part(first[k], goal[k], Ease::Snap.at((t - late) / time));
            n.turn[*x] = s.turn[*x] * add.turn[*x];
        }
        // the eyes stay on the target while the head still comes round
        let e = target[i].map_or([0.0; 2], |to| {
            let j = f.joints(&n);
            let eye = f.mark(&j, "eyes").unwrap_or(j[head].at);
            let v = f.turned(&j, head).inverse() * (s.place(f.scale).inverse().transform_point3(to) - eye).normalize_or(Vec3::NEG_Y);
            [yaw_of(v).to_degrees().clamp(-30.0, 30.0), v.z.clamp(-1.0, 1.0).asin().to_degrees().clamp(-22.0, 18.0)]
        });
        let w = smoothstep(0.0, 0.1, t);
        g.eyes.push([0, 1].map(|k| from.1[k] + (e[k] - from.1[k]) * w));
        g.add.push(add);
    }
    g
}
/// Eye bones turned by a gaze (left, up, degrees). Drawn eyes leave the white long before real ones do.
pub fn eye_turn(f: &Figure, s: &mut Stance, gaze: [f32; 2]) {
    let head = *f.bones.head.last().unwrap_or(&f.bones.hips);
    let q = Quat::from_rotation_z((gaze[0] * 0.36).to_radians()) * Quat::from_rotation_x((-gaze[1] * 0.36).to_radians());
    for e in f.bones.eyes.into_iter().flatten() {
        let r = f.rest[head].turn.inverse() * f.rest[e].turn;
        let q = f.rest[head].turn.inverse() * q * f.rest[head].turn;
        s.turn[e] = r.inverse() * q * r;
    }
}

// ---------------------------------------------------------------- being alive

/// A number that belongs to a name: everybody blinks in their own rhythm.
pub fn seed_of(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}
/// Shifting the weight from one leg to the other, small glances: nobody stands still.
pub fn idle(rng: &mut Rng, seconds: f32, strength: f32) -> Vec<Key> {
    let mut keys = vec![];
    let mut side = if rng.f32() < 0.5 { 1.0 } else { -1.0 };
    let mut r = |a: f32, b: f32| rng.range(a, b);
    let mut t = r(0.3, 1.2);
    while t < seconds - 1.6 {
        let k = strength * r(0.75, 1.15) * side;
        let mut p = text("ah:relaxed");
        p.shift = Some([0.055 * k, r(-0.012, 0.012), -0.006 - 0.008 * k.abs()]);
        p.hips = Some([r(-1.0, 1.5), -4.0 * k, 3.5 * k + r(-1.5, 1.5)]);
        p.spine = Some([r(-1.0, 2.5), 5.0 * k, -3.0 * k]);
        p.head = Some([r(-3.0, 4.0), -2.5 * k + r(-2.0, 2.0), r(-9.0, 9.0) * strength]);
        for i in 0..2 { p.arm[i] = Some(Arm::Angles([r(5.0, 9.0), r(-2.0, 7.0), r(-4.0, 6.0), r(10.0, 24.0), r(-6.0, 10.0)])) }
        let go = r(0.8, 1.3);
        keys.push(key(t + go, Ease::Smooth, p.clone()));
        // held poses drift a little
        let rest = r(1.6, 4.2);
        if let Some(h) = &mut p.head { h[0] += r(-2.0, 2.0); h[2] += r(-4.0, 4.0) }
        if let Some(h) = &mut p.spine { h[0] += r(-1.0, 1.0) }
        t += go + rest;
        keys.push(key(t, Ease::Smooth, p));
        side = -side;
    }
    keys.retain(|k| k.at < seconds - 0.8);
    keys.push(Key { at: seconds, ease: Ease::Smooth, pose: None });
    keys
}
/// Four breaths that repeat without a seam: chest, shoulders, a head that is never quite still.
pub fn breath(f: &Figure, frames: usize, strength: f32) -> (Vec<Stance>, Vec<usize>) {
    use std::f32::consts::TAU;
    let b = &f.bones;
    let bones = b.spine.iter().chain(&b.head).copied().chain(b.shoulder.into_iter().flatten()).collect();
    let zero = Stance { at: Vec3::ZERO, yaw: 0.0, hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; f.rest.len()] };
    let run = (0..=frames).map(|i| {
        let u = i as f32 / frames as f32;
        // in faster than out
        let p = (u * 4.0).fract();
        let air = if p < 0.4 { smoothstep(0.0, 0.4, p) } else { 1.0 - smoothstep(0.4, 0.95, p) } * strength;
        let drift = |a: f32, b: f32, k: f32| ((u * TAU * a + k).sin() + 0.6 * (u * TAU * b + 2.0 * k).sin()) * strength;
        let mut s = zero.clone();
        f.spine(&mut s, [-1.7 * air + 0.25 * drift(1.0, 3.0, 0.4), 0.35 * drift(1.0, 2.0, 1.1), 0.0]);
        f.head(&mut s, [1.3 * air + 0.55 * drift(2.0, 3.0, 0.0), 0.5 * drift(1.0, 3.0, 2.0), 0.8 * drift(1.0, 2.0, 3.0)]);
        for x in b.shoulder.into_iter().flatten() { f.set(&mut s, x, [1.9 * air, 0.6 * air, 0.0]) }
        s
    }).collect();
    (run, bones)
}
/// When somebody blinks between two frames.
pub fn blinks(rng: &mut Rng, from: f32, to: f32, fps: f32) -> Vec<f32> {
    let mut v = vec![];
    let mut t = from + fps * (0.6 + 2.0 * rng.f32());
    while t < to - 8.0 {
        v.push(t.round());
        // now and then two in a row
        t += if rng.f32() < 0.14 { 0.32 * fps } else { fps * (1.7 + 3.6 * rng.f32()) };
    }
    v
}
/// Closed for a blink at each of these frames: (frame, value). Shut in two frames, open in three.
pub fn blink_curve(at: &[f32], fps: f32) -> Vec<(f32, f32)> {
    let k = (fps / 24.0).max(0.5);
    let mut v: Vec<(f32, f32)> = vec![];
    for a in at {
        if v.last().is_some_and(|l| l.0 >= *a) { continue }
        v.extend([(*a, 0.0), (*a + (2.0 * k).round().max(1.0), 1.0), (*a + (3.0 * k).round().max(2.0), 1.0), (*a + (6.0 * k).round().max(4.0), 0.0)]);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nobody_blinks_at_the_same_time() {
        let (a, b) = (blinks(&mut Rng::new(1), 1.0, 720.0, 24.0), blinks(&mut Rng::new(2), 1.0, 720.0, 24.0));
        assert!((5..20).contains(&a.len()) && a != b);
        let c = blink_curve(&a, 24.0);
        assert!(c.windows(2).all(|w| w[0].0 < w[1].0));
        for (_, how) in SEATS { how.parse::<Posture>().unwrap(); }
        let k = idle(&mut Rng::new(3), 20.0, 1.0);
        assert!(k.len() > 6 && k.windows(2).all(|w| w[0].at < w[1].at) && (k.last().unwrap().at - 20.0).abs() < 1e-3, "{k:?}");
    }
}
