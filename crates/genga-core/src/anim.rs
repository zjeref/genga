//! Animation data: F-curves, actions, NLA strips, drivers. Evaluation of a single curve is here;
//! applying everything to a scene is `genga-eval`'s job.

use crate::*;
use serde::{Deserialize, Serialize};

/// What animates a datablock. Every animatable datablock has one, usually empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimData {
    /// name of the action being played/edited
    pub action: Option<String>,
    /// layered clips, bottom first; the action above plays on top of them
    pub nla_tracks: Vec<NlaTrack>,
    pub drivers: Vec<Driver>,
    /// hold every pose for this many frames: 2 = "on twos", the anime look, while the camera and
    /// everything else stay smooth. 0 or 1 = off.
    pub step: u32,
}
impl AnimData {
    pub fn is_empty(&self) -> bool {
        self.action.is_none() && self.nla_tracks.is_empty() && self.drivers.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Action {
    pub fcurves: Vec<FCurve>,
}

/// One animated number: `data_path` as in Blender ("location", "pose.bones[\"Arm\"].rotation_quaternion",
/// "shape_keys[\"Smile\"]"), and for vectors which component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FCurve {
    pub data_path: String,
    pub array_index: u32,
    /// sorted by frame
    pub keyframes: Vec<Keyframe>,
    pub extrapolation: Extrapolation,
    pub modifiers: Vec<FModifier>,
    pub mute: bool,
}
impl Default for FCurve {
    fn default() -> Self {
        FCurve { data_path: String::new(), array_index: 0, keyframes: vec![], extrapolation: Extrapolation::Constant, modifiers: vec![], mute: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keyframe {
    pub frame: f32,
    pub value: f32,
    /// how to get from here to the next key
    pub interpolation: Interpolation,
    pub easing: Easing,
    /// absolute (frame, value), used by BEZIER
    pub handle_left: [f32; 2],
    pub handle_right: [f32; 2],
    pub handle_left_type: HandleType,
    pub handle_right_type: HandleType,
}
impl Default for Keyframe {
    fn default() -> Self {
        Keyframe { frame: 0.0, value: 0.0, interpolation: Interpolation::Bezier, easing: Easing::Auto, handle_left: [0.0; 2], handle_right: [0.0; 2], handle_left_type: HandleType::AutoClamped, handle_right_type: HandleType::AutoClamped }
    }
}
impl Keyframe {
    pub fn new(frame: f32, value: f32) -> Self {
        Keyframe { frame, value, handle_left: [frame, value], handle_right: [frame, value], ..Default::default() }
    }
}

macro_rules! choices {
    ($($name:ident { $first:ident $(, $v:ident)* $(,)? })*) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
        pub enum $name { #[default] $first $(, $v)* }
    )*};
}
choices! {
    Interpolation { Bezier, Linear, Constant, Sine, Quad, Cubic, Quart, Quint, Expo, Circ, Back, Bounce, Elastic }
    Easing { Auto, EaseIn, EaseOut, EaseInOut }
    Extrapolation { Constant, Linear }
    HandleType { Auto, AutoClamped, Vector, Aligned, Free }
    NlaBlend { Replace, Combine, Add, Subtract, Multiply }
    DriverVarKind { SingleProp, Transforms, RotationDiff, LocDiff }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FModifier {
    /// repeat before/after the keys; 0 repeats = forever
    Cycles { #[serde(default)] mode_before: CycleMode, #[serde(default)] mode_after: CycleMode, #[serde(default)] cycles_before: u32, #[serde(default)] cycles_after: u32 },
    Noise { #[serde(default = "one")] strength: f32, #[serde(default = "one")] scale: f32, #[serde(default)] phase: f32, #[serde(default)] offset: f32 },
    /// hold values for `frame_step` frames: 2 gives the "animated on twos" look
    Stepped { #[serde(default = "two")] frame_step: f32, #[serde(default)] frame_offset: f32 },
}
fn one() -> f32 { 1.0 }
fn two() -> f32 { 2.0 }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CycleMode {
    None,
    #[default]
    Repeat,
    /// each repeat continues from where the last one ended (walking forward)
    RepeatOffset,
    Mirror,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NlaTrack {
    pub name: String,
    pub mute: bool,
    pub strips: Vec<NlaStrip>,
}
impl Default for NlaTrack {
    fn default() -> Self {
        NlaTrack { name: "NlaTrack".into(), mute: false, strips: vec![] }
    }
}
/// Plays `action` from scene frame `frame_start` to `frame_end`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NlaStrip {
    pub name: String,
    pub action: String,
    pub frame_start: f32,
    pub frame_end: f32,
    pub action_frame_start: f32,
    pub action_frame_end: f32,
    /// 2 = half speed
    pub scale: f32,
    pub repeat: f32,
    /// play the clip backwards
    pub use_reverse: bool,
    pub blend_type: NlaBlend,
    pub influence: f32,
    /// frames to fade in / out
    pub blend_in: f32,
    pub blend_out: f32,
    /// keep the last pose after the strip ends
    pub hold: bool,
    pub mute: bool,
    /// only affect these bones (empty = everything): wave with the right arm while walking
    pub bones: Vec<String>,
}
impl Default for NlaStrip {
    fn default() -> Self {
        NlaStrip { name: String::new(), action: String::new(), frame_start: 1.0, frame_end: 2.0, action_frame_start: 1.0, action_frame_end: 2.0, scale: 1.0, repeat: 1.0, use_reverse: false, blend_type: NlaBlend::Replace, influence: 1.0, blend_in: 0.0, blend_out: 0.0, hold: true, mute: false, bones: vec![] }
    }
}

/// `data_path = expression`, evaluated every frame. Variables read other properties.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Driver {
    pub data_path: String,
    pub array_index: u32,
    /// arithmetic, comparisons, `a if test else b`, min max abs sin cos tan sqrt pow floor ceil fmod
    /// clamp lerp smoothstep noise, pi, `frame`, and the variables
    pub expression: String,
    pub variables: Vec<DriverVar>,
    pub mute: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriverVar {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: DriverVarKind,
    /// "objects", "materials", "scene"...
    pub id_type: String,
    pub id: String,
    /// SINGLE_PROP: the property to read
    pub data_path: String,
    /// the other kinds: a bone of armature object `id`
    pub bone: String,
    /// LOC_DIFF and ROTATION_DIFF: the second object (and bone)
    pub id2: String,
    pub bone2: String,
    /// TRANSFORMS: LOC_X.. LOC_Z, ROT_X.. ROT_Z (radians), SCALE_X.. SCALE_Z, SCALE_AVG
    pub transform_type: String,
    /// TRANSFORMS and LOC_DIFF: WORLD, or LOCAL = without parents (bones: without the rest pose)
    pub space: Space,
}

impl FCurve {
    pub fn new(data_path: impl Into<String>, array_index: u32) -> Self {
        FCurve { data_path: data_path.into(), array_index, ..Default::default() }
    }
    /// (first, last) keyed frame
    pub fn range(&self) -> Option<(f32, f32)> {
        Some((self.keyframes.first()?.frame, self.keyframes.last()?.frame))
    }
    /// Add or replace the key at `frame`; returns its index. Call [`FCurve::update_handles`] after a batch.
    pub fn insert(&mut self, frame: f32, value: f32, interpolation: Interpolation) -> usize {
        let i = self.keyframes.partition_point(|k| k.frame < frame - 1e-3);
        let key = Keyframe { interpolation, ..Keyframe::new(frame, value) };
        match self.keyframes.get_mut(i) {
            Some(k) if (k.frame - frame).abs() <= 1e-3 => {
                let dy = value - k.value;
                k.value = value;
                k.handle_left[1] += dy;
                k.handle_right[1] += dy;
                k.interpolation = interpolation;
            }
            _ => self.keyframes.insert(i, key),
        }
        i
    }
    /// Recompute AUTO, AUTO_CLAMPED and VECTOR handles, like Blender's default ("continuous
    /// acceleration"): speed changes smoothly through keys, and clamped keys never overshoot (flat at
    /// local extremes). A VECTOR key is a corner; the curve arrives there without acceleration.
    pub fn update_handles(&mut self) {
        let n = self.keyframes.len();
        let linear = self.extrapolation == Extrapolation::Linear;
        let looping = matches!(self.modifiers.first(), Some(FModifier::Cycles { mode_before: CycleMode::Repeat | CycleMode::RepeatOffset, mode_after: CycleMode::Repeat | CycleMode::RepeatOffset, cycles_before: 0, cycles_after: 0 }));
        if n < 2 {
            for k in &mut self.keyframes {
                (k.handle_left, k.handle_right) = ([k.frame - 1.0, k.value], [k.frame + 1.0, k.value]);
            }
        } else if looping {
            // smooth over the seam: solve a few repeats in a row and keep the middle one
            let (first, last) = (self.keyframes[0], self.keyframes[n - 1]);
            let side = 16usize.div_ceil(n - 1);
            let shifted = |k: &Keyframe, c: f32| {
                let d = [c * (last.frame - first.frame), c * (last.value - first.value)];
                let mv = |h: [f32; 2]| [h[0] + d[0], h[1] + d[1]];
                Keyframe { frame: k.frame + d[0], value: k.value + d[1], handle_left: mv(k.handle_left), handle_right: mv(k.handle_right), ..*k }
            };
            let mut all = vec![shifted(&first, -(side as f32))];
            for c in 0..=2 * side {
                let c = c as f32 - side as f32;
                let seam = all.last_mut().unwrap();
                (seam.handle_right_type, seam.handle_right) = (first.handle_right_type, shifted(&first, c).handle_right);
                all.extend(self.keyframes[1..].iter().map(|k| shifted(k, c)));
            }
            smooth_handles(&mut all, linear);
            let free = |t: HandleType| matches!(t, HandleType::Aligned | HandleType::Free);
            for (k, new) in self.keyframes.iter_mut().zip(&all[side * (n - 1)..]) {
                if !free(k.handle_left_type) { k.handle_left = new.handle_left }
                if !free(k.handle_right_type) { k.handle_right = new.handle_right }
            }
        } else {
            smooth_handles(&mut self.keyframes, linear);
        }
    }

    pub fn eval(&self, frame: f32) -> f32 {
        let (Some(first), Some(last)) = (self.keyframes.first(), self.keyframes.last()) else { return 0.0 };
        let mut t = frame;
        let mut add = 0.0;
        for m in &self.modifiers {
            match m {
                FModifier::Stepped { frame_step, frame_offset } if *frame_step > 0.0 => t = ((t - frame_offset) / frame_step).trunc() * frame_step + frame_offset,
                FModifier::Cycles { mode_before, mode_after, cycles_before, cycles_after } => {
                    let len = last.frame - first.frame;
                    let (mode, limit) = if t < first.frame { (*mode_before, *cycles_before) } else if t > last.frame { (*mode_after, *cycles_after) } else { continue };
                    if len <= 0.0 || mode == CycleMode::None {
                        continue;
                    }
                    // the frame where one repeat ends shows the end of that repeat, not the start of the next
                    let x = (t - first.frame) / len;
                    let n = if x > 1.0 { x.ceil() - 1.0 } else { x.floor() };
                    // after the last repeat the curve goes on as if there was no modifier
                    if limit > 0 && (n < -(limit as f32) || (t - last.frame) / len > limit as f32) {
                        continue;
                    }
                    let mut local = t - n * len;
                    if mode == CycleMode::Mirror && (n as i64).rem_euclid(2) == 1 {
                        local = first.frame + last.frame - local;
                    }
                    if mode == CycleMode::RepeatOffset {
                        add += n * (last.value - first.value);
                    }
                    t = local.clamp(first.frame, last.frame);
                }
                FModifier::Noise { strength, scale, phase, offset } => add += (value_noise((frame + offset) / scale.max(1e-3) + phase * 17.13) - 0.5) * strength,
                _ => {}
            }
        }
        self.eval_keys(t) + add
    }

    fn eval_keys(&self, t: f32) -> f32 {
        let k = &self.keyframes;
        let (first, last) = (&k[0], &k[k.len() - 1]);
        if t <= first.frame || t >= last.frame {
            let (key, handle) = if t <= first.frame { (first, first.handle_right) } else { (last, last.handle_left) };
            if self.extrapolation == Extrapolation::Constant || k.len() < 2 || key.interpolation == Interpolation::Constant {
                return key.value;
            }
            let d = handle[0] - key.frame;
            let slope = if key.interpolation != Interpolation::Linear && d.abs() > 1e-6 {
                (handle[1] - key.value) / d
            } else {
                let o = if t <= first.frame { &k[1] } else { &k[k.len() - 2] };
                (o.value - key.value) / (o.frame - key.frame)
            };
            return key.value + slope * (t - key.frame);
        }
        let i = k.partition_point(|x| x.frame <= t) - 1;
        let (a, b) = (&k[i], &k[i + 1]);
        let dur = b.frame - a.frame;
        let u = (t - a.frame) / dur;
        match a.interpolation {
            Interpolation::Constant => a.value,
            Interpolation::Linear => a.value + (b.value - a.value) * u,
            Interpolation::Bezier => bezier(a, b, t),
            Interpolation::Elastic => elastic(a.easing, t - a.frame, a.value, b.value, dur),
            other => a.value + (b.value - a.value) * ease(other, a.easing, u),
        }
    }
}

/// The work of [`FCurve::update_handles`] on two or more keys.
fn smooth_handles(k: &mut [Keyframe], linear: bool) {
    let n = k.len();
    let dur: Vec<f32> = k.windows(2).map(|w| (w[1].frame - w[0].frame).max(1e-4)).collect();
    let slope: Vec<f32> = k.windows(2).zip(&dur).map(|(w, d)| (w[1].value - w[0].value) / d).collect();
    let is_auto = |t: HandleType| matches!(t, HandleType::Auto | HandleType::AutoClamped);
    let smooth = |k: &Keyframe| is_auto(k.handle_left_type) && is_auto(k.handle_right_type);
    let known = |h: [f32; 2], k: &Keyframe| if (h[0] - k.frame).abs() < 1e-6 { 0.0 } else { (h[1] - k.value) / (h[0] - k.frame) };
    let free = |t: HandleType| matches!(t, HandleType::Aligned | HandleType::Free);

    // Solve each run of smooth keys between two corners a..=b: slopes with continuous acceleration.
    let mut a = 0;
    while a < n - 1 {
        let b = (a + 1..n - 1).find(|i| !smooth(&k[*i])).unwrap_or(n - 1);
        let m = b - a + 1;
        // what is already decided: Some(slope); an undecided end means zero acceleration there
        let mut fixed: Vec<Option<f32>> = (a..=b)
            .map(|i| {
                let key = &k[i];
                let (ty, handle) = if i == a { (key.handle_right_type, key.handle_right) } else { (key.handle_left_type, key.handle_left) };
                if i > a && i < b {
                    (key.handle_left_type == HandleType::AutoClamped && slope[i - 1] * slope[i] <= 0.0).then_some(0.0)
                } else if free(ty) {
                    Some(known(handle, key))
                } else {
                    (is_auto(ty) && !linear && (i == 0 || i == n - 1)).then_some(0.0)
                }
            })
            .collect();
        let mut s = vec![0.0f32; m];
        loop {
            // tridiagonal system, forward and back
            let (mut c, mut d) = (vec![0.0f32; m], vec![0.0f32; m]);
            for i in 0..m {
                let (lo, di, up, r) = match fixed[i] {
                    Some(v) => (0.0, 1.0, 0.0, v),
                    None if i == 0 => (0.0, 2.0, 1.0, 3.0 * slope[a]),
                    None if i == m - 1 => (1.0, 2.0, 0.0, 3.0 * slope[b - 1]),
                    None => {
                        let (l, r) = (1.0 / dur[a + i - 1], 1.0 / dur[a + i]);
                        (l, 2.0 * (l + r), r, 3.0 * (slope[a + i - 1] * l + slope[a + i] * r))
                    }
                };
                let q = di - if i > 0 { lo * c[i - 1] } else { 0.0 };
                c[i] = up / q;
                d[i] = (r - if i > 0 { lo * d[i - 1] } else { 0.0 }) / q;
            }
            s[m - 1] = d[m - 1];
            for i in (0..m - 1).rev() {
                s[i] = d[i] - c[i] * s[i + 1];
            }
            // handles of clamped keys stay between the neighbouring values
            let mut again = false;
            for i in 0..m {
                let key = &k[a + i];
                if fixed[i].is_none() && if i == 0 { key.handle_right_type } else { key.handle_left_type } == HandleType::AutoClamped {
                    let (l, r) = (3.0 * slope[(a + i).max(a + 1) - 1], 3.0 * slope[(a + i).min(b - 1)]);
                    let lim = if l > 0.0 { s[i].clamp(0.0, l.min(r)) } else { s[i].clamp(l.max(r), 0.0) };
                    if (lim - s[i]).abs() > 1e-6 * (1.0 + lim.abs()) {
                        fixed[i] = Some(lim);
                        again = true;
                    }
                }
            }
            if !again {
                break;
            }
        }
        for i in a..=b {
            let v = s[i - a];
            if i > a || i == 0 {
                let len = dur[if i == 0 { 0 } else { i - 1 }] / 3.0;
                if !free(k[i].handle_left_type) {
                    k[i].handle_left = [k[i].frame - len, k[i].value - v * len];
                }
            }
            if i < b || i == n - 1 {
                let len = dur[if i == n - 1 { n - 2 } else { i }] / 3.0;
                if !free(k[i].handle_right_type) {
                    k[i].handle_right = [k[i].frame + len, k[i].value + v * len];
                }
            }
        }
        a = b;
    }
}

fn bezier(a: &Keyframe, b: &Keyframe, t: f32) -> f32 {
    let dur = b.frame - a.frame;
    // handles may not run past each other, or time would go backwards
    let (mut h1, mut h2) = ([a.handle_right[0] - a.frame, a.handle_right[1] - a.value], [b.frame - b.handle_left[0], b.value - b.handle_left[1]]);
    let total = h1[0].max(0.0) + h2[0].max(0.0);
    if total > dur {
        let s = dur / total;
        h1 = h1.map(|x| x * s);
        h2 = h2.map(|x| x * s);
    }
    let (x1, x2) = ((h1[0] / dur).clamp(0.0, 1.0), 1.0 - (h2[0] / dur).clamp(0.0, 1.0));
    let x = (t - a.frame) / dur;
    let f = |s: f32| ((1.0 - s) * (1.0 - s) * 3.0 * x1 + (1.0 - s) * 3.0 * s * x2 + s * s) * s;
    // monotonic, so bisection with a few Newton steps always lands
    let (mut lo, mut hi, mut s) = (0.0f32, 1.0f32, x);
    for _ in 0..24 {
        let e = f(s) - x;
        if e.abs() < 1e-6 {
            break;
        }
        if e > 0.0 { hi = s } else { lo = s }
        let d = 3.0 * (1.0 - s) * (1.0 - s) * x1 + 6.0 * (1.0 - s) * s * (x2 - x1) + 3.0 * s * s * (1.0 - x2);
        let n = s - e / d;
        s = if d.abs() > 1e-6 && n > lo && n < hi { n } else { (lo + hi) * 0.5 };
    }
    let (p0, p1, p2, p3) = (a.value, a.value + h1[1], b.value - h2[1], b.value);
    let r = 1.0 - s;
    r * r * r * p0 + 3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s * p3
}

/// 0..1 -> 0..1 easing, Penner style. AUTO picks ease-in for most and ease-out for the showy ones, like Blender.
pub fn ease(i: Interpolation, e: Easing, t: f32) -> f32 {
    use Interpolation::*;
    let auto_out = matches!(i, Back | Bounce | Elastic);
    let fin = |t: f32| -> f32 {
        match i {
            Sine => 1.0 - (t * std::f32::consts::FRAC_PI_2).cos(),
            Quad => t * t,
            Cubic => t * t * t,
            Quart => t.powi(4),
            Quint => t.powi(5),
            Expo => if t <= 0.0 { 0.0 } else { (2f32.powf(10.0 * (t - 1.0)) - 0.0009765625) / 0.9990234375 },
            Circ => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
            Back => {
                let s = if e == Easing::EaseInOut { 1.70158 * 1.525 } else { 1.70158 };
                t * t * ((s + 1.0) * t - s)
            }
            Bounce => 1.0 - bounce_out(1.0 - t),
            Elastic => if t <= 0.0 { 0.0 } else if t >= 1.0 { 1.0 } else { -(2f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * std::f32::consts::TAU / 3.0).sin() },
            Constant => 0.0,
            _ => t,
        }
    };
    match e {
        Easing::EaseIn => fin(t),
        Easing::EaseOut => 1.0 - fin(1.0 - t),
        Easing::EaseInOut => if t < 0.5 { fin(t * 2.0) * 0.5 } else { 1.0 - fin(2.0 - t * 2.0) * 0.5 },
        Easing::Auto => if auto_out { 1.0 - fin(1.0 - t) } else { fin(t) },
    }
}
/// Springs towards the new value: a swing every 4.1 frames, at most 0.8 units wide (Blender's
/// defaults). Changes smaller than that swing by their own size, where Blender would swing wildly.
fn elastic(e: Easing, t: f32, from: f32, to: f32, dur: f32) -> f32 {
    const PERIOD: f32 = 4.1;
    let c = to - from;
    let out = |t: f32| {
        let wave = 2f32.powf(-10.0 * t / dur) * ((t - PERIOD / 4.0) * std::f32::consts::TAU / PERIOD).sin();
        let size = (0.8 / c.abs()).min(1.0);
        let start = (t / (PERIOD / 4.0)).min(1.0);
        if t <= 0.0 { 0.0 } else if t >= dur { 1.0 } else { 1.0 + wave * (size * start + 1.0 - start) }
    };
    let x = match e {
        Easing::EaseIn => 1.0 - out(dur - t),
        Easing::EaseOut | Easing::Auto => out(t),
        Easing::EaseInOut => if t < dur * 0.5 { (1.0 - out(dur - t * 2.0)) * 0.5 } else { out(t * 2.0 - dur) * 0.5 + 0.5 },
    };
    if c == 0.0 { from } else { from + c * x }
}
fn bounce_out(t: f32) -> f32 {
    let (n, d) = (7.5625, 2.75);
    if t < 1.0 / d {
        n * t * t
    } else if t < 2.0 / d {
        n * (t - 1.5 / d) * (t - 1.5 / d) + 0.75
    } else if t < 2.5 / d {
        n * (t - 2.25 / d) * (t - 2.25 / d) + 0.9375
    } else {
        n * (t - 2.625 / d) * (t - 2.625 / d) + 0.984375
    }
}
/// Smooth 1D noise in 0..1.
pub fn value_noise(x: f32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let h = |n: f32| Rng::new(n as i64 as u64 ^ 0x5bd1_e995).f32();
    let u = f * f * (3.0 - 2.0 * f);
    h(i) + (h(i + 1.0) - h(i)) * u
}

impl Action {
    pub fn curve(&self, path: &str, index: u32) -> Option<&FCurve> {
        self.fcurves.iter().find(|c| c.array_index == index && c.data_path == path)
    }
    pub fn curve_mut(&mut self, path: &str, index: u32) -> &mut FCurve {
        let i = match self.fcurves.iter().position(|c| c.array_index == index && c.data_path == path) {
            Some(i) => i,
            None => {
                self.fcurves.push(FCurve::new(path, index));
                self.fcurves.len() - 1
            }
        };
        &mut self.fcurves[i]
    }
    /// Key a whole value (all components of a vector) and fix the handles.
    pub fn key(&mut self, path: &str, frame: f32, values: &[f32], interpolation: Interpolation) {
        for (i, v) in values.iter().enumerate() {
            let c = self.curve_mut(path, i as u32);
            c.insert(frame, *v, interpolation);
            c.update_handles();
        }
    }
    pub fn range(&self) -> Option<(f32, f32)> {
        self.fcurves.iter().filter_map(|c| c.range()).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn curve(keys: &[(f32, f32)], i: Interpolation) -> FCurve {
        let mut c = FCurve::new("location", 0);
        for (f, v) in keys {
            c.insert(*f, *v, i);
        }
        c.update_handles();
        c
    }
    #[test]
    fn hits_keys_and_eases_between() {
        let c = curve(&[(1.0, 0.0), (11.0, 10.0)], Interpolation::Bezier);
        assert_eq!((c.eval(1.0), c.eval(11.0), c.eval(-5.0), c.eval(50.0)), (0.0, 10.0, 0.0, 10.0));
        assert!((c.eval(6.0) - 5.0).abs() < 1e-3);
        assert!(c.eval(3.0) < 2.0, "ease in"); // linear would be 2
    }
    #[test]
    fn auto_clamped_never_overshoots() {
        let c = curve(&[(0.0, 0.0), (10.0, 1.0), (20.0, 1.0), (30.0, 5.0)], Interpolation::Bezier);
        for i in 0..300 {
            let v = c.eval(i as f32 / 10.0);
            assert!((-1e-4..=5.0001).contains(&v));
            if (100..=200).contains(&i) {
                assert!((v - 1.0).abs() < 1e-3, "{i} {v}");
            }
        }
    }
    #[test]
    fn cycles_and_steps() {
        let mut c = curve(&[(0.0, 0.0), (10.0, 10.0)], Interpolation::Linear);
        c.modifiers = vec![FModifier::Cycles { mode_before: CycleMode::Repeat, mode_after: CycleMode::RepeatOffset, cycles_before: 0, cycles_after: 0 }];
        assert!((c.eval(25.0) - 25.0).abs() < 1e-3);
        assert!((c.eval(-3.0) - 7.0).abs() < 1e-3);
        c.modifiers = vec![FModifier::Stepped { frame_step: 2.0, frame_offset: 0.0 }];
        assert_eq!((c.eval(4.0), c.eval(5.0), c.eval(6.0)), (4.0, 4.0, 6.0));
    }
    #[test]
    fn easings_start_and_end_right() {
        use Interpolation::*;
        for i in [Sine, Quad, Cubic, Quart, Quint, Expo, Circ, Back, Bounce, Elastic] {
            for e in [Easing::Auto, Easing::EaseIn, Easing::EaseOut, Easing::EaseInOut] {
                assert!(ease(i, e, 0.0).abs() < 1e-3 && (ease(i, e, 1.0) - 1.0).abs() < 1e-3, "{i:?} {e:?}");
            }
        }
    }
    #[test]
    fn replacing_a_key_keeps_one() {
        let mut c = curve(&[(1.0, 0.0), (5.0, 3.0)], Interpolation::Bezier);
        c.insert(5.0, 9.0, Interpolation::Linear);
        assert_eq!((c.keyframes.len(), c.eval(5.0)), (2, 9.0));
    }
    /// Slopes measured in Blender 5.3 (its default "continuous acceleration").
    #[test]
    fn handles_like_blender() {
        let keys = [(1.0, -1.0558), (6.0, -1.5873), (9.0, -0.4158), (20.0, -1.3801), (24.0, -1.7339), (40.0, -0.3936), (44.0, 1.6718)];
        let mut c = curve(&keys, Interpolation::Bezier);
        let slopes = |c: &FCurve| c.keyframes.iter().map(|k| (k.handle_right[1] - k.value) / (k.handle_right[0] - k.frame)).collect::<Vec<_>>();
        let near = |a: Vec<f32>, b: [f32; 7]| assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3), "{a:?} {b:?}");
        near(slopes(&c), [0.0, 0.0, 0.0, -0.1324, 0.0, 0.2513, 0.0]);
        for k in &mut c.keyframes {
            (k.handle_left_type, k.handle_right_type) = (HandleType::Auto, HandleType::Auto);
        }
        c.update_handles();
        near(slopes(&c), [0.0, 0.1895, 0.3738, -0.1506, -0.0861, 0.6534, 0.0]);
        // VECTOR aims at the handle of the neighbour
        c = curve(&[(1.0, 5.0), (16.0, 1.0), (30.0, 3.5)], Interpolation::Bezier);
        (c.keyframes[1].handle_left_type, c.keyframes[1].handle_right_type) = (HandleType::Vector, HandleType::Vector);
        c.update_handles();
        assert!((c.keyframes[1].handle_left[1] - 3.0).abs() < 1e-3 && (c.keyframes[1].handle_right[1] - 2.25).abs() < 1e-3);
        // a curve that goes on in a straight line does not end flat
        c = curve(&[(0.0, 0.0), (10.0, 5.0), (30.0, 8.0), (50.0, 2.0)], Interpolation::Bezier);
        c.extrapolation = Extrapolation::Linear;
        c.update_handles();
        let ends = |c: &FCurve| c.keyframes.iter().map(|k| k.handle_right[1]).collect::<Vec<_>>();
        assert!(ends(&c).iter().zip([1.85, 7.6, 8.0, -1.0]).all(|(x, y)| (x - y).abs() < 1e-3), "{:?}", ends(&c));
        for k in &mut c.keyframes {
            (k.handle_left_type, k.handle_right_type) = (HandleType::Auto, HandleType::Auto);
        }
        c.update_handles();
        assert!(ends(&c).iter().zip([1.811, 7.758, 7.212, -0.606]).all(|(x, y)| (x - y).abs() < 1e-3), "{:?}", ends(&c));
    }
    #[test]
    fn handles_like_blender_in_scripts() {
        let keys = [(1.0, -1.0558), (6.0, -1.5873), (9.0, -0.4158), (20.0, -1.3801), (24.0, -1.7339), (40.0, -0.3936), (44.0, 1.6718)];
        let mut c = curve(&keys, Interpolation::Bezier);
        let slopes = |c: &FCurve| c.keyframes.iter().map(|k| (k.handle_right[1] - k.value) / (k.handle_right[0] - k.frame)).collect::<Vec<_>>();
        let near = |a: Vec<f32>, b: [f32; 7]| assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3), "{a:?} {b:?}");
        near(slopes(&c), [0.0, 0.0, 0.0, -0.1324, 0.0, 0.2513, 0.0]);
        for k in &mut c.keyframes {
            (k.handle_left_type, k.handle_right_type) = (HandleType::Auto, HandleType::Auto);
        }
        c.update_handles();
        near(slopes(&c), [0.0, 0.1895, 0.3738, -0.1506, -0.0861, 0.6534, 0.0]);
        // VECTOR aims at the handle of the neighbour
        c = curve(&[(1.0, 5.0), (16.0, 1.0), (30.0, 3.5)], Interpolation::Bezier);
        (c.keyframes[1].handle_left_type, c.keyframes[1].handle_right_type) = (HandleType::Vector, HandleType::Vector);
        c.update_handles();
        assert!((c.keyframes[1].handle_left[1] - 3.0).abs() < 1e-3 && (c.keyframes[1].handle_right[1] - 2.25).abs() < 1e-3);
        // a curve that goes on in a straight line does not end flat
        c = curve(&[(0.0, 0.0), (10.0, 5.0), (30.0, 8.0), (50.0, 2.0)], Interpolation::Bezier);
        c.extrapolation = Extrapolation::Linear;
        c.update_handles();
        let ends = |c: &FCurve| c.keyframes.iter().map(|k| k.handle_right[1]).collect::<Vec<_>>();
        assert!(ends(&c).iter().zip([1.85, 7.6, 8.0, -1.0]).all(|(x, y)| (x - y).abs() < 1e-3), "{:?}", ends(&c));
        for k in &mut c.keyframes {
            (k.handle_left_type, k.handle_right_type) = (HandleType::Auto, HandleType::Auto);
        }
        c.update_handles();
        assert!(ends(&c).iter().zip([1.811, 7.758, 7.212, -0.606]).all(|(x, y)| (x - y).abs() < 1e-3), "{:?}", ends(&c));
    }
}
