//! Graph editor: animation curves with their keys and handles.
#![allow(dropping_copy_types)]

use super::{keys::*, keytool::*};
use crate::{canvas::*, *};
use egui::{Color32, PointerButton, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use genga_core::*;
use std::{collections::HashMap, hash::{Hash, Hasher}, sync::Arc};

pub struct GraphEditor {
    canvas: Canvas,
    top: f32,
    which: Which,
    normal: bool,
    search: String,
    width: f32,
    side: bool,
    tool: Tool,
    todo: Option<Act>,
    fit: Option<bool>,
    /// what was fitted into view last
    seen: Vec<u64>,
    /// value ranges for the normalised view, held still while keys move
    ranges: HashMap<CurveId, (f32, f32)>,
    drawn: Drawn,
}
impl Default for GraphEditor {
    fn default() -> Self {
        GraphEditor { canvas: Canvas::graph(), top: 0.0, which: Which::Selected, normal: false, search: String::new(), width: 210.0, side: false, tool: Tool::default(), todo: None, fit: None, seen: vec![], ranges: HashMap::new(), drawn: Drawn::default() }
    }
}

/// Angles are kept in radians and shown in degrees.
fn is_angle(path: &str) -> bool {
    let last = path.rsplit('.').next().unwrap_or("");
    matches!(last, "rotation_euler" | "delta_rotation" | "spot_size" | "angle") || path.ends_with("inputs[\"Rotation\"].default_value") || path.ends_with("inputs[\"Rotation\"]")
}
/// Points of a curve on the screen, one per pixel where it bends, none where it is straight.
/// Everything comes from [`FCurve::eval`].
pub fn trace(c: &FCurve, v: &Canvas, map: (f32, f32), from: f32, to: f32) -> Vec<Pos2> {
    if to <= from || c.keyframes.is_empty() {
        return vec![];
    }
    let n = ((to - from) * v.scale.x).ceil().clamp(1.0, 20_000.0) as usize;
    let mut x: Vec<f32> = (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).collect();
    // corners and jumps are exactly at keys
    let a = c.keyframes.partition_point(|k| k.frame < from);
    for (i, k) in c.keyframes.iter().enumerate().skip(a).take_while(|(_, k)| k.frame <= to).take(20_000) {
        if i > 0 && c.keyframes[i - 1].interpolation == Interpolation::Constant {
            x.push(f32::from_bits(k.frame.to_bits().wrapping_sub(if k.frame > 0.0 { 1 } else { 0 })).min(k.frame));
        }
        x.push(k.frame);
        // bounces have sharp corners between keys, and springs are steep
        if let (Interpolation::Bounce | Interpolation::Elastic, Some(next)) = (k.interpolation, c.keyframes.get(i + 1)) {
            let (a, b) = (k.frame.max(from), next.frame.min(to));
            let m = ((b - a) * v.scale.x * 4.0).clamp(0.0, 8000.0) as usize;
            x.extend((1..m).map(|i| a + (b - a) * i as f32 / m as f32));
        }
    }
    if x.len() > n + 1 {
        x.sort_by(f32::total_cmp);
    }
    let pts = x.into_iter().map(|t| v.at(t, c.eval(t) * map.0 + map.1));
    // leave out points that lie on the way: keep a cone of slopes that passes all of them
    let mut out: Vec<Pos2> = vec![];
    let (mut lo, mut hi, mut last) = (f32::NEG_INFINITY, f32::INFINITY, None::<Pos2>);
    const OFF: f32 = 0.12;
    for p in pts {
        let Some(l) = last else {
            out.push(p);
            last = Some(p);
            continue;
        };
        let o = *out.last().unwrap();
        let dx = p.x - o.x;
        if dx > 1e-3 {
            let (a, b) = ((p.y - OFF - o.y) / dx, (p.y + OFF - o.y) / dx);
            if (p.y - o.y) / dx < lo || (p.y - o.y) / dx > hi {
                out.push(l);
                let dx = (p.x - l.x).max(1e-3);
                (lo, hi) = ((p.y - OFF - l.y) / dx, (p.y + OFF - l.y) / dx);
            } else {
                (lo, hi) = (lo.max(a), hi.min(b));
            }
        } else if (p.y - l.y).abs() > OFF {
            out.push(l);
            out.push(p);
            (lo, hi) = (f32::NEG_INFINITY, f32::INFINITY);
        }
        last = Some(p);
    }
    out.extend(last);
    out
}
fn handle_color(t: HandleType) -> Color32 {
    match t {
        HandleType::Free => Color32::from_gray(0x9a),
        HandleType::Auto => Color32::from_rgb(0xc8, 0xb4, 0x30),
        HandleType::AutoClamped => Color32::from_rgb(0xe0, 0x9a, 0x3c),
        HandleType::Vector => Color32::from_rgb(0x4c, 0xb8, 0x50),
        HandleType::Aligned => Color32::from_rgb(0xd0, 0x60, 0x90),
    }
}

/// What was drawn last.
#[derive(Default)]
struct Drawn {
    state: u64,
    /// held, so that a changed action is never at the same address
    actions: Vec<Arc<Action>>,
    /// per curve: between its keys, before and after them
    paths: Vec<((u32, u32), Vec<Vec<Pos2>>)>,
    shapes: Vec<Shape>,
    /// what can be clicked: place, curve, time, part
    hits: Vec<(Pos2, CurveId, At, u8)>,
}
/// Everything but the curves themselves that changes the picture.
fn state(c: &Canvas, src: &[Source], curves: &[(u32, u32)], maps: &HashMap<CurveId, (f32, f32)>, k: &Keys) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    let r = c.rect;
    [r.left(), r.top(), r.right(), r.bottom(), c.center.x, c.center.y, c.scale.x, c.scale.y].iter().for_each(|v| v.to_bits().hash(&mut h));
    for (a, b) in curves {
        let id = src[*a as usize].info[*b as usize].id;
        let m = maps[&id];
        (id, m.0.to_bits(), m.1.to_bits(), k.chosen.contains(&id), k.locked.contains(&id)).hash(&mut h);
    }
    // the order in a hash map means nothing
    let sum = k.sel.iter().fold(0u64, |s, ((id, t), part)| s.wrapping_add((id ^ (*t as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(*part as u64 * 2 + 1).rotate_left(23)));
    (k.active, k.chosen.is_empty(), k.sel.len(), sum).hash(&mut h);
    h.finish()
}
fn draw(d: &Doc, k: &Keys, v: &View) -> Drawn {
    let (c, src, maps) = (v.canvas, v.src, v.maps);
    let see = c.visible();
    // a margin for handles that reach in from outside
    let (from, to) = (see.left() - see.width() * 0.5, see.right() + see.width() * 0.5);
    let seen = |f: &FCurve| -> std::ops::Range<usize> { f.keyframes.partition_point(|q| q.frame < from)..f.keyframes.partition_point(|q| q.frame <= to) };
    let mut order: Vec<((u32, u32), &FCurve)> = v.curves.iter().filter_map(|n| Some((*n, src[n.0 as usize].curves(d).get(n.1 as usize)?))).filter(|c| !c.1.keyframes.is_empty()).collect();
    let strong = |id: CurveId| k.chosen.is_empty() || k.chosen.contains(&id);
    order.sort_by_key(|(n, _)| {
        let id = v.info(*n).id;
        (k.active == Some(id), strong(id))
    });
    let keys: usize = order.iter().map(|(_, f)| seen(f).len()).sum();
    // handles of thousands of keys are only a mess
    let handles = keys.min(k.sel.len()) < 2500;
    let much = keys > 10_000 || order.len() > 40;
    let made = each(order, much, |(n, f)| {
        let info = v.info(n);
        let m = maps[&info.id];
        let (a, b) = (see.left(), see.right());
        let (first, last) = f.range().unwrap_or_default();
        let lines: Vec<Vec<Pos2>> = [(first.max(a), last.min(b)), (a, first.min(b)), (last.max(a), b)].into_iter().map(|(x, y)| trace(f, &c, m, x, y)).collect();
        let locked = k.locked.contains(&info.id);
        let mut color = if f.mute { Color32::from_gray(0x60) } else { info.color };
        if !strong(info.id) {
            color = color.gamma_multiply(0.35);
        }
        let w = if k.active == Some(info.id) { 2.2 } else { 1.4 };
        let mut path = vec![];
        for (j, l) in lines.iter().enumerate().filter(|l| l.1.len() > 1) {
            if Rect::from_points(l).expand(2.0).intersects(c.rect) {
                // before the first and after the last key
                path.push(Shape::line(l.to_vec(), Stroke::new(w, if j > 0 { color.gamma_multiply(0.45) } else { color })));
            }
        }
        // keys, and the handles of the selected ones
        let (mut over, mut hits, mut dots) = (vec![], vec![], vec![]);
        let mut last = f32::NEG_INFINITY;
        for q in &f.keyframes[seen(f)] {
            let at_ = c.at(q.frame, q.value * m.0 + m.1);
            let sel = k.sel.get(&(info.id, at(q.frame))).copied().unwrap_or(0);
            if sel != 0 && handles && !locked {
                for (h, t, part) in [(q.handle_left, q.handle_left_type, LEFT), (q.handle_right, q.handle_right_type, RIGHT)] {
                    let e = c.at(h[0], h[1] * m.0 + m.1);
                    if !c.rect.expand(4.0).intersects(Rect::from_two_pos(at_, e)) {
                        continue;
                    }
                    let on = sel & (KEY | part) != 0;
                    over.push(Shape::line_segment([at_, e], Stroke::new(1.2, handle_color(t).gamma_multiply(if on { 1.0 } else { 0.6 }))));
                    over.push(Shape::Circle(egui::epaint::CircleShape { center: e, radius: 3.0, fill: if on { Color32::WHITE } else { theme::WELL }, stroke: Stroke::new(1.2, handle_color(t)) }));
                    hits.push((e, info.id, at(q.frame), part));
                }
            }
            if !c.rect.expand(5.0).contains(at_) {
                continue;
            }
            if !locked {
                hits.push((at_, info.id, at(q.frame), KEY));
            }
            // keys closer than a point look like one
            if at_.x - last < 1.0 && sel == 0 {
                continue;
            }
            last = at_.x;
            let size = if sel & KEY != 0 { 3.6 } else { 2.8 };
            let color = if sel & KEY != 0 { theme::ACTIVE } else if locked { Color32::from_gray(0x70) } else if strong(info.id) { Color32::from_gray(0xd8) } else { Color32::from_gray(0x70) };
            dots.push((at_, size, color));
        }
        ((n, lines), path, over, hits, dots)
    });
    let mut out = Drawn::default();
    let mut over = vec![];
    let mut mesh = egui::Mesh::default();
    for (path, line, handles, hits, dots) in made {
        out.paths.push(path);
        out.shapes.extend(line);
        over.extend(handles);
        out.hits.extend(hits);
        for (p, size, color) in dots {
            mesh.add_colored_rect(Rect::from_center_size(p, vec2(size + 1.2, size + 1.2) * 2.0), Color32::from_black_alpha(190));
            mesh.add_colored_rect(Rect::from_center_size(p, vec2(size, size) * 2.0), color);
        }
    }
    out.shapes.extend(over);
    out.shapes.push(Shape::mesh(mesh));
    out
}

impl GraphEditor {
    fn maps(&mut self, src: &[Source], d: &Doc, busy: bool) -> HashMap<CurveId, (f32, f32)> {
        if self.normal && !busy {
            self.ranges.clear();
        }
        let mut m = HashMap::new();
        for s in src {
            for (i, c) in s.info.iter().zip(s.curves(d)) {
                let unit = if is_angle(&c.data_path) { 180.0 / std::f32::consts::PI } else { 1.0 };
                let v = if self.normal {
                    let (a, b) = *self.ranges.entry(i.id).or_insert_with(|| c.keyframes.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |m, k| (m.0.min(k.value), m.1.max(k.value))));
                    let half = if b - a > 1e-6 { (b - a) * 0.5 } else { 1.0 };
                    (1.0 / half, -(a + b) * 0.5 / half)
                } else {
                    (unit, 0.0)
                };
                m.insert(i.id, v);
            }
        }
        m
    }
}

impl Editor for GraphEditor {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(a) = menus(ui, app, "graph", GRAPH) {
            self.todo = Some(a);
        }
        ui.separator();
        let mut all = self.which == Which::All;
        if ui.toggle_value(&mut all, "All Objects").on_hover_text("Curves of everything, not only of the selection").changed() {
            self.which = if all { Which::All } else { Which::Selected };
        }
        if ui.toggle_value(&mut self.normal, "Normalize").on_hover_text("Stretch every curve to the same height").changed() {
            self.fit = Some(false);
        }
        filter(ui, &mut self.search);
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let full = ui.max_rect();
        let id = ui.scope_id().with("graph");
        let keys = shared(ui.ctx());
        let mut k = keys.lock().unwrap();
        let d = app.session.doc.clone();
        let src = sources(&d, self.which, &mut k);
        let lines = rows(&src, &k, false, &self.search, false);

        // list | curves | side panel
        let width = self.width.min(full.width() * 0.5);
        let side = if self.side { 230.0 } else { 0.0 };
        let area = Rect::from_min_max(full.min, pos2(full.left() + width, full.bottom()));
        self.canvas.rect = Rect::from_min_max(pos2(area.right(), full.top() + RULER), pos2((full.right() - side).max(area.right() + 60.0), full.bottom()));
        self.canvas.navigate(ui);
        ui.painter().rect_filled(full, 0.0, theme::WELL);

        // every curve is drawn once, also when objects share an action
        let mut seen = std::collections::HashSet::new();
        let q = self.search.to_lowercase();
        let curves: Vec<(u32, u32)> = all(&src).into_iter().filter(|c| {
            let i = &src[c.0 as usize].info[c.1 as usize];
            !k.hidden.contains(&i.id) && (q.is_empty() || i.label.to_lowercase().contains(&q) || i.group.to_lowercase().contains(&q) || src[c.0 as usize].name.to_lowercase().contains(&q)) && seen.insert(i.id)
        }).collect();
        let maps = self.maps(&src, &d, !self.tool.idle());
        let now: Vec<u64> = src.iter().map(|s| s.id).collect();
        if now != self.seen && self.tool.idle() {
            self.seen = now;
            self.fit = Some(false);
        }
        if let Some(sel) = self.fit.take() {
            let v = View { canvas: self.canvas, id, src: &src, curves: &curves, maps: &maps, graph: true };
            let mut b = v.bounds(&d, &k, sel && !k.sel.is_empty());
            if b.is_finite() {
                if b.height() < 1e-3 {
                    b = b.expand2(vec2(0.0, 1.0));
                }
                if b.width() < 1.0 {
                    b = b.expand2(vec2(10.0, 0.0));
                }
                self.canvas.fit(b, 36.0);
            } else {
                self.canvas.fit(Rect::from_min_max(pos2(d.scene.frame_start as f32, -1.0), pos2(d.scene.frame_end as f32, 1.0)), 30.0);
            }
        }
        let c = self.canvas;
        let v = View { canvas: c, id, src: &src, curves: &curves, maps: &maps, graph: true };
        let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
        time_grid(&p, &c, d.scene.frame_start as f32, d.scene.frame_end as f32);
        let s = step(c.scale.y, 34.0);
        let see = c.visible();
        for y in ticks(see.top(), see.bottom(), s) {
            let zero = y.abs() < s * 0.01;
            p.hline(c.rect.x_range(), c.y(y), Stroke::new(1.0, Color32::from_white_alpha(if zero { 40 } else { 11 })));
        }
        let back = back(ui, &c, id);

        // the curves are only sampled again when something about them changed
        let state = state(&c, &src, &curves, &maps, &k);
        let actions: Vec<Arc<Action>> = if app.editing() { vec![] } else { src.iter().filter_map(|s| d.actions.get(&s.action).cloned()).collect() };
        let mut drawn = std::mem::take(&mut self.drawn);
        let same = !app.editing() && drawn.state == state && drawn.actions.len() == actions.len() && drawn.actions.iter().zip(&actions).all(|(a, b)| Arc::ptr_eq(a, b));
        if !same {
            drawn = Drawn { state, actions, ..draw(&d, &k, &v) };
        }
        p.extend(drawn.shapes.iter().cloned());
        // value numbers at the left edge
        for y in ticks(see.top(), see.bottom(), s) {
            let g = p.layout_no_wrap(number(y, s), font(10.5), theme::TEXT_DIM);
            let r = Rect::from_min_size(pos2(c.rect.left() + 4.0, c.y(y) - g.size().y * 0.5), g.size());
            p.rect_filled(r.expand2(vec2(3.0, 0.0)), 2.0, Color32::from_black_alpha(130));
            p.galley(r.min, g, theme::TEXT_DIM);
        }
        markers(ui, app, &c, id);
        time_ruler(ui, app, &c, id);
        playhead(ui, app, &c);
        if src.is_empty() {
            empty(&p, c.rect, "Nothing here is animated", if self.which == Which::Selected { "Select an object with keys, or press I in the 3D view to make one" } else { "Press I in the 3D view to key the selection" });
        }

        // mouse
        let mouse = ui.input(|i| i.pointer.latest_pos());
        let near = |m: Pos2| drawn.hits.iter().map(|h| (h.0.distance(m) - if h.3 == KEY { 0.5 } else { 0.0 }, h)).filter(|h| h.0 < 9.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| (h.1.1, h.1.2, h.1.3));
        let on_curve = |m: Pos2| -> Option<CurveId> {
            drawn.paths.iter().flat_map(|(n, l)| l.iter().map(move |l| (n, l))).filter_map(|(n, l)| {
                let i = l.partition_point(|p| p.x < m.x);
                let (a, b) = (l.get(i.checked_sub(1)?)?, l.get(i)?);
                let t = egui::remap_clamp(m.x, a.x..=b.x.max(a.x + 1e-3), 0.0..=1.0);
                Some(((a.lerp(*b, t).y - m.y).abs(), v.info(*n).id))
            }).filter(|x| x.0 < 7.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
        };
        let mods = ui.input(|i| i.modifiers);
        if self.tool.idle() && self.tool.menu.is_none() {
            let start = ui.input(|i| i.pointer.press_origin());
            if back.drag_started_by(PointerButton::Primary) {
                match start.and_then(near) {
                    Some((id, t, part)) => {
                        // a handle moves on its own even when its key is selected
                        let have = k.sel.get(&(id, t)).copied().unwrap_or(0);
                        if part != KEY {
                            if !mods.shift {
                                k.sel.clear();
                            }
                            k.sel.insert((id, t), part);
                        } else if have & KEY == 0 {
                            if !mods.shift {
                                k.sel.clear();
                            }
                            k.sel.insert((id, t), KEY);
                        }
                        k.active = Some(id);
                        self.tool.drag(ui, &d, &k, &v);
                    }
                    None => self.tool.mode = Doing::Box(BoxSelect::from(start.unwrap_or_default())),
                }
            } else if let (true, Some(m)) = (back.clicked(), mouse) {
                match near(m) {
                    Some((id, t, part)) => {
                        if mods.shift && k.sel.get(&(id, t)).is_some_and(|s| s & part != 0) {
                            k.sel.remove(&(id, t));
                        } else {
                            if !mods.shift {
                                k.sel.clear();
                            }
                            k.sel.insert((id, t), part);
                        }
                        k.active = Some(id);
                    }
                    None => {
                        if !mods.shift {
                            k.sel.clear();
                            k.chosen.clear();
                        }
                        k.active = on_curve(m);
                        if let Some(id) = k.active {
                            k.chosen.insert(id);
                        }
                    }
                }
            }
            if let (true, Some(m)) = (back.clicked_by(PointerButton::Secondary) , mouse) {
                if mods.command {
                    let id = on_curve(m).or(k.active).or(curves.first().map(|c| v.info(*c).id));
                    let at_ = c.world(m);
                    let frame = if mods.shift { at_.x } else { at_.x.round() };
                    if let Some(id) = id.filter(|i| !k.locked.contains(i)) {
                        let (s, o) = maps[&id];
                        app.finish_edit();
                        app.edit("Insert Key", |d| {
                            for (a, list) in curves_of(&src, &curves) {
                                let Some(i) = list.iter().find(|c| c.1 == id).map(|c| c.0) else { continue };
                                if let Some(c) = d.action_mut(&a).ok().and_then(|a| a.fcurves.get_mut(i)) {
                                    let how = c.keyframes.iter().rev().find(|q| q.frame < frame).map_or(Interpolation::Bezier, |q| q.interpolation);
                                    c.insert(frame, (at_.y - o) / s, how);
                                    c.update_handles();
                                }
                            }
                        });
                        app.finish_edit();
                        k.sel.clear();
                        k.sel.insert((id, at(frame)), KEY);
                        k.active = Some(id);
                    }
                } else {
                    if let Some((id, t, _)) = near(m).filter(|h| !k.sel.contains_key(&(h.0, h.1))) {
                        k.sel.clear();
                        k.sel.insert((id, t), KEY);
                    }
                    self.tool.menu = Some((m, Menu::Context));
                }
            }
        }
        let hit = |r: Rect| -> Vec<(CurveId, At, u8)> { drawn.hits.iter().filter(|h| r.contains(h.0) && (h.3 == KEY || !drawn.hits.iter().any(|o| o.3 == KEY && o.1 == h.1 && o.2 == h.2 && r.contains(o.0)))).map(|h| (h.1, h.2, h.3)).collect() };
        self.tool.running(ui, app, &mut k, &v, hit);
        // held actions would be copied by every change
        if !app.editing() {
            self.drawn = drawn;
        }

        // the list
        self.top += Canvas::scroll(ui, area);
        let list_rect = area.with_min_y(area.top() + RULER);
        let mut l = Canvas { rect: list_rect, center: pos2(0.0, list_rect.height() * 0.5 - self.top), ..Canvas::rows() };
        l.clamp_rows(lines.len() as f32 * LINE);
        self.top = list_rect.height() * 0.5 - l.center.y;
        ui.painter().rect_filled(area.with_max_y(list_rect.top()), 0.0, Color32::from_gray(0x17));
        text_in(ui.painter(), area.with_max_y(list_rect.top()).shrink2(vec2(8.0, 0.0)), egui::Align2::LEFT_CENTER, &format!("{} curves", curves.len()), 11.0, theme::TEXT_DIM);
        if let Some(Listed::Mute(which, on)) = list(ui, id.with("list"), &l, list_rect, &d, &src, &lines, &mut k, true) {
            mute(app, &src, &which, on);
        }
        grip(ui, id, &mut self.width, area);

        let picked = self.tool.menus(ui, app, &mut k, &v);
        self.tool.paste(ui, app, &mut k, &v, full.with_max_x(c.rect.right()));
        let todo = self.todo.take().or(picked);
        match todo {
            Some(Act::ViewAll) => self.fit = Some(false),
            Some(Act::ViewSelected) => self.fit = Some(true),
            Some(Act::Side) => self.side = !self.side,
            Some(a) => self.tool.act(ui, app, &mut k, &v, a),
            None => {}
        }
        if self.side {
            panel(ui, app, &mut k, &v, full.with_min_x(c.rect.right()));
        }
    }

    fn hints(&self, _app: &App) -> Vec<Hint> {
        hints(&self.tool, true)
    }
    fn commands(&self) -> &'static [keymap::Command] {
        static ALL: std::sync::OnceLock<Vec<keymap::Command>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| register(keymap::Ctx::Graph, "graph", GRAPH))
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        self.todo = command(GRAPH, id);
        self.todo.is_some()
    }
    fn modal(&self) -> bool {
        !self.tool.idle()
    }
    fn save(&self) -> Value {
        json!({ "view": self.canvas.save(), "all": self.which == Which::All, "normalize": self.normal, "side": self.side, "width": self.width })
    }
    fn load(&mut self, v: &Value) {
        self.which = if v["all"].as_bool().unwrap_or(false) { Which::All } else { Which::Selected };
        self.normal = v["normalize"].as_bool().unwrap_or(false);
        self.side = v["side"].as_bool().unwrap_or(false);
        self.width = v["width"].as_f64().map_or(210.0, |w| w as f32).clamp(90.0, 600.0);
        if v["view"].is_array() {
            self.canvas.load(&v["view"]);
            self.fit = None;
        }
    }
}

pub fn mute(app: &mut App, src: &[Source], which: &[(u32, u32)], on: bool) {
    app.finish_edit();
    app.edit(if on { "Mute Channels" } else { "Unmute Channels" }, |d| {
        for (a, list) in curves_of(src, which) {
            if let Ok(action) = d.action_mut(&a) {
                list.iter().for_each(|c| drop(action.fcurves.get_mut(c.0).map(|f| f.mute = on)));
            }
        }
    });
    app.finish_edit();
}
/// The edge of the list can be dragged.
pub fn grip(ui: &Ui, id: egui::Id, width: &mut f32, area: Rect) {
    let r = ui.interact(Rect::from_x_y_ranges(area.right() - 3.0..=area.right() + 3.0, area.y_range()), id.with("grip"), egui::Sense::drag());
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        ui.painter().vline(area.right(), area.y_range(), Stroke::new(2.0, theme::ACCENT));
    }
    if r.dragged() {
        *width = (*width + r.drag_delta().x).clamp(90.0, 600.0);
    }
}
/// Markers as thin lines with their names at the bottom; camera cuts carry the camera's name.
pub fn markers(ui: &Ui, app: &mut App, c: &Canvas, id: egui::Id) {
    let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
    let list = app.session.doc.scene.markers.clone();
    let mut last = f32::NEG_INFINITY;
    for (i, m) in list.iter().enumerate() {
        let x = c.x(m.frame);
        if x < c.rect.left() - 100.0 || x > c.rect.right() + 10.0 {
            continue;
        }
        let y = c.rect.bottom() - 9.0;
        let color = if m.camera.is_some() { theme::ACTIVE } else { theme::TEXT };
        p.vline(x, c.rect.y_range(), Stroke::new(1.0, color.gamma_multiply(0.22)));
        p.add(Shape::convex_polygon(vec![pos2(x, y - 6.0), pos2(x + 4.5, y + 3.0), pos2(x - 4.5, y + 3.0)], color, Stroke::NONE));
        // names that would run into each other are left out
        if x > last {
            let g = p.layout_no_wrap(m.camera.clone().unwrap_or(m.name.clone()), font(10.5), color);
            last = x + g.size().x + 14.0;
            p.galley(pos2(x + 7.0, y - 7.0), g, color);
        }
        let r = ui.interact(Rect::from_center_size(pos2(x, y - 1.0), vec2(13.0, 14.0)).intersect(c.rect), id.with(("marker", i)), egui::Sense::click_and_drag());
        if r.dragged_by(PointerButton::Primary) {
            if let Some(q) = r.interact_pointer_pos() {
                let f = c.world(q).x.round();
                if f != m.frame {
                    app.edit("Move Marker", |d| drop(d.scene_mut().markers.get_mut(i).map(|m| m.frame = f)));
                }
            }
        }
        if r.drag_stopped() {
            app.edit("Move Marker", |d| d.scene_mut().markers.sort_by(|a, b| a.frame.total_cmp(&b.frame)));
        }
        if r.double_clicked() {
            set_frame(app, m.frame);
        }
        let r = r.on_hover_text(format!("{} at {}", m.name, short(m.frame)));
        egui::Popup::context_menu(&r).show(|ui| marker_menu(ui, app, i));
    }
}
pub fn marker_menu(ui: &mut Ui, app: &mut App, i: usize) {
    let Some(m) = app.session.doc.scene.markers.get(i).cloned() else { return };
    let mut name = m.name.clone();
    ui.horizontal(|ui| {
        ui.label("Name");
        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0)).changed() {
            app.edit("Rename Marker", |d| d.scene_mut().markers[i].name = name);
        }
    });
    let cameras: Vec<String> = app.session.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Camera(_))).map(|(k, _)| k.clone()).collect();
    ui.menu_button("Cut to Camera", |ui| {
        for c in std::iter::once(None).chain(cameras.into_iter().map(Some)) {
            if ui.selectable_label(m.camera == c, c.as_deref().unwrap_or("No cut")).clicked() {
                app.finish_edit();
                app.edit("Camera Cut", |d| d.scene_mut().markers[i].camera = c);
                app.finish_edit();
                ui.close();
            }
        }
    });
    if item(ui, "Delete Marker", "") {
        app.finish_edit();
        app.edit("Delete Marker", |d| drop(d.scene_mut().markers.remove(i)));
        app.finish_edit();
    }
}

/// Exact values of the active key and the settings of its curve.
fn panel(ui: &mut Ui, app: &mut App, k: &mut Keys, v: &View, r: Rect) {
    ui.painter().rect_filled(r, 0.0, theme::PANEL);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("side").max_rect(r.shrink(8.0)));
    ui.set_clip_rect(r);
    egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
        let Some(id) = k.active else {
            ui.label(egui::RichText::new("Pick a curve").color(theme::TEXT_DIM));
            return;
        };
        let Some((s, i)) = v.src.iter().find_map(|s| Some((s, s.info.iter().position(|i| i.id == id)?))) else { return };
        let info = &s.info[i];
        let Some(curve) = s.curves(&app.session.doc).get(i).cloned() else { return };
        let mut new = curve.clone();
        let unit = if is_angle(&curve.data_path) { 180.0 / std::f32::consts::PI } else { 1.0 };
        let mut label = "Change Curve";
        let key = curve.keyframes.iter().position(|q| k.sel.contains_key(&(id, at(q.frame))));
        let mut moved = None;
        if let Some(j) = key {
            widgets::section(ui, "Active Key", true, |ui| {
                let q = &mut new.keyframes[j];
                let old = q.clone();
                let speed = if unit == 1.0 { "/0.01" } else { "/0.5" };
                let num = |ui: &mut Ui, l: &str, x: &mut f32, unit: f32, spec| num_row(ui, l, (*x * unit) as f64, spec).map(|v| *x = v as f32 / unit).is_some();
                let mut f = q.frame;
                if num(ui, "Frame", &mut f, 1.0, "fr /0.2") {
                    moved = Some((q.frame, f));
                }
                let mut y = q.value;
                if num(ui, "Value", &mut y, unit, speed) {
                    let dy = y - q.value;
                    q.value = y;
                    q.handle_left[1] += dy;
                    q.handle_right[1] += dy;
                }
                table_row(ui, "Moves", &mut q.interpolation, &INTERPOLATIONS);
                if !matches!(q.interpolation, Interpolation::Bezier | Interpolation::Linear | Interpolation::Constant) {
                    table_row(ui, "Easing", &mut q.easing, &EASINGS);
                }
                for left in [true, false] {
                    ui.push_id(left, |ui| {
                        let (name, t, h) = if left { ("Left Handle", &mut q.handle_left_type, &mut q.handle_left) } else { ("Right Handle", &mut q.handle_right_type, &mut q.handle_right) };
                        table_row(ui, name, t, &HANDLES);
                        let a = num(ui, "Frame", &mut h[0], 1.0, "fr /0.1");
                        let b = num(ui, "Value", &mut h[1], unit, speed);
                        if a || b {
                            free_handles(q, if left { LEFT } else { RIGHT });
                        }
                    });
                }
                if *q != old {
                    label = "Change Key";
                }
            });
        }
        widgets::section(ui, "Curve", true, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, info.color);
                ui.label(&info.label);
            });
            ui.label(egui::RichText::new(format!("{}[{}]", curve.data_path, curve.array_index)).size(10.5).color(theme::TEXT_DIM));
            ui.label(format!("{} keys", curve.keyframes.len()));
            table_row(ui, "Outside", &mut new.extrapolation, &[(Extrapolation::Constant, "Hold"), (Extrapolation::Linear, "Go On")]);
        });
        widgets::section(ui, "Modifiers", true, |ui| modifiers(ui, &mut new.modifiers));
        if new != curve || moved.is_some() {
            new.update_handles();
            app.edit(label, |d| {
                if let Some(c) = d.action_mut(&s.action).ok().and_then(|a| a.fcurves.get_mut(i)) {
                    *c = new;
                    if let (Some((from, to)), Some(j)) = (moved, key) {
                        let mut q = c.keyframes.remove(j);
                        let dx = to - from;
                        q.frame = to;
                        q.handle_left[0] += dx;
                        q.handle_right[0] += dx;
                        c.keyframes.retain(|o| at(o.frame) != at(to));
                        let n = c.keyframes.partition_point(|o| o.frame < to);
                        c.keyframes.insert(n, q);
                        c.update_handles();
                    }
                }
            });
            if let Some((from, to)) = moved {
                k.sel.remove(&(id, at(from)));
                k.sel.insert((id, at(to)), KEY);
            }
        }
    });
}
fn modifiers(ui: &mut Ui, list: &mut Vec<FModifier>) {
    let mut gone = None;
    for (i, m) in list.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.strong(match m { FModifier::Cycles { .. } => "Repeat", FModifier::Noise { .. } => "Noise", FModifier::Stepped { .. } => "Steps" });
                if ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.small_button("×").on_hover_text("Remove").clicked()).inner {
                    gone = Some(i);
                }
            });
            let num = |ui: &mut Ui, l: &str, v: &mut f32, spec| num_row(ui, l, *v as f64, spec).into_iter().for_each(|n| *v = n as f32);
            match m {
                FModifier::Cycles { mode_before, mode_after, cycles_before, cycles_after } => {
                    let names = [(CycleMode::None, "Off"), (CycleMode::Repeat, "Repeat"), (CycleMode::RepeatOffset, "Repeat, Going On"), (CycleMode::Mirror, "Back and Forth")];
                    for (l, m, n) in [("Before", mode_before, cycles_before), ("After", mode_after, cycles_after)] {
                        table_row(ui, l, m, &names);
                        if *m != CycleMode::None {
                            ui.push_id(l, |ui| num_row(ui, "Times", *n as f64, "0..10000 .0 /0.1")).inner.into_iter().for_each(|v| *n = v as _);
                        }
                    }
                    ui.label(egui::RichText::new("0 times: without end").size(10.5).color(theme::TEXT_DIM));
                }
                FModifier::Noise { strength, scale, phase, offset } => {
                    num(ui, "Strength", strength, "/0.01");
                    num(ui, "Wave Length", scale, "0.01.. fr /0.1");
                    num(ui, "Variation", phase, "/0.05");
                    num(ui, "Shift", offset, "fr /0.1");
                }
                FModifier::Stepped { frame_step, frame_offset } => {
                    num(ui, "Step", frame_step, "0.01.. fr /0.1");
                    num(ui, "Shift", frame_offset, "fr /0.1");
                }
            }
            ui.separator();
        });
    }
    gone.map(|i| list.remove(i));
    ui.menu_button("+ Add", |ui| {
        for (l, m) in [
            ("Repeat", FModifier::Cycles { mode_before: CycleMode::Repeat, mode_after: CycleMode::Repeat, cycles_before: 0, cycles_after: 0 }),
            ("Noise", FModifier::Noise { strength: 1.0, scale: 5.0, phase: 0.0, offset: 0.0 }),
            ("Steps", FModifier::Stepped { frame_step: 2.0, frame_offset: 0.0 }),
        ] {
            if item(ui, l, "") {
                list.push(m);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The drawn line is the curve: checked against `FCurve::eval` between its points.
    #[test]
    fn lines_follow_the_curve() {
        let mut c = FCurve::new("location", 0);
        for (f, v, i) in [(0.0, 0.0, Interpolation::Bezier), (12.0, 3.0, Interpolation::Bounce), (30.0, -2.0, Interpolation::Constant), (44.0, 4.0, Interpolation::Elastic), (60.0, 1.0, Interpolation::Linear), (80.0, 2.0, Interpolation::Bezier)] {
            c.insert(f, v, i);
        }
        c.update_handles();
        c.modifiers.push(FModifier::Noise { strength: 0.4, scale: 4.0, phase: 0.3, offset: 0.0 });
        let v = Canvas { rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 500.0)), center: pos2(40.0, 1.0), scale: vec2(12.0, 50.0), ..Canvas::graph() };
        let l = trace(&c, &v, (1.0, 0.0), 0.0, 80.0);
        assert!(l.len() < 900, "{}", l.len());
        for i in 0..1600 {
            let t = i as f32 / 20.0;
            let want = v.at(t, c.eval(t));
            let j = l.partition_point(|p| p.x < want.x).clamp(1, l.len() - 1);
            let y = egui::remap_clamp(want.x, l[j - 1].x..=l[j].x.max(l[j - 1].x + 1e-3), l[j - 1].y..=l[j].y);
            // the jump at 44 is a vertical line
            if (t - 44.0).abs() > 0.2 {
                assert!((y - want.y).abs() < 1.6, "at {t}: {y} {}", want.y);
            }
        }
    }
}
