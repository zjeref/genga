//! Shader editor: the node tree of a material, the world, or a node group.

mod add;
pub mod fields;
pub mod tree;
mod view;

use crate::{app::MessageKind, canvas::*, icons::Icon, *};
use add::{AddMenu, Loose, Picked};
use egui::{Color32, Id, Key, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use fields::Keyed;
use genga_core::*;
use std::collections::{HashMap, HashSet};
use tree::*;
use view::{Look, *};

pub struct NodeEditor {
    canvas: Canvas,
    /// show the world instead of the object's material
    world: bool,
    slot: usize,
    pin: Option<String>,
    /// groups entered, outermost first
    path: Vec<String>,
    selected: IndexSet<String>,
    active: Option<String>,
    mode: Mode,
    add: Option<AddMenu>,
    todo: Option<Act>,
    toggled: HashSet<(String, &'static str)>,
    /// the tree that `canvas` was fitted to
    shown: Option<Owner>,
    ball: bool,
    side: bool,
    menu: Option<Pos2>,
    /// property the right-click menu is about
    field: Option<String>,
    /// node and property the file dialog was opened for; none = a new node
    ask: Option<(String, String)>,
    fit: Option<bool>,
}
impl Default for NodeEditor {
    fn default() -> Self {
        NodeEditor {
            canvas: Canvas::plane(pos2(0.0, 200.0), 1.0, 0.05, 4.0), world: false, slot: 0, pin: None, path: vec![], selected: IndexSet::new(), active: None, mode: Mode::Idle, add: None,
            todo: None, toggled: HashSet::new(), shown: None, ball: true, side: false, menu: None, field: None, ask: None, fit: None,
        }
    }
}
#[derive(Default)]
enum Mode {
    #[default]
    Idle,
    Box(BoxSelect),
    Grab { grab: Grab, label: String, base: Vec<(String, [f32; 2])>, fresh: bool },
    Link(Loose),
    Cut { from: Pos2, line: Vec<Pos2>, reroute: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Add, All, None, Invert, Box, LinkedTo, LinkedFrom, Move, Duplicate, DuplicateLinked, Delete, DeleteReconnect, Copy, Paste, Mute, Hide, Join, Unframe, Group, Ungroup, Tab, Arrange, Link, ViewAll, ViewSelected, Ball, Side, OpenImage,
}
const CMDS: &[Cmd<Act>] = &[
    Cmd(Act::ViewAll, "View", "Frame All", "Home", "frame_all"),
    Cmd(Act::ViewSelected, "View", "Frame Selected", "Period", "frame_selected"),
    Cmd(Act::Side, "View", "-Side Panel", "N", "sidebar"),
    Cmd(Act::Ball, "View", "Material Preview", "", "ball"),
    Cmd(Act::All, "Select", "All", "A", "select_all"),
    Cmd(Act::None, "Select", "None", "Alt+A", "select_none"),
    Cmd(Act::Invert, "Select", "Invert", "Ctrl+I", "select_invert"),
    Cmd(Act::Box, "Select", "Box Select", "B", "select_box"),
    Cmd(Act::LinkedFrom, "Select", "-Everything It Uses", "L", "linked_from"),
    Cmd(Act::LinkedTo, "Select", "Everything That Uses It", "Shift+L", "linked_to"),
    Cmd(Act::Add, "Add", "Search...", "Shift+A", "add_menu"),
    Cmd(Act::OpenImage, "Add", "Image Texture From File...", "", "open_image"),
    Cmd(Act::Move, "Node", "Move", "G", "move"),
    Cmd(Act::Duplicate, "Node", "Duplicate", "Shift+D", "duplicate"),
    Cmd(Act::DuplicateLinked, "Node", "Duplicate With Links", "Ctrl+Shift+D", "duplicate_linked"),
    Cmd(Act::Copy, "Node", "-Copy", "Ctrl+C", "copy"),
    Cmd(Act::Paste, "Node", "Paste", "Ctrl+V", "paste"),
    Cmd(Act::Delete, "Node", "-Delete", "X, Delete", "delete"),
    Cmd(Act::DeleteReconnect, "Node", "Delete and Reconnect", "Ctrl+X", "delete_reconnect"),
    Cmd(Act::Link, "Node", "-Link Selected", "F", "link"),
    Cmd(Act::Mute, "Node", "Mute", "M", "mute"),
    Cmd(Act::Hide, "Node", "Collapse", "H", "collapse"),
    Cmd(Act::Join, "Node", "-Frame Selected Nodes", "Ctrl+J", "frame"),
    Cmd(Act::Unframe, "Node", "Take Out of Frame", "Alt+P", "unframe"),
    Cmd(Act::Group, "Node", "-Make Group", "Ctrl+G", "group"),
    Cmd(Act::Ungroup, "Node", "Ungroup", "Ctrl+Alt+G", "ungroup"),
    Cmd(Act::Tab, "Node", "Enter or Leave Group", "Tab", "enter_group"),
    Cmd(Act::Arrange, "Node", "-Arrange", "", "arrange"),
];

impl NodeEditor {
    /// The material or world at the bottom, before groups.
    fn base(&self, d: &Doc) -> Option<Owner> {
        if self.world {
            return d.scene.world.clone().filter(|w| d.worlds.contains_key(w)).map(Owner::World);
        }
        if let Some(p) = self.pin.as_ref().filter(|p| d.materials.contains_key(*p)) {
            return Some(Owner::Material(p.clone()));
        }
        let (_, slots) = slots(d)?;
        slots.get(self.slot).or(slots.first())?.clone().filter(|m| d.materials.contains_key(m)).map(Owner::Material)
    }
    fn owner(&self, d: &Doc) -> Option<Owner> {
        match self.path.last() {
            Some(g) => Some(Owner::Group(g.clone())),
            None => self.base(d),
        }
    }
    fn change<R>(&self, app: &mut App, owner: &Owner, label: &str, f: impl FnOnce(&mut NodeTree) -> R) -> Option<R> {
        app.edit(label, |d| owner.tree_mut(d).map(f))
    }
    fn step<R>(&self, app: &mut App, owner: &Owner, label: &str, f: impl FnOnce(&mut NodeTree) -> R) -> Option<R> {
        app.finish_edit();
        let r = self.change(app, owner, label, f);
        app.finish_edit();
        r
    }
    fn select(&mut self, names: impl IntoIterator<Item = String>) {
        self.selected = names.into_iter().collect();
        self.active = self.selected.last().cloned();
    }
    fn bounds(&self, laid: &[Laid], selected: bool) -> Rect {
        laid.iter().filter(|l| !selected || self.selected.contains(&l.name)).fold(Rect::NOTHING, |b, l| b.union(l.rect))
    }
    /// Move the selection with the mouse; what is inside of frames comes along.
    fn grab(&mut self, t: &NodeTree, grab: Grab, label: &str, fresh: bool) {
        let mut base = vec![];
        for (k, n) in &t.nodes {
            let (mut at, mut i, mut on) = (Some(k), 0, false);
            while let Some(a) = at.filter(|_| i < 32) {
                on |= self.selected.contains(a);
                (at, i) = (t.nodes.get(a).and_then(|n| n.parent.as_ref()), i + 1);
            }
            if on {
                base.push((k.clone(), n.location));
            }
        }
        if !base.is_empty() {
            self.mode = Mode::Grab { grab, label: label.into(), base, fresh };
        }
    }
    fn act(&mut self, ui: &Ui, app: &mut App, owner: &Owner, act: Act, id: Id) {
        let Some(t) = owner.tree(&app.session.doc).cloned() else { return };
        let sel: IndexSet<String> = self.selected.iter().filter(|n| t.nodes.contains_key(*n)).cloned().collect();
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|p| self.canvas.rect.contains(*p)).unwrap_or(self.canvas.rect.center());
        let need = |app: &mut App| {
            if sel.is_empty() {
                app.say(MessageKind::Info, "No node is selected");
            }
            !sel.is_empty()
        };
        match act {
            Act::Add => self.add = Some(AddMenu::new(mouse - vec2(20.0, 14.0), None)),
            Act::All => self.select(t.nodes.keys().cloned()),
            Act::None => self.selected.clear(),
            Act::Invert => self.select(t.nodes.keys().filter(|k| !sel.contains(*k)).cloned()),
            Act::Box => self.mode = Mode::Box(BoxSelect::waiting()),
            Act::LinkedFrom | Act::LinkedTo => {
                let mut all = sel;
                let mut i = 0;
                while i < all.len() {
                    let more: Vec<String> = t.links.iter().filter_map(|l| if act == Act::LinkedFrom { (l.to_node == all[i]).then(|| l.from_node.clone()) } else { (l.from_node == all[i]).then(|| l.to_node.clone()) }).collect();
                    all.extend(more);
                    i += 1;
                }
                self.select(all);
            }
            Act::Move => {
                if need(app) {
                    let g = Grab::key(ui, id, GrabKind::Move, mouse, None);
                    self.grab(&t, g, "Move Nodes", false);
                }
            }
            Act::Duplicate | Act::DuplicateLinked => {
                if !need(app) {
                    return;
                }
                app.finish_edit();
                let map = self.change(app, owner, "Duplicate Nodes", |t| {
                    let c = copy(t, &sel);
                    let map = paste(t, &c, [0.0; 2]);
                    if act == Act::DuplicateLinked {
                        let into: Vec<Link> = t.links.iter().filter(|l| sel.contains(&l.to_node) && !sel.contains(&l.from_node)).map(|l| Link { to_node: map[&l.to_node].clone(), ..l.clone() }).collect();
                        t.links.extend(into);
                    }
                    map
                });
                self.select(map.unwrap_or_default().into_values());
                let t = owner.tree(&app.session.doc).cloned().unwrap_or_default();
                let g = Grab::key(ui, id, GrabKind::Move, mouse, None);
                self.grab(&t, g, "Duplicate Nodes", true);
            }
            Act::Copy => {
                if need(app) {
                    let c = json!({ "genga_nodes": copy(&t, &sel) });
                    ui.ctx().copy_text(genga_core::file::compact(&c));
                    app.say(MessageKind::Info, format!("Copied {} node(s)", sel.len()));
                }
            }
            // the text arrives with the paste event
            Act::Paste => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Act::Delete => {
                if need(app) {
                    app.run("node.remove", json!({ "owner": owner.id(), "nodes": sel }));
                }
            }
            Act::DeleteReconnect => {
                if need(app) {
                    let d = app.session.doc.clone();
                    self.step(app, owner, "Delete and Reconnect", |t| sel.iter().for_each(|n| bridge_out(&d, owner.group(&d), t, n)));
                }
            }
            Act::Mute | Act::Hide => {
                if need(app) {
                    let on = |n: &Node| if act == Act::Mute { n.mute } else { n.hide };
                    let new = !sel.iter().all(|k| on(&t.nodes[k]));
                    self.step(app, owner, if act == Act::Mute { "Mute Nodes" } else { "Collapse Nodes" }, |t| {
                        for k in &sel {
                            let n = &mut t.nodes[k];
                            if act == Act::Mute { n.mute = new } else if n.kind != "NodeFrame" { n.hide = new }
                        }
                    });
                }
            }
            Act::Join => {
                if need(app) {
                    let name = self.step(app, owner, "Frame Nodes", |t| {
                        // the new frame sits in the frame all of them share
                        let outer = sel.iter().map(|k| t.nodes[k].parent.clone()).reduce(|a, b| if a == b { a } else { None }).flatten();
                        let mut f = Node::new("NodeFrame").unwrap();
                        f.label = "Frame".into();
                        f.parent = outer.clone();
                        let name = t.add(f);
                        sel.iter().for_each(|k| t.nodes[k].parent = Some(name.clone()));
                        name
                    });
                    self.select(name);
                }
            }
            Act::Unframe => drop(self.step(app, owner, "Take Out of Frame", |t| {
                for k in &sel {
                    t.nodes[k].parent = t.nodes[k].parent.take().and_then(|p| t.nodes.get(&p).and_then(|f| f.parent.clone()));
                }
            })),
            Act::Group => {
                app.finish_edit();
                match app.edit("Make Group", |d| make_group(d, owner, &sel)) {
                    Ok(n) => self.select([n]),
                    Err(e) => {
                        app.cancel_edit();
                        app.say(MessageKind::Error, e.to_string());
                    }
                }
                app.finish_edit();
            }
            Act::Ungroup => {
                app.finish_edit();
                let new: Vec<String> = app.edit("Ungroup", |d| sel.iter().filter_map(|n| ungroup(d, owner, n)).flatten().collect());
                app.finish_edit();
                if !new.is_empty() {
                    self.select(new);
                }
            }
            Act::Tab => {
                let group = self.active.as_ref().and_then(|a| t.nodes.get(a)).filter(|n| n.kind == "ShaderNodeGroup").map(|n| n.prop_str("node_tree").to_string());
                match group.filter(|g| app.session.doc.node_groups.contains_key(g)) {
                    Some(g) => self.path.push(g),
                    None => drop(self.path.pop()),
                }
            }
            Act::Arrange => self.arrange(app, owner, if sel.len() > 1 { Some(&sel) } else { None }, true),
            Act::Link => {
                let mut order: Vec<&String> = sel.iter().filter(|n| t.nodes[*n].kind != "NodeFrame").collect();
                order.sort_by(|a, b| t.nodes[*a].location[0].total_cmp(&t.nodes[*b].location[0]));
                let d = app.session.doc.clone();
                let me = owner.group(&d);
                self.step(app, owner, "Link Nodes", |t| {
                    for w in order.windows(2) {
                        let (a, b) = (w[0], w[1]);
                        let outs = outputs(&d, me, t, a, &t.nodes[a]);
                        let mut best: Option<((bool, u8, std::cmp::Reverse<usize>), String, String)> = None;
                        for o in &outs {
                            if let Some(i) = partner(&d, me, t, b, o.kind, true) {
                                let ins = inputs(&d, me, t, b, &t.nodes[b]);
                                let at = ins.iter().position(|s| s.id == i).unwrap_or(0);
                                // free sockets first, then equal kinds, then the upper ones
                                let k = (t.input_link(b, &i).is_none(), fits(o.kind, ins[at].kind), std::cmp::Reverse(at));
                                if best.as_ref().is_none_or(|x| k > x.0) {
                                    best = Some((k, o.id.clone(), i));
                                }
                            }
                        }
                        if let Some((_, o, i)) = best {
                            let _ = t.link(a, &o, b, &i);
                        }
                    }
                });
            }
            Act::ViewAll => self.fit = Some(false),
            Act::ViewSelected => self.fit = Some(!sel.is_empty()),
            Act::Ball => self.ball = !self.ball,
            Act::Side => self.side = !self.side,
            Act::OpenImage => {
                self.ask = None;
                ask_file(ui, app, "image");
            }
        }
    }
    /// Columns from the output to the left; nodes sit as level as possible with what they feed.
    fn arrange(&self, app: &mut App, owner: &Owner, only: Option<&IndexSet<String>>, undo: bool) {
        let d = &app.session.doc;
        let Some(t) = owner.tree(d) else { return };
        let laid = lay_out(d, owner.group(d), t, &self.toggled);
        let size: HashMap<&str, Rect> = laid.iter().map(|l| (&*l.name, l.rect)).collect();
        let names: Vec<&String> = t.nodes.iter().filter(|(k, n)| n.kind != "NodeFrame" && only.is_none_or(|o| o.contains(*k))).map(|(k, _)| k).collect();
        let has: HashSet<&str> = names.iter().map(|n| &***n).collect();
        let links: Vec<&Link> = t.links.iter().filter(|l| has.contains(&*l.from_node) && has.contains(&*l.to_node)).collect();
        let mut depth: HashMap<&str, usize> = names.iter().map(|n| (&***n, 0)).collect();
        for _ in 0..names.len() {
            let mut changed = false;
            for l in &links {
                let want = depth[&*l.to_node] + 1;
                if depth[&*l.from_node] < want && want <= names.len() {
                    depth.insert(&l.from_node, want);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let columns = names.iter().map(|n| depth[&***n]).max().unwrap_or(0) + 1;
        let old = names.iter().fold(Rect::NOTHING, |b, n| b.union(size[&***n]));
        let mut at: HashMap<String, [f32; 2]> = HashMap::new();
        let mut right = 0.0;
        for c in 0..columns {
            let mut col: Vec<&String> = names.iter().copied().filter(|n| depth[&***n] == c).collect();
            // height of the sockets they feed
            let want = |n: &str| -> f32 {
                let ys: Vec<f32> = links.iter().filter(|l| l.from_node == n).filter_map(|l| {
                    let to = laid.iter().find(|k| k.name == l.to_node)?;
                    let i = to.ins.iter().position(|s| s.id == l.to_socket)?;
                    Some(at.get(&l.to_node)?[1] + to.in_at[i].y - to.rect.bottom())
                }).collect();
                if ys.is_empty() { 0.0 } else { ys.iter().sum::<f32>() / ys.len() as f32 }
            };
            col.sort_by(|a, b| want(b).total_cmp(&want(a)));
            let w = col.iter().map(|n| size[&***n].width()).fold(0.0, f32::max);
            let left = right - w;
            let mut y = f32::INFINITY;
            let mut put: Vec<(String, f32)> = vec![];
            for n in &col {
                // first output level with its target
                let top = (want(n) + HEAD + 16.0).min(y);
                put.push((n.to_string(), top));
                y = top - size[&***n].height() - 28.0;
            }
            for (n, top) in put {
                at.insert(n.clone(), [left + (w - size[&*n].width()) * 0.5, top]);
            }
            right = left - 60.0;
        }
        let new = at.iter().fold(Rect::NOTHING, |b, (n, p)| b.union(Rect::from_min_size(pos2(p[0], p[1] - size[&**n].height()), size[&**n].size())));
        let shift = if undo && old.is_finite() { [old.right() - new.right(), old.top() + (old.height() - new.height()) * 0.5 - new.top()] } else { [300.0, 300.0 - new.bottom()] };
        let put = |t: &mut NodeTree| {
            for (n, p) in &at {
                t.nodes[n].location = [(p[0] + shift[0]).round(), (p[1] + shift[1]).round()];
            }
        };
        if undo {
            self.step(app, owner, "Arrange Nodes", put);
        } else if let Some(t) = owner.tree_mut(&mut app.session.doc) {
            put(t);
        }
    }
    /// State of every animated property of the shown tree.
    fn keyed(&self, d: &Doc, owner: &Owner) -> HashMap<String, Keyed> {
        let (kind, name) = owner.data();
        let mut m = HashMap::new();
        let Ok(a) = d.animation(kind, name) else { return m };
        let frame = d.scene.frame_current;
        for c in a.action.iter().filter_map(|a| d.actions.get(a)).flat_map(|a| &a.fcurves) {
            let here = c.keyframes.iter().any(|k| (k.frame - frame).abs() < 0.5);
            let e = m.entry(c.data_path.trim_end_matches(".default_value").to_string()).or_insert(Keyed::Animated);
            if here {
                *e = Keyed::Here;
            }
        }
        for c in &a.drivers {
            m.insert(c.data_path.trim_end_matches(".default_value").to_string(), Keyed::Driven);
        }
        m
    }
    fn apply(&mut self, ui: &Ui, app: &mut App, owner: &Owner, what: Do) {
        let (label, live) = match &what {
            Do::Input(_, s, _, l) | Do::Output(_, s, _, l) => (format!("Change {s}"), *l),
            Do::Prop(_, s, _, l) => (format!("Change {}", words(&s.to_uppercase())), *l),
            _ => (String::new(), false),
        };
        let r = match what {
            Do::Input(n, s, v, _) => self.change(app, owner, &label, |t| drop(t.nodes[&n].inputs.insert(s, v))).map(Ok),
            Do::Output(n, s, v, _) => self.change(app, owner, &label, |t| drop(t.nodes[&n].outputs.insert(s, v))).map(Ok),
            Do::Prop(n, s, v, _) if s == "\0hide" => self.change(app, owner, "Collapse Nodes", |t| t.nodes[&n].hide = v == json!(true)).map(Ok),
            Do::Prop(n, s, v, _) => self.change(app, owner, &label, |t| t.nodes[&n].set_prop(&s, &v)),
            Do::Panel(n, p) => {
                let k = (n, p);
                if !self.toggled.remove(&k) {
                    self.toggled.insert(k);
                }
                return;
            }
            Do::OpenImage(n, p) => {
                self.ask = Some((n, p));
                ask_file(ui, app, "image");
                return;
            }
            Do::EnterGroup(n) => {
                self.select([n]);
                self.todo = Some(Act::Tab);
                return;
            }
        };
        if let Some(Err(e)) = r {
            app.say(MessageKind::Error, e.to_string());
        }
        if !live {
            app.finish_edit();
        }
    }
    fn place(&mut self, ui: &Ui, app: &mut App, owner: &Owner, p: Picked, id: Id) {
        let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(self.canvas.rect.center());
        let w = self.canvas.world(at);
        let mut node = p.node;
        node.location = [w.x - width(&node) * 0.5, w.y + 12.0];
        if p.from.as_ref().is_some_and(|f| f.out) {
            node.location[0] = w.x;
        }
        if let Some(g) = app.session.doc.node_groups.get(node.prop_str("node_tree")) {
            node.inputs.extend(g.inputs.iter().filter_map(|s| Some((s.name.clone(), s.default.clone()?))));
        }
        app.finish_edit();
        let name = self.change(app, owner, "Add Node", |t| {
            let name = t.add(node);
            if let (Some(f), Some(s)) = (&p.from, &p.socket) {
                let _ = if f.out { t.link(&f.node, &f.socket, &name, s) } else { t.link(&name, s, &f.node, &f.socket) };
            }
            name
        });
        let Some(name) = name else { return };
        self.select([name]);
        let t = owner.tree(&app.session.doc).cloned().unwrap_or_default();
        let g = Grab::key(ui, id, GrabKind::Move, at, None);
        self.grab(&t, g, "Add Node", true);
    }
    /// The link a dragged node would be put into.
    fn under(&self, t: &NodeTree, laid: &[Laid], ends: &HashMap<(&str, &str, bool), (Pos2, SocketKind)>) -> Option<usize> {
        let Mode::Grab { base, .. } = &self.mode else { return None };
        let [(name, _)] = &base[..] else { return None };
        if t.links.iter().any(|l| l.from_node == *name || l.to_node == *name) {
            return None;
        }
        let r = laid.iter().find(|l| l.name == *name)?.rect;
        let r = Rect::from_two_pos(self.canvas.at(r.left(), r.top()), self.canvas.at(r.right(), r.bottom()));
        t.links.iter().position(|l| {
            let (Some(a), Some(b)) = (ends.get(&(&*l.from_node, &*l.from_socket, true)), ends.get(&(&*l.to_node, &*l.to_socket, false))) else { return false };
            let w = wire(a.0, b.0);
            (1..16).any(|i| r.contains(on_wire(&w, i as f32 / 16.0)))
        })
    }
}

/// The active object and its material slots.
fn slots(d: &Doc) -> Option<(String, Vec<Option<String>>)> {
    let a = d.selection.active.as_ref()?;
    let o = d.objects.get(a)?;
    let own: &[Option<String>] = match &o.data {
        ObjectData::Mesh(m) => &d.meshes.get(m)?.materials,
        ObjectData::Curve(m) => &d.curves.get(m)?.materials,
        ObjectData::Font(m) => &d.texts.get(m)?.materials,
        _ => return None,
    };
    let n = own.len().max(o.materials.len());
    Some((a.clone(), (0..n).map(|i| o.material_slot(own, i).map(String::from)).collect()))
}

impl Editor for NodeEditor {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        for (on, l) in [(false, "Object"), (true, "World")] {
            if ui.selectable_label(self.world == on, l).clicked() && self.world != on {
                (self.world, self.path) = (on, vec![]);
            }
        }
        ui.separator();
        if let Some(c) = menus(ui, app, "nodes", CMDS) {
            self.todo = Some(c);
        }
        ui.separator();
        if self.world {
            match &app.session.doc.scene.world {
                Some(w) => drop(ui.label(w)),
                None => {
                    if ui.button("New World").clicked() {
                        app.run("world.set", json!({ "color": "#404040" }));
                    }
                }
            }
            return;
        }
        let d = app.session.doc.clone();
        let Some((object, slots)) = slots(&d) else {
            if let Some(p) = &self.pin {
                ui.label(p);
            }
            return;
        };
        if slots.len() > 1 {
            self.slot = self.slot.min(slots.len() - 1);
            let r = egui::ComboBox::from_id_salt("slot").width(54.0).selected_text(format!("Slot {}", self.slot + 1)).show_ui(ui, |ui| {
                for (i, s) in slots.iter().enumerate() {
                    if ui.selectable_label(i == self.slot, format!("{}  {}", i + 1, s.as_deref().unwrap_or("empty"))).clicked() {
                        (self.slot, self.path) = (i, vec![]);
                    }
                }
            });
            widgets::named(&r.response, "Material slot");
        }
        let now = self.pin.clone().or_else(|| slots.get(self.slot).cloned().flatten());
        let slot = self.slot;
        let assign = |app: &mut App, m: Value| app.run("material.assign", json!({ "objects": object, "material": m, "slot": slot }));
        let r = egui::ComboBox::from_id_salt("material").width(120.0).height(360.0).selected_text(now.as_deref().unwrap_or("No material")).show_ui(ui, |ui| {
            for m in d.materials.keys() {
                ui.horizontal(|ui| {
                    if let Some(t) = pictures::material(ui.ctx(), &d, m) {
                        ui.add(egui::Image::new(&t).fit_to_exact_size(vec2(26.0, 26.0)).corner_radius(4));
                    }
                    if ui.selectable_label(now.as_ref() == Some(m), m).clicked() {
                        (self.pin, self.path) = (None, vec![]);
                        assign(app, json!(m));
                        ui.close();
                    }
                });
            }
        });
        widgets::named(&r.response, "Material");
        // both steps belong together
        let make = |app: &mut App, label: &str, name: String, make: (&str, Value)| {
            app.finish_edit();
            let steps = [(make.0.to_string(), make.1), ("material.assign".to_string(), json!({ "objects": object, "material": name, "slot": slot }))];
            if let Err(e) = app.session.batch(label, &steps) {
                app.say(MessageKind::Error, e.to_string());
            }
        };
        if ui.button("New").on_hover_text("A new plain material in this slot").clicked() {
            let name = unique_name("Material", |n| d.materials.contains_key(n));
            self.pin = None;
            make(app, "New Material", name.clone(), ("material.add", json!({ "name": name })));
        }
        if let Some(m) = &now {
            if widgets::icon_button(ui, Icon::Copy, "Make a copy of this material").clicked() {
                let name = unique_name(m, |n| d.materials.contains_key(n));
                app.finish_edit();
                app.edit("Duplicate Material", |d| {
                    let copy = d.materials[m].clone();
                    d.materials.insert(name.clone(), copy);
                });
                assign(app, json!(name));
            }
            if widgets::icon_button(ui, Icon::Close, "Take the material off this slot").clicked() {
                assign(app, Value::Null);
            }
        }
        let b = ui.button("Presets");
        egui::Popup::menu(&b).show(|ui| {
            if let Some(p) = preset_grid(ui) {
                let name = unique_name(&words(&p.to_uppercase()), |n| d.materials.contains_key(n));
                self.pin = None;
                self.path.clear();
                make(app, "Material Preset", name.clone(), ("material.add", json!({ "name": name, "preset": p })));
                ui.close();
            }
        });
        if widgets::icon_toggle(ui, Icon::Pin, "Keep showing this material when another object is selected", self.pin.is_some()).clicked() {
            self.pin = if self.pin.is_none() { now } else { None };
        }
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let full = ui.max_rect();
        let id = ui.scope_id().with("nodes");
        // groups that were deleted meanwhile
        self.path.retain(|g| app.session.doc.node_groups.contains_key(g));
        let Some(owner) = self.owner(&app.session.doc) else {
            ui.painter().rect_filled(full, 0.0, theme::WELL);
            let hint = if self.world { "\"New World\" in the header makes one" } else if slots(&app.session.doc).is_some() { "\"New\" in the header makes one, \"Presets\" has ready ones" } else { "Select an object that can have a material" };
            empty(ui.painter(), full, if self.world { "This scene has no world" } else { "No material" }, hint);
            self.shown = None;
            return;
        };
        let side = if self.side { 220.0 } else { 0.0 };
        self.canvas.rect = full.with_max_x((full.right() - side).max(full.left() + 80.0));
        let new_tree = self.shown.as_ref() != Some(&owner);
        if new_tree {
            self.selected.clear();
            (self.active, self.mode, self.shown) = (None, Mode::Idle, Some(owner.clone()));
            // files and scripts may leave out the places of nodes: then they lie on each other
            let d = &app.session.doc;
            let t = owner.tree(d).unwrap();
            let r: Vec<Rect> = lay_out(d, owner.group(d), t, &self.toggled).iter().filter(|l| t.nodes[&l.name].kind != "NodeFrame").map(|l| l.rect.shrink(8.0)).collect();
            let covered = if r.len() < 400 { r.iter().enumerate().filter(|(i, a)| r.iter().enumerate().any(|(j, b)| *i != j && a.intersects(*b))).count() } else { 0 };
            if covered > 1 && covered * 2 > r.len() {
                self.arrange(app, &owner, None, false);
            }
            self.fit = Some(false);
        }
        self.canvas.navigate(ui);
        let c = self.canvas;
        let z = c.scale.x;
        ui.painter().rect_filled(c.rect, 0.0, theme::WELL);
        dots(ui, &c);

        let doc = app.session.doc.clone();
        let t = owner.tree(&doc).unwrap();
        let me = owner.group(&doc);
        self.selected.retain(|k| t.nodes.contains_key(k));
        self.active = self.active.take().filter(|k| t.nodes.contains_key(k));
        let laid = lay_out(&doc, me, t, &self.toggled);
        if let Some(sel) = self.fit.take() {
            self.canvas.fit(self.bounds(&laid, sel), 40.0);
            self.canvas.scale = self.canvas.scale.min(vec2(1.0, 1.0) * if sel { 1.5 } else { 1.0 });
            ui.ctx().request_repaint();
        }
        let clip = ui.clip_rect().intersect(c.rect);
        let old_clip = ui.clip_rect();
        ui.set_clip_rect(clip);
        let back = back(ui, &c, id);
        // where every socket is on the screen
        let mut ends: HashMap<(&str, &str, bool), (Pos2, SocketKind)> = HashMap::new();
        for l in &laid {
            for (s, p) in l.ins.iter().zip(&l.in_at) {
                ends.insert((&l.name, &s.id, false), (c.at(p.x, p.y), s.kind));
            }
            for (s, p) in l.outs.iter().zip(&l.out_at) {
                ends.insert((&l.name, &s.id, true), (c.at(p.x, p.y), s.kind));
            }
        }
        let bad = faults(&doc, me, t);
        let into = self.under(t, &laid, &ends);
        let mouse = ui.input(|i| i.pointer.latest_pos());
        let on = |l: &Laid| Rect::from_two_pos(c.at(l.rect.left(), l.rect.top()), c.at(l.rect.right(), l.rect.bottom()));

        // frames, links, nodes
        let keyed = self.keyed(&doc, &owner);
        let look = |k: &Self, name: &str| Look { doc: &doc, tree: t, canvas: &c, id, selected: k.selected.contains(name), active: k.active.as_deref() == Some(name) && k.selected.contains(name), keyed: &keyed, quiet: matches!(k.mode, Mode::Link(_)) };
        let mut clicked: Option<String> = None;
        let mut dragged: Option<String> = None;
        let mut entered: Option<String> = None;
        let mut out = vec![];
        let mut field = None;
        let mut order: Vec<&Laid> = laid.iter().collect();
        // selected nodes lie on top
        order.sort_by_key(|l| (t.nodes[&l.name].kind != "NodeFrame", self.selected.contains(&l.name)));
        let first = order.iter().position(|l| t.nodes[&l.name].kind != "NodeFrame").unwrap_or(order.len());
        let touch = |ui: &Ui, l: &Laid, clicked: &mut Option<String>, dragged: &mut Option<String>, entered: &mut Option<String>| {
            let r = ui.interact(on(l), id.with(("node", &l.name)), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, format!("{} node", l.name)));
            if r.clicked() {
                *clicked = Some(l.name.clone());
            }
            if r.double_clicked() {
                *entered = Some(l.name.clone());
            }
            if r.drag_started_by(PointerButton::Primary) {
                *dragged = Some(l.name.clone());
            }
        };
        for l in &order[..first] {
            if on(l).intersects(clip) {
                draw_frame(ui, &look(self, &l.name), l);
                touch(ui, l, &mut clicked, &mut dragged, &mut entered);
            }
        }
        let mut tip = None;
        for (i, l) in t.links.iter().enumerate() {
            let (Some(a), Some(b)) = (ends.get(&(&*l.from_node, &*l.from_socket, true)), ends.get(&(&*l.to_node, &*l.to_socket, false))) else { continue };
            let w = wire(a.0, b.0);
            let span = Rect::from_points(&w);
            if !span.expand(4.0).intersects(clip) {
                continue;
            }
            let wrong = bad.get(&i);
            let muted = t.nodes[&l.from_node].mute || t.nodes[&l.to_node].mute;
            let strong = self.selected.contains(&l.from_node) || self.selected.contains(&l.to_node) || into == Some(i);
            let (mut from, mut to) = (socket_color(a.1), socket_color(b.1));
            if wrong.is_some() {
                (from, to) = (theme::ERROR, theme::ERROR);
            } else if into == Some(i) {
                (from, to) = (Color32::WHITE, Color32::WHITE);
            } else if !strong {
                (from, to) = (from.gamma_multiply(0.8), to.gamma_multiply(0.8));
            }
            if muted {
                (from, to) = (from.gamma_multiply(0.5), to.gamma_multiply(0.5));
            }
            draw_wire(ui.painter(), w, z, from, to, strong);
            if let (Some(why), Some(m)) = (wrong, mouse) {
                if span.expand(6.0).contains(m) && (0..=24).any(|k| on_wire(&w, k as f32 / 24.0).distance(m) < 9.0) {
                    tip = Some(*why);
                }
            }
        }
        for l in &order[first..] {
            if !on(l).expand(8.0).intersects(clip) {
                continue;
            }
            touch(ui, l, &mut clicked, &mut dragged, &mut entered);
            let k = look(self, &l.name);
            field = draw_node(ui, &k, l, &mut out).or(field);
            for (s, p) in l.ins.iter().zip(&l.in_at).chain(l.outs.iter().zip(&l.out_at)) {
                // sockets of closed panels only show when something is plugged in
                let folded = s.panel.is_some_and(|p| l.rows.iter().any(|r| r.0 == Row::Panel(p, false)));
                if t.nodes[&l.name].kind != "NodeReroute" && (!folded || t.input_link(&l.name, &s.id).is_some()) {
                    draw_socket(ui, c.at(p.x, p.y), z, s.kind, false);
                    if z > 0.3 {
                        // for screen readers and scripts
                        let r = Rect::from_center_size(c.at(p.x, p.y), vec2(8.0, 8.0));
                        let out = l.outs.iter().any(|o| std::ptr::eq(o, s));
                        ui.interact(r, id.with(("socket", &l.name, &s.id, out)), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, format!("{} {} {}", s.id, if out { "from" } else { "into" }, l.name)));
                    }
                }
            }
            if let Some(p) = l.new_at {
                ui.painter().circle_stroke(c.at(p.x, p.y), 4.6 * z, Stroke::new(1.2 * z, theme::TEXT_DIM));
            }
        }

        // the socket under the mouse
        let reach = (9.0 * z).clamp(7.0, 16.0);
        let hot = mouse.filter(|m| clip.contains(*m) && on_top(ui, *m)).and_then(|m| {
            let want = if let Mode::Link(l) = &self.mode { Some(!l.out) } else { None };
            ends.iter().filter(|(k, _)| want.is_none_or(|w| w == k.2)).map(|(k, v)| (v.0.distance(m), k, v)).filter(|x| x.0 < reach).min_by(|a, b| a.0.total_cmp(&b.0))
        });
        let new_hot = mouse.and_then(|m| laid.iter().find(|l| l.new_at.is_some_and(|p| c.at(p.x, p.y).distance(m) < reach)));
        let idle = matches!(self.mode, Mode::Idle);
        if let Some((_, k, v)) = &hot {
            draw_socket(ui, v.0, z, v.1, true);
            if idle && self.add.is_none() {
                // on top of node and fields: a link starts here
                let r = ui.interact(Rect::from_center_size(v.0, vec2(reach, reach) * 2.0), id.with("socket"), Sense::drag());
                let kind = match v.1 { SocketKind::Shader => "Shader", SocketKind::Color => "Color", SocketKind::Vector => "Vector", SocketKind::Bool => "On/off", SocketKind::Int => "Whole number", SocketKind::Float => "Number" };
                if r.drag_started_by(PointerButton::Primary) {
                    dragged = None;
                    let mut end = Loose { node: k.0.into(), socket: k.1.into(), out: k.2, kind: v.1 };
                    if let (false, Some(l)) = (k.2, t.input_link(k.0, k.1).cloned()) {
                        // pull the plug: the other end stays
                        app.finish_edit();
                        self.change(app, &owner, "Link Nodes", |t| t.unlink(&end.node, &end.socket));
                        end = Loose { kind: ends.get(&(&*l.from_node, &*l.from_socket, true)).map_or(v.1, |e| e.1), node: l.from_node, socket: l.from_socket, out: true };
                    }
                    self.mode = Mode::Link(end);
                }
                r.on_hover_text(format!("{}  ({kind})", k.1.split("_00").next().unwrap_or(k.1)));
            }
        } else if let (Some(l), true) = (new_hot, idle) {
            let p = l.new_at.unwrap();
            let r = ui.interact(Rect::from_center_size(c.at(p.x, p.y), vec2(reach, reach) * 2.0), id.with("new socket"), Sense::drag());
            if r.drag_started_by(PointerButton::Primary) {
                dragged = None;
                self.mode = Mode::Link(Loose { node: l.name.clone(), socket: String::new(), out: t.nodes[&l.name].kind == "NodeGroupInput", kind: SocketKind::Color });
            }
            r.on_hover_text("Drag a link here for a new group socket");
        }
        if let Some(why) = tip.filter(|_| hot.is_none()) {
            egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id.with("why"), egui::PopupAnchor::Pointer).show(|ui| ui.label(why));
        }

        for o in out {
            self.apply(ui, app, &owner, o);
        }
        let mods = ui.input(|i| i.modifiers);
        if idle {
            if let Some(n) = &clicked {
                if mods.shift {
                    if !self.selected.shift_remove(n) {
                        self.selected.insert(n.clone());
                        self.active = Some(n.clone());
                    }
                } else {
                    self.select([n.clone()]);
                }
            }
            if let Some(n) = entered.filter(|n| t.nodes[n].kind == "ShaderNodeGroup") {
                self.select([n]);
                self.todo = Some(Act::Tab);
            }
            if let Some(n) = dragged {
                if !self.selected.contains(&n) {
                    if !mods.shift {
                        self.selected.clear();
                    }
                    self.selected.insert(n.clone());
                }
                self.active = Some(n);
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
                let g = Grab::drag(ui, id, start, None);
                self.grab(t, g, "Move Nodes", false);
            }
            if back.clicked() && !mods.shift {
                self.selected.clear();
            }
            if back.drag_started_by(PointerButton::Primary) {
                self.mode = Mode::Box(BoxSelect::from(ui.input(|i| i.pointer.press_origin()).unwrap_or_default()));
            }
            let right = ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary));
            if let (true, Some(m)) = (right, mouse.filter(|m| c.rect.contains(*m) && on_top(ui, *m))) {
                if mods.command || mods.shift {
                    self.mode = Mode::Cut { from: m, line: vec![m], reroute: mods.shift && !mods.command };
                } else {
                    if let Some(l) = order.iter().rev().find(|l| on(l).contains(m)).filter(|l| !self.selected.contains(&l.name)) {
                        self.select([l.name.clone()]);
                    }
                    self.menu = Some(m);
                    self.field = field;
                }
            }
        }
        self.running(ui, app, &owner, t, &laid, &ends, hot.map(|h| (h.1.0.to_string(), h.1.1.to_string())), into, id);
        ui.set_clip_rect(old_clip);

        // menus and keys
        if self.menu.is_some() {
            self.context(ui, app, &owner, id);
        }
        if let Some(mut m) = self.add.take() {
            match m.show(ui, &app.session.doc, &owner) {
                None => self.add = Some(m),
                Some(None) => {}
                Some(Some(p)) => self.place(ui, app, &owner, p, id),
            }
        }
        self.asked(ui, app, &owner);
        if matches!(self.mode, Mode::Idle) {
            if let Some(text) = pasted(ui, c.rect) {
                self.paste(ui, app, &owner, &text, id);
            }
        }
        if let Some(a) = self.todo.take() {
            self.act(ui, app, &owner, a, id);
        }
        self.corner(ui, app, &owner);
        if self.side {
            self.panel(ui, app, &owner, full.with_min_x(c.rect.right()));
        }
    }

    fn hints(&self, _app: &App) -> Vec<Hint> {
        match &self.mode {
            Mode::Grab { .. } => Grab::hints(),
            Mode::Link(_) => vec![("Release on a socket", "Connect".into()), ("Release on empty space", "Add a node".into())],
            Mode::Cut { reroute: false, .. } => vec![("Release", "Cut the links".into())],
            Mode::Cut { .. } => vec![("Release", "Add reroutes".into())],
            Mode::Box(_) => vec![("Drag", "Select".into()), ("Shift", "Add".into()), ("Ctrl", "Remove".into())],
            Mode::Idle => [("Shift+A", "Add"), ("G", "Move"), ("Ctrl+Right drag", "Cut links"), ("M", "Mute"), ("Ctrl+G", "Group"), ("Middle mouse", "Pan"), ("Wheel", "Zoom")].map(|(a, b)| (a, b.to_string())).into(),
        }
    }
    fn commands(&self) -> &'static [keymap::Command] {
        static ALL: std::sync::OnceLock<Vec<keymap::Command>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| register(keymap::Ctx::Nodes, "nodes", CMDS))
    }
    fn command(&mut self, id: &str, _app: &mut App) -> bool {
        self.todo = command(CMDS, id);
        self.todo.is_some()
    }
    fn modal(&self) -> bool {
        !matches!(self.mode, Mode::Idle) || self.add.is_some()
    }
    fn save(&self) -> Value {
        json!({ "world": self.world, "pin": self.pin, "ball": self.ball, "side": self.side })
    }
    fn load(&mut self, v: &Value) {
        self.world = v["world"].as_bool().unwrap_or(false);
        self.pin = v["pin"].as_str().map(String::from);
        self.ball = v["ball"].as_bool().unwrap_or(true);
        self.side = v["side"].as_bool().unwrap_or(false);
    }
}

type Ends<'a> = HashMap<(&'a str, &'a str, bool), (Pos2, SocketKind)>;
impl NodeEditor {
    /// Drags that are under way.
    #[allow(clippy::too_many_arguments)]
    fn running(&mut self, ui: &mut Ui, app: &mut App, owner: &Owner, t: &NodeTree, laid: &[Laid], ends: &Ends, hot: Option<(String, String)>, into: Option<usize>, id: Id) {
        let c = self.canvas;
        let mouse = ui.input(|i| i.pointer.latest_pos()).unwrap_or_default();
        let on = |l: &Laid| Rect::from_two_pos(c.at(l.rect.left(), l.rect.top()), c.at(l.rect.right(), l.rect.bottom()));
        match std::mem::take(&mut self.mode) {
            Mode::Idle => {}
            Mode::Box(mut b) => match b.update(ui, c.rect) {
                Boxing::Going => self.mode = Mode::Box(b),
                Boxing::Cancelled => {}
                Boxing::Done(r, how) => {
                    // frames only when they are inside completely
                    let hit: Vec<String> = laid.iter().filter(|l| if t.nodes[&l.name].kind == "NodeFrame" { r.contains_rect(on(l)) } else { r.intersects(on(l)) }).map(|l| l.name.clone()).collect();
                    match how {
                        Pick::Set => self.select(hit),
                        Pick::Add => self.selected.extend(hit),
                        Pick::Remove => self.selected.retain(|n| !hit.contains(n)),
                    }
                }
            },
            Mode::Grab { mut grab, label, base, fresh } => {
                let a = grab.update(ui, &c, id);
                note(ui.painter(), c.rect, &grab.label(&a));
                if a.phase == Phase::Cancelled {
                    app.cancel_edit();
                    return;
                }
                if a.by != egui::Vec2::ZERO || app.editing() {
                    let snap = |v: f32| if a.snap { (v / 20.0).round() * 20.0 } else { v };
                    self.change(app, owner, &label, |t| {
                        for (n, p) in &base {
                            if let Some(n) = t.nodes.get_mut(n) {
                                n.location = [snap(p[0] + a.by.x), snap(p[1] + a.by.y)];
                            }
                        }
                    });
                }
                if a.phase == Phase::Done {
                    if let (Some(i), [(n, _)]) = (into, &base[..]) {
                        let link = t.links[i].clone();
                        let d = app.session.doc.clone();
                        self.change(app, owner, &label, |t| insert_into(&d, owner.group(&d), t, n, &link));
                    }
                    app.finish_edit();
                } else {
                    self.mode = Mode::Grab { grab, label, base, fresh };
                }
            }
            Mode::Link(l) => {
                let from = match ends.get(&(&*l.node, &*l.socket, l.out)) {
                    Some(p) => p.0,
                    None => laid.iter().find(|k| k.name == l.node).and_then(|k| k.new_at).map_or(mouse, |p| c.at(p.x, p.y)),
                };
                let to = hot.as_ref().and_then(|h| ends.get(&(&*h.0, &*h.1, !l.out))).map_or(mouse, |e| e.0);
                let (a, b) = if l.out { (from, to) } else { (to, from) };
                let color = socket_color(l.kind);
                draw_wire(ui.painter(), wire(a, b), c.scale.x.max(0.4), color, color, true);
                ui.ctx().request_repaint();
                if ui.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_pressed()) {
                    app.cancel_edit();
                    return;
                }
                if ui.input(|i| i.pointer.primary_down()) {
                    self.mode = Mode::Link(l);
                    return;
                }
                let new_end = laid.iter().find(|k| k.name != l.node && k.new_at.is_some_and(|p| c.at(p.x, p.y).distance(mouse) < 14.0) && (t.nodes[&k.name].kind == "NodeGroupOutput") == l.out);
                let node = laid.iter().rev().find(|k| on(k).contains(mouse) && k.name != l.node && t.nodes[&k.name].kind != "NodeFrame");
                let d = app.session.doc.clone();
                if let Some((n, s)) = hot {
                    self.connect(app, owner, &l, &n, &s);
                } else if let Some(k) = new_end {
                    self.connect(app, owner, &l, &k.name, "");
                } else if let Some(k) = node {
                    if let Some(s) = partner(&d, owner.group(&d), t, &k.name, l.kind, l.out) {
                        self.connect(app, owner, &l, &k.name, &s);
                    }
                } else if c.rect.contains(mouse) && from.distance(mouse) > 12.0 && !l.socket.is_empty() {
                    self.add = Some(AddMenu::new(mouse, Some(l)));
                }
                // plugged in again where it was
                let was = if app.editing() { owner.tree(app.before_edit()).map(|t| t.links.clone()) } else { None };
                if was.is_some_and(|w| owner.tree(&app.session.doc).is_some_and(|t| t.links.len() == w.len() && w.iter().all(|l| t.links.contains(l)))) {
                    app.cancel_edit();
                }
                app.finish_edit();
            }
            Mode::Cut { from, mut line, reroute } => {
                if line.last().is_none_or(|p| p.distance(mouse) > 3.0) {
                    line.push(mouse);
                }
                ui.painter().line(line.clone(), Stroke::new(1.5, if reroute { Color32::WHITE } else { theme::ERROR }));
                if ui.input(|i| i.pointer.secondary_down()) {
                    ui.ctx().request_repaint();
                    self.mode = Mode::Cut { from, line, reroute };
                    return;
                }
                if line.len() < 2 && !reroute {
                    self.menu = Some(from);
                    return;
                }
                let mut hits: Vec<(Link, Pos2)> = vec![];
                for l in &t.links {
                    let (Some(a), Some(b)) = (ends.get(&(&*l.from_node, &*l.from_socket, true)), ends.get(&(&*l.to_node, &*l.to_socket, false))) else { continue };
                    let w = wire(a.0, b.0);
                    let pts: Vec<Pos2> = (0..=32).map(|i| on_wire(&w, i as f32 / 32.0)).collect();
                    let hit = pts.windows(2).find_map(|p| line.windows(2).find_map(|q| cross(p[0], p[1], q[0], q[1])));
                    if let Some(x) = hit {
                        hits.push((l.clone(), x));
                    }
                }
                if hits.is_empty() {
                    return;
                }
                self.step(app, owner, if reroute { "Add Reroute" } else { "Cut Links" }, |t| {
                    if !reroute {
                        t.links.retain(|l| !hits.iter().any(|h| h.0 == *l));
                        return;
                    }
                    // one reroute per source
                    let mut made: HashMap<(String, String), String> = HashMap::new();
                    for (l, p) in &hits {
                        let w = c.world(*p);
                        let r = made.entry((l.from_node.clone(), l.from_socket.clone())).or_insert_with(|| {
                            let r = t.add(Node::new("NodeReroute").unwrap().at(w.x, w.y));
                            let _ = t.link(&l.from_node, &l.from_socket, &r, "Input");
                            r
                        }).clone();
                        let _ = t.link(&r, "Output", &l.to_node, &l.to_socket);
                    }
                });
            }
        }
    }
    /// Finish a dragged link at a socket; "" = the empty one of a group's end, which gets a new socket.
    fn connect(&mut self, app: &mut App, owner: &Owner, l: &Loose, node: &str, socket: &str) {
        let (mut a, mut b) = ((l.node.clone(), l.socket.clone()), (node.to_string(), socket.to_string()));
        if !l.out {
            std::mem::swap(&mut a, &mut b);
        }
        app.edit("Link Nodes", |d| {
            for out in [true, false] {
                let (end, other) = if out { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
                if !end.1.is_empty() {
                    continue;
                }
                // the socket gets name, kind and value of what it is linked to
                let Owner::Group(g) = owner else { return };
                let snapshot = d.clone();
                let me = snapshot.node_groups.get(g);
                let Some(t) = owner.tree(&snapshot) else { return };
                let Some(n) = t.nodes.get(&other.0) else { return };
                let sock = if out { inputs(&snapshot, me.map(|g| &**g), t, &other.0, n) } else { outputs(&snapshot, me.map(|g| &**g), t, &other.0, n) }.into_iter().find(|s| s.id == other.1);
                let Some(sock) = sock else { return };
                let Ok(g) = d.node_group_mut(g) else { return };
                let list = if out { &mut g.inputs } else { &mut g.outputs };
                let name = unique_name(&sock.label, |k| list.iter().any(|s| s.name == k));
                list.push(GroupSocket { name: name.clone(), kind: sock.kind, default: n.inputs.get(&other.1).cloned().or(sock.default) });
                if out { a.1 = name } else { b.1 = name }
            }
            if let Some(t) = owner.tree_mut(d) {
                let _ = t.link(&a.0, &a.1, &b.0, &b.1);
            }
        });
    }
    fn paste(&mut self, ui: &Ui, app: &mut App, owner: &Owner, text: &str, id: Id) {
        let from = serde_json::from_str::<Value>(text).ok().and_then(|v| serde_json::from_value::<NodeTree>(v.get("genga_nodes")?.clone()).ok());
        let Some(mut from) = from.filter(|t| !t.nodes.is_empty()) else {
            app.say(MessageKind::Info, "The clipboard holds no nodes");
            return;
        };
        from.nodes.retain(|_, n| node_def(&n.kind).is_ok());
        let at = self.canvas.world(ui.input(|i| i.pointer.latest_pos()).unwrap_or(self.canvas.rect.center()));
        let n = from.nodes.len() as f32;
        let mid = from.nodes.values().fold([0.0, 0.0], |m, k| [m[0] + (k.location[0] + 70.0) / n, m[1] + (k.location[1] - 40.0) / n]);
        app.finish_edit();
        let map = self.change(app, owner, "Paste Nodes", |t| paste(t, &from, [at.x - mid[0], at.y - mid[1]]));
        self.select(map.unwrap_or_default().into_values());
        let t = owner.tree(&app.session.doc).cloned().unwrap_or_default();
        let g = Grab::key(ui, id, GrabKind::Move, self.canvas.at(at.x, at.y), None);
        self.grab(&t, g, "Paste Nodes", true);
    }
    fn context(&mut self, ui: &mut Ui, app: &mut App, owner: &Owner, id: Id) {
        let at = self.menu.unwrap();
        let mut open = true;
        let field = self.field.clone();
        popup(ui, id, at, &mut open, |ui| {
            if let (Some(f), false) = (&field, matches!(owner, Owner::Group(_))) {
                let (kind, name) = owner.data();
                let name = name.to_string();
                let frame = app.session.doc.scene.frame_current;
                if item(ui, "Insert Keyframe", "") {
                    app.finish_edit();
                    let r = app.edit("Insert Keyframe", |d| d.key_current(kind, &name, f, frame, Interpolation::Bezier));
                    app.finish_edit();
                    if let Err(e) = r {
                        app.say(MessageKind::Error, e.to_string());
                    }
                }
                if item(ui, "Delete Keyframe", "") {
                    app.finish_edit();
                    app.edit("Delete Keyframe", |d| {
                        if let Some(a) = d.animation(kind, &name).ok().and_then(|a| a.action.clone()).and_then(|a| d.action_mut(&a).ok()) {
                            for c in a.fcurves.iter_mut().filter(|c| c.data_path == *f) {
                                c.keyframes.retain(|k| (k.frame - frame).abs() > 0.5);
                                c.update_handles();
                            }
                            a.fcurves.retain(|c| !c.keyframes.is_empty());
                        }
                    });
                    app.finish_edit();
                }
                if item(ui, "Reset to Default", "") {
                    self.reset(app, owner, f);
                }
                if item(ui, "Copy Data Path", "") {
                    ui.ctx().copy_text(f.clone());
                }
                ui.separator();
            }
            if let Some(a) = context(ui, app, "nodes", CMDS, if self.selected.is_empty() { &["Add", "Select"] } else { &["Node"] }) {
                self.todo = Some(a);
            }
        });
        if !open {
            self.menu = None;
        }
    }
    fn reset(&mut self, app: &mut App, owner: &Owner, path: &str) {
        let Ok(s) = props::parse_path(path) else { return };
        let [_, _, props::Seg::Key(node), props::Seg::Name(what), rest @ ..] = &s[..] else { return };
        let Some(props::Seg::Key(name) | props::Seg::Name(name)) = rest.first() else { return };
        self.step(app, owner, "Reset to Default", |t| {
            let Some(n) = t.nodes.get_mut(node) else { return };
            let Ok(def) = Node::new(&n.kind) else { return };
            match what.as_str() {
                "inputs" => drop(def.inputs.get(name).map(|v| n.inputs.insert(name.clone(), v.clone()))),
                "outputs" => drop(def.outputs.get(name).map(|v| n.outputs.insert(name.clone(), v.clone()))),
                _ => drop(def.props.get(name).map(|v| n.props.insert(name.clone(), v.clone()))),
            }
        });
    }
    /// The file dialog gave a picture.
    fn asked(&mut self, ui: &Ui, app: &mut App, owner: &Owner) {
        let Some(path) = asked(ui, "image") else { return };
        let Some(name) = app.run("image.add", json!({ "path": path })).and_then(|r| r["name"].as_str().map(String::from)) else { return };
        match self.ask.take() {
            Some((n, p)) => drop(app.run("node.set", json!({ "owner": owner.id(), "node": n, "props": { p: name } }))),
            None => {
                let c = self.canvas.center;
                let r = app.run("node.add", json!({ "owner": owner.id(), "type": if self.world { "ShaderNodeTexEnvironment" } else { "ShaderNodeTexImage" }, "props": { "image": name }, "location": [c.x - 120.0, c.y + 80.0] }));
                self.select(r.and_then(|r| r["name"].as_str().map(String::from)));
            }
        }
    }
    /// Path of names at the top left, the live ball at the top right.
    fn corner(&mut self, ui: &mut Ui, app: &App, owner: &Owner) {
        let c = self.canvas.rect;
        let d = &app.session.doc;
        let mut parts: Vec<String> = vec![];
        if let Some((o, _)) = slots(d).filter(|_| !self.world && self.pin.is_none()) {
            parts.push(o);
        }
        parts.extend(self.base(d).map(|b| b.data().1.to_string()));
        let base = parts.len();
        parts.extend(self.path.iter().cloned());
        let mut x = c.left() + 10.0;
        if matches!(self.mode, Mode::Idle | Mode::Box(_)) {
            for (i, p) in parts.iter().enumerate() {
                if i > 0 {
                    ui.painter().text(pos2(x, c.top() + 17.0), egui::Align2::LEFT_CENTER, "›", font(13.0), theme::TEXT_DIM);
                    x += 12.0;
                }
                let g = ui.painter().layout_no_wrap(p.clone(), font(12.0), if i + 1 == parts.len() { theme::TEXT } else { theme::TEXT_DIM });
                let r = Rect::from_min_size(pos2(x, c.top() + 17.0 - g.size().y * 0.5), g.size());
                let resp = ui.interact(r.expand(3.0), ui.scope_id().with(("crumb", i)), Sense::click());
                if resp.hovered() && i + 1 < parts.len() {
                    ui.painter().rect_filled(r.expand(3.0), 3.0, theme::WIDGET);
                }
                if resp.clicked() && i + 1 >= base {
                    self.path.truncate(i + 1 - base);
                }
                ui.painter().galley(r.min, g, theme::TEXT);
                x = r.right() + 6.0;
            }
        }
        if !self.ball || c.width() < 360.0 || c.height() < 220.0 {
            return;
        }
        let t = match owner {
            Owner::World(w) => pictures::world(ui.ctx(), d, w),
            _ => match self.base(d) {
                Some(Owner::Material(m)) => pictures::material(ui.ctx(), d, &m),
                Some(Owner::World(w)) => pictures::world(ui.ctx(), d, &w),
                _ => None,
            },
        };
        let r = Rect::from_min_size(pos2(c.right() - 126.0, c.top() + 10.0), vec2(116.0, 116.0));
        ui.painter().rect(r.expand(3.0), 8.0, Color32::from_gray(0x22), Stroke::new(1.0, Color32::from_gray(0x12)), egui::StrokeKind::Outside);
        match t {
            Some(t) => egui::Image::new(&t).corner_radius(6).paint_at(ui, r),
            None => {
                let why = pictures::trouble(ui.ctx());
                text_in(ui.painter(), r, egui::Align2::CENTER_CENTER, if why.is_some() { "no preview" } else { "rendering" }, 11.0, theme::TEXT_DIM);
                if let Some(w) = why {
                    ui.interact(r, ui.scope_id().with("ball"), Sense::hover()).on_hover_text(w);
                }
            }
        }
    }
    /// Exact values of the active node; in a group also its sockets.
    fn panel(&mut self, ui: &mut Ui, app: &mut App, owner: &Owner, r: Rect) {
        ui.painter().rect_filled(r, 0.0, theme::PANEL);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("side").max_rect(r.shrink(8.0)));
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            let t = owner.tree(&app.session.doc).cloned().unwrap_or_default();
            if let Some((name, n)) = self.active.clone().and_then(|a| Some((a.clone(), t.nodes.get(&a)?.clone()))) {
                widgets::section(ui, "Node", true, |ui| {
                    let id = ui.scope_id();
                    let row = |ui: &mut Ui, label: &str, now: &str| {
                        ui.label(label);
                        let r = ui.allocate_space(vec2(ui.available_width(), 20.0)).1;
                        fields::text_field(ui, id.with(label), r, 1.0, label, now)
                    };
                    if let Some(new) = row(ui, "Name", &name) {
                        if let Some(r) = app.run("node.set", json!({ "owner": owner.id(), "node": name, "name": new })) {
                            self.select(r["name"].as_str().map(String::from));
                        }
                    }
                    if let Some(new) = row(ui, "Label", &n.label) {
                        app.run("node.set", json!({ "owner": owner.id(), "node": name, "label": new }));
                    }
                    let mut p = n.location;
                    ui.horizontal(|ui| {
                        ui.label("Place");
                        let a = ui.add(egui::DragValue::new(&mut p[0]).prefix("X ").max_decimals(0));
                        let b = ui.add(egui::DragValue::new(&mut p[1]).prefix("Y ").max_decimals(0));
                        if a.changed() || b.changed() {
                            self.change(app, owner, "Move Nodes", |t| t.nodes[&name].location = p);
                        }
                    });
                    ui.label(egui::RichText::new(&n.def().label).color(theme::TEXT_DIM));
                });
            }
            if let Owner::Group(g) = owner {
                self.sockets(ui, app, g);
            }
        });
    }
    fn sockets(&mut self, ui: &mut Ui, app: &mut App, group: &str) {
        let Some(g) = app.session.doc.node_groups.get(group).cloned() else { return };
        for (title, out) in [("Group Inputs", false), ("Group Outputs", true)] {
            widgets::section(ui, title, true, |ui| {
                let list = if out { &g.outputs } else { &g.inputs };
                let mut new = list.clone();
                let mut renamed = None;
                for (i, s) in list.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let id = ui.scope_id().with((out, i));
                        let r = ui.allocate_space(vec2(84.0, 20.0)).1;
                        if let Some(n) = fields::text_field(ui, id, r, 1.0, "Name", &s.name) {
                            let n = unique_name(&n, |k| list.iter().any(|s| s.name == k));
                            renamed = Some((s.name.clone(), n.clone()));
                            new[i].name = n;
                        }
                        let kinds = [(SocketKind::Float, "Number"), (SocketKind::Color, "Color"), (SocketKind::Vector, "Vector"), (SocketKind::Shader, "Shader"), (SocketKind::Int, "Whole"), (SocketKind::Bool, "On/off")];
                        let r = egui::ComboBox::from_id_salt(id.with("kind")).width(56.0).selected_text(kinds.iter().find(|k| k.0 == s.kind).map_or("", |k| k.1)).show_ui(ui, |ui| {
                            for (k, l) in kinds {
                                if ui.selectable_label(k == s.kind, l).clicked() {
                                    new[i].kind = k;
                                    new[i].default = s.default.as_ref().and_then(|v| SocketValue::coerce(&json!(v), k).ok());
                                }
                            }
                        });
                        widgets::named(&r.response, "Kind of socket");
                        if i > 0 && ui.small_button("↑").clicked() {
                            new.swap(i, i - 1);
                        }
                        if ui.small_button("×").clicked() {
                            new.remove(i);
                        }
                    });
                }
                if ui.button("+ Add").clicked() {
                    new.push(GroupSocket { name: unique_name("Value", |k| list.iter().any(|s| s.name == k)), kind: SocketKind::Float, default: Some(SocketValue::Float(0.0)) });
                }
                if new != *list {
                    app.finish_edit();
                    app.edit("Group Sockets", |d| set_sockets(d, group, out, new, renamed));
                    app.finish_edit();
                }
            });
        }
    }
}
/// Change the sockets of a group; links inside and at every user follow a new name.
fn set_sockets(d: &mut Doc, group: &str, out: bool, new: Vec<GroupSocket>, renamed: Option<(String, String)>) {
    let Ok(g) = d.node_group_mut(group) else { return };
    let has = |list: &[GroupSocket], n: &str| list.iter().any(|s| s.name == n);
    let fix = |t: &mut NodeTree, is_end: &dyn Fn(&Node) -> bool, at_from: bool| {
        let ends: HashSet<String> = t.nodes.iter().filter(|(_, n)| is_end(n)).map(|(k, _)| k.clone()).collect();
        for l in &mut t.links {
            let (node, socket) = if at_from { (&l.from_node, &mut l.from_socket) } else { (&l.to_node, &mut l.to_socket) };
            if let (true, Some((a, b))) = (ends.contains(node), &renamed) {
                if socket == a {
                    *socket = b.clone();
                }
            }
        }
        t.links.retain(|l| {
            let (node, socket) = if at_from { (&l.from_node, &l.from_socket) } else { (&l.to_node, &l.to_socket) };
            !ends.contains(node) || has(&new, socket)
        });
    };
    let end = if out { "NodeGroupOutput" } else { "NodeGroupInput" };
    fix(&mut g.node_tree, &|n| n.kind == end, !out);
    let user = |n: &Node| n.kind == "ShaderNodeGroup" && n.prop_str("node_tree") == group;
    let owners: Vec<Owner> = d.materials.keys().map(|k| Owner::Material(k.clone())).chain(d.worlds.keys().map(|k| Owner::World(k.clone()))).chain(d.node_groups.keys().map(|k| Owner::Group(k.clone()))).collect();
    for o in owners {
        if !o.tree(d).is_some_and(|t| t.nodes.values().any(user)) {
            continue;
        }
        let Some(t) = o.tree_mut(d) else { continue };
        fix(t, &user, out);
        if let (Some((a, b)), false) = (&renamed, out) {
            for n in t.nodes.values_mut().filter(|n| user(n)) {
                if let Some(v) = n.inputs.shift_remove(a) {
                    n.inputs.insert(b.clone(), v);
                }
            }
        }
    }
    let g = d.node_group_mut(group).unwrap();
    *if out { &mut g.outputs } else { &mut g.inputs } = new;
}

/// All presets with their pictures; returns the one that was clicked.
pub fn preset_grid(ui: &mut Ui) -> Option<String> {
    let id = ui.scope_id().with("preset search");
    let mut q = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.set_width(372.0);
    ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search presets").desired_width(f32::INFINITY));
    ui.data_mut(|d| d.insert_temp(id, q.clone()));
    let mut s = genga_ops::Session::with(Doc::default());
    let all = s.call("material.presets", json!({ "search": q })).map(|r| r.result).unwrap_or_default();
    let mut out = None;
    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.horizontal_wrapped(|ui| {
            for (name, about) in all.as_object().into_iter().flatten() {
                let (r, resp) = ui.allocate_exact_size(vec2(84.0, 100.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if !ui.is_rect_visible(r) {
                    continue;
                }
                ui.painter().rect_filled(r, 5.0, if resp.hovered() { theme::WIDGET_HOVER } else { theme::PANEL_HEAD });
                let pic = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(76.0, 76.0));
                match pictures::preset(ui.ctx(), name) {
                    Some(t) => egui::Image::new(&t).corner_radius(4).paint_at(ui, pic),
                    None => drop(ui.painter().rect_filled(pic, 4.0, theme::WELL)),
                }
                text_in(ui.painter(), r.with_min_y(pic.bottom() + 2.0).shrink2(vec2(3.0, 0.0)), egui::Align2::CENTER_CENTER, &words(&name.to_uppercase()), 11.0, theme::TEXT);
                if resp.on_hover_text(about.as_str().unwrap_or("")).clicked() {
                    out = Some(name.clone());
                }
            }
        });
    });
    out
}
/// The point where two stretches cross.
fn cross(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> Option<Pos2> {
    let (r, s) = (b - a, d - c);
    let k = r.x * s.y - r.y * s.x;
    if k.abs() < 1e-6 {
        return None;
    }
    let q = c - a;
    let (t, u) = ((q.x * s.y - q.y * s.x) / k, (q.x * r.y - q.y * r.x) / k);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| a + r * t)
}
/// A quiet dotted ground.
fn dots(ui: &Ui, c: &Canvas) {
    let s = step(c.scale.x, 22.0).max(20.0);
    let v = c.visible();
    let p = ui.painter().with_clip_rect(c.rect.intersect(ui.clip_rect()));
    let mut m = egui::Mesh::default();
    for x in ticks(v.left(), v.right(), s) {
        for y in ticks(v.top(), v.bottom(), s) {
            let q = c.at(x, y);
            m.add_colored_rect(Rect::from_center_size(q, vec2(1.4, 1.4)), Color32::from_gray(0x33));
        }
    }
    p.add(m);
}
