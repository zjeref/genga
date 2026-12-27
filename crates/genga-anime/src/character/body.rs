//! The body as a set of formulas: where the joints are, how thick everything is, which bone holds
//! which place. Skin and clothes are both made from it, so that they fit and move together.

use super::{geo::*, spec::*};
use genga_core::*;
use std::f32::consts::{PI, TAU};

/// Names of the bones in a fixed order; hair, skirts and so on follow behind.
pub const BONES: &[&str] = &[
    "Hips", "Spine", "Chest", "UpperChest", "Neck", "Head", "LeftEye", "RightEye", "LeftUpperLeg", "RightUpperLeg", "LeftLowerLeg", "RightLowerLeg", "LeftFoot", "RightFoot", "LeftToes", "RightToes",
    "LeftShoulder", "RightShoulder", "LeftUpperArm", "RightUpperArm", "LeftLowerArm", "RightLowerArm", "LeftHand", "RightHand", "LeftUpperArmTwist", "RightUpperArmTwist", "LeftLowerArmTwist", "RightLowerArmTwist",
    "LeftThumbMetacarpal", "RightThumbMetacarpal", "LeftThumbProximal", "RightThumbProximal", "LeftThumbDistal", "RightThumbDistal",
    "LeftIndexProximal", "RightIndexProximal", "LeftIndexIntermediate", "RightIndexIntermediate", "LeftIndexDistal", "RightIndexDistal",
    "LeftMiddleProximal", "RightMiddleProximal", "LeftMiddleIntermediate", "RightMiddleIntermediate", "LeftMiddleDistal", "RightMiddleDistal",
    "LeftRingProximal", "RightRingProximal", "LeftRingIntermediate", "RightRingIntermediate", "LeftRingDistal", "RightRingDistal",
    "LeftLittleProximal", "RightLittleProximal", "LeftLittleIntermediate", "RightLittleIntermediate", "LeftLittleDistal", "RightLittleDistal",
    "LeftElbowTwist", "RightElbowTwist",
];
pub mod b {
    //! numbers of the left (or only) bones in `BONES`; the right one follows
    pub const HIPS: u16 = 0;
    pub const SPINE: u16 = 1;
    pub const CHEST: u16 = 2;
    pub const UPPER: u16 = 3;
    pub const NECK: u16 = 4;
    pub const HEAD: u16 = 5;
    pub const EYE: u16 = 6;
    pub const THIGH: u16 = 8;
    pub const SHIN: u16 = 10;
    pub const FOOT: u16 = 12;
    pub const TOES: u16 = 14;
    pub const SHOULDER: u16 = 16;
    pub const ARM: u16 = 18;
    pub const FOREARM: u16 = 20;
    pub const HAND: u16 = 22;
    pub const ARM_TWIST: u16 = 24;
    pub const FOREARM_TWIST: u16 = 26;
    pub const THUMB: u16 = 28;
    pub const FINGERS: u16 = 34;
    pub const ELBOW: u16 = 58;
}
/// The bone on the other side.
pub fn other(bone: u16) -> u16 {
    if (6..BONES.len() as u16).contains(&bone) { bone ^ 1 } else { bone }
}

/// Around the trunk; one ring for the skin and all that is worn on it.
pub const AROUND: usize = 56;
/// columns and rows of the hole for an arm
const HOLE: (usize, usize) = (8, 6);
/// vertices around an arm
pub const ARM_RING: usize = 2 * (HOLE.0 + HOLE.1);
/// rows of vertices under the crotch, without the ends
const CROTCH: usize = 5;
/// vertices around a leg
pub const LEG_RING: usize = AROUND / 2 + 1 + CROTCH;

pub struct Body {
    /// metres per unit of the proportion tables
    pub u: f32,
    pub height: f32,
    /// chin to crown, metres
    pub head: f32,
    /// the place of the head's own coordinates (chin, middle)
    pub chin: Vec3,
    pub male: f32,
    /// half-width, front, back, middle (y), roundness by height in metres
    torso: Table<5>,
    /// how thick limbs are compared to a grown-up
    pub fat: f32,
    /// arm: sideways and front-back half-width over 0 shoulder .. 1 elbow .. 2 wrist
    arm: Table<2>,
    /// leg: half-width, front, back over 0 hip .. 1 knee .. 2 ankle
    leg: Table<3>,
    // joints, left side
    pub hip: Vec3,
    pub knee: Vec3,
    pub ankle: Vec3,
    pub ball: Vec3,
    pub toe: Vec3,
    pub collar: Vec3,
    pub shoulder: Vec3,
    pub elbow: Vec3,
    pub wrist: Vec3,
    pub arm_turn: Quat,
    /// heights of the joints of the trunk: hips, spine, chest, upper chest, neck, head
    pub spine: [Vec3; 6],
    /// arm pit, top of the hole for the arm, split of the legs
    pub pit: f32,
    pub cap: f32,
    pub split: f32,
    pub hand: f32,
    pub foot: f32,
    /// plain round limbs
    pub noodle: bool,
}

/// Arms hang down by this much at rest (0 = T-pose).
pub const SLOPE: f32 = 40.0;

impl Body {
    pub fn new(p: &Person) -> Body {
        let m = p.male;
        let c = p.child;
        let cartoon = p.style == Style::Cartoon;
        let u = p.height * (1.0 - 1.0 / p.heads) / if cartoon { 0.867 } else { 0.850 }; // the chin sits this high: a short neck
        // short bodies get thicker limbs
        let fat = (6.8 / p.heads).powf(if p.style == Style::Chibi { 0.55 } else { 0.4 });
        let heavy = p.build;
        // long legs are the look of the genre; children have short ones
        let legs = if p.style == Style::SemiReal { 1.0 } else { lerp(1.035, 0.93, c) } * if p.style == Style::Chibi { 0.86 } else { 1.0 };
        let z = |v: f32| u * if v <= 0.528 { v * legs } else { lerp(0.528 * legs, 0.872, (v - 0.528) / (0.872 - 0.528)) };
        let mix = |f: f32, h: f32| lerp(f, h, m);
        // the line of the shoulders: broad and level on men, not on children
        let square = 0.9 * m * (1.0 - c) * if cartoon || p.style == Style::Chibi { 0.0 } else { 1.0 };
        // z, then for women and men: half-width, front, back; middle, roundness
        let rows: [(f32, [f32; 3], [f32; 3], f32, f32); 17] = [
            (0.455, [0.088, 0.050, 0.064], [0.082, 0.052, 0.062], 0.008, 2.2),
            (0.505, [0.0945, 0.058, 0.070], [0.085, 0.058, 0.066], 0.008, 2.25),
            (0.545, [0.0885, 0.058, 0.061], [0.083, 0.060, 0.060], 0.010, 2.3),
            (0.585, [0.0725, 0.053, 0.049], [0.077, 0.058, 0.053], 0.012, 2.3),
            (0.620, [0.0600, 0.049, 0.045], [0.0715, 0.056, 0.050], 0.013, 2.3),
            (0.655, [0.0595, 0.050, 0.045], [0.0705, 0.057, 0.050], 0.014, 2.3),
            (0.695, [0.0625, 0.057, 0.048], [0.0735, 0.062, 0.054], 0.013, 2.3),
            (0.728, [0.0650, 0.0630, 0.052], [0.0730, 0.066, 0.058], 0.012, 2.3),
            (0.752, [0.0650, 0.0605, 0.054], [0.0730, 0.065, 0.060], 0.012, 2.35),
            (0.778, [0.0630, 0.0500, 0.053], [0.0720, 0.057, 0.060], 0.012, 2.4),
            (0.798, [0.0600, 0.0410, 0.049], [0.0710, 0.048, 0.055], 0.012, 2.3),
            (0.812, [0.0530, 0.0350, 0.044], [0.0655, 0.043, 0.050], 0.012, 2.2),
            (0.825, [0.0405, 0.0305, 0.038], [0.0530, 0.038, 0.043], 0.012, 2.1),
            (0.838, [0.0300, 0.0275, 0.0325], [0.0395, 0.035, 0.037], 0.011, 2.0),
            (0.854, [0.0265, 0.0258, 0.0290], [0.0350, 0.032, 0.033], 0.009, 2.0),
            (0.876, [0.0252, 0.0248, 0.0270], [0.0335, 0.031, 0.031], 0.006, 2.0),
            (0.900, [0.0250, 0.0245, 0.0265], [0.0330, 0.030, 0.031], 0.004, 2.0),
        ];
        let torso = Table::new(
            rows.iter()
                .map(|(h, f, g, y, n)| {
                    let mut r: [f32; 3] = std::array::from_fn(|i| mix(f[i], g[i]));
                    // children: straight, no waist, no bust
                    let straight = [0.063, 0.053, 0.050];
                    let trunk = smoothstep(0.50, 0.56, *h) * (1.0 - smoothstep(0.77, 0.80, *h));
                    for i in 0..3 {
                        r[i] = lerp(r[i], straight[i], trunk * c);
                    }
                    let belly = bell((h - 0.625) / 0.075);
                    let below = 1.0 - smoothstep(0.79, 0.85, *h);
                    r[0] *= 1.0 + heavy * (0.10 + 0.20 * belly) * below;
                    r[1] *= 1.0 + heavy * (0.10 + 0.55 * belly) * below;
                    r[2] *= 1.0 + heavy * 0.14 * below;
                    let broad = p.muscle * bell((h - 0.76) / 0.05);
                    r[0] *= 1.0 + 0.06 * broad;
                    r[1] *= 1.0 + 0.10 * broad;
                    r[0] += square * Table::new(vec![(0.66, [0.0]), (0.71, [0.0035]), (0.752, [0.0080]), (0.785, [0.0125]), (0.800, [0.0165]), (0.812, [0.0165]), (0.825, [0.0075]), (0.838, [0.0025]), (0.85, [0.0])]).at(*h)[0];
                    r[0] -= square * 0.0035 * bell((h - 0.625) / 0.05);
                    let slim = lerp(1.0, fat, 0.45);
                    // the neck stays thin on big heads
                    let k = u * if *h > 0.832 { lerp(1.0, fat, 0.25) * if cartoon { 0.6 } else { 1.0 } } else { slim };
                    (z(*h), [r[0] * k, r[1] * k, r[2] * k, y * u, *n])
                })
                .collect(),
        );
        let limb = u * fat * (1.0 + 0.22 * heavy) * if cartoon { 0.74 } else { 1.0 };
        let strong = 1.0 + 0.22 * p.muscle;
        let a = |x: f32, f: [f32; 2], g: [f32; 2]| (x, [mix(f[0], g[0]) * limb * if x > 0.05 && x < 1.7 { strong } else { 1.0 }, mix(f[1], g[1]) * limb * if x > 0.05 && x < 1.7 { strong } else { 1.0 }]);
        let arm = Table::new(vec![
            a(0.0, [0.0200, 0.0236], [0.0226, 0.0272]), a(0.25, [0.0194, 0.0220], [0.0232, 0.0262]), a(0.6, [0.0180, 0.0192], [0.0214, 0.0230]), a(0.92, [0.0166, 0.0168], [0.0202, 0.0204]), a(1.08, [0.0168, 0.0166], [0.0206, 0.0202]),
            a(1.3, [0.0174, 0.0168], [0.0216, 0.0206]), a(1.65, [0.0148, 0.0142], [0.0188, 0.0180]), a(1.92, [0.0124, 0.0144], [0.0162, 0.0186]), a(2.0, [0.0122, 0.0148], [0.0158, 0.0192]),
        ]);
        // limbs like noodles are as thick at the elbow as at the wrist
        let arm = if cartoon { Table::new([0.0, 0.5, 1.0, 1.5, 2.0].map(|x| (x, [0.0172 * limb, 0.0185 * limb])).to_vec()) } else { arm };
        let l = |x: f32, f: [f32; 3], g: [f32; 3]| (x, std::array::from_fn(|i| mix(f[i], g[i]) * limb));
        let leg = Table::new(vec![
            l(0.0, [0.0475, 0.0515, 0.0590], [0.0475, 0.0520, 0.0570]), l(0.2, [0.0455, 0.0485, 0.0525], [0.0470, 0.0500, 0.0520]), l(0.6, [0.0385, 0.0405, 0.0405], [0.0430, 0.0440, 0.0440]), l(0.9, [0.0315, 0.0340, 0.0318], [0.0365, 0.0380, 0.0355]),
            l(1.0, [0.0305, 0.0330, 0.0305], [0.0355, 0.0370, 0.0340]), l(1.12, [0.0298, 0.0298, 0.0315], [0.0345, 0.0340, 0.0350]), l(1.35, [0.0305, 0.0265, 0.0380], [0.0355, 0.0310, 0.0420]), l(1.6, [0.0275, 0.0240, 0.0330], [0.0300, 0.0270, 0.0350]),
            l(1.88, [0.0190, 0.0190, 0.0215], [0.0215, 0.0215, 0.0240]), l(2.0, [0.0180, 0.0190, 0.0210], [0.0205, 0.0215, 0.0235]),
        ]);
        let head = p.height / p.heads;
        // the neck comes out of the back of the head
        let chin = vec3(0.0, z(0.872) * 0.0 + 0.002 * u, p.height - head);
        let wide = mix(0.0720, 0.0825) * lerp(1.0, 0.93, c) * (1.0 + 0.07 * heavy.max(0.0) + 0.04 * p.muscle) + 0.0120 * square;
        let shoulder = vec3(wide * u * lerp(1.0, fat, 0.4), 0.012 * u, z(0.780 + 0.002 * square));
        let turn = Quat::from_rotation_y(SLOPE.to_radians());
        let reach = if p.style == Style::Chibi { 0.86 } else { 1.0 };
        let along = |x: f32, y: f32| shoulder + turn * (vec3(x * reach, y, 0.0) * u);
        let stand = lerp(0.052, 0.046, m) * u * lerp(1.0, fat, 0.4) * (1.0 + 0.1 * heavy);
        let foot = u * lerp(1.0, fat, 0.7) * mix(0.90, 1.0);
        let ankle_z = 0.046 * u * lerp(1.0, fat, 0.4);
        let hip = vec3(stand, 0.008 * u, z(0.522));
        let ankle = vec3(stand * 0.96, 0.016 * u, ankle_z);
        let knee = vec3(stand * 0.97, 0.000 * u, lerp(ankle_z, hip.z, 0.505));
        let y = |h: f32, y: f32| vec3(0.0, y * u, z(h));
        let neck_z = z(0.838);
        Body {
            u, height: p.height, head, chin, male: m, torso, fat, arm, leg, hip, knee, ankle,
            ball: vec3(stand, 0.016 * u - 0.081 * foot, 0.012 * foot),
            toe: vec3(stand * 1.02, 0.016 * u - 0.117 * foot, 0.012 * foot),
            collar: vec3(0.014 * u, 0.006 * u, z(0.798)),
            shoulder,
            elbow: along(0.158, 0.004),
            wrist: along(0.298, 0.0),
            arm_turn: turn,
            spine: [y(0.548, 0.012), y(0.605, 0.014), y(0.675, 0.016), y(0.736, 0.016), vec3(0.0, 0.014 * u, neck_z), vec3(0.0, 0.0, 0.0)],
            pit: z(0.752), cap: z(0.798), split: z(0.470),
            hand: u * lerp(1.0, fat, 0.75) * mix(1.0, 1.12),
            foot,
            noodle: cartoon,
        }
        .finish()
    }
    fn finish(mut self) -> Body {
        // the head turns where the skull sits on the spine
        self.spine[5] = self.chin + vec3(0.0, 0.055, 0.14) * self.head;
        self
    }

    pub fn skin_trunk(&self, z: f32) -> Skin {
        let s = &self.spine;
        let i = s.iter().rposition(|j| z >= j.z).unwrap_or(0);
        let f = if i + 1 < s.len() { (z - s[i].z) / (s[i + 1].z - s[i].z) } else { 0.5 };
        let at = if z < s[0].z { 0.0 } else { i as f32 + f };
        Skin::along(&[b::HIPS, b::SPINE, b::CHEST, b::UPPER, b::NECK, b::HEAD], at, 0.46)
    }
    /// Which bones hold a place of the trunk or a limb's root; `side` of the arm and leg: + = left.
    pub fn skin_at(&self, p: Vec3) -> Skin {
        let mut s = self.skin_trunk(p.z);
        let left = p.x >= 0.0;
        let q = vec3(p.x.abs(), p.y, p.z);
        let k = !left as u16;
        // legs, along a line that rises to the outside like the groin
        let d = (self.hip.z - q.z + 0.35 * (q.x - self.hip.x)) / (0.046 * self.u * self.fat);
        let leg = smoothstep(-0.75, 1.0, d);
        if leg > 0.0 {
            let mid = smoothstep(-0.012, 0.012, p.x / self.u);
            let both = Skin::one(b::THIGH + 1).mix(Skin::one(b::THIGH), mid);
            s = s.mix(both, leg);
        }
        // the collar bone, then the arm
        let up = smoothstep(self.pit - 0.045 * self.u, self.pit + 0.02 * self.u, q.z);
        if up > 0.0 {
            let blade = smoothstep(0.02 * self.u, self.shoulder.x * 0.95, q.x) * up;
            s = s.mix(Skin::one(b::SHOULDER + k), blade * 0.85);
            let r = 0.034 * self.u * self.fat;
            let a = (q - self.shoulder).dot((self.elbow - self.shoulder).normalize()) / r;
            s = s.mix(Skin::one(b::ARM_TWIST + k), smoothstep(-1.15, 1.25, a) * up);
        }
        // the side of the chest comes along a little, so that a raised arm does not pinch it
        let flank = bell((q.z - self.pit + 0.012 * self.u) / (0.075 * self.u)) * smoothstep(0.55, 0.95, q.x / self.torso_row(q.z)[0].max(1e-4)) * (1.0 - up * 0.6);
        s = s.mix(Skin::one(b::ARM_TWIST + k), 0.30 * flank);
        s
    }
    /// 0 shoulder, 1 elbow, 2 wrist
    pub fn skin_arm(&self, t: f32) -> Skin {
        // the helper at the shoulder does half of what the arm does
        let upper = Skin::one(b::ARM_TWIST).mix(Skin::one(b::ARM), smoothstep(0.06, 0.42, t));
        // the forearm turns along its length, not at the elbow
        let lower = Skin::one(b::ELBOW).mix(Skin::one(b::FOREARM), ((t - 1.0) / 0.85).clamp(0.0, 1.0)).mix(Skin::one(b::FOREARM_TWIST), smoothstep(1.3, 1.95, t));
        upper.mix(lower, smoothstep(0.84, 1.16, t)).mix(Skin::one(b::HAND), smoothstep(1.93, 2.06, t))
    }
    pub fn skin_leg(&self, t: f32) -> Skin {
        Skin::one(b::THIGH).mix(Skin::one(b::SHIN), smoothstep(0.86, 1.14, t)).mix(Skin::one(b::FOOT), smoothstep(1.9, 2.06, t))
    }

    /// A place around the trunk. `a`: 0 = front, PI/2 = left side; `out`: metres away from the skin.
    pub fn torso(&self, a: f32, z: f32, out: f32) -> Vec3 {
        let [w, f, bk, y, n] = self.torso.at(z);
        let (s, c) = a.sin_cos();
        let d = if c > 0.0 { f } else { bk } + out;
        vec3((w + out) * spow(s, 2.0 / n), y - d * spow(c, 2.0 / n), z)
    }
    /// half-width, front, back, middle, roundness
    pub fn torso_row(&self, z: f32) -> [f32; 5] {
        self.torso.at(z)
    }
    pub fn arm_center(&self, t: f32) -> Vec3 {
        // a soft elbow
        let (a, e, w) = (self.shoulder, self.elbow, self.wrist);
        if t < 1.0 { a.lerp(e, t) } else { e + (w - e) * (t - 1.0) }
    }
    pub fn arm_radius(&self, t: f32) -> [f32; 2] {
        self.arm.at(t)
    }
    /// Around the left arm. `a`: 0 = top (back of the hand), PI/2 = front.
    pub fn arm(&self, a: f32, t: f32, out: f32) -> Vec3 {
        let [h, d] = self.arm.at(t);
        let (s, c) = a.sin_cos();
        self.arm_center(t) + self.arm_turn * vec3(0.0, -s * (d + out), c * (h + out))
    }
    pub fn leg_center(&self, t: f32) -> Vec3 {
        if t < 1.0 { self.hip.lerp(self.knee, t) } else { self.knee + (self.ankle - self.knee) * (t - 1.0) }
    }
    pub fn leg_radius(&self, t: f32) -> [f32; 3] {
        self.leg.at(t)
    }
    /// Around the left leg. `a`: 0 = front, PI/2 = outside.
    pub fn leg(&self, a: f32, t: f32, out: f32) -> Vec3 {
        let [w, f, bk] = self.leg.at(t);
        let (s, c) = a.sin_cos();
        self.leg_center(t) + vec3(s * (w + out), -c * (if c > 0.0 { f } else { bk } + out), 0.0)
    }
    /// Height on a leg -> 0 hip .. 1 knee .. 2 ankle
    pub fn leg_at(&self, z: f32) -> f32 {
        if z > self.knee.z { (self.hip.z - z) / (self.hip.z - self.knee.z) } else { 1.0 + (self.knee.z - z) / (self.knee.z - self.ankle.z) }
    }

    pub fn skeleton(&self) -> Armature {
        let mut a = Armature::default();
        let (front, back, down) = (Vec3::NEG_Y, Vec3::Y, Vec3::NEG_Z);
        let mut bone = |name: &str, parent: &str, head: Vec3, tail: Vec3, z: Vec3| {
            let mut b = Bone { parent: (!parent.is_empty()).then(|| parent.into()), head, tail, ..Default::default() };
            b.roll = b.roll_for_z(z);
            b.use_connect = a.bones.get(parent).is_some_and(|p| p.tail.abs_diff_eq(b.head, 1e-5));
            a.bones.insert(name.into(), b);
        };
        let s = &self.spine;
        for i in 0..5 {
            bone(BONES[i], if i > 0 { BONES[i - 1] } else { "" }, s[i], s[i + 1], front);
        }
        bone("Head", "Neck", s[5], vec3(0.0, s[5].y, self.height), front);
        let turn = self.arm_turn;
        let palm = turn * down;
        let m = vec3(-1.0, 1.0, 1.0);
        for (side, k) in [("Left", Vec3::ONE), ("Right", m)] {
            let n = |b: &str| format!("{side}{b}");
            let mut pair = |name: &str, parent: String, h: Vec3, t: Vec3, z: Vec3| bone(&n(name), &parent, h * k, t * k, z * k);
            pair("UpperLeg", "Hips".into(), self.hip, self.knee, back);
            pair("LowerLeg", n("UpperLeg"), self.knee, self.ankle, back);
            pair("Foot", n("LowerLeg"), self.ankle, self.ball, down);
            pair("Toes", n("Foot"), self.ball, self.toe, down);
            pair("Shoulder", "UpperChest".into(), self.collar, self.shoulder, front);
            pair("UpperArm", n("Shoulder"), self.shoulder, self.elbow, front);
            pair("UpperArmTwist", n("Shoulder"), self.shoulder, self.shoulder.lerp(self.elbow, 0.5), front);
            pair("LowerArm", n("UpperArm"), self.elbow, self.wrist, front);
            pair("ElbowTwist", n("UpperArm"), self.elbow, self.wrist, front);
            pair("LowerArmTwist", n("LowerArm"), self.elbow.lerp(self.wrist, 0.5), self.wrist, front);
            pair("Hand", n("LowerArm"), self.wrist, self.wrist + turn * (Vec3::X * 0.056 * self.hand), palm);
            let t = self.thumb();
            for (i, part) in ["Metacarpal", "Proximal", "Distal"].iter().enumerate() {
                pair(&format!("Thumb{part}"), if i == 0 { n("Hand") } else { n(["ThumbMetacarpal", "ThumbProximal"][i - 1]) }, t[i], t[i + 1], turn * vec3(0.35, 0.75, -0.6));
            }
            for (f, name) in ["Index", "Middle", "Ring", "Little"].iter().enumerate() {
                let j = self.finger(f);
                for (i, part) in ["Proximal", "Intermediate", "Distal"].iter().enumerate() {
                    pair(&format!("{name}{part}"), if i == 0 { n("Hand") } else { n(&format!("{name}{}", ["Proximal", "Intermediate"][i - 1])) }, j[i], j[i + 1], palm);
                }
            }
        }
        // in the order of `BONES`, so that numbers fit; eyes come from the face
        let mut sorted = Armature::default();
        for n in BONES {
            sorted.bones.insert(n.to_string(), a.bones.get(*n).cloned().unwrap_or(Bone { parent: Some("Head".into()), head: s[5], tail: s[5] - Vec3::Y * 0.02, ..Default::default() }));
        }
        let role = |b: &str| b[..1].to_lowercase() + &b[1..];
        sorted.humanoid = HUMAN_BONES.iter().filter_map(|h| BONES.iter().find(|b| role(b) == *h).map(|b| (h.to_string(), b.to_string()))).collect();
        sorted
    }

    /// From the arm's own axes at the wrist (x along the arm, -y to the thumb, z back of the hand),
    /// in units of a grown-up hand, to the body.
    pub fn in_hand(&self, p: Vec3) -> Vec3 {
        self.wrist + self.arm_turn * (p * self.hand)
    }
    fn thumb(&self) -> [Vec3; 4] {
        [vec3(0.010, -0.010, -0.004), vec3(0.029, -0.0235, -0.009), vec3(0.045, -0.0315, -0.0125), vec3(0.0595, -0.0365, -0.0145)].map(|p| self.in_hand(p))
    }
    /// Middle of the knuckle, two joints and the tip of a finger: 0 index .. 3 little.
    fn finger(&self, f: usize) -> [Vec3; 4] {
        let (y, x, len) = FINGER[f];
        let mut at = x;
        let mut out = [Vec3::ZERO; 4];
        for i in 0..4 {
            out[i] = self.in_hand(vec3(at, y + (at - x) * SPREAD[f], 0.0));
            if i < 3 {
                at += len[i];
            }
        }
        out
    }
}
/// sideways place, knuckle, lengths
const FINGER: [(f32, f32, [f32; 3]); 4] = [
    (-0.0158, 0.0545, [0.0250, 0.0160, 0.0140]), (-0.0053, 0.0565, [0.0280, 0.0180, 0.0145]), (0.0053, 0.0550, [0.0262, 0.0170, 0.0140]), (0.0150, 0.0500, [0.0202, 0.0125, 0.0122]),
];
const SPREAD: [f32; 4] = [-0.09, -0.02, 0.05, 0.13];

/// Which part of a body or a garment a vertex belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// angle, height in metres
    Trunk,
    /// angle, 0..2
    Arm,
    /// angle, 0..2
    Leg,
    Hand,
    Foot,
}
/// How a garment (or the skin itself) runs over the body.
pub struct Fit<'a> {
    pub mat: u16,
    /// lower and upper end on the trunk, by angle
    pub bottom: f32,
    pub top: f32,
    /// arms down to here, 0 = without; 2 = wrist
    pub sleeves: f32,
    /// legs down to here; `None` = open at the bottom
    pub legs: Option<f32>,
    /// distance from the skin by part, angle and place
    pub out: &'a dyn Fn(Part, f32, f32) -> f32,
    /// rows per part
    pub rows: [usize; 3],
    /// open at the front: half of the gap as an angle, by height. 0 = the edges meet
    pub open: Option<&'a dyn Fn(f32) -> f32>,
}
/// The rings where a garment ends, to go on from there.
#[derive(Default, Debug)]
pub struct Ends {
    pub top: Vec<u32>,
    pub bottom: Vec<u32>,
    pub arms: [Vec<u32>; 2],
    pub legs: [Vec<u32>; 2],
    /// edges of the opening, left and right, from below
    pub front: [Vec<u32>; 2],
    /// (part, angle, place) per vertex
    pub at: Vec<(Part, f32, f32)>,
}

impl Body {
    /// Trunk with holes for the arms, sleeves and legs as one surface of quads.
    pub fn cover(&self, s: &mut Shape, fit: &Fit) -> Ends {
        let mut e = Ends::default();
        let first = s.verts.len();
        let angle = |c: usize| c as f32 / AROUND as f32 * TAU;
        let has_legs = fit.legs.is_some();
        let low = if has_legs { self.split } else { fit.bottom };
        // rows: the hole for the arm keeps its own six
        let mut zs: Vec<f32> = vec![];
        let (pit, cap) = (self.pit, self.cap);
        let span = |a: f32, b: f32, n: usize, zs: &mut Vec<f32>| (0..n).for_each(|i| zs.push(lerp(a, b, i as f32 / n as f32)));
        let whole = fit.top > cap + 0.004 * self.u && low < pit;
        let mut hole = 0;
        if whole {
            span(low, pit, fit.rows[0], &mut zs);
            hole = zs.len();
            span(pit, cap, HOLE.1, &mut zs);
            let n = (((fit.top - cap) / (0.0075 * self.u)).round() as usize).clamp(2, 12);
            span(cap, fit.top, n, &mut zs);
            zs.push(fit.top);
        } else {
            span(low, fit.top, fit.rows[0], &mut zs);
            zs.push(fit.top);
        }
        let mut ids: Vec<Vec<u32>> = vec![];
        for z in &zs {
            ids.push(
                (0..AROUND)
                    .map(|c| {
                        let mut a = angle(c);
                        let k = c.min(AROUND - c);
                        let reach = AROUND / 4 - HOLE.0 / 2;
                        if let Some(open) = fit.open.filter(|_| k <= reach) {
                            let e = open(*z);
                            let w = lerp(e, angle(reach), k.saturating_sub(1) as f32 / (reach - 1) as f32);
                            a = if c <= AROUND / 2 { w } else { -w };
                        }
                        let p = self.torso(a, *z, (fit.out)(Part::Trunk, a, *z));
                        e.at.push((Part::Trunk, a, *z));
                        s.vert(Vert::new(p, self.skin_at(p)))
                    })
                    .collect(),
            );
        }
        let quarter = AROUND / 4;
        let edge = quarter - HOLE.0 / 2;
        let uv = |c: usize, r: usize| vec2(c as f32 / AROUND as f32, (zs[r] - zs[0]) / (self.u * 0.62));
        for r in 0..zs.len() - 1 {
            for c in 0..AROUND {
                let mirror = AROUND - 1 - c;
                let k = c.min(mirror);
                if fit.open.is_some() && k == 0 {
                    continue;
                }
                if whole && r >= hole && r < hole + HOLE.1 && k >= edge && k < edge + HOLE.0 {
                    continue;
                }
                let d = (c + 1) % AROUND;
                s.quad([ids[r][c], ids[r][d], ids[r + 1][d], ids[r + 1][c]], [uv(c, r), uv(c + 1, r), uv(c + 1, r + 1), uv(c, r + 1)], fit.mat);
            }
        }
        e.top = ids.last().unwrap().clone();
        e.bottom = ids[0].clone();
        if fit.open.is_some() {
            e.front = [ids.iter().map(|r| r[1]).collect(), ids.iter().map(|r| r[AROUND - 1]).collect()];
            // open rings start at the left edge
            e.top.remove(0);
            e.bottom.remove(0);
        }
        if whole {
            for side in 0..2 {
                // from the top to the front, down, to the back, up
                let col = |c: usize| if side == 0 { c } else { (AROUND - c) % AROUND };
                let (t, m) = (hole + HOLE.1, quarter);
                let mut ring = vec![];
                (0..HOLE.0 / 2).for_each(|i| ring.push(ids[t][col(m - i)]));
                (0..HOLE.1).for_each(|i| ring.push(ids[t - i][col(edge)]));
                (0..HOLE.0).for_each(|i| ring.push(ids[hole][col(edge + i)]));
                (0..HOLE.1).for_each(|i| ring.push(ids[hole + i][col(edge + HOLE.0)]));
                (0..HOLE.0 / 2).for_each(|i| ring.push(ids[t][col(edge + HOLE.0 - i)]));
                e.arms[side] = if fit.sleeves > 0.0 { self.sleeve(s, fit, &mut e.at, &ring, side == 1) } else { ring };
            }
        }
        if let Some(end) = fit.legs {
            // under the crotch from front to back
            let (f, k) = (s.verts[ids[0][0] as usize].p, s.verts[ids[0][AROUND / 2] as usize].p);
            let drop = 0.012 * self.u * self.fat;
            let under: Vec<u32> = (1..=CROTCH)
                .map(|i| {
                    let t = i as f32 / (CROTCH + 1) as f32;
                    let p = f.lerp(k, t) - Vec3::Z * drop * (PI * t).sin().powf(0.6);
                    e.at.push((Part::Trunk, 0.0, p.z));
                    s.vert(Vert::new(p, self.skin_at(p)).line(0.0))
                })
                .collect();
            for side in 0..2 {
                // from the front middle over the outside to the back middle, back under the crotch
                let mut ring: Vec<u32> = (0..=AROUND / 2).map(|c| ids[0][if side == 0 { c } else { (AROUND - c) % AROUND }]).collect();
                ring.extend(under.iter().rev());
                e.legs[side] = self.trouser(s, fit, &mut e.at, &ring, side == 1, end);
            }
        }
        debug_assert_eq!(e.at.len(), s.verts.len() - first);
        e
    }

    fn sleeve(&self, s: &mut Shape, fit: &Fit, at: &mut Vec<(Part, f32, f32)>, hole: &[u32], right: bool) -> Vec<u32> {
        let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        let axis = (self.elbow - self.shoulder).normalize();
        let n = hole.len();
        let from: Vec<Vec3> = hole.iter().map(|i| s.verts[*i as usize].p * m).collect();
        // where each vertex of the hole sits around the arm
        let back = self.arm_turn.inverse();
        let turn: Vec<f32> = from.iter().enumerate().map(|(i, p)| { let q = back * (*p - self.shoulder); let even = i as f32 / n as f32 * TAU; even + wrap((-q.y).atan2(q.z) - even) }).collect();
        // no strokes in the arm pit, where cloth of trunk and sleeve meet
        hole.iter().zip(&turn).filter(|(_, a)| a.cos() < 0.35).for_each(|(i, _)| s.verts[*i as usize].look[0] = 0.0);
        let len = [(self.elbow - self.shoulder).length(), (self.wrist - self.elbow).length()];
        // the first ring that is a real arm, then even steps, closer at the elbow
        let start = 0.034 * self.u * self.fat / len[0];
        let end = fit.sleeves.max(start * 1.6);
        let mut ts = vec![0.0; 0];
        let blend = 4;
        for i in 1..=blend {
            ts.push(start * i as f32 / blend as f32);
        }
        let k = fit.rows[1].max(3);
        for i in 1..=k {
            let t = lerp(start, end, i as f32 / k as f32);
            ts.push(t);
        }
        let mut ids = vec![hole.to_vec()];
        for (r, t) in ts.iter().enumerate() {
            let g = smoothstep(0.0, start * 3.5, *t);
            let row = (0..n)
                .map(|i| {
                    let even = i as f32 / n as f32 * TAU;
                    let a = lerp(turn[i], even, g);
                    let mut p = self.arm(a, *t, (fit.out)(Part::Arm, a, *t));
                    if r + 1 < blend {
                        // leave the trunk along the arm and arrive on it
                        let f = (r + 1) as f32 / blend as f32;
                        let to = self.arm(lerp(turn[i], even, smoothstep(0.0, start * 3.5, start)), start, (fit.out)(Part::Arm, a, start));
                        let h = (to - from[i]).length();
                        let (f2, f3) = (f * f, f * f * f);
                        let leave = (axis * 0.75 + (to - from[i]).normalize_or(axis) * 0.45) * h;
                        p = from[i] * (2.0 * f3 - 3.0 * f2 + 1.0) + leave * (f3 - 2.0 * f2 + f) + to * (3.0 * f2 - 2.0 * f3) + axis * h * (f3 - f2);
                    }
                    let near = self.skin_at(p);
                    let own = self.skin_arm(*t);
                    let mut skin = near.mix(own, smoothstep(0.12, 0.34, *t));
                    if right {
                        skin = Skin(skin.0.map(|(b, w)| (other(b), w)));
                    }
                    at.push((Part::Arm, a, *t));
                    // no lines in the folds of the arm pit
                    let low = smoothstep(0.35, -0.25, a.cos());
                    s.vert(Vert::new(p * m, skin).line(1.0 - low * smoothstep(start * 1.9, start * 0.7, *t)))
                })
                .collect();
            ids.push(row);
        }
        // rows run away from the body, columns to the front: outside on the left arm
        let start = s.faces.len();
        s.net(&ids, true, fit.mat, |u, v| vec2(u * 0.5, v * end * 0.5));
        if right {
            flip_from(s, start);
        }
        ids.pop().unwrap()
    }

    fn trouser(&self, s: &mut Shape, fit: &Fit, at: &mut Vec<(Part, f32, f32)>, hole: &[u32], right: bool, end: f32) -> Vec<u32> {
        let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        let n = hole.len();
        let from: Vec<Vec3> = hole.iter().map(|i| s.verts[*i as usize].p * m).collect();
        let t0 = self.leg_at(self.split);
        let mid = self.leg_center(t0);
        let turn: Vec<f32> = from.iter().enumerate().map(|(i, p)| { let even = i as f32 / n as f32 * TAU; even + wrap((p.x - mid.x).atan2(mid.y - p.y) - even) }).collect();
        let free = t0 + 0.24;
        let k = fit.rows[2].max(4);
        let mut ids = vec![hole.to_vec()];
        for r in 1..=k {
            let t = lerp(t0, end, r as f32 / k as f32);
            let g = smoothstep(t0, free, t);
            let row = (0..n)
                .map(|i| {
                    let even = i as f32 / n as f32 * TAU;
                    let a = lerp(turn[i], even, g);
                    let mut p = self.leg(a, t, (fit.out)(Part::Leg, a, t));
                    // legs keep a gap to each other
                    let gap = 0.0016 * self.u;
                    if p.x < gap {
                        p.x = gap;
                    }
                    if g < 1.0 {
                        let mut q = from[i];
                        q.z = p.z + (from[i].z - self.split) * (1.0 - g);
                        p = q.lerp(p, g);
                    }
                    let near = self.skin_at(p);
                    let own = self.skin_leg(t);
                    let mut skin = near.mix(own, smoothstep(0.3, 0.5, t));
                    if right {
                        skin = Skin(skin.0.map(|(b, w)| (other(b), w)));
                    }
                    at.push((Part::Leg, a, t));
                    // no lines in the crotch
                    let line = if i > AROUND / 2 || i == 0 { smoothstep(0.05, 0.8, g) } else { 1.0 };
                    s.vert(Vert::new(p * m, skin).line(line))
                })
                .collect();
            ids.push(row);
        }
        let first = s.faces.len();
        s.net(&ids, true, fit.mat, |u, v| vec2(u * 0.6 + 0.2, -v * (end - t0) * 0.6));
        // rows run down here
        if !right {
            flip_from(s, first);
        }
        ids.pop().unwrap()
    }

    /// A hand on the ring at the end of an arm (`ARM_RING` vertices).
    pub fn hand(&self, s: &mut Shape, ring: &[u32], right: bool, mat: u16, swell: f32) {
        let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        let (first, start) = (s.faces.len(), s.verts.len());
        let side = |sk: Skin| if right { Skin(sk.0.map(|(b, w)| (other(b), w))) } else { sk };
        let put = |s: &mut Shape, (p, n): (Vec3, Vec3), sk: Skin| s.vert(Vert { n: (self.arm_turn * n).normalize() * m, ..Vert::new(self.in_hand(p) * m, side(sk)) });
        let hand = Skin::one(b::HAND);
        // around the palm: 6 pieces of the back to the thumb side, 2 along the side, 12 below, 2, 6
        let shape = |i: usize, x: f32| -> (Vec3, Vec3) {
            // half-width to the thumb and to the little finger, thickness above and below
            let t = (x / 0.0555).clamp(0.0, 1.0);
            let (wt, wl) = (lerp(0.0148, 0.0212, smoothstep(0.0, 0.7, t)), lerp(0.0148, 0.0203, smoothstep(0.0, 0.8, t)));
            let thick = lerp(0.0112, 0.0070, smoothstep(0.0, 1.0, t)) + swell;
            let (wt, wl) = (wt + swell, wl + swell);
            // even around at the wrist, in finger order at the knuckles
            let k = i as f32 / ARM_RING as f32 * TAU;
            let round = vec3(x, -k.sin() * if k < PI { wt } else { wl }, k.cos() * thick * 1.05);
            let q = |j: f32| lerp(-wt, wl, j / 12.0); // from the thumb side to the little finger
            let flat = match i {
                0..=6 => vec3(x, q(6.0 - i as f32), thick),
                7 => vec3(x, -wt - 0.0022, 0.0),
                8..=20 => vec3(x, q(i as f32 - 8.0), -thick),
                21 => vec3(x, wl + 0.0022, 0.0),
                _ => vec3(x, q(34.0 - i as f32), thick),
            };
            let g = smoothstep(0.05, 0.75, t);
            // the edges of the hand are round
            let mut p = round.lerp(flat * vec3(1.0, 1.0, 1.0 - 0.36 * (flat.y / if flat.y < 0.0 { wt } else { wl }).powi(4).min(1.0)), g);
            // light falls on one simple round form: no crumbs of shadow at the knuckles
            let over = flat.y / if flat.y < 0.0 { wt } else { wl };
            let n = vec3(0.0, -k.sin(), k.cos()).lerp(match i { 7 => Vec3::NEG_Y, 21 => Vec3::Y, _ => vec3(0.0, over * lerp(0.35, 1.0, over * over), flat.z.signum()) }.normalize(), g);
            // the back is a little arched, the ball of the thumb is full
            let across = (p.y / 0.021).clamp(-1.0, 1.0);
            p.z -= 0.0022 * across * across * t * p.z.signum().max(0.0);
            if p.z < 0.0 {
                p.z -= 0.0040 * bell((x - 0.020) / 0.013) * bell((p.y + 0.012) / 0.009) + 0.0020 * bell((x - 0.028) / 0.018) * bell((p.y - 0.013) / 0.008);
            }
            (p, n)
        };
        let xs = [0.007, 0.0145, 0.022, 0.030, 0.038, 0.0460];
        let mut rows = vec![ring.to_vec()];
        for (r, x) in xs.into_iter().enumerate() {
            // the skin beside the thumb goes a little with it: a web when it is spread
            let web = |i: usize| [0.0, 0.0, 0.22, 0.42, 0.34, 0.14][r] * match i { 7 => 1.0, 6 | 8 => 0.62, 5 | 9 => 0.25, _ => 0.0 };
            rows.push((0..ARM_RING).map(|i| put(s, shape(i, x), hand.mix(Skin::one(b::THUMB), web(i)))).collect());
        }
        // knuckles: each finger starts at its own place
        let knuckle: Vec<u32> = (0..ARM_RING)
            .map(|i| {
                let j = match i { 0..=6 => 6.0 - i as f32, 7 => 0.0, 8..=20 => i as f32 - 8.0, 21 => 12.0, _ => 34.0 - i as f32 };
                let f = (j / 3.0 - 0.5).clamp(0.0, 3.0);
                let (lo, hi) = (f.floor() as usize, (f.ceil() as usize).min(3));
                let x = lerp(FINGER[lo].1, FINGER[hi].1, f.fract()) - if i > 7 && i < 21 { 0.0015 } else { 0.0 };
                let v = put(s, shape(i, x - 0.001), hand);
                // the seam of the fingers is not drawn, only the edge of the hand
                s.verts[v as usize].look[0] = if i == 7 || i == 21 { 1.0 } else { 0.0 };
                v
            })
            .collect();
        rows.push(knuckle.clone());
        // the thumb leaves between these rows, on the thumb side
        let (r0, r1) = (1, 4);
        for r in 0..rows.len() - 1 {
            for c in 0..ARM_RING {
                if (r0..r1).contains(&r) && (6..8).contains(&c) {
                    continue;
                }
                let d = (c + 1) % ARM_RING;
                s.quad([rows[r][c], rows[r][d], rows[r + 1][d], rows[r + 1][c]], [vec2(0.5, 0.5); 4], mat);
            }
        }
        // seen from outside: up the back edge, over the far row, down the palm edge, along the near row
        let mut hole: Vec<u32> = vec![];
        (r0..r1).for_each(|r| hole.push(rows[r][6]));
        hole.push(rows[r1][6]);
        hole.push(rows[r1][7]);
        (r0 + 1..=r1).rev().for_each(|r| hole.push(rows[r][8]));
        hole.push(rows[r0][8]);
        hole.push(rows[r0][7]);
        hole.dedup();
        let t = self.thumb();
        self.digit(s, &hole, &t, [0.0098, 0.0088, 0.0080, 0.0060], swell, right, mat, [b::HAND, b::THUMB, b::THUMB + 2, b::THUMB + 4], self.arm_turn * vec3(0.55, -0.30, 0.75));
        // fingers with a web between them
        let mut web = vec![];
        for f in 0..3 {
            let top = knuckle[top_of(3 * (f + 1))];
            let low = knuckle[8 + 3 * (f + 1)];
            let p = (s.verts[top as usize].p + s.verts[low as usize].p) * 0.5 + (self.arm_turn * vec3(0.0015 * self.hand, 0.0, 0.0)) * m;
            web.push(s.vert(Vert { n: (self.arm_turn * Vec3::X) * m, ..Vert::new(p, side(hand)).line(0.0) }));
        }
        for f in 0..4 {
            // top edge from the little finger side to the thumb side, side, bottom, side
            let j0 = 3 * f;
            let mut hole: Vec<u32> = vec![];
            (0..=3).rev().for_each(|k| hole.push(knuckle[top_of(j0 + k)]));
            hole.push(if f == 0 { knuckle[7] } else { web[f - 1] });
            (0..=3).for_each(|k| hole.push(knuckle[8 + j0 + k]));
            hole.push(if f == 3 { knuckle[21] } else { web[f] });
            let r = [[0.0063, 0.0059, 0.0052, 0.0043], [0.0065, 0.0060, 0.0053, 0.0044], [0.0062, 0.0058, 0.0052, 0.0043], [0.0055, 0.0051, 0.0046, 0.0038]][f];
            let bones = b::FINGERS + 6 * f as u16;
            self.digit(s, &hole, &self.finger(f), r, swell, right, mat, [b::HAND, bones, bones + 2, bones + 4], self.arm_turn * Vec3::Z);
        }
        if right {
            flip_from(s, first);
        }
        // half way to the true surface, so that no edge of the hand is lit from behind
        let hand = Shape { verts: s.verts[start..].to_vec(), faces: s.faces[first..].iter().filter(|f| f.v.iter().all(|v| *v as usize >= start)).map(|f| super::geo::Face { v: f.v.map(|v| v - start as u32), ..*f }).collect() };
        for (v, n) in s.verts[start..].iter_mut().zip(hand.normals()) {
            v.n = v.n.lerp(n, 0.5 * v.look[0]).normalize_or(v.n);
        }
    }

    /// A finger on a loop of ten vertices: `at` are its joints, `up` its back.
    #[allow(clippy::too_many_arguments)]
    fn digit(&self, s: &mut Shape, hole: &[u32], at: &[Vec3; 4], r: [f32; 4], swell: f32, right: bool, mat: u16, bones: [u16; 4], up: Vec3) {
        let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        let n = hole.len();
        let k = self.hand * if self.noodle { 1.35 } else { 1.0 };
        let axis = |t: f32| {
            let i = (t.floor() as usize).min(2);
            (at[i + 1] - at[i]).normalize()
        };
        let place = |t: f32| {
            let i = (t.floor() as usize).min(2);
            at[i].lerp(at[i + 1], t - i as f32)
        };
        let dir = axis(0.0);
        let y = (up - dir * up.dot(dir)).normalize();
        let x = dir.cross(y);
        // place of each vertex of the loop around the finger
        let turn: Vec<f32> = hole.iter().map(|i| { let q = s.verts[*i as usize].p * m - at[0]; q.dot(x).atan2(q.dot(y)) }).collect();
        // rings run the same way round as the loop, evenly
        let base = turn[0];
        let step = {
            let sum: f32 = (0..n).map(|i| wrap(turn[(i + 1) % n] - turn[i])).sum();
            sum.signum() * TAU / n as f32
        };
        let shift = (0..n).map(|i| wrap(turn[i] - base - step * i as f32)).sum::<f32>() / n as f32;
        // no fold and no line where it grows out of the hand
        hole.iter().for_each(|i| s.verts[*i as usize].look[0] *= 0.3);
        let root: Vec<Vec3> = hole.iter().map(|i| s.verts[*i as usize].p * m).collect();
        let own: Vec<Vec3> = hole.iter().map(|i| s.verts[*i as usize].n * m).collect();
        // twice as many vertices from the first ring on: round also right in front of the lens
        let mut ids: Vec<Vec<u32>> = vec![];
        for t in [0.22, 0.5, 0.78, 0.90, 1.0, 1.10, 1.24, 1.76, 1.90, 2.0, 2.10, 2.26, 2.52, 2.70, 2.85, 2.95] {
            let i = (t as f32).floor().min(2.0) as usize;
            let mut rad = lerp(r[i], r[i + 1], t - i as f32) * k;
            // a round tip
            let end = ((t - 2.5) / 0.5).max(0.0);
            rad *= (1.0 - end * end).max(0.0).sqrt() * 0.98 + 0.02;
            let rad = rad + swell * self.hand;
            let c = place(t);
            let d = axis(t);
            let y = (up - d * up.dot(d)).normalize();
            let x = d.cross(y);
            let skin = if t < 0.5 { Skin::one(bones[0]).mix(Skin::one(bones[1]), smoothstep(-0.45, 0.32, t)) } else { Skin::along(&bones[1..], t, 0.20) };
            let skin = if right { Skin(skin.0.map(|(b, w)| (other(b), w))) } else { skin };
            let g = smoothstep(0.0, 0.8, t);
            ids.push(
                (0..2 * n)
                    .map(|j| {
                        let (i, half) = (j / 2, (j % 2) as f32 * 0.5);
                        let next = (i + 1) % n;
                        let from = turn[i] + wrap(turn[next] - turn[i]) * half;
                        let even = base + shift + step * (i as f32 + half);
                        let a = from + wrap(even - from) * g;
                        // flat below, a little wider than high
                        let (sn, cs) = a.sin_cos();
                        let p = c + x * sn * rad * 1.02 + y * cs * rad * if cs < 0.0 { 0.92 } else { 0.98 };
                        // grows out of the hand without a step
                        let p = root[i].lerp(root[next], half).lerp(p, smoothstep(-0.1, 0.62, t));
                        let round = (x * sn + y * cs) * (1.0 - end * end).max(0.0).sqrt() + d * end;
                        let normal = own[i].lerp(own[next], half).lerp(round, smoothstep(0.0, 0.8, t)).normalize_or(round);
                        Vert { n: normal * m, ..Vert::new(p * m, skin) }.line(smoothstep(0.40, 0.85, t))
                    })
                    .map(|v| s.vert(v))
                    .collect(),
            );
        }
        let first = s.faces.len();
        for i in 0..n {
            let (j, one) = ((i + 1) % n, &ids[0]);
            s.quad([hole[i], hole[j], one[2 * j], one[2 * i + 1]], [vec2(0.5, 0.5); 4], mat);
            s.quad([hole[i], one[2 * i + 1], one[2 * i], one[2 * i]], [vec2(0.5, 0.5); 4], mat);
        }
        s.net(&ids, true, mat, |_, _| vec2(0.5, 0.5));
        let tip = s.cap(ids.last().unwrap(), true, mat, vec2(0.5, 0.5), axis(2.9) * m * r[3] * k * 0.12);
        s.verts[tip as usize].n = axis(2.9) * m;
        if step < 0.0 {
            flip_from(s, first);
        }
    }

    /// A foot on the ring at the end of a leg; `grow` metres larger, for socks and shoes.
    pub fn foot(&self, s: &mut Shape, ring: &[u32], right: bool, mat: u16, grow: f32) -> Vec<Vec<u32>> {
        let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
        let n = ring.len();
        let f = self.foot;
        let o = vec3(self.ankle.x, self.ankle.y, 0.0);
        let k = self.ankle.z / (0.046 * f);
        let mut ids = vec![ring.to_vec()];
        for (top, low, w, t) in FOOT {
            let skin = Skin::one(b::SHIN).mix(Skin::one(b::FOOT), smoothstep(-0.4, 0.5, t)).mix(Skin::one(b::TOES), smoothstep(1.6, 2.4, t));
            let skin = if right { Skin(skin.0.map(|(b, w)| (other(b), w))) } else { skin };
            let (a, c) = (vec2(top.0, top.1 * if top.1 > 0.03 { k } else { 1.0 }) * f, vec2(low.0, low.1 * if low.1 > 0.03 { k } else { 1.0 }) * f);
            let mid = (a + c) * 0.5;
            let half = (a - c) * 0.5;
            let half = half + half.normalize_or_zero() * grow;
            ids.push(
                (0..n)
                    .map(|i| {
                        let (sn, cs) = (i as f32 / n as f32 * TAU).sin_cos();
                        let e = 0.86;
                        let mut p = vec3(spow(sn, e) * (w * f + grow), 0.0, 0.0) + vec3(0.0, mid.x + half.x * spow(cs, e), mid.y + half.y * spow(cs, e));
                        // toes point a little outwards, the inner edge is straight
                        p.x += -p.y * 0.05;
                        s.vert(Vert::new((o * vec3(1.0, 1.0, 0.0) + p) * m, skin))
                    })
                    .collect(),
            );
        }
        let first = s.faces.len();
        s.net(&ids, true, mat, |u, v| vec2(u, v));
        s.cap(ids.last().unwrap(), true, mat, vec2(0.5, 1.0), Vec3::NEG_Y * 0.001);
        // rows run down
        if !right {
            flip_from(s, first);
        }
        ids
    }

    /// The skin from the neck down. Returns it with the part every vertex belongs to and the ring at the neck.
    pub fn skin(&self, mat: u16, neck: f32) -> (Shape, Vec<(Part, f32, f32)>, Vec<u32>) {
        let mut s = Shape::default();
        let e = self.cover(&mut s, &Fit { mat, bottom: self.split, top: neck, sleeves: 2.0, legs: Some(2.0), out: &|_, _, _| 0.0, rows: [16, 22, 26], open: None });
        let mut at = e.at;
        for side in 0..2 {
            self.hand(&mut s, &e.arms[side], side == 1, mat, 0.0);
            at.resize(s.verts.len(), (Part::Hand, 0.0, 0.0));
            self.foot(&mut s, &e.legs[side], side == 1, mat, 0.0);
            at.resize(s.verts.len(), (Part::Foot, 0.0, 0.0));
        }
        (s, at, e.top)
    }
}
/// A hand by itself with a short piece of the arm, for figures from elsewhere: the wrist lies at the origin, the
/// arm comes along +X, the back of the hand is up, the thumb of the left hand points to -Y. Metres. With the
/// bones in it: name, head, tail.
pub fn lone_hand(p: &Person, right: bool) -> (Shape, Vec<(String, Vec3, Vec3)>) {
    let b = Body::new(p);
    let mut s = Shape::default();
    let m = if right { vec3(-1.0, 1.0, 1.0) } else { Vec3::ONE };
    let hand = Skin::one(self::b::HAND + right as u16);
    let ids: Vec<Vec<u32>> = [-0.045, -0.030, -0.015, 0.0]
        .iter()
        .map(|x| (0..ARM_RING).map(|i| { let (sn, cs) = (i as f32 / ARM_RING as f32 * TAU).sin_cos(); s.vert(Vert::new(b.in_hand(vec3(*x, -sn * 0.0148, cs * 0.0112 * 1.05)) * m, hand)) }).collect())
        .collect();
    s.net(&ids, true, 0, |u, v| vec2(u, v));
    if right {
        flip_from(&mut s, 0);
    }
    b.hand(&mut s, &ids[3], right, 0, 0.0);
    // from the slope of the arm to the axes of the hand; the right one is the mirror image
    let own = |q: Vec3| b.arm_turn.inverse() * (q * m - b.wrist) * m;
    s.verts.iter_mut().for_each(|v| (v.p, v.n) = (own(v.p), Vec3::ZERO));
    let side = if right { "Right" } else { "Left" };
    let mut bones = vec![];
    let mut put = |n: String, j: &[Vec3]| j.windows(2).enumerate().for_each(|(i, j)| bones.push((n.replace('#', &i.to_string()), own(j[0] * m), own(j[1] * m))));
    put(format!("{side}Hand"), &[b.wrist, b.in_hand(Vec3::X * 0.056)]);
    put(format!("{side}Thumb#"), &b.thumb());
    for (f, n) in ["Index", "Middle", "Ring", "Little"].iter().enumerate() {
        put(format!("{side}{n}#"), &b.finger(f));
    }
    for (n, _, _) in &mut bones {
        let parts = if n.contains("Thumb") { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
        if let Some(i) = n.chars().last().and_then(|c| c.to_digit(10)) {
            *n = format!("{}{}", &n[..n.len() - 1], parts[i as usize]);
        }
    }
    (s, bones)
}
/// Knuckle vertex above the palm: 0 = thumb side, 12 = little finger side.
fn top_of(j: usize) -> usize {
    if j <= 6 { 6 - j } else { 34 - j }
}
/// (front/top y, z), (back/bottom y, z), half-width, 0 ankle .. 2 ball .. 3 tip
const FOOT: [((f32, f32), (f32, f32), f32, f32); 11] = [
    ((-0.0225, 0.0395), (0.0225, 0.0360), 0.0195, 0.1), ((-0.0300, 0.0375), (0.0265, 0.0230), 0.0208, 0.4), ((-0.0390, 0.0365), (0.0260, 0.0090), 0.0220, 0.7), ((-0.0480, 0.0345), (0.0150, 0.0010), 0.0222, 1.0),
    ((-0.0580, 0.0320), (-0.0080, 0.0000), 0.0216, 1.3), ((-0.0690, 0.0290), (-0.0330, 0.0000), 0.0226, 1.6), ((-0.0800, 0.0262), (-0.0560, 0.0000), 0.0244, 1.9), ((-0.0920, 0.0238), (-0.0760, 0.0000), 0.0246, 2.2),
    ((-0.1040, 0.0205), (-0.0935, 0.0003), 0.0222, 2.5), ((-0.1125, 0.0160), (-0.1060, 0.0015), 0.0168, 2.8), ((-0.1165, 0.0110), (-0.1140, 0.0045), 0.0090, 3.0),
];
/// Turn round all faces made since `first`.
pub fn flip_from(s: &mut Shape, first: usize) {
    let mut t = Shape { verts: vec![], faces: s.faces.split_off(first) };
    t.flip();
    s.faces.append(&mut t.faces);
}
