//! A picture or a few words in, a finished game asset out. [`create`] goes from step to step and keeps what
//! each made in the folder, so that it goes on after a stop and repeats only what changed.

use super::r#gen::{self as made, Style};
use crate::{
    pictures::{Shot, sheet, shot, store},
    *,
};
use image::RgbaImage;
use genga_core::{glam::vec3, *};
use genga_gen::{engine::{self, After, View}, picture::{Key, on}};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

mod bodies;
mod check;
mod held;
mod kinds;
mod parts;
mod repair;
mod shelf;
#[cfg(test)]
mod tests;
use kinds::Kind;
pub(crate) use {check::inside_shows, shelf::keep};
pub use {kinds::{guess, usual_height}, shelf::{moves_in, parts_with, playing}};

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.create", create);
    r.op("asset.check", check::check);
    r.op("asset.repair", repair::repair);
    r.op("asset.list", shelf::list).read_only();
    r.op("asset.open", shelf::open);
}

/// The program that gets the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Godot,
    Unity,
    Unreal,
    Web,
}

/// What asset.create does, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Step {
    /// the picture, given or painted from the words, and the subject cut out of it
    Picture,
    /// the subject in a neutral pose from the front, the side and the back; a held weapon on its own
    Views,
    /// the raw model
    Model,
    /// one clean, light mesh with its textures, in the right size
    Clean,
    /// the head that was made alone goes onto the body (asset.join, asset.face)
    Join,
    /// leather grain, stitches, scratches, when they are asked for (asset.detail)
    Detail,
    /// skeleton and weights (asset.rig)
    Rig,
    /// movements (asset.move)
    Moves,
    /// the files for the engine (asset.export)
    Export,
}
impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Picture => "picture",
            Step::Views => "views",
            Step::Model => "model",
            Step::Clean => "clean",
            Step::Join => "join",
            Step::Detail => "detail",
            Step::Rig => "rig",
            Step::Moves => "moves",
            Step::Export => "export",
        }
    }
    fn says(self) -> &'static str {
        match self {
            Step::Picture => "Preparing the picture",
            Step::Views => "Drawing it in a neutral pose",
            Step::Model => "Making the model",
            Step::Clean => "Cleaning the model",
            Step::Join => "Putting the head on",
            Step::Detail => "Drawing fine surfaces",
            Step::Rig => "Building the skeleton",
            Step::Moves => "Making the movements",
            Step::Export => "Writing the files",
        }
    }
    /// about how many seconds it takes, for the progress
    fn weight(self) -> f32 {
        match self {
            Step::Picture => 20.0,
            Step::Views => 90.0,
            Step::Model => 150.0,
            Step::Clean => 40.0,
            Step::Detail => 240.0,
            _ => 15.0,
        }
    }
}
const STEPS: [Step; 9] = [Step::Picture, Step::Views, Step::Model, Step::Clean, Step::Join, Step::Detail, Step::Rig, Step::Moves, Step::Export];

/// Create a finished game asset from a picture or a few words: a clean light model with its textures, a skeleton
/// and movements, in files that a game engine opens.
///
/// `{"picture": "goblin.png", "moves": ["idle", "walk", "attack"], "path": "out/goblin"}`. A figure may stand in
/// any pose and hold something: it is drawn anew in a neutral pose with empty hands first, from the front, the
/// side and the back, and what it held becomes an object of its own. 4 to 8 minutes. Every step keeps its files
/// in the folder "steps": the same call goes on where it stopped, a picture there may be corrected by hand (what
/// hangs on it is made again), and `redo` tries one step once more. `{"path": "out/goblin", "redo": ["model"]}` is
/// enough then: without a picture it repeats the call that was made for this folder, and new `words` describe the
/// picture that is there. For another thing give another folder.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// picture of one thing, all of it visible, on any background
    picture: Option<String>,
    /// what it is: "a small goblin warrior with an iron helmet, cartoon style". Alone, a picture is painted from
    /// it; with a picture it says what that shows, which is needed when the name of the file does not
    words: Option<String>,
    /// folder for everything; default: a new one named after the asset in the temporary folder
    path: Option<String>,
    /// default: the name of the picture
    name: Option<String>,
    /// what it is, which decides skeleton, movements and pivot. Default: by its name or the words
    kind: Option<Kind>,
    /// metres from the ground to the top. Default: what is usual for such a thing
    height: Option<f32>,
    /// movements by name, in the order you want them; default: what is usual for the kind. [] for none
    moves: Option<Vec<String>>,
    /// triangles of the cleaned model at most (default 12000). A skeleton adds up to a tenth where stiff parts are cut
    /// loose, and what it holds comes on top
    faces: Option<usize>,
    /// pixels per side of the textures (default 2048)
    texture: Option<u32>,
    /// draft (default, 2 minutes), good or best (10 to 20 minutes) for the shape
    #[serde(default)]
    quality: made::QualityP,
    #[serde(default)]
    style: Style,
    /// which way it looks and what the files hold
    #[serde(default)]
    engine: Engine,
    /// what the figure holds, to make it an object of its own: "hammer". Default: found out. false: nothing, it stays part of the figure
    held: Option<Held>,
    /// the head of a figure on two legs is made in a run of its own, for a face that is sharp, blinks and speaks (default true from 5000 faces on; it takes three minutes more). Where that head is worse than the one of the whole figure, that one stays and the answer says why. false: always the one of the whole figure
    head: Option<bool>,
    /// fine surface detail at the end: grain of leather, stitched seams, scratches, dents, pores (asset.detail). true, false
    /// or how much, 0 to 1. Four to six minutes more, textures of 4096. Also for a finished folder:
    /// {"path": "out/goblin", "detail": true}. Default false; toon figures get none
    detail: Option<Fine>,
    /// people: "network" (default) = the joints come from neural networks trained on pictures with non-commercial terms, check
    /// before you sell; "shape" = from the shape alone
    joints: Option<super::rigging::LookWith>,
    /// make these steps once more, each with another seed: ["views"], ["model"]
    #[serde(default)]
    redo: Vec<Step>,
    /// stop after this step, to look at what there is
    until: Option<Step>,
    /// another number gives another asset
    seed: Option<u64>,
    /// where it stands in the open document
    location: Option<Xyz>,
}
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Fine {
    Any(bool),
    Much(f32),
}
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Held {
    Any(bool),
    What(String),
}

// ---------------------------------------------------------------- the folder

/// What a step made, and from what.
#[derive(Clone, Serialize, Deserialize)]
struct Done {
    /// of everything it depends on
    key: String,
    files: Vec<String>,
    seconds: f32,
    /// when it was finished, seconds since 1970; 0 = not noted
    #[serde(default)]
    at: u64,
    #[serde(default)]
    tries: u64,
    result: Value,
    #[serde(default)]
    notes: Vec<String>,
}
struct Folder {
    dir: PathBuf,
    done: BTreeMap<Step, Done>,
    redo: Vec<Step>,
    told: Vec<Value>,
    /// steps that nobody asked for, which take no time
    without: Vec<Step>,
}
impl Folder {
    fn open(dir: PathBuf, redo: Vec<Step>) -> Result<Folder> {
        let steps = dir.join("steps");
        std::fs::create_dir_all(&steps).map_err(|e| Error::io(&steps, e))?;
        // Godot shall not import what is only kept for later changes
        _ = std::fs::write(steps.join(".gdignore"), "");
        let done = std::fs::read_to_string(steps.join("steps.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Ok(Folder { dir, done, redo, told: vec![], without: vec![] })
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join("steps").join(name)
    }
    /// Was the figure made with a head of its own? It stays as it is until its views are made again.
    fn own_head(&self) -> Option<bool> {
        self.done.get(&Step::Views).filter(|_| self.redo.iter().all(|x| *x > Step::Views)).map(|d| d.result["head"] == json!(true))
    }
    /// Do a step, or take what it made before when nothing changed that it depends on: the settings `of` and
    /// the content of the files `from`. `run` gets a number that is another one for every new try, and gives the
    /// names of its files and what is worth knowing.
    fn step(&mut self, s: &mut Session, step: Step, of: Value, from: &[&str], run: impl FnOnce(&mut Session, &Folder, u64) -> Result<(Vec<String>, Value)>) -> Result<Value> {
        let steps = || STEPS.iter().filter(|x| !self.without.contains(x));
        let whole: f32 = steps().map(|x| x.weight()).sum();
        let before: f32 = steps().filter(|x| **x < step).map(|x| x.weight()).sum();
        let mut h = std::hash::DefaultHasher::new();
        of.to_string().hash(&mut h);
        for f in from {
            let p = self.file(f);
            std::fs::read(&p).map_err(|e| Error::io(&p, e))?.hash(&mut h);
        }
        let key = format!("{:016x}", h.finish());
        let again = self.redo.contains(&step);
        let old = self.done.get(&step).cloned();
        if let Some(d) = old.as_ref().filter(|d| !again && d.key == key && d.files.iter().all(|f| self.file(f).is_file())) {
            d.notes.iter().for_each(|n| s.note(n.clone()));
            self.told.push(json!({ "step": step.name(), "kept": true, "seconds": 0 }));
            return Ok(d.result.clone());
        }
        let tries = old.filter(|_| again).map_or(0, |d| d.tries + 1);
        let start = std::time::Instant::now();
        shelf::begin(self, step);
        s.progress(before / whole, step.says()).inspect_err(|_| shelf::end(self))?;
        let (r, notes) = noted(s, |s| within(s, before / whole, (before + step.weight()) / whole, |s| run(s, self, tries)));
        let (files, result) = r.inspect_err(|e| shelf::fail(self, step, &e.to_string())).map_err(|e| Error::other(format!("{}: {e}. What was finished before is kept in {}; the same call goes on from here", step.name(), self.dir.display())))?;
        let seconds = start.elapsed().as_secs_f32();
        self.told.push(json!({ "step": step.name(), "seconds": seconds.round(), "files": files }));
        self.done.insert(step, Done { key, files, seconds, at: shelf::clock(), tries, result: result.clone(), notes });
        let at = self.file("steps.json");
        let text = serde_json::to_string_pretty(&self.done).map_err(|e| Error::other(e.to_string()))?;
        std::fs::write(&at, text).map_err(|e| Error::io(&at, e))?;
        shelf::show(s, self, step);
        shelf::end(self);
        Ok(result)
    }
}
/// The notes that `f` leaves, which stay with the session as well.
fn noted<T>(s: &mut Session, f: impl FnOnce(&mut Session) -> Result<T>) -> (Result<T>, Vec<String>) {
    let before = s.take_notes();
    let r = f(s);
    let new = s.take_notes();
    before.into_iter().chain(new.iter().cloned()).for_each(|n| s.note(n));
    (r, new)
}
/// What is done inside tells its progress as the part `from` to `to` of the whole.
fn within<T>(s: &mut Session, from: f32, to: f32, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let Some(tell) = s.on_progress.take() else { return f(s) };
    let tell = Arc::new(Mutex::new(tell));
    let inner = tell.clone();
    s.on_progress = Some(Box::new(move |k, what| (inner.lock().unwrap())(from + (to - from) * k, what)));
    let r = f(s);
    s.on_progress = None;
    s.on_progress = Arc::into_inner(tell).map(|m| m.into_inner().unwrap());
    r
}
fn write(i: &RgbaImage, to: &Path) -> Result<()> {
    i.save_with_format(to, image::ImageFormat::Png).map_err(|e| Error::other(format!("{}: {e}", to.display())))
}
/// On white, as the painter likes it.
fn on_white(i: &RgbaImage) -> RgbaImage {
    genga_gen::picture::on(i, [255; 3])
}
/// Views after pictures, in the order of the list.
fn draw(s: &mut Session, list: &[View]) -> Result<Vec<RgbaImage>> {
    made::free_card(s);
    let (files, _) = engine::views(list, &std::env::temp_dir().join("genga"), &mut |f, w| s.progress(f, w).is_ok())?;
    let all = files.iter().map(|f| genga_gen::picture::read(f)).collect();
    files.iter().for_each(|f| _ = std::fs::remove_file(f));
    all
}

// ---------------------------------------------------------------- from step to step

/// For every view: one figure, on a colour that is taken away again without another program.
fn same(key: &Key) -> String {
    format!("full body, same clothes, same colours, same style, {}", plain(key))
}
fn plain(key: &Key) -> String {
    format!("plain flat pure {0} background, the same {0} everywhere, soft even light, no shadow", key.name)
}

fn create(s: &mut Session, p: Create) -> Result<Value> {
    let start = std::time::Instant::now();
    let p = shelf::go_on(s, p)?;
    let words = p.words.as_deref().map(str::trim).filter(|w| !w.is_empty());
    if p.picture.is_none() && words.is_none() {
        return Err(Error::invalid("give either \"picture\": a file that shows one thing, or \"words\": what it is, for example \"a small goblin warrior with an iron helmet, cartoon style\""));
    }
    let faces = p.faces.unwrap_or(12_000);
    let fine = match p.detail { Some(Fine::Any(true)) => 0.7, Some(Fine::Much(a)) => a, _ => 0.0 };
    if !(0.0..=1.0).contains(&fine) {
        return Err(Error::invalid(format!("\"detail\" is {fine}; use true, false or 0 to 1, 0.7 is usual")));
    }
    let fine = if p.style == Style::Toon { 0.0 } else { fine };
    if !(200..=300_000).contains(&faces) {
        return Err(Error::invalid(format!("\"faces\" is {faces}; use 200 to 300000 triangles, for example 12000")));
    }
    if p.height.is_some_and(|h| !(h > 0.0 && h.is_finite())) {
        return Err(Error::invalid("\"height\" is in metres and must be more than 0"));
    }
    // the folder, or else the picture, is named after what it is
    let stem = p.path.as_deref().or(p.picture.as_deref()).and_then(|f| Path::new(f).file_stem()).map(|f| f.to_string_lossy().replace(['_', '-'], " "));
    let name = p.name.clone().or(stem).or_else(|| words.map(|w| w.split_whitespace().filter(|w| !["a", "an", "the"].contains(&&*w.to_lowercase())).take(3).collect::<Vec<_>>().join(" "))).map(|n| n.trim().trim_matches([',', '.']).to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "asset".into());
    let plain: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let dir = match &p.path {
        Some(d) => s.doc.resolve_path(d),
        None => std::env::temp_dir().join("genga/assets").join(&plain),
    };
    let said = format!("{} {name} {}", words.unwrap_or(""), p.picture.as_deref().unwrap_or(""));
    let (known, hat) = (kinds::known(&said), kinds::has_hat(&said));
    let Some(kind) = p.kind.or(known.map(|k| k.kind)) else {
        return Err(Error::invalid(format!("what is it? \"{name}\" does not say it. Add \"words\": \"a goblin with a hammer\", or \"kind\": \"human\" (two legs and two arms, also goblins and robots), \"beast\" (four legs), \"bird\", \"vehicle\", \"openable\" (chest, door), \"machine\", \"plant\", \"other\" (snake, fish) or \"object\"")));
    };
    let mut f = Folder::open(dir, p.redo.clone())?;
    f.without.extend((fine == 0.0).then_some(Step::Detail));
    shelf::remember(s, &f, &p, &name, kind);
    let seed = p.seed.unwrap_or(7);
    let last = p.until.unwrap_or(Step::Export);

    // the picture and what stands out from it
    let given = match &p.picture {
        Some(at) => { let i = made::load(s, at)?; let mut h = std::hash::DefaultHasher::new(); i.as_raw().hash(&mut h); Some((i, h.finish())) }
        None => None,
    };
    f.step(s, Step::Picture, json!([given.as_ref().map(|g| g.1), words, seed]), &[], |s, f, again| {
        let i = match given {
            Some((i, _)) => i,
            None => {
                let r = s.sub("gen.image", json!({ "prompt": words, "seed": seed + again, "path": f.file("painted.png") }))?;
                genga_gen::picture::read(Path::new(r["picture"].as_str().unwrap_or_default()))?
            }
        };
        write(&i, &f.file("picture.png"))?;
        let cut = made::cut(s, i, 0.5, 1.0)?;
        let ready = genga_gen::picture::prepare(&cut, None)?;
        ready.warnings.iter().for_each(|w| s.note(w.clone()));
        write(&ready.picture, &f.file("subject.png"))?;
        write(&on_white(&ready.picture), &f.file("white.png"))?;
        Ok((["picture.png", "subject.png", "white.png"].map(String::from).to_vec(), json!({})))
    })?;
    let mut r = json!({ "name": name, "kind": kind, "path": f.dir });
    // the first one is what the model is made from
    let mut views: Vec<(&'static str, &'static str)> = kind.looks().iter().map(|l| (l.file, l.side)).collect();
    if views.is_empty() {
        views.push(("subject.png", ""));
    } else {
        views.swap(0, kind.main());
    }
    let mut weapon: Option<Value> = None;
    let mut alone = false;
    // what puts the head on has to be there
    let head = match p.head {
        Some(true) if kind != Kind::Human => return Err(Error::invalid(format!("\"head\": true is for figures on two legs, and this is {}; leave it out", kind.words()))),
        Some(true) if registry().get("asset.join").is_err() => return Err(Error::invalid("\"head\": true needs asset.join, which this version of Genga does not have yet; leave it out")),
        Some(h) => h,
        // eyes and mouth need faces
        None => kind == Kind::Human && registry().get("asset.join").is_ok() && f.own_head().unwrap_or(faces >= 5000),
    };
    let mut left_out: Vec<String> = vec![];
    let stiff = !parts::of(kind).is_empty();
    if last >= Step::Views && (stiff || !kind.looks().is_empty()) {
        let v = f.step(s, Step::Views, json!([kind, seed, p.held, head]), &["white.png", "subject.png"], |s, f, again| neutral(s, f, kind, p.held.as_ref(), head, seed + again))?;
        alone = v["head"] == json!(true);
        weapon = Some(v["held"].clone()).filter(|v| v.is_object());
        left_out = v["left_out"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
        views.retain(|w| left_out.iter().all(|x| x != w.0));
    }
    let mut from: Vec<&str> = views.iter().map(|v| v.0).collect();
    // a view that somebody put there by hand may still have its background
    if last >= Step::Model {
        for file in &from {
            let i = genga_gen::picture::read(&f.file(file))?;
            if !genga_gen::picture::has_cutout(&i) {
                s.progress(0.4, "Cutting out a picture that was put into the steps")?;
                let cut = made::cut(s, i, 0.4, 0.45)?;
                write(&cut, &f.file(file))?;
            }
        }
    }
    if last >= Step::Model {
        // front and back have one outline, left and right as well: two directions say everything
        let profile = views.iter().skip(1).find(|v| v.1 == "left").map(|v| v.0);
        let facing = views[0].1 == "front";
        let mut made = vec![(from[0], RAW, profile)];
        let beside = weapon.as_ref().filter(|w| w["side"] == json!(true)).map(|_| "held_side.png");
        made.extend(weapon.is_some().then_some(("held.png", HELD, beside)));
        made.extend(alone.then_some(("head.png", HEAD, None)));
        // the side of a body only judges: a better one is no reason for another model
        let pictures: Vec<&str> = made.iter().flat_map(|m| [Some(m.0), m.2.filter(|_| m.1 == HELD)]).flatten().collect();
        let v = f.step(s, Step::Model, json!([p.quality, seed]), &pictures, |s, f, again| {
            let (mut files, mut memory) = (vec![], 0);
            let (mut tries, mut failed) = (vec![], None);
            // each model takes minutes, so a finished one is kept when the next one is stopped
            let list = f.file("models.json");
            let mut kept: BTreeMap<String, Value> = std::fs::read_to_string(&list).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            for (k, (picture, to, side)) in made.iter().copied().enumerate() {
                let i = genga_gen::picture::read(&f.file(picture))?;
                let mut h = std::hash::DefaultHasher::new();
                (i.as_raw(), seed + again, json!(p.quality).to_string()).hash(&mut h);
                let key = format!("{:016x}", h.finish());
                if let Some(m) = kept.get(to).filter(|m| m["key"] == json!(key) && f.file(to).is_file()) {
                    tries.extend(m["tries"].as_array().into_iter().flatten().cloned());
                    files.extend(m["files"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)));
                    continue;
                }
                let (from_try, from_file) = (tries.len(), files.len());
                let side = side.map(|x| genga_gen::picture::read(&f.file(x))).transpose()?;
                let part = |k: usize| k as f32 / made.len() as f32;
                let shown = genga_gen::picture::things(&i);
                // a model in pieces, or one of another form than the pictures show, is not worth cleaning
                let (mut best, mut fits, mut main) = (f32::MIN, 0.0, Value::Null);
                let mut angled = None;
                // thin leaves and blades never lie exactly on those of the picture, and a drawn side of a body is not exact
                let like = if to == HELD || kind == Kind::Plant { 0.75 } else { LIKE };
                let thick = if to == HELD { 0.7 } else { 0.6 };
                for t in 0..3 {
                    // straight from the front there is little to see of the depth
                    if let Some(l) = kind.second_look().filter(|_| k == 0 && t == 1) {
                        // an animal is drawn after its side, as the first time
                        let after = if facing { &i } else { side.as_ref().unwrap_or(&i) };
                        angled = Some(angle(s, f, l, after, seed + again + 1000)?);
                        files.push(l.file.to_string());
                    }
                    let (raw, cost) = made::generate(s, angled.as_ref().unwrap_or(&i), p.quality.into(), seed + again + 1000 * t, &plain, part(k), part(k + 1))?;
                    let shows = angled.as_ref().filter(|_| !facing).unwrap_or(&i);
                    // the face of the body does not count where a head of its own takes its place
                    let made::Judged { parts, front, side: beside, inside, all_metal } = made::quality_of(&raw, shows, side.as_ref(), facing || to != RAW, to == RAW && kind.has_face() && !alone)?;
                    memory = memory.max(cost.memory);
                    tries.push(json!({ "model": to, "parts": parts, "shown": shown, "overlap": super::num(front), "overlap_side": side.is_some().then(|| super::num(beside)), "inside": inside.map(super::num), "all_metal": all_metal }));
                    let good = front + beside + inside.unwrap_or(0.0) - 0.5 * parts.saturating_sub(shown) as f32;
                    if good > best {
                        (best, fits) = (good, front);
                        main = json!(kind.second_look().filter(|_| angled.is_some() && !facing).map(|l| l.file));
                        std::fs::copy(&raw, f.file(to)).map_err(|e| Error::io(&raw, e))?;
                    }
                    _ = std::fs::remove_file(&raw);
                    if parts <= shown && front > like && beside > thick && inside.is_none_or(|x| x > INSIDE) {
                        break;
                    }
                }
                if k == 0 && fits < 0.7 {
                    failed = Some(format!("the generator made nothing like the picture in three tries (the outlines overlap {:.0}%, a good model has over 90%). \"redo\": [\"model\"] makes three new tries; if they fail too, give a picture that shows the whole subject on a plain background, without floor or shadow. The best one is {}", fits * 100.0, f.file(to).display()));
                    files.push(to.to_string());
                    break;
                }
                if k == 0 && fits < like {
                    s.note(format!("the outline of the model differs from the picture (overlap {:.0}%) after three tries; look at preview.png, and call again with \"redo\": [\"model\"] for new tries", fits * 100.0));
                }
                if to == HEAD && fits < 0.7 {
                    s.note("no head like the picture was made in three tries, so the one of the whole figure stays; \"redo\": [\"model\"] tries again");
                    continue;
                }
                files.push(to.to_string());
                kept.insert(to.into(), json!({ "key": key, "tries": tries[from_try..], "files": files[from_file..], "main": main }));
                std::fs::write(&list, json!(kept).to_string()).map_err(|e| Error::io(&list, e))?;
            }
            let angled = kind.second_look().is_some_and(|l| files.iter().any(|f| f == l.file));
            let head = files.iter().any(|f| f == HEAD);
            let main = kept.get(RAW).map(|m| m["main"].clone());
            Ok((files, json!({ "head": head, "graphics_memory_mb": memory, "tries": tries, "failed": failed, "angled": angled, "main": main })))
        })?;
        if let Some(e) = v["failed"].as_str() {
            shelf::fail(&f, Step::Model, e);
            return Err(Error::other(e));
        }
        alone = v["head"] == json!(true);
        if let Some(l) = kind.second_look().filter(|_| v["angled"] == json!(true)) {
            // it takes the place of a first view at an angle, or stands beside one from the front
            if v["main"] == json!(l.file) {
                (views[0].0, from[0]) = (l.file, l.file);
            } else if views[0].1 == "front" {
                views.push((l.file, l.side));
                from.push(l.file);
            }
        }
    }
    if last >= Step::Clean {
        let height = p.height.or(known.map(|k| k.height)).unwrap_or_else(|| kind.height());
        if p.height.is_none() {
            s.note(format!("it is {height} m high, which is usual for {}; another size: \"height\": 1.2", known.map_or(kind.words(), |k| k.word)));
        }
        let marked: Vec<String> = views.iter().filter(|v| is_marked(kind, v.1)).map(|v| parts_of(v.0)).filter(|m| !left_out.contains(m)).collect();
        let beside = weapon.as_ref().filter(|w| w["side"] == json!(true)).map(|_| "held_side.png");
        let inputs: Vec<&str> = beside.into_iter().chain(from.iter().copied()).chain(marked.iter().map(|m| &**m)).chain([RAW]).chain(weapon.is_some().then_some(HELD)).chain(alone.then_some(HEAD)).chain(alone.then_some("head.png")).collect();
        let v = f.step(s, Step::Clean, json!([name, faces, p.texture, height, p.style, p.engine, weapon, hat]), &inputs, |s, f, _| {
            let views: Vec<(PathBuf, &'static str)> = views.iter().map(|(file, side)| (f.file(file), *side)).collect();
            s.progress(0.0, "Finding the cameras of the views")?;
            let shape = made::raw_shape(&f.file(RAW))?;
            let seen: Vec<Value> = made::sides(&shape, &views)?.into_iter().map(|(file, side, eye)| shown(kind, &shape, &file, side, &eye)).collect();
            aside(s, |s| {
                // half as many quads as triangles
                let ask = |images: Value, raw: &str, name: &str, faces: usize, height: f32| json!({ "images": images, "raw": f.file(raw), "name": name, "faces": faces, "texture": p.texture, "height": height, "style": p.style, "quality": p.quality, "location": [0, 0, 0], "sheet": false });
                // asset.rig cuts plates, lids and wheels free, which takes about a tenth more
                let light = if matches!(kind, Kind::Human | Kind::Openable | Kind::Vehicle) { faces * 10 / 11 } else { faces };
                let r = within(s, 0.05, 0.75, |s| s.sub("gen.model", ask(json!(seen), RAW, &name, light / 2, height)))?;
                let object = r["object"].as_str().unwrap_or_default().to_string();
                let texture = p.texture.unwrap_or(2048);
                let mut noted = json!({ "kind": kind, "faces": faces, "texture": texture, "height": super::num(height), "engine": p.engine, "pieces": genga_gen::picture::things(&genga_gen::picture::read(&views[0].0)?) });
                let mut v = json!({ "object": object, "triangles": r["triangles"], "size": r["size"], "likeness": r["likeness"] });
                if stiff {
                    s.progress(0.76, "Finding the stiff parts")?;
                    let shape = made::object_shape(s, &object)?;
                    let seen = made::sides(&shape, &views)?.into_iter().filter_map(|(file, _, eye)| {
                        let parts = parts_of(&file.file_name()?.to_string_lossy());
                        marked.contains(&parts).then(|| (f.file(&parts), file, eye))
                    }).map(|(after, file, eye)| {
                        Ok(parts::Seen { before: genga_gen::picture::read(&file)?, after: genga_gen::picture::read(&after)?, eye })
                    }).collect::<Result<Vec<_>>>()?;
                    let color = r["images"]["color"].as_str().and_then(|n| genga_gen::picture::decode(&s.doc.images.get(n)?.packed).ok());
                    let metal = r["material"].as_str().map(|n| genga_io::paint::level(&s.doc, n, "Metallic", 512));
                    let m = s.doc.mesh_of_mut(&object)?;
                    let look = color.map_or_else(|| parts::Look { color: vec![], gray: vec![false; m.face_count()], metal: None }, |i| parts::look(m, &i, metal.as_ref()));
                    let names = parts::find(m, &seen, kind, &look, hat);
                    v["stiff"] = json!(parts::store(m, &names));
                }
                if let Some(w) = &weapon {
                    let of = |k: &str| w[k].as_f64().unwrap_or(0.0) as f32;
                    let long = of("length") * height;
                    let what = match &p.held { Some(Held::What(w)) => w.clone(), _ => "weapon".into() };
                    // from behind it is like from the front
                    let back = f.file("held_back.png");
                    write(&image::imageops::flip_horizontal(&genga_gen::picture::read(&f.file("held.png"))?), &back)?;
                    let mut seen = vec![json!({ "path": f.file("held.png"), "angle": "front" }), json!({ "path": back, "angle": "back" })];
                    seen.extend(beside.map(|b| json!({ "path": f.file(b), "angle": "left", "mirror": true })));
                    let r = within(s, 0.8, 0.98, |s| s.sub("gen.model", ask(json!(seen), HELD, &format!("{name} {what}"), (faces / 12).max(400), long)))?;
                    let n = r["object"].as_str().unwrap_or_default().to_string();
                    // held at the grip, and shown beside the figure
                    let m = s.doc.mesh_of_mut(&n)?;
                    m.positions = m.positions.iter().map(|p| *p - Vec3::Z * of("grip") * long).collect::<Vec<_>>().into();
                    let beside = v["size"][0].as_f64().unwrap_or(1.0) as f32 * 0.5 + r["size"][0].as_f64().unwrap_or(0.2) as f32 * 0.75;
                    s.doc.object_mut(&n)?.location = vec3(beside, 0.0, of("grip") * long);
                    noted["held"] = json!(n);
                    v["held"] = json!({ "object": n, "triangles": r["triangles"], "length": super::num(long) });
                }
                if alone {
                    let mut head = ask(json!([{ "path": f.file("head.png"), "angle": "front" }]), HEAD, &format!("{name} head"), faces / 4, height * 0.2);
                    // even quads are too large for a nose
                    head["quads"] = json!(false);
                    let r = within(s, 0.9, 0.98, |s| s.sub("gen.model", head))?;
                    let n = r["object"].as_str().unwrap_or_default().to_string();
                    let beside = v["size"][0].as_f64().unwrap_or(1.0) as f32 * 0.5 + r["size"][0].as_f64().unwrap_or(0.2) as f32 * 0.75;
                    s.doc.object_mut(&n)?.location = vec3(-beside, 0.0, 0.0);
                    v["head"] = json!({ "object": n, "triangles": r["triangles"], "likeness": r["likeness"] });
                }
                let o = s.doc.object_mut(&object)?;
                o.props.insert("asset".into(), noted);
                o.props.insert("asset_kind".into(), json!(kind));
                if p.engine != Engine::Godot {
                    s.sub("mesh.lod", json!({ "object": object, "ratios": [0.5, 0.25, 0.1] }))?;
                }
                genga_core::file::save(&s.doc, f.file("clean.genga"))?;
                Ok((vec!["clean.genga".into()], v))
            })
        })?;
        for k in ["object", "triangles", "size", "likeness", "stiff", "held", "head"] {
            if !v[k].is_null() {
                r[k] = v[k].clone();
            }
        }
    }
    // the operators of the other steps, each on the document of the one before
    let object = r["object"].as_str().unwrap_or_default().to_string();
    let held = r["held"]["object"].clone();
    let mut doc = "clean.genga";
    let mut moves = json!([]);
    let there = |s: &mut Session, step: Step, op: &str| -> bool {
        let there = registry().get(op).is_ok();
        if !there {
            s.note(format!("the step \"{}\" is left out or not complete: this version of Genga has no {op} yet", step.name()));
        }
        there
    };
    let on = |s: &mut Session, f: &Folder, from: &str, to: Option<&str>, op: &str, ask: Value| -> Result<(Vec<String>, Value)> {
        let d = genga_core::file::load(f.file(from))?.doc;
        aside(s, |s| {
            s.doc = d;
            let r = s.sub(op, ask)?;
            if let Some(to) = to {
                genga_core::file::save(&s.doc, f.file(to))?;
            }
            Ok((to.into_iter().map(String::from).collect(), r))
        })
    };
    if last >= Step::Join && alone {
        let head_object = r["head"]["object"].as_str().map(String::from);
        let ask = json!({ "body": object, "head": r["head"]["object"], "faces": faces });
        let face = json!({ "object": object });
        let seen: Vec<(PathBuf, &'static str)> = views.iter().map(|(file, side)| (f.file(file), *side)).collect();
        r["join"] = f.step(s, Step::Join, json!([ask, face]), &[doc, "head.png"], |s, f, _| {
            let own = on(s, f, "clean.genga", Some("joined.genga"), "asset.join", ask).and_then(|(files, mut v)| {
                if there(s, Step::Join, "asset.face") {
                    v["face"] = on(s, f, "joined.genga", Some("joined.genga"), "asset.face", face)?.1;
                }
                Ok((files, v))
            });
            if own.as_ref().is_err_and(|e| e.to_string() == "cancelled") {
                return own;
            }
            // it takes the place of a head that is there already, and has to be the better one
            let (why, mut v) = match own {
                Err(e) => (Some(e.to_string()), json!({})),
                Ok((files, mut v)) => {
                    let (why, apart) = worse(s, f, &object, &seen, &v)?;
                    v["apart"] = apart;
                    if why.is_none() {
                        return Ok((files, v));
                    }
                    (why, v)
                }
            };
            let why = why.unwrap_or_default();
            s.note(format!("the head that was made alone is not used, {object} keeps the one of the whole figure: {why}. Its picture is {}; \"redo\": [\"views\"] tries again with another one", f.file("head.png").display()));
            let mut d = genga_core::file::load(f.file("clean.genga"))?.doc;
            if let Some(h) = &head_object {
                d.objects.shift_remove(&**h);
            }
            genga_core::file::save(&d, f.file("joined.genga"))?;
            v["face"] = Value::Null;
            v["left_out"] = json!(why);
            Ok((vec!["joined.genga".into()], v))
        })?;
        doc = "joined.genga";
        if let Some(why) = r["join"]["left_out"].as_str() {
            alone = false;
            r["head"] = json!({ "used": false, "why": why });
        }
    }
    if last >= Step::Detail && fine > 0.0 && there(s, Step::Detail, "asset.detail") {
        // an extra: without it the figure is finished all the same, and the same call tries it again
        match f.step(s, Step::Detail, json!([object, fine, seed]), &[doc], |s, f, again| on(s, f, doc, Some("detailed.genga"), "asset.detail", json!({ "object": object, "amount": fine, "seed": seed + again }))) {
            Ok(v) => {
                r["detail"] = v;
                doc = "detailed.genga";
            }
            Err(e) if e.to_string().contains("cancelled") => return Err(e),
            Err(e) => s.note(format!("without fine detail: {e}")),
        }
    }
    let start_doc = doc;
    if last >= Step::Rig && kind != Kind::Object && there(s, Step::Rig, "asset.rig") {
        let mut ask = json!({ "object": object, "kind": kind });
        if !held.is_null() {
            ask["held"] = held.clone();
        }
        if let Some(j) = p.joints.filter(|_| kind == Kind::Human) {
            ask["joints"] = json!(j);
        }
        // the eyes of a head of its own say where its hair begins
        let faced = r["join"]["face"]["changed"] == json!(true);
        let after = if faced { json!([ask, "asset.drape", "asset.hair"]) } else { json!([ask, "asset.drape"]) };
        r["rig"] = f.step(s, Step::Rig, after, &[doc], |s, f, _| {
            let (files, mut v) = on(s, f, start_doc, Some("rigged.genga"), "asset.rig", ask)?;
            if kind == Kind::Human && there(s, Step::Rig, "asset.drape") {
                // cloth over the legs is an extra: without it the figure still moves
                match on(s, f, "rigged.genga", Some("rigged.genga"), "asset.drape", json!({ "object": object })) {
                    Ok(c) => v["cloth"] = c.1,
                    Err(e) => s.note(format!("cloth over the legs bends with them: {e}")),
                }
            }
            if faced && there(s, Step::Rig, "asset.hair") {
                match on(s, f, "rigged.genga", Some("rigged.genga"), "asset.hair", json!({ "object": object })) {
                    Ok(c) => v["hair"] = c.1["chains"].clone(),
                    Err(e) => s.note(format!("the hair does not swing: {e}")),
                }
            }
            Ok((files, v))
        })?;
        doc = "rigged.genga";
        if last >= Step::Moves && p.moves.as_ref().is_none_or(|m| !m.is_empty()) && there(s, Step::Moves, "asset.move") {
            let mut ask = json!({ "object": object, "kind": kind });
            if let Some(m) = &p.moves {
                ask["moves"] = json!(m);
            }
            moves = f.step(s, Step::Moves, ask.clone(), &[doc], |s, f, _| on(s, f, "rigged.genga", Some("moving.genga"), "asset.move", ask))?["moves"].clone();
            doc = "moving.genga";
            r["moves"] = moves.clone();
        }
    }
    if last >= Step::Export {
        let v = if there(s, Step::Export, "asset.export") {
            let mut ask = json!({ "object": object, "name": plain, "path": f.dir, "engine": p.engine, "preview": false });
            if moves.as_array().is_some_and(|m| !m.is_empty()) {
                ask["moves"] = moves.clone();
            }
            f.step(s, Step::Export, ask.clone(), &[doc], |s, f, _| on(s, f, doc, None, "asset.export", ask))?
        } else {
            let to = f.dir.join(format!("{plain}.glb"));
            f.step(s, Step::Export, json!([to]), &[doc], |s, f, _| on(s, f, doc, None, "file.export", json!({ "path": to })))?
        };
        r["files"] = if v["files"].is_null() { json!([f.dir.join(format!("{plain}.glb"))]) } else { v["files"].clone() };
    }
    if last >= Step::Clean {
        shelf::begin(&f, Step::Export);
        let mut look = |s: &mut Session| -> Result<Doc> {
            s.progress(0.95, "Taking pictures")?;
            let mut d = genga_core::file::load(f.file(doc))?.doc;
            // for the calls that asset.check gives
            if let Some(a) = d.object_mut(&object)?.props.get_mut("asset").filter(|a| a.is_object()) {
                a["folder"] = json!(f.dir);
            }
            r["preview"] = json!(preview(s, &d, &object, alone && last >= Step::Join, &moves, &f.file("white.png"), &f.dir.join("preview.png"))?);
            s.progress(0.98, "Measuring")?;
            let own = d.clone();
            r["check"] = aside(s, |s| { s.doc = own; check::check(s, check::Check { object: Some(object.clone()), ..Default::default() }) })?;
            Ok(d)
        };
        let d = look(s).inspect_err(|e| shelf::fail(&f, Step::Export, &e.to_string()))?;
        let at = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
        r["object"] = json!(shelf::bring(s, d, &object, at, &f.dir)?);
    }
    r["steps"] = json!(f.told);
    r["seconds"] = json!(start.elapsed().as_secs_f32().round());
    let to = f.dir.join("report.json");
    std::fs::write(&to, serde_json::to_string_pretty(&r).unwrap_or_default()).map_err(|e| Error::io(&to, e))?;
    shelf::end(&f);
    Ok(r)
}
/// The raw models: of the subject, of what it held, and of its head alone.
const RAW: &str = "raw.glb";
const HELD: &str = "held_raw.glb";
const HEAD: &str = "head_raw.glb";
/// How much of the outline in the picture a model must share; good ones reach 0.93 and more.
const LIKE: f32 = 0.85;
/// A head is alike by so much inside its outline when eyes and nose are where the pictures show them.
const INSIDE: f32 = 0.63;
/// By so much a head may be further from a view than the one before it.
const WORSE: f32 = 0.15;
/// Pixels per side of the views after the first, and of pictures that only mark something: a quarter of the
/// pixels takes a fifth of the time.
const OTHER: u32 = 896;
const MARK: u32 = 512;
/// A view of the raw model for gen.model: the file, from where it shows the front, and whether it shows the other
/// side as well.
fn shown(kind: Kind, shape: &genga_gen::likeness::Shape, file: &Path, side: &str, eye: &genga_gen::likeness::Eye) -> Value {
    // both sides of an animal are alike, and the views show one of them
    let animal = matches!(kind, Kind::Beast | Kind::Bird);
    let mut v = json!({ "path": file, "mirror": animal && side != "front" && side != "back" });
    if !side.is_empty() {
        v["angle"] = json!(side);
    } else if let Some(a) = (!animal).then(|| made::ahead(shape, eye, kind == Kind::Vehicle)).flatten() {
        (v["angle"], v["mirror"]) = (json!(a), json!(kind == Kind::Vehicle && a.abs() > 15.0));
    }
    v
}
/// Is the figure in joined.genga less like its views at the head than the one in clean.genga? A beard that was cut off, a
/// helmet that is there twice, a face without eyes. Says why, and how far both are from every view.
fn worse(s: &mut Session, f: &Folder, object: &str, views: &[(PathBuf, &'static str)], join: &Value) -> Result<(Option<String>, Value)> {
    let mut shape = |file: &str| { let d = genga_core::file::load(f.file(file))?.doc; aside(s, |s| { s.doc = d; made::object_shape(s, object) }) };
    let (old, new) = (shape("clean.genga")?, shape("joined.genga")?);
    let mut all = vec![];
    for (file, side, eye) in made::sides(&old, views)? {
        let i = genga_gen::picture::read(&file)?;
        let at = bodies::head_box(&i);
        all.push((side, made::apart(&old, &eye, &i, at), made::apart(&new, &eye, &i, at)));
    }
    let told = json!(all.iter().map(|(side, a, b)| json!({ "side": side, "old": super::num(*a), "new": super::num(*b) })).collect::<Vec<_>>());
    let part = join["doubt"].as_str().map(String::from);
    let view = || all.iter().find(|(_, a, b)| *b > a + WORSE).map(|(side, a, b)| format!("from the {side} it is less like the picture ({:.0}% apart, the other {:.0}%)", b * 100.0, a * 100.0));
    let eyes = || (join["face"]["changed"] != json!(true)).then(|| "no eyes were found in it".to_string());
    Ok((part.or_else(view).or_else(eyes), told))
}
/// Is there a picture with the stiff parts of this view? Front and back show them all.
fn is_marked(kind: Kind, side: &str) -> bool {
    !parts::of(kind).is_empty() && ["front", "back", ""].contains(&side)
}
/// Where the stiff parts of a view are painted: "front.png" -> "front_parts.png"
fn parts_of(view: &str) -> String {
    view.replace(".png", "_parts.png")
}
/// Draw the subject in a neutral pose from three sides, with its stiff parts marked, and what it held as a
/// picture of its own.
fn neutral(s: &mut Session, f: &Folder, kind: Kind, held: Option<&Held>, head: bool, seed: u64) -> Result<(Vec<String>, Value)> {
    let white = || After::File(f.file("white.png"));
    let subject = genga_gen::picture::read(&f.file("subject.png"))?;
    let key = Key::of(&subject);
    write(&on(&subject, key.color), &f.file("plain.png"))?;
    let given = || After::File(f.file("plain.png"));
    let looks = kind.looks();
    let mut files = vec![];
    let mut r = json!({});
    let keep = |i: &RgbaImage, file: &str| -> Result<genga_gen::picture::Prepared> {
        let ready = genga_gen::picture::prepare(i, None)?;
        write(&ready.picture, &f.file(file))?;
        Ok(ready)
    };
    let mark = |after: After| View { prompt: parts::mark(kind), after: vec![after], seed, size: MARK };
    let Some(first) = looks.first() else {
        // taken as it is, only the parts are marked
        let made = within(s, 0.0, 0.9, |s| draw(s, &[mark(white())]))?.remove(0);
        write(&made, &f.file("subject_parts.png"))?;
        return Ok((vec!["subject_parts.png".into()], r));
    };
    let hands = kind == Kind::Human && !matches!(held, Some(Held::Any(false)));
    let what = match held { Some(Held::What(w)) => Some(&**w), _ => None };
    // everything else follows the first view, so it has to be right
    let say = |l: &kinds::Look| format!("{}, {}.", l.words, same(key));
    let mut start = None;
    let mut weapon = None;
    let mut legs = 0.47;
    for k in 0..3u64 {
        let at = 0.1 * k as f32;
        let seed = seed + 1000 * k;
        // by words alone the colours are best; a plain body beside them helps when words are not enough
        let mut list = vec![if k == 0 {
            View { prompt: say(first), after: vec![given()], seed, size: engine::VIEW }
        } else {
            let (around, above) = if first.side == "left" { (90.0, 0.0) } else { (0.0, 0.0) };
            write(&bodies::picture(kind, around, above, legs, bodies::tint(&subject), engine::VIEW), &f.file("body.png"))?;
            View { prompt: format!("The subject of picture 1 in exactly the pose of the plain body in picture 2. {}", say(first)), after: vec![given(), After::File(f.file("body.png"))], seed, size: engine::VIEW }
        }];
        if hands && k == 0 {
            list.push(View { prompt: held::mark(what), after: vec![white()], seed, size: 768 });
            list.push(View { prompt: held::without(what), after: vec![white()], seed, size: MARK });
        }
        let mut made = within(s, at, at + 0.07, |s| draw(s, &list))?.into_iter();
        let i = made.next().unwrap();
        if let (Some(marked), Some(without)) = (made.next(), made.next()) {
            write(&marked, &f.file("held_mark.png"))?;
            write(&without, &f.file("held_gone.png"))?;
            weapon = held::find(&subject, &marked, &without);
            if weapon.is_none() && matches!(held, Some(Held::What(_) | Held::Any(true))) {
                s.note(format!("what it holds was not found in the picture; look at {}, or try another seed with \"redo\": [\"views\"]", f.file("held_mark.png").display()));
            }
        }
        let ready = keep(&made::cut(s, i, at + 0.07, at + 0.1)?, first.file)?;
        let flaw = bodies::flaw(kind, &ready.picture);
        if k == 0 {
            legs = bodies::legs(&ready.picture);
        }
        if start.is_none() || flaw.is_none() {
            start = Some((ready, flaw));
        }
        if flaw.is_none() {
            break;
        }
    }
    let (ready, flaw) = start.unwrap();
    let mut ready = ready;
    // the best face is the one in the picture that was given
    if let Some((face, like)) = (first.side == "front").then(|| genga_gen::faces::face_of(&ready.picture, &subject)).flatten() {
        r["face"] = json!({ "alike": super::num(like), "from_picture": face.is_some() });
        ready.picture = face.unwrap_or(ready.picture);
    }
    write(&ready.picture, &f.file(first.file))?;
    if let Some(what) = flaw {
        s.note(format!("no neutral pose was found in three tries: {what} in {}. Movements may look wrong there; try \"redo\": [\"views\"], correct that picture by hand and call again, or give one where it stands upright", f.file(first.file).display()));
        r["pose"] = json!(what);
    }
    write(&on(&ready.picture, key.color), &f.file("first.png"))?;
    // whoever wears clothes wears some all the way round: shorts where the hips are bare
    let mut bare = (kind == Kind::Human).then(|| bodies::bare(&ready.picture, None)).flatten();
    let mut shorts = false;
    if let Some(b) = bare.as_ref().filter(|b| b.share > bodies::BARE) {
        for k in 0..2u64 {
            let i = within(s, 0.3, 0.33, |s| draw(s, &[View { prompt: format!("{}, {}.", kinds::SHORTS, same(key)), after: vec![After::File(f.file("first.png"))], seed: seed + 1000 * k, size: engine::VIEW }]))?.remove(0);
            if let Some(i) = bodies::covered(&ready.picture, &made::cut(s, i, 0.33, 0.35)?, b) {
                write(&i, &f.file(first.file))?;
                write(&on(&i, key.color), &f.file("first.png"))?;
                (ready.picture, shorts) = (i, true);
                break;
            }
        }
        r["shorts"] = json!(shorts);
        if !shorts {
            s.note(format!("the hips are bare in {} and no shorts could be painted there; say what it wears in \"words\" and try \"redo\": [\"views\"], or paint them by hand and call again", f.file(first.file).display()));
            bare = None;
        }
    }
    let start = ready.picture;
    let after = || After::File(f.file("first.png"));
    // the picture itself shows no back, only another pose; the side shows what goes round to the back
    let round = (1..looks.len()).find(|k| looks[*k].side == "left").map(|k| k - 1);
    let size = |k: usize| if k == kind.main() { engine::VIEW } else { OTHER };
    let wears = |l: &kinds::Look| match (shorts, l.side) {
        // named one by one, or guards and belt end at the sides; whoever does not wear them would get them too
        (true, "back") => format!("{}. The dark shorts under the clothes cover the whole bottom and the thighs, belt, arm guards and shin guards are closed behind, {}.", l.words, same(key)),
        (true, _) => format!("{}. It wears dark shorts under its clothes, {}.", l.words, same(key)),
        _ => say(l),
    };
    let other = |k: usize, seed: u64, alone: bool| View { prompt: wears(&looks[k]), after: if looks[k].side == "back" { std::iter::once(after()).chain(round.filter(|_| !alone).map(After::Made)).collect() } else { vec![after(), given()] }, seed, size: size(k) };
    let mut list: Vec<View> = (1..looks.len()).map(|k| other(k, seed, false)).collect();
    let metal = weapon.as_ref().map(|h: &held::Held| Key::of(&h.picture));
    // the thing alone, from the front and from its narrow side, which looks at picture `at`
    let thing = |both: bool, seed: u64, at: usize| {
        let [front, side] = held::whole(what, both, metal.unwrap_or(key).name);
        [View { prompt: front, after: vec![After::File(f.file("held_cut.png"))], seed, size: engine::VIEW }, View { prompt: side, after: vec![After::Made(at)], seed, size: 768 }]
    };
    if let (Some(h), Some(k)) = (&weapon, metal) {
        write(&on(&h.picture, k.color), &f.file("held_cut.png"))?;
        list.extend(thing(h.both, seed, list.len()));
    }
    // small in the picture means few pixels for the face
    if head {
        write(&on(&bodies::head(&start), key.color), &f.file("head_start.png"))?;
        list.push(View { prompt: format!("{}, {}.", kinds::HEAD, plain(key)), after: vec![After::File(f.file("head_start.png")), given()], seed, size: engine::VIEW });
    }
    let cuts = list.len();
    let marked: Vec<usize> = (0..looks.len()).filter(|k| is_marked(kind, looks[*k].side)).collect();
    list.extend(marked.iter().map(|k| mark(if *k == 0 { after() } else { After::Made(k - 1) })));
    let mut made = within(s, 0.35, 0.85, |s| draw(s, &list))?;
    let marks = made.split_off(cuts);
    let mut cut = made::cut_all(s, made, 0.85, 0.95)?;
    if head {
        keep(&cut.pop().unwrap(), "head.png")?;
        files.push("head.png".into());
        r["head"] = json!(true);
    }
    if let Some(h) = &weapon {
        let mut side = keep(&cut.pop().unwrap(), "held_side.png")?.picture;
        let mut front = keep(&cut.pop().unwrap(), "held.png")?.picture;
        // two blades that are not alike were not painted from the front
        if h.both && held::mirrored(&front) < 0.88 {
            let made = within(s, 0.95, 0.97, |s| draw(s, &thing(h.both, seed + 1000, 0)))?;
            let mut made = made::cut_all(s, made, 0.97, 1.0)?.into_iter();
            let again = genga_gen::picture::prepare(&made.next().unwrap(), None)?.picture;
            if held::mirrored(&again) > held::mirrored(&front) {
                front = again;
                side = keep(&made.next().unwrap(), "held_side.png")?.picture;
                write(&front, &f.file("held.png"))?;
            }
        }
        files.push("held.png".into());
        // from its narrow side less of it is to be seen, or it is the front once more
        let narrow = held::area(&side) < 0.85 * held::area(&front);
        if narrow {
            files.push("held_side.png".into());
        }
        r["held"] = json!({ "grip": super::num(h.grip), "length": super::num(h.length), "both_sides": h.both, "mirrored": super::num(held::mirrored(&front)), "side": narrow });
    }
    files.push(first.file.to_string());
    let mut frames = vec![];
    let mut left_out = vec![];
    for (k, i) in (1..).zip(&cut) {
        let l = &looks[k];
        let ready = keep(i, l.file)?;
        frames.push(ready.frame);
        files.push(l.file.to_string());
        // all views have to show one body, or what they do not agree on is there twice
        let back = l.side == "back";
        let differs = |i: &RgbaImage| bodies::differs(kind, &start, i, back).or_else(|| {
            let b = bodies::bare(i, Some(bare.as_ref().filter(|_| back)?.skin))?;
            (b.share > 1.5 * bodies::BARE).then_some("it is bare from behind")
        });
        let Some(what) = differs(&ready.picture) else { continue };
        let i = within(s, 0.95, 0.97, |s| draw(s, &[other(k, seed + 1000, true)]))?.remove(0);
        let again = keep(&made::cut(s, i, 0.97, 1.0)?, l.file)?;
        if differs(&again.picture).is_none() {
            // its parts were marked in the first try
            left_out.push(parts_of(l.file));
        } else if k == kind.main() {
            s.note(format!("{what}; look at {}, and try \"redo\": [\"views\"] when the model is wrong there", f.file(l.file).display()));
        } else {
            s.note(format!("{} is left out: {what}, also in a second try", f.file(l.file).display()));
            left_out.extend([l.file.to_string(), parts_of(l.file)]);
        }
    }
    for (k, i) in marked.into_iter().zip(marks) {
        // the first one was cut out before it was marked
        let i = if k == 0 { i } else { genga_gen::picture::square(&i, frames[k - 1].map(|v| v * MARK as f32 / size(k) as f32)) };
        write(&i, &f.file(&parts_of(looks[k].file)))?;
        files.push(parts_of(looks[k].file));
    }
    r["left_out"] = json!(left_out);
    Ok((files, r))
}
/// The first view drawn once more from an angle.
fn angle(s: &mut Session, f: &Folder, l: &kinds::Look, first: &RgbaImage, seed: u64) -> Result<RgbaImage> {
    s.note("the first model was not like the picture, so the next one is made from a view at an angle");
    let key = Key::of(first);
    write(&on(first, key.color), &f.file("first.png"))?;
    write(&on(&genga_gen::picture::read(&f.file("subject.png"))?, key.color), &f.file("plain.png"))?;
    let made = draw(s, &[View { prompt: format!("{}, {}.", l.words, same(key)), after: vec![After::File(f.file("first.png")), After::File(f.file("plain.png"))], seed, size: engine::VIEW }])?.remove(0);
    let ready = genga_gen::picture::prepare(&made::cut(s, made, 0.4, 0.5)?, None)?;
    write(&ready.picture, &f.file(l.file))?;
    Ok(ready.picture)
}
/// Work in an empty document; the open one comes back afterwards.
fn aside<T>(s: &mut Session, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let own = std::mem::take(&mut s.doc);
    let r = f(s);
    s.doc = own;
    r
}
/// The picture it was made from, then the model from all sides, then three moments of every move.
fn preview(s: &mut Session, doc: &Doc, object: &str, joined: bool, moves: &Value, picture: &Path, to: &Path) -> Result<PathBuf> {
    let n = 400;
    // what it holds has its own picture as long as it stands beside it
    let beside = doc.object(object)?.props.get("asset").and_then(|a| a["held"].as_str()).filter(|h| doc.objects.get(*h).is_some_and(|o| o.parent.is_none() && o.constraints.is_empty())).map(String::from);
    // colours as a game engine shows them, not as a film does
    let mut whole = doc.clone();
    whole.scene_mut().view.view_transform = ViewTransform::Standard;
    let mut own = whole.clone();
    if let Some(h) = &beside {
        let o = own.object_mut(h)?;
        (o.hide_render, o.hide_viewport) = (true, true);
    }
    let doc = &own;
    let focus: Vec<String> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_)) && !o.hide_render).map(|(n, _)| n.clone()).collect();
    let mut pics = vec![("picture".to_string(), image::imageops::resize(&genga_gen::picture::read(picture)?, n, n, image::imageops::FilterType::Triangle))];
    let look = |s: &mut Session, d: &Doc, from: Vec3| shot(s, d, &Shot { width: n, height: n, samples: 32, focus: focus.clone(), from });
    for (what, from) in [("front", vec3(0.0, -1.0, 0.1)), ("left", vec3(1.0, 0.0, 0.1)), ("back", vec3(0.0, 1.0, 0.1)), ("right", vec3(-1.0, 0.0, 0.1)), ("three quarter", vec3(-0.6, -1.0, 0.45))] {
        pics.push((what.into(), look(s, doc, from)));
    }
    if let Some(h) = beside {
        let mut d = whole.clone();
        let o = d.object_mut(object)?;
        (o.hide_render, o.hide_viewport) = (true, true);
        pics.push((h.clone(), shot(s, &d, &Shot { width: n, height: n, samples: 32, focus: vec![h], from: vec3(-0.6, -1.0, 0.45) })));
    }
    if joined {
        // empty corners around the head for the camera to look at
        let m = doc.mesh_of(object)?;
        let b = m.bounds();
        let top = Aabb::from_points(m.positions.iter().filter(|p| p.z > b.max.z - b.size().z * 0.2));
        let mut d = doc.clone();
        // (as triangles too small to see: points alone have no size)
        let corners = [top.min, top.max, vec3(top.min.x, top.max.y, top.min.z), vec3(top.max.x, top.min.y, top.max.z)];
        let c = d.add_mesh("Corners", Mesh::from_polygons(corners.iter().flat_map(|p| [*p, *p + Vec3::X * 1e-5, *p + Vec3::Z * 1e-5]).collect(), &[[0u32, 1, 2], [3, 4, 5], [6, 7, 8], [9, 10, 11]], &[])?);
        let mut o = Object::new(ObjectData::Mesh(c));
        o.location = doc.object(object)?.location;
        let c = d.add_object("Corners", o);
        for (what, from) in [("head", vec3(0.0, -1.0, 0.05)), ("head from the side", vec3(-0.9, -0.6, 0.1))] {
            pics.push((what.into(), shot(s, &d, &Shot { width: n, height: n, samples: 32, focus: vec![c.clone()], from })));
        }
    }
    let owner = check::skeleton_of(doc, object).unwrap_or_else(|| object.to_string());
    let mut all = vec![owner.as_str()];
    all.extend(doc.objects.keys().filter(|n| **n != owner).map(|n| &**n));
    for m in moves.as_array().into_iter().flatten().filter_map(|m| serde_json::from_value::<check::Move>(m.clone()).ok()) {
        let mut d = check::playing(doc, &all, &m)?;
        for k in 0..3 {
            let frame = (m.frames[0] + (m.frames[1] - m.frames[0]) * (k as f32 + 0.5) / 3.0).round();
            d.scene_mut().frame_current = frame;
            pics.push((format!("{} {}", m.name, frame), look(s, &d, vec3(0.8, -1.0, 0.25))));
        }
    }
    store(&sheet(&pics, 3), Some(&to.to_string_lossy()), "asset")
}
