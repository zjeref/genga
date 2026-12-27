//! From joints to the standard human skeleton: bones that face the character's front, with the axes
//! that poses, walks and retargeting expect.

use crate::{joints::*, *};
use genga_core::*;
use genga_geo::bvh::MeshBvh;

/// A skeleton and where it stands.
pub struct Rig {
    /// bones face -Y and stand on z = 0
    pub armature: Armature,
    /// armature space -> world
    pub place: Affine3A,
    pub height: f32,
    /// left, right
    pub fingers: [bool; 2],
    pub warnings: Vec<String>,
}

const FINGERS: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Little"];

struct Maker<'a> {
    a: Armature,
    /// world -> armature
    to: Affine3A,
    j: &'a Joints,
    /// how each bone is turned against the reference pose of [`GODOT_HUMAN`]
    turn: std::collections::HashMap<String, Quat>,
}
impl Maker<'_> {
    /// The bone's Z axis is the one of the reference pose, carried here by the shortest turns from the root on.
    /// `z` corrects it where the body says more: how the palm looks, which way the elbow bends.
    fn bone(&mut self, name: &str, parent: &str, head: Vec3, tail: Vec3, z: Option<Vec3>) {
        let mut b = Bone { parent: (!parent.is_empty()).then(|| parent.into()), head, tail, ..Default::default() };
        if head.distance(tail) < 1e-5 {
            b.tail = head + Vec3::Z * 1e-3;
        }
        let y = (b.tail - b.head).normalize();
        let model = godot_human(&role_of(name)).expect("a bone of the table");
        let up = self.turn.get(parent).copied().unwrap_or_default();
        let mut turn = Quat::from_rotation_arc(up * Vec3::from(model.y).normalize(), y) * up;
        if let Some(z) = z {
            let (have, want) = (turn * Vec3::from(model.z), (z - y * z.dot(y)).normalize_or_zero());
            if want != Vec3::ZERO {
                turn = Quat::from_axis_angle(y, have.cross(want).dot(y).atan2(have.dot(want))) * turn;
            }
        }
        b.roll = b.roll_for_z(turn * Vec3::from(model.z));
        b.use_connect = self.a.bones.get(parent).is_some_and(|p| p.tail.abs_diff_eq(head, 1e-5));
        self.turn.insert(name.into(), turn);
        self.a.bones.insert(name.into(), b);
    }
    /// The surface below a point of the foot.
    fn sole(&self, p: Vec3, bvh: &MeshBvh, height: f32) -> f32 {
        let w = self.to.inverse().transform_point3(p);
        bvh.ray(w, Vec3::NEG_Z, height * 0.3).filter(|h| h.normal.z < 0.0).map_or(0.0, |h| self.to.transform_point3(h.position).z)
    }
    fn at(&self, i: usize) -> Option<Vec3> {
        self.j.get(i).map(|p| self.to.transform_point3(p))
    }
    fn middle(&self, i: &[usize]) -> Option<Vec3> {
        self.j.middle(i).map(|p| self.to.transform_point3(p))
    }
}

/// Build the skeleton. The joints must have been [`settle`]d; `bounds` are those of the body.
pub fn build(j: &Joints, bvh: &MeshBvh, bounds: &Aabb, fingers: bool) -> Result<Rig> {
    let names = [(at::SHOULDER, "shoulder"), (at::ELBOW, "elbow"), (at::WRIST, "wrist"), (at::HIP, "hip"), (at::KNEE, "knee"), (at::ANKLE, "ankle")];
    let lost: Vec<String> = names.iter().flat_map(|(p, n)| [(p[0], "left", n), (p[1], "right", n)]).filter(|(i, ..)| j.at[*i].is_none()).map(|(_, s, n)| format!("{s} {n}")).collect();
    if !lost.is_empty() {
        return Err(Error::invalid(format!("no place was found for: {}. Give them in `points`, for example {{\"{}\": [x, y, z]}}", lost.join(", "), key_of(&lost[0]))));
    }
    let height = bounds.size().z.max(1e-4);
    let hip = j.middle(&at::HIP).unwrap();
    let front = j.front;
    let place = Affine3A::from_rotation_translation(Quat::from_rotation_z(front.x.atan2(-front.y)), hip.with_z(bounds.min.z));
    let mut m = Maker { a: Armature::default(), to: place.inverse(), j, turn: Default::default() };
    let mut warnings = vec![];
    let f = Vec3::NEG_Y;
    let get = |m: &Maker, i: usize| m.at(i).unwrap();

    // ---- the middle: hips to head
    let hips = m.middle(&at::HIP).unwrap();
    let neck_base = m.middle(&at::SHOULDER).unwrap();
    let torso = neck_base - hips;
    let long = torso.length().max(1e-4);
    let ears = m.middle(&at::EAR).or(m.middle(&at::EYE)).unwrap_or(neck_base + torso * 0.5);
    let nose = m.at(at::NOSE).unwrap_or(ears + f * long * 0.2);
    // how deep the body is at a height, to keep the spine inside: nearer to the back than to the front
    let world = |p: Vec3| place.transform_point3(p);
    let depth = |p: Vec3| -> Option<f32> {
        let far = height;
        let dir = place.transform_vector3(Vec3::Y);
        let (a, b) = (bvh.ray(world(p), dir, far).filter(|h| h.normal.dot(dir) > 0.0)?, bvh.ray(world(p), -dir, far).filter(|h| h.normal.dot(dir) < 0.0)?);
        // robes and backpacks are not the body
        (a.distance + b.distance < long * 1.6).then_some(p.y + a.distance * 0.45 - b.distance * 0.35)
    };
    let spine = |k: f32| {
        let mut p = hips + torso * k;
        p.x = hips.x + (neck_base.x - hips.x) * k;
        if let Some(y) = depth(p) {
            p.y += (y - p.y).clamp(-0.12 * long, 0.12 * long) * 0.6;
        }
        p
    };
    // the head turns below and behind the ears
    let neck0 = neck_base + torso * 0.03 + Vec3::Y * 0.02 * long;
    let up = (ears - neck0).with_x((ears - neck0).x);
    let head0 = neck0 + up * 0.55;
    let top = {
        let p = world(ears.with_y(head0.y));
        // through hats and hair to the last surface above the head
        let above = bvh.ray(vec3(p.x, p.y, bounds.max.z + height * 0.01), Vec3::NEG_Z, height * 1.1).map(|h| h.position);
        let z = above.map_or(ears.z + up.z, |h| (place.inverse().transform_point3(h)).z).clamp(ears.z + up.z * 0.4, ears.z + (up.z * 3.0).max(0.3 * long));
        vec3(ears.x, head0.y, z)
    };
    let chain = [("Hips", 0.05), ("Spine", 0.27), ("Chest", 0.51), ("UpperChest", 0.75)];
    // the figure as a whole moves with this one: it holds no surface
    m.bone("Root", "", Vec3::ZERO, Vec3::Z * height * 0.08, None);
    m.a.bones[0].use_deform = false;
    let mut parent = "Root";
    for (i, (n, k)) in chain.iter().enumerate() {
        let tail = chain.get(i + 1).map_or(neck0, |c| spine(c.1));
        m.bone(n, parent, spine(*k), tail, Some(f));
        parent = n;
    }
    m.bone("Neck", "UpperChest", neck0, head0, Some(f));
    m.bone("Head", "Neck", head0, top, Some(f));

    // ---- both sides
    for s in 0..2 {
        let side = ["Left", "Right"][s];
        let n = |b: &str| format!("{side}{b}");
        let [shoulder, elbow, wrist, thigh, knee, ankle] = [at::SHOULDER, at::ELBOW, at::WRIST, at::HIP, at::KNEE, at::ANKLE].map(|p| get(&m, p[s]));

        if let Some(e) = m.at(at::EYE[s]) {
            // the eye turns inside the head, behind its surface
            let size = (nose - ears).length().max(0.05 * long);
            let e = e + Vec3::Y * size * 0.12;
            m.bone(&n("Eye"), "Head", e, e + f * size * 0.25, None);
        }
        // legs. A straight knee gets its bending direction from the front of the body
        m.bone(&n("UpperLeg"), "Hips", thigh, knee, Some(f));
        m.bone(&n("LowerLeg"), &n("UpperLeg"), knee, ankle, Some(-f));
        let ball = m.middle(&[at::BIG_TOE[s], at::SMALL_TOE[s]]).filter(|t| {
            let d = *t - ankle;
            d.with_z(0.0).length() > 0.03 * height * 0.5 && d.length() < 0.35 * height
        });
        let toe = ball.unwrap_or(ankle + vec3(0.0, -0.09 * height, 0.0));
        // the ground under this foot: something else may hang lower than the soles
        let ground = m.sole(ankle, bvh, height).max(m.sole(toe.with_z(ankle.z * 0.5), bvh, height)).clamp(0.0, (ankle.z * 0.7).max(0.0));
        let toe = toe.with_z((ground + (ankle.z - ground) * 0.25).min(toe.z.max(ground)));
        // the shoe ends beyond the toes that were marked
        let ahead = (toe - ankle).with_z(0.0).normalize_or(f);
        let sole = world((ankle + (toe - ankle) * 0.5).with_z(toe.z.max(ankle.z * 0.2)));
        let reach = bvh.ray(sole, place.transform_vector3(ahead), height * 0.3).map_or(0.0, |h| h.distance) + (toe - ankle).with_z(0.0).length() * 0.5;
        let whole = reach.clamp((toe - ankle).with_z(0.0).length(), (toe - ankle).with_z(0.0).length() * 1.5);
        let mid = (ankle + ahead * whole * 0.66).with_z(toe.z.min(ground + (ankle.z - ground) * 0.3));
        m.bone(&n("Foot"), &n("LowerLeg"), ankle, mid, Some(Vec3::Z));
        m.bone(&n("Toes"), &n("Foot"), mid, (ankle + ahead * whole).with_z(mid.z), Some(Vec3::NEG_Z));

        // arms
        let root = neck0.lerp(shoulder, 0.16) + (shoulder - neck_base) * 0.0;
        m.bone(&n("Shoulder"), "UpperChest", vec3(root.x, root.y, neck_base.z * 0.5 + shoulder.z * 0.5), shoulder, None);
        // the elbow bends forward and up in front of the body: across the plane of the arm when it is bent
        let (upper, lower) = (elbow - shoulder, wrist - elbow);
        let bent = (lower.normalize_or_zero() - upper.normalize_or_zero()) * 1.0;
        let to = if bent.length() > 0.35 { bent } else { f };
        m.bone(&n("UpperArm"), &n("Shoulder"), shoulder, elbow, Some(upper.normalize_or_zero().cross(to) * [1.0, -1.0][s]));
        m.bone(&n("LowerArm"), &n("UpperArm"), elbow, wrist, Some(to));

        let hand = hand_points(&m, s, elbow, wrist);
        let along = lower.normalize_or(Vec3::NEG_Z);
        let size = hand.as_ref().map_or(lower.length() * 0.38, |h| h[9].distance(wrist).clamp(lower.length() * 0.2, lower.length() * 0.7));
        match hand.filter(|_| fingers) {
            Some(h) => {
                // the back of the hand: across the fingers and the row of knuckles
                let row = h[5] - h[17];
                let toward = (h[9] - wrist).normalize_or(along);
                let palm = palm_of(toward, row, s);
                m.bone(&n("Hand"), &n("LowerArm"), wrist, h[9].lerp(wrist, 0.12), Some(palm));
                for (k, name) in FINGERS.iter().enumerate() {
                    let p = &h[1 + k * 4..5 + k * 4];
                    let parts = if k == 0 { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
                    let mut up = n("Hand");
                    for i in 0..3 {
                        let name = n(&format!("{name}{}", parts[i]));
                        let z = if k == 0 { -row } else { palm };
                        m.bone(&name, &up, p[i], p[i + 1], Some(z));
                        up = name;
                    }
                }
            }
            None => {
                m.bone(&n("Hand"), &n("LowerArm"), wrist, wrist + along * size, None);
                if fingers {
                    warnings.push(format!("the fingers of the {} hand could not be made out; the hand is one bone", side.to_lowercase()));
                }
            }
        }
    }
    m.a.humanoid = HUMAN_BONES.iter().filter_map(|h| m.a.bones.keys().find(|b| role_of(b) == *h).map(|b| (h.to_string(), b.clone()))).collect();
    let fingers = ["Left", "Right"].map(|s| m.a.bones.contains_key(&format!("{s}IndexProximal")));
    Ok(Rig { armature: m.a, place, height, fingers, warnings })
}

fn role_of(bone: &str) -> String {
    bone[..1].to_lowercase() + &bone[1..]
}
/// Which way the palm looks. `toward`: along the fingers; `row`: from the little finger to the index.
fn palm_of(toward: Vec3, row: Vec3, side: usize) -> Vec3 {
    (toward.cross(row) * [1.0, -1.0][side]).normalize_or(Vec3::NEG_Z)
}

/// The 21 points of a hand, if they look like one: fingers of a sensible length that point away from
/// the arm, in order.
fn hand_points(m: &Maker, s: usize, elbow: Vec3, wrist: Vec3) -> Option<Vec<Vec3>> {
    let spots: Vec<Spot> = (0..21).map(|i| m.j.at[at::HAND[s] + i]).collect::<Option<_>>()?;
    let mut h: Vec<Vec3> = spots.iter().map(|p| m.to.transform_point3(p.at)).collect();
    let arm = elbow.distance(wrist);
    let along = (wrist - elbow).normalize_or_zero();
    if spots.iter().map(|p| p.sure).sum::<f32>() / 21.0 < 0.22 {
        return None;
    }
    let palm = h[9].distance(wrist);
    if !(0.12 * arm..1.1 * arm).contains(&palm) || (h[9] - wrist).normalize_or_zero().dot(along) < 0.2 {
        return None;
    }
    let mut good = 0;
    for k in 0..5 {
        let p: Vec<Vec3> = (1 + k * 4..5 + k * 4).map(|i| h[i]).collect();
        let parts: Vec<f32> = p.windows(2).map(|w| w[0].distance(w[1])).collect();
        let len: f32 = parts.iter().sum();
        let ok = (0.25 * palm..1.8 * palm).contains(&len) && parts.iter().all(|l| *l > len * 0.12) && p.windows(3).all(|w| (w[1] - w[0]).dot(w[2] - w[1]) > -0.3 * (w[1] - w[0]).length() * (w[2] - w[1]).length());
        if ok {
            good += 1;
        }
    }
    // the knuckles stand in a row
    let row = h[17] - h[5];
    let in_order = [9, 13].windows(2).all(|w| (h[w[1]] - h[w[0]]).dot(row) > 0.0) && (h[9] - h[5]).dot(row) > 0.0 && (h[17] - h[13]).dot(row) > 0.0;
    if good < 4 || !in_order || !(0.2 * palm..1.4 * palm).contains(&row.length()) {
        return None;
    }
    // a finger that was seen badly is made from its neighbours
    for k in 1..5 {
        let p: Vec<Vec3> = (1 + k * 4..5 + k * 4).map(|i| h[i]).collect();
        let len: f32 = p.windows(2).map(|w| w[0].distance(w[1])).sum();
        if !(0.35 * palm..1.6 * palm).contains(&len) {
            let o = if k == 4 { 3 } else { k + 1 };
            for i in 1..4 {
                h[1 + k * 4 + i] = h[1 + k * 4] + (h[1 + o * 4 + i] - h[1 + o * 4]) * if k == 4 { 0.8 } else { 1.0 };
            }
        }
    }
    Some(h)
}

/// A skeleton cannot be built without these: shoulders, elbows, wrists, hips, knees, ankles.
pub const NEEDED: [usize; 12] = [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
/// Names that a person or agent may give in `points`.
pub const POINT_NAMES: &[(&str, usize)] = &[
    ("nose", 0), ("leftEye", 1), ("rightEye", 2), ("leftEar", 3), ("rightEar", 4), ("leftShoulder", 5), ("rightShoulder", 6), ("leftElbow", 7), ("rightElbow", 8), ("leftWrist", 9), ("rightWrist", 10),
    ("leftHip", 11), ("rightHip", 12), ("leftKnee", 13), ("rightKnee", 14), ("leftAnkle", 15), ("rightAnkle", 16), ("leftToe", 17), ("rightToe", 20),
];
fn key_of(words: &str) -> String {
    let mut w = words.split(' ');
    let side = w.next().unwrap_or("");
    let part = w.next().unwrap_or("");
    format!("{side}{}{}", part[..1].to_uppercase(), &part[1..])
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Points of a figure of 1.7 m in front of nothing; `down` = how far the arms hang, in degrees from level.
    fn figure(down: f32) -> Joints {
        let mut at = vec![None; crate::POINTS];
        let arm = |s: usize, l: f32| { let x = [1.0, -1.0][s]; let a = down.to_radians(); vec3(x * (0.19 + l * a.cos()), 0.0, 1.4 - l * a.sin()) };
        let mut put = |i: usize, p: Vec3| at[i] = Some(Spot { at: p, sure: 1.0 });
        put(at::NOSE, vec3(0.0, -0.1, 1.58));
        for s in 0..2 {
            let x = [1.0, -1.0][s];
            for (i, p) in [(at::EYE[s], vec3(0.03 * x, -0.08, 1.61)), (at::EAR[s], vec3(0.07 * x, 0.0, 1.6)), (at::SHOULDER[s], arm(s, 0.0)), (at::ELBOW[s], arm(s, 0.28)), (at::WRIST[s], arm(s, 0.53)), (at::HIP[s], vec3(0.1 * x, 0.0, 0.92)), (at::KNEE[s], vec3(0.1 * x, 0.0, 0.5)), (at::ANKLE[s], vec3(0.1 * x, 0.0, 0.08)), (at::BIG_TOE[s], vec3(0.1 * x, -0.17, 0.03)), (at::SMALL_TOE[s], vec3(0.1 * x, -0.15, 0.03)), (at::HEEL[s], vec3(0.1 * x, 0.04, 0.03))] {
                put(i, p);
            }
            // a flat hand, palm down in the T-pose, thumb to the front
            let turn = Quat::from_rotation_y(down.to_radians() * x);
            put(at::HAND[s], arm(s, 0.53));
            for f in 0..5 {
                for k in 0..4 {
                    let q = if f == 0 { vec3((0.02 + 0.02 * k as f32) * x, -0.03 - 0.014 * k as f32, 0.0) } else { vec3((0.09 + 0.025 * k as f32) * x, -0.03 + 0.02 * (f - 1) as f32, 0.0) };
                    put(at::HAND[s] + 1 + f * 4 + k, arm(s, 0.53) + turn * q);
                }
            }
        }
        Joints { at, face: None, front: Vec3::NEG_Y, sure: 1.0, symmetric: true, halves: None }
    }
    #[test]
    fn bones_lie_as_in_godots_profile() {
        let bounds = Aabb::new(vec3(-0.9, -0.2, 0.0), vec3(0.9, 0.2, 1.7));
        let bvh = MeshBvh::new(&Mesh::default());
        let (t, a) = (build(&figure(0.0), &bvh, &bounds, true).unwrap(), build(&figure(50.0), &bvh, &bounds, true).unwrap());
        assert_eq!(t.fingers, [true; 2]);
        for b in GODOT_HUMAN.iter().filter(|b| b.role != "jaw") {
            let bone = |r: &Rig| r.armature.bones.get(b.godot).unwrap_or_else(|| panic!("{} is missing", b.godot)).rest_rotation();
            // where the figure stands like the profile its bones have the same axes
            let free = b.godot.contains("Shoulder") || b.godot.contains("Thumb") || b.godot.contains("Foot") || b.godot.contains("Head") || b.godot.contains("Neck");
            let off = bone(&t).angle_between(b.rotation()).to_degrees();
            assert!(off < if free { 45.0 } else { 8.0 }, "{}: {off}", b.godot);
            // with hanging arms they are the same axes, turned with the arm
            let side = if b.godot.starts_with("Left") { 1.0 } else { -1.0 };
            let moves = ["Arm", "Hand", "Proximal", "Intermediate", "Distal", "Metacarpal"].iter().any(|k| b.godot.contains(k));
            let want = if moves { Quat::from_rotation_y(50f32.to_radians() * side) } else { Quat::IDENTITY } * bone(&t);
            let off = bone(&a).angle_between(want).to_degrees();
            assert!(off < 6.0, "{} with hanging arms: {off}", b.godot);
        }
        let h = &t.armature.humanoid;
        assert_eq!((h["leftUpperArm"].as_str(), h["hips"].as_str()), ("LeftUpperArm", "Hips"));
    }
}
