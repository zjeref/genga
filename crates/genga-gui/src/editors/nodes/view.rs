//! Where everything in a node is, and how it is painted.

use super::{
    fields::{self, number, *},
    tree::*,
};
use crate::{canvas::*, *};
use egui::{Align2, Color32, CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use genga_core::*;
use std::collections::{HashMap, HashSet};

pub const HEAD: f32 = 24.0;
const ROW: f32 = 22.0;
const PICTURE: f32 = 96.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Out(usize),
    In(usize),
    Prop(usize),
    Panel(&'static str, bool),
    /// the empty socket of group inputs and outputs: a link dropped here makes a new socket
    New,
}
/// A node with its size and sockets. World units, y up.
pub struct Laid {
    pub name: String,
    pub rect: Rect,
    pub ins: Vec<Sock>,
    pub outs: Vec<Sock>,
    pub in_at: Vec<Pos>,
    pub out_at: Vec<Pos>,
    pub new_at: Option<Pos>,
    /// top edge below the node's top, height
    pub rows: Vec<(Row, f32, f32)>,
}
pub type Pos = egui::Pos2;

pub fn width(n: &Node) -> f32 {
    match n.kind.as_str() {
        "ShaderNodeBsdfPrincipled" | "GengaToon" | "GengaSkyAnime" | "ShaderNodeValToRGB" | "ShaderNodeRGBCurve" | "ShaderNodeTexImage" | "ShaderNodeTexEnvironment" => 240.0,
        "NodeReroute" => 16.0,
        _ if n.def().category == "texture" || n.def().category == "shader" => 180.0,
        _ => 160.0,
    }
}
pub fn is_angle(kind: &str, name: &str) -> bool {
    matches!((kind, name), ("ShaderNodeMapping" | "ShaderNodeVectorRotate", "Rotation" | "Angle") | (_, "sun_elevation" | "sun_rotation" | "sun_size"))
}
/// Position of every node. `folded` says which panels are closed.
pub fn lay_out(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, toggled: &HashSet<(String, &'static str)>) -> Vec<Laid> {
    let linked: HashSet<(&str, &str)> = t.links.iter().map(|l| (&*l.to_node, &*l.to_socket)).collect();
    let mut out: Vec<Laid> = t.nodes.iter().filter(|(_, n)| n.kind != "NodeFrame").map(|(k, n)| lay(d, me, t, k, n, toggled, &linked)).collect();
    // frames around what is in them, inner ones first
    let mut frames: Vec<&String> = t.nodes.iter().filter(|(_, n)| n.kind == "NodeFrame").map(|(k, _)| k).collect();
    let depth = |k: &str| {
        let (mut at, mut i) = (k, 0);
        while let Some(p) = t.nodes.get(at).and_then(|n| n.parent.as_deref()).filter(|_| i < 32) {
            (at, i) = (p, i + 1);
        }
        i
    };
    frames.sort_by_key(|k| std::cmp::Reverse(depth(k)));
    let mut boxes: HashMap<&str, Rect> = HashMap::new();
    for l in &out {
        if let Some(p) = t.nodes[&l.name].parent.as_deref() {
            let b = boxes.entry(p).or_insert(Rect::NOTHING);
            *b = b.union(l.rect);
        }
    }
    let mut made = vec![];
    for k in frames {
        let n = &t.nodes[k];
        let r = match boxes.get(&**k) {
            Some(b) => Rect::from_min_max(b.min - vec2(22.0, 22.0), b.max + vec2(22.0, 40.0)),
            None => Rect::from_two_pos(pos2(n.location[0], n.location[1]), pos2(n.location[0] + 220.0, n.location[1] - 140.0)),
        };
        if let Some(p) = n.parent.as_deref() {
            let b = boxes.entry(p).or_insert(Rect::NOTHING);
            *b = b.union(r);
        }
        made.push(Laid { name: k.clone(), rect: r, ins: vec![], outs: vec![], in_at: vec![], out_at: vec![], new_at: None, rows: vec![] });
    }
    // outer frames are painted first
    made.reverse();
    made.append(&mut out);
    made
}
fn lay(d: &Doc, me: Option<&NodeGroup>, t: &NodeTree, name: &str, n: &Node, toggled: &HashSet<(String, &'static str)>, linked: &HashSet<(&str, &str)>) -> Laid {
    let ins = inputs(d, me, t, name, n);
    let outs = outputs(d, me, t, name, n);
    let w = width(n);
    let [x, y] = n.location;
    let mut l = Laid { name: name.into(), rect: Rect::NOTHING, in_at: vec![], out_at: vec![], new_at: None, ins, outs, rows: vec![] };
    if n.kind == "NodeReroute" {
        l.rect = Rect::from_two_pos(pos2(x - 8.0, y - 8.0), pos2(x + 8.0, y + 8.0));
        (l.in_at, l.out_at) = (vec![pos2(x, y)], vec![pos2(x, y)]);
        return l;
    }
    if n.hide {
        let used = l.ins.iter().filter(|s| linked.contains(&(name, &*s.id))).count().max(l.outs.len()).max(1);
        let h = 30f32.max(used as f32 * 10.0 + 12.0);
        l.rect = Rect::from_two_pos(pos2(x, y), pos2(x + w.min(180.0), y - h));
        // linked sockets spread over the side, the others sit in the middle
        let mut k = 0;
        l.in_at = l.ins.iter().map(|s| if linked.contains(&(name, &*s.id)) { k += 1; pos2(x, y - h * k as f32 / (used + 1) as f32) } else { pos2(x, y - h * 0.5) }).collect();
        if k == 1 {
            l.in_at.iter_mut().for_each(|p| p.y = y - h * 0.5);
        }
        l.out_at = (0..l.outs.len()).map(|i| pos2(l.rect.right(), y - h * (i + 1) as f32 / (l.outs.len() + 1) as f32)).collect();
        return l;
    }
    let mut top = HEAD + 5.0;
    let mut rows = vec![];
    let mut put = |r: Row, h: f32| {
        rows.push((r, top, h));
        top += h;
        top - h
    };
    for i in 0..l.outs.len() {
        let h = if n.kind == "ShaderNodeRGB" { 64.0 } else { ROW };
        let at = put(Row::Out(i), h);
        l.out_at.push(pos2(x + w, y - at - ROW * 0.5));
    }
    let group_end = matches!(n.kind.as_str(), "NodeGroupInput" | "NodeGroupOutput");
    for (i, p) in n.def().props.iter().enumerate() {
        if !prop_shown(n, &p.name) {
            continue;
        }
        let h = match p.kind {
            PropKind::Ramp => RAMP_HEIGHT + 4.0,
            PropKind::Curves => CURVES_HEIGHT + 4.0,
            PropKind::Image if n.props[&p.name].is_string() => PICTURE + ROW + 4.0,
            _ => ROW,
        };
        put(Row::Prop(i), h);
    }
    let mut panel = None;
    let mut open = true;
    let mut panel_y = 0.0;
    for (i, s) in l.ins.iter().enumerate() {
        if s.panel != panel {
            panel = s.panel;
            let p = panel.unwrap_or("");
            // open when something in it is used, unless the user says otherwise
            let used = l.ins.iter().filter(|k| k.panel == panel).any(|k| linked.contains(&(name, &*k.id)) || n.inputs.get(&k.id) != k.default.as_ref());
            open = used != toggled.contains(&(name.to_string(), p));
            panel_y = put(Row::Panel(p, open), ROW);
        }
        if !open {
            l.in_at.push(pos2(x, y - panel_y - ROW * 0.5));
            continue;
        }
        let vector = s.kind == SocketKind::Vector && s.default.is_some() && !linked.contains(&(name, &*s.id));
        let at = put(Row::In(i), if vector { ROW * 4.0 - 3.0 } else { ROW });
        l.in_at.push(pos2(x, y - at - ROW * 0.5));
    }
    if group_end {
        let at = put(Row::New, ROW);
        l.new_at = Some(pos2(if n.kind == "NodeGroupInput" { x + w } else { x }, y - at - ROW * 0.5));
    }
    l.rows = rows;
    l.rect = Rect::from_two_pos(pos2(x, y), pos2(x + w, y - top - 6.0));
    l
}

pub fn head_color(category: &str) -> Color32 {
    match category {
        "input" => Color32::from_rgb(0x83, 0x31, 0x4a),
        "output" => Color32::from_rgb(0x52, 0x2a, 0x36),
        "shader" => Color32::from_rgb(0x2b, 0x65, 0x2b),
        "texture" => Color32::from_rgb(0x79, 0x46, 0x1d),
        "color" => Color32::from_rgb(0x6e, 0x6e, 0x1d),
        "vector" => Color32::from_rgb(0x3c, 0x3c, 0x83),
        "converter" => Color32::from_rgb(0x24, 0x62, 0x83),
        "group" => Color32::from_rgb(0x1f, 0x6a, 0x50),
        _ => Color32::from_gray(0x44),
    }
}
pub fn socket_color(k: SocketKind) -> Color32 {
    match k {
        SocketKind::Shader => Color32::from_rgb(0x63, 0xc7, 0x63),
        SocketKind::Color => Color32::from_rgb(0xc7, 0xc7, 0x29),
        SocketKind::Vector => Color32::from_rgb(0x7a, 0x74, 0xe0),
        SocketKind::Float => Color32::from_rgb(0xa1, 0xa1, 0xa1),
        SocketKind::Int => Color32::from_rgb(0x59, 0x8c, 0x5c),
        SocketKind::Bool => Color32::from_rgb(0xcc, 0xa6, 0xd6),
    }
}
/// The curve of a link between two points on the screen.
pub fn wire(a: Pos, b: Pos) -> [Pos; 4] {
    let dx = (b.x - a.x).abs();
    let reach = (dx * 0.5).max((b - a).length().min(160.0) * 0.32);
    [a, a + vec2(reach, 0.0), b - vec2(reach, 0.0), b]
}
pub fn on_wire(w: &[Pos; 4], t: f32) -> Pos {
    let s = 1.0 - t;
    let k = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
    pos2((0..4).map(|i| w[i].x * k[i]).sum(), (0..4).map(|i| w[i].y * k[i]).sum())
}
pub fn draw_wire(p: &egui::Painter, w: [Pos; 4], z: f32, from: Color32, to: Color32, strong: bool) {
    let thick = (if strong { 3.2 } else { 2.2 } * z).clamp(1.0, 5.0);
    let n = (((w[3] - w[0]).length() / 14.0) as usize).clamp(8, 40);
    let pts: Vec<Pos> = (0..=n).map(|i| on_wire(&w, i as f32 / n as f32)).collect();
    if z > 0.35 {
        p.line(pts.clone(), Stroke::new(thick + 2.4 * z, Color32::from_black_alpha(130)));
    }
    if from == to {
        p.line(pts, Stroke::new(thick, from));
    } else {
        let (x0, x1) = (w[0].x, w[3].x);
        p.line(pts, egui::epaint::PathStroke::new_uv(thick, move |_, q| from.lerp_to_gamma(to, if (x1 - x0).abs() < 1.0 { 0.5 } else { ((q.x - x0) / (x1 - x0)).clamp(0.0, 1.0) })));
    }
}

/// What a value change asks for.
pub enum Do {
    Input(String, String, SocketValue, bool),
    Output(String, String, SocketValue, bool),
    Prop(String, String, Value, bool),
    Panel(String, &'static str),
    OpenImage(String, String),
    EnterGroup(String),
}
/// What the painter must know about the editor.
pub struct Look<'a> {
    pub doc: &'a Doc,
    pub tree: &'a NodeTree,
    pub canvas: &'a Canvas,
    pub id: Id,
    pub selected: bool,
    pub active: bool,
    /// `nodes["X"].inputs["Y"]` -> state
    pub keyed: &'a HashMap<String, Keyed>,
    /// a link is being dragged: values stay quiet
    pub quiet: bool,
}
pub fn key_path(node: &str, what: &str, name: &str) -> String {
    format!("node_tree.nodes[{}].{what}[{}]", props::quote(node), props::quote(name))
}

/// Paint a frame node.
pub fn draw_frame(ui: &Ui, k: &Look, l: &Laid) {
    let n = &k.tree.nodes[&l.name];
    let z = k.canvas.scale.x;
    let r = Rect::from_two_pos(k.canvas.at(l.rect.left(), l.rect.top()), k.canvas.at(l.rect.right(), l.rect.bottom()));
    ui.painter().rect(r, 6.0 * z, Color32::from_rgba_unmultiplied(0x10, 0x10, 0x10, 110), Stroke::new(if k.selected { 1.6 } else { 1.0 }, outline(k)), StrokeKind::Outside);
    let text = if n.label.is_empty() { "" } else { &n.label };
    let size = 15.0 * z;
    if size > 4.0 {
        text_in(ui.painter(), Rect::from_min_size(r.min + vec2(0.0, 2.0 * z), vec2(r.width(), 26.0 * z)), Align2::CENTER_CENTER, text, size, theme::TEXT);
    }
}
fn outline(k: &Look) -> Color32 {
    if k.active { Color32::WHITE } else if k.selected { theme::SELECTED } else { Color32::from_gray(0x10) }
}
/// Paint a node with its fields. Changes are collected in `out`; returns the field under the mouse.
pub fn draw_node(ui: &mut Ui, k: &Look, l: &Laid, out: &mut Vec<Do>) -> Option<String> {
    let n = &k.tree.nodes[&l.name];
    let z = k.canvas.scale.x;
    let r = Rect::from_two_pos(k.canvas.at(l.rect.left(), l.rect.top()), k.canvas.at(l.rect.right(), l.rect.bottom()));
    let color = head_color(&n.def().category);
    if n.kind == "NodeReroute" {
        let c = socket_color(l.ins[0].kind);
        ui.painter().circle(r.center(), 6.0 * z, c, Stroke::new(if k.selected { 2.0 } else { 1.0 }, outline(k)));
        return None;
    }
    let dim = if n.mute { 0.55 } else { 1.0 };
    let round = 6.0 * z;
    if z > 0.3 {
        ui.painter().add(egui::Shadow { offset: [0, (3.0 * z) as i8], blur: (12.0 * z).min(60.0) as u8, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(r, round));
    }
    ui.painter().rect_filled(r, round, Color32::from_rgba_unmultiplied(0x30, 0x30, 0x30, if n.mute { 150 } else { 245 }));
    let head = r.with_max_y(if n.hide { r.bottom() } else { r.top() + HEAD * z });
    let corner = CornerRadius::from(round);
    ui.painter().rect_filled(head, if n.hide { corner } else { CornerRadius { sw: 0, se: 0, ..corner } }, color.gamma_multiply(dim));
    ui.painter().rect_stroke(r, round, Stroke::new(if k.selected { 1.8 } else { 1.0 }, outline(k)), StrokeKind::Outside);
    let size = 12.0 * z;
    if size < 3.2 {
        return None;
    }
    let mut text = title(n);
    if n.mute {
        text += " (muted)";
    }
    // the triangle folds the node
    let tri = Rect::from_min_size(head.min, vec2(20.0 * z, head.height().min(HEAD * z)));
    let fold = ui.interact(tri, k.id.with((&l.name, "fold")), Sense::click());
    let c = tri.center() + vec2(1.0 * z, 0.0);
    if n.hide {
        let s = 3.5 * z;
        ui.painter().add(egui::Shape::line(vec![c + vec2(-s * 0.5, -s), c + vec2(s * 0.5, 0.0), c + vec2(-s * 0.5, s)], Stroke::new(1.5 * z, theme::TEXT)));
    } else {
        arrow(ui, c, 3.5 * z, theme::TEXT);
    }
    if fold.clicked() {
        out.push(Do::Prop(l.name.clone(), "\0hide".into(), json!(!n.hide), false));
    }
    let mut right = head.right() - 6.0 * z;
    if n.kind == "ShaderNodeGroup" {
        let b = Rect::from_center_size(pos2(right - 8.0 * z, head.top() + HEAD * 0.5 * z), vec2(16.0, 16.0) * z);
        if small_button(ui, k.id.with((&l.name, "enter")), b, z, "›", "Edit this group (Tab)") {
            out.push(Do::EnterGroup(l.name.clone()));
        }
        right = b.left();
    }
    text_in(ui.painter(), Rect::from_x_y_ranges(tri.right()..=right, head.y_range()), Align2::LEFT_CENTER, &text, size, Color32::WHITE);
    let mut over = None;
    if !n.hide && size > 4.6 {
        for (row, top, h) in &l.rows {
            let band = Rect::from_min_size(pos2(r.left(), r.top() + top * z), vec2(r.width(), h * z));
            if !band.intersects(ui.clip_rect()) {
                continue;
            }
            if let Some(p) = draw_row(ui, k, l, n, row, band, z, out) {
                over = Some(p);
            }
        }
    }
    over
}
#[allow(clippy::too_many_arguments)]
fn draw_row(ui: &mut Ui, k: &Look, l: &Laid, n: &Node, row: &Row, band: Rect, z: f32, out: &mut Vec<Do>) -> Option<String> {
    let inner = Rect::from_min_size(band.min + vec2(11.0 * z, 1.0 * z), vec2(band.width() - 22.0 * z, 20.0 * z));
    let size = 11.5 * z;
    let id = k.id.with(&l.name);
    let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|p| band.contains(*p) && on_top(ui, *p));
    let live = |e: Edit<SocketValue>| match e {
        Edit::Drag(v) => (v, true),
        Edit::Set(v) => (v, false),
    };
    match row {
        Row::Panel(name, open) => {
            let resp = ui.interact(band, id.with(("panel", *name)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, *open, *name));
            ui.painter().rect_filled(band.shrink2(vec2(1.0, 1.0)), 0.0, Color32::from_white_alpha(if resp.hovered() { 18 } else { 8 }));
            let c = pos2(inner.left() + 4.0 * z, band.center().y);
            if *open {
                arrow(ui, c, 3.0 * z, theme::TEXT_DIM);
            } else {
                let s = 3.0 * z;
                ui.painter().add(egui::Shape::line(vec![c + vec2(-s * 0.5, -s), c + vec2(s * 0.5, 0.0), c + vec2(-s * 0.5, s)], Stroke::new(1.3 * z, theme::TEXT_DIM)));
            }
            text_in(ui.painter(), inner.with_min_x(inner.left() + 14.0 * z), Align2::LEFT_CENTER, name, size, theme::TEXT);
            if resp.clicked() {
                out.push(Do::Panel(l.name.clone(), name));
            }
            None
        }
        Row::New => {
            text_in(ui.painter(), inner, if n.kind == "NodeGroupInput" { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER }, "", size, theme::TEXT_DIM);
            None
        }
        Row::Out(i) => {
            let s = &l.outs[*i];
            let path = key_path(&l.name, "outputs", &s.id);
            match n.outputs.get(&s.id) {
                Some(SocketValue::Color(c)) => {
                    if let Some(e) = swatch(ui, id.with(("out", i)), inner.with_max_y(band.bottom() - 2.0 * z), z, &s.label, *c, false) {
                        let (v, live) = live(match e { Edit::Drag(c) => Edit::Drag(SocketValue::Color(c)), Edit::Set(c) => Edit::Set(SocketValue::Color(c)) });
                        out.push(Do::Output(l.name.clone(), s.id.clone(), v, live));
                    }
                }
                Some(SocketValue::Float(f)) => {
                    let num = Num { keyed: k.keyed.get(&path).copied().unwrap_or_default(), ..Num::new(&s.label) };
                    if let (_, Some(e)) = number(ui, id.with(("out", i)), inner, z, &num, *f) {
                        let (v, live) = live(match e { Edit::Drag(c) => Edit::Drag(SocketValue::Float(c)), Edit::Set(c) => Edit::Set(SocketValue::Float(c)) });
                        out.push(Do::Output(l.name.clone(), s.id.clone(), v, live));
                    }
                }
                Some(SocketValue::Vector(v)) => {
                    text_in(ui.painter(), inner, Align2::RIGHT_CENTER, &format!("{} {} {}", short(v[0]), short(v[1]), short(v[2])), size, theme::TEXT);
                }
                _ => {
                    text_in(ui.painter(), inner, Align2::RIGHT_CENTER, &s.label, size, theme::TEXT);
                    return None;
                }
            }
            mouse.map(|_| path)
        }
        Row::In(i) => {
            let s = &l.ins[*i];
            let linked = k.tree.input_link(&l.name, &s.id).is_some();
            let value = n.inputs.get(&s.id).or(s.default.as_ref());
            let path = key_path(&l.name, "inputs", &s.id);
            let keyed = k.keyed.get(&path).copied().unwrap_or_default();
            let fid = id.with(("in", &s.id));
            let mut send = |v: SocketValue, live: bool| out.push(Do::Input(l.name.clone(), s.id.clone(), v, live));
            match value {
                Some(v) if !linked && !k.quiet => match (s.kind, v) {
                    (SocketKind::Color, v) => {
                        text_in(ui.painter(), inner.with_max_x(inner.left() + inner.width() * 0.6), Align2::LEFT_CENTER, &s.label, size, theme::TEXT);
                        let b = inner.with_min_x(inner.left() + inner.width() * 0.6);
                        match swatch(ui, fid, b, z, &s.label, v.as_rgba(), true) {
                            Some(Edit::Drag(c)) => send(SocketValue::Color(c), true),
                            Some(Edit::Set(c)) => send(SocketValue::Color(c), false),
                            None => {}
                        }
                    }
                    (SocketKind::Vector, v) => {
                        text_in(ui.painter(), inner, Align2::LEFT_CENTER, &s.label, size, theme::TEXT);
                        let mut c = v.as_vec3().to_array();
                        for a in 0..3 {
                            let f = inner.translate(vec2(0.0, (a as f32 + 1.0) * 21.0 * z - 1.0 * z));
                            let num = Num { degrees: is_angle(&n.kind, &s.id), keyed, ..Num::new(["X", "Y", "Z"][a]) };
                            if let (_, Some(e)) = number(ui, fid.with(a), f, z, &num, c[a]) {
                                let live = matches!(e, Edit::Drag(_));
                                let (Edit::Drag(x) | Edit::Set(x)) = e;
                                c[a] = x;
                                send(SocketValue::Vector(c), live);
                            }
                        }
                    }
                    (SocketKind::Bool, v) => {
                        if check(ui, fid, inner, z, &s.label, v.as_f32() != 0.0, keyed).1 {
                            send(SocketValue::Bool(v.as_f32() == 0.0), false);
                        }
                    }
                    (SocketKind::Shader, _) => text_in(ui.painter(), inner, Align2::LEFT_CENTER, &s.label, size, theme::TEXT),
                    (kind, v) => {
                        let num = Num { whole: kind == SocketKind::Int, degrees: is_angle(&n.kind, &s.id), keyed, ..Num::new(&s.label).range(s.min, s.max) };
                        match number(ui, fid, inner, z, &num, v.as_f32()).1 {
                            Some(Edit::Drag(x)) => send(SocketValue::Float(x), true),
                            Some(Edit::Set(x)) => send(SocketValue::Float(x), false),
                            None => {}
                        }
                    }
                },
                _ => text_in(ui.painter(), inner, Align2::LEFT_CENTER, &s.label, size, theme::TEXT),
            }
            (value.is_some() && !linked).then_some(()).and(mouse).map(|_| path)
        }
        Row::Prop(i) => {
            let p = &n.def().props[*i];
            let v = n.props.get(&p.name).unwrap_or(&p.default);
            let label = words(&p.name.to_uppercase());
            let fid = id.with(("prop", &p.name));
            let path = format!("node_tree.nodes[{}].props.{}", props::quote(&l.name), p.name);
            let keyed = k.keyed.get(&path).copied().unwrap_or_default();
            let mut send = |v: Value, live: bool| out.push(Do::Prop(l.name.clone(), p.name.clone(), v, live));
            let big = inner.with_max_y(band.bottom() - 3.0 * z);
            match &p.kind {
                PropKind::Enum(all) => {
                    if let Some(c) = choice(ui, fid, inner, z, &label, v.as_str().unwrap_or(""), all) {
                        send(json!(c), false);
                    }
                }
                PropKind::Bool => {
                    let on = v.as_bool() == Some(true);
                    if check(ui, fid, inner, z, &label, on, keyed).1 {
                        send(json!(!on), false);
                    }
                }
                PropKind::Int | PropKind::Float => {
                    let whole = matches!(p.kind, PropKind::Int);
                    let num = Num { whole, degrees: is_angle(&n.kind, &p.name), keyed, ..Num::new(&label).range(if whole { 0.0 } else { f32::NEG_INFINITY }, f32::INFINITY) };
                    let value = |x: f32| if whole { json!(x.round() as i64) } else { json!(x) };
                    match number(ui, fid, inner, z, &num, v.as_f64().unwrap_or(0.0) as f32).1 {
                        Some(Edit::Drag(x)) => send(value(x), true),
                        Some(Edit::Set(x)) => send(value(x), false),
                        None => {}
                    }
                }
                PropKind::Text if n.kind == "ShaderNodeGroup" => {
                    let all: Vec<String> = k.doc.node_groups.keys().cloned().collect();
                    if let Some(c) = choice(ui, fid, inner, z, "Node group", v.as_str().unwrap_or(""), &all) {
                        send(json!(c), false);
                    }
                }
                PropKind::Text => {
                    if let Some(t) = text_field(ui, fid, inner, z, &label, v.as_str().unwrap_or("")) {
                        send(json!(t), false);
                    }
                }
                PropKind::Image => image_row(ui, k, l, &p.name, fid, inner, big, z, v.as_str(), out),
                PropKind::Ramp => match fields::ramp(ui, fid, big, z, v) {
                    Some(Edit::Drag(v)) => send(v, true),
                    Some(Edit::Set(v)) => send(v, false),
                    None => {}
                },
                PropKind::Curves => match fields::curves(ui, fid, big, z, v) {
                    Some(Edit::Drag(v)) => send(v, true),
                    Some(Edit::Set(v)) => send(v, false),
                    None => {}
                },
            }
            mouse.filter(|_| matches!(p.kind, PropKind::Bool | PropKind::Int | PropKind::Float)).map(|_| path)
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn image_row(ui: &mut Ui, k: &Look, l: &Laid, prop: &str, id: Id, inner: Rect, big: Rect, z: f32, now: Option<&str>, out: &mut Vec<Do>) {
    let open = inner.with_min_x(inner.right() - 24.0 * z);
    let pick = inner.with_max_x(open.left() - 3.0 * z);
    let all: Vec<String> = k.doc.images.keys().cloned().collect();
    let resp = ui.interact(pick, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Image"));
    ui.painter().rect(pick, 4.0 * z, if resp.hovered() { theme::WIDGET } else { Color32::from_gray(0x2e) }, Stroke::new(1.0, Color32::from_gray(0x16)), StrokeKind::Inside);
    text_in(ui.painter(), pick.shrink2(vec2(7.0 * z, 0.0)), Align2::LEFT_CENTER, now.unwrap_or("No image"), 11.5 * z, if now.is_some() { theme::TEXT } else { theme::TEXT_DIM });
    arrow(ui, pos2(pick.right() - 9.0 * z, pick.center().y), 3.5 * z, theme::TEXT_DIM);
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(190.0);
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for a in &all {
                ui.horizontal(|ui| {
                    if let pictures::Loaded::Ready { texture, .. } = pictures::image(ui.ctx(), k.doc, a) {
                        ui.add(egui::Image::new(&texture).fit_to_exact_size(vec2(22.0, 22.0)));
                    }
                    if ui.selectable_label(now == Some(a), a).clicked() {
                        out.push(Do::Prop(l.name.clone(), prop.into(), json!(a), false));
                        ui.close();
                    }
                });
            }
            if all.is_empty() {
                ui.label(egui::RichText::new("No images yet: open one").color(theme::TEXT_DIM));
            }
        });
        if now.is_some() && item(ui, "Unlink", "") {
            out.push(Do::Prop(l.name.clone(), prop.into(), Value::Null, false));
        }
    });
    if small_button(ui, id.with("open"), open, z, "…", "Open a picture") {
        out.push(Do::OpenImage(l.name.clone(), prop.into()));
    }
    let Some(now) = now else { return };
    let pic = big.with_min_y(inner.bottom() + 4.0 * z);
    ui.painter().rect_filled(pic, 3.0 * z, Color32::from_gray(0x1a));
    match pictures::image(ui.ctx(), k.doc, now) {
        pictures::Loaded::Ready { texture, size } => {
            let f = (pic.width() / size[0] as f32).min(pic.height() / size[1] as f32);
            let r = Rect::from_center_size(pic.center(), vec2(size[0] as f32 * f, size[1] as f32 * f));
            ui.painter().image(texture.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        pictures::Loaded::Loading => text_in(ui.painter(), pic, Align2::CENTER_CENTER, "loading", 11.0 * z, theme::TEXT_DIM),
        pictures::Loaded::Failed(e) => {
            text_in(ui.painter(), pic.shrink(5.0 * z), Align2::CENTER_CENTER, &e, 10.5 * z, theme::ERROR);
            ui.interact(pic, id.with("pic"), Sense::hover()).on_hover_text(e);
        }
    }
}
pub fn draw_socket(ui: &Ui, p: Pos, z: f32, kind: SocketKind, on: bool) {
    let c = socket_color(kind);
    ui.painter().circle(p, if on { 6.5 } else { 4.6 } * z.max(0.35), c, Stroke::new(1.0 * z.max(0.5), if on { Color32::WHITE } else { Color32::from_gray(0x14) }));
}
