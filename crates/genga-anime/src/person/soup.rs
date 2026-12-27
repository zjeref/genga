use genga_core::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub v: [u32; 3],
    pub uv: [Vec2; 3],
    pub mat: u32,
}
/// A mesh of triangles that is easy to cut: places, weights of bones, and faces with their own UVs.
#[derive(Clone, Debug, Default)]
pub struct Soup {
    pub p: Vec<Vec3>,
    /// vertex groups and weights
    pub w: Vec<Vec<VertWeight>>,
    pub f: Vec<Tri>,
    pub groups: Vec<String>,
}
fn between(a: &[VertWeight], b: &[VertWeight], t: f32) -> Vec<VertWeight> {
    let mut o: Vec<VertWeight> = a.iter().map(|w| VertWeight { weight: w.weight * (1.0 - t), ..*w }).collect();
    for w in b {
        match o.iter_mut().find(|x| x.group == w.group) {
            Some(x) => x.weight += w.weight * t,
            None => o.push(VertWeight { weight: w.weight * t, ..*w }),
        }
    }
    o.retain(|w| w.weight > 1e-4);
    o
}
fn key(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

impl Soup {
    /// `to`: from the space of the mesh to metres in the world.
    pub fn new(m: &Mesh, to: Affine3A) -> Soup {
        let (tris, of) = m.triangulate();
        let uv = m.uv_maps.get(m.active_uv);
        let flip = to.matrix3.determinant() < 0.0;
        let f = tris.iter().zip(&of).map(|(t, f)| {
            let t = if flip { [t[0], t[2], t[1]] } else { *t };
            Tri { v: t.map(|c| m.corner_verts[c as usize]), uv: t.map(|c| uv.map_or(Vec2::ZERO, |u| u.data[c as usize])), mat: m.material_of(*f as usize) }
        });
        Soup { p: m.positions.iter().map(|p| to.transform_point3(*p)).collect(), w: m.deform.to_rows(m.vert_count()), f: f.collect(), groups: m.vertex_groups.clone() }
    }
    pub fn vert(&mut self, p: Vec3, w: Vec<VertWeight>) -> u32 {
        self.p.push(p);
        self.w.push(w);
        self.p.len() as u32 - 1
    }
    /// The number of a vertex group, a new one when it is not there.
    pub fn group(&mut self, name: &str) -> u32 {
        self.groups.iter().position(|g| g == name).unwrap_or_else(|| { self.groups.push(name.into()); self.groups.len() - 1 }) as u32
    }
    pub fn normals(&self) -> Vec<Vec3> {
        let mut n = vec![Vec3::ZERO; self.p.len()];
        for f in &self.f {
            let p = f.v.map(|v| self.p[v as usize]);
            for k in 0..3 {
                let (a, b) = (p[(k + 1) % 3] - p[k], p[(k + 2) % 3] - p[k]);
                n[f.v[k] as usize] += a.cross(b).normalize_or_zero() * a.angle_between(b).max(0.0);
            }
        }
        n.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        n
    }
    /// Cut edges: `at` gives where along the edge (from the smaller number) and the new place.
    pub fn split(&mut self, cuts: &HashMap<[u32; 2], (f32, Vec3)>) -> HashMap<[u32; 2], u32> {
        let mut order: Vec<_> = cuts.iter().collect();
        order.sort_unstable_by_key(|c| *c.0);
        let new: HashMap<[u32; 2], u32> = order.into_iter().map(|(e, (t, p))| (*e, { let w = between(&self.w[e[0] as usize], &self.w[e[1] as usize], *t); self.vert(*p, w) })).collect();
        let mut out = Vec::with_capacity(self.f.len() + new.len() * 2);
        for f in &self.f {
            // the corner after every cut edge
            let mid: [Option<(u32, Vec2)>; 3] = std::array::from_fn(|k| {
                let (a, b) = (f.v[k], f.v[(k + 1) % 3]);
                let e = key(a, b);
                new.get(&e).map(|v| { let t = cuts[&e].0; let t = if a == e[0] { t } else { 1.0 - t }; (*v, f.uv[k].lerp(f.uv[(k + 1) % 3], t)) })
            });
            let c = |k: usize| (f.v[k % 3], f.uv[k % 3]);
            let mut tri = |a: (u32, Vec2), b: (u32, Vec2), d: (u32, Vec2)| out.push(Tri { v: [a.0, b.0, d.0], uv: [a.1, b.1, d.1], mat: f.mat });
            match mid.iter().flatten().count() {
                0 => tri(c(0), c(1), c(2)),
                1 => {
                    let k = mid.iter().position(|m| m.is_some()).unwrap();
                    let m = mid[k].unwrap();
                    tri(c(k), m, c(k + 2));
                    tri(m, c(k + 1), c(k + 2));
                }
                2 => {
                    // the corner between both cuts, then the rest along its shorter diagonal
                    let k = (0..3).find(|k| mid[*k].is_none()).unwrap();
                    let (a, b) = (mid[(k + 1) % 3].unwrap(), mid[(k + 2) % 3].unwrap());
                    tri(a, c(k + 2), b);
                    let at = |v: u32| self.p[v as usize];
                    if at(c(k).0).distance(at(a.0)) < at(c(k + 1).0).distance(at(b.0)) {
                        tri(c(k), c(k + 1), a);
                        tri(c(k), a, b);
                    } else {
                        tri(c(k), c(k + 1), b);
                        tri(c(k + 1), a, b);
                    }
                }
                _ => {
                    let m = mid.map(|m| m.unwrap());
                    (0..3).for_each(|k| tri(c(k), m[k], m[(k + 2) % 3]));
                    tri(m[0], m[1], m[2]);
                }
            }
        }
        self.f = out;
        new
    }
    /// Smaller faces where `size` (longest edge at a place, None = leave it) asks for them, rounder on the way.
    pub fn refine(&mut self, size: impl Fn(Vec3) -> Option<f32>) {
        for _ in 0..7 {
            let n = self.normals();
            let mut cuts = HashMap::new();
            for f in &self.f {
                for k in 0..3 {
                    let e = key(f.v[k], f.v[(k + 1) % 3]);
                    let (a, b) = (self.p[e[0] as usize], self.p[e[1] as usize]);
                    let Some(s) = size((a + b) * 0.5) else { continue };
                    if a.distance(b) > s * 1.35 {
                        let (na, nb) = (n[e[0] as usize], n[e[1] as usize]);
                        let mid = (a + b) * 0.5;
                        // where the surface would be if it were round
                        let bulge = (na * (a - mid).dot(na) + nb * (b - mid).dot(nb)) * 0.5;
                        cuts.insert(e, (0.5, if na.dot(nb) > 0.6 { mid + bulge * 0.75 } else { mid }));
                    }
                }
            }
            if cuts.is_empty() {
                break;
            }
            self.split(&cuts);
        }
    }
    /// Cut all faces that `inside` lets through along the line where `f` is 0. Vertices near the line move onto
    /// it. True = the vertex lies on it.
    pub fn cut(&mut self, inside: impl Fn(Vec3) -> bool, f: impl Fn(Vec3) -> f32, fixed: &[u32]) -> Vec<bool> {
        let near: Vec<bool> = self.p.iter().map(|p| inside(*p)).collect();
        let mut val: Vec<f32> = self.p.iter().zip(&near).map(|(p, n)| if *n { f(*p) } else { 0.0 }).collect();
        let mut on = vec![false; self.p.len()];
        fixed.iter().for_each(|v| { on[*v as usize] = true; val[*v as usize] = 0.0 });
        let cross = |a: Vec3, b: Vec3, fa: f32| {
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..14 {
                let t = (lo + hi) * 0.5;
                if (f(a.lerp(b, t)) > 0.0) == (fa > 0.0) { lo = t } else { hi = t }
            }
            (lo + hi) * 0.5
        };
        let mut edges: Vec<[u32; 2]> = self.f.iter().flat_map(|t| (0..3).map(|k| key(t.v[k], t.v[(k + 1) % 3]))).filter(|e| e.iter().all(|v| near[*v as usize])).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut best: HashMap<u32, (f32, Vec3)> = HashMap::new();
        for [a, b] in &edges {
            let (i, j) = (*a as usize, *b as usize);
            if val[i] * val[j] >= 0.0 {
                continue;
            }
            let t = cross(self.p[i], self.p[j], val[i]);
            let to = self.p[i].lerp(self.p[j], t);
            for (v, t) in [(*a, t), (*b, 1.0 - t)] {
                if t < 0.28 && best.get(&v).is_none_or(|x| x.0 > to.distance(self.p[v as usize])) {
                    best.insert(v, (to.distance(self.p[v as usize]), to));
                }
            }
        }
        for (v, (_, to)) in best {
            (self.p[v as usize], val[v as usize], on[v as usize]) = (to, 0.0, true);
        }
        let mut cuts = HashMap::new();
        for e in edges {
            let [i, j] = e.map(|v| v as usize);
            if val[i] * val[j] < 0.0 {
                let t = cross(self.p[i], self.p[j], val[i]);
                cuts.insert(e, (t, self.p[i].lerp(self.p[j], t)));
            }
        }
        let new = self.split(&cuts);
        on.resize(self.p.len(), false);
        new.values().for_each(|v| on[*v as usize] = true);
        on
    }
    /// A vertex exactly at a place (x, z) of the front: the one that is there already, or a new one in the face.
    pub fn pin(&mut self, at: Vec2, front: impl Fn(Vec3) -> bool) -> Option<u32> {
        let flat = |p: Vec3| vec2(p.x, p.z);
        let mut found: Option<(usize, [f32; 3], f32)> = None;
        for (i, f) in self.f.iter().enumerate() {
            let p = f.v.map(|v| self.p[v as usize]);
            if !p.iter().all(|p| front(*p)) {
                continue;
            }
            let q = p.map(flat);
            let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
            if area.abs() < 1e-14 {
                continue;
            }
            let k = [(q[1] - at).perp_dot(q[2] - at), (q[2] - at).perp_dot(q[0] - at), (q[0] - at).perp_dot(q[1] - at)].map(|v| v / area);
            let y = (0..3).map(|i| k[i] * p[i].y).sum::<f32>();
            if k.iter().all(|v| *v > -1e-4) && found.is_none_or(|f| y < f.2) {
                found = Some((i, k, y));
            }
        }
        let (i, k, y) = found?;
        let f = self.f[i];
        let to = vec3(at.x, y, at.y);
        let top = (0..3).max_by(|a, b| k[*a].total_cmp(&k[*b]))?;
        if k[top] > 0.6 {
            self.p[f.v[top] as usize] = to;
            return Some(f.v[top]);
        }
        let w = self.w[f.v[top] as usize].clone();
        let v = self.vert(to, w);
        let uv = f.uv[0] * k[0] + f.uv[1] * k[1] + f.uv[2] * k[2];
        for e in 0..3 {
            let n = (e + 1) % 3;
            let t = Tri { v: [f.v[e], f.v[n], v], uv: [f.uv[e], f.uv[n], uv], mat: f.mat };
            if e == 0 { self.f[i] = t } else { self.f.push(t) }
        }
        Some(v)
    }
    /// Throw away vertices without a face. Gives for every old vertex its new number.
    pub fn tidy(&mut self) -> Vec<u32> {
        let mut to = vec![u32::MAX; self.p.len()];
        self.f.iter().flat_map(|f| f.v).for_each(|v| to[v as usize] = 0);
        let mut n = 0;
        to.iter_mut().filter(|t| **t == 0).for_each(|t| { *t = n; n += 1 });
        let mut k = to.iter();
        self.p.retain(|_| *k.next().unwrap() != u32::MAX);
        let mut k = to.iter();
        self.w.retain(|_| *k.next().unwrap() != u32::MAX);
        self.f.iter_mut().for_each(|f| f.v = f.v.map(|v| to[v as usize]));
        to
    }
    /// Hard parts that have lost all their faces: their groups `stiff.*` go, for asset.rig looks for each of them.
    pub(super) fn forget(&mut self) {
        let has = |v: u32, g: usize| self.w[v as usize].iter().any(|w| w.group as usize == g && w.weight > 0.5);
        let keep: Vec<bool> = self.groups.iter().enumerate().map(|(g, n)| !n.starts_with("stiff.") || self.f.iter().any(|f| f.v.iter().all(|v| has(*v, g)))).collect();
        let to = |g: u32| keep[..g as usize].iter().filter(|k| **k).count() as u32;
        self.w.iter_mut().for_each(|row| {
            row.retain(|w| keep[w.group as usize]);
            row.iter_mut().for_each(|w| w.group = to(w.group));
        });
        let mut k = keep.iter();
        self.groups.retain(|_| *k.next().unwrap());
    }
    /// Back to a mesh without loose vertices; `to`: from the world to its space.
    pub fn mesh(&self, to: Affine3A) -> Result<Mesh> {
        let mut used = self.clone();
        used.tidy();
        used.raw(to)
    }
    fn raw(&self, to: Affine3A) -> Result<Mesh> {
        let flip = to.matrix3.determinant() < 0.0;
        let turn = |k: usize| if flip { (3 - k) % 3 } else { k };
        let faces: Vec<[u32; 3]> = self.f.iter().map(|f| std::array::from_fn(|k| f.v[turn(k)])).collect();
        let mut m = Mesh::from_polygons(self.p.iter().map(|p| to.transform_point3(*p)).collect(), &faces, &[])?;
        // in the folds between hair and skin a common normal would point into the wall and turn it black
        m.set_smooth_by_angle(1.3);
        m.face_material = self.f.iter().map(|f| f.mat).collect();
        m.uv_maps = vec![UvMap { name: "UVMap".into(), data: self.f.iter().flat_map(|f| (0..3).map(|k| f.uv[turn(k)]).collect::<Vec<_>>()).collect() }];
        m.vertex_groups = self.groups.clone();
        m.deform = Deform::from_rows(&self.w);
        Ok(m)
    }
}
