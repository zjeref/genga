//! Writing and drawing on finished pictures: names, captions, grids of small pictures.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{Rgb, RgbImage};
use genga_core::*;
use std::sync::OnceLock;

fn font() -> &'static FontRef<'static> {
    static F: OnceLock<FontRef<'static>> = OnceLock::new();
    F.get_or_init(|| FontRef::try_from_slice(genga_fonts::INTER).expect("the bundled font is fine"))
}
pub fn text_width(text: &str, size: f32) -> f32 {
    let f = font().as_scaled(PxScale::from(size));
    text.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
}
fn mix(img: &mut RgbImage, x: i32, y: i32, c: [u8; 3], a: f32) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        let p = img.get_pixel_mut(x as u32, y as u32);
        *p = Rgb(std::array::from_fn(|i| (p[i] as f32 + (c[i] as f32 - p[i] as f32) * a.clamp(0.0, 1.0)).round() as u8));
    }
}
/// `x`, `y`: left end of the line's top.
pub fn text(img: &mut RgbImage, x: f32, y: f32, text: &str, size: f32, c: [u8; 3]) {
    let f = font().as_scaled(PxScale::from(size));
    let mut at = x;
    for ch in text.chars() {
        let id = f.glyph_id(ch);
        if let Some(o) = font().outline_glyph(id.with_scale_and_position(size, ab_glyph::point(at, y + f.ascent()))) {
            let b = o.px_bounds();
            o.draw(|gx, gy, a| mix(img, b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, c, a * 1.15));
        }
        at += f.h_advance(id);
    }
}
pub fn rect(img: &mut RgbImage, x: i32, y: i32, w: i32, h: i32, c: [u8; 3], a: f32) {
    for j in y..y + h {
        for i in x..x + w {
            mix(img, i, j, c, a);
        }
    }
}
/// Text on a dark plate. Returns the plate: x, y, width, height.
pub fn tag(img: &mut RgbImage, x: i32, y: i32, s: &str, size: f32) -> [i32; 4] {
    let (w, h) = (text_width(s, size) as i32 + 9, (size * 1.22) as i32 + 3);
    rect(img, x, y, w, h, [16, 18, 24], 0.78);
    text(img, x as f32 + 4.5, y as f32 + 1.0, s, size, [240, 242, 246]);
    [x, y, w, h]
}
/// A smooth line `width` pixels wide.
pub fn line(img: &mut RgbImage, a: Vec2, b: Vec2, width: f32, c: [u8; 3], alpha: f32) {
    let big = vec2(img.width() as f32, img.height() as f32) + 50.0;
    let Some((a, b)) = clip(a, b, Vec2::splat(-50.0), big) else { return };
    let n = ((b - a).length() * 1.5).ceil().max(1.0);
    let r = width * 0.5;
    let mut last = (i32::MIN, 0);
    for k in 0..=n as usize {
        let p = a.lerp(b, k as f32 / n);
        let at = (p.x as i32, p.y as i32);
        if at == last {
            continue;
        }
        last = at;
        if width <= 1.2 {
            mix(img, p.x as i32, p.y as i32, c, alpha);
            continue;
        }
        for y in (p.y - r) as i32..=(p.y + r) as i32 {
            for x in (p.x - r) as i32..=(p.x + r) as i32 {
                if (vec2(x as f32 + 0.5, y as f32 + 0.5) - p).length() <= r + 0.3 {
                    mix(img, x, y, c, alpha);
                }
            }
        }
    }
}
/// The part of a line inside a box.
fn clip(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2) -> Option<(Vec2, Vec2)> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let d = b - a;
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for k in 0..2 {
        if d[k].abs() < 1e-9 {
            if a[k] < lo[k] || a[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (p, q) = ((lo[k] - a[k]) / d[k], (hi[k] - a[k]) / d[k]);
        (t0, t1) = (t0.max(p.min(q)), t1.min(p.max(q)));
    }
    (t0 < t1).then(|| (a + d * t0, a + d * t1))
}
pub fn dot(img: &mut RgbImage, p: Vec2, r: f32, c: [u8; 3]) {
    for y in (p.y - r - 1.0) as i32..=(p.y + r + 1.0) as i32 {
        for x in (p.x - r - 1.0) as i32..=(p.x + r + 1.0) as i32 {
            let d = (vec2(x as f32 + 0.5, y as f32 + 0.5) - p).length();
            mix(img, x, y, c, r + 0.5 - d);
        }
    }
}

/// Pictures of one size side by side, each with a caption.
pub fn sheet(cells: &[(String, RgbImage)], columns: usize) -> RgbImage {
    let Some((_, first)) = cells.first() else { return RgbImage::new(1, 1) };
    let (w, h, gap) = (first.width(), first.height(), 4);
    let columns = columns.clamp(1, cells.len());
    let rows = cells.len().div_ceil(columns) as u32;
    let mut out = RgbImage::from_pixel(columns as u32 * (w + gap) - gap, rows * (h + gap) - gap, Rgb([12, 13, 16]));
    for (i, (caption, img)) in cells.iter().enumerate() {
        let (x, y) = ((i % columns) as u32 * (w + gap), (i / columns) as u32 * (h + gap));
        image::imageops::replace(&mut out, img, x as i64, y as i64);
        if !caption.is_empty() {
            tag(&mut out, x as i32 + 5, y as i32 + 5, caption, (h as f32 * 0.045).clamp(12.0, 17.0));
        }
    }
    out
}

/// JPEG or PNG, whichever is smaller; never more than about 1.2 million pixels.
pub fn encode(img: &RgbImage) -> Vec<u8> {
    let px = img.width() as f32 * img.height() as f32;
    if px > 1.25e6 {
        return encode(&shrink(img, (1.2e6 / px).sqrt()));
    }
    let (jpeg, png) = rayon::join(
        || {
            let mut v = vec![];
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut v, 87).encode_image(img).map(|_| v)
        },
        || {
            let mut v = vec![];
            let e = image::codecs::png::PngEncoder::new_with_quality(&mut v, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Adaptive);
            img.write_with_encoder(e).map(|_| v)
        },
    );
    match (jpeg, png) {
        (Ok(a), Ok(b)) if b.len() < a.len() => b,
        (Ok(a), _) => a,
        (_, b) => b.unwrap_or_default(),
    }
}
pub fn shrink(img: &RgbImage, f: f32) -> RgbImage {
    let s = |v: u32| ((v as f32 * f).round() as u32).max(1);
    image::imageops::resize(img, s(img.width()), s(img.height()), image::imageops::FilterType::Triangle)
}
/// Without transparency: see-through parts show a grey check pattern.
pub fn flatten(img: &image::RgbaImage) -> RgbImage {
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        let back = if (x / 12 + y / 12) % 2 == 0 { 96.0 } else { 120.0 };
        let a = p[3] as f32 / 255.0;
        Rgb([0, 1, 2].map(|i| (back + (p[i] as f32 - back) * a).round() as u8))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines_far_outside_cost_nothing() {
        let mut i = RgbImage::new(50, 50);
        line(&mut i, vec2(-1e9, 25.0), vec2(1e9, 25.0), 1.0, [255; 3], 1.0);
        assert_eq!(i.get_pixel(20, 25)[0], 255);
        line(&mut i, vec2(f32::NAN, 0.0), vec2(1.0, 1.0), 1.0, [255; 3], 1.0);
        tag(&mut i, 40, 45, "text that runs out of the picture", 14.0);
    }
    #[test]
    fn big_pictures_are_scaled_down() {
        let b = encode(&RgbImage::new(4000, 2000));
        let i = image::load_from_memory(&b).unwrap();
        assert!(i.width() * i.height() <= 1_250_000 && i.width().abs_diff(i.height() * 2) < 2, "{}x{}", i.width(), i.height());
    }
}
