//! Every expression as a pose of the face.

use super::head::{Mouth, Pose};
use genga_core::ExpressionOverride::{self, *};

pub struct Face {
    pub name: &'static str,
    pub pose: Pose,
    /// what it does to blinking and to the mouth shapes
    pub blink: ExpressionOverride,
    pub mouth: ExpressionOverride,
    /// colour in the cheeks, 0 .. 1
    pub blush: f32,
    pub tears: f32,
}

/// A calm face.
pub fn rest() -> Pose {
    Pose { mouth: Mouth { smile: 0.22, ..Default::default() }, ..Default::default() }
}

/// All expressions, `neutral` first. Separate controls for brows and lids are at the end.
pub fn faces() -> Vec<Face> {
    let r = rest();
    let two = |v: f32| [v, v];
    let mut all: Vec<Face> = vec![];
    let mut add = |name, pose, blink, mouth| all.push(Face { name, pose, blink, mouth, blush: 0.0, tears: 0.0 });
    let m = |wide: f32, up: f32, down: f32, smile: f32| Mouth { wide, up, down, smile, ..Default::default() };
    add("neutral", r, None, None);
    add("happy", Pose { lower: two(0.50), brow: two(0.45), brow_in: two(0.1), mouth: Mouth { teeth: 0.18, tongue: 0.42, ..m(0.42, 0.004, 0.066, 1.35) }, ..r }, None, Blend);
    add("angry", Pose { slant: two(0.95), lower: two(0.25), brow_in: two(-0.95), brow_out: two(0.50), frown: 1.0, iris: -0.12, mouth: Mouth { teeth: 0.34, ..m(0.05, 0.010, 0.030, -1.6) }, ..r }, None, Blend);
    add("sad", Pose { slant: two(-0.95), lid: two(0.16), brow_in: two(1.0), brow_out: two(-0.65), look: [0.0, -0.045], mouth: m(-0.24, 0.0, 0.0, -2.0), ..r }, None, None);
    add("relaxed", Pose { lid: two(1.0), joy: two(0.0), brow: two(0.18), brow_out: two(-0.15), mouth: m(0.10, 0.0, 0.0, 1.0), ..r }, Block, None);
    add("surprised", Pose { wide: two(1.15), brow: two(1.15), iris: -0.38, mouth: Mouth { round: 1.0, tongue: 0.25, ..m(-0.50, 0.018, 0.050, 0.0) }, ..r }, Blend, Blend);
    // mouth shapes
    add("aa", Pose { mouth: Mouth { teeth: 0.14, tongue: 0.36, ..m(0.02, 0.008, 0.066, 0.3) }, ..r }, None, None);
    add("ih", Pose { mouth: Mouth { teeth: 0.55, tongue: 0.0, ..m(0.28, 0.006, 0.020, 0.45) }, ..r }, None, None);
    add("ou", Pose { mouth: Mouth { round: 1.0, ..m(-0.62, 0.010, 0.018, 0.0) }, ..r }, None, None);
    add("ee", Pose { mouth: Mouth { teeth: 0.30, tongue: 0.30, ..m(0.14, 0.007, 0.036, 0.35) }, ..r }, None, None);
    add("oh", Pose { mouth: Mouth { round: 1.0, tongue: 0.22, ..m(-0.36, 0.015, 0.044, 0.0) }, ..r }, None, None);
    add("blink", Pose { lid: two(1.0), brow: two(-0.06), ..r }, None, None);
    add("blinkLeft", Pose { lid: [1.0, 0.0], brow: [-0.06, 0.0], ..r }, None, None);
    add("blinkRight", Pose { lid: [0.0, 1.0], brow: [0.0, -0.06], ..r }, None, None);
    add("lookUp", Pose { look: [0.0, 0.16], ..r }, None, None);
    add("lookDown", Pose { look: [0.0, -0.13], lid: two(0.10), ..r }, None, None);
    add("lookLeft", Pose { look: [0.17, 0.0], ..r }, None, None);
    add("lookRight", Pose { look: [-0.17, 0.0], ..r }, None, None);
    // more moods
    add("smile", Pose { lower: two(0.25), brow: two(0.12), mouth: m(0.22, 0.0, 0.0, 1.35), ..r }, None, None);
    add("laugh", Pose { lid: two(1.0), joy: two(1.0), brow: two(0.45), mouth: Mouth { teeth: 0.18, tongue: 0.45, ..m(0.55, 0.006, 0.088, 1.25) }, ..r }, Block, Blend);
    add("grin", Pose { lower: two(0.38), brow_in: two(-0.25), brow_out: two(0.35), mouth: Mouth { teeth: 1.0, ..m(0.62, 0.003, 0.034, 1.35) }, ..r }, None, Blend);
    add("smirk", Pose { lid: two(0.22), brow: [0.45, -0.18], brow_in: [0.0, -0.3], mouth: Mouth { skew: 1.35, x: 0.010, ..m(0.12, 0.0, 0.0, 0.5) }, ..r }, None, None);
    add("cry", Pose { lid: two(1.0), joy: two(0.0), slant: two(-0.6), brow_in: two(1.1), brow_out: two(-0.7), mouth: Mouth { teeth: 0.12, tongue: 0.35, wave: 0.6, ..m(0.12, 0.008, 0.060, -1.1) }, ..r }, Block, Blend);
    add("shout", Pose { slant: two(0.60), wide: two(0.35), brow_in: two(-0.90), brow_out: two(0.5), frown: 0.8, iris: -0.14, mouth: Mouth { teeth: 0.15, tongue: 0.45, round: 0.55, z: -0.022, ..m(0.62, 0.062, 0.130, -0.30) }, ..r }, None, Blend);
    add("shy", Pose { lid: two(0.16), brow_in: two(0.65), brow_out: two(-0.3), look: [0.10, -0.08], mouth: Mouth { wave: 1.0, ..m(-0.22, 0.0, 0.0, 0.3) }, ..r }, None, None);
    add("sleepy", Pose { lid: two(0.58), brow: two(-0.12), brow_out: two(-0.3), look: [0.0, -0.05], mouth: Mouth { round: 0.8, ..m(-0.45, 0.004, 0.012, 0.0) }, ..r }, None, Blend);
    add("disgust", Pose { lid: [0.18, 0.34], lower: two(0.35), slant: two(0.25), brow_in: two(-0.6), brow: [0.3, -0.2], frown: 0.8, mouth: Mouth { wave: 1.4, skew: -0.8, teeth: 0.8, ..m(0.12, 0.004, 0.014, -1.1) }, ..r }, None, Blend);
    add("thinking", Pose { brow: [0.55, -0.15], brow_in: [0.0, -0.35], look: [-0.13, 0.12], mouth: Mouth { x: 0.014, skew: 0.5, ..m(-0.35, 0.0, 0.0, -0.4) }, ..r }, None, None);
    add("dizzy", Pose { wide: two(0.25), brow_in: two(0.55), brow_out: two(-0.2), iris: -0.5, mouth: Mouth { wave: 1.8, ..m(0.15, 0.003, 0.018, -0.3) }, ..r }, None, Blend);
    add("starry", Pose { wide: two(0.6), brow: two(0.7), iris: 0.10, mouth: Mouth { teeth: 0.16, tongue: 0.45, ..m(0.35, 0.004, 0.064, 1.3) }, ..r }, None, Blend);
    // feelings for close pictures, made to be read without sound
    add("worried", Pose { wide: two(0.25), slant: two(-0.65), brow: two(-0.22), brow_in: two(1.15), brow_out: two(-0.45), frown: 0.75, iris: -0.12, mouth: Mouth { round: 0.25, ..m(-0.34, 0.003, 0.014, -1.6) }, ..r }, None, Blend);
    add("relieved", Pose { lid: two(0.30), slant: two(-0.50), lower: two(0.30), brow: two(0.05), brow_in: two(0.85), brow_out: two(-0.25), mouth: Mouth { teeth: 0.20, tongue: 0.3, ..m(0.16, 0.004, 0.044, 1.55) }, ..r }, None, Blend);
    add("tearful", Pose { slant: two(-0.75), lower: two(0.62), brow: two(-0.25), brow_in: two(1.30), brow_out: two(-0.45), frown: 0.85, iris: 0.05, mouth: Mouth { wave: 1.15, ..m(-0.10, 0.0, 0.0, -1.9) }, ..r }, None, None);
    add("braveSmile", Pose { slant: two(-0.70), lower: two(0.60), brow: two(-0.22), brow_in: two(1.25), brow_out: two(-0.42), frown: 0.65, iris: 0.05, mouth: Mouth { wave: 0.38, ..m(0.30, 0.0, 0.0, 2.15) }, ..r }, None, None);
    add("gentle", Pose { lid: two(0.16), slant: two(-0.20), lower: two(0.34), brow: two(0.20), brow_in: two(0.30), brow_out: two(-0.15), mouth: m(0.22, 0.0, 0.0, 1.95), ..r }, None, None);
    add("stunned", Pose { wide: two(1.0), brow: two(0.80), brow_in: two(0.25), iris: -0.42, mouth: Mouth { round: 0.45, ..m(-0.38, 0.004, 0.022, -0.3) }, ..r }, None, Blend);
    // at full strength, for a quarter of a second on the screen
    add("callOut", Pose { wide: two(0.55), slant: two(-0.40), brow: two(-0.05), brow_in: two(1.10), brow_out: two(-0.35), frown: 0.35, iris: -0.06, mouth: Mouth { teeth: 0.13, tongue: 0.48, round: 0.95, z: -0.034, ..m(0.50, 0.084, 0.138, 0.0) }, ..r }, None, Blend);
    add("terrified", Pose { wide: two(1.35), slant: two(-0.55), brow: two(0.20), brow_in: two(1.35), brow_out: two(-0.40), frown: 0.5, iris: -0.52, mouth: Mouth { teeth: 0.20, tongue: 0.40, round: 0.35, wave: 0.5, z: -0.015, ..m(0.55, 0.042, 0.105, -1.5) }, ..r }, None, Blend);
    add("furious", Pose { slant: two(1.25), wide: two(0.25), lower: two(0.35), brow: two(-0.25), brow_in: two(-1.25), brow_out: two(0.75), frown: 1.3, iris: -0.26, mouth: Mouth { teeth: 0.22, low_teeth: 0.17, tongue: 0.45, round: -0.6, ..m(0.66, 0.040, 0.105, -1.0) }, ..r }, None, Blend);
    add("overjoyed", Pose { wide: two(0.50), lower: two(0.22), brow: two(0.85), brow_in: two(0.45), brow_out: two(-0.10), iris: 0.06, mouth: Mouth { teeth: 0.15, tongue: 0.50, ..m(0.72, 0.010, 0.140, 1.55) }, ..r }, None, Blend);
    add("sobbing", Pose { lid: two(1.0), joy: two(0.0), slant: two(-0.85), brow: two(-0.10), brow_in: two(1.45), brow_out: two(-0.75), frown: 0.7, mouth: Mouth { teeth: 0.12, tongue: 0.50, round: 0.45, wave: 0.7, z: -0.020, ..m(0.55, 0.050, 0.118, -1.2) }, ..r }, Block, Blend);
    // single controls
    add("browUp", Pose { brow: two(1.0), ..r }, None, None);
    add("browDown", Pose { brow: two(-0.6), brow_in: two(-0.4), frown: 0.5, ..r }, None, None);
    add("browWorry", Pose { brow_in: two(1.0), brow_out: two(-0.5), ..r }, None, None);
    add("lidsWide", Pose { wide: two(1.0), ..r }, None, None);
    add("lidsLow", Pose { lid: two(0.45), ..r }, None, None);
    add("mouthSmile", Pose { mouth: m(0.18, 0.0, 0.0, 1.3), ..r }, None, None);
    add("mouthFrown", Pose { mouth: m(-0.05, 0.0, 0.0, -1.3), ..r }, None, None);
    for f in &mut all {
        match f.name {
            "shy" => f.blush = 1.0,
            "laugh" | "happy" => f.blush = 0.35,
            "cry" => (f.blush, f.tears) = (0.5, 1.0),
            "sobbing" => (f.blush, f.tears) = (0.8, 1.0),
            "overjoyed" => f.blush = 0.8,
            "starry" => f.blush = 0.5,
            "tearful" | "braveSmile" => f.blush = 0.6,
            _ => {}
        }
    }
    all
}
