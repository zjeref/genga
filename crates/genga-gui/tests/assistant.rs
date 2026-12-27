//! The assistant and history panels, used as a person would, with a stand-in for the `claude` program
//! (`fake-claude.py`). `GENGA_SHOTS=<folder>` keeps pictures.

use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use genga_gui::{App, editors::assistant::{Item, Verdict}, *};
use genga_ops::Session;
use std::{path::PathBuf, sync::OnceLock, time::{Duration, Instant}};

type Window = Harness<'static, App>;

/// Our own folders, so that nothing of the user's is touched.
fn home() -> &'static PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("genga-assistant-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // SAFETY: every test calls this first, before it starts a thread
        unsafe {
            std::env::set_var("XDG_DATA_HOME", d.join("share"));
            std::env::set_var("XDG_CACHE_HOME", d.join("cache"));
            std::env::set_var("GENGA_RECIPES", d.join("recipes"));
            std::env::set_var("GENGA_CLAUDE", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake-claude.py"));
            std::env::set_var("FAKE_CLAUDE_LOG", d.join("log"));
        }
        d
    })
}
/// One window at a time: they share the door for agents.
fn window(w: f32, h: f32, s: Session, panels: &[EditorKind]) -> (Window, std::sync::MutexGuard<'static, ()>) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    home();
    genga_gui::prepare_display();
    let panels = panels.to_vec();
    let mut h = Harness::builder().with_size([w, h]).with_accessibility_check(true).with_step_dt(1.0 / 60.0).wgpu().build_eframe(|cc| {
        let mut a = App::new(s);
        a.attach(cc);
        a.layout.go("Agent");
        if panels.len() == 1 {
            a.layout.root = layout::Node::Area(layout::Area::new(panels[0]));
        }
        a
    });
    h.run_steps(4);
    (h, one)
}
fn shot(h: &mut Window, name: &str) {
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().expect("draw").save(format!("{d}/{name}.png")).unwrap();
    }
}
/// Draw until it is so.
fn until(h: &mut Window, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(h.state()) {
        assert!(t.elapsed() < Duration::from_secs(120), "never: {what}");
        std::thread::sleep(Duration::from_millis(15));
        h.step();
    }
    h.run_steps(3);
}
fn click(h: &mut Window, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}
fn has_python() -> bool {
    std::process::Command::new("python3").arg("-V").output().is_ok_and(|o| o.status.success())
}
fn said(a: &App) -> String {
    a.assistant.items.iter().filter_map(|i| if let Item::Says(t) = i { Some(&**t) } else { None }).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_request_is_one_undo_step() {
    if !has_python() {
        return;
    }
    let (mut h, _one) = window(1400.0, 860.0, Session::new(), &[]);
    shot(&mut h, "assistant-hello");
    // type and send
    h.get_by_label("Message to the assistant").click();
    h.run_steps(2);
    h.event(egui::Event::Text("A desk with a lamp and a mug".into()));
    h.run_steps(2);
    let depth = h.state().session.undo_depth();
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(h.state().assistant.running());
    until(&mut h, "tools at work", |a| a.assistant.items.iter().any(|i| matches!(i, Item::Tool(t) if t.took.is_some())));
    shot(&mut h, "assistant-working");
    until(&mut h, "the end", |a| !a.assistant.running());
    let a = h.state();
    assert!(a.session.doc.objects.contains_key("Desk"), "{:?}\n{}\n{:?}", a.session.doc.objects.keys(), said(a), a.assistant.items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(&t.text) } else { None }).collect::<Vec<_>>());
    assert_eq!(a.session.undo_depth(), depth + 1, "{:?}", a.session.history());
    assert!(a.session.history().0.last().unwrap().contains("A desk with a lamp"));
    assert!(said(a).contains("The desk is ready"));
    // every piece of text once, although it arrives twice
    assert_eq!(said(a).matches("I'll set a desk").count(), 1);
    let tools: Vec<_> = a.assistant.items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).collect();
    assert_eq!(tools.len(), 4);
    assert_eq!(tools[0].what, "object.delete, recipe.run");
    assert!(tools[1].failed && !tools[2].failed);
    assert_eq!(tools[3].pictures.len(), 1, "{}", tools[3].text);
    assert!((a.assistant.cost - 0.0425).abs() < 1e-9);
    // the steps know who did them and why
    let steps = &a.session.doc.history.steps;
    assert!(steps.iter().filter(|s| s.op.starts_with("recipe.run")).all(|s| s.who == "Assistant" && s.group == "A desk with a lamp and a mug"), "{steps:?}");
    // what was sent along
    let log = std::fs::read_to_string(home().join("log")).unwrap();
    let sent: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert!(sent["text"].as_str().unwrap().contains("Selected: \"Cube\" (mesh, 2.00 x 2.00 x 2.00 m"), "{sent}");
    assert!(sent["picture"].as_u64().unwrap() > 2000, "{sent}");
    until(&mut h, "before and after", |a| a.assistant.items.iter().any(|i| matches!(i, Item::Done(o) if o.has_pictures())));
    shot(&mut h, "assistant-done");
    // back, forth, and back after other work
    click(&mut h, "Undo");
    assert!(h.state().session.doc.objects.contains_key("Cube") && !h.state().session.doc.objects.contains_key("Desk"));
    click(&mut h, "Bring Back");
    assert!(h.state().session.doc.objects.contains_key("Desk"));
    h.state_mut().run("object.add", json!({ "type": "cone" }));
    click(&mut h, "Undo");
    let a = h.state_mut();
    assert!(!a.session.doc.objects.contains_key("Desk") && !a.session.doc.objects.contains_key("Cone"));
    a.undo();
    assert!(a.session.doc.objects.contains_key("Desk") && a.session.doc.objects.contains_key("Cone"));
    // the same conversation goes on
    h.state_mut().ask("talk to me", false, false);
    until(&mut h, "an answer", |a| !a.assistant.running());
    let log = std::fs::read_to_string(home().join("log")).unwrap();
    assert!(log.lines().last().unwrap().contains("--resume"));
    assert!(!matches!(h.state().assistant.items.last(), Some(Item::Done(_))), "nothing was changed");
    shot(&mut h, "assistant-talk");
}

#[test]
fn stopping_and_failing() {
    if !has_python() {
        return;
    }
    let (mut h, _one) = window(1400.0, 860.0, Session::new(), &[]);
    h.state_mut().ask("something slow", true, false);
    until(&mut h, "the first change", |a| a.session.doc.objects.contains_key("First"));
    until(&mut h, "its answer", |a| a.assistant.items.iter().any(|i| matches!(i, Item::Tool(t) if t.took.is_some())));
    let t = Instant::now();
    click(&mut h, "Stop");
    until(&mut h, "the end", |a| !a.assistant.running());
    assert!(t.elapsed() < Duration::from_secs(10));
    // what was done stays, as one step that can go
    assert!(h.state().session.doc.objects.contains_key("First"));
    assert!(h.state().assistant.items.iter().any(|i| matches!(i, Item::Done(o) if o.verdict == Verdict::Open)));
    click(&mut h, "Undo");
    assert!(!h.state().session.doc.objects.contains_key("First"));
    h.get_by_label("New Conversation").click();
    h.run_steps(3);
    assert!(h.state().assistant.items.is_empty());

    let trouble = |a: &App| a.assistant.items.iter().filter_map(|i| if let Item::Trouble { text, help } = i { Some(format!("{text} | {help}")) } else { None }).collect::<Vec<_>>();
    for (ask, wanted) in [("login please", "type /login"), ("old program", "claude update")] {
        h.state_mut().ask(ask, false, false);
        until(&mut h, "the end", |a| !a.assistant.running());
        let t = trouble(h.state());
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].contains(wanted), "{t:?}");
        shot(&mut h, &format!("assistant-{}", ask.split(' ').next().unwrap()));
        h.state_mut().assistant.clear();
    }
    // no program at all
    h.state_mut().assistant.program = Some("/nowhere/claude".into());
    h.state_mut().ask("anything", false, false);
    until(&mut h, "the end", |a| !a.assistant.running());
    assert!(trouble(h.state())[0].contains("cannot be started"));
    h.state_mut().assistant.clear();
    (h.state_mut().assistant.program, h.state_mut().assistant.looked) = (None, Some(None));
    h.state_mut().ask("anything", false, false);
    h.run_steps(3);
    assert!(trouble(h.state())[0].contains("Install it"), "{:?}", trouble(h.state()));
    shot(&mut h, "assistant-missing");
}

#[test]
fn steps_versions_and_assets() {
    let mut s = Session::new();
    let call = |s: &mut Session, op: &str, p: Value| s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}"));
    call(&mut s, "object.delete", json!({ "objects": "Cube" }));
    call(&mut s, "object.add", json!({ "type": "cylinder", "name": "Post", "size": [0.2, 0.2, 2], "location": [0, 0, 1], "color": "#8a5a34" }));
    call(&mut s, "object.add", json!({ "type": "sphere", "name": "Knob", "size": 0.4, "location": [0, 0, 2.1], "color": "tomato" }));
    s.group = "a row of posts".into();
    s.who = "Claude Code".into();
    call(&mut s, "object.join", json!({ "objects": ["Post", "Knob"], "name": "Post" }));
    call(&mut s, "object.transform", json!({ "objects": "Post", "move": [1, 0, 0] }));
    s.group.clear();
    let (mut h, _one) = window(420.0, 760.0, s, &[EditorKind::History]);
    shot(&mut h, "history-steps");
    // change a number of an old step: what came after follows
    click(&mut h, "Step 2: Add Object");
    shot(&mut h, "history-step");
    let n = h.state().session.doc.history.steps.len();
    let depth = h.state().session.undo_depth();
    let at = h.get_by_label("Size Z").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    for i in 1..=8 {
        h.hover_at(at + egui::vec2(i as f32 * 8.0, 0.0));
        h.step();
    }
    h.drop_at(at + egui::vec2(64.0, 0.0));
    h.run_steps(4);
    let a = h.state_mut();
    let z = a.session.doc.history.steps[1].params["size"][2].as_f64().unwrap();
    assert!(z > 2.05, "{z}");
    let b = a.session.bounds("Post").unwrap().size();
    assert!((b.z as f64 - (z / 2.0 + 1.3).max(z)).abs() < 0.35, "{b:?} {z}");
    assert_eq!(a.session.undo_depth(), depth + 1, "a drag is one undo step");
    assert_eq!(a.session.doc.history.steps.len(), n);
    a.undo();
    assert_eq!(a.session.doc.history.steps[1].params["size"][2], 2);
    h.run_steps(3);
    click(&mut h, "Leave It Out");
    assert!(h.state().session.doc.history.steps[1].off);
    shot(&mut h, "history-off");
    h.state_mut().undo();
    h.run_steps(2);

    // an asset from two steps
    click(&mut h, "Step 3: Add Object");
    h.get_by_label("Step 2: Add Object").click_modifiers(egui::Modifiers::SHIFT);
    h.run_steps(3);
    click(&mut h, "Make an Asset from This…");
    click(&mut h, "1.size[2]");
    h.get_by_label("Asset Name").click();
    h.run_steps(2);
    h.event(egui::Event::Text("Knob Post".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    shot(&mut h, "history-new-asset");
    click(&mut h, "Save to the Library");
    assert!(home().join("recipes/knob-post.json").exists(), "{:?}", h.state().messages.back().map(|m| m.text.clone()));

    // the library
    h.run_steps(3);
    h.get_by_label("Search the assets").click();
    h.run_steps(2);
    h.event(egui::Event::Text("knob".into()));
    h.run_steps(3);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    click(&mut h, "Add to Scene");
    assert!(h.state().session.doc.objects.contains_key("Knob Post"), "{:?}", h.state().session.doc.objects.keys());
    h.get_by_label("Clear").click();
    h.run_steps(3);
    shot(&mut h, "history-library");
    // its input, dragged
    let at = h.get_by_label("Size Z").rect().center();
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    for i in 1..=6 {
        h.hover_at(at + egui::vec2(i as f32 * 6.0, 0.0));
        h.step();
    }
    h.drop_at(at + egui::vec2(36.0, 0.0));
    h.run_steps(4);
    let v = genga_ops::domains::recipe::made_with(&h.state().session.doc, "Knob Post").unwrap().2["size_z"].as_f64().unwrap();
    assert!(v > 2.1, "{v}");

    // versions
    h.get_by_role_and_label(Role::Button, "Versions").click();
    h.run_steps(3);
    click(&mut h, "Save This Version");
    until(&mut h, "a version", |a| a.session.doc.history.versions.len() == 1);
    h.state_mut().run("object.delete", json!({ "objects": "Knob Post" }));
    h.state_mut().run("object.transform", json!({ "objects": "Post", "scale": 1.5 }));
    h.run_steps(2);
    click(&mut h, "Version 1");
    shot(&mut h, "history-versions");
    click(&mut h, "Compare with Now");
    until(&mut h, "pictures", |a| a.past.compared());
    shot(&mut h, "history-compare");
    click(&mut h, "Close the Comparison");
    click(&mut h, "Open");
    until(&mut h, "the old state", |a| a.session.doc.objects.contains_key("Knob Post"));
    assert_eq!(h.state().session.doc.history.versions.len(), 2, "what was open is kept");
}

#[test]
fn variants_are_chosen_by_eye() {
    let mut s = Session::new();
    s.call("object.delete", json!({ "objects": "Cube" })).unwrap();
    s.call("recipe.run", json!({ "name": "Table" })).unwrap();
    let (mut h, _one) = window(460.0, 760.0, s, &[EditorKind::History]);
    h.get_by_role_and_label(Role::Button, "Library").click();
    h.run_steps(3);
    shot(&mut h, "library-table");
    click(&mut h, "Variants");
    until(&mut h, "variants", |a| a.past.has_variants());
    shot(&mut h, "variants");
    click(&mut h, "Variant 2");
    h.run_steps(30);
    click(&mut h, "Variant 5");
    h.run_steps(30);
    click(&mut h, "Mix These Two");
    until(&mut h, "children", |a| a.past.busy().is_none());
    shot(&mut h, "variants-bred");
    let before = genga_ops::domains::recipe::made_with(&h.state().session.doc, "Table").unwrap().2;
    click(&mut h, "Variant 6");
    click(&mut h, "Take It");
    let after = genga_ops::domains::recipe::made_with(&h.state().session.doc, "Table").unwrap().2;
    assert_ne!(before, after);
    assert!(!h.state().past.has_variants());
}
