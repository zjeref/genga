//! Texture lookups straight from memory, the same on every device.

use crate::math::*;

/// One picture with its mip levels. Level 0 is the full size, row 0 the top row.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ImageDesc {
    pub texels: *const u8,
    pub width: u32,
    pub height: u32,
    /// `FORMAT_*`, plus `SRGB` when texels must be decoded (after filtering)
    pub format: u32,
    pub levels: u32,
    /// first texel of each level
    pub offset: [u32; 14],
}
unsafe impl Send for ImageDesc {}
unsafe impl Sync for ImageDesc {}

pub const FORMAT_RGBA8: u32 = 0;
pub const FORMAT_R8: u32 = 1;
pub const FORMAT_RGBA16: u32 = 2;
pub const FORMAT_R16: u32 = 3;
/// half floats
pub const FORMAT_RGBA16F: u32 = 4;
pub const FORMAT_R16F: u32 = 5;
pub const SRGB: u32 = 8;
/// has see-through parts: their colours must not bleed into the rest when filtering. Float texels are
/// already multiplied by alpha, others are not
pub const ALPHA: u32 = 16;

pub const LINEAR: u32 = 0;
pub const CLOSEST: u32 = 1;
pub const CUBIC: u32 = 2;
/// cubic when a texel is bigger than a pixel, linear otherwise
pub const SMART: u32 = 3;

pub const REPEAT: u32 = 0;
pub const EXTEND: u32 = 1;
pub const CLIP: u32 = 2;
pub const MIRROR: u32 = 3;
/// around the globe: repeat left-right, stop at the poles
pub const GLOBE: u32 = 4;
/// added to one of the above: colours come out multiplied by alpha, as when nobody asks for alpha
pub const OVER_BLACK: u32 = 8;

/// The parameter of an image instruction: bits 0..3 filter, 3..6 extension, 6: alpha is wanted too.
#[inline(always)]
pub fn extend_of(p: u32) -> u32 {
    p >> 3 & 7 | if p & 64 == 0 { OVER_BLACK } else { 0 }
}
#[inline(always)]
pub fn half_to_f32(h: u32) -> f32 {
    // shift exponent and mantissa into place, then let a multiplication fix the bias (denormals too)
    let m = f32::from_bits((h & 0x7fff) << 13) * f32::from_bits((254 - 15) << 23);
    let m = if h & 0x7c00 == 0x7c00 { 65504.0 } else { m };
    f32::from_bits(m.to_bits() | (h & 0x8000) << 16)
}
/// sRGB to linear for 0..1, off by at most 2e-6: quicker than two logarithms and powers per channel.
#[inline(always)]
fn decode(c: f32) -> f32 {
    let p = ((((((0.062_169_1 * c - 0.277_580_6) * c + 0.544_301) * c - 0.663_274_2) * c + 0.804_605_45) * c + 0.494_246_9) * c + 0.034_663_94) * c + 0.000_870_133_1;
    if c <= 0.04045 { c * (1.0 / 12.92) } else { min(p, 1.0) }
}
/// Whole-number texel position after wrapping, or -1 for "outside".
#[inline(always)]
fn wrap(i: i32, n: i32, mode: u32) -> i32 {
    match mode {
        REPEAT => {
            // one step outside at most, except in tiny pictures
            let r = if i < 0 { i + n } else if i >= n { i - n } else { i };
            if r >= 0 && r < n { r } else { i.rem_euclid(n) }
        }
        CLIP => if i < 0 || i >= n { -1 } else { i },
        MIRROR => {
            let p = 2 * n;
            let r = i % p;
            let r = if r < 0 { r + p } else { r };
            if r < n { r } else { p - 1 - r }
        }
        _ => if i < 0 { 0 } else if i >= n { n - 1 } else { i },
    }
}
#[inline(always)]
unsafe fn load(d: &ImageDesc, i: usize) -> V4 {
    unsafe {
        match d.format & 7 {
            FORMAT_RGBA8 => {
                let t = *(d.texels as *const u32).add(i);
                v4((t & 255) as f32, (t >> 8 & 255) as f32, (t >> 16 & 255) as f32, (t >> 24) as f32) * (1.0 / 255.0)
            }
            FORMAT_R8 => {
                let g = *d.texels.add(i) as f32 * (1.0 / 255.0);
                v4(g, g, g, 1.0)
            }
            FORMAT_RGBA16 | FORMAT_RGBA16F => {
                let p = (d.texels as *const u32).add(i * 2);
                let (a, b) = (*p, *p.add(1));
                let c = [a & 0xffff, a >> 16, b & 0xffff, b >> 16];
                if d.format & 7 == FORMAT_RGBA16F {
                    v4(half_to_f32(c[0]), half_to_f32(c[1]), half_to_f32(c[2]), half_to_f32(c[3]))
                } else {
                    v4(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32) * (1.0 / 65535.0)
                }
            }
            f => {
                let h = *(d.texels as *const u16).add(i) as u32;
                let g = if f == FORMAT_R16F { half_to_f32(h) } else { h as f32 * (1.0 / 65535.0) };
                v4(g, g, g, 1.0)
            }
        }
    }
}
/// Colour (not multiplied by alpha) and alpha. `footprint` is the width of a pixel in UV units; `uv`
/// starts at the bottom left.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
pub unsafe fn sample(d: &ImageDesc, uv: V2, footprint: f32, filter: u32, extend: u32) -> V4 {
    let clear = v4(0.0, 0.0, 0.0, 0.0);
    let (extend, over_black) = (extend & 7, extend & OVER_BLACK != 0);
    if !(abs(uv.x) < 1e7 && abs(uv.y) < 1e7) {
        return clear;
    }
    // stay sharp: the finer of the two nearest levels, samples per pixel do the rest
    let size = max(d.width as f32, d.height as f32);
    let texels = footprint * size;
    let level = if texels >= 2.0 && filter != CLOSEST { min(floor(log2(texels) + 0.001), (d.levels - 1) as f32) as u32 } else { 0 };
    let filter = match filter {
        SMART => if texels < 1.0 { CUBIC } else { LINEAR },
        f => f,
    };
    let (w, h) = (max((d.width >> level) as f32, 1.0), max((d.height >> level) as f32, 1.0));
    let (wi, hi) = (w as i32, h as i32);
    let base = unsafe { *d.offset.get_unchecked(level as usize) } as usize;
    // repeating first keeps precision far away from the origin
    let (mut u, mut v) = (uv.x, uv.y);
    if extend == REPEAT || extend == GLOBE {
        u = fract(u);
    }
    if extend == REPEAT {
        v = fract(v);
    }
    let (ex, ey) = if extend == GLOBE { (REPEAT, EXTEND) } else { (extend, extend) };
    let (column, row) = (|x: i32| wrap(x, wi, ex), |y: i32| wrap(y, hi, ey));
    let at = |x: i32, y: i32| {
        if x < 0 || y < 0 {
            return clear;
        }
        let c = unsafe { load(d, base + (hi - 1 - y) as usize * wi as usize + x as usize) };
        if d.format & (ALPHA | FORMAT_RGBA16F) == ALPHA { (c.xyz() * c.w).extend(c.w) } else { c }
    };
    let (x, y) = (u * w, v * h);
    let mut c = if filter == CLOSEST {
        at(column(floor(x) as i32), row(floor(y) as i32))
    } else {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (fract(x), fract(y));
        let (xi, yi) = (floor(x) as i32, floor(y) as i32);
        if filter == LINEAR {
            let (x0, x1, y0, y1) = (column(xi), column(xi + 1), row(yi), row(yi + 1));
            at(x0, y0).lerp(at(x1, y0), fx).lerp(at(x0, y1).lerp(at(x1, y1), fx), fy)
        } else {
            // uniform cubic B-spline
            let weights = |t: f32| {
                let s = 1.0 - t;
                v4(s * s * s, 4.0 - 6.0 * t * t + 3.0 * t * t * t, 4.0 - 6.0 * s * s + 3.0 * s * s * s, t * t * t) * (1.0 / 6.0)
            };
            let (wx, wy) = (weights(fx), weights(fy));
            let (x0, x1, x2, x3) = (column(xi - 1), column(xi), column(xi + 1), column(xi + 2));
            let line = |y: i32| at(x0, y) * wx.x + at(x1, y) * wx.y + at(x2, y) * wx.z + at(x3, y) * wx.w;
            line(row(yi - 1)) * wy.x + line(row(yi)) * wy.y + line(row(yi + 1)) * wy.z + line(row(yi + 2)) * wy.w
        }
    };
    if (d.format & ALPHA != 0 || extend == CLIP) && c.w > 0.0 && !over_black {
        c = (c.xyz() / c.w).extend(c.w);
    }
    if d.format & SRGB != 0 {
        c = c.xyz().map(decode).extend(c.w);
    }
    c
}

/// Direction to picture position of an equirectangular panorama.
#[inline(always)]
pub fn globe_uv(d: V3) -> V2 {
    let l = d.length();
    if !(l > 0.0) {
        return v2(0.0, 0.0);
    }
    v2(0.5 - atan2(d.y, d.x) / TAU, 0.5 + atan2(d.z, safe_sqrt(d.x * d.x + d.y * d.y)) / PI)
}
/// ... and of a photo of a mirror ball.
#[inline(always)]
pub fn ball_uv(d: V3) -> V2 {
    let d = d.normalize();
    let h = v3(d.x, d.y - 1.0, d.z);
    let h = h * (0.5 / max(sqrt(max(-0.5 * h.y, 0.0)), 1e-6));
    v2(0.5 * h.x + 0.5, 0.5 * h.z + 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_quick_srgb_curve_is_the_real_one() {
        for i in 0..=65535 {
            let c = i as f64 / 65535.0;
            let want = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            assert!((decode(c as f32) as f64 - want).abs() < 2.5e-6, "{c}");
        }
    }
}
