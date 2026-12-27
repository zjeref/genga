//! The head as a formula, and the face on it: eyes, brows, nose, mouth, ears. A face is built for a
//! [`Pose`]; expressions are the same face built for other poses, so every expression has the same
//! vertices.
//!
//! Head coordinates: chin at 0, crown at z = 1, front is -y, the character's left is +x.

use super::{body::b, geo::*, spec::*};
use genga_core::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Materials of the face, by number.
#[derive(Clone, Copy)]
pub struct Mats {
    pub skin: u16,
    /// below the jaw, like the body
    pub neck: u16,
    pub white: u16,
    /// left, right
    pub iris: [u16; 2],
    pub lash: u16,
    pub brow: u16,
    pub line: u16,
    pub mouth: u16,
    pub teeth: u16,
    pub tongue: u16,
}

/// What a face does. Everything 0 = calm. Pairs are left, right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    /// 1 = closed
    pub lid: [f32; 2],
    /// 1 = closed eyes curve up, as when laughing
    pub joy: [f32; 2],
    pub wide: [f32; 2],
    /// lower lid comes up
    pub lower: [f32; 2],
    /// + = inner end of the upper lid down (anger), - = outer end down (sadness)
    pub slant: [f32; 2],
    /// height of the whole brow, of its inner and of its outer end
    pub brow: [f32; 2],
    pub brow_in: [f32; 2],
    pub brow_out: [f32; 2],
    /// brows to the middle
    pub frown: f32,
    pub mouth: Mouth,
    /// size of the iris: 0 = as it is, -0.5 = half
    pub iris: f32,
    /// where the eyes look, radians: + = to the character's left, up
    pub look: [f32; 2],
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouth {
    /// change of the width, 0 = as it is
    pub wide: f32,
    /// opening above and below the line
    pub up: f32,
    pub down: f32,
    /// corners up
    pub smile: f32,
    /// 0 = as the smile makes it, 1 = an ellipse, -1 = a box
    pub round: f32,
    /// the whole mouth
    pub x: f32,
    pub z: f32,
    /// one corner higher: + = left
    pub skew: f32,
    /// how far the teeth come down, as part of the opening
    pub teeth: f32,
    /// how far the lower ones come up
    pub low_teeth: f32,
    pub tongue: f32,
    /// a wavy line
    pub wave: f32,
}

pub struct HeadShape {
    /// by q: front y, half-width, side z, side y, back y, back z, roundness
    rows: Table<7>,
    chin: f32,
    nose: f32,
    /// longer, wider, tip lower, straighter bridge, round tip
    pub nose_like: [f32; 5],
    cheeks: f32,
    lips: f32,
    socket: f32,
    real: f32,
    pub eye: EyeShapeOf,
    pub mouth_z: f32,
    pub mouth_w: f32,
    pub style: Style,
    ears: f32,
    pointed: bool,
    /// how much the light treats the face as a plain egg
    pub soft: f32,
    /// few faces, for games
    pub light: bool,
}
/// The open eye, for the left one.
#[derive(Clone, Copy, Debug)]
pub struct EyeShapeOf {
    pub x: f32,
    pub z: f32,
    pub half: f32,
    pub up: f32,
    pub down: f32,
    /// outer corner higher than the inner one
    pub tilt: f32,
    /// how boxy the lids are: 2 = ellipse
    pub lid: [f32; 2],
    /// where the upper lid is highest, 0 = middle, + = outside
    pub peak: f32,
    pub iris: Vec2,
    pub lash: f32,
    pub brow_z: f32,
    pub brow: f32,
    pub brow_angle: f32,
}

/// How deep the eyeball sits and its radius.
const DEEP: f32 = 0.030;
const BALL: f32 = 0.26;
const OUTWARD: f32 = 0.33;

impl HeadShape {
    pub fn new(p: &Person) -> HeadShape {
        let c = p.child;
        let m = p.male * (1.0 - c);
        let f = &p.face;
        let chibi = (p.style == Style::Chibi) as u32 as f32;
        let real = (p.style == Style::SemiReal) as u32 as f32;
        // a cartoon head is one simple round shape
        let toon = (p.style == Style::Cartoon) as u32 as f32;
        // shape words push the same few numbers
        let (mut wide, mut jaw, mut long, mut chin) = (0.0, 0.0, 0.0, 0.0);
        match f.shape {
            FaceShape::Oval => {}
            FaceShape::Round => { wide = 0.05; jaw = 0.10; long = -0.02; chin = 0.35 }
            FaceShape::Heart => { wide = 0.03; jaw = -0.06; chin = -0.12 }
            FaceShape::Long => { wide = -0.05; jaw = 0.0; long = 0.03 }
            FaceShape::Square => { wide = 0.0; jaw = 0.22; chin = 0.45 }
            FaceShape::Gaunt => { wide = -0.05; jaw = 0.10; long = 0.035; chin = 0.20 }
            FaceShape::Broad => { wide = 0.05; jaw = 0.34; chin = 0.75; long = 0.01 }
            FaceShape::Sharp => { wide = -0.03; jaw = -0.05; chin = -0.05; long = 0.020 }
        }
        wide += 0.03 * c + 0.05 * chibi - 0.075 * m - 0.035 * real + 0.04 * p.build.max(0.0);
        // old faces get heavier at the jaw
        jaw += 0.07 * smoothstep(50.0, 82.0, p.age) + (f.jaw - 0.35) * 0.45 + 0.08 * chibi + 0.10 * real + 0.08 * p.build.max(0.0) - 0.09 * m;
        long += 0.012 * m;
        chin += 0.25 * c + 0.45 * chibi + 0.18 * m + 0.25 * real + 0.85 * toon;
        jaw += 0.24 * toon;
        wide += 0.05 * toon;
        let slim = lerp(0.94, 1.0, real.max(chibi).max(toon));
        let w = |v: f32| v * (1.0 + wide) * slim;
        // lower part of the face: narrower or broader
        let j = |v: f32, k: f32| v * (1.0 + wide * 0.8) * (1.0 + jaw * k) * slim;
        let full = f.cheeks - if f.shape == FaceShape::Gaunt { 0.75 } else { 0.0 };
        let drop = -long;
        let prof = |anime: f32, r: f32| lerp(anime, r, real);
        let rows = Table::new(vec![
            // q, front y, half-width, side z, side y, back y, back z, roundness
            (1.000, [0.030, 0.000, 1.000, 0.030, 0.030, 1.000, 2.0]),
            (0.990, [-0.104, w(0.117), 0.985, 0.030, 0.166, 0.980, 2.0]),
            (0.950, [-0.216, w(0.214), 0.940, 0.032, 0.286, 0.925, 2.03]),
            (0.880, [-0.306, w(0.293), 0.870, 0.036, 0.367, 0.850, 2.07]),
            (0.780, [-0.367, w(0.351), 0.778, 0.042, 0.424, 0.760, 2.12]),
            (0.660, [prof(-0.396, -0.402), w(0.386), 0.668, 0.045, 0.455, 0.650, 2.2]),
            (0.550, [prof(-0.394, -0.412), w(0.394), 0.565, 0.045, 0.455, 0.550, 2.3]),
            (0.450, [prof(-0.384, -0.402), w(0.388), 0.474, 0.045, 0.420, 0.470, 2.35]),
            (0.350, [prof(-0.385, -0.405), j(0.366, 0.25), 0.385, 0.040, 0.368, 0.415, 2.40]),
            (0.250, [prof(-0.387, -0.412), j(0.345, 0.5), 0.300 + drop, 0.030, 0.318, 0.368, 2.38]),
            (0.150, [prof(-0.376, -0.412), j(0.315, 0.8), 0.222 + drop, 0.014, 0.268, 0.335, 2.20]),
            (0.070, [prof(-0.353, -0.408), j(0.274, 1.0), 0.165 + drop, 0.004, 0.242, 0.315, 2.00]),
            (0.020, [prof(-0.328, -0.390), j(0.247, 1.0), 0.132 + drop, 0.000, 0.228, 0.303, 1.88]),
            (0.000, [prof(-0.300, -0.362), j(0.222, 1.0), 0.118 + drop, 0.004, 0.222, 0.297, 1.82]),
            (-0.050, [-0.244, j(0.190, 0.8), 0.124, 0.020, 0.216, 0.275, 1.9]),
            (-0.120, [-0.165, j(0.158, 0.5), 0.146, 0.036, 0.212, 0.220, 2.0]),
            (-0.200, [-0.088, 0.137, 0.118, 0.062, 0.209, 0.140, 2.0]),
            (-0.300, [-0.062, 0.128, 0.035, 0.070, 0.205, 0.030, 2.0]),
            (-0.500, [-0.060, 0.126, -0.200, 0.070, 0.200, -0.200, 2.0]),
        ]);
        let e = &p.eyes;
        let s = e.size;
        let dot = e.shape == EyeShape::Dot;
        // half-width, up, down, lid shapes, where the lid is highest
        let (h, u, d, lid, peak): (f32, f32, f32, [f32; 2], f32) = match e.shape {
            EyeShape::Round => (0.082, 0.094, 0.082, [2.2, 2.2], 0.02),
            EyeShape::Almond | EyeShape::Closed => (0.085, 0.086, 0.078, [2.3, 2.3], 0.05),
            EyeShape::Cat => (0.090, 0.080, 0.066, [2.2, 2.4], 0.16),
            EyeShape::Droopy => (0.087, 0.084, 0.078, [2.3, 2.4], -0.10),
            EyeShape::Narrow => (0.090, 0.056, 0.048, [2.5, 2.3], 0.08),
            EyeShape::Sharp => (0.088, 0.066, 0.054, [2.3, 2.5], 0.04),
            EyeShape::Sleepy => (0.086, 0.050, 0.074, [3.0, 2.3], 0.0),
            EyeShape::Dot => (0.030 + 0.014 * toon, 0.045 + 0.022 * toon, 0.045 + 0.022 * toon, [2.0, 2.0], 0.0),
        };
        let small = lerp(1.0, 0.62, real);
        let big = 1.0 + 0.36 * chibi + 0.12 * c;
        let eye = EyeShapeOf {
            x: 0.173 * e.spacing * (1.0 + wide * 0.6),
            z: lerp(lerp(0.422, 0.386, c.max(chibi)), 0.440, real) - 0.4 * long,
            half: h * s * lerp(1.0, 0.86, real) * big * lerp(1.0, 0.98, m),
            up: u * s * small * big * lerp(1.0, 0.92, m),
            down: d * s * small * big * lerp(1.0, 0.94, m),
            tilt: e.tilt.to_radians().tan() * 2.0 * h * s,
            lid,
            peak,
            iris: if dot { vec2(0.03, 0.045) } else { vec2(0.048, 0.076) * s * big * vec2(lerp(1.0, 0.95, real), lerp(1.0, 0.68, real)) * vec2(lerp(1.0, 0.76, m), lerp(1.0, 0.72, m)) * if matches!(e.shape, EyeShape::Narrow | EyeShape::Sharp) { vec2(0.94, 0.90) } else { Vec2::ONE } },
            lash: e.lashes,
            brow_z: lerp(0.580, 0.556, real) + (s - 1.0) * 0.05 - 0.028 * c.max(chibi) - 0.4 * long - if m > 0.5 { 0.022 } else { 0.0 },
            brow: e.brows,
            brow_angle: e.brow_angle,
        };
        HeadShape {
            rows, chin, nose: f.nose,
            nose_like: match f.nose_shape { Nose::Straight => [1.0, 1.0, 0.0, 0.0, 0.0], Nose::Small => [0.55, 0.85, 0.008, 0.0, 0.0], Nose::Pointed => [1.65, 0.80, 0.0, 0.5, 0.0], Nose::Round => [1.25, 1.45, 0.0, 0.0, 1.0], Nose::Broad => [0.95, 1.75, 0.0, 0.1, 0.5], Nose::Hooked => [1.75, 0.90, -0.012, 1.0, 0.0] }, cheeks: full, lips: lerp(0.6, 1.4, real), socket: lerp(1.0, 1.5, real), real, eye,
            mouth_z: lerp(0.154, 0.185, real) - 0.02 * c.max(chibi) - 0.6 * long,
            mouth_w: lerp(lerp(0.047, 0.066, m), 0.115, real) * f.mouth * lerp(1.0, 1.2, toon),
            style: p.style, ears: f.ears, pointed: f.pointed, soft: lerp(0.82, 0.3, real), light: p.faces.is_some(),
        }
    }

    /// The left ear: middle, the way it looks, up, back; and its size.
    fn ear_plane(&self) -> ([Vec3; 4], f32) {
        let mid = self.side(FRAC_PI_2 * 1.10, 0.315);
        // it opens to the front and side
        let out = vec3(0.86, -0.46, 0.05).normalize();
        let up = (vec3(0.05, 0.14, 1.0) - out * vec3(0.05, 0.14, 1.0).dot(out)).normalize();
        let back = up.cross(out).normalize();
        ([mid, out, up, if back.y < 0.0 { -back } else { back }], self.ears * if self.style == Style::Chibi { 0.9 } else { 1.0 })
    }
    /// The bare head at an angle and a height.
    fn side(&self, a: f32, z: f32) -> Vec3 {
        let (mut lo, mut hi) = (-0.2, 1.0);
        for _ in 0..18 {
            let q = (lo + hi) * 0.5;
            if self.bare(a, q, 0.0).z > z { hi = q } else { lo = q }
        }
        self.bare(a, lo, 0.0)
    }
    /// Lobe of the left ear and the way it looks.
    pub fn lobe(&self) -> (Vec3, Vec3) {
        let ([mid, out, up, back], k) = self.ear_plane();
        (mid - up * 0.092 * k + back * 0.026 * k + out * 0.016, out)
    }
    /// The bare head without a face. `a`: 0 = front, PI/2 = left; `q`: 1 crown .. 0 chin .. -0.5 neck.
    pub fn bare(&self, a: f32, q: f32, out: f32) -> Vec3 {
        let [yf, w, zs, ys, yb, zb, n] = self.rows.at(q);
        let zf = if q >= 0.0 { q } else if q > -0.2 { -q * 0.26 } else { 0.052 - (-q - 0.2) * 0.8 };
        let (s, c) = a.sin_cos();
        // behind the corner of the jaw the head draws in to the neck
        let n = if c < 0.0 { lerp(n, 1.25, smoothstep(0.30, 0.10, q) * smoothstep(-0.16, -0.04, q)) } else { n };
        let x = spow(s, 2.0 / n);
        let u = x.abs();
        // the tip of the chin: straight sides that meet in a small round
        let pow = 1.76 + 0.40 * self.chin;
        let tip = 0.13 + 0.10 * self.chin.max(0.0);
        let g = 1.0 - ((u * u + tip * tip).powf(pow * 0.5) - tip.powf(pow)) / ((1.0 + tip * tip).powf(pow * 0.5) - tip.powf(pow));
        // the chin itself is a small soft bump below the line of the jaw
        let bump = 0.03 * (1.0 - 0.6 * self.chin.clamp(0.0, 1.0));
        let g = g * (1.0 - bump) + bump * smoothstep(0.02, 0.36, u);
        let (y, z) = if c >= 0.0 { (ys - (ys - yf + out) * spow(c, 2.0 / n), zs + (zf - zs) * g) } else { (ys + (yb - ys + out) * spow(-c, 2.0 / n), zs + (zb - zs) * (1.0 - u * u).max(0.0).powf(0.62)) };
        vec3(x * (w + out), y, z + out * smoothstep(0.55, 1.0, q))
    }
    /// (angle, q) of the place on the front that is seen at (x, z).
    pub fn find(&self, x: f32, z: f32) -> (f32, f32) {
        let place = |q: f32| {
            let r = self.rows.at(q);
            let u = (x.abs() / r[1].max(1e-4)).min(1.0);
            (u, r[6])
        };
        let angle = |q: f32| { let (u, n) = place(q); u.powf(n / 2.0).min(1.0).asin() };
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..22 {
            let q = (lo + hi) * 0.5;
            if self.bare(angle(q), q, 0.0).z > z { hi = q } else { lo = q }
        }
        let q = (lo + hi) * 0.5;
        (angle(q) * x.signum(), q)
    }
    /// What the face adds to the bare head.
    fn relief(&self, p: Vec3) -> Vec3 {
        if p.y > 0.05 {
            return Vec3::ZERO;
        }
        let ax = p.x.abs();
        let z = p.z;
        let e = &self.eye;
        let front = smoothstep(0.05, -0.12, p.y);
        let mut d = Vec3::ZERO;
        // eye sockets
        let dx = (ax - e.x * 1.02) / (e.half * 1.35);
        let dz = (z - e.z - 0.01) / (0.105 * lerp(1.0, 0.8, self.real));
        d.y += 0.017 * self.socket * bell(dx * dx * 0.9) * bell(dz * dz * 0.8) * front;
        // the root of the nose lies back, the brow stands over it
        d.y += lerp(0.024, 0.010, self.real) * bell((z - e.z - 0.030) / 0.062) * bell(p.x / 0.105) * front;
        // cheeks: fullest below the outer half of the eye
        let ck = bell((ax - 0.215) / 0.105) * bell((z - 0.250) / 0.080);
        d += vec3(0.016 * p.x.signum(), -0.018, 0.0) * ck * (0.35 + 1.2 * self.cheeks) * front;
        // seen from the side front the outline goes in at the eye and out again at the cheek
        let out = vec3(p.x, p.y * 0.8, 0.0).normalize_or_zero() * bell((ax - 0.33) / 0.11) * front * (1.0 - self.real);
        d += out * (0.008 * bell((z - 0.275) / 0.070) - 0.014 * bell((z - e.z - 0.030) / 0.065));
        // brow bone, only on real faces
        d.y -= 0.012 * self.real * bell((z - e.brow_z + 0.015) / 0.03) * bell((ax - 0.12) / 0.12);
        // nose
        let (top, tip, base) = (lerp(0.405, 0.465, self.real), lerp(0.272, 0.285, self.real), lerp(0.243, 0.246, self.real));
        let [longer, wider, lower, bridge, ball] = self.nose_like;
        let (tip, base) = (tip + lower, base + lower);
        let long = lerp(0.037, 0.095, self.real) * self.nose * longer;
        if z < top && z > base - 0.03 {
            let run = if z >= tip { ((top - z) / (top - tip)).powf(lerp(lerp(2.3, 1.15, self.real), 0.95, bridge)) } else { smoothstep(base - 0.006, tip - 0.004, z) };
            let half = wider * lerp(lerp(0.016, 0.026, self.real), lerp(0.028, 0.050, self.real), smoothstep(top, tip, z));
            let across = bell((p.x / half).powi(2).abs().powf(0.9)).max(0.0);
            d.y -= long * run * across;
            // wings
            d.y -= 0.022 * ball * self.nose * bell(p.x / 0.030) * bell((z - tip - 0.002) / 0.022);
            d.y -= 0.026 * self.real.max((wider - 1.0).max(0.0) * 0.8) * self.nose * bell((ax - 0.040) / 0.016) * bell((z - 0.262) / 0.018);
        }
        // lips and the dent below them
        let mz = self.mouth_z;
        let lx = bell((p.x / (self.mouth_w * 0.85)).powi(2));
        d.y -= 0.0075 * self.lips * lx * (bell((z - mz - 0.017) / 0.013) + 1.15 * bell((z - mz + 0.018) / 0.014));
        d.y += 0.0075 * bell((z - mz + 0.052) / 0.020) * bell(p.x / 0.06);
        d.y += 0.0030 * self.lips * bell((z - mz - 0.045) / 0.018) * bell(p.x / 0.02);
        d
    }
    /// Skin at angle and q, with the face on it.
    pub fn at(&self, a: f32, q: f32) -> Vec3 {
        let p = self.bare(a, q, 0.0);
        p + self.relief(p)
    }
    /// The place on the front seen at (x, z).
    pub fn front(&self, x: f32, z: f32) -> Vec3 {
        let (a, q) = self.find(x, z);
        let mut p = self.at(a, q);
        p.x = x;
        p
    }
    /// Direction for the light: an egg instead of all the details.
    fn egg(&self, p: Vec3) -> Vec3 {
        vec3(p.x * 0.95, p.y - 0.10, (p.z - 0.42) * 0.42).normalize_or(Vec3::NEG_Y)
    }

    /// Upper and lower lid of the left eye at `s`: 0 inner .. 1 outer corner.
    pub(super) fn lids(&self, s: f32, pose: &Pose, side: usize) -> [Vec2; 2] {
        let e = &self.eye;
        let k = 2.0 * s - 1.0;
        let x = e.x + e.half * k;
        let base = e.z + e.tilt * (s - 0.5);
        let bump = |pow: f32, peak: f32| {
            // move the highest point sideways without moving the corners
            let k = k - peak * (1.0 - k * k);
            let pow = if k < 0.0 { 1.8f32.min(pow) } else { pow };
            (1.0 - k.abs().powf(pow)).max(0.0).powf(1.0 / pow.min(2.4))
        };
        let (up, low) = (bump(e.lid[0], e.peak), bump(e.lid[1], e.peak * 0.6));
        let wide = pose.wide[side];
        let slant = pose.slant[side];
        // anger presses the inner half down, sadness the outer one
        let press = if slant > 0.0 { slant * 0.55 * smoothstep(0.85, -0.7, k) } else { -slant * 0.45 * smoothstep(-0.6, 0.9, k) };
        let top = base + e.up * up * (1.0 + 0.22 * wide - press);
        let bot = base - e.down * low * (1.0 + 0.16 * wide - 0.62 * pose.lower[side]);
        let joy = pose.joy[side];
        let arc = (1.0 - k * k).max(0.0);
        let shut = base + lerp(-0.60 * e.down * arc.powf(0.8), 0.62 * e.up * arc.powf(0.85) - 0.30 * e.down, joy);
        let c = pose.lid[side];
        [vec2(x, lerp(top, shut, c)), vec2(x, lerp(bot, shut - 0.0006, c))]
    }
    /// Upper and lower edge of the mouth at `s`: -1 right .. 1 left corner.
    pub fn lipline(&self, s: f32, m: &Mouth) -> [Vec2; 2] {
        let w = self.mouth_w * (1.0 + m.wide);
        let x = m.x + w * s;
        let k = s.abs();
        let base = self.mouth_z + m.z + lerp(0.013, 0.020, self.real) * m.smile * (k.powf(1.8) - 0.35) + 0.016 * m.skew * s * (0.5 + 0.5 * k) + 0.007 * m.wave * (s * 9.0).sin() * (1.0 - k * k);
        let round = (1.0 - k * k).max(0.0).sqrt();
        let flat = (1.0 - k.powf(3.2)).max(0.0).powf(0.8);
        // sharp corners as in a smile, or boxy with both rows of teeth
        let deep = lerp((1.0 - k * k).max(0.0).powf(0.85), (1.0 - k.powf(2.8)).max(0.0).powf(0.55), (-m.round).max(0.0));
        let oval = m.round.max(0.0);
        // the bow of the upper lip
        let bow = 0.0024 * self.real * (bell((k - 0.22) / 0.16) - bell(k / 0.12)) * (1.0 - oval);
        [vec2(x, base + bow + m.up * lerp(flat, round, oval)), vec2(x, base - 0.0004 - m.down * lerp(deep, round, oval))]
    }
    pub fn eye_center(&self, side: usize) -> Vec3 {
        let e = &self.eye;
        let n = vec3(OUTWARD.sin(), -OUTWARD.cos(), 0.0);
        let p = self.front(e.x, e.z) + vec3(0.0, DEEP, 0.0) - n * BALL;
        if side == 0 { p } else { p * vec3(-1.0, 1.0, 1.0) }
    }
}

/// Columns and rows: the face is a net of lines around the head that opens into rings around eyes
/// and mouth.
struct Net {
    /// place of every column of the left half, as angle at eye height
    cols: Vec<f32>,
    qs: Vec<f32>,
    /// columns and rows of the openings (first, last)
    eye: [(usize, usize); 2],
    mouth: [(usize, usize); 2],
    /// steps between two knots
    res: usize,
}
/// the opening in the net for the mouth, above and below its line
const MOUTH: (f32, f32) = (0.052, 0.068);
fn net(h: &HeadShape) -> Net {
    let e = &h.eye;
    let res = if h.light { 1 } else { 2 };
    let (x0, x1) = ((e.x - e.half - 0.034).max(0.050), (e.x + e.half + 0.052).min(0.372));
    // half of the columns: middle, mouth, eye, side, back
    let knots: Vec<f32> = {
        let r = h.rows.at(e.z);
        let angle = |x: f32| (x / r[1]).min(1.0).powf(r[6] / 2.0).asin();
        let mut k = vec![0.0, angle(x0 * 0.5), angle(x0)];
        (1..=11).for_each(|i| k.push(angle(lerp(x0, x1, i as f32 / 11.0))));
        let last = *k.last().unwrap();
        (1..=15).for_each(|i| { let t = i as f32 / 15.0; k.push(last + (PI - last) * (t * 0.86 + 0.14 * t * t)) });
        k
    };
    let table = Table::new(knots.iter().enumerate().map(|(i, a)| (i as f32, [*a])).collect());
    let cols: Vec<f32> = (0..=28 * res).map(|i| table.at(i as f32 / res as f32)[0]).collect();
    let (ez1, ez0) = (e.z + e.up + 0.040 + e.tilt.max(0.0) * 0.5, e.z - e.down - 0.036);
    let (mz1, mz0) = (h.mouth_z + MOUTH.0, h.mouth_z - MOUTH.1);
    let mut rows = vec![1.0, 0.988, 0.955, 0.905, 0.845, 0.78, 0.71];
    let top = 0.71;
    (1..=3).for_each(|i| rows.push(lerp(top, ez1, i as f32 / 3.0)));
    let eye0 = rows.len() - 1;
    (1..=8).for_each(|i| rows.push(lerp(ez1, ez0, i as f32 / 8.0)));
    let eye1 = rows.len() - 1;
    rows.push(lerp(ez0, mz1, 0.5));
    rows.push(mz1);
    let m0 = rows.len() - 1;
    (1..=5).for_each(|i| rows.push(lerp(mz1, mz0, i as f32 / 5.0)));
    let m1 = rows.len() - 1;
    for q in [0.066, 0.035, 0.012, 0.0, -0.02, -0.05, -0.085, -0.12, -0.16, -0.2] {
        rows.push(q);
    }
    let table = Table::new(rows.iter().enumerate().map(|(i, q)| (i as f32, [*q])).collect());
    let qs: Vec<f32> = (0..=(rows.len() - 1) * res).map(|i| table.at(i as f32 / res as f32)[0]).collect();
    Net { cols, qs, eye: [(2 * res, 13 * res), (eye0 * res, eye1 * res)], mouth: [(0, 5 * res), (m0 * res, m1 * res)], res }
}

/// Build the head. `neck`: the ring of the body the head ends on (56 places in head coordinates).
pub fn build(h: &HeadShape, pose: &Pose, mats: Mats, neck: &[Vec3]) -> Shape {
    // speaking is small, only a shout is large
    let mut own = *pose;
    let by = lerp(lerp(0.66, 1.0, smoothstep(0.07, 0.13, own.mouth.down)), 1.0, h.real);
    own.mouth.up *= by;
    own.mouth.down *= by;
    let pose = &own;
    let n = net(h);
    let mut s = Shape::default();
    let head = Skin::one(b::HEAD);
    let res = n.res;
    let ring = 56 * res; // vertices around the head
    let few = |full: usize, light: usize| if h.light { light } else { full };
    let half = ring / 2;
    let col = |c: usize| if c <= half { n.cols[c] } else { -n.cols[ring - c] };
    let last = n.qs.len();
    let down = few(6, 3); // rows of the neck
    let line = |q: f32| smoothstep(-0.085, -0.040, q);
    let put = |s: &mut Shape, p: Vec3, q: f32| {
        let mut v = Vert::new(p, if q < -0.02 { Skin::one(b::NECK).mix(head, smoothstep(-0.26, -0.02, q)) } else { head });
        // no line where the jaw goes under the ear
        v.look[0] = line(q) * smoothstep(0.05, -0.02, p.y - 0.4 * (q - 0.2).max(0.0));
        // the nose has only a hint of a line
        v.look[0] *= 1.0 - lerp(0.50, 0.0, h.real) * bell(p.x / 0.07) * bell((p.z - 0.29) / 0.08);
        // the light sees an egg; below the jaw the real surface
        v.n = h.egg(p);
        v.look[2] = q;
        s.vert(v)
    };
    // rows from the crown down; the crown itself is one point
    let mut ids: Vec<Vec<u32>> = vec![];
    let crown = put(&mut s, h.at(0.0, 1.0), 1.0);
    ids.push(vec![crown; ring]);
    for q in &n.qs[1..] {
        ids.push((0..ring).map(|c| { let p = h.at(col(c), *q); put(&mut s, p, *q) }).collect());
    }
    // the neck goes over into the body's
    let end = *ids.last().unwrap().first().unwrap();
    let _ = end;
    let above: Vec<Vec3> = ids.last().unwrap().iter().map(|i| s.verts[*i as usize].p).collect();
    let goal: Vec<Vec3> = (0..ring).map(|c| { let k = c / res; let f = (c % res) as f32 / res as f32; neck[k % neck.len()].lerp(neck[(k + 1) % neck.len()], f) }).collect();
    let even = |c: usize| c as f32 / ring as f32 * TAU;
    for r in 1..=down {
        let t = r as f32 / down as f32;
        ids.push(
            (0..ring)
                .map(|c| {
                    // columns crowd at the front of the face and spread evenly on the way down
                    let a = col(c) + wrap(even(c) - col(c)) * smoothstep(0.0, 0.85, t);
                    let k = a.rem_euclid(TAU) / TAU * ring as f32;
                    let i = k as usize % ring;
                    let to = goal[i].lerp(goal[(i + 1) % ring], k.fract());
                    let _ = &above;
                    let from = h.at(a, -0.2 - 0.16 * t);
                    let mut p = from.lerp(to, smoothstep(0.0, 1.0, t));
                    p.z = lerp(from.z, to.z, t);
                    let p = if r == down { goal[c] } else { p };
                    let mut v = Vert::new(p, Skin::one(b::NECK));
                    v.look = [0.0, 0.0, -0.2 - 0.2 * t, 1.0];
                    s.vert(v)
                })
                .collect(),
        );
    }
    let [(ec0, ec1), (er0, er1)] = n.eye;
    let [(_, mc1), (mr0, mr1)] = n.mouth;
    let open = |r: usize, c: usize| {
        let k = c.min(ring - 1 - c);
        (r >= er0 && r < er1 && k >= ec0 && k < ec1) || (r >= mr0 && r < mr1 && k < mc1)
    };
    let uv = |p: Vec3, q: f32, a: f32| if a.abs() > FRAC_PI_2 * 0.98 || q < -0.02 { None } else { Some(vec2(p.x + 0.5, (p.z + 0.2) / 1.3)) };
    let plain = vec2(0.02, 0.98);
    let paint = |s: &Shape, v: [u32; 4]| {
        let t = v.map(|i| { let v = &s.verts[i as usize]; uv(v.p, v.look[2], if v.p.y > 0.03 { PI } else { 0.0 }) });
        if t.iter().any(|t| t.is_none()) { [plain; 4] } else { t.map(|t| t.unwrap()) }
    };
    for r in 0..last - 1 + down {
        for c in 0..ring {
            if open(r, c) {
                continue;
            }
            let d = (c + 1) % ring;
            let v = [ids[r + 1][c], ids[r + 1][d], ids[r][d], ids[r][c]];
            let t = paint(&s, v);
            let under = r >= last || n.qs[r] < -0.105;
            s.quad(v, t, if under { mats.neck } else { mats.skin });
        }
    }

    // ---------------------------------------------------------------- eyes
    let e = h.eye;
    for side in 0..2 {
        let m = if side == 0 { Vec3::ONE } else { vec3(-1.0, 1.0, 1.0) };
        let cc = |c: usize| if side == 0 { c } else { (ring - c) % ring };
        // the edge of the opening: inner middle, down, outwards, up, back
        let (cm, rm) = ((ec0, ec1), (er0 + er1) / 2);
        let mut edge: Vec<u32> = vec![];
        (rm..er1).for_each(|r| edge.push(ids[r][cc(cm.0)]));
        (cm.0..cm.1).for_each(|c| edge.push(ids[er1][cc(c)]));
        (er0 + 1..=er1).rev().for_each(|r| edge.push(ids[r][cc(cm.1)]));
        (cm.0 + 1..=cm.1).rev().for_each(|c| edge.push(ids[er0][cc(c)]));
        (er0..rm).for_each(|r| edge.push(ids[r][cc(cm.0)]));
        let k = edge.len();
        let from: Vec<Vec3> = edge.iter().map(|i| s.verts[*i as usize].p * m).collect();
        let lid = |i: usize| -> Vec2 {
            let f = i as f32 / k as f32 * 2.0;
            let ease = |u: f32| u - 0.075 * (TAU * u).sin();
            if f <= 1.0 { h.lids(ease(f), pose, side)[1] } else { h.lids(ease(2.0 - f), pose, side)[0] }
        };
        let rings = few(8, 3);
        let mut all = vec![edge.clone()];
        let shut = pose.lid[side];
        for r in 1..=rings {
            let t = r as f32 / rings as f32;
            let row = (0..k)
                .map(|i| {
                    let to = lid(i);
                    let f = 1.0 - (1.0 - t).powf(1.25);
                    let x = vec2(from[i].x, from[i].z).lerp(to, f);
                    let mut p = h.front(x.x, x.y);
                    // closed lids lie over the ball
                    p.y -= 0.007 * shut * bell((x.x - e.x) / (e.half * 0.8)) * bell((x.y - e.z) / (e.up * 1.1)) * t;
                    let v = put(&mut s, p * m, 0.4);
                    let q = &mut s.verts[v as usize];
                    q.look[0] = smoothstep(0.5, 0.1, t);
                    v
                })
                .collect();
            all.push(row);
        }
        // the edge turns inwards
        for (back, grow) in [(0.010, 0.000), (0.040, 0.010)] {
            let row = (0..k)
                .map(|i| {
                    let p = s.verts[all[rings][i] as usize].p * m;
                    let out = vec2(p.x - e.x, p.z - e.z).normalize_or_zero() * grow;
                    let v = put(&mut s, (p + vec3(out.x, back, out.y)) * m, 0.4);
                    s.verts[v as usize].look[0] = 0.0;
                    v
                })
                .collect();
            all.push(row);
        }
        for r in 0..all.len() - 1 {
            for i in 0..k {
                let j = (i + 1) % k;
                let v = if side == 0 { [all[r][i], all[r][j], all[r + 1][j], all[r + 1][i]] } else { [all[r][j], all[r][i], all[r + 1][i], all[r + 1][j]] };
                let t = paint(&s, v);
                s.quad(v, t, mats.skin);
            }
        }
        // eyeball: the part of a ball that can be seen
        let c = h.eye_center(0);
        let ball = |yaw: f32, pitch: f32, r: f32| c + vec3(yaw.sin() * pitch.cos(), -yaw.cos() * pitch.cos(), pitch.sin()) * r;
        let (hx, hz) = ((e.half + 0.028) / BALL, (e.up.max(e.down) + 0.05) / BALL);
        let first = s.faces.len();
        s.sheet(few(13, 6), few(11, 5), false, mats.white, |u, v| vec2(u, v), |u, v| {
            let mut p = ball(OUTWARD + (u - 0.5) * 2.0 * hx, (v - 0.5) * 2.0 * hz, BALL);
            p.y = p.y.max(h.front(p.x.min(0.36), p.z).y + 0.012);
            Vert { n: vec3(0.25, -1.0, 0.15).normalize() * m, ..Vert::new(p * m, head).line(0.0) }
        });
        if side == 1 {
            super::body::flip_from(&mut s, first);
        }
        // iris: a round piece just above it, turned to the front, that moves with the eye bone
        let sees = [pose.look[0] * m.x, pose.look[1]];
        let (rx, rz) = (e.iris.x * (1.0 + pose.iris), e.iris.y * (1.0 + pose.iris));
        let aim = OUTWARD - 0.012 / BALL + sees[0];
        let high = (0.002 + 0.10 * (e.up - e.down)) / BALL + sees[1];
        let bone = Skin::one(b::EYE + side as u16);
        let place = |u: f32, r: f32| {
            let (sn, cs) = (u * TAU).sin_cos();
            // follows the ball at the edge, hollow towards the middle: looks at you from every side
            let sink = -0.0065 * (1.0 - r * r);
            (ball(aim + cs * r * rx / BALL, high + sn * r * rz / BALL, BALL + 0.0035 + sink * 0.0), vec2(0.5 + 0.5 * r * cs * m.x, 0.5 + 0.5 * r * sn))
        };
        let first = s.faces.len();
        let nrm = vec3(0.1, -1.0, 0.15).normalize() * m;
        let segs = few(36, 16);
        let mut rows: Vec<Vec<u32>> = vec![];
        for r in [1.0f32, 0.72, 0.4] {
            rows.push((0..segs).map(|i| s.vert(Vert { n: nrm, ..Vert::new(place(i as f32 / segs as f32, r).0 * m, bone).line(1.0) })).collect());
        }
        let mid = s.vert(Vert { n: nrm, ..Vert::new(place(0.0, 0.0).0 * m, bone).line(0.0) });
        let mat = mats.iris[side];
        for (r, f) in [(1.0f32, 0.72f32), (0.72, 0.4)].iter().enumerate() {
            for i in 0..segs {
                let j = (i + 1) % segs;
                let t = |i: usize, r: f32| place(i as f32 / segs as f32, r).1;
                s.quad([rows[r][i], rows[r][j], rows[r + 1][j], rows[r + 1][i]], [t(i, f.0), t(i + 1, f.0), t(i + 1, f.1), t(i, f.1)], mat);
            }
        }
        for i in 0..segs {
            let j = (i + 1) % segs;
            let t = |i: usize| place(i as f32 / segs as f32, 0.4).1;
            s.quad([rows[2][i], rows[2][j], mid, mid], [t(i), t(i + 1), vec2(0.5, 0.5), vec2(0.5, 0.5)], mat);
        }
        if side == 1 {
            super::body::flip_from(&mut s, first);
        }

        // ------------------------------------------------------------ lashes and the fold above
        let mut t = Shape::default();
        let on = |p: Vec2, out: f32| h.front(p.x, p.y) - Vec3::Y * out;
        let l = e.lash;
        let up_at = |s: f32| h.lids(s, pose, side)[0];
        let corner = up_at(1.0);
        // the wing: longer lashes sweep further
        let away = vec2(0.014 + 0.012 * l, lerp(0.002 + 0.002 * l, -0.006, shut) * if pose.joy[side] > 0.5 { -0.6 } else { 1.0 });
        let stout = lerp(0.0110, 0.0180, (l * 0.7).min(1.0)) * lerp(1.0, 0.62, h.real) * lerp(1.0, 0.72, shut) * (e.half / 0.085).min(1.15);
        let edge_of = |v: f32| {
            // 0..0.86 on the lid, then the wing
            if v < 0.86 { up_at(0.015 + 0.985 * v / 0.86) } else { let f = (v - 0.86) / 0.14; corner + away * f * (0.75 + 0.25 * f) }
        };
        let thick = |v: f32| stout * (smoothstep(-0.05, 0.42, v) * 0.80 + 0.20 + 0.25 * bell((v - 0.72) / 0.2)) * (1.0 - smoothstep(0.80, 1.0, v)).max(0.02) * lerp(1.0, 0.8, smoothstep(0.6, 0.0, v));
        let bend = |v: f32| { let d = (edge_of((v + 0.015).min(1.0)) - edge_of((v - 0.015).max(0.0))).normalize_or(Vec2::X); vec2(-d.y, d.x) };
        t.strip(h.light, 8, [34, 12], mats.lash, |u, v| vec2(v, u), |u, v| {
            let (sn, cs) = (u * TAU).sin_cos();
            let w = thick(v) * 0.5;
            let q = edge_of(v) + bend(v) * (w * 0.80 + cs * w);
            let out = 0.0055 + sn * (0.0045 + w * 0.30) + 0.003 * bell((v - 0.7) / 0.3);
            Vert { n: vec3(0.2, -1.0, 0.1).normalize(), ..Vert::new(on(q, out), head).line(1.0) }
        });
        // single lashes at the outer end, and below
        let spike = |t: &mut Shape, root: Vec2, tip: Vec2, w: f32| {
            let side = (tip - root).perp().normalize_or_zero() * w;
            let curve = |v: f32| root.lerp(tip, v) + (tip - root).perp() * 0.12 * (PI * v).sin();
            t.strip(h.light, 4, [5, 3], mats.lash, |u, v| vec2(v, u), |u, v| {
                let (sn, cs) = (u * TAU).sin_cos();
                let r = (1.0 - v).powf(0.8).max(0.03);
                Vert { n: vec3(0.2, -1.0, 0.1).normalize(), ..Vert::new(on(curve(v) + side * cs * r, 0.006 + 0.003 * sn * r), head).line(0.6 * r) }
            });
        };
        if l > 0.0 && !h.light {
            let flip = lerp(1.0, -0.75, shut);
            for (at, len, lean) in [(0.84, 0.024, 0.42f32), (0.74, 0.020, 0.85)] {
                let root = edge_of(at) + bend(at) * thick(at) * 0.55 * if flip > 0.0 { 1.0 } else { 0.2 };
                spike(&mut t, root, root + vec2(lean.cos(), lean.sin() * flip) * len * l, 0.0034);
            }
            // lower lid: two short ones near the corner and a fine line
            for (at, len) in [(0.70, 0.010), (0.52, 0.008)] {
                let root = h.lids(at, pose, side)[1] + vec2(0.0, 0.001);
                spike(&mut t, root, root + vec2(0.35, -0.90) * len * l * lerp(1.0, 0.25, shut), 0.0018);
            }
        }
        t.strip(h.light, 5, [16, 5], mats.line, |u, v| vec2(v, u), |u, v| {
            let (sn, cs) = (u * TAU).sin_cos();
            let at = lerp(0.52, 0.93, v);
            let q = h.lids(at, pose, side)[1] - vec2(0.0, 0.0008);
            let w = 0.0020 * (PI * v).sin().powf(0.6).max(0.05) * lerp(1.0, 0.3, shut) * lerp(0.7, 1.0, l.min(1.0));
            Vert { n: Vec3::NEG_Y, ..Vert::new(on(q + vec2(0.0, cs * w), 0.0024 + sn * 0.0018), head).line((PI * v).sin()) }
        });
        // the fold of the upper lid
        t.strip(h.light, 5, [18, 7], mats.line, |u, v| vec2(v, u), |u, v| {
            let (sn, cs) = (u * TAU).sin_cos();
            let at = lerp(0.16, 0.93, v);
            let open = h.lids(at, &Pose { lid: [pose.lid[side] * 0.42; 2], ..*pose }, side)[0];
            let q = open + vec2(0.002 * v, stout * 0.95 + 0.0170 * (0.80 + 0.20 * v));
            let w = 0.0024 * (PI * v).sin().powf(0.7).max(0.05) * lerp(1.0, 0.15, shut);
            Vert { n: Vec3::NEG_Y, ..Vert::new(on(q + vec2(0.0, cs * w), 0.0016 + sn * 0.0014), head).line((PI * v).sin()) }
        });
        // brow
        let brow = |v: f32| {
            let k = v * 2.0 - 1.0; // -1 inner end
            let x = e.x * 1.02 + 0.074 * k - 0.016 * pose.frown * (1.0 - v) + 0.006;
            let arch = 0.017 * (1.0 - (k - 0.25).abs().powf(1.8) * 0.75);
            let tilt = e.brow_angle.to_radians().tan() * 0.088 * k;
            let z = e.brow_z + arch + tilt + 0.050 * pose.brow[side] + 0.060 * pose.brow_in[side] * (1.0 - v).powf(1.15) + 0.064 * pose.brow_out[side] * v.powf(1.3) - 0.014 * pose.frown * (1.0 - v);
            vec2(x, z)
        };
        t.strip(h.light, 8, [20, 8], mats.brow, |u, v| vec2(v, u), |u, v| {
            let (sn, cs) = (u * TAU).sin_cos();
            let w = 0.0088 * e.brow.powf(0.7) * (smoothstep(-0.05, 0.35, v) * 0.6 + 0.4) * (1.0 - smoothstep(0.40, 1.0, v) * 0.92) * if v == 0.0 { 0.55 } else { 1.0 };
            let d = (brow((v + 0.03).min(1.0)) - brow((v - 0.03).max(0.0))).normalize_or(Vec2::X);
            let q = brow(v) + vec2(-d.y, d.x) * cs * w;
            let p = on(q, 0.0042 + sn * 0.0042);
            Vert { n: vec3(0.1, -1.0, 0.1).normalize(), ..Vert::new(p, head).line(1.0) }
        });
        if side == 1 {
            t = t.mirrored(|b| b);
        }
        s.add(&t);
    }

    // ---------------------------------------------------------------- mouth
    let m = pose.mouth;
    let mc = |c: i32| if c >= 0 { c as usize } else { (ring as i32 + c) as usize };
    let (c1, rm) = (mc1 as i32, (mr0 + mr1) / 2);
    let mut edge: Vec<u32> = vec![];
    (rm..mr1).for_each(|r| edge.push(ids[r][mc(-c1)]));
    (-c1..c1).for_each(|c| edge.push(ids[mr1][mc(c)]));
    (mr0 + 1..=mr1).rev().for_each(|r| edge.push(ids[r][mc(c1)]));
    (-c1 + 1..=c1).rev().for_each(|c| edge.push(ids[mr0][mc(c)]));
    (mr0..rm).for_each(|r| edge.push(ids[r][mc(-c1)]));
    let k = edge.len();
    let from: Vec<Vec3> = edge.iter().map(|i| s.verts[*i as usize].p).collect();
    let lip = |i: usize| -> Vec2 {
        let f = i as f32 / k as f32 * 2.0;
        let ease = |u: f32| { let s = u * 2.0 - 1.0; (s * FRAC_PI_2).sin() * 0.55 + s * 0.45 };
        if f <= 1.0 { h.lipline(ease(f), &m)[1] } else { h.lipline(ease(2.0 - f), &m)[0] }
    };
    // an open jaw takes the chin along; what lies between lip and chin is pushed together
    let deep = m.down - m.z.min(0.0);
    let chin = deep * lerp(0.30, 0.40, smoothstep(0.07, 0.16, deep));
    let rim = h.mouth_z - MOUTH.1;
    let below = chin.max(deep + 0.016 - MOUTH.1);
    // a wide mouth pushes the cheeks aside, along the surface
    let side = from.iter().map(|p| p.x).fold(0.0, f32::max);
    let wide = (h.mouth_w * (1.0 + m.wide) + m.x.abs() + 0.023).max(side);
    let turn = |x: f32| h.find(x, lerp(rim, h.mouth_z, 0.35)).0;
    let (edge_at, push) = (turn(side), turn(wide) - turn(side));
    // the front of the face with the chin lowered
    let on = |x: f32, z: f32| vec3(x, h.front(x, if z < h.mouth_z { h.mouth_z - (h.mouth_z - z) * h.mouth_z / (h.mouth_z + chin) } else { z }).y, z);
    let jaw = |p: Vec3| {
        let mut to = p;
        let by = push * smoothstep(rim - 0.10, rim, p.z) * smoothstep(h.mouth_z + 0.15, h.mouth_z + 0.05, p.z) * smoothstep(-0.12, -0.24, p.y);
        if by > 1e-5 {
            let (a, q) = h.find(p.x, p.z);
            let far = a.abs();
            to += h.at(a + a.signum() * by * if far < edge_at { far / edge_at } else { smoothstep(edge_at + 0.75, edge_at, far) }, q) - h.at(a, q);
        }
        let by = if p.z > rim { below * smoothstep(h.mouth_z + 0.02 + 0.24 * smoothstep(side, 0.27, p.x.abs()), rim, p.z) } else { lerp(chin, below, smoothstep(0.0, rim, p.z)) };
        // it turns around the ears
        to - Vec3::Z * by * ((0.04 - p.y) / 0.36).clamp(0.0, 1.0) * bell(p.x / 0.42)
    };
    if m.down > 0.0 || push > 0.0 {
        for v in s.verts.iter_mut().take(all_skin(&ids)) {
            if v.skin.0[0].0 == b::HEAD {
                v.p = jaw(v.p);
            }
        }
    }
    let middle = |i: usize| smoothstep(0.85, 0.5, from[i].x.abs() / side);
    edge.iter().enumerate().for_each(|(i, v)| s.verts[*v as usize].look[0] *= middle(i));
    let mut all = vec![edge.clone()];
    let rings = few(6, 3);
    for r in 1..=rings {
        let t = r as f32 / rings as f32;
        let row = (0..k)
            .map(|i| {
                let start = jaw(from[i]);
                let x = vec2(start.x, start.z).lerp(lip(i), 1.0 - (1.0 - t).powf(1.35));
                let p = on(x.x, x.y) + (start - on(start.x, start.z)) * (1.0 - t);
                let v = put(&mut s, p, 0.2);
                // folds beside the mouth are not drawn
                s.verts[v as usize].look[0] = smoothstep(0.3, 0.0, t) * middle(i);
                v
            })
            .collect();
        all.push(row);
    }
    let center = vec2(m.x, h.mouth_z + m.z + (m.up - m.down) * 0.5);
    let skin_rows = all.len();
    for (back, grow) in [(0.008, 1.0), (0.030, 1.10), (0.070, 1.22), (0.12, 1.0)] {
        let row = (0..k)
            .map(|i| {
                let q = lip(i);
                let x = center + (q - center) * grow;
                let p = on(q.x, q.y);
                let v = put(&mut s, vec3(x.x, p.y + back, x.y), 0.2);
                s.verts[v as usize].look[0] = 0.0;
                s.verts[v as usize].n = Vec3::NEG_Y;
                v
            })
            .collect();
        all.push(row);
    }
    for r in 0..all.len() - 1 {
        for i in 0..k {
            let j = (i + 1) % k;
            let v = [all[r][i], all[r][j], all[r + 1][j], all[r + 1][i]];
            let inside = r + 1 >= skin_rows;
            let t = if inside { [vec2(0.5, r as f32 / 8.0); 4] } else { paint(&s, v) };
            s.quad(v, t, if inside { mats.mouth } else { mats.skin });
        }
    }
    let back = all.last().unwrap().clone();
    s.cap(&back, true, mats.mouth, vec2(0.5, 0.9), Vec3::ZERO);
    // teeth hang from the upper lip, the tongue lies on the lower one
    let high = m.up + m.down;
    // in a small opening there is only its colour
    let show = smoothstep(0.050, 0.095, high).max(smoothstep(0.4, 0.5, m.teeth)).max(h.real);
    let place = |x: f32, z: f32, back: f32| on(x, z) + Vec3::Y * back;
    s.sheet(few(17, 8), few(4, 2), false, mats.teeth, |u, v| vec2(u, v), |u, v| {
        let k = (u * 2.0 - 1.0) * 0.97;
        let [a, c] = h.lipline(k, &m);
        let low = lerp(a.y, c.y, m.teeth * show);
        let z = lerp(low, a.y + 0.006, v);
        Vert { n: Vec3::NEG_Y, ..Vert::new(place(a.x, z, 0.012 + 0.018 * k * k), head).line(0.0) }
    });
    s.sheet(few(17, 8), few(4, 2), false, mats.teeth, |u, v| vec2(u, v), |u, v| {
        let k = (u * 2.0 - 1.0) * 0.90;
        let [a, c] = h.lipline(k, &m);
        // away behind the lip when they are not shown
        let z = lerp(c.y - 0.006, lerp(c.y, a.y, m.low_teeth), v) - if m.low_teeth > 0.0 { 0.0 } else { 0.004 };
        Vert { n: Vec3::NEG_Y, ..Vert::new(place(a.x, z, 0.014 + 0.018 * k * k), head).line(0.0) }
    });
    s.sheet(few(13, 6), few(6, 3), false, mats.tongue, |u, v| vec2(u, v), |u, v| {
        let k = (u * 2.0 - 1.0) * 0.8;
        let [a, c] = h.lipline(k, &m);
        let tall = high * m.tongue * show * (1.0 - (k / 0.86).powi(2)).max(0.0).powf(0.6);
        let z = c.y - 0.006 + (tall + 0.006) * v;
        Vert { n: vec3(0.0, -0.8, 0.6), ..Vert::new(place(a.x * 0.92 + m.x * 0.08, z, 0.022 + 0.022 * v * v), head).line(0.0) }
    });
    // the drawn line: over the upper lip, thinner around the lower one
    let open = smoothstep(0.03, 0.12, high);
    for (which, w) in [(0usize, lerp(0.0044, 0.0034, open)), (1, 0.0026)] {
        s.strip(h.light, 6, [30, 12], mats.line, |u, v| vec2(v, u), |u, v| {
            let (sn, cs) = (u * TAU).sin_cos();
            let k = ((v * 2.0 - 1.0) * FRAC_PI_2).sin();
            let q = h.lipline(k, &m)[which];
            let taper = (1.0 - k.abs().powi(3)).max(0.0).powf(0.6) * 0.75 + 0.25 * (1.0 - k.abs());
            let w = w * taper.max(0.06) * lerp(1.0, 0.75, h.real);
            let d = (h.lipline((k + 0.03).min(1.0), &m)[which] - h.lipline((k - 0.03).max(-1.0), &m)[which]).normalize_or(Vec2::X);
            let q = q + vec2(-d.y, d.x) * cs * w;
            Vert { n: Vec3::NEG_Y, ..Vert::new(on(q.x, q.y) - Vec3::Y * (0.0012 + sn * 0.0022), head).line(taper) }
        });
    }

    // ---------------------------------------------------------------- ears
    for side in 0..2 {
        let mut t = ear(h, mats.skin, head);
        if side == 1 {
            t = t.mirrored(|b| b);
        }
        s.add(&t);
    }
    // colour channels are free again
    for v in &mut s.verts {
        v.look[2] = 0.0;
        if v.n != Vec3::ZERO && v.skin.0[0].0 != b::EYE && v.skin.0[0].0 != b::EYE + 1 && v.p.z > -0.05 {
            v.look[2] = 0.0;
        }
    }
    let real = s.normals();
    for (v, r) in s.verts.iter_mut().zip(real) {
        // under the jaw and on the neck the true surface counts
        if v.n == Vec3::ZERO {
            v.n = r;
        } else if v.look[0] > 0.0 || v.n != Vec3::NEG_Y {
            let egg = v.n;
            let k = h.soft * smoothstep(-0.02, 0.10, v.p.z + 0.35 * (v.p.y + 0.35).max(0.0) * -1.0);
            v.n = r.lerp(egg, k.clamp(0.0, 1.0)).normalize_or(r);
        }
    }
    s
}
fn all_skin(ids: &[Vec<u32>]) -> usize {
    ids.iter().flatten().max().map_or(0, |v| *v as usize + 1)
}

/// Where the ear is painted in the picture of the face.
pub(super) const EAR: Vec2 = vec2(0.935, 0.895);
/// The left ear: a shell with a rim, sunk into the side of the head.
fn ear(h: &HeadShape, mat: u16, head: Skin) -> Shape {
    let mut s = Shape::default();
    let ([mid, out, up, back], k) = h.ear_plane();
    let (tall, wide) = (0.108 * k, 0.062 * k);
    // outline: broad above, small lobe below; pointed ears grow up and back
    let outline = |a: f32| {
        let (sn, cs) = a.sin_cos();
        let w = wide * (1.0 + 0.24 * sn - 0.10 * (1.0 - sn) * sn.min(0.0).abs());
        let mut p = vec2(cs * w, sn * tall);
        if h.pointed {
            let t = bell((a - 1.05) / 0.42);
            p += vec2(0.075, 0.085) * t * k;
        }
        p
    };
    // rings from the hole over the rim to the back: (radius, height)
    let rings: Vec<(f32, f32)> = [(0.0, -0.004), (0.30, -0.003), (0.55, 0.002), (0.70, 0.008), (0.80, 0.0165), (0.90, 0.021), (1.0, 0.017), (1.0, 0.005), (0.72, -0.016)].into_iter().enumerate().filter(|(i, _)| !h.light || matches!(i, 0 | 2 | 5 | 7 | 8)).map(|r| r.1).collect();
    let n = if h.light { 12 } else { 28 };
    let (top, rim) = if h.light { (2, 3) } else { (5, 7) };
    let ids: Vec<Vec<u32>> = rings
        .iter()
        .map(|(r, c)| {
            (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * TAU;
                    let q = outline(a) * *r;
                    // the front edge lies on the head
                    let lift = c * k + 0.010 * (q.x / wide) + 0.006;
                    s.vert(Vert::new(mid + back * (q.x + wide * 0.55) + up * q.y + out * lift, head).line(0.75))
                })
                .collect()
        })
        .collect();
    // its own corner of the picture of the face
    let inner = |r: usize, i: usize| {
        let q = outline(i as f32 / n as f32 * TAU) * if r < rim { rings[r].0 } else { 1.0 };
        vec2(EAR.x + 0.055 * (q.x / wide / 1.3).clamp(-1.0, 1.0), EAR.y + 0.095 * (q.y / tall).clamp(-1.0, 1.0))
    };
    for r in 0..rings.len() - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            s.quad([ids[r + 1][i], ids[r + 1][j], ids[r][j], ids[r][i]], [inner(r + 1, i), inner(r + 1, j), inner(r, j), inner(r, i)], mat);
        }
    }
    let shown = s.normals();
    if shown[ids[top][0] as usize].dot(out) < 0.0 {
        s.flip();
    }
    // the middle is one point
    let c = ids[0][0];
    for f in &mut s.faces {
        f.v = f.v.map(|v| if ids[0].contains(&v) { c } else { v });
        if f.v[2] == f.v[3] || f.v[0] == f.v[1] {
            let mut u: Vec<u32> = f.v.to_vec();
            u.dedup();
            if u.first() == u.last() {
                u.pop();
            }
            if u.len() == 3 {
                f.v = [u[0], u[1], u[2], u[2]];
            }
        }
    }
    s.tidy();
    s
}
