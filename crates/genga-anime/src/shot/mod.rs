//! Camera work: how large a subject stands in the frame, from where it is seen, how the camera moves.
//! Positions in metres in the world; nothing here knows the document.

mod script;
mod take;
pub use script::{Beat, Known, Mistake, Voice, What, read as read_script, short};
pub use take::*;

use crate::motion::{Figure, Stance};
use genga_core::*;

/// How much of the subject the frame shows, from far to near.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size { ExtremeWide, Wide, MediumWide, Medium, MediumClose, CloseUp, ExtremeCloseUp }
impl Size {
    pub const NAMES: [(&'static str, Size); 7] = [
        ("extreme_wide", Size::ExtremeWide),
        ("wide", Size::Wide),
        ("medium_wide", Size::MediumWide),
        ("medium", Size::Medium),
        ("medium_close", Size::MediumClose),
        ("close_up", Size::CloseUp),
        ("extreme_close_up", Size::ExtremeCloseUp),
    ];
    pub fn parse(n: &str) -> Result<Size> {
        let k = plain(n);
        let k = match &*k {
            "establishing" | "very_wide" | "extreme_long" | "els" | "ews" => "extreme_wide",
            "full" | "full_shot" | "long" | "ws" | "ls" | "fs" => "wide",
            "cowboy" | "american" | "medium_long" | "mws" | "mls" => "medium_wide",
            "waist" | "mid" | "ms" => "medium",
            "bust" | "medium_close_up" | "mcu" => "medium_close",
            "close" | "closeup" | "face" | "cu" => "close_up",
            "extreme_close" | "eyes" | "detail" | "ecu" | "xcu" => "extreme_close_up",
            k => k,
        };
        Self::NAMES.iter().find(|x| x.0 == k).map(|x| x.1).ok_or_else(|| Error::not_found("shot size", n, Self::NAMES.map(|x| x.0)))
    }
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize].0
    }
    /// The lens such a shot is usually taken with, mm on a 36 mm frame.
    pub fn lens(self) -> f32 {
        [24.0, 32.0, 40.0, 50.0, 60.0, 80.0, 100.0][self as usize]
    }
}
/// Lower case, words joined by `_`, without a trailing "shot".
pub(crate) fn plain(n: &str) -> String {
    let k = n.trim().to_lowercase().replace([' ', '-'], "_");
    k.strip_suffix("_shot").map(String::from).unwrap_or(k)
}

/// Where the camera stands to the subject, up and down or relative to somebody else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Angle { EyeLevel, Low, High, Top, Worm, Dutch, OverShoulder, Pov }
impl Angle {
    pub const NAMES: [(&'static str, Angle); 8] = [
        ("eye_level", Angle::EyeLevel),
        ("low", Angle::Low),
        ("high", Angle::High),
        ("top", Angle::Top),
        ("worm", Angle::Worm),
        ("dutch", Angle::Dutch),
        ("over_shoulder", Angle::OverShoulder),
        ("pov", Angle::Pov),
    ];
    pub fn parse(n: &str) -> Result<Angle> {
        let k = plain(n);
        let k = match &*k {
            "eye" | "level" | "normal" | "neutral" => "eye_level",
            "low_angle" | "from_below" => "low",
            "high_angle" | "from_above" => "high",
            "bird" | "birds_eye" | "bird's_eye" | "overhead" | "top_down" => "top",
            "worms_eye" | "ground" => "worm",
            "tilted" | "canted" => "dutch",
            "over_the_shoulder" | "ots" | "shoulder" => "over_shoulder",
            "point_of_view" | "first_person" | "subjective" => "pov",
            k => k,
        };
        Self::NAMES.iter().find(|x| x.0 == k).map(|x| x.1).ok_or_else(|| Error::not_found("angle", n, Self::NAMES.map(|x| x.0)))
    }
    pub fn name(self) -> &'static str {
        Self::NAMES.iter().find(|x| x.1 == self).unwrap().0
    }
    /// Degrees the camera stands above the subject.
    pub fn elevation(self) -> f32 {
        match self { Angle::Low => -20.0, Angle::High => 27.0, Angle::Top => 78.0, Angle::Worm => -42.0, Angle::Dutch => -4.0, _ => 0.0 }
    }
}

/// What the camera does during the shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move { Static, PushIn, PullOut, PanLeft, PanRight, TiltUp, TiltDown, TruckLeft, TruckRight, OrbitLeft, OrbitRight, CraneUp, CraneDown, Follow, PanWith, Handheld, WhipPan, DollyZoom, CrashZoom }
impl Move {
    pub const NAMES: [(&'static str, Move); 19] = [
        ("static", Move::Static),
        ("push_in", Move::PushIn),
        ("pull_out", Move::PullOut),
        ("pan_left", Move::PanLeft),
        ("pan_right", Move::PanRight),
        ("tilt_up", Move::TiltUp),
        ("tilt_down", Move::TiltDown),
        ("truck_left", Move::TruckLeft),
        ("truck_right", Move::TruckRight),
        ("orbit_left", Move::OrbitLeft),
        ("orbit_right", Move::OrbitRight),
        ("crane_up", Move::CraneUp),
        ("crane_down", Move::CraneDown),
        ("follow", Move::Follow),
        ("pan_with", Move::PanWith),
        ("handheld", Move::Handheld),
        ("whip_pan", Move::WhipPan),
        ("dolly_zoom", Move::DollyZoom),
        ("crash_zoom", Move::CrashZoom),
    ];
    pub fn parse(n: &str) -> Result<Move> {
        let k = plain(n);
        let k = match &*k {
            "none" | "still" | "hold" | "locked" | "fixed" => "static",
            "push" | "dolly_in" | "zoom_in" | "in" => "push_in",
            "pull" | "pull_back" | "dolly_out" | "zoom_out" | "out" => "pull_out",
            "pan" => "pan_right",
            "tilt" => "tilt_up",
            "truck" | "slide" | "slide_right" => "truck_right",
            "slide_left" => "truck_left",
            "orbit" | "arc" | "arc_right" => "orbit_right",
            "arc_left" => "orbit_left",
            "crane" | "pedestal_up" | "boom_up" => "crane_up",
            "pedestal_down" | "boom_down" => "crane_down",
            "track" | "tracking" | "dolly" | "steadicam" => "follow",
            "pan_follow" => "pan_with",
            "hand_held" | "shaky" => "handheld",
            "whip" => "whip_pan",
            "vertigo" | "zolly" => "dolly_zoom",
            "snap_zoom" => "crash_zoom",
            k => k,
        };
        Self::NAMES.iter().find(|x| x.0 == k).map(|x| x.1).ok_or_else(|| Error::not_found("camera move", n, Self::NAMES.map(|x| x.0)))
    }
    pub fn name(self) -> &'static str {
        Self::NAMES.iter().find(|x| x.1 == self).unwrap().0
    }
}

/// Something to look at, at one moment.
#[derive(Clone, Debug)]
pub struct Target {
    pub person: bool,
    pub crown: Vec3,
    pub chin: Vec3,
    pub eyes: Vec3,
    pub chest: Vec3,
    pub hips: Vec3,
    /// between the feet
    pub feet: Vec3,
    /// where it faces, level
    pub front: Vec3,
    /// where the head points
    pub face: Vec3,
    pub mouth: Vec3,
    /// chin to crown
    pub head: f32,
    /// of the whole when it stands
    pub height: f32,
    /// half its width
    pub half: f32,
    /// its outline: hands, feet, shoulders, or the corners of the box
    pub outline: Vec<Vec3>,
}
impl Target {
    pub fn person(f: &Figure, s: &Stance) -> Target {
        let (j, m) = (f.joints(s), s.place(f.scale));
        let h = f.size.height;
        let mark = |n: &str, or: f32| m.transform_point3(f.mark(&j, n).unwrap_or(vec3(0.0, 0.0, or * h)));
        let head = (f.size.head * f.scale).max(0.02);
        let look = f.bones.head.last().map(|b| m.transform_vector3(f.turned(&j, *b) * Vec3::NEG_Y)).unwrap_or(s.front());
        // a head that is turned counts half; one that looks at the floor not at all
        let front = (look.with_z(0.0) * 0.5 + s.front() * 0.6).normalize_or(s.front());
        let (crown, chin) = (mark("crown", 1.0), mark("chin", 0.87));
        let ends: Vec<Vec3> = (0..2).flat_map(|k| f.bones.arm[k].iter().chain(&f.bones.leg[k]).chain(&f.bones.toes[k])).map(|b| m.transform_point3(j[*b].at)).collect();
        let feet = m.transform_point3(vec3(0.0, 0.0, 0.0));
        let low = ends.iter().map(|p| p.z).fold(crown.z, f32::min).min(feet.z.max(crown.z - h * f.scale));
        let chest = mark("chest", 0.72);
        let hips = f.bones.hips;
        let mut outline = ends;
        outline.extend([crown, chin, feet.with_z(low)]);
        let (eyes, face) = (mark("eyes", 0.93), look.normalize_or(front));
        Target { person: true, crown, chin, eyes, face, mouth: chin.lerp(eyes, 0.35) + face * 0.08 * head, chest, hips: m.transform_point3(j[hips].at), feet: feet.with_z(low), front, head, height: h * f.scale, half: f.size.shoulders * f.scale * 0.5, outline }
    }
    /// A thing by the corners of its box, seen from its -Y side.
    pub fn thing(corners: &[Vec3], front: Vec3) -> Target {
        let b = Aabb::from_points(corners);
        let (c, size) = (b.center(), b.size().max(Vec3::splat(0.002)));
        let up = Vec3::Z * size.z * 0.5;
        Target { person: false, crown: c + up, chin: c - up * 0.2, eyes: c, face: front.normalize_or(Vec3::NEG_Y), mouth: c, chest: c, hips: c, feet: c - up, front: front.with_z(0.0).normalize_or(Vec3::NEG_Y), head: size.max_element() * 0.4, height: size.z, half: size.truncate().max_element() * 0.5, outline: corners.to_vec() }
    }
    fn middle(&self) -> Vec3 {
        if self.person { self.hips } else { self.eyes }
    }
    /// Distance of a point from the line crown - hips - feet.
    pub fn near(&self, p: Vec3) -> f32 {
        let to = |a: Vec3, b: Vec3| {
            let d = b - a;
            (a + d * ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0)).distance(p)
        };
        to(self.crown, self.hips).min(to(self.hips, self.feet))
    }
}

/// What has to be in the frame: its middle, how many metres it is high there, and points that may not be cut off.
#[derive(Clone, Debug)]
pub struct Framing {
    pub middle: Vec3,
    pub height: f32,
    pub keep: Vec<Vec3>,
    pub eyes: Vec3,
}
/// The frame of a size around one or several subjects.
pub fn framing(all: &[Target], size: Size) -> Framing {
    let one = |t: &Target| -> Framing {
        let (h, tall) = (t.head, t.height);
        if !t.person {
            let k = [6.0, 2.3, 1.7, 1.3, 1.02, 0.7, 0.38][size as usize];
            let big = t.outline.iter().map(|p| p.distance(t.eyes)).fold(0.0, f32::max) * 2.0;
            // the box from its corners: about its height or its width, whichever is more
            let high = (t.height * k).max(big * 0.45 * k).max(0.02);
            return Framing { middle: t.eyes, height: high, keep: if size <= Size::Medium { t.outline.clone() } else { vec![] }, eyes: t.eyes };
        }
        // down along the body, from the crown
        let down = (t.hips - t.crown).normalize_or(Vec3::NEG_Z);
        let below = |a: f32, over: f32| (t.crown - down * over + down * a * 0.5, a);
        let thigh = tall * 0.60;
        let ((middle, height), keep) = match size {
            Size::ExtremeWide => {
                let high = 5.0 * tall;
                ((t.feet + Vec3::Z * high * 0.24, high), vec![t.crown, t.feet])
            }
            Size::Wide => {
                let b = Aabb::from_points(&t.outline);
                let high = (b.size().z * 1.2).max(0.8 * tall);
                ((b.center().with_z(b.min.z + b.size().z * 0.5 + 0.015 * tall), high), t.outline.clone())
            }
            Size::MediumWide => (below(thigh + 0.30 * h, 0.30 * h), vec![]),
            Size::Medium => (below(tall * 0.44 + 0.28 * h, 0.28 * h), vec![]),
            Size::MediumClose => (below(2.05 * h, 0.22 * h), vec![]),
            Size::CloseUp => (below(1.46 * h, 0.05 * h), vec![]),
            Size::ExtremeCloseUp => ((t.eyes, 0.66 * h), vec![]),
        };
        let mut keep = keep;
        if size > Size::Wide && size < Size::ExtremeCloseUp {
            // both sides of the head, and the shoulders as long as they matter
            let r = if size >= Size::CloseUp { 0.45 * h } else { t.half.max(0.5 * h) };
            for a in 0..6 {
                keep.push(t.eyes + Quat::from_rotation_z(a as f32 * 1.0472) * Vec3::X * r);
            }
        }
        Framing { middle, height, keep, eyes: t.eyes }
    };
    let f: Vec<Framing> = all.iter().map(one).collect();
    if f.len() == 1 { return f.into_iter().next().unwrap() }
    let n = f.len().max(1) as f32;
    let top = f.iter().map(|f| f.middle.z + f.height / 2.0).fold(f32::MIN, f32::max);
    let low = f.iter().map(|f| f.middle.z - f.height / 2.0).fold(f32::MAX, f32::min);
    let b = Aabb::from_points(&f.iter().map(|f| f.middle).collect::<Vec<_>>());
    let mut keep: Vec<Vec3> = f.iter().flat_map(|f| f.keep.clone()).collect();
    if size > Size::Wide {
        // nobody may lose the top of the head or a shoulder
        for t in all {
            keep.push(t.crown);
            if t.person {
                for a in 0..6 { keep.push(t.eyes + Quat::from_rotation_z(a as f32 * 1.0472) * Vec3::X * t.half * 1.25) }
            }
        }
    }
    Framing { middle: b.center().with_z((top + low) / 2.0), height: top - low, keep, eyes: f.iter().map(|f| f.eyes).sum::<Vec3>() / n }
}
