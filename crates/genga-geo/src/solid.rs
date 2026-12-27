//! Meshes made from scratch: a small builder, and flat outlines turned into solids with round rims
//! (letters, logos, filled curves).

use crate::carry::derive_edges;
use crate::fill;
use genga_core::glam::{DVec2, dvec2};
use genga_core::*;

/// Plain arrays for a new mesh.
#[derive(Clone, Default)]
pub(crate) struct Raw {
    pub pos: Vec<Vec3>,
    pub offsets: Vec<u32>,
    pub corners: Vec<u32>,
    pub uv: Vec<Vec2>,
    pub smooth: Vec<u8>,
    pub sharp: Vec<[u32; 2]>,
    pub loose: Vec<[u32; 2]>,
}
impl Raw {
    pub fn vert(&mut self, p: Vec3) -> u32 {
        self.pos.push(p);
        self.pos.len() as u32 - 1
    }
    /// Repeated vertices are left out; a face that collapses is not made.
    pub fn face(&mut self, v: &[u32], uv: &[Vec2], smooth: bool) {
        let n = v.len();
        let start = self.corners.len();
        for i in 0..n {
            if v[i] != v[(i + 1) % n] {
                self.corners.push(v[i]);
                self.uv.push(uv[i]);
            }
        }
        if self.corners.len() - start < 3 {
            self.corners.truncate(start);
            self.uv.truncate(start);
            return;
        }
        self.offsets.push(self.corners.len() as u32);
        self.smooth.push(smooth as u8);
    }
    pub fn append(&mut self, o: &Raw, map: impl Fn(Vec3) -> Vec3) {
        let (v, c) = (self.pos.len() as u32, self.corners.len() as u32);
        self.pos.extend(o.pos.iter().map(|p| map(*p)));
        self.offsets.extend(o.offsets.iter().map(|x| x + c));
        self.corners.extend(o.corners.iter().map(|x| x + v));
        self.uv.extend_from_slice(&o.uv);
        self.smooth.extend_from_slice(&o.smooth);
        self.sharp.extend(o.sharp.iter().map(|e| e.map(|x| x + v)));
        self.loose.extend(o.loose.iter().map(|e| e.map(|x| x + v)));
    }
    pub fn finish(self) -> Mesh {
        let mut offsets = Vec::with_capacity(self.offsets.len() + 1);
        offsets.push(0);
        offsets.extend(self.offsets);
        let (edges, corner_edges, _) = derive_edges(self.pos.len(), &offsets, &self.corners, &self.loose);
        let mut m = Mesh { positions: self.pos.into(), corner_edges: corner_edges.into(), ..Default::default() };
        if !self.sharp.is_empty() {
            let mut keys: Vec<[u32; 2]> = self.sharp.iter().map(|e| [e[0].min(e[1]), e[0].max(e[1])]).collect();
            keys.sort_unstable();
            m.edge_sharp = edges.iter().map(|e| keys.binary_search(&[e[0].min(e[1]), e[0].max(e[1])]).is_ok() as u8).collect();
        }
        m.edges = edges.into();
        if !self.smooth.is_empty() {
            m.face_offsets = offsets.into();
            m.corner_verts = self.corners.into();
            m.uv_maps.push(UvMap { name: "UVMap".into(), data: self.uv.into() });
            if self.smooth.contains(&1) {
                m.face_smooth = self.smooth.into();
            }
        }
        m
    }
}

/// Angle between neighbours above which an edge is drawn hard.
pub(crate) const HARD: f64 = 0.62; // about 35 degrees

/// A point of an outline and where it goes when the outline grows by 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RimPoint {
    pub p: DVec2,
    pub out: DVec2,
    pub hard: bool,
    /// second half of a pointed corner: same place as the point before it
    pub split: bool,
}

/// How an outline (solid on its left) grows outwards by up to `grow` without folding: pointed
/// corners get two points instead of a long spike, tight inner curves stop where they would meet.
pub(crate) fn rim(c: &[DVec2], others: &[&[DVec2]], grow: f64) -> Vec<RimPoint> {
    let n = c.len();
    let dir: Vec<DVec2> = (0..n).map(|i| (c[(i + 1) % n] - c[i]).normalize_or_zero()).collect();
    let out = |d: DVec2| dvec2(d.y, -d.x);
    let mut rim: Vec<RimPoint> = Vec::with_capacity(n + 8);
    for i in 0..n {
        let (a, b) = (dir[(i + n - 1) % n], dir[i]);
        let turn = a.perp_dot(b).atan2(a.dot(b));
        let hard = turn.abs() > HARD;
        if turn * grow.signum() > 1.75 {
            // each point takes half of the turn
            let mid = DVec2::from_angle(turn * 0.5).rotate(a);
            let miter = |x: DVec2, y: DVec2| (out(x) + out(y)) / (1.0 + x.dot(y));
            rim.push(RimPoint { p: c[i], out: miter(a, mid), hard, split: false });
            rim.push(RimPoint { p: c[i], out: miter(mid, b), hard, split: true });
        } else {
            rim.push(RimPoint { p: c[i], out: (out(a) + out(b)) / (1.0 + a.dot(b)).max(0.05), hard, split: false });
        }
    }
    if grow == 0.0 {
        return rim;
    }
    let k = rim.len();
    let mut limit = vec![1.0f64; k];
    for i in 0..k {
        let j = (i + 1) % k;
        let d = rim[j].p - rim[i].p;
        let len = d.length();
        if len > 0.0 {
            let shrink = -(rim[j].out - rim[i].out).dot(d / len) * grow;
            if shrink > 0.0 {
                let f = len / shrink * 0.95;
                limit[i] = limit[i].min(f);
                limit[j] = limit[j].min(f);
            }
        }
    }
    // other walls across a narrow gap: stop before the middle
    let total: usize = n + others.iter().map(|o| o.len()).sum::<usize>();
    if n * total < 30_000_000 {
        let mut sides: Vec<(DVec2, DVec2)> = vec![];
        for o in others.iter().copied().chain([c]) {
            sides.extend((0..o.len()).map(|i| (o[i], o[(i + 1) % o.len()])));
        }
        for i in 0..k {
            let (p, d) = (rim[i].p, rim[i].out * grow);
            let reach = d * 2.1;
            let (lo, hi) = (p.min(p + reach), p.max(p + reach));
            for (a, b) in &sides {
                if a.max(*b).cmplt(lo).any() || a.min(*b).cmpgt(hi).any() || *a == p || *b == p {
                    continue;
                }
                let e = *b - *a;
                let det = reach.perp_dot(e);
                if det.abs() < 1e-30 {
                    continue;
                }
                let (t, s) = ((*a - p).perp_dot(e) / det, (*a - p).perp_dot(reach) / det);
                if t > 1e-9 && t < 1.0 && (0.0..=1.0).contains(&s) {
                    limit[i] = limit[i].min(t * 2.1 * 0.48);
                }
            }
        }
    }
    for (r, l) in rim.iter_mut().zip(limit) {
        r.out *= l.min(1.0);
    }
    rim
}

/// Cross-section of a rim from bottom to top: (how far the outline grows, height).
/// A flat sheet has a single entry.
pub(crate) fn rim_profile(extrude: f64, depth: f64, resolution: u32) -> Vec<[f64; 2]> {
    if extrude <= 0.0 && depth <= 0.0 {
        return vec![[0.0, 0.0]];
    }
    let n = resolution.min(64) + 1;
    let e = extrude.max(0.0);
    if depth <= 0.0 {
        return vec![[0.0, -e], [0.0, e]];
    }
    let arc = |i: u32| {
        let (s, c) = (std::f64::consts::FRAC_PI_2 * i as f64 / n as f64).sin_cos();
        [depth * if i == n { 1.0 } else { s }, if i == n { 0.0 } else { depth * c }]
    };
    let mut p: Vec<[f64; 2]> = (0..=n).map(|i| { let [o, h] = arc(i); [o, -e - h] }).collect();
    if e == 0.0 {
        p.pop();
    }
    p.extend((0..=n).rev().map(|i| { let [o, h] = arc(i); [o, e + h] }));
    p
}

/// Walls along the outlines and caps at both ends. `shapes`: outer outlines counter-clockwise, each
/// followed by its clockwise holes. Texture coordinates are plane coordinates times `uv_scale`.
pub(crate) fn extrude(shapes: &[Vec<Vec<RimPoint>>], profile: &[[f64; 2]], uv_scale: f64) -> Raw {
    let mut out = Raw::default();
    let rings = profile.len();
    let flat = |p: DVec2| (p * uv_scale).as_vec2();
    for shape in shapes {
        // vertex index per ring and rim point
        let count: usize = shape.iter().map(|c| c.len()).sum();
        let mut at = vec![0u32; count * rings];
        for (k, [grow, z]) in profile.iter().enumerate() {
            let mut i = k * count;
            for c in shape {
                for r in c {
                    at[i] = if r.split && *grow == 0.0 { at[i - 1] } else { out.vert((r.p + r.out * *grow).extend(*z).as_vec3()) };
                    i += 1;
                }
            }
        }
        // caps
        let points = |k: usize| -> Vec<DVec2> { shape.iter().flatten().map(|r| r.p + r.out * profile[k][0]).collect() };
        let cap = |k: usize, up: bool, out: &mut Raw| {
            let p = points(k);
            let ids = &at[k * count..(k + 1) * count];
            if shape.len() == 1 && count <= 128 {
                let mut order: Vec<usize> = (0..count).collect();
                if !up {
                    order.reverse();
                }
                out.face(&order.iter().map(|i| ids[*i]).collect::<Vec<_>>(), &order.iter().map(|i| flat(p[*i])).collect::<Vec<_>>(), false);
                return;
            }
            let mut contours: Vec<&[DVec2]> = vec![];
            let mut s = 0;
            for c in shape {
                contours.push(&p[s..s + c.len()]);
                s += c.len();
            }
            for t in fill::outlines(&contours).unwrap_or_default() {
                let t = if up { t } else { [t[2], t[1], t[0]] };
                out.face(&t.map(|i| ids[i as usize]), &t.map(|i| flat(p[i as usize])), false);
            }
        };
        if rings == 1 {
            cap(0, true, &mut out);
            continue;
        }
        cap(0, false, &mut out);
        // walls
        let mut along_profile = vec![0.0f64];
        for w in profile.windows(2) {
            along_profile.push(along_profile.last().unwrap() + dvec2(w[1][0] - w[0][0], w[1][1] - w[0][1]).length());
        }
        let hard_ring: Vec<bool> = (0..rings)
            .map(|k| {
                if k == 0 || k + 1 == rings {
                    return false;
                }
                let d = |a: usize, b: usize| dvec2(profile[b][0] - profile[a][0], profile[b][1] - profile[a][1]);
                let (a, b) = (d(k - 1, k), d(k, k + 1));
                a.perp_dot(b).atan2(a.dot(b)).abs() > HARD
            })
            .collect();
        let mut s = 0;
        for c in shape {
            let n = c.len();
            let mut u = vec![0.0f64];
            for i in 0..n {
                u.push(u[i] + c[i].p.distance(c[(i + 1) % n].p));
            }
            for i in 0..n {
                let j = (i + 1) % n;
                for k in 0..rings - 1 {
                    let (a, b) = (k * count + s, (k + 1) * count + s);
                    let (u0, u1, v0, v1) = (u[i], u[i + 1], along_profile[k], along_profile[k + 1]);
                    out.face(&[at[a + i], at[a + j], at[b + j], at[b + i]], &[dvec2(u0, v0), dvec2(u1, v0), dvec2(u1, v1), dvec2(u0, v1)].map(flat), true);
                    if c[i].hard && at[a + i] != at[b + i] {
                        out.sharp.push([at[a + i], at[b + i]]);
                    }
                    if hard_ring[k] {
                        out.sharp.push([at[a + i], at[a + j]]);
                    }
                }
            }
            s += n;
        }
        cap(rings - 1, true, &mut out);
    }
    out
}

/// Remove neighbours that sit on the same spot.
pub(crate) fn dedupe(c: &mut Vec<DVec2>, eps: f64) {
    c.dedup_by(|a, b| a.distance(*b) <= eps);
    while c.len() > 1 && c[0].distance(c[c.len() - 1]) <= eps {
        c.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    fn letter_a() -> Vec<Vec<DVec2>> {
        vec![
            [(0.0, 0.0), (0.1, 0.0), (0.2, 0.3), (0.5, 0.3), (0.6, 0.0), (0.7, 0.0), (0.4, 1.0), (0.3, 1.0)].map(|p| dvec2(p.0, p.1)).to_vec(),
            [(0.25, 0.4), (0.35, 0.8), (0.45, 0.4)].map(|p| dvec2(p.0, p.1)).to_vec(),
        ]
    }
    #[test]
    fn solids_are_closed_and_do_not_fold() {
        let c = letter_a();
        for (extrude_by, depth, res) in [(0.1, 0.0, 0), (0.1, 0.02, 0), (0.1, 0.02, 3), (0.0, 0.05, 2), (0.1, 0.3, 3)] {
            let rims: Vec<Vec<RimPoint>> = c.iter().enumerate().map(|(i, x)| rim(x, &[&c[1 - i]], depth)).collect();
            let m = extrude(&[rims], &rim_profile(extrude_by, depth, res), 1.0).finish();
            m.validate().unwrap();
            assert_eq!(open_edges(&m), 0, "{extrude_by} {depth} {res}");
            let flat = fill::signed_area(&c[0]) + fill::signed_area(&c[1]);
            assert!(volume(&m) > flat * 1.9999 * extrude_by as f64, "{}", volume(&m));
            assert!(m.bounds().max.x < 0.7 + 2.0 * depth as f32 + 1e-5);
        }
    }
}
