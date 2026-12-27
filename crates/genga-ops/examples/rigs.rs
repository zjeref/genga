//! rigs <kind|-> <model> <out> [json]: asset.rig on a model; saves <out>.png (the skeleton), <out>_weights.png, <out>_poses.png, <out>.genga
//! and measures how much the hard parts and all edges stretch in the poses.
use genga_core::*;
use genga_ops::{Session, json};
use genga_vision::views::*;
use std::f32::consts::PI;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let mut s = Session::new();
    if a[2].ends_with(".genga") { s = Session::open(&a[2])?.0; } else { s.call("scene.clear", json!({}))?; s.call("file.import", json!({ "path": a[2] }))?; }
    let meshes: Vec<String> = s.doc.objects.iter().filter(|(n, o)| matches!(o.data, ObjectData::Mesh(_)) && *n != "Cube").map(|(n, _)| n.clone()).collect();
    if let Ok(t) = std::env::var("TURN") {
        s.call("object.transform", json!({ "objects": meshes, "rotation": [0, 0, t.parse::<f32>().unwrap()] }))?;
        s.call("object.apply", json!({ "objects": meshes, "rotation": true }))?;
    }
    let mut p: Value = a.get(4).map_or(json!({}), |x| serde_json::from_str(x).unwrap());
    if a[1] != "-" { p["kind"] = json!(a[1]); }
    if p.get("object").is_none() { p["object"] = json!(meshes); }
    p["replace"] = json!(true);
    p["picture"] = json!(format!("{}.png", a[3]));
    let t = std::time::Instant::now();
    let r = s.call("asset.rig", p)?;
    println!("{:.1} s {}\n{:?}", t.elapsed().as_secs_f32(), r.result, r.warnings);
    s.save(Some(std::path::Path::new(&format!("{}.genga", a[3]))))?;
    let Some(rig) = r.result["armature"].as_str().map(String::from) else { return Ok(()) };
    let e = s.eval();
    let rest = Body::of(&s.doc, &e, Some(&meshes));
    let place = Affine3A::from_mat4(s.doc.object(&rig)?.matrix_basis());
    let front = place.transform_vector3(Vec3::NEG_Y);
    if std::env::var("NEW").is_ok() { new_faces(&mut s, &a[2], &meshes, &rest, front, &format!("{}_new.png", a[3]))?; }
    let size = if rest.bounds.size().z > rest.bounds.size().y { glam::uvec2(620, 720) } else { glam::uvec2(720, 600) };
    // which bone holds what
    let mut out = vec![];
    let mut b = Body::of(&s.doc, &e, Some(&meshes));
    for p in &mut b.parts {
        let m = s.doc.mesh_of(&p.object)?;
        let rm = &e.objects[&*p.object].render_mesh.as_ref().unwrap();
        p.color = rm.vert_source.iter().map(|v| m.deform.of(*v as usize).iter().filter(|w| !m.vertex_groups[w.group as usize].starts_with("stiff.")).map(|w| { let mut r = Rng::new(m.vertex_groups[w.group as usize].bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64))); Vec3::from(color::hsv_to_rgb([r.f32(), 0.4 + 0.5 * r.f32(), 0.35 + 0.6 * r.f32()])) * w.weight }).sum()).collect();
        p.paint = p.paint.iter().map(|_| std::sync::Arc::new(genga_io::paint::Paint { color: Vec4::ONE, picture: None, vertex_colors: true })).collect();
    }
    for t in [0.45f32, 0.5 * PI, PI, 1.5 * PI] {
        let eye = Eye::around(rest.bounds.center(), (Quat::from_rotation_z(t) * front).with_z(0.12), rest.bounds.radius() * 0.95, size, 0.3);
        out.push(draw(&b, &eye, [70, 74, 84]).picture);
    }
    sheet(&out, 4).save(format!("{}_weights.png", a[3])).unwrap();
    let arm = s.doc.armature(&rig).or_else(|_| s.doc.armature(match &s.doc.object(&rig).unwrap().data { ObjectData::Armature(n) => n, _ => unreachable!() }))?.clone();
    // at most 4 bones for each vertex, together 1; toes in front of the toe joint, no shin in the foot
    let (mut most, mut off, mut toes, mut shin, mut tips) = (0usize, 0.0f32, 1.0f32, 0.0f32, 0usize);
    for n in &meshes {
        // a thing in the hand has no weights of its own
        if s.doc.object(n)?.parent_bone.is_some() { continue; }
        let to = place.inverse() * s.matrix_world(n)?;
        let m = s.doc.mesh_of(n)?;
        for v in 0..m.vert_count() {
            let d: Vec<(&str, f32)> = m.deform.of(v).iter().map(|w| (m.vertex_groups[w.group as usize].as_str(), w.weight)).filter(|w| !w.0.starts_with("stiff.") && arm.bones.contains_key(w.0)).collect();
            most = most.max(d.len());
            off = off.max((d.iter().map(|d| d.1).sum::<f32>() - 1.0).abs());
            let p = to.transform_point3(m.positions[v]);
            for side in ["Left", "Right"] {
                let (Some(f), Some(t)) = (arm.bones.get(&format!("{side}Foot")), arm.bones.get(&format!("{side}Toes"))) else { continue };
                let get = |b: &str| d.iter().find(|d| d.0 == format!("{side}{b}")).map_or(0.0, |d| d.1);
                if get("LowerLeg") + get("Foot") + get("Toes") < 0.5 || d.len() == 1 && get("Toes") == 0.0 && get("Foot") == 0.0 { continue; }
                let ahead = (t.tail - t.head).with_z(0.0).normalize();
                if p.z < 0.5 * f.head.z { shin = shin.max(get("LowerLeg")); }
                if (p - t.head).dot(ahead) > 0.0 && p.z < f.head.z { tips += 1; toes = toes.min(get("Toes")); }
            }
        }
    }
    println!("most bones on a vertex {most}, sums off by {off:.1e}; {tips} vertices in front of the toe joint, least Toes {toes:.2}; most LowerLeg below half the ankle {shin:.2}");
    // how far knees and elbows are from straight, and which way they point: knees to the front, elbows to the back
    for (a, m, e) in [("UpperLeg", "LowerLeg", "Foot"), ("UpperArm", "LowerArm", "Hand")] {
        for side in ["Left", "Right"] {
            let at = |b: &str| arm.bones.get(&format!("{side}{b}")).map(|b| b.head);
            let (Some(a), Some(k), Some(e)) = (at(a), at(m), at(e)) else { continue };
            let line = a + (e - a) * (k - a).dot(e - a) / (e - a).length_squared();
            println!("{side}{m}: {:.1} degrees from straight, {:.1} % of the limb to the front; from {a:.3} over {k:.3} to {e:.3}", (k - a).angle_between(e - k).to_degrees(), (line.y - k.y) / a.distance(e) * 100.0);
        }
    }
    // turns around the animal's or figure's left axis (nod), in degrees; the last number is a turn around Z
    let poses: Vec<Vec<(&str, f32, f32)>> = if !arm.humanoid.is_empty() {
        vec![
            vec![("LeftUpperLeg", -30.0, 0.0), ("LeftLowerLeg", 5.0, 0.0), ("RightUpperLeg", 22.0, 0.0), ("RightLowerLeg", 25.0, 0.0), ("RightFoot", 20.0, 0.0), ("LeftUpperArm", 25.0, 0.0), ("RightUpperArm", -25.0, 0.0), ("RightLowerArm", -30.0, 0.0), ("Spine", 0.0, 6.0)],
            vec![("RightUpperLeg", -45.0, 0.0), ("RightLowerLeg", 75.0, 0.0), ("LeftUpperArm", -60.0, 0.0), ("LeftLowerArm", -60.0, 0.0), ("Head", 0.0, 30.0), ("Chest", 0.0, 12.0)],
            vec![("LeftUpperLeg", -80.0, 0.0), ("RightUpperLeg", -80.0, 0.0), ("LeftLowerLeg", 90.0, 0.0), ("RightLowerLeg", 90.0, 0.0), ("Spine", 15.0, 0.0), ("Chest", 10.0, 0.0), ("Head", -20.0, 0.0), ("LeftUpperArm", -110.0, 0.0), ("RightUpperArm", 40.0, 0.0)],
        ]
    } else if !arm.bones.contains_key("upperarm.L") {
        // wind in the leaves, beating wings, a body that winds
        [(1.0f32, 0.0f32), (-1.0, 1.0), (0.4, 2.0)].iter().map(|(k, t)| arm.bones.keys().filter(|b| *b != "root" && *b != "pot").enumerate().map(|(i, b)| {
            let side = if b.ends_with(".R") { -1.0 } else { 1.0 };
            if b.starts_with("wing") { (b.as_str(), 0.0, 35.0 * k * side) } else { (b.as_str(), 14.0 * k * (i as f32 * 0.9 + t).cos(), 14.0 * k * (i as f32 * 0.7 + t).sin()) }
        }).collect()).collect()
    } else {
        vec![
            vec![("upperarm.L", -25.0, 0.0), ("forearm.L", 10.0, 0.0), ("upperarm.R", 25.0, 0.0), ("forearm.R", -30.0, 0.0), ("hand.R", 40.0, 0.0), ("thigh.L", 20.0, 0.0), ("thigh.R", -25.0, 0.0), ("shin.R", 10.0, 0.0), ("tail", 0.0, 15.0)],
            vec![("upperarm.L", 25.0, 0.0), ("forearm.L", -45.0, 0.0), ("hand.L", 60.0, 0.0), ("upperarm.R", -20.0, 0.0), ("thigh.L", -30.0, 0.0), ("shin.L", 35.0, 0.0), ("foot.L", -30.0, 0.0), ("thigh.R", 20.0, 0.0), ("tail1", 0.0, 25.0), ("neck", 0.0, 15.0), ("head", 0.0, 20.0)],
            vec![("neck", 40.0, 0.0), ("head", 25.0, 0.0), ("spine", 0.0, 12.0), ("spine1", 0.0, 12.0), ("tail", -40.0, 0.0), ("ear.L", 30.0, 0.0), ("ear.R", -30.0, 0.0)],
        ]
    };
    let (mut out, mut close) = (vec![], vec![]);
    let views = |s: &mut Session, out: &mut Vec<image::RgbImage>| { let e = s.eval(); let b = Body::of(&s.doc, &e, Some(&meshes)); for t in [0.45f32, 1.5] {
        let eye = Eye::around(rest.bounds.center(), (Quat::from_rotation_z(t) * front).with_z(0.12), rest.bounds.radius() * 0.98, size, 0.3);
        out.push(draw(&b, &eye, [70, 74, 84]).picture);
    } };
    views(&mut s, &mut out);
    let before: Vec<Mesh> = meshes.iter().map(|m| (*e.objects[&**m].mesh.clone().unwrap()).clone()).collect();
    for p in &poses {
        let o = s.doc.object_mut(&rig)?;
        o.pose = Default::default();
        for (n, x, z) in p.iter().filter(|p| arm.bones.contains_key(p.0)) {
            // a turn in the space of the skeleton, carried into the bone's own axes
            let rest = arm.bones[*n].rest_rotation();
            let q = Quat::from_rotation_z(z.to_radians()) * Quat::from_rotation_x(x.to_radians());
            let b = o.pose.bones.entry(n.to_string()).or_default();
            b.rotation_mode = RotationMode::Quaternion;
            b.rotation_quaternion = rest.inverse() * q * rest;
        }
        views(&mut s, &mut out);
        let e = s.eval();
        // the legs from near, front and back
        let b = Body::of(&s.doc, &e, Some(&meshes));
        for t in [0.3f32, PI - 0.5] {
            let c = rest.bounds.center().with_z(rest.bounds.min.z + rest.bounds.size().z * 0.24);
            let eye = Eye::around(c, (Quat::from_rotation_z(t) * front).with_z(0.05), rest.bounds.radius() * 0.42, size, 0.3);
            close.push(draw(&b, &eye, [70, 74, 84]).picture);
        }
        let mut none = 0;
        let (mut hard, mut all): (Vec<f32>, Vec<f32>) = (vec![], vec![]);
        for (n, old) in meshes.iter().zip(&before) {
            let (m, new) = (s.doc.mesh_of(n)?, e.objects[&**n].mesh.clone().unwrap());
            for ed in m.edges.iter() {
                let l = |m: &Mesh| m.positions[ed[0] as usize].distance(m.positions[ed[1] as usize]);
                if l(old) < 1e-6 { none += 1; continue; }
                let k = (l(&new) / l(old) - 1.0).abs();
                all.push(k);
                let whole = |v: u32| { let w = m.deform.of(v as usize); let w: Vec<_> = w.iter().filter(|w| !m.vertex_groups[w.group as usize].starts_with("stiff.")).collect(); (w.len() == 1).then(|| w[0].group) };
                if whole(ed[0]).is_some() && whole(ed[0]) == whole(ed[1]) { hard.push(k); }
            }
        }
        all.sort_by(f32::total_cmp);
        println!("{none} without length; edges on one bone {} of {}, worst change {:.4} %; all edges: median {:.2} %, 99 of 100 below {:.0} %, worst {:.0} %", hard.len(), all.len(), hard.iter().fold(0.0f32, |a, b| a.max(*b)) * 100.0, all[all.len() / 2] * 100.0, all[all.len() * 99 / 100] * 100.0, all.last().unwrap() * 100.0);
    }
    sheet(&out, 4).save(format!("{}_poses.png", a[3])).unwrap();
    // arms out, arms up, a long step: the armpits and the skirt from near
    if arm.bones.contains_key("LeftUpperArm") {
        let mut near = vec![];
        for (up, step) in [(0.0f32, 0.0f32), (1.2, 0.0), (0.0, 38.0)] {
            let o = s.doc.object_mut(&rig)?;
            o.pose = Default::default();
            let mut turns = vec![("LeftUpperLeg", Quat::from_rotation_x(step.to_radians())), ("RightUpperLeg", Quat::from_rotation_x(-step.to_radians()))];
            for (n, x) in [("LeftUpperArm", 1.0), ("RightUpperArm", -1.0f32)] { if step == 0.0 { let b = &arm.bones[n]; turns.push((n, Quat::from_rotation_arc((b.tail - b.head).normalize(), vec3(x * up.cos(), 0.0, up.sin())))); } }
            for (n, q) in turns {
                let rest = arm.bones[n].rest_rotation();
                let b = o.pose.bones.entry(n.to_string()).or_default();
                b.rotation_mode = RotationMode::Quaternion;
                b.rotation_quaternion = rest.inverse() * q * rest;
            }
            let e = s.eval();
            let b = Body::of(&s.doc, &e, Some(&meshes));
            for t in if step == 0.0 { [0.35f32, PI - 0.35] } else { [PI - 0.4, PI + 0.4] } {
                let c = rest.bounds.center().with_z(rest.bounds.min.z + rest.bounds.size().z * if step == 0.0 { 0.55 } else { 0.32 });
                let eye = Eye::around(c, (Quat::from_rotation_z(t) * front).with_z(0.05), rest.bounds.radius() * 0.42, size, 0.3);
                near.push(draw(&b, &eye, [70, 74, 84]).picture);
            }
        }
        sheet(&near, 6).save(format!("{}_near.png", a[3])).unwrap();
    }
    sheet(&close, 4).save(format!("{}_close.png", a[3])).unwrap();
    Ok(())
}
/// What was made: grey = faces of the model as it came, red = faces that look out, blue = their back sides.
fn new_faces(s: &mut Session, from: &str, meshes: &[String], rest: &Body, front: Vec3, to: &str) -> Result<()> {
    let old = Session::open(from)?.0;
    let key = |p: Vec3| p.to_array().map(|x| (x * 2e4).round() as i32);
    let mut known = std::collections::HashSet::new();
    let mut b = Body { parts: vec![], bounds: rest.bounds };
    for n in meshes {
        if s.doc.object(n)?.parent_bone.is_some() { continue; }
        let t = s.matrix_world(n)?;
        let (m, o) = (s.doc.mesh_of(n)?, old.doc.mesh_of(n)?);
        (0..o.face_count()).for_each(|f| { known.insert(key(o.face_center(f))); });
        let mut p = Part { object: n.as_str().into(), at: vec![], normal: vec![], uv: vec![], color: vec![], tris: vec![], slot: vec![], paint: vec![std::sync::Arc::new(genga_io::paint::Paint { color: Vec4::ONE, picture: None, vertex_colors: true })] };
        for f in 0..m.face_count() {
            let v = m.face_verts(f);
            let n = p.at.len() as u32;
            let c = if known.contains(&key(m.face_center(f))) { vec3(0.3, 0.3, 0.3) } else { vec3(0.7, 0.05, 0.05) };
            for q in v { p.at.push(t.transform_point3(m.positions[*q as usize])); p.normal.push(m.face_normal_raw(f).normalize_or(Vec3::Z)); p.uv.push(Vec2::ZERO); p.color.push(c); }
            for k in 1..v.len() as u32 - 1 { p.tris.push([n, n + k, n + k + 1]); p.slot.push(0); }
        }
        b.parts.push(p);
    }
    // where the pictures say metal (red) or grey (blue)
    let e = s.eval();
    let mut c = Body::of(&s.doc, &e, Some(meshes));
    c.parts.retain(|p| s.doc.object(&p.object).is_ok_and(|o| o.parent_bone.is_none()));
    for p in &mut c.parts {
        let o = s.doc.object(&p.object)?;
        let m = s.doc.mesh_of(&p.object)?;
        for (i, q) in p.paint.iter_mut().enumerate() {
            let name = o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten()).unwrap_or_default();
            let l = genga_io::paint::level(&s.doc, &name, "Metallic", 1024);
            let old = q.picture.clone();
            let mut n = genga_io::paint::Paint::default();
            n.picture = Some(image::RgbaImage::from_fn(1024, 1024, |x, y| {
                let uv = vec2((x as f32 + 0.5) / 1024.0, 1.0 - (y as f32 + 0.5) / 1024.0);
                let c = old.as_ref().map_or([0; 3], |o| { let p = o.get_pixel(x * o.width() / 1024, y * o.height() / 1024).0; [p[0], p[1], p[2]] });
                let (hi, lo) = (*c.iter().max().unwrap() as f32, *c.iter().min().unwrap() as f32);
                let g = hi > 10.0 && (hi - lo) / hi < 0.25;
                image::Rgba([(l.at(uv) * 255.0) as u8, 40, if g { 220 } else { 40 }, 255])
            }).into());
            *q = std::sync::Arc::new(n);
        }
    }
    let mut out = vec![];
    for t in [0.0f32, PI] {
        let eye = Eye::around(rest.bounds.center().with_x(0.0), (Quat::from_rotation_z(t) * front).with_z(0.05), rest.bounds.size().z * 0.6, glam::uvec2(900, 900), 0.3);
        out.push(draw(&c, &eye, [70, 74, 84]).picture);
    }
    sheet(&out, 2).save(to.replace("_new", "_metal")).unwrap();
    let mut out = vec![];
    for (t, z) in [(0.0f32, 0.72f32), (0.6, 0.72), (PI, 0.72), (0.0, 0.25), (0.6, 0.25), (PI - 0.4, 0.25)] {
        let c = rest.bounds.center().with_z(rest.bounds.min.z + rest.bounds.size().z * z).with_x(0.0);
        let eye = Eye::around(c, (Quat::from_rotation_z(t) * front).with_z(0.05), rest.bounds.size().z * 0.3, glam::uvec2(620, 620), 0.3);
        out.push(draw(&b, &eye, [70, 74, 84]).picture);
    }
    sheet(&out, 3).save(to).unwrap();
    Ok(())
}
