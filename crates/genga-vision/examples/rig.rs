//! rig <shape|network> <out folder> <model files...>: find the joints and compare them with the skeleton in the file and with each other.
use genga_core::*;
use genga_vision::{joints::*, views::*, *};
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let people = People::load(Need { parts: true, ..Default::default() })?;
    for path in &a[3..] {
        // file.genga#object: only that object
        let (path, only) = path.split_once('#').map_or((path.as_str(), None), |(p, o)| (p, Some(vec![o.to_string()])));
        let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy().to_string();
        let doc = if path.ends_with(".genga") { genga_core::file::load(path)?.doc } else { genga_io::import(path, &Default::default())?.doc };
        let e = genga_eval::Evaluator::new().eval(&doc, 1.0, genga_eval::Quality::Viewport);
        let b = Body::of(&doc, &e, only.as_deref());
        let t = std::time::Instant::now();
        let mut j = if a[1] == "network" { find(&b, &people, &mut |_| Ok(()))? } else { match person::shape(&b) { Ok(j) => j, Err(e) => { println!("== {name}: {e}"); continue } } };
        let found = t.elapsed();
        let (_, bvh) = surface(&b);
        let h = b.bounds.size().z;
        settle(&mut j, &b, h);
        let rig = match rig::build(&j, &bvh, &b.bounds, true) { Ok(r) => r, Err(e) => { println!("{name}: {e}"); continue } };
        println!("== {name}: {:?} + {:?}, sure {:.2}, front {:?}, symmetric {}, face {}, fingers {:?}, {:?}", found, t.elapsed() - found, j.sure, j.front, j.symmetric, j.face.is_some(), rig.fingers, rig.warnings);
        if let Some((on, o)) = doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Armature(_))) {
            let ObjectData::Armature(d) = &o.data else { unreachable!() };
            let real = doc.armature(d)?;
            let m = e.objects[on].matrix_world;
            let mut line = vec![];
            let mut sum = [(0.0, 0); 2];
            for (role, bone) in &real.humanoid {
                let mine = rig.armature.humanoid.get(role).map(|b| &rig.armature.bones[b]);
                let Some(mine) = mine else { continue };
                let k = role.contains("Thumb") || ["Index", "Middle", "Ring", "Little"].iter().any(|f| role.contains(f));
                let d = m.transform_point3(real.bones[bone].head).distance(rig.place.transform_point3(mine.head)) / h * 100.0;
                sum[k as usize].0 += d;
                sum[k as usize].1 += 1;
                if !k {
                    let v = (rig.place.transform_point3(mine.head) - m.transform_point3(real.bones[bone].head)) / h * 100.0;
                    line.push(format!("{role} {d:.1} ({:.0} {:.0} {:.0})", v.x, v.y, v.z))
                }
            }
            println!("   error in % of the height: {}", line.join(", "));
            println!("   mean: body {:.2}, fingers {:.2} ({})", sum[0].0 / sum[0].1.max(1) as f32, sum[1].0 / sum[1].1.max(1) as f32, sum[1].1);
        }
        if a[1] != "network" && std::env::var("BOTH").is_ok() {
            let mut n = find(&b, &people, &mut |_| Ok(()))?;
            settle(&mut n, &b, h);
            let far = |i: usize| Some(j.get(i)?.distance(n.get(i)?) / h * 100.0);
            let names = ["shoulder", "elbow", "wrist", "hip", "knee", "ankle"];
            println!("   from the network's, % of the height: {}", names.iter().enumerate().map(|(k, w)| format!("{w} {:.1} {:.1}", far(5 + 2 * k).unwrap_or(f32::NAN), far(6 + 2 * k).unwrap_or(f32::NAN))).collect::<Vec<_>>().join(", "));
        }
        let mut out = vec![];
        for t in [0.0f32, 0.7, 1.571, 3.1416] {
            let dir = Quat::from_rotation_z(t) * j.front;
            let eye = Eye::around(b.bounds.center(), dir.with_z(0.1), b.bounds.radius() * 0.85, glam::uvec2(560, 720), 0.3);
            let mut img = draw(&b, &eye, [60, 60, 66]).picture;
            for (n, bone) in &rig.armature.bones {
                let c = if n.starts_with("Left") { [255, 130, 40] } else if n.starts_with("Right") { [70, 160, 255] } else { [255, 255, 255] };
                let (p, q) = (eye.see(rig.place.transform_point3(bone.head)).truncate(), eye.see(rig.place.transform_point3(bone.tail)).truncate());
                line(&mut img, p, q, c, 1.2);
                dot(&mut img, p, 2.6, c);
            }
            out.push(img);
        }
        sheet(&out, 4).save(format!("{}/{}_{name}.png", a[2], a[1])).unwrap();
    }
    Ok(())
}
