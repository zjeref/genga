//! What Genga sees in a file, as numbers, to compare with another program:
//! `io_dump file out.json [frame,frame,...] [scale=0.01] [fps=24]`, or `io_dump file keys`, `io_dump file show=NAME`
//!
//! World matrices, bones, vertices after modifiers, per frame.

use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_io::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)?.strip_prefix('=')).and_then(|v| v.parse::<f32>().ok());
    let t = std::time::Instant::now();
    let r = match import_at(&args[0], &ImportOptions { scale: get("scale").unwrap_or(0.0), ..Default::default() }, get("fps").unwrap_or(24.0)) {
        Ok(r) => r,
        Err(e) => return println!("ERROR {e}"),
    };
    println!("read in {:.3} s: {} objects, {} meshes, {} materials, {} actions; info {}", t.elapsed().as_secs_f32(), r.doc.objects.len(), r.doc.meshes.len(), r.doc.materials.len(), r.doc.actions.len(), Value::Object(r.info.clone()));
    r.warnings.iter().for_each(|w| println!("warning: {w}"));
    for (n, m) in &r.doc.meshes {
        if let Err(e) = m.validate() {
            println!("BROKEN MESH {n}: {e}");
        }
    }
    if !r.doc.broken_refs().is_empty() {
        println!("BROKEN REFERENCES {:?}", r.doc.broken_refs());
    }
    let shown: Vec<&str> = args.iter().filter_map(|a| a.strip_prefix("show=")).collect();
    for n in &shown {
        println!("{n} {}", serde_json::to_string(&r.doc.objects.get(*n)).unwrap());
        if let Some(m) = r.doc.materials.get(*n) {
            println!("{n} {}", serde_json::to_string(m).unwrap());
        }
    }
    if !shown.is_empty() {
        return;
    }
    if args.iter().any(|a| a == "keys") {
        for (n, a) in &r.doc.actions {
            for c in a.fcurves.iter().take(8) {
                println!("  {n} {} {} {} keys {:?}", c.data_path, c.array_index, c.keyframes.len(), c.keyframes.iter().take(6).map(|k| (k.frame, k.value)).collect::<Vec<_>>());
            }
        }
        return;
    }
    let Some(out) = args.get(1).filter(|a| !a.contains('=')) else { return };
    let frames: Vec<f32> = args.get(2).filter(|a| !a.contains('=')).map_or(vec![1.0], |f| f.split(',').filter_map(|x| x.parse().ok()).collect());
    let mut ev = Evaluator::new();
    let mut all = vec![];
    for f in frames {
        let scene = ev.eval(&r.doc, f, Quality::Viewport);
        let mut objects = serde_json::Map::new();
        for (n, e) in &scene.objects {
            let o = &r.doc.objects[n];
            let m = e.matrix_world;
            let rows: Vec<f32> = (0..4).flat_map(|r| (0..4).map(move |c| (c, r))).map(|(c, r)| Mat4::from(m).col(c)[r]).collect();
            let mut v = json!({ "type": o.data.type_name(), "matrix": rows, "hide": !e.visible });
            if let ObjectData::Armature(a) = &o.data {
                let a = &r.doc.armatures[a];
                let bones: serde_json::Map<String, Value> = a.bones.iter().zip(e.bones.iter()).map(|((n, b), p)| {
                    let (h, t) = (m.transform_point3(Vec3::from(p.translation)), m.transform_point3(p.transform_point3(Vec3::Y * b.length())));
                    let x = m.transform_vector3(p.transform_vector3(Vec3::X)).normalize_or_zero();
                    (n.clone(), json!([h.x, h.y, h.z, t.x, t.y, t.z, x.x, x.y, x.z]))
                }).collect();
                v["bones"] = Value::Object(bones);
            }
            if let Some(mesh) = &e.mesh {
                let n = mesh.vert_count();
                let step = (n / 12000).max(1);
                v["count"] = json!([n, mesh.face_count()]);
                v["verts"] = mesh.positions.iter().step_by(step).map(|p| json!(m.transform_point3(*p).to_array())).collect();
            }
            match &o.data {
                ObjectData::Camera(c) => v["lens"] = json!(r.doc.cameras[c].lens),
                ObjectData::Light(l) => v["energy"] = json!(r.doc.lights[l].energy),
                _ => {}
            }
            objects.insert(n.to_string(), v);
        }
        all.push(json!({ "frame": f, "objects": objects }));
    }
    ev.warnings().iter().for_each(|w| println!("eval: {w}"));
    let s = &r.doc.scene;
    std::fs::write(out, json!({ "fps": s.fps, "range": [s.frame_start, s.frame_end], "frames": all }).to_string()).unwrap();
}
