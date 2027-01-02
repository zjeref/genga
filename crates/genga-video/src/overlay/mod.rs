//! Everything that lies over the rendered picture.

mod draw;
mod effects;
mod text;

use crate::{
    Movie,
    strips::{Source, strips_at},
};
use draw::{Mips, fill};
use image::RgbaImage;
use genga_core::*;
use rayon::prelude::*;
use std::{collections::HashSet, path::PathBuf, sync::Arc};

/// Take the screen colour out of a picture.
pub fn cut(p: &mut RgbaImage, k: &ScreenKey) {
    p.par_chunks_mut(4 * 4096).for_each(|row| {
        // neighbours are often equal
        let mut last = ([0u8; 3], k.cut([0; 3]));
        for c in row.chunks_exact_mut(4) {
            let px = [c[0], c[1], c[2]];
            if last.0 != px { last = (px, k.cut(px)) }
            let a = (last.1[3] as u32 * c[3] as u32 / 255) as u8;
            c.copy_from_slice(&[last.1[0], last.1[1], last.1[2], a]);
        }
    });
}
/// Change the colours of a picture by a table.
pub fn paint(p: &mut RgbaImage, t: &ColorTable) {
    let f = |px: [u8; 3]| (t.at(Vec3::from(px.map(|v| v as f32 / 255.0))) * 255.0 + 0.5).to_array().map(|v| v.clamp(0.0, 255.0) as u8);
    p.par_chunks_mut(4 * 4096).for_each(|row| {
        let mut last = ([0u8; 3], f([0; 3]));
        for c in row.chunks_exact_mut(4) {
            let px = [c[0], c[1], c[2]];
            if last.0 != px { last = (px, f(px)) }
            c[..3].copy_from_slice(&last.1);
        }
    });
}
/// Draws the strips of a document over rendered frames: subtitles, titles, pictures, colour, screen
/// effects. Keeps fonts, images and movie readers between frames.
#[derive(Default)]
pub struct Overlay {
    fonts: Option<text::Fonts>,
    images: Vec<(Source, Option<ScreenKey>, Option<Arc<Grade>>, Mips)>,
    /// worked out once for each grade
    tables: Vec<(Arc<Grade>, Arc<ColorTable>)>,
    /// (file, offset) -> reader; `None` when it cannot be read
    movies: Vec<((PathBuf, u32), Option<Movie>)>,
    warned: HashSet<String>,
    new: Vec<String>,
    /// memory for effects
    spare: RgbaImage,
}
impl Overlay {
    /// Missing files become warnings, once each. SCENE strips need a renderer: see
    /// [`Overlay::draw_with`].
    pub fn draw(&mut self, picture: &mut RgbaImage, doc: &Doc, frame: f32) -> Vec<String> {
        self.draw_with(picture, doc, frame, vec![])
    }
    /// The same with pictures for SCENE strips (index of the strip, picture), rendered by the caller.
    pub fn draw_with(&mut self, picture: &mut RgbaImage, doc: &Doc, frame: f32, mut shots: Vec<(usize, RgbaImage)>) -> Vec<String> {
        let strips = strips_at(doc, frame);
        let mut order: Vec<usize> = (0..strips.len()).filter(|i| is_on(&strips[*i], frame)).collect();
        order.sort_by_key(|i| strips[*i].channel);
        for i in order {
            let s = &strips[i];
            let fade = fade(s, frame);
            if fade > 0.0 {
                let shot = shots.iter().position(|x| x.0 == i).map(|k| shots.swap_remove(k).1);
                self.strip(picture, doc, s, frame, fade, shot);
            }
        }
        std::mem::take(&mut self.new)
    }
    fn warn(&mut self, w: String) {
        if self.warned.insert(w.clone()) {
            self.new.push(w);
        }
    }
    fn strip(&mut self, p: &mut RgbaImage, doc: &Doc, s: &Strip, frame: f32, fade: f32, shot: Option<RgbaImage>) {
        let (w, h) = (p.width() as f32, p.height() as f32);
        match &s.kind {
            StripKind::Sound { .. } => {}
            StripKind::Text(t) => {
                let shown = if t.typewriter > 0.0 { ((frame - s.frame_start + 1.0) / t.typewriter).clamp(0.0, 1.0) } else { 1.0 };
                // text stays clear of cinema bars that come while it is on
                let bars = doc.scene.strips.iter().filter(|b| !b.mute && b.frame_start < s.frame_end && b.frame_end > s.frame_start);
                let bars = bars.map(|b| if let StripKind::Effect { effect: ScreenEffect::Letterbox, strength, .. } = b.kind { effects::bar(w, h, strength) } else { 0.0 }).fold(0.0, f32::max);
                let mut said = vec![];
                let drawn = self.fonts.get_or_insert_with(text::Fonts::new).picture(t, p.dimensions(), bars, shown, &mut |w| said.push(w));
                said.into_iter().for_each(|w| self.warn(format!("strip \"{}\": {w}", s.name)));
                if let Some(((x, y), l)) = drawn {
                    // name tags slide in with their fade
                    let slide = if t.style == TextStyle::LowerThird && frame < s.frame_start + s.fade_in { -(1.0 - fade).powi(2) * w * 0.03 } else { 0.0 };
                    l.over(p, (x + slide as i32, y), fade);
                }
            }
            StripKind::Image { image, location, scale, opacity } => match self.image(doc, image, s) {
                Ok(k) => {
                    let m = &mut self.images[k].3;
                    let (iw, ih) = (m.size().0 as f32, m.size().1 as f32);
                    // scale 1 fits into the frame
                    let k = (w / iw).min(h / ih) * scale;
                    let (dw, dh) = (iw * k, ih * k);
                    m.draw(p, [location[0] * w - dw / 2.0, (1.0 - location[1]) * h - dh / 2.0, dw, dh], (opacity * fade).min(1.0));
                }
                Err(e) => self.warn(format!("strip \"{}\" is not shown: {e}", s.name)),
            },
            StripKind::Movie { filepath, offset, opacity } => {
                let path = doc.resolve_path(filepath);
                let seconds = ((frame - s.frame_start) / doc.scene.fps.max(1e-3)) as f64 + offset.max(0.0) as f64;
                match self.movie(path, *offset, seconds) {
                    Ok(Some(f)) => {
                        let (iw, ih) = (f.width() as f32, f.height() as f32);
                        // covers the frame, cut at the sides or above and below
                        let k = (w / iw).max(h / ih);
                        let (dw, dh) = (iw * k, ih * k);
                        let mut f = (*f).clone();
                        self.dress(&mut f, s);
                        Mips::new(f).draw(p, [(w - dw) / 2.0, (h - dh) / 2.0, dw, dh], (opacity * fade).min(1.0));
                    }
                    Ok(None) => {}
                    Err(e) => self.warn(format!("strip \"{}\" is not shown: {e}", s.name)),
                }
            }
            StripKind::Scene { .. } => {
                if let Some(mut shot) = shot {
                    self.dress(&mut shot, s);
                    Mips::new(shot).draw(p, [0.0, 0.0, w, h], fade.min(1.0));
                }
            }
            StripKind::Color { color, opacity } => fill(p, color::linear_to_srgb8([color[0], color[1], color[2]]), (color[3] * opacity * fade).clamp(0.0, 1.0)),
            StripKind::Effect { effect, strength, color, center, seed, step } => effects::draw(
                p,
                &mut self.spare,
                &effects::Effect {
                    kind: *effect,
                    strength: strength * fade * color[3].clamp(0.0, 1.0),
                    color: color::linear_to_srgb8([color[0], color[1], color[2]]),
                    center: [center[0] * w, (1.0 - center[1]) * h],
                    seed: *seed,
                    drawing: ((frame - s.frame_start) / (*step).max(1) as f32).floor() as i64,
                    progress: ((frame - s.frame_start) / (s.frame_end - s.frame_start).max(1e-3)).clamp(0.0, 1.0),
                },
            ),
        }
    }
    /// Green screen out, colours changed: what the strip wants done to its own picture.
    fn dress(&mut self, p: &mut RgbaImage, s: &Strip) {
        if let Some(k) = &s.key { cut(p, k) }
        let Some(g) = &s.grade else { return };
        let t = match self.tables.iter().find(|t| Arc::ptr_eq(&t.0, g) || t.0 == *g) {
            Some(t) => t.1.clone(),
            None => {
                let t = Arc::new(g.table("", 33));
                if self.tables.len() > 16 { self.tables.clear() }
                self.tables.push((g.clone(), t.clone()));
                t
            }
        };
        paint(p, &t);
    }
    /// Index in `images`.
    fn image(&mut self, doc: &Doc, name: &str, s: &Strip) -> Result<usize> {
        let i = doc.image(name)?;
        let source = if !i.packed.is_empty() {
            Source::Packed(i.packed.clone())
        } else if let Some(g) = &i.generated {
            // made here; the name keeps two of them apart
            Source::File(format!("generated:{name}:{}x{}:{:?}:{}", g.width, g.height, g.color, g.uv_grid).into(), 0, std::time::SystemTime::UNIX_EPOCH)
        } else {
            Source::file(&doc.resolve_path(&i.filepath))?
        };
        if let Some(k) = self.images.iter().position(|x| x.0.same(&source) && x.1 == s.key && x.2 == s.grade) {
            return Ok(k);
        }
        let p = match (&source, &i.generated) {
            (Source::Packed(b), _) => image::load_from_memory(b).map_err(|e| Error::invalid(format!("image \"{name}\": {e}")))?.to_rgba8(),
            (_, Some(g)) => generated(g),
            (Source::File(f, ..), _) => {
                let b = std::fs::read(f).map_err(|e| Error::io(f, e))?;
                image::load_from_memory(&b).map_err(|e| Error::io(f, e))?.to_rgba8()
            }
        };
        if p.width() == 0 || p.height() == 0 {
            return Err(Error::invalid(format!("image \"{name}\" has no size")));
        }
        let mut p = p;
        self.dress(&mut p, s);
        // turning a knob leaves old versions behind
        if self.images.len() > 64 { self.images.clear() }
        self.images.push((source, s.key, s.grade.clone(), Mips::new(p)));
        Ok(self.images.len() - 1)
    }
    fn movie(&mut self, path: PathBuf, offset: f32, seconds: f64) -> Result<Option<std::sync::Arc<RgbaImage>>> {
        // the same film twice with different offsets would jump to and fro in one reader
        let key = (path, offset.to_bits());
        let k = match self.movies.iter().position(|m| m.0 == key) {
            Some(k) => k,
            None => {
                let (m, e) = match Movie::open(&key.0) {
                    Ok(m) => (Some(m), None),
                    Err(e) => (None, Some(e)),
                };
                if self.movies.len() >= 4 {
                    self.movies.remove(0);
                }
                self.movies.push((key, m));
                if let Some(e) = e {
                    return Err(e);
                }
                self.movies.len() - 1
            }
        };
        let Some(m) = &mut self.movies[k].1 else { return Ok(None) };
        m.at(seconds).map(Some)
    }
}
/// Is it playing? (Its end is exclusive.)
pub fn is_on(s: &Strip, frame: f32) -> bool {
    !s.mute && frame >= s.frame_start && frame < s.frame_end
}
/// 0..1 from the fades. The first frame of a fade is already a little visible, the last one of a
/// fade-out still is.
pub fn fade(s: &Strip, frame: f32) -> f32 {
    let ramp = |x: f32, len: f32| if len > 0.0 { ((x + 0.5) / (len + 0.5)).clamp(0.0, 1.0) } else { 1.0 };
    ramp(frame - s.frame_start, s.fade_in) * ramp(s.frame_end - 1.0 - frame, s.fade_out)
}
fn generated(g: &GeneratedImage) -> RgbaImage {
    let (w, h) = (g.width.clamp(1, 16384), g.height.clamp(1, 16384));
    let [r, gr, b] = color::linear_to_srgb8([g.color[0], g.color[1], g.color[2]]);
    let a = (g.color[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    RgbaImage::from_fn(w, h, |x, y| {
        let dark = g.uv_grid && (x / 32 + y / 32) % 2 == 1;
        let k = |v: u8| if dark { v / 2 } else { v };
        image::Rgba([k(r), k(gr), k(b), a])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    const GREY: Rgba<u8> = Rgba([90, 100, 110, 255]);
    fn doc(strips: Value) -> Doc {
        let mut d = Doc::empty();
        d.scene_mut().strips = serde_json::from_value(strips).unwrap();
        d
    }
    fn drawn(d: &Doc, frame: f32, w: u32, h: u32) -> (RgbaImage, Vec<String>) {
        let mut p = RgbaImage::from_pixel(w, h, GREY);
        let n = Overlay::default().draw(&mut p, d, frame);
        (p, n)
    }
    /// left, top, right, bottom of everything that changed
    fn changed(p: &RgbaImage) -> Option<[u32; 4]> {
        p.enumerate_pixels().filter(|(_, _, c)| **c != GREY).fold(None, |b, (x, y, _)| Some(b.map_or([x, y, x, y], |b: [u32; 4]| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])))
    }
    fn text(extra: Value) -> Value {
        let mut t = json!({"type": "TEXT", "name": "t", "frame_start": 10, "frame_end": 20, "text": "The quick brown fox jumps over the lazy dog and then it sleeps for a very long time"});
        t.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!([t])
    }

    #[test]
    fn subtitles_are_on_exactly_in_their_frames() {
        let d = doc(text(json!({})));
        for (f, on) in [(9.0, false), (10.0, true), (19.0, true), (19.9, true), (20.0, false)] {
            assert_eq!(changed(&drawn(&d, f, 640, 360).0).is_some(), on, "{f}");
        }
        let d = doc(text(json!({"mute": true})));
        assert!(changed(&drawn(&d, 12.0, 640, 360).0).is_none());
    }
    #[test]
    fn places_of_the_styles() {
        let place = |v: Value, w, h| changed(&drawn(&doc(text(v)), 12.0, w, h).0).unwrap().map(|v| v as f32);
        for (w, h) in [(640, 360), (360, 640)] {
            let (fw, fh) = (w as f32, h as f32);
            let s = place(json!({}), w, h);
            assert!(((s[0] + s[2]) / 2.0 - fw / 2.0).abs() < 4.0 && s[0] > fw * 0.05 && s[1] > fh * 0.45 && s[3] < fh * 0.95, "{s:?}");
            let s = place(json!({"style": "CAPTION"}), w, h);
            assert!(s[1] > fh * 0.04 && s[3] < fh * 0.5, "{s:?}");
            let s = place(json!({"style": "TITLE", "size": 0.1}), w, h);
            assert!(((s[1] + s[3]) / 2.0 - fh / 2.0).abs() < fh * 0.03, "{s:?}");
            let s = place(json!({"style": "LOWER_THIRD", "text": "Ann\nPilot"}), w, h);
            assert!(s[0] < fw * 0.08 && s[2] < fw * 0.6 && s[1] > fh * 0.5, "{s:?}");
            let s = place(json!({"text": "Hi", "location": [0.25, 0.75]}), w, h);
            assert!(((s[0] + s[2]) / 2.0 - fw * 0.25).abs() < 3.0 && ((s[1] + s[3]) / 2.0 - fh * 0.25).abs() < fh * 0.02, "{s:?}");
        }
        // far too much text still fits
        let s = place(json!({"text": "word ".repeat(600)}), 640, 360);
        assert!(s[1] > 1.0 && s[3] < 359.0, "{s:?}");
    }
    #[test]
    fn typewriter_and_fades() {
        let d = doc(text(json!({"text": "ABCDEFGHIJ", "typewriter": 10})));
        let width = |f: f32| changed(&drawn(&d, f, 640, 360).0).map_or(0, |b| b[2] - b[0]);
        let w: Vec<u32> = (10..20).map(|f| width(f as f32)).collect();
        assert!(w.windows(2).all(|w| w[1] > w[0]) && w[0] > 5, "one letter more each frame: {w:?}");
        let d = doc(json!([{"type": "COLOR", "name": "c", "frame_start": 1, "frame_end": 25, "fade_in": 8, "fade_out": 8, "color": [1, 1, 1, 1]}]));
        let v: Vec<u8> = (1..25).map(|f| drawn(&d, f as f32, 8, 8).0.get_pixel(3, 3)[0]).collect();
        assert!(v[..8].windows(2).all(|w| w[1] > w[0]) && v[8..16].iter().all(|v| *v == 255) && v[16..].windows(2).all(|w| w[1] < w[0]), "{v:?}");
        assert!(v[0] > 90 && v[23] > 90 && v[23] < 130, "{v:?}");
    }
    #[test]
    fn right_to_left_and_other_scripts() {
        // glyphs of the default font only: nothing here depends on installed fonts
        let (p, n) = drawn(&doc(text(json!({"text": "Привет, <i>мир</i> — ça va? Ωμέγα"}))), 12.0, 640, 360);
        assert!(changed(&p).is_some() && n.is_empty());
        for t in ["風が強く", "السلام عليكم", "नमस्ते", "😀", "\u{200b}", "a\u{0}b", "<i>", "", "\n\n"] {
            drawn(&doc(text(json!({"text": t}))), 12.0, 320, 180);
        }
        let (_, n) = drawn(&doc(text(json!({"font": "Intr"}))), 12.0, 320, 180);
        assert!(n[0].contains("Inter"), "{n:?}");
    }
    #[test]
    fn higher_channels_lie_on_top() {
        let c = |channel: u32, r: f32| json!({"type": "COLOR", "name": format!("{channel}"), "channel": channel, "frame_start": 1, "frame_end": 9, "color": [r, 0, 0, 1]});
        let top = |v: Value| drawn(&doc(v), 2.0, 4, 4).0.get_pixel(1, 1)[0];
        assert_eq!((top(json!([c(1, 0.0), c(2, 1.0)])), top(json!([c(2, 1.0), c(1, 0.0)])), top(json!([c(3, 0.0), c(2, 1.0)]))), (255, 255, 0));
    }
    #[test]
    fn pictures_and_missing_ones() {
        let mut d = doc(json!([
            {"type": "IMAGE", "name": "logo", "image": "logo", "frame_start": 1, "frame_end": 9, "location": [0.75, 0.75], "scale": 0.25},
            {"type": "IMAGE", "name": "lost", "image": "lgo", "frame_start": 1, "frame_end": 9},
            {"type": "MOVIE", "name": "film", "filepath": "nowhere.mp4", "frame_start": 1, "frame_end": 9}
        ]));
        let mut png = std::io::Cursor::new(vec![]);
        RgbaImage::from_pixel(50, 50, Rgba([0, 200, 0, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        d.add_image("logo", Image { packed: png.into_inner().into(), ..Default::default() });
        let mut p = RgbaImage::from_pixel(320, 200, GREY);
        let mut o = Overlay::default();
        let n = o.draw(&mut p, &d, 3.0);
        assert_eq!(changed(&p).unwrap(), [215, 25, 264, 74]);
        assert!(n.len() == 2 && n[0].contains("logo") && n[1].contains("nowhere.mp4"), "{n:?}");
        assert!(o.draw(&mut p, &d, 4.0).is_empty(), "warned once");
    }
    #[test]
    fn cinema_bars() {
        let bars = json!({"type": "EFFECT", "name": "b", "effect": "LETTERBOX", "frame_start": 10, "frame_end": 30, "fade_in": 4, "color": [0.0, 0.0, 0.0, 1.0]});
        let black = |frame: f32, w: u32, h: u32| {
            let p = drawn(&doc(json!([bars])), frame, w, h).0;
            let rows: Vec<bool> = (0..h).map(|y| p.get_pixel(w / 2, y)[0] < 10).collect();
            let top = rows.iter().take_while(|b| **b).count();
            assert_eq!(top, rows.iter().rev().take_while(|b| **b).count());
            top
        };
        assert_eq!((black(9.0, 1280, 720), black(20.0, 1280, 720)), (0, 92));
        assert!((1..92).contains(&black(11.0, 1280, 720)));
        assert_eq!(black(20.0, 720, 1280), 102);
        // subtitles stay inside of the picture, also before the bars come
        let line = json!({"type": "TEXT", "name": "t", "text": "Hi there", "frame_start": 1, "frame_end": 30});
        let at = |frame: f32| {
            let (p, _) = drawn(&doc(json!([bars, line])), frame, 1280, 720);
            (0..720).rev().find(|y| (0..1280).any(|x| p.get_pixel(x, *y)[0] > 200)).unwrap()
        };
        assert!(at(5.0) == at(20.0) && at(5.0) < 720 - 92 && at(5.0) > 580, "{} {}", at(5.0), at(20.0));
    }
    #[test]
    fn effects_hold_repeat_and_survive_anything() {
        let kinds = ["FOCUS_LINES", "SPEED_LINES", "IMPACT_FRAME", "FLASH", "SHAKE", "ZOOM_BLUR", "OLD_FILM", "GLITCH", "LETTERBOX"];
        let base = RgbaImage::from_fn(160, 90, |x, y| Rgba([(x * 255 / 159) as u8, (y * 255 / 89) as u8, 120, 255]));
        for k in kinds {
            let at = |frame: f32, seed: u32| {
                let d = doc(json!([{"type": "EFFECT", "name": k, "effect": k, "frame_start": 1, "frame_end": 40, "step": 3, "seed": seed}]));
                let mut p = base.clone();
                Overlay::default().draw(&mut p, &d, frame);
                p
            };
            assert_ne!(at(4.0, 1), base, "{k} does something");
            assert_eq!(at(4.0, 1), at(4.0, 1), "{k} repeats");
            assert!(at(4.0, 1).pixels().all(|p| p[3] == 255), "{k} stays opaque");
            if !["FLASH", "ZOOM_BLUR", "LETTERBOX"].contains(&k) {
                assert_eq!(at(4.0, 1), at(6.0, 1), "{k} is held");
                assert_ne!(at(4.0, 1), at(7.0, 1), "{k} changes");
                assert_ne!(at(4.0, 1), at(4.0, 2), "{k} follows the seed");
            }
            for (w, h) in [(1, 1), (3, 200), (200, 2)] {
                for strength in [0.0, 1.0, 50.0] {
                    let d = doc(json!([{"type": "EFFECT", "name": k, "effect": k, "frame_start": 1, "frame_end": 40, "strength": strength, "center": [-3.0, 0.5]}]));
                    let mut p = RgbaImage::from_pixel(w, h, Rgba([9, 9, 9, 120]));
                    Overlay::default().draw(&mut p, &d, 5.0);
                }
            }
        }
    }
    #[test]
    fn a_transparent_film_stays_transparent() {
        let d = doc(json!([{"type": "TEXT", "name": "t", "text": "Hi", "size": 0.2, "frame_start": 1, "frame_end": 9}, {"type": "EFFECT", "name": "s", "effect": "SHAKE", "frame_start": 1, "frame_end": 9}]));
        let mut p = RgbaImage::new(320, 180);
        Overlay::default().draw(&mut p, &d, 2.0);
        assert_eq!(p.get_pixel(10, 10)[3], 0);
        assert!(p.pixels().any(|p| p[3] == 255 && p[0] > 250), "solid white letters");
        assert!(p.pixels().filter(|p| p[3] == 0).count() > 320 * 180 * 9 / 10);
    }
}
