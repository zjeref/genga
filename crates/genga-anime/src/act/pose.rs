//! Poses in a short notation, and how they are put on a character of any proportions.
//!
//! `ra:20,35,40,100,-30` right arm: raise, forward, twist, elbow, forearm twist. `ra>chin+0,-.2,0@ui/b/do`: the palm
//! at a place of the body plus an offset in hand lengths (out, front, up), the fingers pointing up and in, the palm
//! back, the elbow down and out; `ra>>` = the finger tips there; a mark with `x` in front (`xhip`) is on the other
//! side. `rw` wrist, `rh` hand shape, `rs` shoulder; `l..` left, `a..` both. `sp` spine, `hd` head, `hi` hips: bend,
//! lean, turn. `mv` hips moved left, front, up in leg lengths. `rl` leg: forward, out, twist, knee; `rt` foot against
//! the shin. `rf` foot on the ground: out, front, toes out, heel up, height. `air`: nothing touches the ground.
//! The name of a pose of the library stands for all its words. `go` moves the whole character: left, front in leg
//! lengths, turned to its left in degrees.

use super::*;
use crate::motion::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Arm {
    Angles([f32; 5]),
    Goal { mark: String, off: Vec3, tip: bool, fingers: Vec3, palm: Vec3, elbow: Vec3 },
    /// stretched towards a place in the world; or the hand right there, if it is near enough
    Toward { at: Vec3, touch: bool },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Leg {
    Angles([f32; 4]),
    /// out, front, toes out, heel up, height
    Foot([f32; 5]),
}
/// What a pose says; what is `None` stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Posture {
    pub arm: [Option<Arm>; 2],
    pub wrist: [Option<[f32; 3]>; 2],
    pub hand: [Option<String>; 2],
    pub shoulder: [Option<[f32; 2]>; 2],
    pub leg: [Option<Leg>; 2],
    pub ankle: [Option<f32>; 2],
    pub spine: Option<[f32; 3]>,
    pub head: Option<[f32; 3]>,
    pub hips: Option<[f32; 3]>,
    pub shift: Option<[f32; 3]>,
    pub air: bool,
    /// how far the whole character has gone: left, front, turned to its left
    pub go: Option<[f32; 3]>,
    /// where the thing in the hand points: left, front, up
    pub tip: Option<[f32; 3]>,
}

fn direction(w: &str) -> Result<Vec3> {
    let mut v = Vec3::ZERO;
    for c in w.chars() {
        v += match c { 'o' => Vec3::X, 'i' => Vec3::NEG_X, 'f' => Vec3::NEG_Y, 'b' => Vec3::Y, 'u' => Vec3::Z, 'd' => Vec3::NEG_Z, _ => return Err(Error::invalid(format!("direction \"{w}\": use the letters o(ut), i(n), f(ront), b(ack), u(p), d(own)"))) };
    }
    v.try_normalize().ok_or_else(|| Error::invalid(format!("direction \"{w}\" points nowhere")))
}
impl std::str::FromStr for Posture {
    type Err = Error;
    fn from_str(text: &str) -> Result<Posture> {
        let mut p = Posture::default();
        p.add(text)?;
        Ok(p)
    }
}
impl Posture {
    /// Change what `text` mentions.
    pub fn add(&mut self, text: &str) -> Result<()> {
        for word in text.split_whitespace() {
            if word == "air" {
                self.air = true;
                continue;
            }
            let Some(at) = word.find([':', '>']) else {
                // a pose of the library, which the words after it change
                let p = POSES.iter().find(|p| p.0 == word).ok_or_else(|| Error::invalid(format!("pose: \"{word}\" is not like \"ra:20,30\", nor the name of a pose: {}", POSES.iter().map(|p| p.0).collect::<Vec<_>>().join(", "))))?;
                self.air = false;
                self.add(p.2)?;
                continue;
            };
            let (key, rest) = (&word[..at], &word[at + 1..]);
            fn list<const N: usize>(word: &str, s: &str) -> Result<[f32; N]> {
                let mut out = [0.0; N];
                for (i, x) in s.split(',').enumerate() {
                    *out.get_mut(i).ok_or_else(|| Error::invalid(format!("pose: \"{word}\" has more than {N} numbers")))? = x.parse().ok().filter(|x: &f32| x.is_finite()).ok_or_else(|| Error::invalid(format!("pose: \"{x}\" in \"{word}\" is not a number")))?;
                }
                Ok(out)
            }
            match key {
                "sp" => self.spine = Some(list(word, rest)?),
                "hd" => self.head = Some(list(word, rest)?),
                "hi" => self.hips = Some(list(word, rest)?),
                "mv" => self.shift = Some(list(word, rest)?),
                "go" => self.go = Some(list(word, rest)?),
                "tip" => {
                    let d: [f32; 3] = list(word, rest)?;
                    if Vec3::from(d).length() < 1e-3 { return Err(Error::invalid(format!("pose: \"{word}\" points nowhere; tip:<left>,<front>,<up> says where the weapon points, tip:0,1,1 = ahead and up"))) }
                    self.tip = Some(d);
                }
                _ => {
                    let sides = match key.chars().next() { Some('l') => vec![LEFT], Some('r') => vec![RIGHT], Some('a') => vec![LEFT, RIGHT], _ => vec![] };
                    let part = key.get(1..).unwrap_or("");
                    if sides.is_empty() || !["a", "w", "h", "s", "l", "t", "f"].contains(&part) {
                        return Err(Error::invalid(format!("pose: \"{key}\" is no part; there are ra rw rh rs rl rt rf (right), la.. (left), aa.. (both), sp, hd, hi, mv, go, tip, air")));
                    }
                    for s in sides {
                        match part {
                            "a" if word[at..].starts_with('>') => {
                                let tip = rest.starts_with('>');
                                let rest = rest.trim_start_matches('>');
                                let (place, how) = rest.split_once('@').unwrap_or((rest, "f/i/do"));
                                let (mark, off) = place.split_once('+').unwrap_or((place, "0"));
                                let mut d = how.split('/');
                                let mut dir = |def: &str| direction(d.next().unwrap_or(def));
                                self.arm[s] = Some(Arm::Goal { mark: mark.into(), off: Vec3::from(list::<3>(word, off)?) * vec3(1.0, -1.0, 1.0), tip, fingers: dir("f")?, palm: dir("i")?, elbow: dir("do")? });
                                self.wrist[s] = None;
                            }
                            "a" => self.arm[s] = Some(Arm::Angles(list(word, rest)?)),
                            "w" => self.wrist[s] = Some(list(word, rest)?),
                            "h" => self.hand[s] = Some(rest.into()),
                            "s" => self.shoulder[s] = Some(list(word, rest)?),
                            "l" => self.leg[s] = Some(Leg::Angles(list(word, rest)?)),
                            "t" => self.ankle[s] = Some(list::<1>(word, rest)?[0]),
                            _ => self.leg[s] = Some(Leg::Foot(list(word, rest)?)),
                        }
                    }
                }
            }
        }
        Ok(())
    }
    /// Swap left and right.
    pub fn mirrored(mut self) -> Posture {
        self.arm.swap(0, 1);
        self.wrist.swap(0, 1);
        self.hand.swap(0, 1);
        self.shoulder.swap(0, 1);
        self.leg.swap(0, 1);
        self.ankle.swap(0, 1);
        for x in [&mut self.spine, &mut self.head, &mut self.hips].into_iter().flatten() {
            (x[1], x[2]) = (-x[1], -x[2]);
        }
        if let Some(m) = &mut self.shift { m[0] = -m[0] }
        if let Some(m) = &mut self.go { (m[0], m[2]) = (-m[0], -m[2]) }
        if let Some(t) = &mut self.tip { t[0] = -t[0] }
        self
    }
    /// Does it say where the legs are?
    pub fn has_legs(&self) -> bool {
        self.leg.iter().any(|l| l.is_some())
    }
    /// Only what it says about arms and hands.
    pub fn arms_only(&self) -> Posture {
        Posture { arm: self.arm.clone(), wrist: self.wrist, hand: self.hand.clone(), shoulder: self.shoulder, ..Default::default() }
    }
    /// Without legs and hips: for people who sit or walk.
    pub fn upper(&self) -> Posture {
        Posture { leg: [None, None], ankle: [None; 2], hips: None, shift: None, air: false, go: None, tip: None, ..self.clone() }
    }
}

/// A character standing at ease: what all poses start from.
pub fn at_ease(f: &Figure, like: &Stance) -> Stance {
    let mut s = Stance { hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; f.rest.len()], ..like.clone() };
    for side in [LEFT, RIGHT] {
        f.arm_angles(&mut s, side, [f.arm_clear(side).max(6.0), 3.0, 0.0], [14.0, 0.0]);
        let _ = shape_hand(f, &mut s, side, "relaxed");
    }
    for (b, q) in &f.ease { s.turn[*b] = *q }
    s
}

/// Put a pose on a character that stands (sits, lies) as in `from`.
pub fn strike(f: &Figure, from: &Stance, p: &Posture) -> Result<Stance> {
    let mut s = from.clone();
    let b = &f.bones;
    let leg = f.size.leg;
    if let Some(d) = p.hips { f.set(&mut s, b.hips, d) }
    if let Some(d) = p.spine { f.spine(&mut s, d) }
    if let Some(d) = p.head { f.head(&mut s, d) }
    let before = f.joints(from);
    let keep = [LEFT, RIGHT].map(|i| (f.foot_of(&before, i), f.knee_of(&before, i)));
    let standing = p.leg.iter().any(|l| matches!(l, Some(Leg::Foot(_))));
    if let Some(m) = p.shift.or(p.has_legs().then_some([0.0; 3])) {
        s.hips = vec3(m[0], -m[1], m[2]) * leg;
    }
    // legs by angles
    for side in [LEFT, RIGHT] {
        if let Some(Leg::Angles([fwd, out, twist, knee])) = p.leg[side] {
            let [u, l, a] = b.leg[side];
            f.set(&mut s, u, [out, fwd, twist]);
            f.set(&mut s, l, [knee, 0.0, 0.0]);
            f.set(&mut s, a, [0.0; 3]);
            let j = f.joints(&s);
            // the foot as given against the shin, 0 = square to it
            let shin = f.turned(&j, l);
            let mut j = j;
            f.aim(&mut s, &mut j, a, shin * Quat::from_rotation_x(-p.ankle[side].unwrap_or(0.0).to_radians()) * f.rest[a].turn);
            if let Some(t) = b.toes[side] { s.turn[t] = Quat::IDENTITY }
        }
    }
    let mut j = f.joints(&s);
    if !standing && p.has_legs() && !p.air {
        // the lowest part of the body rests on the ground
        s.hips.z -= lowest(f, &j) - p.shift.map_or(0.0, |m| m[2] * leg);
        j = f.joints(&s);
    }
    // feet on the ground
    let mut goals: [Option<(Foot, Vec3)>; 2] = [None, None];
    for side in [LEFT, RIGHT] {
        goals[side] = match &p.leg[side] {
            Some(Leg::Foot([out, front, turn, heel, up])) => {
                let hip = f.rest[b.leg[side][0]].at.x;
                let k = sign(side);
                let yaw = Quat::from_rotation_z((turn * k).to_radians());
                let pitch = heel.to_radians();
                let q = yaw * Quat::from_rotation_x(pitch);
                let sole = &f.sole[side];
                let ankle_rest = f.rest[b.leg[side][2]].at;
                // on the ball when the heel is up, on the heel when the toes are
                let point = if pitch < 0.0 { sole.heel } else if f.toes_flat { sole.roll } else { sole.ball };
                let high = point.z - sole.ball.z;
                let flat = vec3(hip + k * out * leg, -front * leg + (ankle_rest.y - f.rest[b.hips].at.y) * 0.5, up * leg + if f.toes_flat { high } else { 0.0 }) + yaw * vec3(point.x, point.y, 0.0);
                Some((Foot { ankle: flat - q * point, turn: q, toes: if *up > 0.03 { 0.0 } else { pitch.max(0.0) } }, Quat::from_rotation_z((turn * k * 0.8).to_radians()) * Vec3::NEG_Y))
            }
            None if !p.has_legs() && (p.shift.is_some() || p.hips.is_some()) => Some((keep[side].0, keep[side].1)),
            None if standing => Some((keep[side].0, keep[side].1)),
            _ => None,
        };
    }
    if standing {
        // as low as the feet ask for
        let most = (0..2).filter_map(|i| goals[i].map(|g| f.reach_height(&j, i, g.0.ankle, 0.995))).fold(f32::MAX, f32::min);
        s.hips.z = s.hips.z.min(most - f.rest[b.hips].at.z);
        j = f.joints(&s);
    }
    for side in [LEFT, RIGHT] {
        if let Some((foot, knee)) = &goals[side] {
            f.leg(&mut s, &mut j, side, foot, *knee);
        }
    }
    arms(f, &mut s, p)?;
    Ok(s)
}

/// Only shoulders, arms and hands of a pose.
pub fn arms(f: &Figure, s: &mut Stance, p: &Posture) -> Result<()> {
    let b = &f.bones;
    for side in [LEFT, RIGHT] {
        if let Some(sh) = b.shoulder[side] && (p.shoulder[side].is_some() || p.arm[side].is_some()) {
            let [a, c] = p.shoulder[side].unwrap_or_default();
            f.set(s, sh, [a, c, 0.0]);
        }
        if let Some(h) = &p.hand[side] { shape_hand(f, s, side, h)? }
        if let Some(Arm::Angles([raise, fwd, twist, bend, fore])) = p.arm[side] {
            // a hanging arm stays clear of the hips and the clothes; one that is bent or crosses the body is meant so
            let hangs = smoothstep(-30.0, -12.0, raise) * (1.0 - smoothstep(30.0, 80.0, bend));
            let raise = if raise < 45.0 && fwd < 45.0 { raise + (f.arm_clear(side) * (1.0 - fwd.abs() / 60.0) - raise).max(0.0) * hangs } else { raise };
            f.arm_angles(s, side, [raise, fwd, twist], [bend, fore]);
            f.set(s, b.arm[side][2], p.wrist[side].unwrap_or([0.0; 3]));
            let mut j = f.joints(s);
            let to = j[b.arm[side][1]].at - j[b.arm[side][0]].at;
            f.collar(s, &mut j, side, to);
        } else if let (None, Some(w)) = (&p.arm[side], p.wrist[side]) {
            f.set(s, b.arm[side][2], w);
        }
    }
    // hands that touch the other arm come second
    let mut order = [LEFT, RIGHT];
    if matches!(&p.arm[LEFT], Some(Arm::Goal { mark, .. }) if mark.starts_with('x')) { order = [RIGHT, LEFT] }
    for side in order {
        if let Some(Arm::Toward { at, touch }) = &p.arm[side] {
            let j = f.joints(s);
            let to = s.place(f.scale).inverse().transform_point3(*at);
            let shoulder = j[b.arm[side][0]].at;
            let d = (to - shoulder).normalize_or(Vec3::NEG_Y);
            let k = sign(side);
            let far = to.distance(shoulder) - 0.75 * f.size.hand;
            let wrist = shoulder + d * if *touch { far.clamp(0.25 * f.size.arm, 0.995 * f.size.arm) } else { 0.985 * f.size.arm };
            let palm = if *touch && d.z < -0.5 { Vec3::NEG_Y } else { vec3(-0.35 * k, 0.0, -1.0) };
            let palm = (palm - d * palm.dot(d)).normalize_or(d.any_orthonormal_vector());
            let mut j = j;
            f.arm(s, &mut j, side, &Grip { wrist, elbow: vec3(0.5 * k, 0.25, -1.0).normalize(), hand: Some([d, palm]) });
            continue;
        }
        let Some(Arm::Goal { mark, off, tip, fingers, palm, elbow }) = &p.arm[side] else { continue };
        let mut j = f.joints(s);
        let k = sign(side);
        let own = |v: Vec3| vec3(v.x * k, v.y, v.z);
        let (name, other) = match mark.strip_prefix('x') { Some(m) => (m, true), None => (&**mark, false) };
        let s2 = if other { 1 - side } else { side };
        let full = format!("{name}{}", ["L", "R"][s2]);
        // directions and offsets belong to the part of the body that is touched
        let at = f.marks.get(&*full).or(f.marks.get(name)).ok_or_else(|| {
            let mut all: Vec<&str> = f.marks.keys().map(|k| k.trim_end_matches(['L', 'R'])).collect();
            all.dedup();
            Error::not_found("place on the body", name, all)
        })?;
        let carrier = if f.arm_bones().contains(&at.0) { *b.spine.last().unwrap_or(&b.hips) } else { at.0 };
        let turn = f.turned(&j, carrier);
        let goal = f.carry(&j, at.0, at.1) + turn * own(*off) * f.size.hand;
        let (d, n) = (turn * own(*fingers), turn * own(*palm));
        let n = (n - d * n.dot(d)).normalize_or(d.any_orthonormal_vector());
        let long = f.size.hand;
        let wrist = if *tip { goal - d * long } else { goal - d * 0.45 * long - n * 0.13 * long };
        let elbow = f.turned(&j, *b.spine.last().unwrap_or(&b.hips)) * own(*elbow);
        f.arm(s, &mut j, side, &Grip { wrist, elbow, hand: Some([d, n]) });
        if let Some(w) = p.wrist[side] {
            let extra = f.body.turn(b.arm[side][2], w);
            s.turn[b.arm[side][2]] = (s.turn[b.arm[side][2]] * extra).normalize();
        }
    }
    Ok(())
}

/// The lowest point of a body, own axes.
pub fn lowest(f: &Figure, j: &[Joint]) -> f32 {
    let b = &f.bones;
    let leg = f.size.leg;
    let mut z = f32::MAX;
    for side in [LEFT, RIGHT] {
        z = z.min(f.sole_low(j, side));
        let [_, k, a] = b.leg[side];
        if let Some(p) = f.mark(j, ["kneeL", "kneeR"][side]) { z = z.min(p.z) }
        // the instep, for feet that lie on their back
        z = z.min((j[a].at + f.turned(j, a) * (f.sole[side].toe + vec3(0.0, 0.0, 0.05 * leg))).z).min(j[a].at.z - 0.03 * leg).min(j[k].at.z - 0.055 * leg);
        z = z.min(j[b.arm[side][1]].at.z - 0.04 * leg).min(j[b.arm[side][2]].at.z - 0.03 * leg);
        z = z.min(f.mark(j, ["palmL", "palmR"][side]).map_or(f32::MAX, |p| p.z - 0.005 * leg));
    }
    let h = j[b.hips];
    let t = f.turned(j, b.hips);
    // seat, back, sides
    for p in [vec3(0.09, 0.03, -0.12), vec3(-0.09, 0.03, -0.12), vec3(0.0, 0.13, 0.0), vec3(0.17, 0.0, 0.0), vec3(-0.17, 0.0, 0.0), vec3(0.0, -0.11, 0.0)] {
        z = z.min((h.at + t * p * leg).z);
    }
    if let Some(c) = b.spine.last() {
        let t = f.turned(j, *c);
        for p in [vec3(0.0, 0.13, 0.1), vec3(0.2, 0.05, 0.1), vec3(-0.2, 0.05, 0.1), vec3(0.0, -0.14, 0.1)] {
            z = z.min((j[*c].at + t * p * leg).z);
        }
    }
    for m in ["crown", "nape", "nose", "earL", "earR"] {
        z = z.min(f.mark(j, m).map_or(f32::MAX, |p| p.z));
    }
    z
}

/// A pose of the library, or one written in the notation.
pub fn pose(name: &str) -> Result<Posture> {
    if name.contains([':', '>']) {
        return name.parse();
    }
    let n = name.to_lowercase().replace([' ', '-'], "_");
    match POSES.iter().find(|p| p.0 == n) {
        Some(p) => p.2.parse(),
        None => Err(Error::not_found("pose", name, POSES.iter().map(|p| p.0))),
    }
}
/// name, when to use it, notation. The right side leads; `mirror` swaps.
pub const POSES: &[(&str, &str, &str)] = &[
    // standing about
    ("stand", "upright, at ease", "mv:0,0,-.004 hi:0,0,0 sp:0,0,0 hd:0,0,0 af:.02,0,9,0 aa:7,4,0,14 ah:relaxed as:0,0"),
    ("relaxed", "weight on one leg", "mv:-.075,.01,-.02 hi:0,5,-5 sp:1,-8,4 hd:1,4,2 rf:-.03,0,8,0 lf:.09,.06,30,0 aa:8,4,0,18 ah:relaxed as:0,0"),
    ("attention", "soldier", "mv:0,0,0 hi:0,0,0 sp:-4,0,0 hd:-1,0,0 af:-.06,0,20,0 aa:4,0,0,4 ah:flat as:1,-3"),
    ("hands_on_hips", "ready, or cross", "mv:0,0,-.01 hi:0,0,0 sp:-4,0,0 hd:-1,0,0 af:.12,0,14,0 aa>hip+.05,.1,.1@if/i/ob ah:hold as:2,0"),
    ("hand_on_hip", "sure of oneself", "mv:-.085,0,-.02 hi:0,7,-6 sp:0,-10,5 hd:0,6,0 rf:-.03,0,10,0 lf:.12,.07,32,0 ra>hip+.05,.1,.12@if/i/ob rh:hold la:10,4,0,14 lh:relaxed rs:3,0"),
    ("arms_crossed", "waiting, stubborn", "mv:-.03,0,-.01 hi:0,2,0 sp:-2,-2,0 hd:0,3,0 af:.09,0,14,0 ra>xelbow+-.1,.35,.1@iiu/b/do la>xelbow+.15,.42,-.05@iid/b/do ah:relaxed as:2,8"),
    ("sulk", "turned away, arms crossed", "mv:.06,0,-.02 hi:0,-4,14 sp:4,4,14 hd:-4,-8,28 af:.08,0,12,0 ra>xelbow+-.1,.35,.1@iiu/b/do la>xelbow+.15,.42,-.05@iid/b/do ah:relaxed as:6,8"),
    ("hands_behind_back", "polite, or hiding something", "mv:0,0,-.005 sp:-5,0,0 hi:0,0,0 hd:0,0,0 af:.03,0,10,0 ra>back+-.05,-.15,-.3@iid/b/ob la>back+-.05,-.35,-.2@iid/b/ob ah:relaxed as:0,-6"),
    ("hands_behind_head", "carefree", "mv:-.07,0,-.02 hi:0,5,0 sp:-6,-7,0 hd:-6,3,0 rf:-.02,0,10,0 lf:.1,.06,28,0 aa>nape+.35,-.25,-.1@iu/f/ou ah:open as:14,-4"),
    ("hands_in_pockets", "cool", "mv:-.06,.03,-.02 hi:-5,4,0 sp:7,-5,3 hd:3,4,0 rf:0,0,12,0 lf:.09,.06,26,0 aa>pocket+.02,.02,-.25@ddf/i/ob ah:flat as:3,2"),
    ("shy", "small, looks away", "mv:.02,0,-.02 hi:0,-2,8 sp:7,3,4 hd:13,8,-14 rf:-.05,.02,-9,0 lf:-.04,-.02,-6,0 ra>belly+-.12,.28,-.45@iid/b/do la>belly+-.16,.36,-.5@iid/b/do ah:relaxed as:7,8"),
    ("embarrassed", "hands at the cheeks", "mv:0,0,-.02 hi:0,-3,0 sp:9,3,0 hd:12,9,-10 af:-.05,0,-9,0 aa>cheek+.12,.08,-.05@uub/ib/di ah:open as:9,6"),
    ("confident", "chest out", "mv:-.05,0,-.01 hi:-2,3,-8 sp:-9,-4,6 hd:-4,4,0 rf:.04,0,12,0 lf:.12,.06,28,0 ra:18,-6,-14,30 la:16,-4,-14,24 ah:relaxed as:2,-6"),
    ("heroic", "wide stand, fists at the hips", "mv:0,0,-.03 hi:-2,0,0 sp:-9,0,0 hd:-7,0,0 af:.22,0,22,0 aa>hip+.08,.12,.15@if/ib/ob ah:fist as:3,-4"),
    ("model", "crossed legs, hand in the hair", "mv:-.1,.02,-.015 hi:0,9,-10 sp:-3,-14,9 hd:-2,9,6 rf:-.08,.0,6,0 lf:-.2,.14,14,8 ra>ear+.25,.0,.15@uub/ib/ouf rh:open la>hip+.05,.1,.12@if/i/ob lh:hold as:3,0"),
    ("lean_forward", "curious, hands behind", "mv:0,-.09,-.03 hi:24,0,0 sp:10,0,0 hd:-26,9,0 af:-.02,0,6,0 ra>back+-.05,-.1,-.2@iid/b/ob la>back+-.05,-.3,-.1@iid/b/ob ah:relaxed as:4,-6"),
    ("tiptoe", "reaching, peeking", "mv:0,.03,.11 hi:3,0,0 sp:-3,0,0 hd:-8,0,0 af:-.04,0,4,46 aa:16,-10,-20,16 aw:-40 ah:open"),
    // hands that speak
    ("wave", "hello", "mv:-.04,0,-.01 hi:0,3,0 sp:0,5,0 hd:0,-7,0 rf:0,0,8,0 lf:.07,.03,20,0 ra:78,24,82,96 rh:open la:8,4,0,14 lh:relaxed rs:8,0"),
    ("wave_both", "over here!", "mv:0,0,-.01 sp:-6,0,0 hd:-6,0,0 af:.1,0,10,0 aa:142,8,30,34 ah:open as:14,0"),
    ("point_front", "you!", "mv:.02,.05,-.03 hi:4,0,16 sp:3,0,14 hd:0,0,-24 rf:.04,.18,10,0 lf:.06,-.14,28,0 ra:14,86,0,4 rh:point la:14,-14,0,34 lh:relaxed rs:3,14"),
    ("point_up", "one thing, an idea", "mv:-.03,0,-.01 sp:-3,3,0 hd:-4,-4,0 af:.04,0,12,0 ra>ear+.55,.75,.55@u/if/dof rh:point la>hip+.05,.1,.12@if/i/ob lh:hold rs:4,4"),
    ("point_side", "over there", "mv:.05,0,-.015 hi:0,-4,-6 sp:0,3,-10 hd:0,3,-38 af:.08,0,14,0 ra:88,12,0,4 rh:point la:9,3,0,20 lh:relaxed rs:4,0"),
    ("stop", "no further", "mv:0,-.03,-.03 hi:-2,0,10 sp:-2,0,12 hd:0,0,-18 rf:.04,.14,8,0 lf:.06,-.14,26,0 ra:16,84,0,10 rw:-78 rh:flat la:14,-10,0,28 lh:open rs:2,10"),
    ("thumbs_up", "well done", "mv:-.05,0,-.015 hi:0,4,0 sp:-3,-4,-6 hd:-3,6,4 rf:0,0,10,0 lf:.09,.06,26,0 ra:22,46,0,74,0 rh:thumb la>hip+.05,.1,.12@if/i/ob lh:hold rs:3,6"),
    ("peace", "V sign beside the eye", "mv:-.08,0,-.02 hi:0,7,0 sp:-3,-9,-4 hd:-3,13,4 rf:-.02,0,8,0 lf:.1,.05,24,12 ra>temple+.5,.45,-.05@uui/f/do rh:peace la>hip+.05,.1,.12@if/i/ob lh:hold rs:7,4"),
    ("double_peace", "photo!", "mv:0,0,-.03 hi:-2,0,0 sp:-4,0,0 hd:-5,8,0 af:-.03,0,-5,0 aa>shoulder+.55,.75,.3@uuo/f/do ah:peace as:6,4"),
    ("ok_sign", "all right", "mv:-.05,0,-.015 hi:0,4,0 sp:-2,-4,0 hd:0,7,0 rf:0,0,10,0 lf:.09,.06,26,0 ra>shoulder+.5,.7,.35@uuo/f/do rh:ok la:8,4,0,16 lh:relaxed rs:3,3"),
    ("heart", "heart with both hands", "mv:0,0,-.015 sp:-3,0,0 hd:-2,7,0 af:-.03,0,4,0 aa>>chest+-.02,.75,.2@iiu/f/do ah:hold as:4,8"),
    ("salute", "yes, sir", "mv:0,0,0 hi:0,0,0 sp:-5,0,0 hd:-1,0,0 af:-.06,0,20,0 ra>>temple+.1,.08,0@iiuf/d/ouf rh:flat la:4,0,0,4 lh:flat rs:8,0"),
    ("come_here", "beckoning", "mv:-.04,0,-.02 hi:0,3,6 sp:2,-3,8 hd:2,5,-10 rf:.02,.05,10,0 lf:.08,-.03,24,0 ra:18,58,20,48,70 rw:18 rh:open la:9,2,0,22 lh:relaxed rs:2,8"),
    ("offer", "here you are", "mv:0,.04,-.02 hi:6,0,8 sp:6,0,8 hd:-4,4,-12 rf:.02,.1,10,0 lf:.05,-.06,24,0 ra:12,52,10,48,80 rh:flat la:9,4,0,26 lh:relaxed rs:2,12"),
    ("offer_both", "with both hands", "mv:0,.02,-.02 hi:10,0,0 sp:10,0,0 hd:-8,0,0 af:-.01,0,8,0 aa:8,50,6,46,78 ah:flat as:2,10"),
    ("shrug", "no idea", "mv:-.03,0,-.02 hi:0,3,0 sp:2,-3,0 hd:-3,12,0 af:.06,0,16,0 aa:22,16,46,92,84 aw:-18 ah:open as:22,4"),
    ("clap", "applause", "mv:0,0,-.01 sp:-2,0,0 hd:-2,0,0 af:.03,0,10,0 aa>chest+.02,.85,.1@ffu/i/do ah:flat as:3,6"),
    ("namaste", "palms together, a small bow", "mv:0,-.03,-.01 hi:5,0,0 sp:7,0,0 hd:10,0,0 af:-.04,0,6,0 aa>chest+.02,.42,.0@uuf/i/do ah:flat as:2,6"),
    ("pray", "please, please", "mv:0,0,-.02 sp:8,0,0 hd:16,0,0 af:-.04,0,2,0 aa>chin+.02,.55,-.45@uuf/i/do ah:flat as:8,8"),
    ("beg", "pleading, looks up", "mv:0,.05,-.07 hi:12,0,0 sp:8,0,0 hd:-24,6,0 rf:-.02,.08,2,0 lf:-.02,-.06,6,20 aa>chin+.02,.75,-.6@uuf/i/do ah:relaxed as:12,10"),
    ("bow", "greeting", "mv:0,-.12,-.01 hi:30,0,0 sp:16,0,0 hd:10,0,0 af:-.05,0,4,0 aa:3,24,0,6 ah:flat as:0,4"),
    ("bow_deep", "thanks, or sorry", "mv:0,-.24,-.03 hi:62,0,0 sp:26,0,0 hd:14,0,0 af:-.05,0,2,0 aa:3,34,0,8 ah:flat as:0,6"),
    ("apology", "hands together over the bowed head", "mv:0,-.1,-.06 hi:26,0,0 sp:22,0,0 hd:24,0,0 af:.02,0,4,0 aa>crown+.02,.35,.35@uuf/i/of ah:flat as:14,14"),
    ("curtsy", "holding the skirt", "mv:0,0,-.13 hi:4,0,0 sp:8,0,0 hd:10,4,0 rf:-.1,.1,14,0 lf:-.16,-.22,12,40 aa:34,8,-20,34 aw:0,10 ah:pinch as:0,0"),
    ("hand_on_heart", "honest, touched", "mv:-.03,0,-.01 hi:0,2,0 sp:0,-2,0 hd:4,5,0 af:.03,0,12,0 ra>heart+0,.12,0@iiu/b/do rh:flat la:8,4,0,16 lh:relaxed rs:2,4"),
    ("whisper", "a secret", "mv:.06,.04,-.03 hi:8,-4,10 sp:8,-4,10 hd:0,-8,14 rf:.02,.08,8,0 lf:.05,-.05,20,0 ra>mouth+.55,.18,.05@uuf/i/dof rh:flat la>hip+.05,.1,.1@if/i/ob lh:hold rs:6,8"),
    ("call", "shouting far", "mv:0,.05,-.02 hi:4,0,0 sp:-4,0,0 hd:-10,0,0 rf:.05,.1,12,0 lf:.07,-.08,24,0 aa>mouth+.5,.2,-.02@uuf/i/do ah:open as:8,8"),
    ("listen", "hand at the ear", "mv:-.06,.02,-.03 hi:4,5,-6 sp:4,-10,-10 hd:0,-15,14 rf:.03,.04,10,0 lf:.09,-.02,24,0 ra>ear+.12,.02,.02@uuf/if/oub rh:open la>hip+.05,.1,.1@if/i/ob lh:hold rs:8,0"),
    ("look_far", "hand over the eyes", "mv:0,.05,-.01 hi:4,0,0 sp:-2,0,0 hd:-5,0,0 rf:.04,.09,10,0 lf:.07,-.06,24,0 ra>>forehead+-.1,.22,.05@iiuf/d/ouf rh:flat la>hip+.05,.1,.12@if/i/ob lh:hold rs:9,4"),
    ("quiet", "finger on the lips", "mv:-.03,0,-.02 hi:3,2,0 sp:4,0,0 hd:4,-6,0 af:.02,0,10,0 ra>>mouth+-.02,.06,.12@uui/i/do rh:point la:9,4,0,26 lh:open rs:5,6"),
    // the head and the face
    ("think", "hand at the chin", "mv:-.05,0,-.01 hi:0,4,0 sp:3,-4,4 hd:5,7,-7 rf:0,0,10,0 lf:.09,.05,26,0 ra>chin+.02,.12,-.12@uui/b/di rh:hold la>xelbow+.0,.22,-.2@iiu/u/do lh:relaxed rs:3,8"),
    ("scratch_head", "puzzled", "mv:-.05,0,-.02 hi:0,4,0 sp:1,-6,0 hd:3,11,8 rf:0,0,10,0 lf:.08,.04,24,0 ra>nape+.4,.0,.3@iub/if/ou rh:claw la:9,4,0,18 lh:relaxed rs:14,0"),
    ("facepalm", "oh no", "mv:-.03,0,-.02 hi:0,2,0 sp:9,0,0 hd:17,-6,4 af:.04,0,12,0 ra>nose+.05,.12,.12@uui/b/dof rh:open la:7,5,0,14 lh:relaxed rs:7,8"),
    ("headache", "both hands on the head", "mv:0,0,-.06 hi:4,0,0 sp:16,0,0 hd:20,0,0 af:.0,0,2,0 aa>temple+.12,.05,.15@uui/ib/of ah:claw as:16,8"),
    ("cry", "hands at the eyes", "mv:0,0,-.03 hi:0,0,0 sp:16,0,0 hd:24,0,0 af:-.05,0,-6,0 aa>>eyes+.32,.12,-.02@uui/b/do ah:fist as:14,10"),
    ("yawn", "tired", "mv:-.04,-.03,-.01 hi:-3,3,0 sp:-11,-4,0 hd:-15,7,0 af:.04,0,14,0 ra>mouth+.05,.28,.0@iiu/b/dof rh:open la:120,-20,60,70 lh:fist rs:8,0 ls:16,0"),
    ("shout", "from the belly", "mv:0,.03,-.06 hi:8,0,0 sp:-10,0,0 hd:-18,0,0 rf:.14,.06,18,0 lf:.14,-.06,24,0 aa:32,-20,-30,42 ah:fist as:8,-10"),
    // feelings in the body
    ("cheer", "both arms up", "mv:0,0,.0 hi:-3,0,0 sp:-9,0,0 hd:-13,0,0 af:.09,0,12,10 aa:156,6,10,22 ah:open as:18,0"),
    ("victory", "one fist up", "mv:-.06,0,-.01 hi:0,5,8 sp:-8,-6,8 hd:-12,-6,-10 rf:.06,0,14,0 lf:.14,.04,26,8 ra:164,8,10,10 rh:fist la>hip+.05,.1,.12@if/i/ob lh:fist rs:18,0"),
    ("fist_pump", "yes!", "mv:0,0,-.09 hi:8,0,-8 sp:6,0,-14 hd:4,0,18 rf:.1,.04,14,0 lf:.12,-.05,20,0 ra:16,20,0,122,0 rh:fist la:22,10,0,84 lh:fist as:6,0"),
    ("surprised", "steps back, hands up", "mv:0,-.09,-.03 hi:-6,0,0 sp:-9,0,0 hd:-3,0,0 rf:.05,-.16,14,14 lf:.06,.06,14,0 aa:30,32,30,112,20 ah:open as:16,-2"),
    ("shocked", "hands at the mouth", "mv:0,-.05,-.03 hi:-3,0,0 sp:4,0,0 hd:2,0,0 af:-.04,0,0,0 aa>mouth+.12,.14,-.12@uui/b/do ah:open as:13,8"),
    ("scared", "pulled in, half away", "mv:.08,-.12,-.12 hi:4,-5,-22 sp:14,-6,-16 hd:-2,-4,30 rf:.0,.04,-6,0 lf:.04,-.18,14,20 ra>chin+.2,.6,-.3@uuf/f/di la>xshoulder+-.1,.25,-.1@iiu/b/do ah:claw as:18,14"),
    ("angry", "fists down, leaning in", "mv:0,.07,-.05 hi:8,0,0 sp:9,0,0 hd:-9,0,0 rf:.12,.1,16,0 lf:.12,-.08,24,0 aa:20,-13,-16,28 ah:fist as:11,-5"),
    ("sad", "shoulders hanging", "mv:0,-.01,-.02 hi:-2,0,0 sp:15,0,0 hd:25,4,0 af:-.02,0,3,0 aa:4,10,8,10 ah:relaxed as:-6,6"),
    ("despair", "on the knees, hands on the ground", "hi:44,0,0 sp:26,0,0 hd:26,0,0 al:46,8,0,120 at:-60 aa:10,72,0,14 aw:-62 ah:flat as:4,10"),
    ("on_knees", "beaten, arms hanging", "hi:2,0,0 sp:20,0,0 hd:28,0,0 al:0,8,0,88 at:-62 aa:6,12,6,8 ah:relaxed as:-6,6"),
    ("exhausted", "hands on the knees", "mv:0,-.17,-.13 hi:48,0,0 sp:16,0,0 hd:-16,0,0 af:.12,0,14,0 aa>knee+0,.03,.3@ddf/b/ob ah:hold as:10,6"),
    ("laugh", "hand on the belly", "mv:0,-.06,-.05 hi:10,2,0 sp:17,-4,0 hd:-15,6,0 af:.08,0,14,0 ra>belly+.05,.14,.1@iid/b/ob rh:open la:22,18,0,78 lh:open as:9,2"),
    ("hug_self", "cold, or lonely", "mv:0,0,-.03 hi:2,0,0 sp:12,0,0 hd:14,5,0 af:-.05,0,-4,0 ra>xshoulder+.12,.12,-.55@iiu/b/df la>xshoulder+.12,.22,-.75@iiu/b/df ah:open as:13,14"),
    ("stretch", "arms high, fingers up", "mv:0,0,.03 hi:-2,0,0 sp:-9,5,0 hd:-9,3,0 af:-.02,0,6,20 aa:172,6,30,8 aw:-30 ah:flat as:24,0"),
    // on the floor and on chairs
    ("sit", "on a chair", "hi:-3,0,0 sp:5,0,0 hd:-2,0,0 al:86,4,0,86 aa>knee+0,.02,.55@ffd/d/ob ah:relaxed as:0,2"),
    ("sit_relaxed", "leaning back, legs apart", "hi:-20,0,0 sp:9,0,0 hd:9,0,0 rl:74,14,6,62 ll:72,16,8,68 ra>knee+.0,-.6,1.0@ffd/d/ob la>knee+0,-.4,.7@ffd/d/ob ah:relaxed as:0,0"),
    ("sit_legs_crossed", "one leg over the other", "hi:-7,-3,0 sp:5,3,0 hd:-1,4,0 ll:88,0,0,88 rl:100,-22,0,74 ra>xknee+.0,.1,.62@fid/d/do la>knee+.0,-.5,.8@ffd/d/ob ah:relaxed"),
    ("sit_floor", "legs crossed on the ground", "hi:-4,0,0 sp:9,0,0 hd:-2,0,0 al:82,42,96,128 at:10 aa>knee+-.1,.05,.1@ffd/d/ob ah:relaxed"),
    ("hug_knees", "small, on the ground", "hi:-6,0,0 sp:30,0,0 hd:10,6,0 al:122,2,0,134 at:-8 ra>xknee+.1,.18,-.5@iif/b/of la>xknee+.1,.24,-.7@iif/b/of ah:hold as:8,12"),
    ("seiza", "sitting on the heels", "hi:0,0,0 sp:-2,0,0 hd:0,0,0 al:78,5,0,152 at:-64 aa>knee+-.12,-.75,.42@iif/d/ob ah:flat"),
    ("kneel", "on one knee", "hi:-2,0,0 sp:3,0,0 hd:0,0,0 rl:-4,3,0,92 rt:14 ll:90,6,0,90 ra:9,2,0,22 rh:relaxed la>knee+0,-.1,.42@fid/d/ob lh:relaxed"),
    ("propose", "marry me", "hi:-2,0,0 sp:-4,0,4 hd:-14,0,-4 rl:-4,3,0,92 rt:14 ll:90,6,0,90 ra:12,58,10,46,84 rh:flat la>heart+0,.12,0@iiu/b/do lh:flat rs:2,10"),
    ("crouch", "low, ready", "mv:0,-.04,-.46 hi:28,0,0 sp:14,0,0 hd:-34,0,0 rf:.08,.12,16,0 lf:.1,-.16,24,34 ra:26,44,0,58 la:26,30,0,66 ah:open as:6,4"),
    ("squat", "sitting on the haunches", "mv:0,-.12,-.62 hi:26,0,0 sp:20,0,0 hd:-28,0,0 af:.14,.02,26,0 aa>knee+-.1,.55,.1@ffd/i/ob ah:relaxed as:4,8"),
    ("hero_landing", "fist on the ground", "hi:34,0,-12 sp:26,0,-14 hd:-26,0,22 ll:112,16,0,122 lt:20 rl:16,26,10,92 rt:22 ra:6,70,0,16 rh:fist la:88,-42,0,14 lh:open rs:4,10"),
    ("lie_back", "on the back", "hi:-88,0,0 sp:-2,0,0 hd:4,0,0 rl:2,8,6,4 ll:2,8,6,4 at:-30 aa:24,0,0,12 ah:relaxed"),
    ("lie_daydream", "on the back, hands under the head", "hi:-88,0,0 sp:-2,0,0 hd:14,0,0 rl:44,4,0,86 ll:4,8,6,6 lt:-30 rt:0 aa>nape+.3,.0,.1@iu/f/ou ah:open"),
    ("lie_front", "on the belly, chin in the hands", "hi:80,0,0 sp:-46,0,0 hd:-34,0,0 rl:-8,4,0,74 ll:-8,4,0,30 at:-40 aa>chin+.3,-.05,-.12@uub/ib/d ah:open as:10,10"),
    ("sleep", "on the side", "hi:-4,90,0 sp:10,0,0 hd:12,6,0 rl:48,0,0,72 ll:32,0,0,58 at:-20 la>cheek+.1,.05,-.1@uub/i/f ra>xelbow+0,.3,0@iiu/b/f ah:flat"),
    // work with things
    ("phone", "at the ear", "mv:-.06,0,-.02 hi:0,5,0 sp:1,-6,0 hd:3,-7,4 rf:0,0,10,0 lf:.09,.05,26,0 ra>ear+.1,.02,-.12@uuf/i/do rh:phone la>xelbow+.05,.24,-.15@iiu/b/do lh:relaxed rs:4,2"),
    ("texting", "looks at the phone", "mv:-.04,0,-.02 hi:0,3,0 sp:8,-3,0 hd:22,0,0 rf:0,0,10,0 lf:.08,.04,24,0 ra>chest+.05,.95,-.35@uuf/b/do rh:phone la:9,4,0,18 lh:relaxed rs:1,6"),
    ("read", "book in both hands", "mv:-.03,0,-.01 hi:0,2,0 sp:6,0,0 hd:22,0,0 af:.03,0,10,0 aa>chest+.42,.85,-.35@ffu/iu/do ah:hold as:1,6"),
    ("write", "at a table", "sp:14,-3,0 hd:20,-4,0 ra>belly+.35,1.1,.1@ffi/d/ob rh:pinch la>belly+.45,.9,.05@ffi/d/ob lh:flat"),
    ("type", "at a keyboard", "sp:7,0,0 hd:7,0,0 aa>belly+.28,1.2,.12@ffi/d/ob ah:hold as:2,6"),
    ("drink", "cup at the lips", "mv:-.03,0,-.01 hi:0,2,0 sp:-4,0,0 hd:-11,0,0 af:.03,0,10,0 ra>mouth+.32,.34,-.1@iiu/b/do rh:hold la:8,4,0,16 lh:relaxed rs:4,6"),
    ("eat", "spoon to the mouth", "sp:9,0,0 hd:6,0,0 ra>mouth+.45,.42,-.2@iiu/bd/do rh:pinch la>belly+.4,.9,-.05@ffi/d/ob lh:flat rs:3,6"),
    ("carry", "a box in both arms", "mv:0,-.05,-.03 hi:-4,0,0 sp:-6,0,0 hd:0,0,0 af:.08,0,12,0 aa:12,38,0,64,60 ah:flat as:2,6"),
    ("push", "against a wall", "mv:0,.12,-.17 hi:30,0,0 sp:12,0,0 hd:-24,0,0 rf:.04,.1,8,0 lf:.05,-.5,10,34 aa:10,66,0,38 aw:-64 ah:flat as:4,12"),
    ("pull", "a heavy rope", "mv:0,-.26,-.2 hi:-18,0,0 sp:2,0,0 hd:4,0,0 rf:.06,.2,12,0 lf:.08,-.08,22,0 ra:14,66,0,28 la:14,54,0,58 ah:fist as:2,12"),
    ("reach_up", "for the top shelf", "mv:-.04,.03,.09 hi:2,5,0 sp:-5,-8,0 hd:-26,-6,-8 rf:-.02,0,6,40 lf:.05,-.06,14,46 ra:168,12,10,6 rh:open la:14,8,0,34 lh:open rs:24,0"),
    // action
    ("fight", "guard up, side on", "mv:0,-.01,-.1 hi:6,0,-34 sp:8,0,4 hd:-6,0,28 lf:.02,.2,8,0 rf:.04,-.24,52,16 la:18,52,0,96 ra>chin+.25,.5,-.25@uuf/i/do ah:fist as:9,8"),
    ("kung_fu", "open hands, back leg bent", "mv:0,-.14,-.22 hi:-3,0,-30 sp:-3,0,4 hd:0,0,26 lf:0,.28,6,0 rf:.04,-.2,58,0 la:14,78,0,28 lw:-46 lh:flat ra>belly+.1,.35,.25@ffu/u/ob rh:flat as:0,4"),
    ("crane", "on one leg", "mv:-.07,0,-.02 hi:0,0,0 sp:-4,0,0 hd:-2,0,0 rf:-.08,0,10,0 ll:104,4,0,102 lt:-26 aa:112,6,0,44 aw:64 ah:pinch as:10,0"),
    ("punch", "straight from the shoulder", "mv:0,.14,-.14 hi:10,0,26 sp:6,0,28 hd:0,0,-46 rf:.02,-.3,46,30 lf:.04,.24,10,0 ra:8,88,0,2,-70 rh:fist la>chin+.3,.35,-.3@uuf/i/do lh:fist rs:6,22"),
    ("uppercut", "from below", "mv:0,.08,.0 hi:-6,0,28 sp:-13,0,26 hd:-12,0,-44 rf:.04,-.12,30,40 lf:.06,.16,12,0 ra:26,128,0,74,-10 rh:fist la>chin+.35,.3,-.45@uuf/i/do lh:fist rs:16,10"),
    ("kick", "to the side, high", "mv:.12,-.02,-.02 hi:-8,28,58 sp:4,-10,-30 hd:0,-6,-30 lf:-.04,0,54,0 rl:62,50,-10,4 rt:16 ra:34,-22,0,46 la>chin+.3,.5,-.4@uuf/i/do ah:fist"),
    ("flying_kick", "through the air", "air mv:0,0,.5 hi:-22,10,46 sp:16,-6,-22 hd:0,-4,-28 rl:92,14,0,2 rt:20 ll:38,18,0,118 lt:-20 ra:48,-34,0,46 la:24,56,0,88 ah:fist"),
    ("block", "forearms crossed", "mv:0,-.09,-.13 hi:4,0,0 sp:10,0,0 hd:10,0,0 rf:.08,.12,14,0 lf:.1,-.2,30,0 ra>chin+-.12,.85,.05@uui/b/do la>chin+-.12,.7,-.05@uui/b/do ah:fist as:12,14"),
    ("sword_ready", "both hands on the hilt", "mv:0,-.02,-.12 hi:4,0,-16 sp:3,0,6 hd:-3,0,10 rf:.03,.18,8,0 lf:.05,-.24,30,20 ra>belly+.02,.95,.2@ffi/ui/do la>belly+-.02,.65,.0@ffi/ui/do ah:hold as:3,10"),
    ("sword_high", "about to strike", "mv:0,.05,-.1 hi:0,0,-14 sp:-9,0,0 hd:0,0,12 rf:.04,.22,8,0 lf:.06,-.26,30,26 ra>crown+.05,.1,.55@bbi/ui/of la>crown+.0,.38,.4@bbi/ui/of ah:hold as:20,4"),
    ("slash", "after the cut", "mv:0,.16,-.28 hi:14,0,26 sp:16,0,26 hd:-14,0,-34 rf:.06,.36,8,0 lf:.08,-.42,26,34 ra>xhip+.3,.55,.1@fid/i/do la>hip+.1,.45,.1@ffd/i/ob ah:hold as:4,14"),
    ("aim", "bow and arrow", "mv:0,0,-.05 hi:0,0,-62 sp:-2,0,-14 hd:0,0,68 lf:.08,.06,8,0 rf:.1,-.04,20,0 la:92,2,0,3 lh:fist ra>cheek+.25,.2,-.1@ffu/i/oub rh:claw rs:8,-8"),
    ("cast", "a spell from both palms", "mv:0,.1,-.14 hi:10,0,0 sp:2,0,0 hd:-8,0,0 rf:.08,.26,10,0 lf:.1,-.28,26,24 aa:16,82,0,14 aw:-72 ah:claw as:4,14"),
    ("cast_up", "calling power from the sky", "mv:0,0,-.03 hi:-2,0,0 sp:-13,0,0 hd:-20,0,0 af:.14,0,18,0 ra:158,14,40,14 la:40,-8,40,30,70 ah:claw as:14,0"),
    ("run_pose", "a full stride", "air mv:0,0,.06 hi:14,0,8 sp:8,0,-16 hd:-14,0,8 rl:-28,2,0,62 rt:-30 ll:74,0,0,84 lt:8 ra:16,44,0,88 la:18,-44,0,86 ah:fist"),
    ("jump_joy", "up in the air", "air mv:0,0,.42 hi:-6,0,0 sp:-10,0,0 hd:-14,0,0 rl:18,10,0,102 ll:-6,12,0,78 at:-34 aa:148,4,20,24 ah:open as:16,0"),
    ("fly", "arms ahead", "air mv:0,0,.5 hi:74,0,0 sp:2,0,0 hd:-52,0,0 rl:-4,3,0,4 ll:4,3,0,26 at:-44 ra:176,8,0,3 rh:fist la:18,-24,0,20 lh:fist"),
    ("fall", "backwards through the air", "air mv:0,0,.45 hi:-52,0,0 sp:18,0,0 hd:22,0,0 rl:58,12,0,44 ll:36,16,0,66 aa:86,42,0,36 ah:open as:6,8"),
    ("sneak", "on the toes, hands ready", "mv:0,.05,-.19 hi:26,0,0 sp:13,0,0 hd:-32,0,0 rf:0,.24,4,0 lf:.02,-.2,14,40 aa:26,52,0,104 aw:34 ah:claw as:14,8"),
    ("dance_disco", "one finger to the sky", "mv:-.11,0,-.05 hi:0,13,8 sp:-4,-18,-6 hd:-10,-9,-24 rf:.1,0,18,0 lf:.2,.04,30,26 ra:148,-4,0,3 rh:point la>hip+.05,.1,.12@if/i/ob lh:hold rs:16,0"),
    ("dance_ballet", "on one toe", "mv:-.03,0,.1 hi:-2,0,0 sp:-6,0,0 hd:-6,8,0 rf:-.1,0,20,52 ll:66,64,60,108 lt:-50 aa:152,16,10,34 ah:relaxed as:2,0"),
    ("dance_bollywood", "hands high, hip out", "mv:-.13,0,-.08 hi:0,16,10 sp:-4,-20,0 hd:-4,-10,-8 rf:-.03,0,20,0 lf:.22,.06,36,14 ra:138,14,60,64 rw:-40 la:80,12,70,84 lw:-46 ah:open as:12,0"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_library_reads() {
        for (n, _, text) in POSES {
            let p: Posture = text.parse().unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(p.clone().mirrored().mirrored(), p, "{n}");
            for h in p.hand.iter().flatten() {
                assert!(hand_shapes().any(|s| s == h), "{n}: {h}");
            }
        }
        assert!(POSES.len() >= 60);
        for (bad, why) in [("ra:1,x", "is not a number"), ("zz:1", "is no part"), ("ra:1,2,3,4,5,6", "more than 5"), ("ra>chin+0,0,0@q", "use the letters")] {
            assert!(bad.parse::<Posture>().unwrap_err().to_string().contains(why), "{bad}");
        }
    }
}
