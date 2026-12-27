//! People in pictures: where they are, and 133 points on each (COCO-WholeBody order).

use crate::{models, net::Net};
use image::RgbImage;
use genga_core::{Result, Vec2, vec2};
use rayon::prelude::*;
use rten_tensor::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const POINTS: usize = 133;
/// Numbers of the points of a person.
pub mod at {
    pub const NOSE: usize = 0;
    /// left, right (of the person)
    pub const EYE: [usize; 2] = [1, 2];
    pub const EAR: [usize; 2] = [3, 4];
    pub const SHOULDER: [usize; 2] = [5, 6];
    pub const ELBOW: [usize; 2] = [7, 8];
    pub const WRIST: [usize; 2] = [9, 10];
    pub const HIP: [usize; 2] = [11, 12];
    pub const KNEE: [usize; 2] = [13, 14];
    pub const ANKLE: [usize; 2] = [15, 16];
    pub const BIG_TOE: [usize; 2] = [17, 20];
    pub const SMALL_TOE: [usize; 2] = [18, 21];
    pub const HEEL: [usize; 2] = [19, 22];
    /// 68 points: jaw 0..17, brows 17..27, nose 27..36, eyes 36..48, mouth 48..68
    pub const FACE: usize = 23;
    /// 21 points each: wrist, then thumb, index, middle, ring, little finger with four joints each
    pub const HAND: [usize; 2] = [91, 112];
}

/// The bones between the points, for drawing.
pub fn links() -> Vec<[usize; 2]> {
    use at::*;
    let mut l = vec![[SHOULDER[0], SHOULDER[1]], [HIP[0], HIP[1]], [NOSE, EYE[0]], [NOSE, EYE[1]], [EYE[0], EAR[0]], [EYE[1], EAR[1]]];
    for s in 0..2 {
        l.extend([[SHOULDER[s], ELBOW[s]], [ELBOW[s], WRIST[s]], [SHOULDER[s], HIP[s]], [HIP[s], KNEE[s]], [KNEE[s], ANKLE[s]], [ANKLE[s], HEEL[s]], [HEEL[s], BIG_TOE[s]], [HEEL[s], SMALL_TOE[s]]]);
        for f in 0..5 {
            let k = HAND[s] + 1 + f * 4;
            l.extend([[HAND[s], k], [k, k + 1], [k + 1, k + 2], [k + 2, k + 3]]);
        }
    }
    for (a, b, closed) in [(0, 17, false), (17, 22, false), (22, 27, false), (27, 31, false), (31, 36, false), (36, 42, true), (42, 48, true), (48, 60, true), (60, 68, true)] {
        l.extend((a..b - 1).map(|i| [FACE + i, FACE + i + 1]));
        if closed {
            l.push([FACE + b - 1, FACE + a]);
        }
    }
    l
}

/// A rectangle in a picture, pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub min: Vec2,
    pub max: Vec2,
}
impl Rect {
    pub const EMPTY: Rect = Rect { min: Vec2::INFINITY, max: Vec2::NEG_INFINITY };
    pub fn around(points: impl IntoIterator<Item = Vec2>) -> Rect {
        points.into_iter().fold(Rect::EMPTY, |r, p| Rect { min: r.min.min(p), max: r.max.max(p) })
    }
    pub fn size(&self) -> Vec2 {
        (self.max - self.min).max(Vec2::ZERO)
    }
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) / 2.0
    }
    pub fn area(&self) -> f32 {
        self.size().element_product()
    }
    pub fn overlap(&self, o: &Rect) -> f32 {
        let i = Rect { min: self.min.max(o.min), max: self.max.min(o.max) }.area();
        i / (self.area() + o.area() - i).max(1e-6)
    }
}

/// Points in a picture and how sure the network is about each.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Marks {
    /// pixels, y down
    pub at: Vec<Vec2>,
    /// 0 = invisible or guessed, above 0.5 = sure
    pub score: Vec<f32>,
}
impl Marks {
    pub fn rect(&self, least: f32) -> Rect {
        Rect::around(self.at.iter().zip(&self.score).filter(|p| *p.1 > least).map(|p| *p.0))
    }
    pub fn mean_score(&self, range: std::ops::Range<usize>) -> f32 {
        let n = range.len().max(1) as f32;
        self.score[range].iter().sum::<f32>() / n
    }
    /// How sure the points of the body are, on average.
    pub fn sure(&self) -> f32 {
        self.mean_score(0..17)
    }
}

/// Which networks to load.
#[derive(Clone, Copy, Debug, Default)]
pub struct Need {
    /// [`People::find`]
    pub find: bool,
    /// [`People::lift`]
    pub lift: bool,
    /// [`People::hand`] and [`People::face`]
    pub parts: bool,
}
/// Finds people and their joints.
pub struct People {
    finder: Option<Arc<Net>>,
    body: Arc<Net>,
    lift: Option<Arc<Net>>,
    hand: Option<Arc<Net>>,
    face: Option<Arc<Net>>,
}
/// The size of the picture that the body networks look at.
const BODY: [usize; 2] = [384, 288];
const PART: [usize; 2] = [256, 256];
const FIND: usize = 640;

impl People {
    pub fn load(n: Need) -> Result<People> {
        // name all missing files at once
        models::need(&Self::models(n))?;
        let get = |yes: bool, key| if yes { Net::load(key).map(Some) } else { Ok(None) };
        Ok(People { finder: get(n.find, models::PERSON)?, body: Net::load(models::BODY)?, lift: get(n.lift, models::LIFT)?, hand: get(n.parts, models::HAND)?, face: get(n.parts, models::FACE)? })
    }
    pub fn models(n: Need) -> Vec<&'static str> {
        [(n.find, models::PERSON), (true, models::BODY), (n.lift, models::LIFT), (n.parts, models::HAND), (n.parts, models::FACE)].into_iter().filter(|m| m.0).map(|m| m.1).collect()
    }
    /// Everybody in a picture, with a score, best first.
    pub fn find(&self, img: &RgbImage) -> Result<Vec<(Rect, f32)>> {
        let Some(net) = &self.finder else { return Ok(vec![]) };
        let (w, h) = (img.width() as f32, img.height() as f32);
        let k = FIND as f32 / w.max(h);
        let small = sample(img, [FIND, FIND], |p| p / k, k, [114.0; 3]);
        // blue, green, red: 0..255
        let data = (0..3).flat_map(|c| small.iter().map(move |p| p[2 - c])).collect();
        let out = net.run(data, [FIND, FIND])?;
        let Some(d) = out.first().filter(|d| d.ndim() == 3 && d.size(2) == 5) else { return Ok(vec![]) };
        let v = d.to_vec();
        let mut found: Vec<(Rect, f32)> = v.as_chunks::<5>().0.iter().filter(|d| d[4] > 0.3).map(|d| (Rect { min: vec2(d[0], d[1]) / k, max: vec2(d[2], d[3]) / k }, d[4])).filter(|r| r.0.area() > 16.0).collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        Ok(found)
    }
    /// The 133 points of the person in `rect`.
    pub fn look(&self, img: &RgbImage, rect: &Rect) -> Result<Marks> {
        let f = Window::new(rect, 1.25, 0.0, BODY);
        let out = f.run(&self.body, img)?;
        Ok(f.marks(&out, |s| (s - 1.0) / 4.0))
    }
    /// Metres behind (+) or in front of (-) the middle of the hips for each of the 133 points, as
    /// guessed from this one picture, and how sure that is.
    pub fn lift(&self, img: &RgbImage, rect: &Rect) -> Result<(Vec<f32>, Marks)> {
        let net = self.lift.as_ref().ok_or_else(|| genga_core::Error::other("the network for depth is not loaded"))?;
        let f = Window::new(rect, 1.25, 0.0, BODY);
        let out = f.run(net, img)?;
        let m = f.marks(&out, |s| s);
        let z = rows(&out[2], m.at.len()).map(|r| (peak(r).0 / 2.0 / (BODY[1] as f32 / 2.0) - 1.0) * 2.174_487).collect();
        Ok((z, m))
    }
    /// The 21 points of the one hand in `rect`: wrist, then four for each finger from the thumb on.
    /// `turn`: which way the hand points, radians clockwise from up.
    pub fn hand(&self, img: &RgbImage, rect: &Rect, turn: f32) -> Result<Marks> {
        let f = Window::new(rect, 1.25, turn, PART);
        let out = f.run(self.hand.as_ref().expect("loaded with Need::parts"), img)?;
        Ok(f.marks(&out, |s| s))
    }
    /// 106 points of the face in `rect`.
    pub fn face(&self, img: &RgbImage, rect: &Rect, turn: f32) -> Result<Marks> {
        let f = Window::new(rect, 1.25, turn, PART);
        let out = f.run(self.face.as_ref().expect("loaded with Need::parts"), img)?;
        Ok(f.marks(&out, |s| s))
    }
}

/// The part of a picture that a network gets to see.
struct Window {
    center: Vec2,
    /// pixels of the picture per pixel of the input
    scale: f32,
    turn: Vec2,
    size: [usize; 2],
}
impl Window {
    /// `air`: how much larger than the rectangle.
    fn new(rect: &Rect, air: f32, turn: f32, size: [usize; 2]) -> Window {
        let s = rect.size().max(Vec2::ONE) * air;
        Window { center: rect.center(), scale: (s.x / size[1] as f32).max(s.y / size[0] as f32), turn: Vec2::from_angle(turn), size }
    }
    fn out(&self, p: Vec2) -> Vec2 {
        self.center + self.turn.rotate(p - vec2(self.size[1] as f32, self.size[0] as f32) / 2.0) * self.scale
    }
    fn run(&self, net: &Net, img: &RgbImage) -> Result<Vec<Vec<f32>>> {
        let (mean, dev) = ([123.675, 116.28, 103.53], [58.395, 57.12, 57.375]);
        let part = sample(img, self.size, |p| self.out(p), 1.0 / self.scale, mean);
        let data = (0..3).flat_map(|c| part.iter().map(move |p| (p[c] - mean[c]) / dev[c])).collect();
        Ok(net.run(data, self.size)?.iter().map(|t| t.to_vec()).collect())
    }
    /// The first two outputs: a row of x positions and one of y positions for each point, two per pixel.
    fn marks(&self, out: &[Vec<f32>], sure: impl Fn(f32) -> f32) -> Marks {
        let n = out[0].len() / (self.size[1] * 2);
        let mut m = Marks::default();
        for (x, y) in rows(&out[0], n).zip(rows(&out[1], n)) {
            let ((x, sx), (y, sy)) = (peak(x), peak(y));
            m.at.push(self.out(vec2(x, y) / 2.0));
            m.score.push(sure(sx.min(sy)).clamp(0.0, 1.0));
        }
        m
    }
}
fn rows(v: &[f32], n: usize) -> impl Iterator<Item = &[f32]> {
    v.chunks_exact((v.len() / n.max(1)).max(1))
}

/// The highest place of a row, between the samples, and its height.
fn peak(v: &[f32]) -> (f32, f32) {
    let (i, m) = v.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or((0, 0.0), |m| (m.0, *m.1));
    // the middle of the hill around it: steadier from frame to frame than the top alone
    let (lo, hi) = (i.saturating_sub(4), (i + 5).min(v.len()));
    let floor = m * 0.5;
    let (mut a, mut b) = (0.0, 0.0);
    for (j, x) in v[lo..hi].iter().enumerate() {
        let x = (x - floor).max(0.0);
        a += x * (lo + j) as f32;
        b += x;
    }
    (if b > 0.0 { a / b } else { i as f32 }, m)
}

/// A new picture [height, width]: `from` says which place of `img` each pixel shows, `zoom` how much
/// larger it becomes. 0..255.
pub(crate) fn sample(img: &RgbImage, [h, w]: [usize; 2], from: impl Fn(Vec2) -> Vec2 + Sync, zoom: f32, outside: [f32; 3]) -> Vec<[f32; 3]> {
    // average over the pixels that one new pixel covers
    let n = (1.0 / zoom.max(1e-3)).ceil().clamp(1.0, 8.0) as usize;
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let raw = img.as_raw();
    let texel = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= iw || y >= ih {
            return outside;
        }
        let i = (y as usize * iw as usize + x as usize) * 3;
        [raw[i] as f32, raw[i + 1] as f32, raw[i + 2] as f32]
    };
    let mut out = vec![[0f32; 3]; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            for s in 0..n * n {
                let sub = vec2((s % n) as f32 + 0.5, (s / n) as f32 + 0.5) / n as f32;
                let p = from(vec2(x as f32, y as f32) + sub) - 0.5;
                let (f, i) = (p - p.floor(), p.floor().as_ivec2());
                let (a, b, c, d) = (texel(i.x, i.y), texel(i.x + 1, i.y), texel(i.x, i.y + 1), texel(i.x + 1, i.y + 1));
                for k in 0..3 {
                    o[k] += (a[k] * (1.0 - f.x) + b[k] * f.x) * (1.0 - f.y) + (c[k] * (1.0 - f.x) + d[k] * f.x) * f.y;
                }
            }
            *o = o.map(|v| v / (n * n) as f32);
        }
    });
    out
}

/// Draw the points and lines of a person.
pub fn draw_person(img: &mut RgbImage, p: &Marks) {
    let color = |i: usize| match i {
        i if i >= at::HAND[1] => [80, 220, 255],
        i if i >= at::HAND[0] => [255, 190, 60],
        i if i >= at::FACE => [240, 240, 240],
        i if i >= 17 => [120, 255, 120],
        i if i == 0 => [255, 255, 255],
        i if i % 2 == 1 => [255, 120, 40],
        _ => [60, 140, 255],
    };
    for [a, b] in links() {
        if p.score[a].min(p.score[b]) > 0.3 {
            line(img, p.at[a], p.at[b], color(b), if a.max(b) < 23 { 1.6 } else { 0.7 });
        }
    }
    for i in (0..POINTS).filter(|i| p.score[*i] > 0.3) {
        dot(img, p.at[i], if i < 23 { 3.0 } else { 1.3 }, color(i));
    }
}
pub fn dot(img: &mut RgbImage, p: Vec2, r: f32, c: [u8; 3]) {
    line(img, p, p, c, r);
}
/// A line with round ends, `r` = half its width, smooth edges.
pub fn line(img: &mut RgbImage, a: Vec2, b: Vec2, c: [u8; 3], r: f32) {
    if !(a.is_finite() && b.is_finite()) {
        return;
    }
    let size = vec2(img.width() as f32, img.height() as f32);
    let (lo, hi) = ((a.min(b) - r - 1.0).clamp(Vec2::ZERO, size), (a.max(b) + r + 1.0).clamp(Vec2::ZERO, size));
    let d = b - a;
    for y in lo.y as u32..hi.y as u32 {
        for x in lo.x as u32..hi.x as u32 {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
            let t = if d == Vec2::ZERO { 0.0 } else { ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0) };
            let k = (r + 0.5 - p.distance(a + d * t)).clamp(0.0, 1.0);
            if k > 0.0 {
                let q = img.get_pixel_mut(x, y);
                q.0 = std::array::from_fn(|i| (q.0[i] as f32 * (1.0 - k) + c[i] as f32 * k) as u8);
            }
        }
    }
}

