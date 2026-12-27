//! Draws manga pages: borders of every kind, bubbles, screen tone. To compose pages from pictures, and to
//! test the reader on pages of which the right answer is known.

use super::grid::{area, inside, span};
use image::{Rgb, RgbImage, imageops};
use genga_core::Rng;

pub type P = [f32; 2];
pub const INK: [u8; 3] = [18, 18, 20];

/// A page to draw on; all places in pixels.
pub struct Canvas {
    pub img: RgbImage,
}
impl Canvas {
    pub fn new(w: u32, h: u32, c: [u8; 3]) -> Canvas {
        Canvas { img: RgbImage::from_pixel(w, h, Rgb(c)) }
    }
    fn mix(&mut self, x: i64, y: i64, c: [u8; 3], a: f32) {
        if a <= 0.0 || x < 0 || y < 0 || x >= self.img.width() as i64 || y >= self.img.height() as i64 { return }
        let p = self.img.get_pixel_mut(x as u32, y as u32);
        for i in 0..3 { p.0[i] = (p.0[i] as f32 + (c[i] as f32 - p.0[i] as f32) * a.min(1.0)).round() as u8 }
    }
    /// A round-ended line.
    pub fn line(&mut self, a: P, b: P, width: f32, c: [u8; 3]) {
        let r = width / 2.0 + 1.0;
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let n = (dx * dx + dy * dy).max(1e-6);
        for y in (a[1].min(b[1]) - r).floor() as i64..=(a[1].max(b[1]) + r).ceil() as i64 {
            for x in (a[0].min(b[0]) - r).floor() as i64..=(a[0].max(b[0]) + r).ceil() as i64 {
                let (px, py) = (x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]);
                let t = ((px * dx + py * dy) / n).clamp(0.0, 1.0);
                let d = ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt();
                self.mix(x, y, c, width / 2.0 + 0.5 - d);
            }
        }
    }
    pub fn outline(&mut self, p: &[P], width: f32, c: [u8; 3]) {
        for i in 0..p.len() { self.line(p[i], p[(i + 1) % p.len()], width, c) }
    }
    /// Every pixel inside gets the colour that `f` gives for it.
    pub fn fill_with(&mut self, p: &[P], mut f: impl FnMut(f32, f32) -> Option<[u8; 3]>) {
        let (lo, hi) = p.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q[1]), a.1.max(q[1])));
        let convex = area(p) > 0.97 * area(&super::grid::hull(p.to_vec()));
        for y in lo.max(0.0) as i64..(hi.ceil() as i64).min(self.img.height() as i64) {
            let Some((a, b)) = span(p, y as f32 + 0.5) else { continue };
            for x in a.max(0.0) as i64..=(b as i64).min(self.img.width() as i64 - 1) {
                let q = [x as f32 + 0.5, y as f32 + 0.5];
                if q[0] < a || q[0] > b || !convex && !inside(p, q) { continue }
                if let Some(c) = f(q[0], q[1]) { self.mix(x, y, c, 1.0) }
            }
        }
    }
    pub fn fill(&mut self, p: &[P], c: [u8; 3]) {
        self.fill_with(p, |_, _| Some(c))
    }
    /// A picture inside an outline, large enough to fill its box.
    pub fn picture(&mut self, p: &[P], img: &RgbImage) {
        let b = super::bounds(p);
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let k = (w / img.width() as f32).max(h / img.height() as f32);
        let s = imageops::resize(img, (img.width() as f32 * k).ceil() as u32 + 1, (img.height() as f32 * k).ceil() as u32 + 1, imageops::FilterType::Triangle);
        let (ox, oy) = ((s.width() as f32 - w) / 2.0, (s.height() as f32 - h) / 2.0);
        self.fill_with(p, |x, y| Some(s.get_pixel(((x - b[0] + ox) as u32).min(s.width() - 1), ((y - b[1] + oy) as u32).min(s.height() - 1)).0));
    }
    /// Screen tone: dots in rows at 45 degrees.
    pub fn tone(&mut self, p: &[P], gap: f32, share: f32, clip: &[P]) {
        let r = gap * (share / std::f32::consts::PI).sqrt();
        self.fill_with(p, |x, y| {
            let (u, v) = ((x + y) * 0.7071 / gap, (x - y) * 0.7071 / gap);
            let d = (((u - u.floor() - 0.5) * gap).powi(2) + ((v - v.floor() - 0.5) * gap).powi(2)).sqrt();
            (d < r && inside(clip, [x, y])).then_some(INK)
        });
    }
    /// Lines that run to a point: speed, shock.
    pub fn burst(&mut self, p: &[P], to: P, free: f32, rng: &mut Rng) {
        let b = super::bounds(p);
        let far = (b[2] - b[0]) + (b[3] - b[1]);
        for _ in 0..90 {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let (s, c) = a.sin_cos();
            let start = free * rng.range(1.0, 1.5);
            let w = rng.range(1.0, 5.0);
            // drawn in short pieces, only inside
            let n = 40;
            for k in 0..n {
                let q = |k: i32| { let d = start + (far - start) * k as f32 / n as f32; [to[0] + c * d, to[1] + s * d] };
                if inside(p, q(k)) && inside(p, q(k + 1)) { self.line(q(k), q(k + 1), w * (0.3 + k as f32 / n as f32), INK) }
            }
        }
    }
    /// Marks that look like writing, in rows or columns, in the box given.
    pub fn letters(&mut self, b: [f32; 4], size: f32, down: bool, c: [u8; 3], rng: &mut Rng) {
        let (cols, rows) = (((b[2] - b[0]) / size / if down { 1.35 } else { 1.0 }) as usize, ((b[3] - b[1]) / size / if down { 1.0 } else { 1.35 }) as usize);
        for i in 0..cols.max(1) {
            for j in 0..rows.max(1) {
                if rng.f32() < 0.06 { continue }
                let x = b[0] + (i as f32 + 0.5) * (b[2] - b[0]) / cols.max(1) as f32 - size * 0.4;
                let y = b[1] + (j as f32 + 0.5) * (b[3] - b[1]) / rows.max(1) as f32 - size * 0.4;
                let s = size * 0.8;
                for _ in 0..4 {
                    let (a, z) = (rng.range(0.0, s), rng.range(0.0, s));
                    if rng.f32() < 0.5 { self.line([x + s * 0.05, y + a], [x + s * 0.95, y + a + rng.range(-0.1, 0.1) * s], size * 0.09, c) } else { self.line([x + z, y + s * 0.05], [x + z + rng.range(-0.1, 0.1) * s, y + s * 0.95], size * 0.09, c) }
                }
            }
        }
    }
    /// A bubble around the middle of `b`: its outline.
    pub fn bubble(&mut self, b: [f32; 4], shape: super::Shape, tail: Option<P>, width: f32) {
        let (cx, cy, rx, ry) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0, (b[2] - b[0]) / 2.0, (b[3] - b[1]) / 2.0);
        let mut p: Vec<P> = match shape {
            super::Shape::Box => vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]],
            super::Shape::Round => (0..72).map(|i| { let (s, c) = (i as f32 / 72.0 * std::f32::consts::TAU).sin_cos(); [cx + rx * c.signum() * c.abs().powf(0.85), cy + ry * s.signum() * s.abs().powf(0.85)] }).collect(),
            super::Shape::Spiky => (0..44).map(|i| { let (s, c) = (i as f32 / 44.0 * std::f32::consts::TAU).sin_cos(); let k = if i % 2 == 0 { 1.0 } else { 0.8 }; [cx + rx * k * c, cy + ry * k * s] }).collect(),
        };
        if let (Some(t), super::Shape::Round) = (tail, shape) {
            // the two points of the outline nearest to the tip make way for it
            let i = (0..p.len()).min_by(|a, b| { let d = |q: P| (q[0] - t[0]).powi(2) + (q[1] - t[1]).powi(2); d(p[*a]).total_cmp(&d(p[*b])) }).unwrap();
            p[i] = t;
        }
        self.fill(&p, [255; 3]);
        self.outline(&p, width, INK);
    }
}

// ---------------------------------------------------------------- pages with a known answer

/// A page and what a reader has to find on it, in reading order.
pub struct Drawn {
    pub name: &'static str,
    pub img: RgbImage,
    pub dir: super::Direction,
    pub panels: Vec<Vec<P>>,
    /// the middle of every bubble, per panel
    pub bubbles: Vec<Vec<P>>,
}
/// The kinds of page that [`page`] draws.
pub const KINDS: [&str; 22] = [
    "grid", "rows", "western", "slanted", "borderless", "inset", "inset in a corner", "double", "spread", "breakout", "black gutters", "wobbly", "grey scan", "webtoon", "thin gutters", "shared lines", "to the edge", "yonkoma", "single", "windmill",
    "round", "colour",
];
struct Plan {
    w: f32,
    h: f32,
    /// outlines in page fractions, in reading order
    panels: Vec<Vec<P>>,
    open: Vec<usize>,
    dir: super::Direction,
    paper: [u8; 3],
    wobble: f32,
    /// panel that a figure leaves, and where its head is
    out: Option<(usize, P, f32)>,
    line: f32,
    colour: bool,
}
fn q(l: f32, t: f32, r: f32, b: f32) -> Vec<P> {
    vec![[l, t], [r, t], [r, b], [l, b]]
}
/// A page of one kind; another seed has other drawings and slightly other panels.
pub fn page(kind: &str, seed: u64) -> Drawn {
    use super::Direction::*;
    let name = KINDS.iter().find(|k| **k == kind).expect("one of KINDS");
    let mut rng = Rng::new(seed * 977 + KINDS.iter().position(|k| *k == kind).unwrap() as u64);
    let g = rng.range(0.008, 0.016);
    let (l, t, r, b) = (0.06, 0.045, 0.94, 0.955);
    let j = |rng: &mut Rng, x: f32| x + rng.range(-0.04, 0.04);
    let (y1, y2) = (j(&mut rng, 0.34), j(&mut rng, 0.66));
    let (x1, x2, x3) = (j(&mut rng, 0.55), j(&mut rng, 0.42), j(&mut rng, 0.6));
    let mut p = Plan { w: 1240.0, h: 1754.0, panels: vec![], open: vec![], dir: Rtl, paper: [255; 3], wobble: 0.0, out: None, line: 5.0, colour: false };
    let rows = |rtl: bool| {
        let mut v = vec![];
        for (a, z, x) in [(t, y1 - g, x1), (y1 + g, y2 - g, x2), (y2 + g, b, x3)] {
            let (one, two) = (q(l, a, x - g, z), q(x + g, a, r, z));
            if rtl { v.extend([two, one]) } else { v.extend([one, two]) }
        }
        v
    };
    match kind {
        "grid" => p.panels = rows(true),
        "western" => { p.panels = rows(false); p.dir = Ltr }
        "rows" => p.panels = vec![q(l, t, r, y1 - g), q(x2 + g, y1 + g, r, y2 - g), q(l, y1 + g, x2 - g, y2 - g), q(l, y2 + g, r, b)],
        "slanted" => {
            let d = 0.05;
            p.panels = vec![vec![[l, t], [r, t], [r, y1 - d - g], [l, y1 + d - g]], vec![[x1 + g + 0.06, y1 + d * 0.0 + g * 1.2], [r, y1 - d + g], [r, y2 - g], [x1 + g - 0.05, y2 - g]], vec![[l, y1 + d + g], [x1 - g + 0.06, y1 + g], [x1 - g - 0.05, y2 - g], [l, y2 - g]], q(l, y2 + g, r, b)];
            // the corners at the slanted gutter lie on one line
            let at = |x: f32| y1 + d - (x - l) / (r - l) * 2.0 * d + g;
            p.panels[1][0][1] = at(p.panels[1][0][0]);
            p.panels[2][1][1] = at(p.panels[2][1][0]);
        }
        "borderless" => { p.panels = vec![q(x1 + g, t, r, y1 - g), q(l, t, x1 - g, y1 - g), q(l + 0.03, y1 + 0.03, r - 0.03, y2 - 0.03), q(x3 + g, y2 + g, r, b), q(l, y2 + g, x3 - g, b)]; p.open = vec![2] }
        "inset" => p.panels = vec![q(l, t, r, y2 - g), q(0.12, y2 - 0.26, 0.43, y2 - 0.07), q(x3 + g, y2 + g, r, b), q(l, y2 + g, x3 - g, b)],
        "inset in a corner" => p.panels = vec![q(l, t, r, y2 - g), q(l, y2 - 0.24, 0.42, y2 - g), q(x3 + g, y2 + g, r, b), q(l, y2 + g, x3 - g, b)],
        "double" => {
            (p.w, p.h) = (2300.0, 1600.0);
            let half = |v: Vec<P>, right: bool| v.iter().map(|c| [c[0] * 0.5 + if right { 0.5 } else { 0.0 }, c[1]]).collect::<Vec<P>>();
            p.panels = rows(true).into_iter().map(|v| half(v, true)).chain([q(l, t, r, y2 - g), q(x3 + g, y2 + g, r, b), q(l, y2 + g, x3 - g, b)].into_iter().map(|v| half(v, false))).collect();
        }
        "spread" => {
            (p.w, p.h) = (2300.0, 1600.0);
            p.panels = vec![q(0.03, t, 0.97, 0.56), q(0.76, 0.59, 0.97, b), q(0.53, 0.59, 0.74, b), q(0.28, 0.59, 0.48, b), q(0.03, 0.59, 0.26, b)];
        }
        "breakout" => { p.panels = rows(true); p.out = Some((2, [(x2 + r) / 2.0, y1 - 0.02], 0.09)) }
        "black gutters" => { p.panels = rows(true); p.paper = [6, 6, 8] }
        "wobbly" => { p.panels = rows(true); p.wobble = 5.0; p.line = 4.0 }
        "grey scan" => p.panels = rows(true),
        "thin gutters" => {
            let g = 0.0035;
            p.panels = vec![q(x1 + g, t, r, y1 - g), q(l, t, x1 - g, y1 - g), q(l, y1 + g, r, y2 - g), q(x3 + g, y2 + g, r, b), q(l, y2 + g, x3 - g, b)];
        }
        "shared lines" => p.panels = vec![q(x1, t, r, y1), q(l, t, x1, y1), q(l, y1, r, y2), q(x3, y2, r, b), q(l, y2, x3, b)],
        "to the edge" => p.panels = vec![q(0.0, 0.0, 1.0, y1 - g), q(x2 + g, y1 + g, 1.0, y2 - g), q(l, y1 + g, x2 - g, y2 - g), q(l, y2 + g, 1.0, 1.0)],
        "yonkoma" => p.panels = (0..8).map(|i| { let (c, k) = (i / 4, (i % 4) as f32); let x = if c == 0 { 0.53 } else { l }; q(x, 0.09 + k * 0.222, x + 0.41, 0.09 + k * 0.222 + 0.205) }).collect(),
        "single" => p.panels = vec![q(l, t, r, b)],
        "windmill" => p.panels = vec![q(0.62 + g, t, r, 0.6 - g), q(l, t, 0.62 - g, 0.33 - g), q(0.36 + g, 0.33 + g, 0.62 - g, 0.6 - g), q(0.36 + g, 0.6 + g, r, b), q(l, 0.33 + g, 0.36 - g, b)],
        "round" => {
            let c: Vec<P> = (0..48).map(|i| { let (s, c) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos(); [0.5 + 0.3 * c, (y1 + y2) / 2.0 + ((y2 - y1) / 2.0 - g) * s] }).collect();
            p.panels = vec![q(x1 + g, t, r, y1 - g), q(l, t, x1 - g, y1 - g), c, q(l, y2 + g, r, b)];
        }
        "colour" => { p.panels = rows(true); p.paper = [250, 243, 226]; p.colour = true }
        "webtoon" => {
            p.dir = Webtoon;
            (p.w, p.h) = (800.0, 6400.0);
            p.panels = vec![q(0.0, 0.01, 1.0, 0.15), q(0.08, 0.2, 0.92, 0.32), q(0.05, 0.39, 0.47, 0.47), q(0.53, 0.39, 0.95, 0.47), q(0.0, 0.53, 1.0, 0.74), q(0.1, 0.8, 0.7, 0.97)];
        }
        _ => unreachable!(),
    }
    draw(name, p, seed, &mut rng)
}
fn draw(name: &'static str, p: Plan, seed: u64, rng: &mut Rng) -> Drawn {
    let mut c = Canvas::new(p.w as u32, p.h as u32, p.paper);
    let mut bubbles = vec![];
    let on = |v: &[P]| -> Vec<P> { v.iter().map(|q| [q[0] * p.w, q[1] * p.h]).collect() };
    let u = if p.w > p.h { p.w / 2.0 } else { p.w };
    for (i, shape) in p.panels.iter().enumerate() {
        let mut s = on(shape);
        let open = p.open.contains(&i);
        if p.wobble > 0.0 {
            // drawn by hand: every side is a chain of short lines
            let old = s.clone();
            s = (0..old.len()).flat_map(|k| { let (a, b) = (old[k], old[(k + 1) % old.len()]); (0..14).map(move |n| { let t = n as f32 / 14.0; [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t] }).collect::<Vec<P>>() }).map(|v: P| [v[0] + rng.range(-1.0, 1.0) * p.wobble * 0.6, v[1] + rng.range(-1.0, 1.0) * p.wobble * 0.6]).collect();
        }
        scene(&mut c, &s, open, i + seed as usize, p.colour, rng);
        let black = p.paper[0] < 40;
        if !open && !black {
            c.outline(&s, p.line, INK);
        }
        // a white rim around an inset
        if name.starts_with("inset") && i == 1 {
            let b = super::bounds(&s);
            let e = 0.012 * u;
            c.outline(&q(b[0] - e / 2.0, b[1] - e / 2.0, b[2] + e / 2.0, b[3] + e / 2.0), e, [255; 3]);
            c.outline(&s, p.line, INK);
        }
        // one or two bubbles
        let b = super::bounds(&s);
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let mut mine = vec![];
        if name != "round" || i != 2 {
            let down = p.dir == super::Direction::Rtl;
            let size = 0.021 * u;
            for k in 0..1 + (w > 0.5 * u) as usize {
                let (bw, bh) = if down { (rng.range(3.4, 5.2) * size * 1.35, rng.range(5.0, 7.5) * size) } else { (rng.range(6.0, 9.0) * size, rng.range(3.0, 5.0) * size * 1.35) };
                let (bw, bh) = (bw.min(w * 0.42), bh.min(h * 0.6));
                // first at the top on the side where reading begins; clear of an inset at the bottom left
                let first = (k == 0) == down;
                let (cx, cy) = (if first { b[2] - bw * 0.62 - 0.02 * u } else { b[0] + bw * 0.62 + 0.02 * u }, b[1] + bh * 0.6 + 0.012 * u + k as f32 * h * 0.12);
                let kind = match (i + k + seed as usize) % 5 { 0 => super::Shape::Box, 1 => super::Shape::Spiky, _ => super::Shape::Round };
                let area = [cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0];
                if !(0..4).all(|e| inside(&s, [area[if e % 2 == 0 { 0 } else { 2 }], area[if e < 2 { 1 } else { 3 }]])) && !open { continue }
                c.bubble(area, kind, Some([cx + if first { -0.2 } else { 0.2 } * bw, cy + bh * 0.72]), 3.0);
                let (iw, ih) = (bw * 0.66, bh * 0.66);
                c.letters([cx - iw / 2.0, cy - ih / 2.0, cx + iw / 2.0, cy + ih / 2.0], size, down, INK, rng);
                mine.push([cx / p.w, cy / p.h]);
            }
        }
        bubbles.push(mine);
    }
    if let Some((_, at, r)) = p.out { head(&mut c, [at[0] * p.w, at[1] * p.h], r * u, 1, rng) }
    let mut img = c.img;
    if name == "grey scan" {
        // yellow-grey paper, darker to the fold, noise, a degree of turn, a black rim
        let (w, h) = img.dimensions();
        let (sin, cos) = 0.9f32.to_radians().sin_cos();
        let old = img.clone();
        for (x, y, px) in img.enumerate_pixels_mut() {
            let (dx, dy) = (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0);
            let (u, v) = (dx * cos - dy * sin + w as f32 / 2.0, dx * sin + dy * cos + h as f32 / 2.0);
            let rim = u < 9.0 || v < 7.0;
            let shade = 0.86 - 0.16 * (1.0 - x as f32 / w as f32).powi(4);
            let s = old.get_pixel((u.max(0.0) as u32).min(w - 1), (v.max(0.0) as u32).min(h - 1)).0;
            let n = rng.range(-9.0, 9.0);
            px.0 = if rim { [12, 12, 12] } else { std::array::from_fn(|i| (s[i] as f32 * shade * [1.0, 0.985, 0.93][i] + 14.0 + n).clamp(0.0, 255.0) as u8) };
        }
    }
    Drawn { name, img, dir: p.dir, panels: p.panels, bubbles }
}
/// Something to look at in a panel: a room, a street, a face, action.
fn scene(c: &mut Canvas, s: &[P], open: bool, what: usize, colour: bool, rng: &mut Rng) {
    let b = super::bounds(s);
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let within = |v: P| inside(s, v);
    let sky = if colour { [[140, 190, 235], [250, 200, 120], [90, 110, 160], [205, 230, 200]][what % 4] } else { [255; 3] };
    if !open { c.fill(s, sky) }
    let clip = |c: &mut Canvas, a: P, z: P, width: f32| {
        // only the part inside
        let n = 60;
        for k in 0..n {
            let at = |k: i32| { let t = k as f32 / n as f32; [a[0] + (z[0] - a[0]) * t, a[1] + (z[1] - a[1]) * t] };
            if within(at(k)) && within(at(k + 1)) { c.line(at(k), at(k + 1), width, INK) }
        }
    };
    match what % 5 {
        // a room in perspective, with a window and a horizon from side to side
        0 if !open => {
            let v = [b[0] + w * 0.4, b[1] + h * 0.45];
            for e in [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]] { clip(c, [v[0] + (e[0] - v[0]) * 0.35, v[1] + (e[1] - v[1]) * 0.35], e, 2.0) }
            let r = q(b[0] + w * 0.26, b[1] + h * 0.29, b[0] + w * 0.61, b[1] + h * 0.64);
            c.outline(&r, 2.0, INK);
            c.outline(&q(b[0] + w * 0.34, b[1] + h * 0.35, b[0] + w * 0.5, b[1] + h * 0.5), 2.0, INK);
            c.tone(&[[b[0] + w * 0.1, b[1] + h * 0.8], [b[0] + w * 0.9, b[1] + h * 0.8], [b[2] - 6.0, b[3] - 6.0], [b[0] + 6.0, b[3] - 6.0]], 9.0, 0.25, s);
        }
        1 if !open => { let to = [b[0] + w * 0.5, b[1] + h * 0.6]; c.burst(s, to, w.min(h) * 0.3, rng) }
        // night: dark with a moon
        2 if !open => { c.fill(s, if colour { [30, 40, 80] } else { [40, 40, 44] }); let r = w.min(h) * 0.12; ellipse(c, [b[0] + w * 0.25, b[1] + h * 0.3], r, r, [250; 3], 0.0) }
        // houses
        3 if !open => {
            let ground = b[1] + h * 0.72;
            clip(c, [b[0], ground], [b[2], ground], 2.0);
            let mut x = b[0] + w * 0.05;
            while x < b[2] - w * 0.2 {
                let (bw, bh) = (rng.range(0.14, 0.22) * w, rng.range(0.25, 0.5) * h);
                let house = q(x, ground - bh, x + bw, ground);
                if house.iter().all(|p| within(*p)) {
                    c.fill(&house, if colour { [200, 150, 120] } else { [225; 3] });
                    c.outline(&house, 2.5, INK);
                    for k in 0..4 { let (ox, oy) = (x + bw * (0.18 + 0.4 * (k % 2) as f32), ground - bh * (0.85 - 0.4 * (k / 2) as f32)); c.outline(&q(ox, oy, ox + bw * 0.22, oy + bh * 0.22), 1.8, INK) }
                }
                x += bw * 1.15;
            }
        }
        _ => if !open { c.tone(&s.iter().map(|p| [b[0] + (p[0] - b[0]) * 0.98 + w * 0.01, b[1] + (p[1] - b[1]) * 0.5 + h * 0.01]).collect::<Vec<P>>(), 8.0, 0.18, s) },
    }
    // somebody
    let r = (w.min(h) * rng.range(0.16, 0.24)).min(h * 0.24);
    let at = [b[0] + w * if open { 0.45 } else { rng.range(0.35, 0.6) }, b[1] + h * 0.55];
    if (0..8).all(|k| { let (s, c) = (k as f32 * 0.785).sin_cos(); within([at[0] + r * 1.35 * c, at[1] + r * 1.35 * s]) }) {
        // shoulders, cut off by the border
        for y in (at[1] + r * 0.9) as i64..b[3] as i64 {
            let t = ((y as f32 - at[1] - r * 0.9) / (r * 1.2)).min(1.0);
            let half = r * (0.35 + 1.1 * t.sqrt());
            for x in (at[0] - half) as i64..(at[0] + half) as i64 { if within([x as f32, y as f32]) { let edge = (x as f32 - at[0]).abs() > half - 3.0; c.mix(x, y, if edge { INK } else if colour { [60, 80, 140] } else { [235; 3] }, 1.0) } }
        }
        head(c, at, r, what, rng);
        if open { for k in 0..5 { let y = b[1] + h * (0.2 + 0.15 * k as f32); c.line([b[0] + w * 0.04, y], [b[0] + w * rng.range(0.1, 0.2), y + rng.range(-9.0, 9.0)], 2.0, INK); c.line([b[2] - w * 0.04, y], [b[2] - w * rng.range(0.1, 0.2), y], 2.0, INK) } }
    }
}
fn ellipse(c: &mut Canvas, m: P, rx: f32, ry: f32, fill: [u8; 3], line: f32) {
    let p: Vec<P> = (0..40).map(|i| { let (s, k) = (i as f32 / 40.0 * std::f32::consts::TAU).sin_cos(); [m[0] + rx * k, m[1] + ry * s] }).collect();
    c.fill(&p, fill);
    if line > 0.0 { c.outline(&p, line, INK) }
}
/// A head with spiky hair, eyes and a mouth.
fn head(c: &mut Canvas, at: P, r: f32, what: usize, rng: &mut Rng) {
    let hair: Vec<P> = (0..26).map(|i| { let a = i as f32 / 26.0 * std::f32::consts::TAU; let k = if i % 2 == 0 { 1.3 } else { 1.05 } * r; [at[0] + k * a.cos(), at[1] - r * 0.12 + k * a.sin() * 0.95] }).collect();
    c.fill(&hair, if what % 2 == 0 { [30, 30, 34] } else { [200, 200, 205] });
    c.outline(&hair, 3.0, INK);
    ellipse(c, [at[0], at[1] + r * 0.2], r * 0.72, r * 0.82, [255; 3], 2.5);
    for s in [-1.0, 1.0] {
        ellipse(c, [at[0] + s * r * 0.3, at[1] + r * 0.2], r * 0.15, r * 0.2, [255; 3], 2.5);
        ellipse(c, [at[0] + s * r * 0.3, at[1] + r * 0.23], r * 0.09, r * 0.14, INK, 0.0);
        c.line([at[0] + s * r * 0.15, at[1] - r * 0.12], [at[0] + s * r * 0.48, at[1] - r * rng.range(0.08, 0.2)], 3.0, INK);
    }
    ellipse(c, [at[0], at[1] + r * 0.68], r * 0.14, r * 0.07, [255; 3], 2.5);
}
