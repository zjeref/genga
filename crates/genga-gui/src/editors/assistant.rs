//! The assistant: say what you want, and Claude does it in this document while you watch. It runs
//! the user's own Claude Code program, connected to this window by the same tools that any agent
//! gets. All changes of one request are one undo step, shown as before and after.
//!
//! Nothing leaves this computer before the user presses Send (or one of the ready requests).

use crate::{app::MessageKind, editors::history, fields, icons::Icon, widgets::{button, icon_button, icon_toggle, note, right}, *};
use egui::{Color32, Id, Key, Rect, Role, Sense, Stroke, TextureHandle, Ui, WidgetInfo, pos2, vec2};
use genga_core::Doc;
use genga_ops::{Session, pictures::{self, Shot}};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}, mpsc::{Receiver, Sender, channel}},
    time::{Duration, Instant},
};

/// What the program is told besides the request.
const RULES: &str = concat!("You are the assistant inside the window of ", product!(), ", a 3D program. The user watches the open document while you change it with the genga tools; the picture they send is their view, and the note after their text says what is selected. \
Work directly: look, change, look again, and fix what does not look right before you say that it is done. Leave alone what the user did not ask about, and do not open, close or save files unless they ask. \
Everything you change for one request becomes one undo step that the user compares with before, so never undo your own work with an undo operator at the end. \
Units are metres and degrees, Z is up, the front is -Y. Ask back when a request can mean very different things. \
Answer in one to three plain sentences: the user sees the result.");
/// Programs that answer the same way, newest first where there are several.
const PLACES: &[&str] = &[".local/bin/claude", ".claude/local/claude", ".npm-global/bin/claude", ".bun/bin/claude", ".volta/bin/claude"];
/// Editors bring their own copy of the program.
const EXTENSIONS: &[&str] = &[".vscode-server/extensions", ".vscode/extensions", ".cursor-server/extensions", ".cursor/extensions", ".windsurf/extensions"];
/// How many pictures of tools are kept in the conversation.
const PICTURES: usize = 30;

struct Quick {
    label: &'static str,
    icon: Icon,
    tip: &'static str,
    ask: &'static str,
    /// works on the selection
    selected: bool,
}
const QUICK: &[Quick] = &[
    Quick { label: "Make Variants", icon: Icon::Grid, tip: "Six variants of what is selected, in one picture to choose from", selected: true,
        ask: "Show me six variants of what is selected with version.vary: for something made from a recipe vary its inputs, for anything else pass operators with $range and $pick for size, proportions and colours. Do not take one yourself; tell me which numbers you like and why." },
    Quick { label: "Clean Up", icon: Icon::Brush, tip: "Find mistakes in the scene and repair them, without changing the design", selected: false,
        ask: "Clean up this scene without changing its design: run scene.check, repair what is really wrong, give unnamed objects and materials good names, and put the objects into sensible collections. Tell me what you changed." },
    Quick { label: "Light This", icon: Icon::Light, tip: "Light and exposure that suit the scene", selected: false,
        ask: "Light this scene so that the subject stands out and the mood fits it. Judge it in the camera view, compare it with how it was, and adjust the exposure if needed. Do not move the objects." },
    Quick { label: "Suggest a Material", icon: Icon::Material, tip: "A fitting material for what is selected", selected: true,
        ask: "Think of three materials that would suit what is selected, try them, and leave the best one on. Tell me the other two in one line each." },
];

/// What most people come for: icon, name, what it does, how the request begins.
const STARTS: &[(Icon, &str, &str, &str)] = &[
    (Icon::Image, "From a Picture", "It becomes a model that moves, for your game",
        "Make a game asset for Godot 4 from a picture (guide: assets). Check it and show it to me before you export it.\nPicture (a file, and what it shows): \nMoves: idle, walk, run"),
    (Icon::Grid, "Set of Props", "Things, buildings and plants that match",
        "Make game assets for Godot 4 that belong together (guide: assets, props, nature). Show me one picture with all of them before you export them.\nThe place, and what it needs: "),
];

// ---------------------------------------------------------------- what was said

pub enum Item {
    You { text: String, with: Vec<String>, picture: Option<Picture> },
    Says(String),
    Tool(Tool),
    Done(Box<Outcome>),
    /// it went wrong, and what helps
    Trouble { text: String, help: &'static str },
}
#[derive(Clone)]
pub struct Picture {
    pub png: Arc<[u8]>,
    texture: Option<TextureHandle>,
}
impl Picture {
    fn new(png: Vec<u8>) -> Picture {
        Picture { png: png.into(), texture: None }
    }
    fn texture(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        if self.texture.is_none() && !self.png.is_empty() {
            match image::load_from_memory(&self.png) {
                Ok(i) => self.texture = Some(history::texture(ctx, &i.to_rgba8())),
                // broken: not tried again
                Err(_) => self.png = Arc::from([]),
            }
        }
        self.texture.clone()
    }
}
/// One use of a tool.
pub struct Tool {
    pub id: String,
    /// "genga_run"
    pub name: String,
    pub what: String,
    pub params: Value,
    /// parameters that are still arriving
    partial: String,
    since: Instant,
    /// seconds; `None` while it runs
    pub took: Option<f32>,
    pub failed: bool,
    pub text: String,
    pub pictures: Vec<Picture>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Open,
    Kept,
    Undone,
}
/// What one request changed.
pub struct Outcome {
    pub seconds: f32,
    /// dollars, as the program reports them
    pub cost: f64,
    pub verdict: Verdict,
    /// the user worked at the same time: the changes are not one undo step
    pub mixed: bool,
    before: Doc,
    after: Doc,
    revision: u64,
    pub(crate) pair: history::Pair,
}

impl Outcome {
    /// The pictures of before and after are there.
    pub fn has_pictures(&self) -> bool {
        self.pair.ready()
    }
}

enum News {
    Line(Value),
    /// it cannot even start
    Failed(String),
    End { ok: bool, complaint: String },
}
struct Run {
    rx: Receiver<News>,
    pid: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    since: Instant,
    text: String,
    before: Doc,
    /// undo steps that this request has made
    steps: usize,
    revision: u64,
    mixed: bool,
    /// a final answer has come
    result: Option<(f64, bool)>,
    /// text and tools arrive in pieces: the message was shown already
    pieces: bool,
}

/// The conversation. It belongs to the window, so it goes on while its panel is closed.
#[derive(Default)]
pub struct Chat {
    pub items: Vec<Item>,
    draft: String,
    run: Option<Run>,
    /// to go on with the same conversation
    session: Option<String>,
    /// dollars in this conversation
    pub cost: f64,
    /// words read and written, per message: the same message is reported several times
    tokens: std::collections::HashMap<String, [u64; 2]>,
    /// "opus", "sonnet"...; empty = what the user has set in Claude Code
    pub model: String,
    /// given by hand
    pub program: Option<PathBuf>,
    /// what the search found; `None` = not looked yet
    pub looked: Option<Option<PathBuf>>,
}

impl Chat {
    pub fn running(&self) -> bool {
        self.run.is_some()
    }
    /// The request that is being worked on, for the history.
    pub fn request(&self) -> Option<&str> {
        self.run.as_ref().map(|r| &*r.text)
    }
    /// Words read and written so far.
    pub fn tokens(&self) -> [u64; 2] {
        self.tokens.values().fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
    }
    /// The program to run: the one given by hand, or the first that is found.
    pub fn find(&mut self) -> Option<PathBuf> {
        if self.program.is_some() {
            return self.program.clone();
        }
        self.looked.get_or_insert_with(find_program).clone()
    }
    pub fn clear(&mut self) {
        self.stop();
        self.items.clear();
        self.tokens.clear();
        (self.session, self.cost) = (None, 0.0);
    }
    pub fn stop(&mut self) {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::Relaxed);
            end_process(r.pid.load(Ordering::Relaxed));
        }
    }
    /// A tool changed the document (or did not): called around every call of an agent, so that the
    /// changes of this request can be told from the user's own.
    pub(crate) fn before_call(&mut self, s: &Session) {
        if let Some(r) = &mut self.run {
            r.mixed |= s.revision() != r.revision;
        }
    }
    pub(crate) fn after_call(&mut self, s: &Session, steps: usize) {
        if let Some(r) = &mut self.run {
            r.steps += steps;
            r.revision = s.revision();
        }
    }

    /// One line of the program's output.
    fn hear(&mut self, v: &Value) {
        if let Some(id) = v["session_id"].as_str() {
            self.session = Some(id.into());
        }
        // agents of the agent talk among themselves
        if !v["parent_tool_use_id"].is_null() {
            return;
        }
        match v["type"].as_str().unwrap_or("") {
            "system" if v["subtype"] == "init" => {
                let state = v["mcp_servers"].as_array().into_iter().flatten().find(|s| s["name"] == "genga").and_then(|s| s["status"].as_str());
                if let Some("failed" | "needs-auth" | "disabled") = state {
                    self.items.push(Item::Trouble { text: "Claude could not connect to this window".into(), help: "It can talk, but not change the scene. Restart the program and try again." });
                }
            }
            "stream_event" => self.piece(&v["event"]),
            "assistant" => {
                let m = &v["message"];
                self.count(m["id"].as_str().unwrap_or(""), &m["usage"]);
                let shown = self.run.as_ref().is_some_and(|r| r.pieces);
                for b in m["content"].as_array().into_iter().flatten() {
                    match b["type"].as_str() {
                        Some("text") if !shown => self.say(b["text"].as_str().unwrap_or("")),
                        Some("tool_use") => self.tool(b["id"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or(""), &b["input"]),
                        _ => {}
                    }
                }
            }
            "user" => {
                for b in v["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
                    self.answered(b);
                }
            }
            "result" => {
                let bad = v["is_error"] == true || v["subtype"].as_str().is_some_and(|s| s != "success");
                let cost = v["total_cost_usd"].as_f64().unwrap_or(0.0);
                self.cost += cost;
                if let Some(r) = &mut self.run {
                    r.result = Some((cost, !bad));
                }
                if bad {
                    let t = v["result"].as_str().map(String::from).unwrap_or_else(|| match v["subtype"].as_str() {
                        Some("error_max_turns") => "It stopped after too many steps".into(),
                        Some("error_max_budget_usd") => "It stopped at the spending limit".into(),
                        _ => v["errors"][0].as_str().unwrap_or("It stopped with an error").to_string(),
                    });
                    self.trouble(&t);
                }
            }
            _ => {}
        }
    }
    fn piece(&mut self, e: &Value) {
        match e["type"].as_str().unwrap_or("") {
            "message_start" => {
                if let Some(r) = &mut self.run {
                    r.pieces = true;
                }
                self.count(e["message"]["id"].as_str().unwrap_or(""), &e["message"]["usage"]);
            }
            "content_block_start" => {
                let b = &e["content_block"];
                match b["type"].as_str() {
                    Some("text") => self.items.push(Item::Says(b["text"].as_str().unwrap_or("").into())),
                    Some("tool_use") => self.tool(b["id"].as_str().unwrap_or(""), b["name"].as_str().unwrap_or(""), &Value::Null),
                    _ => {}
                }
            }
            "content_block_delta" => match (e["delta"]["type"].as_str(), self.items.last_mut()) {
                (Some("text_delta"), Some(Item::Says(t))) => t.push_str(e["delta"]["text"].as_str().unwrap_or("")),
                (Some("text_delta"), _) => self.say(e["delta"]["text"].as_str().unwrap_or("")),
                (Some("input_json_delta"), Some(Item::Tool(t))) => {
                    t.partial.push_str(e["delta"]["partial_json"].as_str().unwrap_or(""));
                    // which operators it is writing, long before the last bracket
                    t.what = preview(&t.name, &t.partial);
                }
                _ => {}
            },
            _ => {}
        }
    }
    fn count(&mut self, id: &str, u: &Value) {
        if id.is_empty() || u.is_null() {
            return;
        }
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let now = [n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens"), n("output_tokens")];
        let t = self.tokens.entry(id.into()).or_default();
        *t = [t[0].max(now[0]), t[1].max(now[1])];
    }
    fn say(&mut self, t: &str) {
        if !t.trim().is_empty() {
            self.items.push(Item::Says(t.into()));
        }
    }
    fn tool(&mut self, id: &str, name: &str, params: &Value) {
        let name = name.strip_prefix("mcp__genga__").unwrap_or(name).to_string();
        let what = if params.is_null() { preview(&name, "") } else { agent::describe(&name, params) };
        match self.items.iter_mut().rev().find_map(|i| match i { Item::Tool(t) if t.id == id => Some(t), _ => None }) {
            Some(t) => (t.params, t.what, t.partial) = (params.clone(), what, String::new()),
            None => self.items.push(Item::Tool(Tool { id: id.into(), name, what, params: params.clone(), partial: String::new(), since: Instant::now(), took: None, failed: false, text: String::new(), pictures: vec![] })),
        }
    }
    fn answered(&mut self, b: &Value) {
        let Some(t) = self.items.iter_mut().rev().find_map(|i| match i { Item::Tool(t) if b["tool_use_id"] == *t.id => Some(t), _ => None }) else { return };
        t.took = Some(t.since.elapsed().as_secs_f32());
        t.failed = b["is_error"] == true;
        match &b["content"] {
            Value::String(s) => t.text = s.clone(),
            Value::Array(a) => {
                for c in a {
                    match c["type"].as_str() {
                        Some("text") => {
                            if !t.text.is_empty() {
                                t.text.push('\n');
                            }
                            t.text.push_str(c["text"].as_str().unwrap_or(""));
                        }
                        Some("image") => t.pictures.extend(c["source"]["data"].as_str().and_then(decode).map(Picture::new)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        // old pictures go
        let mut left = PICTURES;
        for i in self.items.iter_mut().rev() {
            if let Item::Tool(t) = i {
                left = left.saturating_sub(t.pictures.len());
                if left == 0 {
                    t.pictures.clear();
                }
            }
        }
    }
    fn trouble(&mut self, text: &str) {
        let l = text.to_lowercase();
        let help = if l.contains("/login") || l.contains("not logged in") || l.contains("invalid api key") || l.contains("oauth") || l.contains("authentication") {
            "Sign in first: open a terminal, start `claude`, type /login, and try again here."
        } else if l.contains("limit") && (l.contains("usage") || l.contains("reached") || l.contains("rate")) || l.contains("credit balance") {
            "This is a limit of your Claude account. Try again later, or choose a smaller model above."
        } else if l.contains("unknown option") || l.contains("unknown argument") {
            "This copy of Claude Code is old. Update it with `claude update` in a terminal."
        } else if l.contains("network") || l.contains("connection") || l.contains("enotfound") || l.contains("econn") {
            "Check the internet connection and try again."
        } else {
            ""
        };
        let text = text.trim();
        // the same complaint arrives as text, as result and on the error channel
        if self.items.last().is_some_and(|i| matches!(i, Item::Says(t) if t.trim() == text)) {
            self.items.pop();
        }
        if !matches!(self.items.last(), Some(Item::Trouble { .. })) {
            self.items.push(Item::Trouble { text: text.into(), help });
        }
    }
}
impl Drop for Chat {
    fn drop(&mut self) {
        self.stop();
    }
}
fn encode(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}
fn decode(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}
/// What a tool is about to do, from the first half of its parameters.
fn preview(tool: &str, partial: &str) -> String {
    let mut ops: Vec<&str> = vec![];
    for p in partial.split("\"op\"").skip(1) {
        let Some(op) = p.trim_start_matches([':', ' ']).strip_prefix('"').and_then(|p| p.split_once('"')) else { continue };
        if !ops.contains(&op.0) {
            ops.push(op.0);
        }
    }
    let more = ops.len().saturating_sub(3);
    match tool {
        "genga_run" if !ops.is_empty() => format!("{}{}", ops[..ops.len().min(3)].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }),
        "genga_run" => "Preparing changes".into(),
        "genga_look" => "Looking".into(),
        _ => meta::title(tool.trim_start_matches("genga_")),
    }
}

// ---------------------------------------------------------------- the program

fn find_program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("GENGA_CLAUDE").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).map(|d| d.join(name));
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let own = PLACES.iter().map(|p| home.join(p)).chain([PathBuf::from("/usr/local/bin/claude"), PathBuf::from("/opt/homebrew/bin/claude")]);
    path.chain(own).find(|p| p.is_file()).or_else(|| {
        let mut found: Vec<(Vec<u32>, PathBuf)> = EXTENSIONS
            .iter()
            .flat_map(|d| std::fs::read_dir(home.join(d)).into_iter().flatten().flatten())
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let version = n.strip_prefix("anthropic.claude-code-")?.split(['.', '-']).map_while(|x| x.parse().ok()).collect();
                Some((version, e.path().join("resources/native-binary").join(name))).filter(|f| f.1.is_file())
            })
            .collect();
        found.sort();
        found.pop().map(|f| f.1)
    })
}
fn end_process(pid: u32) {
    if pid == 0 {
        return;
    }
    // the whole group: the program and the tools it started
    let r = if cfg!(windows) {
        Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).status()
    } else {
        Command::new("kill").args(["-TERM", "--", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status()
    };
    if let Err(e) = r {
        log::warn!("cannot stop the assistant: {e}");
    }
}
struct Order {
    program: PathBuf,
    args: Vec<String>,
    config: Value,
    /// what to say, without the picture
    text: String,
    picture: Option<Receiver<Vec<u8>>>,
}
/// Start the program, hand it the request and pass on what it says.
fn serve(o: Order, tx: &Sender<News>, pid: &AtomicU32, stop: &AtomicBool, wake: &dyn Fn()) -> std::result::Result<(), String> {
    let mut content = vec![json!({ "type": "text", "text": o.text })];
    if let Some(p) = o.picture.and_then(|rx| rx.recv_timeout(Duration::from_secs(30)).ok()).filter(|p| !p.is_empty()) {
        content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": encode(&p) } }));
    }
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    // away from the user's projects, whose rules are not about this
    let home = std::env::temp_dir().join(format!("{}-assistant", NAME.to_lowercase()));
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let config = home.join(format!("tools-{}-{}.json", std::process::id(), pid as *const _ as usize));
    std::fs::write(&config, o.config.to_string()).map_err(|e| format!("{}: {e}", config.display()))?;
    let mut c = Command::new(&o.program);
    c.args(&o.args).arg("--mcp-config").arg(&config).current_dir(&home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // started from a terminal of Claude Code it would think that it runs inside itself
    for k in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SSE_PORT"] {
        c.env_remove(k);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let mut child = c.spawn().map_err(|e| format!("{} cannot be started: {e}", o.program.display()))?;
    pid.store(child.id(), Ordering::Relaxed);
    if let Some(mut i) = child.stdin.take() {
        let line = json!({ "type": "user", "message": { "role": "user", "content": content } }).to_string();
        // a program that ends at once closes this; the reason comes on the other channels
        let _ = i.write_all(line.as_bytes()).and_then(|_| i.write_all(b"\n"));
    }
    let err = child.stderr.take();
    let complaint = std::thread::spawn(move || {
        let mut t = vec![];
        err.map(|e| e.take(200_000).read_to_end(&mut t));
        String::from_utf8_lossy(&t).trim().to_string()
    });
    let mut plain = String::new();
    for l in child.stdout.take().map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(std::io::Result::ok) {
        match serde_json::from_str::<Value>(&l) {
            Ok(v) if v.is_object() => {
                if tx.send(News::Line(v)).is_err() {
                    break;
                }
                wake();
            }
            _ if plain.len() < 4000 => plain = format!("{plain}{l}\n"),
            _ => {}
        }
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    pid.store(0, Ordering::Relaxed);
    let _ = std::fs::remove_file(&config);
    let mut complaint = complaint.join().unwrap_or_default();
    if complaint.is_empty() {
        complaint = plain;
    }
    let _ = tx.send(News::End { ok, complaint });
    wake();
    Ok(())
}
/// "Table" (mesh, 1.6 × 0.9 × 0.75 m)
fn about(s: &mut Session, n: &str) -> String {
    let kind = s.doc.objects.get(n).map(|o| o.data.type_name().to_lowercase()).unwrap_or_default();
    match s.bounds(n) {
        Ok(b) if !b.is_empty() && b.size().max_element() > 0.0 => {
            let (z, c) = (b.size(), b.center());
            format!("\"{n}\" ({kind}, {:.2} x {:.2} x {:.2} m, centre {:.2} {:.2} {:.2})", z.x, z.y, z.z, c.x, c.y, c.z)
        }
        _ => format!("\"{n}\" ({kind})"),
    }
}

impl App {
    /// Send a request to the assistant, with the selection and a picture of the view if wanted.
    pub fn ask(&mut self, text: &str, selection: bool, view: bool) {
        let text = text.trim();
        if text.is_empty() || self.assistant.running() {
            return;
        }
        let Some(program) = self.assistant.find() else {
            return self.assistant.items.push(Item::Trouble { text: "Claude Code was not found on this computer".into(), help: INSTALL });
        };
        self.finish_edit();
        if !self.agent.listening() && self.agent.failed.is_none() {
            self.listen();
        }
        let d = &self.session.doc;
        let picked: Vec<String> = if selection { d.selection.objects.iter().cloned().collect() } else { vec![] };
        let mut info = vec![format!("Document: {}, {} objects, frame {}", d.path.as_ref().and_then(|p| p.file_name()).map_or("not saved yet".into(), |n| n.to_string_lossy().into_owned()), d.objects.len(), d.scene.frame_current)];
        let mode = d.selection.mode;
        if mode != genga_core::Mode::Object {
            info.push(format!("The user is in {mode:?} mode"));
        }
        if !picked.is_empty() {
            let l: Vec<String> = picked.iter().take(12).map(|n| about(&mut self.session, n)).collect();
            info.push(format!("Selected: {}{}", l.join(", "), if picked.len() > 12 { format!(" and {} more", picked.len() - 12) } else { String::new() }));
        } else if selection {
            info.push("Nothing is selected".into());
        }
        if view {
            info.push("The picture shows the user's 3D view".into());
        }
        // `$GENGA_PROGRAM` when the window runs inside another program: a test, Python
        let me = std::env::var("GENGA_PROGRAM").ok().or_else(|| Some(std::env::current_exe().ok()?.display().to_string())).unwrap_or("genga".into());
        let mut args: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--include-partial-messages", "--verbose", "--strict-mcp-config", "--allowedTools", "mcp__genga__*", "--tools", "", "--append-system-prompt", RULES].iter().map(|s| s.to_string()).collect();
        let more = [("--model", Some(self.assistant.model.clone()).filter(|m| !m.is_empty())), ("--resume", self.assistant.session.clone())];
        more.into_iter().filter_map(|(k, v)| Some([k.to_string(), v?])).for_each(|a| args.extend(a));
        let order = Order {
            program,
            args,
            // the number says which window, when several are open
            config: json!({ "mcpServers": { "genga": { "type": "stdio", "command": me, "args": ["mcp"], "env": { "GENGA_WINDOW": std::process::id().to_string(), "GENGA_CLIENT": agent::ASSISTANT } } } }),
            text: format!("{text}\n\n<window>\n{}\n</window>", info.join("\n")),
            picture: view.then(|| self.view_picture()),
        };
        let (tx, rx) = channel();
        let (pid, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let ctx = self.egui.clone();
        {
            let (pid, stop) = (pid.clone(), stop.clone());
            std::thread::spawn(move || {
                let wake = || ctx.request_repaint();
                if let Err(e) = serve(order, &tx, &pid, &stop, &wake) {
                    let _ = tx.send(News::Failed(e));
                    wake();
                }
            });
        }
        let c = &mut self.assistant;
        c.items.push(Item::You { text: text.into(), with: picked, picture: None });
        c.run = Some(Run { rx, pid, stop, since: Instant::now(), text: text.into(), before: self.session.doc.clone(), steps: 0, revision: self.session.revision(), mixed: false, result: None, pieces: false });
    }
    /// What the 3D view shows, as a PNG that comes later; without a view the scene's camera.
    fn view_picture(&mut self) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        let view = self.layout.areas().iter().filter(|a| a.kind == EditorKind::View3D).find_map(|a| self.worker.asked(a.id));
        let doc = self.session.doc.clone();
        self.worker.start(self.egui.clone());
        self.worker.lend(move |r| {
            let img = match (view, r.as_mut()) {
                (Some(w), Some(r)) => {
                    let mut e = (*w.scene).clone();
                    let k = (960.0 / w.view.width.max(w.view.height).max(1) as f32).min(1.0);
                    let mut scene = (*e.scene).clone();
                    let set = &mut scene.render;
                    (set.resolution_x, set.resolution_y, set.resolution_percentage) = ((w.view.width as f32 * k) as u32, (w.view.height as f32 * k) as u32, 100);
                    (set.samples, set.use_motion_blur, set.film_transparent) = (24, false, false);
                    e.scene = Arc::new(scene);
                    e.camera = Some(w.view.camera.clone());
                    r.picture(&e).ok()
                }
                _ => None,
            };
            let img = img.unwrap_or_else(|| {
                let mut s = Session::with(Doc::empty());
                if let Some(r) = r.take() {
                    s.give_renderer(r);
                }
                let img = pictures::shot(&mut s, &doc, &Shot { width: 800, height: 520, samples: 16, ..Default::default() });
                *r = s.take_renderer();
                img
            });
            let _ = tx.send(pictures::png(&img));
        });
        rx
    }
    /// Take in what the assistant has said since the last frame.
    pub(crate) fn assistant_news(&mut self) {
        let mut end = None;
        while let Some(n) = self.assistant.run.as_ref().and_then(|r| r.rx.try_recv().ok()) {
            match n {
                News::Line(v) => self.assistant.hear(&v),
                News::Failed(e) => end = Some((false, e)),
                News::End { ok, complaint } => end = Some((ok, complaint)),
            }
        }
        if let Some((ok, complaint)) = end {
            self.assistant_done(ok, &complaint);
        }
        let ctx = self.egui.clone();
        for i in &mut self.assistant.items {
            if let Item::Done(o) = i {
                o.pair.news(&ctx);
            }
        }
    }
    fn assistant_done(&mut self, ok: bool, complaint: &str) {
        self.finish_edit();
        let c = &mut self.assistant;
        let Some(r) = c.run.take() else { return };
        // tools that never got an answer
        for i in &mut c.items {
            if let Item::Tool(t) = i {
                if t.took.is_none() {
                    (t.took, t.failed) = (Some(t.since.elapsed().as_secs_f32()), true);
                }
            }
        }
        let stopped = r.stop.load(Ordering::Relaxed);
        if stopped {
            c.items.push(Item::Trouble { text: "Stopped".into(), help: "" });
        } else if r.result.is_none() {
            let t = if complaint.trim().is_empty() { if ok { "It ended without an answer" } else { "It ended unexpectedly" } } else { complaint };
            let tail: Vec<&str> = t.lines().rev().take(6).collect();
            c.trouble(&tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
        }
        if r.steps == 0 {
            return;
        }
        let mixed = r.mixed || self.session.revision() != r.revision;
        if !mixed {
            let from = self.session.undo_depth().saturating_sub(r.steps);
            let short: String = r.text.lines().next().unwrap_or("").chars().take(60).collect();
            self.session.squash_undo(from, &format!("Assistant: {short}"));
        }
        let (before, after) = (r.before.clone(), self.session.doc.clone());
        let pair = history::Pair::new(self, &before, &after, ["Before", "After"]);
        if pair.changes.is_empty() {
            return;
        }
        let revision = self.session.revision();
        self.assistant.items.push(Item::Done(Box::new(Outcome { pair, seconds: r.since.elapsed().as_secs_f32(), cost: r.result.map_or(0.0, |r| r.0), verdict: Verdict::Open, mixed, before, after, revision })));
    }
    /// Take back what a request did (`undo`), or bring it back.
    fn judge(&mut self, item: usize, to: Verdict) {
        let Some(Item::Done(o)) = self.assistant.items.get_mut(item) else { return };
        let was = std::mem::replace(&mut o.verdict, to);
        let untouched = o.revision == self.session.revision();
        let target = match (was, to) {
            (Verdict::Undone, Verdict::Undone) => return,
            (_, Verdict::Undone) => o.before.clone(),
            (Verdict::Undone, _) => o.after.clone(),
            _ => return,
        };
        self.adjust = None;
        if untouched && !o.mixed && to == Verdict::Undone {
            self.session.undo();
        } else if untouched && !o.mixed && was == Verdict::Undone {
            self.session.redo();
        } else {
            // other things happened since: a new step, so that they can be had back
            self.session.restore(target, if to == Verdict::Undone { "Back to Before the Assistant" } else { "Assistant's Changes Again" });
        }
        let now = self.session.revision();
        if let Some(Item::Done(o)) = self.assistant.items.get_mut(item) {
            o.revision = now;
        }
        self.egui.request_repaint();
    }
}
const INSTALL: &str = "Install it with `curl -fsSL https://claude.ai/install.sh | bash` in a terminal, start `claude` once to sign in, and press Look Again.";

// ---------------------------------------------------------------- the panel

/// The panel; the conversation itself is in [`App::assistant`].
pub struct Assistant {
    selection: bool,
    view: bool,
    focus: bool,
    open: std::collections::HashSet<String>,
    big: Option<TextureHandle>,
}
impl Default for Assistant {
    fn default() -> Self {
        Assistant { selection: true, view: true, focus: false, open: Default::default(), big: None }
    }
}

/// `**bold**`, `` `code` ``, headings and lists as one block of text.
fn rich(t: &str, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let format = |font: egui::FontId, color: Color32, back: Color32| egui::TextFormat { font_id: font, color, background: back, line_height: Some(17.0), ..Default::default() };
    let normal = format(theme::font(), theme::TEXT, Color32::TRANSPARENT);
    let bold = format(theme::bold(theme::TEXT_SIZE), Color32::WHITE, Color32::TRANSPARENT);
    let code = format(theme::mono(), Color32::from_rgb(0xd8, 0xc8, 0xa0), Color32::from_gray(0x24));
    let mut block = false;
    for (i, l) in t.trim().lines().enumerate() {
        if l.trim_start().starts_with("```") {
            block = !block;
            continue;
        }
        if i > 0 {
            job.append("\n", 0.0, normal.clone());
        }
        if block {
            job.append(l, 0.0, code.clone());
            continue;
        }
        let head = l.trim_start_matches('#');
        if head.len() < l.len() && head.starts_with(' ') {
            job.append(head.trim(), 0.0, bold.clone());
            continue;
        }
        let bullet = l.trim_start();
        let l = match bullet.strip_prefix("- ").or(bullet.strip_prefix("* ")) {
            Some(rest) => {
                job.append("•  ", (l.len() - bullet.len()) as f32 * 4.0 + 4.0, normal.clone());
                rest
            }
            None => l,
        };
        for (i, part) in l.split('`').enumerate() {
            if i % 2 == 1 {
                job.append(part, 0.0, code.clone());
                continue;
            }
            for (j, p) in part.split("**").enumerate() {
                job.append(p, 0.0, if j % 2 == 1 { bold.clone() } else { normal.clone() });
            }
        }
    }
    job
}
fn thousands(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..100_000 => format!("{:.1}k", n as f64 / 1000.0),
        1_000_000.. => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{}k", n / 1000),
    }
}
fn dollars(c: f64) -> String {
    if c > 0.0 && c < 0.01 { "< $0.01".into() } else { format!("${c:.2}") }
}
/// A picture as wide as there is room, that grows on a click.
fn show(ui: &mut Ui, t: &TextureHandle, name: &str, room: egui::Vec2, round: f32) -> egui::Response {
    let s = t.resolution_vec2();
    let k = (room.x / s.x).min(room.y / s.y).min(1.0);
    let (id, r) = ui.allocate_space(s * k);
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, name));
    egui::Image::new(t).corner_radius(round).paint_at(ui, r);
    resp.on_hover_text("Click to enlarge")
}

impl Assistant {
    fn item(&mut self, ui: &mut Ui, app: &mut App, i: usize, last: bool) {
        let ctx = ui.ctx().clone();
        let width = ui.available_width();
        let mut verdict = None;
        let mut item = std::mem::replace(&mut app.assistant.items[i], Item::Says(String::new()));
        match &mut item {
            Item::You { text, with, picture } => {
                ui.add_space(6.0);
                egui::Frame::new().fill(Color32::from_rgb(0x2f, 0x43, 0x63)).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    ui.add(egui::Label::new(egui::RichText::new(&*text).color(Color32::WHITE)).wrap().selectable(true));
                    if !with.is_empty() {
                        let l = with.iter().take(4).map(|s| &**s).collect::<Vec<_>>().join(", ");
                        ui.label(egui::RichText::new(format!("with {l}{}", if with.len() > 4 { format!(" and {} more", with.len() - 4) } else { String::new() })).size(11.0).color(Color32::from_rgb(0xa8, 0xbc, 0xdc)));
                    }
                    if let Some(t) = picture.as_mut().and_then(|p| p.texture(&ctx)) {
                        show(ui, &t, "The view", vec2(140.0, 90.0), 4.0);
                    }
                });
            }
            Item::Says(t) => {
                let j = rich(t, width);
                ui.add(egui::Label::new(j).wrap().selectable(true));
            }
            Item::Tool(t) => self.tool(ui, t),
            Item::Trouble { text, help } => {
                let calm = text == "Stopped";
                egui::Frame::new().fill(if calm { theme::CARD } else { Color32::from_rgb(0x4a, 0x2c, 0x2c) }).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    ui.add(egui::Label::new(egui::RichText::new(&*text).color(if calm { theme::TEXT_DIM } else { Color32::WHITE })).wrap().selectable(true));
                    if !help.is_empty() {
                        ui.add(egui::Label::new(rich(help, width - 20.0)).wrap().selectable(true));
                    }
                    if last && *help == INSTALL {
                        ui.horizontal(|ui| {
                            if button(ui, Some(Icon::Refresh), "Look Again").clicked() {
                                app.assistant.looked = None;
                                match app.assistant.find() {
                                    Some(p) => app.say(MessageKind::Info, format!("Found {}", p.display())),
                                    None => app.say(MessageKind::Warning, "Still not found"),
                                }
                            }
                            if button(ui, Some(Icon::Copy), "Copy Command").clicked() {
                                ui.ctx().copy_text("curl -fsSL https://claude.ai/install.sh | bash".into());
                            }
                        });
                        let (_, r) = ui.allocate_space(vec2(width - 20.0, theme::ROW));
                        let now = app.assistant.program.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                        if let Some(p) = fields::text(ui, Id::unique("claude-path"), r, &now, "Path of the claude program", "or type where it is").value {
                            let p = PathBuf::from(p.trim());
                            if Path::is_file(&p) {
                                app.assistant.program = Some(p);
                            } else {
                                app.say(MessageKind::Warning, format!("{} is not a program", p.display()));
                            }
                        }
                    }
                });
            }
            Item::Done(o) => verdict = self.outcome(ui, o, i),
        }
        app.assistant.items[i] = item;
        if let Some(v) = verdict {
            app.judge(i, v);
        }
        ui.add_space(4.0);
    }
    fn tool(&mut self, ui: &mut Ui, t: &mut Tool) {
        let width = ui.available_width();
        let open = self.open.contains(&t.id);
        let (id, r) = ui.allocate_space(vec2(width, 22.0));
        let resp = ui.interact(r, id, Sense::click());
        let name = format!("Tool: {}", t.what);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        let p = ui.painter();
        p.rect_filled(r, 5.0, if resp.hovered() { theme::PANEL_HEAD } else { theme::CARD });
        let c = pos2(r.left() + 13.0, r.center().y);
        match (t.took, t.failed) {
            (None, _) => {
                // a turning arc
                let a = ui.input(|i| i.time) as f32 * 5.0;
                let pts: Vec<_> = (0..=14).map(|i| c + vec2((a + i as f32 * 0.3).cos(), (a + i as f32 * 0.3).sin()) * 5.0).collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.6, theme::ACTIVE)));
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            }
            (_, true) => Icon::Warning.paint(p, Rect::from_center_size(c, vec2(13.0, 13.0)), theme::WARNING),
            _ => Icon::Check.paint(p, Rect::from_center_size(c, vec2(12.0, 12.0)), theme::OK),
        }
        let time = t.took.filter(|s| *s >= 0.1).map(|s| format!("{s:.1} s")).unwrap_or_default();
        let g = p.layout_no_wrap(time, egui::FontId::proportional(10.5), theme::TEXT_DIM);
        let end = r.right() - g.size().x - 8.0;
        p.galley(pos2(end, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
        let g = fields::cut(p, &t.what, theme::font(), theme::TEXT, end - r.left() - 30.0);
        p.galley(pos2(r.left() + 25.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
        if resp.on_hover_text("Click for everything that was asked and answered").clicked() && !self.open.remove(&t.id) {
            self.open.insert(t.id.clone());
        }
        if !t.pictures.is_empty() {
            let ctx = ui.ctx().clone();
            ui.horizontal_wrapped(|ui| {
                let n = t.pictures.len();
                for p in &mut t.pictures {
                    if let Some(x) = p.texture(&ctx) {
                        if show(ui, &x, "Picture from the assistant", vec2(if n == 1 { width } else { width / 2.0 - 6.0 }, 220.0), 5.0).clicked() {
                            self.big = Some(x);
                        }
                    }
                }
            });
        }
        if open {
            let q = serde_json::to_string_pretty(&t.params).unwrap_or_default();
            let cut = |s: &str| if s.chars().count() > 6000 { format!("{}…", s.chars().take(6000).collect::<String>()) } else { s.to_string() };
            for (s, c) in [(cut(&q), theme::TEXT_DIM), (cut(&t.text), if t.failed { Color32::from_rgb(0xff, 0x9a, 0x90) } else { Color32::from_gray(0xc0) })] {
                if !s.is_empty() && s != "null" {
                    ui.add(egui::Label::new(egui::RichText::new(s).font(theme::mono()).size(11.0).color(c)).wrap().selectable(true));
                }
            }
        } else if t.failed && !t.text.is_empty() {
            // the rest is for the assistant: what there is instead
            let l = t.text.lines().next().unwrap_or("");
            let l = l.split("; did you mean").next().unwrap_or(l);
            let l = l.split(" Available: ").next().unwrap_or(l);
            note(ui, &if l.chars().count() > 160 { format!("{}…", l.chars().take(160).collect::<String>()) } else { l.to_string() });
        }
    }
    /// Before and after, with the way back.
    fn outcome(&mut self, ui: &mut Ui, o: &mut Outcome, i: usize) -> Option<Verdict> {
        let mut out = None;
        egui::Frame::new().fill(theme::CARD).stroke(Stroke::new(1.0, theme::LINE)).corner_radius(8.0).inner_margin(9.0).show(ui, |ui| {
            o.pair.ui(ui);
            ui.add_space(3.0);
            let open = self.open.contains(&format!("done-{i}"));
            let n = o.pair.changes.len();
            o.pair.list(ui, if open { n } else { 4 });
            if n > 4 && !open && ui.link(format!("{} more changes", n - 4)).clicked() {
                self.open.insert(format!("done-{i}"));
            }
            if o.mixed {
                note(ui, "You worked at the same time, so these changes are separate undo steps.");
            }
            ui.horizontal(|ui| {
                match o.verdict {
                    Verdict::Open => {
                        if button(ui, Some(Icon::Check), "Keep").on_hover_text("It stays as it is; Ctrl+Z still takes it back").clicked() {
                            out = Some(Verdict::Kept);
                        }
                        if button(ui, Some(Icon::Undo), "Undo").on_hover_text("Back to how it was before this request").clicked() {
                            out = Some(Verdict::Undone);
                        }
                    }
                    Verdict::Kept => {
                        ui.label(egui::RichText::new("Kept").color(theme::OK));
                        if button(ui, Some(Icon::Undo), "Undo").clicked() {
                            out = Some(Verdict::Undone);
                        }
                    }
                    Verdict::Undone => {
                        ui.label(egui::RichText::new("Undone").color(theme::TEXT_DIM));
                        if button(ui, Some(Icon::Redo), "Bring Back").clicked() {
                            out = Some(Verdict::Kept);
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cost = if o.cost > 0.0 { format!(" · {}", dollars(o.cost)) } else { String::new() };
                    ui.label(egui::RichText::new(format!("{}{cost}", jobs::time(o.seconds))).size(11.0).color(theme::TEXT_DIM));
                });
            });
        });
        out
    }
    fn hello(&mut self, ui: &mut Ui, app: &mut App) {
        ui.add_space(ui.available_height() * 0.12);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("What shall we make?").font(theme::bold(16.0)).color(Color32::WHITE));
            ui.add_space(2.0);
            note(ui, "Claude works in the open document while you watch. Each request is one undo step.");
            ui.add_space(8.0);
        });
        // the two large jobs, side by side
        let w = (ui.available_width() - 6.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (icon, name, about, ask) in STARTS {
                let (id, r) = ui.allocate_space(vec2(w, 74.0));
                let resp = ui.interact(r, id, Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, *name));
                ui.painter().rect(r, 6.0, if resp.hovered() { theme::PANEL_HEAD } else { theme::CARD }, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
                icon.paint(ui.painter(), Rect::from_min_size(r.min + vec2(10.0, 9.0), vec2(16.0, 16.0)), theme::TEXT);
                let g = fields::cut(ui.painter(), name, theme::bold(13.0), Color32::WHITE, w - 42.0);
                ui.painter().galley(r.min + vec2(32.0, 17.0 - g.size().y / 2.0), g, Color32::WHITE);
                let g = ui.painter().layout((*about).into(), theme::font(), theme::TEXT, w - 20.0);
                ui.painter().with_clip_rect(r).galley(r.min + vec2(10.0, 31.0), g, theme::TEXT);
                if resp.on_hover_text("Puts the beginning of the request into the box below; nothing is sent yet").clicked() {
                    app.assistant.draft = (*ask).into();
                    self.focus = true;
                }
            }
        });
        ui.add_space(4.0);
        for t in ["A small wooden desk with a lamp, a mug and three books", "Make the selected object look old and worn", "Set up a camera for a low, dramatic view"] {
            let (id, r) = ui.allocate_space(vec2(ui.available_width(), 26.0));
            let resp = ui.interact(r, id, Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t));
            ui.painter().rect(r, 6.0, if resp.hovered() { theme::PANEL_HEAD } else { theme::CARD }, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
            let g = fields::cut(ui.painter(), t, theme::font(), theme::TEXT, r.width() - 20.0);
            ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, theme::TEXT);
            if resp.on_hover_text("Puts this into the box below; nothing is sent yet").clicked() {
                app.assistant.draft = t.into();
                self.focus = true;
            }
            ui.add_space(1.0);
        }
    }
    /// The box to write in, with everything that belongs to it.
    fn input(&mut self, ui: &mut Ui, app: &mut App) {
        let running = app.assistant.running();
        let picked = app.session.doc.selection.objects.len();
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for q in QUICK {
                let on = !running && (!q.selected || picked > 0);
                // no `add_enabled_ui`: what is inside one does not go to the next row
                let w = ui.painter().layout_no_wrap(q.label.into(), theme::font(), theme::TEXT).size().x;
                let (id, r) = ui.allocate_space(vec2(w + 38.0, theme::ROW));
                let mut u = ui.new_child(egui::UiBuilder::new().id_salt(q.label).max_rect(r));
                if !on {
                    u.disable();
                }
                let r = fields::button_at(&mut u, id, r, Some(q.icon), q.label, false, theme::ROUND.into());
                let r = if q.selected && picked == 0 { r.on_disabled_hover_text("Select something first") } else { r.on_hover_text(q.tip) };
                if r.clicked() {
                    send = Some((q.ask.to_string(), true));
                }
            }
        });
        ui.add_space(2.0);
        let c = &mut app.assistant;
        let rows = c.draft.lines().count().clamp(2, 7);
        egui::Frame::new().fill(theme::FIELD).stroke(Stroke::new(1.0, theme::LINE)).corner_radius(7.0).inner_margin(egui::Margin { left: 8, right: 5, top: 6, bottom: 5 }).show(ui, |ui| {
            let id = Id::unique("assistant-text");
            // Enter sends, Shift+Enter starts a new line
            let enter = ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
            let te = egui::TextEdit::multiline(&mut c.draft).id(id).frame(egui::Frame::NONE).font(theme::font()).desired_rows(rows).desired_width(f32::INFINITY)
                .hint_text(egui::RichText::new(if c.items.is_empty() { "Describe what you want" } else { "Go on, or ask for something else" }).color(theme::TEXT_DIM));
            let resp = ui.add(te).accessible_name("Message to the assistant");
            if std::mem::take(&mut self.focus) {
                resp.request_focus();
            }
            ui.horizontal(|ui| {
                let s = if picked == 0 { "Tell what is selected (nothing now)".to_string() } else { format!("Tell what is selected ({picked})") };
                if icon_toggle(ui, Icon::Object, &s, self.selection).clicked() {
                    self.selection = !self.selection;
                }
                if icon_toggle(ui, Icon::Image, "Send a picture of the 3D view along", self.view).clicked() {
                    self.view = !self.view;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if running {
                        if button(ui, Some(Icon::Stop), "Stop").on_hover_text("What is done so far stays, and can be undone").clicked() {
                            c.stop();
                        }
                    } else {
                        let on = !c.draft.trim().is_empty();
                        let r = ui.add_enabled_ui(on, |ui| {
                            let (id, r) = ui.allocate_space(vec2(58.0, theme::ROW));
                            fields::button_at(ui, id, r, Some(Icon::Up), "Send", on, theme::ROUND.into())
                        }).inner;
                        if on && (r.on_hover_text("Sends your text, the picture and what Claude looks up in this document to Anthropic, through your own Claude account").clicked() || enter) {
                            send = Some((std::mem::take(&mut c.draft), false));
                        }
                    }
                });
            });
        });
        if let Some((t, quick)) = send {
            app.ask(&t, self.selection || quick, self.view);
        }
    }
}
impl Editor for Assistant {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if icon_button(ui, Icon::Plus, "New Conversation").clicked() {
            app.assistant.clear();
        }
        let c = &mut app.assistant;
        let names = [("", "Your Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
        let now = names.iter().find(|n| n.0 == c.model).map_or("Model", |n| if n.0.is_empty() { "Model" } else { n.1 });
        widgets::menu(ui, now, |ui| {
            for (id, label) in names {
                if widgets::menu_item(ui, (c.model == id).then_some(Icon::Check), label, "").clicked() {
                    c.model = id.into();
                }
            }
        });
        right(ui, |ui| {
            let [read, written] = c.tokens();
            if read + written > 0 {
                let t = match &c.run {
                    Some(r) => format!("{}  ·  {} tokens", jobs::time(r.since.elapsed().as_secs_f32()), thousands(read + written)),
                    None if c.cost > 0.0 => dollars(c.cost),
                    None => format!("{} tokens", thousands(read + written)),
                };
                ui.label(egui::RichText::new(t).color(theme::TEXT_DIM)).on_hover_text(format!("This conversation: {}, {} tokens read, {} written. With a subscription this is what it would have cost, not a bill.", dollars(c.cost), thousands(read), thousands(written)));
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, theme::PANEL);
        if let Some(t) = &self.big {
            let r = all.shrink(8.0);
            let s = t.resolution_vec2();
            let k = (r.width() / s.x).min(r.height() / s.y).min(1.5);
            egui::Image::new(t).paint_at(ui, Rect::from_center_size(r.center(), s * k));
            let resp = ui.interact(all, ui.scope_id().with("big"), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close the picture"));
            if resp.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                self.big = None;
            }
            return;
        }
        let room = all.shrink2(vec2(10.0, 6.0));
        // the box below first: it says how much is left
        let id = Id::unique(("assistant-input", app.area));
        let high: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(108.0);
        let mut low = ui.new_child(egui::UiBuilder::new().id_salt("input").max_rect(room.with_min_y(room.bottom() - high)));
        self.input(&mut low, app);
        let used = low.min_rect().height();
        if (used - high).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
        let list = room.with_max_y(room.bottom() - high - 6.0);
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("talk").max_rect(list));
        u.set_clip_rect(list.expand2(vec2(10.0, 0.0)).intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(("assistant", app.area)).auto_shrink([false, false]).stick_to_bottom(true).show(&mut u, |ui| {
            ui.set_width(list.width() - 4.0);
            let n = app.assistant.items.len();
            if n == 0 {
                return self.hello(ui, app);
            }
            for i in 0..n {
                self.item(ui, app, i, i + 1 == n);
            }
            if app.assistant.running() && !matches!(app.assistant.items.last(), Some(Item::Tool(t)) if t.took.is_none()) {
                let dots = ".".repeat(1 + (ui.input(|i| i.time) * 2.5) as usize % 3);
                ui.label(egui::RichText::new(format!("Thinking{dots}")).color(theme::TEXT_DIM));
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
        });
    }
    fn hints(&self, app: &App) -> Vec<Hint> {
        if app.assistant.running() { vec![] } else { vec![("Enter", "Send".into()), ("Shift Enter", "New Line".into())] }
    }
    fn save(&self) -> Value {
        json!({ "selection": self.selection, "view": self.view })
    }
    fn load(&mut self, v: &Value) {
        self.selection = v["selection"].as_bool().unwrap_or(self.selection);
        self.view = v["view"].as_bool().unwrap_or(self.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_with_marks() {
        let j = rich("# Title\nA **bold** word and `code`\n- one\n```\nlet x\n```", 200.0);
        assert_eq!(j.text, "Title\nA bold word and code\n•  one\nlet x");
        assert_eq!(thousands(18_432), "18.4k");
        assert_eq!(dollars(0.004), "< $0.01");
    }
    #[test]
    fn half_written_parameters_say_what_comes() {
        assert_eq!(preview("genga_run", "{\"ops\": [{\"op\": \"object.add\", \"type\": \"cube\"}, {\"op\":\"place.on\", \"obj"), "object.add, place.on");
        assert_eq!(preview("genga_run", "{\"ops\": [{\"op\": \"obj"), "Preparing changes");
    }
    #[test]
    fn complaints_come_with_help() {
        let mut c = Chat::default();
        c.say("Invalid API key · Please run /login");
        c.hear(&json!({ "type": "result", "subtype": "success", "is_error": true, "result": "Invalid API key · Please run /login", "session_id": "s" }));
        assert_eq!(c.items.len(), 1);
        assert!(matches!(&c.items[0], Item::Trouble { help, .. } if help.contains("Sign in")));
        assert_eq!(c.session.as_deref(), Some("s"));
    }
}
