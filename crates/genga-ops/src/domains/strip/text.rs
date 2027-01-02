//! `subtitle.*`

use super::*;
use genga_video::subtitles::{self, Cue};

pub(super) fn register(r: &mut Registry) {
    r.op("subtitle.add", add);
    r.op("subtitle.load", load);
    r.op("subtitle.save", save).read_only();
}
const STYLES: [&str; 4] = ["subtitle", "title", "lower_third", "caption"];

/// Add text over the picture. Styles: subtitle (below, wrapped), title (big, in the middle),
/// lower_third (a name tag: first line the name, second line the role), caption (above). <i> and <b>
/// work inside the text. Without `frame_end` it stays long enough to be read.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    text: String,
    frame_start: f32,
    /// first frame without it
    frame_end: Option<f32>,
    #[serde(flatten)]
    look: Style,
    /// who speaks; shown small above the line
    speaker: Option<String>,
    /// centre of the text: [x, y], 0..1 from the left and from the bottom; default: the style's place
    location: Option<[f32; 2]>,
    /// the letters appear one by one over this many frames
    typewriter: Option<f32>,
    /// frames; titles and name tags have short ones by themselves
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    channel: Option<u32>,
    name: Option<String>,
}
#[derive(Deserialize, JsonSchema, Clone, Default)]
struct Style {
    /// subtitle (default), title, lower_third or caption
    style: Option<String>,
    /// text.fonts lists them; other scripts get a fitting one by themselves
    font: Option<String>,
    /// height of the letters, part of the picture height. Default 0.05 for subtitles, 0.12 for titles,
    /// less in upright films
    size: Option<f32>,
    color: Option<Color>,
    /// width of the outline, part of the letter size; 0 = none
    outline: Option<f32>,
    /// of the outline; the bar of a lower_third
    outline_color: Option<Color>,
    /// a box behind the text; "none" = without
    background: Option<Paint>,
}
/// A colour, or "none".
#[derive(Clone, Copy)]
struct Paint([f32; 4]);
impl<'de> Deserialize<'de> for Paint {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("none")) || v == json!(false) {
            return Ok(Paint([0.0; 4]));
        }
        color::parse_color(&v).map(Paint).map_err(serde::de::Error::custom)
    }
}
impl JsonSchema for Paint {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Paint".into()
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": ["string", "array"], "items": { "type": "number" }, "description": "\"#rrggbb\", a colour name, linear [r, g, b] or [r, g, b, a], or \"none\"" })
    }
}
impl Style {
    fn of(&self, text: String, film: &Scene) -> Result<TextStrip> {
        let style: TextStyle = self.style.as_deref().map_or(Ok(TextStyle::Subtitle), |s| choice("style", s, &STYLES))?;
        let mut t = TextStrip { text, style, font: self.font.clone(), ..Default::default() };
        match style {
            TextStyle::Subtitle => {}
            TextStyle::Caption => t.size = 0.045,
            TextStyle::Title => (t.size, t.outline) = (0.12, 0.03),
            TextStyle::LowerThird => (t.size, t.outline, t.box_color, t.outline_color) = (0.05, 0.0, [0.006, 0.007, 0.01, 0.78], [0.9, 0.16, 0.03, 1.0]),
        }
        // on an upright picture the usual size would leave room for two words in a line
        let (w, h) = film.render.size();
        let narrow = (w as f32 / h.max(1) as f32).clamp(0.3, 1.0).powf(0.7);
        t.size = self.size.unwrap_or((t.size * narrow * 1000.0).round() / 1000.0);
        if !(0.005..=1.0).contains(&t.size) {
            return Err(Error::invalid(format!("size is a part of the picture height, 0.005 to 1, not {}; 0.05 is usual", t.size)));
        }
        t.outline = self.outline.unwrap_or(t.outline);
        if !(0.0..=1.0).contains(&t.outline) {
            return Err(Error::invalid(format!("outline is a part of the letter size, 0 to 1, not {}; 0.08 is usual", t.outline)));
        }
        t.color = self.color.map_or(t.color, |c| c.0);
        t.outline_color = self.outline_color.map_or(t.outline_color, |c| c.0);
        t.box_color = self.background.map_or(t.box_color, |c| c.0);
        Ok(t)
    }
}
fn base_name(s: TextStyle) -> &'static str {
    match s {
        TextStyle::Subtitle => "Subtitle",
        TextStyle::Title => "Title",
        TextStyle::LowerThird => "Name Tag",
        TextStyle::Caption => "Caption",
    }
}
/// What is read, without the tags.
fn letters(t: &str) -> usize {
    let mut inside = false;
    t.chars().filter(|c| match c {
        '<' => { inside = true; false }
        '>' => { inside = false; false }
        c => !inside && !c.is_whitespace(),
    }).count()
}
/// Is there time to read it? Chinese and Japanese letters count double.
fn seconds_to_read(t: &str) -> f32 {
    let wide = t.chars().filter(|c| ('\u{2e80}'..='\u{ffef}').contains(c)).count();
    (letters(t) + wide) as f32 / 15.0
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    if p.text.trim().is_empty() {
        return Err(Error::invalid("\"text\" is empty"));
    }
    let fps = s.doc.scene.fps;
    let mut t = p.look.of(p.text, &s.doc.scene)?;
    t.location = p.location;
    t.typewriter = p.typewriter.unwrap_or(0.0).max(0.0);
    t.speaker = p.speaker.unwrap_or_default();
    let read = seconds_to_read(&t.text);
    let start = p.frame_start;
    let end = p.frame_end.unwrap_or_else(|| (start + ((read * 1.1 + 0.6).max(if t.style == TextStyle::Subtitle { 1.2 } else { 2.5 }) * fps).round() + t.typewriter).round());
    let (from, to) = range(&s.doc.scene, start, end)?;
    let have = (to - from) / fps;
    if p.frame_end.is_some() && have < read * 0.7 {
        s.note(format!("{have:.1} s are short for {} letters; {:.1} s would be comfortable", letters(&t.text), read * 1.1 + 0.5));
    }
    if t.style == TextStyle::Subtitle && t.location.is_none() {
        let other = s.doc.scene.strips.iter().find(|x| x.frame_start < to && x.frame_end > from && !x.mute && matches!(&x.kind, StripKind::Text(o) if o.style == TextStyle::Subtitle && o.location.is_none()));
        if let Some(o) = other.map(|o| o.name.clone()) {
            s.note(format!("lies on top of \"{o}\", which is shown at the same time in the same place"));
        }
    }
    let soft = match t.style {
        TextStyle::Title | TextStyle::LowerThird => Some((0.33 * fps).round().min(((to - from) / 4.0).floor())),
        _ => None,
    };
    let name = p.name.unwrap_or_else(|| base_name(t.style).into());
    New { name, lane: Lane::Text, channel: p.channel, start, end, fade_in: p.fade_in.or(soft.filter(|_| t.typewriter == 0.0)), fade_out: p.fade_out.or(soft), kind: StripKind::Text(t) }.add(s).map(|r| tidy(r.1))
}

/// Load subtitles from an .srt or .vtt file, or from text in one of these formats. The times count
/// from the start of the film, or from `frame`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Load {
    /// .srt or .vtt
    path: Option<String>,
    /// the content of such a file instead
    text: Option<String>,
    /// where the time 0 lies; default: the start of the film
    frame: Option<f32>,
    /// take away the subtitles that are there (default false)
    replace: Option<bool>,
    #[serde(flatten)]
    look: Style,
}
fn load(s: &mut Session, p: Load) -> Result<Value> {
    let cues = match (&p.path, &p.text) {
        (Some(f), None) => {
            let f = s.doc.resolve_path(f);
            subtitles::read(&std::fs::read(&f).map_err(|e| Error::io(&f, e))?).map_err(|e| Error::io(&f, e))?
        }
        (None, Some(t)) => subtitles::read(t.as_bytes())?,
        _ => return Err(Error::invalid("give \"path\" (an .srt or .vtt file) or \"text\"")),
    };
    let fps = s.doc.scene.fps;
    let zero = p.frame.unwrap_or(s.doc.scene.frame_start as f32);
    if p.replace == Some(true) {
        s.doc.scene_mut().strips.retain(|x| !matches!(&x.kind, StripKind::Text(t) if matches!(t.style, TextStyle::Subtitle | TextStyle::Caption)));
    }
    let look = p.look.of(String::new(), &s.doc.scene)?;
    let (mut first, mut last, mut names) = (f32::MAX, 0f32, vec![]);
    for c in &cues {
        let start = (zero as f64 + c.start * fps as f64).round() as f32;
        let end = ((zero as f64 + c.end * fps as f64).round() as f32).max(start + 1.0);
        let mut t = TextStrip { text: c.text.clone(), speaker: c.speaker.clone(), ..look.clone() };
        if c.top && p.look.style.is_none() {
            t.style = TextStyle::Caption;
        }
        // whole frames; `range` would stretch a line that happens to end on the last one
        let name = unique_name(base_name(t.style), |n| s.doc.scene.strips.iter().any(|x| x.name == n));
        let channel = (Lane::Text as u32..).find(|c| !s.doc.scene.strips.iter().any(|x| x.channel == *c && x.frame_start < end && x.frame_end > start)).unwrap();
        s.doc.scene_mut().strips.push(Strip { name: name.clone(), channel, frame_start: start, frame_end: end, mute: false, fade_in: 0.0, fade_out: 0.0, key: None, grade: None, kind: StripKind::Text(t) });
        (first, last) = (first.min(start), last.max(end));
        names.push(name);
    }
    if last > film_end(s) {
        s.note(format!("the subtitles go on until frame {last}, after the film's last frame ({})", s.doc.scene.frame_end));
    }
    let count = names.len();
    names.truncate(8);
    Ok(json!({ "count": count, "frame_start": first, "frame_end": last, "strips": names }))
}

/// Save the subtitles as .srt or .vtt, for YouTube and players, or for translation. Only .vtt keeps
/// the speakers apart from what they say.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Save {
    path: String,
    /// titles and name tags too
    all: Option<bool>,
}
fn save(s: &mut Session, p: Save) -> Result<Value> {
    let sc = &s.doc.scene;
    let time = |f: f32| ((f as f64 - sc.frame_start as f64) / sc.fps as f64).max(0.0);
    let mut cues: Vec<Cue> = sc.strips.iter().filter(|x| !x.mute).filter_map(|x| match &x.kind {
        StripKind::Text(t) if p.all == Some(true) || matches!(t.style, TextStyle::Subtitle | TextStyle::Caption) => Some(Cue { start: time(x.frame_start), end: time(x.frame_end), text: t.text.clone(), speaker: t.speaker.clone(), top: t.style == TextStyle::Caption }),
        _ => None,
    }).collect();
    if cues.is_empty() {
        return Err(Error::invalid("the time line has no subtitles; subtitle.add makes them"));
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let f = s.doc.resolve_path(&p.path);
    let text = match f.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("srt") => subtitles::to_srt(&cues),
        Some("vtt") => subtitles::to_vtt(&cues),
        _ => return Err(Error::invalid(format!("{}: subtitles are saved as .srt or .vtt", p.path))),
    };
    if let Some(d) = f.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
    }
    std::fs::write(&f, text).map_err(|e| Error::io(&f, e))?;
    Ok(json!({ "path": f, "count": cues.len() }))
}
