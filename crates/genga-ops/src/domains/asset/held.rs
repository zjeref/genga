//! What a figure holds: found in its picture, cut out and made whole again, for a model of its own.

use super::{parts::painted, *};
use genga_core::glam::{Vec2, vec2};

/// Asks for the thing in its hands in pure magenta.
pub fn mark(what: Option<&str>) -> String {
    format!("Paint the {} that the character holds in its hands in one flat pure magenta colour without shading. If the hands are empty, change nothing. Leave everything else exactly as it is.", what.unwrap_or("weapon or tool"))
}
/// Asks for the picture without it. Where nothing was held nothing changes, however much [`mark`] painted.
pub fn without(what: Option<&str>) -> String {
    format!("The same picture, but the {} in the character's hands is gone: the hands are empty and what was behind it is visible. Everything else stays exactly as it is: same pose, same place, same size.", what.unwrap_or("weapon or tool"))
}
/// Ask for it straight from the front and then from its narrow side: the front alone does not say how thick it is.
pub fn whole(what: Option<&str>, both: bool, back: &str) -> [String; 2] {
    let what = what.unwrap_or("weapon");
    let same = format!("One single object, standing upright, same colours, same style, plain flat pure {back} background, the same {back} everywhere, soft even light, no shadow.");
    let shape = if both { "symmetric, both sides equal and fully visible, turned so that both sides point exactly to the left and to the right" } else { "complete and undamaged, seen from where it is widest. Its shape stays as it is" };
    [
        format!("Technical front view of this {what} as a whole object, {shape}. {same}"),
        format!("Technical side view of the same {what}, turned by 90 degrees around its handle. It is as narrow as its handle now: of the blades only one thin edge is seen in the middle, nothing sticks out to the left or to the right. {same}"),
    ]
}

pub struct Held {
    /// upright and cut out; where a hand or an ear was in front of it, it goes on like beside it
    pub picture: RgbaImage,
    /// it sticks out to both sides of its handle
    pub both: bool,
    /// where the hand was: 0 at the lower end, 1 at the upper
    pub grip: f32,
    /// its length against the height of the figure without it
    pub length: f32,
}
/// Out of the picture, the one where it is marked and the one where it is gone. `None` when nothing is held.
pub fn find(picture: &RgbaImage, marked: &RgbaImage, without: &RgbaImage) -> Option<Held> {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let on = calm(&painted(picture, marked, [true, false, true]), w, 3);
    let body: Vec<bool> = picture.pixels().zip(&on).map(|(p, on)| p[3] > 128 && !on).collect();
    let count = on.iter().filter(|x| **x).count();
    if (count as f32) < 0.01 * body.iter().filter(|x| **x).count() as f32 || count > w * h / 2 {
        return None;
    }
    let gone = image::imageops::resize(without, picture.width(), picture.height(), image::imageops::FilterType::Triangle);
    let changed = on.iter().zip(super::on_white(picture).pixels().zip(gone.pixels())).filter(|(on, (a, b))| **on && (0..3).any(|c| a[c].abs_diff(b[c]) > 40)).count();
    if changed * 2 < count {
        return None;
    }
    let at = |i: usize| vec2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
    let points: Vec<Vec2> = (0..w * h).filter(|i| on[*i]).map(at).collect();
    // the figure between its parts hides some of it
    let hull = around(&points);
    let within = |p: Vec2| (0..hull.len()).all(|k| { let (a, b) = (hull[k], hull[(k + 1) % hull.len()]); (b - a).perp_dot(p - a) >= 0.0 });
    let hidden = calm(&(0..w * h).map(|i| body[i] && within(at(i))).collect::<Vec<_>>(), w, w / 170);
    // its long axis, which looks up
    let middle = points.iter().sum::<Vec2>() / count as f32;
    let (xx, xy, yy) = points.iter().map(|p| *p - middle).fold((0.0, 0.0, 0.0), |s, d| (s.0 + d.x * d.x, s.1 + d.x * d.y, s.2 + d.y * d.y));
    let a = 0.5 * f32::atan2(2.0 * xy, xx - yy);
    let mut up = Vec2::from_angle(a);
    if up.y > 0.0 {
        up = -up;
    }
    let along: Vec<f32> = points.iter().map(|p| (*p - middle).dot(up)).collect();
    let (lo, hi) = along.iter().fold((f32::MAX, f32::MIN), |r, v| (r.0.min(*v), r.1.max(*v)));
    let long = hi - lo;
    // the hand is where the handle is thinnest or gone
    let n = 48;
    let mut wide = vec![0f32; n];
    along.iter().for_each(|v| wide[(((v - lo) / long * n as f32) as usize).min(n - 1)] += 1.0);
    let mut sorted = wide.clone();
    sorted.sort_by(f32::total_cmp);
    let thin = sorted[n / 3] * 0.8;
    let mut best = (0, 0);
    let mut start = 2;
    for k in 2..n - 1 {
        if wide[k] > thin || k == n - 2 {
            if k - start > best.1 - best.0 {
                best = (start, k);
            }
            start = k + 1;
        }
    }
    let grip = if best.1 > best.0 { (best.0 + best.1) as f32 * 0.5 / n as f32 } else { 0.3 };
    // turned upright, large on white
    let size = engine::VIEW;
    let k = long / (size as f32 * 0.88);
    let (centre, right) = (middle + up * (lo + hi) * 0.5, vec2(-up.y, up.x));
    // the part of a place that `of` covers, and its colour
    let look = |x: u32, y: u32, of: &[bool]| {
        let d = vec2(x as f32 + 0.5, y as f32 + 0.5) - size as f32 * 0.5;
        let p = centre + (right * d.x - up * d.y) * k;
        let (mut sum, mut all) = ([0f32; 3], 0.0);
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (q, f) = ((p - 0.5).floor(), (p - 0.5).fract_gl());
            let c = q + vec2(i as f32, j as f32);
            let g = (if i == 0 { 1.0 - f.x } else { f.x }) * (if j == 0 { 1.0 - f.y } else { f.y });
            if c.x >= 0.0 && c.y >= 0.0 && c.x < w as f32 && c.y < h as f32 && of[c.y as usize * w + c.x as usize] {
                let p = picture.get_pixel(c.x as u32, c.y as u32);
                (0..3).for_each(|m| sum[m] += p[m] as f32 * g);
                all += g;
            }
        }
        (sum.map(|v| (v / all.max(1e-6)).round() as u8), all)
    };
    let mut out = RgbaImage::from_fn(size, size, |x, y| { let ([r, g, b], a) = look(x, y, &on); image::Rgba([r, g, b, (a * 255.0).round() as u8]) });
    let gone: Vec<bool> = (0..size * size).map(|i| look(i % size, i / size, &hidden).1 > 0.0 && out.get_pixel(i % size, i / size)[3] < 250).collect();
    let both = complete(&mut out, &gone);
    let rows: Vec<usize> = (0..h).filter(|y| body[y * w..(y + 1) * w].iter().any(|x| *x)).collect();
    let tall = (rows.last()? - rows.first()? + 1) as f32;
    Some(Held { picture: out, both, grip, length: long / tall })
}
/// Fill what was hidden: a blade like the one on the other side, the handle as it goes on above and below. Says
/// whether it sticks out to both sides of its handle.
fn complete(i: &mut RgbaImage, gone: &[bool]) -> bool {
    let (w, h) = (i.width() as usize, i.height() as usize);
    let old = i.clone();
    let on: Vec<bool> = old.pixels().zip(gone).map(|(p, g)| p[3] > 128 && !g).collect();
    let ends = |y: usize| { let r = &on[y * w..(y + 1) * w]; Some((r.iter().position(|x| *x)? as f32, r.iter().rposition(|x| *x)? as f32 + 1.0)) };
    // the handle is where it is thin, in rows without anything in front
    let free: Vec<Option<(f32, f32)>> = (0..h).map(|y| ends(y).filter(|_| !gone[y * w..(y + 1) * w].contains(&true))).collect();
    let clear: Vec<(f32, f32)> = free.iter().flatten().copied().collect();
    let all: Vec<(f32, f32)> = (0..h).filter_map(ends).collect();
    let rows = if clear.len() * 5 > all.len() { &clear } else { &all };
    if rows.is_empty() {
        return false;
    }
    let mut wide: Vec<f32> = rows.iter().map(|r| r.1 - r.0).collect();
    wide.sort_by(f32::total_cmp);
    let thin = wide[wide.len() / 4];
    let mut middle: Vec<f32> = rows.iter().filter(|r| r.1 - r.0 < thin * 1.3).map(|r| (r.0 + r.1) * 0.5).collect();
    middle.sort_by(f32::total_cmp);
    let x0 = middle[middle.len() / 2];
    let (left, right) = all.iter().fold((0f32, 0f32), |m, r| (m.0.max(x0 - r.0), m.1.max(r.1 - x0)));
    let both = left.min(right) > 0.5 * left.max(right) && left.max(right) > 0.75 * thin;
    // a hidden row is no wider than the free ones next to it
    let next: Vec<(f32, f32)> = (0..h).map(|y| {
        let two = [free[..y].iter().rev().flatten().next(), free[y..].iter().flatten().next()];
        two.into_iter().flatten().fold((0.0, if two == [None, None] { 0.0 } else { w as f32 }), |m, r| (f32::max(m.0, r.0), f32::min(m.1, r.1)))
    }).collect();
    // the shadow of the hand and a rim of its colour are beside it
    let beside = spread(gone, w, w / 50);
    let clean = |x: usize, y: usize| on[y * w + x] && !beside[y * w + x] && old.get_pixel(x as u32, y as u32)[3] > 250;
    for k in (0..w * h).filter(|k| gone[*k] || beside[*k] && on[*k]) {
        let (x, y) = (k % w, k / w);
        let off = x as f32 + 0.5 - x0;
        // seen at an angle one side is shorter
        let other = x0 - off * if off < 0.0 { right / left.max(1.0) } else { left / right.max(1.0) };
        let there = (0.0..w as f32).contains(&other) && !gone[y * w + other as usize];
        let from = if both && off.abs() > thin * 0.5 && there {
            clean(other as usize, y).then_some((other as usize, y))
        } else {
            let (above, below) = ((0..y).rev().find(|v| clean(x, *v)), (y..h).find(|v| clean(x, *v)));
            let near = match (above, below) {
                (Some(a), Some(b)) => Some(if y - a < b - y { a } else { b }),
                (a, b) => a.or(b),
            };
            near.filter(|_| off.abs() < thin * 0.45 || (next[y].0..next[y].1).contains(&(x as f32))).map(|v| (x, v))
        };
        if from.is_some() || gone[k] {
            i.put_pixel(x as u32, y as u32, from.map_or(image::Rgba([0; 4]), |(x, y)| *old.get_pixel(x as u32, y as u32)));
        }
    }
    both
}
/// How alike the left and the right half of a cut-out are: 1 = mirrored exactly.
pub fn mirrored(i: &RgbaImage) -> f32 {
    let i = image::imageops::resize(i, 512, 512 * i.height() / i.width().max(1), image::imageops::FilterType::Triangle);
    let (w, h) = (i.width() as i32, i.height() as i32);
    let on = |x: i32, y: i32| x >= 0 && x < w && i.get_pixel(x as u32, y as u32)[3] > 128;
    let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| on(*x, *y)).collect::<Vec<_>>();
    // both together are twice as many as one of them minus what they share
    (w / 2..w * 3 / 2).map(|sum| { let same = all.iter().filter(|(x, y)| on(sum - x, *y)).count() as f32; same / (2.0 * all.len() as f32 - same).max(1.0) }).fold(0.0, f32::max)
}
/// The part of the picture a cut-out covers.
pub fn area(i: &RgbaImage) -> f32 {
    i.pixels().filter(|p| p[3] > 128).count() as f32 / (i.width() * i.height()) as f32
}
/// The convex outline of points, on which one goes with the inside at a positive angle.
fn around(points: &[Vec2]) -> Vec<Vec2> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    let half = |it: &mut dyn Iterator<Item = &Vec2>| {
        let mut o: Vec<Vec2> = vec![];
        for q in it {
            while o.len() > 1 && (o[o.len() - 1] - o[o.len() - 2]).perp_dot(*q - o[o.len() - 1]) <= 0.0 {
                o.pop();
            }
            o.push(*q);
        }
        o.pop();
        o
    };
    let mut out = half(&mut p.iter());
    out.extend(half(&mut p.iter().rev()));
    out
}
/// Specks go and small holes close: what most of the neighbours are.
pub fn calm(on: &[bool], w: usize, r: usize) -> Vec<bool> {
    around_each(on, w, r, |n, all| 2 * n > all)
}
/// What is set, and `r` around it.
fn spread(on: &[bool], w: usize, r: usize) -> Vec<bool> {
    around_each(on, w, r, |n, _| n > 0)
}
/// Asks for every place how many are set in the square around it, and of how many.
fn around_each(on: &[bool], w: usize, r: usize, is: fn(usize, usize) -> bool) -> Vec<bool> {
    let h = on.len() / w;
    let mut sum = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        for x in 0..w {
            sum[(y + 1) * (w + 1) + x + 1] = on[y * w + x] as u32 + sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x];
        }
    }
    (0..on.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (x0, y0, x1, y1) = (x.saturating_sub(r), y.saturating_sub(r), (x + r + 1).min(w), (y + r + 1).min(h));
            let n = sum[y1 * (w + 1) + x1] + sum[y0 * (w + 1) + x0] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0];
            is(n as usize, (x1 - x0) * (y1 - y0))
        })
        .collect()
}
