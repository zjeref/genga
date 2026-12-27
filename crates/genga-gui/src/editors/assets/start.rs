//! "What do you want to make?"

use super::*;

#[derive(Default)]
pub struct Start {
    words: String,
    picture: Option<PathBuf>,
    /// `None` = found by itself
    kind: Option<&'static str>,
    height: Option<f64>,
    faces: Option<f64>,
    toon: bool,
    moves: Moves,
    pasting: Option<Receiver<std::result::Result<Option<PathBuf>, String>>>,
    /// what is installed: `gen.status` and `gen.setup`
    asked: Option<Receiver<(Result<Value>, Result<Value>)>>,
    state: Option<State>,
    /// the list of files with their licences
    listed: bool,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Moves {
    #[default]
    Usual,
    Few,
    None,
}
/// Can this computer make assets from pictures?
struct State {
    card: std::result::Result<(), String>,
    /// how much there is to load; `None` = nothing
    download: Option<String>,
    files: Vec<Value>,
}
const FACES: f64 = 12000.0;
/// Where the file dialog leaves the picture.
const PICKED: &str = "assets-picture";
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];

impl Start {
    pub fn take(&mut self, p: &Path) {
        self.picture = Some(p.into());
    }
    fn said(&self) -> String {
        format!("{} {}", self.words, self.picture.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().replace(['_', '-'], " ")).unwrap_or_default())
    }
    fn params(&self, app: &App) -> Value {
        let mut p = json!({ "engine": app.prefs.engine, "faces": self.faces.unwrap_or(FACES) as u64 });
        if let Some(f) = &self.picture {
            p["picture"] = json!(f);
        }
        if !self.words.trim().is_empty() {
            p["words"] = json!(self.words.trim());
        }
        if let Some(k) = self.kind {
            p["kind"] = json!(k);
        }
        if let Some(h) = self.height {
            p["height"] = json!(h);
        }
        if self.toon {
            p["style"] = json!("toon");
        }
        match self.moves {
            Moves::Usual => {}
            Moves::Few => p["moves"] = json!(["idle", "walk"]),
            Moves::None => p["moves"] = json!([]),
        }
        p
    }
    fn look(&mut self, app: &App) {
        if let Some((s, l)) = self.asked.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.asked = None;
            let card = match &s {
                Ok(s) if s["supported"].is_string() => Err(s["supported"].as_str().unwrap().to_string()),
                Ok(s) if s["graphics_card"].is_string() => Err("Making from a picture needs an NVIDIA graphics card with 6 GB, and none was found".into()),
                Ok(_) => Ok(()),
                Err(e) => Err(e.to_string()),
            };
            let l = l.unwrap_or_default();
            self.state = Some(State { card, download: (l["ready"] == false).then(|| l["download"].as_str().unwrap_or("some files").to_string()), files: l["files"].as_array().cloned().unwrap_or_default() });
        }
        if self.state.is_none() && self.asked.is_none() {
            let (tx, rx) = channel();
            let ctx = app.egui.clone();
            std::thread::spawn(move || {
                let mut s = Session::with(Doc::empty());
                let mut call = |op: &str, p: Value| s.call(op, p).map(|r| r.result);
                let _ = tx.send((call("gen.status", json!({})), call("gen.setup", json!({ "for": "asset" }))));
                ctx.request_repaint();
            });
            self.asked = Some(rx);
        }
    }
}

impl Assets {
    pub(super) fn start(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        self.start.look(app);
        if let Some(p) = ui.data_mut(|d| d.remove_temp::<PathBuf>(Id::unique(PICKED))) {
            self.start.take(&p);
        }
        self.pasted(ui, app);
        let w = (r.width() - 40.0).min(680.0);
        let field = 168.0f32.min(r.height() * 0.42);
        let high = 52.0 + field + 24.0 + 46.0 + 44.0;
        let top = r.top() + ((r.height() - high) * 0.42).max(8.0);
        let x = r.center().x - w * 0.5;
        label(ui, pos2(r.center().x, top + 14.0), Align2::CENTER_CENTER, "What do you want to make?", theme::bold(22.0), Color32::WHITE);
        let f = Rect::from_min_size(pos2(x, top + 48.0), vec2(w, field));
        self.field(ui, app, f);
        let bottom = self.choices(ui, Rect::from_min_size(pos2(x, f.bottom() + 20.0), vec2(w, 46.0)));
        self.first_use(ui, app, Rect::from_min_max(pos2(x, bottom + 22.0), pos2(x + w, r.bottom() - 4.0)));
    }
    /// A picture from the clipboard comes as a file or as text with its path.
    fn pasted(&mut self, ui: &mut Ui, app: &mut App) {
        let text = ui.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, egui::Event::Paste(t) if picture_in(t).is_some()));
            at.map(|k| i.events.remove(k))
        });
        if let Some(egui::Event::Paste(t)) = text {
            self.start.picture = picture_in(&t);
        } else if app.prefs.home.is_some() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::V) && !i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))) {
            // no text, so perhaps a picture; tests leave the clipboard alone
            let (tx, rx) = channel();
            let (dir, ctx) = (app.prefs.assets_folder().join(".pasted"), ui.ctx().clone());
            std::thread::spawn(move || {
                let _ = tx.send(clipboard_picture(&dir));
                ctx.request_repaint();
            });
            self.start.pasting = Some(rx);
        }
        if let Some(r) = self.start.pasting.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.start.pasting = None;
            match r {
                Ok(Some(p)) => self.start.picture = Some(p),
                Ok(None) => app.say(MessageKind::Info, "There is no picture on the clipboard"),
                Err(e) => app.say(MessageKind::Warning, e),
            }
        }
    }
    fn field(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let over = ui.input(|i| !i.raw.hovered_files.is_empty());
        ui.painter().rect(r, 10.0, theme::FIELD, Stroke::new(if over { 2.0 } else { 1.0 }, if over { theme::ACCENT } else { theme::LINE }), StrokeKind::Inside);
        let mut inner = r.shrink(12.0);
        if let Some(p) = self.start.picture.clone() {
            let side = inner.height();
            let pic = Rect::from_min_size(inner.min, vec2(side, side));
            ui.painter().rect_filled(pic, 6.0, theme::PANEL);
            match self.pictures.small(ui.ctx(), &p) {
                Some(t) => paint(ui, &t, pic),
                None => Icon::Image.paint(ui.painter(), Rect::from_center_size(pic.center(), vec2(24.0, 24.0)), theme::TEXT_DIM),
            }
            let x = Rect::from_min_size(pic.right_top() + vec2(-22.0, 2.0), vec2(20.0, 20.0));
            ui.painter().rect_filled(x, 4.0, Color32::from_black_alpha(140));
            if fields::icon_at(ui, Id::unique("assets-no-picture"), x, Icon::Close, "Take the Picture Away", false).clicked() {
                self.start.picture = None;
            }
            inner.min.x += side + 12.0;
        }
        let foot = inner.with_min_y(inner.bottom() - 30.0);
        let text = inner.with_max_y(foot.top() - 4.0);
        let hint = if self.start.picture.is_some() { "Say what it is, if the picture is not clear" } else { "Drop a picture here, paste one, or say it: a small goblin warrior with an iron helmet, cartoon style" };
        let id = Id::unique("assets-words");
        let mut t = ui.new_child(egui::UiBuilder::new().scope_id(id.with("in")).max_rect(text));
        t.set_clip_rect(text);
        let edit = egui::TextEdit::multiline(&mut self.start.words)
            .id(id)
            .hint_text(egui::RichText::new(hint).font(FontId::proportional(15.0)).color(theme::TEXT_DIM))
            .font(FontId::proportional(15.0))
            .frame(egui::Frame::NONE)
            .desired_width(text.width())
            .desired_rows(2)
            .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter));
        let resp = egui::ScrollArea::vertical().show(&mut t, |ui| ui.add(edit)).inner;
        resp.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "What You Want"));
        if ui.interact(text, id.with("space"), Sense::click()).clicked() {
            resp.request_focus();
        }
        let enter = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        // the foot: a picture from the disk, and the one button
        let b = Rect::from_min_size(foot.min + vec2(0.0, 2.0), vec2(120.0, 26.0));
        if fields::button_at(ui, id.with("pick"), b, Some(Icon::Image), if self.start.picture.is_some() { "Other Picture" } else { "Choose Picture" }, false, 5.0.into()).clicked() {
            app.pick_file("image", (genga_core::Kind::Scene, String::new(), PICKED.into()));
        }
        let given = self.start.picture.is_some() || !self.start.words.trim().is_empty();
        let known = self.start.kind.is_some() || genga_ops::domains::asset_guess(&self.start.said()).is_some();
        let ready = self.start.state.as_ref().is_some_and(|s| s.card.is_ok() && s.download.is_none());
        let busy = app.any_making().map(|j| j.what.clone());
        let on = given && known && ready && busy.is_none();
        let m = Rect::from_min_size(pos2(foot.right() - 96.0, foot.top()), vec2(96.0, 30.0));
        let make = main_button(ui, id.with("make"), m, "Make", on);
        let why = match busy {
            Some(w) => Some(format!("{w}: one at a time")),
            None if given && !known => Some("What is it? Say it, or choose it below".into()),
            _ => None,
        };
        if let Some(w) = why {
            let g = fields::cut(ui.painter(), &w, theme::font(), theme::WARNING, m.left() - b.right() - 24.0);
            ui.painter().galley(pos2(m.left() - 12.0 - g.size().x, m.center().y - g.size().y * 0.5), g, theme::WARNING);
        }
        if on && (make.clicked() || enter) {
            let p = self.start.params(app);
            if app.make_asset(p).is_some() {
                self.start = Start { state: self.start.state.take(), ..Default::default() };
            }
        }
    }
    /// Five choices, all with a sensible value already.
    fn choices(&mut self, ui: &mut Ui, r: Rect) -> f32 {
        let gap = 10.0;
        // in a narrow window they take two rows
        let columns = if r.width() < 520.0 { 3 } else { 5 };
        let w = (r.width() - gap * (columns - 1) as f32) / columns as f32;
        let place = |k: usize| {
            let at = r.min + vec2((k % columns) as f32 * (w + gap), (k / columns) as f32 * 50.0);
            (at, Rect::from_min_size(at + vec2(0.0, 17.0), vec2(w, 24.0)))
        };
        let head = |ui: &Ui, k: usize, t: &str| _ = label(ui, place(k).0, Align2::LEFT_TOP, t, FontId::proportional(11.0), theme::TEXT_DIM);
        let guess = genga_ops::domains::asset_guess(&self.start.said());
        let id = Id::unique("assets-choice");

        head(ui, 0, "What it is");
        let own = guess.as_ref().map_or("Automatic".to_string(), |g| format!("Auto: {}", kind_name(&g.1)));
        let options: Vec<(String, String)> = std::iter::once(("auto".to_string(), own)).chain(KINDS.iter().map(|k| (k.0.to_string(), k.1.to_string()))).collect();
        if let Some(v) = fields::choice(ui, id.with(0), place(0).1, self.start.kind.unwrap_or("auto"), &options, "What It Is", None).value {
            self.start.kind = KINDS.iter().find(|k| k.0 == v).map(|k| k.0);
        }

        head(ui, 1, "Height");
        let usual = guess.as_ref().map(|g| g.2 as f64).or(self.start.kind.map(usual_height));
        let spec = meta::Spec::parse("0.01..500 m .2", "");
        match (self.start.height.or(usual), self.start.height.is_some()) {
            (Some(h), own) => {
                let e = fields::number(ui, id.with(1), place(1).1, h, &fields::Number::new("Height", &spec));
                if let Some(v) = e.value {
                    self.start.height = Some(v);
                }
                e.response.on_hover_text(if own { "Ground to top" } else { "Ground to top. This is usual for such a thing" });
            }
            (None, _) => {
                if fields::button_at(ui, id.with("1n"), place(1).1, None, "Usual", false, theme::ROUND.into()).on_hover_text("What is usual for the thing. Click to say it").clicked() {
                    self.start.height = Some(1.0);
                }
            }
        }

        head(ui, 2, "Triangles");
        let spec = meta::Spec::parse("200..300000 /50 .0", "");
        let e = fields::number(ui, id.with(2), place(2).1, self.start.faces.unwrap_or(FACES), &fields::Number { whole: true, ..fields::Number::new("Triangles", &spec) });
        if let Some(v) = e.value {
            self.start.faces = Some(v);
        }
        e.response.on_hover_text("At most. 12,000 for a figure, 2,000 for a small prop");

        head(ui, 3, "Look");
        let two = |a: (&str, &str), b: (&str, &str)| vec![(a.0.to_string(), a.1.to_string()), (b.0.to_string(), b.1.to_string())];
        if let Some(v) = fields::choice_row(ui, id.with(3), place(3).1, if self.start.toon { "toon" } else { "normal" }, &two(("normal", "Normal"), ("toon", "Toon")), "Look").value {
            self.start.toon = v == "toon";
        }

        head(ui, 4, "Moves");
        if self.start.kind.or(guess.as_ref().map(|g| &*g.1)) == Some("object") {
            // a prop stands still
            let r = place(4).1;
            ui.painter().rect_filled(r, theme::ROUND, theme::FIELD.gamma_multiply(0.5));
            label(ui, pos2(r.left() + 7.0, r.center().y), Align2::LEFT_CENTER, "Not needed", theme::font(), theme::TEXT_DIM);
            return r.bottom();
        }
        let now = match self.start.moves { Moves::Usual => "usual", Moves::Few => "few", Moves::None => "none" };
        let options: Vec<(String, String)> = [("usual", "All usual ones"), ("few", "Idle and walk"), ("none", "None")].map(|x| (x.0.to_string(), x.1.to_string())).to_vec();
        if let Some(v) = fields::choice(ui, id.with(4), place(4).1, now, &options, "Moves", None).value {
            self.start.moves = match &*v { "few" => Moves::Few, "none" => Moves::None, _ => Moves::Usual };
        }
        place(4).1.bottom()
    }
    /// What is missing on this computer, and what works without it.
    fn first_use(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        // a download or its end
        if let Some(j) = app.agent.jobs.iter().find(|j| j.asset.as_ref().is_some_and(|a| a.folder.as_os_str().is_empty())) {
            let bar = Rect::from_min_size(r.min + vec2(0.0, 4.0), vec2(r.width() - 90.0, 6.0));
            ui.painter().rect_filled(bar, 3.0, theme::FIELD);
            ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * j.done.clamp(0.0, 1.0)), 3.0, theme::ACCENT);
            label(ui, bar.left_bottom() + vec2(0.0, 8.0), Align2::LEFT_TOP, if j.now.is_empty() { "Starting the download" } else { &j.now }, theme::font(), theme::TEXT_DIM);
            let job = j.job;
            if fields::button_at(ui, Id::unique("assets-stop-load"), Rect::from_min_size(pos2(bar.right() + 14.0, r.top() - 4.0), vec2(76.0, 24.0)), Some(Icon::Stop), "Stop", false, 5.0.into()).clicked() {
                app.stop_agent_job(job);
            }
            self.start.state = self.start.state.take().filter(|_| false);
            return;
        }
        let Some(s) = &self.start.state else { return };
        let (text, button) = match (&s.card, &s.download) {
            (Err(e), _) => (format!("{}. Ready-made things work without it.", e.trim_end_matches('.')), "Show Them"),
            (_, Some(d)) => (format!("Before the first one, the generators have to be downloaded: {d}. They run on this computer, nothing is sent anywhere."), "Download"),
            _ => {
                // all is here: only the licences stay within reach
                let mut c = ui.new_child(egui::UiBuilder::new().scope_id(Id::unique("assets-licences")).max_rect(r));
                if c.link(egui::RichText::new(if self.start.listed { "Hide the licences" } else { "Licences of the generators" }).small().color(theme::TEXT_DIM)).clicked() {
                    self.start.listed = !self.start.listed;
                }
                if self.start.listed {
                    licences(&mut c, &s.files);
                }
                return;
            }
        };
        let mut c = ui.new_child(egui::UiBuilder::new().scope_id(Id::unique("assets-first")).max_rect(r));
        let mut go = false;
        c.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let w = ui.available_width() - 230.0;
            ui.allocate_ui(vec2(w, 34.0), |ui| ui.add(egui::Label::new(egui::RichText::new(text).color(theme::TEXT)).wrap()));
            go = widgets::button(ui, None, button).clicked();
            if button == "Download" {
                if ui.link(if self.start.listed { "Hide the list" } else { "Files and licences" }).clicked() {
                    self.start.listed = !self.start.listed;
                }
            }
        });
        if go && button == "Download" {
            app.download("Downloading the generators", json!({ "for": "asset", "confirm": true }));
        } else if go {
            self.face = Face::Ready;
        }
        if self.start.listed && button == "Download" {
            licences(&mut c, &self.start.state.as_ref().unwrap().files);
        }
    }
}
/// What is loaded from where, and whose terms apply.
fn licences(ui: &mut Ui, files: &[Value]) {
    ui.add_space(6.0);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for f in files {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{}, {}", f["what"].as_str().unwrap_or_default(), f["size"].as_str().unwrap_or_default())).color(theme::TEXT));
                // "..., see https://..."
                let l = f["licence"].as_str().unwrap_or_default();
                let (text, link) = l.split_once(", see http").map_or((l, None), |(t, u)| (t, Some(format!("http{u}"))));
                ui.label(egui::RichText::new(text).color(theme::TEXT_DIM));
                if let Some(u) = link {
                    ui.hyperlink_to("Read it", u);
                }
            });
        }
    });
}
fn usual_height(kind: &str) -> f64 {
    genga_ops::domains::asset_height(kind).unwrap_or(1.0) as f64
}
/// A path to a picture in pasted text; Windows paths as well.
fn picture_in(t: &str) -> Option<PathBuf> {
    let t = t.trim().trim_matches('"');
    let t = t.strip_prefix("file://").unwrap_or(t);
    if t.contains('\n') || t.len() > 1000 {
        return None;
    }
    let p = files::to_linux(t);
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    (PICTURES.contains(&&*ext) && p.is_file()).then_some(p)
}
/// The picture on the clipboard, written to a file: on Windows through its own program, for the window of a
/// Linux program sees only text there.
fn clipboard_picture(dir: &Path) -> std::result::Result<Option<PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let to = dir.join(format!("pasted_{stamp}.png"));
    let run = |program: &str, args: &[&str]| std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).output().ok().filter(|o| o.status.success() && !o.stdout.is_empty()).map(|o| o.stdout);
    let wsl = std::fs::read_to_string("/proc/version").is_ok_and(|v| v.to_lowercase().contains("microsoft"));
    let bytes = if wsl {
        // base64, because the console would change raw bytes
        let script = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $i=[Windows.Forms.Clipboard]::GetImage(); if($i){$m=New-Object IO.MemoryStream; $i.Save($m,[Drawing.Imaging.ImageFormat]::Png); [Convert]::ToBase64String($m.ToArray())}";
        run("powershell.exe", &["-NoProfile", "-STA", "-Command", script]).and_then(|b| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, String::from_utf8_lossy(&b).trim()).ok())
    } else {
        run("wl-paste", &["--type", "image/png"]).or_else(|| run("xclip", &["-selection", "clipboard", "-t", "image/png", "-o"]))
    };
    let Some(b) = bytes else { return Ok(None) };
    std::fs::write(&to, b).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(Some(to))
}
