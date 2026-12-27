//! Subtitles, titles, name tags: layout, outline, box. Text is drawn once and kept.

use super::draw::Layer;
use cosmic_text::{Align, Attrs, Buffer, CacheKeyFlags, Fallback, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, Weight, Wrap};
use genga_core::{TextStrip, TextStyle, color::linear_to_srgb8};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};
use unicode_script::{Script, UnicodeScript};
use zeno::{Command, Join, Mask, Stroke, Transform, Vector};

/// The faces, the caches and the texts drawn so far.
pub struct Fonts {
    system: FontSystem,
    glyphs: SwashCache,
    /// font file -> family name inside
    files: HashMap<String, Option<String>>,
    /// families copied from the big list, which takes seconds to search on some machines
    have: HashSet<&'static str>,
    texts: Vec<Laid>,
}

/// Fonts for scripts Inter does not have: Google's Noto, then what Windows and macOS bring.
struct Scripts;
impl Fallback for Scripts {
    fn common_fallback(&self) -> &[&'static str] {
        &["Noto Sans", "Segoe UI", "DejaVu Sans", "Noto Sans Symbols", "Noto Sans Symbols2", "Segoe UI Symbol", "Noto Color Emoji", "Segoe UI Emoji", "Apple Color Emoji", "FreeSans"]
    }
    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }
    fn script_fallback(&self, script: Script, _: &str) -> &[&'static str] {
        match script {
            Script::Han | Script::Bopomofo => &["Noto Sans CJK SC", "Noto Sans SC", "Microsoft YaHei", "PingFang SC", "Yu Gothic"],
            Script::Hiragana | Script::Katakana => &["Noto Sans CJK JP", "Noto Sans JP", "Yu Gothic", "Meiryo", "Hiragino Sans"],
            Script::Hangul => &["Noto Sans CJK KR", "Noto Sans KR", "Malgun Gothic", "Apple SD Gothic Neo"],
            Script::Arabic => &["Noto Sans Arabic", "Segoe UI", "Tahoma", "Geeza Pro"],
            Script::Hebrew => &["Noto Sans Hebrew", "Segoe UI", "Arial Hebrew"],
            Script::Devanagari => &["Noto Sans Devanagari", "Nirmala UI", "Kohinoor Devanagari"],
            Script::Bengali => &["Noto Sans Bengali", "Nirmala UI"],
            Script::Gujarati => &["Noto Sans Gujarati", "Nirmala UI"],
            Script::Gurmukhi => &["Noto Sans Gurmukhi", "Nirmala UI"],
            Script::Kannada => &["Noto Sans Kannada", "Nirmala UI"],
            Script::Malayalam => &["Noto Sans Malayalam", "Nirmala UI"],
            Script::Oriya => &["Noto Sans Oriya", "Nirmala UI"],
            Script::Sinhala => &["Noto Sans Sinhala", "Nirmala UI"],
            Script::Tamil => &["Noto Sans Tamil", "Nirmala UI"],
            Script::Telugu => &["Noto Sans Telugu", "Nirmala UI"],
            Script::Thai => &["Noto Sans Thai", "Leelawadee UI", "Tahoma"],
            Script::Khmer => &["Noto Sans Khmer", "Leelawadee UI"],
            Script::Lao => &["Noto Sans Lao", "Leelawadee UI"],
            Script::Myanmar => &["Noto Sans Myanmar", "Myanmar Text"],
            Script::Armenian => &["Noto Sans Armenian", "Segoe UI"],
            Script::Georgian => &["Noto Sans Georgian", "Segoe UI"],
            Script::Ethiopic => &["Noto Sans Ethiopic", "Ebrima"],
            _ => &[],
        }
    }
}
/// One font for a whole line reads better than Latin letters from Inter between the others.
fn family_for(text: &str) -> &'static [&'static str] {
    let has = |r: std::ops::RangeInclusive<char>| text.chars().any(|c| r.contains(&c));
    if has('\u{3040}'..='\u{30ff}') {
        &["Noto Sans CJK JP", "Noto Sans JP", "Yu Gothic", "Meiryo", "Hiragino Sans"]
    } else if has('\u{ac00}'..='\u{d7af}') {
        &["Noto Sans CJK KR", "Noto Sans KR", "Malgun Gothic", "Apple SD Gothic Neo"]
    } else if has('\u{4e00}'..='\u{9fff}') {
        &["Noto Sans CJK SC", "Noto Sans SC", "Microsoft YaHei", "PingFang SC", "Yu Gothic"]
    } else {
        &[]
    }
}

/// A text laid out for one picture size; its picture for the letters shown so far.
struct Laid {
    text: TextStrip,
    size: (u32, u32),
    bars: f32,
    /// top left corner of the picture
    at: (i32, i32),
    /// width and height
    area: (usize, usize),
    /// x, y, width, height, corner radius
    panel: Option<[f32; 5]>,
    /// accent bar of a name tag: x, y, width, height
    bar: Option<[f32; 4]>,
    glyphs: Vec<Glyph>,
    letters: usize,
    drawn: Option<(usize, Arc<Layer>)>,
}
struct Glyph {
    /// which letter of the text it belongs to
    letter: usize,
    fill: Bits,
    line: Option<Bits>,
    /// emoji
    colour: Option<Vec<u8>>,
}
#[derive(Default)]
struct Bits {
    x: i32,
    y: i32,
    w: usize,
    data: Vec<u8>,
}

impl Bits {
    fn add_to(&self, mask: &mut [u8], w: usize) {
        for (j, row) in self.data.chunks_exact(self.w.max(1)).enumerate() {
            let Some(line) = usize::try_from(self.y + j as i32).ok().and_then(|y| mask.get_mut(y * w..(y + 1) * w)) else { continue };
            for (i, v) in row.iter().enumerate() {
                if let Some(m) = usize::try_from(self.x + i as i32).ok().and_then(|x| line.get_mut(x)) {
                    *m = (*m).max(*v);
                }
            }
        }
    }
}

/// A piece of a layout: where glyphs go, before drawing.
struct Block {
    buffer: Buffer,
    width: f32,
    height: f32,
    letters: Vec<Vec<(usize, usize)>>,
}

impl Fonts {
    pub fn new() -> Fonts {
        let mut db = cosmic_text::fontdb::Database::new();
        db.load_font_data(genga_fonts::INTER.to_vec());
        let system = FontSystem::new_with_locale_and_db_and_fallback("en-US".into(), db, Scripts);
        Fonts { system, glyphs: SwashCache::new(), files: HashMap::new(), have: HashSet::from([genga_fonts::DEFAULT_FAMILY]), texts: vec![] }
    }
    /// Make a family known to the layout. False when this machine does not have it.
    fn bring(&mut self, name: &str) -> bool {
        if self.have.iter().any(|h| h.eq_ignore_ascii_case(name)) {
            return true;
        }
        let faces: Vec<_> = genga_fonts::database().faces().filter(|f| f.families.iter().any(|n| n.0.eq_ignore_ascii_case(name))).collect();
        let Some(first) = faces.first() else { return false };
        self.have.insert(&first.families[0].0);
        let db = self.system.db_mut();
        for f in faces {
            let id = db.push_face_info(f.clone());
            // SAFETY: font files of the system do not change while they are in use
            unsafe { db.make_shared_face_data(id) };
        }
        true
    }

    /// The picture of a text strip at `shown` (0..1) of its letters, and where it goes. `bars`: rows
    /// above and below that are covered.
    pub fn picture(&mut self, t: &TextStrip, size: (u32, u32), bars: f32, shown: f32, warn: &mut dyn FnMut(String)) -> Option<((i32, i32), Arc<Layer>)> {
        let k = match self.texts.iter().position(|l| l.size == size && l.bars == bars && l.text == *t) {
            Some(k) => k,
            None => {
                let l = self.lay_out(t, size, bars, warn)?;
                if self.texts.len() >= 24 {
                    self.texts.remove(0);
                }
                self.texts.push(l);
                self.texts.len() - 1
            }
        };
        let l = &mut self.texts[k];
        let n = (l.letters as f32 * shown).ceil() as usize;
        if l.drawn.as_ref().is_none_or(|d| d.0 != n) {
            l.drawn = Some((n, Arc::new(l.draw(n))));
        }
        let r = (l.at, l.drawn.as_ref()?.1.clone());
        // the last one used goes last
        let l = self.texts.remove(k);
        self.texts.push(l);
        Some(r)
    }

    /// The family name to ask for, after loading font files.
    fn family(&mut self, t: &TextStrip, text: &str, warn: &mut dyn FnMut(String)) -> String {
        let default = genga_fonts::DEFAULT_FAMILY.to_string();
        // Inter has Latin, Greek, Cyrillic and the usual signs
        let other: Vec<char> = text.chars().filter(|c| !matches!(*c, '\0'..='\u{52f}' | '\u{1e00}'..='\u{20cf}' | '\u{2190}'..='\u{2199}')).collect();
        if !other.is_empty() {
            let scripts: HashSet<Script> = other.iter().map(|c| c.script()).collect();
            let wanted: Vec<&str> = scripts.iter().flat_map(|s| Scripts.script_fallback(*s, "")).chain(Scripts.common_fallback()).copied().collect();
            for n in wanted {
                self.bring(n);
            }
        }
        let Some(name) = t.font.as_deref().filter(|n| !n.is_empty()) else {
            return family_for(text).iter().find(|n| self.bring(n)).map_or(default, |n| n.to_string());
        };
        if Path::new(name).extension().is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
            let system = &mut self.system;
            let family = self.files.entry(name.into()).or_insert_with(|| {
                let ids = system.db_mut().load_font_source(cosmic_text::fontdb::Source::File(name.into()));
                Some(system.db().face(*ids.first()?)?.families.first()?.0.clone())
            });
            return family.clone().unwrap_or_else(|| {
                warn(format!("font file \"{name}\" cannot be read; using {default}"));
                default
            });
        }
        if self.bring(name) {
            return name.into();
        }
        let all = genga_fonts::families();
        warn(format!("{}; using {default}", genga_core::Error::not_found("font", name, all.iter().map(|s| &**s))));
        default
    }

    fn block(&mut self, text: &str, family: &str, size: f32, weight: Weight, align: Align, width: f32) -> Block {
        let (runs, letters) = markup(text);
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, size * 1.24));
        let base = Attrs::new().family(Family::Name(family)).weight(weight);
        let spans = runs.iter().map(|r| {
            let mut a = base.clone();
            if r.bold {
                a = a.weight(Weight(weight.0.max(600) + 200));
            }
            if r.italic {
                a = a.style(Style::Italic);
            }
            (&*r.text, a)
        });
        buffer.set_rich_text(spans, &base, Shaping::Advanced, Some(align));
        buffer.set_wrap(Wrap::WordOrGlyph);
        let mut lay = |w: f32| {
            buffer.set_size(Some(w), None);
            buffer.shape_until_scroll(&mut self.system, false);
            buffer.layout_runs().fold((0, 0f32), |(n, w), r| (n + 1, w.max(r.line_w)))
        };
        let (lines, mut widest) = lay(width);
        // two lines of the same length rather than a long and a short one
        if lines > 1 && align == Align::Center {
            let (mut lo, mut hi) = (widest * 0.4, width);
            for _ in 0..7 {
                let mid = (lo + hi) / 2.0;
                if lay(mid).0 > lines { lo = mid } else { hi = mid }
            }
            widest = lay(hi).1;
        }
        // every line in the middle of the widest one
        widest = lay(widest.ceil() + 1.0).1;
        let height = buffer.layout_runs().map(|r| r.line_top + r.line_height).fold(0.0, f32::max);
        Block { buffer, width: widest, height, letters }
    }

    fn lay_out(&mut self, t: &TextStrip, size: (u32, u32), bars: f32, warn: &mut dyn FnMut(String)) -> Option<Laid> {
        let text = t.text.trim_matches('\n').replace('\r', "");
        let (w, h) = (size.0 as f32, size.1 as f32);
        if (text.trim().is_empty() && t.speaker.trim().is_empty()) || !(t.size > 0.0) {
            return None;
        }
        let family = self.family(t, &text, warn);
        let tag = t.style == TextStyle::LowerThird;
        let align = if tag { Align::Left } else { Align::Center };
        let mut em = (t.size * h).clamp(1.0, h);
        let widest = w * if tag { 0.6 } else { 0.84 };
        // a name tag has a big first line and smaller ones below
        let (head, tail) = if tag { text.split_once('\n').unwrap_or((&text, "")) } else { (&*text, "") };
        let (blocks, gap) = loop {
            let mut b = vec![];
            if !t.speaker.trim().is_empty() {
                b.push(self.block(&t.speaker, &family, em * 0.72, Weight::BOLD, align, widest));
            }
            if !head.trim().is_empty() {
                let weight = if matches!(t.style, TextStyle::Title | TextStyle::LowerThird) { Weight::BOLD } else { Weight::SEMIBOLD };
                b.push(self.block(head, &family, em, weight, align, widest));
            }
            if !tail.trim().is_empty() {
                b.push(self.block(tail, &family, em * 0.62, Weight::MEDIUM, align, widest));
            }
            let height: f32 = b.iter().map(|b| b.height).sum();
            // smaller, when there is too much text for the picture
            if height <= h * 0.9 || em <= 4.0 {
                break (b, em);
            }
            em *= (h * 0.9 / height).sqrt().min(0.95);
        };
        let (width, height) = (blocks.iter().map(|b| b.width).fold(0.0, f32::max), blocks.iter().map(|b| b.height).sum::<f32>());

        // the room around the letters
        let boxed = t.box_color[3] > 0.0;
        let pad = if boxed { [gap * 0.42, gap * 0.16] } else { [0.0; 2] };
        let bar = if tag && boxed { (gap * 0.1).max(2.0) } else { 0.0 };
        let (bw, bh) = (width + 2.0 * pad[0] + bar, height + 2.0 * pad[1]);
        let tall = h > w * 1.2;
        let (x, y) = match (t.location, t.style) {
            (Some([x, y]), _) => (x * w - bw / 2.0, (1.0 - y) * h - bh / 2.0),
            (None, TextStyle::Title) => ((w - bw) / 2.0, (h - bh) / 2.0),
            // phones cover the lower part of upright films with buttons and captions
            (None, TextStyle::Subtitle) => ((w - bw) / 2.0, (h * if tall { 0.8 } else { 0.935 }).min(h * 0.97 - bars) - bh),
            (None, TextStyle::Caption) => ((w - bw) / 2.0, (h * if tall { 0.13 } else { 0.065 }).max(h * 0.03 + bars)),
            (None, TextStyle::LowerThird) => (w * 0.06, (h * if tall { 0.78 } else { 0.87 }).min(h * 0.95 - bars) - bh),
        };
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        // outline and soft edges need room too
        let line = (t.outline.clamp(0.0, 1.0) * em).min(em * 0.5);
        let room = (line + 3.0).ceil() + em * 0.15;
        let at = ((x - room).floor(), (y - room).floor());
        let area = ((bw + 2.0 * room).ceil() as usize + 1, (bh + 2.0 * room).ceil() as usize + 1);
        let (ox, oy) = (x - at.0, y - at.1);

        let (mut glyphs, mut letters, mut top) = (vec![], 0, oy + pad[1]);
        for b in &blocks {
            let shift = if tag { 0.0 } else { (width - b.width) / 2.0 };
            // cosmic-text puts the lines in the middle of the width it was given
            let left = ox + bar + pad[0] + shift;
            self.glyphs_of(b, (left, top), line, &mut letters, &mut glyphs);
            top += b.height;
        }
        Some(Laid {
            text: t.clone(),
            size,
            bars,
            at: (at.0 as i32, at.1 as i32),
            area,
            panel: boxed.then_some([ox, oy, bw, bh, if tag { em * 0.06 } else { em * 0.2 }]),
            bar: (bar > 0.0).then_some([ox, oy, bar, bh]),
            glyphs,
            letters,
            drawn: None,
        })
    }

    fn glyphs_of(&mut self, b: &Block, (left, top): (f32, f32), line: f32, letters: &mut usize, out: &mut Vec<Glyph>) {
        let first = *letters;
        for run in b.buffer.layout_runs() {
            for g in run.glyphs {
                let mut key = g.physical((0.0, 0.0), 1.0).cache_key;
                key.flags |= CacheKeyFlags::DISABLE_HINTING;
                (key.x_bin, key.y_bin) = (cosmic_text::SubpixelBin::Zero, cosmic_text::SubpixelBin::Zero);
                let x = left + g.x + g.font_size * g.x_offset;
                let y = top + run.line_y + g.y - g.font_size * g.y_offset;
                let starts = &b.letters[run.line_i];
                let letter = first + starts[starts.partition_point(|s| s.0 <= g.start).max(1) - 1].1;
                let emoji = match self.glyphs.get_image(&mut self.system, key) {
                    Some(i) if i.content == SwashContent::Color => Some((i.placement, i.data.clone())),
                    _ => None,
                };
                if let Some((p, data)) = emoji {
                    let fill = Bits { x: x.round() as i32 + p.left, y: y.round() as i32 - p.top, w: p.width as usize, data: vec![] };
                    out.push(Glyph { letter, fill, line: None, colour: Some(data) });
                    continue;
                }
                let Some(path) = self.glyphs.get_outline_commands(&mut self.system, key) else { continue };
                // outlines point up, pictures down
                let (whole, part) = ((x.floor(), y.floor()), Vector::new(x - x.floor(), y - y.floor()));
                let path: Vec<Command> = path.to_vec();
                let place = Transform::scale(1.0, -1.0).then_translate(part.x, part.y);
                let bits = |m: &Mask<&[Command]>| {
                    let (data, p) = m.render();
                    Bits { x: whole.0 as i32 + p.left, y: whole.1 as i32 + p.top, w: p.width as usize, data }
                };
                let mut m = Mask::new(&path[..]);
                m.origin(zeno::Origin::TopLeft).transform(Some(place));
                let fill = bits(&m);
                if fill.data.is_empty() {
                    continue;
                }
                let mut pen = Stroke::new(line * 2.0);
                pen.join(Join::Round);
                let line = (line >= 0.3).then(|| bits(m.style(pen)));
                out.push(Glyph { letter, fill, line, colour: None });
            }
        }
        *letters = first + b.letters.iter().flatten().map(|l| l.1 + 1).max().unwrap_or(0);
    }
}

struct Run {
    text: String,
    bold: bool,
    italic: bool,
}
/// `<i>`, `<b>` and their ends are kept as styles; other tags go. Also returns, for every line, the
/// byte at which each letter starts and its number.
fn markup(s: &str) -> (Vec<Run>, Vec<Vec<(usize, usize)>>) {
    let (mut runs, mut bold, mut italic) = (vec![Run { text: String::new(), bold: false, italic: false }], false, false);
    let mut rest = s;
    while !rest.is_empty() {
        let tag = ["<b>", "</b>", "<i>", "</i>", "<u>", "</u>"].into_iter().find(|t| rest.get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t)));
        if let Some(t) = tag {
            match t {
                "<b>" | "</b>" => bold = t == "<b>",
                "<i>" | "</i>" => italic = t == "<i>",
                _ => {}
            }
            rest = &rest[t.len()..];
            runs.push(Run { text: String::new(), bold, italic });
            continue;
        }
        let c = rest.chars().next().unwrap();
        runs.last_mut().unwrap().text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    let (mut lines, mut n, mut at) = (vec![vec![]], 0, 0);
    for c in runs.iter().flat_map(|r| r.text.chars()) {
        if c == '\n' {
            lines.push(vec![]);
            at = 0;
            continue;
        }
        lines.last_mut().unwrap().push((at, n));
        n += 1;
        at += c.len_utf8();
    }
    lines.iter_mut().filter(|l| l.is_empty()).for_each(|l| l.push((0, n)));
    (runs, lines)
}

impl Laid {
    fn draw(&self, shown: usize) -> Layer {
        let (w, h) = self.area;
        let mut p = Layer::new(w, h);
        let rgb = |c: [f32; 4]| (linear_to_srgb8([c[0], c[1], c[2]]), c[3].clamp(0.0, 1.0));
        let t = &self.text;
        if let Some([x, y, bw, bh, r]) = self.panel {
            let (c, a) = rgb(t.box_color);
            p.rounded_box([x, y, bw, bh], r, c, a);
        }
        if let Some([x, y, bw, bh]) = self.bar {
            let (c, a) = rgb(t.outline_color);
            p.rounded_box([x, y, bw, bh], 0.0, c, a);
        }
        // all outlines below all letters
        let glyphs = || self.glyphs.iter().filter(|g| g.letter < shown);
        let mut mask = vec![0u8; w * h];
        if self.bar.is_none() && glyphs().any(|g| g.line.is_some()) {
            glyphs().filter_map(|g| g.line.as_ref()).for_each(|b| b.add_to(&mut mask, w));
            let (c, a) = rgb(t.outline_color);
            p.fill_mask(&mask, c, a);
            mask.fill(0);
        }
        glyphs().filter(|g| g.colour.is_none()).for_each(|g| g.fill.add_to(&mut mask, w));
        let (c, a) = rgb(t.color);
        p.fill_mask(&mask, c, a);
        for g in glyphs() {
            if let Some(d) = &g.colour {
                p.stamp(d, g.fill.w, (g.fill.x, g.fill.y), a);
            }
        }
        p
    }
}
