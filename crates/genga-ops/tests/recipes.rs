//! Parametric assets, versions, variants.

use genga_core::*;
use genga_ops::{Session, domains::recipe};

fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}
fn err(s: &mut Session, op: &str, p: Value) -> String {
    s.call(op, p.clone()).err().unwrap_or_else(|| panic!("{op} {p} should fail")).to_string()
}
fn size(s: &mut Session, n: &str) -> Vec3 {
    s.bounds(n).unwrap().size()
}
/// An own library folder, not the user's.
fn start() -> Session {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("genga-recipes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // SAFETY: every test comes through here before it reads the environment
        unsafe { std::env::set_var("GENGA_RECIPES", &d) };
    });
    Session::with(Doc::empty())
}
fn temp(name: &str) -> String {
    std::env::temp_dir().join(format!("genga-n2-{}-{name}", std::process::id())).to_string_lossy().into_owned()
}

#[test]
fn all_that_come_with_genga_build_at_their_extremes() {
    start();
    let (all, bad) = recipe::library();
    assert!(bad.is_empty(), "{bad:?}");
    let own: Vec<_> = all.into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert!(own.len() >= 30, "{}", own.len());
    let mut wrong = vec![];
    for r in &own {
        assert!(!r.about.is_empty() && !r.tags.is_empty() && r.inputs.len() >= 3, "{} needs a description, tags and inputs", r.recipe);
        for (what, inputs) in recipe::extremes(r) {
            match recipe::build(r, &inputs, "It") {
                Err(e) => wrong.push(format!("{} with {what}: {e}", r.recipe)),
                Ok(d) => {
                    if !d.objects.contains_key("It") {
                        wrong.push(format!("{} with {what}: no single root: {:?}", r.recipe, d.objects.keys().take(6).collect::<Vec<_>>()));
                    }
                    if let Some((n, _)) = d.objects.iter().find(|(_, o)| !o.location.is_finite() || !o.scale.is_finite()) {
                        wrong.push(format!("{} with {what}: {n} is nowhere", r.recipe));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn inputs_change_the_asset_in_place_and_hand_edits_stay() {
    let mut s = start();
    let r = call(&mut s, "recipe.run", json!({ "name": "table", "as": "Desk", "location": [2, 1, 0], "width": 1.2 }));
    assert_eq!(r["objects"][0]["name"], "Desk", "{r}");
    let one = size(&mut s, "Desk");
    assert!((one.x - 1.2).abs() < 0.02, "{one}");
    // by hand: another colour for the top, and it stands somewhere else
    call(&mut s, "object.transform", json!({ "objects": "Desk", "move": [0, 0, 1] }));
    let top = s.doc.objects.keys().find(|n| n.contains("Top")).unwrap().clone();
    call(&mut s, "material.add", json!({ "name": "Blue", "color": "blue", "objects": top }));
    let depth = s.undo_depth();
    let r = call(&mut s, "recipe.set", json!({ "objects": "Desk", "inputs": { "width": 2.4, "legs": "trestle" } }));
    assert_eq!(r["inputs"]["width"], 2.4);
    let two = size(&mut s, "Desk");
    assert!((two.x - 2.4).abs() < 0.02, "{two}");
    let o = &s.doc.objects["Desk"];
    assert!((o.location - vec3(2.0, 1.0, 1.0)).length() < 1e-5, "{}", o.location);
    let r = call(&mut s, "object.info", json!({ "objects": top }));
    assert!(r.to_string().contains("Blue"), "the colour given by hand is gone: {r}");
    // one step back
    s.undo().unwrap();
    assert_eq!(s.undo_depth(), depth);
    // it stands a metre higher than when it was measured, so the last digit may differ
    assert!(size(&mut s, "Desk").distance(one) < 1e-5);
}

#[test]
fn bad_inputs_are_explained() {
    let mut s = start();
    let e = err(&mut s, "recipe.run", json!({ "name": "Chair", "inputs": { "seat_heigt": 1 } }));
    assert!(e.contains("seat_height"), "{e}");
    let e = err(&mut s, "recipe.run", json!({ "name": "Chair", "inputs": { "back": "wavy" } }));
    assert!(e.contains("ladder"), "{e}");
    let e = err(&mut s, "recipe.run", json!({ "name": "Chiar" }));
    assert!(e.contains("Chair"), "{e}");
    let e = err(&mut s, "recipe.run", json!({ "name": "Chair", "inputs": { "width": "wide" } }));
    assert!(e.contains("width"), "{e}");
    assert!(s.doc.objects.is_empty());
    // out of range is allowed to be corrected, and said
    let r = s.call("recipe.run", json!({ "name": "Chair", "inputs": { "slats": 500 } }));
    match r {
        Ok(o) => assert!(!o.warnings.is_empty() || o.result["inputs"]["slats"] == 9, "{:?}", o.result),
        Err(e) => assert!(e.to_string().contains('9'), "{e}"),
    }
}

#[test]
fn your_own_recipe_from_the_history() {
    let mut s = start();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Post", "size": [0.1, 0.1, 1], "location": [0, 0, 0.5] }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Knob", "size": 0.2, "location": [0, 0, 1.1] }));
    call(&mut s, "recipe.save", json!({ "name": "Knob Post", "about": "a post with a knob", "tags": ["garden"], "steps": [1, 2],
        "inputs": { "height": { "value": 1, "min": 0.3, "max": 3, "unit": "m", "sets": ["1.size[2]"] } } }));
    let l = call(&mut s, "recipe.list", json!({ "search": "knob" }));
    assert!(l.to_string().contains("Knob Post"), "{l}");
    let mut t = start();
    call(&mut t, "recipe.run", json!({ "name": "Knob Post", "inputs": { "height": 2 } }));
    assert!(size(&mut t, "Knob Post").z > 1.4);
    // unlinked it is like anything else
    call(&mut t, "recipe.unlink", json!({ "objects": "Knob Post" }));
    err(&mut t, "recipe.set", json!({ "objects": "Knob Post", "inputs": { "height": 1 } }));
    call(&mut t, "recipe.delete", json!({ "name": "Knob Post" }));
    err(&mut start(), "recipe.run", json!({ "name": "Knob Post" }));
    assert!(err(&mut t, "recipe.delete", json!({ "name": "Chair" })).contains("comes with"));
}

#[test]
fn an_asset_keeps_its_recipe_in_the_file() {
    let mut s = start();
    call(&mut s, "recipe.save", json!({ "name": "Own Box", "steps": [{ "op": "object.add", "params": { "type": "cube", "name": "Box", "size": ["=a", "=a * 2", "=h"] } }], "inputs": { "a": 1, "h": 0.5 } }));
    call(&mut s, "recipe.run", json!({ "name": "Own Box" }));
    let f = temp("own.genga");
    call(&mut s, "file.save", json!({ "path": f }));
    call(&mut s, "recipe.delete", json!({ "name": "Own Box" }));
    let mut t = start();
    call(&mut t, "file.open", json!({ "path": f }));
    call(&mut t, "recipe.set", json!({ "objects": "Own Box", "inputs": { "a": 3 } }));
    let z = size(&mut t, "Own Box");
    assert!((z - vec3(3.0, 6.0, 0.5)).length() < 1e-3, "{z}");
    std::fs::remove_file(f).ok();
}

#[test]
fn steps_with_loops_and_expressions() {
    let mut s = start();
    let r = call(&mut s, "recipe.do", json!({ "vars": { "n": 4, "gap": "n * 0.5" }, "steps": [
        { "$repeat": { "i": "=n" }, "$let": { "x": "=i * gap" }, "op": "object.add", "params": { "type": "cube", "name": "Box {i + 1}", "size": 1, "location": ["=x", "=if(i % 2, 1, 0)", 0] } },
        { "$if": "=n > 10", "op": "object.add", "params": { "type": "cone", "name": "Never" } }] }));
    assert_eq!(r["ran"], 4);
    assert_eq!(s.doc.objects["Box 4"].location, vec3(6.0, 1.0, 0.0));
    assert!(!s.doc.objects.contains_key("Never"));
    // one step for the user, and it can be repeated
    s.undo().unwrap();
    assert!(s.doc.objects.is_empty());
    let e = err(&mut s, "recipe.do", json!({ "steps": [{ "op": "object.add", "params": { "type": "cube", "size": "=wrong + 1" } }] }));
    assert!(e.contains("wrong"), "{e}");
    let e = err(&mut s, "recipe.do", json!({ "steps": [{ "op": "object.add", "params": { "type": "cube" } }, { "op": "object.nothing" }] }));
    assert!(e.contains("object."), "{e}");
    assert!(s.doc.objects.is_empty(), "half of it stayed");
}

#[test]
fn versions_open_compare_and_mix() {
    let mut s = start();
    call(&mut s, "recipe.run", json!({ "name": "Table" }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Ball", "size": 0.3, "location": [0, 0, 0.9] }));
    call(&mut s, "version.save", json!({ "name": "first", "note": "with a ball" }));
    assert!(err(&mut s, "version.save", json!({ "name": "first" })).contains("overwrite"));
    call(&mut s, "object.transform", json!({ "objects": "Ball", "move": [1, 0, 0] }));
    call(&mut s, "object.add", json!({ "type": "cone", "name": "Hat", "size": 0.4 }));
    call(&mut s, "object.delete", json!({ "objects": "Table" }));
    let p = temp("compare.png");
    let r = call(&mut s, "version.compare", json!({ "a": "first", "path": p }));
    let t = r.to_string();
    assert!(t.contains("Ball") && t.contains("Hat") && t.contains("Table"), "{t}");
    let i = image::open(&p).unwrap();
    assert!(i.width() > i.height(), "side by side");
    std::fs::remove_file(p).ok();
    let l = call(&mut s, "version.list", json!({}));
    assert_eq!(l["versions"][0]["note"], "with a ball");
    // the table comes back, what is here stays
    call(&mut s, "version.take", json!({ "from": "first", "objects": "Table" }));
    assert!(s.doc.objects.contains_key("Table") && s.doc.objects.contains_key("Hat"));
    assert_eq!(s.doc.objects["Ball"].location.x, 1.0);
    // through a file
    let f = temp("versions.genga");
    call(&mut s, "file.save", json!({ "path": f }));
    let bytes = std::fs::metadata(&f).unwrap().len();
    let mut t = start();
    call(&mut t, "file.open", json!({ "path": f }));
    std::fs::remove_file(f).ok();
    assert!(!t.doc.history.versions["first"].thumbnail.is_empty());
    assert_eq!(t.doc.history.steps.len(), s.doc.history.steps.len());
    let r = call(&mut t, "version.open", json!({ "name": "first" }));
    assert_eq!(t.doc.objects["Ball"].location.x, 0.0);
    assert!(!t.doc.objects.contains_key("Hat"));
    // the unsaved state was not lost, and the steps are those of the version
    assert!(r.to_string().contains("Before first"), "{r}");
    assert_eq!(t.doc.history.steps.len(), 2);
    call(&mut t, "recipe.change", json!({ "step": 2, "params": { "size": 0.6 } }));
    assert!((size(&mut t, "Ball").x - 0.6).abs() < 0.01);
    call(&mut t, "version.open", json!({ "name": "Before first" }));
    assert!(t.doc.objects.contains_key("Hat"));
    // three versions of the same things cost little
    assert!(bytes < 400_000, "{bytes}");
    call(&mut t, "version.rename", json!({ "name": "first", "to": "calm" }));
    call(&mut t, "version.remove", json!({ "versions": "Before*" }));
    assert_eq!(t.doc.history.versions.keys().collect::<Vec<_>>(), ["calm"]);
    assert!(err(&mut t, "version.open", json!({ "name": "clam" })).contains("calm"));
}

#[test]
fn variants_are_picked_and_bred() {
    let mut s = start();
    let p = temp("vary.png");
    let r = call(&mut s, "version.vary", json!({ "recipe": "Rock", "count": 4, "seed": 5, "path": p }));
    assert_eq!(r["variants"].as_array().unwrap().len(), 4);
    assert!(s.doc.objects.is_empty(), "looking adds nothing");
    let again = call(&mut s, "version.vary", json!({ "recipe": "Rock", "count": 4, "seed": 5, "path": p }));
    assert_eq!(r["variants"], again["variants"]);
    let b = call(&mut s, "version.breed", json!({ "parents": [2, 3], "count": 4, "path": p }));
    assert_eq!(b["variants"].as_array().unwrap().len(), 4);
    assert!(err(&mut s, "version.pick", json!({ "number": 9 })).contains("1 to 4"));
    call(&mut s, "version.pick", json!({ "number": 3, "name": "Boulder", "location": [1, 0, 0] }));
    assert_eq!(s.doc.objects["Boulder"].location.x, 1.0);
    // it is a normal step
    assert_eq!(s.doc.history.steps.last().unwrap().op, "recipe.run");
    // open values in any steps
    let r = call(&mut s, "version.vary", json!({ "operators": [{ "op": "object.transform", "params": { "objects": "Boulder", "scale": { "$range": [0.5, 2] } } }], "count": 3, "path": p }));
    assert_eq!(r["variants"].as_array().unwrap().len(), 3, "{r}");
    let before = size(&mut s, "Boulder");
    call(&mut s, "version.pick", json!({ "number": 2 }));
    assert_ne!(before, size(&mut s, "Boulder"));
    std::fs::remove_file(p).ok();
}

#[test]
fn every_recipe_that_comes_along_has_a_picture() {
    for (r, own) in recipe::library().0.iter().filter(|x| !x.1) {
        let p = recipe::thumbnail(&r.recipe).unwrap_or_else(|| panic!("{} has none (own: {own})", r.recipe));
        let i = image::load_from_memory(p).unwrap_or_else(|e| panic!("{}: {e}", r.recipe)).to_rgb8();
        assert_eq!(i.dimensions(), (192, 144));
        // something is on it
        let corner = i.get_pixel(1, 1).0;
        let other = i.pixels().filter(|p| p.0.iter().zip(corner).any(|(a, b)| a.abs_diff(b) > 24)).count();
        assert!(other > 150, "{}: {other}", r.recipe);
    }
}

#[test]
fn stairs_say_when_they_are_too_steep() {
    let mut s = start();
    let mut said = |op: &str, p: Value| s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).warnings;
    assert!(said("recipe.run", json!({ "name": "Stairs", "as": "Stairs" })).is_empty());
    let w = said("recipe.set", json!({ "objects": "Stairs", "rise": 0.24, "run": 0.2 }));
    assert!(w.len() == 1 && w[0].contains("rise 50 degrees") && w[0].contains("\"run\" larger"), "{w:?}");
    let w = said("recipe.run", json!({ "name": "Stairs", "as": "Turning", "style": "spiral", "turn": 12, "width": 0.9 }));
    assert!(w.len() == 1 && w[0].contains("\"turn\" larger"), "{w:?}");
    let w = said("recipe.run", json!({ "name": "Stairs", "as": "Narrow", "width": 0.7 }));
    assert!(w.len() == 1 && w[0].contains("does not fit"), "{w:?}");
    assert!(said("recipe.run", json!({ "name": "Stairs", "as": "Bare", "width": 0.7, "railing": false })).is_empty());
}
