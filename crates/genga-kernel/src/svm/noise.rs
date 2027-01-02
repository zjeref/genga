//! Hashes, gradient noise and the fractals made from it. The hash is Bob Jenkins' lookup3 (public
//! domain), seeded the way Open Shading Language does it (BSD), so that the pattern lands in the same
//! place as in other renderers; the noise is Ken Perlin's improved noise; the fractals follow
//! F. Kenton Musgrave's chapter in "Texturing and Modeling".

use crate::math::*;

#[inline(always)]
fn rot(x: u32, k: u32) -> u32 {
    x.rotate_left(k)
}
#[inline(always)]
fn last(mut a: u32, mut b: u32, mut c: u32) -> u32 {
    c = (c ^ b).wrapping_sub(rot(b, 14));
    a = (a ^ c).wrapping_sub(rot(c, 11));
    b = (b ^ a).wrapping_sub(rot(a, 25));
    c = (c ^ b).wrapping_sub(rot(b, 16));
    a = (a ^ c).wrapping_sub(rot(c, 4));
    b = (b ^ a).wrapping_sub(rot(a, 14));
    (c ^ b).wrapping_sub(rot(b, 24))
}
const fn seed(words: u32) -> u32 {
    0xdeadbeefu32.wrapping_add(words << 2).wrapping_add(13)
}
#[inline(always)]
pub fn hash1(x: u32) -> u32 {
    let s = seed(1);
    last(s.wrapping_add(x), s, s)
}
#[inline(always)]
pub fn hash2(x: u32, y: u32) -> u32 {
    let s = seed(2);
    last(s.wrapping_add(x), s.wrapping_add(y), s)
}
#[inline(always)]
pub fn hash3(x: u32, y: u32, z: u32) -> u32 {
    let s = seed(3);
    last(s.wrapping_add(x), s.wrapping_add(y), s.wrapping_add(z))
}
#[inline(always)]
pub fn hash4(x: u32, y: u32, z: u32, w: u32) -> u32 {
    let s = seed(4);
    let (mut a, mut b, mut c) = (s.wrapping_add(x), s.wrapping_add(y), s.wrapping_add(z));
    a = a.wrapping_sub(c) ^ rot(c, 4);
    c = c.wrapping_add(b);
    b = b.wrapping_sub(a) ^ rot(a, 6);
    a = a.wrapping_add(c);
    c = c.wrapping_sub(b) ^ rot(b, 8);
    b = b.wrapping_add(a);
    a = a.wrapping_sub(c) ^ rot(c, 16);
    c = c.wrapping_add(b);
    b = b.wrapping_sub(a) ^ rot(a, 19);
    a = a.wrapping_add(c);
    c = c.wrapping_sub(b) ^ rot(b, 4);
    b = b.wrapping_add(a);
    last(a.wrapping_add(w), b, c)
}
#[inline(always)]
pub fn unit(h: u32) -> f32 {
    h as f32 * (1.0 / 4294967295.0)
}
/// Hash of the bits of 1 to 4 floats, to 0..1.
#[inline(always)]
pub fn hash_float(p: V4, n: u32) -> f32 {
    let (x, y, z, w) = (p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), p.w.to_bits());
    unit(match n {
        1 => hash1(x),
        2 => hash2(x, y),
        3 => hash3(x, y, z),
        _ => hash4(x, y, z, w),
    })
}

#[inline(always)]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}
#[inline(always)]
fn neg_if(x: f32, bit: u32) -> f32 {
    f32::from_bits(x.to_bits() ^ (bit << 31))
}
/// `c ? a : b` without a jump: which way it goes is random here, and wrong guesses cost more than the
/// whole noise.
#[inline(always)]
fn pick(c: bool, a: f32, b: f32) -> f32 {
    let m = (c as u32).wrapping_neg();
    f32::from_bits(a.to_bits() & m | b.to_bits() & !m)
}
/// Whole part (rounded down) and the rest of a number below 2^30.
#[inline(always)]
fn split(x: f32) -> (u32, f32) {
    let i = x as i32;
    let i = i - (x < i as f32) as i32;
    (i as u32, x - i as f32)
}
#[inline(always)]
fn grad1(h: u32, x: f32) -> f32 {
    neg_if((1 + (h & 7)) as f32 * x, (h >> 3) & 1)
}
#[inline(always)]
fn grad2(h: u32, x: f32, y: f32) -> f32 {
    let (u, v) = (pick(h & 7 < 4, x, y), pick(h & 7 < 4, y, x));
    neg_if(u, h & 1) + 2.0 * neg_if(v, (h >> 1) & 1)
}
#[inline(always)]
fn grad3(h: u32, x: f32, y: f32, z: f32) -> f32 {
    let h = h & 15;
    let u = pick(h < 8, x, y);
    let v = pick(h < 4, y, pick(h | 2 == 14, x, z));
    neg_if(u, h & 1) + neg_if(v, (h >> 1) & 1)
}
#[inline(always)]
fn grad4(h: u32, x: f32, y: f32, z: f32, w: f32) -> f32 {
    let h = h & 31;
    let (u, v, s) = (pick(h < 24, x, y), pick(h < 16, y, z), pick(h < 8, z, w));
    neg_if(u, h & 1) + neg_if(v, (h >> 1) & 1) + neg_if(s, (h >> 2) & 1)
}
#[inline(always)]
fn perlin3_at(ix: u32, iy: u32, iz: u32, f: V3, u: f32, v: f32, w: f32) -> f32 {
    let g = |dx: u32, dy: u32, dz: u32| grad3(hash3(ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz)), f.x - dx as f32, f.y - dy as f32, f.z - dz as f32);
    let z0 = mix(mix(g(0, 0, 0), g(1, 0, 0), u), mix(g(0, 1, 0), g(1, 1, 0), u), v);
    let z1 = mix(mix(g(0, 0, 1), g(1, 0, 1), u), mix(g(0, 1, 1), g(1, 1, 1), u), v);
    mix(z0, z1, w)
}
/// Gradient noise in 1 to 4 dimensions, about -1..1.
#[inline(always)]
pub fn perlin(p: V4, n: u32) -> f32 {
    // the pattern repeats far away; where floats have no fraction left, every point is in mid-cell
    let wrap = |x: f32| {
        let a = abs(x);
        if a < 1e5 {
            x
        } else if a < 1e9 {
            copysign(a - 1e5 * floor(a * 1e-5), x) + (a >= 1e6) as u32 as f32 * 0.5
        } else {
            0.5
        }
    };
    let (ix, fx) = split(wrap(p.x));
    let u = fade(fx);
    if n == 1 {
        return 0.25 * mix(grad1(hash1(ix), fx), grad1(hash1(ix.wrapping_add(1)), fx - 1.0), u);
    }
    let (iy, fy) = split(wrap(p.y));
    let v = fade(fy);
    if n == 2 {
        let g = |dx: u32, dy: u32| grad2(hash2(ix.wrapping_add(dx), iy.wrapping_add(dy)), fx - dx as f32, fy - dy as f32);
        return 0.6616 * mix(mix(g(0, 0), g(1, 0), u), mix(g(0, 1), g(1, 1), u), v);
    }
    let (iz, fz) = split(wrap(p.z));
    let w = fade(fz);
    if n == 3 {
        return 0.982 * perlin3_at(ix, iy, iz, v3(fx, fy, fz), u, v, w);
    }
    let (iw, fw) = split(wrap(p.w));
    let mut cube = [0.0f32; 2];
    let mut k = 0u32;
    while k < 2 {
        let g = |dx: u32, dy: u32, dz: u32| {
            grad4(hash4(ix.wrapping_add(dx), iy.wrapping_add(dy), iz.wrapping_add(dz), iw.wrapping_add(k)), fx - dx as f32, fy - dy as f32, fz - dz as f32, fw - k as f32)
        };
        let z0 = mix(mix(g(0, 0, 0), g(1, 0, 0), u), mix(g(0, 1, 0), g(1, 1, 0), u), v);
        let z1 = mix(mix(g(0, 0, 1), g(1, 0, 1), u), mix(g(0, 1, 1), g(1, 1, 1), u), v);
        cube[k as usize & 1] = mix(z0, z1, w);
        k += 1;
    }
    0.8344 * mix(cube[0], cube[1], fade(fw))
}

pub const FBM: u32 = 0;
pub const MULTIFRACTAL: u32 = 1;
pub const RIDGED: u32 = 2;
pub const HYBRID: u32 = 3;
pub const HETERO: u32 = 4;

/// Settings of a fractal; all fractals of Musgrave's family share them.
#[derive(Clone, Copy)]
pub struct Fractal {
    pub kind: u32,
    pub dims: u32,
    pub normalize: bool,
    pub detail: f32,
    pub roughness: f32,
    pub lacunarity: f32,
    pub offset: f32,
    pub gain: f32,
    /// octaves after this one count as their average, 0: nobody will see them. (Not for `RIDGED`, whose
    /// average is somewhere else.)
    pub seen: u32,
}

/// [`Fractal::seen`] for light that bounces off a surface unseen.
pub const SEEN_FAR: u32 = 2;

/// Several octaves of noise; the last one fades in with the fraction of `detail`.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
pub fn fractal(mut p: V4, f: &Fractal) -> f32 {
    let detail = clamp(f.detail, 0.0, 15.0);
    let roughness = max(f.roughness, 0.0);
    let whole = floor(detail);
    let part = detail - whole;
    // Ridged knows whole octaves only, as in Blender
    let last = whole as u32 + (part > 0.0 && f.kind != RIDGED) as u32;
    let (mut v, mut amp) = (0.0, 1.0);
    // what else a kind has to remember: the sum of the weights, the last signal or the next weight
    let mut memory = 0.0;
    let mut i = 0;
    // all kinds share one loop: the noise is by far the largest piece of code
    loop {
        let n = if i < f.seen || f.kind == RIDGED { perlin(p, f.dims) } else { 0.0 };
        let share = if i > whole as u32 { part } else { 1.0 };
        match f.kind {
            FBM => {
                let (s, t) = (v + n * amp, memory + amp);
                // a partial octave blends the finished sums, so that normalizing stays smooth
                if f.normalize && share < 1.0 {
                    return mix(v / memory, s / t, share) * 0.5 + 0.5;
                }
                v = mix(v, s, share);
                memory = t;
            }
            MULTIFRACTAL => v = if i == 0 { 1.0 + n } else { v * (share * amp * n + 1.0) },
            RIDGED => {
                let weight = if i == 0 { 1.0 } else { saturate(memory * f.gain) };
                memory = sqr(f.offset - abs(n)) * weight;
                v += memory * amp;
            }
            HYBRID => {
                let weight = if i == 0 { 1.0 } else { min(memory, 1.0) };
                let signal = (n + f.offset) * amp;
                v += share * weight * signal;
                memory = weight * f.gain * signal;
            }
            _ => v = if i == 0 { n + f.offset } else { v + share * (n + f.offset) * amp * v },
        }
        i += 1;
        if i > last || f.kind == HYBRID && !(memory > 0.001) {
            break;
        }
        p = p * f.lacunarity;
        amp *= roughness;
    }
    if f.kind == FBM && f.normalize { v / memory * 0.5 + 0.5 } else { v }
}

/// A fixed far-away offset per use, so that distortion and colour channels are unrelated.
#[inline(always)]
fn far(seed: f32, dims: u32) -> V4 {
    if dims == 1 {
        return v4(100.0 + 100.0 * hash_float(v4(seed, 0.0, 0.0, 0.0), 1), 0.0, 0.0, 0.0);
    }
    let h = |k: f32| 100.0 + 100.0 * hash_float(v4(seed, k, 0.0, 0.0), 2);
    v4(h(0.0), h(1.0), h(2.0), h(3.0))
}
/// Noise Texture: `p` is already scaled. x = Fac (and red), yz = green and blue when wanted.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
pub fn noise_texture(mut p: V4, f: &Fractal, distortion: f32, color: bool) -> V3 {
    if distortion != 0.0 {
        let n = f.dims;
        let d = |k: f32| perlin(p + far(k, n), n) * distortion;
        p += v4(d(0.0), if n > 1 { d(1.0) } else { 0.0 }, if n > 2 { d(2.0) } else { 0.0 }, if n > 3 { d(3.0) } else { 0.0 });
    }
    let v = fractal(p, f);
    if !color {
        return V3::splat(v);
    }
    let k = f.dims as f32;
    v3(v, fractal(p + far(k, f.dims), f), fractal(p + far(k + 1.0, f.dims), f))
}
/// White Noise Texture: unrelated numbers for every different input.
#[inline(always)]
pub fn white(p: V3, w: f32, dims: u32, color: bool) -> V3 {
    let q = if dims == 1 { v4(w, 0.0, 0.0, 0.0) } else { p.extend(w) };
    let a = hash_float(q, dims);
    if !color {
        return V3::splat(a);
    }
    // green and blue: one more coordinate, or the coordinates in another order when all four are used
    let more = |k: f32| match dims {
        1 => hash_float(v4(w, k, 0.0, 0.0), 2),
        2 => hash_float(v4(p.x, p.y, k, 0.0), 3),
        3 => hash_float(p.extend(k), 4),
        _ => hash_float(if k == 1.0 { v4(p.z, p.x, w, p.y) } else { v4(w, p.z, p.y, p.x) }, 4),
    };
    v3(a, more(1.0), more(2.0))
}
