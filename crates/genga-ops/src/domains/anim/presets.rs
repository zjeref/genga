//! Ready skeletons. They face -Y, stand on z = 0 and turn their local X axis so that a positive
//! turn around it bends the joint the way it wants to go.

use genga_core::*;

struct Maker {
    a: Armature,
    size: f32,
}
impl Maker {
    /// Points in units of the size; `z` is where the bone's own Z axis looks, which is where a
    /// positive turn around X takes its tail.
    fn bone(&mut self, name: &str, parent: &str, head: Vec3, tail: Vec3, z: Vec3) {
        let mut b = Bone { parent: (!parent.is_empty()).then(|| parent.into()), head: head * self.size, tail: tail * self.size, ..Default::default() };
        b.roll = b.roll_for_z(z);
        b.use_connect = self.a.bones.get(parent).is_some_and(|p| p.tail.abs_diff_eq(b.head, 1e-5 * self.size));
        self.a.bones.insert(name.into(), b);
    }
    /// the same bone on both sides; `head` and `tail` are for the left one (+X)
    fn pair(&mut self, name: &str, parent: &str, head: Vec3, tail: Vec3, z: Vec3) {
        let m = vec3(-1.0, 1.0, 1.0);
        let up = |side: &str| if parent.starts_with('*') { format!("{side}{}", &parent[1..]) } else { parent.to_string() };
        self.bone(&format!("Left{name}"), &up("Left"), head, tail, z);
        self.bone(&format!("Right{name}"), &up("Right"), head * m, tail * m, z * m);
    }
}

/// A person of `height` metres: the standard humanoid bones, named after [`HUMAN_BONES`].
///
/// `heads`: the height in heads, 7.5 for an adult, 6 for an anime character, 3 for a chibi. `slope`: how far the arms hang down, degrees
/// (0 = T-pose).
pub(crate) fn human(height: f32, heads: f32, slope: f32, fingers: bool) -> Armature {
    let mut m = Maker { a: Armature::default(), size: height };
    let (front, back, down) = (Vec3::NEG_Y, Vec3::Y, Vec3::NEG_Z);
    // everything below the chin shrinks when the head grows; 1 at 7.5 heads
    let k = (1.0 - 1.0 / heads) / (1.0 - 1.0 / 7.5);
    let p = |x: f32, y: f32, z: f32| vec3(x, y, z) * k;
    let mid = [("Hips", 0.545, 0.605, 0.012), ("Spine", 0.605, 0.675, 0.016), ("Chest", 0.675, 0.745, 0.02), ("UpperChest", 0.745, 0.822, 0.018), ("Neck", 0.822, 0.872, 0.01)];
    let mut parent = "";
    for (i, (n, z0, z1, y)) in mid.iter().enumerate() {
        m.bone(n, parent, p(0.0, *y, *z0), p(0.0, mid.get(i + 1).map_or(0.004, |b| b.3), *z1), front);
        parent = n;
    }
    let neck = p(0.0, 0.004, 0.872);
    m.bone("Head", "Neck", neck, vec3(0.0, neck.y, 1.0), front);
    let face = 1.0 / heads;
    let eye = vec3(0.14 * face, -0.3 * face, 1.0 - 0.5 * face);
    m.pair("Eye", "Head", eye, eye - Vec3::Y * 0.11 * face, down);

    m.pair("UpperLeg", "Hips", p(0.053, 0.008, 0.528), p(0.053, 0.0, 0.285), back);
    m.pair("LowerLeg", "*UpperLeg", p(0.053, 0.0, 0.285), p(0.053, 0.016, 0.046), back);
    m.pair("Foot", "*LowerLeg", p(0.053, 0.016, 0.046), p(0.058, -0.065, 0.012), down);
    m.pair("Toes", "*Foot", p(0.058, -0.065, 0.012), p(0.061, -0.108, 0.012), down);

    m.pair("Shoulder", "UpperChest", p(0.014, 0.004, 0.812), p(0.1, 0.012, 0.815), front);
    let joint = p(0.1, 0.012, 0.815);
    let arm = Quat::from_rotation_y(slope.to_radians());
    // along the arm of a T-pose, from the shoulder joint
    let q = |x: f32, y: f32, z: f32| joint + arm * p(x, y, z);
    let palm = arm * down;
    m.pair("UpperArm", "*Shoulder", joint, q(0.166, 0.004, 0.0), front);
    m.pair("LowerArm", "*UpperArm", q(0.166, 0.004, 0.0), q(0.314, 0.0, 0.0), front);
    m.pair("Hand", "*LowerArm", q(0.314, 0.0, 0.0), q(0.37, 0.0, 0.0), palm);
    if fingers {
        let thumb = [q(0.325, -0.013, -0.004), q(0.344, -0.027, -0.01), q(0.36, -0.036, -0.013), q(0.374, -0.042, -0.015)];
        for (i, n) in ["Metacarpal", "Proximal", "Distal"].iter().enumerate() {
            let up = if i == 0 { "*Hand".to_string() } else { format!("*Thumb{}", ["Metacarpal", "Proximal"][i - 1]) };
            m.pair(&format!("Thumb{n}"), &up, thumb[i], thumb[i + 1], arm * vec3(0.6, 0.75, -0.6));
        }
        for (n, y, knuckle, len) in [("Index", -0.0165, 0.372, [0.0235, 0.0145, 0.0125]), ("Middle", -0.0045, 0.374, [0.026, 0.0165, 0.013]), ("Ring", 0.0075, 0.371, [0.024, 0.0155, 0.0125]), ("Little", 0.0185, 0.366, [0.0185, 0.0115, 0.011])] {
            let mut x = knuckle;
            for (i, part) in ["Proximal", "Intermediate", "Distal"].iter().enumerate() {
                let up = if i == 0 { "*Hand".to_string() } else { format!("*{n}{}", ["Proximal", "Intermediate"][i - 1]) };
                m.pair(&format!("{n}{part}"), &up, q(x, y, 0.0), q(x + len[i], y, 0.0), palm);
                x += len[i];
            }
        }
    }
    let role = |b: &str| b[..1].to_lowercase() + &b[1..];
    m.a.humanoid = HUMAN_BONES.iter().filter_map(|h| m.a.bones.keys().find(|b| role(b) == *h).map(|b| (h.to_string(), b.clone()))).collect();
    m.a
}

/// Joints in a row become bones "Bone", "Bone.001"...
pub(crate) fn chain(points: &[Vec3], name: &str) -> Armature {
    let mut m = Maker { a: Armature::default(), size: 1.0 };
    let mut last = String::new();
    for w in points.windows(2) {
        let n = unique_name(name, |n| m.a.bones.contains_key(n));
        let up = if (w[1] - w[0]).normalize_or(Vec3::Z).y.abs() > 0.9 { Vec3::Z } else { Vec3::NEG_Y };
        m.bone(&n, &last, w[0], w[1], up);
        last = n;
    }
    m.a
}

/// A dog, cat or horse whose back is `height` metres high.
pub(crate) fn quadruped(height: f32) -> Armature {
    let mut m = Maker { a: Armature::default(), size: height };
    let (down, front, back) = (Vec3::NEG_Z, Vec3::NEG_Y, Vec3::Y);
    let p = |y: f32, z: f32| vec3(0.0, y, z);
    m.bone("Hips", "", p(0.55, 0.92), p(0.25, 0.95), down);
    m.bone("Spine", "Hips", p(0.25, 0.95), p(-0.05, 0.95), down);
    m.bone("Chest", "Spine", p(-0.05, 0.95), p(-0.42, 0.93), down);
    m.bone("Neck", "Chest", p(-0.42, 0.93), p(-0.66, 1.2), down);
    m.bone("Head", "Neck", p(-0.66, 1.2), p(-0.98, 1.14), down);
    m.bone("Jaw", "Head", p(-0.72, 1.12), p(-0.95, 1.05), down);
    m.pair("Ear", "Head", vec3(0.07, -0.66, 1.28), vec3(0.1, -0.64, 1.42), front);
    let mut last = "Hips".to_string();
    for (i, w) in [p(0.55, 0.92), p(0.74, 0.86), p(0.9, 0.76), p(1.03, 0.64), p(1.13, 0.5)].windows(2).enumerate() {
        let n = format!("Tail{}", i + 1);
        m.bone(&n, &last, w[0], w[1], down);
        last = n;
    }
    let q = |x: f32, y: f32, z: f32| vec3(x, y, z);
    m.pair("Shoulder", "Chest", q(0.06, -0.22, 0.93), q(0.14, -0.38, 0.68), back);
    m.pair("FrontUpperLeg", "*Shoulder", q(0.14, -0.38, 0.68), q(0.14, -0.26, 0.46), front);
    m.pair("FrontLowerLeg", "*FrontUpperLeg", q(0.14, -0.26, 0.46), q(0.14, -0.28, 0.14), back);
    m.pair("FrontFoot", "*FrontLowerLeg", q(0.14, -0.28, 0.14), q(0.14, -0.32, 0.03), back);
    m.pair("FrontToes", "*FrontFoot", q(0.14, -0.32, 0.03), q(0.14, -0.42, 0.02), down);
    m.pair("BackUpperLeg", "Hips", q(0.12, 0.5, 0.84), q(0.14, 0.38, 0.52), back);
    m.pair("BackLowerLeg", "*BackUpperLeg", q(0.14, 0.38, 0.52), q(0.14, 0.58, 0.28), front);
    m.pair("BackFoot", "*BackLowerLeg", q(0.14, 0.58, 0.28), q(0.14, 0.53, 0.04), back);
    m.pair("BackToes", "*BackFoot", q(0.14, 0.53, 0.04), q(0.14, 0.42, 0.02), down);
    m.a
}

/// A bird of `height` metres with its wings spread.
pub(crate) fn bird(height: f32) -> Armature {
    let mut m = Maker { a: Armature::default(), size: height };
    let (down, front, back) = (Vec3::NEG_Z, Vec3::NEG_Y, Vec3::Y);
    let p = |y: f32, z: f32| vec3(0.0, y, z);
    m.bone("Hips", "", p(0.22, 0.46), p(0.08, 0.52), down);
    m.bone("Chest", "Hips", p(0.08, 0.52), p(-0.16, 0.62), down);
    m.bone("Neck", "Chest", p(-0.16, 0.62), p(-0.24, 0.8), front);
    m.bone("Head", "Neck", p(-0.24, 0.8), p(-0.26, 0.98), front);
    m.bone("Beak", "Head", p(-0.36, 0.86), p(-0.52, 0.84), down);
    m.bone("Tail1", "Hips", p(0.22, 0.46), p(0.44, 0.4), down);
    m.bone("Tail2", "Tail1", p(0.44, 0.4), p(0.72, 0.34), down);
    let q = |x: f32, y: f32, z: f32| vec3(x, y, z);
    m.pair("WingUpper", "Chest", q(0.1, -0.08, 0.64), q(0.42, 0.0, 0.66), down);
    m.pair("WingLower", "*WingUpper", q(0.42, 0.0, 0.66), q(0.82, -0.06, 0.66), down);
    m.pair("WingTip", "*WingLower", q(0.82, -0.06, 0.66), q(1.3, 0.06, 0.64), down);
    m.pair("UpperLeg", "Hips", q(0.08, 0.1, 0.44), q(0.1, 0.04, 0.26), back);
    m.pair("LowerLeg", "*UpperLeg", q(0.1, 0.04, 0.26), q(0.1, 0.1, 0.04), front);
    m.pair("Foot", "*LowerLeg", q(0.1, 0.1, 0.04), q(0.1, -0.06, 0.01), down);
    m.a
}
