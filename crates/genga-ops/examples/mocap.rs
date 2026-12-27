//! mocap <character file> <out folder> <walk|act> <fixed|pan|travel> [more parameters as JSON]
//!
//! Films a known motion, gives the film to motion.from_video and measures how far the result is off.
use genga_core::*;
use genga_eval::Skeleton;
use genga_ops::{Session, json};
use genga_vision::views::*;
use rayon::prelude::*;

const N: usize = 84;
const FPS: f32 = 24.0;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let (out, what, cam) = (std::path::PathBuf::from(&a[2]), a[3].as_str(), a[4].as_str());
    std::fs::create_dir_all(&out).unwrap();
    let mut s = if a[1].ends_with(".genga") { Session::open(&a[1])?.0 } else { let mut s = Session::new(); s.call("scene.clear", json!({}))?; s.call("file.import", json!({ "path": a[1] }))?; s };
    let meshes: Vec<String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_))).map(|(n, _)| n.clone()).collect();
    let rig = s.doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n.clone()).expect("a character with a skeleton");
    s.doc.scene_mut().fps = FPS;
    (s.doc.scene_mut().frame_start, s.doc.scene_mut().frame_end) = (1, N as i32);
    let ObjectData::Armature(data) = s.doc.object(&rig)?.data.clone() else { unreachable!() };
    let arm = s.doc.armature(&data)?.clone();
    let sk = Skeleton::new(&arm);
    let bone = |r: &str| arm.humanoid.get(r).and_then(|b| sk.find(b)).unwrap_or_else(|| panic!("no {r}"));
    let place = |b: usize| Vec3::from(sk.rest(b).translation);
    let legs = [["leftUpperLeg", "leftLowerLeg", "leftFoot"], ["rightUpperLeg", "rightLowerLeg", "rightFoot"]].map(|l| l.map(bone));
    let hips = bone("hips");
    let long = place(legs[0][0]).distance(place(legs[0][1])) + place(legs[0][1]).distance(place(legs[0][2]));
    let world = s.matrix_world(&rig)?;

    // ---- the motion
    let mut truth: Vec<Vec<Affine3A>> = vec![];
    let mut poses = vec![];
    let heading = if what == "walk" { 1.15f32 } else { 0.25 };
    let turn = Quat::from_rotation_z(heading);
    let ahead = turn * Vec3::NEG_Y;
    let (beat, step) = (0.52 * FPS, long * 0.72);
    for t in 0..N {
        let time = t as f32;
        s.call("pose.reset", json!({ "armature": rig }))?;
        let phase = time / beat * std::f32::consts::PI;
        let swing = phase.sin();
        let bones = if what == "walk" {
            json!({ "leftUpperArm": { "raise": 14, "forward": 28.0 * swing }, "rightUpperArm": { "raise": 14, "forward": -28.0 * swing }, "leftLowerArm": { "bend": 22.0 + 15.0 * swing }, "rightLowerArm": { "bend": 22.0 - 15.0 * swing }, "spine": { "turn": 5.0 * swing, "bend": 3 }, "head": { "turn": 12.0 * (time * 0.06).sin() } })
        } else {
            // wave with one arm, crouch, reach out with the other
            let up = ((time - 6.0) / 12.0).clamp(0.0, 1.0) * ((60.0 - time) / 12.0).clamp(0.0, 1.0);
            let up = up * up * (3.0 - 2.0 * up);
            json!({ "rightUpperArm": { "raise": 12.0 + 118.0 * up }, "rightLowerArm": { "bend": 10.0 + up * (50.0 + 30.0 * (time * 0.7).sin()) }, "leftUpperArm": { "raise": 15, "forward": 70.0 * ((time - 45.0) / 15.0).clamp(0.0, 1.0) }, "leftLowerArm": { "bend": 20 }, "head": { "turn": 30.0 * (time * 0.09).sin(), "bend": 8.0 * (time * 0.13).sin() }, "chest": { "turn": -14.0 * up } })
        };
        s.call("pose.set", json!({ "armature": rig, "bones": bones }))?;
        let mut pose = s.doc.object(&rig)?.pose.clone();
        let mut posed = sk.posed(&pose);
        let crouch = if what == "walk" { 0.02 + 0.012 * (2.0 * phase).cos() } else { 0.03 + 0.17 * ((time - 30.0) / 40.0 * std::f32::consts::PI).clamp(0.0, std::f32::consts::PI).sin() };
        let travel = if what == "walk" { ahead * step * (time / beat - 2.6) } else { Vec3::ZERO };
        let rest = place(hips);
        let shift = travel - Vec3::Z * crouch * long;
        // the whole body turns and moves with the hips
        let m = Affine3A::from_translation(rest + shift) * Affine3A::from_quat(turn) * Affine3A::from_translation(-rest) * posed[hips];
        sk.place(hips, m, &mut posed);
        for (i, l) in legs.iter().enumerate() {
            let home = rest + turn * (place(l[2]) - rest);
            let (at, pitch) = if what == "walk" {
                // each foot stands for one beat and swings for the next
                let c = time / beat + if i == 0 { 0.0 } else { 1.0 };
                let (n, f) = ((c / 2.0).floor() * 2.0, c.rem_euclid(2.0));
                let own = if i == 0 { 0.0 } else { -1.0 };
                let k = ((f - 1.0) / 1.0).clamp(0.0, 1.0);
                let k2 = k * k * (3.0 - 2.0 * k);
                let along = n + own + 0.5 + 2.0 * k2 - 2.6;
                let lift = (k * std::f32::consts::PI).sin();
                (home + ahead * step * along + Vec3::Z * lift * 0.14 * long, -25.0 * (k * std::f32::consts::TAU).sin() * if k < 0.5 { 1.0 } else { 0.6 })
            } else { (home, 0.0) };
            let foot = Affine3A::from_rotation_translation(Quat::from_axis_angle(turn * Vec3::X, -pitch.to_radians()) * turn * sk.rest(l[2]).to_scale_rotation_translation().1, at);
            // two bones by hand, so that the ankle comes exactly where it belongs
            let (h, l1, l2) = (Vec3::from(posed[l[0]].translation), place(l[0]).distance(place(l[1])), place(l[1]).distance(place(l[2])));
            let d = at - h;
            let far = d.length().min((l1 + l2) * 0.9995);
            let dir = d.normalize();
            let x = (l1 * l1 - l2 * l2 + far * far) / (2.0 * far);
            let f = (ahead - dir * ahead.dot(dir)).normalize();
            let knee = h + dir * x + f * (l1 * l1 - x * x).max(0.0).sqrt();
            for (b, from, to, rest_dir) in [(l[0], h, knee, place(l[1]) - place(l[0])), (l[1], knee, h + dir * far, place(l[2]) - place(l[1]))] {
                let base = turn * rest_dir;
                let q = Quat::from_rotation_arc(base.normalize(), (to - from).normalize()) * turn * sk.rest(b).to_scale_rotation_translation().1;
                sk.place(b, Affine3A::from_rotation_translation(q, from), &mut posed);
            }
            sk.place(l[2], Affine3A::from_rotation_translation(foot.to_scale_rotation_translation().1, h + dir * far), &mut posed);
        }
        for b in std::iter::once(hips).chain(legs.into_iter().flatten()) {
            let (l, q, _) = sk.channels(b, &posed[b], &posed);
            let p = pose.bones.entry(sk.name(b).to_string()).or_default();
            (p.location, p.rotation_quaternion, p.rotation_mode) = (l, q, RotationMode::Quaternion);
        }
        truth.push(sk.posed(&pose));
        poses.push(pose);
    }

    // ---- the film
    let centre = world.transform_point3(place(hips));
    let mut film_poses = vec![];
    for p in &poses {
        s.doc.object_mut(&rig)?.pose = p.clone();
        let e = s.eval();
        film_poses.push(Body::of(&s.doc, &e, Some(&meshes)));
    }
    let size = glam::uvec2(960, 540);
    let eye = |t: usize| {
        let who = world.transform_point3(Vec3::from(truth[t][hips].translation));
        let from = vec3(0.4, -4.4, 1.0) * long / 0.8;
        let (at, look) = match cam {
            "pan" => (centre + from, who),
            "travel" => (who.with_z(centre.z) + from, who.with_z(centre.z)),
            _ => (centre + from, centre),
        };
        let mut e = Eye::around(look - Vec3::Z * 0.05, at - look + Vec3::Z * 0.05, 1.0, size, 0.5);
        e.view = Affine3A::from_mat3_translation(Mat3::from(e.view.inverse().matrix3), at).inverse();
        e.focal = 960.0;
        e
    };
    let film = out.join(format!("{what}_{cam}.apng"));
    let frames: Vec<image::RgbaImage> = (0..N).into_par_iter().map(|t| {
        let e = eye(t);
        let mut v = draw(&film_poses[t], &e, [0, 0, 0]);
        // a tiled floor and a wall with stripes and spots
        for (x, y, p) in v.picture.enumerate_pixels_mut() {
            if v.depth[(y * size.x + x) as usize].is_finite() { continue }
            let (o, d) = e.ray(vec2(x as f32 + 0.5, y as f32 + 0.5));
            let floor = if d.z < -1e-4 { -o.z / d.z } else { f32::MAX };
            let wall = if d.y > 1e-4 { (5.0 - o.y) / d.y } else { f32::MAX };
            let q = o + d * floor.min(wall);
            let c = if floor < wall { let k = ((q.x * 2.0).floor() + (q.y * 2.0).floor()).rem_euclid(2.0); [120.0 + 34.0 * k, 110.0 + 30.0 * k, 100.0 + 26.0 * k] } else { let k = (q.x * 3.1).sin() * (q.z * 4.3).cos() + (q.x * 9.0 + q.z * 2.0).sin() * 0.4; [150.0 + 24.0 * k, 168.0 + 20.0 * k, 178.0 + 14.0 * k] };
            *p = image::Rgb(c.map(|c| c as u8));
        }
        image::DynamicImage::ImageRgb8(v.picture).to_rgba8()
    }).collect();
    let mut w = genga_video::VideoWriter::create(&film, &genga_video::VideoOptions { width: size.x, height: size.y, fps: FPS, quality: 18 }, None)?;
    for f in &frames { w.write(f)?; }
    w.finish()?;
    drop(frames);

    // ---- back again
    s.call("pose.reset", json!({ "armature": rig }))?;
    let mut call = json!({ "video": film, "character": rig, "picture": out.join(format!("{what}_{cam}.png")), "add_camera": true, "frame_start": 1 });
    if let Some(more) = a.get(5) { serde_json::from_str::<serde_json::Value>(more).unwrap().as_object().unwrap().iter().for_each(|(k, v)| call[k] = v.clone()) }
    let t = std::time::Instant::now();
    let r = s.call("motion.from_video", call)?;
    println!("{:.1} s\n{}\n{:?}", t.elapsed().as_secs_f32(), serde_json::to_string(&r.result).unwrap(), r.warnings);
    let mut got: Vec<Vec<Affine3A>> = vec![];
    for t in 0..N {
        let e = s.eval_at(1.0 + t as f32);
        got.push(e.objects[&*rig].bones.iter().map(|b| *b).collect());
    }
    let names = ["head", "leftUpperArm", "rightUpperArm", "leftLowerArm", "rightLowerArm", "leftHand", "rightHand", "leftUpperLeg", "rightUpperLeg", "leftLowerLeg", "rightLowerLeg", "leftFoot", "rightFoot"];
    let joints: Vec<usize> = names.iter().map(|n| bone(n)).collect();
    let at = |v: &[Vec<Affine3A>], t: usize, b: usize| Vec3::from(v[t][b].translation);
    // one turn about the vertical and one shift for the whole film
    let mean = |v: &[Vec<Affine3A>]| (0..N).flat_map(|t| joints.iter().map(move |b| (t, *b))).map(|(t, b)| at(v, t, b)).sum::<Vec3>() / (N * joints.len()) as f32;
    let (mg, mt) = (mean(&got), mean(&truth));
    let (mut c, mut d) = (0.0, 0.0);
    for t in 0..N { for b in &joints { let (p, q) = (at(&got, t, *b) - mg, at(&truth, t, *b) - mt); c += p.x * q.x + p.y * q.y; d += p.x * q.y - p.y * q.x } }
    let yaw = Quat::from_rotation_z(d.atan2(c));
    let (mut whole, mut own) = (vec![0.0; joints.len()], vec![0.0; joints.len()]);
    for t in 0..N {
        let hip = |v: &[Vec<Affine3A>]| (at(v, t, legs[0][0]) + at(v, t, legs[1][0])) / 2.0;
        for (k, b) in joints.iter().enumerate() {
            whole[k] += (yaw * (at(&got, t, *b) - mg)).distance(at(&truth, t, *b) - mt) / N as f32;
            own[k] += (yaw * (at(&got, t, *b) - hip(&got))).distance(at(&truth, t, *b) - hip(&truth)) / N as f32;
        }
    }
    // centimetres for a person of 1.7 m
    let cm = 100.0 * 0.82 / long;
    let avg = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32 * cm;
    println!("yaw {:.1} deg; joints off by {:.1} cm in the world, {:.1} cm from the hips", d.atan2(c).to_degrees(), avg(&whole), avg(&own));
    println!("{}", names.iter().zip(&own).map(|(n, e)| format!("{n} {:.1}", e * cm)).collect::<Vec<_>>().join(", "));
    // how much standing feet slide: the true ones do not move at all
    let mut slide = vec![];
    for l in &legs { for t in 1..N { if at(&truth, t, l[2]).distance(at(&truth, t - 1, l[2])) < 1e-4 { slide.push(at(&got, t, l[2]).distance(at(&got, t - 1, l[2])) * cm) } } }
    println!("feet that stand move {:.2} cm per frame", slide.iter().sum::<f32>() / slide.len().max(1) as f32);
    let path = |v: &[Vec<Affine3A>]| (at(v, N - 1, hips) - at(v, 0, hips)).length() * cm;
    println!("way of the hips: {:.0} cm, true {:.0} cm", path(&got), path(&truth));
    s.save(Some(&out.join(format!("{what}_{cam}.genga"))))?;
    Ok(())
}
