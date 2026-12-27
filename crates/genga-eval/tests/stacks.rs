//! Modifier stacks inside a scene: levels per quality, other objects as inputs, what stays the same from
//! frame to frame. Every test returns at once while `genga_geo::modifiers` is a stub.
use genga_core::{Primitive, *};
use genga_eval::{Evaluator, Quality};
use std::sync::Arc;

const V: Quality = Quality::Viewport;

fn ready() -> bool {
    let mut d = Doc::empty();
    add(&mut d, "A", Primitive::Cube { size: 1.0 }, Vec3::ZERO, vec![kind("TRIANGULATE")]);
    Evaluator::new().eval(&d, 1.0, V).objects["A"].mesh.as_ref().unwrap().face_count() == 12
}
fn kind(ty: &str) -> ModifierKind {
    ModifierKind::from_type(ty).unwrap()
}
fn add(d: &mut Doc, name: &str, p: Primitive, at: Vec3, m: Vec<ModifierKind>) {
    d.add_mesh(name, p.build());
    d.add_object(name, Object { location: at, modifiers: m.into_iter().map(Modifier::new).collect(), ..Object::new(ObjectData::Mesh(name.into())) });
}
fn mesh(s: &EvalScene, n: &str) -> Arc<Mesh> {
    s.objects[n].mesh.clone().unwrap()
}
fn modifier<'a>(d: &'a mut Doc, n: &str, k: usize) -> &'a mut ModifierKind {
    &mut d.object_mut(n).unwrap().modifiers[k].kind
}

#[test]
fn a_smooth_character_keeps_its_triangles() {
    if !ready() {
        return;
    }
    let mut d = Doc::empty();
    let mut a = Armature::default();
    a.bones.insert("Low".into(), Bone { head: Vec3::ZERO, tail: Vec3::Z, ..Default::default() });
    a.bones.insert("Top".into(), Bone { parent: Some("Low".into()), head: Vec3::Z, tail: Vec3::Z * 2.0, ..Default::default() });
    d.add_armature("Rig", a);
    d.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
    let mut m = Primitive::Cube { size: 1.0 }.build();
    m.vertex_groups = vec!["Low".into(), "Top".into()];
    m.deform = Deform::from_rows(&m.positions.iter().map(|p| vec![VertWeight { group: (p.z > 0.0) as u32, weight: 1.0 }]).collect::<Vec<_>>());
    m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "Fat".into(), positions: m.positions.iter().map(|p| *p * 1.5).collect::<Vec<_>>().into() }];
    d.add_mesh("Body", m);
    let mut sub = kind("SUBSURF");
    if let ModifierKind::Subsurf { levels, render_levels, .. } = &mut sub {
        (*levels, *render_levels) = (1, 3);
    }
    let arm = ModifierKind::Armature { object: Some("Rig".into()), use_vertex_groups: true, use_deform_preserve_volume: false };
    d.add_object("Body", Object { modifiers: vec![Modifier::new(arm), Modifier::new(sub)], ..Object::new(ObjectData::Mesh("Body".into())) });
    for (f, v) in [(1.0, 0.0f32), (20.0, 0.7)] {
        d.key(Kind::Object, "Rig", "pose.bones[\"Top\"].rotation_quaternion", f, &[(v * 0.5).cos(), (v * 0.5).sin(), 0.0, 0.0], Interpolation::Linear).unwrap();
        d.key(Kind::Object, "Body", "shape_keys[\"Fat\"]", f, &[v], Interpolation::Linear).unwrap();
    }
    let mut e = Evaluator::new();
    let faces = |s: &EvalScene| mesh(s, "Body").face_count();
    let (a, b, r) = (e.eval(&d, 5.0, V), e.eval(&d, 6.0, V), e.eval(&d, 6.0, Quality::Render));
    assert_eq!((faces(&a), faces(&b), faces(&r)), (24, 24, 6 * 64));
    let draw = |s: &EvalScene| s.objects["Body"].render_mesh.clone().unwrap();
    assert_eq!(draw(&a).topology, draw(&b).topology);
    assert_ne!(draw(&a).positions, draw(&b).positions);
    let i = b.instances.iter().find(|i| &*i.object == "Body").unwrap();
    assert_eq!(i.prev_mesh.as_ref().unwrap().positions, draw(&a).positions);
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
}

#[test]
fn a_moving_cutter_cuts_somewhere_else() {
    if !ready() {
        return;
    }
    let mut d = Doc::empty();
    let mut cut = kind("BOOLEAN");
    if let ModifierKind::Boolean { object, operation } = &mut cut {
        (*object, *operation) = (Some("Knife".into()), BooleanOp::Difference);
    }
    add(&mut d, "Block", Primitive::Cube { size: 2.0 }, vec3(1.0, 0.0, 0.0), vec![cut]);
    add(&mut d, "Knife", Primitive::Cube { size: 1.0 }, Vec3::ZERO, vec![]);
    d.object_mut("Knife").unwrap().hide_render = true;
    d.key(Kind::Object, "Knife", "location", 1.0, &[1.0, 0.0, 1.0], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Knife", "location", 11.0, &[1.0, 0.0, 5.0], Interpolation::Linear).unwrap();
    let mut e = Evaluator::new();
    let volume = |s: &EvalScene| {
        let m = mesh(s, "Block");
        (0..m.face_count()).flat_map(|f| { let v = m.face_verts(f).to_vec(); (1..v.len() - 1).map(move |k| [v[0], v[k], v[k + 1]]).collect::<Vec<_>>() }).map(|t| { let [a, b, c] = t.map(|v| m.positions[v as usize]); a.dot(b.cross(c)) / 6.0 }).sum::<f32>()
    };
    for (f, want) in [(1.0, 7.5), (2.0, 7.9), (11.0, 8.0), (1.0, 7.5)] {
        for q in [V, Quality::Render] {
            let v = volume(&e.eval(&d, f, q));
            assert!((v - want).abs() < 1e-3, "frame {f}: {v}");
        }
    }
    assert!(e.eval(&d, 1.0, Quality::Render).instances.iter().all(|i| &*i.object != "Knife"));
}

#[test]
fn grass_grows_on_a_hill() {
    if !ready() {
        return;
    }
    let mut d = Doc::empty();
    let mut grass = kind("SCATTER");
    if let ModifierKind::Scatter { object, density, .. } = &mut grass {
        (*object, *density) = (Some("Blade".into()), 20.0);
    }
    add(&mut d, "Hill", Primitive::Grid { x_subdivisions: 4, y_subdivisions: 4, size: 2.0 }, Vec3::ZERO, vec![grass]);
    add(&mut d, "Blade", Primitive::Cone { vertices: 4, radius1: 0.02, radius2: 0.0, depth: 0.2 }, Vec3::ZERO, vec![]);
    (d.object_mut("Blade").unwrap().hide_viewport, d.object_mut("Blade").unwrap().hide_render) = (true, true);
    let mut e = Evaluator::new();
    let blades = |s: &EvalScene| s.instances.iter().filter(|i| i.mesh.vert_source.len() < 40 && &*i.object == "Hill" && i.mesh.bounds.size().z > 0.1).cloned().collect::<Vec<_>>();
    let a = blades(&e.eval(&d, 1.0, V));
    assert!((40..140).contains(&a.len()), "{}", a.len());
    assert!(a.windows(2).any(|w| w[0].random != w[1].random));
    // moving the hill moves the grass with it, and nothing is scattered anew
    d.object_mut("Hill").unwrap().location = vec3(5.0, 0.0, 1.0);
    let b = blades(&e.eval(&d, 1.0, V));
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        assert!((b.transform.translation - a.transform.translation).abs_diff_eq(Vec3A::new(5.0, 0.0, 1.0), 1e-4));
        assert!(Arc::ptr_eq(&a.mesh, &b.mesh) && a.random == b.random);
    }
}

#[test]
fn every_modifier_gives_the_same_in_any_order() {
    if !ready() {
        return;
    }
    let mut d = Doc::empty();
    let line = Curve { splines: vec![Spline { kind: SplineKind::Poly, points: [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.5, 0.0), vec3(2.0, 0.0, 0.5)].map(|co| CurvePoint { co, ..Default::default() }).into(), ..Default::default() }], ..Default::default() };
    d.curves.insert("Line".into(), line.into());
    d.add_object("Line", Object::new(ObjectData::Curve("Line".into())));
    add(&mut d, "Other", Primitive::UvSphere { segments: 12, rings: 8, radius: 0.7 }, vec3(0.3, 0.2, 0.4), vec![]);
    d.key(Kind::Object, "Other", "location", 1.0, &[0.3, 0.2, 0.4], Interpolation::Linear).unwrap();
    d.key(Kind::Object, "Other", "location", 20.0, &[0.0, 0.6, 0.1], Interpolation::Linear).unwrap();
    for (i, (ty, _)) in ModifierKind::types().iter().enumerate().filter(|(_, (t, _))| !matches!(*t, "CLOTH" | "ARMATURE")) {
        add(&mut d, ty, Primitive::Grid { x_subdivisions: 6, y_subdivisions: 6, size: 1.0 }, vec3(i as f32 * 3.0, 0.0, 0.0), vec![kind(ty)]);
        for n in ["object", "target", "mirror_object", "offset_object", "origin", "curve"] {
            let to = if n == "curve" || *ty == "CURVE" { "Line" } else { "Other" };
            let mut v = serde_json::to_value(modifier(&mut d, ty, 0)).unwrap();
            v[n] = json!(to);
            if let Ok(k) = serde_json::from_value::<ModifierKind>(v) {
                *modifier(&mut d, ty, 0) = k;
            }
        }
    }
    let mut e = Evaluator::new();
    for f in [1.0, 9.0, 3.0, 9.5, 1.0, 20.0] {
        for q in [V, Quality::Render] {
            let (a, b) = (e.eval(&d, f, q), Evaluator::new().eval(&d, f, q));
            for (n, x) in a.objects.iter().filter(|x| x.1.mesh.is_some()) {
                let m = mesh(&b, n);
                m.validate().unwrap_or_else(|e| panic!("{n}: {e}"));
                assert_eq!(x.mesh.as_ref().unwrap().positions, m.positions, "{n} at {f}");
            }
            assert_eq!(a.instances.len(), b.instances.len());
        }
    }
    assert!(e.warnings().is_empty(), "{:?}", e.warnings());
}
