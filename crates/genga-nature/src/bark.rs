//! Bark that repeats without a seam: ridges that part and meet again, with furrows between them.

use crate::{kind::{Bark, Skin as Look}, paint::{Picture, clouds, grid, hex, png}};
use genga_core::*;
use rayon::prelude::*;

pub struct Skin {
    pub picture: Picture,
    /// light in the furrows, roughness, metal
    pub orm: Vec<u8>,
}

pub fn bark(b: &Bark, size: usize, seed: u32) -> Skin {
    let cells = [b.ridges[0] as i32, b.ridges[1] as i32];
    // how far from the next furrow, 0 to 1
    let ridge = |p: Vec2, n: [i32; 2], seed: u32| -> (f32, f32) {
        let q = p * vec2(n[0] as f32, n[1] as f32);
        let i = q.floor();
        let (mut a, mut c, mut who) = (9.0f32, 9.0f32, 0.0);
        for y in -3..=3 { for x in -2..=2 {
            let (cx, cy) = (i.x as i32 + x, i.y as i32 + y);
            let at = vec2(cx as f32 + 0.15 + 0.7 * grid(cx, cy, n, seed), cy as f32 + 0.1 + 0.8 * grid(cx, cy, n, seed + 7));
            let d = ((q - at) * vec2(1.0, 0.3)).length();
            if d < a { c = a; a = d; who = grid(cx, cy, n, seed + 13) } else if d < c { c = d }
        } }
        (c - a, who)
    };
    let height = |p: Vec2| -> (f32, f32) {
        // the ridges wander from side to side
        let bend = vec2(clouds(p, [3, 3], 3, seed + 1) - 0.5, clouds(p, [2, 4], 3, seed + 2) - 0.5);
        let q = p + bend * vec2(0.09, 0.12);
        let (d, who) = ridge(q, cells, seed + 3);
        let big = smoothstep(0.0, b.gap + 0.2, d).powf(0.7);
        // each ridge is broken across
        let (e, _) = ridge(q + vec2(0.31, 0.17), [cells[0] * 2, cells[1] * 5], seed + 4);
        let cracks = smoothstep(0.0, 0.22, e);
        let fibre = clouds(vec2(q.x, q.y), [cells[0] * 9, cells[1] * 3], 3, seed + 5);
        let h = big * (0.5 + 0.13 * who + 0.24 * cracks + 0.2 * (fibre - 0.5)) + 0.16 * clouds(p, [40, 14], 3, seed + 6);
        (h, who)
    };
    // smooth and pale, with dark marks across and a few scars
    let birch = |p: Vec2| -> (f32, f32) {
        let n = cells;
        let mut mark = 0.0f32;
        for (k, (n, flat, few)) in [(n, 13.0, 0.6), ([n[0] * 2, n[1] * 2], 10.0, 0.55), ([3, 4], 2.4, 0.84)].into_iter().enumerate() {
            let s = seed + 40 + k as u32 * 5;
            let q = p * vec2(n[0] as f32, n[1] as f32);
            let i = q.floor();
            for y in -1..=1 { for x in -1..=1 {
                let (cx, cy) = (i.x as i32 + x, i.y as i32 + y);
                if grid(cx, cy, n, s) < few { continue }
                let c = vec2(cx as f32 + 0.2 + 0.6 * grid(cx, cy, n, s + 1), cy as f32 + 0.2 + 0.6 * grid(cx, cy, n, s + 2));
                let d = q - c;
                let ragged = 0.75 + 0.5 * clouds(p, [24, 60], 2, s + 3);
                let wide = 0.25 + 0.5 * grid(cx, cy, n, s + 4);
                mark = mark.max(1.0 - smoothstep(0.55, 1.0, vec2(d.x / wide, d.y * flat / 2.2 / wide).length() / ragged));
            } }
        }
        let peel = clouds(p, [2, 26], 3, seed + 60);
        (0.82 + 0.16 * (peel - 0.5) - 0.75 * mark, 0.5)
    };
    // ring on ring, each a little wider than the next
    let rings = |p: Vec2| -> (f32, f32) {
        let wave = clouds(p, [5, 4], 2, seed + 70) - 0.5;
        let y = p.y * cells[0] as f32 + wave * 0.55;
        let t = y - y.floor();
        let fibre = clouds(p, [70, 9], 3, seed + 71);
        let cracks = clouds(p, [22, cells[0] * 2], 2, seed + 72);
        (0.35 + 0.45 * t + 0.3 * (fibre - 0.5) - 0.5 * smoothstep(0.1, 0.0, t) - 0.35 * smoothstep(0.66, 0.8, cracks), grid(y.floor() as i32, 3, [cells[0], 8], seed + 73))
    };
    let height = |p: Vec2| match b.skin { Look::Ridges => height(p), Look::Birch => birch(p), Look::Rings => rings(p) };
    let at = |i: usize| vec2((i % size) as f32 + 0.5, (i / size) as f32 + 0.5) / size as f32;
    let field: Vec<(f32, f32)> = (0..size * size).into_par_iter().map(|i| height(at(i))).collect();
    let h = |x: i32, y: i32| field[y.rem_euclid(size as i32) as usize * size + x.rem_euclid(size as i32) as usize].0;
    let (crest, furrow, green) = (hex(&b.crest), hex(&b.furrow), hex("#5f6b34"));
    let mut picture = Picture::new(size, size);
    let pixels: Vec<(Vec4, Vec3, [u8; 3])> = (0..size * size).into_par_iter().map(|i| {
        let (x, y) = ((i % size) as i32, (i / size) as i32);
        let (v, who) = field[i];
        let p = at(i);
        let step = 1024.0 / size as f32;
        let slope = vec2(h(x + 1, y) - h(x - 1, y), h(x, y - 1) - h(x, y + 1)) * 5.5 * b.deep / step;
        let n = vec3(-slope.x, -slope.y, 1.0).normalize();
        // wide mean of the height: what is lower than its surroundings gets less light
        let mean = [(9, 0), (-9, 0), (0, 9), (0, -9), (22, 5), (-22, -5), (6, -24), (-6, 24)].iter().map(|(a, b)| h(x + a, y + b)).sum::<f32>() / 8.0;
        let light = (1.0 - (mean - v).max(0.0) * 0.9).clamp(0.6, 1.0);
        let patch = clouds(p, [4, 3], 4, seed + 8);
        let grain = clouds(p, [60, 18], 3, seed + 11);
        let mut c = furrow.lerp(crest, smoothstep(0.05, 0.62, v)) * (0.86 + 0.24 * who) * (0.78 + 0.4 * patch) * (0.84 + 0.32 * grain);
        c = c.lerp(crest * 1.12, smoothstep(0.74, 0.95, v) * 0.35);
        let moss = smoothstep(1.0 - b.moss, 1.12 - b.moss * 0.7, clouds(p, [3, 3], 4, seed + 9) * 0.75 + v * 0.3 + 0.12);
        c = c.lerp(green * (0.7 + 0.5 * grain), moss * 0.6);
        c *= 0.8 + 0.2 * light;
        let rough = 0.82 + 0.14 * (1.0 - v.clamp(0.0, 1.0));
        (c.extend(1.0), n, [(light * 255.0) as u8, (rough * 255.0) as u8, 0])
    }).collect();
    let mut orm = Vec::with_capacity(pixels.len() * 3);
    for (i, (c, n, o)) in pixels.into_iter().enumerate() { picture.color[i] = c; picture.normal[i] = n; orm.extend(o); }
    Skin { picture, orm: png(image::RgbImage::from_raw(size as u32, size as u32, orm).unwrap().into()) }
}
