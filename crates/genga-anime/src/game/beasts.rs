//! Clips for four legs, and for two legs with wings. The feet are planned first; the body is carried by them.

use super::*;
use crate::{act::{Ease, Key, between, read}, motion::sides::other_side};
use std::f32::consts::{PI, TAU};

/// A leg from the body down to the ground.
#[derive(Clone, Debug)]
pub struct Leg {
    /// 0 = left, 1 = right
    pub side: usize,
    pub front: bool,
    pub blade: Option<usize>,
    pub upper: usize,
    pub lower: usize,
    /// from the wrist or the heel to the ground
    pub foot: Option<usize>,
    pub toes: Option<usize>,
    /// where it touches the ground, at rest
    pub tip: Vec3,
}
pub struct Beast {
    pub tree: Tree,
    hips: usize,
    /// after the hips up to the shoulders
    spine: Vec<usize>,
    neck: Vec<usize>,
    head: Option<usize>,
    jaw: Option<usize>,
    ears: [Vec<usize>; 2],
    tail: Vec<usize>,
    /// left hind, right hind, left front, right front
    legs: Vec<Leg>,
    /// from the shoulder to the tip; empty for most beasts
    wings: [Vec<usize>; 2],
    /// two legs and wings; a dragon or a griffin stands on four legs and flies too
    bird: bool,
    /// are they spread at rest?
    spread: bool,
    /// from tip to tip
    span: f32,
    /// ground to hip joint
    high: f32,
    /// hip joints to shoulder joints
    long: f32,
    pub fps: f32,
}

/// The plain part of a bone's name and its side: "DEF-front_thigh.L.001" -> ("frontthigh", left).
fn plain(n: &str) -> (String, Option<usize>) {
    let n = n.rsplit(':').next().unwrap_or(n);
    let side = other_side(n).map(|o| {
        let at = n.char_indices().zip(o.chars()).find(|((_, a), b)| a != b).map_or(0, |((i, _), _)| i);
        if n[at..].to_lowercase().starts_with('l') { 0 } else { 1 }
    });
    let mut s = n.to_lowercase();
    for w in ["left", "right", "def-", "org-", "bip001"] { s = s.replace(w, "") }
    let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !matches!(*w, "l" | "r" | "")).collect();
    (words.concat().trim_end_matches(|c: char| c.is_ascii_digit()).to_string(), side)
}
fn named(a: &Armature, words: &[&str], side: Option<usize>) -> Vec<usize> {
    a.bones.keys().enumerate().filter(|(_, n)| { let (p, s) = plain(n); s == side && words.contains(&&*p) }).map(|(i, _)| i).collect()
}
const UPPER: &[&str] = &["upperarm", "frontupperleg", "frontthigh", "foreupperleg", "humerus", "frontupleg", "frontleg", "foreleg"];
const LOWER: &[&str] = &["forearm", "lowerarm", "frontlowerleg", "frontshin", "forelowerleg", "radius"];
const HAND: &[&str] = &["hand", "frontfoot", "frontpaw", "forepaw", "forefoot", "paw", "fronthoof"];
const BLADE: &[&str] = &["shoulder", "scapula", "clavicle"];
const THIGH: &[&str] = &["thigh", "upperleg", "backthigh", "hindthigh", "backupperleg", "hindupperleg", "hindleg", "upleg", "femur"];
const SHIN: &[&str] = &["shin", "lowerleg", "calf", "backshin", "hindshin", "backlowerleg", "hindlowerleg", "leg", "tibia"];
const FOOT: &[&str] = &["foot", "backfoot", "hindfoot", "hindpaw", "backpaw", "hindhoof", "metatarsus"];

/// Does it stand on four legs: is the way from the hips to the shoulders longer than high?
pub fn four_legs(a: &Armature) -> bool {
    let at = |w: &[&str]| { let v: Vec<Vec3> = [0, 1].iter().flat_map(|s| named(a, w, Some(*s))).map(|b| a.bones[b].head).collect(); (!v.is_empty()).then(|| v.iter().sum::<Vec3>() / v.len() as f32) };
    match (at(THIGH), at(UPPER)) { (Some(h), Some(s)) => (h - s).truncate().length() > (h - s).z.abs(), _ => false }
}

/// How a beast goes. Lengths in leg lengths, angles in degrees, phases in strides.
#[derive(Clone, Copy)]
struct Gait {
    /// length of a stride in time: times the root of leg length over gravity
    time: f32,
    /// but not under this, seconds: faster legs only flicker on a screen
    least: f32,
    /// share of the time that a foot stands
    duty: f32,
    /// when each foot lands: left hind, right hind, left front, right front
    lands: [f32; 4],
    /// how far a foot goes against the body while it stands
    stroke: f32,
    lift: f32,
    low: f32,
    /// up and down: how often in a stride, how far, and when it is highest
    bob: [f32; 3],
    roll: f32,
    yaw: f32,
    /// the back bends and stretches (gallop), and when it is most bent
    flex: [f32; 2],
    /// front up, hind up
    rock: [f32; 2],
    nod: f32,
    neck: f32,
    tail: [f32; 3],
    ears: f32,
}
const WALK: Gait = Gait { time: 4.3, least: 0.6, duty: 0.63, lands: [0.0, 0.5, 0.25, 0.75], stroke: 0.66, lift: 0.12, low: -0.045, bob: [2.0, 0.012, 0.1], roll: 3.5, yaw: 5.0, flex: [0.0, 0.0], rock: [0.012, 0.0], nod: 3.5, neck: 0.0, tail: [0.0, 9.0, 4.0], ears: 0.0 };
const TROT: Gait = Gait { time: 2.5, least: 0.4, duty: 0.42, lands: [0.0, 0.5, 0.5, 0.0], stroke: 0.78, lift: 0.22, low: 0.0, bob: [2.0, 0.045, 0.45], roll: 1.5, yaw: 3.0, flex: [0.0, 0.0], rock: [0.0, 0.0], nod: 2.0, neck: 4.0, tail: [12.0, 6.0, 6.0], ears: 6.0 };
const SNEAK: Gait = Gait { time: 6.6, least: 0.9, duty: 0.7, stroke: 0.68, lift: 0.17, low: 0.2, bob: [2.0, 0.006, 0.1], roll: 4.0, yaw: 6.0, nod: 1.5, neck: 26.0, tail: [-6.0, 7.0, 4.0], ears: -8.0, ..WALK };
const RUN: Gait = Gait { time: 2.05, least: 0.34, duty: 0.24, lands: [0.0, 0.12, 0.5, 0.38], stroke: 1.05, lift: 0.34, low: 0.07, bob: [1.0, 0.06, 0.86], roll: 0.0, yaw: 0.0, flex: [22.0, 0.93], rock: [0.07, 0.24], nod: 5.0, neck: 12.0, tail: [22.0, 3.0, 14.0], ears: 22.0 };

/// What a pose of a beast says, all in numbers, so that everything between two poses is in between.
const PARTS: &[(&str, usize)] = &[("mv", 3), ("hi", 3), ("sp", 3), ("nk", 3), ("hd", 3), ("jw", 1), ("tl", 3), ("er", 2), ("bl", 4), ("br", 4), ("fl", 4), ("fr", 4), ("air", 1), ("go", 3), ("wg", 3)];
const COUNT: usize = 44;
#[derive(Clone, Debug, PartialEq)]
struct Pose([f32; COUNT]);
fn part(name: &str) -> usize {
    PARTS.iter().take_while(|p| p.0 != name).map(|p| p.1).sum()
}
impl Pose {
    fn get<const N: usize>(&self, name: &str) -> [f32; N] {
        let i = part(name);
        std::array::from_fn(|k| self.0[i + k])
    }
    /// Change what the words mention.
    fn add(&mut self, text: &str) -> Result<()> {
        for w in text.split_whitespace() {
            if w == "air" { self.0[part("air")] = 1.0; continue }
            if w == "ground" { self.0[part("air")] = 0.0; continue }
            let (key, rest) = w.split_once(':').ok_or_else(|| Error::invalid(format!("pose: \"{w}\" is not like \"hd:20,0,10\"")))?;
            let of: Vec<&str> = match key { "bb" => vec!["bl", "br"], "ff" => vec!["fl", "fr"], "al" => vec!["bl", "br", "fl", "fr"], k => vec![k] };
            for (n, k) in of.iter().enumerate() {
                let Some(p) = PARTS.iter().find(|p| p.0 == *k) else {
                    return Err(Error::invalid(format!("pose: \"{key}\" is no part of a beast; there are mv, hi, sp, nk, hd, jw, tl, er, bl br fl fr (feet: back left .. front right), bb, ff, al, go, air, ground, and for those with wings wg (0 folded to 1 open, up, tips up)")));
                };
                let v: Vec<f32> = rest.split(',').map(|x| x.parse().ok().filter(|x: &f32| x.is_finite()).ok_or_else(|| Error::invalid(format!("pose: \"{x}\" in \"{w}\" is not a number")))).collect::<Result<_>>()?;
                if v.len() > p.1 { return Err(Error::invalid(format!("pose: \"{w}\" has more than {} numbers", p.1))) }
                let i = part(p.0);
                for (d, x) in v.iter().enumerate() { self.0[i + d] = *x }
                let _ = n;
            }
        }
        Ok(())
    }
}

struct Move {
    name: &'static str,
    about: &'static str,
    round: bool,
    from: &'static str,
    keys: &'static str,
}
const fn m(name: &'static str, about: &'static str, round: bool, from: &'static str, keys: &'static str) -> Move {
    Move { name, about, round, from, keys }
}
const SIT: &str = "mv:0,-.12,-.5 hi:-40,0,0 sp:10,0,0 nk:16,0,0 hd:14,0,0 bb:.08,.42,0,-34 ff:0,-.06,0,0 tl:-20,20,0";
const LIE: &str = "mv:0,0,-.68 hi:0,0,0 sp:0,0,0 nk:-6,0,0 hd:4,0,0 bb:.12,.3,0,-46 ff:.03,.42,0,-50 tl:-16,24,8";
const MOVES: &[Move] = &[
    m("jump", "over something, on the spot or with its way", false, "", ".22~ mv:0,-.05,-.26 hi:-7,0,0 nk:10,0,0 er:30,0 tl:-10,0,0 wg:.8,46,4 ; .12< mv:0,.05,.06 hi:-26,0,0 nk:-6,0,0 sp:-10,0,0 ff:0,.2,.3,50 bb:0,-.36,0,40 go:0,.36,0 wg:1,4,-8 !takeoff ; .22> air mv:0,0,.62 hi:-4,0,0 sp:-8,0,0 ff:0,.4,.1,30 bb:0,-.5,.05,60 tl:20,0,0 go:0,1.4,0 wg:1,-6,2 ; .2< air mv:0,0,.1 hi:18,0,0 sp:6,0,0 ff:0,.3,0,-6 bb:0,.1,.35,60 go:0,2.3,0 wg:1,40,-6 ; .05= ground mv:0,0,.02 !land ; .14> mv:0,0,-.2 hi:4,0,0 sp:8,0,0 nk:10,0,0 al:0,0,0,0 wg:.8,16,0 ; .34~ go:0,2.3,0 mv:0,0,0 hi:0,0,0 sp:0,0,0 nk:0,0,0 er:0,0 tl:0,0,0 wg:0,0,0"),
    m("sit_down", "", false, "", ".34~ mv:0,-.06,-.24 hi:-18,0,0 nk:12,0,0 bb:.04,.2,0,-8 ; .36~ SIT !sit ; .3~ SIT nk:14,0,0"),
    m("sit", "on its haunches, looks about", true, "SIT", "[ 1~ SIT mv:0,-.12,-.49 hd:12,0,16 er:4,0 tl:-20,-14,0 ; .9~ SIT hd:16,4,-10 tl:-18,20,0 ; .9~ SIT ]x1"),
    m("stand_up", "", false, "SIT", ".3~ mv:0,.05,-.24 hi:-14,0,0 nk:14,0,0 bb:.04,.2,0,-6 ; .4~ ."),
    m("lie_down", "", false, "", ".4~ mv:0,-.03,-.34 hi:7,0,0 nk:-4,0,0 ff:0,.24,0,-14 ; .4~ LIE !lie ; .3~ LIE nk:-4,0,0"),
    m("lie", "rests", true, "LIE", "[ 1.2~ LIE mv:0,0,-.665 hd:6,3,8 tl:-16,10,12 ; 1.2~ LIE ]x1"),
    m("eat", "head down", true, "ff:0,.1,0,0 nk:52,0,0 hd:14,0,0 mv:0,.03,-.05 hi:7,0,0 sp:7,0,0", "[ .22~ ff:0,.1,0,0 nk:54,0,3 hd:18,0,0 jw:16 mv:0,.03,-.055 hi:7,0,0 sp:8,0,0 ; .2~ jw:2 hd:13,4,3 nk:51,0,2 ; .22~ jw:14 hd:17,0,-2 nk:53,0,-2 ; .2~ jw:2 hd:14,-4,-3 ; .3~ jw:8 nk:48,0,0 hd:20,0,0 ; .26~ jw:0 nk:52,0,0 hd:14,0,0 ]x1"),
    m("attack", "leaps at it, bites, leaps back", false, "", "POUNCE"),
    m("hit", "takes a blow", false, "", ".07> mv:.04,-.14,-.08 hi:-5,5,5 sp:-6,0,10 nk:-22,0,24 hd:-10,10,14 er:60,0 tl:-30,0,0 jw:20 wg:.45,30,0 !hurt ; .15~ mv:0,-.08,-.12 hi:3,0,0 sp:8,0,0 nk:18,0,-8 hd:10,0,0 jw:0 wg:.2,10,0 ; .34~ ."),
    m("die", "its legs give way, it falls on its side", false, "", ".08> mv:0,-.1,-.06 hi:-5,4,4 nk:-24,0,16 hd:-8,0,10 er:60,0 jw:22 !hurt ; .32~ mv:.05,-.03,-.34 hi:4,16,0 sp:4,4,0 nk:14,10,-8 hd:12,0,0 bb:.05,.1,0,20 ff:.05,-.12,0,24 jw:8 ; .28< air mv:.3,0,-.7 hi:0,84,0 sp:0,3,0 nk:6,8,0 hd:4,0,0 al:0,0,0,20 bl:-.1,-.14,.25,20 fl:0,.1,.12,20 !fall ; .1> hi:0,80,0 fl:0,.14,.2,24 nk:8,2,0 ; .16~ hi:0,87,0 fl:0,.1,.04,20 nk:10,14,0 tl:-20,0,0 ; .5="),
    m("roar", "head up, mouth open", false, "", ".3~ mv:0,-.06,-.05 nk:18,0,0 hd:10,0,0 er:40,0 wg:.35,14,0 ; .16> mv:0,.05,0 hi:-3,0,0 nk:-26,0,0 hd:-20,0,0 jw:34 tl:24,0,0 wg:1,42,6 !roar ; [ .1~ hd:-18,0,5 ; .1~ hd:-21,0,-5 ]x3 ; .2~ jw:4 ; .36~ ."),
];
/// What a beast with wings does besides, or in another way.
const WINGED: &[Move] = &[
    m("take_off", "leaps up and climbs with two beats of its wings", false, "", ".28~ mv:0,-.1,-.34 hi:-6,0,0 nk:6,0,0 wg:1,48,8 tl:-8,0,0 ; .12< mv:0,.1,.08 hi:-28,0,0 nk:12,0,0 wg:1,10,-6 ff:0,.12,.4,50 bb:0,-.12,0,42 go:0,.25,0 !takeoff ; .16> air mv:0,.1,HIGH*.4 hi:-26,0,0 wg:1,-8,-10 tl:16,0,0 ff:0,-.1,.42,60 bb:0,-.45,.12,60 go:0,1,0 ; .2~ mv:0,.1,HIGH*.55 wg:.85,48,-24 go:0,1.9,0 ; .2~ mv:0,.1,HIGH*.95 hi:-18,0,0 nk:8,0,0 wg:1,-28,-14 tl:8,0,0 bb:0,-.5,.3,70 go:0,3.2,0 ; .26~ mv:0,0,HIGH hi:-3,0,0 nk:3,0,0 tl:0,0,0 wg:1,44,-8 FLY go:0,5,0"),
    m("land", "comes down with open wings, first on its hind feet", false, "air mv:0,0,HIGH hi:-3,0,0 nk:3,0,0 wg:1,8,7 FLY", ".3~ mv:0,.1,HIGH*.6 hi:-24,0,0 nk:16,0,0 wg:1,46,10 tl:-14,0,0 bb:0,.15,.15,10 ff:0,.1,.35,30 go:0,1.8,0 ; .2~ wg:1,-8,-8 mv:0,.05,HIGH*.35 go:0,2.5,0 ; .18~ wg:1,46,0 mv:0,.05,.35 hi:-22,0,0 go:0,2.9,0 ; .12< ground mv:0,0,0 hi:-12,0,0 nk:6,0,0 wg:1,20,0 bb:0,0,0,0 ff:0,.1,.22,10 go:0,3.1,0 !land ; .12> mv:0,-.02,-.2 hi:4,0,0 nk:8,0,0 ff:0,0,0,0 wg:.8,30,0 tl:8,0,0 ; .4~ ."),
    m("die", "its legs give way, it falls on its belly between its wings", false, "", ".08> mv:0,-.1,-.06 hi:-5,4,4 nk:-24,0,16 hd:-8,0,10 er:60,0 jw:22 wg:.8,44,0 !hurt ; .34~ mv:.03,-.03,-.34 hi:4,8,0 sp:4,3,0 nk:10,10,-8 hd:12,0,0 bb:.06,.12,0,-16 ff:.05,.1,0,0 wg:.9,24,-10 jw:8 ; .28< LIE mv:.04,0,-.68 hi:0,6,0 nk:26,6,-6 hd:-6,8,0 wg:.9,4,-8 !fall ; .12> nk:60,6,-6 hd:-30,14,0 jw:12 ; .2~ jw:6 wg:.9,-2,-8 ; .5="),
];
/// The legs of a beast in the air, close to its body.
const FLY: &str = "bb:-.02,-.55,.5,70 ff:-.03,-.12,.45,70";
fn several(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "sprint" | "gallop" => &["run"],
        "attack_light" | "attack_heavy" | "bite" => &["attack"],
        "death" => &["die"],
        "hurt" => &["hit"],
        "howl" => &["roar"],
        "fly" => &["flap"],
        "sleep" => &["lie"],
        "sit" | "sitting" => &["sit_down", "sit", "stand_up"],
        "lie" => &["lie_down", "lie"],
        _ => return None,
    })
}
pub fn names() -> impl Iterator<Item = (&'static str, &'static str)> {
    [("idle", "stands, breathes, looks, moves its tail and ears"), ("walk", "one foot after the other"), ("trot", "two and two across"), ("sneak", "low, slowly, ready to leap"), ("run", "gallop")].into_iter().chain(MOVES.iter().map(|m| (m.name, m.about)))
}

const STRUT: Gait = Gait { time: 3.6, least: 0.6, duty: 0.6, lands: [0.0, 0.5, 0.0, 0.5], stroke: 0.95, lift: 0.26, low: 0.04, bob: [2.0, 0.02, 0.2], roll: 4.0, yaw: 6.0, flex: [0.0, 0.0], rock: [0.0, 0.0], nod: 9.0, neck: 0.0, tail: [2.0, 6.0, 5.0], ears: 0.0 };
const DASH: Gait = Gait { time: 2.3, least: 0.34, duty: 0.36, stroke: 1.15, lift: 0.36, low: 0.1, bob: [2.0, 0.05, 0.4], roll: 3.0, yaw: 5.0, nod: 6.0, neck: 14.0, tail: [10.0, 4.0, 6.0], ..STRUT };
/// What only birds do.
const BIRD: &[Move] = &[
    m("hop", "both feet at once", true, "", "[ .1~ mv:0,-.02,-.2 hi:6,0,0 nk:-8,0,0 wg:0,0,0 tl:-6,0,0 go:0,0,0 ; .07< mv:0,.04,.04 hi:-10,0,0 nk:8,0,0 wg:.12,10,0 tl:8,0,0 bb:0,-.05,0,30 go:0,.25,0 !takeoff ; .08> air mv:0,0,.42 hi:-4,0,0 nk:4,0,0 wg:.2,14,0 bb:0,.12,.05,20 go:0,.8,0 ; .08< ground mv:0,0,-.05 hi:2,0,0 bb:0,0,0,0 wg:.08,0,0 tl:12,0,0 go:0,1.1,0 !land ; .08> mv:0,-.02,-.18 hi:7,0,0 nk:-8,0,0 wg:0,0,0 go:0,1.1,0 ; .12~ mv:0,0,0 hi:0,0,0 nk:0,0,0 tl:0,0,0 go:0,1.1,0 ]x1"),
    m("eat", "picks from the ground", true, "", "[ .16~ mv:0,-.06,-.2 hi:34,0,0 sp:10,0,0 nk:30,0,0 hd:18,0,0 tl:-14,0,0 ; .09< mv:0,-.05,-.26 hi:42,0,0 sp:14,0,0 nk:44,0,0 hd:16,0,0 jw:12 !peck ; .1> hi:32,0,0 nk:26,0,0 jw:0 ; .16~ nk:28,0,8 hd:16,8,10 ; .09< hi:42,0,0 nk:44,0,6 hd:16,0,0 jw:12 !peck ; .12> hi:24,0,0 sp:6,0,0 nk:12,0,0 hd:8,0,0 jw:0 ; .3~ mv:0,0,-.04 hi:0,0,0 sp:0,0,0 nk:-4,0,0 hd:-6,8,0 tl:0,0,0 ; .5= ; .2~ mv:0,0,0 nk:0,0,0 hd:0,0,0 ]x1"),
    m("perch", "sits down and rests", true, "mv:0,0,-.42 nk:-10,0,0", "[ 1.1~ mv:0,0,-.4 hi:2,0,0 nk:-12,0,0 hd:4,0,0 ; 1.1~ mv:0,0,-.43 hi:0,0,0 nk:-9,0,0 hd:0,0,0 ]x1"),
    m("take_off", "leaps up and beats its wings", false, "", ".2~ mv:0,-.03,-.34 hi:12,0,0 nk:-10,0,0 wg:.25,16,0 tl:-10,0,0 ; .1< mv:0,.05,.05 hi:-24,0,0 nk:14,0,0 wg:1,58,14 bb:0,-.05,0,34 !takeoff ; .13< air mv:0,.1,HIGH+.1 hi:-28,0,0 wg:1,-34,-16 tl:22,0,0 bb:0,-.3,.1,60 go:0,.8,0 ; .12> mv:0,.1,HIGH+.4 wg:.8,40,-30 go:0,1.7,0 ; .13< mv:0,.1,HIGH+.6 hi:-18,0,0 nk:10,0,0 wg:1,-34,-16 tl:12,0,0 bb:0,-.5,.4,70 go:0,2.9,0 ; .16~ mv:0,0,HIGH hi:-8,0,0 nk:5,0,0 tl:0,0,0 wg:1,44,-8 bb:-.02,-.55,.5,70 go:0,4.6,0"),
    m("land", "comes down with open wings", false, "air mv:0,0,HIGH hi:-3,0,0 nk:3,0,0 wg:1,8,7 bb:-.02,-.55,.5,70", ".25~ mv:0,.1,HIGH+.1 hi:-34,0,0 nk:24,0,0 wg:1,46,10 tl:-26,0,0 bb:0,.2,.1,10 go:0,1.6,0 ; .1< wg:1,-14,-8 mv:0,.05,HIGH go:0,2.2,0 ; .1> wg:.9,44,0 mv:0,.05,.3 hi:-28,0,0 go:0,2.6,0 ; .1< ground mv:0,0,-.05 hi:-8,0,0 nk:8,0,0 wg:1,10,0 bb:0,0,0,0 go:0,2.8,0 !land ; .12> mv:0,-.02,-.3 hi:8,0,0 nk:-6,0,0 wg:.7,24,0 tl:8,0,0 ; .35~ ."),
    m("attack", "strikes with its beak, wings open", false, "", ".2~ mv:0,-.12,-.18 hi:-14,0,0 nk:-22,0,0 hd:10,0,0 wg:.5,34,0 tl:-10,0,0 ; .08< mv:0,.22,-.12 hi:26,0,0 sp:8,0,0 nk:32,0,0 hd:-14,0,0 jw:20 wg:.8,50,0 tl:16,0,0 !hit ; .08> jw:0 nk:26,0,0 ; .1= ; .3~ ."),
    m("hit", "takes a blow", false, "", ".07> mv:.04,-.16,-.1 hi:-16,6,8 nk:-26,0,24 hd:-12,12,14 wg:.6,30,0 jw:18 !hurt ; .16~ mv:0,-.06,-.14 hi:8,0,0 nk:14,0,-8 hd:6,0,0 wg:.25,0,0 jw:0 ; .32~ ."),
    m("die", "falls on its side", false, "", ".08> mv:0,-.1,-.05 hi:-14,4,6 nk:-28,0,16 hd:-10,0,10 wg:.6,34,0 jw:20 !hurt ; .3~ mv:.05,0,-.4 hi:8,18,0 nk:16,10,0 wg:.4,0,0 ; .24< air mv:.3,0,-.62 hi:0,86,0 nk:14,10,0 hd:10,0,0 wg:.15,-10,0 bb:0,.15,.15,40 tl:0,0,0 !fall ; .16~ nk:22,8,0 wg:.05,-6,0 bb:0,.1,.2,60 jw:6 ; .5="),
];
pub fn bird_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    [("idle", "stands, looks about in jerks"), ("walk", ""), ("run", ""), ("flap", "flies"), ("glide", "wings still")].into_iter().chain(BIRD.iter().map(|m| (m.name, m.about)))
}

/// How far a foot may roll to reach the ground, degrees.
const ROLL: f32 = 42.0;

impl Beast {
    pub fn new(doc: &Doc, name: &str, fps: f32) -> Result<Beast> {
        let ObjectData::Armature(data) = &doc.object(name)?.data else { return Err(Error::invalid(format!("\"{name}\" has no skeleton: asset.rig makes one"))) };
        let a = doc.armature(data)?.clone();
        let middle = |b: &[usize]| b.iter().map(|b| a.bones[*b].head).sum::<Vec3>() / b.len().max(1) as f32;
        let one = |w: &[&str], s: usize| named(&a, w, Some(s)).first().copied();
        let mut missing = vec![];
        let mut need = |w: &'static [&'static str], s: usize| one(w, s).unwrap_or_else(|| { missing.push(format!("{}.{}", w[0], ["L", "R"][s])); 0 });
        let wings = [0, 1].map(|s| named(&a, &["wing"], Some(s)));
        let bird = !wings[0].is_empty() && !wings[1].is_empty() && one(UPPER, 0).is_none();
        let mut raw: Vec<(usize, bool, usize, usize)> = [0, 1].map(|s| (s, false, need(THIGH, s), need(SHIN, s))).to_vec();
        if !bird { raw.extend([0, 1].map(|s| (s, true, need(UPPER, s), need(LOWER, s)))) }
        if !missing.is_empty() {
            return Err(Error::invalid(format!("the skeleton \"{name}\" has legs but no bone {}. asset.rig names them so; other names can be changed with armature.edit", missing.join(", "))));
        }
        let front = match (bird, named(&a, &["head"], None).first()) {
            (false, _) => middle(&[raw[2].2, raw[3].2]) - middle(&[raw[0].2, raw[1].2]),
            (true, Some(h)) => a.bones[*h].tail - middle(&[raw[0].2, raw[1].2]),
            (true, None) => Vec3::NEG_Y,
        };
        // a front that is nearly straight along an axis is meant to be so
        let front = if front.x.abs() < 0.1 * front.y.abs() { front.with_x(0.0) } else if front.y.abs() < 0.1 * front.x.abs() { front.with_y(0.0) } else { front };
        let mut tree = Tree::new(doc, name, Some(front))?;
        let up = |b: usize| { let mut v = vec![b]; while let Some(p) = tree.parent[*v.last().unwrap()] { v.push(p) } v };
        let ahead = if bird { wings[0].iter().copied().find(|b| tree.parent[*b].is_none_or(|p| !wings[0].contains(&p))).unwrap_or(wings[0][0]) } else { raw[2].2 };
        let (from_hind, from_front) = (up(raw[0].2), up(ahead));
        // the hips carry all four legs
        let hips = *from_hind.iter().find(|b| from_front.contains(b)).ok_or_else(|| Error::invalid(format!("the front and the hind legs of \"{name}\" do not hang on one body")))?;
        let hips = if Some(hips) == tree.root { named(&a, &["hips", "pelvis", "hip"], None).first().copied().unwrap_or(hips) } else { hips };
        let blades = [0, 1].map(|s| raw.get(2 + s).and_then(|r| tree.parent[r.2]).filter(|b| BLADE.contains(&&*plain(tree.bone_name(*b)).0)));
        let mut spine: Vec<usize> = from_front.iter().copied().skip(1).filter(|b| !blades.contains(&Some(*b))).take_while(|b| *b != hips && Some(*b) != tree.root).collect();
        spine.reverse();
        let chest = *spine.last().unwrap_or(&hips);
        let head = named(&a, &["head", "skull"], None).first().copied();
        let mut neck = vec![];
        let mut b = head.and_then(|h| tree.parent[h]);
        while let Some(x) = b.filter(|x| *x != chest && *x != hips && Some(*x) != tree.root && !spine.contains(x)) { neck.push(x); b = tree.parent[x] }
        neck.reverse();
        let chain = |first: Option<usize>| { let mut v: Vec<usize> = first.into_iter().collect(); while let Some(n) = v.last().and_then(|b| tree.next(*b)) { v.push(n) } v };
        let tail = chain(named(&a, &["tail"], None).into_iter().find(|b| tree.parent[*b].is_none_or(|p| plain(tree.bone_name(p)).0 != "tail")));
        let ears = [0, 1].map(|s| chain(named(&a, &["ear"], Some(s)).into_iter().find(|b| tree.parent[*b].is_none_or(|p| plain(tree.bone_name(p)).0 != "ear"))));
        let legs: Vec<Leg> = raw.iter().map(|&(side, front, upper, lower)| {
            let foot = one(if front { HAND } else { FOOT }, side).or_else(|| tree.next(lower));
            let toes = foot.and_then(|f| tree.next(f));
            let last = toes.or(foot).unwrap_or(lower);
            let skin: Vec<Vec3> = [foot, toes].iter().flatten().flat_map(|b| tree.hull[*b].iter().copied()).collect();
            let end = tree.tail[last];
            // it stands on the ball: between the end of the foot bone and the tips
            let ball = foot.map_or(end, |f| if toes.is_some() { tree.tail[f] } else { let l = skin.iter().map(|p| p.y).reduce(f32::min).unwrap_or(end.y); vec3(end.x, end.y * 0.7 + l * 0.3, 0.0) });
            Leg { side, front, blade: if front { blades[side] } else { None }, upper, lower, foot, toes, tip: ball.with_z(skin.iter().map(|p| p.z).reduce(f32::min).unwrap_or(0.0).clamp(0.0, 0.05 * tree.size)) }
        }).collect();
        let joint = |b: usize| tree.rest[b].at;
        let high = (joint(legs[0].upper).z + joint(legs[1].upper).z) / 2.0;
        let long = if bird { 1.2 * high } else { (joint(legs[0].upper) - joint(legs[2].upper)).truncate().length() };
        let jaw = named(&a, &["jaw", "mouth", "beak"], None).first().copied();
        let wings = wings.map(|w| chain(w.iter().copied().find(|b| tree.parent[*b].is_none_or(|p| !w.contains(&p)))));
        let tips = |s: usize| wings[s].last().map(|b| tree.tail[*b]);
        let arm = wings[0].first().map_or(0.0, |b| wings[0].iter().map(|b| tree.tail[*b].distance(tree.rest[*b].at)).sum::<f32>().max(tree.tail[*b].distance(tree.rest[*b].at)));
        let spread = tips(0).zip(wings[0].first()).is_some_and(|(p, b)| (p - tree.rest[*b].at).x.abs() > 0.6 * arm);
        let span = 2.0 * arm + wings[0].first().map_or(0.0, |b| 2.0 * tree.rest[*b].at.x.abs());
        tree.leg_bones = legs.iter().flat_map(|l| [Some(l.upper), Some(l.lower), l.foot, l.toes, l.blade]).flatten().chain(spine.iter().copied()).chain([hips]).collect();
        Ok(Beast { tree, hips, spine, neck, head, jaw, ears, tail, legs, wings, bird, spread, span, high, long, fps })
    }

    pub fn make(&self, name: &str) -> Result<Vec<Take>> {
        let n = name.trim().to_lowercase().replace([' ', '-'], "_");
        let (bird, winged) = (self.bird, self.winged());
        let all: Vec<&str> = if bird { match &*n { "fly" => vec!["flap"], "peck" => vec!["eat"], "death" => vec!["die"], "jump" => vec!["hop"], "sit" | "sleep" => vec!["perch"], n => vec![n] } } else { several(&n).map_or(vec![&*n], |v| v.to_vec()) };
        all.into_iter().map(|n| Ok(match n {
            "idle" if bird => self.idle_bird()?,
            "walk" if bird => self.go("walk", &STRUT)?,
            "run" if bird => self.go("run", &DASH)?,
            "flap" | "glide" if bird => self.fly(n)?,
            _ if bird => {
                let m = BIRD.iter().find(|m| m.name == n).ok_or_else(|| Error::not_found("move", name, bird_names().map(|n| n.0)))?;
                self.written(m.name, m.keys, m.round, Some(m.from))?
            }
            "idle" => self.idle()?,
            "walk" => self.go("walk", &WALK)?,
            "trot" => self.go("trot", &TROT)?,
            "sneak" => self.go("sneak", &SNEAK)?,
            "run" => self.go("run", &RUN)?,
            "flap" | "glide" if winged => self.fly(n)?,
            _ => {
                let own = if winged { WINGED } else { &[] };
                let m = own.iter().chain(MOVES).find(|m| m.name == n).ok_or_else(|| Error::not_found("move", name, names().map(|n| n.0).chain(["flap", "glide"].into_iter().chain(own.iter().map(|m| m.name)).filter(|_| winged))))?;
                self.written(m.name, m.keys, m.round, Some(m.from))?
            }
        })).collect()
    }

    /// One pose as a frame: the body where the numbers put it, the feet where they stand. `world` = how far the whole beast
    /// has gone, `feet` = where each foot is in the world of the clip and how it is pitched.
    fn draw(&self, p: &Pose, late: &Pose, feet: &[(Vec3, f32); 4], air: f32) -> Frame {
        let t = &self.tree;
        let h = self.high;
        let mut f = t.still();
        let turn = |d: [f32; 3]| Quat::from_rotation_z(d[2].to_radians()) * Quat::from_rotation_y(d[1].to_radians()) * Quat::from_rotation_x(d[0].to_radians());
        let share = |f: &mut Frame, bones: &[usize], d: [f32; 3]| bones.iter().for_each(|b| t.turn(f, *b, turn(d.map(|x| x / bones.len() as f32))));
        let mv: [f32; 3] = p.get("mv");
        t.turn(&mut f, self.hips, turn(p.get("hi")));
        share(&mut f, &self.spine, p.get("sp"));
        // the neck and the head stay as they look when the chest moves
        let mut j = t.joints(&f);
        let chest = t.turned(&j, *self.spine.last().unwrap_or(&self.hips));
        let keep = Quat::IDENTITY.slerp(chest.inverse(), 0.85 * (1.0 - air));
        let n = (self.neck.len() + self.head.is_some() as usize).max(1) as f32;
        let part = Quat::IDENTITY.slerp(keep, 1.0 / n);
        let nk: [f32; 3] = p.get("nk");
        for b in &self.neck { t.turn(&mut f, *b, part * turn(nk.map(|x| x / self.neck.len().max(1) as f32))) }
        // without a neck the head does it all
        let hd: [f32; 3] = p.get("hd");
        if let Some(b) = self.head { t.turn(&mut f, b, part * turn(if self.neck.is_empty() { [hd[0] + 0.6 * nk[0], hd[1] + nk[1], hd[2] + nk[2]] } else { hd })) }
        if let Some(b) = self.jaw { t.turn(&mut f, b, Quat::from_rotation_x(p.get::<1>("jw")[0].to_radians())) }
        let tl: [f32; 3] = late.get("tl");
        for (i, b) in self.tail.iter().enumerate() {
            let k = 1.0 / self.tail.len() as f32;
            let first = if i == 0 { 0.4 } else { 0.0 };
            t.turn(&mut f, *b, Quat::from_rotation_z((tl[1] * k * 1.6).to_radians()) * Quat::from_rotation_x((tl[0] * (k * 0.6 + first) + tl[2] * k * i as f32 * k * 2.0).to_radians()));
        }
        let er: [f32; 2] = late.get("er");
        for (s, ear) in self.ears.iter().enumerate() {
            if let Some(b) = ear.first() { t.turn(&mut f, *b, Quat::from_rotation_y((er[1] * if s == 0 { 1.0 } else { -1.0 }).to_radians()) * Quat::from_rotation_x(-er[0].to_radians())) }
        }
        self.wings(&mut f, p.get("wg"));
        f.moved = vec![(self.hips, vec3(mv[0], -mv[1], mv[2]) * h)];
        j = t.joints(&f);
        let body = |r: Vec3| t.carry(&j, self.hips, r);
        // what each foot wants, on the ground or with the body
        let goals: Vec<(Vec3, f32, Quat)> = self.legs.iter().zip(feet).map(|(l, (at, pitch))| {
            let carried = body(l.tip + (*at - l.tip) * 1.0);
            let q = Quat::IDENTITY.slerp(t.turned(&j, self.hips), air);
            (at.lerp(carried, air), *pitch, q)
        }).collect();
        for (l, (at, pitch, q)) in self.legs.iter().zip(goals) {
            let ankle_rest = l.foot.map_or(l.tip, |b| t.rest[b].at);
            let long = t.rest[l.lower].at.distance(t.rest[l.upper].at) + ankle_rest.distance(t.rest[l.lower].at);
            let hip = j[l.upper].at;
            let rolled = |more: f32| q * Quat::from_rotation_x((pitch + more).to_radians());
            // the toes stay flat while the foot rolls over them
            let flat = |more: f32| if more < 0.0 && pitch <= 0.0 { q * Quat::from_rotation_x(pitch.to_radians()) } else if pitch + more > 0.0 { q * Quat::from_rotation_x((pitch * 0.12 * (1.0 - air)).to_radians()) } else { rolled(more) };
            let ball = l.toes.map_or(l.tip, |b| t.rest[b].at);
            let ankle_at = |more: f32| at - flat(more) * (l.tip - ball) - rolled(more) * (ball - ankle_rest);
            let need = |more: f32| ankle_at(more).distance(hip) - 0.985 * long;
            // a leg that is too short lifts its heel behind the body and its toes before it
            let more = if need(0.0) <= 0.0 { 0.0 } else {
                let to = if need(2.0) < need(-2.0) { ROLL } else { -0.7 * ROLL };
                let (mut a, mut z) = (0.0, 1.0);
                if need(to) > 0.0 { to } else { for _ in 0..12 { let m = (a + z) / 2.0; if need(m * to) > 0.0 { a = m } else { z = m } } z * to }
            };
            let foot = rolled(more);
            let ankle = ankle_at(more);
            if let Some(b) = l.blade {
                // the shoulder blade goes along with the leg
                let d = q.inverse() * (ankle - j[l.upper].at);
                let ahead = (-d.y).atan2(-d.z).to_degrees().clamp(-50.0, 60.0);
                t.turn(&mut f, b, Quat::from_rotation_x((-0.28 * ahead).to_radians()));
                j = t.joints(&f);
            }
            let rest_pole = if l.front { Vec3::Y } else { Vec3::NEG_Y };
            t.reach(&mut f, &mut j, [l.upper, l.lower], ankle_rest, ankle, rest_pole, q * rest_pole);
            if let Some(b) = l.foot { t.aim(&mut f, &mut j, b, foot) }
            if let Some(b) = l.toes { t.aim(&mut f, &mut j, b, flat(more)) }
        }
        f
    }
    pub fn winged(&self) -> bool {
        !self.wings[0].is_empty() && !self.wings[1].is_empty()
    }
    /// How a wing of a beast is turned when it is folded and when it is open. Open as it was made, only higher or lower;
    /// folded like a Z above the back, the skin between its fingers hanging down beside the body.
    fn wing(&self, wing: &[usize], k: usize, out: f32, up: f32, more: f32) -> (Quat, Quat) {
        let t = &self.tree;
        let b = wing[k];
        let rest = (t.tail[b] - t.rest[b].at).normalize_or(Vec3::X * out);
        // what hangs on a folded wing hangs behind and below it
        let behind = |d: Vec3| vec3(0.0, d.z, -d.y);
        if !self.spread {
            let a = (up + more).to_radians();
            return (Quat::IDENTITY, basis(vec3(out * a.cos(), 0.1, a.sin()), Vec3::Y) * basis(rest, behind(rest)).inverse());
        }
        let arm = t.tail[*wing.last().unwrap()] - t.rest[wing[0]].at;
        let raised = arm.z.atan2(arm.x.abs()).to_degrees();
        let far = k as f32 / (wing.len().max(2) - 1) as f32;
        let [a, b, c] = [vec3(0.25, 0.93, 0.26), vec3(0.10, -0.70, 0.70), vec3(0.06, 0.97, -0.24)];
        let d = match wing.len() { 1 => vec3(0.2, 0.95, 0.15), 2 if k == 0 => a.lerp(b, 0.5), _ if far < 0.5 => a.lerp(b, far * 2.0), _ => b.lerp(c, far * 2.0 - 1.0) };
        let lean = Quat::from_rotation_y(-out * 12f32.to_radians());
        let d = vec3(out * d.x, d.y, d.z);
        (basis(lean * d, lean * behind(d)) * basis(rest, Vec3::Y).inverse(), Quat::from_rotation_y(-out * (up + more - raised).to_radians()))
    }
    /// Wings: how far open, how far up, and how much more the tips; degrees.
    fn wings(&self, f: &mut Frame, [open, up, tips]: [f32; 3]) {
        let t = &self.tree;
        for (s, wing) in self.wings.iter().enumerate() {
            let out = if s == 0 { 1.0 } else { -1.0 };
            let mut j = t.joints(f);
            let Some(body) = wing.first().and_then(|b| t.parent[*b]).map(|p| t.turned(&j, p)) else { continue };
            for (k, b) in wing.iter().enumerate() {
                let far = k as f32 / (wing.len().max(2) - 1) as f32;
                if !self.bird {
                    let (shut, wide) = self.wing(wing, k, out, up, tips * far);
                    t.aim(f, &mut j, *b, body * shut.slerp(wide, open.clamp(0.0, 1.0)));
                    continue;
                }
                let a = (up + tips * far).to_radians();
                let wide = vec3(out * a.cos(), -0.12 + 0.5 * far * far, a.sin());
                let shut = vec3(out * (0.3 - 0.24 * far), 0.95, -0.22 + 0.2 * far);
                let rest = (t.tail[*b] - t.rest[*b].at).normalize_or(Vec3::X * out);
                let arc = |to: Vec3| Quat::from_rotation_arc(rest, to.normalize());
                // a folded wing stands upright against the body
                let roll = |to: Vec3, deg: f32| Quat::from_axis_angle(to.normalize(), (deg * out).to_radians()) * arc(to);
                let q = roll(shut, if self.spread { 76.0 } else { 0.0 }).slerp(roll(wide, if self.spread { 0.0 } else { -76.0 }), open.clamp(0.0, 1.0));
                t.aim(f, &mut j, *b, body * q);
            }
        }
    }
    /// How far the worst foot is out of reach when the body stands as in `f`.
    fn short(&self, f: &Frame, feet: &[(Vec3, f32); 4]) -> f32 {
        let j = self.tree.joints(f);
        self.legs.iter().zip(feet).map(|(l, (at, _))| self.tree.carry(&j, l.toes.or(l.foot).unwrap_or(l.lower), l.tip).distance(*at)).fold(0.0, f32::max)
    }

    /// A foot that lies flat does not sink its heel, and none reaches into the ground before the body lands.
    fn raised(&self, feet: &mut [(Vec3, f32); 4], draw: impl Fn(&[(Vec3, f32); 4]) -> Frame) -> Frame {
        let mut f = draw(feet);
        for _ in 0..3 {
            let j = self.tree.joints(&f);
            let deep: Vec<f32> = self.legs.iter().map(|l| -self.tree.lowest(&j, |b| Some(b) == l.foot || Some(b) == l.toes)).collect();
            if !deep.iter().any(|d| *d > 0.0 && d.is_finite()) { break }
            for (at, d) in feet.iter_mut().zip(deep).filter(|(_, d)| d.is_finite()) { at.0.z += d.max(0.0) }
            f = draw(feet);
        }
        f
    }

    fn go(&self, name: &str, g: &Gait) -> Result<Take> {
        let h = self.high;
        let n = ((g.time * (h * self.tree.scale / 9.81).sqrt()).max(g.least) * self.fps).round().max(6.0) as usize;
        // a long body can take longer steps
        let mut stroke = g.stroke * h * (0.75 + 0.25 * (self.long / (1.2 * h)).clamp(0.6, 1.4));
        let mut way = stroke / g.duty;
        let wave = |u: f32, k: f32, at: f32| (TAU * k * (u - at)).cos();
        let mut low = g.low;
        // wings beat in a gallop, as often as wings of this size do, and not into the ground
        let beats = (n as f32 / self.fps / self.beat_time()).round().clamp(1.0, 3.0);
        let down = self.wings[0].first().map_or(0.0, |b| ((self.tree.rest[*b].at.z - 0.25 * h) / (0.5 * self.span)).clamp(0.0, 0.45).asin().to_degrees());
        let mut frames = vec![];
        for _ in 0..24 {
            frames.clear();
            let mut worst = 0.0f32;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let at = |u: f32| {
                    let mut p = Pose([0.0; COUNT]);
                    let hind = wave(u, 1.0, g.lands[0] + 0.5 * g.duty);
                    let (fx, rf, rh) = (g.flex[0] * wave(u, 1.0, g.flex[1]), g.rock[0], g.rock[1]);
                    let mut set = |k: &str, v: &[f32]| { let i = part(k); v.iter().enumerate().for_each(|(d, x)| p.0[i + d] = *x) };
                    let gallop = g.flex[0] > 0.0;
                    // hind lowest while the hind legs push, front lowest over the front legs
                    let front_low = 0.5 * (g.lands[2] + g.lands[3]) + 0.5 * g.duty;
                    let hind_low = 0.5 * (g.lands[0] + g.lands[1]) + 0.5 * g.duty;
                    let (hz, fz) = if gallop { (-rh * 0.5 * wave(u, 1.0, hind_low) + 0.0, -rf * wave(u, 1.0, front_low)) } else { (0.0, rf * wave(u, 2.0, 0.25 + 0.5 * g.duty)) };
                    let pitch = ((hz - fz) * h / self.long).atan().to_degrees();
                    set("mv", &[0.012 * wave(u, 1.0, 0.5 * g.duty) * (g.roll / 3.5), 0.0, -low + g.bob[1] * wave(u, g.bob[0], g.bob[2]) + hz]);
                    set("hi", &[pitch - 0.5 * fx, g.roll * wave(u, 1.0, 0.5 * g.duty), -g.yaw * wave(u, 1.0, g.lands[0])]);
                    set("sp", &[fx, -g.roll * wave(u, 1.0, 0.5 * g.duty) * 0.6, g.yaw * (wave(u, 1.0, g.lands[0]) + 0.8 * wave(u, 1.0, g.lands[2]))]);
                    let k = if gallop { 1.0 } else { 2.0 };
                    set("nk", &[g.neck + g.nod * wave(u, k, 0.12), 0.0, 0.4 * g.yaw * hind]);
                    set("hd", &[-0.5 * g.neck - 0.7 * g.nod * wave(u, k, 0.2), 0.0, 0.0]);
                    set("tl", &[g.tail[0] + g.tail[2] * wave(u, k, 0.3), g.tail[1] * wave(u, 1.0, 0.35), g.tail[2] * wave(u, k, 0.45)]);
                    set("er", &[g.ears + 0.6 * g.nod * wave(u, k, 0.3), 0.0]);
                    if gallop {
                        let (mid, far) = ((44.0 - down) / 2.0, (44.0 + down) / 2.0);
                        let (inner, outer) = (wave(u, beats, 0.0), wave(u, beats, 0.12 / beats));
                        set("wg", &[0.94 - 0.1 * wave(u, beats, 0.75 / beats), mid + far * inner, far * (outer - inner) + 4.0]);
                    }
                    p
                };
                let feet: [(Vec3, f32); 4] = std::array::from_fn(|k| {
                    let Some(l) = self.legs.get(k) else { return (Vec3::ZERO, 0.0) };
                    let v = (u - g.lands[k]).rem_euclid(1.0);
                    let push = if l.front { 24.0 } else { 34.0 } * (g.stroke / 0.8);
                    let (y, z, pitch) = if v <= g.duty {
                        let s = v / g.duty;
                        (s - 0.5, 0.0, push * smoothstep(0.55, 1.0, s).powf(1.4) - 6.0 * (1.0 - smoothstep(0.0, 0.15, s)))
                    } else {
                        let w = (v - g.duty) / (1.0 - g.duty);
                        // off with the speed of the ground, back again before it lands
                        let speed = (1.0 - g.duty) / g.duty;
                        let (w2, w3) = (w * w, w * w * w);
                        let y = 0.5 * (2.0 * w3 - 3.0 * w2 + 1.0) + 0.55 * speed * (w3 - 2.0 * w2 + w) - 0.5 * (3.0 * w2 - 2.0 * w3) + 0.45 * speed * (w3 - w2);
                        let fold = if l.front { 74.0 } else { 58.0 } * (0.5 + g.lift);
                        (y, g.lift * (if l.front { 1.0 } else { 0.85 }) * (PI * w.powf(0.85)).sin().max(0.0), push * (1.0 - smoothstep(0.0, 0.5, w)) + fold * (PI * w.powf(0.8)).sin().max(0.0) * (1.0 - smoothstep(0.55, 0.95, w)) - 6.0 * smoothstep(0.7, 1.0, w))
                    };
                    // feet of a runner come under the body; a front leg reaches further ahead
                    let narrow = if g.duty < 0.5 { 0.65 } else { 0.85 };
                    (vec3(l.tip.x * narrow, l.tip.y + (y - if l.front { 0.04 } else { 0.0 }) * stroke, l.tip.z + z * h), pitch)
                });
                let mut feet = feet;
                let mut f = self.raised(&mut feet, |feet| self.draw(&at(u), &at(u - 0.04), feet, 0.0));
                worst = worst.max(self.short(&f, &feet));
                f.at = vec3(0.0, -way * u, 0.0);
                frames.push(f);
            }
            if worst < 0.003 * h { break }
            // short legs take shorter steps rather than creep
            if low < g.low + 0.025 { low += (0.9 * worst / h).clamp(0.004, 0.012) } else { stroke *= 0.95; way = stroke / g.duty }
        }
        // a foot that comes down rolled is turned that way already in the air, not all at once
        for (k, l) in self.legs.iter().enumerate() {
            let stands = |i: usize| ((i % n) as f32 / n as f32 - g.lands[k]).rem_euclid(1.0) <= g.duty;
            let feet: Vec<usize> = [l.foot, l.toes].into_iter().flatten().collect();
            for i in (0..n).filter(|i| stands(*i) && !stands(i + n - 1)) {
                // only where it would jump
                let jump = feet.iter().map(|b| frames[i].turn[*b].angle_between(frames[(i + n - 1) % n].turn[*b]).to_degrees()).fold(0.0, f32::max);
                for (back, w) in [(1, 0.6), (2, 0.25)].into_iter().filter(|b| !stands(i + n - b.0)) {
                    let w = w * smoothstep(18.0, 34.0, jump);
                    for b in &feet { let to = frames[i].turn[*b]; let f = &mut frames[(i + n - back) % n]; f.turn[*b] = f.turn[*b].slerp(to, w) }
                }
            }
            for b in &feet { frames[n].turn[*b] = frames[0].turn[*b] }
        }
        self.finish(name, frames, true, vec![])
    }

    /// Where the feet are at rest.
    fn stands(&self) -> [(Vec3, f32); 4] {
        std::array::from_fn(|k| (self.legs.get(k).map_or(Vec3::ZERO, |l| l.tip), 0.0))
    }
    /// A bird does not turn its head, it puts it somewhere else.
    fn idle_bird(&self) -> Result<Take> {
        let n = (3.2 * self.fps).round() as usize;
        let looks = [(0.0f32, [0.0f32, 0.0, 0.0]), (0.13, [4.0, 6.0, 34.0]), (0.3, [-6.0, -8.0, 22.0]), (0.44, [10.0, 10.0, -30.0]), (0.62, [-4.0, 16.0, -38.0]), (0.8, [2.0, 0.0, 0.0])];
        let quick = 0.09 / 3.2;
        let feet = self.stands();
        let at = |u: f32| {
            let u = u.rem_euclid(1.0);
            let mut p = Pose([0.0; COUNT]);
            let i = looks.iter().rposition(|l| l.0 <= u).unwrap_or(0);
            let (a, b) = (looks[(i + looks.len() - 1) % looks.len()].1, looks[i].1);
            let w = smoothstep(0.0, 1.0, (u - looks[i].0) / quick);
            let look: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * w);
            let w = |k: f32, a: f32| (TAU * (k * u + a)).sin();
            let bump = |a: f32, l: f32| { let d = (u - a).rem_euclid(1.0) / l; if d < 1.0 { (PI * d).sin().powi(2) } else { 0.0 } };
            let mut set = |k: &str, v: &[f32]| { let i = part(k); v.iter().enumerate().for_each(|(d, x)| p.0[i + d] = *x) };
            set("mv", &[0.02 * w(1.0, 0.0), 0.0, -0.03 + 0.012 * w(3.0, 0.0)]);
            set("hi", &[1.5 * w(3.0, 0.1), 1.5 * w(1.0, 0.0), 0.0]);
            set("nk", &[0.3 * look[0] + 2.0 * w(3.0, -0.1), 0.0, 0.3 * look[2]]);
            set("hd", &[0.7 * look[0], look[1], 0.7 * look[2]]);
            // a flick of the tail, a shrug of the wings
            set("tl", &[16.0 * bump(0.5, 0.06) + 12.0 * bump(0.56, 0.06), 10.0 * bump(0.52, 0.1), 0.0]);
            set("wg", &[0.09 * bump(0.68, 0.08) + 0.05 * bump(0.74, 0.07), 0.0, 0.0]);
            p
        };
        let frames = (0..=n).map(|i| { let u = i as f32 / n as f32; self.draw(&at(u), &at(u - 0.01), &feet, 0.0) }).collect();
        self.finish("idle", frames, true, vec![])
    }
    /// In the air: the wings carry the body, so it rises while they go down.
    fn fly(&self, name: &str) -> Result<Take> {
        self.beat(name, self.flight()?)
    }
    /// Large wings beat slowly, seconds.
    fn beat_time(&self) -> f32 {
        (0.42 * (self.span * self.tree.scale).powf(0.6)).clamp(0.2, 1.1)
    }
    fn beat(&self, name: &str, lift: f32) -> Result<Take> {
        let flap = name == "flap";
        let time = if flap { self.beat_time() } else { 2.6 };
        let n = (time * self.fps).round().max(8.0) as usize;
        // just so high that the wings beat free of the ground: the game moves it up and down
        let (h, s) = (self.high, self.span / self.high);
        let at = |u: f32| {
            let u = u.rem_euclid(1.0);
            let mut p = Pose([0.0; COUNT]);
            let mut set = |k: &str, v: &[f32]| { let i = part(k); v.iter().enumerate().for_each(|(d, x)| p.0[i + d] = *x) };
            let w = |k: f32, a: f32| (TAU * (k * u + a)).sin();
            // 0 = up, down takes a little longer than up
            let beat = |u: f32| { let u = u.rem_euclid(1.0); let v = if u < 0.56 { u / 0.56 * 0.5 } else { 0.5 + (u - 0.56) / 0.44 * 0.5 }; (TAU * v).cos() };
            let rises = |u: f32| { let u = u.rem_euclid(1.0); if u > 0.56 { (PI * (u - 0.56) / 0.44).sin() } else { 0.0 } };
            if flap {
                let (inner, outer) = (beat(u), beat(u - 0.13));
                set("mv", &[0.0, 0.0, 0.035 * s * -beat(u + 0.22)]);
                set("hi", &[-5.0 + 3.0 * beat(u + 0.1), 0.0, 0.0]);
                set("nk", &[5.0 - 3.0 * beat(u + 0.05), 0.0, 0.0]);
                set("hd", &[3.0 - 2.0 * beat(u + 0.02), 0.0, 0.0]);
                set("tl", &[-4.0 + 7.0 * beat(u - 0.2), 0.0, 5.0 * beat(u - 0.3)]);
                // on the way up the hand folds and hangs
                set("wg", &[1.0 - 0.2 * rises(u), 6.0 + 38.0 * inner, 30.0 * outer - 38.0 * inner + 10.0 - 34.0 * rises(u - 0.04)]);
            } else {
                set("mv", &[0.03 * w(1.0, 0.0), 0.0, 0.03 * s * w(1.0, 0.1)]);
                set("hi", &[-3.0 + 1.2 * w(1.0, 0.3), 4.5 * w(1.0, 0.0), 0.0]);
                set("nk", &[3.0, -2.0 * w(1.0, 0.0), 3.0 * w(1.0, -0.1)]);
                set("hd", &[2.0, -2.0 * w(1.0, 0.0), 5.0 * w(1.0, -0.12)]);
                set("tl", &[2.0 * w(1.0, 0.5), 5.0 * w(1.0, 0.45), 2.0 * w(2.0, 0.1)]);
                set("wg", &[1.0, 8.0 + 1.6 * w(2.0, 0.2), 7.0 + 3.0 * w(3.0, 0.0)]);
            }
            // legs along the body
            for k in ["bl", "br"] { set(k, &[-0.02, -0.55, 0.5, 70.0]) }
            for k in ["fl", "fr"] { set(k, &[-0.03, -0.12, 0.45, 70.0]) }
            p
        };
        let frames = (0..=n).map(|i| {
            let u = i as f32 / n as f32;
            let p = at(u);
            let feet = std::array::from_fn(|k| self.legs.get(k).map_or((Vec3::ZERO, 0.0), |l| { let v: [f32; 4] = p.get(["bl", "br", "fl", "fr"][k]); (l.tip + vec3(v[0] * if l.side == 0 { 1.0 } else { -1.0 }, -v[1], v[2]) * h, v[3]) }));
            let mut f = self.draw(&p, &at(u - 0.05), &feet, 1.0);
            // about ten of its own lengths a second
            if flap { f.at = vec3(0.0, -4.5 * self.span * time.sqrt() * u, 0.0) } else { f.at = vec3(0.0, -7.0 * self.span * u, 0.0) }
            f
        }).collect();
        let marks = if flap { vec![Beat { at: 0.0, what: "wings_down".into() }] } else { vec![] };
        let mut t = Take { name: name.into(), frames, loops: false, marks, notes: vec![] };
        for f in &mut t.frames { f.moved[0].1.z += lift * h }
        t.close();
        Ok(t)
    }
    /// How far above its standing height it flies, own heights: the wings at their lowest stay clear of the ground.
    fn flight(&self) -> Result<f32> {
        let t = self.beat("flap", 0.0)?;
        let low = t.frames.iter().map(|f| self.tree.lowest(&self.tree.joints(f), |_| true)).fold(f32::MAX, f32::min);
        Ok((0.12 - low / self.high).max(0.0))
    }

    fn idle(&self) -> Result<Take> {
        let n = (3.6 * self.fps).round() as usize;
        let feet = self.stands();
        let at = |u: f32| {
            let mut p = Pose([0.0; COUNT]);
            let w = |k: f32, a: f32| (TAU * (k * u + a)).sin();
            let bump = |a: f32, l: f32| { let d = (u - a).rem_euclid(1.0) / l; if d < 1.0 { (PI * d).sin().powi(2) } else { 0.0 } };
            let mut set = |k: &str, v: &[f32]| { let i = part(k); v.iter().enumerate().for_each(|(d, x)| p.0[i + d] = *x) };
            set("mv", &[0.018 * w(1.0, 0.0), 0.0, -0.02 + 0.007 * w(2.0, 0.0)]);
            set("hi", &[0.0, 1.2 * w(1.0, 0.0), 0.8 * w(1.0, 0.1)]);
            set("sp", &[1.2 * w(2.0, 0.05), 0.0, -1.0 * w(1.0, 0.1)]);
            set("nk", &[2.0 * w(2.0, -0.1) + 2.0 * w(1.0, 0.3), 0.0, 7.0 * w(1.0, -0.12)]);
            set("hd", &[1.5 * w(2.0, -0.2), 2.0 * w(1.0, 0.2), 9.0 * w(1.0, -0.18)]);
            set("tl", &[3.0 * w(1.0, 0.4), 26.0 * w(2.0, 0.0), 6.0 * w(2.0, 0.2)]);
            set("er", &[22.0 * bump(0.3, 0.07) + 16.0 * bump(0.39, 0.06), 10.0 * bump(0.3, 0.07)]);
            set("wg", &[0.07 * bump(0.6, 0.1) + 0.04 * bump(0.69, 0.08), 0.0, 0.0]);
            p
        };
        let frames = (0..=n).map(|i| { let u = i as f32 / n as f32; self.draw(&at(u), &at(u - 0.02), &feet, 0.0) }).collect();
        self.finish("idle", frames, true, vec![])
    }

    /// A clip from keys in words.
    pub fn written(&self, name: &str, text: &str, round: bool, from: Option<&str>) -> Result<Take> {
        let lift = if [text, from.unwrap_or("")].iter().any(|t| t.contains("HIGH")) { self.flight()? } else { 0.0 };
        let fill = |t: &str| {
            let t = t.replace("SIT", SIT).replace("LIE", LIE).replace("FLY", FLY).replace("POUNCE", &self.pounce());
            // HIGH+.3 = so much above the height it flies at, HIGH*.5 = halfway up
            let mut parts = t.split("HIGH");
            let first = parts.next().unwrap_or("").to_string();
            parts.fold(first, |all, p| { let n = p.strip_prefix(['+', '*']).map_or(0, |q| 1 + q.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(q.len())); let by = p[n.min(1)..n].parse::<f32>(); format!("{all}{:.3}{}", if p.starts_with('*') { lift * by.unwrap_or(1.0) } else { lift + by.unwrap_or(0.0) }, &p[n..]) })
        };
        let unit = (self.high * self.tree.scale / 0.5).powf(0.3).clamp(0.7, 1.5);
        let (said, marks) = read(&fill(text), round.then_some(3), None, unit)?;
        if said.is_empty() { return Err(Error::invalid(format!("the move \"{name}\" has no keys"))) }
        let still = Pose([0.0; COUNT]);
        let mut now = still.clone();
        if let Some(t) = from { now.add(&fill(t))? }
        let start = now.clone();
        let mut keys: Vec<Key<Pose>> = vec![];
        for (at, ease, what) in said {
            if what == "." { let go: [f32; 3] = now.get("go"); now = still.clone(); let i = part("go"); now.0[i..i + 3].copy_from_slice(&go) } else { now.add(&what)? }
            keys.push(Key { at, ease, pose: Some(now.clone()) });
        }
        let once = keys.last().unwrap().at / if round { 3.0 } else { 1.0 };
        let n = (once * self.fps).round().max(1.0) as usize;
        let fit = n as f32 / self.fps / once;
        keys.iter_mut().for_each(|k| k.at *= fit);
        let end = keys.last().unwrap().at;
        let pick = |k: isize| if k < 0 { &start } else { keys[k as usize].pose.as_ref().unwrap() };
        let go = |p: &Pose| { let g: [f32; 3] = p.get("go"); (vec3(g[0], -g[1], 0.0) * self.high, g[2].to_radians()) };
        // body first, then head, then ears, then the tail
        let lag = |i: usize| { let p = PARTS.iter().scan(0, |s, p| { *s += p.1; Some((*s, p.0)) }).find(|p| i < p.0).unwrap().1; match p { "mv" | "hi" | "go" | "air" => 0.0, "sp" => 0.015, "nk" => 0.03, "hd" => 0.05, "jw" => 0.0, "er" => 0.08, "tl" => 0.09, _ => 0.0 } };
        let at = |t: f32| {
            let mut p = still.clone();
            for i in 0..COUNT {
                let l = if round { lag(i) } else { lag(i) * (1.0 - smoothstep(end - 0.25, end, t)) };
                let (a, b, e) = between(&keys, (t - l).max(0.0), 1.0);
                let (a, b) = (pick(a).0[i], pick(b as isize).0[i]);
                p.0[i] = a + (b - a) * e;
            }
            p
        };
        let total = if round { 3 * n } else { n };
        let feet_of = |p: &Pose, k: usize| {
            let l = &self.legs[k];
            let v: [f32; 4] = p.get(["bl", "br", "fl", "fr"][k]);
            let (g, w) = go(p);
            let out = if l.side == 0 { 1.0 } else { -1.0 };
            let own = l.tip + vec3(v[0] * out, -v[1], v[2]) * self.high;
            (g + Quat::from_rotation_z(w) * own, own, v[3])
        };
        // who eats bends down until the mouth is there: first the neck, and only if that is too short the chest
        let neck = self.neck.first().zip(self.head).map_or(0.0, |(n, h)| { let d = self.tree.rest[h].at - self.tree.rest[*n].at; (d.z.atan2(-d.y).to_degrees() - 22.0).clamp(0.0, 50.0) });
        let mut bow = 0.0f32;
        if let (Some(h), "eat", false) = (self.head, name, self.bird) {
            let mouth = |k: f32| { let mut q = start.clone(); Self::bow(&mut q, k, neck); let j = self.tree.joints(&self.draw(&q, &q, &std::array::from_fn(|k| if k < self.legs.len() { let f = feet_of(&start, k); (f.0, f.2) } else { (Vec3::ZERO, 0.0) }), 0.0)); (self.tree.lowest(&j, |b| b == h || Some(b) == self.jaw) - 0.01 * self.high).min(self.tree.carry(&j, h, self.tree.tail[h]).z - 0.05 * self.tree.size) };
            if mouth(0.0) > 0.0 { let (mut a, mut b) = (0.0, 2.0); for _ in 0..9 { let m = (a + b) / 2.0; if mouth(m) > 0.0 { a = m } else { b = m } } bow = a }
        }
        let mut frames = vec![];
        for i in 0..=total {
            let t = i as f32 / self.fps;
            let mut p = at(t);
            Self::bow(&mut p, bow, neck);
            let (g, w) = go(&p);
            let (a, b, _) = between(&keys, t, 0.0);
            let (pa, pb) = (pick(a), pick(b as isize));
            let from = if a < 0 { 0.0 } else { keys[a as usize].at };
            let u = ((t - from) / (keys[b].at - from).max(1e-3)).clamp(0.0, 1.0);
            let air = p.get::<1>("air")[0].clamp(0.0, 1.0);
            let flies = pa.get::<1>("air")[0] + pb.get::<1>("air")[0] > 0.0;
            let feet: [(Vec3, f32); 4] = std::array::from_fn(|k| {
                if k >= self.legs.len() { return (Vec3::ZERO, 0.0) }
                let own = |at: Vec3| Quat::from_rotation_z(-w) * (at - g);
                let ((wa, oa, ta), (wb, ob, tb)) = (feet_of(pa, k), feet_of(pb, k));
                if flies { let (_, _, e) = between(&keys, t, 0.0); return (oa.lerp(ob, e), ta + (tb - ta) * e) }
                let d = (wa - wb).truncate().length();
                // one after the other: across
                let late = if k == 1 || k == 2 { 0.3 } else { 0.0 };
                let e = smoothstep(late, late + 0.68, u);
                let step = if d > 0.03 * self.high { (0.35 * d).min(0.12 * self.high) * (PI * e).sin() } else { 0.0 };
                (own(wa.lerp(wb, e)) + Vec3::Z * step, ta + (tb - ta) * e)
            });
            let mut feet = feet;
            if flies {
                // a foot near the ground is where it jumped off or where it lands: it lifts first and goes then
                let (_, _, e) = between(&keys, t, 0.0);
                let falls = [pa, pb].iter().any(|p| p.get::<3>("hi")[1].abs() > 40.0);
                let j = self.tree.joints(&self.draw(&p, &p, &feet, air));
                let goal = |at: Vec3| at.lerp(self.tree.carry(&j, self.hips, at), air);
                for (k, l) in self.legs.iter().enumerate() {
                    let d = feet_of(pa, k).0.distance(feet_of(pb, k).0);
                    let place = if falls {
                        // whoever falls on its side draws the feet up
                        let to = goal(feet[k].0) + Vec3::Z * (0.3 * self.high * (pb.get::<3>("hi")[1] - pa.get::<3>("hi")[1]).abs().to_radians().min(1.0) + 0.2 * d) * (PI * e).sin().max(0.0);
                        for _ in 0..6 { let miss = to - goal(feet[k].0); feet[k].0 += miss }
                        continue
                    } else if pa.get::<1>("air")[0] < 0.5 { feet_of(pa, k).0 } else if pb.get::<1>("air")[0] < 0.5 { feet_of(pb, k).0 } else {
                        // in the middle of the flight no foot is under the ground
                        let to = goal(feet[k].0);
                        let to = to.with_z(to.z.max(l.tip.z + 0.05 * self.high));
                        for _ in 0..6 { let miss = to - goal(feet[k].0); feet[k].0 += miss }
                        continue
                    };
                    let place = Quat::from_rotation_z(-w) * (place - g);
                    let mut to = goal(feet[k].0);
                    // as long as it is far from there it stays up
                    let far = (to - place).truncate().length();
                    to.z = to.z.max(feet[k].0.z).max(l.tip.z + (0.5 * far).min(0.12 * self.high));
                    let near = 1.0 - smoothstep(0.02, 0.14, (to.z - l.tip.z) / self.high);
                    to = to.lerp(place.with_z(to.z), near);
                    for _ in 0..6 { let miss = to - goal(feet[k].0); feet[k].0 += miss }
                }
            }
            let p_side = p.get::<3>("hi")[1].abs();
            let mut f = self.raised(&mut feet, |feet| self.sized(p.clone(), feet, air));
            // a bird bows only until its beak is on the ground
            if let (Some(h), "eat", true) = (self.head, name, self.bird) {
                let beak = |f: &Frame| self.tree.lowest(&self.tree.joints(f), |b| b == h || Some(b) == self.jaw);
                if beak(&f) < 0.0 {
                    let with = |k: f32| { let mut q = p.clone(); for w in ["hi", "nk"] { q.0[part(w)] *= k } self.sized(q, &feet, air) };
                    let (mut a, mut b) = (0.0f32, 1.0f32);
                    for _ in 0..8 { let m = (a + b) / 2.0; if beak(&with(m)) < 0.0 { b = m } else { a = m } }
                    f = with(a);
                }
            }
            // who lies puts the front feet so far ahead that the elbows are on the ground too
            if air == 0.0 && !self.bird {
                let elbows = |f: &Frame| { let j = self.tree.joints(f); [2, 3].map(|k| self.legs.get(k).map_or(0.0, |l| self.tree.lowest(&j, |b| b == l.lower || b == l.upper))) };
                let ahead = |k: [f32; 2]| { let mut q = feet; for s in 0..2 { q[2 + s].0.y -= 0.7 * self.high * k[s] } q };
                let least = -0.008 * self.high;
                let deep = elbows(&f).map(|z| z < least);
                if deep.contains(&true) {
                    let (mut a, mut b) = ([0.0f32; 2], [1.0f32; 2]);
                    for _ in 0..9 {
                        let m = [0, 1].map(|s| (a[s] + b[s]) / 2.0);
                        let z = elbows(&self.sized(p.clone(), &ahead(m), air));
                        for s in 0..2 { if z[s] < least { a[s] = m[s] } else { b[s] = m[s] } }
                    }
                    f = self.sized(p, &ahead([0, 1].map(|s| if deep[s] { b[s] } else { 0.0 })), air);
                }
            }
            (f.at, f.yaw) = (g, w);
            self.on_ground(&mut f, air, if self.winged() && !self.bird { 0.0 } else { smoothstep(50.0, 80.0, p_side) });
            frames.push(f);
        }
        let frames = if round { frames[n..=2 * n].to_vec() } else { frames };
        let base = Affine3A::from_rotation_translation(Quat::from_rotation_z(frames[0].yaw), frames[0].at).inverse();
        let yaw = frames[0].yaw;
        let frames = frames.into_iter().map(|f| Frame { at: base.transform_point3(f.at), yaw: f.yaw - yaw, ..f }).collect();
        let marks = marks.into_iter().map(|m| ((m.0 * fit * self.fps).round(), m.1)).filter(|m| !round || (m.0 as usize) < n).map(|m| Beat { at: m.0, what: m.1 }).collect();
        self.finish(name, frames, round, marks)
    }
    /// Down in front, half a body length ahead with the jaws open, a shake, and back.
    fn pounce(&self) -> String {
        let l = (0.95 * self.long / self.high).clamp(0.7, 1.6);
        let [far, half, front, hind] = [l, 0.5 * l, l + 0.12, l - 0.05];
        format!(".3~ mv:0,-.26,-.24 hi:5,0,0 sp:6,0,0 nk:-14,0,0 hd:8,0,0 er:55,0 tl:26,0,0 jw:5 wg:.6,40,0 ; [ .07~ hi:5,0,4 ; .07~ hi:5,0,-4 ]x2 ; \
            .13< air mv:0,{half:.2},.34 hi:-14,0,0 sp:-12,0,0 nk:-10,0,0 hd:-12,0,0 jw:42 ff:0,.5,.2,30 bb:0,-.45,.05,60 tl:-6,0,0 wg:1,6,0 !leap ; \
            .1> ground mv:0,{far:.2},-.2 hi:9,0,0 sp:6,0,0 nk:34,0,0 hd:-6,0,0 jw:0 ff:.05,{front:.2},0,0 bb:.03,{hind:.2},0,8 tl:24,0,0 wg:.8,44,0 !hit ; \
            .09~ nk:28,0,-14 hd:0,-10,0 ; .09~ nk:28,0,14 hd:0,10,0 ; .1~ mv:0,{far:.2},-.24 nk:14,0,0 hd:0,0,0 ; \
            .13< air mv:0,{half:.2},.16 hi:4,0,0 sp:0,0,0 ff:0,.1,.1,20 bb:0,.1,.1,20 nk:0,0,0 wg:.8,14,0 ; .11> ground mv:0,0,-.16 al:0,0,0,0 hi:3,0,0 nk:8,0,0 tl:0,0,0 wg:.4,20,0 ; .34~ .")
    }
    fn bow(p: &mut Pose, k: f32, neck: f32) {
        let (n, c) = (k.min(1.0) * neck, (k - 1.0).max(0.0));
        for (part_of, i, d) in [("nk", 0, n), ("hd", 0, -n), ("mv", 1, -0.06 * c), ("mv", 2, -0.12 * c), ("hi", 0, 36.0 * c), ("fl", 0, 0.16 * c), ("fr", 0, 0.16 * c), ("fl", 1, 0.14 * c), ("fr", 1, 0.14 * c)] { p.0[part(part_of) + i] += d }
    }
    /// A pose for this body: with short legs the chest comes down until the front feet reach the ground.
    fn sized(&self, p: Pose, feet: &[(Vec3, f32); 4], air: f32) -> Frame {
        let f = self.draw(&p, &p, feet, air);
        let lift = p.get::<3>("hi")[0];
        if self.bird || air > 0.0 || lift >= 0.0 { return f }
        let least = 0.012 * self.high;
        let front = |f: &Frame| { let j = self.tree.joints(f); self.legs.iter().zip(feet).filter(|(l, _)| l.front).map(|(l, (at, _))| self.tree.carry(&j, l.toes.or(l.foot).unwrap_or(l.lower), l.tip).distance(*at)).fold(0.0, f32::max) };
        if front(&f) <= least { return f }
        let with = |k: f32| { let mut q = p.clone(); q.0[part("hi")] = lift * k; self.draw(&q, &q, feet, air) };
        let (mut a, mut b) = (0.0f32, 1.0f32);
        for _ in 0..8 { let m = (a + b) / 2.0; if front(&with(m)) <= least { a = m } else { b = m } }
        with(a)
    }
    /// A tail or a wing that would hang into the ground lies on it, a leg with its own flesh, which gives way a little.
    fn lay(&self, f: &mut Frame, chain: &[usize], behind: f32, leg: bool) {
        let t = &self.tree;
        let mut j = t.joints(f);
        let deep = -t.lowest(&j, |b| chain.contains(&b));
        if deep <= 0.0 { return }
        let back = (t.turned(&j, self.hips) * Vec3::Y).with_z(0.0).normalize_or(Vec3::Y);
        for (k, &b) in chain.iter().enumerate() {
            let spare = if !leg { deep.min(0.01 * t.size) } else { [-0.014, 0.0, 0.012][k.min(2)] * t.size };
            for _ in 0..16 {
                let Some(p) = t.hull[b].iter().chain(t.edge[b].iter().filter(|_| !leg)).map(|p| t.carry(&j, b, *p)).min_by(|a, b| a.z.total_cmp(&b.z)).filter(|p| p.z < spare) else { break };
                let r = p - j[b].at;
                let flat = r.truncate().length().max(0.03 * t.size);
                // up and away behind, also when it hangs straight down: from one picture to the next it does not change sides
                let axis = (r.with_z(0.0) + back * behind * r.length()).cross(Vec3::Z).normalize_or(Vec3::NEG_X);
                let q = Quat::from_axis_angle(axis, ((spare - p.z) / flat).min(0.4)) * t.turned(&j, b);
                t.aim(f, &mut j, b, q);
            }
        }
    }
    /// The body lies on the ground, never in it. `side`: how much it lies on its side; then trunk and cheek rest there, and
    /// not an ear or a paw.
    fn on_ground(&self, f: &mut Frame, air: f32, side: f32) {
        let t = &self.tree;
        let feet: Vec<usize> = self.legs.iter().flat_map(|l| [l.foot, l.toes]).flatten().collect();
        let soft = |b: usize| self.tail.contains(&b) || self.wings.iter().chain(&self.ears).any(|w| w.contains(&b));
        if side <= 0.0 {
            let low = t.lowest(&t.joints(f), |b| !feet.contains(&b) && !soft(b));
            if low < 0.0 && air > 0.5 { f.moved[0].1.z -= low }
            return
        }
        let trunk: Vec<usize> = [self.hips].into_iter().chain(self.spine.iter().copied()).chain(self.legs.iter().filter_map(|l| l.blade)).collect();
        // hips and shoulders both touch it
        for _ in 0..3 {
            let mut j = t.joints(f);
            let Some(chest) = self.legs.iter().find(|l| l.front).map(|l| (j[l.blade.unwrap_or(l.upper)].at - j[self.hips].at).with_z(0.0)) else { break };
            // the thigh takes some of the skin of the hips with it
            let rear = t.lowest(&j, |b| b == self.hips) + 0.014 * t.size;
            let by = (rear - t.lowest(&j, |b| b != self.hips && trunk.contains(&b))) / chest.length().max(0.1 * t.size);
            if by.abs() > 1.0 { break }
            let q = Quat::from_axis_angle(chest.cross(Vec3::Z).normalize_or(Vec3::X), by * side) * t.turned(&j, self.hips);
            t.aim(f, &mut j, self.hips, q);
        }
        let low = t.lowest(&t.joints(f), |b| trunk.contains(&b));
        f.moved[0].1.z -= if low < 0.0 { low } else { low * side } + 0.006 * t.size * side;
        for l in &self.legs { self.lay(f, &[Some(l.upper), Some(l.lower), l.foot, l.toes].into_iter().flatten().collect::<Vec<_>>(), 0.0, true) }
        // the neck gives way until the cheek is on the ground, or bends up until it is not in it
        let Some(head) = self.head else { return };
        let bent: Vec<usize> = self.neck.iter().copied().chain([head]).collect();
        let on = [Some(head), self.jaw];
        for _ in 0..12 {
            let mut j = t.joints(f);
            let low = on.iter().flatten().flat_map(|b| t.hull[*b].iter().map(|p| t.carry(&j, *b, *p)).collect::<Vec<_>>()).min_by(|a, b| a.z.total_cmp(&b.z));
            let Some(p) = low.filter(|p| p.z.abs() > 0.004 * t.size) else { break };
            for b in &bent {
                let r = p - j[*b].at;
                let by = (-p.z / r.truncate().length().max(0.05 * t.size) / bent.len() as f32).clamp(-0.25, 0.25) * if p.z > 0.0 { side } else { 1.0 };
                let q = Quat::from_axis_angle(r.with_z(0.0).cross(Vec3::Z).normalize_or(Vec3::X), by) * t.turned(&j, *b);
                t.aim(f, &mut j, *b, q);
            }
        }
    }

    fn finish(&self, name: &str, frames: Vec<Frame>, loops: bool, mut marks: Vec<Beat>) -> Result<Take> {
        let mut t = Take { name: name.into(), frames, loops: false, marks: vec![], notes: vec![] };
        if loops { t.close(); }
        for f in &mut t.frames {
            self.lay(f, &self.tail, 0.6, false);
            for w in self.wings.iter().chain(&self.ears) { self.lay(f, w, 0.0, false) }
            if name == "die" && self.winged() && !self.bird { let v: Vec<usize> = self.neck.iter().copied().chain(self.head).collect(); self.lay(f, &v, 0.0, false) }
        }
        for (k, what) in ["left_hind_foot", "right_hind_foot", "left_front_foot", "right_front_foot"].into_iter().enumerate() {
            let Some(l) = self.legs.get(k) else { continue };
            let what = if self.legs.len() == 2 { ["left_foot", "right_foot"][k] } else { what };
            let b = l.toes.or(l.foot).unwrap_or(l.lower);
            let low: Vec<f32> = t.frames.iter().map(|x| self.tree.carry(&self.tree.joints(x), b, l.tip).z - l.tip.z).collect();
            marks.extend(landings(&standing(&low, self.high), loops).into_iter().map(|i| Beat { at: i as f32, what: what.into() }));
        }
        marks.sort_by(|a, b| a.at.total_cmp(&b.at));
        t.marks = marks;
        Ok(t)
    }
    /// How far the feet slide while they stand, own lengths; for the check.
    pub fn slides(&self, t: &Take) -> f32 {
        self.legs.iter().map(|l| {
            let b = l.toes.or(l.foot).unwrap_or(l.lower);
            let p: Vec<Vec3> = t.frames.iter().map(|x| self.tree.carry(&placed(&self.tree.joints(x), x), b, l.tip)).collect();
            slide(&p, &standing(&p.iter().map(|p| p.z - l.tip.z).collect::<Vec<_>>(), self.high))
        }).fold(0.0, f32::max)
    }
}
#[allow(unused_imports)]
use Ease as _;
