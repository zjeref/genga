//! Following limbs over a surface: legs, tails, ears, branches. Distances along the skin from a tip cut a limb
//! into rings; the middles of the rings are the line that bones lie on.

use genga_core::*;
use std::collections::{BinaryHeap, HashMap};

/// A surface to walk on.
pub struct Skin {
    pub at: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    start: Vec<u32>,
    to: Vec<(u32, f32)>,
}
/// The middle line of a limb, from its tip on.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// middles of the rings; the first is the tip itself
    pub at: Vec<Vec3>,
    /// length around each ring
    pub girth: Vec<f32>,
    /// distance along the skin from ring to ring
    pub step: f32,
}
impl Line {
    /// Distance along the line to each ring.
    pub fn along(&self) -> Vec<f32> {
        let mut sum = 0.0;
        self.at.iter().enumerate().map(|(i, p)| { if i > 0 { sum += p.distance(self.at[i - 1]) } sum }).collect()
    }
    /// The number of the ring nearest to a point.
    pub fn nearest(&self, p: Vec3) -> usize {
        (0..self.at.len()).min_by(|a, b| self.at[*a].distance_squared(p).total_cmp(&self.at[*b].distance_squared(p))).unwrap_or(0)
    }
    /// The place at a share 0..1 of the length of the first `rings` rings.
    pub fn point(&self, rings: usize, share: f32) -> Vec3 {
        let n = rings.clamp(1, self.at.len());
        let d = self.along();
        let want = d[n - 1] * share.clamp(0.0, 1.0);
        let i = d[..n].partition_point(|x| *x < want).clamp(1, n.max(2) - 1);
        if n < 2 { return self.at[0] }
        self.at[i - 1].lerp(self.at[i], ((want - d[i - 1]) / (d[i] - d[i - 1]).max(1e-12)).clamp(0.0, 1.0))
    }
    /// Where the limb joins the body: the ring after which the girth grows fastest, looking no nearer than `least` rings.
    pub fn base(&self, least: usize) -> usize {
        let n = self.at.len();
        if n < least + 3 {
            return n.saturating_sub(1);
        }
        let g = |i: usize| self.girth[i.min(n - 1)].max(1e-9);
        (least..n - 1).max_by(|a, b| { let f = |i: usize| g(i + 2) / g(i).max(g(i.saturating_sub(1))); f(*a).total_cmp(&f(*b)).then(b.cmp(a)) }).unwrap_or(n - 1)
    }
}

impl Skin {
    /// Points in the same place are one, so that seams do not stop the walk.
    pub fn new(at: &[Vec3], tris: &[[u32; 3]]) -> Skin {
        let size = Aabb::from_points(at).size().max_element().max(1e-9);
        let grid = 1.0 / (size * 1e-5);
        let mut index: HashMap<[i32; 3], u32> = HashMap::with_capacity(at.len());
        let mut points = vec![];
        let map: Vec<u32> = at.iter().map(|p| *index.entry((*p * grid).round().to_array().map(|x| x as i32)).or_insert_with(|| { points.push(*p); points.len() as u32 - 1 })).collect();
        let tris: Vec<[u32; 3]> = tris.iter().map(|t| t.map(|i| map[i as usize])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
        let mut e: Vec<(u32, u32)> = tris.iter().flat_map(|t| (0..3).flat_map(|k| { let (a, b) = (t[k], t[(k + 1) % 3]); [(a, b), (b, a)] })).collect();
        e.sort_unstable();
        e.dedup();
        let mut start = vec![0u32; points.len() + 1];
        e.iter().for_each(|x| start[x.0 as usize + 1] += 1);
        for i in 0..points.len() {
            start[i + 1] += start[i];
        }
        let to = e.iter().map(|(a, b)| (*b, points[*a as usize].distance(points[*b as usize]))).collect();
        Skin { at: points, tris, start, to }
    }
    pub fn near(&self, v: u32) -> &[(u32, f32)] {
        &self.to[self.start[v as usize] as usize..self.start[v as usize + 1] as usize]
    }
    /// Distance along the skin from the nearest of some points; infinite where no way leads.
    pub fn walk(&self, from: &[u32]) -> Vec<f32> {
        #[derive(PartialEq)]
        struct Next(f32, u32);
        impl Eq for Next {}
        impl Ord for Next {
            fn cmp(&self, o: &Self) -> std::cmp::Ordering {
                o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
            }
        }
        impl PartialOrd for Next {
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(o))
            }
        }
        let mut d = vec![f32::INFINITY; self.at.len()];
        let mut heap: BinaryHeap<Next> = from.iter().map(|v| { d[*v as usize] = 0.0; Next(0.0, *v) }).collect();
        while let Some(Next(k, v)) = heap.pop() {
            if k > d[v as usize] {
                continue;
            }
            for &(o, l) in self.near(v) {
                if k + l < d[o as usize] {
                    d[o as usize] = k + l;
                    heap.push(Next(k + l, o));
                }
            }
        }
        d
    }
    pub fn nearest(&self, p: Vec3) -> u32 {
        (0..self.at.len()).min_by(|a, b| self.at[*a].distance_squared(p).total_cmp(&self.at[*b].distance_squared(p))).unwrap_or(0) as u32
    }
    /// The rings where the distance `d` is `level`: middle and length around, longest first.
    pub fn rings(&self, d: &[f32], level: f32) -> Vec<(Vec3, f32)> {
        let mut up: Vec<u32> = vec![];
        let mut of: HashMap<(u32, u32), u32> = HashMap::new();
        fn top(up: &mut [u32], mut i: u32) -> u32 {
            while up[i as usize] != i {
                up[i as usize] = up[up[i as usize] as usize];
                i = up[i as usize];
            }
            i
        }
        let mut parts: Vec<(u32, Vec3, f32)> = vec![];
        for t in &self.tris {
            let k = t.map(|v| d[v as usize]);
            if !(k[0].min(k[1]).min(k[2]) < level && k[0].max(k[1]).max(k[2]) >= level) || k.iter().any(|x| !x.is_finite()) {
                continue;
            }
            let mut ends = [(0u32, Vec3::ZERO); 2];
            let mut n = 0;
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                let (x, y) = (k[i], k[(i + 1) % 3]);
                if (x < level) != (y < level) && n < 2 {
                    let id = *of.entry((a.min(b), a.max(b))).or_insert_with(|| { up.push(up.len() as u32); up.len() as u32 - 1 });
                    ends[n] = (id, self.at[a as usize].lerp(self.at[b as usize], (level - x) / (y - x)));
                    n += 1;
                }
            }
            if n == 2 {
                let (a, b) = (top(&mut up, ends[0].0), top(&mut up, ends[1].0));
                up[a.max(b) as usize] = a.min(b);
                let l = ends[0].1.distance(ends[1].1);
                parts.push((ends[0].0, (ends[0].1 + ends[1].1) / 2.0 * l, l));
            }
        }
        let mut sum: IndexMap<u32, (Vec3, f32)> = IndexMap::new();
        for (id, p, l) in parts {
            let e = sum.entry(top(&mut up, id)).or_default();
            (e.0, e.1) = (e.0 + p, e.1 + l);
        }
        let mut out: Vec<(Vec3, f32)> = sum.into_values().filter(|r| r.1 > 0.0).map(|(p, l)| (p / l, l)).collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out
    }
    /// Follow a limb from its tip (or from the points of a sole) until it splits, ends, or `most` is reached.
    pub fn follow(&self, from: &[u32], step: f32, most: f32) -> Line {
        let d = self.walk(from);
        let mut l = Line { step, ..Default::default() };
        l.at.push(from.iter().map(|v| self.at[*v as usize]).sum::<Vec3>() / from.len().max(1) as f32);
        l.girth.push(0.0);
        for k in 1..(most / step).ceil().clamp(1.0, 2000.0) as usize {
            let r = self.rings(&d, k as f32 * step);
            let Some(first) = r.first() else { break };
            if r.get(1).is_some_and(|x| x.1 > first.1 * 0.3) {
                break;
            }
            l.at.push(first.0);
            l.girth.push(first.1);
        }
        l
    }
    /// The ends of limbs: points that are farther from `from` than everything within `reach` along the skin, farthest first.
    pub fn tips(&self, from: &[u32], reach: f32) -> Vec<(u32, f32)> {
        let d = self.walk(from);
        let mut order: Vec<u32> = (0..self.at.len() as u32).filter(|v| d[*v as usize].is_finite() && self.near(*v).iter().all(|(o, _)| d[*o as usize] <= d[*v as usize])).collect();
        order.sort_by(|a, b| d[*b as usize].total_cmp(&d[*a as usize]));
        let mut out: Vec<(u32, f32)> = vec![];
        for v in order {
            // one walk per candidate, only as far as needed
            if self.disc(v, reach).iter().all(|(o, _)| d[*o as usize] <= d[v as usize] + 1e-6) {
                out.push((v, d[v as usize]));
            }
        }
        out
    }
    /// All points within `reach` along the skin.
    pub fn disc(&self, from: u32, reach: f32) -> Vec<(u32, f32)> {
        let mut d: HashMap<u32, f32> = HashMap::from([(from, 0.0)]);
        let mut list = vec![from];
        let mut i = 0;
        while i < list.len() {
            let v = list[i];
            let k = d[&v];
            for &(o, l) in self.near(v) {
                if k + l < reach && d.get(&o).is_none_or(|x| k + l < *x - 1e-7) {
                    d.insert(o, k + l);
                    list.push(o);
                }
            }
            i += 1;
        }
        let mut out: Vec<(u32, f32)> = d.into_iter().collect();
        out.sort_unstable_by_key(|x| x.0);
        out
    }
    /// Groups of points that satisfy `inside` and hang together.
    pub fn groups(&self, inside: impl Fn(Vec3) -> bool) -> Vec<Vec<u32>> {
        let on: Vec<bool> = self.at.iter().map(|p| inside(*p)).collect();
        let mut seen = vec![false; on.len()];
        let mut out = vec![];
        for v in 0..on.len() {
            if !on[v] || seen[v] {
                continue;
            }
            let mut list = vec![v as u32];
            seen[v] = true;
            let mut i = 0;
            while i < list.len() {
                for (o, _) in self.near(list[i]) {
                    if on[*o as usize] && !seen[*o as usize] {
                        seen[*o as usize] = true;
                        list.push(*o);
                    }
                }
                i += 1;
            }
            out.push(list);
        }
        out.sort_by_key(|g| std::cmp::Reverse(g.len()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A ball with a thin arm to +X that bends up at its end.
    fn arm() -> Skin {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let mut parts = vec![(ball.clone(), Affine3A::IDENTITY)];
        for (at, size) in [(vec3(1.6, 0.0, 0.0), vec3(1.0, 0.2, 0.2)), (vec3(2.45, 0.0, 0.35), vec3(0.2, 0.2, 0.55))] {
            parts.push((ball.clone(), Affine3A::from_scale_rotation_translation(size, Quat::IDENTITY, at)));
        }
        let j = crate::join::join(&parts.iter().map(|(m, t)| crate::join::Part { mesh: m, transform: *t, materials: None }).collect::<Vec<_>>());
        let m = crate::remesh::voxel(&j, 0.06, true).unwrap();
        Skin::new(&m.positions, &m.triangulate().0.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect::<Vec<_>>())
    }
    #[test]
    fn a_limb_is_followed_to_its_base() {
        let s = arm();
        let tips = s.tips(&[s.nearest(vec3(-1.0, 0.0, 0.0))], 0.5);
        let tip = s.at[tips[0].0 as usize];
        assert!(tip.distance(vec3(2.45, 0.0, 0.9)) < 0.2, "{tip}");
        let l = s.follow(&[tips[0].0], 0.08, 6.0);
        let base = l.base(4);
        assert!((0.85..1.35).contains(&l.at[base].x), "{:?} {:?}", l.at[base], l.girth);
        // the line runs through the middle of the arm
        let i = l.nearest(vec3(1.6, 0.0, 0.0));
        assert!(vec2(l.at[i].y, l.at[i].z).length() < 0.06, "{}", l.at[i]);
        assert!(l.point(base + 1, 1.0).distance(l.at[base]) < 1e-5);
    }
}
