//! Finding the standard human bones in any skeleton by the names of its bones: Mixamo, Blender and
//! Rigify, 3ds Max Biped, Unreal, Unity, VRoid, Character Creator, Source, MikuMikuDance.

use genga_core::*;

/// Fill in [`Armature::humanoid`] from bone names, if the skeleton is clearly a person.
pub fn name_bones(a: &mut Armature) {
    let names: Vec<&str> = a.bones.keys().map(|n| &**n).collect();
    let found = guess(&names, |i| a.bones[i].parent.as_ref().and_then(|p| a.bones.get_index_of(p)));
    if is_complete(&found) {
        a.humanoid = found.into_iter().map(|(b, i)| (b, names[i].to_string())).collect();
    }
}

/// Is this enough of a body to walk and wave?
pub fn is_complete(found: &IndexMap<String, usize>) -> bool {
    ["hips", "leftUpperLeg", "rightUpperLeg", "leftLowerLeg", "rightLowerLeg", "leftUpperArm", "rightUpperArm", "leftLowerArm", "rightLowerArm"].iter().all(|b| found.contains_key(*b)) && (found.contains_key("head") || found.contains_key("neck"))
}

/// The bones a human bone leads to, best first: a spine goes to the chest, not to a breast.
pub fn next_bone(b: &str) -> Option<Vec<String>> {
    let v: &[&str] = match b {
        "hips" => &["spine", "chest", "upperChest", "neck", "head"],
        "spine" => &["chest", "upperChest", "neck", "head"],
        "chest" => &["upperChest", "neck", "head"],
        "upperChest" => &["neck", "head"],
        "neck" => &["head"],
        _ => {
            let (side, rest) = if let Some(r) = b.strip_prefix("left") { ("left", r) } else { ("right", b.strip_prefix("right")?) };
            let next = match rest {
                "Shoulder" => "UpperArm",
                "UpperArm" => "LowerArm",
                "LowerArm" => "Hand",
                "Hand" => "MiddleProximal",
                "UpperLeg" => "LowerLeg",
                "LowerLeg" => "Foot",
                "Foot" => "Toes",
                "ThumbMetacarpal" => "ThumbProximal",
                "ThumbProximal" => "ThumbDistal",
                r => {
                    let f = r.strip_suffix("Proximal").map(|f| format!("{side}{f}Intermediate")).or_else(|| r.strip_suffix("Intermediate").map(|f| format!("{side}{f}Distal")));
                    return Some(vec![f?]);
                }
            };
            return Some(vec![format!("{side}{next}")]);
        }
    };
    Some(v.iter().map(|s| s.to_string()).collect())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Hips,
    Spine,
    Chest,
    Neck,
    Head,
    Shoulder,
    /// "arm": the upper arm, unless there is a separate upper arm
    Arm,
    UpperArm,
    LowerArm,
    Hand,
    /// "leg": the lower leg when there is an upper one (Mixamo), else the upper leg
    Leg,
    UpperLeg,
    LowerLeg,
    Foot,
    Toes,
    Eye,
    Jaw,
    /// finger 0..5 from the thumb
    Finger(u8),
}

/// Lower-case words of a name: "mixamorig:LeftUpLeg1" -> ["left", "up", "leg", "1"].
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut last = ' ';
    for c in name.chars() {
        let kind = |c: char| if c.is_ascii_digit() { 2 } else if c.is_alphabetic() { 1 } else { 0 };
        let split = kind(c) != kind(last) || (c.is_uppercase() && last.is_lowercase());
        if kind(c) != 0 {
            if split || out.is_empty() {
                out.push(String::new());
            }
            out.last_mut().unwrap().extend(c.to_lowercase());
        }
        last = c;
    }
    out
}

fn japanese(name: &str) -> Option<(Option<bool>, Part)> {
    let (side, rest) = match name.chars().next()? {
        '左' => (Some(true), &name[3..]),
        '右' => (Some(false), &name[3..]),
        _ => (None, name),
    };
    let p = match rest {
        "下半身" => Part::Hips,
        "上半身" => Part::Spine,
        "上半身2" | "上半身２" => Part::Chest,
        "首" => Part::Neck,
        "頭" => Part::Head,
        "肩" => Part::Shoulder,
        "腕" => Part::UpperArm,
        "ひじ" | "肘" => Part::LowerArm,
        "手首" => Part::Hand,
        "足" => Part::UpperLeg,
        "ひざ" | "膝" => Part::LowerLeg,
        "足首" => Part::Foot,
        "つま先" | "足先EX" => Part::Toes,
        "目" => Part::Eye,
        r => {
            let f = ["親指", "人指", "中指", "薬指", "小指"].iter().position(|f| r.starts_with(f)).or(r.starts_with("人差指").then_some(1))?;
            Part::Finger(f as u8)
        }
    };
    Some((side, p))
}

/// Side (left = true) and body part.
fn read(name: &str) -> Option<(Option<bool>, Part)> {
    let last = name.rsplit([':', '|']).next().unwrap_or(name);
    if let Some(j) = japanese(last) {
        return Some(j);
    }
    let w = words(last);
    let has = |s: &str| w.iter().any(|x| x == s);
    const HELPERS: &[&str] = &["twist", "roll", "ik", "fk", "pole", "target", "end", "nub", "ctrl", "control", "helper", "mch", "org", "tweak", "top", "socket", "attach", "weapon", "cloth", "skirt", "hair", "breast", "bust", "muscle", "correct", "volume", "sub", "vis", "effector", "dummy"];
    if w.iter().any(|x| HELPERS.contains(&&**x)) {
        return None;
    }
    let mut side = if has("l") || has("left") || has("lft") { Some(true) } else if has("r") || has("right") || has("rgt") { Some(false) } else { None };
    // sides glued to the word: "lThigh" splits by itself, "larm" and "rightarm" do not
    let mut joined: String = w.iter().filter(|x| !matches!(&***x, "l" | "r" | "left" | "right" | "lft" | "rgt" | "bip" | "bone" | "def" | "j" | "c" | "b" | "jnt" | "joint" | "cc" | "base" | "character" | "valve" | "biped" | "sec" | "rig" | "bn" | "skel") && x.parse::<u32>().is_err()).cloned().collect();
    if side.is_none() {
        for (s, v) in [("left", true), ("right", false)] {
            if let Some(r) = joined.strip_prefix(s).or_else(|| joined.strip_suffix(s)).map(str::to_string) {
                (joined, side) = (r, Some(v));
            }
        }
    }
    let part = match &*joined {
        "hips" | "hip" | "pelvis" | "waisthips" => Part::Hips,
        "spine" | "abdomen" | "waist" | "torso" | "stomach" | "spinelower" | "lowerspine" | "back" => Part::Spine,
        "chest" | "upperchest" | "ribcage" | "ribs" | "spineupper" | "upperspine" | "chestlower" | "chestupper" => Part::Chest,
        "neck" | "necktwist" | "necklower" | "neckupper" => Part::Neck,
        "head" => Part::Head,
        "shoulder" | "clavicle" | "collar" | "collarbone" => Part::Shoulder,
        "arm" => Part::Arm,
        "upperarm" | "uparm" | "armupper" | "shldr" | "shldrbend" | "bicep" | "humerus" => Part::UpperArm,
        "forearm" | "lowerarm" | "lowarm" | "armlower" | "elbow" | "forearmbend" | "farm" => Part::LowerArm,
        "hand" | "wrist" | "palm" => Part::Hand,
        "leg" => Part::Leg,
        "upperleg" | "upleg" | "thigh" | "legupper" | "thighbend" | "femur" => Part::UpperLeg,
        "lowerleg" | "lowleg" | "leglower" | "calf" | "shin" | "knee" | "shank" => Part::LowerLeg,
        "foot" | "ankle" => Part::Foot,
        "toe" | "toes" | "toebase" | "ball" | "football" => Part::Toes,
        "eye" | "eyeball" | "faceeye" | "adjfaceeye" => Part::Eye,
        "jaw" | "jawbone" => Part::Jaw,
        j => {
            let f = ["thumb", "index", "middle", "ring", "little"].iter().position(|f| j.contains(f)).or(j.contains("pinky").then_some(4)).or(j.contains("pinkie").then_some(4)).or(j.contains("mid").then_some(2))?;
            let rest = j.replace("hand", "").replace("finger", "").replace("phalanges", "").replace("carpal", "metacarpal").replace("metameta", "meta");
            // only names that are about a finger and nothing else
            let known = ["thumb", "index", "middle", "mid", "ring", "little", "pinky", "pinkie", "proximal", "intermediate", "distal", "metacarpal", "f"];
            let mut left = rest;
            for k in known {
                left = left.replacen(k, "", 1);
            }
            if left.len() > 1 {
                return None;
            }
            Part::Finger(f as u8)
        }
    };
    Some((side, part))
}

/// Standard bone -> position in `names`. `parent` gives the position of a bone's parent.
pub fn guess(names: &[&str], parent: impl Fn(usize) -> Option<usize>) -> IndexMap<String, usize> {
    if names.len() > 5000 {
        return IndexMap::new();
    }
    let parts: Vec<Option<(Option<bool>, Part)>> = names.iter().map(|n| read(n)).collect();
    let parents: Vec<Option<usize>> = (0..names.len()).map(&parent).collect();
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = parents[i].filter(|_| d < names.len()) {
            (i, d) = (p, d + 1);
        }
        d
    };
    let above = |mut i: usize, a: usize| {
        let mut steps = 0;
        while let Some(p) = parents[i].filter(|_| steps < names.len()) {
            if p == a {
                return true;
            }
            (i, steps) = (p, steps + 1);
        }
        false
    };
    let all = |side: Option<bool>, p: Part| -> Vec<usize> {
        let mut v: Vec<usize> = (0..names.len()).filter(|i| parts[*i] == Some((side, p))).collect();
        v.sort_by_key(|i| depth(*i));
        v
    };
    let mut out: IndexMap<String, usize> = IndexMap::new();
    let set = |out: &mut IndexMap<String, usize>, b: &str, i: Option<&usize>| {
        if let Some(i) = i {
            out.insert(b.into(), *i);
        }
    };
    set(&mut out, "hips", all(None, Part::Hips).first());
    let trunk: Vec<usize> = {
        let mut v = all(None, Part::Spine);
        v.extend(all(None, Part::Chest));
        v.sort_by_key(|i| depth(*i));
        // one line only
        let mut line: Vec<usize> = vec![];
        for i in v {
            if line.last().is_none_or(|l| above(i, *l)) {
                line.push(i);
            }
        }
        line
    };
    match &trunk[..] {
        [] => {}
        [a] => set(&mut out, "spine", Some(a)),
        [a, b] => {
            set(&mut out, "spine", Some(a));
            set(&mut out, "chest", Some(b));
        }
        [a, mid @ .., z] => {
            set(&mut out, "spine", Some(a));
            set(&mut out, "chest", mid.get((mid.len() - 1) / 2));
            set(&mut out, "upperChest", Some(z));
        }
    }
    set(&mut out, "neck", all(None, Part::Neck).first());
    set(&mut out, "head", all(None, Part::Head).first());
    set(&mut out, "jaw", all(None, Part::Jaw).first());
    for (side, s) in [(true, "left"), (false, "right")] {
        let get = |p: Part| all(Some(side), p);
        let mut put = |b: &str, i: Option<&usize>| set(&mut out, &format!("{s}{b}"), i);
        put("Eye", get(Part::Eye).first());
        put("Shoulder", get(Part::Shoulder).first());
        let (arm, upper, lower) = (get(Part::Arm), get(Part::UpperArm), get(Part::LowerArm));
        // "arm" twice in a line is upper and lower arm
        put("UpperArm", upper.first().or(arm.first()));
        put("LowerArm", lower.first().or(if upper.is_empty() { arm.get(1) } else { arm.first() }));
        put("Hand", get(Part::Hand).first());
        let (leg, upper, lower) = (get(Part::Leg), get(Part::UpperLeg), get(Part::LowerLeg));
        put("UpperLeg", upper.first().or(leg.first()));
        put("LowerLeg", lower.first().or(if upper.is_empty() { leg.get(1) } else { leg.first() }));
        put("Foot", get(Part::Foot).first());
        put("Toes", get(Part::Toes).first());
        for (f, finger) in ["Thumb", "Index", "Middle", "Ring", "Little"].iter().enumerate() {
            let mut v = get(Part::Finger(f as u8));
            let joints: [&str; 3] = if f == 0 { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
            // a bone inside the palm comes first in some rigs
            if v.len() > 3 {
                v.remove(0);
            }
            for (j, i) in joints.iter().zip(&v) {
                put(&format!("{finger}{j}"), Some(i));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chain(names: &[&str], parents: &[i32]) -> IndexMap<String, usize> {
        guess(names, |i| usize::try_from(parents[i]).ok())
    }
    #[test]
    fn mixamo_names() {
        let n = ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head", "mixamorig:HeadTop_End", "mixamorig:LeftShoulder", "mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand", "mixamorig:LeftHandIndex1", "mixamorig:LeftHandIndex2", "mixamorig:LeftHandIndex3", "mixamorig:LeftHandIndex4", "mixamorig:RightUpLeg", "mixamorig:RightLeg", "mixamorig:RightFoot", "mixamorig:RightToeBase"];
        let g = chain(&n, &[-1, 0, 1, 2, 3, 4, 5, 3, 7, 8, 9, 10, 11, 12, 13, 0, 15, 16, 17]);
        let want = [("hips", 0), ("spine", 1), ("chest", 2), ("upperChest", 3), ("neck", 4), ("head", 5), ("leftShoulder", 7), ("leftUpperArm", 8), ("leftLowerArm", 9), ("leftHand", 10), ("rightUpperLeg", 15), ("rightLowerLeg", 16), ("rightFoot", 17), ("rightToes", 18)];
        for (b, i) in want {
            assert_eq!(g.get(b), Some(&i), "{b}");
        }
    }
    #[test]
    fn other_families() {
        for (name, want) in [
            ("Bip001 L Thigh", (Some(true), Part::UpperLeg)), ("Bip01 R UpperArm", (Some(false), Part::UpperArm)), ("upperarm_l", (Some(true), Part::UpperArm)), ("calf_r", (Some(false), Part::LowerLeg)),
            ("DEF-forearm.L", (Some(true), Part::LowerArm)), ("thigh.R", (Some(false), Part::UpperLeg)), ("J_Bip_L_LowerArm", (Some(true), Part::LowerArm)), ("CC_Base_L_Clavicle", (Some(true), Part::Shoulder)),
            ("左ひじ", (Some(true), Part::LowerArm)), ("右人指１", (Some(false), Part::Finger(1))), ("f_index.01.L", (Some(true), Part::Finger(1))), ("index_01_r", (Some(false), Part::Finger(1))),
            ("ball_l", (Some(true), Part::Toes)), ("LeftHandPinky2", (Some(true), Part::Finger(4))), ("spine_02", (None, Part::Spine)), ("Pelvis", (None, Part::Hips)), ("ValveBiped.Bip01_Spine", (None, Part::Spine)),
            ("J_Bip_C_UpperChest", (None, Part::Chest)), ("J_Adj_L_FaceEye", (Some(true), Part::Eye)),
        ] {
            assert_eq!(read(name), Some(want), "{name}");
        }
        for name in ["thigh_twist_01_l", "LeftFootIK", "Hair_01", "Sword", "ik_hand_gun", "HeadTop_End", "J_Sec_L_Bust1", "Springs"] {
            assert_eq!(read(name), None, "{name}");
        }
    }
    #[test]
    fn next_bones_follow_the_limb() {
        assert_eq!(next_bone("leftHand").unwrap(), ["leftMiddleProximal"]);
        assert_eq!(next_bone("rightIndexProximal").unwrap(), ["rightIndexIntermediate"]);
        assert_eq!(next_bone("leftIndexDistal"), None);
    }
}
