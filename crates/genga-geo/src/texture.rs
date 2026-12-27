//! Procedural textures and image lookups for the Displace modifier.

use genga_core::*;
use std::sync::{Arc, Mutex, Weak};

/// Decoded picture, linear RGB as stored in the file (no colour conversion: heights are data).
pub(crate) struct Pixels {
    width: usize,
    height: usize,
    data: Vec<Vec3>,
}
impl Pixels {
    /// Bilinear, repeating; (0, 0) is the lower left corner.
    pub fn sample(&self, uv: Vec2) -> Vec3 {
        let (w, h) = (self.width as f32, self.height as f32);
        let (x, y) = (uv.x.rem_euclid(1.0) * w - 0.5, (1.0 - uv.y.rem_euclid(1.0)) * h - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let at = |i: f32, j: f32| self.data[(j as i64).rem_euclid(self.height as i64) as usize * self.width + (i as i64).rem_euclid(self.width as i64) as usize];
        let (fx, fy) = (x - x0, y - y0);
        at(x0, y0).lerp(at(x0 + 1.0, y0), fx).lerp(at(x0, y0 + 1.0).lerp(at(x0 + 1.0, y0 + 1.0), fx), fy)
    }
}
/// Decode an image datablock once and keep it while the datablock lives.
pub(crate) fn pixels(img: &Arc<Image>) -> Option<Arc<Pixels>> {
    static CACHE: Mutex<Vec<(Weak<Image>, Arc<Pixels>)>> = Mutex::new(vec![]);
    if let Some(p) = CACHE.lock().unwrap().iter().find(|(w, _)| w.as_ptr() == Arc::as_ptr(img)).map(|x| x.1.clone()) {
        return Some(p);
    }
    let p = Arc::new(decode(img)?);
    let mut c = CACHE.lock().unwrap();
    c.retain(|(w, _)| w.strong_count() > 0);
    c.push((Arc::downgrade(img), p.clone()));
    Some(p)
}
fn decode(img: &Image) -> Option<Pixels> {
    let d = if !img.packed.is_empty() {
        image::load_from_memory(&img.packed).ok()?
    } else if !img.filepath.is_empty() {
        image::open(img.filepath.trim_start_matches("//")).ok()?
    } else {
        let g = img.generated.as_ref()?;
        let (w, h) = (g.width.clamp(1, 1024) as usize, g.height.clamp(1, 1024) as usize);
        let c = vec3(g.color[0], g.color[1], g.color[2]);
        let cell = |x: usize, y: usize| if g.uv_grid && (x * 8 / w + y * 8 / h) % 2 == 1 { c * 0.5 } else { c };
        return Some(Pixels { width: w, height: h, data: (0..w * h).map(|i| cell(i % w, i / w)).collect() });
    };
    let d = d.into_rgb32f();
    let (width, height) = (d.width() as usize, d.height() as usize);
    if width == 0 || height == 0 {
        return None;
    }
    Some(Pixels { width, height, data: d.pixels().map(|p| Vec3::from(p.0)).collect() })
}

/// Texture colour at a point: different noise per channel, so that RGB displacement moves in all
/// directions.
pub(crate) fn color(t: &Texture, p: Vec3) -> Vec3 {
    let channel = |k: u32| value(&Texture { seed: t.seed.wrapping_add(k * 101), ..t.clone() }, p);
    vec3(channel(0), channel(1), channel(2))
}
/// Texture brightness at a point, 0..1.
pub(crate) fn value(t: &Texture, p: Vec3) -> f32 {
    let q = (p + t.offset) / if t.noise_scale.abs() < 1e-6 { 1e-6 } else { t.noise_scale };
    let depth = t.noise_depth.min(24);
    let seed = t.seed;
    let v = match t.kind {
        TextureKind::None | TextureKind::Image => 1.0,
        TextureKind::Clouds => fbm(q, depth, 0.5, seed) * 0.8 + 0.5,
        TextureKind::Musgrave => {
            // ridged multifractal: mountains with sharp crests
            let (mut sum, mut amp, mut f, mut prev, mut norm) = (0.0, 0.5, 1.0, 1.0, 0.0);
            for i in 0..=depth.max(3) {
                let n = 1.0 - gradient(q * f, seed.wrapping_add(i)).abs();
                sum += n * n * amp * prev;
                norm += amp;
                prev = n * n;
                amp *= 0.5;
                f *= 2.0;
            }
            sum / norm
        }
        TextureKind::Voronoi => cell_distance(q, seed),
        TextureKind::Wood => {
            let d = q.length() * 2.0 + fbm(q, depth, 0.5, seed) * 0.8;
            (d * std::f32::consts::PI).sin() * 0.5 + 0.5
        }
        TextureKind::Marble => {
            let v = (q.x + q.y + q.z) * 0.5 + turbulence(q, depth, seed) * 2.5;
            (v * std::f32::consts::PI).sin() * 0.5 + 0.5
        }
        TextureKind::Stucci => {
            (turbulence(q, depth, seed) * 1.8).clamp(0.0, 1.0).powf(1.5)
        }
    };
    v.clamp(0.0, 1.0)
}
fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ (x as u32).wrapping_mul(0x85EB_CA77) ^ (y as u32).wrapping_mul(0xC2B2_AE3D) ^ (z as u32).wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}
/// Gradient noise, about -1..1, zero mean.
pub(crate) fn gradient(p: Vec3, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let g = |dx: i32, dy: i32, dz: i32| {
        let d = f - vec3(dx as f32, dy as f32, dz as f32);
        // twelve edge directions of a cube
        let (a, b, c) = (d.x, d.y, d.z);
        match hash(x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz), seed) % 12 {
            0 => a + b, 1 => a - b, 2 => b - a, 3 => -a - b,
            4 => a + c, 5 => a - c, 6 => c - a, 7 => -a - c,
            8 => b + c, 9 => b - c, 10 => c - b, _ => -b - c,
        }
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    l(
        l(l(g(0, 0, 0), g(1, 0, 0), u.x), l(g(0, 1, 0), g(1, 1, 0), u.x), u.y),
        l(l(g(0, 0, 1), g(1, 0, 1), u.x), l(g(0, 1, 1), g(1, 1, 1), u.x), u.y),
        u.z,
    )
}
/// Fractal sum of `octaves + 1` layers, about -1..1.
pub(crate) fn fbm(p: Vec3, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for i in 0..=octaves {
        sum += gradient(p * f, seed.wrapping_add(i * 31)) * amp;
        norm += amp;
        amp *= gain;
        f *= 2.0;
    }
    sum / norm
}
fn turbulence(p: Vec3, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for i in 0..=octaves {
        sum += gradient(p * f, seed.wrapping_add(i * 31)).abs() * amp;
        norm += amp;
        amp *= 0.5;
        f *= 2.0;
    }
    sum / norm
}
/// Distance to the nearest random point.
fn cell_distance(p: Vec3, seed: u32) -> f32 {
    let i = p.floor();
    let mut best = f32::INFINITY;
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let c = i + vec3(x as f32, y as f32, z as f32);
                let h = hash(c.x as i32, c.y as i32, c.z as i32, seed);
                let q = c + vec3((h & 1023) as f32, (h >> 10 & 1023) as f32, (h >> 20 & 1023) as f32) / 1023.0;
                best = best.min(q.distance_squared(p));
            }
        }
    }
    best.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn noise_is_smooth_and_centred() {
        let mut r = Rng::new(1);
        let (mut sum, mut max) = (0.0, 0.0f32);
        for _ in 0..20_000 {
            let p = vec3(r.range(-50.0, 50.0), r.range(-50.0, 50.0), r.range(-50.0, 50.0));
            let v = gradient(p, 7);
            sum += v;
            max = max.max(v.abs());
            assert!((gradient(p + Vec3::splat(1e-3), 7) - v).abs() < 0.02);
        }
        assert!((sum / 20_000.0f32).abs() < 0.02 && max <= 1.05 && max > 0.7, "{sum} {max}");
        for kind in [TextureKind::Clouds, TextureKind::Voronoi, TextureKind::Musgrave, TextureKind::Wood, TextureKind::Marble, TextureKind::Stucci] {
            let t = Texture { kind, ..Default::default() };
            let v: Vec<f32> = (0..5000).map(|i| value(&t, vec3(i as f32 * 0.013, (i % 71) as f32 * 0.05, 0.3))).collect();
            let (lo, hi) = v.iter().fold((1.0f32, 0.0f32), |a, x| (a.0.min(*x), a.1.max(*x)));
            assert!(lo < 0.3 && hi > 0.6 && lo >= 0.0 && hi <= 1.0, "{kind:?}: {lo}..{hi}");
        }
    }
}
