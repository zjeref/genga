//! What graph editor and dope sheet share: the curves of the selection as a tree of channels,
//! which keys are selected, and edits on them. The selection is common to both editors.
#![allow(dropping_copy_types)]

use crate::{canvas::*, *};
use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use genga_core::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Parts of a key that can be selected.
pub const KEY: u8 = 1;
pub const LEFT: u8 = 2;
pub const RIGHT: u8 = 4;

/// A curve: hash of action, path and index.
pub type CurveId = u64;
/// A key in time, in thousandths of a frame.
pub type At = i64;
pub fn at(frame: f32) -> At {
    (frame as f64 * 1000.0).round() as At
}

/// Selected keys: which parts of a key ([`KEY`], [`LEFT`], [`RIGHT`]).
pub type Picked = HashMap<(CurveId, At), u8, Quick>;
type Quick = std::hash::BuildHasherDefault<Mixer>;
/// Curve ids are hashes already and times are small numbers: stirring them a little is enough, and
/// much faster than the safe hasher with a hundred thousand keys.
#[derive(Default)]
pub struct Mixer(u64);
impl Hasher for Mixer {
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
    fn write(&mut self, b: &[u8]) {
        b.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
}
#[derive(Default)]
pub struct Keys {
    pub sel: Picked,
    pub hidden: HashSet<CurveId>,
    pub locked: HashSet<CurveId>,
    /// headings that are folded together
    pub closed: HashSet<u64>,
    /// channels picked in the list
    pub chosen: HashSet<CurveId>,
    pub active: Option<CurveId>,
    names: HashMap<String, (u64, Arc<Vec<Info>>)>,
}
pub fn shared(ctx: &egui::Context) -> Arc<Mutex<Keys>> {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<Keys>>>(Id::unique("keyframe selection")).clone())
}

/// What the list says about a curve.
#[derive(Clone, Debug)]
pub struct Info {
    pub id: CurveId,
    pub label: String,
    pub group: String,
    pub color: Color32,
}
/// Something animated: a datablock with its action.
pub struct Source {
    pub kind: Kind,
    pub name: String,
    pub action: String,
    pub id: u64,
    pub info: Arc<Vec<Info>>,
}
impl Source {
    pub fn curves<'a>(&self, d: &'a Doc) -> &'a [FCurve] {
        d.actions.get(&self.action).map_or(&[], |a| &a.fcurves)
    }
}
/// What to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Which {
    #[default]
    Selected,
    All,
    /// only shape key values
    Shapes,
}

fn hash(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// All animated datablocks of the selection (or of everything), objects first.
pub fn sources(d: &Doc, which: Which, k: &mut Keys) -> Vec<Source> {
    let mut list: Vec<(Kind, String)> = vec![];
    let mut seen = HashSet::new();
    let mut add = |kind: Kind, name: &str| {
        if seen.insert((kind, name.to_string())) {
            list.push((kind, name.to_string()));
        }
    };
    let mut object = |n: &str| {
        let Some(o) = d.objects.get(n) else { return };
        add(Kind::Object, n);
        let none = vec![];
        let own = match &o.data {
            ObjectData::Mesh(m) => d.meshes.get(m).map_or(&none, |m| &m.materials),
            ObjectData::Curve(m) => {
                add(Kind::Curve, m);
                d.curves.get(m).map_or(&none, |m| &m.materials)
            }
            ObjectData::Font(m) => {
                add(Kind::Text, m);
                d.texts.get(m).map_or(&none, |m| &m.materials)
            }
            ObjectData::Camera(m) => {
                add(Kind::Camera, m);
                &none
            }
            ObjectData::Light(m) => {
                add(Kind::Light, m);
                &none
            }
            _ => &none,
        };
        (0..own.len().max(o.materials.len())).filter_map(|i| o.material_slot(own, i)).for_each(|m| add(Kind::Material, m));
    };
    if which == Which::All {
        d.objects.keys().for_each(|n| object(n));
    } else {
        let s = &d.selection;
        s.active.iter().filter(|a| s.objects.contains(*a)).chain(s.objects.iter()).for_each(|n| object(n));
    }
    if which != Which::Shapes {
        d.scene.world.iter().for_each(|w| add(Kind::World, w));
        add(Kind::Scene, "Scene");
    }
    list.into_iter().filter_map(|(kind, name)| {
        let action = d.animation(kind, &name).ok()?.action.clone()?;
        let curves = &d.actions.get(&action)?.fcurves;
        if curves.is_empty() || which == Which::Shapes && !curves.iter().any(|c| c.data_path.starts_with("shape_keys")) {
            return None;
        }
        let version = hash(curves.iter().map(|c| (&c.data_path, c.array_index)).collect::<Vec<_>>());
        let info = match k.names.get(&action) {
            Some((v, i)) if *v == version => i.clone(),
            _ => {
                let i = Arc::new(curves.iter().enumerate().map(|(i, c)| describe(&action, i, c)).collect::<Vec<_>>());
                k.names.insert(action.clone(), (version, i.clone()));
                i
            }
        };
        Some(Source { id: hash((kind.label(), &name)), kind, name, action, info })
    }).collect()
}

fn describe(action: &str, i: usize, c: &FCurve) -> Info {
    let (group, base) = split(&c.data_path);
    let n = c.array_index as usize;
    let axis = [theme::AXIS_X, theme::AXIS_Y, theme::AXIS_Z];
    let last = c.data_path.rsplit('.').next().unwrap_or("");
    let quaternion = last == "rotation_quaternion";
    let is_color = last.contains("color") || base.contains("Color");
    let vector = matches!(last, "location" | "rotation_euler" | "scale" | "rotation_quaternion" | "delta_location");
    let (label, color) = if quaternion {
        (format!("{} {base}", ["W", "X", "Y", "Z"][n.min(3)]), [theme::ACTIVE, axis[0], axis[1], axis[2]][n.min(3)])
    } else if vector {
        (format!("{} {base}", ["X", "Y", "Z"][n.min(2)]), axis[n.min(2)])
    } else if is_color {
        (format!("{} {base}", ["R", "G", "B", "A"][n.min(3)]), [axis[0], axis[1], axis[2], Color32::from_gray(0xc8)][n.min(3)])
    } else if n > 0 {
        (format!("{base} {}", n + 1), axis.get(n).copied().unwrap_or(Color32::from_gray(0xc8)))
    } else {
        // golden angle: neighbours in the list differ clearly
        (base, egui::ecolor::Hsva::new((i as f32 * 0.618_034 + 0.12).fract(), 0.6, 0.92, 1.0).into())
    };
    Info { id: hash((action, &c.data_path, c.array_index)), label, group, color }
}
/// `pose.bones["Arm"].location` -> ("Arm", "Location").
fn split(path: &str) -> (String, String) {
    let nice = |s: &str| super::nodes::tree::words(&s.trim_start_matches("use_").to_uppercase());
    let named = |s: &str| match s {
        "rotation_euler" => "Euler Rotation".into(),
        "rotation_quaternion" => "Quaternion Rotation".into(),
        "shader_ball" => String::new(),
        s => nice(s),
    };
    let Ok(segs) = props::parse_path(path) else { return (String::new(), path.into()) };
    let last = segs.iter().rev().find_map(|s| if let props::Seg::Name(n) = s { Some(n.as_str()) } else { None }).unwrap_or(path);
    match &segs[..] {
        [props::Seg::Name(a), props::Seg::Name(b), props::Seg::Key(node), rest @ ..] if a == "node_tree" && b == "nodes" => {
            let socket = rest.iter().find_map(|s| if let props::Seg::Key(k) = s { Some(k.clone()) } else { None });
            (node.clone(), socket.unwrap_or_else(|| named(last)))
        }
        [props::Seg::Name(a), props::Seg::Name(b), props::Seg::Key(bone), ..] if a == "pose" && b == "bones" => (bone.clone(), named(last)),
        [props::Seg::Name(a), props::Seg::Key(k), ..] if a == "shape_keys" => ("Shape Keys".into(), k.clone()),
        [props::Seg::Name(_), props::Seg::Key(k), ..] => (k.clone(), named(last)),
        [props::Seg::Name(a)] if matches!(a.as_str(), "location" | "rotation_euler" | "rotation_quaternion" | "scale") => ("Transform".into(), named(a)),
        _ => (String::new(), named(last)),
    }
}

// ---------------------------------------------------------------- the list

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Summary,
    Source,
    Group,
    Curve,
}
/// One line of the list.
pub struct Row {
    pub kind: RowKind,
    pub key: u64,
    pub label: String,
    /// curves below it: (source, curve)
    pub curves: Vec<(u32, u32)>,
    pub depth: u8,
    pub color: Color32,
}
pub fn rows(src: &[Source], k: &Keys, summary: bool, search: &str, shapes: bool) -> Vec<Row> {
    let q = search.to_lowercase();
    let mut out: Vec<Row> = vec![];
    let hit = |s: &Source, i: usize| {
        let f = &s.info[i];
        (!shapes || f.group == "Shape Keys") && (q.is_empty() || f.label.to_lowercase().contains(&q) || f.group.to_lowercase().contains(&q) || s.name.to_lowercase().contains(&q))
    };
    if summary {
        let all = src.iter().enumerate().flat_map(|(a, s)| (0..s.info.len()).filter(move |i| hit(s, *i)).map(move |i| (a as u32, i as u32))).collect();
        out.push(Row { kind: RowKind::Summary, key: 1, label: "Summary".into(), curves: all, depth: 0, color: theme::ACTIVE });
        if k.closed.contains(&1) {
            return out;
        }
    }
    let d0 = summary as u8;
    for (a, s) in src.iter().enumerate() {
        let list: Vec<(u32, u32)> = (0..s.info.len()).filter(|i| hit(s, *i)).map(|i| (a as u32, i as u32)).collect();
        if list.is_empty() {
            continue;
        }
        let closed = k.closed.contains(&s.id);
        let label = match s.kind {
            Kind::Object => s.name.clone(),
            Kind::Scene => "Scene".into(),
            other => format!("{} ({})", s.name, other.label()),
        };
        out.push(Row { kind: RowKind::Source, key: s.id, label, curves: list.clone(), depth: d0, color: theme::TEXT });
        if closed {
            continue;
        }
        let mut i = 0;
        while i < list.len() {
            let g = &s.info[list[i].1 as usize].group;
            let n = list[i..].iter().take_while(|c| s.info[c.1 as usize].group == *g).count();
            let part = &list[i..i + n];
            i += n;
            let mut depth = d0 + 1;
            if !g.is_empty() {
                let key = hash((s.id, g));
                out.push(Row { kind: RowKind::Group, key, label: g.clone(), curves: part.to_vec(), depth, color: Color32::from_rgb(0x7a, 0xb0, 0x6a) });
                if k.closed.contains(&key) {
                    continue;
                }
                depth += 1;
            }
            out.extend(part.iter().map(|c| {
                let f = &s.info[c.1 as usize];
                Row { kind: RowKind::Curve, key: f.id, label: f.label.clone(), curves: vec![*c], depth, color: f.color }
            }));
        }
    }
    out
}

/// Draw a small sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Eye(bool),
    Lock(bool),
    Fold(bool),
    Mute(bool),
}
pub fn sign(p: &egui::Painter, r: Rect, s: Sign, color: Color32) {
    let c = r.center();
    let st = Stroke::new(1.3, color);
    match s {
        Sign::Fold(open) => {
            let v = if open { [vec2(-3.0, -1.5), vec2(0.0, 1.8), vec2(3.0, -1.5)] } else { [vec2(-1.5, -3.0), vec2(1.8, 0.0), vec2(-1.5, 3.0)] };
            p.line(v.map(|v| c + v).to_vec(), st);
        }
        Sign::Eye(on) => {
            let half = |up: f32| -> Vec<Pos2> { (0..=8).map(|i| i as f32 / 8.0).map(|t| c + vec2((t - 0.5) * 11.0, -up * 3.4 * (t * std::f32::consts::PI).sin())).collect() };
            p.line(half(1.0), st);
            if on {
                p.line(half(-1.0), st);
                p.circle_filled(c, 1.8, color);
            } else {
                p.line_segment([c + vec2(-4.0, 3.5), c + vec2(4.0, -4.5)], st);
            }
        }
        Sign::Lock(on) => {
            p.rect_filled(Rect::from_center_size(c + vec2(0.0, 2.0), vec2(8.0, 6.0)), 1.0, color);
            let x = if on { 0.0 } else { 2.6 };
            let arc: Vec<Pos2> = (0..=8).map(|i| std::f32::consts::PI * (1.0 + i as f32 / 8.0)).map(|a| c + vec2(x + 2.5 * a.cos(), -1.5 + 2.8 * a.sin())).collect();
            p.line(arc, st);
        }
        Sign::Mute(on) => fields_check(p, r, !on),
    }
}
fn fields_check(p: &egui::Painter, r: Rect, on: bool) {
    let b = Rect::from_center_size(r.center(), vec2(11.0, 11.0));
    p.rect_filled(b, 2.5, if on { theme::ACCENT } else { theme::WIDGET });
    if on {
        let c = b.center();
        p.line(vec![c + vec2(-3.0, 0.0), c + vec2(-0.8, 2.3), c + vec2(3.2, -2.6)], Stroke::new(1.5, Color32::WHITE));
    }
}
/// What was done in the list.
pub enum Listed {
    /// mute or unmute these
    Mute(Vec<(u32, u32)>, bool),
}
pub const LINE: f32 = 21.0;

/// The list at the left of `c`. Both scroll together; row `i` is at y = i * [`LINE`].
pub fn list(ui: &mut Ui, id: Id, c: &Canvas, area: Rect, d: &Doc, src: &[Source], rows: &[Row], k: &mut Keys, eye: bool) -> Option<Listed> {
    let mut out = None;
    let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    p.rect_filled(area, 0.0, theme::PANEL);
    let v = c.visible();
    let first = (v.top() / LINE).floor().max(0.0) as usize;
    let mods = ui.input(|i| i.modifiers);
    for (i, row) in rows.iter().enumerate().skip(first).take_while(|(i, _)| (*i as f32) * LINE < v.bottom()) {
        let r = Rect::from_min_max(pos2(area.left(), c.y(i as f32 * LINE)), pos2(area.right(), c.y((i + 1) as f32 * LINE)));
        let ids = || row.curves.iter().map(|(a, b)| src[*a as usize].info[*b as usize].id);
        let chosen = row.kind == RowKind::Curve && k.chosen.contains(&row.key);
        let active = row.kind == RowKind::Curve && k.active == Some(row.key);
        let ground = match row.kind {
            _ if chosen => theme::ACCENT.gamma_multiply(if active { 0.9 } else { 0.55 }),
            RowKind::Summary => Color32::from_rgb(0x58, 0x3c, 0x22),
            RowKind::Source => Color32::from_rgb(0x2f, 0x40, 0x52),
            RowKind::Group => Color32::from_rgb(0x2c, 0x3d, 0x2c),
            RowKind::Curve => theme::PANEL,
        };
        p.rect_filled(r.shrink2(vec2(0.0, 0.5)), 0.0, ground);
        let seen = r.intersect(p.clip_rect());
        if seen.height() < 2.0 {
            continue;
        }
        let resp = ui.interact(seen, id.with(("row", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Row, true, chosen, format!("{} row", row.label)));
        if resp.hovered() {
            p.rect_filled(r, 0.0, Color32::from_white_alpha(8));
        }
        let mut x = r.left() + 4.0 + row.depth as f32 * 10.0;
        if row.kind != RowKind::Curve {
            let open = !k.closed.contains(&row.key);
            let b = Rect::from_min_size(pos2(x, r.top()), vec2(16.0, LINE));
            sign(&p, b, Sign::Fold(open), theme::TEXT_DIM);
            if ui.interact(b.intersect(seen), id.with(("fold", i)), Sense::click()).clicked() {
                // Ctrl: everything of this kind
                let all: Vec<u64> = if mods.command { rows.iter().filter(|r| r.kind == row.kind).map(|r| r.key).collect() } else { vec![row.key] };
                all.iter().for_each(|a| drop(if open { k.closed.insert(*a) } else { k.closed.remove(a) }));
            }
            x += 16.0;
        } else {
            p.rect_filled(Rect::from_min_size(pos2(x + 2.0, r.top() + 5.0), vec2(4.0, LINE - 10.0)), 1.0, row.color);
            x += 12.0;
        }
        // signs at the right: eye, lock, mute
        let mut right = r.right() - 4.0;
        let mut button = |ui: &mut Ui, name: &str, s: Sign, on: bool, tip: &str| {
            let b = Rect::from_min_size(pos2(right - 17.0, r.top()), vec2(17.0, LINE));
            right -= 17.0;
            let q = ui.interact(b.intersect(seen), id.with((name, i)), Sense::click());
            q.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("{name} {}", row.label)));
            // resting signs only show under the mouse
            if on || resp.contains_pointer() {
                sign(&p, b, s, if q.hovered() { Color32::WHITE } else { theme::TEXT_DIM });
            }
            q.on_hover_text(tip).clicked()
        };
        let muted = row.curves.iter().all(|(a, b)| src[*a as usize].curves(d).get(*b as usize).is_some_and(|c| c.mute));
        if button(ui, "Mute", Sign::Mute(muted), muted, "Off: this channel does not move anything") {
            out = Some(Listed::Mute(row.curves.clone(), !muted));
        }
        let locked = ids().all(|i| k.locked.contains(&i));
        if button(ui, "Lock", Sign::Lock(locked), locked, "Locked channels keep their keys as they are") {
            ids().collect::<Vec<_>>().into_iter().for_each(|i| drop(if locked { k.locked.remove(&i) } else { k.locked.insert(i) }));
        }
        if eye {
            let shown = ids().any(|i| !k.hidden.contains(&i));
            if button(ui, "Show", Sign::Eye(shown), shown, "Show the curve (Shift+click: only this one)") {
                let own: Vec<CurveId> = ids().collect();
                if mods.shift {
                    k.hidden = src.iter().flat_map(|s| s.info.iter().map(|i| i.id)).filter(|i| !own.contains(i)).collect();
                } else {
                    own.into_iter().for_each(|i| drop(if shown { k.hidden.insert(i) } else { k.hidden.remove(&i) }));
                }
            }
        }
        let text = if muted { theme::TEXT_DIM } else if chosen { Color32::WHITE } else { theme::TEXT };
        text_in(&p, Rect::from_min_max(pos2(x, r.top()), pos2(right - 2.0, r.bottom())), Align2::LEFT_CENTER, &row.label, 12.0, text);
        if resp.clicked() {
            let own: Vec<CurveId> = ids().collect();
            let was = own.iter().all(|i| k.chosen.contains(i));
            if !mods.shift && !mods.command {
                k.chosen.clear();
            }
            own.iter().for_each(|i| drop(if was && (mods.command || mods.shift) { k.chosen.remove(i) } else { k.chosen.insert(*i) }));
            k.active = own.first().copied();
        }
    }
    p.vline(area.right(), area.y_range(), Stroke::new(1.0, Color32::from_gray(0x18)));
    out
}

// ---------------------------------------------------------------- editing

/// Actions with the curves that are listed: every curve once, although objects may share actions.
pub fn curves_of(src: &[Source], rows: &[(u32, u32)]) -> IndexMap<String, Vec<(usize, CurveId)>> {
    let mut m: IndexMap<String, Vec<(usize, CurveId)>> = IndexMap::new();
    for (a, c) in rows {
        let s = &src[*a as usize];
        let v = m.entry(s.action.clone()).or_default();
        let new = (*c as usize, s.info[*c as usize].id);
        if !v.contains(&new) {
            v.push(new);
        }
    }
    m
}
pub fn all(src: &[Source]) -> Vec<(u32, u32)> {
    src.iter().enumerate().flat_map(|(a, s)| (0..s.info.len()).map(move |i| (a as u32, i as u32))).collect()
}
/// Curves that have selected keys and are not locked.
pub fn touched(d: &Doc, src: &[Source], k: &Keys) -> IndexMap<String, Vec<(usize, CurveId)>> {
    let has: HashSet<CurveId> = k.sel.keys().map(|s| s.0).filter(|i| !k.locked.contains(i)).collect();
    let mut m = curves_of(src, &all(src));
    m.values_mut().for_each(|v| v.retain(|c| has.contains(&c.1)));
    m.retain(|a, v| !v.is_empty() && d.actions.contains_key(a));
    m
}
/// Change the selected keys of every curve in place.
pub fn each_selected(d: &mut Doc, src: &[Source], k: &Keys, mut f: impl FnMut(&mut Keyframe, u8)) {
    for (a, list) in touched(d, src, k) {
        let Ok(action) = d.action_mut(&a) else { continue };
        for (i, id) in list {
            let Some(c) = action.fcurves.get_mut(i) else { continue };
            for q in &mut c.keyframes {
                if let Some(part) = k.sel.get(&(id, at(q.frame))) {
                    f(q, *part);
                }
            }
            c.update_handles();
        }
    }
}
/// Work on whole curves that have selected keys; `on` says which keys are selected.
pub fn each_curve(d: &mut Doc, src: &[Source], k: &mut Keys, mut f: impl FnMut(&mut FCurve, &[bool])) {
    for (a, list) in touched(d, src, k) {
        let Ok(action) = d.action_mut(&a) else { continue };
        for (i, id) in list {
            let Some(c) = action.fcurves.get_mut(i) else { continue };
            let on: Vec<bool> = c.keyframes.iter().map(|q| k.sel.contains_key(&(id, at(q.frame)))).collect();
            f(c, &on);
        }
    }
    prune(d, src, k);
}
/// Forget selected keys that are gone.
pub fn prune(d: &Doc, src: &[Source], k: &mut Keys) {
    if k.sel.is_empty() {
        return;
    }
    let mut have: HashMap<CurveId, &FCurve> = HashMap::new();
    for s in src {
        let c = s.curves(d);
        s.info.iter().enumerate().for_each(|(i, f)| drop(c.get(i).map(|c| have.insert(f.id, c))));
    }
    k.sel.retain(|(id, t), _| have.get(id).is_some_and(|c| find(c, *t).is_some()));
}
/// The key at a time.
pub fn find(c: &FCurve, t: At) -> Option<usize> {
    let f = t as f32 / 1000.0;
    let i = c.keyframes.partition_point(|k| k.frame < f - 0.002);
    c.keyframes[i..].iter().take(3).position(|k| at(k.frame) == t).map(|j| i + j)
}
pub fn delete(d: &mut Doc, src: &[Source], k: &mut Keys) -> usize {
    let mut n = 0;
    for (a, list) in touched(d, src, k) {
        let Ok(action) = d.action_mut(&a) else { continue };
        for (i, id) in &list {
            let Some(c) = action.fcurves.get_mut(*i) else { continue };
            let before = c.keyframes.len();
            c.keyframes.retain(|q| k.sel.get(&(*id, at(q.frame))).is_none_or(|p| p & KEY == 0));
            n += before - c.keyframes.len();
            c.update_handles();
        }
        // a curve without keys would hold the property at 0
        let gone: Vec<usize> = list.iter().map(|l| l.0).filter(|i| action.fcurves.get(*i).is_some_and(|c| c.keyframes.is_empty())).collect();
        let mut i = 0;
        action.fcurves.retain(|_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
    }
    k.sel.clear();
    n
}
/// Move selected keys, always starting from `before`: `f` maps (frame, value) of a key ([`KEY`]), a
/// handle that goes along (`KEY | LEFT`) or one that is moved alone ([`LEFT`]).
/// Keys that come to lie on others replace them. `copy` leaves the originals in place.
pub fn transform(d: &mut Doc, before: &Doc, base: &Keys2, copy: bool, f: impl Fn(CurveId, [f32; 2], u8) -> [f32; 2] + Sync) -> Picked {
    let mut work: Vec<(&mut FCurve, &FCurve, CurveId)> = vec![];
    for (a, action) in &mut d.actions {
        let (Some(list), Some(old)) = (base.curves.get(a), before.actions.get(a)) else { continue };
        let ids: HashMap<usize, CurveId> = list.iter().copied().collect();
        work.extend(Arc::make_mut(action).fcurves.iter_mut().enumerate().filter_map(|(i, c)| Some((c, old.fcurves.get(i)?, *ids.get(&i)?))));
    }
    let much = base.sel.len() > 10_000;
    let new = each(work, much, |(c, o, id)| {
            let id = &id;
            let mut sel = vec![];
            let mut still = vec![];
            let mut moving: Vec<(Keyframe, u8)> = vec![];
            for k in &o.keyframes {
                let Some(part) = base.sel.get(&(*id, at(k.frame))).copied() else {
                    still.push(k.clone());
                    continue;
                };
                if copy {
                    still.push(k.clone());
                }
                let mut n = k.clone();
                if part & KEY != 0 {
                    // handles go along, turned and stretched with the rest
                    [n.frame, n.value] = f(*id, [k.frame, k.value], KEY);
                    n.handle_left = f(*id, k.handle_left, KEY | LEFT);
                    n.handle_right = f(*id, k.handle_right, KEY | RIGHT);
                    // scaled by a negative amount: left and right swap sides
                    if n.handle_left[0] > n.frame + 1e-4 || n.handle_right[0] < n.frame - 1e-4 {
                        std::mem::swap(&mut n.handle_left, &mut n.handle_right);
                        std::mem::swap(&mut n.handle_left_type, &mut n.handle_right_type);
                    }
                } else {
                    if part & LEFT != 0 {
                        n.handle_left = f(*id, k.handle_left, LEFT);
                        n.handle_left[0] = n.handle_left[0].min(n.frame);
                    }
                    if part & RIGHT != 0 {
                        n.handle_right = f(*id, k.handle_right, RIGHT);
                        n.handle_right[0] = n.handle_right[0].max(n.frame);
                    }
                    free_handles(&mut n, part);
                }
                moving.push((n, part));
            }
            let taken: HashSet<At, Quick> = moving.iter().map(|m| at(m.0.frame)).collect();
            still.retain(|k| !taken.contains(&at(k.frame)));
            // of keys that end up at the same time the last one counts
            let mut last: HashMap<At, usize, Quick> = Default::default();
            moving.iter().enumerate().for_each(|(j, m)| drop(last.insert(at(m.0.frame), j)));
            for (j, (k, part)) in moving.into_iter().enumerate() {
                if last[&at(k.frame)] == j {
                    sel.push(((*id, at(k.frame)), part));
                    still.push(k);
                }
            }
            still.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            c.keyframes = still;
            c.update_handles();
            sel
    });
    new.into_iter().flatten().collect()
}
/// On all cores when there is `much` to do; small things are faster without waking the others.
pub fn each<T: Send, R: Send>(list: Vec<T>, much: bool, f: impl Fn(T) -> R + Sync + Send) -> Vec<R> {
    if much { list.into_par_iter().map(f).collect() } else { list.into_iter().map(f).collect() }
}
/// A handle that was moved by hand is no longer automatic; aligned ones turn their partner.
pub fn free_handles(k: &mut Keyframe, part: u8) {
    let hand = |t: HandleType| match t {
        HandleType::Auto | HandleType::AutoClamped => HandleType::Aligned,
        HandleType::Vector => HandleType::Free,
        t => t,
    };
    let auto = |t: HandleType| matches!(t, HandleType::Auto | HandleType::AutoClamped);
    if auto(k.handle_left_type) || auto(k.handle_right_type) {
        // automatic handles are a pair
        (k.handle_left_type, k.handle_right_type) = (hand(k.handle_left_type), hand(k.handle_right_type));
    } else if part & LEFT != 0 {
        k.handle_left_type = hand(k.handle_left_type);
    } else {
        k.handle_right_type = hand(k.handle_right_type);
    }
    if part == LEFT && k.handle_right_type == HandleType::Aligned || part == RIGHT && k.handle_left_type == HandleType::Aligned {
        align(k, part == LEFT);
    }
}
/// Point one handle opposite to the other one, keeping its reach in time.
pub fn align(k: &mut Keyframe, by_left: bool) {
    let (from, to) = if by_left { (k.handle_left, k.handle_right) } else { (k.handle_right, k.handle_left) };
    let d = [k.frame - from[0], k.value - from[1]];
    if d[0].abs() < 1e-4 {
        return;
    }
    let slope = d[1] / d[0];
    let new = [to[0], k.value + slope * (to[0] - k.frame)];
    *if by_left { &mut k.handle_right } else { &mut k.handle_left } = new;
}
/// The selection when a drag began.
pub struct Keys2 {
    pub sel: Picked,
    pub curves: IndexMap<String, Vec<(usize, CurveId)>>,
}
pub fn begin(d: &Doc, src: &[Source], k: &Keys) -> Option<Keys2> {
    let curves = touched(d, src, k);
    let ids: HashSet<CurveId> = curves.values().flatten().map(|c| c.1).collect();
    (!curves.is_empty()).then(|| Keys2 { sel: k.sel.iter().filter(|s| ids.contains(&s.0.0)).map(|(a, b)| (*a, *b)).collect(), curves })
}

/// Keys as text for the clipboard.
pub fn copy(d: &Doc, src: &[Source], k: &Keys) -> Option<String> {
    let mut out = vec![];
    for (a, list) in touched(d, src, k) {
        for (i, id) in list {
            let c = &d.actions[&a].fcurves[i];
            let keys: Vec<&Keyframe> = c.keyframes.iter().filter(|q| k.sel.contains_key(&(id, at(q.frame)))).collect();
            out.push(json!({ "path": c.data_path, "index": c.array_index, "keys": keys }));
        }
    }
    (!out.is_empty()).then(|| genga_core::file::compact(&json!({ "genga_keys": out, "frame": d.scene.frame_current })))
}
/// Paste at the current frame: into the chosen channels if exactly one curve was copied, else into
/// curves with the same path; missing ones are made on the first source.
pub fn paste(d: &mut Doc, src: &[Source], k: &mut Keys, text: &str) -> std::result::Result<usize, String> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let Some(list) = v["genga_keys"].as_array() else { return Err("The clipboard holds no keys".into()) };
    let shift = d.scene.frame_current - list.iter().flat_map(|c| c["keys"].as_array().into_iter().flatten()).filter_map(|q| q["frame"].as_f64()).fold(f64::INFINITY, f64::min) as f32;
    if !shift.is_finite() {
        return Err("The clipboard holds no keys".into());
    }
    let mut n = 0;
    let mut sel = Picked::default();
    for one in list {
        let keys: Vec<Keyframe> = serde_json::from_value(one["keys"].clone()).map_err(|e| e.to_string())?;
        let (path, index) = (one["path"].as_str().unwrap_or(""), one["index"].as_u64().unwrap_or(0) as u32);
        let mut into: Vec<(String, usize)> = vec![];
        for s in src {
            for (i, c) in s.curves(d).iter().enumerate() {
                let id = s.info[i].id;
                let wanted = if list.len() == 1 && !k.chosen.is_empty() { k.chosen.contains(&id) } else { c.data_path == path && c.array_index == index };
                if wanted && !k.locked.contains(&id) && !into.contains(&(s.action.clone(), i)) {
                    into.push((s.action.clone(), i));
                }
            }
        }
        for (a, i) in into {
            let Ok(action) = d.action_mut(&a) else { continue };
            let c = &mut action.fcurves[i];
            let id = hash((&*a, &c.data_path, c.array_index));
            for q in &keys {
                let mut q = q.clone();
                q.frame += shift;
                q.handle_left[0] += shift;
                q.handle_right[0] += shift;
                c.keyframes.retain(|o| at(o.frame) != at(q.frame));
                sel.insert((id, at(q.frame)), KEY);
                c.keyframes.push(q);
                n += 1;
            }
            c.keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            c.update_handles();
        }
    }
    if n == 0 {
        return Err("No channel here fits the copied keys".into());
    }
    k.sel = sel;
    Ok(n)
}
/// Key the listed curves at a frame with the value they have there.
pub fn insert(d: &mut Doc, src: &[Source], k: &mut Keys, only: impl Fn(CurveId) -> bool, frame: f32) -> usize {
    let mut n = 0;
    for (a, list) in curves_of(src, &all(src)) {
        let list: Vec<(usize, CurveId)> = list.into_iter().filter(|c| only(c.1) && !k.locked.contains(&c.1)).collect();
        if list.is_empty() {
            continue;
        }
        let Ok(action) = d.action_mut(&a) else { continue };
        for (i, id) in list {
            let Some(c) = action.fcurves.get_mut(i) else { continue };
            // keep the way of moving of the stretch that is split
            let before = c.keyframes.iter().rev().find(|q| q.frame < frame).map_or(Interpolation::Bezier, |q| q.interpolation);
            let v = c.eval(frame);
            c.insert(frame, v, before);
            c.update_handles();
            k.sel.insert((id, at(frame)), KEY);
            n += 1;
        }
    }
    n
}

pub const INTERPOLATIONS: [(Interpolation, &str); 13] = [
    (Interpolation::Constant, "Constant"), (Interpolation::Linear, "Linear"), (Interpolation::Bezier, "Bezier"), (Interpolation::Sine, "Sinusoidal"), (Interpolation::Quad, "Quadratic"), (Interpolation::Cubic, "Cubic"), (Interpolation::Quart, "Quartic"),
    (Interpolation::Quint, "Quintic"), (Interpolation::Expo, "Exponential"), (Interpolation::Circ, "Circular"), (Interpolation::Back, "Back"), (Interpolation::Bounce, "Bounce"), (Interpolation::Elastic, "Elastic"),
];
pub const EASINGS: [(Easing, &str); 4] = [(Easing::Auto, "Automatic Easing"), (Easing::EaseIn, "Ease In"), (Easing::EaseOut, "Ease Out"), (Easing::EaseInOut, "Ease In and Out")];
pub const HANDLES: [(HandleType, &str); 5] = [(HandleType::Free, "Free"), (HandleType::Aligned, "Aligned"), (HandleType::Vector, "Vector"), (HandleType::Auto, "Automatic"), (HandleType::AutoClamped, "Auto Clamped")];

/// The menus of T and V.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Move(Interpolation),
    Ease(Easing),
    Handle(HandleType),
}
/// A picture of each way of moving next to its name.
pub fn how_menu(ui: &mut Ui, handles: bool, moves: bool) -> Option<How> {
    let mut out = None;
    if moves {
        ui.label(egui::RichText::new("Interpolation").color(theme::TEXT_DIM));
        for (i, l) in INTERPOLATIONS {
            if curve_item(ui, l, |u| match i {
                Interpolation::Constant => if u < 0.98 { 0.0 } else { 1.0 },
                Interpolation::Linear => u,
                Interpolation::Bezier => u * u * (3.0 - 2.0 * u),
                i => genga_core::ease(i, Easing::Auto, u),
            }) {
                out = Some(How::Move(i));
            }
            if i == Interpolation::Bezier {
                ui.separator();
            }
        }
        ui.separator();
        for (e, l) in EASINGS {
            if curve_item(ui, l, |u| genga_core::ease(Interpolation::Cubic, e, u)) {
                out = Some(How::Ease(e));
            }
        }
    }
    if handles {
        ui.label(egui::RichText::new("Handles").color(theme::TEXT_DIM));
        for (h, l) in HANDLES {
            if item(ui, l, "") {
                out = Some(How::Handle(h));
            }
        }
    }
    if out.is_some() {
        ui.close();
    }
    out
}
fn curve_item(ui: &mut Ui, label: &str, f: impl Fn(f32) -> f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(170.0), 19.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, label));
    if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, theme::ACCENT);
    }
    let b = Rect::from_min_size(r.min + vec2(5.0, 3.5), vec2(18.0, 12.0));
    let pts = (0..=18).map(|i| i as f32 / 18.0).map(|u| pos2(b.left() + u * b.width(), b.bottom() - f(u) * b.height())).collect();
    ui.painter().line(pts, Stroke::new(1.3, theme::TEXT));
    text_in(ui.painter(), r.with_min_x(b.right() + 9.0), Align2::LEFT_CENTER, label, 12.5, theme::TEXT);
    resp.clicked()
}
pub fn apply_how(d: &mut Doc, src: &[Source], k: &Keys, h: How) {
    each_selected(d, src, k, |q, part| match h {
        How::Move(i) => q.interpolation = i,
        How::Ease(e) => q.easing = e,
        How::Handle(t) => {
            // whole keys change both sides
            if part & (KEY | LEFT) != 0 {
                q.handle_left_type = t;
            }
            if part & (KEY | RIGHT) != 0 {
                q.handle_right_type = t;
            }
            if t == HandleType::Aligned {
                align(q, part & (KEY | LEFT) != 0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> Doc {
        let mut d = Doc::default();
        d.add_object("Box", Object::default());
        for (f, v) in [(1.0, 0.0), (10.0, 5.0), (20.0, 2.0)] {
            d.key(Kind::Object, "Box", "location", f, &[v, 0.0, -v], Interpolation::Bezier).unwrap();
        }
        d.selection.objects.insert("Box".into());
        d.selection.active = Some("Box".into());
        d
    }
    #[test]
    fn names_of_channels() {
        for (p, i, g, l) in [
            ("location", 1, "Transform", "Y Location"), ("rotation_quaternion", 0, "Transform", "W Quaternion Rotation"), ("pose.bones[\"Arm.L\"].rotation_euler", 2, "Arm.L", "Z Euler Rotation"),
            ("node_tree.nodes[\"Principled BSDF\"].inputs[\"Base Color\"].default_value", 0, "Principled BSDF", "R Base Color"), ("shape_keys[\"Smile\"].value", 0, "Shape Keys", "Smile"), ("energy", 0, "", "Energy"),
        ] {
            let f = describe("a", 0, &FCurve::new(p, i));
            assert_eq!((&*f.group, &*f.label), (g, l), "{p}");
        }
    }
    #[test]
    fn moving_keys_starts_from_the_old_state() {
        let mut d = doc();
        let before = d.clone();
        let mut k = Keys::default();
        let src = sources(&d, Which::Selected, &mut k);
        assert_eq!(src.len(), 1);
        let x = src[0].info[0].id;
        k.sel.insert((x, at(10.0)), KEY);
        let base = begin(&d, &src, &k).unwrap();
        // over the last key and back again
        k.sel = transform(&mut d, &before, &base, false, |_, p, _| [p[0] + 10.0, p[1]]);
        let c = &d.actions["BoxAction"].fcurves[0];
        assert_eq!(c.keyframes.iter().map(|k| (k.frame, k.value)).collect::<Vec<_>>(), [(1.0, 0.0), (20.0, 5.0)]);
        assert!(k.sel.contains_key(&(x, at(20.0))));
        k.sel = transform(&mut d, &before, &base, false, |_, p, _| [p[0] + 2.0, p[1] + 1.0]);
        let c = &d.actions["BoxAction"].fcurves[0];
        assert_eq!(c.keyframes.iter().map(|k| (k.frame, k.value)).collect::<Vec<_>>(), [(1.0, 0.0), (12.0, 6.0), (20.0, 2.0)]);
        // copies
        transform(&mut d, &before, &base, true, |_, p, _| [p[0] + 3.0, p[1]]);
        assert_eq!(d.actions["BoxAction"].fcurves[0].keyframes.len(), 4);
        assert_eq!(d.actions["BoxAction"].fcurves[1].keyframes.len(), 3);
    }
    #[test]
    fn handles_follow_the_rules() {
        let mut k = Keyframe::new(10.0, 1.0);
        k.handle_left = [8.0, 0.0];
        k.handle_right = [13.0, 1.0];
        free_handles(&mut k, LEFT);
        assert_eq!((k.handle_left_type, k.handle_right_type), (HandleType::Aligned, HandleType::Aligned));
        assert_eq!(k.handle_right, [13.0, 2.5]);
    }
    #[test]
    fn copy_paste_and_delete() {
        let mut d = doc();
        let mut k = Keys::default();
        let src = sources(&d, Which::Selected, &mut k);
        for i in &src[0].info[..2] {
            k.sel.insert((i.id, at(1.0)), KEY);
            k.sel.insert((i.id, at(10.0)), KEY);
        }
        let t = copy(&d, &src, &k).unwrap();
        d.scene_mut().frame_current = 40.0;
        assert_eq!(paste(&mut d, &src, &mut k, &t), Ok(4));
        let frames = |d: &Doc, i: usize| d.actions["BoxAction"].fcurves[i].keyframes.iter().map(|k| k.frame).collect::<Vec<_>>();
        assert_eq!(frames(&d, 0), [1.0, 10.0, 20.0, 40.0, 49.0]);
        assert_eq!(frames(&d, 2).len(), 3);
        assert_eq!(delete(&mut d, &src, &mut k), 4);
        assert_eq!(frames(&d, 0), [1.0, 10.0, 20.0]);
    }
}
