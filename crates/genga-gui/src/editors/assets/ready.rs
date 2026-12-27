//! Ready-made things: every recipe with its picture. One click puts it into the scene and on the table. Of a
//! building kit all pieces are made, and a room that shows them.

use super::*;
use crate::making::pieces;
use genga_ops::domains::recipe::Recipe;

#[derive(Default)]
pub struct Ready {
    find: String,
    /// the pictures of what grows
    nature: HashMap<&'static str, TextureHandle>,
}
impl Assets {
    pub(super) fn ready(&mut self, ui: &mut Ui, app: &mut App, r: Rect) {
        let r = r.shrink2(vec2(16.0, 12.0));
        let s = Rect::from_min_size(r.min, vec2(r.width().min(320.0), 24.0));
        fields::search(ui, Id::unique("assets-find"), s, &mut self.ready.find, "Search");
        // what is going on with a kit: the step it is at, that it is being stopped, or why it did not work
        let after = |x: f32| Rect::from_min_size(pos2(x, s.top()), vec2((r.right() - x).max(40.0), s.height()));
        let line = |ui: &mut Ui, at: Rect, text: &str, color: Color32| {
            ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate()));
        };
        if let Some((job, kit, stopping, texture)) = app.makings.kit.as_ref().map(|k| (k.job, k.recipe.recipe.clone(), k.stopping, k.texture)) {
            let (done, now) = app.agent.jobs.iter().find(|j| j.job == job).map(|j| (j.done, j.now.clone())).unwrap_or_default();
            let mut x = s.right() + 16.0;
            if stopping {
                line(ui, after(x), &format!("Stopping the {kit}. It ends after the step it is in"), theme::TEXT);
            } else {
                let stop = Rect::from_min_size(pos2(x, s.top()), vec2(74.0, s.height()));
                if fields::button_at(ui, Id::unique("assets-stop-kit"), stop, Some(Icon::Stop), "Stop", false, 5.0.into()).clicked() {
                    app.stop_agent_job(job);
                }
                x = stop.right() + 12.0;
                let now = if now.is_empty() { String::new() } else { format!(" ({now})") };
                let long = if texture <= 512 { "It takes about 20 seconds, and you" } else { "You" };
                line(ui, after(x), &format!("Making the {kit}, {:.0} %{now}. {long} can go on working", done * 100.0), theme::TEXT);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        } else if let Some(why) = &app.makings.kit_failed {
            line(ui, after(s.right() + 16.0), why, theme::WARNING);
        } else if let Some(g) = &self.grows {
            line(ui, after(s.right() + 16.0), &format!("Making: {}, {:.0} %", g.name, g.work.now().0 * 100.0), theme::TEXT);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        let find: Vec<String> = self.ready.find.to_lowercase().split_whitespace().map(String::from).collect();
        let all = app.past.library().1.clone();
        let grown: Vec<&nature::Kind> = nature::KINDS.iter().filter(|k| k.found(&find)).collect();
        let list: Vec<_> = all.iter().filter(|(r, own)| *own || !nature::OLDER.contains(&&*r.recipe)).filter(|(r, _)| {
            let t = format!("{} {} {}", r.recipe, r.about, r.tags.join(" ")).to_lowercase();
            find.iter().all(|w| t.contains(w.as_str()))
        }).collect();
        let mut c = ui.new_child(egui::UiBuilder::new().scope_id(Id::unique("assets-ready")).max_rect(r.with_min_y(s.bottom() + 12.0)));
        let (mut chosen, mut nature) = (None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(&mut c, |ui| {
            if list.is_empty() && grown.is_empty() {
                widgets::note(ui, "Nothing with this name. \"New\" makes it from a picture or a few words.");
            }
            let gap = 10.0;
            let columns = ((ui.available_width() + gap) / (136.0 + gap)).floor().max(2.0);
            let w = ((ui.available_width() + gap) / columns - gap).floor();
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            // building kits first
            let (kits, things): (Vec<_>, Vec<_>) = list.iter().copied().partition(|(r, _)| pieces(r).is_some());
            let two = [kits.is_empty(), grown.is_empty(), things.is_empty()].iter().filter(|e| !**e).count() > 1;
            let head = |ui: &mut Ui, title: &str| {
                if two {
                    ui.label(egui::RichText::new(title).font(theme::bold(theme::TEXT_SIZE)).color(Color32::WHITE));
                }
            };
            for (group, title) in [(kits, "Kits"), (things, "Things")] {
                // what grows stands between them
                if title == "Things" && !grown.is_empty() {
                    head(ui, "Nature");
                    for line in grown.chunks(columns as usize) {
                        ui.horizontal(|ui| {
                            for k in line {
                                let ctx = ui.ctx().clone();
                                let picture = || self.ready.nature.get(k.name).cloned().or_else(|| {
                                    let t = k.texture(&ctx)?;
                                    self.ready.nature.insert(k.name, t.clone());
                                    Some(t)
                                });
                                if tile(ui, k.name, &k.about(), w, picture) {
                                    nature = Some(*k);
                                }
                            }
                        });
                    }
                }
                if !group.is_empty() {
                    head(ui, title);
                }
                for line in group.chunks(columns as usize) {
                    ui.horizontal(|ui| {
                        for (recipe, own) in line {
                            if tile(ui, &recipe.recipe, &recipe.about, w, || app.thumb(recipe, *own)) {
                                chosen = Some(recipe.clone());
                            }
                        }
                    });
                }
            }
        });
        if let Some(k) = nature {
            let at = app.session.doc.scene.cursor_location;
            self.grow(app, k.op, k.params(json!([at.x, at.y, at.z])), None);
        }
        if let Some(r) = chosen {
            if pieces(&r).is_some() {
                if app.makings.kit.is_none() {
                    // small textures for a first look
                    app.make_kit(Recipe::clone(&r), 512);
                }
                return;
            }
            let n = r.recipe.clone();
            let at = app.session.doc.scene.cursor_location;
            match app.bring("recipe.run", json!({ "name": n, "location": at }), "You") {
                Ok(v) => {
                    if let Some(o) = v["objects"][0]["name"].as_str() {
                        let mut t = table::Table::of_scene(o.into());
                        // it looks like its picture, here and in a game, when it is one mesh with textures
                        t.ready = true;
                        t.raw = app.has_op("asset.finish").then(|| app.session.revision());
                        self.put(t);
                        self.face = Face::Table;
                    }
                }
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            }
        }
    }
}
/// A picture with its name below. Was it clicked?
fn tile(ui: &mut Ui, name: &str, about: &str, w: f32, picture: impl FnOnce() -> Option<TextureHandle>) -> bool {
    let (id, r) = ui.allocate_space(vec2(w, (w * 0.75).round() + 20.0));
    if !ui.is_rect_visible(r) {
        return false;
    }
    let resp = ui.interact(r, id.with(name), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let pic = r.with_max_y(r.bottom() - 20.0);
    match picture() {
        Some(t) => paint_filled(ui, &t, pic),
        None => {
            ui.painter().rect_filled(pic, 5.0, theme::WELL);
        }
    }
    if resp.hovered() {
        ui.painter().rect_stroke(pic, 5.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
    }
    let g = fields::cut(ui.painter(), name, theme::font(), theme::TEXT, w);
    ui.painter().galley(pos2(r.left() + 2.0, pic.bottom() + 4.0), g, theme::TEXT);
    resp.on_hover_text(about).clicked()
}
/// The whole rectangle, what is too much is cut away.
fn paint_filled(ui: &Ui, t: &TextureHandle, r: Rect) {
    let s = t.resolution_vec2();
    let k = (r.width() / s.x).max(r.height() / s.y);
    let cut = (vec2(1.0, 1.0) - r.size() / (s * k)) / 2.0;
    egui::Image::new(t).uv(Rect::from_min_max(pos2(cut.x, cut.y), pos2(1.0 - cut.x, 1.0 - cut.y))).corner_radius(5.0).paint_at(ui, r);
}
