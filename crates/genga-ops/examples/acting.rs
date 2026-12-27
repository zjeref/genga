//! Looks at acting while working on it: runs operators, then draws one character frame by frame from
//! the side and the front, without the graphics card.
//!
//! kc run -p genga-ops --example acting -- ops.json out.png [who=Name] [frames=1:49:4 | count=12] [views=side,front] [cell=180] [cols=12]
use genga_core::{preview::*, *};
use genga_ops::Session;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(&format!("{k}="))).map(String::from);
    let mut s = Session::new();
    let saved = args[0].ends_with(".genga");
    s.call(if saved { "file.open" } else { "file.new" }, if saved { json!({ "path": args[0] }) } else { json!({ "empty": true }) }).unwrap();
    let ops: Vec<Value> = if saved { vec![] } else { serde_json_from(&std::fs::read_to_string(&args[0]).expect("ops file")) };
    for (i, o) in ops.into_iter().enumerate() {
        let mut o = o.as_object().unwrap().clone();
        let op = o.remove("op").unwrap().as_str().unwrap().to_string();
        let t = std::time::Instant::now();
        if op == "frames" {
            drawn(&mut s, &o).unwrap_or_else(|e| { println!("step {} frames: {e}", i + 1); std::process::exit(1) });
            continue;
        }
        if op == "serve" {
            serve(&s, o["character"].as_str().unwrap_or("")).unwrap();
            continue;
        }
        if op == "stick" {
            stick(&mut s, &o).unwrap_or_else(|e| { println!("step {} stick: {e}", i + 1); std::process::exit(1) });
            continue;
        }
        if op == "swing" {
            // {"op": "swing", "character", "bones": "Skirt", "only": ["1_", ..], "stiffness", "drag", "gravity"}: other settings for springs
            // that a character has already; what they must not go through stays
            let who = o["character"].as_str().unwrap_or("");
            let n = match &s.doc.object(who).unwrap().data { ObjectData::Armature(n) => n.clone(), _ => panic!("{who} has no bones") };
            let only: Vec<String> = o.get("only").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|x| x.as_str()).map(|x| format!("{}{x}", o["bones"].as_str().unwrap())).collect();
            let at_x: std::collections::HashMap<String, f32> = s.doc.armature(&n).unwrap().bones.iter().map(|(k, b)| (k.clone(), b.tail.x)).collect();
            for c in s.doc.armature_mut(&n).unwrap().springs.iter_mut().filter(|c| if only.is_empty() { c.bones[0].starts_with(o["bones"].as_str().unwrap()) } else { only.iter().any(|x| c.bones[0].starts_with(x)) }) {
                let set = |k: &str, v: &mut f32| if let Some(x) = o.get(k).and_then(|x| x.as_f64()) { *v = x as f32 };
                if std::env::var("ALL").is_ok() { println!("{} {:?} stiffness {} drag {} gravity {} radius {} colliders {}", c.name, c.bones.len(), c.stiffness, c.drag, c.gravity, c.radius, c.colliders.len()) }
                // wind: `away` for all, `out` as well for her left side and the other way for her right (directions in the world)
                let v = |k: &str| { let x = &o.get(k).cloned().unwrap_or(Value::Null); vec3(x[0].as_f64().unwrap_or(0.0) as f32, x[1].as_f64().unwrap_or(0.0) as f32, x[2].as_f64().unwrap_or(0.0) as f32) };
                if o.contains_key("away") { c.gravity_dir = (v("away") + v("out") * (at_x.get(&c.bones[0]).copied().unwrap_or(0.0) / 0.07).clamp(-1.0, 1.0)).normalize_or(Vec3::NEG_Z) }
                (set("stiffness", &mut c.stiffness), set("drag", &mut c.drag), set("gravity", &mut c.gravity), set("radius", &mut c.radius));
            }
            continue;
        }
        if op == "widen" {
            // {"op": "widen", "character", "keys": [[frame, metres]..]}: the shoulders so much further out, held from key to key; clothes follow
            let who = o["character"].as_str().unwrap_or("").to_string();
            let f = genga_anime::motion::Figure::new(&s.doc, &who).unwrap();
            for side in 0..2 {
                let Some(b) = f.bones.shoulder[side] else { continue };
                let name = f.bone_name(b).to_string();
                let rest = Affine3A::from_mat4(f.armature.bones[&name].rest_matrix()).matrix3;
                // a bone that is glued to the one before cannot move
                if let ObjectData::Armature(n) = &s.doc.object(&who).unwrap().data { let n = n.clone(); s.doc.armature_mut(&n).unwrap().bones[&name].use_connect = false }
                // out = away from the other shoulder, in the bone's own axes
                let out = (f.rest[f.bones.arm[side][0]].at - f.rest[f.bones.arm[1 - side][0]].at).normalize();
                let v = Vec3::from(rest.inverse() * Vec3A::from(out));
                let keys: Vec<Value> = o["keys"].as_array().unwrap().iter().map(|k| { let w = v * k[1].as_f64().unwrap() as f32; json!([k[0], w.x, w.y, w.z]) }).collect();
                s.call("anim.keys", json!({ "object": who, "path": format!("pose.bones[\"{name}\"].location"), "keys": keys, "interpolation": "hold" })).unwrap();
            }
            continue;
        }
        if op == "mix_face" {
            // {"op": "mix_face", "character", "name", "of": {"aa": 1.6, "browWorry": 1}}: a new expression out of others, stronger than 1 if wished
            let n = match &s.doc.object(o["character"].as_str().unwrap_or("")).unwrap().data { ObjectData::Armature(n) => n.clone(), _ => panic!("no bones") };
            let a = s.doc.armature_mut(&n).unwrap();
            let mut e = a.expressions["neutral"].clone();
            e.shape_keys.clear();
            for (k, w) in o["of"].as_object().unwrap() {
                for b in &a.expressions[k.as_str()].shape_keys {
                    let mut b = b.clone();
                    b.weight *= w.as_f64().unwrap() as f32;
                    e.shape_keys.push(b);
                }
            }
            a.expressions.insert(o["name"].as_str().unwrap().into(), e);
            continue;
        }
        if op == "brows" {
            // {"op": "brows", "character", "down"}: an expression browLow, for brows that show below a low fringe
            let who = o["character"].as_str().unwrap_or("");
            let down = o["down"].as_f64().unwrap_or(1.0) as f32;
            let n = match &s.doc.object(who).unwrap().data { ObjectData::Armature(n) => n.clone(), _ => panic!("{who} has no bones") };
            let a = s.doc.armature_mut(&n).unwrap();
            let mut e = a.expressions["browUp"].clone();
            e.shape_keys.iter_mut().for_each(|b| b.weight *= -down);
            a.expressions.insert("browLow".into(), e);
            continue;
        }
        match s.call(&op, Value::Object(o)) {
            Ok(r) => {
                if std::env::var("ALL").is_ok() || op.starts_with("act.") || op.starts_with("shot.") || op.starts_with("film.") {
                    println!("{op} [{:.0} ms] {}", t.elapsed().as_secs_f32() * 1e3, r.result);
                }
                r.warnings.iter().for_each(|w| println!("   note: {w}"));
            }
            Err(e) => {
                println!("step {} {op}: {e}", i + 1);
                std::process::exit(1);
            }
        }
    }
    if let Some(p) = get("save") {
        s.call("file.save", json!({ "path": p })).unwrap();
    }
    let who = get("who").unwrap_or_else(|| s.doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Armature(_))).expect("a character").0.clone());
    let f = genga_anime::motion::Figure::new(&s.doc, &who).unwrap();
    let frames: Vec<f32> = match get("frames") {
        None if get("list").is_some() => get("list").unwrap().split(',').map(|x| x.parse().unwrap()).collect(),
        Some(x) => {
            let n: Vec<f32> = x.split(':').map(|x| x.parse().unwrap()).collect();
            let step = n.get(2).copied().unwrap_or(1.0);
            (0..).map(|i| n[0] + i as f32 * step).take_while(|x| *x <= n[1]).collect()
        }
        None => {
            let c: usize = get("count").map_or(12, |c| c.parse().unwrap());
            let (a, b) = (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32);
            (0..c).map(|i| (a + (b - a) * i as f32 / (c - 1).max(1) as f32).round()).collect()
        }
    };
    let cell: usize = get("cell").map_or(180, |c| c.parse().unwrap());
    let cols: usize = get("cols").map_or(12, |c| c.parse().unwrap());
    let views: Vec<String> = get("views").unwrap_or("side,front".into()).split(',').map(String::from).collect();
    let zoom: f32 = get("zoom").map_or(1.0, |z| z.parse().unwrap());
    let fixed = get("fixed").is_some();
    let rows = frames.len().div_ceil(cols);
    if get("cam").is_some() {
        // through the cameras of the film
        let (w, h) = s.doc.scene.render.size();
        let ch = cell * h as usize / w as usize;
        let mut p = Picture::new(cols * cell, rows * ch);
        for (k, fr) in frames.iter().enumerate() {
            let e = s.eval_at(*fr);
            let Some(cam) = &e.camera else { panic!("no camera at {fr}") };
            let items: Vec<Item> = e.objects.iter().filter(|(_, o)| o.visible).filter_map(|(n, o)| {
                let c = s.doc.objects[n].color;
                Some(Item { mesh: o.mesh.as_ref()?, transform: o.matrix_world, color: if c[0] == 1.0 { [0.62, 0.6, 0.58] } else { [c[0], c[1], c[2]] }, edges: false })
            }).collect();
            let vp = cam.projection(w, h) * cam.view();
            p.draw(&items, &vp, cam.transform.transform_vector3(Vec3::NEG_Z), [(k % cols) * cell, k / cols * ch, cell, ch]);
        }
        p.save(&args[1]).unwrap();
        println!("{} {}x{} frames {:?}", args[1], p.width, p.height, frames);
        return;
    }
    let mut p = Picture::new(cols * cell, rows * views.len() * cell);
    let tile = Primitive::from_name("cube").unwrap().build();
    let ball = Primitive::from_name("sphere").unwrap().build();
    let mut rod = Primitive::from_name("cube").unwrap().build();
    // from 0 to 1 along Y, thinner at the end
    for p in rod.positions.make_mut().iter_mut() { let (b, t) = (p.y.signum(), if p.y > 0.0 { 0.62 } else { 1.0 }); *p = vec3(p.x.signum() * 0.5 * t, 0.5 + 0.5 * b, p.z.signum() * 0.5 * t); }
    rod.touch();
    let start = f.read(&s.range(&[&who], &[frames[0]]).unwrap()[0][0]);
    for (k, fr) in frames.iter().enumerate() {
        let e = s.eval_at(*fr);
        let now = f.read(&s.range(&[&who], &[*fr]).unwrap()[0][0]);
        let h = f.size.height * f.scale;
        let at = if fixed { start.at } else { now.place(f.scale).transform_point3(f.joints(&now)[f.bones.hips].at).with_z(now.at.z) };
        let mut items: Vec<Item> = vec![];
        let dolls = if get("doll").is_some() { doll(&f, &now) } else { vec![] };
        items.extend(dolls.iter().map(|(t, c, round)| Item { mesh: if *round { &ball } else { &rod }, transform: *t, color: *c, edges: false }));
        for (n, o) in &e.objects {
            if let (false, true) = (s.doc.with_descendants(&who).contains(n), dolls.is_empty()) {} else if !dolls.is_empty() && s.doc.objects[n].modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Armature { .. })) { continue }
            if let (true, Some(m)) = (o.visible, &o.mesh) {
                let b = m.bounds().transformed(&o.matrix_world);
                if b.size().max_element() < 12.0 && b.center().distance(at) < 6.0 {
                    let c = s.doc.objects[n].color;
                    items.push(Item { mesh: m, transform: o.matrix_world, color: if c[0] == 1.0 { [0.62, 0.6, 0.58] } else { [c[0], c[1], c[2]] }, edges: false });
                }
            }
        }
        // marks on the floor every 25 cm
        let marks: Vec<Affine3A> = (-6..=6).flat_map(|i| (-6..=6).map(move |j| (i, j))).filter(|(i, j)| (i + j) % 2 == 0).map(|(i, j)| {
            let (x, y) = (((at.x / 0.25).round() + i as f32) * 0.25, ((at.y / 0.25).round() + j as f32) * 0.25);
            Affine3A::from_scale_rotation_translation(vec3(0.12, 0.12, 0.002), Quat::IDENTITY, vec3(x, y, -0.004))
        }).collect();
        if get("floor").is_none() { items.extend(marks.iter().map(|m| Item { mesh: &tile, transform: *m, color: [0.16, 0.2, 0.3], edges: false })); }
        for (v, view) in views.iter().enumerate() {
            let q = Quat::from_rotation_z(if fixed { start.yaw } else { now.yaw });
            let dir = q * match &**view {
                "side" => vec3(-1.0, 0.0, -0.06),
                "right" => vec3(1.0, 0.0, -0.06),
                "front" => vec3(0.0, 1.0, -0.06),
                "back" => vec3(0.0, -1.0, -0.06),
                "top" => vec3(0.0, 0.05, -1.0),
                "feet" => vec3(-1.0, 0.15, -0.12),
                _ => vec3(-0.7, 1.0, -0.15),
            }.normalize();
            let (mid, size) = match &**view { "feet" => (0.12, 0.34), _ if get("face").is_some() => (0.87, 0.36), _ => (0.5, 1.28) };
            let c = at + Vec3::Z * h * mid;
            let cam = EvalCamera {
                object: "".into(),
                camera: std::sync::Arc::new(Camera { kind: CameraKind::Ortho, ortho_scale: size * h * zoom, clip_start: 0.0, clip_end: 40.0, ..Default::default() }),
                transform: Affine3A::from_rotation_translation(look_rotation(dir), c - dir * 15.0),
                prev_transform: Affine3A::IDENTITY,
                focus_distance: 1.0,
            };
            let vp = cam.projection(cell as u32, cell as u32) * cam.view();
            p.draw(&items, &vp, dir, [(k % cols) * cell, (k / cols * views.len() + v) * cell, cell, cell]);
        }
    }
    p.save(&args[1]).unwrap();
    println!("{} {}x{} frames {:?}", args[1], p.width, p.height, frames);
}
/// A plain figure of rods: shows movement better than clothes do. Left side warm, right side cool.
fn doll(f: &genga_anime::motion::Figure, s: &genga_anime::motion::Stance) -> Vec<(Affine3A, [f32; 3], bool)> {
    let j = f.joints(s);
    let w = s.place(f.scale);
    let b = &f.bones;
    let mut out = vec![];
    let l = f.size.leg;
    let mut rod = |a: Vec3, z: Vec3, up: Vec3, t: [f32; 2], c: [f32; 3]| {
        let d = z - a;
        let y = d.normalize_or(Vec3::Z);
        let x = y.cross(up).normalize_or(y.any_orthonormal_vector());
        let m = Mat3::from_cols(x * t[0] * l, d, x.cross(y) * t[1] * l);
        out.push((w * Affine3A::from_mat3_translation(m, a), c, false));
    };
    let grey = [0.62, 0.6, 0.55];
    let front = |b: usize| f.turned(&j, b) * Vec3::NEG_Y;
    let chest = *b.spine.last().unwrap();
    let neck = b.head[0];
    rod(j[b.hips].at - f.turned(&j, b.hips) * Vec3::Z * 0.06 * l, j[b.spine[0]].at + (j[b.spine[0]].at - j[b.hips].at) * 0.5, front(b.hips), [0.36, 0.2], [0.45, 0.45, 0.5]);
    rod(j[neck].at, j[chest].at - f.turned(&j, chest) * Vec3::Z * 0.12 * l, front(chest), [0.44, 0.22], grey);
    for (s, c) in [(0, [0.85, 0.35, 0.18]), (1, [0.2, 0.42, 0.85])] {
        let dark = c.map(|x| x * 0.6);
        let [u, lo, h] = b.arm[s];
        rod(j[u].at, j[lo].at, front(u), [0.1, 0.1], c);
        rod(j[lo].at, j[h].at, front(lo), [0.075, 0.075], c);
        let tip = f.carry(&j, h, f.rest[h].at + f.hand_axes[s][0] * f.size.hand);
        rod(j[h].at, tip, f.turned(&j, h) * f.hand_axes[s][1], [0.09, 0.03], dark);
        let [u, lo, a] = b.leg[s];
        rod(j[u].at, j[lo].at, front(u), [0.17, 0.17], c);
        rod(j[lo].at, j[a].at, front(lo), [0.12, 0.12], c);
        let t = f.turned(&j, a);
        rod(j[a].at + t * f.sole[s].heel * 0.98, j[a].at + t * f.sole[s].ball * 0.98, front(a).cross(Vec3::X), [0.1, 0.03], dark);
        let toes = b.toes[s].map_or(t, |b| f.turned(&j, b));
        let ball = j[a].at + t * f.sole[s].ball;
        rod(ball, ball + toes * (f.sole[s].toe - f.sole[s].ball), Vec3::Z, [0.09, 0.03], c);
    }
    let head = *b.head.last().unwrap();
    let r = f.size.head / 2.0;
    let mid = f.carry(&j, head, f.marks["crown"].1 - Vec3::Z * r);
    rod(j[neck].at, mid, front(neck), [0.1, 0.1], grey);
    let nose = f.carry(&j, head, f.marks["nose"].1);
    rod(mid, nose + (nose - mid) * 0.35, Vec3::Z, [0.06, 0.06], [0.9, 0.75, 0.2]);
    let t = f.turned(&j, head);
    out.push((w * Affine3A::from_scale_rotation_translation(vec3(0.78, 0.86, 1.0) * 2.0 * r, t, mid), [0.75, 0.68, 0.6], true));
    out
}
fn serde_json_from(s: &str) -> Vec<Value> {
    match s.parse::<Value>().expect("JSON") {
        Value::Array(v) => v,
        v => vec![v],
    }
}

/// Poses drawn by hand, one row for each frame from `start` on: `pose` in the notation of act.pose, `at` and `yaw` of the
/// root, hands in the world (`R`, `L`: wrist, dir of the fingers, palm, elbow, curl of 5 x 3 finger joints, spread),
/// `eyes` left and up in degrees, `mix` with what the clips do there (1 = only this).
fn drawn(s: &mut Session, o: &serde_json::Map<String, Value>) -> Result<()> {
    use genga_anime::motion::*;
    let who = o["character"].as_str().unwrap_or_default();
    let start = o["start"].as_f64().unwrap_or(1.0) as f32;
    let rows = o["rows"].as_array().ok_or_else(|| Error::invalid("rows"))?;
    let f = Figure::new(&s.doc, who)?;
    let frames: Vec<f32> = (0..rows.len()).map(|i| start + i as f32).collect();
    let base = stances(&s.doc, &f, &frames, None)?;
    // {"was": {"file", "frame", "mix"}}: the pose somebody of the same build has in another document
    let mut old: Option<(String, Doc)> = None;
    let mut run = vec![];
    for (r, b) in rows.iter().zip(&base) {
        let mut st = posed(&f, b, r)?;
        if let Some(file) = r["was"]["file"].as_str() {
            if old.as_ref().is_none_or(|o| o.0 != file) { old = Some((file.into(), genga_core::file::load(file)?.doc)) }
            let d = &old.as_ref().unwrap().1;
            let g = Figure::new(d, who)?;
            let w = stances(d, &g, &[r["was"]["frame"].as_f64().unwrap_or(1.0) as f32], None)?.remove(0);
            let mut to = Stance { turn: st.turn.clone(), ..w.clone() };
            for i in 0..f.rest.len() { if let Some(k) = (0..g.rest.len()).find(|k| g.bone_name(*k) == f.bone_name(i)) { to.turn[i] = w.turn[k] } }
            let m = r["was"]["mix"].as_f64().unwrap_or(1.0) as f32;
            // the arms may be ahead of the body
            let arms = f.mix(&st, &to, r["was"]["arms"].as_f64().map_or(m, |x| x as f32));
            st = f.mix(&st, &to, m);
            for i in 0..f.rest.len() {
                let mut up = Some(i);
                while let Some(k) = up { if f.bones.arm.iter().any(|a| a[0] == k) { st.turn[i] = arms.turn[i]; break } up = f.parent(k) }
            }
        }
        run.push(st);
    }
    let a = keys(&mut s.doc, &f, start, &run, &Mask::all(&f))?;
    lay(&mut s.doc, who, a, start, &Put { layer: "Life", name: "drawn", hold: true, ..Default::default() })?;
    let f = Figure::new(&s.doc, who)?;
    if let Some(at) = o.get("tell").and_then(|v| v.as_array()) {
        // where things are, to aim at them
        for x in at.iter().filter_map(|x| x.as_f64()) {
            let st = stances(&s.doc, &f, &[x as f32], None)?.remove(0);
            let (j, m) = (f.joints(&st), st.place(f.scale));
            let p = |v: Vec3| { let p = m.transform_point3(v); format!("[{:.3}, {:.3}, {:.3}]", p.x, p.y, p.z) };
            println!("{who} {x}: eyes {} chin {} wrists R {} L {} shoulders R {} L {} knees R {} L {} hips {} feet R {} L {}", f.mark(&j, "eyes").map_or(String::new(), p), f.mark(&j, "chin").map_or(String::new(), p), p(j[f.bones.arm[RIGHT][2]].at), p(j[f.bones.arm[LEFT][2]].at), p(j[f.bones.arm[RIGHT][0]].at), p(j[f.bones.arm[LEFT][0]].at), p(j[f.bones.leg[RIGHT][1]].at), p(j[f.bones.leg[LEFT][1]].at), p(j[f.bones.hips].at), p(j[f.bones.leg[RIGHT][2]].at), p(j[f.bones.leg[LEFT][2]].at));
        }
    }
    Ok(())
}
/// One row of `frames` on top of what the clips do there.
fn posed(f: &genga_anime::motion::Figure, b: &genga_anime::motion::Stance, r: &Value) -> Result<genga_anime::motion::Stance> {
    use genga_anime::{act::*, motion::*};
    let v3 = |v: &Value| -> Option<Vec3> { let a = v.as_array()?; let f = |i: usize| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32; Some(vec3(f(0), f(1), f(2))) };
    let mut root = b.clone();
    if let Some(p) = v3(&r["at"]) { root.at = p }
    if let Some(y) = r["yaw"].as_f64() { root.yaw = (y as f32).to_radians() }
    let mut st = strike(&f, &at_ease(&f, &root), &r["pose"].as_str().unwrap_or("").parse()?)?;
    // an arm on its way from one pose to another, [side, from, to, how far]
    for a in r["arms"].as_array().into_iter().flatten() {
        let side = if a[0] == "L" { LEFT } else { RIGHT };
        let mut to = [st.clone(), st.clone()];
        for i in 0..2 { arms(&f, &mut to[i], &a[i + 1].as_str().unwrap_or("").parse()?)?; }
        let t = a[3].as_f64().unwrap_or(1.0) as f32;
        for b in f.bones.arm[side].into_iter().chain(f.bones.shoulder[side]).chain(f.bones.fingers[side].iter().map(|x| x.0)) { st.turn[b] = turn_part(to[0].turn[b], to[1].turn[b], t) }
    }
    let own = st.place(f.scale).inverse();
    for (side, k) in [(RIGHT, "R"), (LEFT, "L")] {
        let h = &r[k];
        if h.is_null() { continue }
        if let Some(w) = v3(&h["wrist"]) {
            let d = |k: &str| v3(&h[k]).map(|v| own.transform_vector3(v).normalize_or(Vec3::NEG_Z));
            let hand = d("dir").zip(d("palm")).map(|(d, n)| [d, (n - d * n.dot(d)).normalize_or(d.any_orthonormal_vector())]);
            let mut j = f.joints(&st);
            f.arm(&mut st, &mut j, side, &Grip { wrist: own.transform_point3(w), elbow: d("elbow").unwrap_or(Vec3::NEG_Z), hand });
        }
        if let Some(c) = h["curl"].as_array() {
            let spread = h["spread"].as_f64().unwrap_or(0.0) as f32;
            for &(b, finger, joint) in &f.bones.fingers[side] {
                let x = c[finger][joint].as_f64().unwrap_or(0.0) as f32;
                f.set(&mut st, b, [x, if joint == 0 { spread * [0.8, 0.8, 0.1, 0.5, 1.0][finger] } else { 0.0 }, 0.0]);
            }
        }
    }
    if let Some(e) = v3(&r["eyes"]) { eye_turn(&f, &mut st, [e.x, e.y]) }
    let w = r["mix"].as_f64().unwrap_or(1.0) as f32;
    Ok(if w < 1.0 { f.mix(b, &st, w) } else { st })
}
/// Reads lists of rows from the standard input, one list in a line, and answers where the joints are.
fn serve(s: &Session, who: &str) -> Result<()> {
    use genga_anime::motion::*;
    let f = Figure::new(&s.doc, who)?;
    let base = stances(&s.doc, &f, &[1.0], None)?.remove(0);
    for l in std::io::stdin().lines() {
        let rows = serde_json_from(&l.unwrap());
        let out: Vec<Value> = rows.iter().map(|r| {
            let st = match posed(&f, &base, r) { Ok(s) => s, Err(e) => return json!(e.to_string()) };
            let (j, m) = (f.joints(&st), st.place(f.scale));
            let p = |v: Vec3| m.transform_point3(v).to_array();
            let b = &f.bones;
            let head = *b.head.last().unwrap();
            let ahead = f.turned(&j, head) * Vec3::NEG_Y;
            let mark = |n: &str| f.mark(&j, n).unwrap();
            let eye = |i: usize| { let e = b.eyes[i].map_or(mark("eyes"), |e| j[e].at); p(e + ahead * ((mark("nose") - e).dot(ahead) - 0.09 * f.size.head)) };
            let hand = |side: usize| -> Vec<Vec<[f32; 3]>> { (0..5).map(|n| {
                let own: Vec<usize> = (0..3).filter_map(|k| b.fingers[side].iter().find(|x| x.1 == n && x.2 == k).map(|x| x.0)).collect();
                let mut v: Vec<[f32; 3]> = own.iter().map(|i| p(j[*i].at)).collect();
                let (a, z) = (own[own.len() - 2], own[own.len() - 1]);
                v.push(p(f.carry(&j, z, f.rest[z].at + (f.rest[z].at - f.rest[a].at).normalize_or_zero() * f.armature.bones[z].length())));
                v
            }).collect() };
            json!({ "eR": eye(RIGHT), "eL": eye(LEFT), "nose": p(mark("nose")), "mouth": p(mark("mouth")), "chin": p(mark("chin")), "crown": p(mark("crown")), "earR": p(mark("earR")), "earL": p(mark("earL")),
                "sR": p(j[b.arm[RIGHT][0]].at), "sL": p(j[b.arm[LEFT][0]].at), "lR": p(j[b.arm[RIGHT][1]].at), "lL": p(j[b.arm[LEFT][1]].at), "wR": p(j[b.arm[RIGHT][2]].at), "wL": p(j[b.arm[LEFT][2]].at),
                "hips": p(j[b.hips].at), "head": p(j[head].at), "hR": hand(RIGHT), "hL": hand(LEFT) })
        }).collect();
        println!("{}", json!(out));
    }
    Ok(())
}
/// {"op": "stick", "object", "character", "frame", "path": [[frame, x, y, scale]..]}: keeps a small thing (a tear) on the skin where
/// the camera sees x, y (0..1, from the upper left) at `frame`; it goes with the head
fn stick(s: &mut Session, o: &serde_json::Map<String, Value>) -> Result<()> {
    use genga_anime::motion::{stances, Figure};
    let n = |v: &Value| v.as_f64().unwrap_or(0.0) as f32;
    let (thing, who, seen) = (o["object"].as_str().unwrap_or(""), o["character"].as_str().unwrap_or(""), n(&o["frame"]));
    let f = Figure::new(&s.doc, who)?;
    let (w, h) = s.doc.scene.render.size();
    let head = |s: &Session, at: f32| -> Result<Mat4> {
        let st = stances(&s.doc, &f, &[at], None)?.remove(0);
        let j = f.joints(&st)[*f.bones.head.last().unwrap()];
        Ok(Mat4::from(st.place(f.scale)) * Mat4::from_rotation_translation(j.turn, j.at))
    };
    let e = s.eval_at(seen);
    let cam = e.camera.as_ref().ok_or_else(|| Error::invalid("no camera"))?;
    let back = (cam.projection(w, h) * cam.view()).inverse();
    let skin: Vec<[Vec3; 3]> = [format!("{who} Body"), format!("{who} Face")].iter().filter_map(|n| e.objects.get(n)).filter_map(|o| Some((o.mesh.as_ref()?, o.matrix_world))).flat_map(|(m, t)| {
        m.triangulate().0.into_iter().map(move |v| v.map(|i| t.transform_point3(m.positions[m.corner_verts[i as usize] as usize]))).collect::<Vec<_>>()
    }).collect();
    let own = head(s, seen)?.inverse();
    let path = o["path"].as_array().ok_or_else(|| Error::invalid("path"))?;
    let mut on = vec![];
    for p in path {
        let q = vec2(n(&p[1]) * 2.0 - 1.0, 1.0 - n(&p[2]) * 2.0);
        let (a, b) = (back.project_point3(q.extend(0.1)), back.project_point3(q.extend(0.9)));
        let d = (b - a).normalize();
        let hit = skin.iter().filter_map(|[u, v, w]| {
            let (e1, e2) = (*v - *u, *w - *u);
            let c = d.cross(e2);
            let det = e1.dot(c);
            if det.abs() < 1e-12 { return None }
            let t = a - *u;
            let (x, r) = (t.dot(c) / det, t.cross(e1));
            let y = d.dot(r) / det;
            let l = e2.dot(r) / det;
            (x >= 0.0 && y >= 0.0 && x + y <= 1.0 && l > 0.0).then(|| (l, e1.cross(e2).normalize_or_zero()))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).ok_or_else(|| Error::invalid(format!("no skin at {p}")))?;
        let face = if hit.1.dot(d) > 0.0 { -hit.1 } else { hit.1 };
        on.push((n(&p[0]), own.transform_point3(a + d * hit.0 + face * 0.0004), own.transform_vector3(face).normalize(), n(&p[3])));
    }
    let (mut at, mut turn, mut size) = (vec![], vec![], vec![]);
    for k in s.doc.scene.frame_start..=s.doc.scene.frame_end {
        let i = on.iter().rposition(|x| x.0 <= k as f32).unwrap_or(0);
        let (a, b) = (on[i], on[(i + 1).min(on.len() - 1)]);
        let t = if b.0 > a.0 { ((k as f32 - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
        let m = head(s, k as f32)?;
        let (p, y) = (m.transform_point3(a.1.lerp(b.1, t)), -m.transform_vector3(a.2.lerp(b.2, t)).normalize());
        let z = (Vec3::Z - y * y.z).normalize();
        let x = y.cross(z);
        let g = a.3 + (b.3 - a.3) * t;
        at.push(json!([k, p.x, p.y, p.z]));
        turn.push(json!([k, y.z.atan2(z.z).to_degrees(), (-x.z).asin().to_degrees(), x.y.atan2(x.x).to_degrees()]));
        size.push(json!([k, g, g, g]));
    }
    for (path, keys) in [("location", at), ("rotation", turn), ("scale", size)] {
        s.call("anim.keys", json!({ "object": thing, "path": path, "keys": keys, "interpolation": "hold" }))?;
    }
    Ok(())
}
