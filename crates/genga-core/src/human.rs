//! The human skeleton of Godot 4 (`SkeletonProfileHumanoid`): names, parents and how each bone lies at rest.
//! A figure whose bones follow this table shares its movements with every other one in Godot, without a setting.

use crate::*;

/// One bone of Godot's human skeleton.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanBone {
    /// as in [`HUMAN_BONES`]; "root" for the bone below all others
    pub role: &'static str,
    /// Godot's name for it
    pub godot: &'static str,
    /// Godot's name of its parent, "" for the root
    pub parent: &'static str,
    /// The bone's own Y axis (along the bone) in the reference pose: arms straight out to the sides, palms down,
    /// feet to the front. Z up, the figure looks to -Y, its left is +X.
    pub y: [f32; 3],
    /// the bone's own Z axis in the same pose: a positive turn around X takes the tail there and bends the joint like a muscle
    pub z: [f32; 3],
}
impl HumanBone {
    /// Bone space -> space of the figure, in the reference pose.
    pub fn rotation(&self) -> Quat {
        let y = Vec3::from(self.y).normalize();
        let z = Vec3::from(self.z);
        let z = (z - y * z.dot(y)).normalize();
        Quat::from_mat3(&Mat3::from_cols(y.cross(z), y, z))
    }
}
const fn bone(role: &'static str, godot: &'static str, parent: &'static str, y: [f32; 3], z: [f32; 3]) -> HumanBone {
    HumanBone { role, godot, parent, y, z }
}

/// Parents come before their children.
pub const GODOT_HUMAN: &[HumanBone] = &[
    bone("root", "Root", "", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("hips", "Hips", "Root", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("spine", "Spine", "Hips", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("chest", "Chest", "Spine", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("upperChest", "UpperChest", "Chest", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("neck", "Neck", "UpperChest", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("head", "Head", "Neck", [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
    bone("leftEye", "LeftEye", "Head", [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightEye", "RightEye", "Head", [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
    bone("jaw", "Jaw", "Head", [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    bone("leftShoulder", "LeftShoulder", "UpperChest", [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    bone("leftUpperArm", "LeftUpperArm", "LeftShoulder", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftLowerArm", "LeftLowerArm", "LeftUpperArm", [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
    bone("leftHand", "LeftHand", "LeftLowerArm", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftThumbMetacarpal", "LeftThumbMetacarpal", "LeftHand", [0.816, -0.577, 0.0], [0.577, 0.816, 0.0]),
    bone("leftThumbProximal", "LeftThumbProximal", "LeftThumbMetacarpal", [0.816, -0.577, 0.0], [0.577, 0.816, 0.0]),
    bone("leftThumbDistal", "LeftThumbDistal", "LeftThumbProximal", [0.816, -0.577, 0.0], [0.577, 0.816, 0.0]),
    bone("leftIndexProximal", "LeftIndexProximal", "LeftHand", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftIndexIntermediate", "LeftIndexIntermediate", "LeftIndexProximal", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftIndexDistal", "LeftIndexDistal", "LeftIndexIntermediate", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftMiddleProximal", "LeftMiddleProximal", "LeftHand", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftMiddleIntermediate", "LeftMiddleIntermediate", "LeftMiddleProximal", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftMiddleDistal", "LeftMiddleDistal", "LeftMiddleIntermediate", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftRingProximal", "LeftRingProximal", "LeftHand", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftRingIntermediate", "LeftRingIntermediate", "LeftRingProximal", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftRingDistal", "LeftRingDistal", "LeftRingIntermediate", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftLittleProximal", "LeftLittleProximal", "LeftHand", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftLittleIntermediate", "LeftLittleIntermediate", "LeftLittleProximal", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftLittleDistal", "LeftLittleDistal", "LeftLittleIntermediate", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightShoulder", "RightShoulder", "UpperChest", [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    bone("rightUpperArm", "RightUpperArm", "RightShoulder", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightLowerArm", "RightLowerArm", "RightUpperArm", [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
    bone("rightHand", "RightHand", "RightLowerArm", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightThumbMetacarpal", "RightThumbMetacarpal", "RightHand", [-0.816, -0.577, 0.0], [-0.577, 0.816, 0.0]),
    bone("rightThumbProximal", "RightThumbProximal", "RightThumbMetacarpal", [-0.816, -0.577, 0.0], [-0.577, 0.816, 0.0]),
    bone("rightThumbDistal", "RightThumbDistal", "RightThumbProximal", [-0.816, -0.577, 0.0], [-0.577, 0.816, 0.0]),
    bone("rightIndexProximal", "RightIndexProximal", "RightHand", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightIndexIntermediate", "RightIndexIntermediate", "RightIndexProximal", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightIndexDistal", "RightIndexDistal", "RightIndexIntermediate", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightMiddleProximal", "RightMiddleProximal", "RightHand", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightMiddleIntermediate", "RightMiddleIntermediate", "RightMiddleProximal", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightMiddleDistal", "RightMiddleDistal", "RightMiddleIntermediate", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightRingProximal", "RightRingProximal", "RightHand", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightRingIntermediate", "RightRingIntermediate", "RightRingProximal", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightRingDistal", "RightRingDistal", "RightRingIntermediate", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightLittleProximal", "RightLittleProximal", "RightHand", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightLittleIntermediate", "RightLittleIntermediate", "RightLittleProximal", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightLittleDistal", "RightLittleDistal", "RightLittleIntermediate", [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
    bone("leftUpperLeg", "LeftUpperLeg", "Hips", [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
    bone("leftLowerLeg", "LeftLowerLeg", "LeftUpperLeg", [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    bone("leftFoot", "LeftFoot", "LeftLowerLeg", [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    bone("leftToes", "LeftToes", "LeftFoot", [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
    bone("rightUpperLeg", "RightUpperLeg", "Hips", [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
    bone("rightLowerLeg", "RightLowerLeg", "RightUpperLeg", [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    bone("rightFoot", "RightFoot", "RightLowerLeg", [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    bone("rightToes", "RightToes", "RightFoot", [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
];

/// The bone that plays `role`, one of [`HUMAN_BONES`] or "root".
pub fn godot_human(role: &str) -> Option<&'static HumanBone> {
    GODOT_HUMAN.iter().find(|b| b.role == role)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_table_is_whole() {
        assert_eq!(GODOT_HUMAN.len(), 56);
        for (i, b) in GODOT_HUMAN.iter().enumerate() {
            assert!(b.role == "root" || HUMAN_BONES.contains(&b.role), "{}", b.role);
            assert!(b.parent.is_empty() == (i == 0) && (i == 0 || GODOT_HUMAN[..i].iter().any(|p| p.godot == b.parent)), "{}", b.godot);
            let (y, z) = (Vec3::from(b.y), Vec3::from(b.z));
            assert!((y.length() - 1.0).abs() < 2e-3 && (z.length() - 1.0).abs() < 2e-3 && y.dot(z).abs() < 2e-3, "{}", b.godot);
            // left and right are mirror images
            if let Some(o) = b.role.strip_prefix("left").and_then(|n| godot_human(&format!("right{n}"))) {
                assert!(Vec3::from(o.y).abs_diff_eq(y * vec3(-1.0, 1.0, 1.0), 2e-3) && Vec3::from(o.z).abs_diff_eq(z * vec3(-1.0, 1.0, 1.0), 2e-3), "{}", b.godot);
            }
        }
        for h in HUMAN_BONES {
            assert!(godot_human(h).is_some(), "{h}");
        }
        // a positive turn around X bends the elbow to the front and the knee to the back
        let bent = |r: &str| { let q = godot_human(r).unwrap().rotation(); q * Quat::from_rotation_x(0.5) * Vec3::Y };
        assert!(bent("leftLowerArm").y < -0.4 && bent("rightLowerLeg").y > 0.4 && bent("leftUpperLeg").y < -0.4);
    }
}
