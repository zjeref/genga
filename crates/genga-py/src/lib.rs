//! Python inside Genga: scripts work on the open document through a `bpy` module that behaves like
//! Blender's, or through `genga`, which has the native operators.
//!
//! * `python/` holds the Python side (`bpy`, `bmesh`, `mathutils`, `genga`...). It is compiled into the
//!   program; set `GENGA_PY_DIR` to that folder to run it from source while working on it.
//! * [`host`] is everything Python can ask of the document. The same functions answer an ordinary
//!   CPython through [`serve`].

mod curves;
mod host;
mod mesh;
mod native;
mod serve;
mod shapes;

pub use serve::{Remote, answer, serve};

use genga_ops::Session;
use rustpython_vm as vm;
use std::{
    ptr::NonNull,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};
use vm::{PyResult, VirtualMachine, signal::UserSignalSender};

/// One interpreter. Variables live on between runs, like in a console.
#[derive(Default)]
pub struct Python {
    worker: Option<Worker>,
    /// Stop scripts that run longer than this.
    pub time_limit: Option<Duration>,
}
struct Worker {
    jobs: Sender<Job>,
    signals: UserSignalSender,
    /// Answers once the interpreter is up, so that starting it does not count as time of the script.
    ready: Option<Receiver<()>>,
}
struct Job {
    session: SessionPtr,
    code: String,
    file: Option<String>,
    args: Vec<String>,
    reply: Sender<Output>,
    gate: Gate,
}
/// Held by whoever uses the session. `false` once the run was given up; the script must not touch
/// the document any more then.
type Gate = Arc<Mutex<bool>>;
struct SessionPtr(NonNull<Session>);
// SAFETY: `run` waits for the reply before it touches the session again, or closes the gate, so only
// one thread uses it at a time; `Session` itself may move between threads.
unsafe impl Send for SessionPtr {}
const _: fn() = || {
    fn may_move<T: Send>() {}
    may_move::<Session>();
};

/// What a script printed and returned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub stdout: String,
    /// `repr` of the last expression, when the script ends with one
    pub value: Option<String>,
    /// the traceback when it failed; the document is then as it was before
    pub error: Option<String>,
}

/// Python calls nest deeply in recursive scripts; the main thread's stack is too small for that.
const STACK: usize = 512 << 20;

impl Python {
    pub fn new() -> Python {
        Self::default()
    }
    /// Start the interpreter now instead of at the first run (it takes a moment).
    pub fn start(&mut self) {
        if self.worker.is_none() {
            let (jobs, rx) = channel::<Job>();
            let (signals, signal_rx) = vm::signal::user_signal_channel();
            let (up, ready) = channel();
            let t = std::thread::Builder::new().name("python".into()).stack_size(STACK).spawn(move || work(rx, signal_rx, up));
            if t.is_ok() {
                self.worker = Some(Worker { jobs, signals, ready: Some(ready) });
            }
        }
    }
    /// Run a script on the session's document as one undo step. `file` is used in tracebacks and for
    /// `__file__`; `args` becomes `sys.argv[1:]`. Without a `file` the script shares its variables
    /// with earlier ones, like in a console; a file starts fresh.
    ///
    /// Runs of several `Python`s in one process wait for each other.
    ///
    /// While it runs, [`Session::on_progress`] is asked now and then and can stop it.
    pub fn run(&mut self, session: &mut Session, code: &str, file: Option<&str>, args: &[String]) -> Output {
        // two interpreters at work in one process get into each other's way (garbage collection)
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        self.start();
        let label = file.map_or("Python".into(), |f| std::path::Path::new(f).file_name().map_or(f.into(), |n| n.to_string_lossy().into_owned()));
        let r = session.step(&label, |s| {
            let o = self.job(s, code, file, args);
            if o.error.is_some() { Err(o) } else { Ok(o) }
        });
        r.unwrap_or_else(|e| e)
    }

    fn job(&mut self, session: &mut Session, code: &str, file: Option<&str>, args: &[String]) -> Output {
        let fail = |m: &str| Output { error: Some(m.into()), ..Default::default() };
        let Some(w) = &mut self.worker else { return fail("the Python interpreter could not start (not enough memory for its thread?)") };
        if let Some(up) = w.ready.take()
            && up.recv_timeout(Duration::from_secs(60)) == Err(RecvTimeoutError::Timeout)
        {
            self.worker = None;
            return fail("the Python interpreter did not start within a minute; try again");
        }
        let (reply, answer) = channel();
        let (mut session, gate, beat) = (NonNull::from(session), Gate::new(Mutex::new(true)), Arc::new(AtomicU64::new(0)));
        let job = Job { session: SessionPtr(session), code: code.into(), file: file.map(String::from), args: args.to_vec(), reply, gate: gate.clone() };
        if w.jobs.send(job).is_err() {
            self.worker = None;
            return fail("the Python interpreter had stopped; run the script again");
        }
        let start = Instant::now();
        loop {
            match answer.recv_timeout(Duration::from_millis(50)) {
                Ok(o) => return o,
                Err(RecvTimeoutError::Disconnected) => {
                    // the interpreter is gone, with whatever it was doing
                    self.worker = None;
                    return fail("the Python interpreter crashed; this is a bug in Genga. The document was not changed");
                }
                Err(RecvTimeoutError::Timeout) => {
                    let t = start.elapsed();
                    let late = self.time_limit.filter(|l| t > *l);
                    let b = beat.clone();
                    let _ = w.signals.send(Box::new(move |vm| {
                        b.store(t.as_millis() as u64, Relaxed);
                        tick(vm, t, late)
                    }));
                    // Within one long call of Python itself, like sum(range(10**12)), it does not listen.
                    // When it is also not in the middle of a call to Genga it can be left alone.
                    if t.as_millis() as u64 > beat.load(Relaxed) + 2000 {
                        let Ok(mut open) = gate.try_lock() else { continue };
                        // SAFETY: the script needs the gate to get to the session
                        if late.is_some() || unsafe { session.as_mut() }.progress(share(t), RUNNING).is_err() {
                            *open = false;
                            self.worker = None;
                            // its thread may go on for long; a collection of garbage would wait for it
                            LEFT_BEHIND.store(true, Relaxed);
                            return fail(&format!("KeyboardInterrupt: {}", stopped(late)));
                        }
                    }
                }
            }
        }
    }
}

/// Runs between two instructions of the script.
fn tick(vm: &VirtualMachine, t: Duration, late: Option<Duration>) -> PyResult<()> {
    // still starting up, or between two scripts
    if native::GATE.with(|g| g.borrow().is_none()) {
        return Ok(());
    }
    let stop = late.is_some()
        || native::HOST.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return false };
            native::with_gate(|| h.session().is_ok_and(|s| s.progress(share(t), RUNNING).is_err())).unwrap_or(true)
        });
    if stop { Err(vm.new_exception_msg(vm.ctx.exceptions.keyboard_interrupt.to_owned(), stopped(late).into())) } else { Ok(()) }
}
static LEFT_BEHIND: AtomicBool = AtomicBool::new(false);
const RUNNING: &str = "running a Python script";
/// Nobody knows how long a script takes; the bar slows down the longer it runs.
fn share(t: Duration) -> f32 {
    1.0 - 1.0 / (1.0 + t.as_secs_f32() / 20.0)
}
fn stopped(late: Option<Duration>) -> String {
    match late {
        Some(l) => format!("the script was stopped: it ran longer than {} seconds", l.as_secs_f32()),
        None => "the script was stopped".into(),
    }
}

fn work(jobs: Receiver<Job>, signals: vm::signal::UserSignalReceiver, up: Sender<()>) {
    let mut settings = vm::Settings::default();
    settings.install_signal_handlers = false;
    settings.import_site = false;
    settings.user_site_directory = false;
    settings.ignore_environment = true;
    settings.write_bytecode = false;
    settings.hash_seed = Some(0);
    let dir = std::env::var("GENGA_PY_DIR").ok().filter(|d| !d.is_empty());
    if let Some(d) = &dir {
        settings.path_list.push(d.clone());
    }
    let mut b = vm::Interpreter::builder(settings);
    let defs = rustpython_stdlib::stdlib_module_defs(&b.ctx);
    b = b.add_native_modules(&defs).add_frozen_modules(rustpython_pylib::FROZEN_STDLIB);
    if dir.is_none() {
        b = b.add_frozen_modules(vm::py_freeze!(dir = "../python"));
    }
    let interp = b
        .init_hook(move |vm| {
            vm.set_user_signal_channel(signals);
            // nothing to collect while it starts, and it would wait for a thread that was left behind
            vm.state.gc.disable();
        })
        .build();
    let run = interp.enter(|vm| {
        let r = (|| -> PyResult<_> {
            native::install(vm)?;
            let run = vm.import("_run", 0)?.get_attr("run", vm)?;
            if LEFT_BEHIND.load(Relaxed) {
                let none = vm.new_function("collect", |_: vm::function::FuncArgs| 0);
                vm.import("gc", 0)?.set_attr("collect", none, vm)?;
            } else {
                vm.state.gc.enable();
            }
            Ok(run)
        })();
        r.map_err(|e| {
            let mut s = String::new();
            let _ = vm.write_exception(&mut s, &e);
            s
        })
    });
    let _ = up.send(());
    while let Ok(job) = jobs.recv() {
        native::HOST.with(|h| h.borrow_mut().enter(job.session.0));
        native::GATE.with(|g| *g.borrow_mut() = Some(job.gate.clone()));
        let mut out = Output::default();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &run {
            Err(e) => out.error = Some(format!("Genga's Python modules failed to load; this is a bug in Genga.\n{e}")),
            Ok(run) => interp.enter(|vm| {
                let args = vm.ctx.new_list(job.args.iter().map(|a| vm.ctx.new_str(a.as_str()).into()).collect());
                let file = job.file.as_ref().map(|f| vm.ctx.new_str(f.as_str()));
                match run.call((vm.ctx.new_str(job.code.as_str()), file, args), vm) {
                    Ok(r) => {
                        let get = |i: usize| r.get_item(&i, vm).ok().filter(|x| !vm.is_none(x)).and_then(|x| x.str(vm).ok()).map(|s| s.to_string_lossy().into_owned());
                        out.value = get(0);
                        out.error = get(1);
                    }
                    Err(e) => {
                        let mut s = String::new();
                        let _ = vm.write_exception(&mut s, &e);
                        out.error = Some(s);
                    }
                }
            }),
        }));
        if done.is_err() {
            out.error = Some("Python crashed; this is a bug in Genga. The document was not changed".into());
        }
        out.stdout = native::HOST.with(|h| {
            let mut h = h.borrow_mut();
            native::with_gate(|| h.flush_weights().is_ok());
            native::GATE.with(|g| g.borrow_mut().take());
            h.leave();
            std::mem::take(&mut h.out)
        });
        if job.reply.send(out).is_err() {
            break;
        }
    }
}
