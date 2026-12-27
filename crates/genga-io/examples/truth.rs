//! `truth file.genga out.json [times=5]`: where vertices and bones are at some moments of every clip, by
//! Genga itself, to compare other programs with. Metres, Z up.
use genga_core::*;
use genga_eval::{Evaluator, Quality};
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n: usize = args.get(2).and_then(|a| a.strip_prefix("times=")?.parse().ok()).unwrap_or(5);
    let doc = genga_core::file::load(&args[0]).unwrap().doc;
    let mut ev = Evaluator::new();
    let mut look = |d: &Doc, frame: f32| -> Value {
        let s = ev.eval(d, frame, Quality::Viewport);
        let mut bones = serde_json::Map::new();
        let mut verts = serde_json::Map::new();
        for (name, e) in s.objects.iter().filter(|(_, e)| e.visible) {
            if let ObjectData::Armature(a) = &d.objects[name].data {
                for (b, m) in d.armatures[a].bones.keys().zip(e.bones.iter()) {
                    bones.insert(b.clone(), json!((e.matrix_world * *m).translation.to_array()));
                }
            }
            if let Some(m) = &e.mesh {
                verts.insert(name.to_string(), m.positions.iter().map(|p| json!(e.matrix_world.transform_point3(*p).to_array())).collect());
            }
        }
        json!({"bones": bones, "verts": verts})
    };
    let mut clips = serde_json::Map::new();
    for (name, d, frames) in genga_io::gltf::takes(&doc) {
        let (from, to) = (frames[0], frames[frames.len() - 1]);
        let at: Vec<Value> = (0..n).map(|i| {
            let f = (from + (to - from) * i as f32 / (n - 1).max(1) as f32).round();
            let mut v = look(&d, f);
            v["time"] = json!((f - from) / doc.scene.fps);
            v
        }).collect();
        clips.insert(name, json!(at));
    }
    let out = json!({"fps": doc.scene.fps, "still": look(&doc, doc.scene.frame_current), "clips": clips});
    std::fs::write(&args[1], serde_json::to_vec(&out).unwrap()).unwrap();
}
