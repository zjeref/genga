//! The evaluator as other crates see it: what stays the same object, what depends on what, and that
//! nothing depends on the order in which frames are asked for.
use genga_core::{Primitive, *};
use genga_eval::{Evaluator, Quality, held_frame};
use std::sync::Arc;

const V: Quality = Quality::Viewport;

fn cube(d: &mut Doc, name: &str, at: Vec3) {
    d.add_mesh(name, Primitive::Cube { size: 1.0 }.build());
    d.add_object(name, Object { location: at, ..Object::new(ObjectData::Mesh(name.into())) });
}
fn empty(d: &mut Doc, name: &str, at: Vec3) {
    d.add_object(name, Object { location: at, ..Default::default() });
}
fn at(s: &EvalScene, name: &str) -> Vec3 {
    s.objects[name].matrix_world.translation.into()
}
fn driver(d: &mut Doc, object: &str, path: &str, index: u32, expression: &str, variables: Vec<DriverVar>) {
    d.object_mut(object).unwrap().animation.drivers.push(Driver { data_path: path.into(), array_index: index, expression: expression.into(), variables, mute: false });
}

/// A character with a bit of everything: walk action, IK feet, a hand on its own hip, face, skin.
fn character() -> Doc {
    let mut d = Doc::empty();
    let mut a = Armature::default();
    let mut bone = |n: &str, p: Option<&str>, h: [f32; 3], t: [f32; 3]| {
        a.bones.insert(n.into(), Bone { parent: p.map(str::to_owned), head: h.into(), tail: t.into(), ..Default::default() });
    };
    bone("Hips", None, [0.0, 0.0, 1.0], [0.0, 0.0, 1.2]);
    bone("Spine", Some("Hips"), [0.0, 0.0, 1.2], [0.0, 0.0, 1.5]);
    for (s, x) in [("L", 1.0), ("R", -1.0)] {
        bone(&format!("Thigh.{s}"), Some("Hips"), [0.1 * x, 0.0, 1.0], [0.1 * x, 0.0, 0.5]);
        bone(&format!("Shin.{s}"), Some(&format!("Thigh.{s}")), [0.1 * x, 0.0, 0.5], [0.1 * x, 0.0, 0.1]);
        bone(&format!("Arm.{s}"), Some("Spine"), [0.2 * x, 0.0, 1.45], [0.5 * x, 0.0, 1.45]);
        bone(&format!("Fore.{s}"), Some(&format!("Arm.{s}")), [0.5 * x, 0.0, 1.45], [0.8 * x, 0.0, 1.45]);
    }
    for (std, ours) in [("hips", "Hips"), ("spine", "Spine"), ("leftUpperLeg", "Thigh.L"), ("leftLowerLeg", "Shin.L"), ("rightUpperLeg", "Thigh.R"), ("rightLowerLeg", "Shin.R"), ("leftUpperArm", "Arm.L"), ("leftLowerArm", "Fore.L"), ("rightUpperArm", "Arm.R"), ("rightLowerArm", "Fore.R")] {
        a.humanoid.insert(std.into(), ours.into());
    }
    let bind = |shape: &str| Expression { shape_keys: vec![ShapeBind { object: "Body".into(), shape_key: shape.into(), weight: 1.0 }], ..Default::default() };
    a.expressions.insert("happy".into(), Expression { override_blink: ExpressionOverride::Blend, ..bind("Smile") });
    a.expressions.insert("blink".into(), bind("Blink"));
    a.expressions.insert("glow".into(), Expression { materials: vec![MaterialBind { material: "Skin".into(), path: "node_tree.nodes[\"Principled BSDF\"].inputs[\"Emission Strength\"]".into(), value: vec![5.0] }], ..Default::default() });
    let names: Vec<String> = a.bones.keys().cloned().collect();
    d.add_armature("Rig", a);

    let mut m = Primitive::Grid { x_subdivisions: 12, y_subdivisions: 12, size: 1.6 }.build();
    for p in m.positions.make_mut() {
        *p = vec3(p.x, 0.0, p.y + 0.8);
    }
    m.vertex_groups = names.clone();
    m.deform = Deform::from_rows(&m.positions.iter().enumerate().map(|(i, p)| vec![VertWeight { group: (i % names.len()) as u32, weight: 0.5 }, VertWeight { group: 1, weight: 0.5 * p.z.clamp(0.0, 1.0) }]).collect::<Vec<_>>());
    let up = |by: Vec3| m.positions.iter().map(|p| *p + by * p.z).collect::<Vec<_>>();
    m.shape_keys = vec![
        ShapeKey { name: "Smile".into(), positions: up(vec3(0.0, 0.1, 0.0)).into(), ..Default::default() },
        ShapeKey { name: "Blink".into(), positions: up(vec3(0.05, 0.0, 0.1)).into(), ..Default::default() },
    ];
    m.materials = vec![Some("Skin".into())];
    d.add_material("Skin", Material::default());
    d.add_mesh("Body", m);
    d.add_object("Rig", Object { location: vec3(0.3, 0.1, 0.0), ..Object::new(ObjectData::Armature("Rig".into())) });
    d.add_object("Body", Object {
        parent: Some("Rig".into()),
        modifiers: vec![Modifier::new(ModifierKind::Armature { object: Some("Rig".into()), use_vertex_groups: true, use_deform_preserve_volume: false })],
        ..Object::new(ObjectData::Mesh("Body".into()))
    });
    empty(&mut d, "Foot", vec3(0.4, -0.2, 0.3));
    let ik = |target: &str, sub: &str| {
        let mut c = Constraint::new(ConstraintKind::from_type("IK").unwrap());
        let ConstraintKind::Ik { target: t, subtarget, chain_count, .. } = &mut c.kind else { unreachable!() };
        (*t, *subtarget, *chain_count) = (Some(target.into()), sub.into(), 2);
        c
    };
    let rig = d.object_mut("Rig").unwrap();
    rig.pose.bones.insert("Shin.L".into(), PoseBone { constraints: vec![ik("Foot", "")], ..Default::default() });
    // the right hand holds on to the left thigh, which IK moves
    rig.pose.bones.insert("Fore.R".into(), PoseBone { constraints: vec![ik("Rig", "Thigh.L")], ..Default::default() });
    for (path, keys) in [
        ("location", vec![(1.0, vec![0.3, 0.1, 0.0]), (20.0, vec![1.0, -0.5, 0.2])]),
        ("pose.bones[\"Spine\"].rotation_quaternion", vec![(1.0, vec![1.0, 0.0, 0.0, 0.0]), (12.0, vec![0.9, 0.3, 0.1, 0.0]), (20.0, vec![1.0, 0.0, 0.0, 0.0])]),
        ("expressions[\"happy\"]", vec![(1.0, vec![0.0]), (10.0, vec![1.0])]),
        ("expressions[\"blink\"]", vec![(1.0, vec![1.0])]),
        ("expressions[\"glow\"]", vec![(5.0, vec![0.0]), (15.0, vec![1.0])]),
    ] {
        for (f, v) in keys {
            d.key(Kind::Object, "Rig", path, f, &v, Interpolation::Bezier).unwrap_or_else(|e| panic!("{path}: {e}"));
        }
    }
    d
}

/// The same numbers, exactly.
fn same(a: &EvalScene, b: &EvalScene, note: &str) {
    assert_eq!(a.objects.len(), b.objects.len());
    for ((n, x), y) in a.objects.iter().zip(b.objects.values()) {
        assert_eq!(x.matrix_world, y.matrix_world, "{note}: {n}");
        assert_eq!(x.bones, y.bones, "{note}: {n}");
        assert_eq!(x.visible, y.visible, "{note}: {n}");
        assert_eq!(x.mesh.as_ref().map(|m| &m.positions), y.mesh.as_ref().map(|m| &m.positions), "{note}: {n}");
    }
    assert_eq!(a.instances.len(), b.instances.len(), "{note}");
    for (x, y) in a.instances.iter().zip(&b.instances) {
        let n = &x.object;
        assert_eq!((x.transform, x.prev_transform, x.random), (y.transform, y.prev_transform, y.random), "{note}: {n}");
        assert_eq!(x.mesh.positions, y.mesh.positions, "{note}: {n}");
        assert_eq!(x.mesh.normals, y.mesh.normals, "{note}: {n}");
        let prev = |i: &EvalInstance| i.prev_mesh.as_ref().map(|m| m.positions.clone());
        assert_eq!(prev(x), prev(y), "{note}: {n}");
    }
    assert_eq!(a.materials, b.materials, "{note}");
    assert_eq!(a.lights, b.lights, "{note}");
    assert_eq!(a.camera, b.camera, "{note}");
}

#[test]
fn unchanged_things_keep_their_arcs() {
    let mut d = Doc::startup();
    cube(&mut d, "Still", vec3(3.0, 0.0, 0.0));
    let mut e = Evaluator::new();
    let a = e.eval(&d, 1.0, V);
    assert!(Arc::ptr_eq(&a, &e.eval(&d, 1.0, V)), "nothing changed");
    assert!(Arc::ptr_eq(&a, &e.eval(&d.clone(), 1.0, V)), "a copy of the document is the same document");

    d.object_mut("Cube").unwrap().location.x = 1.0;
    let b = e.eval(&d, 1.0, V);
    assert!(!Arc::ptr_eq(&a, &b));
    assert_eq!((at(&a, "Cube").x, at(&b, "Cube").x), (0.0, 1.0));
    for n in ["Cube", "Still"] {
        assert!(Arc::ptr_eq(a.objects[n].render_mesh.as_ref().unwrap(), b.objects[n].render_mesh.as_ref().unwrap()), "{n}: only moved");
    }
    assert!(Arc::ptr_eq(&a.materials["Material"], &b.materials["Material"]));

    // moving a vertex keeps the topology, another shape does not
    let topology = |s: &EvalScene| s.objects["Cube"].render_mesh.as_ref().unwrap().topology;
    let m = d.mesh_mut("Cube").unwrap();
    m.positions.make_mut()[0].z -= 0.5;
    let c = e.eval(&d, 1.0, V);
    assert_eq!(topology(&b), topology(&c));
    assert!(c.objects["Cube"].render_mesh.as_ref().unwrap().bounds.min.z < -1.4);
    *d.mesh_mut("Cube").unwrap() = Primitive::Cube { size: 2.0 }.build().tap_flip();
    assert_ne!(topology(&c), topology(&e.eval(&d, 1.0, V)));

    // going back in time gives the first scene's content again
    same(&a, &e.eval(&{ let mut s = Doc::startup(); cube(&mut s, "Still", vec3(3.0, 0.0, 0.0)); s }, 1.0, V), "undo");
}
trait Flip {
    fn tap_flip(self) -> Self;
}
impl Flip for Mesh {
    fn tap_flip(mut self) -> Self {
        self.corner_verts.make_mut()[..4].rotate_left(1);
        self.rebuild_edges();
        self
    }
}

#[test]
fn a_moving_mesh_keeps_its_topology_and_knows_where_it_was() {
    let d = character();
    let mut e = Evaluator::new();
    let (a, b) = (e.eval(&d, 6.0, V), e.eval(&d, 7.0, V));
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
    let body = |s: &EvalScene| s.instances.iter().find(|i| &*i.object == "Body").unwrap().clone();
    let (a, b) = (body(&a), body(&b));
    assert_eq!(a.mesh.topology, b.mesh.topology);
    assert_ne!(a.mesh.positions, b.mesh.positions);
    let before = b.prev_mesh.expect("it deforms");
    assert_eq!(before.positions, a.mesh.positions);
    assert_eq!(before.topology, b.mesh.topology);
    assert_eq!(b.prev_transform, a.transform);
}

#[test]
fn order_does_not_matter() {
    let mut d = character();
    cube(&mut d, "Box", vec3(0.0, 0.0, 3.0));
    d.key(Kind::Object, "Box", "rotation_euler", 1.0, &[0.0; 3], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Box", "rotation_euler", 20.0, &[0.0, 0.0, 3.0], Interpolation::Linear).unwrap();
    driver(&mut d, "Box", "scale", 0, "1 + 0.5 * sin(frame / 3)", vec![]);
    d.object_mut("Rig").unwrap().animation.step = 2;
    let fresh: Vec<Arc<EvalScene>> = (0..24).map(|f| Evaluator::new().eval(&d, f as f32 * 0.9, V)).collect();
    let mut e = Evaluator::new();
    let mut rng = Rng::new(3);
    for i in 0..120 {
        let f = rng.index(24);
        let q = if i % 7 == 0 { Quality::Render } else { V };
        same(&fresh[f], &e.eval(&d, f as f32 * 0.9, q), &format!("step {i}, frame {}", f as f32 * 0.9));
    }
    // and editing back and forth in between
    let mut other = d.clone();
    other.object_mut("Foot").unwrap().location.z = 0.7;
    for f in [3, 9, 3, 4, 20, 9] {
        same(&Evaluator::new().eval(&other, f as f32 * 0.9, V), &e.eval(&other, f as f32 * 0.9, V), "edited");
        same(&fresh[f], &e.eval(&d, f as f32 * 0.9, V), "undone");
    }
}

#[test]
fn cycles_warn_and_still_give_an_answer() {
    let mut d = Doc::empty();
    for (n, p) in [("A", "B"), ("B", "C"), ("C", "A")] {
        d.add_object(n, Object { location: Vec3::X, parent: Some(p.into()), ..Default::default() });
    }
    empty(&mut d, "Alone", Vec3::Y);
    d.add_object("Self", Object { parent: Some("Self".into()), location: Vec3::Z, ..Default::default() });
    let mut e = Evaluator::new();
    let s = e.eval(&d, 1.0, V);
    let text = e.warnings().join("\n");
    assert!(text.contains("A") && text.contains("Self"), "{text}");
    assert!(s.objects.values().all(|o| o.matrix_world.is_finite()));
    assert_eq!(at(&s, "Alone"), Vec3::Y);
    same(&s, &Evaluator::new().eval(&d, 1.0, V), "defined");

    let mut d = Doc::empty();
    empty(&mut d, "A", Vec3::X);
    empty(&mut d, "B", Vec3::ZERO);
    let read = |id: &str| vec![DriverVar { name: "v".into(), id_type: "objects".into(), id: id.into(), data_path: "location.x".into(), ..Default::default() }];
    driver(&mut d, "A", "location", 0, "v + 1", read("B"));
    driver(&mut d, "B", "location", 0, "v + 1", read("A"));
    let s = e.eval(&d, 1.0, V);
    assert!(!e.warnings().is_empty());
    assert!(at(&s, "A").is_finite());
}

#[test]
fn faces_follow_the_override_rules() {
    let d = character();
    let mut e = Evaluator::new();
    let glow = |s: &EvalScene| s.materials["Skin"].node_tree.nodes["Principled BSDF"].inputs["Emission Strength"].clone();
    let shape = |s: &EvalScene, i: usize| s.objects["Body"].mesh.as_ref().unwrap().positions[i];
    // at frame 1 the eyes are closed; smiling fully at frame 10 opens them again
    let mut still = d.clone();
    still.object_mut("Rig").unwrap().animation = AnimData::default();
    let mut with = |happy: f32, blink: f32| {
        let mut d = still.clone();
        let x = &mut d.object_mut("Rig").unwrap().expressions;
        x.insert("happy".into(), happy);
        x.insert("blink".into(), blink);
        let mut m = d.object("Body").unwrap().as_ref().clone();
        m.modifiers.clear();
        *d.object_mut("Body").unwrap() = m;
        shape(&e.eval(&d, 1.0, V), 150)
    };
    let (none, smile, both, blink, half) = (with(0.0, 0.0), with(1.0, 0.0), with(1.0, 1.0), with(0.0, 1.0), with(0.5, 1.0));
    assert_ne!(none, blink);
    assert_eq!(smile, both, "a full smile blocks blinking");
    assert!(half.abs_diff_eq(none + (smile - none) * 0.5 + (blink - none) * 0.5, 1e-5), "half a smile, half a blink");
    let mut e = Evaluator::new();
    let (a, b) = (e.eval(&d, 5.0, V), e.eval(&d, 15.0, V));
    assert_ne!(glow(&a), glow(&b));
    assert_eq!(serde_json::to_value(glow(&b)).unwrap(), serde_json::json!(5.0));
}

#[test]
fn collections_inside_collections() {
    let mut d = Doc::empty();
    cube(&mut d, "Brick", vec3(1.0, 0.0, 0.0));
    empty(&mut d, "Row", vec3(0.0, 10.0, 0.0));
    empty(&mut d, "Wall", vec3(0.0, 0.0, 100.0));
    d.object_mut("Row").unwrap().instance_collection = Some("Bricks".into());
    d.object_mut("Wall").unwrap().instance_collection = Some("Rows".into());
    d.object_mut("Wall").unwrap().scale = Vec3::splat(2.0);
    d.collections.insert("Bricks".into(), Arc::new(Collection { objects: vec!["Brick".into()], instance_offset: vec3(0.5, 0.0, 0.0), ..Default::default() }));
    d.collections.insert("Rows".into(), Arc::new(Collection { objects: vec!["Row".into()], ..Default::default() }));
    let mut e = Evaluator::new();
    let spots = |s: &EvalScene| {
        let mut v: Vec<[i32; 3]> = s.instances.iter().map(|i| (i.transform.translation * 10.0).round().as_ivec3().into()).collect();
        v.sort();
        v
    };
    let s = e.eval(&d, 1.0, V);
    // the brick itself, in the row, and the row's in the wall at double size
    assert_eq!(spots(&s), [[5, 100, 0], [10, 0, 0], [10, 200, 1000]]);
    let mut random: Vec<u32> = s.instances.iter().map(|i| i.random.to_bits()).collect();
    random.sort();
    random.dedup();
    assert_eq!(random.len(), 3, "every copy has its own random number");
    assert!(s.instances.iter().all(|i| Arc::ptr_eq(&i.mesh, &s.instances[0].mesh)), "one mesh");

    // hidden originals still show where they are instanced, as in Blender
    let c = Arc::make_mut(&mut d.collections["Bricks"]);
    c.hide_viewport = true;
    c.hide_render = true;
    assert!(!e.eval(&d, 1.0, V).objects["Brick"].visible);
    // a collection that contains its own instance ends with a warning
    Arc::make_mut(&mut d.collections["Bricks"]).objects.push("Row".into());
    let s = e.eval(&d, 1.0, V);
    assert!(s.instances.len() < 50 && !e.warnings().is_empty(), "{} {:?}", s.instances.len(), e.warnings());
}

#[test]
fn hiding_is_per_viewport_and_render() {
    let mut d = Doc::empty();
    for n in ["View", "Final", "Both", "None"] {
        cube(&mut d, n, Vec3::ZERO);
    }
    d.object_mut("View").unwrap().hide_render = true;
    d.object_mut("Final").unwrap().hide_viewport = true;
    d.collections.insert("Off".into(), Arc::new(Collection { objects: vec!["None".into()], hide_viewport: true, hide_render: true, ..Default::default() }));
    let mut e = Evaluator::new();
    let mut names = |q| {
        let mut v: Vec<String> = e.eval(&d, 1.0, q).instances.iter().map(|i| i.object.to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(names(V), ["Both", "View"]);
    assert_eq!(names(Quality::Render), ["Both", "Final"]);
    // and can be animated
    d.key(Kind::Object, "Both", "hide_viewport", 1.0, &[0.0], Interpolation::Constant).unwrap();
    d.key(Kind::Object, "Both", "hide_viewport", 5.0, &[1.0], Interpolation::Constant).unwrap();
    assert!(e.eval(&d, 4.0, V).objects["Both"].visible);
    assert!(!e.eval(&d, 5.0, V).objects["Both"].visible);
}

#[test]
fn cameras_switch_and_focus() {
    let mut d = Doc::startup();
    d.add_camera("Close", Camera { lens: 85.0, ..Default::default() });
    d.add_object("Close", Object { location: vec3(0.0, -5.0, 0.0), rotation_euler: vec3(std::f32::consts::FRAC_PI_2, 0.0, 0.0), ..Object::new(ObjectData::Camera("Close".into())) });
    empty(&mut d, "Eye", vec3(1.0, -2.0, 0.0));
    d.camera_mut("Close").unwrap().dof.focus_object = Some("Eye".into());
    d.scene_mut().markers.push(Marker { name: "cut".into(), frame: 10.0, camera: Some("Close".into()) });
    d.key(Kind::Object, "Eye", "location", 10.0, &[1.0, -2.0, 0.0], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Eye", "location", 20.0, &[1.0, 5.0, 0.0], Interpolation::Linear).unwrap();
    let mut e = Evaluator::new();
    let mut cam = |f| e.eval(&d, f, V).camera.clone().unwrap();
    assert_eq!(&*cam(9.0).object, "Camera");
    let c = cam(10.0);
    assert_eq!((&*c.object, c.camera.lens), ("Close", 85.0));
    assert!((c.focus_distance - 3.0).abs() < 1e-5, "{}", c.focus_distance);
    assert_eq!(c.prev_transform, c.transform, "a cut is not a movement");
    assert!((cam(20.0).focus_distance - 10.0).abs() < 1e-5);
}

#[test]
fn on_twos() {
    let mut d = Doc::empty();
    cube(&mut d, "Box", Vec3::ZERO);
    empty(&mut d, "Smooth", Vec3::ZERO);
    for n in ["Box", "Smooth"] {
        for (f, x) in [(1.0, 0.0), (11.0, 10.0)] {
            d.key(Kind::Object, n, "location", f, &[x, 0.0, 0.0], Interpolation::Linear).unwrap();
        }
    }
    d.object_mut("Box").unwrap().animation.step = 2;
    let mut e = Evaluator::new();
    let x: Vec<f32> = (1..=6).map(|f| at(&e.eval(&d, f as f32, V), "Box").x).collect();
    assert_eq!(x, [0.0, 0.0, 2.0, 2.0, 4.0, 4.0]);
    assert_eq!(at(&e.eval(&d, 4.0, V), "Smooth").x, 3.0);
    // no smear between two held poses
    let s = e.eval(&d, 4.0, V);
    assert_eq!(s.instances[0].prev_transform, s.instances[0].transform);
    assert_eq!(held_frame(3, 1, 6.5), 4.0);
}

#[test]
fn drivers_read_other_things() {
    let mut d = Doc::empty();
    cube(&mut d, "Door", Vec3::ZERO);
    empty(&mut d, "Hand", vec3(3.0, 4.0, 0.0));
    d.key(Kind::Object, "Hand", "location", 1.0, &[3.0, 4.0, 0.0], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Hand", "location", 11.0, &[0.0, 0.0, 0.0], Interpolation::Linear).unwrap();
    let dist = DriverVar { name: "gap".into(), kind: DriverVarKind::LocDiff, id: "Door".into(), id2: "Hand".into(), ..Default::default() };
    // the door must not move by it, or it would measure itself
    driver(&mut d, "Door", "rotation_euler", 2, "radians(90) if gap < 2.6 else 0", vec![dist]);
    driver(&mut d, "Door", "color", 0, "missing + 1", vec![]);
    let mut e = Evaluator::new();
    let mut turn = |f| Quat::from_mat3a(&e.eval(&d, f, V).objects["Door"].matrix_world.matrix3).to_euler(EulerRot::XYZ).2.to_degrees();
    assert!(turn(2.0).abs() < 1e-3);
    assert!((turn(7.0) - 90.0).abs() < 1e-3, "{} {:?}", turn(7.0), e.warnings());
    assert!(e.warnings().iter().any(|w| w.contains("missing")), "{:?}", e.warnings());
}

#[test]
fn bones_drive_bones_of_the_same_rig() {
    let mut d = Doc::empty();
    let mut a = Armature::default();
    for (n, p, z) in [("Dial", None, 0.0), ("Low", None, 0.0), ("High", Some("Low"), 1.0), ("Copy", None, 0.0), ("Follow", None, 0.0)] {
        a.bones.insert(n.into(), Bone { parent: p.map(str::to_owned), head: Vec3::Z * z, tail: Vec3::Z * (z + 1.0), ..Default::default() });
    }
    d.add_armature("Rig", a);
    let mut o = Object::new(ObjectData::Armature("Rig".into()));
    o.location = vec3(0.0, 0.0, 5.0);
    o.pose.bones = ["Dial", "Low", "High", "Copy", "Follow"].map(|n| (n.to_string(), PoseBone { rotation_mode: RotationMode::Xyz, ..Default::default() })).into_iter().collect();
    d.add_object("Rig", o);
    let path = |b: &str, f: &str| format!("pose.bones[\"{b}\"].{f}");
    d.key(Kind::Object, "Rig", &path("Dial", "rotation_euler"), 1.0, &[0.0; 3], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Rig", &path("Dial", "rotation_euler"), 11.0, &[1.0, 0.0, 0.0], Interpolation::Linear).unwrap();
    let var = |bone: &str, ty: &str, space| vec![DriverVar { name: "v".into(), kind: DriverVarKind::Transforms, id: "Rig".into(), bone: bone.into(), transform_type: ty.into(), space, ..Default::default() }];
    // written against the order they need: Copy <- height of High <- Low <- Dial
    driver(&mut d, "Rig", &path("Copy", "location"), 1, "v - 5", var("High", "LOC_Z", Space::World));
    driver(&mut d, "Rig", &path("Follow", "rotation_euler"), 0, "2 * v", var("Low", "ROT_X", Space::Local));
    driver(&mut d, "Rig", &path("Low", "rotation_euler"), 0, "v / 2", var("Dial", "ROT_X", Space::Local));
    let mut e = Evaluator::new();
    let look = |s: &EvalScene, n: &str| s.objects["Rig"].bones[d.armature("Rig").unwrap().bones.get_index_of(n).unwrap()];
    for f in [6.0, 1.0, 11.0, 3.0, 6.0] {
        let s = e.eval(&d, f, V);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        let dial = (f - 1.0) / 10.0;
        assert!((look(&s, "Copy").translation.z - (dial / 2.0).cos()).abs() < 1e-5, "{f}: {}", look(&s, "Copy").translation);
        assert!(look(&s, "Follow").matrix3.abs_diff_eq(look(&s, "Dial").matrix3, 1e-5), "{f}");
        same(&Evaluator::new().eval(&d, f, V), &s, "from scratch");
    }
}

#[test]
fn a_hand_can_hold_on_to_its_own_leg() {
    let d = character();
    let mut e = Evaluator::new();
    let (rig, i) = (d.armature("Rig").unwrap().clone(), |n: &str| d.armature("Rig").unwrap().bones.get_index_of(n).unwrap());
    for f in [1.0, 7.0, 12.0, 20.0] {
        let s = e.eval(&d, f, V);
        let b = &s.objects["Rig"].bones;
        let tail = |n: &str| b[i(n)].transform_point3(Vec3::Y * rig.bones[n].length());
        let foot = s.objects["Rig"].matrix_world.inverse().transform_point3(at(&s, "Foot"));
        let hip = vec3(0.1, 0.0, 1.0);
        if foot.distance(hip) < 0.9 {
            assert!(tail("Shin.L").distance(foot) < 1e-4, "{f}: {} {foot}", tail("Shin.L"));
            let knee: Vec3 = b[i("Shin.L")].translation.into();
            let line = hip + (foot - hip) * (knee - hip).dot(foot - hip) / (foot - hip).length_squared();
            assert!((knee - line).y < -0.01, "knees bend forward (-Y): {knee} {line}");
        }
        let goal: Vec3 = b[i("Thigh.L")].translation.into();
        assert!(tail("Fore.R").distance(goal) < 1e-3, "{f}: {} {goal}", tail("Fore.R"));
    }
}

/// Moving the target a little moves the limb a little, through straight and folded poses.
#[test]
fn ik_does_not_pop() {
    let mut d = Doc::empty();
    for bones in [2, 3, 5] {
        let mut a = Armature::default();
        for i in 0..bones {
            a.bones.insert(format!("B{i}"), Bone { parent: (i > 0).then(|| format!("B{}", i - 1)), head: vec3(0.0, 0.0, -(i as f32)), tail: vec3(0.0, 0.0, -(i as f32) - 1.0), use_connect: true, ..Default::default() });
        }
        let len = bones as f32;
        d.armatures.clear();
        d.objects.clear();
        d.add_armature("Rig", a);
        d.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
        empty(&mut d, "Goal", Vec3::ZERO);
        let c: Constraint = serde_json::from_value(serde_json::json!({"type": "IK", "target": "Goal", "use_stretch": false})).unwrap();
        d.object_mut("Rig").unwrap().pose.bones.insert(format!("B{}", bones - 1), PoseBone { constraints: vec![c], ..Default::default() });
        let mut e = Evaluator::new();
        let mut last: Option<Vec<Vec3>> = None;
        for i in 0..=400 {
            // from out of reach to folded up, while swinging sideways
            let t = i as f32 / 400.0;
            let r = len * (1.1 - 0.95 * t);
            let goal = Quat::from_rotation_y(t * 1.2) * vec3(0.0, 0.0, -r);
            d.object_mut("Goal").unwrap().location = goal;
            let s = e.eval(&d, 1.0, V);
            let b = &s.objects["Rig"].bones;
            let joints: Vec<Vec3> = b.iter().map(|m| m.translation.into()).chain([b[bones - 1].transform_point3(Vec3::Y)]).collect();
            if r < len {
                assert!(joints[bones].distance(goal) < 2e-3 * len, "{bones} bones, {t}: {} {goal}", joints[bones]);
            }
            for w in joints.windows(2) {
                assert!((w[0].distance(w[1]) - 1.0).abs() < 1e-3);
            }
            if let Some(l) = &last {
                let far = l.iter().zip(&joints).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
                // just below full reach a joint moves with the square root of what is missing
                assert!(far < if r > len * 0.97 { 0.16 * len } else { 0.05 * len }, "{bones} bones at {t}: jumped by {far}");
            }
            last = Some(joints);
        }
    }
}

/// A drives B's place, B drives A's turn: no property needs itself, so this is no circle.
#[test]
fn two_objects_can_drive_each_other() {
    let mut d = Doc::empty();
    empty(&mut d, "A", vec3(3.0, 0.0, 0.0));
    empty(&mut d, "B", vec3(0.0, 0.0, 0.5));
    let read = |id: &str, path: &str| vec![DriverVar { name: "v".into(), id_type: "objects".into(), id: id.into(), data_path: path.into(), ..Default::default() }];
    driver(&mut d, "A", "rotation_euler", 2, "v * 2", read("B", "location.z"));
    driver(&mut d, "B", "location", 0, "v + 1", read("A", "location.x"));
    let mut a = Action::default();
    let mut c = FCurve::new("location", 0);
    c.insert(1.0, 3.0, Interpolation::Linear);
    c.insert(11.0, 13.0, Interpolation::Linear);
    a.fcurves.push(c);
    d.actions.insert("Go".into(), a.into());
    d.object_mut("A").unwrap().animation.action = Some("Go".into());
    let mut e = Evaluator::new();
    for f in [1.0, 6.0, 11.0, 3.5] {
        let s = e.eval(&d, f, V);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        assert!((at(&s, "B").x - (f + 3.0)).abs() < 1e-4, "frame {f}: {}", at(&s, "B"));
        assert!((s.objects["A"].matrix_world.matrix3.x_axis.y - 1.0f32.sin()).abs() < 1e-4);
        same(&s, &Evaluator::new().eval(&d, f, V), "fresh");
    }
    // dragging what the other one reads
    d.object_mut("B").unwrap().location.z = 0.25;
    d.object_mut("A").unwrap().animation.action = None;
    let s = e.eval(&d, 11.0, V);
    assert!((at(&s, "B").x - 4.0).abs() < 1e-4, "{}", at(&s, "B"));
    assert!((s.objects["A"].matrix_world.matrix3.x_axis.y - 0.5f32.sin()).abs() < 1e-4);
}
