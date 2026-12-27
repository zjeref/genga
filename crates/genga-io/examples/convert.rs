//! Import a file, export it and check what was written:
//! `convert in.vrm out.glb [apply] [still] [again=third.glb]`, or only check: `convert file.glb`,
//! compare two files of one character: `convert a.vrm same=b.vrm`,
//! or write where every vertex is at some seconds: `convert in.glb dump=prefix 0,0.5,1`

use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_io::*;

fn say(path: &str) {
    match gltf::check(path) {
        Ok(p) if p.is_empty() => println!("valid"),
        Ok(p) => p.iter().for_each(|p| println!("INVALID {p}")),
        Err(e) => println!("INVALID {e}"),
    }
}
/// World positions as f32 triples, one file per time.
fn dump(from: &str, to: &str, times: &str) {
    let doc = match import(from, &ImportOptions { toon: false, ..Default::default() }) {
        Ok(r) => r.doc,
        Err(e) => return println!("ERROR {from}: {e}"),
    };
    let mut ev = Evaluator::new();
    for t in times.split(',') {
        let s = ev.eval(&doc, 1.0 + t.parse::<f32>().unwrap() * doc.scene.fps, Quality::Viewport);
        let mut all: Vec<Vec3> = vec![];
        for o in s.objects.values().filter(|o| o.visible) {
            all.extend(o.mesh.iter().flat_map(|m| m.positions.iter()).map(|p| o.matrix_world.transform_point3(*p)));
        }
        let bytes: Vec<u8> = all.iter().flat_map(|p| p.to_array()).flat_map(f32::to_le_bytes).collect();
        std::fs::write(format!("{to}_{t}.bin"), bytes).unwrap();
    }
}
/// Two files of the same character: do they hold the same face, springs and joints, and move alike?
fn alike(a: &str, b: &str) {
    let docs = [a, b].map(|f| import(f, &ImportOptions::default()).unwrap().doc);
    let rig = |d: &Doc| d.objects.iter().find_map(|(n, o)| Some((n.clone(), d.armatures.get(o.data.name()?).filter(|_| matches!(o.data, ObjectData::Armature(_)))?.clone()))).unwrap();
    let rigs = [rig(&docs[0]), rig(&docs[1])];
    fn differ(at: &str, a: &serde_json::Value, b: &serde_json::Value) {
        use serde_json::Value::*;
        match (a, b) {
            (Object(x), Object(y)) => x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))).for_each(|k| differ(&format!("{at}/{k}"), &a[k], &b[k])),
            (Array(x), Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().for_each(|(i, (a, b))| differ(&format!("{at}/{i}"), a, b)),
            (Number(x), Number(y)) if (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 2e-3 => {}
            _ if a == b => {}
            _ => println!("DIFFERENT {at}: {} | {}", a.to_string().chars().take(150).collect::<std::string::String>(), b.to_string().chars().take(150).collect::<std::string::String>()),
        }
    }
    let part = |r: &Armature, k: &str| serde_json::to_value(r).unwrap()[k].clone();
    for k in ["humanoid", "expressions", "springs"] {
        differ(k, &part(&rigs[0].1, k), &part(&rigs[1].1, k));
    }
    let mut roll: f32 = 0.0;
    for (n, b) in &rigs[0].1.bones {
        if let Some(c) = rigs[1].1.bones.get(n) {
            roll = roll.max(b.rest_rotation().angle_between(c.rest_rotation()));
        }
    }
    println!("bones {} | {}, largest turn {roll:.4}", rigs[0].1.bones.len(), rigs[1].1.bones.len());
    let mut states: Vec<Option<std::string::String>> = vec![None, Some("pose".into())];
    states.extend(rigs[0].1.expressions.keys().map(|e| Some(e.clone())));
    let mut worst = (0.0, std::string::String::new());
    for s in states {
        let clouds: Vec<Vec<Vec3>> = (0..2).map(|i| {
            let mut d = docs[i].clone();
            let o = d.object_mut(&rigs[i].0).unwrap();
            match s.as_deref() {
                None => {}
                Some("pose") => {
                    let mut r = Rng::new(3);
                    for b in rigs[0].1.humanoid.values() {
                        o.pose.bones.entry(b.clone()).or_default().rotation_quaternion = Quat::from_scaled_axis(r.unit_vec3() * r.range(0.0, 0.7));
                    }
                }
                Some(e) => { o.expressions.insert(e.into(), 0.8); }
            }
            let s = Evaluator::new().eval(&d, 1.0, Quality::Viewport);
            s.objects.values().filter(|o| o.visible).flat_map(|o| o.mesh.iter().flat_map(|m| m.positions.iter()).map(|p| o.matrix_world.transform_point3(*p)).collect::<Vec<_>>()).collect()
        }).collect();
        // nearest point in the other cloud, both sorted along x
        let mut b = clouds[1].clone();
        b.sort_by(|p, q| p.x.total_cmp(&q.x));
        let far = clouds[0].iter().map(|p| {
            let at = b.partition_point(|q| q.x < p.x);
            let mut d = f32::INFINITY;
            for q in b[at..].iter().take_while(|q| q.x - p.x < 0.05) { d = d.min(p.distance(*q)); if d < 1e-5 { break; } }
            for q in b[..at].iter().rev().take_while(|q| p.x - q.x < 0.05) { if d < 1e-5 { break; } d = d.min(p.distance(*q)); }
            d
        }).fold(0.0f32, f32::max);
        if clouds[0].len() != clouds[1].len() {
            println!("DIFFERENT {} | {} vertices", clouds[0].len(), clouds[1].len());
        }
        if far > worst.0 { worst = (far, format!("{s:?}")); }
        if s.is_none() || s.as_deref() == Some("pose") { println!("{s:?}: at most {far:.6} m apart"); }
    }
    println!("worst of all expressions and poses: {:.6} m, {}", worst.0, worst.1);
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let has = |k: &str| a.iter().any(|x| x == k);
    if a.len() == 1 {
        return say(&a[0]);
    }
    if let Some(b) = a[1].strip_prefix("same=") {
        return alike(&a[0], b);
    }
    if let Some(to) = a[1].strip_prefix("dump=") {
        return dump(&a[0], to, &a[2]);
    }
    let o = ExportOptions { objects: vec![], apply_modifiers: has("apply"), animations: !has("still") };
    let mut from = a[0].clone();
    for to in [Some(a[1].clone()), a.iter().find_map(|x| x.strip_prefix("again=")).map(String::from)].into_iter().flatten() {
        let t = std::time::Instant::now();
        let r = match import(&from, &ImportOptions::default()) {
            Ok(r) => r,
            Err(e) => return println!("ERROR {from}: {e}"),
        };
        let t1 = t.elapsed().as_secs_f32();
        match export(&to, &r.doc, &o) {
            Ok(w) => w.iter().for_each(|w| println!("warning: {w}")),
            Err(e) => return println!("ERROR {to}: {e}"),
        }
        println!("{from} -> {to}: read {t1:.2} s, written {:.2} s", t.elapsed().as_secs_f32() - t1);
        if [".glb", ".gltf", ".vrm"].iter().any(|e| to.ends_with(e)) {
            say(&to);
        }
        from = to;
    }
}
