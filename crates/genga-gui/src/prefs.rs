//! What the user chose for the window itself. Kept in `~/.config/genga/`; tests and the headless
//! program never touch it ([`Prefs::default`] has no folder).

use crate::*;
use genga_core::IndexMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// size of the whole interface; 1 = normal
    pub scale: f32,
    /// 0 = never
    pub autosave_minutes: f32,
    /// ask before closing unsaved work
    pub ask_unsaved: bool,
    pub tooltips: bool,
    /// show the box that adjusts the last operation
    pub adjust_box: bool,
    /// hear the film while it plays
    pub sound: bool,
    /// hear a bit of it while the time is dragged
    pub scrub: bool,
    /// folders for files that never were in a project
    pub recent: Vec<PathBuf>,
    pub bookmarks: Vec<PathBuf>,
    /// last folder per purpose of the file dialog
    pub folders: IndexMap<String, PathBuf>,
    /// folder of the assets that are made in this window; `None` = one in the home folder
    pub assets: Option<PathBuf>,
    /// "godot", "unity" or "unreal"
    pub engine: String,
    /// command id -> keys, where they differ from the defaults
    pub keys: IndexMap<String, String>,
    /// sections the user folded or opened
    pub folds: IndexMap<String, bool>,
    /// settings of the 3D view that belong to the user, not to the file (written by the viewport)
    pub view3d: Value,
    /// where all this is kept; `None` = nowhere
    #[serde(skip)]
    pub home: Option<PathBuf>,
}
impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            scale: 1.0,
            autosave_minutes: 2.0,
            ask_unsaved: true,
            tooltips: true,
            adjust_box: true,
            sound: true,
            scrub: true,
            recent: vec![],
            bookmarks: vec![],
            folders: IndexMap::new(),
            assets: None,
            engine: "godot".into(),
            keys: IndexMap::new(),
            folds: IndexMap::new(),
            view3d: Value::Null,
            home: None,
        }
    }
}
impl Prefs {
    /// `~/.config/genga`, or `$XDG_CONFIG_HOME/genga`.
    pub fn folder() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"))).map(|d| d.join("genga"))
    }
    /// Read the preferences of this user; broken or missing files give the defaults.
    pub fn load(home: PathBuf) -> Prefs {
        let mut p: Prefs = std::fs::read_to_string(home.join("preferences.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        p.scale = p.scale.clamp(0.5, 3.0);
        p.home = Some(home);
        p
    }
    pub fn save(&self) {
        if let Some(h) = &self.home {
            write(&h.join("preferences.json"), &serde_json::to_string_pretty(self).unwrap_or_default());
        }
    }
    pub fn assets_folder(&self) -> PathBuf {
        self.assets.clone().unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(concat!(product!(), " Assets")))
    }
    pub fn add_recent(&mut self, p: &Path) {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(20);
        self.save();
    }
}
/// Write a small file in one go, so that a crash never leaves half of it.
pub fn write(p: &Path, text: &str) {
    let tmp = p.with_extension("tmp");
    let ok = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&tmp, text)).and_then(|_| std::fs::rename(&tmp, p));
    if let Err(e) = ok {
        log::warn!("cannot write {}: {e}", p.display());
    }
}
