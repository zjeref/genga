//! Patterns for brushes: what other programs call alphas or stamps. A height picture that a brush
//! presses into the surface, drawn here from numbers or taken from any picture.

use super::*;
use std::f32::consts::{PI, TAU};

/// Heights over a square: 0 leaves the surface alone, 1 is the full depth, less than 0 goes the other way.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    side: usize,
    height: Vec<f32>,
    /// goes on without a visible edge when laid side by side
    tiles: bool,
}
/// How a pattern lies on the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lay {
    /// stays where it is on the surface, however often the brush passes
    Surface,
    /// one print for each time the brush is set down
    Stamp,
    /// runs along the stroke like the bead of a weld
    Along,
}
/// A pattern ready for a brush.
#[derive(Clone, Debug)]
pub struct Pressed {
    pub pattern: Arc<Pattern>,
    pub lay: Lay,
    /// metres until it repeats; not used by stamps, which are as large as the brush
    pub size: f32,
    /// turns the print, radians
    pub roll: f32,
}
use Lay::*;

/// Name, how it lies, its size compared with the brush, what it is.
pub const PATTERNS: [(&str, Lay, f32, &str); 21] = [
    ("cast", Surface, 1.0, "grain of cast iron, with a few pits"),
    ("hammered", Surface, 2.0, "beaten sheet metal"),
    ("dents", Surface, 4.0, "a few soft hollows from use"),
    ("scratches", Surface, 3.0, "fine cuts in all directions"),
    ("brushed", Surface, 1.0, "fine lines in one direction"),
    ("knurl", Surface, 0.8, "the pressed grip of a tool handle"),
    ("tread", Surface, 1.5, "raised bars of a floor plate"),
    ("cracks", Surface, 3.0, "dried mud, old paint"),
    ("pores", Surface, 1.0, "skin seen close"),
    ("wrinkles", Surface, 1.5, "fine folds of old skin"),
    ("leather", Surface, 1.0, "grained hide"),
    ("scales", Surface, 1.5, "overlapping, of a fish or dragon"),
    ("weave", Surface, 0.6, "threads of cloth"),
    ("bark", Surface, 3.0, "furrows of a tree"),
    ("stone", Surface, 3.0, "rough natural rock"),
    ("bolt", Stamp, 1.0, "a hexagon head on its washer"),
    ("rivet", Stamp, 1.0, "a round head"),
    ("screw", Stamp, 1.0, "a round head with a cross"),
    ("bullet_hole", Stamp, 1.0, "a hole with a raised rim"),
    ("weld", Along, 1.0, "the rippled bead of a weld"),
    ("stitches", Along, 1.6, "a seam sewn with thick thread"),
];

const SIDE: usize = 512;

impl Pattern {
    /// One of [`PATTERNS`], and how it lies.
    pub fn named(name: &str) -> Result<(Pattern, Lay, f32)> {
        let k = name.to_lowercase().replace([' ', '-'], "_");
        let (n, lay, size, _) = PATTERNS.iter().find(|p| p.0 == k).ok_or_else(|| Error::not_found("pattern", name, PATTERNS.iter().map(|p| p.0)))?;
        Ok((draw(n), *lay, *size))
    }
    /// From the brightness of a picture, row by row from the top: black leaves the surface, white is the
    /// full depth. Pictures that are not square keep their proportions inside the square.
    pub fn picture(width: usize, height: usize, light: &[f32], tiles: bool) -> Result<Pattern> {
        if width == 0 || height == 0 || light.len() != width * height {
            return Err(Error::invalid("the picture for the pattern is empty"));
        }
        let side = width.max(height).min(2048);
        let (sx, sy) = if tiles { (width as f32, height as f32) } else { let l = width.max(height) as f32; (l, l) };
        let out = (0..side * side).into_par_iter().map(|i| {
            let (u, v) = (((i % side) as f32 + 0.5) / side as f32, 1.0 - ((i / side) as f32 + 0.5) / side as f32);
            // the middle of the picture comes to the middle of the square
            let x = (u - 0.5) * sx + width as f32 * 0.5;
            let y = (v - 0.5) * sy + height as f32 * 0.5;
            if x < 0.0 || y < 0.0 || x >= width as f32 || y >= height as f32 { 0.0 } else { light[y as usize * width + x as usize].clamp(0.0, 1.0) }
        });
        Ok(Pattern { side, height: out.collect(), tiles })
    }
    /// Height at a place, soft between the points. Outside the square a stamp has none.
    pub fn at(&self, u: f32, v: f32) -> f32 {
        let n = self.side as i64;
        if !(u.is_finite() && v.is_finite()) || !self.tiles && !((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)) {
            return 0.0;
        }
        let (x, y) = (u.rem_euclid(1.0) * n as f32 - 0.5, v.rem_euclid(1.0) * n as f32 - 0.5);
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        let (fx, fy) = (x - i as f32, y - j as f32);
        let p = |i: i64, j: i64| {
            let (i, j) = if self.tiles { (i.rem_euclid(n), j.rem_euclid(n)) } else { (i.clamp(0, n - 1), j.clamp(0, n - 1)) };
            self.height[(j * n + i) as usize]
        };
        let (a, b) = (p(i, j) + (p(i + 1, j) - p(i, j)) * fx, p(i, j + 1) + (p(i + 1, j + 1) - p(i, j + 1)) * fx);
        a + (b - a) * fy
    }
    /// Lowest and highest place.
    pub fn range(&self) -> (f32, f32) {
        self.height.iter().fold((0.0, 0.0), |r, h| (r.0.min(*h), r.1.max(*h)))
    }
    pub fn side(&self) -> usize {
        self.side
    }
    pub fn heights(&self) -> &[f32] {
        &self.height
    }
}
impl Pressed {
    /// Height where a point lies on the surface: seen from three sides and mixed by the direction it faces.
    pub fn on_surface(&self, p: Vec3, n: Vec3) -> f32 {
        let (s, c) = self.roll.sin_cos();
        let q = p / self.size.max(1e-9);
        let mut w = n.abs().powf(6.0);
        w /= (w.x + w.y + w.z).max(1e-12);
        let one = |k: f32, a: f32, b: f32| if k < 1e-3 { 0.0 } else { k * self.pattern.at(a * c - b * s, a * s + b * c) };
        one(w.x, q.y, q.z) + one(w.y, q.x, q.z) + one(w.z, q.x, q.y)
    }
}

// ------------------------------------------------------------ drawing them

/// Smooth noise that repeats after `cells`.
fn noise(x: f32, y: f32, cells: [i32; 2], seed: u64) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let s = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let at = |a: i32, b: i32| {
        let g = dice(a.rem_euclid(cells[0]), b.rem_euclid(cells[1]), seed)[0] * TAU;
        (g.cos(), g.sin())
    };
    let dot = |a: i32, b: i32| { let g = at(i as i32 + a, j as i32 + b); g.0 * (fx - a as f32) + g.1 * (fy - b as f32) };
    let (u, v) = (s(fx), s(fy));
    let (p, q) = (dot(0, 0) + (dot(1, 0) - dot(0, 0)) * u, dot(0, 1) + (dot(1, 1) - dot(0, 1)) * u);
    (p + (q - p) * v) * 1.5
}
/// Noise in several sizes; `u`, `v` from 0 to 1.
fn layers(u: f32, v: f32, cells: [i32; 2], octaves: u32, seed: u64) -> f32 {
    let (mut sum, mut k) = (0.0, 1.0);
    for o in 0..octaves {
        let c = cells.map(|c| c << o);
        sum += k * noise(u * c[0] as f32, v * c[1] as f32, c, seed + o as u64);
        k *= 0.5;
    }
    sum
}
/// Three random numbers from 0 to 1 for a cell.
fn dice(a: i32, b: i32, seed: u64) -> [f32; 3] {
    let mut r = Rng::new((a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ seed.wrapping_mul(0x1656_67B1_9E37_79F9));
    r.f32();
    [r.f32(), r.f32(), r.f32()]
}
/// Scattered points that repeat: distance to the nearest two (in cells), and the number of the nearest.
fn cells(u: f32, v: f32, n: i32, seed: u64) -> (f32, f32, [f32; 3]) {
    long_cells(u, v, [n, n], seed)
}
fn long_cells(u: f32, v: f32, n: [i32; 2], seed: u64) -> (f32, f32, [f32; 3]) {
    let (x, y) = (u * n[0] as f32, v * n[1] as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let mut best = (f32::MAX, f32::MAX, [0.0; 3]);
    for a in -2..=2 {
        for b in -2..=2 {
            let d = dice((i + a).rem_euclid(n[0]), (j + b).rem_euclid(n[1]), seed);
            let q = ((i + a) as f32 + 0.15 + 0.7 * d[0] - x).hypot((j + b) as f32 + 0.15 + 0.7 * d[1] - y);
            if q < best.0 {
                best = (q, best.0, d);
            } else if q < best.1 {
                best.1 = q;
            }
        }
    }
    best
}
fn draw(name: &str) -> Pattern {
    let tiles = !matches!(name, "bolt" | "rivet" | "screw" | "bullet_hole");
    let step = |a: f32, b: f32, x: f32| smoothstep(a, b, x);
    if name == "scratches" {
        return scratches();
    }
    let f = |u: f32, v: f32| -> f32 {
        // from the middle, -1 to 1
        let (x, y) = (u * 2.0 - 1.0, v * 2.0 - 1.0);
        let r = x.hypot(y);
        match name {
            "cast" => {
                let (d, _, k) = cells(u, v, 22, 5);
                0.42 * layers(u, v, [28, 28], 4, 1) + 0.16 * layers(u, v, [5, 5], 2, 2) - if k[2] > 0.82 { step(0.42, 0.10, d) * 0.9 } else { 0.0 }
            }
            "hammered" => { let (d, e, k) = cells(u, v, 7, 3); let r = (d / (0.5 * (d + e)).max(1e-3)).min(1.0); -(0.55 + 0.45 * k[2]) * (1.0 - r * r) * step(-0.05, 0.45, e - d) }
            "dents" => { let (d, _, k) = cells(u, v, 5, 9); if k[2] > 0.45 { -step(0.25 + 0.35 * k[2], 0.0, d + 0.06 * noise(u * 20.0, v * 20.0, [20, 20], 4)) * (0.4 + 0.6 * k[2]) } else { 0.0 } }
            "brushed" => 0.7 * noise(u * 4.0, v * 160.0, [4, 160], 6) + 0.3 * noise(u * 9.0, v * 310.0, [9, 310], 7),
            "knurl" => { let t = |x: f32| 1.0 - (x.rem_euclid(1.0) * 2.0 - 1.0).abs(); (t((u + v) * 6.0).min(t((u - v) * 6.0)) * 1.25).min(1.0) }
            "tread" => {
                // bars that lie across each other, as on the floor of a truck
                let n = 4.0;
                let (i, j) = ((u * n).floor(), (v * n).floor());
                let (a, b) = (u * n - i - 0.5, v * n - j - 0.5);
                let (a, b) = if (i + j) as i32 % 2 == 0 { (a + b, a - b) } else { (a - b, a + b) };
                step(1.06, 0.86, ((a / 0.78).powi(2) + (b / 0.19).powi(2)).sqrt())
            }
            "cracks" => { let w = 0.05 * layers(u, v, [6, 6], 3, 8); let (d, e, k) = cells(u + w, v + w * 0.8, 6, 2); -step(0.10, 0.015, e - d) + 0.10 * k[2] * step(0.0, 0.3, e - d) }
            "pores" => { let (d, _, k) = cells(u, v, 26, 1); -step(0.42, 0.05, d) * (0.35 + 0.65 * k[2]) + 0.12 * layers(u, v, [14, 14], 2, 6) }
            "wrinkles" => { let (a, b) = (u + 0.05 * layers(u, v, [5, 5], 2, 3), v + 0.05 * layers(u, v, [5, 5], 2, 4)); let (d, e, k) = long_cells(a, b, [5, 17], 2); let (d2, e2, _) = long_cells(a, b, [13, 34], 8); -step(0.30, 0.0, e - d) * (0.55 + 0.45 * k[2]) - 0.25 * step(0.25, 0.0, e2 - d2) }
            "leather" => { let (d, e, k) = cells(u + 0.01 * noise(u * 30.0, v * 30.0, [30, 30], 1), v, 20, 7); step(0.0, 0.34, e - d) * (0.75 + 0.25 * k[2]) }
            "scales" => {
                // rows from the top, each covers the roots of the one below
                let n = 8.0;
                let mut best = 0f32;
                for k in 0..3 {
                    let row = (v * n).floor() + k as f32;
                    let shift = if row.rem_euclid(2.0) == 0.0 { 0.0 } else { 0.5 };
                    let (a, b) = ((u * n + shift).rem_euclid(1.0) - 0.5, row + 1.0 - v * n);
                    let inside = step(1.02, 0.94, ((a / 0.56).powi(2) + (b / 1.75).powi(2)).sqrt());
                    best = best.max(inside * (0.25 + 0.75 * (b / 1.75)) * (1.0 - 0.9 * a * a));
                }
                best
            }
            "weave" => {
                let n = 8.0;
                let over = ((u * n).floor() + (v * n).floor()) as i32 % 2 == 0;
                let (a, b) = ((u * n).fract() - 0.5, (v * n).fract() - 0.5);
                let (l, c) = if over { (a, b) } else { (b, a) };
                (1.0 - (2.0 * c).powi(2)).max(0.0).sqrt() * (0.35 + 0.65 * (PI * l).cos())
            }
            "bark" => { let w = 0.20 * layers(u, v, [3, 2], 3, 1); let h = noise((u + w * 0.5) * 9.0, (v + w) * 2.0, [9, 2], 2); (1.0 - step(0.30, 0.0, h.abs()) * 1.5).max(-0.5) * 0.7 + 0.25 * layers(u, v, [16, 8], 3, 5) }
            "stone" => { let (d, e, _) = cells(u, v, 4, 3); 0.75 * layers(u, v, [4, 4], 6, 1) + 0.35 * (e - d).min(0.5) - 0.1 },
            "bolt" => {
                // a washer, and the six sides of the head above it with its edge turned off round
                let a = y.atan2(x).rem_euclid(PI / 3.0) - PI / 6.0;
                let hex = r * a.cos();
                let washer = 0.28 * step(0.97, 0.91, r);
                washer.max(step(0.665, 0.625, hex) * (0.96 - 0.16 * step(0.58, 0.74, r)))
            }
            "rivet" => (1.0 - (r / 0.92).powi(2)).max(0.0).powf(0.55),
            "screw" => {
                let head = (1.0 - (r / 0.92).powi(2)).max(0.0).powf(0.35) * 0.75;
                let cross = step(0.13, 0.09, x.abs()) * step(0.56, 0.50, y.abs()) + step(0.13, 0.09, y.abs()) * step(0.56, 0.50, x.abs());
                head - 0.6 * cross.min(1.0)
            }
            "bullet_hole" => {
                let w = r * (1.0 + 0.16 * noise(y.atan2(x) / TAU * 9.0 + 9.0, 0.5, [9, 1], 3));
                0.45 * step(0.28, 0.42, w) * step(0.90, 0.46, w) - step(0.40, 0.24, w)
            }
            "weld" => {
                // drops that froze one behind the other: each has a round front
                let across = (1.0 - (y / 0.93).powi(2)).max(0.0);
                let ripple = ((u * 4.0 + 0.55 * across.sqrt()).fract() - 0.5).abs() * 2.0;
                across.powf(0.55) * (0.72 + 0.28 * ripple.powf(0.6))
            }
            "stitches" => {
                // a loop of thread that dives into a hole at both ends
                let x = (u.rem_euclid(1.0) - 0.5).abs();
                let round = ((x - 0.24).max(0.0) / 0.14).hypot(y / 0.40);
                let thread = (1.0 - round * round).max(0.0).sqrt() * (0.8 + 0.2 * (1.0 - (x / 0.38).powi(2)).max(0.0));
                let twist = 0.86 + 0.14 * (TAU * (u * 7.0 + y * 0.9)).sin();
                let hole = step(0.55, 0.15, ((x - 0.41) / 0.09).hypot(y / 0.40));
                thread * twist - 0.45 * hole * (1.0 - thread) - 0.14 * step(0.95, 0.45, y.abs()) * (1.0 - thread)
            }
            _ => 0.0,
        }
    };
    let h = (0..SIDE * SIDE).into_par_iter().map(|i| f(((i % SIDE) as f32 + 0.5) / SIDE as f32, ((i / SIDE) as f32 + 0.5) / SIDE as f32).clamp(-1.0, 1.0)).collect();
    Pattern { side: SIDE, height: h, tiles }
}
/// Thin cuts, each with a tiny ridge of pushed-up metal beside it.
fn scratches() -> Pattern {
    let mut h = vec![0f32; SIDE * SIDE];
    let mut r = Rng::new(41);
    for k in 0..90 {
        let long = k % 6 == 0;
        let (x, y, a) = (r.f32(), r.f32(), r.f32() * TAU);
        let (len, deep, wide) = (if long { 0.35 + 0.4 * r.f32() } else { 0.05 + 0.18 * r.f32() }, if long { 1.0 } else { 0.25 + 0.5 * r.f32() }, if long { 2.2 } else { 1.4 });
        let bend = (r.f32() - 0.5) * 0.5;
        let n = (len * SIDE as f32 * 2.0) as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let b = a + bend * (t - 0.5);
            let (cx, cy) = ((x + b.cos() * len * (t - 0.5)) * SIDE as f32, (y + b.sin() * len * (t - 0.5)) * SIDE as f32);
            let fade = (1.0 - (2.0 * t - 1.0).powi(2)).max(0.0).sqrt();
            let reach = (wide * 2.5f32).ceil() as i32;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (px, py) = (cx.floor() + dx as f32, cy.floor() + dy as f32);
                    let d = (px + 0.5 - cx).hypot(py + 0.5 - cy) / wide;
                    let v = if d < 1.0 { -deep * fade * (1.0 - d * d) } else { 0.18 * deep * fade * (1.0 - ((d - 1.4) / 0.5).powi(2)).max(0.0) };
                    let q = &mut h[(py as i32).rem_euclid(SIDE as i32) as usize * SIDE + (px as i32).rem_euclid(SIDE as i32) as usize];
                    // the deepest cut wins, ridges only where nothing is cut
                    *q = if v < 0.0 { q.min(v) } else if *q >= 0.0 { q.max(v) } else { *q };
                }
            }
        }
    }
    Pattern { side: SIDE, height: h, tiles: true }
}
