//! Closing gaps: fill loops and holes, bridge between loops.

use super::*;
use std::collections::HashMap;

/// How a loop is filled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillMethod {
    /// a face for 3 or 4 corners, a grid of quads where the loop allows it, else one polygon, or
    /// triangles when the loop is far from flat
    #[default]
    Auto,
    Grid,
    Ngon,
    Triangles,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fill {
    pub method: FillMethod,
    /// grid: number of quads along the first side, and where that side starts (`None` = best fit)
    pub span: Option<u32>,
    pub offset: Option<u32>,
    /// grid: 1 = bulge to follow the curvature around the hole
    pub smooth: f32,
}

/// What a loop's neighbours tell about it: corner data per vertex, a face to copy material from.
struct Rim {
    verts: Vec<u32>,
    src: Vec<Src>,
    face: u32,
}
/// A closed chain with corner data; runs against the faces beside it, or so that its normal points
/// along `up`.
fn rim(t: &Topo, verts: &[u32], up: Option<Vec3>) -> Rim {
    let m = t.m;
    let n = verts.len();
    let mut same = 0i32;
    let mut face = NONE;
    let mut src = vec![Src::DEFAULT; n];
    for i in 0..n {
        let (a, b) = (verts[i], verts[(i + 1) % n]);
        if let Some(e) = t.find_edge(a, b) {
            for c in &t.edge_corners()[e as usize] {
                if m.corner_verts[*c as usize] == a {
                    same += 1;
                    (src[i], src[(i + 1) % n]) = (Src::copy(*c), Src::copy(t.next(*c)));
                } else {
                    same -= 1;
                    (src[(i + 1) % n], src[i]) = (Src::copy(*c), Src::copy(t.next(*c)));
                }
                face = face.min(t.face_of(*c));
            }
        }
    }
    let mut verts = verts.to_vec();
    let p: Vec<Vec3> = verts.iter().map(|v| m.positions[*v as usize]).collect();
    if same > 0 || same == 0 && up.is_some_and(|u| loop_normal(&p).dot(u) < 0.0) {
        verts.reverse();
        src.reverse();
    }
    Rim { verts, src, face }
}
/// Closed loops among these edges; open chains are closed by a straight line when `close`.
fn closed_loops(m: &Mesh, edges: &[u32], close: bool) -> Vec<Vec<u32>> {
    let (whole, open): (Vec<Chain>, Vec<Chain>) = chains(m, edges).into_iter().partition(|c| c.closed);
    let mut out: Vec<Vec<u32>> = whole.into_iter().map(|c| c.verts).collect();
    if close {
        out.extend(open.into_iter().filter(|c| c.verts.len() > 2).map(|c| c.verts));
    }
    out
}

/// Fill a flat cut: loops inside loops become holes. `normal` is where the new faces look.
pub(super) fn fill_flat(m: &Mesh, edges: &[u32], normal: Vec3) -> Edited {
    let t = Topo::new(m);
    let open: Vec<u32> = edges.iter().copied().filter(|e| t.edge_valence(*e) < 2).collect();
    let loops = closed_loops(m, &open, false);
    fill_loops(m, &t, loops, normal)
}
fn fill_loops(m: &Mesh, t: &Topo, loops: Vec<Vec<u32>>, normal: Vec3) -> Edited {
    let (x, y) = plane(normal);
    let flat = |v: u32| { let p = m.positions[v as usize]; vec2(p.dot(x), p.dot(y)) };
    struct Ring {
        verts: Vec<u32>,
        pts: Vec<Vec2>,
        area: f32,
        depth: usize,
        parent: usize,
    }
    let mut rings: Vec<Ring> = loops
        .into_iter()
        .map(|mut v| {
            let mut pts: Vec<Vec2> = v.iter().map(|v| flat(*v)).collect();
            let area: f32 = (0..pts.len()).map(|i| (pts[i] - pts[0]).perp_dot(pts[(i + 1) % pts.len()] - pts[0])).sum();
            if area < 0.0 {
                v.reverse();
                pts.reverse();
            }
            Ring { verts: v, pts, area: area.abs(), depth: 0, parent: usize::MAX }
        })
        .collect();
    rings.sort_by(|a, b| b.area.total_cmp(&a.area));
    let boxes: Vec<(Vec2, Vec2)> = rings.iter().map(|r| r.pts.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |a, p| (a.0.min(*p), a.1.max(*p)))).collect();
    for i in 0..rings.len() {
        for j in (0..i).rev() {
            let p = (rings[i].pts[0] + rings[i].pts[1]) * 0.5;
            if p.cmpge(boxes[j].0).all() && p.cmple(boxes[j].1).all() && inside_polygon(p, &rings[j].pts) {
                (rings[i].parent, rings[i].depth) = (j, rings[j].depth + 1);
                break;
            }
        }
    }
    let mut b = Build::new(m);
    let mut out = vec![];
    for i in 0..rings.len() {
        if rings[i].depth % 2 == 1 || rings[i].area <= 0.0 {
            continue;
        }
        let holes: Vec<usize> = (i + 1..rings.len()).filter(|j| rings[*j].parent == i).collect();
        let r = rim(t, &rings[i].verts, Some(normal));
        let src: HashMap<u32, Src> = r.verts.iter().copied().zip(r.src).collect();
        if holes.is_empty() {
            out.push(b.face(r.face, rings[i].verts.iter().map(|v| (*v, src[v]))));
            continue;
        }
        let mut pts = rings[i].pts.clone();
        let mut verts = rings[i].verts.clone();
        let mut outline: Vec<u32> = (0..pts.len() as u32).collect();
        let mut inner: Vec<Vec<u32>> = holes.iter().map(|h| { let s = pts.len() as u32; pts.extend(&rings[*h].pts); verts.extend(&rings[*h].verts); (s..pts.len() as u32).rev().collect() }).collect();
        // join the holes to the outline, the rightmost first
        inner.sort_by(|a, b| { let r = |h: &[u32]| h.iter().map(|i| pts[*i as usize].x).fold(f32::NEG_INFINITY, f32::max); r(b).total_cmp(&r(a)) });
        for h in inner {
            join_hole(&pts, &mut outline, &h);
        }
        for tri in triangulate_polygon(&pts, &outline) {
            out.push(b.face(r.face, tri.map(|i| (verts[i as usize], src.get(&verts[i as usize]).copied().unwrap_or(Src::DEFAULT)))));
        }
    }
    let mut e = Edited::faces(b.finish(), out);
    flat_uvs(&mut e.mesh, &e.faces);
    e
}
/// Connect a clockwise hole to the outline by a double edge to a point that sees it.
fn join_hole(pts: &[Vec2], outline: &mut Vec<u32>, hole: &[u32]) {
    let p = |i: u32| pts[i as usize];
    let k = (0..hole.len()).max_by(|a, b| p(hole[*a]).x.total_cmp(&p(hole[*b]).x)).unwrap();
    let from = p(hole[k]);
    let n = outline.len();
    let cross = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
    // nearest outline corner whose line of sight crosses nothing
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| p(outline[*a]).distance_squared(from).total_cmp(&p(outline[*b]).distance_squared(from)));
    let blocked = |q: Vec2, ring: &[u32]| {
        (0..ring.len()).any(|i| {
            let (a, b) = (p(ring[i]), p(ring[(i + 1) % ring.len()]));
            a != q && b != q && a != from && b != from && cross(from, q, a) * cross(from, q, b) <= 0.0 && cross(a, b, from) * cross(a, b, q) <= 0.0
        })
    };
    let see = order.iter().copied().find(|i| {
        let q = p(outline[*i]);
        // the line must leave the corner towards the inside
        let (a, c) = (p(outline[(i + n - 1) % n]), p(outline[(i + 1) % n]));
        let inside = if cross(a, q, c) >= 0.0 { cross(a, q, from) >= 0.0 && cross(q, c, from) >= 0.0 } else { cross(a, q, from) >= 0.0 || cross(q, c, from) >= 0.0 };
        inside && !blocked(q, outline) && !blocked(q, hole)
    });
    let i = see.unwrap_or(order[0]);
    let mut link: Vec<u32> = (0..=hole.len()).map(|j| hole[(k + j) % hole.len()]).collect();
    link.push(outline[i]);
    outline.splice(i + 1..i + 1, link);
}

/// Lay out new faces in every UV map as seen from their front, at the scale of the rest of the mesh.
pub(super) fn flat_uvs(m: &mut Mesh, faces: &[u32]) {
    if m.uv_maps.is_empty() || faces.is_empty() {
        return;
    }
    let new = mask(m.face_count(), faces);
    let area3: f32 = (0..m.face_count()).filter(|f| !new[*f]).map(|f| m.face_normal_raw(f).length()).sum();
    let n = faces.iter().map(|f| m.face_normal_raw(*f as usize)).sum::<Vec3>().normalize_or(Vec3::Z);
    let up = if n.z.abs() > 0.9 { Vec3::Y } else { Vec3::Z };
    let x = up.cross(n).normalize_or(Vec3::X);
    let y = n.cross(x);
    let b = faces.iter().flat_map(|f| m.face_verts(*f as usize)).fold(Aabb::EMPTY, |mut b, v| { b.add(m.positions[*v as usize]); b });
    let c = b.center();
    for k in 0..m.uv_maps.len() {
        if m.uv_maps[k].data.len() != m.corner_count() {
            continue;
        }
        let uv = &m.uv_maps[k].data;
        let area2: f32 = (0..m.face_count()).filter(|f| !new[*f]).map(|f| { let r = m.face_range(f); (1..r.len() - 1).map(|i| (uv[r.start + i] - uv[r.start]).perp_dot(uv[r.start + i + 1] - uv[r.start])).sum::<f32>().abs() }).sum();
        let scale = if area3 > 0.0 && area2 > 0.0 { (area2 / area3).sqrt() } else { 1.0 / b.size().max_element().max(1e-6) };
        let mut data = uv.to_vec();
        for f in faces {
            for c2 in m.face_range(*f as usize) {
                let p = m.positions[m.corner_verts[c2] as usize] - c;
                data[c2] = vec2(p.dot(x), p.dot(y)) * scale + 0.5;
            }
        }
        m.uv_maps[k].data = data.into();
    }
}

/// How far a loop is from flat, relative to its size.
fn bumpiness(p: &[Vec3]) -> f32 {
    let n = loop_normal(p).normalize_or_zero();
    let b = Aabb::from_points(p);
    if n == Vec3::ZERO {
        return 1.0;
    }
    let h = p.iter().map(|q| (*q - b.center()).dot(n)).fold((f32::INFINITY, f32::NEG_INFINITY), |a, x| (a.0.min(x), a.1.max(x)));
    (h.1 - h.0) / b.size().length().max(1e-20)
}
/// Triangles over a bent loop with the least area (up to 120 corners; above that seen from the front).
fn cover(p: &[Vec3]) -> Vec<[u32; 3]> {
    let n = p.len();
    if n > 120 {
        let (x, y) = plane(loop_normal(p).normalize_or(Vec3::Z));
        let pts: Vec<Vec2> = p.iter().map(|q| vec2(q.dot(x), q.dot(y))).collect();
        return triangulate_polygon(&pts, &(0..n as u32).collect::<Vec<_>>());
    }
    // cost[i][j]: best cover of the part from corner i to corner j
    let mut cost = vec![0f32; n * n];
    let mut via = vec![0usize; n * n];
    for len in 2..n {
        for i in 0..n - len {
            let j = i + len;
            let mut best = (f32::INFINITY, 0);
            for k in i + 1..j {
                let (a, b, c) = (p[j] - p[i], p[k] - p[i], p[j] - p[k]);
                let area = a.cross(b).length();
                // round triangles win among equals
                let c = cost[i * n + k] + cost[k * n + j] + area + 1e-3 * (a.length_squared() + b.length_squared() + c.length_squared());
                if c < best.0 {
                    best = (c, k);
                }
            }
            (cost[i * n + j], via[i * n + j]) = best;
        }
    }
    let mut out = vec![];
    let mut todo = vec![(0, n - 1)];
    while let Some((i, j)) = todo.pop() {
        if j - i < 2 {
            continue;
        }
        let k = via[i * n + j];
        out.push([i as u32, k as u32, j as u32]);
        todo.extend([(i, k), (k, j)]);
    }
    out
}

/// Close open borders with up to `sides` edges (0 = any size); only those within `edges` if given.
/// Returns how many were closed.
pub fn fill_holes(m: &Mesh, edges: Option<&[bool]>, sides: usize) -> (Edited, usize) {
    let t = Topo::new(m);
    let loops: Vec<Vec<u32>> = boundary_loops(&t)
        .into_iter()
        .filter(|l| sides == 0 || l.len() <= sides)
        .filter(|l| edges.is_none_or(|s| (0..l.len()).all(|i| t.find_edge(l[i], l[(i + 1) % l.len()]).is_some_and(|e| s[e as usize]))))
        .collect();
    if loops.is_empty() {
        return (Edited::new(m.clone()), 0);
    }
    let mut b = Build::new(m);
    b.fresh = true;
    let mut patches = vec![];
    for l in &loops {
        patches.push(patch(&mut b, m, &rim(&t, l, None), FillMethod::Ngon));
    }
    let r = b.finish();
    let mut mesh = r.mesh;
    let mut faces = vec![];
    for p in patches {
        let f: Vec<u32> = p.into_iter().filter(|f| *f != NONE).map(|f| r.faces[f as usize]).collect();
        flat_uvs(&mut mesh, &f);
        faces.extend(f);
    }
    (Edited { faces, ..Edited::new(mesh) }, loops.len())
}
/// One loop as a polygon, or as triangles where it is not flat.
fn patch(b: &mut Build, m: &Mesh, r: &Rim, method: FillMethod) -> Vec<u32> {
    let p: Vec<Vec3> = r.verts.iter().map(|v| m.positions[*v as usize]).collect();
    if method != FillMethod::Triangles && (p.len() <= 4 || bumpiness(&p) < 0.05) || p.len() == 3 {
        return vec![b.face(r.face, r.verts.iter().copied().zip(r.src.iter().copied()))];
    }
    let tris = if bumpiness(&p) < 0.05 {
        let (x, y) = plane(loop_normal(&p).normalize_or(Vec3::Z));
        let pts: Vec<Vec2> = p.iter().map(|q| vec2(q.dot(x), q.dot(y))).collect();
        triangulate_polygon(&pts, &(0..p.len() as u32).collect::<Vec<_>>())
    } else {
        cover(&p)
    };
    tris.into_iter().map(|t| b.face(r.face, t.map(|i| (r.verts[i as usize], r.src[i as usize])))).collect()
}

/// Fill the loops formed by these edges. Loose vertices (no edges given) become one face, or an edge
/// when there are two.
pub fn fill(m: &Mesh, edges: &[u32], verts: &[u32], o: &Fill) -> Result<Edited> {
    let t = Topo::new(m);
    if edges.is_empty() {
        return connect(m, &t, verts);
    }
    let loops = closed_loops(m, edges, true);
    if loops.is_empty() {
        return Err(Error::invalid(format!("the {} selected edges form no loop to fill; select the border of a hole, for example \"boundary\" or {{\"loop\": edge}}", edges.len())));
    }
    // several flat loops in one plane: rings with holes
    if loops.len() > 1 && matches!(o.method, FillMethod::Auto | FillMethod::Triangles | FillMethod::Ngon) {
        let all: Vec<Vec3> = loops.iter().flatten().map(|v| m.positions[*v as usize]).collect();
        let big = loops.iter().map(|l| loop_normal(&l.iter().map(|v| m.positions[*v as usize]).collect::<Vec<_>>())).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
        let n = big.normalize_or_zero();
        let h = all.iter().map(|p| p.dot(n)).fold((f32::INFINITY, f32::NEG_INFINITY), |a, x| (a.0.min(x), a.1.max(x)));
        if h.1 - h.0 < 0.01 * Aabb::from_points(&all).size().length() {
            let r = rim(&t, &loops[0], None);
            let p: Vec<Vec3> = r.verts.iter().map(|v| m.positions[*v as usize]).collect();
            // look the way the neighbours want, else up
            let fits = r.face != NONE;
            let own = loop_normal(&p);
            let n = if fits && own.dot(n) < 0.0 || !fits && (n.z < -1e-3) { -n } else { n };
            let e = fill_loops(m, &t, loops, n);
            if !e.faces.is_empty() {
                return Ok(e);
            }
            return Err(Error::invalid("these loops enclose no area"));
        }
    }
    let mut b = Build::new(m);
    b.fresh = true;
    let mut parts: Vec<(Vec<u32>, bool)> = vec![];
    for l in &loops {
        let r = rim(&t, l, Some(Vec3::Z));
        let n = l.len();
        let p: Vec<Vec3> = r.verts.iter().map(|v| m.positions[*v as usize]).collect();
        if o.method == FillMethod::Grid && (n % 2 != 0 || n < 4) {
            return Err(Error::invalid(format!("a grid needs a loop with an even number of vertices, this one has {n}; use the method \"polygon\" or \"triangles\", or subdivide one edge")));
        }
        let grid = o.method == FillMethod::Grid || o.method == FillMethod::Auto && n % 2 == 0 && n > 4 && grid_suits(&p);
        if grid && n > 4 {
            parts.push((grid_fill(&mut b, m, &r, o)?, true));
        } else {
            parts.push((patch(&mut b, m, &r, o.method), true));
        }
    }
    let r = b.finish();
    let mut mesh = r.mesh;
    let mut faces = vec![];
    for (p, project) in parts {
        let f: Vec<u32> = p.into_iter().filter(|f| *f != NONE).map(|f| r.faces[f as usize]).collect();
        if project {
            flat_uvs(&mut mesh, &f);
        }
        faces.extend(f);
    }
    Ok(Edited { faces, ..Edited::new(mesh) })
}
fn connect(m: &Mesh, t: &Topo, verts: &[u32]) -> Result<Edited> {
    let mut b = Build::new(m);
    match verts {
        [] | [_] => Err(Error::invalid("nothing to fill: select the edges around a hole, or at least 3 vertices")),
        [x, y] => {
            b.edge(*x, *y, NONE);
            let r = b.finish();
            let e = Topo::new(&r.mesh).find_edge(r.verts[*x as usize], r.verts[*y as usize]);
            Ok(Edited { edges: e.into_iter().collect(), ..Edited::new(r.mesh) })
        }
        _ => {
            // around their middle, in the plane that fits best
            let p: Vec<Vec3> = verts.iter().map(|v| m.positions[*v as usize]).collect();
            let n = fit_normal(&p);
            let c = p.iter().sum::<Vec3>() / p.len() as f32;
            let (x, y) = plane(n);
            let mut order: Vec<usize> = (0..p.len()).collect();
            let angle = |i: usize| (p[i] - c).dot(y).atan2((p[i] - c).dot(x));
            order.sort_by(|i, j| angle(*i).total_cmp(&angle(*j)));
            let l: Vec<u32> = order.into_iter().map(|i| verts[i]).collect();
            let r = rim(t, &l, Some(Vec3::Z));
            b.fresh = true;
            let f = b.face(r.face, r.verts.iter().copied().zip(r.src.iter().copied()));
            let mut e = Edited::faces(b.finish(), [f]);
            flat_uvs(&mut e.mesh, &e.faces);
            Ok(e)
        }
    }
}
/// Normal of the plane that fits a cloud of points best.
pub(crate) fn fit_normal(p: &[Vec3]) -> Vec3 {
    let c = p.iter().sum::<Vec3>() / p.len().max(1) as f32;
    let mut a = [[0f32; 3]; 3];
    for q in p {
        let d = *q - c;
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += d[i] * d[j];
            }
        }
    }
    let m = Mat3::from_cols_array_2d(&a);
    let trace = a[0][0] + a[1][1] + a[2][2];
    if trace <= 0.0 {
        return Vec3::Z;
    }
    // the smallest eigenvector is the largest of (trace - A); power iteration finds it
    let b = Mat3::from_diagonal(Vec3::splat(trace)) - m;
    let mut best = (0.0, Vec3::Z);
    for start in [Vec3::X, Vec3::Y, Vec3::Z] {
        let mut v = start;
        for _ in 0..60 {
            v = (b * v).normalize_or(start);
        }
        let e = v.dot(b * v);
        if e > best.0 * 1.0001 {
            best = (e, v);
        }
    }
    best.1
}

/// Would a grid look reasonable? Not for outlines with dents.
fn grid_suits(p: &[Vec3]) -> bool {
    let n = loop_normal(p).normalize_or_zero();
    let k = p.len();
    n != Vec3::ZERO && (0..k).all(|i| { let (a, b) = (p[i] - p[(i + k - 1) % k], p[(i + 1) % k] - p[i]); a.cross(b).dot(n) >= -0.05 * a.length() * b.length() })
}
/// Quads over a loop, seen as a rectangle whose corners sit where the loop bends most.
fn grid_fill(b: &mut Build, m: &Mesh, r: &Rim, o: &Fill) -> Result<Vec<u32>> {
    let n = r.verts.len();
    let half = n / 2;
    let p: Vec<Vec3> = r.verts.iter().map(|v| m.positions[*v as usize]).collect();
    let turn: Vec<f32> = (0..n).map(|i| (p[i] - p[(i + n - 1) % n]).angle_between(p[(i + 1) % n] - p[i])).map(|a| if a.is_finite() { a } else { 0.0 }).collect();
    let mut best = (f32::NEG_INFINITY, half / 2, 0);
    if let Some(s) = o.span.filter(|s| *s as usize >= half || *s == 0) {
        return Err(Error::invalid(format!("span {s} does not fit: a loop of {n} vertices allows 1 to {}", half - 1)));
    }
    let spans = o.span.map_or(1..=half - 1, |s| s as usize..=s as usize);
    for a in spans {
        // the opposite side repeats, so half of the starts are enough
        let starts = o.offset.map_or(0..half, |s| s as usize % n..s as usize % n + 1);
        for s in starts {
            let c = [s, s + a, s + half, s + half + a].map(|i| turn[i % n]);
            let balance = (a as f32 - (half - a) as f32).abs() / half as f32;
            let score = c.iter().sum::<f32>() + c.iter().copied().fold(f32::INFINITY, f32::min) - balance * 0.4;
            if score > best.0 + 1e-4 {
                best = (score, a, s);
            }
        }
    }
    let (_, a, s) = best;
    let c = half - a;
    // g[j][i]: i along the first side (a quads), j along the second (c quads)
    let w = a + 1;
    let rim = |k: usize| (r.verts[(s + k) % n], r.src[(s + k) % n]);
    let mut g = vec![(NONE, Src::DEFAULT); w * (c + 1)];
    for i in 0..=a {
        g[i] = rim(i);
        g[c * w + a - i] = rim(half + i);
    }
    for j in 0..=c {
        g[j * w + a] = rim(a + j);
        g[(c - j) * w] = rim(half + a + j);
    }
    let normals = if o.smooth != 0.0 { m.vert_normals() } else { vec![] };
    for j in 1..c {
        for i in 1..a {
            let (u, v) = (i as f32 / a as f32, j as f32 / c as f32);
            let at = |k: usize| m.positions[g[k].0 as usize];
            let (l, rr, d, t) = (at(j * w), at(j * w + a), at(i), at(c * w + i));
            let (c0, c1, c2, c3) = (at(0), at(a), at(c * w + a), at(c * w));
            let mut p = l.lerp(rr, u) + d.lerp(t, v) - c0.lerp(c1, u).lerp(c3.lerp(c2, u), v);
            if o.smooth != 0.0 {
                let nrm = |k: usize| normals[g[k].0 as usize];
                let bulge = |x: usize, y: usize, t: f32| super::subdivide::arc((at(x), nrm(x)), (at(y), nrm(y)), t, 1.0) - at(x).lerp(at(y), t);
                p += (bulge(j * w, j * w + a, u) + bulge(i, c * w + i, v)) * 0.5 * o.smooth;
            }
            let ends = [(g[j * w], 1.0 - u), (g[j * w + a], u), (g[i], 1.0 - v), (g[c * w + i], v)];
            let vs: Vec<(Src, f32)> = ends.iter().map(|(x, w)| (Src::copy(x.0), w * 0.5)).collect();
            let cs: Vec<(Src, f32)> = ends.iter().map(|(x, w)| (x.1, w * 0.5)).collect();
            let (sv, sc) = (b.blend(&vs), b.blend(&cs));
            g[j * w + i] = (b.vert(p, sv), sc);
        }
    }
    let mut out = vec![];
    for j in 0..c {
        for i in 0..a {
            out.push(b.face(r.face, [g[j * w + i], g[j * w + i + 1], g[(j + 1) * w + i + 1], g[(j + 1) * w + i]]));
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bridge {
    /// faces along the way
    pub segments: u32,
    /// shift the second loop by this many vertices
    pub twist: i32,
    /// 0 = straight, 1 = leave each loop at a right angle (needs segments)
    pub smooth: f32,
}
impl Default for Bridge {
    fn default() -> Self {
        Bridge { segments: 1, twist: 0, smooth: 1.0 }
    }
}
/// Connect loops of edges with faces. Selected faces are replaced: their borders are the loops.
pub fn bridge(m: &Mesh, faces: &[u32], edges: &[u32], o: &Bridge) -> Result<Edited> {
    let t = Topo::new(m);
    let sel = mask(m.face_count(), faces);
    let rims: Vec<u32> = if faces.is_empty() { edges.to_vec() } else { (0..m.edge_count() as u32).filter(|e| t.edge_faces(*e).filter(|f| sel[*f as usize]).count() == 1).collect() };
    let mut loops = chains(m, &rims);
    if loops.len() < 2 {
        return Err(Error::invalid(format!("bridge needs at least two separate loops of edges (or two groups of faces); the selection forms {}", loops.len())));
    }
    if loops.iter().any(|l| l.closed != loops[0].closed) {
        return Err(Error::invalid("cannot bridge a closed loop with an open line; select loops of one kind"));
    }
    let closed = loops[0].closed;
    let center = |l: &Chain| l.verts.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / l.verts.len() as f32;
    // more than two: go from one end to the other, always to the nearest
    if loops.len() > 2 {
        let c: Vec<Vec3> = loops.iter().map(center).collect();
        let far = (0..c.len()).max_by(|a, b| { let s = |i: usize| c.iter().map(|x| x.distance(c[i])).sum::<f32>(); s(*a).total_cmp(&s(*b)) }).unwrap();
        let mut order = vec![far];
        while order.len() < c.len() {
            let last = c[*order.last().unwrap()];
            order.push((0..c.len()).filter(|i| !order.contains(i)).min_by(|a, b| c[*a].distance(last).total_cmp(&c[*b].distance(last))).unwrap());
        }
        loops = order.into_iter().map(|i| loops[i].clone()).collect();
    }
    let surface = m.vert_normals();
    let mut b = Build::new(m);
    b.fresh = true;
    faces.iter().for_each(|f| b.kill_face(*f));
    let mut out = vec![];
    for pair in loops.windows(2) {
        bridge_pair(&mut b, &t, &sel, &surface, &pair[0].verts, &pair[1].verts, closed, o, &mut out);
    }
    Ok(Edited::faces(b.finish(), out))
}
#[allow(clippy::too_many_arguments)]
fn bridge_pair(b: &mut Build, t: &Topo, dead: &[bool], surface: &[Vec3], one: &[u32], two: &[u32], closed: bool, o: &Bridge, out: &mut Vec<u32>) {
    let m = t.m;
    let at = |v: u32| m.positions[v as usize];
    let (n, k) = (one.len(), two.len());
    let mut two = two.to_vec();
    // point of a chain at a fraction of its length in steps
    let point = |l: &[u32], x: f32| {
        let len = l.len();
        let x = if closed { x.rem_euclid(1.0) * len as f32 } else { x.clamp(0.0, 1.0) * (len - 1) as f32 };
        let i = (x.floor() as usize).min(len - 1);
        at(l[i]).lerp(at(l[if closed { (i + 1) % len } else { (i + 1).min(len - 1) }]), x - i as f32)
    };
    let (ca, cb) = (one.iter().map(|v| at(*v)).sum::<Vec3>() / n as f32, two.iter().map(|v| at(*v)).sum::<Vec3>() / k as f32);
    // where the bridge leaves the first loop and how it arrives at the second
    let axis = cb - ca;
    let heading = |l: &[u32], incoming: bool| {
        let d = loop_normal(&l.iter().map(|v| at(*v)).collect::<Vec<_>>()).normalize_or_zero();
        let side = d.dot(axis.normalize_or_zero());
        if side.abs() > 0.1 {
            return d * side.signum();
        }
        // loops side by side: leave along the surface's outside, come back in against it
        let up: Vec3 = l.iter().map(|v| surface[*v as usize]).sum();
        d * if up.dot(d) >= 0.0 { 1.0 } else { -1.0 } * if incoming { -1.0 } else { 1.0 }
    };
    let (ha, hb) = (heading(one, false), heading(&two, true));
    let bent = closed && ha != Vec3::ZERO && hb != Vec3::ZERO;
    let curved = bent && o.smooth != 0.0;
    // a half turn goes over the line between the loops
    let (turn_axis, turn_angle) = if !bent {
        (Vec3::Z, 0.0)
    } else if ha.dot(hb) < -0.999 {
        (ha.cross(axis).normalize_or(ha.any_orthonormal_vector()), std::f32::consts::PI)
    } else {
        (ha.cross(hb).normalize_or(Vec3::Z), ha.angle_between(hb))
    };
    let turn = |x: f32| Quat::from_axis_angle(turn_axis, turn_angle * x);
    let whole = turn(1.0);
    let samples = 64.min(n.max(k) * 2);
    let cost = |two: &[u32], shift: f32| {
        (0..samples)
            .map(|i| {
                let x = i as f32 / if closed { samples } else { samples - 1 } as f32;
                let (p, q) = (point(one, x), point(two, x + shift));
                if closed { (whole * (p - ca)).distance_squared(q - cb) } else { p.distance_squared(q) }
            })
            .sum::<f32>()
    };
    // direction and start of the second loop that keep the way short
    let mut best = (f32::INFINITY, false, 0usize);
    for turn in [false, true] {
        for s in 0..if closed { k } else { 1 } {
            let c = cost(&two, s as f32 / k as f32);
            if c < best.0 * 0.9999 {
                best = (c, turn, s);
            }
        }
        two.reverse();
    }
    if best.1 {
        two.reverse();
    }
    if closed {
        let s = (best.2 as i64 + o.twist as i64).rem_euclid(k as i64) as usize;
        two.rotate_left(s);
    }

    // corner data and winding from the faces beside the loops
    let (en, ek) = (if closed { n } else { n - 1 }, if closed { k } else { k - 1 });
    let mut face = NONE;
    let mut fit = 0i32;
    let mut look = |l: &[u32], edges: usize, sign: i32| -> Vec<Src> {
        let mut src = vec![Src::DEFAULT; l.len()];
        let mut any = NONE;
        for i in 0..edges {
            let j = (i + 1) % l.len();
            let Some(e) = t.find_edge(l[i], l[j]) else { continue };
            for c in &t.edge_corners()[e as usize] {
                let f = t.face_of(*c);
                let forward = m.corner_verts[*c as usize] == l[i];
                let (a, d) = (Src::copy(*c), Src::copy(t.next(*c)));
                (src[i], src[j]) = if forward { (a, d) } else { (d, a) };
                any = any.min(f);
                if !dead[f as usize] {
                    fit += if forward { sign } else { -sign };
                }
            }
        }
        if face == NONE {
            face = any;
        }
        src
    };
    let (sa, sb) = (look(one, en, 1), look(&two, ek, -1));

    // rings in between have as many vertices as the first loop
    let steps = o.segments.clamp(1, 10_000) as usize;
    let mut rings: Vec<Vec<(u32, Src)>> = vec![one.iter().copied().zip(sa.iter().copied()).collect()];
    for s in 1..steps {
        let x = s as f32 / steps as f32;
        let ring = (0..n)
            .map(|i| {
                let u = if closed { i as f32 / n as f32 } else { i as f32 / (n - 1).max(1) as f32 };
                let (p, q) = (at(one[i]), point(&two, u));
                let mut pos = p.lerp(q, x);
                if curved {
                    let l = axis.length() * if ha.dot(hb) < 0.0 { 1.5 } else { 1.0 };
                    let (x2, x3) = (x * x, x * x * x);
                    let path = ca * (2.0 * x3 - 3.0 * x2 + 1.0) + ha * l * (x3 - 2.0 * x2 + x) + cb * (3.0 * x2 - 2.0 * x3) + hb * l * (x3 - x2);
                    let r = turn(x);
                    pos = pos.lerp(path + r * (p - ca).lerp(whole.inverse() * (q - cb), x), o.smooth);
                }
                let j = if closed { (u * k as f32).round() as usize % k } else { (u * (k - 1) as f32).round() as usize };
                let (vs, cs) = (b.lerp(Src::copy(one[i]), Src::copy(two[j]), x), b.lerp(sa[i], sb[j], x));
                (b.vert(pos, vs), cs)
            })
            .collect();
        rings.push(ring);
    }
    let last: Vec<(u32, Src)> = two.iter().copied().zip(sb.iter().copied()).collect();
    if fit == 0 {
        // nothing beside them: face away from the middle
        let mid = (ca + cb) * 0.5;
        let out: f32 = (0..en).map(|i| { let (p, q, r) = (at(one[i]), at(one[(i + 1) % n]), point(&two, i as f32 / en as f32)); (r - p).cross(q - p).dot((p + q + r) / 3.0 - mid) }).sum();
        // [q, p, r] would be the winding below
        fit = if out >= 0.0 { 1 } else { -1 };
        if !closed && loop_normal(&one.iter().chain(two.iter().rev()).map(|v| at(*v)).collect::<Vec<_>>()).z * -(fit as f32) < 0.0 {
            fit = -fit;
        }
    }
    let mut emit = |b: &mut Build, c: &[(u32, Src)]| out.push(if fit > 0 { b.face(face, c.iter().copied()) } else { b.face(face, c.iter().rev().copied()) });
    for w in 0..steps - 1 {
        for i in 0..en {
            let j = (i + 1) % n;
            emit(b, &[rings[w][j], rings[w][i], rings[w + 1][i], rings[w + 1][j]]);
        }
    }
    // the last strip joins loops of different length with quads and triangles
    let from = &rings[steps - 1];
    let (mut i, mut j) = (0, 0);
    while i < en || j < ek {
        let (x, y) = ((i + 1) as f32 / en as f32, (j + 1) as f32 / ek as f32);
        let slack = 0.5 / en.max(ek) as f32 + 1e-6;
        let (a, a2, c, c2) = (from[i % n], from[(i + 1) % n], last[j % k], last[(j + 1) % k]);
        if i < en && j < ek && (x - y).abs() <= slack {
            emit(b, &[a2, a, c, c2]);
            (i, j) = (i + 1, j + 1);
        } else if j >= ek || i < en && x < y {
            emit(b, &[a2, a, c]);
            i += 1;
        } else {
            emit(b, &[a, c, c2]);
            j += 1;
        }
    }
}
