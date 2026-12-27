//! With a pretended generator: a script that says what the real one said once (`recorded.log`) and
//! hands out a small model.

use super::*;
use std::{fs, sync::atomic::{AtomicU32, Ordering}};

pub(in crate::domains) struct Fake {
    pub dir: PathBuf,
    pub s: Session,
}
impl Drop for Fake {
    fn drop(&mut self) {
        setup::use_home(None);
        _ = fs::remove_dir_all(&self.dir);
    }
}
/// A subject with a front: a red box with a yellow nose at -Y and a blue back. About as large as a raw model.
fn subject() -> Session {
    let mut s = Session::with(Doc::empty());
    let mut add = |ty: &str, name: &str, size: [f32; 3], at: [f32; 3], color: &str| { s.call("object.add", json!({"type": ty, "name": name, "size": size, "location": at, "color": color})).unwrap(); };
    add("rounded_box", "Body", [0.5, 0.4, 0.8], [0.0, 0.0, 0.0], "#c03020");
    add("sphere", "Nose", [0.2, 0.2, 0.2], [0.0, -0.2, 0.15], "#f0d020");
    add("cube", "Back", [0.3, 0.1, 0.4], [0.0, 0.2, 0.0], "#2040c0");
    s
}
pub(in crate::domains) fn fake(mode: &str) -> Fake {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("genga-gen-fake-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let engine = dir.join("engine");
    fs::create_dir_all(&engine).unwrap();
    fs::create_dir_all(dir.join("models/loras")).unwrap();
    for f in setup::FILES.iter().filter(|f| f.proof.is_empty()) {
        // right size, no content
        fs::File::create(dir.join(f.path)).unwrap().set_len(f.bytes).unwrap();
    }
    fs::write(engine.join("recorded.log"), include_str!("recorded.log")).unwrap();
    fs::write(engine.join("mode"), mode).unwrap();
    fs::write(engine.join("free"), if mode == "full card" { "900" } else { "6800" }).unwrap();
    fs::write(engine.join("meminfo"), format!("MemTotal: 16000000 kB\nMemAvailable: {} kB\n", if mode == "full memory" { 1_500_000 } else { 12_000_000 })).unwrap();
    let script = |name: &str, text: &str| {
        let p = engine.join(name);
        fs::write(&p, text).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    };
    // nobody waits long in a test
    fs::write(engine.join("patience"), "1").unwrap();
    script("nvidia-smi", "#!/bin/sh\n[ \"$1\" = -q ] && { echo '  Name            : /usr/lib/firefox/firefox -x'; echo '  Used GPU Memory : 812 MiB'; exit; }\necho \"Test Card, 8192, $(cat \"$(dirname \"$0\")/free\")\"\n");
    script(
        "trellis-cli",
        r#"#!/bin/bash
here=$(dirname "$0"); mode=$(cat "$here/mode"); out=$2
echo "$*" >> "$here/calls"
case "$*" in *--bg-only*) cp "$here/cutout.png" "${out%.glb}_cutout.png"; exit 0;; esac
[ "$mode" = crash ] && { head -20 "$here/recorded.log"; kill -SEGV $$; }
[ "$mode" = killed ] && { head -30 "$here/recorded.log"; kill -KILL $$; }
[ "$mode" = memory ] && { head -30 "$here/recorded.log"; echo "ggml_backend_cuda_buffer_type_alloc_buffer: allocating 1311.98 MiB on device 0: cuda_malloc failed" >&2; echo "GGML status: error (failed to allocate memory)"; exit 1; }
[ "$mode" = disk ] && { cat "$here/recorded.log"; echo "cannot write $out"; exit 1; }
[ "$mode" = silent ] && { cat "$here/recorded.log"; exit 0; }
[ "$mode" = slow ] && { echo $$ > "$here/pid"; head -30 "$here/recorded.log"; sleep 60; }
cat "$here/recorded.log"; cp "$here/model.glb" "$out"
"#,
    );
    // the painter copies pictures: a ball that stands for 9 drawings and then runs, paler in the middle
    let words = dir.join("words");
    fs::create_dir_all(words.join("frames")).unwrap();
    fs::write(words.join("recorded.log"), include_str!("recorded_motion.log")).unwrap();
    let painter = words.join("sd-cli");
    fs::write(
        &painter,
        r#"#!/bin/bash
here=$(dirname "$0"); mode=$(cat "$here/../engine/mode"); echo "$*" >> "$here/calls"
n=1; while [ $# -gt 0 ]; do case "$1" in upscale) crisp=1;; -i) in=$2;; --video-frames|-b) n=$2;; -o) out=$2;; output_path=*) array=${1#output_path=};; keep_dir=*) keep=${1#keep_dir=};; o[0-9]*=*) k=${1%%=*}; view[${k#o}]=${1#*=};; p[0-9]*=*) k=${1%%=*}; said[${k#p}]=${1#*=};; r[0-9]*_0=*) k=${1%%_0=*}; ref[${k#r}]=${1#*=};; esac; shift; done
[ "$mode" = slow ] && { echo $$ > "$here/pid"; sed "/ 2\/2 /q" "$here/recorded.log"; sleep 60; }
[ "$mode" = killed ] && { head -5 "$here/recorded.log"; kill -KILL $$; }
[ "$mode" = "dies once" ] && [ ! -f "$here/died" ] && { touch "$here/died"; head -5 "$here/recorded.log"; exit 0; }
[ "$mode" = dies ] && { head -5 "$here/recorded.log"; echo "4.20 [W] device memory precheck on CUDA0: need 1502.78 MB device. Continuing with the backend allocation"; [ -f "$here/later" ] && cp "$here/later" "$here/../engine/free"; exit 0; }
[ "$mode" = tight ] && { head -5 "$here/recorded.log"; echo "23.18 [E] line 62: Wan2.x-VACE-14B segment 7/42 failed during weight preparation: device memory precheck on CUDA0: need 3316.89 MB device"; exit 1; }
[ "$mode" = memory ] && { echo "[ERROR] ggml_extend.hpp:2100 - failed to allocate the compute buffer" >&2; exit 1; }
cat "$here/recorded.log"
[ -n "$crisp" ] && { cp "$in" "$out"; exit; }
[ ${#view[@]} -gt 0 ] && { for k in "${!view[@]}"; do
  case "${said[$k]}" in *"plain body in picture 2"*) f="$here/look_body.png";; *"from behind"*) f="$here/look_back.png";; *"side in profile"*) f="$here/look_side.png";; *"from the front"*) f="$here/look_front.png";; *) f=${ref[$k]};; esac
  echo "$(basename "$f")" >> "$here/views"; cp "$f" "${view[$k]}"; done; exit; }
[ -n "$array" ] && { k=$(grep -c "M dgl" "$here/calls"); f="$here/drawn$k.npy"; [ -f "$f" ] || f="$here/drawn.npy"; cp "$f" "$array"; cp "$(ls "$keep"/*.png | tail -1)" "$here/last$k.png"; exit; }
i=0; for f in "$here"/frames/*.png; do i=$((i+1)); [ $i -gt $n ] && break; cp "$f" "$(printf "$out" $i)"; done
"#,
    )
    .unwrap();
    fs::set_permissions(&painter, { use std::os::unix::fs::PermissionsExt; fs::Permissions::from_mode(0o755) }).unwrap();
    for i in 0..33 {
        ball(80.0 + 14.0 * (i as f32 - 8.0).max(0.0), 0.14 * (i as f32 / 32.0 * 3.1416).sin()).save(words.join(format!("frames/{i:02}.png"))).unwrap();
    }
    ball(80.0, 0.0).save(dir.join("key1.png")).unwrap();
    ball(80.0 + 14.0 * 24.0, 0.0).save(dir.join("key2.png")).unwrap();
    // the model and its picture
    let mut m = subject();
    m.call("file.export", json!({"path": engine.join("model.glb")})).unwrap();
    let names: Vec<String> = m.doc.objects.keys().cloned().collect();
    let look = remake::look_of(&mut m, &names).unwrap();
    let shape = shape_of(&m.doc, &look);
    photo(&shape, 35.0).save(engine.join("cutout.png")).unwrap();
    let mut flat = photo(&shape, 35.0);
    flat.pixels_mut().filter(|p| p[3] == 0).for_each(|p| p.0 = [230, 230, 230, 255]);
    flat.save(dir.join("photo.png")).unwrap();
    setup::use_home(Some(dir.clone()));
    let mut s = Session::with(Doc::empty());
    s.doc.path = Some(dir.join("x.genga"));
    Fake { dir, s }
}
/// A red ball on a sky.
fn ball(x: f32, pale: f32) -> RgbaImage {
    RgbaImage::from_fn(832, 464, |u, v| {
        let c = if (u as f32 * 0.5 - x).hypot(v as f32 * 0.5 - 120.0) < 40.0 { [210.0, 60.0, 40.0] } else { [120.0 + v as f32 * 0.2, 150.0, 200.0 - v as f32 * 0.25] };
        let c = c.map(|c: f32| (128.0 + (c - 128.0) * (1.0 - pale) + pale * 12.0) as u8);
        image::Rgba([c[0], c[1], c[2], 255])
    })
}
/// A picture of a shape from an angle in degrees.
fn photo(shape: &Shape, azimuth: f32) -> RgbaImage {
    let b = Aabb::from_points(&shape.pos);
    let mut e = Eye { azimuth: azimuth.to_radians(), elevation: 0.2, roll: 0.0, fov: 0.5, center: b.center(), radius: b.size().length() * 0.5, scale: 1.0, shift: Vec2::splat(0.5) };
    e.scale = 0.4 / (e.fov * 0.5).tan();
    let n = 640;
    let pts: Vec<Vec3> = shape.pos.iter().map(|p| e.project(*p)).collect();
    let (id, _) = likeness::draw(&pts, &shape.tri, n);
    RgbaImage::from_fn(n as u32, n as u32, |x, y| match id[y as usize * n + x as usize] {
        u32::MAX => image::Rgba([0; 4]),
        t => { let [r, g, b] = color::linear_to_srgb8(shape.color[t as usize].to_array()); image::Rgba([r, g, b, 255]) }
    })
}
fn error(f: &mut Fake) -> String {
    let before = f.s.doc.clone();
    let e = f.s.call("gen.model", json!({"image": "photo.png", "sheet": false})).map(|r| panic!("{}", r.result)).unwrap_err().to_string();
    assert_eq!(before.objects.len(), f.s.doc.objects.len());
    // nothing is left lying around
    assert_eq!(fs::read_dir(f.dir.join("jobs")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).count(), 0);
    e
}

#[test]
fn a_picture_becomes_an_object() {
    let mut f = fake("fine");
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(f32, String)>::new()));
    let t = told.clone();
    f.s.on_progress = Some(Box::new(move |k, w| { t.lock().unwrap().push((k, w.into())); true }));
    let r = f.s.call("gen.model", json!({"image": "photo.png", "name": "Figure", "height": 1.8, "faces": 3000, "texture": 512, "seed": 7, "location": [2, 1, 0], "sheet": false})).unwrap();
    let (v, w) = (r.result, r.warnings);
    println!("{v}\n{w:?}");
    let calls = fs::read_to_string(f.dir.join("engine/calls")).unwrap();
    assert!(calls.lines().count() == 2 && calls.contains("--bg-only") && calls.contains("--seed 7") && calls.contains("--res 512"), "{calls}");
    let b = f.s.bounds("Figure").unwrap();
    assert!((b.size().z - 1.8).abs() < 1e-3 && b.min.z.abs() < 1e-3 && (b.center().x - 2.0).abs() < 1e-3 && (b.center().y - 1.0).abs() < 1e-3, "{b:?}");
    let m = f.s.doc.mesh_of("Figure").unwrap();
    m.validate().unwrap();
    assert!((1500..5000).contains(&m.face_count()) && repair::flaws(m).0 == 0);
    assert!(v["likeness"]["silhouette_overlap"].as_f64().unwrap() > 0.93 && (v["likeness"]["camera"]["azimuth"].as_f64().unwrap() - 35.0).abs() < 6.0, "{v}");
    // the nose is in front and yellow: read it from the packed texture
    let look = remake::look_of(&mut f.s, &["Figure".into()]).unwrap();
    let shape = shape_of(&f.s.doc, &look);
    let front = shape.tri.iter().zip(&shape.color).min_by(|a, b| { let y = |t: &[u32; 3]| shape.pos[t[0] as usize].y; y(a.0).total_cmp(&y(b.0)) }).unwrap();
    assert!(front.1.x > 0.4 && front.1.y > 0.35 && front.1.z < 0.2, "{}", front.1);
    assert!(f.s.doc.images.values().all(|i| !i.packed.is_empty()) && f.s.doc.materials.len() == 1);
    let told = told.lock().unwrap();
    assert!(told.windows(2).all(|w| w[1].0 >= w[0].0 - 1e-4) && told.iter().any(|t| t.1.contains("left")) && told.iter().any(|t| t.1.contains("Baking")), "{told:?}");
    assert!(w.iter().any(|w| w.contains("images")), "{w:?}");
    // the raw model again, as a cartoon, without the generator
    f.s.on_progress = None;
    let r = f.s.call("gen.model", json!({"image": "photo.png", "raw": v["raw"], "style": "toon", "texture": 256, "faces": 800, "keep_raw": true, "sheet": false})).unwrap().result;
    assert_eq!(fs::read_to_string(f.dir.join("engine/calls")).unwrap().lines().count(), 3);
    let mat = f.s.doc.materials[r["material"].as_str().unwrap()].node_tree.surface().unwrap().1.kind.clone();
    assert_eq!(mat, "GengaToon");
    assert!(f.s.doc.objects.values().any(|o| o.hide_render));
}
#[test]
fn failures_are_explained() {
    for (mode, words) in [("crash", "stopped by the system"), ("memory", "ran out of memory"), ("disk", "disk is full"), ("silent", "without a result"), ("full card", "0.9 GB of 8.0 GB are free"), ("full memory", "too little main memory"), ("killed", "ran out of memory (RAM)")] {
        let mut f = fake(mode);
        let e = error(&mut f);
        assert!(e.contains(words), "{mode}: {e}");
    }
    let mut f = fake("fine");
    fs::remove_file(f.dir.join("models/dinov3.gguf")).unwrap();
    let e = error(&mut f);
    assert!(e.contains("gen.setup") && e.contains("324 MB"), "{e}");
    let r = f.s.call("gen.setup", json!({})).unwrap().result;
    assert!(r["ready"] == false && r["download"] == "324 MB" && r["files"].as_array().unwrap().iter().any(|f| f["licence"].as_str().unwrap().contains("dinov3-license")), "{r}");
    assert_eq!(f.s.call("gen.status", json!({})).unwrap().result["graphics_card"]["free_mb"], 6800);
    let e = f.s.call("gen.model", json!({"image": "nothing.png"})).unwrap_err().to_string();
    assert!(e.contains("gen.image"), "{e}");
}
#[test]
fn cancel_ends_the_generator() {
    let mut f = fake("slow");
    f.s.on_progress = Some(Box::new(|_, w| !w.contains("step")));
    let t = std::time::Instant::now();
    let e = error(&mut f);
    assert!(e.contains("cancelled") && t.elapsed().as_secs() < 20, "{e}");
    let pid = fs::read_to_string(f.dir.join("engine/pid")).unwrap();
    let state = fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
    assert!(state.is_empty() || state.contains(") Z"), "still running: {state}");
}
#[test]
fn the_best_variant_wins() {
    let mut f = fake("fine");
    let r = f.s.call("gen.variants", json!({"image": "photo.png", "count": 2, "faces": 500})).unwrap().result;
    assert_eq!(r["ranking"].as_array().unwrap().len(), 2);
    assert!(Path::new(r["picture"].as_str().unwrap()).is_file());
}
#[test]
fn textures_come_from_pictures() {
    let mut f = fake("fine");
    // a grey figure of the same shape, turned to the left, gets the colours
    let mut m = subject();
    m.call("object.join", json!({"objects": ["Body", "Nose", "Back"], "into": "Body"})).unwrap();
    let mut mesh = (**m.doc.mesh_of("Body").unwrap()).clone();
    (mesh.materials, mesh.face_material) = Default::default();
    let data = f.s.doc.add_mesh("Grey", mesh);
    let mut o = Object::new(ObjectData::Mesh(data));
    o.rotation_euler.z = std::f32::consts::FRAC_PI_2;
    f.s.doc.add_object("Grey", o);
    let r = f.s.call("gen.texture", json!({"object": "Grey", "image": {"path": "photo.png", "angle": 35}, "texture": 512})).unwrap();
    println!("{} {:?}", r.result, r.warnings);
    let look = remake::look_of(&mut f.s, &["Grey".into()]).unwrap();
    let shape = shape_of(&f.s.doc, &look);
    // the nose looks along +X now
    let nose = shape.tri.iter().zip(&shape.color).max_by(|a, b| { let x = |t: &[u32; 3]| shape.pos[t[0] as usize].x; x(a.0).total_cmp(&x(b.0)) }).unwrap();
    assert!(nose.1.x > 0.4 && nose.1.y > 0.35 && nose.1.z < 0.25, "{}", nose.1);
    // a picture of the back paints the back
    let mut p = shape.clone();
    p.color.iter_mut().for_each(|c| *c = vec3(0.05, 0.5, 0.1));
    photo(&p, 270.0).save(f.dir.join("back.png")).unwrap();
    let r = f.s.call("gen.refine", json!({"object": "Grey", "images": [{"path": "back.png", "angle": "back"}], "texture": 512})).unwrap().result;
    assert!(r["from_picture"].as_f64().unwrap() >= 0.0, "{r}");
}
/// A car is alike left and right, so its picture tells which end is the front and shows the other side mirrored;
/// a house whose front would be behind is turned to the side that is seen best.
#[test]
fn the_picture_shows_the_front() {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "cube", "name": "Car", "size": [4, 1.8, 0.8], "location": [0, 0, 0.6] })).unwrap();
    s.call("object.add", json!({ "type": "cube", "name": "Cab", "size": [1.6, 1.6, 0.8], "location": [-0.8, 0, 1.3] })).unwrap();
    s.call("object.join", json!({ "objects": ["Car", "Cab"] })).unwrap();
    let shape = object_shape(&mut s, "Car").unwrap();
    let eye = |a: f32| Eye { azimuth: a.to_radians(), elevation: 0.2, roll: 0.1, fov: 0.5, center: vec3(0.0, 0.1, 0.8), radius: 2.5, scale: 1.4, shift: vec2(0.45, 0.5) };
    for (at, vehicle, want) in [(59.0, true, -31.0), (140.0, true, 50.0), (236.0, true, -34.0), (236.0, false, -34.0), (59.0, false, 59.0), (279.0, false, -81.0), (150.0, false, -30.0)] {
        let a = ahead(&shape, &eye(at), vehicle).unwrap();
        assert!((a - want).abs() < 0.1, "{at} {vehicle}: {a}");
    }
}
#[test]
fn things_stand_where_the_picture_shows_them() {
    let mut f = fake("fine");
    // two copies beside each other, the right one half as large and as far down
    let one = image::open(f.dir.join("engine/cutout.png")).unwrap().to_rgba8();
    let mut both = RgbaImage::new(1400, 900);
    image::imageops::overlay(&mut both, &one, 50, 100);
    image::imageops::overlay(&mut both, &image::imageops::resize(&one, 320, 320, image::imageops::FilterType::Triangle), 900, 420);
    both.save(f.dir.join("two.png")).unwrap();
    let r = f.s.call("gen.scene", json!({"image": "two.png", "names": ["Big", "Small"], "height": 2})).unwrap().result;
    println!("{r}");
    let (a, b) = (f.s.bounds("Big").unwrap(), f.s.bounds("Small").unwrap());
    assert!((a.size().z - 2.0).abs() < 0.01 && a.center().x < b.center().x && b.size().z < a.size().z && a.min.z.abs() < 1e-3 && b.min.z.abs() < 1e-3, "{a:?} {b:?}");
    let e = f.s.call("gen.scene", json!({"image": "two.png", "regions": [[0.5, 0.5, 0.2, 0.9]]})).unwrap_err().to_string();
    assert!(e.contains("left, top"), "{e}");
}

/// No job folder and no process is left.
fn clean_afterwards(f: &Fake) {
    assert_eq!(fs::read_dir(f.dir.join("jobs")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).count(), 0);
    if let Ok(pid) = fs::read_to_string(f.dir.join("words/pid")) {
        let state = fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
        assert!(state.is_empty() || state.contains(") Z"), "still running: {state}");
    }
}
#[test]
fn keys_become_movement() {
    let mut f = fake("fine");
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(f32, String)>::new()));
    let t = told.clone();
    f.s.on_progress = Some(Box::new(move |k, w| { t.lock().unwrap().push((k, w.into())); true }));
    let r = f.s.call("gen.motion", json!({"from": "key1.png", "to": "key2.png", "prompt": "a red ball <lora:x:1> rolls to the right. The camera does not move.", "path": "roll_####.png", "seed": 5})).unwrap();
    println!("{} {:?}", r.result, r.warnings);
    let v = r.result;
    assert!(v["drawings"] == 33 && (8..=10).contains(&v["still_start"].as_u64().unwrap()) && v["size"] == json!([832, 464]) && r.warnings.iter().any(|w| w.contains("trim_start")), "{v}");
    assert!(Path::new(v["picture"].as_str().unwrap()).is_file() && f.dir.join("roll_0033.png").is_file());
    // the middle is as colourful as the ends
    let spread = |n: &str| genga_gen::motion::Tone::of(&image::open(f.dir.join(n)).unwrap().to_rgb8()).spread()[2];
    assert!((spread("roll_0017.png") / spread("roll_0001.png") - 1.0).abs() < 0.06);
    let calls = fs::read_to_string(f.dir.join("words/calls")).unwrap();
    assert!(calls.contains("--steps 2 --high-noise-steps 2") && calls.contains("--video-frames 33") && calls.contains("--end-img") && calls.contains("ball  lora:x:1  rolls") && calls.contains("--max-vram 6.0"), "{calls}");
    let told = told.lock().unwrap().clone();
    assert!(told.windows(2).all(|w| w[1].0 >= w[0].0 - 1e-4) && told.iter().any(|t| t.1.contains("left")), "{told:?}");
    clean_afterwards(&f);
    f.s.on_progress = None;
    // one key, shorter, without the still start, as a clip
    let r = f.s.call("gen.motion", json!({"from": "key1.png", "prompt": "the ball rolls", "seconds": 1, "trim_start": true, "path": "roll.gif", "width": 416})).unwrap().result;
    assert!(r["drawings"].as_u64().unwrap() < 11 && r["size"] == json!([416, 232]) && f.dir.join("roll.gif").is_file(), "{r}");
    assert!(!fs::read_to_string(f.dir.join("words/calls")).unwrap().lines().last().unwrap().contains("--end-img"));
}
#[test]
fn movement_says_no_first() {
    let mut f = fake("fine");
    let ok = json!({"from": "key1.png", "prompt": "the ball rolls", "path": "a.gif"});
    let no = |f: &mut Fake, change: Value, words: &str| {
        let mut p = ok.clone();
        change.as_object().unwrap().iter().for_each(|(k, v)| p[k] = v.clone());
        let e = f.s.call("gen.motion", p).map(|r| panic!("{}", r.result)).unwrap_err().to_string();
        assert!(e.contains(words), "{change}: {e}");
    };
    no(&mut f, json!({"seconds": 3}), "another key picture in the middle");
    no(&mut f, json!({"to": "photo.png"}), "same shape");
    no(&mut f, json!({"prompt": " "}), "empty");
    no(&mut f, json!({"from": "nowhere.png"}), "nowhere.png");
    no(&mut f, json!({"path": "a.png"}), "a_####.png");
    no(&mut f, json!({"path": "a.wav"}), "no sound");
    assert!(!f.dir.join("words/calls").exists(), "the model was started");
    // nearly the same keys
    ball(81.0, 0.0).save(f.dir.join("same.png")).unwrap();
    let w = f.s.call("gen.motion", json!({"from": "key1.png", "to": "same.png", "prompt": "the ball waits", "seconds": 0.5, "path": "b.gif"})).unwrap().warnings;
    assert!(w.iter().any(|w| w.contains("nearly the same")) && w.iter().any(|w| w.contains("nothing moves")), "{w:?}");
    for (mode, words) in [("full card", "fewer \"seconds\""), ("full memory", "too little main memory"), ("memory", "ran out of memory")] {
        let mut f = fake(mode);
        no(&mut f, json!({}), words);
        clean_afterwards(&f);
        assert!(!f.dir.join("a.gif").exists());
    }
    let mut f = fake("fine");
    fs::remove_file(f.dir.join("models/loras/lora_i2v4_low.safetensors")).unwrap();
    no(&mut f, json!({}), "gen.setup {\"for\": \"motion\"}");
    let r = f.s.call("gen.setup", json!({"for": "motion"})).unwrap().result;
    // six weights and the program, and OpenMP where the system lacks it
    assert!((7..=8).contains(&r["files"].as_array().unwrap().len()) && r["download"] == "1.2 GB", "{r}");
    assert!(f.s.call("gen.status", json!({})).unwrap().result["pictures_to_movement"].as_str().unwrap().contains("1.2 GB"));
}
#[test]
fn cancelled_movement_leaves_nothing() {
    let mut f = fake("slow");
    f.s.on_progress = Some(Box::new(|k, _| k < 0.3));
    let t = std::time::Instant::now();
    let e = f.s.call("gen.motion", json!({"from": "key1.png", "prompt": "the ball rolls", "path": "a.mp4"})).unwrap_err().to_string();
    assert!(e.contains("cancelled") && t.elapsed().as_secs() < 20 && !f.dir.join("a.mp4").exists(), "{e}");
    clean_afterwards(&f);
}
#[test]
fn pictures_are_painted_over() {
    let mut f = fake("fine");
    let mut mask = image::GrayImage::new(416, 232);
    for (x, _, p) in mask.enumerate_pixels_mut() {
        p[0] = if x < 208 { 255 } else { 0 };
    }
    mask.save(f.dir.join("mask.png")).unwrap();
    let v = f.s.call("gen.repaint", json!({"image": "key2.png", "prompt": "a drawn ball", "mask": "mask.png", "tries": 2, "seed": 4, "path": "painted.png", "compare": true})).unwrap().result;
    println!("{v}");
    assert_eq!(v["pictures"].as_array().unwrap().len(), 2);
    let (a, b) = (image::open(f.dir.join("painted-4.png")).unwrap().to_rgba8(), image::open(f.dir.join("key2.png")).unwrap().to_rgba8());
    // the ball of the painter on the left, the old picture untouched on the right
    assert!(a.get_pixel(160, 240)[0] > 190 && a.enumerate_pixels().filter(|p| p.0 > 430).all(|(x, y, p)| p == b.get_pixel(x, y)));
    let calls = fs::read_to_string(f.dir.join("words/calls")).unwrap();
    assert!(calls.contains("--mask") && calls.contains("--strength 0.6") && calls.contains("-W 832 -H 464") && calls.contains("-b 2") && calls.contains("--mmap"), "{calls}");
    clean_afterwards(&f);
    // from the camera, only one object
    let cube = f.s.call("object.add", json!({"type": "cube", "name": "Cube", "size": 1, "color": "#c33"})).unwrap();
    assert!(cube.warnings.len() < 9);
    f.s.call("camera.add", json!({"name": "Cam", "location": [0, -6, 0]})).unwrap();
    f.s.call("camera.active", json!({"camera": "Cam"})).unwrap();
    let doc = f.s.doc.objects.clone();
    let v = f.s.call("gen.repaint", json!({"prompt": "a red box", "mask": {"objects": "Cube", "grow": 4}, "width": 320, "height": 180})).unwrap().result;
    assert!(v["size"] == json!([320, 180]) && doc.len() == f.s.doc.objects.len() && !f.s.doc.object("Cube").unwrap().hide_render, "{v}");
    for (p, words) in [(json!({"prompt": "", "image": "key1.png"}), "empty"), (json!({"prompt": "x", "image": "key1.png", "strength": 2}), "0.65"), (json!({"prompt": "x", "image": "key1.png", "tries": 9}), "1 to 4")] {
        let e = f.s.call("gen.repaint", p).unwrap_err().to_string();
        assert!(e.contains(words), "{e}");
    }
    let mut black = mask.clone();
    black.fill(0);
    black.save(f.dir.join("black.png")).unwrap();
    let e = f.s.call("gen.repaint", json!({"prompt": "x", "image": "key1.png", "mask": "black.png"})).unwrap_err().to_string();
    assert!(e.contains("white is where"), "{e}");
}
/// The computer runs out of memory while the painter works, or it ends without a word.
#[test]
fn a_painter_that_dies_gets_a_second_try() {
    use genga_gen::follow::{self, Piece};
    let mut f = fake("dies once");
    let calls = |f: &Fake, w: &str| fs::read_to_string(f.dir.join("words/calls")).unwrap_or_default().matches(w).count();
    let mode = |f: &Fake, m: &str| fs::write(f.dir.join("engine/mode"), m).unwrap();
    let paint = json!({"prompt": "a red box", "image": "key1.png"});
    f.s.call("gen.repaint", paint.clone()).unwrap();
    assert_eq!(calls(&f, "--strength"), 2);
    // a film in two parts; the painter dies in the second
    let guide = f.dir.join("guide");
    let truth = follow::made_up(&guide, 33, false);
    let shot = follow::Shot::open(&guide, None).unwrap();
    for (n, a, b) in [(1, 1, 13), (9, 13, 23), (10, 23, 33)] {
        follow::made_up_answer(&Piece::plan(&shot, &(a..=b).step_by(2).collect::<Vec<_>>(), 4, (832, 464), 9600.0).unwrap(), truth, &f.dir.join(format!("words/drawn{n}.npy")));
    }
    for k in [1, 13] {
        truth(k, (416, 232)).save(f.dir.join(format!("painted{k}.png"))).unwrap();
    }
    let mut film = json!({"guide": "guide", "keys": {"1": "painted1.png", "13": "painted13.png"}, "prompt": "a red block slides", "width": 832, "crisp": false, "keep_keys": true, "parts": 1, "path": "film/p_####.png"});
    f.s.call("gen.motion", film.clone()).unwrap();
    mode(&f, "dies");
    film.as_object_mut().unwrap().remove("parts");
    let e = f.s.call("gen.motion", film.clone()).unwrap_err().to_string();
    assert!(calls(&f, "-M dgl") == 3 && ["ended without a result", "second try", "6.6 GB of 8.0 GB on the card and 11.4 GB of main memory", "are kept"].iter().all(|w| e.contains(w)), "{e}");
    mode(&f, "killed");
    let e = f.s.call("gen.motion", film.clone()).unwrap_err().to_string();
    assert!(calls(&f, "-M dgl") == 5 && ["(RAM)", "2.6 GB for itself, 11.4 GB are free", "second try", "are kept"].iter().all(|w| e.contains(w)), "{e}");
    mode(&f, "tight");
    let e = f.s.call("gen.motion", film.clone()).unwrap_err().to_string();
    assert!(calls(&f, "-M dgl") == 7 && ["card ran out of memory", "firefox 812 MB", "second try", "are kept"].iter().all(|w| e.contains(w)), "{e}");
    // the card fills up between both tries
    mode(&f, "dies");
    fs::write(f.dir.join("words/later"), "5000").unwrap();
    let e = f.s.call("gen.motion", film.clone()).unwrap_err().to_string();
    assert!(calls(&f, "-M dgl") == 8 && ["1.4 GB are missing", "4.9 GB of 8.0 GB", "firefox 812 MB", "are kept"].iter().all(|w| e.contains(w)), "{e}");
    // the other program ends while it waits, and the film goes on where it was
    mode(&f, "fine");
    fs::write(f.dir.join("engine/patience"), "60000").unwrap();
    let free = f.dir.join("engine/free");
    let other = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1500)); fs::write(free, "6800").unwrap() });
    let v = f.s.call("gen.motion", film).unwrap().result;
    other.join().unwrap();
    assert!(calls(&f, "-M dgl") == 10 && v["parts"][0]["kept"] == true && v["pictures"] == 33, "{v}");
}
#[test]
fn a_shot_becomes_drawn_film() {
    use genga_gen::follow::{self, Piece};
    let mut f = fake("fine");
    let guide = f.dir.join("guide");
    let truth = follow::made_up(&guide, 33, false);
    let full = (832, 464);
    for k in [1, 13, 33] {
        truth(k, (416, 232)).save(f.dir.join(format!("painted{k}.png"))).unwrap();
    }
    let shot = follow::Shot::open(&guide, None).unwrap();
    // what the model will be asked for, answered perfectly
    let piece = Piece::plan(&shot, &(1..=13).step_by(2).collect::<Vec<_>>(), 4, full, 9600.0).unwrap();
    follow::made_up_answer(&piece, truth, &f.dir.join("words/drawn.npy"));
    let ask = json!({"guide": "guide", "keys": {"starts": "painted1.png", "13": "painted13.png", "ends": "painted33.png"}, "prompt": "a red block slides over <stripes>", "last": 14, "width": 832, "seed": 5, "keep_keys": true, "path": "film/p_####.png"});
    let r = f.s.call("gen.motion", ask.clone()).unwrap();
    let v = r.result;
    println!("{v} {:?}", r.warnings);
    assert!(v["pictures"] == 14 && v["drawings"] == 7 && v["hold"] == 2.0 && v["repeat"] == 4 && v["size"] == json!([832, 464]) && v["parts"][0]["window"] == json!([piece.size.0, piece.size.1]) && v["soft"] == json!([]), "{v}");
    assert!(r.warnings.iter().any(|w| w.contains("\"place\"")) && Path::new(v["picture"].as_str().unwrap()).is_file());
    for k in [1, 8, 14] {
        let i = image::open(f.dir.join(format!("film/p_{k:04}.png"))).unwrap().to_rgb8();
        let t = truth(k, full);
        let off = i.as_raw().iter().zip(t.as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / i.as_raw().len() as f32;
        assert!(off < 1.5, "picture {k}: {off}");
    }
    // the place out of two paintings instead of the render: the same film, and nothing to say about it
    for (k, n) in [(1, "a.png"), (33, "b.png")] {
        fs::copy(guide.join(format!("place/{k:04}.png")), f.dir.join(n)).unwrap();
    }
    let mut painted = ask.clone();
    painted["place"] = json!({"starts": "a.png", "ends": "b.png"});
    painted["path"] = json!("other/p_####.png");
    let r = f.s.call("gen.motion", painted).unwrap();
    assert!(!r.warnings.iter().any(|w| w.contains("\"place\"")), "{:?}", r.warnings);
    let two = ["film", "other"].map(|d| image::open(f.dir.join(d).join("p_0008.png")).unwrap().to_rgb8());
    let off = two[0].as_raw().iter().zip(two[1].as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / two[0].as_raw().len() as f32;
    assert!(off < 1.0, "{off}");
    // the whole shot: the part that is done is kept, the last one goes on from the drawing before it
    for (k, a) in [(3, 13), (4, 23)] {
        follow::made_up_answer(&Piece::plan(&shot, &(a..=a + 10).step_by(2).collect::<Vec<_>>(), 4, full, 9600.0).unwrap(), truth, &f.dir.join(format!("words/drawn{k}.npy")));
    }
    let mut whole = ask.clone();
    whole.as_object_mut().unwrap().remove("last");
    whole["path"] = json!("whole/p_####.png");
    // one part, then the rest
    whole["parts"] = json!(1);
    let v = f.s.call("gen.motion", whole.clone()).unwrap().result;
    assert!(v["parts_left"] == 1 && v["parts"].as_array().unwrap().len() == 2 && v["pictures"] == 23 && v["next"].as_str().unwrap().contains("the same call"), "{v}");
    whole.as_object_mut().unwrap().remove("parts");
    let r = f.s.call("gen.motion", whole.clone()).unwrap();
    let (v, runs) = (r.result, |f: &Fake| fs::read_to_string(f.dir.join("words/calls")).unwrap().matches("-M dgl").count());
    let parts: Vec<_> = v["parts"].as_array().unwrap().iter().map(|p| (p["first"].as_u64().unwrap(), p["starts_from"].as_str().unwrap().to_string(), p["kept"] == true)).collect();
    assert_eq!(parts, [(1, "painted key".into(), true), (13, "painted key".into(), true), (23, "drawing before".into(), false)]);
    assert!(v["pictures"] == 33 && v["drawings"] == 17 && runs(&f) == 4, "{v}");
    for k in [12, 20, 30, 33] {
        let (i, t) = (image::open(f.dir.join(format!("whole/p_{k:04}.png"))).unwrap().to_rgb8(), truth(k, full));
        let off = i.as_raw().iter().zip(t.as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / i.as_raw().len() as f32;
        assert!(off < 1.5, "picture {k}: {off}");
    }
    // once more: nothing is drawn, not even the lines
    let crisp = |f: &Fake| fs::read_to_string(f.dir.join("words/calls")).unwrap().matches("-M upscale").count();
    let before = crisp(&f);
    f.s.call("gen.motion", whole.clone()).unwrap();
    assert!(runs(&f) == 4 && crisp(&f) == before && before >= 17, "{before}");
    // two drawings again between their neighbours, one of them asked for by a picture that it is held in
    let green = move |k: usize, size: (u32, u32)| { let mut i = truth(k, size); i.pixels_mut().filter(|p| p[0] > 200).for_each(|p| p.0 = [40, 200, 90]); i };
    follow::made_up_answer(&Piece::plan(&shot, &[13, 15, 17, 19], 4, full, 9600.0).unwrap(), green, &f.dir.join("words/drawn5.npy"));
    whole["redo"] = json!([15, 18]);
    let v = f.s.call("gen.motion", whole.clone()).unwrap().result;
    let last = v["parts"].as_array().unwrap().last().unwrap().clone();
    assert!(runs(&f) == 5 && last["again"] == json!([15, 17]) && last["seed"] == 6 && v["drawings"] == 17 && v["pictures"] == 33, "{v}");
    let is_green = |k: u32| { let i = image::open(f.dir.join(format!("whole/p_{k:04}.png"))).unwrap().to_rgb8(); i.pixels().filter(|p| p[1] > 190 && p[0] < 60 && p[2] < 110).count() > 500 };
    assert_eq!([14, 15, 16, 17, 18, 19].map(is_green), [false, true, true, true, true, false]);
    // the seed as a number for each: the same call draws nothing new, another seed does
    whole["redo"] = json!({"15": 6, "17": 6});
    f.s.call("gen.motion", whole.clone()).unwrap();
    assert_eq!(runs(&f), 5);
    whole["redo"] = json!({"15": 9});
    whole["parts"] = json!(1);
    follow::made_up_answer(&Piece::plan(&shot, &[13, 15, 17], 4, full, 9600.0).unwrap(), truth, &f.dir.join("words/drawn6.npy"));
    f.s.call("gen.motion", whole.clone()).unwrap();
    assert!(runs(&f) == 6 && !fs::read_to_string(f.dir.join("words/calls")).unwrap().contains("seed=10"));
    // a key can be drawn again too; one that shows something else than its neighbours is named
    whole.as_object_mut().unwrap().remove("parts");
    follow::made_up_answer(&Piece::plan(&shot, &[11, 13, 15], 4, full, 9600.0).unwrap(), truth, &f.dir.join("words/drawn7.npy"));
    whole["redo"] = json!([13]);
    let r = f.s.call("gen.motion", whole.clone()).unwrap();
    assert!(runs(&f) == 7 && r.result["parts"].as_array().unwrap().last().unwrap()["again"] == json!([13]) && r.result["jumps"] == json!([]), "{}", r.result);
    green(33, (416, 232)).save(f.dir.join("painted33.png")).unwrap();
    whole.as_object_mut().unwrap().remove("redo");
    fs::copy(f.dir.join("words/drawn4.npy"), f.dir.join("words/drawn8.npy")).unwrap();
    let last = Piece::plan(&shot, &(23..=33).step_by(2).collect::<Vec<_>>(), 4, full, 9600.0).unwrap();
    follow::made_up_answer(&last, move |k: usize, s: (u32, u32)| if k == 33 { green(k, s) } else { truth(k, s) }, &f.dir.join("words/drawn8.npy"));
    let r = f.s.call("gen.motion", whole.clone()).unwrap();
    assert!(r.result["jumps"] == json!([33]) && r.result["redo"] == json!([33]) && r.warnings.iter().any(|w| w.contains("\"redo\": [33]")), "{} {:?}", r.result, r.warnings);
    // the normal way: the paintings are not shown, one run draws all of them between their neighbours
    let n = runs(&f);
    let all = [1, 3, 11, 13, 15, 31, 33];
    follow::made_up_answer(&Piece::plan(&shot, &all, 4, full, 9600.0).unwrap(), truth, &f.dir.join(format!("words/drawn{}.npy", n + 1)));
    whole.as_object_mut().unwrap().remove("keep_keys");
    let r = f.s.call("gen.motion", whole.clone()).unwrap();
    let last = r.result["parts"].as_array().unwrap().last().unwrap().clone();
    assert!(runs(&f) == n + 1 && last["again"] == json!([1, 13, 33]) && last["seed"] == 5 && r.result["jumps"] == json!([]), "{}", r.result);
    assert!(!is_green(33) && image::open(f.dir.join("painted33.png")).unwrap().to_rgb8().pixels().any(|p| p[1] > 190 && p[0] < 60));
    // one drawing beside such a key again
    follow::made_up_answer(&Piece::plan(&shot, &[29, 31, 33], 4, full, 9600.0).unwrap(), green, &f.dir.join(format!("words/drawn{}.npy", n + 2)));
    whole["redo"] = json!([31]);
    f.s.call("gen.motion", whole.clone()).unwrap();
    assert!(runs(&f) == n + 2 && is_green(31) && !is_green(33));
    let end = image::open(f.dir.join(format!("words/last{}.png", n + 2))).unwrap().to_rgb8();
    assert!(!end.pixels().any(|p| p[1] > 190 && p[0] < 60 && p[2] < 110), "it was drawn towards the painting that is not shown");
    // the drawings after a key follow what was wrong in its painting: they are named, the key is cured already
    green(13, (416, 232)).save(f.dir.join("painted13.png")).unwrap();
    let from = move |last: usize| move |k: usize, s: (u32, u32)| if (13..last).contains(&k) { green(k, s) } else { truth(k, s) };
    for (i, (a, b)) in [(1, 13), (13, 23), (23, 33)].into_iter().enumerate() {
        follow::made_up_answer(&Piece::plan(&shot, &(a..=b).step_by(2).collect::<Vec<_>>(), 4, full, 9600.0).unwrap(), from(23), &f.dir.join(format!("words/drawn{}.npy", n + 3 + i)));
    }
    follow::made_up_answer(&Piece::plan(&shot, &all, 4, full, 9600.0).unwrap(), truth, &f.dir.join(format!("words/drawn{}.npy", n + 6)));
    whole.as_object_mut().unwrap().remove("redo");
    let v = f.s.call("gen.motion", whole.clone()).unwrap().result;
    assert!(runs(&f) == n + 6 && v["jumps"] == json!([13]) && v["redo"] == json!((15..33).step_by(2).collect::<Vec<_>>()), "{} {v}", runs(&f) - n);
    for (redo, words) in [(json!([50]), "no drawing 50"), (json!({"x": 3}), "numbers of drawings")] {
        whole["redo"] = redo;
        let e = f.s.call("gen.motion", whole.clone()).unwrap_err().to_string();
        assert!(e.contains(words), "{words}: {e}");
    }
    let calls = fs::read_to_string(f.dir.join("words/calls")).unwrap();
    assert!(calls.contains("-M dgl --script") && calls.contains("frames=25") && calls.contains("seed=5") && calls.contains("slides over  stripes ") && calls.contains(&format!("width={}", piece.size.0)), "{calls}");
    clean_afterwards(&f);
    // it says what is wrong before anything runs
    let with = |k: &str, v: Value| { let mut a = ask.clone(); a[k] = v; a };
    for (p, words) in [
        (with("from", json!("painted1.png")), "\"from\" cannot be used"),
        (with("keys", json!({})), "starts (picture 1), ends (picture 33)"),
        (with("keys", json!({"begin": "painted1.png"})), "begin"),
        (with("keys", json!({"1": "painted1.png", "starts": "painted1.png"})), "painted twice"),
        (with("keys", json!({"40": "painted1.png"})), "1 to 33"),
        (with("last", json!(50)), "1 to 33"),
        (with("parts", json!(0)), "at least 1"),
        (with("repeat", json!(3)), "four times as quick"),
        (with("guide", json!("words")), "film.guides"),
        (with("place", json!("painted1.png")), "which picture"),
        (with("place", json!({"1": "painted1.png"})), "too and add it"),
        (with("place", json!({"50": "painted1.png"})), "1 to 33"),
        (with("keys", json!({"1": "key1.png", "13": "photo.png"})), "without cropping"),
        (json!({"prompt": "x"}), "film.guides"),
        (json!({"prompt": "x", "from": "key1.png", "hold": 2}), "belong to \"guide\""),
        (json!({"prompt": "x", "from": "key1.png", "redo": [3]}), "belong to \"guide\""),
    ] {
        let e = f.s.call("gen.motion", p).unwrap_err().to_string();
        assert!(e.contains(words), "{words}: {e}");
    }
    // stopped in the middle, or no memory: nothing stays
    let mut ask = ask;
    ask["seed"] = json!(6);
    fs::remove_dir_all(f.dir.join("film")).unwrap();
    fs::write(f.dir.join("engine/mode"), "memory").unwrap();
    let e = f.s.call("gen.motion", ask.clone()).unwrap_err().to_string();
    assert!(e.contains("memory") && e.contains("are kept"), "{e}");
    fs::write(f.dir.join("engine/mode"), "slow").unwrap();
    f.s.on_progress = Some(Box::new(|k, _| k < 0.3));
    let t = std::time::Instant::now();
    let e = f.s.call("gen.motion", ask).unwrap_err().to_string();
    assert!(e.contains("cancelled") && t.elapsed().as_secs() < 20 && !f.dir.join("film/p_0001.png").exists(), "{e}");
    clean_afterwards(&f);
}
/// For looking at the steps of the cleaning on a raw model: GENGA_RAW=file.glb GENGA_SHOTS=folder.
#[test]
#[ignore]
fn steps_of_cleaning() {
    let (Ok(file), Ok(to)) = (std::env::var("GENGA_RAW"), std::env::var("GENGA_SHOTS")) else { return };
    let raw = read_raw(Path::new(&file)).unwrap();
    let mut pics = vec![];
    let mut tell = |what: &str, m: &Mesh| {
        let t = genga_geo::topo::Topo::new(m);
        let (mut open, mut more) = (0, 0);
        t.edge_corners().iter().for_each(|c| { open += (c.len() == 1) as usize; more += (c.len() > 2) as usize; });
        let area: f32 = (0..m.face_count()).map(|f| m.face_normal_raw(f).length() * 0.5).sum();
        println!("{what}: {} points, {} faces, {open} open edges, {more} with more than two, area {area:.2}", m.vert_count(), m.face_count());
        for d in [vec3(0.5, 1.0, -0.4), vec3(-0.7, -1.0, -0.3)] {
            let p = preview::view(&[preview::Item { mesh: m, transform: Affine3A::IDENTITY, color: [0.72, 0.7, 0.66], edges: m.face_count() < 20000 }], d.normalize(), 520, 420);
            pics.push((what.to_string(), RgbaImage::from_fn(520, 420, |x, y| { let c = p.rgb[(y * 520 + x) as usize]; image::Rgba([c[0], c[1], c[2], 255]) })));
        }
    };
    let m = Mesh::from_polygons(raw.look.mesh.positions.to_vec(), &raw.look.mesh.indices, &[]).unwrap();
    tell("raw", &m);
    let m = genga_geo::remesh::outside(&m, m.bounds().size().max_element() / 240.0, 0.9).unwrap();
    tell("outside", &m);
    let (m, n) = repair::drop_hidden(&m);
    tell(&format!("{n} hidden"), &m);
    let m = clean(&raw, None).unwrap();
    tell("clean", &m);
    for faces in [8000, 3000] {
        let q = lay(&m, faces, None, true).unwrap();
        println!("misfit {:.3}", genga_geo::retopo::misfit(&q, &m));
        tell(&format!("laid {faces}"), &q);
    }
    let i = sheet(&pics, 4);
    i.save(Path::new(&to).join("steps.png")).unwrap();
}
/// For looking at the steps of the painting on a raw model: GENGA_RAW=file.glb (its cut-out picture is
/// next to it, `file_cutout.png`) GENGA_SHOTS=folder.
#[test]
#[ignore]
fn steps_of_painting() {
    let (Ok(file), Ok(to)) = (std::env::var("GENGA_RAW"), std::env::var("GENGA_SHOTS")) else { return };
    let raw = read_raw(Path::new(&file)).unwrap();
    let mut s = Session::with(Doc::empty());
    let from = inputs(&mut s, Some(&file.replace(".glb", "_cutout.png")), &[], 0.05).unwrap();
    let pic = &from[0].prepared.picture;
    let l = likeness::fit(&raw.shape, pic).unwrap();
    let old = clean(&raw, Some((&l.eye, pic))).unwrap();
    let new = lay(&old, 8000, remake::mirror_of(&old), true).unwrap();
    let data = s.doc.add_mesh("m", new);
    s.doc.add_object("m", Object::new(ObjectData::Mesh(data)));
    remake::unwrap(&mut s, "m").unwrap();
    let target = RenderMesh::from_mesh(s.doc.mesh_of("m").unwrap());
    let span = target.bounds.size().length();
    let b = remake::bake(&mut s, &raw.doc, &raw.look, &target, &BakeOptions { maps: Map::LOOK.to_vec(), size: 2048, reach: span * 0.03, far: span, rays: 8, during: (0.0, 1.0) }).unwrap();
    println!("missed {:.4}", b.missed);
    let mut t = b.maps.into_iter().find(|m| m.0 == Map::Color).unwrap().1;
    let layout = Layout::new(&target, 2048);
    let small = |i: &RgbaImage| image::imageops::thumbnail(i, 400, 400);
    let mut pics = vec![("picture".to_string(), small(pic))];
    let own = raw.doc.images.values().find(|i| !i.packed.is_empty()).map(|i| picture::decode(&i.packed).unwrap()).unwrap();
    for turn in [0.0, 0.9, -0.9] {
        pics.push((format!("raw {turn}"), paint::look(&own, &raw.look.mesh, &Eye { azimuth: l.eye.azimuth + turn, ..l.eye }, 400)));
    }
    let mut done = paint::Painted::default();
    for step in ["baked", "settled", "painted"] {
        match step {
            "settled" => { paint::settle(&mut t, &target, pic, &l.eye); }
            "painted" => paint::project(&mut t, &target, &layout, pic, &l.eye, 0.8, 8.0, &mut done),
            _ => {}
        }
        pics.push((step.into(), small(&t)));
        for turn in [0.0, 0.9, -0.9] {
            let eye = Eye { azimuth: l.eye.azimuth + turn, ..l.eye };
            pics.push((format!("{step} {turn}"), paint::look(&t, &target, &eye, 400)));
            pics.truncate(16);
        }
    }
    sheet(&pics, 4).save(Path::new(&to).join("paint.png")).unwrap();
}

/// Numbers and pictures of heads: GENGA_RAW = folders with the steps of assets, GENGA_SHOTS = where to.
#[test]
#[ignore]
fn heads_of_models() {
    let (Ok(dirs), Ok(to)) = (std::env::var("GENGA_RAW"), std::env::var("GENGA_SHOTS")) else { return };
    let mut pics = vec![];
    for dir in dirs.split(':') {
        let read = |f: &str| picture::read(&Path::new(dir).join(f)).ok();
        let tag = dir.trim_end_matches("/steps").rsplit('/').take(2).collect::<Vec<_>>().join(" ");
        let clock = std::time::Instant::now();
        if let (Some(front), Some(given)) = (read("front.png"), read("subject.png")) {
            let (made, like) = genga_gen::faces::face_of(&front, &given).unwrap();
            println!("{tag}: the given head is alike by {like:.3} ({:.1} s)", clock.elapsed().as_secs_f32());
            for (what, i) in [("given", Some(&given)), ("front", Some(&front)), ("with the face", made.as_ref())] {
                pics.extend(i.map(|i| (format!("{tag} {what}"), i.clone())));
            }
        }
        let Ok(raw) = read_raw(&Path::new(dir).join("raw.glb")) else { continue };
        let views = [("front.png", "front"), ("quarter.png", ""), ("side.png", "left")];
        for (file, side) in views {
            let Some(i) = read(file) else { continue };
            let eyes: Vec<Likeness> = if side == "left" { [1.0f32, -1.0].iter().filter_map(|a| likeness::fit_near(&raw.shape, &i, Some(a * std::f32::consts::FRAC_PI_2))).collect() } else { likeness::fit(&raw.shape, &i).into_iter().collect() };
            let Some(l) = eyes.into_iter().max_by(|a, b| a.overlap.total_cmp(&b.overlap)) else { continue };
            if side == "left" {
                let other = image::imageops::flip_horizontal(&i);
                let l = likeness::fit_near(&raw.shape, &other, Some(-l.eye.azimuth)).unwrap();
                println!("{tag} {file} mirrored: outline {:.3}, inside {:?}, from {:.0} degrees", l.overlap, genga_gen::faces::alike(&other, &likeness::look(&raw.shape, &l.eye, i.width())), l.eye.azimuth.to_degrees());
            }
            let clock = std::time::Instant::now();
            let seen = likeness::look(&raw.shape, &l.eye, i.width());
            println!("{tag} {file}: outline {:.3}, inside {:?} ({:.1} s), from {:.0} degrees", l.overlap, genga_gen::faces::alike(&i, &seen), clock.elapsed().as_secs_f32(), l.eye.azimuth.to_degrees());
            if let Some(h) = genga_gen::faces::head(&i) {
                let n = i.width() as f32;
                let crop = |i: &RgbaImage| { let side = (h.hi - h.lo).max_element() * n; image::imageops::crop_imm(i, (h.lo.x * n) as u32, (h.lo.y * n) as u32, side as u32, side as u32).to_image() };
                pics.push((format!("{tag} {file}"), crop(&i)));
                pics.push((format!("{tag} model"), crop(&seen)));
            }
        }
    }
    let pics: Vec<_> = pics.into_iter().map(|(t, i)| (t, image::imageops::resize(&i, 420, 420, image::imageops::FilterType::Triangle))).collect();
    sheet(&pics, 6).save(Path::new(&to).join("heads.png")).unwrap();
}
/// The colour texture of an asset painted again: GENGA_RAW = folders with its steps. For how views are mixed.
#[test]
#[ignore]
fn painted_again() {
    let (Ok(dirs), Ok(to)) = (std::env::var("GENGA_RAW"), std::env::var("GENGA_SHOTS")) else { return };
    let mut pics = vec![];
    for dir in dirs.split(':') {
        let at = |f: &str| Path::new(dir).join(f);
        let raw = read_raw(&at("raw.glb")).unwrap();
        let doc = genga_core::file::load(at("clean.genga")).unwrap().doc;
        let mut s = Session::with(doc);
        let name = s.doc.objects.iter().find(|(_, o)| o.props.get("asset").is_some()).unwrap().0.clone();
        let target = RenderMesh::from_mesh(s.doc.mesh_of(&name).unwrap());
        // back to where the generator put it
        let (a, b) = (target.bounds, Aabb::from_points(&raw.shape.pos));
        let k = b.size().z / a.size().z;
        let target = RenderMesh { positions: target.positions.iter().map(|p| (*p - a.center()) * k + b.center()).collect(), bounds: b, ..target };
        let span = b.size().length();
        let baked = remake::bake(&mut s, &raw.doc, &raw.look, &target, &BakeOptions { maps: Map::LOOK.to_vec(), size: 2048, reach: span * 0.03, far: span, rays: 8, during: (0.0, 1.0) }).unwrap();
        let animal = !at("front.png").is_file();
        let views: Vec<(PathBuf, &'static str)> = [("front.png", "front"), ("quarter.png", ""), ("side.png", "left"), ("back.png", "back")].into_iter().map(|(f, a)| (at(f), a)).filter(|v| v.0.is_file() && (animal || !v.1.is_empty())).collect();
        let views = if views.is_empty() { vec![(at("subject.png"), "")] } else { views };
        let seen: Vec<Picture> = sides(&raw.shape, &views).unwrap().into_iter().map(|(p, side, _)| serde_json::from_value(if side.is_empty() { json!({ "path": p }) } else { json!({ "path": p, "angle": side, "mirror": animal && side != "back" }) }).unwrap()).collect();
        let list = inputs(&mut s, None, &seen, 0.05).unwrap();
        let first = likeness::fit(&raw.shape, &list[0].prepared.picture);
        let own = baked.maps.iter().find(|m| m.0 == Map::Color).unwrap().1.clone();
        let p = paint_over(&mut s, baked, &target, &raw.shape, &list, first, true).unwrap();
        let new = &p.baked.maps.iter().find(|m| m.0 == Map::Color).unwrap().1;
        for (what, t) in [("own", &own), ("painted", new)] {
            let e = first.unwrap().eye;
            if what == "own" {
                pics.push(("picture".into(), image::imageops::resize(&list[0].prepared.picture, 700, 700, image::imageops::FilterType::Triangle)));
            }
            pics.push((format!("{what} from there"), paint::look(t, &target, &e, 700)));
            for turn in [0.0f32, -90.0].into_iter().take(if what == "own" { 1 } else { 2 }) {
                let eye = Eye { azimuth: turn.to_radians(), elevation: 0.05, ..e };
                pics.push((format!("{what} {turn}"), paint::look(t, &target, &eye, 700)));
            }
        }
    }
    sheet(&pics, 3).save(Path::new(&to).join("again.png")).unwrap();
}
#[test]
fn small_holes_do_not_eat_the_faces() {
    // a block of small cubes: one half is pierced all over like the back of generated hair
    let n = [48i32, 32, 10];
    let full = |p: [i32; 3]| (0..3).all(|k| (0..n[k]).contains(&p[k])) && !(p[0] < 30 && p[0] % 3 == 1 && p[1] % 3 == 1);
    let mut at = std::collections::HashMap::<[i32; 3], u32>::new();
    let (mut pos, mut quads) = (vec![], vec![]);
    for p in (0..n[0]).flat_map(|x| (0..n[1]).flat_map(move |y| (0..n[2]).map(move |z| [x, y, z]))).filter(|p| full(*p)) {
        for k in 0..3 {
            for up in [0, 1] {
                let mut q = p;
                q[k] += 2 * up - 1;
                if full(q) {
                    continue;
                }
                let corner = |a: i32, b: i32| { let mut c = p; c[k] += up; c[(k + 1) % 3] += a; c[(k + 2) % 3] += b; c };
                let mut f = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                if up == 0 { f.reverse() }
                quads.push(f.map(|c| *at.entry(c).or_insert_with(|| { pos.push(vec3(c[0] as f32, c[1] as f32, c[2] as f32) / 48.0); pos.len() as u32 - 1 })));
            }
        }
    }
    let old = Mesh::from_polygons(pos, &quads, &[]).unwrap();
    let new = lay(&old, 350, None, false).unwrap();
    new.validate().unwrap();
    let size = (new.bounds().size() - old.bounds().size()).abs().max_element();
    assert!(new.tri_count() <= 800 && size < 0.05 && genga_geo::retopo::misfit(&new, &old) < 0.25, "{} triangles, {size}, misfit {}", new.tri_count(), genga_geo::retopo::misfit(&new, &old));
}
#[test]
fn a_head_may_move_and_grow_but_not_lose_its_nose() {
    let mut s = subject();
    let [body, nose] = ["Body", "Nose"].map(|n| object_shape(&mut s, n).unwrap());
    let both = |shift: Vec3, size: f32| {
        let mut a = body.clone();
        let n = a.pos.len() as u32;
        a.pos.extend(&nose.pos);
        a.color.extend(&nose.color);
        a.tri.extend(nose.tri.iter().map(|t| t.map(|v| v + n)));
        a.pos.iter_mut().for_each(|p| *p = *p * size + shift);
        a
    };
    let eye = Eye { azimuth: 0.0, elevation: 0.0, roll: 0.0, fov: 0.6, center: Vec3::ZERO, radius: 0.6, scale: 1.6, shift: Vec2::splat(0.5) };
    let shape = both(Vec3::ZERO, 1.0);
    let i = likeness::look(&shape, &eye, 400);
    let far = |s: &Shape| apart(s, &eye, &i, [60.0, 60.0, 280.0]);
    let (same, moved, bare) = (far(&shape), far(&both(vec3(0.03, 0.0, -0.03), 1.04)), far(&body));
    assert!(same < 0.01 && moved < 0.05 && bare > moved + 0.03, "{same} {moved} {bare}");
}
