//! The procedural textures that are not noise: Wave, Magic, Checker, Brick, Gradient.

use super::noise::{self, Fractal};
use crate::math::*;

pub const SIN: u32 = 0;
pub const SAW: u32 = 1;
pub const TRI: u32 = 2;

/// `direction`: 0 1 2 = X Y Z, 3 = diagonal bands or spherical rings.
#[inline(always)]
pub fn wave(p: V3, rings: bool, direction: u32, profile: u32, distortion: f32, detail: f32, detail_scale: f32, detail_roughness: f32, phase: f32) -> f32 {
    let mut n = if rings {
        let r = match direction {
            0 => v3(0.0, p.y, p.z),
            1 => v3(p.x, 0.0, p.z),
            2 => v3(p.x, p.y, 0.0),
            _ => p,
        };
        r.length() * 20.0
    } else {
        match direction {
            0 => p.x * 20.0,
            1 => p.y * 20.0,
            2 => p.z * 20.0,
            _ => (p.x + p.y + p.z) * 10.0,
        }
    } + phase;
    if distortion != 0.0 {
        let f = Fractal { kind: noise::FBM, dims: 3, normalize: true, detail, roughness: detail_roughness, lacunarity: 2.0, offset: 0.0, gain: 0.0, seen: !0 };
        n += distortion * (noise::noise_texture((p * detail_scale).extend(0.0), &f, 0.0, false).x * 2.0 - 1.0);
    }
    match profile {
        SIN => 0.5 + 0.5 * sin(n - PI * 0.5),
        SAW => fract(n / TAU),
        _ => {
            let n = n / TAU;
            abs(n - floor(n + 0.5)) * 2.0
        }
    }
}

/// One step of [`magic`]: which channel is replaced, by the sine or cosine of a sum of all three, and
/// the four signs: of the sum's parts, then of the result.
const fn step(channel: u32, sine: bool, y: bool, z: bool, minus: bool) -> u32 {
    channel | (sine as u32) << 2 | (y as u32) << 3 | (z as u32) << 4 | (minus as u32) << 5
}
const MAGIC: [u32; 10] = [
    step(1, false, true, false, false),
    step(0, false, true, true, true),
    step(2, true, false, false, true),
    step(0, false, true, false, false),
    step(1, true, true, true, false),
    step(1, false, true, true, false),
    step(0, false, false, false, true),
    step(2, true, false, true, false),
    step(0, false, false, true, false),
    step(1, true, true, false, true),
];
/// Sines of sines: every step of `depth` (up to 10) bends one colour channel by the other two. The
/// steps were found by comparing with pictures of Blender's Magic Texture.
#[inline(always)]
pub fn magic(p: V3, depth: u32, distortion: f32) -> V3 {
    let p = p * 5.0;
    let mut c = [-sin(p.x + p.y + p.z), -cos(p.x - p.y + p.z), cos(p.x + p.y - p.z)];
    if depth > 0 {
        c = [c[0] * distortion, c[1] * distortion, c[2] * distortion];
    }
    let mut i = 0;
    while i < MAGIC.len() && (i as u32) < depth {
        let s = MAGIC[i];
        let sign = |x: f32, bit: u32| if s >> bit & 1 != 0 { -x } else { x };
        let q = c[0] + sign(c[1], 3) + sign(c[2], 4);
        c[(s & 3) as usize % 3] = sign(if s & 4 != 0 { sin(q) } else { cos(q) }, 5) * distortion;
        i += 1;
    }
    let k = if distortion != 0.0 { 0.5 / distortion } else { 1.0 };
    v3(0.5 + c[0] * k, 0.5 + c[1] * k, 0.5 + c[2] * k)
}

/// 1 on the cells of the first colour; the cell between 0 and 1 has the second.
#[inline(always)]
pub fn checker(p: V3) -> f32 {
    // a face that lies exactly between two cells must not flicker: whole numbers belong to the cell below
    let q = p.map(|x| floor((x + 1e-6) * 0.999999));
    let odd = |x: f32| (x as i32 & 1) as u32;
    (odd(q.x) ^ odd(q.y) ^ odd(q.z)) as f32
}

pub struct Brick {
    pub offset: f32,
    pub squash: f32,
    pub offset_every: u32,
    pub squash_every: u32,
    pub mortar: f32,
    pub smooth: f32,
    pub bias: f32,
    pub width: f32,
    pub height: f32,
}
/// (mortar amount, tint: 0 = first colour, 1 = second)
#[inline(always)]
pub fn brick(p: V3, b: &Brick) -> (f32, f32) {
    let row = floor(p.y / b.height);
    let r = row as i32;
    let mut width = b.width;
    let mut offset = 0.0;
    if b.offset_every > 0 && b.squash_every > 0 {
        width *= if r % b.squash_every as i32 != 0 { 1.0 } else { b.squash };
        offset = if r % b.offset_every as i32 != 0 { 0.0 } else { width * b.offset };
    }
    let number = floor((p.x + offset) / width);
    let (x, y) = (p.x + offset - width * number, p.y - b.height * row);
    let tint = saturate(integer_noise(((r as u32) << 16).wrapping_add(number as i32 as u32 & 0xffff)) + b.bias);
    let d = min(min(x, y), min(width - x, b.height - y));
    let mortar = if d >= b.mortar {
        0.0
    } else if b.smooth == 0.0 {
        1.0
    } else {
        let t = 1.0 - d / b.mortar;
        if t < b.smooth { smoothstep(0.0, 1.0, t / b.smooth) } else { 1.0 }
    };
    (mortar, tint)
}

/// The integer noise of the libnoise tutorial (after Hugo Elias), 0..1.
#[inline(always)]
fn integer_noise(n: u32) -> f32 {
    let n = n.wrapping_add(1013) & 0x7fff_ffff;
    let n = (n >> 13) ^ n;
    let m = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(60493).wrapping_add(19990303)).wrapping_add(1376312589);
    (m & 0x7fff_ffff) as f32 * (1.0 / 2147483648.0)
}

#[inline(always)]
pub fn gradient(p: V3, kind: u32) -> f32 {
    let r = || max(1.0 - p.length(), 0.0);
    saturate(match kind {
        0 => p.x,
        1 => sqr(max(p.x, 0.0)),
        2 => {
            let t = saturate(p.x);
            t * t * (3.0 - 2.0 * t)
        }
        3 => (p.x + p.y) * 0.5,
        4 => r(),
        5 => sqr(r()),
        _ => atan2(p.y, p.x) / TAU + 0.5,
    })
}
