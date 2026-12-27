//! The window of the app.
//!
//! [`app::App`] owns the open document and everything the editors share. The window is split into
//! areas ([`layout`]); each shows one [`editor::Editor`]. Editors draw from `app.session.doc` and
//! change it only through operators ([`app::App::run`]) or, while dragging, through
//! [`app::App::edit`], which makes one undo step of the whole drag.

/// What the program calls itself wherever the user reads it. To rename it, change this line.
macro_rules! product { () => { "Genga" }; }
/// The name of the program, as the user sees it.
pub const NAME: &str = product!();

pub mod agent;
pub mod app;
pub mod calc;
pub mod canvas;
pub mod dialogs;
pub mod editor;
pub mod editors;
pub mod fields;
pub mod files;
pub mod flat;
pub mod forms;
pub mod icons;
pub mod jobs;
pub mod keymap;
pub mod layout;
pub mod making;
pub mod menus;
pub mod meta;
pub mod panels;
pub mod pictures;
pub mod prefs;
pub mod propedit;
pub mod search;
pub mod sound;
pub mod stage;
pub mod theme;
pub mod viewport;
pub mod widgets;
pub mod worker;

pub use app::App;
pub use editor::{Editor, EditorKind, Hint};
pub use egui;
pub use genga_core::{Error, Result, Value, json};
pub use prefs::Prefs;

/// Open the window and return when it is closed.
pub fn run(app: App) -> Result<()> {
    prepare_display();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(NAME).with_app_id(NAME.to_lowercase()).with_inner_size([1280.0, 760.0]).with_min_inner_size([640.0, 400.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(NAME, options, Box::new(move |cc| {
        // preferences, layout, copies against a crash and the door for agents exist only here:
        // tests and scripts never touch the user's folders
        let mut app = match Prefs::folder() {
            Some(home) => app.with_home(home),
            None => app,
        };
        app.files.folder = files::Keeper::cache();
        app.attach(cc);
        app.listen();
        // the front door, unless somebody came for a certain file
        if app.session.doc.path.is_none() {
            app.layout.go("Assets");
        }
        let left = app.files.folder.as_deref().map(files::Keeper::left_behind).unwrap_or_default();
        if !left.is_empty() {
            app.dialog = Some(dialogs::Dialog::Recover(left));
        }
        Ok(Box::new(app))
    }))
    .map_err(|e| Error::other(format!("cannot open the window: {e}")))
}

/// Inside WSL the graphics card is reached through Direct3D 12. Must run before the first thread
/// that draws starts.
pub fn prepare_display() {
    if std::fs::read_to_string("/proc/version").is_ok_and(|v| v.to_lowercase().contains("microsoft")) {
        for (k, v) in [("GALLIUM_DRIVER", "d3d12"), ("MESA_D3D12_DEFAULT_ADAPTER_NAME", "NVIDIA"), ("WGPU_BACKEND", "gl")] {
            if std::env::var_os(k).is_none() {
                // SAFETY: called first thing in main, before any other thread exists
                unsafe { std::env::set_var(k, v) };
            }
        }
    }
}
