//! Speech bubbles and text boxes: closed light shapes with letters in them (or dark ones with light letters).

use super::{grid::*, page::Sheet};

/// What the outline looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Round,
    /// a box: mostly a narrator or a thought
    Box,
    /// jagged: a shout, a machine, a telephone
    Spiky,
}
#[derive(Clone, Copy, Debug)]
pub struct Raw {
    /// left, top, right, bottom in pixels of the sheet
    pub area: [f32; 4],
    pub shape: Shape,
}

/// All bubbles, and a mask of what they cover.
pub fn find(s: &Sheet) -> (Vec<Raw>, Grid<bool>) {
    let wet = flood(&s.ink.map(|v| v < 0.14), (0.002 * s.unit).max(1.5), 0.045 * s.unit);
    let mut out = vec![];
    let mut mask = Grid::new(s.ink.w, s.ink.h, false);
    for dark in [false, true] {
        let m = Grid { w: s.ink.w, h: s.ink.h, v: s.light.v.iter().zip(&wet.v).map(|(l, w)| !w && if dark { *l < 0.16 } else { *l > 0.86 }).collect() };
        let (label, blobs) = components(&m, false);
        for (i, b) in blobs.iter().enumerate() {
            let (w, h) = (b.w() as f32, b.h() as f32);
            if (b.area as f32) < 0.0012 * s.page() || b.area as f32 > 0.22 * s.page() || w < 0.035 * s.unit || h < 0.022 * s.unit || w > 0.75 * s.unit { continue }
            let m = Grid { w: b.w(), h: b.h(), v: (b.y0..b.y1).flat_map(|y| (b.x0..b.x1).map(move |x| (x, y))).map(|(x, y)| label.at(x, y) == i as u32 + 1).collect() };
            let full = fill_holes(&m);
            let bright = Grid { w: b.w(), h: b.h(), v: (b.y0..b.y1).flat_map(|y| (b.x0..b.x1).map(move |x| (x, y))).map(|(x, y)| if dark { 1.0 - s.light.at(x, y) } else { s.light.at(x, y) }).collect() };
            let Some(shape) = judge(&m, &full, &bright, s.unit, dark) else { continue };
            for y in 0..full.h { for x in 0..full.w { if full.at(x, y) { mask.set(b.x0 + x, b.y0 + y, true) } } }
            out.push(Raw { area: [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32], shape });
        }
    }
    // one inside another: a letter with a hole, a highlight
    let inner = |a: &Raw, b: &Raw| a.area[0] >= b.area[0] && a.area[1] >= b.area[1] && a.area[2] <= b.area[2] && a.area[3] <= b.area[3];
    let all = out.clone();
    let mut k = 0;
    out.retain(|a| { k += 1; !all.iter().enumerate().any(|(j, b)| j != k - 1 && inner(a, b)) });
    (out, mask)
}
/// Is this light shape a bubble? `full`: with its letters.
fn judge(m: &Grid<bool>, full: &Grid<bool>, light: &Grid<f32>, unit: f32, dark: bool) -> Option<Shape> {
    let holes = Grid { w: m.w, h: m.h, v: full.v.iter().zip(&m.v).map(|(f, m)| *f && !m).collect() };
    let (_, all) = components(&holes, true);
    let area_full = full.v.iter().filter(|x| **x).count() as f32;
    let (small, large) = (0.003 * unit, 0.075 * unit);
    let size = |b: &Blob| b.w().max(b.h()) as f32;
    // dots of screen tone and dirt are smaller than letters
    let letters: Vec<Blob> = all.iter().copied().filter(|b| size(b) > small && b.area > 2).collect();
    if letters.len() < 2 || letters.iter().any(|b| size(b) > large.max(0.45 * m.w.min(m.h) as f32)) { return None }
    let ink = letters.iter().map(|b| b.area).sum::<usize>() as f32 / area_full;
    if !(0.012..0.5).contains(&ink) { return None }
    // strokes are dark; windows, eyes and boxes are mostly light inside
    let black = holes.v.iter().zip(&light.v).filter(|(h, l)| **h && **l < 0.6).count() as f32 / holes.v.iter().filter(|h| **h).count().max(1) as f32;
    if black < 0.4 { return None }
    // letters are about equally large
    let mut sizes: Vec<f32> = letters.iter().map(size).collect();
    sizes.sort_by(f32::total_cmp);
    let mid = sizes[sizes.len() * 3 / 5];
    if mid < 0.0075 * unit { return None }
    let like = letters.iter().filter(|b| size(b) < 2.3 * mid).map(|b| b.area).sum::<usize>() as f32 / letters.iter().map(|b| b.area).sum::<usize>() as f32;
    // and stand in rows or columns
    let near = letters.iter().filter(|a| letters.iter().any(|b| {
        if a == &b { return false }
        let gap = |a0: usize, a1: usize, b0: usize, b1: usize| a0.max(b0) as f32 - a1.min(b1) as f32;
        let (gx, gy) = (gap(a.x0, a.x1, b.x0, b.x1), gap(a.y0, a.y1, b.y0, b.y1));
        let (hx, hy) = (a.w().min(b.w()) as f32, a.h().min(b.h()) as f32);
        gy < -0.4 * hy && gx < 1.6 * mid || gx < -0.4 * hx && gy < 1.6 * mid
    })).count() as f32 / letters.len() as f32;
    let solid = area_full / area(&hull((0..full.h).flat_map(|y| {
        let row = &full.v[y * full.w..(y + 1) * full.w];
        let (a, b) = (row.iter().position(|x| *x), row.iter().rposition(|x| *x));
        a.zip(b).into_iter().flat_map(move |(a, b)| [[a as f32, y as f32], [a as f32, y as f32 + 1.0], [b as f32 + 1.0, y as f32], [b as f32 + 1.0, y as f32 + 1.0]])
    }).collect())).max(1.0);
    // the words stand in the middle and fill a part of it
    let b = letters.iter().fold([m.w, m.h, 0, 0], |a, l| [a[0].min(l.x0), a[1].min(l.y0), a[2].max(l.x1), a[3].max(l.y1)]).map(|x| x as f32);
    let (w, h) = (m.w as f32, m.h as f32);
    let (cx, cy) = (((b[0] + b[2]) / 2.0 / w - 0.5).abs(), ((b[1] + b[3]) / 2.0 / h - 0.5).abs());
    let covers = (b[2] - b[0]) * (b[3] - b[1]) / (w * h);
    let few = letters.len() < 5;
    let strict = if dark { 0.08 } else { 0.0 };
    if solid < 0.62 + strict || like < 0.6 || near < 0.7 + strict || cx > 0.22 || cy > 0.27 || covers < 0.06 + strict { return None }
    if few && (solid < 0.8 || like < 0.8 || near < 0.99) { return None }
    // two eyes, two brows and a mouth: some marks are heavy, some light, and one stands alone below
    if letters.len() < 9 {
        let mut heavy: Vec<f32> = letters.iter().map(|b| b.area as f32).collect();
        heavy.sort_by(f32::total_cmp);
        let n = heavy.len();
        let tall = letters.iter().map(|b| b.h()).max().unwrap() as f32;
        let row = letters.iter().filter(|a| (a.y0 as f32 - letters[0].y0 as f32).abs() < 0.5 * tall).count() == n;
        if !row && heavy[n / 4] < 0.3 * heavy[n - 1 - n / 5] { return None }
    }
    let filled = area_full / (w * h);
    Some(if filled > 0.94 { Shape::Box } else if solid < 0.83 && rough(full) { Shape::Spiky } else { Shape::Round })
}
/// Many teeth along the outline?
fn rough(full: &Grid<bool>) -> bool {
    // how often the left and right edge change their direction by more than a little
    let mut turns = 0;
    for side in 0..2 {
        let edge: Vec<f32> = (0..full.h).filter_map(|y| { let r = &full.v[y * full.w..(y + 1) * full.w]; if side == 0 { r.iter().position(|x| *x) } else { r.iter().rposition(|x| *x) } }).map(|x| x as f32).collect();
        let step = 0.035 * full.w as f32;
        let (mut last, mut dir) = (edge.first().copied().unwrap_or(0.0), 0);
        for e in edge {
            if (dir >= 0 && e > last) || (dir <= 0 && e < last) { last = e; if dir == 0 { dir = 1 } }
            if dir >= 0 && e < last - step { dir = -1; last = e; turns += 1 } else if dir <= 0 && e > last + step { dir = 1; last = e; turns += 1 }
        }
    }
    turns >= 7
}
