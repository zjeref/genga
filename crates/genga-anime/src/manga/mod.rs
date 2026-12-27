//! Reading manga pages: where the panels are, in which order they are read, and where somebody speaks.
//! What is drawn and written in them is for the reader to say.

mod bubbles;
pub mod draw;
pub mod files;
mod grid;
mod order;
mod page;
mod panels;

pub use bubbles::Shape;
pub use order::{Rect, bounds, order};
pub use panels::Border;

use image::{RgbImage, imageops};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How pages are read: "rtl" (Japanese), "ltr" (western), "webtoon" (one long strip downwards).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Rtl,
    Ltr,
    Webtoon,
}

/// All places are fractions of the page: 0 0 is the top left, 1 1 the bottom right.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    /// clockwise from the top left; four corners, more for round panels
    pub corners: Vec<[f32; 2]>,
    pub border: Border,
    /// in reading order
    pub bubbles: Vec<Bubble>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bubble {
    pub area: Rect,
    pub shape: Shape,
}
impl Panel {
    pub fn open(area: Rect) -> Panel {
        let [l, t, r, b] = area;
        Panel { corners: vec![[l, t], [r, t], [r, b], [l, b]], border: Border::Framed, bubbles: vec![] }
    }
    pub fn area(&self) -> Rect {
        bounds(&self.corners)
    }
    /// Share of the page.
    pub fn size(&self) -> f32 {
        grid::area(&self.corners)
    }
    pub fn holds(&self, x: f32, y: f32) -> bool {
        grid::inside(&self.corners, [x, y])
    }
}
/// What was found on a page, in reading order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub panels: Vec<Panel>,
    /// two pages side by side
    pub double: bool,
    /// colour between the panels
    pub paper: [f32; 3],
}

/// Find the panels and bubbles of a page. `double`: two pages side by side; `None` = as the shape says.
pub fn read(img: &RgbImage, dir: Direction, double: Option<bool>) -> Page {
    if img.width() < 32 || img.height() < 32 { return Page { panels: vec![], double: false, paper: [1.0; 3] } }
    if dir == Direction::Webtoon { return strip(img) }
    let double = double.unwrap_or(img.width() as f32 > 1.15 * img.height() as f32);
    let img = trimmed(img);
    let (area, img) = (img.1, img.0);
    let (mut panels, paper) = sheet_of(&img, if double { 2.0 } else { 1.0 }, None);
    // back to the untrimmed page
    for p in &mut panels {
        let to = |q: [f32; 2]| [area[0] + q[0] * (area[2] - area[0]), area[1] + q[1] * (area[3] - area[1])];
        for c in &mut p.corners { *c = to(*c) }
        for b in &mut p.bubbles { let (l, r) = (to([b.area[0], b.area[1]]), to([b.area[2], b.area[3]])); b.area = [l[0], l[1], r[0], r[1]] }
    }
    let mut page = Page { panels, double, paper };
    page.sort(dir);
    page
}
impl Page {
    /// Put panels, and the bubbles in them, in reading order.
    pub fn sort(&mut self, dir: Direction) {
        // the fold comes before everything, unless something is drawn across it
        let half = |x: f32| (x - 0.5).abs();
        let split = self.double && dir != Direction::Webtoon && self.panels.iter().all(|p| { let a = p.area(); a[2] < 0.5 || a[0] > 0.5 || half(a[2]).min(half(a[0])) < 0.03 });
        let side = |p: &Panel| { let a = p.area(); (a[0] + a[2] > 1.0) == (dir == Direction::Rtl) };
        let (first, second): (Vec<Panel>, Vec<Panel>) = std::mem::take(&mut self.panels).into_iter().partition(|p| !split || side(p));
        for group in [first, second] {
            // height counts as on paper: pages are higher than wide
            let k = if self.double { 0.7 } else { 1.4 };
            let shapes: Vec<Vec<[f32; 2]>> = group.iter().map(|p| p.corners.iter().map(|c| [c[0], c[1] * k]).collect()).collect();
            self.panels.extend(order(&shapes, dir).into_iter().map(|i| group[i].clone()));
        }
        for p in &mut self.panels {
            let shapes: Vec<Vec<[f32; 2]>> = p.bubbles.iter().map(|b| { let [l, t, r, d] = b.area; vec![[l, t], [r, t], [r, d], [l, d]] }).collect();
            p.bubbles = order(&shapes, dir).into_iter().map(|i| p.bubbles[i]).collect();
        }
    }
    /// Give every bubble to the panel it lies in, or the nearest one.
    pub fn assign(&mut self, all: Vec<Bubble>) {
        for b in all {
            let a = b.area;
            let share = |p: &Panel| (0..25).filter(|k| p.holds(a[0] + (a[2] - a[0]) * ((k % 5) as f32 + 0.5) / 5.0, a[1] + (a[3] - a[1]) * ((k / 5) as f32 + 0.5) / 5.0)).count();
            let far = |p: &Panel| { let r = p.area(); (r[0] - a[2]).max(a[0] - r[2]).max(0.0) + (r[1] - a[3]).max(a[1] - r[3]).max(0.0) };
            // the smaller one: an inset lies on top
            let Some(i) = (0..self.panels.len()).min_by(|i, j| {
                let (p, q) = (&self.panels[*i], &self.panels[*j]);
                (share(q).max(1) + if q.border == Border::Inset && share(q) > 12 { 25 } else { 0 }).cmp(&(share(p).max(1) + if p.border == Border::Inset && share(p) > 12 { 25 } else { 0 })).then(far(p).total_cmp(&far(q)))
            }) else { continue };
            self.panels[i].bubbles.push(b);
        }
    }
}
/// Cut off what a scanner adds around the page: a black rim. Also says which part is left.
fn trimmed(img: &RgbImage) -> (RgbImage, Rect) {
    let (w, h) = img.dimensions();
    let dark = |x: u32, y: u32| img.get_pixel(x, y).0.iter().all(|c| *c < 60);
    let share = |line: &mut dyn Iterator<Item = (u32, u32)>| { let (mut n, mut k) = (0, 0); for (x, y) in line { n += 1; k += dark(x, y) as u32 } k as f32 / n.max(1) as f32 };
    let (sx, sy) = ((w / 200).max(1) as usize, (h / 200).max(1) as usize);
    let rows = |y: u32| share(&mut (0..w).step_by(sx).map(move |x| (x, y)));
    let cols = |x: u32| share(&mut (0..h).step_by(sy).map(move |y| (x, y)));
    let run = |n: u32, f: &dyn Fn(u32) -> f32| (0..n / 14).take_while(|i| f(*i) > 0.9).count() as u32;
    let (l, r) = (run(w, &cols), run(w, &|x| cols(w - 1 - x)));
    let (t, b) = (run(h, &rows), run(h, &|y| rows(h - 1 - y)));
    // a page with black gutters has a dark rim too: there the rim is as dark as what comes behind it
    let light = |a: f32| a < 0.25;
    let rim = [(l, light(cols(l + 4))), (r, light(cols(w - 1 - r - 4))), (t, light(rows(t + 4))), (b, light(rows(h - 1 - b - 4)))];
    let cut = rim.map(|(n, ok)| if ok && n > 0 { n + 3 } else { 0 });
    if cut.iter().filter(|c| **c > 0).count() < 1 { return (img.clone(), [0.0, 0.0, 1.0, 1.0]) }
    let part = imageops::crop_imm(img, cut[0], cut[2], w - cut[0] - cut[1], h - cut[2] - cut[3]).to_image();
    (part, [cut[0] as f32 / w as f32, cut[2] as f32 / h as f32, 1.0 - cut[1] as f32 / w as f32, 1.0 - cut[3] as f32 / h as f32])
}
/// Unordered panels with their bubbles, and the colour of the paper.
fn sheet_of(img: &RgbImage, pages: f32, paper: Option<[f32; 3]>) -> (Vec<Panel>, [f32; 3]) {
    let small = page::small(img, pages);
    let mut best: Option<(f32, Vec<panels::Raw>, Vec<bubbles::Raw>, [f32; 3])> = None;
    for (c, share) in paper.map(|c| vec![(c, 1.0)]).unwrap_or_else(|| page::papers(&small)) {
        let s = page::sheet(&small, c, pages);
        let (said, words) = bubbles::find(&s);
        let (found, sure) = panels::find(&s, &words);
        let worth = sure + 0.25 * share;
        if best.as_ref().is_none_or(|b| worth > b.0) { best = Some((worth, found, said, c)) }
    }
    let Some((_, found, said, paper)) = best else { return (vec![], [1.0; 3]) };
    let (w, h) = (small.width() as f32, small.height() as f32);
    let panels = found.into_iter().map(|f| Panel { corners: f.shape.iter().map(|c| [(c[0] / w).clamp(0.0, 1.0), (c[1] / h).clamp(0.0, 1.0)]).collect(), border: f.border, bubbles: vec![] }).collect();
    let mut p = Page { panels, double: false, paper };
    p.assign(said.iter().map(|b| Bubble { area: [b.area[0] / w, b.area[1] / h, b.area[2] / w, b.area[3] / h], shape: b.shape }).collect());
    (p.panels, paper)
}
/// A long strip: rows of one colour lie between the panels.
fn strip(img: &RgbImage) -> Page {
    let small = page::small(img, 1.0);
    let (w, h) = (small.width() as usize, small.height() as usize);
    let u = w as f32;
    let flat: Vec<Option<[f32; 3]>> = (0..h).map(|y| {
        let row: Vec<[f32; 3]> = (0..w).step_by(2).map(|x| small.get_pixel(x as u32, y as u32).0.map(|c| c as f32 / 255.0)).collect();
        let mean: [f32; 3] = std::array::from_fn(|i| row.iter().map(|c| c[i]).sum::<f32>() / row.len() as f32);
        let off = row.iter().filter(|c| (0..3).any(|i| (c[i] - mean[i]).abs() > 0.035)).count();
        (off * 200 < row.len()).then_some(mean)
    }).collect();
    // bands of drawing between them
    let least = (0.018 * u) as usize;
    let mut bands: Vec<(usize, usize)> = vec![];
    let mut y = 0;
    let mut start = 0;
    while y <= h {
        let run = (y..h).take_while(|k| flat[*k].is_some()).count();
        if run >= least || y == h {
            if y > start { bands.push((start, y)) }
            y += run.max(1);
            start = y;
        } else { y += run.max(1) }
    }
    let mut page = Page { panels: vec![], double: false, paper: flat.iter().flatten().next().copied().unwrap_or([1.0; 3]) };
    let mut loose: Vec<Bubble> = vec![];
    for (a, b) in bands {
        let around = a.checked_sub(1).and_then(|y| flat[y]).or(flat.get(b).copied().flatten()).unwrap_or([1.0; 3]);
        // with a little of the gutter around it
        let (a0, b0) = (a.saturating_sub(least), (b + least).min(h));
        let part = imageops::crop_imm(&small, 0, a0 as u32, w as u32, (b0 - a0) as u32).to_image();
        let (found, _) = sheet_of(&part, 1.0, Some(around));
        let to = |y: f32| (a0 as f32 + y * (b0 - a0) as f32) / h as f32;
        let s = page::sheet(&part, around, 1.0);
        let (said, words) = bubbles::find(&s);
        let covered: f32 = found.iter().map(|p| p.size()).sum();
        // only words between two panels
        let ink = s.ink.v.iter().filter(|v| **v > 0.14).count().max(1) as f32;
        let wordy = words.v.iter().zip(&s.ink.v).filter(|(m, v)| **m && **v > 0.14).count() as f32 / ink;
        let bubble = |b: &bubbles::Raw| Bubble { area: [b.area[0] / u, to(b.area[1] / part.height() as f32), b.area[2] / u, to(b.area[3] / part.height() as f32)], shape: b.shape };
        if !said.is_empty() && (wordy > 0.2 || said.iter().map(|b| (b.area[2] - b.area[0]) * (b.area[3] - b.area[1])).sum::<f32>() > 0.35 * u * (b - a) as f32) && found.iter().all(|p| p.size() * (b0 - a0) as f32 * u < 0.05 * u * u) {
            loose.extend(said.iter().map(bubble));
            continue;
        }
        if ((b - a) as f32) < 0.07 * u { continue }
        if found.len() > 1 || covered > 0.5 {
            page.panels.extend(found.into_iter().map(|p| Panel {
                corners: p.corners.iter().map(|c| [c[0], to(c[1])]).collect(),
                bubbles: p.bubbles.iter().map(|b| Bubble { area: [b.area[0], to(b.area[1]), b.area[2], to(b.area[3])], shape: b.shape }).collect(),
                ..p
            }));
        } else {
            let mut p = Panel { border: Border::Open, ..Panel::open([0.0, a as f32 / h as f32, 1.0, b as f32 / h as f32]) };
            p.bubbles = said.iter().map(bubble).collect();
            page.panels.push(p);
        }
    }
    page.assign(loose);
    page.sort(Direction::Webtoon);
    page
}

#[cfg(test)]
mod tests;
