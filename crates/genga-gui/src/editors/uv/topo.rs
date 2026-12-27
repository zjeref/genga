//! The layout as a graph: which corners share a point, which faces hang together, and selections on
//! that. Everything is linear in the number of corners.

use rayon::prelude::*;
use genga_core::*;

pub const OFF: u32 = u32::MAX;

/// Union-find over dense numbers.
pub struct Sets(Vec<u32>);
impl Sets {
    pub fn new(n: usize) -> Sets {
        Sets((0..n as u32).collect())
    }
    pub fn root(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }
    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

/// What of a mesh is on the canvas, and how it hangs together there.
#[derive(Default)]
pub struct Topo {
    /// changes when anything below does
    key: Vec<usize>,
    pub face_of: Vec<u32>,
    pub shown: Vec<bool>,
    /// per corner: its point in the layout ([`OFF`] when the face is not shown)
    pub point: Vec<u32>,
    pub points: usize,
    /// corners of a point: `corners[starts[p]..starts[p + 1]]`
    starts: Vec<u32>,
    corners: Vec<u32>,
    /// each line once: the corner that starts it, and the corner that starts it in the face on the
    /// other side (its line runs the other way), if the layout is not cut there
    pub lines: Vec<[u32; 2]>,
    /// per line: open in the layout although the mesh goes on there
    pub cut: Vec<bool>,
    /// per face
    pub island: Vec<u32>,
    pub islands: usize,
    pub tris: Vec<[u32; 3]>,
    pub tri_face: Vec<u32>,
}
/// Same place in the layout.
fn same(a: Vec2, b: Vec2) -> bool {
    (a - b).abs().max_element() < 1e-5
}

impl Topo {
    pub fn next(&self, m: &Mesh, c: u32) -> u32 {
        let r = m.face_range(self.face_of[c as usize] as usize);
        if c as usize + 1 == r.end { r.start as u32 } else { c + 1 }
    }
    pub fn of_point(&self, p: u32) -> &[u32] {
        &self.corners[self.starts[p as usize] as usize..self.starts[p as usize + 1] as usize]
    }
    /// Bring up to date; true when something changed. `only` = faces that are selected in the mesh.
    pub fn update(&mut self, m: &Mesh, uv: &Buf<Vec2>, only: bool, version: u64) -> bool {
        let key = vec![m.corner_verts.id(), m.face_offsets.id(), uv.id(), uv.len(), version as usize, if only { m.face_select.id() } else { 0 }];
        if key == self.key {
            return false;
        }
        *self = Topo::new(m, uv, only);
        self.key = key;
        true
    }
    pub fn new(m: &Mesh, uv: &[Vec2], only: bool) -> Topo {
        let n = m.corner_count();
        let mut t = Topo { face_of: vec![0; n], ..Topo::default() };
        t.shown = (0..m.face_count()).map(|f| !only || m.face_select.get(f).is_some_and(|s| *s != 0)).collect();
        for f in 0..m.face_count() {
            for c in m.face_range(f) {
                t.face_of[c] = f as u32;
            }
        }
        let on = |c: usize| t.shown[t.face_of[c] as usize];
        // corners by vertex, then welded where they lie on each other
        let mut starts = vec![0u32; m.vert_count() + 1];
        for c in (0..n).filter(|c| on(*c)) {
            starts[m.corner_verts[c] as usize + 1] += 1;
        }
        for v in 0..m.vert_count() {
            starts[v + 1] += starts[v];
        }
        let mut at = starts.clone();
        let mut sorted = vec![0u32; starts[m.vert_count()] as usize];
        for c in (0..n).filter(|c| on(*c)) {
            let a = &mut at[m.corner_verts[c] as usize];
            sorted[*a as usize] = c as u32;
            *a += 1;
        }
        t.point = vec![OFF; n];
        t.starts = vec![0];
        t.corners = Vec::with_capacity(sorted.len());
        for v in 0..m.vert_count() {
            let list = &sorted[starts[v] as usize..starts[v + 1] as usize];
            for (i, a) in list.iter().enumerate() {
                if t.point[*a as usize] != OFF {
                    continue;
                }
                let id = t.starts.len() as u32 - 1;
                for b in &list[i..] {
                    if t.point[*b as usize] == OFF && same(uv[*a as usize], uv[*b as usize]) {
                        t.point[*b as usize] = id;
                        t.corners.push(*b);
                    }
                }
                t.starts.push(t.corners.len() as u32);
            }
        }
        t.points = t.starts.len() - 1;
        // lines and islands
        let mut sets = Sets::new(m.face_count());
        let mut first: Vec<[u32; 2]> = vec![[OFF; 2]; m.edge_count()];
        for c in (0..n as u32).filter(|c| t.shown[t.face_of[*c as usize] as usize]) {
            let e = m.corner_edges[c as usize] as usize;
            let d = t.next(m, c);
            let (a, b) = (t.point[c as usize], t.point[d as usize]);
            let twin = first[e].iter().position(|l| {
                *l != OFF && {
                    let o = t.lines[*l as usize];
                    let (p, q) = (t.point[o[0] as usize], t.point[t.next(m, o[0]) as usize]);
                    o[1] == OFF && (p, q) == (b, a)
                }
            });
            match twin {
                Some(i) => {
                    let l = first[e][i] as usize;
                    t.lines[l][1] = c;
                    sets.join(t.face_of[c as usize], t.face_of[t.lines[l][0] as usize]);
                }
                None => {
                    if let Some(free) = first[e].iter_mut().find(|l| **l == OFF) {
                        *free = t.lines.len() as u32;
                    }
                    t.lines.push([c, OFF]);
                }
            }
        }
        // shown faces per edge
        let mut sides = vec![0u8; m.edge_count()];
        for (_, e) in m.corner_edges.iter().enumerate().filter(|c| t.point[c.0] != OFF) {
            sides[*e as usize] = sides[*e as usize].saturating_add(1);
        }
        t.cut = t.lines.iter().map(|l| l[1] == OFF && sides[m.corner_edges[l[0] as usize] as usize] > 1).collect();
        t.island = vec![OFF; m.face_count()];
        let mut number = vec![OFF; m.face_count()];
        for f in 0..m.face_count() {
            if t.shown[f] {
                let r = sets.root(f as u32) as usize;
                if number[r] == OFF {
                    number[r] = t.islands as u32;
                    t.islands += 1;
                }
                t.island[f] = number[r];
            }
        }
        let (tris, tri_face) = m.triangulate();
        for (a, f) in tris.into_iter().zip(tri_face) {
            if t.shown[f as usize] {
                t.tris.push(a);
                t.tri_face.push(f);
            }
        }
        t
    }
    /// Per corner the one that starts the same line on the other side.
    fn twins(&self) -> Vec<u32> {
        let mut t = vec![OFF; self.point.len()];
        for l in self.lines.iter().filter(|l| l[1] != OFF) {
            t[l[0] as usize] = l[1];
            t[l[1] as usize] = l[0];
        }
        t
    }
    /// The lines that go on straight from one: through points where four of them meet, or along the
    /// border of an island. As the corners that start them.
    pub fn line_loop(&self, m: &Mesh, c: u32) -> Vec<u32> {
        let twin = self.twins();
        let mut out = vec![c];
        if twin[c as usize] == OFF {
            let mut e = c;
            loop {
                let mut d = self.next(m, e);
                let mut turns = 0;
                while twin[d as usize] != OFF && turns < 1000 {
                    (d, turns) = (self.next(m, twin[d as usize]), turns + 1);
                }
                if d == c || turns == 1000 || out.len() > twin.len() {
                    return out;
                }
                out.push(d);
                e = d;
            }
        }
        for from in [c, twin[c as usize]] {
            let mut e = from;
            loop {
                // the line to the side in this face, and the next one in the face across it
                let d = self.next(m, e);
                let t = twin[d as usize];
                if t == OFF || self.of_point(self.point[d as usize]).len() != 4 {
                    break;
                }
                let n = self.next(m, t);
                if twin[n as usize] == OFF {
                    break;
                }
                if n == c || n == twin[c as usize] || out.len() > twin.len() {
                    return out;
                }
                out.push(n);
                e = n;
            }
        }
        out
    }
    /// The row of four-sided faces across a line.
    pub fn face_loop(&self, m: &Mesh, c: u32) -> Vec<u32> {
        let twin = self.twins();
        let mut out: Vec<u32> = vec![];
        for from in [c, twin[c as usize]].into_iter().filter(|c| *c != OFF) {
            let mut e = from;
            loop {
                let f = self.face_of[e as usize];
                if m.face_range(f as usize).len() != 4 || out.contains(&f) {
                    break;
                }
                out.push(f);
                e = twin[self.next(m, self.next(m, e)) as usize];
                if e == OFF {
                    break;
                }
            }
        }
        out
    }
    /// How far every corner is from the nearest one that is `on`: 0 for those, infinite when hidden.
    pub fn distances(&self, m: &Mesh, uv: &[Vec2], on: &[bool]) -> Vec<f32> {
        // the rim of what is selected is enough
        let mut rim = vec![false; self.points];
        for l in &self.lines {
            let (a, b) = (l[0] as usize, self.next(m, l[0]) as usize);
            if on[a] != on[b] || l[1] == OFF {
                rim[self.point[a] as usize] |= on[a];
                rim[self.point[b] as usize] |= on[b];
            }
        }
        let at: Vec<Vec2> = rim.iter().enumerate().filter(|r| *r.1).map(|(p, _)| uv[self.of_point(p as u32)[0] as usize]).collect();
        let far: Vec<f32> = (0..self.points as u32).into_par_iter().with_min_len(256).map(|p| {
            let c = self.of_point(p)[0] as usize;
            if on[c] { 0.0 } else { at.iter().map(|q| q.distance_squared(uv[c])).fold(f32::INFINITY, f32::min).sqrt() }
        }).collect();
        self.point.iter().map(|p| if *p == OFF { f32::INFINITY } else { far[*p as usize] }).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Element {
    #[default]
    Vertex,
    Edge,
    Face,
    Island,
}
/// What is selected. `corners` says what moves; lines and faces are kept as well, as four selected
/// edges around a face do not mean that its neighbour's edges were meant.
#[derive(Clone, Default)]
pub struct Chosen {
    pub corners: Vec<bool>,
    /// by the corner that starts it
    pub edges: Vec<bool>,
    pub faces: Vec<bool>,
    /// changes with every change
    pub version: u64,
}
impl Chosen {
    pub fn fits(&self, m: &Mesh) -> bool {
        self.corners.len() == m.corner_count() && self.faces.len() == m.face_count()
    }
    pub fn empty(m: &Mesh, version: u64) -> Chosen {
        Chosen { corners: vec![false; m.corner_count()], edges: vec![false; m.corner_count()], faces: vec![false; m.face_count()], version }
    }
    pub fn any(&self) -> bool {
        self.corners.iter().any(|c| *c)
    }
    /// Work out the other two kinds from the one that is being selected.
    pub fn complete(&mut self, m: &Mesh, t: &Topo, by: Element) {
        self.version += 1;
        self.faces.iter_mut().zip(&t.shown).for_each(|(f, s)| *f &= *s);
        if by == Element::Island {
            let mut on = vec![false; t.islands];
            for (f, _) in self.faces.iter().enumerate().filter(|s| *s.1) {
                on[t.island[f] as usize] = true;
            }
            for (f, i) in t.island.iter().enumerate().filter(|i| *i.1 != OFF) {
                self.faces[f] = on[*i as usize];
            }
        }
        let mut points = vec![false; t.points];
        if matches!(by, Element::Face | Element::Island) {
            for (c, p) in t.point.iter().enumerate() {
                self.edges[c] = *p != OFF && self.faces[t.face_of[c] as usize];
            }
        }
        if by == Element::Vertex {
            for (c, p) in t.point.iter().enumerate().filter(|p| *p.1 != OFF) {
                points[*p as usize] |= self.corners[c];
            }
        } else {
            // both sides of a line are one edge
            for l in &t.lines {
                let on = self.edges[l[0] as usize] || l[1] != OFF && self.edges[l[1] as usize];
                for c in l.iter().filter(|c| **c != OFF) {
                    self.edges[*c as usize] = on;
                }
                if on {
                    points[t.point[l[0] as usize] as usize] = true;
                    points[t.point[t.next(m, l[0]) as usize] as usize] = true;
                }
            }
        }
        for (c, p) in t.point.iter().enumerate() {
            self.corners[c] = *p != OFF && points[*p as usize];
        }
        if by == Element::Vertex {
            for l in &t.lines {
                let on = self.corners[l[0] as usize] && self.corners[t.next(m, l[0]) as usize];
                for c in l.iter().filter(|c| **c != OFF) {
                    self.edges[*c as usize] = on;
                }
            }
        }
        if matches!(by, Element::Vertex | Element::Edge) {
            for f in 0..m.face_count() {
                self.faces[f] = t.shown[f] && m.face_range(f).all(|c| self.edges[c]);
            }
        }
    }
    /// One step more, or one less (points with an unselected neighbour go).
    pub fn grow(&mut self, m: &Mesh, t: &Topo, more: bool) {
        let mut points = vec![!more; t.points];
        let old = self.corners.clone();
        for l in &t.lines {
            let (a, b) = (l[0] as usize, t.next(m, l[0]) as usize);
            let (p, q) = (t.point[a] as usize, t.point[b] as usize);
            if more {
                points[p] |= old[a] || old[b];
                points[q] |= old[a] || old[b];
            } else {
                points[p] &= old[a] && old[b];
                points[q] &= old[a] && old[b];
            }
        }
        for (c, p) in t.point.iter().enumerate().filter(|p| *p.1 != OFF) {
            self.corners[c] = points[*p as usize];
        }
        self.complete(m, t, Element::Vertex);
    }
}

// ---------------------------------------------------------------- hit tests

/// The nearest point, line or face at `at`. `size` = points on the screen per UV unit.
pub fn nearest(m: &Mesh, t: &Topo, uv: &[Vec2], at: Vec2, size: Vec2, reach: f32, by: Element) -> Option<(u32, f32)> {
    let far = reach * reach;
    match by {
        Element::Vertex => {
            let mut best = (OFF, far);
            for p in 0..t.points as u32 {
                let c = t.of_point(p)[0];
                let d = ((uv[c as usize] - at) * size).length_squared();
                if d < best.1 {
                    best = (c, d);
                }
            }
            (best.0 != OFF).then_some((best.0, best.1.sqrt()))
        }
        Element::Edge => {
            let mut best = (OFF, far);
            for l in &t.lines {
                let (a, b) = ((uv[l[0] as usize] - at) * size, (uv[t.next(m, l[0]) as usize] - at) * size);
                let ab = b - a;
                let k = (-a.dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
                let d = (a + ab * k).length_squared();
                if d < best.1 {
                    best = (l[0], d);
                }
            }
            (best.0 != OFF).then_some((best.0, best.1.sqrt()))
        }
        _ => t.tris.iter().zip(&t.tri_face).rev().find(|(c, _)| inside(at, uv[c[0] as usize], uv[c[1] as usize], uv[c[2] as usize])).map(|(_, f)| (*f, 0.0)),
    }
}
pub fn inside(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let s = |a: Vec2, b: Vec2| (b - a).perp_dot(p - a);
    let (x, y, z) = (s(a, b), s(b, c), s(c, a));
    (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
}

// ---------------------------------------------------------------- distortion

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Stretch {
    #[default]
    None,
    Angle,
    Area,
}
/// Per corner 0 (true to the mesh) to 1 (badly distorted).
pub fn stretch(m: &Mesh, t: &Topo, uv: &[Vec2], how: Stretch) -> Vec<f32> {
    let mut out = vec![0.0; m.corner_count()];
    match how {
        Stretch::None => {}
        Stretch::Angle => {
            for (f, _) in t.shown.iter().enumerate().filter(|s| *s.1) {
                let r = m.face_range(f);
                for c in r.clone() {
                    let (n, p) = (if c + 1 == r.end { r.start } else { c + 1 }, if c == r.start { r.end - 1 } else { c - 1 });
                    let at = |c: usize| m.positions[m.corner_verts[c] as usize];
                    let real = (at(n) - at(c)).angle_between(at(p) - at(c));
                    let (a, b) = (uv[n] - uv[c], uv[p] - uv[c]);
                    let flat = a.perp_dot(b).atan2(a.dot(b)).abs();
                    out[c] = if real.is_finite() { ((real - flat).abs() / std::f32::consts::FRAC_PI_2).min(1.0) } else { 0.0 };
                }
            }
        }
        Stretch::Area => {
            let mut area = vec![[0f64; 2]; m.face_count()];
            for (c, f) in t.tris.iter().zip(&t.tri_face) {
                let p = c.map(|c| m.positions[m.corner_verts[c as usize] as usize]);
                let q = c.map(|c| uv[c as usize]);
                area[*f as usize][0] += (p[1] - p[0]).cross(p[2] - p[0]).length() as f64;
                area[*f as usize][1] += (q[1] - q[0]).perp_dot(q[2] - q[0]).abs() as f64;
            }
            let sum = area.iter().fold([0.0; 2], |s, a| [s[0] + a[0], s[1] + a[1]]);
            let k = if sum[1] > 0.0 { sum[0] / sum[1] } else { 0.0 };
            for (f, a) in area.iter().enumerate().filter(|a| t.shown[a.0]) {
                // a factor of four too large or too small is as bad as it gets
                let r = if a[0] > 0.0 && a[1] * k > 0.0 { ((a[1] * k / a[0]).log2().abs() / 2.0).min(1.0) as f32 } else { 1.0 };
                m.face_range(f).for_each(|c| out[c] = r);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two quads side by side.
    fn strip() -> (Mesh, Vec<Vec2>) {
        let p = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)];
        let m = Mesh::from_polygons(p.iter().map(|p| vec3(p.0, p.1, 0.0)).collect(), &[[0u32, 1, 4, 3], [1, 2, 5, 4]], &[]).unwrap();
        let uv = m.corner_verts.iter().map(|v| m.positions[*v as usize].truncate() * 0.5).collect();
        (m, uv)
    }
    #[test]
    fn points_lines_islands() {
        let (m, mut uv) = strip();
        let t = Topo::new(&m, &uv, false);
        assert_eq!((t.points, t.lines.len(), t.islands, t.tris.len()), (6, 7, 1, 4));
        assert_eq!(t.lines.iter().filter(|l| l[1] != OFF).count(), 1);
        // the second face somewhere else: a cut
        uv[4..8].iter_mut().for_each(|p| p.x += 0.3);
        let t = Topo::new(&m, &uv, false);
        assert_eq!((t.points, t.lines.len(), t.islands), (8, 8, 2));
        assert_eq!(t.cut.iter().filter(|c| **c).count(), 2);
    }
    /// 4 x 4 quads in one island.
    #[test]
    fn loops_and_distances() {
        let k = |x: u32, y: u32| y * 5 + x;
        let p = (0..25).map(|i| vec3((i % 5) as f32, (i / 5) as f32, 0.0)).collect();
        let f: Vec<[u32; 4]> = (0..16).map(|i| (i % 4, i / 4)).map(|(x, y)| [k(x, y), k(x + 1, y), k(x + 1, y + 1), k(x, y + 1)]).collect();
        let m = Mesh::from_polygons(p, &f, &[]).unwrap();
        let uv: Vec<Vec2> = m.corner_verts.iter().map(|v| m.positions[*v as usize].truncate()).collect();
        let t = Topo::new(&m, &uv, false);
        let ends = |c: u32| [uv[c as usize], uv[t.next(&m, c) as usize]];
        // the bottom line of face 5 (1, 1): the whole row at y = 1
        let l = t.line_loop(&m, t.lines.iter().find(|l| ends(l[0]).iter().all(|p| p.y == 1.0) && ends(l[0]).iter().any(|p| p.x == 2.0)).unwrap()[0]);
        assert_eq!((l.len(), l.iter().all(|c| ends(*c).iter().all(|p| p.y == 1.0))), (4, true));
        // the border goes all the way round
        let l = t.line_loop(&m, t.lines.iter().find(|l| l[1] == OFF).unwrap()[0]);
        assert_eq!(l.len(), 16);
        let mut row = t.face_loop(&m, t.lines.iter().find(|l| ends(l[0]).iter().all(|p| p.y == 1.0)).unwrap()[0]);
        row.sort();
        assert_eq!((row.len(), row[1] - row[0]), (4, 4), "a column of faces");
        let on: Vec<bool> = uv.iter().map(|p| p.x <= 1.0).collect();
        let far = t.distances(&m, &uv, &on);
        assert!(uv.iter().zip(&far).all(|(p, d)| (d - (p.x - 1.0).max(0.0)).abs() < 1e-5));
    }
    #[test]
    fn selection_kinds() {
        let (m, uv) = strip();
        let t = Topo::new(&m, &uv, false);
        let mut s = Chosen::empty(&m, 0);
        s.faces[0] = true;
        s.complete(&m, &t, Element::Face);
        assert_eq!((s.corners.iter().filter(|c| **c).count(), s.faces[1]), (6, false), "the two shared points move in both faces");
        s.complete(&m, &t, Element::Island);
        assert!(s.faces[1] && s.corners.iter().all(|c| *c));
        let mut s = Chosen::empty(&m, 0);
        s.corners[0] = true;
        s.complete(&m, &t, Element::Vertex);
        assert_eq!(s.corners.iter().filter(|c| **c).count(), 1);
        s.grow(&m, &t, true);
        assert_eq!(s.corners.iter().filter(|c| **c).count(), 4, "the corner, right (two faces) and up");
        s.grow(&m, &t, false);
        assert_eq!(s.corners.iter().filter(|c| **c).count(), 1, "only the first has no unselected neighbour");
    }
    #[test]
    fn hits() {
        let (m, uv) = strip();
        let t = Topo::new(&m, &uv, false);
        let k = Vec2::splat(100.0);
        assert_eq!(nearest(&m, &t, &uv, vec2(0.75, 0.2), k, 10.0, Element::Face).unwrap().0, 1);
        assert!(nearest(&m, &t, &uv, vec2(0.75, 0.2), k, 10.0, Element::Vertex).is_none());
        assert_eq!(uv[nearest(&m, &t, &uv, vec2(0.98, 0.02), k, 10.0, Element::Vertex).unwrap().0 as usize], vec2(1.0, 0.0));
        let e = nearest(&m, &t, &uv, vec2(0.25, 0.04), k, 10.0, Element::Edge).unwrap().0;
        assert_eq!((uv[e as usize], uv[t.next(&m, e) as usize]), (vec2(0.0, 0.0), vec2(0.5, 0.0)));
    }
    /// `GENGA_TIME=1`: how long it takes for 100 000 faces.
    #[test]
    fn speed() {
        if std::env::var("GENGA_TIME").is_err() {
            return;
        }
        let n = 320u32;
        let k = |i: u32, j: u32| i * (n + 1) + j;
        let v = (0..=n).flat_map(|i| (0..=n).map(move |j| vec3(i as f32, j as f32, 0.0))).collect();
        let f: Vec<[u32; 4]> = (0..n).flat_map(|i| (0..n).map(move |j| [k(i, j), k(i + 1, j), k(i + 1, j + 1), k(i, j + 1)])).collect();
        let m = Mesh::from_polygons(v, &f, &[]).unwrap();
        let uv: Vec<Vec2> = m.corner_verts.iter().map(|v| m.positions[*v as usize].truncate() / n as f32).collect();
        let time = |what: &str, f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            (0..5).for_each(|_| f());
            println!("{what}: {:.1} ms", t.elapsed().as_secs_f32() * 200.0);
        };
        let mut t = Topo::new(&m, &uv, false);
        time("topo", &mut || t = Topo::new(&m, &uv, false));
        time("triangulate", &mut || drop(m.triangulate()));
        let mut s = Chosen::empty(&m, 0);
        s.faces.fill(true);
        time("selection", &mut || s.complete(&m, &t, Element::Face));
        time("nearest edge", &mut || drop(nearest(&m, &t, &uv, vec2(0.5, 0.5), Vec2::splat(500.0), 10.0, Element::Edge)));
        time("stretch", &mut || drop(stretch(&m, &t, &uv, Stretch::Angle)));
    }
    #[test]
    fn distortion() {
        let (m, mut uv) = strip();
        let t = Topo::new(&m, &uv, false);
        assert!(stretch(&m, &t, &uv, Stretch::Angle).iter().chain(&stretch(&m, &t, &uv, Stretch::Area)).all(|s| *s < 1e-3));
        // the second face four times as wide
        for (c, v) in m.corner_verts.iter().enumerate() {
            if *v == 2 || *v == 5 {
                uv[c].x = 2.5;
            }
        }
        let t = Topo::new(&m, &uv, false);
        assert!(stretch(&m, &t, &uv, Stretch::Area)[4] > 0.2);
        assert!(stretch(&m, &t, &uv, Stretch::Angle)[4] < 1e-3, "still right angles");
    }
}
