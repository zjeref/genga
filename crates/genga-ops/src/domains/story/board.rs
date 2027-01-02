//! Sheets that are put together from pictures, boxes and words.

use crate::*;
use image::{RgbImage, Rgba, RgbaImage, imageops};
use genga_anime::manga::draw::Canvas;
use genga_core::*;
use std::path::{Path, PathBuf};

pub const PAPER: [u8; 3] = [250, 249, 246];
pub const INK: [u8; 3] = [28, 30, 36];
pub const GREY: [u8; 3] = [112, 116, 126];
pub const RED: [u8; 3] = [214, 38, 38];
pub const GREEN: [u8; 3] = [18, 146, 70];
pub const BLUE: [u8; 3] = [30, 92, 200];

pub struct Board { pub canvas: Canvas, words: Doc }
impl Board {
    pub fn new(w: u32, h: u32, c: [u8; 3]) -> Board {
        Board { canvas: Canvas::new(w.max(1), h.max(1), c), words: Doc::empty() }
    }
    pub fn on(img: RgbImage) -> Board {
        Board { canvas: Canvas { img }, words: Doc::empty() }
    }
    pub fn picture(&mut self, img: &RgbImage, x: i64, y: i64) {
        imageops::replace(&mut self.canvas.img, img, x, y);
    }
    pub fn block(&mut self, [l, t, r, b]: [f32; 4], c: [u8; 3]) {
        self.canvas.fill(&[[l, t], [r, t], [r, b], [l, b]], c);
    }
    /// One line of text around a middle point; `size` = height of the letters in pixels.
    pub fn write(&mut self, text: &str, x: f32, y: f32, size: f32, c: [u8; 3]) {
        if text.trim().is_empty() { return }
        let (w, h) = (self.canvas.img.width() as f32, self.canvas.img.height() as f32);
        let c = c.map(|v| (v as f32 / 255.0).powf(2.2));
        let n = self.words.scene.strips.len();
        self.words.scene_mut().strips.push(Strip {
            name: format!("{n}"), channel: 1, frame_start: 0.0, frame_end: 1.0, mute: false, fade_in: 0.0, fade_out: 0.0,
            key: None, grade: None, kind: StripKind::Text(TextStrip { text: text.into(), size: size / h, outline: 0.0, color: [c[0], c[1], c[2], 1.0], location: Some([x / w, 1.0 - y / h]), ..Default::default() }),
        });
    }
    /// Text broken into lines of about `width` pixels, from `y` downwards; at most `most` lines. Returns where it ends.
    pub fn paragraph(&mut self, text: &str, x: f32, y: f32, width: f32, size: f32, most: usize, c: [u8; 3]) -> f32 {
        let mut lines = wrap(text, width / size);
        if lines.len() > most { lines.truncate(most); if let Some(l) = lines.last_mut() { l.push_str(" ...") } }
        for (i, l) in lines.iter().enumerate() { self.write(l, x, y + (i as f32 + 0.5) * size * 1.3, size, c) }
        y + lines.len() as f32 * size * 1.3
    }
    /// A number on a coloured plate; `x`, `y` = the plate's top left corner.
    pub fn plate(&mut self, text: &str, x: f32, y: f32, size: f32, c: [u8; 3]) {
        let w = wide(text) * size + size * 0.5;
        self.block([x, y, x + w, y + size * 1.3], c);
        self.write(text, x + w / 2.0, y + size * 0.65, size, [255; 3]);
    }
    pub fn done(self) -> RgbImage {
        let img = self.canvas.img;
        let mut out = RgbaImage::from_fn(img.width(), img.height(), |x, y| { let p = img.get_pixel(x, y).0; Rgba([p[0], p[1], p[2], 255]) });
        genga_video::Overlay::default().draw(&mut out, &self.words, 0.0);
        image::DynamicImage::ImageRgba8(out).into_rgb8()
    }
}
/// About how wide a text is, in letter heights.
pub fn wide(t: &str) -> f32 {
    t.chars().map(|c| match c { 'i' | 'l' | 'j' | '.' | ',' | '\'' | '!' | ':' | ';' | '|' | ' ' | 'I' => 0.3, 'm' | 'w' | 'M' | 'W' => 0.85, c if c as u32 > 0x2e80 => 1.0, c if c.is_uppercase() => 0.68, _ => 0.55 }).sum()
}
pub fn wrap(text: &str, width: f32) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for part in text.lines() {
        let mut line = String::new();
        for w in part.split_whitespace() {
            // languages without spaces break anywhere
            let pieces: Vec<String> = if w.chars().any(|c| c as u32 > 0x2e80) && wide(w) > width * 0.5 { w.chars().map(String::from).collect() } else { vec![w.into()] };
            for (i, p) in pieces.iter().enumerate() {
                let gap = if line.is_empty() || i > 0 { "" } else { " " };
                if !line.is_empty() && wide(&line) + wide(gap) + wide(p) > width { out.push(std::mem::take(&mut line)); line = p.clone() } else { line += gap; line += p }
            }
        }
        if !line.is_empty() { out.push(line) }
    }
    out
}
/// As large as fits into `w` x `h`, never larger than twice the original.
pub fn fit(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    let k = (w as f32 / img.width() as f32).min(h as f32 / img.height() as f32).min(2.0);
    let to = |v: u32| ((v as f32 * k).round() as u32).max(1);
    if (k - 1.0).abs() < 1e-3 { return img.clone() }
    if k < 1.0 { imageops::thumbnail(img, to(img.width()), to(img.height())) } else { imageops::resize(img, to(img.width()), to(img.height()), imageops::FilterType::CatmullRom) }
}
pub fn load(s: &Session, f: &str) -> Result<RgbImage> {
    let p = s.doc.resolve_path(f);
    let img = image::ImageReader::open(&p).map_err(|e| Error::io(&p, e))?.with_guessed_format().map_err(|e| Error::io(&p, e))?.decode().map_err(|e| Error::invalid(format!("cannot read the picture {}: {e}", p.display())))?;
    if !img.color().has_alpha() { return Ok(img.into_rgb8()) }
    // transparent means paper
    let a = img.into_rgba8();
    Ok(RgbImage::from_fn(a.width(), a.height(), |x, y| { let p = a.get_pixel(x, y).0; let k = p[3] as u32; image::Rgb([0, 1, 2].map(|i| ((p[i] as u32 * k + 255 * (255 - k)) / 255) as u8)) }))
}
/// Write a picture into the story's folder; returns the whole path.
pub fn save(s: &Session, img: &RgbImage, path: &str) -> Result<PathBuf> {
    let p = s.doc.resolve_path(path);
    write(img, &p)?;
    Ok(std::path::absolute(&p).unwrap_or(p))
}
pub fn write(img: &RgbImage, p: &Path) -> Result<()> {
    if let Some(d) = p.parent().filter(|d| !d.as_os_str().is_empty()) { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))? }
    // under another name first: a picture that is there is a whole one
    let part = p.with_extension("part");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&part).map_err(|e| Error::io(p, e))?);
    let r = if p.extension().is_some_and(|e| e == "jpg") { image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 90).encode_image(img) } else { img.write_with_encoder(image::codecs::png::PngEncoder::new_with_quality(&mut f, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Adaptive)) };
    r.map_err(|e| Error::other(format!("cannot write {}: {e}", p.display())))?;
    drop(f);
    std::fs::rename(&part, p).map_err(|e| Error::io(p, e))
}
pub fn text(p: &Path, t: &str) -> Result<()> {
    if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))? }
    std::fs::write(p, t).map_err(|e| Error::io(p, e))
}
