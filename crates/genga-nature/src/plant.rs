//! Small plants: strips and heads that stand on one foot. What a fern or a daisy looks like is data (`plants/*.json`).

use crate::{kind::{Leaf, Wish}, leaf, paint::{Picture, clouds, hex, png}, strip::{self, Strip, Way}, tree::{Part, Pictures, Tree, close, steps}};
use genga_core::*;
use rayon::prelude::*;
use serde::Deserialize;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    /// metres
    pub height: f32,
    /// up to six, used in turn
    #[serde(default)]
    pub pictures: Vec<Drawing>,
    #[serde(default)]
    pub strips: Vec<Group>,
    /// flat on a wall behind it: how many cards, how wide the patch is for its height
    #[serde(default)]
    pub wall: Option<(usize, f32)>,
    #[serde(default)]
    pub mushrooms: Option<Mushrooms>,
    /// how much it moves in the wind
    #[serde(default = "full")]
    pub sway: f32,
    /// how far apart they stand in a patch: 1 = side by side, 2.2 = flowers with grass between them
    #[serde(default = "full")]
    pub apart: f32,
}
fn full() -> f32 { 1.0 }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// pictures it may use, first and last
    pub cells: [usize; 2],
    pub count: usize,
    /// how far from the middle they stand, for the height
    #[serde(default)]
    pub around: f32,
    /// how high on the plant they begin, first and last
    #[serde(default)]
    pub up: [f32; 2],
    /// degrees above the ground, the inner ones and the outer ones
    pub rise: [f32; 2],
    /// degrees they give way until their tips
    #[serde(default)]
    pub droop: f32,
    /// for the height
    pub length: [f32; 2],
    /// half the width, for the height
    pub half: f32,
    #[serde(default = "two")]
    pub pieces: usize,
    #[serde(default)]
    pub fold: f32,
    /// part of them in the middle step
    #[serde(default = "half")]
    pub middle: f32,
    /// a card at every tip: its pictures, half its size
    #[serde(default)]
    pub heads: Option<([usize; 2], f32)>,
    /// the bottom of the picture lies below the ground by this much of its length
    #[serde(default)]
    pub sink: f32,
}
fn two() -> usize { 2 }
fn half() -> f32 { 0.5 }
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drawing {
    Leaf(Leaf),
    Blades { count: usize, width: f32, low: String, high: String, #[serde(default)] dry: f32, #[serde(default)] ears: usize, #[serde(default)] tails: usize, #[serde(default = "wide")] lean: f32 },
    /// a stem with small leaves; the head comes as a card of its own
    Stems { count: usize, low: String, high: String, leaves: usize },
    /// from above
    Head { petals: usize, wide: f32, #[serde(default)] notch: f32, color: String, inner: String, middle: String, eye: f32 },
}
fn wide() -> f32 { 0.32 }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mushrooms { pub count: [usize; 2], pub cap: f32, pub stem: f32, pub color: String, pub rim: String, pub flesh: String, pub dots: f32, pub flat: f32 }

const PLANTS: &[(&str, &str)] = &[
    ("grass", include_str!("../plants/grass.json")), ("tall_grass", include_str!("../plants/tall_grass.json")), ("fern", include_str!("../plants/fern.json")), ("reeds", include_str!("../plants/reeds.json")),
    ("daisy", include_str!("../plants/daisy.json")), ("poppy", include_str!("../plants/poppy.json")), ("cornflower", include_str!("../plants/cornflower.json")), ("ivy", include_str!("../plants/ivy.json")),
    ("mushroom", include_str!("../plants/mushroom.json")), ("wheat", include_str!("../plants/wheat.json")), ("corn", include_str!("../plants/corn.json")),
];
pub fn plants() -> Vec<&'static str> { PLANTS.iter().map(|p| p.0).collect() }
impl Plant {
    pub fn named(name: &str) -> Result<Plant> {
        let own = std::env::var("GENGA_NATURE").ok().and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join(format!("../plants/{name}.json"))).ok());
        let text = own.as_deref().or_else(|| PLANTS.iter().find(|k| k.0 == name).map(|k| k.1)).ok_or_else(|| Error::not_found("plant", name, plants()))?;
        serde_json::from_str(text).map_err(|e| Error::invalid(format!("the plant \"{name}\": {e}")))
    }
}

/// The same wish always gives the same plant. Its `color` is for its flower or its cap.
pub fn plant(wish: &Wish) -> Result<(Tree, Pictures)> {
    let mut p = Plant::named(&wish.kind)?;
    let h = wish.height.unwrap_or(p.height);
    if !(0.03..=6.0).contains(&h) { return Err(Error::invalid(format!("`height` of a plant is in metres, 0.03 to 6, not {h}"))) }
    if let Some(c) = &wish.color {
        for d in &mut p.pictures { if let Drawing::Head { color, inner, .. } = d { *inner = dark(c, 0.72); *color = c.clone() } }
        if let Some(m) = &mut p.mushrooms { m.rim = dark(c, 0.7); m.color = c.clone() }
    }
    let (seed, size) = (wish.seed, wish.pixels.clamp(64, 1024));
    let mut r = Rng::new(seed.wrapping_mul(0x9E37_79B9) ^ 0x91A7);
    if let Some(m) = &p.mushrooms { return Ok(mushrooms(m, h, wish, &mut r)) }
    let pictures: Vec<Picture> = (0..6usize).into_par_iter().map(|i| match p.pictures.get(i) { Some(d) => draw(d, size, 1 + i as u64), None => Picture::new(size, size) }).collect();

    let mut strips: Vec<Strip> = vec![];
    for g in &p.strips {
        let first = r.range(0.0, TAU);
        let mut kept = 0.5;
        for i in 0..g.count {
            let t = (i as f32 + 0.5) / g.count as f32;
            let turn = first + i as f32 * 2.399_963 + r.range(-0.25, 0.25);
            let foot = Vec2::from_angle(turn + r.range(-0.4, 0.4)).extend(0.0) * g.around * h * t.sqrt() * r.range(0.7, 1.1);
            let length = h * r.range(g.length[0], g.length[1]);
            let w = Way { foot: foot + Vec3::Z * (lerp(g.up[0], g.up[1], t) - if g.up[1] > 0.0 { 0.0 } else { 0.012 } - length / h * g.sink) * h, turn, rise: (lerp(g.rise[0], g.rise[1], t) + r.range(-6.0, 6.0)).to_radians(), droop: g.droop.to_radians() * r.range(0.75, 1.25), late: 2.0, length, pieces: g.pieces };
            let cell = g.cells[0] + r.index(g.cells[1] - g.cells[0] + 1);
            let phase = r.f32();
            let mut s = Strip::along(&w, g.half * h * r.range(0.88, 1.12), r.range(-0.3, 0.3), g.fold, cell, [0.0, phase, 0.0], h, 0.98);
            // what stands upright shows its broad side to somebody: any way around
            if g.rise[1] > 60.0 { let spin = Quat::from_rotation_z(r.range(-0.5, 0.5)); s.side.iter_mut().for_each(|v| *v = spin * *v); }
            // small things are lit like the ground they stand on
            for n in &mut s.normal { *n = (*n * 0.45 + Vec3::Z * 0.8).normalize() }
            for (c, q) in s.color.iter_mut().zip(&s.spine) { let up = (q.z / h).clamp(0.0, 1.0); c[0] = 0.35 * up * p.sway; c[2] = up * up * p.sway; c[3] = lerp(0.45, 0.98, smoothstep(0.0, 0.6, up)) }
            kept += g.middle;
            s.keep = kept >= 1.0;
            if s.keep { kept -= 1.0 }
            if let Some((cells, half)) = g.heads {
                let (line, way) = w.line();
                let end = line[g.pieces];
                let up = (way[g.pieces] * 0.6 + Vec3::Z * 0.5 + Vec2::from_angle(turn).extend(0.0) * r.range(0.3, 1.1)).normalize();
                let x = up.any_orthonormal_vector();
                let y = up.cross(x);
                let size = half * h * r.range(0.82, 1.15);
                let c = *s.color.last().unwrap();
                // a second stem across the first, or the flower floats where one looks along the stem
                let side = s.side.iter().zip(&way).map(|(v, d)| d.cross(*v)).collect();
                strips.push(Strip { side, keep: false, spine: s.spine.clone(), normal: s.normal.clone(), color: s.color.clone(), ..s });
                strips.push(Strip { spine: vec![end - y * size, end + up * size * -0.12, end + y * size], side: vec![-x * size; 3], normal: vec![up; 3], fold: 0.0, cell: cells[0] + r.index(cells[1] - cells[0] + 1), 
                    // full light: that also says that it is a flower, which stays when it is seen from its side
                    color: vec![[c[0], c[1], c[2], 1.0]; 3], keep: s.keep });
            }
            strips.push(s);
        }
    }
    if let Some((count, wide)) = p.wall {
        // it climbs: dense below, single shoots at the top, all of them close to the wall
        let mut kept = 0.5;
        for i in 0..count {
            let t = (i as f32 + 0.5) / count as f32;
            let side = (i as f32 * 0.618_034).fract() * 2.0 - 1.0;
            let edge = 1.0 - 0.75 * t * t;
            let at = vec3(side * edge * wide * h / 2.0 + r.range(-0.04, 0.04) * h, -r.range(0.02, 0.05), t.powf(1.15) * 0.8 * h - 0.02 * h);
            let turn = side * 0.5 + r.range(-0.6, 0.6);
            let up = vec3(turn.sin(), -r.range(0.05, 0.3), turn.cos()).normalize();
            let size = h * 0.17 * r.range(0.8, 1.2) * lerp(1.1, 0.75, t);
            let x = up.cross(vec3(r.range(-0.35, 0.35), -1.0, 0.2)).normalize();
            let n = vec3(side * 0.25, -1.0, 0.35).normalize();
            kept += 0.45;
            let keep = kept >= 1.0;
            if keep { kept -= 1.0 }
            strips.push(Strip { spine: vec![at, at + up * size * 1.1, at + up * size * 2.0 - Vec3::Y * 0.02], side: vec![-x * size; 3], normal: vec![n; 3], fold: 0.0, cell: r.index(p.pictures.len().max(1)), color: (0..3).map(|j| [0.0, r.f32(), 0.05 + 0.07 * j as f32, 0.95]).collect(), keep });
        }
    }
    let mut l = Part::default();
    l.near = strip::add(&mut l, strips.iter(), true, 1.0);
    let wider = (strips.len() as f32 / strips.iter().filter(|s| s.keep).count().max(1) as f32).sqrt().min(1.6);
    l.middle = strip::add(&mut l, strips.iter().filter(|s| s.keep), false, wider);
    let atlas = close(&Part::default(), &mut l, &pictures, Vec3::ZERO, Vec3::ONE, size);
    let tree = Tree { kind: wish.kind.clone(), height: h, trunk: None, bark_name: String::new(), moss: 0.0, snow: false, steps: steps(h), wood: Part::default(), leaves: l, closed: Default::default(), skeleton: None };
    Ok((tree, Pictures { leaves: Some(atlas), bark: Picture::new(4, 4), bark_orm: vec![] }))
}
fn dark(c: &str, k: f32) -> String {
    let c = hex(c) * k * 255.0;
    format!("#{:02x}{:02x}{:02x}", c.x as u8, c.y as u8, c.z as u8)
}

// ---------------------------------------------------------------- drawings

fn draw(d: &Drawing, size: usize, seed: u64) -> Picture {
    if let Drawing::Leaf(l) = d { return leaf::twig(l, size, seed, false, false) }
    let n = size * 2;
    let mut p = Picture::new(n, n);
    let mut r = Rng::new(seed ^ 0xD4A3);
    match d {
        Drawing::Leaf(_) => {}
        Drawing::Blades { count, width, low, high, dry, ears, tails, lean } => {
            let (low, high) = (hex(low), hex(high));
            for i in 0..*count {
                let front = i as f32 / *count as f32;
                let x = 0.5 + r.range(-0.3, 0.3) * (1.0 - 0.3 * front);
                let long = r.range(0.45, 0.93) * if i < ears + tails { 1.05 } else { 1.0 - 0.25 * front };
                let bend = (x - 0.5) * 2.2 * lean + r.range(-lean, *lean) * 0.8;
                let special = i < ears + tails;
                let path = path(vec2(x, 0.0), PI / 2.0 - bend * 0.35, -bend * if special { 0.35 } else { 0.95 }, long.min(0.95), 14);
                let tone = r.range(0.82, 1.14) * lerp(0.78, 1.05, front);
                let straw = if r.f32() < *dry { r.range(0.5, 1.0) } else { 0.0 };
                let color = |t: f32| low.lerp(high, t.powf(0.8)).lerp(vec3(0.72, 0.62, 0.36), straw * (0.35 + 0.65 * t)) * tone;
                let w = if special { width * 0.45 } else { *width };
                blade(&mut p, &path, |t| w * if special { 1.0 } else { (0.35 + 0.65 * smoothstep(0.0, 0.25, t)) * (1.0 - t).powf(0.62) }, color);
                if i < *ears { ear(&mut p, &path, *width, vec3(0.80, 0.66, 0.36) * r.range(0.85, 1.1), &mut r) } else if i < ears + tails { tail(&mut p, &path, *width) }
            }
        }
        Drawing::Stems { count, low, high, leaves } => {
            let (low, high) = (hex(low), hex(high));
            for i in 0..*count {
                let x = 0.5 + (i as f32 - (*count as f32 - 1.0) / 2.0) * 0.1;
                let line = path(vec2(x, 0.0), PI / 2.0, 0.0, 0.985, 14);
                blade(&mut p, &line, |_| 0.011, |t| low.lerp(high, t));
                for j in 0..*leaves {
                    let t = (j as f32 + 0.4) / *leaves as f32 * 0.78;
                    let at = line[(t * 14.0) as usize];
                    let s = if j % 2 == 0 { 1.0 } else { -1.0 };
                    let leaf = path(at, PI / 2.0 - s * r.range(0.55, 1.0), s * r.range(-0.5, 0.3), lerp(0.34, 0.14, t) * r.range(0.8, 1.15), 10);
                    let tone = r.range(0.85, 1.15);
                    blade(&mut p, &leaf, |t| 0.034 * (PI * t.powf(0.8)).sin().max(0.0).powf(0.8) + 0.003, |t| low.lerp(high, 0.35 + 0.6 * t) * tone);
                }
            }
        }
        Drawing::Head { petals, wide, notch, color, inner, middle, eye } => {
            let (color, inner, middle) = (hex(color), hex(inner), hex(middle));
            // two rings, the upper one turned by half a petal
            for ring in 0..2 {
                for i in 0..*petals {
                    let a = (i as f32 + ring as f32 * 0.5) / *petals as f32 * TAU + r.range(-0.06, 0.06);
                    let len = r.range(0.42, 0.48) * if ring == 1 { 0.86 } else { 1.0 };
                    let tone = r.range(0.9, 1.06) * if ring == 0 { 0.86 } else { 1.0 };
                    let line = path(vec2(0.5, 0.5), a, r.range(-0.12, 0.12), len, 12);
                    let w = wide * PI * 0.48 / *petals as f32;
                    blade(&mut p, &line, |t| w * (PI * (0.08 + 0.86 * t.powf(1.25))).sin().max(0.0).powf(0.55) * (1.0 - notch * smoothstep(0.93, 1.0, t)), |t| inner.lerp(color, smoothstep(0.12, 0.6, t)) * tone);
                }
            }
            let n = p.w;
            for y in 0..n { for x in 0..n {
                let q = vec2((x as f32 + 0.5) / n as f32, (y as f32 + 0.5) / n as f32) - 0.5;
                let d = q.length() / eye;
                if d < 1.0 {
                    let grain = clouds(q + 0.5, [60, 60], 2, 9);
                    p.color[y * n + x] = (middle * (0.7 + 0.6 * grain) * (1.1 - 0.35 * d)).extend(1.0);
                    p.normal[y * n + x] = vec3(q.x / eye, -q.y / eye, 1.0).normalize();
                }
            } }
        }
    }
    p.half()
}
fn path(from: Vec2, angle: f32, bend: f32, len: f32, steps: usize) -> Vec<Vec2> {
    let mut at = from;
    (0..=steps).map(|i| { let out = at; let t = (i as f32 + 0.5) / steps as f32; at += Vec2::from_angle(angle + bend * t * t) * len / steps as f32; out }).collect()
}
/// A long leaf along a line: half its width and its colour for every place, with a fold in its middle.
fn blade(p: &mut Picture, line: &[Vec2], half: impl Fn(f32) -> f32, color: impl Fn(f32) -> Vec3) {
    let n = p.w as f32;
    let most = (0..=20).map(|i| half(i as f32 / 20.0)).fold(0.0, f32::max) + 0.004;
    let parts = line.len() - 1;
    let (mut lo, mut hi) = (Vec2::ONE, Vec2::ZERO);
    for q in line { lo = lo.min(*q - most); hi = hi.max(*q + most) }
    for y in (((1.0 - hi.y) * n).max(0.0) as usize)..=((1.0 - lo.y) * n).clamp(0.0, n - 1.0) as usize {
        for x in ((lo.x * n).max(0.0) as usize)..=(hi.x * n).clamp(0.0, n - 1.0) as usize {
            let q = vec2((x as f32 + 0.5) / n, 1.0 - (y as f32 + 0.5) / n);
            let mut best = (f32::MAX, 0.0, 0.0, Vec2::X);
            for (i, w) in line.windows(2).enumerate() {
                let d = w[1] - w[0];
                let t = ((q - w[0]).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                let off = q - w[0] - d * t;
                if off.length_squared() < best.0 { best = (off.length_squared(), (i as f32 + t) / parts as f32, d.perp_dot(off).signum() * off.length(), d.normalize()) }
            }
            let (_, t, s, way) = best;
            let w = half(t);
            let i = y * p.w + x;
            if s.abs() < w && w > 0.0 {
                let e = s / w;
                let c = color(t) * (1.0 - 0.16 * smoothstep(0.25, 0.0, e.abs())) * (0.92 + 0.12 * e.abs());
                p.color[i] = c.extend(1.0);
                let across = vec2(-way.y, way.x) * (e.signum() * 0.35 + e * 0.25);
                p.normal[i] = vec3(across.x, across.y, 1.0).normalize();
            } else if s.abs() < w + 0.006 && p.color[i].w > 0.0 {
                let c = p.color[i];
                p.color[i] = (c.truncate() * 0.8).extend(c.w);
            }
        }
    }
}
/// Grains in two rows with a beard, at the end of a stem.
fn ear(p: &mut Picture, line: &[Vec2], width: f32, color: Vec3, r: &mut Rng) {
    let n = line.len();
    let (a, b) = (line[n - 1], line[n - 2]);
    let way = (a - b).normalize();
    let angle = way.to_angle();
    for i in 0..18 {
        let at = a - way * (0.19 - i as f32 * 0.0105);
        let s = if i % 2 == 0 { 1.0 } else { -1.0 };
        let beard = path(at, angle + s * 0.24, -s * 0.12, r.range(0.1, 0.14), 4);
        blade(p, &beard, |t| 0.0022 * (1.0 - t * 0.6), |_| color * 1.08);
        let grain = path(at, angle + s * 0.42, -s * 0.5, 0.034, 5);
        let tone = r.range(0.85, 1.12);
        blade(p, &grain, |t| (width * 0.55).clamp(0.007, 0.011) * (PI * (0.1 + 0.85 * t)).sin().max(0.0).powf(0.7), |t| color * tone * (0.85 + 0.25 * t));
    }
}
/// The brown head of a reed.
fn tail(p: &mut Picture, line: &[Vec2], width: f32) {
    let n = line.len();
    let way = (line[n - 1] - line[n - 2]).normalize();
    let from = line[n - 1] - way * 0.2;
    blade(p, &path(from, way.to_angle(), 0.0, 0.15, 6), |t| (width * 0.95).max(0.013) * (0.15 + 0.85 * (PI * (0.04 + 0.92 * t)).sin().max(0.0).powf(0.22)), |t| vec3(0.29, 0.19, 0.11) * (0.85 + 0.3 * t));
}

// ---------------------------------------------------------------- mushrooms

/// Closed caps and stems, turned around their own axis: no cards.
fn mushrooms(m: &Mushrooms, h: f32, wish: &Wish, r: &mut Rng) -> (Tree, Pictures) {
    let mut p = Part::default();
    let mut closed: (Vec<Vec3>, Vec<[u32; 3]>) = Default::default();
    let n = m.count[0] + r.index(m.count[1] - m.count[0] + 1);
    let mut lists: [Vec<[u32; 3]>; 3] = Default::default();
    let first = r.range(0.0, TAU);
    let one: Vec<(Vec3, f32, f32, f32)> = (0..n).map(|i| {
        let own = if i == 0 { 1.0 } else { r.range(0.38, 0.75) };
        let far = if i == 0 { 0.0 } else { r.range(0.85, 1.2) * m.cap * h };
        let a = first + i as f32 * 2.1 + r.range(-0.3, 0.3);
        (vec3(a.cos() * far, a.sin() * far, 0.0), own, r.range(0.0, TAU), r.range(0.02, 0.12) + if i > 0 { 0.1 } else { 0.0 })
    }).collect();
    // the line that is turned: radius, height, place in the picture (0 to 0.5 stem and gills, 0.5 to 1 cap)
    let cap = |t: f32| { let a = t * PI / 2.0; (m.cap * a.cos(), 1.0 - m.flat * (1.0 - a.sin())) };
    let rim = cap(0.0);
    let outline = |fine: bool| -> Vec<(f32, f32, f32)> {
        let s = m.stem;
        let mut v = vec![(s * 1.25, -0.06, 0.02), (s * 1.12, 0.12, 0.12), (s * 0.85, rim.1 - 0.05, 0.3), (m.cap * 0.82, rim.1 - 0.03, 0.47), (rim.0, rim.1, 0.52)];
        if !fine { v = vec![v[0], v[2], v[4]] }
        for t in if fine { &[0.22f32, 0.48, 0.74][..] } else { &[0.5] } { let c = cap(*t); v.push((c.0, c.1, 0.52 + 0.46 * t)) }
        v
    };
    for (step, (sides, fine, list)) in [(12usize, true, 0usize), (7, false, 1)].into_iter().enumerate() {
        for (at, own, turn, lean) in &one {
            let size = own * h;
            let tilt = Quat::from_axis_angle(vec3(turn.cos(), turn.sin(), 0.0), *lean);
            let line = outline(fine);
            let base = p.points.len() as u32;
            let hard = closed.0.len() as u32;
            let place = |r: f32, z: f32, a: f32| *at + tilt * vec3(a.cos() * r, a.sin() * r, z) * size;
            for (k, (rad, z, v)) in line.iter().enumerate() {
                let before = line[k.saturating_sub(1)];
                let after = line[(k + 1).min(line.len() - 1)];
                let slope = vec2(after.1 - before.1, before.0 - after.0).normalize_or(Vec2::X);
                for j in 0..=sides {
                    let a = turn + j as f32 / sides as f32 * TAU;
                    p.points.push(place(*rad, *z, a));
                    p.normals.push(tilt * vec3(a.cos() * slope.x, a.sin() * slope.x, slope.y));
                    p.uvs.push(vec2(j as f32 / sides as f32, *v));
                    p.colors.push([0.0, 0.0, 0.0, if *v < 0.5 { lerp(0.8, 0.6, *v * 2.0) } else { 1.0 }]);
                    if step == 0 && j < sides { closed.0.push(place(*rad, *z, a)) }
                }
            }
            let row = sides as u32 + 1;
            for k in 0..line.len() as u32 - 1 { for j in 0..sides as u32 {
                let (a, b, c, d) = (base + k * row + j, base + k * row + j + 1, base + (k + 1) * row + j + 1, base + (k + 1) * row + j);
                lists[list].extend([[a, b, c], [a, c, d]]);
                if step == 0 { let q = sides as u32; let (a, b, c, d) = (hard + k * q + j, hard + k * q + (j + 1) % q, hard + (k + 1) * q + (j + 1) % q, hard + (k + 1) * q + j); closed.1.extend([[a, b, c], [a, c, d]]) }
            } }
            // the top and the underside
            for (k, z, up, v) in [(line.len() as u32 - 1, cap(1.0).1, 1.0, 1.0), (0, line[0].1, -1.0, 0.0)] {
                p.points.push(place(0.0, z, 0.0)); p.normals.push(tilt * Vec3::Z * up); p.uvs.push(vec2(0.5, v)); p.colors.push([0.0, 0.0, 0.0, 1.0]);
                let tip = p.points.len() as u32 - 1;
                let q = sides as u32;
                if step == 0 { closed.0.push(place(0.0, z, 0.0)) }
                let hard_tip = closed.0.len() as u32 - 1;
                for j in 0..q {
                    let (a, b) = (base + k * row + j, base + k * row + j + 1);
                    lists[list].push(if up > 0.0 { [a, b, tip] } else { [b, a, tip] });
                    if step == 0 { let (a, b) = (hard + k * q + j, hard + k * q + (j + 1) % q); closed.1.push(if up > 0.0 { [a, b, hard_tip] } else { [b, a, hard_tip] }) }
                }
            }
        }
    }
    // far away the largest one is enough, with fewer sides: every third triangle ring of the middle step would tear, so a small roof on a post
    let (at, own, ..) = one[0];
    let base = p.points.len() as u32;
    let size = own * h;
    for (rad, z, v) in [(m.stem, -0.03, 0.1), (m.cap, rim.1, 0.55)] { for j in 0..4 { let a = j as f32 * TAU / 4.0; p.points.push(at + vec3(a.cos() * rad, a.sin() * rad, z) * size); p.normals.push(vec3(a.cos(), a.sin(), 0.5).normalize()); p.uvs.push(vec2(j as f32 / 4.0, v)); p.colors.push([0.0, 0.0, 0.0, 1.0]) } }
    p.points.push(at + Vec3::Z * size); p.normals.push(Vec3::Z); p.uvs.push(vec2(0.5, 0.95)); p.colors.push([0.0, 0.0, 0.0, 1.0]);
    for j in 0..4u32 { let o = (j + 1) % 4; lists[2].extend([[base + j, base + o, base + 4 + o], [base + j, base + 4 + o, base + 4 + j], [base + 4 + j, base + 4 + o, base + 8]]) }
    [p.near, p.middle, p.far] = lists;

    // ---- the picture: below the stem and the gills, above the cap with its dots
    let s = (wish.pixels).clamp(64, 1024);
    let (color, rim_color, flesh) = (hex(&m.color), hex(&m.rim), hex(&m.flesh));
    let mut picture = Picture::new(s, s);
    let mut orm = Vec::with_capacity(s * s * 3);
    let mut spots = Rng::new(77);
    let dots: Vec<Vec3> = (0..26).map(|i| vec3((i as f32 * 0.618_034).fract(), spots.range(0.56, 0.93), spots.range(0.03, 0.065))).collect();
    for i in 0..s * s {
        let at = vec2((i % s) as f32 + 0.5, s as f32 - (i / s) as f32 - 0.5) / s as f32;
        let grain = clouds(at, [30, 30], 3, 21);
        let mut n = Vec3::Z;
        let (c, rough) = if at.y < 0.5 {
            let gills = smoothstep(0.36, 0.4, at.y);
            let fibre = clouds(at, [70, 4], 2, 22);
            let line = (at.x * 64.0 * TAU).sin();
            n = vec3(line * 0.4 * gills, 0.0, 1.0).normalize();
            (flesh * (0.82 + 0.22 * fibre) * lerp(1.0, 0.72 + 0.2 * line, gills) * lerp(0.72, 1.0, smoothstep(0.0, 0.14, at.y)), 0.85)
        } else {
            let t = (at.y - 0.52) / 0.48;
            let mut c = rim_color.lerp(color, smoothstep(0.0, 0.45, t)) * (0.88 + 0.24 * grain);
            let round = (PI / 2.0 * t).cos().max(0.12);
            let mut rough = 0.42;
            if m.dots > 0.0 {
                for d in &dots {
                    let dx = ((at.x - d.x + 1.5).fract() - 0.5) * round * 2.6;
                    let q = vec2(dx, at.y - d.y) / (d.z * m.dots);
                    let k = q.length() + (grain - 0.5) * 0.5;
                    if k < 1.0 { c = vec3(0.93, 0.89, 0.8) * (0.85 + 0.25 * grain); rough = 0.8; if k > 0.6 { n = vec3(q.x, q.y, 1.4).normalize() } }
                }
            }
            (c, rough)
        };
        picture.color[i] = c.extend(1.0);
        picture.normal[i] = n;
        orm.extend([255, (rough * 255.0) as u8, 0]);
    }
    let tree = Tree { kind: wish.kind.clone(), height: h, trunk: None, bark_name: format!("{}_skin", wish.kind), moss: 0.0, snow: false, steps: steps(h), wood: p, leaves: Part::default(), closed, skeleton: None };
    (tree, Pictures { leaves: None, bark: picture, bark_orm: png(image::RgbImage::from_raw(s as u32, s as u32, orm).unwrap().into()) })
}
