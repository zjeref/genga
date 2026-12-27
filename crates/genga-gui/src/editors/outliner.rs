//! The objects of the scene as a tree, or all data of the document with how often it is used.

use crate::{dialogs::Dialog, fields, icons::Icon, widgets::{Dragged, icon_button, icon_group, menu_item, menu_line, menu_title, popover, right, submenu}, *};
use egui::{Color32, Id, Key, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use genga_core::{Doc, Kind, ObjectData, props::quote};
use std::{collections::{HashMap, HashSet}, rc::Rc};

const HIGH: f32 = 21.0;
const STEP: f32 = 15.0;

#[derive(Clone, Debug, PartialEq)]
enum What {
    Collection,
    Object,
    /// a datablock; the number says how many use it
    Data(Kind, Option<usize>),
    /// a title above all datablocks of a kind
    Group(Kind),
    Bone { object: String },
    /// a modifier or constraint, only shown
    Part { object: String, tab: &'static str, icon: Icon },
}
#[derive(Clone, Debug)]
struct Row {
    what: What,
    name: String,
    /// collection an object is shown in
    within: Option<String>,
    depth: u16,
    /// `None`: nothing below it
    open: Option<bool>,
}
impl Row {
    fn key(&self) -> String {
        match &self.what {
            What::Collection => format!("c:{}", self.name),
            What::Object => format!("o:{}", self.name),
            What::Data(k, _) => format!("d:{}:{}", k.plural(), self.name),
            What::Group(k) => format!("g:{}", k.plural()),
            What::Bone { object } => format!("b:{object}:{}", self.name),
            What::Part { object, tab, .. } => format!("p:{object}:{tab}:{}", self.name),
        }
    }
}
#[derive(Clone, PartialEq)]
struct Filter {
    /// modifiers, materials and bones below the objects
    parts: bool,
    /// object types that are left out
    hidden: Vec<&'static str>,
    state: State,
    /// show the column with the arrow that makes things selectable
    pick: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum State {
    All,
    Visible,
    Selected,
}
const TYPES: [(&str, &str, Icon); 7] = [("MESH", "Meshes", Icon::Mesh), ("CURVE", "Curves", Icon::Curve), ("FONT", "Texts", Icon::Text), ("LIGHT", "Lights", Icon::Light), ("CAMERA", "Cameras", Icon::Camera), ("ARMATURE", "Armatures", Icon::Armature), ("EMPTY", "Empties", Icon::Empty)];

pub struct Outliner {
    all_data: bool,
    query: String,
    focus_search: bool,
    filter: Filter,
    /// rows whose open state differs from the usual one
    turned: HashSet<String>,
    rows: Rc<Vec<Row>>,
    /// what `rows` were made from
    made: (u64, u64),
    changes: u64,
    /// last row that was clicked: the start of a Shift range
    anchor: Option<String>,
    typing: Option<(String, String, bool)>,
    /// the switch being dragged over a column
    paint: Option<(usize, bool)>,
    /// the active object seen last, to follow it
    active: Option<String>,
    show: Option<String>,
}
impl Default for Outliner {
    fn default() -> Self {
        Outliner { all_data: false, query: String::new(), focus_search: false, filter: Filter { parts: true, hidden: vec![], state: State::All, pick: false }, turned: HashSet::new(), rows: Rc::default(), made: (u64::MAX, 0), changes: 0, anchor: None, typing: None, paint: None, active: None, show: None }
    }
}

/// What a kind of object is called in files.
fn type_of(o: &genga_core::Object) -> &'static str {
    match o.data {
        ObjectData::Empty => "EMPTY",
        ObjectData::Mesh(_) => "MESH",
        ObjectData::Curve(_) => "CURVE",
        ObjectData::Font(_) => "FONT",
        ObjectData::Light(_) => "LIGHT",
        ObjectData::Camera(_) => "CAMERA",
        ObjectData::Armature(_) => "ARMATURE",
    }
}
fn data_kind(o: &genga_core::Object) -> Option<Kind> {
    Some(match o.data {
        ObjectData::Empty => return None,
        ObjectData::Mesh(_) => Kind::Mesh,
        ObjectData::Curve(_) => Kind::Curve,
        ObjectData::Font(_) => Kind::Text,
        ObjectData::Light(_) => Kind::Light,
        ObjectData::Camera(_) => Kind::Camera,
        ObjectData::Armature(_) => Kind::Armature,
    })
}
/// How many places use each datablock.
fn users(d: &Doc) -> HashMap<(Kind, String), usize> {
    let mut n = HashMap::new();
    d.clone().visit_refs(&mut |k, r| {
        if let Some(r) = r {
            *n.entry((k, r.clone())).or_default() += 1;
        }
    });
    n
}

struct Build<'a> {
    d: &'a Doc,
    o: &'a Outliner,
    q: String,
    children: HashMap<&'a str, Vec<&'a str>>,
    out: Vec<Row>,
    /// collections being walked, against rings
    path: Vec<&'a str>,
}
impl<'a> Build<'a> {
    fn open(&self, key: &str, usual: bool) -> bool {
        self.o.turned.contains(key) != usual
    }
    fn wanted(&self, n: &str, o: &genga_core::Object) -> bool {
        !self.o.filter.hidden.contains(&type_of(o)) && match self.o.filter.state {
            State::All => true,
            State::Visible => !o.hide_viewport,
            State::Selected => self.d.selection.objects.contains(n),
        }
    }
    fn hit(&self, name: &str) -> bool {
        self.q.is_empty() || name.to_lowercase().contains(&self.q)
    }
    fn push(&mut self, what: What, name: &str, within: Option<&str>, depth: u16, open: Option<bool>) {
        self.out.push(Row { what, name: name.into(), within: within.map(String::from), depth, open });
    }
    /// Returns whether anything of it is shown.
    fn collection(&mut self, n: &'a str, depth: u16) -> bool {
        let Some(c) = self.d.collections.get(n) else { return false };
        if self.path.contains(&n) {
            return false;
        }
        let at = self.out.len();
        let searching = !self.q.is_empty() || self.o.filter.state != State::All || !self.o.filter.hidden.is_empty();
        let open = searching || self.open(&format!("c:{n}"), true);
        let below = !c.children.is_empty() || !c.objects.is_empty();
        self.push(What::Collection, n, None, depth, below.then_some(open));
        if open {
            self.path.push(n);
            for k in &c.children {
                self.collection(k, depth + 1);
            }
            let here: HashSet<&str> = c.objects.iter().map(|o| &**o).collect();
            for o in &c.objects {
                // children stand below their parent when that is in the same collection
                if self.d.objects.get(o).is_some_and(|x| x.parent.as_deref().is_none_or(|p| !here.contains(p))) {
                    self.object(o, Some(n), depth + 1, &here, 0);
                }
            }
            self.path.pop();
        }
        let shown = !searching || self.out.len() > at + 1 || !self.q.is_empty() && self.hit(n);
        if !shown {
            self.out.truncate(at);
        }
        shown
    }
    fn object(&mut self, n: &'a str, within: Option<&str>, depth: u16, here: &HashSet<&str>, ring: usize) {
        let Some(o) = self.d.objects.get(n) else { return };
        if ring > 60 {
            return;
        }
        let at = self.out.len();
        let kids: Vec<&'a str> = self.children.get(n).into_iter().flatten().copied().filter(|k| within.is_none() || here.contains(k)).collect();
        let key = format!("o:{n}");
        let searching = !self.q.is_empty() || self.o.filter.state != State::All || !self.o.filter.hidden.is_empty();
        let parts = self.o.filter.parts && o.data != ObjectData::Empty;
        // children are seen at once, what an object is made of only when it is opened
        let open = self.open(&key, !kids.is_empty() && !parts) || searching && !kids.is_empty();
        let below = !kids.is_empty() || parts;
        self.push(What::Object, n, within, depth, below.then_some(open));
        let mut found = self.wanted(n, o) && self.hit(n);
        if open {
            if parts && (self.q.is_empty() || self.open(&key, false)) {
                self.parts(n, o, depth + 1);
            }
            for k in &kids {
                self.object(k, within, depth + 1, here, ring + 1);
            }
            found |= searching && self.out[at + 1..].iter().any(|r| r.what == What::Object);
        }
        if !found {
            self.out.truncate(at);
        }
    }
    fn parts(&mut self, n: &str, o: &'a genga_core::Object, depth: u16) {
        let part = |tab, icon| What::Part { object: n.into(), tab, icon };
        if let (Some(k), Some(data)) = (data_kind(o), o.data.name()) {
            let mats: Vec<String> = match &o.data {
                ObjectData::Mesh(m) => self.d.meshes.get(m).map(|m| m.materials.clone()),
                ObjectData::Curve(m) => self.d.curves.get(m).map(|m| m.materials.clone()),
                ObjectData::Font(m) => self.d.texts.get(m).map(|m| m.materials.clone()),
                _ => None,
            }.unwrap_or_default().into_iter().flatten().collect();
            let bones = match &o.data {
                ObjectData::Armature(a) => self.d.armatures.get(a),
                _ => None,
            };
            let key = format!("d:{}:{data}", k.plural());
            let below = !mats.is_empty() || bones.is_some_and(|b| !b.bones.is_empty());
            let open = self.open(&key, true);
            self.push(What::Data(k, None), data, None, depth, below.then_some(open));
            if open {
                for m in mats {
                    self.push(What::Data(Kind::Material, None), &m, None, depth + 1, None);
                }
                if let Some(a) = bones {
                    let mut kids: HashMap<Option<&str>, Vec<&str>> = HashMap::new();
                    for (b, x) in &a.bones {
                        kids.entry(x.parent.as_deref().filter(|p| a.bones.contains_key(*p))).or_default().push(b);
                    }
                    let mut todo: Vec<(&str, u16)> = kids.get(&None).into_iter().flatten().rev().map(|b| (*b, depth + 1)).collect();
                    let mut left = a.bones.len();
                    while let Some((b, at)) = todo.pop() {
                        let below = kids.get(&Some(b));
                        let open = self.open(&format!("b:{n}:{b}"), at < depth + 3);
                        self.push(What::Bone { object: n.into() }, b, None, at, below.map(|_| open));
                        left = left.saturating_sub(1);
                        if left == 0 {
                            break;
                        }
                        if open {
                            todo.extend(below.into_iter().flatten().rev().map(|c| (*c, at + 1)));
                        }
                    }
                }
            }
        }
        for m in o.materials.iter().flatten() {
            self.push(What::Data(Kind::Material, None), m, None, depth, None);
        }
        for m in &o.modifiers {
            self.push(part("modifiers", Icon::of_modifier(m.kind.type_name())), &m.name, None, depth, None);
        }
        for p in &o.particle_systems {
            self.push(part("particles", Icon::Particles), &p.name, None, depth, None);
        }
        for c in &o.constraints {
            self.push(part("constraints", Icon::Constraint), &c.name, None, depth, None);
        }
        if let Some(a) = &o.animation.action {
            self.push(What::Data(Kind::Action, None), a, None, depth, None);
        }
    }
    fn scene(&mut self) {
        for (n, o) in &self.d.objects {
            if let Some(p) = o.parent.as_deref() {
                self.children.entry(p).or_default().push(n);
            }
        }
        let below: HashSet<&str> = self.d.collections.values().flat_map(|c| c.children.iter().map(|x| &**x)).collect();
        for n in self.d.collections.keys().filter(|n| !below.contains(&***n)) {
            self.collection(n, 0);
        }
        // objects outside of all collections
        let inside: HashSet<&str> = self.d.collections.values().flat_map(|c| c.objects.iter().map(|x| &**x)).collect();
        let free: HashSet<&str> = self.d.objects.keys().map(|k| &**k).filter(|k| !inside.contains(k)).collect();
        for (n, o) in &self.d.objects {
            if free.contains(&**n) && o.parent.as_deref().is_none_or(|p| !free.contains(p)) {
                self.object(n, None, 0, &free, 0);
            }
        }
    }
    fn data(&mut self) {
        let used = users(self.d);
        for k in Kind::ALL {
            let names: Vec<String> = self.d.names(*k).into_iter().filter(|n| self.hit(n)).map(String::from).collect();
            if names.is_empty() {
                continue;
            }
            let open = !self.q.is_empty() || self.open(&format!("g:{}", k.plural()), false);
            self.push(What::Group(*k), &names.len().to_string(), None, 0, Some(open));
            if open {
                for n in names {
                    let u = used.get(&(*k, n.clone())).copied().unwrap_or(0);
                    self.push(What::Data(*k, Some(u)), &n, None, 1, None);
                }
            }
        }
    }
}

impl Outliner {
    fn rebuild(&mut self, app: &App) {
        // which objects are selected matters only to that filter
        let sel = if self.filter.state == State::Selected { app.session.doc.selection.objects.iter().fold(7u64, |a, n| a.wrapping_mul(31).wrapping_add(n.bytes().map(u64::from).sum::<u64>())) } else { 0 };
        let made = (app.session.revision(), self.changes.wrapping_mul(1009).wrapping_add(sel));
        if made == self.made {
            return;
        }
        let mut b = Build { d: &app.session.doc, o: self, q: self.query.trim().to_lowercase(), children: HashMap::new(), out: vec![], path: vec![] };
        if self.all_data { b.data() } else { b.scene() }
        self.rows = Rc::new(b.out);
        self.made = made;
    }
    fn turn(&mut self, key: &str) {
        if !self.turned.remove(key) {
            self.turned.insert(key.into());
        }
        self.changes += 1;
    }
    /// Open everything above the object and scroll to it.
    fn reveal(&mut self, app: &App, name: &str) {
        let d = &app.session.doc;
        let mut n = name;
        for _ in 0..60 {
            let Some(p) = d.objects.get(n).and_then(|o| o.parent.as_deref()) else { break };
            // closed is the usual state of objects that show their parts
            let parts = self.filter.parts && d.objects.get(p).is_some_and(|o| o.data != ObjectData::Empty);
            let key = format!("o:{p}");
            let changed = if parts { self.turned.insert(key) } else { self.turned.remove(&key) };
            self.changes += changed as u64;
            n = p;
        }
        let mut c: Vec<&str> = d.collections_of(name).take(1).collect();
        while let Some(x) = c.last().copied() {
            self.changes += self.turned.remove(&format!("c:{x}")) as u64;
            match d.collections.iter().find(|(_, k)| k.children.iter().any(|k| k == x)) {
                Some((p, _)) if !c.contains(&&**p) => c.push(p),
                _ => break,
            }
        }
        self.show = Some(format!("o:{name}"));
    }
    fn click(&mut self, app: &mut App, i: usize, m: egui::Modifiers) {
        let r = self.rows[i].clone();
        match &r.what {
            What::Object => {
                let range = m.shift.then(|| self.anchor.as_ref().and_then(|a| self.rows.iter().position(|r| r.key() == *a))).flatten();
                if let Some(a) = range {
                    let names: Vec<&str> = self.rows[a.min(i)..=a.max(i)].iter().filter(|r| r.what == What::Object).map(|r| &*r.name).collect();
                    let p = json!({ "objects": names, "action": if m.command { "add" } else { "set" } });
                    app.run("object.select", p);
                } else {
                    let p = json!({ "objects": r.name, "action": if m.command || m.shift { "toggle" } else { "set" } });
                    app.run("object.select", p);
                    self.anchor = Some(r.key());
                }
                let s = &mut app.session.doc.selection;
                if s.objects.contains(&r.name) {
                    s.active = Some(r.name.clone());
                }
                // it was clicked here: no need to scroll to it
                self.active = app.session.doc.selection.active.clone();
            }
            What::Collection => {
                let names = app.session.doc.collection_objects(&r.name);
                app.run("object.select", json!({ "objects": names, "action": if m.command || m.shift { "add" } else { "set" } }));
                self.active = app.session.doc.selection.active.clone();
            }
            What::Bone { object } => {
                if app.session.doc.selection.active.as_ref() != Some(object) {
                    app.run("object.select", json!({ "objects": object }));
                }
                let s = &mut app.session.doc.selection;
                if !(m.command || m.shift) {
                    s.bones.clear();
                }
                s.active_bone = Some(r.name.clone());
                s.bones.insert(r.name.clone());
                self.active = s.active.clone();
            }
            What::Part { object, tab, .. } => {
                if app.session.doc.selection.active.as_ref() != Some(object) {
                    app.run("object.select", json!({ "objects": object }));
                }
                self.active = Some(object.clone());
                show_tab(app, tab);
            }
            What::Data(k, _) => {
                self.anchor = Some(r.key());
                if let (Kind::Object, n) = (*k, &r.name) {
                    app.run("object.select", json!({ "objects": n }));
                }
                if *k == Kind::Material && !self.all_data {
                    show_tab(app, "material");
                }
            }
            What::Group(_) => self.turn(&r.key()),
        }
    }
    fn start_typing(&mut self, r: &Row) {
        if matches!(r.what, What::Collection | What::Object | What::Data(..)) {
            self.typing = Some((r.key(), r.name.clone(), true));
        }
    }
    fn draw(&mut self, ui: &mut Ui, app: &mut App, i: usize, r: Rect) {
        let row = self.rows[i].clone();
        let key = row.key();
        let id = Id::unique(("outliner", app.area, i));
        let d = &app.session.doc;
        let s = &d.selection;
        let (mut on, mut lead, mut dim) = (false, false, false);
        let icon;
        let mut tint = theme::TEXT;
        let mut text = row.name.clone();
        // [select, eye, camera]
        let mut switches: [Option<bool>; 3] = [None; 3];
        match &row.what {
            What::Object => {
                let Some(o) = d.objects.get(&row.name) else { return };
                (on, lead) = (s.objects.contains(&row.name), s.active.as_ref() == Some(&row.name));
                icon = Icon::of_object(d, o);
                tint = Color32::from_rgb(0xec, 0xa0, 0x5a);
                switches = [self.filter.pick.then_some(!o.hide_select), Some(!o.hide_viewport), Some(!o.hide_render)];
                dim = o.hide_viewport || row.within.as_ref().and_then(|c| d.collections.get(c)).is_some_and(|c| c.hide_viewport);
            }
            What::Collection => {
                let Some(c) = d.collections.get(&row.name) else { return };
                icon = Icon::Collection;
                switches = [None, Some(!c.hide_viewport), Some(!c.hide_render)];
                dim = c.hide_viewport;
            }
            What::Data(k, _) => {
                icon = Icon::of_kind(*k);
                tint = if *k == Kind::Material { Color32::from_rgb(0xe0, 0x82, 0x82) } else { Color32::from_rgb(0x6c, 0xcc, 0x92) };
                on = self.all_data && self.anchor.as_ref() == Some(&key);
            }
            What::Group(k) => {
                icon = Icon::of_kind(*k);
                text = format!("{} ({})", meta::title(k.plural()), row.name);
            }
            What::Bone { object } => {
                icon = Icon::Bone;
                on = s.active.as_ref() == Some(object) && s.bones.contains(&row.name);
                lead = on && s.active_bone.as_ref() == Some(&row.name);
            }
            What::Part { icon: own, .. } => {
                icon = *own;
                tint = Color32::from_rgb(0x7d, 0xab, 0xec);
            }
        }

        // ---- the row itself
        let resp = ui.interact(r, id, Sense::click_and_drag());
        {
            let (t, open) = (text.clone(), row.open);
            resp.widget_info(|| {
                let mut w = WidgetInfo::selected(Role::TreeItem, true, on, &t);
                w.current_text_value = open.map(|o| if o { "expanded" } else { "collapsed" }.into());
                w
            });
        }
        let p = ui.painter().clone();
        if i % 2 == 1 {
            p.rect_filled(r, 0.0, Color32::from_white_alpha(5));
        }
        if on {
            p.rect_filled(r, 0.0, if lead { theme::SELECT_ROW } else { theme::mix(theme::SELECT_ROW, theme::PANEL, 0.4) });
        } else if resp.hovered() {
            p.rect_filled(r, 0.0, Color32::from_white_alpha(12));
        }
        let mut x = r.left() + 4.0 + row.depth as f32 * STEP;
        for k in 0..row.depth {
            p.vline(r.left() + 12.0 + k as f32 * STEP, r.y_range(), Stroke::new(1.0, Color32::from_white_alpha(14)));
        }
        if let Some(open) = row.open {
            let b = Rect::from_min_size(pos2(x, r.top()), vec2(16.0, r.height()));
            let t = ui.interact(b, id.with("open"), Sense::click());
            let n = format!("{} {text}", if open { "Close" } else { "Open" });
            t.widget_info(|| WidgetInfo::labeled(Role::Button, true, &n));
            let c = if t.hovered() { Color32::WHITE } else { theme::TEXT_DIM };
            if open { Icon::Down } else { Icon::Right }.paint(&p, Rect::from_center_size(b.center(), vec2(9.0, 9.0)), c);
            if t.clicked() {
                self.turn(&key);
            }
        }
        x += 17.0;
        icon.paint(&p, Rect::from_center_size(pos2(x + 7.0, r.center().y), vec2(15.0, 15.0)), if dim { theme::mix(tint, theme::PANEL, 0.5) } else { tint });
        x += 18.0;
        let mut end = r.right() - 4.0;

        // ---- switches at the right
        for (c, name, icons) in [(2, "Show in Renders", [Icon::RenderOn, Icon::RenderOff]), (1, "Show in Viewports", [Icon::Eye, Icon::EyeOff]), (0, "Selectable", [Icon::Pick, Icon::PickOff])] {
            if c == 0 && !self.filter.pick {
                continue;
            }
            end -= 20.0;
            let Some(v) = switches[c] else { continue };
            let b = Rect::from_min_size(pos2(end, r.top()), vec2(20.0, r.height()));
            let t = ui.interact(b, id.with(c), Sense::click_and_drag());
            let n = format!("{}: {name}", row.name);
            t.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, v, &n));
            let col = if t.hovered() { Color32::WHITE } else if v { Color32::from_gray(0xc0) } else { Color32::from_gray(0x78) };
            icons[!v as usize].paint(&p, Rect::from_center_size(b.center(), vec2(14.0, 14.0)), col);
            let shift = ui.input(|i| i.modifiers.shift);
            if t.drag_started() {
                self.paint = Some((c, !v));
            }
            let over = self.paint.filter(|(at, to)| *at == c && *to != v && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| p.y >= r.top() && p.y < r.bottom()));
            if t.clicked() || over.is_some() {
                switch(app, &row, c, !v, shift);
            }
            t.on_hover_text(format!("{name}\nShift: with everything below it. Drag over several."));
        }
        if let What::Data(_, Some(u)) = row.what {
            let g = p.layout_no_wrap(if u == 0 { "unused".into() } else { u.to_string() }, theme::font(), if u == 0 { theme::WARNING } else { theme::TEXT_DIM });
            end -= g.size().x + 4.0;
            p.galley(pos2(end, r.center().y - g.size().y / 2.0), g, theme::TEXT_DIM);
        }

        // ---- name
        let at = Rect::from_min_max(pos2(x, r.top()), pos2(end - 2.0, r.bottom()));
        if let Some((_, buf, fresh)) = self.typing.as_mut().filter(|t| t.0 == key) {
            let tid = Id::unique(("outliner-name", app.area));
            if std::mem::take(fresh) {
                ui.memory_mut(|m| m.request_focus(tid));
                fields::select_all(ui.ctx(), tid, buf);
            }
            p.rect_filled(at.shrink2(vec2(0.0, 1.0)), 3.0, theme::FIELD);
            let line = Rect::from_center_size(at.center(), vec2(at.width(), 15.0));
            let t = ui.put(line, egui::TextEdit::singleline(buf).id(tid).frame(egui::Frame::NONE.inner_margin(vec2(4.0, 0.0))).font(theme::font()).desired_width(at.width())).accessible_name("Name");
            if t.lost_focus() {
                let new = buf.trim().to_string();
                let esc = ui.input(|i| i.key_pressed(Key::Escape));
                self.typing = None;
                if !esc && !new.is_empty() && new != row.name {
                    let kind = match row.what {
                        What::Collection => Kind::Collection,
                        What::Data(k, _) => k,
                        _ => Kind::Object,
                    };
                    app.rename(kind, &row.name, &new);
                    self.active = app.session.doc.selection.active.clone();
                }
            }
        } else {
            let c = if dim { theme::TEXT_DIM } else if lead { Color32::WHITE } else { theme::TEXT };
            let g = fields::cut(&p, &text, theme::font(), c, at.width());
            p.galley(pos2(at.left(), at.center().y - g.size().y / 2.0), g, c);
        }

        // ---- mouse
        let kind = match row.what {
            What::Object => Some(Kind::Object),
            What::Collection => Some(Kind::Collection),
            What::Data(k, _) => Some(k),
            _ => None,
        };
        if resp.double_clicked() {
            self.start_typing(&row);
        } else if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            self.click(app, i, m);
        }
        if resp.drag_started() {
            if let Some(k) = kind {
                // the whole selection goes along when one of it is dragged
                let names = if k == Kind::Object && on { app.session.doc.selection.objects.iter().cloned().collect() } else { vec![row.name.clone()] };
                egui::DragAndDrop::set_payload(ui.ctx(), Dragged { kind: k, names });
            }
        }
        if ui.rect_contains_pointer(r) {
            if let Some(pl) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) {
                self.drop_on(ui, app, &row, r, &pl);
            }
        }
        if resp.secondary_clicked() && row.what == What::Object && !on {
            self.click(app, i, Default::default());
        }
        resp.context_menu(|ui| self.menu(ui, app, &row));
    }
    /// Something is dragged over this row.
    fn drop_on(&mut self, ui: &mut Ui, app: &mut App, row: &Row, r: Rect, p: &Dragged) {
        let ctrl = ui.input(|i| i.modifiers.command);
        let one = |k: &str| if p.names.len() == 1 { p.names[0].clone() } else { format!("{} {k}", p.names.len()) };
        let (hint, op, params) = match (&row.what, p.kind) {
            (What::Object, Kind::Object) if !p.names.contains(&row.name) => (format!("Parent {} to {}", one("objects"), row.name), "object.parent", json!({ "objects": p.names, "parent": row.name })),
            (What::Collection, Kind::Object) => (format!("{} {} {}", if ctrl { "Link" } else { "Move" }, one("objects"), if ctrl { format!("to {} as well", row.name) } else { format!("to {}", row.name) }), "collection.link", json!({ "collection": row.name, "objects": p.names, "also": ctrl })),
            (What::Collection, Kind::Collection) if p.names[0] != row.name => (format!("Move {} into {}", p.names[0], row.name), "", Value::Null),
            (What::Object, Kind::Material) => (format!("Give {} the material {}", row.name, p.names[0]), "material.assign", json!({ "objects": row.name, "material": p.names[0] })),
            _ => return,
        };
        ui.painter().rect_stroke(r.shrink(0.5), 3.0, Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Inside);
        tip(ui, &hint);
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            if op.is_empty() {
                move_collection(app, &p.names[0], Some(&row.name));
            } else {
                app.run(op, params);
            }
        }
    }
    fn menu(&mut self, ui: &mut Ui, app: &mut App, row: &Row) {
        ui.set_min_width(180.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let item = |ui: &mut Ui, i: Option<Icon>, l: &str, k: &str| menu_item(ui, i, l, k).clicked();
        match &row.what {
            What::Object => {
                let d = &app.session.doc;
                let names: Vec<String> = if d.selection.objects.contains(&row.name) { d.selection.objects.iter().cloned().collect() } else { vec![row.name.clone()] };
                if item(ui, Some(Icon::Rename), "Rename", "Double Click") {
                    self.start_typing(row);
                }
                if item(ui, None, "Select with Children", "") {
                    app.run("object.select", json!({ "objects": names, "children": true }));
                }
                if app.session.doc.objects.get(&row.name).is_some_and(|o| o.parent.is_some()) && item(ui, Some(Icon::Unlink), "Clear Parent", "") {
                    app.run("object.parent", json!({ "objects": names, "parent": Value::Null }));
                }
                submenu(ui, Some(Icon::Collection), "Move to Collection", |ui| to_collection(ui, app, &names));
                menu_line(ui);
                if item(ui, Some(Icon::Copy), "Duplicate", "") {
                    app.run("object.duplicate", json!({ "objects": names }));
                }
                if item(ui, Some(Icon::Trash), "Delete", "X") {
                    app.run("object.delete", json!({ "objects": names }));
                }
                if item(ui, None, "Delete with Children", "") {
                    app.run("object.delete", json!({ "objects": names, "children": true }));
                }
            }
            What::Collection => {
                if item(ui, Some(Icon::Rename), "Rename", "Double Click") {
                    self.start_typing(row);
                }
                if item(ui, Some(Icon::Plus), "New Collection Inside", "") {
                    self.new_collection(app, Some(&row.name));
                }
                if item(ui, Some(Icon::Link), "Move Selected Objects Here", "") {
                    app.run("collection.link", json!({ "collection": row.name }));
                }
                if item(ui, Some(Icon::Copy), "Instance in Scene", "") {
                    app.run("collection.instance", json!({ "source": row.name }));
                }
                if app.session.doc.collections.values().any(|c| c.children.contains(&row.name)) && item(ui, None, "Move to Top Level", "") {
                    move_collection(app, &row.name, None);
                }
                menu_line(ui);
                if item(ui, Some(Icon::Trash), "Delete Collection", "") {
                    app.run("collection.remove", json!({ "collection": row.name }));
                }
                if item(ui, None, "Delete with Objects", "") {
                    app.run("collection.remove", json!({ "collection": row.name, "objects": true }));
                }
            }
            What::Data(k, _) => {
                if item(ui, Some(Icon::Rename), "Rename", "Double Click") {
                    self.start_typing(row);
                }
                if item(ui, None, "Select Objects Using It", "") {
                    let names = objects_using(&app.session.doc, *k, &row.name);
                    if names.is_empty() {
                        app.say(app::MessageKind::Info, format!("No object uses {}", row.name));
                    } else {
                        app.run("object.select", json!({ "objects": names }));
                    }
                }
                if *k == Kind::Material && item(ui, Some(Icon::Material), "Assign to Selected", "") {
                    app.run("material.assign", json!({ "material": row.name }));
                }
                menu_line(ui);
                if item(ui, Some(Icon::Trash), "Delete", "") {
                    app.run("data.remove", json!({ "kind": k.plural(), "name": row.name }));
                }
            }
            What::Group(_) => {
                if item(ui, Some(Icon::Trash), "Remove Unused Data", "") {
                    app.run("file.purge", json!({}));
                }
            }
            What::Bone { .. } => {
                if item(ui, Some(Icon::Bone), "Show in Properties", "") {
                    show_tab(app, "bone");
                }
            }
            What::Part { object, tab, .. } => {
                if *tab == "modifiers" {
                    if app.has_op("modifier.apply") && item(ui, Some(Icon::Check), "Apply", "") {
                        app.run("modifier.apply", json!({ "objects": object, "modifier": row.name }));
                    }
                    if item(ui, Some(Icon::Rename), "Rename…", "") {
                        app.dialog = Some(Dialog::rename_item(widgets::Target { kind: Kind::Object, name: object }, &format!("modifiers[{}].name", quote(&row.name)), &row.name));
                    }
                }
                if item(ui, None, "Show in Properties", "") {
                    show_tab(app, tab);
                }
            }
        }
        menu_line(ui);
        if item(ui, None, "Copy Name", "") {
            ui.ctx().copy_text(row.name.clone());
        }
    }
    fn new_collection(&mut self, app: &mut App, parent: Option<&str>) {
        let mut p = json!({ "name": genga_core::unique_name("Collection", |n| app.session.doc.collections.contains_key(n)) });
        if let Some(q) = parent {
            p["parent"] = json!(q);
            self.turned.remove(&format!("c:{q}"));
        }
        let n = p["name"].as_str().unwrap_or_default().to_string();
        if app.run("collection.add", p).is_some() {
            self.changes += 1;
            self.typing = Some((format!("c:{n}"), n.clone(), true));
            self.show = Some(format!("c:{n}"));
        }
    }
    fn filters(&mut self, ui: &mut Ui) {
        let before = self.filter.clone();
        let f = &mut self.filter;
        let id = Id::unique("outliner-filter");
        menu_title(ui, "Show");
        let r = ui.allocate_space(vec2(ui.available_width(), theme::ROW)).1;
        let w = r.width() / 3.0;
        for (i, (s, l)) in [(State::All, "All"), (State::Visible, "Visible"), (State::Selected, "Selected")].into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w - 1.0, r.height()));
            if fields::button_at(ui, id.with(l), b, None, l, f.state == s, theme::ROUND.into()).clicked() {
                f.state = s;
            }
        }
        let check = |ui: &mut Ui, l: &str, on: bool| {
            let r = ui.allocate_space(vec2(ui.available_width(), theme::ROW)).1;
            fields::check_at(ui, id.with(l), r, on, l, None).clicked()
        };
        if check(ui, "Object Contents", f.parts) {
            f.parts = !f.parts;
        }
        if check(ui, "Selectable Switch", f.pick) {
            f.pick = !f.pick;
        }
        menu_title(ui, "Object Types");
        for (ty, l, _) in TYPES {
            if check(ui, l, !f.hidden.contains(&ty)) {
                match f.hidden.iter().position(|h| *h == ty) {
                    Some(i) => drop(f.hidden.remove(i)),
                    None => f.hidden.push(ty),
                }
            }
        }
        self.changes += (before != *f) as u64;
    }
}
/// Text beside the mouse while something is dragged.
fn tip(ui: &Ui, text: &str) {
    let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("outliner-tip")));
    let g = p.layout_no_wrap(text.into(), theme::font(), theme::TEXT);
    let screen = ui.ctx().content_rect();
    let b = Rect::from_min_size(at + vec2(14.0, 14.0), g.size() + vec2(14.0, 8.0));
    let b = b.translate(vec2((screen.right() - 4.0 - b.right()).min(0.0), (screen.bottom() - 4.0 - b.bottom()).min(0.0)));
    p.rect_filled(b, 4.0, theme::GAP);
    p.galley(b.min + vec2(7.0, 4.0), g, theme::TEXT);
}
/// Switch the eye, the camera or the arrow of a row.
fn switch(app: &mut App, row: &Row, column: usize, on: bool, below: bool) {
    let label = ["Change Selectable", "Change Visibility", "Change Render Visibility"][column];
    let row = row.clone();
    app.edit(label, |d| {
        let mut names = vec![];
        if row.what == What::Collection {
            let mut todo = vec![row.name.clone()];
            let mut seen = HashSet::new();
            while let Some(c) = todo.pop() {
                let Some(col) = d.collections.get(&c).cloned().filter(|_| seen.insert(c.clone())) else { continue };
                if let Ok(x) = d.collection_mut(&c) {
                    *(if column == 1 { &mut x.hide_viewport } else { &mut x.hide_render }) = !on;
                }
                if below {
                    todo.extend(col.children.iter().cloned());
                    names.extend(col.objects.iter().cloned());
                }
            }
        } else if below {
            names = d.with_descendants(&row.name);
        } else {
            names.push(row.name.clone());
        }
        for n in names {
            if let Ok(o) = d.object_mut(&n) {
                *[&mut o.hide_select, &mut o.hide_viewport, &mut o.hide_render][column] = !on;
            }
        }
    });
}
fn move_collection(app: &mut App, name: &str, into: Option<&str>) {
    // never into itself or something below it
    let mut at = into.map(String::from);
    let d = &app.session.doc;
    for _ in 0..100 {
        let Some(a) = at else { break };
        if a == name {
            return app.say(app::MessageKind::Warning, "A collection cannot go into itself");
        }
        at = d.collections.iter().find(|(_, c)| c.children.contains(&a)).map(|(n, _)| n.clone());
    }
    let (name, into) = (name.to_string(), into.map(String::from));
    app.edit("Move Collection", |d| {
        for c in d.collections.keys().cloned().collect::<Vec<_>>() {
            if d.collections[&c].children.contains(&name) {
                if let Ok(c) = d.collection_mut(&c) {
                    c.children.retain(|x| *x != name);
                }
            }
        }
        if let Some(Ok(c)) = into.map(|i| d.collection_mut(&i)) {
            c.children.push(name.clone());
        }
    });
    app.finish_edit();
}
fn to_collection(ui: &mut Ui, app: &mut App, names: &[String]) {
    ui.set_min_width(150.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    if menu_item(ui, Some(Icon::Plus), "New Collection", "").clicked() {
        let n = genga_core::unique_name("Collection", |n| app.session.doc.collections.contains_key(n));
        app.run("collection.link", json!({ "collection": n, "objects": names }));
    }
    if !app.session.doc.collections.is_empty() {
        menu_line(ui);
    }
    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
        for c in app.session.doc.collections.keys().cloned().collect::<Vec<_>>() {
            if menu_item(ui, Some(Icon::Collection), &c, "").clicked() {
                app.run("collection.link", json!({ "collection": c, "objects": names }));
            }
        }
    });
}
/// Open a tab in the first properties area.
fn show_tab(app: &mut App, tab: &str) {
    if let Some(id) = app.layout.area_for(&[EditorKind::Properties]) {
        if let Some(a) = app.layout.area_mut(id) {
            a.editor.load(&json!({ "tab": tab }));
        }
    }
}
fn objects_using(d: &Doc, kind: Kind, name: &str) -> Vec<String> {
    d.objects.iter().filter(|(n, o)| match kind {
        Kind::Object => *n == name || o.parent.as_deref() == Some(name),
        Kind::Collection => o.instance_collection.as_deref() == Some(name) || d.collections.get(name).is_some_and(|c| c.objects.contains(n)),
        Kind::Material => {
            let own = match &o.data {
                ObjectData::Mesh(m) => d.meshes.get(m).map(|m| &m.materials),
                ObjectData::Curve(m) => d.curves.get(m).map(|m| &m.materials),
                ObjectData::Font(m) => d.texts.get(m).map(|m| &m.materials),
                _ => None,
            };
            o.materials.iter().chain(own.into_iter().flatten()).flatten().any(|m| m == name)
        }
        Kind::Action => o.animation.action.as_deref() == Some(name) || o.animation.nla_tracks.iter().flat_map(|t| &t.strips).any(|s| s.action == name),
        k => data_kind(o) == Some(k) && o.data.name() == Some(name),
    }).map(|(n, _)| n.clone()).collect()
}

impl Editor for Outliner {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(m) = icon_group(ui, self.all_data, &[(false, Icon::Scene, "Scene"), (true, Icon::Package, "All Data")]) {
            self.all_data = m;
            self.changes += 1;
        }
        let w = (widgets::header_width(ui) - ui.min_rect().width() - 74.0).clamp(50.0, 260.0);
        let (id, r) = ui.allocate_space(vec2(w, theme::ROW));
        let before = self.query.clone();
        let s = fields::search(ui, id, r, &mut self.query, "Search Outliner");
        if std::mem::take(&mut self.focus_search) {
            s.request_focus();
        }
        if s.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.query.clear();
        }
        self.changes += (before != self.query) as u64;
        right(ui, |ui| {
            popover(ui, Icon::Filter, "Filter", 190.0, |ui| self.filters(ui));
            if icon_button(ui, if self.all_data { Icon::Trash } else { Icon::FolderPlus }, if self.all_data { "Remove Unused Data" } else { "New Collection" }).clicked() {
                if self.all_data { drop(app.run("file.purge", json!({}))) } else { self.new_collection(app, None) }
            }
        });
    }
    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        // follow the active object when it changed somewhere else
        let active = app.session.doc.selection.active.clone();
        if active != self.active {
            if let (Some(a), false) = (&active, self.all_data) {
                self.reveal(app, &a.clone());
            }
            self.active = active;
        }
        self.rebuild(app);
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = self.rows.clone();
        let view = ui.available_height();
        let mut area = egui::ScrollArea::vertical().auto_shrink(false).id_salt(("outliner", self.all_data));
        if let Some(i) = self.show.take().and_then(|k| rows.iter().position(|r| r.key() == k)) {
            let now: f32 = ui.data(|d| d.get_temp(Id::unique(("outliner-off", app.area)))).unwrap_or(0.0);
            let y = i as f32 * HIGH;
            if y < now || y + HIGH > now + view {
                area = area.vertical_scroll_offset((y - view / 2.0).max(0.0));
            }
        }
        let out = area.show_rows(ui, HIGH, rows.len(), |ui, range| {
            for i in range {
                let (_, r) = ui.allocate_space(vec2(ui.available_width(), HIGH));
                // the list may have changed by a click on a row above
                if i < self.rows.len() {
                    self.draw(ui, app, i, r);
                }
            }
        });
        let off = out.state.clamped_offset().y;
        ui.data_mut(|d| d.insert_temp(Id::unique(("outliner-off", app.area)), off));
        if ui.input(|i| !i.pointer.primary_down()) {
            self.paint = None;
        }

        // the empty part below the rows
        let end = out.inner_rect.top() + rows.len() as f32 * HIGH - off;
        let free = out.inner_rect.with_min_y(end.max(out.inner_rect.top()));
        if free.height() > 4.0 {
            let resp = ui.interact(free, Id::unique(("outliner-free", app.area)), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Pane, true, "Empty Space"));
            if resp.clicked() && !app.session.doc.selection.objects.is_empty() {
                app.run("object.select", json!({ "action": "none" }));
            }
            resp.context_menu(|ui| {
                ui.set_min_width(170.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                if menu_item(ui, Some(Icon::Collection), "New Collection", "C").clicked() {
                    self.new_collection(app, None);
                }
                widgets::commands(ui, app, &["outliner.expand_all", "outliner.show_active", "-", "edit.paste"]);
                if menu_item(ui, Some(Icon::Trash), "Remove Unused Data", "").clicked() {
                    app.run("file.purge", json!({}));
                }
            });
            if ui.rect_contains_pointer(free) {
                if let Some(p) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|p| p.kind == Kind::Object || p.kind == Kind::Collection) {
                    let object = p.kind == Kind::Object;
                    tip(ui, if object { "Clear parent" } else { "Move to top level" });
                    if ui.input(|i| i.pointer.any_released()) {
                        egui::DragAndDrop::clear_payload(ui.ctx());
                        if object {
                            app.run("object.parent", json!({ "objects": p.names, "parent": Value::Null }));
                        } else {
                            move_collection(app, &p.names[0], None);
                        }
                    }
                }
            }
        }
        if rows.is_empty() {
            let t = if self.query.is_empty() { "Nothing here yet" } else { "Nothing found" };
            ui.painter().text(out.inner_rect.center_top() + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, t, theme::font(), theme::TEXT_DIM);
        }
    }
    fn command(&mut self, id: &str, app: &mut App) -> bool {
        match id {
            "outliner.search" => self.focus_search = true,
            "outliner.new_collection" => self.new_collection(app, None),
            "outliner.show_active" => {
                if let Some(a) = app.session.doc.selection.active.clone() {
                    self.reveal(app, &a);
                }
            }
            "outliner.delete" => match self.rows.iter().find(|r| Some(r.key()) == self.anchor).cloned() {
                Some(Row { what: What::Data(k, _), name, .. }) if self.all_data => drop(app.run("data.remove", json!({ "kind": k.plural(), "name": name }))),
                _ => drop(app.run("object.delete", json!({}))),
            },
            "outliner.expand" | "outliner.expand_all" | "outliner.collapse" => {
                let open = id != "outliner.collapse";
                let depth = self.rows.iter().filter(|r| r.open == Some(!open)).map(|r| r.depth);
                let level = if open { depth.min() } else { depth.max() };
                for _ in 0..if id == "outliner.expand_all" { 30 } else { 1 } {
                    let keys: Vec<String> = self.rows.iter().filter(|r| r.open == Some(!open) && (id == "outliner.expand_all" || Some(r.depth) == level)).map(Row::key).collect();
                    if keys.is_empty() {
                        break;
                    }
                    keys.iter().for_each(|k| self.turn(k));
                    self.rebuild(app);
                }
            }
            "outliner.to_collection" => app.open_form("collection.link", json!({})),
            _ => return false,
        }
        true
    }
    fn hints(&self, _app: &App) -> Vec<Hint> {
        if self.typing.is_some() {
            return vec![("Enter", "Rename".into()), ("Esc", "Cancel".into())];
        }
        vec![("Click", "Select".into()), ("Ctrl", "Add".into()), ("Shift", "Range".into()), ("Double Click", "Rename".into()), ("Drag", "Parent or move".into())]
    }
    fn save(&self) -> Value {
        json!({ "all_data": self.all_data, "parts": self.filter.parts, "pick": self.filter.pick })
    }
    fn load(&mut self, v: &Value) {
        self.all_data = v["all_data"].as_bool().unwrap_or(false);
        self.filter.parts = v["parts"].as_bool().unwrap_or(true);
        self.filter.pick = v["pick"].as_bool().unwrap_or(false);
        self.changes += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(o: &Outliner) -> Vec<String> {
        o.rows.iter().map(|r| format!("{}{}", ".".repeat(r.depth as usize), r.name)).collect()
    }
    #[test]
    fn tree_search_and_data() {
        let mut a = App::new(genga_ops::Session::new());
        a.run("object.add", json!({ "type": "EMPTY", "name": "Root" }));
        a.run("object.parent", json!({ "objects": ["Cube"], "parent": "Root" }));
        a.run("collection.add", json!({ "name": "Outer" }));
        a.run("collection.add", json!({ "name": "Inner", "parent": "Outer", "objects": ["Light"] }));
        let mut o = Outliner { filter: Filter { parts: false, ..Outliner::default().filter }, ..Default::default() };
        o.rebuild(&a);
        let all = names(&o);
        let at = |n: &str| all.iter().position(|x| x == n).unwrap_or_else(|| panic!("{n} in {all:?}"));
        assert!(at("Outer") < at(".Inner") && at(".Inner") < at("..Light"), "{all:?}");
        let root = all.iter().position(|n| n.ends_with("Root")).unwrap();
        assert!(all[root + 1].ends_with("Cube") && all[root + 1].len() > all[root].len(), "{all:?}");
        o.query = "cub".into();
        o.changes += 1;
        o.rebuild(&a);
        assert!(names(&o).last().unwrap().ends_with("Cube") && !names(&o).iter().any(|n| n.contains("Light")), "{:?}", names(&o));
        // moving into itself is refused
        move_collection(&mut a, "Outer", Some("Inner"));
        assert!(!a.session.doc.collections["Inner"].children.contains(&"Outer".to_string()));
        move_collection(&mut a, "Inner", None);
        assert!(a.session.doc.collections["Outer"].children.is_empty());
        o = Outliner { all_data: true, ..Default::default() };
        o.query = "material".into();
        o.rebuild(&a);
        assert!(o.rows.iter().any(|r| matches!(r.what, What::Data(Kind::Material, Some(n)) if n > 0)), "{:?}", o.rows);
    }
}
