use super::*;

pub(super) fn found(r: &Value) -> Vec<String> {
    r["wrong"].as_array().unwrap().iter().map(|w| w["check"].as_str().unwrap().to_string()).collect()
}
pub(super) fn judge(s: &mut Session, p: Value) -> Value {
    s.call("asset.check", p).unwrap().result
}

/// Everything the check complains about can be repaired with the call it names.
#[test]
fn what_is_wrong_can_be_repaired_as_told() {
    let mut s = Session::with(Doc::empty());
    s.call("object.add", json!({ "type": "rounded_box", "name": "Crate", "size": [0.6, 0.5, 0.4], "location": [0, 0, 3], "color": "#a06030" })).unwrap();
    // a hole on top, a crumb beside it and a ball that is locked in
    let m = s.doc.mesh_of("Crate").unwrap().clone();
    let top = (0..m.face_count()).max_by(|a, b| (m.face_normal_raw(*a).z).total_cmp(&m.face_normal_raw(*b).z)).unwrap();
    let ball = genga_core::Primitive::from_name("ico_sphere").unwrap().build();
    let mut pos = m.positions.to_vec();
    let mut faces: Vec<Vec<u32>> = (0..m.face_count()).filter(|f| *f != top).map(|f| m.face_verts(f).to_vec()).collect();
    for (at, k) in [(vec3(0.5, 0.0, 0.0), 0.003), (vec3(0.0, 0.0, 0.0), 0.05)] {
        let n = pos.len() as u32;
        pos.extend(ball.positions.iter().map(|p| *p * k + at));
        faces.extend(ball.faces().map(|f| f.iter().map(|v| v + n).collect::<Vec<_>>()));
    }
    *s.doc.mesh_of_mut("Crate").unwrap() = Mesh::from_polygons(pos, &faces, &[]).unwrap();
    s.doc.object_mut("Crate").unwrap().scale = Vec3::splat(2.0);
    let first = judge(&mut s, json!({ "object": "Crate", "height": 0.4, "texture": 256 }));
    let all = found(&first);
    for k in ["holes", "crumbs", "textures", "size", "ground"] {
        assert!(all.iter().any(|a| a == k), "{k} is missing in {first}");
    }
    assert_eq!(first["finished"], json!(false));
    let mut now = first;
    for _ in 0..8 {
        let Some(w) = now["wrong"].as_array().unwrap().first().cloned() else { break };
        s.call(w["fix"]["op"].as_str().unwrap(), w["fix"]["params"].clone()).unwrap_or_else(|e| panic!("{w}: {e}"));
        now = judge(&mut s, json!({ "object": "Crate", "height": 0.4, "texture": 256 }));
    }
    assert_eq!(now["finished"], json!(true), "{now}");
    s.doc.mesh_of("Crate").unwrap().validate().unwrap();
    // other engines want lighter copies
    let r = judge(&mut s, json!({ "object": "Crate", "height": 0.4, "texture": 256, "engine": "unity" }));
    assert_eq!(found(&r), ["lighter_copies"]);
    let f = r["wrong"][0]["fix"].clone();
    s.call(f["op"].as_str().unwrap(), f["params"].clone()).unwrap();
    assert_eq!(judge(&mut s, json!({ "object": "Crate", "height": 0.4, "texture": 256, "engine": "unity" }))["finished"], json!(true));
}

/// The head of a hammer floats above the handle: found, and the call that is proposed repairs it.
#[test]
fn a_floating_part_is_found_and_joined() {
    let mut s = Session::with(Doc::empty());
    for (n, size, z) in [("Hammer", [0.3, 0.2, 0.2], 1.0), ("Handle", [0.05, 0.05, 0.8], 0.45)] {
        s.call("object.add", json!({ "type": "cube", "name": n, "size": size, "location": [0, 0, z] })).unwrap();
    }
    s.call("object.join", json!({ "objects": ["Hammer", "Handle"], "into": "Hammer" })).unwrap();
    let r = s.call("asset.check", json!({ "object": "Hammer" })).unwrap().result;
    let f = r["wrong"].as_array().unwrap().iter().find(|w| w["check"] == "floating").unwrap_or_else(|| panic!("{r}")).clone();
    assert!(f["text"].as_str().unwrap().contains("5.0 cm"), "{f}");
    s.call(f["fix"]["op"].as_str().unwrap(), f["fix"]["params"].clone()).unwrap();
    let r = s.call("asset.check", json!({ "object": "Hammer" })).unwrap().result;
    assert_eq!(r["model"]["parts"]["Hammer"], json!(1), "{r}");
    s.doc.mesh_of("Hammer").unwrap().validate().unwrap();
}

/// A key may stand or lie: only one of its sides has to be as long as keys are. An animal is measured by its height.
#[test]
fn a_thing_may_lie_down() {
    let mut s = Session::with(Doc::empty());
    for (n, size, wrong) in [("Key", [0.05, 0.01, 0.12], false), ("Key lying", [0.12, 0.05, 0.01], false), ("Key much too large", [1.0, 0.5, 5.0], true), ("Fox", [0.45, 0.2, 0.05], true)] {
        s.call("object.add", json!({ "type": "cube", "name": n, "size": size, "location": [0, 0, size[2] / 2.0] })).unwrap();
        let r = s.call("asset.check", json!({ "object": n })).unwrap().result;
        assert_eq!(found(&r).contains(&"size".to_string()), wrong, "{n}: {r}");
    }
}

/// While the lid of a chest opens, the chest itself stands still; and it is as high as its closed lid.
#[test]
fn only_the_lid_opens() {
    let mut s = Session::with(Doc::empty());
    s.call("recipe.run", json!({ "name": "Treasure Chest", "as": "Model" })).unwrap();
    s.call("asset.finish", json!({ "objects": "Model", "name": "chest", "texture": 64 })).unwrap();
    s.call("asset.move", json!({ "object": "chest" })).unwrap();
    let (d, [from, to]) = shelf::playing(&s.doc, "chest", "open").unwrap();
    assert!(d.objects["chest"].animation.action.is_none() && d.objects["lid"].animation.action.is_some(), "{:?}", d.objects["chest"].animation);
    let mut t = Session::with(d);
    let at = |t: &mut Session, f: f32, n: &str| { t.doc.scene_mut().frame_current = f; t.matrix_world(n).unwrap() };
    let (a, b) = (at(&mut t, from, "chest"), at(&mut t, to, "chest"));
    assert!(a.abs_diff_eq(b, 1e-5), "{a:?} {b:?}");
    let (a, b) = (at(&mut t, from, "lid"), at(&mut t, to, "lid"));
    assert!(!a.abs_diff_eq(b, 0.1), "{a:?} {b:?}");
    let r = s.call("asset.check", json!({ "object": "chest" })).unwrap().result;
    let (body, whole) = (s.doc.mesh_of("chest").unwrap().bounds().size().z, r["place"]["size"][2].as_f64().unwrap() as f32);
    assert!(whole > body * 1.2, "{body} {r}");
}

/// Wheels get their names from where they stand, and half a set is none.
/// Animals are painted on both sides from one view; a thing is turned to the side that its picture shows.
#[test]
fn views_tell_the_side() {
    let shape = genga_gen::likeness::Shape { pos: vec![], tri: vec![], color: vec![] };
    let eye = genga_gen::likeness::Eye { azimuth: 236f32.to_radians(), elevation: 0.2, roll: 0.0, fov: 0.5, center: Vec3::ZERO, radius: 1.0, scale: 1.0, shift: vec2(0.5, 0.5) };
    let view = |kind, side| shown(kind, &shape, Path::new("a.png"), side, &eye);
    assert_eq!(view(Kind::Beast, ""), json!({ "path": "a.png", "mirror": true }));
    assert_eq!(view(Kind::Beast, "front"), json!({ "path": "a.png", "mirror": false, "angle": "front" }));
    assert_eq!(view(Kind::Human, "left"), json!({ "path": "a.png", "mirror": false, "angle": "left" }));
    let house = view(Kind::Object, "");
    assert!((house["angle"].as_f64().unwrap() + 34.0).abs() < 0.1 && house["mirror"] == json!(false), "{house}");
}

/// Boxes for trunk, thigh, shin and foot on four bones, with a move that turns the thigh by some degrees from key to key.
pub(super) fn walker(turn: &[(f32, f32)], stiff: bool) -> Session {
    let mut s = Session::with(Doc::empty());
    let bones = [("hips", None, 1.0, 1.4), ("thigh_left", Some("hips"), 1.0, 0.5), ("shin_left", Some("thigh_left"), 0.5, 0.1), ("foot_left", Some("shin_left"), 0.1, 0.0)];
    let mut a = Armature::default();
    for (n, p, head, tail) in bones {
        a.bones.insert(n.into(), Bone { parent: p.map(String::from), head: vec3(0.0, 0.0, head), tail: vec3(0.0, 0.0, tail), ..Default::default() });
    }
    let (mut pos, mut faces, mut rows): (Vec<Vec3>, Vec<Vec<u32>>, Vec<Vec<VertWeight>>) = Default::default();
    let cube = genga_core::Primitive::Cube { size: 1.0 }.build();
    for (g, (lo, hi, wide)) in [(1.0, 1.5, 0.3), (0.55, 0.95, 0.1), (0.1, 0.5, 0.1), (0.0, 0.08, 0.12)].into_iter().enumerate() {
        let n = pos.len() as u32;
        let b = cube.bounds();
        pos.extend(cube.positions.iter().map(|p| { let q = (*p - b.min) / b.size(); vec3((q.x - 0.5) * wide, (q.y - 0.5) * wide, lo + (hi - lo) * q.z) }));
        faces.extend(cube.faces().map(|f| f.iter().map(|v| v + n).collect::<Vec<_>>()));
        rows.extend((0..cube.vert_count()).map(|_| vec![VertWeight { group: g as u32, weight: 1.0 }]));
    }
    let mut m = Mesh::from_polygons(pos, &faces, &[]).unwrap();
    m.vertex_groups = bones.iter().map(|b| b.0.to_string()).collect();
    if stiff {
        // the shin guard, one of its corners follows the thigh
        m.vertex_groups.push("stiff.shin_left".into());
        let shin = cube.vert_count() * 2;
        rows[shin][0].group = 1;
        rows[shin..shin + cube.vert_count()].iter_mut().for_each(|r| r.push(VertWeight { group: 4, weight: 1.0 }));
    }
    m.deform = Deform::from_rows(&rows);
    let (a, m) = (s.doc.add_armature("Rig", a), s.doc.add_mesh("Walker", m));
    let rig = s.doc.add_object("Rig", Object::new(ObjectData::Armature(a)));
    let mut o = Object::new(ObjectData::Mesh(m));
    o.parent = Some(rig.clone());
    let o = s.doc.add_object("Walker", o);
    let key = |t: &(f32, f32), part: fn(f32) -> f32| Keyframe { frame: t.0, value: part(t.1.to_radians() * 0.5), interpolation: Interpolation::Linear, ..Default::default() };
    let curve = |i: u32, part: fn(f32) -> f32| FCurve { data_path: "pose.bones[\"thigh_left\"].rotation_quaternion".into(), array_index: i, keyframes: turn.iter().map(|t| key(t, part)).collect(), ..Default::default() };
    let act = s.doc.add_action("walk", Action { fcurves: vec![curve(0, f32::cos), curve(1, f32::sin)] });
    let r = s.doc.object_mut(&rig).unwrap();
    r.props.insert("asset_kind".into(), json!("human"));
    r.props.insert("moves".into(), json!([{ "name": "walk", "action": act, "frames": [1, 13], "loop": true, "root": false }]));
    s.doc.selection.active = Some(o);
    s
}
#[test]
fn moves_are_measured_in_every_frame() {
    let of = |turn: &[(f32, f32)], stiff: bool| { let mut s = walker(turn, stiff); let r = judge(&mut s, json!({})); (found(&r), r) };
    // the thigh swings and comes back
    let (all, r) = of(&[(1.0, -20.0), (7.0, 20.0), (13.0, -20.0)], false);
    assert_eq!((r["kind"].as_str(), r["skeleton"]["bones_per_point"].as_u64()), (Some("human"), Some(1)), "{r}");
    assert!(!all.iter().any(|a| ["loop", "weights", "stiff", "moves"].contains(&&**a)), "{r}");
    assert!((r["moves"][0]["turns"].as_f64().unwrap() - 40.0).abs() < 0.1, "{r}");
    // it ends elsewhere
    let (all, r) = of(&[(1.0, -20.0), (13.0, 20.0)], false);
    assert!(all.contains(&"loop".into()) && r["moves"][0]["loop_gap"].as_f64().unwrap() > 39.0, "{r}");
    // nothing moves
    assert!(of(&[(1.0, 0.0), (13.0, 0.0)], false).0.contains(&"moves".into()));
    // a corner of the guard stays with the thigh; when both follow it, nothing bends as long as the knee is still
    let (all, r) = of(&[(1.0, -20.0), (7.0, 20.0), (13.0, -20.0)], true);
    assert!(!all.contains(&"stiff".into()) && r["moves"][0]["stiff_bends"].as_f64().unwrap() < 0.001, "{r}");
    let mut s = walker(&[(1.0, -20.0), (7.0, 20.0), (13.0, -20.0)], true);
    s.doc.action_mut("walk").unwrap().fcurves.iter_mut().for_each(|c| c.data_path = c.data_path.replace("thigh_left", "shin_left"));
    let r = judge(&mut s, json!({}));
    assert!(found(&r).contains(&"stiff".into()), "{r}");
    // a helmet on everything
    let mut s = walker(&[(1.0, -20.0), (7.0, 20.0), (13.0, -20.0)], false);
    let m = s.doc.mesh_of_mut("Walker").unwrap();
    m.vertex_groups.push("stiff.helmet".into());
    let mut rows = m.deform.to_rows(m.positions.len());
    rows.iter_mut().for_each(|r| r.push(VertWeight { group: 4, weight: 1.0 }));
    m.deform = Deform::from_rows(&rows);
    let r = judge(&mut s, json!({}));
    let w = r["wrong"].as_array().unwrap().iter().find(|w| w["text"].as_str().unwrap().contains("so nothing there can bend")).unwrap_or_else(|| panic!("{r}"));
    s.call(w["fix"]["op"].as_str().unwrap(), w["fix"]["params"].clone()).unwrap();
    assert!(!judge(&mut s, json!({})).to_string().contains("so nothing there can bend"));
    // more than four bones, and points without one
    let mut s = walker(&[(1.0, 0.0), (13.0, 10.0)], false);
    let m = s.doc.mesh_of_mut("Walker").unwrap();
    m.vertex_groups.push("hand_left".into());
    let mut rows = m.deform.to_rows(m.positions.len());
    rows[0].clear();
    rows[1][0].weight = 0.5;
    m.deform = Deform::from_rows(&rows);
    let r = judge(&mut s, json!({}));
    assert_eq!((r["skeleton"]["points_without_bone"].as_u64(), r["skeleton"]["weights_off"].as_u64()), (Some(1), Some(1)), "{r}");
}
/// Whoever ends lying lies on the trunk, not on something thin that sticks out of it.
#[test]
fn who_hovers_is_found() {
    // the hips turn on the back, the lower side of their box comes 0.85 m down; `sheath`: one corner of it reaches further down
    let of = |up: f32, sheath: f32| {
        let mut s = walker(&[(1.0, 0.0), (13.0, 0.0)], false);
        let key = |v: [f32; 2]| v.iter().zip([1.0, 13.0]).map(|(v, t)| Keyframe { frame: t, value: *v, interpolation: Interpolation::Linear, ..Default::default() }).collect();
        let curve = |path: &str, i: u32, v: [f32; 2]| FCurve { data_path: format!("pose.bones[\"hips\"].{path}").into(), array_index: i, keyframes: key(v), ..Default::default() };
        let half = std::f32::consts::FRAC_1_SQRT_2;
        s.doc.action_mut("walk").unwrap().fcurves = vec![curve("rotation_quaternion", 0, [1.0, half]), curve("rotation_quaternion", 1, [0.0, half]), curve("location", 1, [0.0, up - 0.85])];
        let m = s.doc.mesh_of_mut("Walker").unwrap();
        let mut p = m.positions.to_vec();
        for y in [1.0, -1.0] {
            let i = (0..8).filter(|i| p[*i].y * y > 0.0).max_by(|a, b| p[*a].z.total_cmp(&p[*b].z)).unwrap();
            p[i].y += y * sheath;
        }
        m.positions = p.into();
        s.doc.object_mut("Rig").unwrap().props.insert("moves".into(), json!([{ "name": "die", "action": "walk", "frames": [1, 13], "loop": false, "root": false }]));
        let r = judge(&mut s, json!({}));
        let hovers = r["wrong"].as_array().unwrap().iter().any(|w| w["text"].as_str().unwrap().contains("its seat is"));
        (r["moves"][0]["lies_above_ground"].as_f64().unwrap() as f32, hovers, r)
    };
    let (gap, hovers, r) = of(0.0, 0.0);
    assert!(gap.abs() < 0.005 && !hovers, "{r}");
    let (gap, hovers, r) = of(0.15, 0.0);
    assert!((gap - 0.1).abs() < 0.005 && hovers, "{r}");
    let (gap, hovers, r) = of(0.15, 0.15);
    assert!(gap > 0.02 && hovers, "{r}");
}
#[test]
fn errors_say_what_to_do() {
    let mut s = Session::with(Doc::empty());
    let mut e = |p: Value| s.call("asset.create", p).map(|r| panic!("{}", r.result)).unwrap_err().to_string();
    assert!(e(json!({})).contains("\"picture\""));
    let t = e(json!({ "picture": "IMG_1234.png" }));
    assert!(t.contains("what is it?") && t.contains("\"beast\""), "{t}");
    assert!(e(json!({ "words": "a red fox", "faces": 3 })).contains("12000"));
    assert!(e(json!({ "words": "a red fox", "height": 0 })).contains("metres"));
    let mut s = Session::with(Doc::empty());
    assert!(s.call("asset.check", json!({})).unwrap_err().to_string().contains("\"object\""));
}
#[test]
fn names_tell_the_kind() {
    let k = |t: &str| kinds::known(t).map(|k| (k.kind, k.height));
    assert_eq!(k("samurai cat"), Some((Kind::Human, 1.7)));
    assert_eq!(k("my_Foxes 02"), None);
    assert_eq!(k("two foxs"), Some((Kind::Beast, 0.45)));
    assert_eq!(k("old treasure-chest.png"), Some((Kind::Openable, 0.6)));
    assert_eq!(k("IMG 1234"), None);
    assert_eq!(["a girl with a hoodie and jeans", "a cowboy", "knight, iron helmets"].map(kinds::has_hat), [false, true, true]);
}
/// A weapon beside a figure: found by its colour, turned upright, with the place of the hand.
#[test]
fn a_held_thing_is_cut_out() {
    let n = 400u32;
    let on = |x: i32, y: i32| -> u8 {
        // a slanted staff with a head, and a fist around it
        let (u, v) = ((x - 280) as f32 * 0.94 + (y - 200) as f32 * 0.34, -(x - 280) as f32 * 0.34 + (y - 200) as f32 * 0.94);
        let staff = u.abs() < 6.0 && v.abs() < 140.0 || u.abs() < 30.0 && (-140.0..-90.0).contains(&v);
        match () {
            _ if u.abs() < 18.0 && (30.0..60.0).contains(&v) => 1,
            _ if staff => 2,
            _ if (100..200).contains(&x) && (60..340).contains(&y) => 1,
            _ => 0,
        }
    };
    let draw = |f: &dyn Fn(u8) -> [u8; 4]| RgbaImage::from_fn(n, n, |x, y| image::Rgba(f(on(x as i32, y as i32))));
    let picture = draw(&|k| [[0, 0, 0, 0], [60, 140, 60, 255], [130, 130, 140, 255]][k as usize]);
    let marked = draw(&|k| [[255, 255, 255, 255], [60, 140, 60, 255], [250, 10, 250, 255]][k as usize]);
    let without = draw(&|k| [[255, 255, 255, 255], [60, 140, 60, 255], [255, 255, 255, 255]][k as usize]);
    let h = held::find(&picture, &marked, &without).unwrap();
    assert!((h.length - 1.0).abs() < 0.12, "{}", h.length);
    assert!((h.grip - 0.34).abs() < 0.06, "{}", h.grip);
    // upright: the head is at the top
    let row = |y: u32| (0..h.picture.width()).filter(|x| h.picture.get_pixel(*x, y)[3] > 128).count();
    assert!(row(120) > 150 && (20..80).contains(&row(900)), "{} {}", row(120), row(900));
    // the staff goes on where the fist was, as thick as below it
    assert!(h.both && (560..760).all(|y| row(y).abs_diff(row(900)) < 14), "{:?}", (560..760).map(row).collect::<Vec<_>>());
    assert!(held::mirrored(&h.picture) > 0.9, "{}", held::mirrored(&h.picture));
    // the painter marked something that was never there
    assert!(held::find(&picture, &marked, &on_white(&picture)).is_none());
}

/// An ear in front of one blade, the other blade shows how it goes on; and an axe keeps its one blade.
#[test]
fn a_hidden_blade_is_made_like_the_other() {
    let show = |axe: bool| {
        let on = |x: i32, y: i32| -> u8 {
            let blade = (60..150).contains(&y) && (300 - (y - 30) / 3..300).contains(&x) || !axe && (60..150).contains(&y) && (300..300 + (y - 30) / 3).contains(&x);
            match () {
                _ if !axe && (240..286).contains(&x) && (90..125).contains(&y) => 1,
                _ if blade || (294..306).contains(&x) && (40..360).contains(&y) => 2,
                _ if (60..200).contains(&x) && (60..340).contains(&y) => 1,
                _ => 0,
            }
        };
        let draw = |c: [[u8; 4]; 3]| RgbaImage::from_fn(400, 400, |x, y| image::Rgba(c[on(x as i32, y as i32) as usize]));
        held::find(&draw([[0; 4], [60, 140, 60, 255], [130, 130, 140, 255]]), &draw([[255; 4], [60, 140, 60, 255], [250, 10, 250, 255]]), &draw([[255; 4], [60, 140, 60, 255], [255; 4]])).unwrap()
    };
    let (two, one) = (show(false), show(true));
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        two.picture.save(Path::new(&d).join("two.png")).unwrap();
        one.picture.save(Path::new(&d).join("one.png")).unwrap();
    }
    assert!(two.both && held::mirrored(&two.picture) > 0.85, "{} {}", two.both, held::mirrored(&two.picture));
    assert!(!one.both && held::mirrored(&one.picture) < 0.75, "{} {}", one.both, held::mirrored(&one.picture));
    assert!(two.picture.pixels().all(|p| p[3] < 200 || p[1] < 150 && p[1].abs_diff(p[0]) < 20), "something of the ear is left");
}

/// The plain body as a model file: what a good generator would make of its picture.
fn body(to: &Path) {
    let ball = genga_core::Primitive::from_name("ico_sphere").unwrap().build();
    let size = ball.bounds().size().x * 0.5;
    let (mut pos, mut faces): (Vec<Vec3>, Vec<Vec<u32>>) = Default::default();
    for (a, b, r, q) in bodies::HUMAN {
        for (side, k) in [1.0, -1.0].into_iter().flat_map(|s| (0..=10).map(move |k| (s, k as f32 / 10.0))) {
            let at = Vec3::from(*a).lerp((*b).into(), k) * vec3(side, 1.0, 1.0);
            let n = pos.len() as u32;
            pos.extend(ball.positions.iter().map(|p| *p * (r + (q - r) * k) / size + at));
            faces.extend(ball.faces().map(|f| f.iter().map(|v| v + n).collect::<Vec<_>>()));
        }
    }
    let mut s = Session::with(Doc::empty());
    let m = s.doc.add_mesh("Body", Mesh::from_polygons(pos, &faces, &[]).unwrap());
    s.doc.add_object("Body", Object::new(ObjectData::Mesh(m)));
    s.call("file.export", json!({ "path": to })).unwrap();
}

/// With a pretended painter and generator: every step is kept, and only what changed is made again.
#[test]
fn an_asset_is_made_step_by_step() {
    let mut f = made::tests::fake("fine");
    let words = f.dir.join("words");
    std::fs::rename(f.dir.join("engine/model.glb"), f.dir.join("engine/other.glb")).unwrap();
    body(&f.dir.join("engine/model.glb"));
    let grey = Vec3::splat(170.0);
    // the first try has its arms on the body, the one after the plain body is good
    for (n, around) in [("front", 90.0), ("body", 0.0), ("side", 90.0), ("back", 180.0)] {
        let mut i = bodies::picture(Kind::Human, around, 0.0, 0.489, grey, 512);
        i.pixels_mut().for_each(|p| p[3] = if p[0] == 255 { 0 } else { 255 });
        i.save(words.join(format!("look_{n}.png"))).unwrap();
    }
    let drawn = |f: &made::tests::Fake| std::fs::read_to_string(f.dir.join("words/views")).unwrap_or_default().lines().count();
    let models = |f: &made::tests::Fake| std::fs::read_to_string(f.dir.join("engine/calls")).unwrap().lines().filter(|l| !l.contains("--bg-only")).count();
    let to = f.dir.join("robot");
    let ask = json!({ "picture": "photo.png", "words": "a robot", "path": to, "faces": 2000, "texture": 256, "until": "clean", "location": [1, 0, 0] });
    let r = f.s.call("asset.create", ask.clone()).unwrap();
    let step = |r: &Value, n: &str| r["steps"].as_array().unwrap().iter().find(|s| s["step"] == n).map(|s| s["kept"] == json!(true));
    assert_eq!((r.result["kind"].as_str(), step(&r.result, "views"), models(&f)), (Some("human"), Some(false), 1), "{}", r.result);
    // two tries, two other views, twice the stiff parts, twice for what it holds
    assert_eq!(drawn(&f), 8, "{}\n{:?}", std::fs::read_to_string(f.dir.join("words/views")).unwrap(), r.warnings);
    assert!(!r.warnings.iter().any(|n| n.contains("no neutral pose")), "{:?}", r.warnings);
    for n in ["preview.png", "report.json", "steps/front.png", "steps/back_parts.png", "steps/clean.genga"] {
        assert!(to.join(n).is_file(), "{n}");
    }
    let o = f.s.doc.object(r.result["object"].as_str().unwrap()).unwrap();
    assert_eq!((o.location, o.props["asset_kind"].as_str()), (vec3(1.0, 0.0, 0.0), Some("human")));
    assert!((r.result["size"][2].as_f64().unwrap() - 1.8).abs() < 0.01 && r.result["triangles"].as_u64().unwrap() <= 2000, "{}", r.result);
    f.s.doc.mesh_of(r.result["object"].as_str().unwrap()).unwrap().validate().unwrap();
    // the folder tells how far it is, and brings the model back
    let mut other = Session::with(Doc::empty());
    let mut told = |p: &Path| other.call("asset.list", json!({ "path": p })).unwrap().result["assets"][0].clone();
    let (short, long) = (told(&f.dir), told(&to));
    assert_eq!((&short["name"], &short["finished"], &short["path"], &long["steps"][3]["done"]), (&json!("robot"), &json!(true), &json!(to), &json!(true)), "{short} {long}");
    assert!(short["steps"].is_null() && short["now"].is_null() && short["failed"].is_null(), "{short}");
    for k in ["model", "clean"] {
        assert!(long["steps"].as_array().unwrap().iter().any(|s| s["step"] == k && s["pictures"][0].as_str().is_some_and(|p| p.ends_with(&format!("{k}.png")))), "{k}: {long}");
    }
    let old = other.call("asset.open", json!({ "path": to, "location": [2, 0, 0] })).unwrap().result;
    let o = other.doc.object(old["object"].as_str().unwrap()).unwrap();
    assert_eq!((o.location, &o.props["asset"]["folder"]), (vec3(2.0, 0.0, 0.0), &json!(to)));
    assert!(other.call("asset.open", json!({ "path": f.dir })).unwrap_err().to_string().contains("asset.list"));
    // the folder alone is enough to go on
    let r = f.s.call("asset.create", json!({ "path": to, "until": "clean" })).unwrap().result;
    assert!(["picture", "views", "model", "clean"].iter().all(|n| step(&r, n) == Some(true)), "{r}");
    // again: nothing is made; fewer faces: only the cleaning
    let r = f.s.call("asset.create", ask.clone()).unwrap().result;
    assert!(["picture", "views", "model", "clean"].iter().all(|n| step(&r, n) == Some(true)), "{r}");
    let mut other = ask.clone();
    other["faces"] = json!(1000);
    let r = f.s.call("asset.create", other).unwrap().result;
    assert_eq!((step(&r, "model"), step(&r, "clean"), models(&f), drawn(&f)), (Some(true), Some(false), 1, 8));
    // more faces, or the word that it gets no head of its own: a finished figure keeps its pictures
    for (k, v) in [("faces", json!(8000)), ("head", json!(false))] {
        let mut other = ask.clone();
        other[k] = v;
        let r = f.s.call("asset.create", other).unwrap().result;
        assert_eq!((step(&r, "views"), step(&r, "model"), drawn(&f)), (Some(true), Some(true), 8), "{k}: {r}");
    }
    // a view corrected by hand changes the cleaning, the first view also the model
    std::fs::copy(to.join("steps/back.png"), to.join("steps/side.png")).unwrap();
    let r = f.s.call("asset.create", ask.clone()).unwrap().result;
    assert_eq!((step(&r, "views"), step(&r, "model"), step(&r, "clean")), (Some(true), Some(true), Some(false)));
    std::fs::copy(to.join("steps/back.png"), to.join("steps/front.png")).unwrap();
    let r = f.s.call("asset.create", ask.clone()).unwrap().result;
    assert_eq!((step(&r, "views"), step(&r, "model"), models(&f)), (Some(true), Some(false), 2));
    // once more on demand, and the steps before it stay
    let mut again = ask.clone();
    again["redo"] = json!(["model"]);
    let r = f.s.call("asset.create", again).unwrap().result;
    assert_eq!((step(&r, "views"), step(&r, "model"), models(&f)), (Some(true), Some(false), 3));
    // it makes something else three times: no asset, the same call says so at once, new tries on demand
    std::fs::copy(f.dir.join("engine/other.glb"), f.dir.join("engine/model.glb")).unwrap();
    let mut other = ask.clone();
    other["redo"] = json!(["model"]);
    for (ask, made) in [(&other, 6), (&ask, 6), (&other, 9)] {
        let e = f.s.call("asset.create", ask.clone()).unwrap_err().to_string();
        assert!(e.contains("nothing like the picture") && models(&f) == made, "{} {e}", models(&f));
    }
    // the generator fails: what was there stays, the document as well, and the error says how to go on
    std::fs::write(f.dir.join("engine/mode"), "memory").unwrap();
    let before = f.s.doc.objects.len();
    let mut more = ask;
    more["redo"] = json!(["model"]);
    let e = f.s.call("asset.create", more).unwrap_err().to_string();
    let t = f.s.call("asset.list", json!({ "path": to })).unwrap().result["assets"][0].clone();
    assert!(t["failed"]["step"] == "model" && t["failed"]["text"].as_str().unwrap().contains("memory") && t["finished"] == json!(false), "{t}");
    assert!(e.contains("memory") && e.contains("goes on from here") && f.s.doc.objects.len() == before, "{e}");
}
/// Painted by a brush that mixes up its colours, gives a breast plate to bare skin and colours the belt: only what
/// fits its place is stiff, and two shin guards are two things.
#[test]
fn stiff_parts_fit_their_place() {
    let (skin, steel, brown) = (vec3(0.1, 0.3, 0.05), vec3(0.3, 0.3, 0.32), vec3(0.2, 0.08, 0.03));
    let (red, blue, cyan, yellow) = (Vec3::X, Vec3::Z, vec3(0.0, 1.0, 1.0), vec3(1.0, 1.0, 0.0));
    // from, to, its colour, and how it was painted
    let boxes = [
        ([-0.2, -0.1, 0.3], [0.2, 0.1, 0.75], skin, yellow),
        ([-0.06, -0.05, 0.75], [0.06, 0.05, 0.8], skin, skin),
        ([-0.14, -0.12, 0.8], [0.14, 0.12, 0.93], skin, skin),
        ([-0.16, -0.14, 0.93], [0.16, 0.14, 1.05], steel, red),
        ([-0.21, -0.11, 0.4], [0.21, 0.11, 0.46], brown, red),
        ([0.2, -0.05, 0.62], [0.42, 0.05, 0.72], skin, skin),
        ([-0.42, -0.05, 0.62], [-0.2, 0.05, 0.72], skin, skin),
        ([0.36, -0.05, 0.36], [0.44, 0.05, 0.66], skin, skin),
        ([-0.44, -0.05, 0.36], [-0.36, 0.05, 0.66], skin, skin),
        ([0.06, -0.05, 0.0], [0.16, 0.05, 0.3], skin, skin),
        ([-0.16, -0.05, 0.0], [-0.06, 0.05, 0.3], skin, skin),
        ([0.04, -0.08, 0.04], [0.18, 0.08, 0.24], steel, blue),
        ([-0.18, -0.08, 0.04], [-0.04, 0.08, 0.24], steel, cyan),
    ];
    let (mut pos, mut quads, mut colors) = (vec![], vec![], vec![]);
    for (a, b, own, paint) in &boxes {
        let n = pos.len() as u32;
        pos.extend((0..8).map(|i| vec3(if i & 1 > 0 { b[0] } else { a[0] }, if i & 2 > 0 { b[1] } else { a[1] }, if i & 4 > 0 { b[2] } else { a[2] })));
        quads.extend([[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].map(|q| q.map(|i| i + n)));
        colors.extend([(*own, *paint); 6]);
    }
    let m = Mesh::from_polygons(pos, &quads, &[]).unwrap();
    let r = RenderMesh::from_mesh(&m);
    let picture = |painted: bool| {
        let shape = genga_gen::likeness::Shape { pos: r.positions.to_vec(), tri: r.indices.to_vec(), color: r.tri_face.iter().map(|f| { let c = colors[*f as usize]; if painted { c.1 } else { c.0 } }).collect() };
        let eye = genga_gen::likeness::Eye { azimuth: 0.0, elevation: 0.0, roll: 0.0, fov: 0.4, center: r.bounds.center(), radius: r.bounds.size().length() * 0.5, scale: 2.2, shift: genga_core::glam::vec2(0.5, 0.5) };
        (genga_gen::likeness::look(&shape, &eye, 512), eye)
    };
    let seen = [parts::Seen { before: picture(false).0, after: picture(true).0, eye: picture(false).1 }];
    let look = parts::Look { color: colors.iter().map(|c| c.0).collect(), gray: colors.iter().map(|c| c.0 == steel).collect(), metal: None };
    let names = parts::find(&m, &seen, Kind::Human, &look, false);
    let of = |k: usize| names[k * 6].as_deref();
    assert_eq!([of(0), of(3), of(4), of(11), of(12)], [None, Some("helmet"), None, Some("shin_left"), Some("shin_right")]);
    assert_eq!(parts::store(&mut m.clone(), &names).values().copied().collect::<Vec<_>>(), [6, 6, 6]);
}
/// For looking at the stiff parts of finished assets: GENGA_RAW = `steps` folders, GENGA_SHOTS = folder.
#[test]
#[ignore]
fn stiff_parts_of_assets() {
    let (Ok(dirs), Ok(to)) = (std::env::var("GENGA_RAW"), std::env::var("GENGA_SHOTS")) else { return };
    let mut pics = vec![];
    for dir in dirs.split(':') {
        let at = |f: &str| Path::new(dir).join(f);
        let mut s = Session::with(genga_core::file::load(at("clean.genga")).unwrap().doc);
        let object = s.doc.objects.iter().find(|(_, o)| o.props.contains_key("asset")).unwrap().0.clone();
        let views: Vec<(PathBuf, &'static str)> = [("front.png", "front"), ("back.png", "back")].into_iter().map(|(f, a)| (at(f), a)).collect();
        let shape = made::object_shape(&mut s, &object).unwrap();
        let seen: Vec<parts::Seen> = made::sides(&shape, &views).unwrap().into_iter().map(|(file, _, eye)| parts::Seen { before: genga_gen::picture::read(&file).unwrap(), after: genga_gen::picture::read(&at(&parts_of(&file.file_name().unwrap().to_string_lossy()))).unwrap(), eye }).collect();
        let image = |k: &str| s.doc.images.iter().find(|(n, _)| n.starts_with(&object) && n.to_lowercase().contains(k)).and_then(|(_, i)| genga_gen::picture::decode(&i.packed).ok());
        println!("{dir}: {:?}", s.doc.images.keys().collect::<Vec<_>>());
        let color = image("color").unwrap();
        let material = s.doc.object(&object).unwrap().materials.first().cloned().flatten().or(s.doc.mesh_of(&object).unwrap().materials.first().cloned().flatten()).unwrap();
        let metal = genga_io::paint::level(&s.doc, &material, "Metallic", 512);
        let m = s.doc.mesh_of_mut(&object).unwrap();
        let old = m.vertex_groups.len();
        let names = parts::find(m, &seen, Kind::Human, &parts::look(m, &color, Some(&metal)), true);
        println!("{old} groups before; {:?}", parts::store(&mut m.clone(), &names));
        let all: Vec<&String> = names.iter().flatten().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let r = RenderMesh::from_mesh(m);
        let tint = |f: usize| names[f].as_ref().map_or(vec3(0.6, 0.6, 0.6), |n| { let h = all.iter().position(|a| *a == n).unwrap() as f32 * 2.4; vec3(0.5 + 0.5 * h.cos(), 0.5 + 0.5 * (h + 2.1).cos(), 0.5 + 0.5 * (h + 4.2).cos()) });
        for from in [vec3(-0.35, -1.0, 0.15), vec3(0.35, 1.0, 0.15)] {
            let items: Vec<Mesh> = std::iter::once(None).chain(all.iter().map(|n| Some((*n).clone()))).map(|n| {
                let faces: Vec<[u32; 3]> = r.indices.iter().zip(&r.tri_face).filter(|(_, f)| names[**f as usize] == n).map(|(t, _)| *t).collect();
                Mesh::from_polygons(r.positions.to_vec(), &faces, &[]).unwrap()
            }).collect();
            let list: Vec<preview::Item> = items.iter().enumerate().map(|(i, x)| preview::Item { mesh: x, transform: Affine3A::IDENTITY, color: if i == 0 { [0.6; 3] } else { tint(names.iter().position(|k| k.as_ref() == Some(all[i - 1])).unwrap()).to_array() }, edges: false }).collect();
            let p = preview::view(&list, -from.normalize(), 520, 520);
            pics.push(RgbaImage::from_fn(520, 520, |x, y| { let c = p.rgb[(y * 520 + x) as usize]; image::Rgba([c[0], c[1], c[2], 255]) }));
        }
    }
    let mut out = RgbaImage::new(520 * 4, 520 * pics.len().div_ceil(4) as u32);
    pics.iter().enumerate().for_each(|(i, p)| image::imageops::replace(&mut out, p, (i % 4 * 520) as i64, (i / 4 * 520) as i64));
    out.save(Path::new(&to).join("stiff.png")).unwrap();
}
/// Better words for a picture that was painted wrong are not an order for another thing.
#[test]
fn new_words_keep_the_picture_of_the_folder() {
    let dir = std::env::temp_dir().join(format!("genga-words-{}", std::process::id()));
    let steps = dir.join("steps");
    std::fs::create_dir_all(&steps).unwrap();
    std::fs::write(steps.join("picture.png"), "").unwrap();
    let s = Session::with(Doc::empty());
    let go_on = |first: Value| {
        std::fs::write(steps.join("call.json"), first.to_string()).unwrap();
        let again = json!({ "path": dir, "words": "a smith in long trousers", "redo": ["views"] });
        shelf::go_on(&s, serde_json::from_value(again).unwrap()).unwrap()
    };
    let p = go_on(json!({ "picture": "gone.png", "words": "a smith", "moves": ["walk"], "faces": 9000 }));
    assert_eq!((p.picture.as_deref(), p.words.as_deref(), p.faces), (steps.join("picture.png").to_str(), Some("a smith in long trousers"), Some(9000)));
    assert!(p.moves.as_deref() == Some(&["walk".to_string()]) && p.redo == [Step::Views]);
    // painted from words: other words paint another one
    let p = go_on(json!({ "words": "a smith", "faces": 9000 }));
    assert_eq!((p.picture, p.faces), (None, None));
    std::fs::remove_dir_all(dir).unwrap();
}
