//! Keeps a copy of the document on disk after every change, so that nothing is lost when an agent's
//! program or the window goes away.

use crate::paths;
use genga_core::*;
use std::{
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

static ON: AtomicBool = AtomicBool::new(false);
struct State {
    waiting: Option<(Doc, PathBuf)>,
    busy: bool,
    last: Option<PathBuf>,
}
static STATE: (Mutex<State>, Condvar) = (Mutex::new(State { waiting: None, busy: false, last: None }), Condvar::new());
/// Copies that are kept, oldest go first.
const KEEP: usize = 30;

/// From now on `changed` writes copies.
pub fn enable() {
    if !ON.swap(true, Ordering::Relaxed) {
        std::thread::Builder::new().name("autosave".into()).spawn(work).ok();
    }
}
pub fn folder() -> PathBuf {
    paths::cache().join("agent")
}
/// The document has changed. Returns at once; the writing happens on another thread.
pub(crate) fn changed(doc: &Doc) {
    if ON.load(Ordering::Relaxed) {
        keep(doc);
    }
}
/// Write a copy, whether something has changed or not.
pub fn keep(doc: &Doc) {
    let stem = doc.path.as_ref().and_then(|p| p.file_stem()).map_or("untitled".into(), |s| s.to_string_lossy().into_owned());
    let path = folder().join(format!("{}-{stem}.genga", session_name()));
    let mut s = STATE.0.lock().unwrap();
    s.waiting = Some((doc.clone(), path));
    STATE.1.notify_all();
}
/// The copy written last by this program.
pub fn last() -> Option<PathBuf> {
    STATE.0.lock().unwrap().last.clone()
}
/// Wait until everything is on disk.
pub fn flush(limit: Duration) {
    let s = STATE.0.lock().unwrap();
    let _ = STATE.1.wait_timeout_while(s, limit, |s| ON.load(Ordering::Relaxed) && (s.busy || s.waiting.is_some()));
}
/// The newest copy that another run left, and how many minutes old it is.
pub fn earlier() -> Option<(PathBuf, u64)> {
    let mine = session_name();
    let newest = files().into_iter().filter(|(_, p)| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(mine))).max()?;
    Some((newest.1, newest.0.elapsed().ok()?.as_secs() / 60))
}
/// The newest copy that the program with this process number wrote.
pub fn of(pid: u32) -> Option<PathBuf> {
    files().into_iter().filter(|(_, p)| p.file_name().is_some_and(|n| n.to_string_lossy().split('-').nth(1) == Some(&pid.to_string()))).max().map(|f| f.1)
}
fn files() -> Vec<(SystemTime, PathBuf)> {
    let list = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path());
    list.filter(|p| p.extension().is_some_and(|x| x == "genga")).filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).collect()
}
/// Differs from run to run: seconds since 2026 and the process number.
fn session_name() -> &'static str {
    static N: OnceLock<String> = OnceLock::new();
    N.get_or_init(|| {
        let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()).saturating_sub(1_767_225_600);
        format!("{t:09}-{}", std::process::id())
    })
}
fn work() {
    loop {
        let (doc, path) = {
            let mut s = STATE.0.lock().unwrap();
            s.busy = false;
            STATE.1.notify_all();
            while s.waiting.is_none() {
                s = STATE.1.wait(s).unwrap();
            }
            s.busy = true;
            s.waiting.take().unwrap()
        };
        let r = write(doc, &path);
        match r {
            Ok(()) => STATE.0.lock().unwrap().last = Some(path),
            Err(e) => log::warn!("autosave: {e}"),
        }
        let mut old = files();
        old.sort();
        let n = old.len().saturating_sub(KEEP);
        old.into_iter().take(n).for_each(|(_, p)| drop(std::fs::remove_file(p)));
    }
}
fn write(mut doc: Doc, path: &Path) -> Result<()> {
    paths::make(&folder())?;
    // the copy lies in another folder: relative paths must not break
    let base = std::path::absolute(doc.base_dir()).unwrap_or(doc.base_dir());
    let full = |p: &str| base.join(p.strip_prefix("//").unwrap_or(p)).to_string_lossy().into_owned();
    for (k, p) in doc.images.iter().map(|(k, i)| (k.clone(), i.filepath.clone())).filter(|x| relative(&x.1)).collect::<Vec<_>>() {
        doc.image_mut(&k)?.filepath = full(&p);
    }
    for (k, p) in doc.sounds.iter().map(|(k, i)| (k.clone(), i.filepath.clone())).filter(|x| relative(&x.1)).collect::<Vec<_>>() {
        doc.sound_mut(&k)?.filepath = full(&p);
    }
    file::save(&doc, path)
}
fn relative(p: &str) -> bool {
    !p.is_empty() && !Path::new(p).is_absolute()
}
