//! Taking things away: delete, dissolve, clean up.

use super::*;

/// What `delete` removes, as in Blender's delete menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delete {
    /// vertices and everything that uses them
    Verts,
    /// edges and the faces that use them
    Edges,
    /// faces, and edges and vertices nothing else uses
    Faces,
    /// faces only: their edges stay as wires
    OnlyFaces,
    /// edges and faces, vertices stay
    EdgesAndFaces,
}
impl Delete {
    pub fn domain(self) -> Domain {
        match self {
            Delete::Verts => Domain::Point,
            Delete::Edges | Delete::EdgesAndFaces => Domain::Edge,
            _ => Domain::Face,
        }
    }
}
/// Remove elements; `items` are numbers of the kind [`Delete::domain`] says.
pub fn delete(m: &Mesh, what: Delete, items: &[u32]) -> Edited {
    let mut b = Build::new(m);
    for i in items {
        match what.domain() {
            Domain::Point => b.kill_vert(*i),
            Domain::Edge => b.kill_edge(*i),
            _ => b.kill_face(*i),
        }
    }
    b.keep_wire = what != Delete::Faces;
    b.keep_verts = matches!(what, Delete::Verts | Delete::OnlyFaces | Delete::EdgesAndFaces);
    Edited::new(b.finish().mesh)
}

/// Faces being joined into bigger polygons. Corners form linked rings.
struct Joiner<'t, 'm> {
    t: &'t Topo<'m>,
    next: Vec<u32>,
    prev: Vec<u32>,
    alive: Vec<bool>,
    face: Union,
    /// per root face: corners in its ring
    size: Vec<u32>,
    normal: Vec<Vec3>,
    /// per root face: grows with every join
    version: Vec<u32>,
}
impl<'t, 'm> Joiner<'t, 'm> {
    fn new(t: &'t Topo<'m>) -> Self {
        let m = t.m;
        let nc = m.corner_count() as u32;
        Joiner {
            t,
            next: (0..nc).map(|c| t.next(c)).collect(),
            prev: (0..nc).map(|c| t.prev(c)).collect(),
            alive: vec![true; nc as usize],
            face: Union::new(m.face_count()),
            size: m.faces().map(|f| f.len() as u32).collect(),
            normal: (0..m.face_count()).map(|f| m.face_normal_raw(f)).collect(),
            version: vec![0; m.face_count()],
        }
    }
    fn root(&mut self, corner: u32) -> u32 {
        self.face.find(self.t.face_of(corner))
    }
    fn twins(&self, e: u32) -> Option<(u32, u32)> {
        match self.t.edge_corners()[e as usize] {
            [a, b] if self.t.m.corner_verts[a as usize] != self.t.m.corner_verts[b as usize] => Some((a, b)),
            _ => None,
        }
    }
    fn unlink(&mut self, a: u32, b: u32) {
        let link = |s: &mut Self, x: u32, y: u32| {
            s.next[x as usize] = y;
            s.prev[y as usize] = x;
        };
        let (pa, na, pb, nb) = (self.prev[a as usize], self.next[a as usize], self.prev[b as usize], self.next[b as usize]);
        if na != b {
            link(self, pb, na);
        }
        if nb != a {
            link(self, pa, nb);
        }
        self.alive[a as usize] = false;
        self.alive[b as usize] = false;
    }
    /// Join the two polygons at an edge, if the result is still a simple polygon.
    fn join(&mut self, e: u32, limit_cos: f32) -> bool {
        let Some((a, b)) = self.twins(e) else { return false };
        if !self.alive[a as usize] {
            return true;
        }
        let (fa, fb) = (self.root(a), self.root(b));
        if fa == fb {
            return false;
        }
        let (na, nb) = (self.normal[fa as usize], self.normal[fb as usize]);
        if limit_cos > -1.0 && na.normalize_or_zero().dot(nb.normalize_or_zero()) < limit_cos {
            return false;
        }
        // the run of shared edges around this one
        let m = self.t.m;
        let edge = |c: u32| m.corner_edges[c as usize];
        let shared = |s: &mut Self, c: u32| s.twins(edge(c)).is_some_and(|(x, y)| { let o = if x == c { y } else { x }; s.root(o) == if s.root(c) == fa { fb } else { fa } });
        let mut run = vec![(a, b)];
        let (mut x, mut y) = (a, b);
        loop {
            (x, y) = (self.next[x as usize], self.prev[y as usize]);
            if edge(x) != edge(y) || x == a || !shared(self, x) {
                break;
            }
            run.push((x, y));
        }
        // not when it went all the way round
        let all_round = x == a;
        let (mut x, mut y) = (a, b);
        while !all_round {
            (x, y) = (self.prev[x as usize], self.next[y as usize]);
            if edge(x) != edge(y) || !shared(self, x) {
                break;
            }
            run.push((x, y));
        }
        // anywhere else they touch, the result would touch itself
        let (small, big, start) = if self.size[fa as usize] <= self.size[fb as usize] { (fa, fb, a) } else { (fb, fa, b) };
        let (mut touches, mut c) = (0, start);
        for _ in 0..self.size[small as usize] {
            let v = m.corner_verts[c as usize] as usize;
            if (0..self.t.vert_corners()[v].len()).any(|i| { let o = self.t.vert_corners()[v][i]; self.alive[o as usize] && self.root(o) == big }) {
                touches += 1;
                if touches > run.len() + 1 {
                    return false;
                }
            }
            c = self.next[c as usize];
        }
        if touches != run.len() + 1 {
            return false;
        }
        for (x, y) in &run {
            self.unlink(*x, *y);
        }
        self.face.join(fa, fb);
        let r = self.face.find(fa) as usize;
        self.size[r] = self.size[fa as usize] + self.size[fb as usize] - 2 * run.len() as u32;
        self.normal[r] = na + nb;
        self.version[r] = self.version[fa as usize].max(self.version[fb as usize]) + 1;
        true
    }
    /// Turn the rings into faces. `drop(vertex, its two remaining edges' far ends)` decides about
    /// vertices left with only two edges.
    fn finish(mut self, drop: impl Fn(u32, u32, u32) -> bool) -> Edited {
        let (t, m) = (self.t, self.t.m);
        let nc = m.corner_count();
        // edges still in use, counted per vertex
        let mut dead_edge = vec![false; m.edge_count()];
        for c in 0..nc {
            if !self.alive[c] {
                dead_edge[m.corner_edges[c] as usize] = true;
            }
        }
        let left = |v: u32| t.vert_edges()[v as usize].iter().copied().filter(|e| !dead_edge[*e as usize]);
        let mut gone = vec![false; m.vert_count()];
        // both neighbours of vertices with two edges left; kept up to date while vertices go
        let mut near: Vec<[u32; 2]> = (0..m.vert_count() as u32)
            .map(|v| {
                let mut it = left(v);
                match (it.next(), it.next(), it.next()) {
                    (Some(a), Some(b), None) => [t.across(a, v), t.across(b, v)],
                    _ => [NONE; 2],
                }
            })
            .collect();
        let mut joined: std::collections::HashSet<(u32, u32)> = Default::default();
        let mut roots = vec![];
        for v in 0..m.vert_count() as u32 {
            let [x, y] = near[v as usize];
            if x == NONE {
                continue;
            }
            if !drop(v, x, y) {
                continue;
            }
            roots.clear();
            for c in &t.vert_corners()[v as usize] {
                if self.alive[*c as usize] {
                    roots.push(self.root(*c));
                }
            }
            let room = roots.iter().all(|r| self.size[*r as usize] > 3);
            if !room || x == y || joined.contains(&(x.min(y), x.max(y))) || t.find_edge(x, y).is_some_and(|e| !dead_edge[e as usize]) {
                continue;
            }
            joined.insert((x.min(y), x.max(y)));
            for (a, b) in [(x, y), (y, x)] {
                if let Some(n) = near[a as usize].iter_mut().find(|n| **n == v) {
                    *n = b;
                }
            }
            roots.iter().for_each(|r| self.size[*r as usize] -= 1);
            gone[v as usize] = true;
        }
        let mut b = Build::new(m);
        let mut done = vec![false; m.face_count()];
        let mut made = vec![];
        for c0 in 0..nc as u32 {
            let r = self.root(c0) as usize;
            if done[r] || !self.alive[c0 as usize] {
                continue;
            }
            done[r] = true;
            let own = m.face_range(r).len() as u32;
            let mut ring = vec![];
            let mut c = c0;
            loop {
                ring.push(c);
                c = self.next[c as usize];
                if c == c0 {
                    break;
                }
            }
            let changed = ring.len() as u32 != own || ring.iter().any(|c| t.face_of(*c) as usize != r || gone[m.corner_verts[*c as usize] as usize]);
            if changed {
                // an edge that spans dropped vertices looks like the first piece
                let keep: Vec<u32> = ring.iter().copied().filter(|c| !gone[m.corner_verts[*c as usize] as usize]).collect();
                for i in 0..keep.len() {
                    let (x, y) = (m.corner_verts[keep[i] as usize], m.corner_verts[keep[(i + 1) % keep.len()] as usize]);
                    if m.corner_verts[self.next[keep[i] as usize] as usize] != y {
                        b.style(x, y, m.corner_edges[keep[i] as usize]);
                    }
                }
                made.push((b.face(r as u32, keep.iter().map(|c| (m.corner_verts[*c as usize], Src::copy(*c)))), r));
            }
        }
        let changed: Vec<bool> = { let mut x = vec![false; m.face_count()]; made.iter().for_each(|(_, r)| x[*r] = true); x };
        for f in 0..m.face_count() as u32 {
            if changed[self.face.find(f) as usize] {
                b.kill_face(f);
            }
        }
        // wires
        let mut seen = vec![false; m.edge_count()];
        for v in 0..m.vert_count() as u32 {
            if !gone[v as usize] || !t.vert_corners()[v as usize].is_empty() || seen[t.vert_edges()[v as usize][0] as usize] {
                continue;
            }
            let mut ends = vec![];
            for e0 in t.vert_edges()[v as usize].iter().copied() {
                let (mut e, mut w) = (e0, v);
                loop {
                    seen[e as usize] = true;
                    b.kill_edge(e);
                    w = t.across(e, w);
                    if !gone[w as usize] || w == v {
                        break;
                    }
                    e = *t.vert_edges()[w as usize].iter().find(|x| **x != e).unwrap();
                }
                ends.push(w);
            }
            if let [x, y] = ends[..] {
                b.edge(x, y, t.vert_edges()[v as usize][0]);
            }
        }
        (0..m.vert_count()).filter(|v| gone[*v]).for_each(|v| b.kill_vert(v as u32));
        let r = b.finish();
        Edited::faces(r, made.into_iter().map(|x| x.0))
    }
}

/// Remove edges by joining the faces beside them. With `verts`, vertices left in the middle of a
/// straight run (only two edges) go too.
pub fn dissolve_edges(m: &Mesh, edges: &[u32], verts: bool) -> Edited {
    let t = Topo::new(m);
    let mut j = Joiner::new(&t);
    join_all(&mut j, edges, -2.0);
    let mut near = vec![false; m.vert_count()];
    edges.iter().flat_map(|e| m.edges[*e as usize]).for_each(|v| near[v as usize] = true);
    j.finish(|v, _, _| verts && near[v as usize] && t.vert_edges()[v as usize].len() > 2)
}
/// Join connected faces into single polygons. Regions with holes become several faces.
pub fn dissolve_faces(m: &Mesh, faces: &[u32], verts: bool) -> Edited {
    let t = Topo::new(m);
    let sel = mask(m.face_count(), faces);
    let inner: Vec<u32> = (0..m.edge_count() as u32).filter(|e| t.edge_valence(*e) == 2 && t.edge_faces(*e).all(|f| sel[f as usize])).collect();
    let mut j = Joiner::new(&t);
    join_all(&mut j, &inner, -2.0);
    j.finish(|v, _, _| verts && t.vert_edges()[v as usize].len() > 2 && t.vert_corners()[v as usize].iter().any(|c| sel[t.face_of(*c) as usize]))
}
/// Remove vertices; the faces around each become one.
pub fn dissolve_verts(m: &Mesh, verts: &[u32]) -> Edited {
    let t = Topo::new(m);
    let near = mask(m.vert_count(), verts);
    let edges: Vec<u32> = (0..m.edge_count() as u32).filter(|e| m.edges[*e as usize].iter().any(|v| near[*v as usize])).collect();
    let mut j = Joiner::new(&t);
    join_all(&mut j, &edges, -2.0);
    j.finish(|v, _, _| near[v as usize])
}
/// Simplify flat areas: join faces that bend by less than `angle` (radians), then drop vertices on
/// straight lines. Material borders, seams and sharp edges stay.
pub fn dissolve_limited(m: &Mesh, faces: &[u32], angle: f32) -> Edited {
    let t = Topo::new(m);
    let sel = mask(m.face_count(), faces);
    let bend = crate::select::bend_angles(&t);
    let marked = |e: u32| m.edge_seam.get(e as usize).is_some_and(|s| *s != 0) || m.edge_sharp.get(e as usize).is_some_and(|s| *s != 0);
    let mut edges: Vec<u32> = (0..m.edge_count() as u32)
        .filter(|e| bend[*e as usize] <= angle && t.edge_valence(*e) == 2 && !marked(*e))
        .filter(|e| { let mut f = t.edge_faces(*e); let (a, b) = (f.next().unwrap(), f.next().unwrap()); sel[a as usize] && sel[b as usize] && m.material_of(a as usize) == m.material_of(b as usize) })
        .collect();
    // the flattest first; differences below 0.03 degrees do not count, so that neighbours on smooth
    // surfaces come one after the other
    edges.sort_by_key(|e| ((bend[*e as usize] / 6e-4) as u32, *e));
    let mut j = Joiner::new(&t);
    join_all(&mut j, &edges, angle.cos() - 1e-6);
    let near = crate::select::convert(&t, &sel, Domain::Face, Domain::Point);
    let cos = angle.max(1e-3).cos();
    j.finish(|v, x, y| {
        let p = |i: u32| m.positions[i as usize];
        near[v as usize] && (p(v) - p(x)).normalize_or_zero().dot((p(y) - p(v)).normalize_or_zero()) >= cos
    })
}
/// Joining one pair can make room for another, so go on until nothing changes.
fn join_all(j: &mut Joiner, edges: &[u32], limit_cos: f32) {
    let sides = |j: &mut Joiner, e: u32| j.twins(e).map(|(a, b)| { let (a, b) = (j.root(a), j.root(b)); (j.version[a as usize], j.version[b as usize], a.min(b)) });
    let mut todo: Vec<(u32, Option<(u32, u32, u32)>)> = edges.iter().map(|e| (*e, None)).collect();
    loop {
        let before = todo.len();
        // try again only where a side has grown since
        todo.retain_mut(|(e, seen)| {
            let now = sides(j, *e);
            if seen.is_some() && *seen == now {
                return true;
            }
            *seen = now;
            !j.join(*e, limit_cos)
        });
        if todo.is_empty() || todo.len() == before {
            return;
        }
    }
}

/// What [`cleanup`] does; `None`/`false` leaves things alone.
#[derive(Clone, Debug)]
pub struct Cleanup {
    /// merge vertices closer than this
    pub doubles: Option<f32>,
    /// remove vertices without edges and edges without faces
    pub loose: bool,
    /// collapse edges and faces without extent
    pub degenerate: bool,
    /// close open borders with up to this many edges (0 = any)
    pub holes: Option<usize>,
    /// make face directions agree and point outwards
    pub normals: bool,
}
/// How much [`cleanup`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Cleaned {
    pub merged_verts: usize,
    pub loose_verts: usize,
    pub loose_edges: usize,
    pub degenerate_faces: usize,
    pub filled_holes: usize,
    pub flipped_faces: usize,
}
pub fn cleanup(m: &Mesh, o: &Cleanup) -> (Mesh, Cleaned) {
    let (mut m, mut r) = (m.clone(), Cleaned::default());
    if let Some(d) = o.doubles {
        let n = m.vert_count();
        let target = close_verts(&m, &vec![true; n], d);
        if target.iter().enumerate().any(|(v, t)| *t != v as u32) {
            m = weld(&m, &target, &[]).mesh;
            r.merged_verts = n - m.vert_count();
        }
    }
    if o.degenerate {
        let n = m.face_count();
        m = drop_degenerate(&m);
        r.degenerate_faces = n - m.face_count().min(n);
    }
    if o.loose {
        let (nv, ne) = (m.vert_count(), m.edge_count());
        let used = { let mut u = vec![false; ne]; m.corner_edges.iter().for_each(|e| u[*e as usize] = true); u };
        let wires = indices(&used.iter().map(|u| !u).collect::<Vec<_>>());
        m = delete(&m, Delete::Edges, &wires).mesh;
        let t = Topo::new(&m);
        let lonely: Vec<u32> = (0..m.vert_count() as u32).filter(|v| t.vert_edges()[*v as usize].is_empty()).collect();
        if !lonely.is_empty() {
            m = delete(&m, Delete::Verts, &lonely).mesh;
        }
        (r.loose_edges, r.loose_verts) = (wires.len(), nv - m.vert_count());
    }
    if let Some(k) = o.holes {
        let e = fill_holes(&m, None, k);
        r.filled_holes = e.1;
        m = e.0.mesh;
    }
    if o.normals {
        let (new, n) = point_outside(&m, None, false);
        (m, r.flipped_faces) = (new, n);
    }
    m.primitive = None;
    (m, r)
}
/// Remove faces without area by collapsing their short edges, or by joining a sliver to its neighbour.
fn drop_degenerate(m: &Mesh) -> Mesh {
    let scale = m.bounds().size().max_element();
    let tiny = (scale * 1e-7).max(1e-12);
    let short: Vec<u32> = (0..m.edge_count() as u32).filter(|e| { let [a, b] = m.edges[*e as usize]; m.positions[a as usize].distance(m.positions[b as usize]) <= tiny }).collect();
    let mut m = if short.is_empty() { m.clone() } else { collapse(m, &short).mesh };
    for _ in 0..4 {
        // a flat triangle: its corner lies on the opposite edge, so split that edge there
        let flat: Vec<u32> = (0..m.face_count() as u32).filter(|f| { let r = m.face_verts(*f as usize); let l = (0..r.len()).map(|i| m.positions[r[i] as usize].distance(m.positions[r[(i + 1) % r.len()] as usize])).fold(0.0, f32::max); m.face_normal_raw(*f as usize).length() <= l * l * 1e-6 }).collect();
        if flat.is_empty() {
            break;
        }
        let t = Topo::new(&m);
        let longest: Vec<u32> = flat.iter().filter_map(|f| m.corner_edges[m.face_range(*f as usize)].iter().copied().filter(|e| t.edge_valence(*e) == 2).max_by(|a, b| { let l = |e: u32| { let [a, b] = m.edges[e as usize]; m.positions[a as usize].distance_squared(m.positions[b as usize]) }; l(*a).total_cmp(&l(*b)) })).collect();
        let n = m.face_count();
        let next = dissolve_edges(&m, &longest, false).mesh;
        if next.face_count() == n {
            m = delete(&m, Delete::Faces, &flat).mesh;
            break;
        }
        m = next;
    }
    m
}
