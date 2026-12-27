//! Ink lines.
//!
//! 1. [`Buffers::edge`] decides between which neighbouring samples a line belongs: another thing, a step
//!    in depth, a fold, another material. The result is a net of cracks on the grid of sample corners.
//! 2. [`trace`] follows the cracks into long chains; where lines meet, the straightest pair runs on.
//! 3. [`stroke`] turns a chain (a staircase) into a smooth line. The middle of every straight run of a
//!    staircase lies on the line that was sampled, which gives positions to a tenth of a pixel.
//! 4. [`Stroke`]s are drawn as distance fields, so the width is right to a fraction of a pixel.

use crate::Frame;
use genga_core::*;
use genga_kernel::{ink::*, math as km};
use rayon::prelude::*;

/// Straight colour (square root of linear light) in three bytes, coverage in the highest.
/// Empty when there is nothing to draw.
pub fn draw(f: &Frame, scene: &Scene, frame: f32) -> Vec<u32> {
    draw_some(f, scene, frame, None)
}
/// `most`: lines per pixels. Where more of them run side by side, folds and inner edges are left out, the
/// weakest first. The border between two objects always stays.
pub fn draw_some(f: &Frame, scene: &Scene, frame: f32, most: Option<(usize, f32)>) -> Vec<u32> {
    let l = &scene.line;
    let on = match l.mode {
        LineMode::Auto => scene.render.engine == Engine::Toon,
        LineMode::On => true,
        LineMode::Off => false,
    };
    if !on || !(l.thickness > 0.0) || !(l.color[3] > 0.0) {
        return vec![];
    }
    let Some(b) = Buffers::new(f, l) else { return vec![] };
    // found on the device already?
    let mut net = if f.net.len() == b.w * b.h { Net::known(f.net.clone()) } else { b.net() };
    let mut chains = trace(&mut net, b.w, b.h);
    if let Some((most, room)) = most {
        chains = uncrowd(chains, &b, most, room * b.s as f32);
    }
    let pen = Pen::new(&b, l, frame);
    let mut strokes: Vec<Stroke> = chains.par_iter().with_min_len(16).flat_map_iter(|c| pen.stroke(c)).collect();
    thin_out(&mut strokes, f.width as usize, f.height as usize, pen.half, pen.scale);
    paint(&strokes, f.width as usize, f.height as usize, l.color[3].min(1.0))
}

/// Pictures of other sizes get lines of the same relative width as at 1080p.
pub fn scale(w: usize, h: usize) -> f32 {
    (w as f32 * h as f32 / (1920.0 * 1080.0)).sqrt()
}

struct Buffers<'a> {
    f: &'a Frame,
    set: &'a LineSettings,
    /// samples per picture pixel, sideways and down
    s: usize,
    w: usize,
    h: usize,
    rules: Rules,
    has_normal: bool,
    has_material: bool,
}

/// Depth steps are measured in pixels of a 1080p picture; this many make a line of half strength.
const STEP: f32 = 4.0;
/// samples that are tested together
const CALM: usize = 32;
/// strengths are stored in three bits
const SEEN: u8 = 8;

/// What counts as a line in a picture of this size; `pixel` = [`Frame::pixel_size`].
pub fn rules(set: &LineSettings, w: u32, h: u32, pixel: [f32; 2]) -> Rules {
    let p = if pixel.iter().any(|v| *v > 0.0) { pixel } else { [0.0, 0.72 / w.max(h) as f32] };
    // the size of a pixel if this were a 1080p picture
    let k = scale(w as usize, h as usize) * STEP;
    let angle = set.crease_angle.clamp(0.02, 3.1);
    let flag = |b: bool, v: u32| if b { v } else { 0 };
    Rules { step: km::v2(p[0] * k, p[1] * k), fold_cos: (angle * 0.7).cos(), fold: angle, flags: flag(set.silhouette, INK_SILHOUETTE) | flag(set.depth, INK_DEPTH) | flag(set.crease, INK_CREASE) | flag(set.material, INK_MATERIAL) }
}

/// Colour of a line as the kernel notes it (see `guide_line`): materials without an opinion take the scene's
/// colour, mixed with `from_surface` of the ink that suits them.
pub fn color(l: [f32; 4], scene: [f32; 4], from_surface: f32) -> [f32; 4] {
    if l[0] >= 0.0 {
        return l;
    }
    let k = from_surface.clamp(0.0, 1.0);
    let c = |i: usize| scene[i] + (-1.0 - l[i] - scene[i]) * k;
    [c(0), c(1), c(2), l[3]]
}

impl<'a> Buffers<'a> {
    fn new(f: &'a Frame, set: &'a LineSettings) -> Option<Self> {
        let s = f.aux_scale.max(1) as usize;
        let (w, h) = (f.width as usize * s, f.height as usize * s);
        let n = w * h;
        if n == 0 || f.instance_id.len() != n || f.depth.len() != n || w.max(h) > 60000 {
            return None;
        }
        let mut rules = rules(set, f.width, f.height, f.pixel_size);
        let (has_normal, has_material) = (f.normal.len() == n, f.material_id.len() == n);
        if !has_normal {
            rules.flags &= !INK_CREASE;
        }
        if !has_material {
            rules.flags &= !INK_MATERIAL;
        }
        Some(Buffers { f, set, s, w, h, rules, has_normal, has_material })
    }
    #[inline(always)]
    fn sample(&self, i: usize) -> Sample {
        let f = self.f;
        let n = if self.has_normal { f.normal[i] } else { [0.0, 0.0, 1.0] };
        Sample { normal: km::v3(n[0], n[1], n[2]), depth: f.depth[i], object: f.instance_id[i], part: if self.has_material { f.material_id[i] } else { 0 } }
    }

    /// Strength of the line between sample `i` and `i + d`, 0..7. `before` and `after`: is there a
    /// sample at `i - d`, `i + 2d`?
    #[inline(always)]
    fn edge(&self, i: usize, d: usize, before: bool, after: bool) -> u8 {
        line_between(&self.rules, before.then(|| self.sample(i - d)), &self.sample(i), &self.sample(i + d), after.then(|| self.sample(i + 2 * d)))
    }

    /// Quick test for `CALM` samples from (x, y) on: `true` = surely no line between any of them and
    /// their neighbours to the right and below.
    fn calm(&self, x: usize, y: usize) -> bool {
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            // SAFETY: the processor has these instructions
            return unsafe { self.calm_avx2(x, y) };
        }
        self.is_calm(x, y)
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    fn calm_avx2(&self, x: usize, y: usize) -> bool {
        self.is_calm(x, y)
    }
    #[inline(always)]
    fn is_calm(&self, x: usize, y: usize) -> bool {
        let (f, w) = (self.f, self.w);
        if x == 0 || x + CALM + 2 > w {
            return false;
        }
        let i = y * w + x;
        let below = if y + 1 < self.h { i + w } else { i };
        fn part<T>(v: &[T], i: usize) -> &[T; CALM] {
            v[i..i + CALM].try_into().unwrap()
        }
        let changes = |v: &[u32]| {
            let (a, b, c) = (part(v, i), part(v, i + 1), part(v, below));
            (0..CALM).fold(0, |s, k| s | (a[k] ^ b[k]) | (a[k] ^ c[k])) != 0
        };
        if changes(&f.instance_id) {
            return false;
        }
        if f.instance_id[i] == 0 {
            return true;
        }
        if self.has_material && changes(&f.material_id) {
            return false;
        }
        if self.set.depth {
            let above = if y > 0 { i - w } else { i };
            let [here, left, right, up, down] = [i, i - 1, i + 1, above, below].map(|i| part(&f.depth, i));
            // a gap is never larger than the change of the slope
            let (s0, s1) = (self.rules.step.x * FAINT, self.rules.step.y * FAINT);
            let steps = (0..CALM).fold(0u32, |s, k| {
                let z = here[k];
                let least = |q: f32| s0 + s1 * if q < z { q } else { z };
                s | ((left[k] + right[k] - 2.0 * z).abs() > least(right[k])) as u32 | ((up[k] + down[k] - 2.0 * z).abs() > least(down[k])) as u32
            });
            if steps != 0 {
                return false;
            }
        }
        if self.has_normal && self.set.crease {
            // unit vectors that differ by less than this in each part form a smaller angle than a fold
            let most = ((2.0 - 2.0 * self.rules.fold_cos) / 3.0).sqrt();
            let flat: &[f32] = f.normal.as_flattened();
            let row = |y: usize| -> &[f32] { &flat[(y.min(self.h - 1) * w + x) * 3..][..CALM * 3] };
            let (up, here, down, further) = (row(y.saturating_sub(1)), row(y), row(y + 1), row(y + 2));
            let [left, right, next] = [i - 1, i + 1, i + 2].map(|i| &flat[i * 3..][..CALM * 3]);
            let bent = (0..CALM * 3).fold(0u32, |s, k| {
                let far = |a: f32, b: f32| ((a - b).abs() > most) as u32;
                s | far(here[k], right[k]) | far(here[k], down[k]) | far(left[k], next[k]) | far(up[k], further[k])
            });
            if bent != 0 {
                return false;
            }
        }
        true
    }

    /// Per sample: strength of the crack to the right (low four bits) and below (high four bits).
    fn net(&self) -> Net {
        let (w, h) = (self.w, self.h);
        let mut at = vec![0u8; w * h];
        let starts = at.par_chunks_mut(w * 8).enumerate().map(|(k, rows)| {
            let mut found = vec![];
            for (y, row) in rows.chunks_mut(w).enumerate() {
                let y = k * 8 + y;
                let mut x = 0;
                while x < w {
                    if x % CALM == 0 && self.calm(x, y) {
                        x += CALM;
                        continue;
                    }
                    let o = &mut row[x];
                    let i = y * w + x;
                    let right = if x + 1 < w { self.edge(i, 1, x > 0, x + 2 < w) } else { 0 };
                    let down = if y + 1 < h { self.edge(i, w, y > 0, y + 2 < h) } else { 0 };
                    if right | down != 0 {
                        *o = right | down << 4;
                        found.push(i as u32);
                    }
                    x += 1;
                }
            }
            found
        }).flatten_iter().collect();
        Net { at, starts }
    }
}

struct Net {
    at: Vec<u8>,
    /// samples with at least one crack
    starts: Vec<u32>,
}
impl Net {
    fn known(at: Vec<u8>) -> Net {
        const PART: usize = 1 << 16;
        let starts = at.par_chunks(PART).enumerate().map(|(k, v)| {
            let mut found = vec![];
            for (i, eight) in v.chunks(8).enumerate() {
                // nearly all are empty
                if eight != [0; 8] {
                    found.extend(eight.iter().enumerate().filter(|b| *b.1 != 0).map(|b| (k * PART + i * 8 + b.0) as u32));
                }
            }
            found
        }).flatten_iter().collect();
        Net { at, starts }
    }
}

/// Steps from corner to corner: right, down, left, up.
const STEPS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    /// the line stops in the open: it gets a point
    Free,
    /// it runs into another line
    Joint,
    /// it leaves the picture
    Border,
}
/// A path along cracks, corner by corner.
struct Chain {
    /// sample corners; one more than there are cracks (closed: first = last)
    corners: Vec<[i32; 2]>,
    strength: Vec<u8>,
    ends: Option<[End; 2]>,
}

struct Walker<'a> {
    at: &'a mut [u8],
    w: usize,
    h: usize,
}
impl Walker<'_> {
    /// The byte and bit shift that hold the crack leaving corner `c` in direction `d`.
    #[inline(always)]
    fn place(&self, c: [i32; 2], d: usize) -> Option<(usize, u32)> {
        let (x, y, shift) = match d {
            0 => (c[0], c[1] - 1, 4),
            1 => (c[0] - 1, c[1], 0),
            2 => (c[0] - 1, c[1] - 1, 4),
            _ => (c[0] - 1, c[1] - 1, 0),
        };
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| (y as usize * self.w + x as usize, shift))
    }
    #[inline(always)]
    fn crack(&self, c: [i32; 2], d: usize) -> u8 {
        self.place(c, d).map_or(0, |(i, s)| (self.at[i] >> s) & 15)
    }
    fn mark(&mut self, c: [i32; 2], d: usize) {
        if let Some((i, s)) = self.place(c, d) {
            self.at[i] |= SEEN << s;
        }
    }
    /// Arriving at `c` in direction `d`: where does the line go on?
    fn onward(&self, c: [i32; 2], d: usize) -> Result<usize, End> {
        let back = (d + 2) % 4;
        let mut ways = [0usize; 3];
        let mut n = 0;
        for k in 0..4 {
            if k != back && self.crack(c, k) != 0 {
                ways[n] = k;
                n += 1;
            }
        }
        match n {
            0 if c[0] == 0 || c[1] == 0 || c[0] as usize == self.w || c[1] as usize == self.h => Err(End::Border),
            0 => Err(End::Free),
            1 => Ok(ways[0]),
            _ => self.partner(c, back, &ways[..n]).ok_or(End::Joint),
        }
    }
    /// Which of the ways from a joint continues `from`? The answer is the same from both sides.
    fn partner(&self, c: [i32; 2], from: usize, ways: &[usize]) -> Option<usize> {
        let mut heads = [Vec2::ZERO; 4];
        for d in ways.iter().copied().chain([from]) {
            heads[d] = self.heading(c, d);
        }
        // straightest pair first; with four ways the other two may pair up as well
        let mut free = [false; 4];
        ways.iter().chain([&from]).for_each(|d| free[*d] = true);
        loop {
            let mut best = (-0.35, 0, 0);
            for a in 0..4 {
                for b in a + 1..4 {
                    if free[a] && free[b] && heads[a].dot(heads[b]) < best.0 {
                        best = (heads[a].dot(heads[b]), a, b);
                    }
                }
            }
            let (_, a, b) = best;
            if a == b {
                return None;
            }
            if a == from || b == from {
                return Some(if a == from { b } else { a });
            }
            (free[a], free[b]) = (false, false);
        }
    }
    /// Direction of a line some steps away from a joint.
    fn heading(&self, c: [i32; 2], d: usize) -> Vec2 {
        let (mut p, mut d) = (c, d);
        for _ in 0..10 {
            p = [p[0] + STEPS[d][0], p[1] + STEPS[d][1]];
            let back = (d + 2) % 4;
            let mut next = None;
            let mut n = 0;
            for k in 0..4 {
                if k != back && self.crack(p, k) != 0 {
                    next = Some(k);
                    n += 1;
                }
            }
            match next {
                Some(k) if n == 1 => d = k,
                _ => break,
            }
        }
        vec2((p[0] - c[0]) as f32, (p[1] - c[1]) as f32).normalize_or_zero()
    }
    fn ways(&self, c: [i32; 2]) -> usize {
        (0..4).filter(|d| self.crack(c, *d) != 0).count()
    }
    /// Remove a crack that sticks out of a line and ends after a few samples: at the rim of round things
    /// single samples lie between front and back.
    fn prune(&mut self, c: [i32; 2], d: usize) {
        if self.crack(c, d) == 0 {
            return;
        }
        let (dx, dy) = (STEPS[d][0], STEPS[d][1]);
        let to = [c[0] + dx, c[1] + dy];
        let inside = |c: [i32; 2]| c[0] > 0 && c[1] > 0 && (c[0] as usize) < self.w && (c[1] as usize) < self.h;
        let (mut p, mut d) = match (self.ways(c), self.ways(to)) {
            (1, _) if inside(c) => (c, d),
            (_, 1) if inside(to) => (to, (d + 2) % 4),
            _ => return,
        };
        let mut path = [(p, d); 3];
        for n in 0..3 {
            path[n] = (p, d);
            p = [p[0] + STEPS[d][0], p[1] + STEPS[d][1]];
            match self.ways(p) {
                2 => d = (0..4).find(|k| *k != (d + 2) % 4 && self.crack(p, *k) != 0).unwrap_or(d),
                1 => return,
                _ => {
                    for (c, d) in &path[..=n] {
                        if let Some((i, s)) = self.place(*c, *d) {
                            self.at[i] &= !(15 << s);
                        }
                    }
                    return;
                }
            }
        }
    }
    /// Does another line pass within a few samples ahead of a loose end? Then the end belongs to it.
    fn arrives(&self, corners: impl Iterator<Item = [i32; 2]>) -> Option<[i32; 2]> {
        let mut own = [[i32::MIN; 2]; 12];
        for (o, c) in own.iter_mut().zip(corners) {
            *o = c;
        }
        let end = own[0];
        let from = own.iter().rfind(|c| c[0] != i32::MIN)?;
        let ahead = vec2((end[0] - from[0]) as f32, (end[1] - from[1]) as f32).normalize_or_zero();
        let mut best = (f32::INFINITY, None);
        for dy in -5..=5 {
            for dx in -5..=5 {
                let c = [end[0] + dx, end[1] + dy];
                let d = vec2(dx as f32, dy as f32);
                let far = d.length();
                if far > 0.5 && far < best.0 && far < 5.5 && d.dot(ahead) > 0.5 * far && self.ways(c) >= 2 && !own.contains(&c) {
                    best = (far, Some(c));
                }
            }
        }
        best.1
    }
    /// Follow a line until it ends or returns to `stop`.
    fn follow(&mut self, mut c: [i32; 2], mut d: usize, stop: ([i32; 2], usize), corners: &mut Vec<[i32; 2]>, strength: &mut Vec<u8>) -> Option<End> {
        loop {
            strength.push(self.crack(c, d) & OUTER);
            self.mark(c, d);
            c = [c[0] + STEPS[d][0], c[1] + STEPS[d][1]];
            corners.push(c);
            match self.onward(c, d) {
                Err(e) => return Some(e),
                Ok(n) => d = n,
            }
            if (c, d) == stop {
                return None;
            }
            // a line through a joint may touch itself; never walk a crack twice
            if self.crack(c, d) & SEEN != 0 {
                return Some(End::Joint);
            }
        }
    }
}

fn trace(net: &mut Net, w: usize, h: usize) -> Vec<Chain> {
    let mut walk = Walker { at: &mut net.at, w, h };
    for i in &net.starts {
        let (x, y) = ((*i as usize % w) as i32, (*i as usize / w) as i32);
        for (c, d) in [([x + 1, y], 1), ([x, y + 1], 0)] {
            walk.prune(c, d);
        }
    }
    let mut out = vec![];
    for i in &net.starts {
        let (x, y) = ((*i as usize % w) as i32, (*i as usize / w) as i32);
        // the crack to the right goes down from the upper right corner, the one below goes right
        for (c, d) in [([x + 1, y], 1), ([x, y + 1], 0)] {
            let s = walk.crack(c, d);
            if s == 0 || s & SEEN != 0 {
                continue;
            }
            let (mut corners, mut strength) = (vec![c], vec![]);
            let ends = walk.follow(c, d, (c, d), &mut corners, &mut strength).map(|end| {
                // not a loop: the other half, backwards
                let (mut back, mut weak) = (vec![], vec![]);
                let mut start = End::Joint;
                match walk.onward(c, (d + 2) % 4) {
                    Err(e) => start = e,
                    Ok(b) if walk.crack(c, b) & SEEN == 0 => start = walk.follow(c, b, (c, 9), &mut back, &mut weak).unwrap_or(End::Joint),
                    _ => {}
                }
                if !back.is_empty() {
                    back.reverse();
                    weak.reverse();
                    back.append(&mut corners);
                    weak.append(&mut strength);
                    (corners, strength) = (back, weak);
                }
                [start, end]
            });
            let ends = ends.map(|mut e| {
                if e[0] == End::Free && let Some(c) = walk.arrives(corners.iter().copied()) {
                    corners.insert(0, c);
                    strength.insert(0, strength[0]);
                    e[0] = End::Joint;
                }
                if e[1] == End::Free && let Some(c) = walk.arrives(corners.iter().rev().copied()) {
                    corners.push(c);
                    strength.push(strength[strength.len() - 1]);
                    e[1] = End::Joint;
                }
                e
            });
            // the other way round a single sample
            if ends == Some([End::Joint; 2]) && strength.len() < 4 {
                continue;
            }
            out.push(Chain { corners, strength, ends });
        }
    }
    out
}

/// See [`draw_some`]; `room` in samples.
fn uncrowd(mut chains: Vec<Chain>, b: &Buffers, most: usize, room: f32) -> Vec<Chain> {
    let (w, h) = (b.w as i32 + 1, b.h as i32 + 1);
    let place = |c: [i32; 2]| (c[1] * w + c[0]) as usize;
    // the crack between two objects
    let border = |c: &Chain, i: usize| {
        let (p, q) = (c.corners[i], c.corners[i + 1]);
        let (x, y) = (p[0].min(q[0]), p[1].min(q[1]));
        let ids = if p[0] == q[0] { [[x - 1, y], [x, y]] } else { [[x, y - 1], [x, y]] }.map(|[x, y]| (x >= 0 && y >= 0 && x < b.w as i32 && y < b.h as i32).then(|| b.f.instance_id[(y * b.w as i32 + x) as usize]));
        ids[0] != ids[1]
    };
    let weight = |c: &Chain| c.strength.iter().map(|s| *s as u32).sum::<u32>();
    chains.sort_by_cached_key(|c| std::cmp::Reverse(weight(c)));
    // which line passes each corner, from 1
    let mut who = vec![0u32; (w * h) as usize];
    let outer: Vec<Vec<bool>> = chains.par_iter().map(|c| (0..c.strength.len()).map(|i| border(c, i)).collect()).collect();
    for (n, (c, o)) in chains.iter().zip(&outer).enumerate() {
        for (i, _) in o.iter().enumerate().filter(|x| *x.1) {
            who[place(c.corners[i])] = n as u32 + 1;
            who[place(c.corners[i + 1])] = n as u32 + 1;
        }
    }
    let (reach, late) = (4 * b.s, (room * 2.0) as usize);
    let mut out = vec![];
    let mut near: Vec<f32> = vec![];
    for (id, (mut c, mut outer)) in chains.into_iter().zip(outer).enumerate() {
        let n = c.strength.len();
        let id = id as u32 + 1;
        let mut keep = outer.clone();
        for i in 0..n {
            // its own beginning counts too, for a line that turns back
            if i >= late && keep[i - late] { who[place(c.corners[i - late])] = id }
            if keep[i] { continue }
            let (p, q) = (c.corners[i.saturating_sub(reach)], c.corners[(i + 1 + reach).min(n)]);
            let along = vec2((q[0] - p[0]) as f32, (q[1] - p[1]) as f32).normalize_or(Vec2::X);
            let from = vec2(c.corners[i][0] as f32, c.corners[i][1] as f32);
            near.clear();
            let mut before = 0;
            for k in (-2.0 * room) as i32..=(2.0 * room) as i32 {
                let t = k as f32 * 0.5;
                let q = (from + along.perp() * t).round().as_ivec2();
                let now = if q.x < 0 || q.y < 0 || q.x >= w || q.y >= h || (t.abs() < 1.5 && who[place(q.into())] == id) { 0 } else { who[place(q.into())] };
                if now != 0 && now != before { near.push(t) }
                before = now;
            }
            keep[i] = !near.iter().filter(|t| **t <= 0.0).chain([&0.0]).any(|a| near.iter().filter(|t| **t >= *a && **t <= a + room).count() >= most);
        }
        if keep.iter().all(|k| *k) {
            for q in &c.corners { who[place(*q)] = id }
            out.push(c);
            continue;
        }
        if c.ends.is_none() {
            // a loop is cut open where it loses its first piece
            let cut = keep.iter().position(|k| !k).unwrap_or(0);
            c.corners.pop();
            c.corners.rotate_left(cut);
            c.corners.push(c.corners[0]);
            c.strength.rotate_left(cut);
            keep.rotate_left(cut);
            outer.rotate_left(cut);
        }
        // no crumbs and no short holes
        let mut runs: Vec<[usize; 2]> = vec![];
        for i in (0..n).filter(|i| keep[*i]) {
            match runs.last_mut() { Some(r) if i - r[1] <= 2 * b.s => r[1] = i + 1, _ => runs.push([i, i + 1]) }
        }
        let ends = c.ends.unwrap_or([End::Free; 2]);
        for [i, j] in runs {
            if ((j - i) as f32) < room && !outer[i..j].iter().any(|o| *o) { continue }
            for q in &c.corners[i..=j] { who[place(*q)] = id }
            out.push(Chain { corners: c.corners[i..=j].to_vec(), strength: c.strength[i..j].to_vec(), ends: Some([if i == 0 { ends[0] } else { End::Free }, if j == n { ends[1] } else { End::Free }]) });
        }
    }
    out
}

/// A smooth line in pixels of the picture.
struct Stroke {
    points: Vec<Point>,
    lo: Vec2,
    hi: Vec2,
    /// which of two lines side by side stays
    weight: f32,
    /// do its ends lie in the open?
    open: [bool; 2],
}
impl Stroke {
    fn bounds(&mut self) {
        (self.lo, self.hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        for p in &self.points {
            self.lo = self.lo.min(p.p - p.r - 1.0);
            self.hi = self.hi.max(p.p + p.r + 1.0);
        }
    }
}
#[derive(Clone, Copy)]
struct Point {
    p: Vec2,
    /// half the width
    r: f32,
    color: Vec3,
}

/// Turns chains into strokes.
struct Pen<'a> {
    b: &'a Buffers<'a>,
    set: &'a LineSettings,
    /// 1 at 1080p
    scale: f32,
    /// half of the line width in picture pixels
    half: f32,
    seed: u32,
}
/// What the cracks along a chain know, summed up from its start so that averages are cheap.
#[derive(Clone, Copy, Default)]
struct Sum {
    strength: f32,
    /// share of outline
    outer: f32,
    width: f32,
    color: Vec3,
    /// into the surface that owns the line
    inward: Vec2,
}
impl Sum {
    fn plus(self, o: Sum) -> Sum {
        Sum { strength: self.strength + o.strength, outer: self.outer + o.outer, width: self.width + o.width, color: self.color + o.color, inward: self.inward + o.inward }
    }
    /// The average of what came after `from`.
    fn since(self, from: &Sum, count: usize) -> Sum {
        let k = 1.0 / count as f32;
        Sum { strength: (self.strength - from.strength) * k, outer: (self.outer - from.outer) * k, width: (self.width - from.width) * k, color: (self.color - from.color) * k, inward: (self.inward - from.inward) * k }
    }
}

impl<'a> Pen<'a> {
    fn new(b: &'a Buffers<'a>, set: &'a LineSettings, frame: f32) -> Self {
        let scale = scale(b.f.width as usize, b.f.height as usize);
        Pen { b, set, scale, half: set.thickness * 0.5 * scale, seed: (frame / set.wobble_step.max(1) as f32).floor() as i32 as u32 }
    }

    /// Width factor and colour of the surface that owns a crack: the nearer one. And the way into it.
    fn owner(&self, c: [i32; 2], n: [i32; 2]) -> Sum {
        let (b, f) = (self.b, self.b.f);
        // the two samples beside the crack and the way into each
        if (c[0] - n[0]).abs() + (c[1] - n[1]).abs() != 1 {
            return Sum::default();
        }
        let (p, q, inward) = if c[0] == n[0] {
            let y = c[1].min(n[1]);
            ([c[0] - 1, y], [c[0], y], vec2(-1.0, 0.0))
        } else {
            let x = c[0].min(n[0]);
            ([x, c[1] - 1], [x, c[1]], vec2(0.0, -1.0))
        };
        let index = |p: [i32; 2]| p[1] as usize * b.w + p[0] as usize;
        let (i, j) = (index(p), index(q));
        let (zi, zj) = (f.depth[i], f.depth[j]);
        let tie = (b.rules.step.x + b.rules.step.y * zi.min(zj)) * 0.5;
        let first = if (zi - zj).abs() < tie { (f.instance_id[i], f.material_id.get(i)) >= (f.instance_id[j], f.material_id.get(j)) } else { zi < zj };
        let (own, inward) = if first { (i, inward) } else { (j, -inward) };
        let z = f.depth[own];
        let mut s = Sum { width: 1.0, color: Vec3::new(self.set.color[0], self.set.color[1], self.set.color[2]), inward, ..Default::default() };
        if let Some(l) = f.line.get(own) {
            s.width = if l[3].is_finite() { l[3].clamp(0.0, 20.0) } else { 1.0 };
            s.color = Vec3::new(l[0], l[1], l[2]);
        }
        if self.set.distance_fade > 0.0 && z.is_finite() {
            s.width /= 1.0 + self.set.distance_fade * z.max(0.0) * 0.1;
        }
        // out of focus a line spreads until nothing is left of it
        let blur = (f.blur[0] - f.blur[1] / z.max(1e-4)).abs() / self.scale;
        if blur > 0.5 {
            s.width *= (1.6 - blur * 0.4).clamp(0.0, 1.0);
        }
        s
    }

    fn stroke(&self, c: &Chain) -> Option<Stroke> {
        let s = self.b.s as f32;
        let n = c.strength.len();
        let length = n as f32 / (s * self.scale);
        // width for a strength: half strength is almost a full line, and what is faint is thin
        let ink = |s: f32| smoothstep(0.06, 0.55, s);
        // crumbs: a few samples of a line that is not really there
        let mut fit = match c.ends {
            Some([End::Free, End::Free]) => smoothstep(7.0, 24.0, length),
            Some([End::Free, _] | [_, End::Free]) => smoothstep(4.0, 14.0, length),
            _ => 1.0,
        };
        if fit <= 0.0 {
            return None;
        }
        let path = smooth(c, (1.6 * self.scale).max(0.7) * s);
        if c.ends.is_none() {
            // around something tiny, thinner lines, so that it does not become a blot
            let mut area = 0.0;
            let mut round = 0.0;
            for p in path.windows(2) {
                area += p[0].0.perp_dot(p[1].0);
                round += p[0].0.distance(p[1].0);
            }
            let thick = area.abs() / round.max(1e-3) / s;
            fit = (thick * 0.55 / (2.0 * self.half)).min(1.0);
        }
        let mut sums = Vec::with_capacity(n + 1);
        let mut sum = Sum::default();
        sums.push(sum);
        let unit = |i: usize| (c.corners[i][0] - c.corners[i + 1][0]).abs() + (c.corners[i][1] - c.corners[i + 1][1]).abs() == 1;
        for (i, k) in c.strength.iter().enumerate() {
            // the added step from a loose end to the next line has no samples of its own
            let e = if unit(i) || n == 1 { i } else if i == 0 { 1 } else { i - 1 };
            let o = self.owner(c.corners[e], c.corners[e + 1]);
            sum = sum.plus(Sum { strength: (*k as f32 / INNER as f32).min(1.0), outer: (*k == OUTER) as u32 as f32, ..o });
            sums.push(sum);
        }
        // over this distance width and colour change along the line
        let reach = (6.0 * self.scale * s).max(2.0);
        let average = |at: f32, reach: f32| {
            let (a, b) = ((at - reach).max(0.0) as usize, ((at + reach).ceil() as usize).clamp(1, n));
            let a = a.min(b - 1);
            sums[b].since(&sums[a], b - a)
        };
        // free ends run out in a point
        let tip = (self.set.thickness * 9.0 * self.scale * s).min(n as f32 * 0.45).max(1.0);
        let taper = |at: f32| {
            let mut k = 1.0;
            if let Some(ends) = c.ends {
                for (e, d) in ends.iter().zip([at, n as f32 - at]) {
                    if *e == End::Free {
                        let t = (d / tip).clamp(0.0, 1.0);
                        k *= 0.12 + 0.88 * t * (2.0 - t);
                    }
                }
            }
            k
        };
        let (inner, pressure) = (self.set.inner.clamp(0.0, 4.0), self.set.pressure.clamp(0.0, 2.0));
        let wobble = self.set.wobble.max(0.0) * self.scale;
        let mut points: Vec<Point> = path.iter().map(|(p, at)| {
            let a = average(*at, reach);
            let mut p = *p / s;
            let mut r = self.half * a.width * ink(a.strength) * taper(*at) * fit;
            r *= inner + (1.0 - inner) * a.outer;
            if pressure > 0.0 {
                // heavier below and on the right, light from above and the left
                let away = -average(*at, reach * 2.5).inward.normalize_or_zero();
                r *= 1.0 + 0.45 * pressure * away.dot(vec2(0.45, 0.89));
            }
            if wobble > 0.0 {
                let q = p / self.scale;
                let d = |k: u32| noise(q / 47.0, self.seed.wrapping_mul(7).wrapping_add(k)) + 0.35 * noise(q / 13.0, self.seed.wrapping_mul(7).wrapping_add(k + 3));
                p += vec2(d(0), d(1)) * wobble;
                r *= (1.0 + d(2) * (wobble / self.scale).min(1.0) * 0.35).max(0.3);
            }
            Point { p, r, color: a.color }
        }).collect();
        let open = c.ends.map_or([false; 2], |e| e.map(|e| e == End::Free));
        whole(&mut points, self.half, self.scale);
        crumbs(&mut points, open, self.half, self.scale);
        if let Some(ends) = c.ends && points.len() > 1 {
            // lines that leave the picture must not end visibly at its border
            let far = self.half * 4.0 + 2.0;
            if ends[0] == End::Border {
                let d = (points[0].p - points[1].p).normalize_or_zero();
                points.insert(0, Point { p: points[0].p + d * far, ..points[0] });
            }
            if ends[1] == End::Border {
                let (a, b) = (points[points.len() - 1], points[points.len() - 2]);
                points.push(Point { p: a.p + (a.p - b.p).normalize_or_zero() * far, ..a });
            }
        }
        let all = sums[n].since(&sums[0], n);
        Some(Stroke { points, lo: Vec2::ZERO, hi: Vec2::ZERO, open, weight: length * (all.outer * 4.0 + all.strength) * all.width }).filter(|s| s.points.iter().any(|p| p.r > 0.01))
    }
}

/// The pieces of a stroke that can be seen: first and last point, length in pixels of a 1080p picture.
fn pieces(points: &[Point], half: f32, scale: f32) -> Vec<(usize, usize, f32)> {
    let mut out: Vec<(usize, usize, f32)> = vec![];
    let mut seen = false;
    for (i, p) in points.iter().enumerate() {
        let now = p.r > 0.15 * half;
        match out.last_mut().filter(|_| now && seen) {
            Some(l) => (l.1, l.2) = (i, l.2 + points[i - 1].p.distance(p.p) / scale),
            None if now => out.push((i, i, 0.0)),
            None => {}
        }
        seen = now;
    }
    out
}
/// A line that fades for a moment goes on.
fn whole(points: &mut [Point], half: f32, scale: f32) {
    let p = pieces(points, half, scale);
    for w in p.windows(2) {
        let ((_, a, la), (b, _, lb)) = (w[0], w[1]);
        let gap: f32 = points[a..=b].windows(2).map(|q| q[0].p.distance(q[1].p)).sum::<f32>() / scale;
        let k = (1.0 - smoothstep(6.0, 12.0, gap)) * smoothstep(12.0, 24.0, la.min(lb));
        let r = points[a.saturating_sub(2)].r.min(points[(b + 2).min(points.len() - 1)].r) * k;
        points[a..=b].iter_mut().for_each(|p| p.r = p.r.max(r));
    }
}
/// What is left between gaps is no line but dirt.
fn crumbs(points: &mut [Point], open: [bool; 2], half: f32, scale: f32) {
    let n = points.len();
    let p = pieces(points, half, scale);
    if p.first().is_some_and(|p| p.0 == 0 && p.1 + 1 == n) {
        return;
    }
    for (a, b, long) in p {
        // one that hangs on another line may be shorter
        let held = (a == 0 && !open[0]) || (b + 1 == n && !open[1]);
        let k = if held { smoothstep(3.0, 10.0, long) } else { smoothstep(10.0, 26.0, long) };
        if k < 1.0 {
            points[a..=b].iter_mut().for_each(|p| p.r *= k);
        }
    }
}

/// Where lines run side by side closer than a line's width (the two edges of thin cloth, tufts of hair), the
/// weaker ones give way: a drawing has one line there, not a grey patch.
fn thin_out(strokes: &mut [Stroke], w: usize, h: usize, half: f32, scale: f32) {
    // lines closer than the first distance become one, from the second on both are there
    let (one, two) = (1.2 * scale, 3.0 * scale);
    let cell = (two * 0.5).max(1.0);
    let (cw, ch) = ((w as f32 / cell) as i32 + 1, (h as f32 / cell) as i32 + 1);
    // a point of the first stroke in each cell: whose, place, direction
    let mut taken = vec![(0u32, Vec2::ZERO, Vec2::ZERO); (cw * ch) as usize];
    let at = |p: Vec2| (p / cell).floor().as_ivec2();
    let mut order: Vec<usize> = (0..strokes.len()).collect();
    order.sort_by(|a, b| strokes[*b].weight.total_cmp(&strokes[*a].weight).then(a.cmp(b)));
    let mut sum = vec![];
    for (rank, k) in order.into_iter().enumerate() {
        let id = rank as u32 + 1;
        let s = &mut strokes[k];
        let n = s.points.len();
        let along = |i: usize| (s.points[(i + 1).min(n - 1)].p - s.points[i.saturating_sub(1)].p).normalize_or_zero();
        sum.clear();
        sum.push(0.0);
        for i in 0..n {
            let (p, d) = (s.points[i].p, along(i));
            let c = at(p);
            let mut crowded = 0f32;
            for y in (c.y - 2).max(0)..=(c.y + 2).min(ch - 1) {
                for x in (c.x - 2).max(0)..=(c.x + 2).min(cw - 1) {
                    let (o, q, e) = taken[(y * cw + x) as usize];
                    if o != 0 && o != id {
                        let away = (p - q).perp_dot(e).abs();
                        if (p - q).dot(e).abs() < cell && away < two {
                            crowded = crowded.max((1.0 - smoothstep(one, two, away)) * smoothstep(0.6, 0.85, d.dot(e).abs()));
                        }
                    }
                }
            }
            sum.push(sum[i] + crowded);
        }
        for i in 0..n {
            let p = &s.points[i];
            let c = at(p.p);
            if p.r > 0.2 * scale && c.x >= 0 && c.y >= 0 && c.x < cw && c.y < ch {
                let t = &mut taken[(c.y * cw + c.x) as usize];
                if t.0 == 0 {
                    *t = (id, p.p, along(i));
                }
            }
        }
        if sum[n] > 0.0 {
            // give way softly
            for i in 0..n {
                let (a, b) = (i.saturating_sub(4), (i + 5).min(n));
                s.points[i].r *= 1.0 - smoothstep(0.2, 1.0, (sum[b] - sum[a]) / (b - a) as f32);
            }
            crumbs(&mut s.points, s.open, half, scale);
        }
    }
    strokes.iter_mut().for_each(Stroke::bounds);
}

/// The line that a staircase of cracks was sampled from: positions (in samples) at even distances, with
/// their place along the chain.
fn smooth(c: &Chain, spacing: f32) -> Vec<(Vec2, f32)> {
    let v = |c: [i32; 2]| vec2(c[0] as f32, c[1] as f32);
    let n = c.strength.len();
    // a loop starts at the beginning of a run
    let turn = |i: usize| {
        let (a, b, d) = (c.corners[(i + n - 1) % n], c.corners[i], c.corners[(i + 1) % n]);
        [b[0] - a[0], b[1] - a[1]] != [d[0] - b[0], d[1] - b[1]]
    };
    let first = if c.ends.is_none() { (0..n).find(|i| turn(*i)).unwrap_or(0) } else { 0 };
    let corner = |i: usize| c.corners[if c.ends.is_none() { (i + first) % n } else { i }];
    // straight runs: start and length
    let mut runs: Vec<(usize, usize)> = vec![];
    let mut heading = [0, 0];
    for i in 0..n {
        let (a, b) = (corner(i), corner(i + 1));
        let d = [b[0] - a[0], b[1] - a[1]];
        if d == heading {
            runs.last_mut().unwrap().1 += 1;
        } else {
            runs.push((i, 1));
            heading = d;
        }
    }
    // the middles of the runs, and the corners between two long ones; `true` = keep this point
    let mut knots: Vec<(Vec2, f32, bool)> = vec![];
    let long = |a: usize, b: usize| a.min(b) >= 3;
    let closed = c.ends.is_none();
    if !closed {
        knots.push((v(corner(0)), 0.0, true));
    }
    for (k, (start, len)) in runs.iter().enumerate() {
        let last = if k > 0 { Some(runs[k - 1].1) } else if closed { Some(runs[runs.len() - 1].1) } else { None };
        if last.is_some_and(|l| long(l, *len)) {
            knots.push((v(corner(*start)), *start as f32, true));
        }
        knots.push(((v(corner(*start)) + v(corner(start + len))) * 0.5, *start as f32 + *len as f32 * 0.5, false));
    }
    if closed {
        let k = knots[0];
        knots.push((k.0, k.1 + n as f32, k.2));
    } else {
        knots.push((v(corner(n)), n as f32, true));
    }
    // even spacing between kept points
    let mut out: Vec<(Vec2, f32, bool)> = vec![knots[0]];
    let mut from = 0;
    while from + 1 < knots.len() {
        let to = (from + 1..knots.len()).find(|i| knots[*i].2).unwrap_or(knots.len() - 1);
        let total: f32 = knots[from..=to].windows(2).map(|k| k[0].0.distance(k[1].0)).sum();
        let pieces = (total / spacing).round().max(1.0) as usize;
        let (mut k, mut done) = (from, 0.0);
        for i in 1..pieces {
            let want = total * i as f32 / pieces as f32;
            while k + 2 <= to && done + knots[k].0.distance(knots[k + 1].0) < want {
                done += knots[k].0.distance(knots[k + 1].0);
                k += 1;
            }
            let t = ((want - done) / knots[k].0.distance(knots[k + 1].0).max(1e-6)).min(1.0);
            out.push((knots[k].0.lerp(knots[k + 1].0, t), knots[k].1 + (knots[k + 1].1 - knots[k].1) * t, false));
        }
        out.push(knots[to]);
        from = to;
    }
    // take out the last small steps, but leave corners alone
    let m = out.len();
    for _ in 0..2 {
        let old = out.clone();
        for i in 0..m {
            if old[i].2 || !closed && (i == 0 || i == m - 1) {
                continue;
            }
            let (a, b) = (old[if i == 0 { m - 2 } else { i - 1 }].0, old[if i == m - 1 { 1 } else { i + 1 }].0);
            out[i].0 = old[i].0 * 0.5 + (a + b) * 0.25;
        }
    }
    let wrap = |at: f32| if closed { (at + first as f32) % n as f32 } else { at };
    out.into_iter().map(|(p, at, _)| (p, wrap(at))).collect()
}

/// Smooth noise, -1..1.
fn noise(p: Vec2, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let at = |x: f32, y: f32| {
        let mut h = (i.x + x) as i32 as u32;
        h = (h.wrapping_mul(0x9E37_79B1) ^ ((i.y + y) as i32 as u32)).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
        (h ^ h >> 15) as f32 * (2.0 / u32::MAX as f32) - 1.0
    };
    lerp(lerp(at(0.0, 0.0), at(1.0, 0.0), f.x), lerp(at(0.0, 1.0), at(1.0, 1.0), f.x), f.y)
}

fn paint(strokes: &[Stroke], w: usize, h: usize, opacity: f32) -> Vec<u32> {
    if strokes.is_empty() {
        return vec![];
    }
    const BAND: usize = 16;
    // short pieces with their boxes, so that a band finds what it needs quickly
    struct Piece<'a> {
        points: &'a [Point],
        lo: Vec2,
        hi: Vec2,
    }
    let pieces: Vec<Piece> = strokes.par_iter().with_min_len(64).flat_map_iter(|s| {
        s.points.chunks(24).enumerate().map(|(i, c)| {
            let points = &s.points[i * 24..(i * 24 + c.len() + 1).min(s.points.len())];
            if s.points.len() <= 24 {
                return Piece { points, lo: s.lo, hi: s.hi };
            }
            let (lo, hi) = points.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(p.p - p.r - 1.0), b.max(p.p + p.r + 1.0)));
            Piece { points, lo, hi }
        })
    }).collect();
    let mut out = vec![0u32; w * h];
    out.par_chunks_mut(w * BAND).enumerate().for_each_init(|| vec![(0f32, Vec3::ZERO, 0f32); w * BAND], |cover, (b, rows)| {
        let (top, bottom) = ((b * BAND) as f32, (b * BAND + rows.len() / w) as f32);
        let mut touched = (w, 0);
        for piece in &pieces {
            if piece.hi.y <= top || piece.lo.y >= bottom || piece.hi.x <= 0.0 || piece.lo.x >= w as f32 {
                continue;
            }
            for s in piece.points.windows(2) {
                let (a, b) = (s[0], s[1]);
                let r = a.r.max(b.r) + 0.5;
                let y0 = (a.p.y.min(b.p.y) - r - 0.5).ceil().max(top);
                let y1 = (a.p.y.max(b.p.y) + r - 0.5).floor().min(bottom - 1.0);
                let x0 = (a.p.x.min(b.p.x) - r - 0.5).ceil().max(0.0);
                let x1 = (a.p.x.max(b.p.x) + r - 0.5).floor().min(w as f32 - 1.0);
                if y0 > y1 || x0 > x1 {
                    continue;
                }
                let (x0, x1) = (x0 as usize, x1 as usize);
                touched = (touched.0.min(x0), touched.1.max(x1 + 1));
                let d = b.p - a.p;
                let k = 1.0 / d.length_squared().max(1e-9);
                for y in y0 as usize..=y1 as usize {
                    let row = &mut cover[(y - top as usize) * w..][..w];
                    for (x, o) in row[x0..=x1].iter_mut().enumerate() {
                        let p = vec2((x0 + x) as f32 + 0.5, y as f32 + 0.5) - a.p;
                        let t = (p.dot(d) * k).clamp(0.0, 1.0);
                        let away = p.distance(d * t);
                        let r = a.r + (b.r - a.r) * t;
                        // how much of a pixel-wide window lies inside the line
                        let c = (away + 0.5).min(r) - (away - 0.5).max(-r);
                        if c > 0.0 {
                            o.0 = o.0.max(c);
                            let c = c * c;
                            o.1 += a.color.lerp(b.color, t) * c;
                            o.2 += c;
                        }
                    }
                }
            }
        }
        let (x0, x1) = touched;
        if x0 >= x1 {
            return;
        }
        for (o, c) in rows.chunks_mut(w).zip(cover.chunks_mut(w)) {
            for (o, c) in o[x0..x1].iter_mut().zip(&mut c[x0..x1]) {
                if c.0 > 0.002 {
                    let k = (c.1 / c.2).clamp(Vec3::ZERO, Vec3::ONE).to_array().map(|v| (v.sqrt() * 255.0 + 0.5) as u8);
                    *o = u32::from_le_bytes([k[0], k[1], k[2], (c.0.min(1.0) * opacity * 255.0 + 0.5) as u8]);
                }
                *c = (0.0, Vec3::ZERO, 0.0);
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::{super::testing::*, *};
    fn inked(f: &Frame, edit: impl FnOnce(&mut Scene)) -> Vec<f32> {
        let mut s = Scene::default();
        s.line.mode = LineMode::On;
        edit(&mut s);
        let v = draw(f, &s, 1.0);
        if v.is_empty() { vec![0.0; (f.width * f.height) as usize] } else { v.iter().map(|c| (c >> 24) as f32 / 255.0).collect() }
    }

    /// A flat thing in front of a wall; `inside` in pixels of the picture.
    fn cutout(w: u32, h: u32, s: u32, inside: impl Fn(f32, f32) -> bool) -> Frame {
        let id = (0..w * s * h * s).map(|i| inside((i % (w * s)) as f32 / s as f32 + 0.5 / s as f32, (i / (w * s)) as f32 / s as f32 + 0.5 / s as f32) as u32 + 1);
        let id: Vec<u32> = id.collect();
        Frame { width: w, height: h, aux_scale: s, depth: id.iter().map(|i| 6.0 - *i as f32).collect(), instance_id: id, color: vec![[1.0; 4]; (w * h) as usize], ..Default::default() }
    }

    /// Stripes on a square: 3 pixels wide on the left, 20 on the right. (Upper half of the number: the material.)
    #[test]
    fn crowded_lines_are_left_out_and_outlines_stay() {
        let (w, h) = (640, 360);
        for s in [1, 2] {
            let mut f = cutout(w, h, s, |x, y| (100.0..500.0).contains(&x) && (80.0..280.0).contains(&y));
            f.material_id = (0..w * s * h * s).map(|i| { let x = (i % (w * s)) / s; (if x < 300 { x / 3 } else { 100 + (x - 300) / 20 }) << 16 }).collect();
            let mut scene = Scene::default();
            scene.line.mode = LineMode::On;
            scene.line.thickness = 3.0;
            let ink = |v: Vec<u32>| -> Vec<f32> { v.iter().map(|c| (c >> 24) as f32 / 255.0).collect() };
            let all = ink(draw(&f, &scene, 1.0));
            let some = ink(draw_some(&f, &scene, 1.0, Some((2, 8.0))));
            let share = |v: &[f32], x: std::ops::Range<u32>, y: u32| x.clone().map(|x| v[(y * w + x) as usize]).sum::<f32>();
            for y in [120, 180, 240] {
                // half a pixel of ink a line, inner ones are thin: 60 lines become at most a line for every 4 pixels, and not nothing
                let (before, after) = (share(&all, 110..290, y), share(&some, 110..290, y));
                assert!(before > 30.0 && before > after + 5.0 && (15.0..46.0).contains(&after), "{s} samples, row {y}: {before} {after}");
                assert_eq!(share(&all, 320..490, y), share(&some, 320..490, y), "wide stripes");
            }
            // left, right and upper border
            for (x, y) in [(100, 180), (500, 180), (200, 80), (400, 80)] {
                let at = |v: &[f32]| (x - 2..x + 2).flat_map(|x| (y - 2..y + 2).map(move |y| (x, y))).map(|(x, y)| v[(y * w + x) as usize]).fold(0.0, f32::max);
                assert!(at(&some) > 0.35 && at(&some) >= at(&all) - 0.1, "{s} samples: outline at {x} {y}: {} {}", at(&all), at(&some));
            }
        }
    }

    /// The quick test must not lose anything.
    #[test]
    fn calm_places_have_no_lines() {
        let f = shoot(&cast(0.0), &cast_camera(), 960, 540, 2, Some(SKY));
        for angle in [0.3, 1.05, 2.5] {
            let set = LineSettings { crease_angle: angle, ..Default::default() };
            let b = Buffers::new(&f, &set).unwrap();
            let (mut calm, mut all) = (0, 0);
            for y in 0..b.h {
                for x in (0..b.w - CALM + 1).step_by(CALM) {
                    all += 1;
                    if b.calm(x, y) {
                        calm += 1;
                        for i in y * b.w + x..y * b.w + x + CALM {
                            assert_eq!(b.edge(i, 1, true, true), 0, "{x} {y}");
                            assert!(y + 1 == b.h || b.edge(i, b.w, y > 0, y + 2 < b.h) == 0, "{x} {y}");
                        }
                    }
                }
            }
            println!("angle {angle}: {calm} of {all} calm");
            assert!(calm * 2 > all);
        }
    }

    /// Ink area / length of the edge = width.
    #[test]
    fn width_is_right_to_a_fraction_of_a_pixel() {
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
            let k = w as f32 / 1920.0;
            for samples in [1, 2] {
                for thickness in [1.0, 2.0, 3.3, 7.0] {
                    let (cx, cy, r) = (w as f32 * 0.5 + 0.3, h as f32 * 0.5 - 0.2, h as f32 * 0.4);
                    let ring = inked(&cutout(w, h, samples, |x, y| (x - cx).hypot(y - cy) < r), |s| { s.line.thickness = thickness; s.line.pressure = 0.0; });
                    let width = ring.iter().sum::<f32>() / (std::f32::consts::TAU * r);
                    assert!((width - thickness * k).abs() < 0.03 + 0.01 * thickness * k, "{w}x{h}, {samples} samples: {thickness} px became {width}, should be {}", thickness * k);
                    // the ink is where the edge is
                    let mut off = 0f32;
                    for (i, a) in ring.iter().enumerate().filter(|(_, a)| **a > 0.02) {
                        let d = ((i as u32 % w) as f32 + 0.5 - cx).hypot((i as u32 / w) as f32 + 0.5 - cy) - r;
                        off = off.max((d.abs() - thickness * k * 0.5 - 0.5) * a);
                    }
                    assert!(off < 0.35, "{w}x{h}, {samples} samples, {thickness} px: ink {off} px beside the edge");
                }
            }
        }
    }
    /// Along a slanted edge the line must not show steps: the middle of the ink stays on the edge.
    #[test]
    fn slanted_edges_are_straight() {
        for angle in [0.01f32, 0.07, 0.4, 0.785, 1.2, 1.55] {
            let (s, c) = angle.sin_cos();
            let d = move |x: f32, y: f32| (x - 200.4) * s - (y - 150.7) * c;
            let ink = inked(&cutout(400, 300, 2, |x, y| d(x, y) > 0.0), |s| s.line.thickness = 9.0);
            let (mut worst, mut sum) = (0f32, vec![(0f32, 0f32); 200]);
            for (i, a) in ink.iter().enumerate() {
                let (x, y) = ((i % 400) as f32 + 0.5, (i / 400) as f32 + 0.5);
                let along = (x - 200.4) * c + (y - 150.7) * s + 100.0;
                if (0.0..200.0).contains(&along) {
                    sum[along as usize].0 += a * d(x, y);
                    sum[along as usize].1 += a;
                }
            }
            // one pixel along the line holds too few samples to tell where its middle is
            for near in sum.windows(5) {
                let (m, a) = near.iter().fold((0.0, 0.0), |s, v| (s.0 + v.0, s.1 + v.1));
                worst = worst.max((m / a).abs());
            }
            println!("angle {angle}: {worst:.3} px off");
            assert!(worst < 0.1, "angle {angle}: {worst} px off");
        }
    }
    #[test]
    fn flat_and_grazing_surfaces_stay_clean() {
        // the floor alone, from low above it: only the horizon, and only when silhouettes are on
        let floor: Vec<Item> = cast(0.0).into_iter().take(1).collect();
        for lens in [18.0, 50.0, 200.0] {
            let f = shoot(&floor, &camera(vec3(0.3, -5.0, 0.35), vec3(0.0, 0.0, 0.2), lens), 640, 360, 2, None);
            assert!(inked(&f, |s| s.line.silhouette = false).iter().all(|a| *a == 0.0), "lens {lens}");
        }
        // a smooth ball and a smooth monkey: no lines inside the ball
        let f = shoot(&[Item { mesh: shape("uv_sphere"), at: Affine3A::IDENTITY, instance: 0, material: 0, color: [1.0; 3], line: [0.0, 0.0, 0.0, 1.0] }], &camera(vec3(0.0, -6.0, 1.0), Vec3::ZERO, 50.0), 640, 360, 2, None);
        assert!(inked(&f, |s| s.line.silhouette = false).iter().all(|a| *a == 0.0));
    }
    #[test]
    fn odd_buffers_do_no_harm() {
        let mut f = cutout(40, 30, 2, |x, _| x > 20.0);
        assert!(inked(&f, |_| {}).iter().sum::<f32>() > 0.5);
        f.material_id = vec![1; 7];
        f.normal = vec![[f32::NAN; 3]; f.depth.len()];
        f.line = vec![[f32::NAN; 4]; f.depth.len()];
        f.depth.iter_mut().step_by(3).for_each(|z| *z = f32::NAN);
        inked(&f, |s| { s.line.wobble = 3.0; s.line.color_from_surface = 1.0; s.line.distance_fade = 1.0; });
        f.depth.pop();
        assert!(inked(&f, |_| {}).iter().all(|a| *a == 0.0));
        assert!(inked(&Frame::default(), |_| {}).is_empty());
        for (w, h) in [(1, 1), (3, 2000), (2000, 1)] {
            inked(&cutout(w, h, 2, |x, y| x + y > 1.0), |_| {});
        }
        // every sample another thing
        inked(&Frame { instance_id: (0..80 * 60).map(|i| i * 7919 % 13).collect(), ..cutout(40, 30, 2, |_, _| true) }, |_| {});
    }

    /// Slowly moving limbs and a turning head: no line may pop in or out from one frame to the next.
    #[test]
    fn lines_do_not_pop() {
        let (w, h) = (1280usize, 720usize);
        let frames: Vec<Vec<f32>> = (0..12).map(|i| inked(&shoot(&cast(0.8 + i as f32 * 0.008), &cast_camera(), w as u32, h as u32, 2, Some(SKY)), |_| {})).collect();
        // ink in blocks of 16 pixels; a line that moves on takes its ink to the block beside
        let blocks: Vec<Vec<f32>> = frames.iter().map(|f| {
            let mut b = vec![0f32; w / 16 * (h / 16)];
            f.iter().enumerate().for_each(|(i, v)| b[i / w / 16 * (w / 16) + i % w / 16] += v);
            b
        }).collect();
        let (bw, bh) = (w / 16, h / 16);
        let mut pops = vec![];
        for (t, b) in blocks.windows(2).enumerate() {
            for y in 1..bh - 1 {
                for x in 1..bw - 1 {
                    let near = |b: &[f32]| -> f32 { (0..9).map(|k| b[(y + k / 3 - 1) * bw + x + k % 3 - 1]).sum() };
                    let change = near(&b[1]) - near(&b[0]);
                    pops.push((change.abs(), change, t, x * 16, y * 16));
                }
            }
        }
        pops.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("largest changes of ink within 48 pixels: {:.1?}", &pops[..12]);
        if let Some(p) = pops.first() {
            let show = |t: usize| image::RgbaImage::from_fn(w as u32, h as u32, |x, y| { let v = 255 - (frames[t][y as usize * w + x as usize] * 255.0) as u8; image::Rgba([v, v, v, 255]) });
            let (x, y) = ((p.3 as u32).saturating_sub(24).min(w as u32 - 64), (p.4 as u32).saturating_sub(24).min(h as u32 - 64));
            save("pop.png", &sheet(&[zoom(&show(p.2), x, y, 64, 64, 8), zoom(&show(p.2 + 1), x, y, 64, 64, 8)], 2));
        }
        assert!(pops[0].0 < 20.0);
    }

    #[test]
    #[ignore = "speed, run with --release"]
    fn stages() {
        let f = shoot(&cast(0.0), &cast_camera(), 1920, 1080, 2, Some(SKY));
        let set = LineSettings::default();
        let b = Buffers::new(&f, &set).unwrap();
        println!("net {}", measure(20, || (), |_| { std::hint::black_box(b.net()); }));
        println!("trace {}", measure(20, || b.net(), |mut n| { std::hint::black_box(trace(&mut n, b.w, b.h)); }));
        let chains = trace(&mut b.net(), b.w, b.h);
        let pen = Pen::new(&b, &set, 1.0);
        let strokes: Vec<Stroke> = chains.iter().flat_map(|c| pen.stroke(c)).collect();
        println!("{} chains, {} points", chains.len(), strokes.iter().map(|s| s.points.len()).sum::<usize>());
        println!("strokes {}", measure(20, || (), |_| { std::hint::black_box(chains.par_iter().with_min_len(16).flat_map_iter(|c| pen.stroke(c)).collect::<Vec<Stroke>>()); }));
        println!("paint {}", measure(20, || (), |_| { std::hint::black_box(paint(&strokes, 1920, 1080, 1.0)); }));
    }

    /// Lines must follow a slow pan without flashing.
    #[test]
    fn steady_in_motion() {
        let (w, h) = (1280, 720);
        let frames: Vec<Vec<f32>> = (0..8).map(|i| {
            let d = i as f32 * 0.0011;
            let cam = camera(vec3(0.1 + d, -4.6, 1.25 + d * 0.6), vec3(0.15 + d, 0.0, 0.9 + d * 0.6), 50.0);
            // lines thinner than a pixel swing more: judge full ones
            inked(&shoot(&cast(0.0), &cam, w, h, 2, Some(SKY)), |s| { s.line.inner = 1.0; s.line.pressure = 0.0; })
        }).collect();
        let ink: Vec<f32> = frames.iter().map(|f| f.iter().sum()).collect();
        let (mut flash, mut change) = (0, 0.0);
        for t in frames.windows(3) {
            for i in 0..t[0].len() {
                let (a, b, c) = (t[0][i], t[1][i], t[2][i]);
                flash += ((b - a).abs() > 0.4 && (b - c).abs() > 0.4 && (b > a) == (b > c)) as u32;
            }
        }
        for v in ink.windows(2) {
            change += (v[1] - v[0]).abs() / v[0];
        }
        let rate = flash as f32 / ink.iter().sum::<f32>();
        println!("flashing pixels {:.4} % of the ink; amount of ink changes {:.2} % per frame", rate * 100.0, change / 7.0 * 100.0);
        assert!(rate < 0.004 && change / 7.0 < 0.01);
    }
}
