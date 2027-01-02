//! Bringing a picture back onto its model. The generator gets the shape and the rough colours right but
//! changes small things: faces, letters, patterns. From the camera that [`likeness`](crate::likeness)
//! found, the details of the picture go into the texture; the soft light and shadow of the picture stay
//! out of it.

use crate::{likeness::*, picture::sample};
use image::RgbaImage;
use genga_core::{
    RenderMesh, color,
    glam::{Vec2, Vec3, Vec4, vec2, vec3, vec4},
};
use genga_geo::bake::Layout;
use rayon::prelude::*;
use std::collections::HashMap;

/// Side of the maps for comparing.
const N: usize = 256;
/// Grid cells of the displacement, coarse and fine, and how far things may be off, in pixels of `N`.
const CELL: usize = 8;
const FINE: usize = 4;
const REACH: i32 = 7;

pub(crate) fn to_lab(p: [u8; 4]) -> Vec3 {
    lab(color::srgb8_to_linear([p[0], p[1], p[2]]).into())
}
pub(crate) fn from_lab(c: Vec3) -> [u8; 3] {
    color::linear_to_srgb8(unlab(c).clamp(Vec3::ZERO, Vec3::ONE).to_array())
}
/// Colours (x, y, z) with their weight (w).
pub(crate) type Grid = Vec<Vec4>;

pub(crate) fn blur(g: &Grid, n: usize, r: usize) -> Grid {
    // three box filters are nearly a bell; the weights go along, so that nothing leaks in from outside
    let mut a: Grid = g.par_iter().map(|p| (p.truncate() * p.w).extend(p.w)).collect();
    for _ in 0..3 {
        for _ in 0..2 {
            // rows, and the result lies on its side
            let mut b = vec![Vec4::ZERO; n * n];
            let rows: Vec<Vec<Vec4>> = (0..n)
                .into_par_iter()
                .map(|y| {
                    let row = &a[y * n..(y + 1) * n];
                    let mut sum: Vec4 = row[..r.min(n)].iter().sum();
                    (0..n)
                        .map(|x| {
                            if x + r < n { sum += row[x + r]; }
                            if x > r { sum -= row[x - r - 1]; }
                            sum / (2 * r + 1) as f32
                        })
                        .collect()
                })
                .collect();
            rows.iter().enumerate().for_each(|(y, row)| row.iter().enumerate().for_each(|(x, v)| b[x * n + y] = *v));
            a = b;
        }
    }
    a.into_iter().map(|p| if p.w > 1e-4 { (p.truncate() / p.w).extend(p.w) } else { Vec4::ZERO }).collect()
}
pub(crate) fn at(g: &Grid, n: usize, u: f32, v: f32) -> Vec4 {
    let (x, y) = ((u * n as f32 - 0.5).clamp(0.0, n as f32 - 1.001), (v * n as f32 - 0.5).clamp(0.0, n as f32 - 1.001));
    let (i, j) = (x as usize, y as usize);
    let (fx, fy) = (x - i as f32, y - j as f32);
    let mut s = Vec4::ZERO;
    let mut k = 0.0;
    for (a, b, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let p = g[(j + b) * n + i + a];
        s += (p.truncate() * p.w * w).extend(p.w * w);
        k += w;
    }
    if s.w > 1e-4 { (s.truncate() / s.w).extend(s.w / k) } else { Vec4::ZERO }
}
pub(crate) fn shrink(i: &RgbaImage, n: usize) -> Grid {
    let t = Target::new(i, n);
    t.lab.iter().zip(&t.mask).map(|(c, m)| c.extend(if *m > 0.6 { 1.0 } else { 0.0 })).collect()
}

/// The model as the camera of the picture sees it.
pub(crate) struct View {
    pub id: Vec<u32>,
    pub depth: Vec<f32>,
    /// colours of the texture
    pub seen: Grid,
    pub n: usize,
}
fn view(mesh: &RenderMesh, texture: &RgbaImage, eye: &Eye, n: usize) -> View {
    view_at(mesh, texture, &mesh.positions.par_iter().map(|p| eye.project(*p)).collect::<Vec<_>>(), n)
}
/// The same for a camera that has done its work: `pts` are the points in the picture, 0 to 1, with their distance.
pub(crate) fn view_at(mesh: &RenderMesh, texture: &RgbaImage, pts: &[Vec3], n: usize) -> View {
    let (id, depth) = draw(pts, &mesh.indices, n);
    let (w, h) = (texture.width() as f32, texture.height() as f32);
    let seen = id
        .par_iter()
        .enumerate()
        .map(|(p, i)| {
            if *i == u32::MAX {
                return Vec4::ZERO;
            }
            let t = mesh.indices[*i as usize];
            let q = vec2((p % n) as f32 + 0.5, (p / n) as f32 + 0.5) / n as f32;
            let [a, b, c] = t.map(|v| pts[v as usize].truncate());
            let det = (b - a).perp_dot(c - a);
            let (u, v) = ((q - a).perp_dot(c - a) / det, (b - a).perp_dot(q - a) / det);
            let uv = mesh.uvs[t[0] as usize] * (1.0 - u - v) + mesh.uvs[t[1] as usize] * u + mesh.uvs[t[2] as usize] * v;
            let c = texture.get_pixel((uv.x * w).clamp(0.0, w - 1.0) as u32, ((1.0 - uv.y) * h).clamp(0.0, h - 1.0) as u32);
            to_lab(c.0).extend(1.0)
        })
        .collect();
    View { id, depth, seen, n }
}
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Where the things in the view are in the picture: for each grid cell how many pixels further. `wide`: whole
/// limbs may be somewhere else, as when a tail hangs to the other side.
fn displacement(seen: &Grid, pic: &Grid, wide: bool) -> Vec<Vec2> {
    let g = N / CELL;
    let mut start = vec![Vec2::ZERO; g * g];
    if wide {
        let (n, cell) = (N / 4, 4);
        let less = |a: &Grid| -> Grid {
            (0..n * n).map(|i| {
                let s: Vec4 = (0..16).map(|k| a[(i / n * 4 + k / 4) * N + i % n * 4 + k % 4]).map(|p| (p.truncate() * p.w).extend(p.w)).sum();
                if s.w > 7.0 { (s.truncate() / s.w).extend(1.0) } else { Vec4::ZERO }
            }).collect()
        };
        let far: Grid = search(&less(seen), &less(pic), n, cell, 5, &vec![Vec2::ZERO; (n / cell).pow(2)]).iter().map(|d| (*d * 4.0).extend(0.0).extend(1.0)).collect();
        start = (0..g * g).map(|i| { let d = at(&far, n / cell, (i % g) as f32 / g as f32 + 0.5 / g as f32, (i / g) as f32 / g as f32 + 0.5 / g as f32); vec2(d.x, d.y).round() }).collect();
    }
    let far: Grid = search(seen, pic, N, CELL, 10, &start).iter().map(|d| d.extend(0.0).extend(1.0)).collect();
    // where that does not fit, the thing has another width in the picture than on the model: there it is looked for
    // in small steps, elsewhere the picture stays as it was drawn
    let f = N / FINE;
    let start: Vec<Vec2> = (0..f * f).map(|i| { let d = at(&far, g, ((i % f) as f32 + 0.5) / f as f32, ((i / f) as f32 + 0.5) / f as f32); vec2(d.x, d.y) }).collect();
    let near = search(seen, pic, N, FINE, 6, &start.iter().map(|d| d.round()).collect::<Vec<_>>());
    let (a, b) = (blur(seen, N, N / 80), blur(pic, N, N / 80));
    let off: Vec<f32> = (0..f * f)
        .map(|i| {
            let mut most = 0f32;
            for k in 0..FINE * FINE {
                let (x, y) = (i % f * FINE + k % FINE, i / f * FINE + k / FINE);
                let p = a[y * N + x];
                if seen[y * N + x].w > 0.0 {
                    let d = p - at(&b, N, (x as f32 + 0.5 + start[i].x) / N as f32, (y as f32 + 0.5 + start[i].y) / N as f32);
                    most = most.max(vec2(d.y, d.z).length() + 0.6 * d.x.abs());
                }
            }
            smooth(16.0, 30.0, most)
        })
        .collect();
    // all of the thing, and softly
    let around = |v: &[f32], i: usize, wide: i32| -> Vec<f32> { let (x, y) = ((i % f) as i32, (i / f) as i32); (-wide..=wide).flat_map(|b| (-wide..=wide).map(move |a| (x + a, y + b))).filter(|(a, b)| *a >= 0 && *b >= 0 && *a < f as i32 && *b < f as i32).map(|(a, b)| v[b as usize * f + a as usize]).collect() };
    let off: Vec<f32> = (0..f * f).map(|i| around(&off, i, 3).into_iter().fold(0.0, f32::max)).collect();
    (0..f * f).map(|i| { let v = around(&off, i, 2); start[i].lerp(near[i], v.iter().sum::<f32>() / v.len() as f32) }).collect()
}
/// Every cell looks around `start` for the place where what is around it (`wide` pixels to each side) fits best,
/// not far from where its neighbours go.
fn search(seen: &Grid, pic: &Grid, n: usize, cell: usize, wide: i32, start: &[Vec2]) -> Vec<Vec2> {
    let r = n / 24;
    let (low_a, low_b) = (blur(seen, n, r), blur(pic, n, r));
    // brightness without the slow changes of light, colours as they are
    let sharp = |g: &Grid, low: &Grid| -> Grid { g.iter().zip(low).map(|(p, l)| if p.w > 0.0 { vec3((p.x - l.x) * 1.3, (p.y - l.y) + 0.4 * p.y, (p.z - l.z) + 0.4 * p.z).extend(1.0) } else { Vec4::ZERO }).collect() };
    let (a, b) = (sharp(seen, &low_a), sharp(pic, &low_b));
    let g = n / cell;
    let w = (2 * REACH + 1) as usize;
    let costs: Vec<Option<Vec<f32>>> = (0..g * g)
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = ((i % g * cell + cell / 2) as i32, (i / g * cell + cell / 2) as i32);
            let mut points = vec![];
            for y in (cy - wide).max(0)..(cy + wide + 1).min(n as i32) {
                for x in (cx - wide).max(0)..(cx + wide + 1).min(n as i32) {
                    let p = a[y as usize * n + x as usize];
                    if p.w > 0.0 {
                        points.push((x, y, p.truncate()));
                    }
                }
            }
            if points.len() < (wide * wide * 6 / 10) as usize {
                return None;
            }
            // a plain place says nothing about where it belongs, and must not run away from what the
            // picture has there
            let mean = points.iter().map(|p| p.2).sum::<Vec3>() / points.len() as f32;
            let detail = points.iter().map(|p| p.2.distance_squared(mean)).sum::<f32>() / points.len() as f32;
            let trust = detail / (detail + 40.0);
            Some(
                (0..w * w)
                    .map(|k| {
                        let (dx, dy) = (start[i].x as i32 + k as i32 % w as i32 - REACH, start[i].y as i32 + k as i32 / w as i32 - REACH);
                        let sum: f32 = points
                            .iter()
                            .map(|(x, y, c)| {
                                let (u, v) = (x + dx, y + dy);
                                if u < 0 || v < 0 || u >= n as i32 || v >= n as i32 {
                                    return 900.0;
                                }
                                let q = b[v as usize * n + u as usize];
                                if q.w > 0.0 { q.truncate().distance_squared(*c).min(900.0) } else { 900.0 }
                            })
                            .sum();
                        sum / points.len() as f32 * trust
                    })
                    .collect(),
            )
        })
        .collect();
    let mut d = start.to_vec();
    for round in 0..12 {
        let old = d.clone();
        let pull = 3.0;
        d = (0..g * g)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % g) as i32, (i / g) as i32);
                let near: Vec<Vec2> = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().map(|(a, b)| (x + a, y + b)).filter(|(a, b)| *a >= 0 && *b >= 0 && *a < g as i32 && *b < g as i32).map(|(a, b)| old[b as usize * g + a as usize]).collect();
                let mean = near.iter().sum::<Vec2>() / near.len() as f32;
                let Some(c) = &costs[i] else { return mean };
                let of = |k: usize| start[i] + vec2((k % w) as f32 - REACH as f32, (k / w) as f32 - REACH as f32);
                let k = (0..w * w).min_by(|p, q| { let e = |k: usize| c[k] + if round == 0 { 0.4 } else { pull } * of(k).distance_squared(if round == 0 { start[i] } else { mean }); e(*p).total_cmp(&e(*q)) }).unwrap();
                of(k)
            })
            .collect();
    }
    // whole pixels to smooth ones
    for _ in 0..2 {
        let old = d.clone();
        d = (0..g * g)
            .map(|i| {
                let (x, y) = ((i % g) as i32, (i / g) as i32);
                let (mut s, mut k) = (old[i] * 2.0, 2.0);
                for (a, b) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    if x + a >= 0 && y + b >= 0 && x + a < g as i32 && y + b < g as i32 {
                        s += old[((y + b) * g as i32 + x + a) as usize];
                        k += 1.0;
                    }
                }
                s / k
            })
            .collect();
    }
    d
}

/// The textured model as a camera sees it, without light, `n` pixels wide and high.
pub fn look(texture: &RgbaImage, mesh: &RenderMesh, eye: &Eye, n: u32) -> RgbaImage {
    let v = view(mesh, texture, eye, n as usize);
    RgbaImage::from_fn(n, n, |x, y| { let c = v.seen[(y * n + x) as usize]; let p = from_lab(c.truncate()); image::Rgba([p[0], p[1], p[2], (c.w * 255.0) as u8]) })
}
/// How alike the finished model is, seen by a camera: silhouettes and colours as in [`Likeness`].
pub fn judge(texture: &RgbaImage, mesh: &RenderMesh, picture: &RgbaImage, eye: &Eye) -> Likeness {
    let v = view(mesh, texture, eye, N);
    let t = Target::new(picture, N);
    let (mut both, mut any) = (0.0f32, 0.0f32);
    let mut pairs = vec![];
    for (i, m) in t.mask.iter().enumerate() {
        let on = v.seen[i].w;
        both += on.min(*m);
        any += on.max(*m);
        if on > 0.0 && *m > 0.9 {
            pairs.push((v.seen[i].truncate(), t.lab[i]));
        }
    }
    let n = pairs.len().max(1) as f32;
    let light = (pairs.iter().map(|(a, b)| b.x - a.x).sum::<f32>() / n).clamp(-25.0, 25.0);
    let color = if pairs.is_empty() { 80.0 } else { pairs.iter().map(|(a, b)| vec3((b.x - a.x - light) * 0.7, b.y - a.y, b.z - a.z).length().min(80.0)).sum::<f32>() / n };
    let overlap = both / any.max(1.0);
    Likeness { overlap, color, score: score(overlap, color), eye: *eye }
}

/// One of the main colours of a texture, and what the picture has instead.
struct Swatch {
    from: Vec3,
    to: Vec3,
    /// 0..1, how sure
    sure: f32,
}
/// The main colours of what both show. The generator's colours are often far too strong, each in its own
/// way, so every one gets its own correction.
fn swatches(both: &[(Vec3, Vec3)]) -> Vec<Swatch> {
    // centres far from each other, then a few rounds of moving them to the middle of their colours
    let mean = both.iter().map(|p| p.0).sum::<Vec3>() / both.len() as f32;
    let near = |c: &[Vec3], p: Vec3| c.iter().enumerate().map(|(i, c)| (i, c.distance_squared(p))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let mut centers = vec![both.iter().map(|p| p.0).min_by(|a, b| a.distance_squared(mean).total_cmp(&b.distance_squared(mean))).unwrap()];
    while centers.len() < 14 {
        // the 99.5th percentile and not the farthest: single pixels are noise
        let mut far: Vec<(f32, Vec3)> = both.iter().map(|p| (near(&centers, p.0).1, p.0)).collect();
        far.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (d, c) = far[(far.len() - 1) * 995 / 1000];
        if d < 14.0 * 14.0 {
            break;
        }
        centers.push(c);
    }
    let mut groups: Vec<Vec<usize>> = vec![];
    for _ in 0..6 {
        groups = vec![vec![]; centers.len()];
        both.iter().enumerate().for_each(|(i, p)| groups[near(&centers, p.0).0].push(i));
        for (c, g) in centers.iter_mut().zip(&groups) {
            if !g.is_empty() {
                *c = g.iter().map(|i| both[*i].0).sum::<Vec3>() / g.len() as f32;
            }
        }
    }
    let part = |g: &[usize], k: f32, f: &dyn Fn(Vec3) -> f32| { let mut v: Vec<f32> = g.iter().map(|i| f(both[*i].1)).collect(); v.sort_by(f32::total_cmp); v[((v.len() - 1) as f32 * k) as usize] };
    centers
        .iter()
        .zip(&groups)
        .filter(|(_, g)| g.len() >= 12)
        .map(|(c, g)| {
            // colour from the middle; the brightness of a surface is that of its lit part
            let to = vec3(part(g, 0.62, &|p| p.x), part(g, 0.5, &|p| p.y), part(g, 0.5, &|p| p.z));
            let same = g.iter().filter(|i| { let p = both[**i].1; vec2(p.y - to.y, p.z - to.z).length() < 14.0 && (p.x - to.x).abs() < 30.0 }).count() as f32 / g.len() as f32;
            Swatch { from: *c, to, sure: smooth(0.25, 0.6, same) * (g.len() as f32 / (g.len() as f32 + 60.0)) }
        })
        .collect()
}
/// Make the colours of a texture agree with the picture, also where the picture shows nothing. Returns by
/// how much (Lab distance) they changed.
pub fn settle(texture: &mut RgbaImage, mesh: &RenderMesh, picture: &RgbaImage, eye: &Eye) -> f32 {
    let v = view(mesh, texture, eye, N);
    let pic = shrink(picture, N);
    let both: Vec<(Vec3, Vec3)> = v.seen.iter().zip(&pic).filter(|(a, b)| a.w > 0.0 && b.w > 0.0).map(|(a, b)| (a.truncate(), b.truncate())).collect();
    if both.len() < 100 {
        return 0.0;
    }
    let all = swatches(&both);
    let total = all.iter().map(|s| s.sure).sum::<f32>();
    if total < 0.05 {
        return 0.0;
    }
    // for colours that the picture does not show: the usual change
    let usual = all.iter().map(|s| (s.to - s.from) * s.sure).sum::<Vec3>() / total;
    let chroma = |c: Vec3| vec2(c.y, c.z).length();
    let paler = (all.iter().map(|s| chroma(s.to) * s.sure).sum::<f32>() / all.iter().map(|s| chroma(s.from) * s.sure).sum::<f32>().max(1.0)).clamp(0.5, 1.4);
    let change = |c: Vec3| -> Vec3 {
        let (mut sum, mut k) = (Vec3::ZERO, 0.0);
        for s in &all {
            let w = s.sure * (-c.distance_squared(s.from) / (2.0 * 13.0 * 13.0)).exp();
            sum += (s.to - s.from) * w;
            k += w;
        }
        let other = vec3(usual.x * 0.5, c.y * (paler - 1.0), c.z * (paler - 1.0));
        let d = (sum + other * 0.02) / (k + 0.02);
        vec3(d.x.clamp(-30.0, 30.0), d.y, d.z).clamp_length_max(60.0)
    };
    // colours repeat, so work on a table of 32 x 32 x 32 and mix between its places
    const S: usize = 33;
    let table: Vec<Vec3> = (0..S * S * S).into_par_iter().map(|i| { let of = |v: usize| (v * 8).min(255) as u8; let c = to_lab([of(i % S), of(i / S % S), of(i / S / S), 255]); change(c) }).collect();
    let moved: f32 = both.iter().map(|p| change(p.0).length()).sum::<f32>() / both.len() as f32;
    texture.par_chunks_exact_mut(4).for_each(|p| {
        let f: [f32; 3] = std::array::from_fn(|k| p[k] as f32 / 8.0);
        let mut d = Vec3::ZERO;
        for corner in 0..8usize {
            let (mut at, mut w) = (0, 1.0);
            for (k, step) in [1, S, S * S].into_iter().enumerate() {
                let up = corner >> k & 1;
                at += (f[k] as usize + up).min(S - 1) * step;
                w *= if up == 1 { f[k].fract() } else { 1.0 - f[k].fract() };
            }
            d += table[at] * w;
        }
        let c = to_lab([p[0], p[1], p[2], 255]);
        p[..3].copy_from_slice(&from_lab(c + d));
    });
    moved
}

/// What was painted so far, pixel by pixel. Several pictures share it: where two show the same place in the
/// same way their colours blend over a wide band, where they do not agree one of them wins.
#[derive(Clone, Debug, Default)]
pub struct Painted {
    /// how sure the pictures are, against the colour that was there before
    weight: Vec<f32>,
    /// the texture before the first picture
    base: Vec<Vec3>,
    /// the colours of all pictures (L, a, b) times their share, and the sum of the shares
    sum: Vec<Vec4>,
    /// where the texture is right and a picture shows something else: nothing from around may colour it
    own: Vec<f32>,
}
impl Painted {
    /// Part of the used texture that comes from pictures.
    pub fn share(&self, layout: &Layout) -> f32 {
        let used = layout.tri.iter().filter(|t| **t != u32::MAX).count().max(1);
        self.weight.iter().filter(|w| **w > 0.5).count() as f32 / used as f32
    }
    /// The pictures over what was there before. What no picture shows takes on the tone of what is beside it on
    /// the model, so that no border is seen. Only between like colours: what makes red darker turns grey blue.
    fn colors(&self, layout: &Layout) -> Vec<Option<Vec3>> {
        let m = layout.mesh;
        let drawn = |i: usize| self.sum[i].truncate() / self.sum[i].w;
        // points at one place are one, whatever piece of the texture they belong to
        let mut place: HashMap<[u32; 3], usize> = HashMap::new();
        let id: Vec<usize> = m.positions.iter().map(|p| { let n = place.len(); *place.entry(p.to_array().map(|x| (x + 0.0).to_bits())).or_insert(n) }).collect();
        let mut tone = vec![Vec4::ZERO; place.len()];
        let mut from = vec![Vec2::ZERO; place.len()];
        let hue = |c: Vec3| vec2(c.y, c.z);
        let mut all = vec![0f32; place.len()];
        for i in 0..self.weight.len() {
            let Some(t) = layout.texel(i, Vec2::ZERO) else { continue };
            let d = if self.sum[i].w > 0.0 { (drawn(i) - self.base[i]).extend(1.0) * self.weight[i] } else { Vec4::ZERO };
            for (v, w) in m.indices[t.tri as usize].iter().zip(t.weights.to_array()) {
                tone[id[*v as usize]] += d * w.max(0.0);
                from[id[*v as usize]] += hue(self.base[i]) * d.w * w.max(0.0);
                all[id[*v as usize]] += w.max(0.0);
            }
        }
        let mut near: Vec<Vec<(usize, f32)>> = vec![vec![]; place.len()];
        for t in m.indices.iter() {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let l = m.positions[a as usize].distance(m.positions[b as usize]);
                near[id[a as usize]].push((id[b as usize], l));
                near[id[b as usize]].push((id[a as usize], l));
            }
        }
        let known: Vec<bool> = tone.iter().zip(&all).map(|(t, a)| t.w > a * 0.5 && *a > 0.0).collect();
        // the change, the colour that it changes, and the way to the next known point
        type Tone = Option<(Vec3, Vec2, f32)>;
        let mut tone: Vec<Tone> = tone.iter().zip(&from).zip(&known).map(|((t, c), k)| k.then(|| (t.truncate() / t.w, *c / t.w, 0.0))).collect();
        let mean = |v: usize, tone: &[Tone]| {
            let (sum, c, n, way) = near[v].iter().filter_map(|(o, l)| tone[*o].map(|(t, c, w)| (t, c, w + l))).fold((Vec3::ZERO, Vec2::ZERO, 0.0, f32::MAX), |s, (t, c, w)| (s.0 + t, s.1 + c, s.2 + 1.0, s.3.min(w)));
            (n > 0.0).then(|| (sum / n, c / n, way))
        };
        loop {
            let new: Vec<_> = (0..tone.len()).into_par_iter().filter(|v| tone[*v].is_none()).filter_map(|v| Some((v, mean(v, &tone)?))).collect();
            if new.is_empty() {
                break;
            }
            new.into_iter().for_each(|(v, t)| tone[v] = Some(t));
        }
        for _ in 0..12 {
            tone = (0..tone.len()).into_par_iter().map(|v| { let (t, c, way) = tone[v]?; let m = mean(v, &tone).unwrap_or((t, c, way)); Some((t.lerp(m.0, 0.7), c.lerp(m.1, 0.7), way)) }).collect();
        }
        let size = m.bounds.size().length().max(1e-9);
        let tone: Vec<(Vec3, Vec2)> = tone.into_iter().map(|t| t.map_or((Vec3::ZERO, Vec2::ZERO), |(t, c, way)| (t * (-way / (size * 0.15)).exp(), c))).collect();
        (0..self.weight.len())
            .into_par_iter()
            .map(|i| {
                let t = layout.texel(i, Vec2::ZERO)?;
                let (near, c) = m.indices[t.tri as usize].iter().zip(t.weights.to_array()).map(|(v, w)| (tone[id[*v as usize]], w)).fold((Vec3::ZERO, Vec2::ZERO), |s, ((t, c), w)| (s.0 + t * w, s.1 + c * w));
                let alike = 1.0 - smooth(14.0, 30.0, hue(self.base[i]).distance(c));
                let old = self.base[i] + near.clamp(Vec3::splat(-25.0), Vec3::splat(25.0)) * (1.0 - self.own[i]) * alike;
                Some(if self.sum[i].w > 0.0 { old.lerp(drawn(i), self.weight[i]) } else { old })
            })
            .collect()
    }
}
/// How far each pixel is from where its surface ends or goes behind another one, in pixels up to `most`.
pub(crate) fn inside(v: &View, jump: f32, most: f32) -> Vec<f32> {
    let n = v.n;
    let there = |x: i32, y: i32| (x >= 0 && y >= 0 && x < n as i32 && y < n as i32).then(|| y as usize * n + x as usize).filter(|j| v.id[*j] != u32::MAX);
    let mut d: Vec<f32> = (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as i32, (i / n) as i32);
            let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|(a, b)| there(x + a, y + b).is_some_and(|j| v.depth[j] > v.depth[i] - jump));
            if v.id[i] != u32::MAX && beside { most } else { 0.0 }
        })
        .collect();
    let mut pass = |order: &mut dyn Iterator<Item = usize>, s: i32| {
        for i in order {
            let (x, y) = ((i % n) as i32, (i / n) as i32);
            for (a, b, l) in [(-s, 0, 1.0), (0, -s, 1.0), (-s, -s, 1.414), (s, -s, 1.414)] {
                if let Some(j) = there(x + a, y + b).filter(|j| (v.depth[*j] - v.depth[i]).abs() < jump) {
                    d[i] = d[i].min(d[j] + l);
                }
            }
        }
    };
    for _ in 0..2 {
        pass(&mut (0..n * n), 1);
        pass(&mut (0..n * n).rev(), -1);
    }
    d
}
/// The least or the most of what is around each pixel.
fn around(a: &[f32], n: usize, r: usize, of: fn(f32, f32) -> f32) -> Vec<f32> {
    let along = |a: &[f32], step: usize| -> Vec<f32> {
        (0..n * n).into_par_iter().with_min_len(256).map(|i| {
            let k = i / step % n;
            (k.saturating_sub(r)..=(k + r).min(n - 1)).map(|m| a[i - k * step + m * step]).fold(a[i], of)
        }).collect()
    };
    along(&along(a, 1), n)
}
/// What other things lie around a place in the view, before or behind it: how far away, and a pixel on them.
fn beside(v: &View, own: usize, jump: f32) -> impl Iterator<Item = (f32, usize)> + '_ {
    const AWAY: [i32; 8] = [3, 6, 10, 15, 21, 28, 36, 44];
    let n = v.n as i32;
    let (x, y) = (own as i32 % n, own as i32 / n);
    let at = move |x: i32, y: i32| (x >= 0 && y >= 0 && x < n && y < n).then_some((y * n + x) as usize).filter(|j| v.id[*j] != u32::MAX && (v.depth[*j] - v.depth[own]).abs() > jump);
    [(10, 0), (-10, 0), (0, 10), (0, -10), (7, 7), (7, -7), (-7, 7), (-7, -7)].into_iter().filter_map(move |(a, b)| {
        AWAY.iter().find_map(|l| {
            let j = at(x + a * l / 10, y + b * l / 10)?;
            // a little further, where the edge no longer mixes in
            Some((*l as f32, at(x + a * (l + 5) / 10, y + b * (l + 5) / 10).unwrap_or(j)))
        })
    })
}
/// The generator leaves crumbs of one colour in another: orange dashes on iron. A few pixels that are much more or
/// less colourful than everything around them take the colour from around.
fn spots(base: &mut [Vec3], used: &[bool], size: usize) {
    const R: usize = 8;
    let near = |i: usize, step: usize| { let (x, y) = (i % size, i / size); (y.saturating_sub(R)..(y + R + 1).min(size)).step_by(step).flat_map(move |v| (x.saturating_sub(R)..(x + R + 1).min(size)).step_by(step).map(move |u| v * size + u)).filter(|j| used[*j]) };
    let new: Vec<(usize, Vec3)> = (0..size * size)
        .into_par_iter()
        .filter(|i| used[*i])
        .filter_map(|i| {
            let hue = |j: usize| vec2(base[j].y, base[j].z);
            let (sum, n) = near(i, 4).fold((Vec2::ZERO, 0.0), |s, j| (s.0 + hue(j), s.1 + 1.0));
            if n < 6.0 || hue(i).distance(sum / n) < 10.0 {
                return None;
            }
            let mut all: Vec<Vec3> = near(i, 2).map(|j| base[j]).collect();
            let half = all.len() / 2;
            let middle = Vec3::from_array(std::array::from_fn(|k| { all.sort_by(|a, b| a[k].total_cmp(&b[k])); all[half][k] }));
            (hue(i).distance(vec2(middle.y, middle.z)) > 16.0).then_some((i, middle))
        })
        .collect();
    new.into_iter().for_each(|(i, c)| base[i] = c);
}
/// Paint the picture onto the parts of the model that it shows. `keep`: 1 takes only details and keeps
/// the brightness of the texture, 0 takes the picture as it is; where another picture was painted before, its
/// tone is kept. `counts`: against the other pictures; with 8
/// against 1 a picture still gives half where it sees a place at 45 degrees and the other one from the front.
#[allow(clippy::too_many_arguments)]
pub fn project(texture: &mut RgbaImage, mesh: &RenderMesh, layout: &Layout, picture: &RgbaImage, eye: &Eye, keep: f32, counts: f32, done: &mut Painted) {
    let size = layout.size as usize;
    if done.base.is_empty() {
        done.weight = vec![0.0; size * size];
        done.sum = vec![Vec4::ZERO; size * size];
        done.own = vec![0.0; size * size];
        done.base = (0..size * size).into_par_iter().map(|i| to_lab(texture.get_pixel((i % size) as u32, (size - 1 - i / size) as u32).0)).collect();
        spots(&mut done.base, &(0..size * size).into_par_iter().map(|i| layout.tri[i] != u32::MAX).collect::<Vec<_>>(), size);
    }
    let v = view(mesh, texture, eye, N * 3);
    let small = view(mesh, texture, eye, N);
    let pic = shrink(picture, N);
    let later = done.weight.iter().any(|w| *w > 0.5);
    let shift = displacement(&small.seen, &pic, later);
    let (low_view, low_pic) = (blur(&small.seen, N, N / 10), blur(&pic, N, N / 10));
    let (fine_view, fine_pic) = (blur(&small.seen, N, N / 80), blur(&pic, N, N / 80));
    let g = N / FINE;
    let shift: Grid = shift.iter().map(|d| (*d / N as f32).extend(0.0).extend(1.0)).collect();
    // not over the edge of things: there the picture shows something else
    let n = v.n;
    let jump = mesh.bounds.size().length() * 0.02;
    let far = inside(&v, jump, 24.0);
    let calm: Grid = far.into_iter().map(|d| vec4(smooth(1.0, 6.0, d), smooth(0.0, 24.0, d), smooth(8.0, 24.0, d), 1.0)).collect();
    let hue = |c: Vec3| vec2(c.y, c.z);
    let d_at = |q: Vec2| at(&shift, g, q.x, q.y);
    let other = |own: Vec3, c: Vec3| smooth(16.0, 30.0, hue(own - c).length() + 0.3 * (own.x - c.x).abs());
    // where the model's own colour is like the one in the picture
    let same: Vec<bool> = (0..n * n)
        .into_par_iter()
        .map(|j| {
            let (q, c) = (vec2((j % n) as f32 + 0.5, (j / n) as f32 + 0.5) / n as f32, v.seen[j]);
            let d = at(&fine_pic, N, q.x + d_at(q).x, q.y + d_at(q).y) - c;
            v.id[j] != u32::MAX && d.w.abs() < 0.5 && vec2(d.y, d.z).length() < 14.0 && d.x.abs() < 32.0
        })
        .collect();
    // the generator is wrong too, in patches: its colour counts against the picture only where the same colour
    // is right a little further on the same surface
    let trust = |j: usize| {
        let (x, y, c) = ((j % n) as f32, (j / n) as f32, v.seen[j]);
        let good = (0..48).filter(|k| {
            let (a, l) = ((k % 12) as f32 * 0.5236, [6.0, 12.0, 20.0, 30.0][k / 12]);
            let (u, w) = ((x + a.cos() * l).round(), (y + a.sin() * l).round());
            if u < 0.0 || w < 0.0 || u >= n as f32 || w >= n as f32 {
                return false;
            }
            let i = w as usize * n + u as usize;
            let d = v.seen[i] - c;
            same[i] && (v.depth[i] - v.depth[j]).abs() < jump * 2.0 && vec2(d.y, d.z).length() < 10.0 && d.x.abs() < 18.0
        });
        smooth(3.0, 9.0, good.count() as f32)
    };
    let pw = picture.width() as f32;
    // the thing is wider than in the picture, or lies elsewhere: the picture shows what is beside it. Only whole
    // areas count, not single points
    let beyond: Vec<f32> = if later { vec![] } else {
        let lone: Vec<f32> = (0..n * n).into_par_iter().with_min_len(256).map(|j| {
            if v.id[j] == u32::MAX {
                return 0.0;
            }
            let q = |k: usize| vec2((k % n) as f32 + 0.5, (k / n) as f32 + 0.5) / n as f32;
            let p = q(j) + d_at(q(j)).truncate().truncate();
            let c = sample(picture, p.x * pw - 0.5, p.y * pw - 0.5);
            if c[3] < 250 {
                return 0.0;
            }
            let (c, own) = (to_lab(c.0), v.seen[j].truncate());
            if other(own, c) <= 0.0 {
                return 0.0;
            }
            beside(&v, j, jump * 0.5).map(|(away, k)| {
                let d = c - at(&fine_pic, N, q(k).x + d_at(q(k)).x, q(k).y + d_at(q(k)).y).truncate();
                (1.0 - smooth(26.0, 46.0, away)) * smooth(14.0, 24.0, hue(own - v.seen[k].truncate()).length()) * (1.0 - smooth(9.0, 18.0, hue(d).length() + 0.2 * d.x.abs()))
            }).fold(0.0, f32::max)
        }).collect();
        around(&around(&lone, n, 2, f32::min), n, 3, f32::max)
    };
    let beyond: Grid = beyond.into_iter().map(Vec4::splat).collect();
    let to_eye = eye.position();
    struct Dot {
        color: Vec3,
        /// what is missing to the tone of the pictures before
        tone: Vec2,
        sure: f32,
        share: f32,
        /// by how much this picture takes the place of the ones before
        alone: f32,
        /// how sure the model's own colour is the right one
        own: f32,
    }
    let out: Vec<Option<Dot>> = (0..size * size)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let t = layout.texel(i, Vec2::ZERO)?;
            let facing = t.normal.dot((to_eye - t.position).normalize());
            let mut w = smooth(0.18, 0.55, facing);
            if w <= 0.0 {
                return None;
            }
            let q = eye.project(t.position);
            if !(q.x > 0.0 && q.y > 0.0 && q.x < 1.0 && q.y < 1.0) {
                return None;
            }
            let j = (q.y * n as f32) as usize * n + (q.x * n as f32) as usize;
            if q.z > v.depth[j] + jump * 0.5 / facing.max(0.2) {
                return None;
            }
            let calm = at(&calm, n, q.x, q.y);
            w *= calm.x;
            let d = d_at(q.truncate());
            let (x, y) = (q.x + d.x, q.y + d.y);
            let c = sample(picture, x * pw - 0.5, y * pw - 0.5);
            if c[3] < 250 {
                return None;
            }
            let (lv, lp) = (at(&low_view, N, q.x, q.y), at(&low_pic, N, x, y));
            // another colour altogether: the shapes do not match here
            w *= 1.0 - smooth(28.0, 48.0, vec2(lv.y - lp.y, lv.z - lp.z).length() + 0.4 * (lv.x - lp.x).abs());
            let share = facing.powi(6) * (0.02 + calm.y) * counts;
            // two pictures that do not agree are never mixed: the one that looks straight at the place wins, the
            // later one only when it is much better placed, or there is a second eye beside the first. Beside the
            // edge of a thing the picture is off by a little, and later ones may show the subject in another
            // pose: there the colours of the model itself win
            let here = at(&fine_view, N, q.x, q.y);
            let d = here - at(&fine_pic, N, x, y);
            let differs = vec2(d.y, d.z).length() + 0.6 * d.x.abs();
            let before = done.weight[i];
            let better = smooth(1.5, 2.5, share / done.sum[i].w.max(1e-6));
            let c = to_lab(c.0);
            // (what is nearly black on the model is a gap that the light did not reach)
            let own = if later {
                smooth(30.0, 50.0, differs)
            } else {
                // point by point: a rim of a few pixels is lost in soft colours
                let other = other(done.base[i], c) * smooth(25.0, 40.0, here.x);
                let beyond = if other > 0.0 { at(&beyond, n, q.x, q.y).x } else { 0.0 };
                other * beyond.max(1.0 - calm.z)
            };
            let own = if own > 0.0 { own * trust(j) } else { 0.0 };
            w *= 1.0 - (before * smooth(16.0, 34.0, differs) * (1.0 - better)).max((1.0 - before) * own);
            let color = vec3(c.x + (lv.x - lp.x).clamp(-16.0, 16.0) * (keep + (0.8 - keep) * before), c.y, c.z);
            let own = own * (1.0 - before);
            if w <= 0.0 && own <= 0.0 {
                return None;
            }
            Some(Dot {
                own,
                alone: if w > 0.0 { before * smooth(12.0, 24.0, differs) * better } else { 0.0 },
                color,
                tone: vec2(lv.y - lp.y, lv.z - lp.z).clamp(Vec2::splat(-16.0), Vec2::splat(16.0)) * 0.8,
                sure: w,
                share: share * w,
            })
        })
        .collect();
    // pictures of one thing differ in tone: the later ones are bent to the ones before
    let (tone, n) = out.iter().zip(&done.weight).filter_map(|(o, before)| o.as_ref().map(|o| (o.tone, o.sure * before))).fold((Vec2::ZERO, 0.0), |s, (t, w)| (s.0 + t * w, s.1 + w));
    let tone = if n > 100.0 { tone / n } else { Vec2::ZERO };
    for (i, o) in out.iter().enumerate() {
        if let Some(o) = o {
            done.own[i] = done.own[i].max(o.own);
            if o.sure <= 0.0 {
                continue;
            }
            let t = tone.lerp(o.tone, done.weight[i]);
            done.sum[i] *= 1.0 - o.alone;
            done.sum[i] += (o.color + vec3(0.0, t.x, t.y)).extend(1.0) * o.share;
            done.weight[i] = done.weight[i].max(o.sure);
        }
    }
    let mut px: Vec<Vec4> = done.colors(layout).into_par_iter().map(|c| c.map_or(Vec4::ZERO, |c| { let c = from_lab(c); vec4(c[0] as f32, c[1] as f32, c[2] as f32, 1.0) })).collect();
    // the gaps between the pieces take the new colours too, or the old ones shine through at seams
    genga_geo::bake::spread(&mut px, size);
    for (i, p) in px.iter().enumerate().filter(|(_, p)| p.max_element() > 0.0) {
        texture.get_pixel_mut((i % size) as u32, (size - 1 - i / size) as u32).0[..3].copy_from_slice(&[p.x, p.y, p.z].map(|c| c.round() as u8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::likeness::tests::photo;
    use genga_core::Primitive;

    /// Each colour has its own fault: strong red and dirty white, the black is right.
    #[test]
    fn every_color_gets_its_own_correction() {
        let l = |c: [u8; 3]| to_lab([c[0], c[1], c[2], 255]);
        let pairs: Vec<(Vec3, Vec3)> = (0..3000).map(|i| match i % 3 { 0 => (l([225, 8, 0]), l([180, 66, 48])), 1 => (l([200, 200, 150]), l([240, 240, 238])), _ => (l([10, 10, 10]), l([12, 12, 14])) }).map(|(a, b)| (a, b - vec3((a.x * 7.0) % 9.0, 0.0, 0.0))).collect();
        let s = swatches(&pairs);
        assert!(s.len() == 3 && s.iter().all(|s| s.sure > 0.9));
        let red = s.iter().find(|s| s.from.y > 40.0).unwrap();
        assert!(red.to.distance(l([180, 66, 48])) < 9.0, "{:?}", red.to);
    }

    fn ball() -> RenderMesh {
        let mut m = Primitive::IcoSphere { subdivisions: 6, radius: 1.0 }.build();
        let t = genga_geo::topo::Topo::new(&m);
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        genga_geo::uv::project_smart(&t, &mut uv, None, 1.1, Vec3::ONE);
        genga_geo::uv::pack(&t, &mut uv, None, &Default::default());
        drop(t);
        genga_geo::uv::set_uv(&mut m, None, uv);
        m.set_smooth(true);
        RenderMesh::from_mesh(&m)
    }

    /// Two pictures of one brown ball, the one from the side is redder, and nobody sees its back: no border anywhere.
    #[test]
    fn pictures_blend() {
        let r = ball();
        let photo_of = |c: Vec3, a: f32| photo(&Shape { pos: r.positions.to_vec(), tri: r.indices.to_vec(), color: vec![c; r.indices.len()] }, a, 0.0, 25.0, 512);
        let mut tex = RgbaImage::from_pixel(512, 512, image::Rgba([120, 110, 60, 255]));
        let layout = Layout::new(&r, 512);
        let mut done = Painted::default();
        for (c, a) in [(vec3(0.25, 0.12, 0.05), 0.0), (vec3(0.33, 0.1, 0.05), 90.0)] {
            let (pic, eye) = photo_of(c, a);
            project(&mut tex, &r, &layout, &pic, &eye, 0.8, 1.0, &mut done);
        }
        // around the ball, every 4 degrees
        let mut ring = vec![vec![]; 90];
        for i in 0..512 * 512 {
            let Some(t) = layout.texel(i, Vec2::ZERO).filter(|t| t.position.z.abs() < 0.05) else { continue };
            let k = (t.position.y.atan2(t.position.x).to_degrees() + 360.0) as usize / 4 % 90;
            ring[k].push(to_lab(tex.get_pixel((i % 512) as u32, 511 - (i / 512) as u32).0));
        }
        let ring: Vec<Vec3> = ring.iter().map(|v| v.iter().sum::<Vec3>() / v.len() as f32).collect();
        let step = (0..90).map(|k| ring[k].distance(ring[(k + 1) % 90])).fold(0.0, f32::max);
        assert!(step < 4.0, "{step}: {ring:?}");
    }

    /// Red in front becomes nearly grey as in the picture, but the grey behind it is no red and stays grey.
    #[test]
    fn grey_stays_grey() {
        let r = ball();
        let layout = Layout::new(&r, 512);
        let mut tex = RgbaImage::from_pixel(512, 512, image::Rgba([150, 80, 60, 255]));
        let behind: Vec<usize> = (0..512 * 512).filter(|i| layout.texel(*i, Vec2::ZERO).is_some_and(|t| t.position.y > 0.1)).collect();
        let place = |i: usize| ((i % 512) as u32, 511 - (i / 512) as u32);
        behind.iter().for_each(|i| { let (x, y) = place(*i); tex.put_pixel(x, y, image::Rgba([140, 140, 140, 255])) });
        let (pic, eye) = photo(&Shape { pos: r.positions.to_vec(), tri: r.indices.to_vec(), color: vec![vec3(0.15, 0.125, 0.11); r.indices.len()] }, 0.0, 0.0, 25.0, 512);
        let mut done = Painted::default();
        project(&mut tex, &r, &layout, &pic, &eye, 1.0, 1.0, &mut done);
        assert!(done.share(&layout) > 0.2);
        // (a few pixels at the border go with what is around them)
        let off: Vec<(f32, f32)> = behind.iter().filter_map(|i| { let (x, y) = place(*i); let c = to_lab(tex.get_pixel(x, y).0); let k = vec2(c.y, c.z).length(); (k > 6.0).then(|| (layout.texel(*i, Vec2::ZERO).unwrap().position.y, k)) }).collect();
        assert!((off.len() as f32) < 0.01 * behind.len() as f32 && off.iter().all(|x| x.0 < 0.2), "{} of {}, up to y {:?}", off.len(), behind.len(), off.iter().map(|x| x.0).fold(0.0, f32::max));
    }

    /// A ball with a flat UV map; the photo shows a dark ring in front that the texture lacks.
    #[test]
    fn details_come_back() {
        let r = ball();
        let ring = |p: Vec3| p.y < 0.0 && (0.3..0.45).contains(&vec2(p.x - 0.1, p.z).length());
        let color = r.indices.iter().map(|t| { let c = t.iter().map(|v| r.positions[*v as usize]).sum::<Vec3>() / 3.0; if ring(c.normalize()) { vec3(0.02, 0.02, 0.02) } else { vec3(0.6, 0.3, 0.1) } }).collect();
        let s = Shape { pos: r.positions.to_vec(), tri: r.indices.to_vec(), color };
        let (pic, eye) = photo(&s, 0.0, 0.0, 25.0, 1024);
        let base = color::linear_to_srgb8([0.3, 0.15, 0.05]);
        let mut tex = RgbaImage::from_pixel(512, 512, image::Rgba([base[0], base[1], base[2], 255]));
        let changed = settle(&mut tex, &r, &pic, &eye);
        assert!(changed > 5.0, "{changed}");
        let layout = Layout::new(&r, 512);
        let mut done = Painted::default();
        project(&mut tex, &r, &layout, &pic, &eye, 1.0, 1.0, &mut done);
        let (mut right, mut all, mut back) = (0, 0, 0);
        for i in 0..512 * 512 {
            let Some(t) = layout.texel(i, Vec2::ZERO) else { continue };
            let (p, c) = (t.position.normalize(), tex.get_pixel((i % 512) as u32, 511 - (i / 512) as u32));
            let dark = to_lab(c.0).x < 35.0;
            if p.y < -0.7 {
                let k = vec2(p.x - 0.1, p.z).length();
                if (k - 0.3).abs() > 0.03 && (k - 0.45).abs() > 0.03 {
                    all += 1;
                    right += (dark == ring(p)) as i32;
                }
            } else if p.y > 0.1 {
                back += dark as i32;
            }
        }
        assert!(right as f32 / all as f32 > 0.97 && back == 0, "{right} of {all}, {back}");
        assert!((0.2..0.5).contains(&done.share(&layout)), "{}", done.share(&layout));
    }
}
