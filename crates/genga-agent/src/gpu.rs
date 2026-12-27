//! The renderer that looks, stills and films share. It is made in the background: the very first time
//! on a computer the graphics driver compiles the kernels, which can take minutes, and nobody should
//! wait for that to see a picture.

use genga_core::*;
use genga_ops::Session;
use genga_render::Renderer;
use std::{
    sync::{Mutex, mpsc::{Receiver, RecvTimeoutError, channel}},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Pool {
    spare: Option<Renderer>,
    making: Option<(Receiver<Result<Renderer>>, Instant)>,
}
static POOL: Mutex<Pool> = Mutex::new(Pool { spare: None, making: None });

/// Start making the renderer if that has not happened yet. Returns at once.
pub fn warm() {
    let mut p = POOL.lock().unwrap();
    if p.spare.is_some() || p.making.is_some() {
        return;
    }
    let (tx, rx) = channel();
    p.making = Some((rx, Instant::now()));
    let _ = std::thread::Builder::new().name("prepare renderer".into()).spawn(move || {
        let made = std::panic::catch_unwind(|| {
            let mut s = Session::new();
            let mut r = Renderer::new(Device::Auto)?;
            // a first tiny picture: some drivers finish their work only then
            let r2 = &mut s.doc.scene_mut().render;
            (r2.resolution_x, r2.resolution_y, r2.samples) = (32, 32, 1);
            r.picture(&s.eval())?;
            Ok(r)
        });
        let _ = tx.send(made.unwrap_or_else(|_| Err(Error::other("the renderer crashed while starting"))));
    });
}
/// Give the session a renderer. `Ok(None)`: it has one. `Ok(Some(seconds))`: still being prepared, for
/// that long already.
pub fn lend(s: &mut Session, wait: Duration) -> Result<Option<f32>> {
    if let Some(r) = s.take_renderer() {
        s.give_renderer(r);
        return Ok(None);
    }
    warm();
    let mut p = POOL.lock().unwrap();
    if let Some(r) = p.spare.take() {
        s.give_renderer(r);
        return Ok(None);
    }
    let Some((rx, since)) = &p.making else { return Ok(Some(0.0)) };
    let since = *since;
    match rx.recv_timeout(wait) {
        Ok(r) => {
            p.making = None;
            s.give_renderer(r?);
            Ok(None)
        }
        Err(RecvTimeoutError::Timeout) => Ok(Some(since.elapsed().as_secs_f32())),
        Err(RecvTimeoutError::Disconnected) => {
            p.making = None;
            Err(Error::other("the renderer could not be started"))
        }
    }
}
/// Put a renderer back that is not needed any more.
pub fn give_back(s: &mut Session) {
    if let Some(r) = s.take_renderer() {
        POOL.lock().unwrap().spare.get_or_insert(r);
    }
}
