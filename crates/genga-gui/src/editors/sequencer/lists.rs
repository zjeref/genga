//! The list of subtitles, and the settings of the active strip.

use super::*;

/// All subtitles in order of time. Returns the strip that was clicked.
pub fn subtitles(ui: &mut Ui, app: &mut App, active: Option<usize>, filter: &mut String, scroll: bool, r: Rect) -> Option<Picked> {
    let mut out = None;
    ui.painter().rect_filled(r, 0.0, theme::PANEL);
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("subtitles").max_rect(r.shrink2(vec2(8.0, 6.0))));
    ui.set_clip_rect(r);
    let d = app.session.doc.clone();
    let fps = d.scene.fps.max(0.001);
    let mut list: Vec<(usize, &Strip, &TextStrip)> = d.scene.strips.iter().enumerate().filter_map(|(i, s)| if let StripKind::Text(t) = &s.kind { (t.style == TextStyle::Subtitle).then_some((i, s, t)) } else { None }).collect();
    list.sort_by(|a, b| a.1.frame_start.total_cmp(&b.1.frame_start));
    let all = list.len();
    let low = filter.to_lowercase();
    list.retain(|l| low.is_empty() || l.2.text.to_lowercase().contains(&low) || l.2.speaker.to_lowercase().contains(&low));
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 100.0).max(40.0);
        let (id, s) = ui.allocate_space(vec2(w, theme::ROW));
        // in its own place, or it moves the buttons
        let mut own = ui.new_child(egui::UiBuilder::new().max_rect(s));
        fields::search(&mut own, id, s, filter, &format!("{all} subtitles"));
        if widgets::icon_button(ui, Icon::Plus, "Add a subtitle at the playhead").clicked() {
            out = Some(Picked::Add);
        }
        if widgets::icon_button(ui, Icon::Import, "Load subtitles from a file").clicked() {
            out = Some(Picked::Load);
        }
        if widgets::icon_button(ui, Icon::Export, "Save subtitles next to the document").clicked() {
            out = Some(Picked::Save);
        }
    });
    if list.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(if all == 0 { "No subtitles yet" } else { "No match" }).color(theme::TEXT_DIM)));
        return out;
    }
    const H: f32 = 50.0;
    let now = d.scene.frame_current;
    let mut area = egui::ScrollArea::vertical().auto_shrink(false);
    if let Some(n) = list.iter().position(|l| Some(l.0) == active).filter(|_| scroll) {
        area = area.vertical_scroll_offset((n as f32 * (H + 4.0) - ui.available_height() * 0.4).max(0.0));
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    area.show_rows(&mut ui, H, list.len(), |ui, rows| {
        for (i, s, t) in &list[rows] {
            let (_, r) = ui.allocate_space(vec2(ui.available_width(), H));
            let id = ui.scope_id().with(("subtitle", *i));
            let row = ui.interact(r, id, egui::Sense::click());
            row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Row, true, format!("Subtitle {}", t.text)));
            let on = active == Some(*i);
            ui.painter().rect_filled(r, 4.0, if on { theme::ACCENT.gamma_multiply(0.45) } else if live(s, now) { theme::WIDGET } else { theme::CARD });
            if row.clicked() {
                out = Some(Picked::Strip(*i));
            }
            let inner = r.shrink(4.0);
            let (times, words) = inner.split_left_right_at_x(inner.left() + 74.0);
            for (k, v) in [s.frame_start, s.frame_end].into_iter().enumerate() {
                let q = Rect::from_min_size(times.min + vec2(0.0, k as f32 * 22.0), vec2(70.0, 20.0));
                let name = if k == 0 { "Start" } else { "End" };
                if let Some(v) = ui.push_id((*i, k), |ui| num_at(ui, q, name, (v / fps) as f64, "0.. s /0.02 .2")).inner {
                    let f = (v as f32 * fps).round();
                    app.edit("Subtitle Time", |d| {
                        let s = &mut d.scene_mut().strips[*i];
                        if k == 0 { s.frame_start = f.min(s.frame_end - 1.0) } else { s.frame_end = f.max(s.frame_start + 1.0) }
                    });
                }
            }
            let mut text = t.text.clone();
            let e = ui.put(words, egui::TextEdit::multiline(&mut text).id(id.with("text")).font(canvas::font(12.0)).desired_rows(2).margin(egui::Margin::symmetric(5, 3)));
            if e.gained_focus() {
                out = Some(Picked::Strip(*i));
            }
            if e.changed() {
                app.edit("Subtitle Text", |d| {
                    if let StripKind::Text(t) = &mut d.scene_mut().strips[*i].kind {
                        t.text = text;
                    }
                });
            }
        }
    });
    out
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    Strip(usize),
    Add,
    Load,
    Save,
}

const EFFECTS: &[(&str, &str)] = &[("FOCUS_LINES", "Focus Lines"), ("SPEED_LINES", "Speed Lines"), ("IMPACT_FRAME", "Impact Frame"), ("FLASH", "Flash"), ("SHAKE", "Shake"), ("ZOOM_BLUR", "Zoom Blur"), ("OLD_FILM", "Old Film"), ("GLITCH", "Glitch"), ("LETTERBOX", "Letterbox")];
pub fn effect_label(e: ScreenEffect) -> &'static str {
    let v = json!(e);
    EFFECTS.iter().find(|x| v == x.0).map_or("Effect", |x| x.1)
}
pub fn effects() -> impl Iterator<Item = (ScreenEffect, &'static str)> {
    EFFECTS.iter().map(|e| (serde_json::from_value(json!(e.0)).expect("effect name"), e.1))
}

/// Everything about the active strip. With Alt the change goes to all selected ones of its kind.
pub fn panel(ui: &mut Ui, app: &mut App, active: usize, selected: &HashSet<usize>) {
    let Some(old) = app.session.doc.scene.strips.get(active).cloned() else { return };
    let fps = app.session.doc.scene.fps.max(0.001);
    let mut s = old.clone();
    let set = |x: &mut f32, v: Option<f64>| v.into_iter().for_each(|v| *x = v as f32);
    widgets::section(ui, "Strip", true, |ui| {
        text_row(ui, "Name", &s.name, "").into_iter().filter(|n| !n.is_empty()).for_each(|n| s.name = n);
        num_row(ui, "Channel", s.channel as f64, "1..64 .0").into_iter().for_each(|v| s.channel = v as u32);
        let length = s.frame_end - s.frame_start;
        if let Some(v) = num_row(ui, "Start", s.frame_start as f64, "fr /0.2") {
            let v = v as f32;
            (s.frame_start, s.frame_end) = (v, v + length);
        }
        num_row(ui, "Length", length as f64, "1.. fr /0.2").into_iter().for_each(|v| s.frame_end = s.frame_start + v as f32);
        num_row(ui, "End", s.frame_end as f64, "fr /0.2").into_iter().for_each(|v| s.frame_end = (v as f32).max(s.frame_start + 1.0));
        widgets::info_row(ui, "", &format!("{} – {}", clock(s.frame_start, fps), clock(s.frame_end, fps)));
        let v = num_row(ui, "Fade In", s.fade_in as f64, "0.. fr /0.1");
        set(&mut s.fade_in, v);
        let v = num_row(ui, "Fade Out", s.fade_out as f64, "0.. fr /0.1");
        set(&mut s.fade_out, v);
        check_row(ui, "Muted", s.mute).into_iter().for_each(|v| s.mute = v);
        let room = s.frame_end - s.frame_start;
        s.fade_in = s.fade_in.clamp(0.0, room);
        s.fade_out = s.fade_out.clamp(0.0, room - s.fade_in);
    });
    let names = |app: &App, k: Kind| app.session.doc.names(k).iter().map(|n| n.to_string()).collect::<Vec<_>>();
    match &mut s.kind {
        StripKind::Sound { sound, volume, pan, offset, pitch, repeat, duck, speech } => {
            widgets::section(ui, "Sound", true, |ui| {
                let list = names(app, Kind::Sound);
                widgets::row(ui, "File", |ui, r| if let Some(Some(n)) = widgets::pick(ui, ui.scope_id().with("sound"), r, Icon::Sound, Some(sound), "Sound", &list, None) { *sound = n });
                match wave::wave(ui.ctx(), &app.session.doc, sound) {
                    wave::State::Ready(w) => widgets::info_row(ui, "", &format!("{:.2} s long", w.seconds)),
                    wave::State::Loading => widgets::info_row(ui, "", "Loading…"),
                    wave::State::Failed(e) => widgets::note(ui, &e),
                }
                set(volume, num_row(ui, "Volume", *volume as f64, "0..8 ~0..2 % .0"));
                set(pan, num_row(ui, "Pan", *pan as f64, "-1..1 ~-1..1 .2"));
                set(pitch, num_row(ui, "Pitch", *pitch as f64, "0.1..8 /0.005 .2"));
                set(offset, num_row(ui, "Skip", *offset as f64, "0.. s /0.02 .2"));
                check_row(ui, "Repeat", *repeat).into_iter().for_each(|v| *repeat = v);
                check_row(ui, "Is Speech", *speech).into_iter().for_each(|v| *speech = v);
                set(duck, num_row(ui, "Lower for Speech", *duck as f64, "0..1 ~0..1 % .0"));
            });
        }
        StripKind::Text(t) => {
            widgets::section(ui, "Text", true, |ui| {
                ui.add(egui::TextEdit::multiline(&mut t.text).desired_width(f32::INFINITY).desired_rows(3));
                text_row(ui, "Speaker", &t.speaker, "").into_iter().for_each(|v| t.speaker = v);
                if let Some(v) = choice_row(ui, "Style", json!(t.style).as_str().unwrap_or(""), &[("SUBTITLE", "Subtitle"), ("TITLE", "Title"), ("LOWER_THIRD", "Lower Third"), ("CAPTION", "Caption")]) {
                    t.style = serde_json::from_value(json!(v)).unwrap_or_default();
                }
                let list = genga_fonts::families();
                widgets::row(ui, "Font", |ui, r| if let Some(n) = widgets::pick(ui, ui.scope_id().with("font"), r, Icon::Font, t.font.as_deref(), "Font", &list, None) { t.font = n });
                let v = num_row(ui, "Size", t.size as f64, "0.005..1 ~0.02..0.3 % .1");
                set(&mut t.size, v);
                color_row(ui, app, "Color", t.color, true).into_iter().for_each(|c| t.color = c);
                let v = num_row(ui, "Outline", t.outline as f64, "0..1 ~0..0.3 % .0");
                set(&mut t.outline, v);
                color_row(ui, app, "Outline Color", t.outline_color, true).into_iter().for_each(|c| t.outline_color = c);
                color_row(ui, app, "Box", t.box_color, true).into_iter().for_each(|c| t.box_color = c);
                let v = num_row(ui, "Typewriter", t.typewriter as f64, "0.. fr /0.1");
                set(&mut t.typewriter, v);
                let own = t.location.is_some();
                if let Some(v) = check_row(ui, "Own Position", own) {
                    t.location = v.then(|| preview::place(t.style));
                }
                if let Some(l) = &mut t.location {
                    let v = num_row(ui, "X", l[0] as f64, "~0..1 .3");
                    set(&mut l[0], v);
                    let v = num_row(ui, "Y", l[1] as f64, "~0..1 .3");
                    set(&mut l[1], v);
                }
            });
        }
        StripKind::Image { image, location, scale, opacity } => {
            widgets::section(ui, "Picture", true, |ui| {
                let list = names(app, Kind::Image);
                widgets::row(ui, "Image", |ui, r| if let Some(Some(n)) = widgets::pick(ui, ui.scope_id().with("image"), r, Icon::Image, Some(image), "Image", &list, None) { *image = n });
                let v = num_row(ui, "X", location[0] as f64, "~0..1 .3");
                set(&mut location[0], v);
                let v = num_row(ui, "Y", location[1] as f64, "~0..1 .3");
                set(&mut location[1], v);
                set(scale, num_row(ui, "Height", *scale as f64, "0.. ~0..1 % .1"));
                set(opacity, num_row(ui, "Opacity", *opacity as f64, "0..1 ~0..1 % .0"));
            });
        }
        StripKind::Movie { filepath, offset, opacity } => {
            widgets::section(ui, "Movie", true, |ui| {
                text_row(ui, "File", filepath, "").into_iter().for_each(|v| *filepath = v);
                set(offset, num_row(ui, "Skip", *offset as f64, "0.. s /0.02 .2"));
                set(opacity, num_row(ui, "Opacity", *opacity as f64, "0..1 ~0..1 % .0"));
            });
        }
        StripKind::Scene { filepath, scene_frame_start } => {
            widgets::section(ui, "Shot From Another Document", true, |ui| {
                text_row(ui, "File", filepath, "").into_iter().for_each(|v| *filepath = v);
                set(scene_frame_start, num_row(ui, "First Frame", *scene_frame_start as f64, "fr /0.2"));
            });
        }
        StripKind::Color { color, opacity } => {
            widgets::section(ui, "Color", true, |ui| {
                color_row(ui, app, "Color", *color, true).into_iter().for_each(|c| *color = c);
                set(opacity, num_row(ui, "Opacity", *opacity as f64, "0..1 ~0..1 % .0"));
            });
        }
        StripKind::Effect { effect, strength, color, center, seed, step } => {
            widgets::section(ui, "Effect", true, |ui| {
                if let Some(v) = choice_row(ui, "Effect", json!(effect).as_str().unwrap_or(""), EFFECTS) {
                    *effect = serde_json::from_value(json!(v)).unwrap_or(*effect);
                }
                set(strength, num_row(ui, "Strength", *strength as f64, "0..4 ~0..1 .2"));
                color_row(ui, app, "Color", *color, true).into_iter().for_each(|c| *color = c);
                let v = num_row(ui, "Center X", center[0] as f64, "~0..1 .2");
                set(&mut center[0], v);
                let v = num_row(ui, "Center Y", center[1] as f64, "~0..1 .2");
                set(&mut center[1], v);
                num_row(ui, "Hold", *step as f64, "1..24 fr .0").into_iter().for_each(|v| *step = v.max(1.0) as u32);
                num_row(ui, "Variation", *seed as f64, "0..99999 .0").into_iter().for_each(|v| *seed = v as u32);
            });
        }
    }
    if s == old {
        return;
    }
    // only what changed, as JSON, so that it can go to the others as well
    let (a, b) = (json!(old), json!(s));
    let changed: Vec<(String, Value)> = b.as_object().into_iter().flatten().filter(|(k, v)| a[&**k] != **v).map(|(k, v)| (k.clone(), v.clone())).collect();
    let all = ui.input(|i| i.modifiers.alt);
    app.edit("Change Strip", |d| {
        let list = &mut d.scene_mut().strips;
        let n = list.len();
        for i in selected.iter().copied().filter(|i| all && *i != active && *i < n) {
            let mut v = json!(list[i]);
            if v["type"] == a["type"] {
                changed.iter().filter(|c| !["name", "frame_start", "frame_end", "text"].contains(&&*c.0)).for_each(|(k, x)| v[k] = x.clone());
                list[i] = serde_json::from_value(v).unwrap_or_else(|_| list[i].clone());
            }
        }
        list[active] = s;
    });
}
/// 1:02.50
pub fn clock(f: f32, fps: f32) -> String {
    let t = f / fps;
    let a = t.abs();
    format!("{}{}:{:05.2}", if t < 0.0 { "−" } else { "" }, (a / 60.0) as u32, a % 60.0)
}
