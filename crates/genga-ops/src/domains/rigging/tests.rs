//! What works without the networks: cutting, chains, held things.
use crate::*;
use genga_core::*;

fn scene(ops: &[(&str, Value)]) -> Session {
    let mut s = Session::new();
    s.call("scene.clear", json!({})).unwrap();
    ops.iter().for_each(|(op, p)| { s.call(op, p.clone()).unwrap(); });
    s
}
fn origin(s: &mut Session, n: &str) -> Vec3 {
    s.matrix_world(n).unwrap().translation.into()
}
fn volume(s: &mut Session, n: &str) -> f32 {
    let t = s.matrix_world(n).unwrap();
    let m = s.doc.mesh_of(n).unwrap();
    m.validate().unwrap();
    let p: Vec<Vec3> = m.positions.iter().map(|p| t.transform_point3(*p)).collect();
    m.triangulate().0.iter().map(|t| { let [a, b, c] = t.map(|c| p[m.corner_verts[c as usize] as usize]); a.dot(b.cross(c)) / 6.0 }).sum()
}

#[test]
fn a_chest_gets_a_hollow_lid_with_its_origin_on_the_hinge() {
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Chest", "size": [0.8, 0.5, 0.6], "location": [0.2, 0, 0.3] }))]);
    let r = s.call("asset.rig", json!({ "object": "Chest", "kind": "openable", "points": { "gap": [0, 0, 0.4] } })).unwrap().result;
    assert_eq!(r["parts"], json!(["lid"]));
    assert!(r["armature"].is_null());
    let at = origin(&mut s, "lid");
    assert!(at.distance(vec3(0.2, 0.25, 0.4)) < 1e-3, "{at}");
    let o = s.doc.objects["lid"].clone();
    assert_eq!((o.parent.as_deref(), &o.props["joint"]), (Some("Chest"), &json!("hinge")));
    assert_eq!(s.doc.objects["Chest"].props["asset_kind"], "openable");
    // without the lid, which is a child of it
    let t = s.matrix_world("Chest").unwrap();
    let b = s.doc.mesh_of("Chest").unwrap().bounds().transformed(&t);
    let l = s.bounds("lid").unwrap();
    assert!((b.max.z - 0.4).abs() < 1e-4 && (l.min.z - 0.4).abs() < 1e-4);
    // walls, not blocks
    let (v, w) = (volume(&mut s, "Chest"), volume(&mut s, "lid"));
    assert!(v > 0.01 && v < 0.5 * 0.8 * 0.5 * 0.4 && w > 0.01 && w < 0.9 * 0.8 * 0.5 * 0.2, "{v} {w}");
    // a positive turn around `axis` opens it
    let axis = Vec3::from(serde_json::from_value::<[f32; 3]>(o.props["axis"].clone()).unwrap());
    s.set_matrix_world("lid", Affine3A::from_rotation_translation(Quat::from_axis_angle(axis, 1.2), vec3(0.2, 0.25, 0.4))).unwrap();
    assert!(s.bounds("lid").unwrap().max.z > 0.8);
    assert!(s.call("asset.rig", json!({ "object": "Chest", "kind": "openable" })).unwrap_err().to_string().contains("already"));
}

/// A house in one piece, with a roof that goes up to a ridge from front to back, and a slab in front of it for a door.
fn house() -> Session {
    let mut s = scene(&[]);
    let front = [[-0.5f32, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 1.0], [-0.5, 0.5]];
    let mut at: Vec<Vec3> = [-0.5f32, 0.5].iter().flat_map(|y| front.map(|[x, z]| vec3(x, *y, z))).collect();
    let mut faces: Vec<Vec<u32>> = vec![(0..5).collect(), (5..10).rev().collect()];
    faces.extend((0..5u32).map(|i| vec![(i + 1) % 5, i, i + 5, (i + 1) % 5 + 5]));
    let n = at.len() as u32;
    at.extend([-0.52f32, -0.505].iter().flat_map(|y| [[-0.1f32, 0.02], [0.1, 0.02], [0.1, 0.35], [-0.1, 0.35]].map(|[x, z]| vec3(x, *y, z))));
    faces.extend([[0, 1, 2, 3], [7, 6, 5, 4], [1, 0, 4, 5], [2, 1, 5, 6], [3, 2, 6, 7], [0, 3, 7, 4]].map(|f: [u32; 4]| f.map(|i| i + n).to_vec()));
    let m = Mesh::from_polygons(at, &faces, &[]).unwrap();
    m.validate().unwrap();
    s.doc.meshes.insert("House".into(), std::sync::Arc::new(m));
    s.doc.add_object("House", Object::new(ObjectData::Mesh("House".into())));
    s
}
#[test]
fn a_house_is_never_torn_open() {
    // seen as one wall from the ground to the roof; with a hinge that somebody gives, the room behind would eat the roof
    for points in [json!({}), json!({ "hinge": [0.5, -0.5, 0.0] })] {
        let mut s = house();
        let old = s.doc.mesh_of("House").unwrap().clone();
        let r = s.call("asset.rig", json!({ "object": "House", "kind": "openable", "points": points })).unwrap();
        assert_eq!((&r.result["parts"], &r.result["kind"]), (&json!([]), &json!("object")), "{}", r.result);
        assert!(r.warnings.iter().any(|w| w.contains("unchanged") && w.contains("stiff.door")), "{:?}", r.warnings);
        assert_eq!(s.doc.objects.len(), 1);
        assert_eq!(s.doc.objects["House"].props["asset_kind"], "object");
        let new = s.doc.mesh_of("House").unwrap();
        assert!(new.positions == old.positions && new.corner_verts == old.corner_verts);
    }
}
#[test]
fn a_door_that_is_marked_opens() {
    let mut s = house();
    let m = s.doc.mesh_of_mut("House").unwrap();
    m.vertex_groups = vec!["stiff.door".into()];
    m.deform = Deform::from_rows(&(0..m.vert_count()).map(|v| if v < 10 { vec![] } else { vec![VertWeight { group: 0, weight: 1.0 }] }).collect::<Vec<_>>());
    let r = s.call("asset.rig", json!({ "object": "House", "kind": "openable" })).unwrap();
    assert_eq!(r.result["parts"], json!(["door_L"]), "{:?}", r.warnings);
    let b = s.bounds("door_L").unwrap();
    assert!((b.size().x - 0.2).abs() < 0.02 && (b.size().z - 0.33).abs() < 0.02, "{b:?}");
    assert!(volume(&mut s, "House") < 0.75 && volume(&mut s, "door_L") > 0.0);
}

#[test]
fn a_truck_in_one_piece_gets_four_wheels() {
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Truck", "size": [1.6, 4, 1], "location": [0, 0, 0.95] }))]);
    for (i, (x, y)) in [(0.75, -1.3), (-0.75, -1.3), (0.75, 1.2), (-0.75, 1.2)].into_iter().enumerate() {
        s.call("object.add", json!({ "type": "cylinder", "name": format!("W{i}"), "size": [0.7, 0.7, 0.3], "rotation": [0, 90, 0], "location": [x, y, 0.35] })).unwrap();
        s.call("mesh.boolean", json!({ "object": "Truck", "with": format!("W{i}"), "operation": "union", "keep": false })).unwrap();
    }
    let r = s.call("asset.rig", json!({ "object": "Truck", "kind": "vehicle" })).unwrap().result;
    let mut names: Vec<&str> = r["parts"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["wheel_BL", "wheel_BR", "wheel_FL", "wheel_FR"]);
    for (n, at, steer) in [("wheel_FL", vec3(0.75, -1.3, 0.35), true), ("wheel_BR", vec3(-0.75, 1.2, 0.35), false)] {
        assert!(origin(&mut s, n).distance(at) < 0.06, "{n} {}", origin(&mut s, n));
        let o = s.doc.objects[n].clone();
        assert_eq!((&o.props["steer"], o.parent.as_deref()), (&json!(steer), Some("Truck")));
        let r = o.props["radius"].as_f64().unwrap();
        assert!((r - 0.35).abs() < 0.03, "{r}");
        assert!(volume(&mut s, n) > 0.06, "{}", volume(&mut s, n));
    }
}

#[test]
fn a_windmill_turns() {
    let mut s = scene(&[
        ("object.add", json!({ "type": "cube", "name": "Mill", "size": [1, 1, 3], "location": [0, 0, 1.5] })),
        ("object.add", json!({ "type": "cube", "name": "A", "size": [2.4, 0.1, 0.25], "location": [0, -0.65, 2.4], "rotation": [0, 20, 0] })),
        ("object.add", json!({ "type": "cube", "name": "B", "size": [0.25, 0.1, 2.4], "location": [0, -0.65, 2.4], "rotation": [0, 20, 0] })),
        ("object.add", json!({ "type": "cylinder", "name": "Shaft", "size": [0.2, 0.2, 0.4], "location": [0, -0.55, 2.4], "rotation": [90, 0, 0] })),
    ]);
    for w in ["A", "B", "Shaft"] {
        s.call("mesh.boolean", json!({ "object": "Mill", "with": w, "operation": "union", "keep": false })).unwrap();
    }
    let r = s.call("asset.rig", json!({ "object": "Mill", "kind": "machine" })).unwrap().result;
    assert_eq!(r["parts"], json!(["rotor"]));
    let at = origin(&mut s, "rotor");
    assert!(vec2(at.x, at.z - 2.4).length() < 0.08, "{at}");
    let b = s.bounds("rotor").unwrap();
    assert!(b.size().x > 2.2 && b.size().y < 0.4, "{b:?}");
}

#[test]
fn a_snake_and_a_tree_get_chains() {
    let mut s = scene(&[
        ("object.add", json!({ "type": "cube", "name": "Snake", "size": [0.1, 2, 0.1], "location": [0, 0, 0.05] })),
        ("mesh.subdivide", json!({ "object": "Snake", "cuts": 9 })),
    ]);
    let r = s.call("asset.rig", json!({ "object": "Snake", "kind": "other" })).unwrap().result;
    let a = s.doc.armature(r["armature"].as_str().unwrap()).unwrap().clone();
    for n in ["root", "head", "body", "body1", "tail"] {
        assert!(a.bones.contains_key(n), "{n}: {:?}", a.bones.keys());
    }
    let place = s.matrix_world(r["armature"].as_str().unwrap()).unwrap();
    assert!(place.transform_point3(a.bones["head"].tail).y < -0.8 && place.transform_point3(a.bones["tail"].tail).y > 0.8);
    let m = s.doc.mesh_of("Snake").unwrap();
    for v in 0..m.vert_count() {
        let w = m.deform.of(v);
        assert!(w.len() <= 4 && (w.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-3);
    }
    // again: the old skeleton goes away
    s.call("asset.rig", json!({ "object": "Snake", "kind": "other" })).unwrap();
    assert_eq!(s.doc.objects.values().filter(|o| matches!(o.data, ObjectData::Armature(_))).count(), 1);
}

/// A doll in one skin; `arm`: the way of its left arm from the shoulder on.
fn body(arm: &[Vec3]) -> Mesh {
    let ball = Primitive::from_name("sphere").unwrap().build();
    let mut parts = vec![];
    let mut rod = |a: Vec3, b: Vec3, r: f32| (0..=8).for_each(|i| parts.push((ball.clone(), Affine3A::from_scale_rotation_translation(Vec3::splat(r), Quat::IDENTITY, a.lerp(b, i as f32 / 8.0)))));
    for x in [1.0f32, -1.0] {
        rod(vec3(0.1 * x, 0.0, 0.92), vec3(0.12 * x, 0.0, 0.5), 0.075);
        rod(vec3(0.12 * x, 0.0, 0.5), vec3(0.13 * x, 0.02, 0.09), 0.055);
        rod(vec3(0.13 * x, 0.02, 0.04), vec3(0.13 * x, -0.14, 0.04), 0.04);
        rod(vec3(0.05 * x, 0.0, 1.42), vec3(0.18 * x, 0.0, 1.42), 0.05);
        let side = vec3(x, 1.0, 1.0);
        arm.windows(2).for_each(|p| rod(p[0] * side, p[1] * side, 0.045));
        rod(vec3(0.05 * x, 0.0, 0.98), vec3(0.06 * x, 0.0, 1.38), 0.12);
    }
    rod(vec3(0.0, 0.0, 1.4), vec3(0.0, 0.0, 1.6), 0.05);
    rod(vec3(0.0, 0.0, 1.65), vec3(0.0, 0.0, 1.7), 0.1);
    let joined = genga_geo::join::join(&parts.iter().map(|(m, t)| genga_geo::join::Part { mesh: m, transform: *t, materials: None }).collect::<Vec<_>>());
    genga_geo::remesh::voxel(&joined, 0.018, true).unwrap()
}
/// The same with a guard around its left shin that reaches over the knee.
fn doll() -> Mesh {
    let mut m = body(&[vec3(0.18, 0.0, 1.42), vec3(0.55, 0.0, 1.0)]);
    m.vertex_groups = vec!["stiff.guard".into()];
    m.deform = Deform::from_rows(&m.positions.iter().map(|p| if p.x > 0.0 && (0.16..0.56).contains(&p.z) { vec![VertWeight { group: 0, weight: 1.0 }] } else { vec![] }).collect::<Vec<_>>());
    m
}
#[test]
fn a_figure_gets_a_skeleton_from_its_shape_and_its_guard_stays_whole() {
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Doll" }))]);
    *s.doc.mesh_of_mut("Doll").unwrap() = doll();
    // a mark whose faces are gone is no fault
    s.doc.mesh_of_mut("Doll").unwrap().vertex_groups.push("stiff.helmet".into());
    let r = s.call("asset.rig", json!({ "object": "Doll", "joints": "shape" })).unwrap();
    // nothing on it touches anything else
    assert!(!r.warnings.iter().any(|w| w.contains("were cut")), "{:?}", r.warnings);
    let r = r.result;
    assert_eq!(r["kind"], "human");
    // a lump is no hand with fingers
    assert_eq!(r["fingers"], json!({ "left": false, "right": false }));
    // only a collarbone turned by 60 degrees, twice as far as a real one goes, may tear a few edges
    let torn = r["skin"]["torn_edges"].as_object().unwrap();
    assert!(torn.keys().all(|b| b.ends_with("Shoulder")) && torn.values().filter_map(|n| n.as_u64()).sum::<u64>() <= 15, "{torn:?}");
    assert_eq!(r["skin"]["astray"], json!({}));
    let a = s.doc.armature(r["armature"].as_str().unwrap()).unwrap().clone();
    assert!(a.bones["LeftLowerLeg"].head.distance(vec3(0.12, 0.0, 0.5)) < 0.06, "{}", a.bones["LeftLowerLeg"].head);
    let m = s.doc.mesh_of("Doll").unwrap();
    m.validate().unwrap();
    let guard = m.vertex_groups.iter().position(|g| g == "stiff.guard").unwrap() as u32;
    let shin = m.vertex_groups.iter().position(|g| g == "LeftLowerLeg").unwrap() as u32;
    let mut count = 0;
    for v in 0..m.vert_count() {
        let w: Vec<VertWeight> = m.deform.of(v).to_vec();
        let bones: Vec<&VertWeight> = w.iter().filter(|w| w.group != guard).collect();
        assert!(bones.len() <= 4 && (bones.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-3);
        if bones.len() != w.len() {
            count += 1;
            assert!(bones.len() == 1 && bones[0].group == shin, "{v}: {w:?}");
        }
    }
    assert!(count > 200, "{count}");
    // the soles stay on the ground while the shin turns
    for v in (0..m.vert_count()).filter(|v| m.positions[*v].z < 0.03) {
        assert!(m.deform.of(v).iter().all(|w| !m.vertex_groups[w.group as usize].ends_with("LowerLeg")), "{v}: {:?}", m.deform.of(v));
    }
}
#[test]
fn a_hand_beside_a_coat_stays_on_its_arm() {
    // both hands lie flat against the coat, with a far larger area than their wrists have
    let (shoulder, elbow, wrist) = (vec3(0.18, 0.0, 1.42), vec3(0.37, 0.0, 1.16), vec3(0.31, 0.0, 0.93));
    let cube = Primitive::from_name("cube").unwrap().build();
    let block = |size: Vec3, at: Vec3| {
        let transform = Affine3A::from_scale_rotation_translation(size / cube.bounds().size(), Quat::IDENTITY, at);
        genga_geo::remesh::voxel(&genga_geo::join::join(&[genga_geo::join::Part { mesh: &cube, transform, materials: None }]), 0.018, false).unwrap()
    };
    let (bare, coat) = (body(&[shoulder, elbow, wrist]), block(vec3(0.52, 0.32, 0.5), vec3(0.0, 0.0, 0.87)));
    let hands = [1.0f32, -1.0].map(|x| block(vec3(0.07, 0.12, 0.26), vec3(0.3 * x, 0.0, 0.8)));
    let first = bare.vert_count() + hands[0].vert_count() + hands[1].vert_count();
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Coat" }))]);
    *s.doc.mesh_of_mut("Coat").unwrap() = genga_geo::join::join(&[&bare, &hands[0], &hands[1], &coat].map(|mesh| genga_geo::join::Part { mesh, transform: Affine3A::IDENTITY, materials: None }));
    let mut points = json!({ "nose": [0, -0.1, 1.68], "leftEye": [0.04, -0.09, 1.7], "rightEye": [-0.04, -0.09, 1.7] });
    for (side, x) in [("left", 1.0f32), ("right", -1.0)] {
        for (n, p) in [("Shoulder", shoulder), ("Elbow", elbow), ("Wrist", wrist), ("Hip", vec3(0.1, 0.0, 0.92)), ("Knee", vec3(0.12, 0.0, 0.5)), ("Ankle", vec3(0.13, 0.02, 0.09))] {
            points[format!("{side}{n}")] = json!([p.x * x, p.y, p.z]);
        }
    }
    s.call("asset.rig", json!({ "object": "Coat", "kind": "human", "joints": "shape", "points": points, "stiff": false })).unwrap();
    let m = s.doc.mesh_of("Coat").unwrap();
    m.validate().unwrap();
    let share = |v: usize, l: &[&str]| m.deform.of(v).iter().filter(|w| l.iter().any(|n| m.vertex_groups[w.group as usize].ends_with(n))).map(|w| w.weight).sum::<f32>();
    let (mut count, mut lost) = ([0; 2], [0; 2]);
    for (v, p) in m.positions.iter().enumerate() {
        let arm = share(v, &["LowerArm", "Hand", "UpperArm"]);
        if p.x.abs() > 0.29 && p.z < 1.05 {
            count[0] += 1;
            lost[0] += (arm < 0.95) as u32;
        } else if v >= first && p.x.abs() < 0.24 && p.z < 1.05 {
            count[1] += 1;
            lost[1] += (arm > 0.05) as u32;
        }
    }
    assert!(count.iter().all(|n| *n > 200) && lost == [0, 0], "of {count:?} points {lost:?} hang on the wrong part");
}
#[test]
fn a_wall_is_no_figure() {
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Wall", "size": [3, 0.2, 2], "location": [0, 0, 1] }))]);
    let e = s.call("asset.rig", json!({ "object": "Wall" })).unwrap_err().to_string();
    assert!(e.contains("`kind`"), "{e}");
    let e = s.call("asset.rig", json!({ "object": "Wall", "kind": "human", "joints": "shape" })).unwrap_err().to_string();
    assert!(e.contains("does not stand away from the body") && e.contains("`points`"), "{e}");
}
#[test]
fn bones_and_weights_that_came_with_the_mesh_stay() {
    let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Doll" }))]);
    let mut m = doll();
    let (eye, wrist) = (vec3(0.04, -0.07, 1.68), vec3(0.45, 0.0, 1.114));
    let down = vec3(0.66, 0.0, -0.75).normalize();
    m.vertex_groups = vec!["LeftEye".into(), "LeftHand".into()];
    let hand = |p: Vec3| ((p - wrist).dot(down) / 0.03 + 1.0).clamp(0.0, 1.0) * (p.distance(wrist) < 0.25) as u32 as f32;
    m.deform = Deform::from_rows(&m.positions.iter().map(|p| if p.distance(eye) < 0.04 { vec![VertWeight { group: 0, weight: 1.0 }] } else if hand(*p) > 0.0 { vec![VertWeight { group: 1, weight: hand(*p) }] } else { vec![] }).collect::<Vec<_>>());
    *s.doc.mesh_of_mut("Doll").unwrap() = m;
    let finger = wrist + down * 0.09;
    s.doc.object_mut("Doll").unwrap().props.insert("joints".into(), json!({
        "LeftEye": { "head": eye.to_array(), "tail": (eye - Vec3::Y * 0.03).to_array() },
        "LeftHand": { "head": wrist.to_array(), "tail": finger.to_array() },
        "LeftIndexProximal": { "head": finger.to_array(), "tail": (finger + down * 0.03).to_array() },
    }));
    let r = s.call("asset.rig", json!({ "object": "Doll", "kind": "human", "joints": "shape" })).unwrap().result;
    let a = s.doc.armature(r["armature"].as_str().unwrap()).unwrap().clone();
    let place = s.matrix_world(r["armature"].as_str().unwrap()).unwrap();
    for (n, p) in [("LeftEye", eye), ("LeftHand", wrist), ("LeftIndexProximal", finger)] {
        assert!(place.transform_point3(a.bones[n].head).distance(p) < 1e-4, "{n} {}", a.bones[n].head);
    }
    assert_eq!(a.bones["LeftIndexProximal"].parent.as_deref(), Some("LeftHand"));
    let m = s.doc.mesh_of("Doll").unwrap();
    m.validate().unwrap();
    let group = |n: &str| m.vertex_groups.iter().position(|g| g == n).unwrap() as u32;
    let (e, h) = (group("LeftEye"), group("LeftHand"));
    let of = |v: usize, g: u32| m.deform.of(v).iter().filter(|w| w.group == g).map(|w| w.weight).sum::<f32>();
    let mut count = 0;
    for (v, p) in m.positions.iter().enumerate() {
        let w = m.deform.of(v);
        assert!(w.len() <= 4 && (w.iter().map(|w| w.weight).sum::<f32>() - 1.0).abs() < 1e-3, "{v}: {w:?}");
        if p.distance(eye) < 0.04 { count += 1; assert!(of(v, e) > 0.999); } else if hand(*p) > 0.0 { count += 1; assert!(of(v, h) > hand(*p) - 1e-3, "{p}: {} < {}", of(v, h), hand(*p)); }
    }
    assert!(count > 40, "{count}");
}
/// Marks from pictures can be wrong: a "shoulder" from the knee to the sole must not make the leg one stiff piece.
#[test]
fn a_mark_over_a_joint_or_far_from_its_name_is_not_used() {
    for (name, from) in [("stiff.shoulder_left", 0.0), ("stiff.shoulder_left", 0.16), ("stiff.plate", 0.0)] {
        let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Doll" }))]);
        let mut m = doll();
        m.vertex_groups = vec![name.into()];
        let to = if from == 0.0 { 0.85 } else { 0.5 };
        m.deform = Deform::from_rows(&m.positions.iter().map(|p| if p.x > 0.0 && (from..to).contains(&p.z) && p.x < 0.25 { vec![VertWeight { group: 0, weight: 1.0 }] } else { vec![] }).collect::<Vec<_>>());
        *s.doc.mesh_of_mut("Doll").unwrap() = m;
        let r = s.call("asset.rig", json!({ "object": "Doll", "joints": "shape" })).unwrap();
        assert!(r.result["stiff"].as_array().is_none_or(|l| l.is_empty()), "{name} from {from}: {}", r.result["stiff"]);
        assert!(r.warnings.iter().any(|w| w.contains(name)), "{:?}", r.warnings);
        // the wrong mark is gone, and both legs bend the same way
        let m = s.doc.mesh_of("Doll").unwrap();
        m.validate().unwrap();
        assert!(!m.vertex_groups.iter().any(|g| g.starts_with("stiff.")), "{:?}", m.vertex_groups);
        let of = |v: usize| m.deform.of(v).iter().map(|w| w.weight).fold(0.0, f32::max);
        let knee = |x: f32| m.positions.iter().enumerate().filter(|(_, p)| (p.x - x).abs() < 0.08 && (0.47..0.53).contains(&p.z)).map(|(v, _)| of(v)).fold(1.0, f32::min);
        assert!(knee(0.12) < 0.8 && knee(-0.12) < 0.8, "{} {}", knee(0.12), knee(-0.12));
    }
}
/// The skin in the shadow of an arm guard gets the mark of the guard, down into the hand. It bends with the hand; a glove
/// of the same steel stays a hard part of its own.
#[test]
fn dark_skin_beside_a_guard_is_no_plate() {
    for (glove, parts) in [("#242624", 1), ("#8c8c8c", 2)] {
        let mut s = scene(&[
            ("object.add", json!({ "type": "cube", "name": "Doll" })),
            ("material.add", json!({ "name": "Skin", "color": "#7fa030", "objects": "Doll" })),
            ("material.add", json!({ "name": "Steel", "color": "#8c8c8c" })),
            ("material.add", json!({ "name": "Glove", "color": glove })),
        ]);
        let mut m = body(&[vec3(0.18, 0.0, 1.42), vec3(0.37, 0.0, 1.2), vec3(0.6, 0.0, 0.94)]);
        // 0 at the elbow, 1 at the tip of the hand
        let along = |p: Vec3| (p - vec3(0.37, 0.0, 1.2)).dot(vec3(0.23, 0.0, -0.26)) / 0.1205 * f32::from(p.x > 0.3);
        let at: Vec<f32> = m.positions.iter().map(|p| along(*p)).collect();
        let (guard, hand) = (0.15..0.55, 0.72..2.0);
        m.vertex_groups = vec!["stiff.forearm_left".into()];
        m.deform = Deform::from_rows(&at.iter().map(|t| if guard.contains(t) || hand.contains(t) { vec![VertWeight { group: 0, weight: 1.0 }] } else { vec![] }).collect::<Vec<_>>());
        m.face_material = (0..m.face_count()).map(|f| { let t = along(m.face_center(f)); if guard.contains(&t) { 1 } else if hand.contains(&t) { 2 } else { 0 } }).collect();
        m.materials = ["Skin", "Steel", "Glove"].map(|n| Some(n.into())).to_vec();
        *s.doc.mesh_of_mut("Doll").unwrap() = m;
        let r = s.call("asset.rig", json!({ "object": "Doll", "joints": "shape" })).unwrap().result;
        let l = r["stiff"].as_array().unwrap();
        assert_eq!(l.iter().filter(|p| p["name"] == "forearm_left").count(), parts, "{glove}: {l:?}");
        s.doc.mesh_of("Doll").unwrap().validate().unwrap();
    }
}
/// Both legs carry the front of a robe: it is one piece of cloth and stays whole. Legs that were made as one are cut apart.
#[test]
fn a_robe_is_not_cut_between_the_legs() {
    for robe in [true, false] {
        let (knee, ankle) = if robe { (0.12, 0.13) } else { (0.035, 0.045) };
        let mut points = json!({ "nose": [0, -0.1, 1.68], "leftEye": [0.04, -0.09, 1.7], "rightEye": [-0.04, -0.09, 1.7] });
        for (side, x) in [("left", 1.0f32), ("right", -1.0)] {
            for (n, p) in [("Shoulder", vec3(0.18, 0.0, 1.42)), ("Elbow", vec3(0.37, 0.0, 1.2)), ("Wrist", vec3(0.52, 0.0, 1.03)), ("Hip", vec3(0.1, 0.0, 0.92)), ("Knee", vec3(knee, 0.0, 0.5)), ("Ankle", vec3(ankle, 0.02, 0.09))] {
                points[format!("{side}{n}")] = json!([p.x * x, p.y, p.z]);
            }
        }
        let mut s = scene(&[("object.add", json!({ "type": "cube", "name": "Doll" }))]);
        let mut m = body(&[vec3(0.18, 0.0, 1.42), vec3(0.55, 0.0, 1.0)]);
        if robe {
            // hollow, open below: down outside, up again inside
            let line = [(0.18, 1.04), (0.23, 0.14), (0.2, 0.14), (0.15, 1.04)];
            let ring = |k: usize| (0..48).map(move |i| { let (a, (r, z)) = (i as f32 / 48.0 * std::f32::consts::TAU, line[k]); vec3(r * a.cos(), 0.55 * r * a.sin(), z) });
            let at = |k: usize, i: usize| ((k % 4) * 48 + i % 48) as u32;
            let faces: Vec<[u32; 4]> = (0..4).flat_map(|k| (0..48).map(move |i| [at(k, i), at(k + 1, i), at(k + 1, i + 1), at(k, i + 1)])).collect();
            let cone = Mesh::from_polygons((0..4).flat_map(ring).collect(), &faces, &[]).unwrap();
            m = genga_geo::join::join(&[&m, &cone].map(|mesh| genga_geo::join::Part { mesh, transform: Affine3A::IDENTITY, materials: None }));
        } else {
            m.positions.make_mut().iter_mut().filter(|p| p.z < 0.9).for_each(|p| p.x -= p.x.signum() * 0.085 * ((0.9 - p.z) / 0.3).min(1.0));
        }
        let m = genga_geo::remesh::voxel(&m, 0.018, true).unwrap();
        // a cut doubles the points along it
        let between = |m: &Mesh| m.positions.iter().filter(|p| p.x.abs() < 0.06 && p.y < 0.0 && (0.18..0.6).contains(&p.z)).count();
        let before = between(&m);
        *s.doc.mesh_of_mut("Doll").unwrap() = m;
        s.call("asset.rig", json!({ "object": "Doll", "kind": "human", "joints": "shape", "points": points })).unwrap();
        let m = s.doc.mesh_of("Doll").unwrap();
        m.validate().unwrap();
        assert_eq!(between(m) > before, !robe, "robe {robe}: {before} points, then {}", between(m));
    }
}
