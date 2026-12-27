//! Swirling, divergence-free noise: air that moves without piling up anywhere.

use genga_core::*;
use wide::f32x8;

fn hash(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ seed.wrapping_mul(0x9e37_79b9);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}
/// One of 16 directions, from 4 bits.
fn direction(h: u32) -> Vec3 {
    const D: [[f32; 3]; 16] = [
        [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0], [1.0, 0.0, -1.0], [-1.0, 0.0, -1.0],
        [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, 1.0, -1.0], [0.0, -1.0, -1.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0], [0.0, -1.0, 1.0], [0.0, -1.0, -1.0],
    ];
    D[(h & 15) as usize].into()
}
fn corners(p: Vec3, seed: u32, mut f: impl FnMut(u32, Vec3, f32)) {
    let p = p.clamp(Vec3::splat(-1e6), Vec3::splat(1e6));
    let i = p.floor();
    let t = p - i;
    let fade = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let [x, y, z] = i.to_array().map(|v| v as i32);
    for c in 0..8 {
        let o = [c & 1, c >> 1 & 1, c >> 2 & 1];
        let w: [f32; 3] = std::array::from_fn(|k| if o[k] == 1 { fade[k] } else { 1.0 - fade[k] });
        let off = t - vec3(o[0] as f32, o[1] as f32, o[2] as f32);
        f(hash(x + o[0], y + o[1], z + o[2], seed), off, w[0] * w[1] * w[2]);
    }
}
/// Smooth noise, about -1..1, features one unit wide.
pub(crate) fn value(p: Vec3, seed: u32) -> f32 {
    let mut n = 0.0;
    corners(p, seed, |h, off, w| n += direction(h).dot(off) * w);
    n
}
/// Curl of three noise fields; root mean square length 1. The eight corners are worked out side by side.
pub(crate) fn curl(p: Vec3, seed: u32) -> Vec3 {
    let p = p.clamp(Vec3::splat(-1e6), Vec3::splat(1e6));
    let i = p.floor();
    let t = p - i;
    let fade = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let slope = 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let [x, y, z] = i.to_array().map(|v| v as i32);
    // one number per corner, the corners counted in binary: x, y, z
    let split = |k: usize, a: f32, b: f32| f32x8::from(std::array::from_fn::<f32, 8, _>(|c| if c >> k & 1 == 1 { b } else { a }));
    let w: [f32x8; 3] = std::array::from_fn(|k| split(k, 1.0 - fade[k], fade[k]));
    let d: [f32x8; 3] = std::array::from_fn(|k| split(k, -slope[k], slope[k]));
    let off: [f32x8; 3] = std::array::from_fn(|k| split(k, t[k], t[k] - 1.0));
    let (yz, xz, xy) = (w[1] * w[2], w[0] * w[2], w[0] * w[1]);
    let (w, dw) = (w[0] * yz, [d[0] * yz, d[1] * xz, d[2] * xy]);
    let h: [u32; 8] = std::array::from_fn(|c| hash(x.wrapping_add(c as i32 & 1), y.wrapping_add(c as i32 >> 1 & 1), z.wrapping_add(c as i32 >> 2), seed));
    // three gradients per corner, three bits for each of their coordinates
    let level = |k: u32| f32x8::from(h.map(|h| LEVEL[(h >> (3 * k + 4)) as usize & 7]));
    let g: [[f32; 3]; 3] = std::array::from_fn(|k| {
        let g: [f32x8; 3] = std::array::from_fn(|j| level((3 * k + j) as u32));
        let n = g[0] * off[0] + g[1] * off[1] + g[2] * off[2];
        std::array::from_fn(|j| (dw[j] * n + g[j] * w).reduce_add())
    });
    vec3(g[2][1] - g[1][2], g[0][2] - g[2][0], g[1][0] - g[0][1]) * 0.58
}
const LEVEL: [f32; 8] = [-1.2475, -0.891, -0.5345, -0.1782, 0.1782, 0.5345, 0.891, 1.2475];
/// Curl noise that also changes over time.
pub(crate) fn swirl(p: Vec3, time: f32, seed: u32) -> Vec3 {
    // two layers slide through each other, so nothing drifts as a whole
    let d = vec3(0.31, 0.47, -0.23) * time;
    (curl(p + d, seed) + curl(p * 1.31 - d, seed ^ 0x5bd1_e995)) * std::f32::consts::FRAC_1_SQRT_2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curl_has_unit_strength_and_no_divergence() {
        let mut r = Rng::new(1);
        let (mut sq, mut mean, mut div, n) = (0.0, Vec3::ZERO, 0.0f32, 4000);
        for _ in 0..n {
            let p = vec3(r.range(-20.0, 20.0), r.range(-20.0, 20.0), r.range(-20.0, 20.0));
            let c = curl(p, 7);
            sq += c.length_squared() / n as f32;
            mean += c / n as f32;
            let e = 1e-2;
            let d: f32 = (0..3).map(|k| { let mut o = Vec3::ZERO; o[k] = e; (curl(p + o, 7)[k] - curl(p - o, 7)[k]) / (2.0 * e) }).sum();
            div = div.max(d.abs());
        }
        assert!((sq.sqrt() - 1.0).abs() < 0.05, "rms {}", sq.sqrt());
        assert!(mean.length() < 0.06, "{mean}");
        assert!(div < 0.05, "divergence {div}");
    }
}
