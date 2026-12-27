//! How far the running tool is, readable from any thread, and the way to stop it.

use genga_ops::Session;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

static NOW: Mutex<Option<(f32, String)>> = Mutex::new(None);
static STOP: AtomicBool = AtomicBool::new(false);

/// Share done (0..1) and what is going on, while a tool runs and has reported something.
pub fn current() -> Option<(f32, String)> {
    NOW.lock().unwrap().clone()
}
/// Ask the running tool to stop. It ends with the error "cancelled" and changes nothing.
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}
/// Run `f` so that its progress shows up here as well.
pub(crate) fn watch<R>(s: &mut Session, f: impl FnOnce(&mut Session) -> R) -> R {
    STOP.store(false, Ordering::Relaxed);
    let outer = Arc::new(Mutex::new(s.on_progress.take()));
    let inner = outer.clone();
    s.on_progress = Some(Box::new(move |done, what| {
        *NOW.lock().unwrap() = Some((done, what.into()));
        let go_on = inner.lock().unwrap().as_mut().is_none_or(|f| f(done, what));
        go_on && !STOP.load(Ordering::Relaxed)
    }));
    let r = f(s);
    s.on_progress = outer.lock().unwrap().take();
    *NOW.lock().unwrap() = None;
    r
}
