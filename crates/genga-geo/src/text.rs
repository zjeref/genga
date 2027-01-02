//! 3D text: layout (any script, both directions, wrapping, alignment) and letters as solids.

use crate::solid::{self, Raw};
use crate::{curve, fill};
use genga_core::glam::{DVec2, dvec2};
use genga_core::*;
use rayon::prelude::*;
use rustybuzz::{Direction, Feature, UnicodeBuffer, ttf_parser};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use unicode_script::{Script, UnicodeScript};

/// Letters as a mesh in the XY plane, extruded along Z, with alignment, wrapping and bevel.
pub fn to_mesh(t: &TextData) -> Result<Mesh> {
    to_mesh_with_warnings(t).map(|x| x.0)
}

/// The same, also telling what could not be drawn: characters that no font has, a missing font.
pub fn to_mesh_with_warnings(t: &TextData) -> Result<(Mesh, Vec<String>)> {
    let mut warnings = vec![];
    let font = match Font::load(t.font.as_deref(), t.bold, t.italic) {
        Ok(f) => f,
        Err(e) => {
            warnings.push(format!("{e}; using {} instead", genga_fonts::DEFAULT_FAMILY));
            Font::load(None, t.bold, t.italic)?
        }
    };
    let size = if t.size.is_finite() { t.size.max(0.0) as f64 } else { 0.0 };
    let mut mesh = Mesh { materials: t.materials.clone(), ..Default::default() };
    if size == 0.0 || t.body.trim().is_empty() {
        return Ok((mesh, warnings));
    }
    let mut missing = BTreeSet::new();
    let glyphs = layout(t, &font, size, &mut missing)?;
    if !missing.is_empty() {
        let list: Vec<String> = missing.iter().take(20).map(|c| format!("{c} (U+{:04X})", *c as u32)).collect();
        warnings.push(format!("no font has an outline for {}{}; left out", list.join(", "), if missing.len() > 20 { " and more" } else { "" }));
    }

    let shape = Shape { size, extrude: finite(t.extrude).max(0.0), depth: finite(t.bevel_depth).max(0.0), resolution: t.bevel_resolution.min(32), offset: finite(t.offset) };
    let mut kinds: Vec<(usize, u16)> = glyphs.iter().map(|g| (g.font.id, g.glyph)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let fonts: HashMap<usize, &Arc<Font>> = glyphs.iter().map(|g| (g.font.id, &g.font)).collect();
    let solids: HashMap<(usize, u16), Arc<Raw>> = kinds.par_iter().map(|k| (*k, shape.glyph(fonts[&k.0], k.1))).collect();

    let mut out = Raw::default();
    let shear = finite(t.shear) as f32;
    for g in &glyphs {
        let raw = &solids[&(g.font.id, g.glyph)];
        let at = g.at.as_vec2();
        let first = out.uv.len();
        out.append(raw, |p| vec3(p.x + shear * (p.y + g.rise as f32) + at.x, p.y + at.y, p.z));
        let uv = at / size as f32;
        out.uv[first..].iter_mut().for_each(|t| *t += uv);
    }
    if !out.offsets.is_empty() {
        let materials = std::mem::take(&mut mesh.materials);
        mesh = out.finish();
        mesh.materials = materials;
    }
    Ok((mesh, warnings))
}
fn finite(x: f32) -> f64 {
    if x.is_finite() { x as f64 } else { 0.0 }
}

// ---------------------------------------------------------------- fonts

/// The font of a text for programs that draw the letters themselves.
pub struct FontFile {
    pub data: Vec<u8>,
    /// these programs make size 1 as high as the box around all letters; what to multiply their size with
    pub grow: f32,
}
/// `None` when the letters are slanted, thickened or picked out of a collection, which only Genga does.
pub fn font_file(t: &TextData) -> Option<FontFile> {
    let f = Font::load(t.font.as_deref(), t.bold, t.italic).ok()?;
    let data = f.data.as_ref().as_ref().to_vec();
    let box_of = ttf_parser::Face::parse(&data, f.index).ok()?;
    let (em, high) = (box_of.units_per_em() as f64, box_of.global_bounding_box().height() as f64);
    // a variable font shows its regular weight elsewhere
    (f.index == 0 && f.slant == 0.0 && f.embolden == 0.0 && !(t.bold && box_of.is_variable())).then(|| FontFile { grow: (f.scale * high.max(em * 0.5)) as f32, data })
}

struct Font {
    id: usize,
    data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    index: u32,
    weight: u16,
    /// text size 1 -> length of one font unit
    scale: f64,
    /// above and below the baseline, for size 1
    ascent: f64,
    descent: f64,
    /// slant and thicken a font that has no italic or bold style of its own (in font units)
    slant: f64,
    embolden: f64,
}
impl Font {
    fn load(name: Option<&str>, bold: bool, italic: bool) -> Result<Arc<Font>> {
        type Key = (String, bool, bool);
        static FONTS: Mutex<Vec<(Key, Arc<Font>)>> = Mutex::new(vec![]);
        let key = (name.unwrap_or("").to_string(), bold, italic);
        let mut fonts = FONTS.lock().unwrap();
        if let Some(f) = fonts.iter().find(|f| f.0 == key) {
            return Ok(f.1.clone());
        }
        let face = genga_fonts::find(name, bold, italic)?;
        let bytes: &[u8] = face.data.as_ref().as_ref();
        let f = ttf_parser::Face::parse(bytes, face.index).map_err(|e| Error::invalid(format!("the font \"{}\" cannot be read: {e}", face.family)))?;
        let em = f.units_per_em() as f64;
        let (scale, ascent, descent) = if face.family == genga_fonts::DEFAULT_FAMILY {
            // capitals as high as those of Blender's built-in font
            (0.682 / f.capital_height().map_or(0.7275 * em, |c| c as f64), 0.8, 0.2)
        } else {
            // Blender's rule: size 1 is the height of the box around all letters
            let b = f.global_bounding_box();
            let s = 1.0 / (b.height() as f64).max(em * 0.5);
            (s, f.ascender() as f64 * s, -(f.descender() as f64) * s)
        };
        let weights = f.variation_axes().into_iter().any(|a| a.tag == ttf_parser::Tag::from_bytes(b"wght"));
        let font = Arc::new(Font {
            id: fonts.len(),
            data: face.data.clone(),
            index: face.index,
            weight: face.weight,
            scale,
            ascent,
            descent,
            slant: if italic && !f.is_italic() && !f.is_oblique() { 0.2 } else { 0.0 },
            embolden: if bold && !weights && !f.is_bold() && f.weight().to_number() < 600 { em * 0.018 } else { 0.0 },
        });
        fonts.push((key, font.clone()));
        Ok(font)
    }
    fn face(&self) -> Option<rustybuzz::Face<'_>> {
        let mut f = rustybuzz::Face::from_slice(self.data.as_ref().as_ref(), self.index)?;
        f.set_variations(&[rustybuzz::Variation { tag: ttf_parser::Tag::from_bytes(b"wght"), value: self.weight as f32 }]);
        Some(f)
    }
}
/// Fonts to try for characters that the chosen one does not have, best first.
fn substitutes(script: Script) -> &'static [&'static str] {
    use Script::*;
    match script {
        Devanagari | Bengali | Gurmukhi | Gujarati | Oriya | Tamil | Telugu | Kannada | Malayalam | Sinhala => {
            &["Nirmala UI", "Nirmala Text", "Noto Sans Devanagari", "Noto Sans Bengali", "Noto Sans Gurmukhi", "Noto Sans Gujarati", "Noto Sans Oriya", "Noto Sans Tamil", "Noto Sans Telugu", "Noto Sans Kannada", "Noto Sans Malayalam", "Noto Sans Sinhala", "Mangal", "Lohit Devanagari", "Kohinoor Devanagari", "FreeSans"]
        }
        Hiragana | Katakana => &["Yu Gothic", "Yu Gothic UI", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP", "Hiragino Sans", "MS Gothic"],
        Hangul => &["Malgun Gothic", "Noto Sans CJK KR", "Noto Sans KR", "Apple SD Gothic Neo"],
        Han | Bopomofo => &["Microsoft YaHei", "Yu Gothic", "Noto Sans CJK SC", "Noto Sans SC", "PingFang SC", "SimSun", "WenQuanYi Micro Hei"],
        Arabic | Hebrew | Syriac | Thaana => &["Segoe UI", "Arial", "Noto Sans Arabic", "Noto Sans Hebrew", "Noto Naskh Arabic", "Geeza Pro", "Tahoma", "DejaVu Sans"],
        Thai | Lao | Khmer | Myanmar => &["Leelawadee UI", "Myanmar Text", "Noto Sans Thai", "Noto Sans Lao", "Noto Sans Khmer", "Noto Sans Myanmar", "Tahoma", "Thonburi"],
        Ethiopic | Tifinagh | Vai => &["Ebrima", "Noto Sans Ethiopic"],
        Cherokee | Canadian_Aboriginal => &["Gadugi", "Noto Sans Cherokee"],
        _ => &["Segoe UI", "Segoe UI Symbol", "Segoe UI Emoji", "Segoe UI Historic", "Noto Sans", "Noto Sans Symbols", "Noto Sans Symbols 2", "Noto Sans Math", "Noto Emoji", "DejaVu Sans", "FreeSans", "Arial Unicode MS", "Cambria Math", "Arial"],
    }
}
/// A font with an outline for this character.
fn font_for(c: char, script: Script, bold: bool, italic: bool) -> Option<Arc<Font>> {
    static KNOWN: Mutex<Option<HashMap<(char, bool, bool), Option<Arc<Font>>>>> = Mutex::new(None);
    if let Some(f) = KNOWN.lock().unwrap().get_or_insert_default().get(&(c, bold, italic)) {
        return f.clone();
    }
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    let installed = FAMILIES.get_or_init(genga_fonts::families);
    let general = substitutes(Script::Common);
    let found = substitutes(script).iter().chain(if script == Script::Common { &[][..] } else { general }).filter(|n| installed.iter().any(|f| f == *n)).find_map(|n| {
        let font = Font::load(Some(n), bold, italic).ok()?;
        let has = font.face().is_some_and(|f| f.glyph_index(c).is_some_and(|g| c.is_whitespace() || f.outline_glyph(g, &mut Outline::default()).is_some()));
        has.then_some(font)
    });
    KNOWN.lock().unwrap().get_or_insert_default().insert((c, bold, italic), found.clone());
    found
}

// ---------------------------------------------------------------- layout

struct Placed {
    font: Arc<Font>,
    glyph: u16,
    at: DVec2,
    /// height above its line's baseline
    rise: f64,
}
/// Characters that share font, script and direction, as a byte range.
struct Run {
    start: usize,
    end: usize,
    font: Arc<Font>,
    script: Script,
}

fn layout(t: &TextData, main: &Arc<Font>, size: f64, missing: &mut BTreeSet<char>) -> Result<Vec<Placed>> {
    let body: String = t.body.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}', '\u{b}'], "\n").replace('\t', "    ");
    let letter = (finite(t.space_character) - 1.0) * 0.5 * size;
    let word = finite(t.space_word).max(0.0);
    let width = finite(t.width).max(0.0);
    let main_face = main.face().ok_or_else(|| Error::invalid("the font cannot be read"))?;
    let has = |c: char| main_face.glyph_index(c).is_some();

    let mut lines: Vec<(Vec<(Arc<Font>, u16, DVec2)>, f64)> = vec![];
    let shaper = Shaper { letter, word, size, plain: t.space_character == 1.0 };
    for paragraph in body.split('\n') {
        let text: String = paragraph.chars().filter(|c| !c.is_control()).collect();
        // fonts and scripts
        let mut runs: Vec<Run> = vec![];
        let mut script = text.chars().map(|c| c.script()).find(|s| !matches!(s, Script::Common | Script::Inherited | Script::Unknown)).unwrap_or(Script::Latin);
        for (i, c) in text.char_indices() {
            let own = c.script();
            let joins = matches!(own, Script::Inherited) || matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}');
            if !matches!(own, Script::Common | Script::Inherited | Script::Unknown) {
                script = own;
            }
            let font = if joins && !runs.is_empty() && runs[runs.len() - 1].end == i {
                runs[runs.len() - 1].font.clone()
            } else if has(c) {
                main.clone()
            } else if let Some(f) = font_for(c, own, t.bold, t.italic) {
                f
            } else {
                if !joins && !c.is_whitespace() {
                    missing.insert(c);
                }
                continue;
            };
            let end = i + c.len_utf8();
            match runs.last_mut() {
                Some(r) if r.end == i && r.font.id == font.id && r.script == script => r.end = end,
                _ => runs.push(Run { start: i, end, font, script }),
            }
        }
        let bidi = unicode_bidi::BidiInfo::new(&text, None);
        let Some(para) = bidi.paragraphs.first() else {
            lines.push((vec![], 0.0));
            continue;
        };
        // where to wrap
        let mut breaks: Vec<std::ops::Range<usize>> = vec![];
        if width > 0.0 {
            let mut advance = vec![0.0f64; text.len()];
            for r in &runs {
                // split by direction as well, so that clusters get their real widths
                let mut s = r.start;
                while s < r.end {
                    let level = bidi.levels[s];
                    let mut e = s;
                    while e < r.end && bidi.levels[e] == level {
                        e += 1;
                    }
                    shaper.shape(&text[s..e], &r.font, r.script, level.is_rtl(), |at, _, _, adv| advance[s + at] += adv)?;
                    s = e;
                }
            }
            let stops: Vec<usize> = unicode_linebreak::linebreaks(&text).map(|b| b.0).collect();
            let (mut start, mut at, mut line) = (0usize, 0usize, 0.0f64);
            for stop in stops {
                let word: f64 = advance[at..stop].iter().sum();
                let solid: f64 = advance[at..at + text[at..stop].trim_end().len()].iter().sum();
                if line > 0.0 && line + solid > width * (1.0 + 1e-6) {
                    breaks.push(start..at);
                    (start, line) = (at, 0.0);
                }
                if solid > width && line == 0.0 {
                    // a word longer than the line is broken where it must
                    for (i, c) in text[at..stop].char_indices() {
                        let a = advance[at + i];
                        if line > 0.0 && line + a > width && !c.is_whitespace() && a > 0.0 {
                            breaks.push(start..at + i);
                            (start, line) = (at + i, 0.0);
                        }
                        line += a;
                    }
                } else {
                    line += word;
                }
                at = stop;
            }
            breaks.push(start..text.len());
        } else {
            breaks.push(0..text.len());
        }
        // draw line by line in visual order
        for range in breaks {
            let trimmed = range.start..range.start + text[range.clone()].trim_end().len();
            let mut glyphs = vec![];
            let mut pen = 0.0;
            if !trimmed.is_empty() {
                let (levels, order) = bidi.visual_runs(para, trimmed);
                for part in order {
                    let rtl = levels[part.start].is_rtl();
                    let mut pieces: Vec<(usize, usize, &Run)> = runs.iter().filter(|r| r.end > part.start && r.start < part.end).map(|r| (r.start.max(part.start), r.end.min(part.end), r)).collect();
                    if rtl {
                        pieces.reverse();
                    }
                    for (s, e, r) in pieces {
                        shaper.shape(&text[s..e], &r.font, r.script, rtl, |_, glyph, offset, adv| {
                            glyphs.push((r.font.clone(), glyph, dvec2(pen + offset.x, offset.y)));
                            pen += adv;
                        })?;
                    }
                }
            }
            lines.push((glyphs, pen));
        }
    }

    let step = size * finite(t.space_line);
    let below = step * (lines.len() - 1) as f64;
    let (ascent, descent) = (main.ascent * size, main.descent * size);
    let first = match t.align_y {
        AlignY::TopBaseline => 0.0,
        AlignY::Top => -ascent,
        AlignY::Center => (below - ascent + descent) * 0.5,
        AlignY::Bottom => below + descent,
    };
    let mut out = vec![];
    for (i, (glyphs, line)) in lines.into_iter().enumerate() {
        let x = match t.align_x {
            AlignX::Left => 0.0,
            AlignX::Center => (width - line) * 0.5,
            AlignX::Right => width - line,
        };
        let y = first - step * i as f64;
        out.extend(glyphs.into_iter().map(|(font, glyph, p)| Placed { font, glyph, rise: p.y, at: p + dvec2(x, y) }));
    }
    Ok(out)
}

struct Shaper {
    letter: f64,
    word: f64,
    size: f64,
    /// ligatures only make sense at normal letter spacing
    plain: bool,
}
impl Shaper {
    /// Calls `out(byte offset, glyph, offset, advance)` in visual order.
    fn shape(&self, text: &str, font: &Font, script: Script, rtl: bool, mut out: impl FnMut(usize, u16, DVec2, f64)) -> Result<()> {
        let face = font.face().ok_or_else(|| Error::invalid("the font cannot be read"))?;
        let mut b = UnicodeBuffer::new();
        b.push_str(text);
        b.set_direction(if rtl { Direction::RightToLeft } else { Direction::LeftToRight });
        if let Some(s) = rustybuzz::Script::from_iso15924_tag(ttf_parser::Tag::from_bytes_lossy(script.short_name().as_bytes())) {
            b.set_script(s);
        }
        b.guess_segment_properties();
        let off = |tag: &[u8; 4]| Feature::new(ttf_parser::Tag::from_bytes(tag), 0, ..);
        let features = if self.plain { vec![] } else { vec![off(b"liga"), off(b"clig")] };
        let shaped = rustybuzz::shape(&face, &features, b);
        let k = font.scale * self.size;
        for (i, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let at = i.cluster as usize;
            let mut advance = p.x_advance as f64 * k;
            if text[at..].starts_with([' ', '\u{a0}']) {
                advance *= self.word;
            }
            if p.x_advance != 0 {
                advance += self.letter;
            }
            if i.glyph_id != 0 {
                out(at, i.glyph_id as u16, dvec2(p.x_offset as f64, p.y_offset as f64) * k, advance);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- letters

/// Outline in font units, curves cut into short lines.
#[derive(Default)]
struct Outline {
    contours: Vec<Vec<DVec2>>,
    tolerance: f64,
}
impl Outline {
    fn last(&self) -> DVec2 {
        self.contours.last().and_then(|c| c.last()).copied().unwrap_or(DVec2::ZERO)
    }
    fn push(&mut self, p: DVec2) {
        if let Some(c) = self.contours.last_mut() {
            c.push(p);
        }
    }
    fn steps(&self, bend: f64) -> usize {
        ((bend / (8.0 * self.tolerance.max(1e-9))).sqrt().ceil() as usize).clamp(2, 32)
    }
}
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(vec![dvec2(x as f64, y as f64)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(dvec2(x as f64, y as f64));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.last(), dvec2(x1 as f64, y1 as f64), dvec2(x as f64, y as f64));
        let n = self.steps((a - b * 2.0 + c).length() * 2.0);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            self.push(a.lerp(b, t).lerp(b.lerp(c, t), t));
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.last(), dvec2(x1 as f64, y1 as f64), dvec2(x2 as f64, y2 as f64), dvec2(x as f64, y as f64));
        let n = self.steps(6.0 * (a - b * 2.0 + c).length().max((b - c * 2.0 + d).length()));
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let (p, q, r) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            self.push(p.lerp(q, t).lerp(q.lerp(r, t), t));
        }
    }
    fn close(&mut self) {}
}

/// What turns outlines into solids.
#[derive(Clone, Copy)]
struct Shape {
    size: f64,
    extrude: f64,
    depth: f64,
    resolution: u32,
    offset: f64,
}
impl Shape {
    fn glyph(&self, font: &Font, glyph: u16) -> Arc<Raw> {
        type Key = (usize, u16, [u64; 4], u32);
        static GLYPHS: Mutex<Option<HashMap<Key, Arc<Raw>>>> = Mutex::new(None);
        let key = (font.id, glyph, [self.size, self.extrude, self.depth, self.offset].map(f64::to_bits), self.resolution);
        if let Some(g) = GLYPHS.lock().unwrap().get_or_insert_default().get(&key) {
            return g.clone();
        }
        let raw = Arc::new(self.build(font, glyph));
        let mut cache = GLYPHS.lock().unwrap();
        let cache = cache.get_or_insert_default();
        if cache.len() > 5000 {
            cache.clear();
        }
        cache.insert(key, raw.clone());
        raw
    }
    fn build(&self, font: &Font, glyph: u16) -> Raw {
        let Some(face) = font.face() else { return Raw::default() };
        let em = face.units_per_em() as f64;
        let mut o = Outline { contours: vec![], tolerance: em * 0.0006 };
        if face.outline_glyph(ttf_parser::GlyphId(glyph), &mut o).is_none() {
            return Raw::default();
        }
        let k = font.scale * self.size;
        for c in &mut o.contours {
            c.iter_mut().for_each(|p| *p = dvec2(p.x + p.y * font.slant, p.y) * k);
            solid::dedupe(c, em * k * 1e-5);
        }
        // variable fonts draw letters as overlapping strokes
        let mut shapes = fill::unite(&o.contours, true);
        let grow = self.offset + font.embolden * k;
        if grow != 0.0 {
            let moved: Vec<Vec<DVec2>> = curve::rims(&shapes, grow).iter().flatten().map(|r| r.iter().map(|x| x.p + x.out * grow).collect()).collect();
            shapes = fill::unite(&moved, true);
        }
        shapes.iter_mut().for_each(|s| {
            s.iter_mut().for_each(|c| solid::dedupe(c, em * k * 1e-5));
            s.retain(|c| c.len() >= 3);
        });
        shapes.retain(|s| !s.is_empty());
        solid::extrude(&curve::rims(&shapes, self.depth), &solid::rim_profile(self.extrude, self.depth, self.resolution), 1.0 / self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    fn inter() -> TextData {
        TextData { font: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../genga-fonts/fonts/Inter-Variable.ttf").into()), ..Default::default() }
    }
    fn bounds(t: TextData) -> Aabb {
        let (m, w) = to_mesh_with_warnings(&t).unwrap();
        assert!(w.is_empty(), "{w:?}");
        m.validate().unwrap();
        m.bounds()
    }
    /// The same font in Blender 5.3 gives these boxes.
    #[test]
    fn layout_matches_blender() {
        let same = |t: TextData, x0: f32, x1: f32, y0: f32, y1: f32| {
            let (what, b) = (t.body.clone(), bounds(t));
            for (a, e) in [(b.min.x, x0), (b.max.x, x1), (b.min.y, y0), (b.max.y, y1)] {
                // side bearings of variable fonts differ a little
                assert!((a - e).abs() < 0.003 + 0.01 * (x1 - x0), "{what:?}: {b:?}, expected {x0} {x1} {y0} {y1}");
            }
        };
        let t = |body: &str| TextData { body: body.into(), ..inter() };
        same(t("H"), 0.06009, 0.45681, 0.0, 0.50871);
        // Blender ignores the pair distances of modern fonts, we use them
        assert!((0.85..0.94).contains(&bounds(t("AV")).max.x));
        same(t("H  H"), 0.06009, 1.36224, 0.0, 0.50871);
        same(t("H\nH"), 0.06009, 0.45681, -1.0, 0.50871);
        same(TextData { align_x: AlignX::Center, ..t("H") }, -0.19836, 0.19836, 0.0, 0.50871);
        same(TextData { align_x: AlignX::Right, ..t("H") }, -0.45681, -0.06009, 0.0, 0.50871);
        same(TextData { align_y: AlignY::Top, ..t("H\nH\nH") }, 0.06009, 0.45681, -2.67736, -0.16866);
        same(TextData { align_y: AlignY::Center, ..t("x") }, 0.02083, 0.3578, -0.25435, 0.12496);
        same(TextData { align_y: AlignY::Bottom, ..t("H\nH\nH") }, 0.06009, 0.45681, 0.16866, 2.67736);
        same(TextData { size: 2.0, ..t("H") }, 0.12018, 0.91362, 0.0, 1.01741);
        same(TextData { space_character: 1.5, ..t("HH") }, 0.06009, 1.22371, 0.0, 0.50871);
        same(TextData { space_word: 2.0, ..t("H H") }, 0.06009, 1.36224, 0.0, 0.50871);
        same(TextData { space_line: 1.5, ..t("H\nH") }, 0.06009, 0.45681, -1.5, 0.50871);
        same(TextData { shear: 0.3, ..t("H") }, 0.06009, 0.60942, 0.0, 0.50871);
        same(TextData { offset: 0.01, ..t("H") }, 0.05009, 0.46681, -0.01, 0.51871);
        same(TextData { extrude: 0.1, bevel_depth: 0.02, ..t("H") }, 0.04009, 0.47681, -0.02, 0.52871);
        same(TextData { width: 3.0, ..t("Hello big world of text") }, 0.00649, 2.8269, -2.00819, 0.52373);
        same(TextData { width: 3.0, align_x: AlignX::Center, ..t("Hello big world of text") }, 0.12035, 2.88716, -2.00819, 0.52373);
        // the built-in font is as large as the one in Blender
        assert_close(bounds(TextData { body: "H".into(), ..Default::default() }).max.y as f64, 0.682, 1e-3, "cap height");
    }
    #[test]
    fn letters_are_closed_solids() {
        let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789&@%$#?!§ßÄéøœ";
        for bold in [false, true] {
            for (depth, resolution) in [(0.0, 0), (0.015, 0), (0.03, 3)] {
                let t = TextData { body: alphabet.into(), bold, extrude: 0.05, bevel_depth: depth, bevel_resolution: resolution, ..Default::default() };
                let m = to_mesh(&t).unwrap();
                m.validate().unwrap();
                assert_eq!(open_edges(&m), 0, "{bold} {depth}");
                let flat = to_mesh(&TextData { extrude: 0.0, bevel_depth: 0.0, ..t.clone() }).unwrap();
                let area = area(&flat);
                assert!(area > 8.0, "{area}");
                let v = volume(&m);
                assert!(v > area * 0.0999 && v < area * (0.1 + 7.0 * depth as f64) + 1e-3, "volume {v}, area {area}");
                let b = m.bounds();
                assert!((b.max.z - 0.05 - depth).abs() < 1e-6 && (b.min.z + 0.05 + depth).abs() < 1e-6);
            }
        }
    }
    #[test]
    fn odd_input() {
        for body in ["", " ", "\n\n", "\t", "\u{200d}", "\u{202e}abc", "e\u{301}", "a\r\nb", "\0\u{7}"] {
            to_mesh(&TextData { body: body.into(), width: 0.5, ..Default::default() }).unwrap().validate().unwrap();
        }
        for t in [
            TextData { size: 0.0, ..Default::default() },
            TextData { size: f32::NAN, ..Default::default() },
            TextData { extrude: f32::INFINITY, bevel_depth: -1.0, ..Default::default() },
            TextData { bevel_depth: 5.0, bevel_resolution: 1000, ..Default::default() },
            TextData { offset: -1.0, ..Default::default() },
            TextData { width: 1e-6, body: "wrap every letter".into(), ..Default::default() },
        ] {
            to_mesh(&t).unwrap().validate().unwrap();
        }
        let (m, w) = to_mesh_with_warnings(&TextData { body: "ok \u{10FFFD}".into(), ..Default::default() }).unwrap();
        assert!(m.face_count() > 0 && w.len() == 1 && w[0].contains("U+10FFFD"), "{w:?}");
        let (m, w) = to_mesh_with_warnings(&TextData { font: Some("No Such Font".into()), ..Default::default() }).unwrap();
        assert!(m.face_count() > 0 && w[0].contains("No Such Font"));
    }
    #[test]
    fn right_to_left() {
        // Hebrew letters come out right to left, digits inside keep their order
        let x = |body: &str| bounds(TextData { body: body.into(), ..Default::default() });
        if font_for('ש', Script::Hebrew, false, false).is_none() {
            return;
        }
        let (a, b) = (x("ש "), x("של"));
        assert!(b.max.x > a.max.x + 0.2);
        let m = to_mesh(&TextData { body: "של".into(), ..Default::default() }).unwrap();
        let one = to_mesh(&TextData { body: "ש".into(), ..Default::default() }).unwrap();
        // the first letter in the text is on the right
        let first = &m.positions[m.vert_count() - one.vert_count()..];
        assert!(first.iter().map(|p| p.x).fold(f32::INFINITY, f32::min) > 0.2);
    }
}
