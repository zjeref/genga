//! moves <ops.json> <out.jpg> [pictures per clip] [degrees around] [clip,clip]: run operators, then draw every clip that
//! asset.move made, one row each, and measure loops and sliding feet.
use genga_core::*;
use genga_ops::{Session, json};
use genga_vision::views::*;

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let ops: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let count: usize = a.get(3).and_then(|x| x.parse().ok()).unwrap_or(8);
    let round: f32 = a.get(4).and_then(|x| x.parse().ok()).unwrap_or(50.0);
    let only: Option<Vec<&str>> = a.get(5).map(|x| x.split(',').collect());
    let mut s = Session::new();
    s.call("scene.clear", json!({}))?;
    for mut o in ops {
        let name = o["op"].take().as_str().unwrap().to_string();
        o.as_object_mut().unwrap().remove("op");
        if name == "PROPS" { let to = o["object"].as_str().unwrap(); for (k, v) in o["props"].as_object().unwrap() { s.doc.object_mut(to)?.props.insert(k.clone(), v.clone()); } continue }
        let t = std::time::Instant::now();
        let r = s.call(&name, o).map_err(|e| { println!("{name}: {e}"); e })?;
        if name.starts_with("asset.") {
            println!("{name} {:.2?}", t.elapsed());
            for c in r.result["moves"].as_array().into_iter().flatten() { println!("  {c}") }
            println!("  {}", r.result["notes"]);
            for c in r.result["wrong"].as_array().into_iter().flatten() { println!("  wrong: {}", c["text"]) }
        }
        for w in &r.warnings { println!("! {name}: {w}") }
    }
    let names: Vec<String> = {
        let mut v: IndexSet<String> = IndexSet::new();
        for o in s.doc.objects.values() { v.extend(o.animation.nla_tracks.iter().filter(|t| t.mute).map(|t| t.name.clone())) }
        v.into_iter().filter(|n| only.as_ref().is_none_or(|o| o.contains(&&**n))).collect()
    };
    let mut out = vec![];
    let ground = s.doc.objects.keys().any(|n| n == "Ground");
    for n in &names {
        let mut d = s.doc.clone();
        let (mut from, mut to) = (f32::MAX, f32::MIN);
        for k in s.doc.objects.keys() {
            let Ok(o) = d.object_mut(k) else { continue };
            o.animation.nla_tracks.retain(|t| t.name == *n);
            for t in &mut o.animation.nla_tracks { t.mute = false; for x in &t.strips { from = from.min(x.frame_start); to = to.max(x.frame_end) } }
        }
        // FEET=<mesh>: how high the lowest point of each foot is in every frame and how far ahead, cm
        if let Some(o) = std::env::var("FEET").ok() {
            let m = d.mesh_of(&o)?;
            let of: Vec<Option<bool>> = (0..m.positions.len()).map(|i| m.deform.of(i).iter().max_by(|a, b| a.weight.total_cmp(&b.weight)).map(|w| &m.vertex_groups[w.group as usize]).filter(|n| n.contains("Foot") || n.contains("Toe")).map(|n| n.contains("Left"))).collect();
            // how the tip of the left foot hangs on its bones
            let mut tip: Vec<usize> = (0..of.len()).filter(|i| of[*i] == Some(true)).collect();
            tip.sort_by(|a, b| m.positions[*a].y.total_cmp(&m.positions[*b].y));
            for i in tip.iter().step_by((tip.len() / 12).max(1)) { println!("    y {:.3} z {:.3} {:?}", m.positions[*i].y, m.positions[*i].z, m.deform.of(*i).iter().map(|w| (m.vertex_groups[w.group as usize].as_str(), (w.weight * 100.0) as i32)).collect::<Vec<_>>()) }
            for left in [true, false] {
                let row: Vec<String> = (from as i32..=to as i32).map(|k| {
                    let mut p = Session::new();
                    p.doc = d.clone();
                    p.doc.scene_mut().frame_current = k as f32;
                    let e = p.eval();
                    let b = Body::of(&p.doc, &e, None);
                    let at = &b.parts.iter().find(|p| *p.object == *o).unwrap().at;
                    let low = (0..of.len()).filter(|i| of[*i] == Some(left)).map(|i| at[i]).min_by(|a, b| a.z.total_cmp(&b.z)).unwrap_or_default();
                    format!("{:.1}/{:.0}", low.z * 100.0, -low.y * 100.0)
                }).collect();
                println!("  {n} {}: {}", if left { "left" } else { "right" }, row.join(" "));
            }
        }
        // TURN=<skeleton>[:<bone>]: which bones jump, own turn in degrees from picture to picture: much more than before and after
        if let Some(o) = std::env::var("TURN").ok() {
            let (o, only) = o.split_once(':').map_or((o.clone(), None), |(o, b)| (o.to_string(), Some(b.to_string())));
            let ObjectData::Armature(a) = &d.object(&o)?.data else { panic!("{o} is no skeleton") };
            let bones: Vec<(String, Option<usize>)> = { let a = d.armature(a)?; a.bones.iter().map(|(n, b)| (n.to_string(), b.parent.as_ref().and_then(|p| a.bones.get_index_of(p)))).collect() };
            let own: Vec<Vec<genga_core::glam::Quat>> = (from as i32..=to as i32).map(|i| {
                let mut p = Session::new();
                p.doc = d.clone();
                p.doc.scene_mut().frame_current = i as f32;
                let e = p.eval();
                let q: Vec<_> = e.objects[&*o].bones.iter().map(|m| m.to_scale_rotation_translation().1.normalize()).collect();
                bones.iter().enumerate().map(|(k, b)| b.1.map_or(q[k], |p| (q[p].inverse() * q[k]).normalize())).collect()
            }).collect();
            for (k, b) in bones.iter().enumerate() {
                let v: Vec<f32> = own.windows(2).map(|w| { let q = w[0][k].inverse() * w[1][k]; (2.0 * q.xyz().length().atan2(q.w.abs())).to_degrees() }).collect();
                if let Some(x) = &only { if *x == b.0 { println!("  {n} jumps: {x}: {}", v.iter().map(|x| format!("{x:.0}")).collect::<Vec<_>>().join(" ")) } continue }
                let odd: Vec<String> = (0..v.len()).filter(|i| { let near = [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| v.get(j)).copied().fold(0.0, f32::max); v[*i] > 14.0 && v[*i] > 2.2 * near }).map(|i| format!("{:.0} at {}", v[i], i + 2)).collect();
                if !odd.is_empty() { println!("  {n} jumps: {} {}", b.0, odd.join(", ")) }
            }
        }
        // LOOK=<skeleton>:<bone>, NEAR=<metres>: only what is around that bone
        let look = std::env::var("LOOK").ok();
        let mut near: Vec<Vec3> = vec![];
        let bodies: Vec<Body> = (0..count).map(|i| {
            let mut p = Session::new();
            p.doc = d.clone();
            p.doc.scene_mut().frame_current = from + (to - from) * i as f32 / (count - 1) as f32;
            let e = p.eval();
            if let Some((o, b)) = look.as_deref().and_then(|l| l.split_once(':')) {
                let ObjectData::Armature(a) = &p.doc.object(o).unwrap().data else { panic!("{o} is no skeleton") };
                let k = p.doc.armature(a).unwrap().bones.get_index_of(b).unwrap_or_else(|| panic!("no bone {b}: {:?}", p.doc.armature(a).unwrap().bones.keys().collect::<Vec<_>>()));
                near.push((e.objects[o].matrix_world * e.objects[o].bones[k]).translation.into());
            }
            Body::of(&p.doc, &e, None)
        }).collect();
        let low = |b: &Body| b.parts.iter().filter(|p| &*p.object != "Ground").flat_map(|p| p.at.iter().map(|v| v.z)).fold(f32::MAX, f32::min) * 100.0;
        println!("  {n}: lowest point, cm: {}", bodies.iter().map(|b| format!("{:.1}", low(b))).collect::<Vec<_>>().join(" "));
        // which part it is that reaches deepest into the ground
        if let Some((z, o, i)) = bodies.iter().flat_map(|b| &b.parts).filter(|p| &*p.object != "Ground").flat_map(|p| p.at.iter().enumerate().map(move |(i, v)| (v.z, p.object.to_string(), i))).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|x| x.0 < -0.01) {
            let mut p = Session::new();
            p.doc = d.clone();
            for k in s.doc.objects.keys() { if let Ok(o) = p.doc.object_mut(k) { o.animation.nla_tracks.clear() } }
            let e = p.eval();
            let at = Body::of(&p.doc, &e, None).parts.iter().find(|p| *p.object == *o).unwrap().at[i];
            if let Ok(m) = d.mesh_of(&o) {
                let i = (0..m.positions.len()).min_by(|a, b| m.positions[*a].distance(at).total_cmp(&m.positions[*b].distance(at))).unwrap();
                println!("    deepest: {o} {z:.3} {:?} {:?} {at:?}", m.deform.of(i).iter().map(|w| (m.vertex_groups[w.group as usize].as_str(), w.weight)).collect::<Vec<_>>(), m.positions[i]);
            }
        }
        let mut b = Aabb::EMPTY;
        for x in bodies.iter().flat_map(|b| &b.parts).filter(|p| &*p.object != "Ground") { for v in &x.at { b.add(*v) } }
        let t = round.to_radians();
        let close = std::env::var("NEAR").ok().and_then(|x| x.parse().ok()).unwrap_or(0.2);
        for (i, x) in bodies.iter().enumerate() {
            let (mid, wide) = near.get(i).map_or((b.center(), b.radius() * 0.92), |p| (*p, close));
            let eye = Eye::around(mid, vec3(t.sin(), -t.cos(), if ground { 0.22 } else { 0.1 }), wide, glam::uvec2(300, 320), 0.35);
            out.push(draw(x, &eye, [104, 110, 122]).picture);
        }
    }
    sheet(&out, count).save(&a[2]).unwrap();
    if let Some(p) = a.get(6) { s.save(Some(std::path::Path::new(p)))?; }
    println!("rows: {}", names.join(", "));
    Ok(())
}
