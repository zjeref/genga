//! A small drawing board: colour, cover and relief of a picture, in plain numbers.

use genga_core::*;
use rayon::prelude::*;

/// A picture with its normals. Row 0 is the top.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    /// red, green, blue as they are shown on a screen, and how much is covered
    pub color: Vec<Vec4>,
    /// x to the right, y up, z to the viewer
    pub normal: Vec<Vec3>,
}
pub fn hex(s: &str) -> Vec3 {
    let n = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x808080);
    vec3((n >> 16 & 255) as f32, (n >> 8 & 255) as f32, (n & 255) as f32) / 255.0
}
impl Picture {
    pub fn new(w: usize, h: usize) -> Picture {
        Picture { w, h, color: vec![Vec4::ZERO; w * h], normal: vec![Vec3::Z; w * h] }
    }
    /// Half the size; what is not covered does not mix its colour in.
    pub fn half(&self) -> Picture {
        let (w, h) = (self.w / 2, self.h / 2);
        let cell = |i: usize| {
            let (x, y) = (i % w * 2, i / w * 2);
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| (y + b) * self.w + x + a);
            let cover: f32 = four.iter().map(|i| self.color[*i].w).sum();
            let c = four.iter().map(|i| self.color[*i].truncate() * self.color[*i].w).sum::<Vec3>() / cover.max(1e-6);
            let n = four.iter().map(|i| self.normal[*i] * (self.color[*i].w + 1e-4)).sum::<Vec3>().normalize_or(Vec3::Z);
            (c.extend(cover / 4.0), n)
        };
        let (color, normal) = (0..w * h).into_par_iter().map(cell).unzip();
        Picture { w, h, color, normal }
    }
    /// Colour runs out under what is not covered, so that small copies of the picture get no dark rims.
    pub fn bleed(&mut self, steps: usize) {
        let (w, h) = (self.w, self.h);
        let mut done: Vec<bool> = self.color.iter().map(|c| c.w > 0.02).collect();
        for _ in 0..steps {
            let new: Vec<(usize, Vec3, Vec3)> = (0..w * h).into_par_iter().filter(|i| !done[*i]).filter_map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let (mut c, mut n, mut k) = (Vec3::ZERO, Vec3::ZERO, 0.0);
                for (a, b) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (p, q) = (x + a, y + b);
                    if p < 0 || q < 0 || p >= w as i32 || q >= h as i32 { continue }
                    let j = q as usize * w + p as usize;
                    if done[j] { c += self.color[j].truncate(); n += self.normal[j]; k += 1.0 }
                }
                (k > 0.0).then(|| (i, c / k, n.normalize_or(Vec3::Z)))
            }).collect();
            if new.is_empty() { break }
            for (i, c, n) in new { done[i] = true; self.color[i] = c.extend(self.color[i].w); self.normal[i] = n; }
        }
        // the rest gets the mean colour
        let (sum, k) = (0..w * h).filter(|i| self.color[*i].w > 0.5).fold((Vec3::ZERO, 0.0), |(s, k), i| (s + self.color[i].truncate(), k + 1.0));
        for i in 0..w * h { if !done[i] { self.color[i] = (sum / f32::max(k, 1.0)).extend(0.0) } }
    }
    pub fn paste(&mut self, p: &Picture, x: usize, y: usize) {
        for row in 0..p.h {
            let (a, b) = ((y + row) * self.w + x, row * p.w);
            self.color[a..a + p.w].copy_from_slice(&p.color[b..b + p.w]);
            self.normal[a..a + p.w].copy_from_slice(&p.normal[b..b + p.w]);
        }
    }
    pub fn at(&self, uv: Vec2) -> (Vec4, Vec3) {
        let x = (uv.x * self.w as f32).clamp(0.0, self.w as f32 - 1.0) as usize;
        let y = ((1.0 - uv.y) * self.h as f32).clamp(0.0, self.h as f32 - 1.0) as usize;
        (self.color[y * self.w + x], self.normal[y * self.w + x])
    }
    pub fn color_png(&self) -> Vec<u8> {
        let d: Vec<u8> = self.color.iter().flat_map(|c| c.to_array()).map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();
        png(image::RgbaImage::from_raw(self.w as u32, self.h as u32, d).unwrap().into())
    }
    pub fn normal_png(&self) -> Vec<u8> {
        let d: Vec<u8> = self.normal.iter().flat_map(|n| (*n * 0.5 + 0.5).to_array()).map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();
        png(image::RgbImage::from_raw(self.w as u32, self.h as u32, d).unwrap().into())
    }
}
pub fn png(i: image::DynamicImage) -> Vec<u8> {
    let mut b = std::io::Cursor::new(vec![]);
    i.write_to(&mut b, image::ImageFormat::Png).expect("a picture in memory");
    b.into_inner()
}

/// Random numbers on a grid that repeats after `n` cells.
pub fn grid(x: i32, y: i32, n: [i32; 2], seed: u32) -> f32 {
    let (x, y) = (x.rem_euclid(n[0]) as u32, y.rem_euclid(n[1]) as u32);
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xff_ffff) as f32 / 0x100_0000 as f32
}
/// Smooth noise from 0 to 1 that repeats after `n` cells.
pub fn noise(p: Vec2, n: [i32; 2], seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let f = f * f * (3.0 - 2.0 * f);
    let (x, y) = (i.x as i32, i.y as i32);
    lerp(lerp(grid(x, y, n, seed), grid(x + 1, y, n, seed), f.x), lerp(grid(x, y + 1, n, seed), grid(x + 1, y + 1, n, seed), f.x), f.y)
}
/// Several sizes of noise on top of each other. `p` runs from 0 to 1 over the picture.
pub fn clouds(p: Vec2, n: [i32; 2], layers: u32, seed: u32) -> f32 {
    let (mut sum, mut size, mut all) = (0.0, 1.0, 0.0);
    for l in 0..layers {
        let k = 1 << l;
        let m = [n[0] * k, n[1] * k];
        sum += noise(p * vec2(m[0] as f32, m[1] as f32), m, seed + l * 101) * size;
        all += size;
        size *= 0.5;
    }
    sum / all
}
