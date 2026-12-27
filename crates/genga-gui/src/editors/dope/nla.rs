//! Actions as strips on tracks. The upper track wins where strips replace each other.
#![allow(dropping_copy_types)]

use crate::{app::MessageKind, canvas::*, editors::bars::*, *};
use egui::{Align2, Color32, Id, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use genga_core::*;
use std::collections::{HashMap, HashSet};

const ROW: f32 = 26.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    ViewAll, ViewSelected, Side, All, None, Invert, Box, Add, Move, Scale, Duplicate, Split, Mute, Delete, Up, Down, PushDown, NewTrack, Tidy, Marker,
}
pub const CMDS: &[Cmd<Act>] = &[
    Cmd(Act::ViewAll, "View", "Frame All", "Home", "frame_all"),
    Cmd(Act::ViewSelected, "View", "Frame Selected", "Period", "frame_selected"),
    Cmd(Act::Side, "View", "-Side Panel", "N", "sidebar"),
    Cmd(Act::All, "Select", "All", "A", "select_all"),
    Cmd(Act::None, "Select", "None", "Alt+A", "select_none"),
    Cmd(Act::Invert, "Select", "Invert", "Ctrl+I", "select_invert"),
    Cmd(Act::Box, "Select", "Box Select", "B", "select_box"),
    Cmd(Act::Add, "Strip", "Add Action at Playhead...", "Shift+A", "add_menu"),
    Cmd(Act::PushDown, "Strip", "Push Down Action", "", "push_down"),
    Cmd(Act::Move, "Strip", "-Move", "G", "move"),
    Cmd(Act::Scale, "Strip", "Stretch in Time", "S", "scale"),
    Cmd(Act::Duplicate, "Strip", "Duplicate", "Shift+D", "duplicate"),
    Cmd(Act::Split, "Strip", "Split at Playhead", "Y", "split"),
    Cmd(Act::Mute, "Strip", "-Mute", "H", "mute"),
    Cmd(Act::Up, "Strip", "To Upper Track", "PageUp", "up"),
    Cmd(Act::Down, "Strip", "To Lower Track", "PageDown", "down"),
    Cmd(Act::Delete, "Strip", "-Delete", "X, Delete", "delete"),
    Cmd(Act::NewTrack, "Track", "Add Track", "", "new_track"),
    Cmd(Act::Tidy, "Track", "Remove Empty Tracks", "", "tidy"),
    Cmd(Act::Marker, "Track", "-Marker at Playhead", "", "marker"),
];

/// Datablock, track, strip.
type Ref = (Kind, String, usize, usize);
fn text(r: &Ref) -> String {
    format!("{}|{}|{}|{}", r.0.label(), r.1, r.2, r.3)
}

#[derive(Default)]
pub struct Nla {
    all: bool,
    selected: HashSet<Ref>,
    active: Option<Ref>,
    closed: HashSet<(Kind, String)>,
    drag: Option<(BarDrag, HashMap<String, Ref>, &'static str)>,
    boxing: Option<BoxSelect>,
    todo: Option<Act>,
    menu: Option<(Pos2, bool)>,
    no_side: bool,
}
enum Line {
    Head,
    Action(String),
    Track(usize),
}

fn anim<'a>(d: &'a Doc, k: Kind, n: &str) -> Option<&'a AnimData> {
    d.animation(k, n).ok()
}
fn span(s: &NlaStrip, row: i32) -> Span {
    Span { start: s.frame_start, end: s.frame_end, row, fade_in: s.blend_in, fade_out: s.blend_out }
}
/// A strip that plays a whole action once.
pub fn strip_of(d: &Doc, action: &str, start: Option<f32>) -> NlaStrip {
    let (a, b) = d.actions.get(action).and_then(|a| a.range()).unwrap_or((1.0, 25.0));
    let b = b.max(a + 1.0);
    let s = start.unwrap_or(a);
    NlaStrip { name: action.into(), action: action.into(), frame_start: s, frame_end: s + b - a, action_frame_start: a, action_frame_end: b, ..Default::default() }
}
/// Put a strip on the first track from the bottom where there is room for it; else on a new one.
pub fn place(tracks: &mut Vec<NlaTrack>, s: NlaStrip, from: usize) -> (usize, usize) {
    let me = span(&s, 0);
    let t = (from..tracks.len()).find(|t| !tracks[*t].strips.iter().any(|o| overlaps(&span(o, 0), &me))).unwrap_or_else(|| {
        let name = unique_name("NlaTrack", |n| tracks.iter().any(|t| t.name == n));
        tracks.push(NlaTrack { name, ..Default::default() });
        tracks.len() - 1
    });
    let i = tracks[t].strips.partition_point(|o| o.frame_start < s.frame_start);
    tracks[t].strips.insert(i, s);
    (t, i)
}
/// The action becomes a strip on top, and the datablock is free for a new action.
pub fn push_down(app: &mut App, kind: Kind, name: &str) {
    let d = &app.session.doc;
    let Some(a) = anim(d, kind, name).and_then(|a| a.action.clone()).filter(|a| d.actions.get(a).is_some_and(|a| a.range().is_some())) else {
        app.say(MessageKind::Info, "There is no action with keys to push down");
        return;
    };
    let s = strip_of(d, &a, None);
    app.finish_edit();
    app.edit("Push Down Action", |d| {
        if let Ok(x) = d.animation_mut(kind, name) {
            x.action = None;
            let from = x.nla_tracks.len();
            place(&mut x.nla_tracks, s, from);
        }
    });
    app.finish_edit();
    app.say(MessageKind::Info, format!("{a} is a strip now; new keys go into a new action on top"));
}
/// Change how long a strip lasts by moving an end: the action is cut, or repeats more often.
fn trim(s: &mut NlaStrip, n: &Span) {
    let len = (s.action_frame_end - s.action_frame_start).max(1e-3);
    let scale = s.scale.max(1e-3);
    if (s.repeat - 1.0).abs() < 1e-3 {
        s.action_frame_start += (n.start - s.frame_start) / scale;
        s.action_frame_end += (n.end - s.frame_end) / scale;
    } else {
        s.repeat = (n.end - n.start) / (len * scale);
    }
    (s.frame_start, s.frame_end) = (n.start, n.end);
}
fn stretch(s: &mut NlaStrip, n: &Span) {
    let f = (n.end - n.start) / (s.frame_end - s.frame_start).max(1e-3);
    s.scale *= f;
    s.blend_in *= f;
    s.blend_out *= f;
    (s.frame_start, s.frame_end) = (n.start, n.end);
}
/// The strip's end from its action range, speed and repeats.
fn fit_end(s: &mut NlaStrip) {
    s.frame_end = s.frame_start + ((s.action_frame_end - s.action_frame_start) * s.scale * s.repeat).max(1.0);
}
/// Track and place of a strip; no two on the same track start at the same time.
fn find(tracks: &[NlaTrack], s: &NlaStrip) -> Option<(usize, usize)> {
    tracks.iter().enumerate().rev().find_map(|(t, x)| x.strips.iter().position(|o| (o.frame_start, o.frame_end, &o.action, &o.name) == (s.frame_start, s.frame_end, &s.action, &s.name)).map(|i| (t, i)))
}
/// Do a drag on the strips as they were in `old`.
fn moved(old: &AnimData, kind: Kind, name: &str, refs: &HashMap<String, Ref>, sh: &Shift, copy: bool, done: bool) -> (Vec<NlaTrack>, Vec<Ref>) {
    let mut tracks = old.nla_tracks.clone();
    let mine: HashSet<(usize, usize)> = refs.values().filter(|r| r.0 == kind && r.1 == name).map(|r| (r.2, r.3)).collect();
    let mut taken = vec![];
    for t in 0..tracks.len() {
        for i in (0..tracks[t].strips.len()).rev() {
            if mine.contains(&(t, i)) {
                let s = if copy { tracks[t].strips[i].clone() } else { tracks[t].strips.remove(i) };
                taken.push((t, s));
            }
        }
    }
    let (mut out, mut placed) = (vec![], vec![]);
    for (t, mut s) in taken {
        // rows go down on the screen, tracks go up
        let o = span(&s, -(t as i32));
        let n = sh.apply(&o);
        match (sh.scale, sh.part) {
            (Some(_), _) => stretch(&mut s, &n),
            (_, Part::Body) => (s.frame_start, s.frame_end) = (n.start, n.end),
            (_, Part::Left | Part::Right) => trim(&mut s, &n),
            _ => (s.blend_in, s.blend_out) = (n.fade_in, n.fade_out),
        }
        let want = (-n.row).clamp(0, tracks.len().max(1) as i32 - 1) as usize;
        if done {
            // where there is no room it goes one up
            placed.push(s.clone());
            place(&mut tracks, s, want);
        } else {
            while tracks.len() <= want {
                tracks.push(NlaTrack::default());
            }
            let i = tracks[want].strips.partition_point(|o| o.frame_start < s.frame_start);
            tracks[want].strips.insert(i, s);
            out.push((kind, name.to_string(), want, i));
        }
    }
    // places are only sure when nothing is inserted before them any more
    out.extend(placed.iter().filter_map(|s| find(&tracks, s)).map(|(t, i)| (kind, name.to_string(), t, i)));
    (tracks, out)
}

impl Nla {
    pub fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(a) = menus(ui, app, "dope", CMDS) {
            self.todo = Some(a);
        }
        ui.separator();
        ui.toggle_value(&mut self.all, "All Objects").on_hover_text("Strips of everything, not only of the selection");
    }
    pub fn command(&mut self, id: &str) -> bool {
        self.todo = command(CMDS, id);
        self.todo.is_some()
    }
    pub fn modal(&self) -> bool {
        self.drag.is_some() || self.boxing.is_some()
    }
    pub fn hints(&self) -> Vec<Hint> {
        if self.drag.is_some() {
            return vec![("Ctrl", "No snapping".into()), ("0-9", "Type amount".into()), ("Click", "Confirm".into()), ("Esc", "Cancel".into())];
        }
        [("Drag", "Move"), ("Ends", "Trim"), ("Corners", "Blend"), ("S", "Stretch"), ("Shift+A", "Add action"), ("Y", "Split"), ("X", "Delete")].map(|(a, b)| (a, b.to_string())).into()
    }

    pub fn ui(&mut self, ui: &mut Ui, app: &mut App, canvas: &mut Canvas, area: Rect, id: Id, fit: &mut Option<bool>) {
        let id = id.with("nla");
        let full = canvas.rect;
        let side = !self.no_side && self.active.is_some() && full.width() > 420.0;
        if side {
            canvas.rect.max.x -= 216.0;
        }
        let d = app.session.doc.clone();
        let mut who: Vec<(Kind, String)> = vec![];
        {
            let mut add = |k: Kind, n: &str| {
                if anim(&d, k, n).is_some_and(|a| a.action.is_some() || !a.nla_tracks.is_empty()) && !who.contains(&(k, n.to_string())) {
                    who.push((k, n.into()));
                }
            };
            for (n, o) in d.objects.iter().filter(|(n, _)| self.all || d.selection.objects.contains(*n)) {
                add(Kind::Object, n);
                match &o.data {
                    ObjectData::Camera(c) => add(Kind::Camera, c),
                    ObjectData::Light(c) => add(Kind::Light, c),
                    _ => {}
                }
            }
            add(Kind::Scene, "Scene");
        }
        let mut lines: Vec<(usize, Line)> = vec![];
        for (w, (k, n)) in who.iter().enumerate() {
            lines.push((w, Line::Head));
            if self.closed.contains(&(*k, n.clone())) {
                continue;
            }
            let a = anim(&d, *k, n).unwrap();
            lines.extend(a.action.clone().map(|a| (w, Line::Action(a))));
            lines.extend((0..a.nla_tracks.len()).rev().map(|t| (w, Line::Track(t))));
        }
        let height = lines.len() as f32 * ROW;
        canvas.center.y -= Canvas::scroll(ui, area);
        canvas.navigate(ui);
        canvas.clamp_rows(height);
        let exists = |r: &Ref| anim(&d, r.0, &r.1).is_some_and(|a| a.nla_tracks.get(r.2).is_some_and(|t| r.3 < t.strips.len()));
        self.selected.retain(|r| exists(r));
        self.active = self.active.take().filter(|r| exists(r));
        // bars
        let mut bars: Vec<(Ref, Span, usize)> = vec![];
        for (i, (w, l)) in lines.iter().enumerate() {
            if let Line::Track(t) = l {
                let (k, n) = &who[*w];
                bars.extend(anim(&d, *k, n).unwrap().nla_tracks[*t].strips.iter().enumerate().map(|(j, s)| ((*k, n.clone(), *t, j), span(s, i as i32), i)));
            }
        }
        if let Some(sel) = fit.take() {
            let mut b = Rect::NOTHING;
            for (r, s, _) in bars.iter().filter(|b| !sel || self.selected.is_empty() || self.selected.contains(&b.0)) {
                let _ = r;
                b.extend_with(pos2(s.start, 0.0));
                b.extend_with(pos2(s.end, 1.0));
            }
            if !b.is_finite() {
                b = Rect::from_x_y_ranges(d.scene.frame_start as f32..=d.scene.frame_end as f32, 0.0..=1.0);
            }
            canvas.fit(b, 30.0);
        }
        let c = *canvas;
        let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
        let line = |i: usize| Rect::from_min_max(pos2(c.rect.left(), c.y(i as f32 * ROW)), pos2(c.rect.right(), c.y((i + 1) as f32 * ROW)));
        for (i, (_, l)) in lines.iter().enumerate() {
            let ground = match l { Line::Head => Color32::from_rgb(0x24, 0x2d, 0x37), Line::Action(_) => Color32::from_rgb(0x33, 0x29, 0x1a), Line::Track(_) => Color32::from_gray(0x20) };
            p.rect_filled(line(i).shrink2(vec2(0.0, 0.5)), 0.0, ground);
        }
        time_grid(&p, &c, d.scene.frame_start as f32, d.scene.frame_end as f32);
        let back = back(ui, &c, id);
        let mouse = ui.input(|i| i.pointer.latest_pos());
        let place_of = |s: &Span, i: usize| Rect::from_min_max(pos2(c.x(s.start), line(i).top() + 2.0), pos2(c.x(s.end), line(i).bottom() - 2.0));
        // the action's own range, faint
        for (i, (_, l)) in lines.iter().enumerate() {
            if let Line::Action(a) = l {
                if let Some((x, y)) = d.actions.get(a).and_then(|a| a.range()) {
                    let r = Rect::from_min_max(pos2(c.x(x), line(i).top() + 4.0), pos2(c.x(y), line(i).bottom() - 4.0));
                    p.rect_filled(r, 3.0, Color32::from_rgb(0xc8, 0x80, 0x20).gamma_multiply(0.4));
                }
            }
        }
        let busy = self.drag.is_some() || self.boxing.is_some() || self.menu.is_some();
        // a drag is noticed some pixels late: what counts is where the button went down
        let hold = ui.input(|i| if i.pointer.primary_down() { i.pointer.press_origin() } else { None });
        let hot = hold.or(mouse).filter(|m| !busy && c.rect.contains(*m) && on_top(ui, *m)).and_then(|m| bars.iter().rev().find_map(|(r, s, i)| Some((r.clone(), part(place_of(s, *i), m, &c, s)?))));
        for (r, s, i) in &bars {
            let q = place_of(s, *i);
            if !q.expand(4.0).intersects(c.rect) {
                continue;
            }
            let a = anim(&d, r.0, &r.1).unwrap();
            let strip = &a.nla_tracks[r.2].strips[r.3];
            let color = match strip.blend_type { NlaBlend::Replace | NlaBlend::Combine => Color32::from_rgb(0x58, 0x8a, 0xd0), _ => Color32::from_rgb(0x9a, 0x6c, 0xd0) };
            let label = if strip.name.is_empty() { &strip.action } else { &strip.name };
            bar(&p, q, &c, s, color, label, self.selected.contains(r), self.active.as_ref() == Some(r), strip.mute || a.nla_tracks[r.2].mute, hot.as_ref().filter(|h| h.0 == *r).map(|h| h.1), |_, _| {});
            // where repeats begin
            let one = (strip.action_frame_end - strip.action_frame_start) * strip.scale;
            if strip.repeat > 1.0 && one * c.scale.x > 6.0 {
                for n in 1..strip.repeat.ceil() as i32 {
                    p.vline(c.x(strip.frame_start + n as f32 * one), q.shrink(3.0).y_range(), Stroke::new(1.0, Color32::from_white_alpha(80)));
                }
            }
            if strip.influence < 1.0 {
                p.hline(q.x_range(), egui::lerp(q.bottom()..=q.top(), strip.influence), Stroke::new(1.0, theme::ACTIVE.gamma_multiply(0.7)));
            }
        }
        time_ruler(ui, app, &c, id);
        playhead(ui, app, &c);
        if lines.is_empty() {
            empty(&p, c.rect, "No actions here", "Select an animated object, or add one with Shift+A");
        }

        if let (Some((_, p)), false) = (&hot, busy) {
            cursor(ui, *p);
        }
        let mods = ui.input(|i| i.modifiers);
        let points: Vec<f32> = {
            let mut v = vec![d.scene.frame_current, d.scene.frame_start as f32, d.scene.frame_end as f32];
            v.extend(bars.iter().filter(|b| !self.selected.contains(&b.0)).flat_map(|b| [b.1.start, b.1.end]));
            v
        };
        let base = |s: &HashSet<Ref>| -> (HashMap<String, Span>, HashMap<String, Ref>) { (bars.iter().filter(|b| s.contains(&b.0)).map(|b| (text(&b.0), b.1)).collect(), s.iter().map(|r| (text(r), r.clone())).collect()) };
        if !busy {
            if let (true, Some((r, _))) = (back.clicked() || back.drag_started_by(PointerButton::Primary), &hot) {
                if mods.shift && back.clicked() && self.selected.contains(r) {
                    self.selected.remove(r);
                } else {
                    if !mods.shift && (back.clicked() || !self.selected.contains(r)) {
                        self.selected.clear();
                    }
                    self.selected.insert(r.clone());
                    self.active = Some(r.clone());
                }
            } else if back.clicked() && !mods.shift {
                self.selected.clear();
                self.active = None;
            }
            if back.drag_started_by(PointerButton::Primary) {
                match &hot {
                    Some((r, part)) => {
                        let set = if *part == Part::Body { self.selected.clone() } else { [r.clone()].into() };
                        let (b, refs) = base(&set);
                        self.drag = Some((BarDrag::mouse(ui, id, *part, b, points.clone(), ROW), refs, "Move Strips"));
                    }
                    None => self.boxing = Some(BoxSelect::from(ui.input(|i| i.pointer.press_origin()).unwrap_or_default())),
                }
            }
            if let (true, Some(m)) = (back.clicked_by(PointerButton::Secondary), mouse) {
                if let Some((r, _)) = &hot {
                    if !self.selected.contains(r) {
                        self.selected = [r.clone()].into();
                    }
                    self.active = Some(r.clone());
                }
                self.menu = Some((m, false));
            }
        }
        if let Some(mut b) = self.boxing.take() {
            match b.update(ui, c.rect) {
                Boxing::Going => self.boxing = Some(b),
                Boxing::Cancelled => {}
                Boxing::Done(r, how) => {
                    let hit: Vec<Ref> = bars.iter().filter(|b| place_of(&b.1, b.2).intersects(r)).map(|b| b.0.clone()).collect();
                    if how == Pick::Set {
                        self.selected.clear();
                    }
                    for h in hit {
                        if how == Pick::Remove { drop(self.selected.remove(&h)) } else { drop(self.selected.insert(h)) }
                    }
                }
            }
        }
        if let Some((mut g, refs, label)) = self.drag.take() {
            let (sh, phase) = g.update(ui, &c, id);
            if phase == Phase::Cancelled {
                app.cancel_edit();
                self.selected = refs.into_values().collect();
            } else {
                let start = if app.editing() { app.before_edit().clone() } else { d.clone() };
                let same = sh.by == 0.0 && sh.rows == 0 && sh.scale.is_none_or(|s| s.1 == 1.0);
                let owners: HashSet<(Kind, String)> = refs.values().map(|r| (r.0, r.1.clone())).collect();
                if !same || app.editing() {
                    let mut now = vec![];
                    app.edit(label, |d| {
                        for (k, n) in &owners {
                            let Some(old) = anim(&start, *k, n) else { continue };
                            let (t, sel) = moved(old, *k, n, &refs, &sh, label.starts_with("Dup"), phase == Phase::Done);
                            if let Ok(a) = d.animation_mut(*k, n) {
                                a.nla_tracks = t;
                            }
                            now.extend(sel);
                        }
                    });
                    self.active = now.first().cloned().filter(|_| now.len() == 1).or(self.active.take());
                    self.selected = now.into_iter().collect();
                }
                if phase == Phase::Done {
                    app.finish_edit();
                } else {
                    self.drag = Some((g, refs, label));
                }
            }
        }

        self.list(ui, app, &who, &lines, area.with_min_y(area.top() + RULER), &c, id);
        ui.painter().rect_filled(area.with_max_y(area.top() + RULER), 0.0, Color32::from_gray(0x17));
        super::scroll_bar(ui, canvas, height, id);

        if let Some((at, adding)) = self.menu {
            let mut open = true;
            let mut pick = None;
            popup(ui, id.with(adding), at, &mut open, |ui| {
                if adding {
                    for (n, a) in &d.actions {
                        if let Some(r) = a.range() {
                            if item(ui, n, &format!("{} frames", short(r.1 - r.0))) {
                                pick = Some(n.clone());
                            }
                        }
                    }
                    if d.actions.is_empty() {
                        ui.label("There are no actions yet");
                    }
                } else if let Some(a) = context(ui, app, "dope", CMDS, if self.selected.is_empty() { &["Select", "Track"] } else { &["Strip"] }) {
                    self.todo = Some(a);
                }
            });
            if let Some(a) = pick {
                self.add(app, &a, &who);
            }
            if !open {
                self.menu = None;
            }
        }
        if let Some(a) = self.todo.take() {
            match a {
                Act::ViewAll => *fit = Some(false),
                Act::ViewSelected => *fit = Some(true),
                Act::Side => self.no_side = !self.no_side,
                Act::All => self.selected = bars.iter().map(|b| b.0.clone()).collect(),
                Act::None => self.selected.clear(),
                Act::Invert => self.selected = bars.iter().filter(|b| !self.selected.contains(&b.0)).map(|b| b.0.clone()).collect(),
                Act::Box => self.boxing = Some(BoxSelect::waiting()),
                Act::Add => self.menu = Some((mouse.filter(|m| c.rect.contains(*m)).unwrap_or(c.rect.center()), true)),
                Act::Marker => app.add_marker(),
                Act::PushDown => match who.iter().find(|w| anim(&d, w.0, &w.1).is_some_and(|a| a.action.is_some())) {
                    Some((k, n)) => push_down(app, *k, n),
                    None => app.say(MessageKind::Info, "No selected object has an action"),
                },
                Act::Move | Act::Scale | Act::Duplicate if !self.selected.is_empty() => {
                    app.finish_edit();
                    let (b, refs) = base(&self.selected);
                    let label = match a { Act::Scale => "Stretch Strips", Act::Duplicate => "Duplicate Strips", _ => "Move Strips" };
                    self.drag = Some((BarDrag::key(ui, id, &c, a == Act::Scale, b.values().map(|s| s.start).fold(f32::INFINITY, f32::min), b, points, ROW), refs, label));
                }
                a => self.change(app, a, &who),
            }
        }
        if side {
            self.panel(ui, app, full.with_min_x(c.rect.right()));
        }
    }
    fn add(&mut self, app: &mut App, action: &str, who: &[(Kind, String)]) {
        let d = &app.session.doc;
        let to = who.iter().find(|w| w.0 == Kind::Object && Some(&w.1) == d.selection.active.as_ref()).cloned().or(d.selection.active.clone().map(|a| (Kind::Object, a))).or(who.first().cloned());
        let Some((k, n)) = to else {
            app.say(MessageKind::Info, "Select the object that should play the action");
            return;
        };
        let s = strip_of(d, action, Some(d.scene.frame_current.round()));
        app.finish_edit();
        let r = app.edit("Add Strip", |d| d.animation_mut(k, &n).ok().map(|a| place(&mut a.nla_tracks, s, 0)));
        app.finish_edit();
        if let Some((t, i)) = r {
            self.active = Some((k, n.clone(), t, i));
            self.selected = [(k, n, t, i)].into();
        }
    }
    /// Commands that change the document at once.
    fn change(&mut self, app: &mut App, act: Act, who: &[(Kind, String)]) {
        let needs = !matches!(act, Act::NewTrack | Act::Tidy);
        if needs && self.selected.is_empty() {
            app.say(MessageKind::Info, "No strip is selected");
            return;
        }
        let frame = app.session.doc.scene.frame_current;
        let sel = self.selected.clone();
        let label = match act { Act::Split => "Split Strips", Act::Mute => "Mute Strips", Act::Delete => "Delete Strips", Act::Up | Act::Down => "Move Strips", Act::NewTrack => "Add Track", _ => "Remove Empty Tracks" };
        let muted = sel.iter().all(|r| anim(&app.session.doc, r.0, &r.1).is_some_and(|a| a.nla_tracks[r.2].strips[r.3].mute));
        app.finish_edit();
        let mut now: Vec<Ref> = vec![];
        app.edit(label, |d| {
            for (k, n) in who {
                let Ok(a) = d.animation_mut(*k, n) else { continue };
                let mut kept = vec![];
                let mine: Vec<(usize, usize)> = sel.iter().filter(|r| r.0 == *k && r.1 == *n).map(|r| (r.2, r.3)).collect();
                match act {
                    Act::NewTrack => {
                        let name = unique_name("NlaTrack", |n| a.nla_tracks.iter().any(|t| t.name == n));
                        a.nla_tracks.push(NlaTrack { name, ..Default::default() });
                    }
                    Act::Tidy => a.nla_tracks.retain(|t| !t.strips.is_empty()),
                    Act::Mute => mine.iter().for_each(|(t, i)| a.nla_tracks[*t].strips[*i].mute = !muted),
                    _ => {
                        let mut taken = vec![];
                        for t in 0..a.nla_tracks.len() {
                            for i in (0..a.nla_tracks[t].strips.len()).rev().filter(|i| mine.contains(&(t, *i))).collect::<Vec<_>>() {
                                taken.push((t, a.nla_tracks[t].strips.remove(i)));
                            }
                        }
                        for (t, s) in taken {
                            match act {
                                Act::Split if frame > s.frame_start && frame < s.frame_end => {
                                    let cut = s.action_frame_start + (frame - s.frame_start) / s.scale.max(1e-3);
                                    let (mut x, mut y) = (s.clone(), s);
                                    if (x.repeat - 1.0).abs() < 1e-3 {
                                        x.action_frame_end = cut;
                                        y.action_frame_start = cut;
                                    } else {
                                        let len = (x.action_frame_end - x.action_frame_start) * x.scale;
                                        x.repeat = (frame - x.frame_start) / len;
                                        y.repeat = (y.frame_end - frame) / len;
                                    }
                                    (x.frame_end, x.blend_out) = (frame, 0.0);
                                    (y.frame_start, y.blend_in) = (frame, 0.0);
                                    kept.push(y.clone());
                                    place(&mut a.nla_tracks, x, t);
                                    place(&mut a.nla_tracks, y, t);
                                }
                                Act::Split => drop(place(&mut a.nla_tracks, s, t)),
                                Act::Up | Act::Down => {
                                    kept.push(s.clone());
                                    place(&mut a.nla_tracks, s, if act == Act::Up { t + 1 } else { t.saturating_sub(1) });
                                }
                                _ => {}
                            }
                        }
                    }
                }
                now.extend(kept.iter().filter_map(|s| find(&a.nla_tracks, s)).map(|(t, i)| (*k, n.clone(), t, i)));
            }
        });
        app.finish_edit();
        if act != Act::Mute {
            self.active = now.first().cloned().filter(|_| now.len() == 1);
            self.selected = now.into_iter().collect();
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn list(&mut self, ui: &mut Ui, app: &mut App, who: &[(Kind, String)], lines: &[(usize, Line)], area: Rect, c: &Canvas, id: Id) {
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        p.rect_filled(area, 0.0, theme::PANEL);
        let d = app.session.doc.clone();
        for (i, (w, l)) in lines.iter().enumerate() {
            let r = Rect::from_min_max(pos2(area.left(), c.y(i as f32 * ROW)), pos2(area.right(), c.y((i + 1) as f32 * ROW)));
            let seen = r.intersect(p.clip_rect());
            if seen.height() < 3.0 {
                continue;
            }
            let (k, n) = &who[*w];
            let resp = ui.interact(seen, id.with(("line", i)), Sense::click());
            let small = |ui: &Ui, right: f32, text: &str, tip: &str| {
                let g = p.layout_no_wrap(text.into(), font(11.0), theme::TEXT);
                let b = Rect::from_min_max(pos2(right - g.size().x - 10.0, r.top() + 4.0), pos2(right, r.bottom() - 4.0));
                let q = ui.interact(b.intersect(seen), id.with(("small", i, text)), Sense::click());
                q.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{text} {n}")));
                p.rect_filled(b, 3.0, if q.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
                p.galley(b.center() - g.size() * 0.5, g, theme::TEXT);
                q.on_hover_text(tip).clicked()
            };
            let words = |x: f32, right: f32, t: &str, color: Color32| text_in(&p, Rect::from_min_max(pos2(r.left() + x, r.top()), pos2(right, r.bottom())), Align2::LEFT_CENTER, t, 12.0, color);
            match l {
                Line::Head => {
                    p.rect_filled(r.shrink2(vec2(0.0, 0.5)), 0.0, Color32::from_rgb(0x2f, 0x40, 0x52));
                    let key = (*k, n.clone());
                    let open = !self.closed.contains(&key);
                    crate::editors::keys::sign(&p, Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(16.0, ROW)), crate::editors::keys::Sign::Fold(open), theme::TEXT_DIM);
                    words(22.0, r.right(), &if *k == Kind::Object || *k == Kind::Scene { n.clone() } else { format!("{n} ({})", k.label()) }, theme::TEXT);
                    if resp.clicked() {
                        if open { self.closed.insert(key); } else { self.closed.remove(&key); }
                    }
                }
                Line::Action(a) => {
                    p.rect_filled(r.shrink2(vec2(0.0, 0.5)), 0.0, Color32::from_rgb(0x5c, 0x43, 0x1d));
                    if small(ui, r.right() - 4.0, "Push Down", "Turn the action into a strip, so that another one can be made on top") {
                        push_down(app, *k, n);
                    }
                    words(16.0, r.right() - 76.0, a, theme::TEXT);
                }
                Line::Track(t) => {
                    let Some(track) = anim(&d, *k, n).and_then(|a| a.nla_tracks.get(*t)) else { continue };
                    let b = Rect::from_min_size(pos2(r.right() - 22.0, r.top()), vec2(18.0, ROW));
                    let q = ui.interact(b.intersect(seen), id.with(("mute", i)), Sense::click());
                    crate::editors::keys::sign(&p, b, crate::editors::keys::Sign::Mute(track.mute), theme::TEXT);
                    if q.on_hover_text("Off: this track does not play").clicked() {
                        app.finish_edit();
                        app.edit("Mute Track", |d| drop(d.animation_mut(*k, n).map(|a| a.nla_tracks[*t].mute = !track.mute)));
                        app.finish_edit();
                    }
                    words(16.0, b.left(), &track.name, if track.mute { theme::TEXT_DIM } else { theme::TEXT });
                    egui::Popup::context_menu(&resp).show(|ui| {
                        let mut name = track.name.clone();
                        if ui.text_edit_singleline(&mut name).changed() {
                            app.edit("Rename Track", |d| drop(d.animation_mut(*k, n).map(|a| a.nla_tracks[*t].name = name)));
                        }
                        let count = anim(&d, *k, n).map_or(0, |a| a.nla_tracks.len());
                        for (l, to) in [("Move Up", t + 1), ("Move Down", t.wrapping_sub(1))] {
                            if to < count && item(ui, l, "") {
                                app.finish_edit();
                                app.edit("Move Track", |d| drop(d.animation_mut(*k, n).map(|a| a.nla_tracks.swap(*t, to))));
                                app.finish_edit();
                            }
                        }
                        if item(ui, "Delete Track", "") {
                            app.finish_edit();
                            app.edit("Delete Track", |d| drop(d.animation_mut(*k, n).map(|a| a.nla_tracks.remove(*t))));
                            app.finish_edit();
                        }
                    });
                }
            }
        }
        p.vline(area.right(), area.y_range(), Stroke::new(1.0, Color32::from_gray(0x18)));
    }
    /// All settings of the active strip.
    fn panel(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        ui.painter().rect_filled(r, 0.0, theme::PANEL);
        let Some((k, n, t, i)) = self.active.clone() else { return };
        let Some(old) = anim(&app.session.doc, k, &n).and_then(|a| a.nla_tracks.get(t)?.strips.get(i)).cloned() else { return };
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("nla side").max_rect(r.shrink(8.0)));
        ui.set_clip_rect(r);
        let mut s = old.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            let set = |x: &mut f32, v: Option<f64>| {
                v.map(|v| *x = v as f32).is_some()
            };
            widgets::section(ui, "Strip", true, |ui| {
                text_row(ui, "Name", &s.name, &old.action).into_iter().for_each(|v| s.name = v);
                if let Some(v) = num_row(ui, "Start", s.frame_start as f64, "fr /0.2") {
                    s.frame_end += v as f32 - s.frame_start;
                    s.frame_start = v as f32;
                }
                if let Some(v) = num_row(ui, "End", s.frame_end as f64, "fr /0.2") {
                    let n = Span { end: (v as f32).max(s.frame_start + 1.0), ..span(&s, 0) };
                    trim(&mut s, &n);
                }
                let mut fit = { let v = num_row(ui, "Action From", s.action_frame_start as f64, "fr /0.2"); set(&mut s.action_frame_start, v) };
                fit |= { let v = num_row(ui, "Action To", s.action_frame_end as f64, "fr /0.2"); set(&mut s.action_frame_end, v) };
                fit |= { let v = num_row(ui, "Slower", s.scale as f64, "0.01..1000 /0.01 .3"); set(&mut s.scale, v) };
                fit |= { let v = num_row(ui, "Repeat", s.repeat as f64, "0.01..10000 /0.05 .2"); set(&mut s.repeat, v) };
                if fit {
                    s.action_frame_end = s.action_frame_end.max(s.action_frame_start + 0.1);
                    fit_end(&mut s);
                }
                let list: Vec<String> = app.session.doc.actions.keys().cloned().collect();
                widgets::row(ui, "Action", |ui, r| if let Some(Some(n)) = widgets::pick(ui, ui.scope_id().with("action"), r, icons::Icon::Action, Some(&s.action), "Action", &list, None) { s.action = n });
            });
            widgets::section(ui, "Mixing", true, |ui| {
                let mode = json!(s.blend_type);
                if let Some(v) = choice_row(ui, "Mode", mode.as_str().unwrap_or(""), &[("REPLACE", "Replace"), ("COMBINE", "Combine"), ("ADD", "Add"), ("SUBTRACT", "Subtract"), ("MULTIPLY", "Multiply")]) {
                    s.blend_type = serde_json::from_value(json!(v)).unwrap_or(s.blend_type);
                }
                let v = num_row(ui, "Influence", s.influence as f64, "0..1 ~0..1 .3");
                set(&mut s.influence, v);
                let len = s.frame_end - s.frame_start;
                let v = num_row(ui, "Blend In", s.blend_in as f64, "0.. fr /0.1");
                set(&mut s.blend_in, v);
                let v = num_row(ui, "Blend Out", s.blend_out as f64, "0.. fr /0.1");
                set(&mut s.blend_out, v);
                s.blend_in = s.blend_in.clamp(0.0, len.max(0.0));
                s.blend_out = s.blend_out.clamp(0.0, (len - s.blend_in).max(0.0));
                check_row(ui, "Hold at End", s.hold).into_iter().for_each(|v| s.hold = v);
                check_row(ui, "Muted", s.mute).into_iter().for_each(|v| s.mute = v);
                if let Some(v) = text_row(ui, "Only Bones", &s.bones.join(", "), "all") {
                    s.bones = v.split(',').map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect();
                }
            });
        });
        if s != old {
            app.edit("Change Strip", |d| {
                if let Some(x) = d.animation_mut(k, &n).ok().and_then(|a| a.nla_tracks.get_mut(t)?.strips.get_mut(i)) {
                    *x = s;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn strip(a: f32, b: f32) -> NlaStrip {
        NlaStrip { action: "Walk".into(), frame_start: a, frame_end: b, action_frame_start: 1.0, action_frame_end: 1.0 + b - a, ..Default::default() }
    }
    #[test]
    fn strips_move_between_tracks_and_never_overlap() {
        let a = AnimData { nla_tracks: vec![NlaTrack { strips: vec![strip(1.0, 20.0), strip(30.0, 50.0)], ..Default::default() }, NlaTrack { strips: vec![strip(10.0, 40.0)], ..Default::default() }], ..Default::default() };
        let refs: HashMap<String, Ref> = [("x".to_string(), (Kind::Object, "Box".to_string(), 0, 1))].into();
        let sh = Shift { part: Part::Body, by: -5.0, rows: -1, scale: None };
        let (t, now) = moved(&a, Kind::Object, "Box", &refs, &sh, false, true);
        assert_eq!(now, [(Kind::Object, "Box".to_string(), 2, 0)]);
        // no room on the upper track: a third one is made
        assert_eq!(t.iter().map(|t| t.strips.len()).collect::<Vec<_>>(), [1, 1, 1]);
        assert_eq!((t[2].strips[0].frame_start, t[2].strips[0].frame_end), (25.0, 45.0));
        let (t, _) = moved(&a, Kind::Object, "Box", &refs, &Shift { part: Part::Right, by: 10.0, rows: 0, scale: None }, false, true);
        assert_eq!((t[0].strips[1].frame_end, t[0].strips[1].action_frame_end), (60.0, 31.0));
        let (t, _) = moved(&a, Kind::Object, "Box", &refs, &Shift { part: Part::Body, by: 0.0, rows: 0, scale: Some((30.0, 2.0)) }, false, true);
        assert_eq!((t[0].strips[1].frame_end, t[0].strips[1].scale), (70.0, 2.0));
    }
}
