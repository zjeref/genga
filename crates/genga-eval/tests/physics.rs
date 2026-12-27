//! Rigid bodies, cloth, particles and springs inside a scene: they start from what animation says, other
//! things follow them, and the order in which frames are asked for changes nothing.
use genga_core::{Primitive, *};
use genga_eval::{Evaluator, Quality, SimKind};

const V: Quality = Quality::Viewport;

fn add(d: &mut Doc, name: &str, p: Primitive, at: Vec3) {
    d.add_mesh(name, p.build());
    d.add_object(name, Object { location: at, ..Object::new(ObjectData::Mesh(name.into())) });
}
fn body(d: &mut Doc, name: &str, kind: RigidBodyKind) {
    d.object_mut(name).unwrap().rigid_body = Some(RigidBody { kind, collision_shape: CollisionShape::Box, ..Default::default() });
}
fn at(s: &EvalScene, name: &str) -> Vec3 {
    s.objects[name].matrix_world.translation.into()
}
fn floor(d: &mut Doc) {
    add(d, "Floor", Primitive::Cube { size: 1.0 }, vec3(0.0, 0.0, -0.5));
    d.object_mut("Floor").unwrap().scale = vec3(20.0, 20.0, 1.0);
}
/// Everything a renderer sees, as numbers.
fn numbers(s: &EvalScene) -> Vec<Vec3> {
    let mut v: Vec<Vec3> = s.objects.values().map(|o| o.matrix_world.translation.into()).collect();
    for i in &s.instances {
        v.extend([i.transform.translation.into(), i.prev_transform.translation.into(), vec3(i.random, i.particle_age, 0.0)]);
        v.extend(i.mesh.positions.iter().step_by(7));
        v.extend(i.prev_mesh.iter().flat_map(|m| m.positions.iter().step_by(7)));
    }
    v.extend(s.objects.values().flat_map(|o| o.bones.iter().map(|b| Vec3::from(b.translation))));
    v
}
/// Any order of asking gives what a fresh evaluator gives.
fn same_in_any_order(d: &Doc, frames: &[f32]) {
    let mut e = Evaluator::new();
    for f in frames {
        let s = e.eval(d, *f, V);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        assert!(numbers(&s) == numbers(&Evaluator::new().eval(d, *f, V)), "frame {f}");
    }
}

#[test]
fn boxes_fall_and_take_others_along() {
    let mut d = Doc::empty();
    floor(&mut d);
    add(&mut d, "Box", Primitive::Cube { size: 0.5 }, vec3(0.0, 0.0, 2.25));
    add(&mut d, "Hat", Primitive::Cube { size: 0.2 }, vec3(0.0, 0.0, 0.5));
    d.object_mut("Hat").unwrap().parent = Some("Box".into());
    d.add_object("Eye", Object { constraints: vec![Constraint::new({
        let mut k = ConstraintKind::from_type("COPY_LOCATION").unwrap();
        if let ConstraintKind::CopyLocation { target, .. } = &mut k { *target = Some("Box".into()); }
        k
    })], ..Default::default() });
    body(&mut d, "Floor", RigidBodyKind::Passive);
    body(&mut d, "Box", RigidBodyKind::Active);
    let mut e = Evaluator::new();
    assert_eq!(e.eval(&d, 1.0, V).objects["Box"].matrix_world.translation.z, 2.25);
    let s = e.eval(&d, 10.0, V);
    let fallen = 0.5 * 9.81 * (9.0f32 / 24.0).powi(2);
    assert!((at(&s, "Box").z - (2.25 - fallen)).abs() < 0.03, "{}", at(&s, "Box").z);
    assert!((at(&s, "Hat") - at(&s, "Box") - Vec3::Z * 0.5).length() < 1e-3, "the hat stays on");
    assert!((at(&s, "Eye") - at(&s, "Box")).length() < 1e-6, "constraints see where it fell");
    let i = s.instances.iter().find(|i| &*i.object == "Box").unwrap();
    assert!(i.prev_transform.translation.z > i.transform.translation.z + 0.05, "motion blur");
    let end = e.eval(&d, 60.0, V);
    assert!((at(&end, "Box").z - 0.25).abs() < 0.02, "lies on the floor: {}", at(&end, "Box").z);

    // what is ready can be asked for, and unrelated changes do not throw it away
    let ready = |e: &mut Evaluator, d: &Doc| e.simulated(d).iter().map(|s| (s.kind, s.frames)).collect::<Vec<_>>();
    assert_eq!(ready(&mut e, &d), [(SimKind::RigidBodies, Some((1.0, 60.0)))]);
    add(&mut d, "Bird", Primitive::Cube { size: 0.1 }, vec3(5.0, 0.0, 5.0));
    d.scene_mut().frame_current = 3.0;
    e.eval(&d, 3.0, V);
    assert_eq!(ready(&mut e, &d), [(SimKind::RigidBodies, Some((1.0, 60.0)))], "a new object somewhere else");
    d.object_mut("Box").unwrap().location.z = 3.0;
    assert_eq!(ready(&mut e, &d), [(SimKind::RigidBodies, None)], "old frames are no longer right");
    let s = e.eval(&d, 3.0, V);
    assert!(at(&s, "Box").z > 2.9, "{}", at(&s, "Box").z);
    assert_eq!(ready(&mut e, &d), [(SimKind::RigidBodies, Some((1.0, 3.0)))], "starts over");
    d.object_mut("Box").unwrap().rigid_body = None;
    d.object_mut("Floor").unwrap().rigid_body = None;
    e.eval(&d, 3.0, V);
    assert!(ready(&mut e, &d).is_empty());

    body(&mut d, "Floor", RigidBodyKind::Passive);
    body(&mut d, "Box", RigidBodyKind::Active);
    same_in_any_order(&d, &[30.0, 5.0, 5.5, 80.0, 1.0, 29.0, 0.0]);
    // motion paths go through the simulation as well
    let frames: Vec<f32> = (1..40).map(|f| f as f32).collect();
    let path = e.range(&d, &["Box", "Hat"], &frames).unwrap();
    for (k, f) in frames.iter().enumerate() {
        assert_eq!(path[0][k].matrix_world, e.eval(&d, *f, V).objects["Box"].matrix_world, "frame {f}");
    }
}

#[test]
fn a_moving_lift_carries_a_box_and_drops_it() {
    let mut d = Doc::empty();
    floor(&mut d);
    add(&mut d, "Lift", Primitive::Cube { size: 1.0 }, vec3(0.0, 0.0, 0.5));
    add(&mut d, "Box", Primitive::Cube { size: 0.4 }, vec3(0.0, 0.0, 1.2));
    d.key(Kind::Object, "Lift", "location", 5.0, &[0.0, 0.0, 0.5], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Lift", "location", 53.0, &[0.0, 0.0, 2.5], Interpolation::Linear).unwrap();
    body(&mut d, "Floor", RigidBodyKind::Passive);
    body(&mut d, "Lift", RigidBodyKind::Passive);
    body(&mut d, "Box", RigidBodyKind::Active);
    let mut e = Evaluator::new();
    let s = e.eval(&d, 50.0, V);
    assert!((at(&s, "Box").z - at(&s, "Lift").z - 0.7).abs() < 0.05, "{} on {}", at(&s, "Box").z, at(&s, "Lift").z);
    // the keys of a kinematic body count until it lets go
    let mut d2 = d.clone();
    d2.object_mut("Box").unwrap().location = vec3(4.0, 0.0, 2.2);
    d2.object_mut("Box").unwrap().rigid_body.as_mut().unwrap().kinematic = true;
    d2.key(Kind::Object, "Box", "rigid_body.kinematic", 1.0, &[1.0], Interpolation::Constant).unwrap();
    d2.key(Kind::Object, "Box", "rigid_body.kinematic", 20.0, &[0.0], Interpolation::Constant).unwrap();
    assert_eq!(at(&e.eval(&d2, 19.0, V), "Box").z, 2.2);
    let z = at(&e.eval(&d2, 26.0, V), "Box").z;
    assert!((1.6..2.15).contains(&z), "falls since frame 20: {z}");
    same_in_any_order(&d2, &[40.0, 22.0, 10.0]);
}

#[test]
fn cloth_hangs_and_stays_smooth() {
    let mut d = Doc::empty();
    add(&mut d, "Sheet", Primitive::Grid { x_subdivisions: 14, y_subdivisions: 14, size: 1.0 }, vec3(0.0, 0.0, 2.0));
    add(&mut d, "Ball", Primitive::UvSphere { segments: 24, rings: 12, radius: 0.25 }, vec3(0.0, 0.0, 1.6));
    d.object_mut("Ball").unwrap().modifiers.push(Modifier::new(ModifierKind::Collision { thickness: 0.01, friction: 0.5 }));
    d.object_mut("Sheet").unwrap().modifiers = vec![Modifier::new(ModifierKind::Cloth(ClothSettings::default()))];
    d.key(Kind::Object, "Ball", "location", 30.0, &[0.0, 0.0, 1.6], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Ball", "location", 45.0, &[0.0, 0.0, 2.2], Interpolation::Linear).unwrap();
    let mut e = Evaluator::new();
    let mesh = |s: &EvalScene| s.objects["Sheet"].render_mesh.clone().unwrap();
    let flat = mesh(&e.eval(&d, 1.0, V));
    assert!(flat.bounds.size().z < 1e-4);
    let s = e.eval(&d, 40.0, V);
    let m = mesh(&s);
    assert_eq!(m.topology, flat.topology, "only moves");
    let top = m.bounds.max.z + 2.0;
    let ball = at(&s, "Ball").z + 0.25;
    assert!((ball - 0.01..ball + 0.05).contains(&top), "lies on the ball: {top} on {ball}");
    assert!(m.bounds.size().z > 0.2, "hangs down at the sides");
    assert!(m.normals.iter().all(|n| (n.length() - 1.0).abs() < 1e-3));
    let i = s.instances.iter().find(|i| &*i.object == "Sheet").unwrap();
    assert_eq!(i.prev_mesh.as_ref().unwrap().topology, m.topology);
    // cloth of the final render is its own simulation
    e.eval(&d, 10.0, Quality::Render);
    let ready: Vec<_> = e.simulated(&d).iter().map(|s| (s.kind, s.object.to_string(), s.quality, s.frames)).collect();
    assert_eq!(ready, [(SimKind::Cloth, "Sheet".to_string(), V, Some((1.0, 40.0))), (SimKind::Cloth, "Sheet".to_string(), Quality::Render, Some((1.0, 10.0)))]);
    same_in_any_order(&d, &[20.0, 8.0, 8.5, 33.0, 2.0]);
}

#[test]
fn particles_fly_and_know_their_speed() {
    let mut d = Doc::empty();
    floor(&mut d);
    add(&mut d, "Fountain", Primitive::Plane { size: 0.2 }, vec3(0.0, 0.0, 0.5));
    d.object_mut("Floor").unwrap().modifiers.push(Modifier::new(ModifierKind::Collision { thickness: 0.0, friction: 0.5 }));
    d.object_mut("Fountain").unwrap().particle_systems = vec![ParticleSystem { count: 400, frame_start: 1.0, frame_end: 40.0, lifetime: 60.0, normal_velocity: 3.0, random_velocity: 0.8, size: 0.03, collide: true, ..Default::default() }];
    let mut e = Evaluator::new();
    let drops = |s: &EvalScene| s.instances.iter().filter(|i| i.particle_age >= 0.0).cloned().collect::<Vec<_>>();
    assert!(drops(&e.eval(&d, 1.0, V)).len() < 20);
    let s = e.eval(&d, 41.0, V);
    let p = drops(&s);
    assert_eq!(p.len(), 400);
    assert!(p.iter().all(|i| i.transform.translation.z > -0.05), "none falls through the floor");
    let step: f32 = p.iter().map(|i| (i.transform.translation - i.prev_transform.translation).length()).fold(0.0, f32::max);
    assert!((0.05..0.6).contains(&step), "metres per frame: {step}");
    assert_eq!(e.simulated(&d)[0].frames, Some((1.0, 41.0)));
    same_in_any_order(&d, &[25.0, 12.5, 60.0, 3.0]);
}

#[test]
fn hair_swings_after_the_head() {
    let mut d = Doc::empty();
    let mut a = Armature::default();
    a.bones.insert("Head".into(), Bone { head: Vec3::ZERO, tail: Vec3::Z * 0.2, ..Default::default() });
    for (n, p, z) in [("H1", "Head", 0.2), ("H2", "H1", 0.0), ("H3", "H2", -0.2)] {
        a.bones.insert(n.into(), Bone { parent: Some(p.into()), head: vec3(0.1, 0.0, z), tail: vec3(0.1, 0.0, z - 0.2), ..Default::default() });
    }
    a.springs = vec![SpringChain { name: "Hair".into(), bones: vec!["H1".into(), "H2".into(), "H3".into()], stiffness: 1.0, gravity: 0.5, ..Default::default() }];
    d.add_armature("Rig", a);
    d.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
    add(&mut d, "Bow", Primitive::Cube { size: 0.05 }, Vec3::ZERO);
    let o = d.object_mut("Bow").unwrap();
    (o.parent, o.parent_bone) = (Some("Rig".into()), Some("H3".into()));
    d.key(Kind::Object, "Rig", "location", 10.0, &[0.0; 3], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Rig", "location", 20.0, &[2.0, 0.0, 0.0], Interpolation::Linear).unwrap();
    let mut e = Evaluator::new();
    let lag = |s: &EvalScene| {
        let o = &s.objects["Rig"];
        Vec3::from(o.bones[3].transform_point3(Vec3::Y * 0.2)).x - 0.1
    };
    assert!(lag(&e.eval(&d, 9.0, V)).abs() < 5e-3, "hangs still");
    let s = e.eval(&d, 16.0, V);
    assert!(lag(&s) < -0.1, "stays behind: {}", lag(&s));
    assert!((at(&s, "Bow").x - (s.objects["Rig"].matrix_world.translation.x + 0.1 + lag(&s))).abs() < 1e-4, "what hangs on the tip follows");
    assert_eq!(e.simulated(&d)[0].kind, SimKind::Springs);
    same_in_any_order(&d, &[14.0, 18.5, 11.0, 30.0]);
}
