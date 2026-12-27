//! The skeleton of a tree. First the crown is laid out as tufts, then every tuft is joined to the wood that is already there,
//! the way that costs least; so no tuft floats and the limbs fork where a tree would fork them.

use crate::kind::{Form, Kind};
use genga_core::*;
use std::f32::consts::TAU;

/// A curve with a thickness. The first point lies on the axis of its parent.
#[derive(Clone, Debug)]
pub struct Limb {
    pub parent: Option<usize>,
    /// where it leaves its parent, in metres along it
    pub at: f32,
    pub points: Vec<Vec3>,
    /// metres along it, for each point
    pub along: Vec<f32>,
    pub radii: Vec<f32>,
    /// 0 trunk, 1 limb, 2 branch..., 9 twig
    pub level: u8,
    pub clump: Option<usize>,
    /// 0 to 1: what sways together
    pub phase: f32,
}
#[derive(Clone, Debug)]
pub struct Clump {
    pub center: Vec3,
    pub radii: Vec3,
    pub inner: bool,
}
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub height: f32,
    /// parents come before their children
    pub limbs: Vec<Limb>,
    pub clumps: Vec<Clump>,
    pub crown: Vec3,
    pub crown_radii: Vec3,
    pub form: Form,
    /// branches that are only leaves: no wood of their own, but they leave the trunk like the others
    pub sprays: Vec<Limb>,
}
pub const TWIG: u8 = 9;
/// Points in each curve.
const N: usize = 25;

impl Limb {
    pub fn length(&self) -> f32 {
        *self.along.last().unwrap()
    }
    fn place(&self, s: f32) -> (usize, f32) {
        let i = self.along.partition_point(|a| *a <= s).clamp(1, self.along.len() - 1) - 1;
        (i, ((s - self.along[i]) / (self.along[i + 1] - self.along[i]).max(1e-6)).clamp(0.0, 1.0))
    }
    pub fn point(&self, s: f32) -> Vec3 {
        let (i, t) = self.place(s);
        self.points[i].lerp(self.points[i + 1], t)
    }
    pub fn radius(&self, s: f32) -> f32 {
        let (i, t) = self.place(s);
        lerp(self.radii[i], self.radii[i + 1], t)
    }
    pub fn direction(&self, s: f32) -> Vec3 {
        let d = self.length() * 0.03;
        (self.point((s + d).min(self.length())) - self.point((s - d).max(0.0))).normalize_or(Vec3::Z)
    }
    fn measure(&mut self) {
        self.along = self.points.iter().scan((None::<Vec3>, 0.0), |(last, sum), p| { *sum += last.map_or(0.0, |l| l.distance(*p)); *last = Some(*p); Some(*sum) }).collect();
    }
}
/// What is known of a limb before it has a shape.
struct Plan {
    parent: usize,
    /// part of the parent's length
    share: f32,
    to: Vec3,
    level: u8,
    clump: Option<usize>,
    phase: f32,
    seed: u64,
}
/// From a to b, leaving along `out` and coming in along `end`, crooked.
/// Its first part, `calm`, stays straight.
fn curve(a: Vec3, out: Vec3, b: Vec3, end: Vec3, gnarl: f32, calm: f32, r: &mut Rng) -> Vec<Vec3> {
    let len = a.distance(b);
    let (u, v) = (b - a).normalize_or(Vec3::Z).any_orthonormal_pair();
    let waves: Vec<(f32, f32, f32)> = [(0.9, 1.0), (1.9, 0.5), (3.4, 0.16)].iter().map(|(f, s)| (*f, *s * gnarl * len * 0.5, r.range(0.0, TAU))).collect();
    let turn = r.range(0.0, TAU);
    (0..N).map(|i| {
        let t = i as f32 / (N - 1) as f32;
        let (t2, t3) = (t * t, t * t * t);
        let p = a * (2.0 * t3 - 3.0 * t2 + 1.0) + out * len * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + end * len * (t3 - t2);
        let (mut x, mut y) = (0.0, 0.0);
        for (f, size, at) in &waves { x += (t * f * TAU + at).sin() * size; y += (t * f * TAU * 0.83 + at * 1.7 + turn).sin() * size; }
        p + (u * x + v * y) * (t * (1.0 - t) * 4.0).powf(0.8) * 0.5 * smoothstep(calm * 0.6, calm + 0.22, t)
    }).collect()
}
/// Directions all around that keep their distance.
pub(crate) fn spread(n: usize, low: f32, turn: f32) -> Vec<Vec3> {
    (0..n).map(|i| {
        let z = lerp(1.0, low, (i as f32 + 0.5) / n as f32);
        let a = turn + i as f32 * 2.399_963;
        let flat = (1.0 - z * z).max(0.0).sqrt();
        vec3(a.cos() * flat, a.sin() * flat, z)
    }).collect()
}

/// The same seed gives the same tree. `bend`: 0 upright, 1 as the wind of many years leaves it.
pub fn grow(k: &Kind, height: f32, seed: u64, bend: f32) -> Skeleton {
    let mut sk = match k.form {
        Form::Crown => crown(k, height, seed),
        Form::Whorls => whorls(k, height, seed),
        Form::Palm => palm(k, height, seed),
    };
    if bend > 0.0 {
        let way = Vec2::from_angle(Rng::new(seed ^ 0xB0).range(0.0, TAU)).extend(0.0);
        let give = |p: Vec3| { let t = (p.z / height).max(0.0); p + way * (t * t * 0.55 * bend * height) - Vec3::Z * (t * t * t * 0.13 * bend * height) };
        for l in sk.limbs.iter_mut().chain(&mut sk.sprays) {
            l.points.iter_mut().for_each(|p| *p = give(*p));
            l.measure();
        }
        let stretch: Vec<f32> = sk.limbs.iter().map(|l| l.length()).collect();
        for i in 1..sk.limbs.len() { let p = sk.limbs[i].parent.unwrap_or(0); let at = nearest(&sk.limbs[p], sk.limbs[i].points[0]).min(stretch[p]); sk.limbs[i].at = at }
        for i in 0..sk.sprays.len() { let at = nearest(&sk.limbs[0], sk.sprays[i].points[0]); sk.sprays[i].at = at }
        sk.clumps.iter_mut().for_each(|c| c.center = give(c.center));
        sk.crown = give(sk.crown);
    }
    sk
}
fn nearest(l: &Limb, p: Vec3) -> f32 {
    let n = 200;
    (0..=n).map(|i| l.length() * i as f32 / n as f32).min_by(|a, b| l.point(*a).distance_squared(p).total_cmp(&l.point(*b).distance_squared(p))).unwrap_or(0.0)
}
/// A straight trunk to the very top, and branches around it that get shorter upwards.
fn whorls(k: &Kind, h: f32, seed: u64) -> Skeleton {
    let mut r = Rng::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(17));
    let lean = Vec2::from_angle(r.range(0.0, TAU)).extend(0.0) * k.lean * h * r.f32();
    let foot = vec3(0.0, 0.0, -0.05 * h);
    let top = lean + Vec3::Z * h;
    let points = curve(foot, Vec3::Z, top, (top - foot).normalize(), k.gnarl * 0.25, k.clear, &mut r);
    let mut trunk = Limb { parent: None, at: 0.0, points, along: vec![], radii: vec![], level: 0, clump: None, phase: 0.0 };
    trunk.measure();
    let len = trunk.length();
    trunk.radii = trunk.along.iter().map(|a| lerp(k.trunk, k.tip, (a / len).powf(0.9)) * h).collect();
    let wide = k.wide * r.range(0.88, 1.12);
    let base = k.clear * r.range(0.7, 1.5);
    let n = k.limbs * k.clumps;
    let (mut limbs, mut sprays) = (vec![], vec![]);
    let first = r.range(0.0, TAU);
    for i in 0..n {
        // closer together towards the top
        let t = (i as f32 + 0.5) / n as f32;
        let z = lerp(base, 0.965, 1.0 - (1.0 - t).powf(1.25)) * h + 0.05 * h;
        let s = z.min(len * 0.99);
        let up = s / len;
        let reach = wide * h * ((1.0 - up) * 1.04).powf(0.82) * smoothstep(-0.16, 0.13, t) * r.range(0.82, 1.12) + 0.012 * h;
        let turn = first + (i % k.clumps) as f32 / k.clumps as f32 * TAU + (i / k.clumps) as f32 * 2.4 + r.range(-0.22, 0.22);
        let rise = (lerp(-0.42, 0.75, up) + (k.rise - 8.0).to_radians() + r.range(-0.08, 0.08)).tan();
        let out = Vec2::from_angle(turn).extend(0.0);
        let a = trunk.point(s);
        let to = a + (out + Vec3::Z * rise) * reach;
        // the lowest hang and lift their ends again
        let mut l = Limb { parent: Some(0), at: s, points: curve(a, (out + Vec3::Z * (rise + 0.25)).normalize(), to, (out + Vec3::Z * (rise + k.lift)).normalize(), k.gnarl, 0.0, &mut r), along: vec![], radii: vec![], level: 1, clump: None, phase: r.f32() };
        l.measure();
        let whole = l.length();
        let thick = (reach * 0.02).max(k.tip * h * 1.4).min(trunk.radius(s) * 0.6);
        l.radii = l.along.iter().map(|a| lerp(thick, k.tip * h * 0.6, a / whole)).collect();
        // only some of them have wood of their own: the others are hidden in their needles
        if i % 3 == 0 && up < 0.72 { limbs.push(l.clone()) }
        sprays.push(l);
    }
    limbs.insert(0, trunk);
    let crown = vec3(lean.x * 0.4, lean.y * 0.4, lerp(base, 1.0, 0.42) * h);
    Skeleton { height: h, limbs, clumps: vec![], crown, crown_radii: vec3(wide * h, wide * h, 0.55 * h), form: Form::Whorls, sprays }
}
/// One bare trunk that leans and straightens again.
fn palm(k: &Kind, h: f32, seed: u64) -> Skeleton {
    let mut r = Rng::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(17));
    let way = Vec2::from_angle(r.range(0.0, TAU)).extend(0.0);
    let top = way * k.lean * h * r.range(0.1, 1.0) + Vec3::Z * h * 0.94;
    let foot = vec3(0.0, 0.0, -0.05 * h);
    let points = curve(foot, (Vec3::Z + way * k.lean * 2.0 * top.truncate().length() / h).normalize(), top, (Vec3::Z * 1.4 + way * k.lean * 0.4).normalize(), k.gnarl, 0.0, &mut r);
    let mut trunk = Limb { parent: None, at: 0.0, points, along: vec![], radii: vec![], level: 0, clump: None, phase: 0.0 };
    trunk.measure();
    let len = trunk.length();
    trunk.radii = trunk.along.iter().map(|a| { let t = a / len; (lerp(k.trunk, k.tip, t) + 0.006 * smoothstep(0.93, 1.0, t)) * h }).collect();
    let end = trunk.point(len);
    Skeleton { height: h, limbs: vec![trunk], clumps: vec![], crown: end - Vec3::Z * 0.06 * h, crown_radii: vec3(k.wide, k.wide, k.wide * 0.8) * h, form: Form::Palm, sprays: vec![] }
}
fn crown(k: &Kind, height: f32, seed: u64) -> Skeleton {
    let h = height;
    let mut r = Rng::new(seed.wrapping_mul(0x9E37_79B9).wrapping_add(17));
    // every tree has its own build: how far it leans, how wide and tall it is, on which side it has more
    let around = |r: &mut Rng| Vec2::from_angle(r.range(0.0, TAU)).extend(0.0);
    let top = around(&mut r) * k.lean * h * r.range(0.15, 1.0);
    let aside = around(&mut r) * k.aside * h * r.range(0.1, 1.0);
    let base = k.crown[0] * r.range(0.88, 1.2);
    let crown_radii = vec3(k.wide * r.range(0.88, 1.12), k.wide * r.range(0.88, 1.12), (k.crown[1] * r.range(0.93, 1.05) - base) / 2.0) * h;
    let crown = vec3(top.x * 0.7 + aside.x, top.y * 0.7 + aside.y, base * h + crown_radii.z);

    // ---- tufts: around the crown, a few inside. The first one is where the trunk goes
    let bumps: Vec<(f32, f32)> = (0..3).map(|i| (r.range(0.0, TAU), k.uneven * [1.0, 0.7, 0.5][i])).collect();
    // a place in the outline for something of this size
    let place_at = |d: Vec3, radii: Vec3| -> Vec3 {
        let a = d.y.atan2(d.x);
        let bump: f32 = 1.0 + bumps.iter().enumerate().map(|(i, (at, size))| ((i + 1) as f32 * a + at).cos() * size * 0.6).sum::<f32>() * (1.0 - d.z.abs() * 0.6);
        // wide in its lower half, round at the top
        let full = if d.z < 0.0 { 1.0 + d.z * d.z * 0.35 } else { 1.0 };
        crown + d * (crown_radii * vec3(bump * full, bump * full, 1.0) - radii * 0.92).max(Vec3::ZERO)
    };
    let mut clumps = vec![];
    // what a limb may aim at
    let mut leads: Vec<usize> = vec![];
    if k.masses[1] > 0 {
        let n = k.masses[0] + r.index(k.masses[1].saturating_sub(k.masses[0]) + 1);
        for (i, d) in spread(n, k.low, r.range(0.0, TAU)).into_iter().enumerate() {
            let d = (d + r.unit_vec3() * 0.2).normalize();
            let size = k.mass * h * r.range(0.8, 1.2) * (7.0 / n as f32).powf(0.35);
            let center = place_at(d, vec3(1.0, 1.0, 0.75) * size);
            let turn = Quat::from_rotation_arc(Vec3::Z, (d + Vec3::Z * 0.8).normalize_or(Vec3::Z));
            let m = ((k.clumps as f32 / n as f32 * (size / (k.mass * h)).powi(2)).round() as usize).clamp(2, 6);
            let first = r.range(0.0, TAU);
            leads.push(clumps.len());
            for j in 0..m {
                let e = if j == 0 { vec3(0.0, 0.0, 0.3) } else { let a = first + j as f32 / (m - 1) as f32 * TAU + r.range(-0.3, 0.3); vec3(a.cos(), a.sin(), r.range(-0.35, 0.1)) * 0.68 };
                let own = k.clump * h * r.range(0.82, 1.18) * if i == 0 && j == 0 { 1.08 } else { 1.0 };
                clumps.push(Clump { center: center + turn * e * vec3(1.0, 1.0, 0.75) * size, radii: vec3(1.0, 1.0, k.flat) * own, inner: false });
            }
        }
    } else {
        for (i, d) in spread(k.clumps, k.low, r.range(0.0, TAU)).into_iter().enumerate() {
            let radii = vec3(1.0, 1.0, k.flat) * k.clump * h * r.range(0.8, 1.22) * if i == 0 { 1.05 } else { 1.0 };
            leads.push(clumps.len());
            clumps.push(Clump { center: place_at((d + r.unit_vec3() * 0.17).normalize(), radii), radii, inner: false });
        }
    }
    for d in spread(k.inner, -0.3, r.range(0.0, TAU)) {
        let size = k.clump * h * 1.05;
        clumps.push(Clump { center: crown + d * crown_radii * 0.34, radii: vec3(1.0, 1.0, k.flat) * size, inner: true });
    }

    // ---- the trunk goes to the topmost tuft
    let foot = vec3(0.0, 0.0, -0.05 * h);
    let first = clumps[0].center;
    let points = curve(foot, (Vec3::Z + top / h * 1.5).normalize(), first, (first - foot).normalize().lerp(Vec3::Z, 0.4), k.gnarl * if k.fork > 0.0 { 0.9 } else { 0.42 }, k.clear, &mut r);
    let mut trunk = Limb { parent: None, at: 0.0, points, along: vec![], radii: vec![], level: 0, clump: Some(0), phase: 0.0 };
    trunk.measure();

    // ---- first the big limbs, as far from each other as they can be
    let mut plans: Vec<Plan> = vec![];
    let mut open: Vec<usize> = (1..clumps.len()).collect();
    let dir = |c: usize| ((clumps[c].center - crown) * vec3(1.0, 1.0, 0.45)).normalize_or(Vec3::Z);
    let mut chosen: Vec<usize> = vec![];
    let limbs = if k.fork > 0.0 { (k.limbs + r.index(3)).saturating_sub(1).max(2) } else { k.limbs };
    while chosen.len() < limbs && open.iter().any(|c| leads.contains(c)) {
        let best = open.iter().copied().filter(|c| leads.contains(c)).max_by(|a, b| {
            let near = |c: usize| chosen.iter().map(|o| dir(c).distance(dir(*o))).fold(3.0f32, f32::min) + dir(c).truncate().length() * 0.6;
            near(*a).total_cmp(&near(*b))
        }).unwrap();
        chosen.push(best);
        open.retain(|c| *c != best);
    }
    chosen.sort_by(|a, b| clumps[*a].center.z.total_cmp(&clumps[*b].center.z));
    let phases: Vec<f32> = { let mut v: Vec<f32> = (0..chosen.len()).map(|i| (i as f32 + 0.5) / chosen.len() as f32).collect(); for i in (1..v.len()).rev() { v.swap(i, r.index(i + 1)) } v };
    // each limb as it would run, to find the place for the next ones: (limb, points)
    let mut shape: Vec<Vec<Vec3>> = vec![trunk.points.clone()];
    let mut level = vec![0u8];
    let mut phase = vec![0.0f32];
    // the first limb of some trees begins at the height of a head, of others far above it
    let clear = k.clear * if k.fork > 0.0 { r.range(0.78, 1.3) } else { 1.0 };
    let mut lowest = clear * h;
    for (i, c) in chosen.iter().enumerate() {
        let to = clumps[*c].center;
        let out = to.truncate().length();
        let z = (to.z - out * (k.rise + r.range(-7.0, 7.0)).to_radians().tan()).max(lowest).min((k.crown[0] + 0.62 * (k.crown[1] - k.crown[0])) * h);
        // a trunk that splits has all its limbs close together
        let z = if k.fork > 0.0 { (clear + k.fork * (i as f32 + r.range(0.0, 0.7)) / chosen.len() as f32) * h } else { z };
        lowest = z + 0.03 * h;
        let n = trunk.points.iter().position(|p| p.z > z).unwrap_or(N - 1).max(1);
        let share = (trunk.along[n - 1] + (z - trunk.points[n - 1].z).max(0.0)) / trunk.length();
        plans.push(Plan { parent: 0, share, to, level: 1, clump: Some(*c), phase: phases[i], seed: r.next_u32() as u64 });
        let a = trunk.point(share * trunk.length());
        shape.push((0..N).map(|i| a.lerp(to, i as f32 / (N - 1) as f32)).collect());
        level.push(1);
        phase.push(phases[i]);
    }
    // ---- the other tufts join what is there, nearest first
    while !open.is_empty() {
        let mut best = (f32::MAX, 0, 0, 0);
        for (o, c) in open.iter().enumerate() {
            let to = clumps[*c].center;
            for (l, points) in shape.iter().enumerate() {
                let range = if l == 0 { N * 2 / 5..N * 9 / 10 } else { N / 4..N * 4 / 5 };
                for i in range {
                    let a = points[i];
                    if a.z < k.clear * h { continue }
                    let along = (points[(i + 1).min(N - 1)] - points[i - 1]).normalize_or(Vec3::Z);
                    let way = to - a;
                    let c = along.dot(way.normalize_or(Vec3::Z));
                    let cost = way.length() * (1.0 + 2.6 * (0.6 - c).max(0.0) + 3.0 * (c - 0.92).max(0.0)) + (a.z - to.z).max(0.0) * 1.5 + if l == 0 { 0.08 * h } else { 0.0 } + level[l] as f32 * 0.02 * h;
                    if cost < best.0 { best = (cost, o, l, i) }
                }
            }
        }
        let (_, o, l, i) = best;
        let c = open.remove(o);
        let to = clumps[c].center;
        let own = if l == 0 { r.f32() } else { phase[l] };
        plans.push(Plan { parent: l, share: i as f32 / (N - 1) as f32, to, level: level[l] + 1, clump: Some(c), phase: own, seed: r.next_u32() as u64 });
        let a = shape[l][i];
        shape.push((0..N).map(|i| a.lerp(to, i as f32 / (N - 1) as f32)).collect());
        level.push(level[l] + 1);
        phase.push(own);
    }
    // ---- twigs in every tuft
    let carriers: Vec<(usize, usize)> = std::iter::once((0, 0)).chain(plans.iter().enumerate().map(|(i, p)| (i + 1, p.clump.unwrap()))).collect();
    for (limb, c) in carriers {
        let b = &clumps[c];
        let from = shape[limb][N * 3 / 5];
        let out = (b.center - crown).normalize_or(Vec3::Z);
        let coming = (b.center - from).normalize_or(Vec3::Z);
        for (i, d) in spread(k.twigs, -0.75, r.range(0.0, TAU)).into_iter().enumerate() {
            let d = Quat::from_rotation_arc(Vec3::Z, (coming + out * 0.5).normalize_or(Vec3::Z)) * d;
            let to = b.center + d * b.radii * 0.62;
            let len = clumps[c].center.distance(shape[limb][0]).max(0.01);
            // twigs that go back leave earlier
            let back = 1.0 - (b.radii.x * (0.75 - 0.7 * d.dot(coming)) / len).clamp(0.03, 0.5);
            plans.push(Plan { parent: limb, share: back, to, level: TWIG, clump: Some(c), phase: phase[limb], seed: r.next_u32() as u64 + i as u64 });
        }
    }

    // ---- how much hangs on each piece decides how thick it is
    let count = plans.len() + 1;
    let own = |i: usize| if i > 0 && plans[i - 1].level == TWIG { 1.0 } else { k.twigs.max(2) as f32 * 0.5 };
    let mut load: Vec<f32> = (0..count).map(own).collect();
    for i in (1..count).rev() { load[plans[i - 1].parent] += load[i] }
    let power = (k.trunk / k.tip).ln() / load[0].ln();
    let mut kids: Vec<Vec<usize>> = vec![vec![]; count];
    for (i, p) in plans.iter().enumerate() { kids[p.parent].push(i + 1) }
    let thick = |i: usize, share: f32| -> f32 {
        // on the trunk the lowest limb decides, below it nothing changes much
        let hang: f32 = own(i) * (1.0 - 0.8 * share) + kids[i].iter().map(|c| load[*c] * (1.0 - smoothstep(plans[*c - 1].share - 0.04, plans[*c - 1].share + 0.07, share))).sum::<f32>();
        let slim = match if i == 0 { 0 } else { plans[i - 1].level } {
            // above its fork the trunk is a limb like the others
            0 => (1.0 - 0.12 * share) * (1.0 + (k.stout - 1.0) * smoothstep(k.clear + k.fork * 0.5, k.clear + k.fork + 0.12, share) * (1.0 - share)),
            1 => lerp(k.stout, 1.0, share),
            2 => lerp(1.0 + (k.stout - 1.0) * 0.5, 1.0, share),
            _ => 1.0,
        };
        // past its last branch it is a twig itself
        k.tip * h * lerp(hang.max(0.25).powf(power) * slim, 1.0, smoothstep(0.74, 1.0, share) * 0.92)
    };

    // ---- the shapes, parents first; branches on one parent keep out of each other's way
    let mut limbs: Vec<Limb> = vec![trunk];
    limbs[0].radii = limbs[0].along.iter().map(|a| thick(0, a / limbs[0].length())).collect();
    let mut place = vec![0.0f32; count];
    let heavy = if k.fork > 0.0 { 0.5 } else { 0.0 };
    for i in 0..count {
        if i > 0 {
            let p = &plans[i - 1];
            let mut r = Rng::new(p.seed);
            let parent = &limbs[p.parent];
            let a = parent.point(place[i]);
            let along = parent.direction(place[i]);
            let way = p.to - a;
            let toward = way.normalize_or(Vec3::Z);
            let twig = p.level == TWIG;
            let out = (along * k.hug + toward).normalize_or(toward);
            let end = (toward + Vec3::Z * if twig { k.lift * 0.5 } else { k.lift }).normalize_or(toward);
            let mut l = Limb { parent: Some(p.parent), at: place[i], points: curve(a, out, p.to, end, if twig { k.gnarl * 1.2 } else if p.level == 1 && k.fork > 0.0 { k.gnarl * 1.4 } else { k.gnarl }, 0.0, &mut r), along: vec![], radii: vec![], level: p.level, clump: p.clump, phase: p.phase };
            l.measure();
            let len = l.length();
            let most = parent.radius(place[i]) * 0.86;
            // a trunk that splits, splits into limbs and not into sticks
            let least = if p.level == 1 { most * heavy } else { 0.0 };
            l.radii = l.along.iter().map(|a| thick(i, a / len).max(least * (1.0 - 0.8 * a / len)).min(most)).collect();
            limbs.push(l);
        }
        let len = limbs[i].length();
        let mut order = kids[i].clone();
        order.sort_by(|a, b| plans[a - 1].share.total_cmp(&plans[b - 1].share));
        // half the room one needs on its parent
        let room = |c: usize| { let most = limbs[i].radius(plans[c - 1].share * len) * 0.86; thick(c, 0.0).clamp(if i == 0 { most * heavy } else { 0.0 }, most) * 2.0 };
        let mut at: Vec<f32> = order.iter().map(|c| plans[c - 1].share * len).collect();
        for j in 0..at.len() {
            let first = if j == 0 { if i == 0 { clear.min(k.clear) * h * 0.8 } else { limbs[i].radii[0] * 3.0 } } else { at[j - 1] + room(order[j - 1]) };
            at[j] = at[j].max(first + room(order[j]));
        }
        let mut last = len * 0.93;
        for j in (0..at.len()).rev() { at[j] = at[j].min(last - room(order[j])); last = at[j] - room(order[j]); }
        for (c, a) in order.iter().zip(at) { place[*c] = a.max(0.0) }
    }
    Skeleton { height: h, limbs, clumps, crown, crown_radii, form: Form::Crown, sprays: vec![] }
}
