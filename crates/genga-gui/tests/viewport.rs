//! The 3D view, scripted with mouse and keys off-screen; numbers are compared in the document.
//! `GENGA_SHOTS=<folder>` keeps the pictures. Run with `GALLIUM_DRIVER=llvmpipe`.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::Harness;
use genga_core::{Quat, *};
use genga_gui::{
    App, Editor, EditorKind, json, keymap,
    viewport::{Shading, Tool, Viewport},
};
use genga_ops::Session;

struct Window {
    app: App,
    vp: Viewport,
    /// commands nobody knew
    lost: Vec<&'static str>,
}
/// What the window around the view does: keys to commands, header, view, end of a change.
impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _f: &mut eframe::Frame) {
        let typing = genga_gui::fields::is_typing(ui.ctx());
        if !typing && !self.vp.modal() {
            let contexts = keymap::Ctx::of(EditorKind::View3D, self.app.mode());
            let mut hits = vec![];
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    Event::Key { key, pressed: true, modifiers, .. } => match self.app.keymap.find(&contexts, *modifiers, *key) {
                        Some(c) => {
                            hits.push(c.id);
                            false
                        }
                        None => true,
                    },
                    _ => true,
                })
            });
            hits.into_iter().for_each(|id| self.app.command(id));
        }
        let r = ui.max_rect();
        let (head, body) = r.split_top_bottom_at_y(r.top() + 28.0);
        ui.painter().rect_filled(head, 0.0, genga_gui::theme::HEADER);
        ui.scope_builder(egui::UiBuilder::new().max_rect(head.shrink2(vec2(6.0, 2.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| self.vp.header(ui, &mut self.app));
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| self.vp.ui(ui, &mut self.app));
        for id in std::mem::take(&mut self.app.commands) {
            if !self.vp.command(id, &mut self.app) {
                self.lost.push(id);
            }
        }
        if ui.input(|i| !i.pointer.any_down()) && !typing && !self.vp.modal() {
            self.app.finish_edit();
        }
    }
}

/// Complaints of the driver, which nobody would see otherwise.
struct Complaints;
impl log::Log for Complaints {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn && m.target().starts_with("wgpu")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

struct T(Harness<'static, Window>);

impl T {
    fn new(session: Session) -> T {
        T::sized(session, 1100.0, 700.0)
    }
    fn sized(session: Session, w: f32, h: f32) -> T {
        genga_gui::prepare_display();
        let _ = log::set_logger(&Complaints).map(|_| log::set_max_level(log::LevelFilter::Warn));
        let mut h = Harness::builder().with_size([w, h]).with_accessibility_check(false).wgpu().build_eframe(|cc| {
            let mut app = App::new(session);
            app.attach(cc);
            Window { app, vp: Viewport::default(), lost: vec![] }
        });
        h.run_steps(3);
        T(h)
    }
    fn vp(&mut self) -> &mut Viewport {
        &mut self.0.state_mut().vp
    }
    fn app(&mut self) -> &mut App {
        &mut self.0.state_mut().app
    }
    fn doc(&self) -> &Doc {
        &self.0.state().app.session.doc
    }
    fn undos(&self) -> usize {
        self.0.state().app.session.undo_depth()
    }
    fn op(&mut self, op: &str, p: serde_json::Value) -> serde_json::Value {
        let r = self.app().session.call(op, p.clone()).unwrap_or_else(|e| panic!("{op} {p}: {e}")).result;
        self.wait(2);
        r
    }
    fn wait(&mut self, n: usize) {
        self.0.run_steps(n);
    }
    fn shot(&mut self, name: &str) {
        if let Ok(d) = std::env::var("GENGA_SHOTS") {
            self.wait(2);
            // a busy computer may need more than the driver's patience
            let picture = (0..10).find_map(|_| self.0.render().ok()).expect("draw");
            picture.save(format!("{d}/{name}.png")).unwrap();
        }
    }
    fn to(&mut self, p: Pos2) {
        self.0.event(Event::PointerMoved(p));
        self.0.step();
    }
    fn button(&mut self, p: Pos2, button: PointerButton, pressed: bool, m: Modifiers) {
        self.0.event(Event::ModifiersChanged(m));
        self.0.event(Event::PointerButton { pos: p, button, pressed, modifiers: m });
        self.0.event(Event::ModifiersChanged(NONE));
        self.0.step();
    }
    fn click(&mut self, p: Pos2, m: Modifiers) {
        self.to(p);
        self.button(p, PointerButton::Primary, true, m);
        self.button(p, PointerButton::Primary, false, m);
        self.wait(1);
    }
    /// Press, move over the points, let go.
    fn drag(&mut self, button: PointerButton, m: Modifiers, pts: &[Pos2]) {
        self.to(pts[0]);
        self.0.event(Event::ModifiersChanged(m));
        self.0.event(Event::PointerButton { pos: pts[0], button, pressed: true, modifiers: m });
        self.0.step();
        for w in pts.windows(2) {
            for i in 1..=4 {
                self.0.event(Event::PointerMoved(w[0].lerp(w[1], i as f32 / 4.0)));
                self.0.step();
            }
        }
        self.0.event(Event::PointerButton { pos: *pts.last().unwrap(), button, pressed: false, modifiers: m });
        self.0.event(Event::ModifiersChanged(NONE));
        self.0.step();
        self.wait(1);
    }
    fn key(&mut self, m: Modifiers, k: Key) {
        self.0.key_down_modifiers(m, k);
        self.0.step();
        self.0.key_up_modifiers(m, k);
        self.0.step();
    }
    /// Keys as they are typed: letters, digits, minus and point.
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            let k = match c {
                '\n' => Key::Enter,
                '-' => Key::Minus,
                '.' => Key::Period,
                c => Key::from_name(&c.to_uppercase().to_string()).unwrap(),
            };
            self.0.key_down(k);
            if c != '\n' {
                self.0.event(Event::Text(c.to_string()));
            }
            self.0.key_up(k);
            self.0.step();
        }
    }
    fn wheel(&mut self, n: f32) {
        self.0.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Line, source: egui::MouseWheelSource::Wheel, delta: vec2(0.0, n), modifiers: NONE, phase: egui::TouchPhase::Move });
        self.0.step();
    }
    /// Where a point of the world is on the screen.
    fn at(&mut self, p: Vec3) -> Pos2 {
        self.vp().views[0].eye.project(p).expect("in front of the eye")
    }
    fn mesh(&self, name: &str) -> &Mesh {
        self.doc().mesh(self.doc().objects[name].data.name().unwrap()).unwrap()
    }
    fn loc(&self, name: &str) -> Vec3 {
        self.doc().objects[name].location
    }
    fn size(&self, name: &str) -> Vec3 {
        let b = Aabb::from_points(self.mesh(name).positions.iter());
        b.max - b.min
    }
    fn picked(&self, name: &str) -> [usize; 3] {
        let m = self.mesh(name);
        [Domain::Point, Domain::Edge, Domain::Face].map(|d| genga_geo::select::selection(m, d).len())
    }
}

#[test]
fn start_up_scene() {
    let mut t = T::new(Session::new());
    t.shot("start");
    for (s, n) in [(Shading::Wire, "wire"), (Shading::Material, "material")] {
        t.vp().style.shading = s;
        t.shot(n);
    }
}

#[test]
fn select_and_move() {
    let mut t = T::new(Session::new());
    let c = t.at(Vec3::ZERO);
    t.click(pos2(160.0, 640.0), NONE);
    assert!(t.doc().selection.objects.is_empty(), "a click beside everything selects nothing");
    t.click(c, NONE);
    assert_eq!(t.doc().selection.active.as_deref(), Some("Cube"));
    let n = t.undos();
    // G X 2 Enter
    t.keys("gx2");
    t.shot("move");
    assert!(t.vp().modal());
    t.keys("\n");
    assert!((t.loc("Cube") - vec3(2.0, 0.0, 0.0)).length() < 1e-5, "{}", t.loc("Cube"));
    assert_eq!(t.undos(), n + 1, "one undo step");
    // cancelled moves leave nothing
    t.keys("gy5");
    t.key(NONE, Key::Escape);
    assert!((t.loc("Cube") - vec3(2.0, 0.0, 0.0)).length() < 1e-5);
    assert_eq!(t.undos(), n + 1);
    // R Z 90, S 2
    t.keys("rz90\ns2\n");
    let o = &t.doc().objects["Cube"];
    assert!((o.rotation_euler.z.to_degrees() - 90.0).abs() < 1e-3 && (o.scale - Vec3::splat(2.0)).length() < 1e-5, "{} {}", o.rotation_euler, o.scale);
    assert!(t.0.state().lost.is_empty(), "{:?}", t.0.state().lost);
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-3
}
/// Nine cubes in rows of three, 4 m apart, seen from above.
fn nine() -> T {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    for i in 0..9 {
        s.call("object.add", json!({"type": "cube", "name": format!("C{i}"), "location": [(i % 3) as f32 * 4.0 - 4.0, (i / 3) as f32 * 4.0 - 4.0, 0.0]})).unwrap();
    }
    let mut t = T::new(s);
    t.key(NONE, Key::Num7);
    t.wait(4);
    t
}

#[test]
fn boxes_circles_lassos() {
    let mut t = nine();
    t.key(ALT, Key::A);
    assert_eq!(t.doc().selection.objects.len(), 0);
    // a box around the left column, by dragging
    let (a, b) = (t.at(vec3(-6.0, -6.0, 0.0)), t.at(vec3(-2.5, 6.0, 0.0)));
    t.drag(PointerButton::Primary, NONE, &[a, b]);
    let names: Vec<&str> = t.doc().selection.objects.iter().map(|s| &**s).collect();
    assert_eq!(names, ["C0", "C3", "C6"]);
    // B, with Shift adding
    t.keys("b");
    let (a, b) = (t.at(vec3(2.5, -6.0, 0.0)), t.at(vec3(6.0, -2.0, 0.0)));
    t.drag(PointerButton::Primary, SHIFT, &[a, b]);
    assert_eq!(t.doc().selection.objects.len(), 4);
    t.shot("box");
    // circle: paints until right click
    t.key(ALT, Key::A);
    t.keys("c");
    let pts: Vec<Pos2> = [-4.0, 0.0, 4.0].map(|x| t.at(vec3(x, 0.0, 1.0))).to_vec();
    t.drag(PointerButton::Primary, NONE, &pts);
    t.shot("circle");
    t.key(NONE, Key::Escape);
    assert_eq!(t.doc().selection.objects.iter().collect::<Vec<_>>(), ["C3", "C4", "C5"]);
    // lasso around the corner
    let pts: Vec<Pos2> = [(1.5, 2.0), (6.5, 2.0), (6.5, 6.5), (1.5, 6.5), (1.5, 2.0)].map(|(x, y)| t.at(vec3(x, y, 0.0))).to_vec();
    t.drag(PointerButton::Secondary, CTRL, &pts);
    assert_eq!(t.doc().selection.objects.iter().collect::<Vec<_>>(), ["C8"]);
    t.keys("a");
    assert_eq!(t.doc().selection.objects.len(), 9);
    t.key(CTRL, Key::I);
    assert_eq!(t.doc().selection.objects.len(), 0);
}

#[test]
fn looking_around() {
    let mut t = T::new(Session::new());
    let at = t.vp().views[0].nav.target;
    let before = t.vp().views[0].nav.rot;
    t.drag(PointerButton::Middle, NONE, &[pos2(500.0, 300.0), pos2(700.0, 380.0)]);
    let n = t.vp().views[0].nav.clone();
    assert!(near(n.target, at) && n.rot.angle_between(before) > 0.3, "orbits around the target");
    let mid = t.at(at);
    assert!((mid - pos2(550.0, 364.0)).length() < 1.0, "{mid}");
    // panning takes the point under the mouse along
    let p = t.vp().views[0].eye.drag(vec2(100.0, 0.0), at);
    t.drag(PointerButton::Middle, SHIFT, &[pos2(500.0, 300.0), pos2(600.0, 300.0)]);
    let target = t.vp().views[0].nav.target;
    assert!(near(target, at - p), "{target} {}", at - p);
    // the wheel keeps what is under the mouse
    t.keys("7");
    t.wait(3);
    let m = pos2(300.0, 200.0);
    t.to(m);
    let on_floor = |t: &mut T| {
        let (o, d) = t.vp().views[0].eye.ray(m);
        o - d * (o.z / d.z)
    };
    let a = on_floor(&mut t);
    let far = t.vp().views[0].nav.dist;
    t.wheel(3.0);
    t.wait(4);
    let b = on_floor(&mut t);
    assert!((a - b).length() < 0.02 && t.vp().views[0].nav.dist < far * 0.7, "{a} {b}");
    // views by number
    for (k, m, dir) in [(Key::Num1, NONE, Vec3::Y), (Key::Num3, NONE, Vec3::NEG_X), (Key::Num7, NONE, Vec3::NEG_Z), (Key::Num1, CTRL, Vec3::NEG_Y), (Key::Num9, NONE, Vec3::Y)] {
        t.key(m, k);
        t.wait(3);
        let f = t.vp().views[0].eye.forward();
        assert!(near(f, dir), "{k:?}: {f}");
    }
    assert!(t.vp().views[0].eye.ortho, "side views are flat");
    t.shot("front");
    t.keys("5");
    t.wait(3);
    assert!(!t.vp().views[0].eye.ortho);
    t.keys("0");
    t.wait(4);
    assert!(t.vp().views[0].eye.frame.is_some());
    t.shot("camera");
    t.key(CTRL | ALT, Key::Q);
    t.wait(3);
    t.shot("quad");
    assert_eq!(t.vp().views.len(), 4);
    t.key(CTRL | ALT, Key::Q);
    // the ball at the top right turns to an axis
    t.keys("0");
    t.click(pos2(1054.0, 44.0), NONE);
    t.wait(4);
    let f = t.vp().views[0].eye.forward();
    assert!(near(f, Vec3::NEG_Z), "{f}");
}

#[test]
fn edit_a_cube() {
    let mut t = T::new(Session::new());
    let e = t.vp().views[0].eye.clone();
    t.to(e.area.center());
    t.key(NONE, Key::Tab);
    assert_eq!(t.doc().selection.mode, Mode::Edit);
    t.shot("edit");
    t.keys("3");
    t.key(ALT, Key::A);
    assert_eq!(t.picked("Cube"), [0, 0, 0]);
    // the top face, extruded by 1.5 along its normal
    let top = t.at(vec3(0.0, 0.0, 1.0));
    t.click(top, NONE);
    assert_eq!(t.picked("Cube"), [4, 4, 1]);
    let n = t.undos();
    t.keys("e1.5\n");
    assert_eq!((t.mesh("Cube").face_count(), t.mesh("Cube").vert_count()), (10, 12));
    assert!((t.size("Cube").z - 3.5).abs() < 1e-4, "{}", t.size("Cube"));
    assert_eq!(t.undos(), n + 1);
    // inset, typed
    t.keys("i0.3\n");
    assert_eq!(t.mesh("Cube").face_count(), 14);
    t.shot("extrude_inset");
    t.key(CTRL, Key::Z);
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert_eq!(t.mesh("Cube").face_count(), 6, "undone");
    // an edge, bevelled with the wheel
    t.keys("2");
    t.key(ALT, Key::A);
    let edge = t.at(vec3(1.0, 0.0, 1.0));
    t.click(edge, NONE);
    assert_eq!(t.picked("Cube")[1], 1, "the edge");
    t.key(CTRL, Key::B);
    assert!(t.vp().modal());
    t.to(edge + vec2(60.0, 0.0));
    t.wheel(1.0);
    t.wheel(1.0);
    t.shot("bevel");
    t.click(edge + vec2(60.0, 0.0), NONE);
    assert!(!t.vp().modal());
    // three strips instead of the edge
    assert_eq!(t.mesh("Cube").face_count(), 9);
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert_eq!(t.mesh("Cube").face_count(), 6, "one step");
}

#[test]
fn loop_cut_and_knife() {
    let mut t = T::new(Session::new());
    t.key(NONE, Key::Tab);
    let side = t.at(vec3(1.0, 1.0, 0.3));
    t.to(side);
    t.key(CTRL, Key::R);
    t.to(side + vec2(0.0, 2.0));
    t.wheel(1.0);
    t.wheel(1.0);
    t.shot("loop_cut");
    t.click(side + vec2(0.0, 2.0), NONE);
    assert!(t.vp().modal(), "now it slides");
    t.key(NONE, Key::Escape);
    assert!(!t.vp().modal());
    assert_eq!((t.mesh("Cube").vert_count(), t.mesh("Cube").face_count()), (8 + 12, 6 + 12), "three cuts around four sides");
    let z: std::collections::BTreeSet<i32> = t.mesh("Cube").positions.iter().map(|p| (p.z * 1000.0).round() as i32).collect();
    assert_eq!(z.into_iter().collect::<Vec<_>>(), [-1000, -500, 0, 500, 1000]);
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert_eq!(t.mesh("Cube").face_count(), 6);
    // the knife across the top, from edge to edge
    t.keys("k");
    let (a, b) = (t.at(vec3(1.0, 0.2, 1.0)), t.at(vec3(-1.0, -0.2, 1.0)));
    t.click(a, NONE);
    t.to(b);
    t.shot("knife");
    t.click(b, NONE);
    t.key(NONE, Key::Enter);
    let m = t.mesh("Cube");
    assert_eq!((m.vert_count(), m.face_count()), (10, 7), "one face cut in two");
    // with a corner inside the face
    t.key(CTRL, Key::Z);
    t.wait(2);
    t.keys("k");
    for q in [vec3(0.4, 1.0, 1.0), vec3(0.2, 0.1, 1.0), vec3(1.0, 0.0, 1.0)] {
        let q = t.at(q);
        t.click(q, NONE);
    }
    t.key(NONE, Key::Enter);
    let m = t.mesh("Cube");
    assert_eq!((m.vert_count(), m.face_count()), (11, 7), "a corner cut out");
    t.shot("knifed");
}

#[test]
fn edit_selection() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": ["Cube"]})).unwrap();
    s.call("object.add", json!({"type": "grid", "name": "G", "params": {"x_subdivisions": 10, "y_subdivisions": 10, "size": 4.0}})).unwrap();
    s.doc.selection.active = Some("G".into());
    s.doc.selection.objects = ["G".to_string()].into_iter().collect();
    let mut t = T::new(s);
    t.keys("7");
    t.wait(3);
    let c = t.at(Vec3::ZERO);
    t.to(c);
    t.key(NONE, Key::Tab);
    t.keys("2");
    t.key(ALT, Key::A);
    // a loop across the sheet
    let on = t.at(vec3(0.2, 0.0, 0.0));
    t.click(on, ALT);
    assert_eq!(t.picked("G")[1], 10);
    t.shot("loop");
    // more and less
    t.key(CTRL, Key::Plus);
    assert_eq!(t.picked("G")[2], 20);
    t.key(CTRL, Key::Minus);
    // one point, dragged with soft falloff
    t.keys("1");
    t.key(ALT, Key::A);
    t.click(c, NONE);
    assert_eq!(t.picked("G")[0], 1);
    t.keys("o");
    t.keys("gz1\n");
    let top = t.mesh("G").positions.iter().filter(|p| p.z > 1e-4).count();
    assert!(top > 5 && (t.size("G").z - 1.0).abs() < 1e-4, "{top}");
    t.key(NONE, Key::Num1);
    t.wait(3);
    t.shot("soft");
    // everything joined to the point under the mouse
    t.keys("o7");
    t.wait(3);
    t.key(ALT, Key::A);
    t.to(c + vec2(30.0, 30.0));
    t.keys("l");
    assert_eq!(t.picked("G")[0], 121);
    assert!(t.0.state().lost.is_empty(), "{:?}", t.0.state().lost);
}

#[test]
fn objects_by_keys() {
    let mut t = T::new(Session::new());
    let c = t.at(Vec3::ZERO);
    t.to(c);
    t.key(SHIFT, Key::D);
    t.keys("x3\n");
    assert_eq!(t.doc().objects.len(), 4);
    let copy = t.doc().selection.active.clone().unwrap();
    assert!(near(t.loc(&copy), vec3(3.0, 0.0, 0.0)), "{copy} {}", t.loc(&copy));
    assert_ne!(t.doc().objects[&copy].data.name(), t.doc().objects["Cube"].data.name());
    let n = t.undos();
    t.key(ALT, Key::D);
    t.keys("y3\n");
    let linked = t.doc().selection.active.clone().unwrap();
    assert_eq!(t.doc().objects[&copy].data.name(), t.doc().objects[&linked].data.name(), "shares the mesh");
    assert_eq!(t.undos(), n + 1, "duplicate and move are one step");
    t.keys("h");
    assert!(t.doc().objects[&linked].hide_viewport );
    t.key(ALT, Key::H);
    t.keys("a");
    t.keys("x");
    assert_eq!(t.doc().objects.len(), 0);
    t.shot("empty");
    // the add menu
    t.key(SHIFT, Key::A);
    t.shot("add_menu");
    assert!(t.vp().modal());
    t.key(NONE, Key::Escape);
    assert!(!t.vp().modal());
    for (m, k, name) in [(NONE, Key::Z, "pie_shading"), (NONE, Key::Backtick, "pie_view"), (SHIFT, Key::S, "pie_cursor")] {
        t.key(m, k);
        t.wait(2);
        t.shot(name);
        t.key(NONE, Key::Escape);
    }
    assert!(t.0.state().lost.is_empty(), "{:?}", t.0.state().lost);
}

#[test]
fn sculpt_a_ball() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": ["Cube"]})).unwrap();
    s.call("object.add", json!({"type": "uv_sphere", "name": "Ball", "params": {"segments": 128, "rings": 64}})).unwrap();
    s.doc.selection.active = Some("Ball".into());
    s.doc.selection.objects = ["Ball".to_string()].into_iter().collect();
    let mut t = T::new(s);
    t.key(NONE, Key::Period);
    t.wait(4);
    t.op("object.mode", json!({"mode": "SCULPT"}));
    let before = t.mesh("Ball").clone();
    let c = t.at(Vec3::ZERO);
    let n = t.undos();
    t.to(c);
    t.shot("sculpt_ring");
    t.drag(PointerButton::Primary, NONE, &[c - vec2(80.0, 0.0), c, c + vec2(60.0, 40.0)]);
    let far = |m: &Mesh| m.positions.iter().map(|p| p.length()).fold(0.0, f32::max);
    assert!(far(t.mesh("Ball")) > far(&before) + 0.01, "{}", far(t.mesh("Ball")));
    assert_eq!(t.undos(), n + 1, "one step per stroke");
    // Ctrl digs
    t.drag(PointerButton::Primary, CTRL, &[c + vec2(-60.0, 70.0), c + vec2(40.0, 90.0)]);
    let least = t.mesh("Ball").positions.iter().map(|p| p.length()).fold(9.0, f32::min);
    assert!(least < 0.99, "{least}");
    t.shot("sculpt");
    t.key(CTRL, Key::Z);
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert_eq!(t.mesh("Ball").positions.to_vec(), before.positions.to_vec());
    // F and a number: size of the brush
    t.keys("f80\n");
    t.keys("g");
    t.drag(PointerButton::Primary, NONE, &[c, c + vec2(0.0, -120.0)]);
    t.shot("grab");
    let moved = t.mesh("Ball").positions.iter().zip(before.positions.iter()).filter(|(a, b)| a.distance(**b) > 0.2).count();
    assert!(moved > 20, "{moved}");
    // colours
    t.op("object.mode", json!({"mode": "VERTEX_PAINT"}));
    t.drag(PointerButton::Primary, NONE, &[c - vec2(60.0, 0.0), c + vec2(60.0, 0.0)]);
    t.shot("paint");
    assert!(!t.mesh("Ball").colors.is_empty());
    t.op("object.mode", json!({"mode": "WEIGHT_PAINT"}));
    t.drag(PointerButton::Primary, NONE, &[c - vec2(60.0, 0.0), c + vec2(60.0, 0.0)]);
    t.shot("weights");
}

/// Patterns, layers, levels and face groups in the sculpt panel.
#[test]
fn sculpt_with_patterns_and_layers() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": ["Cube"]})).unwrap();
    s.call("object.add", json!({"type": "uv_sphere", "name": "Ball", "params": {"segments": 256, "rings": 128}})).unwrap();
    s.doc.selection.active = Some("Ball".into());
    s.doc.selection.objects = ["Ball".to_string()].into_iter().collect();
    let mut t = T::sized(s, 1100.0, 1200.0);
    t.key(NONE, Key::Period);
    t.op("object.mode", json!({"mode": "SCULPT"}));
    t.vp().sidebar = true;
    t.vp().tab = genga_gui::viewport::panels::Tab::Tool;
    t.vp().brush.symmetry = [false; 3];
    t.wait(40);
    let c = t.at(Vec3::ZERO);
    let plain = t.mesh("Ball").positions.to_vec();
    let moved = |t: &T| t.mesh("Ball").positions.iter().zip(&plain).filter(|(a, b)| a.distance(**b) > 1e-4).count();
    // a print goes along with the mouse and stays where it is let go: once, one step
    let n = t.undos();
    let Window { app, vp, .. } = t.0.state_mut();
    vp.take_pattern(app, Some("bolt"));
    t.drag(PointerButton::Primary, NONE, &[c - vec2(90.0, 0.0), c, c + vec2(70.0, 0.0)]);
    let once = moved(&t);
    assert!(once > 100 && t.undos() == n + 1, "{once}");
    t.shot("sculpt_bolt");
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert_eq!(moved(&t), 0);
    t.drag(PointerButton::Primary, NONE, &[c + vec2(70.0, 0.0), c + vec2(70.5, 0.0)]);
    assert!((moved(&t) as i32 - once as i32).abs() < once as i32 / 5, "the way there left nothing behind");
    // a new layer: the strokes go there, the mesh stays
    let before = t.mesh("Ball").positions.clone();
    t.op("mesh.shape_key", json!({"name": "Scales", "action": "add", "value": 1}));
    t.vp().brush.layer = Some("Scales".into());
    let Window { app, vp, .. } = t.0.state_mut();
    vp.take_pattern(app, Some("scales"));
    t.drag(PointerButton::Primary, NONE, &[c - vec2(90.0, 60.0), c, c + vec2(60.0, -60.0)]);
    let full = t.mesh("Ball").shape_keys[1].positions.clone();
    assert!(t.mesh("Ball").positions == before && full != before);
    t.shot("sculpt_layer");
    // turned down it is half as high, and a stroke on the mesh itself changes the mesh
    t.op("mesh.shape_key", json!({"name": "Scales", "value": 0.5}));
    t.vp().brush.layer = None;
    t.drag(PointerButton::Primary, NONE, &[c + vec2(0.0, 80.0), c + vec2(60.0, 80.0)]);
    let m = t.mesh("Ball");
    assert!(m.positions != before && m.shape_keys[1].positions != full, "layers ride on the mesh");
    let lift = |k: &[Vec3], b: &[Vec3]| k.iter().zip(b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
    assert!((lift(&m.shape_keys[1].positions, &m.positions) - lift(&full, &before)).abs() < 1e-3);
    // groups in colours, levels
    t.op("mesh.face_groups", json!({"select": {"side": "top"}}));
    t.vp().brush.show_groups = true;
    t.vp().brush.within = true;
    t.shot("sculpt_groups");
    assert!(t.vp().brush.show_groups);
    t.op("mesh.levels", json!({"action": "add"}));
    t.shot("sculpt_levels");
    // a mask can be taken back
    t.vp().brush.show_groups = false;
    t.vp().brush.pattern = None;
    t.vp().brush.kind = genga_geo::sculpt::Kind::Mask;
    t.drag(PointerButton::Primary, NONE, &[c - vec2(60.0, 0.0), c + vec2(60.0, 0.0)]);
    let masked = |t: &T| t.mesh("Ball").attributes.iter().any(|a| a.name == genga_geo::sculpt::MASK);
    assert!(masked(&t));
    t.key(CTRL, Key::Z);
    t.wait(2);
    assert!(!masked(&t));
    t.vp().brush.kind = genga_geo::sculpt::Kind::Inflate;
    t.drag(PointerButton::Primary, NONE, &[c, c + vec2(5.0, 0.0)]);
    assert!(!masked(&t), "the mask does not come back with the next stroke");
}

/// A room full of things: every overlay and shading.
fn busy() -> Session {
    let mut s = Session::new();
    let mut op = |op: &str, p: serde_json::Value| s.call(op, p.clone()).map(|r| r.result).map_err(|e| eprintln!("{op} {p}: {e}")).ok();
    op("object.delete", json!({"objects": "*"}));
    op("object.add", json!({"type": "plane", "name": "Floor", "size": 14, "color": "#8a8f98"}));
    for (i, (ty, c)) in [("uv_sphere", "#d9483b"), ("torus", "#e8a13a"), ("monkey", "#58a55c"), ("cylinder", "#3f7fd1"), ("cone", "#8a5fc7"), ("rounded_box", "#cfd3d8")].iter().enumerate() {
        op("object.add", json!({"type": ty, "name": format!("Thing{i}"), "location": [i as f32 * 2.4 - 6.0, (i % 2) as f32 * 2.0, 1.0], "color": c, "smooth": true}));
    }
    for (i, l) in ["POINT", "SUN", "SPOT", "AREA"].iter().enumerate() {
        op("light.add", json!({"type": l, "name": l, "location": [i as f32 * 3.0 - 5.0, -3.5, 4.0], "rotation": [25, 0, 10]}));
    }
    op("camera.add", json!({"name": "Cam", "location": [9.0, -9.0, 5.0], "target": [0, 0, 1]}));
    let d = &mut s.doc;
    d.scene_mut().camera = Some("Cam".into());
    for (i, k) in [EmptyDisplay::PlainAxes, EmptyDisplay::Arrows, EmptyDisplay::SingleArrow, EmptyDisplay::Circle, EmptyDisplay::Cube, EmptyDisplay::Sphere, EmptyDisplay::Cone].into_iter().enumerate() {
        let mut o = Object { empty_display_type: k, empty_display_size: 0.6, location: vec3(i as f32 * 1.8 - 5.5, 4.5, 0.6), ..Default::default() };
        o.parent = (i > 0).then(|| "Empty0".into());
        if i > 0 {
            o.location = vec3(i as f32 * 1.8, 0.0, 0.0);
        }
        d.objects.insert(format!("Empty{i}"), o.into());
    }
    s
}

#[test]
fn everything_at_once() {
    let mut t = T::new(busy());
    t.shot("busy_solid");
    t.op("object.select", json!({"objects": ["Thing1", "Thing2", "Thing3", "SPOT"]}));
    t.vp().overlays.names = true;
    t.vp().overlays.stats = true;
    t.shot("busy_selected");
    t.vp().overlays.names = false;
    t.vp().style.shading = Shading::Material;
    t.shot("busy_material");
    t.vp().style.shading = Shading::Solid;
    t.vp().style.xray = true;
    t.shot("busy_xray");
    t.vp().style.xray = false;
    t.vp().style.shadow = true;
    t.vp().style.cavity = true;
    t.vp().overlays.wireframe = true;
    t.shot("busy_shadow_cavity_wire");
    t.keys("0");
    t.wait(4);
    t.vp().overlays.thirds = true;
    t.vp().overlays.safe_areas = true;
    t.shot("busy_camera");
}

#[test]
fn gizmos() {
    let mut t = T::new(Session::new());
    let c = t.at(Vec3::ZERO);
    let k = t.vp().views[0].eye.point_size(Vec3::ZERO);
    t.vp().tool = Tool::Move;
    t.shot("gizmo_move");
    // the arrow of X, 100 points to its side
    let a = t.at(Vec3::X * 70.0 * k);
    let d = (a - c).normalized();
    t.to(a);
    t.shot("gizmo_hot");
    t.drag(PointerButton::Primary, NONE, &[a, a + d * 100.0]);
    let l = t.loc("Cube");
    assert!(l.x > 0.8 && l.y.abs() < 1e-5 && l.z.abs() < 1e-5, "{l}");
    t.key(CTRL, Key::Z);
    // the square between X and Y keeps the height
    let q = t.at((Vec3::X + Vec3::Y) * 36.0 * k);
    t.drag(PointerButton::Primary, NONE, &[q, q + vec2(50.0, 20.0)]);
    let l = t.loc("Cube");
    assert!(l.z.abs() < 1e-5 && l.x.abs() > 0.05 && l.y.abs() > 0.05, "{l}");
    t.key(CTRL, Key::Z);
    // the blue ring turns around Z
    t.vp().tool = Tool::Rotate;
    t.wait(1);
    t.shot("gizmo_rotate");
    let dir = |a: f32| vec3(a.cos(), a.sin(), 0.0) * 82.0 * k;
    let v = t.vp().views[0].eye.to_viewer(Vec3::ZERO);
    let front = v.y.atan2(v.x);
    let pts: Vec<Pos2> = (0..=4).map(|i| t.at(dir(front + i as f32 * 0.1))).collect();
    t.drag(PointerButton::Primary, NONE, &pts);
    let r = t.doc().objects["Cube"].rotation_euler;
    assert!((r.z - 0.4).abs() < 0.03 && r.x.abs() < 1e-4 && r.y.abs() < 1e-4, "{r}");
    t.key(CTRL, Key::Z);
    t.vp().tool = Tool::Scale;
    t.wait(1);
    t.shot("gizmo_scale");
    let z = t.at(Vec3::Z * 82.0 * k);
    t.drag(PointerButton::Primary, NONE, &[z, z + (z - c)]);
    let s = t.doc().objects["Cube"].scale;
    assert!((s.z - 2.0).abs() < 0.1 && s.x == 1.0 && s.y == 1.0, "{s}");
    t.vp().tool = Tool::Transform;
    t.shot("gizmo_all");
}

#[test]
fn snapping() {
    let mut t = nine();
    t.op("object.select", json!({"objects": ["C4"]}));
    // Ctrl: whole steps
    let c = t.at(Vec3::ZERO);
    t.to(c);
    t.keys("g");
    let to = t.at(vec3(1.13, 0.1, 0.0));
    t.0.event(Event::ModifiersChanged(CTRL));
    t.to(to);
    let l = t.loc("C4");
    t.0.event(Event::ModifiersChanged(NONE));
    assert!(near(l, l.round()) && l.x >= 1.0, "{l}");
    t.key(NONE, Key::Escape);
    assert!(near(t.loc("C4"), Vec3::ZERO));
    // to the corner of a neighbour
    let tool = &mut t.app().session.doc.scene_mut().tool;
    tool.use_snap = true;
    tool.snap_element = SnapElement::Vertex;
    t.to(c);
    t.keys("g");
    let corner = t.at(vec3(3.0, 3.0, 1.0));
    t.to(corner + vec2(4.0, 3.0));
    t.shot("snap_vertex");
    t.click(corner + vec2(4.0, 3.0), NONE);
    // the nearest corner of the cube lands on it
    let l = t.loc("C4");
    let hit = (0..8).any(|i| near(l + vec3((i & 1) as f32 * 2.0 - 1.0, (i >> 1 & 1) as f32 * 2.0 - 1.0, (i >> 2) as f32 * 2.0 - 1.0), vec3(3.0, 3.0, 1.0)));
    assert!(hit, "{l}");
}

/// A chain of bones: spine, head, two arms.
fn with_bones() -> Session {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    let bone = |p: Option<&str>, a: Vec3, b: Vec3| Bone { parent: p.map(|s| s.to_string()), head: a, tail: b, use_connect: p.is_some_and(|p| p == "Spine" || p == "Arm.L"), ..Default::default() };
    let mut a = Armature::default();
    for (n, b) in [
        ("Hips", bone(None, vec3(0.0, 0.0, 1.0), vec3(0.0, 0.0, 1.2))),
        ("Spine", bone(Some("Hips"), vec3(0.0, 0.0, 1.2), vec3(0.0, 0.0, 1.7))),
        ("Head", bone(Some("Spine"), vec3(0.0, 0.0, 1.7), vec3(0.0, 0.0, 2.0))),
        ("Arm.L", bone(Some("Hips"), vec3(0.2, 0.0, 1.6), vec3(0.6, 0.0, 1.5))),
        ("Hand.L", bone(Some("Arm.L"), vec3(0.6, 0.0, 1.5), vec3(0.95, 0.0, 1.45))),
        ("Arm.R", bone(Some("Hips"), vec3(-0.2, 0.0, 1.6), vec3(-0.6, 0.0, 1.5))),
    ] {
        a.bones.insert(n.into(), b);
    }
    let d = &mut s.doc;
    d.armatures.insert("Rig".into(), a.into());
    d.objects.insert("Rig".into(), Object::new(ObjectData::Armature("Rig".into())).into());
    d.selection.active = Some("Rig".into());
    d.selection.objects = ["Rig".to_string()].into_iter().collect();
    s
}

#[test]
fn bones() {
    let mut t = T::new(with_bones());
    t.shot("rig_object");
    t.key(CTRL, Key::Tab);
    t.shot("mode_pie");
    t.key(NONE, Key::Escape);
    t.op("object.mode", json!({"mode": "POSE"}));
    let head = t.at(vec3(0.0, 0.0, 1.85));
    t.click(head, NONE);
    assert_eq!(t.doc().selection.active_bone.as_deref(), Some("Head"));
    t.keys("rx30\n");
    let q = t.doc().objects["Rig"].pose.bones["Head"].rotation();
    let (axis, angle) = q.to_axis_angle();
    assert!((angle.to_degrees() - 30.0).abs() < 0.1, "{axis} {}", angle.to_degrees());
    t.shot("rig_pose");
    t.key(ALT, Key::R);
    assert!(t.doc().objects["Rig"].pose.bones["Head"].rotation().angle_between(Quat::IDENTITY) < 1e-4);
    t.vp().overlays.sticks = true;
    t.vp().overlays.bone_names = true;
    t.shot("rig_sticks");
    t.vp().overlays.sticks = false;
    t.vp().overlays.bone_names = false;
    // edit mode: the tip of the hand, extruded
    t.key(NONE, Key::Tab);
    t.key(NONE, Key::Tab);
    assert_eq!(t.doc().selection.mode, Mode::Edit);
    t.key(ALT, Key::A);
    let tip = t.at(vec3(0.95, 0.0, 1.45));
    t.click(tip, NONE);
    t.keys("ex0.3\n");
    let a = &t.doc().armatures["Rig"];
    assert_eq!(a.bones.len(), 7);
    let b = a.bones.last().unwrap().1;
    assert!(near(b.tail - b.head, vec3(0.3, 0.0, 0.0)) && b.parent.as_deref() == Some("Hand.L"), "{b:?}");
    t.shot("rig_edit");
}

#[test]
fn curves() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    let p = |x: f32, z: f32| CurvePoint { co: vec3(x, 0.0, z), handle_left: vec3(x - 0.5, 0.0, z), handle_right: vec3(x + 0.5, 0.0, z), handle_left_type: HandleType::Aligned, handle_right_type: HandleType::Aligned, ..Default::default() };
    let c = Curve { splines: vec![Spline { points: vec![p(-1.5, 0.0), p(0.0, 1.0), p(1.5, 0.0)], ..Default::default() }], ..Default::default() };
    s.doc.curves.insert("Path".into(), c.into());
    s.doc.objects.insert("Path".into(), Object::new(ObjectData::Curve("Path".into())).into());
    s.doc.selection.active = Some("Path".into());
    s.doc.selection.objects = ["Path".to_string()].into_iter().collect();
    let mut t = T::new(s);
    t.keys("1");
    t.wait(3);
    t.key(NONE, Key::Tab);
    assert_eq!(t.doc().selection.mode, Mode::Edit);
    let mid = t.at(vec3(0.0, 0.0, 1.0));
    t.click(mid, NONE);
    t.shot("curve");
    t.keys("gz0.5\n");
    let pt = t.doc().curves["Path"].splines[0].points[1].clone();
    assert!(near(pt.co, vec3(0.0, 0.0, 1.5)) && near(pt.handle_left, vec3(-0.5, 0.0, 1.5)), "{pt:?}");
    // a handle takes the other one along
    let h = t.at(vec3(0.5, 0.0, 1.5));
    t.click(h, NONE);
    t.keys("gz0.5\n");
    let pt = t.doc().curves["Path"].splines[0].points[1].clone();
    assert!(near(pt.handle_right, vec3(0.5, 0.0, 2.0)) && pt.handle_left.z < 1.2, "{pt:?}");
    // a new point at the end
    let end = t.at(vec3(1.5, 0.0, 0.0));
    t.click(end, NONE);
    t.keys("ex1\n");
    assert_eq!(t.doc().curves["Path"].splines[0].points.len(), 4);
    t.shot("curve_edit");
}

#[test]
fn mesh_tools() {
    let mut t = T::new(Session::new());
    t.key(NONE, Key::Tab);
    let undo_all = |t: &mut T| {
        for _ in 0..20 {
            if t.mesh("Cube").face_count() == 6 && t.mesh("Cube").vert_count() == 8 && t.size("Cube") == Vec3::splat(2.0) {
                break;
            }
            t.key(CTRL, Key::Z);
        }
        t.wait(2);
        assert_eq!(t.mesh("Cube").face_count(), 6);
    };
    let top = t.at(vec3(0.0, 0.0, 1.0));
    // delete a face, fill the hole again
    t.keys("3");
    t.key(ALT, Key::A);
    t.click(top, NONE);
    t.keys("x");
    t.shot("delete_menu");
    t.keys("f");
    assert_eq!((t.mesh("Cube").face_count(), t.mesh("Cube").vert_count()), (5, 8), "face deleted");
    t.keys("2");
    let edge = t.at(vec3(1.0, 0.0, 1.0));
    t.click(edge, ALT);
    t.keys("f");
    assert_eq!(t.mesh("Cube").face_count(), 6, "hole filled");
    undo_all(&mut t);
    // shrink / fatten
    t.keys("3a");
    t.key(ALT, Key::S);
    t.keys("0.5\n");
    let s = t.size("Cube");
    assert!((s.x - 2.0 - 1.0 / 3f32.sqrt()).abs() < 0.01 || (s.x - 3.0).abs() < 0.01, "{s}");
    undo_all(&mut t);
    // the top becomes one point
    t.keys("3");
    t.key(ALT, Key::A);
    t.click(top, NONE);
    t.keys("m");
    t.shot("merge_menu");
    t.keys("c");
    assert_eq!((t.mesh("Cube").vert_count(), t.mesh("Cube").face_count()), (5, 5), "a pyramid");
    undo_all(&mut t);
    // an edge slides along its neighbours
    t.keys("2");
    t.key(ALT, Key::A);
    let e = t.at(vec3(1.0, 0.0, 1.0));
    t.click(e, NONE);
    t.keys("gg0.5\n");
    let moved: Vec<Vec3> = t.mesh("Cube").positions.iter().filter(|p| p.abs() != Vec3::ONE).copied().collect();
    assert_eq!(moved.len(), 2, "{moved:?}");
    assert!(moved.iter().all(|p| p.x.abs() < 1e-4 && p.z == 1.0 || p.z.abs() < 1e-4 && p.x == 1.0), "{moved:?}");
    undo_all(&mut t);
    // hide, show, separate
    t.keys("3");
    t.key(ALT, Key::A);
    t.click(top, NONE);
    t.keys("h");
    t.shot("hidden");
    t.key(ALT, Key::H);
    assert_eq!(t.picked("Cube")[2], 1, "shown parts are selected");
    t.key(SHIFT, Key::D);
    t.keys("z2\n");
    assert_eq!(t.mesh("Cube").face_count(), 7);
    undo_all(&mut t);
    // smooth subdivision through the menu, bridge, bisect
    t.keys("3a");
    t.key(NONE, Key::W);
    t.shot("context_menu");
    t.key(NONE, Key::Escape);
    let _ = undo_all;
}

#[test]
fn panels_and_menus() {
    let mut t = T::sized(busy(), 1400.0, 800.0);
    t.op("object.select", json!({"objects": ["Thing3"]}));
    t.keys("n");
    assert!(t.vp().sidebar);
    t.shot("sidebar_item");
    t.click(pos2(159.0, 14.0), NONE);
    t.shot("menu_view");
    t.key(NONE, Key::Escape);
    t.click(pos2(310.0, 14.0), NONE);
    t.shot("menu_object");
    t.key(NONE, Key::Escape);
    t.click(pos2(1220.0, 14.0), NONE);
    t.shot("popover_overlays");
    t.key(NONE, Key::Escape);
    t.click(pos2(1382.0, 14.0), NONE);
    t.shot("popover_shading");
}

/// Lengths are metres of the scene, also in an object that is turned, stretched or mirrored, and the
/// operator that runs at the end gives what the mouse showed.
#[test]
fn sizes_in_the_scene() {
    let mut t = T::new(Session::new());
    t.op("object.transform", json!({"objects": ["Cube"], "scale": [2.0, -1.0, 0.5], "rotation": [0, 0, 30]}));
    t.key(NONE, Key::Tab);
    t.keys("3");
    t.key(ALT, Key::A);
    let top = t.at(vec3(0.0, 0.0, 0.5));
    t.click(top, NONE);
    assert_eq!(t.picked("Cube")[2], 1);
    t.keys("e1\n");
    assert!((t.size("Cube").z - 4.0).abs() < 1e-4, "1 m is 2 of its own: {}", t.size("Cube"));
    let log = |t: &mut T| t.app().log.back().map(|l| l.op.clone()).unwrap_or_default();
    assert_eq!(log(&mut t), "mesh.extrude");
    t.keys("i0.25\n");
    assert_eq!(log(&mut t), "mesh.inset");
    let m = t.mesh("Cube").clone();
    let f = genga_geo::select::selection(&m, Domain::Face)[0] as usize;
    let b = Aabb::from_points(m.face_verts(f).iter().map(|v| &m.positions[*v as usize]));
    // 4 m by 2 m, a quarter less on every side
    let size = (b.max - b.min) * vec3(2.0, 1.0, 0.5);
    assert!((size.x - 3.5).abs() < 1e-3 && (size.y - 1.5).abs() < 1e-3, "{size}");
    t.keys("2");
    t.key(ALT, Key::A);
    let e = t.at(vec3(0.0, 0.0, 0.0));
    t.to(e);
    t.key(CTRL, Key::R);
    t.to(e + vec2(0.0, 1.0));
    t.click(e, NONE);
    t.key(NONE, Key::Enter);
    assert_eq!(log(&mut t), "mesh.loop_cut");
    t.key(SHIFT, Key::D);
    t.keys("x1\n");
    assert_eq!(log(&mut t), "mesh.duplicate");
    t.shot("scaled");
}

/// Rendered shading: the picture comes from the render thread, the overlays stay sharp on top.
#[test]
fn rendered() {
    let mut t = T::sized(busy(), 900.0, 600.0);
    t.op("object.select", json!({"objects": ["Thing2"]}));
    t.vp().style.shading = Shading::Rendered;
    let begin = std::time::Instant::now();
    while t.vp().views[0].picture.is_none() && begin.elapsed().as_secs() < 60 {
        t.wait(1);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(t.vp().views[0].picture.is_some(), "a picture within a minute");
    std::thread::sleep(std::time::Duration::from_secs(4));
    t.wait(3);
    t.shot("rendered");
}

/// The view inside the real window, with the keys going through it.
#[test]
fn whole_window() {
    genga_gui::prepare_display();
    let mut h = Harness::builder().with_size([1500.0, 900.0]).with_accessibility_check(false).wgpu().build_eframe(|cc| {
        let mut a = App::new(busy());
        a.attach(cc);
        a.layout.go("Layout");
        a
    });
    h.run_steps(4);
    h.event(Event::PointerMoved(pos2(600.0, 400.0)));
    h.run_steps(2);
    let n = h.state().session.undo_depth();
    h.state_mut().session.call("object.select", json!({"objects": ["Thing5"]})).unwrap();
    h.run_steps(2);
    let was = h.state().session.doc.objects["Thing5"].location;
    for k in [Key::G, Key::Z, Key::Num2] {
        h.key_down(k);
        if k == Key::Num2 {
            h.event(Event::Text("2".into()));
        }
        h.key_up(k);
        h.run_steps(1);
    }
    if let Ok(d) = std::env::var("GENGA_SHOTS") {
        h.render().unwrap().save(format!("{d}/window.png")).unwrap();
    }
    // undo has to wait for the tool
    h.key_press_modifiers(CTRL, Key::Z);
    h.run_steps(1);
    h.key_down(Key::Enter);
    h.run_steps(2);
    let now = h.state().session.doc.objects["Thing5"].location;
    assert!(near(now - was, Vec3::Z * 2.0), "{was} {now}");
    assert_eq!(h.state().session.undo_depth(), n + 2, "select and move");
    h.key_press_modifiers(CTRL, Key::Z);
    h.run_steps(2);
    assert!(near(h.state().session.doc.objects["Thing5"].location, was), "undone");
}

/// Narrow areas and sharp screens.
#[test]
fn small_and_sharp() {
    let mut t = T::sized(busy(), 420.0, 330.0);
    t.keys("n");
    t.vp().tool = Tool::Move;
    t.op("object.select", json!({"objects": ["Thing3"]}));
    t.shot("small");
    genga_gui::prepare_display();
    let mut h = Harness::builder().with_size([700.0, 450.0]).with_pixels_per_point(2.0).with_accessibility_check(false).wgpu().build_eframe(|cc| {
        let mut app = App::new(busy());
        app.attach(cc);
        Window { app, vp: Viewport::default(), lost: vec![] }
    });
    h.run_steps(3);
    let mut t = T(h);
    t.vp().tool = Tool::Move;
    t.op("object.select", json!({"objects": ["Thing3"]}));
    t.shot("sharp");
}

/// Reference pictures, force fields, motion paths, measurements, local view.
#[test]
fn more_overlays() {
    let mut s = busy();
    let mut img = image::RgbaImage::new(64, 32);
    img.enumerate_pixels_mut().for_each(|(x, y, p)| *p = image::Rgba(if (x / 8 + y / 8) % 2 == 0 { [255, 180, 40, 255] } else { [30, 60, 160, 255] }));
    let path = std::env::temp_dir().join(format!("genga-ref-{}.png", std::process::id()));
    img.save(&path).unwrap();
    s.call("image.add", json!({"path": path, "name": "Ref"})).unwrap();
    let d = &mut s.doc;
    let mut o = Object { location: vec3(0.0, 6.5, 2.0), rotation_euler: vec3(1.5708, 0.0, 0.0), empty_display_size: 5.0, ..Default::default() };
    o.props.insert("reference_image".into(), json!({"image": "Ref", "alpha": 0.8, "scale": 5.0}));
    d.objects.insert("Picture".into(), o.into());
    d.object_mut("Empty4").unwrap().force_field = Some(Default::default());
    let mut a = Action::default();
    for (f, x) in [(1.0f32, -6.0), (15.0, 0.0), (30.0, 3.0)] {
        a.key("location", f, &[x, (f - 15.0).abs() * 0.2, 1.0], Interpolation::Bezier);
    }
    d.actions.insert("Walk".into(), a.into());
    d.object_mut("Thing0").unwrap().animation.action = Some("Walk".into());
    let mut t = T::new(s);
    t.op("object.select", json!({"objects": ["Thing0", "Thing3"]}));
    t.vp().overlays.paths = true;
    t.vp().overlays.measures = true;
    t.vp().overlays.axis_z = true;
    for _ in 0..8 {
        t.wait(4);
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    t.shot("overlays_more");
    std::fs::remove_file(&path).ok();
    t.vp().overlays.face_orientation = true;
    t.vp().overlays.normals = true;
    t.keys("/");
    t.wait(5);
    t.shot("local_view");
}

/// A figure: hands go where the mouse pulls them, keys make a path.
#[test]
fn a_figure() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    s.call("armature.add", json!({"preset": "human", "name": "Rig"})).unwrap();
    let mut t = T::new(s);
    t.keys("1.");
    t.wait(20);
    t.op("object.mode", json!({"mode": "POSE"}));
    let joint = |t: &mut T, b: &str| {
        let e = t.app().session.eval();
        let o = &e.objects["Rig"];
        let a = t.doc().objects["Rig"].data.name().unwrap().to_string();
        let i = t.doc().armatures[&a].bones.get_index_of(b).unwrap();
        o.matrix_world.transform_point3(o.bones[i].translation.into())
    };
    let names: Vec<String> = t.doc().armatures.values().next().unwrap().bones.keys().cloned().collect();
    let hand = names.iter().find(|n| n.to_lowercase().starts_with("lefthand") || n.to_lowercase().contains("hand") && n.to_lowercase().contains('l')).unwrap().clone();
    let foot = names.iter().find(|n| n.to_lowercase().contains("foot")).unwrap().clone();
    let toe = joint(&mut t, &foot);
    let was = joint(&mut t, &hand);
    t.op("object.mode", json!({"mode": "POSE"}));
    let doc = &mut t.app().session.doc;
    (doc.selection.active_bone, doc.selection.bones) = (Some(hand.clone()), [hand.clone()].into_iter().collect());
    t.wait(2);
    let from = t.at(was);
    t.to(from);
    t.keys("g");
    let to = t.at(was + vec3(-0.15, 0.0, 0.2));
    t.to(to);
    t.shot("figure_reach");
    t.click(to, NONE);
    let now = joint(&mut t, &hand);
    assert!((now - was - vec3(-0.15, 0.0, 0.2)).with_y(0.0).length() < 0.01, "{was} {now}");
    assert!(near(joint(&mut t, &foot), toe), "the rest stands still");
    // keys, then the object walks
    t.keys("i");
    assert!(t.doc().actions.values().any(|a| a.fcurves.iter().any(|c| c.data_path.contains(&hand))), "keyed");
    t.op("object.mode", json!({"mode": "OBJECT"}));
    for (f, x) in [(1, 0.0), (20, 1.0), (40, 0.5)] {
        t.op("anim.key", json!({"objects": ["Rig"], "path": "location", "frame": f, "value": [x, x * x, 0.0]}));
    }
    t.vp().overlays.paths = true;
    for _ in 0..6 {
        t.wait(3);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    t.keys("7");
    t.wait(20);
    t.keys(".");
    t.wait(20);
    t.shot("figure_path");
}

/// 80,000 faces in edit mode: what a box takes, and the look.
#[test]
fn a_dense_mesh() {
    let mut s = Session::new();
    s.call("object.delete", json!({"objects": "*"})).unwrap();
    s.call("object.add", json!({"type": "uv_sphere", "name": "Ball", "params": {"segments": 400, "rings": 200}})).unwrap();
    let mut t = T::new(s);
    t.keys("1");
    t.wait(20);
    t.key(NONE, Key::Tab);
    t.keys("3");
    t.key(ALT, Key::A);
    let (a, b) = (t.at(vec3(-0.5, -1.0, 0.0)), t.at(vec3(0.5, -1.0, 0.6)));
    t.drag(PointerButton::Primary, NONE, &[a, b]);
    // faces of the near side with their middle in the box: a quarter turn holds 100 x 200 of them
    let want = {
        let m = t.mesh("Ball");
        (0..m.face_count()).filter(|f| { let c = m.face_center(*f); c.y < 0.0 && c.x.abs() < 0.5 && c.z > 0.0 && c.z < 0.6 }).count() as i64
    };
    let got = t.picked("Ball")[2] as i64;
    assert!((got - want).abs() < want / 20, "{got} of {want}");
    t.shot("dense");
    for _ in 0..12 {
        t.wheel(1.0);
    }
    t.wait(20);
    t.shot("dense_near");
}

/// Every command that the keymap sends to a 3D view is known there, in the mode it belongs to.
#[test]
fn every_command_is_answered() {
    use genga_gui::keymap::{Ctx, Run};
    let list: Vec<(Ctx, &str)> = App::new(Session::new()).keymap.iter().filter(|c| matches!(c.run, Run::Editor)).map(|c| (c.ctx, c.id)).collect();
    let mut deaf = vec![];
    for (ctx, id) in list {
        let modes: &[&str] = match ctx {
            Ctx::View3D | Ctx::Object => &["OBJECT"],
            Ctx::Edit => &["EDIT"],
            Ctx::Pose => &["POSE"],
            Ctx::Sculpt => &["SCULPT"],
            Ctx::Paint => &["WEIGHT_PAINT", "VERTEX_PAINT"],
            _ => continue,
        };
        for mode in modes {
            let mut t = T::new(if *mode == "POSE" { with_bones() } else { Session::new() });
            t.op("object.mode", json!({"mode": mode}));
            let middle = pos2(550.0, 350.0);
            t.to(middle);
            let w = t.0.state_mut();
            if !w.vp.command(id, &mut w.app) {
                deaf.push(format!("{ctx:?} {id}"));
            }
            t.wait(2);
        }
    }
    assert!(deaf.is_empty(), "not answered: {deaf:?}");
}

/// The view follows what an agent builds until the person turns it, and finds the content of a new scene.
#[test]
fn follows_the_agent() {
    let mut t = T::new(Session::new());
    fn agent(t: &mut T, op: &str, p: serde_json::Value) {
        t.app().session.call(op, p).unwrap();
        t.app().news += 1;
        t.wait(60);
    }
    let look = |t: &mut T| (t.vp().views[0].goal().target, t.vp().views[0].goal().dist);
    let start = look(&mut t);
    t.op("object.add", json!({"type": "cube", "location": [30, 0, 0]}));
    t.wait(10);
    assert_eq!(look(&mut t), start, "the person's own work moves nothing");
    agent(&mut t, "object.add", json!({"type": "cube", "name": "Tower", "location": [30, 0, 20]}));
    let (at, dist) = look(&mut t);
    assert!((at - vec3(15.0, 0.0, 10.0)).length() < 1.0 && dist > start.1 * 2.0, "{at} {dist}");
    // the person turns the view: hands off
    t.drag(PointerButton::Middle, NONE, &[pos2(500.0, 300.0), pos2(560.0, 330.0)]);
    let mine = look(&mut t);
    agent(&mut t, "object.add", json!({"type": "cube", "name": "Far", "location": [300, 0, 0]}));
    assert_eq!(look(&mut t), mine);
    // everything goes, something else comes
    agent(&mut t, "object.delete", json!({"objects": "*"}));
    agent(&mut t, "object.add", json!({"type": "cube", "name": "Cup", "size": 0.1, "location": [0, 5, 0]}));
    let (at, dist) = look(&mut t);
    assert!((at - vec3(0.0, 5.0, 0.0)).length() < 0.01 && dist < 1.0, "{at} {dist}");
    // and `view.show` turns it
    agent(&mut t, "view.show", json!({"direction": "top", "shading": "material"}));
    let up = t.vp().views[0].goal().rot * Vec3::Z;
    assert!(up.z > 0.999 && t.vp().style.shading == Shading::Material, "{up}");
}
