//! `genga bench`: numbers to compare computers and versions.

use crate::commands::{empty, json_wanted};
use genga_core::{Result, Value, json};
use genga_ops::Session;
use std::time::Instant;

/// A field of glossy and glass things under a sky: many instances, several materials, one picture
/// that every version can draw.
fn scene(n: usize) -> Result<Session> {
    let mut s = empty();
    let steps = [
        ("object.add", json!({ "type": "plane", "name": "Ground", "size": 60 })),
        ("material.add", json!({ "objects": "Ground", "name": "Ground", "color": "#8a8f98", "roughness": 0.6 })),
        ("object.add", json!({ "type": "monkey", "name": "Head", "size": 1.0, "location": [0, 0, 0.6], "smooth": true })),
        ("material.add", json!({ "objects": "Head", "name": "Gold", "preset": "gold" })),
        ("place.grid", json!({ "objects": "Head", "count": [n, n], "spacing": 1.6, "center": [0, 0, 0.6] })),
        ("object.add", json!({ "type": "sphere", "name": "Ball", "size": 2.4, "location": [0, 0, 2.6], "smooth": true })),
        ("material.add", json!({ "objects": "Ball", "name": "Glass", "preset": "glass" })),
        ("light.add", json!({ "type": "sun", "energy": 3, "rotation": [50, 0, 30] })),
        ("world.set", json!({ "sky": true })),
        ("camera.frame", json!({ "objects": ["Ball", "Head*"], "direction": "three_quarter" })),
    ];
    for (op, p) in steps {
        s.call(op, p)?;
    }
    Ok(s)
}
/// Results so far; shown as they come, because the whole takes a while.
#[derive(Default)]
struct Rows(Vec<Value>);
impl Rows {
    fn push(&mut self, what: String, value: f64, unit: &str) {
        if !json_wanted() {
            println!("{value:10.2} {unit:18} {what}");
        }
        self.0.push(json!({ "what": what, "value": value, "unit": unit }));
    }
}
pub fn run(quick: bool) -> Result<()> {
    let mut rows = Rows::default();
    let n = if quick { 6 } else { 14 };
    let t = Instant::now();
    let mut s = scene(n)?;
    rows.push(format!("build a scene of {} objects", s.doc.objects.len()), t.elapsed().as_secs_f64() * 1e3, "ms");
    let t = Instant::now();
    for i in 0..200 {
        s.call("object.transform", json!({ "objects": "Ball", "location": [0, 0, 2.6 + i as f64 * 1e-3] }))?;
    }
    rows.push("one operator".into(), t.elapsed().as_secs_f64() * 1e3 / 200.0, "ms");
    let look = genga_agent::look::Look { engine: Some("solid".into()), ..Default::default() };
    genga_agent::look::look(&mut s, &look)?;
    let t = Instant::now();
    for _ in 0..5 {
        genga_agent::look::look(&mut s, &look)?;
    }
    rows.push("solid picture for an agent".into(), t.elapsed().as_secs_f64() * 1e3 / 5.0, "ms");
    let (w, h, samples) = if quick { (640, 360, 16) } else { (1920, 1080, 128) };
    {
        let r = &mut s.doc.scene_mut().render;
        (r.resolution_x, r.resolution_y, r.samples, r.use_denoising, r.use_adaptive_sampling) = (w, h, samples, false, false);
    }
    let e = s.eval();
    for d in genga_render::devices().iter().filter(|d| d.available) {
        // the processor gets a share of the work, or it would take minutes
        let share = if d.device == genga_core::Device::Cpu { 16 } else { 1 };
        let mut e = (*e).clone();
        std::sync::Arc::make_mut(&mut e.scene).render.samples = (samples / share).max(1);
        let first = if d.device == genga_core::Device::Cpu { "" } else { " (the first time on this computer can take some minutes)" };
        eprintln!("Preparing {:?}{first} ...", d.device);
        let t = Instant::now();
        let mut r = genga_render::Renderer::new(d.device)?;
        r.sync(&e)?;
        rows.push(format!("{:?} ready with the scene", d.device), t.elapsed().as_secs_f64() * 1e3, "ms");
        r.picture(&e)?;
        let t = Instant::now();
        r.picture(&e)?;
        let sec = t.elapsed().as_secs_f64();
        rows.push(format!("{:?} path tracing {w}x{h}, {}", d.device, d.name), w as f64 * h as f64 * (samples / share).max(1) as f64 / sec / 1e6, "million samples/s");
    }
    if json_wanted() {
        println!("{}", Value::Array(rows.0));
    }
    Ok(())
}
