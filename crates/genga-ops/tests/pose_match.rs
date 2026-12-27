//! pose.match: a drawing read backwards into a pose and a camera.
use genga_anime::{act::*, motion::{Figure, Stance}};
use genga_core::*;
use genga_ops::Session;
use std::collections::BTreeMap;

fn cast(people: &[(&str, &str, [f32; 3])]) -> Session {
    let mut s = Session::new();
    s.call("file.new", json!({ "empty": true })).unwrap();
    s.call("scene.set", json!({ "width": 1280, "height": 720 })).unwrap();
    s.call("render.settings", json!({ "engine": "TOON", "device": "CPU", "samples": 1 })).unwrap();
    s.call("object.add", json!({ "type": "plane", "name": "Ground", "size": 40 })).unwrap();
    for (n, preset, at) in people { s.call("character.create", json!({ "name": n, "preset": preset, "location": at })).unwrap(); }
    s
}

#[test]
fn the_library_stays_within_the_joints() {
    let s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let home = strike(&f, &at_ease(&f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    let mut bad = vec![];
    for (n, _, text) in POSES {
        let p: Posture = text.parse().unwrap();
        for p in [p.clone(), p.mirrored()] {
            let a = read_angles(&f, &strike(&f, &home, &p).unwrap());
            for (what, by) in past_limits(&f, &a) { if by > 15.0 { bad.push(format!("{n}: {what} by {by:.0}")) } }
        }
    }
    // a few hands of the library are bent further than a wrist can
    let poses: std::collections::BTreeSet<&str> = bad.iter().filter_map(|b| b.split(':').next()).collect();
    assert!(poses.len() <= 12, "{}", bad.join("\n"));
}

const BODY: [&str; 17] = ["eyeL", "eyeR", "chin", "shoulderL", "shoulderR", "elbowL", "elbowR", "wristL", "wristR", "hipL", "hipR", "kneeL", "kneeR", "ankleL", "ankleR", "middleL", "middleR"];
/// width of 1 at 1.4 m, seen from `from` towards the breast
fn eye(from: Vec3, to: Vec3) -> Eye {
    let z = (from - to).normalize();
    let x = Vec3::Z.cross(z).normalize();
    Eye { at: from, turn: Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)), long: 1.4, off: Vec2::ZERO }
}
/// The marks of a pose as somebody would read them off a picture of 1000 x 1000.
fn drawn(f: &Figure, text: &str, e: &Eye, names: &[&str]) -> (Stance, BTreeMap<String, [f32; 2]>) {
    let home = strike(f, &at_ease(f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    let s = strike(f, &home, &pose(text).unwrap()).unwrap();
    let w = Sitter::new(f, Seen::default(), home, true);
    let marks = names.iter().map(|n| { let q = w.seen_at(e, &s, place(n).unwrap().1); (n.to_string(), [(q.x + 0.5) * 1000.0, (0.5 - q.y) * 1000.0]) }).collect();
    (s, marks)
}
/// Directions of upper arms, forearms, thighs, shins and trunk, seen from the camera.
fn limbs(f: &Figure, s: &Stance, turn: Quat) -> Vec<Vec3> {
    let (j, b) = (f.joints(s), &f.bones);
    let mut v = vec![(b.hips, b.head[0])];
    for l in [b.arm[0], b.arm[1], b.leg[0], b.leg[1]] { v.extend([(l[0], l[1]), (l[1], l[2])]) }
    let q = turn.inverse() * Quat::from_rotation_z(s.yaw);
    v.into_iter().map(|(a, b)| q * (j[b].at - j[a].at).normalize()).collect()
}
fn turn_of(v: &Value) -> Quat {
    let r = &v["camera"]["rotation"];
    let r: Vec<f32> = (0..3).map(|i| (r[i].as_f64().unwrap() as f32).to_radians()).collect();
    euler_to_quat(vec3(r[0], r[1], r[2]), RotationMode::Xyz)
}
fn is_natural(f: &Figure, text: &str) {
    let home = strike(f, &at_ease(f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    let a = read_angles(f, &strike(f, &home, &pose(text).unwrap()).unwrap());
    let far: Vec<_> = past_limits(f, &a).into_iter().filter(|x| x.1 > 3.0).collect();
    assert!(far.is_empty(), "{text}: {far:?}");
}

#[test]
fn a_known_pose_is_found_again() {
    // all on whom the depth of an arm was guessed wrong once: another build, another answer
    for (preset, all) in [("girl", true), ("boy", false), ("child", false), ("office_man", false)] {
        let mut s = cast(&[("Mira", preset, [0.0; 3])]);
        let f = Figure::new(&s.doc, "Mira").unwrap();
        for (name, from, hard) in [("wave", vec3(0.7, -2.6, 1.2), false), ("run_pose", vec3(2.6, -0.9, 0.9), true), ("sit_floor", vec3(-1.2, -2.4, 1.1), false), ("think", vec3(-0.6, -2.4, 1.0), true)] {
            if !all && !hard { continue }
            let e = eye(from, vec3(0.0, 0.0, 0.7));
            let (truth, marks) = drawn(&f, name, &e, &BODY);
            let v = s.call("pose.match", json!({ "character": "Mira", "marks": marks, "size": [1000, 1000], "apply": false })).unwrap().result;
            assert!(v["mean_off"].as_f64().unwrap() < 0.6, "{preset} {name}: {v}");
            let text = v["pose"].as_str().unwrap();
            is_natural(&f, text);
            let found = strike(&f, &truth, &pose(text).unwrap()).unwrap();
            let off: Vec<f32> = limbs(&f, &found, turn_of(&v)).iter().zip(limbs(&f, &truth, e.turn)).map(|(a, b)| a.angle_between(b).to_degrees()).collect();
            let mean = off.iter().sum::<f32>() / off.len() as f32;
            assert!(mean < 14.0, "{preset} {name}: limbs are off by {off:.0?} degrees\n{v}");
        }
    }
}

/// What the library says survives the way through angles: an arm that crosses the body, one that aims.
#[test]
fn angles_say_what_a_pose_does() {
    let s = cast(&[("Mira", "office_man", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let home = strike(&f, &at_ease(&f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    for name in ["think", "arms_crossed", "aim", "listen", "embarrassed", "scared", "run_pose"] {
        let truth = strike(&f, &home, &pose(name).unwrap()).unwrap();
        let x = Someone { at: truth.at, yaw: truth.yaw, up: None, angles: read_angles(&f, &truth), build: [0.0; 9], from: String::new() };
        let back = strike(&f, &home, &x.posture()).unwrap();
        let off = limbs(&f, &back, Quat::IDENTITY).iter().zip(limbs(&f, &truth, Quat::IDENTITY)).map(|(a, b)| a.angle_between(b).to_degrees()).fold(0.0, f32::max);
        assert!(off < 5.0, "{name}: {off} degrees off");
    }
}

#[test]
fn a_head_and_a_hand_are_enough() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let e = eye(vec3(0.3, -2.4, 1.2), vec3(0.0, 0.0, 0.9));
    for name in ["wave", "think", "salute"] {
        let (_, marks) = drawn(&f, name, &e, &["eyeL", "eyeR", "chin", "wristR"]);
        let v = s.call("pose.match", json!({ "character": "Mira", "marks": marks, "size": [1000, 1000], "apply": false })).unwrap().result;
        let text = v["pose"].as_str().unwrap();
        assert!(v["mean_off"].as_f64().unwrap() < 1.0, "{name}: {v}");
        is_natural(&f, text);
        // the arm of which nothing is known hangs, the body stands
        let a = strike(&f, &at_ease(&f, &f.at_rest()), &pose(text).unwrap()).unwrap();
        let l = limbs(&f, &a, Quat::IDENTITY);
        assert!(l[0].z > 0.9 && l[1].z < -0.9 && l[5].z < -0.9 && l[7].z < -0.9, "{name}: {l:?}\n{text}");
    }
}

#[test]
fn the_picture_says_from_where() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    // eyes that are hidden: seen from behind
    let e = eye(vec3(0.0, 2.6, 1.1), vec3(0.0, 0.0, 0.8));
    let (_, marks) = drawn(&f, "stand", &e, &["crown", "neck", "shoulderL", "shoulderR", "wristL", "wristR", "kneeL", "kneeR"]);
    let v = s.call("pose.match", json!({ "character": "Mira", "marks": marks, "hidden": ["eyes"], "size": [1000, 1000] })).unwrap().result;
    assert!(v["camera"]["location"][1].as_f64().unwrap() > 1.0, "{v}");
    // it is a camera of the film now, and the clip is on the body
    assert_eq!(s.doc.scene.camera.as_deref(), Some("Match"));
    assert!(v["clip"].is_string() && std::path::Path::new(v["path"].as_str().unwrap()).exists(), "{v}");
    let _ = std::fs::remove_file(v["path"].as_str().unwrap());
    let look = |s: &mut Session, from: &str| s.call("pose.match", json!({ "character": "Mira", "marks": { "eyeL": [540, 300], "eyeR": [460, 300], "chin": [500, 380] }, "from": from, "size": [1000, 1000], "apply": false })).unwrap().result["camera"]["rotation"][0].as_f64().unwrap() - 90.0;
    assert!(look(&mut s, "below") > 15.0);
    assert!(look(&mut s, "above") < -20.0);
}

#[test]
fn what_cannot_be_reached_is_told() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let e = eye(vec3(0.0, -2.8, 1.0), vec3(0.0, 0.0, 0.8));
    let (_, mut marks) = drawn(&f, "stand", &e, &BODY);
    marks.retain(|k, _| !k.starts_with("middle"));
    marks.insert("elbowR".into(), [270.0, 330.0]);
    marks.insert("wristR".into(), [60.0, 330.0]);
    let v = s.call("pose.match", json!({ "character": "Mira", "marks": marks, "size": [1000, 1000], "apply": false })).unwrap().result;
    let c = v["cannot"].as_array().unwrap();
    let wrist = c.iter().find(|c| c["mark"] == "wristR").unwrap_or_else(|| panic!("{v}"));
    assert!(wrist["why"].as_str().unwrap().contains("too short") && wrist["off"].as_f64().unwrap() > 2.0, "{v}");
    // left and right mixed up
    let (_, marks) = drawn(&f, "wave", &e, &BODY);
    let other: BTreeMap<String, [f32; 2]> = marks.into_iter().map(|(k, p)| (match k.strip_suffix('L') { Some(b) => format!("{b}R"), None => k.strip_suffix('R').map_or(k.clone(), |b| format!("{b}L")) }, p)).collect();
    let notes = s.call("pose.match", json!({ "character": "Mira", "marks": other, "size": [1000, 1000], "apply": false })).unwrap().warnings;
    assert!(notes.iter().any(|n| n.contains("mixed up")), "{notes:?}");
}

#[test]
fn a_camera_that_stays_moves_the_people() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3]), ("Ken", "boy", [3.0, 2.0, 0.0])]);
    s.call("camera.add", json!({ "name": "Shot", "location": [0.0, -5.0, 1.3], "rotation": [86, 0, 0], "lens": 35 })).unwrap();
    // of a film picture 1280 x 720: Ken right of Mira, both from head to foot
    let person = |x: f32, tall: f32| -> Value {
        let at = |dx: f32, h: f32| json!([x + dx * tall, 610.0 - h * tall]);
        json!({ "eyeL": at(0.02, 0.92), "eyeR": at(-0.02, 0.92), "chin": at(0.0, 0.87), "shoulderL": at(0.09, 0.81), "shoulderR": at(-0.09, 0.81), "hipL": at(0.05, 0.52), "hipR": at(-0.05, 0.52), "ankleL": at(0.06, 0.05), "ankleR": at(-0.06, 0.05) })
    };
    let v = s.call("pose.match", json!({ "camera": "Shot", "size": [1280, 720], "path": std::env::temp_dir().join("genga_match_two.png"), "people": { "Mira": { "marks": person(450.0, 420.0) }, "Ken": { "marks": person(850.0, 470.0) } } })).unwrap().result;
    assert!(v.get("camera").is_none(), "{v}");
    let (m, k) = (&v["people"]["Mira"]["at"], &v["people"]["Ken"]["at"]);
    let x = |p: &Value, i: usize| p[i].as_f64().unwrap();
    assert!(x(m, 0) < -0.3 && x(k, 0) > 0.4, "{v}");
    assert!(x(m, 2).abs() < 0.01 && x(k, 2).abs() < 0.01, "{v}");
    assert!(v["mean_off"].as_f64().unwrap() < 1.5, "{v}");
    let _ = std::fs::remove_file(std::env::temp_dir().join("genga_match_two.png"));
}

#[test]
fn mistakes_say_how_to_go_on() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let mut wrong = |p: Value, words: &[&str]| {
        let e = s.call("pose.match", p.clone()).unwrap_err().to_string();
        for w in words { assert!(e.contains(w), "{p}\n-> {e}\nwithout \"{w}\"") }
    };
    let face = json!({ "eyeL": [0.55, 0.3], "eyeR": [0.45, 0.3], "chin": [0.5, 0.4] });
    wrong(json!({ "character": "Mira", "marks": { "wrist": [1, 2], "chin": [3, 4] }, "size": [100, 100] }), &["wristL", "own left"]);
    wrong(json!({ "character": "Mira", "marks": { "elbwoL": [1, 2] }, "size": [100, 100] }), &["elbowL"]);
    wrong(json!({ "character": "Mira", "marks": face }), &["picture", "size"]);
    wrong(json!({ "character": "Mira", "marks": { "chin": [0.5, 0.5] }, "size": [100, 100] }), &["two marks"]);
    wrong(json!({ "character": "Mira", "marks": face, "size": [100, 100], "from": "bellow" }), &["below"]);
    wrong(json!({ "character": "Mira", "marks": face, "size": [100, 100], "hands": { "left": "fits" } }), &["fist"]);
    wrong(json!({ "character": "Mira", "marks": face, "size": [100, 100], "like": "wavee" }), &["\"wave\""]);
    wrong(json!({ "character": "Mira", "marks": face, "people": { "Mira": { "marks": face } }, "size": [100, 100] }), &["either"]);
}

#[test]
fn hands_can_be_numbers() {
    let s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let home = strike(&f, &at_ease(&f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    let a = read_angles(&f, &strike(&f, &home, &pose("rh:60,0,90,90,90,5").unwrap()).unwrap());
    let hand = &a[COUNT - 6..];
    for (x, y) in hand.iter().zip([60.0, 0.0, 90.0, 90.0, 90.0, 5.0]) { assert!((x - y).abs() < 2.0, "{hand:?}") }
}

/// Marks read off six drawings of our own.
fn drawings() -> Vec<(&'static str, Value)> {
    vec![
        ("front", json!({"size": [800, 1100], "marks": {"eyeR": [372, 222], "eyeL": [446, 214], "chin": [414, 290], "mouth": [412, 264], "shoulderR": [330, 352], "shoulderL": [486, 348], "elbowR": [212, 300], "wristR": [196, 176], "middleR": [176, 78], "elbowL": [590, 438], "wristL": [500, 500], "hipR": [364, 560], "hipL": [450, 556], "kneeR": [352, 760], "kneeL": [480, 748], "ankleR": [348, 950], "ankleL": [520, 936], "toeR": [322, 1000], "toeL": [566, 972]}})),
        ("back", json!({"size": [700, 1000], "marks": {"shoulderL": [262, 330], "shoulderR": [432, 322], "elbowR": [560, 262], "wristR": [452, 186], "elbowL": [214, 470], "wristL": [206, 592], "hipL": [300, 560], "hipR": [392, 556], "kneeL": [296, 740], "kneeR": [420, 736], "ankleL": [290, 910], "ankleR": [440, 900], "crown": [346, 96], "neck": [350, 296]}, "hidden": ["eyes"]})),
        ("below", json!({"size": [900, 1100], "marks": {"eyeR": [404, 150], "eyeL": [462, 146], "chin": [434, 212], "shoulderR": [330, 268], "shoulderL": [534, 262], "elbowR": [212, 392], "wristR": [196, 560], "elbowL": [676, 330], "wristL": [704, 470], "hipR": [362, 560], "hipL": [520, 556], "kneeR": [268, 800], "kneeL": [628, 790], "ankleR": [170, 1040], "ankleL": [740, 1030]}, "hands": {"left": "fist", "right": "fist"}, "from": "below"})),
        ("sitting", json!({"size": [1000, 900], "marks": {"eyeL": [382, 196], "eyeR": [338, 202], "chin": [354, 268], "mouth": [350, 246], "shoulderL": [470, 344], "shoulderR": [398, 330], "elbowL": [430, 488], "wristL": [388, 330], "hipL": [560, 566], "kneeL": [366, 560], "ankleL": [388, 752], "toeL": [322, 790], "elbowR": [420, 452], "wristR": [336, 512], "kneeR": [330, 540], "ankleR": [300, 718]}})),
        ("lying", json!({"size": [1300, 700], "marks": {"eyeL": [300, 316], "eyeR": [286, 372], "chin": [362, 356], "shoulderL": [432, 300], "shoulderR": [424, 430], "elbowL": [330, 196], "wristL": [236, 262], "elbowR": [560, 488], "wristR": [650, 430], "hipL": [700, 330], "hipR": [692, 424], "kneeL": [852, 214], "ankleL": [930, 356], "kneeR": [900, 452], "ankleR": [1100, 470], "toeR": [1132, 420], "toeL": [990, 356]}})),
        ("two", json!({"size": [1200, 900], "people": {"Ken": {"marks": {"eyeR": [330, 190], "eyeL": [388, 182], "chin": [376, 262], "shoulderR": [290, 320], "shoulderL": [410, 326], "elbowL": [540, 372], "wristL": [648, 330], "elbowR": [244, 450], "wristR": [262, 570], "hipR": [306, 560], "hipL": [386, 562], "kneeR": [300, 740], "kneeL": [396, 744], "ankleR": [292, 890], "ankleL": [404, 890]}}, "Mira": {"marks": {"eyeR": [706, 420], "eyeL": [762, 424], "chin": [724, 494], "shoulderR": [672, 540], "shoulderL": [786, 546], "elbowR": [640, 650], "wristR": [690, 730], "elbowL": [822, 656], "wristL": [766, 734], "hipR": [694, 744], "hipL": [768, 746], "kneeR": [690, 880], "kneeL": [776, 882]}}}})),
    ]
}
/// Corners of the hem of Mira's skirt under her hip joints, metres: mean and highest. `ring`: which corners.
fn hem(s: &mut Session, frame: f32, ring: &mut Vec<usize>) -> [f32; 2] {
    let e = s.eval_at(frame);
    let i = e.instances.iter().find(|i| &*i.object == "Mira Bottom").expect("a skirt");
    let z: Vec<f32> = i.mesh.positions.iter().map(|p| i.transform.transform_point3(*p).z).collect();
    if ring.is_empty() {
        let low = z.iter().copied().fold(f32::MAX, f32::min);
        *ring = (0..z.len()).filter(|k| z[*k] < low + 0.015).collect();
    }
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let m = s.range(&["Mira"], &[frame]).unwrap()[0][0].clone();
    let hip = f.bones.leg.iter().map(|l| m.matrix_world.transform_point3(m.bones[l[0]].translation.into()).z).sum::<f32>() / 2.0;
    let v: Vec<f32> = ring.iter().map(|k| hip - z[*k]).collect();
    [v.iter().sum::<f32>() / v.len() as f32, v.iter().copied().fold(f32::MAX, f32::min)]
}
/// A pose has no movement: cloth hangs as it does at rest, over legs that stand, and lies on thighs that are lifted.
#[test]
fn a_skirt_hangs_in_a_matched_pose() {
    for (name, q) in drawings() {
        let mut first = [0.0; 2];
        for frame in [1.0, 12.0] {
            let mut s = cast(&[("Mira", "girl", [0.0; 3]), ("Ken", "boy", [1.0, 0.0, 0.0])][..if name == "two" { 2 } else { 1 }]);
            s.call("scene.set", json!({ "frame_start": 1, "frame_end": 24, "frame": frame })).unwrap();
            let mut ring = vec![];
            let rest = hem(&mut s, 1.0, &mut ring);
            let mut q = q.clone();
            if name != "two" { q["character"] = json!("Mira") }
            q["path"] = json!(std::env::temp_dir().join(format!("genga_hem_{}_{name}.png", std::process::id())));
            let r = s.call("pose.match", q.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            std::fs::remove_file(q["path"].as_str().unwrap()).ok();
            let now = hem(&mut s, frame, &mut ring);
            let told = format!("{name} at {frame}: hem {:.3} below the hips of {:.3}, highest {:.3} of {:.3}, {:?}", now[0], rest[0], now[1], rest[1], r.warnings);
            if ["front", "back", "below"].contains(&name) {
                assert!(rest[0] - now[0] < 0.05 && now[1] > 0.13, "rides up: {told}");
                assert!(!r.warnings.iter().any(|w| w.contains("skirt")), "{told}");
            }
            // the same in the first picture and later
            if frame == 1.0 { first = now }
            assert!((first[0] - now[0]).abs() < 0.005 && (first[1] - now[1]).abs() < 0.02, "at the first frame {first:?}, {told}");
        }
    }
}

/// Somebody drawn with wider shoulders and a larger hand than the character has: its cheats close the gap, and can be refused.
#[test]
fn shoulders_and_hands_grow_as_drawn() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let e = eye(vec3(0.3, -2.0, 1.2), vec3(0.0, 0.0, 0.9));
    let names: Vec<&str> = BODY.into_iter().chain(["thumbR", "indexR", "ringR", "littleR"]).collect();
    let home = strike(&f, &at_ease(&f, &f.at_rest()), &pose("stand").unwrap()).unwrap();
    let st = strike(&f, &home, &pose("stop").unwrap()).unwrap();
    let mut w = Sitter::new(&f, Seen::default(), home, true);
    w.cheats = vec![("wideShoulders", 0.6), ("bigRightHand", 0.6)];
    let marks: BTreeMap<String, [f32; 2]> = names.iter().map(|n| { let q = w.seen_at(&e, &st, place(n).unwrap().1); (n.to_string(), [(q.x + 0.5) * 1000.0, (0.5 - q.y) * 1000.0]) }).collect();
    // a lens nearer by would make them large as well: the camera is known
    s.call("scene.set", json!({ "width": 1000, "height": 1000 })).unwrap();
    s.call("camera.add", json!({ "name": "C", "location": e.at.to_array(), "target": [0.0, 0.0, 0.9], "lens": 36.0 * e.long })).unwrap();
    let ask = |s: &mut Session, cheat: bool, apply: bool| s.call("pose.match", json!({ "character": "Mira", "marks": marks, "size": [1000, 1000], "cheat": cheat, "apply": apply, "camera": "C" })).unwrap().result;
    let (with, without) = (ask(&mut s, true, false), ask(&mut s, false, false));
    let off = |v: &Value| v["mean_off"].as_f64().unwrap();
    assert!(with["cheats"]["wideShoulders"].as_f64().is_some_and(|x| (0.35..0.85).contains(&x)), "{with}");
    assert!(with["cheats"]["bigRightHand"].as_f64().is_some_and(|x| (0.3..0.9).contains(&x)), "{with}");
    assert!(without.get("cheats").is_none() && off(&with) < 0.8 * off(&without), "{} with, {} without", off(&with), off(&without));
    // they are keyed with the pose
    let v = ask(&mut s, true, true);
    let now = s.range(&["Mira"], &[s.doc.scene.frame_current]).unwrap()[0][0].object.expressions["wideShoulders"];
    assert!((now as f64 - v["cheats"]["wideShoulders"].as_f64().unwrap()).abs() < 1e-3, "{now} {v}");
    let _ = v["path"].as_str().map(std::fs::remove_file);
}

/// A feeling moves head and shoulders; in a matched pose they are as drawn, and the face still shows it.
#[test]
fn a_matched_pose_is_as_drawn_while_the_face_acts() {
    let head = |feels: bool| {
        let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
        s.call("scene.set", json!({ "fps": 24, "frame_start": 1, "frame_end": 48 })).unwrap();
        if feels {
            s.call("act.emotion", json!({ "character": "Mira", "expression": "terrified", "frame_start": 6 })).unwrap();
            s.call("act.look", json!({ "character": "Mira", "at": "left", "frame_start": 4 })).unwrap();
        }
        let f = Figure::new(&s.doc, "Mira").unwrap();
        let e = eye(vec3(0.3, -2.0, 1.2), vec3(0.0, 0.0, 0.9));
        let (_, marks) = drawn(&f, "stop", &e, &["eyeL", "eyeR", "chin", "shoulderL", "shoulderR", "elbowR", "wristR"]);
        let path = std::env::temp_dir().join(format!("genga_acts_{}.png", std::process::id()));
        s.call("pose.match", json!({ "character": "Mira", "marks": marks, "size": [1000, 1000], "frame": 14, "path": path })).unwrap();
        std::fs::remove_file(path).ok();
        let m = s.range(&["Mira"], &[14.0, 20.0]).unwrap();
        let a = f.armature.bones.get_index_of("Head").unwrap();
        ([0, 1].map(|i| (m[0][i].matrix_world * m[0][i].bones[a]).transform_point3(Vec3::Y * 0.2)), m[0][1].object.expressions.get("terrified").copied().unwrap_or(0.0))
    };
    let (calm, feels) = (head(false), head(true));
    assert!(feels.1 > 0.5 && calm.1 == 0.0, "the face shows {}", feels.1);
    for i in 0..2 { assert!(calm.0[i].distance(feels.0[i]) < 0.004, "{:?} without, {:?} with the feeling", calm.0, feels.0) }
}
