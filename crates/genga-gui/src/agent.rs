//! The window's side of the link to agents: Claude Code and others work in the open document, and the
//! user watches. Quick tools run between two pictures of the window, slow ones on the render thread
//! with a copy of the document, so the window never stands still.

use crate::{app::MessageKind, icons::Icon, *};
use egui::{Color32, Ui, vec2};
use genga_agent::{live::{Call, Reply, Server}, tools::{self, Answer, Desk}};
use genga_ops::Session;
use std::{collections::VecDeque, sync::{Arc, Mutex}, time::{Duration, Instant}};

/// How many calls the list keeps, and of how many the pictures.
const KEEP: usize = 200;
const PICTURES: usize = 24;
/// The name under which the program started by the assistant panel connects.
pub(crate) const ASSISTANT: &str = "Assistant";

#[derive(Default)]
pub struct Link {
    server: Option<Server>,
    /// why nobody can connect
    pub failed: Option<String>,
    /// newest last
    pub calls: VecDeque<Shown>,
    finished: Arc<Mutex<Vec<Finished>>>,
    next: u64,
    /// programs that were there a moment ago
    known: Vec<String>,
    /// stills and films that go on in the background after the call was answered
    pub(crate) jobs: Vec<Running>,
    polled: Option<Instant>,
}
/// A background job an agent has started.
pub struct Running {
    /// its number in `genga_job`
    pub job: u64,
    /// the call that started it
    pub shown: Option<u64>,
    pub what: String,
    pub done: f32,
    pub now: String,
    /// it makes an asset for this window
    pub asset: Option<making::Making>,
}
/// A call as the Agent page lists it.
pub struct Shown {
    pub id: u64,
    pub client: String,
    pub tool: String,
    /// "object.add, material.add and 3 more"
    pub what: String,
    pub params: Value,
    pub since: Instant,
    /// seconds; `None` while it runs
    pub took: Option<f32>,
    pub text: String,
    pub failed: bool,
    /// PNG or JPEG
    pub images: Vec<Vec<u8>>,
    pub textures: Vec<egui::TextureHandle>,
}
struct Finished {
    id: u64,
    result: Result<Answer>,
    /// answered here, after what it remembered has come into the document
    late: Option<(Reply, Arc<genga_core::history::History>)>,
}
/// Only takes pictures and remembers variants, all on a copy of the document.
fn pictures_only(tool: &str, p: &Value) -> bool {
    tool == "genga_run" && p.get("look").is_none() && p["ops"].as_array().is_some_and(|a| {
        !a.is_empty() && a.iter().all(|o| match o["op"].as_str().unwrap_or("") {
            "version.vary" | "version.breed" | "version.compare" | "version.list" => true,
            "scene.check" => o.get("fix").is_none() && o["params"].get("fix").is_none(),
            _ => false,
        })
    })
}

impl Link {
    pub fn listening(&self) -> bool {
        self.server.is_some()
    }
    /// Names of the programs that are connected.
    pub fn clients(&self) -> Vec<String> {
        self.server.as_ref().map(|s| s.clients()).unwrap_or_default()
    }
    /// The call that is running now.
    pub fn busy(&self) -> Option<&Shown> {
        self.calls.iter().rev().find(|c| c.took.is_none())
    }
    fn finish(&mut self, id: u64, r: &Result<Answer>) {
        let Some(c) = self.calls.iter_mut().find(|c| c.id == id) else { return };
        c.took = Some(c.since.elapsed().as_secs_f32());
        match r {
            Ok(a) => (c.text, c.images) = (a.text.clone(), a.images.clone()),
            Err(e) => (c.text, c.failed) = (e.to_string(), true),
        }
        // old pictures go, the text stays
        for c in self.calls.iter_mut().rev().filter(|c| !c.images.is_empty()).skip(PICTURES) {
            c.images.clear();
            c.textures.clear();
        }
    }
}
/// The parameters of `asset.create`, when a call is that.
fn creates(tool: &str, p: &Value) -> Option<Result<Value>> {
    let is = |v: &Value| v["op"].as_str().or(v[0].as_str()).or(v.as_object().and_then(|o| o.keys().next()).map(|k| &**k)).is_some_and(|o| o.trim().replace([' ', '_'], ".") == "asset.create");
    let of = |v: &Value| match v {
        Value::Array(a) => a.get(1).cloned().unwrap_or_default(),
        v if v["params"].is_object() => v["params"].clone(),
        v if v["op"].is_string() => { let mut v = v.clone(); v.as_object_mut().unwrap().shift_remove("op"); v }
        v => v["asset.create"].clone(),
    };
    match (tool, &p["ops"]) {
        ("operator", _) if is(p) => Some(Ok(of(p))),
        ("genga_run", Value::Array(a)) if a.iter().any(is) => Some(if a.len() == 1 { Ok(of(&a[0])) } else {
            Err(Error::invalid("asset.create takes minutes and runs in the background here: send it as the only step, and the other steps when its job is finished"))
        }),
        ("genga_run", v @ Value::Object(_)) if is(v) => Some(Ok(of(v))),
        _ => None,
    }
}
/// "Job 3 started: ..." -> 3
fn started(a: &Answer) -> Option<u64> {
    a.text.strip_prefix("Job ")?.split_once(" started")?.0.parse().ok()
}
/// What a call does, in a few words.
pub(crate) fn describe(tool: &str, p: &Value) -> String {
    let ops: Vec<&str> = p["ops"].as_array().map(|a| a.iter().filter_map(|o| o["op"].as_str()).collect()).unwrap_or_default();
    match tool {
        "genga_run" if !ops.is_empty() => {
            let mut kinds: Vec<&str> = vec![];
            ops.iter().for_each(|o| if !kinds.contains(o) { kinds.push(o) });
            let more = kinds.len().saturating_sub(3);
            format!("{}{}", kinds[..kinds.len().min(3)].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
        }
        "operator" => p["op"].as_str().unwrap_or("operator").into(),
        "genga_help" => ["query", "operator", "topic"].iter().find_map(|k| p.get(k)).map_or("Overview".into(), |v| v.as_str().map_or_else(|| v.to_string(), String::from)),
        "genga_python" => p["code"].as_str().and_then(|c| c.lines().find(|l| !l.trim().is_empty() && !l.starts_with('#'))).unwrap_or("Script").into(),
        "genga_look" => p["view"].as_str().unwrap_or("Camera view").into(),
        "genga_render" | "genga_film" => {
            let file = p["path"].as_str().and_then(|p| std::path::Path::new(p).file_name());
            meta::title(tool.trim_start_matches("genga_")) + &file.map_or(String::new(), |f| format!(" {}", f.to_string_lossy()))
        }
        _ => meta::title(tool.trim_start_matches("genga_")),
    }
}

impl App {
    /// Let agents on this computer work in this window.
    pub fn listen(&mut self) {
        let ctx = self.egui.clone();
        match Server::start(move || ctx.request_repaint()) {
            Ok(s) => (self.agent.server, self.agent.failed) = (Some(s), None),
            Err(e) => self.agent.failed = Some(e.to_string()),
        }
    }
    /// Answer what has arrived, for at most a few milliseconds.
    pub(crate) fn agent_calls(&mut self) {
        let done: Vec<Finished> = std::mem::take(&mut *self.agent.finished.lock().unwrap());
        for f in done {
            self.agent.finish(f.id, &f.result);
            if let Some((reply, h)) = f.late {
                if h.variants.is_some() {
                    Arc::make_mut(&mut self.session.doc.history).variants = h.variants.clone();
                }
                reply(f.result);
            }
        }
        let now = self.agent.clients();
        if now != self.agent.known {
            let new: Vec<String> = now.iter().filter(|c| !self.agent.known.contains(c)).cloned().collect();
            for c in new.into_iter().filter(|c| c != ASSISTANT) {
                self.say(MessageKind::Info, format!("{c} is connected to this window"));
            }
            self.agent.known = now;
        }
        self.agent_jobs();
        // never into the middle of something the user is dragging
        if self.editing() || self.layout.busy() {
            if self.agent.server.is_some() {
                self.egui.request_repaint_after(Duration::from_millis(100));
            }
            return;
        }
        let start = Instant::now();
        while let Some((call, reply)) = self.agent.server.as_mut().and_then(|s| s.next()) {
            self.answer(call, reply);
            if start.elapsed() > Duration::from_millis(12) {
                self.egui.request_repaint();
                break;
            }
        }
    }
    /// Run one tool for an agent.
    pub fn answer(&mut self, call: Call, reply: Reply) {
        let Call { tool, mut params, client } = call;
        let id = self.agent.next;
        self.agent.next += 1;
        let mut shown = params.clone();
        if let Some(o) = shown.as_object_mut() {
            o.retain(|k, _| !k.starts_with('_'));
        }
        self.agent.calls.push_back(Shown { id, client: client.clone(), what: describe(&tool, &shown), tool: tool.clone(), params: shown.clone(), since: Instant::now(), took: None, text: String::new(), failed: false, images: vec![], textures: vec![] });
        if self.agent.calls.len() > KEEP {
            self.agent.calls.pop_front();
        }
        // minutes on the graphics card: a job, and what it made comes into the scene
        if let Some(p) = creates(&tool, &shown) {
            let r = match p {
                Ok(p) => self.make_for(&client, params, p, id).map(|job| Answer::from(format!("Job {job} started: making an asset. It takes minutes; genga_job {{\"id\": {job}}} waits for it. The person at the window watches it grow, and the finished asset comes into the open scene by itself."))),
                Err(e) => Err(e),
            };
            self.note("asset.create", shown, &client, r.as_ref().err().map(|e| e.to_string()));
            if r.is_err() {
                self.agent.finish(id, &r);
            }
            return reply(r);
        }
        // drawing takes a while; stills and films start a job of their own and return at once
        if tool == "genga_look" {
            return self.answer_later(id, tool, params, None, reply);
        }
        if pictures_only(&tool, &params) {
            let (doc, ctx, finished) = (self.session.doc.clone(), self.egui.clone(), self.agent.finished.clone());
            self.worker.start(ctx.clone());
            return self.worker.lend(move |r| {
                let mut s = Session::with(doc);
                if let Some(r) = r.take() {
                    s.give_renderer(r);
                }
                let result = tools::call(Desk { session: &mut s, python: &mut genga_py::Python::new() }, &tool, params);
                *r = s.take_renderer();
                finished.lock().unwrap().push(Finished { id, result, late: Some((reply, s.doc.history.clone())) });
                ctx.request_repaint();
            });
        }
        // the picture after a change is drawn on the render thread
        let look = match params.as_object_mut().and_then(|o| o.shift_remove("look")) {
            None | Some(Value::Null | Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(json!({})),
            Some(v @ Value::Object(_)) => Some(v),
            Some(v) => Some(json!({ "view": v })),
        };
        let (depth, before) = (self.session.undo_depth(), self.session.revision());
        // the window's notes about playing and dragging do not fit any more
        let playing = self.playing.take();
        let mine = client == ASSISTANT;
        if mine {
            self.assistant.before_call(&self.session);
        }
        // steps of the history say who did them, and for what
        let who = std::mem::replace(&mut self.session.who, client.clone());
        let group = self.assistant.request().filter(|_| mine).map(|r| r.chars().take(200).collect()).unwrap_or_default();
        let group = std::mem::replace(&mut self.session.group, group);
        let r = tools::call(Desk { session: &mut self.session, python: &mut self.python }, &tool, params);
        (self.session.who, self.session.group) = (who, group);
        if self.session.revision() == before {
            self.playing = playing;
        } else {
            self.news += 1;
            self.adjust = None;
            let last = self.session.history().0.get(self.session.undo_depth().wrapping_sub(1)).map(|s| s.to_string()).unwrap_or_default();
            if self.session.undo_depth() > depth + 1 || self.session.undo_depth() == depth + 1 && !last.contains(&client) {
                self.session.squash_undo(depth, &format!("{client}: {}", describe(&tool, &shown)));
            }
        }
        if mine {
            self.assistant.after_call(&self.session, self.session.undo_depth().saturating_sub(depth));
        }
        let error = r.as_ref().err().map(|e| e.to_string());
        match shown["ops"].as_array() {
            Some(ops) if tool == "genga_run" => {
                for o in ops {
                    let mut p = o.clone();
                    let op = p.as_object_mut().and_then(|p| p.shift_remove("op")).and_then(|o| o.as_str().map(String::from)).unwrap_or_default();
                    self.note(&op, p, &client, error.clone());
                }
            }
            _ if tool == "operator" => self.note(shown["op"].as_str().unwrap_or_default(), shown["params"].clone(), &client, error),
            _ => self.note(&tool, shown, &client, error),
        }
        match (look, r) {
            (Some(l), Ok(a)) => self.answer_later(id, "genga_look".into(), l, Some(a), reply),
            (_, r) => {
                match r.as_ref().ok().and_then(started) {
                    // the card stays open until the picture or the film is there
                    Some(job) => {
                        let what = self.agent.calls.back().map(|c| format!("{}: {}", c.client, c.what)).unwrap_or_default();
                        self.agent.jobs.push(Running { job, shown: Some(id), what, done: 0.0, now: String::new(), asset: None });
                    }
                    None => self.agent.finish(id, &r),
                }
                reply(r);
            }
        }
    }
    /// How far are the jobs of agents?
    fn agent_jobs(&mut self) {
        self.kit_done();
        if self.agent.jobs.is_empty() {
            return;
        }
        let wait = Duration::from_millis(250);
        self.egui.request_repaint_after(wait);
        if self.agent.polled.is_some_and(|t| t.elapsed() < wait) {
            return;
        }
        self.agent.polled = Some(Instant::now());
        for mut j in std::mem::take(&mut self.agent.jobs) {
            let id = j.job;
            let ask = |a: &mut App, tool: &str| tools::call(Desk { session: &mut a.session, python: &mut a.python }, tool, json!({ "id": id }));
            let state: Result<Value> = ask(self, "job_state").and_then(|a| serde_json::from_str(&a.text).map_err(|e| Error::other(e.to_string())));
            match state {
                Ok(v) if v["finished"] != true => {
                    (j.done, j.now) = (v["done"].as_f64().unwrap_or(0.0) as f32, v["now"].as_str().unwrap_or("").into());
                    if let Some(a) = j.asset.as_mut().filter(|_| j.done > 0.0) {
                        a.from.get_or_insert(j.done);
                    }
                    self.agent.jobs.push(j);
                }
                // it changes the scene: not while the user drags something
                _ if j.asset.is_some() && (self.editing() || self.layout.busy()) => self.agent.jobs.push(j),
                _ => {
                    let r = ask(self, "genga_job");
                    if let Some(id) = j.shown {
                        self.agent.finish(id, &r);
                    }
                    if let Some(a) = j.asset {
                        self.asset_ended(a, r);
                        continue;
                    }
                    match r {
                        Ok(a) if a.text.ends_with("was cancelled.") => self.say(MessageKind::Info, format!("{} was stopped", j.what)),
                        Ok(_) => self.say(MessageKind::Info, format!("{} is finished", j.what)),
                        Err(e) => {
                            // the one job of the window that has no page of its own to say it on
                            if j.shown.is_none() {
                                self.makings.kit_failed = Some(format!("{} did not work: {e}", j.what));
                            }
                            self.say(MessageKind::Error, e.to_string());
                        }
                    }
                }
            }
        }
    }
    /// Stop a background job of an agent.
    pub(crate) fn stop_agent_job(&mut self, job: u64) {
        if let Some(k) = self.makings.kit.as_mut().filter(|k| k.job == job) {
            k.stopping = true;
        }
        let r = tools::call(Desk { session: &mut self.session, python: &mut self.python }, "genga_job", json!({ "id": job, "cancel": true }));
        if let Err(e) = r {
            self.say(MessageKind::Error, e.to_string());
        }
    }
    /// A tool that only looks, on the render thread. `first`: what was answered already.
    fn answer_later(&mut self, id: u64, tool: String, params: Value, first: Option<Answer>, reply: Reply) {
        let (doc, ctx, finished) = (self.session.doc.clone(), self.egui.clone(), self.agent.finished.clone());
        self.worker.start(ctx.clone());
        self.worker.lend(move |r| {
            let mut s = Session::with(doc);
            if let Some(r) = r.take() {
                s.give_renderer(r);
            }
            let mut py = genga_py::Python::new();
            let a = tools::call(Desk { session: &mut s, python: &mut py }, &tool, params);
            *r = s.take_renderer();
            let a = match (first, a) {
                (None, a) => a,
                (Some(mut f), Ok(a)) => {
                    f.text = format!("{}\n{}", f.text, a.text);
                    f.images.extend(a.images);
                    Ok(f)
                }
                // the changes stay
                (Some(mut f), Err(e)) => {
                    f.text = format!("{}\nThe changes are made, but there is no picture: {e}", f.text);
                    Ok(f)
                }
            };
            finished.lock().unwrap().push(Finished { id, result: a.clone(), late: None });
            reply(a);
            ctx.request_repaint();
        });
    }
}

/// How to connect Claude Code and others.
pub fn connect_page(ui: &mut Ui, app: &mut App) {
    let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or("genga".into());
    let quoted = if me.contains(' ') { format!("\"{me}\"") } else { me.clone() };
    ui.spacing_mut().item_spacing.y = 6.0;
    let clients = app.agent.clients();
    let (icon, color, text) = match (&app.agent.failed, app.agent.listening(), clients.is_empty()) {
        (Some(e), ..) => (Icon::Error, theme::ERROR, format!("Agents cannot connect to this window: {e}")),
        (_, false, _) => (Icon::Info, theme::TEXT_DIM, "This window does not listen for agents".into()),
        (_, _, true) => (Icon::Info, theme::TEXT_DIM, "Ready. No agent is connected at the moment".into()),
        _ => (Icon::Check, theme::OK, format!("Connected: {}", clients.join(", "))),
    };
    ui.horizontal(|ui| {
        let (_, r) = ui.allocate_space(vec2(16.0, 18.0));
        icon.paint(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(14.0, 14.0)), color);
        ui.label(egui::RichText::new(text).color(if color == theme::TEXT_DIM { theme::TEXT } else { color }));
    });
    widgets::note(ui, "An agent can model, light, animate and render in this window while you watch and work yourself. Each of its steps can be undone with Ctrl+Z.");
    let step = |ui: &mut Ui, n: &str, t: &str| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(format!("{n}  {t}")).font(theme::bold(theme::TEXT_SIZE)).color(Color32::WHITE));
    };
    step(ui, "1", "Claude Code: run this once in a terminal");
    code(ui, app, "Copy Command", &format!("claude mcp add --scope user genga -- {quoted} mcp"));
    step(ui, "2", "Leave this window open and tell Claude what to make");
    widgets::note(ui, "For example: “In the open Genga window, build a small Japanese street at dusk with lanterns, and show me the camera view.”".replace("Genga", NAME).as_str());
    widgets::section_with(ui, "agent-others", "Claude Desktop, Cursor, Codex and others", None, false, |_, _| {}, |ui| {
        widgets::note(ui, "Codex: run this once in a terminal:");
        code(ui, app, "Copy Command for Codex", &format!("codex mcp add genga -- {quoted} mcp"));
        widgets::note(ui, "Others: add this to the MCP settings of the program:");
        code(ui, app, "Copy Settings", &serde_json::to_string_pretty(&json!({ "mcpServers": { "genga": { "command": me, "args": ["mcp"] } } })).unwrap());
        if let Ok(d) = std::env::var("WSL_DISTRO_NAME") {
            widgets::note(ui, "For a program on Windows:");
            code(ui, app, "Copy Settings for Windows", &serde_json::to_string_pretty(&json!({ "mcpServers": { "genga": { "command": "wsl.exe", "args": ["-d", d, "--", me, "mcp"] } } })).unwrap());
        }
    });
}
/// Text to copy, with a button.
fn code(ui: &mut Ui, app: &mut App, name: &str, text: &str) {
    egui::Frame::new().fill(theme::FIELD).corner_radius(5.0).inner_margin(egui::Margin::symmetric(9, 7)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let w = ui.available_width() - 28.0;
            ui.allocate_ui(vec2(w, 0.0), |ui| {
                ui.set_min_width(w);
                ui.add(egui::Label::new(egui::RichText::new(text).font(theme::mono()).color(theme::TEXT)).wrap().selectable(true));
            });
            if widgets::icon_button(ui, Icon::Copy, name).clicked() {
                ui.ctx().copy_text(text.into());
                app.say(MessageKind::Info, "Copied");
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_answered_and_listed() {
        let mut a = App::new(Session::new());
        let (tx, rx) = std::sync::mpsc::channel();
        // whatever the tools can do in this build: the call is answered, listed and noted
        a.answer(Call { tool: "genga_run".into(), params: json!({ "ops": [{ "op": "object.add", "type": "cube" }, { "op": "object.add", "type": "cone" }, { "op": "light.rig" }], "_client": "Claude" }), client: "Claude".into() }, Box::new(move |r| tx.send(r.is_ok()).unwrap()));
        assert!(rx.try_recv().is_ok());
        let c = a.agent.calls.back().unwrap();
        assert_eq!((&*c.what, c.took.is_some()), ("object.add, light.rig", true));
        assert!(c.params.get("_client").is_none());
        assert_eq!(a.log.iter().filter(|e| e.who == "Claude").count(), 3);
        assert_eq!(describe("genga_help", &json!({ "query": "round edges" })), "round edges");
        assert_eq!(describe("genga_run", &json!({ "ops": [{ "op": "a" }, { "op": "b" }, { "op": "c" }, { "op": "d" }] })), "a, b, c and 1 more");
    }
}
