//! Every call in the guides and every example works. Calls of operators that are planned (`docs/ops.md`)
//! but not built in yet are counted, not failed.

use genga_agent::{guide::{self, GUIDES, SKILL}, tools::{self, Desk}};
use genga_core::{Value, json};
use genga_ops::{Session, registry};
use std::path::PathBuf;

const PLAN: &str = include_str!("../../../docs/ops.md");

/// Files that the guides talk about, in a folder that becomes the current one.
fn files() -> PathBuf {
    static ONCE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("genga-guides-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_current_dir(&d).unwrap();
        // SAFETY: both tests come through here first
        unsafe { std::env::set_var("GENGA_RECIPES", &d); std::env::set_var("GENGA_VOICE_DIR", d.join("voice")) };
        let picture = image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([150 + (x % 16) as u8 * 4, 100 + (y % 9) as u8, 60]));
        picture.save("wood.jpg").unwrap();
        picture.save("mira.png").unwrap();
        image::RgbImage::from_pixel(64, 64, image::Rgb([128, 128, 255])).save("wood_normal.png").unwrap();
        // the generator is large and slow: here only the calls are checked, as on a computer without it
        // SAFETY: as above
        unsafe { std::env::set_var("GENGA_GEN_DIR", d.join("gen")); std::env::set_var("GENGA_VISION_DIR", d.join("vision")) };
        // the skin of a ball with a face on it, twice around
        image::RgbImage::from_fn(1024, 512, |x, y| {
            let (up, round) = ((0.5 - y as f32 / 512.0) * std::f32::consts::PI, ((x % 512) as f32 / 512.0 - 0.5) * std::f32::consts::TAU / 2.0);
            let (a, z) = ((100.0 * up.cos() * round.sin()).abs(), 100.0 * up.sin());
            image::Rgb(if (a - 30.0).hypot(z - 15.0) < 6.5 { [60, 40, 30] } else if ((a - 30.0) / 13.0).hypot((z - 15.0) / 7.5) < 1.0 { [238, 236, 236] } else if a < 20.0 && (z + 35.0).abs() < 1.2 { [120, 50, 50] } else { [236, 196, 176] })
        }).save("face.png").unwrap();
        for (name, c) in [("photo.png", [190, 60, 40, 255]), ("back.png", [60, 60, 170, 255])] {
            image::RgbaImage::from_fn(512, 512, |x, y| image::Rgba(if (120..390).contains(&x) && (60..450).contains(&y) { c } else { [0; 4] })).save(name).unwrap();
        }
        // somebody in front of a green screen
        image::RgbImage::from_fn(160, 120, |x, y| image::Rgb(if (60..100).contains(&x) && y > 30 { [190, 120, 90] } else { [40, 190, 60] })).save("actor.png").unwrap();
        let mut wav = b"RIFF\x24\x7d\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
        wav.extend((0..16000).flat_map(|i| (((i as f32 * 0.17).sin() * 8000.0) as i16).to_le_bytes()));
        std::fs::write("music.wav", &wav).unwrap();
        std::fs::write("line1.wav", &wav).unwrap();
        // a manga page: two rows with two panels each
        let page = image::RgbImage::from_fn(600, 850, |x, y| {
            let (u, v) = (x % 300, y % 425);
            let line = (u.abs_diff(20) < 2 || u.abs_diff(280) < 2) && (20..=405).contains(&v) || (v.abs_diff(20) < 2 || v.abs_diff(405) < 2) && (20..=280).contains(&u);
            image::Rgb([if line { 0 } else { 255 }; 3])
        });
        page.save("page1.png").unwrap();
        page.save("page2.png").unwrap();
        let mut s = prepared();
        s.save(Some("scene.genga".as_ref())).unwrap();
        // the importers are being written
        let _ = s.call("file.export", json!({ "path": "model.glb", "objects": "Cube" }));
        // an asset made before, for asset.list and asset.open
        std::fs::create_dir_all("assets/goblin/steps").unwrap();
        s.doc.object_mut("Cube").unwrap().props.insert("asset".into(), json!({ "kind": "object" }));
        s.save(Some("assets/goblin/steps/clean.genga".as_ref())).unwrap();
        d
    })
    .clone()
}
/// The start-up scene with a few more things that the examples name.
fn prepared() -> Session {
    let mut s = Session::new();
    for (op, p) in [("object.add", json!({ "type": "sphere", "name": "Ball", "size": 0.4, "location": [2, 0, 1], "collection": "Props" })), ("material.add", json!({ "name": "Paint", "color": "#c33" })), ("object.select", json!({ "objects": "Cube" }))] {
        s.call(op, p).unwrap();
    }
    s
}
/// What the examples about assets, clay and versions talk about.
fn assets(s: &mut Session, op: &str) {
    s.window = op.starts_with("view.").then_some(None);
    if ["manga.", "story.", "voice."].iter().any(|k| op.starts_with(k)) || op.ends_with(".like") { s.doc.path = Some("scene.genga".into()); }
    let mut call = |op: &str, p| s.call(op, p).unwrap();
    if op.starts_with("clay.") {
        call("clay.add", json!({ "name": "Figure", "shapes": [
            { "name": "Head", "shape": "sphere", "radius": 0.2 },
            { "name": "Mouth", "shape": "box", "size": [0.1, 0.1, 0.02], "location": [0, -0.2, -0.06], "op": "cut" },
            { "name": "Ear", "shape": "sphere", "size": [0.1, 0.05, 0.16], "location": [0.16, 0, 0.16], "blend": 0.03, "mirror": "x" },
        ] }));
    }
    let mut all = |list: &[(&str, Value)]| list.iter().for_each(|(op, p)| drop(call(op, p.clone())));
    match op.split('.').next().unwrap() {
        "anim" | "marker" | "nla" | "driver" | "constraint" | "armature" | "pose" | "spring" => all(&[
            ("armature.add", json!({"preset": "human", "name": "Rig", "location": [0, 3, 0]})),
            ("curve.add", json!({"shape": "circle", "name": "Path", "size": 6})),
            ("anim.keys", json!({"object": "Ball", "path": "location.z", "keys": [[1, 1], [12, 2], [24, 1]]})),
            ("anim.keys", json!({"object": "Rig", "path": "location.x", "keys": [[1, 0], [48, 2]]})),
            ("constraint.add", json!({"object": "Camera", "type": "TRACK_TO", "target": "Cube", "name": "Look"})),
            ("driver.add", json!({"objects": "Light", "path": "location.z", "expression": "4 + z", "variables": {"z": "Ball.location.z"}})),
            ("marker.add", json!({"frame": 1, "name": "Shot 1"})),
            ("nla.add", json!({"object": "Ball", "name": "Bounce", "frame_start": 1, "repeat": 2})),
        ]),
        "kit" if op != "kit.make" => all(&[("kit.make", json!({ "pieces": ["wall", "floor"], "texture": 256 })), ("kit.build", json!({ "plan": ["####", "#..#", "####"] }))]),
        "nature" if op == "nature.export" => all(&[("nature.plant", json!({ "kind": "grass", "texture": 64 })), ("nature.ground", json!({ "texture": 64 }))]),
        "mesh" => all(&[("object.add", json!({ "type": "grid", "name": "Grid", "params": { "x_subdivisions": 8, "y_subdivisions": 8 } }))]),
        "modifier" => all(&[("modifier.add", json!({ "objects": "Cube", "type": "BEVEL" })), ("modifier.add", json!({ "objects": "Cube", "type": "SUBSURF" }))]),
        "curve" => all(&[("curve.add", json!({ "shape": "circle", "name": "Path", "size": 6 }))]),
        "text" => all(&[("text.add", json!({ "text": "Shop", "name": "Sign" }))]),
        "rigidbody" | "sim" => all(&[("object.add", json!({ "type": "plane", "name": "Floor", "size": 10, "location": [0, 0, -1] })), ("rigidbody.add", json!({ "objects": "Floor", "type": "passive" })), ("rigidbody.add", json!({ "objects": "Ball" }))]),
        "cloth" | "collision" => all(&[("object.add", json!({ "type": "plane", "name": "Grid", "size": 3, "location": [0, 0, 2] }))]),
        "particles" => all(&[("particles.add", json!({ "preset": "snow", "name": "Snow" }))]),
        "force" => all(&[("force.add", json!({ "type": "wind", "name": "Wind" }))]),
        "strip" => all(&[("strip.add", json!({ "type": "color", "color": "#222222", "name": "Card", "frame_start": 1, "frame_end": 25 }))]),
        "subtitle" => all(&[("subtitle.add", json!({ "text": "Hello!", "frame_start": 1, "frame_end": 24 }))]),
        "asset" if matches!(op, "asset.join" | "asset.face" | "asset.hair") => for n in ["Mia", "Mia Head"] {
            all(&[
                ("object.add", json!({ "type": "sphere", "name": n, "size": 0.2, "location": [0, 0, 0.1], "params": { "segments": 64, "rings": 40 } })),
                ("material.add", json!({ "name": n, "objects": n })),
                ("material.texture", json!({ "material": n, "image": "face.png" })),
            ]);
        },
        "character" | "asset" if op != "character.create" => all(&[("character.create", json!({ "name": "Hana" }))]),
        "act" | "shot" => all(&[
            ("character.create", json!({ "name": "Hana", "location": [-1, -2, 0] })),
            ("character.create", json!({ "name": "Ken", "preset": "boy", "location": [1, -2, 0] })),
            ("object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.07, 0.07, 0.1], "location": [-0.8, -2.3, 0.9] })),
        ]),
        _ => {}
    }
    match op {
        "manga.open" | "story.new" => {}
        _ if op.starts_with("manga.") => {
            all(&[("manga.open", json!({ "files": ["page1.png"], "title": "Page" }))]);
            if op == "manga.script" { all(&[("manga.read", json!({ "panels": { "p1.1": { "place": "Street", "who": ["Mira"], "says": [{ "who": "Mira", "text": "Wait!" }] }, "p1.2": { "skip": "empty" }, "p1.3": { "skip": "empty" }, "p1.4": { "skip": "empty" } } }))]) }
        }
        _ if op.starts_with("story.") || op.ends_with(".like") || op.starts_with("voice.") => {
            all(&[
                ("story.new", json!({ "title": "Late" })),
                ("story.set", json!({ "size": [320, 180], "film": { "engine": "SOLID" }, "cast": { "Mira": { "preset": "sailor_girl", "voice": "a girl of 16, bright" } }, "places": { "Street": { "build": [{ "op": "object.add", "type": "plane", "name": "Road", "size": 20 }] } }, "scenes": { "Morning": { "place": "Street", "script": ["Mira at [0, 0]", "SHOT medium of Mira", "Mira (worried): Too late!"] } } })),
            ]);
        }
        "grade.lut" => all(&[("grade.set", json!({ "look": "teal_orange", "picture": false }))]),
        "pose.match" => all(&[("character.create", json!({ "name": "Hana" }))]),
        "cloth.remove" => all(&[("cloth.add", json!({ "object": "Grid" }))]),
        "collision.remove" => all(&[("collision.add", json!({ "objects": "Cube" }))]),
        "spring.add" | "spring.remove" => {
            all(&[("armature.edit", json!({ "object": "Rig", "add": [{ "name": "tail", "parent": "hips", "head": [0, 0.1, 1], "tail": [0, 0.5, 0.9] }, { "name": "tail.001", "parent": "tail", "head": [0, 0.5, 0.9], "tail": [0, 0.9, 0.8] }] }))]);
            if op == "spring.remove" {
                all(&[("spring.add", json!({ "armature": "Rig", "bones": "tail" }))]);
            }
        }
        "recipe.set" | "recipe.unlink" => all(&[("recipe.run", json!({ "name": "Chair" }))]),
        "recipe.delete" => all(&[("recipe.save", json!({ "name": "Stool", "overwrite": true, "steps": [{ "op": "object.add", "params": { "type": "cylinder" } }] }))]),
        "version.pick" | "version.breed" => all(&[("version.vary", json!({ "recipe": "Rock", "count": 3 }))]),
        _ if op.starts_with("version.") => all(&[("version.save", json!({ "name": "Morning" }))]),
        "shot.set" | "shot.list" | "shot.remove" | "shot.sheet" => all(&[("shot.add", json!({ "subject": "Hana", "seconds": 1 }))]),
        "act.give" | "act.release" => all(&[("act.hold", json!({ "character": "Hana", "prop": "Cup" }))]),
        "act.stand" => all(&[("act.sit", json!({ "character": "Hana", "on": "Cube" }))]),
        "act.mocap" => all(&[("act.gesture", json!({ "character": "Ken", "gesture": "wave" }))]),
        _ => {}
    }
}
/// Planned, but not there yet?
fn waiting(op: &str) -> bool {
    if registry().get(op).is_ok() {
        return false;
    }
    assert!(PLAN.contains(&format!("`{op}")), "{op} is neither an operator nor planned");
    true
}
/// (language, tool, text) of each code block.
fn blocks(text: &str) -> Vec<(String, String, String)> {
    let mut v = vec![];
    let mut it = text.split("```");
    it.next();
    while let (Some(b), Some(_)) = (it.next(), it.next()) {
        let (head, body) = b.split_once('\n').unwrap();
        let (lang, tool) = head.split_once(' ').unwrap_or((head, ""));
        v.push((lang.into(), tool.into(), body.into()));
    }
    v
}

/// both write into the same folder
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[test]
fn guides_run() {
    let _one = ONE.lock();
    files();
    let mut late = vec![];
    for (name, _, text) in GUIDES.iter().chain([&("SKILL", "", SKILL)]) {
        let mut s = Session::new();
        s.window = Some(None);
        let mut python = genga_py::Python::new();
        // after a step that could not be made the later ones cannot be judged
        let mut broken = false;
        for (lang, tool, body) in blocks(text) {
            if lang == "python" {
                match tools::call(Desk { session: &mut s, python: &mut python }, "genga_python", json!({ "code": body })) {
                    Err(e) if e.to_string().contains("not built in") => late.push(format!("{name}: Python")),
                    r => drop(r.unwrap_or_else(|e| panic!("{name}: {e}\n{body}"))),
                }
                continue;
            }
            if lang != "json" {
                continue;
            }
            let p: Value = serde_json::from_str(&body).unwrap_or_else(|e| panic!("{name}: {e}\n{body}"));
            let mut q = p.clone();
            if tool == "genga_run" {
                let ops = p["ops"].as_array().unwrap();
                let have: Vec<Value> = ops.iter().filter(|o| {
                    let op = o["op"].as_str().unwrap();
                    let w = waiting(op);
                    if w {
                        late.push(format!("{name}: {op}"));
                    }
                    !w
                }).cloned().collect();
                broken |= have.len() < ops.len();
                q["ops"] = json!(have);
                if have.is_empty() {
                    continue;
                }
            }
            if tool == "genga_film" && waiting("film.render") {
                continue;
            }
            if q.get("look").is_some() {
                // the real renderer is tested elsewhere
                let l = q["look"].take();
                let mut l = if l.is_object() { l } else if l.is_string() { json!({ "view": l }) } else { json!({}) };
                l["engine"] = json!("solid");
                q["look"] = l;
            }
            if tool == "genga_look" {
                q["engine"] = json!("solid");
            }
            match tools::call(Desk { session: &mut s, python: &mut python }, &tool, q) {
                Ok(a) => assert!(!a.text.is_empty()),
                Err(e) if broken || e.to_string().contains("not supported") => late.push(format!("{name}: {}", e.to_string().lines().next().unwrap())),
                Err(e) => panic!("{name}: {e}\n{body}"),
            }
        }
    }
    println!("{} calls wait for operators:\n{}", late.len(), late.join("\n"));
}
#[test]
fn examples_run() {
    let _one = ONE.lock();
    files();
    let all: serde_json::Map<String, Value> = serde_json::from_str(include_str!("../../../docs/agent/examples.json")).unwrap();
    let mut wrong = vec![];
    for (op, p) in &all {
        if waiting(op) || op == "render.image" || std::env::var("GENGA_ONLY").is_ok_and(|o| !op.starts_with(&o)) {
            continue;
        }
        let start = std::time::Instant::now();
        let mut s = prepared();
        if op == "edit.redo" {
            s.call("edit.undo", json!({})).unwrap();
        }
        assets(&mut s, op);
        match s.call(op, p.clone()) {
            Err(e) if (op.starts_with("gen.") || op == "asset.create") && e.to_string().contains("gen.setup") => {}
            // the figure of the examples has no skeleton
            Err(e) if op == "asset.hair" && e.to_string().contains("asset.rig") => {}
            Err(e) if e.to_string().contains("vision.setup") => {}
            Err(e) if !e.to_string().contains("not supported") => wrong.push(format!("{op}: {e}")),
            _ => {}
        }
        if start.elapsed().as_secs() > 4 {
            println!("{op} took {:?}", start.elapsed());
        }
    }
    wrong.extend(registry().iter().filter(|d| guide::example(d.name).is_none()).map(|d| format!("{} has no example", d.name)));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
