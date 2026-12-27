//! A real agent connection to the window: the live link, one undo step per call, pictures after a
//! change, background renders. Alone in its file because it sets the folders of the process.

use egui_kittest::Harness;
use genga_agent::live::Client;
use genga_core::json;
use genga_gui::{App, EditorKind};
use genga_ops::Session;
use std::{sync::mpsc, time::{Duration, Instant}};

#[test]
fn an_agent_works_in_the_window() {
    let dir = std::env::temp_dir().join(format!("genga-gui-agent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: the only test of this program, no other thread yet
    unsafe {
        std::env::set_var("XDG_DATA_HOME", &dir);
        std::env::set_var("XDG_CACHE_HOME", &dir);
    }
    genga_gui::prepare_display();
    let mut h = Harness::builder().with_size([1280.0, 720.0]).with_accessibility_check(true).with_step_dt(1.0 / 60.0).wgpu().build_eframe(|cc| {
        let mut a = App::new(Session::new());
        a.attach(cc);
        a.listen();
        a.layout.go("Agent");
        a
    });
    h.run_steps(4);
    assert!(h.state().agent.listening(), "{:?}", h.state().agent.failed);
    if !dir.join("genga/live.json").exists() {
        println!("skipped: this copy has only the placeholder of genga-agent");
        return;
    }
    assert!(h.state().layout.area_for(&[EditorKind::Log]).is_some());

    // the agent is another thread, as another program would be
    let (tx, rx) = mpsc::channel();
    let out = dir.join("still.png");
    let path = out.clone();
    let agent = std::thread::spawn(move || {
        let mut c = Client::connect("Claude Code").expect("connect");
        let mut call = |tool: &str, p| {
            let r = c.call(tool, p).map(|a| (a.text, a.images.len())).map_err(|e| e.to_string());
            tx.send((tool.to_string(), r)).unwrap();
        };
        call("genga_run", json!({ "ops": [{ "op": "object.add", "type": "cube", "name": "House", "size": [2, 2, 2], "location": [0, 0, 1] }, { "op": "object.add", "type": "sphere", "name": "Sun", "location": [0, 0, 4] }], "look": true }));
        call("genga_scene", json!({}));
        call("genga_run", json!({ "ops": [{ "op": "object.move", "objects": "Hous" }] }));
        call("genga_run", json!({ "ops": [{ "op": "version.vary", "recipe": "Rock", "count": 2 }] }));
        call("genga_run", json!({ "ops": [{ "op": "version.pick", "number": 2, "location": [6, 0, 0] }] }));
        call("genga_render", json!({ "path": path, "samples": 4, "width": 160, "height": 90 }));
    });
    let mut got = vec![];
    let start = Instant::now();
    while (got.len() < 6 || h.state().agent.busy().is_some()) && start.elapsed() < Duration::from_secs(120) {
        got.extend(rx.try_iter());
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    agent.join().unwrap();
    h.run_steps(4);
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().expect("draw").save(format!("{d}/agent-live.png")).unwrap();
    }
    for (t, r) in &got {
        println!("{t}: {r:?}");
    }
    let a = h.state();
    assert!(a.session.doc.objects.contains_key("House") && a.session.doc.objects.contains_key("Sun"));
    assert_eq!(got[0].1.as_ref().unwrap().1, 1, "a picture after the change");
    assert!(got[1].1.as_ref().unwrap().0.contains("House"));
    assert!(got[2].1.is_err(), "a wrong name is an error");
    assert!(got[3].1.is_ok() && got[4].1.is_ok(), "variants, made on a copy, can be picked: {:?}", &got[3..5]);
    assert!(a.session.doc.objects.contains_key("Rock"));
    assert!(got[5].1.is_ok(), "{:?}", got[5]);
    let (steps, _) = a.session.history();
    assert_eq!(steps.len(), 2, "one call is one step: {steps:?}");
    assert!(steps[0].contains("Claude Code"), "{steps:?}");
    assert_eq!(a.agent.calls.len(), 6);
    let still = &a.agent.calls[5];
    println!("still: {} {} {}", still.failed, still.text, still.images.len());
    // the user takes it all back with one Ctrl+Z
    h.state_mut().undo();
    h.state_mut().undo();
    h.run_steps(2);
    assert!(!h.state().session.doc.objects.contains_key("House"));
    let _ = std::fs::remove_dir_all(&dir);
}
