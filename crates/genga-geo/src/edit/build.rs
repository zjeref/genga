//! [`Build`]: describe a changed mesh (which elements go, what is added, where its data comes from)
//! and get it with every attribute carried along. All topology operations go through here.

use crate::topo::{NONE, Pairs};
use genga_core::*;
use rayon::prelude::*;
use std::ops::Range;

/// Where the data of a new vertex or corner comes from: one old element, or a weighted mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Src {
    at: u32,
    /// 0 = copy of element `at`; else that many entries of the pool starting there
    n: u32,
}
impl Src {
    pub const DEFAULT: Src = Src { at: NONE, n: 0 };
    pub fn copy(i: u32) -> Src {
        Src { at: i, n: 0 }
    }
}

/// A mesh under construction. Old elements keep their numbers; new vertices and faces get the numbers
/// after them. [`Build::finish`] renumbers and says what went where.
pub struct Build<'a> {
    pub m: &'a Mesh,
    dead_verts: Vec<bool>,
    dead_edges: Vec<bool>,
    dead_faces: Vec<bool>,
    moved: Vec<(u32, Vec3)>,
    pos: Vec<Vec3>,
    vert_src: Vec<Src>,
    face_start: Vec<u32>,
    face_src: Vec<u32>,
    face_fresh: Vec<bool>,
    corner_verts: Vec<u32>,
    corner_src: Vec<Src>,
    edges: Vec<([u32; 2], u32, bool)>,
    pool: Vec<(u32, f32)>,
    /// keep edges that lose their last face
    pub keep_wire: bool,
    /// keep vertices that lose their last edge
    pub keep_verts: bool,
    /// new faces point another way than what they were made from: compute their custom normals anew
    pub fresh: bool,
}
/// The finished mesh and, for every number used while building, the final index (or [`NONE`]).
pub struct Built {
    pub mesh: Mesh,
    pub verts: Vec<u32>,
    /// old edges only
    pub edges: Vec<u32>,
    pub faces: Vec<u32>,
}

impl<'a> Build<'a> {
    pub fn new(m: &'a Mesh) -> Build<'a> {
        Build {
            m,
            dead_verts: vec![false; m.vert_count()],
            dead_edges: vec![false; m.edge_count()],
            dead_faces: vec![false; m.face_count()],
            moved: vec![],
            pos: vec![],
            vert_src: vec![],
            face_start: vec![0],
            face_src: vec![],
            face_fresh: vec![],
            corner_verts: vec![],
            corner_src: vec![],
            edges: vec![],
            pool: vec![],
            keep_wire: false,
            keep_verts: false,
            fresh: false,
        }
    }
    /// New vertex. Its number counts on from the old vertices.
    pub fn vert(&mut self, p: Vec3, src: Src) -> u32 {
        self.pos.push(p);
        self.vert_src.push(src);
        (self.m.vert_count() + self.pos.len() - 1) as u32
    }
    /// Old and new vertices so far.
    pub fn vert_total(&self) -> u32 {
        (self.m.vert_count() + self.pos.len()) as u32
    }
    pub fn copy_vert(&mut self, v: u32) -> u32 {
        self.vert(self.m.positions[v as usize], Src::copy(v))
    }
    /// Current position of an old or new vertex (moves are not looked up).
    pub fn position(&self, v: u32) -> Vec3 {
        let n = self.m.vert_count();
        if (v as usize) < n { self.m.positions[v as usize] } else { self.pos[v as usize - n] }
    }
    /// Place a new vertex somewhere else.
    pub fn set_position(&mut self, v: u32, p: Vec3) {
        let n = self.m.vert_count();
        if (v as usize) < n { self.moved.push((v, p)) } else { self.pos[v as usize - n] = p }
    }
    pub fn vert_src(&self, v: u32) -> Src {
        let n = self.m.vert_count();
        if (v as usize) < n { Src::copy(v) } else { self.vert_src[v as usize - n] }
    }
    /// Weighted mix of old elements.
    pub fn mix(&mut self, items: &[(u32, f32)]) -> Src {
        if let [(i, _)] = items {
            return Src::copy(*i);
        }
        let at = self.pool.len() as u32;
        self.pool.extend_from_slice(items);
        Src { at, n: items.len() as u32 }
    }
    /// Weighted mix of sources.
    pub fn blend(&mut self, items: &[(Src, f32)]) -> Src {
        let mut out: Vec<(u32, f32)> = Vec::with_capacity(items.len() * 2);
        for (s, w) in items {
            let mut add = |i: u32, w: f32| match out.iter_mut().find(|o| o.0 == i) {
                Some(o) => o.1 += w,
                None => out.push((i, w)),
            };
            if s.n == 0 {
                if s.at != NONE && *w != 0.0 {
                    add(s.at, *w);
                }
            } else {
                self.pool[s.at as usize..(s.at + s.n) as usize].iter().for_each(|(i, x)| add(*i, x * w));
            }
        }
        if out.is_empty() { Src::DEFAULT } else { self.mix(&out) }
    }
    pub fn lerp(&mut self, a: Src, b: Src, t: f32) -> Src {
        if a == b { a } else { self.blend(&[(a, 1.0 - t), (b, t)]) }
    }
    /// New face from (vertex, corner data) pairs; material and shading come from `src_face`.
    /// Repeated neighbours are dropped; returns [`NONE`] when fewer than three corners remain.
    pub fn face(&mut self, src_face: u32, corners: impl IntoIterator<Item = (u32, Src)>) -> u32 {
        let start = self.corner_verts.len();
        for (v, s) in corners {
            if self.corner_verts.len() == start || self.corner_verts.last() != Some(&v) {
                self.corner_verts.push(v);
                self.corner_src.push(s);
            }
        }
        while self.corner_verts.len() > start + 1 && self.corner_verts.last() == Some(&self.corner_verts[start]) {
            self.corner_verts.pop();
            self.corner_src.pop();
        }
        if self.corner_verts.len() < start + 3 {
            self.corner_verts.truncate(start);
            self.corner_src.truncate(start);
            return NONE;
        }
        self.face_start.push(self.corner_verts.len() as u32);
        self.face_src.push(src_face);
        self.face_fresh.push(self.fresh);
        (self.m.face_count() + self.face_src.len() - 1) as u32
    }
    /// Copy an old face with other vertices.
    pub fn copy_face(&mut self, f: u32, vert: impl Fn(u32) -> u32) -> u32 {
        let m = self.m;
        self.face(f, m.face_range(f as usize).map(|c| (vert(m.corner_verts[c]), Src::copy(c as u32))))
    }
    /// Make sure an edge exists, with the attributes of an old edge.
    pub fn edge(&mut self, a: u32, b: u32, src: u32) {
        if a != b {
            self.edges.push(([a, b], src, true));
        }
    }
    /// Give an edge the attributes of an old one, if some face uses it in the end.
    pub fn style(&mut self, a: u32, b: u32, src: u32) {
        if a != b && self.has_edge_data() {
            self.edges.push(([a, b], src, false));
        }
    }
    fn has_edge_data(&self) -> bool {
        let m = self.m;
        !(m.edge_sharp.is_empty() && m.edge_seam.is_empty() && m.edge_crease.is_empty() && m.edge_bevel_weight.is_empty()) || m.attributes.iter().any(|a| a.domain == Domain::Edge)
    }
    pub fn kill_face(&mut self, f: u32) {
        self.dead_faces[f as usize] = true;
    }
    pub fn kill_edge(&mut self, e: u32) {
        self.dead_edges[e as usize] = true;
    }
    pub fn kill_vert(&mut self, v: u32) {
        self.dead_verts[v as usize] = true;
    }
    pub fn is_dead(&self, f: u32) -> bool {
        self.dead_faces[f as usize]
    }

    pub fn finish(self) -> Built {
        let m = self.m;
        let (nv, ne, nf, nc) = (m.vert_count(), m.edge_count(), m.face_count(), m.corner_count());
        let new_verts = self.pos.len();

        // vertices the new faces and edges use, then the old edges between those
        let mut touched = vec![false; nv];
        for v in self.corner_verts.iter().chain(self.edges.iter().flat_map(|e| &e.0)) {
            if (*v as usize) < nv {
                touched[*v as usize] = true;
            }
        }
        let gone = |e: usize| self.dead_edges[e] || m.edges[e].iter().any(|v| self.dead_verts[*v as usize]);
        let near: Vec<u32> = if self.corner_verts.is_empty() && self.edges.is_empty() {
            vec![]
        } else {
            (0..ne as u32).into_par_iter().with_min_len(1 << 14).filter(|e| { let [a, b] = m.edges[*e as usize]; touched[a as usize] && touched[b as usize] && !gone(*e as usize) }).collect()
        };
        // equal pairs are one edge: old edges first, then explicit ones, then those of faces
        let forced = || self.edges.iter().filter(|e| e.2);
        let mut all: Vec<[u32; 2]> = Vec::with_capacity(near.len() + self.edges.len() + self.corner_verts.len());
        all.extend(near.iter().map(|e| m.edges[*e as usize]));
        all.extend(forced().map(|e| e.0));
        let first_corner = all.len();
        for w in self.face_start.windows(2) {
            let r = &self.corner_verts[w[0] as usize..w[1] as usize];
            all.extend(r.windows(2).map(|w| [w[0], w[1]]));
            all.push([r[r.len() - 1], r[0]]);
        }
        let pairs = Pairs::new(nv + new_verts, &all);
        let mut ids = pairs.firsts();
        let mut new_edges: Vec<[u32; 2]> = vec![];
        for i in 0..ids.len() {
            ids[i] = if ids[i] as usize != i {
                ids[ids[i] as usize]
            } else if i < near.len() {
                near[i]
            } else {
                new_edges.push(all[i]);
                (ne + new_edges.len() - 1) as u32
            };
        }
        drop(all);
        let mut style: Vec<(u32, u32)> = forced().zip(&ids[near.len()..]).map(|(e, id)| (*id, e.1)).collect();
        style.extend(self.edges.iter().filter(|e| !e.2).filter_map(|([a, b], src, _)| Some((ids[pairs.find(*a, *b)? as usize], *src))));
        style.retain(|s| s.1 != NONE);
        drop(pairs);
        let mut used = vec![0u8; ne + new_edges.len()];
        const FACE: u8 = 1;
        const FORCE: u8 = 2;
        ids[near.len()..first_corner].iter().for_each(|i| used[*i as usize] |= FORCE);
        ids[first_corner..].iter().for_each(|i| used[*i as usize] |= FACE);
        let new_corner_edges = &ids[first_corner..];

        // what stays
        let dead_edges = self.dead_edges.contains(&true);
        let faces = runs(nf, |f| !self.dead_faces[f] && !m.face_verts(f).iter().any(|v| self.dead_verts[*v as usize]) && !(dead_edges && m.corner_edges[m.face_range(f)].iter().any(|e| self.dead_edges[*e as usize])));
        let all_faces = faces.len() <= 1 && faces.iter().map(|r| r.len()).sum::<usize>() == nf;
        let corners: Vec<Range<usize>> = faces.iter().map(|r| m.face_offsets[r.start] as usize..m.face_offsets[r.end] as usize).collect();
        let mut had_face = vec![];
        if !all_faces {
            had_face = vec![false; ne];
            m.corner_edges.iter().for_each(|e| had_face[*e as usize] = true);
            for r in &corners {
                m.corner_edges[r.clone()].iter().for_each(|e| used[*e as usize] |= FACE);
            }
        }
        let edges = runs(ne, |e| !gone(e) && (all_faces || used[e] != 0 || self.keep_wire || !had_face[e]));
        let all_edges = edges.iter().map(|r| r.len()).sum::<usize>() == ne;
        let verts = if all_edges && !self.dead_verts.contains(&true) {
            runs(nv, |_| true)
        } else {
            // 1 = had an edge, 2 = still has one
            let mut state = vec![0u8; nv];
            m.edges.iter().flatten().for_each(|v| state[*v as usize] |= 1);
            edges.iter().flat_map(|r| &m.edges[r.clone()]).flatten().for_each(|v| state[*v as usize] |= 2);
            new_edges.iter().flatten().filter(|v| (**v as usize) < nv).for_each(|v| state[*v as usize] |= 2);
            runs(nv, |v| !self.dead_verts[v] && (state[v] != 1 || self.keep_verts))
        };

        let vert_map = numbering(&verts, nv, new_verts);
        let edge_map = numbering(&edges, ne, new_edges.len());
        let face_map = numbering(&faces, nf, self.face_src.len());

        let pool = &self.pool;
        let old_pos: &[Vec3] = &m.positions;
        let mut positions = Vec::with_capacity(count(&verts) + new_verts);
        verts.iter().for_each(|r| positions.extend_from_slice(&old_pos[r.clone()]));
        positions.extend_from_slice(&self.pos);
        for (v, p) in &self.moved {
            if vert_map[*v as usize] != NONE {
                positions[vert_map[*v as usize] as usize] = *p;
            }
        }

        let renumber = |old: &[u32], runs: &[Range<usize>], new: &[u32], map: &[u32], identity: bool| -> Vec<u32> {
            let mut out: Vec<u32> = Vec::with_capacity(count(runs) + new.len());
            runs.iter().for_each(|r| out.extend_from_slice(&old[r.clone()]));
            out.extend_from_slice(new);
            if !identity {
                out.par_iter_mut().with_min_len(1 << 14).for_each(|x| *x = map[*x as usize]);
            }
            out
        };
        let v_same = count(&verts) == nv;
        let e_same = count(&edges) == ne;
        let corner_verts = renumber(&m.corner_verts, &corners, &self.corner_verts, &vert_map, v_same);
        let corner_edges = renumber(&m.corner_edges, &corners, new_corner_edges, &edge_map, e_same);
        let out_edges: Vec<[u32; 2]> = {
            let mut out: Vec<[u32; 2]> = Vec::with_capacity(count(&edges) + new_edges.len());
            edges.iter().for_each(|r| out.extend_from_slice(&m.edges[r.clone()]));
            out.extend_from_slice(&new_edges);
            if !v_same {
                out.par_iter_mut().with_min_len(1 << 14).for_each(|e| *e = e.map(|v| vert_map[v as usize]));
            }
            out
        };
        let mut offsets = Vec::with_capacity(count(&faces) + self.face_src.len() + 1);
        offsets.push(0);
        for r in &faces {
            // offsets inside a run only shift
            let shift = offsets.last().unwrap_or(&0u32).wrapping_sub(m.face_offsets[r.start]);
            offsets.extend(m.face_offsets[r.start + 1..=r.end].iter().map(|o| o.wrapping_add(shift)));
        }
        let base = *offsets.last().unwrap();
        offsets.extend(self.face_start[1..].iter().map(|o| o + base));

        // attributes
        let per_face = |old: &Buf<u32>| if old.is_empty() { Buf::new() } else { extend(old, &faces, self.face_src.iter().map(|f| old.get(*f as usize).copied().unwrap_or(0))) };
        let per_edge = EdgeData { style: &style, runs: &edges, ne, new: new_edges.len(), map: &edge_map };
        let mut out = Mesh {
            levels: None,
            primitive: None,
            positions: positions.into(),
            edges: out_edges.into(),
            face_offsets: if offsets.len() > 1 { offsets.into() } else { Buf::new() },
            corner_verts: corner_verts.into(),
            corner_edges: corner_edges.into(),
            face_material: per_face(&m.face_material),
            face_smooth: if m.face_smooth.is_empty() { Buf::new() } else { extend(&m.face_smooth, &faces, self.face_src.iter().map(|f| m.face_smooth.get(*f as usize).copied().unwrap_or(0))) },
            edge_sharp: per_edge.gather(&m.edge_sharp, |a, b| *a = (*a).max(b)),
            edge_seam: per_edge.gather(&m.edge_seam, |a, b| *a = (*a).max(b)),
            edge_crease: per_edge.gather(&m.edge_crease, |a, b| *a = (*a).max(b)),
            edge_bevel_weight: per_edge.gather(&m.edge_bevel_weight, |a, b| *a = (*a).max(b)),
            corner_normals: Buf::new(),
            uv_maps: m.uv_maps.iter().map(|u| UvMap { name: u.name.clone(), data: gather(&u.data, &corners, &self.corner_src, pool, nc) }).collect(),
            active_uv: m.active_uv,
            colors: m.colors.iter().map(|c| ColorAttribute { name: c.name.clone(), domain: c.domain, data: if c.domain == Domain::Corner { gather(&c.data, &corners, &self.corner_src, pool, nc) } else { gather(&c.data, &verts, &self.vert_src, pool, nv) } }).collect(),
            active_color: m.active_color,
            vertex_groups: m.vertex_groups.clone(),
            deform: self.deform(&verts),
            shape_keys: vec![],
            vert_select: Buf::new(),
            edge_select: Buf::new(),
            face_select: Buf::new(),
            attributes: vec![],
            materials: m.materials.clone(),
        };
        // shape keys keep their offset from the basis
        if let Some(basis) = m.shape_keys.first().filter(|k| k.positions.len() == nv) {
            out.shape_keys = m
                .shape_keys
                .iter()
                .map(|k| {
                    if k.positions.len() != nv {
                        return ShapeKey { name: k.name.clone(), positions: out.positions.clone() };
                    }
                    let offset: Vec<Vec3> = k.positions.iter().zip(&basis.positions).map(|(a, b)| *a - *b).collect();
                    let offset = gather(&offset, &verts, &self.vert_src, pool, nv);
                    ShapeKey { name: k.name.clone(), positions: out.positions.iter().zip(&offset).map(|(p, o)| *p + *o).collect() }
                })
                .collect();
        }
        out.attributes = m
            .attributes
            .iter()
            .map(|a| {
                macro_rules! data {
                    ($d:expr, $kind:ident) => {
                        AttributeData::$kind(match a.domain {
                            Domain::Point => gather($d, &verts, &self.vert_src, pool, nv),
                            Domain::Corner => gather($d, &corners, &self.corner_src, pool, nc),
                            Domain::Face if !$d.is_empty() => extend($d, &faces, self.face_src.iter().map(|f| $d.get(*f as usize).copied().unwrap_or_default())),
                            Domain::Edge => per_edge.gather($d, |a, b| *a = b),
                            Domain::Face => Buf::new(),
                        })
                    };
                }
                let data = match &a.data {
                    AttributeData::Float(d) => data!(d, Float),
                    AttributeData::Int(d) => data!(d, Int),
                    AttributeData::Vector(d) => data!(d, Vector),
                    AttributeData::Color(d) => data!(d, Color),
                };
                Attribute { name: a.name.clone(), domain: a.domain, data }
            })
            .collect();
        if m.corner_normals.len() == nc && nc > 0 {
            let mut n = gather(&m.corner_normals, &corners, &self.corner_src, pool, nc).into_vec();
            n.par_iter_mut().with_min_len(1 << 12).for_each(|n| *n = n.normalize_or_zero());
            let mut moved = vec![false; out.vert_count()];
            self.moved.iter().filter(|v| vert_map[v.0 as usize] != NONE).for_each(|v| moved[vert_map[v.0 as usize] as usize] = true);
            if self.face_fresh.contains(&true) || !self.moved.is_empty() || n.contains(&Vec3::ZERO) {
                let auto = corner_normals(&out);
                let first_new = count(&faces);
                for f in 0..out.face_count() {
                    let fresh = f >= first_new && self.face_fresh[f - first_new] || out.face_verts(f).iter().any(|v| moved[*v as usize]);
                    for c in out.face_range(f) {
                        if fresh || n[c] == Vec3::ZERO {
                            n[c] = auto[c];
                        }
                    }
                }
            }
            out.corner_normals = n.into();
        }
        Built { mesh: out, verts: vert_map, edges: edge_map, faces: face_map }
    }

    fn deform(&self, verts: &[Range<usize>]) -> Deform {
        let d = &self.m.deform;
        if d.is_empty() || d.offsets.len() != self.m.vert_count() + 1 {
            return Deform::default();
        }
        let mut offsets = Vec::with_capacity(count(verts) + self.pos.len() + 1);
        let mut weights: Vec<VertWeight> = Vec::with_capacity(d.weights.len());
        offsets.push(0u32);
        for r in verts {
            let shift = (weights.len() as u32).wrapping_sub(d.offsets[r.start]);
            weights.extend_from_slice(&d.weights[d.offsets[r.start] as usize..d.offsets[r.end] as usize]);
            offsets.extend(d.offsets[r.start + 1..=r.end].iter().map(|o| o.wrapping_add(shift)));
        }
        for s in &self.vert_src {
            if s.n == 0 {
                if s.at != NONE {
                    weights.extend_from_slice(d.of(s.at as usize));
                }
            } else {
                let start = weights.len();
                for (v, w) in &self.pool[s.at as usize..(s.at + s.n) as usize] {
                    for x in d.of(*v as usize) {
                        match weights[start..].iter_mut().find(|y| y.group == x.group) {
                            Some(y) => y.weight += x.weight * w,
                            None => weights.push(VertWeight { group: x.group, weight: x.weight * w }),
                        }
                    }
                }
                let mut keep = start;
                for i in start..weights.len() {
                    if weights[i].weight > 1e-6 {
                        weights[keep] = weights[i];
                        keep += 1;
                    }
                }
                weights.truncate(keep);
            }
            offsets.push(weights.len() as u32);
        }
        Deform { offsets: offsets.into(), weights: weights.into() }
    }
}

struct EdgeData<'a> {
    style: &'a [(u32, u32)],
    runs: &'a [Range<usize>],
    ne: usize,
    new: usize,
    map: &'a [u32],
}
impl EdgeData<'_> {
    fn gather<T: Copy + Default + PartialEq>(&self, old: &Buf<T>, merge: impl Fn(&mut T, T)) -> Buf<T> {
        if old.len() != self.ne || old.is_empty() {
            return Buf::new();
        }
        let mut out = Vec::with_capacity(count(self.runs) + self.new);
        self.runs.iter().for_each(|r| out.extend_from_slice(&old[r.clone()]));
        out.resize(count(self.runs) + self.new, T::default());
        for (id, src) in self.style {
            let i = self.map[*id as usize];
            if i != NONE {
                merge(&mut out[i as usize], old[*src as usize]);
            }
        }
        out.into()
    }
}

/// Values that can be mixed.
trait Mix: Copy + Default + Send + Sync {
    fn mix(items: &[(u32, f32)], old: &[Self]) -> Self;
}
macro_rules! mix {
    ($($t:ty),*) => {$(
        impl Mix for $t {
            fn mix(items: &[(u32, f32)], old: &[Self]) -> Self {
                items.iter().fold(Self::default(), |a, (i, w)| a + old[*i as usize] * *w)
            }
        }
    )*};
}
mix!(f32, Vec2, Vec3);
impl Mix for [f32; 4] {
    fn mix(items: &[(u32, f32)], old: &[Self]) -> Self {
        items.iter().fold(Vec4::ZERO, |a, (i, w)| a + Vec4::from(old[*i as usize]) * *w).into()
    }
}
/// whole numbers are ids more often than amounts: take the heaviest
impl Mix for i32 {
    fn mix(items: &[(u32, f32)], old: &[Self]) -> Self {
        items.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(i, _)| old[*i as usize])
    }
}
fn gather<T: Mix>(old: &[T], runs: &[Range<usize>], new: &[Src], pool: &[(u32, f32)], want: usize) -> Buf<T> {
    if old.len() != want || old.is_empty() {
        return Buf::new();
    }
    let mut out = Vec::with_capacity(count(runs) + new.len());
    runs.iter().for_each(|r| out.extend_from_slice(&old[r.clone()]));
    out.par_extend(new.par_iter().with_min_len(1 << 12).map(|s| match s {
        Src { at: NONE, .. } => T::default(),
        Src { at, n: 0 } => old[*at as usize],
        Src { at, n } => T::mix(&pool[*at as usize..(at + n) as usize], old),
    }));
    out.into()
}
fn extend<T: Copy>(old: &[T], runs: &[Range<usize>], new: impl Iterator<Item = T>) -> Buf<T> {
    let mut out = Vec::with_capacity(count(runs) + new.size_hint().0);
    runs.iter().for_each(|r| out.extend_from_slice(&old[r.clone()]));
    out.extend(new);
    out.into()
}
/// Stretches of neighbours for which `keep` holds.
fn runs(n: usize, keep: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for i in 0..n {
        if keep(i) {
            match out.last_mut() {
                Some(r) if r.end == i => r.end += 1,
                _ => out.push(i..i + 1),
            }
        }
    }
    out
}
fn count(runs: &[Range<usize>]) -> usize {
    runs.iter().map(|r| r.len()).sum()
}
/// Old number (and new ones after `old`) to final number.
fn numbering(runs: &[Range<usize>], old: usize, new: usize) -> Vec<u32> {
    let mut map = vec![NONE; old + new];
    let mut n = 0;
    for r in runs {
        for i in r.clone() {
            map[i] = n;
            n += 1;
        }
    }
    for m in &mut map[old..] {
        *m = n;
        n += 1;
    }
    map
}

/// New vertex positions for a mesh: shape keys follow, custom normals turn along.
pub fn set_positions(m: &mut Mesh, new: Vec<Vec3>) {
    assert_eq!(new.len(), m.vert_count());
    let custom = m.corner_normals.len() == m.corner_count() && !m.corner_normals.is_empty();
    let before = custom.then(|| auto_normals(m));
    if m.shape_keys.first().is_some_and(|k| k.positions.len() == new.len()) {
        let old = m.shape_keys[0].positions.clone();
        for k in m.shape_keys.iter_mut().filter(|k| k.positions.len() == new.len()) {
            k.positions = if k.positions.ptr_eq(&old) || k.positions == old { new.clone().into() } else { k.positions.iter().zip(&old).zip(&new).map(|((k, o), n)| *n + (*k - *o)).collect() };
        }
    }
    m.positions = new.into();
    m.primitive = None;
    if let Some(before) = before {
        let after = auto_normals(m);
        let n = m.corner_normals.par_iter().zip(&before).zip(&after).map(|((n, a), b)| if a == b { *n } else { (Quat::from_rotation_arc(*a, *b) * *n).normalize_or(*b) }).collect::<Vec<_>>();
        m.corner_normals = n.into();
    }
}
fn auto_normals(m: &Mesh) -> Vec<Vec3> {
    corner_normals(&Mesh { corner_normals: Buf::new(), ..m.clone() })
}
