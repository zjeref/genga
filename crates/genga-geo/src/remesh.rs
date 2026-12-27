//! A new, even skin of quads around whatever is there: gaps, overlaps and tangles disappear.

use crate::bvh::{MeshBvh, SurfaceHit};
use crate::carry::*;
use crate::sample;
use genga_core::glam::{IVec3, ivec3};
use genga_core::*;
use rayon::prelude::*;
use std::collections::HashMap;

/// How often a surface winds around a point: 1 inside, 0 outside, something between near holes,
/// below zero where the surface is turned inside out.
/// Far groups of triangles count as one.
pub(crate) struct Winding {
    nodes: Vec<Node>,
    tris: Vec<[Vec3; 3]>,
}
struct Node {
    mid: Vec3,
    /// sum of the area vectors
    n: Vec3,
    radius: f32,
    /// triangles of a leaf, or the right child (the left one follows directly)
    at: u32,
    count: u32,
}
impl Winding {
    pub fn new(mut tris: Vec<[Vec3; 3]>) -> Winding {
        let mut nodes = Vec::with_capacity(tris.len() / 3 + 1);
        if !tris.is_empty() {
            Self::build(&mut nodes, &mut tris, 0);
        }
        Winding { nodes, tris }
    }
    fn build(nodes: &mut Vec<Node>, tris: &mut [[Vec3; 3]], start: usize) {
        let (mut n, mut mid, mut area) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        let mut b = Aabb::EMPTY;
        for t in tris.iter() {
            let v = (t[1] - t[0]).cross(t[2] - t[0]) * 0.5;
            let c = (t[0] + t[1] + t[2]) / 3.0;
            let a = v.length();
            n += v;
            mid += c * a;
            area += a;
            b.add(c);
        }
        let mid = if area > 0.0 { mid / area } else { b.center() };
        let radius = tris.iter().flatten().map(|p| p.distance_squared(mid)).fold(0.0, f32::max).sqrt();
        let me = nodes.len();
        let leaf = tris.len() <= 8;
        nodes.push(Node { mid, n, radius, at: start as u32, count: if leaf { tris.len() as u32 } else { 0 } });
        if leaf {
            return;
        }
        let size = b.max - b.min;
        let k = if size.x >= size.y && size.x >= size.z { 0 } else if size.y >= size.z { 1 } else { 2 };
        let half = tris.len() / 2;
        tris.select_nth_unstable_by(half, |a, b| (a[0][k] + a[1][k] + a[2][k]).total_cmp(&(b[0][k] + b[1][k] + b[2][k])));
        let (l, r) = tris.split_at_mut(half);
        Self::build(nodes, l, start);
        nodes[me].at = nodes.len() as u32;
        Self::build(nodes, r, start + half);
    }
    pub fn at(&self, p: Vec3) -> f32 {
        let mut sum = 0.0;
        let mut todo = [0u32; 64];
        let mut len = (!self.nodes.is_empty()) as usize;
        while len > 0 {
            len -= 1;
            let i = todo[len] as usize;
            let n = &self.nodes[i];
            let d = n.mid - p;
            let q = d.length_squared();
            if q > n.radius * n.radius * 5.0 {
                sum += n.n.dot(d) / (q * q.sqrt());
            } else if n.count > 0 {
                for t in &self.tris[n.at as usize..(n.at + n.count) as usize] {
                    let [a, b, c] = t.map(|v| v - p);
                    let (la, lb, lc) = (a.length(), b.length(), c.length());
                    let y = a.dot(b.cross(c));
                    let x = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
                    sum += 2.0 * y.atan2(x);
                }
            } else if len + 2 <= todo.len() {
                todo[len] = n.at;
                todo[len + 1] = i as u32 + 1;
                len += 2;
            }
        }
        sum / (4.0 * std::f32::consts::PI)
    }
}

/// Which pieces of a mesh are surfaces rather than solids: hardly any of their area is balanced by
/// area that looks the other way. Per face.
fn sheets(m: &Mesh) -> Vec<bool> {
    let mut sets = Sets::new(m.vert_count());
    for f in 0..m.face_count() {
        let v = m.face_verts(f);
        v.iter().for_each(|x| sets.join(v[0], *x));
    }
    // vertices in the same place hold together too, for meshes made of separate faces
    let mut at: HashMap<[u32; 3], u32> = HashMap::with_capacity(m.vert_count());
    for (v, p) in m.positions.iter().enumerate() {
        let k = *at.entry((*p + 0.0).to_array().map(f32::to_bits)).or_insert(v as u32);
        sets.join(k, v as u32);
    }
    let mut sums: HashMap<u32, (Vec3, f32)> = HashMap::new();
    let roots: Vec<u32> = (0..m.face_count()).map(|f| sets.find(m.face_verts(f)[0])).collect();
    for (f, r) in roots.iter().enumerate() {
        let n = m.face_normal_raw(f);
        let s = sums.entry(*r).or_default();
        s.0 += n;
        s.1 += n.length();
    }
    roots.iter().map(|r| { let s = sums[r]; s.0.length() > 0.6 * s.1 }).collect()
}

const N: i32 = 8;
/// Values at the corners of `N`^3 cells: distance to the surface in cells, negative inside.
struct Block {
    at: IVec3,
    d: Box<[f32; 512]>,
    /// vertex number per cell
    vert: Box<[u32; 512]>,
}
fn slot(p: IVec3) -> usize {
    (p.x + N * (p.y + N * p.z)) as usize
}
struct Grid {
    blocks: Vec<Block>,
    index: QuickMap<IVec3, u32>,
}
impl Grid {
    fn find(&self, p: IVec3) -> Option<(usize, usize)> {
        let b = p.div_euclid(IVec3::splat(N));
        self.index.get(&b).map(|i| (*i as usize, slot(p - b * N)))
    }
    fn get(&self, p: IVec3) -> Option<f32> {
        self.find(p).map(|(b, i)| self.blocks[b].d[i])
    }
    fn set(&mut self, p: IVec3, x: f32) {
        let at = p.div_euclid(IVec3::splat(N));
        let i = *self.index.entry(at).or_insert_with(|| {
            self.blocks.push(Block { at, d: Box::new([1.0; 512]), vert: Box::new([NONE; 512]) });
            self.blocks.len() as u32 - 1
        });
        self.blocks[i as usize].d[slot(p - at * N)] = x;
    }
    /// Points without a block are far from the surface, so their neighbours lie on the same side.
    fn cell(&self, p: IVec3) -> [f32; 8] {
        let d: [Option<f32>; 8] = std::array::from_fn(|i| self.get(p + corner(i)));
        let far = d.iter().flatten().next().map_or(1.0, |d| d.signum());
        d.map(|d| d.unwrap_or(far))
    }
    fn cell_of(&self, b: &Block, o: IVec3) -> [f32; 8] {
        if o.max_element() < N - 1 { std::array::from_fn(|k| b.d[slot(o + corner(k))]) } else { self.cell(b.at * N + o) }
    }
}
fn corner(i: usize) -> IVec3 {
    ivec3(i as i32 & 1, (i as i32 >> 1) & 1, i as i32 >> 2)
}
/// The two corners of each of the 12 sides of a cell.
const SIDES: [[usize; 2]; 12] = [[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]];

/// A corner that has to change sides, because the surface would touch itself in this cell: two
/// corners of a face, or of the cell, are inside and only connected diagonally.
fn critical(d: &[f32; 8]) -> Option<usize> {
    let inside: u32 = (0..8).filter(|i| d[*i] < 0.0).map(|i| 1 << i).sum();
    if inside == 0 || inside == 255 {
        return None;
    }
    let mut list = [0; 8];
    let mut n = 0;
    let mut offer = |i: usize| {
        list[n.min(7)] = i;
        n += 1;
    };
    let mut bad = false;
    for (a, b) in [(1, 2), (1, 4), (2, 4)] {
        // the four corners of a face: 0, a, b, a + b, plus the third axis
        for s in [0, 7 - a - b] {
            let q = [s, s + a, s + a + b, s + b];
            let on = q.map(|i| inside >> i & 1 == 1);
            if on[0] == on[2] && on[1] == on[3] && on[0] != on[1] {
                bad = true;
                offer(if on[0] { if d[q[1]] < d[q[3]] { q[1] } else { q[3] } } else if d[q[0]] < d[q[2]] { q[0] } else { q[2] });
            }
        }
    }
    if !bad {
        for i in 0..4 {
            let two = 1u32 << i | 1 << (7 - i);
            if inside == two {
                (0..8).filter(|k| two >> k & 1 == 0).for_each(&mut offer);
            } else if inside == 255 - two {
                offer(i);
                offer(7 - i);
            }
        }
    }
    list[..n.min(8)].iter().copied().min_by(|a, b| d[*a].total_cmp(&d[*b]))
}

/// Wrap the mesh in quads with sides of about `size`.
pub fn voxel(m: &Mesh, size: f32, smooth: bool) -> Result<Mesh> {
    let b = m.bounds();
    if m.face_count() == 0 {
        return Ok(m.clone());
    }
    if !(size.is_finite() && size > 0.0) {
        return Err(Error::invalid(format!("remesh: voxel_size must be larger than 0, not {size}")));
    }
    if !m.positions.iter().all(|p| p.is_finite()) {
        return Err(Error::invalid("remesh: the mesh has vertices that are not at finite positions"));
    }
    let area: f64 = (0..m.face_count()).map(|f| m.face_normal_raw(f).length() as f64 * 0.5).sum();
    let quads = area / (size as f64 * size as f64);
    let extent = b.size().max_element().max(b.min.abs().max_element()).max(b.max.abs().max_element());
    if quads > 2e7 || extent / size > 1e6 {
        return Err(Error::invalid(format!("remesh: voxel_size {size} would make about {quads:.0} faces; use {:.4} or more", (area / 2e7).sqrt().max(extent as f64 / 1e6))));
    }
    let sheet = sheets(m);
    let (tris, face) = m.triangulate();
    let part = |want: bool| -> Vec<[Vec3; 3]> { tris.iter().zip(&face).filter(|(_, f)| sheet[**f as usize] == want).map(|(t, _)| t.map(|c| m.positions[m.corner_verts[c as usize] as usize])).collect() };
    let winding = Winding::new(part(false));
    let tree = MeshBvh::new(m);
    // Open surfaces get a skin at this distance, in cells; less makes tilted planes wavy. Walls
    // thinner than a cell are made as thick as one, or the grid would miss them.
    let extra = |h: &SurfaceHit| -> f32 {
        if sheet[h.face as usize] {
            return 0.75;
        }
        if h.distance > 0.7 * size {
            return 0.0;
        }
        let dir = -h.normal;
        let Some(o) = tree.ray(h.position + dir * size * 1e-3, dir, 1.3 * size) else { return 0.0 };
        // a wall has two sides, the tip of a cone does not count
        let wall = ((dir.dot(o.normal) - 0.65) * 5.0).clamp(0.0, 1.0);
        wall * (0.65 - 0.5 * o.distance / size).max(0.0)
    };
    let point = |p: IVec3| p.as_vec3() * size;

    // blocks near the surface, from large ones down
    let reach = 1.8 * size;
    let mut level = 0;
    while (extent / size) as i32 >> level > 64 {
        level += 1;
    }
    let step = |l: i32| (N << l) as f32 * size;
    let lo = ((b.min - reach) / step(level)).floor().as_ivec3();
    let hi = ((b.max + reach) / step(level)).floor().as_ivec3();
    let mut list: Vec<IVec3> = (lo.z..=hi.z).flat_map(|z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| ivec3(x, y, z)))).collect();
    loop {
        let s = step(level);
        list = list.into_par_iter().filter(|p| tree.nearest((p.as_vec3() + 0.5) * s, s * 0.8661 + reach).is_some()).collect();
        if level == 0 {
            break;
        }
        level -= 1;
        list = list.iter().flat_map(|p| (0..8).map(move |i| *p * 2 + corner(i))).collect();
    }
    let blocks: Vec<Block> = list
        .par_iter()
        .map(|at| {
            let mut d = Box::new([1.0f32; 512]);
            // distance in cells, and how often the surface winds around the point
            let mut near = [(f32::INFINITY, 0.0f32); 512];
            let mut wind = [f32::NAN; 512];
            // halve the block until a piece is known to be far from the surface
            let mut todo = vec![(IVec3::ZERO, N)];
            while let Some((o, n)) = todo.pop() {
                let base = *at * N + o;
                if n == 1 {
                    // the point before gives a good guess
                    let max = if o.x > 0 && near[slot(o) - 1].0 < 1e3 { (near[slot(o) - 1].0 + 1.001) * size } else { f32::INFINITY };
                    near[slot(o)] = tree.nearest(point(base), max).map_or((0.0, 0.0), |h| (h.distance / size, extra(&h)));
                    continue;
                }
                let mid = (base.as_vec3() + (n - 1) as f32 * 0.5) * size;
                if tree.nearest(mid, (n as f32 * 0.5 * 1.7321 + 1.8) * size).is_some() {
                    todo.extend((0..8).rev().map(|i| (o + corner(i) * (n / 2), n / 2)));
                } else {
                    let w = winding.at(mid);
                    for i in 0..n * n * n {
                        let o = o + ivec3(i % n, i / n % n, i / n / n);
                        (d[slot(o)], wind[slot(o)]) = (if w.abs() > 0.5 { -1.0 } else { 1.0 }, w);
                    }
                }
            }
            let mut queue = vec![];
            for first in 0..512 {
                if wind[first].is_nan() {
                    wind[first] = winding.at(point(*at * N + ivec3(first as i32 % N, first as i32 / N % N, first as i32 / N / N)));
                }
                // no surface fits between two points that are far enough from it: same side
                queue.push(first);
                while let Some(i) = queue.pop() {
                    if (wind[i] - wind[i].round()).abs() > 0.1 {
                        continue;
                    }
                    for (step, k) in [(1, i % 8), (8, i / 8 % 8), (64, i / 64)] {
                        for j in [(k > 0).then(|| i - step), (k < 7).then(|| i + step)].into_iter().flatten() {
                            if wind[j].is_nan() && near[i].0 + near[j].0 > 1.001 {
                                wind[j] = wind[i];
                                queue.push(j);
                            }
                        }
                    }
                }
            }
            for i in 0..512 {
                let (x, more) = near[i];
                if x < f32::INFINITY {
                    // points on the surface belong to the inside, so that flat sides on the grid come out exact
                    let v = if wind[i].abs() > 0.5 { -x - more } else { x - more };
                    d[i] = if v < 1e-3 { v.min(-1e-6) } else { v };
                }
            }
            Block { at: *at, d, vert: Box::new([NONE; 512]) }
        })
        .collect();
    let index = blocks.iter().enumerate().map(|(i, b)| (b.at, i as u32)).collect();
    let mut g = Grid { blocks, index };

    let (pos, quads) = skin(&mut g, size);
    let n = quads.len() as u32;
    let mut out = sample::finish(
        m,
        sample::Shape { keep: vec![NONE; pos.len()], pos, offsets: (0..=n).map(|i| i * 4).collect(), corners: quads.into_iter().flatten().collect(), faces: vec![], edges: vec![], loose: vec![] },
    );
    out.corner_normals = Buf::new();
    out.set_smooth(smooth);
    Ok(out)
}

/// The quads between inside and outside, one point per cell; the surface never touches itself.
fn skin(g: &mut Grid, size: f32) -> (Vec<Vec3>, Vec<[u32; 4]>) {
    // fill corners until the surface does not touch itself anywhere
    let mut todo: Vec<IVec3> = g.blocks.par_iter().flat_map_iter(|b| (0..512).map(|i| ivec3(i % N, i / N % N, i / N / N)).filter(|o| critical(&g.cell_of(b, *o)).is_some()).map(|o| b.at * N + o)).collect();
    while let Some(p) = todo.pop() {
        if let Some(i) = critical(&g.cell(p)) {
            let c = p + corner(i);
            let d = g.get(c).unwrap_or(1.0);
            g.set(c, -d.clamp(1e-3, 0.05));
            todo.extend((0..8).map(|k| c - corner(k)));
        }
    }

    // one vertex in every cell that the surface passes
    let found: Vec<Vec<(usize, Vec3)>> = (0..g.blocks.len())
        .into_par_iter()
        .map(|k| {
            let b = &g.blocks[k];
            (0..512usize)
                .filter_map(|i| {
                    let q = i as i32;
                    let o = ivec3(q % N, q / N % N, q / N / N);
                    let d = g.cell_of(b, o);
                    let (mut sum, mut n) = (Vec3::ZERO, 0.0);
                    for [a, c] in SIDES {
                        if (d[a] < 0.0) != (d[c] < 0.0) {
                            sum += corner(a).as_vec3().lerp(corner(c).as_vec3(), d[a] / (d[a] - d[c]));
                            n += 1.0;
                        }
                    }
                    (n > 0.0).then(|| (i, ((b.at * N + o).as_vec3() + sum / n) * size))
                })
                .collect()
        })
        .collect();
    let mut pos: Vec<Vec3> = Vec::with_capacity(found.iter().map(|f| f.len()).sum());
    for (k, f) in found.into_iter().enumerate() {
        for (i, p) in f {
            g.blocks[k].vert[i] = pos.len() as u32;
            pos.push(p);
        }
    }
    // one quad across every grid line that the surface crosses
    let vert = |p: IVec3| g.find(p).map_or(NONE, |(b, i)| g.blocks[b].vert[i]);
    let quads: Vec<[u32; 4]> = (0..g.blocks.len())
        .into_par_iter()
        .flat_map_iter(|k| {
            let b = &g.blocks[k];
            let mut out = vec![];
            for i in 0..512 {
                let o = ivec3(i % N, i / N % N, i / N / N);
                let p = b.at * N + o;
                let d = b.d[i as usize];
                for (x, y, z) in [(IVec3::X, IVec3::Y, IVec3::Z), (IVec3::Y, IVec3::Z, IVec3::X), (IVec3::Z, IVec3::X, IVec3::Y)] {
                    let e = if (o + x).max_element() < N { b.d[slot(o + x)] } else { g.get(p + x).unwrap_or(d) };
                    if (d < 0.0) != (e < 0.0) {
                        let q = [p, p - y, p - y - z, p - z].map(vert);
                        if !q.contains(&NONE) {
                            out.push(if d < 0.0 { q } else { [q[3], q[2], q[1], q[0]] });
                        }
                    }
                }
            }
            out
        })
        .collect();
    (pos, quads)
}

/// Only what can be reached from outside, as one closed surface with quads of about `size`. Generated and
/// scanned models have walls with two sides, shells inside of shells and cracks; a new mesh laid on that
/// gets caught between them. Openings narrower than two times `gap` (in quads, 0.6 to 1.5) are closed;
/// everything else lies on the old surface. Walls without thickness keep both their sides.
pub fn outside(m: &Mesh, size: f32, gap: f32) -> Result<Mesh> {
    let b = m.bounds();
    if m.face_count() == 0 {
        return Ok(m.clone());
    }
    if !(size.is_finite() && size > 0.0) || !m.positions.iter().all(|p| p.is_finite()) || b.size().max_element() / size > 3000.0 {
        return Err(Error::invalid(format!("no surface can be laid around this mesh with faces of {size}")));
    }
    let gap = gap.clamp(0.6, 1.5);
    let tree = MeshBvh::new(m);
    let point = |p: IVec3| p.as_vec3() * size;
    let side = N as f32 * size;
    let reach = (gap + 2.0) * size;
    let (lo, hi) = (((b.min - reach) / side).floor().as_ivec3() - 1, ((b.max + reach) / side).floor().as_ivec3() + 1);
    // blocks near the surface, from large ones down
    let mut level = 0;
    while (hi - lo).max_element() >> level > 8 {
        level += 1;
    }
    let mut list: Vec<IVec3> = { let (l, h): (IVec3, IVec3) = (lo >> level, hi >> level); (l.z..=h.z).flat_map(|z| (l.y..=h.y).flat_map(move |y| (l.x..=h.x).map(move |x| ivec3(x, y, z)))).collect() };
    loop {
        let s = side * (1 << level) as f32;
        list = list.into_par_iter().filter(|p| tree.nearest((p.as_vec3() + 0.5) * s, s * 0.8661 + reach).is_some()).collect();
        if level == 0 {
            break;
        }
        level -= 1;
        list = list.iter().flat_map(|p| (0..8).map(move |i| *p * 2 + corner(i))).collect();
    }
    // distances in cells; far away is far enough
    let far = gap + 2.0;
    let blocks: Vec<Block> = list
        .par_iter()
        .map(|at| {
            let mut d = Box::new([far; 512]);
            for i in 0..512 {
                let o = ivec3(i % N, i / N % N, i / N / N);
                if let Some(h) = tree.nearest(point(*at * N + o), reach) {
                    d[i as usize] = h.distance / size;
                }
            }
            Block { at: *at, d, vert: Box::new([NONE; 512]) }
        })
        .collect();
    let index: QuickMap<IVec3, u32> = blocks.iter().enumerate().map(|(i, b)| (b.at, i as u32)).collect();
    // flood from the corner of the space
    const WAYS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let mut wet = vec![[false; 512]; blocks.len()];
    let mut empty: std::collections::HashSet<IVec3> = std::collections::HashSet::new();
    let (mut points, mut spaces) = (vec![], vec![lo]);
    empty.insert(lo);
    let mut flood = |p: IVec3, points: &mut Vec<IVec3>, spaces: &mut Vec<IVec3>, empty: &mut std::collections::HashSet<IVec3>| {
        let at = p.div_euclid(IVec3::splat(N));
        match index.get(&at) {
            Some(k) => {
                let i = slot(p - at * N);
                if !wet[*k as usize][i] && blocks[*k as usize].d[i] > gap {
                    wet[*k as usize][i] = true;
                    points.push(p);
                }
            }
            None => {
                if at.cmpge(lo).all() && at.cmple(hi).all() && empty.insert(at) {
                    spaces.push(at);
                }
            }
        }
    };
    loop {
        if let Some(p) = points.pop() {
            WAYS.iter().for_each(|w| flood(p + *w, &mut points, &mut spaces, &mut empty));
        } else if let Some(at) = spaces.pop() {
            for (x, y) in (0..N).flat_map(|x| (0..N).map(move |y| (x, y))) {
                let q = at * N;
                for p in [ivec3(-1, x, y), ivec3(N, x, y), ivec3(x, -1, y), ivec3(x, N, y), ivec3(x, y, -1), ivec3(x, y, N)] {
                    flood(q + p, &mut points, &mut spaces, &mut empty);
                }
            }
        } else {
            break;
        }
    }
    let mut g = Grid { blocks, index };
    for (b, w) in g.blocks.iter_mut().zip(&wet) {
        for (d, w) in b.d.iter_mut().zip(w) {
            *d = if *w { (*d - gap).max(1e-6) } else { -(*d - gap).abs().max(1e-6) };
        }
    }
    let (mut pos, quads) = skin(&mut g, size);
    // from the skin around it back to the surface itself
    let n = pos.len();
    let mut near: Vec<[u32; 2]> = quads.iter().flat_map(|q| (0..4).flat_map(move |i| [[q[i], q[(i + 1) % 4]], [q[(i + 1) % 4], q[i]]])).collect();
    near.par_sort_unstable();
    near.dedup();
    let mut first = vec![0u32; n + 1];
    near.iter().for_each(|e| first[e[0] as usize + 1] += 1);
    (0..n).for_each(|i| first[i + 1] += first[i]);
    for step in 0..4 {
        // little by little, or the points of a sharp edge pass each other
        let pull = [0.6, 0.8, 1.0, 1.0][step];
        let new: Vec<Vec3> = (0..n)
            .into_par_iter()
            .map(|v| {
                let list = &near[first[v] as usize..first[v + 1] as usize];
                let mean = list.iter().map(|e| pos[e[1] as usize]).sum::<Vec3>() / list.len().max(1) as f32;
                let q = pos[v].lerp(mean, 0.3);
                tree.nearest(q, f32::INFINITY).map_or(q, |h| q.lerp(h.position, pull))
            })
            .collect();
        pos = new;
    }
    let mut out = Mesh::from_polygons(pos, &quads, &[])?;
    out.set_smooth(true);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    #[test]
    fn skins_are_tight() {
        for (name, size, tol) in [("cube", 0.1, 1e-5), ("cube", 0.3, 0.05), ("uv_sphere", 0.05, 0.01), ("torus", 0.05, 0.02), ("cylinder", 0.07, 0.01)] {
            let m = prim(name);
            let r = voxel(&m, size, true).unwrap();
            r.validate().unwrap();
            assert_eq!(open_edges(&r), 0, "{name}");
            assert_close(volume(&r), volume(&m), volume(&m) * tol, name);
            assert!(r.faces().all(|f| f.len() == 4) && r.is_smooth(0));
            let tree = MeshBvh::new(&m);
            assert!(r.positions.iter().all(|p| tree.nearest(*p, size).is_some()), "{name}");
        }
        assert_eq!(counts(&voxel(&prim("cube"), 0.1, false).unwrap()), (2648, 5292, 2646), "as in Blender");
        // shells inside each other become one
        for size in [0.15, 0.06, 0.03] {
            let r = voxel(&prim("monkey"), size, false).unwrap();
            r.validate().unwrap();
            assert_eq!(open_edges(&r), 0, "{size}");
        }
    }
    #[test]
    fn open_and_tangled() {
        let c = prim("cube");
        // a box without a lid is closed, a plane becomes a thin plate
        let f: Vec<Vec<u32>> = c.faces().filter(|f| !f.iter().all(|v| c.positions[*v as usize].z > 0.0)).map(|f| f.to_vec()).collect();
        let cup = voxel(&Mesh::from_polygons(c.positions.to_vec(), &f, &[]).unwrap(), 0.1, false).unwrap();
        assert_eq!(open_edges(&cup), 0);
        assert!((6.0..8.2).contains(&volume(&cup)), "{}", volume(&cup));
        let plate = voxel(&prim("grid"), 0.1, false).unwrap();
        plate.validate().unwrap();
        assert_eq!(open_edges(&plate), 0);
        assert_close(volume(&plate), 0.63, 0.05, "plate");
        // a cloud of random triangles
        let mut s = 1u32;
        let mut rnd = || { s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s >> 16) as f32 / 65536.0 };
        let p: Vec<Vec3> = (0..90).map(|_| vec3(rnd(), rnd(), rnd())).collect();
        let t: Vec<[u32; 3]> = (0..30).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect();
        let r = voxel(&Mesh::from_polygons(p, &t, &[]).unwrap(), 0.03, false).unwrap();
        r.validate().unwrap();
        assert_eq!(open_edges(&r), 0);
        // turned inside out: the result looks outwards again
        let f: Vec<Vec<u32>> = c.faces().map(|f| f.iter().rev().copied().collect()).collect();
        let inverted = Mesh::from_polygons(c.positions.to_vec(), &f, &[]).unwrap();
        assert_close(volume(&voxel(&inverted, 0.1, false).unwrap()), 8.0, 1e-4, "inverted");
        assert!(voxel(&c, 0.0, false).is_err() && voxel(&c, 1e-6, false).is_err());
        assert!(voxel(&c, 50.0, false).unwrap().validate().is_ok());
    }
    #[test]
    fn data_is_looked_up() {
        let mut m = prim("uv_sphere");
        m.face_material = (0..m.face_count()).map(|f| (m.face_center(f).z > 0.0) as u32).collect();
        m.colors.push(ColorAttribute { name: "C".into(), domain: Domain::Point, data: m.positions.iter().map(|p| [p.x, p.y, p.z, 1.0]).collect() });
        let r = voxel(&m, 0.08, false).unwrap();
        for f in 0..r.face_count() {
            let z = r.face_center(f).z;
            assert!(z.abs() < 0.05 || r.material_of(f) == (z > 0.0) as u32);
        }
        for (p, c) in r.positions.iter().zip(r.colors[0].data.iter()) {
            assert!((*p - vec3(c[0], c[1], c[2])).length() < 0.05);
        }
        assert_eq!(r.uv_maps[0].data.len(), r.corner_verts.len());
    }

    #[test]
    fn only_the_outside_stays() {
        // a ball in a ball in a ball, with a crack between two halves
        let ball = |r: f32| Primitive::IcoSphere { subdivisions: 5, radius: r }.build();
        let mut pos = vec![];
        let mut faces: Vec<Vec<u32>> = vec![];
        for (r, flip) in [(1.0, false), (0.97, true), (0.4, false)] {
            let b = ball(r);
            let k = pos.len() as u32;
            pos.extend(b.positions.iter().map(|p| if r > 0.5 { *p + Vec3::X * 0.004 * p.x.signum() } else { *p }));
            faces.extend(b.faces().filter(|f| r < 0.5 || { let s = f.iter().map(|v| b.positions[*v as usize].x.signum()).sum::<f32>(); s.abs() > 2.5 }).map(|f| { let mut f: Vec<u32> = f.iter().map(|v| v + k).collect(); if flip { f.reverse(); } f }));
        }
        let m = Mesh::from_polygons(pos, &faces, &[]).unwrap();
        assert!(open_edges(&m) > 100);
        let o = outside(&m, 0.05, 1.2).unwrap();
        o.validate().unwrap();
        assert_eq!(open_edges(&o), 0);
        assert!((volume(&o) - 4.19).abs() < 0.12, "{}", volume(&o));
        assert!(o.positions.iter().all(|p| (p.length() - 1.0).abs() < 0.02));
        // a sheet of paper has two sides
        let p = outside(&Primitive::Grid { x_subdivisions: 4, y_subdivisions: 4, size: 2.0 }.build(), 0.05, 0.9).unwrap();
        let area: f32 = (0..p.face_count()).map(|f| p.face_normal_raw(f).length() * 0.5).sum();
        assert!(open_edges(&p) == 0 && (7.0..8.6).contains(&area), "{area}");
    }
}
