//! The program that speaks: what it needs, from where, under which licence; and running it.

use crate::*;
use genga_core::*;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

struct File { path: &'static str, bytes: u64, sha256: &'static str }
const MODEL: &str = "https://huggingface.co/Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign/resolve/5ecdb67327fd37bb2e042aab12ff7391903235d3/";
const FILES: [File; 11] = [
    File { path: "config.json", bytes: 4421, sha256: "aecd2cc4c1fe9edef1cb7ca7c401685a43879ad43f3f9e883f1c6760b61731e0" },
    File { path: "generation_config.json", bytes: 245, sha256: "f1b90b4513f3b34c62851049e2492d7b4c5940daf1276f89c82b8ef04127f3aa" },
    File { path: "merges.txt", bytes: 1_671_839, sha256: "599bab54075088774b1733fde865d5bd747cbcc7a547c5bc12610e874e26f5e3" },
    File { path: "preprocessor_config.json", bytes: 127, sha256: "efdde1022ea9d76928bf7a9cd53139138f5ba2e466e837f08f6105ab1af1c119" },
    File { path: "tokenizer_config.json", bytes: 7344, sha256: "dc3c31c3bdaedd5016382bb3cbe07323026775ad51f5a4fb564505992ae4a670" },
    File { path: "vocab.json", bytes: 2_776_833, sha256: "ca10d7e9fb3ed18575dd1e277a2579c16d108e32f27439684afa0e10b1440910" },
    File { path: "speech_tokenizer/config.json", bytes: 2336, sha256: "ee65bb901c876664ab8707c487157aa1a6ee57c65969b28fb5ec9dc211e68167" },
    File { path: "speech_tokenizer/configuration.json", bytes: 76, sha256: "6bc26d64eb5024b4d1dab5a52371958b429256d6c9d59787f1f5294a54e0cebd" },
    File { path: "speech_tokenizer/preprocessor_config.json", bytes: 234, sha256: "fcb3805e597e786d4067706e602f6688524640f8d3396790e2e09b5942fcbdfb" },
    File { path: "speech_tokenizer/model.safetensors", bytes: 682_293_092, sha256: "836b7b357f5ea43e889936a3709af68dfe3751881acefe4ecf0dbd30ba571258" },
    File { path: "model.safetensors", bytes: 3_833_402_552, sha256: "391e8db219f292c515297cdceeb43e4eae67cdde35fa57e79a6a8a532fca0522" },
];
/// The Python packages, each with its version and checksum.
const PACKAGES: &str = include_str!("voice.lock");
const PACKAGES_SIZE: u64 = 3_182_106_023;
const SPEAK: &str = include_str!("speak.py");

/// `GENGA_VOICE_DIR`, or the user's data folder.
pub fn home() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|d| !d.is_empty()).map(PathBuf::from);
    var("GENGA_VOICE_DIR").unwrap_or_else(|| var("XDG_DATA_HOME").unwrap_or_else(|| var("HOME").unwrap_or_default().join(".local/share")).join("genga/voice"))
}
impl File {
    fn here(&self, dir: &Path) -> bool {
        std::fs::metadata(dir.join("model").join(self.path)).is_ok_and(|m| m.len() == self.bytes)
    }
}
fn packages_here(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("python/genga.lock")).is_ok_and(|t| t == PACKAGES)
}
pub fn ready() -> bool {
    let d = home();
    packages_here(&d) && FILES.iter().all(|f| f.here(&d))
}
pub fn supported() -> Result<()> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) { return Ok(()) }
    Err(Error::unsupported("the program that speaks works on Linux with an NVIDIA card so far (also in WSL2 on Windows); put WAV files behind the lines instead: `Mira: Hello! [hello.wav]`"))
}
pub fn size(b: u64) -> String {
    if b >= 950_000_000 { format!("{:.1} GB", b as f64 / 1e9) } else { format!("{:.0} MB", (b as f64 / 1e6).max(1.0)) }
}
/// What has to be there, for the user to read before anything is loaded.
pub fn list() -> Vec<Value> {
    let d = home();
    vec![
        json!({ "what": "Qwen3-TTS 1.7B VoiceDesign by Alibaba's Qwen team: makes a voice out of a description and speaks", "from": "https://huggingface.co/Qwen/Qwen3-TTS-12Hz-1.7B-VoiceDesign", "size": size(FILES.iter().map(|f| f.bytes).sum()), "licence": "Apache-2.0", "here": FILES.iter().all(|f| f.here(&d)) }),
        json!({ "what": format!("the program qwen-tts 0.1.1 with PyTorch and {} more Python packages, in a folder of their own", PACKAGES.lines().count() - 2), "from": "https://pypi.org", "size": format!("{} to load, about 6 GB on the disk", size(PACKAGES_SIZE)), "licence": "Apache-2.0, BSD, MIT, MPL-2.0; the CUDA libraries: NVIDIA CUDA EULA", "here": packages_here(&d) }),
    ]
}
/// Get everything that is missing. `from`: a folder that holds the files of the model already.
pub fn install(s: &mut Session, from: Option<&Path>) -> Result<()> {
    let d = home();
    let all: u64 = FILES.iter().map(|f| f.bytes).sum::<u64>() + PACKAGES_SIZE;
    let mut done = 0;
    for f in &FILES {
        if !f.here(&d) { fetch(s, f, &d, from, done, all)? }
        done += f.bytes;
    }
    if packages_here(&d) { return Ok(()) }
    s.progress(done as f32 / all as f32, "the program: Python packages")?;
    let dir = d.join("python");
    let lock = d.join("voice.lock");
    std::fs::write(&lock, PACKAGES).map_err(|e| Error::io(&lock, e))?;
    let has = |p: &str| Command::new(p).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    // only finished packages whose checksum is in the list; nothing is built on this computer
    let strict = ["--no-deps", "--require-hashes", "--only-binary", ":all:", "--index-url", "https://pypi.org/simple", "-r"];
    let py = dir.join("bin/python");
    let steps: [Command; 2] = if has("uv") {
        let (mut a, mut b) = (Command::new("uv"), Command::new("uv"));
        a.args(["venv", "--clear", "--no-project", "--python", "3.12"]).arg(&dir);
        b.args(["pip", "install", "--python"]).arg(&py).args(strict).arg(&lock);
        [a, b]
    } else if has("python3.12") {
        let (mut a, mut b) = (Command::new("python3.12"), Command::new(&py));
        a.args(["-m", "venv", "--clear"]).arg(&dir);
        b.args(["-m", "pip", "install", "--disable-pip-version-check"]).args(strict).arg(&lock);
        [a, b]
    } else {
        return Err(Error::other("the program that speaks needs Python 3.12: install \"uv\" (https://docs.astral.sh/uv, it brings its own Python) or python3.12, then call voice.setup again"));
    };
    for mut c in steps {
        c.current_dir(&d).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut run = Running(c.spawn().map_err(|e| Error::other(e.to_string()))?);
        let mut err = run.0.stderr.take().unwrap();
        let told = std::thread::spawn(move || { let mut t = String::new(); _ = err.read_to_string(&mut t); t });
        let end = loop {
            if let Some(x) = run.0.try_wait().map_err(|e| Error::other(e.to_string()))? { break x }
            s.progress(done as f32 / all as f32, "the program: Python packages")?;
            std::thread::sleep(Duration::from_millis(400));
        };
        let told = told.join().unwrap_or_default();
        if !end.success() { return Err(Error::other(format!("the Python packages could not be installed: {}. Call voice.setup again, it goes on where it stopped", tail(&told)))) }
    }
    let ok = dir.join("genga.lock");
    std::fs::write(&ok, PACKAGES).map_err(|e| Error::io(&ok, e))
}
fn tail(t: &str) -> String {
    let v: Vec<&str> = t.trim().lines().rev().take(6).collect();
    v.into_iter().rev().collect::<Vec<_>>().join(" / ").chars().take(700).collect()
}
fn fetch(s: &mut Session, f: &File, dir: &Path, from: Option<&Path>, done: u64, all: u64) -> Result<()> {
    let to = dir.join("model").join(f.path);
    let up = to.parent().unwrap();
    std::fs::create_dir_all(up).map_err(|e| Error::io(up, e))?;
    let part = to.with_extension("part");
    if let Some(have) = from.and_then(|d| [d.join(f.path), d.join("model").join(f.path), d.join("design").join(f.path)].into_iter().find(|p| p.is_file())) {
        _ = std::fs::remove_file(&part);
        std::fs::hard_link(&have, &part).or_else(|_| std::fs::copy(&have, &part).map(|_| ())).map_err(|e| Error::io(&part, e))?;
    } else {
        let mut run = Running(Command::new("curl").args(["-fsSL", "--retry", "5", "-A", "cli-tool", "-C", "-", "--connect-timeout", "30", "--speed-limit", "1000", "--speed-time", "60", "-o"]).arg(&part).arg(format!("{MODEL}{}", f.path)).stdin(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|_| Error::other("the program \"curl\" is needed for downloads; install it and call voice.setup again"))?);
        let end = loop {
            if let Some(x) = run.0.try_wait().map_err(|e| Error::io(&part, e))? { break x }
            let n = std::fs::metadata(&part).map_or(0, |m| m.len());
            s.progress((done + n) as f32 / all as f32, "the model")?;
            std::thread::sleep(Duration::from_millis(300));
        };
        if !end.success() {
            let mut why = String::new();
            _ = run.0.stderr.take().map(|mut e| e.read_to_string(&mut why));
            return Err(Error::other(format!("downloading {} stopped ({}). Call voice.setup again, it goes on where it stopped", f.path, why.trim())));
        }
    }
    let (mut file, mut h, mut buf) = (std::fs::File::open(&part).map_err(|e| Error::io(&part, e))?, Sha256::new(), vec![0u8; 1 << 22]);
    loop {
        let n = file.read(&mut buf).map_err(|e| Error::io(&part, e))?;
        if n == 0 { break }
        h.update(&buf[..n]);
        s.progress(done as f32 / all as f32, "checking")?;
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != f.sha256 {
        _ = std::fs::remove_file(&part);
        return Err(Error::other(format!("{} is damaged or was changed (checksum {got}); call voice.setup again to load it anew", f.path)));
    }
    std::fs::rename(&part, &to).map_err(|e| Error::io(&to, e))
}

/// A program that ends together with us.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) { _ = self.0.kill(); _ = self.0.wait(); }
}
/// Let it speak: one job for all lines, because loading the model takes longer than a line. `each` hears of every
/// file that is finished; what is finished stays when it is stopped.
pub fn speak(s: &mut Session, job: Value, mut each: impl FnMut(&Value)) -> Result<()> {
    supported()?;
    let d = home();
    if !ready() { return Err(Error::unsupported(format!("nothing that can speak is installed yet: voice.setup shows what would be loaded ({} in all) and under which licences; the user decides", size(FILES.iter().map(|f| f.bytes).sum::<u64>() + PACKAGES_SIZE)))) }
    // the card is needed for the voice now
    drop(s.take_renderer());
    let script = d.join("speak.py");
    if std::fs::read_to_string(&script).ok().as_deref() != Some(SPEAK) { std::fs::write(&script, SPEAK).map_err(|e| Error::io(&script, e))? }
    let log = d.join("last.log");
    let err = std::fs::File::create(&log).map_err(|e| Error::io(&log, e))?;
    let mut run = Running(Command::new(d.join("python/bin/python")).arg("-I").arg(&script).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(err).spawn().map_err(|e| Error::other(format!("the program that speaks does not start: {e}; voice.setup repairs it")))?);
    let total = (job["lines"].as_array().map_or(0, |v| v.len()) + job["voices"].as_object().map_or(0, |v| v.len())).max(1) as f32;
    let mut job = job;
    job["model"] = json!(d.join("model"));
    run.0.stdin.take().unwrap().write_all(job.to_string().as_bytes()).map_err(|e| Error::other(e.to_string()))?;
    let (tx, rx) = mpsc::channel::<String>();
    let out = run.0.stdout.take().unwrap();
    std::thread::spawn(move || { for l in BufReader::new(out).lines().map_while(|l| l.ok()) { if tx.send(l).is_err() { break } } });
    let mut n = 0.0;
    let mut word = "loading the voices".to_string();
    loop {
        s.progress(n / total, &word)?;
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(l) => {
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                if v["ready"] == true { word = if v["device"] == "cpu" { s.note("the voices are made on the processor, which takes many times longer: no NVIDIA card with 5 GB free was found"); "speaking (on the processor)".into() } else { "speaking".into() } } else { n += 1.0; each(&v) }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let end = run.0.wait().map_err(|e| Error::other(e.to_string()))?;
    if end.success() { return Ok(()) }
    let told = std::fs::read_to_string(&log).unwrap_or_default();
    if told.contains("OutOfMemory") || told.contains("out of memory") { return Err(Error::other("the graphics card has not enough free memory for the voices (about 4.7 GB): close other programs that use it and call again; lines that are finished are kept")) }
    Err(Error::other(format!("the program that speaks stopped: {}", tail(&told))))
}
