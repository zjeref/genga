//! BVH: a skeleton and its motion as text. What motion capture is traded in.

use crate::{stage::*, *};
use genga_eval::Sample;
use std::collections::HashMap;
use std::io::Write;

struct Joint {
    name: String,
    parent: Option<usize>,
    offset: Vec3,
    /// 0..3 = X, Y, Z position, 3..6 = X, Y, Z rotation, in the order of the file
    channels: Vec<u8>,
    /// first column in the motion table
    at: usize,
    ends: Vec<Vec3>,
}
struct Motion {
    joints: Vec<Joint>,
    width: usize,
    step: f32,
    table: Vec<f32>,
}
impl Motion {
    fn frames(&self) -> usize {
        if self.width == 0 { 0 } else { self.table.len() / self.width }
    }
    fn pose(&self, joint: usize, frame: usize) -> (Vec3, Quat) {
        let j = &self.joints[joint];
        let row = &self.table[frame * self.width + j.at..];
        let (mut p, mut q) = (j.offset, Quat::IDENTITY);
        for (c, v) in j.channels.iter().zip(row) {
            match c {
                // a position replaces the offset
                0..3 => p[*c as usize] = *v,
                _ => q *= Quat::from_axis_angle(Vec3::AXES[*c as usize - 3], v.to_radians()),
            }
        }
        (p, q.normalize())
    }
    fn local(&self, joint: usize, seconds: f32) -> Mat4 {
        let last = self.frames() - 1;
        let f = (seconds / self.step).clamp(0.0, last as f32);
        let i = (f.floor() as usize).min(last);
        let u = f - i as f32;
        let (p, q) = self.pose(joint, i);
        if u < 1e-3 || i == last {
            return Mat4::from_rotation_translation(q, p);
        }
        let (p2, q2) = self.pose(joint, i + 1);
        Mat4::from_rotation_translation(q.slerp(q2, u), p.lerp(p2, u))
    }
}

fn read(bytes: &[u8]) -> Result<Motion> {
    let mut lines = bytes.split(|c| *c == b'\n' || *c == b'\r').filter(|l| !l.trim_ascii().is_empty());
    let mut m = Motion { joints: vec![], width: 0, step: 1.0 / 30.0, table: vec![] };
    // what the open braces belong to; `None` = an end site
    let mut open: Vec<Option<usize>> = vec![];
    let mut next: Option<Option<usize>> = None;
    let bad = |what: &str| Error::invalid(format!("not a readable BVH file: {what}"));
    if !lines.next().is_some_and(|l| l.trim_ascii().strip_prefix(b"\xef\xbb\xbf").unwrap_or(l.trim_ascii()).eq_ignore_ascii_case(b"HIERARCHY")) {
        return Err(bad("it does not start with HIERARCHY"));
    }
    let vector = |l: &mut &[u8]| -> Result<Vec3> {
        let mut n = || text::next_f32(l).filter(|v| v.is_finite()).ok_or_else(|| bad("an OFFSET needs three numbers"));
        Ok(vec3(n()?, n()?, n()?))
    };
    let mut found = false;
    for line in lines.by_ref() {
        let mut l = line;
        // several words may share a line
        loop {
            let w = text::word(&mut l).to_ascii_uppercase();
            match &*w {
                b"" => break,
                b"ROOT" | b"JOINT" => {
                    let name = text::name(l);
                    let name = name.trim_end_matches('{').trim();
                    if l.contains(&b'{') {
                        l = b"{";
                    } else {
                        l = b"";
                    }
                    let parent = open.last().copied().flatten();
                    m.joints.push(Joint { name: name.to_string(), parent, offset: Vec3::ZERO, channels: vec![], at: 0, ends: vec![] });
                    next = Some(Some(m.joints.len() - 1));
                    if m.joints.len() > 20_000 {
                        return Err(bad("more than 20000 joints"));
                    }
                }
                b"END" => {
                    text::word(&mut l);
                    next = Some(None);
                }
                b"{" => open.push(next.take().ok_or_else(|| bad("a \"{\" that belongs to nothing"))?),
                b"}" => drop(open.pop().ok_or_else(|| bad("a \"}\" too many"))?),
                b"OFFSET" => {
                    let v = vector(&mut l)?;
                    match open.last() {
                        Some(Some(j)) => m.joints[*j].offset = v,
                        Some(None) => {
                            if let Some(j) = open.iter().rev().find_map(|o| *o) {
                                m.joints[j].ends.push(v);
                            }
                        }
                        None => return Err(bad("an OFFSET outside of a joint")),
                    }
                }
                b"CHANNELS" => {
                    let Some(Some(j)) = open.last().copied() else { return Err(bad("CHANNELS outside of a joint")) };
                    let n = text::next_f32(&mut l).unwrap_or(0.0) as usize;
                    let j = &mut m.joints[j];
                    j.at = m.width;
                    for _ in 0..n.min(64) {
                        let w = text::word(&mut l).to_ascii_lowercase();
                        let axis = match w.first() {
                            Some(b'x') => 0,
                            Some(b'y') => 1,
                            Some(b'z') => 2,
                            _ => return Err(bad(&format!("unknown channel \"{}\"", shorten(&text::name(&w))))),
                        };
                        j.channels.push(if w.ends_with(b"position") { axis } else { axis + 3 });
                    }
                    m.width += j.channels.len();
                }
                b"MOTION" => {
                    found = true;
                    break;
                }
                _ => return Err(bad(&format!("unexpected word \"{}\"", shorten(&text::name(&w))))),
            }
        }
        if found {
            break;
        }
    }
    if m.joints.is_empty() {
        return Err(bad("no joints"));
    }
    let mut promised = usize::MAX;
    for line in lines {
        let mut l = line.trim_ascii();
        let head = l.to_ascii_lowercase();
        if head.starts_with(b"frames") {
            promised = l.split(|c| *c == b':').nth(1).and_then(|w| text::next_f32(&mut &*w)).map_or(promised, |n| n as usize);
        } else if head.starts_with(b"frame time") {
            let t = l.split(|c| *c == b':').nth(1).and_then(|w| text::next_f32(&mut &*w)).unwrap_or(0.0);
            if t.is_finite() && t > 1e-5 {
                m.step = t;
            }
        } else {
            while let Some(v) = text::next_f32(&mut l) {
                m.table.push(if v.is_finite() { v } else { 0.0 });
            }
        }
    }
    let n = m.frames().min(promised);
    m.table.truncate(n * m.width);
    Ok(m)
}

pub fn import(path: &Path, o: &ImportOptions, fps: f32) -> Result<Imported> {
    let m = read(&read_file(path)?)?;
    let mut warnings = vec![];
    let frames = m.frames();
    if frames == 0 {
        warnings.push("the file has a skeleton but no motion".into());
    }
    // where the joints are at some frames, to see which way is up and how big a person is
    let places = |f: usize| {
        let mut w: Vec<Mat4> = vec![];
        for (i, j) in m.joints.iter().enumerate() {
            let (p, q) = if frames == 0 { (j.offset, Quat::IDENTITY) } else { m.pose(i, f) };
            w.push(j.parent.map_or(Mat4::IDENTITY, |p| w[p]) * Mat4::from_rotation_translation(q, p));
        }
        w.into_iter().map(|m| m.w_axis.truncate()).collect::<Vec<_>>()
    };
    let names: Vec<&str> = m.joints.iter().map(|j| &*j.name).collect();
    let human = human::guess(&names, |i| m.joints[i].parent);
    let looks: Vec<Vec<Vec3>> = (0..9).map(|k| places((frames.saturating_sub(1)) * k / 8)).collect();
    let z_up = match (human.get("hips"), human.get("head").or(human.get("neck"))) {
        (Some(a), Some(b)) => looks.iter().filter(|p| (p[*b] - p[*a]).normalize_or_zero().z > 0.7).count() > 4,
        _ => false,
    };
    let natural = {
        // units are not in the file: a person is between 1 and 2.5 metres tall
        let tall = looks.iter().map(|p| Aabb::from_points(p).size().max_element()).fold(0.0, f32::max);
        let fits = |u: &f32| (1.0..2.5).contains(&(tall * u));
        // metres, centimetres, inches, the unit of the CMU recordings, millimetres
        [1.0, 0.01, 0.0254, 0.056444, 0.001, 0.1].into_iter().find(fits).unwrap_or(if tall > 10.0 { 0.01 } else { 1.0 })
    };
    let axes = if z_up { Mat3::IDENTITY } else { Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::NEG_Y) };
    let nodes = m.joints.iter().map(|j| {
        let at = Mat4::from_translation(j.offset);
        let mut n = Part::new(if j.name.is_empty() { "Bone" } else { &j.name }, j.parent, What::Joint, at);
        n.tip = j.ends.first().copied().filter(|v| v.length() > 0.0);
        n
    }).collect();
    let seconds = m.step * frames.saturating_sub(1) as f32;
    let clips = if frames == 0 { vec![] } else {
        vec![Clip { name: stem(path), start: 0.0, end: seconds, nodes: (0..m.joints.len()).collect(), at: Box::new(|j, t| m.local(j, t)), weights: vec![] }]
    };
    let mut out = Imported { warnings, ..Default::default() };
    out.info.insert("frames".into(), json!(frames));
    out.info.insert("frames_per_second".into(), json!((1.0 / m.step as f64 * 1000.0).round() / 1000.0));
    let stage = Stage { nodes, shapes: vec![], clips, to_genga: Mat4::from_mat3(axes * scale_or(o, natural)), fps, label: stem(path), out };
    Ok(stage.build())
}

/// Write one armature with the motion of the scene: Y up, centimetres.
pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut warnings = vec![];
    let wanted: IndexSet<String> = if o.objects.is_empty() { doc.objects.keys().cloned().collect() } else { o.objects.iter().flat_map(|n| doc.with_descendants(n)).collect() };
    let mut rigs: Vec<&String> = wanted.iter().filter(|n| matches!(doc.objects[*n].data, ObjectData::Armature(_))).collect();
    if rigs.is_empty() {
        // a body was named: take the skeleton that moves it
        let of = |o: &Object| o.modifiers.iter().find_map(|m| if let ModifierKind::Armature { object, .. } = &m.kind { object.clone() } else { None });
        let found: IndexSet<String> = wanted.iter().filter_map(|n| of(&doc.objects[n])).collect();
        rigs = found.iter().filter_map(|n| doc.objects.get_key_value(n).map(|k| k.0)).collect();
    }
    let Some(rig) = rigs.first() else {
        return Err(Error::invalid("a BVH file holds a skeleton and its motion, and there is no armature to export. Pass \"objects\": [the armature]"));
    };
    if rigs.len() > 1 {
        warnings.push(format!("a BVH file holds one skeleton; only \"{rig}\" was written"));
    }
    let ObjectData::Armature(data) = &doc.objects[*rig].data else { unreachable!("filtered above") };
    let a = doc.armature(data)?;
    if a.bones.is_empty() {
        return Err(Error::invalid(format!("the armature \"{rig}\" has no bones")));
    }
    let s = &doc.scene;
    let frames: Vec<f32> = if o.animations { (s.frame_start..=s.frame_end.max(s.frame_start)).map(|f| f as f32).collect() } else { vec![s.frame_current] };
    let samples = Evaluator::new().range(doc, &[rig], &frames)?.remove(0);

    let to_file = Mat3::from_cols(Vec3::X, Vec3::NEG_Z, Vec3::Y);
    let turn = Quat::from_mat3(&to_file);
    // names are single words in this format
    let mut taken = IndexSet::new();
    let names: Vec<String> = a.bones.keys().map(|n| {
        let n = unique_name(&n.split_whitespace().collect::<Vec<_>>().join("_"), |x| taken.contains(x));
        taken.insert(n.clone());
        n
    }).collect();
    let parent: Vec<Option<usize>> = a.bones.values().map(|b| b.parent.as_ref().and_then(|p| a.bones.get_index_of(p))).collect();
    let children = |of: Option<usize>| (0..parent.len()).filter(|i| parent[*i] == of).collect::<Vec<_>>();
    let roots = children(None);
    if roots.len() > 1 {
        warnings.push(format!("the skeleton has {} separate chains; they are written as {0} roots, which some programs do not read", roots.len()));
    }
    let unit = 100.0;
    let world = |s: &Sample| Mat4::from(s.matrix_world);
    // sizes of the armature object go into the lengths
    let size = scale_of(&world(&samples[0]));
    let mut out: Vec<u8> = b"HIERARCHY\n".to_vec();
    let mut order: Vec<usize> = vec![];
    let line = |out: &mut Vec<u8>, depth: usize, s: String| writeln!(out, "{}{s}", "\t".repeat(depth)).expect("into memory");
    let point = |v: Vec3| {
        let v = to_file * v * size * unit;
        format!("OFFSET {:.6} {:.6} {:.6}", v.x + 0.0, v.y + 0.0, v.z + 0.0)
    };
    enum Step {
        Open(usize, usize),
        Close(usize),
    }
    let mut todo: Vec<Step> = roots.iter().rev().map(|r| Step::Open(*r, 0)).collect();
    while let Some(step) = todo.pop() {
        let (i, d) = match step {
            Step::Open(i, d) => (i, d),
            Step::Close(d) => {
                line(&mut out, d, "}".into());
                continue;
            }
        };
        order.push(i);
        let b = &a.bones[i];
        line(&mut out, d, format!("{} {}", if parent[i].is_none() { "ROOT" } else { "JOINT" }, names[i]));
        line(&mut out, d, "{".into());
        line(&mut out, d + 1, point(b.head - parent[i].map_or(Vec3::ZERO, |p| a.bones[p].head)));
        line(&mut out, d + 1, if parent[i].is_none() { "CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation" } else { "CHANNELS 3 Zrotation Xrotation Yrotation" }.into());
        let kids = children(Some(i));
        if kids.is_empty() {
            line(&mut out, d + 1, "End Site".into());
            line(&mut out, d + 1, "{".into());
            line(&mut out, d + 2, point(b.tail - b.head));
            line(&mut out, d + 1, "}".into());
        }
        todo.push(Step::Close(d));
        todo.extend(kids.into_iter().rev().map(|k| Step::Open(k, d + 1)));
    }
    let step = 1.0 / s.fps as f64;
    write!(out, "MOTION\nFrames: {}\nFrame Time: {step:.8}\n", samples.len()).expect("into memory");
    let rest: Vec<Quat> = a.bones.values().map(|b| b.rest_rotation()).collect();
    let mut last: HashMap<usize, Vec3> = HashMap::new();
    let mut stretched = 0.0f32;
    for s in &samples {
        let w = world(s);
        let (r, place) = (turn_of(&w), w);
        // how far each bone has turned from its rest pose, in the world
        let turned: Vec<Quat> = s.bones.iter().zip(&rest).map(|(m, q)| r * turn_of(&Mat4::from(*m)) * q.inverse()).collect();
        for &i in &order {
            let up = parent[i].map_or(Quat::IDENTITY, |p| turned[p]);
            let q = turn * (up.inverse() * turned[i]) * turn.inverse();
            // Z, X, Y one after the other: the order MotionBuilder and most libraries use
            let e = quat_to_euler_near(q, RotationMode::Yxz, last.get(&i).copied().unwrap_or(Vec3::ZERO));
            last.insert(i, e);
            if parent[i].is_none() {
                let p = to_file * place.transform_point3(Vec3::from(s.bones[i].translation)) * unit;
                write!(out, "{:.5} {:.5} {:.5} ", p.x, p.y, p.z).expect("into memory");
            } else {
                let b = &a.bones[i];
                let p = parent[i].expect("not a root");
                let want = (b.head - a.bones[p].head).length();
                stretched = stretched.max(((s.bones[i].translation - s.bones[p].translation).length() - want).abs());
            }
            let e = e.map(f32::to_degrees);
            write!(out, "{:.5} {:.5} {:.5} ", e.z, e.x, e.y).expect("into memory");
        }
        out.pop();
        out.push(b'\n');
    }
    if stretched > 0.005 {
        warnings.push(format!("some bones move away from their parents by up to {:.0} cm; BVH bones only turn, so this is lost", stretched * 100.0));
    }
    write_file(path, &out)?;
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = "HIERARCHY\nROOT Hips\n{\n OFFSET 0 0 0\n CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n JOINT Spine\n {\n  OFFSET 0 60 0\n  CHANNELS 3 Zrotation Xrotation Yrotation\n  JOINT My Hand {\n   OFFSET 50 0 0\n   CHANNELS 3 Zrotation Xrotation Yrotation\n   End Site\n   {\n    OFFSET 40 0 0\n   }\n  }\n }\n}\nMOTION\nFrames: 3\nFrame Time: 0.0416667\n0 90 0 0 0 0 0 0 0 0 0 0\n10 90 0 90 0 0 0 0 0 0 0 0\n10 90 0 0 30 20 0 0 0 0 0 90\n";

    fn heads(doc: &Doc, frames: &[f32]) -> Vec<Vec<Vec3>> {
        let rig = doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).unwrap().0.clone();
        let s = Evaluator::new().range(doc, &[&rig], frames).unwrap().remove(0);
        s.iter().map(|s| s.bones.iter().map(|b| s.matrix_world.transform_point3(b.translation.into())).collect()).collect()
    }
    #[test]
    fn joints_go_where_the_file_says_and_come_back() {
        let d = std::env::temp_dir().join(format!("genga-bvh-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("walk.bvh");
        std::fs::write(&p, SMALL).unwrap();
        let centimetres = ImportOptions { scale: 0.01, ..Default::default() };
        let r = crate::import(&p, &centimetres).unwrap();
        let a = r.doc.armatures.values().next().unwrap();
        assert_eq!(a.bones.keys().collect::<Vec<_>>(), ["Hips", "Spine", "My Hand"]);
        assert!(a.bones["My Hand"].tail.abs_diff_eq(vec3(0.9, 0.0, 0.6), 1e-5), "{}", a.bones["My Hand"].tail);
        assert_eq!((r.doc.scene.frame_start, r.doc.scene.frame_end), (1, 3));
        let h = heads(&r.doc, &[1.0, 2.0, 3.0]);
        let near = |a: Vec3, b: Vec3| assert!(a.abs_diff_eq(b, 1e-4), "{a} is not {b}");
        near(h[0][2], vec3(0.5, 0.0, 1.5));
        // a quarter turn around the file's Z: up goes to -X
        near(h[1][1], vec3(-0.5, 0.0, 0.9));
        near(h[1][2], vec3(-0.5, 0.0, 1.4));
        let q = Quat::from_rotation_x(30f32.to_radians()) * Quat::from_rotation_y(20f32.to_radians());
        let v = vec3(0.1, 0.9, 0.0) + q * vec3(0.5, 0.6, 0.0);
        near(h[2][2], vec3(v.x, -v.z, v.y));

        let out = d.join("back.bvh");
        assert!(crate::export(&out, &r.doc, &ExportOptions { animations: true, ..Default::default() }).unwrap().is_empty());
        let again = crate::import(&out, &centimetres).unwrap();
        for (a, b) in h.iter().flatten().zip(heads(&again.doc, &[1.0, 2.0, 3.0]).iter().flatten()) {
            near(*a, *b);
        }
        for bad in ["", "HIERARCHY", "HIERARCHY\nROOT a\n{\nOFFSET 1 2", "HIERARCHY\n}", "HIERARCHY\nROOT a\n{\nCHANNELS 1 Wrotation\n}\n"] {
            std::fs::write(&p, bad).unwrap();
            assert!(crate::import(&p, &ImportOptions::default()).unwrap_err().to_string().contains("BVH"), "{bad:?}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
