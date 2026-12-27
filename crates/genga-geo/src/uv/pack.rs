//! Fitting islands into the unit square. Islands are drawn into a bitmap and each goes to the first
//! free place, so they nest into each other's bays and holes; the best size is found by trying.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pack {
    /// gap between islands, as part of the square (0.005 = 5 pixels of a 1K texture)
    pub margin: f32,
    /// islands may turn: into the smallest upright box, then in steps of 90 degrees
    pub rotate: bool,
    /// islands may change size (all by the same factor); otherwise they are only moved
    pub scale: bool,
}
impl Default for Pack {
    fn default() -> Self {
        Pack { margin: 0.005, rotate: true, scale: true }
    }
}
/// What came out of packing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Packed {
    pub islands: usize,
    /// part of the square that is covered
    pub fill: f64,
    /// UV per metre of the layout before
    pub scale: f32,
}

/// An island in all the directions it may lie.
struct Shape {
    /// as it is, then turned by 90, 180, 270 degrees, then by 45, 135...
    poses: Vec<Pose>,
    area: f64,
}
/// Outline in one direction, moved to the origin.
struct Pose {
    turn: Vec2,
    lo: Vec2,
    size: Vec2,
    edges: Vec<[Vec2; 2]>,
}
impl Pose {
    fn new(edges: &[[Vec2; 2]], turn: Vec2) -> Pose {
        let mut edges: Vec<[Vec2; 2]> = edges.iter().map(|e| e.map(|p| turn.rotate(p))).collect();
        let (lo, hi) = edges.iter().flatten().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, p| (b.0.min(*p), b.1.max(*p)));
        edges.iter_mut().flatten().for_each(|p| *p -= lo);
        Pose { turn, lo, size: hi - lo, edges }
    }
}
/// Place of an island: which pose, and the corner of its box.
#[derive(Clone, Copy, Default)]
struct Spot {
    pose: usize,
    at: Vec2,
}

/// Arrange the islands of the chosen faces in the unit square.
pub fn pack(t: &Topo, uv: &mut [Vec2], chosen: Option<&[bool]>, o: &Pack) -> Packed {
    let m = t.m;
    let charts = Charts::of_layout(t, uv, chosen);
    if charts.faces.is_empty() {
        return Packed::default();
    }
    let old: &[Vec2] = uv;
    let mut list: Vec<Shape> = (0..charts.faces.len())
        .into_par_iter()
        .map(|k| {
            let mut edges: Vec<[Vec2; 2]> = charts.border(t, k).map(|c| [old[c as usize], old[t.next(c) as usize]]).collect();
            if edges.is_empty() {
                // closed or folded together: take every edge
                edges = charts.corners_of(t, &charts.faces[k]).map(|c| [old[c as usize], old[t.next(c) as usize]]).collect();
            }
            let area = charts.faces[k].iter().map(|f| face_uv_area(m, old, *f)).sum::<f64>().abs();
            let first = Pose::new(&edges, if o.rotate { smallest_box(&edges) } else { Vec2::X });
            let full = area as f32 / (first.size.x * first.size.y).max(1e-30);
            let turn = first.turn;
            let mut poses = vec![first];
            if o.rotate {
                // boxes look the same from the other side, and never fit better askew
                let more: &[f32] = if full > 0.97 { &[1.0] } else if full > 0.85 || charts.faces.len() > 64 { &[1.0, 2.0, 3.0] } else { &[1.0, 2.0, 3.0, 0.5, 1.5, 2.5, 3.5] };
                poses.extend(more.iter().map(|q| Pose::new(&edges, Vec2::from_angle(q * std::f32::consts::FRAC_PI_2).rotate(turn))));
            }
            Shape { poses, area }
        })
        .collect();
    let biggest = list.iter().map(|s| s.poses[0].size.max_element()).fold(0.0, f32::max);
    if !(biggest > 0.0) || !biggest.is_finite() {
        return Packed { islands: list.len(), fill: 0.0, scale: 1.0 };
    }
    // flat islands (a line, a point) still take some room
    list.iter_mut().flat_map(|s| &mut s.poses).for_each(|p| p.size = p.size.max(Vec2::splat(biggest * 1e-4)));
    let (scale, spots) = arrange(&list, o);
    for ((faces, shape), spot) in charts.faces.iter().zip(&list).zip(&spots) {
        let pose = &shape.poses[spot.pose];
        for f in faces {
            for c in m.face_range(*f as usize) {
                uv[c] = (pose.turn.rotate(uv[c]) - pose.lo) * scale + spot.at;
            }
        }
    }
    let area: f64 = list.iter().map(|s| s.area).sum();
    Packed { islands: list.len(), fill: area * (scale as f64).powi(2), scale }
}
/// The turn that gives the smallest box; wide rather than tall.
fn smallest_box(edges: &[[Vec2; 2]]) -> Vec2 {
    let hull = convex_hull(edges.iter().map(|e| e[0]).chain(edges.iter().map(|e| e[1])).collect());
    if hull.len() < 2 {
        return Vec2::X;
    }
    let mut best = (f32::INFINITY, Vec2::X);
    let mut test = |d: Vec2, bonus: f32| {
        let turn = vec2(d.x, -d.y);
        let (lo, hi) = hull.iter().map(|p| turn.rotate(*p)).fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, p| (b.0.min(p), b.1.max(p)));
        let s = hi - lo;
        // flat islands have no area to compare
        let cost = (s.x * s.y + s.max_element().powi(2) * 1e-4) * bonus;
        if cost < best.0 {
            best = (cost, if s.x >= s.y * 0.999 { turn } else { vec2(turn.y, -turn.x) });
        }
    };
    // stay as it is unless turning helps
    test(Vec2::X, 0.98);
    for i in 0..hull.len() {
        if let Some(d) = (hull[(i + 1) % hull.len()] - hull[i]).try_normalize() {
            test(d, 1.0);
        }
    }
    best.1
}
fn convex_hull(mut p: Vec<Vec2>) -> Vec<Vec2> {
    p.retain(|p| p.is_finite());
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    let mut out: Vec<Vec2> = vec![];
    for pass in 0..2 {
        let start = out.len();
        let side: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for q in side {
            while out.len() >= start + 2 && (out[out.len() - 1] - out[out.len() - 2]).perp_dot(*q - out[out.len() - 2]) <= 0.0 {
                out.pop();
            }
            out.push(*q);
        }
        out.pop();
    }
    out
}

/// Largest size at which everything fits, and where it goes.
fn arrange(list: &[Shape], o: &Pack) -> (f32, Vec<Spot>) {
    let margin = o.margin.clamp(0.0, 0.2);
    let mut order: Vec<usize> = (0..list.len()).collect();
    let key = |i: &usize| list[*i].poses[0].size.element_sum();
    order.sort_by(|a, b| key(b).total_cmp(&key(a)).then(a.cmp(b)));
    let boxes: f64 = list.iter().map(|s| s.poses[0].size.element_product() as f64).sum();
    let area: f64 = list.iter().map(|s| s.area).sum::<f64>().max(boxes * 0.05);
    let longest = list.iter().map(|s| s.poses.iter().map(|p| p.size.max_element()).fold(f32::INFINITY, f32::min)).fold(0.0, f32::max);
    let fine = if list.len() <= 200 { 1024 } else { 512 };
    if !o.scale {
        // the square is as big as it has to be
        for grow in 0..24 {
            let side = (area.sqrt() as f32 * 1.05).max(longest) * 1.12f32.powi(grow);
            if let Some(s) = fits(list, &order, 1.0 / side, margin / side, fine) {
                return (1.0, s.into_iter().map(|s| Spot { at: s.at * side, ..s }).collect());
            }
        }
        return (1.0, shelves(list, &order, 1.0, margin).1);
    }
    let top = ((1.0 / area).sqrt() as f32).min((1.0 - margin).max(0.1) / longest);
    // several sizes at once, the largest that fits: about right with coarse cells, then exactly
    let try_sizes = |sizes: &[f32], cells: usize| {
        let all: Vec<_> = sizes.par_iter().map(|s| fits(list, &order, *s, margin, cells)).collect();
        all.into_iter().zip(0..).find_map(|(x, i)| Some((i, x?)))
    };
    let mut found = None;
    for round in 0..4 {
        let sizes: Vec<f32> = (0..10).map(|i| top * 0.94f32.powi(round * 10 + i)).collect();
        if let Some((i, x)) = try_sizes(&sizes, 256) {
            found = Some((sizes[i], x));
            break;
        }
    }
    let Some((mut size, mut best)) = found else {
        // hopeless with this margin: shelves without one
        let (h, spots) = shelves(list, &order, 1.0, 0.0);
        return (1.0 / h, spots.into_iter().map(|s| Spot { at: s.at / h, ..s }).collect());
    };
    for step in [0.02, 0.0025] {
        let sizes: Vec<f32> = (1..8).rev().map(|i| size * (1.0 + step * i as f32)).filter(|s| *s <= top).collect();
        if let Some((i, x)) = try_sizes(&sizes, fine) {
            (size, best) = (sizes[i], x);
        }
    }
    (size, best)
}
/// Try to place everything at this size, on a board of `n` by `n` cells.
fn fits(list: &[Shape], order: &[usize], scale: f32, margin: f32, n: usize) -> Option<Vec<Spot>> {
    if list.len() > 3000 {
        let (h, spots) = shelves(list, order, scale, margin);
        return (h <= 1.0).then_some(spots);
    }
    let mut board = Board::new(n);
    let mut out = vec![Spot::default(); list.len()];
    // half the gap belongs to each island
    let pad = (margin * 0.5 * n as f32).ceil() as usize;
    for i in order {
        // lowest top edge first
        let (mut best, mut place) = (usize::MAX, None);
        for (k, pose) in list[*i].poses.iter().enumerate() {
            let s = Stamp::new(pose, scale * n as f32, pad);
            if best < 2 * s.h {
                continue;
            }
            if let Some((x, y)) = board.find(&s, (best - 2 * s.h) / 3) {
                let key = (y + s.h) * 2 + y;
                if key < best {
                    (best, place) = (key, Some((k, s, x, y)));
                }
            }
        }
        let (pose, s, x, y) = place?;
        board.put(&s, x, y);
        out[*i] = Spot { pose, at: vec2((x + pad) as f32, (y + pad) as f32) / n as f32 };
    }
    Some(out)
}
/// Boxes in rows, for thousands of small islands. Returns the height needed at width 1.
fn shelves(list: &[Shape], order: &[usize], scale: f32, margin: f32) -> (f32, Vec<Spot>) {
    let mut out = vec![Spot::default(); list.len()];
    let lay = |i: usize| { let p = &list[i].poses; let k = (p.len() > 1 && p[0].size.y > p[0].size.x) as usize; (k, p[k].size) };
    let mut order = order.to_vec();
    order.sort_by(|a, b| lay(*b).1.y.total_cmp(&lay(*a).1.y).then(a.cmp(b)));
    let half = margin * 0.5;
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0f32);
    for i in order {
        let (pose, s) = lay(i);
        let s = s * scale + margin;
        if x + s.x > 1.0 && x > 0.0 {
            (x, y, row) = (0.0, y + row, 0.0);
        }
        // wider than the square: does not fit at this size
        if s.x > 1.0 + 1e-6 {
            y = f32::INFINITY;
        }
        out[i] = Spot { pose, at: vec2(x + half, y + half) };
        x += s.x;
        row = row.max(s.y);
    }
    (y + row, out)
}

/// An island as filled cells: per row the stretches `from..to`.
struct Stamp {
    w: usize,
    h: usize,
    rows: Vec<Vec<(u16, u16)>>,
    /// rows sorted by how much they cover, so that a clash shows early
    order: Vec<u16>,
}
impl Stamp {
    fn new(s: &Pose, scale: f32, pad: usize) -> Stamp {
        let size = s.size * scale;
        let (w, h) = ((size.x.ceil() as usize).max(1), (size.y.ceil() as usize).max(1));
        let mut cells: Vec<Vec<(i32, i32)>> = vec![vec![]; h];
        let mut cross: Vec<Vec<(f32, i32)>> = vec![vec![]; h];
        for e in &s.edges {
            let [a, b] = e.map(|p| p * scale);
            let (lo, hi, dir) = if a.y <= b.y { (a, b, 1) } else { (b, a, -1) };
            let slope = if hi.y > lo.y { (hi.x - lo.x) / (hi.y - lo.y) } else { 0.0 };
            // nearly level edges have huge slopes and with them huge rounding errors
            let (left, right) = (lo.x.min(hi.x), lo.x.max(hi.x));
            for y in lo.y.max(0.0) as usize..=(hi.y as usize).min(h - 1) {
                // cells the edge runs through
                let (y0, y1) = ((y as f32).max(lo.y), (y as f32 + 1.0).min(hi.y));
                let (x0, x1) = if hi.y > lo.y { (lo.x + (y0 - lo.y) * slope, lo.x + (y1 - lo.y) * slope) } else { (lo.x, hi.x) };
                let first = (x0.min(x1).clamp(left, right) as i32).min(w as i32 - 1);
                cells[y].push((first, (x0.max(x1).clamp(left, right) as i32 + 1).clamp(first + 1, w as i32)));
                let mid = y as f32 + 0.5;
                if lo.y <= mid && mid < hi.y {
                    cross[y].push(((lo.x + (mid - lo.y) * slope).clamp(left, right), dir));
                }
            }
        }
        for (row, cross) in cells.iter_mut().zip(&mut cross) {
            cross.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut depth = 0;
            for w in cross.windows(2) {
                depth += w[0].1;
                if depth != 0 {
                    row.push((w[0].0 as i32, w[1].0 as i32 + 1));
                }
            }
            *row = merged(std::mem::take(row));
        }
        // a rim of `pad` cells all around
        let rows: Vec<Vec<(u16, u16)>> = (0..h + 2 * pad)
            .map(|y| {
                let mut all: Vec<(i32, i32)> = vec![];
                for (k, row) in cells.iter().enumerate().take((y + 1).min(h)).skip(y.saturating_sub(2 * pad)) {
                    let dy = (k + pad) as f32 - y as f32;
                    let dx = ((pad * pad) as f32 - dy * dy).max(0.0).sqrt().ceil() as i32;
                    all.extend(row.iter().map(|(a, b)| (a + pad as i32 - dx, b + pad as i32 + dx)));
                }
                merged(all).into_iter().map(|(a, b)| (a.max(0) as u16, b as u16)).collect()
            })
            .collect();
        let cover = |i: &u16| rows[*i as usize].iter().map(|(a, b)| (b - a) as u32).sum::<u32>();
        let mut order: Vec<u16> = (0..rows.len() as u16).collect();
        order.sort_by_key(|i| std::cmp::Reverse(cover(i)));
        Stamp { w: w + 2 * pad, h: rows.len(), rows, order }
    }
}
/// Stretches in order, joined where they touch.
fn merged(mut all: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    all.sort_unstable();
    let mut out: Vec<(i32, i32)> = vec![];
    for (a, b) in all {
        match out.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
/// The square as bits. Per row also: "is anything taken within 1, 2, 4... cells to the right?"
struct Board {
    n: usize,
    words: usize,
    levels: usize,
    bits: Vec<u64>,
}
impl Board {
    fn new(n: usize) -> Board {
        let (words, levels) = (n / 64, n.trailing_zeros() as usize + 1);
        Board { n, words, levels, bits: vec![0; n * levels * words] }
    }
    fn row(&self, y: usize, level: usize) -> &[u64] {
        let at = (y * self.levels + level) * self.words;
        &self.bits[at..at + self.words]
    }
    /// `out |= row >> by`
    fn collect(row: &[u64], by: usize, out: &mut [u64]) {
        let (word, bit) = (by / 64, by % 64);
        for (i, o) in out.iter_mut().enumerate() {
            let a = row.get(i + word).copied().unwrap_or(0);
            *o |= if bit == 0 { a } else { a >> bit | row.get(i + word + 1).copied().unwrap_or(0) << (64 - bit) };
        }
    }
    /// Lowest, then leftmost free place up to row `most`. Looks at every fourth row first.
    fn find(&self, s: &Stamp, most: usize) -> Option<(usize, usize)> {
        if s.w > self.n || s.h > self.n {
            return None;
        }
        let last = self.n - s.w;
        // places beyond the right end
        let mut start = vec![u64::MAX; self.words];
        for x in 0..=last {
            start[x / 64] &= !(1 << (x % 64));
        }
        let mut taken = vec![0u64; self.words];
        let mut at = |y: usize| {
            taken.copy_from_slice(&start);
            for r in &s.order {
                for (a, b) in &s.rows[*r as usize] {
                    let (a, len) = (*a as usize, (b - a) as usize);
                    let level = len.ilog2() as usize;
                    let row = self.row(y + *r as usize, level);
                    Self::collect(row, a, &mut taken);
                    if len > 1 << level {
                        Self::collect(row, a + len - (1 << level), &mut taken);
                    }
                }
                if taken.iter().all(|t| *t == u64::MAX) {
                    return None;
                }
            }
            taken.iter().position(|t| *t != u64::MAX).map(|i| (i * 64 + (!taken[i]).trailing_zeros() as usize, y))
        };
        let top = (self.n - s.h).min(most);
        let y = (0..=top).step_by(4).chain([top]).find(|y| at(*y).is_some())?;
        (y.saturating_sub(3)..=y).find_map(at)
    }
    fn put(&mut self, s: &Stamp, x: usize, y: usize) {
        for (r, row) in s.rows.iter().enumerate() {
            let at = (y + r) * self.levels * self.words;
            for (a, b) in row {
                for c in x + *a as usize..x + *b as usize {
                    self.bits[at + c / 64] |= 1 << (c % 64);
                }
            }
            for l in 1..self.levels {
                let (done, rest) = self.bits[at..].split_at_mut(l * self.words);
                let below = &done[(l - 1) * self.words..];
                rest[..self.words].copy_from_slice(below);
                Self::collect(below, 1 << (l - 1), &mut rest[..self.words]);
            }
        }
    }
}
