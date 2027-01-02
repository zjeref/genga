//! Assets that are being made: `asset.create` on a thread of its own, with a copy of the document. The person
//! at the window and agents start them, the asset page shows them, and what is finished comes into the scene.

use crate::{agent::Running, app::MessageKind, *};
use genga_core::Doc;
use genga_agent::{jobs, tools::{self, Answer, Desk}};
use genga_ops::{Session, domains::recipe::Recipe};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::mpsc::{Receiver, TryRecvError, channel}, time::Instant};

/// One that is being made, or a download for it.
pub struct Making {
    /// empty for a download
    pub folder: PathBuf,
    /// "You", or the agent
    pub who: String,
    location: Value,
    /// the picture it is made from
    pub picture: Option<PathBuf>,
    pub since: Instant,
    /// how far it was when the first news came: what is kept from before takes no time
    pub from: Option<f32>,
}
/// How it ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// what it is called in the scene
    Made(String),
    Stopped,
    Failed(String),
}
#[derive(Default)]
pub struct Makings {
    pub ended: HashMap<PathBuf, Ended>,
    /// the one that was started last, for the page to show
    pub latest: Option<PathBuf>,
    /// counts the starts and the ends
    pub news: u64,
    pub(crate) kit: Option<Kit>,
    /// why the last one was not finished
    pub(crate) kit_failed: Option<String>,
    /// the room of a kit that has just come into the scene, for the page to show
    pub(crate) room: Option<String>,
}
/// A building kit that is being made: all its pieces and one room, on a copy of the scene.
pub(crate) struct Kit {
    pub recipe: Recipe,
    pub texture: u32,
    pub job: u64,
    /// the scene it was made for
    revision: u64,
    /// somebody pressed Stop: it ends as soon as the step it is in lets it
    pub stopping: bool,
    /// the room, and the scene with it
    done: Receiver<(String, Doc)>,
}
/// Has it pieces that fit together?
pub(crate) fn pieces(r: &Recipe) -> Option<&[Value]> {
    r.inputs.get("piece").map(|i| &i.options[..]).filter(|o| o.len() > 1)
}

/// "A small goblin warrior" -> "small goblin warrior"
fn name_of(p: &Value) -> String {
    let words = |w: &str| w.split_whitespace().filter(|w| !["a", "an", "the"].contains(&&*w.to_lowercase())).take(3).collect::<Vec<_>>().join(" ");
    let stem = p["picture"].as_str().and_then(|f| Path::new(f).file_stem()).map(|f| f.to_string_lossy().replace(['_', '-'], " "));
    let n = p["name"].as_str().map(String::from).or_else(|| p["words"].as_str().map(words).filter(|w| !w.is_empty())).or(stem).unwrap_or_default();
    n.trim().trim_matches([',', '.']).to_string()
}
fn plain(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    if s.is_empty() { "asset".into() } else { s }
}

impl App {
    /// The job that works on this asset now.
    pub fn making(&self, folder: &Path) -> Option<&Running> {
        self.agent.jobs.iter().find(|j| j.asset.as_ref().is_some_and(|a| a.folder == folder))
    }
    /// The one that has the graphics card.
    pub fn any_making(&self) -> Option<&Running> {
        self.agent.jobs.iter().find(|j| j.asset.is_some())
    }
    /// Start `asset.create`, or go on with an asset. Without `path` it gets a new folder on the shelf.
    pub fn make_asset(&mut self, params: Value) -> Option<PathBuf> {
        self.note("asset.create", params.clone(), "You", None);
        match self.start_asset(params, "You", None, |s, p| Ok(Answer::from(s.call("asset.create", p)?.result.to_string()))) {
            Ok((_, folder)) => Some(folder),
            Err(e) => {
                self.say(MessageKind::Error, e.to_string());
                None
            }
        }
    }
    /// The same for an agent, whose call is `genga_run` with this one step. Gives the number of the job.
    pub(crate) fn make_for(&mut self, client: &str, call: Value, params: Value, shown: u64) -> Result<u64> {
        let who = client.to_string();
        let work = move |s: &mut Session, p: Value| {
            let mut call = call;
            (call["ops"], call["_client"]) = (json!([{ "op": "asset.create", "params": p }]), json!(who));
            tools::call(Desk { session: s, python: &mut genga_py::Python::new() }, "genga_run", call)
        };
        self.start_asset(params, client, Some(shown), work).map(|x| x.0)
    }
    fn start_asset(&mut self, mut params: Value, who: &str, shown: Option<u64>, work: impl FnOnce(&mut Session, Value) -> Result<Answer> + Send + 'static) -> Result<(u64, PathBuf)> {
        if let Some(j) = self.any_making() {
            return Err(Error::other(format!("one at a time: {} (job {}) has the graphics card. Wait for it or stop it first", j.what, j.job)));
        }
        let folder = match params["path"].as_str() {
            Some(p) => self.session.doc.resolve_path(p),
            None => {
                let (all, n) = (self.prefs.assets_folder(), plain(&name_of(&params)));
                (1..).map(|k| all.join(if k == 1 { n.clone() } else { format!("{n}_{k}") })).find(|p| !p.exists()).unwrap()
            }
        };
        let name = folder.file_name().map(|n| n.to_string_lossy().replace('_', " ")).unwrap_or_default();
        params["path"] = json!(folder);
        let location = params["location"].clone();
        let picture = params["picture"].as_str().map(|p| self.session.doc.resolve_path(p));
        let job = jobs::start(&mut self.session, format!("making {name}"), move |s| work(s, params))?;
        self.follow(job, shown, format!("Making {name}"), Making { folder: folder.clone(), who: who.into(), location, picture, since: Instant::now(), from: None });
        self.makings.ended.remove(&folder);
        self.makings.latest = Some(folder.clone());
        Ok((job, folder))
    }
    /// All pieces of a building kit, and a room that shows them: kit.make and kit.build in the background.
    pub(crate) fn make_kit(&mut self, r: Recipe, texture: u32) {
        // every kit has roofs, but a dungeon is shown as a room one can look into
        let roof = pieces(&r).is_some_and(|p| p.iter().any(|p| p == "roof")) && r.tags.iter().any(|t| t == "house");
        let word = r.recipe.split(' ').next().unwrap_or("Kit");
        let (room, plan) = if roof { (format!("{word} House"), ["##W###", "#....#", "#....W", "##D###"]) } else { (format!("{word} Room"), ["######", "#....#", "#.P..D", "##W###"]) };
        // by its name: another kit may be in the scene
        let kit = word.to_lowercase();
        let mut steps = vec![("kit.make", json!({ "recipe": r.recipe, "name": kit, "texture": texture })), ("kit.build", json!({ "kit": kit, "plan": plan, "roof": roof, "name": room, "location": [8, 8, 0] }))];
        for (op, p) in &steps {
            self.note(op, p.clone(), "You", None);
        }
        if self.untouched() {
            steps.insert(0, ("object.delete", json!({ "objects": "Cube" })));
        }
        // the same kit from before, with its rooms: the new one takes its place
        let old: Vec<&String> = self.session.doc.objects.iter().filter(|(_, o)| o.props.get("kit_piece").is_some_and(|p| p[0] == *kit) || o.props.get("kit_room").is_some_and(|r| r["kit"] == *kit)).map(|o| o.0).collect();
        if !old.is_empty() {
            steps.insert(0, ("object.delete", json!({ "objects": old, "children": true })));
        }
        let what = format!("Making the {}", r.recipe);
        let (tx, done) = channel();
        let started = jobs::start(&mut self.session, &*what, move |s| {
            let mut last = Value::Null;
            for (op, p) in steps {
                last = s.call(op, p)?.result;
            }
            let room = last["object"].as_str().unwrap_or(&room).to_string();
            let _ = tx.send((room, std::mem::take(&mut s.doc)));
            Ok(Answer::from(last.to_string()))
        });
        match started {
            Ok(job) => {
                self.agent.jobs.push(Running { job, shown: None, what, done: 0.0, now: String::new(), asset: None });
                self.makings.kit = Some(Kit { recipe: r, texture, job, revision: self.session.revision(), stopping: false, done });
                self.makings.kit_failed = None;
            }
            Err(e) => self.say(MessageKind::Error, e.to_string()),
        }
    }
    /// A finished kit comes into the scene, whatever page is open.
    pub(crate) fn kit_done(&mut self) {
        let Some(k) = &self.makings.kit else { return };
        if self.editing() || self.layout.busy() {
            return;
        }
        match k.done.try_recv() {
            Err(TryRecvError::Empty) => self.egui.request_repaint_after(std::time::Duration::from_millis(250)),
            // it was stopped or failed, which the job says itself
            Err(TryRecvError::Disconnected) => self.makings.kit = None,
            Ok((room, d)) => {
                let k = self.makings.kit.take().unwrap();
                self.finish_edit();
                if self.session.revision() == k.revision {
                    self.session.restore(d, "kit.make");
                    self.news += 1;
                    self.makings.room = Some(room);
                } else {
                    self.say(MessageKind::Info, format!("The scene was changed meanwhile: making the {} once more", k.recipe.recipe));
                    self.make_kit(k.recipe, k.texture);
                }
            }
        }
    }
    /// Something else that takes long and is no asset: the download of the generators.
    pub fn download(&mut self, what: &str, params: Value) {
        self.note("gen.setup", params.clone(), "You", None);
        match jobs::start(&mut self.session, what, move |s| Ok(Answer::from(s.call("gen.setup", params)?.result.to_string()))) {
            Ok(job) => self.follow(job, None, what.into(), Making { folder: PathBuf::new(), who: "You".into(), location: Value::Null, picture: None, since: Instant::now(), from: None }),
            Err(e) => self.say(MessageKind::Error, e.to_string()),
        }
    }
    fn follow(&mut self, job: u64, shown: Option<u64>, what: String, asset: Making) {
        self.agent.jobs.push(Running { job, shown, what, done: 0.0, now: String::new(), asset: Some(asset) });
        self.makings.news += 1;
        self.egui.request_repaint();
    }
    /// It is over: into the scene with it.
    pub(crate) fn asset_ended(&mut self, m: Making, r: Result<Answer>) {
        self.makings.news += 1;
        let stopped = r.as_ref().is_ok_and(|a| a.text.ends_with("was cancelled."));
        if m.folder.as_os_str().is_empty() {
            match r {
                Ok(_) if stopped => self.say(MessageKind::Info, "The download was stopped. It goes on from there next time"),
                Ok(_) => self.say(MessageKind::Info, "Everything is here: you can make assets now"),
                Err(e) => self.say(MessageKind::Error, e.to_string()),
            }
            return;
        }
        let end = match r {
            Ok(_) if stopped => Ended::Stopped,
            // stopped after a step on purpose
            Ok(_) if !m.folder.join("report.json").is_file() || !m.folder.join("steps/clean.genga").is_file() => Ended::Stopped,
            Ok(_) => {
                let mut p = json!({ "path": m.folder });
                if !m.location.is_null() {
                    p["location"] = m.location;
                }
                match self.open_asset(p, &m.who) {
                    Ok(n) => Ended::Made(n),
                    Err(e) => Ended::Failed(e.to_string()),
                }
            }
            Err(e) => Ended::Failed(cause(&e.to_string())),
        };
        if self.layout.workspace() != "Assets" {
            let name = m.folder.file_name().map(|n| n.to_string_lossy().replace('_', " ")).unwrap_or_default();
            match &end {
                Ended::Made(_) => self.say(MessageKind::Info, format!("{name} is finished: it is in the scene and on the page Assets")),
                Ended::Failed(e) => self.say(MessageKind::Error, format!("{name}: {e}")),
                Ended::Stopped => {}
            }
        }
        self.makings.ended.insert(m.folder, end);
    }
    /// Bring an asset from its folder into the scene, as one step to undo.
    pub fn open_asset(&mut self, params: Value, who: &str) -> Result<String> {
        self.bring("asset.open", params, who).map(|r| r["object"].as_str().unwrap_or_default().to_string())
    }
    /// Nobody has begun to work: the scene is the one every new window has.
    pub fn untouched(&self) -> bool {
        let names: Vec<&str> = self.session.doc.objects.keys().map(|n| &**n).collect();
        self.session.undo_depth() == 0 && !self.session.is_dirty() && self.session.doc.path.is_none() && names == ["Cube", "Light", "Camera"]
    }
    /// An operator that puts something finished into the scene. When nobody has begun to work here yet, the cube
    /// of the empty scene is only in the way and goes.
    pub fn bring(&mut self, op: &str, params: Value, who: &str) -> Result<Value> {
        self.finish_edit();
        let empty = self.untouched();
        let before = self.session.who.clone();
        if who != "You" {
            self.session.who = who.into();
        }
        let label = if who == "You" { op.to_string() } else { format!("{who}: {op}") };
        let p = params.clone();
        let r = self.session.step(&label, |s| -> Result<Value> {
            if empty {
                s.call("object.delete", json!({ "objects": "Cube" }))?;
            }
            Ok(s.call(op, p)?.result)
        });
        self.session.who = before;
        self.note(op, params, who, r.as_ref().err().map(|e| e.to_string()));
        self.adjust = None;
        self.news += 1;
        r
    }
}
/// The part of an error that a person needs: without the number of the job and the way to call again.
pub(crate) fn cause(e: &str) -> String {
    let e = e.split_once("failed: ").map_or(e, |x| x.1);
    let e = e.split(". What was finished before is kept in").next().unwrap_or(e);
    let e = ["picture", "views", "model", "clean", "join", "detail", "rig", "moves", "export"].iter().find_map(|s| e.strip_prefix(&format!("{s}: "))).unwrap_or(e);
    if e.starts_with("it was interrupted") {
        return "It was interrupted: the program was closed. What is finished is kept, and it goes on from there.".into();
    }
    let mut c = e.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_causes() {
        assert_eq!(name_of(&json!({ "words": "A small goblin warrior with a hammer" })), "small goblin warrior");
        assert_eq!(name_of(&json!({ "picture": "/x/red_fox.png" })), "red fox");
        assert_eq!(plain("Red fox!"), "red_fox_");
        assert_eq!(cause("job 3 (making goblin) failed: model: the card has no memory left. What was finished before is kept in /x; the same call goes on from here"), "The card has no memory left");
    }
}
