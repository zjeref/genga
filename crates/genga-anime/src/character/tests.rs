//! What must hold for every character.

use super::{body::BONES, build::*, faces, head::HeadShape, paint, presets, spec::*};
use genga_core::*;
use std::collections::HashSet;

fn make(v: Value) -> (Doc, Made) {
    let mut d = Doc::default();
    let m = create(&mut d, "A", &serde_json::from_value(v).unwrap()).unwrap();
    (d, m)
}
fn check(name: &str, d: &Doc, m: &Made) {
    let rig = d.object(&m.name).unwrap();
    let ObjectData::Armature(data) = &rig.data else { panic!() };
    let bones = &d.armature(data).unwrap().bones;
    assert!(BONES.iter().all(|b| bones.contains_key(*b)), "{name}: bones");
    assert!((10_000..75_000).contains(&m.faces), "{name}: {} faces", m.faces);
    for o in &m.objects {
        let mesh = d.mesh_of(o).unwrap();
        mesh.validate().unwrap_or_else(|e| panic!("{name}, {o}: {e}"));
        assert!(mesh.positions.iter().all(|p| p.is_finite()), "{name}, {o}: places");
        assert!(mesh.vertex_groups.iter().all(|g| bones.contains_key(g)), "{name}, {o}: a weight without a bone");
        for w in mesh.deform.offsets.windows(2) {
            let sum: f32 = mesh.deform.weights[w[0] as usize..w[1] as usize].iter().map(|w| w.weight).sum();
            assert!((sum - 1.0).abs() < 1e-3, "{name}, {o}: weights make {sum}");
        }
    }
}

#[test]
fn every_character_and_outfit_is_sound() {
    for (n, v) in presets::cast() {
        let (d, m) = make(v);
        check(n, &d, &m);
    }
    for n in presets::outfits().keys() {
        let (d, m) = make(json!({ "outfit": { "preset": n }, "seed": 5 }));
        check(n, &d, &m);
    }
}
#[test]
fn every_word_makes_something() {
    for w in HairStyle::ALL {
        let (d, m) = make(json!({ "hair": { "style": w } }));
        check(&w.word(), &d, &m);
        assert_eq!(m.objects.iter().any(|o| o.contains("Hair")), *w != HairStyle::Bald, "{}", w.word());
    }
    let each = |part: &str, words: Vec<Value>| {
        for w in words {
            let (d, m) = make(json!({ "outfit": { part: w } }));
            check(&format!("{part} {w}"), &d, &m);
        }
    };
    each("top", Top::ALL.iter().map(|w| json!(w)).collect());
    each("bottom", Bottom::ALL.iter().map(|w| json!(w)).collect());
    each("over", Over::ALL.iter().map(|w| json!(w)).collect());
    each("shoes", Shoes::ALL.iter().map(|w| json!(w)).collect());
    each("socks", Socks::ALL.iter().map(|w| json!(w)).collect());
}
#[test]
fn the_body_is_the_same_on_both_sides_and_looks_outwards() {
    let (d, _) = make(json!({ "outfit": { "preset": "sport" } }));
    let m = d.mesh_of("A Body").unwrap();
    let key = |p: Vec3| ((p.x * 5000.0).round() as i32, (p.y * 5000.0).round() as i32, (p.z * 5000.0).round() as i32);
    let all: HashSet<_> = m.positions.iter().map(|p| key(*p)).collect();
    let near = |p: Vec3| { let k = key(p); (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| all.contains(&(k.0 + x, k.1 + y, k.2 + z))))) };
    let odd = m.positions.iter().filter(|p| !near(**p * vec3(-1.0, 1.0, 1.0))).count();
    assert_eq!(odd, 0, "of {}", m.vert_count());
    for o in ["A Face", "A Hair", "A Shoes"] {
        let m = d.mesh_of(o).unwrap();
        let volume: f32 = m.faces().map(|f| { let p: Vec<Vec3> = f.iter().map(|v| m.positions[*v as usize]).collect(); (1..p.len() - 1).map(|i| p[0].dot(p[i].cross(p[i + 1]))).sum::<f32>() }).sum();
        assert!(volume > 0.0, "{o} is inside out");
    }
    // fingers too: seen from the outside every surface shows its front
    let against = (0..m.face_count()).filter(|f| {
        let c = m.face_range(*f);
        let p: Vec<Vec3> = m.corner_verts[c.clone()].iter().map(|v| m.positions[*v as usize]).collect();
        let n: Vec3 = (1..p.len() - 1).map(|i| (p[i] - p[0]).cross(p[i + 1] - p[0])).sum();
        n.dot(m.corner_normals[c].iter().sum()) < 0.0
    });
    let against: Vec<Vec3> = against.map(|f| m.positions[m.corner_verts[m.face_range(f).start] as usize]).collect();
    // the thumb lies in a fold of the palm
    assert!(against.len() < 100, "{} of {} faces look inwards: {against:?}", against.len(), m.face_count());
}
#[test]
fn every_expression_moves_the_face() {
    let (d, _) = make(json!({}));
    let m = d.mesh_of("A Face").unwrap();
    let base = &m.shape_keys[0].positions;
    for k in &m.shape_keys[1..] {
        let far = k.positions.iter().zip(base.iter()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        assert!(far > 0.0008, "{}: {far}", k.name);
        assert!(far < 0.08, "{}: {far}", k.name);
    }
    let ObjectData::Armature(a) = &d.object("A").unwrap().data else { panic!() };
    let known = &d.armature(a).unwrap().expressions;
    assert!(EXPRESSIONS.iter().all(|e| known.contains_key(*e)));
}
#[test]
fn the_same_words_make_the_same_person_and_another_number_another() {
    let print = |seed: u64| { let (d, m) = make(json!({ "seed": seed })); (m.height, m.faces, d.mesh_of("A Face").unwrap().positions.iter().map(|p| p.to_array().map(f32::to_bits)).collect::<Vec<_>>()) };
    assert_eq!(print(3), print(3));
    let all: HashSet<_> = (1..=8).map(|s| print(s).2).collect();
    assert_eq!(all.len(), 8);
}
#[test]
fn a_skirt_goes_with_the_thighs() {
    let (d, _) = make(json!({ "outfit": { "preset": "school_blazer" } }));
    let pose = &d.object("A").unwrap().pose;
    for b in ["LeftSkirtFront", "RightSkirtFront", "SkirtMiddle", "LeftSkirtBack"] {
        assert!(!pose.bones[b].constraints.is_empty(), "{b}");
    }
}
#[test]
fn a_new_character_stands_with_its_arms_down_beside_the_clothes() {
    for (n, v) in presets::cast() {
        let (d, m) = make(v);
        let rig = d.object(&m.name).unwrap();
        let ObjectData::Armature(a) = &rig.data else { panic!() };
        let bones = &d.armature(a).unwrap().bones;
        // the way a bone points in the pose, from the turns of its parents
        let way = |chain: &[&str]| {
            let q = chain.iter().fold(Quat::IDENTITY, |q, b| { let r = bones[*b].rest_rotation(); q * r * rig.pose.bones[*b].rotation_quaternion * r.inverse() });
            let b = &bones[*chain.last().unwrap()];
            q * (b.tail - b.head).normalize()
        };
        for (side, x) in [("Left", 1.0), ("Right", -1.0)] {
            let [arm, fore, finger] = ["UpperArm", "LowerArm", "MiddleProximal"].map(|b| format!("{side}{b}"));
            let (u, f) = (way(&[&arm]), way(&[&arm, &fore]));
            assert!(u.z < -0.9 && u.x * x > 0.0, "{n}: {u}");
            assert!(f.z < -0.85 && f.y < -0.1, "{n}: {f}");
            assert!(way(&[&finger]).z < bones[&finger].tail.z - bones[&finger].head.z, "{n}: fingers bend to the palm");
        }
    }
}

/// Mesh of an object as it is posed.
fn posed(d: &Doc, e: &mut genga_eval::Evaluator, object: &str) -> Mesh {
    let scene = e.eval(d, 1.0, genga_eval::Quality::Render);
    let i = scene.instances.iter().find(|i| &*i.object == object).unwrap();
    let mut m = (**d.mesh_of(object).unwrap()).clone();
    let mut to = m.positions.to_vec();
    for (p, v) in i.mesh.positions.iter().zip(i.mesh.vert_source.iter()) {
        to[*v as usize] = i.transform.transform_point3(*p);
    }
    m.positions = to.into();
    m
}
#[test]
fn waistbands_stay_covered() {
    let sit: &[(&str, f32)] = &[("LeftUpperLeg", -90.0), ("RightUpperLeg", -90.0), ("LeftLowerLeg", 90.0), ("RightLowerLeg", 90.0)];
    let bend: &[(&str, f32)] = &[("Spine", 25.0), ("Chest", 20.0), ("Hips", 10.0)];
    let mut bad = vec![];
    let mut cast: Vec<(String, Value)> = vec![];
    for top in Top::ALL.iter().filter(|t| **t != Top::None) {
        for bottom in [Bottom::PleatedSkirt, Bottom::Skirt, Bottom::LongSkirt, Bottom::Jeans, Bottom::Trousers] {
            cast.push((format!("{} {}", top.word(), bottom.word()), json!({ "outfit": { "top": top, "bottom": bottom, "over": "none", "socks": "none", "shoes": "none" }, "hair": { "style": "bald" }, "accessories": [] })));
        }
    }
    for (n, v) in [("chibi", json!({ "style": "chibi" })), ("child", json!({ "age": 8 })), ("heavy", json!({ "age": 40, "build": 0.8 })), ("man", json!({ "gender": "male" }))] {
        for o in ["school_sailor", "hoodie", "summer_dress"] {
            let mut v = v.clone();
            (v["outfit"], v["hair"]) = (json!({ "preset": o }), json!({ "style": "bald" }));
            if n != "man" || o == "hoodie" {
                cast.push((format!("{n} {o}"), v));
            }
        }
    }
    for (n, v) in cast {
        let (mut d, _) = make(v);
        let mut e = genga_eval::Evaluator::new();
        let (top, low) = (d.mesh_of("A Top").unwrap().clone(), d.mesh_of("A Bottom").unwrap().clone());
        let trunk = |m: &Mesh| m.positions.iter().filter(|p| p.x.abs() < 0.03).map(|p| p.z).fold(f32::MAX, f32::min);
        let (hem, waist) = (trunk(&top), low.positions.iter().map(|p| p.z).fold(0.0, f32::max));
        // what lies in the overlap and looks outwards; the longer overlap belongs to a top that hangs over
        let ring = |m: &Mesh, a: f32, b: f32| -> Vec<usize> {
            let n = m.vert_normals();
            m.positions.iter().enumerate().filter(|(i, p)| p.z > a && p.z < b && p.x.abs() < 0.14 && n[*i].dot(vec3(p.x, p.y - 0.01, 0.0).normalize_or(Vec3::X)) > 0.6).map(|(i, _)| i).collect()
        };
        // which of the two is outside
        let word = |k: &str| super::build::spec_of(&d, "A").unwrap().person().map(|p| if k == "top" { p.top.kind.word() } else { p.bottom.kind.word() }).unwrap();
        let (t, b) = (word("top"), word("bottom"));
        let over = matches!(&*t, "hoodie" | "sailor" | "gakuran") || !b.contains("skirt") && !(matches!(&*t, "shirt" | "blouse") && b == "trousers");
        let (inner, at) = if over { ("A Bottom", ring(&low, hem + if t == "hoodie" { 0.065 } else { 0.028 }, waist - 0.02)) } else { ("A Top", ring(&top, hem - 1.0, waist - 0.02)) };
        for (pose, turns) in [("standing", &[][..]), ("bending", bend), ("sitting", sit)] {
            // trousers fold at the groin together with the shirt
            if pose == "sitting" && !b.contains("skirt") {
                continue;
            }
            let a = match &d.object("A").unwrap().data { ObjectData::Armature(a) => d.armature(a).unwrap().clone(), _ => panic!() };
            let mut p = d.object("A").unwrap().pose.clone();
            for (b, degrees) in turns {
                let r = a.bones[*b].rest_rotation();
                p.bones.entry(b.to_string()).or_default().rotation_quaternion = r.inverse() * Quat::from_rotation_x(degrees.to_radians()) * r;
            }
            let before = std::mem::replace(&mut d.object_mut("A").unwrap().pose, p);
            let (t, l) = (posed(&d, &mut e, "A Top"), posed(&d, &mut e, "A Bottom"));
            d.object_mut("A").unwrap().pose = before;
            let (own, cover) = if inner == "A Top" { (&t, &l) } else { (&l, &t) };
            let normals = own.vert_normals();
            let cover = genga_geo::bvh::MeshBvh::new(cover);
            let seen: Vec<usize> = at.iter().copied().filter(|i| cover.ray(own.positions[*i] + normals[*i] * 1e-5, normals[*i], 0.15).is_none()).collect();
            if !seen.is_empty() {
                let p = if inner == "A Top" { &top } else { &low }.positions[seen[0]];
                bad.push(format!("{n}, {pose}: {} of {} places of {inner} come through, at rest at {p:.3}", seen.len(), at.len()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_call_opens_the_mouth_as_wide_as_it_is_drawn() {
    // measured on drawings: 0.63 of the distance of the eyes
    for v in [json!({}), json!({ "age": 8 }), json!({ "gender": "male", "age": 40 })] {
        let h = HeadShape::new(&serde_json::from_value::<Spec>(v.clone()).unwrap().person().unwrap());
        let tall = |n: &str| { let f = faces::faces().into_iter().find(|f| f.name == n).unwrap(); let [a, b] = h.lipline(0.0, &f.pose.mouth); (a.y - b.y) / (2.0 * h.eye.x) };
        assert!((0.55..0.72).contains(&tall("callOut")), "{v}: {}", tall("callOut"));
        assert!(tall("callOut") > tall("shout") && tall("shout") > tall("happy"), "{v}");
    }
}
#[test]
fn the_fringe_is_a_row_of_points_with_gaps() {
    for style in ["hime", "bob"] {
        let (d, m) = make(json!({ "hair": { "style": style, "fringe": "blunt" } }));
        let hair = d.mesh_of("A Hair").unwrap();
        // lowest hair in front of the forehead, every 3 mm
        let front = hair.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let mut low = [f32::MAX; 40];
        for f in hair.faces() {
            let p: Vec<Vec3> = f.iter().map(|v| hair.positions[*v as usize]).collect();
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                for t in 0..=20 {
                    let q = a.lerp(b, t as f32 / 20.0);
                    let at = ((q.x + 0.060) / 0.003).floor();
                    if (0.0..40.0).contains(&at) && q.y < front + 0.05 { low[at as usize] = low[at as usize].min(q.z) }
                }
            }
        }
        // points: lower than everything 6 mm to both sides by at least 2.5 mm
        let points = (2..38).filter(|i| low[*i] <= low[i - 1].min(low[i + 1]) && low[i - 2].max(low[i + 2]) - low[*i] > 0.0016 * m.height).count();
        assert!(points >= 4, "{style}: {points} points in {low:?}");
    }
}
#[test]
fn lines_of_the_eyes_can_be_switched_off() {
    let width = |v: Value| {
        let (d, _) = make(json!({ "eyes": v }));
        ["A Lashes", "A Iris L", "A Brows", "A Face Lines"].map(|m| {
            let n = d.material(m).unwrap().node_tree.nodes.values().find(|n| n.kind == "ShaderNodeMath").cloned();
            n.map_or(0.0, |n| n.inputs["Value_001"].as_f32())
        })
    };
    assert!(width(json!({})).iter().all(|w| *w > 0.3));
    assert_eq!(width(json!({ "lines": 0 })), [0.0; 4]);
}
#[test]
fn a_forearm_turns_along_its_length() {
    let (mut d, _) = make(json!({ "outfit": { "preset": "sport" } }));
    let mut e = genga_eval::Evaluator::default();
    d.object_mut("A").unwrap().pose.bones.values_mut().for_each(|b| b.rotation_quaternion = Quat::IDENTITY);
    let rest = posed(&d, &mut e, "A Body");
    let ObjectData::Armature(a) = &d.object("A").unwrap().data else { panic!() };
    let arm = d.armature(a).unwrap().bones["LeftLowerArm"].clone();
    d.object_mut("A").unwrap().pose.bones.get_mut("LeftLowerArm").unwrap().rotation_quaternion = Quat::from_rotation_y(1.5);
    let turned = posed(&d, &mut e, "A Body");
    let way = arm.tail - arm.head;
    // how far the skin goes around, radians, at a place between elbow 0 and wrist 1
    let at = |from: f32, to: f32| {
        let mut most = 0f32;
        for (p, q) in rest.positions.iter().zip(&turned.positions) {
            let t = (*p - arm.head).dot(way) / way.length_squared();
            let r = (*p - arm.head).reject_from(way).length();
            if (from..to).contains(&t) && (0.012..0.06).contains(&r) { most = most.max(p.distance(*q) / r) }
        }
        most
    };
    assert!(at(-0.02, 0.06) < 0.65, "elbow {}", at(-0.02, 0.06));
    assert!((0.6..1.1).contains(&at(0.4, 0.5)), "middle {}", at(0.4, 0.5));
    assert!(at(0.88, 0.95) > 1.1, "wrist {}", at(0.88, 0.95));
}
#[test]
fn a_light_figure_is_ready_for_a_game() {
    for (who, budget) in [("sailor_girl", 15_000), ("office_man", 12_000), ("child", 5000), ("chibi_girl", 9000)] {
        let mut v = presets::cast()[who].clone();
        v["faces"] = json!(budget);
        let (d, m) = make(v);
        assert_eq!(m.objects, ["A Body", "A Face"], "{who}");
        assert!((budget * 9 / 10..=budget).contains(&m.faces), "{who}: {} of {budget}", m.faces);
        assert_eq!((d.materials.len(), d.images.len()), (1, 2), "{who}");
        let ObjectData::Armature(data) = &d.object("A").unwrap().data else { panic!() };
        let a = d.armature(data).unwrap();
        // the bones of Godot's human, a few that swing, nothing else
        let human = |n: &str| GODOT_HUMAN.iter().find(|h| h.godot == n);
        for (n, b) in &a.bones {
            match human(n) {
                Some(h) => {
                    assert_eq!(b.parent.as_deref().unwrap_or(""), h.parent, "{who}: {n}");
                    let arm = ["Arm", "Hand", "Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|p| n.contains(p));
                    let down = if !arm { 0.0 } else if n.starts_with("Left") { super::body::SLOPE } else { -super::body::SLOPE };
                    let apart = b.rest_rotation().angle_between(Quat::from_rotation_y(down.to_radians()) * h.rotation());
                    assert!(apart < 0.75, "{who}: {n} lies {} degrees off", apart.to_degrees());
                }
                None => assert!(a.springs.iter().any(|s| s.bones.contains(n)), "{who}: {n} is no human bone and does not swing"),
            }
        }
        assert!(GODOT_HUMAN.iter().all(|h| h.role == "jaw" || a.bones.contains_key(h.godot)), "{who}");
        assert!(a.bones.len() <= 55 + 45, "{who}: {} bones", a.bones.len());
        assert!(d.object("A").unwrap().pose.bones.values().all(|b| b.constraints.is_empty()));
        for o in &m.objects {
            let mesh = d.mesh_of(o).unwrap();
            mesh.validate().unwrap_or_else(|e| panic!("{who}, {o}: {e}"));
            for w in mesh.deform.offsets.windows(2) {
                let w = &mesh.deform.weights[w[0] as usize..w[1] as usize];
                assert!((1..=4).contains(&w.len()) && (w.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-3, "{who}, {o}: {w:?}");
            }
            assert!(mesh.uv_maps[0].data.iter().all(|u| u.min_element() >= 0.0 && u.max_element() <= 1.0), "{who}, {o}: outside of the picture");
            assert!(mesh.vertex_groups.iter().all(|g| a.bones.contains_key(g)), "{who}, {o}");
        }
        let face = d.mesh_of("A Face").unwrap();
        assert_eq!(face.shape_keys.len(), 18, "{who}");
        for k in &face.shape_keys[1..] {
            let far = k.positions.iter().zip(face.positions.iter()).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
            assert!(far > 0.001 * m.height, "{who}: {} moves only {far}", k.name);
        }
    }
    assert!(serde_json::from_value::<Spec>(json!({ "faces": 100 })).unwrap().person().is_err());
}
#[test]
fn a_skirt_has_dark_shorts_below_and_stays_closed() {
    let outfits = [json!({ "bottom": { "type": "skirt" } }), json!({ "bottom": { "type": "long_skirt" } }), json!({ "top": { "type": "dress" } })];
    for outfit in &outfits {
        let mut dark = Vec3::ZERO;
        for faces in [0, 12_000] {
            let (d, _) = make(json!({ "gender": "female", "age": 25, "outfit": outfit, "faces": faces }));
            let ObjectData::Armature(data) = &d.object("A").unwrap().data else { panic!() };
            let a = d.armature(data).unwrap();
            let skirt: Vec<_> = a.springs.iter().filter(|s| s.name.starts_with("Skirt")).collect();
            // in a light figure the front and the sides lie on the thighs, the rest hangs from the hips
            let lies = |s: &&&SpringChain| faces > 0 && a.bones[&s.bones[0]].head.y < 0.05 && a.bones[&s.bones[0]].parent.as_deref().is_some_and(|p| p.ends_with("UpperLeg"));
            assert!(!skirt.is_empty() && skirt.iter().all(|s| if lies(&s) { s.limit == 10.0 && !s.hang } else { s.limit == 35.0 && s.hang }), "{outfit}, {faces}");
            assert_eq!(skirt.iter().filter(|s| lies(s)).count(), if faces > 0 { 6 } else { 0 }, "{outfit}");
            let thigh = &a.bones["LeftUpperLeg"];
            let middle = (thigh.head.z + thigh.tail.z) / 2.0;
            // the lowest place that has the colour of the shorts
            let mut low = f32::MAX;
            if faces == 0 {
                let c = d.materials["A Under"].diffuse_color.unwrap();
                dark = paint::screen([c[0], c[1], c[2]]);
                assert!(dark.max_element() < 0.35, "{outfit}: {dark}");
                for o in d.objects.keys().filter(|o| d.mesh_of(o).is_ok()) {
                    let m = d.mesh_of(o).unwrap();
                    let slot = m.materials.iter().position(|m| m.as_deref() == Some("A Under"));
                    (0..m.face_count()).filter(|f| Some(m.material_of(*f) as usize) == slot).for_each(|f| m.face_range(f).for_each(|c| low = low.min(m.positions[m.corner_verts[c] as usize].z)));
                }
            } else {
                let i = image::load_from_memory(&d.images["A Color"].packed).unwrap().into_rgb8();
                let m = d.mesh_of("A Body").unwrap();
                for (c, uv) in m.uv_maps[0].data.iter().enumerate() {
                    let p = i.get_pixel((uv.x * i.width() as f32) as u32, ((1.0 - uv.y) * i.height() as f32) as u32);
                    if (Vec3::from(p.0.map(|v| v as f32 / 255.0)) - dark).abs().max_element() < 0.01 {
                        low = low.min(m.positions[m.corner_verts[c] as usize].z);
                    }
                }
            }
            assert!(low < middle, "{outfit}, {faces}: the shorts end at {low}, the middle of the thigh is at {middle}");
        }
    }
}
