use super::*;
use genga_video::{Audio, Movie};
use std::{path::PathBuf, sync::Arc};

/// A folder of its own for each test, gone afterwards.
struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("genga-strip-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
    fn at(&self, f: &str) -> String {
        self.0.join(f).to_string_lossy().into_owned()
    }
    fn files(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}
/// An empty film of 48 small frames.
fn session() -> Session {
    let mut d = Doc::empty();
    let sc = d.scene_mut();
    (sc.frame_start, sc.frame_end, sc.fps) = (1, 48, 24.0);
    (sc.render.resolution_x, sc.render.resolution_y, sc.render.resolution_percentage) = (96, 54, 100);
    sc.render.device = Device::Cpu;
    sc.render.samples = 2;
    Session::with(d)
}
#[track_caller]
fn ok(s: &mut Session, op: &str, p: Value) -> Value {
    let r = s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    assert!(r.warnings.is_empty(), "{op} {p}: {:?}", r.warnings);
    r.result
}
#[track_caller]
fn warns(s: &mut Session, op: &str, p: Value, what: &str) -> Value {
    let r = s.call(op, p).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains(what)), "{:?}", r.warnings);
    r.result
}
#[track_caller]
fn fails(s: &mut Session, op: &str, p: Value, what: &str) {
    let before = s.doc.scene.strips.clone();
    let e = s.call(op, p).unwrap_err().to_string();
    assert!(e.contains(what), "{e}");
    assert!(s.doc.scene.strips == before);
}
fn strip(s: &Session, name: &str) -> Strip {
    s.doc.scene.strips[strip_index(&s.doc, name).unwrap()].clone()
}
fn tone(seconds: f32, f: impl Fn(f32) -> f32) -> Audio {
    let v: Vec<f32> = (0..(seconds * 48000.0) as usize).map(|i| f(i as f32 / 48000.0)).collect();
    Audio { rate: 48000, left: v.clone(), right: v }
}
fn near(a: &[u8], b: [u8; 3], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by)
}

#[test]
fn help_names_everything() {
    let r = registry();
    let help = |op: &str| r.get(op).unwrap().doc.clone();
    for k in genga_video::SOUNDS {
        assert!(help("sound.make").contains(k.name), "{}", k.name);
    }
    for m in genga_video::MOODS {
        assert!(help("sound.music").contains(m.name), "{}", m.name);
    }
    for e in EFFECTS {
        assert!(help("effect.add").contains(e), "{e}");
    }
}

#[test]
fn sounds() {
    let (f, mut s) = (Folder::new("sounds"), session());
    let wav = f.at("beep.wav");
    // half a second of nothing, then a second of sound
    let a = tone(1.5, |t| if t < 0.5 { 0.0 } else { (t * 2880.0).sin() * 0.5 });
    a.save(&wav).unwrap();

    let r = ok(&mut s, "sound.add", json!({ "path": wav, "frame": 5, "speech": true }));
    assert_eq!((&r["strip"], &r["frame_start"], &r["frame_end"], &r["seconds"]), (&json!("beep"), &json!(5.0), &json!(41.0), &json!(1.5)));
    // the same file is packed once
    let r = ok(&mut s, "sound.add", json!({ "path": wav, "frame": 41, "offset": 1.25, "duck": true, "pan": -0.5 }));
    assert_eq!((&r["sound"], &r["frame_end"], s.doc.sounds.len()), (&json!("beep"), &json!(47.0), 1));
    assert!(!s.doc.sounds["beep"].packed.is_empty());
    assert!(matches!(strip(&s, "beep.001").kind, StripKind::Sound { duck: 0.75, pan: -0.5, .. }));
    ok(&mut s, "sound.add", json!({ "path": wav, "link": true, "repeat": true, "duck": 0.5 }));
    assert_eq!((s.doc.sounds.len(), strip(&s, "beep.002").frame_end), (2, 49.0));

    fails(&mut s, "sound.add", json!({ "path": f.at("no.wav") }), "no.wav");
    fails(&mut s, "sound.add", json!({ "path": wav, "offset": 9 }), "1.50 s");
    fails(&mut s, "sound.add", json!({ "path": wav, "volume": 200 }), "0 to 10");
    fails(&mut s, "sound.add", json!({ "path": wav, "duck": 3 }), "duck");
    std::fs::write(f.at("text.mp3"), "this is not music").unwrap();
    let n = s.doc.sounds.len();
    fails(&mut s, "sound.add", json!({ "path": f.at("text.mp3") }), "text.mp3");
    assert_eq!(s.doc.sounds.len(), n);

    // what the sound is, in frames of the film
    let r = ok(&mut s, "sound.info", json!({ "sound": "beep" }));
    assert_eq!(r["frames"], json!([5.0, 41.0]));
    let v = &r["loudness_per_frame"]["values"];
    assert_eq!(v.as_array().unwrap().len(), 36);
    assert!(v[10] == 0.0 && v[13].as_f64().unwrap() > 0.9, "{v}");
    let quiet = |r: &Value| (r["silence"][0][0].as_f64().unwrap(), r["silence"][0][1].as_f64().unwrap());
    let (from, to) = quiet(&r);
    assert!(from == 5.0 && (to - 17.0).abs() < 0.5, "{from} {to}");
    // a file that is not in the document counts from the start of the film
    let (from, to) = quiet(&ok(&mut s, "sound.info", json!({ "sound": wav, "fps": 10 })));
    assert!(from == 1.0 && (to - 6.0).abs() < 0.2, "{from} {to}");
    fails(&mut s, "sound.info", json!({ "sound": "bep" }), "beep");
    let changed = s.revision();
    ok(&mut s, "sound.info", json!({ "sound": "beep" }));
    assert_eq!(s.revision(), changed);
}

#[test]
fn made_sounds() {
    let (f, mut s) = (Folder::new("made"), session());
    // a riser ends where it should
    let r = ok(&mut s, "sound.make", json!({ "kind": "riser", "until": 40, "seconds": 1 }));
    assert_eq!((&r["frame_start"], &r["frame_end"]), (&json!(16.0), &json!(40.0)));
    let r = ok(&mut s, "sound.make", json!({ "kind": "Hit", "frame": 40, "pitch": 0.5 }));
    assert_eq!(r["frame_start"], 40.0);
    let r = ok(&mut s, "sound.make", json!({ "kind": "rain" }));
    assert_eq!((&r["frame_start"], &r["frame_end"]), (&json!(1.0), &json!(49.0)));
    assert!(matches!(strip(&s, "rain").kind, StripKind::Sound { repeat: true, .. }));
    fails(&mut s, "sound.make", json!({ "kind": "wosh" }), "whoosh");
    assert_eq!(ok(&mut s, "sound.make", json!({ "kind": "impact", "frame": 3 }))["sound"], "hit.001");
    let r = ok(&mut s, "sound.make", json!({ "kind": "ding", "path": f.at("d.wav") }));
    assert!((Audio::load(f.at("d.wav")).unwrap().seconds() as f64 - r["seconds"].as_f64().unwrap()).abs() < 0.01);

    s.doc.scene_mut().frame_end = 240;
    let r = ok(&mut s, "sound.music", json!({ "mood": "action" }));
    let bars: Vec<f64> = r["bars"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    let bar = r["frames_per_beat"].as_f64().unwrap() * 4.0;
    assert!(r["bpm"].to_string().len() < 8, "{}", r["bpm"]);
    assert!(bars[0] == 1.0 && (bars[1] - bars[0] - bar).abs() < 0.2, "{bars:?} {bar}");
    assert!(matches!(strip(&s, "Music").kind, StripKind::Sound { duck: 0.75, .. }));
    assert_eq!(strip(&s, "Music").frame_end, 241.0);
    fails(&mut s, "sound.music", json!({ "mood": "hapy" }), "happy");

    // a lamp that follows the bass
    s.doc.add_light("Lamp", Light::default());
    // a kick at the start of every second
    let a = tone(10.0, |t| (t % 1.0 * 384.0).sin() * (-(t % 1.0) * 32.0).exp());
    a.save(f.at("kick.wav")).unwrap();
    ok(&mut s, "sound.add", json!({ "path": f.at("kick.wav"), "name": "Kick" }));
    let r = ok(&mut s, "sound.animate", json!({ "sound": "Kick", "band": "bass", "kind": "lights", "name": "Lamp", "path": "energy", "low": 10, "high": 110 }));
    assert_eq!((&r["frame_start"], &r["frame_end"]), (&json!(1), &json!(240)));
    let c = &s.doc.actions[r["action"].as_str().unwrap()].fcurves[0];
    let at = |f: f32| c.keyframes.iter().find(|k| k.frame == f).unwrap().value;
    assert!(at(25.0) > 80.0 && at(37.0) < 40.0 && at(48.0) < 15.0 && at(49.0) > 80.0, "{} {} {} {}", at(25.0), at(37.0), at(48.0), at(49.0));
    fails(&mut s, "sound.animate", json!({ "sound": "Kick", "kind": "lights", "name": "Lamp", "path": "enrgy", "low": 0, "high": 1 }), "energy");
}

#[test]
fn text() {
    let (f, mut s) = (Folder::new("text"), session());
    s.doc.scene_mut().frame_end = 480;
    let r = ok(&mut s, "subtitle.add", json!({ "text": "Where are you going?", "frame_start": 24, "speaker": "Mika" }));
    // long enough to be read
    let long = r["frame_end"].as_f64().unwrap() - 24.0;
    assert!((40.0..70.0).contains(&long), "{long}");
    warns(&mut s, "subtitle.add", json!({ "text": "At the same time", "frame_start": 30, "frame_end": 60 }), "on top of \"Subtitle\"");
    warns(&mut s, "subtitle.add", json!({ "text": "This is a very long sentence that nobody will ever be able to read", "frame_start": 200, "frame_end": 212 }), "short");
    ok(&mut s, "subtitle.add", json!({ "text": "THE END", "frame_start": 400, "frame_end": 480, "style": "title", "color": "#ff0000", "background": "none" }));
    let t = strip(&s, "Title");
    assert_eq!((t.frame_end, t.fade_in, t.fade_out), (481.0, 8.0, 8.0));
    assert!(matches!(&t.kind, StripKind::Text(t) if t.size == 0.12 && t.color[0] == 1.0 && t.box_color[3] == 0.0));
    ok(&mut s, "subtitle.add", json!({ "text": "Mika\nPilot", "frame_start": 100, "style": "lower third" }));
    assert!(matches!(strip(&s, "Name Tag").kind, StripKind::Text(t) if t.style == TextStyle::LowerThird && t.box_color[3] > 0.5));
    fails(&mut s, "subtitle.add", json!({ "text": " ", "frame_start": 1 }), "empty");
    let mut tall = session();
    (tall.doc.scene_mut().render.resolution_x, tall.doc.scene_mut().render.resolution_y) = (1080, 1920);
    ok(&mut tall, "subtitle.add", json!({ "text": "Hi", "frame_start": 1 }));
    assert!(matches!(strip(&tall, "Subtitle").kind, StripKind::Text(t) if (0.03..0.036).contains(&t.size)));
    fails(&mut s, "subtitle.add", json!({ "text": "a", "frame_start": 1, "size": 40 }), "part of the picture height");
    fails(&mut s, "subtitle.add", json!({ "text": "a", "frame_start": 1, "style": "titel" }), "title");
    fails(&mut s, "subtitle.add", json!({ "text": "a", "frame_start": 10, "frame_end": 10 }), "must come after");

    // out and in again: the same lines at the same frames
    for file in ["a.srt", "a.vtt"] {
        let path = f.at(file);
        assert_eq!(ok(&mut s, "subtitle.save", json!({ "path": path }))["count"], 3);
        let mut t = session();
        t.doc.scene_mut().frame_end = 480;
        let r = ok(&mut t, "subtitle.load", json!({ "path": path }));
        assert_eq!((&r["count"], &r["frame_start"]), (&json!(3), &json!(24.0)));
        let of = |s: &Session| {
            // .srt has no place for the speaker but the line itself
            let line = |t: &TextStrip| if t.speaker.is_empty() || file == "a.vtt" { (t.speaker.clone(), t.text.clone()) } else { (String::new(), format!("{}: {}", t.speaker, t.text)) };
            let mut v: Vec<_> = s.doc.scene.strips.iter().filter_map(|x| match &x.kind {
                StripKind::Text(t) if t.style == TextStyle::Subtitle => Some((x.frame_start as i32, x.frame_end as i32, line(t))),
                _ => None,
            }).collect();
            v.sort();
            v
        };
        assert_eq!(of(&s), of(&t), "{file}");
        ok(&mut t, "subtitle.load", json!({ "path": path, "replace": true, "size": 0.07 }));
        assert_eq!(of(&s), of(&t));
        assert!(t.doc.scene.strips.iter().all(|x| matches!(&x.kind, StripKind::Text(t) if t.size == 0.07)));
    }
    let r = ok(&mut s, "subtitle.load", json!({ "text": "1\n00:00:01,000 --> 00:00:02,000\nHello\n", "frame": 101 }));
    assert_eq!((&r["frame_start"], &r["frame_end"]), (&json!(125.0), &json!(149.0)));
    fails(&mut s, "subtitle.load", json!({ "text": "nothing in here" }), "");
    fails(&mut s, "subtitle.save", json!({ "path": f.at("a.txt") }), ".srt or .vtt");
    fails(&mut session(), "subtitle.save", json!({ "path": f.at("b.srt") }), "no subtitles");
}

#[test]
fn effects() {
    let mut s = session();
    for e in EFFECTS {
        let r = ok(&mut s, "effect.add", json!({ "effect": e, "frame_start": 10 }));
        assert!(r["frame_end"].as_f64().unwrap() > 10.0, "{r}");
    }
    assert!(matches!(strip(&s, "Fade Out").kind, StripKind::Color { color: [0.0, 0.0, 0.0, 1.0], .. }));
    assert_eq!((strip(&s, "Fade Out").fade_in, strip(&s, "Fade In").fade_out, strip(&s, "Letterbox").frame_end), (11.0, 11.0, 49.0));
    fails(&mut s, "effect.add", json!({ "effect": "focus", "frame_start": 1 }), "focus_lines");
    fails(&mut s, "effect.add", json!({ "effect": "shake", "frame_start": 1, "strength": -1 }), "strength");
    fails(&mut s, "effect.add", json!({ "effect": "focus_lines", "frame_start": 1, "target": "Cub" }), "Cub");

    // lines that point at an object to the left of the middle
    let cam = s.doc.add_camera("Camera", Camera::default());
    let mut o = Object::new(ObjectData::Camera(cam));
    o.location = vec3(0.0, 0.0, 10.0);
    s.doc.scene_mut().camera = Some(s.doc.add_object("Camera", o));
    let mut e = Object::new(ObjectData::Empty);
    e.location = vec3(-1.8, 0.0, 0.0);
    s.doc.add_object("Target", e);
    ok(&mut s, "effect.add", json!({ "effect": "focus_lines", "frame_start": 1, "target": "Target", "name": "Aim" }));
    // 50 mm lens, 36 mm wide: 7.2 m are seen at 10 m
    assert!(matches!(strip(&s, "Aim").kind, StripKind::Effect { center: [x, y], .. } if (x - 0.25).abs() < 1e-3 && (y - 0.5).abs() < 1e-3));
}

#[test]
fn editing() {
    let (f, mut s) = (Folder::new("editing"), session());
    let a = tone(2.0, |t| (t * 2000.0).sin() * 0.1);
    a.save(f.at("a.wav")).unwrap();
    ok(&mut s, "sound.add", json!({ "path": f.at("a.wav"), "name": "A" }));
    // the start is cut off: what is heard stays where it was
    ok(&mut s, "strip.set", json!({ "strips": "A", "frame_start": 13, "fade_in": 4 }));
    assert!(matches!(strip(&s, "A").kind, StripKind::Sound { offset: 0.5, .. }));
    let r = ok(&mut s, "strip.split", json!({ "strip": "A", "frame": 25 }));
    assert_eq!(r["strips"], json!(["A", "A.001"]));
    let (a, b) = (strip(&s, "A"), strip(&s, "A.001"));
    assert_eq!((a.frame_start, a.frame_end, a.fade_in, b.frame_start, b.frame_end, b.fade_in), (13.0, 25.0, 4.0, 25.0, 49.0, 0.0));
    assert!(matches!(b.kind, StripKind::Sound { offset: 1.0, .. }));
    fails(&mut s, "strip.split", json!({ "strip": "A", "frame": 25 }), "does not lie inside");

    ok(&mut s, "strip.set", json!({ "strips": "A.*", "frame": 31, "mute": true, "settings": { "volume": 0.5 } }));
    let b = strip(&s, "A.001");
    assert_eq!((b.frame_start, b.frame_end, b.mute), (31.0, 55.0, true));
    assert!(matches!(b.kind, StripKind::Sound { volume: 0.5, .. }));
    fails(&mut s, "strip.set", json!({ "strips": "A", "settings": { "volum": 0.5 } }), "volume");
    fails(&mut s, "strip.set", json!({ "strips": "A", "settings": { "volume": "loud" } }), "volume");
    fails(&mut s, "strip.set", json!({ "strips": "A", "fade_in": 100 }), "100 frames");
    fails(&mut s, "strip.set", json!({ "strips": "A", "name": "A.001" }), "already");
    fails(&mut s, "strip.set", json!({ "strips": "nothing*" }), "nothing*");
    ok(&mut s, "subtitle.add", json!({ "text": "Hi", "frame_start": 2, "frame_end": 20 }));
    ok(&mut s, "strip.set", json!({ "strips": "Subtitle", "name": "Hi", "settings": { "style": "caption", "color": "#00ff00", "text": "Ho" } }));
    assert!(matches!(strip(&s, "Hi").kind, StripKind::Text(t) if t.style == TextStyle::Caption && t.color[1] == 1.0 && t.text == "Ho"));

    let r = ok(&mut s, "strip.list", json!({}));
    let names: Vec<&str> = r["strips"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Hi", "A", "A.001"]);
    assert_eq!(ok(&mut s, "strip.list", json!({ "frame": 15, "type": "sound" }))["strips"].as_array().unwrap().len(), 1);
    fails(&mut s, "strip.list", json!({ "type": "sond" }), "sound");

    ok(&mut s, "strip.remove", json!({ "strips": "A" }));
    assert_eq!(s.doc.sounds.len(), 1);
    ok(&mut s, "strip.remove", json!({ "strips": "*" }));
    assert!(s.doc.sounds.is_empty() && s.doc.scene.strips.is_empty());
    // one step back brings all of it back
    s.undo().unwrap();
    assert_eq!((s.doc.sounds.len(), s.doc.scene.strips.len()), (1, 2));
    fails(&mut session(), "strip.remove", json!({ "strips": "A" }), "empty");
}

/// Red until frame 24, then blue, a beep with the cut.
fn cut(s: &mut Session) {
    ok(s, "strip.add", json!({ "type": "color", "color": "#ff0000", "frame_start": 1, "frame_end": 25 }));
    ok(s, "strip.add", json!({ "type": "color", "color": "#0000ff", "frame_start": 25 }));
    ok(s, "sound.make", json!({ "kind": "beep", "frame": 25 }));
}

#[test]
fn film() {
    let (f, mut s) = (Folder::new("film"), session());
    cut(&mut s);
    let path = f.at("films/a.mp4");
    let r = ok(&mut s, "film.render", json!({ "path": path }));
    assert_eq!((&r["frames"], &r["seconds"], &r["width"], &r["sound"]), (&json!(48), &json!(2.0), &json!(96), &json!(true)), "{r}");
    let mut m = Movie::open(&path).unwrap();
    assert!((m.info().seconds - 2.0).abs() < 1e-3 && m.info().fps == 24.0, "{:?}", m.info());
    // the picture and the sound change together
    let mut at = |t: f64| m.at(t).unwrap().get_pixel(48, 27).0;
    assert!(near(&at(23.5 / 24.0), [255, 0, 0], 4) && near(&at(24.5 / 24.0), [0, 0, 255], 4), "{:?} {:?}", at(23.5 / 24.0), at(24.5 / 24.0));
    let a = Audio::load(&path).unwrap();
    let start = a.left.iter().position(|x| x.abs() > 0.03).unwrap() as f32 / a.rate as f32;
    assert!((start - 1.0).abs() < 0.01, "{start}");
    assert!((a.seconds() - 2.0).abs() < 0.03, "{}", a.seconds());

    // odd sizes, half of it, every second frame, without sound
    let r = warns(&mut s, "film.render", json!({ "path": path, "width": 75, "height": 41, "frame_start": 13, "frame_step": 2, "sound": false }), "76x42");
    assert_eq!((&r["frames"], &r["fps"], &r["seconds"], &r["sound"]), (&json!(18), &json!(12.0), &json!(1.5), &json!(false)));
    let mut m = Movie::open(&path).unwrap();
    assert!((m.info().seconds - 1.5).abs() < 1e-3, "{:?}", m.info());
    assert!(near(&m.at(5.5 / 12.0).unwrap().get_pixel(5, 5).0, [255, 0, 0], 4) && near(&m.at(6.5 / 12.0).unwrap().get_pixel(5, 5).0, [0, 0, 255], 4));
    assert_eq!(ok(&mut s, "film.render", json!({ "path": path, "width": 48 }))["height"], 28);

    // sound alone; formats without sound
    ok(&mut s, "film.render", json!({ "path": f.at("s.wav") }));
    let a = Audio::load(f.at("s.wav")).unwrap();
    assert!((a.seconds() - 2.0).abs() < 1e-3 && (a.left.iter().position(|x| x.abs() > 0.01).unwrap() as i32 - 48000).abs() < 100);
    warns(&mut s, "film.render", json!({ "path": f.at("a.gif"), "scale": 0.5, "frame_end": 6 }), "no sound");

    fails(&mut s, "film.render", json!({ "path": f.at("a.xyz") }), "use .mp4");
    fails(&mut s, "film.render", json!({ "path": f.at("a.png") }), "a_####.png");
    fails(&mut s, "film.render", json!({ "path": path, "frame_start": 60 }), "before the first");
    fails(&mut s, "film.render", json!({ "path": path, "codec": "h263" }), "h264");
    fails(&mut s, "film.render", json!({ "path": path, "engine": "wrong" }), "PATH");
    fails(&mut session(), "film.render", json!({ "path": path }), "camera.add");
}

#[test]
fn cancelled_films() {
    let (f, mut s) = (Folder::new("cancel"), session());
    cut(&mut s);
    s.doc.scene_mut().frame_end = 5000;
    (s.doc.scene_mut().render.resolution_x, s.doc.scene_mut().render.resolution_y) = (640, 360);
    let mut asked = 0;
    s.on_progress = Some(Box::new(move |done, what| {
        assert!((0.0..=1.0).contains(&done) && what.contains("of 5000"), "{done} {what}");
        asked += 1;
        asked < 3
    }));
    let e = s.call("film.render", json!({ "path": f.at("a.mp4") })).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
    assert_eq!(f.files(), Vec::<String>::new());
    assert!(s.on_progress.is_some());

    // somebody else stops it, as the window does
    s.on_progress = None;
    let (doc, path) = (s.doc.clone(), f.at("b.mp4"));
    let t = std::thread::spawn(move || {
        let o = film::Film { path: Some(path), ..Default::default() };
        film::render(&doc, &o, &mut genga_render::Renderer::new(Device::Cpu).unwrap(), &Default::default(), &mut |_, _| true)
    });
    let w = loop {
        if let Some(w) = film::running().into_iter().find(|w| w.progress().path == f.0.join("b.mp4") && w.progress().done > 3) {
            break w;
        }
        assert!(!t.is_finished(), "ended by itself");
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let p = w.progress();
    assert!(p.total == 5000 && p.picture.is_some_and(|p| p.width() == 640), "{}", p.done);
    w.cancel();
    assert!(t.join().unwrap().unwrap_err().to_string().contains("cancelled"));
    assert_eq!(f.files(), Vec::<String>::new());
    assert!(film::running().iter().all(|x| !Arc::ptr_eq(x, &w)));
}

#[test]
fn picture_sequences() {
    let (f, mut s) = (Folder::new("pictures"), session());
    cut(&mut s);
    s.doc.scene_mut().strips.retain(|x| !matches!(x.kind, StripKind::Sound { .. }));
    let p = f.at("shot_####.png");
    let r = ok(&mut s, "film.render", json!({ "path": p, "frame_start": 22, "frame_end": 28 }));
    assert_eq!(r["frames"], 7);
    assert_eq!(f.files(), (22..29).map(|i| format!("shot_{i:04}.png")).collect::<Vec<_>>());
    let px = |n: u32| image::open(f.at(&format!("shot_{n:04}.png"))).unwrap().into_rgba8().get_pixel(3, 3).0;
    assert_eq!((px(24), px(25)), ([255, 0, 0, 255], [0, 0, 255, 255]));
    // one is lost, one is broken off
    std::fs::remove_file(f.at("shot_0023.png")).unwrap();
    std::fs::write(f.at("shot_0025.png"), "").unwrap();
    let r = ok(&mut s, "film.render", json!({ "path": p, "frame_start": 22, "frame_end": 28, "resume": true }));
    assert_eq!((&r["frames"], &r["skipped"]), (&json!(2), &json!(5)));
    assert_eq!((px(23), px(25)), ([255, 0, 0, 255], [0, 0, 255, 255]));
    assert_eq!(ok(&mut s, "film.render", json!({ "path": p, "frame_start": 22, "frame_end": 28, "resume": true }))["skipped"], 7);
    // one picture needs no number
    ok(&mut s, "film.render", json!({ "path": f.at("one.jpg"), "frame_start": 30, "frame_end": 30 }));
    assert!(f.files().contains(&"one.jpg".to_string()));

    // nothing behind a title: transparent
    let mut s = session();
    s.doc.scene_mut().render.film_transparent = true;
    ok(&mut s, "strip.add", json!({ "type": "color", "color": "#ffffff", "opacity": 0.5 }));
    ok(&mut s, "film.render", json!({ "path": f.at("t_#.png"), "frame_end": 2 }));
    let c = image::open(f.at("t_1.png")).unwrap().into_rgba8().get_pixel(3, 3).0;
    assert!(near(&c, [255, 255, 255], 1) && c[3].abs_diff(128) < 2, "{c:?}");
    warns(&mut s, "film.render", json!({ "path": f.at("t.mp4"), "frame_end": 2 }), "transparency");
    assert!(near(&Movie::open(f.at("t.mp4")).unwrap().at(0.0).unwrap().get_pixel(3, 3).0, [128, 128, 128], 4));
}

/// A file with 24 frames of plain sky.
fn shot(f: &Folder, name: &str, world: [f32; 3]) -> String {
    let mut s = session();
    let sc = s.doc.scene_mut();
    (sc.frame_start, sc.frame_end) = (10, 33);
    sc.render.engine = Engine::Fast;
    // the colours as given, without the film-like curve
    sc.view.view_transform = ViewTransform::Standard;
    let cam = s.doc.add_camera("Camera", Camera::default());
    let mut o = Object::new(ObjectData::Camera(cam));
    o.location = vec3(0.0, 0.0, 10.0);
    s.doc.scene_mut().camera = Some(s.doc.add_object("Camera", o));
    let mut w = World::default();
    w.node_tree = NodeTree::world_color(world, 1.0);
    let w = s.doc.add_world("World", w);
    s.doc.scene_mut().world = Some(w);
    let path = f.at(name);
    s.save(Some(path.as_ref())).unwrap();
    path
}

#[test]
fn shots_of_other_files() {
    let f = Folder::new("shots");
    let (a, b) = (shot(&f, "a.genga", [1.0, 0.0, 0.0]), shot(&f, "b.genga", [0.0, 1.0, 0.0]));
    let mut s = session();
    // they follow each other by themselves
    let r = ok(&mut s, "strip.add", json!({ "type": "scene", "path": a }));
    assert_eq!((&r["frame_start"], &r["frame_end"], &r["strip"]), (&json!(1.0), &json!(25.0), &json!("a")));
    assert_eq!(ok(&mut s, "strip.add", json!({ "type": "scene", "path": b }))["frame_end"], 49.0);
    // pulled over the first: a cross-fade of eight frames
    ok(&mut s, "strip.set", json!({ "strips": "b", "frame": 17, "fade_in": 8, "channel": 10 }));
    let r = ok(&mut s, "film.render", json!({ "path": f.at("s_##.png"), "frame_end": 40 }));
    // every shot stands still, but its grain moves unless the seed is fixed
    assert_eq!(r["frames"], 40);
    let px = |n: u32| image::open(f.at(&format!("s_{n:02}.png"))).unwrap().into_rgba8().get_pixel(48, 27).0;
    let (first, mid, last) = (px(5), px(20), px(30));
    assert!(first[0] > 200 && first[1] < 60 && last[1] > 200 && last[0] < 60, "{first:?} {last:?}");
    assert!((60..200).contains(&mid[0]) && (60..200).contains(&mid[1]), "{mid:?}");
    // a scene that shows itself does not hang
    let me = f.at("me.genga");
    s.save(Some(me.as_ref())).unwrap();
    ok(&mut s, "strip.add", json!({ "type": "scene", "path": me, "frame_start": 1, "channel": 12 }));
    s.save(None).unwrap();
    warns(&mut s, "film.render", json!({ "path": f.at("me.png"), "frame_end": 1 }), "nested");
    std::fs::remove_file(&a).unwrap();
    assert!(ok(&mut s, "strip.list", json!({}))["strips"][0]["problem"].as_str().unwrap().contains("a.genga"));
}

#[test]
fn contact_sheets() {
    let (f, mut s) = (Folder::new("sheet"), session());
    cut(&mut s);
    let r = ok(&mut s, "film.contact_sheet", json!({ "path": f.at("s.png"), "count": 6, "columns": 3, "width": 600 }));
    assert_eq!(r["frames"], json!([1.0, 10.0, 20.0, 29.0, 39.0, 48.0]));
    let p = image::open(f.at("s.png")).unwrap().into_rgba8();
    assert_eq!((p.width() as i64, p.height() as i64), (r["width"].as_i64().unwrap(), r["height"].as_i64().unwrap()));
    let at = |c: f32, l: f32| p.get_pixel((p.width() as f32 * (c + 0.5) / 3.0) as u32, (p.height() as f32 * (l + 0.4) / 2.0) as u32).0;
    assert!(near(&at(2.0, 0.0), [255, 0, 0], 2) && near(&at(0.0, 1.0), [0, 0, 255], 2));
    // the same from the finished film
    ok(&mut s, "film.render", json!({ "path": f.at("a.mp4") }));
    ok(&mut s, "film.contact_sheet", json!({ "path": f.at("m.png"), "count": 6, "columns": 3, "width": 600, "movie": f.at("a.mp4") }));
    let q = image::open(f.at("m.png")).unwrap().into_rgba8();
    assert!(q.dimensions() == p.dimensions() && p.iter().zip(q.iter()).all(|(a, b)| a.abs_diff(*b) <= 6));
    fails(&mut s, "film.contact_sheet", json!({ "frames": [] }), "empty");
}
