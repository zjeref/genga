//! The editable history: recording, changing earlier steps, files.

use genga_core::*;
use genga_ops::Session;
use std::sync::Arc;

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn ops(s: &Session) -> Vec<String> {
    s.doc.history.steps.iter().map(|x| x.op.clone()).collect()
}
fn at(s: &mut Session, n: &str) -> Vec3 {
    let b = s.bounds(n).unwrap();
    (b.center() * 1000.0).round() / 1000.0
}
fn empty() -> Session {
    Session::with(Doc::empty())
}
/// A table with a cup and a book on it.
fn still_life() -> Session {
    let mut s = empty();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Table", "size": [2, 1, 0.8], "location": [0, 0, 0.4] }));
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Cup", "size": [0.1, 0.1, 0.12] }));
    call(&mut s, "place.on", json!({ "objects": "Cup", "target": "Table" }));
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Book", "size": [0.2, 0.3, 0.04] }));
    call(&mut s, "place.on", json!({ "objects": "Book", "target": "Cup" }));
    call(&mut s, "object.duplicate", json!({ "objects": "Book" }));
    call(&mut s, "object.transform", json!({ "objects": "Book.001", "move": [0.5, 0, 0] }));
    s
}

#[test]
fn steps_are_recorded_with_names_and_author() {
    let mut s = still_life();
    s.who = "agent".into();
    call(&mut s, "material.add", json!({ "name": "Red", "color": "red", "objects": "Table" }));
    // looking does not count
    call(&mut s, "scene.info", json!({}));
    let r = call(&mut s, "recipe.steps", json!({}));
    let l = r["steps"].as_array().unwrap();
    assert_eq!(l.len(), 8);
    assert_eq!(l[0]["op"], "object.add");
    assert_eq!(l[0]["made"], json!(["Table"]));
    assert_eq!(l[7]["who"], "agent");
    assert_eq!(l[7]["made"], json!(["Red"]));
    // failing calls leave nothing
    err(&mut s, "object.transform", json!({ "objects": "Nobody", "move": [1, 0, 0] }));
    assert_eq!(s.doc.history.steps.len(), 8);
    assert_eq!(call(&mut s, "recipe.steps", json!({ "search": "cup" }))["steps"].as_array().unwrap().len(), 3);
}

#[test]
fn changing_an_early_step_moves_what_was_built_on_it() {
    let mut s = still_life();
    let before = s.doc.clone();
    let r = call(&mut s, "recipe.change", json!({ "step": 1, "params": { "size": [3, 1, 1.0], "location[2]": 0.5 } }));
    assert_eq!(r["ran"], 7);
    assert!(r["skipped"].is_null(), "{r}");
    assert!((s.bounds("Cup").unwrap().min.z - 1.0).abs() < 1e-5);
    assert!((s.bounds("Book").unwrap().min.z - 1.12).abs() < 1e-5);
    assert_eq!(at(&mut s, "Book.001").x, 0.5);
    assert_eq!(s.doc.history.steps.len(), 7);
    // one undo brings all of it back, history included
    s.undo();
    assert!((s.bounds("Cup").unwrap().min.z - 0.8).abs() < 1e-5);
    assert_eq!(s.doc.history.steps[0].params, before.history.steps[0].params);
    // a value that cannot work changes nothing
    let e = err(&mut s, "recipe.change", json!({ "step": 1, "params": { "type": "cubb" } }));
    assert!(e.contains("Nothing was changed"), "{e}");
    let e = err(&mut s, "recipe.change", json!({ "step": 1, "params": { "sizee": 3 } }));
    assert!(e.contains("size"), "{e}");
    let e = err(&mut s, "recipe.change", json!({ "step": 9, "params": {} }));
    assert!(e.contains("steps 1 to 7"), "{e}");
}

#[test]
fn a_new_name_is_followed_and_missing_things_are_reported() {
    let mut s = still_life();
    let r = call(&mut s, "recipe.change", json!({ "step": 2, "params": { "name": "Mug" } }));
    assert!(r["skipped"].is_null(), "{r}");
    assert!((s.bounds("Mug").unwrap().min.z - 0.8).abs() < 1e-5);
    assert!((s.bounds("Book").unwrap().min.z - 0.92).abs() < 1e-5, "the book stands on the mug");
    // without the mug the book stays where it was made, and we hear why
    let r = call(&mut s, "recipe.remove", json!({ "steps": 2 }));
    let skipped = r["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 2, "{r}");
    assert!(skipped[0]["why"].as_str().unwrap().contains("removed"), "{r}");
    assert_eq!(s.doc.objects.len(), 3);
    assert_eq!(s.doc.history.steps.len(), 6);
    assert_eq!(call(&mut s, "recipe.steps", json!({}))["steps"][1]["problem"].is_string(), true);
    // putting it back repairs those steps
    call(&mut s, "recipe.insert", json!({ "before": 2, "op": "object.add", "params": { "type": "sphere", "name": "Mug", "size": 0.2 } }));
    assert!(s.doc.history.steps.iter().all(|x| x.problem.is_none()));
    assert!((s.bounds("Book").unwrap().min.z - 1.0).abs() < 2e-3);
}

#[test]
fn steps_can_be_switched_off_and_moved() {
    let mut s = still_life();
    call(&mut s, "recipe.disable", json!({ "steps": [6, 7] }));
    assert!(!s.doc.objects.contains_key("Book.001"));
    call(&mut s, "recipe.disable", json!({ "steps": [6, 7], "disable": false }));
    assert_eq!(at(&mut s, "Book.001").x, 0.5);
    // the copy is made before the book is put on the cup: it stays on the ground
    call(&mut s, "recipe.move", json!({ "step": 6, "to": 5 }));
    assert_eq!(ops(&s)[4..], ["object.duplicate", "place.on", "object.transform"]);
    assert!(at(&mut s, "Book.001").z.abs() < 1e-5);
    assert!((s.bounds("Book").unwrap().min.z - 0.92).abs() < 1e-5);
    // from a clean copy the same steps give the same scene
    let mut t = empty();
    for x in s.doc.history.steps.clone() {
        call(&mut t, &x.op, x.params.clone());
    }
    assert_eq!(t.doc.objects.len(), s.doc.objects.len());
    for n in s.doc.objects.keys().cloned().collect::<Vec<_>>() {
        assert_eq!(at(&mut t, &n), at(&mut s, &n), "{n}");
    }
}

#[test]
fn dragging_is_one_step() {
    let mut s = still_life();
    let n = s.doc.history.steps.len();
    for i in 1..=50 {
        call(&mut s, "object.transform", json!({ "objects": "Cup", "location": [i as f32 * 0.01, 0, 1] }));
    }
    for _ in 0..50 {
        call(&mut s, "object.transform", json!({ "objects": "Cup", "move": [0, 0.01, 0] }));
    }
    for i in 0..20 {
        call(&mut s, "prop.set", json!({ "name": "Table", "path": "location[0]", "value": i }));
    }
    assert!(s.doc.history.steps.len() <= n + 3, "{:?}", &ops(&s)[n..]);
    let was = (at(&mut s, "Cup"), at(&mut s, "Table"));
    assert_eq!(was.0, vec3(0.5, 0.5, 1.0));
    call(&mut s, "recipe.change", json!({ "step": 1, "params": {} }));
    assert_eq!((at(&mut s, "Cup"), at(&mut s, "Table")), was);
}

#[test]
fn a_batch_is_one_undo_and_several_steps() {
    let mut s = empty();
    s.batch("Make a snowman", &[("object.add".into(), json!({ "type": "sphere", "name": "Body", "size": 1 })), ("object.add".into(), json!({ "type": "sphere", "name": "Head", "size": 0.6, "location": [0, 0, 0.7] }))]).unwrap();
    let r = call(&mut s, "recipe.steps", json!({}));
    assert_eq!(r["steps"][1]["part_of"], "Make a snowman");
    assert_eq!(s.doc.objects.len(), 2);
    s.undo();
    assert_eq!((s.doc.objects.len(), s.doc.history.steps.len()), (0, 0));
    s.redo();
    assert_eq!((s.doc.objects.len(), s.doc.history.steps.len()), (2, 2));
}

#[test]
fn changes_without_operators_are_kept_too() {
    let mut s = still_life();
    let n = s.doc.history.steps.len();
    // what the window does while something is dragged
    let before = s.doc.clone();
    s.doc.object_mut("Cup").unwrap().location.x = 0.7;
    s.push_undo("Move", before);
    // and what a script does that writes into the document
    Arc::make_mut(s.doc.meshes.get_mut("Table").unwrap()).positions.make_mut()[0].z += 0.25;
    call(&mut s, "object.add", json!({ "type": "cone", "name": "Hat" }));
    assert_eq!(ops(&s)[n..], ["prop.set", "data.patch", "object.add"]);
    let mesh = s.doc.meshes["Table"].clone();
    let r = call(&mut s, "recipe.change", json!({ "step": 4, "params": { "size": [0.4, 0.3, 0.04] } }));
    assert!(r["skipped"].is_null(), "{r}");
    assert_eq!(at(&mut s, "Cup").x, 0.7);
    assert_eq!(*s.doc.meshes["Table"], *mesh);
    assert_eq!(s.doc.objects.len(), 5);
}

#[test]
fn history_survives_a_file_and_folds() {
    let dir = std::env::temp_dir().join(format!("genga-history-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.genga");
    let mut s = still_life();
    call(&mut s, "file.save", json!({ "path": path }));
    let mut t = empty();
    call(&mut t, "file.open", json!({ "path": path }));
    assert_eq!(ops(&t), ops(&s));
    call(&mut t, "recipe.change", json!({ "step": 1, "params": { "size": [2, 1, 1.8] } }));
    assert!((t.bounds("Cup").unwrap().min.z - 1.3).abs() < 1e-5);
    // older steps become the starting point
    assert_eq!(call(&mut t, "recipe.fold", json!({ "keep": 3 })), json!({ "folded": 4, "left": 3 }));
    let e = err(&mut t, "recipe.change", json!({ "step": 2, "params": {} }));
    assert!(e.contains("too old") && e.contains('5'), "{e}");
    call(&mut t, "recipe.change", json!({ "step": 7, "params": { "move": [0.9, 0, 0] } }));
    assert_eq!(at(&mut t, "Book.001").x, 0.9);
    call(&mut t, "file.save", json!({ "path": path }));
    let mut u = empty();
    call(&mut u, "file.open", json!({ "path": path }));
    assert_eq!((u.doc.history.folded, u.doc.history.steps.len()), (4, 3));
    call(&mut u, "recipe.change", json!({ "step": 7, "params": { "move": [0.8, 0, 0] } }));
    assert_eq!(at(&mut u, "Book.001").x, 0.8);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 200 steps as they come up while modelling.
fn long(n: usize) -> Session {
    let mut s = empty();
    for i in 0..n / 5 {
        let (a, b) = (format!("Part {i}"), format!("Top {i}"));
        let x = (i % 10) as f32 * 2.0;
        let ty = ["cube", "cylinder", "sphere", "rounded_box"][i % 4];
        call(&mut s, "object.add", json!({ "type": ty, "name": a, "size": [1, 1, 1.0 + i as f32 * 0.01], "location": [x, (i / 10) as f32 * 2.0, 0] }));
        call(&mut s, "object.add", json!({ "type": "torus", "name": b, "size": 0.6 }));
        call(&mut s, "place.on", json!({ "objects": b, "target": a }));
        call(&mut s, "material.add", json!({ "name": format!("Look {i}"), "color": [0.1, 0.5, 0.9], "objects": [a, b] }));
        call(&mut s, "object.transform", json!({ "objects": b, "rotate": [0, 0, 10] }));
    }
    s
}

#[test]
fn two_hundred_steps_replay_quickly() {
    let mut s = long(200);
    assert_eq!(s.doc.history.steps.len(), 200);
    let t = std::time::Instant::now();
    let r = call(&mut s, "recipe.change", json!({ "step": 1, "params": { "size": [1, 1, 3] } }));
    let took = t.elapsed();
    println!("200 steps: {took:?}");
    assert_eq!(r["ran"], 200);
    assert!((s.bounds("Top 0").unwrap().min.z - 1.5).abs() < 1e-4);
    assert!(took.as_secs_f32() < 1.0, "{took:?}");
    // near the end it is only the end that runs
    let r = call(&mut s, "recipe.change", json!({ "step": 199, "params": { "color": "red" } }));
    assert_eq!(r["ran"], 2);
}

#[test]
fn very_long_histories_stay_small() {
    let dir = std::env::temp_dir().join(format!("genga-long-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let size = |s: &mut Session, n: &str| {
        let p = dir.join(n);
        call(s, "file.save", json!({ "path": p }));
        std::fs::metadata(p).unwrap().len()
    };
    let mut s = long(1500);
    let h = s.doc.history.clone();
    assert!(h.steps.len() <= 1000 && h.folded + h.steps.len() == 1500, "{} {}", h.folded, h.steps.len());
    let with = size(&mut s, "with.genga");
    s.doc.history = Default::default();
    let without = size(&mut s, "without.genga");
    println!("file: {without} bytes, with a history of {} steps: {with}", h.steps.len());
    assert!(with < without * 2 + 200_000, "{with} {without}");
    std::fs::remove_dir_all(dir).unwrap();
}
