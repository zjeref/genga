//! Splitting one mesh into the parts a person would name: along creases that go inwards, where the
//! thickness jumps, and where the colour changes.

use crate::{bvh::MeshBvh, topo::*};
use genga_core::*;
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};

/// Points evenly over the surface.
pub fn scatter(m: &Mesh, count: usize) -> Vec<Vec3> {
    let (tris, _) = m.triangulate();
    let p = |c: u32| m.positions[m.corner_verts[c as usize] as usize];
    let mut sum = 0f64;
    let ends: Vec<f64> = tris.iter().map(|t| { let [a, b, c] = t.map(p); sum += ((b - a).cross(c - a).length() * 0.5) as f64; sum }).collect();
    if !(sum > 0.0) {
        return vec![];
    }
    let mut r = Rng::new(7);
    (0..count)
        .map(|i| {
            let at = (i as f64 + 0.5) / count as f64 * sum;
            let [a, b, c] = tris[ends.partition_point(|e| *e < at).min(tris.len() - 1)].map(p);
            let (u, v) = (r.f32().sqrt(), r.f32());
            a * (1.0 - u) + b * (u * (1.0 - v)) + c * (u * v)
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Parts {
    /// at most this many
    pub most: usize,
    /// no part smaller than this share of the surface
    pub least: f32,
    /// how different neighbours must be to stay apart: 0.2 many parts, 1 few
    pub apart: f32,
}
impl Default for Parts {
    fn default() -> Self {
        Parts { most: 16, least: 0.01, apart: 0.5 }
    }
}
/// A part: its faces and a name made from its place ("left_wheel_front").
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub faces: Vec<u32>,
}

/// `color` is one colour per face, where there is one. The front is -Y, so the left side is +X.
pub fn parts(m: &Mesh, o: &Parts, color: Option<&[Vec3]>) -> Vec<Part> {
    let nf = m.face_count();
    if nf == 0 {
        return vec![];
    }
    let t = Topo::new(m);
    let tree = MeshBvh::new(m);
    let normal = m.face_normals();
    let center: Vec<Vec3> = (0..nf).map(|f| m.face_center(f)).collect();
    let area: Vec<f32> = (0..nf).map(|f| (m.face_normal_raw(f).length() * 0.5).max(1e-20)).collect();
    let total: f32 = area.iter().sum();
    let size = m.bounds().size().length().max(1e-20);
    // neighbours, with the side they share
    let mut sides: Vec<(u32, u32, u32)> = vec![];
    for (e, c) in t.edge_corners().iter().enumerate() {
        for w in c.windows(2) {
            sides.push((t.face_of(w[0]), t.face_of(w[1]), e as u32));
        }
    }
    // how thick the body is behind each face, evened out over the neighbours
    let mut thick: Vec<f32> = (0..nf)
        .into_par_iter()
        .with_min_len(64)
        .map(|f| {
            let (n, p) = (-normal[f], center[f] - normal[f] * size * 1e-4);
            let (x, y) = n.any_orthonormal_pair();
            let mut d: Vec<f32> = (0..13)
                .filter_map(|i| {
                    let (r, a) = (0.6 * (i as f32 / 12.0).sqrt(), i as f32 * 2.399_963);
                    let dir = (n + x * (r * a.cos()) + y * (r * a.sin())).normalize();
                    tree.ray(p, dir, size).filter(|h| h.normal.dot(dir) > 0.0).map(|h| h.distance)
                })
                .collect();
            d.sort_by(f32::total_cmp);
            d.get(d.len() / 2).map_or(0.0, |d| (d / size).max(1e-4).ln())
        })
        .collect();
    let near = Rows::build(nf, sides.iter().flat_map(|s| [(s.0, s.1), (s.1, s.0)]));
    for _ in 0..4 {
        thick = (0..nf).into_par_iter().with_min_len(1024).map(|f| { let r = &near[f]; if thick[f] == 0.0 { r.iter().map(|g| thick[*g as usize]).sum::<f32>() / r.len().max(1) as f32 } else { (thick[f] * 2.0 + r.iter().map(|g| thick[*g as usize]).sum::<f32>()) / (r.len() + 2) as f32 } }).collect();
    }
    // regions that grow together, the most alike first
    struct Region {
        area: f32,
        thick: f32,
        color: Vec3,
        near: HashMap<u32, (f32, f32)>,
        version: u32,
    }
    let mut regions: Vec<Region> = (0..nf).map(|f| Region { area: area[f], thick: thick[f] * area[f], color: color.map_or(Vec3::ZERO, |c| c[f]) * area[f], near: HashMap::new(), version: 0 }).collect();
    for (a, b, e) in &sides {
        if a == b {
            continue;
        }
        let [v, w] = m.edges[*e as usize].map(|v| m.positions[v as usize]);
        let long = v.distance(w).max(1e-12);
        let (na, nb) = (normal[*a as usize], normal[*b as usize]);
        let bend = na.angle_between(nb);
        let inward = (center[*b as usize] - center[*a as usize]).dot(na) > 0.0;
        let cost = if !bend.is_finite() { 0.0 } else if inward { (bend / 0.8).min(2.0) } else { bend * 0.05 };
        for (x, y) in [(*a, *b), (*b, *a)] {
            let s = regions[x as usize].near.entry(y).or_insert((0.0, 0.0));
            (s.0, s.1) = (s.0 + long, s.1 + long * cost);
        }
    }
    let score = |a: &Region, b: &Region, s: &(f32, f32)| {
        let crease = s.1 / s.0;
        let step = (a.thick / a.area - b.thick / b.area).abs().min(2.0);
        let paint = (a.color / a.area).distance(b.color / b.area);
        // small scraps join first, whatever they look like
        let small = (a.area.min(b.area) / total / o.least.max(1e-4)).min(1.0);
        // a long border holds two regions together, a narrow neck does not
        let neck = (s.0 / a.area.min(b.area).sqrt()).clamp(0.2, 4.0).powf(-0.35);
        (crease * 0.8 + step * 0.35 + paint * 1.2) * small.powf(0.7) * neck
    };
    #[derive(PartialEq)]
    struct Next(f32, u32, u32, u32, u32);
    impl Eq for Next {}
    impl Ord for Next {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0).then((o.1, o.2).cmp(&(self.1, self.2)))
        }
    }
    impl PartialOrd for Next {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    let mut heap: BinaryHeap<Next> = regions.iter().enumerate().flat_map(|(i, r)| r.near.iter().filter(move |n| *n.0 > i as u32).map(move |(j, s)| (i as u32, *j, *s))).map(|(i, j, s)| Next(score(&regions[i as usize], &regions[j as usize], &s), i, j, 0, 0)).collect();
    let mut joined = Union::new(nf);
    let mut alive = nf;
    while let Some(Next(cost, a, b, va, vb)) = heap.pop() {
        let (ra, rb) = (&regions[a as usize], &regions[b as usize]);
        if ra.version != va || rb.version != vb {
            continue;
        }
        let tiny = ra.area.min(rb.area) < total * o.least;
        if cost > o.apart && alive <= o.most && !tiny {
            break;
        }
        // into the one with more neighbours: less to move
        let (a, b) = if ra.near.len() < rb.near.len() { (b, a) } else { (a, b) };
        joined.join(a, b);
        alive -= 1;
        let old = std::mem::replace(&mut regions[b as usize], Region { area: 1.0, thick: 0.0, color: Vec3::ZERO, near: HashMap::new(), version: u32::MAX });
        let mut around: Vec<(u32, (f32, f32))> = old.near.into_iter().collect();
        around.sort_unstable_by_key(|x| x.0);
        for (c, s) in around {
            regions[c as usize].near.remove(&b);
            if c == a {
                continue;
            }
            for (x, y) in [(a, c), (c, a)] {
                let e = regions[x as usize].near.entry(y).or_insert((0.0, 0.0));
                (e.0, e.1) = (e.0 + s.0, e.1 + s.1);
            }
        }
        let r = &mut regions[a as usize];
        r.area += old.area;
        r.thick += old.thick;
        r.color += old.color;
        r.version = r.version.wrapping_add(1);
        let r = &regions[a as usize];
        for (c, s) in &r.near {
            let other = &regions[*c as usize];
            let (x, y) = (a.min(*c), a.max(*c));
            heap.push(Next(score(r, other, s), x, y, regions[x as usize].version, regions[y as usize].version));
        }
    }
    let (group, n) = joined.groups();
    let mut faces: Vec<Vec<u32>> = vec![vec![]; n];
    group.iter().enumerate().for_each(|(f, g)| faces[*g as usize].push(f as u32));
    // loose scraps that touch nothing go to the part next to them
    let big: Vec<bool> = faces.iter().map(|f| f.iter().map(|f| area[*f as usize]).sum::<f32>() >= total * o.least).collect();
    if big.iter().any(|b| *b) && big.contains(&false) {
        let homes: Vec<(usize, Aabb)> = (0..n).filter(|i| big[*i]).map(|i| (i, bounds(m, &faces[i]))).collect();
        for i in (0..n).filter(|i| !big[*i]) {
            let c = bounds(m, &faces[i]).center();
            let home = homes.iter().min_by(|a, b| { let d = |b: &Aabb| c.distance(c.clamp(b.min, b.max)) + c.distance(b.center()) * 0.1; d(&a.1).total_cmp(&d(&b.1)) }).unwrap().0;
            let f = std::mem::take(&mut faces[i]);
            faces[home].extend(f);
        }
        faces.retain(|f| !f.is_empty());
    }
    faces.iter_mut().for_each(|f| f.sort_unstable());
    faces.sort_by(|a, b| { let s = |f: &[u32]| f.iter().map(|f| area[*f as usize]).sum::<f32>(); s(b).total_cmp(&s(a)) });
    let names = names(m, &faces);
    faces.into_iter().zip(names).map(|(faces, name)| Part { name, faces }).collect()
}

fn bounds(m: &Mesh, faces: &[u32]) -> Aabb {
    let mut b = Aabb::EMPTY;
    faces.iter().flat_map(|f| m.face_verts(*f as usize)).for_each(|v| b.add(m.positions[*v as usize]));
    b
}

/// Names from form and place; the biggest part comes first.
fn names(m: &Mesh, parts: &[Vec<u32>]) -> Vec<String> {
    if parts.len() == 1 {
        return vec!["body".into()];
    }
    let whole = m.bounds();
    let size = whole.size().max(Vec3::splat(1e-9));
    let mut out: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let b = bounds(m, f);
            let (s, c) = (b.size().max(Vec3::splat(1e-9)), (b.center() - whole.min) / size);
            let grounded = b.min.z < whole.min.z + size.z * 0.06;
            // a disc that stands upright with nothing in the corners of its box
            let wheel = [0, 1].iter().any(|a| {
                let (u, w) = (1 - a, 2);
                let r = (s[u] + s[w]) / 4.0;
                (s[u] / s[w] - 1.0).abs() < 0.2 && s[*a] < s[w] * 0.8 && s[w] < size.z * 0.75 && f.iter().flat_map(|f| m.face_verts(*f as usize)).filter(|v| { let d = m.positions[**v as usize] - b.center(); vec2(d[u], d[w]).length() > r * 1.12 }).count() * 50 < f.len()
            });
            let kind = if i == 0 && !wheel {
                return "body".into();
            } else if wheel && grounded {
                "wheel"
            } else if grounded && s.z > s.x.max(s.y) * 1.3 {
                "leg"
            } else if b.min.z > whole.min.z + size.z * 0.6 && (c.x - 0.5).abs() < 0.15 {
                "top"
            } else if s.x.max(s.y) > s.z * 2.0 && s.x.max(s.y) > size.max_element() * 0.15 && (c.x - 0.5).abs() > 0.2 && s.x > s.y {
                "arm"
            } else {
                "part"
            };
            let side = if c.x > 0.58 { "left_" } else if c.x < 0.42 { "right_" } else { "" };
            let depth = if c.y < 0.4 { "_front" } else if c.y > 0.6 { "_back" } else { "" };
            let height = if matches!(kind, "wheel" | "leg" | "top") { "" } else if c.z > 0.66 { "_top" } else if c.z < 0.33 { "_bottom" } else { "" };
            format!("{side}{kind}{depth}{height}")
        })
        .collect();
    // several with one name get numbers
    for i in 0..out.len() {
        let n = out[i].clone();
        let same: Vec<usize> = (i + 1..out.len()).filter(|j| out[*j] == n).collect();
        if !same.is_empty() {
            for (k, j) in same.iter().enumerate() {
                out[*j] = format!("{n}_{}", k + 2);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::join;

    /// Shapes melted into one skin: no loose parts, as a generator makes them.
    fn melted(p: &[(&str, Vec3, Vec3, Vec3)]) -> Mesh {
        let m: Vec<(Mesh, Affine3A)> = p.iter().map(|(n, at, size, turn)| { let m = Primitive::from_name(n).unwrap().build(); let k = *size / m.bounds().size(); (m, Affine3A::from_scale_rotation_translation(k, Quat::from_euler(glam::EulerRot::XYZ, turn.x, turn.y, turn.z), *at)) }).collect();
        let j = join::join(&m.iter().map(|(m, t)| join::Part { mesh: m, transform: *t, materials: None }).collect::<Vec<_>>());
        crate::remesh::voxel(&j, 0.035, true).unwrap()
    }
    #[test]
    fn a_cart_has_wheels() {
        let q = std::f32::consts::FRAC_PI_2;
        let mut p = vec![("cube", vec3(0.0, 0.0, 0.9), vec3(1.2, 2.4, 0.7), Vec3::ZERO)];
        for (x, y) in [(0.7, -0.8), (-0.7, -0.8), (0.7, 0.8), (-0.7, 0.8)] {
            p.push(("cylinder", vec3(x, y, 0.4), vec3(0.8, 0.8, 0.24), vec3(0.0, q, 0.0)));
        }
        let m = melted(&p);
        let parts = parts(&m, &Parts::default(), None);
        let mut names: Vec<&str> = parts.iter().map(|p| &*p.name).collect();
        println!("{names:?} {:?}", parts.iter().map(|p| p.faces.len()).collect::<Vec<_>>());
        names.sort();
        assert_eq!(names, ["body", "left_wheel_back", "left_wheel_front", "right_wheel_back", "right_wheel_front"]);
        assert_eq!(parts.iter().map(|p| p.faces.len()).sum::<usize>(), m.face_count());
    }
    #[test]
    fn a_stool_has_legs() {
        let mut p = vec![("cube", vec3(0.0, 0.0, 1.0), vec3(1.2, 1.2, 0.25), Vec3::ZERO)];
        for (x, y) in [(0.45, -0.45), (-0.45, -0.45), (0.45, 0.45), (-0.45, 0.45)] {
            p.push(("cylinder", vec3(x, y, 0.45), vec3(0.2, 0.2, 0.9), Vec3::ZERO));
        }
        let m = melted(&p);
        let parts = parts(&m, &Parts::default(), None);
        println!("{:?}", parts.iter().map(|p| (&p.name, p.faces.len())).collect::<Vec<_>>());
        assert_eq!(parts.iter().filter(|p| p.name.contains("leg")).count(), 4);
        // colours alone make parts, too
        let ball = Primitive::from_name("sphere").unwrap().build();
        let c: Vec<Vec3> = (0..ball.face_count()).map(|f| if ball.face_center(f).z > 0.0 { Vec3::X } else { Vec3::Y }).collect();
        assert_eq!(super::parts(&ball, &Parts::default(), Some(&c)).len(), 2);
        assert_eq!(super::parts(&ball, &Parts::default(), None).len(), 1);
    }
}
