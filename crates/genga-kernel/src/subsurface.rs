//! Light under the skin: a random walk inside the object it entered. The path loop traces the
//! rays; this file knows the medium.

use crate::{math::*, sampling::Rng};

#[derive(Clone, Copy)]
pub struct Walk {
    /// extinction per metre
    sigma_t: V3,
    /// single-scattering albedo
    albedo: V3,
    pub g: f32,
    /// object the walk may not leave
    pub instance: u32,
    pub steps: u32,
}
impl Walk {
    pub const NONE: Walk = Walk { sigma_t: V3::ONE, albedo: V3::ZERO, g: 0.0, instance: !0, steps: 0 };

    /// `color`: what a flat slab reflects under white light; `radius`: mean free path, metres.
    #[inline(always)]
    pub fn new(color: V3, radius: V3, g: f32, instance: u32) -> Walk {
        let g = clamp(g, 0.0, 0.95);
        // albedo inversion of Kulla & Conty 2017
        let a = color.map(|a| {
            let a = clamp(a, 0.0, 0.999);
            let s = 4.09712 + 4.20863 * a - sqrt(9.59217 + 41.6808 * a + 17.7126 * a * a);
            saturate((1.0 - s * s) / (1.0 - g * s * s))
        });
        Walk { sigma_t: radius.map(|r| 1.0 / clamp(r, 1e-7, 1e7)), albedo: a, g, instance, steps: 0 }
    }
    /// How likely each colour channel is to choose the next distance.
    #[inline(always)]
    fn channels(&self, tp: V3) -> V3 {
        let w = tp * self.albedo + V3::splat(1e-6);
        w / (w.x + w.y + w.z)
    }
    #[inline(always)]
    pub fn distance(&self, tp: V3, rng: &mut Rng) -> f32 {
        let w = self.channels(tp);
        let c = rng.next();
        let s = if c < w.x { self.sigma_t.x } else if c < w.x + w.y { self.sigma_t.y } else { self.sigma_t.z };
        -ln(max(1.0 - rng.next(), 1e-7)) / s
    }
    /// Factor for having travelled `t`; `scattered`: and then having hit something in the medium.
    #[inline(always)]
    pub fn weight(&self, tp: V3, t: f32, scattered: bool) -> V3 {
        let w = self.channels(tp);
        let tr = self.sigma_t.map(|s| exp(-s * t));
        if scattered {
            let p = tr * self.sigma_t;
            p * self.albedo / max(w.dot(p), 1e-20)
        } else {
            tr / max(w.dot(tr), 1e-20)
        }
    }
}
