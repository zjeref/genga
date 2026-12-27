//! How fast are films? `filmspeed out_dir [frames] [toon,path:8,plain] [.mp4 or _####.png]` renders a small moving scene at 1920x1080 and
//! prints the milliseconds per frame of every stage (GENGA_LOG=1: also where they go). Run it when nothing else uses the graphics card.

use genga_core::*;
use genga_ops::Session;

struct Print;
impl log::Log for Print {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        eprintln!("    {}", r.args())
    }
    fn flush(&self) {}
}

fn main() -> Result<()> {
    if std::env::var_os("GENGA_LOG").is_some() {
        _ = log::set_logger(&Print);
        log::set_max_level(log::LevelFilter::Debug);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let frames: i32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(96);
    let kinds = a.get(2).cloned().unwrap_or("toon,plain,path".into());
    for kind in kinds.split(',') {
        // "toon:16" = with 16 samples
        let (kind, samples) = kind.split_once(':').map_or((kind, None), |(k, n)| (k, n.parse::<u32>().ok()));
        let mut s = Session::with(Doc::empty());
        let toon = kind == "toon";
        let skin = |o: &str, name: &str, color: &str| if toon { ("material.toon", json!({ "objects": o, "color": color })) } else { ("material.add", json!({ "objects": o, "name": name, "color": color, "roughness": 0.4 })) };
        let mut steps = vec![
            ("object.add", json!({ "type": "plane", "name": "Ground", "size": 60 })), skin("Ground", "Ground", "#8a9f98"),
            ("object.add", json!({ "type": "monkey", "name": "Head", "size": 1.0, "location": [0, 0, 0.6], "smooth": true })), skin("Head", "Red", "#d0503c"),
            ("place.grid", json!({ "objects": "Head", "count": [6, 6], "spacing": 1.6, "center": [0, 0, 0.6] })),
            ("object.add", json!({ "type": "sphere", "name": "Ball", "size": 2.0, "location": [-3, 0, 2.6], "smooth": true })), skin("Ball", "Blue", "#4c7fd0"),
            ("light.add", json!({ "type": "sun", "energy": 3, "rotation": [50, 0, 30] })), ("world.set", json!({ "sky": true })),
            ("camera.frame", json!({ "objects": ["Ball", "Head*"], "direction": "three_quarter" })),
            ("anim.key", json!({ "objects": "Ball", "path": "location", "frame": 1 })), ("object.transform", json!({ "objects": "Ball", "location": [3, 0, 2.6] })),
            ("anim.key", json!({ "objects": "Ball", "path": "location", "frame": frames })),
        ];
        steps.push(("render.settings", match kind {
            "toon" => json!({ "engine": "TOON", "samples": 32 }),
            // one sample: everything around the tracing
            "plain" => json!({ "engine": "PATH", "samples": 1 }),
            _ => json!({ "engine": "PATH", "samples": 16 }),
        }));
        for (op, p) in steps {
            s.call(op, p)?;
        }
        let d = s.doc.scene_mut();
        (d.render.resolution_x, d.render.resolution_y, d.frame_start, d.frame_end) = (1920, 1080, 1, frames);
        d.render.samples = samples.unwrap_or(d.render.samples);
        (d.render.use_adaptive_sampling, d.post.bloom, d.post.vignette) = (false, 0.3, 0.2);
        // the first film also starts the device and compiles the programs
        for _ in 0..2 {
            let r = s.call("film.render", json!({ "path": format!("{}/{kind}{}", a[0], a.get(3).map_or(".mp4", |s| s)) }))?;
            println!("{kind}, {} samples: {:.1} fps, {}, {} {}", s.doc.scene.render.samples, r.result["average_fps"].as_f64().unwrap_or(0.0), r.result["milliseconds"], r.result["encoder"], r.warnings.join("; "));
        }
    }
    Ok(())
}
