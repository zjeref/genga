//! Painting on the picture behind the layout. One stroke is one undo step; the result is carried in
//! the document (PNG) until it is saved to a file.

use super::*;
use egui::{ColorImage, TextureHandle, TextureOptions};
use image::{ImageEncoder, RgbaImage, codecs::png};

pub struct Brush {
    /// scene-linear
    pub color: [f32; 4],
    /// pixels of the picture
    pub radius: f32,
    pub strength: f32,
    /// 0 soft, 1 hard edge
    pub hardness: f32,
    pub erase: bool,
}
pub struct Paint {
    pub on: bool,
    pub brush: Brush,
    live: Option<Live>,
    /// F: the radius follows the mouse; radius and mouse at the start
    radius: Option<(f32, Pos2)>,
}
impl Default for Paint {
    fn default() -> Self {
        Paint { on: false, brush: Brush { color: [0.8, 0.05, 0.03, 1.0], radius: 24.0, strength: 1.0, hardness: 0.5, erase: false }, live: None, radius: None }
    }
}
/// The picture in memory while it is painted on.
struct Live {
    name: String,
    /// what the document has: when it differs (undo), everything is read again
    source: Arc<Image>,
    pixels: RgbaImage,
    texture: TextureHandle,
    stroke: Option<Line>,
}
struct Line {
    before: RgbaImage,
    /// how much of the colour a pixel got: a stroke that crosses itself does not get darker
    cover: Vec<u8>,
    last: Vec2,
    /// way since the last dab
    way: f32,
}

/// Changed pixels: x, y, width, height.
type Area = [u32; 4];
impl Line {
    fn new(p: &RgbaImage, at: Vec2) -> Line {
        Line { before: p.clone(), cover: vec![0; (p.width() * p.height()) as usize], last: at, way: f32::INFINITY }
    }
    /// Dabs from the last place to `to` (pixels, y down).
    fn line(&mut self, p: &mut RgbaImage, to: Vec2, b: &Brush, color: [u8; 4], wrap: bool) -> Vec<Area> {
        let gap = (b.radius * 0.2).max(0.5);
        let length = self.last.distance(to);
        let mut out = vec![];
        let mut at = if self.way.is_finite() { gap - self.way } else { 0.0 };
        while at <= length {
            let c = if length > 0.0 { self.last.lerp(to, at / length) } else { to };
            self.dab(p, c, b, color, wrap, &mut out);
            at += gap;
        }
        self.way = length - (at - gap);
        self.last = to;
        out
    }
    fn dab(&mut self, p: &mut RgbaImage, c: Vec2, b: &Brush, color: [u8; 4], wrap: bool, out: &mut Vec<Area>) {
        let (w, h) = (p.width() as i32, p.height() as i32);
        let r = b.radius.max(0.5);
        let (x0, x1) = ((c.x - r).floor() as i32, (c.x + r).ceil() as i32);
        let (y0, y1) = ((c.y - r).floor() as i32, (c.y + r).ceil() as i32);
        // the same dab again on the other side when the picture repeats
        let tiles = |lo: i32, hi: i32, n: i32| if wrap { (lo.div_euclid(n)..=hi.div_euclid(n)).take(3).collect() } else { vec![0] };
        for (tx, ty) in tiles(y0, y1, h).into_iter().flat_map(|ty| tiles(x0, x1, w).into_iter().map(move |tx| (tx, ty))) {
            let (ox, oy) = (tx * w, ty * h);
            let (xa, xb) = ((x0 - ox).max(0), (x1 - ox).min(w));
            let (ya, yb) = ((y0 - oy).max(0), (y1 - oy).min(h));
            if xa >= xb || ya >= yb {
                continue;
            }
            for y in ya..yb {
                for x in xa..xb {
                    let d = vec2((x + ox) as f32 + 0.5, (y + oy) as f32 + 0.5).distance(c);
                    // soft from `hardness` of the radius to its end, at least one pixel
                    let edge = (r * (1.0 - b.hardness)).max(1.0);
                    let k = ((r - d) / edge).clamp(0.0, 1.0);
                    let v = (k * k * (3.0 - 2.0 * k) * b.strength * 255.0).round() as u8;
                    let i = (y * w + x) as usize;
                    if v > self.cover[i] {
                        self.cover[i] = v;
                        let old = self.before.as_raw();
                        let q = &mut p.get_pixel_mut(x as u32, y as u32).0;
                        let t = v as u32;
                        let mix = |a: u8, b: u8| ((a as u32 * (255 - t) + b as u32 * t + 127) / 255) as u8;
                        if b.erase {
                            q[3] = mix(old[i * 4 + 3], 0);
                        } else {
                            (0..4).for_each(|k| q[k] = mix(old[i * 4 + k], color[k]));
                        }
                    }
                }
            }
            out.push([xa as u32, ya as u32, (xb - xa) as u32, (yb - ya) as u32]);
        }
    }
}
fn join(a: Area, b: Area) -> Area {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}
fn part(p: &RgbaImage, a: Area) -> ColorImage {
    let raw = p.as_raw();
    let mut out = Vec::with_capacity((a[2] * a[3] * 4) as usize);
    for y in a[1]..a[1] + a[3] {
        let s = ((y * p.width() + a[0]) * 4) as usize;
        out.extend_from_slice(&raw[s..s + a[2] as usize * 4]);
    }
    ColorImage::from_rgba_unmultiplied([a[2] as usize, a[3] as usize], &out)
}
/// PNG, fast.
fn encode(p: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = vec![];
    png::PngEncoder::new_with_quality(&mut out, png::CompressionType::Fast, png::FilterType::Sub).write_image(p.as_raw(), p.width(), p.height(), image::ExtendedColorType::Rgba8).map_err(|e| Error::other(format!("cannot store the picture: {e}")))?;
    Ok(out)
}
/// Write a picture to its file, or to `textures/<name>.png` next to the document.
pub fn save(app: &mut App, name: &str) {
    let d = &app.session.doc;
    let Some(i) = d.images.get(name).cloned() else { return };
    let r = (|| {
        let p = pictures::pixels(&i, &d.base_dir())?;
        let known = ["png", "jpg", "jpeg", "webp", "tga", "bmp", "tif", "tiff"];
        let path = if i.filepath.is_empty() || !known.contains(&&*files::extension(std::path::Path::new(&i.filepath))) {
            if d.path.is_none() {
                return Err(Error::invalid("save the document first: the picture goes into its folder \"textures\""));
            }
            let clean: String = name.chars().map(|c| if c.is_alphanumeric() || "-_ .".contains(c) { c } else { '_' }).collect();
            format!("textures/{clean}.png")
        } else {
            i.filepath.clone()
        };
        let at = d.resolve_path(&path);
        if let Some(f) = at.parent() {
            std::fs::create_dir_all(f).map_err(|e| Error::io(f, e))?;
        }
        let jpeg = matches!(&*files::extension(&at), "jpg" | "jpeg");
        let r = if jpeg { image::DynamicImage::ImageRgba8(p).to_rgb8().save(&at) } else { p.save(&at) };
        r.map_err(|e| Error::other(format!("cannot write {}: {e}", at.display())))?;
        Ok((path, at))
    })();
    match r {
        Ok((path, at)) => {
            app.finish_edit();
            app.edit("Save Picture", |d| d.images[name] = Arc::new(Image { filepath: path, packed: Buf::new(), generated: None, ..(*i).clone() }));
            app.finish_edit();
            app.say(MessageKind::Info, format!("Saved {}", at.display()));
        }
        Err(e) => app.say(MessageKind::Error, e.to_string()),
    }
}

impl Paint {
    pub fn modal(&self) -> bool {
        self.radius.is_some() || self.live.as_ref().is_some_and(|l| l.stroke.is_some())
    }
    pub fn start_radius(&mut self, ui: &Ui) {
        self.radius = ui.input(|i| i.pointer.latest_pos()).map(|p| (self.brush.radius, p));
    }
    /// The picture as it looks now, when it is being painted on.
    pub fn texture(&self, name: &str) -> Option<(TextureHandle, [u32; 2])> {
        let l = self.live.as_ref().filter(|l| self.on && l.name == name)?;
        Some((l.texture.clone(), [l.pixels.width(), l.pixels.height()]))
    }
    /// Have the picture of the document in memory.
    fn load(&mut self, ui: &Ui, app: &mut App, name: &str) -> bool {
        let Some(src) = app.session.doc.images.get(name).cloned() else { return false };
        if self.live.as_ref().is_some_and(|l| l.name == name && Arc::ptr_eq(&l.source, &src)) {
            return true;
        }
        let r = pictures::pixels(&src, &app.session.doc.base_dir());
        match r {
            Ok(pixels) => {
                let texture = ui.ctx().load_texture("painted", part(&pixels, [0, 0, pixels.width(), pixels.height()]), TextureOptions::LINEAR_REPEAT);
                self.live = Some(Live { name: name.into(), source: src, pixels, texture, stroke: None });
                true
            }
            Err(e) => {
                app.say(MessageKind::Error, e.to_string());
                self.on = false;
                false
            }
        }
    }
    /// Mouse and brush outline. Call every frame while painting is on.
    pub fn update(&mut self, ui: &Ui, app: &mut App, c: &Canvas, name: Option<&str>, wrap: bool) {
        let Some(name) = name else {
            return note(ui.painter(), c.rect, "No picture to paint on: make one with Image > New");
        };
        if !self.load(ui, app, name) {
            return;
        }
        let Some(l) = &mut self.live else { return };
        let size = vec2(l.pixels.width() as f32, l.pixels.height() as f32);
        let (mouse, pressed, down, stop, mods, moved) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.secondary_pressed() || i.key_pressed(Key::Escape), i.modifiers, i.pointer.delta()));
        let Some(mouse) = mouse else { return };
        let point = c.scale.y / size.y;
        let color = |k: [f32; 4]| match l.source.colorspace {
            ColorSpace::Srgb => {
                let s = color::linear_to_srgb8([k[0], k[1], k[2]]);
                [s[0], s[1], s[2], (k[3].clamp(0.0, 1.0) * 255.0).round() as u8]
            }
            _ => k.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8),
        };
        let ring = |at: Pos2, r: f32| {
            let p = ui.painter().with_clip_rect(c.rect);
            p.circle_stroke(at, r, Stroke::new(2.5, Color32::from_black_alpha(120)));
            p.circle_stroke(at, r, Stroke::new(1.0, Color32::WHITE));
        };
        if let Some((old, from)) = self.radius {
            self.brush.radius = (old + (mouse.x - from.x) / point).clamp(0.5, 2000.0);
            ring(from, self.brush.radius * point);
            canvas::font(12.0);
            ui.painter().text(from, egui::Align2::CENTER_CENTER, format!("{:.0} px", self.brush.radius), canvas::font(13.0), Color32::WHITE);
            if stop {
                self.brush.radius = old;
            }
            if stop || pressed || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::F) && moved != egui::Vec2::ZERO) {
                self.radius = None;
            }
            return;
        }
        let w = c.world(mouse);
        let at = vec2(w.x, 1.0 - w.y) * size;
        let here = c.rect.contains(mouse) && on_top(ui, mouse);
        if here {
            ring(mouse, (self.brush.radius * point).max(1.5));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if here && pressed && l.stroke.is_none() {
            if mods.command {
                // take the colour under the mouse
                let p = (at / size - (at / size).floor()) * size;
                let q = l.pixels.get_pixel((p.x as u32).min(l.pixels.width() - 1), (p.y as u32).min(l.pixels.height() - 1)).0;
                let k = if l.source.colorspace == ColorSpace::Srgb { color::srgb8_to_linear([q[0], q[1], q[2]]) } else { [q[0], q[1], q[2]].map(|v| v as f32 / 255.0) };
                self.brush.color = [k[0], k[1], k[2], self.brush.color[3]];
                return;
            }
            l.stroke = Some(Line::new(&l.pixels, at));
        }
        let Some(s) = &mut l.stroke else { return };
        let erase = self.brush.erase != mods.shift;
        let b = Brush { erase, ..self.brush };
        // Escape: as before
        if stop {
            l.pixels = l.stroke.take().unwrap().before;
            l.texture.set(part(&l.pixels, [0, 0, l.pixels.width(), l.pixels.height()]), TextureOptions::LINEAR_REPEAT);
            return;
        }
        if let Some(a) = s.line(&mut l.pixels, at, &b, color(b.color), wrap).into_iter().reduce(join) {
            l.texture.set_partial([a[0] as usize, a[1] as usize], part(&l.pixels, a), TextureOptions::LINEAR_REPEAT);
            ui.ctx().request_repaint();
        }
        if !down {
            l.stroke = None;
            match encode(&l.pixels) {
                Ok(b) => {
                    let new = Arc::new(Image { packed: b.into(), ..(*l.source).clone() });
                    l.source = new.clone();
                    let name = l.name.clone();
                    app.finish_edit();
                    app.edit("Paint", |d| d.images[&name] = new);
                    app.finish_edit();
                }
                Err(e) => app.say(MessageKind::Error, e.to_string()),
            }
        }
    }
    pub fn header(&mut self, ui: &mut Ui, app: &App) {
        let b = &mut self.brush;
        let (id, r) = ui.allocate_space(v2(34.0, theme::ROW));
        let mut own = ui.new_child(egui::UiBuilder::new().max_rect(r));
        if let Some(c) = fields::color(&mut own, id, r, b.color, true, "Brush Color", None, &|| widgets::palette(&app.session.doc)).value {
            b.color = c;
        }
        for (name, v, spec, w) in [("Brush Radius", &mut b.radius, "0.5..2000 ~1..200 px .1", 84.0), ("Brush Strength", &mut b.strength, "0..1 ~0..1 .2", 60.0)] {
            let (_, r) = ui.allocate_space(v2(w, theme::ROW));
            let mut own = ui.new_child(egui::UiBuilder::new().id_salt(name).max_rect(r));
            if let Some(n) = num_at(&mut own, r, name, *v as f64, spec) {
                *v = n as f32;
            }
        }
    }
    pub fn panel(&mut self, ui: &mut Ui, app: &App) {
        let b = &mut self.brush;
        color_row(ui, app, "Color", b.color, true).into_iter().for_each(|c| b.color = c);
        num_row(ui, "Radius", b.radius as f64, "0.5..2000 ~1..200 px .1").into_iter().for_each(|v| b.radius = v as f32);
        num_row(ui, "Strength", b.strength as f64, "0..1 ~0..1 .2").into_iter().for_each(|v| b.strength = v as f32);
        num_row(ui, "Hardness", b.hardness as f64, "0..1 ~0..1 .2").into_iter().for_each(|v| b.hardness = v as f32);
        check_row(ui, "Erase", b.erase).into_iter().for_each(|v| b.erase = v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strokes() {
        let mut p = RgbaImage::from_pixel(64, 64, image::Rgba([255, 255, 255, 255]));
        let b = Brush { color: [0.0; 4], radius: 6.0, strength: 0.5, hardness: 1.0, erase: false };
        let mut s = Line::new(&p, vec2(10.0, 32.0));
        let a = s.line(&mut p, vec2(10.0, 32.0), &b, [0, 0, 0, 255], false).into_iter().reduce(join).unwrap();
        assert_eq!(a, [4, 26, 12, 12]);
        // over and over the same place: not darker than the strength
        for _ in 0..4 {
            s.line(&mut p, vec2(50.0, 32.0), &b, [0, 0, 0, 255], false);
            s.line(&mut p, vec2(10.0, 32.0), &b, [0, 0, 0, 255], false);
        }
        for x in 10..50 {
            assert_eq!(p.get_pixel(x, 32).0, [127, 127, 127, 255], "no gaps at {x}");
        }
        assert_eq!(p.get_pixel(30, 45).0[0], 255);
        // over the edge of a repeating picture
        let mut s = Line::new(&p, vec2(0.0, 0.0));
        s.line(&mut p, vec2(0.0, 0.0), &b, [200, 0, 0, 255], true);
        assert!([(1, 1), (62, 62), (1, 62), (62, 1)].iter().all(|(x, y)| p.get_pixel(*x, *y).0[1] < 200));
        assert_eq!(image::load_from_memory(&encode(&p).unwrap()).unwrap().into_rgba8(), p);
    }
}
