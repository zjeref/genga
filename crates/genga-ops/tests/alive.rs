//! Physics operators through the real evaluator: what an agent gets when it lets things fall, wave and fly.
//! Pictures: `cargo test -p genga-ops --test alive -- --ignored` with a folder in `GENGA_SHEETS`.
use genga_core::{preview::*, *};
use genga_ops::Session;
use std::sync::Arc;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn stage() -> Session {
    let mut s = Session::with(Doc::empty());
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Floor", "size": [10, 10, 0] }));
    s
}
fn at(e: &EvalScene, n: &str) -> Vec3 {
    e.objects[n].matrix_world.translation.into()
}
fn near(a: &Affine3A, b: &Affine3A, by: f32) -> bool {
    a.abs_diff_eq(*b, by)
}

#[test]
fn a_falling_box_becomes_keys() {
    for op in ["sim.bake", "anim.bake"] {
        let mut s = stage();
        call(&mut s, "rigidbody.add", json!({ "objects": "Floor", "type": "passive" }));
        call(&mut s, "object.add", json!({ "type": "empty", "name": "Table", "location": [1, 0, 0.5], "rotation": [0, 0, 30] }));
        call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 0.5, "location": [0, 0, 2], "rotation": [20, 30, 0] }));
        call(&mut s, "rigidbody.add", json!({ "objects": "Box", "spin": [0, 0, 90], "velocity": [0.5, 0, 0] }));
        call(&mut s, "object.parent", json!({ "objects": "Box", "parent": "Table" }));
        let frames: Vec<f32> = (1..=60).map(|f| f as f32).collect();
        let before: Vec<Affine3A> = frames.iter().map(|f| s.eval_at(*f).objects["Box"].matrix_world).collect();
        assert!(before[0].translation.z > 1.99 && before[59].translation.z < 0.45, "{} {}", before[0].translation, before[59].translation);
        call(&mut s, op, json!({ "objects": "Box", "frame_start": 1, "frame_end": 60 }));
        assert!(s.doc.objects["Box"].rigid_body.as_ref().is_none_or(|b| b.kinematic));
        for (f, want) in frames.iter().zip(&before) {
            let have = s.eval_at(*f).objects["Box"].matrix_world;
            assert!(near(&have, want, 2e-3), "{op}, frame {f}: {have:?} {want:?}");
        }
        assert!(s.scene_warnings().is_empty());
    }
}

#[test]
fn a_flag_waves_and_the_pole_holds_it() {
    let mut s = stage();
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Flag", "size": [1.5, 1, 0], "location": [0, 0, 2], "rotation": [90, 0, 0] }));
    s.call("cloth.add", json!({ "object": "Flag", "preset": "flag" })).unwrap();
    let shape = |s: &mut Session, f: f32| {
        let e = s.eval_at(f);
        let (m, t) = (e.objects["Flag"].mesh.clone().unwrap(), e.objects["Flag"].matrix_world);
        m.positions.iter().map(|p| t.transform_point3(*p)).collect::<Vec<Vec3>>()
    };
    let (a, b, c) = (shape(&mut s, 1.0), shape(&mut s, 30.0), shape(&mut s, 40.0));
    let moved = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!(moved(&a, &b) > 0.1 && moved(&b, &c) > 0.05, "{} {}", moved(&a, &b), moved(&b, &c));
    let held = a.iter().zip(&c).filter(|(a, c)| a.distance(**c) < 1e-4).count();
    assert!(held >= 2, "something holds on to the pole");
    let i = s.simulated();
    assert_eq!((i.len(), &*i[0].object, i[0].frames), (1, "Flag", Some((1.0, 40.0))));
    assert!(s.scene_warnings().is_empty(), "{:?}", s.scene_warnings());
}

#[test]
fn every_effect_flies() {
    for p in ["snow", "rain", "sparks", "smoke", "petals", "confetti", "dust", "bubbles", "fireworks", "magic"] {
        let mut s = stage();
        call(&mut s, "object.add", json!({ "type": "cube", "name": "House", "size": 1 }));
        call(&mut s, "collision.add", json!({ "objects": ["Floor", "House"] }));
        call(&mut s, "particles.add", json!({ "preset": p }));
        let most = [24.0, 48.0, 100.0].map(|f| s.eval_at(f).instances.iter().filter(|i| i.particle_age >= 0.0).count()).into_iter().max().unwrap();
        assert!(most > 5, "{p}: {most}");
        let e = s.eval_at(48.0);
        assert!(e.instances.iter().all(|i| i.transform.is_finite() && i.prev_transform.is_finite()), "{p}");
        // a visible material each
        for i in e.instances.iter().filter(|i| i.particle_age >= 0.0) {
            assert!(i.materials.iter().flatten().all(|m| e.materials.contains_key(m)), "{p}: {:?}", i.materials);
        }
        assert!(s.scene_warnings().is_empty(), "{p}: {:?}", s.scene_warnings());
    }
}

#[test]
fn hair_can_be_baked() {
    let mut s = stage();
    let bones = json!([
        { "name": "Head", "head": [0, 0, 1.5], "tail": [0, 0, 1.8] },
        { "name": "Hair_1", "parent": "Head", "head": [0, 0.1, 1.75], "tail": [0, 0.15, 1.55] },
        { "name": "Hair_2", "parent": "Hair_1", "tail": [0, 0.17, 1.35] },
        { "name": "Hair_3", "parent": "Hair_2", "tail": [0, 0.18, 1.15] }
    ]);
    call(&mut s, "armature.add", json!({ "name": "Rig", "bones": bones }));
    call(&mut s, "anim.keys", json!({ "object": "Rig", "path": "location", "keys": [[1, 0, 0, 0], [12, 0, -1, 0], [24, 0, -1, 0]] }));
    call(&mut s, "spring.add", json!({ "bones": "Hair_1", "preset": "hair" }));
    let all = |s: &mut Session| (1..=30).map(|f| s.eval_at(f as f32).objects["Rig"].bones.clone()).collect::<Vec<_>>();
    let before = all(&mut s);
    let tip = |b: &Arc<[Affine3A]>| Vec3::from(b[3].translation);
    assert!(before.iter().any(|b| tip(b).distance(tip(&before[0])) > 0.02), "it swings");
    call(&mut s, "sim.bake", json!({ "frame_start": 1, "frame_end": 30 }));
    assert!(s.simulated().is_empty() && s.doc.armatures["Rig"].springs.is_empty());
    for (f, (a, b)) in before.iter().zip(all(&mut s)).enumerate() {
        assert!(a.iter().zip(b.iter()).all(|(a, b)| near(a, b, 1e-3)), "frame {}", f + 1);
    }
}

#[test]
fn a_ragdoll_in_a_circle_is_no_hang() {
    // a passive body that hangs on an active one: a circle that has to be cut, with a word about it
    let mut s = stage();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "A", "size": 0.5, "location": [0, 0, 3] }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "B", "size": 0.5, "location": [0, 0, 2] }));
    call(&mut s, "rigidbody.add", json!({ "objects": "A" }));
    call(&mut s, "rigidbody.add", json!({ "objects": "B", "type": "passive" }));
    call(&mut s, "object.parent", json!({ "objects": "B", "parent": "A" }));
    let (a, b) = (s.eval_at(20.0), s.eval_at(20.0));
    assert!(Arc::ptr_eq(&a, &b) && at(&a, "A").is_finite() && at(&a, "B").is_finite());
    let mut again = Session::with(s.doc.clone());
    assert_eq!(at(&again.eval_at(20.0), "B"), at(&a, "B"));
}

/// Draw evaluated frames next to each other.
fn picture(path: &str, s: &mut Session, frames: &[f32], cols: usize, from: Vec3, to: Vec3, lens: f32) {
    let size = [640, 400];
    let mut p = Picture::new(cols * size[0], frames.len().div_ceil(cols) * size[1]);
    let dir = (to - from).normalize();
    let cam = EvalCamera { object: "".into(), camera: Arc::new(Camera { lens, ..Default::default() }), transform: Affine3A::from_rotation_translation(look_rotation(dir), from), prev_transform: Affine3A::IDENTITY, focus_distance: 1.0 };
    let vp = cam.projection(size[0] as u32, size[1] as u32) * cam.view();
    for (i, f) in frames.iter().enumerate() {
        let e = s.eval_at(*f);
        let meshes: Vec<(Mesh, &EvalInstance)> = e.instances.iter().filter(|i| i.mesh.tri_count() > 0 && cam.project(i.transform.translation.into(), 100, 100).z > 0.2).map(|i| (Mesh::from_polygons(i.mesh.positions.to_vec(), &i.mesh.indices, &[]).unwrap(), i)).collect();
        let items: Vec<Item> = meshes.iter().map(|(m, i)| {
            let c = i.materials.iter().flatten().next().and_then(|m| e.materials.get(m)).and_then(|m| m.diffuse_color).unwrap_or([0.6, 0.6, 0.6, 1.0]);
            Item { mesh: m, transform: i.transform, color: [c[0].min(1.0), c[1].min(1.0), c[2].min(1.0)], edges: false }
        }).collect();
        p.draw(&items, &vp, dir, [i % cols * size[0], i / cols * size[1], size[0], size[1]]);
    }
    p.save(path).unwrap();
}

#[test]
#[ignore = "draws sheets to look at"]
fn pictures() {
    let dir = std::env::var("GENGA_SHEETS").expect("GENGA_SHEETS = folder for the pictures");
    let mut s = stage();
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Pole", "size": [0.06, 0.06, 3], "location": [-0.75, 0, 1.5], "color": "#888888" }));
    call(&mut s, "object.add", json!({ "type": "plane", "name": "Flag", "size": [1.5, 1, 0], "location": [0, 0, 2.4], "rotation": [90, 0, 0], "color": "#c03030" }));
    call(&mut s, "cloth.add", json!({ "object": "Flag", "preset": "flag" }));
    call(&mut s, "rigidbody.add", json!({ "objects": "Floor", "type": "passive" }));
    for i in 0..12 {
        call(&mut s, "object.add", json!({ "type": if i % 3 == 0 { "sphere" } else { "cube" }, "name": "Toy", "size": 0.4, "location": [1.8 + 0.15 * (i % 2) as f32, 0.1 * (i % 3) as f32, 0.5 + 0.5 * i as f32], "rotation": [i * 17, i * 31, 0], "color": (["#e0a030", "#3070c0", "#40a060"][i as usize % 3]) }));
    }
    call(&mut s, "rigidbody.add", json!({ "objects": "Toy*" }));
    call(&mut s, "collision.add", json!({ "objects": ["Floor", "Pole"] }));
    picture(&format!("{dir}/alive.png"), &mut s, &[1.0, 12.0, 24.0, 40.0, 60.0, 100.0], 3, vec3(1.0, -6.0, 1.8), vec3(0.6, 0.0, 1.3), 30.0);
    // petals fall on a turning head
    let mut s = stage();
    call(&mut s, "object.add", json!({ "type": "monkey", "name": "Head", "size": 1.2, "location": [0, 0, 1] }));
    call(&mut s, "collision.add", json!({ "objects": ["Floor", "Head"] }));
    call(&mut s, "anim.keys", json!({ "object": "Head", "path": "rotation", "keys": [[1, 0, 0, -40], [50, 0, 0, 40], [100, 0, 0, -40]] }));
    call(&mut s, "particles.add", json!({ "preset": "petals", "amount": 3 }));
    picture(&format!("{dir}/petals.png"), &mut s, &[1.0, 50.0, 100.0], 3, vec3(1.0, -5.0, 1.8), vec3(0.0, 0.0, 1.0), 35.0);
}
