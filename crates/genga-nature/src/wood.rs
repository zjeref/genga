//! Trunk, limbs and twigs as one closed surface: every branch grows out of an opening in its parent, ring to ring.

use crate::{grow::{Limb, Skeleton, TWIG}, kind::{Fine, Form, Kind}};
use genga_core::*;
use std::f32::consts::TAU;

/// A surface whose corners know where they are on the bark.
#[derive(Default)]
pub struct Wood {
    pub points: Vec<Vec3>,
    /// sway of the whole tree, phase of the branch, sway of the branch, openness to the sky
    pub colors: Vec<[f32; 4]>,
    pub triangles: Vec<[u32; 3]>,
    pub uvs: Vec<[Vec2; 3]>,
}
struct Frame {
    at: Vec3,
    u: Vec3,
    v: Vec3,
}
struct Hole {
    ring: usize,
    side: usize,
    wide: usize,
    limb: usize,
}

fn class(level: u8) -> usize {
    if level == TWIG { 3 } else { (level as usize).min(2) }
}
/// Ridges that run out from the foot into the ground.
struct Root {
    angle: f32,
    long: f32,
    /// it turns aside while it runs out
    twist: f32,
}
struct Foot {
    roots: Vec<Root>,
    flare: f32,
}
impl Foot {
    /// How much wider the trunk is `above` the ground (part of the height), and how far that point turns aside.
    fn at(&self, angle: f32, above: f32) -> (f32, f32) {
        let half = TAU / self.roots.len() as f32 / 2.0;
        // the back of a root is round and not a blade
        let (mut lobe, mut root) = (0.0f32, &self.roots[0]);
        for r in &self.roots {
            let d = (angle - r.angle + TAU * 1.5).rem_euclid(TAU) - TAU / 2.0;
            let l = smoothstep(0.92, 0.2, d.abs() / half);
            if l > lobe { lobe = l; root = r }
        }
        let z = above.max(-0.02);
        let run = 1.05 * (-z / 0.02).exp() + 0.55 * (-z / 0.07).exp();
        (1.0 + self.flare * (run * lobe * root.long + 0.42 * (-z / 0.05).exp()), root.twist * lobe * (-z / 0.02).exp().min(2.0))
    }
}

/// `few`: so many of five of the thinnest are left out; the leaves hide it.
pub fn wood(sk: &Skeleton, fine: &Fine, k: &Kind, seed: u64, few: usize) -> Wood {
    let mut w = Wood::default();
    let mut fine = *fine;
    let mut kids: Vec<Vec<usize>> = vec![vec![]; sk.limbs.len()];
    let thin = if fine.sides[3] > 0 { TWIG } else { 2 };
    for (i, l) in sk.limbs.iter().enumerate() {
        if let Some(p) = l.parent { if fine.sides[class(l.level)] > 0 && !(l.level >= thin && i % 5 < few) { kids[p].push(i) } }
    }
    for k in &mut kids { k.sort_by(|a, b| sk.limbs[*a].at.total_cmp(&sk.limbs[*b].at)) }
    let mut r = Rng::new(seed ^ 0x7007);
    let n = (k.roots[0] + r.index(k.roots[1].saturating_sub(k.roots[0]) + 1)).max(3);
    // close by every root has a round back of three edges and a valley beside it
    if fine.sides[3] > 0 && fine.sides[0] > 6 && k.flare > 0.5 { fine.sides[0] = n * 4 }
    let roots = (0..n).map(|j| Root { angle: (j as f32 + 0.5) / n as f32 * TAU, long: r.range(0.45, 1.3), twist: r.range(-0.22, 0.22) }).collect();
    let sway = Sway::of(sk);
    tube(&mut w, sk, 0, None, &kids, &fine, k.bark.size, &Foot { roots, flare: k.flare }, &sway);
    w
}

/// How far each part gives way in the wind: thin and long gives most, the root nothing.
pub struct Sway {
    /// how much a limb already gives where it begins, and how much more at its end; both 0 to 1
    limb: Vec<(f32, f32)>,
    height: f32,
}
impl Sway {
    pub fn of(sk: &Skeleton) -> Sway {
        let mut limb: Vec<(f32, f32)> = Vec::with_capacity(sk.limbs.len());
        for l in &sk.limbs {
            let from = match l.parent { None => 0.0, Some(p) => { let q = &sk.limbs[p]; let s = l.at / q.length(); limb[p].0 + limb[p].1 * s * s } };
            // the trunk only moves as a whole
            let own = if l.level == 0 { 0.0 } else { (l.length() / sk.height * if l.level == TWIG { 1.6 } else { 1.1 }).min(1.0 - from) };
            limb.push((from, own));
        }
        Sway { limb, height: sk.height }
    }
    pub fn at(&self, sk: &Skeleton, i: usize, s: f32, z: f32) -> [f32; 3] {
        let l = &sk.limbs[i];
        let t = (s / l.length()).clamp(0.0, 1.0);
        let whole = (z / self.height).clamp(0.0, 1.0).powf(1.7);
        [whole, l.phase, self.limb[i].0 + self.limb[i].1 * t * t]
    }
}

/// The opening in the parent that a limb grows out of.
struct Joint {
    /// its corners: first the lower edge, then back along the upper one
    ring: Vec<u32>,
    /// metres along the limb to its first own ring
    start: f32,
    /// corners of the lower edge, and the place on the bark at its middle: there the pattern goes on without a break
    lower: usize,
    bark: Vec2,
}
#[allow(clippy::too_many_arguments)]
fn tube(w: &mut Wood, sk: &Skeleton, i: usize, base: Option<Joint>, kids: &[Vec<usize>], fine: &Fine, bark: f32, foot: &Foot, sway: &Sway) {
    let l = &sk.limbs[i];
    let kind = class(l.level);
    let n = fine.sides[kind];
    let len = l.length();
    let start = base.as_ref().map_or(0.0, |b| b.start);
    let h = sk.height;

    // ---- where the rings are: even steps, and one on each side of every branch
    let mut stations: Vec<f32> = vec![];
    if i == 0 {
        let ground = 0.05 * h;
        if fine.sides[3] > 0 { stations.extend([0.0, -0.018, 0.0, 0.012, 0.03, 0.065, 0.125].map(|z| ground + z * h)) } else { stations.extend([0.0, -0.018, 0.012, 0.06].map(|z| ground + z * h)) }
        stations[0] = 0.0;
    } else {
        // the collar where it leaves its parent
        let r = l.radius(start);
        stations.push(start);
        if l.level != TWIG && fine.sides[3] > 0 { stations.push(start + r * 1.3) }
    }
    let first = *stations.last().unwrap();
    let pieces = fine.pieces[kind].max(1);
    if l.level == TWIG {
        for p in 1..=pieces { stations.push(first + (len - first) * p as f32 / pieces as f32) }
    } else {
        let turn = if fine.sides[3] > 0 { 0.23 } else { 0.42 };
        let most = (len - first) / pieces as f32;
        let mut last = (first, l.direction(first));
        for q in 1..100 {
            let s = first + (len - first) * q as f32 / 100.0;
            let d = l.direction(s);
            let slim = 1.0 - (l.radius(s) / l.radius(last.0)).min(1.0);
            // where it gets thin quickly a ring keeps the shape
            if d.angle_between(last.1) > turn || s - last.0 > most || slim > 0.3 { stations.push(s); last = (s, d) }
        }
        if len - last.0 < (len - first) * 0.03 { stations.pop(); }
        stations.push(len);
    }
    if stations.len() > 2 && stations[stations.len() - 1] - stations[stations.len() - 2] < 1e-4 { stations.pop(); }
    let mut spans: Vec<(f32, f32, usize)> = vec![];
    for &c in &kids[i] {
        let k = &sk.limbs[c];
        let slope = l.direction(k.at).cross(k.direction(k.length() * 0.06)).length().max(0.5);
        let r = k.radii[0].min(l.radius(k.at) * 0.9);
        let half = r * 1.2 / slope;
        let mut lo = (k.at - half).max(start + r * 0.4);
        // two that are close share the ring between them
        if let Some(s) = spans.last() { if lo < s.1 + r * 0.8 { lo = s.1 } }
        let hi = (lo + 2.0 * half).min(len - l.radii[l.radii.len() - 1] * 0.2);
        if hi - lo < half * 0.7 { continue }
        spans.push((lo, hi, c));
    }
    let end = *stations.last().unwrap();
    let last = spans.last().map_or(0.0, |s| s.1);
    stations.retain(|s| *s <= start + 1e-6 || (*s == end && end > last + 1e-3) || spans.iter().all(|(lo, hi, _)| { let keep = ((hi - lo) * 0.45).max(if *s > first { l.radius(*s) * 0.55 } else { 0.0 }); *s <= lo - keep || *s >= hi + keep }));
    stations.extend(spans.iter().flat_map(|s| [s.0, s.1]));
    if last >= end - 1e-3 && !spans.is_empty() { stations.push(last + 0.004 * h) }
    stations.sort_by(f32::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() < 1e-5);

    // ---- frames that do not twist
    let mut frames: Vec<Frame> = vec![];
    let mut u = Vec3::ZERO;
    for (k, s) in stations.iter().enumerate() {
        let t = if i == 0 && *s < 0.07 * h { Vec3::Z } else { l.direction(*s) };
        if k == 0 {
            u = match &base { Some(b) => w.points[b.ring[0] as usize] - l.point(*s), None => Vec3::X };
        }
        u = (u - t * u.dot(t)).try_normalize().unwrap_or_else(|| t.any_orthonormal_vector());
        frames.push(Frame { at: l.point(*s), u, v: t.cross(u) });
    }

    // ---- which sides the branches take
    let mut holes: Vec<Hole> = vec![];
    for (lo, _, c) in &spans {
        let ring = stations.iter().position(|s| (s - lo).abs() < 2e-5).unwrap();
        let k = &sk.limbs[*c];
        let f = &frames[ring];
        let d = k.point(k.length() * 0.12) - l.point(k.at);
        let angle = d.dot(f.v).atan2(d.dot(f.u)).rem_euclid(TAU);
        let part = (k.radii[0] / l.radius(k.at)).min(0.92);
        let wide = ((2.0 * (part * 1.15).min(1.0).asin() / (TAU / n as f32)).round() as usize).clamp(1, (n / 2).max(2) - 1);
        let side = (angle / (TAU / n as f32) - wide as f32 / 2.0).round().rem_euclid(n as f32) as usize;
        holes.push(Hole { ring, side, wide, limb: *c });
    }

    // ---- the rings
    let turns = (TAU * l.radius(start.max(0.12 * h * (i == 0) as u8 as f32)) * if i > 0 && l.level != TWIG { 1.32 } else { 1.0 } / bark).round().max(1.0);
    let widest = l.radius(start);
    let mut v = vec![0.0f32; stations.len()];
    for k in 1..stations.len() {
        let r = ((l.radius(stations[k - 1]) + l.radius(stations[k])) / 2.0).max(widest * 0.35);
        // where roots run out the way is longer than along the middle
        let long = if i == 0 && stations[k] < 0.13 * h { 1.5 } else { 1.0 };
        v[k] = v[k - 1] + (stations[k] - stations[k - 1]) * long * turns / (TAU * r);
    }
    let mut rings: Vec<Vec<u32>> = vec![];
    for (k, f) in frames.iter().enumerate() {
        let s = stations[k];
        let above = s - 0.05 * h;
        let collar = if i > 0 && l.level != TWIG { 1.0 + 0.32 * (-(s - start) / (l.radius(start) * 1.1)).exp() } else { 1.0 };
        rings.push((0..n).map(|j| {
            let a = j as f32 / n as f32 * TAU;
            let mut r = l.radius(s) * collar;
            let mut a = a;
            // the edges on the back of a root stand close together at the ground and part on their way up
            if i == 0 && n == foot.roots.len() * 4 {
                let near = (-(above / h).max(0.0) / 0.05).exp();
                a += match j % 4 { 1 => 0.3, 3 => -0.3, _ => 0.0 } * TAU / n as f32 * near;
            }
            let mut down = 0.0;
            if i == 0 {
                let (wider, turn) = foot.at(a, above / h);
                r *= if k == 0 { wider * 0.7 } else { wider };
                a += turn;
                // what runs out furthest dives into the ground
                down = 0.012 * h * smoothstep(1.4, 2.6, wider) * smoothstep(0.03, 0.0, above / h);
            }
            let p = f.at + (f.u * a.cos() + f.v * a.sin()) * r - Vec3::Z * down;
            let mut open = openness(sk, p);
            if i == 0 && above < 0.03 * h { open *= smoothstep(-0.02 * h, 0.03 * h, above) * 0.25 + 0.75 }
            let [a, b, c] = sway.at(sk, i, s, p.z);
            w.point(p, [a, b, c, open])
        }).collect());
    }

    // ---- from the parent to the first ring
    let mut u0 = 0.0;
    if let Some(Joint { ring, lower, bark: at, .. }) = &base {
        let f = &frames[0];
        let angle = |p: Vec3| { let d = p - f.at; d.dot(f.v).atan2(d.dot(f.u)).rem_euclid(TAU) };
        let mut a: Vec<f32> = ring.iter().map(|p| angle(w.points[*p as usize])).collect();
        a[0] = 0.0;
        a.push(TAU);
        let m = ring.len();
        // when the branch leaves beside its opening the angles say nothing: then corner by corner
        if (1..=m).any(|k| a[k] <= a[k - 1] || a[k] - a[k - 1] > 3.6) { for (k, a) in a.iter_mut().enumerate() { *a = k as f32 / m as f32 * TAU } }
        // as far along the bark as it really is from the first ring
        let depth = |p: u32, w: &Wood| -rings[0].iter().map(|q| w.points[p as usize].distance(w.points[*q as usize])).fold(f32::MAX, f32::min) * turns / (TAU * widest);
        // the pattern of the parent goes on where the lower edge has its middle
        let half = lower / 2;
        let (x, y) = (a[half].midpoint(a[lower - half]), (depth(ring[half], w) + depth(ring[lower - half], w)) / 2.0);
        u0 = at.x - x / TAU * turns;
        let up = at.y - y;
        v.iter_mut().for_each(|v| *v += up);
        let (mut p, mut q) = (0, 0);
        while p < m || q < n {
            let next_q = (q + 1) as f32 / n as f32 * TAU;
            let step_parent = q == n || (p < m && a[p + 1] <= next_q);
            let (x, y) = (ring[p % m], rings[0][q % n]);
            let u_of = |j: usize| u0 + j as f32 / n as f32 * turns;
            let (ux, uy) = (vec2(u0 + a[p] / TAU * turns, up + depth(x, w)), vec2(u_of(q), up));
            if step_parent {
                let z = ring[(p + 1) % m];
                w.triangle([x, z, y], [ux, vec2(u0 + a[p + 1] / TAU * turns, up + depth(z, w)), uy]);
                p += 1;
            } else {
                w.triangle([x, rings[0][(q + 1) % n], y], [ux, vec2(u_of(q + 1), up), uy]);
                q += 1;
            }
        }
    }
    let u_of = |j: usize| u0 + j as f32 / n as f32 * turns;
    // ---- ring to ring
    for k in 0..rings.len() - 1 {
        for j in 0..n {
            if holes.iter().any(|h| h.ring == k && (j + n - h.side) % n < h.wide) { continue }
            let o = (j + 1) % n;
            let (a, b, c, d) = (rings[k][j], rings[k][o], rings[k + 1][o], rings[k + 1][j]);
            let (ua, ub, uc, ud) = (vec2(u_of(j), v[k]), vec2(u_of(j + 1), v[k]), vec2(u_of(j + 1), v[k + 1]), vec2(u_of(j), v[k + 1]));
            w.triangle([a, b, c], [ua, ub, uc]);
            w.triangle([a, c, d], [ua, uc, ud]);
        }
    }
    // ---- both ends
    let last = rings.len() - 1;
    let s = stations[last];
    let tip = frames[last].at + l.direction(s) * l.radius(s) * 0.8;
    let [a, b, c] = sway.at(sk, i, s, tip.z);
    let tip_point = w.point(tip, [a, b, c, openness(sk, tip)]);
    for j in 0..n { w.triangle([rings[last][j], rings[last][(j + 1) % n], tip_point], [vec2(u_of(j), v[last]), vec2(u_of(j + 1), v[last]), vec2(u_of(j) + 0.5 * turns / n as f32, v[last] + 0.02)]) }
    if base.is_none() {
        let under = w.point(frames[0].at, [0.0, 0.0, 0.0, 0.4]);
        for j in 0..n { w.triangle([rings[0][(j + 1) % n], rings[0][j], under], [vec2(u_of(j + 1), 0.0), vec2(u_of(j), 0.0), vec2(u_of(j), -0.2)]) }
    }

    // ---- the branches
    for hole in holes {
        let (low, up) = (&rings[hole.ring], &rings[hole.ring + 1]);
        let ring: Vec<u32> = (0..=hole.wide).map(|j| low[(hole.side + j) % n]).chain((0..=hole.wide).rev().map(|j| up[(hole.side + j) % n])).collect();
        let c = &sk.limbs[hole.limb];
        // the first ring stands clear of the parent
        let mut s = 0.0;
        for k in 0..60 {
            s = c.length() * 0.7 * k as f32 / 60.0;
            let p = c.point(s);
            let at = l.point(k_along(l, p, c.at));
            let along = l.direction(c.at);
            let lean = along.dot(c.direction(s)).abs();
            if p.distance(at) > l.radius(c.at) * 1.02 + c.radius(s) * (0.35 + 1.25 * lean) { break }
        }
        for p in &ring { w.colors[*p as usize][3] *= 0.6 }
        let bark_at = vec2(u_of(hole.side) + hole.wide as f32 / 2.0 / n as f32 * turns, v[hole.ring]);
        tube(w, sk, hole.limb, Some(Joint { ring, start: s, lower: hole.wide, bark: bark_at }), kids, fine, bark, foot, sway);
    }
}
/// The place on a limb that is nearest to a point, near s.
fn k_along(l: &Limb, p: Vec3, s: f32) -> f32 {
    let d = l.direction(s);
    (s + (p - l.point(s)).dot(d)).clamp(0.0, l.length())
}
/// 1 on the outside of the crown, less deep inside it.
pub fn openness(sk: &Skeleton, p: Vec3) -> f32 {
    if sk.form == Form::Whorls {
        let up = (p.z / sk.height).clamp(0.0, 1.0);
        let wide = sk.crown_radii.x * (1.0 - up).powf(0.82) + 0.02 * sk.height;
        return 0.42 + 0.58 * smoothstep(0.15, 0.85, (p - sk.crown).truncate().length() / wide);
    }
    if sk.form == Form::Palm { return 1.0 }
    let d = (p - sk.crown) / sk.crown_radii;
    let out = smoothstep(0.25, 1.0, d.length());
    let sky = smoothstep(-0.9, 0.7, d.z);
    // below the crown there is light from the sides
    let below = smoothstep(-0.8, -1.3, d.z);
    (0.45 + 0.55 * out * (0.6 + 0.4 * sky)).max(below * 0.85)
}
impl Wood {
    fn point(&mut self, p: Vec3, c: [f32; 4]) -> u32 {
        self.points.push(p);
        self.colors.push(c);
        self.points.len() as u32 - 1
    }
    fn triangle(&mut self, t: [u32; 3], uv: [Vec2; 3]) {
        self.triangles.push(t);
        self.uvs.push(uv);
    }
}
