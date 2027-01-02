//! The frame under the playhead with everything that lies over it.

use crate::*;
use egui::{Align2, Color32, FontId, Painter, Rect, Shape, Stroke, TextureHandle, TextureOptions, Ui, pos2, vec2};
use genga_core::*;
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}};

#[derive(Default)]
struct Shared {
    texture: Mutex<Option<TextureHandle>>,
    overlay: Mutex<genga_video::Overlay>,
    busy: AtomicBool,
}
#[derive(Default)]
pub struct Preview {
    /// the document the renderer was last asked for, and the size
    asked: Option<(Doc, [u32; 2])>,
    /// serial of the render, document of the overlays
    made: Option<(u64, Doc)>,
    shared: Arc<Shared>,
    /// why there is no picture
    pub trouble: Option<String>,
}

/// Would the 3D picture be the same? Strips do not matter for it.
fn same_picture(a: &Doc, b: &Doc) -> bool {
    macro_rules! same {
        ($($f:ident)*) => { $(a.$f.len() == b.$f.len() && a.$f.iter().zip(&b.$f).all(|(x, y)| x.0 == y.0 && Arc::ptr_eq(x.1, y.1)))&&* };
    }
    let scene = || {
        if Arc::ptr_eq(&a.scene, &b.scene) {
            return true;
        }
        let bare = |d: &Doc| {
            let mut s = (*d.scene).clone();
            s.strips.clear();
            // only the camera of the current shot counts
            let cut = s.markers.iter().filter(|m| m.camera.is_some() && m.frame <= s.frame_current).max_by(|a, b| a.frame.total_cmp(&b.frame)).and_then(|m| m.camera.clone());
            s.markers.clear();
            (s, cut)
        };
        bare(a) == bare(b)
    };
    same!(objects meshes curves texts lights cameras armatures materials node_groups worlds images actions collections) && scene()
}
/// Is there a real `genga_video::Overlay` in this build?
fn overlay_works() -> bool {
    static WORKS: OnceLock<bool> = OnceLock::new();
    if let Some(w) = WORKS.get() {
        return *w;
    }
    // drawn before it is stored: the overlay may use other threads
    let works = {
        let mut d = Doc::empty();
        d.scene_mut().strips = vec![Strip { name: "Test".into(), channel: 1, frame_start: 0.0, frame_end: 10.0, mute: false, fade_in: 0.0, fade_out: 0.0, key: None, grade: None, kind: StripKind::Color { color: [1.0; 4], opacity: 1.0 } }];
        let mut p = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 255]));
        genga_video::Overlay::default().draw(&mut p, &d, 5.0);
        p.get_pixel(8, 8).0[0] > 100
    };
    *WORKS.get_or_init(|| works)
}

impl Preview {
    /// Ask for the picture and draw the newest one there is. Returns where it is.
    pub fn show(&mut self, ui: &Ui, app: &mut App, area: Rect, id: u64) -> Rect {
        let (w, h) = app.session.doc.scene.render.size();
        let aspect = w.max(1) as f32 / h.max(1) as f32;
        let room = area.shrink(8.0);
        let size = if room.width() / room.height() > aspect { vec2(room.height() * aspect, room.height()) } else { vec2(room.width(), room.width() / aspect) };
        let r = Rect::from_center_size(area.center(), size.max(vec2(8.0, 8.0)));
        let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        p.rect_filled(r, 0.0, Color32::BLACK);

        // steps, so that dragging the divider does not start over at every pixel
        let points = ui.pixels_per_point();
        let wide = ((r.width() * points / 64.0).round().clamp(2.0, 15.0) * 64.0).min(w as f32) as u32;
        let px = [wide.max(16), ((wide as f32 / aspect).round() as u32).max(16)];
        if self.asked.as_ref().is_none_or(|(d, s)| *s != px || !same_picture(d, &app.session.doc)) {
            let scene = app.session.picture();
            self.asked = Some((app.session.doc.clone(), px));
            match genga_render::View::of(&scene) {
                Ok(view) => {
                    let view = genga_render::View { width: px[0], height: px[1], ..view };
                    let mut settings = scene.scene.render.clone();
                    settings.samples = settings.preview_samples.clamp(1, 32);
                    settings.use_denoising = true;
                    app.worker.show(id, worker::Wanted { scene: scene.clone(), view, settings });
                    self.trouble = None;
                }
                Err(_) => self.trouble = Some("The scene has no camera".into()),
            }
        }
        let doc = &app.session.doc;
        if let Some(q) = app.worker.picture(id) {
            let old = self.made.as_ref().is_none_or(|(n, d)| *n != q.serial || overlay_works() && (!Arc::ptr_eq(&d.scene, &doc.scene) || !same_picture(d, doc)));
            if old && !self.shared.busy.swap(true, Ordering::Relaxed) {
                self.made = Some((q.serial, doc.clone()));
                compose(ui.ctx(), &self.shared, q.image.clone(), doc.clone());
            }
        }
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let (Some(t), None) = (&*self.shared.texture.lock().unwrap(), &self.trouble) {
            p.image(t.id(), r, full, Color32::WHITE);
        }
        if let Some(t) = &self.trouble {
            canvas::text_in(&p, r, Align2::CENTER_CENTER, t, 13.0, theme::TEXT_DIM);
        }
        if !overlay_works() {
            strips(ui, &p.with_clip_rect(r.intersect(p.clip_rect())), r, doc);
        }
        r
    }
}
fn compose(ctx: &egui::Context, shared: &Arc<Shared>, picture: Arc<image::RgbaImage>, doc: Doc) {
    let (ctx, shared) = (ctx.clone(), shared.clone());
    rayon::spawn(move || {
        let mut p = (*picture).clone();
        // taken out, not locked: drawing may use other threads
        let mut overlay = std::mem::take(&mut *shared.overlay.lock().unwrap());
        let _ = overlay.draw(&mut p, &doc, doc.scene.frame_current);
        *shared.overlay.lock().unwrap() = overlay;
        let c = egui::ColorImage::from_rgba_premultiplied([p.width() as usize, p.height() as usize], p.as_raw());
        *shared.texture.lock().unwrap() = Some(ctx.load_texture("film preview", c, TextureOptions::LINEAR));
        shared.busy.store(false, Ordering::Relaxed);
        ctx.request_repaint();
    });
}

/// Where the text of a style stands when the strip does not say: 0..1 from the left / the bottom.
pub fn place(s: TextStyle) -> [f32; 2] {
    match s {
        TextStyle::Subtitle => [0.5, 0.1],
        TextStyle::Title => [0.5, 0.5],
        TextStyle::LowerThird => [0.22, 0.16],
        TextStyle::Caption => [0.5, 0.9],
    }
}
/// How visible a strip is at a frame, by its fades.
pub fn opacity(s: &Strip, f: f32) -> f32 {
    let i = if s.fade_in > 0.0 { (f - s.frame_start) / s.fade_in } else { 1.0 };
    let o = if s.fade_out > 0.0 { (s.frame_end - f) / s.fade_out } else { 1.0 };
    i.min(o).clamp(0.0, 1.0)
}
pub fn live(s: &Strip, f: f32) -> bool {
    !s.mute && s.frame_start <= f && f < s.frame_end
}

/// Overlays in simple form, for builds whose `genga_video` cannot draw them.
fn strips(ui: &Ui, p: &Painter, r: Rect, doc: &Doc) {
    let f = doc.scene.frame_current;
    let mut list: Vec<&Strip> = doc.scene.strips.iter().filter(|s| live(s, f)).collect();
    list.sort_by_key(|s| s.channel);
    let at = |l: [f32; 2]| pos2(r.left() + l[0] * r.width(), r.bottom() - l[1] * r.height());
    let tint = |c: [f32; 4], k: f32| theme::show_color([c[0], c[1], c[2]]).gamma_multiply((c[3] * k).clamp(0.0, 1.0));
    for s in list {
        let k = opacity(s, f);
        match &s.kind {
            StripKind::Color { color, opacity } => drop(p.rect_filled(r, 0.0, tint(*color, k * opacity))),
            StripKind::Image { image, location, scale, opacity } => {
                if let pictures::Loaded::Ready { texture, size } = pictures::image(ui.ctx(), doc, image) {
                    let h = r.height() * scale;
                    let q = Rect::from_center_size(at(*location), vec2(h * size[0] as f32 / size[1] as f32, h));
                    p.image(texture.id(), q, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(k * opacity));
                }
            }
            StripKind::Effect { effect: ScreenEffect::Flash, strength, color, .. } => {
                let left = 1.0 - (f - s.frame_start) / (s.frame_end - s.frame_start).max(1.0);
                p.rect_filled(r, 0.0, tint(*color, strength * left));
            }
            StripKind::Text(t) => text(p, r, t, k, f - s.frame_start),
            _ => {}
        }
    }
}
fn text(p: &Painter, r: Rect, t: &TextStrip, k: f32, since: f32) {
    let shown: String = if t.typewriter > 0.0 { t.text.chars().take((t.text.chars().count() as f32 * (since + 1.0) / t.typewriter).ceil() as usize).collect() } else { t.text.clone() };
    let size = t.size * r.height();
    let c = |v: [f32; 4]| theme::show_color([v[0], v[1], v[2]]).gamma_multiply(v[3] * k);
    let lay = |text: &str, size: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::simple(text.into(), FontId::proportional(size), color, r.width() * 0.86);
        job.halign = egui::Align::Center;
        p.layout_job(job)
    };
    let g = lay(&shown, size, c(t.color));
    let l = t.location.unwrap_or(place(t.style));
    // subtitles grow upwards from their place
    let mid = pos2(r.left() + l[0] * r.width(), r.bottom() - l[1] * r.height() - if t.style == TextStyle::Subtitle { g.size().y * 0.5 - size * 0.5 } else { 0.0 });
    let top = mid - vec2(0.0, g.size().y * 0.5);
    if t.box_color[3] > 0.0 {
        p.rect_filled(Rect::from_center_size(mid, g.size() + vec2(size * 0.8, size * 0.4)), size * 0.15, c(t.box_color));
    }
    let w = t.outline * size;
    if w > 0.3 {
        let o = lay(&shown, size, c(t.outline_color));
        for i in 0..12 {
            let a = i as f32 / 12.0 * std::f32::consts::TAU;
            p.add(Shape::galley(top + vec2(a.cos(), a.sin()) * w, o.clone(), Color32::WHITE));
        }
    }
    p.add(Shape::galley(top, g, Color32::WHITE));
    if !t.speaker.is_empty() {
        let s = lay(&t.speaker, size * 0.7, theme::ACTIVE.gamma_multiply(k));
        p.add(Shape::galley(top - vec2(0.0, size * 0.95), s, Color32::WHITE));
    }
    let _ = Stroke::NONE;
}
