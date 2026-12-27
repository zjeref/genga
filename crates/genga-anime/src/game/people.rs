//! Clips for everything that stands on two legs and has two arms: people, goblins, robots, cats in armour.

use super::*;
use super::arms::{Wish, between_ways, free_hand};
use super::falls::Fall;
use crate::{act::*, motion::*};

/// A way to move: how it stands, walks and runs, and how much time and room everything takes.
pub struct Style {
    pub name: &'static str,
    pub about: &'static str,
    /// how it stands: see [`Posture`]
    stand: &'static str,
    walk: &'static str,
    run: &'static str,
    /// longer or shorter than neutral
    time: f32,
    /// how far everything swings
    big: f32,
}
const fn s(name: &'static str, about: &'static str, time: f32, big: f32, walk: &'static str, run: &'static str, stand: &'static str) -> Style {
    Style { name, about, stand, walk, run, time, big }
}
pub const STYLES: &[Style] = &[
    s("neutral", "upright, calm", 1.0, 1.0, "neutral", "run", "mv:0,0,-.012 hi:1,0,0 sp:1,0,0 hd:0,0,0 af:.03,0,10,0 aa:8,4,0,16 ah:relaxed as:0,0"),
    s("goblin", "bent, bow-legged, long arms, always about to grab something", 0.88, 1.2, "goblin", "scurry", "mv:0,-.04,-.13 hi:16,0,0 sp:19,0,0 hd:-29,0,0 rf:.14,.07,26,0 lf:.14,-.06,30,0 aa:26,16,-8,46 ah:claw as:7,8"),
    s("heavy", "big and slow, wide steps, the ground shakes", 1.35, 1.0, "heavy", "charge", "mv:0,-.01,-.05 hi:5,0,0 sp:9,0,0 hd:-10,0,0 af:.17,0,20,0 aa:26,8,-14,28 ah:hold as:5,6"),
    s("sneaky", "low, on the toes, looks around", 1.05, 0.9, "sneaky", "ninja", "mv:0,-.02,-.17 hi:22,0,0 sp:14,0,0 hd:-32,0,0 rf:.05,.14,12,0 lf:.07,-.14,26,24 aa:24,40,0,86 ah:claw as:9,7"),
    s("proud", "chest out, chin up", 1.1, 1.0, "proud", "run", "mv:0,0,-.006 hi:-2,0,0 sp:-9,0,0 hd:-6,0,0 af:.09,0,17,0 aa:17,-4,-14,26 ah:hold as:3,-4"),
    s("tired", "everything hangs", 1.35, 0.7, "tired", "tired", "mv:0,-.02,-.06 hi:6,0,0 sp:21,0,0 hd:18,3,0 af:.06,0,14,0 aa:5,13,0,10 ah:relaxed as:-5,6"),
    s("funny", "bouncy, too much of everything", 0.92, 1.4, "funny", "funny", "mv:0,0,-.03 hi:-4,0,0 sp:-3,0,0 hd:0,8,0 af:.08,0,26,0 aa:26,4,0,48 aw:-34 ah:open as:5,0"),
    s("happy", "light on the feet", 0.92, 1.15, "happy", "run", "mv:0,0,-.006 hi:-2,0,0 sp:-4,0,0 hd:-4,4,0 af:.04,0,12,0 aa:12,4,0,24 ah:relaxed as:2,0"),
    s("sad", "looks at the ground", 1.25, 0.7, "sad", "sad", "mv:0,-.01,-.02 hi:-2,0,0 sp:17,0,0 hd:25,0,0 af:-.01,0,4,0 aa:4,9,8,10 ah:relaxed as:-5,6"),
    s("old", "bent, careful", 1.45, 0.65, "old", "old", "mv:0,-.03,-.09 hi:20,0,0 sp:26,0,0 hd:-27,0,0 af:.09,0,15,0 aa:14,32,0,56 ah:relaxed as:6,6"),
    s("zombie", "leaning, one arm first", 1.4, 0.9, "zombie", "zombie", "mv:.04,0,-.05 hi:5,4,0 sp:13,8,0 hd:6,18,0 rf:.1,.03,-4,0 lf:.12,-.05,12,0 ra:8,66,0,22 la:8,44,0,30 aw:26 ah:claw as:9,4"),
    s("robot", "square and even", 1.0, 0.8, "march", "jog", "mv:0,0,-.01 hi:0,0,0 sp:0,0,0 hd:0,0,0 af:.06,0,4,0 aa:12,12,0,60 ah:flat as:0,0"),
    s("child", "arms out, big steps for small legs", 0.88, 1.2, "child", "run", "mv:0,0,-.01 hi:0,0,0 sp:0,0,0 hd:-3,5,0 af:.05,0,2,0 aa:24,3,0,30 ah:open as:3,0"),
    s("graceful", "narrow steps, long lines", 1.1, 0.9, "graceful", "run", "mv:-.05,0,-.012 hi:0,5,-5 sp:-2,-7,4 hd:-1,3,2 rf:-.04,0,8,0 lf:.05,.05,24,0 aa:12,3,0,24 ah:relaxed as:0,-2"),
];
pub fn style(name: &str) -> Result<&'static Style> {
    let n = name.to_lowercase();
    let n = match &*n { "normal" | "calm" => "neutral", "sneak" | "stealthy" => "sneaky", "silly" => "funny", "exhausted" => "tired", n => n };
    STYLES.iter().find(|s| s.name == n).ok_or_else(|| Error::not_found("style", name, STYLES.iter().map(|s| s.name)))
}

/// The style that a name asks for: "Goblin king", "stone golem".
pub fn style_of<'a>(names: impl Iterator<Item = &'a str>) -> &'static Style {
    const CREATURES: &[(&str, &[&str])] = &[
        ("goblin", &["goblin", "gremlin", "kobold", "imp", "gnoll", "monkey"]),
        ("heavy", &["orc", "ogre", "troll", "golem", "giant", "brute", "minotaur", "gorilla", "bear"]),
        ("zombie", &["zombie", "undead", "ghoul", "mummy"]),
        ("robot", &["robot", "android", "mech"]),
    ];
    let words: Vec<String> = names.flat_map(|n| n.split(|c: char| !c.is_alphabetic()).map(str::to_lowercase).collect::<Vec<_>>()).collect();
    let is = |w: &str| words.iter().any(|x| x == w || x.strip_suffix('s') == Some(w));
    let name = CREATURES.iter().find(|c| c.1.iter().any(|w| is(w))).map_or("neutral", |c| c.0);
    STYLES.iter().find(|s| s.name == name).unwrap()
}

/// How a clip is made: from a table of keys, or worked out.
enum How {
    /// starts and ends as it stands
    Once(&'static str),
    /// goes round
    Round(&'static str),
    /// ends as the last key says
    Stay(&'static str),
    /// falls (backwards?) and lies there; the keys are for arms, spine and head
    Fall(bool, &'static str),
    /// begins as the text says: (from, keys); `.` is still "as it stands"
    From(&'static str, &'static str),
    Idle,
    Low,
    Go(Way),
    Turn(f32),
}
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Walk,
    Run,
    Sprint,
    Back,
    Side(f32),
    Low,
}
struct Move {
    name: &'static str,
    about: &'static str,
    how: How,
}
const fn m(name: &'static str, about: &'static str, how: How) -> Move {
    Move { name, about, how }
}
/// In the air: legs half stretched and looking for the ground, arms out for the balance; and at the top, legs drawn up.
const AIR: &str = "air mv:0,0,0 hi:10,0,0 sp:7,0,0 hd:-6,0,0 rl:40,5,0,58 ll:14,8,0,50 at:-26 aa:78,14,0,34 ah:open as:14,0";
const TUCK: &str = "air mv:0,0,.03 hi:17,0,0 sp:16,0,0 hd:-20,0,0 rl:84,7,0,106 ll:66,10,0,96 at:-18 aa:58,72,0,46 ah:open as:10,6";
const MOVES: &[Move] = &[
    m("idle", "stands, breathes, shifts its weight", How::Idle),
    m("walk", "", How::Go(Way::Walk)),
    m("run", "", How::Go(Way::Run)),
    m("sprint", "as fast as it can", How::Go(Way::Sprint)),
    m("walk_back", "backwards, looking ahead", How::Go(Way::Back)),
    m("sidestep_left", "", How::Go(Way::Side(1.0))),
    m("sidestep_right", "", How::Go(Way::Side(-1.0))),
    m("turn_left", "a quarter turn on the spot", How::Turn(90.0)),
    m("turn_right", "a quarter turn on the spot", How::Turn(-90.0)),
    m("crouch", "stays low", How::Low),
    m("crouch_walk", "goes low", How::Go(Way::Low)),
    m("jump_start", "crouches, stretches, draws the legs up", How::Stay(".28~ mv:0,-.06,-.32 hi:38,0,0 sp:18,0,0 hd:-32,0,0 aa:12,-60,0,14 as:0,-8 ; .05= ; .15< mv:0,.05,.07 hi:3,0,0 sp:-9,0,0 hd:-14,0,0 HEELS56 aa:70,112,0,28 ah:open as:18,6 !takeoff ; .2> TUCK ; .24~ AIR")),
    m("jump_fall", "in the air, round and round", How::From("AIR", "[ .4~ AIR hi:13,2,4 sp:8,-3,0 rl:26,6,0,62 ll:26,9,0,44 aa:92,4,0,26 ; .4~ AIR ]x1")),
    m("jump_land", "on the toes, down, and up again", How::From("AIR", ".1< mv:0,-.01,.05 hi:10,0,0 sp:6,0,0 hd:-4,0,0 HEELS38 aa:66,26,0,26 as:10,2 !land ; .17> mv:0,-.09,-.36 hi:40,0,0 sp:22,0,0 hd:-28,0,0 HEELS0 aa:30,-26,0,26 as:0,-4 ; .12~ mv:0,-.08,-.31 hi:34,0,0 sp:19,0,0 hd:-24,0,0 aa:24,4,0,34 ; .42~ .")),
    m("attack_light", "one quick blow", How::Once("")),
    m("attack_heavy", "a long windup and all its weight", How::Once("")),
    m("block", "guards itself, holds, lets go", How::Once(".12> mv:0,-.09,-.13 hi:4,0,0 sp:10,0,0 hd:10,0,0 lf:.1,-.2,30,0 ra>chin+-.05,.95,-.1@uui/b/do la>chin+-.05,.8,-.2@uui/b/do ah:fist as:12,14 tip:.85,.3,.45 !guard ; .6= ; .3~ .")),
    m("hit", "takes a blow", How::Once(".07> mv:0,-.11,-.07 hi:-11,0,14 sp:-7,0,16 hd:-24,8,20 rf:.08,-.16,20,0 aa:42,26,0,46 ah:open !hurt ; .15~ mv:0,-.08,-.1 hi:9,0,6 sp:17,0,5 hd:10,0,0 aa:26,24,0,62 ; .34~ .")),
    m("die", "falls on its back and stays there", How::Fall(true, ".09> sp:-10,0,14 hd:-28,6,16 aa:40,24,0,46 ah:open as:9,-4 !hurt ; .34~ sp:14,4,5 hd:16,8,4 aa:24,22,0,44 ; .26~ sp:20,2,4 hd:26,4,4 aa:38,-34,0,34 !down ; .24< sp:8,0,4 hd:16,4,18 aa:70,0,0,24 tip:-.9,.3,.05 !fall ; .2> aa:62,0,0,24 ah:8,14,18,22,26,8 ; .75=")),
    m("die_forward", "sinks on its knees, falls on its face and stays there", How::Fall(false, ".12> sp:20,0,4 hd:18,0,0 ra:30,30,6,70 la:18,34,20,92 ah:open as:4,10 tip:-.4,.9,-.1 !hurt ; .3~ sp:24,0,2 hd:22,0,0 ra:28,26,6,64 la:16,30,14,86 ; .22~ sp:14,0,0 hd:18,0,0 ra:26,20,0,40 la:14,16,0,44 !down ; .24~ sp:10,0,2 hd:-4,0,8 aa:66,56,0,34 ; .26< sp:2,0,3 hd:-6,0,40 aa:96,46,0,34 tip:-.6,.8,.05 !fall ; .16> aa:90,30,0,40 ah:8,14,18,22,26,8 ; .75=")),
    m("wave", "hello", How::Once(".32> ra:76,22,86,100 rh:open rs:8,0 sp:0,3,0 hd:0,-6,0 ; [ .17~ ra:78,22,86,72 rw:0,-8 ; .17~ ra:76,22,86,112 rw:0,10 ]x3 ; .36~ .")),
    m("talk", "hands that go with words", How::Round("[ .3~ ra:18,44,18,64,60 rh:open la:10,14,0,40 hd:3,0,6 sp:2,0,4 ; .2> ra:22,50,20,50,70 hd:-3,3,6 ; .5~ ra:15,36,14,70,46 hd:1,-3,2 sp:1,0,0 ; .3~ aa:18,40,18,66,54 lh:open hd:2,0,-6 sp:2,0,-3 ; .2> la:24,48,24,52,66 hd:-4,-3,-5 ; .6~ la:12,20,0,46 ra:12,24,0,54 ah:relaxed hd:0,2,0 sp:0,0,0 ; .5~ ra:10,14,0,40 hd:3,0,3 ]x1")),
    m("pick_up", "takes something from the ground", How::Once(".42~ mv:0,-.18,-.5 hi:42,0,0 sp:26,0,0 hd:-8,0,0 rf:.08,.14,16,0 lf:.08,-.14,26,30 ra:14,64,0,8 rh:open la>knee+0,.0,.4@fid/d/ob lh:relaxed as:4,8 ; .1~ ra:12,60,0,10 rh:hold !grab ; .12= ; .45~ .")),
    m("sit_down", "onto something as high as its knees", How::Stay(".3~ mv:0,-.24,-.18 hi:34,0,0 sp:14,0,0 hd:-18,0,0 aa:12,22,0,24 ; .32~ SEAT hi:14,0,0 sp:12,0,0 hd:-10,0,0 !sit ; .34~ SEAT")),
    m("sit", "sits and breathes", How::From("SEAT", "[ 1.3~ SEAT sp:9,1,1 hd:1,2,6 ; 1.3~ SEAT ]x1")),
    m("stand_up", "", How::From("SEAT", ".32~ SEAT hi:38,0,0 sp:16,0,0 hd:-22,0,0 aa:12,30,0,40 ; .3~ mv:0,-.16,-.2 hi:28,0,0 sp:10,0,0 hd:-14,0,0 af:.03,0,10,0 aa:12,10,0,26 ; .4~ .")),
    m("cheer", "hooray", How::Round("[ .18~ mv:0,0,-.13 hi:12,0,0 sp:10,0,0 hd:2,0,0 aa:128,14,10,64 ah:fist af:.09,0,12,0 tip:0,.1,1 ; .14< mv:0,0,.02 hi:-3,0,0 sp:-9,0,0 hd:-12,0,0 aa:158,6,10,20 ah:open as:18,0 af:.09,0,12,30 ; .12> air mv:0,0,.13 al:6,6,0,14 at:-34 aa:166,4,10,8 ; .12< mv:0,0,.0 af:.09,0,12,24 aa:156,6,10,24 ; .1> mv:0,0,-.1 hi:10,0,0 sp:8,0,0 af:.09,0,12,0 aa:136,12,10,54 !land ]x1")),
    m("dance", "one bar, goes on for ever", How::Round("[ .25> mv:-.09,0,-.08 hi:0,9,6 sp:-2,-12,-4 hd:-4,-5,-8 rf:.08,0,16,0 lf:.12,.02,24,18 ra:60,40,0,96 la:20,-10,0,50 ah:fist ; .25~ mv:-.05,0,-.02 hi:0,4,0 sp:0,-4,0 hd:4,0,-4 ; .25> mv:-.1,0,-.09 hi:0,10,8 sp:-3,-14,-6 ra:96,30,20,70 hd:-6,-6,-10 ; .25~ mv:0,0,-.02 hi:0,0,0 sp:0,0,0 hd:4,0,0 af:.1,0,18,0 aa:30,20,0,70 ; .25> mv:.09,0,-.08 hi:0,-9,-6 sp:-2,12,4 hd:-4,5,8 lf:.08,0,16,0 rf:.12,.02,24,18 la:60,40,0,96 ra:20,-10,0,50 ; .25~ mv:.05,0,-.02 hi:0,-4,0 sp:0,4,0 hd:4,0,4 ; .25> mv:.1,0,-.09 hi:0,-10,-8 sp:-3,14,6 la:96,30,20,70 hd:-6,6,10 ; .25~ mv:0,0,-.02 hi:0,0,0 sp:0,0,0 hd:4,0,0 af:.1,0,18,0 aa:30,20,0,70 ]x1")),
];
/// Blows, by what is in the hand.
const BLOWS: [[&str; 3]; 2] = [
    [
        // empty hands
        ".17~ mv:0,-.1,-.08 hi:-2,0,-16 sp:-4,-6,-10 hd:0,0,24 rf:.07,-.18,40,10 ra:96,-10,20,92 rh:fist rs:16,-4 la:44,34,0,50 lh:fist ls:4,4 ; .06= ; .08< mv:0,.17,-.17 hi:14,0,18 sp:12,0,20 hd:-14,0,-34 lf:.05,.28,10,0 rf:.07,-.18,44,32 ra:12,74,-30,6 rs:4,20 la:46,-34,0,40 !hit ; .06> hi:15,0,24 sp:14,0,28 ra:-6,52,-40,14 ; .08= ; .32~ .",
        // one hand holds a weapon
        ".17~ mv:0,-.05,-.07 hi:2,0,-24 sp:-3,0,-20 hd:0,0,36 rf:.06,-.16,36,8 ra:84,-24,30,96 rw:-16 rh:hold rs:12,-6 la:22,46,0,60 lh:fist tip:-.5,-.25,.85 ; .09< mv:0,.13,-.13 hi:12,0,18 sp:12,0,22 hd:-10,0,-32 lf:.04,.2,10,0 rf:.06,-.16,40,28 ra:22,72,-30,10 rw:20 rs:4,16 la:24,-20,0,50 tip:.15,1,.15 !hit ; .07> hi:13,0,26 sp:15,0,32 ra:-12,44,-46,24 tip:.9,.4,-.3 ; .08= ; .32~ .",
        // both hands
        ".2~ mv:0,-.06,-.08 hi:2,0,-22 sp:-2,0,-22 hd:0,0,36 rf:.07,-.16,36,8 ra:46,-10,20,86 rh:hold rs:8,-4 tip:-.65,-.1,.75 ; .1< mv:0,.13,-.15 hi:12,0,20 sp:12,0,24 hd:-10,0,-34 lf:.05,.2,10,0 rf:.07,-.16,40,28 ra:16,58,-20,26 rs:4,14 tip:.15,1,.1 !hit ; .08> hi:12,0,30 sp:13,0,34 ra:-8,40,-40,36 tip:.9,.35,-.2 ; .1= ; .36~ .",
    ],
    [
        ".34~ mv:0,-.08,-.01 hi:-8,0,0 sp:-16,0,0 hd:2,0,0 rf:.1,-.2,34,16 aa:152,14,10,56 ah:fist as:18,0 ; .1= ; .1< mv:0,.17,-.33 hi:32,0,0 sp:28,0,0 hd:-32,0,0 lf:.09,.3,8,0 rf:.1,-.2,38,36 aa:12,64,-16,8 as:4,14 !hit ; .2= ; .46~ .",
        ".36~ mv:0,-.08,-.03 hi:-6,0,-14 sp:-14,0,-14 hd:4,0,24 rf:.08,-.2,38,10 ra:150,20,20,62 rh:hold rs:20,0 la:40,60,0,40 lh:open tip:-.1,-.6,.8 ; .1= ; .1< mv:0,.18,-.32 hi:30,0,12 sp:26,0,14 hd:-28,0,-16 lf:.06,.3,8,0 rf:.08,-.2,40,34 ra:12,62,-10,8 rs:4,16 la:30,-34,0,40 tip:0,1,-.35 !hit ; .22= ; .46~ .",
        ".4~ mv:0,-.08,-.03 hi:-7,0,0 sp:-15,0,0 hd:4,0,0 rf:.08,-.2,34,10 ra:146,34,20,70 rh:hold rs:20,4 tip:0,-.6,.8 ; .12= ; .1< mv:0,.18,-.34 hi:32,0,4 sp:28,0,4 hd:-32,0,-4 lf:.08,.3,8,0 rf:.08,-.2,38,34 ra:6,60,-6,14 rs:4,14 tip:0,1,-.35 !hit ; .26= ; .5~ .",
    ],
];
/// What one word asks for.
fn several(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "jump" => &["jump_start", "jump_fall", "jump_land"],
        "sit" | "sitting" => &["sit_down", "sit", "stand_up"],
        "attack" => &["attack_light", "attack_heavy"],
        "turn" => &["turn_left", "turn_right"],
        "sidestep" | "strafe" => &["sidestep_left", "sidestep_right"],
        "light_attack" => &["attack_light"],
        "heavy_attack" => &["attack_heavy"],
        "pickup" | "pick" => &["pick_up"],
        "back" | "walk_backwards" | "backwards" => &["walk_back"],
        "death" => &["die"],
        "hurt" => &["hit"],
        "sneak" => &["crouch_walk"],
        _ => return None,
    })
}
/// All names that can be asked for, and what they are.
pub fn names() -> impl Iterator<Item = (&'static str, &'static str)> {
    MOVES.iter().map(|m| (m.name, m.about))
}

pub struct Person {
    pub f: Figure,
    pub tree: Tree,
    pub held: Option<Held>,
    pub fps: f32,
    style: &'static Style,
    pub(super) stand: Posture,
    home: Stance,
    /// how much slower than a grown person of the same way: small ones are quick
    unit: f32,
    /// the fingers of each hand around a shaft
    pub(super) fist: [Vec<(usize, Quat)>; 2],
    /// head and trunk
    pub(super) solid: Vec<usize>,
    /// what the arms have to stay out of
    pub(super) body: Option<room::Body>,
}

/// What the arms of a clip do besides.
#[derive(Clone, Copy, PartialEq)]
enum Arms {
    /// as the keys say
    Posed,
    /// the same, and the other hand takes hold of a long weapon for the blow
    Both,
    /// they swing along: with a weapon that much less
    Swing(f32),
}

impl Person {
    pub fn new(doc: &Doc, name: &str, look: &'static Style, held: Option<Held>, fps: f32) -> Result<Person> {
        let mut f = Figure::new(doc, name)?;
        f.toes_flat = true;
        let mut tree = Tree::new(doc, name, Some(f.body.directions()[1]))?;
        tree.leg_bones = std::iter::once(f.bones.hips).chain(f.bones.leg.into_iter().flatten()).chain(f.bones.toes.into_iter().flatten()).collect();
        let stand: Posture = look.stand.parse()?;
        let ease = at_ease(&f, &Stance { at: Vec3::ZERO, yaw: 0.0, ..f.at_rest() });
        let mut home = strike(&f, &ease, &stand)?;
        (home.at, home.yaw) = (Vec3::ZERO, 0.0);
        let leg = f.size.leg * f.scale;
        let unit = look.time * (leg / 0.85).powf(0.3).clamp(0.72, 1.6);
        // around a shaft: as the fingers are at rest if they are bent there, because then it lies in them
        let mut fist = [vec![], vec![]];
        for side in [LEFT, RIGHT] {
            let mut s = home.clone();
            shape_hand(&f, &mut s, side, "hold")?;
            let bent = f.bones.fingers[side].iter().filter(|x| x.1 == 2 && x.2 == 1).any(|x| {
                let (a, b) = (f.rest[x.0].turn * Vec3::Y, f.hand_axes[side][0]);
                held.as_ref().is_some_and(|h| h.side == side) && a.dot(b) < 0.75
            });
            fist[side] = f.bones.fingers[side].iter().map(|x| (x.0, if bent { Quat::IDENTITY } else { s.turn[x.0] })).collect();
        }
        let solid: Vec<usize> = f.bones.head.iter().chain(&f.bones.spine).copied().chain([f.bones.hips]).collect();
        let body = room::Body::new(doc, &tree, &solid, f.bones.arm);
        let p = Person { f, tree, held, fps, style: look, stand, home, unit, fist, solid, body };
        Ok(p)
    }
    /// The clips that a name asks for.
    pub fn make(&self, name: &str) -> Result<Vec<Take>> {
        let n = name.trim().to_lowercase().replace([' ', '-'], "_");
        if let Some(all) = several(&n) { return all.iter().map(|n| self.one(n)).collect() }
        Ok(vec![self.one(&n)?])
    }
    fn one(&self, name: &str) -> Result<Take> {
        let Some(m) = MOVES.iter().find(|m| m.name == name) else {
            // the gestures of acting are clips too
            if let Ok(g) = gesture(name) {
                let (beat, round) = if g.part == Part::Dance { (0.5, true) } else { (1.0, false) };
                return self.written(g.name, g.keys, round, None, beat);
            }
            return Err(Error::not_found("move", name, MOVES.iter().map(|m| m.name).chain(["jump", "attack", "turn", "sidestep"]).chain(GESTURES.iter().map(|g| g.name))));
        };
        match &m.how {
            How::Once(text) => {
                let blow = match name { "attack_light" => 0, "attack_heavy" => 1, _ => return self.written(name, text, false, None, 1.0) };
                let with = match &self.held { None => 0, Some(h) if !h.both => 1, _ => 2 };
                self.written(name, BLOWS[blow][with], false, None, 1.0)
            }
            How::Round(text) => self.written(name, text, true, None, 1.0),
            How::Stay(text) => self.written(name, text, false, None, 1.0),
            How::Fall(back, text) => self.keyed(name, text, false, None, 1.0, Some(*back)),
            How::From(from, text) => self.written(name, text, text.starts_with('['), Some(from), 1.0),
            How::Idle => self.breathe(name, &self.stand, 1.0),
            How::Low => {
                let mut p = self.stand.clone();
                p.add("mv:0,-.04,-.36 hi:26,0,0 sp:16,0,0 hd:-32,0,0 rf:.08,.12,14,0 lf:.1,-.16,24,34 aa:24,36,0,70 as:5,5")?;
                self.breathe(name, &p, 0.7)
            }
            How::Go(way) => self.go(name, *way),
            How::Turn(deg) => self.turn(name, *deg),
        }
    }

    /// Words of the tables that depend on the body.
    fn fill(&self, text: &str) -> String {
        let seat = {
            // the seat is as high as the knee; the shins hang straight down
            let j = &self.f.rest;
            let [u, k, _] = self.f.bones.leg[0];
            let thigh = (j[u].at.distance(j[k].at) / self.f.size.leg).clamp(0.3, 0.7);
            // long arms do not fit between the shoulders and the knees: they hang down beside the seat
            let [a, b, c] = self.f.bones.arm[0];
            let knee = vec3(j[k].at.x, j[u].at.y - j[u].at.distance(j[k].at), j[u].at.z);
            let long = j[a].at.distance(j[b].at) + j[b].at.distance(j[c].at) > 0.94 * j[a].at.distance(knee);
            let arms = if long { "aa:24,14,0,16" } else { "aa>knee+0,-.1,.75@ffd/d/ob" };
            format!("mv:0,{:.3},{:.3} hi:-4,0,0 sp:6,0,0 hd:-2,0,0 af:.04,{:.3},10,0 {arms} ah:relaxed as:0,2", -0.62 * thigh, -0.92 * thigh, 0.36 * thigh)
        };
        // HEELS30: both feet where it stands, the heels that far up
        let on = |heel: f32| [("rf", RIGHT), ("lf", LEFT)].map(|(w, s)| {
            let f = match &self.stand.leg[s] { Some(Leg::Foot(f)) => *f, _ => [0.0; 5] };
            format!("{w}:{},{},{},{}", f[0], f[1], f[2], heel.max(f[3]))
        }).join(" ");
        let text = text.replace("SEAT", &seat).replace("AIR", AIR).replace("TUCK", TUCK);
        let mut parts = text.split("HEELS");
        let first = parts.next().unwrap_or("").to_string();
        parts.fold(first, |all, p| { let n = p.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.len()); all + &on(p[..n].parse().unwrap_or(0.0)) + &p[n..] })
    }
    /// The way it stands goes into every pose: a bent goblin fights bent.
    fn colour(&self, p: &mut Posture) {
        if p.air || p.has_legs() && p.leg.iter().flatten().any(|l| matches!(l, Leg::Angles(_))) { return }
        for (x, own, k) in [(&mut p.hips, &self.stand.hips, 0.5), (&mut p.spine, &self.stand.spine, 0.6), (&mut p.head, &self.stand.head, 0.6)] {
            if let (Some(x), Some(o)) = (x, own) { x.iter_mut().zip(o).for_each(|(x, o)| *x += k * o) }
        }
        if let (Some(m), Some(o)) = (&mut p.shift, &self.stand.shift) { m[2] += 0.7 * o[2] }
        let wide = self.stand.leg.each_ref().map(|l| match l { Some(Leg::Foot(f)) => f[0], _ => 0.0 });
        for (l, w) in p.leg.iter_mut().zip(wide) {
            if let Some(Leg::Foot(f)) = l { f[0] = f[0].max(0.8 * w) }
        }
    }

    /// A clip from keys in words. `round`: it goes on for ever; `from`: the pose it begins with.
    pub fn written(&self, name: &str, text: &str, round: bool, from: Option<&str>, beat: f32) -> Result<Take> {
        self.keyed(name, text, round, from, beat, None)
    }
    fn keyed(&self, name: &str, text: &str, round: bool, from: Option<&str>, beat: f32, falls: Option<bool>) -> Result<Take> {
        let f = &self.f;
        let (mut keys, mut marks) = marked(&self.fill(text), if round { Some(3) } else { None }, None, self.unit * beat)?;
        if keys.is_empty() { return Err(Error::invalid(format!("the move \"{name}\" has no keys"))) }
        // blows are written for the right hand; what the free hand does is written for the right hand too
        let free = matches!(name, "wave" | "talk" | "pick_up");
        let swap = self.held.as_ref().is_some_and(|h| (h.side == LEFT) != free);
        if swap { keys = mirror(keys) }
        for k in &mut keys { if let Some(p) = &mut k.pose { self.colour(p) } }
        let whole_frames = |t: f32| (t * self.fps).round().max(1.0);
        // one round is a whole number of pictures
        let once = keys.last().unwrap().at / if round { 3.0 } else { 1.0 };
        let fit = whole_frames(once) / self.fps / once;
        keys.iter_mut().for_each(|k| k.at *= fit);
        marks.iter_mut().for_each(|m| m.0 *= fit);
        let n = whole_frames(once * fit) as usize;
        let start = match from { Some(t) => { let mut p: Posture = self.fill(t).parse()?; self.colour(&mut p); if swap { p = p.mirrored() } strike(f, &self.home, &p)? } None => self.home.clone() };
        let leg = f.size.leg * f.scale;
        let go = |k: isize| if k < 0 { [0.0; 3] } else { keys[k as usize].pose.as_ref().and_then(|p| p.go).unwrap_or_default() };
        let root = |t: f32| {
            let (a, b, e) = between(&keys, t, 0.0);
            let (a, b) = (go(a), go(b as isize));
            let v = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * e);
            (vec3(v[0], -v[1], 0.0) * leg, v[2].to_radians())
        };
        let total = if round { 3 * n } else { n };
        let run = whole(f, &start, &self.home, &keys, self.fps, total, &root)?;
        let mut run = if round { run[n..=2 * n].to_vec() } else { run };
        if let Some(back) = falls {
            let at = |w: &str| marks.iter().find(|m| m.1 == w).map_or(0.0, |m| m.0);
            self.fall(&mut run, Fall { back, hurt: at("hurt"), down: at("down"), hit: at("fall") });
        } else {
            self.on_ground(&mut run);
        }
        // in the air the body rises as far as its legs hang down
        let up = |k: isize| if k < 0 { from.is_some_and(|t| self.fill(t).contains("air")) } else { keys[k as usize].pose.as_ref().is_some_and(|p| p.air) } as u8 as f32;
        for (i, s) in run.iter_mut().enumerate() {
            let (a, b, e) = between(&keys, (i + if round { n } else { 0 }) as f32 / self.fps, 0.0);
            let w = up(a) + (up(b as isize) - up(a)) * e;
            // well above the ground, so that nobody takes the feet for standing ones
            let w = (6.0 * w).min(1.0);
            if w > 0.0 { let j = self.tree.joints(&self.frame(s, s)); s.hips.z -= (self.tree.lowest(&j, |_| true) - 0.035 * self.tree.size).min(0.0) * w }
        }
        let at = |t: f32| (t * self.fps).round();
        let marks: Vec<Beat> = marks.iter().filter(|m| !round || (at(m.0) as usize) < n).map(|m| Beat { at: at(m.0), what: m.1.clone() }).collect();
        // a weapon that points down when it hits reaches the ground, with long legs and with short ones
        if let (Some(h), Some(m)) = (&self.held, marks.iter().find(|m| m.what == "hit").map(|m| m.at as usize).filter(|i| *i < run.len())) {
            let (_, k, _) = between(&keys, (m as f32 - 0.5) / self.fps, 0.0);
            if let Some(tip) = keys[k].pose.as_ref().and_then(|p| p.tip).filter(|t| t[2] < -0.2) {
                let hand = f.bones.arm[h.side][2];
                let low = |down: f32| {
                    let mut x = [self.frame(&run[m], &run[0])];
                    self.wield(&mut x[0], Some((vec3(tip[0], -tip[1], down), 1.0)), 1.0, true);
                    self.make_room(&mut x, h.side, false, true, |_| 10.0);
                    let j = self.tree.joints(&x[0]);
                    h.points.iter().map(|p| self.tree.carry(&j, hand, *p).z).fold(f32::MAX, f32::min)
                };
                let mut down = tip[2];
                while down > -2.5 && low(down) > 0.01 * f.size.height { down -= 0.15 }
                for k in &mut keys { if let Some(t) = k.pose.as_mut().and_then(|p| p.tip.as_mut()).filter(|t| **t == tip) { t[2] = down } }
            }
        }
        // where the weapon points
        let rest = self.carry();
        let wish = |k: isize| if k < 0 { rest } else { keys[k as usize].pose.as_ref().and_then(|p| p.tip).map_or(rest, |t| Some((vec3(t[0], -t[1], t[2]), 1.0))) };
        let first = if round { n } else { 0 };
        let wishes: Vec<Option<Wish>> = (0..run.len()).map(|i| {
            let (a, b, e) = between(&keys, (first + i) as f32 / self.fps, 0.5);
            let ((a, wa), (b, wb)) = (wish(a)?, wish(b as isize)?);
            Some((between_ways(a, b, e), wa + (wb - wa) * e))
        }).collect();
        let strikes = marks.iter().any(|m| matches!(&*m.what, "hit" | "guard"));
        self.finish(name, run, round, marks, if strikes { Arms::Both } else { Arms::Posed }, wishes)
    }

    /// Nothing but the feet reaches into the ground: whoever lies there lies on it.
    fn on_ground(&self, run: &mut [Stance]) {
        let f = &self.f;
        let (t, leg) = (&self.tree, f.bones.leg);
        let feet: Vec<usize> = leg.iter().flat_map(|l| t.below(l[2])).collect();
        // boots may touch the ground above the ankle
        let shaft = |b: usize, p: &Vec3| leg.iter().any(|l| l[1] == b && p.z < t.rest[l[2]].at.z + 0.4 * (t.rest[b].at.z - t.rest[l[2]].at.z));
        let skin: Vec<(usize, Vec3)> = (0..t.rest.len()).filter(|b| !feet.contains(b)).flat_map(|b| t.hull[b].iter().map(move |p| (b, *p))).filter(|(b, p)| !shaft(*b, p)).collect();
        for s in run {
            let z = self.low_of(s, &skin);
            if z >= 0.0 { continue }
            // the feet stay where they are
            let j = f.joints(s);
            let feet = [LEFT, RIGHT].map(|x| (f.foot_of(&j, x), f.knee_of(&j, x)));
            s.hips.z -= z;
            let mut j = f.joints(s);
            for x in [LEFT, RIGHT] { f.leg(s, &mut j, x, &feet[x].0, feet[x].1); }
        }
    }

    /// Standing about: breath, weight, small looks; all of it comes round.
    fn breathe(&self, name: &str, base: &Posture, k: f32) -> Result<Take> {
        use std::f32::consts::TAU;
        let n = (3.8 * self.unit.max(0.9) * self.fps).round() as usize;
        let k = k * self.style.big;
        let still = strike(&self.f, &self.home, base)?;
        let lag = |u: f32, d: f32| u - d;
        let mut run = vec![];
        for i in 0..=n {
            let u = i as f32 / n as f32;
            // two breaths, one shift of the weight
            let air = |u: f32| { let p = (2.0 * u).rem_euclid(1.0); (if p < 0.4 { smoothstep(0.0, 0.4, p) } else { 1.0 - smoothstep(0.4, 1.0, p) }) - 0.5 };
            let sway = |u: f32| (TAU * u).sin();
            let look = |u: f32| (TAU * u + 0.7).sin() + 0.5 * (2.0 * TAU * u + 2.0).sin();
            let mut p = base.clone();
            let add = |v: &mut Option<[f32; 3]>, d: [f32; 3]| { let v = v.get_or_insert([0.0; 3]); (0..3).for_each(|i| v[i] += d[i] * k) };
            add(&mut p.shift, [0.045 * sway(u), 0.0, 0.016 * air(u) - 0.012 * sway(u).abs()]);
            add(&mut p.hips, [0.8 * air(u), -3.2 * sway(u), 2.4 * sway(u)]);
            add(&mut p.spine, [-5.0 * air(lag(u, 0.02)), 3.6 * sway(lag(u, 0.02)), -2.0 * sway(lag(u, 0.03))]);
            add(&mut p.head, [4.0 * air(lag(u, 0.05)), -1.2 * sway(lag(u, 0.06)), 5.5 * look(lag(u, 0.04))]);
            for s in 0..2 {
                let late = 0.05 + 0.02 * s as f32;
                let d = air(lag(u, late));
                if let Some(x) = &mut p.shoulder[s] { x[0] += 5.0 * d * k }
                if let Some(Arm::Angles(a)) = &mut p.arm[s] { a[0] += 3.0 * d * k; a[1] += 2.6 * sway(lag(u, 0.08)) * k; a[3] += 6.0 * air(lag(u, 0.1)) * k }
            }
            run.push(strike(&self.f, &still, &p)?);
        }
        self.finish(name, run, true, vec![], Arms::Swing(0.6), vec![])
    }

    /// The same person, but its arms take no notice of its body: how the moves are meant, to compare with.
    pub fn as_meant(mut self) -> Person {
        self.body = None;
        self
    }
    /// What is wrong with the skeleton itself, so that no clip can be good.
    pub fn faults(&self) -> Vec<String> {
        let f = &self.f;
        let name = |b: usize| f.armature.bones.get_index(b).unwrap().0;
        [LEFT, RIGHT].into_iter().filter_map(|s| {
            let [u, k, a] = f.bones.leg[s];
            let [hip, knee, ankle] = [u, k, a].map(|b| f.rest[b].at);
            let on = hip.lerp(ankle, ((hip.z - knee.z) / (hip.z - ankle.z).max(1e-6)).clamp(0.0, 1.0));
            let behind = knee.y - on.y;
            (behind > 0.05 * f.size.leg).then(|| format!("the joint \"{}\" lies {:.1} cm behind the leg at rest; knees bend forward only, so it squats when it should stand. Move the joint {:.1} cm forward or make the skeleton again with asset.rig", name(k), behind * f.scale * 100.0, (behind + 0.02 * f.size.leg) * f.scale * 100.0))
        }).collect()
    }
    fn gait(&self, way: Way) -> Result<Gait> {
        let s = self.style;
        let mut g = game_gait(match way { Way::Run | Way::Sprint => s.run, _ => s.walk }, matches!(way, Way::Run | Way::Sprint))?;
        match way {
            Way::Sprint => {
                g = g.with(Some(g.lean() + 7.0), Some(1.12));
                g.speed *= 1.35;
            }
            Way::Back => {
                g = g.with(Some(g.lean() + 3.0), Some(0.7));
                (g.speed, g.step, g.loose, g.arm_front) = (0.7 * g.speed, 0.8 * g.step, 0.0, g.arm_front + 8.0);
            }
            Way::Low => {
                let sneaky = game_gait("sneaky", false)?;
                g = Gait { crouch: sneaky.crouch.max(g.crouch + 0.14), spine: g.spine, ..sneaky };
            }
            _ => {}
        }
        g.width = self.track(g.width);
        // nobody runs with clenched fists
        if g.run && g.hand == "fist" { g.hand = "half" }
        // somebody with a big head and short legs swings the arms beside it, not in front of the face
        let room = self.f.size.head / self.f.size.leg;
        if room > 0.45 { g.arm_out += (30.0 * (room - 0.45)).min(16.0); g.elbow_swing *= 0.8; g.swing *= 0.85 }
        Ok(g)
    }
    /// How far apart the feet go: thick shoes do not go through the other leg.
    fn track(&self, width: f32) -> f32 {
        width.max((self.foot_room() / self.f.rest[self.f.bones.leg[LEFT][0]].at.x.abs().max(1e-3)).min(1.2))
    }
    /// One stride of a walk or a run out of a long one.
    fn go(&self, name: &str, way: Way) -> Result<Take> {
        if let Way::Side(k) = way { return self.sidestep(name, k) }
        let f = &self.f;
        let g = self.gait(way)?;
        let start = self.home.clone();
        const STEPS: usize = 14;
        let trip = |path: f32, seconds: Option<f32>| Trip { path: vec![vec3(0.0, -path, 0.0)], gait: g, speed: None, seconds, face: None, stop: false, rolling: true, beat: None, steps: seconds.map(|_| STEPS) };
        let ground = |p: Vec3| Some((0.0, Vec3::Z)).filter(|_| p.z.is_finite());
        let leg = f.size.leg * f.scale;
        let probe = travel(f, &start, &trip(12.0 * leg, None), self.fps, &ground)?;
        let step = (probe.run.len() - 1) as f32 / self.fps / probe.steps as f32;
        // a stride of two steps in whole pictures
        let n = (2.0 * step * self.fps).round().max(4.0) as usize;
        let step = n as f32 / self.fps / 2.0;
        let t = travel(f, &start, &trip(probe.speed * step * STEPS as f32, Some(step * STEPS as f32)), self.fps, &ground)?;
        // begin where the left foot lands
        let low = |i: usize| { let j = f.joints(&t.run[i]); f.sole_low(&j, LEFT) };
        let down: Vec<bool> = standing(&(0..=5 * n).map(low).collect::<Vec<_>>(), f.size.leg);
        let from = (2 * n..3 * n).find(|i| down[*i] && !down[i - 1]).unwrap_or(2 * n);
        let mut run: Vec<Stance> = t.run[from..=from + n].to_vec();
        if way == Way::Back { run.reverse() }
        // a runner's weapon points away from the head
        let ahead = self.held.as_ref().filter(|_| g.run).map(|h| if h.both { (vec3(0.4 * sign(h.side), -0.85, -0.14), 1.0) } else { (vec3(0.6 * sign(h.side), -0.75, 0.4), 0.75) });
        self.finish(name, run, true, vec![], Arms::Swing(if self.held.as_ref().is_some_and(|h| h.both) { if g.run { 0.85 } else { 0.65 } } else if g.run { 0.2 } else { 0.35 }), if ahead.is_some() { vec![ahead; n + 1] } else { vec![] })
    }
    /// How far beside the middle a foot has to pass, so that the other one has room.
    fn foot_room(&self) -> f32 {
        let (f, t) = (&self.f, &self.tree);
        [LEFT, RIGHT].iter().map(|s| {
            let ankle = f.bones.leg[*s][2];
            t.below(ankle).iter().flat_map(|b| &t.hull[*b]).map(|p| -sign(*s) * (p.x - t.rest[ankle].at.x)).fold(0.0, f32::max)
        }).fold(0.0, f32::max) + 0.004 * f.size.height
    }
    /// Sideways: one foot goes out, the other comes after it.
    fn sidestep(&self, name: &str, dir: f32) -> Result<Take> {
        use std::f32::consts::{PI, TAU};
        let f = &self.f;
        let leg = f.size.leg;
        let n = (0.72 * self.unit * self.fps).round().max(8.0) as usize;
        let (far, swing) = (0.62, 0.4);
        let lead = if dir > 0.0 { LEFT } else { RIGHT };
        let mut base = self.stand.clone();
        base.add("rf:.1,0,10,0 lf:.1,0,10,0 aa:24,34,0,62 ah:relaxed as:3,3")?;
        // against the body: it stays behind while it stands, and catches up in the air
        let way = |u: f32, s: usize| {
            let v = (u - if s == lead { 0.0 } else { 0.5 }).rem_euclid(1.0);
            if v < swing { let w = v / swing; (-0.5 + smoothstep(0.08, 0.92, w), (PI * w).sin().max(0.0).powf(0.6)) } else { (0.5 - (v - swing) / (1.0 - swing), 0.0) }
        };
        // the feet stand so far apart that they do not meet
        let meet = (0..=n).map(|i| { let u = i as f32 / n as f32; way(u, 1 - lead).0 - way(u, lead).0 }).fold(0.0, f32::max) * far * (1.0 - swing);
        let apart = (meet / 2.0 + (self.foot_room() - f.rest[f.bones.leg[LEFT][0]].at.x.abs()) / leg - 0.1).clamp(0.0, 0.15);
        let mut run = vec![];
        for i in 0..=n {
            let u = i as f32 / n as f32;
            let mut p = base.clone();
            for s in 0..2 {
                let (x, up) = way(u, s);
                if let Some(Leg::Foot(l)) = &mut p.leg[s] {
                    l[0] += dir * sign(s) * x * far * (1.0 - swing) + apart;
                    l[4] += 0.09 * up;
                    l[3] += 9.0 * up;
                }
            }
            let bob = (2.0 * TAU * u).cos();
            let lean = (TAU * (u - 0.1)).sin();
            let add = |v: &mut Option<[f32; 3]>, d: [f32; 3]| { let v = v.get_or_insert([0.0; 3]); (0..3).for_each(|i| v[i] += d[i]) };
            add(&mut p.shift, [dir * 0.02 * lean, 0.0, -0.07 + 0.014 * bob]);
            add(&mut p.hips, [2.0, -dir * 3.0 * lean, 0.0]);
            add(&mut p.spine, [3.0, dir * (2.5 * lean + 3.0), 0.0]);
            add(&mut p.head, [-3.0, -dir * 2.0, 0.0]);
            for s in 0..2 { if let Some(Arm::Angles(a)) = &mut p.arm[s] { a[0] += 3.0 * (TAU * (u - 0.2)).sin(); a[3] += 5.0 * bob } }
            let mut s = strike(f, &self.home, &p)?;
            s.at = vec3(dir * u * far * leg * f.scale, 0.0, 0.0);
            run.push(s);
        }
        self.finish(name, run, true, vec![], Arms::Swing(0.6), vec![])
    }
    fn turn(&self, name: &str, deg: f32) -> Result<Take> {
        let mut g = game_gait(self.style.walk, false)?;
        g.lift = g.lift.max(0.08);
        // one foot goes around the other here
        g.width = 1.25 * self.track(g.width);
        let trip = Trip { path: vec![], gait: g, speed: None, seconds: None, face: Some(deg.to_radians()), stop: true, rolling: false, beat: None, steps: None };
        let mut run = travel(&self.f, &self.home, &trip, self.fps, &|_| Some((0.0, Vec3::Z)))?.run;
        self.come_to_rest(&mut run);
        self.finish(name, run, false, vec![], Arms::Swing(0.6), vec![])
    }

    /// It ends as it stands: the body comes to rest, and each foot reaches its place with its own last step.
    fn come_to_rest(&self, run: &mut [Stance]) {
        let f = &self.f;
        let (n, leg) = (run.len(), f.size.leg);
        let end = Stance { at: run[n - 1].at, yaw: run[n - 1].yaw, ..self.home.clone() };
        // feet as they are in the world, with the point they roll over
        let feet = |s: &Stance| {
            let (j, w) = (f.joints(s), f.world(s));
            [LEFT, RIGHT].map(|x| {
                let foot = f.foot_of(&j, x);
                (w.transform_point3(foot.ankle + foot.turn * f.sole[x].roll), Quat::from_rotation_z(s.yaw) * foot.turn, foot.toes, Quat::from_rotation_z(s.yaw) * f.knee_of(&j, x))
            })
        };
        let was: Vec<_> = run.iter().map(&feet).collect();
        let rest = feet(&end);
        let step = [LEFT, RIGHT].map(|x| {
            let far = |a: usize, b: usize| was[a][x].0.distance(was[b][x].0) / (leg * f.scale);
            let b = (0..n).rev().take_while(|i| far(*i, n - 1) < 0.01).last().unwrap_or(n - 1);
            let a = (0..b).rev().take_while(|i| far(*i, i + 1) > 0.006).last().unwrap_or(b);
            (a, b)
        });
        let tail = ((0.35 * self.fps) as usize).min(n / 2);
        for (i, s) in run.iter_mut().enumerate() {
            let w = if i < n - tail { 0.0 } else { smoothstep(0.0, 1.0, (i + 1 + tail - n) as f32 / tail as f32) };
            if w > 0.0 { *s = f.mix(s, &Stance { at: s.at, yaw: s.yaw, ..end.clone() }, w) }
            if i <= step[LEFT].0.min(step[RIGHT].0) && w == 0.0 { continue }
            let (mut j, home, back) = (f.joints(s), f.world(s).inverse(), Quat::from_rotation_z(-s.yaw));
            for x in [LEFT, RIGHT] {
                let ((a, b), (p, turn, toes, knee)) = (step[x], was[i][x]);
                let u = if a == b { 0.0 } else { smoothstep(0.0, 1.0, (i as f32 - a as f32) / (b - a) as f32) };
                let (last, to) = (was[n - 1][x], rest[x]);
                let turn = back * Quat::IDENTITY.slerp(to.1 * last.1.inverse(), u) * turn;
                let ankle = home.transform_point3(p + (to.0 - last.0) * u) - turn * f.sole[x].roll;
                f.leg(s, &mut j, x, &Foot { ankle, turn, toes }, back * knee.lerp(to.3, w).normalize_or(knee));
            }
        }
    }

    /// A stance as a frame; places are measured from `first`.
    pub(super) fn frame(&self, s: &Stance, first: &Stance) -> Frame {
        let d = Quat::from_rotation_z(-first.yaw) * (s.at - first.at) / self.f.scale;
        // what goes up and down belongs to the body: the way over the ground stays flat
        Frame { at: d.with_z(0.0), yaw: s.yaw - first.yaw, turn: s.turn.clone(), moved: vec![(self.f.bones.hips, s.hips + Vec3::Z * d.z)] }
    }
    fn finish(&self, name: &str, run: Vec<Stance>, loops: bool, mut marks: Vec<Beat>, arms: Arms, wishes: Vec<Option<Wish>>) -> Result<Take> {
        let first = run[0].clone();
        let mut frames: Vec<Frame> = run.iter().map(|s| self.frame(s, &first)).collect();
        let n = frames.len() - 1;
        // closed first: what comes after it then does the same to both ends
        let open = if loops { let mut t = Take { name: String::new(), frames, loops, marks: vec![], notes: vec![] }; let open = t.close(); frames = t.frames; open } else { 0.0 };
        let swing = if let Arms::Swing(k) = arms { self.steady(&mut frames, k); Some(k) } else { None };
        let free = free_hand(self.held.as_ref());
        let fall = marks.iter().find(|m| m.what == "fall").map(|m| m.at / self.fps);
        let lying = if fall.is_some() { self.lying(&frames[n]) } else { [[1.0, 0.25]; 2] };
        // how much the second hand is needed: not at the ends of a strike
        let end = n as f32 / self.fps;
        let second = |i: usize| { let t = i as f32 / self.fps; if arms != Arms::Both { 0.0 } else if loops { 1.0 } else { smoothstep(0.0, 0.16, t) * (1.0 - smoothstep(end - 0.28, end, t)) } };
        // where a blow lands the hand stays as near as it can
        let hits: Vec<f32> = marks.iter().filter(|m| matches!(&*m.what, "hit" | "grab")).map(|m| m.at).collect();
        let pin = |i: usize| 1.0 + 9.0 * hits.iter().map(|h| (-0.5 * ((i as f32 - h) / (0.05 * self.fps)).powi(2)).exp()).fold(0.0, f32::max);
        let alone = arms == Arms::Both && self.held.as_ref().is_some_and(|h| h.both) && self.squeezed(&frames, &wishes);
        let room = if alone { self.room(&frames, &wishes, second) } else { [0.0; 2] };
        for (i, f) in frames.iter_mut().enumerate() {
            if alone { self.balance(f, second(i)); self.hold_off(f, room.map(|x| x * second(i))) }
            if let Some(at) = fall {
                let w = smoothstep(at - 0.06, at + 0.16, i as f32 / self.fps);
                if w > 0.0 { self.lay_arms(f, w, lying) }
            }
            self.clear_arms(f, &[1 - free, free]);
            self.hands_up(f);
            if fall.is_some() { self.arms_up(f) }
        }
        if let Some(h) = &self.held {
            let carry = self.carry();
            // a long weapon that does nothing keeps its direction, whatever the arm does
            let same = wishes.first().copied().unwrap_or(carry).filter(|c| c.0.z < 0.3 && wishes.iter().all(|w| *w == Some(*c)));
            let steady = same.filter(|_| h.both && arms != Arms::Both && fall.is_none()).map(|c| self.beside(&frames, c));
            if let Some((way, out)) = steady {
                for f in &mut frames { self.arm_out(f, &mut self.tree.joints(f), h.side, out); self.wield(f, Some(way), 0.0, false) }
                self.no_roll(&mut frames);
                for f in &mut frames { self.wield(f, Some(way), 0.0, false) }
            }
            for (i, f) in frames.iter_mut().enumerate().filter(|_| steady.is_none()) {
                let wish = wishes.get(i).copied().unwrap_or(carry.map(|(d, w)| (d, if h.both { w } else { w * (0.5 + swing.unwrap_or(0.6)).min(1.0) })));
                self.wield(f, wish, 0.0, true);
            }
            self.calm(&mut frames, loops);
            self.make_room(&mut frames, h.side, loops, true, pin);
            if !alone && h.both && arms == Arms::Both {
                for (i, f) in frames.iter_mut().enumerate() { self.both_hands(f, second(i), false) }
                // to reach the shaft with both it came nearer again
                if self.make_room(&mut frames, h.side, loops, true, pin)[0] > 0.006 { for (i, f) in frames.iter_mut().enumerate() { self.both_hands(f, second(i), true) } }
            }
            // the arm that holds it lies on the ground, not in it
            if fall.is_some() { frames.iter_mut().for_each(|f| self.arms_up(f)) }
            // who lies has let it sink
            if let Some((at, way)) = fall.and_then(|at| Some((at, self.laid(&frames[n])?))) {
                for (i, f) in frames.iter_mut().enumerate() {
                    let w = smoothstep(at - 0.12, at + 0.2, i as f32 / self.fps);
                    if w > 0.0 { self.wield(f, Some((way, w)), 0.0, false) }
                }
            }
        }
        for s in [LEFT, RIGHT] {
            let holds = self.held.as_ref().is_some_and(|h| h.side == s);
            // a hand that lies on the shaft stays there
            let grips = !holds && !alone && arms == Arms::Both && self.held.as_ref().is_some_and(|h| h.both);
            self.make_room(&mut frames, s, loops, holds || grips, |i| if grips { pin(i) + 60.0 * second(i) } else { pin(i) });
        }
        // no foot goes into the ground: the body gives way when it pushes off, the leg bends when the body falls
        let bones = &self.f.bones;
        let low = |j: &[Joint], s: usize| self.tree.lowest(j, |b| b == bones.leg[s][2] || Some(b) == bones.toes[s]);
        let rest = self.tree.joints(&self.tree.still());
        let least = low(&rest, LEFT).min(low(&rest, RIGHT)).min(0.0) - 0.004 * self.f.size.height;
        for f in &mut frames {
            let mut j = self.tree.joints(f);
            if fall.is_none() { let deep = least - low(&j, LEFT).min(low(&j, RIGHT)); if deep > 0.0 { f.moved[0].1.z += deep } continue }
            for s in [LEFT, RIGHT, LEFT, RIGHT] {
                let deep = least - low(&j, s);
                if deep <= 0.0 { continue }
                let [hip, knee, foot] = bones.leg[s];
                let (a, k, e) = (j[hip].at, j[knee].at, j[foot].at);
                let ahead = self.tree.turned(&j, bones.hips) * Vec3::NEG_Y;
                let pole = (k - a.lerp(e, 0.5)).normalize_or_zero() + 0.2 * ahead;
                let turn = self.tree.turned(&j, foot);
                self.tree.reach(f, &mut j, [hip, knee], self.f.rest[foot].at, e + Vec3::Z * deep, Vec3::NEG_Y, pole);
                self.tree.aim(f, &mut j, foot, turn);
            }
        }
        let mut t = Take { name: name.into(), frames, loops: false, marks: vec![], notes: vec![] };
        if loops {
            t.close();
            if open > 3.0 { t.notes.push(format!("the ends were {open:.1} degrees apart and have been drawn together")) }
        }
        // steps: when a foot comes down
        for (side, what) in [(LEFT, "left_foot"), (RIGHT, "right_foot")] {
            let low: Vec<f32> = t.frames.iter().map(|x| { let j = self.tree.joints(x); self.f.sole_low(&j, side) }).collect();
            let least = low.iter().copied().fold(f32::MAX, f32::min).max(0.0);
            let low: Vec<f32> = low.iter().map(|z| z - least).collect();
            marks.extend(landings(&standing(&low, self.f.size.leg), loops).into_iter().map(|i| Beat { at: i as f32, what: what.into() }));
        }
        marks.sort_by(|a, b| a.at.total_cmp(&b.at));
        t.marks = marks;
        Ok(t)
    }
}

/// Gaits that only games need, next to those of acting.
fn game_gait(name: &str, run: bool) -> Result<Gait> {
    let (walk, jog) = (gait("neutral", false)?, gait("jog", true)?);
    Ok(match (name, run) {
        ("goblin", _) => Gait { name: "goblin", speed: 0.46, step: 0.86, duty: 0.58, crouch: 0.13, bob: 0.045, sway: 0.75, lift: 0.17, width: 1.5, toes_out: 24.0, strike: 6.0, push: 44.0, hips: [16.0, 0.0, 0.0], hip_turn: 9.0, hip_tilt: 7.0, spine: [18.0, 0.0, 0.0], chest_turn: 17.0, head: [-29.0, 0.0, 0.0], nod: 5.0, tilt: 5.0, shoulders: 8.0, arm_out: 26.0, arm_front: 14.0, swing: 24.0, elbow: 44.0, elbow_swing: 20.0, hand: "claw", ..walk },
        ("scurry", _) => Gait { name: "scurry", speed: 1.6, step: 1.05, duty: 0.24, crouch: 0.1, bob: 0.24, sway: 0.4, lift: 0.5, width: 1.1, toes_out: 14.0, strike: 6.0, push: 66.0, hips: [24.0, 0.0, 0.0], hip_turn: 14.0, spine: [21.0, 0.0, 0.0], chest_turn: 28.0, head: [-40.0, 0.0, 0.0], nod: 6.0, tilt: 5.0, shoulders: 9.0, arm_out: 30.0, arm_front: -4.0, swing: 66.0, elbow: 66.0, elbow_swing: 38.0, hand: "claw", ..jog },
        ("heavy", _) => Gait { name: "heavy", speed: 0.32, step: 0.92, duty: 0.66, crouch: 0.045, bob: 0.034, sway: 0.95, lift: 0.1, width: 1.35, toes_out: 16.0, strike: 12.0, push: 34.0, hips: [4.0, 0.0, 0.0], hip_turn: 8.0, hip_tilt: 6.0, spine: [9.0, 0.0, 0.0], chest_turn: 15.0, head: [-9.0, 0.0, 0.0], nod: 4.0, tilt: 4.0, shoulders: 5.0, arm_out: 25.0, arm_front: 8.0, swing: 17.0, elbow: 28.0, elbow_swing: 10.0, arm_twist: -12.0, hand: "hold", ..walk },
        ("charge", _) => Gait { name: "charge", speed: 1.1, step: 0.95, duty: 0.33, crouch: 0.07, bob: 0.13, push: 60.0, sway: 0.6, lift: 0.2, width: 1.15, toes_out: 12.0, hips: [14.0, 0.0, 0.0], spine: [15.0, 0.0, 0.0], head: [-23.0, 0.0, 0.0], chest_turn: 24.0, nod: 5.0, shoulders: 9.0, arm_out: 32.0, swing: 40.0, elbow: 74.0, elbow_swing: 20.0, hand: "fist", ..jog },
        ("funny", false) => Gait { name: "funny", speed: 0.44, step: 0.94, duty: 0.57, crouch: 0.02, bob: 0.075, sway: 0.7, lift: 0.27, width: 0.9, toes_out: 26.0, strike: 30.0, push: 60.0, hips: [-7.0, 0.0, 0.0], hip_turn: 13.0, hip_tilt: 11.0, spine: [-5.0, 0.0, 0.0], chest_turn: 22.0, head: [4.0, 0.0, 0.0], nod: 8.0, tilt: 12.0, shoulders: 4.0, arm_out: 24.0, arm_front: 6.0, swing: 48.0, elbow: 44.0, elbow_swing: 46.0, hand: "open", ..walk },
        ("funny", true) => Gait { name: "funny", speed: 1.0, step: 0.8, duty: 0.34, crouch: 0.05, bob: 0.09, sway: 0.5, lift: 0.42, width: 1.1, hips: [-9.0, 0.0, 0.0], spine: [-7.0, 0.0, 0.0], head: [6.0, 0.0, 0.0], nod: 8.0, tilt: 12.0, shoulders: 10.0, arm_out: 86.0, arm_front: 8.0, swing: 40.0, elbow: 40.0, elbow_swing: 50.0, hand: "open", ..jog },
        ("sneaky", false) => gait("sneaky", false)?,
        (n, r) => gait(n, r)?,
    })
}
