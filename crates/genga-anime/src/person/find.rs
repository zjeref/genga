use super::{Soup, View};
use image::RgbaImage;
use genga_core::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// An eye in the front view, places as (x, z) in metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Eye {
    /// corner at the nose, corner at the temple
    pub inner: Vec2,
    pub outer: Vec2,
    /// how far the lids stand above and below the line between the corners
    pub up: f32,
    pub low: f32,
    /// -1 .. 1: the highest place of each lid is nearer to the nose or to the temple
    pub up_lean: f32,
    pub low_lean: f32,
    pub iris: Vec2,
    pub radius: f32,
}
/// Where eyes and mouth are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Features {
    /// the left eye of the figure (+X) first
    pub eyes: [Eye; 2],
    /// the line between the lips, from its right corner (-X) to its left one
    pub mouth: Vec<Vec2>,
    /// typical skin: L, a, b
    pub skin: Vec3,
}

impl Eye {
    pub fn width(&self) -> f32 {
        self.inner.distance(self.outer)
    }
    pub fn center(&self) -> Vec2 {
        (self.inner + self.outer) * 0.5
    }
    /// Along the line between the corners 0..1, and above it in metres.
    pub fn local(&self, p: Vec2) -> Vec2 {
        let d = self.outer - self.inner;
        let mut n = d.perp();
        if n.y < 0.0 {
            n = -n;
        }
        vec2((p - self.inner).dot(d) / d.length_squared(), (p - self.inner).dot(n) / d.length())
    }
    pub fn place(&self, q: Vec2) -> Vec2 {
        let d = self.outer - self.inner;
        let mut n = d.perp().normalize();
        if n.y < 0.0 {
            n = -n;
        }
        self.inner + d * q.x + n * q.y
    }
    fn arc(t: f32, lean: f32) -> f32 {
        if t <= 0.0 || t >= 1.0 {
            return 0.0;
        }
        // moves the top along the line
        let t = t.powf((lean * 0.7).exp());
        (4.0 * t * (1.0 - t)).powf(0.72)
    }
    /// The edges of the lids above the line between the corners.
    pub fn upper(&self, t: f32) -> f32 {
        self.up * Self::arc(t, self.up_lean)
    }
    pub fn lower(&self, t: f32) -> f32 {
        -self.low * Self::arc(t, self.low_lean)
    }
    /// Below 0 inside of the opening, else about how far outside.
    pub fn outside(&self, p: Vec2) -> f32 {
        let q = self.local(p);
        if q.x <= 0.0 || q.x >= 1.0 {
            return q.y.abs().max((q.x - q.x.clamp(0.0, 1.0)).abs() * self.width()).max(1e-6);
        }
        (q.y - self.upper(q.x)).max(self.lower(q.x) - q.y)
    }
}

/// Connected pieces of a mask, as lists of pixels.
pub(super) fn pieces(m: &[bool], w: usize) -> Vec<Vec<usize>> {
    let mut left = m.to_vec();
    let mut out = vec![];
    for s in 0..m.len() {
        if !left[s] {
            continue;
        }
        left[s] = false;
        let (mut list, mut k) = (vec![s], 0);
        while k < list.len() {
            let i = list[k];
            k += 1;
            let near = [(i % w > 0).then(|| i - 1), (i % w + 1 < w).then(|| i + 1), i.checked_sub(w), Some(i + w).filter(|n| *n < m.len())];
            for n in near.into_iter().flatten().filter(|n| m[*n]).collect::<Vec<_>>() {
                if std::mem::take(&mut left[n]) {
                    list.push(n);
                }
            }
        }
        out.push(list);
    }
    out
}
#[derive(Clone, Copy)]
struct Area {
    lo: [f32; 2],
    hi: [f32; 2],
    n: usize,
}
impl Area {
    fn of(list: &[usize], w: usize) -> Area {
        let mut a = Area { lo: [f32::MAX; 2], hi: [0.0; 2], n: list.len() };
        for i in list {
            let p = [(i % w) as f32, (i / w) as f32];
            (0..2).for_each(|k| { a.lo[k] = a.lo[k].min(p[k]); a.hi[k] = a.hi[k].max(p[k]) });
        }
        a
    }
    fn join(self, o: Area) -> Area {
        Area { lo: [0, 1].map(|k| self.lo[k].min(o.lo[k])), hi: [0, 1].map(|k| self.hi[k].max(o.hi[k])), n: self.n + o.n }
    }
    fn mid(&self) -> Vec2 {
        vec2(self.lo[0] + self.hi[0], self.lo[1] + self.hi[1]) * 0.5
    }
    fn size(&self) -> Vec2 {
        vec2(self.hi[0] - self.lo[0] + 1.0, self.hi[1] - self.lo[1] + 1.0)
    }
}

/// Where the head ends below the crown in the column `x`, and how wide it is above that, in pixels: from the chin the
/// surface jumps back to the neck, by most of the way between two eyes that are `apart`. None when it does not: a head
/// from behind, or one that is wrapped up.
fn chin(v: &View, face: &[bool], crown: usize, x: usize, apart: f32) -> Option<(usize, f32)> {
    let (mut wide, mut near, mut last) = (0.0f32, f32::INFINITY, 0.0);
    let col = x.saturating_sub(2)..(x + 3).min(v.w);
    for y in crown..v.h {
        let row = &v.y[y * v.w..(y + 1) * v.w];
        let (Some(l), Some(r)) = (row.iter().position(|d| d.is_finite()), row.iter().rposition(|d| d.is_finite())) else {
            if near.is_finite() { return Some((y, wide)) } else { continue }
        };
        let d = row[col.clone()].iter().copied().fold(f32::INFINITY, f32::min);
        // long ears make a head wide
        if near.is_finite() && (d - near) / v.px > (0.85 * apart).clamp(0.10 * wide, 0.30 * wide) {
            return Some((y, wide));
        }
        last = (r - l + 1) as f32;
        wide = wide.max(last);
        if col.clone().filter(|x| face[y * v.w + x]).count() >= 3 {
            near = near.min(d);
        }
    }
    // a head without a neck closes below
    (near.is_finite() && last < 0.25 * wide).then_some((v.h, wide))
}

/// The same for a chin that a beard or a scarf hides: a little below the last skin under the eyes, which are at `y`. None
/// when the skin goes on further down than a face does.
fn beard(v: &View, face: &[bool], crown: usize, x: usize, y: usize, apart: f32) -> Option<(usize, f32)> {
    let skin = (y..v.h).rev().find(|y| (x.saturating_sub(2)..(x + 3).min(v.w)).filter(|x| face[y * v.w + x]).count() >= 3).filter(|s| ((s - y) as f32) < 1.2 * apart)?;
    let wide = (crown..=y).filter_map(|y| { let row = &v.y[y * v.w..(y + 1) * v.w]; Some(row.iter().rposition(|d| d.is_finite())? - row.iter().position(|d| d.is_finite())? + 1) }).max()?;
    Some((((skin as f32 + 0.4 * apart) as usize).min(v.h), wide as f32))
}

/// The row where a head without a face that is known ends: the first deep step back below its middle.
pub(super) fn below(v: &View) -> Option<usize> {
    let on: Vec<bool> = v.y.iter().map(|y| y.is_finite()).collect();
    let crown = v.y.chunks(v.w).position(|r| r.iter().filter(|y| y.is_finite()).count() >= 3)?;
    chin(v, &on, crown, v.w / 2, 0.30 * v.w as f32).map(|c| c.0).filter(|y| (crown + (v.h - crown) * 35 / 100..v.h * 95 / 100).contains(y))
}

/// Finds eyes and mouth by their colours: the white of two eyes at the same height with something dark beside
/// it and skin below, in the middle of the head; the longest dark line below the nose. An error when no pair is sure.
/// The skin is that of a human or, when there is no face in it, whatever colour the middle of the head has.
pub fn find(v: &View) -> Result<Features> {
    search(v, None).or_else(|e| tone(v).and_then(|t| search(v, Some(t)).ok()).ok_or(e))
}
/// The same with several heights where the head may begin: the first one where a face is found.
pub fn find_from(s: &Soup, pic: &RgbaImage, from: &[f32]) -> Result<(f32, Features)> {
    let mut why = None;
    for from in from {
        match find(&View::new(s, pic, *from, 700)) {
            Ok(f) => return Ok((*from, f)),
            Err(e) => why = why.or(Some(e)),
        }
    }
    Err(why.unwrap_or_else(|| Error::invalid("no height given where the head begins")))
}
/// The colour in the middle of a head, when it has one: green, blue or red skin, a coloured coat.
pub(super) fn tone(v: &View) -> Option<Vec3> {
    let (x, y) = (v.w * 35 / 100..v.w * 65 / 100, v.h * 40 / 100..v.h * 70 / 100);
    let mut all: Vec<Vec3> = y.flat_map(|y| x.clone().map(move |x| y * v.w + x)).filter(|i| v.y[*i].is_finite()).map(|i| v.lab[i]).collect();
    let mut mid = |k: usize| { all.sort_unstable_by(|a, b| a[k].total_cmp(&b[k])); all.get(all.len() / 2).map(|c| c[k]) };
    let t = vec3(mid(0)?, mid(1)?, mid(2)?);
    (vec2(t.y, t.z).length() > 12.0).then_some(t)
}
/// Whether a colour is this skin, in light or in shadow.
pub(super) fn is_tone(c: Vec3, tone: Vec3) -> bool {
    let (a, b) = (vec2(c.y, c.z), vec2(tone.y, tone.z));
    c.x > 0.35 * tone.x && a.length() > 0.45 * b.length() && a.angle_to(b).abs() < 0.45
}
/// Coloured skin in a pale light: hardly any colour, but the same hue. Not the white of an eye.
fn is_pale(c: Vec3, tone: Vec3, share: f32, turn: f32) -> bool {
    let (a, b) = (vec2(c.y, c.z), vec2(tone.y, tone.z));
    a.length() > share * b.length() && a.angle_to(b).abs() < turn
}
fn search(v: &View, tone: Option<Vec3>) -> Result<Features> {
    let n = v.w * v.h;
    let on: Vec<bool> = v.y.iter().map(|y| y.is_finite()).collect();
    let chroma = |c: Vec3| vec2(c.y, c.z).length();
    // skin: the largest warm and light piece
    let warm: Vec<bool> = (0..n).map(|i| { let c = v.lab[i]; on[i] && tone.map_or(c.x > 28.0 && (9.0..58.0).contains(&chroma(c)) && c.y > 3.0 && c.z > 1.0, |t| is_tone(c, t)) }).collect();
    let most = pieces(&warm, v.w).into_iter().max_by_key(|p| p.len()).filter(|p| p.len() > n / 100).ok_or_else(|| Error::not_found("face", "skin", ["a head that looks to -Y, with human skin"]))?;
    let mut face = vec![false; n];
    most.iter().for_each(|i| face[*i] = true);
    let median = |f: &dyn Fn(Vec3) -> f32| { let mut a: Vec<f32> = most.iter().map(|i| f(v.lab[*i])).collect(); a.sort_unstable_by(f32::total_cmp); a[a.len() * 6 / 10] };
    let skin = vec3(median(&|c| c.x), median(&|c| c.y), median(&|c| c.z));
    let is_white = |c: Vec3| chroma(c) < chroma(skin) * 0.58 && c.x > skin.x * 0.70 && !(tone.is_some() && is_pale(c, skin, 0.45, 0.35));
    let is_dark = |c: Vec3| c.x < skin.x * 0.66;
    // a creature has large round eyes, and shadows as dark as an iris beside its nose
    let part = if tone.is_some() { 1.0 } else { 1.6 };
    let white: Vec<bool> = (0..n).map(|i| on[i] && is_white(v.lab[i])).collect();
    let mut spots: Vec<Area> = pieces(&white, v.w).iter().filter(|p| p.len() > 40).map(|p| Area::of(p, v.w)).filter(|a| a.size().max_element() < 0.35 * v.w as f32).collect();
    // the iris parts the white of an eye
    let dark_share = |lo: Vec2, hi: Vec2| {
        let (mut d, mut all) = (0, 0);
        for y in lo.y.max(0.0) as usize..=(hi.y.max(0.0) as usize).min(v.h - 1) {
            for x in lo.x.max(0.0) as usize..=(hi.x.max(0.0) as usize).min(v.w - 1) {
                all += 1;
                d += (on[y * v.w + x] && is_dark(v.lab[y * v.w + x])) as usize;
            }
        }
        d as f32 / all.max(1) as f32
    };
    'again: loop {
        for i in 0..spots.len() {
            for j in 0..spots.len() {
                let (a, b) = (spots[i], spots[j]);
                let gap = b.lo[0] - a.hi[0];
                let tall = a.size().y.max(b.size().y);
                let beside = i != j && gap > -2.0 && gap < part * tall && (a.mid().y - b.mid().y).abs() < 0.6 * tall && dark_share(vec2(a.hi[0], a.lo[1].min(b.lo[1])), vec2(b.lo[0], a.hi[1].max(b.hi[1]))) > 0.25;
                // a light that is mirrored in the iris lies between the parts of the white
                let within = i != j && (0..2).all(|k| (a.lo[k]..=a.hi[k]).contains(&b.mid()[k]));
                if within || beside {
                    spots[i] = a.join(b);
                    spots.remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    let skin_share = |lo: Vec2, hi: Vec2| {
        let (mut d, mut all) = (0, 0);
        for y in (lo.y.max(0.0) as usize..=(hi.y.max(0.0) as usize).min(v.h - 1)).step_by(3) {
            for x in (lo.x.max(0.0) as usize..=(hi.x.max(0.0) as usize).min(v.w - 1)).step_by(3) {
                all += 1;
                d += (on[y * v.w + x] && (v.lab[y * v.w + x] - skin).abs().dot(vec3(0.5, 1.0, 1.0)) < 24.0) as usize;
            }
        }
        d as f32 / all.max(1) as f32
    };
    let crown = (0..v.h).find(|y| on[y * v.w..(y + 1) * v.w].iter().filter(|p| **p).count() >= 3).unwrap_or(0);
    let mut fits: Vec<(f32, Area, Area)> = vec![];
    for a in &spots {
        for b in &spots {
            let d = b.mid() - a.mid();
            let big = a.n.max(b.n) as f32;
            if d.x < 0.10 * v.w as f32 || d.x > 0.65 * v.w as f32 || d.y.abs() > 0.22 * d.x || a.n.min(b.n) as f32 * 4.0 < big || a.size().x.max(b.size().x) > 0.75 * d.x {
                continue;
            }
            let beside = |s: &Area| dark_share(vec2(s.lo[0] - s.size().x * 0.5, s.lo[1]), vec2(s.hi[0] + s.size().x * 0.5, s.hi[1]));
            // a moustache begins right below the nose
            let skin_to = |to: f32| skin_share(vec2(a.mid().x, a.mid().y + 0.35 * d.x), vec2(b.mid().x, a.mid().y + to * d.x));
            let below = skin_to(0.9).max(skin_to(0.6));
            let k = beside(a).min(beside(b));
            if k < 0.08 || below < 0.45 {
                continue;
            }
            // eyes stand at both sides of the middle of the cheeks; a light place on the nose does not
            let rows = ((a.mid().y + 0.35 * d.x) as usize)..((a.mid().y + 0.9 * d.x) as usize).min(v.h);
            let (mut sum, mut count) = (0.0, 0);
            for y in rows.step_by(3) {
                let cheeks = |x: &usize| face[y * v.w + x];
                if let (Some(l), Some(r)) = ((0..v.w).find(cheeks), (0..v.w).rev().find(cheeks)) {
                    (sum, count) = (sum + (l + r) as f32 * 0.5, count + 1);
                }
            }
            let mut off = if count > 0 { ((a.mid().x + b.mid().x) * 0.5 - sum / count as f32).abs() / d.x } else { 0.0 };
            // beard and hair may leave the skin of one ear only: a clear pair of eyes can stand in the middle of the head instead
            let sure = k > 0.15 && a.n.min(b.n) as f32 > 0.6 * big && d.y.abs() < 0.08 * d.x;
            let row = &on[a.mid().y as usize * v.w..(a.mid().y as usize + 1) * v.w];
            if let (true, Some(l), Some(r)) = (sure, row.iter().position(|p| *p), row.iter().rposition(|p| *p)) {
                off = off.min((a.mid().x + b.mid().x - (l + r) as f32).abs() * 0.5 / d.x);
            }
            // and in the middle of the head: not at its chin or in the hair, and closer together than the head is wide
            let y = (a.mid().y + b.mid().y) * 0.5;
            let middle = ((a.mid().x + b.mid().x) * 0.5) as usize;
            let Some((low, wide)) = chin(v, &face, crown, middle, d.x).or_else(|| beard(v, &face, crown, middle, y as usize, d.x).filter(|_| sure)) else { continue };
            let place = (low as f32 - y) / (low - crown).max(1) as f32;
            if off > 0.25 || !(0.20..0.68).contains(&place) || !(0.12..0.58).contains(&(d.x / wide.max(1.0))) {
                continue;
            }
            let score = (a.n.min(b.n) as f32).sqrt() * below * (1.0 - 2.0 * d.y.abs() / d.x) * (1.0 - 2.5 * off).max(0.05) * (k / 0.2).min(1.0);
            fits.push((score, *a, *b));
        }
    }
    fits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (score, right, left) = *fits.first().ok_or_else(|| Error::invalid("no eyes were found: in the middle of a head there are no two white spots at the same height with something dark in them. The head has to look to -Y and show skin and a chin, both eyes open, not under hair or glasses"))?;
    let y = |a: &Area, b: &Area| (a.mid().y + b.mid().y) * 0.5;
    if let Some(o) = fits.iter().find(|o| o.0 > 0.8 * score && (y(&o.1, &o.2) - y(&right, &left)).abs() > 0.35 * (left.mid().x - right.mid().x)) {
        let z = |a: &Area, b: &Area| v.at.y - y(a, b) * v.px;
        return Err(Error::invalid(format!("not sure which are the eyes: the pairs of spots at the heights {:.3} m and {:.3} m look alike", z(&right, &left), z(&o.1, &o.2))));
    }
    let apart = left.mid().x - right.mid().x;
    let mut eyes = [eye(v, &left, skin, apart, 1.0, None), eye(v, &right, skin, apart, -1.0, None)];
    // the shadow below a brow or a lock of hair makes an eye taller than the other one, never lower
    let tall = eyes.map(|e| e.up + e.low);
    if let Some(k) = (0..2).find(|k| tall[*k] > 1.12 * tall[1 - k]) {
        eyes[k] = eye(v, [&left, &right][k], skin, apart, [1.0, -1.0][k], Some((eyes[k], eyes[1 - k])));
    }
    let mouth = mouth(v, &eyes, skin)?;
    Ok(Features { eyes, mouth, skin })
}

/// Fits iris and lids to one eye. `side`: 1 = the temple is to the right in the picture. `like`: what was found for this
/// eye and for the other one, whose lids it gets; only their height is looked for again.
fn eye(v: &View, white: &Area, skin: Vec3, apart: f32, side: f32, like: Option<(Eye, Eye)>) -> Eye {
    let chroma = |c: Vec3| vec2(c.y, c.z).length();
    let creature = skin.y <= 3.0;
    // coloured skin changes from place to place, and a yellow iris is not far from it: what counts is the skin around the eye
    let skin = if creature {
        let grow = white.size() * 0.15 + Vec2::splat(0.03 * apart);
        let (a, b, out) = (Vec2::from(white.lo) - grow, Vec2::from(white.hi) + grow, 0.16 * apart);
        let ring = |x: usize, y: usize| { let p = vec2(x as f32, y as f32); p.cmplt(a).any() || p.cmpgt(b).any() };
        let span = |lo: f32, hi: f32, n: usize| (lo - out).max(0.0) as usize..=((hi + out).max(0.0) as usize).min(n - 1);
        let mut near: Vec<Vec3> = span(a.y, b.y, v.h).flat_map(|y| span(a.x, b.x, v.w).map(move |x| (x, y))).filter(|(x, y)| ring(*x, *y) && v.y[y * v.w + x].is_finite()).map(|(x, y)| v.lab[y * v.w + x]).filter(|c| is_tone(*c, skin)).collect();
        let mut mid = |k: usize| { near.sort_unstable_by(|a, b| a[k].total_cmp(&b[k])); near.get(near.len() / 2).map_or(skin[k], |c| c[k]) };
        vec3(mid(0), mid(1), mid(2))
    } else {
        skin
    };
    // 0 skin, also in the shadow of a brow, where it is redder; 1 white, 2 dark, 3 anything else
    let kind = |i: usize| {
        let c = v.lab[i];
        let e = (c - skin).abs();
        if creature && is_pale(c, skin, 0.3, 0.22) && c.x > 0.62 * skin.x { 0 } else if creature && is_tone(c, skin) && (c.x < skin.x * 0.62 || vec2(c.y, c.z).angle_to(vec2(skin.y, skin.z)).abs() < 0.22) { 0 } else if skin.y > 3.0 && c.x > 24.0 && c.y > 1.15 * skin.y && c.z < 1.2 * c.y { 0 } else if chroma(c) < chroma(skin) * 0.58 && c.x > skin.x * 0.62 { 1 } else if c.x < skin.x * 0.62 { 2 } else if e.x < 22.0 && e.y + e.z < 24.0 { 0 } else { 3 }
    };
    let wide = white.size().x;
    let (lo, hi) = (vec2(white.lo[0] - wide.max(0.2 * apart), white.lo[1] - 0.12 * apart), vec2(white.hi[0] + wide.max(0.2 * apart), white.hi[1] + 0.10 * apart));
    let (x0, y0) = (lo.x.max(0.0) as usize, lo.y.max(0.0) as usize);
    let (x1, y1) = ((hi.x as usize).min(v.w - 1), (hi.y as usize).min(v.h - 1));
    let px: Vec<(Vec2, u8)> = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).filter(|(x, y)| v.y[y * v.w + x].is_finite()).map(|(x, y)| (vec2(x as f32, y as f32), kind(y * v.w + x))).collect();
    // the iris: a round dark place that touches the white; lids may cover it above
    let mut iris = (f32::MIN, white.mid(), 0.08 * apart);
    let top = white.lo[1];
    let mut look = |c: Vec2, r: f32| {
        let mut s = 0.0;
        for (p, k) in &px {
            let d = p.distance(c) / r;
            if d < 1.0 && p.y > top {
                s += match k { 2 => 1.0, 3 => 0.6, 1 => if d > 0.7 { -1.6 } else { -0.2 }, _ => -0.8 };
            } else if d < 1.25 && p.y > top + 0.2 * white.size().y {
                s += match k { 1 => 0.8, 2 => -0.8, _ => 0.0 };
            }
        }
        if s > iris.0 {
            iris = (s, c, r);
        }
    };
    let (mut r, most) = like.map_or((0.045 * apart, if creature { 0.18 } else { 0.15 } * apart), |l| (l.1.radius / v.px, l.1.radius / v.px + 1.0));
    while r < most {
        let mut y = white.lo[1] - 0.2 * r;
        while y <= white.hi[1] {
            let mut x = white.lo[0] - 1.1 * r;
            while x <= white.hi[0] + 1.1 * r {
                look(vec2(x, y), r);
                x += 2.0;
            }
            y += 2.0;
        }
        r += 1.5;
    }
    let (_, c, r) = iris;
    // the lids: as much white and iris inside as possible, no skin and no lashes
    let gain: Vec<(Vec2, f32)> = px.iter().map(|(p, k)| (v.place(p.x, p.y), if *k == 1 { 1.0 } else if p.distance(c) < r && *k != 0 { 0.8 } else { match k { 0 => -1.0, 2 => -0.7, _ => -0.35 } })).collect();
    let score = |e: &Eye| {
        if e.up < 0.0 || e.low < 0.0 || e.width() < 4.0 * v.px {
            return f32::MIN;
        }
        gain.iter().map(|(p, g)| if e.outside(*p) < 0.0 { *g } else { 0.0 }).sum::<f32>()
    };
    if let Some((own, o)) = like {
        let at = |z: f32| Eye { inner: vec2(own.inner.x, o.inner.y + z), outer: vec2(own.outer.x, o.outer.y + z), iris: v.place(c.x, c.y), radius: r * v.px, ..o };
        let z = |i: i32| own.center().y - o.center().y + i as f32 * 0.02 * (o.up + o.low);
        return (-25..=25).map(|i| at(z(i))).max_by(|a, b| score(a).total_cmp(&score(b))).unwrap_or(own);
    }
    let mid = white.mid().y;
    let tall = white.size().y * v.px;
    let fitted = |l: f32, h: f32| {
        let (a, b) = if side > 0.0 { (l, h) } else { (h, l) };
        let mut e = Eye { inner: v.place(a, mid + 0.1 * white.size().y), outer: v.place(b, mid - 0.05 * white.size().y), up: 0.5 * tall, low: 0.45 * tall, up_lean: 0.0, low_lean: 0.0, iris: v.place(c.x, c.y), radius: r * v.px };
        let mut now = score(&e);
        let mut step = 0.04 * apart * v.px;
        while step > 0.4 * v.px {
            let mut better = false;
            for k in 0..8 {
                for s in [1.0, -1.0] {
                    let mut t = e;
                    let d = s * step;
                    match k {
                        0 => t.inner.x += d,
                        1 => t.inner.y += d,
                        2 => t.outer.x += d,
                        3 => t.outer.y += d,
                        4 => t.up += d,
                        5 => t.low += d,
                        6 => t.up_lean = (t.up_lean + d / (0.12 * apart * v.px)).clamp(-0.7, 0.7),
                        _ => t.low_lean = (t.low_lean + d / (0.12 * apart * v.px)).clamp(-0.7, 0.7),
                    }
                    let q = score(&t);
                    if q > now {
                        (e, now, better) = (t, q, true);
                    }
                }
            }
            if !better {
                step *= 0.6;
            }
        }
        (now, e)
    };
    // from the corners of the white, and from places nearer to the iris: a speck beside the eye may belong to neither
    let (l, h) = (white.lo[0].min(c.x - r), white.hi[0].max(c.x + r));
    let starts = [(l, h), (l.max(c.x - 1.5 * r), h), (l, h.min(c.x + 1.5 * r)), (l.max(c.x - 1.5 * r), h.min(c.x + 1.5 * r))];
    starts.into_par_iter().map(|(l, h)| fitted(l, h)).collect::<Vec<_>>().into_iter().reduce(|a, b| if b.0 > a.0 * 1.02 { b } else { a }).unwrap().1
}

fn mouth(v: &View, eyes: &[Eye; 2], skin: Vec3) -> Result<Vec<Vec2>> {
    let (l, r) = (v.pixel(eyes[0].center()), v.pixel(eyes[1].center()));
    let apart = l.x - r.x;
    let mid = (l + r) * 0.5;
    let d = (0.035 * apart).max(2.0) as usize;
    let (x0, x1) = ((mid.x - 0.62 * apart).max(0.0) as usize, ((mid.x + 0.62 * apart) as usize).min(v.w - 1));
    let (y0, y1) = ((mid.y + 0.42 * apart) as usize, ((mid.y + 1.40 * apart) as usize).min(v.h.saturating_sub(d + 1)));
    if y0 + 4 >= y1 {
        return Err(Error::invalid("there is no face below the eyes, so no mouth was found"));
    }
    let at = |x: usize, y: usize| v.lab[y * v.w + x];
    // a dark line: darker (and redder) than what is above and below
    let ridge = |x: usize, y: usize| {
        if [y - d, y, y + d].iter().any(|y| v.y[y * v.w + x].is_infinite()) {
            return 0.0;
        }
        let (a, c, b) = (at(x, y - d), at(x, y), at(x, y + d));
        let k = |c: Vec3| c.x - 0.6 * (c.y - skin.y).max(0.0);
        ((k(a).min(k(b)) - k(c)) / skin.x * 100.0).clamp(0.0, 30.0)
    };
    let (w, h) = (x1 - x0 + 1, y1 - y0);
    let e: Vec<f32> = (0..w * h).map(|i| ridge(x0 + i % w, y0 + i / w)).collect();
    // the best way from left to right that hardly climbs
    let mut cost = e.clone();
    let mut from = vec![0i32; w * h];
    for x in 1..w {
        for y in 0..h {
            let (mut best, mut step) = (f32::MIN, 0);
            for s in -1i32..=1 {
                let q = y as i32 + s;
                if q >= 0 && (q as usize) < h {
                    let c = cost[q as usize * w + x - 1] - 0.8 * s.abs() as f32;
                    if c > best { (best, step) = (c, s) }
                }
            }
            cost[y * w + x] += best;
            from[y * w + x] = step;
        }
    }
    let mut y = (0..h).max_by(|a, b| cost[a * w + w - 1].total_cmp(&cost[b * w + w - 1])).unwrap_or(0);
    let mut line = vec![0usize; w];
    for x in (0..w).rev() {
        line[x] = y;
        y = (y as i32 + from[y * w + x]) as usize;
    }
    // the part of it that really is a line, around the middle
    let g: Vec<f32> = (0..w).map(|x| { let (a, b) = (x.saturating_sub(d), (x + d).min(w - 1)); (a..=b).map(|x| e[line[x] * w + x]).sum::<f32>() / (b - a + 1) as f32 }).collect();
    let c = (mid.x as usize - x0).min(w - 1);
    let (ca, cb) = ((c as f32 - 0.12 * apart).max(0.0) as usize, ((c as f32 + 0.12 * apart) as usize).min(w - 1));
    let typical = g[ca..=cb].iter().sum::<f32>() / (cb - ca + 1) as f32;
    if typical < 1.0 {
        return Err(Error::invalid("no mouth was found: there is no line between two lips below the eyes. It has to be closed and not covered by a hand, hair or a scarf"));
    }
    let good = |x: usize| g[x] > 0.30 * typical;
    let mut a = c;
    while a > 0 && good(a - 1) { a -= 1 }
    let mut b = c;
    while b + 1 < w && good(b + 1) { b += 1 }
    let n = 24;
    let smooth = |t: f32| {
        let x = lerp(a as f32, b as f32, t);
        let s = 0.05 * apart;
        let (mut sum, mut all) = (0.0, 0.0);
        for q in a..=b {
            let k = (-((q as f32 - x) / s).powi(2)).exp() * (0.2 + g[q]);
            sum += k * line[q] as f32;
            all += k;
        }
        v.place(x0 as f32 + x, y0 as f32 + sum / all)
    };
    Ok((0..=n).map(|i| smooth(i as f32 / n as f32)).collect())
}
