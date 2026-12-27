//! BVH motion capture files -> a skeleton with an action, to take the motion from.

use genga_core::*;

struct Part {
    name: String,
    parent: Option<usize>,
    offset: Vec3,
    channels: Vec<u8>,
    end: Option<Vec3>,
}

/// Read a BVH file. The armature and its action are named after `name`; lengths and axes stay as they are in the file.
pub fn read(text: &str, name: &str, fps: f32) -> Result<Doc> {
    let bad = |what: &str| Error::invalid(format!("this is not a readable BVH file: {what}"));
    let mut words = text.split_whitespace();
    let mut parts: Vec<Part> = vec![];
    let mut open: Vec<usize> = vec![];
    let mut in_end = false;
    let number = |w: Option<&str>| w.and_then(|w| w.parse::<f32>().ok()).filter(|x| x.is_finite()).ok_or_else(|| bad("a number is missing"));
    loop {
        match words.next().ok_or_else(|| bad("no MOTION part"))?.to_uppercase().as_str() {
            "HIERARCHY" | "{" => {}
            "ROOT" | "JOINT" => {
                let mut n = words.next().ok_or_else(|| bad("a joint has no name"))?.to_string();
                if parts.iter().any(|p| p.name == n) {
                    n = unique_name(&n, |n| parts.iter().any(|p| p.name == n));
                }
                parts.push(Part { name: n, parent: open.last().copied(), offset: Vec3::ZERO, channels: vec![], end: None });
                open.push(parts.len() - 1);
            }
            "END" => {
                words.next();
                in_end = true;
            }
            "OFFSET" => {
                let v = vec3(number(words.next())?, number(words.next())?, number(words.next())?);
                let p = open.last().and_then(|i| parts.get_mut(*i)).ok_or_else(|| bad("OFFSET outside a joint"))?;
                if in_end { p.end = Some(v) } else { p.offset = v }
            }
            "CHANNELS" => {
                let n = number(words.next())? as usize;
                let p = open.last().and_then(|i| parts.get_mut(*i)).ok_or_else(|| bad("CHANNELS outside a joint"))?;
                for _ in 0..n.min(9) {
                    let w = words.next().unwrap_or("").to_lowercase();
                    p.channels.push(match &*w { "xposition" => 0, "yposition" => 1, "zposition" => 2, "xrotation" => 3, "yrotation" => 4, "zrotation" => 5, _ => return Err(bad(&format!("unknown channel \"{w}\""))) });
                }
            }
            "}" => {
                if in_end { in_end = false } else { open.pop(); }
            }
            "MOTION" => break,
            w => return Err(bad(&format!("unexpected word \"{w}\""))),
        }
    }
    if parts.is_empty() {
        return Err(bad("no joints"));
    }
    let mut frames = 0;
    let mut time = 1.0 / 30.0;
    while let Some(w) = words.clone().next() {
        match w.to_uppercase().as_str() {
            "FRAMES:" => { words.next(); frames = number(words.next())? as usize }
            "FRAME" => { words.next(); words.next(); time = number(words.next())? }
            _ => break,
        }
    }
    let width: usize = parts.iter().map(|p| p.channels.len()).sum();
    let data: Vec<f32> = words.map_while(|w| w.parse().ok()).filter(|x: &f32| x.is_finite()).collect();
    let frames = frames.min(data.len() / width.max(1));
    if frames == 0 || time <= 0.0 {
        return Err(bad("it has no frames"));
    }

    let mut at: Vec<Vec3> = vec![];
    for p in &parts {
        at.push(p.parent.map_or(Vec3::ZERO, |i| at[i]) + p.offset);
    }
    let mut a = Armature::default();
    for (i, p) in parts.iter().enumerate() {
        // towards the child that goes on: for a pelvis or chest the one in the middle
        let children: Vec<Vec3> = parts.iter().zip(&at).filter(|(c, _)| c.parent == Some(i)).map(|(_, a)| *a).collect();
        let tail = match children[..] { [] => p.end.map(|e| at[i] + e), [one] => Some(one), _ => children.iter().copied().min_by(|a, b| (a.x - at[i].x).abs().total_cmp(&(b.x - at[i].x).abs())) };
        let long = p.offset.length().max(1e-3);
        let tail = tail.filter(|t| t.distance(at[i]) > 1e-4 * long).unwrap_or(at[i] + p.offset.normalize_or(Vec3::Y) * 0.3 * long);
        a.bones.insert(p.name.clone(), Bone { parent: p.parent.map(|i| parts[i].name.clone()), head: at[i], tail, ..Default::default() });
    }
    a.humanoid = super::body::roles_of(&a);
    let mut act = Action::default();
    let mut column = 0;
    for p in &parts {
        let rest = a.bones[&p.name].rest_rotation();
        let turns: Vec<(usize, u8)> = p.channels.iter().enumerate().filter(|c| *c.1 > 2).map(|(k, c)| (column + k, *c)).collect();
        let moves: Vec<(usize, u8)> = p.channels.iter().enumerate().filter(|c| *c.1 < 3).map(|(k, c)| (column + k, *c)).collect();
        column += p.channels.len();
        let mut curves: Vec<FCurve> = (0..4).map(|i| FCurve::new(format!("pose.bones[{}].rotation_quaternion", props::quote(&p.name)), i)).collect();
        let mut places: Vec<FCurve> = (0..3).map(|i| FCurve::new(format!("pose.bones[{}].location", props::quote(&p.name)), i)).collect();
        let mut last = Quat::IDENTITY;
        for f in 0..frames {
            let row = &data[f * width..];
            let frame = 1.0 + f as f32 * time * fps;
            let key = |v: f32| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(frame, v) };
            // the first channel is the outermost turn
            let r = turns.iter().fold(Quat::IDENTITY, |q, (k, c)| q * Quat::from_axis_angle([Vec3::X, Vec3::Y, Vec3::Z][*c as usize - 3], row[*k].to_radians()));
            let q = (rest.inverse() * r * rest).normalize();
            last = if q.dot(last) < 0.0 { -q } else { q };
            for (c, v) in curves.iter_mut().zip([last.w, last.x, last.y, last.z]) {
                c.keyframes.push(key(v));
            }
            if !moves.is_empty() {
                let mut v = p.offset;
                moves.iter().for_each(|(k, c)| v[*c as usize] = row[*k]);
                let local = rest.inverse() * (v - p.offset);
                places.iter_mut().zip(local.to_array()).for_each(|(c, v)| c.keyframes.push(key(v)));
            }
        }
        act.fcurves.extend(curves.into_iter().chain(if moves.is_empty() { vec![] } else { places }));
    }
    let mut doc = Doc::empty();
    doc.scene_mut().fps = fps;
    let data = doc.add_armature(name, a);
    let action = doc.add_action(name, act);
    let mut o = Object::new(ObjectData::Armature(data));
    o.animation.action = Some(action);
    doc.add_object(name, o);
    Ok(doc)
}
