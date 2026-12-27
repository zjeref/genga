//! Colour spaces and the blend modes of the Mix node.

use crate::math::*;

#[inline(always)]
pub fn rgb_to_hsv(c: V3) -> V3 {
    let hi = max(c.x, max(c.y, c.z));
    let d = hi - min(c.x, min(c.y, c.z));
    let s = if hi != 0.0 { d / hi } else { 0.0 };
    if s == 0.0 {
        return v3(0.0, 0.0, hi);
    }
    v3(hue(c, hi, d), s, hi)
}
#[inline(always)]
fn hue(c: V3, hi: f32, d: f32) -> f32 {
    let h = if c.x == hi {
        (c.y - c.z) / d
    } else if c.y == hi {
        2.0 + (c.z - c.x) / d
    } else {
        4.0 + (c.x - c.y) / d
    } * (1.0 / 6.0);
    if h < 0.0 { h + 1.0 } else { h }
}
/// Where channel `n` sits on the colour wheel, 0..1.
#[inline(always)]
fn wheel(h: f32, n: f32) -> f32 {
    let k = fract(h + n * (1.0 / 6.0)) * 6.0;
    saturate(min(k, 4.0 - k))
}
#[inline(always)]
pub fn hsv_to_rgb(c: V3) -> V3 {
    if c.y == 0.0 {
        return V3::splat(c.z);
    }
    v3(wheel(c.x, 5.0), wheel(c.x, 3.0), wheel(c.x, 1.0)).map(|k| c.z * (1.0 - c.y * k))
}
#[inline(always)]
pub fn rgb_to_hsl(c: V3) -> V3 {
    let hi = max(c.x, max(c.y, c.z));
    let lo = min(c.x, min(c.y, c.z));
    let l = min(1.0, (hi + lo) * 0.5);
    let d = hi - lo;
    if d == 0.0 {
        return v3(0.0, 0.0, l);
    }
    v3(hue(c, hi, d), if l > 0.5 { d / (2.0 - hi - lo) } else { d / (hi + lo) }, l)
}
#[inline(always)]
pub fn hsl_to_rgb(c: V3) -> V3 {
    let chroma = (1.0 - abs(2.0 * c.z - 1.0)) * c.y;
    v3(wheel(c.x, 5.0), wheel(c.x, 3.0), wheel(c.x, 1.0)).map(|k| (0.5 - k) * chroma + c.z)
}

pub const MIX: u32 = 0;
pub const DARKEN: u32 = 1;
pub const MULTIPLY: u32 = 2;
pub const BURN: u32 = 3;
pub const LIGHTEN: u32 = 4;
pub const SCREEN: u32 = 5;
pub const DODGE: u32 = 6;
pub const ADD: u32 = 7;
pub const OVERLAY: u32 = 8;
pub const SOFT_LIGHT: u32 = 9;
pub const LINEAR_LIGHT: u32 = 10;
pub const DIFFERENCE: u32 = 11;
pub const EXCLUSION: u32 = 12;
pub const SUBTRACT: u32 = 13;
pub const DIVIDE: u32 = 14;
pub const HUE: u32 = 15;
pub const SATURATION: u32 = 16;
pub const COLOR: u32 = 17;
pub const VALUE: u32 = 18;

#[inline(always)]
fn both(a: V3, b: V3, f: impl Fn(f32, f32) -> f32) -> V3 {
    v3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}
#[inline(always)]
pub fn blend(mode: u32, t: f32, a: V3, b: V3) -> V3 {
    let r = 1.0 - t;
    match mode {
        MIX => a.lerp(b, t),
        DARKEN => a.lerp(a.min(b), t),
        MULTIPLY => a * (V3::splat(r) + b * t),
        BURN => both(a, b, |a, b| {
            let k = r + t * b;
            if k <= 0.0 { 0.0 } else { saturate(1.0 - (1.0 - a) / k) }
        }),
        LIGHTEN => a.lerp(a.max(b), t),
        SCREEN => V3::ONE - (V3::splat(r) + (V3::ONE - b) * t) * (V3::ONE - a),
        DODGE => both(a, b, |a, b| {
            let k = 1.0 - t * b;
            if a == 0.0 {
                0.0
            } else if k <= 0.0 {
                1.0
            } else {
                min(a / k, 1.0)
            }
        }),
        ADD => a + b * t,
        OVERLAY => both(a, b, |a, b| if a < 0.5 { a * (r + 2.0 * t * b) } else { 1.0 - (r + 2.0 * t * (1.0 - b)) * (1.0 - a) }),
        SOFT_LIGHT => both(a, b, |a, b| r * a + t * ((1.0 - a) * b * a + a * (1.0 - (1.0 - b) * (1.0 - a)))),
        LINEAR_LIGHT => a + (b * 2.0 - V3::ONE) * t,
        DIFFERENCE => a.lerp((a - b).map(abs), t),
        EXCLUSION => a.lerp(a + b - a * b * 2.0, t).max(V3::ZERO),
        SUBTRACT => a - b * t,
        DIVIDE => both(a, b, |a, b| if b != 0.0 { r * a + t * a / b } else { a }),
        HUE | SATURATION | COLOR | VALUE => {
            let (ha, hb) = (rgb_to_hsv(a), rgb_to_hsv(b));
            match mode {
                HUE if hb.y != 0.0 => a.lerp(hsv_to_rgb(v3(hb.x, ha.y, ha.z)), t),
                SATURATION if ha.y != 0.0 => hsv_to_rgb(v3(ha.x, mix(ha.y, hb.y, t), ha.z)),
                COLOR if hb.y != 0.0 => a.lerp(hsv_to_rgb(v3(hb.x, hb.y, ha.z)), t),
                VALUE => hsv_to_rgb(v3(ha.x, ha.y, mix(ha.z, hb.z, t))),
                _ => a,
            }
        }
        _ => a,
    }
}
