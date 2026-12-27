//! The asset page off-screen, with real clicks. `GENGA_SHOTS=<folder>` keeps the pictures.

use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use genga_gui::{App, *};
use genga_ops::Session;
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

type Window = Harness<'static, App>;

fn window(w: f32, h: f32, scale: f32, folder: &Path) -> Window {
    genga_gui::prepare_display();
    let folder = folder.to_path_buf();
    let mut h = Harness::builder().with_size([w, h]).with_pixels_per_point(scale).with_accessibility_check(true).with_step_dt(1.0 / 60.0).wgpu().build_eframe(move |cc| {
        let mut a = App::new(Session::new());
        a.prefs.assets = Some(folder);
        a.attach(cc);
        a
    });
    h.run_steps(4);
    h
}
fn shot(h: &mut Window, name: &str) {
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().expect("draw").save(format!("{d}/{name}.png")).unwrap();
    }
}
/// Work goes on in threads: draw until something is there.
fn until(h: &mut Window, seconds: u64, what: &str, mut f: impl FnMut(&Window) -> bool) {
    let t = Instant::now();
    if std::env::var_os("GENGA_TALK").is_some() {
        eprintln!("{:.0} MB before waiting for {what}", memory());
    }
    while !f(h) {
        if t.elapsed() > Duration::from_secs(seconds) {
            // what one would have seen
            shot(h, "stuck");
            let all: Vec<String> = h.query_all_by_label_contains("").filter_map(|n| { let n = n.accesskit_node(); n.label().or_else(|| n.value()) }).collect();
            panic!("waited {seconds} s for: {what}\nmessages: {:?}\non the page: {}", h.state().messages.iter().map(|m| &m.text).collect::<Vec<_>>(), all.join(" | "));
        }
        std::thread::sleep(Duration::from_millis(15));
        h.step();
    }
    h.run_steps(3);
}
/// Pictures are read in threads as well.
fn settle(h: &mut Window) {
    for _ in 0..25 {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    // the textures of the preview are made in the background, too
    let t = Instant::now();
    while h.ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("stage-busy"))).unwrap_or(false) && t.elapsed().as_secs() < 40 {
        std::thread::sleep(Duration::from_millis(30));
        h.step();
    }
    h.run_steps(2);
}
/// Finished assets to look at (made by the real generator), if this machine has them.
fn real() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("HOME")?).join(".cache/genga-ref/work/G1b/assets");
    p.is_dir().then_some(p)
}

#[test]
fn first_pictures() {
    let Some(dir) = real() else { return };
    let mut h = window(1600.0, 1000.0, 1.0, &dir);
    until(&mut h, 10, "the shelf", |h| h.query_by_label("Asset goblin").is_some());
    settle(&mut h);
    shot(&mut h, "empty");
    h.get_by_label("Asset goblin").click();
    until(&mut h, 60, "the goblin", |h| h.query_by_label("Model goblin").is_some());
    settle(&mut h);
    shot(&mut h, "finished");
}

/// The real thing, by hand: assets that only have a model get skeleton, moves and files with the button beside
/// "it has no skeleton". `GENGA_VISION_DIR` has the networks, `GENGA_REAL` names the assets.
#[test]
#[ignore = "needs real assets and the networks of asset.rig; takes minutes"]
fn real_moves() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(from) = real() else { return };
    let f = Fake::empty();
    for n in std::env::var("GENGA_REAL").unwrap_or("goblin".into()).split(',') {
        let to = f.made().join(n);
        std::fs::create_dir_all(to.join("steps")).unwrap();
        for d in ["", "steps"] {
            for e in std::fs::read_dir(from.join(n).join(d)).unwrap().flatten().filter(|e| e.path().is_file()) {
                std::fs::copy(e.path(), to.join(d).join(e.file_name())).unwrap();
            }
        }
        let mut h = window(1600.0, 1000.0, 1.0, &f.made());
        click(&mut h, &format!("Asset {n}"));
        until(&mut h, 60, "the model", |h| there(h, &format!("Model {n}")));
        settle(&mut h);
        click(&mut h, "Add Skeleton and Moves");
        let start = Instant::now();
        let mut seen = std::collections::BTreeSet::new();
        until(&mut h, 900, "skeleton and moves", |h| {
            let j = h.state().any_making().map(|j| j.now.clone());
            if let Some(j) = &j && seen.insert(j.clone()) {
                eprintln!("{:6.1} s  {j}  {:.0} MB", start.elapsed().as_secs_f32(), memory());
            }
            j.is_none()
        });
        until(&mut h, 60, "the moves", |h| there(h, "Move walk"));
        settle(&mut h);
        shot(&mut h, &format!("real-{n}"));
        let all: Vec<String> = h.query_all_by_label_contains("Move ").filter_map(|n| n.accesskit_node().label()).collect();
        eprintln!("{n}: {all:?}");
        for m in all.iter().filter(|m| ["Move walk", "Move run", "Move attack_heavy", "Move bite"].contains(&&***m)) {
            click(&mut h, m);
            h.run_steps(25);
            shot(&mut h, &format!("real-{n}-{}", &m[5..]));
        }
    }
}

// ---------------------------------------------------------------- a pretended generator

/// A home for the generators whose programs are scripts: they say what the real ones said once and hand out a
/// small model. `engine/mode`: fine, slow (waits for the file `engine/go`), memory (fails).
struct Fake {
    dir: PathBuf,
}
impl Drop for Fake {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.dir);
    }
}
/// The tests of this file share one environment, so they take turns.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Fake {
    fn empty() -> Fake {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("genga-assets-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(dir.join("made")).unwrap();
        std::fs::create_dir_all(dir.join("gen/engine")).unwrap();
        // SAFETY: the tests hold `ONE`, and what they started before has ended
        unsafe {
            std::env::set_var("GENGA_GEN_DIR", dir.join("gen"));
            // the live link of the window
            std::env::set_var("XDG_DATA_HOME", dir.join("data"));
        }
        let f = Fake { dir };
        f.script("engine/nvidia-smi", "#!/bin/sh\n[ \"$1\" = -q ] && exit\necho 'Test Card, 8192, 6800'\n");
        f
    }
    fn new() -> Fake {
        let f = Fake::empty();
        let gen_ = f.dir.join("gen");
        std::fs::create_dir_all(gen_.join("models/loras")).unwrap();
        for x in genga_gen::setup::FILES.iter().filter(|x| x.proof.is_empty()) {
            // right size, no content
            std::fs::File::create(gen_.join(x.path)).unwrap().set_len(x.bytes).unwrap();
        }
        f.put("engine/recorded.log", include_str!("../../genga-ops/src/domains/gen/recorded.log"));
        f.put("engine/patience", "1");
        f.put("engine/meminfo", "MemTotal: 16000000 kB\nMemAvailable: 12000000 kB\n");
        f.mode("fine");
        f.script(
            "engine/trellis-cli",
            r#"#!/bin/bash
here=$(dirname "$0"); mode=$(cat "$here/mode"); out=$2
case "$*" in *--bg-only*) cp "$here/cutout.png" "${out%.glb}_cutout.png"; exit 0;; esac
[ "$mode" = slow ] && { head -30 "$here/recorded.log"; for i in $(seq 600); do [ -f "$here/go" ] && break; sleep 0.05; done; }
[ "$mode" = memory ] && { head -30 "$here/recorded.log"; echo "ggml_backend_cuda_buffer_type_alloc_buffer: allocating 1311.98 MiB on device 0: cuda_malloc failed" >&2; echo "GGML status: error (failed to allocate memory)"; exit 1; }
cat "$here/recorded.log"; cp "$here/model.glb" "$out"
"#,
        );
        std::fs::create_dir_all(gen_.join("words")).unwrap();
        f.script("words/sd-cli", "#!/bin/bash\nexit 1\n");
        std::fs::create_dir_all(gen_.join("lib")).unwrap();
        f.put("lib/libgomp.so.1", "");
        let joints = f.dir.join("data/genga/vision");
        std::fs::create_dir_all(&joints).unwrap();
        for n in ["body-a87e1af4", "hand-45c9e1aa", "face-810bc482"] {
            std::fs::write(joints.join(format!("{n}.onnx")), "").unwrap();
        }
        // a red box with a yellow nose at -Y and a blue back
        let mut s = Session::with(genga_core::Doc::empty());
        for (ty, name, size, at, color) in [("rounded_box", "Body", [0.5, 0.4, 0.8], [0.0, 0.0, 0.0], "#c03020"), ("sphere", "Nose", [0.2, 0.2, 0.2], [0.0, -0.2, 0.15], "#f0d020"), ("cube", "Back", [0.3, 0.1, 0.4], [0.0, 0.2, 0.0], "#2040c0")] {
            s.call("object.add", json!({ "type": ty, "name": name, "size": size, "location": at, "color": color })).unwrap();
        }
        s.call("file.export", json!({ "path": gen_.join("engine/model.glb") })).unwrap();
        let photo = photo(&s.doc, 35.0);
        photo.save(gen_.join("engine/cutout.png")).unwrap();
        photo.save(f.dir.join("old_barrel.png")).unwrap();
        f
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join("gen").join(name), text).unwrap();
    }
    fn script(&self, name: &str, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        self.put(name, text);
        std::fs::set_permissions(self.dir.join("gen").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn mode(&self, m: &str) {
        self.put("engine/mode", m);
    }
    fn made(&self) -> PathBuf {
        self.dir.join("made")
    }
    fn picture(&self) -> PathBuf {
        self.dir.join("old_barrel.png")
    }
}
/// The plain shapes of a document from an angle in degrees, on nothing.
fn photo(d: &genga_core::Doc, around: f32) -> image::RgbaImage {
    use genga_core::glam::{Vec3, vec3};
    let n = 640usize;
    let (mut out, mut deep) = (image::RgbaImage::new(n as u32, n as u32), vec![f32::MAX; n * n]);
    let (s, c) = around.to_radians().sin_cos();
    let see = |p: Vec3| vec3(320.0 + (p.x * c + p.y * s) * 560.0, 330.0 - (p.z * 0.98 - (p.y * c - p.x * s) * -0.17) * 560.0, p.y * c - p.x * s);
    for (name, o) in &d.objects {
        let Ok(m) = d.mesh_of(name) else { continue };
        let color = match name.as_str() { "Body" => [192, 48, 32], "Nose" => [240, 208, 32], _ => [32, 64, 192] };
        for f in m.faces() {
            let p: Vec<Vec3> = f.iter().map(|v| see(m.positions[*v as usize] * o.scale + o.location)).collect();
            for k in 1..p.len() - 1 {
                let (a, b, c) = (p[0], p[k], p[k + 1]);
                let area = (b - a).truncate().perp_dot((c - a).truncate());
                if area.abs() < 1e-6 {
                    continue;
                }
                let light = 0.75 + 0.25 * (b - a).cross(c - a).normalize_or_zero().z.abs();
                let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
                for y in lo.y.max(0.0) as usize..=(hi.y as usize).min(n - 1) {
                    for x in lo.x.max(0.0) as usize..=(hi.x as usize).min(n - 1) {
                        let q = vec3(x as f32 + 0.5, y as f32 + 0.5, 0.0);
                        let w = [(b, c), (c, a), (a, b)].map(|(u, v)| (v - u).truncate().perp_dot((q - u).truncate()) / area);
                        let z = w[0] * a.z + w[1] * b.z + w[2] * c.z;
                        if w.iter().all(|w| *w >= 0.0) && z < deep[y * n + x] {
                            deep[y * n + x] = z;
                            let [r, g, b] = color.map(|c| (c as f32 * light) as u8);
                            out.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, 255]));
                        }
                    }
                }
            }
        }
    }
    out
}
/// A file that falls on the window.
#[derive(Debug)]
struct Falls(PathBuf);
impl egui::DroppedFile for Falls {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> std::result::Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}
fn drop_on(h: &mut Window, p: &Path) {
    h.input_mut().dropped_files.push(std::sync::Arc::new(Falls(p.into())));
    h.run_steps(2);
}
fn there(h: &Window, label: &str) -> bool {
    h.query_by_label(label).is_some()
}
/// Click something that can be clicked by now.
fn click(h: &mut Window, label: &str) {
    until(h, 30, label, |h| h.query_by_label(label).is_some_and(|n| !n.accesskit_node().is_disabled()));
    h.get_by_label(label).click();
    h.run_steps(3);
}
fn says(h: &Window, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// A picture is dropped, one button is pressed, and at the end lies a file for Godot. Everything else in the window
/// works while it grows.
#[test]
fn a_picture_becomes_a_file_for_godot() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::new();
    f.mode("slow");
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    until(&mut h, 20, "what is installed", |h| there(h, "Licences of the generators"));
    assert!(!says(&h, "downloaded"), "everything is here, so nothing is said about it");
    assert!(h.get_by_label("Make").accesskit_node().is_disabled(), "nothing is given yet");
    drop_on(&mut h, &f.picture());
    settle(&mut h);
    shot(&mut h, "asked");
    click(&mut h, "Make");
    until(&mut h, 60, "the model step", |h| h.state().any_making().is_some_and(|j| j.now.to_lowercase().contains("shape") || j.done > 0.2) && there(h, "Stop"));
    settle(&mut h);
    shot(&mut h, "growing");
    // one at a time, and the rest of the window is free
    click(&mut h, "New");
    h.get_by_label("What You Want").type_text("a barrel");
    h.run_steps(3);
    assert!(h.get_by_label("Make").accesskit_node().is_disabled());
    h.state_mut().layout.go("Layout");
    h.run_steps(3);
    assert!(h.state_mut().run("object.add", json!({ "type": "cube", "name": "Mine" })).is_some());
    h.state_mut().layout.go("Assets");
    h.run_steps(2);
    f.put("engine/go", "");
    until(&mut h, 120, "the end", |h| h.state().any_making().is_none());
    let folder = f.made().join("old_barrel");
    let made = h.state().makings.ended.get(&folder).cloned();
    assert!(matches!(&made, Some(making::Ended::Made(n)) if h.state().session.doc.objects.contains_key(n)), "{made:?}");
    assert!(h.state().session.doc.objects.contains_key("Mine") && h.state().session.doc.objects.contains_key("Cube"));
    click(&mut h, "Asset old barrel");
    until(&mut h, 30, "the model", |h| there(h, "Model old barrel"));
    settle(&mut h);
    shot(&mut h, "made");
    // it comes into the scene as one step
    assert_eq!(h.state().session.undo_depth(), 2, "{:?}", h.state().session.history());
    // out, into a folder with a game in it
    let game = f.dir.join("game/models");
    std::fs::create_dir_all(&game).unwrap();
    std::fs::write(f.dir.join("game/project.godot"), "").unwrap();
    h.state_mut().prefs.folders.insert("assets-out".into(), game.clone());
    click(&mut h, "Export");
    until(&mut h, 60, "the files", |h| there(h, "Open Folder"));
    assert!(game.join("old_barrel/old_barrel.glb").is_file() && game.join("old_barrel/old_barrel.tscn").is_file());
    shot(&mut h, "exported");
    // the model once more, stopped half-way: what was there stays
    std::fs::remove_file(f.dir.join("gen/engine/go")).unwrap();
    click(&mut h, "Make Model Again");
    until(&mut h, 60, "it runs", |h| there(h, "Stop"));
    click(&mut h, "Stop");
    until(&mut h, 60, "it stops", |h| h.state().any_making().is_none());
    settle(&mut h);
    shot(&mut h, "stopped");
    assert!(there(&h, "Go On"));
}

/// What goes wrong is said in plain words, and the next try goes on from there.
#[test]
fn a_failure_says_why_and_goes_on() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::new();
    f.mode("memory");
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    until(&mut h, 20, "what is installed", |h| there(h, "Licences of the generators"));
    drop_on(&mut h, &f.picture());
    click(&mut h, "Make");
    until(&mut h, 90, "the failure", |h| there(h, "Try Again"));
    settle(&mut h);
    shot(&mut h, "failed");
    f.mode("fine");
    click(&mut h, "Try Again");
    until(&mut h, 120, "the model", |h| there(h, "Model old barrel"));
    assert!(!there(&h, "Try Again"));
}

/// No card, and nothing downloaded: said in the field, and ready-made things work.
#[test]
fn a_computer_without_a_card() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    click(&mut h, "Files and licences");
    shot(&mut h, "download");
    f.script("engine/nvidia-smi", "#!/bin/sh\nexit 1\n");
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    until(&mut h, 20, "what is missing", |h| says(h, "NVIDIA"));
    settle(&mut h);
    shot(&mut h, "no-card");
    click(&mut h, "Ready-made");
}

/// The folder of an asset with a skeleton and moves, as asset.create leaves it.
fn figure(to: &Path) {
    let mut s = Session::with(genga_core::Doc::empty());
    s.call("character.create", json!({ "name": "Grub", "age": 40, "heads": 3.5, "faces": 12000 })).unwrap();
    let body = s.doc.objects.keys().find(|n| n.ends_with("Body")).unwrap().clone();
    s.call("asset.move", json!({ "object": body, "kind": "human", "moves": ["idle", "walk", "run", "attack", "die"] })).unwrap();
    s.doc.object_mut(&body).unwrap().props.insert("asset".into(), json!({ "kind": "human" }));
    std::fs::create_dir_all(to.join("steps")).unwrap();
    s.save(Some(&to.join("steps/moving.genga"))).unwrap();
    let size = s.bounds(&body).unwrap().size();
    let triangles = s.doc.mesh_of(&body).unwrap().faces().map(|f| f.len() - 2).sum::<usize>();
    let done = |seconds: f32, result: Value| json!({ "key": "x", "files": [], "seconds": seconds, "result": result });
    let steps = json!({ "picture": done(9.0, json!({})), "rig": done(12.0, json!({})), "moves": done(8.0, json!({})), "export": done(3.0, json!({})) });
    std::fs::write(to.join("steps/steps.json"), steps.to_string()).unwrap();
    std::fs::write(to.join("report.json"), json!({ "name": "Grub", "kind": "human", "object": body, "triangles": triangles, "size": [size.x, size.y, size.z] }).to_string()).unwrap();
}
/// Moves play in a loop when they are clicked, with the skeleton and the wire lines, and it stands still again.
#[test]
fn moves_play() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    figure(&f.made().join("grub"));
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    click(&mut h, "Asset Grub");
    until(&mut h, 60, "the model", |h| there(h, "Model Grub"));
    settle(&mut h);
    shot(&mut h, "still");
    click(&mut h, "Move walk");
    h.run_steps(20);
    shot(&mut h, "walk");
    click(&mut h, "Skeleton");
    click(&mut h, "Move attack_light");
    h.run_steps(25);
    shot(&mut h, "attack-bones");
    click(&mut h, "Wire Lines");
    click(&mut h, "Move attack_light");
    settle(&mut h);
    shot(&mut h, "wire");
    // only looked at: the scene is as it was
    assert_eq!(h.state().session.undo_depth(), 0);
    // asset.move made these moves: it would make the same again, so nothing is offered that cannot help
    until(&mut h, 60, "what is not right yet", |h| !says(h, "Measuring it") && (says(h, "nothing is wrong") || says(h, "foot") || says(h, "jump") || says(h, "body")));
    settle(&mut h);
    assert!(!there(&h, "Fix") && !there(&h, "Fix All"));
    // into a scene of 24 pictures a second in which nothing moves yet: it gets those of the asset, and the moves stay as long
    let long = |d: &genga_core::Doc| -> Vec<(String, f32)> {
        let o = d.objects.iter().find(|(_, o)| o.props.contains_key("asset")).unwrap().0;
        genga_ops::domains::asset_moves(d, o).iter().map(|m| (m.name.clone(), (m.frames[1] - m.frames[0]) / d.scene.fps)).collect()
    };
    let own = long(&genga_core::file::load(&f.made().join("grub/steps/moving.genga")).unwrap().doc);
    click(&mut h, "Export");
    until(&mut h, 120, "the files", |h| there(h, "Open Folder"));
    settle(&mut h);
    shot(&mut h, "moves-exported");
    let d = &h.state().session.doc;
    assert_eq!(d.scene.fps, 30.0);
    assert_eq!(long(d), own);
}

/// The folder of a chest with faults that calls repair: it is too high, hangs in the air and is scaled.
fn crooked(to: &Path) {
    let mut s = Session::with(genga_core::Doc::empty());
    s.call("object.add", json!({ "type": "rounded_box", "name": "crooked_box", "size": [0.3, 0.25, 0.2], "location": [0, 0, 1], "color": "#a06030" })).unwrap();
    s.call("asset.finish", json!({ "objects": "crooked_box", "name": "box", "texture": 256 })).unwrap();
    // two crumbs beside it
    let ball = genga_core::Primitive::from_name("ico_sphere").unwrap().build();
    let m = s.doc.mesh_of_mut("box").unwrap();
    let mut b = genga_core::Mesh::clone(m);
    for x in [0.2, 0.25] {
        let n = b.vert_count() as u32;
        let (mut pos, mut faces): (Vec<_>, Vec<Vec<u32>>) = (b.positions.to_vec(), b.faces().map(|f| f.to_vec()).collect());
        pos.extend(ball.positions.iter().map(|p| *p * 0.001 + genga_core::glam::vec3(x, 0.0, 0.1)));
        faces.extend(ball.faces().map(|f| f.iter().map(|v| v + n).collect::<Vec<_>>()));
        b = genga_core::Mesh::from_polygons(pos, &faces, &[]).unwrap();
    }
    b.materials = m.materials.clone();
    *m = b;
    let o = s.doc.object_mut("box").unwrap();
    o.scale = genga_core::glam::Vec3::splat(2.0);
    o.props.insert("asset".into(), json!({ "kind": "object", "height": 0.2 }));
    let gone: Vec<String> = s.doc.objects.keys().filter(|n| *n != "box").cloned().collect();
    s.call("object.delete", json!({ "objects": gone })).unwrap();
    std::fs::create_dir_all(to.join("steps")).unwrap();
    s.save(Some(&to.join("steps/clean.genga"))).unwrap();
    let done = |seconds: f32| json!({ "key": "x", "files": [], "seconds": seconds, "result": {} });
    std::fs::write(to.join("steps/steps.json"), json!({ "picture": done(9.0), "clean": done(12.0) }).to_string()).unwrap();
    std::fs::write(to.join("report.json"), json!({ "name": "Box", "kind": "object", "object": "box", "triangles": 12, "size": [0.6, 0.5, 0.4] }).to_string()).unwrap();
}
/// Fix All repairs what can be repaired in one step with this name, and after Undo the page says again what is wrong.
#[test]
fn faults_are_repaired() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    crooked(&f.made().join("box"));
    let mut h = window(1280.0, 760.0, 1.0, &f.made());
    click(&mut h, "Asset Box");
    until(&mut h, 60, "the model", |h| there(h, "Model Box"));
    until(&mut h, 60, "what is wrong", |h| there(h, "Fix All"));
    settle(&mut h);
    shot(&mut h, "faults");
    let few = h.query_all_by_label("Fix").count();
    assert!((2..=4).contains(&few), "a repair at the end of each line: {few}");
    click(&mut h, "Fix All");
    until(&mut h, 200, "the end of it", |h| says(h, "Yes, nothing is wrong"));
    settle(&mut h);
    shot(&mut h, "faults-repaired");
    assert!(!there(&h, "Fix All"));
    assert_eq!(h.state().session.history().0, ["asset.open", "Fix All"]);
    // undone: measured again, the findings belong to what is seen
    h.state_mut().session.undo();
    until(&mut h, 60, "the faults again", |h| there(h, "Fix All"));
    assert!(h.query_all_by_label("Fix").count() >= few);
    h.state_mut().session.redo();
    until(&mut h, 60, "that all is well", |h| says(h, "Yes, nothing is wrong"));
    // and one line alone
    h.state_mut().session.undo();
    until(&mut h, 60, "the faults again", |h| there(h, "Fix All"));
    settle(&mut h);
    h.query_all_by_label("Fix").next().unwrap().click();
    until(&mut h, 60, "what it did", |h| says(h, "1 repaired"));
    settle(&mut h);
    shot(&mut h, "faults-one");
    assert_eq!(h.state().session.history().0, ["asset.open", "Fix"]);
}

/// A real asset (a copy of its folder in the folder GENGA_REAL): what the page finds, what Fix All does to it, and how
/// long its moves are before and after.
#[test]
#[ignore = "needs a real asset"]
fn a_real_one_is_repaired() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = std::env::var_os("GENGA_REAL").map(PathBuf::from) else { return };
    let name = std::fs::read_dir(&dir).unwrap().flatten().next().unwrap().file_name().to_string_lossy().to_string();
    let mut h = window(1280.0, 760.0, 1.0, &dir);
    click(&mut h, &format!("Asset {name}"));
    until(&mut h, 60, "the model", |h| there(h, &format!("Model {name}")));
    until(&mut h, 100, "what it finds", |h| says(h, "nothing is wrong") || says(h, "foot") || says(h, "jump") || says(h, "Fix"));
    settle(&mut h);
    shot(&mut h, "real");
    let page = |h: &Window| h.query_all_by_label_contains("").filter_map(|n| { let n = n.accesskit_node(); n.value().or_else(|| n.label()) }).filter(|t| t.len() > 12 || t == "Fix").collect::<Vec<_>>().join(" | ");
    eprintln!("before: {}", page(&h));
    let long = |d: &genga_core::Doc| -> Vec<String> {
        let Some((o, _)) = d.objects.iter().find(|(_, o)| o.props.contains_key("asset")) else { return vec![] };
        genga_ops::domains::asset_moves(d, o).iter().map(|m| format!("{} {:.3}", m.name, (m.frames[1] - m.frames[0]) / d.scene.fps)).collect()
    };
    let start = Instant::now();
    let button = if there(&h, "Fix All") { "Fix All" } else { "Fix" };
    if h.query_all_by_label(button).count() > 0 {
        h.query_all_by_label(button).next().unwrap().click();
        until(&mut h, 200, "the end of it", |h| (says(h, " repaired") || says(h, "nothing is wrong")) && !says(h, "Repairing it"));
        settle(&mut h);
        shot(&mut h, "real-after");
        eprintln!("{button} took {:.0} s; after: {}", start.elapsed().as_secs_f32(), page(&h));
        eprintln!("{} pictures a second; {:?}; steps {:?}", h.state().session.doc.scene.fps, long(&h.state().session.doc), h.state().session.history().0);
    } else {
        click(&mut h, "Export");
        until(&mut h, 200, "the files", |h| there(h, "Open Folder"));
        eprintln!("{} pictures a second; {:?}; steps {:?}", h.state().session.doc.scene.fps, long(&h.state().session.doc), h.state().session.history().0);
    }
}

/// An agent makes an asset over the live link: its call is answered at once, the page shows how it grows, and
/// the finished thing is in the scene, as a step with the name of the agent.
#[test]
fn an_agent_makes_one() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::new();
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    h.state_mut().listen();
    h.run_steps(2);
    assert!(h.state().agent.listening(), "{:?}", h.state().agent.failed);
    let (picture, path) = (f.picture(), f.dir.join("elsewhere/barrel"));
    let to = path.clone();
    let agent = std::thread::spawn(move || {
        let mut c = genga_agent::live::Client::connect("Codex").expect("connect");
        let start = Instant::now();
        let a = c.call("genga_run", json!({ "ops": [{ "op": "asset.create", "picture": picture, "path": to }] })).map(|a| a.text).map_err(|e| e.to_string());
        let took = start.elapsed();
        // more than this step in one call is refused with the way out
        let e = c.call("genga_run", json!({ "ops": [{ "op": "asset.create", "words": "a red sword" }, { "op": "scene.info" }] })).map(|a| a.text).map_err(|e| e.to_string());
        let id: u64 = a.as_ref().ok().and_then(|a| a.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0);
        // the program of the agent asks again and again
        let mut ask = || c.call("genga_job", json!({ "id": id })).map(|a| a.text).map_err(|e| e.to_string());
        let mut end = ask();
        while start.elapsed() < Duration::from_secs(100) && end.as_ref().is_ok_and(|t| t.contains("is running")) {
            std::thread::sleep(Duration::from_millis(200));
            end = ask();
        }
        (a, took, e, end)
    });
    let t = Instant::now();
    while !agent.is_finished() && t.elapsed() < Duration::from_secs(120) {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let (a, took, e, end) = agent.join().unwrap();
    println!("{a:?} after {took:?}\n{e:?}\n{end:?}");
    assert!(a.unwrap().starts_with("Job ") && took < Duration::from_secs(10));
    assert!(e.unwrap_err().contains("asset.create"));
    assert!(end.unwrap().contains("finished after"));
    until(&mut h, 60, "the end", |h| h.state().any_making().is_none());
    until(&mut h, 30, "the model", |h| there(h, "Model old barrel") || there(h, "Model barrel"));
    settle(&mut h);
    shot(&mut h, "agent-made");
    let last = h.state().session.history().0.last().unwrap().to_string();
    assert!(last.contains("Codex"), "{last}");
    assert!(path.join("report.json").is_file());
}

/// Ready-made things need no card: one click, and it is in the scene and on the table.
#[test]
fn ready_made() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    click(&mut h, "Ready-made");
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(25));
        h.step();
    }
    shot(&mut h, "ready");
    click(&mut h, "Search");
    h.get_by_label("Search").type_text("coin");
    h.run_steps(3);
    click(&mut h, "Coin");
    until(&mut h, 30, "it on the table", |h| there(h, "Model Coin"));
    // it came in parts, and becomes one model by itself
    until(&mut h, 30, "that it is being finished", |h| says(h, "Finishing the Coin"));
    shot(&mut h, "ready-table");
    let d = &h.state().session.doc;
    assert!(!d.objects.contains_key("Cube"), "nobody has touched the cube, so it is not in the way");
    // whoever wants the files at once gets the finished one
    click(&mut h, "Export");
    h.run_steps(2);
    assert!(there(&h, "Finishing First") || there(&h, "Exporting") || there(&h, "Open Folder"));
    until(&mut h, 240, "the files", |h| there(h, "Open Folder"));
    until(&mut h, 60, "its measures", |h| says(h, "nothing is wrong") || there(h, "Fix"));
    settle(&mut h);
    shot(&mut h, "ready-finished");
    assert!(!there(&h, "Join Into One Model"));
    let d = &h.state().session.doc;
    let made = d.objects.iter().find(|(_, o)| o.props.contains_key("asset_made_of")).unwrap_or_else(|| panic!("{:?}", d.objects.keys())).0.clone();
    assert!(d.mesh_of(&made).is_ok());
    let to = f.made().join("coin");
    for n in ["coin.tscn", "preview.png"] {
        assert!(to.join(n).is_file(), "{n}: {:?}", std::fs::read_dir(&to).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
    }
    // one step brought it, and one step takes it away again
    assert_eq!(h.state().session.history().0, ["recipe.run"]);
    h.state_mut().session.undo();
    assert!(h.state().session.doc.objects.contains_key("Cube") && !h.state().session.doc.objects.contains_key(&made));
    h.run_steps(3);
}
/// Stopped, it stays as it came, and a button does it later.
#[test]
fn finishing_can_be_stopped() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    click(&mut h, "Ready-made");
    click(&mut h, "Search");
    h.get_by_label("Search").type_text("treasure chest");
    h.run_steps(3);
    click(&mut h, "Treasure Chest");
    until(&mut h, 30, "that it is being finished", |h| says(h, "Finishing the Treasure Chest"));
    click(&mut h, "Stop");
    until(&mut h, 30, "the button", |h| there(h, "Join Into One Model"));
    settle(&mut h);
    shot(&mut h, "ready-parts");
    assert_eq!(h.state().session.history().0, ["recipe.run"]);
    click(&mut h, "Join Into One Model");
    until(&mut h, 240, "one model", |h| says(h, "nothing is wrong") || there(h, "Fix") || there(h, "Add Moves"));
    settle(&mut h);
    shot(&mut h, "ready-joined");
    assert_eq!(h.state().session.history().0, ["recipe.run", "asset.finish"]);
}

/// A building kit: all its pieces and a room, and the files Godot needs.
#[test]
#[ignore = "bakes three kits, one of them sharp: a minute or two"]
fn a_kit() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    click(&mut h, "Ready-made");
    until(&mut h, 20, "the kits", |h| there(h, "Search"));
    click(&mut h, "Search");
    h.get_by_label("Search").type_text("dungeon kit");
    h.run_steps(3);
    let start = Instant::now();
    click(&mut h, "Dungeon Kit");
    settle(&mut h);
    // slow, failed, or stuck: the lines printed here say which, and the picture shows where it ended
    let (mut seen, mut told) = (String::new(), 0);
    while !there(&h, "Model Dungeon Room") {
        std::thread::sleep(Duration::from_millis(15));
        h.step();
        let now = start.elapsed().as_secs_f32();
        let t = h.query_by_label_contains("Making the Dungeon Kit, ").and_then(|n| { let n = n.accesskit_node(); n.value().or_else(|| n.label()) }).unwrap_or_else(|| "nothing is being made".into());
        if t != seen {
            eprintln!("{now:6.1} s  {t}  {:.0} MB", memory());
            seen = t;
        }
        let all: Vec<(String, bool)> = h.state().messages.iter().map(|m| (m.text.clone(), m.kind == genga_gui::app::MessageKind::Error)).collect();
        for (m, _) in all.iter().skip(told) {
            eprintln!("{now:6.1} s  message: {m}");
        }
        told = all.len();
        if now > 600.0 || all.iter().any(|m| m.1) {
            shot(&mut h, "kit-failed");
            panic!("no room after {now:.0} s; last seen: {seen}; messages: {all:?}");
        }
    }
    h.run_steps(3);
    let took = start.elapsed().as_secs_f32();
    eprintln!("the kit took {took:.1} s");
    settle(&mut h);
    shot(&mut h, "kit");
    assert!(took < 60.0);
    assert!(says(&h, "pieces that fit together") && says(&h, "512 pixels") && there(&h, "Make It Sharp"));
    assert_eq!(h.state().session.undo_depth(), 1);
    click(&mut h, "Export");
    let start = Instant::now();
    while !there(&h, "Open Folder") && start.elapsed().as_secs() < 60 {
        std::thread::sleep(Duration::from_millis(15));
        h.step();
    }
    settle(&mut h);
    shot(&mut h, "kit-exported");
    eprintln!("the export took {:.1} s; messages: {:?}", start.elapsed().as_secs_f32(), h.state().messages.iter().map(|m| &m.text).collect::<Vec<_>>());
    assert!(there(&h, "Open Folder"), "the kit was not written");
    let to = f.made().join("dungeon_room");
    assert!(to.join("dungeon_room.tscn").is_file() && to.join("dungeon_library.tres").is_file(), "{:?}", std::fs::read_dir(&to).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
    // a second kit beside it: its house is built of its own pieces, and the sharp one is this one again
    click(&mut h, "Ready-made");
    until(&mut h, 20, "the kits", |h| there(h, "Search"));
    click(&mut h, "Clear");
    click(&mut h, "Search");
    h.get_by_label("Search").type_text("village kit");
    h.run_steps(3);
    click(&mut h, "Village Kit");
    until(&mut h, 120, "the house", |h| there(h, "Model Village House"));
    settle(&mut h);
    shot(&mut h, "kit-village");
    let used = |h: &Window, room: &str| -> std::collections::BTreeSet<String> {
        let d = &h.state().session.doc;
        d.with_descendants(room).iter().filter_map(|n| d.mesh_of(n).ok()).flat_map(|m| m.materials.iter().flatten().cloned().collect::<Vec<_>>()).collect()
    };
    for (room, kit) in [("Village House", "village"), ("Dungeon Room", "dungeon")] {
        let u = used(&h, room);
        assert!(!u.is_empty() && u.iter().all(|m| m.starts_with(kit)), "{room} is made of {u:?}");
    }
    let start = Instant::now();
    let pieces = h.state().session.doc.objects.len();
    click(&mut h, "Make It Sharp");
    until(&mut h, 300, "the sharp one", |h| there(h, "Model Village House") && !there(h, "Make It Sharp"));
    eprintln!("2048 pixels took {:.1} s, {:.0} MB", start.elapsed().as_secs_f32(), memory());
    settle(&mut h);
    shot(&mut h, "kit-sharp");
    let d = &h.state().session.doc;
    assert_eq!(d.objects.len(), pieces);
    let size = |kit: &str| {
        let o = d.objects.values().find(|o| o.props.get("kit_piece").is_some_and(|p| p[0] == *kit)).unwrap();
        let i = &d.images[o.props["asset_look"]["images"][0].as_str().unwrap()];
        image::load_from_memory(&i.packed).unwrap().width()
    };
    assert_eq!((size("village"), size("dungeon")), (2048, 512));
    assert!(used(&h, "Village House").iter().all(|m| m.starts_with("village")));
}

/// Trees, plants and rocks: found by the old words, made with a click, changed with a few numbers, written for Godot.
#[test]
fn nature_grows() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    click(&mut h, "Ready-made");
    settle(&mut h);
    shot(&mut h, "nature");
    assert!(says(&h, "Nature") && there(&h, "Oak") && !there(&h, "Pine Tree") && !there(&h, "Flower"));
    click(&mut h, "Search");
    h.get_by_label("Search").type_text("tree");
    h.run_steps(3);
    assert!(there(&h, "Oak") && there(&h, "Sapling") && !there(&h, "Boulder"));
    let start = Instant::now();
    click(&mut h, "Oak");
    until(&mut h, 120, "the oak", |h| there(h, "Model Oak"));
    eprintln!("the oak took {:.1} s", start.elapsed().as_secs_f32());
    until(&mut h, 120, "the check", |h| says(h, "Yes, nothing is wrong"));
    settle(&mut h);
    shot(&mut h, "nature-oak");
    assert_eq!(h.state().session.undo_depth(), 1);
    let seed = |h: &Window, n: &str| h.state().session.doc.objects[n].props["nature"]["seed"].as_u64().unwrap();
    assert_eq!(seed(&h, "Oak"), 1);
    click(&mut h, "Another One");
    until(&mut h, 120, "the next oak", |h| h.state().session.undo_depth() == 2);
    assert_eq!(seed(&h, "Oak"), 2);
    until(&mut h, 120, "the check", |h| says(h, "Yes, nothing is wrong"));
    click(&mut h, "Low Poly");
    until(&mut h, 120, "the simple oak", |h| h.state().session.undo_depth() == 3);
    until(&mut h, 120, "the check", |h| says(h, "Yes, nothing is wrong"));
    settle(&mut h);
    shot(&mut h, "nature-low-poly");
    assert_eq!(h.state().session.doc.objects["Oak"].props["nature"]["style"], "low_poly");
    click(&mut h, "Low Poly");
    until(&mut h, 120, "the oak as before", |h| h.state().session.undo_depth() == 4);
    let write = |h: &mut Window, name: &str| {
        until(h, 60, "nothing to do", |h| there(h, "Export") && !says(h, "Growing") && !says(h, "Measuring"));
        click(h, "Export");
        until(h, 120, "the files", |h| there(h, "Open Folder"));
        settle(h);
        shot(h, &format!("nature-{name}-exported"));
        let to = f.made().join(name);
        assert!(to.join(format!("{name}.tscn")).is_file(), "{name}");
        if let Some(keep) = std::env::var_os("GENGA_SHOTS") {
            let keep = PathBuf::from(keep).join("../written").join(name);
            let _ = std::fs::remove_dir_all(&keep);
            std::fs::create_dir_all(&keep).unwrap();
            for e in std::fs::read_dir(&to).unwrap().flatten().filter(|e| e.path().is_file()) {
                std::fs::copy(e.path(), keep.join(e.file_name())).unwrap();
            }
        }
        to
    };
    write(&mut h, "oak");
    for (name, plain) in [("Daisy", "daisy"), ("Boulder", "boulder")] {
        click(&mut h, "Ready-made");
        // the words from before are still there
        if there(&h, "Clear") {
            click(&mut h, "Clear");
        }
        let start = Instant::now();
        click(&mut h, name);
        until(&mut h, 180, name, |h| there(h, &format!("Model {name}")));
        eprintln!("{name} took {:.1} s", start.elapsed().as_secs_f32());
        until(&mut h, 120, "the check", |h| there(h, "Measure Again"));
        settle(&mut h);
        shot(&mut h, &format!("nature-{plain}"));
        assert!(says(&h, "Yes, nothing is wrong"), "{name}");
        let to = write(&mut h, plain);
        assert_eq!(to.join(format!("{plain}_patch.tscn")).is_file(), plain == "daisy");
    }
}

/// Stop beside a kit that is being made ends the work, and the scene is as it was.
#[test]
fn a_kit_can_be_stopped() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    click(&mut h, "Ready-made");
    click(&mut h, "Village Kit");
    h.run_steps(20);
    until(&mut h, 60, "it to begin", |h| says(h, "Making the Village Kit, "));
    settle(&mut h);
    shot(&mut h, "kit-making");
    assert!(says(&h, "about 20 seconds"));
    // one on the page, one in the status bar
    let page = h.query_all_by_label("Stop").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).expect("a Stop on the page");
    assert!(page.rect().top() < 200.0);
    page.click();
    h.run_steps(3);
    let start = Instant::now();
    until(&mut h, 60, "the end", |h| !says(h, "Making the Village Kit, "));
    until(&mut h, 60, "the message", |h| says(h, "was stopped"));
    eprintln!("the kit stopped after {:.1} s", start.elapsed().as_secs_f32());
    shot(&mut h, "kit-stopped");
    assert_eq!(h.state().session.undo_depth(), 0);
    assert!(h.state().session.doc.objects.contains_key("Cube"));
}

/// Main memory of this process, MB.
fn memory() -> f64 {
    let t = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0);
    kb("RssAnon:") / 1000.0
}
/// Ten assets with large textures of their own, opened one after the other: none stays behind in the memory.
#[test]
fn nothing_stays_behind() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    for k in 0..10u32 {
        let to = f.made().join(format!("box_{k}"));
        std::fs::create_dir_all(to.join("steps")).unwrap();
        let png = to.join("steps/picture.png");
        image::RgbImage::from_fn(2048, 2048, |x, y| image::Rgb([(x / 8 * 37 % 255) as u8, (y / 8 * 53 % 255) as u8, (k * 25) as u8])).save(&png).unwrap();
        let mut s = Session::with(genga_core::Doc::empty());
        s.call("object.add", json!({ "type": "rounded_box", "name": "Box", "size": [0.5, 0.5, 0.8], "color": "#ffffff" })).unwrap();
        let m = s.doc.materials.keys().next().unwrap().clone();
        s.call("material.texture", json!({ "material": m, "image": png })).unwrap();
        s.doc.object_mut("Box").unwrap().props.insert("asset".into(), json!({ "kind": "object" }));
        s.save(Some(&to.join("steps/clean.genga"))).unwrap();
        std::fs::write(to.join("steps/steps.json"), json!({ "picture": { "key": "x", "files": ["picture.png"], "seconds": 1.0, "result": {} }, "clean": { "key": "x", "files": [], "seconds": 1.0, "result": {} } }).to_string()).unwrap();
        std::fs::write(to.join("report.json"), json!({ "name": format!("box {k}"), "kind": "object", "object": "Box", "check": { "kind": "object", "wrong": [] } }).to_string()).unwrap();
    }
    let mut h = window(1600.0, 1000.0, 1.0, &f.made());
    // drawing needs the graphics card, which is this same memory here
    let rest = |h: &mut Window| {
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(1500));
            h.step();
            _ = h.render();
        }
        memory()
    };
    let mut all = vec![rest(&mut h)];
    for k in 0..10 {
        click(&mut h, &format!("Asset box {k}"));
        until(&mut h, 60, "the box", |h| there(h, &format!("Model box {k}")));
        settle(&mut h);
        _ = h.render();
        all.push(if k == 1 || k == 9 { rest(&mut h) } else { memory() });
    }
    shot(&mut h, "ten");
    eprintln!("MB after each: {:?}", all.iter().map(|m| m.round() as i32).collect::<Vec<_>>());
    assert!(all[10] < all[2] * 1.2, "{all:?}");
}

/// What was left out and what is older than the step before it says so.
#[test]
fn old_and_left_out_steps() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    let to = f.made().join("grub");
    figure(&to);
    let p = to.join("steps/steps.json");
    let mut v: Value = std::fs::read_to_string(&p).unwrap().parse().unwrap();
    v.as_object_mut().unwrap().shift_remove("moves");
    for (k, at) in [("picture", 100), ("rig", 900), ("export", 300)] {
        v[k]["at"] = json!(at);
    }
    std::fs::write(&p, v.to_string()).unwrap();
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    click(&mut h, "Asset Grub");
    until(&mut h, 60, "the model", |h| there(h, "Model Grub"));
    settle(&mut h);
    shot(&mut h, "old");
    let list = Session::new().call("asset.list", json!({ "path": to })).unwrap().result["assets"][0]["steps"].clone();
    let is = |s: &str, k: &str| list.as_array().unwrap().iter().any(|x| x["step"] == s && x[k] == true);
    assert!(is("export", "out_of_date") && is("moves", "skipped") && is("views", "skipped") && !is("rig", "out_of_date"), "{list}");
}

/// The usual windows, and one at 150 %.
#[test]
fn sizes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::empty();
    figure(&f.made().join("grub"));
    for (w, hi, scale, name) in [(1280.0, 720.0, 1.0, "1280"), (1600.0, 1000.0, 1.0, "1600"), (2560.0, 1440.0, 1.0, "2560"), (1280.0, 720.0, 1.5, "150"), (500.0, 340.0, 1.0, "tiny")] {
        let mut h = window(w, hi, scale, &f.made());
        until(&mut h, 20, "the shelf", |h| there(h, "Asset Grub") || w < 600.0);
        until(&mut h, 20, "what is installed", |h| there(h, "Download"));
        shot(&mut h, &format!("size-{name}-start"));
        if there(&h, "Asset Grub") {
            click(&mut h, "Asset Grub");
            until(&mut h, 60, "the model", |h| there(h, "Model Grub"));
            settle(&mut h);
            shot(&mut h, &format!("size-{name}-table"));
        }
    }
}

/// Typed and pasted: it finds out what it is and how high such a thing is. And a page that nobody touches costs nothing.
#[test]
fn typed_and_pasted() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::new();
    let mut h = window(1280.0, 720.0, 1.0, &f.made());
    until(&mut h, 20, "what is installed", |h| there(h, "Licences of the generators"));
    settle(&mut h);
    let wait = h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(wait > Duration::from_secs(1), "the empty page draws itself again after {wait:?}");
    h.get_by_label("What You Want").click();
    h.run_steps(2);
    h.event(egui::Event::Paste(f.picture().display().to_string()));
    h.run_steps(2);
    settle(&mut h);
    assert!(there(&h, "Take the Picture Away") && !h.get_by_label("Make").accesskit_node().is_disabled());
    h.get_by_label("Take the Picture Away").click();
    h.run_steps(2);
    assert!(h.get_by_label("Make").accesskit_node().is_disabled());
    h.get_by_label("What You Want").click();
    h.run_steps(2);
    h.get_by_label("What You Want").type_text("a red fox");
    h.run_steps(3);
    shot(&mut h, "typed");
    assert_eq!(h.get_by_label("What It Is").accesskit_node().value().as_deref(), Some("Auto: Animal"));
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().any_making().is_some(), "Enter makes it");
    assert_eq!(h.state().any_making().unwrap().asset.as_ref().unwrap().folder, f.made().join("red_fox"));
    until(&mut h, 60, "the painter fails", |h| h.state().any_making().is_none());
    assert!(matches!(h.state().makings.ended.get(&f.made().join("red_fox")), Some(making::Ended::Failed(_))));
}
