//! Open the window: `cargo run -p genga-gui --example open [file.genga]`.
fn main() {
    let s = match std::env::args().nth(1) {
        Some(p) => genga_ops::Session::open(p).expect("open").0,
        None => genga_ops::Session::new(),
    };
    genga_gui::run(genga_gui::App::new(s)).expect("window");
}
