//! Small helpers on pictures as grids of numbers: components, distances, flooding.

/// A picture with one value per pixel, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
    pub w: usize,
    pub h: usize,
    pub v: Vec<T>,
}
impl<T: Copy> Grid<T> {
    pub fn new(w: usize, h: usize, x: T) -> Self {
        Grid { w, h, v: vec![x; w * h] }
    }
    #[inline(always)]
    pub fn at(&self, x: usize, y: usize) -> T {
        self.v[y * self.w + x]
    }
    #[inline(always)]
    pub fn set(&mut self, x: usize, y: usize, t: T) {
        self.v[y * self.w + x] = t;
    }
    /// `None` outside.
    #[inline(always)]
    pub fn get(&self, x: isize, y: isize) -> Option<T> {
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| self.at(x as usize, y as usize))
    }
    pub fn map<U: Copy>(&self, f: impl Fn(T) -> U) -> Grid<U> {
        Grid { w: self.w, h: self.h, v: self.v.iter().map(|x| f(*x)).collect() }
    }
}

/// Connected pixels: which box they fill, how many they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blob {
    pub x0: usize,
    pub y0: usize,
    /// exclusive
    pub x1: usize,
    pub y1: usize,
    pub area: usize,
}
impl Blob {
    pub fn w(&self) -> usize {
        self.x1 - self.x0
    }
    pub fn h(&self) -> usize {
        self.y1 - self.y0
    }
}
/// Groups of touching `true` pixels (also over corners when `eight`): a number per pixel (0 = none, blob
/// `i` has number `i + 1`), and the blobs.
pub fn components(m: &Grid<bool>, eight: bool) -> (Grid<u32>, Vec<Blob>) {
    let (w, h) = (m.w, m.h);
    let mut label = Grid::new(w, h, 0u32);
    let mut blobs = vec![];
    let mut stack = vec![];
    for start in 0..m.v.len() {
        if !m.v[start] || label.v[start] != 0 { continue }
        let n = blobs.len() as u32 + 1;
        let mut b = Blob { x0: w, y0: h, x1: 0, y1: 0, area: 0 };
        label.v[start] = n;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            (b.x0, b.x1, b.y0, b.y1, b.area) = (b.x0.min(x), b.x1.max(x + 1), b.y0.min(y), b.y1.max(y + 1), b.area + 1);
            for (k, (dx, dy)) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)].into_iter().enumerate() {
                if k == 4 && !eight { break }
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h { continue }
                let j = ny as usize * w + nx as usize;
                if m.v[j] && label.v[j] == 0 {
                    label.v[j] = n;
                    stack.push(j);
                }
            }
        }
        blobs.push(b);
    }
    (label, blobs)
}
/// How far each `true` pixel is from the next `false` one, in pixels (nearly round). Outside of the picture
/// everything counts as `true`.
pub fn distance(m: &Grid<bool>) -> Grid<f32> {
    const D: f32 = 1.4;
    let (w, h) = (m.w, m.h);
    let mut d = m.map(|x| if x { 1e6f32 } else { 0.0 });
    for y in 0..h {
        for x in 0..w {
            let mut v = d.at(x, y);
            if x > 0 { v = v.min(d.at(x - 1, y) + 1.0) }
            if y > 0 {
                v = v.min(d.at(x, y - 1) + 1.0);
                if x > 0 { v = v.min(d.at(x - 1, y - 1) + D) }
                if x + 1 < w { v = v.min(d.at(x + 1, y - 1) + D) }
            }
            d.set(x, y, v);
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let mut v = d.at(x, y);
            if x + 1 < w { v = v.min(d.at(x + 1, y) + 1.0) }
            if y + 1 < h {
                v = v.min(d.at(x, y + 1) + 1.0);
                if x > 0 { v = v.min(d.at(x - 1, y + 1) + D) }
                if x + 1 < w { v = v.min(d.at(x + 1, y + 1) + D) }
            }
            d.set(x, y, v);
        }
    }
    d
}
/// The part of `free` that a ball of radius `r` can roll to from the edge of the picture. Gaps narrower
/// than the ball hold it back. A drawing that goes to the edge of the page may be light there: the ball
/// starts only at corners, and at gaps not longer than `gap` between two drawings.
pub fn flood(free: &Grid<bool>, r: f32, gap: f32) -> Grid<bool> {
    let (w, h) = (free.w, free.h);
    let d = distance(free);
    let mut out = Grid::new(w, h, false);
    // once around the page
    let rim: Vec<usize> = (0..w).chain((1..h).map(|y| y * w + w - 1)).chain((0..w - 1).rev().map(|x| (h - 1) * w + x)).chain((1..h - 1).rev().map(|y| y * w)).collect();
    let corner = |i: usize| matches!((i % w, i / w), (x, y) if (x == 0 || x == w - 1) && (y == 0 || y == h - 1));
    let mut stack: Vec<usize> = vec![];
    if let Some(first) = rim.iter().position(|i| !free.v[*i]) {
        let mut run: Vec<usize> = vec![];
        for i in rim[first..].iter().chain(&rim[..=first]) {
            if free.v[*i] { run.push(*i); continue }
            if run.len() as f32 <= gap || run.iter().any(|i| corner(*i)) { stack.append(&mut run) }
            run.clear();
        }
    } else { stack = rim }
    while let Some(i) = stack.pop() {
        if out.v[i] || d.v[i] <= r { continue }
        out.v[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 { stack.push(i - 1) }
        if x + 1 < w { stack.push(i + 1) }
        if y > 0 { stack.push(i - w) }
        if y + 1 < h { stack.push(i + w) }
    }
    // back to the full width of what the ball touches
    let near = distance(&out.map(|x| !x));
    for (i, o) in out.v.iter_mut().enumerate() { *o = free.v[i] && near.v[i] <= r + 1.0 }
    out
}
/// Everything that is surrounded by the mask is filled.
pub fn fill_holes(m: &Grid<bool>) -> Grid<bool> {
    let (w, h) = (m.w, m.h);
    let mut out = Grid::new(w, h, true);
    let mut stack: Vec<usize> = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).collect();
    while let Some(i) = stack.pop() {
        if !out.v[i] || m.v[i] { continue }
        out.v[i] = false;
        let (x, y) = (i % w, i / w);
        if x > 0 { stack.push(i - 1) }
        if x + 1 < w { stack.push(i + 1) }
        if y > 0 { stack.push(i - w) }
        if y + 1 < h { stack.push(i + w) }
    }
    out
}

/// The smallest convex outline around points, clockwise on the page.
pub fn hull(mut p: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 { return p }
    let turn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let half = |it: &mut dyn Iterator<Item = [f32; 2]>| {
        let mut o: Vec<[f32; 2]> = vec![];
        for q in it {
            while o.len() >= 2 && turn(o[o.len() - 2], o[o.len() - 1], q) <= 0.0 { o.pop(); }
            o.push(q);
        }
        o.pop();
        o
    };
    let mut a = half(&mut p.iter().copied());
    a.extend(half(&mut p.iter().rev().copied()));
    a
}
pub fn area(p: &[[f32; 2]]) -> f32 {
    (0..p.len()).map(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); a[0] * b[1] - a[1] * b[0] }).sum::<f32>().abs() / 2.0
}
pub fn inside(p: &[[f32; 2]], q: [f32; 2]) -> bool {
    let mut c = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a[1] > q[1]) != (b[1] > q[1]) && q[0] < (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0] { c = !c }
    }
    c
}
/// Left and right edge of a convex or simple polygon in a row, when it is there.
pub fn span(p: &[[f32; 2]], y: f32) -> Option<(f32, f32)> {
    let mut x: Option<(f32, f32)> = None;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a[1] > y) != (b[1] > y) {
            let v = (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0];
            x = Some(x.map_or((v, v), |(l, r)| (l.min(v), r.max(v))));
        }
    }
    x
}
