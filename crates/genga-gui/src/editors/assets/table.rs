//! The asset on the table: how it grows, the model from all sides with its moves, what is wrong with it, and
//! the files for the engine.

use super::*;
use genga_ops::domains::recipe::Recipe;

pub struct Table {
    pub folder: Option<PathBuf>,
    /// what it is called in the scene, once it is there
    pub(super) object: Option<String>,
    /// `asset.list` of its folder
    info: Value,
    asked: Option<Receiver<Result<Value>>>,
    at: Option<Instant>,
    /// it was being made a moment ago
    ran: bool,
    pub(super) stage: Stage,
    /// the model at rest, and what it is called there
    rest: Option<(Doc, String)>,
    /// the document on the stage: a file of a step with its time, or a revision of the scene
    shown: Shown,
    coming: Option<Receiver<Option<(Doc, String)>>>,
    /// the step somebody wants to see; `None` = the newest
    step: Option<String>,
    playing: Option<Playing>,
    speed: f64,
    pub(super) check: Option<Value>,
    /// the time of the report that `check` came from
    told: Option<u64>,
    pub(super) checking: Option<Work>,
    /// measured once by itself
    pub(super) tried: bool,
    /// the scene for which `check` is true
    fresh: Option<Doc>,
    pub(super) cured: Option<Cured>,
    /// all findings are shown, not only the worst three
    open: bool,
    /// something is being done with it beside the window
    fixing: Option<Job>,
    /// a ready-made thing that has only just come, in many parts; the scene had this revision then
    pub(super) raw: Option<u64>,
    /// a ready-made thing: how it is put together is meant to be so
    pub(super) ready: bool,
    /// it is written as soon as it is finished
    waiting: bool,
    /// a model stands there, not a picture: it can be turned
    pub(super) turns: bool,
    exporting: Option<(PathBuf, Work)>,
    pub(super) exported: Option<PathBuf>,
    /// typing the folder of the export
    to: Option<String>,
    /// it grew from numbers: the revision they were read at, the operator, the numbers; and whether one was changed
    pub(super) wish: Option<(u64, String, Value)>,
    pub(super) changed: bool,
    /// another one is growing in its place: how far
    pub(super) growing: Option<f32>,
    /// how high it is when it is grown up
    pub(super) usual: Option<f64>,
}
#[derive(PartialEq, Clone, Default, Debug)]
enum Shown {
    #[default]
    Nothing,
    File(PathBuf, Option<SystemTime>),
    Scene(u64, Option<String>),
}
/// What the last repair did, measured afterwards. True for the scene as it was then.
pub(super) struct Cured {
    revision: u64,
    repaired: usize,
    /// what was tried and is still wrong
    stay: Vec<String>,
}
/// One call beside the window, on a copy of the scene.
struct Job {
    what: What,
    op: &'static str,
    params: Value,
    revision: u64,
    work: Work,
}
#[derive(Clone, PartialEq)]
enum What {
    /// one mesh with one material out of the parts of a ready-made thing
    Finish(String),
    /// these subjects, and those that no repair cured before
    Repair(Vec<String>, Vec<String>),
    /// the moves of a figure that has none
    Moves,
}
impl What {
    /// How it is called among the steps to undo.
    fn label(&self) -> &'static str {
        match self {
            What::Finish(_) => "asset.finish",
            What::Repair(l, _) if l.len() > 1 => "Fix All",
            What::Repair(..) => "Fix",
            What::Moves => "asset.move",
        }
    }
}
struct Playing {
    name: String,
    /// the moment, in seconds of the move
    at: f64,
    from: f32,
    to: f32,
    fps: f32,
}
/// The steps as people see them: how asset.create calls them, and the name.
const ROW: [(&str, &str); 6] = [("views", "Views"), ("model", "Model"), ("clean", "Clean"), ("rig", "Skeleton"), ("moves", "Moves"), ("export", "Export")];

/// Is this asset the same in both states of the scene? Undo gives back the very same data.
fn same(a: &Doc, b: &Doc, object: &str) -> bool {
    let parts = genga_ops::domains::asset_parts(a, object);
    let eq = |n: &String| {
        let (Some(x), Some(y)) = (a.objects.get(n), b.objects.get(n)) else { return false };
        let data = match &x.data {
            ObjectData::Mesh(m) => a.meshes.get(m).zip(b.meshes.get(m)).is_some_and(|(p, q)| Arc::ptr_eq(p, q)),
            ObjectData::Armature(m) => a.armatures.get(m).zip(b.armatures.get(m)).is_some_and(|(p, q)| Arc::ptr_eq(p, q)),
            _ => true,
        };
        let used = |d: &Doc| -> Vec<Option<String>> { d.mesh_of(n).map(|m| m.materials.to_vec()).unwrap_or_default().into_iter().chain(x.materials.iter().cloned()).collect() };
        let look = used(a).iter().flatten().all(|m| a.materials.get(m).zip(b.materials.get(m)).is_some_and(|(p, q)| Arc::ptr_eq(p, q)));
        let moves = x.animation.action.iter().chain(x.animation.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action))).all(|m| a.actions.get(m).zip(b.actions.get(m)).is_none_or(|(p, q)| Arc::ptr_eq(p, q)));
        Arc::ptr_eq(x, y) && data && look && moves
    };
    parts == genga_ops::domains::asset_parts(b, object) && parts.iter().all(eq)
}
/// What is missing is a step of its own, not a repair.
fn missing(l: &told::Line) -> bool {
    l.check == "moves"
}
/// There is a repair for it, and this version has it.
fn can(app: &App, l: &told::Line) -> bool {
    !l.fixes.is_empty() && l.fixes.iter().all(|f| f["op"].as_str().is_some_and(|o| app.has_op(o)))
}
impl Table {
    pub fn new(folder: PathBuf) -> Table {
        Table {
            folder: Some(folder), object: None, info: Value::Null, asked: None, at: None, ran: false, stage: Stage::default(), rest: None, shown: Shown::Nothing, coming: None, step: None, playing: None, speed: 1.0,
            check: None, told: None, checking: None, tried: false, fresh: None, cured: None, open: false, fixing: None, raw: None, ready: false, waiting: false, turns: false, exporting: None, exported: None, to: None, wish: None, changed: false, growing: None, usual: None,
        }
    }
    /// Something that is in the scene and has no folder of its own.
    pub fn of_scene(object: String) -> Table {
        Table { folder: None, object: Some(object), ..Table::new(PathBuf::new()) }
    }
    /// The view of the asset before this one, empty and with its switches as they were.
    pub fn take_stage(&mut self, old: Table) {
        self.stage = old.stage;
        self.stage.set(None, false);
    }
    pub fn name(&self) -> String {
        let folder = || self.folder.as_ref()?.file_name().map(|n| n.to_string_lossy().replace('_', " "));
        // a finished thing is called as its file: "treasure_chest"
        let object = || self.object.as_ref().map(|o| if o.chars().any(char::is_uppercase) { o.clone() } else { meta::title(o) });
        self.info["name"].as_str().map(String::from).or_else(folder).or_else(object).unwrap_or_default()
    }
    fn poll(&mut self, app: &mut App) {
        let running = self.folder.as_ref().is_some_and(|f| app.making(f).is_some());
        if std::mem::replace(&mut self.ran, running) != running {
            self.at = None;
        }
        if let Some(f) = &self.folder {
            if let Some(r) = self.asked.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.asked = None;
                if let Ok(v) = r {
                    self.info = v["assets"][0].clone();
                    // is it finished? The report knows, until the model is changed here
                    let new = self.info["changed"].as_u64();
                    if new != self.told && !running {
                        (self.told, self.tried) = (new, false);
                        let r = std::fs::read_to_string(f.join("report.json")).ok().and_then(|t| t.parse::<Value>().ok()).unwrap_or_default();
                        // faults in it are measured again: it may be old, and a repair starts from what is found now
                        self.check = Some(r["check"].clone()).filter(|c| c["wrong"].as_array().is_some_and(|w| w.is_empty()));
                    }
                }
            }
            let every = if running || self.info["now"].is_object() { 0.6 } else { 3.0 };
            if self.asked.is_none() && self.at.is_none_or(|t| t.elapsed().as_secs_f32() > every) {
                self.at = Some(Instant::now());
                self.asked = Some(list(app, f));
            }
            if running || self.info["now"].is_object() {
                app.egui.request_repaint_after(Duration::from_millis(300));
            }
            // the scene has it: just made, or opened before
            let has = |n: &String| app.session.doc.objects.get(n).is_some_and(|o| o.props.get("asset").and_then(|a| a["folder"].as_str()) == Some(&*f.to_string_lossy()));
            if self.object.as_ref().is_none_or(|o| !has(o)) {
                self.object = app.session.doc.objects.keys().find(|n| has(n)).cloned();
            }
        } else if self.object.as_ref().is_some_and(|o| !app.session.doc.objects.contains_key(o)) {
            self.object = None;
        }
        // what is on the stage
        let want = match (&self.object, self.info["document"].as_str()) {
            _ if running => Shown::File(PathBuf::from(self.info["document"].as_str().unwrap_or_default()), None),
            (Some(o), _) => Shown::Scene(app.session.revision(), Some(o.clone())),
            (None, Some(d)) => Shown::File(d.into(), None),
            _ => Shown::Nothing,
        };
        let want = match want {
            Shown::File(p, _) if p.as_os_str().is_empty() => Shown::Nothing,
            Shown::File(p, _) => { let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok(); Shown::File(p, t) }
            w => w,
        };
        if want != self.shown && !app.editing() {
            match &want {
                Shown::Nothing => {
                    self.stage.set(None, false);
                    self.rest = None;
                }
                Shown::Scene(_, o) => {
                    let o = o.clone().unwrap();
                    // it was changed, or a change of it was undone: what was found then says nothing any more
                    if self.fresh.as_ref().is_some_and(|d| !same(d, &app.session.doc, &o)) {
                        (self.check, self.checking, self.cured, self.fresh) = (None, None, None, None);
                        self.tried = false;
                    }
                    let d = crate::stage::alone(&app.session.doc, &o);
                    self.put(d, o);
                }
                Shown::File(p, _) => {
                    let (tx, rx) = channel();
                    let (p, ctx) = (p.clone(), app.egui.clone());
                    std::thread::spawn(move || {
                        let d = genga_core::file::load(&p).ok().map(|l| l.doc);
                        let own = d.and_then(|d| { let n = d.objects.iter().find(|(_, o)| o.props.contains_key("asset")).map(|(n, _)| n.clone())?; Some((crate::stage::alone(&d, &n), n)) });
                        let _ = tx.send(own);
                        ctx.request_repaint();
                    });
                    self.coming = Some(rx);
                }
            }
            self.shown = want;
        }
        if let Some(d) = self.coming.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.coming = None;
            if let Some((d, n)) = d.filter(|_| matches!(self.shown, Shown::File(..))) {
                self.put(d, n);
            }
        }
        // a ready-made thing has no report, and that of an asset that was not finished says nothing
        let known = self.folder.is_none() || self.told.is_some();
        if let Some(revision) = self.raw.filter(|_| self.fixing.is_none()) {
            // finished by itself, once; it is stopped by the button, and by taking it out of the scene
            match self.object.clone().filter(|_| revision == app.session.revision()) {
                Some(o) => self.finish(app, o),
                None => self.raw = None,
            }
        }
        if !self.tried && self.fixing.is_none() && known && !running && self.check.is_none() && self.checking.is_none() && self.rest.as_ref().is_some_and(|(d, o)| d.mesh_of(o).is_ok()) {
            self.tried = true;
            self.check_again(app);
        }
        if let Some((r, d)) = self.checking.as_ref().and_then(|w| w.poll()) {
            self.checking = None;
            match r {
                Ok(v) => {
                    self.check = Some(v);
                    self.fresh = self.object.is_some().then_some(d);
                }
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            }
        }
        if !app.editing() {
            if let Some((r, d)) = self.fixing.as_ref().and_then(|f| f.work.poll()) {
                let j = self.fixing.take().unwrap();
                self.done(app, j, r, d);
            }
        }
        if self.waiting && self.fixing.is_none() && self.raw.is_none() {
            self.waiting = false;
            self.write(app);
        }
        if let Some((r, _)) = self.exporting.as_ref().and_then(|x| x.1.poll()) {
            let (to, _) = self.exporting.take().unwrap();
            match r {
                Ok(_) => self.exported = Some(to),
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            }
        }
    }
    fn put(&mut self, d: Doc, object: String) {
        let same = !self.stage.is_empty();
        self.stage.set(Some(d.clone()), same);
        self.rest = Some((d, object));
        // the move that played goes on with the new model
        if let Some(n) = self.playing.take().map(|p| p.name) {
            self.play(&n);
        }
    }
    /// The moves of the model: name, seconds, whether it goes round. Of one that exists on the spot and
    /// travelling, only the first is shown: here nothing goes away.
    fn moves(&self) -> Vec<(String, f64, bool)> {
        let Some((d, o)) = &self.rest else { return vec![] };
        let fps = d.scene.fps.max(1.0) as f64;
        let all = genga_ops::domains::asset_moves(d, o);
        let on_spot = |m: &str| m.strip_suffix("_root").is_some_and(|n| all.iter().any(|x| x.name == n));
        all.iter().filter(|m| !on_spot(&m.name)).map(|m| (m.name.clone(), (m.frames[1] - m.frames[0]) as f64 / fps, m.cyclic)).collect()
    }
    fn play(&mut self, name: &str) {
        let Some((d, o)) = &self.rest else { return };
        if let Ok((new, [from, to])) = genga_ops::domains::asset_playing(d, o, name) {
            let fps = new.scene.fps.max(1.0);
            self.stage.swap(new, Some([from, to]));
            self.playing = Some(Playing { name: name.into(), at: 0.0, from, to, fps });
        }
    }
    fn stop(&mut self) {
        self.playing = None;
        if let Some((d, _)) = &self.rest {
            self.stage.swap(d.clone(), None);
        }
    }
    /// Repair one subject or everything that the check found, in the scene. What helped and what did not is known
    /// afterwards: asset.repair keeps only what makes it better.
    fn fix(&mut self, app: &mut App, which: &str) {
        let Some(o) = self.in_scene(app) else { return };
        let earlier = self.stay(app).to_vec();
        let all = self.lines();
        let lines: Vec<&told::Line> = all.iter().filter(|l| (which == ALL || l.check == which) && can(app, l) && !missing(l) && !earlier.contains(&l.check)).collect();
        if lines.is_empty() {
            return;
        }
        let mut checks: Vec<&String> = lines.iter().flat_map(|l| &l.checks).collect();
        checks.sort();
        checks.dedup();
        let mut p = json!({ "object": o, "engine": app.prefs.engine });
        // everything is also what shows only in the scene: in its folder it stands nowhere
        if which != ALL || all.iter().any(|l| !l.fixes.is_empty() && !lines.iter().any(|x| x.check == l.check)) {
            p["checks"] = json!(checks);
        }
        self.start(app, What::Repair(lines.iter().map(|l| l.check.clone()).collect(), earlier), "asset.repair", p);
    }
    /// What a repair did not cure, as long as the scene is as it was then.
    fn stay(&self, app: &App) -> &[String] {
        self.cured.as_ref().filter(|c| c.revision == app.session.revision()).map_or(&[][..], |c| &c.stay[..])
    }
    /// One mesh with one material out of its parts.
    fn finish(&mut self, app: &mut App, object: String) {
        let mut p = json!({ "objects": object });
        // a car of many small parts falls apart with the usual 5000 triangles
        if self.stage.size().1 > 25_000 {
            p["faces"] = json!(12_000);
        }
        self.start(app, What::Finish(self.name()), "asset.finish", p);
    }
    fn start(&mut self, app: &mut App, what: What, op: &'static str, params: Value) {
        let work = ask(app, app.session.doc.clone(), op, params.clone());
        self.checking = None;
        self.fixing = Some(Job { what, op, params, revision: app.session.revision(), work });
    }
    /// Something is finished: into the scene with it, when it changed anything.
    fn done(&mut self, app: &mut App, j: Job, r: Result<Value>, d: Doc) {
        let came = self.raw.take();
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                self.waiting = false;
                return app.say(MessageKind::Error, e.to_string());
            }
        };
        if app.session.revision() != j.revision {
            // the scene has changed meanwhile: once more there, if it still has it
            if self.object.as_ref().is_some_and(|o| app.session.doc.objects.contains_key(o)) {
                self.start(app, j.what, j.op, j.params);
            } else {
                self.waiting = false;
            }
            return;
        }
        let nothing = matches!(j.what, What::Repair(..)) && v["repaired"].as_array().is_none_or(|l| l.is_empty());
        if !nothing {
            app.finish_edit();
            app.session.restore(d, j.what.label());
            // a ready-made thing came and was finished: one step
            if came == Some(j.revision) {
                let n = app.session.undo_depth();
                app.session.squash_undo(n.saturating_sub(2), "recipe.run");
            }
            app.news += 1;
        }
        app.note(j.op, j.params, "You", None);
        match j.what {
            What::Repair(tried, earlier) => {
                self.check = Some(v["check"].clone());
                self.fresh = Some(app.session.doc.clone());
                let now: Vec<String> = self.lines().into_iter().map(|l| l.check).collect();
                let repaired = tried.iter().filter(|c| !now.contains(c)).count();
                let stay = tried.into_iter().chain(earlier).filter(|c| now.contains(c)).collect();
                self.cured = Some(Cured { revision: app.session.revision(), repaired, stay });
            }
            What::Finish(_) => {
                if let Some(o) = v["object"].as_str() {
                    self.object = Some(o.into());
                }
                (self.check, self.fresh, self.tried) = (None, None, false);
            }
            What::Moves => (self.check, self.fresh, self.tried) = (None, None, false),
        }
    }
    fn check_again(&mut self, app: &mut App) {
        // in the scene, or else as it lies in its folder
        let (d, o) = match (&self.object, &self.rest) {
            (Some(o), _) => (app.session.doc.clone(), o.clone()),
            (None, Some((d, o))) => (d.clone(), o.clone()),
            _ => return,
        };
        self.checking = Some(ask(app, d, "asset.check", json!({ "object": o, "engine": app.prefs.engine })));
    }
    /// The kit of a room or piece, and how many pieces it has.
    fn kit(&self, app: &App) -> Option<(String, usize)> {
        let of = |o: &genga_core::Object| o.props.get("kit_room").map(|r| &r["kit"]).or(o.props.get("kit_piece").map(|p| &p[0]))?.as_str().map(String::from);
        let kit = of(app.session.doc.objects.get(self.object.as_ref()?)?)?;
        let n = app.session.doc.objects.values().filter(|o| o.props.get("kit_piece").is_some_and(|p| p[0] == *kit)).count();
        Some((kit, n))
    }
    /// The size of its textures, and the recipe it was made with.
    fn kit_made(&self, app: &App) -> Option<(u32, String)> {
        let (kit, _) = self.kit(app)?;
        let d = &app.session.doc;
        let p = &d.objects.values().find(|o| o.props.get("kit_piece").is_some_and(|p| p[0] == *kit) && o.props.contains_key("kit_made_with"))?.props;
        let i = d.images.get(p.get("asset_look")?["images"][0].as_str()?)?;
        let size = image::ImageReader::new(std::io::Cursor::new(&i.packed[..])).with_guessed_format().ok()?.into_dimensions().ok()?;
        let name = p["kit_made_with"]["recipe"].as_str()?;
        Some((size.0, name.to_string()))
    }
    /// The name in the scene; what lies only in its folder is brought in first.
    fn in_scene(&mut self, app: &mut App) -> Option<String> {
        if self.object.is_none() {
            match app.open_asset(json!({ "path": self.folder.clone()? }), "You") {
                Ok(n) => {
                    self.object = Some(n);
                    // it is what lay in the folder
                    self.fresh = Some(app.session.doc.clone());
                }
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            }
        }
        self.object.clone()
    }
}

impl Assets {
    pub(super) fn on_table(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let Some(mut t) = self.table.take() else {
            self.face = Face::Start;
            return;
        };
        t.poll(app);
        let grows = t.folder.as_ref().is_some_and(|f| app.making(f).is_some()) || t.info["now"].is_object();
        let row = if t.folder.is_some() && (grows || t.has_steps()) && r.height() > 260.0 { 58.0 } else { 0.0 };
        let wide = if r.width() > 620.0 { 268.0 } else { 0.0 };
        let left = r.with_max_x(r.right() - wide);
        let (view, steps) = left.split_top_bottom_at_y(left.bottom() - row);
        t.view(ui, app, view, grows, &mut self.pictures);
        if row > 0.0 {
            t.steps(ui, app, steps, grows, &mut self.pictures);
        }
        if wide > 0.0 {
            t.side(ui, app, r.with_min_x(left.right()), grows);
        }
        self.table = Some(t);
    }
}

fn step_of<'a>(info: &'a Value, step: &str) -> Option<&'a Value> {
    info["steps"].as_array()?.iter().find(|s| s["step"] == step)
}
fn pictures_of(info: &Value, step: &str) -> Vec<PathBuf> {
    step_of(info, step).and_then(|s| s["pictures"].as_array()).into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect()
}
impl Table {
    /// Not so for what was exported without asset.create: a ready-made thing, a tree.
    fn has_steps(&self) -> bool {
        self.info.is_null() || self.info["steps"].as_array().is_some_and(|l| l.iter().any(|s| s["done"] == true))
    }
    /// The largest thing on the page: the model, or what there is of it so far.
    fn view(&mut self, ui: &mut Ui, app: &mut App, r: Rect, grows: bool, pictures: &mut Pictures) {
        let in_3d = |s: &str| matches!(s, "clean" | "rig" | "moves" | "export");
        // the newest thing, or what somebody has chosen
        let step = self.step.clone().unwrap_or_else(|| {
            if !grows && !self.has_steps() {
                return "export".into();
            }
            let done = |s: &&str| step_of(&self.info, s).is_some_and(|s| s["done"] == true);
            ["export", "moves", "rig", "clean", "model", "views", "picture"].into_iter().find(done).unwrap_or("picture").to_string()
        });
        let stand = r.shrink2(vec2(0.0, 0.0));
        ui.painter().rect_filled(stand, 0.0, theme::mix(theme::STAGE[0], theme::STAGE[1], 0.5));
        if (in_3d(&step) || self.folder.is_none()) && !self.stage.is_empty() {
            let frame = self.playing.as_mut().map(|p| {
                let long = ((p.to - p.from) / p.fps).max(0.001) as f64;
                p.at = (p.at + ui.input(|i| i.stable_dt).min(0.1) as f64 * self.speed) % long;
                ui.ctx().request_repaint();
                p.from + (p.at * p.fps as f64) as f32
            });
            let n = format!("Model {}", self.name());
            self.stage.ui(ui, stand, frame, &n);
        } else {
            let mut all = pictures_of(&self.info, &step);
            if all.is_empty() {
                all = self.folder.iter().map(|f| f.join("steps/subject.png")).filter(|p| p.is_file()).collect();
            }
            if all.is_empty() {
                all = self.info["call"]["picture"].as_str().map(PathBuf::from).into_iter().collect();
            }
            if all.is_empty() {
                all = self.info["picture"].as_str().map(PathBuf::from).into_iter().collect();
            }
            if all.is_empty() {
                // it has only just begun
                all = self.folder.as_ref().and_then(|f| app.making(f)?.asset.as_ref()?.picture.clone()).into_iter().collect();
            }
            let n = all.len().max(1) as f32;
            let inner = stand.shrink(26.0).with_max_y(stand.bottom() - 40.0);
            for (k, p) in all.iter().enumerate() {
                let w = inner.width() / n;
                let c = Rect::from_min_size(inner.min + vec2(w * k as f32, 0.0), vec2(w, inner.height())).shrink2(vec2(6.0, 0.0));
                if let Some(t) = pictures.large(ui.ctx(), p) {
                    paint(ui, &t, c);
                }
            }
        }
        self.turns = (in_3d(&step) || self.folder.is_none()) && !self.stage.is_empty();
        if self.turns {
            // switches in the corner of the picture
            let at = stand.left_top() + vec2(10.0, 10.0);
            let b = |k: f32| Rect::from_min_size(at + vec2(0.0, k * 30.0), vec2(26.0, 26.0));
            for (k, icon, tip, on) in [(0.0, Icon::Armature, "Skeleton", &mut self.stage.bones), (1.0, Icon::Wire, "Wire Lines", &mut self.stage.wire)] {
                ui.painter().rect_filled(b(k), 5.0, if *on { theme::ACCENT } else { Color32::from_black_alpha(70) });
                if fields::icon_at(ui, Id::unique(("assets-switch", tip)), b(k), icon, tip, *on).clicked() {
                    *on = !*on;
                }
            }
        }
        if grows {
            self.progress(ui, app, stand);
        } else if self.info["failed"].is_object() || self.folder.as_ref().is_some_and(|f| matches!(app.makings.ended.get(f), Some(Ended::Failed(_) | Ended::Stopped))) {
            self.failed(ui, app, stand);
        }
    }
    /// What is going on, how long it takes, and the way to stop it.
    fn progress(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let job = self.folder.as_ref().and_then(|f| app.making(f)).map(|j| {
            // what is left, at the speed so far
            let left = j.asset.as_ref().and_then(|a| {
                let (did, took) = (j.done - a.from?, a.since.elapsed().as_secs_f64());
                (did > 0.04 && took > 8.0).then(|| took / did as f64 * (1.0 - j.done as f64))
            });
            (j.job, j.done, j.now.clone(), left)
        });
        let (done, now, left) = match &job {
            Some((_, d, n, t)) => (*d, n.clone(), *t),
            None => (0.0, "Another program works on it".into(), None),
        };
        let bar = Rect::from_min_max(pos2(r.left() + 16.0, r.bottom() - 14.0), pos2(r.right() - 16.0, r.bottom() - 10.0));
        ui.painter().rect_filled(bar, 2.0, Color32::from_black_alpha(90));
        ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * done.clamp(0.0, 1.0)), 2.0, theme::ACCENT);
        let text = if now.is_empty() || now == "starting" { "Starting".to_string() } else { without_time(&now).to_string() };
        let left = left.map_or(String::new(), |t| format!("   about {} left", clock(t.max(1.0))));
        label(ui, bar.left_top() + vec2(0.0, -8.0), Align2::LEFT_BOTTOM, &format!("{text}{left}"), theme::font(), theme::TEXT);
        if let Some((job, ..)) = job {
            let b = Rect::from_min_size(pos2(bar.right() - 74.0, bar.top() - 32.0), vec2(74.0, 24.0));
            if fields::button_at(ui, Id::unique("assets-stop"), b, Some(Icon::Stop), "Stop", false, 5.0.into()).clicked() {
                app.stop_agent_job(job);
            }
        }
    }
    fn failed(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let own = self.folder.as_ref().and_then(|f| app.makings.ended.get(f)).and_then(|e| if let Ended::Failed(t) = e { Some(t.clone()) } else { None });
        let text = own.or_else(|| self.info["failed"]["text"].as_str().map(crate::making::cause)).unwrap_or_default();
        let stopped = text.is_empty() || text.eq_ignore_ascii_case("cancelled");
        let text = if stopped { "Stopped. What is finished is kept, and it goes on from there.".to_string() } else { text };
        let text_says_closed = text.contains("interrupted");
        let w = (r.width() - 60.0).min(520.0);
        let g = ui.painter().layout(text, theme::font(), theme::TEXT, w - 150.0);
        let h = g.size().y.max(28.0) + 20.0;
        let b = Rect::from_min_size(pos2(r.center().x - w * 0.5, r.bottom() - h - 14.0), vec2(w, h));
        ui.painter().rect_filled(b, 8.0, theme::MENU);
        let (icon, c) = if stopped { (Icon::Info, theme::TEXT_DIM) } else { (Icon::Error, theme::ERROR) };
        icon.paint(ui.painter(), Rect::from_center_size(pos2(b.left() + 18.0, b.center().y), vec2(15.0, 15.0)), c);
        ui.painter().galley(pos2(b.left() + 34.0, b.center().y - g.size().y * 0.5), g, theme::TEXT);
        let m = Rect::from_min_size(pos2(b.right() - 100.0, b.center().y - 14.0), vec2(90.0, 28.0));
        if main_button(ui, Id::unique("assets-go-on"), m, if stopped || text_says_closed { "Go On" } else { "Try Again" }, app.any_making().is_none()).clicked() {
            self.again(app, None);
        }
    }
    /// The same call once more; `step`: with a new try of this one.
    fn again(&mut self, app: &mut App, step: Option<&str>) {
        self.go_on(app, step.map_or(json!({}), |s| json!({ "redo": [s] })));
    }
    fn go_on(&mut self, app: &mut App, mut p: Value) {
        let Some(f) = self.folder.clone() else { return };
        p["path"] = json!(f);
        (self.step, self.exported) = (None, None);
        if app.make_asset(p).is_some() {
            self.at = None;
        }
    }
    /// The steps as a row, each with its picture, its time and the way to repeat it.
    fn steps(&mut self, ui: &mut Ui, app: &mut App, r: Rect, grows: bool, pictures: &mut Pictures) {
        ui.painter().rect_filled(r, 0.0, theme::PANEL);
        let inner = r.shrink2(vec2(10.0, 7.0));
        let w = inner.width() / ROW.len() as f32;
        let now = self.info["now"]["step"].as_str().map(|s| if s == "picture" { "views" } else { s }).map(String::from);
        let still = self.info["kind"] == "object";
        let failed = self.info["failed"]["step"].as_str().filter(|_| !grows).map(String::from);
        for (k, (id, name)) in ROW.iter().enumerate() {
            let c = Rect::from_min_size(inner.min + vec2(w * k as f32, 0.0), vec2(w - 4.0, inner.height()));
            let s = step_of(&self.info, id).cloned().unwrap_or_default();
            let (done, old) = (s["done"] == true, s["out_of_date"] == true);
            let runs = grows && now.as_deref() == Some(*id);
            let resp = ui.interact(c, Id::unique(("assets-step", id)), if done { Sense::click() } else { Sense::hover() });
            let on = self.step.as_deref() == Some(*id);
            resp.widget_info(|| WidgetInfo::selected(Role::Button, done, on, format!("Step {name}")));
            if on || resp.hovered() && done {
                ui.painter().rect_filled(c, 5.0, if on { theme::SELECT_ROW } else { theme::PANEL_HEAD });
            }
            let pic = Rect::from_min_size(c.min + vec2(3.0, 2.0), vec2(40.0, 40.0));
            // the export shows no picture of its own
            let picture = if done && *id != "export" { pictures_of(&self.info, id).into_iter().next() } else { None };
            match picture.and_then(|p| pictures.small(ui.ctx(), &p)) {
                Some(t) => paint(ui, &t, pic),
                None => {
                    let known = match () {
                        _ if runs => Some((Icon::Clock, theme::ACCENT)),
                        _ if done => Some((Icon::Check, if old { theme::WARNING } else { theme::OK })),
                        _ if failed.as_deref() == Some(*id) => Some((Icon::Error, theme::ERROR)),
                        _ => None,
                    };
                    match known {
                        Some((icon, color)) => icon.paint(ui.painter(), Rect::from_center_size(pic.center(), vec2(16.0, 16.0)), color),
                        None => _ = ui.painter().circle_filled(pic.center(), 2.5, theme::TEXT_DIM.gamma_multiply(0.6)),
                    }
                }
            }
            let x = pic.right() + 7.0;
            let color = if done || runs { theme::TEXT } else { theme::TEXT_DIM };
            label(ui, pos2(x, c.center().y - 8.0), Align2::LEFT_CENTER, name, theme::font(), color);
            let time = if s["skipped"] == true {
                if still && (*id == "rig" || *id == "moves") { "Not needed".into() } else { "Skipped".into() }
            } else if old {
                "Out of date".into()
            } else if runs { clock(self.info["now"]["seconds"].as_f64().unwrap_or(0.0).max(1.0)) } else if done { clock(s["seconds"].as_f64().unwrap_or(0.0)) } else { String::new() };
            label(ui, pos2(x, c.center().y + 8.0), Align2::LEFT_CENTER, &time, FontId::proportional(11.0), if runs { theme::ACCENT } else if old { theme::WARNING } else { theme::TEXT_DIM });
            if runs {
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
            if done && !grows && c.width() > 104.0 {
                let b = Rect::from_center_size(pos2(c.right() - 14.0, c.center().y), vec2(22.0, 22.0));
                if fields::icon_at(ui, Id::unique(("assets-again", id)), b, Icon::Refresh, &format!("Make {name} Again"), false).clicked() {
                    self.again(app, Some(id));
                    return;
                }
            }
            if resp.clicked() {
                self.step = if on { None } else { Some(id.to_string()) };
            }
        }
    }
    /// Moves, findings and files.
    fn side(&mut self, ui: &mut Ui, app: &mut App, r: Rect, grows: bool) {
        ui.painter().rect_filled(r, 0.0, theme::PANEL);
        // flowers and grass bring a patch, which is said in a line more
        let foot = if grows { 0.0 } else if self.patch().is_some() { 222.0 } else { 186.0 };
        let mut c = ui.new_child(egui::UiBuilder::new().scope_id(Id::unique("assets-side")).max_rect(r.shrink2(vec2(14.0, 12.0)).with_max_y(r.bottom() - foot)));
        c.set_clip_rect(r.with_max_y(r.bottom() - foot));
        let high = c.max_rect().height();
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut c, |ui| {
            let top = ui.cursor().top();
            ui.set_width(r.width() - 28.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add(egui::Label::new(egui::RichText::new(self.name()).font(theme::bold(17.0)).color(Color32::WHITE)).truncate());
            let mut told = vec![];
            let measured = self.check.clone().unwrap_or_default();
            let or = |a: &Value, b: &Value| if a.is_null() { b.clone() } else { a.clone() };
            if let Some(k) = or(&self.info["kind"], &measured["kind"]).as_str() {
                told.push(kind_name(k).to_string());
            }
            if let Some(h) = or(&measured["place"]["size"][2], &self.info["size"][2]).as_f64().or((!self.stage.is_empty()).then(|| self.stage.size().0.z as f64)) {
                told.push(metres(h));
            }
            if let Some(n) = or(&measured["model"]["triangles"], &self.info["triangles"]).as_u64().or((!self.stage.is_empty()).then(|| self.stage.size().1 as u64)) {
                told.push(format!("{} triangles", menus::count(n as usize)));
            }
            ui.label(egui::RichText::new(told.join("  ·  ")).color(theme::TEXT_DIM));
            ui.add_space(10.0);
            self.numbers(ui, app);
            // what is wrong stays in sight below them
            let used = ui.cursor().top() - top;
            self.move_list(ui, high - used - FINDINGS);
            if !grows && !self.stage.is_empty() {
                self.findings(ui, app);
            }
        });
        if !grows {
            self.out(ui, app, r.with_min_y(r.bottom() - foot));
        }
    }
    /// The patch full of it that came along when it was written.
    fn patch(&self) -> Option<String> {
        let to = self.exported.as_ref()?;
        let n = format!("{}_patch.tscn", to.file_name()?.to_str()?);
        to.join(&n).is_file().then_some(n)
    }
    fn move_list(&mut self, ui: &mut Ui, room: f32) {
        let moves = self.moves();
        if moves.is_empty() {
            return;
        }
        title(ui, "Moves");
        // a row is 27 high with its gap; the last one half hidden says that there are more
        let speed = if self.playing.is_some() { 30.0 } else { 0.0 };
        let rows = ((room - 34.0 - speed) / 27.0).max(3.5);
        if moves.len() as f32 > rows {
            let high = (rows - 0.5).floor() * 27.0 + 13.0;
            egui::ScrollArea::vertical().id_salt("assets-moves").max_height(high).auto_shrink([false, true]).show(ui, |ui| self.move_rows(ui, moves));
        } else {
            self.move_rows(ui, moves);
        }
        if self.playing.is_some() {
            let spec = meta::Spec::parse("0.05..4 ~0.25..2 .2", "");
            widgets::row(ui, "Speed", |ui, r| {
                if let Some(v) = fields::number(ui, Id::unique("assets-speed"), r, self.speed, &fields::Number::new("Speed", &spec)).value {
                    self.speed = v;
                }
            });
        }
        ui.add_space(12.0);
    }
    fn move_rows(&mut self, ui: &mut Ui, moves: Vec<(String, f64, bool)>) {
        for (name, seconds, round) in moves {
            let on = self.playing.as_ref().is_some_and(|p| p.name == name);
            let (id, r) = ui.allocate_space(vec2(ui.available_width(), 23.0));
            let resp = ui.interact(r, id.with(&name), Sense::click());
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Move {name}")));
            if on || resp.hovered() {
                ui.painter().rect_filled(r, 4.0, if on { theme::SELECT_ROW } else { theme::PANEL_HEAD });
            }
            let icon = if on { Icon::Pause } else { Icon::Play };
            icon.paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), vec2(11.0, 11.0)), if on { Color32::WHITE } else { theme::TEXT_DIM });
            label(ui, pos2(r.left() + 25.0, r.center().y), Align2::LEFT_CENTER, &meta::title(&name), theme::font(), theme::TEXT);
            let now = self.playing.as_ref().filter(|_| on).map(|p| format!("{:.1} / ", p.at)).unwrap_or_default();
            label(ui, pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &format!("{now}{seconds:.1} s"), FontId::proportional(11.0), theme::TEXT_DIM);
            if resp.on_hover_text(if round { "Goes round" } else { "Once" }).clicked() {
                if on { self.stop() } else { self.play(&name) }
            }
        }
    }
    /// What `asset.check` says, each with the call that repairs it.
    fn findings(&mut self, ui: &mut Ui, app: &mut App) {
        let busy = self.checking.is_some() || self.fixing.is_some();
        let head = ui.scope(|ui| title(ui, "Ready for a Game?")).response.rect;
        if !busy {
            // at a fixed place: a row that asks for the rest of the width would make the panel wider
            let r = Rect::from_center_size(pos2(ui.max_rect().right() - 11.0, head.center().y), vec2(22.0, 22.0));
            let id = ui.scope_id().with("measure again");
            if fields::icon_at(ui, id, r, Icon::Refresh, "Measure Again", false).clicked() {
                self.cured = None;
                self.check_again(app);
            }
        }
        if busy {
            let (work, what) = match (&self.fixing, &self.checking) {
                (Some(f), _) => (&f.work, match &f.what {
                    What::Finish(n) => format!("Finishing the {n}"),
                    What::Repair(..) => "Repairing it".into(),
                    What::Moves => "Making its moves".into(),
                }),
                (_, Some(w)) => (w, "Measuring it".into()),
                _ => return,
            };
            let (done, now) = work.now();
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            ui.label(egui::RichText::new(if done > 0.0 { format!("{what}, {:.0} %", done * 100.0) } else { what }).color(theme::TEXT_DIM)).on_hover_text(now);
            if self.fixing.is_some() && widgets::button(ui, None, "Stop").on_hover_text("Nothing is changed then").clicked() {
                (self.fixing, self.raw, self.waiting) = (None, None, false);
            }
            return;
        }
        if let Some((_, n)) = self.kit(app) {
            ui.add(egui::Label::new(egui::RichText::new(format!("A kit of {n} pieces that fit together and share their textures. This room shows them; the single pieces are beside it in the scene.")).color(theme::TEXT)).wrap());
            if let Some((size, r)) = self.kit_made(app).filter(|k| k.0 < 2048) {
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(format!("Its textures have {size} pixels per side, for a first look.")).color(theme::TEXT)).wrap());
                let free = app.makings.kit.is_none();
                if ui.add_enabled_ui(free, |ui| widgets::button(ui, None, "Make It Sharp")).inner.on_hover_text("kit.make with 2048 pixels per side, in the background").clicked() {
                    let found = app.past.library().1.iter().find(|x| x.0.recipe == r).map(|x| Recipe::clone(&x.0));
                    if let Some(r) = found {
                        app.make_kit(r, 2048);
                    }
                }
            }
            return;
        }
        // built out of parts, by hand or because finishing it was stopped: a game wants one mesh
        if self.folder.is_none() && self.object.as_ref().is_some_and(|o| app.session.doc.mesh_of(o).is_err()) {
            ui.add(egui::Label::new(egui::RichText::new("It is built out of several parts, each with its own material").color(theme::TEXT)).wrap());
            if app.has_op("asset.finish") && widgets::button(ui, None, "Join Into One Model").on_hover_text("asset.finish: one mesh, one material; the parts stay in the scene").clicked() {
                if let Some(o) = self.object.clone() {
                    self.finish(app, o);
                }
            }
            return;
        }
        if self.check.is_none() {
            ui.label(egui::RichText::new("Not measured yet").color(theme::TEXT_DIM));
            return;
        }
        let lines = self.lines();
        if lines.iter().all(|l| l.check == "own") {
            let r = ui.scope(|ui| {
                ui.horizontal(|ui| {
                    let (_, r) = ui.allocate_space(vec2(16.0, 18.0));
                    Icon::Check.paint(ui.painter(), Rect::from_center_size(r.center(), vec2(14.0, 14.0)), theme::OK);
                    ui.label(egui::RichText::new("Yes, nothing is wrong").color(theme::OK));
                });
            });
            if let Some(l) = lines.first() {
                r.response.on_hover_text(format!("{}\n\n{}", l.text, l.details.join("\n")));
            }
            return;
        }
        let free = app.any_making().is_none();
        // a step that is missing is made by asset.create in the folder, so that it is there next time as well
        let step = |l: &told::Line| match &*l.check {
            _ if !app.has_op(l.fixes.first().and_then(|f| f["op"].as_str()).unwrap_or_default()) => None,
            "skeleton" if self.folder.is_some() => Some("Add Skeleton and Moves"),
            "moves" => Some("Add Moves"),
            _ => None,
        };
        let steps: Vec<Option<&str>> = lines.iter().map(step).collect();
        // "Fix All" in the headline, "Fix" at the end of each line: the same places whatever is found
        let stay = self.stay(app).to_vec();
        let all: Vec<Value> = told::in_order(&lines.iter().filter(|l| can(app, l) && !missing(l) && !stay.contains(&l.check)).flat_map(|l| l.fixes.clone()).collect::<Vec<_>>());
        let many = lines.iter().filter(|l| can(app, l) && !missing(l) && !stay.contains(&l.check)).count() > 1;
        if many && steps.iter().all(|s| s.is_none()) {
            let b = Rect::from_center_size(pos2(ui.max_rect().right() - 54.0, head.center().y), vec2(52.0, 21.0));
            let resp = fields::button_at(ui, Id::unique("assets-fix-all"), b, None, "Fix All", false, 4.0.into());
            if resp.on_hover_text(all.iter().map(|f| f["op"].as_str().unwrap_or_default()).collect::<Vec<_>>().join(", then ")).clicked() {
                self.fix(app, ALL);
            }
        }
        // never as if all were well: what the last repair did, and what it could not do
        if let Some(c) = self.cured.as_ref().filter(|c| c.revision == app.session.revision()) {
            let left = lines.iter().filter(|l| l.check != "own" && (stay.contains(&l.check) || !can(app, l))).count();
            let rest = match left {
                0 => String::new(),
                1 => ", 1 needs the editor".into(),
                n => format!(", {n} need the editor"),
            };
            ui.add(egui::Label::new(egui::RichText::new(format!("{} repaired{rest}", c.repaired)).color(Color32::WHITE)).wrap());
        }
        let shown = if self.open || lines.len() <= 4 { lines.len() } else { 3 };
        for (l, step) in lines.iter().zip(steps).take(shown) {
            let ops: Vec<&str> = l.fixes.iter().filter_map(|f| f["op"].as_str()).collect();
            let missing_op = ops.iter().find(|o| !app.has_op(o));
            let tried = stay.contains(&l.check);
            let can = can(app, l) && !tried;
            let text = |ui: &mut Ui, room: f32| {
                let c = if l.check == "own" { theme::TEXT_DIM } else { theme::TEXT };
                let g = ui.painter().layout(l.text.clone(), theme::font(), c, ui.available_width() - 14.0 - room);
                let (id, r) = ui.allocate_space(vec2(ui.available_width(), g.size().y + 6.0));
                let resp = ui.interact(r, id, Sense::hover());
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &l.text));
                ui.painter().circle_filled(pos2(r.left() + 4.0, r.top() + 10.0), 2.5, if l.check == "own" { theme::TEXT_DIM } else { theme::WARNING });
                ui.painter().galley(r.min + vec2(14.0, 3.0), g, c);
                let more = match missing_op {
                    _ if tried => "\n\nThe repair was tried and did not cure this. Nothing was changed for it".into(),
                    Some(o) => format!("\n\nThis version of {NAME} has no {o}, which would repair it"),
                    None if l.fixes.is_empty() && l.check != "own" => "\n\nNo repair does this by itself: look at it in the editor".into(),
                    None => String::new(),
                };
                (r, resp.on_hover_text(l.details.join("\n") + &more))
            };
            if let Some(label) = step {
                text(ui, 0.0);
                let go = ui.add_enabled_ui(free, |ui| widgets::button(ui, Some(Icon::Armature), label)).inner;
                if self.folder.is_some() {
                    if go.on_hover_text("Goes on with this asset: skeleton, moves, files").clicked() {
                        self.go_on(app, json!({ "until": "export" }));
                    }
                } else if go.on_hover_text("asset.move: idle, walk, run and what else its kind needs").clicked() {
                    self.start(app, What::Moves, "asset.move", l.fixes[0]["params"].clone());
                }
                ui.add_space(6.0);
                continue;
            }
            let (r, _) = text(ui, if can { 46.0 } else { 0.0 });
            if can {
                let b = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), vec2(40.0, 21.0));
                let resp = fields::button_at(ui, Id::unique(("assets-fix", &l.check)), b, None, "Fix", false, 4.0.into());
                if resp.on_hover_text(l.fixes.iter().map(|f| format!("{} {}", f["op"].as_str().unwrap_or_default(), f["params"])).collect::<Vec<_>>().join("\n")).clicked() {
                    self.fix(app, &l.check);
                }
            }
        }
        if lines.len() > 4 {
            let more = if self.open { "Fewer".to_string() } else { format!("{} more", lines.len() - shown) };
            if ui.link(more).clicked() {
                self.open = !self.open;
            }
        }
    }
    /// What the check says, in one line for each subject.
    fn lines(&self) -> Vec<told::Line> {
        let Some(check) = &self.check else { return vec![] };
        let mut wrong = check["wrong"].as_array().cloned().unwrap_or_default();
        // the check does not count this as a fault, but a figure that stands still is not finished
        let kind = check["kind"].as_str().unwrap_or_default();
        let moves: Vec<String> = self.moves().into_iter().map(|m| m.0).collect();
        if moves.is_empty() && !matches!(kind, "object" | "plant" | "") && !self.stage.is_empty() && !wrong.iter().any(|w| w["check"] == "skeleton") {
            wrong.push(json!({ "check": "moves", "text": "it has no moves yet", "fix": { "op": "asset.move", "params": { "object": check["object"], "kind": kind } } }));
        }
        told::told(&wrong, &moves, self.own())
    }
    /// It was built here, as a figure or by a recipe, and did not come out of a picture or a file.
    fn own(&self) -> bool {
        if self.ready {
            return true;
        }
        let Some((d, o)) = &self.rest else { return false };
        let up = std::iter::successors(d.objects.get(o), |x| d.objects.get(x.parent.as_ref()?)).take(8);
        let down = d.objects.values().filter(|x| x.parent.as_deref() == Some(o.as_str()));
        up.chain(down).any(|x| ["character", "character_part", "recipe"].iter().any(|k| x.props.contains_key(*k)))
    }
    /// Write it for the engine, into a folder of its own.
    fn write(&mut self, app: &mut App) {
        let Some(o) = self.in_scene(app) else { return };
        let (to, plain) = self.target(app);
        let (op, p) = match self.kit(app) {
            Some((k, _)) => ("kit.export", json!({ "path": to, "kit": k })),
            // the shelf shows it with this picture
            None => ("asset.export", json!({ "object": o, "name": plain, "path": to, "engine": app.prefs.engine, "preview": !to.join("preview.png").is_file(), "keep": true })),
        };
        app.note(op, p.clone(), "You", None);
        let mut work = ask(app, app.session.doc.clone(), op, p);
        work.keep = true;
        self.exporting = Some((to, work));
    }
    /// The folder it is written to, and its name there.
    fn target(&self, app: &App) -> (PathBuf, String) {
        let plain: String = self.name().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let base = app.prefs.folders.get("assets-out").cloned().unwrap_or_else(|| app.prefs.assets_folder());
        (base.join(&plain), plain)
    }
    fn out(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        ui.painter().line_segment([r.left_top() + vec2(14.0, 0.0), r.right_top() + vec2(-14.0, 0.0)], Stroke::new(1.0, theme::LINE));
        let inner = r.shrink2(vec2(14.0, 10.0));
        let id = Id::unique("assets-out");
        let row = |k: f32, h: f32| Rect::from_min_size(inner.min + vec2(0.0, k), vec2(inner.width(), h));
        let engines: Vec<(String, String)> = [("godot", "Godot"), ("unity", "Unity"), ("unreal", "Unreal")].map(|x| (x.0.to_string(), x.1.to_string())).to_vec();
        if let Some(v) = fields::choice_row(ui, id.with("engine"), row(0.0, 24.0), &app.prefs.engine, &engines, "Engine").value {
            app.prefs.engine = v;
            app.prefs.save();
            self.exported = None;
        }
        let (_, plain) = self.target(app);
        let base = app.prefs.folders.get("assets-out").cloned().unwrap_or_else(|| app.prefs.assets_folder());
        let shown = self.to.clone().unwrap_or_else(|| base.display().to_string());
        let e = fields::path(ui, id.with("folder"), row(31.0, 24.0), &shown, "Folder", "Folder of your game");
        if let Some(v) = e.value {
            let p = files::to_linux(v.trim());
            if !v.trim().is_empty() {
                app.prefs.folders.insert("assets-out".into(), p);
                app.prefs.save();
            }
            (self.to, self.exported) = (None, None);
        }
        let finishing = self.raw.is_some() || self.fixing.as_ref().is_some_and(|f| matches!(f.what, What::Finish(_)));
        let busy = self.exporting.is_some() || self.waiting;
        let there = !self.stage.is_empty();
        let kit = self.kit(app).map(|k| k.0);
        let can = kit.is_none() || app.prefs.engine == "godot";
        let text = match () {
            _ if self.waiting => "Finishing First",
            _ if busy => "Exporting",
            _ => "Export",
        };
        if main_button(ui, id.with("go"), row(63.0, 30.0), text, there && !busy && can).clicked() {
            if finishing {
                self.waiting = true;
            } else {
                self.write(app);
            }
        }
        if !can {
            ui.painter().galley(row(100.0, 0.0).min, ui.painter().layout("Kits are written for Godot only".into(), theme::font(), theme::TEXT_DIM, inner.width()), theme::TEXT_DIM);
        }
        if self.exported.is_none() && app.prefs.engine != "godot" && self.wish.as_ref().is_some_and(|w| w.1 != "nature.rock") {
            ui.painter().galley(row(100.0, 0.0).min, ui.painter().layout("Wind and the lighter steps are written for Godot only".into(), theme::font(), theme::TEXT_DIM, inner.width()), theme::TEXT_DIM);
        }
        // what to do now
        if let Some(to) = self.exported.clone() {
            let game = to.ancestors().any(|d| d.join("project.godot").is_file());
            let text = match &*app.prefs.engine {
                _ if kit.is_some() => format!("In Godot: open {plain}.tscn, or add a GridMap with {}_library.tres.", kit.as_deref().unwrap_or_default()),
                "godot" if game => format!("In Godot: drag {plain}.tscn into your level."),
                "godot" => format!("Copy this folder into your Godot project, then drag {plain}.tscn into a level."),
                "unity" => format!("Copy this folder into Assets of your Unity project, then drag {plain}.fbx into the scene."),
                _ => format!("In Unreal: drag {plain}.fbx into the Content Browser."),
            };
            let text = self.patch().map(|p| format!("{text} {p} is 10 x 10 m full of it.")).unwrap_or(text);
            let g = ui.painter().layout(text, theme::font(), theme::TEXT, inner.width());
            ui.painter().galley(row(100.0, 0.0).min, g, theme::TEXT);
            let b = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 22.0), vec2(108.0, 24.0));
            if fields::button_at(ui, id.with("open"), b, Some(Icon::Folder), "Open Folder", false, 5.0.into()).clicked() {
                app.open_outside(&to);
            }
        }
    }
}
/// So much of the panel is kept for the findings when there are many moves: the headline and three of them.
const FINDINGS: f32 = 176.0;
/// "Developing the picture, about 3 s left" -> "Developing the picture": here stands how long all of it takes.
fn without_time(now: &str) -> &str {
    now.rsplit_once(", about ").filter(|x| x.1.ends_with(" left")).map_or(now, |x| x.0)
}
/// Repair everything that can be repaired.
const ALL: &str = "all";
fn title(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(theme::bold(theme::TEXT_SIZE)).color(Color32::WHITE));
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_time_is_enough() {
        for (a, b) in [("Developing the picture, about 3 s left", "Developing the picture"), ("Finding the skeleton", "Finding the skeleton"), ("Head, about as large", "Head, about as large")] {
            assert_eq!(super::without_time(a), b);
        }
    }
}
