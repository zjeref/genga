//! The sculpt panel's patterns, layers, levels and face groups.

use super::{panels::{check, value}, *};
use crate::{calc::Unit, icons::Icon as I, meta, theme, widgets::{self as w, Target}};
use egui::{Color32, ColorImage, Id, Role, Sense, Stroke, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2};
use genga_geo::sculpt::{self, Kind, Lay, PATTERNS, Pattern};

const COLUMNS: usize = 6;

/// "bullet_hole" -> "Bullet Hole"
fn title(name: &str) -> String {
    name.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}
/// A pattern as if lit from the upper left. Drawn when it is first needed, one in each frame.
fn thumbnail(ui: &Ui, name: &str, drawn: &mut bool) -> Option<TextureHandle> {
    let id = Id::unique(("pattern picture", name));
    if let Some(t) = ui.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(t);
    }
    if std::mem::replace(drawn, true) {
        ui.ctx().request_repaint();
        return None;
    }
    const N: usize = 72;
    let p = Pattern::named(name).ok()?.0;
    // seen close, or fine grain would be a grey haze
    let part = if p.at(0.0, 0.0) == 0.0 && p.at(0.5, 0.02) == 0.0 { 1.0 } else { 0.5 };
    let pixels = (0..N * N).map(|i| {
        let h = |dx: f32, dy: f32| p.at(((i % N) as f32 + 0.5 + dx) / N as f32 * part, 1.0 - ((i / N) as f32 + 0.5 + dy) / N as f32 * part);
        let (x, y) = ((h(1.0, 0.0) - h(-1.0, 0.0)) * 2.5, (h(0.0, 1.0) - h(0.0, -1.0)) * 2.5);
        Color32::from_gray((((0.62 + (x + y) * 0.45) / (1.0 + x * x + y * y).sqrt()).clamp(0.0, 1.0) * 255.0) as u8)
    }).collect();
    let t = ui.ctx().load_texture(format!("pattern {name}"), ColorImage::new([N, N], pixels), TextureOptions::LINEAR);
    ui.data_mut(|d| d.insert_temp(id, t.clone()));
    ui.ctx().request_repaint();
    Some(t)
}

impl Viewport {
    /// Take a pattern for the brush: a built-in one or a picture of the document.
    pub fn take_pattern(&mut self, app: &mut App, name: Option<&str>) {
        let b = &mut self.brush;
        b.pattern = None;
        let Some(name) = name else { return };
        match genga_ops::domains::brush_pattern(&app.session.doc, name) {
            Ok((p, lay, k)) => {
                b.pattern = Some((name.into(), Arc::new(p), lay, k));
                // the same height everywhere, however often the hand passes
                if !b.kind.presses() || b.kind == Kind::Draw {
                    b.kind = Kind::Layer;
                }
            }
            Err(e) => app.say(app::MessageKind::Error, e.to_string()),
        }
    }
    pub(super) fn pattern_section(&mut self, ui: &mut Ui, app: &mut App) {
        w::section(ui, "Pattern", true, |ui| {
            let now = self.brush.pattern.as_ref().map(|p| p.0.clone());
            let cell = (ui.available_width() / COLUMNS as f32).floor();
            let (id, all) = ui.allocate_space(v2(ui.available_width(), cell * (PATTERNS.len() + 1).div_ceil(COLUMNS) as f32));
            let (mut take, mut drawn) = (None, false);
            for (i, (name, about)) in [("none", "a smooth brush")].into_iter().chain(PATTERNS.iter().map(|p| (p.0, p.3))).enumerate() {
                let r = Rect::from_min_size(pos2(all.left() + (i % COLUMNS) as f32 * cell, all.top() + (i / COLUMNS) as f32 * cell), v2(cell, cell)).shrink(1.5);
                let resp = ui.interact(r, id.with(i), Sense::click());
                let on = if i == 0 { now.is_none() } else { now.as_deref() == Some(name) };
                resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("Pattern {}", title(name))));
                if i == 0 {
                    ui.painter().rect_filled(r, 2.0, theme::WIDGET);
                    I::Close.paint(ui.painter(), Rect::from_center_size(r.center(), v2(14.0, 14.0)), theme::TEXT_DIM);
                } else if let Some(t) = thumbnail(ui, name, &mut drawn) {
                    ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                if on || resp.hovered() {
                    ui.painter().rect_stroke(r, 2.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { theme::ACCENT } else { theme::TEXT_DIM }), egui::StrokeKind::Inside);
                }
                if resp.on_hover_text(format!("{}: {about}", title(name))).clicked() {
                    take = Some((i > 0).then_some(name.to_string()));
                }
            }
            // any picture is a pattern too
            let images: Vec<String> = app.session.doc.images.keys().cloned().collect();
            if !images.is_empty() {
                let id = ui.scope_id().with("pattern image");
                let own = now.as_deref().filter(|n| images.iter().any(|i| i == n));
                if let Some(n) = w::row(ui, "Picture", |ui, r| w::pick(ui, id, r, I::Image, own, "Pattern Picture", &images, None)) {
                    take = Some(n);
                }
            }
            if let Some(n) = take {
                self.take_pattern(app, n.as_deref());
            }
            let Some((name, _, lay, _)) = self.brush.pattern.clone() else { return };
            if lay != Lay::Stamp {
                value(ui, "Size", &mut self.brush.pattern_size, 0.05..=10.0, Unit::None, 2);
            }
            value(ui, "Turn", &mut self.brush.roll, -180.0..=180.0, Unit::None, 0);
            w::note(ui, match lay {
                Lay::Stamp => "Click to print one. Hold the button to move it.",
                Lay::Along => "Draw a line: it runs along.",
                Lay::Surface => "Brush it on, or press it into the whole surface:",
            });
            if lay == Lay::Surface && w::wide_button(ui, None, "Whole Surface…").clicked() {
                let objects: Vec<&String> = app.session.doc.selection.active.iter().collect();
                app.open_form("mesh.emboss", json!({ "objects": objects, "pattern": name }));
            }
        });
    }
    pub(super) fn layer_sections(&mut self, ui: &mut Ui, app: &mut App) {
        let Some(name) = app.session.doc.selection.active.clone() else { return };
        let Ok(m) = app.session.doc.mesh_of(&name).cloned() else { return };
        w::section(ui, "Layers", !m.shape_keys.is_empty(), |ui| {
            let now = self.brush.layer.clone().filter(|l| m.shape_keys.iter().skip(1).any(|k| k.name == *l));
            if w::menu_item(ui, now.is_none().then_some(I::Check), "Base Shape", "").clicked() {
                self.brush.layer = None;
            }
            for k in m.shape_keys.iter().skip(1) {
                if w::menu_item(ui, (now.as_ref() == Some(&k.name)).then_some(I::Check), &k.name, "").clicked() {
                    self.brush.layer = Some(k.name.clone());
                }
                w::prop_with(ui, app, Target { kind: genga_core::Kind::Object, name: &name }, &format!("shape_keys[{}]", serde_json::to_string(&k.name).unwrap_or_default()), "Amount", &meta::Spec::parse("-1..2 ~0..1", ""));
            }
            if w::wide_button(ui, Some(I::Plus), "New Layer").clicked() {
                let n = genga_core::unique_name("Layer", |n| m.shape_keys.iter().any(|k| k.name == n));
                if app.run("mesh.shape_key", json!({ "object": name, "name": n, "action": "add", "value": 1 })).is_some() {
                    self.brush.layer = Some(n);
                }
            }
            if let Some(l) = now {
                if w::wide_button(ui, Some(I::Trash), "Remove Layer").clicked() {
                    app.run("mesh.shape_key", json!({ "object": name, "name": l, "action": "remove" }));
                }
            }
        });
        w::section(ui, "Levels", true, |ui| {
            let (at, n) = sculpt::level_of(&m);
            w::info_row(ui, "Level", &format!("{} of {n}", at + 1));
            w::info_row(ui, "Faces", &m.face_count().to_string());
            for (label, on, p) in [
                ("Rougher", at > 0, json!({ "object": name, "action": "go", "level": at.saturating_sub(1) })),
                ("Finer", at + 1 < n, json!({ "object": name, "action": "go", "level": at + 1 })),
                ("Add Finer Level", at + 1 == n, json!({ "object": name, "action": "add" })),
            ] {
                if on && w::wide_button(ui, None, label).clicked() {
                    app.run("mesh.levels", p);
                }
            }
        });
        w::section(ui, "Face Groups", sculpt::has_groups(&m), |ui| {
            if sculpt::has_groups(&m) {
                check(ui, "Show Colors", &mut self.brush.show_groups);
                check(ui, "Stay Inside Group", &mut self.brush.within);
            }
            for (label, by) in [("From Sharp Edges", "sharp"), ("From Separate Pieces", "pieces"), ("From Mask", "mask"), ("Clear", "clear")] {
                if (by != "clear" || sculpt::has_groups(&m)) && w::wide_button(ui, None, label).clicked() && app.run("mesh.face_groups", json!({ "object": name, "by": by })).is_some() {
                    self.brush.show_groups = true;
                }
            }
        });
    }
}
