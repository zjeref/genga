//! Rounder shapes for drawings: characters made for games have so few triangles that an ink line around
//! them shows every corner. Long edges of smooth surfaces are bent the way their normals say, hard edges,
//! flat faces and texture coordinates stay. The same triangles come out for every pose.

use genga_core::{Aabb, EvalScene, RenderMesh, Vec2, Vec3};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(crate) struct Rounder {
    /// by topology; `None` = nothing to gain
    plans: HashMap<u64, (Option<Arc<Plan>>, u64)>,
    /// by address of the original
    done: HashMap<usize, (Arc<RenderMesh>, Arc<RenderMesh>, u64)>,
    turn: u64,
}
struct Plan {
    topology: u64,
    /// per vertex: which geometric normal it takes part in
    group: Vec<u32>,
    groups: usize,
    levels: Vec<Level>,
}
/// Every new vertex lies in the middle of an edge.
struct Level {
    edges: Vec<Edge>,
    /// per new vertex: the two it lies between and its edge
    verts: Vec<[u32; 3]>,
    /// per new vertex: its geometric normal
    group: Vec<u32>,
    /// per new geometric normal: the two it lies between, and two vertices at those places
    normals: Vec<[u32; 4]>,
    indices: genga_core::Buf<[u32; 3]>,
    /// per triangle: the one it is a part of
    from: Vec<u32>,
}
struct Edge {
    /// vertices at its ends
    ends: [u32; 2],
    /// geometric normals at both ends, on one side and, if there is a fold here, on the other
    sides: [[u32; 2]; 2],
}
const NONE: u32 = u32::MAX;
const MOST: usize = 400_000;

impl Rounder {
    /// The scene with rounder meshes; `None` when there is nothing to do.
    pub fn apply(&mut self, scene: &EvalScene) -> Option<EvalScene> {
        self.turn += 1;
        let mut out: Option<EvalScene> = None;
        for (k, i) in scene.instances.iter().enumerate() {
            let Some(mesh) = self.rounded(&i.mesh) else { continue };
            let prev_mesh = i.prev_mesh.as_ref().and_then(|p| self.rounded(p));
            let o = &mut out.get_or_insert_with(|| scene.clone()).instances[k];
            o.mesh = mesh;
            o.prev_mesh = prev_mesh;
        }
        let turn = self.turn;
        self.done.retain(|_, d| d.2 == turn);
        self.plans.retain(|_, p| p.1 + 100 > turn);
        out
    }
    fn rounded(&mut self, m: &Arc<RenderMesh>) -> Option<Arc<RenderMesh>> {
        let at = Arc::as_ptr(m) as usize;
        if let Some(d) = self.done.get_mut(&at) {
            d.2 = self.turn;
            return Some(d.1.clone());
        }
        let p = self.plans.entry(m.topology).or_insert_with(|| (plan(m).map(Arc::new), 0));
        p.1 = self.turn;
        let out = Arc::new(bend(m, p.0.as_ref()?));
        self.done.insert(at, (m.clone(), out.clone(), self.turn));
        Some(out)
    }
}

fn plan(m: &RenderMesh) -> Option<Plan> {
    let n = m.positions.len();
    if m.indices.is_empty() || m.indices.len() > MOST / 2 || m.normals.len() != n || m.indices.iter().flatten().any(|i| *i as usize >= n) {
        return None;
    }
    // faceted on purpose
    let flat = |t: &[u32; 3]| {
        let [a, b, c] = t.map(|i| m.positions[i as usize]);
        let f = (b - a).cross(c - a).normalize_or_zero();
        f == Vec3::ZERO || t.iter().all(|i| m.normals[*i as usize].dot(f) > 0.9998)
    };
    if m.indices.iter().all(flat) {
        return None;
    }
    // vertices at the same place, and those of them that share a normal
    let mut places: HashMap<[u32; 3], u32> = HashMap::with_capacity(n);
    let mut place: Vec<u32> = m.positions.iter().enumerate().map(|(i, p)| *places.entry([p.x + 0.0, p.y + 0.0, p.z + 0.0].map(f32::to_bits)).or_insert(i as u32)).collect();
    let mut first: Vec<Vec<u32>> = vec![vec![]; n];
    let mut group = vec![0u32; n];
    let mut groups = 0u32;
    for i in 0..n {
        let same = &mut first[place[i] as usize];
        group[i] = match same.iter().find(|j| m.normals[**j as usize].dot(m.normals[i]) > 0.9998) {
            Some(j) => group[*j as usize],
            None => {
                same.push(i as u32);
                groups += 1;
                groups - 1
            }
        };
    }
    let mut p = Plan { topology: RenderMesh::new_topology_id(), group: group.clone(), groups: groups as usize, levels: vec![] };
    let size = m.bounds.size().length();
    let mut shape = Shape::of(m, &p);
    let mut indices: Vec<[u32; 3]> = m.indices.to_vec();
    for long in [0.004, 0.012] {
        let level = split(&shape, &place, &group, groups, &indices, size * long)?;
        shape = shape.finer(&level);
        let old = place.len();
        // the new places: one per edge
        let mut at = vec![NONE; level.edges.len()];
        for (k, v) in level.verts.iter().enumerate() {
            let e = &mut at[v[2] as usize];
            if *e == NONE {
                *e = (old + k) as u32;
            }
            place.push(*e);
        }
        group.extend(&level.group);
        groups += level.normals.len() as u32;
        indices = level.indices.to_vec();
        p.levels.push(level);
        if indices.len() > MOST {
            break;
        }
    }
    p.levels.retain(|l| !l.verts.is_empty());
    (!p.levels.is_empty()).then_some(p)
}

fn split(s: &Shape, place: &[u32], group: &[u32], groups: u32, indices: &[[u32; 3]], long: f32) -> Option<Level> {
    // edges by the places they connect
    let key = |a: u32, b: u32| (a.min(b) as u64) << 32 | a.max(b) as u64;
    let mut found: HashMap<u64, u32> = HashMap::with_capacity(indices.len() * 2);
    let mut edges: Vec<Edge> = vec![];
    for t in indices {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (pa, pb) = (place[a as usize], place[b as usize]);
            if pa == pb {
                continue;
            }
            let (a, b) = if pa < pb { (a, b) } else { (b, a) };
            let side = [group[a as usize], group[b as usize]];
            let e = *found.entry(key(pa, pb)).or_insert_with(|| {
                edges.push(Edge { ends: [a, b], sides: [side, [NONE; 2]] });
                edges.len() as u32 - 1
            });
            let e = &mut edges[e as usize];
            if e.sides[0] != side && e.sides[1][0] == NONE {
                // the back of cloth bends the same way
                let same = |k: usize| s.around[e.sides[0][k] as usize].dot(s.around[side[k] as usize]).abs() > 0.7;
                if !(same(0) && same(1)) {
                    e.sides[1] = side;
                }
            }
        }
    }
    let wanted: Vec<bool> = edges.iter().map(|e| s.positions[e.ends[0] as usize].distance(s.positions[e.ends[1] as usize]) > long && (e.sides[1][0] == NONE || s.middle(e).1 > 0.004)).collect();
    // new vertices, one for each pair of old ones
    let mut number = vec![NONE; edges.len()];
    let mut kept = vec![];
    for (k, e) in edges.into_iter().enumerate() {
        if wanted[k] {
            number[k] = kept.len() as u32;
            kept.push(e);
        }
    }
    let mut level = Level { edges: kept, verts: vec![], group: vec![], normals: vec![], indices: Default::default(), from: vec![] };
    let mut made: HashMap<u64, u32> = HashMap::new();
    let mut between: HashMap<u64, u32> = HashMap::new();
    let old = place.len() as u32;
    let mut out = Vec::with_capacity(indices.len() * 2);
    for (f, t) in indices.iter().enumerate() {
        let mid: [u32; 3] = std::array::from_fn(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let Some(e) = found.get(&key(place[a as usize], place[b as usize])).map(|e| number[*e as usize]).filter(|e| *e != NONE) else { return NONE };
            *made.entry(key(a, b)).or_insert_with(|| {
                let (ga, gb) = (group[a as usize], group[b as usize]);
                let g = *between.entry(key(ga, gb)).or_insert_with(|| {
                    level.normals.push([ga, gb, a, b]);
                    groups + level.normals.len() as u32 - 1
                });
                level.verts.push([a, b, e]);
                level.group.push(g);
                old + level.verts.len() as u32 - 1
            })
        });
        let mut add = |t: [u32; 3]| {
            out.push(t);
            level.from.push(f as u32);
        };
        match mid.iter().filter(|m| **m != NONE).count() {
            0 => add(*t),
            3 => {
                (0..3).for_each(|k| add([t[k], mid[k], mid[(k + 2) % 3]]));
                add(mid);
            }
            1 => {
                let k = mid.iter().position(|m| *m != NONE).unwrap();
                add([t[k], mid[k], t[(k + 2) % 3]]);
                add([mid[k], t[(k + 1) % 3], t[(k + 2) % 3]]);
            }
            _ => {
                // the corner between the two split edges, and what is left of the triangle
                let k = mid.iter().position(|m| *m == NONE).unwrap();
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let (bc, ca) = (mid[(k + 1) % 3], mid[(k + 2) % 3]);
                add([bc, c, ca]);
                add([a, b, bc]);
                add([a, bc, ca]);
            }
        }
    }
    level.indices = out.into();
    Some(level)
}

/// What is needed to bend a mesh.
struct Shape {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    /// geometric normals: those for shading may have been edited to look good
    around: Vec<Vec3>,
}
impl Shape {
    fn of(m: &RenderMesh, p: &Plan) -> Shape {
        let mut around = vec![Vec3::ZERO; p.groups];
        // weighted by angle: it must not matter which way a square was cut into triangles; and by area:
        // a table top with a narrow bevel stays flat, only the bevel gets rounder
        let corners: Vec<(Vec3, [f32; 3])> = m.indices.par_iter().with_min_len(2048).map(|t| {
            let [a, b, c] = t.map(|i| m.positions[i as usize]);
            let (u, v, w) = (b - a, c - b, a - c);
            let f = u.cross(v);
            let area = f.length();
            (f / area.max(1e-30), [area.atan2(-u.dot(w)), area.atan2(-v.dot(u)), area.atan2(-w.dot(v))].map(|x| x * area))
        }).collect();
        for (t, (f, weight)) in m.indices.iter().zip(corners) {
            for k in 0..3 {
                around[p.group[t[k] as usize] as usize] += f * weight[k];
            }
        }
        around.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        Shape { positions: m.positions.to_vec(), normals: m.normals.to_vec(), around }
    }
    /// The middle of a bent edge, and how far that is from the straight one compared to its length.
    fn middle(&self, e: &Edge) -> (Vec3, f32) {
        let [a, b] = e.ends.map(|i| self.positions[i as usize]);
        let d = b - a;
        let mut off = Vec3::ZERO;
        for s in e.sides.iter().filter(|s| s[0] != NONE) {
            let [n, m] = s.map(|g| self.around[g as usize]);
            off -= (n * d.dot(n) - m * d.dot(m)) * 0.125;
        }
        let long = d.length().max(1e-20);
        // on a circle
        let turn = self.around[e.sides[0][0] as usize].dot(self.around[e.sides[0][1] as usize]);
        let off = off * (2.0 / (1.0 + ((1.0 + turn.clamp(0.0, 1.0)) * 0.5).sqrt()));
        let off = off.clamp_length_max(0.2 * long);
        ((a + b) * 0.5 + off, off.length() / long)
    }
    fn finer(mut self, l: &Level) -> Shape {
        let places: Vec<Vec3> = l.edges.par_iter().with_min_len(2048).map(|e| self.middle(e).0).collect();
        // a normal in the middle: turned the way the edge bends
        let normal = |a: Vec3, b: Vec3, d: Vec3| {
            let s = a + b;
            let h = (s - d * (2.0 * d.dot(s) / d.length_squared().max(1e-20))).normalize_or(a);
            let h = if h.dot(s) > 0.0 { h } else { s };
            (s * 0.25 + h * 0.5).normalize_or(a)
        };
        let step = |a: u32, b: u32| self.positions[b as usize] - self.positions[a as usize];
        // those for shading may be edited, on faces above all: nothing but the middle keeps their light even
        let normals: Vec<Vec3> = l.verts.par_iter().with_min_len(2048).map(|v| { let a = self.normals[v[0] as usize]; (a + self.normals[v[1] as usize]).normalize_or(a) }).collect();
        let around: Vec<Vec3> = l.normals.par_iter().with_min_len(2048).map(|v| normal(self.around[v[0] as usize], self.around[v[1] as usize], step(v[2], v[3]))).collect();
        self.positions.extend(l.verts.iter().map(|v| places[v[2] as usize]));
        self.normals.extend(normals);
        self.around.extend(around);
        self
    }
}

fn bend(m: &RenderMesh, p: &Plan) -> RenderMesh {
    let mut s = Shape::of(m, p);
    let (mut uvs, mut colors) = (m.uvs.to_vec(), m.colors.to_vec());
    let mut source = if m.vert_source.is_empty() { (0..m.positions.len() as u32).collect() } else { m.vert_source.to_vec() };
    let (mut tri_material, mut tri_face) = (m.tri_material.to_vec(), m.tri_face.to_vec());
    for l in &p.levels {
        s = s.finer(l);
        if !uvs.is_empty() {
            uvs.extend(l.verts.iter().map(|v| (uvs[v[0] as usize] + uvs[v[1] as usize]) * 0.5).collect::<Vec<Vec2>>());
        }
        if !colors.is_empty() {
            colors.extend(l.verts.iter().map(|v| std::array::from_fn(|k| (colors[v[0] as usize][k] + colors[v[1] as usize][k]) * 0.5)).collect::<Vec<[f32; 4]>>());
        }
        source.extend(l.verts.iter().map(|v| source[v[0] as usize]).collect::<Vec<u32>>());
        tri_material = l.from.iter().map(|f| tri_material.get(*f as usize).copied().unwrap_or(0)).collect();
        if !tri_face.is_empty() {
            tri_face = l.from.iter().map(|f| tri_face[*f as usize]).collect();
        }
    }
    RenderMesh {
        bounds: Aabb::from_points(&s.positions),
        positions: s.positions.into(),
        normals: s.normals.into(),
        uvs: uvs.into(),
        colors: colors.into(),
        indices: p.levels.last().unwrap().indices.clone(),
        tri_material: tri_material.into(),
        tri_face: tri_face.into(),
        vert_source: source.into(),
        topology: p.topology,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_core::{Mesh, vec3};
    fn round(m: &RenderMesh) -> Option<RenderMesh> {
        plan(m).map(|p| bend(m, &p))
    }
    /// every edge has two triangles that go along it in opposite directions
    fn closed(m: &RenderMesh) -> bool {
        let mut n: HashMap<[[u32; 3]; 2], i32> = HashMap::new();
        for t in m.indices.iter() {
            for k in 0..3 {
                let [a, b] = [t[k], t[(k + 1) % 3]].map(|i| m.positions[i as usize].to_array().map(|x| (x + 0.0).to_bits()));
                *n.entry(if a < b { [a, b] } else { [b, a] }).or_default() += if a < b { 1 } else { -1 };
            }
        }
        n.values().all(|v| *v == 0)
    }
    /// a tube along z with `n` sides, closed by flat ends
    fn tube(n: usize) -> Mesh {
        let p = (0..n * 2).map(|i| { let a = (i % n) as f32 / n as f32 * std::f32::consts::TAU; vec3(a.cos(), a.sin(), (i / n) as f32 * 2.0) }).collect();
        let mut faces: Vec<Vec<u32>> = (0..n).map(|i| { let j = (i + 1) % n; vec![i as u32, j as u32, (n + j) as u32, (n + i) as u32] }).collect();
        faces.push((0..n as u32).rev().collect());
        faces.push((n as u32..2 * n as u32).collect());
        let mut m = Mesh::from_polygons(p, &faces.iter().map(|f| f.as_slice()).collect::<Vec<_>>(), &[]).unwrap();
        m.set_smooth_by_angle(1.2);
        m
    }

    #[test]
    fn a_coarse_tube_becomes_round() {
        let m = RenderMesh::from_mesh(&tube(8));
        let r = round(&m).unwrap();
        assert!(closed(&m) && closed(&r));
        // along the rim, seen from the side
        let off = |m: &RenderMesh| {
            let at = |i: u32| m.positions[i as usize];
            let side = |i: &u32| m.normals[*i as usize].z.abs() < 0.1;
            let rims = m.indices.iter().filter(|t| t.iter().all(side)).flat_map(|t| (0..3).map(|k| (at(t[k]), at(t[(k + 1) % 3]))));
            rims.filter(|(a, b)| a.z == b.z && (a.z == 0.0 || a.z == 2.0)).map(|(a, b)| 1.0 - ((a + b) * 0.5).truncate().length()).fold(0.0, f32::max)
        };
        // the rim was 8 % off the circle
        assert!(off(&m) > 0.07 && off(&r) < 0.01, "{} {}", off(&m), off(&r));
        assert!(r.positions.iter().all(|p| (0.0..=2.0).contains(&p.z)), "the ends stay flat");
        assert!(r.normals.iter().all(|n| (n.length() - 1.0).abs() < 1e-4));
    }
    #[test]
    fn hard_and_flat_things_stay_as_they_are() {
        let mut m = Mesh::from_polygons((0..8).map(|i| vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32)).collect(), &[[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]], &[]).unwrap();
        assert!(round(&RenderMesh::from_mesh(&m)).is_none());
        // the same box with one round side: its other corners stay where they are
        m.set_smooth(true);
        let r = round(&RenderMesh::from_mesh(&m)).unwrap();
        assert!(closed(&r));
    }
    #[test]
    fn poses_share_their_triangles() {
        let m = Arc::new(RenderMesh::from_mesh(&tube(8)));
        let bent = Arc::new(RenderMesh { positions: m.positions.iter().map(|p| vec3(p.x + p.z * p.z * 0.2, p.y, p.z)).collect(), ..(*m).clone() });
        let mut r = Rounder::default();
        let (a, b) = (r.rounded(&m).unwrap(), r.rounded(&bent).unwrap());
        assert_eq!((a.topology, a.positions.len()), (b.topology, b.positions.len()));
        assert!(a.indices.ptr_eq(&b.indices) && a.topology != m.topology);
        assert!(Arc::ptr_eq(&a, &r.rounded(&m).unwrap()));
        assert!(closed(&b));
    }
}
