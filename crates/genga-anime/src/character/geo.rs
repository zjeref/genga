//! Small tools for making surfaces: smooth tables, grids of quads with UVs, and skin weights.

use genga_core::*;
use std::f32::consts::{PI, TAU};

/// Up to four bones that hold a vertex.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Skin(pub [(u16, f32); 4]);
impl Skin {
    pub fn one(bone: u16) -> Skin {
        Skin([(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)])
    }
    /// `t` = 1 gives `o`
    pub fn mix(self, o: Skin, t: f32) -> Skin {
        if t <= 0.0 {
            return self;
        }
        if t >= 1.0 {
            return o;
        }
        let mut all: Vec<(u16, f32)> = Vec::with_capacity(8);
        for (b, w) in self.0.iter().map(|(b, w)| (*b, w * (1.0 - t))).chain(o.0.iter().map(|(b, w)| (*b, w * t))) {
            if w <= 0.0 {
                continue;
            }
            match all.iter_mut().find(|a| a.0 == b) {
                Some(a) => a.1 += w,
                None => all.push((b, w)),
            }
        }
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.truncate(4);
        let sum: f32 = all.iter().map(|a| a.1).sum();
        let mut s = Skin::default();
        for (d, (b, w)) in s.0.iter_mut().zip(all) {
            *d = (b, w / sum);
        }
        s
    }
    /// Bones along a line: `at` counts from the first one, every bone rules from its number to the next.
    pub fn along(bones: &[u16], at: f32, soft: f32) -> Skin {
        let last = bones.len() as i32 - 1;
        let i = (at.floor() as i32).clamp(0, last);
        let f = at - i as f32;
        let here = Skin::one(bones[i as usize]);
        // the border between two bones is as wide as 2 * soft
        if f < soft && i > 0 {
            return Skin::one(bones[i as usize - 1]).mix(here, smoothstep(-soft, soft, f));
        }
        if f > 1.0 - soft && i < last {
            return here.mix(Skin::one(bones[i as usize + 1]), smoothstep(1.0 - soft, 1.0 + soft, f));
        }
        here
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vert {
    pub p: Vec3,
    /// zero = computed from the faces
    pub n: Vec3,
    pub skin: Skin,
    /// red: line width; green: how much blush; blue: free; read by the materials
    pub look: [f32; 4],
}
impl Vert {
    pub fn new(p: Vec3, skin: Skin) -> Vert {
        Vert { p, n: Vec3::ZERO, skin, look: [1.0, 0.0, 0.0, 1.0] }
    }
    pub fn line(mut self, w: f32) -> Vert {
        self.look[0] = w;
        self
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// a triangle repeats its last vertex
    pub v: [u32; 4],
    pub uv: [Vec2; 4],
    pub mat: u16,
}

/// A mesh under construction.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub verts: Vec<Vert>,
    pub faces: Vec<Face>,
}
impl Shape {
    pub fn vert(&mut self, v: Vert) -> u32 {
        self.verts.push(v);
        self.verts.len() as u32 - 1
    }
    pub fn quad(&mut self, v: [u32; 4], uv: [Vec2; 4], mat: u16) {
        // edges may collapse at poles
        let mut k: Vec<usize> = vec![];
        for i in 0..4 {
            if !k.iter().any(|j| v[*j] == v[i]) {
                k.push(i);
            }
        }
        match k[..] {
            [_, _, _, _] => self.faces.push(Face { v, uv, mat }),
            [a, b, c] => self.faces.push(Face { v: [v[a], v[b], v[c], v[c]], uv: [uv[a], uv[b], uv[c], uv[c]], mat }),
            _ => {}
        }
    }
    /// Quads between rows of vertices; `ids[row][column]`. Faces look to the side where columns run
    /// to the right and rows run up.
    pub fn net(&mut self, ids: &[Vec<u32>], closed: bool, mat: u16, uv: impl Fn(f32, f32) -> Vec2) {
        for r in 0..ids.len().saturating_sub(1) {
            let n = ids[r].len();
            let m = if closed { n } else { n - 1 };
            for c in 0..m {
                let d = (c + 1) % n;
                let q = |i: usize, j: usize| uv(j as f32 / m as f32, i as f32 / (ids.len() - 1) as f32);
                self.quad([ids[r][c], ids[r][d], ids[r + 1][d], ids[r + 1][c]], [q(r, c), q(r, c + 1), q(r + 1, c + 1), q(r + 1, c)], mat);
            }
        }
    }
    /// A sheet or tube of `rows` x `cols` new vertices; `at(u, v)` with both 0..1 (`u` across, `v` up).
    /// Returns the numbers of its vertices, row by row.
    pub fn sheet(&mut self, cols: usize, rows: usize, closed: bool, mat: u16, uv: impl Fn(f32, f32) -> Vec2, mut at: impl FnMut(f32, f32) -> Vert) -> Vec<Vec<u32>> {
        let ids: Vec<Vec<u32>> = (0..rows)
            .map(|r| {
                let v = r as f32 / (rows - 1) as f32;
                (0..cols).map(|c| self.vert(at(c as f32 / if closed { cols } else { cols - 1 } as f32, v))).collect()
            })
            .collect();
        self.net(&ids, closed, mat, uv);
        ids
    }
    /// A thin tube that lies on something, `u` 0 .. 0.5 is its outside; a light one is only that side.
    pub fn strip(&mut self, light: bool, cols: usize, rows: [usize; 2], mat: u16, uv: impl Fn(f32, f32) -> Vec2, mut at: impl FnMut(f32, f32) -> Vert) {
        if light {
            self.sheet(3, rows[1], false, mat, |u, v| uv(u * 0.5, v), |u, v| at(u * 0.5, v));
        } else {
            self.sheet(cols, rows[0], true, mat, uv, at);
        }
    }
    /// Close a ring of vertices with a point in the middle. `up`: the ring runs counter-clockwise seen
    /// from outside.
    pub fn cap(&mut self, ring: &[u32], up: bool, mat: u16, uv: Vec2, bulge: Vec3) -> u32 {
        let n = ring.len() as f32;
        let mut v = self.verts[ring[0] as usize];
        v.p = ring.iter().map(|i| self.verts[*i as usize].p).sum::<Vec3>() / n + bulge;
        v.n = Vec3::ZERO;
        let mid = self.vert(v);
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (a, b) = if up { (a, b) } else { (b, a) };
            self.faces.push(Face { v: [a, b, mid, mid], uv: [uv; 4], mat });
        }
        mid
    }
    /// Another shape next to this one; returns the number of its first vertex.
    pub fn add(&mut self, o: &Shape) -> u32 {
        let first = self.verts.len() as u32;
        self.verts.extend_from_slice(&o.verts);
        self.faces.extend(o.faces.iter().map(|f| Face { v: f.v.map(|i| i + first), ..*f }));
        first
    }
    /// The other side: x becomes -x, bones change sides.
    pub fn mirrored(&self, other: impl Fn(u16) -> u16) -> Shape {
        let m = vec3(-1.0, 1.0, 1.0);
        Shape {
            verts: self.verts.iter().map(|v| Vert { p: v.p * m, n: v.n * m, skin: Skin(v.skin.0.map(|(b, w)| (other(b), w))), look: v.look }).collect(),
            faces: self
                .faces
                .iter()
                .map(|f| {
                    if f.v[2] == f.v[3] {
                        Face { v: [f.v[1], f.v[0], f.v[2], f.v[2]], uv: [f.uv[1], f.uv[0], f.uv[2], f.uv[2]], mat: f.mat }
                    } else {
                        Face { v: [f.v[1], f.v[0], f.v[3], f.v[2]], uv: [f.uv[1], f.uv[0], f.uv[3], f.uv[2]], mat: f.mat }
                    }
                })
                .collect(),
        }
    }
    pub fn flip(&mut self) {
        for f in &mut self.faces {
            if f.v[2] == f.v[3] {
                f.v = [f.v[1], f.v[0], f.v[2], f.v[2]];
                f.uv = [f.uv[1], f.uv[0], f.uv[2], f.uv[2]];
            } else {
                f.v.reverse();
                f.uv.reverse();
            }
        }
    }
    /// Remove vertices that no face uses. Returns old number -> new number (`u32::MAX` = gone).
    pub fn tidy(&mut self) -> Vec<u32> {
        let mut map = vec![u32::MAX; self.verts.len()];
        for f in &self.faces {
            f.v.iter().for_each(|v| map[*v as usize] = 0);
        }
        let mut n = 0;
        for m in map.iter_mut().filter(|m| **m == 0) {
            *m = n;
            n += 1;
        }
        let mut i = 0;
        self.verts.retain(|_| {
            i += 1;
            map[i - 1] != u32::MAX
        });
        for f in &mut self.faces {
            f.v = f.v.map(|v| map[v as usize]);
        }
        map
    }
    /// Smooth normals of the vertices, for thickness and offsets.
    pub fn normals(&self) -> Vec<Vec3> {
        let mut n = vec![Vec3::ZERO; self.verts.len()];
        let p = |i: u32| self.verts[i as usize].p;
        for f in &self.faces {
            let a = (p(f.v[2]) - p(f.v[0])).cross(p(f.v[3]) - p(f.v[1]));
            let a = if f.v[2] == f.v[3] { (p(f.v[1]) - p(f.v[0])).cross(p(f.v[2]) - p(f.v[0])) } else { a };
            for (k, v) in f.v.iter().enumerate() {
                if k < 3 || f.v[3] != f.v[2] {
                    n[*v as usize] += a;
                }
            }
        }
        n.iter().map(|n| n.normalize_or(Vec3::Z)).collect()
    }
    /// Give a surface a second side: a shell `by(vertex)` metres inside, joined at the open edges.
    pub fn thicken(&mut self, inner_mat: Option<u16>, by: impl Fn(&Vert) -> f32) {
        let n = self.normals();
        let k = self.verts.len() as u32;
        let old = self.faces.clone();
        for i in 0..k as usize {
            let v = self.verts[i];
            self.verts.push(Vert { p: v.p - n[i] * by(&v), ..v });
        }
        let mut open: IndexMap<(u32, u32), (Vec2, Vec2, u16)> = IndexMap::new();
        for f in &old {
            let m = if f.v[2] == f.v[3] { 3 } else { 4 };
            for i in 0..m {
                let j = (i + 1) % m;
                if open.swap_remove(&(f.v[j], f.v[i])).is_none() {
                    open.insert((f.v[i], f.v[j]), (f.uv[i], f.uv[j], f.mat));
                }
            }
            let mut g = *f;
            g.v = f.v.map(|v| v + k);
            g.mat = inner_mat.unwrap_or(f.mat);
            if m == 3 {
                g.v = [g.v[1], g.v[0], g.v[2], g.v[2]];
                g.uv = [g.uv[1], g.uv[0], g.uv[2], g.uv[2]];
            } else {
                g.v.reverse();
                g.uv.reverse();
            }
            self.faces.push(g);
        }
        for ((a, b), (ua, ub, mat)) in open {
            self.faces.push(Face { v: [b, a, a + k, b + k], uv: [ub, ua, ua, ub], mat });
        }
        self.tidy();
    }
    pub fn all(&mut self, f: impl Fn(&mut Vert)) -> &mut Self {
        self.verts.iter_mut().for_each(f);
        self
    }

    /// The finished mesh. `bones`: names by number. `slots`: material numbers in use, in order.
    pub fn build(&self, bones: &[String]) -> (Mesh, Vec<u16>) {
        let mut slots: Vec<u16> = self.faces.iter().map(|f| f.mat).collect();
        slots.sort_unstable();
        slots.dedup();
        let faces: Vec<&[u32]> = self.faces.iter().map(|f| if f.v[2] == f.v[3] { &f.v[..3] } else { &f.v[..] }).collect();
        let mut m = Mesh::from_polygons(self.verts.iter().map(|v| v.p).collect(), &faces, &[]).expect("all vertices exist");
        m.set_smooth(true);
        m.face_material = self.faces.iter().map(|f| slots.binary_search(&f.mat).unwrap() as u32).collect();
        m.uv_maps = vec![UvMap { name: "UVMap".into(), data: self.faces.iter().flat_map(|f| f.uv.into_iter().take(if f.v[2] == f.v[3] { 3 } else { 4 })).collect() }];
        m.colors = vec![ColorAttribute { name: "Look".into(), domain: Domain::Point, data: self.verts.iter().map(|v| v.look).collect() }];
        // only the bones that hold something
        let mut used = vec![false; bones.len()];
        self.verts.iter().flat_map(|v| v.skin.0).filter(|w| w.1 > 0.0).for_each(|w| used[w.0 as usize] = true);
        let mut group = vec![0u32; bones.len()];
        for (i, _) in used.iter().enumerate().filter(|u| *u.1) {
            group[i] = m.vertex_groups.len() as u32;
            m.vertex_groups.push(bones[i].clone());
        }
        let mut offsets = Vec::with_capacity(self.verts.len() + 1);
        let mut weights = Vec::with_capacity(self.verts.len() * 2);
        offsets.push(0);
        for v in &self.verts {
            weights.extend(v.skin.0.iter().filter(|w| w.1 > 0.0).map(|w| VertWeight { group: group[w.0 as usize], weight: w.1 }));
            offsets.push(weights.len() as u32);
        }
        m.deform = Deform { offsets: offsets.into(), weights: weights.into() };
        if self.verts.iter().any(|v| v.n != Vec3::ZERO) {
            let real = m.vert_normals();
            m.corner_normals = m.corner_verts.iter().map(|v| { let n = self.verts[*v as usize].n; if n == Vec3::ZERO { real[*v as usize] } else { n } }).collect();
        }
        (m, slots)
    }
}

/// Rows of numbers over a growing first column, with a smooth curve through them that never
/// overshoots.
#[derive(Clone, Debug)]
pub struct Table<const N: usize> {
    x: Vec<f32>,
    y: Vec<[f32; N]>,
    slope: Vec<[f32; N]>,
}
impl<const N: usize> Table<N> {
    pub fn new(mut rows: Vec<(f32, [f32; N])>) -> Self {
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-7);
        let n = rows.len();
        let x: Vec<f32> = rows.iter().map(|r| r.0).collect();
        let y: Vec<[f32; N]> = rows.iter().map(|r| r.1).collect();
        let d = |i: usize, k: usize| (y[i + 1][k] - y[i][k]) / (x[i + 1] - x[i]);
        let slope = (0..n)
            .map(|i| {
                std::array::from_fn(|k| {
                    if n < 2 {
                        return 0.0;
                    }
                    if i == 0 {
                        return d(0, k);
                    }
                    if i == n - 1 {
                        return d(n - 2, k);
                    }
                    let (a, b) = (d(i - 1, k), d(i, k));
                    if a * b <= 0.0 {
                        return 0.0;
                    }
                    let (ha, hb) = (x[i] - x[i - 1], x[i + 1] - x[i]);
                    let (wa, wb) = (2.0 * hb + ha, hb + 2.0 * ha);
                    (wa + wb) / (wa / a + wb / b)
                })
            })
            .collect();
        Table { x, y, slope }
    }
    pub fn at(&self, x: f32) -> [f32; N] {
        let n = self.x.len();
        if n == 1 || x <= self.x[0] {
            return self.y[0];
        }
        if x >= self.x[n - 1] {
            return self.y[n - 1];
        }
        let i = self.x.partition_point(|v| *v <= x) - 1;
        let h = self.x[i + 1] - self.x[i];
        let t = (x - self.x[i]) / h;
        let (t2, t3) = (t * t, t * t * t);
        std::array::from_fn(|k| (2.0 * t3 - 3.0 * t2 + 1.0) * self.y[i][k] + (t3 - 2.0 * t2 + t) * h * self.slope[i][k] + (3.0 * t2 - 2.0 * t3) * self.y[i + 1][k] + (t3 - t2) * h * self.slope[i + 1][k])
    }
    /// The same table with every row changed.
    pub fn map(&self, f: impl Fn(f32, [f32; N]) -> (f32, [f32; N])) -> Self {
        Table::new(self.x.iter().zip(&self.y).map(|(x, y)| f(*x, *y)).collect())
    }
}

/// A smooth curve through points, evenly walked.
#[derive(Clone, Debug)]
pub struct Path {
    pts: Vec<Vec3>,
    len: Vec<f32>,
}
impl Path {
    /// Through all control points (centripetal enough for hair and hems).
    pub fn new(control: &[Vec3]) -> Path {
        let n = control.len();
        let g = |i: i32| {
            if i < 0 {
                control[0] * 2.0 - control[1.min(n - 1)]
            } else if i as usize >= n {
                control[n - 1] * 2.0 - control[n.saturating_sub(2)]
            } else {
                control[i as usize]
            }
        };
        let mut pts = vec![control[0]];
        for i in 0..n as i32 - 1 {
            let (p0, p1, p2, p3) = (g(i - 1), g(i), g(i + 1), g(i + 2));
            for s in 1..=10 {
                let t = s as f32 / 10.0;
                let (t2, t3) = (t * t, t * t * t);
                pts.push(0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3));
            }
        }
        Self::line(pts)
    }
    /// Straight pieces between the points.
    pub fn line(pts: Vec<Vec3>) -> Path {
        let mut len = vec![0.0];
        for w in pts.windows(2) {
            len.push(len.last().unwrap() + (w[1] - w[0]).length());
        }
        Path { pts, len }
    }
    pub fn length(&self) -> f32 {
        *self.len.last().unwrap()
    }
    /// 0..1
    pub fn at(&self, t: f32) -> Vec3 {
        let d = t.clamp(0.0, 1.0) * self.length();
        let i = self.len.partition_point(|l| *l <= d).clamp(1, self.pts.len().max(2) - 1) - 1;
        if self.pts.len() < 2 {
            return self.pts[0];
        }
        let h = self.len[i + 1] - self.len[i];
        self.pts[i].lerp(self.pts[i + 1], if h > 0.0 { (d - self.len[i]) / h } else { 0.0 })
    }
    pub fn dir(&self, t: f32) -> Vec3 {
        let e = 0.02;
        (self.at(t + e) - self.at(t - e)).normalize_or(Vec3::NEG_Z)
    }
}

/// sign(v) * |v|^p
pub fn spow(v: f32, p: f32) -> f32 {
    v.signum() * v.abs().powf(p)
}
pub fn bell(x: f32) -> f32 {
    (-x * x).exp()
}
/// Smooth 0..1 between two borders, straight in the middle.
pub fn ramp(a: f32, b: f32, x: f32) -> f32 {
    smoothstep(a, b, x)
}
/// Angle in -PI..PI
pub fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}
/// Cheap smooth noise in -1..1, periodic nowhere.
pub fn noise(p: Vec3, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let h = |x: i32, y: i32, z: i32| {
        let mut n = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ z.wrapping_mul(2_147_483_647u32 as i32 ^ 0x5bd1_e995)).wrapping_add(seed as i32) as u32;
        n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        n ^= n >> 16;
        n as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let r = |z: i32| l(l(h(x, y, z), h(x + 1, y, z), u.x), l(h(x, y + 1, z), h(x + 1, y + 1, z), u.x), u.y);
    l(r(z), r(z + 1), u.z)
}

/// A round tube along a path; `radius(v)` gives half-width (sideways) and half-thickness.
pub struct Tube<'a> {
    pub path: &'a Path,
    /// direction of the half-thickness, made square to the path
    pub up: &'a dyn Fn(f32) -> Vec3,
    pub cols: usize,
    pub rows: usize,
    pub mat: u16,
}
impl Tube<'_> {
    pub fn add(&self, s: &mut Shape, radius: impl Fn(f32) -> Vec2, skin: impl Fn(f32) -> Skin) -> Vec<Vec<u32>> {
        let ids = s.sheet(self.cols, self.rows, true, self.mat, |u, v| vec2(u, v), |u, v| {
            let (p, d) = (self.path.at(v), self.path.dir(v));
            let up = (self.up)(v);
            let up = (up - d * up.dot(d)).normalize_or(d.any_orthonormal_vector());
            let side = up.cross(d);
            let a = u * TAU;
            let r = radius(v);
            Vert::new(p + side * a.cos() * r.x + up * a.sin() * r.y, skin(v))
        });
        s.cap(&ids[0], false, self.mat, vec2(0.5, 0.0), Vec3::ZERO);
        s.cap(ids.last().unwrap(), true, self.mat, vec2(0.5, 1.0), Vec3::ZERO);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tables_pass_through_their_rows_without_overshoot() {
        let t = Table::new(vec![(0.0, [0.0]), (1.0, [1.0]), (2.0, [1.0]), (4.0, [0.2])]);
        assert_eq!((t.at(1.0)[0], t.at(9.0)[0]), (1.0, 0.2));
        for i in 0..=400 {
            let v = t.at(i as f32 * 0.01)[0];
            assert!((0.0..=1.0001).contains(&v));
        }
    }
    #[test]
    fn weights_stay_normalised() {
        let s = Skin::along(&[3, 5, 9], 0.95, 0.2);
        assert!((s.0.iter().map(|w| w.1).sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(s.0[0].0, 3);
        assert_eq!(Skin::along(&[3, 5, 9], 2.5, 0.2), Skin::one(9));
        assert!((Skin::along(&[3, 5, 9], 1.0, 0.2).0[0].1 - 0.5).abs() < 1e-5);
    }
    #[test]
    fn a_tube_is_closed_and_looks_outwards() {
        let mut s = Shape::default();
        let p = Path::new(&[Vec3::ZERO, vec3(0.0, 0.0, 1.0), vec3(0.3, 0.0, 2.0)]);
        Tube { path: &p, up: &|_| Vec3::NEG_Y, cols: 8, rows: 9, mat: 0 }.add(&mut s, |_| vec2(0.2, 0.1), |_| Skin::one(0));
        let (m, _) = s.build(&["B".into()]);
        m.validate().unwrap();
        let volume: f32 = (0..m.face_count()).map(|f| m.face_normal_raw(f).dot(m.face_center(f)) / 6.0).sum();
        assert!(volume > 0.1 && volume < 0.14, "{volume}");
        let mut sheet = Shape::default();
        sheet.sheet(5, 5, false, 0, |u, v| vec2(u, v), |u, v| Vert::new(vec3(u, 0.0, v), Skin::one(0)));
        assert!(sheet.normals()[7].y < -0.99, "faces look to the front");
        sheet.thicken(None, |_| 0.1);
        let (m, _) = sheet.build(&["B".into()]);
        m.validate().unwrap();
        let volume: f32 = (0..m.face_count()).map(|f| m.face_normal_raw(f).dot(m.face_center(f)) / 6.0).sum();
        assert!((volume - 0.1).abs() < 0.02, "{volume}");
    }
}
