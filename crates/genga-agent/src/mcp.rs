//! Model Context Protocol server over stdin and stdout: `genga mcp [file.genga]`.
//!
//! Speaks the current protocol (2026-07-28: every request carries its version, no handshake) and the
//! older ones that begin with `initialize`. One thread reads, one works; whatever takes longer than
//! most clients wait goes on as a job.

use crate::{autosave, guide, jobs, live, paths, progress, tools::{self, Answer, Desk}};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use genga_core::{Error, Result, Value, json};
use genga_ops::Session;
use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc::{Receiver, channel}},
    time::{Duration, Instant},
};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META: &str = "io.modelcontextprotocol/";
/// Most clients give up after 60 seconds.
const PATIENCE: f32 = 45.0;

type Out = Arc<Mutex<Box<dyn Write + Send>>>;
fn send(out: &Out, v: &Value) {
    let mut line = v.to_string();
    line.push('\n');
    let mut o = out.lock().unwrap();
    if o.write_all(line.as_bytes()).and_then(|_| o.flush()).is_err() {
        // nobody listens any more
        autosave::flush(Duration::from_secs(3));
        jobs::leave(0);
    }
}

/// A request that needs the document.
struct Work {
    id: Value,
    kind: Kind,
    token: Option<Value>,
    modern: bool,
    client: String,
    stop: Arc<AtomicBool>,
}
enum Kind {
    Tool(String, Value),
    /// address of a resource
    Resource(String),
}

/// Serve until stdin closes.
pub fn serve(file: Option<&str>) -> Result<()> {
    let out: Out = Arc::new(Mutex::new(protect_stdout()?));
    let file = &file.map(|f| std::path::absolute(f).map_or(f.to_string(), |p| p.to_string_lossy().into_owned()));
    usable_folder();
    let own = match file {
        Some(f) => {
            let mut s = Session::new();
            s.call("file.open", json!({ "path": f }))?;
            s
        }
        None => Session::new(),
    };
    autosave::enable();
    let (tx, rx) = channel::<Work>();
    let running: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let (o, r) = (out.clone(), running.clone());
    let named = file.is_some();
    let worker = std::thread::Builder::new().name("tools".into()).spawn(move || work(rx, o, r, own, named)).map_err(|e| Error::other(e.to_string()))?;
    let mut client = "an agent".to_string();
    let mut input = std::io::stdin().lock();
    let mut line = vec![];
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
        if line.iter().all(|c| c.is_ascii_whitespace()) {
            continue;
        }
        let v: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            Err(e) => {
                send(&out, &fault(Value::Null, -32700, format!("not valid JSON: {e}"), None));
                continue;
            }
        };
        // lists of messages existed in one old version
        let all = if let Value::Array(a) = v { a } else { vec![v] };
        for m in all {
            if let Some(w) = message(&m, &out, &mut client, &running) {
                running.lock().unwrap().insert(w.id.to_string(), w.stop.clone());
                if tx.send(w).is_err() {
                    return Err(Error::other("the working thread is gone"));
                }
            }
        }
    }
    // finish what was asked for, but do not outlive the client for long
    drop(tx);
    let end = Instant::now() + Duration::from_secs(10);
    while !worker.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    jobs::cancel_all();
    autosave::flush(Duration::from_secs(5));
    jobs::leave(0);
}

/// Desktop programs start servers in "/" or a system folder; files that are saved by a bare name go to a
/// folder of ours then.
fn usable_folder() {
    let here = std::env::current_dir().ok();
    let probe = |d: &std::path::Path| {
        let p = d.join(format!(".genga-{}", std::process::id()));
        std::fs::write(&p, b"").is_ok() && std::fs::remove_file(&p).is_ok()
    };
    if here.as_ref().is_none_or(|d| d.parent().is_none() || !probe(d)) {
        let d = paths::data().join("files");
        if paths::make(&d).is_ok() {
            let _ = std::env::set_current_dir(d);
        }
    }
}

/// Keep stdout for the protocol: whatever else prints there goes to stderr.
#[cfg(unix)]
pub fn protect_stdout() -> Result<Box<dyn Write + Send>> {
    use std::os::fd::FromRawFd;
    // SAFETY: plain system calls on this process's own descriptors
    unsafe {
        let copy = libc::dup(1);
        if copy < 0 || libc::dup2(2, 1) < 0 {
            return Err(Error::other("cannot set up stdout"));
        }
        Ok(Box::new(std::fs::File::from_raw_fd(copy)))
    }
}
#[cfg(not(unix))]
pub fn protect_stdout() -> Result<Box<dyn Write + Send>> {
    Ok(Box::new(std::io::stdout()))
}

fn fault(id: Value, code: i64, message: impl Into<String>, data: Option<Value>) -> Value {
    let mut e = json!({ "code": code, "message": message.into() });
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": e })
}
fn about() -> Value {
    json!({ "name": "genga", "title": "Genga 3D", "version": env!("CARGO_PKG_VERSION") })
}
/// The current protocol wants a little more in every result. `cache`: seconds it stays true.
fn reply(id: Value, mut result: Value, modern: bool, cache: Option<u32>) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"][format!("{META}serverInfo")] = about();
        if let Some(s) = cache {
            result["ttlMs"] = json!(s * 1000);
            result["cacheScope"] = json!("private");
        }
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}
const CAPABILITIES: &str = r#"{"tools": {}, "resources": {}, "prompts": {}}"#;

/// Answer at once what needs no document; return the rest.
fn message(m: &Value, out: &Out, client: &mut String, running: &Mutex<HashMap<String, Arc<AtomicBool>>>) -> Option<Work> {
    let method = m["method"].as_str().unwrap_or("");
    let p = &m["params"];
    let Some(id) = m.get("id").filter(|i| !i.is_null()).cloned() else {
        if method == "notifications/cancelled" {
            if let Some(stop) = running.lock().unwrap().get(&p["requestId"].to_string()) {
                stop.store(true, Ordering::Relaxed);
            }
        }
        return None;
    };
    if method.is_empty() {
        // an answer to a question that was never asked, or nonsense
        if m.get("result").is_none() && m.get("error").is_none() {
            send(out, &fault(id, -32600, "a request needs a \"method\"", None));
        }
        return None;
    }
    let meta = &p["_meta"];
    let version = meta[format!("{META}protocolVersion")].as_str();
    let modern = version.is_some();
    if let Some(v) = version.filter(|v| *v != MODERN && !LEGACY.contains(v)) {
        let mut all = vec![MODERN];
        all.extend(LEGACY);
        send(out, &fault(id, -32022, "Unsupported protocol version", Some(json!({ "supported": all, "requested": v }))));
        return None;
    }
    if let Some(n) = p["clientInfo"]["name"].as_str().or(meta[format!("{META}clientInfo")]["name"].as_str()) {
        *client = match n {
            "claude-code" => "Claude Code".into(),
            "claude-ai" => "Claude".into(),
            n => n.chars().filter(|c| !c.is_control()).take(40).collect(),
        };
    }
    let result = |v: Value, cache: Option<u32>| reply(id.clone(), v, modern, cache);
    let work = |kind: Kind| Some(Work { id: id.clone(), kind, token: meta.get("progressToken").cloned(), modern, client: client.clone(), stop: Arc::default() });
    let capabilities: Value = serde_json::from_str(CAPABILITIES).unwrap();
    let answer = match method {
        "initialize" => {
            let want = p["protocolVersion"].as_str().unwrap_or("");
            let v = LEGACY.iter().find(|v| **v == want).unwrap_or(&LEGACY[0]);
            result(json!({ "protocolVersion": v, "capabilities": capabilities, "serverInfo": about(), "instructions": tools::INSTRUCTIONS }), None)
        }
        "server/discover" => reply(id.clone(), json!({ "supportedVersions": [MODERN], "capabilities": capabilities, "instructions": tools::INSTRUCTIONS }), true, Some(3600)),
        "ping" | "logging/setLevel" => result(json!({}), None),
        "tools/list" => result(json!({ "tools": tools::list() }), Some(3600)),
        "tools/call" => match p["name"].as_str() {
            Some(n) if tools::list().iter().any(|t| t["name"] == n) => return work(Kind::Tool(n.into(), p["arguments"].clone())),
            n => fault(id, -32602, Error::not_found("tool", n.unwrap_or(""), tools::list().iter().filter_map(|t| t["name"].as_str())).to_string(), None),
        },
        "resources/list" => result(json!({ "resources": resources() }), Some(60)),
        "resources/templates/list" => result(json!({ "resourceTemplates": [{ "uriTemplate": "genga://operator/{name}", "name": "One operator", "description": "Parameters and an example, for instance genga://operator/object.add", "mimeType": "text/plain" }] }), Some(3600)),
        "resources/read" => return work(Kind::Resource(p["uri"].as_str().unwrap_or("").into())),
        "prompts/list" => result(json!({ "prompts": PROMPTS.iter().map(|p| json!({ "name": p.0, "title": p.1, "description": p.2, "arguments": p.3.iter().map(|a| json!({ "name": a.0, "description": a.1, "required": a.2 })).collect::<Vec<_>>() })).collect::<Vec<_>>() }), Some(3600)),
        "prompts/get" => match prompt(p["name"].as_str().unwrap_or(""), &p["arguments"]) {
            Ok(v) => result(v, None),
            Err(e) => fault(id, -32602, e.to_string(), None),
        },
        _ => fault(id, -32601, format!("unknown method \"{method}\""), None),
    };
    send(out, &answer);
    None
}

fn resources() -> Vec<Value> {
    let mut v = vec![
        json!({ "uri": "genga://scene", "name": "The scene", "description": "What is in the open document now", "mimeType": "text/plain" }),
        json!({ "uri": "genga://picture/last", "name": "The last picture", "description": "What the last look or render showed (picture/2 is the one before)", "mimeType": "image/jpeg" }),
        json!({ "uri": "genga://operators", "name": "All operators", "description": "The complete reference (long)", "mimeType": "text/markdown" }),
    ];
    v.extend(guide::GUIDES.iter().map(|g| json!({ "uri": format!("genga://guide/{}", g.0), "name": format!("Guide: {}", g.0), "description": g.1, "mimeType": "text/markdown" })));
    v
}

/// Name, title, description, arguments (name, description, required), text.
type Prompt = (&'static str, &'static str, &'static str, &'static [(&'static str, &'static str, bool)], &'static str);
const PROMPTS: &[Prompt] = &[
    ("scene", "Build a scene", "Build a 3D scene from a description and render it", &[("description", "what should be in the picture", true), ("path", "picture file to write", false)],
        "Build this scene in Genga: {description}\nPlan the parts and their real sizes in metres first. Build it in a few genga_run calls, one part at a time, and look after each (\"look\": \"sheet\" for the layout, true for the camera). Give everything a fitting material, light it with light.rig or world.set and choose a camera angle with camera.frame. Check for floating and overlapping things (place.overlaps). When the picture is good, render it with genga_render{path} and save the document with file.save."),
    ("product_shot", "Product picture", "Light and photograph an object like for a shop or an advertisement", &[("object", "the object or model file", true), ("path", "picture file to write", false)],
        "Make a product picture of {object} with Genga. If it is a file, bring it in with file.import; if it is an object of the scene, use it; else model it with care for its real proportions. Put it on a clean ground, use light.rig {\"preset\": \"product\"} or \"studio\", an 85 mm lens with camera.frame and a little depth of field with camera.focus. Compare two or three angles with genga_look before you render with genga_render{path}."),
    ("anime_clip", "Anime clip", "A short film in anime style", &[("story", "what happens", true), ("seconds", "how long (default 6)", false), ("path", "video file to write", false)],
        "Make a short anime film with Genga: {story}\nLength: {seconds} seconds. Read genga_help {\"topic\": \"anime\"} and {\"topic\": \"film\"} first. Write the shots down: what, how long, camera. Build the scene with toon materials, animate, set one camera per shot with camera.active {\"camera\", \"frame\"}. Check every shot with genga_look {\"frames\": 8} and correct the timing before you render with genga_film{path}."),
    ("improve", "Improve the picture", "Look at the open scene critically and make it better", &[("wish", "what bothers you, or the mood you want", false)],
        "Look at the open Genga scene: genga_scene, then genga_look with the camera view and with \"sheet\". {wish}\nName the three things that hurt the picture most (light, composition, materials, proportions, empty or crowded places), correct them with genga_run, and show before and after. Do not delete or rename anything that need not go."),
    ("turntable", "Turntable film", "A film that turns once around an object", &[("object", "object or pattern", false), ("path", "video file to write", false)],
        "Make a film with Genga that turns once around {object}: 4 seconds, 24 frames per second. Read genga_help {\"query\": \"turntable\"}. The object must stay inside the picture all the time (genga_look {\"frames\": 8}). Render it with genga_film{path}."),
];
fn prompt(name: &str, args: &Value) -> Result<Value> {
    let p = PROMPTS.iter().find(|p| p.0 == name).ok_or_else(|| Error::not_found("prompt", name, PROMPTS.iter().map(|p| p.0)))?;
    let mut text = p.4.to_string();
    for (a, _, required) in p.3 {
        let v = args[*a].as_str().map(str::trim).filter(|v| !v.is_empty());
        if v.is_none() && *required {
            return Err(Error::invalid(format!("the prompt {name} needs \"{a}\"")));
        }
        let shown = match (*a, v) {
            ("path", Some(v)) => format!(" {{\"path\": {}}}", json!(v)),
            ("seconds", None) => "6".into(),
            ("object", None) => "the main object".into(),
            (_, v) => v.unwrap_or("").into(),
        };
        text = text.replace(&format!("{{{a}}}"), &shown);
    }
    Ok(json!({ "description": p.2, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }))
}

// ---------------------------------------------------------------- the working thread

/// Pictures that `genga://picture/n` can show.
const PICTURES: usize = 8;

/// Where the tools run: the open window or a document of our own.
struct Host {
    own: Session,
    python: genga_py::Python,
    window: Option<live::Client>,
    /// the user or the agent has decided against the window
    stay: bool,
    /// "a window has opened" was said
    told: bool,
    /// the window held unsaved work of the user when we came
    theirs: bool,
    /// put before the next answer
    news: Option<String>,
    pictures: VecDeque<Vec<u8>>,
}

fn work(rx: Receiver<Work>, out: Out, running: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>, own: Session, named: bool) {
    let mut h = Host { own, python: genga_py::Python::new(), window: None, stay: named, told: false, theirs: false, news: None, pictures: VecDeque::new() };
    let mut first = true;
    for w in rx {
        let key = w.id.to_string();
        if !w.stop.load(Ordering::Relaxed) {
            if first {
                h.begin(&w.client);
                first = false;
            }
            let v = match &w.kind {
                Kind::Tool(name, args) => {
                    let r = h.tool(name, args.clone(), &w, &out);
                    tool_result(&w, r)
                }
                Kind::Resource(uri) => match h.resource(uri, &w, &out) {
                    Ok(c) => reply(w.id.clone(), json!({ "contents": [c] }), w.modern, Some(0)),
                    Err(e) => fault(w.id.clone(), if w.modern { -32602 } else { -32002 }, e.to_string(), None),
                },
            };
            // a cancelled request gets no answer
            if !w.stop.load(Ordering::Relaxed) {
                send(&out, &v);
            }
        }
        running.lock().unwrap().remove(&key);
    }
}
fn tool_result(w: &Work, r: Result<Answer>) -> Value {
    let (a, failed) = match r {
        Ok(a) => (a, false),
        Err(e) => (Answer { text: e.to_string(), images: vec![] }, true),
    };
    let mut content = vec![json!({ "type": "text", "text": a.text })];
    content.extend(a.images.iter().map(|i| json!({ "type": "image", "data": B64.encode(i), "mimeType": mime(i) })));
    reply(w.id.clone(), json!({ "content": content, "isError": failed }), w.modern, None)
}
fn mime(b: &[u8]) -> &'static str {
    if b.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" }
}

/// Sends progress notes for one request, not too many, and says whether to go on.
struct Notes<'a> {
    out: &'a Out,
    token: Option<Value>,
    stop: Arc<AtomicBool>,
    last: Option<(Instant, f32)>,
}
impl Notes<'_> {
    fn tell(&mut self, done: f32, what: &str) {
        let Some(token) = &self.token else { return };
        // the number has to grow with every note
        if self.last.is_some_and(|(t, d)| t.elapsed() < Duration::from_millis(250) || done <= d) {
            return;
        }
        self.last = Some((Instant::now(), done));
        send(self.out, &json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token, "progress": done, "total": 1, "message": what } }));
    }
    fn go_on(&self) -> bool {
        !self.stop.load(Ordering::Relaxed)
    }
}

impl Host {
    /// Before the first call: is a window open?
    fn begin(&mut self, client: &str) {
        if !self.stay {
            self.window = live::Client::connect(client);
        }
        let news = match &self.window {
            Some(c) => {
                let v = if c.version != env!("CARGO_PKG_VERSION") { format!(" (it is version {}, this server {}: update the older one)", c.version, env!("CARGO_PKG_VERSION")) } else { String::new() };
                format!("Working in the open Genga window: the user sees every change{v}.")
            }
            None => {
                let what = match &self.own.doc.path {
                    Some(p) => format!("Working on {}, without a window. Changes are only written to it by file.save", paths::short(p)),
                    None => "No Genga window is open: working on a new document of our own (start-up scene: cube, light, camera)".into(),
                };
                let old = autosave::earlier().filter(|(_, m)| *m < 60 * 24 * 3).map(|(p, m)| format!(" An earlier session ended {} ago; its last state: {}.", if m < 120 { format!("{m} minutes") } else { format!("{} hours", m / 60) }, paths::short(&p)));
                format!("{what}. A copy is kept in {}.{}", paths::short(&autosave::folder()), old.unwrap_or_default())
            }
        };
        let here = std::env::current_dir().map(|d| paths::short(&d)).unwrap_or_default();
        self.news = Some(format!("{news}{} Relative paths start at {here}.", self.joined()));
    }
    /// What the window holds that is not ours, when we have just come into it.
    fn joined(&mut self) -> String {
        let state = self.state();
        self.theirs = state["changed"] == true;
        if !self.theirs {
            return String::new();
        }
        format!(" It holds unsaved work of the user ({} objects): add to it only if that is wanted. For something new: genga_scene {{\"use\": \"own\"}} works in a separate document and leaves the window alone.", state["objects"])
    }
    fn state(&mut self) -> Value {
        self.window.as_mut().and_then(|c| c.call("status", json!({})).ok()).and_then(|a| serde_json::from_str(&a.text).ok()).unwrap_or_default()
    }
    /// Unsaved work of the user is not thrown away because an example of the guide begins with scene.clear.
    fn keep_theirs(&mut self, name: &str, args: &Value) -> Result<()> {
        if !self.theirs || self.window.is_none() {
            return Ok(());
        }
        let steps = args["ops"].as_array().into_iter().flatten().chain(args["fix"].as_object().into_iter().flat_map(|f| f.values()));
        let Some(op) = (name == "genga_run").then(|| steps.filter_map(|o| o["op"].as_str()).find(|o| matches!(*o, "scene.clear" | "file.new" | "file.open"))).flatten() else { return Ok(()) };
        let state = self.state();
        if state["changed"] != true {
            // saved in the meantime
            self.theirs = false;
            return Ok(());
        }
        Err(Error::other(format!("nothing was done: {op} would remove the user's unsaved work in the open window ({} objects). For something new use genga_scene {{\"use\": \"own\"}} first: a separate document, the window stays as it is. If the user wants the window emptied: file.save with a path first, then repeat this call", state["objects"])))
    }
    /// Has a window opened or closed since the last call?
    fn check_window(&mut self, client: &str) {
        if self.window.as_ref().is_some_and(|w| w.is_lost()) {
            self.after_window();
        }
        if self.window.is_some() || self.stay {
            return;
        }
        let untouched = self.own.revision() == 0;
        if !untouched && self.told {
            return;
        }
        if let Some(c) = live::Client::connect(client) {
            self.news = Some(if untouched {
                self.window = Some(c);
                format!("A Genga window has opened: working in it from now on, the user sees every change.{}", self.joined())
            } else {
                self.told = true;
                "A Genga window has opened. This work goes on in its own document; genga_scene {\"use\": \"window\"} moves over to the window and takes the work along if the window is empty.".into()
            });
        }
    }
    /// The window is gone: go on with the copy it left.
    fn after_window(&mut self) {
        let Some(w) = self.window.take() else { return };
        let copy = w.last_copy();
        let opened = copy.as_ref().is_some_and(|p| self.own.call("file.open", json!({ "path": p, "copy": true })).is_ok());
        self.told = false;
        self.news = Some(match copy.filter(|_| opened) {
            Some(p) => format!("The Genga window was closed. Going on without a window, with the last state of its document ({}). Save it with file.save and a path.", paths::short(&p)),
            None => "The Genga window was closed. Going on without a window, with a document of our own.".into(),
        });
    }
    fn change_place(&mut self, to: &str, client: &str) -> Result<()> {
        if to == "own" {
            self.window = None;
            self.stay = true;
            self.news = Some("Working on the own document now, not in the window.".into());
            return Ok(());
        }
        if self.window.is_some() {
            return Ok(());
        }
        let mut c = live::Client::connect(client).ok_or_else(|| Error::invalid("no Genga window is open; the user can start one with \"genga\", or go on without"))?;
        let state: Value = serde_json::from_str(&c.call("status", json!({}))?.text)?;
        let empty = state["changed"] == false && state["file"].is_null();
        self.theirs = state["changed"] == true;
        let mut news = "Working in the Genga window now, the user sees every change.".to_string();
        if empty && (self.own.revision() > 0 || self.own.doc.path.is_some()) {
            autosave::keep(&self.own.doc);
            autosave::flush(Duration::from_secs(60));
            match (autosave::last(), &self.own.doc.path) {
                // a saved file without changes is opened itself
                (_, Some(p)) if !self.own.is_dirty() => drop(c.call("operator", json!({ "op": "file.open", "params": { "path": std::path::absolute(p).unwrap_or(p.clone()) } }))?),
                (Some(p), _) => drop(c.call("operator", json!({ "op": "file.open", "params": { "path": p, "copy": true } }))?),
                _ => return Err(Error::other("the document could not be written for the window")),
            }
            news.push_str(" It shows the document you were working on.");
        } else if !empty {
            news.push_str(" It has its own document, which was left as it is; genga_scene {\"use\": \"own\"} goes back to yours.");
        }
        (self.window, self.stay, self.news) = (Some(c), false, Some(news));
        Ok(())
    }

    fn tool(&mut self, name: &str, mut args: Value, w: &Work, out: &Out) -> Result<Answer> {
        let mut notes = Notes { out, token: w.token.clone(), stop: w.stop.clone(), last: None };
        if name == "genga_help" {
            // the same in every place, and no reason to talk about documents yet
            return tools::without_desk(name, &args).unwrap();
        }
        if let Some(to) = args.as_object_mut().and_then(|o| o.shift_remove("use")) {
            self.change_place(to.as_str().unwrap_or(""), &w.client)?;
        }
        self.check_window(&w.client);
        self.keep_theirs(name, &args)?;
        let wait = args.as_object().and_then(|o| o.get("wait")).and_then(|v| v.as_f64()).map_or(PATIENCE, |s| s.clamp(0.0, 600.0) as f32);
        let mut r = self.once(name, args.clone(), w, &mut notes);
        if self.window.as_ref().is_some_and(|w| w.is_lost()) {
            self.after_window();
            let news = self.news.take().unwrap_or_default();
            return Err(Error::other(format!("{news} This call may not have been carried out: look with genga_scene, then repeat it if needed.")));
        }
        let job = match (&r, name) {
            (Ok(a), _) if jobs::started(a).is_some() => jobs::started(a),
            (Ok(_), "genga_job") if args["cancel"] != true => args["id"].as_u64(),
            _ => None,
        };
        if let Some(id) = job {
            r = self.wait_for(id, wait, w, &mut notes);
        }
        for i in r.iter().flat_map(|a| &a.images) {
            self.pictures.push_front(i.clone());
            self.pictures.truncate(PICTURES);
        }
        match (self.news.take(), r) {
            (Some(n), Ok(mut a)) => {
                a.text = format!("{n}\n{}", a.text);
                Ok(a)
            }
            (Some(n), Err(e)) => Err(Error::other(format!("{n}\n{e}"))),
            (None, r) => r,
        }
    }
    /// Run a tool where the document is.
    fn once(&mut self, name: &str, mut args: Value, w: &Work, notes: &mut Notes) -> Result<Answer> {
        if let Some(c) = &mut self.window {
            return c.call_with(name, args, &mut |news| {
                if let Some((done, what)) = news {
                    notes.tell(done, what);
                }
                notes.go_on()
            });
        }
        if args.is_null() {
            args = json!({});
        }
        if let Some(o) = args.as_object_mut() {
            o.insert("_client".into(), json!(w.client));
        }
        let (own, python) = (&mut self.own, &mut self.python);
        let done = AtomicBool::new(false);
        std::thread::scope(|t| {
            // progress is read from outside, so that it also shows while an operator is silent
            let watcher = t.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(100));
                    if let Some((d, what)) = progress::current() {
                        notes.tell(d, &what);
                    }
                    if !notes.go_on() {
                        progress::stop();
                    }
                }
            });
            let r = catch_unwind(AssertUnwindSafe(|| tools::call(Desk { session: own, python }, name, args)));
            done.store(true, Ordering::Relaxed);
            watcher.thread().unpark();
            r.unwrap_or_else(|p| {
                let m = p.downcast_ref::<String>().map(|s| &**s).or(p.downcast_ref::<&str>().copied()).unwrap_or("unknown");
                Err(Error::other(format!("{name} crashed ({m}); this is a bug in Genga. The document is still there")))
            })
        })
    }
    fn wait_for(&mut self, id: u64, seconds: f32, w: &Work, notes: &mut Notes) -> Result<Answer> {
        let end = Instant::now() + Duration::from_secs_f32(seconds);
        let ask = json!({ "id": id });
        loop {
            let s: jobs::State = match &mut self.window {
                Some(c) => serde_json::from_str(&c.call("job_state", ask.clone())?.text)?,
                None => jobs::state(id)?,
            };
            if s.finished || Instant::now() >= end {
                break;
            }
            notes.tell(s.done, &s.now);
            if !notes.go_on() {
                let _ = self.once("genga_job", json!({ "id": id, "cancel": true }), w, notes);
                return Err(Error::other("cancelled"));
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        self.once("genga_job", ask, w, notes)
    }
    fn resource(&mut self, uri: &str, w: &Work, out: &Out) -> Result<Value> {
        let text = |t: String, mime: &str| json!({ "uri": uri, "mimeType": mime, "text": t });
        let path = uri.strip_prefix("genga://").unwrap_or("");
        match path.split_once('/').unwrap_or((path, "")) {
            ("scene", _) => Ok(text(self.tool("genga_scene", json!({}), w, out)?.text, "text/plain")),
            ("operators", _) => Ok(text(guide::reference(), "text/markdown")),
            ("operator", n) => Ok(text(guide::operator(genga_ops::registry().get(n)?), "text/plain")),
            ("guide", n) => Ok(text(guide::topic(n)?, "text/markdown")),
            ("picture", n) => {
                let i = if n == "last" { 1 } else { n.parse().unwrap_or(0) };
                let p = self.pictures.get(i - 1usize.min(i)).filter(|_| i > 0).ok_or_else(|| Error::invalid(format!("there is no picture {n}; {} were made so far", self.pictures.len())))?;
                Ok(json!({ "uri": uri, "mimeType": mime(p), "blob": B64.encode(p) }))
            }
            _ => Err(Error::not_found("resource", uri, resources().iter().filter_map(|r| r["uri"].as_str()))),
        }
    }
}
