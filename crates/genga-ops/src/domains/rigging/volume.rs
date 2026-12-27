//! Skin weights through the volume. The figure is filled with small cells, and the way from a bone to a cell leads only
//! through other cells: the brim of a hat is far from a raised arm, however near it is in a straight line. All shells
//! that lie on each other read the same cells and stay together.
//! The idea is Dionne and de Lasa's "Geodesic Voxel Binding" (2013).

use super::layers::{Anatomy, Zone, Zones, zone};
use super::*;
use crate::domains::anim::{FREE, Weights, finish};
use rayon::prelude::*;
use genga_geo::cells::{NONE, Next, Solid};
use std::collections::{BinaryHeap, HashMap, VecDeque};

/// How much more holds two cells together in the flesh than where two things touch. A hand lies on a coat with several
/// times the area of its wrist, so an arm needs more; a chin on the chest or a short neck does not bear that much.
const FLESH: u8 = 4;
const ARM: u8 = 10;
/// Cells along the longest side.
const CELLS: f32 = 128.0;

/// A mesh in the space of the skeleton: points and triangles.
pub(super) type Shape = (Vec<Vec3>, Vec<[u32; 3]>);

pub(super) fn shapes(s: &mut Session, job: &Job, place: Affine3A) -> Result<Vec<Shape>> {
    job.objects.iter().map(|n| {
        let t = place.inverse() * s.matrix_world(n)?;
        let m = s.doc.mesh_of(n)?;
        Ok((m.positions.iter().map(|p| t.transform_point3(*p)).collect(), m.triangulate().0.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect()))
    }).collect()
}

pub(super) struct Volume {
    solid: Solid,
    /// for each cell the sides where the surface runs between it and the next one
    skins: Vec<u8>,
    /// for each cell which part of the body it is, when that is known
    zone: Vec<Option<Zone>>,
    body: Anatomy,
}

/// A bone with the lines that hold: its own, those of small bones that count as part of it (a hand with its fingers),
/// the ways to the bones that hang on it (the pelvis between the hips, the skull below the ears), the heel of a foot.
/// Jaw, ears and the brim of a hat are thinner than the skull: they are limbs of their own on the same bone.
struct Limb {
    bone: u32,
    lines: Vec<(Vec3, Vec3)>,
    zone: Zone,
}

impl Volume {
    pub(super) fn new(shapes: &[Shape], zones: Option<&Zones>, body: &Anatomy) -> Volume {
        let list: Vec<_> = shapes.iter().map(|s| (&s.0[..], &s.1[..])).collect();
        let solid = Solid::clothed(&list, CELLS);
        let skins = if zones.is_none() { solid.skins(&list) } else { vec![0; solid.cells.len()] };
        let mut v = Volume { zone: vec![None; solid.cells.len()], solid, skins, body: body.clone() };
        let Some(zones) = zones else { return v };
        // what part of the body the surface is in each cell; from there inwards
        let mut votes: HashMap<u32, Vec<(Zone, u32)>> = HashMap::new();
        for (k, (at, tris)) in shapes.iter().enumerate() {
            for t in tris {
                let Some(z) = zones.face(k, t) else { continue };
                v.solid.over(t.map(|i| at[i as usize]), |c| {
                    let l = votes.entry(v.solid.index[c]).or_default();
                    match l.iter_mut().find(|l| l.0 == z) { Some(l) => l.1 += 1, None => l.push((z, 1)) }
                });
            }
        }
        let mut open = VecDeque::new();
        for i in 0..v.zone.len() as u32 {
            if let Some(l) = votes.get(&i) { v.zone[i as usize] = l.iter().max_by_key(|l| (l.1, l.0)).map(|l| l.0); open.push_back(i); }
        }
        while let Some(i) = open.pop_front() {
            for o in v.solid.sides(v.solid.cells[i as usize] as usize) {
                let o = v.solid.index[o];
                if o != NONE && v.zone[o as usize].is_none() { v.zone[o as usize] = v.zone[i as usize]; open.push_back(o); }
            }
        }
        v
    }
    /// May something lead from one cell to its neighbour? Not from a hand into the thigh that it touches.
    fn open(&self, a: usize, b: usize) -> bool {
        match (self.zone[a], self.zone[b]) { (Some(x), Some(y)) => x == y || self.body.meet(x, y, self.solid.middle(self.solid.cells[a] as usize)), _ => true }
    }

    /// For each cell the way to a limb through the body, where along a line it ends (0..1), and which line that is.
    fn reach(&self, l: &Limb) -> Vec<(f32, f32, u8)> {
        let good = |i: usize| self.zone[i].is_none_or(|z| self.body.joined(z, l.zone));
        // the straight way counts where it stays inside
        let far = 0.4 * self.solid.size;
        let mut out: Vec<(f32, f32, u8)> = (0..self.solid.cells.len()).into_par_iter().map(|i| {
            if !good(i) { return (f32::MAX, 0.0, 0); }
            let p = self.solid.middle(self.solid.cells[i] as usize);
            let mut best = (f32::MAX, 0.0, 0);
            for (k, (a, b)) in l.lines.iter().enumerate() {
                let d = *b - *a;
                let t = ((p - *a).dot(d) / d.length_squared().max(1e-20)).clamp(0.0, 1.0);
                let q = *a + d * t;
                let long = p.distance(q);
                if long >= best.0 || long > far { continue; }
                let parts = (long / (0.7 * self.solid.step)).ceil() as usize;
                let mut last = i;
                let clear = (1..=parts).all(|j| {
                    let c = self.solid.index[self.solid.place(p.lerp(q, j as f32 / parts as f32))];
                    c != NONE && (c as usize == last || self.open(last, c as usize)) && { last = c as usize; true }
                });
                if clear { best = (long, t, k as u8); }
            }
            best
        }).collect();
        if out.iter().all(|o| o.0 == f32::MAX) {
            // the bone lies outside: from the nearest cell on
            let (a, b) = l.lines[0];
            let way = |i: usize| self.solid.middle(self.solid.cells[i] as usize).distance(a.lerp(b, 0.5));
            let list = || 0..out.len();
            if let Some(i) = list().filter(|i| good(*i)).min_by(|x, y| way(*x).total_cmp(&way(*y))).or_else(|| list().min_by(|x, y| way(*x).total_cmp(&way(*y)))) { out[i] = (way(i), 0.5, 0); }
        }
        let near = self.solid.around();
        let mut heap: BinaryHeap<Next> = out.iter().enumerate().filter(|o| o.1.0 < f32::MAX).map(|(i, o)| Next(o.0, i as u32)).collect();
        while let Some(Next(k, i)) = heap.pop() {
            let i = i as usize;
            if k > out[i].0 { continue; }
            for d in &near {
                let o = self.solid.index[(self.solid.cells[i] as isize + d.0) as usize];
                if o == NONE { continue; }
                let o = o as usize;
                // steps of a grid are up to a twelfth too long
                let new = k + 0.96 * d.1;
                if new < out[o].0 && self.open(i, o) { out[o] = (new, out[i].1, out[i].2); heap.push(Next(new, o as u32)); }
            }
        }
        out
    }

    /// The bones that hold something, with their lines.
    fn limbs(&self, a: &Armature) -> Vec<Limb> {
        let holds = holders(a);
        let mut limbs: Vec<Limb> = vec![];
        for (i, b) in a.bones.values().enumerate().filter(|b| b.1.use_deform && holds[b.0] == b.0 as u32) {
            let name = a.bones.get_index(i).unwrap().0;
            let mut lines = vec![(b.head, b.tail)];
            for (k, c) in a.bones.values().enumerate().filter(|c| c.0 != i && c.1.use_deform) {
                let mine = holds[k] == i as u32;
                if mine && name.ends_with("Hand") { lines.push((c.head, c.tail)); }
                if !mine && c.parent.as_deref() == Some(name) && c.head.distance(b.tail) > 0.02 * self.solid.size {
                    lines.push((b.head.lerp(b.tail, 0.5), c.head));
                    // the back of an animal's head
                    if name == "head" { lines.push((b.head, c.head)); }
                }
            }
            if name == "Head" {
                // the jaw hangs in front of the joint; without it the chin would follow neck and chest
                let eyes: Vec<Vec3> = ["LeftEye", "RightEye"].iter().filter_map(|e| Some(a.bones.get(*e)?.head)).collect();
                let face = if eyes.is_empty() { b.head.lerp(b.tail, 0.4) - Vec3::Y * 0.35 * b.length() } else { eyes.iter().sum::<Vec3>() / eyes.len() as f32 };
                let jaw = vec3(b.head.x, b.head.y + 0.85 * (face.y - b.head.y), b.head.z);
                limbs.push(Limb { bone: i as u32, lines: vec![(b.head, jaw), (jaw, face)], zone: zone(name) });
                limbs.extend(self.sticks_out(b, face.z).into_iter().map(|l| Limb { bone: i as u32, lines: vec![l], zone: zone(name) }));
            }
            if name.ends_with("Foot") {
                // straight down from the ankle, and back to the heel
                let sole = b.head.with_z(b.tail.z);
                lines.extend([(b.head, sole), (sole, sole - (b.tail - sole) * 0.35)]);
            }
            limbs.push(Limb { bone: i as u32, lines, zone: zone(name) });
        }
        limbs
    }
    /// How thick the body is around each limb, from the cells at the surface that are nearest to it.
    fn thickness(&self, limbs: &[Limb], ways: &[Vec<(f32, f32, u8)>]) -> Vec<f32> {
        let near = self.solid.around();
        let skin: Vec<usize> = (0..self.solid.cells.len()).filter(|i| near.iter().any(|d| self.solid.index[(self.solid.cells[*i] as isize + d.0) as usize] == NONE)).collect();
        let mut thick = vec![1.0f32; limbs.len()];
        for _ in 0..3 {
            let mut found: Vec<Vec<f32>> = vec![vec![]; limbs.len()];
            for i in &skin {
                let (k, _) = (0..limbs.len()).map(|k| (k, ways[k][*i].0 / thick[k].sqrt())).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                let (d, t, line) = ways[k][*i];
                if (line > 0 || (0.05..0.95).contains(&t)) && d < f32::MAX { found[k].push(d); }
            }
            let new: Vec<f32> = found.iter_mut().map(|f| if f.len() < 8 { 0.0 } else { let m = f.len() * 2 / 5; *f.select_nth_unstable_by(m, f32::total_cmp).1 }).collect();
            let known: Vec<f32> = new.iter().copied().filter(|t| *t > 0.0).collect();
            let mean = if known.is_empty() { 0.05 * self.solid.size } else { known.iter().sum::<f32>() / known.len() as f32 };
            thick = new.iter().map(|t| if *t > 0.0 { t.clamp(0.2 * mean, 5.0 * mean) } else { mean }).collect();
        }
        thick
    }
    /// Tell head, arms, legs and trunk apart before any weights are known: each ends where its connection to the rest is
    /// thinnest, at the neck, or where an ear only touches the shoulder plate.
    pub(super) fn part(mut self, a: &Armature) -> Volume {
        let limbs = self.limbs(a);
        if limbs.is_empty() || self.solid.cells.is_empty() { return self; }
        let ways: Vec<Vec<(f32, f32, u8)>> = limbs.par_iter().map(|l| self.reach(l)).collect();
        let mut thick = self.thickness(&limbs, &ways);
        // a loose thing beside an arm makes it look thick, and it would swallow the jacket: how deep the bone lies in the
        // arm tells better
        let depth = self.solid.depth();
        for (l, r) in limbs.iter().zip(&mut thick).filter(|l| (2..=5).contains(&l.0.zone.0)) {
            let mut deep: Vec<f32> = [0.3, 0.5, 0.7].iter().filter_map(|t| { let c = self.solid.index[self.solid.place(l.lines[0].0.lerp(l.lines[0].1, *t))]; (c != NONE).then(|| depth[c as usize]) }).collect();
            deep.sort_by(f32::total_cmp);
            if let Some(d) = deep.get(deep.len() / 2) { *r = r.min(1.5 * d); }
        }
        let nearest = |i: usize, part: Option<u8>| (0..limbs.len()).filter(|k| part.is_none_or(|p| limbs[*k].zone.0 == p)).map(|k| (ways[k][i].0 / thick[k], k)).min_by(|a, b| a.0.total_cmp(&b.0));
        // what is certain: the cells well inside a limb and away from its ends
        let sure: Vec<Option<u8>> = (0..self.solid.cells.len()).map(|i| {
            let (d, k) = nearest(i, None)?;
            let (_, t, line) = ways[k][i];
            if d < 0.7 && (line > 0 || (0.25..0.75).contains(&t)) { return Some(limbs[k].zone.0); }
            // the ribs below the shoulder: much nearer to the spine than to the arm, for their thickness
            if limbs[k].zone.0 != 0 || d > 1.4 { return None; }
            let p = self.solid.middle(self.solid.cells[i] as usize);
            let arm = (0..limbs.len()).filter(|k| matches!(limbs[*k].zone.0, 2 | 3)).map(|k| (ways[k][i].0 / thick[k], k)).min_by(|a, b| a.0.total_cmp(&b.0))?;
            (arm.0 > 1.5 * d && p.z < limbs[arm.1].lines[0].0.z.max(limbs[arm.1].lines[0].1.z)).then_some(0)
        }).collect();
        let near: Vec<[u32; 6]> = self.solid.cells.iter().map(|c| self.solid.sides(*c as usize).map(|o| self.solid.index[o])).collect();
        let sides: Vec<(u8, Vec<bool>)> = [2u8, 3, 1, 4, 5].into_par_iter().filter(|p| sure.contains(&Some(*p))).map(|p| (p, narrowest(&near, &self.skins, if matches!(p, 2 | 3) { ARM } else { FLESH }, &sure.iter().map(|s| s.map(|s| s == p)).collect::<Vec<_>>()))).collect();
        self.zone = (0..self.solid.cells.len()).map(|i| {
            let part = sides.iter().find(|s| s.1[i]).map_or(0, |s| s.0);
            Some(nearest(i, Some(part)).filter(|n| n.0 < f32::MAX).map_or((part, false), |n| limbs[n.1].zone))
        }).collect();
        self
    }
    /// What sticks out of a head at the height of the eyes or above, to both sides and to the back: long ears, the brim
    /// of a hat. Lines from the middle of the head to the tips.
    fn sticks_out(&self, head: &Bone, eyes: f32) -> Vec<(Vec3, Vec3)> {
        let at = |i: usize| self.solid.middle(self.solid.cells[i] as usize);
        let middle = head.head.lerp(head.tail, 0.5);
        let start = middle.with_z(middle.z.max(eyes + 2.0 * self.solid.step));
        let Some(first) = (0..self.solid.cells.len()).filter(|i| at(*i).z > eyes).min_by(|a, b| at(*a).distance(start).total_cmp(&at(*b).distance(start))) else { return vec![] };
        let mut seen = vec![false; self.solid.cells.len()];
        seen[first] = true;
        let (mut open, mut tips) = (vec![first], [start; 3]);
        while let Some(i) = open.pop() {
            let p = at(i);
            for (tip, way) in tips.iter_mut().zip([Vec3::X, Vec3::NEG_X, Vec3::Y]) { if p.dot(way) > tip.dot(way) { *tip = p; } }
            for o in self.solid.sides(self.solid.cells[i] as usize) {
                let o = self.solid.index[o];
                if o != NONE && !seen[o as usize] && at(o as usize).z > eyes { seen[o as usize] = true; open.push(o as usize); }
            }
        }
        let long = 0.5 * head.head.distance(head.tail);
        tips.into_iter().map(|t| (vec3(start.x, start.y, t.z), t)).filter(|l| l.0.distance(l.1) > long).collect()
    }

    /// Weights for all meshes. `surface`: weights over the surface, they say how a hand is shared between its fingers.
    pub(super) fn skin(&self, a: &Armature, shapes: &[Shape], surface: &[Weights], zones: Option<&Zones>) -> Vec<Weights> {
        let holds = holders(a);
        let limbs = self.limbs(a);
        if limbs.is_empty() || self.solid.cells.is_empty() { return surface.iter().map(|w| Weights { rows: w.rows.clone(), far: w.far, held: w.held.clone() }).collect(); }
        let ways: Vec<Vec<(f32, f32, u8)>> = limbs.par_iter().map(|l| self.reach(l)).collect();
        let thick = self.thickness(&limbs, &ways);
        // where limbs meet, both are as thick as the thinner one: a chest does not reach around the neck
        let eps = 1e-3 * self.solid.size;
        let joint = |p: Vec3| limbs.iter().zip(&thick).filter(|(l, _)| l.lines[0].0.distance(p) < eps || l.lines[0].1.distance(p) < eps).map(|t| *t.1).fold(f32::MAX, f32::min);
        let ends: Vec<Vec<[f32; 2]>> = limbs.iter().zip(&thick).map(|(l, r)| l.lines.iter().enumerate().map(|(k, l)| [if k == 0 { joint(l.0) } else { *r }, joint(l.1).min(*r)]).collect()).collect();
        // as long as nobody knows what belongs together, a fat belly must not win a hand that touches it
        let mean = thick.iter().sum::<f32>() / thick.len() as f32;
        let measure = |k: usize, i: usize| {
            let (d, t, line) = ways[k][i];
            if d == f32::MAX { return f32::MAX; }
            let (r, e) = (thick[k], ends[k][line as usize]);
            let r = r + (e[0] - r) * (1.0 - t / 0.3).max(0.0) + (e[1] - r) * (1.0 - (1.0 - t) / 0.3).max(0.0);
            d / if zones.is_none() { (r * mean).sqrt() } else { r }
        };
        // the farther than the nearest bone, in thicknesses, the less
        let mut fields: Vec<Vec<f32>> = vec![vec![0.0; self.solid.cells.len()]; limbs.len()];
        let least: Vec<f32> = (0..self.solid.cells.len()).into_par_iter().map(|i| (0..limbs.len()).map(|k| measure(k, i)).fold(f32::MAX, f32::min)).collect();
        fields.par_iter_mut().enumerate().for_each(|(k, f)| {
            f.iter_mut().enumerate().for_each(|(i, w)| { let m = measure(k, i); if m < f32::MAX { *w = (-2.3 * (m - least[i])).exp() } });
        });
        let sum: Vec<f32> = (0..self.solid.cells.len()).into_par_iter().map(|i| fields.iter().map(|f| f[i]).sum::<f32>().max(1e-20)).collect();
        // what hangs far from the legs is a skirt: it follows the hips
        let hips = limbs.iter().position(|l| a.bones.get_index(l.bone as usize).unwrap().0 == "Hips");
        if let Some(h) = hips {
            let legs: Vec<usize> = (0..limbs.len()).filter(|k| matches!(limbs[*k].zone.0, 4 | 5)).collect();
            let far: Vec<f32> = (0..self.solid.cells.len()).into_par_iter().map(|i| {
                let q = legs.iter().map(|k| ways[*k][i].0 / thick[*k]).fold(f32::MAX, f32::min);
                let x = ((q - 1.8) / 0.8).clamp(0.0, 1.0);
                0.85 * x * x * (3.0 - 2.0 * x)
            }).collect();
            let mut moved = vec![0.0f32; far.len()];
            for k in &legs { fields[*k].iter_mut().zip(&far).zip(&mut moved).for_each(|((w, f), m)| { *m += *w * f; *w *= 1.0 - f; }); }
            fields[h].iter_mut().zip(&moved).for_each(|(w, m)| *w += m);
        }
        fields.par_iter_mut().for_each(|f| {
            f.iter_mut().zip(&sum).for_each(|(w, s)| *w /= s);
            if f.iter().all(|w| *w < 0.01) { return; }
            // soft enough that a thin bone, a collarbone, can turn far without tearing the skin
            for _ in 0..12 {
                let new: Vec<f32> = (0..f.len()).map(|i| {
                    let (mut s, mut n) = (f[i], 1.0);
                    for o in self.solid.sides(self.solid.cells[i] as usize) { let o = self.solid.index[o]; if o != NONE && self.open(i, o as usize) { s += f[o as usize]; n += 1.0; } }
                    s / n
                }).collect();
                *f = new;
            }
        });
        shapes.iter().enumerate().zip(surface).map(|((k, (at, _)), old)| {
            let rows = at.par_iter().enumerate().map(|(v, p)| {
                let list = self.cells_at(*p, |i| zones.is_none_or(|z| z.may(k, v, self.zone[i], *p, &self.body)));
                let mut held: Vec<(u32, f32)> = vec![];
                for (l, f) in limbs.iter().zip(&fields) {
                    let w: f32 = list.iter().map(|(i, s)| f[*i] * s).sum();
                    match held.iter_mut().find(|h| h.0 == l.bone) { Some(h) => h.1 += w, None => held.push((l.bone, w)) }
                }
                let mut row: Vec<(u32, f32)> = vec![];
                for (bone, w) in held.into_iter().filter(|h| h.1 >= 1e-3) {
                    // a hand and its fingers
                    let of: Vec<&(u32, f32)> = old.rows[v].iter().filter(|r| holds[r.0 as usize] == bone).collect();
                    let all: f32 = of.iter().map(|r| r.1).sum();
                    if all > 0.0 { row.extend(of.iter().map(|r| (r.0, w * r.1 / all))) } else { row.push((bone, w)) }
                }
                if row.is_empty() { old.rows[v].clone() } else { finish(row, 4) }
            }).collect();
            Weights { rows, far: old.far, held: old.held.clone() }
        }).collect()
    }
    /// The solid cells around a point with their shares.
    fn cells_at(&self, p: Vec3, good: impl Fn(usize) -> bool) -> Vec<(usize, f32)> {
        let q = (p - self.solid.min) / self.solid.step - 0.5;
        let base = q.floor();
        let f = q - base;
        let cell = |d: [i32; 3]| {
            let c: [i32; 3] = std::array::from_fn(|i| base[i] as i32 + d[i]);
            if (0..3).any(|i| c[i] < 0 || c[i] >= self.solid.n[i] as i32) { return None; }
            let i = self.solid.index[self.solid.at(c.map(|x| x as usize))];
            (i != NONE && good(i as usize)).then_some(i as usize)
        };
        let mut out: Vec<(usize, f32)> = (0..8).filter_map(|k| {
            let d = [k & 1, k >> 1 & 1, k >> 2];
            Some((cell(d)?, (0..3).map(|i| if d[i] == 1 { f[i] } else { 1.0 - f[i] }).product::<f32>()))
        }).filter(|c| c.1 > 1e-4).collect();
        if out.is_empty() {
            for k in 0..216 {
                let d = [k % 6 - 2, k / 6 % 6 - 2, k / 36 - 2];
                let way = vec3(d[0] as f32, d[1] as f32, d[2] as f32).distance(f);
                if let Some(i) = cell(d) { out.push((i, 1.0 / (0.1 + way.powi(4)))); }
            }
        }
        let sum: f32 = out.iter().map(|c| c.1).sum();
        out.iter_mut().for_each(|c| c.1 /= sum);
        out
    }

    /// Hard parts follow one bone whole, and the skin at their rim goes with them for a short way, so that nothing opens
    /// there. The farther the rim is from the joint, the longer that way is. A shoulder plate or a collar only lies on
    /// the trunk and pulls hardly anything there.
    pub(super) fn stiffen(&self, a: &Armature, shapes: &[Shape], fixed: &[Vec<u32>], zones: Option<&Zones>, w: &mut [Weights]) {
        let mut from: Vec<(f32, u32, f32)> = vec![(f32::MAX, NONE, 0.0); self.solid.cells.len()];
        let mut heap = BinaryHeap::new();
        for ((at, tris), fixed) in shapes.iter().zip(fixed) {
            for t in tris {
                let bone = fixed[t[0] as usize];
                if bone == FREE || t.iter().any(|v| fixed[*v as usize] != bone) { continue; }
                let b = &a.bones[bone as usize];
                let p = t.map(|v| at[v as usize]);
                let parts = (p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0])) / (0.6 * self.solid.step)).ceil().clamp(1.0, 2000.0) as usize;
                for i in 0..=parts {
                    for j in 0..=parts - i {
                        let q = p[0] + (p[1] - p[0]) * (i as f32 / parts as f32) + (p[2] - p[0]) * (j as f32 / parts as f32);
                        let c = self.solid.index[self.solid.place(q)];
                        if c == NONE || from[c as usize].0 == 0.0 { continue; }
                        let turn = q.distance(b.head).min(q.distance(b.tail));
                        from[c as usize] = (0.0, bone, (0.9 * turn).clamp(0.03 * self.solid.size, 0.1 * self.solid.size));
                        heap.push(Next(0.0, c));
                    }
                }
            }
        }
        if heap.is_empty() { return; }
        let of: Vec<Zone> = a.bones.keys().map(|b| zone(b)).collect();
        let near = self.solid.around();
        while let Some(Next(k, i)) = heap.pop() {
            let i = i as usize;
            let (d, bone, band) = from[i];
            if k > d { continue; }
            for n in &near {
                let o = self.solid.index[(self.solid.cells[i] as isize + n.0) as usize];
                if o == NONE { continue; }
                let (o, new) = (o as usize, k + 0.96 * n.1);
                let part = of[bone as usize].0;
                let band = if matches!(part, 1..=3) && self.zone[o].is_some_and(|z| z.0 != part) { band.min(0.015 * self.solid.size) } else { band };
                if new < from[o].0 && new < band + 2.0 * self.solid.step && self.open(i, o) && self.zone[o].is_none_or(|z| self.body.joined(z, of[bone as usize])) {
                    from[o] = (new, bone, band);
                    heap.push(Next(new, o as u32));
                }
            }
        }
        for (k, ((at, _), fixed)) in shapes.iter().zip(fixed).enumerate() {
            w[k].rows.par_iter_mut().enumerate().for_each(|(v, row)| {
                let p = &at[v];
                if fixed[v] != FREE { *row = vec![(fixed[v], 1.0)]; return; }
                let mut list = self.cells_at(*p, |i| from[i].1 != NONE && zones.is_none_or(|z| z.may(k, v, self.zone[i], *p, &self.body)));
                list.sort_by(|a, b| b.1.total_cmp(&a.1));
                let Some(first) = list.first() else { return };
                let (_, bone, band) = from[first.0];
                // skin that belongs to another part of the body only lies beside the plate: ribs do not follow a raised arm
                let part = zone(a.bones.get_index(bone as usize).unwrap().0).0;
                if matches!(part, 1..=3) && zones.is_some_and(|z| !z.of[k][v].is_empty() && z.of[k][v].iter().all(|z| z.0 != part)) { return; }
                let d: f32 = list.iter().map(|(i, s)| from[*i].0 * s).sum();
                let x = 1.0 - ((d - self.solid.step) / band).clamp(0.0, 1.0);
                let share = x * x * (3.0 - 2.0 * x);
                if share < 1e-3 { return; }
                row.iter_mut().for_each(|r| r.1 *= 1.0 - share);
                match row.iter_mut().find(|r| r.0 == bone) { Some(r) => r.1 += share, None => row.push((bone, share)) }
                row.retain(|r| r.1 > 1e-3);
                row.sort_by(|a, b| b.1.total_cmp(&a.1));
                row.truncate(4);
                let sum: f32 = row.iter().map(|r| r.1).sum();
                row.iter_mut().for_each(|r| r.1 /= sum);
            });
        }
    }
}

/// Which cells stay with the seeds that are `true` when they are cut off from those that are `false` with the smallest
/// possible cut. As much flows from one to the other as fits through (Dinic); what the source still reaches is its side.
fn narrowest(near: &[[u32; 6]], skins: &[u8], flesh: u8, seed: &[Option<bool>]) -> Vec<bool> {
    // a hand that touches a coat holds on to it less than on to its arm
    let mut fits: Vec<[u8; 6]> = skins.iter().map(|s| std::array::from_fn(|d| if s >> d & 1 == 1 { 1 } else { flesh })).collect();
    let from: Vec<u32> = (0..near.len() as u32).filter(|i| seed[*i as usize] == Some(true)).collect();
    loop {
        let mut level = vec![NONE; near.len()];
        from.iter().for_each(|i| level[*i as usize] = 0);
        let (mut open, mut arrived) = (VecDeque::from(from.clone()), false);
        while let Some(i) = open.pop_front() {
            for (o, k) in near[i as usize].iter().zip(fits[i as usize]) {
                if *o == NONE || k == 0 || level[*o as usize] != NONE { continue; }
                level[*o as usize] = level[i as usize] + 1;
                if seed[*o as usize] == Some(false) { arrived = true } else { open.push_back(*o) }
            }
        }
        if !arrived { return level.iter().map(|l| *l != NONE).collect(); }
        let mut next = vec![0u8; near.len()];
        for s in &from {
            let (mut path, mut i) = (vec![], *s as usize);
            loop {
                if seed[i] == Some(false) {
                    for (c, d) in path.drain(..) { let c: usize = c; let d: usize = d; fits[c][d] -= 1; fits[near[c][d] as usize][d ^ 1] += 1; }
                    i = *s as usize;
                    continue;
                }
                let d = next[i] as usize;
                if d < 6 {
                    let o = near[i][d];
                    if o != NONE && fits[i][d] > 0 && level[o as usize] == level[i] + 1 { path.push((i, d)); i = o as usize } else { next[i] += 1 }
                } else {
                    let Some((back, _)) = path.pop() else { break };
                    i = back;
                    next[i] += 1;
                }
            }
        }
    }
}
/// A sole stays on the ground while the shin turns above it: from the ankle down the shin lets go, and at the height of
/// the ball of the foot it holds nothing any more.
pub(super) fn soles(a: &Armature, shapes: &[Shape], fixed: &[Vec<u32>], w: &mut [Weights]) {
    for side in ["Left", "Right"] {
        let [Some(shin), Some(foot)] = ["LowerLeg", "Foot"].map(|n| a.bones.get_index_of(&format!("{side}{n}"))) else { continue };
        let (top, low) = (a.bones[foot].head.z, a.bones[foot].tail.z);
        for (((at, _), fixed), w) in shapes.iter().zip(fixed).zip(&mut *w) {
            w.rows.par_iter_mut().enumerate().filter(|(v, _)| fixed[*v] == FREE && at[*v].z < top).for_each(|(v, row)| {
                let Some(k) = row.iter().position(|r| r.0 == shin as u32) else { return };
                let x = ((at[v].z - low) / (top - low).max(1e-6)).clamp(0.0, 1.0);
                let gone = row[k].1 * (1.0 - x * x * (3.0 - 2.0 * x));
                row[k].1 -= gone;
                match row.iter_mut().find(|r| r.0 == foot as u32) { Some(r) => r.1 += gone, None => row.push((foot as u32, gone)) }
                row.retain(|r| r.1 > 1e-3);
                row.sort_by(|a, b| b.1.total_cmp(&a.1));
                row.truncate(4);
            });
        }
    }
}

/// For each bone the one that stands for it in the volume: the hand for its fingers, the head for eyes and jaw.
fn holders(a: &Armature) -> Vec<u32> {
    (0..a.bones.len()).map(|i| {
        let small = |n: &str| { let n = n.to_lowercase(); ["thumb", "index", "middle", "ring", "little", "eye", "jaw"].iter().any(|k| n.contains(k)) };
        let mut at = i;
        while small(a.bones.get_index(at).unwrap().0) {
            match a.bones[at].parent.as_ref().and_then(|p| a.bones.get_index_of(p)) { Some(p) => at = p, None => break }
        }
        if a.bones[at].use_deform { at as u32 } else { i as u32 }
    }).collect()
}
