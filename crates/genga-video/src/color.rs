//! 8-bit sRGB pictures to Y'CbCr BT.709 4:2:0, the format every video player expects.

use image::RgbaImage;
use rayon::prelude::*;

// 16.16 fixed point, limited range (Y 16..235, C 16..240)
const fn fix(v: f64) -> i32 {
    (v * 65536.0 + if v < 0.0 { -0.5 } else { 0.5 }) as i32
}
const KR: f64 = 0.2126;
const KB: f64 = 0.0722;
const KG: f64 = 1.0 - KR - KB;
const YS: f64 = 219.0 / 255.0;
const CS: f64 = 224.0 / 255.0;
const Y: [i32; 3] = [fix(KR * YS), fix(KG * YS), fix(KB * YS)];
const CB: [i32; 3] = [fix(-KR / (2.0 - 2.0 * KB) * CS), -fix(-KR / (2.0 - 2.0 * KB) * CS) - fix(0.5 * CS), fix(0.5 * CS)];
const CR: [i32; 3] = [fix(0.5 * CS), -fix(0.5 * CS) - fix(-KB / (2.0 - 2.0 * KR) * CS), fix(-KB / (2.0 - 2.0 * KR) * CS)];

/// Where the converted planes go. `uv` is interleaved (NV12); see [`to_i420`] for separate planes.
pub struct Nv12<'a> {
    pub y: &'a mut [u8],
    pub y_stride: usize,
    pub uv: &'a mut [u8],
    pub uv_stride: usize,
}

/// Width and height must be even. Transparent pixels are laid over black. Chroma sits where MPEG
/// expects it (left, between the rows).
pub fn to_nv12(p: &RgbaImage, out: Nv12) {
    let w = p.width() as usize;
    debug_assert!(w % 2 == 0 && p.height() % 2 == 0);
    let rows = out.y.par_chunks_mut(out.y_stride * 2).zip(out.uv.par_chunks_mut(out.uv_stride)).zip(p.par_chunks_exact(w * 8));
    rows.with_min_len(8).for_each(|((y, uv), src)| {
        let (y0, y1) = y.split_at_mut(out.y_stride);
        let opaque = src.iter().skip(3).step_by(4).fold(255, |a, v| a & v) == 255;
        if opaque {
            rows2(src, y0, y1, uv, w);
        } else {
            let flat: Vec<u8> = src.chunks_exact(4).flat_map(|p| [over_black(p[0], p[3]), over_black(p[1], p[3]), over_black(p[2], p[3]), 255]).collect();
            rows2(&flat, y0, y1, uv, w);
        }
    });
}
fn over_black(v: u8, a: u8) -> u8 {
    ((v as u32 * a as u32 + 127) / 255) as u8
}

/// Planes one after the other: Y, U, V.
pub fn to_i420(p: &RgbaImage) -> Vec<u8> {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let mut out = vec![0; w * h * 3 / 2];
    let mut uv = vec![0; w * h / 2];
    let (y, c) = out.split_at_mut(w * h);
    to_nv12(p, Nv12 { y, y_stride: w, uv: &mut uv, uv_stride: w });
    let (u, v) = c.split_at_mut(w * h / 4);
    u.iter_mut().zip(v).zip(uv.chunks_exact(2)).for_each(|((u, v), s)| (*u, *v) = (s[0], s[1]));
    out
}

fn rows2(src: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8], w: usize) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: just checked
        return unsafe { rows2_avx2(src, y0, y1, uv, w) };
    }
    rows2_any(src, y0, y1, uv, w)
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn rows2_avx2(src: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8], w: usize) {
    rows2_any(src, y0, y1, uv, w)
}
#[inline(always)]
fn rgb(p: &[u8]) -> [i32; 3] {
    let v = i32::from_le_bytes([p[0], p[1], p[2], p[3]]);
    [v & 255, (v >> 8) & 255, (v >> 16) & 255]
}
#[inline(always)]
fn rows2_any(src: &[u8], y0: &mut [u8], y1: &mut [u8], uv: &mut [u8], w: usize) {
    let (a, b) = src.split_at(w * 4);
    for (row, y) in [(a, y0), (b, y1)] {
        for (p, y) in row.chunks_exact(4).zip(y) {
            let [r, g, b] = rgb(p);
            *y = ((Y[0] * r + Y[1] * g + Y[2] * b + (16 << 16) + 32768) >> 16) as u8;
        }
    }
    // chroma: 1 2 1 across, 1 1 down
    let mut left = [0; 3];
    let n = w / 2;
    let mut sum = [[0i32; 3]; 2];
    for (i, ((pa, pb), c)) in a.chunks_exact(8).zip(b.chunks_exact(8)).zip(uv.chunks_exact_mut(2)).enumerate().take(n) {
        for k in 0..2 {
            let (x, y) = (rgb(&pa[k * 4..]), rgb(&pb[k * 4..]));
            sum[k] = [x[0] + y[0], x[1] + y[1], x[2] + y[2]];
        }
        if i == 0 {
            left = sum[0];
        }
        let m = [left[0] + 2 * sum[0][0] + sum[1][0], left[1] + 2 * sum[0][1] + sum[1][1], left[2] + 2 * sum[0][2] + sum[1][2]];
        left = sum[1];
        // m is 8 times too big: 16 + 3 fraction bits
        const HALF: i32 = (128 << 19) + (1 << 18);
        c[0] = ((CB[0] * m[0] + CB[1] * m[1] + CB[2] * m[2] + HALF) >> 19) as u8;
        c[1] = ((CR[0] * m[0] + CR[1] * m[1] + CR[2] * m[2] + HALF) >> 19) as u8;
    }
}

/// Back again, for decoded movies. `full` = full-range input, `m601` = old SD matrix.
pub struct Yuv<'a> {
    pub y: &'a [u8],
    pub y_stride: usize,
    /// NV12 interleaved chroma
    pub uv: &'a [u8],
    pub uv_stride: usize,
    pub full: bool,
    pub m601: bool,
}
pub fn to_rgba(s: &Yuv, w: usize, h: usize) -> RgbaImage {
    let (kr, kb) = if s.m601 { (0.299, 0.114) } else { (KR as f32, KB as f32) };
    let kg = 1.0 - kr - kb;
    let (ys, cs, y0) = if s.full { (1.0, 1.0, 0.0) } else { (255.0 / 219.0, 255.0 / 224.0, 16.0) };
    let (rv, bu) = ((2.0 - 2.0 * kr) * cs, (2.0 - 2.0 * kb) * cs);
    let (gu, gv) = (-bu * kb / kg, -rv * kr / kg);
    let mut out = vec![255u8; w * h * 4];
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    out.par_chunks_exact_mut(w * 4).enumerate().for_each(|(j, row)| {
        let y = &s.y[j * s.y_stride..][..w];
        // chroma rows sit between luma rows: blend 3:1
        let near = j / 2;
        let far = if j % 2 == 1 { (near + 1).min(ch - 1) } else { near.saturating_sub(1) };
        let (a, b) = (&s.uv[near * s.uv_stride..][..cw * 2], &s.uv[far * s.uv_stride..][..cw * 2]);
        let c = |i: usize, k: usize| (a[i * 2 + k] as f32 * 3.0 + b[i * 2 + k] as f32) * 0.25;
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let i = x / 2;
            let (mut u, mut v) = (c(i, 0), c(i, 1));
            if x % 2 == 1 && i + 1 < cw {
                (u, v) = ((u + c(i + 1, 0)) * 0.5, (v + c(i + 1, 1)) * 0.5);
            }
            let (l, u, v) = ((y[x] as f32 - y0) * ys, u - 128.0, v - 128.0);
            p[0] = (l + rv * v + 0.5) as u8;
            p[1] = (l + gu * u + gv * v + 0.5) as u8;
            p[2] = (l + bu * u + 0.5) as u8;
        }
    });
    RgbaImage::from_raw(w as u32, h as u32, out).expect("size matches")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn known_colours() {
        // BT.709 limited range, from the standard's equations
        for (c, y, cb, cr) in [([255, 255, 255], 235, 128, 128), ([0, 0, 0], 16, 128, 128), ([128, 128, 128], 126, 128, 128), ([255, 0, 0], 63, 102, 240), ([0, 255, 0], 173, 42, 26), ([0, 0, 255], 32, 240, 118)] {
            let i = to_i420(&RgbaImage::from_pixel(4, 2, Rgba([c[0], c[1], c[2], 255])));
            assert_eq!((i[0], i[8], i[10]), (y, cb, cr), "{c:?}");
        }
        let half = to_i420(&RgbaImage::from_pixel(2, 2, Rgba([255, 255, 255, 128])));
        assert_eq!(half[0], 126, "transparent white lies over black");
    }
    #[test]
    fn there_and_back() {
        // smooth picture: chroma subsampling must not shift anything
        let p = RgbaImage::from_fn(64, 48, |x, y| Rgba([(x * 4) as u8, (y * 5) as u8, (255 - x * 2 - y) as u8, 255]));
        let (w, h) = (64, 48);
        let (mut y, mut uv) = (vec![0; w * h], vec![0; w * h / 2]);
        to_nv12(&p, Nv12 { y: &mut y, y_stride: w, uv: &mut uv, uv_stride: w });
        let q = to_rgba(&Yuv { y: &y, y_stride: w, uv: &uv, uv_stride: w, full: false, m601: false }, w, h);
        let worst = p.enumerate_pixels().filter(|(x, y, _)| *x > 1 && *x < 62 && *y > 1 && *y < 46).map(|(x, y, a)| (0..3).map(|i| a[i].abs_diff(q.get_pixel(x, y)[i])).max().unwrap()).max().unwrap();
        assert!(worst <= 4, "{worst}");
    }
}
