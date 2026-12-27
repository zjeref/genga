//! Catmull-Clark subdivision. Everything that depends only on the topology (new faces, attributes,
//! and how each new vertex is mixed from old ones) is worked out once and remembered; for a
//! character that moves only the positions are computed again.
//!
//! New vertices come in the order: old vertices, one per edge, one per face; faces in the order of
//! the corners they grew from. Vertices are placed on the limit surface, like in Blender.

use crate::carry::{Build, NONE, Rows, Sources, add_mix};
use genga_core::*;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

const HARD: f32 = f32::INFINITY;
/// Sharpness that ends after some levels is followed this deep, like Blender's default quality.
const DEEP: f32 = 3.0;
const MAX_CORNERS: usize = 80_000_000;

/// Each new point as a weighted sum of old points.
#[derive(Default)]
struct Table {
    ends: Vec<u32>,
    items: Vec<(u32, f32)>,
}
impl Table {
    fn build(rows: usize, make: impl Fn(usize, &mut Vec<(u32, f32)>) + Sync) -> Table {
        const CHUNK: usize = 4096;
        let parts: Vec<Table> = (0..rows.div_ceil(CHUNK))
            .into_par_iter()
            .map(|k| {
                let mut t = Table::default();
                let mut row = vec![];
                for i in k * CHUNK..((k + 1) * CHUNK).min(rows) {
                    row.clear();
                    make(i, &mut row);
                    t.items.extend(row.iter().filter(|x| x.1 != 0.0));
                    t.ends.push(t.items.len() as u32);
                }
                t
            })
            .collect();
        let mut out = Table { ends: Vec::with_capacity(rows), items: Vec::with_capacity(parts.iter().map(|p| p.items.len()).sum()) };
        for p in parts {
            let base = out.items.len() as u32;
            out.ends.extend(p.ends.iter().map(|e| e + base));
            out.items.extend(p.items);
        }
        out
    }
    fn apply(&self, p: &[Vec3]) -> Vec<Vec3> {
        const CHUNK: usize = 2048;
        let mut out = vec![Vec3::ZERO; self.ends.len()];
        out.par_chunks_mut(CHUNK).enumerate().for_each(|(k, out)| {
            let first = k * CHUNK;
            let mut at = if first == 0 { 0 } else { self.ends[first - 1] as usize };
            for (o, end) in out.iter_mut().zip(&self.ends[first..]) {
                let mut sum = Vec3A::ZERO;
                for (i, w) in &self.items[at..*end as usize] {
                    sum += Vec3A::from(p[*i as usize]) * *w;
                }
                *o = sum.into();
                at = *end as usize;
            }
        });
        out
    }
}

/// What refining looks at. Texture maps have one of their own, in which seams are borders.
struct Topo {
    verts: usize,
    offsets: Vec<u32>,
    corner_verts: Vec<u32>,
    corner_edges: Vec<u32>,
    edges: Vec<[u32; 2]>,
    /// per edge: 0 = smooth, less than 1 = partly sharp, more = sharp for that many levels
    sharp: Vec<f32>,
    /// vertices that stay where they are
    pinned: Vec<bool>,
    edge_corners: Rows,
    vert_edges: Rows,
    vert_corners: Rows,
}
impl Topo {
    fn new(verts: usize, offsets: Vec<u32>, corner_verts: Vec<u32>, corner_edges: Vec<u32>, edges: Vec<[u32; 2]>, mut sharp: Vec<f32>) -> Topo {
        let edge_corners = Rows::new(edges.len(), || corner_edges.iter().enumerate().map(|(c, e)| (*e, c as u32)));
        let vert_edges = Rows::new(verts, || edges.iter().enumerate().flat_map(|(i, e)| [(e[0], i as u32), (e[1], i as u32)]));
        let vert_corners = Rows::new(verts, || corner_verts.iter().enumerate().map(|(c, v)| (*v, c as u32)));
        for (e, s) in sharp.iter_mut().enumerate() {
            if edge_corners.of(e).len() != 2 {
                *s = HARD;
            }
        }
        Topo { verts, offsets, corner_verts, corner_edges, edges, sharp, pinned: vec![], edge_corners, vert_edges, vert_corners }
    }
    fn faces(&self) -> usize {
        self.offsets.len() - 1
    }
    fn face_of(&self) -> Vec<u32> {
        let mut out = vec![0; self.corner_verts.len()];
        for f in 0..self.faces() {
            out[self.offsets[f] as usize..self.offsets[f + 1] as usize].fill(f as u32);
        }
        out
    }
    /// Edges that shape a vertex: loose ones only count where there is nothing else.
    fn around(&self, v: usize) -> impl Iterator<Item = u32> + Clone + '_ {
        let solid = !self.vert_corners.of(v).is_empty();
        self.vert_edges.of(v).iter().copied().filter(move |e| !solid || !self.edge_corners.of(*e as usize).is_empty())
    }
    fn other(&self, e: u32, v: usize) -> u32 {
        let [a, b] = self.edges[e as usize];
        if a == v as u32 { b } else { a }
    }

    /// One level: the new points and the finer topology.
    fn refine(&self, simple: bool) -> (Table, Topo) {
        let face_of = self.face_of();
        let (nv, ne, nf) = (self.verts, self.edges.len(), self.faces());
        let face = |f: u32, k: f32, row: &mut Vec<(u32, f32)>| {
            let c = &self.corner_verts[self.offsets[f as usize] as usize..self.offsets[f as usize + 1] as usize];
            c.iter().for_each(|v| add_mix(row, &[(*v, 1.0)], k / c.len() as f32));
        };
        let table = Table::build(nv + ne + nf, |i, row| {
            if i >= nv + ne {
                face((i - nv - ne) as u32, 1.0, row);
            } else if i >= nv {
                let e = i - nv;
                let [a, b] = self.edges[e];
                let s = if simple { 1.0 } else { self.sharp[e].min(1.0) };
                let k = 0.25 + 0.25 * s;
                row.extend([(a, k), (b, k)]);
                if s < 1.0 {
                    self.edge_corners.of(e).iter().for_each(|c| face(face_of[*c as usize], 0.25 * (1.0 - s), row));
                }
            } else if simple || self.pinned.get(i).is_some_and(|p| *p) {
                row.push((i as u32, 1.0));
            } else {
                // the rule before and after this level, mixed where sharpness runs out in between
                // 1 = smooth, 2 = along a sharp line, 3 = corner; loose lines end in corners
                let loose = self.vert_corners.of(i).is_empty();
                let count = |over: f32| match self.around(i).filter(|e| self.sharp[*e as usize] > over).count() {
                    2 => 2,
                    n if n > 2 || loose => 3,
                    _ => 1,
                };
                let (now, next) = (count(0.0), count(1.0));
                let w = if now == next {
                    1.0
                } else {
                    let (n, sum) = self.around(i).map(|e| self.sharp[e as usize]).filter(|s| *s > 0.0 && *s <= 1.0).fold((0, 0.0), |a, s| (a.0 + 1, a.1 + s));
                    sum / n as f32
                };
                for (rule, over, k) in [(now, 0.0, w), (next, 1.0, 1.0 - w)] {
                    if k == 0.0 {
                        continue;
                    }
                    match rule {
                        1 => {
                            let corners = self.vert_corners.of(i);
                            let n = self.around(i).count() as f32;
                            add_mix(row, &[(i as u32, (n - 2.0) / n)], k);
                            self.around(i).for_each(|e| add_mix(row, &[(self.other(e, i), 1.0)], k / (n * n)));
                            corners.iter().for_each(|c| face(face_of[*c as usize], k / (n * corners.len() as f32), row));
                        }
                        2 => {
                            add_mix(row, &[(i as u32, 0.75)], k);
                            self.around(i).filter(|e| self.sharp[*e as usize] > over).for_each(|e| add_mix(row, &[(self.other(e, i), 0.125)], k));
                        }
                        _ => add_mix(row, &[(i as u32, 1.0)], k),
                    }
                }
            }
        });

        let corners = self.corner_verts.len();
        let mut edges = Vec::with_capacity(2 * ne + corners);
        let mut sharp = Vec::with_capacity(2 * ne + corners);
        for (e, [a, b]) in self.edges.iter().enumerate() {
            let mid = (nv + e) as u32;
            edges.extend([[*a, mid], [mid, *b]]);
            let s = (self.sharp[e] - 1.0).max(0.0);
            sharp.extend([s, s]);
        }
        edges.extend((0..corners).map(|c| [nv as u32 + self.corner_edges[c], (nv + ne) as u32 + face_of[c]]));
        sharp.resize(edges.len(), 0.0);
        let half = |e: u32, v: u32| 2 * e + (self.edges[e as usize][0] != v) as u32;
        let (mut corner_verts, mut corner_edges) = (Vec::with_capacity(4 * corners), Vec::with_capacity(4 * corners));
        for f in 0..nf {
            let (s, e) = (self.offsets[f] as usize, self.offsets[f + 1] as usize);
            for c in s..e {
                let p = if c == s { e - 1 } else { c - 1 };
                let (v, out, back) = (self.corner_verts[c], self.corner_edges[c], self.corner_edges[p]);
                corner_verts.extend([v, nv as u32 + out, (nv + ne + f) as u32, nv as u32 + back]);
                corner_edges.extend([half(out, v), (2 * ne + c) as u32, (2 * ne + p) as u32, half(back, v)]);
            }
        }
        let mut t = Topo::new(nv + ne + nf, (0..=corners as u32).map(|c| c * 4).collect(), corner_verts, corner_edges, edges, sharp);
        if !self.pinned.is_empty() {
            t.pinned = self.pinned.clone();
            t.pinned.extend((0..ne).map(|e| self.sharp[e] == HARD));
            t.pinned.resize(t.verts, false);
        }
        (table, t)
    }

    /// Where the points end up after endless refinement. All faces are quads; `level` were refined.
    fn limit(&self, level: u32) -> Table {
        Table::build(self.verts, |v, row| {
            let edges: Vec<u32> = self.around(v).collect();
            let hard = edges.iter().filter(|e| self.sharp[**e as usize] == HARD).count();
            let rest = edges.iter().map(|e| self.sharp[*e as usize]).filter(|s| *s < HARD).fold(0.0f32, f32::max).min(DEEP - level as f32);
            let n = edges.len();
            let corners = self.vert_corners.of(v);
            if hard > 2 || (corners.is_empty() && n != 2) || self.pinned.get(v).is_some_and(|p| *p) || (hard == 0 && n != corners.len()) {
                row.push((v as u32, 1.0));
                return;
            }
            let quad = |c: u32| {
                // (next, opposite, previous) in this corner's quad
                let s = c / 4 * 4;
                [1, 2, 3].map(|k| self.corner_verts[(s + (c + k - s) % 4) as usize])
            };
            if rest <= 0.0 {
                if hard == 2 {
                    row.push((v as u32, 4.0 / 6.0));
                    edges.iter().filter(|e| self.sharp[**e as usize] == HARD).for_each(|e| add_mix(row, &[(self.other(*e, v), 1.0 / 6.0)], 1.0));
                } else {
                    let k = 1.0 / (n * (n + 5)) as f32;
                    row.push((v as u32, (n * n) as f32 * k));
                    edges.iter().for_each(|e| add_mix(row, &[(self.other(*e, v), 4.0 * k)], 1.0));
                    corners.iter().for_each(|c| add_mix(row, &[(quad(*c)[1], k)], 1.0));
                }
                return;
            }
            // Some sharpness is left: keep refining just the ring around this vertex. Each point of
            // the ring (centre, edge ends, opposite corners) is a row over the ring we started with.
            let ids: Vec<u32> = std::iter::once(v as u32).chain(edges.iter().map(|e| self.other(*e, v))).chain(corners.iter().map(|c| quad(*c)[1])).collect();
            let size = ids.len();
            let mut ring: Vec<Vec<f32>> = (0..size).map(|i| (0..size).map(|j| (i == j) as u32 as f32).collect()).collect();
            let mut sharp: Vec<f32> = edges.iter().map(|e| self.sharp[*e as usize]).collect();
            // per corner: its two edges
            let sides: Vec<[usize; 2]> = corners.iter().map(|c| { let q = quad(*c); [q[0], q[2]].map(|o| edges.iter().position(|e| self.other(*e, v) == o).unwrap_or(0)) }).collect();
            let sum = |ring: &[Vec<f32>], items: &[(usize, f32)]| (0..size).map(|j| items.iter().map(|(i, w)| ring[*i][j] * w).sum::<f32>()).collect::<Vec<f32>>();
            for _ in 0..(DEEP as u32).saturating_sub(level) {
                let face: Vec<Vec<f32>> = sides.iter().enumerate().map(|(k, [a, b])| sum(&ring, &[(0, 0.25), (1 + a, 0.25), (1 + b, 0.25), (1 + n + k, 0.25)])).collect();
                let mut next = vec![];
                let count = |over: f32| sharp.iter().filter(|s| **s > over).count().min(3).max(1);
                let (now, after) = (count(0.0), count(1.0));
                let ending: Vec<f32> = sharp.iter().copied().filter(|s| *s > 0.0 && *s <= 1.0).collect();
                let w = if now == after { 1.0 } else { ending.iter().sum::<f32>() / ending.len() as f32 };
                let mut centre = vec![0.0; size];
                for (rule, over, k) in [(now, 0.0, w), (after, 1.0, 1.0 - w)] {
                    let r = match rule {
                        1 => {
                            let nn = (n * n) as f32;
                            let mut items = vec![(0, (n as f32 - 2.0) / n as f32)];
                            items.extend((0..n).map(|i| (1 + i, 1.0 / nn)));
                            let mut r = sum(&ring, &items);
                            face.iter().for_each(|f| r.iter_mut().zip(f).for_each(|(r, f)| *r += f / nn));
                            r
                        }
                        2 => sum(&ring, &std::iter::once((0, 0.75)).chain((0..n).filter(|i| sharp[*i] > over).map(|i| (1 + i, 0.125))).collect::<Vec<_>>()),
                        _ => ring[0].clone(),
                    };
                    centre.iter_mut().zip(r).for_each(|(c, r)| *c += r * k);
                }
                next.push(centre);
                for i in 0..n {
                    let s = sharp[i].min(1.0);
                    let mut r = sum(&ring, &[(0, 0.25 + 0.25 * s), (1 + i, 0.25 + 0.25 * s)]);
                    if s < 1.0 {
                        sides.iter().zip(&face).filter(|(x, _)| x.contains(&i)).for_each(|(_, f)| r.iter_mut().zip(f).for_each(|(r, f)| *r += f * 0.25 * (1.0 - s)));
                    }
                    next.push(r);
                }
                next.extend(face);
                ring = next;
                sharp.iter_mut().for_each(|s| *s = (*s - 1.0).max(0.0));
            }
            let r = if hard == 2 {
                sum(&ring, &std::iter::once((0, 4.0 / 6.0)).chain((0..n).filter(|i| sharp[*i] == HARD).map(|i| (1 + i, 1.0 / 6.0))).collect::<Vec<_>>())
            } else {
                let k = 1.0 / (n * (n + 5)) as f32;
                sum(&ring, &std::iter::once((0, (n * n) as f32 * k)).chain((0..n).map(|i| (1 + i, 4.0 * k))).chain((0..corners.len()).map(|i| (1 + n + i, k))).collect::<Vec<_>>())
            };
            ids.iter().zip(r).for_each(|(i, w)| add_mix(row, &[(*i, 1.0)], w));
        })
    }
}

/// Everything about one subdivision except the positions.
struct Plan {
    levels: u32,
    kind: SubdivisionType,
    creases: bool,
    /// the mesh it was made for, without positions
    source: Mesh,
    tables: Vec<Table>,
    mesh: Mesh,
}
impl Plan {
    fn new(m: &Mesh, levels: u32, kind: SubdivisionType, creases: bool) -> Plan {
        let simple = kind == SubdivisionType::Simple;
        let sharp: Vec<f32> = match m.edge_crease.len() {
            0 => vec![0.0; m.edge_count()],
            _ if !creases => vec![0.0; m.edge_count()],
            _ => m.edge_crease.iter().map(|c| if *c >= 1.0 { HARD } else { (c.max(0.0).powi(2) * 10.0).min(DEEP) }).collect(),
        };
        let offsets = if m.face_offsets.is_empty() { vec![0] } else { m.face_offsets.to_vec() };
        let mut topo = Topo::new(m.vert_count(), offsets.clone(), m.corner_verts.to_vec(), m.corner_edges.to_vec(), m.edges.to_vec(), sharp);
        let mut uvs: Vec<(Topo, Vec<Vec3>)> = if simple { vec![] } else { m.uv_maps.iter().map(|u| uv_topo(m, &u.data, &offsets)).collect() };
        let mut tables = vec![];
        let mut mesh = Mesh { corner_normals: Buf::new(), shape_keys: vec![], ..stripped(m) };
        if !simple {
            mesh.uv_maps.iter_mut().for_each(|u| u.data = Buf::new());
        }
        mesh.positions = vec![Vec3::ZERO; m.vert_count()].into();
        for _ in 0..levels {
            let (t, finer) = topo.refine(simple);
            mesh = linear(&mesh, &topo, &finer);
            for (topo, uv) in &mut uvs {
                let (t, finer) = topo.refine(false);
                (*topo, *uv) = (finer, t.apply(uv));
            }
            tables.push(t);
            topo = finer;
        }
        if !simple {
            tables.push(topo.limit(levels));
        }
        for (u, (topo, uv)) in mesh.uv_maps.iter_mut().zip(&uvs) {
            let uv = topo.limit(levels).apply(uv);
            u.data = topo.corner_verts.par_iter().map(|v| uv[*v as usize].truncate()).collect::<Vec<_>>().into();
        }
        mesh.positions = Buf::new();
        Plan { levels, kind, creases, source: stripped(m), tables, mesh }
    }
    fn fits(&self, m: &Mesh, levels: u32, kind: SubdivisionType, creases: bool) -> bool {
        (self.levels, self.kind, self.creases) == (levels, kind, creases) && self.source.edges.len() == m.edges.len() && self.source == stripped(m)
    }
    fn run(&self, m: &Mesh) -> Mesh {
        let place = |p: &[Vec3]| -> Buf<Vec3> {
            let mut p = self.tables[0].apply(p);
            self.tables[1..].iter().for_each(|t| p = t.apply(&p));
            p.into()
        };
        let mut out = self.mesh.clone();
        out.positions = place(&m.positions);
        out.shape_keys = m.shape_keys.iter().filter(|k| k.positions.len() == m.vert_count()).map(|k| ShapeKey { name: k.name.clone(), positions: place(&k.positions) }).collect();
        out
    }
}
/// What two meshes must share to use the same plan.
fn stripped(m: &Mesh) -> Mesh {
    Mesh { primitive: None, positions: Buf::new(), corner_normals: Buf::new(), shape_keys: vec![], vert_select: Buf::new(), edge_select: Buf::new(), face_select: Buf::new(), ..m.clone() }
}

/// Attributes one level finer, everything halfway between its neighbours.
fn linear(m: &Mesh, old: &Topo, new: &Topo) -> Mesh {
    let corners = old.corner_verts.len();
    let mut b = Build::new(m);
    b.pos = vec![Vec3::ZERO; new.verts];
    let mut verts = Sources::with_capacity(new.verts);
    (0..old.verts as u32).for_each(|v| verts.one(v));
    old.edges.iter().for_each(|e| verts.mix(&[(e[0], 0.5), (e[1], 0.5)]));
    let mut mix = vec![];
    let mut face = Vec::with_capacity(corners);
    let mut from = Sources::with_capacity(4 * corners);
    // corner data is rare besides UVs, which are smoothed elsewhere
    let any = !m.uv_maps.is_empty() || m.colors.iter().any(|c| c.domain == Domain::Corner) || m.attributes.iter().any(|a| a.domain == Domain::Corner);
    for f in 0..old.faces() {
        let (s, e) = (old.offsets[f], old.offsets[f + 1]);
        let k = 1.0 / (e - s) as f32;
        mix.clear();
        mix.extend(old.corner_verts[s as usize..e as usize].iter().map(|v| (*v, k)));
        verts.mix(&mix);
        if any {
            mix.iter_mut().zip(s..e).for_each(|(m, c)| m.0 = c);
        }
        for c in s..e {
            face.push(f as u32);
            if any {
                let (n, p) = (if c + 1 == e { s } else { c + 1 }, if c == s { e - 1 } else { c - 1 });
                from.one(c);
                from.mix(&[(c, 0.5), (n, 0.5)]);
                from.mix(&mix);
                from.mix(&[(p, 0.5), (c, 0.5)]);
            }
        }
    }
    b.verts = verts;
    b.corners = if any { from } else { Sources::from_ids(vec![NONE; 4 * corners]) };
    b.offsets = new.offsets.clone();
    b.corner_verts = new.corner_verts.clone();
    b.faces = face;
    let mut edge_from: Vec<u32> = (0..old.edges.len() as u32).flat_map(|e| [e, e]).collect();
    edge_from.resize(new.edges.len(), NONE);
    b.assemble(new.edges.clone(), new.corner_edges.clone(), edge_from)
}

/// A texture map as a flat mesh: corners of a vertex with equal coordinates are one point.
fn uv_topo(m: &Mesh, uv: &[Vec2], offsets: &[u32]) -> (Topo, Vec<Vec3>) {
    let mut points: Vec<Vec3> = vec![];
    let mut corner_verts = vec![0u32; m.corner_count()];
    let corners = crate::carry::vert_corners(m);
    for v in 0..m.vert_count() {
        let first = points.len();
        for &c in corners.of(v) {
            let p = uv.get(c as usize).copied().unwrap_or(Vec2::ZERO).extend(0.0);
            let i = match points[first..].iter().position(|q| *q == p) {
                Some(i) => first + i,
                None => { points.push(p); points.len() - 1 }
            };
            corner_verts[c as usize] = i as u32;
        }
    }
    let (edges, corner_edges, _) = crate::carry::derive_edges(points.len(), offsets, &corner_verts, &[]);
    let sharp = vec![0.0; edges.len()];
    let mut t = Topo::new(points.len(), offsets.to_vec(), corner_verts, corner_edges, edges, sharp);
    t.pinned = vec![false; t.verts];
    for (e, s) in t.edges.iter().zip(&t.sharp) {
        if *s == HARD {
            e.iter().for_each(|v| t.pinned[*v as usize] = true);
        }
    }
    (t, points)
}

/// Subdivide `levels` times. Level 0 gives the mesh itself back. Very high levels are lowered to
/// what fits into memory.
pub fn subdivide(m: &Arc<Mesh>, levels: u32, kind: SubdivisionType, creases: bool) -> Arc<Mesh> {
    let mut levels = levels.min(11);
    while levels > 0 && (m.corner_count().max(m.edge_count()) as u64) << (2 * levels) > MAX_CORNERS as u64 {
        levels -= 1;
    }
    if levels == 0 || m.edges.is_empty() {
        return m.clone();
    }
    static PLANS: Mutex<Vec<Arc<Plan>>> = Mutex::new(vec![]);
    let known: Vec<Arc<Plan>> = PLANS.lock().unwrap().clone();
    if let Some(p) = known.iter().rev().find(|p| p.fits(m, levels, kind, creases)) {
        let mut plans = PLANS.lock().unwrap();
        if let Some(i) = plans.iter().position(|x| Arc::ptr_eq(x, p)) {
            // most recently used last
            let x = plans.remove(i);
            plans.push(x);
        }
        drop(plans);
        return Arc::new(p.run(m));
    }
    let p = Arc::new(Plan::new(m, levels, kind, creases));
    let mut plans = PLANS.lock().unwrap();
    plans.push(p.clone());
    let mut size = 0;
    let keep = plans.iter().rev().take(32).take_while(|p| { size += p.mesh.corner_count(); size < 40_000_000 }).count().max(1);
    let drop_first = plans.len() - keep;
    plans.drain(..drop_first);
    drop(plans);
    Arc::new(p.run(m))
}
