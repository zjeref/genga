//! A console that remembers, and an editor for scripts. Both use the one Python of the window.

use crate::{app::MessageKind, fields, icons::Icon, widgets::{button, icon_button, icon_group, menu, menu_item, menu_line, menu_title, right}, *};
use egui::{Color32, Id, Key, Modifiers, Rect, Role, Sense, Ui, WidgetInfo, pos2, text::{CCursor, CCursorRange, LayoutJob, TextFormat}, vec2};
use std::{collections::VecDeque, path::{Path, PathBuf}};

/// Open scripts and what the console says: shared by all Python areas, so nothing is lost when an
/// area shows something else.
pub struct Scripts {
    files: Vec<Script>,
    at: usize,
    out: VecDeque<(Say, String)>,
    history: Vec<String>,
}
struct Script {
    name: String,
    path: Option<PathBuf>,
    text: String,
    /// as on disk
    saved: String,
    /// line of the last error, from 1
    bad: Option<usize>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Say {
    Input,
    Print,
    Value,
    Error,
}
const FIRST: &str = "import bpy\n\n# Alt+P runs the script\nfor i in range(5):\n    bpy.ops.mesh.primitive_cube_add(size=0.5, location=(i - 2, 0, 0.25))\n";
const EXAMPLES: [(&str, &str); 4] = [
    ("Ring of Cubes", "import bpy\nfrom math import cos, sin, tau\n\ncount = 12\nfor i in range(count):\n    a = i / count * tau\n    bpy.ops.mesh.primitive_cube_add(size=0.6, location=(cos(a) * 3, sin(a) * 3, 0.3), rotation=(0, 0, a))\n"),
    ("Move with Keyframes", "import bpy\n\nob = bpy.context.object\nfor frame, x in ((1, -3), (40, 3), (80, -3)):\n    ob.location.x = x\n    ob.keyframe_insert(\"location\", frame=frame)\n"),
    ("New Material", "import bpy\n\nmat = bpy.data.materials.new(\"Gold\")\nmat.use_nodes = True\nbsdf = mat.node_tree.nodes[\"Principled BSDF\"]\nbsdf.inputs[\"Base Color\"].default_value = (1.0, 0.76, 0.33, 1)\nbsdf.inputs[\"Metallic\"].default_value = 1.0\nbsdf.inputs[\"Roughness\"].default_value = 0.2\nbpy.context.object.data.materials.append(mat)\n"),
    ("Rename Everything", "import bpy\n\nfor i, ob in enumerate(sorted(bpy.data.objects, key=lambda o: o.type)):\n    ob.name = f\"{ob.type.title()}_{i:03}\"\n    print(ob.name)\n"),
];
impl Default for Scripts {
    fn default() -> Self {
        Scripts { files: vec![Script { name: "Script".into(), path: None, text: FIRST.into(), saved: FIRST.into(), bad: None }], at: 0, out: VecDeque::new(), history: vec![] }
    }
}
impl Scripts {
    fn say(&mut self, kind: Say, text: &str) {
        for l in text.trim_end_matches('\n').split('\n') {
            self.out.push_back((kind, l.trim_end_matches('\r').to_string()));
        }
        while self.out.len() > 3000 {
            self.out.pop_front();
        }
    }
    fn add(&mut self, name: &str, path: Option<PathBuf>, text: String) {
        let name = genga_core::unique_name(name, |n| self.files.iter().any(|f| f.name == n));
        self.files.push(Script { name, saved: if path.is_some() { text.clone() } else { String::new() }, path, text, bad: None });
        self.at = self.files.len() - 1;
    }
}
impl App {
    /// Open a script in the editor.
    pub fn open_script(&mut self, p: &Path) {
        if let Some(i) = self.scripts.files.iter().position(|f| f.path.as_deref() == Some(p)) {
            self.scripts.at = i;
            return;
        }
        match std::fs::read(p) {
            Ok(b) => self.scripts.add(&files::name_of(p), Some(p.into()), String::from_utf8_lossy(&b).replace("\r\n", "\n").replace('\t', "    ")),
            Err(e) => self.say(MessageKind::Error, format!("{}: {e}", p.display())),
        }
    }
    /// Save the script in the editor.
    pub fn save_script(&mut self, p: &Path) {
        let f = &mut self.scripts.files[self.scripts.at];
        match std::fs::write(p, &f.text) {
            Ok(()) => {
                (f.path, f.name, f.saved) = (Some(p.into()), files::name_of(p), f.text.clone());
                self.say(MessageKind::Info, format!("Saved {}", files::name_of(p)));
            }
            Err(e) => self.say(MessageKind::Error, format!("{}: {e}", p.display())),
        }
    }
    /// Run Python code; everything it changes is one undo step.
    fn run_python(&mut self, code: &str, file: Option<&str>, label: &str) -> genga_py::Output {
        self.finish_edit();
        let depth = self.session.undo_depth();
        let o = self.python.run(&mut self.session, code, file, &[]);
        if self.session.undo_depth() > depth {
            self.session.squash_undo(depth, label);
            self.adjust = None;
        }
        o
    }
}

// ---------------------------------------------------------------- colours

const WORDS: &[&str] = &["False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "match", "case"];
const KNOWN: &[&str] = &["abs", "all", "any", "bool", "dict", "dir", "enumerate", "float", "int", "len", "list", "map", "max", "min", "open", "print", "range", "repr", "reversed", "round", "set", "sorted", "str", "sum", "super", "tuple", "type", "zip", "self", "bpy", "mathutils", "bmesh"];
/// Pieces of a script with their colours.
fn tokens(s: &str) -> Vec<(std::ops::Range<usize>, Color32)> {
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    let (word, known, string, comment, number, name, plain) = (c(0xd9, 0x7e, 0xb8), c(0x7f, 0xb8, 0xe6), c(0xb5, 0xc9, 0x7a), c(0x7d, 0x86, 0x80), c(0xe0, 0xa8, 0x6a), c(0xe8, 0xd5, 0x8c), theme::TEXT);
    let b = s.as_bytes();
    let mut out: Vec<(std::ops::Range<usize>, Color32)> = vec![];
    let mut i = 0;
    let mut after_def = false;
    let is_word = |x: u8| x.is_ascii_alphanumeric() || x == b'_' || x >= 0x80;
    while i < b.len() {
        let from = i;
        let color = match b[i] {
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                comment
            }
            q @ (b'"' | b'\'') => {
                let long = b[i..].starts_with(&[q, q, q]);
                i += if long { 3 } else { 1 };
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                    } else if long && b[i..].starts_with(&[q, q, q]) {
                        i += 3;
                        break;
                    } else if !long && (b[i] == q || b[i] == b'\n') {
                        i += (b[i] == q) as usize;
                        break;
                    } else {
                        i += 1;
                    }
                }
                i = i.min(b.len());
                // never inside a letter of several bytes
                while !s.is_char_boundary(i) {
                    i += 1;
                }
                string
            }
            b'0'..=b'9' => {
                while i < b.len() && (is_word(b[i]) || b[i] == b'.') {
                    i += 1;
                }
                number
            }
            b'@' => {
                i += 1;
                while i < b.len() && (is_word(b[i]) || b[i] == b'.') {
                    i += 1;
                }
                name
            }
            x if is_word(x) => {
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                let w = &s[from..i];
                let prefix = matches!(w, "f" | "r" | "b" | "rf" | "fr" | "rb" | "br" | "u") && i < b.len() && (b[i] == b'"' || b[i] == b'\'');
                let col = if after_def { name } else if WORDS.contains(&w) { word } else if prefix { string } else if KNOWN.contains(&w) && (from == 0 || b[from - 1] != b'.') { known } else { plain };
                after_def = w == "def" || w == "class";
                col
            }
            x => {
                i += 1;
                if !x.is_ascii_whitespace() {
                    after_def = false;
                }
                plain
            }
        };
        match out.last_mut() {
            Some(l) if l.1 == color => l.0.end = i,
            _ => out.push((from..i, color)),
        }
    }
    out
}
fn colored(s: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut end = 0;
    for (r, color) in tokens(s) {
        end = r.end;
        job.append(&s[r], 0.0, TextFormat { font_id: theme::mono(), color, line_height: Some(17.0), ..Default::default() });
    }
    if end < s.len() || s.is_empty() {
        job.append(&s[end..], 0.0, TextFormat::simple(theme::mono(), theme::TEXT));
    }
    job
}
#[derive(Default)]
struct Color;
impl egui::cache::ComputerMut<&str, LayoutJob> for Color {
    fn compute(&mut self, s: &str) -> LayoutJob {
        colored(s)
    }
}
type Colors = egui::cache::FrameCache<LayoutJob, Color>;
fn layout_code(ui: &Ui, t: &dyn egui::TextBuffer, _: f32) -> std::sync::Arc<egui::Galley> {
    let job = ui.memory_mut(|m| m.caches.cache::<Colors>().get(t.as_str()).clone());
    ui.fonts_mut(|f| f.layout_job(job))
}

// ---------------------------------------------------------------- typing

/// Where the last word begins that can be completed, with the part before its last dot.
fn word_at_end(s: &str) -> (usize, String) {
    let start = s.char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']' | '"' | '\'')).last().map_or(s.len(), |c| c.0);
    let word = &s[start..];
    match word.rfind('.') {
        Some(d) => (start + d + 1, word[..d].to_string()),
        None => (start, String::new()),
    }
}
/// What may follow, with a short explanation where there is one.
fn completions(app: &mut App, line: &str) -> (usize, Vec<(String, String)>) {
    let (at, owner) = word_at_end(line);
    let begun = &line[at..];
    let mut out: Vec<(String, String)> = vec![];
    if let Some(group) = owner.strip_prefix("bpy.ops").filter(|g| g.is_empty() || g.starts_with('.')) {
        // operators come with their help
        for d in genga_ops::registry().iter() {
            let Some((g, n)) = d.name.split_once('.') else { continue };
            if group.is_empty() {
                if !out.iter().any(|o| o.0 == g) {
                    out.push((g.into(), "operators".into()));
                }
            } else if g == &group[1..] {
                out.push((format!("{n}("), d.summary().into()));
            }
        }
    }
    if out.is_empty() || !owner.is_empty() {
        // names only: nothing with a call in it is ever run by typing
        let code = if owner.is_empty() { "dir()".to_string() } else { format!("dir({owner})") };
        let o = app.python.run(&mut app.session, &code, None, &[]);
        if let Some(v) = o.value.filter(|_| o.error.is_none()) {
            for n in v.split(['\'', '"']).skip(1).step_by(2) {
                if !out.iter().any(|x| x.0.trim_end_matches('(') == n) {
                    out.push((n.into(), String::new()));
                }
            }
        }
        if owner.is_empty() {
            for w in WORDS.iter().chain(KNOWN) {
                if !out.iter().any(|o| o.0 == *w) {
                    out.push((w.to_string(), String::new()));
                }
            }
        }
    }
    out.retain(|o| o.0.starts_with(begun) && o.0.trim_end_matches('(') != begun && (begun.starts_with('_') || !o.0.starts_with('_')));
    out.sort();
    (at, out)
}
/// Does Python wait for more lines after this?
fn unfinished(s: &str) -> bool {
    let mut open = 0i32;
    for (r, _) in tokens(s) {
        let t = &s[r];
        if !t.starts_with(['"', '\'', '#']) {
            open += t.matches(['(', '[', '{']).count() as i32 - t.matches([')', ']', '}']).count() as i32;
        }
    }
    let last = s.lines().last().unwrap_or("");
    open > 0 || s.trim_end().ends_with([':', '\\']) || s.contains('\n') && last.starts_with([' ', '\t']) && !last.trim().is_empty()
}
/// Spaces at the start of the line before `at` (in letters), one step more after a colon.
fn indent_for(text: &str, at: usize) -> String {
    let before: String = text.chars().take(at).collect();
    let line = before.trim_end_matches('\n').rsplit('\n').next().unwrap_or("");
    let n = line.len() - line.trim_start_matches(' ').len();
    " ".repeat(n + if line.trim_end().ends_with(':') { 4 } else { 0 })
}
/// The line of the script an error message is about.
fn error_line(e: &str) -> Option<usize> {
    let i = e.rfind("line ")?;
    e[i + 5..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Console,
    Script,
    Both,
}
pub struct PythonConsole {
    view: View,
    line: String,
    /// lines of a block that is not finished
    block: String,
    /// place in the history while going through it
    back: Option<usize>,
    found: (usize, Vec<(String, String)>),
    pick: usize,
    /// text the completions were made for
    seen: String,
    focus: bool,
    height: f32,
}
impl Default for PythonConsole {
    fn default() -> Self {
        PythonConsole { view: View::Console, line: String::new(), block: String::new(), back: None, found: (0, vec![]), pick: 0, seen: String::new(), focus: false, height: 0.0 }
    }
}
impl PythonConsole {
    fn run_script(&mut self, app: &mut App) {
        let f = &app.scripts.files[app.scripts.at];
        let (text, name, path) = (f.text.clone(), f.name.clone(), f.path.as_ref().map(|p| p.display().to_string()).unwrap_or(f.name.clone()));
        let start = std::time::Instant::now();
        let o = app.run_python(&text, Some(&path), &format!("Run {name}"));
        let s = &mut app.scripts;
        s.say(Say::Input, &format!("# run {name}"));
        if !o.stdout.is_empty() {
            s.say(Say::Print, &o.stdout);
        }
        if let Some(v) = &o.value {
            s.say(Say::Value, v);
        }
        s.files[s.at].bad = o.error.as_deref().and_then(error_line);
        app.note("python", json!({ "code": text, "file": path }), "You", o.error.clone());
        match o.error {
            Some(e) => {
                app.scripts.say(Say::Error, &e);
                let last = e.trim().lines().last().unwrap_or("error").to_string();
                app.say(MessageKind::Error, format!("{name}: {last}"));
            }
            None => app.say(MessageKind::Info, format!("{name} finished in {}", jobs::time(start.elapsed().as_secs_f32()))),
        }
    }
    fn enter(&mut self, app: &mut App) {
        let line = std::mem::take(&mut self.line);
        self.found.1.clear();
        self.back = None;
        app.scripts.say(Say::Input, &format!("{} {line}", if self.block.is_empty() { ">>>" } else { "..." }));
        if !line.trim().is_empty() && app.scripts.history.last() != Some(&line) {
            app.scripts.history.push(line.clone());
        }
        let ends = line.trim().is_empty() && !self.block.is_empty();
        if !self.block.is_empty() {
            self.block.push('\n');
        }
        self.block.push_str(&line);
        if !ends && unfinished(&self.block) {
            // the next line starts where this one did
            self.line = indent_for(&(self.block.clone() + "\n"), usize::MAX);
            return;
        }
        let code = std::mem::take(&mut self.block);
        if code.trim().is_empty() {
            return;
        }
        let o = app.run_python(&code, None, "Python Console");
        if !o.stdout.is_empty() {
            app.scripts.say(Say::Print, &o.stdout);
        }
        if let Some(v) = o.value.as_ref().filter(|v| *v != "None") {
            app.scripts.say(Say::Value, v);
        }
        if let Some(e) = &o.error {
            app.scripts.say(Say::Error, e);
        }
        app.note("python", json!({ "code": code }), "You", o.error);
    }
    fn console(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, theme::WELL);
        let id = Id::unique(("python-input", app.area));
        let row = 18.0;
        // ---- input at the bottom
        let input = r.with_min_y((r.bottom() - 28.0).max(r.top()));
        p.rect_filled(input, 0.0, theme::FIELD);
        p.hline(input.x_range(), input.top(), egui::Stroke::new(1.0, theme::LINE));
        p.text(input.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, if self.block.is_empty() { ">>>" } else { "..." }, theme::mono(), theme::ACCENT);
        let line = Rect::from_center_size(pos2(input.center().x + 18.0, input.center().y), vec2(input.width() - 48.0, 16.0));
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let typing = ui.memory(|m| m.has_focus(id));
        let mut set: Option<String> = None;
        if typing {
            let open = !self.found.1.is_empty();
            let (tab, up, down, esc, clear) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), open && i.consume_key(Modifiers::NONE, Key::Escape), i.consume_key(Modifiers::COMMAND, Key::L)));
            if clear {
                app.scripts.out.clear();
            }
            if esc {
                self.found.1.clear();
            }
            if tab {
                if self.line.trim().is_empty() {
                    set = Some(format!("{}    ", self.line));
                } else if let Some((n, _)) = self.found.1.get(self.pick) {
                    set = Some(format!("{}{n}", &self.line[..self.found.0]));
                }
            }
            if (up || down) && open {
                let n = self.found.1.len();
                self.pick = (self.pick + if up { n - 1 } else { 1 }) % n;
            } else if up || down {
                let h = &app.scripts.history;
                let at = match (self.back, up) {
                    (None, true) => h.len().checked_sub(1),
                    (Some(i), true) => Some(i.saturating_sub(1)),
                    (Some(i), false) if i + 1 < h.len() => Some(i + 1),
                    _ => None,
                };
                self.back = at;
                set = Some(at.and_then(|i| h.get(i).cloned()).unwrap_or_default());
                self.seen = set.clone().unwrap_or_default();
            }
        }
        if let Some(s) = set {
            self.line = s;
            let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(self.line.chars().count()))));
            egui::TextEdit::store_state(ui.ctx(), id, st);
        }
        let resp = ui.put(line, egui::TextEdit::singleline(&mut self.line).id(id).frame(egui::Frame::NONE.inner_margin(vec2(0.0, 0.0))).desired_width(line.width()).layouter(&mut layout_code).hint_text(egui::RichText::new("type Python here").font(theme::mono()).color(theme::TEXT_DIM)).lock_focus(true)).accessible_name("Python Input");
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.enter(app);
            self.focus = true;
            ui.ctx().request_repaint();
        }
        if self.line != self.seen {
            self.seen = self.line.clone();
            self.pick = 0;
            let worth = self.line.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '_'));
            self.found = if worth && typing { completions(app, &self.line) } else { (0, vec![]) };
        }
        // ---- what was said
        let log = r.with_max_y(input.top());
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt("console").max_rect(log.shrink2(vec2(8.0, 4.0))));
        u.set_clip_rect(log.intersect(ui.clip_rect()));
        u.spacing_mut().item_spacing.y = 0.0;
        let n = app.scripts.out.len();
        egui::ScrollArea::both().id_salt("console").auto_shrink(false).stick_to_bottom(true).show_rows(&mut u, row, n, |ui, range| {
            for i in range {
                let (k, t) = &app.scripts.out[i];
                let c = match k {
                    Say::Input => Color32::from_rgb(0x8f, 0xb2, 0xe8),
                    Say::Print => theme::TEXT,
                    Say::Value => Color32::from_rgb(0xb5, 0xc9, 0x7a),
                    Say::Error => Color32::from_rgb(0xff, 0x8a, 0x80),
                };
                let g = ui.painter().layout_no_wrap(t.clone(), theme::mono(), c);
                let (id, r) = ui.allocate_space(vec2(g.size().x.max(20.0), row));
                let resp = ui.interact(r.with_max_x(log.right()), id, Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, if t.is_empty() { "Empty Line" } else { t }));
                if resp.hovered() {
                    ui.painter().rect_filled(r.with_min_x(log.left()).with_max_x(log.right()), 0.0, Color32::from_white_alpha(8));
                }
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, c);
                resp.context_menu(|ui| {
                    ui.set_min_width(150.0);
                    if menu_item(ui, Some(Icon::Copy), "Copy Line", "").clicked() {
                        ui.ctx().copy_text(t.trim_start_matches([' ', '>', '.']).into());
                    }
                    if menu_item(ui, Some(Icon::Copy), "Copy Everything", "").clicked() {
                        ui.ctx().copy_text(app.scripts.out.iter().map(|l| &*l.1).collect::<Vec<_>>().join("\n"));
                    }
                });
            }
        });
        if n == 0 {
            p.text(log.left_top() + vec2(9.0, 8.0), egui::Align2::LEFT_TOP, "Python. Variables stay between lines; Up brings earlier lines back, Tab completes.", theme::font(), theme::TEXT_DIM);
        }
        // ---- completions above the input
        if typing && !self.found.1.is_empty() {
            let show = self.found.1.len().min(10);
            let first = self.pick.saturating_sub(show - 1).min(self.found.1.len() - show);
            let lines: Vec<_> = self.found.1[first..first + show].iter().map(|(n, d)| (p.layout_no_wrap(n.clone(), theme::mono(), theme::TEXT), p.layout_no_wrap(d.chars().take(70).collect(), theme::font(), theme::TEXT_DIM))).collect();
            let a = lines.iter().map(|l| l.0.size().x).fold(60.0, f32::max);
            let b = lines.iter().map(|l| l.1.size().x).fold(0.0, f32::max);
            let before = p.layout_no_wrap(self.line[..self.found.0].into(), theme::mono(), theme::TEXT).size().x;
            let size = vec2(a + b + if b > 0.0 { 34.0 } else { 16.0 }, show as f32 * 20.0 + 6.0);
            let x = (line.left() + before - 8.0).min(r.right() - size.x - 4.0).max(r.left() + 2.0);
            let bx = Rect::from_min_size(pos2(x, input.top() - size.y - 2.0), size);
            let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, id.with("found")));
            top.rect(bx, 5.0, theme::MENU, egui::Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
            for (i, (n, d)) in lines.into_iter().enumerate() {
                let l = Rect::from_min_size(bx.min + vec2(3.0, 3.0 + i as f32 * 20.0), vec2(bx.width() - 6.0, 20.0));
                if first + i == self.pick {
                    top.rect_filled(l, 3.0, theme::ACCENT);
                }
                top.galley(pos2(l.left() + 5.0, l.center().y - n.size().y / 2.0), n, theme::TEXT);
                top.galley(pos2(l.left() + a + 18.0, l.center().y - d.size().y / 2.0), d, theme::TEXT);
            }
        }
        // a click anywhere starts typing
        if ui.input(|i| i.pointer.primary_clicked()) && ui.rect_contains_pointer(log) && !resp.has_focus() {
            self.focus = true;
        }
    }
    fn script(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        ui.painter().rect_filled(r, 0.0, theme::WELL);
        let at = app.scripts.at;
        let id = Id::unique(("python-script", at));
        let f = &mut app.scripts.files[at];
        let digits = f.text.lines().count().max(1).to_string().len().max(2);
        let gutter = digits as f32 * 7.5 + 18.0;
        ui.painter().rect_filled(r.with_max_x(r.left() + gutter - 6.0), 0.0, theme::GAP);
        let before = f.text.clone();
        let enter = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.command);
        let mut u = ui.new_child(egui::UiBuilder::new().id_salt(("script", at)).max_rect(r));
        u.set_clip_rect(r.intersect(ui.clip_rect()));
        egui::ScrollArea::both().id_salt(("script", at)).auto_shrink(false).show(&mut u, |ui| {
            let out = egui::TextEdit::multiline(&mut f.text).id(id).frame(egui::Frame::NONE.inner_margin(egui::Margin { left: gutter as i8, right: 8, top: 6, bottom: 60 })).desired_width(f32::INFINITY).desired_rows(((r.height() - 70.0) / 17.0).max(4.0) as usize).layouter(&mut layout_code).lock_focus(true).show(ui);
            out.response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Script"));
            // line numbers stay at the left while the text scrolls sideways
            let p = ui.painter();
            let view = ui.clip_rect();
            let mut n = 1;
            let mut fresh = true;
            for row in &out.galley.rows {
                let y = out.galley_pos.y + row.pos.y;
                if fresh && y > view.top() - 20.0 && y < view.bottom() {
                    let bad = f.bad == Some(n);
                    if bad {
                        p.rect_filled(Rect::from_x_y_ranges(view.x_range(), y..=y + row.size.y), 0.0, Color32::from_rgba_unmultiplied(0xe0, 0x4b, 0x4b, 40));
                    }
                    p.text(pos2(view.left() + gutter - 12.0, y + row.size.y / 2.0), egui::Align2::RIGHT_CENTER, n.to_string(), theme::mono(), if bad { theme::ERROR } else { Color32::from_gray(0x70) });
                }
                fresh = row.ends_with_newline;
                n += fresh as usize;
            }
            // Tab is four spaces, Enter keeps the indentation
            let mut cursor = out.cursor_range.map(|c| c.primary.index);
            if f.text.contains('\t') {
                let tabs = f.text.chars().take(cursor.map_or(0, usize::from)).filter(|c| *c == '\t').count();
                f.text = f.text.replace('\t', "    ");
                cursor = cursor.map(|c| c + tabs * 3);
            } else if enter && f.text.len() == before.len() + 1 {
                if let Some(c) = cursor {
                    let ind = indent_for(&f.text, usize::from(c));
                    if !ind.is_empty() {
                        let byte = f.text.char_indices().nth(usize::from(c)).map_or(f.text.len(), |x| x.0);
                        f.text.insert_str(byte, &ind);
                        cursor = Some(c + ind.len());
                    }
                }
            }
            if let (true, Some(c)) = (cursor != out.cursor_range.map(|c| c.primary.index), cursor) {
                let mut st = out.state;
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(usize::from(c)))));
                st.store(ui.ctx(), id);
            }
        });
        if f.text != before {
            f.bad = None;
        }
    }
}

impl Editor for PythonConsole {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(v) = icon_group(ui, self.view, &[(View::Console, Icon::Python, "Console"), (View::Script, Icon::File, "Script Editor"), (View::Both, Icon::SplitH, "Script and Console")]) {
            self.view = v;
        }
        if self.view == View::Console {
            right(ui, |ui| {
                if icon_button(ui, Icon::Trash, "Clear Console").clicked() {
                    app.scripts.out.clear();
                }
            });
            return;
        }
        let mut act = "";
        let mut example = None;
        menu(ui, "Text", |ui| {
            ui.set_min_width(170.0);
            for (i, l, a) in [(Icon::FileNew, "New Script", "new"), (Icon::Folder, "Open Script…", "open"), (Icon::Save, "Save Script", "save"), (Icon::Save, "Save Script As…", "save_as"), (Icon::Close, "Close Script", "close")] {
                if menu_item(ui, Some(i), l, "").clicked() {
                    act = a;
                }
            }
            menu_line(ui);
            menu_title(ui, "Examples");
            for (n, t) in EXAMPLES {
                if menu_item(ui, None, n, "").clicked() {
                    example = Some((n, t));
                }
            }
        });
        let options: Vec<(String, String)> = app.scripts.files.iter().enumerate().map(|(i, f)| (i.to_string(), format!("{}{}", f.name, if f.text != f.saved { " •" } else { "" }))).collect();
        let (id, r) = ui.allocate_space(vec2(150.0, theme::ROW));
        if let Some(v) = fields::choice(ui, id, r, &app.scripts.at.to_string(), &options, "Open Scripts", None).value {
            app.scripts.at = v.parse().unwrap_or(0);
        }
        if button(ui, Some(Icon::Play), "Run Script").on_hover_text("Alt+P. Everything the script changes is one undo step").clicked() {
            self.run_script(app);
        }
        if let Some((n, t)) = example {
            app.scripts.add(n, None, t.into());
            app.scripts.files.last_mut().unwrap().saved = t.into();
        }
        match act {
            "new" => app.scripts.add("Script", None, "import bpy\n\n".into()),
            "open" => app.open_dialog(files::FileFor::OpenScript),
            "save" => match app.scripts.files[app.scripts.at].path.clone() {
                Some(p) => app.save_script(&p),
                None => app.open_dialog(files::FileFor::SaveScript),
            },
            "save_as" => app.open_dialog(files::FileFor::SaveScript),
            "close" => {
                let s = &mut app.scripts;
                s.files.remove(s.at);
                if s.files.is_empty() {
                    *s = Scripts { out: std::mem::take(&mut s.out), history: std::mem::take(&mut s.history), ..Default::default() };
                }
                s.at = s.at.min(s.files.len() - 1);
            }
            _ => {}
        }
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let r = ui.max_rect();
        self.height = r.height();
        match self.view {
            View::Console => self.console(ui, app, r),
            View::Script => self.script(ui, app, r),
            View::Both => {
                let (a, b) = r.split_top_bottom_at_fraction(0.66);
                self.script(ui, app, a);
                ui.painter().rect_filled(b.with_max_y(b.top() + 3.0), 0.0, theme::GAP);
                self.console(ui, app, b.with_min_y(b.top() + 3.0));
            }
        }
    }
    fn command(&mut self, id: &str, app: &mut App) -> bool {
        match id {
            "python.run" => self.run_script(app),
            "python.clear" => app.scripts.out.clear(),
            _ => return false,
        }
        true
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        match self.view {
            View::Script => vec![("Alt P", "Run Script".into()), ("Tab", "Indent".into())],
            _ => vec![("Enter", "Run Line".into()), ("Up", "Earlier Lines".into()), ("Tab", "Complete".into()), ("Alt P", "Run Script".into())],
        }
    }
    fn save(&self) -> Value {
        json!({ "view": match self.view { View::Console => "console", View::Script => "script", View::Both => "both" } })
    }
    fn load(&mut self, v: &Value) {
        self.view = match v["view"].as_str() {
            Some("script") => View::Script,
            Some("both") => View::Both,
            Some(_) => View::Console,
            None => self.view,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_cover_everything() {
        for s in [FIRST, "x = 'é", "s = '''a\nb''' # done ü\n", "@dec\ndef f(x): return f\"{x}\\", "日本 = \"\\", ""] {
            let t = tokens(s);
            let mut at = 0;
            for (r, _) in &t {
                assert_eq!(r.start, at, "{s:?}");
                assert!(s.is_char_boundary(r.end), "{s:?}");
                at = r.end;
            }
            assert_eq!(at, s.len(), "{s:?}");
            assert_eq!(colored(s).text, s);
        }
    }
    #[test]
    fn typing_help() {
        assert_eq!(word_at_end("x = bpy.data.obj"), (13, "bpy.data".into()));
        assert_eq!(word_at_end("print(le"), (6, String::new()));
        assert!(unfinished("for i in x:") && unfinished("f(1,") && !unfinished("f(')')") && !unfinished("a = 1"));
        assert!(unfinished("for i in x:\n    print(i)") && !unfinished("a = 1\n"));
        assert_eq!(indent_for("if a:\n", 6), "    ");
        assert_eq!(indent_for("    x = 1\n", 10), "    ");
        assert_eq!(error_line("  File \"x\", line 12, in <module>\nNameError: y"), Some(12));
        let mut a = App::new(genga_ops::Session::new());
        let (at, c) = completions(&mut a, "bpy.ops.object.ad");
        assert_eq!(at, 15);
        assert!(c.iter().any(|c| c.0 == "add(" && !c.1.is_empty()), "{c:?}");
    }
}
