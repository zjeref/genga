//! The link between the open window and agents on this machine. The window listens on a local port and
//! writes `~/.local/share/genga/live.json` (port, secret, process); the MCP server and the command line
//! find it there, so an agent's changes appear in front of the user at once.
//!
//! One JSON object per line. The first line of a client is `{"genga": 1, "secret": "..", "client": ".."}`,
//! answered with `{"genga": 1, "version": "..", "pid": ..}`. Then `{"id": 1, "tool": "genga_run", "params": {..}}`
//! is answered with any number of `{"id": 1, "progress": 0.4, "now": ".."}` and one
//! `{"id": 1, "text": "..", "images": [base64..]}` or `{"id": 1, "error": ".."}`; `{"cancel": 1}` stops it.
//! Besides the tools of agents there is `operator` (`{"op": "object.add", "params": {..}}` gives
//! `{"result": .., "warnings": [..]}` as text), which Python and `genga call --live` use.

use crate::{autosave, paths, progress, tools::{self, Answer}};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use genga_core::{Error, Result, Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, ErrorKind, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::Duration,
};

/// One request of an agent.
#[derive(Clone, Debug)]
pub struct Call {
    pub tool: String,
    pub params: Value,
    /// who asks: "Claude Code", "genga call"...
    pub client: String,
}

/// The door of one window among several.
fn own_file(pid: u32) -> PathBuf {
    paths::data().join(format!("live-{pid}.json"))
}
fn file() -> PathBuf {
    paths::data().join("live.json")
}

/// The doors of all windows, the newest first: the last one opened may be closed while an older one stays.
fn others() -> Vec<PathBuf> {
    let mut all: Vec<_> = std::fs::read_dir(paths::data()).into_iter().flatten().flatten()
        .filter(|f| f.file_name().to_string_lossy().strip_prefix("live-").is_some_and(|n| n.ends_with(".json")))
        .map(|f| (f.metadata().and_then(|m| m.modified()).ok(), f.path())).collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|f| f.1).collect()
}

// ---------------------------------------------------------------- the window

/// The window's side.
pub struct Server {
    shared: Arc<Shared>,
    port: u16,
}
struct Shared {
    secret: String,
    queue: Mutex<VecDeque<(Key, Call, Reply)>>,
    /// calls that wait for an answer, oldest first, with the way to report progress
    open: Mutex<Vec<(Key, Out)>>,
    busy: Condvar,
    clients: Mutex<Vec<(u64, String, Out)>>,
    quit: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}
/// Connection and request number.
type Key = (u64, u64);
type Out = Arc<Mutex<TcpStream>>;
pub type Reply = Box<dyn FnOnce(Result<Answer>) + Send>;

impl Server {
    /// `wake` is called from another thread when a request has arrived.
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Result<Server> {
        let no = |e: std::io::Error| Error::other(format!("cannot listen for agents on this computer: {e}"));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(no)?;
        let port = listener.local_addr().map_err(no)?.port();
        let mut key = [0u8; 24];
        getrandom::fill(&mut key).map_err(|e| Error::other(format!("no random numbers from the system: {e}")))?;
        let secret: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let shared = Arc::new(Shared { secret: secret.clone(), queue: Mutex::default(), open: Mutex::default(), busy: Condvar::new(), clients: Mutex::default(), quit: AtomicBool::new(false), wake: Box::new(wake) });
        let door = json!({ "port": port, "secret": secret, "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION") }).to_string();
        write_private(&file(), &door)?;
        // for programs that this window starts itself: they find it also when a newer one is open
        write_private(&own_file(std::process::id()), &door)?;
        let s = shared.clone();
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f).map_err(no);
        spawn("agents", Box::new(move || {
            static N: AtomicU64 = AtomicU64::new(1);
            for c in listener.incoming() {
                if s.quit.load(Ordering::Relaxed) {
                    return;
                }
                let (Ok(c), s) = (c, s.clone()) else { continue };
                let id = N.fetch_add(1, Ordering::Relaxed);
                let _ = std::thread::Builder::new().name("agent".into()).spawn(move || {
                    serve(&s, c, id);
                    s.clients.lock().unwrap().retain(|c| c.0 != id);
                    s.queue.lock().unwrap().retain(|q| q.0.0 != id);
                    s.open.lock().unwrap().retain(|q| q.0.0 != id);
                    (s.wake)();
                });
            }
        }))?;
        let s = shared.clone();
        spawn("agent progress", Box::new(move || report(&s)))?;
        // the user's work is safe when the window dies while an agent works in it
        autosave::enable();
        Ok(Server { shared, port })
    }
    /// Take the next waiting request. Answer it by calling the returned function, from any thread.
    pub fn next(&mut self) -> Option<(Call, Reply)> {
        self.shared.queue.lock().unwrap().pop_front().map(|(_, c, r)| (c, r))
    }
    /// Agents connected at the moment.
    pub fn clients(&self) -> Vec<String> {
        self.shared.clients.lock().unwrap().iter().map(|c| c.1.clone()).collect()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        self.shared.busy.notify_all();
        // the file may belong to a newer window by now
        if std::fs::read_to_string(file()).is_ok_and(|t| t.contains(&self.shared.secret)) {
            let _ = std::fs::remove_file(file());
        }
        let own = own_file(std::process::id());
        if std::fs::read_to_string(&own).is_ok_and(|t| t.contains(&self.shared.secret)) {
            let _ = std::fs::remove_file(own);
        }
        // agents notice at once, also those that are waiting for an answer
        for (.., o) in self.shared.clients.lock().unwrap().iter() {
            let _ = o.lock().unwrap().shutdown(std::net::Shutdown::Both);
        }
        // `incoming` waits for one more connection
        let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_millis(200));
    }
}
/// Readable by this user only, from the first moment on.
fn write_private(to: &std::path::Path, text: &str) -> Result<()> {
    paths::make(&paths::data())?;
    let tmp = to.with_extension(format!("tmp{}", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let _ = std::fs::remove_file(&tmp);
    o.open(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|_| std::fs::rename(&tmp, to)).map_err(|e| Error::io(to, e))
}
fn send(o: &Out, v: Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    o.lock().unwrap().write_all(line.as_bytes()).is_ok()
}
/// One connection, until it closes.
fn serve(s: &Arc<Shared>, c: TcpStream, conn: u64) {
    let _ = c.set_nodelay(true);
    let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(back) = c.try_clone() else { return };
    let _ = back.set_write_timeout(Some(Duration::from_secs(20)));
    let out: Out = Arc::new(Mutex::new(back));
    let mut lines = BufReader::new(c);
    // a stranger gets 4 kB and five seconds to say the secret
    let mut first = vec![];
    if std::io::Read::take(&mut lines, 4096).read_until(b'\n', &mut first).is_err() {
        return;
    }
    let hello: Value = serde_json::from_slice(&first).unwrap_or_default();
    if !same(hello["secret"].as_str().unwrap_or(""), &s.secret) {
        return;
    }
    let client: String = hello["client"].as_str().unwrap_or("an agent").chars().filter(|c| !c.is_control()).take(60).collect();
    let _ = lines.get_ref().set_read_timeout(None);
    if !send(&out, json!({ "genga": 1, "version": env!("CARGO_PKG_VERSION"), "pid": std::process::id() })) {
        return;
    }
    s.clients.lock().unwrap().push((conn, client.clone(), out.clone()));
    (s.wake)();
    let mut line = vec![];
    loop {
        line.clear();
        match lines.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => return,
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else {
            send(&out, json!({ "id": null, "error": "not valid JSON" }));
            continue;
        };
        if let Some(id) = v["cancel"].as_u64() {
            let mut q = s.queue.lock().unwrap();
            match q.iter().position(|q| q.0 == (conn, id)) {
                Some(i) => {
                    let (.., reply) = q.remove(i).unwrap();
                    drop(q);
                    reply(Err(Error::other("cancelled")));
                }
                None if s.open.lock().unwrap().first().is_some_and(|o| o.0 == (conn, id)) => progress::stop(),
                None => {}
            }
            continue;
        }
        let (Some(id), Some(tool)) = (v["id"].as_u64(), v["tool"].as_str()) else {
            send(&out, json!({ "id": v["id"], "error": "expected {\"id\": 1, \"tool\": \"genga_scene\", \"params\": {}}" }));
            continue;
        };
        let mut params = v["params"].clone();
        // what does not touch the document need not wait for the window
        if let Some(r) = tools::without_desk(tool, &params) {
            send(&out, message(id, r));
            continue;
        }
        if params.is_null() {
            params = json!({});
        }
        if let Some(o) = params.as_object_mut() {
            o.insert("_client".into(), json!(client));
        }
        let key = (conn, id);
        let (shared, to) = (s.clone(), out.clone());
        let reply: Reply = Box::new(move |r| {
            shared.open.lock().unwrap().retain(|o| o.0 != key);
            send(&to, message(id, r));
        });
        s.open.lock().unwrap().push((key, out.clone()));
        s.queue.lock().unwrap().push_back((key, Call { tool: tool.into(), params, client: client.clone() }, reply));
        s.busy.notify_all();
        (s.wake)();
    }
}
fn message(id: u64, r: Result<Answer>) -> Value {
    match r {
        Ok(a) => json!({ "id": id, "text": a.text, "images": a.images.iter().map(|i| B64.encode(i)).collect::<Vec<_>>() }),
        Err(e) => json!({ "id": id, "error": e.to_string() }),
    }
}
/// Without giving away by its speed how much was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}
/// Tells the client of the running call how far it is.
fn report(s: &Shared) {
    let mut last = None;
    loop {
        {
            let mut o = s.open.lock().unwrap();
            while o.is_empty() && !s.quit.load(Ordering::Relaxed) {
                o = s.busy.wait(o).unwrap();
            }
        }
        if s.quit.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
        let now = progress::current();
        if now.is_some() && now != last {
            let to = s.open.lock().unwrap().first().map(|((_, id), o)| (*id, o.clone()));
            if let (Some((id, o)), Some((done, what))) = (to, &now) {
                send(&o, json!({ "id": id, "progress": done, "now": what }));
            }
        }
        last = now;
    }
}

// ---------------------------------------------------------------- the agent

/// The agent's side.
pub struct Client {
    out: TcpStream,
    lines: BufReader<TcpStream>,
    id: u64,
    pid: u32,
    /// version of the window's program
    pub version: String,
    lost: bool,
}
impl Client {
    /// Connect to the open window; `None` when there is none. `$GENGA_WINDOW` (a process number) asks
    /// for one of several, `$GENGA_CLIENT` is a name to appear under: the assistant panel sets both.
    pub fn connect(name: &str) -> Option<Client> {
        let set = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let name = set("GENGA_CLIENT").unwrap_or_else(|| name.into());
        if let Some(f) = set("GENGA_WINDOW").and_then(|p| p.parse().ok()).map(own_file).filter(|f| f.exists()) { return Self::knock(&f, &name) }
        Self::knock(&file(), &name).or_else(|| others().iter().find_map(|f| Self::knock(f, &name)))
    }
    fn knock(file: &std::path::Path, name: &str) -> Option<Client> {
        let text = std::fs::read_to_string(file).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        let port = v["port"].as_u64()? as u16;
        let c = match TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(500)) {
            Ok(c) => c,
            Err(e) => {
                // left behind by a window that crashed
                if e.kind() == ErrorKind::ConnectionRefused && std::fs::read_to_string(file).is_ok_and(|t| t == text) {
                    let _ = std::fs::remove_file(file);
                }
                return None;
            }
        };
        c.set_nodelay(true).ok()?;
        c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut out = c.try_clone().ok()?;
        out.write_all(format!("{}\n", json!({ "genga": 1, "secret": v["secret"], "client": name })).as_bytes()).ok()?;
        let mut lines = BufReader::new(c);
        let mut hello = vec![];
        lines.read_until(b'\n', &mut hello).ok()?;
        let hello: Value = serde_json::from_slice(&hello).ok()?;
        lines.get_ref().set_read_timeout(Some(Duration::from_millis(100))).ok()?;
        Some(Client { out, lines, id: 0, pid: hello["pid"].as_u64()? as u32, version: hello["version"].as_str().unwrap_or("").into(), lost: false })
    }
    pub fn call(&mut self, tool: &str, params: Value) -> Result<Answer> {
        self.call_with(tool, params, &mut |_| true)
    }
    /// `tick` is called about ten times a second, with news about the progress when there are any;
    /// returning `false` asks the window to stop.
    pub fn call_with(&mut self, tool: &str, mut params: Value, tick: &mut dyn FnMut(Option<(f32, &str)>) -> bool) -> Result<Answer> {
        anchor(&mut params);
        self.id += 1;
        let id = self.id;
        let line = format!("{}\n", json!({ "id": id, "tool": tool, "params": params }));
        if self.lost || self.out.write_all(line.as_bytes()).is_err() {
            return Err(self.gone());
        }
        let mut buf = vec![];
        let mut stopped = false;
        loop {
            let news = match self.lines.read_until(b'\n', &mut buf) {
                Ok(0) => return Err(self.gone()),
                Ok(_) if buf.ends_with(b"\n") => {
                    let v: Value = serde_json::from_slice(&buf).unwrap_or_default();
                    buf.clear();
                    if v["id"].as_u64() != Some(id) {
                        continue;
                    }
                    match (v["progress"].as_f64(), v["error"].as_str()) {
                        (Some(p), _) => Some((p as f32, v["now"].as_str().unwrap_or("").to_string())),
                        (_, Some(e)) => return Err(Error::other(e)),
                        _ => return Ok(Answer { text: v["text"].as_str().unwrap_or("").into(), images: v["images"].as_array().into_iter().flatten().filter_map(|i| B64.decode(i.as_str()?).ok()).collect() }),
                    }
                }
                Ok(_) => return Err(self.gone()),
                // what has arrived so far stays in `buf`
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => None,
                Err(_) => return Err(self.gone()),
            };
            if !tick(news.as_ref().map(|(p, w)| (*p, &**w))) && !stopped {
                stopped = true;
                let _ = self.out.write_all(format!("{}\n", json!({ "cancel": id })).as_bytes());
            }
        }
    }
    fn gone(&mut self) -> Error {
        self.lost = true;
        Error::other("the Genga window was closed")
    }
    /// The window has gone away.
    pub fn is_lost(&self) -> bool {
        self.lost
    }
    /// The copy of its document that the window kept while agents worked in it.
    pub fn last_copy(&self) -> Option<PathBuf> {
        autosave::of(self.pid)
    }
}
/// The window runs in another folder: make the file names in a call complete.
fn anchor(v: &mut Value) {
    const FILES: &str = "genga png jpg jpeg webp exr hdr tga bmp tif tiff glb gltf vrm obj stl ply fbx usd usda usdc usdz abc svg mp4 mov webm mkv gif wav mp3 ogg flac m4a aac srt vtt ttf otf py json";
    let fix = |s: &mut String, must_exist: bool| {
        let is_file = !s.contains("://") && !s.contains('\n') && s.rsplit_once('.').is_some_and(|(_, e)| FILES.split(' ').any(|f| f.eq_ignore_ascii_case(e)));
        let p = std::path::absolute(&*s).unwrap_or_default();
        if is_file && (!must_exist || p.exists()) {
            *s = p.to_string_lossy().into_owned();
        }
    };
    match v {
        Value::Array(a) => a.iter_mut().for_each(anchor),
        Value::Object(o) => {
            for (k, v) in o.iter_mut() {
                match v {
                    Value::String(s) if ["path", "file", "filepath", "filename"].contains(&&**k) => fix(s, false),
                    // these can also be names of things in the document
                    Value::String(s) if ["image", "hdri", "sound", "color", "roughness", "normal", "metallic", "bump", "alpha", "emission", "font"].contains(&&**k) => fix(s, true),
                    Value::String(_) => {}
                    v => anchor(v),
                }
            }
        }
        _ => {}
    }
}
