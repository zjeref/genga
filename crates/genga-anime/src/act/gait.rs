//! Walking and running: the feet are planned first, then the body is hung over them.

use super::*;
use crate::motion::*;

/// How somebody walks. Lengths in leg lengths, angles in degrees.
#[derive(Clone, Copy, Debug)]
pub struct Gait {
    pub name: &'static str,
    pub run: bool,
    /// speed over the square root of leg length times gravity: a small character takes small quick steps
    pub speed: f32,
    /// length of a step against the natural one for the speed
    pub step: f32,
    /// share of the time a foot is on the ground
    pub duty: f32,
    pub crouch: f32,
    pub bob: f32,
    pub sway: f32,
    pub lift: f32,
    pub width: f32,
    pub toes_out: f32,
    /// foot angle when it lands (toes up) and when it pushes off (heel up)
    pub strike: f32,
    pub push: f32,
    pub hips: [f32; 3],
    pub hip_turn: f32,
    pub hip_tilt: f32,
    pub spine: [f32; 3],
    pub chest_turn: f32,
    pub head: [f32; 3],
    pub nod: f32,
    pub tilt: f32,
    pub shoulders: f32,
    pub arm_out: f32,
    pub arm_front: f32,
    pub swing: f32,
    pub elbow: f32,
    pub elbow_swing: f32,
    pub arm_twist: f32,
    /// how far the arm goes out to the side when it is behind, and in to the middle when it is in front
    pub wild: f32,
    pub across: f32,
    /// 1 = arms trail softly, 0 = drilled
    pub loose: f32,
    pub hand: &'static str,
}
const WALK: Gait = Gait {
    name: "neutral", run: false, speed: 0.42, step: 1.0, duty: 0.6, crouch: 0.014, bob: 0.02, sway: 0.4, lift: 0.075, width: 0.72, toes_out: 6.0, strike: 20.0, push: 48.0,
    hips: [2.0, 0.0, 0.0], hip_turn: 7.0, hip_tilt: 4.5, spine: [1.0, 0.0, 0.0], chest_turn: 11.0, head: [0.0, 0.0, 0.0], nod: 1.6, tilt: 1.0, shoulders: 0.0,
    arm_out: 8.0, arm_front: 2.0, swing: 24.0, elbow: 14.0, elbow_swing: 9.0, arm_twist: 0.0, wild: 0.0, across: 5.0, loose: 1.0, hand: "relaxed",
};
const RUN: Gait = Gait {
    name: "run", run: true, speed: 1.45, step: 1.0, duty: 0.29, crouch: 0.09, bob: 0.1, sway: 0.15, lift: 0.3, width: 0.4, toes_out: 3.0, strike: 8.0, push: 66.0,
    hips: [12.0, 0.0, 0.0], hip_turn: 14.0, hip_tilt: 6.0, spine: [11.0, 0.0, 0.0], chest_turn: 26.0, head: [-16.0, 0.0, 0.0], nod: 3.0, tilt: 1.5, shoulders: 4.0,
    arm_out: 25.0, arm_front: 2.0, swing: 60.0, elbow: 90.0, elbow_swing: 26.0, arm_twist: -12.0, wild: 8.0, across: 12.0, loose: 0.6, hand: "fist",
};
/// Walks first, then runs.
pub const GAITS: &[Gait] = &[
    WALK,
    Gait { name: "happy", speed: 0.5, step: 0.97, bob: 0.04, lift: 0.12, sway: 0.5, hip_turn: 9.0, hip_tilt: 7.0, spine: [-3.0, 0.0, 0.0], chest_turn: 15.0, head: [-4.0, 0.0, 0.0], nod: 3.5, tilt: 6.0, arm_out: 12.0, swing: 40.0, elbow: 26.0, elbow_swing: 34.0, push: 56.0, shoulders: 2.0, ..WALK },
    Gait { name: "sad", speed: 0.22, step: 0.92, duty: 0.66, crouch: 0.035, bob: 0.006, sway: 0.35, lift: 0.035, strike: 8.0, push: 34.0, hips: [-3.0, 0.0, 0.0], hip_turn: 4.0, hip_tilt: 3.0, spine: [19.0, 0.0, 0.0], chest_turn: 5.0, head: [24.0, 0.0, 0.0], nod: 2.5, tilt: 1.0, shoulders: -4.0, arm_out: 4.0, arm_front: 9.0, swing: 7.0, elbow: 10.0, elbow_swing: 4.0, ..WALK },
    Gait { name: "tired", speed: 0.24, step: 0.9, duty: 0.67, crouch: 0.05, bob: 0.02, sway: 0.95, lift: 0.025, width: 1.0, strike: 5.0, push: 28.0, toes_out: 11.0, hips: [4.0, 0.0, 0.0], hip_turn: 6.0, hip_tilt: 7.0, spine: [22.0, 0.0, 0.0], chest_turn: 7.0, head: [16.0, 3.0, 0.0], nod: 6.0, tilt: 5.0, shoulders: -5.0, arm_out: 5.0, arm_front: 14.0, swing: 10.0, elbow: 8.0, elbow_swing: 5.0, ..WALK },
    Gait { name: "sneaky", speed: 0.2, step: 1.12, duty: 0.66, crouch: 0.17, bob: 0.03, sway: 0.55, lift: 0.26, width: 0.55, strike: -14.0, push: 42.0, toes_out: 4.0, hips: [20.0, 0.0, 0.0], hip_turn: 8.0, hip_tilt: 4.0, spine: [14.0, 0.0, 0.0], chest_turn: 12.0, head: [-30.0, 0.0, 0.0], nod: 3.0, tilt: 2.0, shoulders: 10.0, arm_out: 24.0, arm_front: 42.0, swing: 17.0, elbow: 98.0, elbow_swing: 12.0, arm_twist: 8.0, loose: 0.7, hand: "claw", ..WALK },
    Gait { name: "proud", speed: 0.4, step: 1.06, duty: 0.61, bob: 0.02, sway: 0.5, lift: 0.09, toes_out: 13.0, hips: [-2.0, 0.0, 0.0], hip_turn: 8.0, hip_tilt: 3.5, spine: [-9.0, 0.0, 0.0], chest_turn: 14.0, head: [-7.0, 0.0, 0.0], nod: 0.6, shoulders: 3.0, arm_out: 17.0, arm_front: 0.0, swing: 30.0, elbow: 24.0, elbow_swing: 14.0, arm_twist: -14.0, hand: "relaxed", ..WALK },
    Gait { name: "march", speed: 0.46, step: 0.88, duty: 0.56, crouch: 0.0, bob: 0.014, sway: 0.2, lift: 0.34, width: 0.6, strike: 4.0, push: 40.0, toes_out: 5.0, hips: [0.0; 3], hip_turn: 2.0, hip_tilt: 1.5, spine: [-5.0, 0.0, 0.0], chest_turn: 4.0, head: [-3.0, 0.0, 0.0], nod: 0.0, tilt: 0.0, shoulders: 2.0, arm_out: 5.0, arm_front: 14.0, swing: 52.0, elbow: 6.0, elbow_swing: 4.0, loose: 0.0, hand: "fist", ..WALK },
    Gait { name: "old", speed: 0.17, step: 0.82, duty: 0.7, crouch: 0.09, bob: 0.008, sway: 0.75, lift: 0.028, width: 1.05, strike: 3.0, push: 20.0, toes_out: 15.0, hips: [22.0, 0.0, 0.0], hip_turn: 3.0, hip_tilt: 4.0, spine: [27.0, 0.0, 0.0], chest_turn: 4.0, head: [-26.0, 0.0, 0.0], nod: 3.0, tilt: 3.0, shoulders: 7.0, arm_out: 14.0, arm_front: 34.0, swing: 7.0, elbow: 58.0, elbow_swing: 4.0, ..WALK },
    Gait { name: "child", speed: 0.52, step: 0.86, duty: 0.57, bob: 0.045, sway: 0.7, lift: 0.15, width: 0.95, toes_out: 2.0, strike: 9.0, push: 50.0, hip_turn: 10.0, hip_tilt: 6.0, spine: [3.0, 0.0, 0.0], chest_turn: 17.0, head: [-3.0, 0.0, 0.0], nod: 4.0, tilt: 5.0, shoulders: 3.0, arm_out: 30.0, arm_front: 3.0, swing: 34.0, elbow: 34.0, elbow_swing: 22.0, hand: "open", ..WALK },
    Gait { name: "cool", speed: 0.36, step: 1.0, duty: 0.62, bob: 0.022, sway: 0.75, lift: 0.06, width: 0.85, toes_out: 14.0, hips: [-5.0, 0.0, 0.0], hip_turn: 8.0, hip_tilt: 5.0, spine: [4.0, 0.0, 0.0], chest_turn: 13.0, head: [2.0, 4.0, 0.0], nod: 3.0, tilt: 3.0, shoulders: 1.0, arm_out: 13.0, swing: 21.0, elbow: 22.0, elbow_swing: 16.0, ..WALK },
    Gait { name: "graceful", speed: 0.36, step: 1.04, duty: 0.62, bob: 0.014, sway: 0.62, lift: 0.07, width: 0.2, toes_out: 4.0, strike: 13.0, push: 56.0, hip_turn: 11.0, hip_tilt: 8.5, spine: [-3.0, 0.0, 0.0], chest_turn: 15.0, head: [-1.0, 0.0, 0.0], nod: 0.5, tilt: 1.5, arm_out: 13.0, swing: 21.0, elbow: 20.0, elbow_swing: 14.0, ..WALK },
    Gait { name: "zombie", speed: 0.15, step: 0.9, duty: 0.7, crouch: 0.05, bob: 0.02, sway: 1.2, lift: 0.02, width: 1.1, strike: 0.0, push: 16.0, toes_out: -8.0, hips: [6.0, 4.0, 0.0], hip_turn: 9.0, hip_tilt: 9.0, spine: [12.0, 8.0, 0.0], chest_turn: 9.0, head: [6.0, 18.0, 0.0], nod: 5.0, tilt: 8.0, shoulders: 9.0, arm_out: 6.0, arm_front: 74.0, swing: 6.0, elbow: 20.0, elbow_swing: 6.0, hand: "claw", ..WALK },
    RUN,
    Gait { name: "sprint", speed: 1.95, duty: 0.25, step: 1.0, crouch: 0.1, bob: 0.1, lift: 0.36, hips: [17.0, 0.0, 0.0], hip_turn: 16.0, spine: [16.0, 0.0, 0.0], chest_turn: 28.0, head: [-24.0, 0.0, 0.0], swing: 72.0, elbow: 86.0, elbow_swing: 30.0, hand: "flat", ..RUN },
    // for one's life: far forward, arms thrown, more air under every step
    Gait { name: "desperate", speed: 1.75, duty: 0.3, step: 1.0, crouch: 0.0, bob: 0.3, sway: 0.3, lift: 0.5, push: 72.0, hips: [16.0, 0.0, 0.0], hip_turn: 18.0, hip_tilt: 8.0, spine: [17.0, 0.0, 0.0], chest_turn: 27.0, head: [-27.0, 0.0, 0.0], nod: 6.0, tilt: 5.0, shoulders: 8.0, arm_out: 30.0, arm_front: 20.0, swing: 84.0, elbow: 72.0, elbow_swing: 45.0, wild: 40.0, across: 5.0, arm_twist: -4.0, loose: 0.7, hand: "fist", ..RUN },
    Gait { name: "jog", speed: 0.8, duty: 0.4, step: 0.92, crouch: 0.05, bob: 0.06, lift: 0.19, hips: [5.0, 0.0, 0.0], hip_turn: 10.0, spine: [5.0, 0.0, 0.0], chest_turn: 18.0, head: [-6.0, 0.0, 0.0], arm_out: 16.0, swing: 38.0, elbow: 88.0, elbow_swing: 20.0, ..RUN },
    Gait { name: "panic", speed: 1.2, step: 0.86, duty: 0.34, crouch: 0.08, bob: 0.06, sway: 0.4, lift: 0.3, hips: [-6.0, 0.0, 0.0], spine: [-4.0, 0.0, 0.0], head: [-12.0, 0.0, 0.0], nod: 6.0, tilt: 7.0, shoulders: 14.0, arm_out: 118.0, arm_front: 10.0, swing: 26.0, elbow: 62.0, elbow_swing: 30.0, hand: "open", ..RUN },
    // arms trail straight behind, the body far in front: only in drawings
    Gait { name: "ninja", speed: 1.7, duty: 0.27, crouch: 0.13, bob: 0.02, lift: 0.3, hips: [26.0, 0.0, 0.0], hip_turn: 7.0, spine: [22.0, 0.0, 0.0], chest_turn: 7.0, head: [-42.0, 0.0, 0.0], nod: 0.5, tilt: 0.0, shoulders: 0.0, arm_out: 22.0, arm_front: -62.0, swing: 3.0, elbow: 8.0, elbow_swing: 0.0, hand: "flat", ..RUN },
];
impl Gait {
    /// How far the trunk leans forward, degrees.
    pub fn lean(&self) -> f32 { self.hips[0] + 0.5 * self.spine[0] }
    /// The same way to go with another lean, and with more or less effort (1 = as it is): how high, how wide and how far everything swings.
    pub fn with(mut self, lean: Option<f32>, effort: Option<f32>) -> Gait {
        if let Some(e) = effort {
            for v in [&mut self.bob, &mut self.lift, &mut self.swing, &mut self.elbow_swing, &mut self.wild, &mut self.chest_turn, &mut self.hip_turn, &mut self.hip_tilt, &mut self.nod, &mut self.tilt] { *v *= e }
            self.crouch *= 0.5 + 0.5 * e;
            self.push *= 0.7 + 0.3 * e;
            self.swing = self.swing.min(95.0);
        }
        if let Some(l) = lean {
            let more = l - self.lean();
            self.hips[0] += 0.67 * more;
            self.spine[0] += 0.66 * more;
            // the face stays level
            self.head[0] -= more;
        }
        self
    }
}
pub fn gait(name: &str, run: bool) -> Result<Gait> {
    let name = match name { "neutral" | "normal" if run => "run", "normal" => "neutral", n => n };
    let of = |r: bool| GAITS.iter().filter(move |g| g.run == r);
    match of(run).find(|g| g.name == name) {
        Some(g) => Ok(*g),
        // a sad run is a run by a sad body
        None => match of(!run).find(|g| g.name == name) {
            Some(g) if run => Ok(Gait { name: g.name, spine: g.spine.map(|x| x * 0.6 + 4.0), head: g.head.map(|x| x * 0.6 - 3.0), nod: g.nod, tilt: g.tilt, shoulders: g.shoulders, ..RUN }),
            Some(g) => Err(Error::invalid(format!("\"{}\" is a way to run; use act.run, or one of the walks: {}", g.name, of(false).map(|g| g.name).collect::<Vec<_>>().join(", ")))),
            None => Err(Error::not_found("style", name, of(run).chain(of(!run).filter(|_| run)).map(|g| g.name))),
        },
    }
}

/// Where to go and how.
pub struct Trip {
    /// places in the world, without the start; empty = turn on the spot
    pub path: Vec<Vec3>,
    pub gait: Gait,
    /// metres per second
    pub speed: Option<f32>,
    /// how long it may take; wins over `speed`
    pub seconds: Option<f32>,
    /// which way to face at the end
    pub face: Option<f32>,
    /// come to a stand at the end; without it the last step goes on
    pub stop: bool,
    /// already on the way at the first frame
    pub rolling: bool,
    /// drawn on twos: seconds until the first new drawing, and from one to the next. The steps then fall on the drawings, so
    /// that every cycle shows its strong poses: a run is lowest, push, flight for each foot
    pub beat: Option<[f32; 2]>,
    /// exactly so many steps; without it as many as look natural
    pub steps: Option<usize>,
}
pub struct Trail {
    /// one stance per frame
    pub run: Vec<Stance>,
    /// metres
    pub distance: f32,
    pub speed: f32,
    pub steps: usize,
    pub notes: Vec<String>,
}

/// A place on the ground where a foot stands from `from` to `to` (seconds).
#[derive(Clone, Copy, Debug)]
struct Print {
    side: usize,
    at: Vec3,
    yaw: f32,
    tilt: Quat,
    from: f32,
    to: f32,
    first: bool,
    last: bool,
}

/// The way as a line with measured length.
struct Line {
    p: Vec<Vec3>,
    s: Vec<f32>,
}
impl Line {
    fn new(points: Vec<Vec3>, round: f32) -> Line {
        let mut p: Vec<Vec3> = vec![];
        let keep: Vec<Vec3> = points.iter().enumerate().filter(|(i, q)| *i == 0 || q.distance(points[i - 1]) > 1e-3).map(|q| *q.1).collect();
        for i in 0..keep.len() {
            if i == 0 || i + 1 == keep.len() {
                p.push(keep[i]);
                continue;
            }
            // people cut corners
            let (a, b, c) = (keep[i - 1], keep[i], keep[i + 1]);
            let r = round.min(a.distance(b) * 0.45).min(b.distance(c) * 0.45);
            let (from, to) = (b + (a - b).normalize_or_zero() * r, b + (c - b).normalize_or_zero() * r);
            for k in 0..=12 {
                let t = k as f32 / 12.0;
                p.push(from.lerp(b, t).lerp(b.lerp(to, t), t));
            }
        }
        let mut s = vec![0.0];
        for w in p.windows(2) {
            s.push(s[s.len() - 1] + w[0].distance(w[1]));
        }
        Line { p, s }
    }
    fn length(&self) -> f32 {
        *self.s.last().unwrap_or(&0.0)
    }
    fn at(&self, s: f32) -> Vec3 {
        if self.p.len() < 2 { return self.p[0] }
        let i = self.s.partition_point(|x| *x <= s).clamp(1, self.s.len() - 1);
        let (a, b) = (self.s[i - 1], self.s[i]);
        self.p[i - 1].lerp(self.p[i], ((s - a) / (b - a).max(1e-6)).clamp(0.0, 1.0))
    }
    fn heading(&self, s: f32, span: f32) -> Option<f32> {
        let d = self.at((s + span).min(self.length())) - self.at((s - span).max(0.0));
        (d.truncate().length() > 1e-4).then(|| yaw_of(d))
    }
}

const G: f32 = 9.81;

/// Plan a walk from a stance and act it out.
pub fn travel(f: &Figure, start: &Stance, trip: &Trip, fps: f32, ground: &Ground) -> Result<Trail> {
    let g = &trip.gait;
    let mut notes = vec![];
    let leg = f.size.leg * f.scale;
    let mut points = vec![start.at];
    points.extend(&trip.path);
    if points.iter().any(|p| !p.is_finite()) {
        return Err(Error::invalid("the way has a place that is not a number"));
    }
    let flat: Vec<Vec3> = points.iter().map(|p| p.with_z(0.0)).collect();
    let line = Line::new(flat, 0.9 * leg);
    let dist = line.length();
    let natural = (G * leg).sqrt();
    let going = dist > 0.02 * leg;

    // which way to face along the way
    let yaw0 = start.yaw;
    let first = if going { line.heading(0.0, 0.3 * leg).unwrap_or(yaw0) } else { trip.face.unwrap_or(yaw0) };
    let first = near_angle(first, yaw0);
    let off = (first - yaw0).abs();

    // speed and steps
    let step_of = |v: f32| {
        let fr = (v / natural).max(0.02);
        leg * g.step * if g.run { 1.21 * fr.powf(0.8) } else { 1.27 * fr.powf(0.556) }
    };
    let mut v = trip.speed.unwrap_or(g.speed * natural);
    if !(v.is_finite() && v > 0.0) {
        return Err(Error::invalid(format!("`speed` is metres per second above 0, not {v}")));
    }
    let quick = |v: f32| {
        let p = (step_of(v) / v).clamp(0.16, 1.4);
        // drawn runners take quicker steps than real ones
        let Some([_, q]) = trip.beat else { return p };
        let (p, least) = if g.run { (if g.speed > 1.0 { 0.75 * p } else { p }, if q < 0.1 { 3.0 } else { 2.0 }) } else { (p, 1.0) };
        (p / q).round().max(least) * q
    };
    let ramps = |p: f32| (if trip.rolling { 0.0 } else { 0.9 * p }, if trip.stop { 0.9 * p } else { 0.0 });
    // a character that looks the other way turns before it goes
    let wait = |p: f32| if going { p * ((off - 0.8).max(0.0) / 1.1).min(1.6) } else { 0.0 };
    let time = |v: f32| { let p = quick(v); let (a, b) = ramps(p); dist / v + (a + b) / 2.0 + wait(p) };
    if let Some(t) = trip.seconds.filter(|_| going) {
        if !(t > 0.05) {
            return Err(Error::invalid("the walk has no time: move `frame_end` back"));
        }
        // longer time = slower walk; found by halving
        let (mut lo, mut hi) = (1e-3 * natural, 40.0 * natural);
        for _ in 0..60 {
            let m = (lo * hi).sqrt();
            if time(m) > t { lo = m } else { hi = m }
        }
        v = (lo * hi).sqrt();
    }
    let fr = v / natural;
    if !g.run && fr > 0.85 {
        notes.push(format!("{v:.1} m/s is faster than this character can walk ({:.1} m/s); act.run looks right from there", 0.8 * natural));
    }
    if g.run && fr > 3.2 {
        notes.push(format!("{v:.1} m/s is faster than anybody of this size runs; give it more time or a shorter way"));
    }
    let mut period = quick(v);
    let total;
    let steps;
    if going {
        let t = trip.seconds.unwrap_or_else(|| time(v));
        let near = trip.steps.unwrap_or((t / period).round() as usize).max(2);
        // what is left over is stood out at the end
        let whole = trip.beat.map(|_| (((t + 1e-3) / period) as usize).max(2)).filter(|n| trip.seconds.is_none() || *n as f32 * period < t + 1e-3);
        steps = whole.filter(|_| trip.seconds.is_some()).unwrap_or(near);
        if whole.is_none() { period = t / steps as f32 }
        total = period * steps as f32;
    } else {
        // turning on the spot: at most 60 degrees a step
        steps = ((off / 1.05).ceil() as usize).max(1) + 1;
        period = trip.seconds.map_or((0.36 * (leg / 0.85).sqrt() / (g.speed / 0.42).clamp(0.6, 1.5)).max(0.2), |t| t / steps as f32);
        total = period * steps as f32;
    }

    // how far along at a time
    let (up, down) = ramps(period);
    let hold = wait(period);
    let table: Vec<f32> = {
        let n = 400;
        let speed = |t: f32| {
            let t = t - hold * 0.75;
            let a = if up > 0.0 { smoothstep(0.0, up, t) } else { 1.0 };
            let b = if down > 0.0 { 1.0 - smoothstep(total - down, total, t + hold * 0.75) } else { 1.0 };
            if t < 0.0 { 0.0 } else { a * b }
        };
        let mut s = vec![0.0f32];
        for i in 0..n {
            s.push(s[i] + speed((i as f32 + 0.5) / n as f32 * total));
        }
        let all = s[n].max(1e-6);
        s.into_iter().map(|x| x / all * dist).collect()
    };
    let along = |t: f32| {
        let x = (t / total).clamp(0.0, 1.0) * (table.len() - 1) as f32;
        let i = (x as usize).min(table.len() - 2);
        table[i] + (table[i + 1] - table[i]) * (x - i as f32) + if !trip.stop && t > total { (t - total) * v } else { 0.0 }
    };
    let turn_time = if going { (hold + 1.3 * period).min(total) } else { total * 0.92 };
    let yaw = |t: f32| {
        let way = if going { line.heading(along(t), 0.35 * leg).map_or(first, |h| h) } else { first };
        let way = near_angle(way, first);
        let y = if trip.rolling { way } else { way + (yaw0 - first) * (1.0 - smoothstep(0.0, turn_time, t)) };
        match trip.face.filter(|_| going) {
            Some(e) => y + (near_angle(e, y) - y) * smoothstep(total - 1.7 * period, total - 0.1 * period, t),
            None => y,
        }
    };
    let root = |t: f32| line.at(along(t));

    // the feet
    let hip_x = |s: usize| f.rest[f.bones.leg[s][0]].at.x;
    let stand_x = |s: usize| hip_x(s) + f.sole[s].ball.x * 0.0;
    let z0 = start.at.z;
    let land = |p: Vec3, z: f32| -> (f32, Quat) {
        match ground(p.with_z(z + 0.75 * leg)) {
            Some((h, n)) if h > z - 1.6 * leg => {
                let n = if n.z < 0.0 { -n } else { n };
                // steeper than this nobody puts a foot down flat
                (h, if n.z > 0.75 { Quat::from_rotation_arc(Vec3::Z, n) } else { Quat::IDENTITY })
            }
            _ => (z, Quat::IDENTITY),
        }
    };
    let sj = f.joints(start);
    let place = start.place(f.scale);
    let mut prints: Vec<Print> = vec![];
    let now: [Print; 2] = [LEFT, RIGHT].map(|s| {
        let foot = f.foot_of(&sj, s);
        let d = foot.turn * Vec3::NEG_Y;
        let y = yaw0 + if d.truncate().length() > 0.3 { d.x.atan2(-d.y) } else { 0.0 };
        let at = place.transform_point3(foot.ankle + foot.turn * vec3(0.0, 0.0, -f.rest[f.bones.leg[s][2]].at.z));
        let (h, tilt) = land(at, z0);
        Print { side: s, at: at.with_z(h), yaw: y, tilt, from: -9.0, to: 0.0, first: true, last: false }
    });
    // the foot on the side it turns to goes first, else the one that is behind
    let lead = {
        let back = |s: usize| (now[s].at - start.at).dot(start.front());
        if off > 0.35 { if first > yaw0 { LEFT } else { RIGHT } } else if (back(LEFT) - back(RIGHT)).abs() > 0.1 * leg { if back(LEFT) < back(RIGHT) { LEFT } else { RIGHT } } else { RIGHT }
    };
    let swing = 2.0 * (1.0 - g.duty) * period;
    for s in [LEFT, RIGHT] {
        prints.push(Print { to: if s == lead { 0.12 * period } else { period }, ..now[s] });
    }
    let mut z = z0;
    for k in 0..steps {
        let side = if k % 2 == 0 { lead } else { 1 - lead };
        let from = k as f32 * period + swing.min(if k + 1 == steps && trip.stop { 0.86 * period } else { f32::MAX });
        let to = (k + 2) as f32 * period;
        let last = trip.stop && k + 2 >= steps;
        let mid = if last { total } else { (from + to) / 2.0 };
        let y = yaw(mid);
        let x = stand_x(side) * f.scale * if last { 0.5 + 0.5 * g.width.max(0.8) } else { g.width };
        let p = root(mid) + Quat::from_rotation_z(y) * vec3(x, 0.0, 0.0);
        let (h, tilt) = land(p, z);
        if h > z + 0.55 * leg {
            notes.push(format!("the step at ({:.2}, {:.2}) is {:.2} m high: too high to walk up", p.x, p.y, h - z));
        }
        z = h;
        prints.push(Print { side, at: p.with_z(h), yaw: y + (sign(side) * g.toes_out).to_radians(), tilt, from, to: if last { f32::MAX } else { to }, first: false, last });
    }

    // what each foot does at a time
    let strike = -g.strike.to_radians() * if g.run { 1.0 } else { (fr / g.speed).clamp(0.5, 1.4) };
    let push = g.push.to_radians() * (fr / g.speed).clamp(0.6, 1.25);
    let sole = |s: usize| f.sole[s];
    struct Now {
        ankle: Vec3,
        yaw: f32,
        tilt: Quat,
        pitch: f32,
        toes: f32,
        down: bool,
    }
    let planted = |p: &Print, t: f32| -> Now {
        let len = (p.to - p.from).min(2.0 * g.duty * period);
        let u = if p.first { 1.0 - (p.to - t) / (0.5 * period) } else if p.last { ((t - p.from) / (1.2 * period)).min(0.5) } else { (t - p.from) / len };
        let (mut pitch, mut toes) = (0.0, 0.0);
        let s = sole(p.side);
        let mut point = s.ball;
        if !p.first && u < 0.2 {
            pitch = strike * (1.0 - smoothstep(0.0, 0.2, u)) * if p.last { 0.4 } else { 1.0 };
            point = if pitch < 0.0 { s.heel } else { s.ball };
        }
        let lift_at = if g.run { 0.42 } else { 0.55 };
        if !p.last && u > lift_at {
            let r = ((u - lift_at) / (1.0 - lift_at)).clamp(0.0, 1.0);
            pitch = push * r.powf(1.7) * if p.first { 0.6 } else { 1.0 } * if s.stiff { 0.7 } else { 1.0 };
            toes = pitch;
            // the toes lie flat and the foot turns around their joint
            point = s.roll;
        }
        let turn = Quat::from_rotation_z(p.yaw) * Quat::from_rotation_x(pitch);
        let point_at = p.at + p.tilt * (Quat::from_rotation_z(p.yaw) * vec3(point.x, point.y, if toes != 0.0 { point.z - s.ball.z } else { 0.0 }) * f.scale);
        Now { ankle: point_at - p.tilt * turn * point * f.scale, yaw: p.yaw, tilt: p.tilt, pitch, toes, down: true }
    };
    let foot = |side: usize, t: f32| -> Now {
        // a landing right on a picture falls on the same side of it in every stride
        let t = t + 1e-4;
        let mine: Vec<&Print> = prints.iter().filter(|p| p.side == side).collect();
        let i = mine.iter().rposition(|p| p.from <= t).unwrap_or(0);
        let p = mine[i];
        if t <= p.to || i + 1 == mine.len() {
            return planted(p, t.min(p.to));
        }
        let q = mine[i + 1];
        let w = ((t - p.to) / (q.from - p.to).max(1e-3)).clamp(0.0, 1.0);
        let (a, b) = (planted(p, p.to), planted(q, q.from));
        let far = a.ankle.distance(b.ankle);
        // it leaves the ground before it goes on, and is there before it comes down
        // (in a clip for a game a whole picture before, however quick the step: there the ground runs under it)
        let early = if trip.rolling { (1.0 / fps / (q.from - p.to).max(1e-3)).clamp(0.07, 0.16) } else { 0.07 };
        let e = if g.run { w * w * (3.0 - 2.0 * w) } else { let w = ((w - 0.05) / (0.95 - early)).clamp(0.0, 1.0); 0.2 * w + 0.8 * w * w * (3.0 - 2.0 * w) };
        let over = 0.03 * leg * smoothstep(0.0, 0.14, w) * (1.0 - smoothstep(0.86, 1.0, w));
        let mut ankle = a.ankle.lerp(b.ankle, e);
        let lift = g.lift * leg * (0.35 + 0.65 * (far / (0.8 * step_of(v).max(0.2 * leg))).min(1.0));
        let bump = (std::f32::consts::PI * w.powf(if g.run { 0.8 } else { 0.85 })).sin().max(0.0);
        ankle.z += lift * bump;
        // the lower leg folds behind a runner
        let pitch = if g.run { a.pitch * (1.0 - smoothstep(0.0, 0.75, w)) * (1.0 + 0.6 * bump) + b.pitch * smoothstep(0.55, 1.0, w) } else { a.pitch * (1.0 - smoothstep(0.0, 0.6, w)) + b.pitch * smoothstep(0.35, 0.95, w) };
        let toes = a.toes * (1.0 - smoothstep(0.0, 0.3, w));
        let yaw = p.yaw + (near_angle(q.yaw, p.yaw) - p.yaw) * smoothstep(0.1, 0.9, w);
        let tilt = p.tilt.slerp(q.tilt, w);
        // never through the ground or the edge of a stair
        let turn = tilt * Quat::from_rotation_z(yaw) * Quat::from_rotation_x(pitch);
        let s = sole(side);
        let need = [s.heel, s.ball, s.toe].iter().map(|c| {
            let at = ankle + turn * *c * f.scale;
            let h = land(at, p.at.z.max(q.at.z)).0;
            let far = (at.truncate().distance(a.ankle.truncate())).min(at.truncate().distance(b.ankle.truncate()));
            h + if (h - p.at.z).abs() > 0.03 * leg { 0.12 * leg * (far / (0.5 * leg)).min(0.35) } else { over } - at.z
        }).fold(0.0, f32::max);
        ankle.z += need;
        Now { ankle, yaw, tilt, pitch, toes, down: false }
    };

    // the lowest pose of a run, the landing of a walk, on a drawing
    let shift = trip.beat.filter(|_| going).map_or(0.0, |[first, q]| {
        let pose = if g.run { (1.0 - g.duty) * period } else { swing };
        let s = (first - pose).rem_euclid(q);
        if trip.rolling { s - q } else { s }
    });
    let settle = if trip.stop { 0.45 } else { 0.0 };
    let frames = ((trip.seconds.filter(|_| going).unwrap_or(total + shift).max(total) + settle) * fps).round().max(1.0) as usize;
    let dt = 1.0 / fps;
    let when = |i: usize| i as f32 * dt - shift;
    let feet: Vec<[Now; 2]> = (0..=frames).map(|i| [foot(LEFT, when(i)), foot(RIGHT, when(i))]).collect();

    // weight on the left foot (+1) or the right one (-1), and which foot is in front
    let base = |i: usize| { let t = when(i).max(0.0); (root(t.min(if trip.stop { total } else { f32::MAX })), yaw(t.min(total))) };
    let stride = step_of(v).max(0.35 * leg).min(1.1 * leg * if g.run { 1.6 } else { 1.0 });
    let mut weight: Vec<f32> = feet.iter().map(|f| match (f[0].down, f[1].down) { (true, false) => 1.0, (false, true) => -1.0, _ => 0.0 }).collect();
    let mut ahead: Vec<f32> = (0..=frames).map(|i| {
        let (_, y) = base(i);
        ((feet[i][0].ankle - feet[i][1].ankle).dot(facing(y)) / stride).clamp(-1.3, 1.3)
    }).collect();
    let mut floor: Vec<f32> = (0..=frames).map(|i| {
        let t = when(i);
        // the height of the ground under the body: between the last two prints
        let on = |s: usize| { let l: Vec<&Print> = prints.iter().filter(|p| p.side == s).collect(); let k = l.iter().rposition(|p| p.from <= t).unwrap_or(0); let up = l.get(k + 1).filter(|_| t > l[k].to); up.map_or(l[k].at.z, |n| l[k].at.z + (n.at.z - l[k].at.z) * smoothstep(l[k].to, n.from, t)) };
        (on(LEFT) + on(RIGHT)) / 2.0
    }).collect();
    let soft = (0.22 * period * fps).max(0.6);
    smooth(&mut weight, soft);
    smooth(&mut ahead, 0.08 * period * fps);
    smooth(&mut floor, 0.3 * period * fps);

    // the arms follow a little late and swing on when the body stops
    let trail = |late: f32, wobble: f32| -> Vec<f32> {
        if g.loose <= 0.0 { return ahead.clone() }
        let (mut x, mut speed) = (ahead[0], 0.0f32);
        let w = std::f32::consts::TAU / (period * 2.0) * (2.6 - late);
        let mut out = vec![];
        for i in 0..=frames {
            for _ in 0..8 {
                let h = dt / 8.0;
                speed += (w * w * (ahead[i] - x) - 2.0 * wobble * w * speed) * h;
                x += speed * h;
            }
            out.push(x);
        }
        out
    };
    let swing_arm = trail(0.1, 0.75);
    let swing_fore = trail(0.7, 0.62);

    let grow = |t: f32| if trip.rolling { 1.0 } else { smoothstep(0.0, 0.9 * period, t) } * if trip.stop { 1.0 - smoothstep(total - 0.6 * period, total + 0.25, t) } else { 1.0 };
    let clear = [f.arm_clear(LEFT), f.arm_clear(RIGHT)];
    let mut run: Vec<Stance> = Vec::with_capacity(frames + 1);
    let mut height: Vec<f32> = vec![];
    let hips_at = f.rest[f.bones.hips].at.z;
    let mut limit: Vec<f32> = vec![];
    for i in 0..=frames {
        let t = when(i).max(0.0);
        let on = grow(t);
        let (p, y) = base(i);
        let q = ahead[i];
        let w = weight[i];
        let mut s = Stance { at: p.with_z(floor[i]), yaw: y, hips: Vec3::ZERO, turn: start.turn.clone() };
        let stand = 0.25 + 0.75 * on;
        let deg = |x: [f32; 3]| x.map(|v| v * stand);
        // the body turns into a bend before it gets there
        let bend_ahead = near_angle(yaw((t + 0.45).min(total)), y) - y;
        let bank = bend_ahead.clamp(-0.6, 0.6).to_degrees() * fr.min(1.5) * on;
        let hip = [g.hips[0] * stand, g.hips[1] * stand - w * g.hip_tilt * on + bank * 0.25, g.hips[2] - q * g.hip_turn * on];
        f.set(&mut s, f.bones.hips, hip);
        let late = |v: &[f32], frames: f32| { let x = (i as f32 - frames).max(0.0); let k = x as usize; v[k] + (v[(k + 1).min(v.len() - 1)] - v[k]) * x.fract() };
        let (ql, wl) = (late(&ahead, 0.04 * fps), late(&weight, 0.05 * fps));
        let sp = deg(g.spine);
        let bounce = late(&ahead, 0.07 * fps).abs() * on;
        let spine = [sp[0] + bounce * g.nod * 0.5, sp[1] + wl * g.hip_tilt * 0.9 * on + bank * 0.2, sp[2] + ql * (g.chest_turn + g.hip_turn) * on];
        f.spine(&mut s, spine);
        let hd = deg(g.head);
        let look = bend_ahead.clamp(-0.9, 0.9).to_degrees() * 0.55;
        // the face stays level and looks where it goes
        let head = [hd[0] - 0.75 * (hip[0] - g.hips[0] * stand) + (bounce - 0.5) * g.nod * on, hd[1] - 0.6 * (hip[1] + spine[1]) + wl * g.tilt * on, hd[2] - (hip[2] + spine[2]) * 0.9 + look];
        f.head(&mut s, head);
        for side in [LEFT, RIGHT] {
            let k = -sign(side) * on;
            let (a, b) = (swing_arm[i] * k, swing_fore[i] * k);
            let lazy = if g.arm_out < 60.0 { g.arm_out.max(clear[side]) } else { g.arm_out };
            if let Some(sh) = f.bones.shoulder[side] {
                f.set(&mut s, sh, [g.shoulders * stand + a * 1.5, a * 0.12 * g.swing, 0.0]);
            }
            let front = g.arm_front * stand + g.swing * a * if a > 0.0 { 1.0 } else { 0.8 };
            let elbow = 10.0 + (g.elbow - 10.0) * stand + g.elbow_swing * (0.5 + b) * on;
            let across = g.across * a.max(0.0);
            f.arm_angles(&mut s, side, [lazy * (0.7 + 0.3 * stand) - across + g.wild * (-a).max(0.0), front, g.arm_twist * stand - across], [elbow.max(3.0), 0.0]);
            f.set(&mut s, f.bones.arm[side][2], [6.0 - 14.0 * (b - a) * g.loose, 0.0, 0.0]);
            shape_hand(f, &mut s, side, if on > 0.02 || g.name == "zombie" { g.hand } else { "relaxed" })?;
        }
        // hips: over the foot that carries, low when the legs are apart
        s.hips.x = w * g.sway * hip_x(LEFT) * on;
        // a runner is highest right after the push, not in the middle of the flight
        let open = if g.run { ahead[(i + (0.12 * period * fps).round() as usize).min(frames)] } else { q }.abs().min(1.0);
        let wave = if g.run { g.bob * (open - 0.55) } else { -g.bob * open };
        let h = f.size.leg * (-g.crouch * stand - 0.004 + wave * on);
        s.hips.z = h;
        height.push(h);
        // how high they may be at most
        let j = f.joints(&s);
        let inv = s.place(f.scale).inverse();
        let most = (0..2).map(|side| f.reach_height(&j, side, inv.transform_point3(feet[i][side].ankle), 0.996) - hips_at).fold(f32::MAX, f32::min);
        limit.push(most);
        run.push(s);
    }
    // stay below the limit without jerks
    let r = ((0.16 * period * fps).round() as usize).max(1);
    let low: Vec<f32> = (0..=frames).map(|i| (i.saturating_sub(r)..=(i + r).min(frames)).map(|k| limit[k].min(height[k] + 0.02 * leg)).fold(f32::MAX, f32::min)).collect();
    let mut z: Vec<f32> = height.iter().zip(&low).map(|(h, l)| h.min(*l)).collect();
    smooth(&mut z, r as f32 * 0.6);

    let begin = if trip.rolling { 0.0 } else { (0.75 * period).clamp(0.2, 0.5) };
    for (i, s) in run.iter_mut().enumerate() {
        let t = i as f32 * dt;
        s.hips.z = z[i].min(limit[i] + 0.004 * f.size.leg);
        if t < begin {
            // out of whatever it did before
            let e = smoothstep(0.0, begin, t);
            let world = (s.at, s.yaw);
            let from = Stance { at: s.at, yaw: s.yaw, hips: start.hips, turn: start.turn.clone() };
            let hips = start.hips.lerp(s.hips, e);
            *s = f.mix(&from, s, e);
            (s.at, s.yaw) = world;
            s.hips = hips;
        }
        let inv = s.place(f.scale).inverse();
        let mut j = f.joints(s);
        for side in [LEFT, RIGHT] {
            let n = &feet[i][side];
            let turn = Quat::from_rotation_z(-s.yaw) * n.tilt * Quat::from_rotation_z(n.yaw) * Quat::from_rotation_x(n.pitch);
            let knee = Quat::from_rotation_z(0.6 * (near_angle(n.yaw, s.yaw) - s.yaw) + sign(side) * 0.03) * Vec3::NEG_Y;
            f.leg(s, &mut j, side, &Foot { ankle: inv.transform_point3(n.ankle), turn, toes: n.toes }, knee);
        }
    }
    Ok(Trail { run, distance: dist, speed: v, steps, notes })
}

/// Blur a curve over time; `width` is in frames.
pub(crate) fn smooth(v: &mut [f32], width: f32) {
    if width < 0.3 || v.len() < 3 {
        return;
    }
    let old = v.to_vec();
    let r = (width * 2.5).ceil() as i64;
    let w: Vec<f32> = (-r..=r).map(|k| (-0.5 * (k as f32 / width).powi(2)).exp()).collect();
    let sum: f32 = w.iter().sum();
    let last = old.len() as i64 - 1;
    for (i, x) in v.iter_mut().enumerate() {
        *x = (-r..=r).zip(&w).map(|(k, w)| old[(i as i64 + k).clamp(0, last) as usize] * w).sum::<f32>() / sum;
    }
}
