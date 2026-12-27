//! Automatic skin weights.
//!
//! Every vertex first gets the bone it belongs to: the nearest one, measured in thicknesses of the body part around the
//! bone and with a penalty for ways that lead through the air. Then those labels spread over the surface like
//! heat that each vertex exchanges with its bone, so a joint bends over about the thickness of the limb and
//! nothing jumps the gap between two legs.

use super::body;
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Method {
    Heat,
    Rigid,
    Envelope,
    Keep,
    Empty,
}
pub(super) struct Part {
    /// mesh -> armature space
    pub to_rig: Affine3A,
    pub mesh: Arc<Mesh>,
}
pub(crate) struct Weights {
    /// per vertex: bone and weight, strongest first
    pub rows: Vec<Vec<(u32, f32)>>,
    /// no bone anywhere near
    pub far: bool,
    /// per vertex: belongs to something that is held in a hand
    pub held: Vec<bool>,
}
/// A vertex that no bone holds, in the lists of fixed vertices.
pub(crate) const FREE: u32 = u32::MAX;

/// All parts as one surface; vertices in the same place are one, whatever part they come from.
struct Skin {
    points: Vec<Vec3>,
    normals: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    /// for each part, its vertices' numbers here
    verts: Vec<Vec<u32>>,
    size: f32,
}
fn skin(parts: &[Part]) -> Skin {
    let mut b = Aabb::EMPTY;
    let at: Vec<Vec<Vec3>> = parts.iter().map(|p| p.mesh.positions.iter().map(|v| p.to_rig.transform_point3(*v)).collect()).collect();
    at.iter().flatten().for_each(|p| b.add(*p));
    let size = if b.is_empty() { 1.0 } else { b.size().max_element().max(1e-6) };
    let grid = 1.0 / (size * 2e-5);
    let mut points = vec![];
    let mut index = std::collections::HashMap::<[i32; 3], u32>::with_capacity(at.iter().map(|a| a.len()).sum());
    let verts: Vec<Vec<u32>> = at.iter().map(|a| a.iter().map(|p| {
        *index.entry(((*p - b.min) * grid).round().to_array().map(|x| x as i32)).or_insert_with(|| { points.push(*p); points.len() as u32 - 1 })
    }).collect()).collect();
    let mut tris = vec![];
    for (p, v) in parts.iter().zip(&verts) {
        let flip = p.to_rig.matrix3.determinant() < 0.0;
        for t in p.mesh.triangulate().0 {
            let mut t = t.map(|c| v[p.mesh.corner_verts[c as usize] as usize]);
            if flip { t.swap(1, 2) }
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] { tris.push(t) }
        }
    }
    let mut normals = vec![Vec3::ZERO; points.len()];
    for t in &tris {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a);
        t.iter().for_each(|i| normals[*i as usize] += n);
    }
    normals.iter_mut().for_each(|n| *n = n.normalize_or_zero());
    Skin { points, normals, tris, verts, size }
}

struct Limb {
    bone: u32,
    head: Vec3,
    tail: Vec3,
}
impl Limb {
    /// distance, and where along the bone (0..1)
    fn distance(&self, p: Vec3) -> (f32, f32) {
        let d = self.tail - self.head;
        let t = ((p - self.head).dot(d) / d.length_squared().max(1e-20)).clamp(0.0, 1.0);
        (p.distance(self.head + d * t), t)
    }
}
/// Bones that are pulled between other bones only move what clearly belongs to them.
fn limbs(a: &Armature, bones: &[usize]) -> (Vec<Limb>, Vec<Limb>) {
    let roles = body::roles_of(a);
    let is_eye = |n: &str| roles.iter().any(|(r, b)| b == n && r.ends_with("Eye"));
    let limb = |i: &usize| {
        let b = &a.bones[*i];
        Limb { bone: *i as u32, head: b.head, tail: b.tail }
    };
    let (eyes, rest): (Vec<usize>, Vec<usize>) = bones.iter().partition(|i| is_eye(a.bones.get_index(**i).unwrap().0));
    if rest.is_empty() { (eyes.iter().map(limb).collect(), vec![]) } else { (rest.iter().map(limb).collect(), eyes.iter().map(limb).collect()) }
}

/// The bone (or bones, when there is a tie) a vertex belongs to and its distance.
#[derive(Clone, Copy, Default)]
struct Label {
    limbs: [u32; 2],
    distance: f32,
    /// how much of the way to the bone leads through the air
    gap: f32,
}
/// `thick`: how thick the body is around each bone.
fn labels(s: &Skin, limbs: &[Limb], thick: &[f32], bvh: &MeshBvh) -> Vec<Label> {
    let mean = thick.iter().sum::<f32>() / thick.len() as f32;
    let own: Vec<f32> = thick.iter().map(|t| (mean / t).sqrt()).collect();
    let eps = s.size * 1e-4;
    // bones that meet measure alike at their joint, or the thicker one would reach around it
    let joint = |p: Vec3| {
        let (sum, n) = limbs.iter().zip(&own).filter(|(l, _)| l.head.distance(p) < eps || l.tail.distance(p) < eps).fold((0.0, 0.0), |a, (_, k)| (a.0 + k, a.1 + 1.0));
        sum / n
    };
    let ends: Vec<[f32; 2]> = limbs.iter().map(|l| [joint(l.head), joint(l.tail)]).collect();
    let scale = |i: usize, t: f32| {
        let [a, b] = ends[i];
        own[i] + (a - own[i]) * (1.0 - t / 0.3).max(0.0) + (b - own[i]) * (1.0 - (1.0 - t) / 0.3).max(0.0)
    };
    (0..s.points.len()).into_par_iter().map_init(Vec::new, |order: &mut Vec<(f32, u32)>, v| {
        let (p, n) = (s.points[v], s.normals[v]);
        order.clear();
        order.extend(limbs.iter().enumerate().map(|(i, l)| { let (d, t) = l.distance(p); (d * scale(i, t), i as u32) }));
        // only the nearest dozen can win
        let few = order.len().min(12);
        if few < order.len() {
            order.select_nth_unstable_by(few, |a, b| a.0.total_cmp(&b.0));
        }
        order[..few].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = [(f32::INFINITY, 0u32); 2];
        let mut gap = 0.0;
        // where two bones meet both ends are equally near: the one on the vertex's side of the joint wins
        let turned_away = |i: u32| {
            let l = &limbs[i as usize];
            let t = l.distance(p).1;
            let (end, d) = if t > 0.5 { (l.tail, l.head - l.tail) } else { (l.head, l.tail - l.head) };
            -(p - end).normalize_or_zero().dot(d.normalize_or_zero())
        };
        for &(raw, i) in &order[..few] {
            if raw * 0.99 > best[0].0 * 1.005 {
                break;
            }
            let l = &limbs[i as usize];
            let (d, t) = l.distance(p);
            let through = air(bvh, p, n, l.head.lerp(l.tail, t), d, eps);
            let mut cost = raw + through * scale(i as usize, t) * 6.0;
            if t <= 0.0 || t >= 1.0 { cost *= 1.0 + 0.01 * turned_away(i) }
            if cost < best[0].0 {
                gap = through;
                best = [(cost, i), best[0]];
            } else if cost < best[1].0 {
                best[1] = (cost, i);
            }
        }
        let tie = best[1].0 <= best[0].0 * 1.003;
        Label { limbs: [best[0].1, if tie { best[1].1 } else { best[0].1 }], distance: limbs[best[0].1 as usize].distance(p).0.max(eps), gap }
    }).collect()
}
/// Things that are held or hang from the head go with the hand or the head, whatever bone is nearer.
/// Which points are held by a hand comes back.
fn reattach(a: &Armature, s: &Skin, limbs: &[Limb], thick: &[f32], labels: &mut [Label]) -> Vec<bool> {
    use super::held::{self, Guess, HANDS, HEAD, NONE};
    let roles = body::roles_of(a);
    let role: Vec<&str> = limbs.iter().map(|l| roles.iter().find(|(_, b)| a.bones.get_index_of(*b) == Some(l.bone as usize)).map_or("", |(r, _)| &**r)).collect();
    let part = |r: &str| match r {
        "head" | "neck" | "jaw" => HEAD,
        r if r.ends_with("Hand") || ["Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|f| r.contains(f)) => HANDS[r.starts_with("right") as usize],
        r if r.ends_with("Leg") || r.ends_with("Foot") || r.ends_with("Toes") => if r.starts_with("left") { 3 } else { 4 },
        r if r.ends_with("Arm") || r.ends_with("Shoulder") => if r.starts_with("left") { 5 } else { 6 },
        _ => 7,
    };
    let part: Vec<u8> = role.iter().map(|r| part(r)).collect();
    let find = |r: &str| role.iter().position(|q| *q == r).map(|i| i as u32);
    let bone = [find("leftHand"), find("rightHand"), find("head")];
    let mut held_by = vec![false; labels.len()];
    if bone.iter().all(|b| b.is_none()) {
        return held_by;
    }
    let guess: Vec<Guess> = labels.iter().map(|l| {
        let i = l.limbs[0] as usize;
        let loose = l.gap > (0.4 * thick[i]).min(0.008 * s.size);
        Guess { part: part[i], sure: !loose && l.distance < 1.7 * thick[i], loose }
    }).collect();
    let new = held::find(&s.points, &s.tris, &guess, s.size);
    for ((l, n), h) in labels.iter_mut().zip(new).zip(&mut held_by).filter(|((_, n), _)| *n != NONE) {
        if let Some(b) = bone[n as usize] {
            *h = n != HEAD && l.limbs[0] != b;
            *l = Label { limbs: [b; 2], distance: l.distance.min(0.5 * thick[b as usize]), gap: l.gap };
        }
    }
    held_by
}
/// How much of the way from a surface point to a bone leads through the air, between leaving
/// the body and entering it again.
fn air(bvh: &MeshBvh, p: Vec3, n: Vec3, to: Vec3, d: f32, eps: f32) -> f32 {
    if d < eps * 4.0 {
        return 0.0;
    }
    let dir = (to - p) / d;
    let mut out = (dir.dot(n) > 0.05).then_some(0.0);
    let mut gap = 0.0;
    let mut at = eps;
    for _ in 0..16 {
        let Some(h) = bvh.ray(p + dir * at, dir, d - at) else { break };
        let t = at + h.distance;
        if h.normal.dot(dir) > 0.0 {
            out = out.or(Some(t));
        } else if let Some(o) = out.take() {
            gap += t - o;
        }
        at = t + eps;
        if at >= d { break }
    }
    gap
}
/// Half the thickness around each bone, from the vertices beside it.
fn thickness(s: &Skin, limbs: &[Limb], labels: &[Label]) -> Vec<f32> {
    let mut near: Vec<Vec<f32>> = vec![vec![]; limbs.len()];
    for (p, l) in s.points.iter().zip(labels) {
        let i = l.limbs[0] as usize;
        let (d, t) = limbs[i].distance(*p);
        if (0.05..0.95).contains(&t) { near[i].push(d) }
    }
    let mut out: Vec<f32> = near.iter_mut().map(|d| if d.len() < 8 { 0.0 } else { let m = d.len() / 4; *d.select_nth_unstable_by(m, f32::total_cmp).1 }).collect();
    let known: Vec<f32> = out.iter().copied().filter(|t| *t > 0.0).collect();
    let mean = if known.is_empty() { s.size * 0.05 } else { known.iter().sum::<f32>() / known.len() as f32 };
    out.iter_mut().for_each(|t| *t = if *t > 0.0 { t.clamp(mean * 0.1, mean * 10.0) } else { mean });
    out
}

/// Surface neighbours with cotangent weights, and the area of each vertex.
struct Links {
    start: Vec<u32>,
    to: Vec<(u32, f32)>,
    area: Vec<f32>,
}
fn links(s: &Skin) -> Links {
    let n = s.points.len();
    let mut area = vec![0.0; n];
    let mut e: Vec<(u32, u32, f32)> = Vec::with_capacity(s.tris.len() * 6);
    for t in &s.tris {
        let p = t.map(|i| s.points[i as usize]);
        let twice = (p[1] - p[0]).cross(p[2] - p[0]).length().max(1e-20);
        for k in 0..3 {
            let (a, b, c) = (k, (k + 1) % 3, (k + 2) % 3);
            area[t[a] as usize] += twice / 6.0;
            // blunt corners would make weights leave 0..1
            let cot = ((p[a] - p[c]).dot(p[b] - p[c]) / twice).clamp(0.02, 20.0) * 0.5;
            e.push((t[a], t[b], cot));
            e.push((t[b], t[a], cot));
        }
    }
    e.par_sort_unstable_by_key(|x| (x.0, x.1));
    let mut to: Vec<(u32, f32)> = Vec::with_capacity(e.len() / 2);
    let mut start = vec![0u32; n + 1];
    let mut last = (u32::MAX, u32::MAX);
    for (a, b, w) in e {
        if (a, b) == last {
            to.last_mut().unwrap().1 += w;
        } else {
            to.push((b, w));
            start[a as usize + 1] += 1;
            last = (a, b);
        }
    }
    for i in 0..n { start[i + 1] += start[i] }
    Links { start, to, area }
}
impl Links {
    fn of(&self, v: usize) -> &[(u32, f32)] {
        &self.to[self.start[v] as usize..self.start[v + 1] as usize]
    }
}

/// Solve (L + M H) w = M H p for one bone on the vertices where it can matter.
fn spread(s: &Skin, k: &Links, labels: &[Label], limb: &Limb, me: u32) -> Vec<(u32, f32)> {
    let share = |l: &Label| if l.limbs[0] == l.limbs[1] { (l.limbs[0] == me) as u32 as f32 } else { l.limbs.contains(&me) as u32 as f32 * 0.5 };
    let list: Vec<u32> = (0..s.points.len() as u32).filter(|v| {
        let l = &labels[*v as usize];
        share(l) > 0.0 || limb.distance(s.points[*v as usize]).0 < 3.5 * l.distance
    }).collect();
    if !list.iter().any(|v| share(&labels[*v as usize]) > 0.0) {
        return vec![];
    }
    let mut place = vec![u32::MAX; s.points.len()];
    list.iter().enumerate().for_each(|(i, v)| place[*v as usize] = i as u32);
    let n = list.len();
    let mut start = Vec::with_capacity(n + 1);
    let mut near: Vec<(u32, f32)> = vec![];
    let (mut diag, mut rhs, mut x) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
    start.push(0);
    for (i, &v) in list.iter().enumerate() {
        let l = &labels[v as usize];
        let hold = (3.0 * k.area[v as usize] / (l.distance * l.distance)).max(1e-12);
        let mut sum = 0.0;
        for &(o, w) in k.of(v as usize) {
            sum += w;
            if place[o as usize] != u32::MAX { near.push((place[o as usize], w)) }
        }
        start.push(near.len());
        diag[i] = sum + hold;
        x[i] = share(l);
        rhs[i] = hold * x[i];
    }
    let apply = |x: &[f32], out: &mut [f32]| (0..n).for_each(|i| out[i] = diag[i] * x[i] - near[start[i]..start[i + 1]].iter().map(|(o, w)| w * x[*o as usize]).sum::<f32>());
    // conjugate gradients with a diagonal preconditioner
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a * b) as f64).sum::<f64>();
    let mut q = vec![0.0; n];
    apply(&x, &mut q);
    let mut r: Vec<f32> = rhs.iter().zip(&q).map(|(b, q)| b - q).collect();
    let mut z: Vec<f32> = r.iter().zip(&diag).map(|(r, d)| r / d).collect();
    let mut p = z.clone();
    let mut rz = dot(&r, &z);
    let goal = dot(&rhs, &rhs.iter().zip(&diag).map(|(r, d)| r / d).collect::<Vec<_>>()) * 1e-7;
    for _ in 0..400 {
        if rz <= goal || rz <= 0.0 { break }
        apply(&p, &mut q);
        let a = (rz / dot(&p, &q).max(1e-300)) as f32;
        for i in 0..n {
            x[i] += a * p[i];
            r[i] -= a * q[i];
            z[i] = r[i] / diag[i];
        }
        let new = dot(&r, &z);
        let b = (new / rz) as f32;
        rz = new;
        for i in 0..n { p[i] = z[i] + b * p[i] }
    }
    list.into_iter().zip(x).filter(|(_, w)| *w > 0.005).collect()
}

/// Which connected piece each vertex belongs to.
pub(crate) fn pieces(n: usize, links: impl Iterator<Item = (u32, u32)>) -> Vec<u32> {
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let mut up: Vec<u32> = (0..n as u32).collect();
    for (a, b) in links {
        let (a, b) = (top(&mut up, a), top(&mut up, b));
        up[a.max(b) as usize] = a.min(b);
    }
    (0..n as u32).map(|i| top(&mut up, i)).collect()
}
fn boxes(points: &[Vec3], piece: &[u32]) -> IndexMap<u32, (Aabb, Vec<u32>)> {
    let mut out: IndexMap<u32, (Aabb, Vec<u32>)> = IndexMap::new();
    for (i, p) in piece.iter().enumerate() {
        let e = out.entry(*p).or_insert((Aabb::EMPTY, vec![]));
        e.0.add(points[i]);
        e.1.push(i as u32);
    }
    out
}
/// At most `max` bones, the faint ones faded out, 1 in all.
pub(crate) fn finish(mut row: Vec<(u32, f32)>, max: usize) -> Vec<(u32, f32)> {
    // equal shares stay equal, faint pulls from far away fade
    row.iter_mut().for_each(|w| w.1 = w.1 * w.1.sqrt());
    row.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    // take the first that falls out off all others: no jump where two bones swap places in the ranking
    let out = row.get(max).map_or(0.0, |w| w.1).max(0.01 * row.iter().map(|w| w.1).sum::<f32>());
    row.truncate(max);
    if row.first().is_some_and(|w| w.1 > out) {
        row.iter_mut().for_each(|w| w.1 -= out);
        row.retain(|w| w.1 > 0.0);
    }
    let sum: f32 = row.iter().map(|w| w.1).sum();
    row.iter_mut().for_each(|w| w.1 /= sum);
    row
}

/// Weights for each part. `bones`: which bones may move something; at most `max` per vertex. `hands`: things
/// may be held in them. `fixed`: for each
/// part and vertex the one bone that holds it whole, or [`FREE`]; the skin around it follows softly.
pub(super) fn weights(a: &Armature, bones: &[usize], parts: &[Part], method: Method, max: usize, hands: bool, fixed: Option<&[Vec<u32>]>) -> Vec<Weights> {
    let (limbs, eyes) = limbs(a, bones);
    let rig = Arc::new(a.clone());
    let [left, front, up] = body::Body::new(a, &genga_eval::Skeleton::new(&rig)).directions();
    if method == Method::Rigid {
        return parts.iter().map(|p| rigid(p, &limbs)).collect();
    }
    let s = skin(parts);
    let bvh = MeshBvh::new(&Mesh::from_polygons(s.points.clone(), &s.tris, &[]).unwrap_or_default());
    let mut thick = vec![1.0; limbs.len()];
    let mut l = labels(&s, &limbs, &thick, &bvh);
    for _ in 0..2 {
        thick = thickness(&s, &limbs, &l);
        l = labels(&s, &limbs, &thick, &bvh);
    }
    let held = if method == Method::Heat && hands { reattach(a, &s, &limbs, &thick, &mut l) } else { vec![false; l.len()] };
    let mut stiff = vec![FREE; s.points.len()];
    for (verts, f) in s.verts.iter().zip(fixed.unwrap_or(&[])) {
        for (v, b) in verts.iter().zip(f).filter(|(_, b)| **b != FREE) {
            if let Some(i) = limbs.iter().position(|l| l.bone == *b) {
                stiff[*v as usize] = *b;
                l[*v as usize] = Label { limbs: [i as u32; 2], distance: s.size * 1e-3, gap: 0.0 };
            }
        }
    }
    let mut rows: Vec<Vec<(u32, f32)>> = vec![vec![]; s.points.len()];
    if method == Method::Heat {
        let k = links(&s);
        let all: Vec<Vec<(u32, f32)>> = limbs.par_iter().enumerate().map(|(i, b)| spread(&s, &k, &l, b, i as u32)).collect();
        for (b, list) in limbs.iter().zip(all) {
            list.into_iter().for_each(|(v, w)| rows[v as usize].push((b.bone, w)));
        }
    } else {
        rows.par_iter_mut().enumerate().for_each(|(v, row)| {
            for (b, t) in limbs.iter().zip(&thick) {
                let near = l[v].distance / thick[l[v].limbs[0] as usize];
                let r = (near / (b.distance(s.points[v]).0 / t).max(1e-9)).min(1.0);
                if r > 0.3 { row.push((b.bone, r.powi(4))) }
            }
        });
    }
    // buttons, teeth and eyes do not bend
    let piece = pieces(s.points.len(), s.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2])]));
    let small: Vec<(Aabb, Vec<u32>)> = boxes(&s.points, &piece).into_values().filter(|(b, v)| v.len() > 1 && b.size().max_element() <= 0.05 * s.size).collect();
    let extent = |b: &Aabb, d: Vec3| b.size().dot(d.abs());
    // an eyeball, or a round iris in front of the eye bone; lashes and brows are wide
    let is_iris = |b: &Aabb, e: &Limb| {
        let (c, w, h) = (b.center() - e.head, extent(b, left), extent(b, up));
        w > 0.75 * h && w < 1.35 * h && c.dot(up).abs() < 0.3 * h && c.dot(left).abs() < 1.1 * w && (-0.3 * w..3.0 * w).contains(&c.dot(front))
    };
    let irises: Vec<(Aabb, u32)> = eyes.iter().flat_map(|e| small.iter().filter(|(b, _)| is_iris(b, e)).map(|(b, _)| (*b, e.bone))).collect();
    for (b, verts) in small.iter().filter(|(_, v)| stiff[v[0] as usize] == FREE) {
        // pupils and highlights lie within the iris
        let eye = irises.iter().find(|(i, _)| [left, up].iter().all(|d| ((b.center() - i.center()).dot(*d)).abs() + 0.5 * extent(b, *d) < 0.55 * extent(i, *d)));
        let mut sum: IndexMap<u32, f32> = IndexMap::new();
        match eye {
            Some((_, e)) => drop(sum.insert(*e, 1.0)),
            None => verts.iter().flat_map(|v| &rows[*v as usize]).for_each(|(b, w)| *sum.entry(*b).or_default() += w),
        }
        let mut row = finish(sum.into_iter().collect(), max);
        if row.first().is_some_and(|w| w.1 > 0.65) {
            row = vec![(row[0].0, 1.0)];
        }
        verts.iter().for_each(|v| rows[*v as usize] = row.clone());
    }
    let rows: Vec<Vec<(u32, f32)>> = rows.into_par_iter().enumerate().map(|(v, r)| if stiff[v] != FREE { vec![(stiff[v], 1.0)] } else if r.is_empty() { vec![(limbs[l[v].limbs[0] as usize].bone, 1.0)] } else { finish(r, max) }).collect();
    let bones_size = limbs.iter().fold(Aabb::EMPTY, |mut b, l| { b.add(l.head); b.add(l.tail); b }).size().max_element();
    s.verts.iter().map(|verts| {
        let mut d: Vec<f32> = verts.iter().map(|v| l[*v as usize].distance).collect();
        let far = !d.is_empty() && { let m = d.len() / 2; *d.select_nth_unstable_by(m, f32::total_cmp).1 > 0.5 * bones_size };
        Weights { rows: verts.iter().map(|v| rows[*v as usize].clone()).collect(), far, held: verts.iter().map(|v| held[*v as usize]).collect() }
    }).collect()
}

/// One bone for each separate piece of the mesh.
fn rigid(p: &Part, limbs: &[Limb]) -> Weights {
    let points: Vec<Vec3> = p.mesh.positions.iter().map(|v| p.to_rig.transform_point3(*v)).collect();
    let piece = pieces(points.len(), p.mesh.edges.iter().map(|e| (e[0], e[1])));
    let mut rows = vec![vec![]; points.len()];
    let mut far = true;
    let bones_size = limbs.iter().fold(Aabb::EMPTY, |mut b, l| { b.add(l.head); b.add(l.tail); b }).size().max_element();
    for (b, verts) in boxes(&points, &piece).values() {
        // the bone with most of its length inside the piece, else the nearest
        let cost = |l: &Limb| {
            let mean = verts.iter().map(|v| l.distance(points[*v as usize]).0).sum::<f32>() / verts.len() as f32;
            let inside = (0..=8).filter(|i| b.contains(l.head.lerp(l.tail, *i as f32 / 8.0))).count() as f32 / 9.0;
            mean * (1.5 - inside)
        };
        let costs: Vec<f32> = limbs.iter().map(cost).collect();
        let best = (0..limbs.len()).min_by(|a, b| costs[*a].total_cmp(&costs[*b])).unwrap_or(0);
        far &= costs[best] > 0.5 * bones_size;
        verts.iter().for_each(|v| rows[*v as usize] = vec![(limbs[best].bone, 1.0)]);
    }
    Weights { held: vec![false; rows.len()], rows, far }
}
