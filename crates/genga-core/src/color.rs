//! Colour conversions and parsing. The data model stores scene-linear values; people and agents
//! write `"#ff8800"` or `"tomato"`, which are sRGB.

use crate::{Error, Result, Value};

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}
pub fn srgb8_to_linear(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| srgb_to_linear(v as f32 / 255.0))
}
pub fn linear_to_srgb8(c: [f32; 3]) -> [u8; 3] {
    c.map(|v| (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8)
}

pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h, if max > 0.0 { d / max } else { 0.0 }, max]
}
pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// The shadow colour an animator would pick for a lit colour: darker, a little richer, warm colours
/// lean to red, the others to blue-violet. Linear RGB in and out.
pub fn shade_of(lit: [f32; 3]) -> [f32; 3] {
    let [h, s, v] = rgb_to_hsv(lit.map(linear_to_srgb));
    let warm = h < 0.18 || h > 0.9;
    let goal = if warm { 0.98 } else { 0.72 };
    let mut d = (goal - h).rem_euclid(1.0);
    if d > 0.5 {
        d -= 1.0;
    }
    let h = if s < 0.04 { goal } else { h + d.clamp(-0.045, 0.045) };
    let s = if s < 0.04 { 0.12 } else { (s * 1.12 + 0.06).min(1.0) };
    hsv_to_rgb([h.rem_euclid(1.0), s, v * 0.74]).map(srgb_to_linear)
}

/// Accepts `[r,g,b]` / `[r,g,b,a]` (linear), `"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"` or a CSS-style name
/// (both sRGB). Returns linear RGBA.
pub fn parse_color(v: &Value) -> Result<[f32; 4]> {
    match v {
        Value::Array(a) if a.len() == 3 || a.len() == 4 => {
            let mut c = [0.0, 0.0, 0.0, 1.0];
            for (i, x) in a.iter().enumerate() {
                c[i] = x.as_f64().ok_or_else(|| Error::invalid(format!("colour component {i} is not a number")))? as f32;
            }
            Ok(c)
        }
        Value::Number(n) => {
            let g = n.as_f64().unwrap_or(0.0) as f32;
            Ok([g, g, g, 1.0])
        }
        Value::String(s) => parse_color_str(s),
        _ => Err(Error::invalid(format!("not a colour: {v}. Use [r,g,b] (linear), \"#rrggbb\" or a name like \"tomato\""))),
    }
}

pub fn parse_color_str(s: &str) -> Result<[f32; 4]> {
    let t = s.trim().to_lowercase();
    if let Some(h) = t.strip_prefix('#') {
        let bad = || Error::invalid(format!("bad hex colour \"{s}\""));
        let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        if !h.is_ascii() || (h.len() != 6 && h.len() != 8) {
            return Err(bad());
        }
        let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_err(|_| bad());
        let [r, g, bl] = srgb8_to_linear([b(0)?, b(2)?, b(4)?]);
        let a = if h.len() == 8 { b(6)? as f32 / 255.0 } else { 1.0 };
        return Ok([r, g, bl, a]);
    }
    let key: String = t.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    match NAMED.iter().find(|(n, _)| *n == key) {
        Some((_, hex)) => {
            let [r, g, b] = srgb8_to_linear([(hex >> 16) as u8, (hex >> 8) as u8, *hex as u8]);
            Ok([r, g, b, 1.0])
        }
        None => Err(Error::not_found("colour", s, NAMED.iter().map(|(n, _)| *n))),
    }
}

pub const NAMED: &[(&str, u32)] = &[
    ("white", 0xffffff), ("black", 0x000000), ("gray", 0x808080), ("grey", 0x808080), ("silver", 0xc0c0c0),
    ("lightgray", 0xd3d3d3), ("darkgray", 0x404040), ("charcoal", 0x2b2b2b), ("red", 0xe03131), ("crimson", 0xdc143c),
    ("maroon", 0x800000), ("tomato", 0xff6347), ("coral", 0xff7f50), ("salmon", 0xfa8072), ("orange", 0xff8c1a),
    ("amber", 0xffbf00), ("gold", 0xffd700), ("yellow", 0xffe033), ("cream", 0xfff5d6), ("ivory", 0xfffff0),
    ("beige", 0xf5f5dc), ("sand", 0xd9c08c), ("tan", 0xd2b48c), ("brown", 0x7a4a2a), ("chocolate", 0x5c3317),
    ("wood", 0x9c6b3f), ("darkwood", 0x4a2f1d), ("olive", 0x808000), ("lime", 0x9be33a), ("green", 0x2f9e44),
    ("forest", 0x1f5c2e), ("mint", 0xa8e6cf), ("teal", 0x128080), ("cyan", 0x22d3ee), ("turquoise", 0x40e0d0),
    ("skyblue", 0x87ceeb), ("blue", 0x2563eb), ("royalblue", 0x4169e1), ("navy", 0x14213d), ("indigo", 0x4b0082),
    ("violet", 0x8f5bea), ("purple", 0x7b2cbf), ("lavender", 0xd8ccff), ("magenta", 0xe0219e), ("pink", 0xff9ecb),
    ("hotpink", 0xff4fa0), ("rose", 0xf43f6e), ("peach", 0xffcba4), ("skin", 0xf6cdb2), ("tanskin", 0xc98f63),
    ("brownskin", 0x8d5a3a), ("steel", 0x8a9099), ("copper", 0xb87333), ("brass", 0xb5a642), ("bronze", 0xcd7f32),
];

/// Black-body colour for a temperature in kelvin, normalised to luminance 1. Linear RGB.
pub fn blackbody(kelvin: f32) -> [f32; 3] {
    // Planckian locus (Kim et al. 2002 cubic fit), then xyY to linear Rec.709
    let t = kelvin.clamp(1000.0, 25000.0) as f64;
    let (a, b, c) = (1e9 / (t * t * t), 1e6 / (t * t), 1e3 / t);
    let x = if t < 4000.0 {
        -0.2661239 * a - 0.2343589 * b + 0.8776956 * c + 0.179910
    } else {
        -3.0258469 * a + 2.1070379 * b + 0.2226347 * c + 0.240390
    };
    let y = if t < 2222.0 {
        -1.1063814 * x * x * x - 1.34811020 * x * x + 2.18555832 * x - 0.20219683
    } else if t < 4000.0 {
        -0.9549476 * x * x * x - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x * x * x - 5.87338670 * x * x + 3.75112997 * x - 0.37001483
    };
    let (xx, zz) = (x / y, (1.0 - x - y) / y);
    [
        (3.2404542 * xx - 1.5371385 - 0.4985314 * zz).max(0.0) as f32,
        (-0.9692660 * xx + 1.8760108 + 0.0415560 * zz).max(0.0) as f32,
        (0.0556434 * xx - 0.2040259 + 1.0572252 * zz).max(0.0) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours_parse() {
        assert_eq!(parse_color_str("#fff").unwrap(), [1.0, 1.0, 1.0, 1.0]);
        assert!(parse_color_str("Sky Blue").unwrap()[2] > 0.5);
        assert!(parse_color_str("tomatoe").unwrap_err().to_string().contains("tomato"));
        let c = [0.2, 0.5, 0.9];
        let r = hsv_to_rgb(rgb_to_hsv(c));
        assert!((0..3).all(|i| (r[i] - c[i]).abs() < 1e-5));
        let skin = parse_color_str("skin").unwrap();
        let shade = shade_of([skin[0], skin[1], skin[2]]);
        assert!(shade[0] < skin[0] && shade[0] / shade[2] > skin[0] / skin[2], "warm shadows: {shade:?}");
        let grey = shade_of([0.5; 3]);
        assert!(grey[2] > grey[1] && grey[0] < 0.5, "cool shadows on grey: {grey:?}");
        let w = blackbody(6504.0);
        assert!((w[0] - w[2]).abs() < 0.12, "{w:?}");
    }
}
