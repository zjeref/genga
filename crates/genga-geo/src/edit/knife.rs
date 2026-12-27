//! Cut faces along a line drawn over the mesh.

use super::*;
use crate::bvh::MeshBvh;
use std::collections::HashMap;

/// Cut along `points`, seen along `dir`. Only what is visible from there is cut unless `through`;
/// `closed` joins the last point to the first. `faces` limits the cut.
pub fn knife(m: &Mesh, faces: Option<&[bool]>, points: &[Vec3], dir: Vec3, closed: bool, through: bool) -> Result<Edited> {
    let dir = dir.try_normalize().ok_or_else(|| Error::invalid("the view direction has no length"))?;
    if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
        return Err(Error::invalid("a knife cut needs at least two points"));
    }
    let (x, y) = plane(-dir);
    // relative to the mesh, so far away meshes keep their precision
    let o = m.bounds().center();
    let flat = |p: Vec3| { let p = p - o; vec2(p.dot(x), p.dot(y)).as_dvec2() };
    let size = m.bounds().size().max_element().max(1e-9) as f64;
    let eps = size * 1e-6;
    let mut line: Vec<glam::DVec2> = vec![];
    for p in points.iter().map(|p| flat(*p)) {
        if line.last().is_none_or(|l| l.distance(p) > eps) {
            line.push(p);
        }
    }
    let closed = closed && line.len() > 2;
    if closed && line[0].distance(*line.last().unwrap()) <= eps {
        line.pop();
    }
    let k = line.len();
    if k < 2 {
        return Err(Error::invalid("the knife points lie on top of each other as seen along the view direction; pass another view"));
    }
    let segments = if closed { k } else { k - 1 };
    let seg = |s: usize| (line[s], line[(s + 1) % k]);
    let hit = |a: glam::DVec2, b: glam::DVec2, c: glam::DVec2, d: glam::DVec2| -> Option<(f64, f64)> {
        let (r, s) = (b - a, d - c);
        let q = r.perp_dot(s);
        if q.abs() < 1e-12 * r.length() * s.length() {
            return None;
        }
        Some(((c - a).perp_dot(s) / q, (c - a).perp_dot(r) / q))
    };
    for i in 0..segments {
        for j in i + 1..segments {
            let near = j == i + 1 || closed && i == 0 && j == segments - 1;
            let ((a, b), (c, d)) = (seg(i), seg(j));
            if !near && hit(a, b, c, d).is_some_and(|(u, v)| (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)) {
                return Err(Error::invalid("the cut line crosses itself; make two cuts"));
            }
        }
    }

    let t = Topo::new(m);
    let p2: Vec<glam::DVec2> = m.positions.iter().map(|p| flat(*p)).collect();
    let bounds = |p: &mut dyn Iterator<Item = glam::DVec2>| p.fold((glam::DVec2::INFINITY, glam::DVec2::NEG_INFINITY), |a, p| (a.0.min(p), a.1.max(p)));
    let (lo, hi) = bounds(&mut line.iter().copied());
    let bvh = (!through).then(|| MeshBvh::new(m));
    let far = m.bounds().size().length() * 4.0 + 1.0;

    /// where the line meets the outline of a face
    #[derive(Clone, Copy)]
    enum At {
        Vert(u32),
        Edge(u32, f64),
    }
    struct Event {
        /// segment + fraction along the line
        s: f64,
        at: At,
    }
    struct Work {
        face: u32,
        /// from, to, first and one past the last line point in between
        pieces: Vec<(At, At, Vec<glam::DVec2>)>,
        /// the whole closed line lies inside
        hole: bool,
    }
    let point_on = |s: f64| { let i = (s.floor() as usize).min(segments - 1); let (a, b) = seg(i); a.lerp(b, s - i as f64) };
    let work: Vec<Work> = (0..m.face_count() as u32)
        .into_par_iter()
        .with_min_len(256)
        .filter_map(|f| {
            if faces.is_some_and(|w| !w[f as usize]) {
                return None;
            }
            let v = m.face_verts(f as usize);
            let (a, b) = bounds(&mut v.iter().map(|v| p2[*v as usize]));
            if a.cmpgt(hi).any() || b.cmplt(lo).any() {
                return None;
            }
            let normal = m.face_normal_raw(f as usize).normalize_or_zero();
            // seen from its edge
            if normal.dot(dir).abs() < 1e-4 {
                return None;
            }
            let outline: Vec<Vec2> = v.iter().map(|v| (p2[*v as usize] / size).as_vec2()).collect();
            let inside = |p: glam::DVec2| inside_polygon((p / size).as_vec2(), &outline);
            let mut events: Vec<Event> = vec![];
            for i in 0..segments {
                let (a, b) = seg(i);
                let (s0, s1) = (a.min(b) - eps, a.max(b) + eps);
                let len = a.distance(b);
                for c in m.face_range(f as usize) {
                    let e = m.corner_edges[c];
                    let [u, w] = m.edges[e as usize];
                    let (q, r) = (p2[u as usize], p2[w as usize]);
                    if q.max(r).cmplt(s0).any() || q.min(r).cmpgt(s1).any() {
                        continue;
                    }
                    // through a corner?
                    let on = m.corner_verts[c];
                    let z = p2[on as usize];
                    let along = (z - a).dot(b - a) / (len * len);
                    if (0.0..=1.0).contains(&along) && a.lerp(b, along).distance(z) <= eps * 10.0 {
                        events.push(Event { s: i as f64 + along, at: At::Vert(on) });
                    }
                    if let Some((s, h)) = hit(a, b, q, r) {
                        let l = q.distance(r);
                        if (0.0..=1.0).contains(&s) && h * l > eps * 10.0 && (1.0 - h) * l > eps * 10.0 {
                            events.push(Event { s: i as f64 + s, at: At::Edge(e, h) });
                        }
                    }
                }
            }
            events.sort_by(|a, b| a.s.total_cmp(&b.s));
            let seen = |mid: glam::DVec2| {
                bvh.as_ref().is_none_or(|b| {
                    // the point on the face under this place, then back towards the viewer
                    let p = o + x * mid.x as f32 + y * mid.y as f32;
                    let on = p + dir * ((m.face_center(f as usize) - p).dot(normal) / dir.dot(normal));
                    let start = on - dir * far;
                    b.ray(start, dir, far * 2.0).is_none_or(|h| h.face == f || h.distance >= far - size as f32 * 1e-4)
                })
            };
            if events.is_empty() {
                let hole = closed && line.iter().all(|p| inside(*p)) && seen(line[0]);
                return hole.then_some(Work { face: f, pieces: vec![], hole });
            }
            let mut pieces = vec![];
            let n = events.len();
            for i in 0..if closed { n } else { n - 1 } {
                let (a, b) = (&events[i], &events[(i + 1) % n]);
                let end = if i + 1 == n { b.s + segments as f64 } else { b.s };
                let same = match (a.at, b.at) {
                    (At::Vert(x), At::Vert(y)) => x == y,
                    (At::Edge(x, p), At::Edge(y, q)) => x == y && (p - q).abs() < 1e-9,
                    _ => false,
                };
                if same || end - a.s < 1e-12 {
                    continue;
                }
                let between: Vec<glam::DVec2> = (a.s.floor() as usize + 1..).take_while(|j| (*j as f64) < end - 1e-9).filter(|j| *j as f64 > a.s + 1e-9).map(|j| line[j % k]).collect();
                // the first stretch tells whether we are inside
                let from = point_on(a.s);
                let to = between.first().copied().unwrap_or_else(|| point_on(b.s));
                let mid = from.lerp(to, 0.5);
                if inside(mid) && seen(mid) {
                    pieces.push((a.at, b.at, between));
                }
            }
            (!pieces.is_empty()).then_some(Work { face: f, pieces, hole: false })
        })
        .collect();
    if work.is_empty() {
        return Err(Error::invalid("the knife line cuts no visible face. It has to cross a face from border to border (or close around a part of one); check the points and the view direction, or cut everything with through: true"));
    }

    // new vertices on edges, shared by the faces beside them
    let mut b = Build::new(m);
    let mut on_edge: HashMap<u32, Vec<(f64, u32)>> = HashMap::new();
    let mut vert_of = |b: &mut Build, at: At| match at {
        At::Vert(v) => v,
        At::Edge(e, h) => {
            let list = on_edge.entry(e).or_default();
            if let Some(x) = list.iter().find(|x| (x.0 - h).abs() < 1e-7) {
                return x.1;
            }
            let [p, q] = m.edges[e as usize];
            let s = b.lerp(Src::copy(p), Src::copy(q), h as f32);
            let v = b.vert(m.positions[p as usize].lerp(m.positions[q as usize], h as f32), s);
            list.push((h, v));
            v
        }
    };
    struct Cut {
        face: u32,
        paths: Vec<(u32, u32, Vec<glam::DVec2>)>,
        hole: bool,
    }
    let cuts: Vec<Cut> = work.into_iter().map(|w| Cut { face: w.face, hole: w.hole, paths: w.pieces.into_iter().map(|(p, q, mid)| (vert_of(&mut b, p), vert_of(&mut b, q), mid)).collect() }).collect();
    for (e, l) in &mut on_edge {
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        let [p, q] = m.edges[*e as usize];
        let chain: Vec<u32> = std::iter::once(p).chain(l.iter().map(|x| x.1)).chain([q]).collect();
        chain.windows(2).for_each(|w| b.style(w[0], w[1], *e));
    }
    let ring = |b: &mut Build, f: u32| {
        let mut out: Poly = vec![];
        for c in m.face_range(f as usize) as std::ops::Range<usize> {
            let c = c as u32;
            out.push((m.corner_verts[c as usize], Src::copy(c)));
            let e = m.corner_edges[c as usize];
            if let Some(l) = on_edge.get(&e) {
                let forward = m.edges[e as usize][0] == m.corner_verts[c as usize];
                let (s, d) = (Src::copy(c), Src::copy(t.next(c)));
                for i in 0..l.len() {
                    let (h, v) = if forward { l[i] } else { l[l.len() - 1 - i] };
                    out.push((v, b.lerp(s, d, if forward { h } else { 1.0 - h } as f32)));
                }
            }
        }
        out
    };
    let mut lines: Vec<[u32; 2]> = vec![];
    let mut done = vec![false; m.face_count()];
    for c in cuts {
        let f = c.face;
        done[f as usize] = true;
        let normal = m.face_normal_raw(f as usize).normalize_or(Vec3::Z);
        let middle = m.face_center(f as usize);
        let place = |b: &mut Build, q: glam::DVec2| {
            let p = o + x * q.x as f32 + y * q.y as f32;
            let p = p + dir * ((middle - p).dot(normal) / dir.dot(normal));
            let w = face_weights(m, f, p);
            let s = b.mix(&w);
            let vs: Vec<(Src, f32)> = w.iter().map(|(c, w)| (Src::copy(m.corner_verts[*c as usize]), *w)).collect();
            let vs = b.blend(&vs);
            (b.vert(p, vs), s)
        };
        let outline = ring(&mut b, f);
        let mut polys = vec![outline];
        if c.hole {
            let inner: Poly = line.iter().map(|q| place(&mut b, *q)).collect();
            (0..k).for_each(|i| lines.push([inner[i].0, inner[(i + 1) % k].0]));
            let flat = |v: u32| { let p = b.position(v) - middle; let u = normal.any_orthonormal_vector(); vec2(p.dot(u), p.dot(normal.cross(u))) };
            polys = cut_hole(&polys[0], inner, flat);
        } else {
            for (p, q, mid) in c.paths {
                let path: Poly = mid.into_iter().map(|q| place(&mut b, q)).collect();
                if split_path(&mut polys, p, q, &path) {
                    let all: Vec<u32> = std::iter::once(p).chain(path.iter().map(|c| c.0)).chain([q]).collect();
                    all.windows(2).for_each(|w| lines.push([w[0], w[1]]));
                }
            }
        }
        b.kill_face(f);
        polys.into_iter().for_each(|p| { b.face(f, p); });
    }
    // neighbours that only get points on their edges
    let mut more: Vec<u32> = on_edge.keys().flat_map(|e| t.edge_faces(*e).collect::<Vec<_>>()).filter(|f| !done[*f as usize]).collect();
    more.sort_unstable();
    more.dedup();
    for f in more {
        let r = ring(&mut b, f);
        b.kill_face(f);
        b.face(f, r);
    }
    for e in on_edge.keys().filter(|e| t.edge_valence(**e) == 0) {
        b.kill_edge(*e);
    }
    let r = b.finish();
    let mut out = Edited::new(r.mesh);
    let t = Topo::new(&out.mesh);
    let mut found: Vec<u32> = lines.into_iter().filter_map(|[p, q]| t.find_edge(r.verts[p as usize], r.verts[q as usize])).collect();
    found.sort_unstable();
    found.dedup();
    drop(t);
    out.edges = found;
    if out.edges.is_empty() {
        out.note = Some("the line only follows existing edges, nothing was cut".into());
    }
    Ok(out)
}
/// A face with a hole cut into it: the inner part, and the rest as two pieces.
fn cut_hole(outer: &Poly, mut inner: Poly, flat: impl Fn(u32) -> Vec2) -> Vec<Poly> {
    let area = |p: &Poly| (0..p.len()).map(|i| flat(p[i].0).perp_dot(flat(p[(i + 1) % p.len()].0))).sum::<f32>();
    if area(&inner) < 0.0 {
        inner.reverse();
    }
    let (n, k) = (outer.len(), inner.len());
    let cross = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
    let clear = |a: u32, b: u32, skip: Option<(u32, u32)>| {
        let (p, q) = (flat(a), flat(b));
        let blocks = |x: u32, y: u32| {
            let (r, s) = (flat(x), flat(y));
            x != a && x != b && y != a && y != b && cross(p, q, r) * cross(p, q, s) <= 0.0 && cross(r, s, p) * cross(r, s, q) <= 0.0
        };
        let ring = |l: &Poly| (0..l.len()).any(|i| blocks(l[i].0, l[(i + 1) % l.len()].0));
        !ring(outer) && !ring(&inner) && !skip.is_some_and(|(x, y)| blocks(x, y))
    };
    let mut links: Vec<(f32, usize, usize)> = (0..n).flat_map(|i| (0..k).map(move |j| (i, j))).map(|(i, j)| (flat(outer[i].0).distance(flat(inner[j].0)), i, j)).collect();
    links.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(_, i, j)) = links.iter().find(|l| clear(outer[l.1].0, inner[l.2].0, None)) else { return vec![outer.clone()] };
    let first = (outer[i].0, inner[j].0);
    // the second link starts as far around the hole as possible
    let away = |a: usize, b: usize, n: usize| { let d = (a + n - b) % n; d.min(n - d) as f32 / n as f32 };
    let second = links.iter().filter(|l| l.1 != i && l.2 != j && clear(outer[l.1].0, inner[l.2].0, Some(first))).max_by(|a, b| { let s = |l: &(f32, usize, usize)| away(l.1, i, n) + away(l.2, j, k) - l.0 / links.last().unwrap().0; s(a).total_cmp(&s(b)) });
    let Some(&(_, i2, j2)) = second else { return vec![outer.clone()] };
    let walk = |p: &Poly, a: usize, b: usize, back: bool| { let n = p.len(); let mut v = vec![p[a]]; let mut x = a; while x != b { x = if back { x + n - 1 } else { x + 1 } % n; v.push(p[x]); } v };
    let mut one = walk(outer, i, i2, false);
    one.extend(walk(&inner, j2, j, true));
    let mut two = walk(outer, i2, i, false);
    two.extend(walk(&inner, j, j2, true));
    vec![inner, one, two]
}
