//! Running the generators: one process per job. It gives its graphics memory back by ending, a cancel
//! ends it at once, and it cannot outlive Genga.

use crate::{setup::*, *};
use std::{
    cell::Cell,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// 512 grid: two to three minutes
    #[default]
    Draft,
    /// 1024 grid: finer shape and colours, about ten minutes
    Good,
    /// 1024 grid with more steps and larger textures
    Best,
}
impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Draft => "draft",
            Quality::Good => "good",
            Quality::Best => "best",
        }
    }
    pub fn pack(self) -> Pack {
        if self == Quality::Draft { Pack::Draft } else { Pack::Good }
    }
    fn args(self) -> [&'static str; 6] {
        match self {
            Quality::Draft => ["--res", "512", "--atlas", "2048", "--steps", "12"],
            Quality::Good => ["--res", "1024", "--atlas", "2048", "--steps", "12"],
            Quality::Best => ["--res", "1024", "--atlas", "4096", "--steps", "25"],
        }
    }
    /// free graphics memory it needs, in megabytes (measured, with some air)
    pub fn memory(self) -> u64 {
        if self == Quality::Draft { 3500 } else { 5600 }
    }
    /// main memory it needs, in megabytes (measured, with some air)
    pub fn main_memory(self) -> u64 {
        if self == Quality::Draft { 4000 } else { 7500 }
    }
    /// About how long it takes on the card it was measured on (RTX 5060 for laptops), seconds.
    pub fn seconds(self) -> f32 {
        match self {
            Quality::Draft => 140.0,
            Quality::Good => 620.0,
            Quality::Best => 1000.0,
        }
    }
}

// ---------------------------------------------------------------- the graphics card

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    /// megabytes
    pub total: u64,
    pub free: u64,
}
fn smi(home: &Path, args: &[&str]) -> Option<String> {
    let own = home.join("engine/nvidia-smi");
    let programs = if own.is_file() { vec![own] } else { vec![PathBuf::from("nvidia-smi"), PathBuf::from("/usr/lib/wsl/lib/nvidia-smi")] };
    programs.iter().find_map(|p| Command::new(p).args(args).stdin(Stdio::null()).output().ok().filter(|o| o.status.success())).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}
/// The NVIDIA card with the most free memory; `None` when there is none.
pub fn card(home: &Path) -> Option<Card> {
    smi(home, &["--query-gpu=name,memory.total,memory.free", "--format=csv,noheader,nounits"])?
        .lines()
        .filter_map(|l| {
            let mut p = l.rsplitn(3, ',').map(str::trim);
            let (free, total, name) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.to_string());
            Some(Card { name, total, free })
        })
        .max_by_key(|c| c.free)
}
/// The programs that use the card, as far as the driver tells: "firefox 812 MB, blender".
fn users(home: &Path) -> String {
    let text = smi(home, &["-q", "-d", "PIDS"]).unwrap_or_default();
    let mut all: Vec<String> = vec![];
    for (key, v) in text.lines().filter_map(|l| l.split_once(" : ")).map(|(k, v)| (k.trim(), v.trim())) {
        match key {
            "Name" => all.push(v.split_whitespace().next().unwrap_or(v).rsplit(['/', '\\']).next().unwrap_or(v).to_string()),
            "Used GPU Memory" if v.ends_with("MiB") => {
                if let Some(n) = all.last_mut() {
                    *n += &format!(" {} MB", v.trim_end_matches("MiB").trim());
                }
            }
            _ => {}
        }
    }
    match all.is_empty() {
        false => format!("On the card now: {}", all.join(", ")),
        true if Path::new("/usr/lib/wsl").exists() => "Which Windows programs use it is seen in the Task Manager, Details, column \"Dedicated GPU memory\"".into(),
        true => "The driver does not say which programs use it".into(),
    }
}
fn gb(megabytes: u64) -> String {
    format!("{:.1} GB", megabytes as f32 / 1024.0)
}
/// How long to wait for memory that other programs have.
const PATIENCE: Duration = Duration::from_secs(300);
/// Look until it is fine. What is wrong comes with the words to show meanwhile; without words waiting is no use.
fn wait_until<T>(home: &Path, progress: &mut dyn FnMut(f32, &str) -> bool, mut look: impl FnMut() -> std::result::Result<T, (String, Error)>) -> Result<T> {
    // tests say how long
    let patience = std::fs::read_to_string(home.join("engine/patience")).ok().and_then(|t| t.trim().parse().ok()).map_or(PATIENCE, Duration::from_millis);
    let start = Instant::now();
    loop {
        match look() {
            Ok(v) => return Ok(v),
            Err((words, e)) if words.is_empty() || start.elapsed() >= patience => return Err(e),
            Err((words, _)) => {
                for _ in 0..5 {
                    if !progress(0.0, &words) {
                        return Err(Error::other("cancelled"));
                    }
                    std::thread::sleep(Duration::from_millis(200).min(patience));
                }
            }
        }
    }
}
/// Wait until there is room on the card. The error says how much is missing and what to do.
fn room(home: &Path, need: u64, cheaper: &str, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<Card> {
    wait_until(home, progress, || {
        let never = |e: Error| (String::new(), e);
        let c = card(home).ok_or_else(|| never(Error::unsupported("generating needs an NVIDIA graphics card with at least 6 GB of memory, and nvidia-smi finds none here")))?;
        if c.free >= need {
            return Ok(c);
        }
        if c.total < need {
            return Err(never(Error::unsupported(format!("this needs {} of graphics memory and the {} has {}{cheaper}", gb(need), c.name, gb(c.total)))));
        }
        let missing = gb(need - c.free);
        Err((format!("Waiting for {missing} more graphics memory"), Error::other(format!("no graphics memory: this needs {}, and only {} of {} are free on the {}, so {missing} are missing. {}. Close programs that use the card (games, browsers with video, other renders){cheaper}", gb(need), gb(c.free), gb(c.total), c.name, users(home)))))
    })
}
/// Run `go` when there is room. When the program ends without its result (the computer ran out of memory, or it
/// gives no reason at all), wait for room and try once more. `go` says in the cell whether it ended like that.
fn patient(home: &Path, need: u64, cheaper: &str, progress: &mut dyn FnMut(f32, &str) -> bool, mut go: impl FnMut(&Card, &Cell<bool>, &mut dyn FnMut(f32, &str) -> bool) -> Result<Cost>) -> Result<Cost> {
    let again = Cell::new(false);
    let card = room(home, need, cheaper, progress)?;
    let first = go(&card, &again, progress);
    if first.is_ok() || !again.replace(false) {
        return first;
    }
    progress(0.0, "It ended without a result, trying once more");
    let card = room(home, need, cheaper, progress)?;
    go(&card, &again, progress).map_err(|e| if again.get() { Error::other(format!("{e}. This was the second try")) } else { e })
}

// ---------------------------------------------------------------- main memory

/// Megabytes of main memory that can still be used: what the computer has free, or less when this
/// program runs in a group with a limit (containers, systemd). `None` where it cannot be read.
pub fn main_memory(home: &Path) -> Option<u64> {
    let read = |p: &Path| std::fs::read_to_string(p).ok();
    let number = |t: &str, key: &str| t.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse::<u64>().ok());
    // tests say what is free
    if let Some(t) = read(&home.join("engine/meminfo")) {
        return Some(number(&t, "MemAvailable:")? / 1024);
    }
    let mut free = number(&read(Path::new("/proc/meminfo"))?, "MemAvailable:")? / 1024;
    // the group of this process and those above it
    let own = read(Path::new("/proc/self/cgroup")).unwrap_or_default();
    let own = own.lines().find_map(|l| l.strip_prefix("0::/")).unwrap_or("").to_string();
    for g in Path::new("/sys/fs/cgroup").join(own).ancestors().take_while(|g| g.starts_with("/sys/fs/cgroup")) {
        let Some(max) = read(&g.join("memory.max")).and_then(|t| t.trim().parse::<u64>().ok()) else { continue };
        let used = read(&g.join("memory.current")).and_then(|t| t.trim().parse::<u64>().ok()).unwrap_or(0);
        // files that were read count as used and go when room is needed
        let files = read(&g.join("memory.stat")).map_or(0, |t| number(&t, "inactive_file ").unwrap_or(0) + number(&t, "active_file ").unwrap_or(0));
        free = free.min((max + files).saturating_sub(used) >> 20);
    }
    Some(free)
}
/// While a generator runs, at least this much stays for everybody else.
const RESERVE: u64 = 700;
fn main_room(home: &Path, need: u64, cheaper: &str, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<()> {
    wait_until(home, progress, || match main_memory(home) {
        Some(free) if free < need + RESERVE => Err((format!("Waiting for {} more main memory", gb(need + RESERVE - free)), Error::other(format!("too little main memory: this needs {} and {} are free. Close other programs{cheaper}", gb(need + RESERVE), gb(free))))),
        _ => Ok(()),
    })
}

// ---------------------------------------------------------------- running a program

/// A folder for one job, deleted with it.
#[derive(Debug)]
pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(home: &Path) -> Result<Scratch> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let jobs = home.join("jobs");
        // what a crash left behind
        for e in std::fs::read_dir(&jobs).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let owner = name.split('-').next().and_then(|p| p.parse::<u32>().ok());
            if owner.is_some_and(|p| p != std::process::id() && !Path::new(&format!("/proc/{p}")).exists()) {
                _ = std::fs::remove_dir_all(e.path());
            }
        }
        let dir = jobs.join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        Ok(Scratch(dir))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A running program, ended when this goes away.
struct Running {
    child: Child,
    lines: mpsc::Receiver<String>,
}
impl Running {
    fn start(mut c: Command, home: &Path) -> Result<Running> {
        let program = c.get_program().to_string_lossy().to_string();
        let near = Path::new(&program).parent().unwrap_or(home).to_path_buf();
        let mut libs = vec![near, home.join("lib"), PathBuf::from("/usr/lib/wsl/lib")];
        libs.extend(std::env::var_os("LD_LIBRARY_PATH").iter().flat_map(std::env::split_paths));
        c.env("LD_LIBRARY_PATH", std::env::join_paths(libs).unwrap_or_default());
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id();
            // where the work of the generator matters more than other programs, GENGA_OOM_SCORE says less
            let first = std::env::var("GENGA_OOM_SCORE").ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(1000).min(1000).to_string();
            c.process_group(0);
            // SAFETY: only calls that are allowed between fork and exec; no memory is touched.
            unsafe {
                c.pre_exec(move || {
                    // when Genga ends in whatever way, so does the generator
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    // and when memory runs out it is the first to go, not the programs of the user
                    let f = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY);
                    if f >= 0 {
                        libc::write(f, first.as_ptr().cast(), first.len());
                        libc::close(f);
                    }
                    if libc::getppid() as u32 != parent { Err(std::io::ErrorKind::Interrupted.into()) } else { Ok(()) }
                });
            }
        }
        let mut child = c.spawn().map_err(|e| Error::other(format!("the generator does not start ({e}): {program}. Call gen.setup to install it again")))?;
        let (send, lines) = mpsc::channel();
        let pipes: [Option<Box<dyn Read + Send>>; 2] = [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
        for mut p in pipes.into_iter().flatten() {
            let send = send.clone();
            std::thread::spawn(move || {
                // progress bars begin with a carriage return and end without a line break
                let (mut buf, mut line, mut told) = ([0u8; 4096], vec![], 0);
                while let Ok(n @ 1..) = p.read(&mut buf) {
                    for b in &buf[..n] {
                        if *b == b'\n' || *b == b'\r' {
                            if line.len() > told && send.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                                return;
                            }
                            line.clear();
                            told = 0;
                        } else if line.len() < 4096 {
                            line.push(*b);
                        }
                    }
                    if line.len() > told && line.windows(4).any(|w| w == b"s/it" || w == b"it/s") {
                        told = line.len();
                        _ = send.send(String::from_utf8_lossy(&line).into_owned());
                    }
                }
                if line.len() > told {
                    _ = send.send(String::from_utf8_lossy(&line).into_owned());
                }
            });
        }
        Ok(Running { child, lines })
    }
    /// Until it ends. `hear` gets every line, `alive` is asked several times per second.
    fn wait(&mut self, mut hear: impl FnMut(&str), mut alive: impl FnMut() -> bool) -> Result<std::process::ExitStatus> {
        let mut open = true;
        loop {
            if open {
                match self.lines.recv_timeout(Duration::from_millis(100)) {
                    Ok(l) => {
                        hear(&l);
                        self.lines.try_iter().for_each(|l| hear(&l));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => open = false,
                }
            } else if let Some(s) = self.child.try_wait().map_err(|e| Error::other(format!("the generator was lost: {e}")))? {
                return Ok(s);
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !alive() {
                self.stop();
                return Err(Error::other("cancelled"));
            }
        }
    }
    fn stop(&mut self) {
        #[cfg(unix)]
        // SAFETY: the process group belongs to this child, which has not been waited for yet.
        unsafe {
            if self.child.try_wait().is_ok_and(|s| s.is_none()) {
                libc::kill(-(self.child.id() as i32), libc::SIGKILL);
            }
        }
        _ = self.child.kill();
        _ = self.child.wait();
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What went wrong, in words that say what to do.
fn explain(log: &[String], status: std::process::ExitStatus, &Job { home, cheaper, main, again, .. }: &Job) -> Error {
    let all = log.join("\n").to_lowercase();
    let any = |w: &[&str]| w.iter().any(|w| all.contains(w));
    // the check before a part of the weights is loaded: as a warning it is harmless, as an error it is the end
    let checked = all.lines().any(|l| l.contains("[e]") && l.contains("memory precheck"));
    if checked || any(&["failed to allocate", "alloc failed", "insufficient memory", "out of memory", "erroroutofdevicememory"]) {
        again.set(true);
        return Error::other(format!("the graphics card ran out of memory while it worked; another program took some of it. {}. Close other programs that use the card{cheaper}", users(home)));
    }
    #[cfg(unix)]
    if std::os::unix::process::ExitStatusExt::signal(&status) == Some(libc::SIGKILL) || status.code() == Some(137) {
        again.set(true);
        let free = main_memory(home).map_or(String::new(), |m| format!(", {} are free now", gb(m)));
        return Error::other(format!("the computer ran out of memory (RAM), so the system stopped the generator. It needs {} for itself{free}; what is free beyond that keeps its weights, and with little of it everything gets slow. Close other programs{cheaper}", gb(main)));
    }
    if any(&["no space left", "cannot write"]) {
        return Error::other(format!("the disk is full: the generator needs about 1 GB for a moment in {}", home.display()));
    }
    if any(&["no usable gpu backend", "cuda init failed", "cuda_error", "no cuda-capable"]) {
        return Error::unsupported("the generator cannot use the graphics card: it needs an NVIDIA card with a driver of version 570 or later");
    }
    if any(&["cannot open shared object", "libgomp"]) {
        let l = log.iter().rev().find(|l| l.contains("shared object")).cloned().unwrap_or_default();
        return Error::other(format!("the generator misses a library ({}); call gen.setup, it installs what is missing", l.trim()));
    }
    if any(&["failed to open gguf", "failed to load", "invalid magic"]) {
        return Error::other("a weights file of the generator is missing or damaged; call gen.setup with \"confirm\": true to load it anew");
    }
    if any(&["cannot load", "failed to load image"]) {
        return Error::invalid("the generator could not read the prepared picture; try a PNG or JPEG file");
    }
    again.set(true);
    let last: Vec<&str> = log.iter().rev().map(|l| l.trim()).filter(|l| !l.is_empty() && !l.contains("dbg]")).take(3).collect();
    let how = match status.code() {
        Some(0) => "ended without a result".to_string(),
        Some(c) => format!("ended with error {c}"),
        None => "was stopped by the system".to_string(),
    };
    let free = [card(home).map(|c| format!("{} of {} on the card", gb(c.free), gb(c.total))), main_memory(home).map(|m| format!("{} of main memory", gb(m)))];
    let free = free.into_iter().flatten().collect::<Vec<_>>().join(" and ");
    Error::other(format!("the generator {how}; last words: \"{}\". Free now: {free}. The whole log is in {}. Try again, or another \"seed\"{cheaper}", last.into_iter().rev().collect::<Vec<_>>().join(" | "), home.join("last.log").display()))
}
/// Only one generator at a time on this computer: two do not fit on the card.
fn turn(home: &Path, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<std::fs::File> {
    let path = home.join("jobs/lock");
    std::fs::create_dir_all(home.join("jobs")).map_err(|e| Error::io(home, e))?;
    let f = std::fs::File::create(&path).map_err(|e| Error::io(&path, e))?;
    while f.try_lock().is_err() {
        if !progress(0.0, "Waiting for another model to finish") {
            return Err(Error::other("cancelled"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(f)
}
fn space(home: &Path, need: u64) -> Result<()> {
    match free_space(home) {
        Some(f) if f < need => Err(Error::other(format!("the disk is full: this needs {} for a moment, {} are free on the disk of {}", size(need), size(f), home.display()))),
        _ => Ok(()),
    }
}
/// Is a pack installed? The error says how to get it. For checking before other work is done.
pub fn ready(pack: Pack) -> Result<()> {
    program(&home(), pack).map(|_| ())
}
/// The program of a pack, or an error that says how to get it.
fn program(home: &Path, pack: Pack) -> Result<PathBuf> {
    supported()?;
    let gone = missing(home, &[pack]);
    if !gone.is_empty() {
        let bytes = gone.iter().map(|f| f.bytes).sum();
        let what = match pack {
            Pack::Draft => "Making models from pictures",
            Pack::Good => "The quality \"good\"",
            Pack::Words => "Painting pictures",
            Pack::Views => "Drawing a subject in another pose or from another side",
            Pack::Motion => "Drawing movement",
            Pack::Guided => "Drawing the movement of a scene",
        };
        return Err(Error::other(format!("{what} needs a download of {} first. gen.setup {{\"for\": \"{}\"}} lists the files and licences, with \"confirm\": true it loads them", size(bytes), pack.name())));
    }
    let proof = setup::FILES.iter().find(|f| f.is_for(&[pack]) && !f.proof.is_empty()).unwrap();
    find(&home.join(proof.path), proof.proof).ok_or_else(|| Error::other("the generator is gone; call gen.setup"))
}
/// How a job went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    pub seconds: f32,
    /// most graphics memory in use beyond what was in use before, megabytes
    pub memory: u64,
}
struct Watch {
    stop: mpsc::Sender<()>,
    thread: std::thread::JoinHandle<u64>,
}
impl Watch {
    fn start(home: &Path, before: u64) -> Watch {
        let (stop, end) = mpsc::channel();
        let home = home.to_path_buf();
        let thread = std::thread::spawn(move || {
            let mut least = before;
            while let Err(mpsc::RecvTimeoutError::Timeout) = end.recv_timeout(Duration::from_millis(1000)) {
                least = least.min(card(&home).map_or(before, |c| c.free));
            }
            before - least
        });
        Watch { stop, thread }
    }
    fn end(self) -> u64 {
        _ = self.stop.send(());
        self.thread.join().unwrap_or(0)
    }
}
/// What must be there when the program has ended.
enum Expect<'a> {
    File(&'a Path),
    /// so many PNG files in a folder
    Pictures(&'a Path, usize),
}
struct Job<'a> {
    home: &'a Path,
    /// graphics memory that was free before, megabytes
    free: u64,
    expect: Expect<'a>,
    /// usual time, seconds
    expected: f32,
    /// what to try when memory runs out: ", or ..."
    cheaper: &'a str,
    /// main memory that it needs for itself, megabytes
    main: u64,
    /// set when another try is worth it
    again: &'a Cell<bool>,
}
/// Progress goes on a little between two signs of life, which may be minutes apart: `quiet` seconds after `f`
/// of a job that takes `whole` seconds.
fn creep(f: f32, quiet: f32, whole: f32) -> f32 {
    let most = 0.1 * (1.0 - f);
    f + most * (1.0 - (-quiet / (whole * most).max(1.0)).exp())
}
/// Run one program and turn its lines into progress.
fn run(c: Command, job: &Job, mut step: impl FnMut(&str) -> Option<(f32, String)>, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<Cost> {
    let &Job { home, free, expected, cheaper, .. } = job;
    let start = Instant::now();
    let mut log: Vec<String> = vec![format!("{c:?}")];
    let watch = Watch::start(home, free);
    let mut p = Running::start(c, home)?;
    let now = std::cell::RefCell::new((0.0f32, "Starting".to_string(), Instant::now()));
    let mut shown = 0.0f32;
    let mut told = Instant::now() - Duration::from_secs(9);
    let (mut full, mut enough) = (false, Instant::now());
    let r = p.wait(
        |l| {
            log.push(format!("{:8.2} {l}", start.elapsed().as_secs_f32()));
            if let Some((f, what)) = step(l) {
                *now.borrow_mut() = (f, what, Instant::now());
            }
        },
        || {
            if told.elapsed() < Duration::from_millis(500) {
                return true;
            }
            told = Instant::now();
            // better to give up here than to let the whole computer stand still; a short need of another
            // program passes
            let m = main_memory(home).unwrap_or(u64::MAX);
            if m >= RESERVE / 2 {
                enough = told;
            } else if m < RESERVE / 5 || enough.elapsed() > Duration::from_secs(15) {
                full = true;
                return false;
            }
            let (f, what, heard) = &*now.borrow();
            let t = start.elapsed().as_secs_f32();
            // first the usual time, later the pace of this run: a card may be slow, and nothing ends because of it
            let own = if *f > 0.02 { t / f } else { expected };
            shown = shown.max(creep(*f, heard.elapsed().as_secs_f32(), own.max(expected)));
            let left = ((expected * (1.0 - shown) + own * shown) * (1.0 - shown)).max(1.0);
            progress(shown, &format!("{what}, about {} left", clock(left)))
        },
    );
    drop(p);
    let memory = watch.end();
    _ = std::fs::write(home.join("last.log"), log.join("\n"));
    if full {
        job.again.set(true);
        return Err(Error::other(format!("the main memory was nearly full, so the generator was stopped before the computer stood still. Close other programs{cheaper}")));
    }
    let status = r?;
    // it says "fine" also when it could not write
    let there = match job.expect {
        Expect::File(p) => std::fs::metadata(p).is_ok_and(|m| m.len() > 0),
        Expect::Pictures(dir, n) => drawings_in(dir).len() >= n,
    };
    if !status.success() || !there {
        return Err(explain(&log, status, job));
    }
    Ok(Cost { seconds: start.elapsed().as_secs_f32(), memory })
}
/// "2 min 10 s"
pub fn clock(s: f32) -> String {
    let s = s.round() as u32;
    if s < 60 { format!("{s} s") } else if s < 600 { format!("{} min {} s", s / 60, s % 60 / 10 * 10) } else { format!("{} min", s / 60) }
}

// ---------------------------------------------------------------- picture to model

/// The stages as the program names them, what they are called for people, and when they end as part of
/// the whole time.
const STAGES: [(&str, &str, f32, f32); 7] = [
    ("preprocess", "Looking at the picture", 0.05, 0.02),
    ("DINOv3", "Looking at the picture", 0.08, 0.03),
    ("sparse-structure", "Finding the rough shape", 0.38, 0.1),
    ("shape SLAT", "Shaping", 0.52, 0.4),
    ("shape decode", "Building the surface", 0.65, 0.52),
    ("texture SLAT", "Colouring", 0.85, 0.85),
    ("write", "Writing the model", 1.0, 1.0),
];
/// Reads the lines of `trellis-cli`.
pub struct Stages {
    fine: bool,
    now: usize,
}
impl Stages {
    pub fn new(q: Quality) -> Stages {
        Stages { fine: q != Quality::Draft, now: 0 }
    }
    fn end(&self, i: usize) -> f32 {
        if self.fine { STAGES[i].3 } else { STAGES[i].2 }
    }
    /// How far it is after this line, 0 to 1, and what it is doing.
    pub fn hear(&mut self, line: &str) -> Option<(f32, String)> {
        let l = line.trim();
        if l.starts_with('[') && l.as_bytes().get(2) == Some(&b'/') {
            self.now = STAGES.iter().rposition(|s| l.contains(s.0)).unwrap_or(self.now).max(self.now);
            let from = if self.now == 0 { 0.0 } else { self.end(self.now - 1) };
            return Some((from, STAGES[self.now].1.into()));
        }
        // "[flow] [####......]  5/12   14.4s"
        let bar = l.strip_prefix("[flow] [")?;
        let (done, all) = bar.split(']').nth(1)?.split_whitespace().next()?.split_once('/')?;
        let (done, all): (f32, f32) = (done.parse().ok()?, all.parse().ok()?);
        let (from, to) = (if self.now == 0 { 0.0 } else { self.end(self.now - 1) }, self.end(self.now));
        // the fine shape is made in two passes
        Some((from + (to - from) * 0.95 * done / all.max(1.0), format!("{}, step {done} of {all}", STAGES[self.now].1)))
    }
}

/// A model as the generator wrote it.
#[derive(Debug)]
pub struct Made {
    /// binary glTF with colours, roughness and metal; about one unit large, standing around the origin
    pub glb: PathBuf,
    pub cost: Cost,
    /// holds the file
    pub scratch: Scratch,
}
#[derive(Clone, Debug)]
pub struct Order<'a> {
    /// PNG with the subject cut out (alpha)
    pub picture: &'a Path,
    pub quality: Quality,
    pub seed: u64,
    /// colours too, not only the shape
    pub texture: bool,
}
pub fn model(o: &Order, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<Made> {
    let home = home();
    let program = program(&home, o.quality.pack())?;
    space(&home, if o.quality == Quality::Draft { 500_000_000 } else { 1_200_000_000 })?;
    let _turn = turn(&home, progress)?;
    let cheaper = if o.quality == Quality::Draft { "" } else { ", or use \"quality\": \"draft\", which needs less" };
    let scratch = Scratch::new(&home)?;
    let glb = scratch.0.join("model.glb");
    let cost = patient(&home, o.quality.memory(), cheaper, progress, |card, again, progress| {
        main_room(&home, o.quality.main_memory(), cheaper, progress)?;
        let mut c = Command::new(&program);
        c.arg(o.picture).arg(&glb).arg("--models").arg(home.join("models")).args(["--require-gpu", "--webp", "off", "--seed"]).arg((o.seed % (1 << 31)).to_string()).args(o.quality.args()).current_dir(&scratch.0);
        if !o.texture {
            c.arg("--no-texture");
        }
        let mut stages = Stages::new(o.quality);
        run(c, &Job { home: &home, free: card.free, expect: Expect::File(&glb), expected: o.quality.seconds(), cheaper, main: o.quality.main_memory(), again }, |l| stages.hear(l), progress)
    })?;
    // the point cloud is 50 to 200 MB that nobody reads
    _ = std::fs::remove_file(scratch.0.join("model.ply"));
    Ok(Made { glb, cost, scratch })
}
/// Cut the subject out: a PNG with alpha at `to`.
pub fn cutout(picture: &Path, to: &Path, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<()> {
    let home = home();
    let program = program(&home, Pack::Draft)?;
    let _turn = turn(&home, progress)?;
    let card = room(&home, 1500, "", progress)?;
    main_room(&home, 2000, "", progress)?;
    let scratch = Scratch::new(&home)?;
    let out = scratch.0.join("model.glb");
    let made = scratch.0.join("model_cutout.png");
    let mut c = Command::new(program);
    c.arg(picture).arg(&out).arg("--models").arg(home.join("models")).args(["--require-gpu", "--bg-removal", "birefnet", "--bg-only"]).current_dir(&scratch.0);
    run(c, &Job { home: &home, free: card.free, expect: Expect::File(&made), expected: 12.0, cheaper: "", main: 2000, again: &Cell::new(false) }, |_| Some((0.3, "Cutting out the subject".into())), progress)?;
    std::fs::copy(&made, to).map(|_| ()).map_err(|e| Error::io(to, e))
}

// ---------------------------------------------------------------- words to picture

/// A picture to paint.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    pub prompt: &'a str,
    pub width: u32,
    pub height: u32,
    pub seed: u64,
    /// start from this picture; how much of it may change, 0..1
    pub from: Option<(&'a Path, f32)>,
    /// white where the picture may change
    pub mask: Option<&'a Path>,
    /// this many pictures, with seeds that follow each other
    pub count: u32,
}
/// Paint pictures into the folder `to`; their paths in the order of the seeds.
pub fn pictures(o: &Words, to: &Path, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<(Vec<PathBuf>, Cost)> {
    let home = home();
    let program = program(&home, Pack::Words)?;
    space(&home, 200_000_000)?;
    let _turn = turn(&home, progress)?;
    let scratch = Scratch::new(&home)?;
    let count = o.count.clamp(1, 16);
    let m = |n: &str| home.join("models").join(n);
    let cost = patient(&home, 5200, "", progress, |card, again, progress| {
        // the weights are read from the disk as they are needed: 1.2 GB of its own, and air for the file
        main_room(&home, 3000, "", progress)?;
        let mut c = Command::new(&program);
        c.arg("--diffusion-model").arg(m("z_image_turbo.gguf")).arg("--vae").arg(m("z_image_vae.safetensors")).arg("--llm").arg(m("qwen3_4b.gguf"));
        c.args(["--cfg-scale", "1.0", "--steps", "8", "--sampling-method", "euler", "--offload-to-cpu", "--mmap", "--diffusion-fa", "--rng", "cpu"]);
        c.args(["-W", &o.width.to_string(), "-H", &o.height.to_string(), "-s", &(o.seed % (1 << 31)).to_string(), "-b", &count.to_string()]);
        if let Some((p, strength)) = o.from {
            c.arg("-i").arg(p).args(["--strength", &strength.clamp(0.05, 1.0).to_string()]);
        }
        if let Some(p) = o.mask {
            c.arg("--mask").arg(p);
        }
        c.arg("-p").arg(plain(o.prompt)).arg("-o").arg(scratch.0.join("p_%03d.png")).current_dir(&scratch.0);
        let mut heard = Painting { count, ..Default::default() };
        run(c, &Job { home: &home, free: card.free, expect: Expect::Pictures(&scratch.0, count as usize), expected: 12.0 + 20.0 * count as f32, cheaper: "", main: 3000, again }, |l| heard.hear(l), progress)
    })?;
    std::fs::create_dir_all(to).map_err(|e| Error::io(to, e))?;
    let mut all = vec![];
    for (i, p) in drawings_in(&scratch.0).iter().enumerate() {
        let t = to.join(format!("{}-{i}.png", scratch.0.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::copy(p, &t).map_err(|e| Error::io(&t, e))?;
        all.push(t);
    }
    Ok((all, cost))
}
// ---------------------------------------------------------------- a picture after pictures

/// What a new picture looks at.
#[derive(Clone, Debug)]
pub enum After {
    File(PathBuf),
    /// one that was made before it in the same call
    Made(usize),
}
/// A new picture that keeps what is seen in others: the same figure from behind, or with empty hands.
#[derive(Clone, Debug)]
pub struct View {
    /// what is to be seen, in whole sentences
    pub prompt: String,
    /// up to four, the most important first
    pub after: Vec<After>,
    pub seed: u64,
    /// pixels per side, a multiple of 16; [`VIEW`] for what a model is made from
    pub size: u32,
}
/// The script for a list of views; words and paths are given beside it, so nothing in them is a command.
fn view_script(list: &[View], dir: &Path) -> (String, Vec<String>) {
    let (mut vars, mut words, mut draw, mut args) = (String::new(), String::new(), String::new(), vec![]);
    for (i, v) in list.iter().enumerate() {
        let mut from = vec![];
        for (k, a) in v.after.iter().enumerate() {
            vars += &format!("    r{i}_{k} = \"\"\n");
            from.push(format!("r{i}_{k}"));
            args.push(format!("r{i}_{k}={}", match a { After::File(p) => p.clone(), After::Made(j) => dir.join(format!("v_{j:03}.png")) }.display()));
        }
        vars += &format!("    p{i} = \"\"\n    o{i} = \"\"\n");
        args.push(format!("p{i}={}", plain(&v.prompt)));
        args.push(format!("o{i}={}", dir.join(format!("v_{i:03}.png")).display()));
        words += &format!("    w{i} = encode_prompt(text, p{i}, width = {size}, height = {size})\n", size = v.size);
        draw += &format!("    draw(model, vae, w{i}, [{}], {}, {size}, {size}, o{i})\n", from.join(", "), v.seed % (1 << 31), size = v.size);
    }
    (include_str!("edit.dgl").replace("#VARS\n", &vars).replace("#WORDS\n", &words).replace("#DRAW\n", &draw), args)
}
/// Pixels per side of a view.
pub const VIEW: u32 = 1024;
/// Draw views one after the other; the weights are loaded once. The pictures lie in the folder `to`.
pub fn views(list: &[View], to: &Path, progress: &mut dyn FnMut(f32, &str) -> bool) -> Result<(Vec<PathBuf>, Cost)> {
    if let Some(i) = list.iter().enumerate().position(|(i, v)| v.after.is_empty() || v.after.len() > 4 || v.after.iter().any(|a| matches!(a, After::Made(j) if *j >= i))) {
        return Err(Error::invalid(format!("view {} needs one to four pictures to look at, made before it", i + 1)));
    }
    let home = home();
    let program = program(&home, Pack::Views)?;
    space(&home, 200_000_000)?;
    let _turn = turn(&home, progress)?;
    let scratch = Scratch::new(&home)?;
    let (text, args) = view_script(list, &scratch.0);
    let script = scratch.0.join("edit.dgl");
    std::fs::write(&script, text).map_err(|e| Error::io(&script, e))?;
    let m = |n: &str| home.join("models").join(n).display().to_string();
    let count = list.len();
    let cost = patient(&home, 5200, "", progress, |card, again, progress| {
        main_room(&home, 3000, "", progress)?;
        let mut c = Command::new(&program);
        c.args(["-M", "dgl", "--script"]).arg(&script);
        for a in [("model_path", m("flux2_klein_4b.gguf")), ("text_path", m("qwen3_4b.gguf")), ("vae_path", m("flux2_vae.safetensors"))].map(|(k, v)| format!("{k}={v}")).iter().chain(&args) {
            c.arg("--dgl-arg").arg(a);
        }
        c.args(["--mmap", "--diffusion-fa", "--max-vram", &format!("{:.1}", card.free.saturating_sub(300).min(6144) as f32 / 1024.0)]).current_dir(&scratch.0);
        let mut heard = Painting { count: count as u32, ..Default::default() };
        run(c, &Job { home: &home, free: card.free, expect: Expect::Pictures(&scratch.0, count), expected: 6.0 + 9.0 * count as f32, cheaper: "", main: 3000, again }, |l| heard.hear(l), progress)
    })?;
    std::fs::create_dir_all(to).map_err(|e| Error::io(to, e))?;
    let mut all = vec![];
    for (i, p) in drawings_in(&scratch.0).iter().enumerate() {
        let t = to.join(format!("{}-{i}.png", scratch.0.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::copy(p, &t).map_err(|e| Error::io(&t, e))?;
        all.push(t);
    }
    Ok((all, cost))
}

/// The program reads `<lora:...>` in the words as a command; words are only words here.
fn plain(prompt: &str) -> String {
    prompt.replace(['<', '>'], " ")
}
/// The PNG files of a folder in order.
fn drawings_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    v.sort();
    v
}
/// "|=====>   | 3/8 -   2.00s/it": loading has bars too, but in MB/s.
fn bar(l: &str) -> Option<(u32, u32)> {
    if !(l.contains("s/it") || l.contains("it/s")) {
        return None;
    }
    let (a, b) = l.rsplit('|').next()?.split_whitespace().next()?.split_once('/')?;
    Some((a.parse().ok()?, b.parse().ok().filter(|b| *b > 0)?))
}
#[derive(Default)]
struct Painting {
    count: u32,
    done: u32,
    last: u32,
}
impl Painting {
    fn hear(&mut self, l: &str) -> Option<(f32, String)> {
        let n = self.count.max(1);
        let which = |i: u32| if n > 1 { format!(" {} of {n}", i + 1) } else { String::new() };
        if l.contains("vae_decode") || l.contains("decoding") || l.contains("sample completed") {
            return Some((0.93, "Developing the picture".into()));
        }
        let (a, b) = bar(l)?;
        if a < self.last {
            self.done = (self.done + 1).min(n - 1);
        }
        self.last = a;
        Some((0.25 + 0.65 * (self.done as f32 + a as f32 / b as f32) / n as f32, format!("Painting{}, step {a} of {b}", which(self.done))))
    }
}

/// Most drawings that fit on a card with 8 GB: from 49 on a single block needs more than it has.
pub const MOST_DRAWINGS: usize = 33;
/// Drawings per second that the model was trained with.
pub const DRAWINGS_PER_SECOND: usize = 16;
/// The model draws 4 at a time after the first: 5, 9, 13 .. 33.
pub fn drawings(seconds: f32) -> Result<usize> {
    let most = MOST_DRAWINGS as f32 / DRAWINGS_PER_SECOND as f32;
    if !(seconds > 0.0) || seconds > most {
        return Err(Error::invalid(format!("\"seconds\" is {seconds}; one piece has at most 2.0 seconds ({MOST_DRAWINGS} drawings, more do not fit on a card with 8 GB). For a longer movement make another key picture in the middle and call gen.motion twice: the first with \"to\", the second with that picture as \"from\"")));
    }
    let n = (seconds * DRAWINGS_PER_SECOND as f32 / 4.0).round() as usize * 4 + 1;
    Ok(n.clamp(5, MOST_DRAWINGS))
}
/// The size nearest to a picture that the model can draw: about as many pixels as 832 x 464, sides in
/// steps of 16.
pub fn motion_size(w: u32, h: u32) -> (u32, u32) {
    let (most, ratio) = (832.0 * 464.0, (w.max(1) as f32 / h.max(1) as f32).clamp(0.4, 2.5));
    let side = |v: f32| ((v / 16.0).round() as u32).max(16) * 16;
    let a = side((most * ratio).sqrt());
    let mut b = side(a as f32 / ratio);
    while (a * b) as f32 > most * 1.001 {
        b -= 16;
    }
    (a, b)
}
/// A movement to draw, from one picture or between two. The pictures have `size` already.
#[derive(Clone, Copy, Debug)]
pub struct Motion<'a> {
    pub prompt: &'a str,
    pub from: &'a Path,
    pub to: Option<&'a Path>,
    pub drawings: usize,
    pub size: (u32, u32),
    pub seed: u64,
}
/// Draw it. The drawings stay in a folder that is deleted when `use_it` returns.
pub fn motion<T>(o: &Motion, progress: &mut dyn FnMut(f32, &str) -> bool, use_it: impl FnOnce(&[PathBuf], Cost) -> Result<T>) -> Result<T> {
    let home = home();
    let program = program(&home, Pack::Motion)?;
    let n = o.drawings;
    if n > MOST_DRAWINGS || n % 4 != 1 {
        return Err(Error::invalid(format!("{n} drawings: the model makes 5, 9, 13 .. {MOST_DRAWINGS}")));
    }
    space(&home, 300_000_000)?;
    let _turn = turn(&home, progress)?;
    let cheaper = if n > 17 { ", or use fewer \"seconds\": 1.0 needs less" } else { "" };
    let scratch = Scratch::new(&home)?;
    let m = |n: &str| home.join("models").join(n);
    let cost = patient(&home, motion_memory(n), cheaper, progress, |card, again, progress| {
        main_room(&home, MOTION_MAIN, "", progress)?;
        let mut c = Command::new(&program);
        c.args(["-M", "vid_gen", "--diffusion-model"]).arg(m("animegen_low_Q4_K_M.gguf")).arg("--high-noise-diffusion-model").arg(m("animegen_high_Q4_K_M.gguf"));
        c.arg("--vae").arg(m("wan_2.1_vae.safetensors")).arg("--t5xxl").arg(m("umt5-xxl-encoder-Q5_K_M.gguf")).arg("--lora-model-dir").arg(m("loras"));
        c.arg("-p").arg(format!("Japanese anime style, {}<lora:lora_i2v4_low:1><lora:|high_noise|lora_i2v4_high:1>", plain(o.prompt)));
        c.arg("-i").arg(o.from);
        if let Some(t) = o.to {
            c.arg("--end-img").arg(t);
        }
        // two steps must plan the movement: with one, nothing moves and then everything at once
        c.args(["--cfg-scale", "1.0", "--sampling-method", "euler", "--steps", "2", "--high-noise-steps", "2", "--flow-shift", "3.0"]);
        c.args(["-W", &o.size.0.to_string(), "-H", &o.size.1.to_string(), "--video-frames", &n.to_string(), "--fps", &DRAWINGS_PER_SECOND.to_string()]);
        c.args(["--offload-to-cpu", "--mmap", "--diffusion-fa", "--vae-tiling", "--max-vram", &format!("{:.1}", (card.free.saturating_sub(300) as f32 / 1024.0).min(6.0)), "--seed", &(o.seed % (1 << 31)).to_string()]);
        c.arg("-o").arg(scratch.0.join("d_%03d.png")).current_dir(&scratch.0);
        let mut heard = Drawing::default();
        run(c, &Job { home: &home, free: card.free, expect: Expect::Pictures(&scratch.0, n), expected: 50.0 + 5.0 * n as f32, cheaper, main: MOTION_MAIN, again }, |l| heard.hear(l), progress)
    })?;
    use_it(&drawings_in(&scratch.0), cost)
}
/// Graphics memory for so many drawings, megabytes.
pub fn motion_memory(drawings: usize) -> u64 {
    3600 + 55 * drawings as u64
}
const MOTION_MAIN: u64 = 3500;
/// Draw a piece of film along a guide. `prepare` writes the folders `keep` and `guide` and `mask.npy`
/// into the folder it gets; what it hears is how much can be drawn at once with the memory that is free:
/// pixels / 256 x packs of pictures. It answers with the size and the number of pictures. `use_it` gets
/// the file with the drawn pictures; everything is deleted when it returns.
pub fn guided<T>(prompt: &str, seed: u64, progress: &mut dyn FnMut(f32, &str) -> bool, prepare: impl FnOnce(&Path, f32) -> Result<((u32, u32), usize)>, use_it: impl FnOnce(&Path, Cost) -> Result<T>) -> Result<T> {
    let home = home();
    let program = program(&home, Pack::Guided)?;
    space(&home, 1_000_000_000)?;
    let _turn = turn(&home, progress)?;
    let cheaper = "; the parts that are finished are kept, and the same call goes on with the next";
    let scratch = Scratch::new(&home)?;
    let ((w, h), n) = prepare(&scratch.0, GUIDED_LOAD)?;
    let script = scratch.0.join("follow.dgl");
    std::fs::write(&script, include_str!("follow.dgl")).map_err(|e| Error::io(&script, e))?;
    let out = scratch.0.join("drawn.npy");
    let m = |n: &str| home.join("models").join(n).display().to_string();
    let here = |n: &str| scratch.0.join(n).display().to_string();
    let load = (w * h / 256) as f32 * ((n - 1) / 4 + 1) as f32;
    let cost = patient(&home, GUIDED_LEAST, cheaper, progress, |card, again, progress| {
        main_room(&home, GUIDED_MAIN, cheaper, progress)?;
        let mut c = Command::new(&program);
        c.args(["-M", "dgl", "--script"]).arg(&script);
        for (k, v) in [
            ("model_path", m("vace_low_Q4_K_S.gguf")),
            ("high_model_path", m("vace_high_Q4_K_S.gguf")),
            ("text_path", m("umt5-xxl-encoder-Q5_K_M.gguf")),
            ("vae_path", m("wan_2.1_vae.safetensors")),
            ("low_lora", m("loras/lora_t2v4_low.safetensors")),
            ("high_lora", m("loras/lora_t2v4_high.safetensors")),
            ("keep_dir", here("keep")),
            ("guide_dir", here("guide")),
            ("mask_path", here("mask.npy")),
            ("ref_path", here("keep/0000.png")),
            ("output_path", out.display().to_string()),
            ("prompt", format!("Japanese anime style, 2D animation, clean line art, {}", plain(prompt))),
            ("negative_prompt", "3d, cg, photo".into()),
            ("use_ref", "0".into()),
            ("strength", "1.0".into()),
            ("seed", (seed % (1 << 31)).to_string()),
            ("width", w.to_string()),
            ("height", h.to_string()),
            ("frames", n.to_string()),
            ("low_steps", "2".into()),
            ("high_steps", "2".into()),
            ("shift", "5.0".into()),
        ] {
            c.arg("--dgl-arg").arg(format!("{k}={v}"));
        }
        c.args(["--mmap", "--diffusion-fa", "--max-vram", &format!("{:.1}", card.free.saturating_sub(300).min(6144) as f32 / 1024.0)]).current_dir(&scratch.0);
        let mut heard = Drawing::default();
        run(c, &Job { home: &home, free: card.free, expect: Expect::File(&out), expected: 60.0 + load * 0.018, cheaper, main: GUIDED_MAIN, again }, |l| heard.hear(l), progress)
    })?;
    use_it(&out, cost)
}
/// Draw pictures again with thin clean lines, four times as large (Real-ESRGAN for anime). `use_it` gets the
/// number and the file of each; the files are deleted when it returns.
pub fn crisp(from: &[PathBuf], progress: &mut dyn FnMut(f32, &str) -> bool, use_it: &mut dyn FnMut(usize, &Path) -> Result<()>) -> Result<Cost> {
    let home = home();
    let program = program(&home, Pack::Guided)?;
    space(&home, 100_000_000)?;
    let _turn = turn(&home, progress)?;
    let mut cost = Cost::default();
    for (i, f) in from.iter().enumerate() {
        let scratch = Scratch::new(&home)?;
        let out = scratch.0.join("crisp.png");
        let words = format!("Making the lines crisp, drawing {} of {}", i + 1, from.len());
        let one = patient(&home, CRISP_LEAST, "", &mut |k, _| progress((i as f32 + k) / from.len() as f32, &words), |card, again, progress| {
            main_room(&home, 900, "", progress)?;
            let mut c = Command::new(&program);
            c.args(["-M", "upscale", "--upscale-tile-size", "256", "--upscale-model"]).arg(home.join("models").join(CRISP)).arg("-i").arg(f).arg("-o").arg(&out).current_dir(&scratch.0);
            run(c, &Job { home: &home, free: card.free, expect: Expect::File(&out), expected: 5.0, cheaper: "", main: 900, again }, |l| bar(l).map(|(a, b)| (0.95 * a as f32 / b as f32, String::new())), progress)
        })?;
        cost = Cost { seconds: cost.seconds + one.seconds, memory: cost.memory.max(one.memory) };
        use_it(i, &out)?;
    }
    Ok(cost)
}
pub(crate) const CRISP: &str = "RealESRGAN_x4plus_anime_6B.pth";
const CRISP_LEAST: u64 = 2300;
/// Measured: with 6 GB for the model 9600 works and 13600 does not. With 5 GB it ends at once: smaller numbers
/// do not help.
const GUIDED_LOAD: f32 = 9600.0;
const GUIDED_LEAST: u64 = 6450;
/// Measured in nine runs: the painter 2.2 GB at most, and the pictures here.
const GUIDED_MAIN: u64 = 2700;
/// The keys are read, two steps plan the movement, two draw the details, then the pictures are decoded.
#[derive(Default)]
struct Drawing {
    done: u32,
    last: u32,
    /// lots of weights that this step has loaded
    lots: Option<i32>,
}
impl Drawing {
    fn hear(&mut self, l: &str) -> Option<(f32, String)> {
        const STEPS: [f32; 5] = [0.1, 0.44, 0.58, 0.71, 0.84];
        if l.contains("sampling started") {
            self.lots = Some(0);
        }
        if let (Some(n), true, Some(to)) = (&mut self.lots, l.contains("memory-mapped") && !l.contains(" (0."), STEPS.get(self.done as usize + 1)) {
            *n += 1;
            let what = if self.done < 2 { "Planning the movement, step 1 of 2" } else { "Drawing the details, step 1 of 2" };
            let from = STEPS[self.done as usize];
            return Some((from + (to - from) * (1.0 - 0.8f32.powi(*n)), what.into()));
        }
        let (a, b) = bar(l)?;
        // reading and decoding go in tiles, with bars of their own
        if b != 2 {
            let k = a as f32 / b as f32;
            return if self.done == 0 { Some((0.1 * k, "Reading the pictures".into())) } else if self.done >= 4 { Some((0.84 + 0.15 * k, "Developing the drawings".into())) } else { None };
        }
        if a != self.last {
            self.done = (self.done + 1).min(4);
        }
        self.last = a;
        let what = ["Planning the movement, step 2 of 2", "Drawing the details, step 1 of 2", "Drawing the details, step 2 of 2", "Developing the drawings"][self.done as usize - 1];
        // the first step also loads 9 GB of weights
        self.lots = self.lots.map(|_| 0);
        Some((STEPS[self.done as usize], what.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_progress() {
        let mut s = Stages::new(Quality::Draft);
        let mut last = 0.0;
        for l in ["[1/6] preprocess /x/car.png (BiRefNet bg removal, 512)", "[trellis:dbg] load birefnet.gguf 1946.7 ms", "[2/6] DINOv3 conditioning", "[3/6] sparse-structure flow + decode", "      [flow] [######..............]  4/12   11.6s  ~23s left", "      [flow] [####################] 12/12   30.7s  ~0s left", "[4/7] shape SLAT flow (512)", "      [flow] [###.................]  2/12    2.4s  ~12s left", "[5/7] FlexiDualGrid shape decode -> mesh @res512", "[6/7] texture SLAT flow + PBR decode", "[7/7] write /x/plant.glb"] {
            if let Some((f, what)) = s.hear(l) {
                assert!(f >= last && f < 1.0, "{l}: {f} after {last}");
                last = f;
                if l.contains("4/12") {
                    assert_eq!(what, "Finding the rough shape, step 4 of 12");
                }
            }
        }
        assert!(last > 0.8);
        let mut p = Painting { count: 1, ..Default::default() };
        assert_eq!(p.hear("  |==================>        | 3/8 -   2.00s/it - ETA 00:20").unwrap().1, "Painting, step 3 of 8");
        assert!(p.hear("  |####    | 86/386 -   1.26GB/s").is_none());
        // the same bar may be heard twice
        let mut p = Painting { count: 2, ..Default::default() };
        let all: Vec<String> = [1, 2, 2, 5, 1, 1, 5].iter().filter_map(|k| p.hear(&format!("  |==>   | {k}/5 -   2.00s/it")).map(|s| s.1)).collect();
        assert!(all[3].starts_with("Painting 1 of 2, step 5") && all[4].starts_with("Painting 2 of 2, step 1") && all[6].starts_with("Painting 2 of 2"), "{all:?}");
        let mut d = Drawing::default();
        let all: Vec<f32> = ["1/10", "10/10", "1/2", "1/2", "2/2", "1/2", "2/2", "3/10", "10/10"].iter().filter_map(|k| d.hear(&format!("  |==>   | {k} -   2.00s/it - ETA 00:37")).map(|s| s.0)).collect();
        // a real run says more: the lots of weights that a step loads
        let log = include_str!("../../genga-ops/src/domains/gen/recorded_motion.log");
        let mut e = Drawing::default();
        let real: Vec<f32> = log.lines().filter_map(|l| e.hear(l)).map(|s| s.0).collect();
        assert!(real.windows(2).all(|w| w[1] >= w[0]) && *real.last().unwrap() < 1.0, "{real:?}");
        let mut e = Drawing::default();
        let lots: Vec<f32> = ["sampling started: method=euler, steps=2", "memory-mapped 2 tensors in 1 files (0.04 MB), taking 0.00s", "memory-mapped 176 tensors in 1 files (1667.39 MB), taking 0.00s", "memory-mapped 164 tensors in 1 files (1198.11 MB), taking 0.00s", "  |==>   | 1/2 -  41.38s/it - ETA 00:41", "  |=====| 2/2 -  38.95s/it", "memory-mapped 176 tensors in 1 files (1667.39 MB), taking 0.00s"].iter().filter_map(|l| e.hear(l)).map(|s| s.0).collect();
        assert!(lots.len() == 5 && lots.windows(2).all(|w| w[1] > w[0]) && lots[1] < 0.44 && lots[4] > 0.58, "{lots:?}");
        // it creeps on in a silent step, but never far
        assert!(creep(0.44, 0.0, 200.0) == 0.44 && creep(0.44, 20.0, 200.0) > 0.47 && creep(0.44, 9000.0, 200.0) < 0.5 && creep(0.0, 1e6, 60.0) <= 0.1);
        assert!(all.len() == 9 && all.windows(2).all(|w| w[1] >= w[0]) && d.done == 4 && all[8] > 0.98, "{all:?}");
        assert_eq!((clock(134.0), clock(12.4), clock(700.0)), ("2 min 10 s".into(), "12 s".into(), "11 min".into()));
    }
}
