//! Left and right: names of partner bones, and what turns and moves become in the mirror.

use genga_core::*;
use genga_eval::Skeleton;

/// "Hand.L" -> "Hand.R", "LeftArm" -> "RightArm". `None` for names without a side.
pub fn other_side(name: &str) -> Option<String> {
    for (a, b) in [("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")] {
        for (a, b) in [(a, b), (b, a)] {
            if let Some(i) = name.find(a) {
                // "bright" and "BRIGHT" have no side, "armRight" has
                let camel = a.starts_with(char::is_uppercase) && a.ends_with(char::is_lowercase);
                if camel || !name[..i].ends_with(char::is_alphabetic) {
                    return Some(format!("{}{b}{}", &name[..i], &name[i + a.len()..]));
                }
            }
        }
    }
    // a single letter between separators or at an end: "Hand.L", "hand_l", "L_Hand", "Hand.L.001"
    let is_sep = |c: Option<char>| c.is_none_or(|c| matches!(c, '.' | '_' | '-' | ' ' | ':'));
    let chars: Vec<char> = name.chars().collect();
    for (i, c) in chars.iter().enumerate().rev() {
        let to = match c {
            'L' => 'R',
            'R' => 'L',
            'l' => 'r',
            'r' => 'l',
            _ => continue,
        };
        let (before, after) = (i.checked_sub(1).map(|i| chars[i]), chars.get(i + 1).copied());
        if chars.len() > 1 && is_sep(before) && is_sep(after) {
            let mut out = chars.clone();
            out[i] = to;
            return Some(out.into_iter().collect());
        }
    }
    None
}

/// The partner of each bone: by the human bone map, then by name; bones in the middle are their own.
pub fn partners(a: &Armature) -> Vec<usize> {
    a.bones
        .keys()
        .enumerate()
        .map(|(i, n)| {
            let by_role = a.humanoid.iter().find(|(_, b)| *b == n).and_then(|(role, _)| a.humanoid.get(&other_side(role)?)).and_then(|b| a.bones.get_index_of(b));
            by_role.or_else(|| other_side(n).and_then(|o| a.bones.get_index_of(&o))).unwrap_or(i)
        })
        .collect()
}

/// A turn in the axes of bone `from` -> its mirror image in the axes of bone `to`: q' = a * mirror(q) * a^-1.
pub fn mirror_turn(s: &Skeleton, from: usize, to: usize, q: Quat) -> Quat {
    let (a, b) = (rest_turn(s, from), rest_turn(s, to));
    let world = a * q * a.inverse();
    (b.inverse() * Quat::from_xyzw(world.x, -world.y, -world.z, world.w) * b).normalize()
}
pub fn mirror_move(s: &Skeleton, from: usize, to: usize, v: Vec3) -> Vec3 {
    let w = rest_turn(s, from) * v;
    rest_turn(s, to).inverse() * vec3(-w.x, w.y, w.z)
}
pub fn rest_turn(s: &Skeleton, bone: usize) -> Quat {
    Quat::from_mat3a(&s.rest(bone).matrix3).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_names() {
        for (a, b) in [("Hand.L", "Hand.R"), ("hand_r", "hand_l"), ("LeftUpperArm", "RightUpperArm"), ("mixamorig:RightHand", "mixamorig:LeftHand"), ("leftHand", "rightHand"), ("J_Bip_L_Hand", "J_Bip_R_Hand"), ("Hand.L.001", "Hand.R.001"), ("L Hand", "R Hand")] {
            assert_eq!(other_side(a).as_deref(), Some(b));
            assert_eq!(other_side(b).as_deref(), Some(a));
        }
        for n in ["Head", "Spine", "Bright", "L", "Leg", "Bone.001", "copyright"] {
            assert_eq!(other_side(n), None, "{n}");
        }
    }
}
