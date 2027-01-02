//! Node, graph, dope sheet, UV and sequencer editors, driven off-screen like a person would.
//! `GENGA_SHOTS=<folder>` keeps the pictures.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::{Harness, kittest::Queryable};
use genga_core::*;
use genga_gui::{App, EditorKind, layout::*};
use genga_ops::Session;
use serde_json::{Value, json};

type H = Harness<'static, App>;
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

/// A window with one editor in it.
fn open(kind: EditorKind, s: Session, w: f32, h: f32) -> H {
    genga_gui::prepare_display();
    let mut h: H = Harness::builder().with_size([w, h]).with_accessibility_check(false).wgpu().build_eframe(move |cc| {
        let mut a = App::new(s);
        a.attach(cc);
        a.layout.root = genga_gui::layout::Node::Area(Area::new(kind));
        a
    });
    h.run_steps(3);
    h
}
fn shot(h: &mut H, name: &str) {
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().expect("draw").save(format!("{d}/{name}.png")).unwrap();
    }
}
/// Wait for pictures that other threads make.
fn settle(h: &mut H, seconds: f32) {
    if std::env::var("GENGA_SHOTS").is_ok() {
        for _ in 0..(seconds * 20.0) as usize {
            std::thread::sleep(std::time::Duration::from_millis(50));
            h.step();
        }
    }
}
fn doc(h: &H) -> &Doc {
    &h.state().session.doc
}
fn at(h: &H, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}
fn button(h: &mut H, p: Pos2, b: PointerButton, pressed: bool, m: Modifiers) {
    h.event_modifiers(Event::PointerButton { pos: p, button: b, pressed, modifiers: m }, m);
    h.step();
}
fn hover(h: &mut H, p: Pos2) {
    h.event(Event::PointerMoved(p));
    h.run_steps(2);
}
fn drag_with(h: &mut H, a: Pos2, b: Pos2, k: PointerButton, m: Modifiers) {
    hover(h, a);
    button(h, a, k, true, m);
    for i in 1..=6 {
        h.event_modifiers(Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)), m);
        h.step();
    }
    button(h, b, k, false, m);
    h.run_steps(2);
}
fn drag(h: &mut H, a: Pos2, b: Pos2) {
    drag_with(h, a, b, PointerButton::Primary, NONE);
}
fn click(h: &mut H, p: Pos2) {
    click_with(h, p, NONE);
}
fn click_with(h: &mut H, p: Pos2, m: Modifiers) {
    hover(h, p);
    button(h, p, PointerButton::Primary, true, m);
    button(h, p, PointerButton::Primary, false, m);
    h.run_steps(2);
}
fn key(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}
fn typed(h: &mut H, t: &str) {
    h.event(Event::Text(t.into()));
    h.run_steps(2);
}
/// Turn the wheel by so many notches.
fn zoom(h: &mut H, p: Pos2, by: f32) {
    hover(h, p);
    h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, by), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: NONE });
    h.run_steps(8);
}
/// Ctrl+C: what the clipboard gets.
fn copied(h: &mut H) -> String {
    h.event(Event::Copy);
    for _ in 0..3 {
        h.step();
        if let Some(t) = h.output().platform_output.commands.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None }) {
            return t;
        }
    }
    panic!("nothing was copied")
}
fn undos(h: &H) -> usize {
    let (l, undone) = h.state().session.history();
    l.len() - undone
}

// ---------------------------------------------------------------- shader editor

/// Worn painted metal: 25 nodes.
fn worn_metal(s: &mut Session) {
    let mut call = |op: &str, p: Value| s.call(op, p).unwrap_or_else(|e| panic!("{op}: {e}")).result;
    call("material.add", json!({ "name": "Worn Paint" }));
    call("material.assign", json!({ "objects": "Cube", "material": "Worn Paint" }));
    let nodes = [
        ("ShaderNodeTexCoord", json!({}), json!({})), ("ShaderNodeMapping", json!({ "Scale": [2.0, 2.0, 2.0] }), json!({})),
        ("ShaderNodeTexNoise", json!({ "Scale": 6.0, "Detail": 8.0 }), json!({})), ("ShaderNodeTexNoise", json!({ "Scale": 42.0 }), json!({})),
        ("ShaderNodeTexVoronoi", json!({ "Scale": 11.0 }), json!({})), ("ShaderNodeValToRGB", json!({}), json!({ "color_ramp": { "interpolation": "LINEAR", "elements": [{ "position": 0.35, "color": [0.02, 0.05, 0.08, 1.0] }, { "position": 0.52, "color": [0.1, 0.35, 0.4, 1.0] }, { "position": 0.7, "color": [0.9, 0.8, 0.5, 1.0] }] } })),
        ("ShaderNodeValToRGB", json!({}), json!({})), ("ShaderNodeMath", json!({}), json!({ "operation": "MULTIPLY" })), ("ShaderNodeMath", json!({}), json!({ "operation": "ADD" })),
        ("ShaderNodeRGBCurve", json!({}), json!({})), ("ShaderNodeHueSaturation", json!({}), json!({})), ("ShaderNodeMix", json!({}), json!({ "data_type": "RGBA" })),
        ("ShaderNodeBump", json!({ "Strength": 0.3 }), json!({})), ("ShaderNodeBsdfPrincipled", json!({ "Metallic": 1.0, "Roughness": 0.25 }), json!({})), ("ShaderNodeMixShader", json!({}), json!({})),
        ("ShaderNodeFresnel", json!({}), json!({})), ("ShaderNodeMapRange", json!({}), json!({})), ("ShaderNodeSeparateXYZ", json!({}), json!({})), ("ShaderNodeCombineXYZ", json!({}), json!({})),
        ("ShaderNodeRGB", json!({}), json!({})), ("ShaderNodeValue", json!({}), json!({})), ("ShaderNodeLayerWeight", json!({}), json!({})), ("ShaderNodeGamma", json!({}), json!({})),
    ];
    let mut names = vec![];
    for (t, inputs, props) in nodes {
        names.push(call("node.add", json!({ "owner": "Worn Paint", "type": t, "inputs": inputs, "props": props }))["name"].as_str().unwrap().to_string());
    }
    let mut link = |a: &str, b: &str| {
        let (a, b) = (a.split_once('.').unwrap(), b.split_once('.').unwrap());
        let n = |i: &str| i.parse::<usize>().map_or(i.to_string(), |i| names[i].clone());
        call("node.link", json!({ "owner": "Worn Paint", "from": [n(a.0), a.1], "to": [n(b.0), b.1] }));
    };
    for (a, b) in [
        ("0.Object", "1.Vector"), ("1.Vector", "2.Vector"), ("1.Vector", "3.Vector"), ("1.Vector", "4.Vector"), ("2.Fac", "5.Fac"), ("4.Distance", "6.Fac"), ("3.Fac", "7.Value"), ("7.Value", "8.Value"),
        ("5.Color", "9.Color"), ("9.Color", "10.Color"), ("10.Color", "11.A"), ("19.Color", "11.B"), ("6.Color", "11.Factor"), ("8.Value", "12.Height"), ("11.Result", "Principled BSDF.Base Color"),
        ("12.Normal", "Principled BSDF.Normal"), ("12.Normal", "13.Normal"), ("Principled BSDF.BSDF", "14.Shader"), ("13.BSDF", "14.Shader_001"), ("16.Result", "14.Fac"), ("15.Fac", "16.Value"), ("0.Generated", "17.Vector"), ("17.X", "18.X"),
        ("20.Value", "8.Value_001"), ("21.Facing", "22.Color"), ("14.Shader", "Material Output.Surface"),
    ] {
        link(a, b);
    }
}

/// The cube with a fresh material "M": Principled BSDF and Material Output.
fn plain() -> Session {
    let mut s = Session::new();
    s.call("material.add", json!({ "name": "M" })).unwrap();
    s.call("material.assign", json!({ "objects": "Cube", "material": "M" })).unwrap();
    s
}
fn tree(h: &H) -> &NodeTree {
    &doc(h).materials["M"].node_tree
}
fn head(h: &H, node: &str) -> Pos2 {
    let r = h.get_by_label(&format!("{node} node")).rect();
    pos2(r.center().x, r.top() + 6.0)
}

#[test]
fn nodes_drag_links_and_undo() {
    let mut h = open(EditorKind::Nodes, plain(), 1280.0, 720.0);
    let n = undos(&h);
    // move with the mouse: one step
    let before = tree(&h).nodes["Principled BSDF"].location;
    let p = head(&h, "Principled BSDF");
    drag(&mut h, p, p + egui::vec2(-60.0, 40.0));
    let after = tree(&h).nodes["Principled BSDF"].location;
    assert!(after[0] < before[0] - 30.0 && after[1] < before[1] - 20.0, "{before:?} {after:?}");
    assert_eq!(undos(&h), n + 1);
    // G with an axis and a typed value
    key(&mut h, NONE, Key::G);
    typed(&mut h, "x");
    typed(&mut h, "100");
    key(&mut h, NONE, Key::Enter);
    let typed_at = tree(&h).nodes["Principled BSDF"].location;
    assert!((typed_at[0] - after[0] - 100.0).abs() < 0.01 && typed_at[1] == after[1], "{after:?} {typed_at:?}");
    assert_eq!(undos(&h), n + 2);
    // Escape takes it back
    key(&mut h, NONE, Key::G);
    hover(&mut h, p + egui::vec2(200.0, 200.0));
    assert_ne!(tree(&h).nodes["Principled BSDF"].location, typed_at);
    key(&mut h, NONE, Key::Escape);
    assert_eq!(tree(&h).nodes["Principled BSDF"].location, typed_at);
    assert_eq!(undos(&h), n + 2);

    // Shift+A, search, Enter: the node hangs on the mouse until a click
    hover(&mut h, pos2(200.0, 500.0));
    key(&mut h, SHIFT, Key::A);
    typed(&mut h, "noise");
    key(&mut h, NONE, Key::Enter);
    assert!(tree(&h).nodes.contains_key("Noise Texture"));
    click(&mut h, pos2(170.0, 420.0));
    assert_eq!(undos(&h), n + 3);
    // drag from socket to socket
    let (a, b) = (at(&h, "Color from Noise Texture"), at(&h, "Base Color into Principled BSDF"));
    drag(&mut h, a, b);
    shot(&mut h, "nodes-drag");
    assert!(tree(&h).input_link("Principled BSDF", "Base Color").is_some_and(|l| l.from_node == "Noise Texture"));
    assert_eq!(undos(&h), n + 4);
    // pulling the plug and letting go over nothing offers matching nodes; Escape leaves it unlinked
    drag(&mut h, b, pos2(500.0, 650.0));
    key(&mut h, NONE, Key::Escape);
    assert!(tree(&h).input_link("Principled BSDF", "Base Color").is_none());
    h.state_mut().run("edit.undo", json!({}));
    h.run_steps(2);
    // a node on a link goes in between
    hover(&mut h, pos2(200.0, 650.0));
    key(&mut h, SHIFT, Key::A);
    typed(&mut h, "gamma");
    key(&mut h, NONE, Key::Enter);
    let (a, b) = (at(&h, "Color from Noise Texture"), at(&h, "Base Color into Principled BSDF"));
    let size = h.get_by_label("Gamma node").rect().size();
    // the node hangs with the mouse at the top middle
    click(&mut h, a + (b - a) * 0.5 - egui::vec2(0.0, size.y * 0.4));
    let t = tree(&h);
    assert_eq!(t.input_link("Principled BSDF", "Base Color").unwrap().from_node, "Gamma");
    assert_eq!(t.input_link("Gamma", "Color").unwrap().from_node, "Noise Texture");
    // cut with Ctrl + right drag
    let (a, b) = (at(&h, "Color from Gamma"), at(&h, "Base Color into Principled BSDF"));
    let m = a + (b - a) * 0.5;
    drag_with(&mut h, m - egui::vec2(0.0, 60.0), m + egui::vec2(0.0, 60.0), PointerButton::Secondary, CTRL);
    assert!(tree(&h).input_link("Principled BSDF", "Base Color").is_none());
    shot(&mut h, "nodes-edit");
}

#[test]
fn nodes_keys_groups_and_clipboard() {
    let mut s = plain();
    for (t, x) in [("ShaderNodeTexNoise", -600.0), ("ShaderNodeGamma", -300.0)] {
        s.call("node.add", json!({ "owner": "M", "type": t, "location": [x, 300.0] })).unwrap();
    }
    let mut h = open(EditorKind::Nodes, s, 1280.0, 720.0);
    let p = head(&h, "Noise Texture");
    click(&mut h, p);
    let p = head(&h, "Gamma");
    click_with(&mut h, p, SHIFT);
    // F links what fits, M mutes, H collapses
    key(&mut h, NONE, Key::F);
    assert!(tree(&h).input_link("Gamma", "Color").is_some());
    key(&mut h, NONE, Key::M);
    assert!(tree(&h).nodes["Gamma"].mute && tree(&h).nodes["Noise Texture"].mute);
    key(&mut h, NONE, Key::M);
    key(&mut h, NONE, Key::H);
    assert!(tree(&h).nodes["Gamma"].hide);
    key(&mut h, NONE, Key::H);
    // copy and paste
    let text = copied(&mut h);
    hover(&mut h, pos2(400.0, 600.0));
    h.event(Event::Paste(text));
    h.run_steps(2);
    key(&mut h, NONE, Key::Enter);
    assert_eq!(tree(&h).nodes.len(), 6);
    assert!(tree(&h).input_link("Gamma.001", "Color").is_some_and(|l| l.from_node == "Noise Texture.001"));
    key(&mut h, NONE, Key::X);
    assert_eq!(tree(&h).nodes.len(), 4);
    // frame
    key(&mut h, NONE, Key::A);
    key(&mut h, CTRL, Key::J);
    assert_eq!(tree(&h).nodes["Noise Texture"].parent.as_deref(), Some("Frame"));
    h.state_mut().run("edit.undo", json!({}));
    h.run_steps(2);
    // a group of both, linked to the shader
    let (a, b) = (at(&h, "Color from Gamma"), at(&h, "Base Color into Principled BSDF"));
    drag(&mut h, a, b);
    let p = head(&h, "Noise Texture");
    click(&mut h, p);
    let p = head(&h, "Gamma");
    click_with(&mut h, p, SHIFT);
    key(&mut h, CTRL, Key::G);
    assert_eq!(doc(&h).node_groups.len(), 1);
    assert_eq!(tree(&h).nodes.len(), 3);
    assert!(tree(&h).links.iter().any(|l| l.to_socket == "Base Color"));
    // Tab goes in, a new node lands in the group, Tab goes out
    key(&mut h, NONE, Key::Tab);
    shot(&mut h, "nodes-group");
    let p = head(&h, "Gamma");
    click(&mut h, p);
    key(&mut h, SHIFT, Key::D);
    key(&mut h, NONE, Key::Enter);
    assert!(doc(&h).node_groups[0].node_tree.nodes.contains_key("Gamma.001"));
    key(&mut h, NONE, Key::A);
    key(&mut h, Modifiers::ALT, Key::A);
    key(&mut h, NONE, Key::Tab);
    h.get_by_label("Principled BSDF node");
    let u = undos(&h);
    let p = head(&h, "Group");
    click(&mut h, p);
    key(&mut h, Modifiers { alt: true, ..CTRL }, Key::G);
    assert!(tree(&h).nodes.contains_key("Noise Texture"));
    assert_eq!(undos(&h), u + 1);
}

#[test]
fn nodes_edit_values() {
    let mut h = open(EditorKind::Nodes, plain(), 1280.0, 720.0);
    // slide the roughness, then type a value
    let r = h.get_by_label("Roughness").rect();
    let n = undos(&h);
    drag(&mut h, pos2(r.left() + r.width() * 0.5, r.center().y), pos2(r.left() + r.width() * 0.8, r.center().y));
    let v = tree(&h).nodes["Principled BSDF"].inputs["Roughness"].as_f32();
    assert!((v - 0.8).abs() < 0.03, "{v}");
    assert_eq!(undos(&h), n + 1);
    let p = at(&h, "Roughness");
    click(&mut h, p);
    key(&mut h, CTRL, Key::A);
    typed(&mut h, "1/4");
    key(&mut h, NONE, Key::Enter);
    assert_eq!(tree(&h).nodes["Principled BSDF"].inputs["Roughness"].as_f32(), 0.25);
    assert_eq!(undos(&h), n + 2);
    // right click offers a key for the value under the mouse
    let p = at(&h, "Roughness");
    hover(&mut h, p);
    button(&mut h, p, PointerButton::Secondary, true, NONE);
    button(&mut h, p, PointerButton::Secondary, false, NONE);
    h.run_steps(2);
    shot(&mut h, "nodes-menu");
    let p = h.get_by_label_contains("Insert Keyframe").rect().center();
    click(&mut h, p);
    assert_eq!(doc(&h).actions.len(), 1);
}

#[test]
fn shader_pictures() {
    if std::env::var("GENGA_SHOTS").is_err() {
        return;
    }
    let mut s = Session::new();
    worn_metal(&mut s);
    let mut h = open(EditorKind::Nodes, s, 1920.0, 1080.0);
    settle(&mut h, 4.0);
    shot(&mut h, "nodes-1920");
    let c = h.get_by_label("Principled BSDF node").rect().center();
    zoom(&mut h, c, 4.0);
    h.get_by_label("Principled BSDF node").click();
    settle(&mut h, 0.3);
    shot(&mut h, "nodes-close");
}

// ---------------------------------------------------------------- graph editor and dope sheet

/// `n` objects that move, turn and grow: 9 channels each, a key every `gap` frames.
fn animated(n: usize, gap: usize, end: usize) -> Session {
    let mut s = Session::new();
    for i in 0..n {
        let name = if i == 0 { "Cube".to_string() } else { s.doc.add_object(&format!("Part {i}"), Object::default()) };
        s.doc.selection.objects.insert(name.clone());
        for f in (1..=end).step_by(gap) {
            let t = f as f32 * 0.06 + i as f32;
            let how = [Interpolation::Bezier, Interpolation::Linear, Interpolation::Constant, Interpolation::Bounce][(f / gap) % 4];
            let _ = s.doc.key(Kind::Object, &name, "location", f as f32, &[t.sin() * 3.0, (t * 1.7).cos() * 2.0, if f < end / 2 { 1.0 } else { t * 0.4 }], Interpolation::Bezier);
            let _ = s.doc.key(Kind::Object, &name, "rotation_euler", f as f32, &[0.0, t.sin() * 0.5, t * 0.3], how);
            if (f / gap) % 2 == 0 {
                let _ = s.doc.key(Kind::Object, &name, "scale", f as f32, &[1.0, 1.0, 1.0 + (t * 2.0).sin() * 0.3], Interpolation::Bezier);
            }
        }
    }
    s.doc.selection.active = Some("Cube".into());
    for a in s.doc.actions.keys().cloned().collect::<Vec<_>>() {
        s.doc.action_mut(&a).unwrap().fcurves.iter_mut().for_each(|c| c.update_handles());
    }
    let sc = s.doc.scene_mut();
    (sc.frame_start, sc.frame_end, sc.frame_current) = (1, end as i32, (end / 3) as f32);
    sc.markers = vec![Marker { name: "Hit".into(), frame: end as f32 * 0.25, camera: None }, Marker { name: "Cut".into(), frame: end as f32 * 0.6, camera: Some("Camera".into()) }];
    s
}

/// The cube with three keys on its location: X goes 0, 2, 1 at the frames 1, 11, 21.
fn three_keys() -> Session {
    let mut s = Session::new();
    for (f, x) in [(1.0, 0.0), (11.0, 2.0), (21.0, 1.0)] {
        s.doc.key(Kind::Object, "Cube", "location", f, &[x, 0.0, 0.0], Interpolation::Bezier).unwrap();
    }
    let a = s.doc.actions.keys().next().unwrap().clone();
    s.doc.action_mut(&a).unwrap().fcurves.iter_mut().for_each(|c| c.update_handles());
    s.doc.selection.objects.insert("Cube".into());
    s.doc.selection.active = Some("Cube".into());
    let sc = s.doc.scene_mut();
    (sc.frame_start, sc.frame_end, sc.frame_current) = (1, 40, 1.0);
    s
}
fn curve(h: &H, axis: usize) -> &FCurve {
    doc(h).actions[0].fcurves.iter().find(|c| c.array_index == axis as u32).unwrap()
}
fn frames(h: &H, axis: usize) -> Vec<f32> {
    curve(h, axis).keyframes.iter().map(|k| k.frame).collect()
}

#[test]
fn graph_keys() {
    let mut h = open(EditorKind::Graph, three_keys(), 1280.0, 720.0);
    let (a, b) = (place(&h, 11.0, 2.0, false), place(&h, 15.0, 2.5, false));
    drag(&mut h, a, b);
    let k = curve(&h, 0).keyframes[1];
    assert!(k.frame == 15.0 && (k.value - 2.5).abs() < 0.02, "whole frames: {k:?}");
    assert_eq!(undos(&h), 1, "a drag is one step");
    // G X 3: only the time
    key(&mut h, NONE, Key::G);
    typed(&mut h, "x");
    typed(&mut h, "3");
    key(&mut h, NONE, Key::Enter);
    let q = curve(&h, 0).keyframes[1];
    assert_eq!((q.frame, q.value, undos(&h)), (18.0, k.value, 2));
    h.state_mut().undo();
    h.state_mut().undo();
    h.run_steps(2);
    // a handle, by hand: it is no longer automatic, the other side turns with it or stays
    click(&mut h, a);
    let r = curve(&h, 0).keyframes[1].handle_right;
    let (from, to) = (place(&h, r[0], r[1], false), place(&h, r[0] + 1.0, r[1] + 0.6, false));
    drag(&mut h, from, to);
    let k = curve(&h, 0).keyframes[1];
    assert!((k.handle_right[0] - r[0] - 1.0).abs() < 0.1 && (k.handle_right[1] - r[1] - 0.6).abs() < 0.05, "{r:?} {k:?}");
    assert_eq!((k.frame, k.value), (11.0, 2.0));
    // handles by menu
    click(&mut h, a);
    key(&mut h, NONE, Key::V);
    let p = at(&h, "Vector");
    click(&mut h, p);
    assert_eq!(curve(&h, 0).keyframes[1].handle_right_type, HandleType::Vector);
    key(&mut h, NONE, Key::T);
    let p = at(&h, "Constant");
    click(&mut h, p);
    assert_eq!(curve(&h, 0).keyframes[1].interpolation, Interpolation::Constant);
    // Ctrl+right click: a key where the mouse is
    let p = place(&h, 16.0, 0.5, false);
    let near = curve(&h, 0).eval(21.0);
    let on = place(&h, 21.0, near, false);
    click(&mut h, on);
    hover(&mut h, p);
    button(&mut h, p, PointerButton::Secondary, true, CTRL);
    button(&mut h, p, PointerButton::Secondary, false, CTRL);
    h.run_steps(2);
    let k = curve(&h, 0).keyframes[2];
    assert!(k.frame == 16.0 && (k.value - 0.5).abs() < 0.02, "{k:?}");
    // all keys of the channel, scaled in time around their middle
    let n = undos(&h);
    key(&mut h, NONE, Key::L);
    key(&mut h, NONE, Key::S);
    key(&mut h, NONE, Key::X);
    typed(&mut h, "0.5");
    key(&mut h, NONE, Key::Enter);
    assert_eq!(frames(&h, 0), [6.0, 11.0, 13.5, 16.0]);
    assert_eq!(curve(&h, 0).keyframes[3].value, 1.0);
    h.state_mut().undo();
    h.run_steps(2);
    click(&mut h, p);
    // duplicate, delete
    key(&mut h, SHIFT, Key::D);
    typed(&mut h, "3");
    key(&mut h, NONE, Key::Enter);
    assert_eq!(frames(&h, 0), [1.0, 11.0, 16.0, 19.0, 21.0]);
    key(&mut h, NONE, Key::X);
    assert_eq!(frames(&h, 0), [1.0, 11.0, 16.0, 21.0]);
    assert_eq!(undos(&h), n + 2);
    // copy all three channels, paste at frame 40
    key(&mut h, NONE, Key::A);
    let text = copied(&mut h);
    h.state_mut().set_frame(40.0);
    h.event(Event::Paste(text));
    h.run_steps(2);
    assert_eq!((frames(&h, 0).last(), frames(&h, 1).last()), (Some(&60.0), Some(&60.0)));
    // scrubbing on the ruler
    let c = canvas(&h);
    let (a, b) = (pos2(place(&h, 5.0, 0.0, false).x, c.top() - 10.0), pos2(place(&h, 12.0, 0.0, false).x, c.top() - 10.0));
    drag(&mut h, a, b);
    assert_eq!(doc(&h).scene.frame_current, 12.0);
}

#[test]
fn dope_keys() {
    let mut h = open(EditorKind::DopeSheet, three_keys(), 1280.0, 720.0);
    // the diamond of the summary stands for all channels
    let row = |i: usize| (i as f32 + 0.5) * 21.0;
    let (a, b) = (place(&h, 11.0, row(0), true), place(&h, 14.0, row(0), true));
    drag(&mut h, a, b);
    for axis in 0..3 {
        assert_eq!(frames(&h, axis), [1.0, 14.0, 21.0]);
    }
    assert_eq!(undos(&h), 1);
    h.state_mut().undo();
    // the diamond of one channel: summary, cube, group, X
    let a = place(&h, 11.0, row(3), true);
    click(&mut h, a);
    key(&mut h, NONE, Key::G);
    typed(&mut h, "2");
    key(&mut h, NONE, Key::Enter);
    assert_eq!((frames(&h, 0), frames(&h, 1)), (vec![1.0, 13.0, 21.0], vec![1.0, 11.0, 21.0]));
    h.state_mut().undo();
    // a box over two rows, duplicated and thrown away
    let (a, b) = (place(&h, 9.0, row(3) - 8.0, true), place(&h, 23.0, row(4) + 8.0, true));
    drag(&mut h, a, b);
    key(&mut h, SHIFT, Key::D);
    typed(&mut h, "20");
    key(&mut h, NONE, Key::Enter);
    assert_eq!((frames(&h, 0).len(), frames(&h, 1).len(), frames(&h, 2).len()), (5, 5, 3));
    key(&mut h, NONE, Key::T);
    let p = at(&h, "Linear");
    click(&mut h, p);
    assert_eq!(curve(&h, 0).keyframes[4].interpolation, Interpolation::Linear);
    assert_eq!(curve(&h, 0).keyframes[0].interpolation, Interpolation::Bezier);
    key(&mut h, NONE, Key::X);
    assert_eq!((frames(&h, 0), frames(&h, 1).len()), (vec![1.0, 11.0, 21.0], 3));
    // I: a key in every channel at the playhead
    h.state_mut().set_frame(16.0);
    key(&mut h, NONE, Key::I);
    assert_eq!(frames(&h, 2), [1.0, 11.0, 16.0, 21.0]);
}

#[test]
fn strips_of_actions() {
    let mut h = open(EditorKind::DopeSheet, three_keys(), 1280.0, 720.0);
    let id = h.state().layout.areas()[0].id;
    with_editor(h.state_mut(), id, |e, _| e.load(&json!({ "mode": 3 })));
    h.run_steps(2);
    shot(&mut h, "nla-before");
    let p = at(&h, "Strip");
    click(&mut h, p);
    let p = h.get_by_label_contains("Push Down Action").rect().center();
    click(&mut h, p);
    let strip = |h: &H| doc(h).objects["Cube"].animation.nla_tracks[0].strips.clone();
    assert!(doc(&h).objects["Cube"].animation.action.is_none());
    let s = strip(&h);
    assert_eq!((s.len(), s[0].frame_start, s[0].frame_end), (1, 1.0, 21.0));
    // move it with the mouse: head row, then the track
    let y = 26.0 * 1.5;
    let (a, b) = (place(&h, 8.0, y, true), place(&h, 18.0, y, true));
    drag(&mut h, a, b);
    assert_eq!((strip(&h)[0].frame_start, strip(&h)[0].frame_end), (11.0, 31.0));
    // it stays the active one: its settings are in the panel
    h.get_by_label("Influence");
    // split at the playhead
    h.state_mut().set_frame(20.0);
    key(&mut h, NONE, Key::Y);
    let s = strip(&h);
    assert_eq!((s.len(), s[0].frame_end, s[1].frame_start, s[1].frame_end), (2, 20.0, 20.0, 31.0));
    assert!((s[1].action_frame_start - 10.0).abs() < 1e-3, "{s:?}");
    // pull at the end
    key(&mut h, NONE, Key::Home);
    let (a, b) = (place(&h, 31.0, y, true) - egui::vec2(3.0, 0.0), place(&h, 27.0, y, true) - egui::vec2(3.0, 0.0));
    drag(&mut h, a, b);
    shot(&mut h, "nla");
    assert_eq!(strip(&h)[1].frame_end, 27.0);
}

#[test]
fn time_pictures() {
    if std::env::var("GENGA_SHOTS").is_err() {
        return;
    }
    let mut h = open(EditorKind::Graph, animated(1, 12, 120), 1280.0, 720.0);
    key(&mut h, NONE, Key::N);
    hover(&mut h, pos2(700.0, 300.0));
    key(&mut h, NONE, Key::N);
    let p = at(&h, "Y Location row");
    click(&mut h, p);
    hover(&mut h, pos2(700.0, 300.0));
    key(&mut h, NONE, Key::L);
    shot(&mut h, "graph");
    let mut s = animated(1, 12, 120);
    let a = s.doc.actions.keys().next().unwrap().clone();
    s.doc.action_mut(&a).unwrap().fcurves[1].modifiers = vec![
        FModifier::Cycles { mode_before: CycleMode::Repeat, mode_after: CycleMode::RepeatOffset, cycles_before: 0, cycles_after: 3 },
        FModifier::Noise { strength: 0.4, scale: 5.0, phase: 0.0, offset: 0.0 },
    ];
    let mut h = open(EditorKind::Graph, s, 1280.0, 900.0);
    let c = curve(&h, 1).keyframes[3].clone();
    let p = place(&h, c.frame, c.value, false);
    click(&mut h, p);
    key(&mut h, NONE, Key::N);
    h.get_by_label("Outside");
    shot(&mut h, "graph-side");
    let mut h = open(EditorKind::Graph, animated(7, 10, 240), 1920.0, 1080.0);
    shot(&mut h, "graph-60");
    let mut h = open(EditorKind::DopeSheet, animated(2, 10, 240), 1000.0, 600.0);
    shot(&mut h, "dope-small");
    let mut s = Session::new();
    worn_metal(&mut s);
    let mut h2 = open(EditorKind::Nodes, s, 1100.0, 640.0);
    settle(&mut h2, 3.0);
    shot(&mut h2, "nodes-small");
    let mut h = open(EditorKind::DopeSheet, animated(7, 10, 240), 1920.0, 1080.0);
    hover(&mut h, pos2(900.0, 300.0));
    key(&mut h, NONE, Key::CloseBracket);
    shot(&mut h, "dope");
}

// ---------------------------------------------------------------- UV editor

fn canvas(h: &H) -> egui::Rect {
    h.get_by_label("Canvas").rect()
}
fn saved(h: &H) -> Value {
    h.state().layout.areas()[0].editor.save()
}
/// Where a world point of the canvas is on the screen; `down`: y grows downwards.
fn place(h: &H, x: f32, y: f32, down: bool) -> Pos2 {
    let v: [f32; 4] = serde_json::from_value(saved(h)["view"].clone()).unwrap();
    let c = canvas(h).center();
    pos2(c.x + (x - v[0]) * v[2], c.y + (y - v[1]) * v[3] * if down { 1.0 } else { -1.0 })
}
/// Two quads side by side, their UVs with a gap between them.
fn two_quads() -> Session {
    let mut s = Session::new();
    let p = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)];
    let mut m = Mesh::from_polygons(p.iter().map(|p| vec3(p.0, p.1, 0.0)).collect(), &[[0u32, 1, 4, 3], [1, 2, 5, 4]], &[]).unwrap();
    let uv = m.corner_verts.iter().enumerate().map(|(c, v)| m.positions[*v as usize].truncate() * 0.4 + vec2(if c > 3 { 0.1 } else { 0.0 }, 0.1)).collect();
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: uv }];
    *s.doc.mesh_of_mut("Cube").unwrap() = m;
    s.doc.selection.active = Some("Cube".into());
    s
}
fn uvs(h: &H) -> Vec<Vec2> {
    let m = doc(h).mesh_of("Cube").unwrap();
    m.uv_maps[m.active_uv].data.to_vec()
}

#[test]
fn uv_select_move_weld() {
    let mut h = open(EditorKind::Uv, two_quads(), 1000.0, 700.0);
    let start = uvs(&h);
    let near = |a: Vec2, b: Vec2| a.distance(b) < 2e-3;
    // one point: click, G, typed amount
    let p = place(&h, 0.4, 0.1, false);
    click(&mut h, p);
    key(&mut h, NONE, Key::G);
    typed(&mut h, "0.05");
    // the typed keys are events of their own, as from a keyboard
    key(&mut h, NONE, Key::Enter);
    assert_eq!(undos(&h), 1);
    assert!(near(uvs(&h)[1], start[1] + vec2(0.05, 0.0)), "{:?}", uvs(&h));
    assert!(uvs(&h).iter().zip(&start).enumerate().all(|(i, (a, b))| i == 1 || a == b), "only one corner");
    h.state_mut().undo();
    assert_eq!(uvs(&h), start);
    // drag the point with the mouse
    let q = place(&h, 0.3, 0.2, false);
    drag(&mut h, p, q);
    assert!(near(uvs(&h)[1], vec2(0.3, 0.2)), "{:?}", uvs(&h)[1]);
    assert_eq!(undos(&h), 1, "a drag is one step");
    h.state_mut().undo();
    // an island: 4, click, R 90
    key(&mut h, NONE, Key::Num4);
    let p = place(&h, 0.2, 0.3, false);
    click(&mut h, p);
    key(&mut h, NONE, Key::R);
    typed(&mut h, "90");
    key(&mut h, NONE, Key::Enter);
    assert!(near(uvs(&h)[0], vec2(0.4, 0.1)) && uvs(&h)[4] == start[4], "counter-clockwise: {:?}", uvs(&h));
    h.state_mut().undo();
    // Escape puts everything back and leaves no step
    let n = undos(&h);
    key(&mut h, NONE, Key::S);
    hover(&mut h, pos2(700.0, 200.0));
    assert_ne!(uvs(&h), start);
    key(&mut h, NONE, Key::Escape);
    assert_eq!((uvs(&h), undos(&h)), (start.clone(), n));
    // all points of the gap, welded
    key(&mut h, NONE, Key::Num1);
    let (a, b) = (place(&h, 0.35, 0.03, false), place(&h, 0.55, 0.55, false));
    drag(&mut h, a, b);
    key(&mut h, SHIFT, Key::W);
    let p = at(&h, "Weld");
    click(&mut h, p);
    assert!(near(uvs(&h)[1], vec2(0.45, 0.1)) && uvs(&h)[1] == uvs(&h)[4], "{:?}", uvs(&h));
    // pin
    key(&mut h, NONE, Key::P);
    let m = doc(&h).mesh_of("Cube").unwrap().clone();
    let AttributeData::Int(pins) = &m.attributes[0].data else { panic!() };
    assert_eq!(pins.iter().filter(|p| **p == 1).count(), 4);
    h.state_mut().undo();
    h.state_mut().undo();
    // stitch the edges at the gap
    key(&mut h, NONE, Key::A);
    key(&mut h, Modifiers::ALT, Key::V);
    let u = uvs(&h);
    assert!(u[1] == u[4] && near(u[5] - u[4], vec2(0.4, 0.0)), "{u:?}");
}

#[test]
fn uv_paint() {
    let mut s = two_quads();
    s.doc.add_image("Canvas Image", Image { generated: Some(GeneratedImage { width: 128, height: 128, color: [1.0; 4], uv_grid: false }), ..Default::default() });
    s.call("material.add", json!({ "name": "Painted" })).unwrap();
    s.call("material.assign", json!({ "objects": "Cube", "material": "Painted" })).unwrap();
    s.call("node.add", json!({ "owner": "Painted", "type": "ShaderNodeTexImage", "props": { "image": "Canvas Image" } })).unwrap();
    let mut h = open(EditorKind::Uv, s, 1000.0, 700.0);
    let n = undos(&h);
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h.get_by_label("Paint").click();
    h.run_steps(3);
    let (a, b) = (place(&h, 0.2, 0.75, false), place(&h, 0.8, 0.75, false));
    drag(&mut h, a, b);
    assert_eq!(undos(&h), n + 1, "a stroke is one step");
    let read = |h: &H| image::load_from_memory(&doc(h).images["Canvas Image"].packed).unwrap().into_rgba8();
    let p = read(&h);
    let (on, off) = (p.get_pixel(64, 32).0, p.get_pixel(64, 96).0);
    assert!(on[0] > 200 && on[1] < 80 && off == [255; 4], "{on:?} {off:?}");
    // a second one, taken back with Escape
    hover(&mut h, a);
    button(&mut h, a, PointerButton::Primary, true, NONE);
    hover(&mut h, pos2(b.x, b.y + 100.0));
    key(&mut h, NONE, Key::Escape);
    button(&mut h, b, PointerButton::Primary, false, NONE);
    assert_eq!((undos(&h), read(&h)), (n + 1, p));
    settle(&mut h, 0.5);
    shot(&mut h, "uv-painted");
    h.state_mut().undo();
    h.run_steps(2);
    assert!(doc(&h).images["Canvas Image"].packed.is_empty());
}

/// A torus of `n` x `n` quads with a layout.
fn torus(n: u32) -> Session {
    let mut s = Session::new();
    let at = |i: u32, j: u32| {
        let (a, b) = (i as f32 / n as f32 * std::f32::consts::TAU, j as f32 / n as f32 * std::f32::consts::TAU);
        vec3((2.0 + b.cos()) * a.cos(), (2.0 + b.cos()) * a.sin(), b.sin())
    };
    let v: Vec<Vec3> = (0..n * n).map(|k| at(k / n, k % n)).collect();
    let mut f: Vec<[u32; 4]> = vec![];
    let mut uv: Vec<Vec2> = vec![];
    for i in 0..n {
        for j in 0..n {
            let k = |i: u32, j: u32| (i % n) * n + j % n;
            f.push([k(i, j), k(i + 1, j), k(i + 1, j + 1), k(i, j + 1)]);
            // four islands, a little wavy
            let g = (i * 2 / n, j * 2 / n);
            uv.extend([(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| {
                let p = vec2(i as f32 / n as f32, j as f32 / n as f32);
                let w = vec2((p.y * 19.0).sin(), (p.x * 23.0).cos()) * 0.012;
                p * 0.94 + w + vec2(g.0 as f32 * 0.03 + 0.015, g.1 as f32 * 0.03 + 0.015)
            }));
        }
    }
    let mut m = Mesh::from_polygons(v, &f, &[]).unwrap();
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: uv.into() }];
    *s.doc.mesh_of_mut("Cube").unwrap() = m;
    s.doc.selection.active = Some("Cube".into());
    s
}
#[test]
fn uv_loops_and_proportional() {
    let mut h = open(EditorKind::Uv, torus(16), 1000.0, 700.0);
    let start = uvs(&h);
    // Alt+click on a line takes all that go on from it: 8 in this island
    let m = doc(&h).mesh_of("Cube").unwrap().clone();
    let r = m.face_range(3 * 16 + 3);
    let (a, b) = (start[r.start], start[r.start + 1]);
    let mid = (a + b) * 0.5;
    let p = place(&h, mid.x, mid.y, false);
    key(&mut h, NONE, Key::Num2);
    click_with(&mut h, p, Modifiers::ALT);
    key(&mut h, NONE, Key::G);
    typed(&mut h, "0.01");
    key(&mut h, NONE, Key::Enter);
    let moved = |h: &H| uvs(h).iter().zip(&start).map(|(a, b)| a.x - b.x).collect::<Vec<_>>();
    // 9 points of a row, two or four corners each
    assert_eq!(moved(&h).iter().filter(|d| **d > 0.009).count(), 4 * 7 + 2 * 2);
    h.state_mut().undo();
    h.run_steps(2);
    // O: neighbours come along, the less the farther away
    key(&mut h, NONE, Key::Num1);
    let p = place(&h, a.x, a.y, false);
    click(&mut h, p);
    key(&mut h, NONE, Key::O);
    key(&mut h, NONE, Key::G);
    typed(&mut h, "0.05");
    shot(&mut h, "uv-soft");
    key(&mut h, NONE, Key::Enter);
    let d = moved(&h);
    let some = d.iter().filter(|d| **d > 0.001 && **d < 0.049).count();
    assert!((d[r.start] - 0.05).abs() < 1e-3 && some > 20 && d.iter().any(|d| *d == 0.0), "{some}");
    assert_eq!(undos(&h), 1);
}

#[test]
fn uv_pictures() {
    if std::env::var("GENGA_SHOTS").is_err() {
        return;
    }
    let mut h = open(EditorKind::Uv, torus(48), 1280.0, 720.0);
    let p = place(&h, 0.25, 0.25, false);
    hover(&mut h, p);
    key(&mut h, NONE, Key::Num4);
    click(&mut h, p);
    key(&mut h, NONE, Key::N);
    key(&mut h, Modifiers::ALT, Key::N);
    h.get_by_label("Test Grid").click();
    h.run_steps(2);
    h.get_by_label("Create").click();
    h.run_steps(2);
    settle(&mut h, 1.0);
    shot(&mut h, "uv");
    let t = std::time::Instant::now();
    h.run_steps(20);
    println!("2304 faces, still: {:.1} ms per frame", t.elapsed().as_secs_f32() * 1000.0 / 20.0);
    // dense, bad stretch, in the big window
    let mut h = open(EditorKind::Uv, torus(320), 1920.0, 1080.0);
    let p = place(&h, 0.3, 0.3, false);
    hover(&mut h, p);
    let (a, b) = (place(&h, 0.1, 0.1, false), place(&h, 0.35, 0.3, false));
    key(&mut h, NONE, Key::B);
    drag(&mut h, a, b);
    let t = std::time::Instant::now();
    key(&mut h, NONE, Key::G);
    for i in 0..10 {
        hover(&mut h, p + egui::vec2(i as f32 * 4.0, 9.0));
    }
    println!("102400 faces, moving: {:.1} ms per frame (scene evaluation included)", t.elapsed().as_secs_f32() * 1000.0 / 22.0);
    key(&mut h, NONE, Key::Enter);
    h.run_steps(3);
    let t = std::time::Instant::now();
    h.run_steps(20);
    println!("102400 faces, still: {:.1} ms per frame", t.elapsed().as_secs_f32() * 1000.0 / 20.0);
    shot(&mut h, "uv-dense");
}

// ---------------------------------------------------------------- sequencer

fn scratch() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("genga-editors-{}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}
/// A mono 16-bit WAV: bursts, one every half second.
fn beats(name: &str, seconds: f32) -> std::path::PathBuf {
    let rate = 16_000u32;
    let data: Vec<u8> = (0..(seconds * rate as f32) as u32).flat_map(|i| {
        let t = i as f32 / rate as f32;
        let v = (t * 220.0 * std::f32::consts::TAU).sin() * (-(t % 0.5) * 9.0).exp() * 0.9 + (t * 90.0).sin() * 0.05;
        ((v * 32000.0) as i16).to_le_bytes()
    }).collect();
    let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    b.extend(16u32.to_le_bytes());
    [1u16, 1].iter().for_each(|v| b.extend(v.to_le_bytes()));
    [rate, rate * 2].iter().for_each(|v| b.extend(v.to_le_bytes()));
    [2u16, 16].iter().for_each(|v| b.extend(v.to_le_bytes()));
    b.extend(b"data");
    b.extend((data.len() as u32).to_le_bytes());
    b.extend(data);
    let p = scratch().join(name);
    std::fs::write(&p, b).unwrap();
    p
}
fn strips(h: &H) -> &Vec<Strip> {
    &doc(h).scene.strips
}
fn seq_text(name: &str, channel: u32, a: f32, b: f32, t: TextStrip) -> Strip {
    Strip { name: name.into(), channel, frame_start: a, frame_end: b, mute: false, fade_in: 0.0, fade_out: 0.0, key: None, grade: None, kind: StripKind::Text(t) }
}
/// Middle of a channel, as world height: rows of 38 below the cameras row, `n` channels.
fn row(n: u32, channel: u32) -> f32 {
    24.0 + (n - channel) as f32 * 38.0 + 26.0
}

#[test]
fn sequencer_move_trim_split_fade() {
    let mut s = Session::new();
    s.doc.scene_mut().frame_end = 200;
    let t = |t: &str| TextStrip { text: t.into(), ..Default::default() };
    s.doc.scene_mut().strips = vec![seq_text("One", 1, 20.0, 60.0, t("Hello there")), seq_text("Two", 2, 100.0, 140.0, t("Second"))];
    let mut h = open(EditorKind::Sequencer, s, 1280.0, 720.0);
    let spans = |h: &H| strips(h).iter().map(|s| (s.frame_start, s.frame_end, s.channel)).collect::<Vec<_>>();
    // move by ten frames; far from anything that attracts
    let (a, b) = (place(&h, 40.0, row(4, 1), true), place(&h, 50.0, row(4, 1), true));
    drag(&mut h, a, b);
    assert_eq!(spans(&h), [(30.0, 70.0, 1), (100.0, 140.0, 2)]);
    assert_eq!(undos(&h), 1, "a drag is one step");
    // to another channel, and snapping to the end of the other strip
    let (a, b) = (place(&h, 50.0, row(4, 1), true), place(&h, 80.6, row(4, 3), true));
    drag(&mut h, a, b);
    assert_eq!(spans(&h)[0], (60.0, 100.0, 3), "end at the start of the other one");
    // onto the other strip: goes to the next free channel
    let (a, b) = (place(&h, 80.0, row(4, 3), true), place(&h, 110.0, row(4, 2), true));
    drag(&mut h, a, b);
    assert_eq!(spans(&h)[0].2, 3);
    // trim the end of the second one
    let (a, b) = (place(&h, 140.0, row(4, 2), true) + egui::vec2(-2.0, 0.0), place(&h, 165.0, row(4, 2), true));
    drag(&mut h, a, b);
    assert_eq!(spans(&h)[1], (100.0, 165.0, 2));
    // a fade: drag the corner
    let (a, b) = (place(&h, 100.0, row(4, 2) - 23.0, true) + egui::vec2(9.0, 0.0), place(&h, 112.0, row(4, 2) - 23.0, true) + egui::vec2(9.0, 0.0));
    drag(&mut h, a, b);
    assert_eq!(strips(&h)[1].fade_in, 12.0);
    // split at the playhead
    h.state_mut().set_frame(150.0);
    let p = place(&h, 130.0, row(4, 2), true);
    click(&mut h, p);
    key(&mut h, NONE, Key::K);
    assert_eq!(strips(&h).len(), 3);
    assert_eq!((spans(&h)[1], spans(&h)[2]), ((100.0, 150.0, 2), (150.0, 165.0, 2)));
    // G with a typed amount, for the new half
    key(&mut h, NONE, Key::G);
    typed(&mut h, "7");
    key(&mut h, NONE, Key::Enter);
    assert_eq!(spans(&h)[2], (157.0, 172.0, 2));
    // copy, paste at the playhead, delete
    let text = copied(&mut h);
    h.event(Event::Paste(text));
    h.run_steps(3);
    assert_eq!((strips(&h).len(), spans(&h)[3].0), (4, 150.0));
    key(&mut h, NONE, Key::X);
    assert_eq!(strips(&h).len(), 3);
    key(&mut h, NONE, Key::A);
    key(&mut h, NONE, Key::H);
    assert!(strips(&h).iter().all(|s| s.mute));
    // Shift+D, Escape: nothing is left behind
    let n = undos(&h);
    key(&mut h, SHIFT, Key::D);
    hover(&mut h, pos2(900.0, 600.0));
    assert_eq!(strips(&h).len(), 6);
    key(&mut h, NONE, Key::Escape);
    assert_eq!((strips(&h).len(), undos(&h)), (3, n));
}

#[test]
fn sequencer_files_and_list() {
    let mut s = Session::new();
    s.doc.scene_mut().frame_end = 200;
    let mut h = open(EditorKind::Sequencer, s, 1280.0, 720.0);
    // a sound falls onto the time line
    let p = place(&h, 50.0, row(4, 1), true);
    hover(&mut h, p);
    let id = h.state().layout.areas()[0].id;
    genga_gui::layout::with_editor(h.state_mut(), id, |e, _| e.load(&json!({ "drop": beats("beat.wav", 3.0) })));
    h.run_steps(3);
    let s = strips(&h)[0].clone();
    assert_eq!((s.frame_start, s.frame_end, s.channel), (50.0, 122.0, 1), "3 seconds at 24 frames");
    assert_eq!((undos(&h), doc(&h).sounds.len()), (1, 1));
    // the volume line
    let y = |v: f32| egui::remap(v, 0.0..=2.0, 38.0 - 3.5..=1.5 + 17.0);
    let top = 24.0 + 3.0 * 38.0;
    let (a, b) = (place(&h, 80.0, top + y(1.0), true), place(&h, 80.0, top + y(1.0), true) - egui::vec2(0.0, 4.0));
    drag(&mut h, a, b);
    let StripKind::Sound { volume, .. } = strips(&h)[0].kind else { panic!() };
    assert!((volume - 1.5).abs() < 0.02, "{volume}");
    // cutting off the first second skips it
    let (a, b) = (place(&h, 50.0, row(4, 1), true) + egui::vec2(2.0, 0.0), place(&h, 74.0, row(4, 1), true) + egui::vec2(2.0, 0.0));
    drag(&mut h, a, b);
    let StripKind::Sound { offset, .. } = strips(&h)[0].kind else { panic!() };
    assert_eq!((strips(&h)[0].frame_start, offset), (74.0, 1.0));
    // a subtitle from the list, its text typed there
    h.get_by_label("Subtitle list").click();
    h.run_steps(3);
    h.get_by_label("Add a subtitle at the playhead").click();
    h.run_steps(4);
    assert!(h.query_by_label("Subtitle New subtitle").is_some());
    assert_eq!(strips(&h).len(), 2);
}

/// The film for the pictures: 40 seconds with everything in it.
fn film() -> Session {
    let mut s = Session::new();
    let (music, voice) = (beats("Song.wav", 40.0), beats("Voice.wav", 6.0));
    s.doc.scene_mut().frame_end = 960;
    s.doc.scene_mut().frame_current = 402.0;
    s.doc.add_sound("Song", Sound { filepath: music.to_string_lossy().into(), ..Default::default() });
    s.doc.add_sound("Voice", Sound { filepath: voice.to_string_lossy().into(), ..Default::default() });
    let png = scratch().join("logo.png");
    image::RgbaImage::from_fn(320, 180, |x, y| image::Rgba([(x * 255 / 320) as u8, (y * 255 / 180) as u8, 160, 255])).save(&png).unwrap();
    s.call("image.add", json!({ "path": png })).unwrap();
    let mut l = vec![];
    let sound = |name: &str, v: f32, speech: bool, offset: f32| StripKind::Sound { sound: name.into(), volume: v, pan: 0.0, offset, pitch: 1.0, repeat: false, duck: if speech { 0.0 } else { 0.6 }, speech };
    l.push(Strip { fade_in: 30.0, fade_out: 60.0, key: None, grade: None, kind: sound("Song", 0.7, false, 0.0), ..seq_text("Song", 1, 1.0, 961.0, Default::default()) });
    for i in 0..5 {
        l.push(Strip { kind: sound("Voice", 1.2, true, i as f32 * 0.4), ..seq_text(&format!("Voice {i}"), 2, 60.0 + i as f32 * 170.0, 170.0 + i as f32 * 170.0, Default::default()) });
    }
    let lines = ["The harbour was quiet that morning.", "Nobody had seen the lights go out.", "Then the first ship came back,\nwithout a crew.", "We should not be here.", "Listen. Do you hear it too?", "It is only the wind.", "No. The wind does not count.", "Run!", "", "It ended as it had begun: in silence."];
    for (i, t) in lines.iter().enumerate().filter(|l| !l.1.is_empty()) {
        let a = 50.0 + i as f32 * 88.0;
        l.push(seq_text(&format!("Subtitle {i}"), 3, a, a + 74.0, TextStrip { text: t.to_string(), speaker: if i % 3 == 0 { "Mara".into() } else { String::new() }, ..Default::default() }));
    }
    l.push(Strip { fade_in: 14.0, fade_out: 14.0, ..seq_text("Title", 4, 1.0, 72.0, TextStrip { text: "THE LAST HARBOUR".into(), style: TextStyle::Title, size: 0.13, ..Default::default() }) });
    l.push(Strip { fade_in: 8.0, fade_out: 8.0, ..seq_text("Name", 4, 380.0, 470.0, TextStrip { text: "Mara Venn, pilot".into(), style: TextStyle::LowerThird, size: 0.055, box_color: [0.0, 0.0, 0.0, 0.7], outline: 0.0, ..Default::default() }) });
    l.push(Strip { kind: StripKind::Image { image: "logo".into(), location: [0.86, 0.84], scale: 0.2, opacity: 0.9 }, ..seq_text("Logo", 5, 300.0, 520.0, Default::default()) });
    l.push(Strip { kind: StripKind::Effect { effect: ScreenEffect::Flash, strength: 1.0, color: [1.0; 4], center: [0.5; 2], seed: 0, step: 2 }, ..seq_text("Flash", 5, 666.0, 680.0, Default::default()) });
    l.push(Strip { mute: true, kind: StripKind::Effect { effect: ScreenEffect::OldFilm, strength: 0.6, color: [1.0; 4], center: [0.5; 2], seed: 3, step: 2 }, ..seq_text("Old Film", 5, 700.0, 860.0, Default::default()) });
    l.push(Strip { fade_in: 40.0, kind: StripKind::Color { color: [0.0, 0.0, 0.0, 1.0], opacity: 1.0 }, ..seq_text("To Black", 5, 890.0, 961.0, Default::default()) });
    s.doc.scene_mut().strips = l;
    for (i, (f, c)) in [(1.0, "Camera"), (180.0, "Close"), (380.0, "Camera"), (560.0, "Crane"), (700.0, "Close")].iter().enumerate() {
        if !s.doc.objects.contains_key(*c) {
            let o = (*s.doc.objects["Camera"]).clone();
            s.doc.add_object(c, o);
        }
        s.doc.scene_mut().markers.push(Marker { name: format!("Shot {i}"), frame: *f, camera: Some(c.to_string()) });
    }
    s.doc.scene_mut().markers.push(Marker { name: "Beat drop".into(), frame: 666.0, camera: None });
    s
}
#[test]
fn sequencer_pictures() {
    if std::env::var("GENGA_SHOTS").is_err() {
        return;
    }
    for (name, w, hh) in [("film-1280", 1280.0, 720.0), ("film-1920", 1920.0, 1080.0)] {
        let mut h = open(EditorKind::Sequencer, film(), w, hh);
        h.get_by_label("Subtitle list").click();
        h.run_steps(3);
        let p = place(&h, 420.0, 24.0 + 2.0 * 38.0 + 26.0, true);
        click(&mut h, p);
        if w > 1500.0 {
            key(&mut h, NONE, Key::N);
        }
        settle(&mut h, 4.0);
        shot(&mut h, name);
    }
}

/// `GENGA_TIME=1`: how long a frame takes with thousands of things in each editor.
#[test]
fn speed() {
    if std::env::var("GENGA_TIME").is_err() {
        return;
    }
    let time = |name: &str, h: &mut H, moving: bool| {
        let c = canvas(h).center();
        hover(h, c);
        let t = std::time::Instant::now();
        for i in 0..20 {
            h.event(Event::PointerMoved(c + egui::vec2(i as f32 * 3.0, (i % 5) as f32 * 4.0)));
            h.step();
        }
        println!("{name}, {}: {:.1} ms per frame", if moving { "moving all" } else { "mouse moves" }, t.elapsed().as_secs_f32() * 50.0);
    };
    let both = |name: &str, kind: EditorKind, s: Session| {
        let mut h = open(kind, s, 1920.0, 1080.0);
        time(name, &mut h, false);
        let c = canvas(&h).center();
        hover(&mut h, c);
        key(&mut h, NONE, Key::A);
        key(&mut h, NONE, Key::G);
        time(name, &mut h, true);
        key(&mut h, NONE, Key::Escape);
    };
    let mut s = plain();
    let t = &mut s.doc.materials.get_mut("M").map(std::sync::Arc::make_mut).unwrap().node_tree;
    let mut last = String::new();
    for i in 0..1000 {
        let n = t.add(genga_core::Node::new(["ShaderNodeTexNoise", "ShaderNodeMath", "ShaderNodeValToRGB", "ShaderNodeMix"][i % 4]).unwrap().at((i % 40) as f32 * 260.0, (i / 40) as f32 * -420.0));
        if i % 40 > 0 {
            let (o, k) = ([ "Result", "Fac", "Value", "Color"][i % 4], ["Vector", "Value", "Fac", "Factor"][i % 4]);
            let _ = t.link(&last, o, &n, k);
        }
        last = n;
    }
    both("1000 nodes", EditorKind::Nodes, s);
    both("60 curves with 24 keys", EditorKind::Graph, animated(7, 10, 240));
    both("630 curves with 126000 keys", EditorKind::Graph, animated(70, 1, 240));
    both("630 channels with 126000 keys", EditorKind::DopeSheet, animated(70, 1, 240));
    let mut s = Session::new();
    s.doc.scene_mut().strips = (0..5000).map(|i| seq_text(&format!("S{i}"), 1 + i % 10, (i / 10) as f32 * 40.0, (i / 10) as f32 * 40.0 + 36.0, TextStrip { text: format!("Line {i}"), ..Default::default() })).collect();
    s.doc.scene_mut().frame_end = 20_000;
    both("5000 strips", EditorKind::Sequencer, s);
    both("102400 faces", EditorKind::Uv, torus(320));
}
