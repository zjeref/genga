//! A film from a script: what comes out, what stays when the script changes, what is said about mistakes.
use genga_anime::motion::{Figure, stances};
use genga_core::*;
use genga_ops::Session;

fn session() -> Session {
    let mut s = Session::new();
    s.call("file.new", json!({ "empty": true })).unwrap();
    s
}
/// A second of 200 Hz per `seconds`, swelling four times a second like syllables.
fn voice(name: &str, seconds: f32) -> String {
    let path = std::env::temp_dir().join(format!("genga_plan_{}_{name}.wav", std::process::id()));
    let n = (seconds * 16000.0) as u32;
    let mut b: Vec<u8> = vec![];
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    for x in [1u16, 1] { b.extend(x.to_le_bytes()) }
    b.extend(16000u32.to_le_bytes());
    b.extend(32000u32.to_le_bytes());
    for x in [2u16, 16] { b.extend(x.to_le_bytes()) }
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f32 / 16000.0;
        let x = (t * 200.0 * std::f32::consts::TAU).sin() * (0.5 - 0.5 * (t * 4.0 * std::f32::consts::TAU).cos()) * 0.6;
        b.extend(((x * 32000.0) as i16).to_le_bytes());
    }
    std::fs::write(&path, b).unwrap();
    path.to_string_lossy().into()
}
fn plan(script: &str) -> Value {
    json!({
        "fps": 24, "size": [640, 360], "script": script,
        "cast": { "Mira": { "preset": "girl" }, "Ken": { "preset": "boy" } },
        "places": {
            "Street": { "build": [{ "op": "object.add", "type": "plane", "name": "Road", "size": 30 }], "marks": { "corner": [2, 0] } },
            "Room": { "build": [{ "op": "object.add", "type": "plane", "name": "Floor", "size": 12 }, { "op": "object.add", "type": "cube", "name": "Lamp", "size": [0.2, 0.2, 1.2], "location": [1.5, 1.5, 0.6] }] },
        },
    })
}
const STREET: &str = "SCENE Street\nMira at [-0.6, 0] facing Ken\nKen at [0.6, 0] facing Mira\nMira (happy, to Ken): There you are!\nKen waves\n";
const ROOM: &str = "SCENE Room {\"ref\": \"page 2\"}\nKen at [0, 0]\nSHOT medium of Ken, box 0.1 0.2 0.5 1 {\"ref\": \"page 2 panel 1\"}\nKen (sad): I should have stayed.\nKen walks to [1, -1]\nSHOT wide of Ken\nWAIT 1\n";

/// How somebody stands during a scene (without breath, which goes through the whole film), and where the cameras are.
fn poses(s: &mut Session, who: &str, frames: [f64; 2]) -> [Vec<Vec3>; 2] {
    let at: Vec<f32> = (0..7).map(|i| (frames[0] + (frames[1] - frames[0]) * i as f64 / 6.0).round() as f32).collect();
    let f = Figure::new(&s.doc, who).unwrap();
    let v: Vec<Vec3> = stances(&s.doc, &f, &at, Some("Mood")).unwrap().iter().flat_map(|x| [x.at, x.hips].into_iter().chain(x.turn.iter().map(|q| *q * vec3(0.3, 0.5, 0.8))).collect::<Vec<_>>()).collect();
    let mut c = vec![];
    for x in at {
        let e = s.eval_at(x);
        let mut cameras: Vec<&String> = e.objects.keys().filter(|n| n.starts_with("Shot ")).collect();
        cameras.sort();
        c.extend(cameras.iter().map(|n| Vec3::from(e.objects[*n].matrix_world.translation)));
    }
    [v, c]
}
fn frames(v: &Value, i: usize) -> [f64; 2] {
    [v["scenes"][i]["frames"][0].as_f64().unwrap(), v["scenes"][i]["frames"][1].as_f64().unwrap()]
}

#[test]
fn check_returns_the_film_as_data_and_changes_nothing() {
    let mut s = session();
    let r = s.call("film.check", plan(&format!("{STREET}{ROOM}"))).unwrap().result;
    assert_eq!(r["ok"], true, "{r}");
    assert!(s.doc.objects.is_empty() && s.doc.scene.props.is_empty());
    assert_eq!(r["scenes"].as_array().unwrap().len(), 2);
    let room = &r["scenes"][1];
    assert_eq!((&room["place"], &room["ref"], &room["line"]), (&json!("Room"), &json!("page 2"), &json!(6)));
    let said = room["lines"].as_array().unwrap().iter().find(|l| !l["says"].is_null()).unwrap();
    assert_eq!((&said["who"], &said["line"], &said["feeling"]), (&json!("Ken"), &json!(9), &json!("sad")));
    assert!(said["seconds"].as_f64().unwrap() > 0.8, "{said}");
    assert_eq!(r["lines_without_sound"], json!([4, 9]));
    let shot = &room["shots"][0];
    assert_eq!((&shot["ref"], &shot["line"]), (&json!("page 2 panel 1"), &json!(8)));
    // shots follow one another without gaps
    let end = shot["start"].as_f64().unwrap() + shot["seconds"].as_f64().unwrap();
    assert!((end - room["shots"][1]["start"].as_f64().unwrap()).abs() < 0.02, "{room}");
    assert!(r["seconds"].as_f64().unwrap() > 5.0);
}

#[test]
fn every_mistake_comes_with_its_line() {
    let mut s = session();
    let bad = "SCENE Street\nMira at [0, 0]\nMira wavs\nTom: Hello\nSHOT medum of Mira\nMira (furios): No!\nMira sits on Bank\nKen: Fine.\n";
    let r = s.call("film.check", plan(bad)).unwrap().result;
    assert_eq!(r["ok"], false);
    let lines: Vec<u64> = r["errors"].as_array().unwrap().iter().map(|e| e["line"].as_u64().unwrap()).collect();
    assert_eq!(lines, [3, 4, 5, 6, 7], "{r}");
    assert!(r["errors"][0]["error"].as_str().unwrap().contains("wave"), "{r}");
    assert!(r["errors"][1]["error"].as_str().unwrap().contains("not in the cast"), "{r}");
    assert!(r["errors"][2]["error"].as_str().unwrap().contains("medium"), "{r}");
    // and film.plan refuses it as a whole
    let e = s.call("film.plan", plan(bad)).unwrap_err().to_string();
    assert!(e.contains("line 3: `Mira wavs`") && e.contains("line 6"), "{e}");
    assert!(s.doc.objects.is_empty());
}

#[test]
fn a_change_makes_only_its_scene_anew() {
    let both = format!("{STREET}{ROOM}");
    let mut s = session();
    let a = s.call("film.plan", plan(&both)).unwrap().result;
    let count = |s: &Session| (s.doc.objects.len(), s.doc.actions.len(), s.doc.scene.strips.len(), s.doc.scene.markers.len());
    let first = count(&s);
    // the same again: everything stays
    let b = s.call("film.plan", json!({})).unwrap().result;
    assert!(b["scenes"].as_array().unwrap().iter().all(|x| x["unchanged"] == true), "{b}");
    assert_eq!(count(&s), first);
    assert_eq!((&a["shots"], &a["seconds"]), (&b["shots"], &b["seconds"]));

    // longer first scene: the second moves along
    let longer = format!("{STREET}Mira laughs\nMira: Let us go home before it rains.\n{ROOM}");
    let c = s.call("film.plan", json!({ "script": longer })).unwrap().result;
    assert!(c["scenes"][0]["unchanged"].is_null() && c["scenes"][1]["unchanged"] == true, "{c}");
    // and is the same as in a film that was made in one go
    let mut t = session();
    let d = t.call("film.plan", plan(&longer)).unwrap().result;
    assert_eq!(c["shots"], d["shots"]);
    assert_eq!(count(&s), count(&t));
    for (i, who) in [(0, "Mira"), (0, "Ken"), (1, "Ken")] {
        let (x, y) = (poses(&mut s, who, frames(&c, i)), poses(&mut t, who, frames(&d, i)));
        let off = |k: usize| x[k].iter().zip(&y[k]).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        // a camera goes by what it sees, and that breathes
        assert!(!x[0].is_empty() && off(0) < 2e-3 && off(1) < 0.08, "scene {i}, {who}: {} {}", off(0), off(1));
    }
    // the street is not in the room
    let e = s.eval_at(frames(&c, 1)[0] as f32 + 2.0);
    assert!(!e.objects["Road"].visible && e.objects["Floor"].visible);
    // what is taken out leaves nothing
    s.call("film.plan", json!({ "script": both })).unwrap();
    assert_eq!(count(&s), first);
}

#[test]
fn sound_that_comes_later_moves_what_follows() {
    let file = voice("late", 4.0);
    let _ = std::fs::remove_file(&file);
    let script = format!("{STREET}{ROOM}").replace("There you are!", &format!("There you are! [{file}]"));
    let mut s = session();
    let a = s.call("film.plan", plan(&script)).unwrap().result;
    assert_eq!((&a["lines_without_sound"], &a["missing_files"]), (&json!([4, 9]), &json!([file])));
    voice("late", 4.0);
    let b = s.call("film.plan", json!({})).unwrap().result;
    assert_eq!((&b["lines_without_sound"], b.get("missing_files")), (&json!([9]), None));
    assert!(b["scenes"][0]["unchanged"].is_null() && b["scenes"][1]["unchanged"] == true, "{b}");
    let long = |v: &Value, i: usize| v["scenes"][i]["seconds"].as_f64().unwrap();
    assert!(long(&b, 0) > long(&a, 0) + 1.5, "{} {}", long(&a, 0), long(&b, 0));
    assert_eq!(long(&a, 1), long(&b, 1));
    assert!(s.doc.scene.strips.iter().any(|x| matches!(x.kind, StripKind::Sound { .. })));
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn the_subject_stands_in_the_box() {
    let mut s = session();
    s.call("character.create", json!({ "name": "Mira", "preset": "girl" })).unwrap();
    s.call("scene.set", json!({ "width": 640, "height": 360 })).unwrap();
    for (b, size) in [([0.05, 0.1, 0.45, 0.9], "wide"), ([0.5, 0.25, 0.95, 1.0], "medium"), ([0.2, 0.05, 0.9, 1.1], "close_up"), ([0.7, 0.5, 0.8, 0.8], "wide")] {
        for angle in ["eye_level", "low", "high"] {
            let v = s.call("shot.add", json!({ "subject": "Mira", "size": size, "angle": angle, "box": b, "frame_start": 1, "seconds": 1 })).unwrap().result;
            let got: Vec<f64> = v["box"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
            // as large as it goes without leaving it, in its middle
            let (w, h) = ((got[2] - got[0]) / (b[2] - b[0]), (got[3] - got[1]) / (b[3] - b[1]));
            assert!((w.max(h) - 1.0).abs() < 0.04, "{size} {angle} {b:?}: {got:?}");
            assert!(((got[0] + got[2]) - (b[0] + b[2])).abs() < 0.04 && ((got[1] + got[3]) - (b[1] + b[3])).abs() < 0.04, "{size} {angle} {b:?}: {got:?}");
        }
    }
}

#[test]
fn who_speaks_is_seen_speaking() {
    let mut s = session();
    let script = "SCENE Street\nMira at [-1, 0] facing Ken\nKen at [0, 0] facing Mira\nSHOT medium wide of Ken, follow\nKen runs to [6, 0.5]\n& Ken (shouting, to Mira): I will be back. I promise!\nSHOT close up of Ken, from the back\nKen: Nobody sees me say this.\nSHOT close up of Ken\nMira: Nor me.\n";
    let r = s.call("film.check", plan(script)).unwrap();
    let scene = &r.result["scenes"][0];
    let line = |n: u64| scene["lines"].as_array().unwrap().iter().find(|l| l["line"] == n && !l["says"].is_null()).unwrap().clone();
    // even with his back to her he runs and turns his face to her, and the camera finds it
    assert_eq!(scene["shots"][0]["speaker_face"], true, "{scene}");
    assert!(line(6)["face_seen"].as_f64().unwrap() > 0.6, "{scene}");
    assert_eq!(scene["shots"][1]["speaker_face"], false, "{scene}");
    assert_eq!((&line(8)["unseen_because"], &line(10)["unseen_because"]), (&json!("turned away"), &json!("outside the picture")), "{scene}");
    let told: Vec<&String> = r.warnings.iter().filter(|w| w.contains("nobody sees")).collect();
    assert!(told.len() == 2 && told[0].starts_with("line 8") && told[1].starts_with("line 10"), "{:?}", r.warnings);
}

#[test]
fn close_ups_do_not_look_up_at_a_face() {
    let mut s = session();
    s.call("character.create", json!({ "name": "Ken", "preset": "boy" })).unwrap();
    s.call("scene.set", json!({ "frame_end": 120 })).unwrap();
    let up = |s: &mut Session| {
        let v = s.call("shot.add", json!({ "subject": "Ken", "size": "close_up", "frame_start": 30, "seconds": 1 })).unwrap().result;
        v["camera"][2].as_f64().unwrap() as f32
    };
    let f = genga_anime::motion::Figure::new(&s.doc, "Ken").unwrap();
    let st = genga_anime::motion::stances(&s.doc, &f, &[30.0], None).unwrap().remove(0);
    let eyes = st.place(f.scale).transform_point3(f.mark(&f.joints(&st), "eyes").unwrap()).z;
    let level = up(&mut s);
    assert!(level > eyes && level < eyes + 0.2, "{level} {eyes}");
    // the higher the chin, the higher the camera
    s.call("act.look", json!({ "character": "Ken", "at": "up", "frame_start": 1, "frame_end": 90 })).unwrap();
    let raised = up(&mut s);
    assert!(raised > level + 0.05, "{raised} {level}");
}

#[test]
fn anime_is_drawn_on_twos_until_told_otherwise() {
    let mut s = session();
    let script = "SCENE Street\nMira at [0, 0]\nMira waves\n";
    s.call("film.plan", plan(script)).unwrap();
    assert_eq!(s.doc.scene.figures_every, 2);
    // set by hand, and left alone by the next run
    s.call("scene.set", json!({ "figures_every": 3 })).unwrap();
    s.call("film.plan", json!({ "script": format!("{script}WAIT 1\n") })).unwrap();
    assert_eq!(s.doc.scene.figures_every, 3);
    s.call("film.plan", json!({ "figures_every": 1 })).unwrap();
    assert_eq!(s.doc.scene.figures_every, 1);
    for (more, want) in [(json!({ "engine": "PATH" }), 1), (json!({ "fps": 12 }), 1), (json!({ "fps": 30 }), 3)] {
        let mut s = session();
        let mut p = plan(script);
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.call("film.plan", p).unwrap();
        assert_eq!(s.doc.scene.figures_every, want, "{more}");
    }
}

/// Where the ends of all swinging parts are, against the head.
fn ends(s: &mut Session, frame: f32) -> Vec<(String, Vec3)> {
    let a = s.doc.armatures[&match &s.doc.objects["Mira"].data { ObjectData::Armature(n) => n.clone(), _ => unreachable!() }].clone();
    let m = s.range(&["Mira"], &[frame]).unwrap()[0][0].clone();
    a.springs.iter().filter_map(|c| {
        let b = a.bones.get_index_of(c.bones.last()?)?;
        let at = |i: usize, along: f32| m.matrix_world.transform_point3(m.bones[i].transform_point3(Vec3::Y * along));
        Some((c.name.clone(), at(b, a.bones[b].length()) - at(a.bones.get_index_of("Head")?, 0.0)))
    }).collect()
}
#[test]
fn wind_blows_through_hair_and_skirts_of_its_scene_only() {
    let mut s = session();
    // long hair
    let plan = |t: &str| { let mut q = plan(t); q["cast"]["Mira"]["preset"] = json!("sailor_girl"); q };
    let script = |w: &str| format!("SCENE Street\nMira at [0, 0] facing camera\n{w}WAIT 2s\nSCENE Street\nMira at [0, 0] facing camera\nWAIT 2s\n");
    let v = s.call("film.plan", plan(&script(""))).unwrap().result;
    let (one, two) = (frames(&v, 0), frames(&v, 1));
    let look = |s: &mut Session| [one, two].map(|f| ends(s, (f[1] - 4.0) as f32));
    let calm = look(&mut s);
    s.call("film.plan", plan(&script("WIND fresh to [1, 0]\n"))).unwrap();
    let windy = look(&mut s);
    let by = |k: usize, name: &str| {
        let l: Vec<f32> = calm[k].iter().zip(&windy[k]).filter(|(a, _)| a.0.starts_with(name)).map(|(a, b)| (b.1 - a.1).x).collect();
        assert!(!l.is_empty(), "no {name}: {:?}", calm[k].iter().map(|x| &x.0).collect::<Vec<_>>());
        l.iter().sum::<f32>() / l.len() as f32
    };
    println!("hair {:.3}, skirt {:.3}; next scene {:.3} {:.3}", by(0, "Hair"), by(0, "Skirt"), by(1, "Hair"), by(1, "Skirt"));
    assert!(by(0, "Hair") > 0.015 && by(0, "Skirt") > 0.01, "blown by {} and {}", by(0, "Hair"), by(0, "Skirt"));
    assert!(by(1, "Hair").abs() < 0.01 && by(1, "Skirt").abs() < 0.01, "the wind goes on in the next scene");
    let e = match s.call("film.check", plan(&script("WIND purple\n"))) { Err(e) => e.to_string(), Ok(r) => r.result.to_string() };
    assert!(e.contains("WIND breeze"), "{e}");
}
/// Hair answers the head one drawing later: the head turns, and the ends of long hair are still on their way.
#[test]
fn hair_comes_one_drawing_late() {
    let mut s = session();
    s.call("character.create", json!({ "name": "Mira", "preset": "sailor_girl" })).unwrap();
    s.call("scene.set", json!({ "fps": 24, "frame_start": 1, "frame_end": 48, "figures_every": 1 })).unwrap();
    s.call("act.look", json!({ "character": "Mira", "at": "left", "frame_start": 10 })).unwrap();
    let f = Figure::new(&s.doc, "Mira").unwrap();
    let at: Vec<f32> = (1..=48).map(|x| x as f32).collect();
    let head: Vec<Quat> = stances(&s.doc, &f, &at, None).unwrap().iter().map(|st| { let j = f.joints(st); f.turned(&j, f.bones.head[f.bones.head.len() - 1]) }).collect();
    let hair: Vec<Vec<(String, Vec3)>> = at.iter().map(|x| ends(&mut s, *x)).collect();
    // the frame at which half of the way is done
    let half = |way: Vec<f32>| { let k = way.iter().position(|w| *w > way[40] / 2.0).unwrap(); k as f32 - (way[k] - way[40] / 2.0) / (way[k] - way[k - 1]) };
    let turned = half(head.iter().map(|q| q.angle_between(head[4])).collect());
    let long: Vec<usize> = (0..hair[0].len()).filter(|i| hair[0][*i].0.starts_with("Hair") && hair[0][*i].1.z < -0.15).collect();
    assert!(long.len() > 4);
    for i in long {
        let way: Vec<f32> = hair.iter().map(|h| h[i].1.distance(hair[4][i].1)).collect();
        let most = way.iter().copied().fold(0.0, f32::max);
        let late = half(way.clone()) - turned;
        // on twos a drawing is 2 frames
        assert!((1.0..=4.0).contains(&late), "{} is {late} frames late", hair[0][i].0);
        assert!(most < 2.0 * way[40], "{} flies {most} m and hangs at {} m", hair[0][i].0, way[40]);
    }
}
#[test]
fn a_scene_has_its_own_side_of_the_line() {
    // the second scene is seen from the other side, and stays while the first is made anew
    let two = |line: &str| format!("SCENE Street\nMira at [-0.6, 0] facing Ken\nKen at [0.6, 0] facing Mira\nSHOT medium wide of Mira and Ken\nMira: {line}\nSCENE Street\nMira at [0.6, 0] facing Ken\nKen at [-0.6, 0] facing Mira\nSHOT medium wide of Mira and Ken\nKen: No.\n");
    let at = |s: &mut Session| { let v = s.call("shot.list", json!({})).unwrap().result; let n = v["shots"][0]["shot"].as_str().unwrap().to_string(); s.doc.objects[&n].location };
    let mut s = session();
    s.call("film.plan", plan(&two("Hello!"))).unwrap();
    let first = at(&mut s);
    assert!(first.y < 0.0, "from the front of the set: {first}");
    for line in ["Good morning to you!", "Hello!"] { s.call("film.plan", json!({ "script": two(line) })).unwrap(); }
    assert!(at(&mut s).distance(first) < 0.01, "the same script is the same film: {first} {}", at(&mut s));
}
