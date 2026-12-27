//! Looking at a layout: how much of it overlaps, and a drawing of it.

use super::*;
use genga_core::preview::Picture;

/// Call `hit(face, x, y)` for every pixel centre inside each face; `to` maps UVs to pixels.
fn cover(m: &Mesh, uv: &[Vec2], faces: impl Iterator<Item = u32>, n: usize, to: impl Fn(Vec2) -> Vec2, mut hit: impl FnMut(u32, usize, usize)) {
    let mut cross = vec![];
    for f in faces {
        let p: Vec<Vec2> = uv[m.face_range(f as usize)].iter().map(|u| to(*u)).collect();
        let (lo, hi) = p.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, u| (b.0.min(*u), b.1.max(*u)));
        if !(lo.is_finite() && hi.is_finite()) {
            continue;
        }
        let rows = (lo.y - 0.5).ceil().max(0.0) as usize..((hi.y - 0.5).ceil().max(0.0) as usize).min(n);
        for y in rows {
            let h = y as f32 + 0.5;
            cross.clear();
            for (a, b) in p.iter().zip(p.iter().cycle().skip(1)) {
                // half open, so that a corner counts once and neighbours never share a pixel
                if (a.y <= h) != (b.y <= h) {
                    let (a, b) = if a.y < b.y { (a, b) } else { (b, a) };
                    cross.push(a.x + (b.x - a.x) * ((h - a.y) / (b.y - a.y)));
                }
            }
            cross.sort_by(f32::total_cmp);
            for w in cross.chunks_exact(2) {
                for x in (w[0] - 0.5).ceil().max(0.0) as usize..((w[1] - 0.5).ceil().max(0.0) as usize).min(n) {
                    hit(f, x, y);
                }
            }
        }
    }
}
/// Part of the covered area where faces lie on top of each other (0 to 1), and part of the unit square
/// that is covered. Measured on a grid of 512 by 512 points.
pub fn overlap(m: &Mesh, uv: &[Vec2], faces: &[u32]) -> (f64, f64) {
    const N: usize = 512;
    let (lo, hi) = bounds(m, uv, faces);
    let size = (hi - lo).max_element();
    if !(size > 0.0 && size.is_finite()) {
        return (0.0, 0.0);
    }
    let count = |lo: Vec2, size: f32| {
        let mut hits = vec![0u32; N * N];
        cover(m, uv, faces.iter().copied(), N, |u| (u - lo) / size * N as f32, |_, x, y| hits[y * N + x] += 1);
        (hits.iter().filter(|h| **h > 0).count(), hits.iter().filter(|h| **h > 1).count())
    };
    let (some, many) = count(lo, size);
    (many as f64 / some.max(1) as f64, count(Vec2::ZERO, 1.0).0 as f64 / (N * N) as f64)
}

/// Draw a layout: every island in a colour of its own, mirrored faces red, edges on top. The square is
/// the texture; what lies outside is drawn around it.
pub fn picture(t: &Topo, uv: &[Vec2], chosen: Option<&[bool]>, size: usize) -> Picture {
    let m = t.m;
    let size = size.clamp(64, 8192);
    let faces: Vec<u32> = (0..m.face_count() as u32).filter(|f| chosen.is_none_or(|c| c[*f as usize])).collect();
    let (lo, hi) = bounds(m, uv, &faces);
    let (lo, hi) = (lo.min(Vec2::ZERO), hi.max(Vec2::ONE));
    let far = lo.x < -1e-4 || lo.y < -1e-4 || hi.x > 1.0001 || hi.y > 1.0001;
    let mut pic = Picture::new(size, size);
    if !(lo.is_finite() && hi.is_finite()) {
        return pic;
    }
    let border = 8.0f32.min(size as f32 * 0.02);
    let k = (size as f32 - 2.0 * border) / (hi - lo).max_element();
    let to = |u: Vec2| { let q = (u - lo) * k + border; vec2(q.x, size as f32 - q.y) };
    let square = [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)].map(to);
    if far {
        for y in square[2].y.max(0.0) as usize..(square[0].y as usize).min(size) {
            pic.rgb[y * size + square[0].x.max(0.0) as usize..y * size + (square[1].x as usize).min(size)].fill([52, 55, 62]);
        }
    }
    let c = Charts::of_layout(t, uv, chosen);
    // golden angle: neighbours in number are far apart in hue
    let hue = |i: u32, l: f32| -> [f32; 3] { std::array::from_fn(|k| l * (0.72 + 0.28 * ((i as f32 * 2.399_963 + k as f32 * 2.094_395).cos()))) };
    let colors: Vec<[u8; 3]> = (0..c.faces.len() as u32).map(|i| hue(i, 190.0).map(|x| x as u8)).collect();
    let red: Vec<bool> = (0..m.face_count() as u32).map(|f| c.of[f as usize] != NONE && face_uv_area(m, uv, f) < 0.0).collect();
    cover(m, uv, faces.iter().copied(), size, to, |f, x, y| pic.rgb[y * size + x] = if red[f as usize] { [214, 62, 52] } else { colors[c.of[f as usize] as usize] });
    let mut line = |a: Vec2, b: Vec2, color: [u8; 3], strong: f32| {
        let d = b - a;
        let steps = d.abs().max_element().ceil().clamp(1.0, 4.0 * size as f32);
        for i in 0..=steps as usize {
            let q = a + d * (i as f32 / steps) - 0.5;
            let across = if d.x.abs() > d.y.abs() { vec2(0.0, 1.0) } else { vec2(1.0, 0.0) };
            let base = if d.x.abs() > d.y.abs() { vec2(q.x.round(), q.y.floor()) } else { vec2(q.x.floor(), q.y.round()) };
            let part = (q - base).dot(across);
            for (at, w) in [(base, 1.0 - part), (base + across, part)] {
                if at.x >= 0.0 && at.y >= 0.0 && at.x < size as f32 && at.y < size as f32 {
                    let p = &mut pic.rgb[at.y as usize * size + at.x as usize];
                    *p = std::array::from_fn(|k| (p[k] as f32 + (color[k] as f32 - p[k] as f32) * w * strong) as u8);
                }
            }
        }
    };
    for i in 0..4 {
        line(square[i], square[(i + 1) % 4], [120, 124, 132], 1.0);
    }
    // thin lines only while they leave some of the colour visible
    if faces.len() < size * size / 60 {
        for f in &faces {
            let r = m.face_range(*f as usize);
            for x in r.clone() {
                let next = if x + 1 == r.end { r.start } else { x + 1 };
                line(to(uv[x]), to(uv[next]), [30, 32, 38], 0.4);
            }
        }
    }
    for i in 0..c.faces.len() {
        for x in c.border(t, i) {
            line(to(uv[x as usize]), to(uv[t.next(x) as usize]), [16, 17, 20], 1.0);
        }
    }
    pic
}
