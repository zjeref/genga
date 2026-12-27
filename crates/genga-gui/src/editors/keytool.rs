//! Commands and drags on keyframes, common to graph editor and dope sheet.
#![allow(dropping_copy_types)]

use super::keys::*;
use crate::{app::MessageKind, canvas::*, *};
use egui::{Id, Key, Pos2, Rect, Ui, pos2, vec2};
use genga_core::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    ViewAll, ViewSelected, Side, All, None, Invert, Box, SameTime, Before, After, Whole, Move, Scale, Rotate, Duplicate, Delete, Copy, Paste, Insert, InsertChosen, Interpolation, Handles,
    ToFrames, ToPlayhead, Mirror, JumpTo, Smooth, Clean, Decimate, Bake, DeleteChannels, MuteChannels, LockChannels, Outside, HideChannels, HideOthers, ShowAll, Constant, Linear, Cyclic, NotCyclic, Noise, Marker,
}
macro_rules! common {
    ($($more:expr),* $(,)?) => {
        &[
            Cmd(Act::ViewAll, "View", "Frame All", "Home", "frame_all"),
            Cmd(Act::ViewSelected, "View", "Frame Selected", "Period", "frame_selected"),
            Cmd(Act::JumpTo, "View", "Playhead to Selected", "Ctrl+G", "jump_to"),
            Cmd(Act::Side, "View", "-Side Panel", "N", "sidebar"),
            Cmd(Act::All, "Select", "All", "A", "select_all"),
            Cmd(Act::None, "Select", "None", "Alt+A", "select_none"),
            Cmd(Act::Invert, "Select", "Invert", "Ctrl+I", "select_invert"),
            Cmd(Act::Box, "Select", "Box Select", "B", "select_box"),
            Cmd(Act::Whole, "Select", "-Whole Channels", "L", "whole"),
            Cmd(Act::SameTime, "Select", "Same Time", "K", "same_time"),
            Cmd(Act::Before, "Select", "Before Playhead", "BracketLeft", "before"),
            Cmd(Act::After, "Select", "After Playhead", "BracketRight", "after"),
            Cmd(Act::Insert, "Key", "Insert in All Channels", "I", "insert"),
            Cmd(Act::InsertChosen, "Key", "Insert in Picked Channels", "Shift+I", "insert_chosen"),
            Cmd(Act::Move, "Key", "-Move", "G", "move"),
            Cmd(Act::Scale, "Key", "Scale", "S", "scale"),
            $($more,)*
            Cmd(Act::Duplicate, "Key", "Duplicate", "Shift+D", "duplicate"),
            Cmd(Act::Copy, "Key", "-Copy", "Ctrl+C", "copy"),
            Cmd(Act::Paste, "Key", "Paste at Playhead", "Ctrl+V", "paste"),
            Cmd(Act::Delete, "Key", "Delete", "X, Delete", "delete"),
            Cmd(Act::Interpolation, "Key", "-Interpolation...", "T", "interpolation"),
            Cmd(Act::Handles, "Key", "Handle Type...", "V", "handles"),
            Cmd(Act::ToFrames, "Key", "-Snap to Whole Frames", "", "to_frames"),
            Cmd(Act::ToPlayhead, "Key", "Snap to Playhead", "", "to_playhead"),
            Cmd(Act::Mirror, "Key", "Mirror at Playhead", "Ctrl+M", "mirror"),
            Cmd(Act::Smooth, "Key", "-Smooth", "Alt+O", "smooth"),
            Cmd(Act::Clean, "Key", "Clean", "", "clean"),
            Cmd(Act::Decimate, "Key", "Decimate...", "", "decimate"),
            Cmd(Act::Bake, "Key", "Bake to Every Frame", "", "bake"),
            Cmd(Act::MuteChannels, "Channel", "Mute or Unmute", "Shift+W", "mute_channels"),
            Cmd(Act::LockChannels, "Channel", "Lock or Unlock", "Ctrl+Alt+L", "lock_channels"),
            Cmd(Act::Constant, "Channel", "-Hold Value Outside of Keys", "", "constant"),
            Cmd(Act::Linear, "Channel", "Go on Straight Outside of Keys", "", "linear"),
            Cmd(Act::Cyclic, "Channel", "-Repeat Forever", "", "cyclic"),
            Cmd(Act::NotCyclic, "Channel", "Do Not Repeat", "", "not_cyclic"),
            Cmd(Act::Noise, "Channel", "Add Noise", "", "noise"),
            Cmd(Act::DeleteChannels, "Channel", "-Delete Channels", "", "delete_channels"),
            Cmd(Act::Marker, "Marker", "Add at Playhead", "", "marker"),
        ]
    };
}
pub const GRAPH: &[Cmd<Act>] = common!(
    Cmd(Act::Rotate, "Key", "Rotate", "R", "rotate"),
    Cmd(Act::Outside, "Channel", "Extrapolation...", "Shift+E", "extrapolation"),
    Cmd(Act::HideChannels, "Channel", "-Hide", "H", "hide"),
    Cmd(Act::HideOthers, "Channel", "Hide Others", "Shift+H", "hide_others"),
    Cmd(Act::ShowAll, "Channel", "Show All", "Alt+H", "show_all"),
);
pub const DOPE: &[Cmd<Act>] = common!();

/// What the editor shows right now.
pub struct View<'a> {
    pub canvas: Canvas,
    pub id: Id,
    pub src: &'a [Source],
    /// listed and visible curves
    pub curves: &'a [(u32, u32)],
    /// value on the canvas = value * .0 + .1
    pub maps: &'a HashMap<CurveId, (f32, f32)>,
    /// values can be moved, not only times
    pub graph: bool,
}
impl View<'_> {
    pub fn info(&self, c: (u32, u32)) -> &Info {
        &self.src[c.0 as usize].info[c.1 as usize]
    }
    fn curve<'a>(&self, d: &'a Doc, c: (u32, u32)) -> Option<&'a FCurve> {
        self.src[c.0 as usize].curves(d).get(c.1 as usize)
    }
    fn map(&self, id: CurveId) -> (f32, f32) {
        self.maps.get(&id).copied().unwrap_or((1.0, 0.0))
    }
    /// Box around the selected keys, on the canvas.
    pub fn bounds(&self, d: &Doc, k: &Keys, selected: bool) -> Rect {
        let mut b = Rect::NOTHING;
        for c in self.curves {
            let id = self.info(*c).id;
            let (s, o) = self.map(id);
            for q in self.curve(d, *c).into_iter().flat_map(|c| &c.keyframes) {
                if !selected || k.sel.contains_key(&(id, at(q.frame))) {
                    b.extend_with(pos2(q.frame, q.value * s + o));
                }
            }
        }
        b
    }
}

#[derive(Default)]
pub enum Doing {
    #[default]
    Idle,
    Box(BoxSelect),
    Grab { grab: Grab, base: Keys2, pivot: Pos2, copy: bool },
    /// thin out by moving the mouse sideways
    Decimate { from: f32, base: Keys2 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Menu {
    Context,
    How,
    Handles,
    Outside,
}
#[derive(Default)]
pub struct Tool {
    pub mode: Doing,
    pub menu: Option<(Pos2, Menu)>,
}

impl Tool {
    pub fn idle(&self) -> bool {
        matches!(self.mode, Doing::Idle)
    }
    /// Start moving the selected keys with the pressed mouse button.
    pub fn drag(&mut self, ui: &Ui, d: &Doc, k: &Keys, v: &View) {
        let Some(base) = begin(d, v.src, k) else { return };
        let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
        self.mode = Doing::Grab { grab: Grab::drag(ui, v.id, start, (!v.graph).then_some(0)), base, pivot: v.canvas.world(start), copy: false };
    }
    /// Do a command. Those about the view and the side panel are left to the editor.
    pub fn act(&mut self, ui: &Ui, app: &mut App, k: &mut Keys, v: &View, act: Act) {
        let frame = app.session.doc.scene.frame_current;
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|p| v.canvas.rect.contains(*p)).unwrap_or(v.canvas.rect.center());
        let count = k.sel.len();
        let free = |k: &Keys| -> Vec<(u32, u32)> { v.curves.iter().copied().filter(|c| !k.locked.contains(&v.info(*c).id)).collect() };
        let step = |app: &mut App, label: &str, f: &mut dyn FnMut(&mut Doc)| {
            app.finish_edit();
            app.edit(label, |d| f(d));
            app.finish_edit();
        };
        // X over the list deletes channels
        let over_list = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| p.x < v.canvas.rect.left());
        let act = if act == Act::Delete && over_list && !k.chosen.is_empty() { Act::DeleteChannels } else { act };
        let needs = matches!(act, Act::Move | Act::Scale | Act::Rotate | Act::Duplicate | Act::Delete | Act::Copy | Act::Interpolation | Act::Handles | Act::ToFrames | Act::ToPlayhead | Act::Mirror | Act::JumpTo | Act::Smooth | Act::Clean | Act::Decimate | Act::Bake);
        if needs && count == 0 {
            app.say(MessageKind::Info, "No key is selected");
            return;
        }
        let picked: HashSet<CurveId> = if k.chosen.is_empty() { k.sel.keys().map(|s| s.0).collect() } else { k.chosen.clone() };
        let channels = matches!(act, Act::DeleteChannels | Act::MuteChannels | Act::LockChannels | Act::HideChannels | Act::HideOthers | Act::Constant | Act::Linear | Act::Cyclic | Act::NotCyclic | Act::Noise | Act::InsertChosen);
        if channels && picked.is_empty() {
            app.say(MessageKind::Info, "No channel is picked in the list");
            return;
        }
        let each_picked = |app: &mut App, label: &str, f: &mut dyn FnMut(&mut FCurve)| {
            step(app, label, &mut |d| {
                for (a, list) in curves_of(v.src, &all(v.src)) {
                    let list: Vec<usize> = list.iter().filter(|c| picked.contains(&c.1)).map(|c| c.0).collect();
                    if let (false, Ok(action)) = (list.is_empty(), d.action_mut(&a)) {
                        list.iter().for_each(|i| drop(action.fcurves.get_mut(*i).map(&mut *f)));
                    }
                }
            });
        };
        let pick = |k: &mut Keys, d: &Doc, f: &dyn Fn(CurveId, &Keyframe) -> bool| {
            k.sel.clear();
            for c in free(k) {
                let id = v.info(c).id;
                for q in v.curve(d, c).into_iter().flat_map(|c| &c.keyframes) {
                    if f(id, q) {
                        k.sel.insert((id, at(q.frame)), KEY);
                    }
                }
            }
        };
        match act {
            Act::ViewAll | Act::ViewSelected | Act::Side => {}
            Act::All => pick(k, &app.session.doc, &|_, _| true),
            Act::None => k.sel.clear(),
            Act::Invert => {
                let old = k.sel.clone();
                pick(k, &app.session.doc, &|id, q| !old.contains_key(&(id, at(q.frame))));
            }
            Act::Whole => {
                let on: HashSet<CurveId> = k.sel.keys().map(|s| s.0).chain(k.chosen.iter().copied()).collect();
                pick(k, &app.session.doc, &|id, _| on.contains(&id));
            }
            Act::SameTime => {
                let on: HashSet<At> = if count > 0 { k.sel.keys().map(|s| s.1).collect() } else { [at(frame)].into() };
                pick(k, &app.session.doc, &|_, q| on.contains(&at(q.frame)));
            }
            Act::Before => pick(k, &app.session.doc, &|_, q| q.frame <= frame),
            Act::After => pick(k, &app.session.doc, &|_, q| q.frame >= frame),
            Act::Box => self.mode = Doing::Box(BoxSelect::waiting()),
            Act::Move | Act::Scale | Act::Rotate | Act::Duplicate => {
                app.finish_edit();
                let Some(base) = begin(&app.session.doc, v.src, k) else {
                    app.say(MessageKind::Info, "These channels are locked");
                    return;
                };
                let b = v.bounds(&app.session.doc, k, true);
                // the dope sheet scales from the playhead, the graph from the middle of the keys
                let pivot = if v.graph { b.center() } else { pos2(frame, 0.0) };
                let mut at = v.canvas.at(pivot.x, pivot.y);
                if !v.graph {
                    at.y = mouse.y;
                }
                let kind = match act { Act::Scale => GrabKind::Scale, Act::Rotate => GrabKind::Rotate, _ => GrabKind::Move };
                self.mode = Doing::Grab { grab: Grab::key(ui, v.id, kind, at, (!v.graph).then_some(0)), base, pivot, copy: act == Act::Duplicate };
            }
            Act::Delete => {
                let mut n = 0;
                step(app, "Delete Keys", &mut |d| n = delete(d, v.src, k));
                app.say(MessageKind::Info, format!("Deleted {n} key(s)"));
            }
            Act::Copy => {
                if let Some(t) = copy(&app.session.doc, v.src, k) {
                    ui.ctx().copy_text(t);
                    app.say(MessageKind::Info, format!("Copied {count} key(s)"));
                }
            }
            Act::Paste => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Act::Insert | Act::InsertChosen => {
                let mut n = 0;
                k.sel.clear();
                step(app, "Insert Keys", &mut |d| n = insert(d, v.src, k, |c| act == Act::Insert || picked.contains(&c), frame));
                if n == 0 {
                    app.say(MessageKind::Info, "No channels to key; press I in the 3D view to animate the selection");
                }
            }
            Act::Interpolation => self.menu = Some((mouse, Menu::How)),
            Act::Handles => self.menu = Some((mouse, Menu::Handles)),
            Act::Outside => self.menu = Some((mouse, Menu::Outside)),
            Act::ToFrames | Act::ToPlayhead | Act::Mirror => {
                let Some(base) = begin(&app.session.doc, v.src, k) else { return };
                let before = app.session.doc.clone();
                step(app, if act == Act::Mirror { "Mirror Keys" } else { "Snap Keys" }, &mut |d| {
                    k.sel = transform(d, &before, &base, false, |_, p, part| match act {
                        Act::Mirror => [2.0 * frame - p[0], p[1]],
                        _ if part != KEY => p,
                        Act::ToFrames => [p[0].round(), p[1]],
                        _ => [frame, p[1]],
                    });
                });
            }
            Act::JumpTo => {
                let b = v.bounds(&app.session.doc, k, true);
                set_frame(app, b.center().x.round());
            }
            Act::Smooth => step(app, "Smooth Keys", &mut |d| each_curve(d, v.src, k, |c, on| genga_ops::domains::keys::smooth(c, on, 1.0, 1))),
            Act::Clean => {
                let mut n = 0;
                step(app, "Clean Keys", &mut |d| each_curve(d, v.src, k, |c, on| n += genga_ops::domains::keys::clean(c, on, 1e-3)));
                app.say(MessageKind::Info, format!("Removed {n} key(s) that did nothing"));
            }
            Act::Decimate => {
                app.finish_edit();
                if let Some(base) = begin(&app.session.doc, v.src, k) {
                    ui.memory_mut(|m| m.request_focus(v.id.with("grab")));
                    self.mode = Doing::Decimate { from: mouse.x, base };
                }
            }
            Act::Bake => step(app, "Bake Keys", &mut |d| {
                each_curve(d, v.src, k, |c, on| {
                    let t: Vec<f32> = c.keyframes.iter().zip(on).filter(|q| *q.1).map(|q| q.0.frame).collect();
                    if let (Some(a), Some(b)) = (t.first(), t.last()) {
                        // modifiers go on outside of the baked stretch
                        let m = c.modifiers.clone();
                        let plain = m.is_empty();
                        genga_ops::domains::keys::bake(c, *a, *b, 1.0);
                        if !plain && t.len() < on.len() {
                            c.modifiers = m;
                        }
                    }
                })
            }),
            Act::DeleteChannels => {
                step(app, "Delete Channels", &mut |d| {
                    for (a, list) in curves_of(v.src, &all(v.src)) {
                        let gone: Vec<usize> = list.iter().filter(|c| picked.contains(&c.1)).map(|c| c.0).collect();
                        if let (false, Ok(action)) = (gone.is_empty(), d.action_mut(&a)) {
                            let mut i = 0;
                            action.fcurves.retain(|_| {
                                i += 1;
                                !gone.contains(&(i - 1))
                            });
                        }
                    }
                });
                k.chosen.clear();
                k.active = None;
            }
            Act::MuteChannels => {
                let d = &app.session.doc;
                let on = !v.src.iter().all(|s| s.info.iter().zip(s.curves(d)).filter(|c| picked.contains(&c.0.id)).all(|c| c.1.mute));
                each_picked(app, "Mute Channels", &mut |c| c.mute = on);
            }
            Act::LockChannels => {
                let on = !picked.iter().all(|c| k.locked.contains(c));
                picked.iter().for_each(|c| drop(if on { k.locked.insert(*c) } else { k.locked.remove(c) }));
            }
            Act::HideChannels => k.hidden.extend(&picked),
            Act::HideOthers => k.hidden = v.src.iter().flat_map(|s| s.info.iter().map(|i| i.id)).filter(|i| !picked.contains(i)).collect(),
            Act::ShowAll => k.hidden.clear(),
            Act::Constant => each_picked(app, "Extrapolation", &mut |c| c.extrapolation = Extrapolation::Constant),
            Act::Linear => each_picked(app, "Extrapolation", &mut |c| c.extrapolation = Extrapolation::Linear),
            Act::Cyclic => each_picked(app, "Repeat", &mut |c| {
                if !c.modifiers.iter().any(|m| matches!(m, FModifier::Cycles { .. })) {
                    c.modifiers.insert(0, FModifier::Cycles { mode_before: CycleMode::Repeat, mode_after: CycleMode::Repeat, cycles_before: 0, cycles_after: 0 });
                }
            }),
            Act::NotCyclic => each_picked(app, "Do Not Repeat", &mut |c| c.modifiers.retain(|m| !matches!(m, FModifier::Cycles { .. }))),
            Act::Noise => each_picked(app, "Add Noise", &mut |c| {
                let (a, b) = c.keyframes.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |m, k| (m.0.min(k.value), m.1.max(k.value)));
                let size = if b - a > 1e-3 { (b - a) * 0.2 } else { 0.2 };
                c.modifiers.push(FModifier::Noise { strength: (size * 1000.0).round() / 1000.0, scale: 5.0, phase: c.array_index as f32, offset: 0.0 });
            }),
            Act::Marker => app.add_marker(),
        }
    }
    /// Go on with what is under way; paints box and amounts.
    pub fn running(&mut self, ui: &mut Ui, app: &mut App, k: &mut Keys, v: &View, hit: impl Fn(Rect) -> Vec<(CurveId, At, u8)>) {
        let c = v.canvas;
        match std::mem::take(&mut self.mode) {
            Doing::Idle => {}
            Doing::Box(mut b) => match b.update(ui, c.rect) {
                Boxing::Going => self.mode = Doing::Box(b),
                Boxing::Cancelled => {}
                Boxing::Done(r, how) => {
                    let hits = hit(r);
                    if how == Pick::Set {
                        k.sel.clear();
                    }
                    for (id, t, part) in hits.into_iter().filter(|h| !k.locked.contains(&h.0)) {
                        if how == Pick::Remove {
                            k.sel.remove(&(id, t));
                        } else {
                            *k.sel.entry((id, t)).or_default() |= part;
                        }
                    }
                }
            },
            Doing::Grab { mut grab, base, pivot, copy } => {
                let a = grab.update(ui, &c, v.id);
                let label = match (copy, grab.kind) { (true, _) => "Duplicate Keys", (_, GrabKind::Move) => "Move Keys", (_, GrabKind::Scale) => "Scale Keys", _ => "Rotate Keys" };
                // whole frames, unless Ctrl is held or numbers are typed
                let whole = !a.snap && !a.exact;
                let dx = if whole { a.by.x.round() } else { a.by.x };
                note(ui.painter(), c.rect, &if grab.kind == GrabKind::Move { format!("{}{}", grab.label(&Amount { by: vec2(dx, a.by.y), ..a }), if whole { "   (Ctrl: between frames)" } else { "" }) } else { grab.label(&a) });
                if a.phase == Phase::Cancelled {
                    app.cancel_edit();
                    k.sel = base.sel;
                    return;
                }
                let idle = a.by == egui::Vec2::ZERO && a.scale == vec2(1.0, 1.0) && a.angle == 0.0;
                if !idle || app.editing() {
                    // rotating looks as on the screen, whatever the two axes are zoomed to
                    let ratio = c.scale.y / c.scale.x;
                    let (sin, cos) = a.angle.sin_cos();
                    let start = if app.editing() { app.before_edit().clone() } else { app.session.doc.clone() };
                    let map = |id: CurveId, p: [f32; 2], part: u8| {
                        let (s, o) = v.map(id);
                        let q = pos2(p[0], p[1] * s + o);
                        let r = match grab.kind {
                            GrabKind::Move => q + vec2(if part & KEY != 0 { dx } else { a.by.x }, a.by.y),
                            GrabKind::Scale => pivot + (q - pivot) * a.scale,
                            GrabKind::Rotate => {
                                let d = q - pivot;
                                let d = vec2(d.x, d.y * ratio);
                                pivot + vec2(d.x * cos - d.y * sin, (d.x * sin + d.y * cos) / ratio)
                            }
                        };
                        let x = if whole && part == KEY && grab.kind != GrabKind::Move { r.x.round() } else { r.x };
                        // what does not move keeps its exact value
                        let y = if (r.y - q.y).abs() < 1e-7 { p[1] } else { (r.y - o) / s };
                        [x, y]
                    };
                    k.sel = app.edit(label, |d| transform(d, &start, &base, copy, map));
                }
                if a.phase == Phase::Done {
                    app.finish_edit();
                } else {
                    self.mode = Doing::Grab { grab, base, pivot, copy };
                }
            }
            Doing::Decimate { from, base } => {
                let (x, click, stop, enter) = ui.input(|i| (i.pointer.latest_pos().map_or(from, |p| p.x), i.pointer.primary_pressed(), i.pointer.secondary_pressed() || i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
                ui.interact(c.rect, v.id.with("grab"), egui::Sense::click());
                ui.memory_mut(|m| m.request_focus(v.id.with("grab")));
                let keep = (1.0 - (x - from).abs() / 400.0).clamp(0.02, 1.0);
                note(ui.painter(), c.rect, &format!("Keep {:.0}% of the keys: move the mouse sideways, click to confirm", keep * 100.0));
                if stop {
                    app.cancel_edit();
                    k.sel = base.sel;
                    return;
                }
                let start = if app.editing() { app.before_edit().clone() } else { app.session.doc.clone() };
                app.edit("Decimate Keys", |d| {
                    for (a, list) in &base.curves {
                        let (Some(old), Ok(action)) = (start.actions.get(a), d.action_mut(a)) else { continue };
                        for (i, id) in list {
                            let mut c = old.fcurves[*i].clone();
                            let on: Vec<bool> = c.keyframes.iter().map(|q| base.sel.contains_key(&(*id, at(q.frame)))).collect();
                            genga_ops::domains::keys::decimate(&mut c, &on, 0.0, Some(keep));
                            action.fcurves[*i] = c;
                        }
                    }
                });
                k.sel = base.sel.clone();
                prune(&app.session.doc, v.src, k);
                if click || enter {
                    app.finish_edit();
                    ui.memory_mut(|m| m.surrender_focus(v.id.with("grab")));
                } else {
                    self.mode = Doing::Decimate { from, base };
                }
            }
        }
    }
    /// Open menus; returns the command that was picked.
    pub fn menus(&mut self, ui: &mut Ui, app: &mut App, k: &mut Keys, v: &View) -> Option<Act> {
        let (at, which) = self.menu?;
        let mut open = true;
        let mut out = None;
        let mut how = None;
        popup(ui, v.id.with(which as u8), at, &mut open, |ui| match which {
            Menu::Context => out = context(ui, app, if v.graph { "graph" } else { "dope" }, if v.graph { GRAPH } else { DOPE }, if k.sel.is_empty() { &["Select", "Marker"] } else { &["Key"] }),
            Menu::How => how = how_menu(ui, false, true),
            Menu::Handles => how = how_menu(ui, true, false),
            Menu::Outside => {
                for (l, a) in [("Hold the Value", Act::Constant), ("Go on Straight", Act::Linear), ("Repeat Forever", Act::Cyclic), ("Do Not Repeat", Act::NotCyclic)] {
                    if item(ui, l, "") {
                        out = Some(a);
                    }
                }
            }
        });
        if let Some(h) = how {
            app.finish_edit();
            app.edit(if matches!(h, How::Handle(_)) { "Handle Type" } else { "Interpolation" }, |d| apply_how(d, v.src, k, h));
            app.finish_edit();
        }
        if !open || out.is_some() || how.is_some() {
            self.menu = None;
        }
        out
    }
    /// Paste keys when Ctrl+V was pressed over `area`.
    pub fn paste(&self, ui: &Ui, app: &mut App, k: &mut Keys, v: &View, area: Rect) {
        let Some(text) = self.idle().then(|| pasted(ui, area)).flatten() else { return };
        app.finish_edit();
        let r = app.edit("Paste Keys", |d| paste(d, v.src, k, &text));
        app.finish_edit();
        if let Err(e) = r {
            app.say(MessageKind::Info, e);
        }
    }
}

/// Hints while keys are edited or not.
pub fn hints(t: &Tool, graph: bool) -> Vec<Hint> {
    let h = |v: &[(&'static str, &str)]| v.iter().map(|(a, b)| (*a, b.to_string())).collect::<Vec<Hint>>();
    match &t.mode {
        Doing::Grab { .. } => {
            let mut v = Grab::hints();
            v.iter_mut().filter(|x| x.0 == "Ctrl").for_each(|x| x.1 = "Between frames".into());
            v
        }
        Doing::Box(_) => h(&[("Drag", "Select"), ("Shift", "Add"), ("Ctrl", "Remove")]),
        Doing::Decimate { .. } => h(&[("Mouse", "How many keys stay"), ("Click", "Confirm"), ("Esc", "Cancel")]),
        Doing::Idle if graph => h(&[("G", "Move"), ("S", "Scale"), ("I", "Insert key"), ("Ctrl+Right click", "Key at mouse"), ("T", "Interpolation"), ("V", "Handles"), ("X", "Delete"), ("Home", "View all")]),
        Doing::Idle => h(&[("G", "Move"), ("S", "Scale from playhead"), ("I", "Insert key"), ("T", "Interpolation"), ("Shift+D", "Duplicate"), ("X", "Delete"), ("M", "Marker"), ("Home", "View all")]),
    }
}
