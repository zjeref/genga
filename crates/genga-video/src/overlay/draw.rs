//! Putting pictures on pictures. Colours are mixed as they are on screen (sRGB), like every video
//! editor does it.

use image::RgbaImage;
use rayon::prelude::*;

/// A small picture with premultiplied alpha.
pub struct Layer {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}
fn mul(a: u8, b: u8) -> u8 {
    let v = a as u32 * b as u32 + 128;
    ((v + (v >> 8)) >> 8) as u8
}
fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}
impl Layer {
    pub fn new(w: usize, h: usize) -> Layer {
        Layer { w, h, px: vec![[0; 4]; w * h] }
    }
    fn put(d: &mut [u8; 4], c: [u8; 3], a: u8) {
        if a > 0 {
            for i in 0..3 {
                d[i] = mul(c[i], a) + mul(d[i], 255 - a);
            }
            d[3] = a + mul(d[3], 255 - a);
        }
    }
    pub fn fill_mask(&mut self, mask: &[u8], c: [u8; 3], alpha: f32) {
        let a = byte(alpha);
        self.px.iter_mut().zip(mask).filter(|(_, m)| **m > 0).for_each(|(d, m)| Self::put(d, c, mul(*m, a)));
    }
    /// `b`: x, y, width, height
    pub fn rounded_box(&mut self, b: [f32; 4], radius: f32, c: [u8; 3], alpha: f32) {
        let (cx, cy, hx, hy) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0, b[2] / 2.0, b[3] / 2.0);
        let r = radius.min(hx).min(hy).max(0.0);
        for y in 0..self.h {
            for x in 0..self.w {
                let (qx, qy) = ((x as f32 + 0.5 - cx).abs() - hx + r, (y as f32 + 0.5 - cy).abs() - hy + r);
                let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                Self::put(&mut self.px[y * self.w + x], c, byte((0.5 - d).clamp(0.0, 1.0) * alpha));
            }
        }
    }
    /// A picture with straight alpha (emoji).
    pub fn stamp(&mut self, data: &[u8], w: usize, (x, y): (i32, i32), alpha: f32) {
        let a = byte(alpha);
        for (k, p) in data.chunks_exact(4).enumerate() {
            let (px, py) = (x + (k % w) as i32, y + (k / w) as i32);
            if px >= 0 && py >= 0 && (px as usize) < self.w && (py as usize) < self.h {
                Self::put(&mut self.px[py as usize * self.w + px as usize], [p[0], p[1], p[2]], mul(p[3], a));
            }
        }
    }
    pub fn over(&self, picture: &mut RgbaImage, (x, y): (i32, i32), opacity: f32) {
        let (pw, o) = (picture.width() as usize, byte(opacity));
        if o == 0 || self.w == 0 {
            return;
        }
        let from = (-x).max(0) as usize;
        let n = (self.w as i64 - from as i64).min(pw as i64 - x.max(0) as i64);
        if n <= 0 {
            return;
        }
        let n = n as usize;
        // small ones are done before other threads would have woken up
        picture.par_chunks_exact_mut(pw * 4).enumerate().skip(y.max(0) as usize).take((self.h as i64 + y.min(0) as i64).max(0) as usize).with_min_len(400_000 / n + 1).for_each(|(j, row)| {
            let src = &self.px[(j as i64 - y as i64) as usize * self.w + from..][..n];
            for (d, s) in row[x.max(0) as usize * 4..].chunks_exact_mut(4).zip(src) {
                if s[3] > 0 {
                    let s = if o == 255 { *s } else { s.map(|v| mul(v, o)) };
                    over_premultiplied(d, s);
                }
            }
        });
    }
}
/// `s` (premultiplied) over `d` (straight alpha).
#[inline(always)]
fn over_premultiplied(d: &mut [u8], s: [u8; 4]) {
    let rest = 255 - s[3];
    if d[3] == 255 {
        for i in 0..3 {
            d[i] = s[i].saturating_add(mul(d[i], rest));
        }
        return;
    }
    let below = mul(d[3], rest) as u32;
    let a = s[3] as u32 + below;
    if a > 0 {
        for i in 0..3 {
            d[i] = ((s[i] as u32 * 255 + d[i] as u32 * below + a / 2) / a).min(255) as u8;
        }
        d[3] = a as u8;
    }
}
/// A straight colour with alpha 0..1 over a pixel. For effects that touch every pixel.
#[inline(always)]
pub fn over(d: &mut [u8], c: [u8; 3], a: f32) {
    let a = byte(a);
    if a > 0 {
        over_premultiplied(d, [mul(c[0], a), mul(c[1], a), mul(c[2], a), a]);
    }
}
/// The whole picture in one colour.
pub fn fill(picture: &mut RgbaImage, c: [u8; 3], a: f32) {
    let w = picture.width().max(1) as usize * 4;
    if a > 0.0 {
        picture.par_chunks_mut(w).with_min_len(32).for_each(|r| r.chunks_exact_mut(4).for_each(|d| over(d, c, a)));
    }
}

/// A picture and smaller versions of it, so that it can be drawn at any size without flicker.
pub struct Mips(Vec<RgbaImage>);
impl Mips {
    pub fn new(p: RgbaImage) -> Mips {
        // the smaller ones are made when they are needed
        Mips(vec![p])
    }
    pub fn size(&self) -> (u32, u32) {
        self.0[0].dimensions()
    }
    /// Draw it `w` by `h` big with its top left corner at `x`, `y` (pixels, any fraction).
    pub fn draw(&mut self, picture: &mut RgbaImage, [x, y, w, h]: [f32; 4], opacity: f32) {
        if !(w > 0.0 && h > 0.0 && opacity > 0.0) || !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
            return;
        }
        let (sw, sh) = self.size();
        // at most twice as big as drawn
        let level = (sw as f32 / w).min(sh as f32 / h).max(1.0).log2().floor() as usize;
        while self.0.len() <= level {
            let half = halve(self.0.last().unwrap());
            self.0.push(half);
        }
        let s = &self.0[level];
        let (sw, sh) = (s.width() as f32, s.height() as f32);
        let (kx, ky) = (sw / w, sh / h);
        let pw = picture.width() as usize;
        let (x0, x1) = (x.floor().max(0.0) as usize, ((x + w).ceil().max(0.0) as usize).min(pw));
        let (y0, y1) = (y.floor().max(0.0) as usize, ((y + h).ceil().max(0.0) as usize).min(picture.height() as usize));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let exact = kx == 1.0 && ky == 1.0 && x.fract() == 0.0 && y.fract() == 0.0;
        picture.par_chunks_exact_mut(pw * 4).enumerate().skip(y0).take(y1 - y0).with_min_len(16).for_each(|(j, row)| {
            let v = (j as f32 + 0.5 - y) * ky;
            // edges of half-covered pixels
            let ey = ((j as f32 + 1.0 - y).min(1.0).min(y + h - j as f32)).clamp(0.0, 1.0);
            for (i, d) in (x0..x1).zip(row[x0 * 4..].chunks_exact_mut(4)) {
                if exact {
                    let p = s.get_pixel((i as f32 - x) as u32, (j as f32 - y) as u32);
                    over(d, [p[0], p[1], p[2]], p[3] as f32 / 255.0 * opacity);
                    continue;
                }
                let u = (i as f32 + 0.5 - x) * kx;
                let ex = ((i as f32 + 1.0 - x).min(1.0).min(x + w - i as f32)).clamp(0.0, 1.0);
                let c = sample(s, u, v);
                if c[3] > 0.0 {
                    let k = opacity * ex * ey;
                    over_premultiplied(d, c.map(|v| byte(v / 255.0 * k)));
                }
            }
        });
    }
}
/// Bilinear, premultiplied (0..255), `u` and `v` in pixels; the edge goes on outside.
#[inline(always)]
pub fn sample(s: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (s.width() as i32, s.height() as i32);
    let (x, y) = (u - 0.5, v - 0.5);
    let (xf, yf) = (x.floor(), y.floor());
    let (a, b) = (x - xf, y - yf);
    let raw: &[u8] = s;
    let at = |i: i32, j: i32| {
        let o = (j.clamp(0, h - 1) as usize * w as usize + i.clamp(0, w - 1) as usize) * 4;
        let p = &raw[o..o + 4];
        if p[3] == 255 { [p[0] as f32, p[1] as f32, p[2] as f32, 255.0] } else { let k = p[3] as f32 / 255.0; [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, p[3] as f32] }
    };
    let (i, j) = (xf as i32, yf as i32);
    let (p, q, r, t) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
    std::array::from_fn(|k| (p[k] + (q[k] - p[k]) * a) * (1.0 - b) + (r[k] + (t[k] - r[k]) * a) * b)
}
/// Back to straight alpha.
#[inline(always)]
pub fn straight(c: [f32; 4]) -> [u8; 4] {
    if c[3] <= 0.0 {
        return [0; 4];
    }
    let k = 255.0 / c[3];
    [(c[0] * k + 0.5) as u8, (c[1] * k + 0.5) as u8, (c[2] * k + 0.5) as u8, (c[3] + 0.5) as u8]
}
fn halve(p: &RgbaImage) -> RgbaImage {
    let (w, h) = ((p.width() / 2).max(1), (p.height() / 2).max(1));
    // odd sizes: the picture is squeezed a little instead of losing its edge
    let (kx, ky) = (p.width() as f32 / w as f32, p.height() as f32 / h as f32);
    let mut out = RgbaImage::new(w, h);
    out.par_chunks_exact_mut(w as usize * 4).enumerate().with_min_len(16).for_each(|(j, row)| {
        for (i, d) in row.chunks_exact_mut(4).enumerate() {
            d.copy_from_slice(&straight(sample(p, (i as f32 + 0.5) * kx, (j as f32 + 0.5) * ky)));
        }
    });
    out
}
/// Reads a picture between its pixels, fast when nothing in it is transparent.
pub struct Reader<'a> {
    raw: &'a [u8],
    picture: &'a RgbaImage,
    w: i32,
    h: i32,
    opaque: bool,
}
impl Reader<'_> {
    /// The pixel that covers a place inside the picture.
    #[inline(always)]
    pub fn pixel(&self, u: f32, v: f32) -> [u8; 4] {
        let o = (v as usize * self.w as usize + u as usize) * 4;
        self.raw.get(o..o + 4).map_or([0; 4], |p| [p[0], p[1], p[2], p[3]])
    }
    /// Straight alpha; `u`, `v` in pixels, the edge goes on outside.
    #[inline(always)]
    pub fn at(&self, u: f32, v: f32) -> [u8; 4] {
        // rounding down without a call to `floor`, which is slow on plain x86-64
        const FAR: f32 = 1024.0;
        let (x, y) = (((u + (FAR - 0.5)) * 256.0) as i32 - (FAR as i32) * 256, ((v + (FAR - 0.5)) * 256.0) as i32 - (FAR as i32) * 256);
        let (i, j) = (x >> 8, y >> 8);
        if !self.opaque || i < 0 || j < 0 || i >= self.w - 1 || j >= self.h - 1 {
            return straight(sample(self.picture, u, v));
        }
        let o = (j as usize * self.w as usize + i as usize) * 4;
        // SAFETY: 0 <= i < w - 1 and 0 <= j < h - 1, and the picture has w * h * 4 bytes
        let px = |o: usize| u32::from_le_bytes(unsafe { *self.raw.as_ptr().add(o).cast::<[u8; 4]>() });
        let down = self.w as usize * 4;
        const M: u32 = 0x00ff_00ff;
        let mix = |p: u32, q: u32, a: u32| {
            let rb = (((p & M) * (256 - a) + (q & M) * a + 0x0080_0080) >> 8) & M;
            let ga = (((p >> 8) & M) * (256 - a) + ((q >> 8) & M) * a + 0x0080_0080) & !M;
            rb | ga
        };
        let (a, b) = ((x & 255) as u32, (y & 255) as u32);
        mix(mix(px(o), px(o + 4), a), mix(px(o + down), px(o + down + 4), a), b).to_le_bytes()
    }
}
/// Compute every pixel anew from the old picture. `spare` is memory to work in.
pub fn remap(p: &mut RgbaImage, spare: &mut RgbaImage, f: impl Fn(&Reader, f32, f32) -> [u8; 4] + Sync) {
    if spare.dimensions() != p.dimensions() {
        *spare = RgbaImage::new(p.width(), p.height());
    }
    std::mem::swap(p, spare);
    let w = p.width() as usize;
    let r = Reader { raw: spare.as_raw(), picture: spare, w: w as i32, h: spare.height() as i32, opaque: spare.par_chunks_exact(w * 4).with_min_len(32).all(|r| r.chunks_exact(4).fold(255, |a, p| a & p[3]) == 255) };
    p.par_chunks_exact_mut(w * 4).enumerate().with_min_len(8).for_each(|(j, row)| {
        for (i, d) in row.chunks_exact_mut(4).enumerate() {
            d.copy_from_slice(&f(&r, i as f32 + 0.5, j as f32 + 0.5));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    #[test]
    fn mixing() {
        // half white over black, over half transparent grey, over nothing
        for (d, want) in [([0, 0, 0, 255], [128, 128, 128, 255]), ([100, 100, 100, 128], [203, 203, 203, 192]), ([9, 9, 9, 0], [255, 255, 255, 128])] {
            let mut p = d;
            over(&mut p, [255; 3], 0.5);
            assert!((0..4).all(|i| p[i].abs_diff(want[i]) <= 2), "{d:?} -> {p:?}, expected {want:?}");
        }
    }
    #[test]
    fn pictures_at_any_size() {
        let red = RgbaImage::from_fn(400, 200, |x, _| if x < 200 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 255, 255]) });
        let mut m = Mips::new(red);
        let mut p = RgbaImage::from_pixel(100, 100, Rgba([0, 255, 0, 255]));
        m.draw(&mut p, [25.0, 40.0, 50.0, 25.0], 1.0);
        assert_eq!((p.get_pixel(30, 50).0, p.get_pixel(70, 50).0, p.get_pixel(20, 50).0), ([255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]));
        // partly outside, very small, very big
        for r in [[-30.0, -30.0, 60.0, 60.0], [0.3, 0.3, 0.01, 0.01], [-1e4, -1e4, 3e4, 3e4], [500.0, 0.0, 10.0, 10.0], [f32::NAN; 4]] {
            m.draw(&mut p, r, 1.0);
        }
        // its own size, whole pixels: exact
        let q = RgbaImage::from_fn(9, 7, |x, y| Rgba([x as u8 * 20, y as u8 * 30, 77, 255]));
        let mut p = RgbaImage::new(20, 20);
        Mips::new(q.clone()).draw(&mut p, [3.0, 4.0, 9.0, 7.0], 1.0);
        assert!(q.enumerate_pixels().all(|(x, y, v)| p.get_pixel(x + 3, y + 4) == v));
    }
}
