//! What a photo tells about its camera and its light: straight edges run to vanishing points, the
//! ground gets nearer downwards, and surfaces that face the light are brighter.
//!
//! Camera axes as everywhere: x right, y up, looks along -z. World: Z up; the camera looks roughly
//! along +Y.

use crate::{models, net::Net, people::sample, solve};
use image::RgbImage;
use genga_core::*;
use rayon::prelude::*;
use std::f32::consts::PI;

/// A straight edge in a picture, pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub a: Vec2,
    pub b: Vec2,
}
impl Line {
    pub fn length(&self) -> f32 {
        self.a.distance(self.b)
    }
}

/// The straight edges of a picture, the longest first.
pub fn lines(img: &RgbImage) -> Vec<Line> {
    let k = (img.width().max(img.height()) as f32 / 1024.0).max(1.0);
    let (w, h) = ((img.width() as f32 / k) as usize, (img.height() as f32 / k) as usize);
    if w < 16 || h < 16 {
        return vec![];
    }
    let g: Vec<f32> = sample(img, [h, w], |p| p * k, 1.0 / k, [0.0; 3]).iter().map(|c| c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11).collect();
    // a light blur against the staircase of the pixels
    let blur = |v: &[f32], step: usize, at: &dyn Fn(usize) -> (usize, usize)| -> Vec<f32> { (0..v.len()).map(|i| { let (x, n) = at(i); let l = if x > 0 { v[i - step] } else { v[i] }; let r = if x + 1 < n { v[i + step] } else { v[i] }; (l + 2.0 * v[i] + r) / 4.0 }).collect() };
    let g = blur(&g, 1, &|i| (i % w, w));
    let g = blur(&g, w, &|i| (i / w, h));
    let mut slope = vec![Vec2::ZERO; w * h];
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let i = y * w + x;
            let (a, b, c, d) = (g[i], g[i + 1], g[i + w], g[i + w + 1]);
            slope[i] = vec2(b + d - a - c, c + d - a - b) / 2.0;
        }
    }
    let least = 5.0;
    let mut order: Vec<u32> = (0..(w * h) as u32).filter(|i| slope[*i as usize].length() > least).collect();
    order.sort_by(|a, b| slope[*b as usize].length_squared().total_cmp(&slope[*a as usize].length_squared()));
    let mut used = vec![false; w * h];
    let near = (22.5f32).to_radians().cos();
    let shortest = 0.022 * (w as f32).hypot(h as f32);
    let mut out = vec![];
    let mut region: Vec<u32> = vec![];
    for seed in order {
        if used[seed as usize] {
            continue;
        }
        region.clear();
        region.push(seed);
        used[seed as usize] = true;
        let mut sum = slope[seed as usize].normalize();
        let mut i = 0;
        while i < region.len() {
            let c = region[i] as usize;
            let (x, y) = ((c % w) as i32, (c / w) as i32);
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 { continue }
                let n = ny as usize * w + nx as usize;
                let s = slope[n];
                if !used[n] && s.length() > least && s.normalize().dot(sum.normalize()) > near {
                    used[n] = true;
                    sum += s.normalize();
                    region.push(n as u32);
                }
            }
            i += 1;
        }
        if (region.len() as f32) < shortest {
            continue;
        }
        let place = |i: u32| vec2((i as usize % w) as f32 + 1.0, (i as usize / w) as f32 + 1.0);
        let mass: f32 = region.iter().map(|i| slope[*i as usize].length()).sum();
        let c = region.iter().map(|i| place(*i) * slope[*i as usize].length()).sum::<Vec2>() / mass;
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for i in &region {
            let (d, m) = (place(*i) - c, slope[*i as usize].length());
            xx += d.x * d.x * m;
            xy += d.x * d.y * m;
            yy += d.y * d.y * m;
        }
        let along = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
        let (mut lo, mut hi, mut wide) = (0f32, 0f32, 0f32);
        for i in &region {
            let d = place(*i) - c;
            (lo, hi) = (lo.min(d.dot(along)), hi.max(d.dot(along)));
            wide += d.perp_dot(along).powi(2) * slope[*i as usize].length();
        }
        let wide = (wide / mass).sqrt();
        // thin, and filled over its length
        if hi - lo > shortest && wide < 1.6f32.max((hi - lo) * 0.012) && region.len() as f32 > 0.8 * (hi - lo) {
            out.push(Line { a: (c + along * lo) * k, b: (c + along * hi) * k });
        }
    }
    out.sort_by(|a, b| b.length().total_cmp(&a.length()));
    out.truncate(400);
    out
}

/// Where a camera points and how long its lens is.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// camera axes -> world
    pub turn: Quat,
    /// pixels
    pub focal: f32,
    /// 0..1
    pub sure: f32,
    /// the lens follows from the picture, not from habit
    pub lens_found: bool,
}
impl View {
    /// Looks down by, radians.
    pub fn tilt(&self) -> f32 {
        -(self.turn * Vec3::NEG_Z).z.clamp(-1.0, 1.0).asin()
    }
    /// Tipped to the side, radians; positive = the camera's right side is higher.
    pub fn roll(&self) -> f32 {
        let right = self.turn * Vec3::X;
        let level = (self.turn * Vec3::NEG_Z).cross(Vec3::Z).normalize_or(Vec3::X);
        right.cross(level).dot(self.turn * Vec3::NEG_Z).atan2(right.dot(level))
    }
    /// World direction of a pixel.
    pub fn ray(&self, p: Vec2, size: Vec2) -> Vec3 {
        let q = (p - size / 2.0) / self.focal;
        self.turn * vec3(q.x, -q.y, -1.0)
    }
    /// The pixel of a world direction, if it is in front.
    pub fn pixel(&self, d: Vec3, size: Vec2) -> Option<Vec2> {
        let c = self.turn.inverse() * d;
        (c.z < -1e-5).then(|| size / 2.0 + vec2(c.x, -c.y) * (self.focal / -c.z))
    }
}
/// What somebody already knows about the picture.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// pixels
    pub focal: Option<f32>,
    /// edges, and along which world axis they run (0..3), if known
    pub lines: Vec<(Line, Option<usize>)>,
    /// the horizon goes through these pixels
    pub horizon: Option<[Vec2; 2]>,
}

/// A line in units of the focal length around the middle of the picture, y up.
#[derive(Clone, Copy)]
struct Edge {
    mid: Vec2,
    along: Vec2,
    weight: f32,
    axis: Option<usize>,
}
/// Sine of the angle between an edge and the way to the vanishing point of a direction.
fn off(e: &Edge, focal: f32, d: Vec3) -> f32 {
    let to = vec2(d.x * focal + e.mid.x * d.z, d.y * focal + e.mid.y * d.z);
    to.perp_dot(e.along).abs() / to.length().max(1e-6)
}
const NEAR: f32 = 0.035;
fn score(edges: &[Edge], focal: f32, axes: &[Vec3; 3]) -> f32 {
    edges.iter().map(|e| {
        let o = match e.axis { Some(a) => off(e, focal, axes[a]), None => axes.iter().map(|a| off(e, focal, *a)).fold(1.0, f32::min) };
        e.weight * (1.0 - (o / NEAR).powi(2)).max(0.0)
    }).sum()
}

/// The camera from the edges of a world of right angles. `None` when there are too few of them.
pub fn from_lines(found: &[Line], known: &Known, size: Vec2) -> Option<View> {
    let long = size.max_element();
    let edge = |l: &Line, axis: Option<usize>, weight: f32| {
        let f = |p: Vec2| (p - size / 2.0) * vec2(1.0, -1.0) / long;
        let (a, b) = (f(l.a), f(l.b));
        Edge { mid: (a + b) / 2.0, along: (b - a).normalize_or(Vec2::X), weight, axis }
    };
    // edges that somebody drew count for as much as all others together
    let own = known.lines.len() as f32;
    let mut edges: Vec<Edge> = found.iter().map(|l| edge(l, None, (l.length() / long).min(0.5))).collect();
    let all: f32 = edges.iter().map(|e| e.weight).sum();
    edges.extend(known.lines.iter().map(|(l, a)| edge(l, *a, (all.max(1.0) * 1.5 / own).max(0.5))));
    if edges.len() < 4 {
        return None;
    }
    let total: f32 = edges.iter().map(|e| e.weight).sum();
    // the likely focal lengths, in units of the longer side
    let habit = |f: f32| -((f / 0.85).ln() / 0.55).powi(2) * 0.02 * total;
    let grid: Vec<f32> = match known.focal { Some(f) => vec![f / long], None => (0..18).map(|i| 0.45 * 1.13f32.powi(i)).collect() };
    let normal = |e: &Edge, f: f32| (e.mid - e.along * 0.1).extend(-f).cross((e.mid + e.along * 0.1).extend(-f)).normalize_or(Vec3::X);
    // long edges are drawn more often
    let mut upto = vec![];
    let mut sum = 0.0;
    for e in &edges { sum += e.weight; upto.push(sum) }
    let pick = |r: &mut Rng| { let x = r.f32() * sum; upto.partition_point(|u| *u < x).min(edges.len() - 1) };
    // people hold a camera level, and do not look far up or down
    let upright = |a: &[Vec3; 3]| {
        let up = a.iter().max_by(|p, q| p.y.abs().total_cmp(&q.y.abs())).copied().unwrap_or(Vec3::Y);
        let (roll, tilt) = ((up.x / up.y.abs().max(1e-3)).abs().atan(), up.z.abs().min(1.0).asin());
        1.0 - 0.6 * (roll / 0.3).powi(2).min(1.0) - 0.3 * (tilt / 0.9).powi(2).min(1.0)
    };
    let order = |a: [Vec3; 3]| -> [Vec3; 3] {
        // up is the one most upright, forward the one most away from us; X follows
        let z = (0..3).max_by(|i, j| a[*i].y.abs().total_cmp(&a[*j].y.abs())).unwrap_or(2);
        let y = (0..3).filter(|i| *i != z).max_by(|i, j| a[*i].z.abs().total_cmp(&a[*j].z.abs())).unwrap_or(1);
        let up = a[z] * a[z].y.signum();
        let y = a[y] * -a[y].z.signum();
        [y.cross(up), y, up]
    };
    let mut best: Vec<(f32, f32, [Vec3; 3])> = grid.par_iter().enumerate().map(|(i, f)| {
        let mut r = Rng::new(77 + i as u64);
        let mut best = (f32::MIN, *f, [Vec3::X, Vec3::NEG_Z, Vec3::Y]);
        for _ in 0..1500 {
            let (a, b, c) = (pick(&mut r), pick(&mut r), pick(&mut r));
            if a == b { continue }
            let Some(d1) = normal(&edges[a], *f).cross(normal(&edges[b], *f)).try_normalize() else { continue };
            let Some(d2) = d1.cross(normal(&edges[c], *f)).try_normalize() else { continue };
            let axes = order([d1, d2, d1.cross(d2)]);
            let s = score(&edges, *f, &axes) * upright(&axes) + habit(*f);
            if s > best.0 { best = (s, *f, axes) }
        }
        best
    }).collect();
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    // the best few, made as good as they can be
    let fixed = known.focal.is_some();
    let refine = |axes: [Vec3; 3], f: f32, fixed: bool| {
        let base = Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize();
        let axes_of = |x: &[f32; 4]| { let m = Mat3::from_quat(Quat::from_scaled_axis(vec3(x[0], x[1], x[2])) * base); [m.x_axis, m.y_axis, m.z_axis] };
        let given = f.ln();
        let mut x = [0.0, 0.0, 0.0, given];
        for _ in 0..3 {
            let now = axes_of(&x);
            let mine: Vec<(usize, &Edge)> = edges.iter().filter_map(|e| {
                let a = e.axis.unwrap_or_else(|| (0..3).min_by(|a, b| off(e, x[3].exp(), now[*a]).total_cmp(&off(e, x[3].exp(), now[*b]))).unwrap());
                (off(e, x[3].exp(), now[a]) < NEAR * 1.5 || e.axis.is_some()).then_some((a, e))
            }).collect();
            solve::fit(&mut x, 20, &|x, r| {
                r.clear();
                let (a, f) = (axes_of(x), x[3].exp());
                for (i, e) in &mine {
                    let k = off(e, f, a[*i]) / 0.012;
                    r.push(k / (1.0 + k * k / 4.0).powf(0.25) * (e.weight / total * 100.0).sqrt());
                }
                r.push((x[3] - 0.85f32.ln()) / 0.5);
                if fixed { r.push((x[3] - given) * 1e3) }
            });
        }
        (axes_of(&x), x[3].exp())
    };
    let (s, focal, axes) = best.iter().take(6).map(|(_, f, axes)| {
        let (a, f) = refine(*axes, *f, fixed);
        let a = order(a);
        (score(&edges, f, &a) * upright(&a) + habit(f), f, a)
    }).max_by(|a, b| a.0.total_cmp(&b.0))?;
    let share = |i: usize| edges.iter().filter(|e| off(e, focal, axes[i]) < NEAR * 0.6 && (0..3).all(|k| k == i || off(e, focal, axes[k]) > off(e, focal, axes[i]))).map(|e| e.weight).sum::<f32>();
    let shares: [f32; 3] = std::array::from_fn(share);
    // would another lens explain the edges as well?
    let other = [focal * 1.3, focal / 1.3].map(|f| score(&edges, f, &refine_fixed(&edges, axes, f, total)));
    let now = score(&edges, focal, &axes);
    let lens_found = fixed || other.iter().all(|o| *o < now * 0.93);
    // one direction alone can be anything
    let mut two = shares;
    two.sort_by(f32::total_cmp);
    // long edges in two directions, one of them upright or far away, and few that fit nowhere
    let sure = if known.lines.is_empty() { ((s / total - 0.3) / 0.4).clamp(0.0, 1.0) * ((two[1] - 0.25) / 1.0).clamp(0.0, 1.0) * ((shares[2] - 0.05) / 0.4).clamp(0.0, 1.0).sqrt() } else { 0.9 };
    let turn = Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2]).transpose()).normalize();
    Some(View { turn, focal: focal * long, sure, lens_found })
}
/// Only the direction, with the lens given.
fn refine_fixed(edges: &[Edge], axes: [Vec3; 3], f: f32, total: f32) -> [Vec3; 3] {
    let base = Quat::from_mat3(&Mat3::from_cols(axes[0], axes[1], axes[2])).normalize();
    let axes_of = |x: &[f32; 3]| { let m = Mat3::from_quat(Quat::from_scaled_axis(vec3(x[0], x[1], x[2])) * base); [m.x_axis, m.y_axis, m.z_axis] };
    let mut x = [0.0; 3];
    solve::fit(&mut x, 25, &|x, r| {
        r.clear();
        let a = axes_of(x);
        for e in edges {
            let k = a.iter().map(|a| off(e, f, *a)).fold(1.0, f32::min) / 0.012;
            r.push(k / (1.0 + k * k / 4.0).powf(0.45) * (e.weight / total * 100.0).sqrt());
        }
    });
    axes_of(&x)
}

/// The camera from places whose position in the world is known (four or more; three with a known
/// lens). Returns the view and where the camera stands, and the average miss in pixels.
pub fn from_points(points: &[(Vec2, Vec3)], focal: Option<f32>, size: Vec2) -> Option<(View, Vec3, f32)> {
    let long = size.max_element();
    if points.len() < if focal.is_some() { 3 } else { 4 } {
        return None;
    }
    let c = points.iter().map(|p| p.1).sum::<Vec3>() / points.len() as f32;
    let r = points.iter().map(|p| p.1.distance(c)).fold(1e-3, f32::max);
    let tries: Vec<(Quat, Vec3, f32, f32)> = (0..48usize).into_par_iter().map(|i| {
        let (yaw, pitch) = ((i % 12) as f32 * PI / 6.0, [0.15f32, 0.6, 1.2, -0.2][i / 12]);
        let base = Quat::from_rotation_z(yaw) * Quat::from_rotation_x(PI / 2.0 - pitch);
        let f0 = focal.map_or(0.0, |f| (f / long).ln());
        let mut x = [0.0, 0.0, 0.0, 0.0, 0.0, 1.2, f0];
        let read = |x: &[f32; 7]| {
            let q = Quat::from_scaled_axis(vec3(x[0], x[1], x[2])) * base;
            // x[5]: distance as a power, so that the camera stays in front
            (q, c + q * vec3(x[3], x[4], x[5].exp()) * r, x[6].exp())
        };
        let cost = solve::fit(&mut x, 80, &|x, out| {
            out.clear();
            let (q, at, f) = read(x);
            for (p, w) in points {
                let v = q.inverse() * (*w - at);
                let z = (-v.z).max(0.02 * r);
                let e = vec2(v.x, -v.y) / z * f - (*p - size / 2.0) / long;
                out.extend([e.x * 300.0, e.y * 300.0, (0.05 * r + v.z).max(0.0) / r * 100.0]);
            }
            out.push(if focal.is_some() { (x[6] - f0) * 1e3 } else { (x[6] + 0.15) * 0.1 });
        });
        let (q, at, f) = read(&x);
        (q, at, f, cost)
    }).collect();
    let (q, at, f, _) = tries.into_iter().filter(|t| t.3.is_finite()).min_by(|a, b| a.3.total_cmp(&b.3))?;
    let view = View { turn: q.normalize(), focal: f * long, sure: 1.0, lens_found: true };
    let miss = points.iter().map(|(p, w)| view.pixel(*w - at, size).map_or(long, |s| s.distance(*p))).sum::<f32>() / points.len() as f32;
    Some((View { sure: (1.0 - miss / long * 40.0).clamp(0.0, 1.0), ..view }, at, miss))
}

// ---------------------------------------------------------------- depth

/// How near everything in a picture is: 1/distance up to an unknown factor and offset; larger = nearer.
pub struct Near {
    pub size: [usize; 2],
    pub v: Vec<f32>,
}
impl Near {
    /// At a place of the picture, 0..1 in both directions.
    pub fn at(&self, uv: Vec2) -> f32 {
        let [h, w] = self.size;
        let p = (uv * vec2(w as f32, h as f32) - 0.5).clamp(Vec2::ZERO, vec2(w as f32 - 1.0, h as f32 - 1.0));
        let (x, y) = (p.x as usize, p.y as usize);
        let (fx, fy) = (p.x - x as f32, p.y - y as f32);
        let g = |x: usize, y: usize| self.v[y.min(h - 1) * w + x.min(w - 1)];
        (g(x, y) * (1.0 - fx) + g(x + 1, y) * fx) * (1.0 - fy) + (g(x, y + 1) * (1.0 - fx) + g(x + 1, y + 1) * fx) * fy
    }
}
/// Look at a picture with Depth Anything. `detail`: pixels of its shorter side, 518 as trained.
pub fn near(img: &RgbImage, detail: usize) -> Result<Near> {
    let net = Net::load(models::DEPTH)?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = detail.clamp(140, 1036) as f32 / w.min(h);
    // patches of 14 pixels; very long pictures would need too much memory
    let fit = |s: f32| ((s * k / 14.0).round().clamp(10.0, 148.0) * 14.0) as usize;
    let size = [fit(h), fit(w)];
    let scale = vec2(w / size[1] as f32, h / size[0] as f32);
    let (mean, dev) = ([123.675, 116.28, 103.53], [58.395, 57.12, 57.375]);
    let part = sample(img, size, |p| p * scale, 1.0 / scale.max_element(), mean);
    let data = (0..3).flat_map(|c| part.iter().map(move |p| (p[c] - mean[c]) / dev[c])).collect();
    let out = net.run(data, size)?;
    use rten_tensor::prelude::*;
    let v = out.first().map(|t| t.to_vec()).unwrap_or_default();
    if v.len() != size[0] * size[1] {
        return Err(Error::other("the depth network answered with an unknown size; run vision.setup again"));
    }
    Ok(Near { size, v })
}

/// The ground in the lower half of a picture: `near` there grows evenly (a x + b y + c, places
/// 0..1). Returns the plane and which share of the lower half follows it.
fn ground(n: &Near) -> Option<([f32; 3], f32)> {
    let mut spots = vec![];
    for j in 0..24 {
        for i in 0..32 {
            let p = vec2((i as f32 + 0.5) / 32.0, 0.5 + (j as f32 + 0.5) / 48.0);
            spots.push((p, n.at(p)));
        }
    }
    let (lo, hi) = n.v.iter().fold((f32::MAX, f32::MIN), |m, v| (m.0.min(*v), m.1.max(*v)));
    let give = 0.02 * (hi - lo).max(1e-6);
    let mut r = Rng::new(5);
    let mut best = (0.0, [0.0; 3]);
    for _ in 0..600 {
        let mut p = || spots[(r.f32() * spots.len() as f32) as usize % spots.len()];
        let (a, b, c) = (p(), p(), p());
        let m = Mat3::from_cols(vec3(a.0.x, b.0.x, c.0.x), vec3(a.0.y, b.0.y, c.0.y), Vec3::ONE);
        if m.determinant().abs() < 0.004 { continue }
        let q = (m.inverse() * vec3(a.1, b.1, c.1)).to_array();
        // the ground comes nearer downwards
        if q[1] <= 0.0 || q[0].abs() > q[1] { continue }
        // what is lower in the picture is more often ground
        let s: f32 = spots.iter().map(|(p, v)| if (q[0] * p.x + q[1] * p.y + q[2] - v).abs() < give { p.y } else { 0.0 }).sum();
        if s > best.0 { best = (s, q) }
    }
    let all: f32 = spots.iter().map(|s| s.0.y).sum();
    (best.0 > 0.15 * all).then_some((best.1, best.0 / all))
}
/// The camera from the ground alone: it vanishes at the horizon, where everything is infinitely far.
pub fn from_ground(n: &Near, focal: Option<f32>, size: Vec2) -> Option<View> {
    let ([a, b, c], share) = ground(n)?;
    let mut v = n.v.clone();
    let i = v.len() / 100;
    let far = *v.select_nth_unstable_by(i, f32::total_cmp).1;
    let focal = focal.unwrap_or(0.85 * size.max_element());
    // two places on the horizon
    let at = |x: f32| vec2(x, (far - c - a * x) / b) * size;
    let v = level(at(0.0), at(1.0), focal, size)?;
    Some(View { sure: (share * 0.7).min(0.5), ..v })
}
/// The camera whose horizon runs through two pixels.
pub fn level(a: Vec2, b: Vec2, focal: f32, size: Vec2) -> Option<View> {
    let r = |p: Vec2| ((p - size / 2.0) * vec2(1.0, -1.0)).extend(-focal);
    let up = r(b).cross(r(a)).try_normalize()?;
    let up = if up.y < 0.0 { -up } else { up };
    let y = (Vec3::NEG_Z - up * -up.z).try_normalize()?;
    let turn = Quat::from_mat3(&Mat3::from_cols(y.cross(up), y, up).transpose()).normalize();
    Some(View { turn, focal, sure: 0.6, lens_found: false })
}

/// Turns `near` into metres: which numbers make the ground lie `height` below the camera.
/// 1/distance along the view = (near - offset) / factor.
pub fn measure(n: &Near, view: &View, size: Vec2, height: f32) -> Option<[f32; 2]> {
    let mut rows = vec![];
    for j in 0..40 {
        for i in 0..40 {
            let p = vec2((i as f32 + 0.5) / 40.0, 0.35 + 0.65 * (j as f32 + 0.5) / 40.0);
            let down = -view.ray(p * size, size).z / height;
            if down > 0.01 / height { rows.push((down, n.at(p), p.y)) }
        }
    }
    if rows.len() < 30 {
        return None;
    }
    let (lo, hi) = n.v.iter().fold((f32::MAX, f32::MIN), |m, v| (m.0.min(*v), m.1.max(*v)));
    let give = 0.025 * (hi - lo).max(1e-6);
    let mut r = Rng::new(3);
    let mut best = (0.0, [0.0; 2]);
    for _ in 0..800 {
        let mut p = || rows[(r.f32() * rows.len() as f32) as usize % rows.len()];
        let (a, b) = (p(), p());
        if (a.0 - b.0).abs() < 0.05 / height { continue }
        let k = (a.1 - b.1) / (a.0 - b.0);
        let s = a.1 - k * a.0;
        // the farthest things are farther than the ground reaches
        if k <= 0.0 || s > lo + 0.25 * (hi - lo) { continue }
        let v: f32 = rows.iter().map(|x| if (k * x.0 + s - x.1).abs() < give { x.2 } else { 0.0 }).sum();
        if v > best.0 { best = (v, [k, s]) }
    }
    let all: f32 = rows.iter().map(|r| r.2).sum();
    (best.0 > 0.12 * all).then_some(best.1)
}

// ---------------------------------------------------------------- light

#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// from the scene to the light, world
    pub to: Vec3,
    /// brightness of a white surface that faces the sun, without the light from everywhere (linear, 1 = white in the picture)
    pub sun: Vec3,
    /// brightness that comes from everywhere
    pub sky: Vec3,
    /// 0..1: how well surfaces agree on the direction
    pub sure: f32,
}
fn linear(c: [f32; 3]) -> Vec3 {
    Vec3::from(c.map(|c| { let c = c / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }))
}
/// Where the light comes from: surfaces that face it are brighter. `scale` from [`measure`].
pub fn light(img: &RgbImage, n: &Near, view: &View, scale: [f32; 2]) -> Light {
    let size = vec2(img.width() as f32, img.height() as f32);
    let (w, h) = if size.x > size.y { (128usize, (128.0 * size.y / size.x) as usize) } else { ((128.0 * size.x / size.y) as usize, 128usize) };
    let (w, h) = (w.max(16), h.max(16));
    let k = size / vec2(w as f32, h as f32);
    let colors = sample(img, [h, w], |p| p * k, 1.0 / k.max_element(), [0.0; 3]);
    let depth = |x: usize, y: usize| { let uv = vec2((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32); let d = (n.at(uv) - scale[1]) / scale[0]; 1.0 / d.max(1.0 / 150.0) };
    let place = |x: usize, y: usize| view.ray(vec2(x as f32 + 0.5, y as f32 + 0.5) * k, size) * depth(x, y);
    let mut rows: Vec<(Vec3, Vec3)> = vec![];
    let mut mean = Vec3::ZERO;
    let mut far = 0;
    for y in 2..h - 2 {
        for x in 2..w - 2 {
            let c = linear(colors[y * w + x]);
            mean += c;
            let (a, b, u, d) = (place(x - 2, y), place(x + 2, y), place(x, y - 2), place(x, y + 2));
            let z = depth(x, y);
            if z > 60.0 { far += 1; continue }
            // no edge between near and far, no flat noise
            if [depth(x - 2, y), depth(x + 2, y), depth(x, y - 2), depth(x, y + 2)].iter().any(|o| (o / z - 1.0).abs() > 0.25) { continue }
            let normal = (d - u).cross(b - a).normalize_or_zero();
            let normal = if normal.dot(view.ray(vec2(x as f32, y as f32) * k, size)) > 0.0 { -normal } else { normal };
            if normal != Vec3::ZERO { rows.push((normal, c)) }
        }
    }
    let count = ((w - 4) * (h - 4)) as f32;
    let mean = mean / count;
    // brightness = sky + sun . normal, in ratios, so that dark and light things count alike
    let lum = |c: Vec3| c.dot(vec3(0.2126, 0.7152, 0.0722)).max(1e-3);
    let mut x = [0f32; 4];
    x[3] = rows.iter().map(|r| lum(r.1).ln()).sum::<f32>() / rows.len().max(1) as f32;
    if rows.len() > 60 {
        solve::fit(&mut x, 30, &|x, r| {
            r.clear();
            for (n, c) in rows.iter().step_by(1 + rows.len() / 2500) {
                let e = (n.dot(vec3(x[0], x[1], x[2])) + x[3] - lum(*c).ln()) / 0.35;
                r.push(e / (1.0 + e * e).powf(0.25));
            }
            r.extend([x[0], x[1], x[2]].map(|v| v * 2.0));
        });
    }
    let dir = vec3(x[0], x[1], x[2]);
    let sure = (dir.length() / 0.8).clamp(0.0, 1.0) * (rows.len() as f32 / count * 3.0).min(1.0);
    // light comes from above; without a clear answer from behind the camera to the left
    let usual = (view.turn * vec3(-0.5, 0.0, 0.6)).with_z(0.0).normalize_or(Vec3::NEG_Y) + Vec3::Z * 1.1;
    let to = dir.lerp(usual.normalize() * dir.length().max(0.3), 1.0 - sure.powf(0.5)).normalize_or(Vec3::Z);
    let flat = to.with_z(0.0);
    let high = to.z.clamp(0.2, 0.96);
    let to = (flat.normalize_or(Vec3::NEG_Y) * (1.0 - high * high).sqrt()).with_z(high);
    // colours of what faces the light and what does not
    let side = |lit: bool| { let v: Vec<Vec3> = rows.iter().filter(|r| (r.0.dot(to) > 0.55) == lit && (lit || r.0.dot(to) < 0.1)).map(|r| r.1).collect(); if v.len() > 30 { v.iter().sum::<Vec3>() / v.len() as f32 } else { mean } };
    let (lit, dark) = (side(true), side(false));
    // things are on average a third as bright as white
    let white = 1.0 / 0.35;
    let share = (dir.length() / 1.2).clamp(0.15, 0.85);
    let level = lum(lit).max(lum(mean)) * white;
    let tint = |c: Vec3, much: f32| { let c = c / lum(c); Vec3::ONE.lerp(c / c.max_element().max(1e-3), much) };
    // an open sky gives its own colour
    let sky = if far as f32 > 0.08 * count { tint(dark.lerp(mean, 0.5), 0.5) } else { tint(dark, 0.4) };
    Light { to, sun: tint(lit, 0.35) * level * share, sky: sky * level * (1.0 - share), sure }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Edges of boxes in a room, seen by a known camera.
    fn edges(turn: Quat, focal: f32, size: Vec2, noise: f32) -> Vec<Line> {
        let at = vec3(0.3, -4.0, 1.5);
        let v = View { turn, focal, sure: 1.0, lens_found: true };
        let mut r = Rng::new(4);
        let mut out = vec![];
        let mut boxes = vec![(vec3(-3.0, -5.0, 0.0), vec3(3.0, 3.0, 2.8))];
        for _ in 0..6 { let c = vec3(r.f32() * 4.0 - 2.0, r.f32() * 3.0 - 1.0, 0.0); boxes.push((c, c + vec3(0.4 + r.f32(), 0.4 + r.f32(), 0.3 + r.f32()))) }
        for (a, b) in boxes {
            let c = |i: usize| vec3(if i & 1 == 0 { a.x } else { b.x }, if i & 2 == 0 { a.y } else { b.y }, if i & 4 == 0 { a.z } else { b.z });
            for i in 0..8usize { for bit in [1, 2, 4] { if i & bit == 0 {
                if let (Some(p), Some(q)) = (v.pixel(c(i) - at, size), v.pixel(c(i | bit) - at, size)) {
                    let inside = |p: Vec2| p.cmpge(Vec2::ZERO).all() && p.cmple(size).all();
                    if inside(p) && inside(q) && p.distance(q) > 25.0 { let mut j = || vec2(r.f32() - 0.5, r.f32() - 0.5) * noise; out.push(Line { a: p + j(), b: q + j() }) }
                }
            } } }
        }
        out
    }
    fn turn(yaw: f32, tilt: f32, roll: f32) -> Quat {
        Quat::from_rotation_z(yaw.to_radians()) * Quat::from_rotation_x((90.0 - tilt).to_radians()) * Quat::from_rotation_z(roll.to_radians())
    }
    #[test]
    fn a_room_tells_its_camera() {
        let size = vec2(1200.0, 800.0);
        for (yaw, tilt, roll, focal) in [(25.0, 12.0, 0.0, 900.0), (-35.0, 5.0, 3.0, 1300.0), (30.0, 25.0, -2.0, 700.0)] {
            let l = edges(turn(yaw, tilt, roll), focal, size, 1.5);
            let v = from_lines(&l, &Known::default(), size).unwrap();
            let (t, r) = (v.tilt().to_degrees(), v.roll().to_degrees());
            assert!((t - tilt).abs() < 1.0 && (r.abs() - f32::abs(roll)).abs() < 0.8, "tilt {t} for {tilt}, roll {r} for {roll}");
            assert!((v.focal / focal - 1.0).abs() < 0.06, "focal {} for {focal}", v.focal);
            assert!(v.sure > 0.4 && v.lens_found, "{v:?}");
        }
    }
    #[test]
    fn known_places_give_the_camera() {
        let size = vec2(1200.0, 800.0);
        let (q, at) = (turn(20.0, 15.0, 2.0), vec3(1.0, -5.0, 2.0));
        let v = View { turn: q, focal: 1000.0, sure: 1.0, lens_found: true };
        let w = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(1.0, 1.0, 1.0), vec3(-1.0, 0.5, 0.0)];
        let p: Vec<_> = w.iter().map(|w| (v.pixel(*w - at, size).unwrap(), *w)).collect();
        let (g, place, miss) = from_points(&p, None, size).unwrap();
        assert!(place.distance(at) < 0.05 && miss < 0.5 && (g.focal - 1000.0).abs() < 10.0, "{g:?} {place} {miss}");
        let (_, place, _) = from_points(&p[..4], Some(1000.0), size).unwrap();
        assert!(place.distance(at) < 0.05, "{place}");
    }
    #[test]
    fn edges_of_a_drawn_box_are_found() {
        let mut img = RgbImage::from_pixel(400, 300, image::Rgb([200; 3]));
        for y in 80..220 { for x in 100..300 { img.put_pixel(x, y, image::Rgb([60, 70, 80])) } }
        let l = lines(&img);
        assert_eq!(l.len(), 4, "{l:?}");
        assert!((l[0].length() - 200.0).abs() < 6.0 && (l[3].length() - 140.0).abs() < 6.0, "{l:?}");
    }
    #[test]
    fn a_horizon_gives_tilt_and_roll() {
        let size = vec2(1000.0, 600.0);
        // 100 pixels above the middle: looks down by atan(0.1)
        let v = level(vec2(0.0, 200.0), vec2(1000.0, 200.0), 1000.0, size).unwrap();
        assert!((v.tilt() - 0.1f32.atan()).abs() < 1e-3 && v.roll().abs() < 1e-3, "{} {}", v.tilt(), v.roll());
    }
}
