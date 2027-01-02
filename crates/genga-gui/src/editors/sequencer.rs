//! Video sequencer: the film as strips on tracks, with camera cuts on top and the rendered scene
//! below, the picture under the playhead, and the subtitles as a list.
#![allow(dropping_copy_types)]

mod lists;
mod preview;
mod wave;

use crate::{app::MessageKind, canvas::*, editors::{bars::*, graph}, icons::Icon, *};
use egui::{Align2, Color32, CornerRadius, CursorIcon, Id, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use genga_core::*;
use lists::Picked;
use preview::live;
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}};

/// Height of the rows for cuts (top) and the scene (bottom).
const THIN: f32 = 24.0;
const HEAD: f32 = 58.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    ViewAll, ViewSelected, Side, Preview, Subtitles, Taller, Lower,
    AddMenu, All, Nothing, Invert, Boxed, After, Move, Split, Mute, Duplicate, Delete, Copy, Paste, Up, Down, Close, FitScene, Fades,
    Sound, Image, Movie, Shot, Text(TextStyle), Color, Effect(ScreenEffect), LoadSubtitles, SaveSubtitles, Render,
}
const CMDS: &[Cmd<Act>] = &[
    Cmd(Act::ViewAll, "View", "Frame All", "Home", "frame_all"),
    Cmd(Act::ViewSelected, "View", "Frame Selected", "Period", "frame_selected"),
    Cmd(Act::Taller, "View", "-Higher Tracks", "Alt+Up", "taller"),
    Cmd(Act::Lower, "View", "Lower Tracks", "Alt+Down", "lower"),
    Cmd(Act::Side, "View", "-Sidebar", "N", "sidebar"),
    Cmd(Act::Preview, "View", "Preview", "P", "preview"),
    Cmd(Act::Subtitles, "View", "Subtitle List", "", "subtitles"),
    Cmd(Act::All, "Select", "All", "A", "select_all"),
    Cmd(Act::Nothing, "Select", "None", "Alt+A", "select_none"),
    Cmd(Act::Invert, "Select", "Invert", "Ctrl+I", "select_invert"),
    Cmd(Act::Boxed, "Select", "Box Select", "B", "select_box"),
    Cmd(Act::After, "Select", "-Everything After Playhead", "", "select_after"),
    Cmd(Act::AddMenu, "Strip", "Add…", "Shift+A", "add_menu"),
    Cmd(Act::Move, "Strip", "-Move", "G", "move"),
    Cmd(Act::Split, "Strip", "Split at Playhead", "K", "split"),
    Cmd(Act::Duplicate, "Strip", "Duplicate", "Shift+D", "duplicate"),
    Cmd(Act::Copy, "Strip", "Copy", "Ctrl+C", "copy"),
    Cmd(Act::Paste, "Strip", "Paste", "Ctrl+V", "paste"),
    Cmd(Act::Mute, "Strip", "-Mute", "H", "mute"),
    Cmd(Act::Fades, "Strip", "Fade In and Out", "", "fades"),
    Cmd(Act::Up, "Strip", "To Higher Channel", "PageUp", "up"),
    Cmd(Act::Down, "Strip", "To Lower Channel", "PageDown", "down"),
    Cmd(Act::Close, "Strip", "Close Gaps", "", "close_gaps"),
    Cmd(Act::Delete, "Strip", "-Delete", "X, Delete", "delete"),
    Cmd(Act::LoadSubtitles, "Film", "Load Subtitles…", "", "load_subtitles"),
    Cmd(Act::SaveSubtitles, "Film", "Save Subtitles", "", "save_subtitles"),
    Cmd(Act::FitScene, "Film", "-Film Length From Strips", "", "fit_scene"),
    Cmd(Act::Render, "Film", "Render Film", "", "render"),
];

pub struct Sequencer {
    canvas: Canvas,
    row: f32,
    selected: HashSet<usize>,
    active: Option<usize>,
    count: usize,
    mode: Mode,
    side: bool,
    show: bool,
    list: bool,
    /// share of the height that the preview has
    split: f32,
    filter: String,
    /// the list should show the active strip
    reveal: bool,
    fit: Option<bool>,
    todo: Option<Act>,
    menu: Option<(Menu, Pos2)>,
    /// files dropped on the window
    drops: Vec<PathBuf>,
    preview: preview::Preview,
    /// location of the text or picture being dragged in the preview
    placing: Option<[f32; 2]>,
    /// channels on the screen
    channels: u32,
    /// what was under the mouse when the button went down
    pressed: Option<Option<Hot>>,
    /// the cut that has the menu
    cut: Option<usize>,
}
impl Default for Sequencer {
    fn default() -> Self {
        Sequencer {
            canvas: Canvas::rows(), row: 38.0, selected: HashSet::new(), active: None, count: 0, mode: Mode::Idle, side: false, show: true, list: false, split: 0.46, filter: String::new(), reveal: false, fit: Some(false), todo: None,
            menu: None, drops: vec![], preview: Default::default(), placing: None, channels: 4, pressed: None, cut: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Menu {
    Add,
    Context,
}
#[derive(Default)]
enum Mode {
    #[default]
    Idle,
    Box(BoxSelect),
    /// strips move, or their ends or fades
    Bars { drag: BarDrag, before: Vec<Strip>, list: Vec<usize>, label: &'static str },
    /// strip, volume and mouse height at the start
    Volume(usize, f32, f32),
    /// marker and how far the mouse was from it
    Cut(usize, f32),
    /// first or last frame of the film
    Range(bool),
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hot {
    Strip(usize, Part),
    Volume(usize),
    Cut(usize),
    Range(bool),
}

fn color_of(s: &Strip) -> Color32 {
    match &s.kind {
        StripKind::Sound { speech: true, .. } => Color32::from_rgb(0x3f, 0xb0, 0x9a),
        StripKind::Sound { .. } => Color32::from_rgb(0x3c, 0x96, 0xc8),
        StripKind::Text(t) if t.style == TextStyle::Subtitle => Color32::from_rgb(0xb4, 0x8a, 0x3c),
        StripKind::Text(_) => Color32::from_rgb(0xc8, 0x6c, 0x3c),
        StripKind::Image { .. } => Color32::from_rgb(0x8a, 0x6c, 0xc8),
        StripKind::Movie { .. } => Color32::from_rgb(0x5c, 0x78, 0xd8),
        StripKind::Scene { .. } => Color32::from_rgb(0x7c, 0x9a, 0x50),
        StripKind::Color { .. } => Color32::from_rgb(0x80, 0x80, 0x8a),
        StripKind::Effect { .. } => Color32::from_rgb(0xc0, 0x50, 0x86),
    }
}
fn label(s: &Strip) -> String {
    match &s.kind {
        StripKind::Text(t) => format!("{}{}", if t.speaker.is_empty() { String::new() } else { format!("{}: ", t.speaker) }, t.text.replace('\n', " ")),
        _ if !s.name.is_empty() => s.name.clone(),
        StripKind::Sound { sound, .. } => sound.clone(),
        StripKind::Image { image, .. } => image.clone(),
        StripKind::Movie { filepath, .. } | StripKind::Scene { filepath, .. } => filepath.rsplit('/').next().unwrap_or("").into(),
        StripKind::Color { .. } => "Color".into(),
        StripKind::Effect { effect, .. } => lists::effect_label(*effect).into(),
    }
}
fn span(s: &Strip) -> Span {
    Span { start: s.frame_start, end: s.frame_end, row: -(s.channel as i32), fade_in: s.fade_in, fade_out: s.fade_out }
}
/// Give a strip a new place. Cutting off the beginning of a sound or movie skips that part of it.
fn apply(s: &mut Strip, n: &Span, part: Part, fps: f32) {
    if part == Part::Left {
        let by = n.start - s.frame_start;
        let skip = |offset: &mut f32, speed: f32, endless: bool| {
            let v = *offset + by / fps * speed;
            // before the first sound there is nothing: the strip cannot begin earlier
            let miss = if v < 0.0 && !endless { v } else { 0.0 };
            *offset = v.max(0.0);
            miss * fps / speed.max(1e-3)
        };
        let late = match &mut s.kind {
            StripKind::Sound { offset, pitch, repeat, .. } => skip(offset, *pitch, *repeat),
            StripKind::Movie { offset, .. } => skip(offset, 1.0, false),
            StripKind::Scene { scene_frame_start, .. } => {
                *scene_frame_start += by;
                0.0
            }
            _ => 0.0,
        };
        s.frame_start = (n.start - late).round();
    } else {
        s.frame_start = n.start;
    }
    s.frame_end = n.end.max(s.frame_start + 1.0);
    s.channel = (-n.row).clamp(1, 64) as u32;
    let room = s.frame_end - s.frame_start;
    s.fade_in = n.fade_in.clamp(0.0, room);
    s.fade_out = n.fade_out.clamp(0.0, room - s.fade_in);
}
/// Strips in `moved` go up until they lie on nothing.
fn settle(list: &mut [Strip], moved: &[usize]) {
    for i in moved {
        while list.iter().enumerate().any(|(j, o)| j != *i && overlaps(&span(&list[*i]), &span(o))) && list[*i].channel < 64 {
            list[*i].channel += 1;
        }
    }
}
fn free_name(list: &[Strip], base: &str) -> String {
    let base = base.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('.');
    let base = if base.is_empty() { "Strip" } else { base };
    let mut n = base.to_string();
    let mut i = 0;
    while list.iter().any(|s| s.name == n) {
        i += 1;
        n = format!("{base}.{i:03}");
    }
    n
}
/// Cut strips in two; returns the right halves.
fn split(list: &mut Vec<Strip>, which: &[usize], f: f32, fps: f32) -> Vec<usize> {
    let mut out = vec![];
    for i in which {
        let s = &list[*i];
        if !(s.frame_start < f && f < s.frame_end) {
            continue;
        }
        let mut b = s.clone();
        let n = Span { start: f, fade_in: 0.0, ..span(&b) };
        apply(&mut b, &n, Part::Left, fps);
        b.name = free_name(list, &b.name);
        let a = &mut list[*i];
        a.frame_end = f;
        a.fade_out = 0.0;
        a.fade_in = a.fade_in.min(f - a.frame_start);
        out.push(list.len());
        list.push(b);
    }
    out
}
/// Move everything after a gap to the left until the gaps between `which` are gone.
fn close_gaps(list: &mut [Strip], which: &[usize]) {
    let mut order = which.to_vec();
    order.sort_by(|a, b| list[*a].frame_start.total_cmp(&list[*b].frame_start));
    let mut end: Option<f32> = None;
    let mut back = 0.0;
    for i in order {
        let s = &mut list[i];
        if let Some(e) = end.filter(|e| s.frame_start - back > *e) {
            back = s.frame_start - e;
        }
        s.frame_start -= back;
        s.frame_end -= back;
        end = Some(end.map_or(s.frame_end, |e| e.max(s.frame_end)));
    }
}

impl Sequencer {
    fn top(&self, channel: u32) -> f32 {
        THIN + (self.channels as f32 - channel as f32) * self.row
    }
    fn height(&self) -> f32 {
        2.0 * THIN + self.channels as f32 * self.row
    }
    fn channel_at(&self, y: f32) -> u32 {
        (self.channels as f32 - ((y - THIN) / self.row).floor()).clamp(1.0, 64.0) as u32
    }
    fn rect(&self, s: &Strip) -> Rect {
        let y = self.canvas.y(self.top(s.channel));
        Rect::from_min_max(pos2(self.canvas.x(s.frame_start), y + 1.5), pos2(self.canvas.x(s.frame_end), y + self.row - 1.5))
    }
    fn change(&mut self, app: &mut App, label: &str, f: impl FnOnce(&mut Vec<Strip>)) {
        app.finish_edit();
        app.edit(label, |d| f(&mut d.scene_mut().strips));
        app.finish_edit();
        self.count = app.session.doc.scene.strips.len();
    }
    fn picked(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.selected.iter().copied().collect();
        v.sort_unstable();
        v
    }
    fn choose(&mut self, list: impl IntoIterator<Item = usize>) {
        self.selected = list.into_iter().collect();
        self.active = self.selected.iter().max().copied();
        self.reveal = true;
    }
    /// A new strip where there is room, selected.
    fn insert(&mut self, app: &mut App, mut s: Strip) {
        let mut at = 0;
        let l = format!("Add {}", match &s.kind { StripKind::Sound { .. } => "Sound", StripKind::Text(_) => "Text", StripKind::Image { .. } => "Picture", StripKind::Movie { .. } => "Movie", StripKind::Scene { .. } => "Shot", StripKind::Color { .. } => "Color", _ => "Effect" });
        self.change(app, &l, |list| {
            s.name = free_name(list, &s.name);
            at = list.len();
            list.push(s);
            settle(list, &[at]);
        });
        self.choose([at]);
    }
    fn new_strip(name: &str, start: f32, length: f32, channel: u32, kind: StripKind) -> Strip {
        let start = start.round();
        Strip { name: name.into(), channel, frame_start: start, frame_end: start + length.round().max(1.0), mute: false, fade_in: 0.0, fade_out: 0.0, key: None, grade: None, kind }
    }
    /// Make a strip of a file.
    fn add_file(&mut self, app: &mut App, path: &Path, frame: f32, channel: u32) {
        let d = app.session.doc.clone();
        let fps = d.scene.fps.max(0.001);
        let ext = files::extension(path);
        let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        // next to the document: a short path, so that the folder can move
        let short = if d.path.is_some() { path.strip_prefix(d.base_dir()).unwrap_or(path) } else { path }.to_string_lossy().to_string();
        match &*ext {
            e if files::SOUNDS.contains(&e) || e == "opus" => {
                let sound = Sound { filepath: short.clone(), ..Default::default() };
                let seconds = match wave::load(&sound, &d.base_dir()) {
                    Ok(a) => a.seconds(),
                    Err(e) => {
                        app.say(MessageKind::Warning, format!("{}: {e}", path.display()));
                        5.0
                    }
                };
                let known = d.sounds.iter().find(|s| s.1.filepath == short).map(|s| s.0.clone());
                app.finish_edit();
                // the sound and its strip are one step
                let sound = app.edit("Add Sound", |d| known.unwrap_or_else(|| d.add_sound(&name, sound)));
                let mut s = Self::new_strip(&name, frame, seconds * fps, channel, StripKind::Sound { sound, volume: 1.0, pan: 0.0, offset: 0.0, pitch: 1.0, repeat: false, duck: 0.0, speech: false });
                let mut at = 0;
                app.edit("Add Sound", |d| {
                    let list = &mut d.scene_mut().strips;
                    s.name = free_name(list, &s.name);
                    at = list.len();
                    list.push(s);
                    settle(list, &[at]);
                });
                app.finish_edit();
                self.count = at + 1;
                self.choose([at]);
            }
            e if files::IMAGES.contains(&e) => {
                let Some(image) = app.run("image.add", json!({ "path": path })).and_then(|r| r["name"].as_str().map(String::from)) else { return };
                self.insert(app, Self::new_strip(&name, frame, 3.0 * fps, channel, StripKind::Image { image, location: [0.5, 0.5], scale: 1.0, opacity: 1.0 }));
            }
            "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" => self.insert(app, Self::new_strip(&name, frame, 5.0 * fps, channel, StripKind::Movie { filepath: short, offset: 0.0, opacity: 1.0 })),
            "genga" => match genga_core::file::load(path) {
                Ok(o) => {
                    let o = o.doc;
                    let (a, b) = (o.scene.frame_start as f32, o.scene.frame_end as f32 + 1.0);
                    self.insert(app, Self::new_strip(&name, frame, b - a, channel, StripKind::Scene { filepath: short, scene_frame_start: a }));
                }
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            },
            "srt" | "vtt" => self.subtitles_file(app, "subtitle.load", path),
            _ => app.say(MessageKind::Warning, format!(".{ext} files cannot be strips")),
        }
    }
    fn subtitles_file(&mut self, app: &mut App, op: &str, path: &Path) {
        if !app.has_op(op) {
            return app.say(MessageKind::Warning, format!("This build cannot do that yet ({op})"));
        }
        if app.run(op, json!({ "path": path })).is_some() {
            self.count = app.session.doc.scene.strips.len();
            if op == "subtitle.save" {
                app.say(MessageKind::Info, format!("Saved {}", path.display()));
            }
        }
    }

    fn act(&mut self, ui: &Ui, app: &mut App, act: Act, id: Id) {
        let d = app.session.doc.clone();
        let list = &d.scene.strips;
        let now = d.scene.frame_current;
        let fps = d.scene.fps.max(0.001);
        let picked = self.picked();
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(self.canvas.rect.center());
        let channel = if self.canvas.rect.contains(mouse) { self.channel_at(self.canvas.world(mouse).y) } else { 1 };
        let all: Vec<usize> = (0..list.len()).collect();
        match act {
            Act::ViewAll => self.fit = Some(false),
            Act::ViewSelected => self.fit = Some(true),
            Act::Side => self.side = !self.side,
            Act::Preview => self.show = !self.show,
            Act::Subtitles => self.list = !self.list,
            Act::Taller => self.row = (self.row * 1.25).min(140.0),
            Act::Lower => self.row = (self.row / 1.25).max(20.0),
            Act::AddMenu => self.menu = Some((Menu::Add, mouse)),
            Act::All => self.choose(all),
            Act::Nothing => self.choose([]),
            Act::Invert => self.choose(all.into_iter().filter(|i| !self.selected.contains(i)).collect::<Vec<_>>()),
            Act::After => self.choose(all.into_iter().filter(|i| list[*i].frame_start >= now).collect::<Vec<_>>()),
            Act::Boxed => self.mode = Mode::Box(BoxSelect::waiting()),
            Act::Move if !picked.is_empty() => self.start(ui, app, None, picked, false, id),
            Act::Duplicate if !picked.is_empty() => self.start(ui, app, None, picked, true, id),
            Act::Split => {
                // what is selected, else everything under the playhead
                let which = if picked.iter().any(|i| list[*i].frame_start < now && now < list[*i].frame_end) { picked } else { all };
                let mut new = vec![];
                self.change(app, "Split Strips", |l| new = split(l, &which, now.round(), fps));
                if !new.is_empty() {
                    self.choose(new);
                }
            }
            Act::Mute if !picked.is_empty() => {
                let on = picked.iter().any(|i| !list[*i].mute);
                self.change(app, if on { "Mute Strips" } else { "Unmute Strips" }, |l| picked.iter().for_each(|i| l[*i].mute = on));
            }
            Act::Fades if !picked.is_empty() => {
                let f = (fps * 0.5).round();
                self.change(app, "Fade Strips", |l| {
                    for i in picked {
                        let s = &mut l[i];
                        let f = f.min(((s.frame_end - s.frame_start) * 0.5).floor());
                        (s.fade_in, s.fade_out) = (f, f);
                    }
                });
            }
            Act::Up | Act::Down if !picked.is_empty() => self.change(app, "Change Channel", |l| {
                for i in &picked {
                    l[*i].channel = if act == Act::Up { (l[*i].channel + 1).min(64) } else { l[*i].channel.saturating_sub(1).max(1) };
                }
                settle(l, &picked);
            }),
            Act::Close => self.change(app, "Close Gaps", |l| close_gaps(l, &if picked.len() > 1 { picked } else { all })),
            Act::Delete if !picked.is_empty() => {
                self.change(app, "Delete Strips", |l| picked.iter().rev().for_each(|i| drop(l.remove(*i))));
                self.choose([]);
            }
            Act::Copy if !picked.is_empty() => {
                let l: Vec<&Strip> = picked.iter().map(|i| &list[*i]).collect();
                ui.copy_text(json!({ "genga": "strips", "strips": l }).to_string());
                app.say(MessageKind::Info, format!("Copied {} strip{}", l.len(), if l.len() == 1 { "" } else { "s" }));
            }
            Act::FitScene => {
                let end = list.iter().filter(|s| !s.mute).map(|s| s.frame_end).fold(f32::NEG_INFINITY, f32::max);
                if end.is_finite() {
                    let start = list.iter().filter(|s| !s.mute).map(|s| s.frame_start).fold(f32::INFINITY, f32::min);
                    app.finish_edit();
                    app.edit("Film Length", |d| {
                        let s = d.scene_mut();
                        (s.frame_start, s.frame_end) = (start.round() as i32, end.round() as i32 - 1);
                    });
                    app.finish_edit();
                }
            }
            Act::Render => app.render_film(),
            Act::Sound => ask_file(ui, app, "sound"),
            Act::Image => ask_file(ui, app, "image"),
            Act::Movie => ask_file(ui, app, "movie"),
            Act::Shot => ask_file(ui, app, "shot"),
            Act::LoadSubtitles => ask_file(ui, app, "subtitle"),
            Act::SaveSubtitles => match &d.path {
                Some(p) => self.subtitles_file(app, "subtitle.save", &p.with_extension("srt")),
                None => app.say(MessageKind::Info, "Save the document first: the subtitles go next to it"),
            },
            Act::Text(style) => {
                let t = match style {
                    TextStyle::Subtitle => TextStrip { text: "New subtitle".into(), ..Default::default() },
                    TextStyle::Title => TextStrip { text: "Title".into(), size: 0.13, style, ..Default::default() },
                    TextStyle::LowerThird => TextStrip { text: "Name".into(), size: 0.06, style, box_color: [0.0, 0.0, 0.0, 0.6], ..Default::default() },
                    TextStyle::Caption => TextStrip { text: "Caption".into(), size: 0.06, style, ..Default::default() },
                };
                let mut s = Self::new_strip("Text", now, 2.5 * fps, channel, StripKind::Text(t));
                if style == TextStyle::Subtitle {
                    // after the one that is there, in the same channel as the others
                    let subs = || list.iter().filter(|s| matches!(&s.kind, StripKind::Text(t) if t.style == TextStyle::Subtitle));
                    s.name = "Subtitle".into();
                    s.channel = subs().map(|s| s.channel).next().unwrap_or(channel);
                    let next = subs().map(|s| s.frame_start).filter(|f| *f > s.frame_start).fold(f32::INFINITY, f32::min);
                    s.frame_end = s.frame_end.min(next);
                } else {
                    (s.fade_in, s.fade_out) = ((fps * 0.4).round(), (fps * 0.4).round());
                }
                self.insert(app, s);
            }
            Act::Color => self.insert(app, Self::new_strip("Color", now, 2.0 * fps, channel, StripKind::Color { color: [0.0, 0.0, 0.0, 1.0], opacity: 1.0 })),
            Act::Effect(e) => self.insert(app, Self::new_strip(lists::effect_label(e), now, fps * if e == ScreenEffect::Flash { 0.3 } else { 1.0 }, channel, StripKind::Effect { effect: e, strength: 1.0, color: [1.0; 4], center: [0.5; 2], seed: 0, step: 2 })),
            _ => {}
        }
    }
    fn paste(&mut self, app: &mut App, text: &str) {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        if v["genga"] != "strips" {
            return;
        }
        let Ok(mut new) = serde_json::from_value::<Vec<Strip>>(v["strips"].clone()) else { return };
        let first = new.iter().map(|s| s.frame_start).fold(f32::INFINITY, f32::min);
        let by = app.session.doc.scene.frame_current.round() - first;
        let mut which = vec![];
        self.change(app, "Paste Strips", |l| {
            for s in &mut new {
                (s.frame_start, s.frame_end) = (s.frame_start + by, s.frame_end + by);
                s.name = free_name(l, &s.name);
                which.push(l.len());
                l.push(s.clone());
            }
            settle(l, &which);
        });
        self.choose(which);
    }
    fn points(&self, d: &Doc) -> Vec<f32> {
        let s = &d.scene;
        let mut v = vec![s.frame_current, s.frame_start as f32, s.frame_end as f32 + 1.0];
        v.extend(s.markers.iter().map(|m| m.frame));
        v.extend(s.strips.iter().enumerate().filter(|(i, _)| !self.selected.contains(i)).flat_map(|(_, s)| [s.frame_start, s.frame_end]));
        v
    }
    /// Begin to move strips: with a part of a bar under the mouse, or after a key.
    fn start(&mut self, ui: &Ui, app: &App, part: Option<Part>, list: Vec<usize>, copy: bool, id: Id) {
        let d = &app.session.doc;
        let mut before = d.scene.strips.clone();
        let points = self.points(d);
        let list = if copy {
            // copies move, the originals stay
            list.into_iter().map(|i| {
                let mut s = before[i].clone();
                s.name = free_name(&before, &s.name);
                before.push(s);
                before.len() - 1
            }).collect()
        } else {
            list
        };
        let base: HashMap<String, Span> = list.iter().map(|i| (i.to_string(), span(&before[*i]))).collect();
        let drag = match part {
            Some(p) => BarDrag::mouse(ui, id, p, base, points, self.row),
            None => BarDrag::key(ui, id, &self.canvas, false, d.scene.frame_current, base, points, self.row),
        };
        let label = match (copy, part) {
            (true, _) => "Duplicate Strips",
            (_, Some(Part::Left | Part::Right)) => "Trim Strips",
            (_, Some(Part::FadeIn | Part::FadeOut)) => "Fade Strips",
            _ => "Move Strips",
        };
        if copy {
            self.selected = list.iter().copied().collect();
            self.active = list.last().copied();
        }
        self.mode = Mode::Bars { drag, before, list, label };
    }
}

impl Editor for Sequencer {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(a) = menus(ui, app, "sequencer", CMDS) {
            self.todo = Some(a);
        }
        widgets::menu(ui, "Add", |ui| self.add_menu(ui, app));
        ui.separator();
        for (on, icon, tip) in [(&mut self.show, Icon::View3D, "Preview"), (&mut self.list, Icon::Text, "Subtitle list")] {
            if widgets::icon_toggle(ui, icon, tip, *on).clicked() {
                *on = !*on;
            }
        }
        widgets::right(ui, |ui| {
            if widgets::button(ui, Some(Icon::Film), "Render Film").on_hover_text("Render the whole film to a video file").clicked() {
                self.todo = Some(Act::Render);
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let full = ui.max_rect();
        let id = ui.scope_id().with("sequencer");
        ui.painter().rect_filled(full, 0.0, theme::WELL);
        // strips that came or went elsewhere: numbers mean other strips now
        let n = app.session.doc.scene.strips.len();
        if n != self.count && matches!(self.mode, Mode::Idle) {
            self.count = n;
            self.selected.retain(|i| *i < n);
            self.active = self.active.filter(|i| *i < n);
        }

        let side = if self.side { 240.0f32.min(full.width() * 0.5) } else { 0.0 };
        let work = full.with_max_x(full.right() - side);
        let above = if self.show || self.list { (work.height() * self.split).clamp(60.0, (work.height() - 120.0).max(60.0)) } else { 0.0 };
        let (top, below) = work.split_top_bottom_at_y(work.top() + above);
        if above > 0.0 {
            self.upper(ui, app, top, id);
            let r = ui.interact(Rect::from_x_y_ranges(work.x_range(), below.top() - 3.0..=below.top() + 3.0), id.with("divider"), Sense::drag());
            ui.painter().hline(work.x_range(), below.top(), Stroke::new(if r.hovered() || r.dragged() { 2.0 } else { 1.0 }, if r.hovered() || r.dragged() { theme::ACCENT } else { theme::GAP }));
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            if r.dragged() {
                self.split = ((above + r.drag_delta().y) / work.height()).clamp(0.1, 0.85);
            }
        }
        let heads = Rect::from_min_max(pos2(below.left(), below.top() + RULER), pos2(below.left() + HEAD, below.bottom()));
        self.canvas.rect = Rect::from_min_max(pos2(heads.right(), heads.top()), below.max);

        let act = self.todo.take();
        for kind in ["sound", "image", "movie", "shot", "subtitle"] {
            if let Some(p) = asked(ui, kind) {
                self.add_file(app, &p, app.session.doc.scene.frame_current, 1);
            }
        }
        for p in std::mem::take(&mut self.drops) {
            let at = ui.input(|i| i.pointer.latest_pos()).filter(|m| self.canvas.rect.contains(*m)).map(|m| self.canvas.world(m));
            let (f, c) = at.map_or((app.session.doc.scene.frame_current, 1), |w| (w.x, self.channel_at(w.y)));
            self.add_file(app, &p, f, c);
        }
        self.timeline(ui, app, heads, id);
        if let Some(a) = act {
            self.act(ui, app, a, id);
        }
        if let Some(t) = pasted(ui, below) {
            self.paste(app, &t);
        }
        self.menus(ui, app, id);
        if self.side {
            side_panel(ui, full.with_min_x(work.right() + 1.0), |ui| match self.active {
                Some(a) => {
                    lists::panel(ui, app, a, &self.selected);
                    if self.selected.len() > 1 {
                        widgets::note(ui, "Hold Alt to change all selected strips of this kind");
                    }
                }
                None => widgets::section(ui, "Film", true, |ui| {
                    let t = |p: &'static str, l: &'static str| (p, l);
                    for (path, l) in [t("frame_start", "First Frame"), t("frame_end", "Last Frame"), t("fps", "Frames per Second")] {
                        widgets::prop(ui, app, widgets::Target { kind: Kind::Scene, name: "" }, path, l);
                    }
                    let s = &app.session.doc.scene;
                    widgets::info_row(ui, "Length", &lists::clock((s.frame_end - s.frame_start + 1) as f32, s.fps.max(0.001)));
                    widgets::info_row(ui, "Strips", &s.strips.len().to_string());
                }),
            });
        }
    }

    fn hints(&self, _app: &App) -> Vec<Hint> {
        match &self.mode {
            Mode::Bars { .. } => vec![("Ctrl", "No snapping".into()), ("0-9", "Type frames".into()), ("Click", "Confirm".into()), ("Esc", "Cancel".into())],
            Mode::Box(_) => vec![("Drag", "Box".into()), ("Shift", "Add".into()), ("Ctrl", "Remove".into()), ("Esc", "Cancel".into())],
            _ => [("Drag", "Move"), ("Ends", "Trim"), ("Corners", "Fade"), ("K", "Split"), ("Shift+A", "Add"), ("X", "Delete"), ("H", "Mute"), ("N", "Settings")].map(|(a, b)| (a, b.to_string())).into(),
        }
    }
    fn commands(&self) -> &'static [keymap::Command] {
        static C: std::sync::OnceLock<Vec<keymap::Command>> = std::sync::OnceLock::new();
        C.get_or_init(|| register(keymap::Ctx::Sequencer, "sequencer", CMDS))
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        let c = command(CMDS, id);
        self.todo = c.or(self.todo);
        c.is_some()
    }
    fn modal(&self) -> bool {
        !matches!(self.mode, Mode::Idle)
    }
    fn save(&self) -> Value {
        json!({ "view": self.canvas.save(), "row": self.row, "side": self.side, "preview": self.show, "subtitles": self.list, "split": self.split })
    }
    fn load(&mut self, v: &Value) {
        // a file dropped on the window while the mouse is here
        if let Some(p) = v["drop"].as_str() {
            self.drops.push(p.into());
            return;
        }
        let num = |k: &str, d: f32| v[k].as_f64().map_or(d, |v| v as f32);
        let on = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        self.row = num("row", 38.0).clamp(20.0, 140.0);
        self.split = num("split", 0.46).clamp(0.1, 0.85);
        (self.side, self.show, self.list) = (on("side", false), on("preview", true), on("subtitles", false));
        if v["view"].is_array() {
            self.canvas.load(&v["view"]);
            self.fit = None;
        }
    }
}

impl Sequencer {
    fn add_menu(&mut self, ui: &mut Ui, app: &App) {
        let mut out = None;
        let mut go = |ui: &mut Ui, icon: Icon, l: &str, a: Act| {
            if widgets::menu_item(ui, Some(icon), l, "").clicked() {
                out = Some(a);
                ui.close();
            }
        };
        go(ui, Icon::Sound, "Sound…", Act::Sound);
        go(ui, Icon::Image, "Picture…", Act::Image);
        go(ui, Icon::Film, "Movie…", Act::Movie);
        go(ui, Icon::File, "Shot From Another Document…", Act::Shot);
        widgets::menu_line(ui);
        go(ui, Icon::Text, "Subtitle", Act::Text(TextStyle::Subtitle));
        go(ui, Icon::Text, "Title", Act::Text(TextStyle::Title));
        go(ui, Icon::Text, "Lower Third", Act::Text(TextStyle::LowerThird));
        go(ui, Icon::Text, "Caption", Act::Text(TextStyle::Caption));
        widgets::menu_line(ui);
        go(ui, Icon::Palette, "Color", Act::Color);
        widgets::submenu(ui, Some(Icon::Star), "Effect", |ui| lists::effects().for_each(|(e, l)| go(ui, Icon::Star, l, Act::Effect(e))));
        let _ = app;
        self.todo = out.or(self.todo);
    }

    /// Picture and subtitle list above the time line.
    fn upper(&mut self, ui: &mut Ui, app: &mut App, r: Rect, id: Id) {
        let wide = if self.show { (r.width() * 0.4).clamp(200.0, 420.0).min(r.width() - 120.0) } else { r.width() };
        let (picture, list) = if self.list { r.split_left_right_at_x(r.right() - wide) } else { (r, Rect::NOTHING) };
        if self.show && picture.width() > 40.0 {
            let q = self.preview.show(ui, app, picture, id.value());
            self.place_overlay(ui, app, q, id);
            // time code
            let s = &app.session.doc.scene;
            let t = format!("{}   frame {}", lists::clock(s.frame_current - s.frame_start as f32, s.fps.max(0.001)), short(s.frame_current));
            let p = ui.painter();
            let g = p.layout_no_wrap(t, canvas::font(11.5), theme::TEXT);
            let b = Rect::from_min_size(q.left_top() + vec2(6.0, 6.0), g.size() + vec2(10.0, 5.0));
            p.rect_filled(b, 4.0, Color32::from_black_alpha(130));
            p.galley(b.min + vec2(5.0, 2.5), g, theme::TEXT);
        }
        if self.list {
            match lists::subtitles(ui, app, self.active, &mut self.filter, std::mem::take(&mut self.reveal), list) {
                Some(Picked::Strip(i)) => {
                    self.choose([i]);
                    self.reveal = false;
                    let s = &app.session.doc.scene.strips[i];
                    let (f, a, b) = (app.session.doc.scene.frame_current, s.frame_start, s.frame_end);
                    if !(a..b).contains(&f) {
                        set_frame(app, a);
                    }
                }
                Some(Picked::Add) => self.todo = Some(Act::Text(TextStyle::Subtitle)),
                Some(Picked::Load) => self.todo = Some(Act::LoadSubtitles),
                Some(Picked::Save) => self.todo = Some(Act::SaveSubtitles),
                None => {}
            }
        }
    }
    /// The active text or picture can be moved in the preview.
    fn place_overlay(&mut self, ui: &Ui, app: &mut App, r: Rect, id: Id) {
        let resp = ui.interact(r, id.with("preview"), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Film preview"));
        let s = &app.session.doc.scene;
        let f = s.frame_current;
        let where_ = |s: &Strip| match &s.kind {
            StripKind::Text(t) => Some(t.location.unwrap_or(preview::place(t.style))),
            StripKind::Image { location, .. } => Some(*location),
            _ => None,
        };
        let at = |l: [f32; 2]| pos2(r.left() + l[0] * r.width(), r.bottom() - l[1] * r.height());
        if resp.clicked() {
            // the nearest one to the mouse
            if let Some(m) = resp.interact_pointer_pos() {
                let near = |i: &usize| where_(&s.strips[*i]).map_or(f32::INFINITY, |l| (at(l) - m).length());
                let best = (0..s.strips.len()).filter(|i| live(&s.strips[*i], f)).min_by(|a, b| near(a).total_cmp(&near(b))).filter(|i| near(i) < r.height() * 0.3);
                self.choose(best);
            }
        }
        let Some((i, l)) = self.active.and_then(|i| s.strips.get(i).filter(|s| live(s, f)).and_then(where_).map(|l| (i, l))) else {
            self.placing = None;
            return;
        };
        let p = ui.painter().with_clip_rect(r);
        let c = at(l);
        for (w, k) in [(3.0, Color32::from_black_alpha(120)), (1.2, theme::ACTIVE)] {
            p.line_segment([c - vec2(7.0, 0.0), c + vec2(7.0, 0.0)], Stroke::new(w, k));
            p.line_segment([c - vec2(0.0, 7.0), c + vec2(0.0, 7.0)], Stroke::new(w, k));
        }
        if resp.drag_started_by(PointerButton::Primary) {
            self.placing = Some(l);
        }
        if let (true, Some(l)) = (resp.dragged_by(PointerButton::Primary), &mut self.placing) {
            let d = resp.drag_delta();
            l[0] += d.x / r.width();
            l[1] -= d.y / r.height();
            // the middle attracts
            let mut v = *l;
            if (v[0] - 0.5).abs() * r.width() < 6.0 && !ui.input(|i| i.modifiers.command) {
                v[0] = 0.5;
                p.vline(r.center().x, r.y_range(), Stroke::new(1.0, theme::ACTIVE));
            }
            app.edit("Move Overlay", |d| match &mut d.scene_mut().strips[i].kind {
                StripKind::Text(t) => t.location = Some(v),
                StripKind::Image { location, .. } => *location = v,
                _ => {}
            });
        } else {
            self.placing = None;
        }
    }

    fn timeline(&mut self, ui: &mut Ui, app: &mut App, heads: Rect, id: Id) {
        // one empty channel on top, except while something moves: rows must not jump
        if matches!(self.mode, Mode::Idle) {
            self.channels = (app.session.doc.scene.strips.iter().map(|s| s.channel).max().unwrap_or(0) + 1).clamp(4, 64);
        }
        self.canvas.center.y -= Canvas::scroll(ui, heads);
        self.canvas.navigate(ui);
        self.canvas.clamp_rows(self.height());
        if let Some(sel) = self.fit.take() {
            let s = &app.session.doc.scene;
            let mut x = [f32::INFINITY, f32::NEG_INFINITY];
            for (_, s) in s.strips.iter().enumerate().filter(|(i, _)| !sel || self.selected.contains(i)) {
                x = [x[0].min(s.frame_start), x[1].max(s.frame_end)];
            }
            if !sel || x[0] > x[1] {
                x = [x[0].min(s.frame_start as f32), x[1].max(s.frame_end as f32 + 1.0)];
            }
            self.canvas.fit(Rect::from_x_y_ranges(x[0]..=x[1], 0.0..=1.0), 24.0);
        }
        let c = self.canvas;
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
        self.running(ui, app, mouse, id);

        let d = app.session.doc.clone();
        let sc = &d.scene;
        let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
        // rows
        let row = |y: f32, h: f32| Rect::from_min_max(pos2(c.rect.left(), c.y(y)), pos2(c.rect.right(), c.y(y + h)));
        for n in 1..=self.channels {
            p.rect_filled(row(self.top(n), self.row).shrink2(vec2(0.0, 0.5)), 0.0, if n % 2 == 0 { Color32::from_gray(0x24) } else { Color32::from_gray(0x21) });
        }
        let bottom = THIN + self.channels as f32 * self.row;
        p.rect_filled(row(0.0, THIN), 0.0, Color32::from_gray(0x2a));
        p.rect_filled(row(bottom, THIN), 0.0, Color32::from_gray(0x2a));
        time_grid(&p, &c, sc.frame_start as f32, sc.frame_end as f32 + 1.0);
        let back = back(ui, &c, id);

        // camera cuts
        let mut cuts: Vec<(usize, &Marker)> = sc.markers.iter().enumerate().filter(|m| m.1.camera.is_some()).collect();
        cuts.sort_by(|a, b| a.1.frame.total_cmp(&b.1.frame));
        let end = (sc.frame_end as f32 + 1.0).max(c.visible().right());
        let first = cuts.first().map_or(end, |m| m.1.frame);
        let shot = |a: f32, b: f32, name: &str, k: usize, strong: bool| {
            let r = Rect::from_min_max(pos2(c.x(a), c.y(0.0) + 2.0), pos2(c.x(b), c.y(THIN) - 2.0));
            if !r.intersects(c.rect) {
                return;
            }
            let base = [Color32::from_rgb(0x4a, 0x72, 0x5c), Color32::from_rgb(0x3c, 0x60, 0x78)][k % 2];
            p.rect_filled(r.shrink2(vec2(0.5, 0.0)), 3.0, if strong { base } else { base.gamma_multiply(0.5) });
            let t = r.intersect(c.rect).shrink2(vec2(6.0, 0.0));
            if t.width() > 24.0 {
                text_in(&p, t, Align2::LEFT_CENTER, name, 11.0, theme::TEXT);
            }
        };
        if first > sc.frame_start as f32 {
            shot(sc.frame_start as f32, first, sc.camera.as_deref().unwrap_or("No camera"), 1, false);
        }
        for (k, (_, m)) in cuts.iter().enumerate() {
            shot(m.frame, cuts.get(k + 1).map_or(end, |n| n.1.frame), m.camera.as_deref().unwrap_or(""), k, true);
        }
        // the rendered scene
        let film = Rect::from_min_max(pos2(c.x(sc.frame_start as f32), c.y(bottom) + 2.0), pos2(c.x(sc.frame_end as f32 + 1.0), c.y(bottom + THIN) - 2.0));
        p.rect_filled(film, 3.0, Color32::from_rgb(0x4c, 0x4c, 0x58));
        let t = film.intersect(c.rect).shrink2(vec2(6.0, 0.0));
        if t.width() > 40.0 {
            text_in(&p, t, Align2::LEFT_CENTER, "Rendered scene", 11.0, theme::TEXT);
        }

        // what is under the mouse
        let idle = matches!(self.mode, Mode::Idle) && self.menu.is_none() && !egui::Popup::is_any_open(ui.ctx());
        let volume_y = |r: Rect, v: f32| egui::remap_clamp(v, 0.0..=2.0, r.bottom() - 2.0..=r.top() + 17.0);
        let mut hot = None;
        if idle && c.rect.contains(mouse) && on_top(ui, mouse) {
            for (i, s) in sc.strips.iter().enumerate().rev() {
                let r = self.rect(s);
                let Some(part) = part(r, mouse, &c, &span(s)) else { continue };
                hot = Some(Hot::Strip(i, part));
                if let (StripKind::Sound { volume, .. }, Part::Body) = (&s.kind, part) {
                    if r.height() > 34.0 && r.width() > 30.0 && (mouse.y - volume_y(r, *volume)).abs() < 4.0 {
                        hot = Some(Hot::Volume(i));
                    }
                }
                break;
            }
            if hot.is_none() && mouse.y < c.y(THIN) {
                hot = cuts.iter().rev().find(|(_, m)| (c.x(m.frame) - 5.0..c.x(m.frame) + 7.0).contains(&mouse.x)).map(|m| Hot::Cut(m.0));
            }
            if hot.is_none() && (c.y(bottom)..c.y(bottom + THIN)).contains(&mouse.y) {
                hot = [(true, film.left()), (false, film.right())].into_iter().find(|(_, x)| (x - mouse.x).abs() < 6.0).map(|x| Hot::Range(x.0));
            }
        }

        // strips
        let fps = sc.fps.max(0.001);
        for (i, s) in sc.strips.iter().enumerate() {
            let r = self.rect(s);
            if !r.expand(3.0).intersects(c.rect) {
                continue;
            }
            let grip = match hot { Some(Hot::Strip(n, part)) if n == i => Some(part), Some(Hot::Volume(n)) if n == i => Some(Part::Body), _ => None };
            bar(&p, r, &c, &span(s), color_of(s), &label(s), self.selected.contains(&i), self.active == Some(i), s.mute, grip, |p, q| match &s.kind {
                StripKind::Sound { sound, volume, offset, pitch, repeat, .. } => {
                    match wave::wave(ui.ctx(), &d, sound) {
                        wave::State::Ready(w) => {
                            let time = |x: f32| {
                                let t = offset + (c.world(pos2(x, 0.0)).x - s.frame_start) / fps * pitch;
                                if *repeat && w.seconds > 0.0 { Some(t.rem_euclid(w.seconds)) } else { Some(t) }
                            };
                            wave::draw(p, q, &w, time, |x| volume * preview::opacity(s, c.world(pos2(x, 0.0)).x), Color32::from_white_alpha(if s.mute { 60 } else { 170 }));
                        }
                        wave::State::Loading => text_in(p, q.shrink2(vec2(6.0, 0.0)), Align2::LEFT_CENTER, "Loading…", 10.5, theme::TEXT_DIM),
                        wave::State::Failed(e) => text_in(p, q.shrink2(vec2(6.0, 0.0)), Align2::LEFT_CENTER, &e, 10.5, theme::ERROR),
                    }
                    if r.height() > 34.0 {
                        let on = hot == Some(Hot::Volume(i)) || matches!(self.mode, Mode::Volume(n, ..) if n == i);
                        p.hline(q.x_range(), volume_y(r, *volume), Stroke::new(if on { 2.0 } else { 1.0 }, theme::ACTIVE.gamma_multiply(if on { 1.0 } else { 0.65 })));
                    }
                }
                StripKind::Image { image, .. } => {
                    if let pictures::Loaded::Ready { texture, size } = pictures::image(ui.ctx(), &d, image) {
                        let w = q.height() * size[0] as f32 / size[1].max(1) as f32;
                        p.image(texture.id(), Rect::from_min_size(q.min + vec2(3.0, 1.0), vec2(w, q.height() - 2.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                }
                StripKind::Color { color, .. } => {
                    p.rect_filled(q.shrink(3.0), 2.0, theme::show_color([color[0], color[1], color[2]]));
                }
                StripKind::Text(t) if q.height() > 14.0 => text_in(p, q.shrink2(vec2(6.0, 0.0)), Align2::LEFT_CENTER, if t.speaker.is_empty() { "" } else { &t.speaker }, 10.5, theme::TEXT_DIM),
                _ => {}
            });
        }
        graph_markers(ui, &p, &c, sc);
        time_ruler(ui, app, &c, id);
        playhead(ui, app, &c);
        if sc.strips.is_empty() && self.channels as f32 * self.row > 60.0 {
            empty(&p, Rect::from_min_max(pos2(c.rect.left(), c.y(THIN)), pos2(c.rect.right(), c.y(bottom).min(c.rect.bottom()))), "Only the rendered scene", "Drop sounds, pictures and subtitles here, or press Shift+A");
        }
        self.heads(ui, app, heads, bottom);

        // mouse
        match hot {
            Some(Hot::Strip(_, part)) => cursor(ui, part),
            Some(Hot::Volume(_)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical),
            Some(Hot::Cut(_) | Hot::Range(_)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
            None => {}
        }
        if !idle {
            return;
        }
        let mods = ui.input(|i| i.modifiers);
        let strip = match hot { Some(Hot::Strip(i, _) | Hot::Volume(i)) => Some(i), _ => None };
        if back.drag_started_by(PointerButton::Primary) {
            // where the button went down, not where the mouse is now
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
            match self.pressed.take().flatten() {
                Some(Hot::Strip(i, part)) => {
                    if !self.selected.contains(&i) {
                        if !mods.shift {
                            self.selected.clear();
                        }
                        self.selected.insert(i);
                    }
                    self.active = Some(i);
                    // ends and fades: this one; the body: all that are selected
                    let list = if part == Part::Body { self.picked() } else { vec![i] };
                    self.start(ui, app, Some(part), list, false, id);
                }
                Some(Hot::Volume(i)) => {
                    if let StripKind::Sound { volume, .. } = sc.strips[i].kind {
                        self.choose([i]);
                        self.mode = Mode::Volume(i, volume, from.y);
                    }
                }
                Some(Hot::Cut(i)) => self.mode = Mode::Cut(i, sc.markers[i].frame - c.world(from).x),
                Some(Hot::Range(first)) => self.mode = Mode::Range(first),
                None => self.mode = Mode::Box(BoxSelect::from(from)),
            }
        } else if back.clicked() || back.secondary_clicked() {
            match strip {
                Some(i) if mods.shift && self.selected.contains(&i) && back.clicked() => drop(self.selected.remove(&i)),
                Some(i) => {
                    if !mods.shift && !(back.secondary_clicked() && self.selected.contains(&i)) {
                        self.selected.clear();
                    }
                    self.selected.insert(i);
                    self.active = Some(i);
                    self.reveal = true;
                }
                None if back.clicked() && !mods.shift => self.choose([]),
                None => {}
            }
            if back.secondary_clicked() && !matches!(hot, Some(Hot::Cut(_))) {
                self.menu = Some((if strip.is_some() { Menu::Context } else { Menu::Add }, mouse));
            }
        }
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.pressed = Some(hot);
        }
        // a cut has the same menu as a marker
        if let Some(Hot::Cut(i)) = hot {
            self.cut = Some(i);
        }
        if let Some(i) = self.cut.filter(|i| *i < sc.markers.len()) {
            let r = ui.interact(Rect::from_min_max(pos2(c.x(sc.markers[i].frame) - 5.0, c.y(0.0)), pos2(c.x(sc.markers[i].frame) + 7.0, c.y(THIN))).intersect(c.rect), id.with(("cut", i)), Sense::click());
            egui::Popup::context_menu(&r).show(|ui| graph::marker_menu(ui, app, i));
        }
    }

    /// Channel numbers at the left, with a switch that mutes everything in a channel.
    fn heads(&mut self, ui: &mut Ui, app: &mut App, r: Rect, bottom: f32) {
        ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.top() - RULER), r.max), 0.0, theme::PANEL);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("heads").max_rect(r));
        ui.set_clip_rect(r.intersect(ui.clip_rect()));
        let c = self.canvas;
        let line = |y: f32, h: f32| Rect::from_min_max(pos2(r.left(), c.y(y)), pos2(r.right(), c.y(y + h)));
        for (y, t) in [(0.0, "Cameras"), (bottom, "Scene")] {
            text_in(ui.painter(), line(y, THIN).shrink2(vec2(6.0, 0.0)), Align2::LEFT_CENTER, t, 11.0, theme::TEXT_DIM);
        }
        for n in 1..=self.channels {
            let q = line(self.top(n), self.row);
            if !q.intersects(r) {
                continue;
            }
            ui.painter().hline(r.x_range(), q.top(), Stroke::new(1.0, theme::GAP));
            let mine: Vec<usize> = app.session.doc.scene.strips.iter().enumerate().filter(|s| s.1.channel == n).map(|s| s.0).collect();
            let (a, b) = q.split_left_right_at_x(q.right() - 26.0);
            let resp = ui.interact(a, ui.scope_id().with(("channel", n)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(a, 0.0, theme::WIDGET.gamma_multiply(0.4));
            }
            text_in(ui.painter(), a.shrink2(vec2(6.0, 0.0)), Align2::LEFT_CENTER, &n.to_string(), 11.5, if mine.is_empty() { theme::TEXT_DIM } else { theme::TEXT });
            if resp.on_hover_text("Select everything in this channel").clicked() {
                self.choose(mine.clone());
            }
            if !mine.is_empty() {
                let muted = mine.iter().all(|i| app.session.doc.scene.strips[*i].mute);
                let e = Rect::from_center_size(b.center(), vec2(20.0, 20.0));
                if fields::icon_at(&mut ui, egui::Id::unique(("mute channel", n, ui_key(r))), e, if muted { Icon::EyeOff } else { Icon::Eye }, "Mute this channel", false).clicked() {
                    self.change(app, "Mute Channel", |l| mine.iter().for_each(|i| l[*i].mute = !muted));
                }
            }
        }
        ui.painter().vline(r.right(), Rect::from_min_max(pos2(r.left(), r.top() - RULER), r.max).y_range(), Stroke::new(1.0, theme::GAP));
    }

    /// The drag that is under way.
    fn running(&mut self, ui: &Ui, app: &mut App, mouse: Pos2, id: Id) {
        let c = self.canvas;
        let fps = app.session.doc.scene.fps.max(0.001);
        let (down, stop) = ui.input(|i| (i.pointer.primary_down(), i.key_pressed(egui::Key::Escape) || i.pointer.secondary_pressed()));
        match std::mem::take(&mut self.mode) {
            Mode::Idle => {}
            Mode::Box(mut b) => match b.update(ui, c.rect) {
                Boxing::Going => self.mode = Mode::Box(b),
                Boxing::Cancelled => {}
                Boxing::Done(r, how) => {
                    let hit: Vec<usize> = app.session.doc.scene.strips.iter().enumerate().filter(|s| self.rect(s.1).intersects(r)).map(|s| s.0).collect();
                    match how {
                        Pick::Set => self.choose(hit),
                        Pick::Add => self.selected.extend(hit),
                        Pick::Remove => hit.iter().for_each(|i| drop(self.selected.remove(i))),
                    }
                    self.active = self.active.filter(|i| self.selected.contains(i)).or(self.selected.iter().max().copied());
                }
            },
            Mode::Bars { mut drag, before, list, label } => {
                let (shift, phase) = drag.update(ui, &c, id);
                let mut new = before.clone();
                for i in &list {
                    let s = &mut new[*i];
                    let n = shift.apply(&span(s));
                    // the topmost row there is, so that rows do not jump
                    let n = Span { row: n.row.max(-(self.channels as i32)), ..n };
                    apply(s, &n, shift.part, fps);
                }
                match phase {
                    Phase::Cancelled => {
                        app.cancel_edit();
                        let n = app.session.doc.scene.strips.len();
                        self.selected.retain(|i| *i < n);
                        self.active = self.active.filter(|i| *i < n);
                        self.count = n;
                    }
                    Phase::Done => {
                        settle(&mut new, &list);
                        if new == app.before_edit().scene.strips {
                            app.cancel_edit();
                        } else {
                            app.edit(label, |d| d.scene_mut().strips = new);
                            app.finish_edit();
                        }
                        self.count = app.session.doc.scene.strips.len();
                    }
                    Phase::Going => {
                        app.edit(label, |d| d.scene_mut().strips = new);
                        self.mode = Mode::Bars { drag, before, list, label };
                    }
                }
            }
            Mode::Volume(i, v, y) => {
                let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
                let new = (v - (mouse.y - y) / (self.row - 22.0).max(8.0) * 2.0 * fine).clamp(0.0, 2.0);
                let new = (new * 100.0).round() / 100.0;
                note(ui.painter(), c.rect, &format!("Volume {:.0}%", new * 100.0));
                if stop {
                    app.cancel_edit();
                } else {
                    app.edit("Volume", |d| if let Some(StripKind::Sound { volume, .. }) = d.scene_mut().strips.get_mut(i).map(|s| &mut s.kind) { *volume = new });
                    if down { self.mode = Mode::Volume(i, v, y) } else { app.finish_edit() }
                }
            }
            Mode::Cut(i, off) => {
                let f = (c.world(mouse).x + off).round();
                note(ui.painter(), c.rect, &format!("Cut at frame {}", short(f)));
                if stop {
                    app.cancel_edit();
                } else {
                    app.edit("Move Cut", |d| if let Some(m) = d.scene_mut().markers.get_mut(i) { m.frame = f });
                    if down {
                        self.mode = Mode::Cut(i, off);
                    } else {
                        app.edit("Move Cut", |d| d.scene_mut().markers.sort_by(|a, b| a.frame.total_cmp(&b.frame)));
                        app.finish_edit();
                        self.cut = None;
                    }
                }
            }
            Mode::Range(first) => {
                let f = c.world(mouse).x.round() as i32;
                if stop {
                    app.cancel_edit();
                } else {
                    app.edit("Film Length", |d| {
                        let s = d.scene_mut();
                        if first { s.frame_start = f.min(s.frame_end) } else { s.frame_end = (f - 1).max(s.frame_start) }
                    });
                    if down { self.mode = Mode::Range(first) } else { app.finish_edit() }
                }
            }
        }
    }

    fn menus(&mut self, ui: &mut Ui, app: &mut App, id: Id) {
        let Some((menu, at)) = self.menu else { return };
        let mut open = true;
        popup(ui, id, at, &mut open, |ui| match menu {
            Menu::Add => {
                widgets::menu_title(ui, "Add");
                self.add_menu(ui, app);
            }
            Menu::Context => {
                if let Some(a) = context(ui, app, "sequencer", CMDS, &["Strip"]) {
                    self.todo = Some(a);
                }
            }
        });
        if !open {
            self.menu = None;
        }
    }
}
fn ui_key(r: Rect) -> u32 {
    r.left().to_bits() ^ r.right().to_bits().rotate_left(7)
}
/// Plain markers (without a camera) as thin lines with their names.
fn graph_markers(ui: &Ui, p: &egui::Painter, c: &Canvas, s: &Scene) {
    let _ = ui;
    for m in s.markers.iter().filter(|m| m.camera.is_none()) {
        let x = c.x(m.frame);
        if (c.rect.left() - 80.0..c.rect.right()).contains(&x) {
            p.vline(x, c.rect.y_range(), Stroke::new(1.0, theme::TEXT.gamma_multiply(0.3)));
            let g = p.layout_no_wrap(m.name.clone(), canvas::font(10.0), theme::TEXT);
            let r = Rect::from_min_size(pos2(x, c.rect.bottom() - 15.0), g.size() + vec2(7.0, 2.0));
            p.rect(r, CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, Color32::from_black_alpha(150), Stroke::NONE, StrokeKind::Inside);
            p.galley(r.min + vec2(4.0, 1.0), g, theme::TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sound(start: f32, end: f32, offset: f32) -> Strip {
        Sequencer::new_strip("Song", start, end - start, 1, StripKind::Sound { sound: "Song".into(), volume: 1.0, pan: 0.0, offset, pitch: 1.0, repeat: false, duck: 0.0, speech: false })
    }
    fn offset(s: &Strip) -> f32 {
        if let StripKind::Sound { offset, .. } = s.kind { offset } else { panic!() }
    }
    #[test]
    fn split_keeps_the_sound_in_place() {
        let mut l = vec![Strip { fade_in: 5.0, fade_out: 6.0, ..sound(10.0, 110.0, 0.5) }];
        assert_eq!(split(&mut l, &[0], 34.0, 24.0), [1]);
        assert_eq!((l[0].frame_end, l[0].fade_in, l[0].fade_out), (34.0, 5.0, 0.0));
        assert_eq!((l[1].frame_start, l[1].frame_end, l[1].fade_in, l[1].fade_out, offset(&l[1])), (34.0, 110.0, 0.0, 6.0, 1.5));
        assert_eq!(l[1].name, "Song.001");
        assert!(split(&mut l, &[0], 34.0, 24.0).is_empty(), "nothing to cut at the end");
    }
    #[test]
    fn trimming_skips_and_stops_at_the_beginning() {
        let mut s = sound(10.0, 110.0, 0.5);
        let n = Span { start: 34.0, ..span(&s) };
        apply(&mut s, &n, Part::Left, 24.0);
        assert_eq!((s.frame_start, offset(&s)), (34.0, 1.5));
        let n = Span { start: -50.0, ..span(&s) };
        apply(&mut s, &n, Part::Left, 24.0);
        assert_eq!((s.frame_start, offset(&s)), (-2.0, 0.0), "12 frames were skipped");
    }
    #[test]
    fn room_and_gaps() {
        let mut l = vec![sound(0.0, 50.0, 0.0), sound(40.0, 60.0, 0.0), sound(100.0, 120.0, 0.0)];
        settle(&mut l, &[1]);
        assert_eq!(l[1].channel, 2);
        close_gaps(&mut l, &[0, 1, 2]);
        assert_eq!((l[2].frame_start, l[2].frame_end), (60.0, 80.0));
        assert_eq!(free_name(&l, "Song"), "Song.001");
    }
}
