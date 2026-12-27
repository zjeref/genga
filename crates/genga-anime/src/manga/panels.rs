//! Finding the panels of a page: gutters are flooded from the edge of the page, what they surround are the
//! panels. Panels that hang together, because a figure or a bubble lies over the gutter, are cut apart along
//! it; lines without a frame around them are gathered into open panels.

use super::{grid::*, page::Sheet};

/// How a panel is bordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Border {
    /// a line or the edge of the drawing all around
    Framed,
    /// no border: the drawing ends in the paper
    Open,
    /// lies inside another panel
    Inset,
}
/// Outline in pixels of the sheet.
#[derive(Clone, Debug)]
pub struct Raw {
    pub shape: Vec<[f32; 2]>,
    pub border: Border,
}

/// A piece of the page.
#[derive(Clone)]
struct Piece {
    x: usize,
    y: usize,
    m: Grid<bool>,
}
impl Piece {
    fn area(&self) -> usize {
        self.m.v.iter().filter(|x| **x).count()
    }
}
fn crop<T: Copy>(g: &Grid<T>, x: usize, y: usize, w: usize, h: usize) -> Grid<T> {
    Grid { w, h, v: (y..y + h).flat_map(|j| g.v[j * g.w + x..j * g.w + x + w].iter().copied()).collect() }
}
fn turned<T: Copy>(g: &Grid<T>) -> Grid<T> {
    Grid { w: g.h, h: g.w, v: (0..g.w).flat_map(|x| (0..g.h).map(move |y| (x, y))).map(|(x, y)| g.at(x, y)).collect() }
}
/// The parts of a mask that hang together, the largest first.
fn parts(p: &Piece) -> Vec<Piece> {
    let (label, blobs) = components(&p.m, true);
    let mut v: Vec<Piece> = blobs.iter().enumerate().map(|(i, b)| Piece { x: p.x + b.x0, y: p.y + b.y0, m: crop(&label, b.x0, b.y0, b.w(), b.h()).map(|l| l == i as u32 + 1) }).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.area()));
    v
}

// ---------------------------------------------------------------- lines

/// `y = at + slope * x`
#[derive(Clone, Copy, Debug)]
struct Line {
    at: f32,
    slope: f32,
}
impl Line {
    fn y(&self, x: f32) -> f32 {
        self.at + self.slope * x
    }
}
/// The line that most points lie on (within `tol`), and which ones.
fn fit(p: &[(f32, f32)], tol: f32, steep: f32) -> Option<(Line, Vec<usize>)> {
    if p.len() < 6 { return None }
    let n = p.len();
    let pick: Vec<(f32, f32)> = (0..48.min(n)).map(|i| p[i * (n - 1) / (48.min(n) - 1).max(1)]).collect();
    let wide = p.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.0), a.1.max(q.0)));
    let near = |l: Line| p.iter().filter(|q| (l.y(q.0) - q.1).abs() <= tol).count();
    let mut best: (usize, Line) = (0, Line { at: 0.0, slope: 0.0 });
    for i in 0..pick.len() {
        for j in i + 1..pick.len() {
            let (a, b) = (pick[i], pick[j]);
            if (b.0 - a.0).abs() < 0.12 * (wide.1 - wide.0).max(1.0) { continue }
            let slope = (b.1 - a.1) / (b.0 - a.0);
            if slope.abs() > steep { continue }
            let l = Line { at: a.1 - slope * a.0, slope };
            let c = near(l);
            if c > best.0 { best = (c, l) }
        }
    }
    if best.0 < 6 { return None }
    let mut l = best.1;
    for _ in 0..3 {
        let q: Vec<(f32, f32)> = p.iter().copied().filter(|q| (l.y(q.0) - q.1).abs() <= tol).collect();
        let k = q.len() as f32;
        let (mx, my) = (q.iter().map(|q| q.0).sum::<f32>() / k, q.iter().map(|q| q.1).sum::<f32>() / k);
        let (sxy, sxx) = q.iter().fold((0.0, 0.0), |a, q| (a.0 + (q.0 - mx) * (q.1 - my), a.1 + (q.0 - mx) * (q.0 - mx)));
        if sxx < 1.0 { break }
        l = Line { at: my - sxy / sxx * mx, slope: sxy / sxx };
    }
    let on = (0..n).filter(|i| (l.y(p[*i].0) - p[*i].1).abs() <= tol).collect();
    Some((l, on))
}

/// The four sides of a mask as straight lines, clockwise from the top left. Things that stick out of a side
/// or hide a part of it do not move it. Where the drawing just fades into the paper there is no line: then
/// the side is as far out as the drawing goes. `edge`: the mask ends at the edge of the page there (left,
/// top, right, bottom).
///
/// Also says whether all four sides are really there.
fn quad(m: &Grid<bool>, tol: f32, edge: [bool; 4]) -> Option<(Vec<[f32; 2]>, bool)> {
    let side = |g: &Grid<bool>, far: bool, edge: bool| -> Option<(Line, bool)> {
        let p: Vec<(f32, f32)> = (0..g.w).filter_map(|x| {
            let mut col = 0..g.h;
            let y = if far { col.rfind(|y| g.at(x, *y)).map(|y| y + 1) } else { col.find(|y| g.at(x, *y)) };
            y.map(|y| (x as f32 + 0.5, y as f32))
        }).collect();
        let last = if far { g.h as f32 } else { 0.0 };
        // cut off by the page
        if edge && p.iter().filter(|p| (p.1 - last).abs() < 3.0).count() * 4 > g.w { return Some((Line { at: last, slope: 0.0 }, true)) }
        let (l, on) = fit(&p, tol, 0.8)?;
        let share = on.len() as f32 / g.w as f32;
        if share > 0.6 || share > 0.33 && l.slope.abs() < 0.04 { return Some((l, share > 0.45)) }
        // no line: nearly the outermost
        let mut y: Vec<f32> = p.iter().map(|p| p.1).collect();
        y.sort_by(f32::total_cmp);
        let k = y.len() / 25;
        (y.len() * 2 > g.w).then(|| (Line { at: if far { y[y.len() - 1 - k] } else { y[k] }, slope: 0.0 }, false))
    };
    let t = turned(m);
    let (left, top, right, bottom) = (side(&t, false, edge[0])?, side(m, false, edge[1])?, side(&t, true, edge[2])?, side(m, true, edge[3])?);
    // y = a + s x, x = b + r y
    let meet = |h: Line, v: Line| { let x = (v.at + v.slope * h.at) / (1.0 - v.slope * h.slope); [x, h.y(x)] };
    let seen = left.1 && top.1 && right.1 && bottom.1;
    let (left, top, right, bottom) = (left.0, top.0, right.0, bottom.0);
    let q = vec![meet(top, left), meet(top, right), meet(bottom, right), meet(bottom, left)];
    let (w, h) = (m.w as f32, m.h as f32);
    let ok = q.iter().all(|p| p[0].is_finite() && p[0] > -0.1 * w - 9.0 && p[0] < 1.1 * w + 9.0 && p[1] > -0.1 * h - 9.0 && p[1] < 1.1 * h + 9.0);
    (ok && q[0][0] < q[1][0] && q[3][0] < q[2][0] && q[0][1] < q[3][1] && q[1][1] < q[2][1]).then_some((q, seen))
}
/// (share of the shape that the mask fills, share of the mask inside the shape)
fn overlap(m: &Grid<bool>, shape: &[[f32; 2]]) -> (f32, f32) {
    let (mut both, mut mask) = (0usize, 0usize);
    for y in 0..m.h {
        let s = span(shape, y as f32 + 0.5);
        for x in 0..m.w {
            if !m.at(x, y) { continue }
            mask += 1;
            if s.is_some_and(|(a, b)| x as f32 + 0.5 >= a && (x as f32) < b) { both += 1 }
        }
    }
    (both as f32 / area(shape).max(1.0), both as f32 / mask.max(1) as f32)
}
fn hull_of(m: &Grid<bool>) -> Vec<[f32; 2]> {
    let mut p = vec![];
    for y in 0..m.h {
        let row = &m.v[y * m.w..(y + 1) * m.w];
        if let (Some(a), Some(b)) = (row.iter().position(|x| *x), row.iter().rposition(|x| *x)) {
            for yy in [y as f32, y as f32 + 1.0] { p.extend([[a as f32, yy], [b as f32 + 1.0, yy]]) }
        }
    }
    hull(p)
}
/// Fewer corners: those that change the area least go first.
fn simple(mut p: Vec<[f32; 2]>, most: usize) -> Vec<[f32; 2]> {
    let whole = area(&p);
    while p.len() > 4 {
        let n = p.len();
        let (i, a) = (0..n).map(|i| (i, area(&[p[(i + n - 1) % n], p[i], p[(i + 1) % n]]))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        if n <= most && a > 0.004 * whole { break }
        p.remove(i);
    }
    p
}

// ---------------------------------------------------------------- cutting

/// Where a column of the page crosses something that may separate panels.
#[derive(Clone, Copy)]
struct Cross {
    x: usize,
    /// middle
    y: f32,
    /// how thick
    size: f32,
    /// of a thin gap: how dark the thinner of the two lines beside it is
    beside: f32,
}
struct Map {
    /// flooded gutter between two sides of the same piece
    gutter: Vec<Cross>,
    /// a thin light gap between two lines, or two panels
    thin: Vec<Cross>,
    /// a dark line; size 0: a step from light to dark, where a line may be hidden
    line: Vec<Cross>,
}
/// Everything that a cut from left to right may follow.
fn crossings(m: &Grid<bool>, wet: &Grid<bool>, ink: &Grid<f32>, unit: f32) -> Map {
    let mut out = Map { gutter: vec![], thin: vec![], line: vec![] };
    let (wide, narrow, thick) = (0.065 * unit, 0.011 * unit, 0.012 * unit);
    let dark = |x: usize, y: isize| (y - 2..=y + 2).any(|j| ink.get(x as isize, j).is_some_and(|v| v > 0.45));
    for x in 0..m.w {
        let mut y = 0;
        let mut was = false;
        while y < m.h {
            // runs of wet pixels between pixels of the piece
            if wet.at(x, y) {
                let a = y;
                while y < m.h && wet.at(x, y) { y += 1 }
                if was && y < m.h && m.at(x, y) && ((y - a) as f32) < wide { out.gutter.push(Cross { x, y: (a + y) as f32 / 2.0, size: (y - a) as f32, beside: 0.0 }) }
                was = false;
                continue;
            }
            was = m.at(x, y);
            if !was { y += 1; continue }
            let v = ink.at(x, y);
            if v < 0.2 {
                let a = y;
                while y < m.h && m.at(x, y) && ink.at(x, y) < 0.2 { y += 1 }
                if a > 0 && y < m.h && ((y - a) as f32) <= narrow && dark(x, a as isize - 2) && dark(x, y as isize + 1) {
                    let mass = |from: isize, d: isize| -> f32 { (0..16).map_while(|i| ink.get(x as isize, from + d * i).filter(|v| i < 2 || *v > 0.35)).sum() };
                    out.thin.push(Cross { x, y: (a + y) as f32 / 2.0, size: (y - a) as f32, beside: mass(a as isize - 1, -1).min(mass(y as isize, 1)) });
                }
                continue;
            }
            if v > 0.4 {
                let a = y;
                while y < m.h && ink.at(x, y) > 0.4 { y += 1 }
                if a > 0 && y < m.h && ((y - a) as f32) <= thick {
                    // darkness of the line in pixels, also of its soft edges
                    let mass: f32 = (a.saturating_sub(2)..(y + 2).min(m.h)).map(|j| ink.at(x, j)).sum();
                    out.line.push(Cross { x, y: (a + y) as f32 / 2.0, size: mass, beside: 0.0 });
                } else {
                    if a > 0 && ink.at(x, a - 1) < 0.4 { out.line.push(Cross { x, y: a as f32 + 1.0, size: 0.0, beside: 0.0 }) }
                    if y < m.h { out.line.push(Cross { x, y: y as f32 - 1.0, size: 0.0, beside: 0.0 }) }
                }
                continue;
            }
            y += 1;
        }
    }
    out
}
struct Cut {
    line: Line,
    /// half of what lies between the two sides
    half: f32,
    worth: f32,
    /// only a straight edge between dark and light: a horizon looks the same
    weak: bool,
}
/// The longest straight line through points of `c`: a vote over slopes and heights, then a fit.
fn vote(c: &[Cross], w: usize, h: usize, tol: f32) -> Option<(Line, Vec<Cross>)> {
    if c.len() < 12 { return None }
    // some columns are enough to find it
    let every = (w / 320).max(1);
    let few: Vec<(f32, f32)> = c.iter().filter(|p| p.x % every == 0).map(|p| (p.x as f32, p.y)).collect();
    let step = 1.6 * every as f32 / w.max(20) as f32;
    let n = (0.62 / step) as i32;
    let mut best = (0u32, 0i32, 0usize);
    let mut bins = vec![0u32; h * 2 + 2];
    for s in -n..=n {
        let slope = s as f32 * step;
        bins.fill(0);
        for p in &few {
            let b = p.1 - slope * p.0 + h as f32 / 2.0;
            if b >= 0.0 && (b as usize) < bins.len() { bins[b as usize] += 1 }
        }
        for i in 1..bins.len() - 1 {
            // straight wins a tie
            let v = (bins[i - 1] + bins[i] + bins[i + 1]) * 64 + 63 - (s.unsigned_abs() * 63 / n.max(1) as u32).min(63);
            if v > best.0 { best = (v, s, i) }
        }
    }
    let first = Line { at: best.2 as f32 + 0.5 - h as f32 / 2.0, slope: best.1 as f32 * step };
    let near: Vec<(f32, f32)> = c.iter().filter(|p| (first.y(p.x as f32) - p.y).abs() < 2.5 * tol).map(|p| (p.x as f32, p.y)).collect();
    let (l, _) = fit(&near, tol, 0.8)?;
    let mut on: Vec<Cross> = vec![];
    for p in c.iter().filter(|p| (l.y(p.x as f32) - p.y).abs() <= tol) {
        match on.last_mut() {
            Some(q) if q.x == p.x => if (l.y(p.x as f32) - p.y).abs() < (l.y(p.x as f32) - q.y).abs() { *q = *p },
            _ => on.push(*p),
        }
    }
    Some((l, on))
}
fn middle(mut v: Vec<f32>) -> f32 {
    if v.is_empty() { return 0.0 }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}
/// The best way to cut a piece from left to right.
fn cut(m: &Grid<bool>, wet: &Grid<bool>, ink: &Grid<f32>, unit: f32, frame: f32, dark: bool, lines: bool) -> Option<Cut> {
    if (m.w as f32) < 0.07 * unit || (m.h as f32) < 0.12 * unit { return None }
    let tol = (0.0032 * unit).max(1.5);
    let c = crossings(m, wet, ink, unit);
    let outline = hull_of(m);
    let flipped: Vec<[f32; 2]> = outline.iter().map(|p| [p[1], p[0]]).collect();
    // columns where the line runs through the piece
    let length = |l: Line| (0..m.w).filter(|x| span(&flipped, *x as f32 + 0.5).is_some_and(|(a, b)| { let y = l.y(*x as f32); y > a + 1.0 && y < b - 1.0 })).count() as f32;
    // both sides must be panels
    let useful = |l: Line| {
        let (mut a, mut b) = (0usize, 0usize);
        for x in (0..m.w).step_by(3) { for y in (0..m.h).step_by(3) { if m.at(x, y) { if (y as f32) < l.y(x as f32) { a += 1 } else { b += 1 } } } }
        let least = 0.011 * unit * unit / 9.0;
        a as f32 > least && b as f32 > least && (a.min(b) as f32) > 0.02 * (a + b) as f32
    };
    let mut best: Option<Cut> = None;
    let mut offer = |line: Line, half: f32, worth: f32, weak: bool| if best.as_ref().is_none_or(|b| worth > b.worth) { best = Some(Cut { line, half, worth, weak }) };
    // a gutter with something lying over it
    if let Some((l, on)) = vote(&c.gutter, m.w, m.h, 1.6 * tol) {
        // where the piece goes on both above and below
        let near = (0.05 * unit) as usize;
        let two: Vec<usize> = (0..m.w).filter(|x| {
            let y = l.y(*x as f32);
            if y < 0.0 || y as usize >= m.h { return false }
            let y = y as usize;
            m.at(*x, y) || (y.saturating_sub(near)..y).any(|j| m.at(*x, j)) && (y..(y + near).min(m.h)).any(|j| m.at(*x, j))
        }).collect();
        let long = (two.len() as f32).max(1.0);
        let size = middle(on.iter().map(|p| p.size).collect());
        let even = on.iter().filter(|p| (p.size - size).abs() <= 2.0 * tol).count() as f32 / on.len() as f32;
        let dry = two.iter().filter(|x| m.at(**x, l.y(**x as f32) as usize)).count() as f32 / long;
        let f = on.len() as f32 / long;
        // a large figure in the middle hides much of it, but it is there on both sides
        let end = |a: usize, b: usize| on.iter().filter(|p| p.x >= a && p.x < b).count() * 2 > b - a;
        let both = two.len() > 20 && { let (a, n) = (two[0], two[two.len() - 1] - two[0]); end(a + n / 50, a + n / 12) && end(a + n - n / 12, a + n - n / 50) };
        if (f >= 0.42 || f >= 0.2 && both) && f + dry > 0.8 && even > 0.7 && length(l).min(long) > 0.5 * m.w as f32 && useful(l) { offer(l, size / 2.0, 1.0 + f, false) }
    }
    // on black paper thin dark lines are drawn lines, not gutters
    if dark { return best }
    // a gutter too thin for the flood; the flood may have come in here and there
    let mut thin = c.thin;
    thin.extend(c.gutter.iter().copied().filter(|p| p.size <= 0.014 * unit));
    thin.sort_by_key(|p| p.x);
    if let Some((l, on)) = vote(&thin, m.w, m.h, tol) {
        let long = length(l).max(1.0);
        let f = on.len() as f32 / long;
        let size = middle(on.iter().map(|p| p.size).collect());
        let even = on.iter().filter(|p| (p.size - size).abs() <= tol).count() as f32 / on.len() as f32;
        // window frames and shelves have such gaps too, but between thinner lines
        let framed = lines || frame > 0.0 && middle(on.iter().map(|p| p.beside).filter(|b| *b > 0.0).collect()) > 0.75 * frame;
        if f >= 0.8 && even > 0.8 && long > 0.9 * m.w as f32 && framed && useful(l) { offer(l, size / 2.0, f, false) }
    }
    // only a line between two panels: as thick as the frame, from side to side
    let mut line = c.line;
    // not the frame of the piece itself
    line.retain(|p| span(&flipped, p.x as f32 + 0.5).is_some_and(|(a, b)| p.y > a + 0.05 * unit && p.y < b - 0.05 * unit));
    if lines && frame > 0.0 && let Some((l, on)) = vote(&line, m.w, m.h, tol) {
        let long = length(l).max(1.0);
        let f = on.len() as f32 / long;
        let seen: Vec<f32> = on.iter().map(|p| p.size).filter(|s| *s > 0.0).collect();
        let size = middle(seen.clone());
        let even = seen.iter().filter(|s| (*s - size).abs() <= 0.3 * size).count() as f32 / seen.len().max(1) as f32;
        let y = l.y(m.w as f32 / 2.0);
        let line = seen.len() as f32 > 0.3 * long && even > 0.8 && size > 0.72 * frame && size < 1.6 * frame;
        let inner = long > 0.97 * m.w as f32 && y > 0.08 * unit && y < m.h as f32 - 0.08 * unit;
        if f >= 0.95 && inner && (line || f >= 0.98 && l.slope.abs() < 0.012) && useful(l) { offer(l, 0.5, 0.9 * f, !line) }
    }
    best
}
/// How dark and thick the frame of a piece is, in pixels; 0 = it has none.
fn frame(m: &Grid<bool>, ink: &Grid<f32>) -> f32 {
    let t = (turned(m), turned(ink));
    let mut v = vec![];
    for (m, ink) in [(m, ink), (&t.0, &t.1)] {
        for x in (m.w / 10..m.w * 9 / 10).step_by((m.w / 60).max(1)) {
            let mut col = 0..m.h;
            let (Some(a), Some(b)) = (col.find(|y| m.at(x, *y)), (0..m.h).rfind(|y| m.at(x, *y))) else { continue };
            for (mut y, d) in [(a as isize, 1isize), (b as isize, -1)] {
                let (mut mass, mut n) = (0.0, 0);
                while let Some(i) = ink.get(x as isize, y).filter(|i| n < 2 || *i > 0.35) {
                    mass += i;
                    n += 1;
                    y += d;
                    if n > 16 { mass = 0.0; break }
                }
                v.push(if mass > 0.9 { mass } else { 0.0 });
            }
        }
    }
    let on = v.iter().filter(|x| **x > 0.0).count();
    if on * 5 < v.len() * 2 { 0.0 } else { middle(v.into_iter().filter(|x| *x > 0.0).collect()) }
}
/// `lines`: panels may be parted by lines alone. Only on pages without gutters: where there are gutters, a
/// line from side to side belongs to the drawing.
fn take_apart(p: Piece, s: &Sheet, wet: &Grid<bool>, depth: u32, lines: bool, out: &mut Vec<Piece>) {
    let (ink, unit) = (&s.ink, s.unit);
    let (wc, ic) = (crop(wet, p.x, p.y, p.m.w, p.m.h), crop(ink, p.x, p.y, p.m.w, p.m.h));
    let thick = frame(&p.m, &ic);
    let a = cut(&p.m, &wc, &ic, unit, thick, s.dark, lines);
    let b = cut(&turned(&p.m), &turned(&wc), &turned(&ic), unit, thick, s.dark, lines);
    let flat = a.as_ref().map_or(0.0, |c| c.worth) >= b.as_ref().map_or(0.0, |c| c.worth);
    let Some(c) = (if flat { a } else { b }).filter(|_| depth < 12) else { return out.push(p) };
    let side = |above: bool| {
        let mut q = p.clone();
        for y in 0..q.m.h {
            for x in 0..q.m.w {
                let (u, v) = if flat { (x as f32, y as f32 + 0.5) } else { (y as f32, x as f32 + 0.5) };
                let d = v - c.line.y(u);
                if if above { d > -c.half } else { d < c.half } { q.m.set(x, y, false) }
            }
        }
        q
    };
    let mut made = vec![];
    for half in [side(true), side(false)] {
        let all = parts(&half);
        let most = all.first().map_or(0, |a| a.area());
        for (i, q) in all.into_iter().enumerate() {
            if i > 0 && (q.area() as f32) < 0.2 * most as f32 { break }
            take_apart(q, s, wet, depth + 1, lines, &mut made);
        }
    }
    // a horizon lies, it does not stand
    if c.weak && made.len() < 3 && (flat || depth == 0) { out.push(p) } else { out.append(&mut made) }
}

// ---------------------------------------------------------------- a page

/// All panels of a sheet, unordered, and how convincing the result is (to choose between colours of paper).
/// `words`: outlines of bubbles and text boxes, which are not panels.
pub fn find(s: &Sheet, words: &Grid<bool>) -> (Vec<Raw>, f32) {
    let u = s.unit;
    let (w, h) = (s.ink.w, s.ink.h);
    let page = s.page();
    let paper = s.ink.map(|v| v < 0.14);
    let wet = flood(&paper, (0.002 * u).max(1.5), 0.045 * u);
    let dry = wet.map(|x| !x);
    let whole = Piece { x: 0, y: 0, m: dry };
    let mut pieces = vec![];
    let mut rest = Grid::new(w, h, false);
    let keep = |p: &Piece, rest: &mut Grid<bool>| for y in 0..p.m.h { for x in 0..p.m.w { if p.m.at(x, y) { rest.set(p.x + x, p.y + y, true) } } };
    for p in parts(&whole) {
        let a = p.area() as f32;
        if a < 0.008 * page || (p.m.w as f32) < 0.06 * u || (p.m.h as f32) < 0.04 * u { keep(&p, &mut rest) } else { { let lines = a > 0.45 * page; take_apart(p, s, &wet, 0, lines, &mut pieces) } }
    }
    // ---- straight sides?
    let tol = (0.004 * u).max(2.0);
    let fits: Vec<Option<(Vec<[f32; 2]>, bool)>> = pieces.iter().map(|p| { let e = [p.x < 3, p.y < 3, p.x + p.m.w + 3 > w, p.y + p.m.h + 3 > h]; quad(&p.m, tol, e).or_else(|| quad(&p.m, 3.0 * tol, e)) }).collect();
    let shapes: Vec<Option<Vec<[f32; 2]>>> = fits.iter().map(|f| f.as_ref().map(|f| f.0.clone())).collect();
    let mut found: Vec<Raw> = vec![];
    let mut round_ones = vec![];
    let mut sure = 0.0;
    let mut open = vec![];
    for (i, p) in pieces.iter().enumerate() {
        let on_page = |q: &[[f32; 2]]| -> Vec<[f32; 2]> { q.iter().map(|c| [c[0] + p.x as f32, c[1] + p.y as f32]).collect() };
        // what other panels cover counts as filled
        let mut m = p.m.clone();
        for (j, o) in pieces.iter().enumerate() {
            let Some(q) = shapes[j].as_ref().filter(|_| i != j && o.area() * 2 < p.area() * 3) else { continue };
            let g = 0.022 * u;
            let b = super::order::bounds(q);
            let (x0, y0, x1, y1) = (o.x as f32 + b[0] - g, o.y as f32 + b[1] - g, o.x as f32 + b[2] + g, o.y as f32 + b[3] + g);
            if x1 < p.x as f32 || y1 < p.y as f32 || x0 > (p.x + m.w) as f32 || y0 > (p.y + m.h) as f32 { continue }
            let (cx, cy) = (o.x as f32 + (b[0] + b[2]) / 2.0, o.y as f32 + (b[1] + b[3]) / 2.0);
            // only one that lies in this panel's corner or middle
            if !shapes[i].as_ref().is_some_and(|s| inside(&on_page(s), [cx, cy])) { continue }
            for y in (y0 - p.y as f32).max(0.0) as usize..((y1 - p.y as f32).max(0.0) as usize).min(m.h) {
                for x in (x0 - p.x as f32).max(0.0) as usize..((x1 - p.x as f32).max(0.0) as usize).min(m.w) { m.set(x, y, true) }
            }
        }
        let good = shapes[i].as_ref().map(|q| overlap(&m, q));
        let small = (p.area() as f32) < 0.035 * page;
        // a bubble, a box with text
        let said = p.m.v.iter().enumerate().filter(|(k, x)| **x && words.at(p.x + k % p.m.w, p.y + k / p.m.w)).count() as f32 / p.area().max(1) as f32;
        if said > 0.6 && small { continue }
        if let (Some(q), Some((fill, within))) = (&shapes[i], good) && (fill > 0.9 && within > 0.7 || fill > 0.7 && within > 0.93 && !small && fits[i].as_ref().is_some_and(|f| f.1)) {
            // white bubbles without a line may take a bite out of a painted panel
            sure += area(q) * fill.min(1.0) * within;
            found.push(Raw { shape: on_page(q), border: Border::Framed });
            continue;
        }
        let round = hull_of(&p.m);
        if p.area() as f32 / area(&round).max(1.0) > 0.92 && !small {
            sure += 0.7 * area(&round);
            round_ones.push(found.len());
            found.push(Raw { shape: on_page(&simple(round, 10)), border: Border::Framed });
            continue;
        }
        open.push(i);
    }
    // ---- drawings without a frame
    for i in open { keep(&pieces[i], &mut rest) }
    for y in 0..h {
        for f in &found {
            // the frames themselves and what sticks out of them
            if let Some((a, b)) = span(&f.shape, y as f32 + 0.5) {
                let e = 0.006 * u;
                for x in (a - e).max(0.0) as usize..((b + e).max(0.0) as usize).min(w) { rest.set(x, y, false) }
            }
        }
        for x in 0..w { if words.at(x, y) { rest.set(x, y, false) } }
    }
    found.extend(gather(&rest, &found, words, u, page).into_iter().map(|b| Raw { shape: vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]], border: Border::Open }));
    // a light spot of a drawing without a frame is no round panel
    let boxes: Vec<[f32; 4]> = found.iter().filter(|f| f.border == Border::Open).map(|f| super::order::bounds(&f.shape)).collect();
    for i in round_ones.into_iter().rev() {
        let b = super::order::bounds(&found[i].shape);
        let m = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
        if boxes.iter().any(|o| o[0] < m[0] && o[2] > m[0] && o[1] < m[1] && o[3] > m[1]) { found.remove(i); }
    }
    let line = middle(pieces.iter().map(|p| frame(&p.m, &crop(&s.ink, p.x, p.y, p.m.w, p.m.h))).filter(|f| *f > 0.0).collect());
    let mut insets: Vec<Raw> = found.iter().filter(|f| f.border == Border::Framed || area(&f.shape) > 0.2 * page).flat_map(|f| inset(s, f, line, words)).collect();
    insets.retain(|i| found.iter().all(|f| { let (a, b) = (super::order::bounds(&i.shape), super::order::bounds(&f.shape)); area(&f.shape) > 1.3 * area(&i.shape) || a[0] > b[2] || a[2] < b[0] || a[1] > b[3] || a[3] < b[1] }));
    // ---- up to the edge of the page
    for f in &mut found {
        for c in &mut f.shape {
            for (k, end) in [(0, w as f32), (1, h as f32)] {
                if c[k] < 0.012 * u { c[k] = 0.0 }
                if c[k] > end - 0.012 * u { c[k] = end }
            }
        }
    }
    let n = found.len();
    let all = found.iter().all(|f| f.border == Border::Framed && area(&f.shape) > 0.93 * (w * h) as f32);
    let score = if n == 0 { 0.0 } else if n == 1 && all { 0.12 } else { sure / (w * h) as f32 * (0.7 + 0.1 * n.min(6) as f32) + 0.02 * n.min(6) as f32 };
    found.extend(insets);
    (found, score)
}
/// Boxes around lines that belong together, where no panel lies between them.
fn gather(rest: &Grid<bool>, found: &[Raw], words: &Grid<bool>, u: f32, page: f32) -> Vec<[f32; 4]> {
    let (_, blobs) = components(rest, true);
    let taken: Vec<[f32; 4]> = found.iter().map(|f| super::order::bounds(&f.shape)).collect();
    // slanted panels do not fill their box
    let shrunk: Vec<Vec<[f32; 2]>> = found.iter().map(|f| f.shape.clone()).collect();
    let mut c: Vec<([f32; 4], f32)> = blobs.iter().filter(|b| b.area as f32 > 0.00003 * page).map(|b| ([b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32], b.area as f32)).collect();
    let join = |a: [f32; 4], b: [f32; 4]| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
    let covered = |r: [f32; 4]| -> f32 {
        taken.iter().zip(&shrunk).filter(|(t, _)| t[0] < r[2] && t[2] > r[0] && t[1] < r[3] && t[3] > r[1]).map(|(_, s)| {
            let n = 12;
            (0..n * n).filter(|k| inside(s, [r[0] + (r[2] - r[0]) * ((k % n) as f32 + 0.5) / n as f32, r[1] + (r[3] - r[1]) * ((k / n) as f32 + 0.5) / n as f32])).count() as f32 / (n * n) as f32
        }).sum()
    };
    // near things first, then farther ones: a drawing gathers itself before it could reach its neighbour
    for g in [0.012, 0.025, 0.045] {
        let g = g * u;
        loop {
            let mut done = true;
            let mut i = 0;
            while i < c.len() {
                let mut j = i + 1;
                while j < c.len() {
                    let (a, b) = (c[i].0, c[j].0);
                    let (dx, dy) = ((a[0].max(b[0]) - a[2].min(b[2])).max(0.0), (a[1].max(b[1]) - a[3].min(b[3])).max(0.0));
                    if dx <= g && dy <= g {
                        let r = join(a, b);
                        if covered(r) < 0.06 || (dx == 0.0 && dy == 0.0 && covered(r) < 0.2) {
                            c[i] = (r, c[i].1 + c[j].1);
                            c.swap_remove(j);
                            done = false;
                            continue;
                        }
                    }
                    j += 1;
                }
                i += 1;
            }
            if done { break }
        }
    }
    // words alone are no panel
    let wordy = |r: [f32; 4]| {
        let (mut n, mut k) = (0usize, 0usize);
        for y in (r[1] as usize..r[3] as usize).step_by(2) { for x in (r[0] as usize..r[2] as usize).step_by(2) { n += 1; k += words.at(x, y) as usize } }
        k as f32 / n.max(1) as f32
    };
    let large = |c: &([f32; 4], f32)| {
        let r = c.0;
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        w * h > 0.018 * page && w > 0.07 * u && h > 0.06 * u && c.1 > 0.0009 * page && wordy(r) < 0.55
    };
    let (mut big, small): (Vec<_>, Vec<_>) = c.into_iter().partition(large);
    // what stands loose in the same free space belongs to the drawing: words, a few lines
    let (_, said) = components(words, true);
    let loose: Vec<[f32; 4]> = small.iter().map(|c| c.0).chain(said.iter().map(|b| [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32])).filter(|r| covered(*r) < 0.3).collect();
    let near = |a: [f32; 4], b: [f32; 4]| (a[0].max(b[0]) - a[2].min(b[2])).max(0.0) + (a[1].max(b[1]) - a[3].min(b[3])).max(0.0);
    let mut open = loose.len() + 1;
    let mut left = loose;
    while left.len() < open {
        open = left.len();
        left.retain(|r| {
            // page numbers and titles at the rim stay out
            if r[3] < 0.035 * u || r[1] > rest.h as f32 - 0.035 * u { return false }
            let Some(i) = (0..big.len()).min_by(|i, j| near(big[*i].0, *r).total_cmp(&near(big[*j].0, *r))) else { return false };
            let all = join(big[i].0, *r);
            let clear = covered(all) < 0.05 && (0..big.len()).all(|j| j == i || near(big[j].0, all) > 0.0);
            // beside it, not above or below another row
            let beside = r[1] < big[i].0[3] && r[3] > big[i].0[1] || near(big[i].0, *r) < 0.09 * u;
            if clear && beside { big[i].0 = all }
            !(clear && beside)
        });
    }
    big.into_iter().map(|(r, _)| {
        let p = 0.008 * u;
        [(r[0] - p).max(0.0), (r[1] - p).max(0.0), (r[2] + p).min(rest.w as f32), (r[3] + p).min(rest.h as f32)]
    }).collect()
}
/// Panels inside of a panel: a rectangle whose frame is as thick as the others, with a light rim around it.
fn inset(s: &Sheet, f: &Raw, frame: f32, words: &Grid<bool>) -> Vec<Raw> {
    let u = s.unit;
    let b = super::order::bounds(&f.shape);
    let (x0, y0) = (b[0].max(0.0) as usize, b[1].max(0.0) as usize);
    let (w, h) = ((b[2] as usize).min(s.ink.w).saturating_sub(x0), (b[3] as usize).min(s.ink.h).saturating_sub(y0));
    if (w as f32) < 0.25 * u || (h as f32) < 0.2 * u { return vec![] }
    let ink = crop(&s.ink, x0, y0, w, h);
    let across = turned(&ink);
    let (top, bottom, left, right) = (sides(&ink, u, false), sides(&ink, u, true), sides(&across, u, false), sides(&across, u, true));
    let mut out: Vec<([f32; 4], f32)> = vec![];
    let slack = 0.012 * u;
    // does side `s` reach from `a` to `b`?
    let spans = |s: &Side, a: f32, b: f32| s.a < a + slack && s.b > b - slack;
    for t in &top {
        for l in left.iter().filter(|l| (l.a - t.at).abs() < slack && (t.a - l.at).abs() < slack) {
            for r in right.iter().filter(|r| r.at > l.at + 0.12 * u && (r.a - t.at).abs() < slack && (t.b - r.at).abs() < slack) {
                let Some(d) = bottom.iter().filter(|d| d.at > t.at + 0.09 * u && spans(d, l.at, r.at) && spans(l, t.at, d.at) && spans(r, t.at, d.at) && (d.a - l.at).abs() < slack && (d.b - r.at).abs() < slack).max_by(|p, q| p.at.total_cmp(&q.at)) else { continue };
                let r4 = [l.at, t.at, r.at, d.at];
                let mass = middle([t, l, r, d].iter().map(|s| s.mass).collect());
                // windows and pictures on a wall are drawn with thinner lines
                let line = if frame > 0.0 { mass > 0.72 * frame } else { mass > 2.0 };
                let whole = (r4[2] - r4[0]) * (r4[3] - r4[1]);
                if line && whole > 0.02 * s.page() && whole < 0.8 * area(&f.shape) { out.push((r4, whole)) }
            }
        }
    }
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut keep: Vec<[f32; 4]> = vec![];
    for (r, _) in out {
        if keep.iter().any(|k| k[0] < r[2] && k[2] > r[0] && k[1] < r[3] && k[3] > r[1]) { continue }
        let (mut n, mut said, mut drawn) = (0, 0, 0);
        for y in (r[1] as usize..r[3] as usize).step_by(2) { for x in (r[0] as usize..r[2] as usize).step_by(2) { n += 1; said += words.at(x0 + x, y0 + y) as u32; drawn += (ink.at(x, y) > 0.3) as u32 } }
        if said as f32 > 0.5 * n as f32 || (drawn as f32) < 0.02 * n as f32 { continue }
        keep.push(r);
    }
    keep.into_iter().map(|r| { let r = [r[0] + x0 as f32, r[1] + y0 as f32, r[2] + x0 as f32, r[3] + y0 as f32]; Raw { shape: vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]], border: Border::Inset } }).collect()
}
/// One side of a rectangle: at which height, from where to where, how much ink its line has.
struct Side {
    at: f32,
    a: f32,
    b: f32,
    mass: f32,
}
/// Level lines (nearly) with paper above them, or below them when `under`.
fn sides(ink: &Grid<f32>, u: f32, under: bool) -> Vec<Side> {
    let (w, h) = (ink.w, ink.h);
    let rim = (0.004 * u).max(3.0) as usize;
    let at = |x: usize, y: usize| if under { ink.at(x, h - 1 - y) } else { ink.at(x, y) };
    // per row the columns where light turns dark
    let mut rows: Vec<Vec<(u32, f32)>> = vec![vec![]; h];
    for x in 0..w {
        let mut light = 0;
        for y in 1..h {
            let v = at(x, y);
            if v < 0.2 { light += 1; continue }
            if light >= rim && (y..(y + 3).min(h)).any(|j| at(x, j) > 0.5) {
                let mass: f32 = (y..(y + 16).min(h)).map(|j| at(x, j)).take_while(|v| *v > 0.2).sum();
                rows[y].push((x as u32, mass));
            }
            light = 0;
        }
    }
    let mut out: Vec<Side> = vec![];
    let (long, hole) = ((0.1 * u) as u32, (0.012 * u) as u32);
    for y in 1..h - 1 {
        // a scanned line wanders over a few rows
        let mut p: Vec<(u32, f32)> = rows[y - 1..=y + 1].concat();
        p.sort_by_key(|p| p.0);
        p.dedup_by_key(|p| p.0);
        let mut i = 0;
        while i < p.len() {
            let mut j = i + 1;
            while j < p.len() && p[j].0 - p[j - 1].0 <= hole { j += 1 }
            let run = p[j - 1].0 - p[i].0;
            if run >= long && (j - i) as f32 > 0.85 * run as f32 {
                let mass = middle(p[i..j].iter().map(|p| p.1).collect());
                let s = Side { at: if under { (h - y) as f32 } else { y as f32 }, a: p[i].0 as f32, b: p[j - 1].0 as f32, mass };
                // the same line seen from the next row
                match out.last_mut() { Some(o) if (o.at - s.at).abs() < 4.0 && o.a < s.b && s.a < o.b => if s.b - s.a > o.b - o.a { *o = s }, _ => out.push(s) }
            }
            i = j;
        }
    }
    out
}
