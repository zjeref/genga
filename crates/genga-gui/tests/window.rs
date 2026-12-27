//! The window without a window: draws off-screen, clicks and types.
//! `GENGA_SHOTS=<folder>` keeps the pictures. Run with `GALLIUM_DRIVER=llvmpipe`.

use egui_kittest::{Harness, kittest::Queryable};
use genga_gui::{App, *};
use genga_ops::Session;

type Window = Harness<'static, App>;

fn window(w: f32, h: f32) -> Window {
    with(w, h, 1.0, Session::new())
}
fn with(w: f32, h: f32, scale: f32, s: Session) -> Window {
    genga_gui::prepare_display();
    let mut h = Harness::builder().with_size([w, h]).with_pixels_per_point(scale).with_accessibility_check(true).with_step_dt(1.0 / 60.0).wgpu().build_eframe(|cc| {
        let mut a = App::new(s);
        a.attach(cc);
        // the asset page comes first; tests/assets.rs looks at it
        a.layout.go("Layout");
        a
    });
    h.run_steps(4);
    h
}
/// A small scene with something of most kinds in it.
fn busy() -> Session {
    let mut s = Session::new();
    call(&mut s, "object.add", json!({ "type": "ico_sphere", "name": "Ball", "location": [2, 0, 1], "color": "tomato" }));
    call(&mut s, "object.add", json!({ "type": "torus", "name": "Ring", "location": [-2, 0, 1], "color": "teal" }));
    call(&mut s, "collection.add", json!({ "name": "Props", "objects": ["Ball", "Ring"] }));
    call(&mut s, "object.select", json!({ "objects": "Ball" }));
    s
}
fn shot(h: &mut Window, name: &str) {
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().expect("draw").save(format!("{d}/{name}.png")).unwrap();
    }
}

#[test]
fn opens_and_selects() {
    let mut h = window(1280.0, 720.0);
    h.get_by_label("Camera").click();
    h.run_steps(2);
    assert_eq!(h.state().session.doc.selection.active.as_deref(), Some("Camera"));
    shot(&mut h, "start");
}

/// The part of the window one editor covers.
fn crop(h: &mut Window, kind: EditorKind) -> Option<image::RgbaImage> {
    std::env::var("GENGA_SHOTS").ok()?;
    let r = h.state().layout.areas().into_iter().find(|a| a.kind == kind)?.rect;
    let p = h.render().expect("draw");
    Some(image::imageops::crop_imm(&p, r.left() as u32, r.top() as u32, r.width() as u32, r.height() as u32).to_image())
}
/// Several pictures side by side.
fn sheet(name: &str, p: Vec<image::RgbaImage>) {
    let Ok(d) = std::env::var("GENGA_SHOTS") else { return };
    let (w, h) = (p.iter().map(|p| p.width() + 6).sum::<u32>(), p.iter().map(|p| p.height()).max().unwrap_or(1));
    let mut all = image::RgbaImage::from_pixel(w.max(1), h, image::Rgba([255, 0, 255, 255]));
    let mut x = 0;
    for p in &p {
        image::imageops::replace(&mut all, p, x as i64, 0);
        x += p.width() + 6;
    }
    all.save(format!("{d}/{name}.png")).unwrap();
}
fn call(s: &mut Session, op: &str, p: Value) -> Value {
    s.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result
}

/// Move the mouse in steps with the button down, as a hand does.
fn drag(h: &mut Window, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    for i in 1..=6 {
        h.hover_at(from + (to - from) * (i as f32 / 6.0));
        h.step();
    }
    h.drop_at(to);
    h.run_steps(2);
}
fn button(h: &Window, pos: egui::Pos2, button: egui::PointerButton, pressed: bool) {
    h.event(egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() });
}
fn double_click(h: &mut Window, at: egui::Pos2) {
    // the last click must be over for long enough
    h.run_steps(25);
    h.hover_at(at);
    for down in [true, false, true, false] {
        button(h, at, egui::PointerButton::Primary, down);
    }
    h.run_steps(3);
}
fn right_click(h: &mut Window, at: egui::Pos2) {
    h.hover_at(at);
    button(h, at, egui::PointerButton::Secondary, true);
    button(h, at, egui::PointerButton::Secondary, false);
    h.run_steps(3);
}
/// Click a tab: of a workspace, or of the properties.
fn workspace(h: &mut Window, name: &str) {
    if genga_gui::layout::TUCKED_AWAY.contains(&name) {
        h.get_by_label("More Workspaces").click();
        h.run_steps(3);
        // the properties have a panel "Film" too
        h.get_by_role_and_label(egui::accesskit::Role::MenuItem, name).click();
        h.run_steps(4);
        return;
    }
    h.get_by_role_and_label(egui::accesskit::Role::Tab, name).click();
    h.run_steps(4);
}
fn middle(h: &Window, label: &str) -> egui::Pos2 {
    h.get_by_label(label).rect().center()
}

#[test]
fn outliner_tree() {
    let mut s = Session::new();
    call(&mut s, "object.add", json!({ "type": "ico_sphere", "name": "Ball" }));
    call(&mut s, "object.add", json!({ "type": "EMPTY", "name": "Handle" }));
    call(&mut s, "collection.add", json!({ "name": "Props", "objects": ["Ball"] }));
    call(&mut s, "collection.add", json!({ "name": "Small", "parent": "Props" }));
    let mut h = window(1280.0, 720.0);
    h.state_mut().session = s;
    h.run_steps(3);
    // range, toggle
    h.get_by_label("Camera").click();
    h.run_steps(2);
    h.get_by_label("Light").click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(2);
    let sel = |h: &Window| h.state().session.doc.selection.objects.iter().cloned().collect::<Vec<_>>();
    assert_eq!(sel(&h), ["Camera", "Light"]);
    // hide one with its eye
    h.get_by_label("Light: Show in Viewports").click();
    h.run_steps(2);
    assert!(h.state().session.doc.objects["Light"].hide_viewport);
    // rename in place
    let at = h.get_by_role_and_label(egui::accesskit::Role::TreeItem, "Ball").rect().center();
    double_click(&mut h, at);
    h.get_by_label("Name").type_text("Globe");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().session.doc.objects.contains_key("Globe"), "{:?}", h.state().session.doc.objects.keys());
    // parent by dragging
    let (a, b) = (middle(&h, "Globe"), middle(&h, "Handle"));
    drag(&mut h, a, b);
    assert_eq!(h.state().session.doc.objects["Globe"].parent.as_deref(), Some("Handle"));
    // into another collection
    let (a, b) = (middle(&h, "Handle"), middle(&h, "Small"));
    drag(&mut h, a, b);
    assert!(h.state().session.doc.collections["Small"].objects.contains(&"Handle".to_string()));
    h.get_by_label("Open Cube").click();
    h.run_steps(3);
    let mut p: Vec<_> = crop(&mut h, EditorKind::Outliner).into_iter().collect();
    h.get_by_label("Filter").click();
    h.run_steps(3);
    shot(&mut h, "outliner-filter");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.get_by_label("All Data").click();
    h.run_steps(2);
    h.get_by_label("Open Materials (1)").click();
    h.run_steps(2);
    p.extend(crop(&mut h, EditorKind::Outliner));
    sheet("outliner", p);
    // one undo step for each of them
    h.state_mut().undo();
    assert!(!h.state().session.doc.collections["Small"].objects.contains(&"Handle".to_string()));
}

#[test]
fn timeline_keys() {
    let mut s = Session::new();
    let mut a = genga_core::Action::default();
    for (f, x) in [(1.0, 0.0), (20.0, 2.0), (60.0, 5.0)] {
        a.key("location", f, &[x, 0.0, 0.0], genga_core::Interpolation::Bezier);
    }
    s.doc.actions.insert("Slide".into(), std::sync::Arc::new(a));
    s.doc.object_mut("Cube").unwrap().animation.action = Some("Slide".into());
    s.doc.scene_mut().markers.push(genga_core::Marker { name: "Close-up".into(), frame: 100.0, camera: Some("Camera".into()) });
    s.doc.scene_mut().markers.push(genga_core::Marker { name: "Beat".into(), frame: 40.0, camera: None });
    let mut h = with(1280.0, 720.0, 1.0, s);
    workspace(&mut h, "Animation");
    let r = h.get_by_label("Timeline").rect();
    let x = |f: f32| r.left() + (f - (1.0 - 7.47)) / (249.0 + 2.0 * 7.47) * r.width();
    let keys = |h: &Window| h.state().key_frames();
    assert_eq!(keys(&h), [1.0, 20.0, 60.0]);
    // scrub on the ruler
    drag(&mut h, egui::pos2(x(5.0), r.top() + 10.0), egui::pos2(x(80.0), r.top() + 10.0));
    assert_eq!(h.state().session.doc.scene.frame_current, 80.0);
    // drag a key: three curves, one undo step
    let y = h.get_by_label("Marker Beat").rect().top() - (h.get_by_label("Marker Beat").rect().top() - r.top() - 22.0) / 2.0;
    drag(&mut h, egui::pos2(x(20.0), y), egui::pos2(x(30.0), y));
    assert_eq!(keys(&h), [1.0, 30.0, 60.0]);
    // box, then delete
    drag(&mut h, egui::pos2(x(50.0), y - 14.0), egui::pos2(x(70.0), y + 8.0));
    h.hover_at(egui::pos2(x(50.0), y));
    h.run_steps(2);
    sheet("timeline", crop(&mut h, EditorKind::Timeline).into_iter().collect());
    h.key_press(egui::Key::X);
    h.run_steps(3);
    assert_eq!(keys(&h), [1.0, 30.0]);
    let (a, b) = (middle(&h, "Marker Beat"), egui::pos2(x(120.0), middle(&h, "Marker Beat").y));
    drag(&mut h, a, b);
    assert!((h.state().session.doc.scene.markers[1].frame - 120.0).abs() < 6.0);
    h.state_mut().undo();
    h.state_mut().undo();
    h.state_mut().undo();
    assert_eq!(keys(&h), [1.0, 20.0, 60.0]);
    h.get_by_label("Play").click();
    h.run_steps(8);
    assert!(h.state().playing.is_some());
    h.get_by_label("Pause").click();
    h.run_steps(2);
    assert!(h.state().playing.is_none());
}

/// Menus, dialogs and typing, as a user goes through them.
#[test]
fn a_working_day() {
    let dir = std::env::temp_dir().join(format!("genga-window-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = window(1280.0, 720.0);
    let key = |h: &mut Window, m: egui::Modifiers, k: egui::Key| {
        h.key_press_modifiers(m, k);
        h.run_steps(4);
    };
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    for m in ["File", "Edit", "Render", "Window", "Help"] {
        h.get_by_role_and_label(egui::accesskit::Role::Button, m).click();
        h.run_steps(4);
        shot(&mut h, &format!("menu-{}", m.to_lowercase()));
        key(&mut h, none, egui::Key::Escape);
    }
    // F3: type, Enter
    key(&mut h, none, egui::Key::F3);
    h.event(egui::Event::Text("add torus".into()));
    h.run_steps(4);
    shot(&mut h, "search");
    key(&mut h, none, egui::Key::Enter);
    assert!(h.state().session.doc.objects.contains_key("Torus"), "{:?}", h.state().session.doc.objects.keys());
    // F2 renames
    h.hover_at(egui::pos2(400.0, 300.0));
    key(&mut h, none, egui::Key::F2);
    shot(&mut h, "rename");
    h.event(egui::Event::Text("Halo".into()));
    h.run_steps(2);
    key(&mut h, none, egui::Key::Enter);
    assert!(h.state().session.doc.objects.contains_key("Halo"), "{:?}", h.state().session.doc.objects.keys());
    // type a number with a unit into a field
    let at = middle(&h, "Location X");
    double_click(&mut h, at);
    h.event(egui::Event::Text("250cm".into()));
    h.run_steps(2);
    key(&mut h, none, egui::Key::Enter);
    let x = h.state().session.doc.objects["Halo"].location.x;
    assert!((x - 2.5).abs() < 1e-5, "{x}");
    key(&mut h, ctrl, egui::Key::Z);
    assert_eq!(h.state().session.doc.objects["Halo"].location.x, 0.0);
    key(&mut h, ctrl | egui::Modifiers::SHIFT, egui::Key::Z);
    assert!((h.state().session.doc.objects["Halo"].location.x - 2.5).abs() < 1e-5);
    // drag another field
    let (a, b) = (middle(&h, "Location Z"), middle(&h, "Location Z") + egui::vec2(60.0, 0.0));
    drag(&mut h, a, b);
    let z = h.state().session.doc.objects["Halo"].location.z;
    assert!(z > 0.01, "{z}");
    // save, change, new file asks
    let file = dir.join("day.genga");
    h.state_mut().save_as(&file);
    h.run_steps(20);
    assert!(file.exists());
    assert!(!h.state().session.is_dirty());
    h.state_mut().run("object.add", json!({ "type": "cube" }));
    key(&mut h, ctrl, egui::Key::N);
    shot(&mut h, "new-file");
    h.state_mut().dialog = None;
    h.state_mut().quit();
    h.run_steps(4);
    shot(&mut h, "unsaved");
    key(&mut h, none, egui::Key::Escape);
    h.state_mut().open_file(file.clone());
    h.run_steps(4);
    shot(&mut h, "open-unsaved");
    h.state_mut().dialog = None;
    // the other dialogs
    for (id, name) in [("file.open", "dialog-open"), ("app.preferences", "dialog-preferences"), ("help.shortcuts", "dialog-shortcuts"), ("help.agent", "dialog-agent"), ("help.about", "dialog-about"), ("file.export", "dialog-export")] {
        h.state_mut().command(id);
        h.run_steps(8);
        assert!(h.state().dialog.is_some(), "{id}");
        shot(&mut h, name);
        h.state_mut().dialog = None;
        h.run_steps(2);
    }
    // a form for any operator
    h.state_mut().open_form("object.duplicate", json!({}));
    h.run_steps(4);
    shot(&mut h, "form");
    key(&mut h, none, egui::Key::Escape);
    h.state_mut().run("object.duplicate", json!({ "count": 3 }));
    key(&mut h, none, egui::Key::F9);
    h.run_steps(6);
    shot(&mut h, "adjust");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Everything that opens over the window.
#[test]
fn popups() {
    let mut h = with(1280.0, 720.0, 1.0, busy());
    let base = json!({ "objects": "Ball" });
    h.state_mut().run("object.select", base);
    h.run_steps(3);
    let all = |h: &mut Window, n: &str| {
        h.run_steps(5);
        assert!(["tooltip", "errors"].contains(&n) || egui::Popup::is_any_open(&h.ctx), "{n} did not open");
        shot(h, &format!("pop-{n}"));
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
    };
    // tooltip
    let at = middle(&h, "Location Y");
    h.hover_at(at);
    h.run_steps(60);
    all(&mut h, "tooltip");
    right_click(&mut h, at);
    all(&mut h, "property-menu");
    h.get_by_label("Mode").click();
    all(&mut h, "choice");
    h.get_by_label("Parent").click();
    all(&mut h, "object-list");
    workspace(&mut h, "Modifiers");
    h.get_by_label("Add Modifier").click();
    all(&mut h, "modifiers");
    workspace(&mut h, "Material");
    h.get_by_label("Base Color").click();
    all(&mut h, "color");
    let at = h.get_by_role_and_label(egui::accesskit::Role::TreeItem, "Ball").rect().center();
    right_click(&mut h, at);
    all(&mut h, "outliner-menu");
    let r = h.state().layout.areas()[0].rect;
    h.hover_at(r.left_top() + egui::vec2(18.0, 14.0));
    h.drag_at(r.left_top() + egui::vec2(18.0, 14.0));
    h.step();
    h.drop_at(r.left_top() + egui::vec2(18.0, 14.0));
    all(&mut h, "editors");
    h.state_mut().run("object.add", json!({ "type": "teapot" }));
    h.state_mut().run("camera.active", json!({ "object": "Nobody" }));
    all(&mut h, "errors");
}

/// Tab to the next number, copy and paste over a field, keys, reset, drag and drop in the outliner.
#[test]
fn by_hand() {
    let mut h = with(1280.0, 720.0, 1.0, busy());
    let ball = |h: &Window| h.state().session.doc.objects["Ball"].clone();
    let (ctrl, none) = (egui::Modifiers::COMMAND, egui::Modifiers::NONE);
    let at = middle(&h, "Location X");
    double_click(&mut h, at);
    for (t, k) in [("1", egui::Key::Tab), ("2*3", egui::Key::Tab), ("-4", egui::Key::Enter)] {
        h.event(egui::Event::Text(t.into()));
        h.run_steps(2);
        h.key_press_modifiers(none, k);
        h.run_steps(3);
    }
    assert_eq!(ball(&h).location.to_array(), [1.0, 6.0, -4.0]);
    // over a field: Ctrl+C, Ctrl+V, I, Backspace
    let over = |h: &mut Window, label: &str| {
        let p = middle(h, label);
        h.hover_at(p);
        h.run_steps(2);
    };
    over(&mut h, "Location Y");
    h.event(egui::Event::Copy);
    h.run_steps(2);
    over(&mut h, "Scale X");
    h.event(egui::Event::Paste("6".into()));
    h.run_steps(3);
    assert_eq!(ball(&h).scale.x, 6.0);
    h.key_press_modifiers(none, egui::Key::I);
    h.run_steps(3);
    let keyed = h.state().session.doc.actions.values().flat_map(|a| a.fcurves.iter().map(|c| c.data_path.clone())).collect::<Vec<_>>();
    assert_eq!(keyed, ["scale", "scale", "scale"]);
    over(&mut h, "Location Y");
    h.key_press_modifiers(ctrl, egui::Key::Backspace);
    h.run_steps(3);
    assert_eq!(ball(&h).location.to_array(), [1.0, 0.0, -4.0]);
    // Escape takes typing back
    let at = middle(&h, "Location X");
    double_click(&mut h, at);
    h.event(egui::Event::Text("99".into()));
    h.run_steps(2);
    h.key_press_modifiers(none, egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(ball(&h).location.x, 1.0);
    // Ctrl drags in steps
    let row = |h: &Window, n: &str| h.get_by_role_and_label(egui::accesskit::Role::TreeItem, n).rect().center();
    // drop an object on a collection, and on another object
    let (a, b) = (row(&h, "Cube"), row(&h, "Props"));
    drag(&mut h, a, b);
    h.run_steps(3);
    assert!(h.state().session.doc.collections["Props"].objects.iter().any(|o| o == "Cube"));
    let (a, b) = (row(&h, "Ring"), row(&h, "Ball"));
    drag(&mut h, a, b);
    h.run_steps(3);
    assert_eq!(h.state().session.doc.objects["Ring"].parent.as_deref(), Some("Ball"));
    h.key_press_modifiers(ctrl, egui::Key::Z);
    h.run_steps(3);
    assert_eq!(h.state().session.doc.objects["Ring"].parent, None);
    // a modifier from the menu, twice; then the order changed by its grip
    h.state_mut().run("object.select", json!({ "objects": "Ball" }));
    workspace(&mut h, "Modifiers");
    for m in ["Bevel", "Array"] {
        // the history lists a step of that name, too
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Add Modifier").click();
        h.run_steps(5);
        h.get_by_role_and_label(egui::accesskit::Role::MenuItem, m).click();
        h.run_steps(5);
    }
    let names = |h: &Window| ball(h).modifiers.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&h), ["Bevel", "Array"]);
    shot(&mut h, "modifiers");
}

/// The window sleeps when nothing happens.
#[test]
fn idle() {
    let mut h = with(1280.0, 720.0, 1.0, busy());
    for w in genga_gui::layout::WORKSPACES {
        workspace(&mut h, w);
        // the message boxes fade, tooltips wait: then it must be quiet
        h.run_steps(30);
        let n = h.try_run().unwrap_or_else(|e| panic!("{w} repaints all the time: {e}"));
        assert!(n < 4, "{w}: {n} frames");
    }
}

/// What an agent did, as cards with its pictures; jobs in the status bar.
#[test]
fn agent_page() {
    let mut h = with(1280.0, 720.0, 1.0, busy());
    workspace(&mut h, "Agent");
    let mut png = std::io::Cursor::new(vec![]);
    let img = image::RgbImage::from_fn(480, 270, |x, y| image::Rgb([(x / 2) as u8, (y / 2) as u8 + 60, 140]));
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let card = |id, tool: &str, what: &str, took, text: &str, failed, images| genga_gui::agent::Shown { id, client: "Claude".into(), tool: tool.into(), what: what.into(), params: json!({ "ops": what }), since: std::time::Instant::now(), took, text: text.into(), failed, images, textures: vec![] };
    let calls = &mut h.state_mut().agent.calls;
    calls.push_back(card(1, "genga_run", "object.add, material.add and 3 more", Some(0.042), "5 operations done", false, vec![]));
    calls.push_back(card(2, "genga_look", "camera", Some(1.31), "480 x 270, frame 1", false, vec![png.into_inner()]));
    calls.push_back(card(3, "genga_run", "modifier.add", Some(0.003), "object \"Bal\" not found; did you mean \"Ball\"?", true, vec![]));
    calls.push_back(card(4, "genga_render", "cycles, 256 samples", None, "", false, vec![]));
    h.run_steps(5);
    shot(&mut h, "agent-cards");
}

/// Split, join, swap and dock with the mouse.
#[test]
fn areas_with_the_mouse() {
    let mut h = window(1280.0, 720.0);
    let kinds = |h: &Window| h.state().layout.areas().iter().map(|a| a.kind).collect::<Vec<_>>();
    let rect = |h: &Window, i: usize| h.state().layout.areas()[i].rect;
    let before = kinds(&h);
    // the border between the 3D view and the timeline
    let v = rect(&h, 0);
    let y = v.bottom() + 1.0;
    drag(&mut h, egui::pos2(300.0, y), egui::pos2(300.0, y - 150.0));
    assert!(rect(&h, 0).height() < v.height() - 120.0, "{:?} {:?}", v, rect(&h, 0));
    // from a corner into the area: split
    let c = rect(&h, 0).left_bottom() + egui::vec2(4.0, -4.0);
    h.hover_at(c);
    h.step();
    h.drag_at(c);
    for i in 1..8 {
        h.hover_at(c + egui::vec2(i as f32 * 40.0, -5.0));
        h.step();
    }
    shot(&mut h, "corner-split");
    h.drop_at(c + egui::vec2(280.0, -5.0));
    h.run_steps(3);
    assert_eq!(kinds(&h).len(), before.len() + 1, "{:?}", kinds(&h));
    // right click on a border: menu
    let b = rect(&h, 0);
    right_click(&mut h, egui::pos2(b.right() + 1.0, b.center().y));
    shot(&mut h, "border-menu");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    // Ctrl+Space over the outliner
    let i = kinds(&h).iter().position(|k| *k == EditorKind::Outliner).unwrap();
    let at = rect(&h, i).center();
    h.hover_at(at);
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Space);
    h.run_steps(3);
    assert!(h.state().layout.is_maximized());
    shot(&mut h, "maximized");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Space);
    h.run_steps(3);
    assert!(!h.state().layout.is_maximized());
}

/// All workspaces at the usual window sizes: nothing crashes, every widget has a name (the harness
/// checks that), and the pictures can be looked at.
#[test]
fn all_workspaces() {
    let mut h = window(1280.0, 720.0);
    for w in genga_gui::layout::WORKSPACES {
        workspace(&mut h, w);
        h.run_steps(3);
        shot(&mut h, &format!("ws-{}", w.to_lowercase()));
    }
    // every kind of editor in one area
    workspace(&mut h, "Layout");
    let id = h.state().layout.areas()[0].id;
    let mut id = id;
    for k in EditorKind::ALL {
        h.state_mut().layout.set_kind(id, *k);
        id = h.state().layout.areas()[0].id;
        h.run_steps(3);
    }
}

/// Other window sizes: a full HD screen, a large one, and 150 % on a laptop.
#[test]
fn sizes() {
    for (w, h, scale, name) in [(1920.0, 1080.0, 1.0, "1920"), (2560.0, 1440.0, 1.0, "2560"), (1280.0, 720.0, 1.5, "150")] {
        let mut h = with(w, h, scale, busy());
        for ws in if name == "150" { &["Layout", "Animation", "Rendering"][..] } else { &["Layout", "Scripting", "Agent"][..] } {
            workspace(&mut h, ws);
            h.run_steps(3);
            shot(&mut h, &format!("size-{name}-{}", ws.to_lowercase()));
        }
    }
    // tiny: nothing may panic
    let mut h = with(420.0, 260.0, 1.0, busy());
    for w in genga_gui::layout::WORKSPACES {
        h.state_mut().layout.go(w);
        h.run_steps(3);
    }
}

/// Milliseconds this thread has worked (the wall clock also counts other programs).
fn cpu() -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse::<f64>().ok()).unwrap_or(0.0) / 1e6
}

/// 10,000 objects: a value dragged, the list scrolled, and nothing to do when idle.
#[test]
fn speed() {
    let mut s = Session::new();
    call(&mut s, "object.add", json!({ "type": "cube", "name": "Box", "size": 0.2 }));
    call(&mut s, "object.duplicate", json!({ "objects": "Box", "count": 9999, "linked": true, "offset": [0.3, 0, 0] }));
    let mut h = with(1920.0, 1080.0, 1.0, s);
    h.state_mut().run("object.select", json!({ "objects": "Box" }));
    h.run_steps(5);
    let frames = |h: &mut Window, n: usize, mut f: Box<dyn FnMut(&mut Window, usize)>| {
        let mut t: Vec<f64> = (0..n)
            .map(|i| {
                f(h, i);
                let t = cpu();
                h.step();
                cpu() - t
            })
            .collect();
        t.sort_by(f64::total_cmp);
        (t[n / 2], t[n - 1])
    };
    let at = middle(&h, "Location X");
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    let drag = frames(&mut h, 60, Box::new(move |h, i| h.hover_at(at + egui::vec2(i as f32 * 2.0, 0.0))));
    h.drop_at(at + egui::vec2(120.0, 0.0));
    h.run_steps(3);
    assert!(h.state().session.doc.objects["Box"].location.x.abs() > 0.01);
    let (steps, _) = h.state().session.history();
    assert_eq!(steps.iter().filter(|l| l.contains("Location")).count(), 1, "one drag is one step: {steps:?}");
    let i = h.state().layout.areas().iter().position(|a| a.kind == EditorKind::Outliner).unwrap();
    let c = h.state().layout.areas()[i].rect.center();
    h.hover_at(c);
    h.step();
    let scroll = frames(
        &mut h,
        60,
        Box::new(move |h, _| h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -700.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() })),
    );
    shot(&mut h, "speed-outliner");
    let still = frames(&mut h, 30, Box::new(|_, _| {}));
    let t = cpu();
    for _ in 0..10 {
        h.state_mut().session.eval();
    }
    let eval = (cpu() - t) / 10.0;
    println!("10,000 objects at 1920x1080 (milliseconds of the thread: middle, worst): drag {drag:.1?}, outliner scroll {scroll:.1?}, nothing {still:.1?}; the scene alone {eval:.1}");
    assert!(drag.0 < eval + 16.0 && scroll.0 < eval + 16.0, "the window is slow");
}

/// A copy that a crash left behind is offered at the start.
#[test]
fn recovery() {
    let dir = std::env::temp_dir().join(format!("genga-recover-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = window(1280.0, 720.0);
    h.state_mut().files.folder = Some(dir.clone());
    h.state_mut().run("object.add", json!({ "type": "torus", "name": "Rescued" }));
    h.state_mut().prefs.autosave_minutes = 0.001;
    let t = std::time::Instant::now();
    while std::fs::read_dir(&dir).unwrap().count() < 2 && t.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    drop(h);
    assert_eq!(genga_gui::files::Keeper::left_behind(&dir).len(), 0, "this program still runs");
    for e in ["genga", "json"] {
        std::fs::rename(dir.join(format!("window-{}.{e}", std::process::id())), dir.join(format!("window-4999999.{e}"))).unwrap();
    }
    let copies = genga_gui::files::Keeper::left_behind(&dir);
    assert_eq!(copies.len(), 1);
    let mut h = window(1280.0, 720.0);
    h.state_mut().dialog = Some(genga_gui::dialogs::Dialog::Recover(copies));
    h.run_steps(4);
    shot(&mut h, "recover");
    h.get_by_label_contains("Untitled,").click();
    h.run_steps(4);
    assert!(h.state().session.doc.objects.contains_key("Rescued"));
    assert!(h.state().session.is_dirty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn image_viewer() {
    let mut h = window(1280.0, 720.0);
    h.state_mut().command("render.image");
    let t = std::time::Instant::now();
    while h.state().jobs.running() && t.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h.run_steps(3);
    assert!(h.state().jobs.shot().is_some_and(|s| s.done), "{:?}", h.state().messages.iter().map(|m| &m.text).collect::<Vec<_>>());
    let at = h.get_by_label("Picture").rect().center();
    h.hover_at(at);
    h.run_steps(3);
    shot(&mut h, "image");
    // the same picture in two slots, side by side
    let a = h.state().jobs.slots[0].clone();
    h.state_mut().jobs.slots[1] = a;
    h.get_by_label("Compare with Another Slot").click();
    h.run_steps(3);
    shot(&mut h, "image-compare");
    let p = std::env::temp_dir().join("genga-test-shot.png");
    let _ = std::fs::remove_file(&p);
    h.state_mut().command("image.save");
    h.run_steps(4);
    shot(&mut h, "image-save");
}

#[test]
fn script_editor() {
    let mut h = window(1280.0, 720.0);
    workspace(&mut h, "Scripting");
    h.get_by_label("Python Input").click();
    h.run_steps(2);
    h.get_by_label("Python Input").type_text("bpy.ops.object.");
    h.run_steps(4);
    shot(&mut h, "script-complete");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Script").click();
    h.run_steps(2);
    h.get_by_label("Run Script").click();
    h.run_steps(3);
    h.state_mut().run("object.add", json!({ "type": "cone", "location": [2, 0, 0], "name": "Hat" }));
    h.state_mut().run("object.add", json!({ "type": "con", "location": [2, 0, 0] }));
    h.run_steps(3);
    let hit = h.get_all_by_label("object.add").next().unwrap().rect().center();
    h.hover_at(hit);
    button(&h, hit, egui::PointerButton::Primary, true);
    button(&h, hit, egui::PointerButton::Primary, false);
    h.run_steps(3);
    shot(&mut h, "script");
}

/// Every tab of the properties, for every type of object, with everything the core can hold.
#[test]
fn properties_tabs() {
    let mut s = Session::new();
    let d = &mut s.doc;
    let cube = d.object_mut("Cube").unwrap();
    for (ty, _) in genga_core::ModifierKind::types() {
        cube.modifiers.push(genga_core::Modifier::new(genga_core::ModifierKind::from_type(ty).unwrap()));
    }
    for ty in ["COPY_LOCATION", "TRACK_TO", "FOLLOW_PATH"] {
        cube.constraints.push(genga_core::Constraint::new(genga_core::ConstraintKind::from_type(ty).unwrap()));
    }
    cube.particle_systems.push(Default::default());
    cube.rigid_body = Some(Default::default());
    cube.force_field = Some(Default::default());
    cube.props.insert("stiffness of the hair".into(), json!(0.5));
    d.scene_mut().line.mode = genga_core::LineMode::On;
    // a small character rig, a curve and a text
    let bone = |parent: Option<&str>, z: f32| genga_core::Bone { parent: parent.map(String::from), head: [0.0, 0.0, z].into(), tail: [0.0, 0.0, z + 0.4].into(), ..Default::default() };
    let rig = genga_core::Armature {
        bones: [("Neck".to_string(), bone(None, 1.0)), ("Head".to_string(), bone(Some("Neck"), 1.4)), ("Hair".to_string(), bone(Some("Head"), 1.8))].into_iter().collect(),
        humanoid: [("head".to_string(), "Head".to_string())].into_iter().collect(),
        springs: vec![genga_core::SpringChain { name: "Ponytail".into(), bones: vec!["Hair".into()], colliders: vec![genga_core::SpringCollider { bone: "Head".into(), radius: 0.1, ..Default::default() }], ..Default::default() }],
        ..Default::default()
    };
    d.armatures.insert("Rig".into(), rig.into());
    d.objects.insert("Rig".into(), genga_core::Object::new(genga_core::ObjectData::Armature("Rig".into())).into());
    d.curves.insert("Path".into(), genga_core::Curve::default().into());
    d.objects.insert("Path".into(), genga_core::Object::new(genga_core::ObjectData::Curve("Path".into())).into());
    d.texts.insert("Title".into(), genga_core::TextData::default().into());
    d.objects.insert("Title".into(), genga_core::Object::new(genga_core::ObjectData::Font("Title".into())).into());
    // a very high window shows all rows: which labels do not fit into the narrow column?
    let mut h = with(1280.0, 5000.0, 1.0, Session::with(s.doc.clone()));
    for (object, tabs) in [("Cube", &["Tool", "Render", "Output", "Scene", "World", "Object", "Modifiers", "Particles", "Physics", "Constraints", "Data", "Material"][..]), ("Light", &["Data"]), ("Camera", &["Data"]), ("Path", &["Data"]), ("Title", &["Data"]), ("Rig", &["Data", "Bone"])] {
        h.state_mut().run("object.select", json!({ "objects": object }));
        h.run_steps(3);
        for t in tabs {
            workspace(&mut h, t);
        }
    }
    let cut = h.ctx.data(|d| d.get_temp::<std::collections::BTreeSet<String>>(egui::Id::unique("genga-cut-labels"))).unwrap_or_default();
    println!("{} labels are cut: {cut:?}", cut.len());
    let mut h = with(1280.0, 1000.0, 1.0, s);
    for (name, object, tabs) in [
        ("scene", "Cube", &["Tool", "Render", "Output", "Scene", "World"][..]),
        ("object", "Cube", &["Object", "Modifiers", "Particles", "Physics", "Constraints", "Data", "Material"]),
        ("others", "Light", &["Object", "Data"]),
        ("others2", "Camera", &["Object", "Data", "Constraints"]),
        ("rig", "Rig", &["Object", "Data", "Bone"]),
        ("curve", "Path", &["Data"]),
        ("text", "Title", &["Data", "Modifiers"]),
    ] {
        h.state_mut().run("object.select", json!({ "objects": object }));
        h.run_steps(3);
        let mut all = vec![];
        for t in tabs {
            if *t == "Bone" {
                for l in ["Swinging Hair and Clothes", "Ponytail", "Collider on Head", "Head"] {
                    h.get_all_by_label(l).next().unwrap().click();
                    h.run_steps(4);
                }
                all.extend(crop(&mut h, EditorKind::Properties));
            }
            workspace(&mut h, t);
            all.extend(crop(&mut h, EditorKind::Properties));
        }
        sheet(&format!("props-{name}"), all);
    }
}

/// Every icon and every kind of field on one picture.
#[test]
fn gallery() {
    let Ok(d) = std::env::var("GENGA_SHOTS") else { return };
    genga_gui::prepare_display();
    struct Gallery(App, bool);
    impl eframe::App for Gallery {
        fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
            if !std::mem::replace(&mut self.1, true) {
                // a clash of ids is written on the picture instead of a panic
                ui.ctx().set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
                return;
            }
            fields_and_icons(ui, &mut self.0);
        }
    }
    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_pixels_per_point(1.5).wgpu().build_eframe(|cc| {
        let mut a = App::new(Session::new());
        a.attach(cc);
        Gallery(a, false)
    });
    h.run_steps(3);
    h.render().expect("draw").save(format!("{d}/gallery.png")).unwrap();
}
fn fields_and_icons(ui: &mut egui::Ui, app: &mut App) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, theme::PANEL);
        ui.columns(2, |c| {
            let (_, r) = c[0].allocate_space(egui::vec2(590.0, 740.0));
            for (i, icon) in icons::Icon::ALL.iter().enumerate() {
                let p = r.min + egui::vec2((i % 11) as f32 * 53.0, (i / 11) as f32 * 45.0 + 4.0);
                let at = egui::Rect::from_min_size(p + egui::vec2(12.0, 0.0), egui::vec2(24.0, 24.0));
                icon.paint(c[0].painter(), at, theme::TEXT);
                icon.paint(c[0].painter(), egui::Rect::from_min_size(p + egui::vec2(39.0, 8.0), egui::vec2(14.0, 14.0)), theme::TEXT_DIM);
                c[0].painter().text(p + egui::vec2(24.0, 32.0), egui::Align2::CENTER_CENTER, format!("{icon:?}"), egui::FontId::proportional(8.0), theme::TEXT_DIM);
            }
            let ui = &mut c[1];
            ui.set_max_width(320.0);
            let t = widgets::Target { kind: genga_core::Kind::Object, name: "Cube" };
            widgets::section(ui, "Transform", true, |ui| {
                widgets::prop(ui, app, t, "location", "Location");
                widgets::prop(ui, app, t, "rotation_mode", "Mode");
                widgets::prop(ui, app, t, "parent", "Parent");
                widgets::prop(ui, app, t, "hide_render", "Hide in Renders");
                widgets::prop(ui, app, t, "color", "Color");
                widgets::section(ui, "Delta", true, |ui| {
                    widgets::prop(ui, app, t, "scale", "Scale");
                });
            });
            ui.add_space(6.0);
            let m = widgets::Target { kind: genga_core::Kind::Material, name: "Material" };
            widgets::section(ui, "Material", true, |ui| {
                for p in ["node_tree.nodes[\"Principled BSDF\"].inputs[\"Roughness\"]", "node_tree.nodes[\"Principled BSDF\"].inputs[\"Base Color\"]"] {
                    widgets::prop(ui, app, m, p, "");
                }
                widgets::wide_button(ui, Some(icons::Icon::Plus), "Add Modifier");
                ui.horizontal(|ui| {
                    widgets::button(ui, None, "Apply");
                    widgets::toggle(ui, Some(icons::Icon::Snap), "Snap", true);
                    widgets::icon_button(ui, icons::Icon::Gear, "Settings");
                    widgets::icon_group(ui, 1, &[(0, icons::Icon::Wire, "Wire"), (1, icons::Icon::Solid, "Solid"), (2, icons::Icon::Preview, "Preview")]);
                });
            });
            ui.add_space(6.0);
            let sc = widgets::Target { kind: genga_core::Kind::Object, name: "Camera" };
            widgets::section(ui, "Folded", false, |_| {});
            widgets::section(ui, "Camera", true, |ui| {
                widgets::prop(ui, app, sc, "location", "Location");
            });
        });
}
