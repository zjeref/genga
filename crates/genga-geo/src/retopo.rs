//! A new mesh of even quads for an old surface, with edges that follow its shape.
//!
//! The method is "Instant Field-Aligned Meshes" (Jakob, Tarini, Panozzo, Sorkine-Hornung, 2015): a
//! field of directions and then a field of grid positions are smoothed over the surface, coarse to
//! fine. The formulas for matching two neighbours follow the authors' Instant Meshes (BSD licence).
//! The faces are made differently: everything that belongs to one grid point is collapsed on the
//! triangle mesh itself, and only where that keeps the surface whole. So a closed surface stays
//! closed, always.

use crate::{bvh::MeshBvh, edit, fill, topo::*};
use genga_core::{glam::{IVec3, ivec3}, *};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Retopo {
    /// about this many faces
    pub faces: usize,
    /// only quads; `false`: even triangles
    pub quads: bool,
    /// edges sharper than this (radians) stay sharp; `None`: none
    pub sharp: Option<f32>,
    /// smaller faces where the shape is thin or strongly curved, 0 (all the same size) to 1
    pub adapt: f32,
    /// build one half and mirror it: axis (0 = x) and place of the plane along it
    pub mirror: Option<(usize, f32)>,
    pub seed: u64,
}
impl Default for Retopo {
    fn default() -> Self {
        Retopo { faces: 5000, quads: true, sharp: Some(40f32.to_radians()), adapt: 0.5, mirror: None, seed: 0 }
    }
}

/// Smaller pieces than this many faces vanish.
const LEAST: f32 = 4.0;

/// A new surface of even faces on top of `m`. Data of the old one (UVs, weights...) does not carry
/// over; bake or transfer it.
pub fn retopo(m: &Mesh, o: &Retopo) -> Result<Mesh> {
    let Some((axis, at)) = o.mirror else { return whole(m, o) };
    let mut n = Vec3::ZERO;
    n[axis.min(2)] = 1.0;
    // the half with more to it: a dent or a hole is less of a loss there
    let plain = Tris::of(m)?.mesh()?;
    let all = vec![true; plain.face_count()];
    let half = |c| edit::bisect(&plain, &all, n * at, n, c, false).map(|e| e.mesh);
    let (low, high) = (half(edit::Clear::Above)?, half(edit::Clear::Below)?);
    let area = |m: &Mesh| Tris::of(m).map_or(0.0, |t| t.area());
    let (side, keep) = if area(&low) > area(&high) { (low, -1.0) } else { (high, 1.0) };
    let half = whole(&side, &Retopo { faces: (o.faces / 2).max(6), mirror: None, ..o.clone() })?;
    // the cut lies exactly on the plane; what ended up beyond it comes back
    let t = Topo::new(&half);
    let (users, normals) = (t.edge_corners(), half.face_normals());
    let near = (area(&side) / half.face_count().max(1) as f32).sqrt() * 0.25;
    let mut on = vec![false; half.vert_count()];
    for (e, [a, b]) in half.edges.iter().enumerate() {
        let off = |v: u32| (half.positions[v as usize][axis] - at).abs();
        if users[e].len() == 1 && off(*a) < near && off(*b) < near {
            (on[*a as usize], on[*b as usize]) = (true, true);
        }
    }
    let mut p = half.positions.to_vec();
    p.iter_mut().zip(&on).for_each(|(p, on)| p[axis] = if *on { at } else { at + ((p[axis] - at) * keep).max(near * 0.02) * keep });
    let mut other: Vec<u32> = (0..p.len() as u32).collect();
    for v in (0..on.len()).filter(|v| !on[*v]) {
        other[v] = p.len() as u32;
        let mut q = p[v];
        q[axis] = 2.0 * at - q[axis];
        p.push(q);
    }
    let mut faces: Vec<Vec<u32>> = half.faces().map(|f| f.to_vec()).collect();
    faces.extend(half.faces().map(|f| f.iter().rev().map(|v| other[*v as usize]).collect::<Vec<u32>>()));
    let mut out = Mesh::from_polygons(p, &faces, &[])?;
    out.set_smooth(true);
    // sharp lines on both sides; along the plane only where the two halves meet at an angle
    if let Some(limit) = o.sharp {
        let mut line: HashSet<[u32; 2]> = HashSet::new();
        for (e, [a, b]) in half.edges.iter().enumerate().filter(|(e, _)| half.edge_sharp.get(*e).is_some_and(|s| *s != 0)) {
            if !(on[*a as usize] && on[*b as usize]) {
                line.extend([key(*a, *b), key(other[*a as usize], other[*b as usize])]);
            } else if let [c] = &users[e] {
                let f = t.corner_face()[*c as usize];
                line.extend((normals[f as usize][axis].abs() > (limit * 0.5).sin()).then_some(key(*a, *b)));
            }
        }
        out.edge_sharp = out.edges.iter().map(|e| line.contains(&key(e[0], e[1])) as u8).collect::<Vec<u8>>().into();
    }
    Ok(out)
}
/// Share of the surface, 0 to 1, where `new` is wrong: places of the old surface with nothing of the new
/// one within the length of a face, or new faces that look the other way than what lies under them.
/// Parts thinner than a face and small holes make it large; then more faces help, or [`crate::decimate`].
pub fn misfit(new: &Mesh, old: &Mesh) -> f32 {
    if new.face_count() == 0 || old.face_count() == 0 {
        return 1.0;
    }
    let area: f32 = (0..new.face_count()).map(|f| new.face_normal_raw(f).length() * 0.5).sum();
    let side = (area / new.face_count() as f32).sqrt();
    let (on, oo) = (MeshBvh::new(new), MeshBvh::new(old));
    let step = (old.vert_count() / 20_000).max(1);
    let spots: Vec<Vec3> = old.positions.iter().step_by(step).copied().collect();
    let far = spots.par_iter().filter(|p| on.nearest(**p, side).is_none()).count() as f32 / spots.len().max(1) as f32;
    let (bad, all) = (0..new.face_count())
        .into_par_iter()
        .map(|f| {
            let n = new.face_normal_raw(f);
            let under = oo.nearest(new.face_center(f), side * 2.0).map(|h| old.face_normal_raw(h.face as usize).normalize_or_zero());
            (if under.is_none_or(|u| n.normalize_or_zero().dot(u) < -0.2) { n.length() } else { 0.0 }, n.length())
        })
        .reduce(|| (0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    far.max(bad / all.max(1e-12))
}
fn whole(m: &Mesh, o: &Retopo) -> Result<Mesh> {
    let base = Tris::of(m)?;
    let area = base.area();
    if base.tri.is_empty() || !(area > 0.0) {
        return Err(Error::invalid("the mesh has no surface to rebuild"));
    }
    let goal = o.faces.clamp(12, 2_000_000) as f32;
    let tree = MeshBvh::new(m);
    // all quads come from halving a coarser mesh; a grid cell is one quad or two triangles
    let cells = if o.quads { goal / 4.0 } else { goal / 2.0 };
    let mut size = (area / cells).sqrt();
    let mut best: Option<Mesh> = None;
    for _ in 0..3 {
        let out = attempt(&base, &tree, size, o);
        let n = out.face_count().max(1) as f32;
        let off = |f: usize| (f.max(1) as f32 / goal).ln().abs();
        let better = best.as_ref().is_none_or(|b| off(out.face_count()) < off(b.face_count()));
        if better {
            best = Some(out);
        }
        if !better || (n / goal - 1.0).abs() < 0.12 {
            break;
        }
        size *= (n / goal).sqrt().clamp(0.4, 2.5);
    }
    let out = best.unwrap_or_default();
    if out.face_count() == 0 {
        return Err(Error::invalid(format!("{} faces are too few for this shape; ask for more", o.faces)));
    }
    Ok(out)
}

fn attempt(base: &Tris, tree: &MeshBvh, size: f32, o: &Retopo) -> Mesh {
    let mut t = base.clone();
    t.drop_specks(size * size * LEAST);
    if t.tri.is_empty() {
        return Mesh::default();
    }
    // the grid needs a few points per cell
    let limit = size * 0.45;
    while t.split(limit) {}
    let lines = Lines::find(&t, o.sharp);
    let sizes = sizes(&t, tree, size, o.adapt);
    let levels = levels(&t, &lines, &sizes);
    let dir = directions(&levels, o.seed);
    let at = positions(&levels, &dir);
    let mut net = Net::new(&t, &lines, &levels[0], dir, at);
    net.collapse();
    let mut out = Draft { pos: net.points(), kind: std::mem::take(&mut net.kind), faces: net.tri.iter().map(|t| t.to_vec()).collect(), line: std::mem::take(&mut net.line) };
    if o.quads {
        out.faces = pair(&net.tri, &out, &net.dir);
        out.drop_doublets();
        out.halve();
    }
    out.settle(&lines, tree);
    out.finish(o.sharp)
}

// ---------------------------------------------------------------- the surface as triangles

#[derive(Clone, Default)]
struct Tris {
    pos: Vec<Vec3>,
    tri: Vec<[u32; 3]>,
}
/// Sides of triangles that lie on each other: `[a, b]` with a < b, and the triangle sides (3 t + k).
fn sides(tri: &[[u32; 3]]) -> Vec<([u32; 2], u32)> {
    let mut s: Vec<([u32; 2], u32)> = tri.par_iter().enumerate().flat_map_iter(|(i, t)| (0..3).map(move |k| { let (a, b) = (t[k], t[(k + 1) % 3]); ([a.min(b), a.max(b)], (i * 3 + k) as u32) })).collect();
    s.par_sort_unstable();
    s
}
impl Tris {
    fn of(m: &Mesh) -> Result<Tris> {
        if !m.positions.iter().all(|p| p.is_finite()) {
            return Err(Error::invalid("the mesh has points at infinity; run mesh.repair first"));
        }
        let (corners, _) = fill::triangles(m);
        let mut t = Tris { pos: m.positions.to_vec(), tri: corners.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect() };
        t.weld();
        t.make_manifold();
        t.compact();
        Ok(t)
    }
    /// Join points at the same place: files split them at UV seams.
    fn weld(&mut self) {
        let mut first: HashMap<[u32; 3], u32> = HashMap::with_capacity(self.pos.len());
        let to: Vec<u32> = self.pos.iter().enumerate().map(|(i, p)| *first.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert(i as u32)).collect();
        self.tri.iter_mut().for_each(|t| *t = t.map(|v| to[v as usize]));
        self.tri.retain(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]);
    }
    /// At most two triangles per edge, one fan per point: further ones get points of their own.
    fn make_manifold(&mut self) {
        let mut joined = Union::new(self.tri.len() * 3);
        let s = sides(&self.tri);
        for g in s.chunk_by(|a, b| a.0 == b.0) {
            // the same edge run through in opposite directions belongs together
            let (mut fwd, mut back): (Vec<u32>, Vec<u32>) = g.iter().map(|x| x.1).partition(|c| self.tri[(c / 3) as usize][(c % 3) as usize] == g[0].0[0]);
            if g.len() > 2 || fwd.len() != back.len() {
                let n = fwd.len().min(back.len());
                fwd.truncate(n);
                back.truncate(n);
            }
            for (a, b) in fwd.iter().zip(&back) {
                let next = |c: u32| c / 3 * 3 + (c + 1) % 3;
                joined.join(*a, next(*b));
                joined.join(next(*a), *b);
            }
        }
        let (group, n) = joined.groups();
        let mut pos = vec![Vec3::ZERO; n];
        for (c, g) in group.iter().enumerate() {
            pos[*g as usize] = self.pos[self.tri[c / 3][c % 3] as usize];
        }
        self.tri.iter_mut().enumerate().for_each(|(i, t)| *t = std::array::from_fn(|k| group[i * 3 + k]));
        self.pos = pos;
    }
    fn compact(&mut self) {
        let mut to = vec![NONE; self.pos.len()];
        let mut pos = vec![];
        for v in self.tri.iter_mut().flatten() {
            let n = &mut to[*v as usize];
            if *n == NONE {
                *n = pos.len() as u32;
                pos.push(self.pos[*v as usize]);
            }
            *v = *n;
        }
        self.pos = pos;
    }
    fn at(&self, t: &[u32; 3]) -> [Vec3; 3] {
        t.map(|v| self.pos[v as usize])
    }
    fn mesh(self) -> Result<Mesh> {
        Mesh::from_polygons(self.pos, &self.tri, &[])
    }
    fn area(&self) -> f32 {
        self.tri.par_iter().map(|t| { let [a, b, c] = self.at(t); (b - a).cross(c - a).length() as f64 * 0.5 }).sum::<f64>() as f32
    }
    fn drop_specks(&mut self, least: f32) {
        let mut u = Union::new(self.pos.len());
        for t in &self.tri {
            u.join(t[0], t[1]);
            u.join(t[1], t[2]);
        }
        let (group, n) = u.groups();
        let mut area = vec![0f32; n];
        for t in &self.tri {
            let [a, b, c] = self.at(t);
            area[group[t[0] as usize] as usize] += (b - a).cross(c - a).length() * 0.5;
        }
        let most = area.iter().copied().fold(0.0, f32::max);
        self.tri.retain(|t| { let a = area[group[t[0] as usize] as usize]; a >= least || a == most });
        self.compact();
    }
    /// Halve all edges longer than `limit`. `false` when there are none.
    fn split(&mut self, limit: f32) -> bool {
        let s = sides(&self.tri);
        let mut mid = vec![NONE; self.tri.len() * 3];
        let before = self.pos.len();
        for g in s.chunk_by(|a, b| a.0 == b.0) {
            let [a, b] = g[0].0.map(|v| self.pos[v as usize]);
            if a.distance_squared(b) > limit * limit {
                g.iter().for_each(|x| mid[x.1 as usize] = self.pos.len() as u32);
                self.pos.push((a + b) * 0.5);
            }
        }
        if self.pos.len() == before || self.pos.len() > 12_000_000 {
            return false;
        }
        let (pos, old) = (&self.pos, std::mem::take(&mut self.tri));
        self.tri = old
            .par_iter()
            .enumerate()
            .flat_map_iter(|(i, t)| {
                let m = &mid[i * 3..i * 3 + 3];
                let n = m.iter().filter(|x| **x != NONE).count();
                let mut out: Vec<[u32; 3]> = Vec::with_capacity(4);
                // turned so that the side that is alone comes first
                let k = match n {
                    1 => (0..3).find(|k| m[*k] != NONE),
                    2 => (0..3).find(|k| m[*k] == NONE),
                    _ => None,
                }.unwrap_or(0);
                let ([a, b, c], [x, y, z]) = (std::array::from_fn(|j| t[(k + j) % 3]), std::array::from_fn(|j| m[(k + j) % 3]));
                match n {
                    0 => out.push(*t),
                    1 => out.extend([[a, x, c], [x, b, c]]),
                    2 => {
                        out.push([y, c, z]);
                        let d = |i: u32, j: u32| pos[i as usize].distance_squared(pos[j as usize]);
                        if d(a, y) < d(b, z) { out.extend([[a, b, y], [a, y, z]]) } else { out.extend([[a, b, z], [b, y, z]]) }
                    }
                    _ => out.extend([[a, x, z], [x, b, y], [z, y, c], [x, y, z]]),
                }
                out.into_iter()
            })
            .collect();
        true
    }
    fn normals(&self) -> (Vec<Vec3>, Vec<f32>) {
        let (mut n, mut area) = (vec![Vec3::ZERO; self.pos.len()], vec![0f32; self.pos.len()]);
        for t in &self.tri {
            let p = self.at(t);
            let x = (p[1] - p[0]).cross(p[2] - p[0]);
            for k in 0..3 {
                let (u, w) = (p[(k + 1) % 3] - p[k], p[(k + 2) % 3] - p[k]);
                let angle = u.angle_between(w);
                if angle.is_finite() {
                    n[t[k] as usize] += x.normalize_or_zero() * angle;
                }
                area[t[k] as usize] += x.length() / 6.0;
            }
        }
        n.par_iter_mut().for_each(|n| *n = n.normalize_or(Vec3::Z));
        (n, area)
    }
}

// ---------------------------------------------------------------- lines to keep

const FREE: u8 = 0;
const ON_LINE: u8 = 1;
const CORNER: u8 = 2;

/// Sharp edges and borders of the surface.
struct Lines {
    /// per point: FREE, ON_LINE or CORNER
    kind: Vec<u8>,
    /// direction of the line at each point of it
    along: Vec<Vec3>,
    edges: HashSet<[u32; 2]>,
    segments: Vec<[Vec3; 2]>,
    cells: HashMap<IVec3, Vec<u32>>,
    cell: f32,
}
impl Lines {
    fn find(t: &Tris, sharp: Option<f32>) -> Lines {
        let s = sides(&t.tri);
        let normal = |c: u32| { let [a, b, c] = t.at(&t.tri[(c / 3) as usize]); (b - a).cross(c - a).normalize_or_zero() };
        let cos = sharp.map_or(-2.0, f32::cos);
        let mut edges: Vec<[u32; 2]> = s
            .chunk_by(|a, b| a.0 == b.0)
            .filter(|g| g.len() != 2 || { let (a, b) = (normal(g[0].1), normal(g[1].1)); a != Vec3::ZERO && b != Vec3::ZERO && a.dot(b) < cos })
            .map(|g| g[0].0)
            .collect();
        let border: HashSet<[u32; 2]> = s.chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() == 1).map(|g| g[0].0).collect();
        // short stray creases are noise, not design
        let mut u = Union::new(t.pos.len());
        edges.iter().for_each(|e| { u.join(e[0], e[1]); });
        let (group, n) = u.groups();
        let mut length = vec![0f32; n];
        edges.iter().for_each(|e| length[group[e[0] as usize] as usize] += t.pos[e[0] as usize].distance(t.pos[e[1] as usize]));
        let typical = (t.area() / t.tri.len() as f32).sqrt();
        edges.retain(|e| length[group[e[0] as usize] as usize] > typical * 12.0 || border.contains(e));
        let at = Rows::build(t.pos.len(), edges.iter().flat_map(|e| [(e[0], e[1]), (e[1], e[0])]));
        let (mut kind, mut along) = (vec![FREE; t.pos.len()], vec![Vec3::ZERO; t.pos.len()]);
        for v in 0..t.pos.len() {
            let r = &at[v];
            if r.is_empty() {
                continue;
            }
            let d: Vec<Vec3> = r.iter().map(|w| (t.pos[*w as usize] - t.pos[v]).normalize_or_zero()).collect();
            let straight = d.len() == 2 && d[0].dot(d[1]) < -0.6;
            kind[v] = if straight { ON_LINE } else { CORNER };
            along[v] = if d.len() == 2 { (d[0] - d[1]).normalize_or(d[0]) } else { d[0] };
        }
        let segments: Vec<[Vec3; 2]> = edges.iter().map(|e| e.map(|v| t.pos[v as usize])).collect();
        let cell = segments.iter().map(|s| s[0].distance(s[1])).fold(0.0, f32::max).max(1e-9) * 2.0;
        let mut cells: HashMap<IVec3, Vec<u32>> = HashMap::new();
        for (i, s) in segments.iter().enumerate() {
            cells.entry(((s[0] + s[1]) * 0.5 / cell).floor().as_ivec3()).or_default().push(i as u32);
        }
        Lines { kind, along, edges: edges.into_iter().collect(), segments, cells, cell }
    }
    /// The nearest place on a line, not far away.
    fn nearest(&self, p: Vec3) -> Option<Vec3> {
        let c = (p / self.cell).floor().as_ivec3();
        let mut best: Option<(f32, Vec3)> = None;
        for i in 0..27 {
            for s in self.cells.get(&(c + ivec3(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1))).into_iter().flatten() {
                let [a, b] = self.segments[*s as usize];
                let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-30)).clamp(0.0, 1.0);
                let q = a.lerp(b, t);
                let d = q.distance_squared(p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// How big the faces are at each point.
fn sizes(t: &Tris, tree: &MeshBvh, size: f32, adapt: f32) -> Vec<f32> {
    if adapt <= 0.0 {
        return vec![size; t.pos.len()];
    }
    let (n, _) = t.normals();
    // a limb needs at least 6 faces around it: look through the body to the other side
    let mut s: Vec<f32> = t
        .pos
        .par_iter()
        .zip(&n)
        .map(|(p, n)| {
            let thick = tree.ray(*p - *n * size * 0.02, -*n, size * 4.0).map_or(size * 4.0, |h| h.distance + size * 0.02);
            let want = (thick * 0.55).clamp(size * 0.4, size);
            size + (want - size) * adapt.min(1.0)
        })
        .collect();
    let s0 = sides(&t.tri);
    let edges: Vec<[u32; 2]> = s0.chunk_by(|a, b| a.0 == b.0).map(|g| g[0].0).collect();
    // sizes change slowly, or the grid tears
    let near = Rows::build(t.pos.len(), edges.iter().flat_map(|e| [(e[0], e[1]), (e[1], e[0])]));
    for _ in 0..24 {
        s = (0..s.len()).into_par_iter().map(|v| { let r = &near[v]; (s[v] + r.iter().map(|w| s[*w as usize]).sum::<f32>()) / (r.len() + 1) as f32 }).collect();
    }
    s
}

// ---------------------------------------------------------------- smooth fields, coarse to fine

/// The surface as a graph of points; each level has about half as many as the one before.
struct Level {
    pos: Vec<Vec3>,
    normal: Vec<Vec3>,
    area: Vec<f32>,
    size: Vec<f32>,
    /// direction and place that a line prescribes
    line: Vec<Option<(Vec3, Vec3)>>,
    offsets: Vec<u32>,
    near: Vec<(u32, f32)>,
    /// points without a common neighbour, group by group
    colors: Vec<Vec<u32>>,
    /// number in the next coarser level
    parent: Vec<u32>,
}
impl Level {
    fn of(&self, v: usize) -> &[(u32, f32)] {
        &self.near[self.offsets[v] as usize..self.offsets[v + 1] as usize]
    }
}
fn color(offsets: &[u32], near: &[(u32, f32)]) -> Vec<Vec<u32>> {
    let n = offsets.len() - 1;
    let mut c = vec![u8::MAX; n];
    let mut out: Vec<Vec<u32>> = vec![];
    for v in 0..n {
        let mut used = [0u64; 4];
        for (w, _) in &near[offsets[v] as usize..offsets[v + 1] as usize] {
            let x = c[*w as usize];
            if x != u8::MAX {
                used[x as usize / 64] |= 1 << (x % 64);
            }
        }
        let free = (0..254).find(|i| used[i / 64] >> (i % 64) & 1 == 0).unwrap_or(253);
        c[v] = free as u8;
        if out.len() <= free {
            out.resize(free + 1, vec![]);
        }
        out[free].push(v as u32);
    }
    out
}
fn levels(t: &Tris, lines: &Lines, sizes: &[f32]) -> Vec<Level> {
    let (normal, area) = t.normals();
    let s = sides(&t.tri);
    let edges: Vec<[u32; 2]> = s.chunk_by(|a, b| a.0 == b.0).map(|g| g[0].0).collect();
    let rows = Rows::build(t.pos.len(), edges.iter().flat_map(|e| [(e[0], e[1]), (e[1], e[0])]));
    let mut offsets = vec![0u32; t.pos.len() + 1];
    let mut near = Vec::with_capacity(edges.len() * 2);
    for v in 0..t.pos.len() {
        near.extend(rows[v].iter().map(|w| (*w, 1.0)));
        offsets[v + 1] = near.len() as u32;
    }
    let line = (0..t.pos.len()).map(|v| (lines.kind[v] == ON_LINE).then(|| (lines.along[v], t.pos[v]))).collect();
    let mut out = vec![Level { colors: color(&offsets, &near), pos: t.pos.clone(), normal, area, size: sizes.to_vec(), line, offsets, near, parent: vec![] }];
    while out.last().is_some_and(|l| l.pos.len() > 24) && out.len() < 40 {
        let l = out.last_mut().unwrap();
        let n = l.pos.len();
        let mut pairs: Vec<(f32, u32, u32)> = (0..n)
            .into_par_iter()
            .flat_map_iter(|v| {
                let l = &*l;
                l.of(v).iter().filter(move |(w, _)| (v as u32) < *w).map(move |(w, _)| {
                    let w = *w as usize;
                    let r = l.area[v] / l.area[w].max(1e-30);
                    (l.normal[v].dot(l.normal[w]) * r.max(1.0 / r.max(1e-30)).min(1e6), v as u32, w as u32)
                })
            })
            .collect();
        pairs.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut parent = vec![NONE; n];
        let mut members: Vec<[u32; 2]> = Vec::with_capacity(n);
        for (_, a, b) in pairs {
            if parent[a as usize] == NONE && parent[b as usize] == NONE {
                parent[a as usize] = members.len() as u32;
                parent[b as usize] = members.len() as u32;
                members.push([a, b]);
            }
        }
        for v in 0..n {
            if parent[v] == NONE {
                parent[v] = members.len() as u32;
                members.push([v as u32, NONE]);
            }
        }
        if members.len() as f32 > n as f32 * 0.95 {
            break;
        }
        let mix = |m: &[u32; 2]| {
            let (a, b) = (m[0] as usize, m[1] as usize);
            if m[1] == NONE {
                return (l.pos[a], l.normal[a], l.area[a], l.size[a], l.line[a]);
            }
            let (x, y) = (l.area[a].max(1e-30), l.area[b].max(1e-30));
            ((l.pos[a] * x + l.pos[b] * y) / (x + y), (l.normal[a] * x + l.normal[b] * y).normalize_or(l.normal[a]), x + y, (l.size[a] * x + l.size[b] * y) / (x + y), l.line[a].or(l.line[b]))
        };
        let mixed: Vec<_> = members.par_iter().map(mix).collect();
        let rows: Vec<Vec<(u32, f32)>> = members
            .par_iter()
            .enumerate()
            .map(|(i, m)| {
                let mut r: Vec<(u32, f32)> = m.iter().filter(|v| **v != NONE).flat_map(|v| l.of(*v as usize)).map(|(w, x)| (parent[*w as usize], *x)).filter(|(w, _)| *w != i as u32).collect();
                r.sort_unstable_by_key(|x| x.0);
                r.dedup_by(|a, b| a.0 == b.0 && { b.1 += a.1; true });
                r
            })
            .collect();
        let mut offsets = vec![0u32; rows.len() + 1];
        let mut near = vec![];
        for (i, r) in rows.iter().enumerate() {
            near.extend_from_slice(r);
            offsets[i + 1] = near.len() as u32;
        }
        l.parent = parent;
        let next = Level {
            colors: color(&offsets, &near),
            pos: mixed.iter().map(|x| x.0).collect(),
            normal: mixed.iter().map(|x| x.1).collect(),
            area: mixed.iter().map(|x| x.2).collect(),
            size: mixed.iter().map(|x| x.3).collect(),
            line: mixed.iter().map(|x| x.4).collect(),
            offsets,
            near,
            parent: vec![],
        };
        out.push(next);
    }
    out
}

/// Of the four directions at two points, the two that fit best.
fn match_directions(a: Vec3, na: Vec3, b: Vec3, nb: Vec3) -> (Vec3, Vec3) {
    let (x, y) = ([a, na.cross(a)], [b, nb.cross(b)]);
    let mut best = (-1.0, 0, 0, 0.0);
    for i in 0..2 {
        for j in 0..2 {
            let d = x[i].dot(y[j]);
            if d.abs() > best.0 {
                best = (d.abs(), i, j, d);
            }
        }
    }
    (x[best.1], if best.3 < 0.0 { -y[best.2] } else { y[best.2] })
}
fn flat(v: Vec3, n: Vec3) -> Vec3 {
    v - n * n.dot(v)
}
fn directions(levels: &[Level], seed: u64) -> Vec<Vec3> {
    let mut d: Vec<Vec3> = vec![];
    for (i, l) in levels.iter().enumerate().rev() {
        d = if i + 1 == levels.len() {
            let mut r = Rng::new(seed);
            l.normal.iter().map(|n| { let (x, y) = n.any_orthonormal_pair(); let a = r.f32() * std::f32::consts::TAU; x * a.cos() + y * a.sin() }).collect()
        } else {
            (0..l.pos.len()).into_par_iter().map(|v| flat(d[l.parent[v] as usize], l.normal[v]).normalize_or(l.normal[v].any_orthonormal_vector())).collect()
        };
        for v in 0..l.pos.len() {
            if let Some((a, _)) = l.line[v] {
                d[v] = flat(a, l.normal[v]).normalize_or(d[v]);
            }
        }
        for _ in 0..if i == 0 { 12 } else { 8 } {
            for c in &l.colors {
                let new: Vec<Vec3> = c
                    .par_iter()
                    .with_min_len(512)
                    .map(|v| {
                        let v = *v as usize;
                        if l.line[v].is_some() {
                            return d[v];
                        }
                        let n = l.normal[v];
                        let (mut sum, mut total) = (d[v], 0.0);
                        for (w, x) in l.of(v) {
                            let w = *w as usize;
                            let x = if l.line[w].is_some() { x * 4.0 } else { *x };
                            let (a, b) = match_directions(sum, n, d[w], l.normal[w]);
                            sum = flat(a * total + b * x, n).normalize_or(sum);
                            total += x;
                        }
                        sum
                    })
                    .collect();
                c.iter().zip(new).for_each(|(v, x)| d[*v as usize] = x);
            }
        }
    }
    d
}

/// A point near both tangent planes, between two places.
fn between(p: Vec3, n: Vec3, q: Vec3, m: Vec3) -> Vec3 {
    let (np, nq, mp, mq, nm) = (n.dot(p), n.dot(q), m.dot(p), m.dot(q), n.dot(m));
    let k = 1.0 / (1.0 - nm * nm + 1e-4);
    let a = 2.0 * (nq - np - nm * (mp - mq)) * k;
    let b = 2.0 * (mp - mq - nm * (nq - np)) * k;
    (p + q) * 0.5 - (n * a + m * b) * 0.25
}
/// Grid point next to `p` (towards minus) as whole steps from `q`.
fn steps(q: Vec3, d: Vec3, n: Vec3, p: Vec3, size: f32) -> Vec2 {
    let v = p - q;
    vec2((d.dot(v) / size).floor(), (n.cross(d).dot(v) / size).floor())
}
fn grid(q: Vec3, d: Vec3, n: Vec3, k: Vec2, size: f32) -> Vec3 {
    q + d * (k.x * size) + n.cross(d) * (k.y * size)
}
#[derive(Clone, Copy)]
struct Spot {
    pos: Vec3,
    normal: Vec3,
    dir: Vec3,
    /// one point of the grid here
    at: Vec3,
}
/// The pair of grid points of two places that lie closest to each other between them: steps and points.
fn match_positions(a: &Spot, b: &Spot, size: f32) -> ([Vec2; 2], [Vec3; 2]) {
    let mid = between(a.pos, a.normal, b.pos, b.normal);
    let (sa, sb) = (steps(a.at, a.dir, a.normal, mid, size), steps(b.at, b.dir, b.normal, mid, size));
    let corner = |i: usize| vec2((i & 1) as f32, (i >> 1) as f32);
    let pb: [Vec3; 4] = std::array::from_fn(|j| grid(b.at, b.dir, b.normal, sb + corner(j), size));
    let mut best = (f32::INFINITY, 0, 0, Vec3::ZERO);
    for i in 0..4 {
        let pa = grid(a.at, a.dir, a.normal, sa + corner(i), size);
        for (j, pb) in pb.iter().enumerate() {
            let d = pa.distance_squared(*pb);
            if d < best.0 {
                best = (d, i, j, pa);
            }
        }
    }
    ([sa + corner(best.1), sb + corner(best.2)], [best.3, pb[best.2]])
}
fn positions(levels: &[Level], dir: &[Vec3]) -> Vec<Vec3> {
    // directions on every level, from the finest up
    let mut dirs = vec![dir.to_vec()];
    for w in levels.windows(2) {
        let (l, up) = (&w[0], &w[1]);
        let d = dirs.last().unwrap();
        let mut sum = vec![(Vec3::ZERO, 0f32); up.pos.len()];
        for v in 0..l.pos.len() {
            let s = &mut sum[l.parent[v] as usize];
            let n = up.normal[l.parent[v] as usize];
            let x = l.area[v].max(1e-30);
            if s.1 == 0.0 {
                *s = (d[v], x);
            } else {
                let (a, b) = match_directions(s.0, n, d[v], l.normal[v]);
                *s = (a * s.1 + b * x, s.1 + x);
                s.0 = s.0.normalize_or(a);
            }
        }
        dirs.push((0..up.pos.len()).map(|v| flat(sum[v].0, up.normal[v]).normalize_or(up.normal[v].any_orthonormal_vector())).collect());
    }
    let mut q: Vec<Vec3> = vec![];
    for (i, l) in levels.iter().enumerate().rev() {
        let d = &dirs[i];
        q = if i + 1 == levels.len() { l.pos.clone() } else { (0..l.pos.len()).into_par_iter().map(|v| { let x = q[l.parent[v] as usize]; x - l.normal[v] * l.normal[v].dot(x - l.pos[v]) }).collect() };
        let spot = |v: usize, at: Vec3| Spot { pos: l.pos[v], normal: l.normal[v], dir: d[v], at };
        for _ in 0..if i == 0 { 16 } else { 8 } {
            for c in &l.colors {
                let new: Vec<Vec3> = c
                    .par_iter()
                    .with_min_len(256)
                    .map(|v| {
                        let v = *v as usize;
                        let (n, p, size) = (l.normal[v], l.pos[v], l.size[v]);
                        let (mut sum, mut total) = (q[v], 0.0);
                        for (w, x) in l.of(v) {
                            let w = *w as usize;
                            let x = if l.line[w].is_some() { x * 4.0 } else { *x };
                            let a = spot(v, sum);
                            let (da, db) = match_directions(a.dir, n, d[w], l.normal[w]);
                            let (_, [pa, pb]) = match_positions(&Spot { dir: da, ..a }, &Spot { dir: db, ..spot(w, q[w]) }, (size + l.size[w]) * 0.5);
                            sum = (pa * total + pb * x) / (total + x);
                            total += x;
                            sum -= n * n.dot(sum - p);
                        }
                        if let Some((along, on)) = l.line[v] {
                            // on the line, free to slide along it
                            let a = flat(along, n).normalize_or(d[v]);
                            sum = on + a * a.dot(sum - on);
                        }
                        // the grid point nearest to the place itself
                        let k = steps(sum, d[v], n, p + (d[v] + n.cross(d[v])) * size * 0.5, size);
                        grid(sum, d[v], n, k, size)
                    })
                    .collect();
                c.iter().zip(new).for_each(|(v, x)| q[*v as usize] = x);
            }
        }
    }
    q
}

// ---------------------------------------------------------------- from fields to faces

/// The triangle mesh while the points of each grid point are drawn together.
struct Net<'a> {
    tri: Vec<[u32; 3]>,
    /// triangles at each point
    at: Vec<Vec<u32>>,
    kind: Vec<u8>,
    border: Vec<bool>,
    /// line edges between the points as they are now
    line: HashSet<[u32; 2]>,
    level: &'a Level,
    dir: Vec<Vec3>,
    grid: Vec<Vec3>,
    /// weighted sums of place and normal
    sum: Vec<(Vec3, Vec3, f32)>,
}
impl<'a> Net<'a> {
    fn new(t: &Tris, lines: &'a Lines, level: &'a Level, dir: Vec<Vec3>, grid: Vec<Vec3>) -> Net<'a> {
        let mut at = vec![vec![]; t.pos.len()];
        for (i, x) in t.tri.iter().enumerate() {
            x.iter().for_each(|v| at[*v as usize].push(i as u32));
        }
        let mut border = vec![false; t.pos.len()];
        for g in sides(&t.tri).chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() == 1) {
            g[0].0.iter().for_each(|v| border[*v as usize] = true);
        }
        let sum = (0..t.pos.len())
            .map(|v| {
                let w = level.area[v].max(1e-20);
                // corners stay where they are, whatever the grid says
                if lines.kind[v] == CORNER { (t.pos[v] * 1e6 * w, level.normal[v] * w, 1e6 * w) } else { (grid[v] * w, level.normal[v] * w, w) }
            })
            .collect();
        Net { tri: t.tri.clone(), at, kind: lines.kind.clone(), border, line: lines.edges.clone(), level, dir, grid, sum }
    }
    fn place(&self, v: u32) -> Vec3 {
        let s = &self.sum[v as usize];
        s.0 / s.2
    }
    fn is_line(&self, a: u32, b: u32) -> bool {
        self.line.contains(&[a.min(b), a.max(b)])
    }
    fn ring(&self, v: u32) -> Vec<u32> {
        let mut r: Vec<u32> = self.at[v as usize].iter().flat_map(|t| self.tri[*t as usize]).filter(|w| *w != v).collect();
        r.sort_unstable();
        r.dedup();
        r
    }
    /// Draw `b` into `a` if the surface survives it.
    fn join(&mut self, a: u32, b: u32) -> bool {
        let (ka, kb) = (self.kind[a as usize], self.kind[b as usize]);
        // two lines do not merge sideways, two corners not at all
        if ka != FREE && kb != FREE && (ka == CORNER && kb == CORNER || !self.is_line(a, b)) {
            return false;
        }
        let (a, b) = if kb > ka { (b, a) } else { (a, b) };
        let shared: Vec<u32> = self.at[a as usize].iter().copied().filter(|t| self.tri[*t as usize].contains(&b)).collect();
        if shared.is_empty() || shared.len() > 2 || (self.border[a as usize] && self.border[b as usize] && shared.len() == 2) {
            return false;
        }
        let (ra, rb) = (self.ring(a), self.ring(b));
        if ra.iter().filter(|v| rb.binary_search(v).is_ok()).count() != shared.len() {
            return false;
        }
        let other = |t: u32| self.tri[t as usize].iter().copied().find(|v| *v != a && *v != b);
        let ends: Vec<u32> = shared.iter().filter_map(|t| other(*t)).collect();
        // two triangles back to back would be left
        if let [c, d] = ends[..] {
            let both = |v: u32| self.at[v as usize].iter().any(|t| { let x = self.tri[*t as usize]; x.contains(&c) && x.contains(&d) });
            if both(a) && both(b) {
                return false;
            }
        }
        // a third point needs at least three faces around it, or it hangs in the air
        if ends.iter().any(|v| !self.border[*v as usize] && self.at[*v as usize].len() <= 3) {
            return false;
        }
        for t in &shared {
            for v in self.tri[*t as usize] {
                self.at[v as usize].retain(|x| x != t);
            }
            self.tri[*t as usize] = [NONE; 3];
        }
        for t in std::mem::take(&mut self.at[b as usize]) {
            self.tri[t as usize].iter_mut().filter(|v| **v == b).for_each(|v| *v = a);
            self.at[a as usize].push(t);
        }
        for w in rb {
            if self.line.remove(&[b.min(w), b.max(w)]) && w != a {
                self.line.insert([a.min(w), a.max(w)]);
            }
        }
        let s = self.sum[b as usize];
        let t = &mut self.sum[a as usize];
        // a point on a line keeps to its line
        if kb == ka {
            t.0 += s.0;
            t.2 += s.2;
        }
        t.1 += s.1;
        self.border[a as usize] |= self.border[b as usize];
        true
    }
    fn edges(&self) -> Vec<[u32; 2]> {
        let live: Vec<[u32; 3]> = self.tri.iter().copied().filter(|t| t[0] != NONE).collect();
        sides(&live).chunk_by(|a, b| a.0 == b.0).map(|g| g[0].0).collect()
    }
    fn collapse(&mut self) {
        let l = self.level;
        let spot = |v: u32| { let v = v as usize; Spot { pos: l.pos[v], normal: l.normal[v], dir: self.dir[v], at: self.grid[v] } };
        // edges inside one grid point, the surest first
        let mut same: Vec<(f32, u32, u32)> = self
            .edges()
            .par_iter()
            .filter_map(|[a, b]| {
                let (x, y) = (spot(*a), spot(*b));
                let (da, db) = match_directions(x.dir, x.normal, y.dir, y.normal);
                let ([sa, sb], [pa, pb]) = match_positions(&Spot { dir: da, ..x }, &Spot { dir: db, ..y }, (l.size[*a as usize] + l.size[*b as usize]) * 0.5);
                (sa == sb).then(|| (pa.distance_squared(pb), *a, *b))
            })
            .collect();
        same.par_sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut root: Vec<u32> = (0..l.pos.len() as u32).collect();
        fn find(r: &mut [u32], mut v: u32) -> u32 {
            while r[v as usize] != v {
                r[v as usize] = r[r[v as usize] as usize];
                v = r[v as usize];
            }
            v
        }
        for _ in 0..8 {
            let before = same.len();
            same.retain(|(_, a, b)| {
                let (a, b) = (find(&mut root, *a), find(&mut root, *b));
                if a == b {
                    return false;
                }
                if self.join(a, b) {
                    let (dead, live) = if self.at[a as usize].is_empty() { (a, b) } else { (b, a) };
                    root[dead as usize] = live;
                    return false;
                }
                true
            });
            if same.is_empty() || same.len() == before {
                break;
            }
        }
        // points of one place that did not find each other
        for _ in 0..12 {
            let mut short: Vec<(f32, u32, u32)> = self
                .edges()
                .into_iter()
                .filter_map(|[a, b]| {
                    let d = self.place(a).distance(self.place(b)) / (l.size[a as usize] + l.size[b as usize]) * 2.0;
                    (d < 0.62).then_some((d, a, b))
                })
                .collect();
            short.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            let mut done = 0;
            let mut touched = HashSet::new();
            for (_, a, b) in short {
                if !touched.contains(&a) && !touched.contains(&b) && self.join(a, b) {
                    touched.extend([a, b]);
                    done += 1;
                }
            }
            if done == 0 {
                break;
            }
        }
        // number what is left
        let mut to = vec![NONE; self.at.len()];
        let mut keep = vec![];
        for v in 0..self.at.len() {
            if !self.at[v].is_empty() {
                to[v] = keep.len() as u32;
                keep.push(v);
            }
        }
        self.tri.retain(|t| t[0] != NONE);
        self.tri.iter_mut().for_each(|t| *t = t.map(|v| to[v as usize]));
        self.line = self.line.iter().filter(|e| to[e[0] as usize] != NONE && to[e[1] as usize] != NONE).map(|e| { let [a, b] = e.map(|v| to[v as usize]); [a.min(b), a.max(b)] }).collect();
        self.kind = keep.iter().map(|v| self.kind[*v]).collect();
        self.border = keep.iter().map(|v| self.border[*v]).collect();
        self.sum = keep.iter().map(|v| self.sum[*v]).collect();
        self.dir = keep.iter().map(|v| self.dir[*v]).collect();
        self.at = vec![];
    }
    fn points(&self) -> Vec<Vec3> {
        (0..self.sum.len() as u32).map(|v| self.place(v)).collect()
    }
}

/// Join triangles two by two into quads, as many as possible, the best ones first.
fn pair(tri: &[[u32; 3]], d: &Draft, dir: &[Vec3]) -> Vec<Vec<u32>> {
    // what lies on the other side of each triangle side
    let mut over = vec![NONE; tri.len() * 3];
    let mut pairs: Vec<(f32, u32)> = vec![];
    for g in sides(tri).chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() == 2 && !d.line.contains(&g[0].0)) {
        let (a, b) = (g[0].1, g[1].1);
        if let Some(q) = squareness(tri, a, b, &d.pos, dir) {
            (over[a as usize], over[b as usize]) = (b, a);
            pairs.push((q, a));
        }
    }
    pairs.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut quality = vec![0f32; over.len()];
    // the side through which each triangle is joined to its partner
    let mut mate = vec![NONE; tri.len()];
    for (q, a) in &pairs {
        let b = over[*a as usize];
        (quality[*a as usize], quality[b as usize]) = (*q, *q);
        if mate[(a / 3) as usize] == NONE && mate[(b / 3) as usize] == NONE {
            (mate[(a / 3) as usize], mate[(b / 3) as usize]) = (*a, b);
        }
    }
    // Triangles that are left over find each other through the quads between them, along paths that
    // alternate between free and joined sides.
    let mut via = vec![NONE; tri.len()];
    let mut seen = vec![NONE; tri.len()];
    for start in 0..tri.len() as u32 {
        if mate[start as usize] != NONE {
            continue;
        }
        let mut queue = std::collections::VecDeque::from([(start, 0)]);
        seen[start as usize] = start;
        'search: while let Some((t, depth)) = queue.pop_front() {
            for c in t * 3..t * 3 + 3 {
                // no bad quads for the sake of fewer triangles
                if over[c as usize] == NONE || quality[c as usize] < 0.2 {
                    continue;
                }
                let u = (over[c as usize] / 3) as usize;
                if seen[u] == start {
                    continue;
                }
                seen[u] = start;
                if mate[u] == NONE {
                    let mut c = c;
                    loop {
                        let t = (c / 3) as usize;
                        let o = over[c as usize];
                        (mate[t], mate[(o / 3) as usize]) = (c, o);
                        if t as u32 == start {
                            break 'search;
                        }
                        c = via[t];
                    }
                }
                let v = over[mate[u] as usize] / 3;
                if depth < 6 && seen[v as usize] != start {
                    seen[v as usize] = start;
                    via[v as usize] = c;
                    queue.push_back((v, depth + 1));
                }
            }
        }
    }
    let mut faces = Vec::with_capacity(tri.len() / 2);
    for (i, t) in tri.iter().enumerate() {
        let c = mate[i];
        if c == NONE {
            faces.push(t.to_vec());
        } else if (over[c as usize] / 3) as usize > i {
            faces.push(quad(tri, c, over[c as usize]).to_vec());
        }
    }
    faces
}
/// The outline of two triangles that share a side.
fn quad(tri: &[[u32; 3]], a: u32, b: u32) -> [u32; 4] {
    let (t, u, k, j) = (tri[(a / 3) as usize], tri[(b / 3) as usize], (a % 3) as usize, (b % 3) as usize);
    [t[(k + 1) % 3], t[(k + 2) % 3], t[k], u[(j + 2) % 3]]
}
/// How square that outline is: 1 is perfect, below 0 it is folded.
fn squareness(tri: &[[u32; 3]], a: u32, b: u32, p: &[Vec3], dir: &[Vec3]) -> Option<f32> {
    let q = quad(tri, a, b);
    if q[1] == q[3] {
        return None;
    }
    let x = q.map(|v| p[v as usize]);
    let n = (x[2] - x[0]).cross(x[3] - x[1]).normalize_or_zero();
    let mut worst = 1f32;
    for i in 0..4 {
        let (e, f) = (x[(i + 1) % 4] - x[i], x[(i + 3) % 4] - x[i]);
        let off = if e.cross(f).dot(n) <= 0.0 { std::f32::consts::PI } else { (e.angle_between(f) - std::f32::consts::FRAC_PI_2).abs() };
        worst = worst.min(1.0 - off / std::f32::consts::FRAC_PI_2);
    }
    // sides along the directions of the field: 1 along, 0 diagonal
    let c = dir[q[0] as usize].dot((x[1] - x[0]).normalize_or_zero()).abs().min(1.0);
    Some(worst + 0.15 * (4.0 * c.acos()).cos())
}

/// The new faces.
struct Draft {
    pos: Vec<Vec3>,
    kind: Vec<u8>,
    faces: Vec<Vec<u32>>,
    line: HashSet<[u32; 2]>,
}
fn key(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}
impl Draft {
    /// Points with only two faces around them: the two faces become one.
    fn drop_doublets(&mut self) {
        for _ in 0..4 {
            let at = Rows::build(self.pos.len(), self.faces.iter().enumerate().flat_map(|(i, f)| f.iter().map(move |v| (*v, i as u32))));
            let mut used = vec![false; self.faces.len()];
            let mut any = false;
            for v in 0..self.pos.len() {
                let [f, g] = at[v][..] else { continue };
                if self.kind[v] != FREE || f == g || used[f as usize] || used[g as usize] {
                    continue;
                }
                let open = |f: u32| { let f = &self.faces[f as usize]; let i = f.iter().position(|w| *w as usize == v).unwrap(); (1..f.len()).map(|k| f[(i + k) % f.len()]).collect::<Vec<u32>>() };
                let (mut a, b) = (open(f), open(g));
                if a.first() != b.last() || a.last() != b.first() {
                    continue;
                }
                a.extend(&b[1..b.len() - 1]);
                let mut s = a.clone();
                s.sort_unstable();
                s.dedup();
                if a.len() < 3 || s.len() != a.len() {
                    continue;
                }
                (used[f as usize], used[g as usize]) = (true, true);
                self.faces[f as usize] = a;
                self.faces[g as usize].clear();
                any = true;
            }
            self.faces.retain(|f| !f.is_empty());
            if !any {
                break;
            }
        }
    }
    /// A point in the middle of every side and every face: only quads are left.
    fn halve(&mut self) {
        let mut mid: HashMap<[u32; 2], u32> = HashMap::with_capacity(self.faces.len() * 2);
        let mut line = HashSet::new();
        let mut out = Vec::with_capacity(self.faces.len() * 4);
        for f in std::mem::take(&mut self.faces) {
            let n = f.len();
            let m: Vec<u32> = (0..n)
                .map(|i| {
                    let k = key(f[i], f[(i + 1) % n]);
                    *mid.entry(k).or_insert_with(|| {
                        let v = self.pos.len() as u32;
                        self.pos.push((self.pos[k[0] as usize] + self.pos[k[1] as usize]) * 0.5);
                        let on = self.line.contains(&k);
                        self.kind.push(if on { ON_LINE } else { FREE });
                        if on {
                            line.extend([key(k[0], v), key(k[1], v)]);
                        }
                        v
                    })
                })
                .collect();
            let c = self.pos.len() as u32;
            self.pos.push(f.iter().map(|v| self.pos[*v as usize]).sum::<Vec3>() / n as f32);
            self.kind.push(FREE);
            out.extend((0..n).map(|i| vec![f[i], m[i], c, m[(i + n - 1) % n]]));
        }
        self.faces = out;
        self.line = line;
    }
    /// Even out the faces while they stay on the old surface, and the lines on the old lines.
    fn settle(&mut self, lines: &Lines, tree: &MeshBvh) {
        let n = self.pos.len();
        let mut e: Vec<[u32; 2]> = self.faces.iter().flat_map(|f| (0..f.len()).map(|i| key(f[i], f[(i + 1) % f.len()]))).collect();
        e.sort_unstable();
        e.dedup();
        let near = Rows::build(n, e.iter().flat_map(|e| [(e[0], e[1]), (e[1], e[0])]));
        let next = Rows::build(n, e.iter().filter(|e| self.line.contains(*e)).flat_map(|e| [(e[0], e[1]), (e[1], e[0])]));
        let at = Rows::build(n, self.faces.iter().enumerate().flat_map(|(i, f)| f.iter().map(move |v| (*v, i as u32))));
        for step in 0..14 {
            let p = &self.pos;
            let normals: Vec<Vec3> = self.faces.par_iter().map(|f| (0..f.len()).map(|i| p[f[i] as usize].cross(p[f[(i + 1) % f.len()] as usize])).sum()).collect();
            let new: Vec<Vec3> = (0..n)
                .into_par_iter()
                .with_min_len(256)
                .map(|v| {
                    let mean = |r: &[u32]| r.iter().map(|w| p[*w as usize]).sum::<Vec3>() / r.len().max(1) as f32;
                    match self.kind[v] {
                        CORNER => p[v],
                        ON_LINE if next[v].len() == 2 => { let q = p[v].lerp(mean(&next[v]), 0.5); lines.nearest(q).unwrap_or(q) }
                        ON_LINE => lines.nearest(p[v]).unwrap_or(p[v]),
                        _ if near[v].is_empty() => p[v],
                        _ => {
                            let m = at[v].iter().map(|f| normals[*f as usize]).sum::<Vec3>().normalize_or_zero();
                            let q = p[v].lerp(mean(&near[v]), if step < 10 { 0.5 } else { 0.3 });
                            let reach = near[v].iter().map(|w| p[v].distance(p[*w as usize])).fold(0.0, f32::max) * 1.5;
                            // never through a thin wall to its other side
                            let ray = |d: Vec3| tree.ray(q, d, reach).filter(|h| h.normal.dot(m) > 0.0);
                            match tree.nearest(q, f32::INFINITY) {
                                Some(h) if h.normal.dot(m) > 0.1 || m == Vec3::ZERO => h.position,
                                _ => match (ray(m), ray(-m)) {
                                    (Some(a), Some(b)) => if a.distance < b.distance { a.position } else { b.position },
                                    (Some(a), None) | (None, Some(a)) => a.position,
                                    _ => p[v],
                                },
                            }
                        }
                    }
                })
                .collect();
            self.pos = new;
        }
    }
    fn finish(self, sharp: Option<f32>) -> Mesh {
        let mut to = vec![NONE; self.pos.len()];
        let mut pos = vec![];
        let mut faces = self.faces;
        for v in faces.iter_mut().flatten() {
            let t = &mut to[*v as usize];
            if *t == NONE {
                *t = pos.len() as u32;
                pos.push(self.pos[*v as usize]);
            }
            *v = *t;
        }
        let mut m = Mesh::from_polygons(pos, &faces, &[]).unwrap_or_default();
        m.set_smooth(true);
        if sharp.is_some() && !self.line.is_empty() {
            let line: HashSet<[u32; 2]> = self.line.iter().map(|e| key(to[e[0] as usize], to[e[1] as usize])).collect();
            m.edge_sharp = m.edges.iter().map(|e| line.contains(&key(e[0], e[1])) as u8).collect::<Vec<u8>>().into();
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What matters about a rebuilt mesh.
    struct Report {
        quads: f32,
        regular: f32,
        open: usize,
        /// largest distance from the old surface, as part of its size
        off: f32,
        /// worst angle in degrees away from 90
        skew: f32,
    }
    fn report(new: &Mesh, old: &Mesh) -> Report {
        new.validate().unwrap();
        let t = Topo::new(new);
        let tree = MeshBvh::new(old);
        let nf = new.face_count() as f32;
        let mut skew = 0f32;
        for f in new.faces() {
            for i in 0..f.len() {
                let [a, b, c] = [f[(i + f.len() - 1) % f.len()], f[i], f[(i + 1) % f.len()]].map(|v| new.positions[v as usize]);
                skew += ((a - b).angle_between(c - b).to_degrees() - 90.0).abs() / f.len() as f32 / nf;
            }
        }
        Report {
            quads: new.faces().filter(|f| f.len() == 4).count() as f32 / nf,
            regular: (0..new.vert_count()).filter(|v| t.vert_edges()[*v].len() == 4).count() as f32 / new.vert_count() as f32,
            open: (0..new.edge_count() as u32).filter(|e| t.edge_valence(*e) != 2).count(),
            off: new.positions.iter().map(|p| tree.nearest(*p, f32::INFINITY).unwrap().distance).fold(0.0, f32::max) / old.bounds().size().max_element(),
            skew,
        }
    }
    fn shape(name: &str) -> Mesh {
        Primitive::from_name(name).unwrap().build()
    }
    #[test]
    fn closed_even_quads() {
        for (name, faces) in [("sphere", 2000), ("torus", 3000), ("monkey", 4000), ("cube", 600), ("cylinder", 1200)] {
            let old = shape(name);
            let new = retopo(&old, &Retopo { faces, ..Default::default() }).unwrap();
            let r = report(&new, &old);
            println!("{name}: {} faces, quads {:.3}, regular {:.3}, open {}, off {:.4}, skew {:.1}", new.face_count(), r.quads, r.regular, r.open, r.off, r.skew);
            if std::env::var("LOOK").is_ok() {
                preview::sheet(&new, 1000).save(format!("{}/{name}.png", std::env::var("LOOK").unwrap())).unwrap();
            }
            assert!(r.quads == 1.0 && r.regular > 0.8 && r.off < 0.02 && r.skew < 20.0, "{name}");
            assert!((new.face_count() as f32 / faces as f32 - 1.0).abs() < 0.3, "{name}: {}", new.face_count());
        }
    }
    #[test]
    fn both_sides_the_same() {
        let old = shape("monkey");
        for name in ["monkey", "cube", "torus"] {
            let old = if name == "monkey" { old.clone() } else { shape(name) };
            let new = retopo(&old, &Retopo { faces: 3000, mirror: Some((0, 0.0)), ..Default::default() }).unwrap();
            let r = report(&new, &old);
            println!("{name}: {} faces, regular {:.3}, open {}, off {:.4}", new.face_count(), r.regular, r.open, r.off);
            assert!(r.quads == 1.0 && r.regular > 0.8 && r.off < 0.02 && r.open == 0, "{name}");
            let places: HashSet<[i32; 3]> = new.positions.iter().map(|p| (*p * 1e4).round().as_ivec3().to_array()).collect();
            let missing = new.positions.iter().filter(|p| !places.contains(&(vec3(-p.x, p.y, p.z) * 1e4).round().as_ivec3().to_array())).count();
            assert_eq!(missing, 0, "{name}");
            // cube: the edges of the cube stay sharp, the middle does not become one
            if name == "cube" {
                let sharp = new.edges.iter().zip(new.edge_sharp.iter()).filter(|(_, s)| **s != 0).map(|(e, _)| e.map(|v| new.positions[v as usize]));
                assert!(sharp.clone().count() > 50 && sharp.into_iter().all(|[a, b]| a.x.abs() > 1e-4 || b.x.abs() > 1e-4));
            }
        }
    }

    #[test]
    fn a_bad_fit_shows() {
        let ball = shape("sphere");
        let good = retopo(&ball, &Retopo { faces: 3000, ..Default::default() }).unwrap();
        let inside_out = edit::flip(&good, &(0..good.face_count() as u32).collect::<Vec<_>>());
        let mut away = good.clone();
        away.positions = away.positions.iter().map(|p| *p + Vec3::X * 0.3).collect::<Vec<_>>().into();
        assert!(misfit(&good, &ball) < 0.02 && misfit(&inside_out, &ball) > 0.9 && misfit(&away, &ball) > 0.4, "{} {} {}", misfit(&good, &ball), misfit(&inside_out, &ball), misfit(&away, &ball));
    }
}
