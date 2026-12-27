//! Curves as geometry and as paths.

pub mod shapes;
pub mod svg;

use crate::fill;
use crate::solid::{self, HARD, Raw, RimPoint};
use genga_core::glam::{DVec2, dvec2};
use genga_core::*;
use std::f32::consts::TAU;

/// A spline cut into short straight pieces.
#[derive(Clone, Debug, Default)]
struct Line {
    p: Vec<Vec3>,
    radius: Vec<f32>,
    tilt: Vec<f32>,
    /// exact directions at the two ends, where known
    ends: [Option<Vec3>; 2],
    cyclic: bool,
}

/// Tube, ribbon, extruded or filled shape of a curve. `bevel` and `taper` are the curves of
/// `bevel_object` / `taper_object`.
pub fn to_mesh(c: &Curve, bevel: Option<&Curve>, taper: Option<&Curve>) -> Mesh {
    let mut out = Raw::default();
    let flat = c.dimensions == CurveDimensions::TwoD;
    let (depth, extrude) = (positive(c.bevel_depth), positive(c.extrude));
    let trimmed = c.bevel_factor_start > 0.0 || c.bevel_factor_end < 1.0;
    let taper = taper.and_then(Taper::new);
    // cross-sections as (right, up), counter-clockwise when closed
    let sections: Vec<Section> = match bevel {
        Some(b) => b.splines.iter().map(|s| Section::of(b, s)).filter(|s| s.points.len() >= 2).collect(),
        None => Section::round(depth, extrude, c.bevel_resolution).into_iter().collect(),
    };
    let mut filled: Vec<Vec<DVec2>> = vec![];
    for s in &c.splines {
        // tubes around NURBS get as many rings per control point as Bezier curves
        let mut l = if s.kind == SplineKind::Nurbs && !sections.is_empty() && !(flat && s.use_cyclic) { sample_dense(c, s) } else { sample(c, s) };
        if flat {
            l.p.iter_mut().for_each(|p| p.z = 0.0);
        }
        if l.p.len() < 2 {
            continue;
        }
        if flat && l.cyclic && bevel.is_none() && !trimmed && l.p.len() >= 3 {
            filled.push(l.p.iter().map(|p| dvec2(p.x as f64, p.y as f64)).collect());
            continue;
        }
        if trimmed {
            l = trim(&l, c.bevel_factor_start, c.bevel_factor_end);
        }
        if l.p.len() < 2 {
            continue;
        }
        if sections.is_empty() {
            // nothing to draw but the line itself
            let base = out.pos.len() as u32;
            let n = l.p.len() as u32;
            out.pos.extend_from_slice(&l.p);
            out.loose.extend((0..if l.cyclic { n } else { n - 1 }).map(|i| [base + i, base + (i + 1) % n]));
            continue;
        }
        let path = Path::of_line(&l, flat);
        for x in &sections {
            sweep(&mut out, &path, x, taper.as_ref(), c.use_fill_caps, if flat { c.offset } else { 0.0 });
        }
    }
    if !filled.is_empty() {
        out.append(&solid_shapes(filled, extrude, depth, c.bevel_resolution, c.offset), |p| p);
    }
    let mut m = out.finish();
    m.materials = c.materials.clone();
    m
}
fn positive(x: f32) -> f32 {
    if x.is_finite() { x.max(0.0) } else { 0.0 }
}

/// Fill closed outlines; those inside others are holes.
fn solid_shapes(contours: Vec<Vec<DVec2>>, extrude: f32, depth: f32, resolution: u32, offset: f32) -> Raw {
    let size = contours.iter().flatten().fold(0.0f64, |a, p| a.max(p.abs().max_element()));
    let mut contours = contours;
    contours.iter_mut().for_each(|c| solid::dedupe(c, size * 1e-7));
    contours.retain(|c| c.len() >= 3);
    let mut shapes = if contours.iter().map(|c| c.len()).sum::<usize>() < 20_000 && fill::is_clean(&contours) { nest(contours) } else { fill::unite(&contours, false) };
    if offset != 0.0 && offset.is_finite() {
        let moved: Vec<Vec<DVec2>> = rims(&shapes, offset as f64).iter().flatten().map(|r| r.iter().map(|x| x.p + x.out * offset as f64).collect()).collect();
        shapes = fill::unite(&moved, true);
    }
    solid::extrude(&rims(&shapes, depth as f64), &solid::rim_profile(extrude as f64, depth as f64, resolution), if size > 0.0 { 1.0 / size } else { 1.0 })
}
/// How every outline of these shapes grows; each one watches out for all the others.
pub(crate) fn rims(shapes: &[Vec<Vec<DVec2>>], grow: f64) -> Vec<Vec<Vec<RimPoint>>> {
    let all: Vec<&[DVec2]> = shapes.iter().flatten().map(|c| &c[..]).collect();
    let mut k = 0;
    shapes
        .iter()
        .map(|s| {
            s.iter()
                .map(|c| {
                    let others: Vec<&[DVec2]> = all.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, c)| *c).collect();
                    k += 1;
                    solid::rim(c, &others, grow)
                })
                .collect()
        })
        .collect()
}
/// Sort outlines that do not cross into shapes with holes (even-odd rule).
pub(crate) fn nest(mut contours: Vec<Vec<DVec2>>) -> Vec<Vec<Vec<DVec2>>> {
    let area: Vec<f64> = contours.iter().map(|c| fill::signed_area(c).abs()).collect();
    let inside: Vec<Vec<usize>> = (0..contours.len()).map(|i| (0..contours.len()).filter(|j| *j != i && area[*j] > area[i] && fill::contains(&contours[*j], contours[i][0])).collect()).collect();
    for (i, c) in contours.iter_mut().enumerate() {
        if (fill::signed_area(c) > 0.0) != (inside[i].len() % 2 == 0) {
            c.reverse();
        }
    }
    let mut shapes = vec![];
    for i in 0..contours.len() {
        if inside[i].len() % 2 == 0 {
            let mut s = vec![contours[i].clone()];
            for h in 0..contours.len() {
                // a hole belongs to the smallest outline around it
                if inside[h].len() == inside[i].len() + 1 && inside[h].contains(&i) {
                    s.push(contours[h].clone());
                }
            }
            shapes.push(s);
        }
    }
    shapes
}

struct Section {
    points: Vec<Vec2>,
    closed: bool,
    hard: Vec<bool>,
}
impl Section {
    fn new(mut points: Vec<Vec2>, closed: bool) -> Section {
        let n = points.len();
        if closed && (0..n).map(|i| points[i].perp_dot(points[(i + 1) % n])).sum::<f32>() < 0.0 {
            points.reverse();
        }
        let hard = (0..n)
            .map(|i| {
                if !closed && (i == 0 || i + 1 == n) {
                    return false;
                }
                let (a, b) = (points[i] - points[(i + n - 1) % n], points[(i + 1) % n] - points[i]);
                a.angle_to(b).abs() as f64 > HARD
            })
            .collect();
        Section { points, closed, hard }
    }
    fn of(c: &Curve, s: &Spline) -> Section {
        let l = sample(c, s);
        let mut p: Vec<Vec2> = l.p.iter().map(|p| vec2(p.x, p.y)).collect();
        if !l.cyclic {
            // an open profile faces the way it does in Blender
            p.reverse();
        }
        Section::new(p, l.cyclic)
    }
    fn round(depth: f32, extrude: f32, resolution: u32) -> Option<Section> {
        let r = resolution.min(64);
        if depth <= 0.0 {
            return (extrude > 0.0).then(|| Section::new(vec![vec2(0.0, extrude), vec2(0.0, -extrude)], false));
        }
        if extrude <= 0.0 {
            let n = 4 + 2 * r;
            // an odd resolution has a flat top, like in Blender
            let turn = if r % 2 == 1 { 0.5 } else { 0.0 };
            let mut s = Section::new((0..n).map(|i| Vec2::from_angle(TAU * ((i as f32 + turn) / n as f32 + 0.25)) * depth).collect(), true);
            s.hard.fill(false);
            return Some(s);
        }
        let k = 2 * (r + 1);
        let arc = |start: f32, y: f32| (0..=k).map(move |i| Vec2::from_angle(start + TAU * 0.5 * i as f32 / k as f32) * depth + vec2(0.0, y));
        let mut s = Section::new(arc(0.0, extrude).chain(arc(TAU * 0.5, -extrude)).collect(), true);
        s.hard.fill(false);
        Some(s)
    }
}

/// Radius along a curve, taken from the height of another curve.
struct Taper(Vec<Vec2>);
impl Taper {
    fn new(c: &Curve) -> Option<Taper> {
        let l = sample(c, c.splines.first()?);
        let (x0, x1) = l.p.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |a, p| (a.0.min(p.x), a.1.max(p.x)));
        if x1 - x0 <= 0.0 {
            return None;
        }
        let mut p: Vec<Vec2> = l.p.iter().map(|p| vec2((p.x - x0) / (x1 - x0), p.y)).collect();
        p.sort_by(|a, b| a.x.total_cmp(&b.x));
        Some(Taper(p))
    }
    fn at(&self, t: f32) -> f32 {
        let i = self.0.partition_point(|p| p.x < t).clamp(1, self.0.len() - 1);
        let (a, b) = (self.0[i - 1], self.0[i]);
        a.y + (b.y - a.y) * if b.x > a.x { ((t - a.x) / (b.x - a.x)).clamp(0.0, 1.0) } else { 0.0 }
    }
}

fn sweep(out: &mut Raw, path: &Path, x: &Section, taper: Option<&Taper>, caps: bool, offset: f32) {
    let (n, k) = (path.points.len(), x.points.len());
    let total = path.length().max(1e-12);
    let base = out.pos.len() as u32;
    let mut around = vec![0.0f32];
    for i in 0..k {
        around.push(around[i] + x.points[i].distance(x.points[(i + 1) % k]));
    }
    let girth = if x.closed { around[k] } else { around[k - 1] }.max(1e-12);
    let hard: Vec<bool> = (0..n).map(|i| path.corner(i).is_some_and(|(a, b)| a.angle_between(b) as f64 > HARD)).collect();
    for i in 0..n {
        let (t, up) = (path.tangents[i], path.normals[i]);
        let right = t.cross(up);
        let r = taper.map_or(path.radii[i], |p| p.at(path.lengths[i] / total));
        // keep the wall thickness in corners
        let (dir, wide) = path.miter(i);
        for q in &x.points {
            let d = right * (q.x * r + offset) + up * (q.y * r);
            out.vert(path.points[i] + d + dir * (d.dot(dir) * (wide - 1.0)));
        }
    }
    let rows = if path.cyclic { n } else { n - 1 };
    let cols = if x.closed { k } else { k - 1 };
    for i in 0..rows {
        let (a, b) = (base + (i * k) as u32, base + ((i + 1) % n * k) as u32);
        let (u0, u1) = (path.lengths[i] / total, if i + 1 < path.lengths.len() { path.lengths[i + 1] / total } else { 1.0 });
        for j in 0..cols {
            let l = (j + 1) % k;
            let (v0, v1) = (around[j] / girth, around[j + 1] / girth);
            let (j, l) = (j as u32, l as u32);
            out.face(&[a + j, b + j, b + l, a + l], &[vec2(u0, v0), vec2(u1, v0), vec2(u1, v1), vec2(u0, v1)], true);
            if x.hard[j as usize] {
                out.sharp.push([a + j, b + j]);
            }
            if hard[i] {
                out.sharp.push([a + j, a + l]);
            }
        }
    }
    if caps && x.closed && !path.cyclic {
        let size = x.points.iter().fold(1e-12f32, |a, p| a.max(p.abs().max_element()));
        let uv = |j: &usize| x.points[*j] / size * 0.5 + 0.5;
        let ids: Vec<usize> = (0..k).collect();
        out.face(&ids.iter().map(|j| base + *j as u32).collect::<Vec<_>>(), &ids.iter().map(uv).collect::<Vec<_>>(), false);
        let last = base + ((n - 1) * k) as u32;
        out.face(&ids.iter().rev().map(|j| last + *j as u32).collect::<Vec<_>>(), &ids.iter().rev().map(uv).collect::<Vec<_>>(), false);
    }
}

// ---------------------------------------------------------------- sampling

/// Handle positions with AUTO, VECTOR and ALIGNED worked out (left, right).
pub fn handles(s: &Spline) -> Vec<(Vec3, Vec3)> {
    let n = s.points.len();
    (0..n)
        .map(|i| {
            let q = &s.points[i];
            let prev = if i > 0 { Some(s.points[i - 1].co) } else if s.use_cyclic && n > 1 { Some(s.points[n - 1].co) } else { None };
            let next = if i + 1 < n { Some(s.points[i + 1].co) } else if s.use_cyclic && n > 1 { Some(s.points[0].co) } else { None };
            // at an open end, pretend that the line goes straight on
            let (a, b) = match (prev, next) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) => (a, q.co * 2.0 - a),
                (None, Some(b)) => (q.co * 2.0 - b, b),
                _ => return (q.co, q.co),
            };
            let (la, lb) = ((q.co - a).length(), (b - q.co).length());
            let dir = (q.co - a) / la.max(1e-20) + (b - q.co) / lb.max(1e-20);
            let t = dir / (dir.length() * 2.5614).max(1e-20);
            let mut h = [q.handle_left, q.handle_right];
            for (k, kind) in [q.handle_left_type, q.handle_right_type].into_iter().enumerate() {
                match kind {
                    HandleType::Auto | HandleType::AutoClamped => h[k] = q.co + if k == 0 { t * -la } else { t * lb },
                    HandleType::Vector => h[k] = q.co + (if k == 0 { a } else { b } - q.co) / 3.0,
                    _ => {}
                }
            }
            // an aligned handle opposite a computed one follows its direction
            let free = |k: HandleType| matches!(k, HandleType::Aligned | HandleType::Free);
            for (k, own, other) in [(0, q.handle_left_type, q.handle_right_type), (1, q.handle_right_type, q.handle_left_type)] {
                if own == HandleType::Aligned && !free(other) {
                    let d = (q.co - h[1 - k]).normalize_or_zero();
                    if d != Vec3::ZERO {
                        h[k] = q.co + d * (h[k] - q.co).length();
                    }
                }
            }
            (h[0], h[1])
        })
        .collect()
}

fn sample(c: &Curve, s: &Spline) -> Line {
    let (n, k) = (s.points.len(), order(s) - 1);
    sample_with(c, s, if s.use_cyclic { n } else { n.saturating_sub(k) } * c.resolution_u.clamp(1, 1024) as usize)
}
fn sample_dense(c: &Curve, s: &Spline) -> Line {
    let n = s.points.len();
    sample_with(c, s, if s.use_cyclic { n } else { n.max(2) - 1 } * c.resolution_u.clamp(1, 1024) as usize - !s.use_cyclic as usize)
}
/// `steps`: pieces of a NURBS spline.
fn sample_with(c: &Curve, s: &Spline, steps: usize) -> Line {
    let n = s.points.len();
    let res = c.resolution_u.clamp(1, 1024) as usize;
    let mut l = Line { cyclic: s.use_cyclic && n > 1, ..Default::default() };
    if s.points.iter().any(|q| !q.co.is_finite()) {
        return Line::default();
    }
    let push = |l: &mut Line, p: Vec3, r: f32, t: f32| {
        l.p.push(p);
        l.radius.push(r);
        l.tilt.push(t);
    };
    if n < 2 {
        s.points.iter().for_each(|q| push(&mut l, q.co, q.radius, q.tilt));
        return l;
    }
    match s.kind {
        SplineKind::Poly => s.points.iter().for_each(|q| push(&mut l, q.co, q.radius, q.tilt)),
        SplineKind::Bezier => {
            let h = handles(s);
            let segments = if l.cyclic { n } else { n - 1 };
            for i in 0..segments {
                let (a, b) = (&s.points[i], &s.points[(i + 1) % n]);
                let (p0, p1, p2, p3) = (a.co, h[i].1, h[(i + 1) % n].0, b.co);
                let line = |k: HandleType| k == HandleType::Vector;
                let steps = if line(a.handle_right_type) && line(b.handle_left_type) { 1 } else { res };
                for k in 0..steps {
                    let t = k as f32 / steps as f32;
                    let u = 1.0 - t;
                    push(&mut l, p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t), a.radius + (b.radius - a.radius) * t, a.tilt + (b.tilt - a.tilt) * t);
                }
            }
            if !l.cyclic {
                let q = &s.points[n - 1];
                push(&mut l, q.co, q.radius, q.tilt);
                l.ends = [(h[0].1 - s.points[0].co).try_normalize(), (q.co - h[n - 1].0).try_normalize()];
            }
        }
        SplineKind::Nurbs => nurbs(s, steps.max(1), &mut l),
    }
    // neighbours on the same spot have no direction
    let size = Aabb::from_points(&l.p).size().max_element().max(1e-12);
    let mut keep: Vec<usize> = vec![];
    for i in 0..l.p.len() {
        if keep.last().is_none_or(|k| l.p[*k].distance(l.p[i]) > size * 1e-6) {
            keep.push(i);
        }
    }
    while l.cyclic && keep.len() > 1 && l.p[keep[0]].distance(l.p[keep[keep.len() - 1]]) <= size * 1e-6 {
        keep.pop();
    }
    if keep.len() < l.p.len() {
        l.p = keep.iter().map(|i| l.p[*i]).collect();
        l.radius = keep.iter().map(|i| l.radius[*i]).collect();
        l.tilt = keep.iter().map(|i| l.tilt[*i]).collect();
    }
    if l.p.len() < 3 {
        l.cyclic = false;
    }
    l
}

fn order(s: &Spline) -> usize {
    (if s.order == 0 { 4 } else { s.order as usize }).clamp(2, 6).min(s.points.len().max(2))
}
fn nurbs(s: &Spline, steps: usize, l: &mut Line) {
    let (n, order) = (s.points.len(), order(s));
    let degree = order - 1;
    // control points and knots; a closed one wraps around
    let m = if l.cyclic { n + degree } else { n };
    let knots: Vec<f32> = (0..m + order)
        .map(|i| {
            if s.use_endpoint && !l.cyclic {
                (i as i32 - degree as i32).clamp(0, (n - degree) as i32) as f32
            } else {
                i as f32 - degree as f32
            }
        })
        .collect();
    let spans = m - degree;
    for i in 0..if l.cyclic { steps } else { steps + 1 } {
        let u = (spans * i) as f32 / steps as f32;
        let span = (u as usize).min(spans - 1) + degree;
        // de Boor on (position * weight, weight, radius, tilt)
        let mut d: Vec<(Vec4, Vec2)> = (0..=degree)
            .map(|j| {
                let q = &s.points[(span - degree + j) % n];
                let w = if q.weight.is_finite() && q.weight > 0.0 { q.weight } else { 1.0 };
                ((q.co * w).extend(w), vec2(q.radius, q.tilt))
            })
            .collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let k = span - degree + j;
                let (a, b) = (knots[k], knots[k + degree + 1 - r]);
                let t = if b > a { (u - a) / (b - a) } else { 0.0 };
                d[j] = (d[j - 1].0.lerp(d[j].0, t), d[j - 1].1.lerp(d[j].1, t));
            }
        }
        let (p, q) = d[degree];
        l.p.push(p.truncate() / p.w);
        l.radius.push(q.x);
        l.tilt.push(q.y);
    }
}

/// The part between two fractions of the length.
fn trim(l: &Line, start: f32, end: f32) -> Line {
    let (start, end) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    if start >= end || l.p.len() < 2 {
        return Line::default();
    }
    if start == 0.0 && end == 1.0 {
        return l.clone();
    }
    let n = l.p.len();
    let mut at = vec![0.0f32];
    for i in 0..if l.cyclic { n } else { n - 1 } {
        at.push(at[i] + l.p[i].distance(l.p[(i + 1) % n]));
    }
    let total = at[at.len() - 1];
    let (a, b) = (start * total, end * total);
    let mut out = Line { ends: [if start == 0.0 { l.ends[0] } else { None }, if end == 1.0 { l.ends[1] } else { None }], ..Default::default() };
    let mut push = |i: usize, t: f32| {
        let j = (i + 1) % n;
        out.p.push(l.p[i % n].lerp(l.p[j], t));
        out.radius.push(l.radius[i % n] + (l.radius[j] - l.radius[i % n]) * t);
        out.tilt.push(l.tilt[i % n] + (l.tilt[j] - l.tilt[i % n]) * t);
    };
    for i in 0..at.len() - 1 {
        let len = (at[i + 1] - at[i]).max(1e-20);
        if at[i] >= a && at[i] <= b {
            push(i, 0.0);
        } else if a > at[i] && a < at[i + 1] {
            push(i, (a - at[i]) / len);
        }
        if b > at[i] && b < at[i + 1] {
            push(i, (b - at[i]) / len);
        }
    }
    if b >= total {
        push(at.len() - 2, 1.0);
    }
    out
}

// ---------------------------------------------------------------- path

/// One spline as evenly usable samples.
#[derive(Clone, Debug, Default)]
pub struct Path {
    pub points: Vec<Vec3>,
    pub tangents: Vec<Vec3>,
    /// twist-free "up" along the path, with tilt applied
    pub normals: Vec<Vec3>,
    pub radii: Vec<f32>,
    /// distance from the start at each sample; a closed path has one more entry than points: the
    /// way back to the start
    pub lengths: Vec<f32>,
    pub cyclic: bool,
}
impl Path {
    /// An empty path when the spline does not exist or has fewer than two different points.
    /// Closed Bezier curves begin at their last point.
    pub fn of(c: &Curve, spline: usize) -> Path {
        let Some(s) = c.splines.get(spline) else { return Path::default() };
        // like in Blender, the way around a closed Bezier curve begins at its last point
        let l = if s.use_cyclic && s.kind == SplineKind::Bezier && s.points.len() > 1 {
            let mut s = s.clone();
            s.points.rotate_right(1);
            sample(c, &s)
        } else {
            sample(c, s)
        };
        if l.p.len() < 2 { Path::default() } else { Path::of_line(&l, c.dimensions == CurveDimensions::TwoD) }
    }
    fn of_line(l: &Line, flat: bool) -> Path {
        let n = l.p.len();
        let mut lengths = vec![0.0f32];
        for i in 0..if l.cyclic { n } else { n - 1 } {
            lengths.push(lengths[i] + l.p[i].distance(l.p[(i + 1) % n]));
        }
        let mut path = Path { points: l.p.clone(), tangents: vec![], normals: vec![], radii: l.radius.clone(), lengths, cyclic: l.cyclic };
        for i in 0..n {
            let t = match path.corner(i) {
                Some((a, b)) => (a + b).try_normalize().unwrap_or(a),
                None if i == 0 => l.ends[0].unwrap_or((l.p[1] - l.p[0]).normalize()),
                None => l.ends[1].unwrap_or((l.p[n - 1] - l.p[n - 2]).normalize()),
            };
            path.tangents.push(t);
        }
        // carry one direction along, turning it as little as possible
        let first = path.tangents[0];
        let mut up = if flat || first.z.abs() < 0.9999 { Vec3::Z } else if first.z > 0.0 { Vec3::NEG_Y } else { Vec3::Y };
        up = (up - first * up.dot(first)).normalize();
        let mut ups = vec![up];
        for i in 1..n {
            up = carry(path.tangents[i - 1], path.tangents[i], up);
            ups.push(up);
        }
        if l.cyclic {
            // share out what is missing after one round
            let end = carry(path.tangents[n - 1], first, up);
            let twist = end.cross(ups[0]).dot(first).atan2(end.dot(ups[0]));
            let total = path.lengths[n].max(1e-20);
            for i in 0..n {
                ups[i] = Quat::from_axis_angle(path.tangents[i], twist * path.lengths[i] / total) * ups[i];
            }
        }
        path.normals = (0..n).map(|i| if l.tilt[i] == 0.0 { ups[i] } else { Quat::from_axis_angle(path.tangents[i], l.tilt[i]) * ups[i] }).collect();
        path
    }
    pub fn length(&self) -> f32 {
        self.lengths.last().copied().unwrap_or(0.0)
    }
    /// (position, tangent, normal, radius) at a fraction 0..1 of the length
    pub fn at(&self, t: f32) -> (Vec3, Vec3, Vec3, f32) {
        let n = self.points.len();
        if n < 2 {
            return (self.points.first().copied().unwrap_or(Vec3::ZERO), Vec3::Y, Vec3::Z, 1.0);
        }
        let s = t.clamp(0.0, 1.0) * self.length();
        let i = self.lengths.partition_point(|l| *l <= s).clamp(1, self.lengths.len() - 1) - 1;
        let j = (i + 1) % n;
        let len = self.lengths[i + 1] - self.lengths[i];
        let f = if len > 0.0 { ((s - self.lengths[i]) / len).clamp(0.0, 1.0) } else { 0.0 };
        let tangent = self.tangents[i].lerp(self.tangents[j], f).normalize_or(self.tangents[i]);
        let up = self.normals[i].lerp(self.normals[j], f);
        let up = (up - tangent * up.dot(tangent)).normalize_or(self.normals[i]);
        (self.points[i].lerp(self.points[j], f), tangent, up, self.radii[i] + (self.radii[j] - self.radii[i]) * f)
    }
    /// Directions before and after a sample; `None` at an open end.
    fn corner(&self, i: usize) -> Option<(Vec3, Vec3)> {
        let n = self.points.len();
        if !self.cyclic && (i == 0 || i + 1 == n) {
            return None;
        }
        let p = &self.points;
        Some(((p[i] - p[(i + n - 1) % n]).normalize_or_zero(), (p[(i + 1) % n] - p[i]).normalize_or_zero()))
    }
    /// Direction and factor by which a cross-section is stretched at a corner.
    fn miter(&self, i: usize) -> (Vec3, f32) {
        let Some((a, b)) = self.corner(i) else { return (Vec3::ZERO, 1.0) };
        ((a - b).normalize_or_zero(), 1.0 / self.tangents[i].dot(a).max(0.5))
    }
}
/// Move `up` from one tangent to the next with the smallest rotation.
fn carry(from: Vec3, to: Vec3, up: Vec3) -> Vec3 {
    let v = if from.dot(to) < -0.9999 { up } else { Quat::from_rotation_arc(from, to) * up };
    (v - to * v.dot(to)).try_normalize().unwrap_or_else(|| to.any_orthonormal_vector())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::{open_edges, volume};

    fn line(kind: SplineKind, closed: bool, p: &[[f32; 3]]) -> Spline {
        Spline { kind, use_cyclic: closed, points: p.iter().map(|p| CurvePoint { co: Vec3::from(*p), ..Default::default() }).collect(), ..Default::default() }
    }
    const RING: [[f32; 3]; 4] = [[1.5, 0.0, 0.0], [0.0, 1.5, 0.0], [-1.5, 0.0, 0.0], [0.0, -1.5, 0.0]];

    /// Where a camera on a Follow Path starts; measured in Blender 5.3.
    #[test]
    fn closed_paths_start_like_in_blender() {
        for (kind, closed, start, quarter) in [
            (SplineKind::Bezier, true, [0.0, -1.5, 0.0], [1.5, 0.0, 0.0]),
            (SplineKind::Bezier, false, [1.5, 0.0, 0.0], [0.491, 1.354, 0.0]),
            (SplineKind::Poly, true, [1.5, 0.0, 0.0], [0.0, 1.5, 0.0]),
            (SplineKind::Nurbs, true, [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
        ] {
            let p = Path::of(&Curve { splines: vec![line(kind, closed, &RING)], ..Default::default() }, 0);
            assert!(p.at(0.0).0.distance(start.into()) < 1e-3, "{kind:?} {closed} {}", p.at(0.0).0);
            assert!(p.at(0.25).0.distance(quarter.into()) < 3e-3, "{kind:?} {closed} {}", p.at(0.25).0);
        }
    }
    #[test]
    fn tubes_keep_their_thickness_at_bends() {
        let c = Curve { splines: vec![line(SplineKind::Poly, false, &[[0.0; 3], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]])], bevel_depth: 0.1, bevel_resolution: 6, use_fill_caps: true, ..Default::default() };
        let m = to_mesh(&c, None, None);
        m.validate().unwrap();
        let round = std::f64::consts::PI * 0.01 * 4.0;
        assert_eq!(open_edges(&m), 0);
        assert!((volume(&m) / round - 1.0).abs() < 0.03, "{} {round}", volume(&m));
    }
    #[test]
    fn outlines_inside_others_are_holes() {
        let square = |r: f32| line(SplineKind::Poly, true, &[[-r, -r, 0.0], [r, -r, 0.0], [r, r, 0.0], [-r, r, 0.0]]);
        let c = Curve { dimensions: CurveDimensions::TwoD, splines: vec![square(1.0), square(0.5)], extrude: 0.5, ..Default::default() };
        let m = to_mesh(&c, None, None);
        m.validate().unwrap();
        assert!((volume(&m) - 3.0).abs() < 1e-4);
        assert_eq!(m.vert_count(), 16);
    }
    #[test]
    fn odd_input_gives_no_broken_mesh() {
        for s in [line(SplineKind::Bezier, true, &[]), line(SplineKind::Nurbs, true, &[[0.0; 3]]), line(SplineKind::Bezier, true, &[[1.0; 3]; 5]), line(SplineKind::Poly, false, &[[f32::NAN, 0.0, 0.0], [1.0; 3]])] {
            for dimensions in [CurveDimensions::TwoD, CurveDimensions::ThreeD] {
                let c = Curve { dimensions, splines: vec![s.clone()], extrude: 0.1, bevel_depth: 0.1, use_fill_caps: true, bevel_factor_start: 0.2, ..Default::default() };
                to_mesh(&c, None, None).validate().unwrap();
                Path::of(&c, 0).at(0.5);
            }
        }
    }
}
