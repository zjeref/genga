//! The Add menu: categories, search, and only what fits when a link is waiting for a node.

use super::tree::{Owner, fits};
use crate::{canvas::*, *};
use egui::{Id, Key, Pos2, Ui, vec2};
use genga_core::*;

/// A link that waits for its other end.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    pub node: String,
    pub socket: String,
    /// the known end is an output
    pub out: bool,
    pub kind: SocketKind,
}
#[derive(Clone, Debug)]
pub struct Picked {
    pub node: Node,
    /// where the waiting link goes in
    pub socket: Option<String>,
    pub from: Option<Loose>,
}
pub struct AddMenu {
    pub at: Pos2,
    pub from: Option<Loose>,
    query: String,
    row: usize,
    category: Option<&'static str>,
    fresh: bool,
}
struct Entry {
    label: String,
    kind: &'static str,
    group: Option<String>,
    socket: Option<String>,
}
const CATEGORIES: &[(&str, &str)] = &[("input", "Input"), ("output", "Output"), ("shader", "Shader"), ("texture", "Texture"), ("color", "Color"), ("vector", "Vector"), ("converter", "Converter"), ("group", "Group"), ("layout", "Layout")];

impl AddMenu {
    pub fn new(at: Pos2, from: Option<Loose>) -> Self {
        AddMenu { at, from, query: String::new(), row: 0, category: None, fresh: true }
    }
    /// `Some(None)` = closed without a choice.
    pub fn show(&mut self, ui: &Ui, doc: &Doc, owner: &Owner) -> Option<Option<Picked>> {
        let mut out = None;
        let area = egui::Area::new(Id::unique("add node")).order(egui::Order::Foreground).fixed_pos(self.at).constrain_to(ui.ctx().content_rect());
        let r = area.show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_width(210.0);
                let hint = if self.from.is_some() { "Search nodes that fit" } else { "Search" };
                let t = ui.add(egui::TextEdit::singleline(&mut self.query).id(Id::unique("add node search")).hint_text(hint).desired_width(f32::INFINITY));
                if std::mem::take(&mut self.fresh) {
                    t.request_focus();
                }
                if t.changed() {
                    self.row = 0;
                }
                ui.add_space(4.0);
                if self.query.is_empty() && self.from.is_none() {
                    self.categories(ui, doc, owner, &mut out);
                } else {
                    self.found(ui, doc, owner, &mut out);
                }
            });
        });
        let (esc, press, at) = ui.input(|i| (i.key_pressed(Key::Escape), i.pointer.any_pressed(), i.pointer.latest_pos()));
        // a second column hangs over the edge of the first
        let over = at.and_then(|p| ui.ctx().layer_id_at(p)).is_some_and(|l| l.order == egui::Order::Foreground);
        if out.is_none() && (esc || press && at.is_some_and(|p| !r.response.rect.contains(p)) && !over) {
            return Some(None);
        }
        out.map(Some)
    }
    fn categories(&mut self, ui: &mut Ui, doc: &Doc, owner: &Owner, out: &mut Option<Picked>) {
        for (id, label) in CATEGORIES {
            let list: Vec<Entry> = entries(doc, owner, None).into_iter().filter(|e| node_defs()[e.kind].category == *id).collect();
            if list.is_empty() {
                continue;
            }
            let on = self.category == Some(id);
            let r = ui.add_sized([ui.available_width(), 21.0], egui::Button::selectable(on, *label).right_text("›"));
            if r.hovered() || r.clicked() {
                self.category = Some(id);
            }
            if on {
                let at = r.rect.right_top() + vec2(8.0, -6.0);
                egui::Area::new(Id::unique("add node column")).order(egui::Order::Foreground).fixed_pos(at).constrain_to(ui.ctx().content_rect()).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for e in &list {
                            if ui.add_sized([190.0, 21.0], egui::Button::selectable(false, &e.label).right_text("")).clicked() {
                                *out = e.pick(None);
                            }
                        }
                    });
                });
            }
        }
    }
    fn found(&mut self, ui: &mut Ui, doc: &Doc, owner: &Owner, out: &mut Option<Picked>) {
        let q = self.query.to_lowercase();
        let mut list: Vec<(i32, Entry)> = entries(doc, owner, self.from.as_ref()).into_iter().filter_map(|e| Some((rank(&q, &e.label)?, e))).collect();
        list.sort_by_key(|e| -e.0);
        let (up, down, enter) = (pressed(ui, NONE, Key::ArrowUp), pressed(ui, NONE, Key::ArrowDown), ui.input(|i| i.key_pressed(Key::Enter)));
        self.row = (self.row + down as usize).saturating_sub(up as usize).min(list.len().saturating_sub(1));
        if list.is_empty() {
            ui.label(egui::RichText::new("Nothing found").color(theme::TEXT_DIM));
        }
        egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
            for (i, (_, e)) in list.iter().enumerate() {
                let side = e.socket.as_deref().map(|s| s.split("_00").next().unwrap_or(s)).unwrap_or("");
                let r = ui.add_sized([ui.available_width(), 21.0], egui::Button::selectable(i == self.row, &e.label).right_text(egui::RichText::new(side).color(theme::TEXT_DIM)));
                if i == self.row && (up || down) {
                    r.scroll_to_me(None);
                }
                if r.clicked() || enter && i == self.row {
                    *out = e.pick(self.from.clone());
                }
            }
        });
    }
}
impl Entry {
    fn pick(&self, from: Option<Loose>) -> Option<Picked> {
        let mut node = Node::new(self.kind).ok()?;
        if let Some(g) = &self.group {
            node.set_prop("node_tree", &json!(g)).ok()?;
        }
        Some(Picked { node, socket: self.socket.clone(), from })
    }
}
/// Everything that makes sense in this tree and, with a loose link, can take it.
fn entries(doc: &Doc, owner: &Owner, from: Option<&Loose>) -> Vec<Entry> {
    let mut v = vec![];
    for d in node_defs().values() {
        let fine = match d.kind.as_str() {
            "ShaderNodeOutputWorld" | "ShaderNodeBackground" => matches!(owner, Owner::World(_)),
            "ShaderNodeOutputMaterial" => matches!(owner, Owner::Material(_)),
            "NodeGroupInput" | "NodeGroupOutput" => matches!(owner, Owner::Group(_)),
            "ShaderNodeGroup" => false,
            k if d.category == "shader" && matches!(owner, Owner::World(_)) => matches!(k, "ShaderNodeEmission" | "ShaderNodeMixShader" | "ShaderNodeAddShader") || k.contains("Volume"),
            _ => true,
        };
        if !fine {
            continue;
        }
        let socket = match from {
            None => None,
            Some(f) => {
                let list = if f.out { &d.inputs } else { &d.outputs };
                let best = list.iter().enumerate().map(|(i, s)| (if f.out { fits(f.kind, s.kind) } else { fits(s.kind, f.kind) }, -(i as i32), s)).max_by_key(|k| (k.0, k.1));
                match best {
                    Some((q, _, s)) if q > 0 => Some(s.name.clone()),
                    _ => continue,
                }
            }
        };
        v.push(Entry { label: d.label.clone(), kind: &d.kind, group: None, socket });
    }
    let group = &node_defs()["ShaderNodeGroup"].kind;
    for (name, g) in &doc.node_groups {
        // a group cannot hold itself
        if matches!(owner, Owner::Group(o) if holds(doc, name, o, 0)) {
            continue;
        }
        let socket = match from {
            None => None,
            Some(f) => match if f.out { &g.inputs } else { &g.outputs }.iter().find(|s| if f.out { fits(f.kind, s.kind) } else { fits(s.kind, f.kind) } > 0) {
                Some(s) => Some(s.name.clone()),
                None => continue,
            },
        };
        v.push(Entry { label: name.clone(), kind: group, group: Some(name.clone()), socket });
    }
    v
}
fn holds(doc: &Doc, group: &str, what: &str, depth: u32) -> bool {
    group == what || depth < 32 && doc.node_groups.get(group).is_some_and(|g| g.node_tree.nodes.values().any(|n| n.kind == "ShaderNodeGroup" && holds(doc, n.prop_str("node_tree"), what, depth + 1)))
}
/// Every letter in order, best when words start with them.
pub fn rank(q: &str, label: &str) -> Option<i32> {
    let l = label.to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    if l.starts_with(q) {
        return Some(1000 - l.len() as i32);
    }
    if let Some(i) = l.find(q) {
        return Some(if l.as_bytes()[i - 1] == b' ' { 700 } else { 500 } - l.len() as i32);
    }
    let mut score = 0;
    let mut it = l.chars().scan(' ', |p, c| Some((std::mem::replace(p, c), c)));
    for c in q.chars().filter(|c| *c != ' ') {
        let (before, _) = it.find(|(_, x)| *x == c)?;
        score += if matches!(before, ' ' | '/' | '(') { 10 } else { -2 };
    }
    Some(score - l.len() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn best(q: &str) -> String {
        let d = Doc::startup();
        let mut v: Vec<_> = entries(&d, &Owner::Material("Material".into()), None).into_iter().filter_map(|e| Some((rank(q, &e.label)?, e.label))).collect();
        v.sort_by_key(|e| -e.0);
        v[0].1.clone()
    }
    #[test]
    fn search_finds_what_people_type() {
        assert_eq!([best("noise"), best("mix"), best("ramp"), best("bump"), best("prin"), best("image")], ["Noise Texture", "Mix", "Color Ramp", "Bump", "Principled BSDF", "Image Texture"]);
        assert_eq!(best("mr"), "Map Range");
    }
    #[test]
    fn a_waiting_shader_only_gets_nodes_that_take_one() {
        let d = Doc::startup();
        let l = Loose { node: "Principled BSDF".into(), socket: "BSDF".into(), out: true, kind: SocketKind::Shader };
        let v: Vec<String> = entries(&d, &Owner::Material("Material".into()), Some(&l)).into_iter().map(|e| e.label).collect();
        assert_eq!(v, ["Material Output", "Mix Shader", "Add Shader", "Shader to RGB"]);
    }
}
