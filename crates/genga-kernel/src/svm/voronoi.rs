//! Voronoi Texture: Steven Worley's cellular noise. Every cell of a unit grid holds one point; the point
//! comes from the integer hashes of Jarzynski and Olano, "Hash Functions for GPU Rendering" (JCGT 2020).
//! Smooth F1 and the distance to the border follow Inigo Quilez' articles.

use super::noise;
use crate::math::*;

pub const F1: u32 = 0;
pub const F2: u32 = 1;
pub const SMOOTH_F1: u32 = 2;
pub const TO_EDGE: u32 = 3;
pub const N_SPHERE: u32 = 4;

pub const EUCLIDEAN: u32 = 0;
pub const MANHATTAN: u32 = 1;
pub const CHEBYCHEV: u32 = 2;
pub const MINKOWSKI: u32 = 3;

#[derive(Clone, Copy)]
pub struct Voronoi {
    pub dims: u32,
    pub feature: u32,
    pub metric: u32,
    pub normalize: bool,
    /// colour and position are wanted, not only the distance
    pub full: bool,
    pub detail: f32,
    pub roughness: f32,
    pub lacunarity: f32,
    pub smoothness: f32,
    pub exponent: f32,
    pub randomness: f32,
}
#[derive(Clone, Copy)]
pub struct Cell {
    pub distance: f32,
    pub color: V3,
    /// absolute, in the scaled space
    pub position: V4,
}

const MUL: i32 = 1664525;
const ADD: i32 = 1013904223;
#[inline(always)]
fn start(x: i32) -> i32 {
    x.wrapping_mul(MUL).wrapping_add(ADD)
}
#[inline(always)]
fn fold(x: i32) -> i32 {
    x ^ (x >> 16)
}
#[inline(always)]
fn unit(x: i32) -> f32 {
    (x & 0x7fff_ffff) as f32 * (1.0 / 2147483647.0)
}
#[inline(always)]
fn hash2(x: i32, y: i32) -> V2 {
    let (mut x, mut y) = (start(x), start(y));
    x = x.wrapping_add(y.wrapping_mul(MUL));
    y = y.wrapping_add(x.wrapping_mul(MUL));
    (x, y) = (fold(x), fold(y));
    x = x.wrapping_add(y.wrapping_mul(MUL));
    y = y.wrapping_add(x.wrapping_mul(MUL));
    v2(unit(x), unit(y))
}
#[inline(always)]
fn hash3(x: i32, y: i32, z: i32) -> V3 {
    let (mut x, mut y, mut z) = (start(x), start(y), start(z));
    x = x.wrapping_add(y.wrapping_mul(z));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    (x, y, z) = (fold(x), fold(y), fold(z));
    x = x.wrapping_add(y.wrapping_mul(z));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    v3(unit(x), unit(y), unit(z))
}
#[inline(always)]
fn hash4(x: i32, y: i32, z: i32, w: i32) -> V4 {
    let (mut x, mut y, mut z, mut w) = (start(x), start(y), start(z), start(w));
    x = x.wrapping_add(y.wrapping_mul(w));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    w = w.wrapping_add(y.wrapping_mul(z));
    (x, y, z, w) = (fold(x), fold(y), fold(z), fold(w));
    x = x.wrapping_add(y.wrapping_mul(w));
    y = y.wrapping_add(z.wrapping_mul(x));
    z = z.wrapping_add(x.wrapping_mul(y));
    w = w.wrapping_add(y.wrapping_mul(z));
    v4(unit(x), unit(y), unit(z), unit(w))
}

/// The numbers a cell gets, 0..1: its point, before `randomness`.
#[inline(always)]
fn chance(c: [i32; 4], dims: u32) -> V4 {
    match dims {
        1 => v4(noise::hash_float(v4(c[0] as f32, 0.0, 0.0, 0.0), 1), 0.0, 0.0, 0.0),
        2 => {
            let h = hash2(c[0], c[1]);
            v4(h.x, h.y, 0.0, 0.0)
        }
        3 => hash3(c[0], c[1], c[2]).extend(0.0),
        _ => hash4(c[0], c[1], c[2], c[3]),
    }
}
/// `own` are the numbers of the same cell.
#[inline(always)]
fn color_of(c: [i32; 4], own: V4, dims: u32) -> V3 {
    let more = |k: f32| noise::hash_float(v4(c[0] as f32, k, 0.0, 0.0), 2);
    match dims {
        1 => v3(own.x, more(1.0), more(2.0)),
        2 => hash3(c[0], c[1], 0),
        _ => own.xyz(),
    }
}
/// Distance, or its square where that is quicker and all the same: see `root`.
#[inline(always)]
fn dist(d: V4, v: &Voronoi) -> f32 {
    let a = d.map(abs);
    match v.metric {
        EUCLIDEAN => d.length_sq(),
        MANHATTAN => a.x + a.y + a.z + a.w,
        CHEBYCHEV => max(max(a.x, a.y), max(a.z, a.w)),
        _ => {
            let s = a.map(|x| powf(x, v.exponent));
            powf(s.x + s.y + s.z + s.w, 1.0 / v.exponent)
        }
    }
}
#[inline(always)]
fn root(d: f32, v: &Voronoi) -> f32 {
    if v.metric == EUCLIDEAN { sqrt(d) } else { d }
}
/// The cell a point is in: its corner, and the place inside.
#[inline(always)]
fn cell_of(p: V4) -> (V4, V4, [i32; 4]) {
    let c = p.map(floor);
    (c, p - c, [c.x as i32, c.y as i32, c.z as i32, c.w as i32])
}
#[inline(always)]
fn shifted(c: [i32; 4], o: V4) -> [i32; 4] {
    [c[0].wrapping_add(o.x as i32), c[1].wrapping_add(o.y as i32), c[2].wrapping_add(o.z as i32), c[3].wrapping_add(o.w as i32)]
}
/// Goes through the cells up to `r` away from `c`: `f` gets each one's offset, its numbers, and itself.
#[inline(always)]
fn around(c: [i32; 4], r: i32, dims: u32, mut f: impl FnMut(V4, V4, [i32; 4])) {
    let reach = |d: u32| if dims > d { r } else { 0 };
    let (ry, rz, rw) = (reach(1), reach(2), reach(3));
    let mut w = -rw;
    while w <= rw {
        let mut z = -rz;
        while z <= rz {
            let mut y = -ry;
            while y <= ry {
                let mut x = -r;
                while x <= r {
                    let at = [c[0].wrapping_add(x), c[1].wrapping_add(y), c[2].wrapping_add(z), c[3].wrapping_add(w)];
                    f(v4(x as f32, y as f32, z as f32, w as f32), chance(at, dims), at);
                    x += 1;
                }
                y += 1;
            }
            z += 1;
        }
        w += 1;
    }
}

#[inline(always)]
fn nearest(p: V4, v: &Voronoi) -> Cell {
    let (cell, local, whole) = cell_of(p);
    let (mut d1, mut d2) = (f32::MAX, f32::MAX);
    let (mut o1, mut o2) = (V4::splat(0.0), V4::splat(0.0));
    around(whole, 1, v.dims, |o, h, _| {
        let d = dist(o + h * v.randomness - local, v);
        if d < d1 {
            (d2, o2) = (d1, o1);
            (d1, o1) = (d, o);
        } else if d < d2 {
            (d2, o2) = (d, o);
        }
    });
    let (d, o) = if v.feature == F2 { (d2, o2) } else { (d1, o1) };
    let mut out = Cell { distance: root(d, v), color: V3::ZERO, position: V4::splat(0.0) };
    if v.full {
        let at = shifted(whole, o);
        let h = chance(at, v.dims);
        out.color = color_of(at, h, v.dims);
        out.position = o + h * v.randomness + cell;
    }
    out
}
#[inline(always)]
fn smooth(p: V4, v: &Voronoi) -> Cell {
    let (cell, local, whole) = cell_of(p);
    let mut out = Cell { distance: 0.0, color: V3::ZERO, position: V4::splat(0.0) };
    let used = v4(1.0, (v.dims > 1) as u32 as f32, (v.dims > 2) as u32 as f32, (v.dims > 3) as u32 as f32);
    let (soft, less) = (0.5 / v.smoothness, 1.0 / (1.0 + 3.0 * v.smoothness));
    let mut first = true;
    around(whole, 2, v.dims, |o, n, at| {
        let q = o + n * v.randomness;
        let d = root(dist(q - local, v), v);
        let h = if first { 1.0 } else { smoothstep(0.0, 1.0, 0.5 + soft * (out.distance - d)) };
        first = false;
        let fix = v.smoothness * h * (1.0 - h);
        out.distance = mix(out.distance, d, h) - fix;
        // nothing changes for cells that are clearly farther
        if v.full && h > 0.0 {
            out.color = out.color.lerp(color_of(at, n, v.dims), h) - V3::splat(fix * less);
            out.position = out.position.lerp(q, h) - used * (fix * less);
        }
    });
    out.position += cell;
    out
}
#[inline(always)]
fn to_edge(p: V4, v: &Voronoi) -> f32 {
    let (_, local, whole) = cell_of(p);
    let mut near = V4::splat(0.0);
    let mut best = f32::MAX;
    around(whole, 1, v.dims, |o, h, _| {
        let q = o + h * v.randomness - local;
        let d = q.length_sq();
        if d < best {
            (best, near) = (d, q);
        }
    });
    let mut edge = f32::MAX;
    around(whole, 1, v.dims, |o, h, _| {
        let q = o + h * v.randomness - local;
        let across = q - near;
        let l = across.length_sq();
        if l > 0.0001 {
            edge = min(edge, (near + q).dot(across) * 0.5 / sqrt(l));
        }
    });
    edge
}
#[inline(always)]
fn n_sphere(p: V4, v: &Voronoi) -> f32 {
    let (_, local, whole) = cell_of(p);
    let closest = |c: [i32; 4], from: V4, skip: bool| {
        let (mut best, mut at, mut off) = (f32::MAX, V4::splat(0.0), V4::splat(0.0));
        around(c, 1, v.dims, |o, h, _| {
            let q = o + h * v.randomness;
            let d = (q - from).length_sq();
            if d < best && !(skip && o.is_zero()) {
                (best, at, off) = (d, q, o);
            }
        });
        (at, off)
    };
    let (a, o) = closest(whole, local, false);
    let a = a - o;
    let (b, _) = closest(shifted(whole, o), a, true);
    (b - a).length() * 0.5
}

#[inline(always)]
fn sample(p: V4, v: &Voronoi) -> Cell {
    if v.feature == SMOOTH_F1 && v.smoothness > 0.0 { smooth(p, v) } else { nearest(p, v) }
}
/// Voronoi Texture; `p` is already scaled. For the edge and sphere features only `distance` is set.
#[cfg_attr(target_arch = "nvptx64", inline(never))]
pub fn voronoi(p: V4, v: &Voronoi) -> Cell {
    let only = |distance: f32| Cell { distance, color: V3::ZERO, position: V4::splat(0.0) };
    if v.feature == N_SPHERE {
        return only(n_sphere(p, v));
    }
    let detail = clamp(v.detail, 0.0, 15.0);
    let whole = floor(detail) as u32;
    let part = detail - floor(detail);
    let octaves = whole + (part > 0.0) as u32;
    let share = |i: u32| if i == whole + 1 { part } else { 1.0 };
    let (mut scale, mut amp) = (1.0, 1.0);
    let mut i = 0;
    if v.feature == TO_EDGE {
        // half the size of a cell at most
        let limit = |s: f32| (0.5 + 0.5 * v.randomness) / s;
        let (mut d, mut top) = (f32::MAX, limit(1.0));
        while i <= octaves {
            let e = to_edge(p * scale, v) / scale;
            let k = amp * share(i);
            d = if i == 0 { e } else { mix(d, min(d, e), k) };
            top = if i == 0 { top } else { mix(top, min(top, limit(scale)), k) };
            scale *= v.lacunarity;
            amp *= v.roughness;
            i += 1;
        }
        return only(if v.normalize { d / top } else { d });
    }
    let mut out = only(0.0);
    let mut total = 0.0;
    while i <= octaves {
        let c = sample(p * scale, v);
        let k = if i == 0 { 1.0 } else { share(i) };
        out.distance += c.distance * amp * k;
        out.color += c.color * (amp * k);
        out.position = out.position.lerp(c.position / scale, amp * k);
        total += amp * k;
        scale *= v.lacunarity;
        amp *= v.roughness;
        i += 1;
    }
    if v.normalize {
        // the farthest a point can be from the middle of its neighbourhood
        let one = |d: u32| (v.dims > d) as u32 as f32;
        let far = root(dist(v4(1.0, one(1), one(2), one(3)) * (0.5 + 0.5 * v.randomness), v), v) * if v.feature == F2 { 2.0 } else { 1.0 };
        out.distance /= total * far;
        out.color = out.color / total;
    }
    out
}
