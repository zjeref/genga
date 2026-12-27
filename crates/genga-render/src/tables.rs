//! Lookup tables of the kernel: how much light rough surfaces lose, and the pixel filter. Computed once
//! per process with the kernel's own functions, so they always fit.

use genga_kernel::{bsdf::*, math::*, sampling::Sampler};
use rayon::prelude::*;
use std::sync::OnceLock;

pub(crate) fn tables() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    // built outside the lock: a thread that waits for parallel work may run something that comes here too
    if T.get().is_none() {
        _ = T.set(build());
    }
    T.get().unwrap()
}
fn build() -> Vec<f32> {
    let mut t = vec![0.0; TAB_SIZE];
    t[TAB_GGX..TAB_DIELECTRIC].par_iter_mut().enumerate().for_each(|(i, v)| {
        let (mu, r) = (axis(i % GGX_RES, GGX_RES), axis(i / GGX_RES, GGX_RES));
        *v = albedo(mu * mu, r, |_| (1.0, 0.0), 1.5);
    });
    for (start, glass, inside) in [(TAB_DIELECTRIC, false, false), (TAB_GLASS_IN, true, false), (TAB_GLASS_OUT, true, true)] {
        t[start..start + VOL_RES.pow(3)].par_iter_mut().enumerate().for_each(|(i, v)| {
            let (x, y, z) = (axis(i % VOL_RES, VOL_RES), axis(i / VOL_RES % VOL_RES, VOL_RES), axis(i / VOL_RES / VOL_RES, VOL_RES));
            let ior = table_to_ior(z.max(0.01));
            let eta = if inside { 1.0 / ior } else { ior };
            let mu = (x * x).max(1e-4);
            let e = albedo(mu, y, |c| { let f = fresnel(c, eta); (f, if glass { 1.0 - f } else { 0.0 }) }, eta);
            *v = if glass { e } else { e / fresnel(mu, eta) };
        });
    }
    filter(&mut t[TAB_FILTER..TAB_FILTER + FILTER_RES]);
    // mean over the hemisphere; the cosine is the square of the axis
    for r in 0..GGX_RES {
        let row = &t[TAB_GGX + r * GGX_RES..][..GGX_RES];
        let (mut sum, mut all) = (0.0, 0.0);
        for (i, e) in row.iter().enumerate() {
            let w = axis(i, GGX_RES).powi(3) * if i + 1 == GGX_RES { 0.5 } else { 1.0 };
            (sum, all) = (sum + e * w, all + w);
        }
        t[TAB_GGX_MEAN + r] = sum / all;
    }
    t
}
fn axis(i: usize, n: usize) -> f32 {
    i as f32 / (n - 1) as f32
}
/// Part of the light from direction `mu` that single scattering sends out again. `f`: share that is
/// reflected and refracted by a facet seen at a cosine.
fn albedo(mu: f32, roughness: f32, f: impl Fn(f32) -> (f32, f32), eta: f32) -> f32 {
    const N: u32 = 512;
    let mu = mu.max(1e-4);
    let a = (roughness * roughness).max(MIN_ALPHA);
    let o = v3((1.0 - mu * mu).max(0.0).sqrt(), 0.0, mu);
    let mut sum = 0.0;
    for i in 0..N {
        let h = ggx_sample(o, a, a, Sampler::new(0, 0, i, 9, 7).pair(0));
        let (r, t) = f(o.dot(h));
        let d = o.reflect(h);
        if d.z > 0.0 {
            sum += r * ggx_g2_over_g1(o, d, a, a);
        }
        if t > 0.0 {
            if let Some(d) = refract(o, h, eta).filter(|d| d.z < 0.0) {
                sum += t * ggx_g2_over_g1(o, d, a, a);
            }
        }
    }
    sum / N as f32
}
/// Inverse of the cumulative Blackman-Harris window.
fn filter(out: &mut [f32]) {
    let w = |x: f32| {
        let t = std::f32::consts::TAU * x;
        0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
    };
    const N: usize = 4096;
    let mut cdf = vec![0.0f64; N + 1];
    for i in 0..N {
        cdf[i + 1] = cdf[i] + w((i as f32 + 0.5) / N as f32) as f64;
    }
    let last = out.len() - 1;
    for (i, o) in out.iter_mut().enumerate() {
        let goal = cdf[N] * i as f64 / last as f64;
        let k = cdf.partition_point(|c| *c < goal).clamp(1, N);
        let f = ((goal - cdf[k - 1]) / (cdf[k] - cdf[k - 1])).clamp(0.0, 1.0);
        *o = ((k - 1) as f32 + f as f32) / N as f32 - 0.5;
    }
    // the very ends carry next to no weight; do not let one sample in 256 land out there
    out[0] = out[1] * 1.1;
    out[last] = out[last - 1] * 1.1;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plausible() {
        let t = tables();
        assert!(t.iter().all(|x| x.is_finite()));
        assert!(t[..TAB_FILTER].iter().all(|x| (0.0..=2.0).contains(x)));
        // smooth = nothing lost; as rough as can be, seen from above: 1 - ln 2, worked out by hand
        assert!((t[TAB_GGX + GGX_RES - 1] - 1.0).abs() < 1e-3);
        let rough = t[TAB_DIELECTRIC - 1];
        assert!((rough - (1.0 - 2f32.ln())).abs() < 2e-3, "{rough}");
        let mean = &t[TAB_GGX_MEAN..][..GGX_RES];
        assert!(mean[0] > 0.99 && mean.is_sorted_by(|a, b| a >= b) && (0.3..0.6).contains(&mean[GGX_RES - 1]), "{mean:?}");
        assert!((t[TAB_FILTER + FILTER_RES / 2] - 0.0).abs() < 0.01);
    }
}
