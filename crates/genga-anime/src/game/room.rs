//! Room for the arms. A move is written for a slim figure; on a body with a big head, a belly, armour or wide sleeves the
//! same swing goes through it. Here the arms of a whole clip are led around the body they are on, as little as possible and
//! spread over the pictures around it, so that a blow keeps its speed and the place where it lands.

use super::{people::Person, *};
use crate::motion::sign;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;

/// Head and trunk as their skin is, on a grid at rest: how deep every place lies inside. And the points of the arms that
/// have to stay out of them.
pub(super) struct Body {
    bones: Vec<usize>,
    low: Vec3,
    cell: f32,
    n: [usize; 3],
    /// for each node: how deep it is (outside: below 0), then how much each bone holds there
    nodes: Vec<f32>,
    /// the whole skin of each arm
    arms: [Vec<Point>; 2],
    /// some of it that is always looked at
    few: [Vec<usize>; 2],
    /// the skin that hangs on the hips alone: what it can lie on, turned forwards or backwards by any angle
    pub(super) seat: Vec<Vec3>,
}
/// A point of an arm: which bones carry it, where it is at rest, how deep it may be, and how much it counts.
struct Point {
    by: Vec<(usize, f32)>,
    at: Vec3,
    may: f32,
    counts: f32,
}

/// Triangles close together, for how often a surface goes around a point.
struct Bunch {
    tris: Vec<[Vec3; 3]>,
    mid: Vec3,
    wide: f32,
    /// the sum of their areas as directions
    area: Vec3,
}
fn bunches(mut t: Vec<[Vec3; 3]>, out: &mut Vec<Bunch>) {
    if t.is_empty() { return }
    let mid = |t: &[Vec3; 3]| (t[0] + t[1] + t[2]) / 3.0;
    if t.len() > 32 {
        let b = Aabb::from_points(&t.iter().map(mid).collect::<Vec<_>>()).size();
        let k = if b.x >= b.y && b.x >= b.z { 0 } else if b.y >= b.z { 1 } else { 2 };
        t.sort_by(|a, b| mid(a)[k].total_cmp(&mid(b)[k]));
        let rest = t.split_off(t.len() / 2);
        bunches(t, out);
        bunches(rest, out);
        return;
    }
    let m = t.iter().map(mid).sum::<Vec3>() / t.len() as f32;
    let wide = t.iter().flatten().map(|p| p.distance(m)).fold(0.0, f32::max);
    let area = t.iter().map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0])).sum();
    out.push(Bunch { tris: t, mid: m, wide, area });
}
/// How often the surface goes around a point: 1 inside, 0 outside, something between at a hole.
fn around(b: &[Bunch], q: Vec3) -> f32 {
    b.iter().map(|b| {
        let r = b.mid - q;
        let far = r.length();
        if far > 2.5 * b.wide { return b.area.dot(r) / (far * far * far) }
        b.tris.iter().map(|t| {
            let [a, b, c] = t.map(|p| (p - q).normalize_or_zero());
            2.0 * a.dot(b.cross(c)).atan2(1.0 + a.dot(b) + b.dot(c) + c.dot(a))
        }).sum()
    }).sum::<f32>() / (2.0 * std::f32::consts::TAU)
}
/// Some points of a cloud, far from each other, the outermost first.
fn spread(p: &[(usize, Vec3)], n: usize) -> Vec<usize> {
    let mid = p.iter().map(|p| p.1).sum::<Vec3>() / p.len().max(1) as f32;
    let mut near: Vec<f32> = p.iter().map(|p| p.1.distance_squared(mid)).collect();
    let mut out = vec![];
    while out.len() < n.min(p.len()) {
        let k = (0..p.len()).max_by(|a, b| near[*a].total_cmp(&near[*b])).unwrap();
        if near[k] < 1e-12 { break }
        if out.is_empty() { near.fill(f32::MAX) }
        out.push(p[k].0);
        for (d, q) in near.iter_mut().zip(p) { *d = d.min(q.1.distance_squared(p[k].1)) }
    }
    out
}

impl Body {
    /// `trunk`: the bones of head and trunk, the hips last; `arms`: upper arm, forearm and hand of each side.
    pub(super) fn new(doc: &Doc, t: &Tree, trunk: &[usize], arms: [[usize; 3]; 2]) -> Option<Body> {
        let a = &t.armature;
        let home = static_world(doc, &t.name).inverse();
        let own = t.axes.inverse();
        let hands = hand_bones(a);
        let mut at: Vec<Vec3> = vec![];
        // how much each bone of the trunk holds a point
        let mut holds: Vec<Vec<f32>> = vec![];
        let mut faces: Vec<[u32; 3]> = vec![];
        // points by the bone that holds them most
        let mut skin: IndexMap<usize, Vec<(Vec3, Vec<(usize, f32)>)>> = IndexMap::new();
        for (n, o) in &doc.objects {
            let bound = o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if object.as_deref() == Some(&t.name)));
            let hung = o.parent_bone.as_ref().filter(|b| o.parent.as_deref() == Some(&t.name) && !hands.contains(b)).and_then(|b| a.bones.get_index_of(b));
            if !bound && hung.is_none() { continue }
            let Ok(m) = doc.mesh_of(n) else { continue };
            let to = home * static_world(doc, n);
            let first = at.len() as u32;
            let groups: Vec<Option<usize>> = m.vertex_groups.iter().map(|g| a.bones.get_index_of(g)).collect();
            let mut inner = vec![];
            for (v, p) in m.positions.iter().enumerate() {
                let p = own.transform_point3(to.transform_point3(*p));
                let w: Vec<(usize, f32)> = if bound { m.deform.of(v).iter().filter_map(|w| Some((groups.get(w.group as usize).copied().flatten()?, w.weight))).collect() } else { hung.iter().map(|b| (*b, 1.0)).collect() };
                let most = w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|w| w.0);
                inner.push(most.is_some_and(|b| trunk.contains(&b)) && p.is_finite());
                at.push(p);
                holds.push(trunk.iter().map(|b| w.iter().filter(|w| w.0 == *b).map(|w| w.1).sum()).collect());
                if let Some(b) = most.filter(|_| p.is_finite()) { skin.entry(b).or_default().push((p, w)) }
            }
            faces.extend(m.faces().filter(|f| f.iter().all(|v| inner[*v as usize])).flat_map(|f| (1..f.len() - 1).map(move |k| [f[0], f[k], f[k + 1]].map(|v| v + first))));
        }
        if faces.len() < 50 { return None }
        let ways: Vec<Vec3> = (0..36).flat_map(|i| { let a = (10.0 * i as f32).to_radians(); [-0.6, 0.0, 0.6].map(|x| vec3(x, a.sin(), a.cos())) }).collect();
        let seat = trunk.last().and_then(|b| skin.get(b)).map_or(vec![], |p| ways.iter().filter_map(|d| p.iter().map(|p| p.0).max_by(|a, b| a.dot(*d).total_cmp(&b.dot(*d)))).collect());
        let tris: Vec<[Vec3; 3]> = faces.iter().map(|f| f.map(|v| at[v as usize])).collect();
        let b = Aabb::from_points(&tris.iter().flatten().copied().collect::<Vec<_>>());
        let cell = (0.018 * t.size).max(b.size().max_element() / 70.0);
        let low = b.min - Vec3::splat(2.0 * cell);
        let n = ((b.size() / cell).ceil() + 5.0).to_array().map(|x| x as usize);
        let tree = MeshBvh::new(&Mesh::from_polygons(at, &faces, &[]).ok()?);
        let mut all = vec![];
        bunches(tris, &mut all);
        let wide = trunk.len() + 1;
        let nodes: Vec<f32> = (0..n[0] * n[1] * n[2]).into_par_iter().flat_map_iter(|i| {
            let q = low + cell * vec3((i % n[0]) as f32, (i / n[0] % n[1]) as f32, (i / n[0] / n[1]) as f32);
            let mut v = vec![0.0f32; wide];
            if let Some(h) = tree.nearest(q, f32::MAX) {
                v[0] = if around(&all, q) > 0.5 { h.distance } else { -h.distance };
                for k in 1..wide { v[k] = faces[h.face as usize].iter().map(|x| holds[*x as usize][k - 1]).sum() }
                let sum: f32 = v[1..].iter().sum();
                v[1..].iter_mut().for_each(|x| *x /= sum.max(1e-6));
            }
            v
        }).collect();
        let mut body = Body { bones: trunk.to_vec(), low, cell, n, nodes, arms: [vec![], vec![]], few: [vec![], vec![]], seat };
        for (s, [upper, fore, hand]) in arms.into_iter().enumerate() {
            let (mut all, mut few) = (vec![], vec![]);
            for b in t.below(upper) {
                let Some(skin) = skin.get(&b) else { continue };
                // the upper arm touches the chest; its outer half does not go through a head
                let (from, along) = (t.rest[upper].at, t.rest[fore].at - t.rest[upper].at);
                let first = all.len();
                for (at, by) in skin.iter().filter(|p| b != upper || (p.0 - from).dot(along) > 0.5 * along.length_squared()) {
                    let sum: f32 = by.iter().map(|w| w.1).sum();
                    let may = body.deep(*at).max(0.0) + if b == upper { 0.015 * t.size } else { 0.0 };
                    all.push(Point { by: by.iter().filter(|w| w.1 > 0.0).map(|w| (w.0, w.1 / sum)).collect(), at: *at, may, counts: if b == upper { 0.4 } else { 1.0 } });
                }
                let cloud: Vec<(usize, Vec3)> = (first..all.len()).map(|i| (i, all[i].at)).collect();
                few.extend(spread(&cloud, if b == fore { 16 } else if b == hand || b == upper { 8 } else { 3 }));
            }
            (body.arms[s], body.few[s]) = (all, few);
        }
        Some(body)
    }
    /// What the grid says at a place at rest.
    fn read(&self, q: Vec3, out: &mut [f32]) -> bool {
        let g = (q - self.low) / self.cell;
        let top = vec3(self.n[0] as f32, self.n[1] as f32, self.n[2] as f32) - 1.001;
        if g.min_element() < 0.0 || g.cmpgt(top).any() || !g.is_finite() { return false }
        let (i, f, wide) = (g.floor(), g.fract(), self.bones.len() + 1);
        let i = [i.x as usize, i.y as usize, i.z as usize];
        out.fill(0.0);
        for c in 0..8 {
            let d = [c & 1, c >> 1 & 1, c >> 2];
            let w: f32 = (0..3).map(|k| if d[k] == 1 { f[k] } else { 1.0 - f[k] }).product();
            let at = ((i[2] + d[2]) * self.n[1] + i[1] + d[1]) * self.n[0] + i[0] + d[0];
            for (o, x) in out.iter_mut().zip(&self.nodes[at * wide..][..wide]) { *o += w * x }
        }
        true
    }
    /// How deep a place is inside at rest; below 0 outside.
    fn deep(&self, q: Vec3) -> f32 {
        let mut v = [0.0];
        if self.read(q, &mut v) { v[0] } else { -self.cell }
    }
    /// How each bone of the trunk has moved from rest, and back.
    fn placed(&self, t: &Tree, j: &[Joint]) -> Vec<(Affine3A, Affine3A)> {
        let m = moves(t, j);
        self.bones.iter().map(|b| (m[*b], m[*b].inverse())).collect()
    }
    /// How deep a point is inside the body as it stands now. The skin bends between two bones, so the place at rest is looked
    /// for with the weights that hold there.
    fn inside(&self, by: &[(Affine3A, Affine3A)], p: Vec3) -> f32 {
        let mut v = [0.0f32; 16];
        let v = &mut v[..(self.bones.len() + 1).min(16)];
        let mut best = (0.0, None);
        for (k, m) in by.iter().enumerate().take(v.len() - 1) {
            let q = m.1.transform_point3(p);
            if self.read(q, v) && v[k + 1] > best.0 { best = (v[k + 1], Some(q)) }
        }
        let Some(mut q) = best.1 else { return -self.cell };
        for _ in 0..3 {
            if !self.read(q, v) { return -self.cell }
            let mut m = Mat4::ZERO;
            for (w, b) in v[1..].iter().zip(by) { if *w > 0.0 { m += Mat4::from(b.0) * *w } }
            if m.w_axis.w < 0.5 { break }
            q = (Affine3A::from_mat4(m * (1.0 / m.w_axis.w))).inverse().transform_point3(p);
        }
        if self.read(q, v) { v[0] } else { -self.cell }
    }
}

/// How every bone has moved from rest.
fn moves(t: &Tree, j: &[Joint]) -> Vec<Affine3A> {
    (0..j.len()).map(|b| { let q = t.turned(j, b); Affine3A::from_rotation_translation(q, j[b].at - q * t.rest[b].at) }).collect()
}
impl Point {
    fn now(&self, m: &[Affine3A]) -> Vec3 {
        self.by.iter().map(|(b, w)| m[*b].transform_point3(self.at) * *w).sum()
    }
}

/// One picture for one arm.
struct Shot {
    frame: Frame,
    joints: Vec<Joint>,
    by: Vec<(Affine3A, Affine3A)>,
    /// how firmly the hand stays where it is
    pin: f32,
    /// how firmly the arm stays as it is
    keep: f32,
}
/// Weights of the search: a point in the body, a change from one picture to the next.
const DEEP: f32 = 80.0;
const SOFT: f32 = 3.0;
/// The elbow may change more easily than the shoulder.
const EASY: Vec4 = Vec4::new(1.0, 1.0, 1.0, 0.5);

impl Person {
    /// Shoulder turned by `x.xyz` (axes of the chest), elbow bent by `x.w`. `level`: the hand stays turned as it is.
    fn swung(&self, a: &Shot, s: usize, x: Vec4, level: bool) -> (Frame, Vec<Joint>) {
        let (t, b) = (&self.tree, &self.f.bones);
        let [u, l, h] = b.arm[s];
        let (mut f, mut j) = (a.frame.clone(), a.joints.clone());
        let chest = t.turned(&j, *b.spine.last().unwrap_or(&b.hips));
        let q = chest * Quat::from_scaled_axis(x.truncate()) * chest.inverse();
        let bend = Quat::from_axis_angle(self.elbow(&j, s).0, x.w);
        let [upper, fore, hand] = [u, l, h].map(|b| t.turned(&j, b));
        t.aim(&mut f, &mut j, u, q * upper);
        t.aim(&mut f, &mut j, l, q * bend * fore);
        if level { t.aim(&mut f, &mut j, h, hand) }
        (f, j)
    }
    /// Around which axis the elbow bends more, and how much it is bent.
    fn elbow(&self, j: &[Joint], s: usize) -> (Vec3, f32) {
        let [u, l, h] = self.f.bones.arm[s];
        let (a, b) = ((j[l].at - j[u].at).normalize_or(Vec3::NEG_Z), (j[h].at - j[l].at).normalize_or(Vec3::NEG_Z));
        let rest = (self.tree.rest[l].at - self.tree.rest[u].at).normalize_or(Vec3::NEG_Z);
        let plain = self.tree.turned(j, u) * Vec3::Y.cross(rest).normalize_or(Vec3::NEG_X);
        ((a.cross(b) + 0.15 * plain).normalize_or(plain), a.angle_between(b))
    }
    /// How deep places are inside head and trunk as they are now.
    pub(super) fn in_skin(&self, j: &[Joint]) -> impl Fn(Vec3) -> f32 {
        let by = self.body.as_ref().map(|b| b.placed(&self.tree, j));
        move |p| self.body.as_ref().zip(by.as_ref()).map_or(0.0, |(b, by)| b.inside(by, p))
    }
    /// The point of a whole arm that is deepest in the body or in the ground, in one picture; in heights.
    fn deepest(&self, a: &Shot, s: usize, x: Vec4, level: bool) -> (f32, usize) {
        let (t, Some(body)) = (&self.tree, &self.body) else { return (0.0, 0) };
        let m = moves(t, &self.swung(a, s, x, level).1);
        body.arms[s].iter().enumerate().filter(|p| p.1.counts == 1.0).map(|(i, p)| { let at = p.now(&m); ((body.inside(&a.by, at) - p.may).max(-at.z) / t.size, i) }).fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
    }
    /// What is wrong with an arm in one picture: a row of numbers, all 0 when it is as it was and clear of everything.
    fn strain(&self, a: &Shot, s: usize, x: Vec4, level: bool, points: &[usize], out: &mut Vec<f32>) {
        let (t, Some(body)) = (&self.tree, &self.body) else { return };
        let (_, j) = self.swung(a, s, x, level);
        let m = moves(t, &j);
        out.clear();
        let hand = self.f.bones.arm[s][2];
        for p in points.iter().map(|i| &body.arms[s][*i]) {
            let at = p.now(&m);
            out.push(DEEP * p.counts * ((body.inside(&a.by, at) - p.may) / t.size + 0.002).max(0.0));
            out.push(DEEP * p.counts * (-at.z / t.size).max(0.0));
        }
        if let Some(h) = self.held.as_ref().filter(|h| h.side == s) {
            for q in [0.35, 0.6, 0.8, 1.0].map(|k| h.grip + h.tip * k).into_iter().chain([0.6, 1.0].map(|k| h.grip + h.butt * k)) {
                out.push(0.4 * DEEP * (body.inside(&a.by, t.carry(&j, hand, q)) / t.size - 0.004).max(0.0));
            }
            for q in &h.points { out.push(0.5 * DEEP * (-t.carry(&j, hand, *q).z / t.size).max(0.0)) }
        }
        let gone = (j[hand].at - a.joints[hand].at) * (a.pin / t.size);
        out.extend(gone.to_array());
        let (_, bent) = self.elbow(&a.joints, s);
        out.push(6.0 * (0.03 - bent - x.w).max(0.0).min((-x.w).max(0.0)));
        out.push(6.0 * (bent + x.w - 2.5).max(0.0));
    }
    /// The best way for an arm through all pictures, from a first guess. Returns what it costs, and the way.
    fn way_around(&self, shots: &[Shot], s: usize, level: bool, loops: bool, points: &[usize], rounds: usize, mut x: Vec<Vec4>) -> (f32, Vec<Vec4>) {
        let n = shots.len();
        let side = |i: usize, d: isize| -> Option<usize> { let k = i as isize + d; if loops { Some(k.rem_euclid(n as isize) as usize) } else { (0..n as isize).contains(&k).then_some(k as usize) } };
        let mut best: (f32, Vec<Vec4>) = (f32::MAX, x.clone());
        let mut still = false;
        for round in 0..rounds {
            let lines: Vec<(Mat4, Vec4, f32)> = shots.par_iter().zip(&x).map(|(a, x)| {
                let mut at = vec![];
                self.strain(a, s, *x, level, points, &mut at);
                let mut rows = vec![Vec4::ZERO; at.len()];
                let mut next = vec![];
                const STEP: f32 = 0.012;
                for k in 0..4 {
                    let mut y = *x;
                    y[k] += STEP;
                    self.strain(a, s, y, level, points, &mut next);
                    for ((r, a), b) in rows.iter_mut().zip(&at).zip(&next) { r[k] = (b - a) / STEP }
                }
                let mut m = Mat4::ZERO;
                let mut g = Vec4::ZERO;
                for (r, a) in rows.iter().zip(&at) { m += Mat4::from_cols(*r * r.x, *r * r.y, *r * r.z, *r * r.w); g += *r * *a }
                (m, m * *x - g, at.iter().map(|a| a * a).sum())
            }).collect();
            let own: f32 = lines.iter().map(|l| l.2).sum::<f32>()
                + shots.iter().zip(&x).map(|(a, x)| (EASY * *x * *x).element_sum() * a.keep * a.keep).sum::<f32>()
                + (0..n).filter_map(|i| Some((x[i], x[side(i, 1)?]))).map(|(a, b)| (EASY * (a - b) * (a - b)).element_sum() * SOFT * SOFT).sum::<f32>();
            if own < best.0 { best = (own, x.clone()) }
            if round + 1 == rounds || still { break }
            const SLOW: f32 = 0.6;
            let solved: Vec<Mat4> = lines.iter().enumerate().map(|(i, l)| {
                let beside = [-1, 1].iter().filter(|d| side(i, **d).is_some()).count() as f32;
                (l.0 + Mat4::from_diagonal(EASY * (shots[i].keep.powi(2) + SOFT * SOFT * beside) + SLOW)).inverse()
            }).collect();
            let mut y = x.clone();
            for _ in 0..40 {
                for i in 0..n {
                    let beside: Vec4 = [-1, 1].iter().filter_map(|d| side(i, *d)).map(|k| y[k]).sum();
                    y[i] = solved[i] * (lines[i].1 + SLOW * x[i] + EASY * SOFT * SOFT * beside);
                }
            }
            let mut far = 0.0f32;
            for (x, y) in x.iter_mut().zip(y) { let d = (y - *x).clamp_length_max(0.35); far = far.max(d.length()); *x += d }
            still = far < 0.004;
        }
        best
    }
    /// Lead an arm around head and trunk, all pictures at once. `pin`: how firmly its hand stays where it is (1 = not much,
    /// 10 = it moves only when there is no other way); `level`: the hand stays turned as it is, because it holds something.
    /// Returns how deep it was and how deep it is, in heights.
    pub(super) fn make_room(&self, frames: &mut [Frame], s: usize, loops: bool, level: bool, pin: impl Fn(usize) -> f32) -> [f32; 2] {
        let Some(body) = &self.body else { return [0.0; 2] };
        let (t, all) = (&self.tree, frames.len());
        let n = if loops { all - 1 } else { all };
        let shots: Vec<Shot> = frames[..n].iter().enumerate().map(|(i, f)| {
            let joints = t.joints(f);
            Shot { by: body.placed(t, &joints), frame: f.clone(), joints, pin: pin(i), keep: if !loops && (i == 0 || i == n - 1) { 6.0 } else { 1.0 } }
        }).collect();
        let look = |x: &[Vec4]| -> Vec<(f32, usize)> { shots.par_iter().zip(x).map(|(a, x)| self.deepest(a, s, *x, level)).collect() };
        let most = |v: &[(f32, usize)]| v.iter().map(|x| x.0).fold(0.0, f32::max);
        let mut x = vec![Vec4::ZERO; n];
        let was = look(&x);
        let deep = most(&was);
        // cloth may touch
        if deep < 0.006 { return [deep; 2] }
        // the points that go in deepest come to those that are always looked at
        let mut points = body.few[s].clone();
        let mut now = was.clone();
        for round in 0..4 {
            points.extend(now.iter().filter(|p| p.0 > 0.004).map(|p| p.1));
            points.sort_unstable();
            points.dedup();
            let mut best = self.way_around(&shots, s, level, loops, &points, 16, x);
            if round == 0 && most(&look(&best.1)) > 0.01 {
                // another way around: further out, in front, lower, with a straighter or a more bent elbow
                let near: Vec<f32> = (0..n as isize).map(|i| (0..n as isize).map(|k| { let d = (i - k).unsigned_abs(); let d = if loops { d.min(n - d) } else { d }; (was[k as usize].0 / deep) * (-0.5 * (d as f32 / 4.0).powi(2)).exp() }).fold(0.0, f32::max)).collect();
                let (out, up, turn) = (Vec3::NEG_Y * sign(s), Vec3::NEG_X, Vec3::Z * sign(s));
                for (r, e) in [(0.7 * out, 0.0), (-0.7 * out, 0.0), (0.7 * up, 0.0), (-0.7 * up, 0.0), (0.6 * (out + up), 0.3), (0.6 * (out - up), 0.3), (0.5 * out, -0.6), (-0.8 * up, -0.4), (0.8 * turn, 0.0), (-0.8 * turn, 0.0)] {
                    let other = self.way_around(&shots, s, level, loops, &points, 5, near.iter().map(|w| r.extend(e) * *w).collect());
                    if other.0 < best.0 { best = other }
                }
                best = self.way_around(&shots, s, level, loops, &points, 16, best.1);
            }
            x = best.1;
            now = look(&x);
            if most(&now) < 0.006 { break }
        }
        // the last picture of a loop is the first one, further on its way
        for (i, f) in frames.iter_mut().enumerate() { *f = Frame { at: f.at, yaw: f.yaw, ..self.swung(&shots[i % n], s, x[i % n], level).0 } }
        [deep, most(&now)]
    }
}
