//! Acting on characters: feet stay where they stand and out of the ground, motion goes from one figure to another,
//! lips move while somebody speaks, things go from hand to hand.
use genga_anime::motion::{Figure, LEFT, RIGHT, Stance, stances};
use genga_core::*;
use genga_ops::Session;

fn cast(people: &[(&str, &str, [f32; 3])]) -> Session {
    let mut s = Session::new();
    s.call("file.new", json!({ "empty": true })).unwrap();
    s.call("object.add", json!({ "type": "plane", "name": "Ground", "size": 40 })).unwrap();
    for (n, preset, at) in people { s.call("character.create", json!({ "name": n, "preset": preset, "location": at })).unwrap(); }
    s
}
fn run(s: &Session, who: &str, a: f32, b: f32) -> (Figure, Vec<Stance>) {
    let f = Figure::new(&s.doc, who).unwrap();
    let frames: Vec<f32> = (a as i32..=b as i32).map(|x| x as f32).collect();
    let v = stances(&s.doc, &f, &frames, None).unwrap();
    (f, v)
}
fn frames(v: &Value) -> (f32, f32) {
    (v["frames"][0].as_f64().unwrap() as f32, v["frames"][1].as_f64().unwrap() as f32)
}
/// Heel, ball and toes of a foot in the world.
fn sole(f: &Figure, s: &Stance, side: usize) -> [Vec3; 3] {
    let j = f.joints(s);
    let b = f.bones.leg[side][2];
    let m = s.place(f.scale);
    let k = f.sole[side];
    // the toes bend
    let toe = match f.bones.toes[side] { Some(t) => { let r = k.toe - k.ball; j[t].at + f.turned(&j, t) * (r + k.ball - (f.rest[t].at - f.rest[b].at)) } None => j[b].at + f.turned(&j, b) * k.toe };
    [m.transform_point3(j[b].at + f.turned(&j, b) * k.heel), m.transform_point3(j[b].at + f.turned(&j, b) * k.ball), m.transform_point3(toe)]
}
/// (how far a standing foot slides during one step at most, how deep any foot goes into the ground), metres.
fn feet(f: &Figure, v: &[Stance]) -> (f32, f32) {
    let (mut worst, mut deep) = (0.0f32, 0.0f32);
    for side in [LEFT, RIGHT] {
        let (mut slid, mut before) = (Vec3::ZERO, false);
        for w in v.windows(2) {
            let (a, b) = (sole(f, &w[0], side), sole(f, &w[1], side));
            deep = b.iter().map(|p| -p.z).fold(deep, f32::max);
            // the part that stays on the ground moves least
            let on = (0..3).filter(|i| a[*i].z < 0.003 && b[*i].z < 0.003).map(|i| (b[i] - a[i]).with_z(0.0)).min_by(|x, y| x.length().total_cmp(&y.length()));
            // from the frame after it came down
            slid = on.filter(|_| before).map_or(Vec3::ZERO, |x| slid + x);
            before = on.is_some();
            worst = worst.max(slid.length());
        }
    }
    (worst, deep)
}

#[test]
fn feet_stand_still_and_stay_out_of_the_ground() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3]), ("Tom", "office_man", [0.0, 3.0, 0.0])]);
    for who in ["Mira", "Tom"] {
        for (op, p) in [("act.walk", json!({ "to": [3, -1] })), ("act.walk", json!({ "to": [0, -2], "style": "tired" })), ("act.turn", json!({ "to": 120 })), ("act.run", json!({ "to": [4, 1] }))] {
            let mut p = p;
            p["character"] = json!(who);
            let r = s.call(op, p.clone()).unwrap().result;
            let (a, b) = frames(&r);
            let (f, v) = run(&s, who, a, b);
            let (slid, deep) = feet(&f, &v);
            assert!(slid < 0.008 && deep < 0.015, "{who} {op} {p}: slides {:.1} mm, {:.1} mm deep", slid * 1e3, deep * 1e3);
        }
    }
}

#[test]
fn motion_goes_to_a_figure_of_another_build() {
    let mut s = cast(&[("Tom", "office_man", [0.0; 3]), ("Bo", "child", [0.0, 3.0, 0.0])]);
    s.call("act.walk", json!({ "character": "Tom", "to": [2.5, 0] })).unwrap();
    s.call("act.gesture", json!({ "character": "Tom", "gesture": "wave" })).unwrap();
    let r = s.call("act.mocap", json!({ "character": "Bo", "from": "Tom", "frame_start": 1 })).unwrap().result;
    let (a, b) = frames(&r);
    let ((f, v), (g, w)) = (run(&s, "Tom", a, b), run(&s, "Bo", a, b));
    // limbs point the same way
    for (x, y) in v.iter().zip(&w).step_by(5) {
        let (j, k) = (f.joints(x), g.joints(y));
        for side in 0..2 {
            // legs are of other proportions, and the feet come first
            for (p, q, most) in [(f.bones.arm[side], g.bones.arm[side], 4.0), (f.bones.leg[side], g.bones.leg[side], 14.0)] {
                let d = Quat::from_rotation_z(x.yaw) * (j[p[1]].at - j[p[0]].at);
                let e = Quat::from_rotation_z(y.yaw) * (k[q[1]].at - k[q[0]].at);
                assert!(d.angle_between(e).to_degrees() < most, "{:.1} degrees of {most}", d.angle_between(e).to_degrees());
            }
        }
    }
    let (slid, deep) = feet(&g, &w);
    assert!(slid < 0.02 && deep < 0.012, "slides {:.1} mm, {:.1} mm deep", slid * 1e3, deep * 1e3);
    let far = |v: &[Stance]| v[0].at.distance(v.last().unwrap().at);
    let legs = g.size.leg * g.scale / (f.size.leg * f.scale);
    assert!((far(&w) / far(&v) - legs).abs() < 0.03, "{} {} {legs}", far(&w), far(&v));
}

#[test]
fn motion_capture_files_are_read() {
    // a stick man in centimetres, Y up, facing +Z, who lifts the left knee and walks 60 cm
    let joint = |n: &str, o: [i32; 3], inner: &str| format!("JOINT {n} {{ OFFSET {} {} {} CHANNELS 3 Zrotation Xrotation Yrotation {inner} }}\n", o[0], o[1], o[2]);
    let end = |o: [i32; 3]| format!("End Site {{ OFFSET {} {} {} }}", o[0], o[1], o[2]);
    let leg = |s: &str, x: i32| joint(&format!("{s}UpLeg"), [x, -4, 0], &joint(&format!("{s}Leg"), [0, -42, 0], &joint(&format!("{s}Foot"), [0, -40, 0], &joint(&format!("{s}ToeBase"), [0, -6, 13], &end([0, 0, 6])))));
    let arm = |s: &str, x: i32| joint(&format!("{s}Shoulder"), [x * 4, 18, 0], &joint(&format!("{s}Arm"), [x * 12, 0, 0], &joint(&format!("{s}ForeArm"), [x * 28, 0, 0], &joint(&format!("{s}Hand"), [x * 25, 0, 0], &end([x * 10, 0, 0])))));
    let spine = joint("Spine", [0, 12, 0], &joint("Spine1", [0, 14, 0], &format!("{}{}{}", joint("Neck", [0, 22, 0], &joint("Head", [0, 10, 0], &end([0, 18, 0]))), arm("Left", 1), arm("Right", -1))));
    let mut text = format!("HIERARCHY\nROOT Hips {{ OFFSET 0 0 0 CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n{}{}{} }}\nMOTION\nFrames: 31\nFrame Time: 0.0333333\n", leg("Left", 9), leg("Right", -9), spine);
    // Hips(6), left leg 4 joints, right leg 4, ...
    for i in 0..31 {
        let t = i as f32 / 30.0;
        let mut row = vec![0.0f32; 6 + 3 * (4 + 4 + 4 + 8)];
        (row[1], row[2]) = (92.0, 60.0 * t);
        row[6 + 1] = -60.0 * t;
        row[9 + 1] = 70.0 * t;
        text += &(row.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ") + "\n");
    }
    let file = std::env::temp_dir().join(format!("genga_{}.bvh", std::process::id()));
    std::fs::write(&file, text).unwrap();
    let mut s = cast(&[("Mira", "girl", [1.0, 0.0, 0.0])]);
    let r = s.call("act.mocap", json!({ "character": "Mira", "file": file, "frame_start": 1 })).unwrap().result;
    std::fs::remove_file(&file).unwrap();
    let (a, b) = frames(&r);
    assert!((b - a - 24.0).abs() <= 1.0, "a second long: {a} {b}");
    let (f, v) = run(&s, "Mira", a, b);
    let z = v.last().unwrap();
    let j = f.joints(z);
    let [hip, knee, _] = f.bones.leg[LEFT].map(|b| j[b].at);
    // forward is -Y here
    assert!((knee - hip).normalize().dot(Vec3::NEG_Y) > 0.8, "{}", knee - hip);
    let d = z.at - v[0].at;
    assert!(d.y < -0.35 && d.x.abs() < 0.02, "{d}");
    // arms stretched out as in the recording, standing leg on the ground
    let [sh, el, _] = f.bones.arm[LEFT].map(|b| j[b].at);
    assert!((el - sh).normalize().x > 0.98);
    assert!(sole(&f, z, RIGHT).iter().any(|p| p.z.abs() < 0.01), "{:?}", sole(&f, z, RIGHT));
}

#[test]
fn a_thing_goes_from_hand_to_hand() {
    let mut s = cast(&[("Mira", "girl", [-0.55, 0.0, 0.0]), ("Ken", "boy", [0.55, 0.0, 0.0])]);
    s.call("object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.07, 0.07, 0.1], "location": [-0.5, -0.5, 0.9] })).unwrap();
    s.call("act.turn", json!({ "character": "Mira", "to": "Ken" })).unwrap();
    s.call("act.turn", json!({ "character": "Ken", "to": "Mira" })).unwrap();
    s.call("act.hold", json!({ "character": "Mira", "prop": "Cup" })).unwrap();
    let r = s.call("act.give", json!({ "character": "Mira", "to": "Ken" })).unwrap().result;
    let change = r["changes_hands"].as_f64().unwrap() as f32;
    let near = |s: &mut Session, who: &str, frame: f32| -> f32 {
        let f = Figure::new(&s.doc, who).unwrap();
        let st = stances(&s.doc, &f, &[frame], None).unwrap().remove(0);
        let j = f.joints(&st);
        let cup = Vec3::from(s.eval_at(frame).objects["Cup"].matrix_world.translation);
        (0..2).map(|i| st.place(f.scale).transform_point3(j[f.bones.arm[i][2]].at).distance(cup)).fold(f32::MAX, f32::min)
    };
    assert!(near(&mut s, "Mira", change - 4.0) < 0.16);
    let end = frames(&r).1;
    let (ken, mira) = (near(&mut s, "Ken", end), near(&mut s, "Mira", end));
    assert!(ken < 0.16 && mira > 0.25, "Ken's hand is {ken:.3} m away, Mira's {mira:.3}");
    // no jump from frame to frame
    let mut last: Option<Vec3> = None;
    for i in (change - 6.0) as i32..=(change + 6.0) as i32 {
        let p = Vec3::from(s.eval_at(i as f32).objects["Cup"].matrix_world.translation);
        if let Some(l) = last { assert!(l.distance(p) < 0.09, "frame {i}: {:.3}", l.distance(p)) }
        last = Some(p);
    }
}

#[test]
fn after_a_small_thing_changed_hands_the_arms_hang_again() {
    let mut s = cast(&[("Mira", "girl", [-0.55, 0.0, 0.0]), ("Ken", "boy", [0.55, 0.0, 0.0])]);
    s.call("object.add", json!({ "type": "cylinder", "name": "Watch", "size": [0.05, 0.05, 0.012], "location": [-0.5, -0.5, 0.9] })).unwrap();
    s.call("act.turn", json!({ "character": "Mira", "to": "Ken" })).unwrap();
    s.call("act.turn", json!({ "character": "Ken", "to": "Mira" })).unwrap();
    s.call("act.hold", json!({ "character": "Mira", "prop": "Watch" })).unwrap();
    let r = s.call("act.give", json!({ "character": "Mira", "to": "Ken" })).unwrap().result;
    let change = r["changes_hands"].as_f64().unwrap() as f32;
    // the highest hand, against the height of the hips
    let up = |s: &Session, who: &str, frame: f32| -> f32 {
        let f = Figure::new(&s.doc, who).unwrap();
        let st = stances(&s.doc, &f, &[frame], None).unwrap().remove(0);
        let j = f.joints(&st);
        (0..2).map(|i| j[f.bones.arm[i][2]].at.z).fold(f32::MIN, f32::max) - j[f.bones.hips].at.z
    };
    let (had, then) = (up(&s, "Ken", change + 24.0), ["Ken", "Mira"].map(|w| up(&s, w, change + 66.0)));
    assert!(had > 0.15, "he looks at it: {had}");
    assert!(then.iter().all(|x| *x < 0.05), "{then:?}");
}

#[test]
fn lips_move_while_somebody_speaks() {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    let r = s.call("act.say", json!({ "character": "Mira", "text": "Papa found a bottle of blue paint.", "emotion": "happy" })).unwrap().result;
    let (a, b) = frames(&r);
    let mouth = |s: &mut Session, f: f32| -> f32 {
        let e = s.range(&["Mira"], &[f]).unwrap()[0][0].object.expressions.clone();
        ["aa", "ih", "ou", "ee", "oh"].iter().map(|n| e.get(*n).copied().unwrap_or(0.0)).sum()
    };
    let v: Vec<f32> = (a as i32..=b as i32).map(|x| mouth(&mut s, x as f32)).collect();
    let (open, shut) = (v.iter().filter(|x| **x > 0.25).count(), v.windows(3).filter(|w| w[1] < 0.12 && (w[0] > 0.12 || w[2] > 0.12)).count());
    // p, p, b, b, p: closed again and again
    assert!(open > v.len() / 4 && shut >= 4, "{open} of {} open, {shut} closed\n{v:.2?}", v.len());
    assert!(mouth(&mut s, b + 6.0) < 0.05);
}

/// What a run looks like in the middle of the way, drawing by drawing: lean of the trunk (degrees), head in front of the hips, height of the hips,
/// lowest point of both feet, how far left foot and left fist are in front of the right ones, height of the front fist below the chin.
fn strides(p: Value) -> Vec<[f32; 7]> {
    let mut s = cast(&[("Mira", "girl", [0.0; 3])]);
    s.call("scene.set", json!({ "fps": 24, "figures_every": 2, "frame_start": 1, "frame_end": 96 })).unwrap();
    let mut q = json!({ "character": "Mira", "to": [0, -14] });
    q.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
    let r = s.call("act.run", q).unwrap().result;
    let (a, b) = frames(&r);
    let (f, v) = run(&s, "Mira", a, b);
    let n = v.len();
    let drawn = v.iter().enumerate().filter(|(i, _)| i % 2 == 0 && *i > n / 3 && *i < n * 2 / 3).map(|(_, v)| v);
    drawn.map(|st| {
        let (j, m) = (f.joints(st), st.place(f.scale));
        let at = |b: usize| m.transform_point3(j[b].at);
        let (hips, neck, eyes, chin) = (at(f.bones.hips), at(f.bones.head[0]), m.transform_point3(f.mark(&j, "eyes").unwrap()), m.transform_point3(f.mark(&j, "chin").unwrap()));
        let up = neck - hips;
        let low = [LEFT, RIGHT].iter().flat_map(|s| sole(&f, st, *s)).map(|p| p.z).fold(f32::MAX, f32::min);
        let (foot, fist) = ([LEFT, RIGHT].map(|s| at(f.bones.leg[s][2])), [LEFT, RIGHT].map(|s| at(f.bones.arm[s][2])));
        let front = if fist[0].y < fist[1].y { fist[0] } else { fist[1] };
        [(-up.y).atan2(up.z).to_degrees(), hips.y - eyes.y, hips.z, low, foot[1].y - foot[0].y, fist[1].y - fist[0].y, chin.z - front.z]
    }).collect()
}
#[test]
fn a_run_for_ones_life_shows_it() {
    let of = |v: &[[f32; 7]], i: usize| { let l: Vec<f32> = v.iter().map(|r| r[i]).collect(); (l.iter().copied().fold(f32::MAX, f32::min), l.iter().copied().fold(f32::MIN, f32::max)) };
    let hard = strides(json!({ "style": "desperate" }));
    let (lean, head) = (of(&hard, 0), of(&hard, 1));
    assert!(lean.0 > 20.0 && lean.1 < 27.0 && head.0 > 0.25, "leans {lean:?} degrees, head {head:?} m in front");
    let up = of(&hard, 2);
    assert!(up.1 - up.0 > 0.06, "hips between {up:?}");
    for w in hard.chunks_exact(3) {
        // three drawings a step: one in the air with the legs far apart, one low, and the arms go against the legs
        assert!(w.iter().any(|r| r[3] > 0.04 && r[4].abs() > 0.55 && r[2] > up.1 - 0.01), "no push into the air: {w:?}");
        assert!(w.iter().any(|r| r[2] < up.0 + 0.01 && r[3] < 0.03), "does not sink: {w:?}");
        assert!(w.iter().filter(|r| r[4].abs() > 0.3).all(|r| r[4] * r[5] < 0.0 && r[5].abs() > 0.18), "arms against the legs: {w:?}");
        assert!(w.iter().any(|r| r[6] < 0.15), "no fist near the chin: {w:?}");
    }
    let easy = strides(json!({ "style": "jog" }));
    assert!(of(&easy, 0).1 < 12.0 && of(&easy, 2).1 - of(&easy, 2).0 < 0.04, "a jog is calm");
    let straight = strides(json!({ "style": "desperate", "lean": 10 }));
    assert!((of(&straight, 0).0 - 10.0).abs() < 2.0, "lean 10 gives {:?}", of(&straight, 0));
    let half = strides(json!({ "style": "desperate", "effort": 0.5 }));
    assert!(of(&half, 2).1 - of(&half, 2).0 < 0.7 * (up.1 - up.0) && of(&half, 5).1 < 0.8 * of(&hard, 5).1, "half the effort");
}
