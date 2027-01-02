//! Nearest-point, ray and radius queries on a mesh.

use genga_core::*;

/// Fast spatial queries in the mesh's own space. Build once per mesh, keep it.
pub struct MeshBvh {
    nodes: Vec<Node>,
    tris: Vec<Tri>,
}
#[derive(Clone, Copy)]
struct Node {
    b: Aabb,
    /// leaf: first triangle; inner: index of the right child (the left one follows directly)
    at: u32,
    /// 0 = inner node
    count: u32,
}
#[derive(Clone, Copy)]
struct Tri {
    p: [Vec3; 3],
    face: u32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceHit {
    pub position: Vec3,
    /// geometric normal of the triangle
    pub normal: Vec3,
    pub face: u32,
    pub distance: f32,
}

impl MeshBvh {
    pub fn new(m: &Mesh) -> MeshBvh {
        let (t, face) = m.triangulate();
        let mut tris: Vec<Tri> = t.iter().zip(&face).map(|(t, f)| Tri { p: t.map(|c| m.positions[m.corner_verts[c as usize] as usize]), face: *f }).collect();
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        if !tris.is_empty() {
            build(&mut nodes, &mut tris, 0);
        }
        MeshBvh { nodes, tris }
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
    pub fn bounds(&self) -> Aabb {
        self.nodes.first().map_or(Aabb::EMPTY, |n| n.b)
    }

    /// First hit along `dir` (any length; distances are in units of `dir`), within `max`.
    pub fn ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<SurfaceHit> {
        let inv = dir.map(|d| if d.abs() < 1e-20 { 1e20f32.copysign(d) } else { 1.0 / d });
        let enter = |b: &Aabb, limit: f32| {
            let (a, c) = ((b.min - origin) * inv, (b.max - origin) * inv);
            let (n, f) = (a.min(c).max_element().max(0.0), a.max(c).min_element().min(limit));
            if n <= f { n } else { f32::INFINITY }
        };
        let mut best: Option<(f32, &Tri)> = None;
        let mut limit = max;
        self.walk(max, |n, limit| enter(&n.b, limit), |t| {
            let (e1, e2) = (t.p[1] - t.p[0], t.p[2] - t.p[0]);
            let pv = dir.cross(e2);
            let det = e1.dot(pv);
            if det == 0.0 {
                return limit;
            }
            let (id, tv) = (1.0 / det, origin - t.p[0]);
            let u = tv.dot(pv) * id;
            let q = tv.cross(e1);
            let (v, d) = (dir.dot(q) * id, e2.dot(q) * id);
            if u >= -1e-6 && v >= -1e-6 && u + v <= 1.0 + 1e-6 && d >= 0.0 && d <= limit {
                limit = d;
                best = Some((d, t));
            }
            limit
        });
        best.map(|(d, t)| SurfaceHit { position: origin + dir * d, normal: normal(t), face: t.face, distance: d })
    }
    /// Closest surface point within `max`.
    pub fn nearest(&self, p: Vec3, max: f32) -> Option<SurfaceHit> {
        let mut best: Option<(Vec3, &Tri)> = None;
        let mut limit = if max.is_finite() { max * max } else { f32::INFINITY };
        self.walk(limit, |n, _| (p - p.clamp(n.b.min, n.b.max)).length_squared(), |t| {
            let q = closest_on_triangle(p, t.p);
            let d = (q - p).length_squared();
            if d <= limit {
                limit = d;
                best = Some((q, t));
            }
            limit
        });
        best.map(|(q, t)| SurfaceHit { position: q, normal: normal(t), face: t.face, distance: q.distance(p) })
    }
    /// Is the point inside a closed mesh?
    pub fn contains(&self, p: Vec3) -> bool {
        // three skewed directions vote, so a ray through an edge does not decide alone
        let dirs = [vec3(0.577, 0.211, 0.789), vec3(-0.337, 0.853, 0.398), vec3(0.129, -0.473, -0.872)];
        dirs.iter().filter(|d| {
            let (mut o, mut n) = (p, 0);
            while let Some(h) = self.ray(o, **d, f32::INFINITY) {
                n += 1;
                o = h.position + **d * (1e-5 + h.position.abs().max_element() * 1e-6);
                if n > 10_000 { break; }
            }
            n % 2 == 1
        }).count() >= 2
    }
    /// Call `f(face)` for every triangle's face that comes within `radius` of `center` (a face may
    /// be reported more than once).
    pub fn within(&self, center: Vec3, radius: f32, mut f: impl FnMut(u32)) {
        let limit = radius * radius;
        self.walk(limit, |n, _| (center - center.clamp(n.b.min, n.b.max)).length_squared(), |t| {
            if (closest_on_triangle(center, t.p) - center).length_squared() <= limit {
                f(t.face);
            }
            limit
        });
    }

    /// Visit nodes nearest first while `cost(node, limit) <= limit`; `leaf` returns the new limit.
    fn walk<'a>(&'a self, mut limit: f32, cost: impl Fn(&Node, f32) -> f32, mut leaf: impl FnMut(&'a Tri) -> f32) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![(cost(&self.nodes[0], limit), 0u32)];
        while let Some((c, i)) = stack.pop() {
            if c > limit || c.is_infinite() {
                continue;
            }
            let n = &self.nodes[i as usize];
            if n.count > 0 {
                for t in &self.tris[n.at as usize..(n.at + n.count) as usize] {
                    limit = leaf(t);
                }
                continue;
            }
            let (l, r) = (i + 1, n.at);
            let (cl, cr) = (cost(&self.nodes[l as usize], limit), cost(&self.nodes[r as usize], limit));
            if cl <= cr { stack.extend([(cr, r), (cl, l)]) } else { stack.extend([(cl, l), (cr, r)]) }
        }
    }
}
fn normal(t: &Tri) -> Vec3 {
    (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).normalize_or(Vec3::Z)
}

fn build(nodes: &mut Vec<Node>, tris: &mut [Tri], base: u32) {
    let b = tris.iter().fold(Aabb::EMPTY, |b, t| b.union(&Aabb::from_points(&t.p)));
    let me = nodes.len();
    nodes.push(Node { b, at: base, count: tris.len() as u32 });
    if tris.len() <= 4 {
        return;
    }
    let c = |t: &Tri| (t.p[0] + t.p[1] + t.p[2]) / 3.0;
    let cb = tris.iter().fold(Aabb::EMPTY, |mut b, t| { b.add(c(t)); b });
    let s = cb.size();
    let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
    // cut in the middle of space; fall back to the median when everything lands on one side
    let mid = cb.center()[axis];
    let mut m = 0;
    for j in 0..tris.len() {
        if c(&tris[j])[axis] < mid {
            tris.swap(j, m);
            m += 1;
        }
    }
    if m < tris.len() / 16 + 1 || m > tris.len() - tris.len() / 16 - 1 {
        m = tris.len() / 2;
        tris.select_nth_unstable_by(m, |a, b| c(a)[axis].total_cmp(&c(b)[axis]));
    }
    let (l, r) = tris.split_at_mut(m);
    build(nodes, l, base);
    let right = nodes.len() as u32;
    build(nodes, r, base + m as u32);
    nodes[me].at = right;
    nodes[me].count = 0;
}

/// Closest point to `p` on a triangle (Ericson, Real-Time Collision Detection).
pub fn closest_on_triangle(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let sum = va + vb + vc;
    if sum == 0.0 { a } else { a + ab * (vb / sum) + ac * (vc / sum) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queries_match_brute_force() {
        let m = Primitive::from_name("torus").unwrap().build();
        let b = MeshBvh::new(&m);
        let mut r = Rng::new(3);
        let mut hits = 0;
        for _ in 0..500 {
            let p = r.unit_vec3() * r.range(0.0, 2.5);
            let brute = b.tris.iter().map(|t| closest_on_triangle(p, t.p).distance(p)).fold(f32::INFINITY, f32::min);
            let n = b.nearest(p, f32::INFINITY).unwrap();
            assert!((n.distance - brute).abs() < 1e-5);
            assert!(b.nearest(p, brute * 0.9).is_none());
            let d = r.unit_vec3();
            if let Some(h) = b.ray(p, d, 100.0) {
                hits += 1;
                assert!(b.nearest(h.position, 1.0).unwrap().distance < 1e-4);
                assert!(b.ray(p, d, h.distance * 0.99).is_none());
            }
            // ring centre line is at radius 1, tube radius 0.25
            let tube = (vec2(vec2(p.x, p.y).length() - 1.0, p.z)).length();
            if (tube - 0.25).abs() > 0.02 {
                assert_eq!(b.contains(p), tube < 0.25, "{p}");
            }
        }
        assert!(hits > 50);
        let mut near = vec![];
        b.within(vec3(1.25, 0.0, 0.0), 0.05, |f| near.push(f));
        assert!(!near.is_empty() && near.len() < 40);
    }
}
