//! The picture model sometimes moves or zooms what it redraws a little. Outlines tell where everything went.

use super::*;

/// Pixels per side for the comparison, and the net of places that may each move by themselves.
const N: usize = 512;
const STEP: usize = 32;
const NET: usize = N / STEP + 1;

/// Where the places of a picture are in the one that was drawn after it.
pub struct Warp {
    /// per knot of the net: way to go (part of the picture), and how well the outlines meet there
    net: Vec<Vec3>,
    /// how well both fit as a whole, 0 to 1
    pub fit: f32,
    /// nothing moved
    pub still: bool,
    /// likeness of the outlines, and how far everything together moved, in parts of the picture
    pub like: f32,
    pub moved: f32,
}
impl Warp {
    /// Place in the drawing for a place in the picture (0 to 1), and how sure that is.
    pub fn at(&self, p: Vec2) -> (Vec2, f32) {
        let q = (p * (NET - 1) as f32).clamp(Vec2::ZERO, Vec2::splat(NET as f32 - 1.001));
        let (i, f) = (q.x as usize + q.y as usize * NET, q.fract());
        let v = self.net[i].lerp(self.net[i + 1], f.x).lerp(self.net[i + NET].lerp(self.net[i + NET + 1], f.x), f.y);
        (p + v.truncate(), v.z)
    }
}
/// How strong the outlines are, the same for weak and strong contrasts.
fn edges(lab: &[Vec3], n: usize) -> Vec<f32> {
    let k = n / N;
    let small = |of: fn(&Vec3) -> f32| -> Vec<f32> { let v: Vec<f32> = (0..N * N).into_par_iter().map(|i| (0..k * k).map(|j| of(&lab[(i / N * k + j / k) * n + i % N * k + j % k])).sum::<f32>() / (k * k) as f32).collect(); soft(&v, N, 1.6) };
    let c = [small(|c| c.x), small(|c| c.y * 0.7), small(|c| c.z * 0.7)];
    (0..N * N)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % N, i / N);
            if x == 0 || y == 0 || x == N - 1 || y == N - 1 {
                return 0.0;
            }
            let g = c.iter().map(|c| (c[i + 1] - c[i - 1]).powi(2) + (c[i + N] - c[i - N]).powi(2)).sum::<f32>().sqrt();
            g / (g + 4.0)
        })
        .collect()
}
fn half(a: &[f32], n: usize) -> Vec<f32> {
    let m = n / 2;
    (0..m * m).map(|i| { let j = i / m * 2 * n + i % m * 2; (a[j] + a[j + 1] + a[j + n] + a[j + n + 1]) * 0.25 }).collect()
}
fn pick(a: &[f32], n: usize, p: Vec2) -> f32 {
    if !(p.x >= 0.0 && p.y >= 0.0 && p.x < n as f32 - 1.0 && p.y < n as f32 - 1.0) {
        return 0.0;
    }
    let (i, f) = (p.y as usize * n + p.x as usize, p.fract());
    let (u, d) = (a[i] + (a[i + 1] - a[i]) * f.x, a[i + n] + (a[i + n + 1] - a[i + n]) * f.x);
    u + (d - u) * f.y
}
/// Likeness of pairs with weights: 1 = the same up to strength.
#[derive(Clone, Copy, Default)]
struct Sums([f64; 6]);
impl Sums {
    fn add(&mut self, a: f32, b: f32, w: f32) {
        let (a, b, w) = (a as f64, b as f64, w as f64);
        [w, w * a, w * b, w * a * a, w * b * b, w * a * b].iter().zip(&mut self.0).for_each(|(v, s)| *s += v);
    }
    /// likeness, and how much there is to see in the first one
    fn like(&self) -> (f32, f32) {
        let [w, a, b, aa, bb, ab] = self.0;
        if w <= 0.0 {
            return (0.0, 0.0);
        }
        let (va, vb) = ((aa / w - (a / w).powi(2)).max(0.0), (bb / w - (b / w).powi(2)).max(0.0));
        (((ab / w - a * b / (w * w)) / (va * vb).sqrt().max(1e-6)) as f32, va.sqrt() as f32)
    }
}
/// Likeness when the drawing is larger by `s.x` (0 = the same size) and moved by `s.y`, `s.z` parts of the picture.
fn whole(a: &[f32], b: &[f32], n: usize, s: Vec3) -> f32 {
    let mid = n as f32 * 0.5;
    let mut sum = Sums::default();
    let edge = n / 24;
    for y in edge..n - edge {
        for x in edge..n - edge {
            let p = vec2(x as f32, y as f32);
            sum.add(a[y * n + x], pick(b, n, (p - mid) * (1.0 + s.x) + mid + vec2(s.y, s.z) * n as f32), 1.0);
        }
    }
    // of two that are as good the one that changes less
    sum.like().0 - 0.1 * s.abs().max_element()
}

pub fn register(before: &[Vec3], after: &[Vec3], n: usize) -> Warp {
    let (a, b) = (edges(before, n), edges(after, n));
    let mut levels = vec![(a, b)];
    let mut m = N;
    while m > 64 {
        let (a, b) = levels.last().unwrap();
        levels.push((half(a, m), half(b, m)));
        m /= 2;
    }
    // everything together: coarse and wide first, then finer and finer around the best
    let (a, b) = levels.last().unwrap();
    let mut tries: Vec<Vec3> = (-8..=8).flat_map(|s| (-7..=7).flat_map(move |x| (-7..=7).map(move |y| vec3(s as f32 * 0.02, x as f32 / 64.0, y as f32 / 64.0)))).collect();
    tries.sort_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
    let best = |a: &[f32], b: &[f32], m: usize, tries: &[Vec3]| -> (f32, Vec3) {
        let likes: Vec<f32> = tries.par_iter().map(|t| whole(a, b, m, *t)).collect();
        tries.iter().zip(likes).fold((f32::MIN, Vec3::ZERO), |top, (t, l)| if l > top.0 { (l, *t) } else { top })
    };
    let (mut fit, mut all) = best(a, b, m, &tries);
    for (a, b) in levels.iter().rev().skip(1) {
        m *= 2;
        for step in [1.0, 0.5] {
            let d = step / m as f32;
            let near: Vec<Vec3> = std::iter::once(all).chain((0..125).map(|i| all + vec3((i % 5) as f32 - 2.0, (i / 5 % 5) as f32 - 2.0, (i / 25) as f32 - 2.0) * vec3(2.0, 1.0, 1.0) * d)).collect();
            (fit, all) = best(a, b, m, &near);
        }
    }
    // stripes and grain look alike a little further on: it has to be clearly better there
    let here = whole(&levels[0].0, &levels[0].1, N, Vec3::ZERO);
    if here + 0.03 > fit {
        (fit, all) = (here, Vec3::ZERO);
    }
    // then each place by itself
    let (a, b) = &levels[0];
    let base = |x: usize, y: usize| { let p = vec2(x as f32, y as f32); (p - 256.0) * (1.0 + all.x) + 256.0 + vec2(all.y, all.z) * N as f32 };
    let moved: Vec<f32> = (0..N * N).into_par_iter().map(|i| pick(b, N, base(i % N, i / N))).collect();
    const R: isize = 36;
    let bell: Vec<f32> = (-R..=R).map(|i| (-((i * i) as f32) / (2.0 * 16.0 * 16.0)).exp()).collect();
    let knot = |k: usize, by: (isize, isize)| -> (f32, f32) {
        let (cx, cy) = ((k % NET * STEP) as isize, (k / NET * STEP) as isize);
        let mut sum = Sums::default();
        for dy in (-R..=R).step_by(2) {
            let (y, v) = (cy + dy, cy + dy + by.1);
            if y < 0 || v < 0 || y >= N as isize || v >= N as isize { continue }
            for dx in (-R..=R).step_by(2) {
                let (x, u) = (cx + dx, cx + dx + by.0);
                if x < 0 || u < 0 || x >= N as isize || u >= N as isize { continue }
                sum.add(a[y as usize * N + x as usize], moved[v as usize * N + u as usize], bell[(dx + R) as usize] * bell[(dy + R) as usize]);
            }
        }
        sum.like()
    };
    let found: Vec<(Vec2, f32)> = (0..NET * NET)
        .into_par_iter()
        .map(|k| {
            let (here, much) = knot(k, (0, 0));
            if much < 0.04 {
                return (Vec2::ZERO, 0.0);
            }
            let mut top = (here + 0.04, (0, 0));
            for step in [3isize, 1] {
                let from = top.1;
                for i in 0..49 {
                    let by = (from.0 + (i % 7 - 3) * step, from.1 + (i / 7 - 3) * step);
                    let l = knot(k, by).0 - 0.004 * ((by.0 * by.0 + by.1 * by.1) as f32).sqrt();
                    if l > top.0 { top = (l, by) }
                }
            }
            (vec2(top.1.0 as f32, top.1.1 as f32), smooth(0.25, 0.6, top.0) * smooth(0.04, 0.1, much))
        })
        .collect();
    // neighbours move together
    let around = |k: usize, of: &dyn Fn(usize) -> (Vec2, f32), reach: isize| -> (Vec2, f32) {
        let (x, y) = ((k % NET) as isize, (k / NET) as isize);
        let mut sum = Vec3::ZERO;
        for (i, j) in (-reach..=reach).flat_map(|j| (-reach..=reach).map(move |i| (i, j))) {
            let (u, v) = (x + i, y + j);
            if u < 0 || v < 0 || u >= NET as isize || v >= NET as isize { continue }
            let (d, w) = of(v as usize * NET + u as usize);
            let w = w * (-((i * i + j * j) as f32) / (reach * reach) as f32).exp();
            sum += (d * w).extend(w);
        }
        if sum.z > 1e-4 { (sum.truncate() / sum.z, sum.z) } else { (Vec2::ZERO, 0.0) }
    };
    // one that goes elsewhere than all around it is a mistake
    let kept: Vec<(Vec2, f32)> = (0..NET * NET).map(|k| { let m = around(k, &|i| found[i], 2).0; let off = found[k].0.distance(m); (found[k].0, found[k].1 * (1.0 - smooth(2.0, 5.0, off))) }).collect();
    let way: Vec<Vec2> = (0..NET * NET).map(|k| around(k, &|i| kept[i], 2).0).collect();
    let still = way.iter().all(|w| w.abs().max_element() < 0.8) && (all.x * 256.0).abs() + all.y.abs().max(all.z.abs()) * (N as f32) < 0.8;
    let net = (0..NET * NET)
        .into_par_iter()
        .map(|k| {
            let w = way[k];
            let (l, much) = knot(k, (w.x.round() as isize, w.y.round() as isize));
            // where there is nothing to compare nothing can be doubled
            let sure = 1.0 - smooth(0.03, 0.09, much) * (1.0 - smooth(0.12, 0.4, l));
            let p = vec2((k % NET) as f32, (k / NET) as f32) * STEP as f32;
            let to = (p - 256.0) * (1.0 + all.x) + 256.0 + vec2(all.y, all.z) * N as f32 + w;
            (if still { Vec2::ZERO } else { (to - p) / N as f32 }).extend(sure)
        })
        .collect();
    Warp { net, fit: smooth(0.2, 0.4, fit), still, like: fit, moved: all.x.abs() * 0.4 + vec2(all.y, all.z).length() }
}
/// Smooth curve through four neighbours in each direction: keeps fine lines sharp.
pub fn cubic(a: &[Vec3], n: usize, p: Vec2) -> Vec3 {
    let (i, f) = (p.floor(), p.fract());
    let w = |t: f32| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
    let (wx, wy) = (w(f.x), w(f.y));
    let at = |v: f32| v.clamp(0.0, n as f32 - 1.0) as usize;
    (0..4).map(|k| { let row = at(i.y + k as f32 - 1.0) * n; (0..4).map(|j| a[row + at(i.x + j as f32 - 1.0)] * wx[j]).sum::<Vec3>() * wy[k] }).sum()
}
