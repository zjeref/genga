//! Two skins become one: a band of skin from the opening of a body to the neck of its new head.

use super::{Soup, join::{Rim, rims}, soup::Tri};
use genga_core::*;
use image::RgbaImage;
use std::{collections::HashMap, f32::consts::TAU};

/// places around the axis at which a seam is known
const N: usize = 96;
/// so far a band goes down behind an edge of armour, before it is skin
const WALL: f32 = 0.34;

/// Where a body and a head are sewn together. The same seam fits before and after their faces are reduced.
#[derive(Clone, Debug)]
pub struct Seam {
    pub axis: Vec2,
    /// the edge of the body and that of the head, by angle, and how the skin goes on from there into the gap
    edge: [Vec<Vec3>; 2],
    on: [Vec<Vec3>; 2],
    /// where the edge of the body is armour (1) the skin comes out from under it, here
    hard: Vec<f32>,
    under: Vec<Vec3>,
}

/// A ring in the order of its angles, which never go back: place in the ring and angle. `None` when it does not go once
/// around the axis, or turns back too far.
pub(super) fn order(p: &[Vec3], axis: Vec2) -> Option<Vec<(usize, f32)>> {
    let d: Vec<Vec2> = p.iter().map(|p| p.truncate() - axis).collect();
    let n = d.len();
    let turn: Vec<f32> = (0..n).map(|i| d[i].angle_to(d[(i + 1) % n])).collect();
    let all: f32 = turn.iter().sum();
    if n < 6 || (all.abs() - TAU).abs() > 0.1 {
        return None;
    }
    let mut at = d[0].to_angle();
    let mut a: Vec<(usize, f32)> = (0..n).map(|i| { let r = (i, at); at += turn[i]; r }).collect();
    if all < 0.0 {
        a.reverse();
        a.iter_mut().for_each(|x| x.1 += TAU);
    }
    let up: Vec<f32> = a.iter().scan(f32::MIN, |m, x| { *m = m.max(x.1); Some(*m) }).collect();
    let mut down: Vec<f32> = a.iter().rev().scan(f32::MAX, |m, x| { *m = m.min(x.1); Some(*m) }).collect();
    down.reverse();
    let far = a.iter().zip(up.iter().zip(&down)).map(|(x, (u, d))| (u - x.1).max(x.1 - d)).fold(0.0, f32::max);
    a.iter_mut().zip(up.iter().zip(&down)).for_each(|(x, (u, d))| x.1 = (u + d) * 0.5);
    (far < 0.8).then_some(a)
}
fn at(line: &[Vec3], angle: f32) -> Vec3 {
    let a = (angle / TAU).rem_euclid(1.0) * N as f32;
    line[a as usize % N].lerp(line[(a as usize + 1) % N], a.fract())
}
pub(super) fn calm<T: Copy + std::ops::Add<Output = T> + std::ops::Mul<f32, Output = T>>(line: &mut Vec<T>, times: usize) {
    for _ in 0..times {
        let n = line.len();
        *line = (0..n).map(|i| line[i] * 0.5 + (line[(i + 1) % n] + line[(i + n - 1) % n]) * 0.25).collect();
    }
}

impl Seam {
    /// `body`, `head`: open edges of the same soup that go around the axis.
    pub(super) fn new(b: (&Soup, &Rim), h: (&Soup, &Rim), axis: Vec2) -> Option<Seam> {
        let one = |(s, ring): (&Soup, &Rim)| -> Option<[Vec<Vec3>; 2]> {
            let p: Vec<Vec3> = ring.iter().map(|r| s.p[r.0 as usize]).collect();
            let o = order(&p, axis)?;
            // out of the face at every side of the ring
            let faces: HashMap<[u32; 2], [u32; 3]> = s.f.iter().flat_map(|f| (0..3).map(|k| ([f.v[k], f.v[(k + 1) % 3]], f.v))).collect();
            let n = ring.len();
            let out: Vec<Vec3> = (0..n).map(|i| {
                let (x, y) = (ring[i].0, ring[(i + 1) % n].0);
                let Some(f) = faces.get(&[x, y]) else { return Vec3::ZERO };
                let far = f.iter().find(|v| **v != x && **v != y).map_or(Vec3::ZERO, |v| s.p[*v as usize]);
                let (a, b) = (s.p[x as usize], s.p[y as usize]);
                (a - far).reject_from_normalized((b - a).normalize_or(Vec3::X)).normalize_or_zero()
            }).collect();
            let sample = |v: &dyn Fn(usize) -> Vec3| -> Vec<Vec3> {
                (0..N).map(|k| {
                    let a = o[0].1 + (k as f32 / N as f32 * TAU - o[0].1).rem_euclid(TAU);
                    let j = o.partition_point(|x| x.1 <= a);
                    let (i, (j, end)) = (j - 1, if j < n { (j, o[j].1) } else { (0, o[0].1 + TAU) });
                    v(o[i].0).lerp(v(o[j].0), ((a - o[i].1) / (end - o[i].1).max(1e-6)).clamp(0.0, 1.0))
                }).collect()
            };
            let (mut line, mut on) = (sample(&|i| p[i]), sample(&|i| out[i]));
            calm(&mut line, 3);
            calm(&mut on, 12);
            on.iter_mut().for_each(|d| *d = d.normalize_or_zero());
            Some([line, on])
        };
        let ([bl, bo], [hl, ho]) = (one(b)?, one(h)?);
        Some(Seam { axis, under: bl.clone(), edge: [bl, hl], on: [bo, ho], hard: vec![0.0; N] })
    }
    /// `is`: how much the body is armour at a place of its edge. There the skin starts `deep` below the edge.
    pub(super) fn armour(&mut self, is: impl Fn(Vec3) -> f32, deep: f32) {
        self.hard = self.edge[0].iter().map(|p| is(*p)).collect();
        calm(&mut self.hard, 3);
        self.hard.iter_mut().for_each(|h| *h = smoothstep(0.35, 0.75, *h));
        self.under = self.edge[0].iter().map(|p| *p - ((p.truncate() - self.axis).normalize_or_zero() * 0.4 * deep).extend(deep)).collect();
    }
    /// How much the edge of the body is armour, by angle.
    pub(super) fn hard(&self, angle: f32) -> f32 {
        let a = (angle / TAU).rem_euclid(1.0) * N as f32;
        lerp(self.hard[a as usize % N], self.hard[(a as usize + 1) % N], a.fract())
    }
    pub fn each(&mut self, f: impl Fn(&mut Vec3)) {
        self.edge.iter_mut().flatten().chain(&mut self.under).for_each(&f);
        let mut axis = self.axis.extend(0.0);
        f(&mut axis);
        self.axis = axis.truncate();
    }
    /// A place on the band: 0 = at the body, 1 = at the head.
    pub fn place(&self, angle: f32, t: f32) -> Vec3 {
        let [a, b] = [0, 1].map(|k| at(&self.edge[k], angle));
        let [u, v] = [0, 1].map(|k| at(&self.on[k], angle) * a.distance(b));
        let way = |a: Vec3, u: Vec3, t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            a * (2.0 * t3 - 3.0 * t2 + 1.0) + u * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) - v * (t3 - t2)
        };
        let (skin, hard) = (way(a, u, t), self.hard(angle));
        if hard == 0.0 {
            return skin;
        }
        let q = at(&self.under, angle);
        skin.lerp(if t < WALL { a.lerp(q, t / WALL) } else { way(q, b - q, (t - WALL) / (1.0 - WALL)) }, hard)
    }
    /// The open edges of the body and of the head in a soup that has both.
    fn find(&self, s: &Soup) -> Option<[(Rim, Vec<(usize, f32)>); 2]> {
        let all: Vec<(Rim, Vec<(usize, f32)>)> = rims(&s.f).into_iter().filter_map(|r| { let o = order(&r.iter().map(|r| s.p[r.0 as usize]).collect::<Vec<_>>(), self.axis)?; Some((r, o)) }).collect();
        let size = self.edge[1].iter().map(|p| p.truncate().distance(self.axis)).sum::<f32>() / N as f32;
        let mut near = [0, 1].map(|k| all.iter().enumerate().map(|(i, (r, o))| (i, o.iter().map(|(j, a)| at(&self.edge[k], *a).distance(s.p[r[*j].0 as usize])).sum::<f32>() / o.len() as f32)).min_by(|a, b| a.1.total_cmp(&b.1)));
        let [Some(a), Some(b)] = [near[0].take(), near[1].take()] else { return None };
        (a.0 != b.0 && a.1.max(b.1) < 0.35 * size).then(|| [all[a.0].clone(), all[b.0].clone()])
    }
    /// The vertices on both edges.
    pub fn ends(&self, s: &Soup) -> Vec<u32> {
        self.find(s).into_iter().flatten().flat_map(|e| e.0).map(|r| r.0).collect()
    }
    /// Closes the gap between body and head with a band that hangs together with both; `rows` on each side of its
    /// middle. False when the edges are not there.
    pub fn sew(&self, s: &mut Soup, mat: u32, rows: usize) -> bool {
        let Some(ends) = self.find(s) else { return false };
        // a face goes on along its edge the other way round: with the angle at the body, against it at the head
        let turns = |(r, o): &(Rim, Vec<(usize, f32)>)| { let (i, j) = (o[0].0, o[1].0); (i + 1) % r.len() == j };
        if turns(&ends[0]) || !turns(&ends[1]) {
            return false;
        }
        let mut inner = vec![];
        for (k, (ring, o)) in ends.iter().enumerate() {
            let n = o.len();
            let mut last: Vec<u32> = o.iter().map(|x| ring[x.0].0).collect();
            let start: Vec<Vec3> = last.iter().map(|v| s.p[*v as usize]).collect();
            let mut t0 = k as f32;
            for r in 1..=rows {
                let by = r as f32 / rows as f32 * if rows == 1 { 0.34 } else { 0.46 };
                let t = if k == 0 { by } else { 1.0 - by };
                let row: Vec<u32> = (0..n).map(|i| { let a = o[i].1; let p = self.place(a, t) + (start[i] - at(&self.edge[k], a)) * (1.0 - by / 0.5).max(0.0); s.vert(p, vec![]) }).collect();
                for i in 0..n {
                    let j = (i + 1) % n;
                    let (a, b) = (o[i].1, if j == 0 { o[0].1 + TAU } else { o[j].1 });
                    let ([x, y], [z, w]) = if k == 0 { ([last[i], last[j]], [row[i], row[j]]) } else { ([row[i], row[j]], [last[i], last[j]]) };
                    let (lo, hi) = if k == 0 { (t0, t) } else { (t, t0) };
                    s.f.push(Tri { v: [x, y, z], uv: Seam::uv([a, b, a], [lo, lo, hi]), mat });
                    s.f.push(Tri { v: [y, w, z], uv: Seam::uv([b, b, a], [lo, hi, hi]), mat });
                }
                (last, t0) = (row, t);
            }
            inner.push((last, t0));
        }
        // both middle rows go around in their own steps, from where they are closest
        let list = |k: usize| -> Vec<(u32, f32)> { inner[k].0.iter().zip(&ends[k].1).map(|(v, o)| (*v, o.1)).collect() };
        let (a, b) = (list(0), list(1));
        let (na, nb) = (a.len(), b.len());
        let a = |i: usize| (a[i % na].0, a[i % na].1 + (i / na) as f32 * TAU);
        let b = |i: usize| (b[i % nb].0, b[i % nb].1 + (i / nb) as f32 * TAU);
        let from = (0..nb).min_by(|x, y| { let f = |k: usize| { let d = (b(k).1 - a(0).1).rem_euclid(TAU); d.min(TAU - d) }; f(*x).total_cmp(&f(*y)) }).unwrap_or(0);
        let off = ((b(from).1 - a(0).1) / TAU).round() * TAU;
        let b = |i: usize| { let x = b(from + i); (x.0, x.1 - off) };
        let (ta, tb) = (inner[0].1, inner[1].1);
        let (mut i, mut j) = (0, 0);
        while i < na || j < nb {
            // the shorter way across
            let go = j >= nb || i < na && a(i + 1).1 + a(i).1 < b(j + 1).1 + b(j).1;
            let (x, y) = (a(i), b(j));
            if go {
                let z = a(i + 1);
                s.f.push(Tri { v: [x.0, z.0, y.0], uv: Seam::uv([x.1, z.1, y.1], [ta, ta, tb]), mat });
                i += 1;
            } else {
                let z = b(j + 1);
                s.f.push(Tri { v: [x.0, z.0, y.0], uv: Seam::uv([x.1, z.1, y.1], [ta, tb, tb]), mat });
                j += 1;
            }
        }
        true
    }
    /// The picture of the band goes 1.25 times around, so that a face over its beginning finds its colours.
    fn uv(a: [f32; 3], t: [f32; 3]) -> [Vec2; 3] {
        let from = (a.iter().copied().fold(f32::MAX, f32::min) / TAU).floor() * TAU;
        std::array::from_fn(|k| vec2(0.01 + (a[k] - from) / TAU * 0.78, 0.03 + 0.94 * t[k]))
    }
    /// That picture, from the colours at the body, at the head and of the armour by angle.
    pub(super) fn picture(&self, ends: [&dyn Fn(f32) -> Vec3; 3]) -> RgbaImage {
        let (w, h) = (320u32, 64u32);
        let turn = |x: u32| (((x as f32 + 0.5) / w as f32 - 0.01) / 0.78).rem_euclid(1.0) * TAU;
        let line: [Vec<Vec3>; 3] = ends.map(|e| (0..w).map(|x| e(turn(x))).collect());
        RgbaImage::from_fn(w, h, |x, y| {
            let t = ((1.0 - (y as f32 + 0.5) / h as f32 - 0.03) / 0.94).clamp(0.0, 1.0);
            let (hard, skin) = (self.hard(turn(x)), line[0][x as usize].lerp(line[1][x as usize], smoothstep(0.0, 1.0, t)));
            // in the shade of its edge
            let c = skin.lerp(if t < WALL { line[2][x as usize] * 0.7 } else { skin * (1.0 - 0.35 * (-(t - WALL) / 0.08).exp()) }, hard).to_array().map(|v| v.round().clamp(0.0, 255.0) as u8);
            image::Rgba([c[0], c[1], c[2], 255])
        })
    }
}
