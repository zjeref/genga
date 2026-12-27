//! A patch of rolling sea: many waves with random phases, summed with a Fourier transform.

use genga_core::*;
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex32};
use std::sync::{Arc, Mutex};

pub struct Sea {
    /// the patch has `resolution`^2 faces along each side
    pub resolution: u32,
    /// about how high the highest waves are, in metres
    pub wave_scale: f32,
    /// 0 = round waves, 1 = sharp crests; more folds over
    pub choppiness: f32,
    /// metres per second: strong wind makes long waves
    pub wind_velocity: f32,
    /// metres along each side
    pub spatial_size: f32,
    pub seed: u32,
}
/// Largest `resolution`: 2.5 million faces.
pub const MAX_RESOLUTION: u32 = 40;
const GRAVITY: f32 = 9.81;

/// How much energy the waves with this direction and length have (Phillips).
fn energy(k: Vec2, wind: f32) -> f32 {
    let q = k.length_squared();
    if q <= 0.0 {
        return 0.0;
    }
    let longest = wind * wind / GRAVITY;
    let e = (-1.0 / (q * longest * longest).max(1e-20) - q * 1e-4).exp() / (q * q);
    // half as much against the wind, which blows along X
    if k.x < 0.0 { e * 0.5 } else { e }
}
/// Two normally distributed numbers that belong to a wave, whatever the resolution is.
fn chance(x: i32, y: i32, seed: u32) -> Complex32 {
    let mut r = Rng::new((x as u16 as u64) << 48 | (y as u16 as u64) << 32 | seed as u64);
    let a = (-2.0 * (1.0 - r.f32()).max(1e-12).ln()).sqrt();
    let b = r.f32() * std::f32::consts::TAU;
    Complex32::new(a * b.cos(), a * b.sin())
}
/// The sum of all waves at every point of an n x n grid.
fn sum_waves(data: &mut Vec<Complex32>, n: usize) {
    let fft = FftPlanner::new().plan_fft_inverse(n);
    for _ in 0..2 {
        data.par_chunks_mut(n).for_each(|row| fft.process(row));
        let old = &*data;
        *data = (0..n * n).into_par_iter().with_min_len(4096).map(|i| old[i % n * n + i / n]).collect();
    }
}
/// The flat patch; its face arrays are shared by all frames.
fn patch(n: u32) -> Arc<Mesh> {
    static KNOWN: Mutex<Vec<(u32, Arc<Mesh>)>> = Mutex::new(vec![]);
    if let Some(m) = KNOWN.lock().unwrap().iter().find(|k| k.0 == n) {
        return m.1.clone();
    }
    let mut m = Primitive::Grid { x_subdivisions: n, y_subdivisions: n, size: 1.0 }.build();
    m.primitive = None;
    // a sea looks wrong with flat faces
    m.set_smooth(true);
    let m = Arc::new(m);
    let mut known = KNOWN.lock().unwrap();
    known.truncate(3);
    known.insert(0, (n, m.clone()));
    m
}

/// The sea at `time` (seconds) in place of the mesh, whose materials it takes. Copies of the patch
/// side by side fit together without a seam.
pub fn ocean(m: &Mesh, s: &Sea, time: f32) -> Mesh {
    let n = (s.resolution.clamp(1, MAX_RESOLUTION) as usize).pow(2);
    let fine = |x: f32, or: f32| if x.is_finite() { x } else { or };
    let size = fine(s.spatial_size, 50.0).abs().max(1e-3);
    let wind = fine(s.wind_velocity, 30.0).abs().max(1e-2);
    let (height, chop, time) = (fine(s.wave_scale, 1.0), fine(s.choppiness, 1.0), fine(time, 0.0) as f64);
    let step = std::f32::consts::TAU / size;
    // from the strength of the waves, not from what they add up to now: nothing jumps over time
    let total: f32 = (-32..=32).flat_map(|y| (-32..=32).map(move |x| energy(vec2(x as f32, y as f32) * step, wind))).sum();
    // the highest of many waves is about 2.7 times the usual deviation
    let strength = if total > 0.0 { height / 2.7 / total.sqrt() * 0.5 } else { 0.0 };

    let half = n as i32 / 2;
    let wave = |i: usize| if i as i32 > half || (n % 2 == 0 && i as i32 == half) { i as i32 - n as i32 } else { i as i32 };
    let start = |x: i32, y: i32| chance(x, y, s.seed) * energy(vec2(x as f32, y as f32) * step, wind).sqrt();
    // height and X shift in one, Y shift alone
    let mut both = vec![Complex32::default(); n * n];
    let mut other = both.clone();
    both.par_iter_mut().zip(&mut other).with_min_len(512).enumerate().for_each(|(i, (a, b))| {
        let (x, y) = (wave(i % n), wave(i / n));
        // the shortest wave of an even grid has no direction
        if (x, y) == (0, 0) || (n % 2 == 0 && (x == -half || y == -half)) {
            return;
        }
        let k = vec2(x as f32, y as f32) * step;
        let turn = ((GRAVITY as f64 * k.length() as f64).sqrt() * time) % std::f64::consts::TAU;
        let turn = Complex32::new(turn.cos() as f32, -turn.sin() as f32);
        let h = (start(x, y) * turn + (start(-x, -y) * turn).conj()) * strength;
        let d = k.normalize() * chop;
        // a wave cos(p) shifts its points by -sin(p): towards the crest
        let (dx, dy) = (Complex32::i() * h * d.x, Complex32::i() * h * d.y);
        *a = h + Complex32::i() * dx;
        *b = dy;
    });
    rayon::join(|| sum_waves(&mut both, n), || sum_waves(&mut other, n));

    let mut out = patch(n as u32).as_ref().clone();
    out.materials = m.materials.clone();
    let side = n + 1;
    out.positions = (0..side * side)
        .into_par_iter()
        .with_min_len(4096)
        .map(|i| {
            let (x, y) = (i % side, i / side);
            let at = y % n * n + x % n;
            vec3((x as f32 / n as f32 - 0.5) * size + both[at].im, (y as f32 / n as f32 - 0.5) * size + other[at].re, both[at].re)
        })
        .collect::<Vec<_>>()
        .into();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sea() -> Sea {
        Sea { resolution: 8, wave_scale: 1.0, choppiness: 1.0, wind_velocity: 30.0, spatial_size: 50.0, seed: 0 }
    }
    fn spread(m: &Mesh) -> f32 {
        (m.positions.iter().map(|p| p.z * p.z).sum::<f32>() / m.vert_count() as f32).sqrt()
    }
    #[test]
    fn a_patch_like_blender() {
        let mut m = Mesh::default();
        m.materials = vec![Some("Water".into())];
        let a = ocean(&m, &sea(), 1.0);
        a.validate().unwrap();
        assert_eq!((a.vert_count(), a.edge_count(), a.face_count(), a.materials.len()), (4225, 8320, 4096, 1));
        assert_eq!(a, ocean(&m, &sea(), 1.0));
        // both sides fit together
        for i in 0..65 {
            assert!((a.positions[i * 65 + 64] - a.positions[i * 65] - vec3(50.0, 0.0, 0.0)).length() < 1e-4);
            assert!((a.positions[64 * 65 + i] - a.positions[i] - vec3(0.0, 50.0, 0.0)).length() < 1e-4);
        }
        // Blender: 0.27 to 0.59 for four times and four seeds
        let list: Vec<f32> = (0..4).flat_map(|seed| [0.0, 1.0, 5.0, 20.0].map(|t| spread(&ocean(&m, &Sea { seed, ..sea() }, t)))).collect();
        assert!(list.iter().all(|s| (0.15..0.75).contains(s)) && (0.3..0.45).contains(&(list.iter().sum::<f32>() / 16.0)), "{list:?}");
        for (size, wind) in [(10.0, 30.0), (200.0, 30.0), (50.0, 5.0)] {
            let s = spread(&ocean(&m, &Sea { spatial_size: size, wind_velocity: wind, ..sea() }, 1.0));
            assert!((0.15..0.75).contains(&s), "{size} {wind}: {s}");
        }
    }
    #[test]
    fn same_waves_at_any_resolution() {
        let m = Mesh::default();
        let (a, b) = (ocean(&m, &Sea { resolution: 6, ..sea() }, 3.0), ocean(&m, &Sea { resolution: 12, ..sea() }, 3.0));
        for y in 0..37 {
            for x in 0..37 {
                assert!(a.positions[y * 37 + x].distance(b.positions[y * 4 * 145 + x * 4]) < 0.12);
            }
        }
        // it moves smoothly
        let c = ocean(&m, &Sea { resolution: 6, ..sea() }, 3.01);
        let far = a.positions.iter().zip(&c.positions).map(|(p, q)| p.distance(*q)).fold(0.0, f32::max);
        assert!(far > 1e-4 && far < 0.05, "{far}");
    }
    #[test]
    fn crests_are_sharp_and_odd_input_is_fine() {
        let m = Mesh::default();
        let a = ocean(&m, &sea(), 2.0);
        // points crowd at the crests and spread in the troughs
        let (mut high, mut low) = ((0.0, 0), (0.0, 0));
        for y in 0..64 {
            for x in 0..64 {
                let (p, q, r) = (a.positions[y * 65 + x], a.positions[y * 65 + x + 1], a.positions[(y + 1) * 65 + x]);
                let area = (q - p).truncate().perp_dot((r - p).truncate());
                if p.z > 0.4 { high = (high.0 + area, high.1 + 1) } else if p.z < -0.4 { low = (low.0 + area, low.1 + 1) }
            }
        }
        assert!(high.0 / (high.1 as f32) < 0.95 * low.0 / low.1 as f32);
        let flat = ocean(&m, &Sea { choppiness: 0.0, ..sea() }, 2.0);
        assert!((flat.positions[1].x + 25.0 - 50.0 / 64.0).abs() < 1e-4);
        for s in [Sea { resolution: 0, ..sea() }, Sea { resolution: 1, wind_velocity: 0.0, ..sea() }, Sea { spatial_size: 0.0, ..sea() }, Sea { wave_scale: f32::NAN, resolution: 3, ..sea() }] {
            let o = ocean(&m, &s, 1e6);
            o.validate().unwrap();
            assert!(o.positions.iter().all(|p| p.is_finite()));
        }
    }
}
