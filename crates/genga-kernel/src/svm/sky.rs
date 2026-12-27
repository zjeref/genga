//! Skies: the lookup for the physical atmosphere (computed by `genga_render::shaders::sky`) and the
//! painted anime sky.

use super::{
    image::{self, ImageDesc},
    noise,
};
use crate::math::*;

/// Raw words of the physical sky: sin and cos of the sun's azimuth and of its elevation, cos of the half
/// disc, 1 / (1 - that), disc radiance in the middle (RGB).
pub const PHYSICAL_WORDS: usize = 9;

/// Where a direction sits in the sky picture: across = angle around the zenith from the sun (finer near
/// it), up = elevation (finer near the horizon).
#[inline(always)]
pub fn physical_uv(from_sun: f32, elevation: f32) -> V2 {
    let e = clamp(elevation / (PI * 0.5), -1.0, 1.0);
    v2(sqrt(saturate(abs(from_sun) / PI)), 0.5 + 0.5 * copysign(sqrt(abs(e)), e))
}
#[inline(always)]
pub unsafe fn physical(d: &ImageDesc, words: *const u32, v: V3, disc: bool) -> V3 {
    unsafe {
        let w = |i: usize| f32::from_bits(*words.add(i));
        let v = v.normalize();
        let flat = safe_sqrt(v.x * v.x + v.y * v.y);
        let elevation = atan2(v.z, flat);
        let (sx, sy) = (w(1), w(0));
        let from_sun = if flat > 1e-6 { atan2(v.x * sy - v.y * sx, v.x * sx + v.y * sy) } else { 0.0 };
        let mut c = image::sample(d, physical_uv(from_sun, elevation), 0.0, image::LINEAR, image::EXTEND).xyz();
        if disc && w(5) > 0.0 && v.z > 0.0 {
            let toward = v3(sx * w(3), sy * w(3), w(2));
            // 1 in the middle of the disc, 0 at its edge
            let inside = 1.0 - (v - toward).length_sq() * 0.5 * w(5);
            if inside > 0.0 {
                // limb darkening of the real sun in visible light
                c += v3(w(6), w(7), w(8)) * (0.4 + 0.6 * sqrt(inside));
            }
        }
        c
    }
}

pub struct Anime {
    pub zenith: V3,
    pub horizon: V3,
    pub ground: V3,
    pub cloud: V3,
    pub cloud_shade: V3,
    /// 0 = clear, 1 = the whole sky is full
    pub amount: f32,
    /// size of the clouds
    pub scale: f32,
    pub softness: f32,
    /// how far the clouds have moved
    pub drift: f32,
    pub sun_color: V3,
    /// radius, radians; 0 = no sun
    pub sun_size: f32,
    pub stars: f32,
    /// unit vector towards the sun
    pub sun: V3,
}

/// A number and how it grows to the right and up.
#[derive(Clone, Copy)]
struct Slope {
    h: f32,
    d: V2,
}
/// Round bumps side by side, like the top of a cauliflower: 0 in the cracks, 1 on top.
#[inline(always)]
fn bumps(p: V2, wrap: i32, seed: u32) -> Slope {
    let (fx, fy) = (floor(p.x), floor(p.y));
    let (cx, cy) = (fx as i32, fy as i32);
    // where two meet, one goes over into the other: a hard edge looks like cracked stone
    let (mut sum, mut d, mut all) = (0.0, v2(0.0, 0.0), 1e-9);
    let mut k = 0;
    while k < 9 {
        let (ox, oy) = (k % 3 - 1, k / 3 - 1);
        let x = cx.wrapping_add(ox);
        let column = if wrap > 0 { x.rem_euclid(wrap) } else { x };
        let r = noise::hash3(column as u32, cy.wrapping_add(oy) as u32, seed);
        let c = v2(fx + ox as f32 + 0.05 + part(r, 0) * 0.9, fy + oy as f32 + 0.05 + part(r, 10) * 0.9);
        let q = p - c;
        let size = 1.0 / (1.0 - 0.35 * part(r, 20));
        let h = 1.0 - q.length_sq() * size;
        if h > 0.0 {
            let w = sqr(sqr(h));
            sum += w * h;
            d += q * (-2.0 * size * w);
            all += w;
        }
        k += 1;
    }
    Slope { h: sum / all, d: d * (1.0 / all) }
}
/// Ten bits of a hash as 0..1.
#[inline(always)]
fn part(h: u32, shift: u32) -> f32 {
    (h >> shift & 1023) as f32 * (1.0 / 1023.0)
}

/// One row of heaped clouds, standing at the same distance.
struct Row {
    /// places for clouds around the horizon
    count: i32,
    /// of the tallest cloud, radians
    height: f32,
    base: f32,
    seed: u32,
    /// share of the horizon colour in front of it
    haze: f32,
    speed: f32,
}
const PUFFS: u32 = 26;
/// What still shows through a cloud and is not worth painting.
const CLOSED: f32 = 1e-3;
/// `x` = place around the horizon in turns, `y` = elevation. Returns the colour times its coverage, and
/// how much still shows through. From front to back, and no further than to where nothing does.
#[inline(always)]
fn heap(x: f32, y: f32, light: V3, row: &Row, a: &Anime) -> (V3, f32) {
    let (mut out, mut open) = (V3::ZERO, 1.0);
    let n = row.count as f32;
    let unit = row.height;
    if y > row.base + unit * 1.6 || y < row.base - unit * 0.3 {
        return (out, open);
    }
    let place = (x + a.drift * row.speed) * n;
    let wide = 2.0 * PI / n;
    let here = place * wide;
    let cell = floor(place);
    let soft = 0.001 + a.softness * 0.075;
    let tone = 0.035 + a.softness * 0.8;
    let deep = a.cloud_shade * a.cloud_shade.lerp(a.zenith, 0.35).map(|x| min(x * 1.25, 1.0));
    let mut lumps = Slope { h: 0.0, d: v2(0.0, 0.0) };
    let (mut wobble, mut dents, mut foot) = (0.0, 0.0, 0.0);
    let mut started = false;
    let mut k = 3;
    while k > 0 && open > CLOSED {
        k -= 1;
        let i = cell + k as f32 - 1.0;
        let id = (i as i32).rem_euclid(row.count) as u32;
        let r = noise::hash2(id, row.seed);
        if part(r, 0) > a.amount * 1.5 {
            continue;
        }
        let height = unit * (0.35 + 0.65 * part(r, 10)) * (0.7 + 0.5 * a.amount);
        let half = min(wide * (0.32 + 0.3 * part(r, 20)), height * 1.4);
        let base = row.base + unit * 0.12 * (part(r, 7) - 0.5);
        let middle = here - (i + 0.5 + 0.4 * (part(r, 14) - 0.5)) * wide;
        let lean = (part(r, 3) - 0.5) * 0.7;
        if abs(middle) > half * 1.6 || y > base + height * 1.2 {
            continue;
        }
        if !started {
            started = true;
            // the brush is not steady, and the foot of a cloud is drawn out sideways
            let p = v2(here, y) * (1.0 / unit);
            let n = |x: f32, y: f32, z: f32| noise::perlin(v4(x, y, z, 0.0), 3);
            let seed = row.seed as f32;
            wobble = n(p.x * 5.0, p.y * 7.0, seed) * 0.6 + n(p.x * 13.0, p.y * 17.0, 3.0) * 0.4;
            foot = n(p.x * 1.7, p.y * 7.0, seed + 0.5) * 0.7 + n(p.x * 5.0, p.y * 21.0, seed + 5.5) * 0.3;
            let bend = v2(n(p.x * 3.1, p.y * 3.1, seed + 9.5), n(p.x * 3.1, p.y * 3.1, seed + 13.5)) * (unit * 0.12);
            // small lumps bend the outline
            let (mut f, mut amp, mut o) = (5.5, 0.075, 0);
            while o < 4 {
                let columns = round(max(2.0 * PI * f / unit, 1.0));
                let per = columns / (2.0 * PI);
                let b = bumps(v2((here + bend.x) * per, (y + bend.y) * per), columns as i32, row.seed * 31 + o);
                lumps.h += (b.h - 0.6) * amp * unit;
                lumps.d += b.d * (amp * per * unit);
                // lit from above, dark below
                dents += ((b.h - 0.6) * 0.5 + b.d.dot(v2(light.x, light.y)) * -0.3) * [0.55, 0.4, 0.22, 0.1][o as usize];
                f *= 2.1;
                amp *= 0.45;
                o += 1;
            }
        }
        let above = (y - base) / height;
        let end = smoothstep(-0.04, 0.3, above + foot * 0.3);
        // no lumps in the haze below
        let round = smoothstep(0.02, 0.4, above);
        // the whole cloud has a sunny and a dark side too
        let side = middle / half * light.x + (above - 0.45) * light.y;
        let whole = smoothstep(-0.8, 0.5, side);
        // from the foot in front to the top at the back
        let mut j = 0;
        while j < PUFFS && open > CLOSED {
            let t = noise::hash3(id, j, row.seed + 7);
            j += 1;
            let up = ((j - 1) as f32 + part(t, 0)) * (1.0 / PUFFS as f32);
            let up = up * sqrt(up);
            let across = (part(t, 10) * 2.0 - 1.0) * (1.0 - up * 0.8) + lean * up;
            let size = min(half, height) * (0.36 - 0.1 * up) * (0.4 + 0.9 * sqr(part(t, 20)));
            let q = v2(middle - across * half * 0.85, y - base - up * (height - size)) * (1.0 / size);
            let far = q.length_sq();
            if far > 1.5 {
                continue;
            }
            let h = 1.0 - far + lumps.h * round / size;
            // distance to the edge in cloud heights
            let edge = h * size / (max((q * -2.0 + lumps.d * round).length(), 0.7) * unit);
            // crisp above, lost below
            let cover = smoothstep(-soft, soft, edge) * smoothstep(-0.9, 0.0, q.y) * end;
            if cover <= 0.0 {
                continue;
            }
            let ball = v3(q.x, q.y, sqrt(max(1.0 - far, 0.05)));
            let l = ball.normalize().dot(light) * 0.6 + whole * 0.6 - 0.2 + wobble * 0.15 + dents * 0.35 * round;
            let c = deep.lerp(a.cloud_shade, smoothstep(0.1 - tone * 2.0, 0.1 + tone * 2.0, l)).lerp(a.cloud, smoothstep(0.57 - tone, 0.57 + tone, l));
            let haze = saturate(row.haze + 0.8 * smoothstep(0.4, -0.05, above));
            let c = c.lerp(a.horizon, haze);
            out += c * (cover * open);
            open *= 1.0 - cover;
        }
    }
    (out, open)
}

/// Thin high streaks, drawn out by the wind.
#[inline(always)]
fn streaks(d: V3, a: &Anime) -> f32 {
    let q = v2(d.x, d.y) * (1.0 / (max(d.z, 0.0) + 0.16));
    let q = v2(q.x * 0.8 + q.y * 0.6 + a.drift * 2.0, q.y * 0.8 - q.x * 0.6) * (1.0 / a.scale);
    let n = |x: f32, y: f32| noise::perlin(v4(x, y, 0.0, 0.0), 2);
    let bend = n(q.x * 0.5, q.y * 0.5 + 7.0);
    let p = v2(q.x * 0.55 + bend * 0.5, q.y * 2.6 + bend * 1.8);
    let where_ = n(q.x * 0.45 + 31.0, q.y * 0.6);
    let fine = n(p.x, p.y) * 0.55 + n(p.x * 2.3, p.y * 2.9 + 3.0) * 0.3 + n(p.x * 5.0 + 9.0, p.y * 7.0) * 0.15;
    smoothstep(0.75 - a.amount, 1.35 - a.amount, where_ * 0.9 + 0.5) * smoothstep(-0.1, 0.6, fine) * smoothstep(0.08, 0.35, d.z)
}

/// Flat clouds overhead, more and more of them until the sky is closed.
#[inline(always)]
fn flock(d: V3, a: &Anime) -> V4 {
    let near = smoothstep(0.2, 0.55, d.z);
    let much = smoothstep(0.3, 1.0, a.amount);
    if near * much <= 0.0 {
        return v4(0.0, 0.0, 0.0, 0.0);
    }
    let q = v2(d.x, d.y) * (1.5 / ((d.z + 0.1) * a.scale));
    let q = v2(q.x + a.drift * 4.0, q.y);
    let n = |q: V2, f: f32, z: f32| noise::perlin(v4(q.x * f, q.y * f, z, 0.0), 3);
    let body = |q: V2| n(q, 0.6, 1.5) * 0.8 + n(q, 1.5, 4.5) * 0.3 + n(q, 3.7, 2.5) * 0.14;
    let thick = body(q) + much * 1.6 - 1.05;
    if thick < -0.4 {
        return v4(0.0, 0.0, 0.0, 0.0);
    }
    let (mut h, mut f, mut amp, mut o) = (thick, 2.2, 0.26, 0);
    while o < 3 {
        h += (bumps(v2(q.x * f + thick, q.y * f), 0, 91 + o).h - 0.6) * amp;
        f *= 2.3;
        amp *= 0.5;
        o += 1;
    }
    // light falls from the sun's side; the thick middle is dark from below
    let toward = v2(a.sun.x, a.sun.y);
    let toward = toward * (0.22 / max(toward.length(), 0.2));
    let l = (body(q) - body(q + toward)) * 1.6 + (h - thick) * 0.5 + 0.35 - max(thick, 0.0) * 0.35;
    let w = 0.12 + a.softness * 0.8;
    let c = a.cloud_shade.lerp(a.cloud, smoothstep(0.3 - w, 0.3 + w, l));
    let edge = 0.02 + a.softness * 0.5;
    c.extend(smoothstep(-edge, edge, h) * near)
}

/// Points of light of all sizes, a little coloured, denser in a band across the sky.
#[inline(always)]
fn stars(d: V3) -> V3 {
    let across = d.dot(v3(0.48, 0.36, 0.8));
    let band = exp(-across * across * 14.0);
    let cloud = noise::perlin(v4(d.x * 3.0, d.y * 3.0, d.z * 3.0, 0.0), 3) + 0.5 * noise::perlin(v4(d.x * 7.0, d.y * 7.0, d.z * 7.0, 0.0), 3);
    let mut c = v3(0.1, 0.11, 0.17) * (band * smoothstep(-0.5, 0.9, cloud));
    // three grids on the faces of a cube
    let (x, y, z) = (abs(d.x), abs(d.y), abs(d.z));
    let (face, u, v, m) = if z >= x && z >= y { (d.z > 0.0, d.x, d.y, z) } else if x >= y { (d.x > 0.0, d.y, d.z, x) } else { (d.y > 0.0, d.x, d.z, y) };
    let face = face as u32 + if m == z { 0 } else if m == x { 2 } else { 4 };
    let mut k = 0;
    while k < 3 {
        let grid = [14.0, 37.0, 90.0][k as usize];
        let p = v2(u, v) * (grid / m);
        let (i, j) = (floor(p.x), floor(p.y));
        let h = noise::hash4(i as i32 as u32, j as i32 as u32, face, k);
        let q = v2(p.x - i, p.y - j) - v2(0.2 + 0.6 * part(h, 0), 0.2 + 0.6 * part(h, 10));
        let bright = part(h, 20);
        // size in radians
        let size = [0.0034, 0.0018, 0.0011][k as usize] * (0.6 + 0.6 * part(h, 7));
        let r = q.length() / grid / size;
        if r < 3.0 && bright < 0.3 + 0.5 * band {
            let tint = v3(1.0, 0.93, 0.85).lerp(v3(0.75, 0.86, 1.0), part(h, 5));
            c += tint * (exp(-r * r * 2.0) * (0.12 + 0.88 * sqr(part(h, 13))) * [1.8, 1.0, 0.6][k as usize]);
        }
        k += 1;
    }
    c
}

/// A sky as background painters do it: a clean gradient, a few high streaks, heaps of clouds with a
/// lit and a shaded side standing in the haze above the horizon, a glowing sun, stars.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
pub fn anime(d: V3, a: &Anime) -> V3 {
    let d = d.normalize();
    let up = d.z;
    let below = smoothstep(0.0, -0.06, up);
    if below >= 1.0 {
        return a.ground;
    }
    // the sun and the light around it; a moon does not light up the whole night
    let off = (d - a.sun).length();
    let r = off / max(a.sun_size, 1e-6);
    let glow = if a.sun_size > 0.0 { saturate(exp(-off * 3.5) * 0.3 * saturate(0.06 + a.horizon.luminance() * 1.6) + 0.6 * exp(-r * 0.9)) } else { 0.0 };

    // clouds first: where they hide the sky it need not be painted
    let (mut c, mut open) = (V3::ZERO, 1.0);
    if a.amount > 0.0 {
        let flat = v3(d.y, -d.x, 0.0);
        let east = if flat.length_sq() > 1e-8 { flat.normalize() } else { v3(1.0, 0.0, 0.0) };
        let north = east.cross(d);
        // painters light clouds from the sun's side and from above, even against the light
        let light = v3(a.sun.dot(east), a.sun.dot(north) + 0.4, max(-a.sun.dot(d), 0.0) * 0.5 + 0.3).normalize();
        let size = clamp(a.scale, 0.05, 20.0);
        let count = |n: f32| clamp(round(n / size), 1.0, 1e4) as i32;
        let rows = [
            Row { count: count(7.0), height: 0.5 * size, base: -0.02, seed: 37, haze: 0.0, speed: 1.0 },
            Row { count: count(12.0), height: 0.27 * size, base: 0.0, seed: 23, haze: 0.15, speed: 0.7 },
            Row { count: count(22.0), height: 0.13 * size, base: 0.0, seed: 11, haze: 0.4, speed: 0.4 },
        ];
        let (turn, elevation) = (atan2(d.x, d.y) * (0.5 / PI), asin(up));
        let mut k = 0;
        while k < 3 && open > CLOSED {
            let (paint, rest) = heap(turn, elevation, light, &rows[k], a);
            c += paint * open;
            open *= rest;
            k += 1;
        }
        if open > CLOSED {
            let p = flock(d, a);
            c += p.xyz() * (p.w * open);
            open *= 1.0 - p.w;
        }
        c = c.lerp(a.sun_color * (1.0 - open), glow * 0.6);
    }
    if open > CLOSED {
        let mut sky = a.horizon.lerp(a.zenith, (1.0 - exp(-3.2 * max(up, 0.0))) * (1.0 / (1.0 - 0.0408)));
        if a.stars > 0.0 {
            sky += stars(d) * (saturate(a.stars) * smoothstep(0.0, 0.25, up));
        }
        sky = sky.lerp(a.sun_color, glow);
        if a.sun_size > 0.0 {
            sky += a.sun_color * (1.5 * smoothstep(1.03, 0.97, r));
        }
        if a.amount > 0.0 {
            sky = sky.lerp(a.cloud, saturate(streaks(d, a) * 0.75));
        }
        c += sky * open;
    }
    c.lerp(a.ground, below)
}
