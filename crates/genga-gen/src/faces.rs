//! Heads. Outlines do not say whether eyes and nose are where they should be, so two pictures of one head
//! are also compared inside, and the face of a picture that somebody gave can go onto the one that was
//! painted after it.

use crate::{
    paint::{Grid, at, blur, from_lab, shrink, smooth, to_lab},
    picture::sample,
};
use image::RgbaImage;
use genga_core::glam::{Mat2, Vec2, Vec3, Vec4, vec2, vec4};
use rayon::prelude::*;

/// Rows that a head has where two are compared.
const H: usize = 160;

/// Where the head is, in parts of the picture's side.
#[derive(Clone, Copy, Debug)]
pub struct Head {
    pub lo: Vec2,
    pub hi: Vec2,
}
/// The head is what is above the narrowest place under the top: the neck, or a chin above shoulders. For a
/// picture with a cut-out where the figure stands.
pub fn head(i: &RgbaImage) -> Option<Head> {
    let n = 256;
    let on: Vec<bool> = shrink(i, n).iter().map(|p| p.w > 0.0).collect();
    let any = |y: usize| on[y * n..(y + 1) * n].iter().any(|m| *m);
    let (top, end) = ((0..n).find(|y| any(*y))?, (0..n).rev().find(|y| any(*y))? + 1);
    let tall = end - top;
    if tall < n / 5 {
        return None;
    }
    let upper: Vec<usize> = (top * n..(top + tall / 3) * n).filter(|i| on[*i]).map(|i| i % n).collect();
    let middle = upper.iter().sum::<usize>() / upper.len().max(1);
    // the part of a row that the middle is in, or that is nearest to it
    let run = |y: usize| -> Option<usize> {
        let x = (0..n).filter(|x| on[y * n + x]).min_by_key(|x| x.abs_diff(middle))?;
        let left = (0..x).rev().take_while(|x| on[y * n + x]).count();
        Some(left + (x..n).take_while(|x| on[y * n + x]).count())
    };
    // two ears or horns are not the head yet: it starts where they have come together
    let row = top + tall / 12;
    let parts = (1..n).filter(|x| on[row * n + x] && !on[row * n + x - 1]).count();
    let full = (0..tall * 35 / 100).filter_map(|k| run(top + k)).max().unwrap_or(0);
    let start = if parts > 1 { (0..tall * 35 / 100).find(|k| run(top + k).is_some_and(|w| w * 5 > full * 4)).unwrap_or(0) } else { 0 };
    let (mut widest, mut best) = (0, (f32::MAX, 0));
    for k in start..tall * 55 / 100 {
        let Some(w) = run(top + k) else { continue };
        // further down a waist is narrow too
        let narrow = w as f32 / widest.max(1) as f32 + 0.6 * k as f32 / tall as f32;
        if k > start + tall / 10 && narrow < best.0 {
            best = (narrow, k);
        }
        widest = widest.max(w);
    }
    let neck = top + best.1.max(tall / 10);
    // without what is beside the head and does not touch it
    let mut seen = vec![false; n * n];
    let start = (top..neck).find_map(|y| (0..n).filter(|x| on[y * n + x]).min_by_key(|x| x.abs_diff(middle)).map(|x| y * n + x))?;
    let mut open = vec![start];
    let (mut lo, mut hi) = (n, 0);
    while let Some(i) = open.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let (x, y) = (i % n, i / n);
        (lo, hi) = (lo.min(x), hi.max(x + 1));
        let near = [(x > 0).then(|| i - 1), (x + 1 < n).then(|| i + 1), (y > top).then(|| i.wrapping_sub(n)), (y + 1 < neck).then(|| i + n)];
        open.extend(near.into_iter().flatten().filter(|j| on[*j] && !seen[*j]));
    }
    let k = n as f32;
    Some(Head { lo: vec2(lo as f32, top as f32) / k, hi: vec2(hi as f32, neck as f32) / k })
}

/// Two pictures compared in cells of `STEP` pixels.
struct Cells {
    /// how alike they are, 0..1: details with details, each may be off by a little
    score: f32,
    /// how much there is to compare: the average difference from the colour around, in Lab units
    detail: f32,
    lo: [usize; 2],
    size: [usize; 2],
    /// where the second one shows the same, in pixels (x, y), how alike it is there (z), and how much there is to see (w)
    all: Vec<Vec4>,
}
const STEP: usize = 8;
/// What is in the box of the head in `a`, looked for in `b`, both `n` pixels wide and high.
fn compare(a: &Grid, b: &Grid, n: usize, head: &Head) -> Cells {
    let r = STEP as i32;
    let tall = ((head.hi.y - head.lo.y) * n as f32) as usize;
    let sharp = |g: &Grid| -> Grid {
        let low = blur(g, n, (tall / 12).max(2));
        g.iter().zip(&low).map(|(p, l)| if p.w > 0.0 { vec4((p.x - l.x) * 0.7, p.y - l.y, p.z - l.z, 1.0) } else { Vec4::ZERO }).collect()
    };
    let (a, b) = (sharp(a), sharp(b));
    let lo = [head.lo.x, head.lo.y].map(|v| (v * n as f32) as usize);
    let hi = [head.hi.x, head.hi.y].map(|v| ((v * n as f32) as usize).min(n));
    let size = [0, 1].map(|k| (hi[k].saturating_sub(lo[k]) / STEP).max(1));
    let all: Vec<Vec4> = (0..size[0] * size[1])
        .into_par_iter()
        .map(|i| {
            let (cx, cy) = ((lo[0] + i % size[0] * STEP + STEP / 2) as i32, (lo[1] + i / size[0] * STEP + STEP / 2) as i32);
            let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x < n as i32 && y < n as i32;
            let points: Vec<(i32, i32, Vec3)> = (-r..r).flat_map(|v| (-r..r).map(move |u| (cx + u, cy + v))).filter(|(x, y)| inside(*x, *y)).map(|(x, y)| (x, y, a[y as usize * n + x as usize])).filter(|p| p.2.w > 0.0).map(|(x, y, p)| (x, y, p.truncate())).collect();
            if points.len() < (r * r * 28 / 10) as usize {
                return Vec4::ZERO;
            }
            let own: f32 = points.iter().map(|p| p.2.length_squared()).sum();
            let mut best = vec4(0.0, 0.0, -1.0, (own / points.len() as f32).sqrt().min(12.0));
            for dy in (-2 * r..=2 * r).step_by(2) {
                for dx in (-2 * r..=2 * r).step_by(2) {
                    let (mut both, mut other) = (0.0, 0.0);
                    for (x, y, p) in &points {
                        if inside(x + dx, y + dy) {
                            let q = b[(y + dy) as usize * n + (x + dx) as usize].truncate();
                            both += p.dot(q);
                            other += q.length_squared();
                        }
                    }
                    let far = vec2(dx as f32, dy as f32).length() / (2 * r) as f32;
                    let like = both / (own * other + 1e-3).sqrt() - 0.15 * far;
                    if like > best.z {
                        (best.x, best.y, best.z) = (dx as f32, dy as f32, like);
                    }
                }
            }
            best
        })
        .collect();
    let (sum, n) = all.iter().fold((0.0, 0.0), |s, c| (s.0 + c.z.max(0.0) * c.w, s.1 + c.w));
    let there = all.iter().filter(|c| c.w > 0.0).count().max(1) as f32;
    Cells { score: if n > 0.0 { sum / n } else { 0.0 }, detail: n / there, lo, size, all }
}
/// So many pixels wide the pictures are looked at, that the head has `H` rows.
fn side(head: &Head, rows: usize, most: u32) -> usize {
    ((rows as f32 / (head.hi.y - head.lo.y).max(0.05)) as usize).clamp(128, most.max(128) as usize)
}
/// How alike two pictures in one frame are inside the head that the first one shows, 0..1: a painted view and
/// the model seen from there. One head painted twice reaches 0.7 and more, a second nose or a head that is
/// turned stays under 0.6. Nothing when the head is plain.
pub fn alike(view: &RgbaImage, model: &RgbaImage) -> Option<f32> {
    let head = head(view)?;
    let n = side(&head, H, view.width());
    let (a, b) = (shrink(view, n), shrink(model, n));
    // also the other way round: what only the model has is as wrong as what it lacks
    let (x, y) = (compare(&a, &b, n, &head), compare(&b, &a, n, &head));
    (x.detail > 1.5).then_some(x.score.min(y.score))
}

/// Where a point of one picture is in the other: larger, turned and moved, in parts of the picture's side.
#[derive(Clone, Copy, Debug)]
struct Turn {
    from: Vec2,
    to: Vec2,
    scale: f32,
    angle: f32,
}
impl Turn {
    fn of(&self, p: Vec2) -> Vec2 {
        self.to + Mat2::from_angle(self.angle) * (p - self.from) * self.scale
    }
}
/// Colour and outline as one thing to compare.
fn feature(p: Vec4) -> Vec4 {
    if p.w > 0.5 { vec4(p.x * 0.7, p.y, p.z, 40.0) } else { vec4(35.0, 0.0, 0.0, 0.0) }
}
/// How well a list of features fits another one, -1..1.
fn fits(a: &[Vec4], b: impl Iterator<Item = Vec4>) -> f32 {
    let (mut s, mut ss, mut t, mut tt, mut st) = (Vec4::ZERO, 0.0, Vec4::ZERO, 0.0, 0.0);
    for (p, q) in a.iter().zip(b) {
        s += *p;
        t += q;
        ss += p.length_squared();
        tt += q.length_squared();
        st += p.dot(q);
    }
    let n = a.len().max(1) as f32;
    (st - s.dot(t) / n) / ((ss - s.length_squared() / n) * (tt - t.length_squared() / n)).max(1e-3).sqrt()
}
/// The head of one picture in another one.
fn find(front: &RgbaImage, head: &Head, given: &RgbaImage) -> Option<(Turn, f32)> {
    let middle = (head.lo + head.hi) * 0.5;
    // points of the head and a little around it, not below it
    let points = |rows: usize| -> (usize, Vec<(Vec2, Vec4)>) {
        let n = side(head, rows, front.width());
        let g = shrink(front, n);
        let on = |x: i32, y: i32| x >= 0 && y >= 0 && x < n as i32 && y < n as i32 && g[y as usize * n + x as usize].w > 0.0;
        let [lo, hi] = [head.lo, head.hi].map(|p| (p * n as f32).as_ivec2());
        let near = |x: i32, y: i32| (-2..=2).any(|a| (-2..=2).any(|b| on(x + a, y + b)));
        let list = (lo.y - 2..hi.y).flat_map(|y| (lo.x - 2..hi.x + 2).map(move |x| (x, y))).filter(|(x, y)| near(*x, *y));
        (n, list.map(|(x, y)| (vec2(x as f32 + 0.5, y as f32 + 0.5) / n as f32, feature(if on(x, y) { g[y as usize * n + x as usize] } else { Vec4::ZERO }))).collect())
    };
    let look = |g: &Grid, n: usize, p: Vec2| if p.cmpgt(Vec2::ZERO).all() && p.cmplt(Vec2::ONE).all() { feature(at(g, n, p.x, p.y)) } else { feature(Vec4::ZERO) };
    let score = |g: &Grid, n: usize, own: &[(Vec2, Vec4)], colors: &[Vec4], t: &Turn| fits(colors, own.iter().map(|p| look(g, n, t.of(p.0))));
    let tall = |i: &RgbaImage| { let (mut lo, mut hi) = (f32::MAX, 0.0f32); i.enumerate_pixels().filter(|(_, _, p)| p[3] > 127).for_each(|(_, y, _)| (lo, hi) = (lo.min(y as f32), hi.max(y as f32))); (hi - lo) / i.height() as f32 };
    let usual = tall(given) / tall(front).max(0.01);
    let (n, own) = points(16);
    let colors: Vec<Vec4> = own.iter().map(|p| p.1).collect();
    let mut tries = vec![];
    for scale in [0.5, 0.59, 0.7, 0.84, 1.0, 1.19, 1.41, 1.68, 2.0] {
        for angle in [-20f32, -10.0, 0.0, 10.0, 20.0] {
            tries.push((scale * usual, angle.to_radians()));
        }
    }
    // the given picture once per size, in steps of the points
    let mut top: Vec<(f32, Turn)> = tries
        .par_iter()
        .flat_map_iter(|(scale, angle)| {
            let m = ((n as f32 / scale) as usize).clamp(16, 640);
            let g = shrink(given, m);
            let mut best = vec![];
            for y in 0..m {
                for x in 0..m {
                    let to = vec2(x as f32 + 0.5, y as f32 + 0.5) / m as f32;
                    if g[y * m + x].w > 0.0 {
                        let t = Turn { from: middle, to, scale: *scale, angle: *angle };
                        best.push((score(&g, m, &own, &colors, &t), t));
                    }
                }
            }
            best.sort_by(|a, b| b.0.total_cmp(&a.0));
            best.truncate(3);
            best
        })
        .collect();
    for (rows, larger, turned, moved, keep) in [(40, 0.08, 6f32, 1.0, 8), (80, 0.03, 2.5, 1.0, 3)] {
        top.sort_by(|a, b| b.0.total_cmp(&a.0));
        top.truncate(keep);
        let (n, own) = points(rows);
        let colors: Vec<Vec4> = own.iter().map(|p| p.1).collect();
        top = top
            .into_par_iter()
            .map(|(_, t)| {
                let m = ((n as f32 / t.scale) as usize).clamp(16, given.width().max(16) as usize);
                let g = shrink(given, m);
                let mut best = (score(&g, m, &own, &colors, &t), t);
                for _ in 0..4 {
                    let (old, b) = best;
                    for k in 0..81 {
                        let d = [k % 3, k / 3 % 3, k / 9 % 3, k / 27].map(|v| v as f32 - 1.0);
                        let t = Turn { scale: b.scale * (1.0 + d[0] * larger), angle: b.angle + (d[1] * turned).to_radians(), to: b.to + vec2(d[2], d[3]) * moved / m as f32, ..b };
                        let s = score(&g, m, &own, &colors, &t);
                        if s > best.0 {
                            best = (s, t);
                        }
                    }
                    if best.0 <= old {
                        break;
                    }
                }
                best
            })
            .collect();
    }
    top.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|(s, t)| (t, s))
}
/// A head that is alike by so much looks nearly the same way.
pub const SAME: f32 = 0.7;
/// The painted view of a figure with the face of the picture it was painted after, when the head in there looks
/// nearly the same way. With how alike the two are; no picture when that is too little.
pub fn face_of(front: &RgbaImage, given: &RgbaImage) -> Option<(Option<RgbaImage>, f32)> {
    let head = head(front)?;
    let (turn, _) = find(front, &head, given)?;
    let n = side(&head, H, front.width());
    let own = shrink(front, n);
    let m = ((n as f32 / turn.scale) as usize).clamp(16, given.width().max(16) as usize);
    let g = shrink(given, m);
    let over: Grid = (0..n * n).into_par_iter().map(|i| { let p = turn.of(vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32); if p.cmpgt(Vec2::ZERO).all() && p.cmplt(Vec2::ONE).all() { let c = at(&g, m, p.x, p.y); if c.w > 0.5 { c } else { Vec4::ZERO } } else { Vec4::ZERO } }).collect();
    let cells = compare(&own, &over, n, &head);
    if cells.score < SAME {
        return Some((None, cells.score));
    }
    // cell by cell where to look, and whether to believe it: a plain place says little by itself
    let [w, h] = cells.size;
    let cell = |x: i32, y: i32| cells.all[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize];
    let near = |x: i32, y: i32, wide: i32| -> Vec4 {
        let (mut sum, mut all) = (Vec4::ZERO, 1e-3);
        for b in -wide..=wide {
            for a in -wide..=wide {
                let c = cell(x + a, y + b);
                let k = c.w * c.w.min(4.0) * (-((a * a + b * b) as f32) / (wide * wide) as f32).exp();
                sum += vec4(c.x, c.y, c.z.max(0.0), 0.0) * k * vec4(c.z.max(0.0), c.z.max(0.0), 1.0, 0.0);
                all += k;
            }
        }
        let like = sum.z / all;
        vec4(sum.x / (sum.z + 1e-3), sum.y / (sum.z + 1e-3), like, 1.0)
    };
    let field: Vec<Vec4> = (0..w * h).map(|i| near((i % w) as i32, (i / w) as i32, 3)).collect();
    let field = |p: Vec2| -> Vec4 {
        let q = (p * n as f32 - vec2(cells.lo[0] as f32, cells.lo[1] as f32)) / STEP as f32 - 0.5;
        let f = q - q.floor();
        let of = |a: i32, b: i32| field[(q.y as i32 + b).clamp(0, h as i32 - 1) as usize * w + (q.x as i32 + a).clamp(0, w as i32 - 1) as usize];
        of(0, 0).lerp(of(1, 0), f.x).lerp(of(0, 1).lerp(of(1, 1), f.x), f.y)
    };
    let place = |p: Vec2, f: Vec4| turn.of(p + vec2(f.x, f.y) / n as f32);
    // nothing near the outline of either: hair and ears stay as they were painted
    let calm = |g: &Grid, n: usize, r: usize| -> Grid { let low = blur(&g.iter().map(|p| vec4(p.w, 0.0, 0.0, 1.0)).collect(), n, r); low.iter().map(|p| vec4(smooth(0.9, 1.0, p.x), 0.0, 0.0, 1.0)).collect() };
    let (calm_own, calm_given) = (calm(&own, n, H / 40), calm(&g, m, ((H / 40) as f32 * m as f32 / n as f32 * turn.scale).max(1.0) as usize));
    let (soft_own, soft_over) = (blur(&own, n, H / 10), blur(&g, m, ((H / 10) as f32 * m as f32 / n as f32 * turn.scale).max(1.0) as usize));
    let much = |p: Vec2| -> (f32, Vec2) {
        let f = field(p);
        let q = place(p, f);
        if !(q.cmpgt(Vec2::ZERO).all() && q.cmplt(Vec2::ONE).all()) {
            return (0.0, q);
        }
        let y = (p.y - head.lo.y) / (head.hi.y - head.lo.y);
        let d = at(&soft_own, n, p.x, p.y) - at(&soft_over, m, q.x, q.y);
        let color = vec2(d.y, d.z).length() + 0.5 * d.x.abs();
        (smooth(0.45, 0.7, f.z) * at(&calm_own, n, p.x, p.y).x * at(&calm_given, m, q.x, q.y).x * (1.0 - smooth(0.85, 1.0, y)) * (1.0 - smooth(26.0, 44.0, color)), q)
    };
    let size = front.width();
    let px = |c: Vec2, i: &RgbaImage| sample(i, c.x * i.width() as f32 - 0.5, c.y * i.height() as f32 - 0.5);
    let [lo, hi] = [head.lo, head.hi].map(|p| (p * size as f32).max(Vec2::ZERO).as_uvec2());
    let rows: Vec<Vec<(f32, Vec3, Vec3)>> = (lo.y..hi.y.min(front.height())).into_par_iter().map(|y| (lo.x..hi.x.min(size)).map(|x| {
        let (k, q) = much(vec2(x as f32 + 0.5, y as f32 + 0.5) / size as f32);
        if k <= 0.0 { (0.0, Vec3::ZERO, Vec3::ZERO) } else { (k, to_lab(px(q, given).0), to_lab(front.get_pixel(x, y).0)) }
    }).collect()).collect();
    // one tone for the whole face, or its border is seen
    let (tone, all) = rows.iter().flatten().fold((Vec3::ZERO, 1e-3), |s, (k, a, b)| (s.0 + (*b - *a) * *k, s.1 + k));
    let tone = tone / all;
    let mut out = front.clone();
    for (y, row) in rows.iter().enumerate() {
        for (x, (k, new, old)) in row.iter().enumerate().filter(|(_, p)| p.0 > 0.0) {
            let c = from_lab(old.lerp(*new + tone, *k));
            out.get_pixel_mut(lo.x + x as u32, lo.y + y as u32).0[..3].copy_from_slice(&c);
        }
    }
    Some((Some(out), cells.score))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A figure on two legs, `k` times as large, moved by `by`. `eyes`: their colour; `turned`: the face looks to
    /// the side, with a second nose at the edge of the head.
    fn figure(k: f32, by: Vec2, eyes: [u8; 3], turned: bool) -> RgbaImage {
        let n = 640;
        RgbaImage::from_fn(n, n, |x, y| {
            let p = (vec2(x as f32, y as f32) - by) / k;
            let round = |c: Vec2, r: f32| p.distance(c) < r;
            let side = if turned { 34.0 } else { 0.0 };
            let head = round(vec2(256.0, 120.0), 70.0);
            let c = if head && round(vec2(228.0 + side, 112.0), 6.0) || head && round(vec2(284.0 + side, 112.0), 6.0) {
                [15, 15, 20]
            } else if head && (round(vec2(228.0 + side, 112.0), 15.0) || round(vec2(284.0 + side, 112.0), 15.0)) {
                eyes
            } else if head && round(vec2(256.0 + side, 140.0), 8.0) || turned && head && round(vec2(196.0, 140.0), 9.0) {
                [150, 60, 40]
            } else if head && p.y < 82.0 + 8.0 * (p.x * 0.09).sin() {
                [90, 50, 30]
            } else if head && (p.y - 164.0).abs() < 3.0 && (p.x - 256.0 - side).abs() < 22.0 {
                [120, 30, 40]
            } else if head || (p.x - 256.0).abs() < 22.0 && (180.0..220.0).contains(&p.y) {
                [225, 180, 150]
            } else if (p.x - 256.0).abs() < 60.0 && (205.0..360.0).contains(&p.y) {
                [40, 90, 160]
            } else if ((p.x - 256.0).abs() - 36.0).abs() < 20.0 && (360.0..500.0).contains(&p.y) {
                [60, 60, 70]
            } else {
                return image::Rgba([0; 4]);
            };
            image::Rgba([c[0], c[1], c[2], 255])
        })
    }

    #[test]
    fn a_second_nose_is_not_alike() {
        let front = figure(1.2, Vec2::ZERO, [240, 200, 40], false);
        let h = head(&front).unwrap();
        // the neck starts at 187 of 512
        assert!((h.hi.y * 640.0 / 1.2 - 195.0).abs() < 14.0 && (h.lo.y * 640.0 / 1.2 - 50.0).abs() < 5.0, "{h:?}");
        let same = alike(&front, &figure(1.2, vec2(3.0, -2.0), [230, 190, 60], false)).unwrap();
        let other = alike(&front, &figure(1.2, Vec2::ZERO, [240, 200, 40], true)).unwrap();
        assert!(same > 0.8 && other < 0.63, "{same} {other}");
        assert!(alike(&RgbaImage::from_pixel(256, 256, image::Rgba([90, 90, 90, 255])), &front).is_none());
    }

    #[test]
    fn the_given_face_goes_onto_the_painted_view() {
        let front = figure(1.2, Vec2::ZERO, [190, 165, 95], false);
        let given = figure(0.8, vec2(90.0, 60.0), [240, 200, 40], false);
        let (made, like) = face_of(&front, &given).unwrap();
        let made = made.unwrap_or_else(|| panic!("only {like}"));
        let eye = |i: &RgbaImage| { let p = i.get_pixel((238.0 * 1.2) as u32, (112.0 * 1.2) as u32); p[0] as i32 - p[2] as i32 };
        assert!(eye(&front) < 100 && eye(&made) > 150, "{} {}", eye(&front), eye(&made));
        // the outline and the body stay
        assert!(front.pixels().zip(made.pixels()).all(|(a, b)| a[3] == b[3]) && front.get_pixel(300, 400) == made.get_pixel(300, 400));
        // a head that looks elsewhere gives no face
        assert!(face_of(&front, &figure(0.8, vec2(90.0, 60.0), [240, 200, 40], true)).is_none_or(|f| f.0.is_none()));
    }
}
