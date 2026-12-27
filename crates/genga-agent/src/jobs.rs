//! Long work in the background: final stills and films. A job works on a copy of the document, so
//! the scene can be changed meanwhile.

use crate::{gpu, tools::Answer};
use genga_core::*;
use genga_ops::Session;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

struct Job {
    id: u64,
    what: String,
    started: Instant,
    seconds: Option<f32>,
    done: f32,
    now: String,
    stop: Arc<AtomicBool>,
    result: Option<Result<Answer>>,
}
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn with<R>(id: u64, f: impl FnOnce(&mut Job) -> R) -> Option<R> {
    JOBS.lock().unwrap().iter_mut().find(|j| j.id == id).map(f)
}

/// Start a job on a copy of the session's document. It borrows the session's renderer.
pub fn start(s: &mut Session, what: impl Into<String>, work: impl FnOnce(&mut Session) -> Result<Answer> + Send + 'static) -> Result<u64> {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let stop = Arc::new(AtomicBool::new(false));
    let mut own = Session::with(s.doc.clone());
    if let Some(r) = s.take_renderer() {
        own.give_renderer(r);
    }
    let flag = stop.clone();
    own.on_progress = Some(Box::new(move |done, what| {
        with(id, |j| (j.done, j.now) = (done, what.into()));
        !flag.load(Ordering::Relaxed)
    }));
    {
        let mut all = JOBS.lock().unwrap();
        all.push(Job { id, what: what.into(), started: Instant::now(), seconds: None, done: 0.0, now: "starting".into(), stop, result: None });
        // finished ones are kept for a while, their pictures not for ever
        while all.len() > 24 && all[0].result.is_some() {
            all.remove(0);
        }
    }
    let spawned = std::thread::Builder::new().name(format!("job {id}")).spawn(move || {
        let r = prepare(&mut own, id).and_then(|_| catch_unwind(AssertUnwindSafe(|| work(&mut own))).unwrap_or_else(|_| Err(Error::other("the job crashed; this is a bug in Genga"))));
        gpu::give_back(&mut own);
        with(id, |j| {
            j.seconds = Some(j.started.elapsed().as_secs_f32());
            j.result = Some(r);
        });
        drop(own);
        tidy();
    });
    spawned.map_err(|e| Error::other(format!("cannot start a thread: {e}")))?;
    Ok(id)
}
/// What a big job has freed goes back to the system; by itself the allocator keeps gigabytes for later.
pub fn tidy() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: only gives unused pages back
    unsafe {
        libc::malloc_trim(0);
    }
}
/// Ends the program when all work is done and saved. The usual way first cleans up the driver of the graphics
/// card, and now and then that crashes because a thread of ours still uses it.
pub fn leave(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    // SAFETY: nothing runs after it
    unsafe {
        libc::_exit(code)
    }
    #[cfg(not(unix))]
    std::process::exit(code)
}
/// Wait for the renderer, saying so.
fn prepare(s: &mut Session, id: u64) -> Result<()> {
    loop {
        match gpu::lend(s, Duration::from_millis(500)) {
            Ok(None) => return Ok(()),
            // the operator says itself what is wrong with the device
            Err(_) => return Ok(()),
            Ok(Some(t)) => {
                let go_on = with(id, |j| {
                    j.now = format!("preparing the graphics card for the first time, {t:.0} s so far");
                    !j.stop.load(Ordering::Relaxed)
                });
                if go_on != Some(true) {
                    return Err(Error::other("cancelled"));
                }
            }
        }
    }
}

/// How a job is doing.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct State {
    pub id: u64,
    pub finished: bool,
    pub done: f32,
    pub now: String,
}
pub fn state(id: u64) -> Result<State> {
    with(id, |j| State { id, finished: j.result.is_some(), done: j.done, now: j.now.clone() }).ok_or_else(|| missing(id))
}
fn missing(id: u64) -> Error {
    let all: Vec<String> = JOBS.lock().unwrap().iter().map(|j| j.id.to_string()).collect();
    Error::invalid(if all.is_empty() { format!("there is no job {id}; none was started yet") } else { format!("there is no job {id}; jobs: {}", all.join(", ")) })
}
pub fn cancel(id: u64) -> Result<()> {
    with(id, |j| j.stop.store(true, Ordering::Relaxed)).ok_or_else(|| missing(id))
}
pub fn cancel_all() {
    JOBS.lock().unwrap().iter().for_each(|j| j.stop.store(true, Ordering::Relaxed));
}
/// The result, or how far it is.
pub fn answer(id: u64) -> Result<Answer> {
    with(id, |j| match &j.result {
        Some(Ok(a)) => Ok(Answer { text: format!("Job {id} finished after {:.1} s ({}). {}", j.seconds.unwrap_or(0.0), j.what, a.text), images: a.images.clone() }),
        Some(Err(e)) if e.to_string() == "cancelled" => Ok(Answer { text: format!("Job {id} ({}) was cancelled.", j.what), images: vec![] }),
        Some(Err(e)) => Err(Error::other(format!("job {id} ({}) failed: {e}", j.what))),
        None => {
            let t = j.started.elapsed().as_secs_f32();
            let left = if j.done > 0.02 { format!(", about {} left", seconds(t / j.done * (1.0 - j.done))) } else { String::new() };
            Ok(Answer { text: format!("Job {id} is running ({}): {:.0} %, {}{left}. genga_job {{\"id\": {id}}} waits for it; meanwhile the scene can be changed, the job has its own copy.", j.what, j.done * 100.0, j.now), images: vec![] })
        }
    })
    .unwrap_or_else(|| Err(missing(id)))
}
/// One line per job, newest first.
pub fn list() -> String {
    let all = JOBS.lock().unwrap();
    if all.is_empty() {
        return "No jobs yet. genga_render and genga_film start them.".into();
    }
    let line = |j: &Job| match &j.result {
        Some(Ok(_)) => format!("{}: {}, finished", j.id, j.what),
        Some(Err(e)) => format!("{}: {}, {e}", j.id, j.what),
        None => format!("{}: {}, {:.0} %, {}", j.id, j.what, j.done * 100.0, j.now),
    };
    all.iter().rev().map(line).collect::<Vec<_>>().join("\n")
}
fn seconds(s: f32) -> String {
    if s < 90.0 { format!("{s:.0} s") } else { format!("{:.0} min", s / 60.0) }
}
/// The number in "Job 3 started...".
pub fn started(a: &Answer) -> Option<u64> {
    a.text.strip_prefix("Job ")?.split_once(" started")?.0.parse().ok()
}
