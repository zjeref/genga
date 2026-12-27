//! Poses in words: what "raise the left arm by 80 degrees" means for the bones of any human rig,
//! whatever its rest pose and bone axes.

use super::sides::other_side;
use genga_core::*;
use genga_eval::Skeleton;

/// How the friendly angles of a bone are measured. All vectors are at rest, in the armature's space.
enum How {
    /// spine, neck, head, eyes and bones without a role: turned around the body's own axes
    Axial,
    /// a swing away from `from`: first angle towards `to`, second towards `aside`, then a twist
    Limb { from: Vec3, to: Vec3, aside: Vec3, twist: f32, rest: [f32; 2], names: &'static [Name; 3] },
}
/// Canonical name, then other names; a minus turns the sign.
type Name = &'static [&'static str];
const AXIAL: [Name; 3] = [&["bend", "forward", "nod", "pitch", "-up", "-back"], &["lean", "side", "tilt"], &["turn", "twist", "yaw"]];
const ARM: [Name; 3] = [&["raise", "side", "out"], &["forward", "swing", "-back"], &["twist", "turn"]];
const LEG: [Name; 3] = [&["out", "side"], &["forward", "raise", "swing", "-back"], &["twist", "turn"]];
const HINGE: [Name; 3] = [&["bend", "flex"], &["side"], &["twist", "turn"]];
const FINGER: [Name; 3] = [&["curl", "bend", "flex"], &["spread", "side"], &["twist"]];
const FOOT: [Name; 3] = [&["bend", "flex", "-point"], &["turn", "side"], &["roll", "twist"]];
const SHOULDER: [Name; 3] = [&["raise", "shrug"], &["forward", "-back"], &["twist"]];
const JAW: [Name; 3] = [&["open", "bend"], &["side"], &["twist"]];

pub struct Body {
    /// columns: left, back, up
    axes: Mat3,
    parts: Vec<How>,
    rest: Vec<Quat>,
    /// standard human bone name -> bone number
    pub roles: IndexMap<String, usize>,
}
/// Rotation that takes the direction `from` by `a` towards `to` and then by `b` towards `aside`.
fn swing(from: Vec3, to: Vec3, aside: Vec3, a: f32, b: f32) -> Quat {
    let u = from * a.cos() + to * a.sin();
    Quat::from_axis_angle(u.cross(aside).normalize(), b) * Quat::from_axis_angle(from.cross(to).normalize(), a)
}
fn angles(from: Vec3, to: Vec3, aside: Vec3, d: Vec3) -> [f32; 2] {
    let side = d.dot(aside).clamp(-1.0, 1.0);
    // straight to the side the first angle says nothing
    [if side.abs() > 0.99999 { 0.0 } else { d.dot(to).atan2(d.dot(from)) }, side.asin()]
}

impl Body {
    pub fn new(a: &Armature, s: &Skeleton) -> Body {
        let roles: IndexMap<String, usize> = roles_of(a).into_iter().filter_map(|(r, b)| Some((r, a.bones.get_index_of(&b)?))).collect();
        let head = |r: &str| roles.get(r).map(|b| a.bones[*b].head);
        let dir = |b: usize| (a.bones[b].tail - a.bones[b].head).normalize_or(Vec3::Z);
        let snap = |v: Vec3| {
            let m = v.abs().max_element();
            let axis = v.to_array().map(|x| if x.abs() == m { x.signum() } else { 0.0 });
            if v.normalize_or_zero().abs().max_element() > 0.94 { Vec3::from_array(axis) } else { v }
        };
        let axes = (|| {
            let left = head("leftUpperLeg").or(head("leftUpperArm"))? - head("rightUpperLeg").or(head("rightUpperArm"))?;
            let up = head("head").or(head("neck")).or(head("chest")).or(head("spine"))? - head("hips")?;
            let up = snap(up.try_normalize()?);
            let left = snap((left - up * left.dot(up)).try_normalize()?);
            Some(Mat3::from_cols(left, up.cross(left).normalize(), up))
        })()
        .unwrap_or(Mat3::IDENTITY);
        let (left, front, up) = (axes.x_axis, -axes.y_axis, axes.z_axis);
        let square = |d: Vec3, v: Vec3| (v - d * v.dot(d)).normalize_or(d.any_orthonormal_vector());
        let mut parts: Vec<How> = (0..a.bones.len()).map(|_| How::Axial).collect();
        for (role, &b) in &roles {
            let is_left = role.starts_with("left");
            let (name, sign) = match role.strip_prefix("left").or(role.strip_prefix("right")) {
                Some(n) => (n, if is_left { -1.0 } else { 1.0 }),
                None => (&**role, 1.0),
            };
            let outward = if is_left { left } else { -left };
            let d = dir(b);
            let other = |r: &str| roles.get(&format!("{}{r}", if is_left { "left" } else { "right" })).copied();
            // the hand's axes: where the palm looks and where the thumb is
            let hand = || {
                let d = other("Hand").map_or(d, dir);
                let thumb = match (other("IndexProximal"), other("LittleProximal").or(other("RingProximal"))) {
                    (Some(i), Some(l)) => square(d, a.bones[i].head - a.bones[l].head),
                    _ => {
                        let up_arm = other("UpperArm").map_or(d, dir);
                        square(d, Quat::from_rotation_arc(up_arm, d) * front)
                    }
                };
                (d.cross(thumb) * if is_left { 1.0 } else { -1.0 }, thumb)
            };
            let limb = |from: Vec3, to: Vec3, aside: Vec3, names| {
                let rest = angles(from, to, aside, d);
                How::Limb { from, to, aside, twist: sign, rest, names }
            };
            // a hinge measured from the bone above it
            let hinge = |parent: Option<usize>, towards: Vec3| {
                let from = parent.map_or(d, dir);
                let to = square(from, towards);
                (from, to, from.cross(to))
            };
            parts[b] = match name {
                "UpperArm" => limb(-up, outward, front, &ARM),
                "UpperLeg" => limb(-up, outward, front, &LEG),
                "LowerArm" => {
                    let (f, t, o) = hinge(other("UpperArm"), front);
                    limb(f, t, o, &HINGE)
                }
                "LowerLeg" => {
                    let (f, t, o) = hinge(other("UpperLeg"), -front);
                    limb(f, t, o, &HINGE)
                }
                "Shoulder" => {
                    let to = square(d, up);
                    limb(d, to, square(d, front - to * front.dot(to)), &SHOULDER)
                }
                "Hand" => {
                    let (palm, thumb) = hand();
                    limb(d, palm, thumb, &HINGE)
                }
                "Foot" | "Toes" => {
                    let to = square(d, up);
                    let side = d.cross(to);
                    limb(d, to, if side.dot(outward) < 0.0 { -side } else { side }, &FOOT)
                }
                "jaw" => {
                    let to = square(d, -up);
                    let side = to.cross(d);
                    limb(d, to, side * side.dot(left).signum(), &JAW)
                }
                n if n.starts_with("Thumb") || n.ends_with("Proximal") || n.ends_with("Intermediate") || n.ends_with("Distal") => {
                    let (palm, thumb) = hand();
                    let (to, mut aside) = if n.starts_with("Thumb") {
                        let to = square(d, palm * 0.6 - thumb);
                        (to, d.cross(to))
                    } else {
                        let to = square(d, palm);
                        (to, d.cross(to))
                    };
                    let away = if n.starts_with("Ring") || n.starts_with("Little") { -thumb } else { thumb };
                    if aside.dot(away) < 0.0 {
                        aside = -aside;
                    }
                    limb(d, to, aside, &FINGER)
                }
                _ => How::Axial,
            };
        }
        let rest = (0..a.bones.len()).map(|b| super::sides::rest_turn(s, b)).collect();
        Body { axes, parts, rest, roles }
    }
    /// How many bones there are.
    pub fn count(&self) -> usize {
        self.parts.len()
    }
    pub fn role(&self, bone: usize) -> Option<&str> {
        self.roles.iter().find(|(_, b)| **b == bone).map(|(r, _)| &**r)
    }
    /// The three angle names of a bone.
    pub fn names(&self, bone: usize) -> [&'static str; 3] {
        self.table(bone).map(|n| n[0])
    }
    fn table(&self, bone: usize) -> [Name; 3] {
        match &self.parts[bone] {
            How::Axial => AXIAL,
            How::Limb { names, .. } => **names,
        }
    }
    /// Which of the three angles a word means, and its sign.
    pub fn find(&self, bone: usize, word: &str) -> Option<(usize, f32)> {
        let w = word.trim();
        self.table(bone).iter().enumerate().find_map(|(i, n)| n.iter().find_map(|n| match n.strip_prefix('-') {
            Some(m) if m == w => Some((i, -1.0)),
            None if *n == w => Some((i, 1.0)),
            _ => None,
        }))
    }
    /// The bone's rotation channel for these angles (degrees).
    pub fn turn(&self, bone: usize, deg: [f32; 3]) -> Quat {
        let [a, b, c] = deg.map(f32::to_radians);
        let rest = self.rest[bone];
        let q = match &self.parts[bone] {
            How::Axial => {
                let axes = Quat::from_mat3(&self.axes);
                let r = axes * Quat::from_rotation_z(c) * Quat::from_rotation_y(b) * Quat::from_rotation_x(a) * axes.inverse();
                rest.inverse() * r * rest
            }
            How::Limb { from, to, aside, twist, rest: r0, .. } => {
                let r = swing(*from, *to, *aside, a, b) * swing(*from, *to, *aside, r0[0], r0[1]).inverse();
                rest.inverse() * r * rest * Quat::from_rotation_y(c * twist)
            }
        };
        q.normalize()
    }
    /// The angles (degrees) of a rotation channel; [`Body::turn`] backwards.
    pub fn angles(&self, bone: usize, q: Quat) -> [f32; 3] {
        let rest = self.rest[bone];
        let r = rest * q * rest.inverse();
        let out = match &self.parts[bone] {
            How::Axial => {
                let axes = Quat::from_mat3(&self.axes);
                quat_to_euler((axes.inverse() * r * axes).normalize(), RotationMode::Xyz).to_array()
            }
            How::Limb { from, to, aside, twist, rest: r0, .. } => {
                let [a, b] = angles(*from, *to, *aside, r * (rest * Vec3::Y));
                let plain = swing(*from, *to, *aside, a, b) * swing(*from, *to, *aside, r0[0], r0[1]).inverse() * rest;
                let t = plain.inverse() * r * rest;
                let mut c = 2.0 * t.y.atan2(t.w);
                if c > std::f32::consts::PI { c -= std::f32::consts::TAU }
                if c < -std::f32::consts::PI { c += std::f32::consts::TAU }
                [a, b, c * twist]
            }
        };
        out.map(f32::to_degrees)
    }
    /// The character's left, front and up in the armature's space.
    pub fn directions(&self) -> [Vec3; 3] {
        [self.axes.x_axis, -self.axes.y_axis, self.axes.z_axis]
    }
}

/// A bone by its own name, by its standard human name, or by either without regard to case.
pub fn find_bone(a: &Armature, name: &str) -> Result<usize> {
    if let Some(i) = a.bones.get_index_of(name) {
        return Ok(i);
    }
    let roles = roles_of(a);
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let want = plain(name);
    let by_role = roles.iter().find(|(r, _)| plain(r) == want).map(|(_, b)| b);
    by_role.or_else(|| a.bones.keys().find(|b| plain(b) == want)).and_then(|b| a.bones.get_index_of(b)).ok_or_else(|| Error::not_found("bone", name, a.bones.keys().chain(roles.keys()).map(|k| &**k).collect::<IndexSet<_>>()))
}

/// The human bone map; guessed from the bone names when the armature has none.
pub fn roles_of(a: &Armature) -> IndexMap<String, String> {
    if a.humanoid.is_empty() { guess_roles(a) } else { a.humanoid.clone() }
}
/// Recognise the usual names: Mixamo, Unreal, Rigify, VRM, plain English.
pub fn guess_roles(a: &Armature) -> IndexMap<String, String> {
    let mut found: IndexMap<&'static str, String> = IndexMap::new();
    let depth = |n: &str| {
        let (mut d, mut b) = (0, a.bones.get(n));
        while let Some(p) = b.and_then(|b| b.parent.as_ref()).filter(|_| d < a.bones.len()) {
            (d, b) = (d + 1, a.bones.get(p));
        }
        d
    };
    let mut order: Vec<&String> = a.bones.keys().collect();
    order.sort_by_cached_key(|n| depth(n));
    // side and bare name: "mixamorig:LeftForeArm" -> (left, "forearm")
    let split = |n: &str| -> (Option<bool>, String) {
        let n = n.rsplit(':').next().unwrap_or(n);
        let other = other_side(n);
        let mut bare = n.to_string();
        let mut left = None;
        if let Some(o) = &other {
            let at = n.char_indices().zip(o.chars()).find(|((_, a), b)| a != b).map_or(0, |((i, _), _)| i);
            left = Some(n[at..].to_lowercase().starts_with('l'));
            let word = if left == Some(true) { "left" } else { "right" };
            let len = if n[at..].to_lowercase().starts_with(word) { word.len() } else { 1 };
            bare.replace_range(at..at + len, "");
        } else if let Some(rest) = n.strip_prefix(['l', 'r']).filter(|r| r.starts_with(char::is_uppercase)) {
            // rShldr, lThigh
            left = Some(n.starts_with('l'));
            bare = rest.into();
        }
        let bare: String = bare.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect();
        let bare = ["jbipc", "jbip", "jadj", "bip", "def", "org", "valvebiped"].iter().find_map(|p| bare.strip_prefix(p)).unwrap_or(&bare).to_string();
        (left, bare)
    };
    let names: Vec<(&String, Option<bool>, String)> = order.into_iter().map(|n| { let (l, b) = split(n); (n, l, b) }).collect();
    let has = |b: &[&str]| names.iter().any(|(.., n)| b.contains(&&**n));
    let fore = has(&["forearm", "lowerarm"]);
    let thigh = has(&["thigh", "upleg", "upperleg"]);
    // files of old recorders: collar, shoulder, elbow, wrist
    let jointed = has(&["collar"]) && has(&["elbow"]) && !fore;
    let mut spine: Vec<&String> = vec![];
    let mut fingers: IndexMap<(bool, &str), Vec<&String>> = IndexMap::new();
    for (n, left, bare) in &names {
        let side = |l: &'static str, r: &'static str| left.map(|x| if x { l } else { r });
        let role = match &**bare {
            "hip" if left.is_some() => side("leftUpperLeg", "rightUpperLeg"),
            "hips" | "hip" | "pelvis" => Some("hips"),
            "neck" => Some("neck"),
            "head" => Some("head"),
            "jaw" => Some("jaw"),
            "spine" | "chest" | "upperchest" | "torso" | "breastbone" | "abdomen" if left.is_none() => {
                spine.push(n);
                None
            }
            "shoulder" if jointed => side("leftUpperArm", "rightUpperArm"),
            "shoulder" | "clavicle" | "collar" | "collarbone" => side("leftShoulder", "rightShoulder"),
            "upperarm" | "uparm" | "shldr" => side("leftUpperArm", "rightUpperArm"),
            "arm" if fore => side("leftUpperArm", "rightUpperArm"),
            "forearm" | "lowerarm" | "elbow" => side("leftLowerArm", "rightLowerArm"),
            "hand" | "wrist" => side("leftHand", "rightHand"),
            "thigh" | "upleg" | "upperleg" => side("leftUpperLeg", "rightUpperLeg"),
            "leg" if thigh => side("leftLowerLeg", "rightLowerLeg"),
            "shin" | "calf" | "lowerleg" | "knee" => side("leftLowerLeg", "rightLowerLeg"),
            "foot" | "ankle" => side("leftFoot", "rightFoot"),
            "toe" | "toes" | "toebase" | "ball" => side("leftToes", "rightToes"),
            "eye" => side("leftEye", "rightEye"),
            b => {
                let f = [("thumb", "Thumb"), ("index", "Index"), ("middle", "Middle"), ("ring", "Ring"), ("little", "Little"), ("pinky", "Little"), ("mid", "Middle")];
                if let (Some((_, f)), Some(l)) = (f.iter().find(|(k, _)| b.contains(k)).filter(|_| !b.contains("palm") && !b.contains("metacarpal")), left) {
                    fingers.entry((*l, f)).or_default().push(n);
                }
                None
            }
        };
        if let Some(r) = role {
            found.entry(r).or_insert_with(|| n.to_string());
        }
    }
    // Rigify has no hips: its lowest spine bone carries the legs
    if !found.contains_key("hips") && spine.len() > 1 {
        found.insert("hips", spine.remove(0).clone());
    }
    let s = &spine;
    for (r, n) in match s.len() { 0 => vec![], 1 => vec![("spine", s[0])], 2 => vec![("spine", s[0]), ("chest", s[1])], n => vec![("spine", s[0]), ("chest", s[n / 2]), ("upperChest", s[n - 1])] } {
        found.insert(r, n.clone());
    }
    let mut out: IndexMap<String, String> = found.into_iter().map(|(r, b)| (r.to_string(), b)).collect();
    for ((left, f), bones) in fingers {
        let parts = if f == "Thumb" { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
        for (p, b) in parts.iter().zip(&bones) {
            out.insert(format!("{}{f}{p}", if left { "left" } else { "right" }), b.to_string());
        }
    }
    out.sort_by_cached_key(|r, _| HUMAN_BONES.iter().position(|h| h == r));
    // a few chance hits are no human
    if ["hips", "head", "leftUpperArm", "leftUpperLeg"].iter().filter(|r| out.contains_key(**r)).count() < 3 { IndexMap::new() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bones_are_known_by_their_usual_names() {
        let thigh = |names: &[&str]| {
            let mut a = Armature::default();
            for n in names { a.bones.insert(n.to_string(), Bone::default()); }
            let r = guess_roles(&a);
            ["hips", "leftUpperArm", "leftLowerArm", "leftHand", "rightUpperLeg", "rightLowerLeg"].map(|k| r.get(k).cloned().unwrap_or_default())
        };
        assert_eq!(thigh(&["hip", "abdomen", "head", "lCollar", "lShldr", "lForeArm", "lHand", "rButtock", "rThigh", "rShin"]), ["hip", "lShldr", "lForeArm", "lHand", "rThigh", "rShin"]);
        assert_eq!(thigh(&["Hips", "Chest", "Head", "LeftCollar", "LeftShoulder", "LeftElbow", "LeftWrist", "RightHip", "RightKnee"]), ["Hips", "LeftShoulder", "LeftElbow", "LeftWrist", "RightHip", "RightKnee"]);
        assert_eq!(thigh(&["mixamorig:Hips", "mixamorig:Head", "mixamorig:LeftShoulder", "mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand", "mixamorig:RightUpLeg", "mixamorig:RightLeg"]), ["Hips", "LeftArm", "LeftForeArm", "LeftHand", "RightUpLeg", "RightLeg"].map(|n| format!("mixamorig:{n}")));
    }
}
