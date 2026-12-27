//! How fast the 3D view is: draws off-screen, prints milliseconds.
//! `cargo run --release -p genga-gui --example view_bench [name...]` (`GALLIUM_DRIVER=llvmpipe` for the processor)

use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::Harness;
use egui_wgpu::{RenderState, wgpu};
use genga_core::*;
use genga_gui::{
    App, Editor, json,
    viewport::{Shading, Viewport, gpu::Gpu},
};
use genga_ops::Session;
use std::time::Instant;

struct Window {
    app: App,
    vp: Viewport,
    rs: RenderState,
}
impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        self.vp.ui(ui, &mut self.app);
        if ui.input(|i| !i.pointer.any_down()) && !self.vp.modal() {
            self.app.finish_edit();
        }
    }
}
type H = Harness<'static, Window>;

fn open(s: Session) -> H {
    genga_gui::prepare_display();
    let mut h: H = Harness::builder().with_size([1920.0, 1080.0]).with_accessibility_check(false).wgpu().build_eframe(|cc| {
        let mut app = App::new(s);
        app.attach(cc);
        Window { app, vp: Viewport::default(), rs: cc.wgpu_render_state.clone().unwrap() }
    });
    h.run_steps(3);
    draw(&mut h);
    h
}
/// Draw the newest frame: milliseconds until the driver has it (with uploads), and what the card needs for one.
fn draw(h: &mut H) -> (f64, f64) {
    let w = h.state();
    let Some(f) = w.vp.views[0].frame.clone() else { return (0.0, 0.0) };
    let (d, q) = (&w.rs.device, &w.rs.queue);
    let mut r = w.rs.renderer.write();
    let g = r.callback_resources.get_mut::<Gpu>().unwrap();
    let mut one = || {
        // the same picture again would cost nothing
        let f = std::sync::Arc::new((*f).clone());
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        g.draw(d, q, &mut enc, &f);
        q.submit([enc.finish()]);
    };
    let t = Instant::now();
    one();
    let send = t.elapsed();
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    // waiting is only as exact as the clock of the system, so ten together
    let t = Instant::now();
    (0..10).for_each(|_| one());
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    (send.as_secs_f64() * 1e3, t.elapsed().as_secs_f64() * 1e2)
}
/// Milliseconds this thread really worked: right on a busy computer too.
fn worked() -> f64 {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    s.split(' ').next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0) / 1e6
}
/// Run `f` before every frame; prints the middle and the worst times.
fn frames(h: &mut H, name: &str, n: usize, mut f: impl FnMut(&mut H, usize)) {
    let (mut a, mut b, mut c) = (vec![], vec![], vec![]);
    let mut own = 0.0;
    for i in 0..n {
        let (t, w) = (Instant::now(), worked());
        f(h, i);
        h.step();
        own += worked() - w;
        let ui = t.elapsed().as_secs_f64() * 1e3;
        let (send, card) = draw(h);
        a.push(ui + send);
        b.push(card);
        c.push((ui + send).max(card));
    }
    let mid = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], *v.last().unwrap())
    };
    let ((a, a2), (b, _), (c, _)) = (mid(&mut a), mid(&mut b), mid(&mut c));
    let r = h.state().rs.renderer.read();
    let s = r.callback_resources.get::<Gpu>().unwrap().stats;
    println!("{name:<44} {:5.0} fps   processor {a:6.1} ms (worst {a2:6.1}, main thread {:.1})   card {b:6.2} ms   {:.1} M triangles, {} draws", 1000.0 / c, own / n as f64, s.triangles as f64 / 1e6, s.draws);
}
fn turn(h: &mut H, _: usize) {
    h.state_mut().vp.views[0].nav.orbit(vec2(4.0, 1.0), None);
}
fn scene(ops: &[(&str, serde_json::Value)]) -> Session {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    for (o, p) in ops {
        s.call(o, p.clone()).unwrap();
    }
    s
}
fn ball(name: &str, n: u32, x: f32) -> (&'static str, serde_json::Value) {
    ("object.add", json!({"type": "uv_sphere", "name": name, "params": {"segments": n, "rings": n / 2}, "location": [x, 0, 0]}))
}
fn key(h: &mut H, k: Key, text: &str) {
    h.key_down(k);
    if !text.is_empty() {
        h.event(Event::Text(text.into()));
    }
    h.key_up(k);
}
fn to(h: &mut H, p: Pos2) {
    h.event(Event::PointerMoved(p));
}

fn main() {
    let want: Vec<String> = std::env::args().skip(1).collect();
    let on = |n: &str| want.is_empty() || want.iter().any(|w| n.contains(&**w));
    if on("cube") {
        let mut h = open(Session::new());
        println!("{:?}", h.state().rs.adapter.get_info());
        frames(&mut h, "start-up cube, turning", 60, turn);
        h.state_mut().vp.style.shadow = true;
        h.state_mut().vp.style.cavity = true;
        frames(&mut h, "  with shadow and cavity", 60, turn);
    }
    if on("million") {
        // 1414 x 707: a million quads would be 2 million triangles; this is 1 million polygons
        let mut h = open(scene(&[ball("Ball", 1414, 0.0)]));
        frames(&mut h, "1 M polygons (2 M triangles), turning", 60, turn);
        h.state_mut().vp.style.shading = Shading::Material;
        frames(&mut h, "  material shading", 60, turn);
        h.state_mut().vp.style.shading = Shading::Wire;
        frames(&mut h, "  wireframe", 60, turn);
        h.state_mut().vp.style.shading = Shading::Solid;
        let c = pos2(960.0, 540.0);
        to(&mut h, c);
        let t = Instant::now();
        h.state_mut().app.session.call("object.mode", json!({"mode": "EDIT"})).unwrap();
        h.step();
        println!("  into edit mode {:.0} ms", t.elapsed().as_secs_f64() * 1e3 + draw(&mut h).0);
        frames(&mut h, "  edit mode, turning", 40, turn);
        frames(&mut h, "  edit mode, clicking faces", 10, |h, i| {
            h.state_mut().app.session.doc.scene_mut().tool.mesh_select_mode = [false, false, true];
            let p = c + vec2(i as f32 * 20.0, 0.0);
            to(h, p);
            for pressed in [true, false] {
                h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
        });
        // a soft move of one place
        h.state_mut().app.session.doc.scene_mut().tool.use_proportional_edit = true;
        h.state_mut().app.session.doc.scene_mut().tool.proportional_size = 0.3;
        let app = &mut h.state_mut().app;
        app.commands.clear();
        let w = h.state_mut();
        w.vp.command("view3d.move", &mut w.app);
        frames(&mut h, "  edit mode, soft move (radius 0.3 m)", 30, |h, i| to(h, c + vec2(200.0 + i as f32 * 3.0, i as f32)));
        key(&mut h, Key::Escape, "");
        h.step();
    }
    if on("five") {
        let list: Vec<_> = (0..5).map(|i| ball(["A", "B", "C", "D", "E"][i], 1000, i as f32 * 2.2 - 4.4)).collect();
        let mut h = open(scene(&list));
        frames(&mut h, "5 M triangles in 5 meshes, turning", 60, turn);
    }
    if on("many") {
        let mut s = scene(&[("object.add", json!({"type": "uv_sphere", "name": "M", "params": {"segments": 16, "rings": 12}}))]);
        let o = s.doc.objects["M"].clone();
        for i in 0..20_000 {
            let mut o = (*o).clone();
            o.location = vec3((i % 142) as f32 * 3.0 - 210.0, (i / 142) as f32 * 3.0 - 210.0, 0.0);
            s.doc.objects.insert(format!("M{i}"), o.into());
        }
        let mut h = open(s);
        frames(&mut h, "20,000 objects, turning", 60, turn);
        h.state_mut().app.session.call("object.select", json!({"objects": "*"})).unwrap();
        frames(&mut h, "  all selected", 30, turn);
        h.state_mut().app.session.call("object.select", json!({"objects": ["M7"]})).unwrap();
        h.step();
        to(&mut h, pos2(960.0, 540.0));
        h.step();
        let w = h.state_mut();
        w.vp.command("view3d.move", &mut w.app);
        frames(&mut h, "  moving one of them", 30, |h, i| to(h, pos2(960.0 + i as f32 * 3.0, 540.0)));
    }
    if on("sculpt") {
        let mut h = open(scene(&[ball("Ball", 1000, 0.0)]));
        let t = Instant::now();
        h.state_mut().app.session.call("object.mode", json!({"mode": "SCULPT"})).unwrap();
        h.step();
        println!("  500,000 vertices into sculpt mode {:.0} ms", t.elapsed().as_secs_f64() * 1e3 + draw(&mut h).0);
        for (name, r) in [("draw", 50.0), ("draw", 150.0), ("grab", 150.0), ("smooth", 100.0)] {
            let c = pos2(860.0, 540.0);
            let w = h.state_mut();
            w.vp.brush.radius = r;
            w.vp.command(["sculpt.draw", "sculpt.grab", "sculpt.smooth"][["draw", "grab", "smooth"].iter().position(|n| *n == name).unwrap()], &mut w.app);
            to(&mut h, c);
            h.step();
            h.event(Event::PointerButton { pos: c, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            frames(&mut h, &format!("  {name}, brush of {r} points"), 40, |h, i| to(h, c + vec2(i as f32 * 5.0, (i as f32 * 0.3).sin() * 40.0)));
            h.event(Event::PointerButton { pos: c, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            h.step();
        }
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    // the driver under WSL crashes when a process ends the usual way
    std::process::exit(0);
}
