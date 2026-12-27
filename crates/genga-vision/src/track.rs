//! Following places of the background from picture to picture: how does the camera move?

use crate::Rect;
use image::RgbImage;
use genga_core::*;
use rayon::prelude::*;

/// A grey picture, 0..1.
#[derive(Clone)]
struct Grey {
    w: usize,
    h: usize,
    v: Vec<f32>,
}
impl Grey {
    fn at(&self, p: Vec2) -> f32 {
        let p = p.clamp(Vec2::ZERO, vec2(self.w as f32 - 1.001, self.h as f32 - 1.001));
        let (x, y) = (p.x as usize, p.y as usize);
        let (fx, fy) = (p.x - x as f32, p.y - y as f32);
        let r = |x: usize, y: usize| self.v[y.min(self.h - 1) * self.w + x.min(self.w - 1)];
        (r(x, y) * (1.0 - fx) + r(x + 1, y) * fx) * (1.0 - fy) + (r(x, y + 1) * (1.0 - fx) + r(x + 1, y + 1) * fx) * fy
    }
    fn slope(&self, p: Vec2) -> Vec2 {
        vec2(self.at(p + Vec2::X) - self.at(p - Vec2::X), self.at(p + Vec2::Y) - self.at(p - Vec2::Y)) / 2.0
    }
    fn half(&self) -> Grey {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let v = (0..w * h).map(|i| self.at(vec2((i % w) as f32, (i / w) as f32) * 2.0 + 0.5) * 0.5 + 0.125 * [vec2(-0.5, 0.5), vec2(1.5, 0.5), vec2(0.5, -0.5), vec2(0.5, 1.5)].iter().map(|o| self.at(vec2((i % w) as f32, (i / w) as f32) * 2.0 + *o)).sum::<f32>()).collect();
        Grey { w, h, v }
    }
    fn holds(&self, p: Vec2, edge: f32) -> bool {
        p.x >= edge && p.y >= edge && p.x < self.w as f32 - edge && p.y < self.h as f32 - edge
    }
}

/// A picture in several sizes, the largest first.
#[derive(Clone)]
pub(crate) struct Levels {
    levels: Vec<Grey>,
    /// pixels of the film per pixel here
    pub scale: f32,
}
const RADIUS: i32 = 6;
impl Levels {
    pub fn new(img: &RgbImage) -> Levels {
        let k = (img.width().max(img.height()) as f32 / 512.0).max(1.0);
        let (w, h) = (((img.width() as f32 / k) as usize).max(1), ((img.height() as f32 / k) as usize).max(1));
        let v = crate::people::sample(img, [h, w], |p| p * k, 1.0 / k, [0.0; 3]).iter().map(|p| (p[0] * 0.3 + p[1] * 0.59 + p[2] * 0.11) / 255.0).collect();
        let mut levels = vec![Grey { w, h, v }];
        while levels.len() < 4 && levels[levels.len() - 1].w.min(levels[levels.len() - 1].h) > 40 {
            levels.push(levels[levels.len() - 1].half());
        }
        Levels { levels, scale: k }
    }
    /// How different two pictures are as a whole, 0..1.
    pub fn differs(&self, o: &Levels) -> f32 {
        let (a, b) = (&self.levels[self.levels.len() - 1], &o.levels[o.levels.len() - 1]);
        if a.v.len() != b.v.len() { 1.0 } else { a.v.iter().zip(&b.v).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.v.len() as f32 }
    }
    /// Places that can be found again (corners), in pixels of the film, outside of `avoid`.
    pub fn corners(&self, avoid: &[Rect]) -> Vec<Vec2> {
        let g = &self.levels[0];
        let cell = (((g.w * g.h) as f32 / 220.0).sqrt() as usize).max(8);
        let spots: Vec<(f32, Vec2)> = (0..g.h.div_ceil(cell)).into_par_iter().flat_map_iter(|cy| (0..g.w.div_ceil(cell)).filter_map(move |cx| {
            let mut best = (0.0, Vec2::ZERO);
            for y in (cy * cell..((cy + 1) * cell).min(g.h)).step_by(2) {
                for x in (cx * cell..((cx + 1) * cell).min(g.w)).step_by(2) {
                    let p = vec2(x as f32, y as f32);
                    let film = p * self.scale;
                    if !g.holds(p, 8.0) || avoid.iter().any(|r| film.cmpge(r.min).all() && film.cmple(r.max).all()) {
                        continue;
                    }
                    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
                    for j in -3..=3 {
                        for i in -3..=3 {
                            let s = g.slope(p + vec2(i as f32, j as f32));
                            a += s.x * s.x;
                            b += s.x * s.y;
                            c += s.y * s.y;
                        }
                    }
                    let least = (a + c) / 2.0 - (((a - c) / 2.0).powi(2) + b * b).sqrt();
                    if least > best.0 { best = (least, film) }
                }
            }
            (best.0 > 0.004).then_some(best)
        })).collect();
        spots.into_iter().map(|s| s.1).collect()
    }
    /// Where the place `p` of this picture is in the picture `to`, starting to look at `guess`.
    pub fn follow(&self, to: &Levels, p: Vec2, guess: Vec2) -> Option<Vec2> {
        let mut shift = (guess - p) / self.scale;
        shift /= (1 << (self.levels.len() - 1)) as f32;
        for l in (0..self.levels.len()).rev() {
            let (a, b) = (&self.levels[l], to.levels.get(l)?);
            let at = p / self.scale / (1 << l) as f32;
            let window = || (-RADIUS..=RADIUS).flat_map(|j| (-RADIUS..=RADIUS).map(move |i| vec2(i as f32, j as f32)));
            let slopes: Vec<(Vec2, f32)> = window().map(|o| (a.slope(at + o), a.at(at + o))).collect();
            let m = slopes.iter().fold(glam::Mat2::ZERO, |m, (s, _)| m + glam::Mat2::from_cols(*s * s.x, *s * s.y));
            if m.determinant() < 1e-7 {
                if l == 0 { return None }
                shift *= 2.0;
                continue;
            }
            let inv = m.inverse();
            for _ in 0..12 {
                let e = window().zip(&slopes).fold(Vec2::ZERO, |e, (o, (s, v))| e + *s * (v - b.at(at + o + shift)));
                let step = inv * e;
                shift += step;
                if step.length() < 0.02 { break }
            }
            if l > 0 {
                shift *= 2.0;
            } else {
                let miss = window().zip(&slopes).map(|(o, (_, v))| (v - b.at(at + o + shift)).abs()).sum::<f32>() / slopes.len() as f32;
                if miss > 0.06 || !b.holds(at + shift, 2.0) { return None }
            }
        }
        Some(p + shift * self.scale)
    }
}

/// The rotation that takes the directions `a` to `b` for most pairs, and how many agree within `near` (radians).
pub(crate) fn turn_between(pairs: &[(Vec3, Vec3)], near: f32) -> Option<(Quat, usize)> {
    if pairs.len() < 8 {
        return None;
    }
    let frame = |a: Vec3, b: Vec3| { let n = a.cross(b).normalize_or_zero(); Mat3::from_cols(a, n, a.cross(n)) };
    let agree = |q: Quat| pairs.iter().filter(|(a, b)| (q * *a).distance(*b) < near).count();
    let mut best = (Quat::IDENTITY, agree(Quat::IDENTITY));
    let n = pairs.len();
    for i in 0..200usize {
        let (j, k) = ((i * 7919 + 13) % n, (i * 104_729 + n / 2) % n);
        let ((a, b), (c, d)) = (pairs[j], pairs[k]);
        if a.distance(c) < 0.05 {
            continue;
        }
        let q = Quat::from_mat3(&(frame(b, d) * frame(a, c).transpose())).normalize();
        let m = agree(q);
        if q.is_finite() && m > best.1 {
            best = (q, m);
        }
    }
    // turn a little further until the ones that agree fit as well as possible
    for _ in 0..8 {
        let good: Vec<_> = pairs.iter().filter(|(a, b)| (best.0 * *a).distance(*b) < near * 1.5).collect();
        let (mut m, mut v) = (Mat3::ZERO, Vec3::ZERO);
        for (a, b) in &good {
            let p = best.0 * *a;
            // small turn w: b = p + w x p
            m += Mat3::from_diagonal(Vec3::splat(p.dot(p))) - Mat3::from_cols(p * p.x, p * p.y, p * p.z);
            v += p.cross(*b);
        }
        if good.len() < 4 || m.determinant().abs() < 1e-9 { break }
        best.0 = (Quat::from_scaled_axis(m.inverse() * v) * best.0).normalize();
    }
    Some((best.0, agree(best.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scene(q: Quat, focal: f32) -> RgbImage {
        // a wall of soft blobs, far away, seen by a turned camera
        RgbImage::from_fn(640, 360, |x, y| {
            let d = q * vec3(x as f32 + 0.5 - 320.0, y as f32 + 0.5 - 180.0, focal);
            let p = d / d.z * 30.0;
            let v = (p.x * 1.7).sin() * (p.y * 2.1).cos() + (p.x * 0.63 + p.y * 0.9).sin() * 0.7 + (p.y * 4.3 - p.x * 3.1).sin() * 0.3;
            image::Rgb([(127.0 + v * 60.0) as u8; 3])
        })
    }
    #[test]
    fn the_turn_of_a_camera_is_found() {
        let f = 600.0;
        let turn = Quat::from_rotation_y(0.08) * Quat::from_rotation_x(-0.03);
        let (a, b) = (Levels::new(&scene(Quat::IDENTITY, f)), Levels::new(&scene(turn, f)));
        let person = Rect { min: vec2(200.0, 100.0), max: vec2(300.0, 300.0) };
        let c = a.corners(&[person]);
        assert!(c.len() > 40 && c.iter().all(|p| !(p.x > 200.0 && p.x < 300.0 && p.y > 100.0 && p.y < 300.0)));
        let ray = |p: Vec2| vec3(p.x - 320.0, p.y - 180.0, f).normalize();
        let pairs: Vec<_> = c.iter().filter_map(|p| Some((ray(a.follow(&b, *p, *p)?), ray(*p)))).map(|(b, a)| (b, a)).collect();
        assert!(pairs.len() > 30, "{} of {} found again", pairs.len(), c.len());
        let (q, n) = turn_between(&pairs, 0.004).unwrap();
        assert!(n * 10 > pairs.len() * 8, "{n} of {} agree", pairs.len());
        assert!(q.angle_between(turn) < 0.002, "off by {}", q.angle_between(turn));
    }
}
