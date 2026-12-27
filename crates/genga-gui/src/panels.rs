//! Panels written as text: which properties to show, in what order, under what name, and when. Used by
//! the Properties editor and by the sidebars of other editors.
//!
//! ```text
//! levels Levels in Viewport            a row: path, then its label
//! count Count ?fit_type=FIXED_COUNT    only when the other property has one of these values
//! dist Distance ?use_dof               only when it is on (?!x: off, ?x with a name: set)
//! ! hide_render Renders                a switch the other way round
//! > Sampling                           a section, up to the next line with <
//! >- Advanced                          a section that starts folded
//! > Depth of Field [dof.use_dof]       a section with a switch in its title
//! ~ text                               a dim note
//! ```

use crate::{fields, icons::Icon, meta::{self, Spec, What}, propedit::lookup, widgets::{self, Target, menu_item, menu_line, menu_title}, *};
use egui::{Color32, Rect, Ui, pos2, vec2};
use genga_core::{Kind, NodeTree, PropKind, SocketKind, node_def, node_defs};

/// Draw the rows. Paths start behind `prefix` (`modifiers["Array"].`); `/x` starts at the datablock.
pub fn rows(ui: &mut Ui, app: &mut App, t: Target, prefix: &str, text: &str) {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    block(ui, app, t, prefix, &lines);
}
fn full(prefix: &str, path: &str) -> String {
    path.strip_prefix('/').map_or_else(|| format!("{prefix}{path}"), String::from)
}
fn block(ui: &mut Ui, app: &mut App, t: Target, prefix: &str, lines: &[&str]) {
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if let Some(l) = l.strip_prefix('>') {
            let mut depth = 1;
            let from = i;
            while i < lines.len() && depth > 0 {
                depth += lines[i].starts_with('>') as i32 - (lines[i] == "<") as i32;
                i += 1;
            }
            let inner = &lines[from..if depth == 0 { i - 1 } else { i }];
            let (l, open) = l.strip_prefix('-').map_or((l, true), |l| (l, false));
            let (l, cond) = split_cond(l);
            if !cond.is_none_or(|c| holds(app, t, prefix, c)) {
                continue;
            }
            let (title, check) = l.split_once('[').map_or((l.trim(), None), |(a, b)| (a.trim(), Some(b.trim_end().trim_end_matches(']'))));
            let salt = format!("{}/{title}", t.kind.label());
            match check {
                None => drop(widgets::section_with(ui, &salt, title, None, open, |_, _| {}, |ui| block(ui, app, t, prefix, inner))),
                Some(c) => {
                    let path = full(prefix, c);
                    let on = app.block(t.kind, t.name).and_then(|b| lookup(&b, &path).and_then(|v| v.as_bool())).unwrap_or(false);
                    let mut click = false;
                    widgets::section_with(ui, &salt, title, None, open, |ui, r| {
                        let b = Rect::from_min_size(pos2(r.right() - 22.0, r.top()), vec2(20.0, r.height()));
                        click = fields::check_named(ui, egui::Id::unique(("switch", t.kind, t.name, &path)).with(ui.scope_id()), b, on, "", title, None).on_hover_text(title).clicked();
                    }, |ui| {
                        ui.add_enabled_ui(on, |ui| block(ui, app, t, prefix, inner));
                    });
                    if click {
                        app.set_prop(t, &path, json!(!on), &format!("Change {title}"));
                    }
                }
            }
            continue;
        }
        if l == "<" {
            continue;
        }
        if let Some(n) = l.strip_prefix('~') {
            widgets::note(ui, n.trim());
            continue;
        }
        let (l, cond) = split_cond(l);
        if !cond.is_none_or(|c| holds(app, t, prefix, c)) {
            continue;
        }
        let (not, l) = l.strip_prefix("! ").map_or((false, l), |l| (true, l));
        let (path, label) = split_path(l);
        let path = full(prefix, path);
        if not {
            let help = app.block(t.kind, t.name).map_or("", |b| meta::spec(t.kind, &b, &path).help);
            widgets::prop_with(ui, app, t, &path, label, &Spec { what: What::Not, help, ..Default::default() });
        } else {
            widgets::prop(ui, app, t, &path, label);
        }
    }
}
fn split_cond(l: &str) -> (&str, Option<&str>) {
    l.rsplit_once(" ?").map_or((l, None), |(a, b)| (a.trim_end(), Some(b)))
}
/// `inputs["Base Color"] Color` -> path, label
fn split_path(l: &str) -> (&str, &str) {
    let mut quoted = false;
    let at = l.char_indices().find(|(_, c)| {
        quoted ^= *c == '"';
        *c == ' ' && !quoted
    });
    at.map_or((l, l), |(i, _)| (&l[..i], l[i..].trim()))
}
fn holds(app: &App, t: Target, prefix: &str, c: &str) -> bool {
    let Some(b) = app.block(t.kind, t.name) else { return false };
    if let Some((p, vals)) = c.split_once('=') {
        let v = lookup(&b, &full(prefix, p)).cloned().unwrap_or(Value::Null);
        let v = v.as_str().map_or_else(|| v.to_string(), String::from);
        return vals.split('|').any(|x| x == v);
    }
    let (not, p) = c.strip_prefix('!').map_or((false, c), |c| (true, c));
    let on = match lookup(&b, &full(prefix, p)) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    };
    on != not
}
/// Rows for every field of a JSON object, for things without a panel of their own.
pub fn all_rows(ui: &mut Ui, app: &mut App, t: Target, prefix: &str, skip: &[&str]) {
    let Some(b) = app.block(t.kind, t.name) else { return };
    let at = if prefix.is_empty() { Some(&*b) } else { lookup(&b, prefix.trim_end_matches('.')) };
    let Some(Value::Object(o)) = at else { return };
    for (k, v) in o {
        if skip.contains(&&**k) {
            continue;
        }
        if v.is_object() {
            widgets::section_with(ui, (prefix, k), &meta::title(k), None, true, |_, _| {}, |ui| all_rows(ui, app, t, &format!("{prefix}{k}."), &[]));
        } else {
            widgets::prop(ui, app, t, &format!("{prefix}{k}"), &meta::title(k));
        }
    }
}

// ---------------------------------------------------------------- lists

/// What a click on a [`list`] asks for.
#[derive(Default)]
pub struct ListEvent {
    pub pick: Option<usize>,
    pub add: bool,
    pub remove: bool,
    pub up: bool,
    pub down: bool,
    pub rename: Option<(usize, String)>,
}
/// A list of names with + and - beside it, as for material slots and vertex groups. `row` draws what
/// stands at the right of a name into the rectangle it gets, and returns how much of it is used.
#[expect(clippy::too_many_arguments)]
pub fn list(ui: &mut Ui, salt: &str, name: &str, items: &[(Option<Icon>, String)], at: Option<usize>, order: bool, rename: bool, mut row: impl FnMut(&mut Ui, usize, Rect)) -> ListEvent {
    let mut e = ListEvent::default();
    let id = egui::Id::unique(("genga-list", salt)).with(ui.scope_id());
    let h = (items.len().clamp(3, 8) as f32) * 21.0 + 6.0;
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), h));
    let body = r.with_max_x(r.right() - 26.0);
    ui.painter().rect_filled(body, theme::ROUND, theme::FIELD);
    let mut y = r.top();
    let mut side = |ui: &mut Ui, i: Icon, tip: String, on: bool| {
        let b = Rect::from_min_size(pos2(r.right() - 22.0, y), vec2(22.0, theme::ROW));
        y += theme::ROW + 2.0;
        ui.add_enabled_ui(on, |ui| fields::icon_at(ui, id.with(&tip), b, i, &tip, false).clicked()).inner
    };
    e.add = side(ui, Icon::Plus, format!("Add {name}"), true);
    e.remove = side(ui, Icon::Minus, format!("Remove {name}"), at.is_some());
    if order && items.len() > 1 {
        e.up = side(ui, Icon::Up, format!("Move {name} Up"), at.is_some_and(|a| a > 0));
        e.down = side(ui, Icon::Down, format!("Move {name} Down"), at.is_some_and(|a| a + 1 < items.len()));
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink(3.0)), |ui| {
        ui.set_clip_rect(body.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show_rows(ui, 21.0, items.len(), |ui, range| {
            for i in range {
                let (icon, text) = &items[i];
                let (_, l) = ui.allocate_space(vec2(ui.available_width(), 21.0));
                let on = at == Some(i);
                let edit = id.with("edit");
                if ui.data(|d| d.get_temp::<usize>(edit)) == Some(i) {
                    let f = fields::text(ui, id.with("text"), l, text, name, "");
                    if ui.data(|d| d.get_temp::<bool>(edit.with("new"))).is_some() {
                        f.response.request_focus();
                        ui.data_mut(|d| d.remove::<bool>(edit.with("new")));
                    } else if !f.response.has_focus() {
                        ui.data_mut(|d| d.remove::<usize>(edit));
                    }
                    e.rename = f.value.map(|v| (i, v)).or(e.rename.take());
                    continue;
                }
                let resp = ui.interact(l.with_max_x(l.center().x + 10.0), id.with(i), egui::Sense::click());
                let n = text.clone();
                resp.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::ListBoxOption, true, on, &n));
                if on || ui.rect_contains_pointer(l) {
                    ui.painter().rect_filled(l, theme::ROUND, if on { theme::ACCENT.gamma_multiply(0.7) } else { Color32::from_white_alpha(12) });
                }
                let mut x = l.left() + 6.0;
                if let Some(ic) = icon {
                    ic.paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, l.center().y), vec2(14.0, 14.0)), theme::TEXT);
                    x += 20.0;
                }
                let g = fields::cut(ui.painter(), text, theme::font(), theme::TEXT, l.width() * 0.62 - (x - l.left()));
                ui.painter().galley(pos2(x, l.center().y - g.size().y / 2.0), g, theme::TEXT);
                row(ui, i, l.with_min_x(l.left() + l.width() * 0.62));
                if resp.clicked() {
                    e.pick = Some(i);
                }
                if resp.double_clicked() && rename {
                    ui.data_mut(|d| {
                        d.insert_temp(edit, i);
                        d.insert_temp(edit.with("new"), true);
                    });
                }
            }
        });
    });
    ui.add_space(2.0);
    e
}

// ---------------------------------------------------------------- node trees

pub fn socket_color(k: SocketKind) -> Color32 {
    match k {
        SocketKind::Float => Color32::from_rgb(0xa1, 0xa1, 0xa1),
        SocketKind::Int => Color32::from_rgb(0x59, 0x8c, 0x5c),
        SocketKind::Bool => Color32::from_rgb(0xcc, 0xa6, 0xd6),
        SocketKind::Vector => Color32::from_rgb(0x63, 0x63, 0xc7),
        SocketKind::Color => Color32::from_rgb(0xc7, 0xc7, 0x29),
        SocketKind::Shader => Color32::from_rgb(0x63, 0xc7, 0x63),
    }
}
/// The settings of a node and everything plugged into it, as in the material tab. `owner` is what
/// node operators call the tree ("world", or the material's name).
pub fn node_inputs(ui: &mut Ui, app: &mut App, t: Target, owner: &str, tree: &NodeTree, node: &str, depth: usize) {
    let Some(n) = tree.nodes.get(node) else { return };
    let def = n.def();
    let base = format!("node_tree.nodes[{}]", genga_core::props::quote(node));
    for p in &def.props {
        let label = meta::title(&p.name);
        let path = format!("{base}.{}", p.name);
        match &p.kind {
            PropKind::Enum(o) => {
                let options = o.iter().map(|v| (v.clone(), meta::title(v))).collect();
                widgets::prop_with(ui, app, t, &path, &label, &Spec { what: What::Choice { options, row: false }, ..Default::default() });
            }
            PropKind::Image => {
                widgets::prop_with(ui, app, t, &path, &label, &Spec { what: What::Ref(Kind::Image, None), ..Default::default() });
                // the picture's own colour space decides whether a normal map works: keep it at hand
                let name = app.block(t.kind, t.name).and_then(|b| lookup(&b, &path).and_then(|v| v.as_str().map(String::from)));
                if let Some(n) = name.filter(|n| app.session.doc.images.contains_key(n)) {
                    let i = Target { kind: Kind::Image, name: &n };
                    widgets::prop(ui, app, i, "colorspace", "Color Space");
                    if app.session.doc.images[&n].frame_duration > 1 {
                        rows(ui, app, i, "", "frame_start Start Frame\nframe_duration Frames");
                    }
                }
            }
            PropKind::Ramp => ramp(ui, app, t, &path),
            PropKind::Curves => {
                widgets::note(ui, "Edit the curves in the Shader Editor.");
            }
            _ => drop(widgets::prop(ui, app, t, &path, &label)),
        }
    }
    // "Coat Weight", "Coat Roughness"... fold into one section "Coat"
    let first = |s: &str| if s.starts_with("Thin Film") { "Thin Film".into() } else { s.split(' ').next().unwrap_or("").to_string() };
    let mut i = 0;
    while i < def.inputs.len() {
        let g = first(&def.inputs[i].name);
        let mut end = i + 1;
        while end < def.inputs.len() && first(&def.inputs[end].name) == g {
            end += 1;
        }
        if end - i >= 3 || end - i == 2 && ["Emission", "Thin Film", "Specular"].contains(&&*g) {
            let used = ["Emission", "Specular"].contains(&&*g) || def.inputs[i..end].iter().any(|s| tree.input_link(node, &s.name).is_some());
            let salt = ("node-group", &def.kind, &g);
            widgets::section_with(ui, salt, &g, None, used, |_, _| {}, |ui| {
                for s in &def.inputs[i..end] {
                    let label = s.name.strip_prefix(&g).unwrap_or(&s.name).trim();
                    input(ui, app, t, owner, tree, node, &s.name, label, depth);
                }
            });
        } else {
            for s in &def.inputs[i..end] {
                input(ui, app, t, owner, tree, node, &s.name, &s.name, depth);
            }
        }
        i = end;
    }
}
#[expect(clippy::too_many_arguments)]
fn input(ui: &mut Ui, app: &mut App, t: Target, owner: &str, tree: &NodeTree, node: &str, socket: &str, label: &str, depth: usize) {
    let Some(s) = tree.nodes.get(node).and_then(|n| n.def().input(socket)) else { return };
    let link = tree.input_link(node, socket).cloned();
    let color = socket_color(s.kind);
    if !widgets::found(ui, label, socket) {
        // what hangs on it may still match
        if let Some(l) = link.filter(|_| depth < 8) {
            node_inputs(ui, app, t, owner, tree, &l.from_node, depth + 1);
        }
        return;
    }
    let dot = if link.is_none() && s.default.is_some() {
        let path = format!("node_tree.nodes[{}].inputs[{}]", genga_core::props::quote(node), genga_core::props::quote(socket));
        widgets::prop_socket(ui, app, t, &path, label, &meta::socket_spec(s), color)
    } else {
        let (l, v, _) = widgets::columns(ui, false);
        let dot = widgets::socket_dot(ui, l, label, color, link.is_some(), (node, socket));
        let text = link.as_ref().map_or(if s.kind == SocketKind::Shader { "None".to_string() } else { "Default".into() }, |l| l.from_node.clone());
        let id = dot.id.with("box");
        let resp = ui.interact(v, id, egui::Sense::click());
        let n = format!("{label} Link");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ComboBox, true, &n));
        fields::drop_box(ui, v, &resp, link.as_ref().map(|_| Icon::Nodes), &text, None);
        dot.union(resp)
    };
    let mut act: Option<(&str, Value)> = None;
    egui::Popup::menu(&dot).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(l) = &link {
            if menu_item(ui, Some(Icon::Unlink), "Disconnect", "").clicked() {
                act = Some(("node.unlink", json!({ "owner": owner, "node": node, "input": socket })));
            }
            if menu_item(ui, Some(Icon::Trash), "Remove Node", "").clicked() {
                act = Some(("node.remove", json!({ "owner": owner, "nodes": l.from_node })));
            }
            menu_line(ui);
        }
        ui.horizontal_top(|ui| {
            for (title, kinds) in node_menu(s.kind) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_width(150.0);
                    menu_title(ui, title);
                    for k in kinds {
                        let Ok(d) = node_def(k) else { continue };
                        // the output that fits best: same kind, else the first
                        let out = d.outputs.iter().find(|o| o.kind == s.kind).or(d.outputs.first());
                        let Some(out) = out else { continue };
                        if menu_item(ui, None, &d.label, "").clicked() {
                            act = Some(("node.add", json!({ "owner": owner, "type": k, "to": [out.name, node, socket] })));
                        }
                    }
                });
            }
        });
    });
    if let Some((op, p)) = act {
        app.run(op, p);
    }
    if let Some(l) = link.filter(|l| depth < 8 && tree.nodes.contains_key(&l.from_node)) {
        let title = tree.nodes[&l.from_node].def().label.clone();
        widgets::section_with(ui, ("linked", owner, node, socket), &title, None, true, |_, _| {}, |ui| node_inputs(ui, app, t, owner, tree, &l.from_node, depth + 1));
    }
}
/// What can be plugged in, in columns.
fn node_menu(k: SocketKind) -> Vec<(&'static str, Vec<&'static str>)> {
    let of = |c: &str| node_defs().values().filter(|d| d.category == c).map(|d| &*d.kind).collect::<Vec<_>>();
    match k {
        SocketKind::Shader => vec![("Shader", of("shader"))],
        SocketKind::Vector => vec![("Vector", of("vector")), ("Input", of("input"))],
        _ => vec![("Texture", of("texture")), ("Color", of("color")), ("Converter", of("converter")), ("Input", of("input"))],
    }
}
/// A colour ramp: stops on a strip; click to choose, drag to move, double-click to add.
pub fn ramp(ui: &mut Ui, app: &mut App, t: Target, path: &str) {
    let Some(b) = app.block(t.kind, t.name) else { return };
    let Some(v) = lookup(&b, path).cloned() else { return };
    let mut stops: Vec<(f32, [f32; 4])> = v["elements"].as_array().into_iter().flatten().map(|e| {
        let c: Vec<f32> = e["color"].as_array().into_iter().flatten().map(|x| x.as_f64().unwrap_or(1.0) as f32).collect();
        (e["position"].as_f64().unwrap_or(0.0) as f32, [0, 1, 2, 3].map(|i| c.get(i).copied().unwrap_or(1.0)))
    }).collect();
    let mode = v["interpolation"].as_str().unwrap_or("LINEAR").to_string();
    let id = egui::Id::unique(("ramp", t.kind, t.name, path)).with(ui.scope_id());
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 38.0));
    let bar = Rect::from_min_max(r.min + vec2(7.0, 2.0), pos2(r.right() - 7.0, r.top() + 22.0));
    let steps = (bar.width() as usize / 2).max(2);
    for i in 0..steps {
        let x = i as f32 / (steps - 1) as f32;
        let c = ramp_at(&stops, x, &mode);
        let w = bar.width() / steps as f32;
        ui.painter().rect_filled(Rect::from_min_size(pos2(bar.left() + w * i as f32, bar.top()), vec2(w + 0.6, bar.height())), 0.0, theme::show_color([c[0], c[1], c[2]]));
    }
    let mut at: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0).min(stops.len().saturating_sub(1));
    let mut changed = false;
    let back = ui.interact(bar, id.with("bar"), egui::Sense::click());
    back.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Slider, true, "Color Ramp"));
    if let (true, Some(p)) = (back.double_clicked(), back.interact_pointer_pos()) {
        let x = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        stops.push((x, ramp_at(&stops, x, &mode)));
        at = stops.len() - 1;
        changed = true;
    }
    for i in 0..stops.len() {
        let x = bar.left() + bar.width() * stops[i].0;
        let h = Rect::from_center_size(pos2(x, bar.bottom() + 6.0), vec2(11.0, 13.0));
        let s = ui.interact(h.expand(1.0), id.with(("stop", i)), egui::Sense::click_and_drag());
        let n = format!("Color Stop {}", i + 1);
        s.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &n));
        let c = stops[i].1;
        ui.painter().rect(h, 2.0, theme::show_color([c[0], c[1], c[2]]), egui::Stroke::new(if i == at { 2.0 } else { 1.0 }, if i == at { Color32::WHITE } else { Color32::from_gray(0x90) }), egui::StrokeKind::Outside);
        if s.clicked() || s.drag_started() {
            at = i;
        }
        if s.dragged() {
            stops[i].0 = (stops[i].0 + s.drag_delta().x / bar.width()).clamp(0.0, 1.0);
            changed = true;
        }
    }
    let modes: Vec<(String, String)> = ["LINEAR", "EASE", "CONSTANT"].iter().map(|m| (m.to_string(), meta::title(m))).collect();
    let mut new_mode = None;
    ui.horizontal(|ui| {
        if widgets::icon_button(ui, Icon::Plus, "Add Color Stop").clicked() {
            let x = stops.get(at).map_or(0.5, |s| if s.0 > 0.5 { s.0 / 2.0 } else { (s.0 + 1.0) / 2.0 });
            stops.push((x, ramp_at(&stops, x, &mode)));
            at = stops.len() - 1;
            changed = true;
        }
        if widgets::icon_button(ui, Icon::Minus, "Remove Color Stop").clicked() && stops.len() > 1 {
            stops.remove(at);
            at = at.saturating_sub(1);
            changed = true;
        }
        let (_, r) = ui.allocate_space(vec2(ui.available_width(), theme::ROW));
        new_mode = fields::choice(ui, id.with("mode"), r, &mode, &modes, "Interpolation", None).value;
    });
    if let Some(s) = stops.get_mut(at) {
        let pos = Spec::parse("0..1 ~0..1", "");
        if let Some(x) = widgets::row(ui, "Position", |ui, r| fields::number(ui, id.with("pos"), r, s.0 as f64, &fields::Number::new("Stop Position", &pos))).value {
            s.0 = x as f32;
            changed = true;
        }
        if let Some(c) = widgets::row(ui, "Color", |ui, r| fields::color(ui, id.with("color"), r, s.1, true, "Stop Color", None, &|| widgets::palette(&app.session.doc))).value {
            s.1 = c;
            changed = true;
        }
    }
    if changed || new_mode.is_some() {
        let chosen = stops.get(at).copied();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        at = chosen.and_then(|c| stops.iter().position(|s| *s == c)).unwrap_or(0);
        let e: Vec<Value> = stops.iter().map(|s| json!({ "position": s.0, "color": s.1 })).collect();
        app.set_prop(t, path, json!({ "interpolation": new_mode.unwrap_or(mode), "elements": e }), "Change Color Ramp");
    }
    ui.data_mut(|d| d.insert_temp(id, at));
}
fn ramp_at(stops: &[(f32, [f32; 4])], x: f32, mode: &str) -> [f32; 4] {
    let before = stops.iter().filter(|s| s.0 <= x).max_by(|a, b| a.0.total_cmp(&b.0));
    let after = stops.iter().filter(|s| s.0 > x).min_by(|a, b| a.0.total_cmp(&b.0));
    match (before, after) {
        (Some(a), Some(b)) if mode != "CONSTANT" => {
            let mut f = (x - a.0) / (b.0 - a.0).max(1e-6);
            if mode == "EASE" {
                f = f * f * (3.0 - 2.0 * f);
            }
            [0, 1, 2, 3].map(|i| a.1[i] + (b.1[i] - a.1[i]) * f)
        }
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        _ => [0.0, 0.0, 0.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_are_read() {
        assert_eq!(split_path("inputs[\"Base Color\"].x Color"), ("inputs[\"Base Color\"].x", "Color"));
        assert_eq!(split_cond("a.b Some Label ?x=1|2"), ("a.b Some Label", Some("x=1|2")));
        let app = App::new(genga_ops::Session::new());
        let t = Target { kind: Kind::Object, name: "Cube" };
        assert!(holds(&app, t, "", "type=MESH|CURVE") && holds(&app, t, "", "!hide_render") && !holds(&app, t, "", "parent"));
        assert_eq!(ramp_at(&[(0.0, [0.0; 4]), (1.0, [1.0; 4])], 0.25, "LINEAR")[0], 0.25);
    }
}
