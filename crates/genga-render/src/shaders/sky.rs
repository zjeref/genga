//! Physical sky: sunlight scattered in the air.
//!
//! The usual atmosphere of air, dust and ozone around a round planet, computed at four wavelengths, with
//! light scattered once followed exactly and the rest as an even glow (Bruneton and Neyret 2008,
//! Hillaire 2020). Densities, colours and strength were fitted to pictures of Blender's skies.

use super::images::{Decoded, Pixels};
use genga_core::*;
use rayon::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Everything the sky picture depends on (the sun's compass direction and disc do not matter).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SkyKey {
    /// `SINGLE_SCATTERING`
    old: bool,
    /// sun elevation, altitude, air, dust, ozone
    bits: [u32; 5],
}
impl SkyKey {
    pub fn of(n: &Node) -> SkyKey {
        let get = |name: &str, lo: f32, hi: f32| {
            let x = n.prop_f32(name);
            // + 0.0 makes -0 and 0 the same picture
            if x.is_finite() { x.clamp(lo, hi) + 0.0 } else { lo }
        };
        // past the zenith the sun comes down on the other side: same picture, turned
        let e = angle_of(n);
        let e = if e.cos() < 0.0 { PI.copysign(e) - e } else { e };
        let v = [e, get("altitude", 0.0, 1e5), get("air_density", 0.0, 1e3), get("dust_density", 0.0, 1e3), get("ozone_density", 0.0, 1e3)];
        SkyKey { old: matches!(n.prop_str("sky_type"), "SINGLE_SCATTERING" | "NISHITA"), bits: v.map(f32::to_bits) }
    }
    fn get(&self, i: usize) -> f32 {
        f32::from_bits(self.bits[i])
    }
    fn air(&self) -> &'static Air {
        if self.old { &OLD } else { &NEW }
    }
    fn amounts(&self) -> [f32; 3] {
        [self.get(2), self.get(3), self.get(4)]
    }
    /// Kilometres above the ground.
    fn height(&self) -> f32 {
        self.get(1).max(1.0) * 1e-3
    }
}
/// Sun elevation in -pi..pi.
fn angle_of(n: &Node) -> f32 {
    let e = n.prop_f32("sun_elevation");
    if e.is_finite() { e - TAU * (e / TAU).round() } else { 0.0 }
}

/// One value per wavelength, about 645, 552, 501 and 431 nm.
type Wave = [f32; 4];
fn map(f: impl FnMut(usize) -> f32) -> Wave {
    std::array::from_fn(f)
}

/// The two atmospheres Blender offers. Lengths in kilometres.
struct Air {
    top: f32,
    /// scattering per km on the ground
    gas: Wave,
    /// what dust takes away per km on the ground, and the share of it that is scattered on
    dust: Wave,
    dust_scatters: Wave,
    ozone: Wave,
    /// amounts of the three at a height
    profile: fn(f32) -> [f32; 3],
    /// how dust scatters by angle: 1 / steradian
    dust_phase: fn(f32) -> f32,
    /// light scattered many times: strength, and how it fades when the sun sinks
    glow: Wave,
    /// share of light the ground returns into the air
    ground: f32,
    /// wavelengths to linear RGB
    rgb: [Wave; 3],
}
/// `MULTIPLE_SCATTERING`
static NEW: Air = Air {
    top: 100.0,
    gas: [0.00598, 0.01132, 0.01685, 0.03102],
    dust: [0.01775, 0.02103, 0.02364, 0.0287],
    dust_scatters: [0.874, 1.107, 0.938, 1.042],
    ozone: [0.03047, 0.05044, 0.01851, 0.00208],
    profile: |h| {
        let l = (h.max(1e-3) / 25.0926).ln() / 0.29969;
        [(-0.0782 * h.powf(1.16197)).exp(), (-h / 0.73306).exp(), (-0.5 * l * l).exp() / h.max(1e-3)]
    },
    // Henyey-Greenstein, g = 0.8
    dust_phase: |mu| 0.36 / (4.0 * PI * (1.64 - 1.6 * mu).powf(1.5)),
    glow: [0.00046, 0.0079, 0.00919, 0.01963],
    ground: 0.288,
    rgb: [[2.44425, 2.57285, -2.07341, 0.21291], [-0.01745, 2.11393, 0.96379, -0.16472], [-0.06731, -0.30062, 0.67964, 2.33077]],
};
/// `SINGLE_SCATTERING`, called Nishita in older versions
static OLD: Air = Air {
    top: 60.0,
    gas: [0.00678, 0.01241, 0.01709, 0.03187],
    dust: [0.02217; 4],
    dust_scatters: [0.9; 4],
    ozone: [0.0024, 0.00167, 0.00102, 0.0001],
    profile: |h| [(-h / 8.0).exp(), (-h / 1.2).exp(), (1.0 - (h - 25.0).abs() / 15.0).max(0.0)],
    // Cornette-Shanks, g = 0.758
    dust_phase: |mu| {
        const G: f32 = 0.758;
        3.0 / (8.0 * PI) * (1.0 - G * G) * (1.0 + mu * mu) / ((2.0 + G * G) * (1.0 + G * G - 2.0 * G * mu).powf(1.5))
    },
    glow: [0.0; 4],
    ground: 0.0,
    rgb: [[2.27027, 2.25385, -1.86858, 0.22556], [0.03161, 1.78344, 0.89568, -0.18217], [0.10872, -1.23863, 1.80395, 1.68118]],
};
/// Radius of the planet.
const EARTH: f32 = 6360.0;
/// Average radiance of a sun disc of Blender's standard size seen from space.
const SUN: f32 = 1e6;
/// Solid angle of that disc: 2 pi (1 - cos(0.009512 / 2)).
const SUN_OMEGA: f32 = 7.106_06e-5;

impl Air {
    /// Per km at height `h`: what gas and dust scatter, and what is lost in all.
    fn at(&self, h: f32, amounts: [f32; 3]) -> (Wave, Wave, Wave) {
        let p = (self.profile)(h.max(0.0));
        let [a, d, o] = [p[0] * amounts[0], p[1] * amounts[1], p[2] * amounts[2]];
        let gas = map(|i| self.gas[i] * a);
        (gas, map(|i| self.dust[i] * d * self.dust_scatters[i]), map(|i| gas[i] + self.dust[i] * d + self.ozone[i] * o))
    }
    /// Kilometres from height `h` to the top of the atmosphere; `mu` = sine of the elevation.
    fn way_out(&self, h: f32, mu: f32) -> f32 {
        let r = EARTH + h;
        (r * r * mu * mu + (self.top - h) * (2.0 * EARTH + self.top + h)).max(0.0).sqrt() - r * mu
    }
    /// Share of light that gets from space to height `h`, if the planet is not in the way.
    fn passes(&self, h: f32, mu: f32, amounts: [f32; 3]) -> Wave {
        const N: usize = 40;
        let long = self.way_out(h, mu);
        let mut lost = [0.0; 4];
        for i in 0..N {
            let (a, b) = (i as f32 / N as f32, (i + 1) as f32 / N as f32);
            let (a, b) = (a * a * long, b * b * long);
            let e = self.at(height_after(h, mu, (a + b) * 0.5), amounts).2;
            lost = map(|i| lost[i] + e[i] * (b - a));
        }
        lost.map(|x| (-x).exp())
    }
    fn to_rgb(&self, w: Wave) -> [f32; 3] {
        self.rgb.map(|row| (0..4).map(|i| row[i] * w[i]).sum::<f32>().max(0.0))
    }
}
/// Height after `s` kilometres from height `h` (exact enough near the ground, where r^2 is huge).
fn height_after(h: f32, mu: f32, s: f32) -> f32 {
    let r = EARTH + h;
    let grown = s * s + 2.0 * s * r * mu;
    h + grown / ((r * r + grown).max(0.0).sqrt() + r)
}
/// Sine of the angle at which the planet's edge is seen from height `h`; negative.
fn horizon(h: f32) -> f32 {
    -(h * (2.0 * EARTH + h)).max(0.0).sqrt() / (EARTH + h)
}

/// `Air::passes` for all heights and directions, 0 behind the planet.
struct Passes {
    top: f32,
    table: Vec<Wave>,
}
impl Passes {
    const H: usize = 48;
    const MU: usize = 128;
    fn new(air: &Air, amounts: [f32; 3]) -> Passes {
        let mut table = vec![[0.0; 4]; Self::H * Self::MU];
        table.par_chunks_mut(Self::MU).enumerate().for_each(|(i, row)| {
            let h = (i as f32 / (Self::H - 1) as f32).powi(2) * air.top;
            let low = horizon(h);
            for (j, t) in row.iter_mut().enumerate() {
                let x = j as f32 / (Self::MU - 1) as f32;
                *t = air.passes(h, low + x * x * (1.0 - low), amounts);
            }
        });
        Passes { top: air.top, table }
    }
    fn get(&self, h: f32, mu: f32) -> Wave {
        let low = horizon(h);
        if mu < low {
            return [0.0; 4];
        }
        let y = (h / self.top).clamp(0.0, 1.0).sqrt() * (Self::H - 1) as f32;
        let x = ((mu - low) / (1.0 - low)).clamp(0.0, 1.0).sqrt() * (Self::MU - 1) as f32;
        let (i, j) = ((y as usize).min(Self::H - 2), (x as usize).min(Self::MU - 2));
        let (fy, fx) = (y - i as f32, x - j as f32);
        let t = |i: usize, j: usize| &self.table[i * Self::MU + j];
        map(|k| (t(i, j)[k] * (1.0 - fx) + t(i, j + 1)[k] * fx) * (1.0 - fy) + (t(i + 1, j)[k] * (1.0 - fx) + t(i + 1, j + 1)[k] * fx) * fy)
    }
}

/// Direction towards the sun and angular size of its disc.
type Sun = ([f32; 3], f32);
/// The raw words behind a `SKY` instruction, see `svm::sky::physical`; and the sun if its disc shows.
pub fn words(k: &SkyKey, n: &Node) -> ([f32; 9], Option<Sun>) {
    let turn = n.prop_f32("sun_rotation") + if angle_of(n).cos() < 0.0 { PI } else { 0.0 };
    let turn = if turn.is_finite() { turn } else { 0.0 };
    let (se, ce) = k.get(0).sin_cos();
    let (y, x) = (turn.cos(), turn.sin());
    let mut w = [y, x, se, ce, 1.0, 0.0, 0.0, 0.0, 0.0];
    let size = n.prop_f32("sun_size").clamp(0.0, PI);
    if !n.props.get("sun_disc").and_then(|v| v.as_bool()).unwrap_or(true) || !(size > 1e-5) {
        return (w, None);
    }
    let half = size * 0.5;
    // 1 - cos, without losing the digits of small angles
    let cap = 2.0 * (half * 0.5).sin().powi(2);
    (w[4], w[5]) = (half.cos(), 1.0 / cap);
    let h = k.height();
    if se < horizon(h) {
        return (w, None);
    }
    let [air, dust, ozone] = k.amounts();
    // the older sky forgets the ozone here
    let passed = k.air().passes(h, se, [air, dust, if k.old { 0.0 } else { ozone }]);
    let strength = SUN * SUN_OMEGA / (TAU * cap) * n.prop_f32("sun_intensity").max(0.0);
    let c = k.air().to_rgb(passed).map(|c| c * strength);
    if !(c[0] + c[1] + c[2] > 0.0) {
        return (w, None);
    }
    w[6..].copy_from_slice(&c);
    (w, Some(([x * ce, y * ce, se], size)))
}

const WIDTH: usize = 128;
const HEIGHT: usize = 256;

/// Radiance by direction, laid out as `svm::sky::physical_uv` says.
pub fn picture(k: &SkyKey) -> Decoded {
    let (air, amounts, h) = (k.air(), k.amounts(), k.height());
    let (sun_up, sun_flat) = k.get(0).sin_cos();
    let passes = Passes::new(air, amounts);
    // sunlight that the ground sends back up, as seen from right above it
    let from_ground = passes.get(0.0, sun_up).map(|t| t * sun_up.max(0.0) * air.ground / PI);
    let straight_up = passes.get(0.0, 1.0);
    let look = |up: f32, from_sun: f32| -> [f32; 3] {
        // the older sky takes few, even steps: near the horizon that darkens it, which is part of its look
        let (steps, bend) = if k.old { (32, 1) } else { (48, 3) };
        let flat = (1.0 - up * up).max(0.0).sqrt();
        let to_sun = (flat * from_sun.cos() * sun_flat + up * sun_up).clamp(-1.0, 1.0);
        let (gas_phase, dust_phase) = (3.0 / (16.0 * PI) * (1.0 + to_sun * to_sun), (air.dust_phase)(to_sun));
        let r = EARTH + h;
        let long = if up < horizon(h) { -r * up - (r * r * up * up - h * (2.0 * EARTH + h)).max(0.0).sqrt() } else { air.way_out(h, up) };
        let (mut light, mut left) = ([0f32; 4], [1f32; 4]);
        for i in 0..steps {
            let at = |i: usize| (i as f32 / steps as f32).powi(bend) * long;
            let (a, b) = (at(i), at(i + 1));
            let s = (a + b) * 0.5;
            let here = height_after(h, up, s).max(0.0);
            let (gas, dust, lost) = air.at(here, amounts);
            let mu = ((r * sun_up + s * to_sun) / (EARTH + here)).clamp(-1.0, 1.0);
            let sun = passes.get(here, mu);
            let fade = 1.0 / (1.0 + 4.83 * (-17.92 * mu).exp());
            // half the sky is ground when standing on it, less from far up
            let ground = (1.0 + horizon(here)) * 0.5;
            let above = passes.get(here, 1.0);
            for i in 0..4 {
                let glow = air.glow[i] * fade + from_ground[i] * ground * straight_up[i] / above[i].max(1e-9);
                let x = lost[i] * (b - a);
                let stays = (-x).exp();
                let share = if k.old {
                    stays * (b - a)
                } else if x > 1e-4 { 
                    (1.0 - stays) / lost[i]
                } else {
                    b - a
                };
                light[i] += left[i] * share * (gas[i] * (gas_phase * sun[i] + glow) + dust[i] * (dust_phase * sun[i] + glow));
                left[i] *= stays;
            }
        }
        air.to_rgb(light).map(|c| c * SUN * SUN_OMEGA)
    };
    let mut p = vec![0f32; WIDTH * HEIGHT * 4];
    p.par_chunks_mut(WIDTH * 4).enumerate().for_each(|(row, line)| {
        // rows count from the top
        let v = 1.0 - (row as f32 + 0.5) * 2.0 / HEIGHT as f32;
        let up = (v * v.abs() * FRAC_PI_2).sin();
        // the older sky knows nothing below the horizon: its lowest colour fades to black
        let (up, dim) = if k.old && up < 0.0 { (0.0, (1.0 + up / 0.4).max(0.0).powi(3)) } else { (up, 1.0) };
        for (x, texel) in line.chunks_exact_mut(4).enumerate() {
            let u = (x as f32 + 0.5) / WIDTH as f32;
            let c = if dim > 0.0 { look(up, u * u * PI) } else { [0.0; 3] };
            texel[..3].copy_from_slice(&c.map(|c| c * dim));
            texel[3] = 1.0;
        }
    });
    Decoded { width: WIDTH, height: HEIGHT, pixels: Pixels::F32(p, 4), srgb: false, alpha: false }
}
