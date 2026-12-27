//! Rendered pictures and the images of the document: zoom, pan, channels, passes, comparing.

use crate::{fields, icons::Icon, jobs::{SLOTS, Shot, time}, widgets::{button, commands, icon_button, icon_toggle, menu, menu_item, menu_line, menu_title, popover, right}, *};
use egui::{Color32, ColorImage, Id, Pos2, Rect, Role, Sense, Stroke, TextureHandle, Ui, WidgetInfo, pos2, vec2};
use genga_render::Frame;
use std::{collections::HashMap, sync::{Arc, Mutex}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pass {
    Picture,
    Color,
    Albedo,
    Normal,
    Depth,
    Motion,
    Objects,
    Materials,
}
const PASSES: [(Pass, &str); 8] = [(Pass::Picture, "Picture"), (Pass::Color, "Light (Ungraded)"), (Pass::Albedo, "Surface Color"), (Pass::Normal, "Normal"), (Pass::Depth, "Depth"), (Pass::Motion, "Motion"), (Pass::Objects, "Objects"), (Pass::Materials, "Materials")];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Channel {
    All,
    Red,
    Green,
    Blue,
    Alpha,
}
#[derive(Clone, PartialEq, Debug)]
enum Source {
    Render,
    /// an image of the document
    Block(String),
}
type Loaded = Arc<Mutex<Option<std::result::Result<Arc<image::RgbaImage>, String>>>>;

pub struct ImageEditor {
    source: Source,
    pass: Pass,
    channel: Channel,
    /// `None`: fitted into the area. Else pixels of the screen for one of the picture
    zoom: Option<f32>,
    /// middle of the area in picture pixels
    center: Pos2,
    /// the other slot, and where the line between them is (0..1 of the area)
    compare: Option<usize>,
    wipe: f32,
    textures: HashMap<(usize, Pass, Channel), (usize, TextureHandle)>,
    block: Option<(String, Loaded, Option<TextureHandle>)>,
    /// what to do once the area's size is known
    ask_fit: bool,
    ask_actual: bool,
}
impl Default for ImageEditor {
    fn default() -> Self {
        ImageEditor { source: Source::Render, pass: Pass::Picture, channel: Channel::All, zoom: None, center: Pos2::ZERO, compare: None, wipe: 0.5, textures: HashMap::new(), block: None, ask_fit: false, ask_actual: false }
    }
}

/// A colour for a number: neighbours differ.
fn id_color(n: u32) -> [f32; 3] {
    if n == 0 {
        return [0.02; 3];
    }
    let h = n.wrapping_mul(0x9E37_79B1);
    [0, 8, 16].map(|s| 0.12 + ((h >> s) & 255) as f32 / 255.0 * 0.85)
}
/// One pass as 8-bit colours.
fn pass_image(s: &Shot, pass: Pass, ch: Channel) -> ColorImage {
    let f: &Frame = &s.frame;
    let (w, h) = (f.width as usize, f.height as usize);
    if pass == Pass::Picture {
        let size = [s.picture.width() as usize, s.picture.height() as usize];
        return channel_image(size, s.picture.as_raw(), ch);
    }
    let show = genga_core::color::linear_to_srgb8;
    let plain = |c: [f32; 3]| c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    // these may be finer than the picture
    let fine = f.aux_scale.max(1) as usize;
    let at = |i: usize| (i / w * fine) * w * fine + i % w * fine;
    let far = if pass == Pass::Depth { f.depth.iter().copied().filter(|d| d.is_finite()).fold(0.0f32, f32::max).max(1e-6) } else { 1.0 };
    let near = if pass == Pass::Depth { f.depth.iter().copied().fold(far, f32::min) } else { 0.0 };
    let mut raw = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        let (c, a) = match pass {
            Pass::Color => {
                let c = f.color.get(i).copied().unwrap_or_default();
                (show([c[0], c[1], c[2]]), c[3])
            }
            Pass::Albedo => (show(f.albedo.get(i).copied().unwrap_or_default()), 1.0),
            Pass::Normal => (plain(f.normal.get(at(i)).copied().unwrap_or_default().map(|n| n * 0.5 + 0.5)), 1.0),
            Pass::Depth => (plain([1.0 - (f.depth.get(at(i)).copied().unwrap_or(f32::INFINITY).min(far) - near) / (far - near).max(1e-6); 3]), 1.0),
            Pass::Motion => {
                let m = f.motion.get(i).copied().unwrap_or_default();
                (plain([0.5 + m[0] / 40.0, 0.5 + m[1] / 40.0, 0.5]), 1.0)
            }
            Pass::Objects => (plain(id_color(f.instance_id.get(at(i)).copied().unwrap_or(0))), 1.0),
            _ => (plain(id_color(f.material_id.get(at(i)).copied().unwrap_or(0) >> 16)), 1.0),
        };
        raw.extend([c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8]);
    }
    channel_image([w, h], &raw, ch)
}
fn channel_image(size: [usize; 2], raw: &[u8], ch: Channel) -> ColorImage {
    let k = match ch {
        Channel::All => return ColorImage::from_rgba_unmultiplied(size, raw),
        Channel::Red => 0,
        Channel::Green => 1,
        Channel::Blue => 2,
        Channel::Alpha => 3,
    };
    ColorImage::new(size, raw.chunks_exact(4).map(|p| Color32::from_gray(p[k])).collect())
}

impl ImageEditor {
    fn texture(&mut self, ctx: &egui::Context, app: &App, slot: usize) -> Option<TextureHandle> {
        let s = app.jobs.slots[slot].as_ref()?;
        let (key, serial) = ((slot, self.pass, self.channel), Arc::as_ptr(s) as usize);
        if let Some((n, t)) = self.textures.get(&key) {
            if *n == serial {
                return Some(t.clone());
            }
        }
        let options = egui::TextureOptions { magnification: egui::TextureFilter::Nearest, ..egui::TextureOptions::LINEAR };
        let img = pass_image(s, self.pass, self.channel);
        let t = match self.textures.get_mut(&key) {
            Some((n, t)) => {
                t.set(img, options);
                *n = serial;
                t.clone()
            }
            None => {
                // passes that were looked at long ago make room
                if self.textures.len() > 12 {
                    self.textures.clear();
                }
                let t = ctx.load_texture("render", img, options);
                self.textures.insert(key, (serial, t.clone()));
                t
            }
        };
        Some(t)
    }
    /// An image of the document, read on a thread of its own.
    fn load_block(&mut self, ctx: &egui::Context, app: &App, name: &str) -> std::result::Result<(TextureHandle, Arc<image::RgbaImage>), String> {
        let img = app.session.doc.images.get(name).ok_or("This image is not in the document any more")?.clone();
        let key = format!("{name}:{:p}", Arc::as_ptr(&img));
        if self.block.as_ref().is_none_or(|b| b.0 != key) {
            let out: Loaded = Arc::default();
            let (to, ctx2, path) = (out.clone(), ctx.clone(), app.session.doc.resolve_path(&img.filepath));
            std::thread::spawn(move || {
                let r = if let (Some(g), true) = (&img.generated, img.filepath.is_empty() && img.packed.is_empty()) {
                    Ok(generated(g))
                } else if !img.packed.is_empty() { image::load_from_memory(&img.packed).map_err(|e| e.to_string()) } else { image::ImageReader::open(&path).map_err(|e| format!("{}: {e}", path.display())).and_then(|r| r.with_guessed_format().map_err(|e| e.to_string())).and_then(|r| r.decode().map_err(|e| format!("{}: {e}", path.display()))) };
                let r = r.map(|i| Arc::new(i.to_rgba8()));
                *to.lock().unwrap() = Some(r);
                ctx2.request_repaint();
            });
            self.block = Some((key, out, None));
        }
        let ch = self.channel;
        let b = self.block.as_mut().unwrap();
        let r = b.1.lock().unwrap().clone().ok_or("Loading…")?;
        let i = r?;
        let t = b.2.get_or_insert_with(|| ctx.load_texture("image", channel_image([i.width() as usize, i.height() as usize], i.as_raw(), ch), egui::TextureOptions { magnification: egui::TextureFilter::Nearest, ..egui::TextureOptions::LINEAR })).clone();
        Ok((t, i))
    }
    fn view_menu(&mut self, ui: &mut Ui, app: &mut App) {
        commands(ui, app, &["image.fit", "image.actual", "-", "image.next_slot", "image.previous_slot", "image.compare"]);
    }
    fn set_channel(&mut self, c: Channel) {
        self.channel = c;
        if let Some(b) = &mut self.block {
            b.2 = None;
        }
    }
    fn step_slot(&mut self, app: &mut App, by: isize) {
        // through the slots that have a picture; without any, through all
        let any = app.jobs.slots.iter().filter(|s| s.is_some()).count() > 1;
        let mut i = app.jobs.slot as isize;
        for _ in 0..SLOTS {
            i = (i + by).rem_euclid(SLOTS as isize);
            if !any || app.jobs.slots[i as usize].is_some() {
                break;
            }
        }
        if !app.jobs.rendering(app.jobs.slot) {
            app.jobs.slot = i as usize;
        }
    }
}
/// Images without a file: one colour, or numbered-looking squares to judge UV maps with.
fn generated(g: &genga_core::GeneratedImage) -> image::DynamicImage {
    let c = genga_core::color::linear_to_srgb8([g.color[0], g.color[1], g.color[2]]);
    let a = (g.color[3].clamp(0.0, 1.0) * 255.0) as u8;
    image::RgbaImage::from_fn(g.width.clamp(1, 8192), g.height.clamp(1, 8192), |x, y| {
        if !g.uv_grid {
            return image::Rgba([c[0], c[1], c[2], a]);
        }
        let (i, j) = (x * 8 / g.width.max(1), y * 8 / g.height.max(1));
        let v = if (i + j) % 2 == 0 { 200 } else { 110 };
        image::Rgba([v, (v as u32 * (i + 2) / 10) as u8, (v as u32 * (j + 2) / 10) as u8, 255])
    }).into()
}
fn checker(p: &egui::Painter, r: Rect) {
    p.rect_filled(r, 0.0, Color32::from_gray(0x50));
    let s = 12.0;
    if r.width() * r.height() > 6e6 {
        return;
    }
    let (nx, ny) = ((r.width() / s).ceil() as i32, (r.height() / s).ceil() as i32);
    for y in 0..ny {
        for x in (y % 2..nx).step_by(2) {
            let b = Rect::from_min_size(r.min + vec2(x as f32 * s, y as f32 * s), vec2(s, s)).intersect(r);
            p.rect_filled(b, 0.0, Color32::from_gray(0x5c));
        }
    }
}

impl Editor for ImageEditor {
    fn header(&mut self, ui: &mut Ui, app: &mut App) {
        menu(ui, "View", |ui| self.view_menu(ui, app));
        menu(ui, "Image", |ui| {
            commands(ui, app, &["render.image", "image.save"]);
            menu_line(ui);
            if menu_item(ui, Some(Icon::Image), "Render Result", "").clicked() {
                self.source = Source::Render;
            }
            let names: Vec<String> = app.session.doc.images.keys().cloned().collect();
            if !names.is_empty() {
                menu_title(ui, "Images of the Document");
            }
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for n in names {
                    if menu_item(ui, None, &n, "").clicked() {
                        self.source = Source::Block(n);
                        self.ask_fit = true;
                    }
                }
            });
        });
        ui.add_space(6.0);
        if let Source::Block(n) = &self.source {
            let n = n.clone();
            if button(ui, Some(Icon::Image), &n).on_hover_text("Back to the rendered picture").clicked() {
                self.source = Source::Render;
            }
        } else {
            let (id, r) = ui.allocate_space(vec2(112.0, theme::ROW));
            let full = |i: usize| if app.jobs.slots[i].is_some() { format!("Slot {}", i + 1) } else { format!("Slot {} (empty)", i + 1) };
            let options: Vec<(String, String)> = (0..SLOTS).map(|i| (i.to_string(), full(i))).collect();
            if let Some(v) = fields::choice(ui, id, r, &app.jobs.slot.to_string(), &options, "Slot", None).value {
                if app.jobs.running() {
                    app.say(app::MessageKind::Info, "The slot can be changed when the picture is finished");
                } else {
                    app.jobs.slot = v.parse().unwrap_or(0);
                }
            }
            let (id, r) = ui.allocate_space(vec2(120.0, theme::ROW));
            let options: Vec<(String, String)> = PASSES.iter().map(|(p, l)| (format!("{p:?}"), l.to_string())).collect();
            if let Some(v) = fields::choice(ui, id, r, &format!("{:?}", self.pass), &options, "Pass", None).value {
                self.pass = PASSES.iter().find(|p| format!("{:?}", p.0) == v).map_or(Pass::Picture, |p| p.0);
            }
            if icon_toggle(ui, Icon::Compare, "Compare with Another Slot", self.compare.is_some()).clicked() {
                self.command("image.compare", app);
            }
        }
        let options: Vec<(String, String)> = [Channel::All, Channel::Red, Channel::Green, Channel::Blue, Channel::Alpha].iter().map(|c| (format!("{c:?}"), if *c == Channel::All { "Color".into() } else { format!("{c:?}") })).collect();
        let (id, r) = ui.allocate_space(vec2(72.0, theme::ROW));
        if let Some(v) = fields::choice(ui, id, r, &format!("{:?}", self.channel), &options, "Channels", None).value {
            self.set_channel(match &*v {
                "Red" => Channel::Red,
                "Green" => Channel::Green,
                "Blue" => Channel::Blue,
                "Alpha" => Channel::Alpha,
                _ => Channel::All,
            });
        }
        right(ui, |ui| {
            if app.jobs.running() {
                if button(ui, Some(Icon::Close), "Stop").clicked() {
                    app.cancel_jobs();
                }
            } else if button(ui, Some(Icon::RenderOn), "Render").on_hover_text("Render the camera's view (F12)").clicked() {
                app.command("render.image");
            }
            if icon_button(ui, Icon::Save, "Save Picture As…").clicked() {
                app.command("image.save");
            }
            if let Source::Block(n) = &self.source {
                let t = widgets::Target { kind: genga_core::Kind::Image, name: n };
                popover(ui, Icon::Gear, "Image Settings", 270.0, |ui| {
                    panels::rows(ui, app, t, "", "filepath File ?!generated\ncolorspace Color Space\nframe_start Start Frame ?!generated\nframe_duration Frames ?!generated\ngenerated.width Width ?generated\ngenerated.height Height ?generated\ngenerated.color Color ?generated\ngenerated.uv_grid Checker ?generated");
                });
            } else {
                popover(ui, Icon::Gear, "Render Settings", 250.0, |ui| {
                    panels::rows(ui, app, widgets::Target { kind: genga_core::Kind::Scene, name: "" }, "", "render.engine Engine\nrender.samples Samples\nrender.resolution_percentage Scale\nrender.use_denoising Denoise\nview.exposure Exposure\nview.look Look");
                });
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let area = ui.max_rect();
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        p.rect_filled(area, 0.0, Color32::from_gray(0x23));
        let ctx = ui.ctx().clone();
        // ---- what to show
        let slot = app.jobs.slot;
        let mut pixels: Option<Arc<image::RgbaImage>> = None;
        let shot = if self.source == Source::Render { app.jobs.slots[slot].clone() } else { None };
        let main = match self.source.clone() {
            Source::Render => self.texture(&ctx, app, slot).ok_or_else(|| if app.jobs.rendering(slot) { "Preparing the scene…".to_string() } else { String::new() }),
            Source::Block(n) => self.load_block(&ctx, app, &n).map(|(t, i)| {
                pixels = Some(i);
                t
            }),
        };
        let resp = ui.interact(area, Id::unique(("image", app.area)), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Picture"));
        let tex = match main {
            Ok(t) => t,
            Err(t) => {
                let c = area.center();
                if t.is_empty() {
                    Icon::Image.paint(&p, Rect::from_center_size(c - vec2(0.0, 26.0), vec2(34.0, 34.0)), Color32::from_gray(0x60));
                    p.text(c + vec2(0.0, 6.0), egui::Align2::CENTER_CENTER, format!("Slot {} is empty", slot + 1), theme::font(), theme::TEXT_DIM);
                    p.text(c + vec2(0.0, 24.0), egui::Align2::CENTER_CENTER, "F12 renders the picture of the camera", theme::font(), theme::TEXT_DIM);
                } else {
                    p.text(c, egui::Align2::CENTER_CENTER, t, theme::font(), theme::TEXT_DIM);
                }
                return;
            }
        };

        // ---- where it lies
        let ppp = ctx.pixels_per_point();
        let size = tex.resolution_vec2() / ppp;
        let fit = ((area.width() - 16.0) / size.x).min((area.height() - 16.0) / size.y).max(0.001);
        if std::mem::take(&mut self.ask_fit) {
            self.zoom = None;
        }
        if std::mem::take(&mut self.ask_actual) {
            (self.zoom, self.center) = (Some(1.0), (size / 2.0).to_pos2());
        }
        // small pictures are not blown up
        let fitted = if fit > 1.0 && size.x > 200.0 { 1.0 } else { fit };
        let (mut z, mut mid) = (self.zoom.unwrap_or(fitted), if self.zoom.is_some() { self.center } else { (size / 2.0).to_pos2() });
        let mouse = ui.input(|i| i.pointer.latest_pos()).filter(|m| area.contains(*m) && resp.contains_pointer());
        if let Some(m) = mouse {
            let (d, pinch, mods) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
            let k = pinch * (d.y * 0.005).exp();
            if mods.shift && d.x + d.y != 0.0 {
                mid -= d / z;
                (self.zoom, self.center) = (Some(z), mid);
            } else if k != 1.0 {
                let under = mid + (m - area.center()) / z;
                z = (z * k).clamp(0.02, 64.0);
                mid = under - (m - area.center()) / z;
                (self.zoom, self.center) = (Some(z), mid);
            }
        }
        let line = area.left() + area.width() * self.wipe;
        let wiping = self.compare.is_some();
        let near = wiping && ui.input(|i| i.pointer.press_origin()).or(mouse).is_some_and(|m| (m.x - line).abs() < 8.0);
        if resp.dragged() {
            let d = ui.input(|i| i.pointer.delta());
            if near && resp.dragged_by(egui::PointerButton::Primary) || ctx.data(|d| d.get_temp::<bool>(resp.id)).unwrap_or(false) {
                ctx.data_mut(|d| d.insert_temp(resp.id, true));
                self.wipe = (self.wipe + d.x / area.width()).clamp(0.02, 0.98);
            } else {
                mid -= d / z;
                (self.zoom, self.center) = (Some(z), mid);
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        } else {
            ctx.data_mut(|d| d.remove::<bool>(resp.id));
        }
        if near {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if resp.double_clicked() {
            self.zoom = None;
        }
        let r = Rect::from_min_size(area.center() - mid.to_vec2() * z, size * z);
        // whole pixels: a picture at 100 % stays sharp
        let r = r.translate((r.min.to_vec2() * ppp).round() / ppp - r.min.to_vec2());

        // ---- draw
        let transparent = self.channel == Channel::All && self.pass == Pass::Picture && (pixels.is_some() || shot.as_ref().is_some_and(|s| s.scene.render.film_transparent));
        if transparent {
            checker(&p, r.intersect(area));
        }
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        p.image(tex.id(), r, uv, Color32::WHITE);
        if let (Some(o), Source::Render) = (self.compare, &self.source) {
            let right = p.with_clip_rect(area.with_min_x(line).intersect(p.clip_rect()));
            right.rect_filled(area.with_min_x(line), 0.0, Color32::from_gray(0x23));
            match self.texture(&ctx, app, o) {
                Some(t) => drop(right.image(t.id(), r, uv, Color32::WHITE)),
                None => drop(right.text(area.with_min_x(line).center(), egui::Align2::CENTER_CENTER, format!("Slot {} is empty: choose it and press F12", o + 1), theme::font(), theme::TEXT_DIM)),
            }
            p.vline(line, area.y_range(), Stroke::new(1.0, Color32::WHITE));
            Icon::Compare.paint(&p, Rect::from_center_size(pos2(line, area.center().y), vec2(18.0, 18.0)), Color32::WHITE);
            for (t, x, a) in [(format!("Slot {}", slot + 1), line - 8.0, egui::Align2::RIGHT_BOTTOM), (format!("Slot {}", o + 1), line + 8.0, egui::Align2::LEFT_BOTTOM)] {
                p.text(pos2(x, area.bottom() - 30.0), a, t, theme::font(), Color32::WHITE);
            }
        }
        // ---- facts at the top
        let label = |at: Pos2, a: egui::Align2, t: String| {
            let g = p.layout_no_wrap(t, theme::font(), Color32::WHITE);
            let b = a.anchor_size(at, g.size() + vec2(12.0, 6.0));
            p.rect_filled(b, 4.0, Color32::from_black_alpha(150));
            p.galley(b.min + vec2(6.0, 3.0), g, Color32::WHITE);
        };
        if let Some(s) = &shot {
            let busy = app.jobs.rendering(slot);
            let samples = if s.samples.fract() == 0.0 { format!("{:.0}", s.samples) } else { format!("{:.1}", s.samples) };
            let t = format!("Frame {}   {} × {}   {}   {}", s.frame_no, s.frame.width, s.frame.height, time(s.seconds), if busy { format!("{samples} of {} samples", s.of) } else { format!("{samples} samples") });
            label(area.min + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, t);
            if busy {
                let done = (s.samples / s.of.max(1) as f32).clamp(0.0, 1.0);
                p.rect_filled(Rect::from_min_size(area.min, vec2(area.width() * done, 3.0)), 0.0, theme::ACCENT);
            }
        }
        // ---- the pixel under the mouse
        let q = mouse.map(|m| ((m - r.min) / z * ppp).to_pos2()).filter(|q| q.x >= 0.0 && q.y >= 0.0 && q.x < tex.resolution()[0] as f32 && q.y < tex.resolution()[1] as f32);
        let zoom = format!("{:.0} %", z * 100.0);
        if let Some(q) = q {
            let (x, y) = (q.x as u32, q.y as u32);
            let eight = pixels.as_ref().map(|i| i.get_pixel(x, y).0).or(shot.as_ref().filter(|s| x < s.picture.width() && y < s.picture.height()).map(|s| s.picture.get_pixel(x, y).0));
            let mut t = format!("{x}, {y}");
            if let Some(s) = shot.as_ref().filter(|s| x < s.frame.width && y < s.frame.height) {
                let i = (y * s.frame.width + x) as usize;
                if let Some(c) = s.frame.color.get(i) {
                    t += &format!("   light {:.3}  {:.3}  {:.3}", c[0], c[1], c[2]);
                }
                let k = s.frame.aux_scale.max(1);
                if let Some(d) = s.frame.depth.get((y * k * s.frame.width * k + x * k) as usize).filter(|d| d.is_finite()) {
                    t += &format!("   {d:.2} m away");
                }
            }
            if let Some(c) = eight {
                t += &format!("   #{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
                if c[3] != 255 {
                    t += &format!("  alpha {}", c[3]);
                }
            }
            label(area.left_bottom() + vec2(8.0, -8.0), egui::Align2::LEFT_BOTTOM, t);
            if let (Some(c), true) = (eight, ui.input(|i| i.pointer.primary_clicked() && i.modifiers.command)) {
                let h = format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
                ctx.copy_text(h.clone());
                app.say(app::MessageKind::Info, format!("Copied {h}"));
            }
        }
        label(area.right_bottom() + vec2(-8.0, -8.0), egui::Align2::RIGHT_BOTTOM, zoom);
        resp.context_menu(|ui| {
            self.view_menu(ui, app);
            menu_line(ui);
            commands(ui, app, &["image.save", "render.image"]);
        });
    }
    fn command(&mut self, id: &str, app: &mut App) -> bool {
        match id {
            "image.fit" => self.ask_fit = true,
            "image.actual" => self.ask_actual = true,
            "image.next_slot" => self.step_slot(app, 1),
            "image.previous_slot" => self.step_slot(app, -1),
            "image.compare" => {
                self.compare = match self.compare {
                    Some(_) => None,
                    None => {
                        let now = app.jobs.slot;
                        // the newest other picture, else the next slot
                        let other = (1..SLOTS).map(|i| (now + SLOTS - i) % SLOTS).find(|i| app.jobs.slots[*i].is_some());
                        Some(other.unwrap_or((now + 1) % SLOTS))
                    }
                }
            }
            "image.save" => {
                if app.jobs.shot().is_none() {
                    app.say(app::MessageKind::Info, "There is no picture yet: press F12");
                } else {
                    app.open_dialog(files::FileFor::SaveImage);
                }
            }
            _ => return false,
        }
        true
    }
    fn hints(&self, app: &App) -> Vec<Hint> {
        let mut h = vec![("Wheel", "Zoom".into()), ("Drag", "Pan".into()), ("Double Click", "Fit".into()), ("Ctrl Click", "Copy Color".into()), ("J", "Next Slot".into())];
        if app.jobs.running() {
            h.insert(0, ("Esc", "Stop Rendering".into()));
        }
        h
    }
    fn load(&mut self, v: &Value) {
        if v["source"] == "render" {
            self.source = Source::Render;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_of_a_small_frame() {
        let f = Frame { width: 2, height: 1, aux_scale: 2, color: vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.5]], depth: vec![1.0, 1.0, 3.0, 3.0, 1.0, 1.0, 3.0, 3.0], instance_id: vec![0, 0, 5, 5, 0, 0, 5, 5], ..Default::default() };
        let s = Shot { frame: Arc::new(f), picture: image::RgbaImage::new(2, 1), scene: Default::default(), frame_no: 1.0, seconds: 0.0, samples: 1.0, of: 1, done: true };
        assert_eq!(pass_image(&s, Pass::Color, Channel::Red).pixels(), [Color32::from_gray(255), Color32::from_gray(0)]);
        assert_eq!(pass_image(&s, Pass::Depth, Channel::All).pixels(), [Color32::from_gray(255), Color32::from_gray(0)]);
        // a pass that was not rendered is black, not a crash
        assert_eq!(pass_image(&s, Pass::Normal, Channel::All).resolution(), [2, 1]);
        assert_ne!(pass_image(&s, Pass::Objects, Channel::All).pixels()[1], pass_image(&s, Pass::Objects, Channel::All).pixels()[0]);
    }
}
