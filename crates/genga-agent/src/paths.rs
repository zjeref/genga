//! Where Genga keeps its own files.

use genga_core::{Error, Result};
use std::path::{Path, PathBuf};

fn base(var: &str, home: &str) -> PathBuf {
    let set = |v: &str| std::env::var_os(v).filter(|p| !p.is_empty()).map(PathBuf::from);
    set(var).or_else(|| set(if cfg!(windows) { "LOCALAPPDATA" } else { "" })).or_else(|| set("HOME").map(|h| h.join(home))).unwrap_or_else(std::env::temp_dir).join("genga")
}
/// `~/.cache/genga`: safe to delete.
pub fn cache() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}
/// `~/.local/share/genga`
pub fn data() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share")
}
pub fn make(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, format!("cannot make this folder: {e}")))
}
/// The first of `render_1.jpg`, `render_2.jpg`... that is free.
pub fn free(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..).map(|i| dir.join(format!("{stem}_{i}.{ext}"))).find(|p| !p.exists()).unwrap()
}
/// "/home/me/x" -> "~/x"
pub fn short(p: &Path) -> String {
    match std::env::var_os("HOME").and_then(|h| p.strip_prefix(h).ok().map(|r| r.display().to_string())) {
        Some(r) => format!("~/{r}"),
        None => p.display().to_string(),
    }
}
