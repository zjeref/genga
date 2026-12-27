//! 3D text.

use crate::{
    domains::{
        curve::paint,
        object::{Placement, place_new, single_user},
        places,
    },
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Settings shared by text.add and text.set.
#[derive(Clone, Default, Deserialize, JsonSchema)]
struct Look {
    /// a family (see text.fonts) or a font file; scripts it lacks are drawn with a font that has them
    font: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    /// metres from line to line; capitals are about 0.7 of it
    size: Option<f32>,
    /// metres to the front and to the back: the letters get twice as thick
    extrude: Option<f32>,
    /// metres: rounds the edges and adds that much to the front, back and sides
    bevel: Option<f32>,
    /// 0 = straight cut, higher = rounder (3 unless set)
    roundness: Option<u32>,
    /// "left", "center" or "right"
    align: Option<String>,
    /// "baseline", "top", "middle" or "bottom"
    vertical: Option<String>,
    /// metres: wrap lines at this width; 0 = no wrapping
    width: Option<f32>,
    /// 1 = normal distance between letters
    letter_spacing: Option<f32>,
    /// 1 = normal width of spaces
    word_spacing: Option<f32>,
    /// 1 = normal distance between lines
    line_spacing: Option<f32>,
    /// slant: 0.2 leans to the right
    shear: Option<f32>,
    /// metres: makes strokes thicker, or thinner when negative
    offset: Option<f32>,
}
impl Look {
    fn put(&self, t: &mut TextData) -> Result<()> {
        if let Some(f) = &self.font {
            t.font = (!f.is_empty()).then(|| f.clone());
        }
        t.bold = self.bold.unwrap_or(t.bold);
        t.italic = self.italic.unwrap_or(t.italic);
        for (name, v, to, least) in [
            ("size", self.size, &mut t.size, 1e-6),
            ("extrude", self.extrude, &mut t.extrude, 0.0),
            ("bevel", self.bevel, &mut t.bevel_depth, 0.0),
            ("width", self.width, &mut t.width, 0.0),
            ("letter_spacing", self.letter_spacing, &mut t.space_character, 0.0),
            ("word_spacing", self.word_spacing, &mut t.space_word, 0.0),
            ("line_spacing", self.line_spacing, &mut t.space_line, 0.0),
            ("shear", self.shear, &mut t.shear, -10.0),
            ("offset", self.offset, &mut t.offset, f32::MIN),
        ] {
            if let Some(v) = v {
                if !(v.is_finite() && v >= least) {
                    return Err(Error::invalid(format!("\"{name}\" is too small: {v}")));
                }
                *to = v;
            }
        }
        if let Some(r) = self.roundness {
            t.bevel_resolution = r.min(32);
        } else if self.bevel.is_some_and(|b| b > 0.0) && t.bevel_resolution == 0 {
            t.bevel_resolution = 3;
        }
        if let Some(a) = &self.align {
            t.align_x = match &*a.to_lowercase() {
                "left" => AlignX::Left,
                "center" | "centre" | "middle" => AlignX::Center,
                "right" => AlignX::Right,
                _ => return Err(Error::not_found("alignment", a, ["left", "center", "right"])),
            };
        }
        if let Some(a) = &self.vertical {
            t.align_y = match &*a.to_lowercase() {
                "baseline" | "top_baseline" => AlignY::TopBaseline,
                "top" => AlignY::Top,
                "middle" | "center" | "centre" => AlignY::Center,
                "bottom" => AlignY::Bottom,
                _ => return Err(Error::not_found("vertical alignment", a, ["baseline", "top", "middle", "bottom"])),
            };
        }
        Ok(())
    }
}
/// Build the letters once to hear about missing fonts and characters now, not at the first render.
fn listen(s: &mut Session, t: &TextData) -> Result<()> {
    if t.body.chars().count() > 100_000 {
        return Err(Error::invalid("more than 100000 letters; split the text over several objects"));
    }
    let (m, notes) = genga_geo::text::to_mesh_with_warnings(t)?;
    notes.into_iter().for_each(|n| s.note(n));
    if m.face_count() == 0 {
        s.note("this text shows nothing");
    }
    Ok(())
}

/// Add 3D text: titles, signs, logos. Any script and direction, with kerning. It stays editable (text.set).
///
/// It lies flat on the ground and reads from above, as in Blender; `upright` stands it up to face the front (-Y). `\n` starts a new line.
#[derive(Deserialize, JsonSchema)]
struct Add {
    text: String,
    #[serde(flatten)]
    look: Look,
    /// stand up and face the front, like rotation [90, 0, 0]
    #[serde(default)]
    upright: bool,
    #[serde(flatten)]
    place: Placement,
    /// existing material to use
    material: Option<String>,
    /// make a simple material of this colour
    color: Option<Color>,
}
fn add(s: &mut Session, p: Add) -> Result<Value> {
    let mut t = TextData { body: p.text.clone(), ..Default::default() };
    p.look.put(&mut t)?;
    let word: String = p.text.split_whitespace().take(3).collect::<Vec<_>>().join(" ").chars().take(24).collect();
    let label = if word.is_empty() { "Text".to_string() } else { word };
    let base = p.place.name.clone().unwrap_or(label);
    t.materials = paint(s, &base, p.material.as_deref(), p.color)?;
    listen(s, &t)?;
    let mut at = p.place.clone();
    if p.upright {
        let turn = at.rotation.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians));
        let q = euler_to_quat(turn, RotationMode::Xyz) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        at.rotation = Some(Xyz(quat_to_euler(q, RotationMode::Xyz).map(f32::to_degrees)));
    }
    let d = s.doc.add_text(&base, t);
    let n = place_new(s, ObjectData::Font(d), &base, &at)?;
    Ok(places(s, &[n]))
}

/// Change the words or the look of text objects.
#[derive(Deserialize, JsonSchema)]
struct Set {
    /// default: the selection
    objects: Option<Names>,
    text: Option<String>,
    #[serde(flatten)]
    look: Look,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let names = s.targets(p.objects.as_ref())?;
    for n in &names {
        let o = s.doc.object(n)?;
        if !matches!(o.data, ObjectData::Font(_)) {
            return Err(Error::invalid(format!("\"{n}\" is a {}, not a text; text.add makes one", o.data.type_name().to_lowercase())));
        }
        single_user(s, n)?;
        let ObjectData::Font(d) = s.doc.object(n)?.data.clone() else { unreachable!() };
        let mut t = (**s.doc.text(&d)?).clone();
        if let Some(b) = &p.text {
            t.body = b.clone();
        }
        p.look.put(&mut t)?;
        listen(s, &t)?;
        *s.doc.text_mut(&d)? = t;
    }
    Ok(places(s, &names))
}

/// Font families on this computer.
#[derive(Deserialize, JsonSchema)]
struct Fonts {
    /// part of the name: "serif", "mono", "Noto"
    search: Option<String>,
}
fn fonts(_: &mut Session, p: Fonts) -> Result<Value> {
    let q = p.search.unwrap_or_default().to_lowercase();
    let all = genga_fonts::families();
    let hits: Vec<&String> = all.iter().filter(|f| f.to_lowercase().contains(&q)).collect();
    if hits.is_empty() {
        return Err(Error::not_found("font", &q, all.iter().map(|f| &**f)));
    }
    let mut v = json!({ "fonts": &hits[..hits.len().min(200)], "default": genga_fonts::DEFAULT_FAMILY });
    if hits.len() > 200 {
        v["and_more"] = json!(hits.len() - 200);
    }
    Ok(v)
}

pub(crate) fn register(r: &mut Registry) {
    r.op("text.add", add);
    r.op("text.set", set);
    r.op("text.fonts", fonts).read_only();
}
