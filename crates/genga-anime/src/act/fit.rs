//! A drawing read backwards: which pose, which place and which camera put a character's eyes, hands and feet
//! where they are in a picture.
//!
//! The answer is a pose in the notation of [`Posture`], so that it can be used, written down and changed like
//! any other. What the picture does not tell comes from the most fitting pose of the library.

use super::*;
use crate::motion::*;
use rayon::prelude::*;
use std::{collections::HashMap, f32::consts::TAU};

/// A place of the body that can be seen in a drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// on the skin of the head
    Skin(&'static str),
    Eye(usize),
    Neck,
    Shoulder(usize), Elbow(usize), Wrist(usize), Palm(usize),
    /// side, finger 0 = thumb .. 4 = little
    Tip(usize, usize),
    Hip(usize), Knee(usize), Ankle(usize), Heel(usize), Toe(usize),
}
/// All of them with the names we give them.
pub fn places() -> Vec<(String, Place)> {
    let mut v: Vec<(String, Place)> = ["nose", "mouth", "chin", "forehead", "crown"].map(|n| (n.into(), Place::Skin(n))).into();
    v.push(("neck".into(), Place::Neck));
    for (s, l) in [(LEFT, "L"), (RIGHT, "R")] {
        v.push((format!("eye{l}"), Place::Eye(s)));
        v.push((format!("ear{l}"), Place::Skin(["earL", "earR"][s])));
        for (n, p) in [("shoulder", Place::Shoulder(s)), ("elbow", Place::Elbow(s)), ("wrist", Place::Wrist(s)), ("palm", Place::Palm(s)), ("hip", Place::Hip(s)), ("knee", Place::Knee(s)), ("ankle", Place::Ankle(s)), ("heel", Place::Heel(s)), ("toe", Place::Toe(s))] { v.push((format!("{n}{l}"), p)); }
        for (i, n) in ["thumb", "index", "middle", "ring", "little"].into_iter().enumerate() { v.push((format!("{n}{l}"), Place::Tip(s, i))); }
    }
    v
}
/// The place that a word means: "wristL", "left_wrist", "L wrist", "leftHand" ...
pub fn place(word: &str) -> Result<(String, Place)> {
    let w: String = word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let all = places();
    let base = |b: &str| -> Option<String> {
        let b = match b {
            "hand" => "palm",
            "fingertip" | "finger" | "tip" | "fingers" | "middlefinger" => "middle",
            "thumbtip" => "thumb", "indexfinger" | "indextip" | "pointer" => "index", "ringfinger" => "ring", "pinky" | "littlefinger" => "little",
            "foot" => "ankle", "toes" | "footindex" | "toetip" => "toe", "head" | "headtop" | "top" | "topofhead" => "crown", "throat" => "neck",
            b => b,
        };
        all.iter().any(|(n, _)| n.trim_end_matches(['L', 'R']) == b).then(|| b.to_string())
    };
    let find = |n: String| all.iter().find(|x| x.0 == n).cloned();
    if let Some(p) = base(&w).and_then(&find) { return Ok(p) }
    for (long, l) in [("left", "L"), ("right", "R"), ("l", "L"), ("r", "R")] {
        for rest in [w.strip_prefix(long), w.strip_suffix(long)].into_iter().flatten() {
            if let Some(p) = base(rest).and_then(|b| find(format!("{b}{l}"))) { return Ok(p) }
        }
    }
    if let Some(b) = base(&w) { return Err(Error::invalid(format!("\"{word}\": which side? \"{b}L\" is the character's own left, \"{b}R\" the right"))) }
    Err(Error::not_found("place of the body", word, all.iter().map(|x| &*x.0)))
}
/// What a word in `hidden` stands for: one place, or a part of the body.
pub fn part(word: &str) -> Result<Vec<String>> {
    let w: String = word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let group = |b: &str| -> Option<&[&str]> { Some(match b { "arm" | "arms" => &["elbow", "wrist", "palm"], "hand" | "hands" => &["wrist", "palm"], "leg" | "legs" => &["knee", "ankle"], "foot" | "feet" => &["ankle", "toe"], "eyes" => &["eye"], _ => return None }) };
    if w == "face" { return Ok(["eyeL", "eyeR", "nose", "mouth"].map(String::from).to_vec()) }
    let (sides, base): (&[&str], &str) = match w.strip_prefix("left").or(w.strip_suffix("left")) { Some(b) => (&["L"], b), None => match w.strip_prefix("right").or(w.strip_suffix("right")) { Some(b) => (&["R"], b), None => (&["L", "R"], &w) } };
    if let Some(g) = group(base) { return Ok(g.iter().flat_map(|n| sides.iter().map(move |s| format!("{n}{s}"))).collect()) }
    for (l, s) in [("l", "L"), ("r", "R")] { if let Some(g) = w.strip_suffix(l).or(w.strip_prefix(l)).and_then(group) { return Ok(g.iter().map(|n| format!("{n}{s}")).collect()) } }
    if sides.len() == 2 && let Ok(v) = sides.iter().map(|s| Ok(place(&format!("{base}{s}"))?.0)).collect::<Result<Vec<_>>>() { return Ok(v) }
    Ok(vec![place(word)?.0])
}

// ------------------------------------------------------------------------------ a pose as numbers

/// All angles of a pose, as the notation has them: hips 3, spine 3, head 3, shoulders 2x2, arms 2x5, wrists 2x3,
/// legs 2x4, ankles 2, hands 2x6 (curl of thumb to little finger in %, spread in degrees).
pub type Angles = [f32; COUNT];
pub const COUNT: usize = 51;
const HIPS: usize = 0;
const SPINE: usize = 3;
const HEAD: usize = 6;
const SHOULDER: usize = 9;
const ARM: usize = 13;
const WRIST: usize = 23;
const LEG: usize = 29;
const ANKLE: usize = 37;
const HAND: usize = 39;

/// lowest, highest: no fit goes beyond, what the library does lies within
const LIMITS: [(usize, &str, [f32; 2]); 21] = [
    (SPINE, "the spine bends", [-50.0, 60.0]), (SPINE + 1, "the spine leans", [-32.0, 32.0]), (SPINE + 2, "the spine turns", [-42.0, 42.0]),
    (HEAD, "the head nods", [-52.0, 45.0]), (HEAD + 1, "the head tilts", [-32.0, 32.0]), (HEAD + 2, "the head turns", [-72.0, 72.0]),
    (SHOULDER, "the shoulder rises", [-10.0, 28.0]), (SHOULDER + 1, "the shoulder goes forward", [-16.0, 26.0]),
    (ARM + 3, "the elbow bends", [0.0, 155.0]), (ARM + 4, "the forearm turns", [-90.0, 95.0]),
    (WRIST, "the wrist bends", [-80.0, 80.0]), (WRIST + 1, "the wrist goes sideways", [-42.0, 42.0]), (WRIST + 2, "the wrist turns", [-35.0, 35.0]),
    (LEG + 3, "the knee bends", [0.0, 155.0]),
    (ANKLE, "the foot bends", [-68.0, 32.0]),
    (HAND, "the thumb bends", [-40.0, 100.0]), (HAND + 1, "the index finger bends", [-8.0, 105.0]), (HAND + 2, "the middle finger bends", [-8.0, 105.0]), (HAND + 3, "the ring finger bends", [-8.0, 105.0]), (HAND + 4, "the little finger bends", [-8.0, 105.0]), (HAND + 5, "the fingers spread", [0.0, 26.0]),
];
/// Where the numbers of one side start, and how many there are.
const SIDES: [(usize, usize); 6] = [(SHOULDER, 2), (ARM, 5), (WRIST, 3), (LEG, 4), (ANKLE, 1), (HAND, 6)];
fn limit(i: usize) -> Option<(&'static str, [f32; 2])> {
    let i = SIDES.iter().find(|(a, n)| (a + n..a + 2 * n).contains(&i)).map_or(i, |x| i - x.1);
    LIMITS.iter().find(|l| l.0 == i).map(|l| (l.1, l.2))
}
fn clamp(f: &Figure, a: &mut Angles) {
    for (i, x) in a.iter_mut().enumerate() { if let Some((_, [lo, hi])) = limit(i) { *x = x.clamp(lo, hi) } }
    for t in &TURNS[1..] {
        let (d, twist) = limb(f, a, *t);
        let (e, back) = bounds(*t, d, twist);
        if e.iter().any(|x| x.1 > 0.0) { set_limb(f, a, *t, back.0, back.1) }
    }
}
/// An upper arm or thigh against its trunk, without the poles that angles have: where it points
/// (outwards, to the front, up), and how far it is turned around itself, degrees.
fn limb(f: &Figure, a: &Angles, i: usize) -> (Vec3, f32) {
    let (bone, side) = bone_of(f, i);
    let q = hang(f, bone) * turn_at(f, a, i) * hang0(f, bone).inverse();
    let d = q * Vec3::NEG_Z;
    let t = Quat::from_rotation_arc(Vec3::NEG_Z, d).inverse() * q;
    let twist = near_angle(-2.0 * t.z.atan2(t.w), 0.0).to_degrees() * -sign(side);
    (vec3(d.x * sign(side), -d.y, d.z), twist)
}
fn set_limb(f: &Figure, a: &mut Angles, i: usize, d: Vec3, twist: f32) {
    let (bone, side) = bone_of(f, i);
    let d = vec3(d.x * sign(side), -d.y, d.z).normalize_or(Vec3::NEG_Z);
    let q = Quat::from_rotation_arc(Vec3::NEG_Z, d) * Quat::from_rotation_z(twist.to_radians() * sign(side));
    set_turn(f, a, i, (hang(f, bone).inverse() * q * hang0(f, bone)).normalize());
}
fn bone_of(f: &Figure, i: usize) -> (usize, usize) {
    if i < WRIST { let s = (i - ARM) / 5; (f.bones.arm[s][0], s) } else { let s = (i - LEG) / 4; (f.bones.leg[s][0], s) }
}
/// The rotation channel -> the character's axes, with the parent at rest.
fn hang(f: &Figure, bone: usize) -> Quat {
    f.rest[bone].turn
}
/// The same for the limb that hangs straight down.
fn hang0(f: &Figure, bone: usize) -> Quat {
    (f.rest[bone].turn * f.body.turn(bone, [0.0; 3])).normalize()
}
/// By how much each limit is passed (what, how far in units of about 3 degrees), and the nearest place within.
fn bounds(i: usize, d: Vec3, twist: f32) -> ([(&'static str, f32); 4], (Vec3, f32)) {
    let arm = i < WRIST;
    let part = |x: f32, a: f32, b: f32| ((x - a) / (b - a)).clamp(0.0, 1.0);
    // an arm that points behind: far when it hangs, little when it is high or crosses the back
    let (behind, across) = if arm { (0.85 - 0.5 * part(d.z, -0.4, 0.3) - 0.25 * part(-d.x, 0.0, 0.4), 0.3 + 0.55 * part(d.y, -0.1, 0.35)) } else { (0.62, 0.45) };
    let [lo, hi] = if arm { [-105.0, 115.0 + 50.0 * part(d.z, 0.0, 0.4)] } else { [-50.0, 65.0] };
    let high = if arm { 1.0 } else { 0.72 };
    let over = |x: f32, m: f32| (x - m).max(0.0) / 0.05;
    let e = if arm { [("the arm goes back", over(-d.y, behind)), ("the arm goes across the body", over(-d.x, across)), ("the arm turns", (lo - twist).max(twist - hi).max(0.0) / 3.0), ("", 0.0)] } else { [("the leg goes back", over(-d.y, behind)), ("the leg goes across", over(-d.x, across)), ("the leg turns", (lo - twist).max(twist - hi).max(0.0) / 3.0), ("the knee goes up", over(d.z, high))] };
    (e, (vec3(d.x.max(-across), d.y.max(-behind), d.z.min(high)).normalize_or(d), twist.clamp(lo, hi)))
}

/// The notation.
fn posture(a: &Angles, air: Option<f32>) -> Posture {
    let get = |i: usize| a[i];
    let three = |i: usize| [get(i), get(i + 1), get(i + 2)];
    let hand = |s: usize| (0..6).map(|k| format!("{:.0}", get(HAND + 6 * s + k))).collect::<Vec<_>>().join(",");
    Posture {
        hips: Some(three(HIPS)), spine: Some(three(SPINE)), head: Some(three(HEAD)),
        shoulder: [0, 1].map(|s| Some([get(SHOULDER + 2 * s), get(SHOULDER + 2 * s + 1)])),
        arm: [0, 1].map(|s| Some(Arm::Angles([0, 1, 2, 3, 4].map(|k| get(ARM + 5 * s + k))))),
        wrist: [0, 1].map(|s| Some(three(WRIST + 3 * s))),
        leg: [0, 1].map(|s| Some(Leg::Angles([0, 1, 2, 3].map(|k| get(LEG + 4 * s + k))))),
        ankle: [0, 1].map(|s| Some(get(ANKLE + s))),
        hand: [0, 1].map(|s| Some(hand(s))),
        shift: air.map(|z| [0.0, 0.0, z]),
        air: air.is_some(), go: None, tip: None,
    }
}
/// The angles of a stance, as far as the notation can say it.
pub fn read_angles(f: &Figure, s: &Stance) -> Angles {
    let b = &f.bones;
    let mut a = [0.0; COUNT];
    let of = |i: usize| f.body.angles(i, s.turn[i]);
    let sum = |v: &[usize]| v.iter().map(|i| Vec3::from(of(*i))).sum::<Vec3>().to_array();
    a[HIPS..HIPS + 3].copy_from_slice(&of(b.hips));
    a[SPINE..SPINE + 3].copy_from_slice(&sum(&b.spine));
    a[HEAD..HEAD + 3].copy_from_slice(&sum(&b.head));
    let j = f.joints(s);
    for side in 0..2 {
        if let Some(sh) = b.shoulder[side] { a[SHOULDER + 2 * side..][..2].copy_from_slice(&of(sh)[..2]) }
        let ([u, l, h], [t, k, foot]) = (b.arm[side], b.leg[side]);
        let (up, low) = (of(u), of(l));
        a[ARM + 5 * side..][..5].copy_from_slice(&[up[0], up[1], up[2], low[0], low[2]]);
        a[WRIST + 3 * side..][..3].copy_from_slice(&of(h));
        let [out, fwd, twist] = of(t);
        a[LEG + 4 * side..][..4].copy_from_slice(&[fwd, out, twist, of(k)[0]]);
        let q = f.turned(&j, k).inverse() * f.turned(&j, foot);
        a[ANKLE + side] = near_angle(-2.0 * q.x.atan2(q.w), 0.0).to_degrees();
        for i in 0..5 {
            let v: Vec<f32> = b.fingers[side].iter().filter(|x| x.1 == i).map(|x| of(x.0)[0]).collect();
            a[HAND + 6 * side + i] = curl_of(i, &v);
        }
        a[HAND + 6 * side + 5] = b.fingers[side].iter().find(|x| x.1 == 1 && x.2 == 0).map_or(0.0, |x| of(x.0)[1] / 0.8);
    }
    a
}

// ------------------------------------------------------------------------------ what is looked for

/// How a point of the world gets into the picture: shares of its width from the middle, y up; and metres ahead.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub at: Vec3,
    /// looks along -Z, Y up
    pub turn: Quat,
    /// distance of a picture that is 1 wide
    pub long: f32,
    /// the middle of a shifted camera
    pub off: Vec2,
}
impl Eye {
    fn see(&self, p: Vec3) -> Vec3 {
        let q = self.turn.inverse() * (p - self.at);
        let z = -q.z;
        if z < 0.02 { return vec3(q.x * 50.0 + 3.0, q.y * 50.0 + 3.0, z) }
        vec3(self.long * q.x / z + self.off.x, self.long * q.y / z + self.off.y, z)
    }
}
#[derive(Clone, Debug)]
pub struct Mark {
    pub name: String,
    pub place: Place,
    /// shares of the picture width from its middle, y up
    pub at: Vec2,
}
/// What is known about one person.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub marks: Vec<Mark>,
    pub hidden: Vec<Place>,
    /// poses to begin with, nearest first; empty = all
    pub like: Vec<String>,
    /// where the front of the body looks in the picture: x right, y towards the viewer
    pub facing: Option<Vec2>,
    pub air: bool,
    /// hand shapes that are known: left, right
    pub hands: [Option<String>; 2],
}
/// Where somebody is, and how.
#[derive(Clone, Debug)]
pub struct Someone {
    pub at: Vec3,
    pub yaw: f32,
    /// height of the hips above the standing ones in leg lengths; only without ground
    pub up: Option<f32>,
    pub angles: Angles,
    /// how the drawn person is built against this character: head, trunk, shoulders, arms, legs, everything, how
    /// high the face is, left hand, right hand; logarithms
    pub build: Build,
    /// the pose of the library it began with
    pub from: String,
}
pub type Build = [f32; 9];
impl Someone {
    pub fn posture(&self) -> Posture {
        posture(&self.angles, self.up)
    }
    /// In the notation, rounded.
    pub fn text(&self) -> String {
        let a = &self.angles;
        let n = |x: f32| { let r = (x * 10.0).round() / 10.0; if r == 0.0 { "0".to_string() } else { format!("{r}") } };
        let list = |i: usize, k: usize| { let mut v: Vec<String> = a[i..i + k].iter().map(|x| n(*x)).collect(); while v.len() > 1 && v.last().is_some_and(|x| x == "0") { v.pop(); } v.join(",") };
        let mut w = vec![];
        if let Some(z) = self.up { w.push(format!("air mv:0,0,{}", (z * 1000.0).round() / 1000.0)) }
        w.push(format!("hi:{} sp:{} hd:{}", list(HIPS, 3), list(SPINE, 3), list(HEAD, 3)));
        for (s, l) in [(RIGHT, "r"), (LEFT, "l")] {
            w.push(format!("{l}a:{} {l}w:{} {l}s:{} {l}h:{}", list(ARM + 5 * s, 5), list(WRIST + 3 * s, 3), list(SHOULDER + 2 * s, 2), (0..6).map(|k| format!("{:.0}", a[HAND + 6 * s + k])).collect::<Vec<_>>().join(",")));
        }
        for (s, l) in [(RIGHT, "r"), (LEFT, "l")] { w.push(format!("{l}l:{} {l}t:{}", list(LEG + 4 * s, 4), n(a[ANKLE + s]))) }
        w.join(" ").replace("-0,", "0,")
    }
}
/// One person of the picture with everything needed to look at them.
#[derive(Clone)]
pub struct Sitter<'a> {
    pub figure: &'a Figure,
    pub seen: Seen,
    /// standing, where they are now
    pub home: Stance,
    /// may stand elsewhere and face another way
    pub free: bool,
    /// may use the cheats of the character: wider shoulders, a larger head or hand
    pub cheat: bool,
    /// which of them it needs, 0..1
    pub cheats: Vec<(&'static str, f32)>,
    eyes: [Vec3; 2],
}
impl<'a> Sitter<'a> {
    pub fn new(figure: &'a Figure, seen: Seen, home: Stance, free: bool) -> Sitter<'a> {
        let f = figure;
        let eyes = ["eyeL", "eyeR"].map(|n| f.marks.get(n).map_or(f.rest[*f.bones.head.last().unwrap()].at, |m| m.1));
        Sitter { figure, seen, home, free, eyes, cheat: true, cheats: vec![] }
    }
    /// With or without the cheats of the character.
    pub fn cheating(mut self, cheat: bool) -> Self { self.cheat = cheat; self }
    /// An expression that moves this bone: how far, in own axes, and the factor of its size.
    fn trick(&self, name: &str, bone: usize) -> Option<(Vec3, f32)> {
        let f = self.figure;
        let b = f.armature.expressions.get(name)?.bones.iter().find(|b| b.bone == f.bone_name(bone))?;
        // from the armature's axes to the character's
        let own = f.rest[bone].turn * f.armature.bones[bone].rest_rotation().inverse();
        Some((own * b.location, b.scale))
    }
    /// The cheats that these marks can tell something about, and how much of them makes this character as large as the drawn person of `x`.
    fn need(&self, x: &Someone) -> Vec<(&'static str, f32)> {
        let (f, b) = (self.figure, &self.figure.bones);
        let k = x.build.map(f32::exp);
        let has = |p: Place| self.seen.marks.iter().find(|m| m.place == p);
        let mut out = vec![];
        if has(Place::Shoulder(LEFT)).is_some() && has(Place::Shoulder(RIGHT)).is_some() && let Some((way, _)) = b.shoulder[LEFT].and_then(|s| self.trick("wideShoulders", s)) {
            out.push(("wideShoulders", (k[2] - 1.0) * f.rest[b.arm[LEFT][0]].at.x.abs() / way.length().max(1e-4)));
        }
        if let Some((_, s)) = self.trick("bigHead", self.head()).filter(|t| t.1 > 1.05) { out.push(("bigHead", (k[0] - 1.0) / (s - 1.0))) }
        for (side, name) in [(LEFT, "bigLeftHand"), (RIGHT, "bigRightHand")] {
            if has(Place::Wrist(side)).is_none() || !(0..5).any(|i| has(Place::Tip(side, i)).is_some()) { continue }
            if let Some((_, s)) = self.trick(name, b.arm[side][2]).filter(|t| t.1 > 1.05) { out.push((name, (k[3] * k[7 + side] - 1.0) / (s - 1.0))) }
        }
        out.into_iter().map(|(n, v)| (n, ((v * 20.0).round() / 20.0).clamp(0.0, 1.0))).collect()
    }
    /// The joints as they are shown with the cheats, and how much larger what each bone carries is.
    fn shown(&self, j: &[Joint]) -> (Vec<Joint>, Vec<f32>) {
        let f = self.figure;
        let (mut out, mut size) = (j.to_vec(), vec![1.0; j.len()]);
        if self.cheats.is_empty() { return (out, size) }
        for &i in f.order() {
            let Some(p) = f.parent(i) else { continue };
            (out[i].at, size[i]) = (out[p].at + (j[i].at - j[p].at) * size[p], size[p]);
            for (n, v) in &self.cheats {
                if let Some((way, s)) = self.trick(n, i) {
                    out[i].at += f.turned(j, p) * way * *v * size[p];
                    size[i] *= 1.0 + (s - 1.0) * v;
                }
            }
        }
        (out, size)
    }
    /// The bone that a mark grows with.
    fn carrier(&self, p: Place) -> Option<usize> {
        let (f, b) = (self.figure, &self.figure.bones);
        match p {
            Place::Skin(_) | Place::Eye(_) => Some(self.head()),
            Place::Palm(s) => f.marks.get(["palmL", "palmR"][s]).map(|m| m.0),
            Place::Tip(s, i) => b.fingers[s].iter().filter(|x| x.1 == i).max_by_key(|x| x.2).map(|x| x.0),
            _ => None,
        }
    }
    fn head(&self) -> usize { *self.figure.bones.head.last().unwrap() }
    /// The joints of a person who is built in another way and stands like that.
    fn built(&self, j: &[Joint], k: &Build) -> Vec<Joint> {
        let (f, b) = (self.figure, &self.figure.bones);
        let [head, trunk, wide, arm, leg, all, _, hands @ ..] = k.map(f32::exp);
        let mut out = j.to_vec();
        for &i in f.order() {
            let Some(p) = f.parent(i) else { continue };
            let d = j[i].at - j[p].at;
            let within = |v: &[usize]| v.contains(&i);
            let s = if within(&b.spine) || b.head.first() == Some(&i) { trunk }
                else if (0..2).any(|s| b.shoulder[s] == Some(i) || b.arm[s][0] == i) { wide }
                else if (0..2).any(|s| b.leg[s][0] == i) { trunk }
                else if let Some(s) = (0..2).find(|s| i != b.arm[*s][2] && f.below(i, b.arm[*s][2])) { arm * hands[s] }
                else if (0..2).any(|s| f.below(i, b.arm[s][0])) { arm }
                else if (0..2).any(|s| f.below(i, b.leg[s][0])) { leg }
                else { head };
            out[i].at = out[p].at + d * s * all;
        }
        // the feet stay where they are
        let low = |j: &[Joint]| j[b.leg[0][2]].at.z.min(j[b.leg[1][2]].at.z);
        let up = low(j) - low(&out);
        for o in &mut out { o.at.z += up }
        out
    }
    /// Own axes.
    fn find(&self, j: &[Joint], p: Place) -> Vec3 {
        let (f, b) = (self.figure, &self.figure.bones);
        let sole = |s: usize, p: Vec3| { let a = b.leg[s][2]; j[a].at + f.turned(j, a) * p };
        match p {
            Place::Skin(n) => f.mark(j, n).unwrap_or(j[self.head()].at),
            Place::Eye(s) => f.carry(j, self.head(), self.eyes[s]),
            Place::Neck => (j[b.arm[0][0]].at + j[b.arm[1][0]].at) / 2.0 + f.turned(j, *b.spine.last().unwrap_or(&b.hips)) * vec3(0.0, 0.0, 0.05 * f.size.head),
            Place::Shoulder(s) => j[b.arm[s][0]].at,
            Place::Elbow(s) => j[b.arm[s][1]].at,
            Place::Wrist(s) => j[b.arm[s][2]].at,
            Place::Palm(s) => f.mark(j, ["palmL", "palmR"][s]).unwrap_or(j[b.arm[s][2]].at),
            Place::Tip(s, i) => {
                let own: Vec<usize> = (0..3).filter_map(|k| b.fingers[s].iter().find(|x| x.1 == i && x.2 == k).map(|x| x.0)).collect();
                match own[..] {
                    [.., before, tip] => f.carry(j, tip, f.rest[tip].at + (f.rest[tip].at - f.rest[before].at).normalize_or_zero() * f.armature.bones[tip].length()),
                    _ => f.mark(j, ["fingerL", "fingerR"][s]).unwrap_or(j[b.arm[s][2]].at),
                }
            }
            Place::Hip(s) => j[b.leg[s][0]].at,
            Place::Knee(s) => j[b.leg[s][1]].at,
            Place::Ankle(s) => j[b.leg[s][2]].at,
            Place::Heel(s) => sole(s, f.sole[s].heel),
            Place::Toe(s) => sole(s, f.sole[s].toe),
        }
    }
    pub fn stance(&self, x: &Someone) -> Stance {
        let s = strike(self.figure, &self.home, &x.posture()).expect("angles are always a pose");
        Stance { at: x.at, yaw: x.yaw, ..s }
    }
    /// Where a mark is in the picture: as [`Eye::see`].
    pub fn seen_at(&self, eye: &Eye, s: &Stance, p: Place) -> Vec3 {
        let (j, size) = self.shown(&self.figure.joints(s));
        let q = self.find(&j, p);
        eye.see(s.place(self.figure.scale).transform_point3(self.carrier(p).map_or(q, |b| j[b].at + (q - j[b].at) * size[b])))
    }
}

/// A camera and the people in front of it.
#[derive(Clone, Debug)]
pub struct Guess {
    pub eye: Eye,
    pub folk: Vec<Someone>,
    pub cost: f32,
}

// ------------------------------------------------------------------------------ how well it fits

/// What may change, one number each.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dof {
    EyeAt(usize), EyeTurn(usize), Long,
    At(usize, usize), Yaw(usize), Up(usize),
    /// person, which proportion
    Build(usize, usize),
    /// person, number in [`Angles`]
    Num(usize, usize),
    /// person, first of three angles that are one turn, axis
    Turn(usize, usize, usize),
}
struct Fit<'a> {
    folk: &'a [Sitter<'a>],
    /// width over height of the picture
    wide: f32,
    dofs: Vec<Dof>,
    from: Guess,
    /// the turns of `from`, by first angle
    base: Vec<[Quat; 5]>,
    /// how large one unit of error is in the picture, for every person
    unit: Vec<f32>,
    camera: bool,
    /// how far up the camera is expected to look
    tilt: Option<f32>,
    /// the drawn person may be built in another way
    build: bool,
    /// how much more than usual everything keeps to the beginning
    firm: f32,
}
const TURNS: [usize; 5] = [HIPS, ARM, ARM + 5, LEG, LEG + 4];
/// The rotation channel of a part whose three angles are one turn.
fn turn_at(f: &Figure, a: &Angles, i: usize) -> Quat {
    let b = &f.bones;
    match i {
        HIPS => f.body.turn(b.hips, [a[0], a[1], a[2]]),
        _ if i < WRIST => { let s = (i - ARM) / 5; f.body.turn(b.arm[s][0], [a[i], a[i + 1], a[i + 2]]) }
        _ => { let s = (i - LEG) / 4; f.body.turn(b.leg[s][0], [a[i + 1], a[i], a[i + 2]]) }
    }
}
fn set_turn(f: &Figure, a: &mut Angles, i: usize, q: Quat) {
    let b = &f.bones;
    match i {
        HIPS => a[..3].copy_from_slice(&f.body.angles(b.hips, q)),
        _ if i < WRIST => { let s = (i - ARM) / 5; a[i..i + 3].copy_from_slice(&f.body.angles(b.arm[s][0], q)) }
        _ => { let s = (i - LEG) / 4; let [out, fwd, twist] = f.body.angles(b.leg[s][0], q); a[i..i + 3].copy_from_slice(&[fwd, out, twist]) }
    }
}
/// How far a part easily goes from the pose it began with, degrees.
fn ease(i: usize) -> f32 {
    match i {
        HIPS..=2 => 13.0,
        3 | 4 => 11.0, 5 => 14.0,
        6 => 15.0, 7 => 12.0, 8 => 18.0,
        _ if i < ARM => 7.0,
        _ if i < WRIST => if (i - ARM) % 5 < 3 { 25.0 } else { 30.0 },
        _ if i < LEG => [24.0, 10.0, 2.0][(i - WRIST) % 3],
        _ if i < ANKLE => if (i - LEG) % 4 < 3 { 24.0 } else { 28.0 },
        _ if i < HAND => 20.0,
        _ => if (i - HAND) % 6 == 5 { 7.0 } else { 26.0 },
    }
}
/// Far away counts little more than away: one wrong mark must not spoil the others.
fn soft(e: Vec2) -> Vec2 {
    const C: f32 = 5.0;
    let l = e.length();
    if l < 1e-6 { e } else { e * (C * (1.0 + (l / C).powi(2)).ln().sqrt() / l) }
}
fn worth(p: Place) -> f32 {
    match p { Place::Eye(_) => 1.5, Place::Skin("chin" | "nose") => 1.1, Place::Skin("crown" | "forehead") => 0.5, Place::Skin(_) => 0.8, Place::Neck => 0.6, Place::Tip(..) => 0.8, Place::Palm(_) => 0.9, Place::Heel(_) | Place::Toe(_) => 0.7, _ => 1.0 }
}

impl Fit<'_> {
    fn person(&self, g: &Guess, i: usize, out: &mut Vec<f32>) {
        let (w, x) = (&self.folk[i], &g.folk[i]);
        let (f, b) = (w.figure, &w.figure.bones);
        let s = w.stance(x);
        let j = f.joints(&s);
        let m = s.place(f.scale);
        let u = self.unit[i];
        let (drawn, size) = if self.build { (w.built(&j, &x.build), vec![1.0; j.len()]) } else { w.shown(&j) };
        let head = f.turned(&j, w.head());
        let grow = (x.build[0] + x.build[5]).exp();
        // of the drawn face its shape always counts, its size only while the whole person is the drawn one
        let (tall, whole) = (x.build[6].exp(), if self.build { grow } else { 1.0 });
        let eyes = w.eyes.map(|e| (head.inverse() * (f.carry(&j, w.head(), e) - j[w.head()].at)).z).iter().sum::<f32>() / 2.0;
        let limb_of = |p: Place| match p { Place::Elbow(s) => Some(Place::Shoulder(s)), Place::Wrist(s) => Some(Place::Elbow(s)), Place::Knee(s) => Some(Place::Hip(s)), Place::Ankle(s) => Some(Place::Knee(s)), _ => None };
        let touches = |p: Place| matches!(p, Place::Elbow(s) | Place::Wrist(s) if w.seen.marks.iter().any(|m| matches!(m.place, Place::Palm(x) | Place::Tip(x, _) if x == s)));
        let mut at = Vec::with_capacity(w.seen.marks.len());
        for k in &w.seen.marks {
            let mut q = w.find(&drawn, k.place);
            if let Some(b) = w.carrier(k.place) { q = drawn[b].at + (q - drawn[b].at) * size[b] }
            if matches!(k.place, Place::Eye(_) | Place::Skin(_)) {
                // a drawn face is longer or shorter from the eyes on
                let h = drawn[w.head()].at;
                let v = head.inverse() * (q - h);
                q = h + head * v.with_z(eyes + (v.z - eyes) * tall) * whole;
            }
            let p = g.eye.see(m.transform_point3(q));
            // nothing that is drawn touches the lens or lies behind it
            out.push(((NEAREST * f.scale - p.z) / 0.01).clamp(0.0, 20.0));
            let p = p.truncate();
            at.push(p);
            let mut e = (p - k.at) / u;
            // arms that are longer than the drawn ones do not come towards the viewer to look shorter
            if !self.build && !touches(k.place) && let Some(from) = limb_of(k.place) {
                let d = (p - g.eye.see(m.transform_point3(w.find(&drawn, from))).truncate()).normalize_or_zero();
                e -= d * e.dot(d) * 0.65;
            }
            let e = soft(e) * worth(k.place);
            out.extend([e.x, e.y]);
        }
        // a small face is far away, a large one near: more telling than where it is
        let of = |p: Place| w.seen.marks.iter().position(|k| k.place == p);
        let face = [(Place::Eye(LEFT), Place::Eye(RIGHT)), (Place::Eye(LEFT), Place::Skin("chin")), (Place::Eye(RIGHT), Place::Skin("chin")), (Place::Skin("crown"), Place::Skin("chin"))].map(|(p, q)| Some((of(p)?, of(q)?)));
        let large = face.iter().flatten().map(|(p, q)| w.seen.marks[*p].at.distance(w.seen.marks[*q].at)).fold(0.0, f32::max).max(1e-4);
        let own = if self.build { 1.0 } else { size[w.head()] / grow };
        out.extend(face.map(|x| x.map_or(0.0, |(p, q)| ((at[p].distance(at[q]) - own * w.seen.marks[p].at.distance(w.seen.marks[q].at)) / (0.14 * large)).clamp(-6.0, 6.0))));
        // a face that is seen looks here, one that is not looks away
        let to_eye = |p: Vec3| (m.inverse().transform_point3(g.eye.at) - p).normalize_or_zero();
        let open = [0, 1].map(|side| (head * (Quat::from_rotation_z(sign(side) * 0.6) * Vec3::NEG_Y)).dot(to_eye(f.carry(&j, w.head(), w.eyes[side]))));
        let marked = [0, 1].map(|side| w.seen.marks.iter().any(|m| m.place == Place::Eye(side)));
        for side in 0..2 {
            let away = (0.12 - open[side]).max(0.0) * 14.0;
            out.push(if marked[side] {
                // in a profile the far eye is often drawn although it looks away
                if marked[1 - side] && open[1 - side] > open[side] { away / (1.0 + away / 4.0) } else { away }
            } else if w.seen.hidden.contains(&Place::Eye(side)) { (open[side] - 0.05).max(0.0) * 9.0 } else { 0.0 });
        }
        // which way the body stands, when it was said
        if let Some(d) = w.seen.facing {
            let chest = f.turned(&j, *b.spine.last().unwrap_or(&b.hips));
            let n = g.eye.turn.inverse() * (m.transform_vector3(chest * Vec3::NEG_Y)).normalize_or_zero();
            let have = vec2(n.x, n.z).normalize_or_zero();
            out.push((0.85 - have.dot(d)).max(0.0) * 6.0);
        } else { out.push(0.0) }
        // faces look ahead rather than at the sky or the floor
        out.push(((head * Vec3::NEG_Y).z.clamp(-1.0, 1.0).asin().to_degrees() / 22.0 * 0.55).clamp(-1.5, 1.5));
        // who stands does not fall over: the weight is above the feet
        let feet = [0, 1].map(|s| j[b.leg[s][2]].at);
        let low = feet[0].z.min(feet[1].z);
        let long = f.rest[b.leg[0][0]].at.z - f.rest[b.leg[0][2]].at.z;
        let stands = if w.seen.air { 0.0 } else { ((j[b.hips].at.z - low) / long * 4.0 - 2.0).clamp(0.0, 1.0) };
        let weight = (j[b.hips].at * 0.5 + j[*b.spine.last().unwrap_or(&b.hips)].at * 0.35 + j[w.head()].at * 0.15).truncate();
        let ahead = [0, 1].map(|s| (feet[s] + f.turned(&j, b.leg[s][2]) * vec3(0.0, -0.035 * f.size.height, 0.0)).truncate());
        let (from, along) = (ahead[0], ahead[1] - ahead[0]);
        let on = from + along * ((weight - from).dot(along) / along.length_squared().max(1e-8)).clamp(0.0, 1.0);
        out.push((x.angles[HIPS + 1] / 14.0 * 0.55).clamp(-3.0, 3.0) * stands);
        out.push(((weight.distance(on) / f.size.height - 0.06) / 0.03).clamp(0.0, 6.0) * stands);
        // hands do not go through the body
        let trunk = |p: Vec3, r: f32| -> f32 {
            let mut deep = 0f32;
            let up = f.size.shoulders;
            let mut ball = |bone: usize, at: Vec3, size: Vec3| {
                let q = f.turned(&j, bone).inverse() * (p - f.carry(&j, bone, at));
                let e = q / (size + r);
                let l = e.length();
                if l < 1.0 { deep = deep.max((1.0 - l) * (size.min_element() + r)) }
            };
            let chest = *b.spine.last().unwrap_or(&b.hips);
            let mark = |n: &str| f.marks.get(n).map(|m| m.1);
            if let (Some(front), Some(back)) = (mark("chest"), mark("back")) {
                let thick = ((back.y - front.y) / 2.0).clamp(0.2 * up, 0.5 * up);
                ball(chest, vec3(front.x, front.y + thick, front.z), vec3(0.42 * up, thick, 0.62 * up));
                let hip = f.rest[b.hips].at;
                ball(b.hips, vec3(hip.x, front.y + thick, hip.z), vec3(0.45 * up, thick, 0.5 * up));
            }
            if let (Some(crown), Some(chin)) = (mark("crown"), mark("chin")) {
                let r = 0.42 * (crown.z - chin.z);
                ball(w.head(), vec3(crown.x, crown.y, (crown.z + chin.z) / 2.0), vec3(r, r, 1.1 * r));
            }
            deep
        };
        let cm = 0.0075 * f.size.height;
        for side in 0..2 {
            out.push(trunk(w.find(&j, Place::Palm(side)), 0.018 * f.size.height) / cm);
            out.push(trunk(j[b.arm[side][2]].at, 0.018 * f.size.height) / cm);
            out.push(trunk(w.find(&j, Place::Tip(side, 2)), 0.004 * f.size.height) / cm);
            // the elbow may touch, not enter
            out.push(trunk(j[b.arm[side][1]].at, 0.0) / cm);
        }
        // what is hidden is behind something or outside of the picture
        for p in &w.seen.hidden {
            if matches!(p, Place::Eye(_)) { continue }
            let q = m.transform_point3(w.find(&j, *p));
            let v = g.eye.see(q);
            let edge = [v.x + 0.5, 0.5 - v.x, v.y + 0.5 / self.wide, 0.5 / self.wide - v.y].into_iter().fold(f32::MAX, f32::min);
            // how far beside the trunk it is, seen from the camera
            let c = g.eye.see(m.transform_point3(j[*b.spine.last().unwrap_or(&b.hips)].at));
            let beside = ((v.truncate() - c.truncate()).length() / u - 6.0).max(0.0) * 0.15 + ((c.z - v.z) / (0.02 * f.size.height * f.scale)).max(0.0) * 0.4;
            out.push(if edge < 0.0 { 0.0 } else { beside.min(edge / u * 0.5).min(2.5) });
        }
    }
    fn natural(&self, g: &Guess, out: &mut Vec<f32>) {
        const PULL: f32 = 0.55;
        for d in &self.dofs {
            out.push(match *d {
                Dof::Num(i, k) => (g.folk[i].angles[k] - self.from.folk[i].angles[k]) / ease(k) * PULL * self.firm,
                Dof::Turn(i, k, a) => {
                    let n = TURNS.iter().position(|t| *t == k).unwrap();
                    let q = self.base[i][n].inverse() * turn_at(self.folk[i].figure, &g.folk[i].angles, k);
                    let q = if q.w < 0.0 { -q } else { q };
                    q.to_scaled_axis()[a].to_degrees() / ease(k) * PULL * self.firm
                }
                Dof::Long => (g.eye.long / usual(self.wide)).ln() / 0.2 * PULL,
                Dof::Build(i, k) => g.folk[i].build[k] / [0.28, 0.10, 0.14, 0.15, 0.13, 0.10, 0.35, 0.30, 0.30][k] * PULL,
                Dof::Up(i) => g.folk[i].up.map_or(0.0, |z| (z - self.from.folk[i].up.unwrap_or(0.0)) / 0.5 * PULL),
                _ => 0.0,
            });
        }
        for (w, x) in self.folk.iter().zip(&g.folk) {
            let f = w.figure;
            for s in 0..2 {
                let a = &x.angles;
                out.extend([a[WRIST + 3 * s] / 45.0, a[WRIST + 3 * s + 1] / 22.0, (a[ARM + 5 * s + 4] - 10.0) / 70.0].map(|v| v * 0.6));
            }
            // a body that is bent and twisted in itself needs a reason
            out.extend([x.angles[SPINE] / 30.0, x.angles[SPINE + 1] / 18.0, x.angles[SPINE + 2] / 25.0, x.angles[HEAD] / 30.0, x.angles[HEAD + 1] / 20.0, (x.angles[HEAD + 2] + x.angles[SPINE + 2]) / 45.0].map(|v| v * 0.5));
            for t in &TURNS[1..] {
                let (d, twist) = limb(f, &x.angles, *t);
                out.extend(bounds(*t, d, twist).0.map(|e| e.1.min(8.0)));
            }
        }
        if self.camera {
            // held upright, not far above or below
            let right = g.eye.turn * Vec3::X;
            let look = g.eye.turn * Vec3::NEG_Z;
            out.push(right.z.clamp(-1.0, 1.0).asin().to_degrees() / 5.0 * PULL);
            let up = look.z.clamp(-1.0, 1.0).asin();
            out.push((up - self.tilt.unwrap_or(0.0)).to_degrees() / if self.tilt.is_some() { 7.0 } else { 14.0 } * PULL);
            for (i, x) in g.folk.iter().enumerate() {
                let near = g.eye.at.distance(x.at + Vec3::Z * 0.7 * self.folk[i].figure.size.height * self.folk[i].figure.scale) / self.folk[i].figure.scale;
                out.push((0.45 - near).max(0.0) * 20.0);
            }
            out.push(((0.12 - (g.eye.at.z - g.folk[0].at.z)) * 60.0).max(0.0));
        }
    }
    fn all(&self, g: &Guess) -> Vec<f32> {
        let mut out = Vec::with_capacity(200);
        for i in 0..self.folk.len() { self.person(g, i, &mut out) }
        self.natural(g, &mut out);
        out
    }
    /// `from` moved by a step in every number.
    fn moved(&self, g: &Guess, d: &[f32]) -> Guess {
        let mut n = g.clone();
        let mut eye = Vec3::ZERO;
        let mut turns: HashMap<(usize, usize), Vec3> = HashMap::new();
        let far = (g.eye.at - g.folk[0].at).length().max(0.3);
        for (d, v) in self.dofs.iter().zip(d) {
            match *d {
                Dof::EyeAt(a) => n.eye.at[a] += v * far,
                Dof::EyeTurn(a) => eye[a] += v,
                Dof::Long => n.eye.long = (n.eye.long * v.exp()).clamp(0.3, 8.0),
                Dof::At(i, a) => n.folk[i].at[a] += v,
                Dof::Yaw(i) => n.folk[i].yaw += v,
                Dof::Build(i, k) => { let x = &mut n.folk[i].build[k]; *x = (*x + v).clamp(-0.45, 0.45) }
                Dof::Up(i) => { let z = n.folk[i].up.get_or_insert(0.0); *z = (*z + v).clamp(-0.2, 3.0) }
                Dof::Num(i, k) => { let x = &mut n.folk[i].angles[k]; *x += v.to_degrees(); if let Some((_, [lo, hi])) = limit(k) { *x = x.clamp(lo, hi) } }
                Dof::Turn(i, k, a) => turns.entry((i, k)).or_default()[a] += v,
            }
        }
        for (w, x) in self.folk.iter().zip(&mut n.folk) {
            for s in 0..2 {
                // fingers without a mark do as the others do
                let known = |i: usize| w.seen.marks.iter().any(|m| m.place == Place::Tip(s, i));
                let v: Vec<f32> = (1..5).filter(|i| known(*i)).map(|i| x.angles[HAND + 6 * s + i]).collect();
                if v.is_empty() || w.seen.hands[s].is_some() { continue }
                let mean = v.iter().sum::<f32>() / v.len() as f32;
                for i in (1..5).filter(|i| !known(*i)) { x.angles[HAND + 6 * s + i] = mean }
            }
        }
        if eye != Vec3::ZERO { n.eye.turn = (n.eye.turn * Quat::from_scaled_axis(eye)).normalize() }
        for ((i, k), v) in turns {
            if v == Vec3::ZERO { continue }
            let f = self.folk[i].figure;
            let q = turn_at(f, &g.folk[i].angles, k) * Quat::from_scaled_axis(v);
            set_turn(f, &mut n.folk[i].angles, k, q.normalize());
        }
        n
    }
    /// Levenberg-Marquardt from `g`; what is natural is measured from `self.from`.
    fn run(&self, mut g: Guess, rounds: usize) -> Guess {
        let n = self.dofs.len();
        let mut r = self.all(&g);
        let sum = |r: &[f32]| r.iter().map(|x| x * x).sum::<f32>();
        let mut cost = sum(&r);
        let mut damp = 1e-2f64;
        for _ in 0..rounds {
            const H: f32 = 0.004;
            let columns: Vec<Vec<f32>> = (0..n).map(|k| { let mut d = vec![0.0; n]; d[k] = H; self.all(&self.moved(&g, &d)).iter().zip(&r).map(|(a, b)| (a - b) / H).collect() }).collect();
            let mut a = vec![0f64; n * n];
            let mut b = vec![0f64; n];
            for i in 0..n {
                for k in 0..=i { let v = columns[i].iter().zip(&columns[k]).map(|(x, y)| *x as f64 * *y as f64).sum(); a[i * n + k] = v; a[k * n + i] = v; }
                b[i] = -columns[i].iter().zip(&r).map(|(x, y)| *x as f64 * *y as f64).sum::<f64>();
            }
            let mut better = false;
            for _ in 0..6 {
                let mut m = a.clone();
                for i in 0..n { m[i * n + i] += damp * (a[i * n + i] + 0.05) }
                if let Some(d) = solve(m, &b, n) {
                    let step: Vec<f32> = d.iter().map(|x| (*x as f32).clamp(-0.5, 0.5)).collect();
                    let t = self.moved(&g, &step);
                    let q = self.all(&t);
                    let c = sum(&q);
                    if c.is_finite() && c < cost {
                        better = cost - c > 1e-4 * cost.max(1e-3);
                        (g, r, cost, damp) = (t, q, c, (damp * 0.3).max(1e-7));
                        break;
                    }
                }
                damp *= 5.0;
            }
            if !better { break }
        }
        g.cost = cost;
        g
    }
}
/// The lens most drawings are seen through, about 40 mm.
fn usual(wide: f32) -> f32 {
    1.15 / wide.min(1.0)
}
/// A x = b for a symmetric positive A.
fn solve(mut a: Vec<f64>, b: &[f64], n: usize) -> Option<Vec<f64>> {
    for i in 0..n {
        for k in 0..=i {
            let mut v = a[i * n + k];
            for q in 0..k { v -= a[i * n + q] * a[k * n + q] }
            if i == k { if v <= 1e-14 { return None } a[i * n + i] = v.sqrt() } else { a[i * n + k] = v / a[k * n + k] }
        }
    }
    let mut x = b.to_vec();
    for i in 0..n { for k in 0..i { x[i] -= a[i * n + k] * x[k] } x[i] /= a[i * n + i] }
    for i in (0..n).rev() { for k in i + 1..n { x[i] -= a[k * n + i] * x[k] } x[i] /= a[i * n + i] }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

// ------------------------------------------------------------------------------ where to begin

/// A pose of the library, struck: its angles, and where its marks are (own axes).
struct Start { name: String, angles: Angles, up: Option<f32>, marks: Vec<Vec3>, hidden: Vec<Vec3>, front: Vec3, extra: f32 }

fn starts(w: &Sitter) -> Vec<Start> {
    let f = w.figure;
    let known = |n: &str| POSES.iter().any(|p| p.0 == n);
    let like: Vec<&String> = w.seen.like.iter().filter(|n| known(n)).collect();
    let calm = read_angles(f, &w.home);
    let mut out = vec![];
    for (name, _, text) in POSES {
        let place = like.iter().position(|n| n == name);
        if !like.is_empty() && place.is_none() { continue }
        let p: Posture = text.parse().expect("the library reads");
        let flies = p.air && !w.seen.air;
        for (mirror, q) in [(false, p.clone()), (true, p.mirrored())] {
            let Ok(s) = strike(f, &w.home, &q) else { continue };
            let mut angles = read_angles(f, &s);
            for side in 0..2 { if let Some(h) = &w.seen.hands[side] && let Some(v) = shape_numbers(h) { angles[HAND + 6 * side..][..6].copy_from_slice(&v) } }
            for side in 0..2 { if w.seen.hands[side].is_none() && like.is_empty() {
                let tips = w.seen.marks.iter().any(|m| matches!(m.place, Place::Tip(x, 1..) if x == side));
                angles[HAND + 6 * side..][..6].copy_from_slice(&shape_numbers(if tips { "open" } else { "relaxed" }).unwrap())
            } }
            quiet(w, &mut angles, &calm);
            clamp(f, &mut angles);
            let up = w.seen.air.then(|| q.shift.map_or(0.3, |m| m[2]).max(0.2));
            let x = Someone { at: Vec3::ZERO, yaw: 0.0, up, angles, build: [0.0; 9], from: name.to_string() };
            let j = f.joints(&w.stance(&x));
            let chest = *f.bones.spine.last().unwrap_or(&f.bones.hips);
            let plain = matches!(*name, "stand" | "relaxed");
            out.push(Start {
                name: if mirror { format!("{name}, mirrored") } else { name.to_string() }, angles, up,
                marks: w.seen.marks.iter().map(|m| w.find(&j, m.place)).collect(),
                hidden: w.seen.hidden.iter().map(|p| w.find(&j, *p)).collect(),
                front: f.turned(&j, chest) * Vec3::NEG_Y,
                // a runner of whom nobody said that they are in the air touches the ground
                extra: if plain || !like.is_empty() { 0.0 } else { 1.0 + unrest(w, &angles, &calm) + if flies { 1.0 } else { 0.0 } },
            });
        }
    }
    out
}

/// Which parts of the body the picture says something about: arms left and right, legs.
fn known(w: &Sitter) -> [bool; 3] {
    let any = |f: &dyn Fn(Place) -> bool| w.seen.marks.iter().any(|m| f(m.place)) || w.seen.hidden.iter().any(|p| f(*p));
    let arm = |s: usize| any(&move |p| matches!(p, Place::Elbow(x) | Place::Wrist(x) | Place::Palm(x) | Place::Tip(x, _) if x == s));
    [arm(LEFT), arm(RIGHT), any(&|p| matches!(p, Place::Knee(_) | Place::Ankle(_) | Place::Heel(_) | Place::Toe(_)))]
}
/// An arm of which nothing is known hangs.
fn quiet(w: &Sitter, a: &mut Angles, calm: &Angles) {
    if !w.seen.like.is_empty() { return }
    let k = known(w);
    for s in 0..2 { if !k[s] { put_arm(a, calm, s) } }
    // legs that nobody sees stand, unless the whole body lies
    if !k[2] && !w.seen.air && !lies(a) {
        a[LEG..HAND].copy_from_slice(&calm[LEG..HAND]);
        for i in 0..3 { a[i] = a[i].clamp(-15.0, 15.0) }
    }
}
fn lies(a: &Angles) -> bool {
    a[HIPS].abs().max(a[HIPS + 1].abs()) > 55.0
}
/// Shoulder, arm and hand of one side as in another pose.
fn put_arm(a: &mut Angles, from: &Angles, s: usize) {
    for (i, n) in [(SHOULDER, 2), (ARM, 5), (WRIST, 3), (HAND, 6)] { let i = i + n * s; a[i..i + n].copy_from_slice(&from[i..i + n]) }
}
/// A picture does not say whether a part of a limb comes towards the viewer or goes away from them: both look the same.
/// The other answers for the limb whose angles start at `i`: its upper part, its lower part or both mirrored in depth.
fn other_ways(w: &Sitter, g: &Guess, who: usize, i: usize) -> Vec<Guess> {
    let f = w.figure;
    let (bone, side) = bone_of(f, i);
    let [u, l, h] = if i < WRIST { f.bones.arm[side] } else { f.bones.leg[side] };
    let s = w.stance(&g.folk[who]);
    let j = f.joints(&s);
    let eye = s.place(f.scale).inverse().transform_point3(g.eye.at);
    let far = |a: usize, b: usize| {
        let (d, ray) = (j[b].at - j[a].at, ((j[a].at + j[b].at) / 2.0 - eye).normalize());
        (d.normalize(), (d - 2.0 * d.dot(ray) * ray).normalize())
    };
    let ((upper, upper2), (lower, lower2)) = (far(u, l), far(l, h));
    let angles = &g.folk[who].angles;
    let trunk = j[u].turn * (hang(f, bone) * turn_at(f, angles, i)).inverse();
    let (d, _) = limb(f, angles, i);
    let own = |v: Vec3| { let v = trunk.inverse() * v; vec3(v.x * sign(side), -v.y, v.z) };
    [(upper2, lower), (upper, lower2), (upper2, lower2)].into_iter().filter(|(a, b)| a.angle_between(upper) + b.angle_between(lower) > 0.25).map(|(a, b)| {
        let mut t = g.clone();
        let x = &mut t.folk[who].angles;
        let d = Quat::from_rotation_arc(own(upper), own(a)) * d;
        x[i + 3] = a.angle_between(b).to_degrees();
        set_limb(f, x, i, d, 0.0);
        // turned around itself until the lower part points where it should
        let j = f.joints(&w.stance(&t.folk[who]));
        let (a, now) = ((j[l].at - j[u].at).normalize(), j[h].at - j[l].at);
        let turn = a.dot(now.cross(b)).atan2(now.reject_from(a).dot(b));
        let x = &mut t.folk[who].angles;
        set_limb(f, x, i, d, -turn.to_degrees() * sign(side));
        clamp(f, x);
        t
    }).collect()
}
/// Arms and legs as people hold them: of every pose of the library how the limb is turned against its trunk, and how far it is bent.
struct Habits([Vec<(Quat, f32)>; 4]);
impl Habits {
    fn new(w: &Sitter) -> Habits {
        let mut out = Habits(Default::default());
        for (.., text) in POSES {
            let p: Posture = text.parse().expect("the library reads");
            for q in [p.clone(), p.mirrored()] {
                let Ok(s) = strike(w.figure, &w.home, &q) else { continue };
                let a = read_angles(w.figure, &s);
                for (v, i) in out.0.iter_mut().zip(&TURNS[1..]) { v.push(Self::of(w.figure, &a, *i)) }
            }
        }
        out
    }
    fn of(f: &Figure, a: &Angles, i: usize) -> (Quat, f32) {
        let (d, twist) = limb(f, a, i);
        (Quat::from_rotation_arc(Vec3::NEG_Z, d) * Quat::from_rotation_z(twist.to_radians()), a[i + 3])
    }
    /// How far the limbs that the picture shows are from everything that somebody posed.
    fn strange(&self, w: &Sitter, x: &Someone) -> f32 {
        let k = known(w);
        TURNS[1..].iter().zip(&self.0).enumerate().filter(|(n, _)| k[(*n).min(2)]).map(|(_, (i, v))| {
            let (q, bend) = Self::of(w.figure, &x.angles, *i);
            v.iter().map(|(p, b)| {
                // how a straight limb is turned around itself does not show
                let way = (q * Vec3::NEG_Z).angle_between(*p * Vec3::NEG_Z).to_degrees();
                let round = (q.angle_between(*p).to_degrees().powi(2) - way * way).max(0.0) * smoothstep(8.0, 40.0, bend.min(*b));
                (way * way + round) / 625.0 + ((bend - b) / 30.0).powi(2)
            }).fold(f32::MAX, f32::min).min(16.0) * 0.3
        }).sum()
    }
}
/// How much a pose does with the legs that the picture does not show.
fn unrest(w: &Sitter, a: &Angles, calm: &Angles) -> f32 {
    if known(w)[2] || w.seen.air { return 0.0 }
    if lies(a) { return 1.0 }
    let far: f32 = (LEG..ANKLE).chain(0..2).map(|i| ((a[i] - calm[i]) / 40.0).powi(2)).sum();
    (0.6 * far).min(4.0)
}

impl Fit<'_> {
    fn new<'a>(folk: &'a [Sitter<'a>], wide: f32, from: Guess, camera: bool, tilt: Option<f32>, build: bool) -> Fit<'a> {
        let mut dofs = vec![];
        if camera { dofs.extend((0..3).map(Dof::EyeAt).chain((0..3).map(Dof::EyeTurn)).chain([Dof::Long])) }
        for (i, w) in folk.iter().enumerate() {
            if w.free { dofs.extend([Dof::At(i, 0), Dof::At(i, 1), Dof::Yaw(i)]) }
            if w.seen.air && from.folk[i].up.is_some() && w.free { dofs.push(Dof::Up(i)) }
            if build { dofs.extend((0..9).map(|k| Dof::Build(i, k))) }
            for t in TURNS { dofs.extend((0..3).map(|a| Dof::Turn(i, t, a))) }
            dofs.extend((SPINE..ARM).map(|k| Dof::Num(i, k)));
            for s in 0..2 {
                dofs.extend([ARM + 5 * s + 3, ARM + 5 * s + 4, WRIST + 3 * s, WRIST + 3 * s + 1, LEG + 4 * s + 3, ANKLE + s].map(|k| Dof::Num(i, k)));
                let tips: Vec<usize> = w.seen.marks.iter().filter_map(|m| match m.place { Place::Tip(x, n) if x == s => Some(n), _ => None }).collect();
                if w.seen.hands[s].is_none() { dofs.extend(tips.iter().map(|n| Dof::Num(i, HAND + 6 * s + n))) }
                if tips.len() > 1 { dofs.push(Dof::Num(i, HAND + 6 * s + 5)) }
            }
        }
        let base = folk.iter().zip(&from.folk).map(|(w, x)| TURNS.map(|t| turn_at(w.figure, &x.angles, t))).collect();
        let mut fit = Fit { folk, wide, dofs, base, unit: vec![0.01; folk.len()], from, camera, tilt, build, firm: 1.0 };
        fit.unit = fit.units(&fit.from);
        fit
    }
    /// Two centimetres on a grown-up, but not less than a pen is wide.
    fn units(&self, g: &Guess) -> Vec<f32> {
        self.folk.iter().zip(&g.folk).map(|(w, x)| {
            let s = w.stance(x);
            let far = g.eye.see(s.place(w.figure.scale).transform_point3(w.figure.joints(&s)[w.head()].at)).z.max(0.2);
            (if self.build { 0.018 } else { 0.012 } * w.figure.size.height * w.figure.scale * g.eye.long / far).clamp(0.004, 0.03)
        }).collect()
    }
}

/// The turn of a camera that looks along `look` with the horizon level.
fn level(look: Vec3) -> Quat {
    let z = -look.normalize();
    let x = Vec3::Z.cross(z).normalize_or(Vec3::X);
    Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z))
}

/// Beginnings for one person, best first. With `eye` the camera is given, otherwise it is looked for too.
fn begin(w: &Sitter, wide: f32, eye: Option<&Eye>, tilt: Option<f32>) -> Vec<Guess> {
    let scale = w.figure.scale;
    let all = starts(w);
    let worths: Vec<f32> = w.seen.marks.iter().map(|m| worth(m.place)).collect();
    let total: f32 = worths.iter().sum::<f32>().max(1e-6);
    let goal: Vec2 = w.seen.marks.iter().zip(&worths).map(|(m, x)| m.at * *x).sum::<Vec2>() / total;
    let tall = w.figure.size.height;
    // the camera above or below: how far, and how unusual that is
    let heights: &[f32] = if eye.is_some() { &[0.0] } else { &[-0.75, -0.4, -0.12, 0.12, 0.4, 0.8, 1.3] };
    let mut found: Vec<(f32, usize, Guess)> = all.par_iter().enumerate().flat_map_iter(|(n, s)| {
        let mut out = vec![];
        for (k, h) in (0..16).flat_map(|k| heights.iter().map(move |h| (k as f32 * TAU / 16.0, *h))) {
            // which way the camera looks, in the character's axes
            let (turn, long) = match eye {
                // seen along the ray to the person
                Some(e) => {
                    let ray = e.turn * vec3((goal.x - e.off.x) / e.long, (goal.y - e.off.y) / e.long, -1.0).normalize();
                    (Quat::from_rotation_z(-k) * Quat::from_rotation_arc(e.turn * Vec3::NEG_Z, ray) * e.turn, e.long)
                }
                None => (level(vec3(k.cos() * h.cos(), k.sin() * h.cos(), -h.sin())), usual(wide)),
            };
            let flat = |p: &Vec3| { let q = turn.inverse() * *p; vec2(q.x, q.y) };
            let mid: Vec2 = s.marks.iter().zip(&worths).map(|(p, x)| flat(p) * *x).sum::<Vec2>() / total;
            let (mut up, mut down) = (0.0, 0.0);
            for ((p, m), x) in s.marks.iter().zip(&w.seen.marks).zip(&worths) { let a = flat(p) - mid; up += a.dot(m.at - goal) * x; down += a.dot(a) * x; }
            // with a single mark the size is a guess: half a body fills the picture
            let size = if s.marks.len() < 2 || down < 1e-5 { 0.9 / tall } else { up / down };
            if size <= 0.02 / tall { continue }
            let size = size.min(6.0 / tall);
            let u = (0.018 * tall * size).clamp(0.004, 0.03);
            let mut cost: f32 = s.marks.iter().zip(&w.seen.marks).zip(&worths).map(|((p, m), x)| soft(((flat(p) - mid) * size + goal - m.at) / u * *x).length_squared()).sum();
            cost += s.extra + if eye.is_some() { 0.0 } else { ((h + tilt.unwrap_or(0.0)) / if tilt.is_some() { 0.3 } else { 0.6 }).powi(2) };
            let to_eye = turn * Vec3::Z;
            if let Some(d) = w.seen.facing { let v = turn.inverse() * s.front; cost += ((0.85 - vec2(v.x, v.z).normalize_or_zero().dot(d)).max(0.0) * 6.0).powi(2) }
            for m in &w.seen.marks { if matches!(m.place, Place::Eye(_) | Place::Skin("nose" | "mouth")) { let head = s.head_front(); cost += ((0.1 - head.dot(to_eye)).max(0.0) * 14.0).powi(2) } }
            for p in &w.seen.hidden { if matches!(p, Place::Eye(_) | Place::Skin("nose" | "mouth")) { cost += ((s.head_front().dot(to_eye) - 0.3).max(0.0) * 9.0).powi(2) } }
            for (p, at) in w.seen.hidden.iter().zip(&s.hidden) {
                if matches!(p, Place::Eye(_) | Place::Skin(_)) { continue }
                let q = (flat(at) - mid) * size + goal;
                let inside = q.x.abs() < 0.5 && q.y.abs() < 0.5 / wide;
                if inside && at.dot(to_eye) > -0.02 { cost += 3.0 }
            }
            let far = long / (size / scale);
            // the marks' middle, seen from the camera
            let middle: Vec3 = s.marks.iter().zip(&worths).map(|(p, x)| *p * *x).sum::<Vec3>() / total;
            let g = match eye {
                Some(e) => {
                    let ray = vec3((goal.x - e.off.x) / e.long, (goal.y - e.off.y) / e.long, -1.0);
                    let yaw = k;
                    let turned = Quat::from_rotation_z(yaw) * middle * scale;
                    // where the ray is as high as the marks are above the ground, if that is a sensible place
                    let d = e.turn * ray;
                    let on = (w.home.at.z + turned.z - e.at.z) / d.z;
                    let t = if s.up.is_none() && on.is_finite() && on > 0.3 * far && on < 3.0 * far && d.z.abs() > 0.05 { on } else { far };
                    cost += ((t / far).ln() / 0.25).powi(2);
                    let at = e.at + d * t - turned;
                    Guess { eye: *e, folk: vec![Someone { at: vec3(at.x, at.y, w.home.at.z), yaw, up: s.up, angles: s.angles, build: [0.0; 9], from: s.name.clone() }], cost }
                }
                None => {
                    let own = middle * scale + turn * vec3(-goal.x / long * far, -goal.y / long * far, far);
                    let world = Quat::from_rotation_z(w.home.yaw);
                    Guess { eye: Eye { at: w.home.at + world * own, turn: world * turn, long, off: Vec2::ZERO }, folk: vec![Someone { at: w.home.at, yaw: w.home.yaw, up: s.up, angles: s.angles, build: [0.0; 9], from: s.name.clone() }], cost }
                }
            };
            out.push((cost, n, g));
        }
        out
    }).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    // not many times the same pose, not many times the same view
    let mut kept: Vec<(f32, usize, Guess)> = vec![];
    for x in found {
        if kept.iter().filter(|k| k.1 == x.1).count() < 2 && kept.iter().filter(|k| k.2.eye.turn.angle_between(x.2.eye.turn) + near_angle(k.2.folk[0].yaw - x.2.folk[0].yaw, 0.0).abs() < 0.3).count() < 7 { kept.push(x) }
        if kept.len() >= 28 { break }
    }
    kept.into_iter().map(|x| x.2).collect()
}
impl Start {
    fn head_front(&self) -> Vec3 {
        let a = &self.angles;
        // near enough to choose a beginning
        let q = |i: usize| Quat::from_rotation_z(a[i + 2].to_radians()) * Quat::from_rotation_y(a[i + 1].to_radians()) * Quat::from_rotation_x(a[i].to_radians());
        q(HIPS) * q(SPINE) * q(HEAD) * Vec3::NEG_Y
    }
}

/// Find it. With `eye` the camera stays, and everybody may be anywhere on the ground.
/// Without, the camera is found too, and the first person stays where they are.
/// `tilt`: how far the camera looks up, radians, if that is known.
pub fn fit(mut folk: Vec<Sitter>, wide: f32, eye: Option<Eye>, tilt: Option<f32>) -> Result<(Guess, Vec<Sitter>)> {
    if let Some(w) = folk.iter().find(|w| w.seen.marks.is_empty()) { return Err(Error::invalid(format!("no marks for {}: at least the eyes and the chin, or the head and one hand", w.figure.name))) }
    // the one of whom most is known tells where the camera is
    let lead = (0..folk.len()).max_by_key(|i| (folk[*i].seen.marks.len(), usize::MAX - i)).unwrap();
    for (i, w) in folk.iter_mut().enumerate() { w.free = eye.is_some() || i != lead }
    let camera = eye.is_none();
    let best = |mut v: Vec<Guess>| -> Vec<Guess> { v.sort_by(|a, b| a.cost.total_cmp(&b.cost)); v };
    // calm poses first; what is measured is how far each part had to go from a pose somebody made
    let extra = |g: &Guess| g.folk.iter().map(|x| if ["stand", "relaxed"].iter().any(|n| x.from == *n || x.from == format!("{n}, mirrored")) { 0.0 } else { 1.0 }).sum::<f32>();
    let habits: HashMap<String, Habits> = folk.iter().map(|w| (w.figure.name.clone(), Habits::new(w))).collect();
    let twice = |f: &[Sitter], g: Guess, camera: bool, rounds: usize| -> Guess {
        let more = extra(&g);
        let mut fit = Fit::new(f, wide, g, camera, tilt, true);
        let a = fit.run(fit.from.clone(), rounds);
        fit.unit = fit.units(&a);
        let mut a = fit.run(a, rounds);
        a.cost += more + f.iter().zip(&a.folk).map(|(w, x)| habits[&*w.figure.name].strange(w, x)).sum::<f32>();
        a
    };
    // every arm as in the pose of the library that suits it best
    let arms = |f: &[Sitter], who: usize, g: &Guess, camera: bool| -> Guess {
        let w = &f[who];
        let list = starts(w);
        let calm = read_angles(w.figure, &w.home);
        let mut best = g.clone();
        for s in 0..2 {
            if !known(w)[s] { continue }
            let mut tries: Vec<(f32, Guess)> = list.par_iter().map(|p| {
                let mut t = best.clone();
                put_arm(&mut t.folk[who].angles, &p.angles, s);
                let fit = Fit::new(f, wide, t.clone(), camera, tilt, true);
                (fit.all(&t).iter().map(|x| x * x).sum(), t)
            }).collect();
            tries.sort_by(|a, b| a.0.total_cmp(&b.0));
            tries.truncate(12);
            let mut t = best.clone();
            put_arm(&mut t.folk[who].angles, &calm, s);
            tries.push((-1.0, t));
            let tried: Vec<Guess> = tries.into_par_iter().map(|(c, t)| {
                let mut a = twice(f, t, camera, 6);
                if c >= 0.0 { a.cost += 0.3 }
                a
            }).collect();
            for t in tried { if t.cost < best.cost { best = t } }
        }
        best
    };
    // and every limb with its parts mirrored in depth
    let depths = |f: &[Sitter], who: usize, g: Guess, camera: bool| -> Guess {
        let k = known(&f[who]);
        let mut best = g;
        for _ in 0..2 {
            let mut changed = false;
            for (n, i) in TURNS[1..].iter().enumerate() {
                if !k[n.min(2)] { continue }
                let mut tries = vec![best.clone()];
                tries.extend(other_ways(&f[who], &best, who, *i));
                let mut tried: Vec<Guess> = tries.into_par_iter().map(|t| twice(f, t, camera, 6)).collect();
                let same = tried.remove(0);
                if same.cost < best.cost { best = same }
                for t in tried { if t.cost + 0.2 < best.cost { (best, changed) = (t, true) } }
            }
            if !changed { break }
        }
        best
    };
    let one = std::slice::from_ref(&folk[lead]);
    let first = best(begin(&folk[lead], wide, eye.as_ref(), tilt).into_par_iter().map(|g| twice(one, g, camera, 12)).collect());
    if first.is_empty() { return Err(Error::invalid("nothing fits these marks: are they x, y from the top left corner of the picture?")) }
    let first = best(first.into_iter().take(4).map(|g| depths(one, 0, arms(one, 0, &g, camera), camera)).collect());
    let mut out = if folk.len() == 1 {
        first.into_iter().next().unwrap()
    } else {
        // everybody else in front of that camera, then all together
        let mut tries = vec![];
        for g in first.into_iter().take(if camera { 3 } else { 1 }) {
            let mut all: Vec<Option<Someone>> = vec![None; folk.len()];
            all[lead] = Some(g.folk[0].clone());
            for (i, w) in folk.iter().enumerate().filter(|x| x.0 != lead) {
                let w = std::slice::from_ref(w);
                let v = best(begin(&w[0], wide, Some(&g.eye), None).into_par_iter().map(|b| twice(w, b, false, 10)).collect());
                let v = v.into_iter().next().ok_or_else(|| Error::invalid(format!("nothing fits the marks of {}", w[0].figure.name)))?;
                all[i] = Some(depths(w, 0, arms(w, 0, &v, false), false).folk.remove(0));
            }
            tries.push(Guess { eye: g.eye, folk: all.into_iter().flatten().collect(), cost: 0.0 });
        }
        best(tries.into_par_iter().map(|g| twice(&folk, g, camera, 12)).collect()).into_iter().next().unwrap()
    };
    // now with the character's own proportions: near to the pose that was found, hands and feet where they are drawn
    let own = |folk: &[Sitter], g: &Guess, lens: bool| {
        let mut fit = Fit::new(folk, wide, g.clone(), camera, tilt, false);
        fit.firm = 1.6;
        if !lens { fit.dofs.retain(|d| !matches!(d, Dof::EyeTurn(_) | Dof::Long)) }
        fit.unit = fit.units(g);
        fit.run(g.clone(), 25)
    };
    // a near lens makes shoulders and hands large too, so how much of the cheats it takes is tried out, also from farther away
    let mut from = vec![out.clone()];
    if camera {
        let mut far = out.clone();
        let x = &out.folk[lead];
        let head = x.at + Vec3::Z * 0.85 * folk[lead].figure.size.height * folk[lead].figure.scale;
        far.eye.at = head + (out.eye.at - head) * 1.6;
        far.eye.long *= 1.6;
        from.push(far);
    }
    let go = |folk: &[Sitter]| from.par_iter().map(|g| own(folk, g, true)).min_by(|a, b| a.cost.total_cmp(&b.cost)).unwrap();
    for i in 0..folk.len() {
        if !folk[i].cheat { continue }
        let mut on: Vec<(&str, f32)> = folk[i].need(&out.folk[i]).into_iter().map(|c| (c.0, if c.1 < LEAST { 0.0 } else { c.1 })).collect();
        for round in 0..2 {
            // one alone has nothing to wait for
            if round == 1 && on.iter().filter(|c| c.1 > 0.0).count() < 2 { break }
            for k in 0..on.len() {
                let tries: Vec<(f32, f32)> = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0].into_par_iter().map(|v| {
                    let mut f = folk.clone();
                    f[i].cheats = on.iter().enumerate().map(|(n, c)| (c.0, if n == k { v } else { c.1 })).filter(|c| c.1 > 0.0).collect();
                    (go(&f).cost, v)
                }).collect();
                on[k].1 = tries.iter().copied().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|t| t.0 < 0.8 * tries[0].0).map_or(0.0, |t| t.1);
            }
        }
        folk[i].cheats = on.into_iter().filter(|c| c.1 > 0.0).collect();
    }
    out = if folk.iter().any(|w| !w.cheats.is_empty()) { go(&folk) } else { own(&folk, &out, false) };
    // what counts is the pose as it is written down
    for (w, x) in folk.iter().zip(&mut out.folk) {
        clamp(w.figure, &mut x.angles);
        for v in &mut x.angles[..HAND] { *v = (*v * 10.0).round() / 10.0 }
        for v in &mut x.angles[HAND..] { *v = v.round() }
    }
    if camera {
        // the camera once more, for exactly this pose
        let mut fit = Fit::new(&folk, wide, out.clone(), true, tilt, false);
        fit.dofs.retain(|d| matches!(d, Dof::EyeAt(_) | Dof::EyeTurn(_) | Dof::At(..) | Dof::Yaw(_)));
        out = fit.run(out, 20);
    }
    Ok((out, folk))
}

/// Room in front of the lens, metres.
const NEAREST: f32 = 0.12;
/// Smaller cheats are not worth it.
const LEAST: f32 = 0.2;
/// What stops a limb here: every joint that is at its end.
pub fn at_limit(f: &Figure, x: &Someone, side: usize, arm: bool) -> Vec<&'static str> {
    let a = &x.angles;
    let of: &[(usize, usize)] = if arm { &[(SHOULDER, 2), (ARM, 5), (WRIST, 3)] } else { &[(LEG, 4), (ANKLE, 1)] };
    let t = if arm { ARM + 5 * side } else { LEG + 4 * side };
    let (d, twist) = limb(f, a, t);
    let tight = bounds(t, vec3(d.x - 0.03, d.y - 0.03, d.z + 0.03), twist + 2.0 * twist.signum()).0;
    let mut out: Vec<&str> = tight.iter().filter(|e| e.1 > 0.0).map(|e| e.0).collect();
    out.extend(of.iter().flat_map(|(a, n)| (0..*n).map(move |k| a + n * side + k)).filter_map(|i| {
        let (name, [lo, hi]) = limit(i)?;
        // a straight elbow is no obstacle
        ((a[i] - hi).abs() < 0.6 || ((a[i] - lo).abs() < 0.6 && lo != 0.0)).then_some(name)
    }));
    out
}
/// Everything that is beyond what joints can do, by how many degrees or hundredths.
pub fn past_limits(f: &Figure, a: &Angles) -> Vec<(String, f32)> {
    let mut out: Vec<(String, f32)> = a.iter().enumerate().filter_map(|(i, x)| { let (n, [lo, hi]) = limit(i)?; let v = (lo - x).max(x - hi); (v > 0.0).then(|| (n.to_string(), v)) }).collect();
    for t in &TURNS[1..] {
        let (d, twist) = limb(f, a, *t);
        out.extend(bounds(*t, d, twist).0.iter().filter(|e| e.1 > 0.0).map(|e| (format!("{} ({:.2} {:.2} {:.2}, {twist:.0})", e.0, d.x, d.y, d.z), e.1 * if e.0.ends_with("turns") { 3.0 } else { 5.0 })));
    }
    out
}
