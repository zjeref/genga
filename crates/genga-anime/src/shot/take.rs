//! From a wish ("close up of Mira from the left, push in") to the path of a camera.

use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

/// The camera at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Take {
    pub at: Vec3,
    /// -Z looks ahead, Y is up
    pub turn: Quat,
    pub lens: f32,
    /// metres to what should be sharp
    pub focus: f32,
}
impl Take {
    /// Where a point is on the picture: right and up from -1 to 1, and how far away it is.
    pub fn see(&self, p: Vec3, aspect: f32) -> Vec3 {
        let q = self.turn.inverse() * (p - self.at);
        let (th, tv) = tans(self.lens, aspect);
        let d = -q.z;
        vec3(q.x / (d.max(1e-6) * th), q.y / (d.max(1e-6) * tv), d)
    }
}
/// Tangent of half the angle the lens sees, across and up.
pub fn tans(lens: f32, aspect: f32) -> (f32, f32) {
    let t = 18.0 / lens;
    if aspect >= 1.0 { (t, t / aspect) } else { (t * aspect, t) }
}

/// The wish.
#[derive(Clone, Debug)]
pub struct Wish {
    pub size: Size,
    /// the size it ends with
    pub to_size: Option<Size>,
    pub angle: Angle,
    /// degrees from the front of the subject to the camera, + = to the subject's left; `None`: three quarters from the better side
    pub around: Option<f32>,
    /// degrees above the subject; `None`: from the angle
    pub above: Option<f32>,
    pub roll: Option<f32>,
    pub lens: Option<f32>,
    pub moves: Vec<Move>,
    /// 1 = as usual
    pub amount: f32,
    pub seed: u64,
    /// may stand a little elsewhere when something is in the way
    pub free: bool,
    /// where in the picture the subject has to be, as far down as its size shows: left, top, right, bottom from 0 to 1
    pub inside: Option<[f32; 4]>,
}
/// The corners of what belongs into the box: the figures down to where their size cuts them.
fn figure(all: &[Target], size: Size) -> Vec<Vec3> {
    let mut v = vec![];
    for t in all {
        if !t.person || size <= Size::Wide { v.extend(&t.outline); v.push(t.crown); continue }
        let (h, side) = (t.head, if size >= Size::CloseUp { 0.4 * t.head } else { t.half.max(0.5 * t.head) });
        let down = (t.hips - t.crown).normalize_or(Vec3::NEG_Z);
        let long = match size { Size::MediumWide => t.height * 0.60, Size::Medium => t.height * 0.44, Size::MediumClose => 2.05 * h, Size::CloseUp => 1.46 * h, _ => 0.8 * h };
        for a in 0..6 {
            let r = Quat::from_rotation_z(a as f32 * 1.0472) * Vec3::X * side;
            v.push(t.eyes + r);
        }
        v.push(t.crown);
        v.push(t.crown + down * long);
    }
    v
}
impl Take {
    /// Left, top, right, bottom of points on the picture, 0 to 1.
    pub fn bounds(&self, points: &[Vec3], aspect: f32) -> [f32; 4] {
        points.iter().map(|p| self.see(*p, aspect)).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| {
            let (x, y) = ((p.x + 1.0) / 2.0, (1.0 - p.y) / 2.0);
            [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
        })
    }
    /// Turn the camera and go nearer (or, from a fixed place, zoom) until the points fill the box.
    fn fill(mut self, points: &[Vec3], to: [f32; 4], aspect: f32, stay: bool) -> Take {
        let c = Aabb::from_points(points).center();
        for _ in 0..14 {
            let b = self.bounds(points, aspect);
            let (th, tv) = tans(self.lens, aspect);
            let turn = |a: f32, b: f32, t: f32| f32::atan((b * 2.0 - 1.0) * t) - f32::atan((a * 2.0 - 1.0) * t);
            let mid = |b: [f32; 4], i: usize| (b[i] + b[i + 2]) / 2.0;
            self.turn = Quat::from_rotation_z(turn(mid(b, 0), mid(to, 0), th)) * self.turn * Quat::from_rotation_x(turn(mid(b, 1), mid(to, 1), tv));
            let k = ((b[3] - b[1]) / (to[3] - to[1])).max((b[2] - b[0]) / (to[2] - to[0])).clamp(0.4, 2.5);
            if stay { self.lens = (self.lens / k).clamp(12.0, 400.0) } else { self.at = c + (self.at - c) * k }
        }
        self
    }
}
/// What there is to see.
pub struct Set<'a> {
    pub fps: f32,
    pub aspect: f32,
    /// moment by moment, one frame apart: the subjects
    pub subjects: &'a [Vec<Target>],
    /// who they are with: over whose shoulder, through whose eyes
    pub partner: Option<&'a [Target]>,
    /// everybody else
    pub others: &'a [Vec<Target>],
    /// the camera stays on this side of the line from the subject to the partner: 1 = right of it, -1 = left
    pub line: Option<f32>,
    /// distance to the first solid thing on the way from one point to another
    pub blocked: &'a dyn Fn(Vec3, Vec3) -> Option<f32>,
    pub speakers: &'a [Speaker],
}
/// Somebody who says something during the shot, moment by moment.
pub struct Speaker {
    pub at: Vec<Target>,
    pub speaks: Vec<bool>,
    /// the shot is about them
    pub subject: bool,
}
/// How much of what somebody says can be seen on the lips, 0 .. 1, and what is mostly in the way.
#[derive(Clone, Copy, Debug)]
pub struct Lips { pub seen: f32, pub why: &'static str }
pub struct Shot {
    pub takes: Vec<Take>,
    pub moving: bool,
    /// how much of the time the faces are hidden behind something, 0 .. 1
    pub hidden: f32,
    /// how much of the time the subject is in the picture
    pub inside: f32,
    /// one for each speaker
    pub lips: Vec<Lips>,
    pub notes: Vec<String>,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Even speed with soft ends.
fn glide(t: f32) -> f32 {
    const R: f32 = 0.18;
    let t = t.clamp(0.0, 1.0);
    let f = |t: f32| t * t / (2.0 * R);
    (if t < R { f(t) } else if t > 1.0 - R { 1.0 - R - f(1.0 - t) } else { t - R / 2.0 }) / (1.0 - R)
}
fn level(yaw: f32) -> Vec3 {
    vec3(yaw.sin(), -yaw.cos(), 0.0)
}
/// The mean of what lies within `r` moments, falling off to the sides.
fn blur(v: &[Vec3], r: f32) -> Vec<Vec3> {
    if r < 1.0 || v.len() < 3 { return v.to_vec() }
    let n = (2.5 * r) as isize;
    let w: Vec<f32> = (-n..=n).map(|k| (-0.5 * (k as f32 / r).powi(2)).exp()).collect();
    let sum: f32 = w.iter().sum();
    (0..v.len() as isize).map(|i| (-n..=n).map(|k| {
        // past the ends it goes on as it went there
        let j = i + k;
        let l = v.len() as isize - 1;
        let p = if j < 0 { v[0] * 2.0 - v[(-j).min(l) as usize] } else if j > l { v[l as usize] * 2.0 - v[(2 * l - j).max(0) as usize] } else { v[j as usize] };
        p * w[(k + n) as usize]
    }).sum::<Vec3>() / sum).collect()
}
/// A calm, never repeating sway.
fn sway(t: f32, seed: u64) -> [f32; 5] {
    let mut r = Rng::new(seed);
    std::array::from_fn(|_| [(0.45, 1.0), (1.1, 0.5), (2.3, 0.22), (4.1, 0.06)].iter().map(|(f, a)| (t * f * r.range(0.85, 1.15) * TAU + r.range(0.0, TAU)).sin() * a).sum::<f32>() / 1.4)
}

/// The same view with a straight horizon.
fn level_again(q: Quat) -> Quat {
    look_rotation(q * Vec3::NEG_Z)
}

struct View {
    dir: Vec3,
    lens: f32,
    /// closer than asked, because of what is behind the camera
    squeeze: f32,
}

/// How far away the camera has to be so that everything asked for is in the frame.
fn distance(f: &Framing, dir: Vec3, lens: f32, aspect: f32, shift: f32) -> f32 {
    let (th, tv) = tans(lens, aspect);
    let turn = look_rotation(-dir);
    let (r, u) = (turn * Vec3::X, turn * Vec3::Y);
    let mut d = f.height / 2.0 / tv;
    for p in &f.keep {
        let q = *p - f.middle;
        d = d.max((q.dot(r).abs() / (th * (0.94 - shift.abs()).max(0.5))) + q.dot(dir)).max(q.dot(u).abs() / (tv * 0.95) + q.dot(dir));
    }
    d.max(0.05)
}

/// Where the subjects are in the picture, down to where `size` cuts them.
pub fn seen(t: &Take, all: &[Target], size: Size, aspect: f32) -> [f32; 4] {
    t.bounds(&figure(all, size), aspect)
}
/// Works out the shot, one take per moment.
pub fn film(w: &Wish, set: &Set) -> Result<Shot> {
    let n = set.subjects.len();
    if n == 0 || set.subjects[0].is_empty() {
        return Err(Error::invalid("the shot has nothing to look at"));
    }
    if let Some(b) = w.inside {
        if !(b[0] >= -1.0 && b[1] >= -1.0 && b[2] <= 2.0 && b[3] <= 2.0 && b[2] - b[0] > 0.02 && b[3] - b[1] > 0.02) { return Err(Error::invalid(format!("`box` {b:?} is [left, top, right, bottom] with 0, 0 at the top left and 1, 1 at the bottom right of the picture"))) }
        if w.to_size.is_some() { return Err(Error::invalid("`box` and `to_size` do not go together; `move`: push_in goes nearer from the box")) }
    }
    let mut notes = vec![];
    let has = |m: Move| w.moves.contains(&m);
    let lens0 = w.lens.unwrap_or(match w.angle { Angle::Pov => 35.0, Angle::OverShoulder => w.size.lens().min(50.0), _ => w.size.lens() });

    // ---- what is framed, moment by moment
    let ratio = |i: usize| i as f32 / (n - 1).max(1) as f32;
    let frames: Vec<Framing> = (0..n).map(|i| {
        let a = framing(&set.subjects[i], w.size);
        match w.to_size {
            Some(to) => {
                let (b, t) = (framing(&set.subjects[i], to), glide(ratio(i)));
                // even to the eye: sizes grow by factors
                let height = a.height * (b.height / a.height).powf(t);
                let k = if (b.height - a.height).abs() > 1e-4 { (height - a.height) / (b.height - a.height) } else { t };
                Framing { middle: a.middle.lerp(b.middle, k), height, keep: if t < 0.5 { a.keep } else { b.keep }, eyes: a.eyes }
            }
            None => a,
        }
    }).collect();
    let high = frames.iter().map(|f| f.height).sum::<f32>() / n as f32;
    let raw: Vec<Vec3> = frames.iter().map(|f| f.middle).collect();
    let mean = raw.iter().sum::<Vec3>() / n as f32;
    let bounds = Aabb::from_points(&raw);
    let drift = bounds.size().length() * 0.5 / high;

    // ---- how it goes along with the subject
    #[derive(PartialEq)]
    enum Along { Stand, Turn, Travel }
    let along = if has(Move::Follow) { Along::Travel } else if has(Move::PanWith) { Along::Turn } else if has(Move::Static) || drift < 0.10 || matches!(w.angle, Angle::OverShoulder) {
        Along::Stand
    } else if w.size <= Size::Wide { if drift < 0.45 { Along::Stand } else { Along::Turn } } else { Along::Travel };
    let soft = if drift < 0.35 { 0.5 } else { 0.28 } * set.fps;
    let path: Vec<Vec3> = match along {
        Along::Stand if w.to_size.is_some() => blur(&raw, 0.5 * set.fps),
        Along::Stand => vec![bounds.center().lerp(mean, 0.5); n],
        _ => blur(&raw, soft),
    };
    // the eyes where they are highest: who looks up later must not be seen from below
    let high_part = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); v[(v.len() - 1) * 4 / 5] };
    let eyes_z = if along == Along::Stand { high_part(frames.iter().map(|f| f.eyes.z).collect()) } else { path[0].z + high_part(frames.iter().map(|f| f.eyes.z - f.middle.z).collect()) };
    // near a face the camera stands a little above it, more when the chin goes up
    let over = if w.size >= Size::MediumClose && w.angle == Angle::EyeLevel && set.subjects[0].iter().all(|t| t.person) {
        let up = high_part(set.subjects.iter().flatten().map(|t| t.face.z.clamp(-1.0, 1.0).asin()).collect());
        4f32.to_radians() + (0.6 * up).clamp(0.0, 0.2)
    } else { 0.0 };
    // a frame that stands still has to hold the whole movement
    let mut whole = frames[0].clone();
    whole.middle = path[0];
    whole.height = frames[0].height;
    if along == Along::Stand && w.to_size.is_none() {
        whole.keep = frames.iter().step_by((n / 12).max(1)).chain(frames.last()).flat_map(|f| f.keep.clone()).collect();
        if drift > 0.1 {
            whole.height += bounds.size().z;
            whole.keep.extend(set.subjects.iter().step_by((n / 12).max(1)).chain(set.subjects.last()).flatten().flat_map(|t| if t.person { vec![t.crown, t.chin] } else { vec![t.eyes] }));
        }
    }

    // ---- from where
    let mid = &set.subjects[n / 2];
    let partner = |i: usize| set.partner.map(|p| &p[i.min(p.len() - 1)]);
    let who = Vec3::from(mid.iter().map(|t| t.middle()).sum::<Vec3>() / mid.len() as f32);
    let mut front = set.subjects.iter().flatten().map(|t| t.front).sum::<Vec3>().normalize_or(mid[0].front);
    // who speaks is seen from where the face looks, even while the body runs the other way
    if let (1, None, Some(p)) = (mid.len(), w.around, set.speakers.iter().find(|p| p.subject)) {
        let face = p.at.iter().zip(&p.speaks).filter(|x| *x.1).map(|x| x.0.face.with_z(0.0)).sum::<Vec3>().normalize_or(front);
        if face.dot(front) < 0.9 { front = face }
    }
    if mid.len() > 1 {
        // across the line between them, from the side they face
        let d = (mid[mid.len() - 1].middle() - mid[0].middle()).with_z(0.0);
        let side = vec3(d.y, -d.x, 0.0).normalize_or(front);
        // right of the line from the first to the last is where `side` points
        let all = set.subjects[n / 2].iter().map(|t| t.front).sum::<Vec3>() / mid.len() as f32;
        let to = set.line.unwrap_or(if side.dot(all).abs() > 0.3 { side.dot(all).signum() } else if side.y <= 0.0 { 1.0 } else { -1.0 });
        front = side * to;
    }
    let yaw = front.x.atan2(-front.y);
    // which side of the subject is the camera's side of the line
    let side = match (partner(n / 2), set.line) {
        (Some(p), line) if mid.len() == 1 => {
            let l = (p.middle() - who).with_z(0.0).normalize_or(front);
            // + = the subject's left; left of the line is -1
            let left = level(yaw + FRAC_PI_2);
            let own = l.cross(left).z;
            let k = line.unwrap_or(1.0);
            if own.abs() < 0.2 { 1.0 } else { -k * own.signum() }
        }
        _ => if w.seed % 2 == 0 { 1.0 } else { -1.0 },
    };
    let around = w.around.unwrap_or(if mid.len() > 1 { 0.0 } else { 34.0 * side }).to_radians();
    let above = w.above.unwrap_or(w.angle.elevation()).to_radians();
    let roll = w.roll.unwrap_or(if w.angle == Angle::Dutch { 13.0 * if around > 0.0 { -1.0 } else { 1.0 } } else { 0.0 }).to_radians();
    let low = mid.iter().map(|t| t.feet.z).fold(f32::MAX, f32::min);
    let floor = low.min(whole.middle.z) + if mid[0].person { 0.12 } else { 0.0 };

    // direction to the camera, with its natural height: at the eyes near by, at the chest far off
    let direction = |yaw: f32, up: f32, d: f32| -> Vec3 {
        let mut e = up;
        if w.above.is_none() && matches!(w.angle, Angle::EyeLevel | Angle::Dutch) {
            let z = if w.size >= Size::MediumWide { eyes_z } else { whole.middle.z.min(low + mid[0].height * 0.72) };
            e += ((z - whole.middle.z) / d).clamp(-0.5, 0.5).asin() + over;
        }
        // not into the ground
        e = e.max(((floor - whole.middle.z) / d).clamp(-1.0, 1.0).asin());
        level(yaw) * e.cos() + Vec3::Z * e.sin()
    };
    // looking room: the subject stands a little on the side it looks away from
    let lead = |dir: Vec3, k: f32| -> f32 {
        if set.subjects[0].len() > 1 || !mid[0].person { return 0.0 }
        let right = look_rotation(-dir) * Vec3::X;
        let s = front.dot(right);
        k * s.signum() * smooth(s.abs() / 0.75)
    };
    let room = match w.size { Size::ExtremeWide => 0.36, Size::Wide => 0.2, Size::ExtremeCloseUp => 0.08, _ => 0.22 } * if set.aspect < 1.0 { 0.45 } else { 1.0 };

    // ---- what is in the way
    let blocked = |from: Vec3, to: Vec3, i: usize, me: usize| -> bool {
        let d = from.distance(to);
        if (set.blocked)(to, from).is_some_and(|t| t < d - 0.02) { return true }
        set.others.get(i).into_iter().flatten().chain(set.subjects[i].iter().enumerate().filter(|(k, t)| *k != me && t.person).map(|x| x.1)).any(|o| {
            // a person is a post, a head wide
            let r = o.head * 0.5;
            (1..24).any(|k| {
                let p = to.lerp(from, k as f32 / 24.0);
                p.distance(to) > r && o.near(p) < r
            })
        })
    };
    let hides = |at: Vec3, i: usize| -> f32 {
        let all = &set.subjects[i];
        let mut sum = 0.0;
        for (me, t) in all.iter().enumerate() {
            // a little in front of the skin, or the subject would hide itself
            let off = (at - t.eyes).normalize_or(front) * if t.person { 0.16 * t.head } else { 0.0 };
            let points: &[(Vec3, f32)] = if t.person { &[(t.eyes, 0.5), (t.chin, 0.2), (t.chest, if w.size <= Size::Medium { 0.3 } else { 0.0 })] } else { &[(t.eyes, 0.5), (t.crown, 0.5)] };
            // things hide themselves, so the ray stops before them
            let off = if t.person { off } else { (at - t.eyes).normalize_or(front) * t.outline.iter().map(|p| p.distance(t.eyes)).fold(0.0, f32::max) * 1.01 };
            sum += points.iter().map(|(p, k)| if blocked(at, *p + off, i, me) { *k } else { 0.0 }).sum::<f32>();
        }
        sum / all.len() as f32
    };
    // what keeps a mouth from being seen
    let unseen = |t: &Take, m: &Target, i: usize| -> Option<&'static str> {
        let p = t.see(m.mouth, set.aspect);
        if p.z <= 0.0 || p.x.abs() > 0.98 || p.y.abs() > 0.98 { return Some("outside the picture") }
        let to = (t.at - m.mouth).normalize_or(m.face);
        if m.face.dot(to) < -0.17 { return Some("turned away") }
        let (from, far) = (m.mouth + to * 0.12 * m.head, t.at.distance(m.mouth));
        let person = set.others.get(i).into_iter().flatten().chain(&set.subjects[i]).any(|o| o.person && o.eyes.distance(m.eyes) > 1e-3 && (1..24).any(|k| o.near(from.lerp(t.at, k as f32 / 24.0)) < o.head * 0.45));
        (person || (set.blocked)(from, t.at).is_some_and(|d| d < far - 0.02)).then_some("covered")
    };
    let crowded = |at: Vec3, i: usize| -> bool {
        set.others.get(i).into_iter().flatten().chain(&set.subjects[i]).chain(partner(i)).any(|t| t.person && t.near(at) < 0.75 * t.head)
            || [Vec3::X, Vec3::Y, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Y, Vec3::NEG_Z].iter().any(|d| (set.blocked)(at, at + *d * 0.12).is_some())
    };
    let tests: Vec<usize> = { let mut v = vec![0, n / 4, n / 2, 3 * n / 4, n - 1]; v.dedup(); v };

    // ---- the move
    let k = w.amount;
    let snap = 1.0 / set.fps;
    let length = (n - 1) as f32 * snap;
    let go = |i: usize, t: &mut Take| {
        let base = t.at;
        let (x, time) = (ratio(i), i as f32 * snap);
        let eyes = frames[i].eyes.lerp(path[i], if set.subjects[0].len() > 1 { 1.0 } else { 0.25 });
        let ahead = (eyes - t.at).dot(t.turn * Vec3::NEG_Z);
        let (right, up) = (t.turn * Vec3::X, t.turn * Vec3::Y);
        let back = t.turn * Vec3::Z;
        let (th, tv) = tans(t.lens, set.aspect);
        let wide = ahead * th;
        let high = ahead * tv;
        for m in &w.moves {
            match m {
                Move::PushIn | Move::PullOut => {
                    let g = glide(x);
                    let s = (1.0 - 0.30 * k).max(0.2).powf(if *m == Move::PushIn { g } else { 1.0 - g });
                    // the eyes keep their place in the picture
                    let p = t.at - eyes;
                    t.at = eyes + p * s;
                }
                Move::PanLeft | Move::PanRight => {
                    let s = if *m == Move::PanLeft { 1.0 } else { -1.0 };
                    // it ends on the subject
                    t.turn = Quat::from_rotation_z(-s * (1.0 - glide(x * 1.25)) * 0.62 * k * f32::atan(th) * 2.0) * t.turn;
                }
                Move::TiltUp | Move::TiltDown => {
                    let s = if *m == Move::TiltUp { 1.0 } else { -1.0 };
                    t.turn *= Quat::from_rotation_x(-s * (1.0 - glide(x * 1.25)) * 0.75 * k * f32::atan(tv) * 2.0);
                }
                Move::TruckLeft | Move::TruckRight => {
                    let s = if *m == Move::TruckRight { 1.0 } else { -1.0 };
                    t.at += right * s * (glide(x) - 0.5) * 0.5 * k * wide;
                }
                Move::OrbitLeft | Move::OrbitRight => {
                    let s = if *m == Move::OrbitRight { 1.0 } else { -1.0 };
                    let q = Quat::from_rotation_z(s * (glide(x) - 0.5) * 0.62 * k);
                    let c = path[i];
                    t.at = c + q * (t.at - c);
                    t.turn = q * t.turn;
                }
                Move::CraneUp | Move::CraneDown => {
                    let g = if *m == Move::CraneUp { glide(x) } else { 1.0 - glide(x) };
                    // up and back, always with the subject in the frame
                    let to = t.at + Vec3::Z * g * 1.5 * k * high + back.with_z(0.0) * g * 0.35 * k * high;
                    let aim = |at: Vec3| look_rotation(eyes.lerp(path[i], 0.6) - at);
                    let q = aim(to) * aim(t.at).inverse();
                    t.at = to;
                    t.turn = q * t.turn;
                }
                Move::WhipPan => {
                    let l = (0.34f32).min(length * 0.5);
                    let g = 1.0 - (1.0 - (time / l).clamp(0.0, 1.0)).powi(3);
                    t.turn = Quat::from_rotation_z((1.0 - g) * 1.5 * k) * t.turn;
                }
                Move::DollyZoom => {
                    // the subject stays as large; what is behind it grows or shrinks
                    let s = (2.1f32).powf(k * (glide(x) - 0.35));
                    let s = s.clamp(18.0 / t.lens, 200.0 / t.lens);
                    t.at = eyes + (t.at - eyes) * s;
                    t.lens *= s;
                }
                Move::CrashZoom => {
                    let a = (0.35 * length).min(0.6);
                    let g = smooth((time - a) / 0.24);
                    let s = (2.3f32).powf(k * g);
                    // onto the face
                    let q = look_rotation(eyes - t.at) * t.turn.inverse();
                    t.turn = Quat::IDENTITY.slerp(q, g * 0.8) * t.turn;
                    t.lens *= s;
                }
                Move::Handheld => {
                    let s = sway(time, w.seed ^ 77);
                    let a = 0.009 * k * (50.0 / t.lens).sqrt();
                    t.at += (right * s[3] + up * s[4]) * 0.008 * k * ahead.min(4.0);
                    t.turn *= Quat::from_euler(EulerRot::XYZ, s[0] * a, s[1] * a, s[2] * a * 0.5);
                }
                Move::Static | Move::Follow | Move::PanWith => {}
            }
        }
        if roll != 0.0 { t.turn *= Quat::from_rotation_z(roll) }
        if mid[0].person { t.at.z = t.at.z.max(low + 0.06) }
        // nothing may get between where the camera starts and where the move takes it
        let d = t.at - base;
        if w.free && d.length() > 0.02 && let Some(x) = (set.blocked)(base, t.at + d.normalize() * 0.15) {
            t.at = base + d.normalize() * (x - 0.15).max(0.0);
        }
        t.focus = frames[i].eyes.distance(t.at);
    };

    let mut takes: Vec<Take>;
    match w.angle {
        Angle::Pov => {
            let p = set.partner.ok_or_else(|| Error::invalid("`pov` needs `with`: the character through whose eyes we look"))?;
            let eyes = blur(&p.iter().map(|p| p.eyes).collect::<Vec<_>>(), 0.12 * set.fps);
            let aim = blur(&raw, 0.18 * set.fps);
            takes = (0..n).map(|i| {
                let e = eyes[i.min(eyes.len() - 1)];
                let to = aim[i].lerp(frames[i].eyes, 0.5) - e;
                let at = e + to.normalize_or(front) * 0.16;
                let d = to.length();
                let lens = w.lens.unwrap_or_else(|| {
                    // as asked, within what still feels like eyes
                    let tv = frames[i].height / 2.0 / d.max(0.1);
                    (18.0 / tv / set.aspect.max(1.0)).clamp(24.0, 60.0)
                });
                Take { at, turn: look_rotation(to), lens, focus: frames[i].eyes.distance(at) }
            }).collect();
            if w.lens.is_none() {
                let l = takes.iter().map(|t| t.lens).sum::<f32>() / n as f32;
                takes.iter_mut().for_each(|t| t.lens = l);
            }
            if let Some(b) = w.inside {
                let points = figure(mid, w.size);
                let (was, to) = (takes[n / 2], takes[n / 2].fill(&points, b, set.aspect, true));
                let q = was.turn.inverse() * to.turn;
                for t in &mut takes { t.turn = level_again(t.turn * q); t.lens = to.lens }
            }
        }
        Angle::OverShoulder => {
            let p = partner(n / 2).ok_or_else(|| Error::invalid("`over_shoulder` needs `with`: the character whose shoulder is in front"))?;
            let (a, b) = (mid.iter().map(|t| t.eyes).sum::<Vec3>() / mid.len() as f32, p.eyes);
            let u = (b - a).with_z(0.0).normalize_or(front);
            let v = vec3(-u.y, u.x, 0.0);
            // the camera's side of the line from the subject to the partner
            let first = -set.line.unwrap_or(match w.around { Some(x) if x < 0.0 => 1.0, _ => -1.0 });
            let mut best: Option<(f32, Take)> = None;
            for (k, s) in [first, -first].into_iter().enumerate() {
                for back in [0.95, 0.75, 1.2, 0.6] {
                    let back = back * p.head / 0.24;
                    // where the two stand in the picture
                    let (xa, xb) = (0.27, 0.74);
                    let eye = |phi: f32| b + (u * phi.cos() + v * s * phi.sin()) * back + Vec3::Z * 0.10 * p.head / 0.24;
                    let apart = |phi: f32| { let e = eye(phi); (b - e).with_z(0.0).angle_between((a - e).with_z(0.0)) };
                    let f = &frames[n / 2];
                    let (mut lens, mut at) = (lens0, eye(0.5));
                    for _ in 0..6 {
                        let th = tans(lens, set.aspect).0;
                        let want = f32::atan(xa * th) + f32::atan(xb * th);
                        let (mut lo, mut hi) = (0.0, 1.5);
                        for _ in 0..20 {
                            let m = (lo + hi) / 2.0;
                            if apart(m) < want { lo = m } else { hi = m }
                        }
                        at = eye((lo + hi) / 2.0);
                        // the size asked for, as far as the distance allows
                        lens = w.lens.unwrap_or((18.0 * 2.0 * f.middle.distance(at) / f.height / set.aspect.max(1.0)).clamp(28.0, 70.0));
                    }
                    let th = tans(lens, set.aspect).0;
                    let aim = f.middle.lerp(f.eyes, 0.35);
                    let turn = look_rotation(aim - at);
                    // subject to one side, shoulder to the other
                    let to = (b - at).dot(turn * Vec3::X).signum();
                    let turn = Quat::from_rotation_z(-to * f32::atan(xa * th)) * turn;
                    let t = Take { at, turn, lens, focus: a.distance(at) };
                    let cost = hides(at, n / 2) * 4.0 + if crowded(at, n / 2) { 2.0 } else { 0.0 } + if (set.blocked)(b, at).is_some() { 3.0 } else { 0.0 } + k as f32 * 0.9 + (back - 0.95 * p.head / 0.24).abs() * 0.5;
                    let t = match w.inside { Some(b) => t.fill(&figure(mid, w.size), b, set.aspect, true), None => t };
                    if best.as_ref().is_none_or(|b| cost < b.0) { best = Some((cost, t)) }
                    if !w.free { break }
                }
                if best.as_ref().is_some_and(|b| b.0 < 0.5) { break }
            }
            takes = vec![best.unwrap().1; n];
        }
        _ => {
            // candidates, cheapest first
            let mut tries = vec![(0.0f32, 0.0f32)];
            if w.free {
                for a in [12.0, 24.0, 38.0, 55.0, 75.0] {
                    for s in [1.0, -1.0] {
                        for e in [0.0, 9.0, 20.0] { tries.push((a * s * -side, e)) }
                    }
                }
                tries.push((0.0, 9.0));
                tries.push((0.0, 20.0));
                tries.push((0.0, 34.0));
            }
            let points = figure(mid, w.size);
            let place = |i: usize, v: &View| -> Take {
                let f = &frames[i];
                if let Some(b) = w.inside {
                    let c = path[n / 2];
                    let mut t = Take { at: c + v.dir * whole.height * 3.0, turn: look_rotation(-v.dir), lens: v.lens, focus: 1.0 };
                    for k in 0..5 {
                        t = t.fill(&points, b, set.aspect, k == 4);
                        if !mid[0].person || t.at.z >= low + 0.07 { break }
                        // the camera stands on the ground, not in it
                        t.at.z = low + 0.08;
                        t.turn = look_rotation(c - t.at);
                    }
                    if along != Along::Stand { t.at += path[i] - c }
                    t.focus = f.eyes.distance(t.at);
                    return t;
                }
                let shift = lead(v.dir, room);
                let fixed = || distance(&whole, v.dir, v.lens, set.aspect, shift);
                let (at, dir) = match along {
                    Along::Stand if w.to_size.is_none() => (path[i] + v.dir * fixed(), v.dir),
                    Along::Turn => {
                        // from one place in the middle of the way
                        let at = path[n / 2] + v.dir * fixed().max(bounds.size().length() * 0.45);
                        (at, (at - path[i]).normalize_or(v.dir))
                    }
                    _ => {
                        let keep = if w.to_size.is_some() { vec![] } else { whole.keep.iter().map(|p| *p - whole.middle + path[i]).collect() };
                        (path[i] + v.dir * distance(&Framing { middle: path[i], keep, height: f.height, eyes: f.eyes }, v.dir, v.lens, set.aspect, shift), v.dir)
                    }
                };
                // aside for the looking room
                let turn = look_rotation(-dir) * Quat::from_rotation_y(f32::atan(-shift * tans(v.lens, set.aspect).0).clamp(-0.5, 0.5));
                Take { at, turn, lens: v.lens, focus: f.eyes.distance(at) }
            };
            let mut best: Option<(f32, View)> = None;
            for (da, de) in tries {
                let y = yaw + around + da.to_radians();
                let up = (above + de.to_radians()).min(1.5);
                let mut cost = da.abs() / 45.0 + de / 30.0;
                if best.as_ref().is_some_and(|b| b.0 <= cost) { continue }
                // over to the other side of the line is worse than anything but being blind
                if let (Some(p), 1) = (partner(n / 2), mid.len()) {
                    let l = (p.middle() - who).with_z(0.0);
                    if w.around.is_none() && l.cross(level(y)).z * -set.line.unwrap_or(0.0) < -0.02 { cost += 1.6 }
                }
                let mut v = View { dir: direction(y, up, whole.height * 2.0), lens: lens0, squeeze: 1.0 };
                v.dir = direction(y, up, distance(&whole, v.dir, v.lens, set.aspect, 0.0));
                let d = if w.inside.is_some() { place(n / 2, &v).at.distance(whole.middle) } else { distance(&whole, v.dir, v.lens, set.aspect, lead(v.dir, room)) };
                if let Some(t) = (set.blocked)(whole.middle, whole.middle + v.dir * (d + 0.2)) {
                    // a wall behind the camera: closer, with a wider lens
                    let near = t - 0.2;
                    let wide = (v.lens * near / d).max(18.0);
                    if near > mid[0].half.min(d * 0.3) + 0.02 && w.lens.is_none() && (w.inside.is_some() || distance(&whole, v.dir, wide, set.aspect, lead(v.dir, room)) <= near * 1.02) {
                        v.squeeze = d / near;
                        v.lens = wide;
                        cost += v.squeeze.log2() * 0.7;
                    } else {
                        cost += 3.0;
                    }
                }
                for i in &tests {
                    let mut t = place(*i, &v);
                    go(*i, &mut t);
                    cost += (3.5 * hides(t.at, *i) + if crowded(t.at, *i) { 1.5 } else { 0.0 }) / tests.len() as f32;
                }
                // a face that speaks wants to be seen
                for p in set.speakers.iter().filter(|p| p.subject && w.around.is_none()) {
                    let now: Vec<usize> = (0..n).filter(|i| p.speaks[*i]).collect();
                    let some = now.iter().step_by((now.len() / 5).max(1));
                    let bad = some.clone().filter(|i| { let mut t = place(**i, &v); go(**i, &mut t); unseen(&t, &p.at[**i], **i).is_some() }).count();
                    cost += 3.0 * bad as f32 / some.count().max(1) as f32;
                }
                if best.as_ref().is_none_or(|b| cost < b.0) { best = Some((cost, v)) }
            }
            let v = best.unwrap().1;
            if (v.dir - direction(yaw + around, above, whole.height * 2.0)).length() > 0.25 { notes.push("the camera stands somewhat elsewhere than asked: something was in the way".into()) }
            if v.squeeze > 1.15 { notes.push(format!("there is little room: a wider lens ({:.0} mm) from nearer", v.lens)) }
            takes = (0..n).map(|i| place(i, &v)).collect();
        }
    }
    takes.iter_mut().enumerate().for_each(|(i, t)| go(i, t));
    let moving = takes.windows(2).any(|t| t[0].at.distance(t[1].at) > 1e-5 || t[0].turn.dot(t[1].turn).abs() < 1.0 - 1e-7 || (t[0].lens - t[1].lens).abs() > 1e-3);

    // ---- what came of it
    let mut inside = 0;
    let mut hidden = 0.0;
    let step = (n / 24).max(1);
    let looked: Vec<usize> = (0..n).step_by(step).collect();
    for i in &looked {
        let t = &takes[*i];
        if set.subjects[*i].iter().all(|s| { let p = t.see(s.eyes, set.aspect); p.z > 0.0 && p.x.abs() < 0.97 && p.y.abs() < 0.97 }) { inside += 1 }
        if w.angle != Angle::Pov { hidden += hides(t.at, *i) }
    }
    let count = looked.len() as f32;
    let lips = set.speakers.iter().map(|p| {
        let now: Vec<Option<&str>> = (0..n).step_by((n / 60).max(1)).filter(|i| p.speaks[*i]).map(|i| unseen(&takes[i], &p.at[i], i)).collect();
        let of = |w: &str| now.iter().filter(|x| **x == Some(w)).count();
        let why = ["outside the picture", "turned away", "covered"].into_iter().max_by_key(|w| of(w)).unwrap();
        Lips { seen: now.iter().filter(|x| x.is_none()).count() as f32 / now.len().max(1) as f32, why }
    }).collect();
    if !takes.iter().all(|t| t.at.is_finite() && t.turn.is_finite()) { return Err(Error::other("the camera found no place")) }
    Ok(Shot { takes, moving, hidden: hidden / count, inside: inside as f32 / count, lips, notes })
}
