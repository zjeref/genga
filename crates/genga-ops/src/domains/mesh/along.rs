//! `mesh.along`: parts that run along a line: welds, hoses, pipes, wire ropes, chains, belts, crawler
//! tracks, rows of bolts. The line is given by points, a curve, edges of a mesh, wheels to go around,
//! or the seam where two objects touch.

use super::{edit::yes, *};
use crate::domains::{num, object::{Placement, place_new}, place::{Solid, solids}};
use std::collections::HashSet;
use std::f32::consts::{PI, TAU};

// ---------------------------------------------------------------- solids

/// Three directions and a place.
#[derive(Clone, Copy, Debug)]
struct Frame {
    o: Vec3,
    x: Vec3,
    y: Vec3,
    z: Vec3,
}
impl Frame {
    /// `z` and a direction near `x`.
    fn new(o: Vec3, z: Vec3, x: Vec3) -> Frame {
        let z = z.normalize_or(Vec3::Z);
        let x = x.reject_from_normalized(z).normalize_or(z.any_orthonormal_vector());
        Frame { o, x, y: z.cross(x), z }
    }
    fn p(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.o + self.x * x + self.y * y + self.z * z
    }
    /// A frame inside this one: its place, its `z` and its `x`, both given in these axes.
    fn inner(&self, at: [f32; 3], z: Vec3, x: Vec3) -> Frame {
        let d = |v: Vec3| self.x * v.x + self.y * v.y + self.z * v.z;
        Frame::new(self.p(at[0], at[1], at[2]), d(z), d(x))
    }
}
const HERE: Frame = Frame { o: Vec3::ZERO, x: Vec3::X, y: Vec3::Y, z: Vec3::Z };

/// Closed solids in one mesh, with a material slot for each face.
#[derive(Clone, Default)]
struct Build {
    points: Vec<Vec3>,
    faces: Vec<Vec<u32>>,
    slots: Vec<u32>,
    slot: u32,
}
impl Build {
    fn paint(&mut self, slot: u32) -> &mut Self {
        self.slot = slot;
        self
    }
    /// Skin over rows of points; a row may be one point. Looks outwards whichever way the rows turn.
    fn skin(&mut self, rows: &[Vec<Vec3>], ring: bool) -> &mut Self {
        let first = self.faces.len();
        let ids: Vec<Vec<u32>> = rows.iter().map(|r| r.iter().map(|p| { self.points.push(*p); self.points.len() as u32 - 1 }).collect()).collect();
        let n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let k = ids.len();
        for i in 0..if ring { k } else { k - 1 } {
            let (a, b) = (&ids[i], &ids[(i + 1) % k]);
            for j in 0..n {
                let at = |r: &Vec<u32>, j: usize| r[j % r.len()];
                let mut f = vec![at(a, j), at(a, j + 1), at(b, j + 1), at(b, j)];
                f.dedup();
                if f[0] == f[f.len() - 1] {
                    f.pop();
                }
                if f.len() > 2 {
                    self.faces.push(f);
                }
            }
        }
        if !ring {
            for (r, back) in [(&ids[0], true), (&ids[k - 1], false)] {
                if r.len() > 2 {
                    self.faces.push(if back { r.iter().rev().copied().collect() } else { r.clone() });
                }
            }
        }
        let o = rows[0][0];
        let new = &mut self.faces[first..];
        let volume: f32 = new.iter().map(|f| { let p = |i: usize| self.points[f[i] as usize] - o; (1..f.len() - 1).map(|i| p(0).dot(p(i).cross(p(i + 1)))).sum::<f32>() }).sum();
        if volume < 0.0 {
            new.iter_mut().for_each(|f| f.reverse());
        }
        self.slots.resize(self.faces.len(), self.slot);
        self
    }
    /// Turned on a lathe: [radius, height] from one end to the other; radius 0 is a point. Six sides make a nut.
    fn lathe(&mut self, f: &Frame, profile: &[[f32; 2]], sides: usize) -> &mut Self {
        let rows: Vec<Vec<Vec3>> = profile.iter().map(|[r, h]| if *r < 1e-9 { vec![f.p(0.0, 0.0, *h)] } else { (0..sides).map(|i| { let (s, c) = (TAU * i as f32 / sides as f32).sin_cos(); f.p(r * c, r * s, *h) }).collect() }).collect();
        self.skin(&rows, false)
    }
    /// An outline in X and Y from one height to another, edges broken by `c`.
    fn slab(&mut self, f: &Frame, outline: &[[f32; 2]], z: [f32; 2], c: f32) -> &mut Self {
        let n = outline.len();
        let q = |i: usize| Vec2::from(outline[i % n]);
        let turn = (0..n).map(|i| q(i).perp_dot(q(i + 1))).sum::<f32>().signum();
        let small: Vec<Vec2> = (0..n).map(|i| {
            let (a, b) = ((q(i) - q(i + n - 1)).normalize_or_zero(), (q(i + 1) - q(i)).normalize_or_zero());
            let side = (a.perp() + b.perp()) * turn;
            q(i) + side / (1.0 + a.dot(b)).max(0.35) * c
        }).collect();
        let row = |o: &dyn Fn(usize) -> Vec2, z: f32| -> Vec<Vec3> { (0..n).map(|i| { let p = o(i); f.p(p.x, p.y, z) }).collect() };
        let (a, b) = (z[0].min(z[1]), z[0].max(z[1]));
        let rows = if c > 0.0 { vec![row(&|i| small[i], a), row(&q, a + c), row(&q, b - c), row(&|i| small[i], b)] } else { vec![row(&q, a), row(&q, b)] };
        self.skin(&rows, false)
    }
    /// A hexagon head on a washer; `d` is the thread.
    fn bolt(&mut self, f: &Frame, d: f32) -> &mut Self {
        self.lathe(f, &[[1.12 * d, 0.0], [1.12 * d, 0.13 * d], [1.06 * d, 0.18 * d], [0.6 * d, 0.18 * d]], 24);
        let g = Frame { o: f.p(0.0, 0.0, 0.17 * d), ..*f };
        self.lathe(&g, &[[0.84 * d, 0.0], [0.866 * d, 0.03 * d], [0.866 * d, 0.56 * d], [0.76 * d, 0.64 * d]], 6)
    }
    /// A copy of another solid, its axes laid on those of `f`.
    fn put(&mut self, b: &Build, f: &Frame) {
        let first = self.points.len() as u32;
        self.points.extend(b.points.iter().map(|p| f.p(p.x, p.y, p.z)));
        self.faces.extend(b.faces.iter().map(|x| x.iter().map(|v| v + first).collect::<Vec<_>>()));
        self.slots.extend(&b.slots);
    }
    /// Around `origin`, with these materials.
    fn mesh(self, origin: Vec3, materials: &[String]) -> Result<Mesh> {
        let mut m = Mesh::from_polygons(self.points.into_iter().map(|p| p - origin).collect(), &self.faces, &[])?;
        m.set_smooth_by_angle(35.0 * PI / 180.0);
        let used: Vec<u32> = self.slots.iter().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        m.materials = used.iter().map(|k| Some(materials[*k as usize].clone())).collect();
        if used.len() > 1 {
            m.face_material = self.slots.iter().map(|k| used.iter().position(|u| u == k).unwrap() as u32).collect::<Vec<_>>().into();
        }
        Ok(m)
    }
}

// ---------------------------------------------------------------- lines

/// A way through space, measured in metres.
struct Line {
    at: Vec<Vec3>,
    way: Vec<Vec3>,
    up: Vec<Vec3>,
    run: Vec<f32>,
    closed: bool,
}
impl Line {
    /// `up`: what points away from the surface or the wheels; without it, as level as can be.
    fn new(mut at: Vec<Vec3>, up: Option<Vec<Vec3>>, closed: bool) -> Result<Line> {
        if let Some(i) = at.iter().position(|p| !p.is_finite()) {
            return Err(Error::invalid(format!("point {i} of the line is no place")));
        }
        let mut up = up.unwrap_or_default();
        let mut keep = vec![true; at.len()];
        let mut last = 0;
        for i in 1..at.len() {
            if at[i].distance(at[last]) < 1e-6 { keep[i] = false } else { last = i }
        }
        if closed && at.len() > 2 && at[last].distance(at[0]) < 1e-6 {
            keep[last] = false;
        }
        let mut k = keep.iter();
        at.retain(|_| *k.next().unwrap());
        if !up.is_empty() {
            let mut k = keep.iter();
            up.retain(|_| *k.next().unwrap());
        }
        let closed = closed && at.len() > 2;
        if at.len() < 2 {
            return Err(Error::invalid("the line needs at least two different points"));
        }
        // the first point again at the end, so that a ring is walked like any other line
        if closed {
            at.push(at[0]);
            if !up.is_empty() {
                up.push(up[0]);
            }
        }
        let n = at.len();
        let dir = |i: usize| (at[i + 1] - at[i]).normalize();
        let way: Vec<Vec3> = (0..n).map(|i| match i {
            _ if i > 0 && i < n - 1 => (dir(i - 1) + dir(i)).normalize_or(dir(i)),
            _ if closed => (dir(n - 2) + dir(0)).normalize_or(dir(0)),
            0 => dir(0),
            _ => dir(n - 2),
        }).collect();
        if up.is_empty() {
            let start = if way[0].z.abs() > 0.95 { Vec3::NEG_Y } else { Vec3::Z };
            let mut u = start.reject_from_normalized(way[0]).normalize();
            up = vec![u];
            for w in way.windows(2) {
                u = (Quat::from_rotation_arc(w[0], w[1]) * u).reject_from_normalized(w[1]).normalize_or(u);
                up.push(u);
            }
            if closed {
                // what it has turned on the way round is spread over the whole ring
                let (a, b) = (up[n - 1], up[0]);
                let off = a.cross(b).dot(way[0]).atan2(a.dot(b));
                up = up.iter().enumerate().map(|(i, u)| Quat::from_axis_angle(way[i], off * i as f32 / (n - 1) as f32) * *u).collect();
            }
        }
        let mut run = vec![0.0; n];
        for i in 1..n {
            run[i] = run[i - 1] + at[i].distance(at[i - 1]);
        }
        Ok(Line { at, way, up, run, closed })
    }
    fn length(&self) -> f32 {
        self.run[self.run.len() - 1]
    }
    /// Which piece, and how far along it.
    fn find(&self, s: f32) -> (usize, f32) {
        let s = if self.closed { s.rem_euclid(self.length()) } else { s };
        let i = self.run.partition_point(|r| *r <= s).clamp(1, self.run.len() - 1) - 1;
        (i, (s - self.run[i]) / (self.run[i + 1] - self.run[i]))
    }
    /// Beyond the ends the line goes straight on.
    fn place(&self, s: f32) -> Vec3 {
        let (i, t) = self.find(s);
        self.at[i] + (self.at[i + 1] - self.at[i]) * t
    }
    /// Z along the line, X away from the surface.
    fn frame(&self, s: f32) -> Frame {
        let (i, t) = self.find(s);
        let t_ = t.clamp(0.0, 1.0);
        Frame::new(self.place(s), self.way[i].lerp(self.way[i + 1], t_), self.up[i].lerp(self.up[i + 1], t_))
    }
    /// Places for rows of points: the points of the line between `a` and `b`.
    fn stops(&self, a: f32, b: f32) -> Vec<f32> {
        let mut v = vec![a];
        v.extend(self.run.iter().copied().filter(|r| *r > a + 1e-5 && *r < b - 1e-5));
        if !self.closed || b < self.length() {
            v.push(b);
        }
        v
    }
}
/// A soft curve through the points.
fn smooth(p: &[Vec3], closed: bool) -> Vec<Vec3> {
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let q = |i: i64| if closed { p[i.rem_euclid(n as i64) as usize] } else if i < 0 { p[0] * 2.0 - p[1] } else if i >= n as i64 { p[n - 1] * 2.0 - p[n - 2] } else { p[i as usize] };
    let mut out = vec![];
    for i in 0..if closed { n } else { n - 1 } as i64 {
        let (a, b, c, d) = (q(i - 1), q(i), q(i + 1), q(i + 2));
        // steps by the square root of the distance: no loops where points lie close
        let step = |a: Vec3, b: Vec3| a.distance(b).sqrt().max(1e-4);
        let (t1, t2, t3) = (step(a, b), step(a, b) + step(b, c), step(a, b) + step(b, c) + step(c, d));
        for k in 0..14 {
            let t = t1 + (t2 - t1) * k as f32 / 14.0;
            let l = |a: Vec3, b: Vec3, s: f32, e: f32| a * ((e - t) / (e - s)) + b * ((t - s) / (e - s));
            let (x, y, z) = (l(a, b, 0.0, t1), l(b, c, t1, t2), l(c, d, t2, t3));
            out.push(l(l(x, y, 0.0, t2), l(y, z, t1, t3), t1, t2));
        }
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}
/// Corners become bends of this radius, as far as there is room.
fn bends(p: &[Vec3], closed: bool, r: f32) -> Vec<Vec3> {
    let n = p.len();
    if n < 3 || r <= 0.0 {
        return p.to_vec();
    }
    let mut out = vec![];
    for i in 0..n {
        if !closed && (i == 0 || i == n - 1) {
            out.push(p[i]);
            continue;
        }
        let (a, b) = (p[(i + n - 1) % n] - p[i], p[(i + 1) % n] - p[i]);
        let (u, v) = (a.normalize_or_zero(), b.normalize_or_zero());
        let turn = (-u).angle_between(v);
        if !(0.02..3.0).contains(&turn) {
            out.push(p[i]);
            continue;
        }
        let cut = (r * (turn / 2.0).tan()).min(0.48 * a.length().min(b.length()));
        let r = cut / (turn / 2.0).tan();
        let mid = p[i] + (u + v).normalize() * (r / (turn / 2.0).cos());
        let (s, e) = (p[i] + u * cut - mid, p[i] + v * cut - mid);
        let axis = s.cross(e).normalize_or(Vec3::Z);
        let k = (turn / 0.13).ceil().max(2.0) as usize;
        out.extend((0..=k).map(|j| mid + Quat::from_axis_angle(axis, turn * j as f32 / k as f32) * s));
    }
    out
}
/// Every stretch hangs down in its middle.
fn sagging(p: &[Vec3], closed: bool, h: f32) -> Vec<Vec3> {
    if h == 0.0 {
        return p.to_vec();
    }
    let n = p.len();
    let mut out = vec![];
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b) = (p[i], p[(i + 1) % n]);
        out.extend((0..12).map(|k| { let t = k as f32 / 12.0; a.lerp(b, t) - Vec3::Z * (4.0 * h * t * (1.0 - t)) }));
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}
/// Around the wheels (middle and radius), as a tight belt lies. Gives the points and what points outwards.
fn around(wheels: &[(Vec3, f32)], axis: Vec3, sag: f32) -> Result<(Vec<Vec3>, Vec<Vec3>)> {
    let middle = wheels.iter().map(|w| w.0).sum::<Vec3>() / wheels.len() as f32;
    let x = if axis.z.abs() > 0.9 { Vec3::X } else { Vec3::Z.cross(axis) }.reject_from_normalized(axis).normalize();
    let y = axis.cross(x);
    let mut dots: Vec<Vec2> = wheels.iter().flat_map(|(c, r)| { let d = *c - middle; let c = vec2(d.dot(x), d.dot(y)); (0..180).map(move |i| c + Vec2::from_angle(TAU * i as f32 / 180.0) * *r) }).collect();
    dots.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |it: &mut dyn Iterator<Item = Vec2>| {
        let mut h: Vec<Vec2> = vec![];
        for p in it {
            while h.len() > 1 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(p - h[h.len() - 1]) <= 1e-9 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
        h
    };
    let mut hull = half(&mut dots.iter().copied());
    hull.extend(half(&mut dots.iter().rev().copied()));
    if hull.len() < 3 {
        return Err(Error::invalid("the wheels need a radius"));
    }
    let least = wheels.iter().map(|w| w.1).fold(f32::MAX, f32::min);
    let mut flat = vec![];
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        flat.push(a);
        // the upper stretches hang between the wheels
        if sag != 0.0 && a.distance(b) > 0.4 * least && (a.y + b.y) > 0.0 && (b - a).normalize().y.abs() < 0.8 {
            flat.extend((1..16).map(|k| { let t = k as f32 / 16.0; a.lerp(b, t) - vec2(0.0, 4.0 * sag * t * (1.0 - t)) }));
        }
    }
    let n = flat.len();
    let out = (0..n).map(|i| { let d = (flat[(i + 1) % n] - flat[(i + n - 1) % n]).normalize_or_zero(); x * d.y - y * d.x }).collect();
    Ok((flat.iter().map(|p| middle + x * p.x + y * p.y).collect(), out))
}

/// A short straight piece and what points away from the surface there.
type Piece = ([Vec3; 2], Vec3);
/// Put pieces with common ends together to lines: points, directions, closed.
fn chained(pieces: &[Piece], near: f32) -> Vec<(Vec<Vec3>, Vec<Vec3>, bool)> {
    let cell = |p: Vec3| (p / near).floor().to_array().map(|x| x as i32);
    let mut ends: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    let mut points: Vec<Vec3> = vec![];
    let mut id = |p: Vec3| -> u32 {
        let c = cell(p);
        for i in 0..27 {
            let d = [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1];
            if let Some(k) = ends.get(&d).and_then(|l| l.iter().find(|k| points[**k as usize].distance(p) < near)) {
                return *k;
            }
        }
        points.push(p);
        ends.entry(c).or_default().push(points.len() as u32 - 1);
        points.len() as u32 - 1
    };
    let mut seen = HashSet::new();
    let edges: Vec<([u32; 2], Vec3)> = pieces.iter().map(|(p, n)| ([id(p[0]), id(p[1])], *n)).filter(|(e, _)| e[0] != e[1] && seen.insert((e[0].min(e[1]), e[0].max(e[1])))).collect();
    let mut at: Vec<Vec<u32>> = vec![vec![]; points.len()];
    for (i, (e, _)) in edges.iter().enumerate() {
        e.iter().for_each(|v| at[*v as usize].push(i as u32));
    }
    let mut used = vec![false; edges.len()];
    let mut out = vec![];
    // lines that end or branch first, then what is left: rings
    let starts: Vec<u32> = (0..points.len() as u32).filter(|v| !matches!(at[*v as usize].len(), 0 | 2)).chain(0..points.len() as u32).collect();
    for s in starts {
        while let Some(&e) = at[s as usize].iter().find(|e| !used[**e as usize]) {
            let (mut v, mut e) = (s, e);
            let (mut line, mut ups) = (vec![points[s as usize]], vec![edges[e as usize].1]);
            loop {
                used[e as usize] = true;
                let (ends, n) = &edges[e as usize];
                v = if ends[0] == v { ends[1] } else { ends[0] };
                *ups.last_mut().unwrap() += *n;
                line.push(points[v as usize]);
                ups.push(*n);
                match at[v as usize].iter().find(|e| !used[**e as usize]) {
                    Some(next) if v != s && at[v as usize].len() == 2 => e = *next,
                    _ => break,
                }
            }
            let closed = v == s && line.len() > 3;
            if closed {
                line.pop();
                let u = ups.pop().unwrap();
                ups[0] += u;
            }
            out.push((line, ups.into_iter().map(|u| u.normalize_or(Vec3::Z)).collect(), closed));
        }
    }
    out
}
/// Where the surfaces of two objects meet. One is taken a little thicker, so that touching is enough.
fn seam(a: &[Solid], b: &[Solid], grow: f32) -> Vec<Piece> {
    let mut out = vec![];
    for b in b {
        let m = &b.mesh;
        let normals = m.vert_normals();
        let turn = b.to_local.matrix3.transpose();
        let fat: Vec<Vec3> = m.positions.iter().zip(&normals).map(|(p, n)| b.to_world.transform_point3(*p) + Vec3::from(turn * Vec3A::from(*n)).normalize_or_zero() * grow).collect();
        for a in a {
            let room = Vec3::splat(grow * 2.0);
            if !(Aabb { min: a.bounds.min - room, max: a.bounds.max + room }).intersects(&b.bounds) {
                continue;
            }
            let ((ta, of), size) = (a.mesh.triangulate(), a.to_local.matrix3.x_axis.length().max(a.to_local.matrix3.y_axis.length()).max(a.to_local.matrix3.z_axis.length()));
            let wa: Vec<Vec3> = a.mesh.positions.iter().map(|p| a.to_world.transform_point3(*p)).collect();
            let mut first = vec![u32::MAX; a.mesh.face_count()];
            (0..of.len()).rev().for_each(|i| first[of[i] as usize] = i as u32);
            let corner = |m: &Mesh, t: [u32; 3]| t.map(|c| m.corner_verts[c as usize] as usize);
            for t in m.triangulate().0 {
                let tb = corner(m, t).map(|v| fat[v]);
                let middle = (tb[0] + tb[1] + tb[2]) / 3.0;
                let r = tb.iter().map(|p| p.distance(middle)).fold(0.0, f32::max);
                let mut near = vec![];
                a.bvh.within(a.to_local.transform_point3(middle), r * size * 1.001, |i| near.push(i));
                near.sort_unstable();
                near.dedup();
                for i in near.iter().flat_map(|f| (first[*f as usize] as usize..of.len()).take_while(|i| of[*i] == *f)) {
                    let tri = corner(&a.mesh, ta[i]).map(|v| wa[v]);
                    if let Some(s) = cut(tri, tb) {
                        let n = |t: [Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                        out.push((s, (n(tri) + n(tb)).normalize_or(Vec3::Z)));
                    }
                }
            }
        }
    }
    out
}
/// The line in which two triangles cross.
fn cut(a: [Vec3; 3], b: [Vec3; 3]) -> Option<[Vec3; 2]> {
    let plane = |t: [Vec3; 3]| { let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero(); (n, n.dot(t[0])) };
    let (pa, pb) = (plane(a), plane(b));
    let across = |t: [Vec3; 3], (n, d): (Vec3, f32)| -> Option<[Vec3; 2]> {
        let h = t.map(|p| n.dot(p) - d);
        let mut out = vec![];
        for i in 0..3 {
            let j = (i + 1) % 3;
            if (h[i] > 0.0) != (h[j] > 0.0) {
                out.push(t[i] + (t[j] - t[i]) * (h[i] / (h[i] - h[j])));
            }
        }
        (out.len() == 2).then(|| [out[0], out[1]])
    };
    let (x, y) = (across(a, pb)?, across(b, pa)?);
    let d = pa.0.cross(pb.0).normalize_or_zero();
    if d == Vec3::ZERO {
        return None;
    }
    let sort = |s: [Vec3; 2]| if s[0].dot(d) < s[1].dot(d) { s } else { [s[1], s[0]] };
    let (x, y) = (sort(x), sort(y));
    let lo = if x[0].dot(d) > y[0].dot(d) { x[0] } else { y[0] };
    let hi = if x[1].dot(d) < y[1].dot(d) { x[1] } else { y[1] };
    (hi.dot(d) - lo.dot(d) > 1e-7).then_some([lo, hi])
}

// ---------------------------------------------------------------- what runs along

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Runs {
    /// the rippled bead of a weld; `size` is its width
    Weld,
    /// hydraulic hose with crimped ends, hangs softly through the points
    Hose,
    /// steel pipe with bends, and flanges with bolts at its ends
    Pipe,
    /// wire rope of six strands
    Rope,
    /// round links; `size` is the thickness of their wire
    Chain,
    /// bicycle and drive chain with rollers and plates; `size` is the distance of the pins
    RollerChain,
    /// flat belt; `size` is its thickness
    Belt,
    /// crawler track: shoes on a chain; `size` is the length of a shoe
    Track,
    /// hexagon bolts on washers, `spacing` apart; `size` is their thread
    Bolts,
}
/// A wheel: an object's name, or its middle and radius [x, y, z, radius].
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Wheel {
    Object(String),
    Circle([f32; 4]),
}
/// Lay a machine part along a line: weld, hose, pipe, rope, chain, roller_chain, belt, track (crawler), bolts.
///
/// Say where with one of: `points`; `curve`; `between`: the seam where two objects touch is found by
/// itself, `{"kind": "weld", "between": ["Plate", "Beam"]}`; `object` with `select`: along edges of a mesh;
/// `wheels`: tight around them, `{"kind": "track", "wheels": [[0, 0, 0.5, 0.4], [3, 0, 0.5, 0.4]], "width": 0.5}`.
/// Everything is solid geometry with materials, ready for close views.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Along {
    kind: Runs,
    /// [[x, y, z], ...] in the world
    points: Option<Vec<Xyz>>,
    /// a curve object to follow
    curve: Option<String>,
    /// two objects (or groups, by their parent)
    between: Option<[String; 2]>,
    /// the mesh whose edges are meant
    object: Option<String>,
    /// its edges; default: the selected ones
    select: Option<Select>,
    wheels: Option<Vec<Wheel>>,
    /// wheels: the direction of their axles; default: found from the wheels
    axis: Option<Dir>,
    /// metres, see `kind`
    size: Option<f32>,
    /// belt, track, roller_chain: across, metres
    width: Option<f32>,
    /// points: the last joins the first
    #[serde(default)]
    closed: bool,
    /// radius at the corners; 0 keeps them sharp. Default: hose, rope and chain run in a soft curve, pipes have bends
    bend: Option<f32>,
    /// hang down this much between the points, metres
    #[serde(default)]
    sag: f32,
    /// hose, pipe: fittings or flanges at the ends
    #[serde(default = "yes")]
    ends: bool,
    /// bolts: distance between two
    spacing: Option<f32>,
    /// bolts, weld: take the points to the surface of this object, standing out from it
    on: Option<String>,
    /// bolts: where the heads point to; default: away from the surface, or up
    facing: Option<Dir>,
    /// chain, roller_chain, track, bolts: every piece is an object of its own (they share one mesh)
    #[serde(default)]
    separate: bool,
    /// instead of the usual one
    material: Option<String>,
    name: Option<String>,
    /// object to attach to
    parent: Option<String>,
    /// made when missing
    collection: Option<String>,
    /// another number = other small unevenness
    #[serde(default)]
    seed: u64,
}
impl Runs {
    fn title(self) -> &'static str {
        match self { Runs::Weld => "Weld", Runs::Hose => "Hose", Runs::Pipe => "Pipe", Runs::Rope => "Wire Rope", Runs::Chain => "Chain", Runs::RollerChain => "Roller Chain", Runs::Belt => "Belt", Runs::Track => "Track", Runs::Bolts => "Bolts" }
    }
    fn size(self) -> f32 {
        match self { Runs::Weld => 0.01, Runs::Hose => 0.03, Runs::Pipe => 0.06, Runs::Rope => 0.02, Runs::Chain => 0.012, Runs::RollerChain => 0.0254, Runs::Belt => 0.006, Runs::Track => 0.2, Runs::Bolts => 0.012 }
    }
    /// Name, preset and colour of the materials: the first is the one that `material` replaces.
    fn materials(self) -> &'static [(&'static str, &'static str, &'static str)] {
        const BOLT: (&str, &str, &str) = ("Bolt Steel", "machined_steel", "#8a8d91");
        match self {
            Runs::Weld => &[("Weld Bead", "weld", "#8f8c88")],
            Runs::Hose => &[("Hose Rubber", "hose_rubber", "#1d1e20"), ("Fitting Steel", "machined_steel", "#b7b4a6")],
            Runs::Pipe => &[("Pipe Steel", "cast_iron", "#6c7075"), BOLT],
            Runs::Rope => &[("Rope Wire", "wire_rope", "#8d9094")],
            Runs::Chain => &[("Chain Steel", "machined_steel", "#85888c")],
            Runs::RollerChain => &[("Chain Plates", "machined_steel", "#63666b"), ("Bright Steel", "machined_steel", "#c3c6ca")],
            Runs::Belt => &[("Belt Rubber", "hose_rubber", "#202124")],
            Runs::Track => &[("Track Steel", "cast_iron", "#4f5256"), ("Bright Steel", "machined_steel", "#c3c6ca"), BOLT],
            Runs::Bolts => &[BOLT],
        }
    }
}
/// Solids that were made, and pieces that are repeated: a name, its shape, and where it goes.
#[derive(Default)]
struct Made {
    solid: Build,
    pieces: Vec<Build>,
    places: Vec<(usize, Frame)>,
}

fn weld(out: &mut Build, l: &Line, w: f32, r: &mut Rng) {
    let (length, rad) = (l.length(), w / 2.0);
    let n = (length / (w * 0.34)).round().max(2.0) as usize;
    let pitch = length / n as f32;
    const PARTS: usize = 4;
    const SIDES: usize = 10;
    let uneven: Vec<f32> = (0..n).map(|_| r.range(0.94, 1.06)).collect();
    let rows = (0..if l.closed { n * PARTS } else { n * PARTS + 1 }).map(|i| {
        let t = (i % PARTS) as f32 / PARTS as f32;
        let s = i as f32 * pitch / PARTS as f32;
        // each ripple is high where it begins and sinks towards the next
        let mut k = uneven[(i / PARTS).min(n - 1)] * (1.0 - 0.17 * t * t - if t == 0.0 { 0.10 } else { 0.0 });
        if !l.closed {
            let e = (s.min(length - s) / rad).min(1.0);
            k *= 0.35 + 0.65 * (e * (2.0 - e)).sqrt();
        }
        (0..SIDES).map(|j| {
            let a = TAU * j as f32 / SIDES as f32;
            // seen from above the ripples are bows
            let f = l.frame((s - w * 0.26 * a.sin().powi(2)).clamp(if l.closed { f32::MIN } else { 0.0 }, f32::MAX));
            f.p(rad * k * a.cos() * 0.9, rad * k * a.sin(), 0.0)
        }).collect()
    }).collect::<Vec<Vec<Vec3>>>();
    out.skin(&rows, l.closed);
}
fn tube(out: &mut Build, l: &Line, a: f32, b: f32, r: f32, sides: usize) {
    let rows: Vec<Vec<Vec3>> = l.stops(a, b).into_iter().map(|s| { let f = l.frame(s); (0..sides).map(|j| { let (y, x) = (TAU * j as f32 / sides as f32).sin_cos(); f.p(x * r, y * r, 0.0) }).collect() }).collect();
    out.skin(&rows, l.closed);
}
fn hose(out: &mut Build, l: &Line, d: f32, ends: bool) {
    let (r, n) = (d / 2.0, l.length());
    let ends = ends && !l.closed && n > 11.0 * r;
    let cut = if ends { 2.0 * r } else { 0.0 };
    tube(out.paint(0), l, cut, n - cut, r, 20);
    if ends {
        out.paint(1);
        for (s, k) in [(0.0, 1.0), (n, -1.0)] {
            let f = l.frame(s);
            let f = Frame { z: f.z * k, y: f.y * k, ..f };
            out.lathe(&f, &[[0.55 * r, 0.0], [0.62 * r, 0.06 * r], [0.62 * r, 0.7 * r]], 20);
            out.lathe(&f, &[[1.28 * r, 0.6 * r], [1.38 * r, 0.7 * r], [1.38 * r, 1.5 * r], [1.28 * r, 1.6 * r]], 6);
            let mut p = vec![[0.9 * r, 1.5 * r], [0.95 * r, 1.9 * r], [1.24 * r, 1.95 * r]];
            // pressed on in rings
            for i in 0..4 {
                let h = 2.15 + 0.52 * i as f32;
                p.extend([[1.24 * r, h * r], [1.15 * r, (h + 0.07) * r], [1.15 * r, (h + 0.2) * r], [1.24 * r, (h + 0.27) * r]]);
            }
            p.extend([[1.24 * r, 4.15 * r], [1.14 * r, 4.3 * r], [0.9 * r, 4.3 * r]]);
            out.lathe(&f, &p, 24);
        }
    }
}
fn pipe(out: &mut Build, l: &Line, d: f32, ends: bool) {
    let (r, n) = (d / 2.0, l.length());
    tube(out.paint(0), l, 0.0, n, r, 24);
    if ends && !l.closed && n > 3.0 * r {
        for (s, k) in [(0.0, 1.0), (n, -1.0)] {
            let f = l.frame(s);
            let f = Frame { z: f.z * k, y: f.y * k, ..f };
            out.paint(0).lathe(&f, &[[1.3 * r, 0.0], [1.95 * r, 0.0], [2.0 * r, 0.04 * r], [2.0 * r, 0.3 * r], [1.95 * r, 0.34 * r], [1.35 * r, 0.34 * r], [1.1 * r, 0.75 * r], [1.0 * r, 0.8 * r]], 48);
            out.paint(1);
            for i in 0..8 {
                let (y, x) = (TAU * (i as f32 + 0.5) / 8.0).sin_cos();
                out.bolt(&Frame { o: f.p(1.66 * r * x, 1.66 * r * y, 0.338 * r), ..f }, 0.17 * r);
            }
        }
    }
}
fn rope(out: &mut Build, l: &Line, d: f32) {
    let (r, n) = (d / 2.0, l.length());
    let turns = (n / (6.5 * d)).round().max(1.0);
    let steps = (turns * 15.0) as usize;
    let lean = (TAU * turns * 2.0 * r / 3.0 / n).atan();
    let rows = if l.closed { steps } else { steps + 1 };
    for k in 0..7 {
        // the seventh lies straight in the middle
        let (off, thick) = if k < 6 { (r * 2.0 / 3.0, r * 0.345) } else { (0.0, r * 0.36) };
        let v: Vec<Vec<Vec3>> = (0..rows).map(|i| {
            let s = n * i as f32 / steps as f32;
            let f = l.frame(s);
            let (y, x) = (TAU * (k as f32 / 6.0 + turns * i as f32 / steps as f32)).sin_cos();
            let away = f.x * x + f.y * y;
            let side = f.z.cross(away);
            let b = if k < 6 { side * lean.cos() - f.z * lean.sin() } else { side };
            (0..8).map(|j| { let (q, p) = (TAU * j as f32 / 8.0).sin_cos(); f.o + away * (off + p * thick) + b * (q * thick) }).collect()
        }).collect();
        out.skin(&v, l.closed);
    }
}
fn belt(out: &mut Build, l: &Line, thick: f32, width: f32) {
    let (t, w, c) = (thick / 2.0, width / 2.0, thick * 0.2);
    let o = [[-t, -w + c], [-t, w - c], [-t + c, w], [t - c, w], [t, w - c], [t, -w + c], [t - c, -w], [-t + c, -w]];
    let rows: Vec<Vec<Vec3>> = l.stops(0.0, l.length()).into_iter().map(|s| { let f = l.frame(s); o.iter().map(|p| f.p(p[0], p[1], 0.0)).collect() }).collect();
    out.skin(&rows, l.closed);
}
/// Even steps of about `pitch`: both ends of every piece, as frames with X along, Z outwards, in the middle.
fn steps(l: &Line, pitch: f32, even: bool) -> Vec<(Frame, f32)> {
    let n = l.length() / pitch;
    let n = if l.closed { if even { 2.0 * (n / 2.0).round().max(2.0) } else { n.round().max(3.0) } } else { (n + 1e-3).floor().max(1.0) } as usize;
    let (first, step) = if l.closed { (0.0, l.length() / n as f32) } else { ((l.length() - n as f32 * pitch).max(0.0) / 2.0, pitch.min(l.length())) };
    (0..n).map(|i| {
        let s = first + i as f32 * step;
        let (a, b, f) = (l.place(s), l.place(s + step), l.frame(s + step / 2.0));
        let g = Frame::new((a + b) / 2.0, f.x, b - a);
        // Z stays as near to the outside as it can while X goes exactly from end to end
        let x = (b - a).normalize_or(g.x);
        let z = f.x.reject_from_normalized(x).normalize_or(g.z);
        (Frame { o: g.o, x, y: z.cross(x), z }, a.distance(b))
    }).collect()
}
fn chain(out: &mut Made, l: &Line, d: f32) {
    let r = 1.18 * d;
    let h = 2.0 * d - r;
    let mut way: Vec<(Vec3, Vec3)> = vec![];
    for (c, from) in [(h, -0.5), (-h, 0.5)] {
        way.extend((0..=9).map(|i| { let (y, x) = (PI * (from + i as f32 / 9.0)).sin_cos(); (vec3(c + r * x, r * y, 0.0), vec3(x, y, 0.0)) }));
    }
    let rows: Vec<Vec<Vec3>> = way.iter().map(|(p, n)| (0..10).map(|j| { let (b, a) = (TAU * j as f32 / 10.0).sin_cos(); *p + (*n * a + Vec3::Z * b) * d / 2.0 }).collect()).collect();
    let mut link = Build::default();
    link.skin(&rows, true);
    out.pieces.push(link);
    for (i, (f, _)) in steps(l, 3.0 * d, true).into_iter().enumerate() {
        // every second link stands across
        let f = if i % 2 == 0 { f } else { Frame { y: f.z, z: -f.y, ..f } };
        out.places.push((0, f));
    }
}
fn roller_chain(out: &mut Made, l: &Line, p: f32, width: f32) {
    let waist: Vec<[f32; 2]> = {
        let (r, n) = (0.44 * p, 9);
        let arc = |c: f32, from: f32| (0..=n).map(move |i| { let (y, x) = (PI * from + PI * 1.0 * i as f32 / n as f32).sin_cos(); [c + r * x, r * y] });
        let mut o: Vec<[f32; 2]> = arc(0.5 * p, -0.5).collect();
        o.extend([[0.16 * p, 0.33 * p], [-0.16 * p, 0.33 * p]]);
        o.extend(arc(-0.5 * p, 0.5));
        o.extend([[-0.16 * p, -0.33 * p], [0.16 * p, -0.33 * p]]);
        o
    };
    let (w, t) = (width / 2.0, 0.11 * p);
    // the plates stand on edge: their outline lies in X and Z, their thickness goes along Y
    let side = Frame { o: Vec3::ZERO, x: Vec3::X, y: Vec3::Z, z: Vec3::NEG_Y };
    let pin = |x: f32| Frame { o: vec3(x, 0.0, 0.0), x: Vec3::X, y: Vec3::Z, z: Vec3::NEG_Y };
    for outer in [false, true] {
        let mut b = Build::default();
        for s in [-1.0, 1.0] {
            let y = if outer { [s * (w + t * 1.15), s * (w + t * 2.15)] } else { [s * w, s * (w + t)] };
            b.paint(0).slab(&side, &waist, y, t * 0.18);
            b.paint(1);
            if outer {
                let e = w + t * 2.55;
                b.lathe(&pin(s * p / 2.0), &[[0.12 * p, -e], [0.155 * p, -e + 0.04 * p], [0.155 * p, e - 0.04 * p], [0.12 * p, e]], 16);
            } else {
                b.lathe(&pin(s * p / 2.0), &[[0.29 * p, -w * 0.97], [0.312 * p, -w * 0.97 + 0.02 * p], [0.312 * p, w * 0.97 - 0.02 * p], [0.29 * p, w * 0.97]], 20);
            }
        }
        out.pieces.push(b);
    }
    for (i, (f, _)) in steps(l, p, true).into_iter().enumerate() {
        out.places.push((i % 2, f));
    }
}
/// A shoe with one bar, two rails of the chain with their eyes, the pin and four bolts.
fn track(out: &mut Made, l: &Line, pitch: f32, width: f32) {
    let all = steps(l, pitch, false);
    let k = all[0].1 / 0.2924;
    let s = |v: &[[f32; 2]]| -> Vec<[f32; 2]> { v.iter().map(|p| [p[0] * k, p[1] * k]).collect() };
    let (w, rail) = (width / 2.0, (0.137 * width).max(0.09 * k));
    let across = Frame { o: Vec3::ZERO, x: Vec3::X, y: Vec3::Z, z: Vec3::NEG_Y };
    let mut b = Build::default();
    b.slab(&across, &s(&[[-0.140, 0.050], [-0.132, 0.044], [0.118, 0.044], [0.136, 0.052], [0.140, 0.062], [0.122, 0.072], [0.058, 0.074], [0.050, 0.126], [0.030, 0.126], [0.020, 0.074], [-0.082, 0.074], [-0.090, 0.150], [-0.114, 0.150], [-0.124, 0.074], [-0.138, 0.066]]), [-w, w], 0.004 * k);
    let eye: Vec<[f32; 2]> = (0..24).map(|i| { let (y, x) = (TAU * i as f32 / 24.0).sin_cos(); [0.042 * x, 0.042 * y] }).collect();
    for e in [-1.0, 1.0] {
        b.paint(0).slab(&across, &s(&[[-0.1, -0.036], [0.1, -0.036], [0.112, -0.02], [0.112, 0.044], [-0.112, 0.044], [-0.112, -0.02]]), [e * rail - 0.026 * k, e * rail + 0.026 * k], 0.004 * k);
        // the eyes of neighbours lie side by side on one pin
        for (x, off) in [(-1.0, 0.0135), (1.0, -0.0135)] {
            let y = e * (rail + off * k);
            let o: Vec<[f32; 2]> = eye.iter().map(|p| [p[0] + x * 0.1462, p[1]]).collect();
            b.slab(&across, &s(&o), [y - 0.012 * k, y + 0.012 * k], 0.003 * k);
            b.slab(&across, &s(&[[x * 0.085, -0.034], [x * 0.146, -0.040], [x * 0.146, 0.040], [x * 0.085, 0.040]]), [y - 0.0118 * k, y + 0.0118 * k], 0.0);
        }
        b.paint(2);
        for x in [-0.042, 0.006] {
            for d in [-0.055, 0.055] {
                b.bolt(&HERE.inner([x * k, e * rail + d * k, 0.0735 * k], Vec3::Z, Vec3::X), 0.014 * k);
            }
        }
    }
    let pin = Frame { o: vec3(0.1462 * k, 0.0, 0.0), ..across };
    let e = rail + 0.045 * k;
    b.paint(1).lathe(&pin, &[[0.015 * k, -e], [0.019 * k, -e + 0.004 * k], [0.019 * k, e - 0.004 * k], [0.015 * k, e]], 20);
    out.pieces.push(b);
    out.places.extend(all.into_iter().map(|(f, _)| (0, f)));
}

fn along(s: &mut Session, p: Along) -> Result<Value> {
    let given = [("points", p.points.is_some()), ("curve", p.curve.is_some()), ("between", p.between.is_some()), ("object", p.object.is_some() || p.select.is_some()), ("wheels", p.wheels.is_some())];
    let n = given.iter().filter(|g| g.1).count();
    if n != 1 {
        let had: Vec<&str> = given.iter().filter(|g| g.1).map(|g| g.0).collect();
        return Err(Error::invalid(if n == 0 { "say where: pass \"points\", \"curve\", \"between\" (two objects), \"object\" with \"select\", or \"wheels\"".to_string() } else { format!("pass only one of {}", had.join(", ")) }));
    }
    let size = p.size.unwrap_or(p.kind.size());
    finite("size", [size, p.width.unwrap_or(1.0), p.bend.unwrap_or(0.0), p.sag, p.spacing.unwrap_or(1.0)])?;
    if size <= 0.0 || p.width.is_some_and(|w| w <= 0.0) || p.spacing.is_some_and(|x| x <= 0.0) {
        return Err(Error::invalid("\"size\", \"width\" and \"spacing\" must be more than 0"));
    }
    if p.kind == Runs::Track && p.wheels.is_none() && p.axis.is_none() && !p.closed {
        s.note("a track usually goes around \"wheels\"");
    }
    let width = p.width.unwrap_or(size * match p.kind { Runs::Belt => 7.0, Runs::Track => 3.0, _ => 0.6 });

    // ---- the lines: points, what points outwards, closed
    let mut raw: Vec<(Vec<Vec3>, Option<Vec<Vec3>>, bool)> = vec![];
    let mut soft = true;
    if let Some(l) = &p.points {
        raw.push((l.iter().map(|x| x.0).collect(), None, p.closed));
    } else if let Some(c) = &p.curve {
        let v = s.sub("curve.info", json!({ "object": c, "samples": 400 }))?;
        for l in v["lines"].as_array().into_iter().flatten() {
            let at = l["samples"].as_array().into_iter().flatten().filter_map(|x| serde_json::from_value::<[f32; 3]>(x["at"].clone()).ok()).map(Vec3::from).collect();
            raw.push((at, None, l["closed"].as_bool().unwrap_or(false)));
        }
        soft = false;
    } else if let Some([a, b]) = &p.between {
        for n in [a, b] { s.doc.object(n)?; }
        let (x, y) = (solids(s, std::slice::from_ref(a)), solids(s, std::slice::from_ref(b)));
        if x.is_empty() || y.is_empty() {
            return Err(Error::invalid(format!("\"{}\" has no visible surface", if x.is_empty() { a } else { b })));
        }
        let near = size * 0.06;
        let found = seam(&x, &y, near);
        if found.is_empty() {
            return Err(Error::invalid(format!("\"{a}\" and \"{b}\" do not touch; bring them together first, see place.on and place.measure")));
        }
        raw.extend(chained(&found, near * 0.3).into_iter().map(|(l, u, c)| (l, Some(u), c)));
        // crumbs where corners just graze each other
        let long = |l: &[Vec3]| l.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        raw.retain(|r| long(&r.0) > size * 0.5);
        soft = false;
    } else if let Some(w) = &p.wheels {
        let lift = match p.kind { Runs::Track => 0.036 / 0.2924 * size, Runs::Chain => 1.75 * size, Runs::RollerChain => 0.0, _ => size / 2.0 };
        let mut all = vec![];
        let mut axle = None;
        for w in w {
            all.push(match w {
                Wheel::Circle([x, y, z, r]) => (vec3(*x, *y, *z), *r),
                Wheel::Object(n) => {
                    let b = s.bounds(n)?;
                    let d = b.size();
                    let thin = (0..3).min_by(|i, j| d[*i].total_cmp(&d[*j])).unwrap();
                    axle.get_or_insert(Vec3::AXES[thin]);
                    // the teeth of a sprocket stand between the rollers
                    let r = (d.element_sum() - d[thin]) / 4.0;
                    (b.center(), if p.kind == Runs::RollerChain { r - 0.3 * size } else { r })
                }
            });
        }
        if all.is_empty() || all.iter().any(|w| !(w.0.is_finite() && w.1 > 0.0 && w.1.is_finite())) {
            return Err(Error::invalid("\"wheels\" are names of objects or [x, y, z, radius] with a radius of more than 0"));
        }
        let first = all[0].0;
        let far = all.iter().map(|w| w.0 - first).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
        let plane = all.iter().map(|w| far.cross(w.0 - first)).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
        let axis = match &p.axis {
            Some(d) => d.0,
            None if plane.length() > 1e-4 * far.length_squared() && plane.length() > 1e-9 => plane,
            None => axle.unwrap_or(if far.length() < 1e-6 { Vec3::Y } else { Vec3::Z.cross(far).normalize_or(Vec3::Y) }),
        }.normalize_or(Vec3::Y);
        all.iter_mut().for_each(|w| w.1 += lift);
        let (l, u) = around(&all, axis, p.sag)?;
        raw.push((l, Some(u), true));
        soft = false;
    } else {
        let w = Work::world(s, p.object.as_deref())?;
        let t = Topo::new(&w.mesh);
        let n = w.mesh.face_normals();
        let pieces: Vec<Piece> = w.pick(&p.select, Domain::Edge, NONE)?.into_iter().map(|e| {
            let up: Vec3 = t.edge_faces(e).map(|f| n[f as usize]).sum();
            (w.mesh.edges[e as usize].map(|v| w.mesh.positions[v as usize] + w.origin), up.normalize_or(Vec3::Z))
        }).collect();
        raw.extend(chained(&pieces, 1e-5).into_iter().map(|(l, u, c)| (l, Some(u), c)));
        soft = false;
    }
    if raw.is_empty() {
        return Err(Error::invalid("there is no line to follow"));
    }
    let on = match &p.on {
        Some(n) => { s.doc.object(n)?; let x = solids(s, std::slice::from_ref(n)); if x.is_empty() { return Err(Error::invalid(format!("\"{n}\" has no visible surface"))) } x }
        None => vec![],
    };
    let mut lines = vec![];
    for (at, up, closed) in raw {
        let (at, up) = match up {
            Some(u) => (at, Some(u)),
            None => {
                let at = if p.wheels.is_none() { sagging(&at, closed, p.sag) } else { at };
                let at = match (p.bend, p.kind) {
                    (Some(r), _) => bends(&at, closed, r),
                    (None, Runs::Pipe) if soft => bends(&at, closed, size * 1.6),
                    (None, Runs::Weld | Runs::Bolts) => at,
                    _ if soft => smooth(&at, closed),
                    _ => at,
                };
                (at, None)
            }
        };
        let (mut at, mut up) = (at, up);
        if !on.is_empty() {
            // close enough together to follow the surface
            let l = Line::new(at, up, closed)?;
            let n = ((l.length() / size.max(1e-4)).ceil() as usize).clamp(2, 2000);
            let hits: Vec<(Vec3, Vec3)> = (0..if l.closed { n } else { n + 1 }).filter_map(|i| {
                let q = l.place(l.length() * i as f32 / n as f32);
                on.iter().filter_map(|x| {
                    let h = x.bvh.nearest(x.to_local.transform_point3(q), f32::MAX)?;
                    Some((x.to_world.transform_point3(h.position), Vec3::from(x.to_local.matrix3.transpose() * Vec3A::from(h.normal)).normalize_or(Vec3::Z)))
                }).min_by(|a, b| a.0.distance(q).total_cmp(&b.0.distance(q)))
            }).collect();
            at = hits.iter().map(|h| h.0).collect();
            up = Some(hits.iter().map(|h| h.1).collect());
        }
        lines.push(Line::new(at, up, closed)?);
    }
    let length: f32 = lines.iter().map(|l| l.length()).sum();
    // what it will weigh, before it is made
    let verts = length / size * match p.kind { Runs::Weld => 118.0, Runs::Rope => 130.0, Runs::Chain => 67.0, Runs::RollerChain => 200.0, Runs::Track => 700.0, _ => 0.0 };
    if verts > 4e6 {
        return Err(Error::invalid(format!("a {} of {} m with \"size\" {} would have about {:.0} million points; use a bigger \"size\" or a shorter line", p.kind.title().to_lowercase(), num(length), num(size), verts / 1e6)));
    }

    // ---- what runs along them
    let mut made = Made::default();
    let mut r = Rng::new(p.seed ^ 0x77e1d);
    for l in &lines {
        match p.kind {
            Runs::Weld => weld(&mut made.solid, l, size, &mut r),
            Runs::Hose => hose(&mut made.solid, l, size, p.ends),
            Runs::Pipe => pipe(&mut made.solid, l, size, p.ends),
            Runs::Rope => rope(&mut made.solid, l, size),
            Runs::Belt => belt(&mut made.solid, l, size, width),
            Runs::Chain | Runs::RollerChain | Runs::Track => {
                let mut m = Made::default();
                match p.kind { Runs::Chain => chain(&mut m, l, size), Runs::RollerChain => roller_chain(&mut m, l, size, width), _ => track(&mut m, l, size, width) }
                // pieces fit their own line: shoes are as long as the steps came out
                let first = made.pieces.len();
                made.pieces.extend(m.pieces);
                made.places.extend(m.places.into_iter().map(|(k, f)| (k + first, f)));
            }
            Runs::Bolts => {
                if made.pieces.is_empty() {
                    let mut b = Build::default();
                    b.bolt(&HERE, size);
                    made.pieces.push(b);
                }
                let gap = p.spacing.unwrap_or(size * 8.0);
                let n = (l.length() / gap).round().max(1.0);
                if n > 20_000.0 {
                    return Err(Error::invalid(format!("that makes {n} bolts; use a bigger \"spacing\"")));
                }
                for i in 0..if l.closed { n } else { n + 1.0 } as usize {
                    let f = l.frame(l.length() * i as f32 / n);
                    let up = p.facing.as_ref().map_or(f.x, |d| d.0.normalize_or(f.x));
                    let turned = Quat::from_axis_angle(up, r.range(0.0, PI / 3.0)) * f.z;
                    made.places.push((0, Frame::new(f.o, up, turned)));
                }
            }
        }
    }

    // ---- into the document
    if let Some(m) = &p.material {
        s.doc.material(m)?;
    }
    let mut materials = vec![];
    for (i, (name, preset, color)) in p.kind.materials().iter().enumerate() {
        materials.push(match &p.material {
            Some(m) if i == 0 => m.clone(),
            _ if s.doc.materials.contains_key(*name) => name.to_string(),
            _ => { s.sub("material.add", json!({ "name": name, "preset": preset, "color": color }))?; name.to_string() }
        });
    }
    let title = p.name.clone().unwrap_or(p.kind.title().into());
    let place = |name: &str, at: Vec3, rot: Vec3, parent: Option<&String>| -> Result<Placement> {
        Ok(serde_json::from_value(json!({ "name": name, "location": at.to_array(), "rotation": rot.to_array().map(f32::to_degrees), "parent": parent, "collection": p.collection }))?)
    };
    let count = made.places.len();
    let mut names = vec![];
    if p.separate && count > 0 {
        let middle = made.places.iter().map(|x| x.1.o).sum::<Vec3>() / count as f32;
        let root = place_new(s, ObjectData::Empty, &title, &place(&title, middle, Vec3::ZERO, p.parent.as_ref())?)?;
        let mut data = vec![];
        for b in made.pieces {
            let m = b.mesh(Vec3::ZERO, &materials)?;
            data.push(s.doc.add_mesh(&format!("{title} Piece"), m));
        }
        for (k, f) in &made.places {
            let (z, y, x) = Quat::from_mat3(&Mat3::from_cols(f.x, f.y, f.z)).to_euler(EulerRot::ZYX);
            place_new(s, ObjectData::Mesh(data[*k].clone()), &title, &place(&format!("{title} Piece"), f.o, vec3(x, y, z), Some(&root))?)?;
        }
        names.push(root);
    } else {
        for (k, f) in &made.places {
            made.solid.put(&made.pieces[*k], f);
        }
        let b = Aabb::from_points(&made.solid.points);
        let m = made.solid.mesh(b.center(), &materials)?;
        let data = s.doc.add_mesh(&title, m);
        names.push(place_new(s, ObjectData::Mesh(data), &title, &place(&title, b.center(), Vec3::ZERO, p.parent.as_ref())?)?);
    }
    s.doc.selection.objects = names.iter().cloned().collect();
    s.doc.selection.active = names.first().cloned();
    let mut r = crate::domains::places(s, &names);
    r["length"] = num(length);
    if lines.len() > 1 {
        r["lines"] = json!(lines.len());
    }
    if count > 0 {
        r["pieces"] = json!(count);
    }
    Ok(r)
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.along", along);
}
