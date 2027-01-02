//! Fine surface detail on a finished model. Close-ups of it are redrawn with finer surfaces by the picture model
//! ([`engine::views`](crate::engine::views)). Their cameras are known exactly, so every pixel finds its place on the
//! model again. What is new in a redrawn picture comes back as colour, relief and roughness; the tone of larger
//! areas stays that of the model, so light and shadow of the drawing stay out.

use crate::{
    paint::{Grid, View, at, blur, from_lab, inside, smooth, to_lab, view_at},
    picture::sample,
};
use genga_core::{
    Aabb, RenderMesh, Rng,
    glam::{Vec2, Vec3, Vec4, vec2, vec3, vec4},
};
use genga_geo::bake::{Layout, Texel, spread};
use image::RgbaImage;
use rayon::prelude::*;

mod register;
#[cfg(test)]
mod tests;

/// Pixels per side of a close-up.
pub const SIDE: u32 = 1024;

// ---------------------------------------------------------------- the cameras

/// A straight look at a part of the model, without perspective.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Close {
    /// radians; 0 = in front (at -Y), a quarter turn = at +X
    pub azimuth: f32,
    /// radians above the horizon
    pub elevation: f32,
    /// the middle of the picture along its right and up axes, metres
    pub center: Vec2,
    /// what one side of the picture shows, metres
    pub size: f32,
}
impl Close {
    /// Right, up, and the way to the camera.
    pub fn axes(&self) -> [Vec3; 3] {
        axes(self.azimuth, self.elevation)
    }
    /// The look at a point of the model from this side.
    pub fn on(p: Vec3, azimuth: f32, elevation: f32, size: f32) -> Close {
        let [r, u, _] = axes(azimuth, elevation);
        Close { azimuth, elevation, center: vec2(p.dot(r), p.dot(u)), size }
    }
    /// Place in the picture, 0 to 1 with v downwards, and the distance, in sides of the picture.
    fn project(&self, [r, u, d]: &[Vec3; 3], p: Vec3) -> Vec3 {
        vec3((p.dot(*r) - self.center.x) / self.size + 0.5, 0.5 - (p.dot(*u) - self.center.y) / self.size, -p.dot(*d) / self.size)
    }
    fn view(&self, mesh: &RenderMesh, colors: &RgbaImage, n: usize) -> View {
        let axes = self.axes();
        view_at(mesh, colors, &mesh.positions.par_iter().map(|p| self.project(&axes, *p)).collect::<Vec<_>>(), n)
    }
}
fn axes(azimuth: f32, elevation: f32) -> [Vec3; 3] {
    let ((sa, ca), (se, ce)) = (azimuth.sin_cos(), elevation.sin_cos());
    let (d, r) = (vec3(sa * ce, -ca * ce, se), vec3(ca, sa, 0.0));
    [r, d.cross(r), d]
}

pub struct Plan {
    pub closes: Vec<Close>,
    /// part of the surface that they show well, and that any camera could; what is seen more often counts more
    pub shown: f32,
    pub could: f32,
}
/// How well a surface must be seen to count as shown: about 65 degrees from the side.
const SEEN: f32 = 0.35;
/// Close-ups that together show nearly everything, the most useful first. `first`: these are wanted in any case.
/// `size` in metres; it grows when `most` of them do not suffice.
pub fn plan(mesh: &RenderMesh, first: &[Close], size: f32, most: usize) -> Plan {
    let points = points(mesh, 12_000);
    let b = Aabb::from_points(points.iter().map(|p| &p.0));
    let span = b.size().length().max(1e-6);
    let size = if size.is_finite() { size.clamp(span * 0.02, span * 1.1) } else { span * 0.35 };
    let mut turns: Vec<(f32, f32)> = [0.0f32, 0.5, -0.45].iter().flat_map(|e| (0..8).map(move |a| (a as f32 * std::f32::consts::FRAC_PI_4, *e))).collect();
    turns.extend([(0.0, 1.45), (0.0, -1.45)]);
    // the whole model from every side: place of every point, and how well it is seen
    let n = ((span / size * 160.0) as usize).clamp(64, 1400);
    let looks: Vec<(f32, f32, Vec<Vec2>, Vec<f32>)> = turns
        .par_iter()
        .map(|(a, e)| {
            let whole = Close::on(b.center(), *a, *e, span);
            let ax = whole.axes();
            let pts: Vec<Vec3> = mesh.positions.iter().map(|p| whole.project(&ax, *p)).collect();
            let (_, depth) = crate::likeness::draw(&pts, &mesh.indices, n);
            let (place, seen) = points.iter().map(|(p, normal)| {
                let (q, facing) = (whole.project(&ax, *p), normal.dot(ax[2]));
                let i = (q.y * n as f32).clamp(0.0, n as f32 - 1.0) as usize * n + (q.x * n as f32).clamp(0.0, n as f32 - 1.0) as usize;
                let free = q.z < depth[i] + 3.0 / n as f32 / facing.max(0.2);
                (vec2(p.dot(ax[0]), p.dot(ax[1])), if free { smooth(0.2, 0.75, facing) } else { 0.0 })
            }).unzip();
            (*a, *e, place, seen)
        })
        .collect();
    // nobody looks at soles and at what hangs over
    let usual = |e: f32| if (-0.1..0.6).contains(&e) { 1.0 } else { 0.25 };
    let (mut counts, mut reach) = (vec![0.15f32; points.len()], vec![0f32; points.len()]);
    for (_, e, _, seen) in &looks {
        for (i, s) in seen.iter().enumerate() {
            counts[i] = counts[i].max(0.15 + s * usual(*e));
            reach[i] = reach[i].max(*s);
        }
    }
    let all: f32 = counts.iter().sum();
    let part = |best: &[f32]| best.iter().zip(&counts).filter(|(b, _)| **b > SEEN).map(|(_, c)| c).sum::<f32>() / all;
    let take = |best: &mut [f32], c: &Close, place: &[Vec2], seen: &[f32]| {
        for i in 0..best.len() {
            let off = (place[i] - c.center).abs().max_element() / (c.size * 0.5);
            best[i] = best[i].max(seen[i] * (1.0 - smooth(0.82, 0.98, off)));
        }
    };
    let could = part(&reach);
    let try_size = |size: f32| -> Plan {
        let mut best = vec![0f32; points.len()];
        let mut closes: Vec<Close> = vec![];
        for c in first {
            let near = looks.iter().min_by(|a, b| { let d = |l: &(f32, f32, Vec<Vec2>, Vec<f32>)| -axes(l.0, l.1)[2].dot(c.axes()[2]); d(a).total_cmp(&d(b)) }).unwrap();
            take(&mut best, c, &near.2, &near.3);
            closes.push(*c);
        }
        while closes.len() < most.max(1) {
            // windows of 4 x 4 cells; the rim around them does not count
            let g = size / 5.0;
            let top = looks
                .par_iter()
                .enumerate()
                .map(|(k, (a, e, place, seen))| {
                    // of two equal sides the one in front comes first
                    let liked = (0.97 + 0.03 * a.cos()) * if *e > -0.1 { if *e < 1.0 { 1.0 } else { 0.8 } } else if *e > -1.0 { 0.7 } else { 0.4 };
                    let lo = place.iter().copied().fold(Vec2::INFINITY, Vec2::min);
                    let hi = place.iter().copied().fold(Vec2::NEG_INFINITY, Vec2::max);
                    let (w, h) = (((hi.x - lo.x) / g) as usize + 9, ((hi.y - lo.y) / g) as usize + 9);
                    let mut sum = vec![0f32; (w + 1) * (h + 1)];
                    for i in 0..place.len() {
                        let gain = (seen[i] - best[i]).max(0.0) * counts[i] * liked;
                        if gain > 0.0 {
                            let c = (place[i] - lo) / g;
                            sum[(c.y as usize + 5) * (w + 1) + c.x as usize + 5] += gain;
                        }
                    }
                    for y in 1..=h {
                        for x in 1..=w {
                            sum[y * (w + 1) + x] += sum[(y - 1) * (w + 1) + x] + sum[y * (w + 1) + x - 1] - sum[(y - 1) * (w + 1) + x - 1];
                        }
                    }
                    let at = |x: usize, y: usize| sum[y * (w + 1) + x];
                    let mut top = (0f32, Vec2::ZERO);
                    for y in 0..=h - 4 {
                        for x in 0..=w - 4 {
                            let gain = at(x + 4, y + 4) - at(x, y + 4) - at(x + 4, y) + at(x, y);
                            if gain > top.0 {
                                top = (gain, lo + (vec2(x as f32, y as f32) - 2.0) * g);
                            }
                        }
                    }
                    (top.0, k, top.1)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
                .unwrap();
            if top.0 < all * 0.006 {
                break;
            }
            let (azimuth, elevation, place, seen) = &looks[top.1];
            let c = Close { azimuth: *azimuth, elevation: *elevation, center: top.2, size };
            take(&mut best, &c, place, seen);
            closes.push(c);
        }
        Plan { closes, shown: part(&best), could }
    };
    // a part that fills the picture is drawn better than half a figure
    let start = size;
    let mut size = size;
    let mut plan = try_size(size);
    for _ in 0..8 {
        if plan.closes.len() < most.max(1) || plan.shown > could * 0.9 || size > span * 0.9 || size > start * 1.2 {
            break;
        }
        size *= 1.12;
        plan = try_size(size);
    }
    plan
}
/// Points spread evenly over the surface, with their normals.
fn points(m: &RenderMesh, n: usize) -> Vec<(Vec3, Vec3)> {
    let mut sum = 0f64;
    let ends: Vec<f64> = m.indices.iter().map(|t| { let [a, b, c] = t.map(|v| m.positions[v as usize]); let k = (b - a).cross(c - a).length() as f64; if k.is_finite() { sum += k } sum }).collect();
    let mut rng = Rng::new(1);
    if sum <= 0.0 {
        return vec![];
    }
    (0..n)
        .map(|i| {
            let t = ends.partition_point(|e| *e < (i as f64 + 0.5) / n as f64 * sum).min(ends.len() - 1);
            let [a, b, c] = m.indices[t].map(|v| m.positions[v as usize]);
            let (u, v) = (rng.f32().sqrt(), rng.f32());
            (a * (1.0 - u) + b * (u * (1.0 - v)) + c * (u * v), (b - a).cross(c - a).normalize_or(Vec3::Z))
        })
        .collect()
}

// ---------------------------------------------------------------- colours

/// The main colours of a model. A place belongs to all of them, mostly to the nearest.
pub struct Groups {
    centers: Vec<Vec3>,
    /// CIE Lab
    pub colors: Vec<Vec3>,
}
/// Light and shade of one material shall not part it, so the hue counts more.
fn wide(c: Vec3) -> Vec3 {
    vec3(c.x * 0.35, c.y * 0.6, c.z * 0.6)
}
const GROUPS: usize = 10;
impl Groups {
    pub fn of(colors: &[Vec3]) -> Groups {
        let all: Vec<Vec3> = colors.iter().step_by((colors.len() / 20_000).max(1)).map(|c| wide(*c)).collect();
        if all.is_empty() {
            return Groups { centers: vec![Vec3::ZERO], colors: vec![Vec3::ZERO] };
        }
        let near = |c: &[Vec3], p: Vec3| c.iter().enumerate().map(|(i, c)| (i, c.distance_squared(p))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let mean = all.iter().sum::<Vec3>() / all.len() as f32;
        let mut centers = vec![*all.iter().min_by(|a, b| a.distance_squared(mean).total_cmp(&b.distance_squared(mean))).unwrap()];
        while centers.len() < GROUPS {
            // not the farthest one: single pixels are noise
            let mut far: Vec<(f32, Vec3)> = all.iter().map(|p| (near(&centers, *p).1, *p)).collect();
            far.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (d, c) = far[(far.len() - 1) * 995 / 1000];
            if d < 7.0 * 7.0 {
                break;
            }
            centers.push(c);
        }
        for _ in 0..20 {
            let mut sum = vec![Vec4::ZERO; centers.len()];
            all.iter().for_each(|p| sum[near(&centers, *p).0] += p.extend(1.0));
            centers.iter_mut().zip(&sum).filter(|(_, s)| s.w > 0.0).for_each(|(c, s)| *c = s.truncate() / s.w);
        }
        let colors = centers.iter().map(|c| vec3(c.x / 0.35, c.y / 0.6, c.z / 0.6)).collect();
        Groups { centers, colors }
    }
    pub fn len(&self) -> usize {
        self.centers.len()
    }
    pub fn is_empty(&self) -> bool {
        self.centers.is_empty()
    }
    /// How much a colour belongs to each group; together 1.
    pub fn shares(&self, lab: Vec3) -> [f32; GROUPS] {
        let p = wide(lab);
        let mut d = [f32::MAX; GROUPS];
        self.centers.iter().zip(&mut d).for_each(|(c, d)| *d = c.distance_squared(p));
        let least = d.iter().copied().fold(f32::MAX, f32::min);
        let mut w = d.map(|d| (-(d - least) / (2.0 * 4.0 * 4.0)).exp());
        let sum: f32 = w.iter().sum();
        w.iter_mut().for_each(|w| *w /= sum);
        w
    }
    pub fn nearest(&self, lab: Vec3) -> usize {
        let p = wide(lab);
        (0..self.centers.len()).min_by(|a, b| self.centers[*a].distance_squared(p).total_cmp(&self.centers[*b].distance_squared(p))).unwrap_or(0)
    }
}
/// The colours and the triangles that a close-up shows, on a small grid.
pub fn seen(mesh: &RenderMesh, colors: &RgbaImage, close: &Close) -> Vec<(Vec3, u32)> {
    let v = close.view(mesh, colors, 256);
    v.seen.iter().zip(&v.id).filter(|(c, _)| c.w > 0.0).map(|(c, i)| (c.truncate(), *i)).collect()
}

// ---------------------------------------------------------------- what is new in a redrawn picture

/// What a redrawn close-up adds, pixel by pixel.
pub struct Fine {
    close: Close,
    depth: Vec<f32>,
    /// L, a, b, and the brightness of the finest things alone; without the broad tones
    px: Vec<Vec4>,
    /// the broad tones, on a quarter of the pixels per side
    tone: Vec<Vec3>,
    /// slope of the relief to the right and down; the same for the finest things alone
    slope: Vec<Vec4>,
    /// 0 at the edge of things and where the drawing shows something else
    sure: Vec<f32>,
    /// how much the surface looks into the camera, even over neighbouring faces
    facing: Vec<f32>,
    /// the group of the colour that the model has there
    group: Vec<u8>,
    /// how well the drawing fits the model, 0 to 1
    pub fit: f32,
}
/// Pixels of a drawing for one of its broad tones, per side.
const Q: usize = 4;
/// How well a drawing kept to the picture that it was drawn after: 1 = all is in its place, 0 = it shows something else
/// or from farther away.
pub fn kept(before: &RgbaImage, after: &RgbaImage) -> f32 {
    let n = SIDE as usize;
    let w = register::register(&lab_of(before, n), &lab_of(after, n), n);
    smooth(0.4, 0.65, w.like) * (1.0 - smooth(0.03, 0.09, w.moved))
}
/// Bell-shaped blur of one value.
fn soft(a: &[f32], n: usize, sigma: f32) -> Vec<f32> {
    let r = (sigma * 2.6).ceil() as usize;
    let k: Vec<f32> = (0..=r).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
    let k: Vec<f32> = k.iter().map(|k| k / sum).collect();
    // rows, and the result lies on its side; twice puts it upright
    let pass = |a: &[f32]| -> Vec<f32> {
        let mut out = vec![0f32; n * n];
        out.par_chunks_mut(n).enumerate().for_each(|(x, col)| {
            for (y, o) in col.iter_mut().enumerate() {
                let row = &a[y * n..(y + 1) * n];
                *o = k[0] * row[x] + (1..=r).map(|i| k[i] * (row[x.saturating_sub(i)] + row[(x + i).min(n - 1)])).sum::<f32>();
            }
        });
        out
    };
    pass(&pass(a))
}
fn lab_of(i: &RgbaImage, n: usize) -> Vec<Vec3> {
    let i = if i.dimensions() == (n as u32, n as u32) { None } else { Some(image::imageops::resize(i, n as u32, n as u32, image::imageops::FilterType::Triangle)) }.map_or(std::borrow::Cow::Borrowed(i), std::borrow::Cow::Owned);
    i.as_raw().par_chunks_exact(4).map(|p| to_lab([p[0], p[1], p[2], 255])).collect()
}
/// Compare a close-up of the model (`before`) with how it was redrawn (`after`). Within each group of colours only what
/// is smaller than a few centimetres of the picture stays. `metal`: is this triangle, in this group of colours, of metal?
/// Grey metal that was drawn red has the marks of leather, so nothing is taken from there.
pub fn fine(mesh: &RenderMesh, colors: &RgbaImage, groups: &Groups, close: &Close, before: &RgbaImage, after: &RgbaImage, metal: &(dyn Fn(u32, usize) -> bool + Sync)) -> Fine {
    let n = SIDE as usize;
    let v = close.view(mesh, colors, n);
    let far = inside(&v, 6.0 / n as f32, 40.0);
    let (a, b) = (lab_of(after, n), lab_of(before, n));
    let warp = register::register(&b, &a, n);
    // what the drawing says about a place that it does not show is nothing
    let d: Vec<(Vec3, f32)> = b
        .par_iter()
        .enumerate()
        .map(|(i, b)| {
            let q = vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32;
            let (p, sure) = warp.at(q);
            if warp.still { return (a[i] - *b, sure) }
            let rim = p.min_element().min((1.0 - p).min_element()) * n as f32;
            (register::cubic(&a, n, p * n as f32 - 0.5) - *b, sure * smooth(0.0, 6.0, rim))
        })
        .collect();
    drop((a, b));
    let k = groups.len();
    let group = v.seen.par_iter().map(|c| if c.w > 0.0 { groups.nearest(c.truncate()) as u8 } else { u8::MAX }).collect();
    let shares: Vec<[f32; GROUPS]> = v.seen.par_iter().map(|c| groups.shares(c.truncate())).collect();
    // the slow part, group by group on a quarter of the pixels per side: a border between two colours is no detail
    let m = n / Q;
    let low: Vec<(Grid, Vec3)> = (0..k)
        .into_par_iter()
        .map(|g| {
            let small: Grid = (0..m * m)
                .map(|i| {
                    let s: Vec4 = (0..Q * Q).map(|q| { let j = (i / m * Q + q / Q) * n + i % m * Q + q % Q; let w = if far[j] > 2.0 { shares[j][g] * d[j].1 } else { 0.0 }; (d[j].0 * w).extend(w) }).sum();
                    if s.w > 0.0 { (s.truncate() / s.w).extend(s.w / (Q * Q) as f32) } else { Vec4::ZERO }
                })
                .collect();
            let mut own: Vec<Vec3> = small.iter().filter(|p| p.w > 0.6).map(|p| p.truncate()).collect();
            let half = own.len() / 2;
            let middle = if own.len() > 20 { Vec3::from_array(std::array::from_fn(|c| { own.sort_by(|a, b| a[c].total_cmp(&b[c])); own[half][c] })) } else { Vec3::ZERO };
            (blur(&small, m, 60 / Q), middle)
        })
        .collect();
    let mut px = vec![Vec4::ZERO; n * n];
    let mut sure = vec![0f32; n * n];
    px.par_iter_mut().zip(&mut sure).enumerate().for_each(|(i, (p, sure))| {
        if v.id[i] == u32::MAX {
            return;
        }
        let q = vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32;
        let (mut slow, mut odd) = (Vec3::ZERO, 0.0);
        for (g, (low, middle)) in low.iter().enumerate().filter(|(g, _)| shares[i][*g] > 0.01) {
            let l = at(low, m, q.x, q.y);
            // far from what became of this colour elsewhere: the drawing has something else there
            let off = l.truncate() - *middle;
            slow += l.truncate() * shares[i][g];
            odd += (vec2(off.y, off.z).length() + 0.35 * off.x.abs()) * shares[i][g];
        }
        // paler is the same material in another light, but a new hue is another material
        let (own, new) = (vec2(v.seen[i].y, v.seen[i].z), vec2(v.seen[i].y + slow.y, v.seen[i].z + slow.z));
        let along = (new.dot(own) / own.length_squared().max(1.0)).clamp(0.0, 1.0);
        let off = new.distance(own * along);
        let steel = metal(v.id[i], groups.nearest(v.seen[i].truncate()));
        let right = if steel { 1.0 - smooth(9.0, 16.0, off) } else { (1.0 - smooth(22.0, 34.0, off)) * if own.length() > 18.0 { smooth(0.1, 0.3, new.length() / own.length()) } else { 1.0 } };
        let e = d[i].0 - slow;
        // strong steps are outlines, not detail
        let c = vec2(e.y, e.z);
        let c = c * 0.6 / (1.0 + c.length() / 15.0);
        *p = vec4(e.x / (1.0 + e.x.abs() / 24.0), c.x, c.y, 0.0);
        *sure = smooth(1.0, 9.0, far[i]) * (1.0 - smooth(14.0, 24.0, odd)) * right * d[i].1 * warp.fit;
    });
    // dark is deep, and what is larger is deeper
    let x: Vec<f32> = px.par_iter().zip(&far).map(|(p, f)| p.x * 0.01 * (f / 6.0).min(1.0)).collect();
    let s: Vec<Vec<f32>> = [0.7, 2.0, 5.0, 12.0].iter().map(|s| soft(&x, n, *s)).collect();
    let small: Vec<f32> = (0..n * n).into_par_iter().map(|i| 8.5 * (s[0][i] - s[1][i])).collect();
    let height: Vec<f32> = (0..n * n).into_par_iter().map(|i| small[i] + 15.0 * (s[1][i] - s[2][i]) + 24.0 * (s[2][i] - s[3][i])).collect();
    px.par_iter_mut().enumerate().for_each(|(i, p)| p.w = p.x - (s[2][i] * 0.6 + s[1][i] * 0.4) * 100.0);
    drop((x, s));
    // the broad tones apart: they pass slowly from one drawing to the next, fine lines quickly
    let broad: Grid = (0..m * m)
        .into_par_iter()
        .map(|i| {
            let s: Vec4 = (0..Q * Q).map(|q| { let j = (i / m * Q + q / Q) * n + i % m * Q + q % Q; let w = sure[j]; (px[j].truncate() * w).extend(w) }).sum();
            if s.w > 0.0 { (s.truncate() / s.w).extend(s.w / (Q * Q) as f32) } else { Vec4::ZERO }
        })
        .collect();
    let tone = blur(&broad, m, 16 / Q);
    px.par_iter_mut().enumerate().for_each(|(i, p)| { let t = at(&tone, m, ((i % n) as f32 + 0.5) / n as f32, ((i / n) as f32 + 0.5) / n as f32); *p = (p.truncate() - t.truncate()).extend(p.w) });
    let tone = tone.iter().map(|t| t.truncate()).collect();
    let ax = close.axes()[2];
    let turned: Vec<Vec4> = v.id.par_iter().map(|t| if *t == u32::MAX { Vec4::ZERO } else { let [a, b, c] = mesh.indices[*t as usize].map(|v| mesh.positions[v as usize]); vec4((b - a).cross(c - a).normalize_or_zero().dot(ax).max(0.0), 0.0, 0.0, 1.0) }).collect();
    let turned = blur(&turned, n, 12);
    let facing = turned.par_iter().map(|t| if t.w > 0.0 { t.x } else { 0.0 }).collect();
    let slope = (0..n * n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % n, i / n);
            if x == 0 || y == 0 || x == n - 1 || y == n - 1 {
                return Vec4::ZERO;
            }
            let of = |h: &[f32]| { let g = vec2(h[i + 1] - h[i - 1], h[i + n] - h[i - n]) * 0.5; g / (1.0f32).max(g.length() / 0.8) };
            let (a, b) = (of(&height), of(&small));
            vec4(a.x, a.y, b.x, b.y)
        })
        .collect();
    Fine { close: *close, depth: v.depth, px, tone, slope, sure, facing, group, fit: warp.fit }
}

// ---------------------------------------------------------------- back onto the model

/// The pictures on a model. All but `color` hold numbers; `normal` as OpenGL has it.
#[derive(Clone)]
pub struct Maps {
    pub color: RgbaImage,
    pub roughness: RgbaImage,
    pub metallic: RgbaImage,
    pub normal: RgbaImage,
}
/// What is known about a surface.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Skin {
    /// roughness and metal, for models whose own maps do not know them (all of it fully rough)
    pub finish: Option<(f32, f32)>,
    /// how much the detail changes the roughness
    pub grain: f32,
    /// strength of the relief, 1 = usual
    pub relief: f32,
    /// the skin of somebody: on a face only the finest things are drawn on it
    pub living: bool,
}
pub struct Model<'a> {
    pub mesh: &'a RenderMesh,
    pub maps: &'a Maps,
    /// per vertex: 0 = eyes and teeth stay as they are, 1 = everything may change
    pub free: &'a [f32],
    /// per vertex: 1 = a face; what is `living` there gets the finest things only
    pub face: &'a [f32],
    /// per triangle: the row of `skins`
    pub part: &'a [u8],
    /// per part and group of colours
    pub skins: &'a [Vec<Skin>],
}
pub struct Brought {
    pub maps: Maps,
    /// part of the texture that got detail from a close-up
    pub shown: f32,
    /// how far the mean colour of each group moved, CIE Lab
    pub moved: Vec<f32>,
}
struct Add {
    color: Vec4,
    slope: Vec3,
    small: Vec3,
    sure: f32,
    /// the part of it that was seen here and not elsewhere
    own: f32,
}
/// How much of the broad tones of a drawing comes along: they are half light.
const TONE: f32 = 0.4;
fn mix4(g: &[Vec4], n: usize, x: f32, y: f32) -> Vec4 {
    let (i, j) = (x as usize, y as usize);
    let (fx, fy) = (x.fract(), y.fract());
    let k = j * n + i;
    g[k].lerp(g[k + 1], fx).lerp(g[k + n].lerp(g[k + n + 1], fx), fy)
}
fn mix1(g: &[f32], n: usize, x: f32, y: f32) -> f32 {
    let (i, fx, fy) = (y as usize * n + x as usize, x.fract(), y.fract());
    let (u, d) = (g[i] + (g[i + 1] - g[i]) * fx, g[i + n] + (g[i + n + 1] - g[i + n]) * fx);
    u + (d - u) * fy
}
fn at3(g: &[Vec3], n: usize, p: Vec2) -> Vec3 {
    let p = (p * n as f32 - 0.5).clamp(Vec2::ZERO, Vec2::splat(n as f32 - 1.001));
    let (i, f) = (p.y as usize * n + p.x as usize, p.fract());
    g[i].lerp(g[i + 1], f.x).lerp(g[i + n].lerp(g[i + n + 1], f.x), f.y)
}
/// What the close-ups say about one place: the one that sees it best, with a narrow passage to the next, because two
/// drawings never have the same scratches.
fn add(fine: &[(&Fine, [Vec3; 3])], t: &Texel, group: u8) -> Option<Add> {
    let n = SIDE as usize;
    let (mut sum, mut best) = (Add { color: Vec4::ZERO, slope: Vec3::ZERO, small: Vec3::ZERO, sure: 0.0, own: 0.0 }, 0f32);
    let mut tone = Vec4::ZERO;
    for (f, ax) in fine {
        let facing = t.normal.dot(ax[2]);
        if facing < 0.2 {
            continue;
        }
        let q = f.close.project(ax, t.position);
        let p = q.truncate() * n as f32 - 0.5;
        if !(p.x > 2.0 && p.y > 2.0 && p.x < n as f32 - 4.0 && p.y < n as f32 - 4.0) {
            continue;
        }
        let i = p.y.round() as usize * n + p.x.round() as usize;
        if (q.z - f.depth[i]).abs() > 3.0 / n as f32 / facing.max(0.25) {
            continue;
        }
        let rim = (q.truncate() - 0.5).abs().max_element() * 2.0;
        let w = f.sure[i] * smooth(0.22, 0.7, facing) * (1.0 - smooth(0.8, 0.97, rim));
        if w <= 0.0 {
            continue;
        }
        let near = w * (0.3 + 0.7 * mix1(&f.facing, n, p.x, p.y));
        let share = near.powi(10);
        let broad = near * near;
        tone += (at3(&f.tone, n / Q, q.truncate()) * broad).extend(broad);
        best = best.max(w);
        sum.color += mix4(&f.px, n, p.x, p.y) * share;
        let s = mix4(&f.slope, n, p.x, p.y);
        sum.slope += (ax[0] * s.x - ax[1] * s.y) * share;
        sum.small += (ax[0] * s.z - ax[1] * s.w) * share;
        sum.sure += share;
    }
    let sure = if sum.sure > 0.0 { smooth(0.02, 0.35, best) } else { 0.0 };
    let mut out = if sure > 0.0 {
        let k = sure / sum.sure;
        Add { color: sum.color * k + (tone.truncate() / tone.w * TONE * sure).extend(0.0), slope: sum.slope * k, small: sum.small * k, sure, own: sure }
    } else {
        Add { color: Vec4::ZERO, slope: Vec3::ZERO, small: Vec3::ZERO, sure: 0.0, own: 0.0 }
    };
    if sure < 0.98 && let Some(b) = borrow(fine, t, group) {
        let k = (1.0 - sure) * b.sure;
        out.color += b.color * k;
        out.slope += b.slope * k;
        out.small += b.small * k;
        out.sure += k;
    }
    if out.sure <= 0.0 {
        return None;
    }
    let k = 1.0 / out.sure;
    Some(Add { color: out.color * k, slope: out.slope * k, small: out.small * k, ..out })
}
/// A place that no close-up shows gets the grain of the same colour from a place that one does, a little weaker.
fn borrow(fine: &[(&Fine, [Vec3; 3])], t: &Texel, group: u8) -> Option<Add> {
    let n = SIDE as usize;
    let mut views: Vec<(f32, &(&Fine, [Vec3; 3]))> = fine.iter().map(|f| (t.normal.dot(f.1[2]), f)).filter(|f| f.0 > 0.3 && f.1.0.fit > 0.5).collect();
    views.sort_by(|a, b| b.0.total_cmp(&a.0));
    // mirrored at the rim, so that the grain goes on without a cut
    let fold = |x: f32| { let r = ((x - 0.06) / 0.88).rem_euclid(2.0); if r > 1.0 { (0.06 + (2.0 - r) * 0.88, -1.0) } else { (0.06 + r * 0.88, 1.0) } };
    for by in [vec2(0.0, 0.0), vec2(0.31, 0.17), vec2(-0.23, 0.37), vec2(0.43, -0.29), vec2(-0.41, -0.13), vec2(0.11, 0.53), vec2(0.71, 0.61)] {
        for (_, (f, ax)) in views.iter().take(5) {
            let q = f.close.project(ax, t.position).truncate() + by;
            let ((x, sx), (y, sy)) = (fold(q.x), fold(q.y));
            let (x, y) = (x * n as f32 - 0.5, y * n as f32 - 0.5);
            let i = y.round() as usize * n + x.round() as usize;
            if f.group[i] != group || f.sure[i] < 0.9 || f.facing[i] < 0.4 {
                continue;
            }
            let s = mix4(&f.slope, n, x, y);
            return Some(Add { color: mix4(&f.px, n, x, y), slope: ax[0] * s.x * sx - ax[1] * s.y * sy, small: ax[0] * s.z * sx - ax[1] * s.w * sy, sure: 0.75, own: 0.0 });
        }
    }
    None
}
/// Bring the detail of all close-ups onto the pictures of the model, `size` pixels per side. `amount` 0 to 1.
pub fn bring(m: &Model, groups: &Groups, fine: &[Fine], size: u32, amount: f32) -> Brought {
    let n = size as usize;
    let layout = Layout::new(m.mesh, size);
    let fine: Vec<(&Fine, [Vec3; 3])> = fine.iter().map(|f| (f, f.close.axes())).collect();
    let strength = amount / 0.7;
    let read = |i: &RgbaImage, uv: Vec2| { let c = sample(i, uv.x * i.width() as f32 - 0.5, (1.0 - uv.y) * i.height() as f32 - 0.5); c.0 };
    struct Place {
        lab: Vec3,
        shares: [f32; GROUPS],
        new: Vec3,
        slope: Vec3,
        /// brightness of the detail
        light: f32,
        sure: f32,
        own: f32,
    }
    let place = |i: usize, t: &Texel, shift: &[Vec3]| -> Place {
        let uv = vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32;
        let lab = to_lab(read(&m.maps.color, uv));
        let shares = groups.shares(lab);
        let tri = m.mesh.indices[t.tri as usize];
        let mix = |v: &[f32]| (0..3).map(|k| v[tri[k] as usize] * t.weights[k]).sum::<f32>().clamp(0.0, 1.0);
        let free = mix(m.free);
        let Some(a) = (free > 0.0).then(|| add(&fine, t, groups.nearest(lab) as u8)).flatten() else { return Place { lab, shares, new: lab, slope: Vec3::ZERO, light: 0.0, sure: 0.0, own: 0.0 } };
        let skins = &m.skins[m.part[t.tri as usize] as usize];
        let face = mix(m.face) * skins.iter().zip(&shares).filter(|(s, _)| s.living).map(|(_, w)| w).sum::<f32>();
        let sure = a.sure * free;
        let mut e = vec3(a.color.x * (1.0 - face) + a.color.w * face, a.color.y * (1.0 - face * 0.85), a.color.z * (1.0 - face * 0.85)) * strength * (1.0 - 0.35 * face);
        shift.iter().zip(&shares).for_each(|(s, w)| e -= *s * *w);
        e *= sure;
        // darker is also less colourful
        let k = ((lab.x + e.x).max(0.0) / lab.x.max(5.0)).clamp(0.7, 1.3);
        let new = vec3((lab.x + e.x).clamp(0.0, 100.0), lab.y * k + e.y, lab.z * k + e.z);
        Place { lab, shares, new, slope: (a.slope * (1.0 - face) + a.small * face * 0.65) * strength * sure, light: e.x, sure, own: a.own * free }
    };
    let step = (n / 700).max(1);
    // clamping bends the mean of a colour a little: measured on some of the pixels and taken off again
    let drift = |shift: &[Vec3]| -> Vec<(Vec3, f32)> {
        let sums: Vec<Vec<Vec4>> = (0..n).into_par_iter().step_by(step).map(|y| {
            let mut s = vec![Vec4::ZERO; groups.len()];
            for i in (y * n + y % step..(y + 1) * n).step_by(step) {
                let Some(t) = layout.texel(i, Vec2::ZERO) else { continue };
                let p = place(i, &t, shift);
                if p.sure > 0.0 { s.iter_mut().zip(&p.shares).for_each(|(s, w)| *s += (p.new - p.lab).extend(1.0) * *w) }
            }
            s
        }).collect();
        (0..groups.len()).map(|g| { let s: Vec4 = sums.iter().map(|s| s[g]).sum(); if s.w > 1.0 { (s.truncate() / s.w, s.w) } else { (Vec3::ZERO, 0.0) } }).collect()
    };
    let shift: Vec<Vec3> = drift(&[]).into_iter().map(|d| d.0).collect();
    let moved = drift(&shift).into_iter().map(|d| d.0.length()).collect();
    // colour, normal, then roughness and metal in one: bytes, so that a large texture needs little memory
    let texels: Vec<([u8; 4], [u8; 4], [u8; 2])> = (0..n * n)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let Some(t) = layout.texel(i, Vec2::ZERO) else { return Default::default() };
            let uv = vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32;
            let p = place(i, &t, &shift);
            let skin = &m.skins[m.part[t.tri as usize] as usize];
            let (mut finish, mut told, mut grain, mut relief) = (Vec2::ZERO, 0.0, 0.0, 0.0);
            for (s, w) in skin.iter().zip(&p.shares) {
                if let Some((r, m)) = s.finish {
                    finish += vec2(r, m) * *w;
                    told += w;
                }
                grain += s.grain * w;
                relief += s.relief * w;
            }
            let free = { let tri = m.mesh.indices[t.tri as usize]; (0..3).map(|k| m.free[tri[k] as usize] * t.weights[k]).sum::<f32>().clamp(0.0, 1.0) };
            let own = vec2(read(&m.maps.roughness, uv)[0] as f32, read(&m.maps.metallic, uv)[0] as f32) / 255.0;
            // fully rough everywhere means that nobody has thought about it
            let blank = smooth(0.82, 0.92, own.x) * told * free;
            let rm = if told > 0.0 { own.lerp(finish / told, blank) } else { own };
            let rough = (rm.x - p.light * 0.01 * grain).clamp(0.12, 1.0);
            let rough = if p.sure > 0.0 { rough } else { rm.x };
            let bytes = |v: Vec2| [(v.x * 255.0).round() as u8, (v.y * 255.0).round() as u8];
            let c = if p.sure > 0.0 { from_lab(p.new) } else { let c = read(&m.maps.color, uv); [c[0], c[1], c[2]] };
            let e = read(&m.maps.normal, uv);
            let normal = if p.sure > 0.0 {
                let e = vec3(e[0] as f32, e[1] as f32, e[2] as f32) / 127.5 - 1.0;
                let g = p.slope * relief;
                let w = (t.tangent * e.x + t.bitangent * e.y + t.normal * e.z).normalize_or(t.normal) - (g - t.normal * t.normal.dot(g));
                let e = vec3(w.dot(t.tangent), w.dot(t.bitangent), w.dot(t.normal).max(0.05)).normalize() * 0.5 + 0.5;
                [e.x, e.y, e.z].map(|v| (v * 255.0).round() as u8)
            } else {
                [e[0], e[1], e[2]]
            };
            ([c[0], c[1], c[2], if p.own > 0.3 { 255 } else { 128 }], [normal[0], normal[1], normal[2], 255], bytes(vec2(rough, rm.y)))
        })
        .collect();
    drop(fine);
    let used = texels.par_iter().filter(|t| t.0[3] > 0).count().max(1);
    let shown = texels.par_iter().filter(|t| t.0[3] == 255).count() as f32 / used as f32;
    drop(layout);
    let picture = |of: &(dyn Fn(&([u8; 4], [u8; 4], [u8; 2])) -> [u8; 3] + Sync)| -> Vec<Vec4> {
        let mut p: Vec<Vec4> = texels.par_iter().map(|t| if t.0[3] == 0 { Vec4::ZERO } else { let c = of(t); vec4(c[0] as f32, c[1] as f32, c[2] as f32, 1.0) }).collect();
        spread(&mut p, n);
        p
    };
    let write = |p: &[Vec4], of: fn(&Vec4) -> [f32; 3]| -> RgbaImage {
        let mut out = RgbaImage::new(size, size);
        out.par_chunks_exact_mut(n * 4).enumerate().for_each(|(y, row)| for (x, o) in row.chunks_exact_mut(4).enumerate() { let c = of(&p[(n - 1 - y) * n + x]).map(|v| v.round() as u8); o.copy_from_slice(&[c[0], c[1], c[2], 255]) });
        out
    };
    let color = write(&picture(&|t| [t.0[0], t.0[1], t.0[2]]), |v| [v.x, v.y, v.z]);
    let normal = write(&picture(&|t| [t.1[0], t.1[1], t.1[2]]), |v| [v.x, v.y, v.z]);
    let both = picture(&|t| [t.2[0], t.2[1], 0]);
    Brought { maps: Maps { color, normal, roughness: write(&both, |v| [v.x; 3]), metallic: write(&both, |v| [v.y; 3]) }, shown, moved }
}
