//! Random numbers and the warps from the unit square to what a renderer needs.
//!
//! Every pixel walks through its own stretch of one Owen-scrambled Sobol sequence. Pixels are
//! numbered along a Morton curve, so neighbours take complementary points and what error is left
//! looks like fine, even grain (Ahmed & Wonka 2020; hashing after Burley 2020 and Vegdahl 2021).

use crate::math::*;

/// Good mixing for seeds.
#[inline(always)]
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x21f0_aaad);
    x ^= x >> 15;
    x = x.wrapping_mul(0xd35a_2d97);
    x ^ (x >> 15)
}
#[inline(always)]
pub fn hash2(a: u32, b: u32) -> u32 {
    hash(a.wrapping_mul(0x9e37_79b9) ^ hash(b))
}
/// 0 <= x < 1
#[inline(always)]
pub fn unit(x: u32) -> f32 {
    (x >> 8) as f32 * (1.0 / 16_777_216.0)
}
/// Owen scrambling of a bit-reversed number.
#[inline(always)]
fn scramble(mut x: u32, seed: u32) -> u32 {
    x ^= x.wrapping_mul(0x3d20_adea);
    x = x.wrapping_add(seed);
    x = x.wrapping_mul((seed >> 16) | 1);
    x ^= x.wrapping_mul(0x0552_6c56);
    x ^ x.wrapping_mul(0x53a2_2864)
}
/// Second Sobol dimension, bit-reversed: the index as a polynomial over GF(2) with x replaced by x+1.
#[inline(always)]
fn pascal(mut x: u32) -> u32 {
    x ^= (x >> 16) & 0x0000_ffff;
    x ^= (x >> 8) & 0x00ff_00ff;
    x ^= (x >> 4) & 0x0f0f_0f0f;
    x ^= (x >> 2) & 0x3333_3333;
    x ^ ((x >> 1) & 0x5555_5555)
}
#[inline(always)]
fn spread_bits(mut x: u32) -> u32 {
    x = (x | (x << 8)) & 0x00ff_00ff;
    x = (x | (x << 4)) & 0x0f0f_0f0f;
    x = (x | (x << 2)) & 0x3333_3333;
    (x | (x << 1)) & 0x5555_5555
}

/// The numbers of one sample of one pixel.
#[derive(Clone, Copy)]
pub struct Sampler {
    index: u32,
    seed: u32,
}
impl Sampler {
    /// `log2_samples`: how many samples a pixel will get in the end, rounded up (at most 16).
    #[inline(always)]
    pub fn new(x: u32, y: u32, sample: u32, log2_samples: u32, seed: u32) -> Sampler {
        let tile = hash2(x >> 8, y >> 8);
        // past the planned count: go on with a fresh scramble instead of overlapping the neighbours
        let round = sample >> log2_samples;
        let s = sample & ((1 << log2_samples) - 1);
        Sampler { index: ((spread_bits(x & 255) | (spread_bits(y & 255) << 1)) << log2_samples) | s, seed: hash2(seed ^ tile, round) }
    }
    /// Two well-spread numbers; every `dim` is an independent pattern.
    #[inline(always)]
    pub fn pair(&self, dim: u32) -> V2 {
        let s = hash2(self.seed, dim);
        let i = scramble(self.index.reverse_bits(), s).reverse_bits();
        let x = scramble(i, hash(s ^ 0x5162_3f1d)).reverse_bits();
        let y = scramble(pascal(i), hash(s ^ 0x2b3c_98e5)).reverse_bits();
        v2(unit(x), unit(y))
    }
    /// A plain random stream for places that need an unknown count of numbers.
    #[inline(always)]
    pub fn stream(&self, dim: u32) -> Rng {
        Rng(hash2(self.seed ^ self.index, dim ^ 0x8000_0000))
    }
}

/// Fast random stream (PCG with a permuted output).
#[derive(Clone, Copy)]
pub struct Rng(pub u32);
impl Rng {
    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        let s = self.0;
        self.0 = s.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
        unit((w >> 22) ^ w)
    }
}

/// Uniform on the unit disk (concentric: keeps neighbours together).
#[inline(always)]
pub fn disk(u: V2) -> V2 {
    let (a, b) = (u.x * 2.0 - 1.0, u.y * 2.0 - 1.0);
    if a == 0.0 && b == 0.0 {
        return v2(0.0, 0.0);
    }
    let (r, phi) = if abs(a) > abs(b) { (a, PI * 0.25 * (b / a)) } else { (b, PI * 0.5 - PI * 0.25 * (a / b)) };
    v2(r * cos(phi), r * sin(phi))
}
/// Cosine-weighted direction around +Z; pdf = z / pi.
#[inline(always)]
pub fn cosine_hemisphere(u: V2) -> V3 {
    let d = disk(u);
    v3(d.x, d.y, safe_sqrt(1.0 - d.x * d.x - d.y * d.y))
}
#[inline(always)]
pub fn sphere(u: V2) -> V3 {
    let z = 1.0 - 2.0 * u.x;
    let r = safe_sqrt(1.0 - z * z);
    let phi = TAU * u.y;
    v3(r * cos(phi), r * sin(phi), z)
}
/// Uniform in the cone around +Z with 1 - cos(half angle) = `one_minus_cos`.
#[inline(always)]
pub fn cone(u: V2, one_minus_cos: f32) -> V3 {
    // the concentric map keeps the samples well spread; k = 1 - cos(theta)
    let d = disk(u);
    let r2 = d.x * d.x + d.y * d.y;
    let k = r2 * one_minus_cos;
    let s = safe_sqrt(one_minus_cos * (2.0 - k));
    v3(d.x * s, d.y * s, 1.0 - k)
}
/// Uniform barycentrics (weights of corners 1 and 2).
#[inline(always)]
pub fn triangle(u: V2) -> V2 {
    let mut b0 = u.x * 0.5;
    let mut b1 = u.y * 0.5;
    let d = b1 - b0;
    if d > 0.0 { b1 += d } else { b0 -= d }
    v2(b0, b1)
}
/// Henyey-Greenstein: direction relative to +Z = straight on; pdf from [`hg`].
#[inline(always)]
pub fn henyey_greenstein(u: V2, g: f32) -> V3 {
    let c = if abs(g) < 1e-3 {
        1.0 - 2.0 * u.x
    } else {
        let s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u.x);
        clamp((1.0 + g * g - s * s) / (2.0 * g), -1.0, 1.0)
    };
    let (r, phi) = (safe_sqrt(1.0 - c * c), TAU * u.y);
    v3(r * cos(phi), r * sin(phi), c)
}
/// `c`: cosine between the old and the new direction of travel.
#[inline(always)]
pub fn hg(c: f32, g: f32) -> f32 {
    let d = max(1.0 + g * g - 2.0 * g * c, 1e-6);
    (1.0 - g * g) * INV_PI * 0.25 / (d * sqrt(d))
}

/// Pick an interval of a cumulative table with `n + 1` entries (first 0, last 1).
/// Returns the index and `u` stretched back to 0..1 inside it.
#[inline(always)]
pub unsafe fn pick(cdf: *const f32, n: u32, u: f32) -> (u32, f32) {
    unsafe {
        let (mut lo, mut hi) = (0u32, n);
        while hi - lo > 1 {
            let mid = (lo + hi) >> 1;
            if *cdf.add(mid as usize) <= u { lo = mid } else { hi = mid }
        }
        let (a, b) = (*cdf.add(lo as usize), *cdf.add(lo as usize + 1));
        (lo, if b > a { min((u - a) / (b - a), 0.999_999_94) } else { 0.5 })
    }
}

/// Weight of technique `a` against `b` (power heuristic).
#[inline(always)]
pub fn mis(a: f32, b: f32) -> f32 {
    // via the ratio: squares of large densities overflow
    if a <= 0.0 { return 0.0; }
    let r = b / a;
    1.0 / (1.0 + r * r)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every elementary interval of a (0,2)-net holds exactly one point.
    #[test]
    fn points_are_a_net_per_pixel_and_across_pixels() {
        for (px, py, spp, count) in [(3, 200, 4, 16), (77, 77, 6, 64)] {
            let pts: Vec<V2> = (0..count).map(|s| Sampler::new(px, py, s, spp, 5).pair(3)).collect();
            net(&pts);
        }
        // one sample in each pixel of an aligned 8x8 block: also a net, so errors cancel locally
        let pts: Vec<V2> = (0..64).map(|i| Sampler::new(16 + i % 8, 40 + i / 8, 0, 0, 9).pair(7)).collect();
        net(&pts);
    }
    fn net(pts: &[V2]) {
        let k = pts.len().ilog2();
        for a in 0..=k {
            let (nx, ny) = (1u32 << a, 1u32 << (k - a));
            let mut seen = vec![0; pts.len()];
            for p in pts {
                seen[((p.y * ny as f32) as u32 * nx + (p.x * nx as f32) as u32) as usize] += 1;
            }
            assert!(seen.iter().all(|c| *c == 1), "{nx}x{ny}: {seen:?}");
        }
    }
    #[test]
    fn dimensions_are_independent() {
        let n = 4096;
        let mut c = [0.0f64; 3];
        for s in 0..n {
            let m = Sampler::new(9, 9, s, 12, 1);
            let (a, b) = (m.pair(0), m.pair(1));
            c[0] += (a.x as f64 - 0.5) * (b.x as f64 - 0.5);
            c[1] += (a.y as f64 - 0.5) * (b.y as f64 - 0.5);
            c[2] += (a.x as f64 - 0.5) * (a.y as f64 - 0.5);
        }
        assert!(c.iter().all(|x| (x / n as f64).abs() < 0.004), "{c:?}");
    }
    #[test]
    fn warps_integrate_to_the_right_moments() {
        let n = 4096;
        let (mut c, mut z, mut tri, mut g) = (0.0, 0.0, v2(0.0, 0.0), 0.0);
        for i in 0..n {
            let u = Sampler::new(0, 0, i, 12, 3).pair(0);
            c += cosine_hemisphere(u).z / n as f32;
            z += cone(u, 0.3).z / n as f32;
            tri += triangle(u) / n as f32;
            g += henyey_greenstein(u, 0.6).z / n as f32;
        }
        assert!((c - 2.0 / 3.0).abs() < 1e-3 && (z - 0.85).abs() < 1e-3 && (g - 0.6).abs() < 2e-3, "{c} {z} {g}");
        assert!((tri.x - 1.0 / 3.0).abs() < 1e-3 && (tri.y - 1.0 / 3.0).abs() < 1e-3);
    }
}
