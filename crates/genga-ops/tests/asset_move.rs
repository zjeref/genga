//! Finished moves for games: loops close, standing feet stand, feet come down in the right order, blows land where they
//! should, wheels roll as far as the car goes.
use genga_anime::game::{Beat, Held, Take, beasts::Beast, landings, people::{self, Person}, placed, slide, standing};
use genga_anime::motion::{Figure, LEFT, RIGHT};
use genga_core::*;
use genga_ops::Session;

fn new() -> Session {
    let mut s = Session::new();
    s.call("file.new", json!({ "empty": true })).unwrap();
    s
}
fn person(s: &mut Session, preset: &str) -> String {
    s.call("character.create", json!({ "name": "Grub", "preset": preset })).unwrap();
    genga_anime::motion::find(&s.doc, "Grub").unwrap()
}
/// A hammer in the right hand, along the hand's front.
fn hammer(s: &mut Session, rig: &str) {
    s.call("pose.reset", json!({ "armature": rig })).unwrap();
    let f = Figure::new(&s.doc, rig).unwrap();
    let hand = f.mark(&f.rest, "palmR").unwrap();
    let long = 0.35 * f.size.height;
    s.call("object.add", json!({ "type": "cube", "name": "Hammer", "size": [0.12 * long, long, 0.12 * long], "location": [hand.x, hand.y - 0.35 * long, hand.z] })).unwrap();
    s.call("object.origin", json!({ "objects": "Hammer", "to": [hand.x, hand.y, hand.z] })).unwrap();
    let name = s.doc.armature(match &s.doc.object(rig).unwrap().data { ObjectData::Armature(a) => a, _ => unreachable!() }).unwrap().bones.get_index(f.bones.arm[RIGHT][2]).unwrap().0.clone();
    s.call("object.parent", json!({ "objects": "Hammer", "parent": rig, "bone": name })).unwrap();
}
fn dog(s: &mut Session) {
    four_legs(s, "Dog", false)
}
/// A dog, or a dog with wings.
fn four_legs(s: &mut Session, name: &str, wings: bool) {
    let mut bones = vec![
        json!({"name": "root", "head": [0, 0, 0], "tail": [0, 0, 0.06]}),
        json!({"name": "hips", "head": [0, 0.28, 0.5], "tail": [0, 0.1, 0.52], "parent": "root"}),
        json!({"name": "spine", "head": [0, 0.1, 0.52], "tail": [0, -0.08, 0.52], "parent": "hips"}),
        json!({"name": "chest", "head": [0, -0.08, 0.52], "tail": [0, -0.28, 0.52], "parent": "spine"}),
        json!({"name": "neck", "head": [0, -0.28, 0.54], "tail": [0, -0.38, 0.68], "parent": "chest"}),
        json!({"name": "head", "head": [0, -0.38, 0.68], "tail": [0, -0.58, 0.66], "parent": "neck"}),
        json!({"name": "tail", "head": [0, 0.3, 0.52], "tail": [0, 0.46, 0.6], "parent": "hips"}),
        json!({"name": "tail1", "head": [0, 0.46, 0.6], "tail": [0, 0.62, 0.66], "parent": "tail"}),
    ];
    for (n, x) in [("L", 0.08f64), ("R", -0.08)] {
        let b = |name: &str, h: [f64; 2], t: [f64; 2], p: String| json!({"name": format!("{name}.{n}"), "head": [x, h[0], h[1]], "tail": [x, t[0], t[1]], "parent": p});
        bones.extend([
            b("upperarm", [-0.24, 0.42], [-0.2, 0.25], "chest".into()),
            b("forearm", [-0.2, 0.25], [-0.24, 0.05], format!("upperarm.{n}")),
            b("hand", [-0.24, 0.05], [-0.3, 0.01], format!("forearm.{n}")),
            b("thigh", [0.26, 0.46], [0.2, 0.27], "hips".into()),
            b("shin", [0.2, 0.27], [0.32, 0.1], format!("thigh.{n}")),
            b("foot", [0.32, 0.1], [0.27, 0.01], format!("shin.{n}")),
        ]);
        if wings {
            let k = x.signum();
            for (i, w) in [[0.06, -0.2, 0.6], [0.32, -0.16, 0.66], [0.7, -0.24, 0.68], [1.2, -0.06, 0.64]].windows(2).enumerate() {
                let name = |i: usize| if i == 0 { format!("wing.{n}") } else { format!("wing{i}.{n}") };
                bones.push(json!({"name": name(i), "head": [k * w[0][0], w[0][1], w[0][2]], "tail": [k * w[1][0], w[1][1], w[1][2]], "parent": if i == 0 { "chest".into() } else { name(i - 1) }}));
            }
        }
    }
    if name == "Fox" {
        bones.extend([("L", 1.0f64), ("R", -1.0)].map(|(n, k)| json!({"name": format!("ear.{n}"), "head": [k * 0.09, -0.42, 0.79], "tail": [k * 0.2, -0.42, 0.98], "parent": "head"})));
    }
    s.call("armature.add", json!({ "name": name, "bones": bones })).unwrap();
}
fn action<'a>(s: &'a Session, a: &Value) -> &'a Action {
    &s.doc.actions[a["action"].as_str().unwrap()]
}
fn at(a: &Action, path: &str, i: u32, t: f32) -> Option<f32> {
    a.fcurves.iter().find(|c| c.data_path == path && c.array_index == i).map(|c| c.eval(t))
}
fn turn(a: &Action, path: &str, t: f32) -> Quat {
    let v = [0, 1, 2, 3].map(|i| at(a, path, i, t).unwrap());
    Quat::from_xyzw(v[1], v[2], v[3], v[0]).normalize()
}
fn turns(a: &Action) -> IndexSet<String> {
    a.fcurves.iter().filter(|c| c.data_path.ends_with("rotation_quaternion")).map(|c| c.data_path.to_string()).collect()
}
fn first(marks: &[Beat], what: &str) -> usize {
    marks.iter().find(|m| m.what == what).unwrap_or_else(|| panic!("no mark {what} in {marks:?}")).at as usize
}

#[test]
fn loops_close_in_place_and_with_their_way() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    dog(&mut s);
    four_legs(&mut s, "Griffin", true);
    for (who, moves) in [("Griffin", vec!["idle", "walk", "run", "flap", "glide"]), (&*rig, vec!["idle", "walk", "run", "sprint", "walk_back", "sidestep", "crouch", "crouch_walk", "jump", "talk", "sit", "cheer", "dance"]), ("Dog", vec!["idle", "walk", "trot", "run", "sneak", "sit", "lie", "eat"])] {
        let r = s.call("asset.move", json!({ "object": who, "moves": moves, "in_place": false })).unwrap().result;
        let clips = r["moves"].as_array().unwrap();
        for c in clips.iter().filter(|c| c["loop"] == true) {
            let a = action(&s, c);
            let (x, y) = (c["frames"][0].as_f64().unwrap() as f32, c["frames"][1].as_f64().unwrap() as f32);
            let mut most = (0.0f32, String::new());
            for p in turns(a) {
                let open = turn(a, &p, x).angle_between(turn(a, &p, y)).to_degrees();
                assert!(open < 0.1, "{who} {}: {p} is {open} degrees open", c["name"]);
                // no jerk where the end meets the start
                let step = |a0: f32, b0: f32| turn(a, &p, a0).inverse() * turn(a, &p, b0);
                let jerk = |l: Quat, r: Quat| l.angle_between(r).to_degrees();
                let seam = jerk(step(y - 1.0, y), step(x, x + 1.0));
                // a foot that lands jerks too: the other leg does the same in the middle of the clip
                let other = [("Left", "Right"), ("Right", "Left"), (".L\"", ".R\""), (".R\"", ".L\"")].iter().find(|(a, _)| p.contains(a)).map_or(p.clone(), |(a, b)| p.replace(a, b));
                let other = if turns(a).contains(&other) { other } else { p.clone() };
                let inside = [&p, &other].into_iter().flat_map(|q| (x as i32 + 1..y as i32 - 1).map(move |i| {
                    let step = |a0: i32, b0: i32| turn(a, q, a0 as f32).inverse() * turn(a, q, b0 as f32);
                    step(i - 1, i).angle_between(step(i, i + 1)).to_degrees()
                })).fold(0.0, f32::max);
                if seam - 1.3 * inside > most.0 { most = (seam - 1.3 * inside, format!("{p}: {seam} against {inside}")) }
            }
            assert!(most.0 < 2.0, "{who} {} jerks at its seam: {}", c["name"], most.1);
            // the way goes on a bone of its own, in place it has no keys at all
            let own = |t: &str| a.fcurves.iter().any(|k| k.data_path.contains(t) && (k.data_path.contains("[\"root\"]") || k.data_path.contains("[\"Root\"]")));
            let travels = c["root"] == true;
            assert!(!own("rotation") || travels, "{} keys the root", c["name"]);
            if travels {
                let name = c["name"].as_str().unwrap().trim_end_matches("_root");
                let still = clips.iter().find(|k| k["name"] == name).unwrap();
                assert!(c["speed"].as_f64().unwrap() > 0.05 && still["speed"] == c["speed"]);
            }
        }
        for n in ["walk", "run"] { assert!(clips.iter().any(|c| c["name"] == n) && clips.iter().any(|c| c["name"] == format!("{n}_root")), "{who} {n}") }
        assert_eq!(s.doc.object(who).unwrap().props["moves"].as_object().unwrap().len(), clips.len());
    }
}

/// Standing feet of a person: how far they slide, metres, and at which pictures each foot is down.
fn feet(p: &Person, t: &Take) -> (f32, [Vec<bool>; 2]) {
    let size = p.f.size.leg;
    let mut worst = 0.0f32;
    let down = [LEFT, RIGHT].map(|side| {
        let toe = p.f.bones.toes[side].unwrap();
        let v: Vec<Vec3> = t.frames.iter().map(|x| placed(&p.tree.joints(x), x)[toe].at).collect();
        let stands = standing(&v.iter().map(|v| v.z - p.f.rest[toe].at.z).collect::<Vec<_>>(), size);
        worst = worst.max(slide(&v, &stands));
        stands
    });
    (worst * p.f.scale, down)
}

#[test]
fn feet_of_people_stand_and_fly() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    for style in ["neutral", "goblin", "heavy", "sneaky", "tired"] {
        let p = Person::new(&s.doc, &rig, people::style(style).unwrap(), None, 30.0).unwrap();
        for (name, flies) in [("walk", false), ("run", style != "tired"), ("sidestep_left", false), ("crouch_walk", false)] {
            let t = p.make(name).unwrap().remove(0);
            let (slid, down) = feet(&p, &t);
            assert!(slid < 0.01, "{style} {name}: a standing foot slides {slid} m");
            let air = (0..t.frames.len()).filter(|i| !down[0][*i] && !down[1][*i]).count();
            if flies { assert!(air > 0, "{style} {name} never leaves the ground") } else if name == "walk" { assert!(air <= 1, "{style} {name}: {air} pictures in the air") }
            if name != "sidestep_left" { assert_eq!((landings(&down[0], true).len(), landings(&down[1], true).len()), (1, 1), "{style} {name}") }
        }
        // hands and forearms go around the body
        for name in ["idle", "walk", "run", "attack_light", "block", "hit", "die"] {
            for t in p.make(name).unwrap() {
                let deep = t.frames.iter().map(|f| p.pierces(f)).fold(0.0, f32::max) / p.f.size.height;
                assert!(deep < 0.02, "{style} {name}: an arm goes {deep} of the height into the body");
            }
        }
    }
}

#[test]
fn beasts_put_their_feet_down_in_order() {
    let mut s = new();
    dog(&mut s);
    let b = Beast::new(&s.doc, "Dog", 30.0).unwrap();
    let marks = |n: &str| b.make(n).unwrap().remove(0);
    for n in ["walk", "trot", "run", "sneak"] { let t = marks(n); let slid = b.slides(&t); assert!(slid < 0.01, "{n} slides {slid}") }
    // walk: left hind, left front, right hind, right front
    let t = marks("walk");
    let order: Vec<&str> = t.marks.iter().map(|m| &*m.what).collect();
    assert_eq!(order, ["left_hind_foot", "left_front_foot", "right_hind_foot", "right_front_foot"]);
    // trot: across, both at once
    let t = marks("trot");
    assert!(first(&t.marks, "left_hind_foot").abs_diff(first(&t.marks, "right_front_foot")) <= 1);
    assert!(first(&t.marks, "right_hind_foot").abs_diff(first(&t.marks, "left_front_foot")) <= 1);
    assert!(first(&t.marks, "left_hind_foot").abs_diff(first(&t.marks, "right_hind_foot")) >= t.frames.len() / 3);
    // a gallop: the hind feet nearly together, then the front feet
    let t = marks("run");
    assert!(first(&t.marks, "left_hind_foot").abs_diff(first(&t.marks, "right_hind_foot")) <= t.frames.len() / 4);
    assert!(t.way().length() > 2.0 * marks("walk").way().length());
    // it jumps off its hind feet: they push where they are; nothing is dragged over the ground when it leaps at something
    for n in ["jump", "attack"] { let slid = b.slides(&marks(n)); assert!(slid < 0.02, "{n} slides {slid}") }
}

#[test]
fn small_beasts_do_not_flicker() {
    let mut s = new();
    dog(&mut s);
    let time = |s: &Session, n: &str| (Beast::new(&s.doc, "Dog", 60.0).unwrap().make(n).unwrap().remove(0).frames.len() - 1) as f32 / 60.0;
    let large = ["walk", "trot", "run"].map(|n| time(&s, n));
    s.doc.object_mut("Dog").unwrap().scale = Vec3::splat(0.12);
    let small = ["walk", "trot", "run"].map(|n| time(&s, n));
    for (i, least) in [0.6, 0.4, 0.34].into_iter().enumerate() {
        assert!(small[i] < large[i] && (small[i] - least).abs() < 0.02, "{large:?} {small:?}");
    }
}

#[test]
fn a_griffin_folds_its_wings_and_flies() {
    let mut s = new();
    four_legs(&mut s, "Griffin", true);
    let b = Beast::new(&s.doc, "Griffin", 30.0).unwrap();
    assert!(b.winged());
    let bone = |n: &str| (0..b.tree.rest.len()).find(|i| b.tree.bone_name(*i) == n).unwrap();
    // where the tip of a wing is, from its root, in every picture; and how high the hips are
    let tips = |t: &Take, n: &str| -> Vec<Vec3> { let (r, e) = (bone(&format!("wing.{n}")), bone(&format!("wing2.{n}"))); t.frames.iter().map(|f| { let j = b.tree.joints(f); b.tree.carry(&j, e, b.tree.tail[e]) - j[r].at }).collect() };
    let high = |t: &Take, i: usize| b.tree.joints(&t.frames[i])[bone("hips")].at.z;
    let one = |n: &str| b.make(n).unwrap().remove(0);
    let arm = 1.14;
    for n in ["idle", "walk", "trot", "sneak", "eat"] {
        for (side, k) in [("L", 1.0), ("R", -1.0)] { for p in tips(&one(n), side) { assert!(p.x * k < 0.35 * arm && p.x * k > -0.05 * arm && p.y > 0.2 * arm, "{n}: a folded wing ends at {p}") } }
    }
    for n in ["run", "jump", "flap", "take_off", "land"] {
        let t = one(n);
        let (l, r) = (tips(&t, "L"), tips(&t, "R"));
        assert!(l.iter().zip(&r).all(|(a, b)| (a.x + b.x).abs() < 0.12 * arm && (a.z - b.z).abs() < 0.12 * arm), "{n}: both wings do the same");
        let z = |f: fn(f32, f32) -> f32, start: f32| l.iter().map(|p| p.z).fold(start, f);
        assert!(z(f32::max, f32::MIN) - z(f32::min, f32::MAX) > 0.6 * arm, "{n}: the wings beat");
        assert!(l.iter().any(|p| p.x > 0.7 * arm), "{n}: they are open");
        for f in &t.frames { let j = b.tree.joints(f); for w in ["wing1.L", "wing2.R"] { let w = bone(w); assert!(b.tree.carry(&j, w, b.tree.tail[w]).z > -0.01, "{n}: a wing goes into the ground") } }
    }
    // up, on, and down again without a jump between the clips
    let (up, flap, glide, down) = (one("take_off"), one("flap"), one("glide"), one("land"));
    let last = up.frames.len() - 1;
    assert!((high(&up, last) - high(&flap, 0)).abs() < 0.12 && (high(&glide, 0) - high(&down, 0)).abs() < 0.12, "{} {} {} {}", high(&up, last), high(&flap, 0), high(&glide, 0), high(&down, 0));
    assert!((tips(&up, "L")[last] - tips(&flap, "L")[0]).length() < 0.35 * arm);
    assert!((high(&down, down.frames.len() - 1) - high(&one("idle"), 0)).abs() < 0.05);
    // a dog cannot
    dog(&mut s);
    let e = Beast::new(&s.doc, "Dog", 30.0).unwrap().make("flap").err().unwrap().to_string();
    assert!(e.contains("flap") && e.contains("trot") && !e.contains("glide"), "{e}");
}

/// How far the index finger is bent: 0 = straight, 180 = its last part looks back.
fn bent(p: &Person, t: &Take, i: usize, side: usize) -> f32 {
    let j = p.tree.joints(&t.frames[i]);
    let v: Vec<usize> = (0..3).map(|k| p.f.bones.fingers[side].iter().find(|x| x.1 == 1 && x.2 == k).unwrap().0).collect();
    let end = p.tree.carry(&j, v[2], p.tree.tail[v[2]]);
    v.windows(2).map(|w| (j[w[1]].at - j[w[0]].at).normalize()).chain([(end - j[v[2]].at).normalize()]).collect::<Vec<_>>().windows(2).map(|w| w[0].angle_between(w[1]).to_degrees()).sum()
}

#[test]
fn hands_do_what_the_move_asks() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let bare = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let mid = |p: &Person, n: &str, side: usize| { let t = p.make(n).unwrap().remove(0); let v: Vec<f32> = (0..t.frames.len()).map(|i| bent(p, &t, i, side)).collect(); (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(0.0, f32::max), t) };
    let (_, idle, _) = mid(&bare, "idle", LEFT);
    let (_, walk, _) = mid(&bare, "walk", LEFT);
    let (least, run, _) = mid(&bare, "run", LEFT);
    let (_, fist, t) = mid(&bare, "attack_light", RIGHT);
    let (fall, _, _) = mid(&bare, "die", LEFT);
    assert!(idle < 60.0 && walk < 60.0, "idle {idle}, walk {walk}");
    assert!(least > 60.0 && run < 120.0, "a runner's hands are half closed: {least} to {run}");
    let hit = first(&t.marks, "hit");
    assert!(fist > 150.0 && bent(&bare, &t, hit, RIGHT) > 150.0 && bent(&bare, &t, hit, LEFT) > 150.0, "a blow without a weapon is a fist: {fist}");
    assert!(fall < 20.0, "who falls opens the hands: {fall}");
    // around the shaft all the time
    hammer(&mut s, &rig);
    let f = Figure::new(&s.doc, &rig).unwrap();
    let armed = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), Held::find(&s.doc, &f), 30.0).unwrap();
    for n in ["idle", "run", "attack_heavy"] { let (a, b, _) = mid(&armed, n, RIGHT); assert!(a > 60.0 && b < 150.0, "{n}: the hand on the shaft is bent by {a} to {b}") }
}

#[test]
fn faces_go_with_the_moves() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let armature = match &s.doc.object(&rig).unwrap().data { ObjectData::Armature(a) => a.clone(), _ => unreachable!() };
    let ask = json!({ "object": &rig, "moves": ["idle", "walk", "attack_light", "hit", "die"], "fps": 30 });
    let r = s.call("asset.move", ask.clone()).unwrap().result;
    let check = |s: &Session, r: &Value, map: &str| {
        let clip = |n: &str| r["moves"].as_array().unwrap().iter().find(|m| m["name"] == n).unwrap().clone();
        let value = |n: &str, e: &str, t: f32| {
            let c = clip(n);
            let names: Vec<String> = c["actions"].as_array().map_or(vec![c["action"].as_str().unwrap().into()], |a| a.iter().map(|x| x.as_str().unwrap().into()).collect());
            names.iter().find_map(|a| at(&s.doc.actions[&**a], &format!("{map}[\"{e}\"]"), 0, t)).unwrap_or_else(|| panic!("{n} says nothing about {e}"))
        };
        let last = |n: &str| clip(n)["frames"][1].as_f64().unwrap() as f32;
        // two blinks or more, and not like a clock
        let shut: Vec<f32> = (1..last("idle") as i32).map(|t| t as f32).filter(|t| value("idle", "blink", *t) > 0.99 && value("idle", "blink", t - 1.0) < 0.99).collect();
        assert!(shut.len() >= 2, "{shut:?}");
        let round = last("idle") - 1.0;
        let gaps: Vec<f32> = (0..shut.len()).map(|i| (shut[(i + 1) % shut.len()] - shut[i]).rem_euclid(round)).collect();
        assert!(gaps.iter().any(|g| (g - round / shut.len() as f32).abs() > 0.1 * round / shut.len() as f32), "{gaps:?}");
        let mark = |n: &str, what: &str| 1.0 + 30.0 * clip(n)["marks"].as_array().unwrap().iter().find(|m| m["what"] == what).unwrap()["at"].as_f64().unwrap() as f32;
        let hit = mark("attack_light", "hit");
        assert!(value("attack_light", "aa", hit) > 0.6 && value("attack_light", "angry", hit) > 0.7 && (0.2..0.5).contains(&value("attack_light", "blink", hit)));
        assert!(value("hit", "blink", mark("hit", "hurt") + 1.0) > 0.7);
        // who is dead keeps the eyes shut, the next clip opens them
        assert!(value("die", "blink", last("die")) == 1.0 && value("die", "aa", last("die")) > 0.1);
        for n in ["walk", "attack_light", "hit"] { for e in ["blink", "angry", "aa"] { assert_eq!((value(n, e, 1.0), value(n, e, last(n))), (0.0, 0.0), "{n} {e}") } }
    };
    check(&s, &r, "expressions");
    // a head from asset.face: the skeleton knows nothing of it, the mesh has the shape keys
    s.doc.armature_mut(&armature).unwrap().expressions.clear();
    let r = s.call("asset.move", ask).unwrap().result;
    assert_eq!(r["moves"][0]["actions"].as_array().unwrap().len(), 2, "{r}");
    check(&s, &r, "shape_keys");
}

/// The dwarf who hit with the end of the handle (25 Dec): in the picture the hand is close to the head of the axe.
#[test]
fn an_axe_held_below_its_head_strikes_with_the_head() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    s.call("pose.reset", json!({ "armature": rig })).unwrap();
    let f = Figure::new(&s.doc, &rig).unwrap();
    let hand = f.mark(&f.rest, "palmR").unwrap();
    let long = 0.6 * f.size.height;
    // Z points forward; a third of it is in front of the hand
    s.call("object.add", json!({ "type": "cube", "name": "Axe", "size": [0.05 * long, 0.05 * long, long], "rotation": [90, 0, 0], "location": [hand.x, hand.y + 0.2 * long, hand.z] })).unwrap();
    s.call("object.origin", json!({ "objects": "Axe", "to": [hand.x, hand.y, hand.z] })).unwrap();
    s.call("object.parent", json!({ "objects": "Axe", "parent": rig, "bone": f.bone_name(f.bones.arm[RIGHT][2]) })).unwrap();
    let h = Held::find(&s.doc, &Figure::new(&s.doc, &rig).unwrap()).unwrap();
    assert!(h.tip.y < 0.0 && h.tip.length() < 0.6 * h.butt.length(), "tip {} butt {}", h.tip, h.butt);
}

#[test]
fn a_heavy_blow_ends_on_the_ground() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    hammer(&mut s, &rig);
    let r = s.call("asset.move", json!({ "object": "Grub", "moves": ["attack", "die", "walk"], "style": "goblin" })).unwrap().result;
    let heavy = r["moves"].as_array().unwrap().iter().find(|m| m["name"] == "attack_heavy").unwrap();
    assert!(heavy["marks"].as_array().unwrap().iter().any(|m| m["what"] == "hit"), "{heavy}");
    let f = Figure::new(&s.doc, &rig).unwrap();
    let p = Person::new(&s.doc, &rig, people::style("goblin").unwrap(), Held::find(&s.doc, &f), 30.0).unwrap();
    let held = p.held.clone().expect("the hammer is found");
    let hand = f.bones.arm[RIGHT][2];
    let low = |t: &Take, i: usize| { let j = p.tree.joints(&t.frames[i]); held.points.iter().map(|q| p.tree.carry(&j, hand, *q).z).fold(f32::MAX, f32::min) / f.size.height };
    let t = p.make("attack_heavy").unwrap().remove(0);
    let hit = first(&t.marks, "hit");
    assert!(low(&t, hit).abs() < 0.04, "at the hit the hammer is {} of the height over the ground", low(&t, hit));
    for n in ["attack_heavy", "die", "walk", "run"] {
        let t = p.make(n).unwrap().remove(0);
        for i in 0..t.frames.len() { assert!(low(&t, i) > -0.02, "{n}: the hammer is {} deep in the ground at picture {i}", low(&t, i)) }
    }
    let t = p.make("die").unwrap().remove(0);
    assert!(low(&t, t.frames.len() - 1) < 0.05, "it lies there and the hammer hangs in the air");
    // it does not stand upright beside somebody who lies
    let up = |t: &Take, i: usize| { let j = p.tree.joints(&t.frames[i]); (p.tree.carry(&j, hand, held.grip + held.tip) - p.tree.carry(&j, hand, held.grip)).normalize().z };
    for i in t.frames.len() - 8..t.frames.len() { assert!(up(&t, i).abs() < 0.5, "the hammer stands up by {} at picture {i}", up(&t, i)) }
    // carried beside the hip it keeps its direction, whatever the arm does
    let mut long = held.clone();
    long.both = true;
    let p = Person::new(&s.doc, &rig, people::style("goblin").unwrap(), Some(long), 30.0).unwrap();
    for n in ["idle", "walk", "run", "sprint"] {
        let t = p.make(n).unwrap().remove(0);
        let ways: Vec<Vec3> = t.frames.iter().map(|f| { let j = p.tree.joints(f); (p.tree.carry(&j, hand, held.grip + held.tip) - p.tree.carry(&j, hand, held.grip)).normalize() }).collect();
        for w in &ways {
            assert!(w.y < -0.3 && w.z < 0.25 && w.x * if held.side == LEFT { 1.0 } else { -1.0 } > 0.0, "{n}: the hammer does not point forward beside the hip: {w}");
            assert!(w.angle_between(ways[0]) < 0.35, "{n}: the hammer turns by {} degrees", w.angle_between(ways[0]).to_degrees());
        }
    }
    // arms that reach the shaft without going through the belly: both hands hold it when it hits
    let other = f.bones.arm[LEFT][2];
    let t = p.make("attack_heavy").unwrap().remove(0);
    let j = p.tree.joints(&t.frames[first(&t.marks, "hit")]);
    let (from, to) = (p.tree.carry(&j, hand, held.grip + held.butt), p.tree.carry(&j, hand, held.grip + held.tip));
    let palm = p.tree.carry(&j, other, f.marks["palmL"].1);
    let near = from + (to - from) * ((palm - from).dot(to - from) / (to - from).length_squared()).clamp(0.0, 1.0);
    assert!(palm.distance(near) < 0.05 * f.size.height, "the second hand is {} away from the shaft", palm.distance(near));
}

/// Never a hand that hovers beside the shaft: it holds it, or it is somewhere else.
#[test]
fn the_second_hand_holds_or_lets_go() {
    for (preset, style) in [("boy", "neutral"), ("boy", "goblin"), ("chibi_girl", "neutral"), ("office_man", "heavy")] {
        let mut s = new();
        let rig = person(&mut s, preset);
        hammer(&mut s, &rig);
        let f = Figure::new(&s.doc, &rig).unwrap();
        let (hand, other) = (f.bones.arm[RIGHT][2], f.bones.arm[LEFT][2]);
        let mut held = Held::find(&s.doc, &f).expect("the hammer is found");
        // thin and long: there is room for a second hand
        held.both = true;
        let p = Person::new(&s.doc, &rig, people::style(style).unwrap(), Some(held.clone()), 30.0).unwrap();
        for n in ["attack_light", "attack_heavy"] {
            let t = p.make(n).unwrap().remove(0);
            let away: Vec<f32> = t.frames.iter().map(|x| {
                let j = p.tree.joints(x);
                let (from, to) = (p.tree.carry(&j, hand, held.grip + held.butt), p.tree.carry(&j, hand, held.grip + held.tip));
                let palm = p.tree.carry(&j, other, f.marks["palmL"].1);
                palm.distance(from + (to - from) * ((palm - from).dot(to - from) / (to - from).length_squared()).clamp(0.0, 1.0)) / f.size.height
            }).collect();
            let hit = first(&t.marks, "hit");
            // it takes hold of it in the first moment, a slow one in the first third of the way
            let swing = &away[5.min(hit - 1).max(hit / 3)..=hit];
            let (near, far) = (swing.iter().copied().fold(f32::MAX, f32::min), swing.iter().copied().fold(0.0, f32::max));
            assert!(far < 0.045 || away[hit] > 0.08, "{preset} {style} {n}: the second hand is {near} to {far} of the height away from the shaft");
        }
    }
}

/// An arm that is corrected to keep the weapon out of ground and body does not flip from one picture to the next.
#[test]
fn the_arm_with_the_weapon_does_not_jump() {
    for (preset, style) in [("boy", "neutral"), ("boy", "goblin"), ("chibi_girl", "neutral")] {
        let mut s = new();
        let rig = person(&mut s, preset);
        hammer(&mut s, &rig);
        let f = Figure::new(&s.doc, &rig).unwrap();
        let p = Person::new(&s.doc, &rig, people::style(style).unwrap(), Held::find(&s.doc, &f), 30.0).unwrap();
        for n in ["idle", "walk", "walk_back", "crouch_walk", "turn_left", "sidestep_left", "pick_up", "stand_up", "dance"] {
            let t = p.make(n).unwrap().remove(0);
            for b in f.bones.arm[RIGHT] {
                let by: Vec<f32> = t.frames.windows(2).map(|w| w[0].turn[b].angle_between(w[1].turn[b]).to_degrees()).collect();
                for i in 1..by.len() - 1 { assert!(by[i] < 20.0 || by[i] < 3.0 * by[i - 1].max(by[i + 1]), "{preset} {style} {n}: bone {b} jumps by {} degrees at picture {i}: {:?}", by[i], &by[i.saturating_sub(3)..(i + 4).min(by.len())]) }
            }
        }
    }
}

/// The ball of each foot at every picture, and whether it is on the ground.
fn balls(p: &Person, t: &Take, side: usize) -> (Vec<Vec3>, Vec<bool>) {
    let foot = p.f.bones.leg[side][2];
    let high = p.f.sole[side].roll.z - p.f.sole[side].ball.z;
    let at: Vec<Vec3> = t.frames.iter().map(|x| { let j = placed(&p.tree.joints(x), x); j[foot].at + j[foot].turn * p.tree.rest[foot].turn.inverse() * p.f.sole[side].roll - Vec3::Z * high }).collect();
    let on = at.iter().map(|b| b.z < 0.012 * p.f.size.height).collect();
    (at, on)
}

#[test]
fn who_falls_lies_flat() {
    for preset in ["boy", "chibi_girl", "girl"] {
        let mut s = new();
        let rig = person(&mut s, preset);
        for style in ["neutral", "goblin", "heavy"] {
            let p = Person::new(&s.doc, &rig, people::style(style).unwrap(), None, 30.0).unwrap();
            let (b, tall) = (&p.f.bones, p.f.size.height);
            for n in ["die", "die_forward"] {
                let t = p.make(n).unwrap().remove(0);
                let j = p.tree.joints(t.frames.last().unwrap());
                let low = |bones: Vec<usize>| p.tree.lowest(&j, |x| bones.contains(&x)) / tall;
                let head = p.tree.below(b.head[0]);
                for (what, z) in [("hips", low(vec![b.hips])), ("chest", low(b.spine.clone())), ("head", low(head)), ("left foot", low(p.tree.below(b.leg[LEFT][2]))), ("right foot", low(p.tree.below(b.leg[RIGHT][2])))] {
                    // a big head keeps the chest off the ground
                    assert!((-0.02..if what == "chest" { 0.08 } else { 0.05 }).contains(&z), "{preset} {style} {n}: the {what} is {z} of the height above the ground at the end");
                }
                for side in [LEFT, RIGHT] {
                    let (at, on) = balls(&p, &t, side);
                    assert!(slide(&at, &on) < 0.012 * tall, "{preset} {style} {n}: foot {side} slides {}", slide(&at, &on));
                }
                // it comes down no faster than things fall
                let z: Vec<f32> = t.frames.iter().map(|x| p.tree.joints(x)[b.hips].at.z).collect();
                let fast = z.windows(2).map(|w| w[0] - w[1]).fold(0.0, f32::max) * p.fps;
                assert!(fast < 1.25 * (2.0 * 9.81 * z[0]).sqrt(), "{preset} {style} {n}: the hips fall with {fast} m/s");
            }
        }
    }
}

/// A box that hangs on a bone.
fn block(s: &mut Session, rig: &str, bone: &str, size: [f32; 3], mid: [f32; 3]) {
    let name = format!("{bone} block {}", s.doc.objects.len());
    s.call("object.add", json!({ "type": "cube", "name": name, "size": size, "location": mid })).unwrap();
    s.call("object.parent", json!({ "objects": name, "parent": rig, "bone": bone })).unwrap();
}
#[test]
fn a_beast_lies_on_its_trunk_and_not_on_its_ear() {
    let mut s = new();
    four_legs(&mut s, "Fox", false);
    block(&mut s, "Fox", "hips", [0.24, 0.24, 0.22], [0.0, 0.2, 0.5]);
    block(&mut s, "Fox", "chest", [0.26, 0.26, 0.26], [0.0, -0.18, 0.5]);
    block(&mut s, "Fox", "head", [0.26, 0.22, 0.2], [0.0, -0.46, 0.7]);
    for (n, k) in [("L", 1.0), ("R", -1.0)] {
        block(&mut s, "Fox", &format!("ear.{n}"), [0.08, 0.03, 0.2], [k * 0.2, -0.42, 0.88]);
        block(&mut s, "Fox", &format!("thigh.{n}"), [0.09, 0.14, 0.2], [k * 0.1, 0.23, 0.37]);
        block(&mut s, "Fox", &format!("shin.{n}"), [0.05, 0.06, 0.18], [k * 0.08, 0.26, 0.18]);
        block(&mut s, "Fox", &format!("foot.{n}"), [0.06, 0.12, 0.08], [k * 0.08, 0.28, 0.04]);
        block(&mut s, "Fox", &format!("hand.{n}"), [0.06, 0.1, 0.05], [k * 0.08, -0.27, 0.025]);
    }
    let b = Beast::new(&s.doc, "Fox", 30.0).unwrap();
    let t = b.make("die").unwrap().remove(0);
    let j = b.tree.joints(t.frames.last().unwrap());
    let low = |names: &[&str]| b.tree.lowest(&j, |x| names.contains(&b.tree.bone_name(x))) / b.tree.size;
    for (what, z) in [("hips", low(&["hips"])), ("chest", low(&["chest"])), ("head", low(&["head"]))] {
        assert!((-0.015..0.03).contains(&z), "the {what} is {z} of the height above the ground at the end");
    }
    for n in ["ear.L", "ear.R", "thigh.L", "shin.L", "foot.L", "hand.L", "thigh.R", "shin.R", "foot.R", "hand.R"] {
        assert!(low(&[n]) > -0.02, "{n} is {} of the height in the ground", low(&[n]));
    }
}
/// The dwarf whose hand went through the belly while running (26 Dec): the arms swing around a body as wide as it is.
#[test]
fn hands_swing_around_a_wide_belly() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let slim = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let (tall, b) = (slim.f.size.height, slim.f.bones.spine[0]);
    let (mid, half) = (slim.f.rest[b].at, vec3(0.22, 0.2, 0.2) * tall);
    // a buckle does not count as belly: this has as many points as a real one
    s.call("object.add", json!({ "type": "sphere", "name": "Belly", "size": (2.0 * half).to_array(), "location": mid.to_array() })).unwrap();
    s.call("object.parent", json!({ "objects": "Belly", "parent": rig, "bone": slim.f.bone_name(b) })).unwrap();
    let wide = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    // how deep a palm gets into it
    let deep = |p: &Person, t: &Take| t.frames.iter().flat_map(|f| {
        let j = p.tree.joints(f);
        [LEFT, RIGHT].map(|side| {
            let palm = p.tree.carry(&j, p.f.bones.arm[side][2], p.f.marks[["palmL", "palmR"][side]].1);
            let v = p.tree.turned(&j, b).inverse() * (palm - j[b].at) + p.tree.rest[b].at - mid;
            (1.0 / (v / half).length().max(0.01) - 1.0) * v.length() / tall
        })
    }).fold(f32::MIN, f32::max);
    for n in ["run", "sprint"] {
        let [without, with] = [&slim, &wide].map(|p| deep(p, &p.make(n).unwrap()[0]));
        assert!(without > 0.02, "{n}: the belly is not in the way: {without}");
        assert!(with < 0.015, "{n}: a palm is {with} of the height in the belly");
    }
}

/// The samurai whose forearms went into the cheeks (26 Dec): a head wider than the shoulders. The arms go around it, the
/// blow lands at the same moment and in the same place, and the arm is not flung about.
#[test]
fn arms_go_around_a_big_head() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let plain = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let (tall, b) = (plain.f.size.height, *plain.f.bones.head.last().unwrap());
    let (mid, half) = (plain.f.rest[b].at + vec3(0.0, -0.01, 0.11) * tall, vec3(0.2, 0.17, 0.15) * tall);
    s.call("object.add", json!({ "type": "sphere", "name": "Ball", "size": (2.0 * half).to_array(), "location": mid.to_array() })).unwrap();
    s.call("object.parent", json!({ "objects": "Ball", "parent": rig, "bone": plain.f.bone_name(b) })).unwrap();
    let big = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let deep = |p: &Person, t: &Take| t.frames.iter().flat_map(|f| {
        let j = p.tree.joints(f);
        [LEFT, RIGHT].map(|side| {
            let [_, fore, hand] = p.f.bones.arm[side];
            let palm = p.tree.carry(&j, hand, p.f.marks[["palmL", "palmR"][side]].1);
            [j[fore].at.lerp(j[hand].at, 0.5), j[hand].at, palm].map(|at| {
                let v = p.tree.turned(&j, b).inverse() * (at - j[b].at) + p.tree.rest[b].at - mid;
                (1.0 / (v / half).length().max(0.01) - 1.0) * v.length() / tall
            }).into_iter().fold(f32::MIN, f32::max)
        })
    }).fold(f32::MIN, f32::max);
    let wrist = |p: &Person, t: &Take, side: usize| -> Vec<Vec3> { t.frames.iter().map(|f| p.tree.joints(f)[p.f.bones.arm[side][2]].at / tall).collect() };
    let fastest = |v: &[Vec3]| v.windows(2).map(|w| w[0].distance(w[1])).fold(0.0, f32::max);
    for n in ["attack_heavy", "wave", "cheer"] {
        let [a, z] = [&plain, &big].map(|p| p.make(n).unwrap().remove(0));
        let (was, is) = (deep(&plain, &a), deep(&big, &z));
        assert!(was > 0.02, "{n}: the head is not in the way: {was}");
        assert!(is < 0.005, "{n}: an arm is {is} of the height in the head");
        assert_eq!(a.marks, z.marks, "{n}");
        for side in [LEFT, RIGHT] {
            let (a, z) = (wrist(&plain, &a, side), wrist(&big, &z, side));
            assert!(fastest(&z) < 1.35 * fastest(&a), "{n}: the arm is flung: {} instead of {} heights in one picture", fastest(&z), fastest(&a));
            assert!(a[0].distance(z[0]) < 0.03 || n == "cheer", "{n}: it begins {} away from how it stands", a[0].distance(z[0]));
        }
        if n == "attack_heavy" {
            let hit = first(&a.marks, "hit");
            for side in [LEFT, RIGHT] { let far = wrist(&plain, &a, side)[hit].distance(wrist(&big, &z, side)[hit]); assert!(far < 0.06, "the blow lands {far} of the height away") }
        }
    }
}

/// The arm goes around the body, and the weapon does what the move meant: it points where it would point without the body.
#[test]
fn a_weapon_keeps_its_way_around_a_body() {
    for (preset, style) in [("boy", "neutral"), ("boy", "goblin"), ("office_man", "heavy")] {
        for both in [false, true] {
            let mut s = new();
            let rig = person(&mut s, preset);
            hammer(&mut s, &rig);
            let f = Figure::new(&s.doc, &rig).unwrap();
            let (tall, belly, head) = (f.size.height, f.bones.spine[0], *f.bones.head.last().unwrap());
            // a wide belly and a big head, so that the arms have to go around
            for (name, b, mid, size) in [("Belly", belly, f.rest[belly].at, vec3(0.4, 0.34, 0.36)), ("Ball", head, f.rest[head].at + vec3(0.0, -0.01, 0.11) * tall, vec3(0.4, 0.34, 0.3))] {
                s.call("object.add", json!({ "type": "sphere", "name": name, "size": (size * tall).to_array(), "location": mid.to_array() })).unwrap();
                s.call("object.parent", json!({ "objects": name, "parent": rig, "bone": f.bone_name(b) })).unwrap();
            }
            let f = Figure::new(&s.doc, &rig).unwrap();
            let mut held = Held::find(&s.doc, &f).expect("the hammer is found");
            held.both = both;
            let make = || Person::new(&s.doc, &rig, people::style(style).unwrap(), Some(held.clone()), 30.0).unwrap();
            let (around, meant) = (make(), make().as_meant());
            let hand = f.bones.arm[held.side][2];
            for n in ["attack_light", "attack_heavy", "block"] {
                let [was, is] = [&meant, &around].map(|p| p.make(n).unwrap()[0].frames.iter().map(|x| { let j = p.tree.joints(x); (p.tree.turned(&j, hand) * held.tip).normalize() }).collect::<Vec<Vec3>>());
                let off = was.iter().zip(&is).map(|(a, b)| a.angle_between(*b).to_degrees()).fold(0.0, f32::max);
                let [a, b] = [&was, &is].map(|v| v.windows(2).map(|w| w[0].angle_between(w[1]).to_degrees()).fold(0.0, f32::max));
                // with both hands it gives way where the second arm would not reach around the belly
                assert!(off < if both { 20.0 } else { 1.0 }, "{preset} {style} both {both} {n}: the weapon points {off} degrees away from where the move meant it");
                assert!(b < a + 1.0, "{preset} {style} both {both} {n}: it turns by {b} degrees in one picture, {a} without the body");
            }
        }
    }
}

#[test]
fn a_wide_hat_does_not_lift_the_seat() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let f = Figure::new(&s.doc, &rig).unwrap();
    let (tall, top) = (f.size.height, f.rest[*f.bones.head.last().unwrap()].at);
    let head = s.doc.armature(match &s.doc.object(&rig).unwrap().data { ObjectData::Armature(a) => a, _ => unreachable!() }).unwrap().bones.get_index(*f.bones.head.last().unwrap()).unwrap().0.clone();
    block(&mut s, &rig, &head, [0.7 * tall, 0.7 * tall, 0.02 * tall], [top.x, top.y, 0.97 * tall]);
    let p = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let t = p.make("die").unwrap().remove(0);
    let j = p.tree.joints(t.frames.last().unwrap());
    let low = |b: usize| p.tree.lowest(&j, |x| x == b) / tall;
    assert!((-0.02..0.03).contains(&low(p.f.bones.hips)), "the seat is {} of the height above the ground", low(p.f.bones.hips));
    let all = (0..j.len()).map(low).fold(f32::MAX, f32::min);
    assert!(all > -0.03, "something is {all} of the height in the ground");
}

#[test]
fn feet_stand_or_step() {
    for preset in ["boy", "chibi_girl"] {
        let mut s = new();
        let rig = person(&mut s, preset);
        for style in ["neutral", "goblin"] {
            let p = Person::new(&s.doc, &rig, people::style(style).unwrap(), None, 30.0).unwrap();
            for n in ["attack_light", "attack_heavy", "block", "hit", "pick_up", "jump_start", "jump_land"] {
                let t = p.make(n).unwrap().remove(0);
                for side in [LEFT, RIGHT] {
                    let (at, on) = balls(&p, &t, side);
                    assert!(slide(&at, &on) < 0.012 * p.f.size.height, "{preset} {style} {n}: foot {side} slides {}", slide(&at, &on));
                }
            }
        }
    }
}

#[test]
fn a_jump_crouches_stretches_and_tucks() {
    let mut s = new();
    let rig = person(&mut s, "boy");
    let p = Person::new(&s.doc, &rig, people::style("neutral").unwrap(), None, 30.0).unwrap();
    let leg = p.f.size.leg;
    let hips = |t: &Take| -> Vec<f32> { t.frames.iter().map(|x| p.tree.joints(x)[p.f.bones.hips].at.z / leg).collect() };
    let up = p.make("jump_start").unwrap().remove(0);
    let (z, off) = (hips(&up), first(&up.marks, "takeoff"));
    let low = z[..off].iter().copied().fold(f32::MAX, f32::min);
    assert!((0.25..0.42).contains(&(z[0] - low)) && z[off] > z[0], "it goes down by {} leg lengths and leaves the ground {} above its stand", z[0] - low, z[off] - z[0]);
    // knees up at the top: the feet come near the hips
    let near = up.frames[off..].iter().map(|x| { let j = p.tree.joints(x); j[p.f.bones.hips].at.z - j[p.f.bones.leg[LEFT][2]].at.z }).fold(f32::MAX, f32::min) / leg;
    assert!(near < 0.75, "the legs hang: {near}");
    let air = p.make("jump_fall").unwrap().remove(0);
    assert!(air.frames.iter().all(|x| p.tree.lowest(&p.tree.joints(x), |_| true) > 0.02 * p.tree.size));
    let down = p.make("jump_land").unwrap().remove(0);
    let (z, on) = (hips(&down), first(&down.marks, "land"));
    let low = z.iter().copied().fold(f32::MAX, f32::min);
    assert!(z[on] - low > 0.25 && z[on] - low < 0.5, "it lands stiff: {}", z[on] - low);
}

#[test]
fn moves_in_words() {
    let mut s = new();
    person(&mut s, "girl");
    let r = s.call("asset.move", json!({ "object": "Grub", "moves": [
        { "name": "smash", "words": "jumps up and smashes the ground", "keys": ".25~ mv:0,-.05,-.27 hi:30,0,0 sp:14,0,0 ; .18> air mv:0,.1,.45 al:20,8,0,60 aa:158,20,10,60 go:0,.6,0 !takeoff ; .14< mv:0,.1,-.3 hi:30,0,0 sp:26,0,0 af:.12,0,18,0 aa:14,62,-10,8 go:0,1.2,0 !hit ; .3= ; .45~ ." },
        { "move": "walk", "name": "stroll", "seconds": 1.5, "style": "tired" }
    ] })).unwrap().result;
    let m = r["moves"].as_array().unwrap();
    assert_eq!(m[0]["name"], "smash");
    assert_eq!(m[0]["loop"], false);
    let hit = m[0]["marks"].as_array().unwrap().iter().find(|m| m["what"] == "hit").unwrap()["at"].as_f64().unwrap();
    assert!((0.4..0.75).contains(&hit), "{hit}");
    assert_eq!(m[1]["name"], "stroll");
    assert!((m[1]["seconds"].as_f64().unwrap() - 1.5).abs() < 0.04 && m[1]["loop"] == true);

    let mut wrong = |v: Value| s.call("asset.move", json!({ "object": "Grub", "moves": [v] })).unwrap_err().to_string();
    let e = wrong(json!("fly"));
    assert!(e.contains("fly") && e.contains("walk") && e.contains("jump"), "{e}");
    let e = wrong(json!({ "name": "x", "keys": ".3~ armm:3" }));
    assert!(e.contains("armm"), "{e}");
    let e = wrong(json!({ "move": "walk", "style": "goblinish" }));
    assert!(e.contains("goblinish") && e.contains("heavy"), "{e}");
    s.call("object.add", json!({ "type": "cube", "name": "Stone" })).unwrap();
    let e = s.call("asset.move", json!({ "object": "Stone" })).unwrap_err().to_string();
    assert!(e.contains("asset.rig"), "{e}");
}

#[test]
fn parts_move_as_far_as_they_can() {
    let mut s = new();
    let mut part = |name: &str, at: [f32; 3], props: Value| {
        s.call("object.add", json!({ "type": "cube", "name": name, "size": 0.4, "location": at })).unwrap();
        if name != "Car" { s.call("object.parent", json!({ "objects": name, "parent": "Car" })).unwrap(); }
        for (k, v) in props.as_object().unwrap() { s.doc.object_mut(name).unwrap().props.insert(k.clone(), v.clone()); }
    };
    part("Car", [0.0, 0.0, 0.5], json!({ "asset_kind": "vehicle" }));
    for (n, x, y) in [("wheel_FL", 0.7, -1.0), ("wheel_FR", -0.7, -1.0), ("wheel_BL", 0.7, 1.0), ("wheel_BR", -0.7, 1.0)] {
        part(n, [x, y, 0.3], json!({ "joint": "wheel", "axis": [1, 0, 0], "radius": 0.3, "steer": y < 0.0 }));
    }
    let r = s.call("asset.move", json!({ "object": "Car", "moves": ["drive"] })).unwrap().result;
    let c = &r["moves"][0];
    assert_eq!(c["loop"], true);
    let (speed, sec) = (c["speed"].as_f64().unwrap(), c["seconds"].as_f64().unwrap());
    // whole turns of the wheel, and the way that belongs to them
    let round = speed * sec / (2.0 * std::f64::consts::PI * 0.3);
    assert!((round - round.round()).abs() < 0.01 && round > 0.5, "{round} turns");
}
