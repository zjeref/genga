//! Opening, saving, importing and exporting; the file dialog; autosave and recovery.

use crate::{app::MessageKind, dialogs::Dialog, fields, forms::Form, icons::Icon, widgets, *};
use egui::{Align2, Color32, Id, Key, Modifiers, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use genga_core::Kind;
use genga_ops::Session;
use std::{collections::HashMap, path::{Path, PathBuf}, sync::mpsc, time::{Instant, SystemTime}};

/// Starter scenes: id, name, and the operators that build them.
pub const STARTERS: &[(&str, &str, &str)] = &[
    ("general", "General", ""),
    ("empty", "Empty", ""),
    ("product", "Product Studio", r##"[
        ["object.add", {"type": "sphere", "name": "Product", "size": 1.0, "location": [0, 0, 0.5], "smooth": true}],
        ["material.add", {"name": "Product", "color": "#d9402b", "roughness": 0.25, "objects": "Product"}],
        ["object.add", {"type": "plane", "name": "Backdrop", "size": 14}],
        ["material.add", {"name": "Backdrop", "color": "#d8d8d8", "roughness": 0.9, "objects": "Backdrop"}],
        ["camera.add", {"name": "Camera", "location": [0, -5, 1.6], "target": "Product", "lens": 70, "active": true}],
        ["light.rig", {"preset": "studio", "target": "Product"}]
    ]"##),
    ("outdoor", "Outdoors", r##"[
        ["object.add", {"type": "plane", "name": "Ground", "size": 100}],
        ["material.add", {"name": "Ground", "color": "#6b7a4a", "roughness": 0.95, "objects": "Ground"}],
        ["object.add", {"type": "cube", "name": "Cube", "location": [0, 0, 1]}],
        ["camera.add", {"name": "Camera", "location": [7, -8, 3], "target": "Cube", "lens": 40, "active": true}],
        ["world.set", {"sky": true}]
    ]"##),
    ("room", "Room", r##"[
        ["object.add", {"type": "plane", "name": "Floor", "size": 5}],
        ["object.add", {"type": "cube", "name": "Back Wall", "size": [5, 0.1, 2.7], "location": [0, 2.55, 1.35]}],
        ["object.add", {"type": "cube", "name": "Left Wall", "size": [0.1, 5, 2.7], "location": [-2.55, 0, 1.35]}],
        ["material.add", {"name": "Wood Floor", "color": "#8a5a36", "roughness": 0.45, "objects": "Floor"}],
        ["material.add", {"name": "Wall", "color": "#e8e2d6", "roughness": 0.95, "objects": ["Back Wall", "Left Wall"]}],
        ["object.add", {"type": "cube", "name": "Table", "size": [1.2, 0.7, 0.75], "location": [0, 0.8, 0.375]}],
        ["camera.add", {"name": "Camera", "location": [3.4, -4.2, 1.7], "target": "Table", "lens": 28, "active": true}],
        ["light.add", {"type": "AREA", "name": "Window Light", "location": [2.4, -1.0, 2.4], "target": "Table", "energy": 220, "size": 1.6}],
        ["world.set", {"color": "#bcd0e6", "strength": 0.35}]
    ]"##),
    ("anime", "Anime Stage", r##"[
        ["object.add", {"type": "sphere", "name": "Head", "size": 1.0, "location": [0, 0, 1.2], "smooth": true}],
        ["object.add", {"type": "plane", "name": "Stage", "size": 12}],
        ["material.toon", {"objects": "Head", "color": "#ffd9c4"}],
        ["material.toon", {"objects": "Stage", "color": "#9fd18b"}],
        ["camera.add", {"name": "Camera", "location": [0, -5, 1.4], "target": "Head", "lens": 60, "active": true}],
        ["light.add", {"type": "SUN", "name": "Sun", "location": [3, -4, 6], "target": "Head", "energy": 3}],
        ["world.set", {"anime": "day"}]
    ]"##),
];

/// What happens once unsaved changes are dealt with.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Nothing,
    New(String),
    Open(PathBuf),
    Quit,
}
#[derive(Clone, Debug, PartialEq)]
pub enum FileFor {
    Open,
    SaveAs,
    SaveCopy,
    Append,
    Import,
    Export,
    OpenScript,
    SaveScript,
    /// a picture from the image viewer
    SaveImage,
    /// surroundings for the world
    Hdri,
    /// for a property: kind of file, and which property
    Property(&'static str, (Kind, String, String)),
}

/// Autosave, and what a crash left behind.
#[derive(Default)]
pub struct Keeper {
    /// `~/.cache/genga/autosave`; `None` in tests
    pub folder: Option<PathBuf>,
    last: Option<Instant>,
    revision: u64,
    /// the user said yes to closing
    leaving: bool,
    after_save: Option<Then>,
    title: String,
}
/// A document some window did not save.
pub struct Left {
    pub label: String,
    autosave: PathBuf,
    /// where it belongs
    original: Option<PathBuf>,
    note: PathBuf,
}
impl Left {
    pub fn remove(&self) {
        let _ = std::fs::remove_file(&self.autosave);
        let _ = std::fs::remove_file(&self.note);
    }
}
impl Keeper {
    pub fn cache() -> Option<PathBuf> {
        std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"))).map(|d| d.join("genga/autosave"))
    }
    fn mine(&self, ext: &str) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(format!("window-{}.{ext}", std::process::id())))
    }
    /// Copies of windows that no longer run, newest first.
    pub fn left_behind(folder: &Path) -> Vec<Left> {
        let mut out: Vec<(SystemTime, Left)> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| {
            let note = e.path();
            let pid = note.file_name()?.to_str()?.strip_prefix("window-")?.strip_suffix(".json")?.parse::<u32>().ok()?;
            // still open in another window? (after a restart the number may belong to any program)
            let program = |p: PathBuf| std::fs::read_link(p).ok()?.file_name().map(|n| n.to_string_lossy().trim_end_matches(" (deleted)").to_string());
            if pid == std::process::id() || program(format!("/proc/{pid}/exe").into()).is_some_and(|n| Some(n) == program("/proc/self/exe".into())) {
                return None;
            }
            let v: Value = std::fs::read_to_string(&note).ok()?.parse().ok()?;
            let autosave = note.with_extension("genga");
            let at = std::fs::metadata(&autosave).ok()?.modified().ok()?;
            let original = v["path"].as_str().map(PathBuf::from);
            // saved after the copy was made: nothing is lost
            if original.as_ref().and_then(|p| std::fs::metadata(p).ok()?.modified().ok()).is_some_and(|t| t > at) {
                let _ = (std::fs::remove_file(&autosave), std::fs::remove_file(&note));
                return None;
            }
            let name = original.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().to_string());
            Some((at, Left { label: format!("{name},  {}", ago(at)), autosave, original, note }))
        }).collect();
        out.sort_by_key(|l| std::cmp::Reverse(l.0));
        out.into_iter().map(|l| l.1).collect()
    }
}
/// "5 minutes ago"
pub fn ago(t: SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    let n = |n: u64, w: &str| format!("{n} {w}{} ago", if n == 1 { "" } else { "s" });
    match s {
        0..60 => "just now".into(),
        60..3600 => n(s / 60, "minute"),
        3600..86400 => n(s / 3600, "hour"),
        86400..2_592_000 => n(s / 86400, "day"),
        2_592_000..31_536_000 => n(s / 2_592_000, "month"),
        _ => n(s / 31_536_000, "year"),
    }
}

/// Something big is not needed any more (the last document, a model on the table): its memory goes back to the
/// system a little later, when the last pictures of it are gone as well.
pub(crate) fn let_go() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        genga_agent::jobs::tidy();
    });
}

impl App {
    // ---------------------------------------------------------------- documents

    /// Do it at once, or ask first when there are unsaved changes.
    fn guard(&mut self, then: Then) {
        self.finish_edit();
        if self.session.is_dirty() && self.prefs.ask_unsaved {
            self.dialog = Some(Dialog::Unsaved(then));
        } else {
            self.go_on(then);
        }
    }
    pub(crate) fn go_on(&mut self, then: Then) {
        match then {
            Then::Nothing => {}
            Then::New(s) => self.start(&s),
            Then::Open(p) => self.open_now(&p),
            Then::Quit => {
                self.files.leaving = true;
                self.egui.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    /// Save, then go on; asks for a name when there is none.
    pub(crate) fn save_then(&mut self, then: Then) {
        self.files.after_save = Some(then);
        self.save();
    }
    pub fn new_file(&mut self, starter: &str) {
        self.guard(Then::New(starter.into()));
    }
    fn start(&mut self, id: &str) {
        self.play(false);
        self.finish_edit();
        let Some((_, name, ops)) = STARTERS.iter().find(|s| s.0 == id) else { return };
        if ops.is_empty() {
            self.session.replace(if id == "empty" { genga_core::Doc::empty() } else { genga_core::Doc::startup() });
        } else {
            let mut s = Session::with(genga_core::Doc::empty());
            let list: Vec<(String, Value)> = serde_json::from_str(ops).expect("starter scene");
            for (op, p) in list {
                if let Err(e) = s.call(&op, p) {
                    self.say(MessageKind::Warning, format!("{name}: {e}"));
                }
            }
            s.doc.selection = Default::default();
            self.session.replace(s.doc);
        }
        self.fresh_document();
    }
    /// After a whole new document came in.
    fn fresh_document(&mut self) {
        self.documents += 1;
        self.adjust = None;
        self.preview = None;
        self.blocks = Default::default();
        self.files.revision = self.session.revision();
        if let (Some(a), Some(b)) = (self.files.mine("genga"), self.files.mine("json")) {
            let _ = std::fs::remove_file(a);
            let _ = std::fs::remove_file(b);
        }
        self.egui.request_repaint();
        self.egui.request_repaint_after(std::time::Duration::from_secs(1));
        let_go();
    }
    /// Open a document, or import a model as a new one.
    pub fn open_file(&mut self, p: PathBuf) {
        self.guard(Then::Open(p));
    }
    fn open_now(&mut self, p: &Path) {
        self.play(false);
        let path = std::path::absolute(p).unwrap_or_else(|_| p.into());
        if self.run("file.open", json!({ "path": path })).is_some() {
            // opening is no step to undo
            let doc = self.session.doc.clone();
            self.session.replace(doc);
            if extension(&path) == "genga" {
                self.prefs.add_recent(&path);
            }
            self.fresh_document();
            self.say(MessageKind::Info, format!("Opened {}", name_of(&path)));
        } else if !path.exists() {
            self.prefs.recent.retain(|r| *r != path);
            self.prefs.save();
        }
    }
    pub fn revert(&mut self) {
        match self.session.doc.path.clone() {
            Some(p) => self.open_file(p),
            None => self.say(MessageKind::Info, "This document was never saved"),
        }
    }
    pub fn save(&mut self) {
        match self.session.doc.path.clone() {
            Some(p) => self.save_as(&p),
            None => self.open_dialog(FileFor::SaveAs),
        }
    }
    pub fn save_as(&mut self, p: &Path) {
        self.finish_edit();
        match self.session.save(Some(p)) {
            Ok(p) => {
                self.prefs.add_recent(&p);
                self.files.revision = self.session.revision();
                if let Some(a) = self.files.mine("json") {
                    let _ = std::fs::remove_file(a);
                }
                self.say(MessageKind::Info, format!("Saved {}", name_of(&p)));
                if let Some(t) = self.files.after_save.take() {
                    self.go_on(t);
                }
            }
            Err(e) => {
                self.files.after_save = None;
                self.say(MessageKind::Error, e.to_string());
            }
        }
    }
    pub fn quit(&mut self) {
        self.guard(Then::Quit);
    }
    pub(crate) fn recover(&mut self, l: Left) {
        match genga_core::file::load(&l.autosave) {
            Ok(mut d) => {
                d.doc.path = l.original.clone();
                self.session.replace(d.doc);
                // it is not saved yet
                let before = self.session.doc.clone();
                self.session.doc.scene_mut();
                self.session.push_undo("Recover", before);
                self.fresh_document();
                self.say(MessageKind::Info, "Recovered. Save it to keep it.");
                self.files.revision = 0;
                l.remove();
            }
            Err(e) => self.say(MessageKind::Error, e.to_string()),
        }
    }

    // ---------------------------------------------------------------- every frame

    pub(crate) fn keep_files(&mut self, ui: &mut Ui) {
        // the window's title follows the document
        let t = format!("{} - {NAME}", menus::title(self));
        if t != self.files.title {
            self.egui.send_viewport_cmd(egui::ViewportCommand::Title(t.clone()));
            self.files.title = t;
        }
        if ui.input(|i| i.viewport().close_requested()) && !self.files.leaving && self.session.is_dirty() && self.prefs.ask_unsaved {
            self.egui.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Unsaved(Then::Quit));
        }
        // files dragged onto the window
        let (over, dropped) = ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if over {
            let r = ui.ctx().content_rect();
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("genga-drop")));
            p.rect(r.shrink(6.0), 8.0, theme::ACCENT.gamma_multiply(0.2), Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
            // on the asset page the field for the picture says where it goes
            if !self.layout.areas().iter().any(|a| a.kind == EditorKind::Assets) {
                p.text(r.center(), Align2::CENTER_CENTER, "Drop to open or import", theme::bold(20.0), Color32::WHITE);
            }
        }
        // G3: the video sequencer makes strips of what falls on it
        let film = self.layout.area(self.layout.hovered).filter(|a| a.kind == EditorKind::Sequencer).map(|a| a.id);
        let page = self.layout.areas().iter().find(|a| a.kind == EditorKind::Assets).map(|a| a.id);
        for p in dropped.into_iter().map(|f| f.path().to_path_buf()) {
            if let Some(a) = film {
                layout::with_editor(self, a, |e, _| e.load(&json!({ "drop": p })));
                continue;
            }
            // a picture on the asset page becomes an asset
            if let Some(a) = page.filter(|_| IMAGES.contains(&&*extension(&p)) && !matches!(&*extension(&p), "hdr" | "exr")) {
                layout::with_editor(self, a, |e, _| e.load(&json!({ "drop": p })));
                continue;
            }
            self.take_file(&p);
        }
        self.autosave();
    }
    /// What a file is for, by its extension.
    pub fn take_file(&mut self, p: &Path) {
        let (ext, path) = (extension(p), json!(p));
        match &*ext {
            "genga" => self.open_file(p.into()),
            "py" => {
                self.layout.go("Scripting");
                let id = self.layout.reveal(EditorKind::Python);
                layout::with_editor(self, id, |e, _| e.load(&json!({ "view": "both" })));
                self.open_script(p);
            }
            "srt" => drop(self.run("subtitle.load", json!({ "path": path }))),
            "hdr" | "exr" => drop(self.run("world.set", json!({ "hdri": path }))),
            e if IMAGES.contains(&e) => drop(self.run("image.add", json!({ "path": path }))),
            e if SOUNDS.contains(&e) => drop(self.run("sound.add", json!({ "path": path, "frame": self.session.doc.scene.frame_current.round() }))),
            e if genga_io::IMPORT_EXTENSIONS.contains(&e) => drop(self.run("file.import", json!({ "path": path }))),
            _ => self.say(MessageKind::Error, format!("{}: {NAME} cannot read .{ext} files. It takes .genga, {}, pictures, sounds, .srt and .py", name_of(p), genga_io::IMPORT_EXTENSIONS.join(", "))),
        }
    }
    fn autosave(&mut self) {
        let Some(folder) = self.files.folder.clone() else { return };
        let every = self.prefs.autosave_minutes * 60.0;
        let rev = self.session.revision();
        if every <= 0.0 || self.editing() || !self.session.is_dirty() || rev == self.files.revision {
            return;
        }
        let last = *self.files.last.get_or_insert_with(Instant::now);
        let left = every - last.elapsed().as_secs_f32();
        if left > 0.0 {
            self.egui.request_repaint_after(std::time::Duration::from_secs_f32(left + 0.1));
            return;
        }
        self.files.last = Some(Instant::now());
        self.files.revision = rev;
        let (Some(to), Some(note)) = (self.files.mine("genga"), self.files.mine("json")) else { return };
        // pictures with relative paths must still be found from the other folder
        let doc = self.session.doc.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&folder);
            match genga_core::file::save(&doc, &to) {
                Ok(()) => prefs::write(&note, &json!({ "path": doc.path }).to_string()),
                Err(e) => log::warn!("autosave: {e}"),
            }
        });
    }
    pub(crate) fn close_down(&mut self) {
        self.prefs.folds = widgets::folds(&self.egui);
        self.prefs.save();
        self.layout.save(&self.prefs);
        for x in ["genga", "json"] {
            if let Some(p) = self.files.mine(x) {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    // ---------------------------------------------------------------- dialogs

    pub fn open_dialog(&mut self, what: FileFor) {
        self.dialog = Some(Dialog::Files(Browser::new(what, self)));
    }
    /// Choose a file for a property.
    pub fn pick_file(&mut self, kind: &'static str, what: (Kind, String, String)) {
        self.open_dialog(FileFor::Property(kind, what));
    }
    /// Show a file or folder in the system's own program.
    pub fn open_outside(&mut self, p: &Path) {
        if self.prefs.home.is_none() {
            // a test must not start programs
            return self.say(MessageKind::Info, format!("Would open {}", p.display()));
        }
        let wsl = std::fs::read_to_string("/proc/version").is_ok_and(|v| v.to_lowercase().contains("microsoft"));
        let r = if wsl {
            let w = std::process::Command::new("wslpath").arg("-w").arg(p).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            w.and_then(|w| std::process::Command::new("explorer.exe").arg(w).spawn())
        } else {
            std::process::Command::new("xdg-open").arg(p).spawn()
        };
        if let Err(e) = r {
            self.say(MessageKind::Error, format!("cannot open {}: {e}", p.display()));
        }
    }
    pub fn open_output_folder(&mut self) {
        let p = self.session.doc.resolve_path(&self.session.doc.scene.render.filepath);
        let dir = if p.is_dir() { p } else { p.parent().map(Path::to_path_buf).unwrap_or(p) };
        if dir.is_dir() {
            self.open_outside(&dir);
        } else {
            self.say(MessageKind::Info, format!("{} does not exist yet: render something first", dir.display()));
        }
    }
    /// The dialog gave a path.
    fn chosen(&mut self, what: FileFor, p: PathBuf, options: Value) {
        if let Some(d) = p.parent() {
            self.prefs.folders.insert(what.id().into(), d.into());
            self.prefs.save();
        }
        let mut params = options.as_object().cloned().unwrap_or_default();
        params.insert("path".into(), json!(p));
        match what {
            FileFor::Open => self.open_file(p),
            FileFor::SaveAs => self.save_as(&p),
            FileFor::SaveCopy => match genga_core::file::save(&self.session.doc, &p) {
                Ok(()) => self.say_open(format!("Saved a copy: {}", name_of(&p)), "Show", p.parent().unwrap_or(&p).into()),
                Err(e) => self.say(MessageKind::Error, e.to_string()),
            },
            FileFor::Append => drop(self.run("file.append", params.into())),
            FileFor::Import if genga_io::IMPORT_EXTENSIONS.contains(&&*extension(&p)) => drop(self.run("file.import", params.into())),
            FileFor::Import => self.take_file(&p),
            FileFor::Export => {
                if self.run("file.export", params.into()).is_some() {
                    self.say_open(format!("Exported {}", name_of(&p)), "Show", p.parent().unwrap_or(&p).into());
                }
            }
            FileFor::OpenScript | FileFor::SaveScript => {
                if what == FileFor::OpenScript { self.open_script(&p) } else { self.save_script(&p) }
            }
            FileFor::SaveImage => self.save_picture(&p),
            FileFor::Hdri => drop(self.run("world.set", json!({ "hdri": p }))),
            // G3: an editor wants the path itself (`canvas::asked`)
            FileFor::Property(_, (_, name, key)) if name.is_empty() => drop(self.egui.data_mut(|d| d.insert_temp(egui::Id::unique(key), p))),
            FileFor::Property(_, (kind, name, path)) => {
                // next to the document: a short relative path, so that the folder can move
                let base = self.session.doc.base_dir();
                let short = if self.session.doc.path.is_some() { p.strip_prefix(&base).map(Path::to_path_buf).unwrap_or(p) } else { p };
                self.set_prop(widgets::Target { kind, name: &name }, &path, json!(short), "Choose File");
                self.finish_edit();
            }
        }
    }
}
pub fn extension(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
pub(crate) fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}
pub const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "tga", "bmp", "tif", "tiff", "gif", "hdr", "exr"];
pub const SOUNDS: &[&str] = &["wav", "mp3", "ogg", "flac", "m4a", "aac"];

impl FileFor {
    /// For remembering the last folder.
    fn id(&self) -> &'static str {
        match self {
            FileFor::Open | FileFor::SaveAs | FileFor::SaveCopy | FileFor::Append => "document",
            FileFor::Import => "import",
            FileFor::Export => "export",
            FileFor::OpenScript | FileFor::SaveScript => "script",
            FileFor::SaveImage => "picture",
            FileFor::Hdri => "hdri",
            FileFor::Property(k, _) => k,
        }
    }
    fn saves(&self) -> bool {
        matches!(self, FileFor::SaveAs | FileFor::SaveCopy | FileFor::Export | FileFor::SaveScript | FileFor::SaveImage)
    }
    /// Groups of file types, the first one is the start.
    fn types(&self) -> Vec<(&'static str, Vec<&'static str>)> {
        let models = genga_io::IMPORT_EXTENSIONS.to_vec();
        match self {
            FileFor::Open => vec![(concat!(product!(), " and models"), ["genga"].into_iter().chain(models.iter().copied()).collect()), (concat!(product!(), " documents"), vec!["genga"]), ("All files", vec![])],
            FileFor::SaveAs | FileFor::SaveCopy | FileFor::Append => vec![(concat!(product!(), " documents"), vec!["genga"]), ("All files", vec![])],
            FileFor::Import => vec![("Models", models.clone()), (concat!("Everything ", product!(), " reads"), models.iter().chain(IMAGES).chain(SOUNDS).chain(&["srt"]).copied().collect()), ("Pictures", IMAGES.to_vec()), ("Sounds", SOUNDS.to_vec()), ("All files", vec![])],
            FileFor::Export => vec![("Models", genga_io::EXPORT_EXTENSIONS.to_vec()), ("All files", vec![])],
            FileFor::OpenScript | FileFor::SaveScript => vec![("Python scripts", vec!["py"]), ("All files", vec![])],
            FileFor::SaveImage => vec![("Pictures", vec!["png", "jpg", "webp", "exr"]), ("All files", vec![])],
            FileFor::Hdri => vec![("Surroundings", vec!["hdr", "exr", "png", "jpg", "jpeg", "webp"]), ("All files", vec![])],
            FileFor::Property("image", _) => vec![("Pictures", IMAGES.to_vec()), ("All files", vec![])],
            FileFor::Property("sound", _) => vec![("Sounds", SOUNDS.to_vec()), ("All files", vec![])],
            FileFor::Property("font", _) => vec![("Fonts", vec!["ttf", "otf", "ttc"]), ("All files", vec![])],
            FileFor::Property(..) => vec![("All files", vec![])],
        }
    }
}

// ---------------------------------------------------------------- the dialog

#[derive(Clone)]
struct Item {
    name: String,
    path: PathBuf,
    dir: bool,
    size: u64,
    time: Option<SystemTime>,
}
enum Thumb {
    Loading,
    Bad,
    Ready(egui::TextureHandle),
}
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Name,
    Time,
    Size,
}
pub struct Browser {
    what: FileFor,
    dir: PathBuf,
    items: Vec<Item>,
    error: Option<String>,
    reading: Option<mpsc::Receiver<std::result::Result<Vec<Item>, String>>>,
    query: String,
    /// file name being saved
    name: String,
    selected: Option<PathBuf>,
    /// index into `what.types()`
    kind: usize,
    sort: Sort,
    down: bool,
    grid: bool,
    hidden: bool,
    back: Vec<PathBuf>,
    /// text of the path being typed
    typing: Option<String>,
    new_folder: Option<String>,
    places: Vec<(Icon, String, PathBuf)>,
    thumbs: HashMap<PathBuf, Thumb>,
    want: Option<mpsc::Sender<PathBuf>>,
    got: Option<mpsc::Receiver<(PathBuf, Option<egui::ColorImage>)>>,
    options: Option<Form>,
    scroll_to: bool,
}
impl Browser {
    pub fn new(what: FileFor, app: &App) -> Browser {
        let doc = &app.session.doc;
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or("/".into());
        let near = doc.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        let last = app.prefs.folders.get(what.id()).cloned();
        let dir = [if what.id() == "document" { near.clone() } else { last.clone() }, last, near.clone(), Some(home.clone())].into_iter().flatten().find(|d| d.is_dir()).unwrap_or("/".into());
        let stem = doc.path.as_ref().and_then(|p| p.file_stem()).map_or("untitled".to_string(), |n| n.to_string_lossy().to_string());
        let name = match &what {
            FileFor::SaveAs => format!("{stem}.genga"),
            FileFor::SaveCopy => format!("{stem} copy.genga"),
            FileFor::Export => format!("{stem}.glb"),
            FileFor::SaveScript => "script.py".into(),
            FileFor::SaveImage => format!("{stem}.png"),
            _ => String::new(),
        };
        let grid = matches!(what, FileFor::Property("image", _) | FileFor::Hdri);
        let options = match what {
            FileFor::Append => "file.append",
            FileFor::Import => "file.import",
            FileFor::Export => "file.export",
            _ => "",
        };
        let options = Form::new(options, json!({})).ok().map(|f| f.without("path"));
        let mut b = Browser {
            what, dir: PathBuf::new(), items: vec![], error: None, reading: None, query: String::new(), name, selected: None, kind: 0, sort: Sort::Name, down: false, grid, hidden: false, back: vec![],
            typing: None, new_folder: None, places: places(&home, near, app), thumbs: HashMap::new(), want: None, got: None, options, scroll_to: false,
        };
        b.go(dir, app);
        b.back.clear();
        b
    }
    pub fn title(&self) -> &'static str {
        match self.what {
            FileFor::Open => "Open",
            FileFor::SaveAs => "Save As",
            FileFor::SaveCopy => "Save Copy",
            FileFor::Append => concat!("Append from ", product!(), " Document"),
            FileFor::Import => "Import",
            FileFor::Export => "Export",
            FileFor::OpenScript => "Open Script",
            FileFor::SaveScript => "Save Script",
            FileFor::SaveImage => "Save Picture",
            FileFor::Hdri => "Choose the Surroundings",
            FileFor::Property("image", _) => "Choose a Picture",
            FileFor::Property("sound", _) => "Choose a Sound",
            FileFor::Property("font", _) => "Choose a Font",
            FileFor::Property(..) => "Choose a File",
        }
    }
    /// Read a folder on a thread: Windows drives can be slow.
    fn go(&mut self, dir: PathBuf, app: &App) {
        if !self.dir.as_os_str().is_empty() && dir != self.dir {
            self.back.push(self.dir.clone());
        }
        self.dir = dir.clone();
        self.items.clear();
        self.selected = None;
        self.query.clear();
        self.error = None;
        self.typing = None;
        let (tx, rx) = mpsc::channel();
        let ctx = app.egui.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(&dir));
            ctx.request_repaint();
        });
        self.reading = Some(rx);
    }
    fn types(&self) -> Vec<&'static str> {
        self.what.types().get(self.kind).map(|t| t.1.clone()).unwrap_or_default()
    }
    fn visible(&self) -> Vec<Item> {
        let types = self.types();
        let q = self.query.to_lowercase();
        let mut v: Vec<Item> = self.items.iter().filter(|i| (self.hidden || !i.name.starts_with('.')) && (q.is_empty() || i.name.to_lowercase().contains(&q)) && (i.dir || types.is_empty() || types.contains(&&*extension(&i.path)))).cloned().collect();
        v.sort_by(|a, b| {
            let o = match self.sort {
                Sort::Name => natural(&a.name).cmp(&natural(&b.name)),
                Sort::Time => b.time.cmp(&a.time),
                Sort::Size => b.size.cmp(&a.size),
            };
            b.dir.cmp(&a.dir).then(if self.down { o.reverse() } else { o })
        });
        v
    }
    fn target(&self) -> Option<PathBuf> {
        if self.what.saves() {
            let n = self.name.trim();
            if n.is_empty() || n.contains('/') {
                return None;
            }
            let p = self.dir.join(n);
            let known = self.what.types();
            let first = known[0].1[0];
            return Some(if known[0].1.contains(&&*extension(&p)) { p } else { PathBuf::from(format!("{}.{first}", p.display())) });
        }
        self.selected.clone().filter(|p| !p.is_dir())
    }

    /// False = done.
    pub fn show(&mut self, ui: &mut Ui, app: &mut App) -> bool {
        if let Some(r) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.reading = None;
            match r {
                Ok(i) => self.items = i,
                Err(e) => self.error = Some(e),
            }
        }
        self.take_thumbs(ui);
        let id = Id::unique("genga-files");
        let height = (ui.ctx().content_rect().height() - 200.0).clamp(200.0, 560.0);
        let mut go: Option<PathBuf> = None;
        let mut accept = false;
        let typing = fields::is_typing(ui.ctx());
        let items = self.visible();

        // ---- the row at the top
        let (_, bar) = ui.allocate_space(vec2(ui.available_width(), 24.0));
        let mut x = bar.left();
        let mut icon = |ui: &mut Ui, i, tip: &str, on: bool| {
            let r = Rect::from_min_size(pos2(x, bar.top()), vec2(24.0, 24.0));
            x += 25.0;
            fields::icon_at(ui, id.with(tip), r, i, tip, on).clicked()
        };
        if icon(ui, Icon::Left, "Back", false) {
            if let Some(p) = self.back.pop() {
                self.go(p, app);
                self.back.pop();
            }
        }
        if icon(ui, Icon::Up, "Parent Folder", false) || !typing && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace)) {
            go = self.dir.parent().map(Path::to_path_buf);
        }
        if icon(ui, Icon::Refresh, "Read Again", false) {
            self.go(self.dir.clone(), app);
        }
        if icon(ui, Icon::FolderPlus, "New Folder", false) {
            self.new_folder = Some("New Folder".into());
        }
        let search_w = 170.0;
        let right = bar.right() - search_w - 62.0;
        self.crumbs(ui, Rect::from_min_max(pos2(x + 4.0, bar.top()), pos2(right - 6.0, bar.bottom())), id, &mut go);
        for (k, (i, tip, on)) in [(Icon::Menu, "List", !self.grid), (Icon::Grid, "Pictures", self.grid)].into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(right + 26.0 * k as f32, bar.top()), vec2(25.0, 24.0));
            if fields::icon_at(ui, id.with(("view", k)), r, i, tip, on).clicked() {
                self.grid = k == 1;
            }
        }
        let sr = Rect::from_min_max(pos2(bar.right() - search_w, bar.top()), bar.max);
        let s = fields::search(ui, id.with("search"), sr, &mut self.query, "Search in this folder");
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            s.request_focus();
        }
        ui.add_space(6.0);

        // ---- places, files, options
        let (_, main) = ui.allocate_space(vec2(ui.available_width(), height));
        let left = main.with_max_x(main.left() + 158.0);
        let side = if self.options.is_some() && main.width() > 640.0 { 250.0 } else { 0.0 };
        let mid = Rect::from_min_max(pos2(left.right() + 8.0, main.top()), pos2(main.right() - side - if side > 0.0 { 8.0 } else { 0.0 }, main.bottom()));
        ui.painter().rect_filled(left, theme::ROUND, theme::PANEL);
        ui.painter().rect_filled(mid, theme::ROUND, theme::WELL);
        ui.scope_builder(egui::UiBuilder::new().max_rect(left.shrink(5.0)), |ui| {
            egui::ScrollArea::vertical().id_salt("places").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, label, p) in &self.places {
                    if label.is_empty() {
                        widgets::menu_line(ui);
                        continue;
                    }
                    let (rid, r) = ui.allocate_space(vec2(ui.available_width(), 22.0));
                    let resp = ui.interact(r, rid, Sense::click());
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                    if *p == self.dir || resp.hovered() {
                        ui.painter().rect_filled(r, theme::ROUND, if *p == self.dir { theme::ACCENT.gamma_multiply(0.35) } else { Color32::from_white_alpha(14) });
                    }
                    i.paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(14.0, 14.0)), theme::TEXT);
                    let g = fields::cut(ui.painter(), label, theme::font(), theme::TEXT, r.width() - 30.0);
                    ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
                    if resp.on_hover_text(p.display().to_string()).clicked() {
                        go = Some(p.clone());
                    }
                }
            });
        });
        let mut open: Option<Item> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(mid.shrink(4.0)), |ui| {
            ui.set_clip_rect(mid.intersect(ui.clip_rect()));
            if let Some(n) = &mut self.new_folder {
                let (nid, r) = ui.allocate_space(vec2(ui.available_width(), 26.0));
                Icon::FolderPlus.paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(16.0, 16.0)), theme::TEXT);
                let f = r.with_min_x(r.left() + 28.0).with_max_x(r.left() + 320.0);
                fields::well(ui, f, theme::FIELD);
                let e = ui.put(fields::line(ui, f), egui::TextEdit::singleline(n).id(nid).frame(egui::Frame::NONE.inner_margin(vec2(6.0, 0.0)))).accessible_name("Folder Name");
                if e.lost_focus() {
                    let p = self.dir.join(n.trim());
                    let make = ui.input(|i| i.key_pressed(Key::Enter)) && !n.trim().is_empty();
                    self.new_folder = None;
                    if make {
                        match std::fs::create_dir(&p) {
                            Ok(()) => go = Some(p),
                            Err(e) => self.error = Some(format!("cannot make {}: {e}", p.display())),
                        }
                    }
                } else if !e.has_focus() {
                    e.request_focus();
                    fields::select_all(ui.ctx(), nid, n);
                }
            }
            let note = match &self.error {
                Some(e) => Some((e.as_str(), theme::ERROR)),
                None if self.reading.is_some() => Some(("Reading…", theme::TEXT_DIM)),
                None if self.items.is_empty() => Some(("This folder is empty", theme::TEXT_DIM)),
                None if items.is_empty() => Some(("No files of this type here", theme::TEXT_DIM)),
                None => None,
            };
            if let Some((t, c)) = note {
                let g = ui.painter().layout(t.into(), theme::font(), c, mid.width() - 60.0);
                ui.painter().galley(mid.center() - g.size() / 2.0, g, c);
            }
            open = if self.grid { self.grid(ui, &items) } else { self.list(ui, &items) };
        });
        if side > 0.0 {
            if let Some(f) = &mut self.options {
                let r = main.with_min_x(main.right() - side);
                ui.painter().rect_filled(r, theme::ROUND, theme::PANEL);
                ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(8.0)), |ui| {
                    ui.label(egui::RichText::new("Options").font(theme::bold(theme::TEXT_SIZE)));
                    f.fields(ui, app);
                });
            }
        }

        // the parts beside each other must not move what follows
        ui.advance_cursor_after_rect(main);

        // ---- keys
        if !typing && !items.is_empty() {
            let per = if self.grid { ((mid.width() - 8.0) / CELL.x).floor().max(1.0) as i32 } else { 1 };
            let step = ui.input_mut(|i| {
                let mut n = |k, by: i32| i.count_and_consume_key(Modifiers::NONE, k) as i32 * by;
                n(Key::ArrowDown, per) + n(Key::ArrowUp, -per) + if per > 1 { n(Key::ArrowRight, 1) + n(Key::ArrowLeft, -1) } else { 0 }
            });
            if step != 0 {
                let at = items.iter().position(|i| Some(&i.path) == self.selected.as_ref());
                let to = at.map_or(0, |a| (a as i32 + step).clamp(0, items.len() as i32 - 1)) as usize;
                self.select(&items[to]);
                self.scroll_to = true;
            }
            // typing letters goes to the first file that starts with them
            let letter = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::Text(t) = e { Some(t.to_lowercase()) } else { None }));
            if let Some(hit) = letter.and_then(|l| items.iter().find(|i| i.name.to_lowercase().starts_with(&l))) {
                self.select(&hit.clone());
                self.scroll_to = true;
            }
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) && self.new_folder.is_none() && go.is_none() {
            match items.iter().find(|i| Some(&i.path) == self.selected.as_ref()) {
                Some(i) if i.dir => go = Some(i.path.clone()),
                _ => accept = !typing || self.what.saves(),
            }
        }
        if let Some(i) = open {
            if i.dir {
                go = Some(i.path);
            } else {
                self.select(&i);
                accept = true;
            }
        }

        // ---- name, type, buttons
        ui.add_space(6.0);
        let (_, row) = ui.allocate_space(vec2(ui.available_width(), 24.0));
        let kinds: Vec<(String, String)> = self.what.types().iter().enumerate().map(|(i, t)| (i.to_string(), if t.1.is_empty() { t.0.to_string() } else { format!("{} ({})", t.0, short(&t.1)) })).collect();
        let kr = row.with_min_x(row.right() - 230.0);
        if let Some(v) = fields::choice(ui, id.with("kind"), kr, &self.kind.to_string(), &kinds, "File Type", None).value {
            self.kind = v.parse().unwrap_or(0);
        }
        let exists = self.what.saves() && self.target().is_some_and(|p| p.exists());
        let nr = row.with_max_x(kr.left() - 8.0);
        if self.what.saves() {
            fields::well(ui, nr, if exists { theme::mix(theme::FIELD, theme::ERROR, 0.35) } else { theme::FIELD });
            ui.put(fields::line(ui, nr), egui::TextEdit::singleline(&mut self.name).id(id.with("name")).frame(egui::Frame::NONE.inner_margin(vec2(8.0, 0.0)))).accessible_name("File Name");
        } else {
            let t = self.selected.as_ref().map(|p| name_of(p)).unwrap_or_default();
            let g = fields::cut(ui.painter(), &t, theme::font(), theme::TEXT, nr.width());
            ui.painter().galley(pos2(nr.left() + 4.0, nr.center().y - g.size().y / 2.0), g, theme::TEXT);
        }
        let verb = match self.what {
            _ if exists => "Replace",
            FileFor::Open | FileFor::OpenScript => "Open",
            FileFor::Append => "Append",
            FileFor::Import => "Import",
            FileFor::Export => "Export",
            FileFor::Property(..) | FileFor::Hdri => "Choose",
            _ => "Save",
        };
        let target = self.target();
        match dialogs::buttons(ui, &["Cancel", verb], target.is_some()) {
            Some(0) => {
                app.files.after_save = None;
                return false;
            }
            Some(_) => accept = true,
            None => {}
        }
        if let Some(d) = go {
            self.go(d, app);
            return true;
        }
        if let (true, Some(p)) = (accept, target.or_else(|| self.target())) {
            let o = self.options.as_ref().map_or(Value::Null, |f| f.params());
            app.chosen(self.what.clone(), p, o);
            return false;
        }
        true
    }
    fn select(&mut self, i: &Item) {
        self.selected = Some(i.path.clone());
        if self.what.saves() && !i.dir {
            self.name = i.name.clone();
        }
    }
    /// The path as buttons; a click beside them lets one type it.
    fn crumbs(&mut self, ui: &mut Ui, r: Rect, id: Id, go: &mut Option<PathBuf>) {
        fields::well(ui, r, theme::FIELD);
        if let Some(t) = &mut self.typing {
            let e = ui.put(fields::line(ui, r), egui::TextEdit::singleline(t).id(id.with("path")).frame(egui::Frame::NONE.inner_margin(vec2(8.0, 0.0)))).accessible_name("Path");
            if e.lost_focus() {
                let p = to_linux(t.trim());
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    if p.is_dir() {
                        *go = Some(p);
                    } else if let (true, Some(d)) = (p.is_file(), p.parent()) {
                        *go = Some(d.into());
                    } else {
                        self.error = Some(format!("{} does not exist", p.display()));
                    }
                }
                self.typing = None;
            } else if !e.has_focus() {
                e.request_focus();
                fields::select_all(ui.ctx(), id.with("path"), t);
            }
            return;
        }
        let bg = ui.interact(r, id.with("crumbs"), Sense::click());
        bg.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Type a Path"));
        let mut parts: Vec<PathBuf> = self.dir.ancestors().map(Path::to_path_buf).collect();
        parts.reverse();
        let label = |p: &Path| p.file_name().map_or("/".into(), |n| n.to_string_lossy().to_string());
        let width = |ui: &Ui, p: &Path| ui.painter().layout_no_wrap(label(p), theme::font(), theme::TEXT).size().x + 22.0;
        // the end of the path matters most
        let mut first = 0;
        while first + 1 < parts.len() && parts[first..].iter().map(|p| width(ui, p)).sum::<f32>() > r.width() - 30.0 {
            first += 1;
        }
        let mut x = r.left() + 4.0;
        for (i, p) in parts.iter().enumerate().skip(first) {
            let w = width(ui, p) - 10.0;
            let b = Rect::from_min_max(pos2(x, r.top() + 2.0), pos2((x + w).min(r.right() - 4.0), r.bottom() - 2.0));
            let resp = ui.interact(b, id.with(("crumb", i)), Sense::click());
            let l = label(p);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &l));
            if resp.hovered() {
                ui.painter().rect_filled(b, theme::ROUND, Color32::from_white_alpha(20));
            }
            let g = fields::cut(ui.painter(), &l, theme::font(), if i + 1 == parts.len() { Color32::WHITE } else { theme::TEXT }, b.width() - 6.0);
            ui.painter().galley(pos2(b.left() + 6.0, b.center().y - g.size().y / 2.0), g, theme::TEXT);
            if i + 1 < parts.len() {
                Icon::Right.paint(ui.painter(), Rect::from_center_size(pos2(b.right() + 5.0, r.center().y), vec2(9.0, 9.0)), theme::TEXT_DIM);
            }
            if resp.clicked() {
                *go = Some(p.clone());
            }
            x += w + 10.0;
        }
        if bg.clicked() {
            self.typing = Some(self.dir.display().to_string());
        }
    }
    fn list(&mut self, ui: &mut Ui, items: &[Item]) -> Option<Item> {
        let (hid, h) = ui.allocate_space(vec2(ui.available_width(), 20.0));
        let w = h.width();
        let cols = [(Sort::Name, "Name", 0.0), (Sort::Time, "Changed", w - 200.0), (Sort::Size, "Size", w - 80.0)];
        for (i, (s, l, x)) in cols.iter().enumerate() {
            let end = cols.get(i + 1).map_or(w, |c| c.2);
            let r = Rect::from_min_max(pos2(h.left() + x, h.top()), pos2(h.left() + end, h.bottom()));
            let resp = ui.interact(r, hid.with(i), Sense::click());
            let t = format!("Sort by {l}");
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &t));
            let on = self.sort == *s;
            ui.painter().text(pos2(r.left() + if i == 0 { 26.0 } else { 4.0 }, r.center().y), Align2::LEFT_CENTER, l, egui::FontId::proportional(11.0), if on || resp.hovered() { theme::TEXT } else { theme::TEXT_DIM });
            if resp.clicked() {
                self.down = on && !self.down;
                self.sort = *s;
            }
        }
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical().id_salt(&self.dir).auto_shrink(false);
        if std::mem::take(&mut self.scroll_to) {
            if let Some(i) = items.iter().position(|i| Some(&i.path) == self.selected.as_ref()) {
                area = area.vertical_scroll_offset((i as f32 * 23.0 - ui.available_height() / 2.0).max(0.0));
            }
        }
        area.show_rows(ui, 23.0, items.len(), |ui, rows| {
            for it in &items[rows] {
                let (id, r) = ui.allocate_space(vec2(ui.available_width(), 23.0));
                let resp = self.item(ui, id, r, it);
                let p = ui.painter();
                let c = theme::TEXT;
                file_icon(it).paint(p, Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(15.0, 15.0)), if it.dir { FOLDER } else { theme::TEXT_DIM });
                let g = fields::cut(p, &it.name, theme::font(), c, r.width() - 235.0);
                p.galley(pos2(r.left() + 27.0, r.center().y - g.size().y / 2.0), g, c);
                if let Some(t) = it.time {
                    p.text(pos2(r.right() - 196.0, r.center().y), Align2::LEFT_CENTER, ago(t), egui::FontId::proportional(11.0), theme::TEXT_DIM);
                }
                if !it.dir {
                    p.text(pos2(r.right() - 76.0, r.center().y), Align2::LEFT_CENTER, menus::bytes(it.size), egui::FontId::proportional(11.0), theme::TEXT_DIM);
                }
                if resp.double_clicked() || resp.clicked() && it.dir && ui.input(|i| i.modifiers.is_none()) && self.selected.as_ref() == Some(&it.path) {
                    open = Some(it.clone());
                }
                if resp.clicked() {
                    self.select(it);
                }
            }
        });
        open
    }
    fn item(&self, ui: &mut Ui, id: Id, r: Rect, it: &Item) -> egui::Response {
        let resp = ui.interact(r, id, Sense::click());
        let on = Some(&it.path) == self.selected.as_ref();
        let n = it.name.clone();
        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &n));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, theme::ROUND, if on { theme::ACCENT.gamma_multiply(0.75) } else { Color32::from_white_alpha(12) });
        }
        resp
    }
    fn grid(&mut self, ui: &mut Ui, items: &[Item]) -> Option<Item> {
        let per = (ui.available_width() / CELL.x).floor().max(1.0) as usize;
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical().id_salt((&self.dir, 1)).auto_shrink(false);
        if std::mem::take(&mut self.scroll_to) {
            if let Some(i) = items.iter().position(|i| Some(&i.path) == self.selected.as_ref()) {
                area = area.vertical_scroll_offset(((i / per) as f32 * CELL.y - ui.available_height() / 2.0).max(0.0));
            }
        }
        area.show_rows(ui, CELL.y, items.len().div_ceil(per), |ui, rows| {
            for row in rows {
                let (id, line) = ui.allocate_space(vec2(ui.available_width(), CELL.y));
                for (k, it) in items.iter().enumerate().skip(row * per).take(per) {
                    let r = Rect::from_min_size(pos2(line.left() + (k - row * per) as f32 * CELL.x, line.top()), CELL).shrink(3.0);
                    let resp = self.item(ui, id.with(k), r, it);
                    let pic = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(r.width() - 12.0, r.height() - 28.0));
                    match self.thumb(ui, it) {
                        Some(t) => {
                            let s = t.resolution_vec2();
                            let s = s * (pic.width() / s.x).min(pic.height() / s.y).min(1.0);
                            ui.painter().image(t.id(), Rect::from_center_size(pic.center(), s), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        None => file_icon(it).paint(ui.painter(), Rect::from_center_size(pic.center(), vec2(40.0, 40.0)), if it.dir { FOLDER } else { theme::TEXT_DIM }),
                    }
                    let g = fields::cut(ui.painter(), &it.name, egui::FontId::proportional(11.0), theme::TEXT, r.width() - 8.0);
                    ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() - 18.0), g, theme::TEXT);
                    if resp.double_clicked() {
                        open = Some(it.clone());
                    }
                    if resp.clicked() {
                        self.select(it);
                    }
                    resp.on_hover_text(&it.name);
                }
            }
        });
        open
    }
    /// The small picture of a file, made on a thread the first time it is seen.
    fn thumb(&mut self, ui: &Ui, it: &Item) -> Option<egui::TextureHandle> {
        if it.dir || !IMAGES.contains(&&*extension(&it.path)) || it.size > 200_000_000 {
            return None;
        }
        match self.thumbs.get(&it.path) {
            Some(Thumb::Ready(t)) => return Some(t.clone()),
            Some(_) => return None,
            None => {}
        }
        if self.want.is_none() {
            let (tx, rx) = mpsc::channel::<PathBuf>();
            let (out, got) = mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                for p in rx {
                    // a broken picture must not take the thread down
                    let i = std::panic::catch_unwind(|| small(&p)).ok().flatten();
                    if out.send((p, i)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
            (self.want, self.got) = (Some(tx), Some(got));
        }
        self.thumbs.insert(it.path.clone(), Thumb::Loading);
        let _ = self.want.as_ref()?.send(it.path.clone());
        None
    }
    fn take_thumbs(&mut self, ui: &Ui) {
        while let Some((p, i)) = self.got.as_ref().and_then(|g| g.try_recv().ok()) {
            let t = i.map_or(Thumb::Bad, |i| Thumb::Ready(ui.ctx().load_texture(p.display().to_string(), i, egui::TextureOptions::LINEAR)));
            self.thumbs.insert(p, t);
        }
    }
}
const CELL: egui::Vec2 = vec2(122.0, 118.0);
const FOLDER: Color32 = Color32::from_rgb(0xe0, 0xb0, 0x5c);

fn small(p: &Path) -> Option<egui::ColorImage> {
    let mut r = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?;
    let mut limit = image::Limits::default();
    limit.max_alloc = Some(1 << 30);
    r.limits(limit);
    let i = r.decode().ok()?.thumbnail(220, 180).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i))
}
fn file_icon(i: &Item) -> Icon {
    let e = extension(&i.path);
    match &*e {
        _ if i.dir => Icon::Folder,
        "genga" => Icon::Scene,
        "py" => Icon::Python,
        "ttf" | "otf" | "ttc" => Icon::Font,
        "mp4" | "mkv" | "webm" | "mov" => Icon::Film,
        e if IMAGES.contains(&e) => Icon::Image,
        e if SOUNDS.contains(&e) => Icon::Sound,
        e if genga_io::IMPORT_EXTENSIONS.contains(&e) => Icon::Mesh,
        _ => Icon::File,
    }
}
fn read(dir: &Path) -> std::result::Result<Vec<Item>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    Ok(rd.flatten().filter_map(|e| {
        let path = e.path();
        // follows links
        let m = std::fs::metadata(&path).ok()?;
        Some(Item { name: e.file_name().to_string_lossy().to_string(), dir: m.is_dir(), size: m.len(), time: m.modified().ok(), path })
    }).collect())
}
fn short(t: &[&str]) -> String {
    let s = t.iter().take(4).map(|e| format!(".{e}")).collect::<Vec<_>>().join(" ");
    if t.len() > 4 { s + " …" } else { s }
}
/// "img2" before "img10"
fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = vec![];
    let mut digits = false;
    for c in s.to_lowercase().chars() {
        if out.is_empty() || c.is_ascii_digit() != digits {
            out.push((0, String::new()));
        }
        digits = c.is_ascii_digit();
        let l = out.last_mut().expect("not empty");
        match c.to_digit(10) {
            Some(d) => l.0 = l.0.saturating_mul(10).saturating_add(d as u64),
            None => l.1.push(c),
        }
    }
    out
}
/// `C:\Users\x` typed or pasted inside WSL.
pub fn to_linux(s: &str) -> PathBuf {
    let s = s.trim_matches('"');
    let b = s.as_bytes();
    if b.len() > 2 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && Path::new("/mnt/c").is_dir() {
        return PathBuf::from(format!("/mnt/{}/{}", (b[0] as char).to_ascii_lowercase(), s[3..].replace('\\', "/")));
    }
    if let Some(r) = s.strip_prefix("~/") {
        return std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(r);
    }
    s.into()
}
fn places(home: &Path, near: Option<PathBuf>, app: &App) -> Vec<(Icon, String, PathBuf)> {
    let mut out: Vec<(Icon, String, PathBuf)> = vec![];
    let line = |out: &mut Vec<(Icon, String, PathBuf)>| {
        if out.last().is_some_and(|l| !l.1.is_empty()) {
            out.push((Icon::File, String::new(), PathBuf::new()));
        }
    };
    if let Some(n) = near {
        out.push((Icon::Scene, "This Document".into(), n));
        line(&mut out);
    }
    out.push((Icon::Home, "Home".into(), home.into()));
    // the Windows side
    let users = Path::new("/mnt/c/Users");
    for u in std::fs::read_dir(users).into_iter().flatten().flatten() {
        let n = u.file_name().to_string_lossy().to_string();
        let p = u.path();
        if ["Public", "Default", "All Users", "Default User", "WsiAccount"].contains(&&*n) || !p.join("Desktop").is_dir() && !p.join("Documents").is_dir() {
            continue;
        }
        line(&mut out);
        out.push((Icon::Home, format!("{n} (Windows)"), p.clone()));
        for d in ["Desktop", "Documents", "Downloads", "Pictures", "Videos"] {
            let one = p.join("OneDrive").join(d);
            let p = if one.is_dir() { one } else { p.join(d) };
            if p.is_dir() {
                out.push((if d == "Desktop" { Icon::Desktop } else { Icon::Folder }, d.into(), p));
            }
        }
    }
    if !users.is_dir() {
        for d in ["Desktop", "Documents", "Downloads", "Pictures", "Videos"] {
            if home.join(d).is_dir() {
                out.push((if d == "Desktop" { Icon::Desktop } else { Icon::Folder }, d.into(), home.join(d)));
            }
        }
    }
    line(&mut out);
    for l in 'a'..='z' {
        let p = PathBuf::from(format!("/mnt/{l}"));
        if p.is_dir() {
            out.push((Icon::Drive, format!("Drive {}:", l.to_ascii_uppercase()), p));
        }
    }
    out.push((Icon::Drive, "Computer".into(), "/".into()));
    let mut recent: Vec<PathBuf> = vec![];
    for d in app.prefs.bookmarks.iter().cloned().chain(app.prefs.recent.iter().filter_map(|p| p.parent().map(Path::to_path_buf))) {
        if !recent.contains(&d) && recent.len() < 5 {
            recent.push(d);
        }
    }
    if !recent.is_empty() {
        line(&mut out);
        out.extend(recent.into_iter().map(|p| (Icon::Clock, name_of(&p), p)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_sort_as_people_count() {
        let mut v = vec!["img10.png", "img2.png", "Img1.png"];
        v.sort_by_key(|n| natural(n));
        assert_eq!(v, ["Img1.png", "img2.png", "img10.png"]);
    }
    #[test]
    fn starter_scenes_build() {
        for (id, _, ops) in STARTERS.iter().filter(|s| !s.2.is_empty()) {
            let mut s = Session::with(genga_core::Doc::empty());
            for (op, p) in serde_json::from_str::<Vec<(String, Value)>>(ops).unwrap() {
                s.call(&op, p).unwrap_or_else(|e| panic!("{id}: {e}"));
            }
            assert!(s.doc.scene.camera.is_some(), "{id} has a camera");
        }
    }
}
