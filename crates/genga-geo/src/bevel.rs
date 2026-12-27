//! Bevelling, used by the BEVEL modifier and by `mesh.bevel`.
//!
//! Around every bevelled vertex the faces are laid out as a fan. Between two bevelled edges a point
//! takes the place of the vertex; across each bevelled edge runs an arc from the point on its right
//! to the one on its left (seen from outside, looking away from the vertex). Strips join the arcs at
//! both ends of an edge, and where three or more arcs meet a [`patch`] closes the hole. All points
//! move linearly with the width, so the largest width that fits follows from one trial.

mod patch;

use crate::carry::*;
use genga_core::*;
use patch::Patch;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BevelOptions {
    pub width: f32,
    pub segments: u32,
    /// 0.5 = round, 1 = square outwards, 0 = inwards
    pub profile: f32,
    /// keep neighbouring edges from overlapping
    pub clamp: bool,
    pub harden_normals: bool,
}
impl Default for BevelOptions {
    fn default() -> Self {
        BevelOptions { width: 0.1, segments: 1, profile: 0.5, clamp: true, harden_normals: false }
    }
}

/// Bevel edges; `width_factor` scales the width per listed edge (empty = 1). Returns the new mesh
/// and its new faces. Edges that do not lie between exactly two faces are left alone. The faces that
/// were there before keep their numbers unless some of them vanish.
pub fn bevel_edges(m: &Mesh, edges: &[u32], width_factor: &[f32], o: &BevelOptions) -> Result<(Mesh, Vec<u32>)> {
    if let Some(e) = edges.iter().find(|e| **e as usize >= m.edge_count()) {
        return Err(Error::invalid(format!("edge {e} does not exist, the mesh has {} edges", m.edge_count())));
    }
    if !width_factor.is_empty() && width_factor.len() != edges.len() {
        return Err(Error::invalid(format!("{} width factors for {} edges", width_factor.len(), edges.len())));
    }
    let mut factor = vec![0.0f32; m.edge_count()];
    for (i, e) in edges.iter().enumerate() {
        factor[*e as usize] = width_factor.get(i).copied().unwrap_or(1.0).max(0.0);
    }
    Bevel::new(m, o, factor, false)
}
/// Cut off corners instead.
pub fn bevel_verts(m: &Mesh, verts: &[u32], o: &BevelOptions) -> Result<(Mesh, Vec<u32>)> {
    if let Some(v) = verts.iter().find(|v| **v as usize >= m.vert_count()) {
        return Err(Error::invalid(format!("vertex {v} does not exist, the mesh has {} vertices", m.vert_count())));
    }
    let mut factor = vec![0.0f32; m.vert_count()];
    verts.iter().for_each(|v| factor[*v as usize] = 1.0);
    Bevel::new(m, o, factor, true)
}

pub(crate) fn modifier(m: &Mesh, o: &BevelOptions, limit: BevelLimit, angle: f32, affect: BevelAffect, group: &str) -> Result<Mesh> {
    let weights = group_weights(m, group);
    if affect == BevelAffect::Vertices {
        let mut factor = vec![1.0f32; m.vert_count()];
        match limit {
            BevelLimit::Vgroup => factor.iter_mut().enumerate().for_each(|(v, f)| *f = weights.as_ref().map_or(0.0, |w| if w[v] >= 0.5 { w[v] } else { 0.0 })),
            BevelLimit::Weight => {
                factor.fill(0.0);
                for (e, w) in m.edges.iter().zip(&m.edge_bevel_weight) {
                    e.iter().for_each(|v| factor[*v as usize] = factor[*v as usize].max(*w));
                }
            }
            _ => {}
        }
        return Ok(Bevel::new(m, o, factor, true)?.0);
    }
    let mut factor = vec![1.0f32; m.edge_count()];
    match limit {
        BevelLimit::None => {}
        BevelLimit::Weight => (0..m.edge_count()).for_each(|e| factor[e] = m.edge_bevel_weight.get(e).copied().unwrap_or(0.0)),
        BevelLimit::Vgroup => (0..m.edge_count()).for_each(|e| factor[e] = weights.as_ref().is_some_and(|w| m.edges[e].iter().all(|v| w[*v as usize] >= 0.5)) as u32 as f32),
        BevelLimit::Angle => {
            let (n, faces, ec) = (m.face_normals(), corner_faces(m), edge_corners(m));
            let cos = angle.cos();
            for (e, f) in factor.iter_mut().enumerate() {
                let c = ec.of(e);
                *f = (c.len() == 2 && n[faces[c[0] as usize] as usize].dot(n[faces[c[1] as usize] as usize]) < cos - 1e-6) as u32 as f32;
            }
        }
    }
    Ok(Bevel::new(m, o, factor, false)?.0)
}

/// Points of a quarter superellipse from (1, 0) to (0, 1), evenly spaced; (1, 1) is the old edge.
fn profile_points(profile: f32, n: usize) -> Vec<Vec2> {
    let p = if profile.is_finite() { profile.clamp(0.0, 1.0) } else { 0.5 };
    if (p - 0.5).abs() < 1e-4 {
        return (0..=n).map(|j| if j == n { Vec2::Y } else { Vec2::from_angle(PI * 0.5 * j as f32 / n as f32) }).collect();
    }
    let line: Vec<Vec2> = if p > 0.995 {
        vec![Vec2::X, Vec2::ONE, Vec2::Y]
    } else if p < 0.02 {
        vec![Vec2::X, Vec2::ZERO, Vec2::Y]
    } else {
        let r = -std::f32::consts::LN_2 / p.sqrt().ln();
        const FINE: usize = 512;
        (0..=FINE).map(|i| {
            let (s, c) = (PI * 0.5 * i as f32 / FINE as f32).sin_cos();
            if i == FINE { Vec2::Y } else { vec2(c.powf(2.0 / r), s.powf(2.0 / r)) }
        }).collect()
    };
    let mut at = vec![0.0f32];
    line.windows(2).for_each(|w| at.push(at[at.len() - 1] + w[0].distance(w[1])));
    let total = at[at.len() - 1];
    (0..=n)
        .map(|j| {
            let s = total * j as f32 / n as f32;
            let i = at.partition_point(|x| *x < s).clamp(1, line.len() - 1);
            line[i - 1].lerp(line[i], ((s - at[i - 1]) / (at[i] - at[i - 1]).max(1e-20)).clamp(0.0, 1.0))
        })
        .collect()
}

/// (old corner, weight)
type Mix = Vec<(u32, f32)>;

/// A new point: where it goes when the width is 1.
#[derive(Clone, Copy)]
struct Point {
    step: Vec3,
    /// a corner at the vertex whose face it lies in
    corner: u32,
}
/// A rounded line between two points; `mid` is where a sharp corner would be.
struct Side {
    a: usize,
    b: usize,
    mid: Vec3,
    /// where the surface goes on beyond this side: along a bevelled edge, or into a face
    out: Option<Vec3>,
    /// patch vertices along it mix their texture coordinates from these corners
    face: Option<u32>,
}
#[derive(Clone, Copy)]
enum Item {
    Vertex,
    Point(usize),
    /// all points of a side, backwards if true
    Side(usize, bool),
}
enum Cap {
    Nothing,
    /// sides in a circle
    Patch(Vec<usize>),
    /// triangles from the item to the sides
    Fan(Item, Vec<usize>),
    Polygon(Vec<Item>),
}
/// One end of a bevelled edge.
#[derive(Clone, Copy)]
struct End {
    side: usize,
    backwards: bool,
    /// corners at the vertex in the faces on both sides of the edge
    left: u32,
    right: u32,
}
/// What replaces a vertex in one fan of faces.
struct Plan {
    vert: u32,
    corners: Vec<u32>,
    points: Vec<Point>,
    sides: Vec<Side>,
    /// per corner of the fan
    items: Vec<Vec<Item>>,
    /// per bevelled edge
    ends: Vec<(u32, End)>,
    cap: Cap,
}
struct Fan {
    edges: Vec<u32>,
    corners: Vec<u32>,
    closed: bool,
}

/// The new vertices of a plan.
struct Ids {
    points: Vec<u32>,
    /// all points of a side, both ends included
    sides: Vec<Vec<u32>>,
    patch: Vec<u32>,
}

struct Bevel<'a> {
    m: &'a Mesh,
    faces: Vec<u32>,
    ec: Rows,
    vc: Rows,
    normals: Vec<Vec3>,
    profile: Vec<Vec2>,
    /// the same with as many points as patches are worked out with
    fine: Vec<Vec2>,
    n: usize,
}
impl<'a> Bevel<'a> {
    #[allow(clippy::new_ret_no_self)]
    fn new(m: &'a Mesh, o: &BevelOptions, mut factor: Vec<f32>, verts: bool) -> Result<(Mesh, Vec<u32>)> {
        let same = || Ok((m.clone(), vec![]));
        if !o.width.is_finite() || o.width <= 0.0 {
            return same();
        }
        let n = o.segments.clamp(1, 100) as usize;
        let b = Bevel { m, faces: corner_faces(m), ec: edge_corners(m), vc: vert_corners(m), normals: m.face_normals(), profile: profile_points(o.profile, n), fine: profile_points(o.profile, n * patch::finer(n)), n };
        let mut wires = vec![];
        let mut plans = vec![];
        if verts {
            let loose = Rows::new(m.vert_count(), || m.edges.iter().enumerate().filter(|(e, _)| b.ec.of(*e).is_empty()).flat_map(|(i, e)| [(e[0], i as u32), (e[1], i as u32)]));
            for v in (0..m.vert_count()).filter(|v| factor[*v] > 0.0) {
                let l = loose.of(v);
                if b.vc.of(v).is_empty() && l.len() == 2 {
                    wires.push((v as u32, [l[0], l[1]], factor[v]));
                }
                if l.is_empty() {
                    plans.extend(b.fans(v).iter().filter_map(|f| b.plan_vertex(v as u32, f, factor[v])));
                }
            }
        } else {
            for (e, f) in factor.iter_mut().enumerate() {
                if *f > 0.0 && !b.can_bevel(e as u32) {
                    *f = 0.0;
                }
            }
            let mut on = vec![false; m.vert_count()];
            m.edges.iter().zip(&factor).filter(|(_, f)| **f > 0.0).for_each(|(e, _)| e.iter().for_each(|v| on[*v as usize] = true));
            for v in (0..m.vert_count()).filter(|v| on[*v]) {
                plans.extend(b.fans(v).iter().filter_map(|f| b.plan_edges(v as u32, f, &factor)));
            }
        }
        if plans.is_empty() && wires.is_empty() {
            return same();
        }
        let width = b.widths(&plans, &wires, &factor, verts, o);
        b.build(plans, wires, width, o)
    }

    fn at(&self, v: u32) -> Vec3 {
        self.m.positions[v as usize]
    }
    /// The edge that enters a corner, and the one that leaves it.
    fn edges_of(&self, c: u32) -> [u32; 2] {
        [self.m.corner_edges[prev_corner(self.m, self.faces[c as usize], c) as usize], self.m.corner_edges[c as usize]]
    }
    fn next(&self, c: u32) -> u32 {
        next_corner(self.m, self.faces[c as usize], c)
    }
    fn prev(&self, c: u32) -> u32 {
        prev_corner(self.m, self.faces[c as usize], c)
    }
    /// Direction of an edge away from a vertex.
    fn dir(&self, e: u32, v: u32) -> Vec3 {
        let [a, b] = self.m.edges[e as usize];
        (self.at(if a == v { b } else { a }) - self.at(v)).normalize_or_zero()
    }
    /// Two faces that agree on what is outside, and some length.
    fn can_bevel(&self, e: u32) -> bool {
        let [a, b] = self.m.edges[e as usize];
        matches!(self.ec.of(e as usize), [c, d] if self.m.corner_verts[*c as usize] != self.m.corner_verts[*d as usize] && self.faces[*c as usize] != self.faces[*d as usize]) && self.at(a).distance(self.at(b)) > 1e-9
    }
    /// The faces around a vertex, counter-clockwise. Corner `i` is between edges `i` and `i + 1`.
    fn fans(&self, v: usize) -> Vec<Fan> {
        // the other corner at this vertex along an edge
        let across = |e: u32, c: u32, leaves: bool| -> Option<u32> {
            let [a, b] = self.ec.of(e as usize) else { return None };
            let along = if leaves { c } else { self.prev(c) };
            let d = if *a == along { *b } else if *b == along { *a } else { return None };
            let d = if leaves { self.next(d) } else { d };
            (self.m.corner_verts[d as usize] == v as u32).then_some(d)
        };
        let all = self.vc.of(v);
        let mut done = vec![false; all.len()];
        let mut out = vec![];
        for i in 0..all.len() {
            if done[i] {
                continue;
            }
            // back to the start, then forwards
            let mut first = all[i];
            let mut closed = false;
            for _ in 0..all.len() {
                match across(self.edges_of(first)[1], first, true) {
                    Some(c) if c == all[i] => {
                        closed = true;
                        first = all[i];
                        break;
                    }
                    Some(c) => first = c,
                    None => break,
                }
            }
            let mut fan = Fan { edges: vec![self.edges_of(first)[1]], corners: vec![], closed };
            let mut c = first;
            loop {
                match all.iter().position(|x| *x == c) {
                    Some(k) if !done[k] => done[k] = true,
                    _ => break,
                }
                fan.corners.push(c);
                let e = self.edges_of(c)[0];
                fan.edges.push(e);
                match across(e, c, false) {
                    Some(next) if next != first => c = next,
                    _ => break,
                }
            }
            if closed {
                fan.edges.pop();
            }
            out.push(fan);
        }
        out
    }
    /// Angle of a face corner in the plane of its two edges, 0 to a full turn, and that plane.
    fn corner_plane(&self, c: u32) -> (f32, Vec3) {
        let v = self.m.corner_verts[c as usize];
        let [enter, leave] = self.edges_of(c);
        let (a, b) = (self.dir(leave, v), self.dir(enter, v));
        let face = self.normals[self.faces[c as usize] as usize];
        let x = a.cross(b);
        let n = if x.length() < 1e-3 { face } else if x.dot(face) < 0.0 { -x.normalize() } else { x.normalize() };
        (x.dot(n).atan2(a.dot(b)).rem_euclid(TAU), n)
    }
    /// The point that is `w0` away from the first and `w1` from the last edge of a row of corners,
    /// measured along the faces.
    fn between(&self, corners: &[u32], w0: f32, w1: f32) -> Point {
        let planes: Vec<(f32, Vec3)> = corners.iter().map(|c| self.corner_plane(*c)).collect();
        let total: f32 = planes.iter().map(|p| p.0).sum();
        let (phi, r) = if total > TAU * 0.95 {
            (total * 0.5, w0.max(w1))
        } else if (total - PI).abs() < 1e-3 {
            (total * 0.5, (w0 + w1) * 0.5)
        } else {
            let mut phi = total.sin().atan2(w1 / w0 + total.cos());
            if phi <= 0.0 {
                phi += PI;
            }
            // corners that point far in or out would send the point far away
            (phi, (w0 / phi.sin().max(1e-6)).min(w0.max(w1) * if total > PI { 1.5 } else { 20.0 }))
        };
        let mut start = 0.0;
        for (i, (c, (angle, n))) in corners.iter().zip(&planes).enumerate() {
            if phi <= start + angle || i + 1 == corners.len() {
                let a = self.dir(self.edges_of(*c)[1], self.m.corner_verts[*c as usize]);
                let (s, k) = (phi - start).sin_cos();
                return Point { step: (a * k + n.cross(a) * s) * r, corner: *c };
            }
            start += angle;
        }
        Point { step: Vec3::ZERO, corner: corners[0] }
    }

    /// Bevelled edges around one vertex.
    fn plan_edges(&self, v: u32, fan: &Fan, factor: &[f32]) -> Option<Plan> {
        let (ne, nc) = (fan.edges.len(), fan.corners.len());
        let slots: Vec<usize> = (0..ne).filter(|i| factor[fan.edges[*i] as usize] > 0.0).collect();
        let k = slots.len();
        if k == 0 {
            return None;
        }
        let w = |i: usize| factor[fan.edges[i] as usize];
        let sin = |i: usize| self.corner_plane(fan.corners[i]).0.sin();
        const FLAT: f32 = 0.17;
        let mut p = Plan { vert: v, corners: fan.corners.clone(), points: vec![], sides: vec![], items: vec![vec![]; nc], ends: vec![], cap: Cap::Nothing };
        let add = |p: &mut Plan, x: Point| { p.points.push(x); p.points.len() - 1 };
        let on_edge = |i: usize, s: f32, corner: usize| Point { step: self.dir(fan.edges[i], v) * s, corner: fan.corners[corner] };
        let end = |i: usize, side: usize, backwards: bool| (fan.edges[i], End { side, backwards, left: fan.corners[i], right: fan.corners[(i + nc - 1) % nc] });
        let along = |i: usize| Some(self.dir(fan.edges[i], v));

        if fan.closed && k == 1 {
            let s = slots[0];
            let e = |i: usize| (s + i) % ne;
            // the strip ends here: its two points sit on the neighbouring edges if they can
            let mut on: Vec<Option<usize>> = vec![None; ne];
            let (first, last) = (e(0), e(ne - 1));
            let left = if ne > 2 && sin(first) > FLAT {
                let i = add(&mut p, on_edge(e(1), w(s) / sin(first), first));
                on[e(1)] = Some(i);
                i
            } else {
                add(&mut p, Point { step: self.corner_plane(fan.corners[first]).1.cross(self.dir(fan.edges[s], v)) * w(s), corner: fan.corners[first] })
            };
            let right = if ne > 2 && sin(last) > FLAT {
                let i = add(&mut p, on_edge(last, w(s) / sin(last), last));
                on[last] = Some(i);
                i
            } else {
                add(&mut p, Point { step: self.dir(fan.edges[s], v).cross(self.corner_plane(fan.corners[last]).1) * w(s), corner: fan.corners[last] })
            };
            let mut others = vec![];
            for i in 1..ne {
                if on[e(i)].is_none() {
                    // next to a wall the end is cut off straight
                    let wall = (i == 1 && sin(first) < -FLAT) || (i + 1 == ne && sin(last) < -FLAT);
                    let x = add(&mut p, on_edge(e(i), if wall { 0.0 } else { w(s) }, e(i)));
                    on[e(i)] = Some(x);
                    others.push(Item::Point(x));
                }
            }
            p.sides.push(Side { a: right, b: left, mid: Vec3::ZERO, out: along(s), face: None });
            p.ends.push(end(s, 0, false));
            for i in 0..ne {
                // corner i: comes in along edge i + 1, goes out along edge i
                let c = e(i);
                let mut list = vec![];
                if i + 1 < ne {
                    list.push(on[e(i + 1)].unwrap());
                } else {
                    list.push(right);
                }
                let out = if i == 0 { left } else { on[c].unwrap() };
                if out != list[0] {
                    list.push(out);
                }
                p.items[c] = list.into_iter().map(Item::Point).collect();
            }
            match others.len() {
                0 => p.items[e(1)] = vec![Item::Side(0, false)],
                1 => p.cap = Cap::Fan(others[0], vec![0]),
                _ => p.cap = Cap::Polygon(std::iter::once(Item::Side(0, false)).chain(others).collect()),
            }
            return Some(p);
        }

        // one point per gap between neighbouring bevelled edges
        let gaps = if fan.closed { k } else { k - 1 };
        for i in 0..gaps {
            let (s, t) = (slots[i], if i + 1 == k { slots[0] + ne } else { slots[i + 1] });
            let row: Vec<u32> = (s..t).map(|x| fan.corners[x % nc]).collect();
            let (w0, w1) = (w(s), w(t % ne));
            // on the edge in the middle if there is one: as close to both widths as possible
            let (x, y) = (sin(s), sin((s + 1) % nc));
            let point = if t - s == 2 && x.min(y) > 1e-3 && x.max(y) > FLAT {
                on_edge((s + 1) % ne, (w0 * x + w1 * y) / (x * x + y * y), s)
            } else {
                self.between(&row, w0, w1)
            };
            let x = add(&mut p, point);
            (s..t).for_each(|c| p.items[c % nc] = vec![Item::Point(x)]);
        }
        let chord_mid = |p: &Plan, i: usize, a: usize, b: usize| -> Vec3 {
            // the point of the edge nearest to the line between the two points
            let (d, a, c) = (self.dir(fan.edges[i], v), p.points[a].step, p.points[b].step - p.points[a].step);
            let (dc, cc) = (d.dot(c), c.length_squared());
            let det = cc - dc * dc;
            if det <= 1e-6 * cc { Vec3::ZERO } else { d * ((a.dot(d) * cc - a.dot(c) * dc) / det).max(0.0) }
        };
        if fan.closed {
            if k == 2 {
                p.sides.push(Side { a: 0, b: 1, mid: Vec3::ZERO, out: None, face: None });
                p.ends = vec![end(slots[1], 0, false), end(slots[0], 0, true)];
            } else {
                for i in 0..k {
                    let (a, b, s) = (i, (i + 1) % k, slots[(i + 1) % k]);
                    p.sides.push(Side { a, b, mid: chord_mid(&p, s, a, b), out: along(s), face: None });
                    p.ends.push(end(s, i, false));
                }
                p.cap = Cap::Patch((0..k).collect());
            }
            return Some(p);
        }

        // At an open border: points on the outermost edges. Edges further out keep the old vertex.
        let mut keeps = false;
        let (s, t) = (slots[0], slots[k - 1]);
        let right = if sin(s - 1) > FLAT {
            let x = add(&mut p, on_edge(s - 1, w(s) / sin(s - 1), s - 1));
            p.items[s - 1] = vec![Item::Point(x)];
            if s >= 2 {
                p.items[s - 2] = vec![Item::Point(x), Item::Vertex];
                keeps = true;
            }
            x
        } else {
            let c = fan.corners[s - 1];
            let x = add(&mut p, Point { step: self.dir(fan.edges[s], v).cross(self.corner_plane(c).1) * w(s), corner: c });
            p.items[s - 1] = vec![Item::Point(x), Item::Vertex];
            keeps = true;
            x
        };
        let left = if sin(t) > FLAT {
            let x = add(&mut p, on_edge(t + 1, w(t) / sin(t), t));
            p.items[t] = vec![Item::Point(x)];
            if t + 1 < nc {
                p.items[t + 1] = vec![Item::Vertex, Item::Point(x)];
                keeps = true;
            }
            x
        } else {
            let c = fan.corners[t];
            let x = add(&mut p, Point { step: self.corner_plane(c).1.cross(self.dir(fan.edges[t], v)) * w(t), corner: c });
            p.items[t] = vec![Item::Vertex, Item::Point(x)];
            keeps = true;
            x
        };
        p.items.iter_mut().filter(|i| i.is_empty()).for_each(|i| i.push(Item::Vertex));
        for i in 0..k {
            let (a, b) = (if i == 0 { right } else { i - 1 }, if i + 1 == k { left } else { i });
            let mid = if k == 1 { Vec3::ZERO } else { chord_mid(&p, slots[i], a, b) };
            p.sides.push(Side { a, b, mid, out: along(slots[i]), face: None });
            p.ends.push(end(slots[i], i, false));
        }
        if keeps {
            p.cap = Cap::Fan(Item::Vertex, (0..k).collect());
        } else if k > 1 {
            p.sides.push(Side { a: left, b: right, mid: Vec3::ZERO, out: None, face: None });
            p.cap = Cap::Patch((0..=k).collect());
        }
        Some(p)
    }

    /// Cut a corner off: a point on every edge.
    fn plan_vertex(&self, v: u32, fan: &Fan, factor: f32) -> Option<Plan> {
        let (ne, nc) = (fan.edges.len(), fan.corners.len());
        if ne < 2 || fan.edges.iter().any(|e| self.dir(*e, v) == Vec3::ZERO) {
            return None;
        }
        let points = (0..ne).map(|i| Point { step: self.dir(fan.edges[i], v) * factor, corner: fan.corners[i % nc] }).collect();
        let mut p = Plan { vert: v, corners: fan.corners.clone(), points, sides: vec![], items: vec![], ends: vec![], cap: Cap::Nothing };
        if fan.closed && ne == 2 {
            p.sides.push(Side { a: 0, b: 1, mid: Vec3::ZERO, out: None, face: None });
            p.items = vec![vec![Item::Side(0, true)], vec![Item::Side(0, false)]];
            return Some(p);
        }
        for i in 0..nc {
            p.sides.push(Side { a: i, b: (i + 1) % ne, mid: Vec3::ZERO, out: None, face: Some(fan.corners[i]) });
            p.items.push(vec![Item::Side(i, true)]);
        }
        if !fan.closed && nc > 1 {
            p.sides.push(Side { a: ne - 1, b: 0, mid: Vec3::ZERO, out: None, face: None });
        }
        if nc > 1 {
            p.cap = Cap::Patch((0..p.sides.len()).collect());
        }
        Some(p)
    }

    /// How wide each plan may be. Bevels that touch each other get the same width.
    fn widths(&self, plans: &[Plan], wires: &[(u32, [u32; 2], f32)], factor: &[f32], verts: bool, o: &BevelOptions) -> Vec<f32> {
        let m = self.m;
        let mut width = vec![o.width; m.vert_count()];
        if !o.clamp {
            return width;
        }
        // where each corner goes: (coming in, going out)
        let mut moves = vec![[Vec3::ZERO; 2]; m.corner_count()];
        for p in plans {
            let of = |i: &Item, last: bool| match i {
                Item::Vertex => Vec3::ZERO,
                Item::Point(x) => p.points[*x].step,
                Item::Side(s, back) => p.points[if *back == last { p.sides[*s].a } else { p.sides[*s].b }].step,
            };
            for (c, items) in p.corners.iter().zip(&p.items) {
                if let (Some(a), Some(b)) = (items.first(), items.last()) {
                    moves[*c as usize] = [of(a, false), of(b, true)];
                }
            }
        }
        let mut sets = Sets::new(m.vert_count());
        if !verts {
            m.edges.iter().zip(factor).filter(|(_, f)| **f > 0.0).for_each(|(e, _)| sets.join(e[0], e[1]));
        }
        let mut limit = vec![f32::INFINITY; m.vert_count()];
        let mut tighten = |a: u32, b: u32, x: f32| [a, b].map(|v| { let r = sets.find(v) as usize; limit[r] = limit[r].min(x) });
        for f in 0..m.face_count() {
            let r = m.face_range(f);
            if r.clone().all(|c| moves[c] == [Vec3::ZERO; 2]) {
                continue;
            }
            let k = r.len();
            let corner = |i: usize| r.start + i % k;
            let p = |i: usize| self.at(m.corner_verts[corner(i)]);
            for i in 0..k {
                let d = p(i + 1) - p(i);
                let len = d.length();
                let close = (moves[corner(i)][1] - moves[corner(i + 1)][0]).dot(d / len.max(1e-20));
                if close > 1e-6 && len > 0.0 {
                    tighten(m.corner_verts[corner(i)], m.corner_verts[corner(i + 1)], len / close);
                }
            }
            if !(5..=1500).contains(&k) {
                continue;
            }
            // sides that come towards each other across the face
            let n = self.normals[f];
            for i in 0..k {
                let step = (moves[corner(i)][0] + moves[corner(i)][1]) * 0.5;
                if step == Vec3::ZERO {
                    continue;
                }
                for j in 0..k {
                    if j == i || (j + 1) % k == i {
                        continue;
                    }
                    let (q, d) = (p(j), p(j + 1) - p(j));
                    let len = d.length();
                    if len <= 0.0 {
                        continue;
                    }
                    let inward = n.cross(d / len);
                    let wall = (moves[corner(j)][1] + moves[corner(j + 1)][0]) * 0.5;
                    let (gap, speed) = ((p(i) - q).dot(inward), (wall - step).dot(inward));
                    if gap <= 1e-7 || speed <= 1e-6 {
                        continue;
                    }
                    let t = gap / speed;
                    let s = (p(i) + step * t - q - wall * t).dot(d / len);
                    if s >= 0.0 && s <= len {
                        tighten(m.corner_verts[corner(i)], m.corner_verts[corner(j)], t);
                    }
                }
            }
        }
        for (v, edges, f) in wires {
            for e in edges {
                let [a, b] = m.edges[*e as usize];
                let u = if a == *v { b } else { a };
                let other = if wires.iter().any(|w| w.0 == u) { factor[u as usize] } else { 0.0 };
                tighten(*v, u, self.at(a).distance(self.at(b)) / (f + other));
            }
        }
        for v in 0..m.vert_count() {
            width[v] = width[v].min(limit[sets.find(v as u32) as usize]);
        }
        width
    }

    /// Position in a face as a mix of its corners.
    fn face_mix(&self, c: u32, p: Vec3) -> Mix {
        let r = self.m.face_range(self.faces[c as usize] as usize);
        let poly: Vec<Vec3> = self.m.corner_verts[r.clone()].iter().map(|v| self.at(*v)).collect();
        let mut w = vec![];
        polygon_weights(&poly, p, &mut w);
        r.zip(w).filter(|x| x.1 != 0.0).map(|(c, w)| (c as u32, w)).collect()
    }
    /// Do textures and colours run across an edge without a jump?
    fn continuous(&self, a: [u32; 2], b: [u32; 2]) -> bool {
        (0..2).all(|i| {
            let (x, y) = (a[i] as usize, b[i] as usize);
            self.m.uv_maps.iter().all(|u| u.data.is_empty() || u.data[x].distance(u.data[y]) < 1e-5)
                && self.m.colors.iter().all(|c| c.domain != Domain::Corner || c.data.is_empty() || (0..4).all(|k| (c.data[x][k] - c.data[y][k]).abs() < 1e-4))
        })
    }

    fn build(&self, plans: Vec<Plan>, wires: Vec<(u32, [u32; 2], f32)>, width: Vec<f32>, o: &BevelOptions) -> Result<(Mesh, Vec<u32>)> {
        let (m, n) = (self.m, self.n);
        // 1. positions of all new vertices
        let mut new = New { pos: vec![], from: Sources::default(), base: m.vert_count() as u32 };
        let ids: Vec<Ids> = plans.iter().map(|p| self.place(p, width[p.vert as usize], o.profile, &mut new)).collect();
        let bends: Vec<Vec<u32>> = wires
            .iter()
            .map(|(v, e, f)| {
                let w = width[*v as usize] * f;
                let (p, a, b) = (self.at(*v), self.dir(e[0], *v) * w, self.dir(e[1], *v) * w);
                self.profile.iter().map(|q| new.add(p + a + b - b * q.x - a * q.y, &[(*v, 1.0)])).collect()
            })
            .collect();

        // 2. which vertex each corner turns into
        let mut items: Vec<Option<(u32, u32)>> = vec![None; m.corner_count()];
        let mut keeps = vec![false; m.vert_count()];
        (0..m.vert_count()).for_each(|v| keeps[v] = self.vc.of(v).is_empty());
        for (i, p) in plans.iter().enumerate() {
            for (k, c) in p.corners.iter().enumerate() {
                items[*c as usize] = Some((i as u32, k as u32));
            }
        }
        for (c, v) in m.corner_verts.iter().enumerate() {
            let old = match items[c] {
                None => true,
                Some((p, k)) => plans[p as usize].items[k as usize].iter().any(|i| matches!(i, Item::Vertex)),
            };
            keeps[*v as usize] |= old;
        }
        for (e, [a, b]) in m.edges.iter().enumerate() {
            if self.ec.of(e).is_empty() {
                keeps[*a as usize] = true;
                keeps[*b as usize] = true;
            }
        }
        wires.iter().for_each(|w| keeps[w.0 as usize] = false);
        let expand = |c: u32| -> Vec<u32> {
            let Some((p, k)) = items[c as usize] else { return vec![m.corner_verts[c as usize]] };
            let (plan, id) = (&plans[p as usize], &ids[p as usize]);
            let mut out = vec![];
            for i in &plan.items[k as usize] {
                match i {
                    Item::Vertex => out.push(plan.vert),
                    Item::Point(x) => out.push(id.points[*x]),
                    Item::Side(s, false) => out.extend_from_slice(&id.sides[*s]),
                    Item::Side(s, true) => out.extend(id.sides[*s].iter().rev()),
                }
            }
            out
        };

        // 3. points that met because there was no more room become one
        let mut same = Sets::new(new.base as usize + new.pos.len());
        let tiny = |v: u32| 1e-4 * width[v as usize].min(o.width);
        for f in 0..m.face_count() {
            for c in m.face_range(f) {
                let d = self.next(c as u32);
                if items[c].is_none() && items[d as usize].is_none() {
                    continue;
                }
                let (a, b) = (*expand(c as u32).last().unwrap(), expand(d)[0]);
                if (a >= new.base || b >= new.base) && new.at(m, a).distance(new.at(m, b)) <= tiny(m.corner_verts[c]).max(tiny(m.corner_verts[d as usize])) {
                    same.join(a, b);
                }
            }
        }
        // bevelled edges: the two ends
        let mut ends: Vec<[Option<(usize, End)>; 2]> = vec![[None; 2]; m.edge_count()];
        for (i, p) in plans.iter().enumerate() {
            for (e, end) in &p.ends {
                ends[*e as usize][(m.edges[*e as usize][0] != p.vert) as usize] = Some((i, *end));
            }
        }
        let line = |(p, end): (usize, End)| -> Vec<u32> {
            let mut l = ids[p].sides[end.side].clone();
            if end.backwards {
                l.reverse();
            }
            l
        };
        for [a, b] in &ends {
            if let (Some(a), Some(b)) = (a, b) {
                let (x, y) = (line(*a), line(*b));
                let eps = tiny(plans[a.0].vert);
                for j in 0..=n {
                    if new.at(m, x[j]).distance(new.at(m, y[n - j])) <= eps {
                        same.join(x[j], y[n - j]);
                    }
                }
            }
        }

        // 4. faces: the old ones, then strips, then corners
        // for hardened normals: what the shading was, with every bevelled edge sharp
        let hard = o.harden_normals.then(|| {
            let mut flags = if m.edge_sharp.is_empty() { vec![0; m.edge_count()] } else { m.edge_sharp.to_vec() };
            ends.iter().enumerate().filter(|(_, e)| e[0].is_some() || e[1].is_some()).for_each(|(e, _)| flags[e] = 1);
            let mut s = Mesh { edge_sharp: flags.into(), ..m.clone() };
            s.corner_normals = corner_normals(&s).into();
            s.edge_sharp = m.edge_sharp.clone();
            s
        });
        let mut out = Out { b: Build::with_capacity(hard.as_ref().unwrap_or(m), m.vert_count() + new.pos.len(), m.face_count() * 2, m.corner_count() * 2), map: vec![NONE; new.base as usize + new.pos.len()], same, new: &new, normals: vec![], seams: vec![] };
        for v in 0..m.vert_count() {
            if keeps[v] {
                out.vert(v as u32);
            }
        }
        for f in 0..m.face_count() {
            let r = m.face_range(f);
            if r.clone().all(|c| items[c].is_none()) {
                for c in r {
                    let v = out.vert(m.corner_verts[c]);
                    out.b.corner(v, c as u32, m.corner_edges[c]);
                }
                out.b.end_face(f as u32);
                continue;
            }
            let mut face: Vec<Corner> = vec![];
            for c in r {
                let c = c as u32;
                let Some((p, k)) = items[c as usize] else {
                    face.push(Corner { v: m.corner_verts[c as usize], mix: vec![(c, 1.0)], edge: m.corner_edges[c as usize], normal: NONE });
                    continue;
                };
                let list = expand(c);
                let count = list.len();
                let [enter, leave] = self.edges_of(c);
                let kinds = &plans[p as usize].items[k as usize];
                for (i, v) in list.into_iter().enumerate() {
                    // the way to the next corner continues the old edge, unless a strip starts there
                    let edge = if i + 1 == count {
                        if ends[leave as usize].iter().any(|e| e.is_some()) { NONE } else { leave }
                    } else {
                        match kinds[..] {
                            [Item::Point(_), Item::Vertex] => enter,
                            [Item::Vertex, Item::Point(_)] => leave,
                            _ => NONE,
                        }
                    };
                    let mix = if v < new.base { vec![(c, 1.0)] } else { self.face_mix(c, new.at(m, v)) };
                    face.push(Corner { v, mix, edge, normal: NONE });
                }
            }
            out.face(face, f as u32);
        }
        let old_faces = out.b.faces.len();
        let sides_of = |(p, end): (usize, End)| -> [Mixes; 2] {
            // texture coordinates in the faces to the right and to the left
            let (plan, id) = (&plans[p], &ids[p]);
            let s = &plan.sides[end.side];
            let (r, l) = if end.backwards { (s.b, s.a) } else { (s.a, s.b) };
            let e = m.corner_edges[end.left as usize];
            let [a, b] = m.edges[e as usize].map(|v| self.at(v));
            let t = (s.mid.length() * width[plan.vert as usize] / a.distance(b).max(1e-20)).clamp(0.0, 1.0);
            let on = |c: u32, far: u32| lerp_mix(&[(c, 1.0)], &[(far, 1.0)], t);
            [
                Mixes { point: self.face_mix(end.right, new.at(m, id.points[r])), edge: on(end.right, self.prev(end.right)), corner: end.right },
                Mixes { point: self.face_mix(end.left, new.at(m, id.points[l])), edge: on(end.left, self.next(end.left)), corner: end.left },
            ]
        };
        for (e, pair) in ends.iter().enumerate() {
            let [Some(a), Some(b)] = pair else { continue };
            let (x, y) = (line(*a), line(*b));
            let (ma, mb) = (sides_of(*a), sides_of(*b));
            let smooth_uv = self.continuous([ma[0].corner, mb[1].corner], [ma[1].corner, mb[0].corner]);
            let (right, left) = (self.faces[ma[0].corner as usize], self.faces[ma[1].corner as usize]);
            let seam = m.edge_seam.get(e).is_some_and(|s| *s != 0);
            for j in 0..n {
                let middle = 2 * j + 1 == n;
                let on_left = 2 * j + 1 > n || (middle && left < right);
                // line j of the strip, in the face on the left or right as seen from `a`
                let mix = |own: &[Mixes; 2], j: usize, flip: bool| {
                    let left = if middle && smooth_uv { 2 * j > n } else { on_left };
                    let s = (2.0 * j as f32 / n as f32 - 1.0) * if left { 1.0 } else { -1.0 };
                    let x = &own[(left != flip) as usize];
                    lerp_mix(&x.edge, &x.point, s.clamp(0.0, 1.0))
                };
                let normal = |own: &[Mixes; 2], j: usize, flip: bool| if j == 0 || j == n { own[((j == n) != flip) as usize].corner } else { NONE };
                let at = |v: u32, own: &[Mixes; 2], j: usize, flip: bool| Corner { v, mix: mix(own, j, flip), edge: NONE, normal: normal(own, j, flip) };
                let face = vec![at(x[j], &ma, j, false), at(y[n - j], &mb, j, true), at(y[n - j - 1], &mb, j + 1, true), at(x[j + 1], &ma, j + 1, false)];
                let start = out.b.corner_verts.len() as u32;
                if out.face(face, if on_left { left } else { right }) && seam && j == n / 2 {
                    out.seams.push(start);
                }
            }
        }
        for (i, p) in plans.iter().enumerate() {
            self.cap(p, &ids[i], &sides_of, i, &mut out);
        }

        // 5. wires
        let bend_of = |v: u32| wires.iter().position(|w| w.0 == v);
        for (e, ends) in m.edges.iter().enumerate() {
            if self.ec.of(e).is_empty() {
                let pick = |v: u32| match bend_of(v) {
                    Some(i) => bends[i][if wires[i].1[0] == e as u32 { 0 } else { n }],
                    None => v,
                };
                let pair = ends.map(|v| out.vert(pick(v)));
                if pair[0] != pair[1] {
                    out.b.edges.push((pair, e as u32));
                }
            }
        }
        for b in &bends {
            for w in b.windows(2) {
                let pair = [out.vert(w[0]), out.vert(w[1])];
                out.b.edges.push((pair, NONE));
            }
        }
        let Out { b, normals, seams, .. } = out;
        let faces = (old_faces as u32..b.faces.len() as u32).collect();
        let first = b.offsets[old_faces] as usize;
        let mesh = b.finish_with(|out| {
            if !seams.is_empty() {
                let marks: Vec<u32> = seams.iter().map(|c| out.corner_edges[*c as usize]).collect();
                let s = out.edge_seam.make_mut();
                marks.iter().for_each(|e| s[*e as usize] = 1);
            }
            if let Some(hard) = &hard {
                harden(out, old_faces, first, &normals, &hard.corner_normals);
            }
        });
        Ok((mesh, faces))
    }

    /// Make the vertices of a plan.
    fn place(&self, p: &Plan, width: f32, profile: f32, new: &mut New) -> Ids {
        let (n, v) = (self.n, self.at(p.vert));
        let vert_mix = |mix: Mix| -> Mix { mix.into_iter().map(|(c, w)| (self.m.corner_verts[c as usize], w)).collect() };
        let rows: Vec<Mix> = p.points.iter().map(|x| vert_mix(self.face_mix(x.corner, v + x.step * width))).collect();
        let points: Vec<u32> = p.points.iter().zip(&rows).map(|(x, r)| new.add(v + x.step * width, r)).collect();
        let pos: Vec<Vec3> = p.points.iter().map(|x| v + x.step * width).collect();
        let mut sides = vec![];
        for s in &p.sides {
            let (a, b, mid) = (pos[s.a], pos[s.b], v + s.mid * width);
            let o = a + b - mid;
            let mut ids = vec![points[s.a]];
            for q in &self.profile[1..n] {
                let mut mix = vec![];
                let k = [1.0 - q.y, 1.0 - q.x, (q.x + q.y - 1.0).max(0.0)];
                let sum: f32 = k.iter().sum();
                add_mix(&mut mix, &rows[s.a], k[0] / sum);
                add_mix(&mut mix, &rows[s.b], k[1] / sum);
                add_mix(&mut mix, &[(p.vert, 1.0)], k[2] / sum);
                ids.push(new.add(o + (a - o) * q.x + (b - o) * q.y, &mix));
            }
            ids.push(points[s.b]);
            sides.push(ids);
        }
        let mut patch = vec![];
        if let Cap::Patch(list) = &p.cap {
            let shape = Patch::get(list.len(), n);
            let inner = self.patch_points(p, list, &shape, &pos, width, profile);
            let nb = shape.boundary();
            patch = list.iter().flat_map(|s| sides[*s][..n].iter().copied()).collect();
            for (g, q) in shape.grid[nb..].iter().zip(inner) {
                let (a, b) = (g[1] as f32 / n as f32 * 2.0, g[2] as f32 / n as f32 * 2.0);
                let own = (1.0 - a.max(b)).max(0.0);
                let mut mix = vec![];
                add_mix(&mut mix, &rows[p.sides[list[g[0] as usize]].a], own);
                add_mix(&mut mix, &[(p.vert, 1.0)], 1.0 - own);
                patch.push(new.add(q, &mix));
            }
        }
        Ids { points, sides, patch }
    }

    /// The inner vertices of the patch between the sides in `list`; `pos` holds the plan's points.
    fn patch_points(&self, p: &Plan, list: &[usize], shape: &Patch, pos: &[Vec3], width: f32, profile: f32) -> Vec<Vec3> {
        let (k, v) = (list.len(), self.at(p.vert));
        let inner = &shape.grid[shape.boundary()..];
        if inner.is_empty() {
            return vec![];
        }
        let side = |i: usize| &p.sides[list[i % k]];
        let mid = |i: usize| v + side(i).mid * width;
        let start = |i: usize| pos[side(i).a];
        // flat pieces of the faces around: right for a square profile
        let half = self.n as f32 * 0.5;
        let square = |g: &[u32; 3]| {
            let (i, a, b) = (g[0] as usize, g[1] as f32 / half, g[2] as f32 / half);
            let (x, y) = (start(i).lerp(mid(i), a), mid(i + k - 1).lerp(v, a));
            x.lerp(y, b)
        };
        let blend = ((profile - 0.9) / 0.09).clamp(0.0, 1.0);
        if blend == 1.0 {
            return inner.iter().map(square).collect();
        }
        let n = self.n * shape.finer;
        let at = |i: usize, j: usize| {
            let (a, b, q) = (start(i), start(i + 1), self.fine[j]);
            let o = a + b - mid(i);
            o + (a - o) * q.x + (b - o) * q.y
        };
        let boundary: Vec<Vec3> = (0..k).flat_map(|i| (0..n).map(move |j| (i, j))).map(|(i, j)| at(i, j)).collect();
        let tops: Vec<Vec3> = (0..k).map(|i| boundary[i * n + n / 2]).collect();
        // The corner of a cube becomes a piece of a ball; bend that ball to fit this corner, and
        // spread smoothly what is still missing at the boundary.
        let ball = k == 3 && (0..3).all(|i| side(i).out.is_some());
        let o = if ball { (start(0) + start(1) + start(2) - v) * 0.5 } else { Vec3::ZERO };
        let axis = |i: usize| if ball { start(i) - o } else { Vec3::ZERO };
        let r = -std::f32::consts::LN_2 / profile.clamp(0.02, 0.99).sqrt().ln();
        let on_ball = |i: usize, a: usize, b: usize| {
            if !ball {
                return Vec3::ZERO;
            }
            let slope = |j: usize| { let q = self.fine[j]; if q.x > 1e-9 { q.y / q.x } else { 0.0 } };
            let (x, y) = (slope(a), slope(b));
            o + (axis(i) + axis(i + 1) * x + axis(i + 2) * y) * (1.0 + x.powf(r) + y.powf(r)).powf(-1.0 / r)
        };
        let missing: Vec<Vec3> = (0..k * n).map(|c| { let (i, j) = (c / n, c % n); boundary[c] - if 2 * j <= n { on_ball(i, j, 0) } else { on_ball(i + 1, 0, n - j) } }).collect();
        // rows outside are as far apart as those inside, so the middle has to be known first
        let mut centre = tops.iter().sum::<Vec3>() / k as f32;
        let mut points = vec![];
        for _ in 0..3 {
            let ghost = |i: usize, j: usize| -> Vec3 {
                let s = side(i);
                let here = if j == n { start(i + 1) } else { boundary[i * n + j] };
                let dir = match s.out {
                    Some(d) => d,
                    None if s.face.is_some() => (start(i) + start(i + 1) - v - here).normalize_or_zero(),
                    None => (here - centre).normalize_or_zero(),
                };
                (dir + axis(i + 2).normalize_or_zero()) * (tops[i].distance(centre) * 2.1 / n as f32)
            };
            points = shape.fill(&missing, ghost);
            centre = points[0] + on_ball(0, n / 2, n / 2);
        }
        let f = shape.finer;
        inner
            .iter()
            .zip(&points[1..])
            .map(|(g, q)| {
                let round = *q + on_ball(g[0] as usize, g[1] as usize * f, g[2] as usize * f);
                if blend == 0.0 { round } else { round.lerp(square(g), blend) }
            })
            .collect()
    }

    /// Faces that close the hole at a vertex.
    fn cap(&self, p: &Plan, id: &Ids, sides_of: &impl Fn((usize, End)) -> [Mixes; 2], index: usize, out: &mut Out) {
        let n = self.n;
        // mixes of the faces next to each side: those of its bevelled edge, or of the face it runs in
        let mut next: Vec<Option<[Mixes; 2]>> = p.sides.iter().map(|_| None).collect();
        for (_, end) in &p.ends {
            let mut x = sides_of((index, *end));
            if end.backwards {
                x.reverse();
            }
            next[end.side] = Some(x);
        }
        for (s, x) in p.sides.iter().zip(&mut next) {
            if let Some(c) = s.face {
                let at = |v: u32| self.face_mix(c, out.new.at(self.m, v));
                let top = self.face_mix(c, out.new.at(self.m, id.points[s.a]).midpoint(out.new.at(self.m, id.points[s.b])).midpoint(self.at(p.vert)));
                *x = Some([Mixes { point: at(id.points[s.a]), edge: top.clone(), corner: c }, Mixes { point: at(id.points[s.b]), edge: top, corner: c }]);
            }
        }
        let any = p.corners[0];
        // side `s` at point `j`, as seen from the face at its start or its end
        let along = |s: usize, j: usize| -> (Mix, u32) {
            let Some(x) = &next[s] else { return (vec![(any, 1.0)], self.faces[any as usize]) };
            let t = 2.0 * j as f32 / n as f32 - 1.0;
            let y = &x[(t > 0.0) as usize];
            (lerp_mix(&y.edge, &y.point, t.abs()), self.faces[y.corner as usize])
        };
        let normal = |s: usize, j: usize| match &next[s] {
            Some(x) if j == 0 => x[0].corner,
            Some(x) if j == n => x[1].corner,
            _ => NONE,
        };
        match &p.cap {
            Cap::Nothing => {}
            Cap::Fan(centre, sides) => {
                let middle = |j: usize| -> Corner {
                    match centre {
                        Item::Point(x) => Corner { v: id.points[*x], mix: self.face_mix(p.points[*x].corner, out.new.at(self.m, id.points[*x])), edge: NONE, normal: p.points[*x].corner },
                        _ => Corner { v: p.vert, mix: vec![(any, 1.0)], edge: NONE, normal: if j == 0 { any } else { p.corners[p.corners.len() - 1] } },
                    }
                };
                let centres = [middle(0), middle(1)];
                for s in sides {
                    for j in 0..n {
                        let ((ma, face), (mb, _)) = (along(*s, j), along(*s, j + 1));
                        let line = &id.sides[*s];
                        out.face(vec![Corner { v: line[j], mix: ma, edge: NONE, normal: normal(*s, j) }, Corner { v: line[j + 1], mix: mb, edge: NONE, normal: normal(*s, j + 1) }, centres[(2 * j >= n) as usize].clone()], face);
                    }
                }
            }
            Cap::Polygon(items) => {
                let mut face = vec![];
                for i in items {
                    match i {
                        Item::Side(s, _) => face.extend((0..=n).map(|j| Corner { v: id.sides[*s][j], mix: along(*s, j).0, edge: NONE, normal: normal(*s, j) })),
                        Item::Point(x) => face.push(Corner { v: id.points[*x], mix: self.face_mix(p.points[*x].corner, out.new.at(self.m, id.points[*x])), edge: NONE, normal: p.points[*x].corner }),
                        Item::Vertex => {}
                    }
                }
                let from = self.faces[p.points[p.sides[0].a].corner as usize];
                out.face(face, from);
            }
            Cap::Patch(list) => {
                let k = list.len();
                let shape = Patch::get(k, n);
                // per sector: the faces towards the side before and the one after
                let sectors: Vec<[Option<&Mixes>; 2]> = (0..k).map(|i| [next[list[(i + k - 1) % k]].as_ref().map(|x| &x[1]), next[list[i]].as_ref().map(|x| &x[0])]).collect();
                let whole = (0..k).all(|i| match (&next[list[i]], p.sides[list[i]].face) {
                    (Some([a, b]), None) => {
                        let (a, b) = (a.corner, b.corner);
                        // the edge between them, at this vertex and at the other end
                        let far = |c: u32, d: u32| if self.m.corner_edges[c as usize] == self.edges_of(d)[0] { [self.next(c), self.prev(d)] } else { [self.prev(c), self.next(d)] };
                        let [x, y] = far(a, b);
                        self.continuous([a, x], [b, y])
                    }
                    _ => true,
                });
                let mix = |sector: usize, forward: bool, a: f32, b: f32| -> Mix {
                    let s = &sectors[sector];
                    let Some(x) = s[forward as usize].or(s[!forward as usize]) else { return vec![(any, 1.0)] };
                    let (a, b) = if forward { (a, b) } else { (b, a) };
                    let mut out = vec![];
                    add_mix(&mut out, &x.point, 1.0 - a);
                    add_mix(&mut out, &x.edge, a - b);
                    add_mix(&mut out, &[(x.corner, 1.0)], b);
                    out
                };
                let scale = 2.0 / n as f32;
                for f in &shape.faces {
                    let home = f[0][0] as usize;
                    let inside = f.iter().all(|c| c[0] as usize == home);
                    let (sa, sb) = f.iter().fold((0, 0), |s, c| (s.0 + c[1], s.1 + c[2]));
                    let forward = sa >= sb;
                    let face: Vec<Corner> = f
                        .iter()
                        .map(|&[i, a, b, x]| {
                            let (i, u, v) = (i as usize, a as f32 * scale, b as f32 * scale);
                            let mix = if inside {
                                mix(i, forward, u, v)
                            } else if whole || i == home {
                                mix(i, u >= v, u, v)
                            } else if f.len() == 4 {
                                // over the edge of the texture: stay on the line where it ends
                                mix(home, true, 1.0, u)
                            } else {
                                mix(home, true, 1.0, 1.0)
                            };
                            let s = &sectors[i];
                            let normal = if a + b == 0 { s[forward as usize].or(s[!forward as usize]).map_or(NONE, |x| x.corner) } else { NONE };
                            Corner { v: id.patch[x as usize], mix, edge: NONE, normal }
                        })
                        .collect();
                    let s = &sectors[home];
                    let from = s[forward as usize].or(s[!forward as usize]).map_or(self.faces[any as usize], |x| self.faces[x.corner as usize]);
                    out.face(face, from);
                }
            }
        }
    }
}

/// Texture coordinates next to one side of a bevelled edge.
struct Mixes {
    /// at the point on this side
    point: Mix,
    /// on the old edge
    edge: Mix,
    /// at the old vertex
    corner: u32,
}
fn lerp_mix(a: &[(u32, f32)], b: &[(u32, f32)], t: f32) -> Mix {
    let mut out = vec![];
    add_mix(&mut out, a, 1.0 - t);
    add_mix(&mut out, b, t);
    out
}

/// Vertices that do not exist yet; numbers continue after the old ones.
struct New {
    pos: Vec<Vec3>,
    from: Sources,
    base: u32,
}
impl New {
    fn add(&mut self, p: Vec3, from: &[(u32, f32)]) -> u32 {
        self.pos.push(p);
        self.from.mix(from);
        self.base + self.pos.len() as u32 - 1
    }
    fn at(&self, m: &Mesh, v: u32) -> Vec3 {
        if v < self.base { m.positions[v as usize] } else { self.pos[(v - self.base) as usize] }
    }
}
#[derive(Clone)]
struct Corner {
    v: u32,
    mix: Mix,
    edge: u32,
    /// old corner whose normal to take when hardening
    normal: u32,
}
struct Out<'a, 'b> {
    b: Build<'a>,
    /// to the final numbers
    map: Vec<u32>,
    same: Sets,
    new: &'b New,
    /// for every corner added by `face`
    normals: Vec<(u32, u32)>,
    /// corners whose edge becomes a seam
    seams: Vec<u32>,
}
impl Out<'_, '_> {
    fn vert(&mut self, v: u32) -> u32 {
        let r = self.same.find(v);
        if self.map[r as usize] == NONE {
            self.map[r as usize] = if r < self.new.base {
                self.b.vert(self.b.src.positions[r as usize], r)
            } else {
                let i = (r - self.new.base) as usize;
                self.b.vert_mix(self.new.pos[i], &self.new.from.row(i).collect::<Vec<_>>())
            };
        }
        self.map[r as usize]
    }
    /// Points that became one are left out, and so is a face with nothing left.
    fn face(&mut self, mut c: Vec<Corner>, from: u32) -> bool {
        c.iter_mut().for_each(|c| c.v = self.same.find(c.v));
        let k = c.len();
        let keep: Vec<bool> = (0..k).map(|i| c[i].v != c[(i + 1) % k].v).collect();
        let mut distinct: Vec<u32> = c.iter().map(|c| c.v).collect();
        distinct.sort_unstable();
        distinct.dedup();
        if distinct.len() < 3 {
            return false;
        }
        for (_, c) in c.into_iter().enumerate().filter(|(i, _)| keep[*i]) {
            let v = self.vert(c.v);
            self.normals.push((self.b.corner_verts.len() as u32, c.normal));
            self.b.corner_mix(v, &c.mix, c.edge);
        }
        self.b.end_face(from)
    }
}

/// Custom normals: flat faces stay flat, the round parts run smoothly into them.
fn harden(m: &mut Mesh, old_faces: usize, first: usize, from: &[(u32, u32)], sharp: &[Vec3]) {
    let mut soft = vec![Vec3::ZERO; m.vert_count()];
    for f in old_faces..m.face_count() {
        let v = m.face_verts(f);
        let n = m.face_normal_raw(f).normalize_or_zero();
        for i in 0..v.len() {
            let p = |k: usize| m.positions[v[k % v.len()] as usize];
            soft[v[i] as usize] += n * (p(i + 1) - p(i)).angle_between(p(i + v.len() - 1) - p(i)).max(0.0);
        }
    }
    let mut n = m.corner_normals.to_vec();
    for (c, s) in from {
        let c = *c as usize;
        if c < first {
            continue;
        }
        n[c] = if *s != NONE { sharp[*s as usize] } else { soft[m.corner_verts[c] as usize].normalize_or(n[c]) };
    }
    m.corner_normals = n.into();
    let mut smooth: Vec<u8> = (0..m.face_count()).map(|f| m.is_smooth(f) as u8).collect();
    smooth[old_faces..].fill(1);
    m.face_smooth = smooth.into();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    fn all(m: &Mesh) -> Vec<u32> {
        (0..m.edge_count() as u32).collect()
    }
    fn edge(m: &Mesh, a: u32, b: u32) -> u32 {
        m.edges.iter().position(|e| *e == [a, b] || *e == [b, a]).unwrap() as u32
    }
    /// Corners as in the numbers from Blender: x changes fastest, then y, then z.
    fn cube() -> Mesh {
        let p = (0..8).map(|i| vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * 2.0 - 1.0).collect();
        Mesh::from_polygons(p, &[vec![2, 0, 4, 6], vec![1, 3, 7, 5], vec![0, 1, 5, 4], vec![3, 2, 6, 7], vec![2, 3, 1, 0], vec![4, 5, 7, 6]], &[]).unwrap()
    }
    fn check(m: &Mesh, want: (usize, usize, usize), vol: f64, what: &str) {
        m.validate().unwrap();
        assert_eq!(counts(m), want, "{what}");
        assert_eq!(open_edges(m), 0, "{what}");
        // bent faces are cut into triangles differently, hence the tolerance
        assert_close(volume(m), vol, vol * 2e-3, what);
    }
    /// Counts and volumes are those of Blender 5.3.
    #[test]
    fn cube_like_blender() {
        let m = cube();
        let o = |segments, profile| BevelOptions { width: 0.4, segments, profile, ..Default::default() };
        for (segments, profile, want, vol) in [(1, 0.5, (24, 48, 26), 6.421334), (2, 0.5, (56, 108, 54), 7.015075), (3, 0.7, (96, 192, 98), 7.579055), (4, 0.5, (152, 300, 150), 7.197545)] {
            let (b, new) = bevel_edges(&m, &all(&m), &[], &o(segments, profile)).unwrap();
            check(&b, want, vol, &format!("{segments} {profile}"));
            assert_eq!(new.len(), want.2 - 6);
            let far = b.positions.iter().filter(|p| p.min_element() > 0.601).map(|p| (*p - 0.6).length()).fold(0.0, f32::max);
            if profile == 0.5 && segments > 1 { assert!((far - 0.4).abs() < 1e-5, "{far}") }
        }
        let some = |list: &[(u32, u32)]| list.iter().map(|e| edge(&m, e.0, e.1)).collect::<Vec<_>>();
        check(&bevel_edges(&m, &some(&[(6, 7)]), &[], &o(3, 0.5)).unwrap().0, (14, 21, 9), 7.92, "one edge");
        check(&bevel_edges(&m, &some(&[(6, 7), (5, 7)]), &[], &o(1, 0.5)).unwrap().0, (11, 17, 8), 7.701333, "two edges");
        check(&bevel_edges(&m, &some(&[(6, 7), (5, 7)]), &[], &o(2, 0.5)).unwrap().0, (14, 22, 10), 7.822457, "two edges, 2 segments");
        check(&bevel_verts(&m, &(0..8).collect::<Vec<_>>(), &o(1, 0.5)).unwrap().0, (24, 36, 14), 7.914667, "corners");
        let (b, _) = bevel_edges(&m, &some(&[(6, 7), (5, 7)]), &[1.0, 0.5], &o(1, 0.5)).unwrap();
        // the shared edge is met half way; Blender (7.827) also moves the far ends to make up for it
        assert_close(volume(&b), 7.814667, 1e-4, "different widths");
    }
    #[test]
    fn width_is_limited() {
        let m = cube();
        let (b, _) = bevel_edges(&m, &all(&m), &[], &BevelOptions { width: 5.0, segments: 1, ..Default::default() }).unwrap();
        check(&b, (6, 12, 8), 8.0 / 6.0, "octahedron");
        let (b, _) = bevel_edges(&m, &all(&m), &[], &BevelOptions { width: 5.0, segments: 2, ..Default::default() }).unwrap();
        assert_eq!((counts(&b), open_edges(&b)), ((26, 48, 24), 0));
        assert!(b.positions.iter().all(|p| (p.length() - 1.0).abs() < 1e-4), "a ball");
    }
    /// Every kind of data has to arrive, for each kind of corner.
    #[test]
    fn data_travels() {
        let mut m = prim("cube");
        let n = m.vert_count();
        let g = |v: usize| VertWeight { group: 0, weight: v as f32 / n as f32 };
        m.vertex_groups = vec!["Group".into()];
        m.deform = Deform::from_rows(&(0..n).map(|v| vec![g(v)]).collect::<Vec<_>>());
        m.face_material = (0..6).collect::<Vec<u32>>().into();
        m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "Up".into(), positions: m.positions.iter().map(|p| *p + Vec3::Z).collect() }];
        m.colors.push(ColorAttribute { name: "Col".into(), domain: Domain::Corner, data: vec![[0.25, 0.5, 0.75, 1.0]; m.corner_verts.len()].into() });
        m.validate().unwrap();
        for segments in [1, 2, 3, 5] {
            let o = BevelOptions { width: 0.2, segments, harden_normals: true, ..Default::default() };
            let (b, new) = bevel_edges(&m, &all(&m), &[], &o).unwrap();
            b.validate().unwrap();
            assert!(b.colors[0].data.iter().all(|c| (c[1] - 0.5).abs() < 1e-4 && (c[3] - 1.0).abs() < 1e-4));
            assert!(b.shape_keys[1].positions.iter().zip(b.shape_keys[0].positions.iter()).all(|(a, b)| (*a - *b - Vec3::Z).length() < 1e-4));
            assert!(b.uv_maps[0].data.iter().all(|u| u.min_element() >= -1e-4 && u.max_element() <= 1.0001));
            assert!((0..b.vert_count()).all(|v| b.deform.of(v).iter().map(|w| w.weight).sum::<f32>() <= 1.0));
            let normal = b.face_normals();
            // flat faces keep their normal, and round ones meet them without a crease
            let normals = &b.corner_normals;
            assert_eq!(normals.len(), b.corner_verts.len());
            for f in 0..b.face_count() {
                let r = b.face_range(f);
                let area = normal[f];
                if !new.contains(&(f as u32)) {
                    assert!(r.clone().all(|c| normals[c].dot(area) > 0.9999), "{segments}: face {f}");
                }
                assert!(r.clone().all(|c| normals[c].dot(area) > 0.5));
            }
        }
    }
    /// Odd meshes: nothing may crash, every result has to be sound.
    #[test]
    fn odd_input() {
        let grid = prim("grid");
        let loose = Mesh::from_polygons(grid.positions.to_vec(), &[vec![0, 1, 12, 11]], &[[1, 2], [30, 40]]).unwrap();
        let fan = Mesh::from_polygons(vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, vec3(-1.0, 0.0, 0.0)], &[vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]], &[]).unwrap();
        let flat = Mesh::from_polygons(vec![Vec3::ZERO; 4], &[vec![0, 1, 2, 3]], &[]).unwrap();
        for (i, m) in [grid, loose, fan, flat, Mesh::default(), prim("monkey")].into_iter().enumerate() {
            for segments in [1, 2, 3, 4] {
                for width in [0.0, 0.01, 0.3, 1e6] {
                    let o = BevelOptions { width, segments, ..Default::default() };
                    bevel_edges(&m, &all(&m), &[], &o).unwrap().0.validate().unwrap_or_else(|e| panic!("{i} {segments} {width}: {e}"));
                    bevel_verts(&m, &(0..m.vert_count() as u32).collect::<Vec<_>>(), &o).unwrap().0.validate().unwrap_or_else(|e| panic!("{i} {segments} {width}: {e}"));
                }
            }
        }
        assert!(bevel_edges(&prim("cube"), &[99], &[], &BevelOptions::default()).is_err());
    }
}
