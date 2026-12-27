//! Tests only: damaged files must give errors or warnings, never a crash.
use super::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::panic::{catch_unwind, set_hook, take_hook};

thread_local!(static QUIET: Cell<bool> = const { Cell::new(false) });
thread_local!(static PLACE: RefCell<String> = const { RefCell::new(String::new()) });

pub struct Fuzz {
    pub rng: Rng,
    pub rounds: usize,
    bad: Vec<String>,
    start: std::time::Instant,
}
impl Fuzz {
    /// More rounds by hand: GENGA_FUZZ=20000
    pub fn new(rounds: usize) -> Fuzz {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let usual = take_hook();
            set_hook(Box::new(move |i| if QUIET.get() { PLACE.set(i.location().map(|l| l.to_string()).unwrap_or_default()) } else { usual(i) }));
        });
        let asked = std::env::var("GENGA_FUZZ").ok().and_then(|n| n.parse().ok());
        Fuzz { rng: Rng::new(11), rounds: asked.unwrap_or(rounds), bad: vec![], start: std::time::Instant::now() }
    }
    /// Read this damaged file, use what came out and write it again.
    pub fn attempt(&mut self, label: &str, file: &Path) {
        self.run(label, file, |file| {
            if let Ok(r) = import(file, &ImportOptions::default()) {
                r.doc.meshes.values().for_each(|m| m.validate().unwrap());
                assert!(r.doc.broken_refs().is_empty(), "{:?}", r.doc.broken_refs());
                let out = file.with_extension("out.glb");
                // an empty scene is refused
                if export(&out, &r.doc, &ExportOptions { animations: true, ..Default::default() }).is_ok() {
                    let faults = gltf::check(&out).unwrap();
                    assert!(faults.is_empty(), "{faults:?}");
                    let vrm = file.with_extension("out.vrm");
                    if export(&vrm, &r.doc, &ExportOptions::default()).is_ok() {
                        let faults = gltf::check(&vrm).unwrap();
                        assert!(faults.is_empty(), "vrm: {faults:?}");
                    }
                    for f in ["out.obj", "out.ply", "out.stl"] {
                        let _ = export(&file.with_extension(f), &r.doc, &ExportOptions::default());
                    }
                }
            }
            if extension(file).starts_with("gl") {
                let _ = gltf::check(file);
            }
        });
    }
    /// The same with another use of the file.
    pub fn run(&mut self, label: &str, file: &Path, use_it: impl Fn(&Path)) {
        let t = std::time::Instant::now();
        QUIET.set(true);
        let r = catch_unwind(std::panic::AssertUnwindSafe(|| use_it(file)));
        QUIET.set(false);
        let slow = t.elapsed().as_secs_f32();
        if let Err(e) = r {
            let text = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            self.bad.push(format!("{label}: {} {text}", PLACE.take()));
        } else if slow > 5.0 {
            self.bad.push(format!("{label}: took {slow} s"));
        } else {
            return;
        }
        if let Ok(d) = std::env::var("GENGA_FUZZ_KEEP") {
            let _ = std::fs::copy(file, Path::new(&d).join(format!("{}.{}", label.replace(' ', "_"), extension(file))));
        }
    }
    pub fn finish(self) {
        assert!(self.bad.is_empty(), "{} crashes: {:#?}", self.bad.len(), &self.bad[..self.bad.len().min(60)]);
        assert!(self.rounds > 1000 || self.start.elapsed().as_secs() < 60);
    }
}

/// Bytes changed at random and files that end too early, for every format.
#[test]
fn damaged_bytes() {
    let d = std::env::temp_dir().join(format!("genga-io-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let mut doc = Doc::empty();
    let mut m = Primitive::from_name("cube").unwrap().build();
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: (0..24).map(|i| vec2(i as f32, 0.5)).collect() }];
    m.colors = vec![ColorAttribute { name: "Color".into(), domain: Domain::Point, data: (0..8).map(|i| [i as f32 / 8.0, 0.5, 1.0, 1.0]).collect() }];
    m.materials = vec![Some(doc.add_material("Red", Material::simple([1.0, 0.1, 0.1], 0.0, 0.5)))];
    let m = doc.add_mesh("Cube", m);
    doc.add_object("Cube", Object::new(ObjectData::Mesh(m)));
    let mut files = vec![gltf::tests::vrm0(&d), gltf::tests::vrm1(&d)];
    for f in ["a.obj", "a.ply", "a.stl", "b.gltf", "c.glb"] {
        files.push(d.join(f));
        export(&d.join(f), &doc, &ExportOptions::default()).unwrap();
    }
    let text = [
        ("t.fbx", include_str!("fbx/sample.fbx")),
        ("t.bvh", "HIERARCHY\nROOT Hips\n{\n OFFSET 0 0 0\n CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n JOINT Spine\n {\n  OFFSET 0 60 0\n  CHANNELS 3 Zrotation Xrotation Yrotation\n  End Site\n  {\n   OFFSET 40 0 0\n  }\n }\n}\nMOTION\nFrames: 3\nFrame Time: 0.04\n0 90 0 0 0 0 0 0 0\n10 90 0 90 0 0 0 0 0\n10 90 0 0 30 20 0 0 90\n"),
        ("t.ply", "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nelement face 2\nproperty list uchar int vertex_indices\nend_header\n0 0 0 1 2 3\n1 0 0 4 5 6\n1 1 0 7 8 9\n0 1 0 9 9 9\n3 0 1 2\n4 0 1 2 3\n"),
        ("t.stl", "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nfacet normal 0 0 1\nouter loop\nvertex 1 0 0\nvertex 1 1 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid a\n"),
        ("t.obj", "mtllib a.mtl\no A\nv 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 1 1 0 0 0 1\nv 0 1 0 1 1 1\nvt 0 0\nvt 1 0\nvt 1 1\nvn 0 0 1\ng one two\nusemtl Red\ns 1\nf 1/1/1 2/2/1 3/3/1 4/1/1\nf -1//-1 -2//-1 -3//-1\nl 1 2 3\ns off\nf 1 2 3\n"),
    ];
    for (f, t) in text {
        std::fs::write(d.join(f), t).unwrap();
        files.push(d.join(f));
    }
    // other files by hand: GENGA_FUZZ_FILES=a.glb,b.vrm
    if let Ok(f) = std::env::var("GENGA_FUZZ_FILES") {
        files = f.split(',').map(PathBuf::from).collect();
    }
    let mut fuzz = Fuzz::new(120);
    for f in &files {
        let whole = std::fs::read(f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        assert!(import(f, &ImportOptions::default()).is_ok(), "{name}");
        for round in 0..fuzz.rounds {
            let mut b = whole.clone();
            if round % 3 == 0 {
                b.truncate(fuzz.rng.index(b.len()));
            }
            for _ in 0..fuzz.rng.index(6) {
                if !b.is_empty() {
                    // more often at the start, where the headers are
                    let end = if fuzz.rng.index(2) == 0 { b.len().min(200) } else { b.len() };
                    let at = fuzz.rng.index(end);
                    b[at] = match fuzz.rng.index(4) { 0 => b[at] ^ (1 << fuzz.rng.index(8)), 1 => 0xff, 2 => b'9', _ => fuzz.rng.index(256) as u8 };
                }
            }
            let file = d.join(format!("damaged.{}", extension(f)));
            std::fs::write(&file, b).unwrap();
            fuzz.attempt(&format!("{name} {round}"), &file);
        }
    }
    std::fs::remove_dir_all(&d).unwrap();
    fuzz.finish();
}
