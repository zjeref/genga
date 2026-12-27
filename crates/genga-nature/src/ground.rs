//! Ground that repeats without a seam. Every blade, leaf and stone is laid down with its height, and the higher one wins;
//! colour, relief and shade all come from that one landscape.

use crate::paint::{Picture, clouds, grid, hex, png};
use genga_core::*;
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub struct Ground {
    pub picture: Picture,
    /// light in the gaps, roughness, metal: three bytes for each pixel
    pub orm: Vec<u8>,
    /// metres that the picture covers
    pub wide: f32,
}
impl Ground {
    pub fn orm_png(&self) -> Vec<u8> {
        png(image::RgbImage::from_raw(self.picture.w as u32, self.picture.h as u32, self.orm.clone()).unwrap().into())
    }
    pub fn roughness_png(&self) -> Vec<u8> {
        png(image::GrayImage::from_raw(self.picture.w as u32, self.picture.h as u32, self.orm.iter().skip(1).step_by(3).copied().collect()).unwrap().into())
    }
}
/// Name, metres that the picture covers.
const GROUNDS: [(&str, f32); 8] = [("grass", 2.0), ("forest_floor", 2.0), ("dirt", 3.0), ("sand", 2.5), ("snow", 3.0), ("gravel", 1.2), ("cliff", 4.0), ("mud", 3.0)];
pub fn grounds() -> Vec<&'static str> {
    GROUNDS.map(|g| g.0).to_vec()
}

struct Sheet {
    n: usize,
    wide: f32,
    z: Vec<f32>,
    color: Vec<Vec3>,
    rough: Vec<f32>,
}
impl Sheet {
    /// The land below everything: height in metres, colour, roughness for a place from 0 to 1.
    fn new(n: usize, wide: f32, f: impl Fn(Vec2) -> (f32, Vec3, f32) + Sync) -> Sheet {
        let all: Vec<_> = (0..n * n).into_par_iter().map(|i| f(vec2((i % n) as f32 + 0.5, (i / n) as f32 + 0.5) / n as f32)).collect();
        Sheet { n, wide, z: all.iter().map(|a| a.0).collect(), color: all.iter().map(|a| a.1).collect(), rough: all.iter().map(|a| a.2).collect() }
    }
    fn height(&self, at: Vec2) -> f32 {
        let n = self.n as i32;
        let p = (at / self.wide * self.n as f32).floor();
        self.z[(p.y as i32).rem_euclid(n) as usize * self.n + (p.x as i32).rem_euclid(n) as usize]
    }
    /// Lay one thing down: `f` tells for the way from its middle, in metres, how high it is there and its colour. What leaves on one side comes in on the other.
    fn lay(&mut self, at: Vec2, reach: f32, rough: f32, f: impl Fn(Vec2) -> Option<(f32, Vec3)>) {
        let k = self.n as f32 / self.wide;
        let (lo, hi) = (((at - reach) * k).floor(), ((at + reach) * k).ceil());
        let n = self.n as i32;
        for y in lo.y as i32..=hi.y as i32 { for x in lo.x as i32..=hi.x as i32 {
            let Some((z, c)) = f((vec2(x as f32, y as f32) + 0.5) / k - at) else { continue };
            let i = y.rem_euclid(n) as usize * self.n + x.rem_euclid(n) as usize;
            if z > self.z[i] { self.z[i] = z; self.color[i] = c; self.rough[i] = rough }
        } }
    }
    /// The mean height around each place, `r` pixels far.
    fn around(&self, r: usize) -> Vec<f32> {
        let n = self.n;
        let pass = |src: &[f32], down: bool| -> Vec<f32> {
            let at = |line: usize, i: usize| if down { src[(i % n) * n + line] } else { src[line * n + i % n] };
            let lines: Vec<Vec<f32>> = (0..n).into_par_iter().map(|line| {
                let mut sum: f32 = (0..2 * r + 1).map(|i| at(line, i + n - r)).sum();
                (0..n).map(|i| { let v = sum / (2 * r + 1) as f32; sum += at(line, i + r + 1) - at(line, i + 2 * n - r); v }).collect()
            }).collect();
            if down { (0..n * n).into_par_iter().map(|i| lines[i % n][i / n]).collect() } else { lines.concat() }
        };
        let once = pass(&pass(&self.z, false), true);
        pass(&pass(&once, false), true)
    }
    /// `relief`: how steep it looks; `depth`: metres below its surroundings where it is as dark as it gets.
    fn finish(self, relief: f32, depth: f32) -> Ground {
        let n = self.n;
        let metre = n as f32 / self.wide;
        let near = self.around((0.006 * metre).max(1.0) as usize);
        let far = self.around((0.03 * metre).max(2.0) as usize);
        let z = |x: i32, y: i32| self.z[y.rem_euclid(n as i32) as usize * n + x.rem_euclid(n as i32) as usize];
        let mut picture = Picture::new(n, n);
        let mut orm = Vec::with_capacity(n * n * 3);
        for i in 0..n * n {
            let (x, y) = ((i % n) as i32, (i / n) as i32);
            // row 0 is the top, the land runs downwards
            let slope = vec2(z(x + 1, y) - z(x - 1, y), z(x, y - 1) - z(x, y + 1)) * metre * 0.5 * relief;
            let slope = slope * (1.6 / slope.length().max(1.6));
            let low = ((near[i] - self.z[i]).max(0.0) * 0.6 + (far[i] - self.z[i]).max(0.0) * 0.6) / depth;
            let light = 1.0 - 0.72 * (1.0 - (-1.6 * low).exp());
            picture.color[i] = (self.color[i] * lerp(1.0, light, 0.55)).extend(1.0);
            picture.normal[i] = vec3(-slope.x, -slope.y, 1.0).normalize();
            orm.extend([(light * 255.0) as u8, (self.rough[i].clamp(0.0, 1.0) * 255.0) as u8, 0]);
        }
        Ground { picture, orm, wide: self.wide }
    }
}
fn pick(r: &mut Rng, colors: &[&str]) -> Vec3 {
    hex(colors[r.index(colors.len())])
}
/// One blade that starts at `at` and bends: thin at both ends, a fold along its middle.
fn blade(s: &mut Sheet, r: &mut Rng, at: Vec2, angle: f32, len: f32, half: f32, rise: f32, color: Vec3) {
    let (dir, side) = (Vec2::from_angle(angle), Vec2::from_angle(angle + PI / 2.0));
    let bend = r.range(-0.45, 0.45);
    let ground = s.height(at) * 0.3;
    let own = r.range(0.0, 0.004);
    s.lay(at + dir * len / 2.0, len * 0.62, 0.72, |d| {
        let d = d + dir * len / 2.0;
        let t = d.dot(dir) / len;
        if !(0.0..=1.0).contains(&t) { return None }
        let x = d.dot(side) - bend * t * t * len;
        let w = half * (1.0 - t).powf(0.6) * smoothstep(-0.12, 0.2, t);
        if x.abs() > w { return None }
        let fold = x / w.max(1e-5);
        // it rises, and its tip hangs again
        Some((ground + own + rise * (t * 1.7).sin().max(0.0) - 0.0006 * fold.abs(), color * (0.62 + 0.5 * t) * (1.0 + 0.14 * fold)))
    });
}
/// A stone that lies in the ground: no two have the same outline.
fn stone(s: &mut Sheet, r: &mut Rng, at: Vec2, size: f32, up: f32, color: Vec3) {
    let turn = r.range(0.0, TAU);
    let long = r.range(0.62, 1.0);
    let (a, b, c) = (r.range(0.0, TAU), r.range(0.0, TAU), r.next_u32());
    let edge = r.range(0.35, 0.75);
    let tilt = vec2(r.range(-0.25, 0.25), r.range(-0.25, 0.25));
    let z0 = s.height(at) - up * size * 0.35;
    s.lay(at, size * 1.25, 0.86, |d| {
        let q = Vec2::from_angle(-turn).rotate(d) / size * vec2(1.0, 1.0 / long);
        let way = q.to_angle();
        let out = q.length() / (1.0 + 0.13 * (way * 2.0 + a).sin() + 0.09 * (way * 3.0 + b).sin() + 0.05 * (way * 5.0 + a * 2.0).sin());
        if out >= 1.0 { return None }
        let grain = clouds(d * 6.0 + 0.5, [23, 23], 3, c) - 0.5;
        let z = z0 + size * up * ((1.0 - out * out).powf(edge) + d.dot(tilt) / size * 0.6 + grain * 0.12);
        Some((z, color * (0.9 + 0.5 * grain) * (0.86 + 0.18 * (1.0 - out))))
    });
}
/// A dry leaf that lies there, tilted and curled.
fn leaf(s: &mut Sheet, r: &mut Rng, at: Vec2, len: f32, lobes: f32, color: Vec3) {
    let angle = r.range(0.0, TAU);
    let (dir, side) = (Vec2::from_angle(angle), Vec2::from_angle(angle + PI / 2.0));
    let wide = len * r.range(0.24, 0.32) * if lobes > 0.0 { 1.15 } else { 0.9 };
    let (roll, pitch, curl, bend) = (r.range(-0.35, 0.35), r.range(-0.2, 0.25), r.range(-0.2, 0.5), r.range(-0.2, 0.2));
    let z0 = s.height(at) + 0.002;
    let vein = color * 1.22;
    s.lay(at, len * 0.62, 0.8, |d| {
        let t = d.dot(dir) / len + 0.5;
        if !(-0.1..=1.0).contains(&t) { return None }
        let x = d.dot(side) - bend * (t - 0.5) * (t - 0.5) * len;
        if t < 0.0 { return (x.abs() < 0.0012).then_some((z0, color * 0.7)) }
        let body = (PI * t.powf(0.85)).sin().max(0.0).powf(0.75);
        let w = wide * body * if lobes > 0.0 { 0.62 + 0.38 * (PI * (t * lobes + 0.12)).sin().abs().powf(0.7) } else { 1.0 };
        if x.abs() > w { return None }
        let e = x / wide;
        let rib = ((t * 7.0 - e.abs() * 1.6).fract() - 0.5).abs();
        let c = color.lerp(vein, smoothstep(0.09, 0.03, e.abs()).max(smoothstep(0.42, 0.5, rib) * 0.6)) * (0.88 + 0.22 * t);
        Some((z0 + x * roll + (t - 0.5) * len * pitch + e * e * curl * len * 0.22 - 0.001 * smoothstep(0.08, 0.0, e.abs()), c))
    });
}
fn twig(s: &mut Sheet, r: &mut Rng, at: Vec2, len: f32, half: f32, color: Vec3) {
    let angle = r.range(0.0, TAU);
    let (dir, side) = (Vec2::from_angle(angle), Vec2::from_angle(angle + PI / 2.0));
    let (bend, z0) = (r.range(-0.12, 0.12), s.height(at) + 0.002);
    s.lay(at, len * 0.55, 0.85, |d| {
        let t = d.dot(dir) / len;
        let x = d.dot(side) - bend * ((t * 5.0).sin() * 0.3 + t * t) * len;
        let w = half * (1.0 - 0.5 * (t + 0.5)) ;
        (t.abs() < 0.5 && x.abs() < w).then(|| { let e = x / w; (z0 + w * (1.0 - e * e).sqrt(), color * (0.8 + 0.3 * (1.0 - e.abs()))) })
    });
}
/// A place in the sheet; more of them where the land has its patches.
fn spot(r: &mut Rng, wide: f32) -> Vec2 {
    vec2(r.f32(), r.f32()) * wide
}

/// Same kind, same seed, same ground. `color` replaces its main colour ("#rrggbb").
pub fn ground(kind: &str, seed: u64, size: usize, color: Option<&str>) -> Result<Ground> {
    let Some((_, wide)) = GROUNDS.iter().find(|g| g.0 == kind) else { return Err(Error::not_found("ground", kind, grounds())) };
    let (n, wide, q) = (size.clamp(64, 4096), *wide, seed as u32 * 97 + 11);
    let mut r = Rng::new(seed ^ 0x6E0);
    let area = wide * wide;
    let main = |usual: &str| hex(color.unwrap_or(usual));
    // earth with crumbs, for all that lies or grows on it
    let earth = |dark: Vec3, bright: Vec3, rough: f32| move |p: Vec2| {
        let (a, b, c) = (clouds(p, [5, 5], 5, q), clouds(p, [70, 70], 3, q + 1), clouds(p, [3, 4], 3, q + 2));
        (0.02 * a + 0.006 * b, dark.lerp(bright, (a * 0.6 + b * 0.5 - 0.05).clamp(0.0, 1.0)) * (0.88 + 0.24 * c), rough)
    };
    Ok(match kind {
        "grass" => {
            let green = main("#5f7d35");
            let mut s = Sheet::new(n, wide, earth(hex("#2f2a1a"), hex("#4a4228"), 0.95));
            // blades grow in tufts, the tufts stand close
            for _ in 0..(area * 420.0) as usize {
                let at = spot(&mut r, wide);
                let dry = r.f32() < 0.05;
                let tone = green * r.range(0.78, 1.16) * vec3(r.range(0.92, 1.12), 1.0, r.range(0.85, 1.1));
                let tuft = r.range(0.7, 1.25);
                for _ in 0..13 {
                    let c = if dry || r.f32() < 0.03 { hex("#a2965a") * r.range(0.8, 1.05) } else { tone * r.range(0.88, 1.12) };
                    let (from, angle) = (at + vec2(r.range(-0.018, 0.018), r.range(-0.018, 0.018)), r.range(0.0, TAU));
                    let (len, half, rise) = (0.062 * tuft * r.range(0.65, 1.3), r.range(0.0011, 0.0021), r.range(0.012, 0.03));
                    blade(&mut s, &mut r, from, angle, len, half, rise, c);
                }
            }
            s.finish(0.75, 0.016)
        }
        "forest_floor" => {
            let mut s = Sheet::new(n, wide, earth(hex("#2b2118"), main("#57452f"), 0.95));
            for _ in 0..(area * 26.0) as usize { let (at, len) = (spot(&mut r, wide), r.range(0.06, 0.24)); let half = r.range(0.0015, 0.0045); let c = pick(&mut r, &["#5d4a38", "#6b5743", "#473828"]); twig(&mut s, &mut r, at, len, half, c) }
            for i in 0..(area * 520.0) as usize {
                let c = pick(&mut r, &["#7d5a35", "#8f6a3c", "#6a4a2e", "#9a7a4a", "#74502f", "#5b4430", "#8a5a34"]) * r.range(0.78, 1.1);
                let (at, len) = (spot(&mut r, wide), r.range(0.05, 0.095));
                leaf(&mut s, &mut r, at, len, if i % 3 == 0 { 0.0 } else { 4.0 }, c)
            }
            for _ in 0..(area * 9.0) as usize { let (at, len) = (spot(&mut r, wide), r.range(0.06, 0.2)); let half = r.range(0.002, 0.005); let c = pick(&mut r, &["#6f5a45", "#7d684f"]); twig(&mut s, &mut r, at, len, half, c) }
            // a little green between the leaves
            for _ in 0..(area * 14.0) as usize {
                let at = spot(&mut r, wide);
                for _ in 0..7 { let (angle, len) = (r.range(0.0, TAU), r.range(0.03, 0.07)); let c = hex("#66813a") * r.range(0.8, 1.15); blade(&mut s, &mut r, at, angle, len, 0.0016, 0.03, c) }
            }
            s.finish(1.0, 0.014)
        }
        "dirt" | "mud" => {
            let wet = kind == "mud";
            let (dark, bright) = if wet { (hex("#2e241a"), main("#4e3f2d")) } else { (hex("#54432e"), main("#7e6649")) };
            let mut s = Sheet::new(n, wide, move |p| {
                let (a, b, c, d) = (clouds(p, [9, 11], 6, q), clouds(p, [130, 130], 3, q + 1), clouds(p, [7, 6], 3, q + 2), clouds(p, [26, 26], 4, q + 3));
                // no large patches: one sees them come back
                let v = a * 0.3 + b * 0.36 + d * 0.36;
                // wet earth is smooth and shines where it lies low
                let pool = if wet { smoothstep(0.43, 0.36, a) } else { 0.0 };
                (0.034 * a + 0.005 * b * (1.0 - pool) + 0.012 * d * (1.0 - pool * 0.8), dark.lerp(bright, smoothstep(0.25, 0.8, v)) * (0.94 + 0.12 * c) * (1.0 - 0.2 * pool), 0.94 - if wet { 0.2 + 0.52 * pool } else { 0.0 })
            });
            for _ in 0..(area * if wet { 30.0 } else { 150.0 }) as usize {
                let (at, size) = (spot(&mut r, wide), 0.004 + 0.016 * r.f32().powi(3));
                let c = pick(&mut r, &["#8d8068", "#a0917a", "#7a6a52", "#94836a"]) * r.range(0.8, 1.1) * if wet { 0.6 } else { 1.0 };
                stone(&mut s, &mut r, at, size, 0.55, c)
            }
            s.finish(1.0, 0.012)
        }
        "gravel" => {
            let tint = main("#8f897e");
            let mut s = Sheet::new(n, wide, earth(hex("#3b342a"), hex("#5d5344"), 0.95));
            for (many, small, large) in [(1700.0, 0.007, 0.013), (900.0, 0.013, 0.022), (230.0, 0.02, 0.032)] {
                for _ in 0..(area * many) as usize {
                    let (at, size) = (spot(&mut r, wide), r.range(small, large));
                    let c = tint * r.range(0.68, 1.22) * [vec3(1.0, 1.0, 1.0), vec3(1.08, 0.98, 0.86), vec3(0.92, 0.98, 1.06), vec3(1.1, 0.95, 0.88)][r.index(4)];
                    let up = r.range(0.45, 0.75);
                    stone(&mut s, &mut r, at, size, up, c)
                }
            }
            s.finish(0.9, 0.012)
        }
        "sand" => {
            let c = main("#c8ab7b");
            let s = Sheet::new(n, wide, move |p| {
                // ripples of the wind, that part and meet
                let bend = clouds(p, [3, 3], 3, q) * 1.15 + clouds(p, [2, 5], 2, q + 1) * 0.5;
                let wave = (p.y * 17.0 + bend * 3.2) % 1.0;
                let t = if wave < 0.68 { smoothstep(0.0, 0.68, wave) } else { smoothstep(1.0, 0.68, wave) };
                let (weak, grain) = (0.35 + 0.65 * clouds(p, [3, 2], 2, q + 3), clouds(p, [170, 170], 3, q + 4));
                (0.011 * t * weak + 0.02 * clouds(p, [2, 2], 3, q + 5) + 0.0014 * grain, c * (0.84 + 0.1 * t * weak + 0.26 * (grain - 0.35)) * (0.94 + 0.12 * clouds(p, [4, 4], 3, q + 6)), 0.93)
            });
            s.finish(1.0, 0.016)
        }
        "snow" => {
            let c = main("#cfd7e1");
            let s = Sheet::new(n, wide, move |p| {
                let (a, b, g) = (clouds(p, [4, 6], 4, q), clouds(p, [15, 24], 4, q + 1), clouds(p, [190, 190], 2, q + 2));
                (0.09 * a + 0.034 * b + 0.0016 * g, c * (0.93 + 0.05 * a + 0.05 * (g - 0.4)), 0.62 + 0.2 * g)
            });
            s.finish(1.2, 0.04)
        }
        _ => {
            let (dark, bright) = (main("#78746c") * 0.48, main("#78746c") * 1.16);
            // layers of stone, broken across, with steps where one ends
            let cells = |p: Vec2, k: [i32; 2], flat: f32, seed: u32| -> (f32, f32) {
                let v = p * vec2(k[0] as f32, k[1] as f32);
                let i = v.floor();
                let (mut a, mut b, mut who) = (9.0f32, 9.0f32, 0.0);
                for y in -2..=2 { for x in -3..=3 {
                    let (cx, cy) = (i.x as i32 + x, i.y as i32 + y);
                    let c = vec2(cx as f32 + grid(cx, cy, k, seed), cy as f32 + 0.15 + 0.7 * grid(cx, cy, k, seed + 1));
                    let d = ((v - c) * vec2(flat, 1.0)).length();
                    if d < a { b = a; a = d; who = grid(cx, cy, k, seed + 2) } else if d < b { b = d }
                } }
                (b - a, who)
            };
            let s = Sheet::new(n, wide, move |p| {
                let bend = vec2(clouds(p, [3, 3], 4, q) - 0.5, clouds(p, [2, 3], 5, q + 1) - 0.5);
                let w = p + bend * vec2(0.1, 0.13);
                let (e, who) = cells(w, [4, 9], 0.55, q + 2);
                let (f, part) = cells(w + 0.37, [9, 21], 0.5, q + 6);
                let (rough, fine) = (clouds(p, [9, 14], 6, q + 9), clouds(p, [80, 80], 3, q + 10));
                let gap = smoothstep(0.0, 0.14, e);
                let small = smoothstep(0.0, 0.12, f);
                let z = 0.11 * who * gap + 0.035 * part * small + 0.03 * gap + 0.045 * rough + 0.004 * fine;
                let v = 0.2 + 0.3 * who + 0.18 * part + 0.5 * (rough - 0.4) + 0.2 * (fine - 0.4);
                (z, dark.lerp(bright, v.clamp(0.0, 1.0)) * (0.62 + 0.38 * gap) * (0.84 + 0.16 * small) * Vec3::ONE.lerp(vec3(1.07, 0.98, 0.9), clouds(p, [3, 4], 4, q + 12)), 0.9)
            });
            s.finish(0.85, 0.05)
        }
    })
}
