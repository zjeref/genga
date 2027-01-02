//! Changes of colour that belong to a single pixel: the wheels, curves and tables of a colourist, and the
//! key that takes a green screen away. Used for rendered pictures and for strips on the time line.

use crate::{Buf, Error, PostSettings, Result, color};
use glam::{Vec2, Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const GREY: f32 = 0.18;
pub const LUMA: Vec3 = vec3(0.2126, 0.7152, 0.0722);

/// What a colourist does to a picture. First the wheels, on light; then curves and table, on the finished
/// colours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grade {
    pub contrast: f32,
    pub saturation: f32,
    /// blue (-1) .. orange (1)
    pub temperature: f32,
    /// green (-1) .. magenta (1)
    pub tint: f32,
    /// added to the shadows
    pub lift: [f32; 3],
    /// middle tones; 1 = unchanged, more = brighter
    pub mid: [f32; 3],
    /// multiplied into the highlights
    pub gain: [f32; 3],
    #[serde(skip_serializing_if = "Curves::is_none")]
    pub curves: Curves,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lut: Option<Arc<ColorTable>>,
    /// 0..1
    pub lut_strength: f32,
}
impl Default for Grade {
    fn default() -> Self {
        Grade { contrast: 0.0, saturation: 0.0, temperature: 0.0, tint: 0.0, lift: [0.0; 3], mid: [1.0; 3], gain: [1.0; 3], curves: Curves::default(), lut: None, lut_strength: 1.0 }
    }
}
impl Grade {
    pub fn of(p: &PostSettings) -> Grade {
        Grade { contrast: p.contrast, saturation: p.saturation, temperature: p.temperature, tint: p.tint, lift: p.lift, mid: p.mid, gain: p.gain, curves: p.curves.clone(), lut: p.lut.clone(), lut_strength: p.lut_strength }
    }
    pub fn write(self, p: &mut PostSettings) {
        (p.contrast, p.saturation, p.temperature, p.tint) = (self.contrast, self.saturation, self.temperature, self.tint);
        (p.lift, p.mid, p.gain, p.curves, p.lut, p.lut_strength) = (self.lift, self.mid, self.gain, self.curves, self.lut, self.lut_strength);
    }
    /// The wheels: scene-linear light in and out.
    pub fn light(&self, mut c: Vec3) -> Vec3 {
        if self.contrast != 0.0 {
            c = (c.max(Vec3::ZERO) / GREY).powf(self.contrast.clamp(-2.0, 2.0).exp2()) * GREY;
        }
        if self.saturation != 0.0 {
            let l = Vec3::splat(c.dot(LUMA));
            c = (l + (c - l) * (1.0 + self.saturation).max(0.0)).max(Vec3::ZERO);
        }
        if self.temperature != 0.0 || self.tint != 0.0 {
            let (t, m) = (self.temperature * 0.5, self.tint * 0.3);
            let w = vec3((t + m).exp2(), (-m).exp2(), (m - t * 1.4).exp2());
            c *= w / w.dot(LUMA);
        }
        let shadow = Vec3::ONE - c.clamp(Vec3::ZERO, Vec3::ONE).map(f32::sqrt);
        c = (c * Vec3::from(self.gain) + Vec3::from(self.lift) * shadow).max(Vec3::ZERO);
        if self.mid != [1.0; 3] {
            // black and white stay, what is brighter than white follows as a line
            let g = Vec3::from(self.mid).max(Vec3::splat(0.05));
            c = Vec3::from_array(std::array::from_fn(|k| if c[k] < 1.0 { c[k].powf(1.0 / g[k]) } else { 1.0 + (c[k] - 1.0) / g[k] }));
        }
        c
    }
    /// Does `display` change anything?
    pub fn has_display(&self) -> bool {
        !self.curves.is_none() || self.lut.is_some() && self.lut_strength != 0.0
    }
    /// Curves and table: colours as they are shown, 0..1.
    pub fn display(&self, mut c: Vec3) -> Vec3 {
        if !self.curves.is_none() {
            c = self.curves.at(c);
        }
        match &self.lut {
            Some(t) if self.lut_strength != 0.0 => c.lerp(t.at(c), self.lut_strength),
            _ => c,
        }
    }
    /// Everything, for a finished picture.
    pub fn picture(&self, c: [u8; 3]) -> [u8; 3] {
        let c = self.light(Vec3::from(color::srgb8_to_linear(c))).clamp(Vec3::ZERO, Vec3::ONE);
        (self.display(c.map(color::linear_to_srgb)).clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).to_array().map(|v| v as u8)
    }
    /// The whole grade as one table, for other programs and for whole pictures.
    pub fn table(&self, name: &str, side: usize) -> ColorTable {
        ColorTable::made(name, side, |c| {
            let l = self.light(c.map(color::srgb_to_linear)).clamp(Vec3::ZERO, Vec3::ONE);
            self.display(l.map(color::linear_to_srgb)).clamp(Vec3::ZERO, Vec3::ONE)
        })
    }
}

/// Lines through points [in, out], 0..1, smooth and without overshooting. Empty = unchanged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub all: Buf<[f32; 2]>,
    pub red: Buf<[f32; 2]>,
    pub green: Buf<[f32; 2]>,
    pub blue: Buf<[f32; 2]>,
}
impl Curves {
    pub fn is_none(&self) -> bool {
        [&self.all, &self.red, &self.green, &self.blue].iter().all(|c| c.is_empty())
    }
    fn at(&self, c: Vec3) -> Vec3 {
        let own = [&self.red, &self.green, &self.blue];
        Vec3::from_array(std::array::from_fn(|k| curve_at(own[k], curve_at(&self.all, c[k]))))
    }
}
/// Cubic through sorted points, slopes limited so that it never turns back (Fritsch and Carlson).
pub fn curve_at(p: &[[f32; 2]], x: f32) -> f32 {
    let n = p.len();
    if n == 0 {
        return x;
    }
    if n == 1 || x <= p[0][0] {
        return p[0][1];
    }
    if x >= p[n - 1][0] {
        return p[n - 1][1];
    }
    let i = p.partition_point(|q| q[0] <= x).clamp(1, n - 1) - 1;
    let rise = |i: usize| (p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]).max(1e-6);
    let slope = |i: usize| {
        if i == 0 { return rise(0) }
        if i == n - 1 { return rise(n - 2) }
        let (a, b) = (rise(i - 1), rise(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let w = (p[i + 1][0] - p[i][0]).max(1e-6);
    let t = (x - p[i][0]) / w;
    let (t2, t3) = (t * t, t * t * t);
    p[i][1] * (2.0 * t3 - 3.0 * t2 + 1.0) + slope(i) * w * (t3 - 2.0 * t2 + t) + p[i + 1][1] * (3.0 * t2 - 2.0 * t3) + slope(i + 1) * w * (t3 - t2)
}

/// A table of colours (3D LUT), as colour programs exchange them in `.cube` files. Red runs fastest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorTable {
    pub name: String,
    pub side: u32,
    pub values: Buf<[f32; 3]>,
}
impl ColorTable {
    pub fn made(name: &str, side: usize, f: impl Fn(Vec3) -> Vec3) -> ColorTable {
        let k = 1.0 / (side - 1) as f32;
        let values: Vec<[f32; 3]> = (0..side * side * side).map(|i| f(vec3((i % side) as f32, (i / side % side) as f32, (i / side / side) as f32) * k).to_array()).collect();
        ColorTable { name: name.into(), side: side as u32, values: values.into() }
    }
    /// Read a `.cube` file, with a 3D or a 1D table.
    pub fn read(name: &str, text: &str) -> Result<ColorTable> {
        let bad = |why: String| Error::invalid(format!("\"{name}\" is no colour table that can be read: {why}"));
        let (mut side, mut line_side, mut low, mut high) = (0usize, 0usize, Vec3::ZERO, Vec3::ONE);
        let mut v: Vec<[f32; 3]> = vec![];
        for (n, l) in text.lines().enumerate() {
            let l = l.split('#').next().unwrap_or("").trim();
            let mut w = l.split_whitespace();
            let Some(first) = w.next() else { continue };
            let size = |w: Option<&str>| w.and_then(|w| w.parse::<usize>().ok()).filter(|s| (2..=65536).contains(s)).ok_or_else(|| bad(format!("line {} has no size", n + 1)));
            let three = |w: &mut dyn Iterator<Item = &str>| -> Option<[f32; 3]> { let x: Vec<f32> = w.map(|x| x.parse().ok()).collect::<Option<_>>()?; (x.len() == 3 && x.iter().all(|x: &f32| x.is_finite())).then(|| [x[0], x[1], x[2]]) };
            match first {
                "TITLE" => {}
                "LUT_3D_SIZE" => side = size(w.next())?,
                "LUT_1D_SIZE" => line_side = size(w.next())?,
                "DOMAIN_MIN" => low = three(&mut w).ok_or_else(|| bad(format!("line {}", n + 1)))?.into(),
                "DOMAIN_MAX" => high = three(&mut w).ok_or_else(|| bad(format!("line {}", n + 1)))?.into(),
                "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => { let x: Vec<f32> = w.filter_map(|x| x.parse().ok()).collect(); if x.len() == 2 { (low, high) = (Vec3::splat(x[0]), Vec3::splat(x[1])) } }
                _ => v.push(three(&mut l.split_whitespace()).ok_or_else(|| bad(format!("line {} is neither a setting nor three numbers", n + 1)))?),
            }
        }
        if side > 129 { return Err(bad(format!("{side} steps are too many; 129 is the most"))) }
        let wide = (high - low).max(Vec3::splat(1e-6));
        if side == 0 && line_side == 0 { return Err(bad("there is no LUT_3D_SIZE in it".into())) }
        let want = if side > 0 { side * side * side } else { line_side };
        if v.len() != want { return Err(bad(format!("{} colours instead of {want}", v.len()))) }
        if side > 0 && low == Vec3::ZERO && high == Vec3::ONE { return Ok(ColorTable { name: name.into(), side: side as u32, values: v.into() }) }
        if side > 0 {
            // another range: looked up once for the usual one
            let t = ColorTable { name: name.into(), side: side as u32, values: v.into() };
            return Ok(ColorTable::made(name, side, |c| t.at((c - low) / wide)));
        }
        let one = |x: f32, k: usize| { let p = x.clamp(0.0, 1.0) * (line_side - 1) as f32; let i = (p as usize).min(line_side - 2); v[i][k] + (v[i + 1][k] - v[i][k]) * (p - i as f32) };
        Ok(ColorTable::made(name, 33, |c| { let c = (c - low) / wide; vec3(one(c.x, 0), one(c.y, 1), one(c.z, 2)) }))
    }
    /// The text of a `.cube` file.
    pub fn cube(&self) -> String {
        use std::fmt::Write;
        let mut s = format!("TITLE \"{}\"\nLUT_3D_SIZE {}\n", self.name.replace('"', ""), self.side);
        for [r, g, b] in self.values.iter() { _ = writeln!(s, "{r:.6} {g:.6} {b:.6}"); }
        s
    }
    /// The colour for a colour, both 0..1, between eight entries.
    pub fn at(&self, c: Vec3) -> Vec3 {
        let n = self.side as usize;
        if n < 2 || self.values.len() != n * n * n { return c }
        let p = c.clamp(Vec3::ZERO, Vec3::ONE) * (n - 1) as f32;
        let i = p.as_uvec3().min(glam::UVec3::splat(n as u32 - 2));
        let f = p - i.as_vec3();
        let get = |x: u32, y: u32, z: u32| Vec3::from(self.values[((i.z + z) as usize * n + (i.y + y) as usize) * n + (i.x + x) as usize]);
        let row = |y, z| get(0, y, z).lerp(get(1, y, z), f.x);
        row(0, 0).lerp(row(1, 0), f.y).lerp(row(0, 1).lerp(row(1, 1), f.y), f.z)
    }
}

/// Takes one colour out of a picture: green and blue screens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenKey {
    /// of the screen, linear
    pub color: [f32; 3],
    /// 0..1: how unlike the screen a colour may be and still be taken away
    pub range: f32,
    /// 0..1: width of the change from gone to there; hair and smoke want more
    pub soft: f32,
    /// 0..1: take the light of the screen off what stays
    pub spill: f32,
}
impl Default for ScreenKey {
    fn default() -> Self {
        ScreenKey { color: [0.0, 0.6, 0.05], range: 0.35, soft: 0.8, spill: 1.0 }
    }
}
impl ScreenKey {
    /// Hue and strength of a colour, without its brightness.
    fn tone(c: Vec3) -> Vec2 {
        let y = c.dot(vec3(0.299, 0.587, 0.114));
        vec2((c.z - y) * 0.564, (c.x - y) * 0.713)
    }
    /// Colour and how much of it is there. Fast enough for films: a few hundred million a second.
    pub fn cut(&self, px: [u8; 3]) -> [u8; 4] {
        let c = Vec3::from(px.map(|v| v as f32 / 255.0));
        let screen = Vec3::from(self.color.map(color::linear_to_srgb));
        let k = ScreenKey::tone(screen);
        let strong = k.length().max(1e-3);
        let way = k / strong;
        let t = ScreenKey::tone(c);
        // how far it goes towards the screen's colour, less what it leans to other colours
        let (along, beside) = (t.dot(way), t.perp_dot(way).abs());
        let like = (along - beside * 0.6) / strong;
        let gone = 1.0 - self.range.clamp(0.02, 0.98);
        let kept = gone * (1.0 - self.soft.clamp(0.02, 1.0));
        let a = ((gone - like) / (gone - kept).max(1e-3)).clamp(0.0, 1.0);
        if a <= 0.0 { return [0; 4] }
        let mut c = c;
        // what shines through the soft parts is the screen
        if a < 1.0 { c = ((c - screen * (1.0 - a)) / a).clamp(Vec3::ZERO, Vec3::ONE) }
        let t = ScreenKey::tone(c);
        let over = (t.dot(way) - t.perp_dot(way).abs() * 0.6).max(0.0) * self.spill;
        if over > 0.0 {
            // move the tone back to grey, keep the brightness
            let d = way * over;
            let (b, r) = (d.x / 0.564, d.y / 0.713);
            c -= vec3(r, -(0.299 * r + 0.114 * b) / 0.587, b);
        }
        let c = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).to_array().map(|v| v as u8);
        [c[0], c[1], c[2], (a * 255.0 + 0.5) as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_go_through_their_points_and_never_turn_back() {
        let p = [[0.0, 0.0], [0.25, 0.15], [0.75, 0.9], [1.0, 1.0]];
        for q in p { assert!((curve_at(&p, q[0]) - q[1]).abs() < 1e-6) }
        let v: Vec<f32> = (0..=200).map(|i| curve_at(&p, i as f32 / 200.0)).collect();
        assert!(v.windows(2).all(|w| w[1] >= w[0] - 1e-6));
        assert_eq!(curve_at(&[], 0.3), 0.3);
    }
    #[test]
    fn a_table_survives_the_file() {
        let g = Grade { temperature: 0.4, mid: [1.2, 1.0, 0.9], curves: Curves { all: vec![[0.0, 0.05], [1.0, 0.95]].into(), ..Default::default() }, ..Default::default() };
        let t = g.table("warm", 33);
        let back = ColorTable::read("warm", &t.cube()).unwrap();
        for c in [vec3(0.2, 0.5, 0.8), vec3(0.9, 0.1, 0.4), Vec3::ONE, Vec3::ZERO] {
            assert!((t.at(c) - back.at(c)).abs().max_element() < 1e-4);
            let direct = Vec3::from(g.picture((c * 255.0 + 0.5).to_array().map(|v| v as u8)).map(|v| v as f32 / 255.0));
            assert!((direct - t.at(c)).abs().max_element() < 0.02, "{c}: {direct} {}", t.at(c));
        }
        assert!(ColorTable::read("x", "LUT_3D_SIZE 2\n0 0 0\n").unwrap_err().to_string().contains("1 colours instead of 8"));
        // a one-dimensional table that inverts, written for a range of 0..2
        let inv = ColorTable::read("i", "LUT_1D_SIZE 2\nDOMAIN_MAX 2 2 2\n1 1 1\n0 0 0\n").unwrap();
        assert!((inv.at(Vec3::splat(0.5)).x - 0.75).abs() < 1e-3);
    }
    #[test]
    fn a_green_screen_goes_and_skin_stays() {
        let k = ScreenKey { color: color::srgb8_to_linear([40, 200, 70]), ..Default::default() };
        assert_eq!(k.cut([40, 200, 70])[3], 0);
        assert_eq!(k.cut([30, 165, 55])[3], 0, "a darker corner of the screen");
        for c in [[224, 172, 140], [70, 45, 35], [30, 40, 150], [250, 250, 250], [10, 10, 10], [200, 30, 40]] {
            let o = k.cut(c);
            assert!(o[3] == 255 && (0..3).all(|i| o[i].abs_diff(c[i]) <= 2), "{c:?} -> {o:?}");
        }
        // half hair, half screen: the colour of the hair comes back
        let hair = k.cut([55, 122, 52]);
        assert!(hair[3] > 20 && hair[3] < 235 && hair[1] < 90, "{hair:?}");
    }
}
