//! A page at working size: how far every pixel is from the colour of the paper.

use super::grid::*;
use image::{RgbImage, imageops};

/// One page (or strip) made ready for searching.
pub struct Sheet {
    /// 0 = paper, 1 = as far from it as a colour can be
    pub ink: Grid<f32>,
    /// brightness, evened out: white bubbles are 1 on any paper
    pub light: Grid<f32>,
    /// width of a single page in pixels
    pub unit: f32,
    /// black between the panels
    pub dark: bool,
}
impl Sheet {
    /// Area of a single page; of a strip, as much as a page would have.
    pub fn page(&self) -> f32 {
        self.unit * (self.ink.h as f32).clamp(0.7 * self.unit, 1.45 * self.unit)
    }
}
/// How wide a single page is while it is searched.
pub const WIDTH: f32 = 1060.0;

/// The picture at working size; `pages` side by side on it.
pub fn small(img: &RgbImage, pages: f32) -> RgbImage {
    let k = (img.width() as f32 / (WIDTH * pages)).max(1.0);
    if k < 1.02 { return img.clone() }
    let (w, h) = ((img.width() as f32 / k).round().max(1.0) as u32, (img.height() as f32 / k).round().max(1.0) as u32);
    imageops::resize(img, w, h, imageops::FilterType::Triangle)
}
pub fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}
fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max)
}
fn px(p: &image::Rgb<u8>) -> [f32; 3] {
    p.0.map(|x| x as f32 / 255.0)
}

/// Colours that the paper may have, with the share of the edge of the page that shows them.
pub fn papers(img: &RgbImage) -> Vec<([f32; 3], f32)> {
    let k = (img.width().max(img.height()) as f32 / 300.0).max(1.0);
    let s = imageops::resize(img, (img.width() as f32 / k).max(8.0) as u32, (img.height() as f32 / k).max(8.0) as u32, imageops::FilterType::Triangle);
    let (w, h) = (s.width(), s.height());
    let band = (w.min(h) as f32 * 0.025).ceil() as u32;
    let mut edge: Vec<[f32; 3]> = s.enumerate_pixels().filter(|(x, y, _)| *x < band || *y < band || *x + band >= w || *y + band >= h).map(|p| px(p.2)).collect();
    let all = edge.len().max(1) as f32;
    let mut out: Vec<([f32; 3], f32)> = vec![];
    for _ in 0..3 {
        // the most frequent colour
        let mut bins = std::collections::BTreeMap::<[u8; 3], usize>::new();
        for c in &edge { *bins.entry(c.map(|x| (x * 15.99) as u8)).or_default() += 1 }
        let Some((bin, _)) = bins.into_iter().max_by_key(|b| b.1) else { break };
        let seed = bin.map(|b| (b as f32 + 0.5) / 16.0);
        let near: Vec<[f32; 3]> = edge.iter().copied().filter(|c| far(*c, seed) < 0.09).collect();
        if (near.len() as f32) < 0.08 * all { break }
        let mean = std::array::from_fn(|i| near.iter().map(|c| c[i]).sum::<f32>() / near.len() as f32);
        edge.retain(|c| far(*c, mean) >= 0.12);
        out.push((mean, near.len() as f32 / all));
    }
    // a page that is painted up to its edge still has light or dark gutters
    for c in [[1.0; 3], [0.0; 3]] {
        let n = s.pixels().filter(|p| far(px(p), c) < 0.1).count();
        if n as f32 > 0.05 * (w * h) as f32 && out.iter().all(|o| far(o.0, c) > 0.15) { out.push((c, 0.0)) }
    }
    out
}
/// Even out the light of a scan: grey paper, a dark fold. Only for light paper.
fn even(img: &RgbImage, paper: [f32; 3], unit: f32) -> Option<Grid<f32>> {
    let want = luma(paper);
    if want < 0.55 { return None }
    let b = (unit * 0.05).max(8.0) as usize;
    let (w, h) = ((img.width() as usize).div_ceil(b), (img.height() as usize).div_ceil(b));
    let mut level = Grid::new(w, h, f32::NAN);
    for y in 0..h {
        for x in 0..w {
            let mut v: Vec<f32> = vec![];
            for j in (y * b..((y + 1) * b).min(img.height() as usize)).step_by(2) {
                for i in (x * b..((x + 1) * b).min(img.width() as usize)).step_by(2) { v.push(luma(px(img.get_pixel(i as u32, j as u32)))) }
            }
            v.sort_by(f32::total_cmp);
            let l = v[v.len() * 9 / 10] / want;
            // darker than that is drawn, not shaded; and paper is even
            if l > 0.72 && v[v.len() * 9 / 10] - v[v.len() / 2] < 0.05 { level.set(x, y, l.min(1.0 / want)) }
        }
    }
    if level.v.iter().filter(|x| x.is_finite()).count() < 3 { return None }
    // blocks without paper take the light of their neighbours
    while level.v.iter().any(|x| x.is_nan()) {
        let old = level.clone();
        for y in 0..h {
            for x in 0..w {
                if !old.at(x, y).is_nan() { continue }
                let n: Vec<f32> = (-1..=1).flat_map(|j| (-1..=1).map(move |i| (i, j))).filter_map(|(i, j)| old.get(x as isize + i, y as isize + j)).filter(|v| v.is_finite()).collect();
                if !n.is_empty() { level.set(x, y, n.iter().sum::<f32>() / n.len() as f32) }
            }
        }
    }
    let spread = level.v.iter().fold((9f32, 0f32), |a, v| (a.0.min(*v), a.1.max(*v)));
    if spread.1 - spread.0 < 0.03 { return None }
    let mut out = Grid::new(img.width() as usize, img.height() as usize, 1.0);
    for y in 0..out.h {
        for x in 0..out.w {
            let (u, v) = (((x as f32 + 0.5) / b as f32 - 0.5).clamp(0.0, w as f32 - 1.0), ((y as f32 + 0.5) / b as f32 - 0.5).clamp(0.0, h as f32 - 1.0));
            let (i, j) = ((u as usize).min(w.saturating_sub(2)), (v as usize).min(h.saturating_sub(2)));
            let (a, c) = (u - i as f32, v - j as f32);
            let g = |i: usize, j: usize| level.at(i.min(w - 1), j.min(h - 1));
            out.set(x, y, (g(i, j) * (1.0 - a) + g(i + 1, j) * a) * (1.0 - c) + (g(i, j + 1) * (1.0 - a) + g(i + 1, j + 1) * a) * c);
        }
    }
    Some(out)
}
/// A black wedge along a whole side of the page is the lid of the scanner, not a drawing.
fn rim(ink: &mut Grid<f32>, light: &mut Grid<f32>, unit: f32) {
    let (w, h) = (ink.w, ink.h);
    let deep = (0.035 * unit) as usize;
    for side in 0..4 {
        let (long, wide) = if side < 2 { (h, w) } else { (w, h) };
        if wide < 4 * deep { continue }
        let at = |k: usize, d: usize| match side { 0 => k * w + d, 1 => k * w + w - 1 - d, 2 => d * w + k, _ => (h - 1 - d) * w + k };
        let run: Vec<usize> = (0..long).map(|k| (0..deep).take_while(|d| ink.v[at(k, *d)] > 0.75).count()).collect();
        // it ends in paper before it gets deep, and it is there from one end to somewhere far along
        let there = run.iter().filter(|r| **r > 0).count();
        let ends = run.iter().enumerate().filter(|(k, r)| **r > 0 && **r < deep && (0..4).any(|e| ink.v[at(*k, (**r + e).min(wide - 1))] < 0.3)).count();
        if there * 10 < long * 3 || ends * 20 < there * 17 { continue }
        for (k, r) in run.iter().enumerate() {
            if *r == 0 || *r == deep { continue }
            for d in 0..(r + 3).min(deep) { let i = at(k, d); if d < *r || ink.v[i] > 0.1 { (ink.v[i], light.v[i]) = (0.0, 1.0) } }
        }
    }
}
pub fn sheet(img: &RgbImage, paper: [f32; 3], pages: f32) -> Sheet {
    let unit = img.width() as f32 / pages;
    let light = even(img, paper, unit);
    let most = paper.iter().fold(0f32, |a, p| a.max(p.max(1.0 - p)));
    let mut ink = Grid::new(img.width() as usize, img.height() as usize, 0.0);
    let mut bright = ink.clone();
    // yellowed paper is white too
    let white = luma(paper).clamp(0.72, 1.0);
    for (i, p) in img.pixels().enumerate() {
        let k = light.as_ref().map_or(1.0, |l| l.v[i]);
        let c = px(p).map(|x| (x / k).min(1.0));
        ink.v[i] = (far(c, paper) / most).min(1.0);
        bright.v[i] = if light.is_some() || luma(paper) > 0.55 { (luma(c) / white).min(1.0) } else { luma(c) };
    }
    if luma(paper) > 0.55 { rim(&mut ink, &mut bright, unit) }
    Sheet { ink, light: bright, unit, dark: luma(paper) < 0.3 }
}
